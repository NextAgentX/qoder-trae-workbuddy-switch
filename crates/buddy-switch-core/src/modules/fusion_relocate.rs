//! Claude Code 项目 Relocate 两段式确认令牌与跨平台安全契约（主方案 `docs/specs/DUAL-UPSTREAM-FUSION-ARCH.md` COMP-22 / MG-11-01 / FP-16）。
//!
//! 母本与对齐基准：Magpie 固定 SHA `1161d7fa77716470b9113980abd2404f0cfa0b2b`：
//! - `docs/session-relocation.md`（逐字安全契约与 Undo/崩溃恢复规则）
//! - `internal/sessions/relocate_claude.go`（446 行事务实现）
//! - `internal/sessions/relocate_claude_test.go`、`relocate_claude_windows_test.go`（golden 向量）
//!
//! 忠实移植的核心不变量：
//! 1. 项目目录名 `claude_slug`：对每个 UTF-16 码元，仅 ASCII `a-z`/`A-Z`/`0-9` 保留，其余全部替换为 `-`（非 BMP 字符代理对为 2 个 `-`）；
//!    slug 字节长度 > 200 拒绝（上游拒绝长哈希目录）。反解是有损的，反解函数返回候选集合而不臆测唯一路径。
//! 2. 目标项目工作目录 `in.to` 必须已存在于磁盘；目标 Claude 存储目录 `projects/<slug(to)>` 必须完全不存在（连空目录也不合并）。
//! 3. 只改顶层（及子代理会话规则匹配的） transcript 顶层 `cwd` 与 `/cd` 产生的 `relocatedCwd`（仅 `type == "relocated"` 行），
//!    消息正文、工具参数、记忆文本、`tool-results`、其他项目/外部 worktree 引用一律不改字节；更新 `sessions-index.json` 的
//!    `originalPath`/`projectPath`/`fullPath`（其他字段如 `summary` 不动）。WSL 下 `sessions-index.json` 内使用 Linux 路径而非 UNC 路径。
//! 4. 预检哈希覆盖根路径、from/to/wsl、每个目录与文件的相对路径/大小/mtime 纳秒/模式以及每个文件原始字节内容；
//!    任一文件在最近 60 秒内（`ActiveWindow = time.Minute`）被写入、含符号链接/特殊文件、JSONL 畸形、主会话缺 `cwd`、或混入其它项目 cwd 均拒绝。
//! 5. 两阶段令牌：上游精确 SHA-256 hex 指纹 `token`（预检零写盘，确认时强制相等），以及本模块增强的 HMAC-SHA256 签名令牌
//!    （`base64url(payload).base64url(mac)`，含 `iat/exp/jti/plan_hash` 绑定、常数时间 MAC 校验、跨进程文件锁 + 原子写 `jti` 消费台账防重放）。
//! 6. 原子发布：先在 `<root>/magpie-relocations/project-*/staged` 暂存转换结果并保留权限/mtime，暂存后**再次重算哈希复验**；
//!    写 `manifest.json`（含原文件 SHA-256 清单）后执行 `source -> original` 与 `staged -> dest` 发布；发布失败立即逆序补偿把 `original` 移回 `source`，
//!    补偿再失败时错误信息显式携带 `backup` 目录位置。原始字节永久保留在 `magpie-relocations/project-*/original`（扫描器之外）。
//! 7. 安全 Undo 与中断恢复：绝不覆盖已存在的 `source`；撤销时先把当前 `dest`（可能含迁移后继续产生的新对话）整体移出 `projects`
//!    到备份目录下的 `continued-*` 目录保存，再把 `original` 移回 `manifest.from`——绝不双份 Session ID 并存，绝不丢弃迁移后的新对话。

use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 上游 `ActiveWindow = time.Minute`（`internal/sessions/manage.go:136`）。
pub const ACTIVE_WINDOW_SECS: u64 = 60;
/// 上游 `claudeProjectName` 最大 slug 字节长度（超过即长哈希项目路径，拒绝）。
pub const MAX_PROJECT_SLUG_LEN: usize = 200;
/// 上游 `ccMaxDepth`（`internal/sessions/cc_tree.go:15`）。
pub const CC_MAX_DEPTH: usize = 8;
/// 默认文件数安全预算上限。
pub const DEFAULT_MAX_FILES: usize = 50_000;
/// 默认总字节安全预算上限（16 GiB）。
pub const DEFAULT_MAX_TOTAL_BYTES: u64 = 16 * 1024 * 1024 * 1024;
/// Windows 传统 `MAX_PATH`（UTF-16 码元数）。
pub const WINDOWS_MAX_PATH: usize = 260;
/// Windows `\\?\` 扩展长度路径上限（UTF-16 码元数）。
pub const WINDOWS_EXTENDED_MAX_PATH: usize = 32_767;
/// Linux `PATH_MAX`。
pub const LINUX_PATH_MAX: usize = 4_096;
/// macOS `<sys/syslimits.h>` `PATH_MAX`（1024）。
pub const MACOS_PATH_MAX: usize = 1_024;
/// 单组件名长度上限（Windows UTF-16 码元 / Unix 字节 255）。
pub const UNIX_NAME_MAX: usize = 255;

/// 统一错误类型（调用方按变体编程式区分失败原因，不靠匹配文案）。
#[derive(Debug)]
pub enum RelocateError {
    InvalidPath(String),
    LongHashedProjectName,
    SameProjectStore,
    WslError(String),
    TargetDirMissing,
    SourceStoreMissingOrSymlink,
    TargetStoreExists,
    SymlinkOrSpecialFile(String),
    ActiveProject { path: String, age_millis: i128 },
    MalformedTranscript { file: String, detail: String },
    TranscriptMissingCwd(String),
    ForeignProjectCwd { file: String, cwd: String },
    InvalidIndex(String),
    NoSessionsFound,
    TokenMismatch,
    TokenMalformed(String),
    TokenSignatureInvalid,
    TokenExpired,
    TokenNotYetValid,
    TokenWrongOp(String),
    TokenAlreadyConsumed,
    PlanChangedDuringStaging,
    PublishFailed { backup: PathBuf, detail: String },
    UndoRefused(String),
    BudgetExceeded(String),
    OwnOff,
    Io(String),
}

impl std::fmt::Display for RelocateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidPath(s) => write!(f, "invalid project path: {s}"),
            Self::LongHashedProjectName => write!(f, "long hashed Claude project paths are not supported yet"),
            Self::SameProjectStore => write!(f, "the project paths resolve to the same Claude storage directory"),
            Self::WslError(s) => write!(f, "WSL relocation error: {s}"),
            Self::TargetDirMissing => write!(f, "the target project directory does not exist"),
            Self::SourceStoreMissingOrSymlink => write!(f, "source project storage is missing or is a symbolic link"),
            Self::TargetStoreExists => write!(f, "target Claude project storage already exists; nothing was changed"),
            Self::SymlinkOrSpecialFile(p) => write!(f, "project storage contains a symbolic link or special file: {p}"),
            Self::ActiveProject { path, age_millis } => {
                write!(f, "project file was modified within the active window (age {age_millis} ms < {}s): {path}", ACTIVE_WINDOW_SECS)
            }
            Self::MalformedTranscript { file, detail } => write!(f, "{file}: invalid transcript JSON ({detail}); repair it before relocating"),
            Self::TranscriptMissingCwd(rel) => write!(f, "{rel} has no project cwd; cannot safely relocate it"),
            Self::ForeignProjectCwd { file, cwd } => write!(f, "{file}: transcript contains a different project cwd {cwd:?}"),
            Self::InvalidIndex(s) => write!(f, "invalid Claude sessions index: {s}"),
            Self::NoSessionsFound => write!(f, "no Claude Code sessions found in this project"),
            Self::TokenMismatch => write!(f, "project files changed; preview the relocation again"),
            Self::TokenMalformed(s) => write!(f, "malformed confirmation token: {s}"),
            Self::TokenSignatureInvalid => write!(f, "confirmation token signature invalid"),
            Self::TokenExpired => write!(f, "confirmation token expired; preview again"),
            Self::TokenNotYetValid => write!(f, "confirmation token issued in the future"),
            Self::TokenWrongOp(op) => write!(f, "confirmation token operation mismatch: {op}"),
            Self::TokenAlreadyConsumed => write!(f, "confirmation token has already been consumed"),
            Self::PlanChangedDuringStaging => write!(f, "project files changed during staging; originals were not moved"),
            Self::PublishFailed { backup, detail } => write!(f, "relocation failed (backup: {}): {detail}", backup.display()),
            Self::UndoRefused(s) => write!(f, "undo refused: {s}"),
            Self::BudgetExceeded(s) => write!(f, "relocation budget exceeded: {s}"),
            Self::OwnOff => write!(f, "gateway mode does not read or modify agent session stores (OwnOff)"),
            Self::Io(s) => write!(f, "I/O error: {s}"),
        }
    }
}

impl std::error::Error for RelocateError {}

impl From<io::Error> for RelocateError {
    fn from(e: io::Error) -> Self {
        RelocateError::Io(e.to_string())
    }
}

pub type RelocateResult<T> = Result<T, RelocateError>;

pub(crate) fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex_lower(&h.finalize())
}

pub(crate) fn system_time_unix_nanos(t: SystemTime) -> i128 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_nanos() as i128,
        Err(e) => -(e.duration().as_nanos() as i128),
    }
}

fn random_hex4() -> String {
    let mut rng = OsRng;
    let mut b = [0u8; 4];
    rng.fill_bytes(&mut b);
    hex_lower(&b)
}

fn go_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\x0b' => out.push_str("\\v"),
            '\x0c' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || c == '\x7f' => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Go `json.Marshal` 默认开启 HTML 转义（`<`、`>`、`&`、U+2028、U+2029 转义），map 键按字典序输出紧凑 JSON。
pub(crate) fn go_json_marshal_compact(v: &Value) -> String {
    let s = serde_json::to_string(v).unwrap_or_else(|_| "null".to_string());
    s.replace('&', "\\u0026").replace('<', "\\u003c").replace('>', "\\u003e").replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029")
}

/// 默认 Claude 配置目录：优先 `CLAUDE_CONFIG_DIR` 环境变量（文档契约），否则 `~/.claude`。
pub fn default_claude_config_dir() -> PathBuf {
    if let Ok(v) = std::env::var("CLAUDE_CONFIG_DIR") {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
        }
    }
    dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join(".claude")
}

// ===========================================================================
// 1. 项目目录名编码/有损反解（`claudeSlug` / `claudeProjectName` 精确移植）
// ===========================================================================
pub mod project_key {
    use super::{RelocateError, RelocateResult, MAX_PROJECT_SLUG_LEN};
    use std::collections::BTreeSet;

    /// `claudeSlug`：对每个 UTF-16 码元，ASCII 字母数字原样保留，其余每个码元替换为一个 `-`。
    /// 与 Go `unicode/utf16.Encode` 完全一致：非 BMP 字符（如 emoji）拆成代理对，产生两个 `-`。
    pub fn claude_slug(p: &str) -> String {
        let mut out = String::with_capacity(p.len());
        for u in p.encode_utf16() {
            if (u >= u16::from(b'a') && u <= u16::from(b'z'))
                || (u >= u16::from(b'A') && u <= u16::from(b'Z'))
                || (u >= u16::from(b'0') && u <= u16::from(b'9'))
            {
                out.push(u as u8 as char);
            } else {
                out.push('-');
            }
        }
        out
    }

    /// `claudeProjectName`：slug 长度 > 200 字节时报错（上游不支持已截断的长哈希项目目录名）。
    pub fn claude_project_name(p: &str) -> RelocateResult<String> {
        let n = claude_slug(p);
        if n.len() > MAX_PROJECT_SLUG_LEN {
            return Err(RelocateError::LongHashedProjectName);
        }
        Ok(n)
    }

    /// 有损反解候选生成：由于 `-` 合并了 `/`、`\`、`_`、`.`、空格等多种字符，反解必然多解。
    /// 返回去重候选集合，绝不声称唯一路径。
    pub fn decode_project_dir_candidates(dir_name: &str) -> Vec<String> {
        let mut out = BTreeSet::new();
        let trimmed = dir_name.trim_start_matches('-');
        let parts: Vec<&str> = trimmed.split('-').filter(|s| !s.is_empty()).collect();
        if parts.is_empty() {
            return out.into_iter().collect();
        }
        out.insert(format!("/{}", parts.join("/")));
        out.insert(format!("/{}", parts.join("_")));
        out.insert(format!("/{}", parts.join("-")));
        if parts[0].len() == 1 && parts[0].chars().all(|c| c.is_ascii_alphabetic()) {
            let rest = &parts[1..];
            if rest.is_empty() {
                out.insert(format!("{}:\\", parts[0].to_ascii_uppercase()));
            } else {
                out.insert(format!("{}:\\{}", parts[0].to_ascii_uppercase(), rest.join("\\")));
                out.insert(format!("{}:\\{}", parts[0].to_ascii_uppercase(), rest.join("-")));
            }
        }
        out.into_iter().collect()
    }
}

// ===========================================================================
// 2. 跨平台 `TargetOs` 纯校验与路径规范化（Windows/macOS/Linux 规则本机全可测）
// ===========================================================================
pub mod os_contract {
    use super::{RelocateError, RelocateResult};
    use serde::{Deserialize, Serialize};
    use std::path::{Path, PathBuf};

    pub const WINDOWS_MAX_PATH: usize = super::WINDOWS_MAX_PATH;
    pub const WINDOWS_EXTENDED_MAX_PATH: usize = super::WINDOWS_EXTENDED_MAX_PATH;
    pub const LINUX_PATH_MAX: usize = super::LINUX_PATH_MAX;
    pub const MACOS_PATH_MAX: usize = super::MACOS_PATH_MAX;
    pub const UNIX_NAME_MAX: usize = super::UNIX_NAME_MAX;

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    pub enum TargetOs {
        Windows,
        Macos,
        Linux,
    }

    /// 精确 POSIX `path.Clean` 语义（保留根 `/`，折叠重复 `/`，处理 `.`/`..`，去尾部分隔符但根除外）。
    pub fn clean_posix_path(p: &str) -> String {
        if p.is_empty() {
            return ".".to_string();
        }
        let rooted = p.starts_with('/');
        let mut stack: Vec<&str> = Vec::new();
        for seg in p.split('/') {
            if seg.is_empty() || seg == "." {
                continue;
            }
            if seg == ".." {
                if let Some(&top) = stack.last() {
                    if top != ".." {
                        stack.pop();
                        continue;
                    }
                }
                if !rooted {
                    stack.push("..");
                }
            } else {
                stack.push(seg);
            }
        }
        let joined = stack.join("/");
        if rooted {
            if joined.is_empty() {
                "/".to_string()
            } else {
                format!("/{joined}")
            }
        } else if joined.is_empty() {
            ".".to_string()
        } else {
            joined
        }
    }

    /// `filepath.IsAbs(p) && filepath.Clean(p) == p` 在 Unix/POSIX 下的等价判定；`forbid_backslash` 对应 WSL 约束。
    pub fn is_clean_posix_abs(p: &str, forbid_backslash: bool) -> bool {
        if !p.starts_with('/') || clean_posix_path(p) != p {
            return false;
        }
        if forbid_backslash && p.contains('\\') {
            return false;
        }
        !p.contains(['\x00', '\r', '\n'])
    }

    fn is_clean_windows_segments(rest: &str, allow_empty_root: bool) -> bool {
        if rest.is_empty() {
            return allow_empty_root;
        }
        for seg in rest.split('\\') {
            if seg.is_empty() || seg == "." || seg == ".." {
                return false;
            }
        }
        true
    }

    /// Windows `filepath.IsAbs && filepath.Clean == p` 等价判定（`filepath.Clean` 会把 `/` 归一为 `\`，因此含 `/` 的路径不满足 Clean==p）。
    pub fn is_clean_windows_abs(p: &str) -> bool {
        if p.contains('/') || p.contains(['\x00', '\r', '\n']) {
            return false;
        }
        let b = p.as_bytes();
        if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' {
            return is_clean_windows_segments(&p[3..], true);
        }
        if let Some(rest) = p.strip_prefix("\\\\?\\") {
            if let Some(unc) = rest.strip_prefix("UNC\\") {
                let comps: Vec<&str> = unc.split('\\').collect();
                if comps.len() < 2 || comps[0].is_empty() || comps[1].is_empty() {
                    return false;
                }
                let tail = comps[2..].join("\\");
                return is_clean_windows_segments(&tail, true);
            }
            if rest.len() >= 3 && rest.as_bytes()[0].is_ascii_alphabetic() && rest.as_bytes()[1] == b':' && rest.as_bytes()[2] == b'\\' {
                return is_clean_windows_segments(&rest[3..], true);
            }
            return false;
        }
        if let Some(unc) = p.strip_prefix("\\\\") {
            let comps: Vec<&str> = unc.split('\\').collect();
            if comps.len() < 2 || comps[0].is_empty() || comps[1].is_empty() {
                return false;
            }
            // Go Windows Clean 对 UNC 根 `\\server\share\` 也去掉尾部分隔符（返回 `\\server\share`），因此带尾 `\` 不满足 Clean==p。
            if comps.len() == 2 {
                return true;
            }
            let rest = comps[2..].join("\\");
            return is_clean_windows_segments(&rest, false);
        }
        false
    }

    /// Windows 设备保留名（`CON/PRN/AUX/NUL/COM1..9/LPT1..9`，含带扩展名 `CON.txt`，大小写不敏感）。
    pub fn is_reserved_windows_component(name: &str) -> bool {
        let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
        if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
            return true;
        }
        if let Some(num) = stem.strip_prefix("COM") {
            return matches!(num.as_bytes(), [b'1'..=b'9']);
        }
        if let Some(num) = stem.strip_prefix("LPT") {
            return matches!(num.as_bytes(), [b'1'..=b'9']);
        }
        false
    }

    fn has_forbidden_windows_chars(seg: &str) -> bool {
        seg.chars().any(|c| matches!(c, '<' | '>' | '"' | '|' | '?' | '*') || (c as u32) < 0x20 || c == '\x7f')
    }

    /// 参数化 `TargetOs` 完整路径安全契约：规则与宿主 OS 解耦，可在任意平台纯函数验证。
    pub fn validate_path_for_os(p: &str, os: TargetOs) -> RelocateResult<()> {
        if p.is_empty() {
            return Err(RelocateError::InvalidPath("empty path".into()));
        }
        match os {
            TargetOs::Windows => {
                let extended = p.starts_with("\\\\?\\");
                let utf16_len = p.encode_utf16().count();
                if extended {
                    if utf16_len > WINDOWS_EXTENDED_MAX_PATH {
                        return Err(RelocateError::InvalidPath(format!("extended path exceeds {WINDOWS_EXTENDED_MAX_PATH} UTF-16 units")));
                    }
                } else if utf16_len > WINDOWS_MAX_PATH {
                    return Err(RelocateError::InvalidPath(format!("path exceeds MAX_PATH={WINDOWS_MAX_PATH} UTF-16 units")));
                }
                if !is_clean_windows_abs(p) {
                    return Err(RelocateError::InvalidPath("not a clean absolute Windows path".into()));
                }
                let body = if extended {
                    let rest = &p[4..];
                    if let Some(unc) = rest.strip_prefix("UNC\\") {
                        let mut it = unc.split('\\');
                        let _server = it.next();
                        let _share = it.next();
                        it.collect::<Vec<_>>().join("\\")
                    } else {
                        rest.get(3..).unwrap_or("").to_string()
                    }
                } else if let Some(unc) = p.strip_prefix("\\\\") {
                    let mut it = unc.split('\\');
                    let _server = it.next();
                    let _share = it.next();
                    it.collect::<Vec<_>>().join("\\")
                } else {
                    p.get(3..).unwrap_or("").to_string()
                };
                if body.is_empty() {
                    return Err(RelocateError::InvalidPath("project root drive/share directory is not allowed as relocation cwd".into()));
                }
                for seg in body.split('\\') {
                    if seg.ends_with('.') || seg.ends_with(' ') {
                        return Err(RelocateError::InvalidPath(format!("component has trailing dot or space: {seg:?}")));
                    }
                    if seg.contains(':') {
                        return Err(RelocateError::InvalidPath(format!("ADS or embedded colon forbidden: {seg:?}")));
                    }
                    if is_reserved_windows_component(seg) {
                        return Err(RelocateError::InvalidPath(format!("Windows reserved component name: {seg:?}")));
                    }
                    if has_forbidden_windows_chars(seg) {
                        return Err(RelocateError::InvalidPath(format!("component contains forbidden characters: {seg:?}")));
                    }
                    if seg.encode_utf16().count() > UNIX_NAME_MAX {
                        return Err(RelocateError::InvalidPath(format!("component exceeds 255 UTF-16 units: {seg:?}")));
                    }
                }
                Ok(())
            }
            TargetOs::Linux | TargetOs::Macos => {
                if p == "/" {
                    return Err(RelocateError::InvalidPath("filesystem root / is not a project directory".into()));
                }
                if !is_clean_posix_abs(p, false) {
                    return Err(RelocateError::InvalidPath("not a clean absolute POSIX path".into()));
                }
                let max_path = if os == TargetOs::Linux { LINUX_PATH_MAX } else { MACOS_PATH_MAX };
                if p.len() > max_path {
                    return Err(RelocateError::InvalidPath(format!("path exceeds PATH_MAX={max_path}")));
                }
                for seg in p.split('/').filter(|s| !s.is_empty()) {
                    if seg.len() > UNIX_NAME_MAX {
                        return Err(RelocateError::InvalidPath(format!("component exceeds NAME_MAX={UNIX_NAME_MAX}")));
                    }
                    if seg.bytes().any(|b| b < 0x20 || b == 0x7f) {
                        return Err(RelocateError::InvalidPath("path component contains ASCII control character".into()));
                    }
                }
                Ok(())
            }
        }
    }

    /// 宿主原生 `filepath.IsAbs && filepath.Clean == p` + 无 `\x00\r\n` 校验（对齐上游 `relocationPaths`）。
    pub fn host_is_clean_abs(p: &str) -> bool {
        if cfg!(windows) {
            is_clean_windows_abs(p)
        } else {
            is_clean_posix_abs(p, false)
        }
    }

    /// 上游 `relocationPaths`：校验 from/to 是干净绝对路径、无 `\x00\r\n`、WSL 下无 `\`，且 slug ≤200 且大小写不折叠后不相同。
    pub fn validate_relocation_paths(from: &str, to: &str, wsl: &str) -> RelocateResult<(String, String)> {
        for p in [from, to] {
            let valid = if wsl.is_empty() { host_is_clean_abs(p) } else { is_clean_posix_abs(p, true) };
            if !valid || p.contains(['\x00', '\r', '\n']) {
                return Err(RelocateError::InvalidPath("use a clean absolute project path, without a trailing separator".into()));
            }
        }
        let from_slug = super::project_key::claude_project_name(from)?;
        let to_slug = super::project_key::claude_project_name(to)?;
        if from_slug.eq_ignore_ascii_case(&to_slug) {
            return Err(RelocateError::SameProjectStore);
        }
        Ok((from_slug, to_slug))
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct WslHome {
        pub distro: String,
        pub home: String,
        pub running: bool,
    }

    /// 提取 UNC 卷根（Go `filepath.VolumeName` 对 UNC 路径返回 `\\server\share`）。非 UNC 返回 None。
    pub fn unc_volume_name(home: &str) -> Option<String> {
        let norm = home.replace('/', "\\");
        let rest = norm.strip_prefix("\\\\")?;
        let mut parts = rest.split('\\');
        let server = parts.next().filter(|s| !s.is_empty())?;
        let share = parts.next().filter(|s| !s.is_empty())?;
        Some(format!("\\\\{server}\\{share}"))
    }

    /// `claudeRelocationRoot`：WSL 项目必须在同一运行中的 distro 内解释路径，并打开到该 distro 的 UNC 文件系统卷。
    pub fn wsl_root_and_target(wsl: &str, to: &str, homes: &[WslHome], local_claude_dir: &Path) -> RelocateResult<(PathBuf, PathBuf)> {
        if wsl.is_empty() {
            return Ok((local_claude_dir.to_path_buf(), PathBuf::from(to)));
        }
        for h in homes {
            if h.distro != wsl {
                continue;
            }
            if !h.running {
                return Err(RelocateError::WslError("start the WSL distribution before relocating sessions".into()));
            }
            let volume = unc_volume_name(&h.home).ok_or_else(|| RelocateError::WslError("WSL filesystem root is unavailable".into()))?;
            let home_native = h.home.replace('/', "\\");
            let root = format!("{home_native}\\.claude");
            let to_native = to.replace('/', "\\");
            let target = format!("{volume}{to_native}");
            return Ok((PathBuf::from(root), PathBuf::from(target)));
        }
        Err(RelocateError::WslError("unknown WSL distribution".into()))
    }

    /// WSL 下 `sessions-index.json` 中记录的是 Linux 路径：由 UNC `root` 去掉 UNC `volume` 前缀得到 Linux 根。
    pub fn wsl_index_store_paths(root_str: &str, from_slug: &str, to_slug: &str) -> RelocateResult<(String, String)> {
        let volume = unc_volume_name(root_str).ok_or_else(|| RelocateError::WslError("cannot resolve the WSL index's Linux path".into()))?;
        let stripped = root_str.strip_prefix(&volume).unwrap_or(root_str);
        let linux_root = clean_posix_path(&stripped.replace('\\', "/"));
        let base = linux_root.trim_end_matches('/');
        Ok((
            format!("{base}/projects/{from_slug}"),
            format!("{base}/projects/{to_slug}"),
        ))
    }
}

// ===========================================================================
// 3. Transcript JSONL 与 `sessions-index.json` 精确改写（只改顶层 cwd）
// ===========================================================================
pub mod transcript {
    use super::{go_json_marshal_compact, Path, RelocateError, RelocateResult, CC_MAX_DEPTH};
    use serde_json::Value;
    use std::path::PathBuf;

    /// `relocationCwd`：仅当 `cwd == from` 或以 `from/`、`from\` 为前缀时映射到 `to`；其它项目与外部 worktree 保持不变。
    pub fn relocation_cwd(cwd: &str, from: &str, to: &str) -> (String, bool) {
        if cwd == from {
            return (to.to_string(), true);
        }
        for sep in ['/', '\\'] {
            let prefix = format!("{from}{sep}");
            if cwd.starts_with(&prefix) {
                let tail = &cwd[from.len()..];
                return (format!("{to}{tail}"), true);
            }
        }
        (cwd.to_string(), false)
    }

    /// `relocateClaudeJSONL`：逐行解析非空 JSON 对象，仅改写顶层 `cwd`（及 `type=="relocated"` 行的 `relocatedCwd`）。
    /// 未改写的行保留原始字节；改写行以紧凑 JSON 序列化（对齐 Go `json.Marshal(map)`）。末尾换行与空行保留。
    pub fn relocate_claude_jsonl(b: &[u8], from: &str, to: &str, main: bool, file_label: &str) -> RelocateResult<(Vec<u8>, bool)> {
        let mut out_lines: Vec<Vec<u8>> = Vec::new();
        let mut found = false;
        let mut saw_cwd = false;
        let mut foreign = String::new();
        let mut moved = false;

        for raw_line in b.split(|&c| c == b'\n') {
            if raw_line.iter().all(|c| c.is_ascii_whitespace()) {
                out_lines.push(raw_line.to_vec());
                continue;
            }
            let parsed: Value = serde_json::from_slice(raw_line).map_err(|e| RelocateError::MalformedTranscript {
                file: file_label.to_string(),
                detail: e.to_string(),
            })?;
            let mut row = match parsed {
                Value::Object(m) => m,
                _ => {
                    return Err(RelocateError::MalformedTranscript {
                        file: file_label.to_string(),
                        detail: "JSON value is not an object".into(),
                    })
                }
            };

            let mut key = "cwd";
            if let Some(rel_raw) = row.get("relocatedCwd") {
                let is_relocated_type = matches!(row.get("type"), Some(Value::String(t)) if t == "relocated");
                if is_relocated_type {
                    let rcwd = rel_raw.as_str().ok_or_else(|| RelocateError::MalformedTranscript {
                        file: file_label.to_string(),
                        detail: "relocatedCwd is not a string".into(),
                    })?;
                    let (_, in_project) = relocation_cwd(rcwd, from, to);
                    if main {
                        moved = true;
                        foreign.clear();
                        if !in_project {
                            foreign = rcwd.to_string();
                        }
                    }
                    key = "relocatedCwd";
                }
            }

            let raw_val = match row.get(key) {
                Some(v) => v.clone(),
                None => {
                    out_lines.push(raw_line.to_vec());
                    continue;
                }
            };
            let cwd = raw_val.as_str().ok_or_else(|| RelocateError::MalformedTranscript {
                file: file_label.to_string(),
                detail: format!("{key} is not a string"),
            })?;
            let (next, ok) = relocation_cwd(cwd, from, to);
            if main && !saw_cwd && !moved && !ok {
                foreign = cwd.to_string();
            }
            if key == "cwd" {
                saw_cwd = true;
            }
            if !ok {
                out_lines.push(raw_line.to_vec());
                continue;
            }
            found = true;
            row.insert(key.to_string(), Value::String(next));
            out_lines.push(go_json_marshal_compact(&Value::Object(row)).into_bytes());
        }

        if !foreign.is_empty() {
            return Err(RelocateError::ForeignProjectCwd { file: file_label.to_string(), cwd: foreign });
        }
        let mut out = Vec::new();
        for (i, line) in out_lines.iter().enumerate() {
            if i > 0 {
                out.push(b'\n');
            }
            out.extend_from_slice(line);
        }
        Ok((out, found))
    }

    /// `relocateClaudeIndex`：更新 `originalPath`（必须等于 `from`）、每个 entry 的 `projectPath` 与 `fullPath`。
    pub fn relocate_claude_index(b: &[u8], source: &str, dest: &str, from: &str, to: &str) -> RelocateResult<Vec<u8>> {
        let parsed: Value = serde_json::from_slice(b).map_err(|e| RelocateError::InvalidIndex(e.to_string()))?;
        let mut index = match parsed {
            Value::Object(m) => m,
            _ => return Err(RelocateError::InvalidIndex("root is not an object".into())),
        };

        if let Some(op) = index.get("originalPath").cloned() {
            let p = op.as_str().ok_or_else(|| RelocateError::InvalidIndex("originalPath is not a string".into()))?;
            if p != from {
                return Err(RelocateError::InvalidIndex("Claude sessions index belongs to another project".into()));
            }
            index.insert("originalPath".to_string(), Value::String(to.to_string()));
        }

        match index.get("entries").cloned() {
            Some(Value::Array(arr)) => {
                let mut next_arr = Vec::with_capacity(arr.len());
                for item in arr {
                    let mut entry = match item {
                        Value::Object(m) => m,
                        _ => return Err(RelocateError::InvalidIndex("entry is not an object".into())),
                    };
                    rewrite_index_entry_key(&mut entry, "projectPath", from, to)?;
                    rewrite_index_entry_key(&mut entry, "fullPath", source, dest)?;
                    next_arr.push(Value::Object(entry));
                }
                index.insert("entries".to_string(), Value::Array(next_arr));
            }
            Some(Value::Null) | None => {}
            Some(_) => return Err(RelocateError::InvalidIndex("entries is not an array".into())),
        }
        Ok(go_json_marshal_compact(&Value::Object(index)).into_bytes())
    }

    fn rewrite_index_entry_key(entry: &mut serde_json::Map<String, Value>, key: &str, from_p: &str, to_p: &str) -> RelocateResult<()> {
        if let Some(raw) = entry.get(key).cloned() {
            let p = raw.as_str().ok_or_else(|| RelocateError::InvalidIndex(format!("invalid index {key}")))?;
            let (next, ok) = relocation_cwd(p, from_p, to_p);
            if !ok {
                return Err(RelocateError::InvalidIndex(format!("index {key} is outside the source project")));
            }
            entry.insert(key.to_string(), Value::String(next));
        }
        Ok(())
    }

    /// `ccSubagentSession` 精确路径回溯移植（`ccMaxDepth = 8` 外层 18 步，`subagents` 直接挂在 `projects/` 下时不认作会话目录）。
    pub fn is_subagent_session_path(p: &Path) -> bool {
        let mut d: PathBuf = p.parent().unwrap_or(Path::new("")).to_path_buf();
        for _ in 0..(2 * CC_MAX_DEPTH + 2) {
            let up: PathBuf = match d.parent() {
                Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
                _ => d.clone(),
            };
            let d_base = d.file_name().map(|s| s.to_string_lossy()).unwrap_or_default();
            let up_base = up.file_name().map(|s| s.to_string_lossy()).unwrap_or_default();
            if d_base == "subagents" {
                // Go `filepath.Base(filepath.Dir(up))` = `up.parent()` 的 `file_name`。
                let dir_up_base = up.parent().and_then(Path::file_name).map(|s| s.to_string_lossy()).unwrap_or_default();
                if dir_up_base == "projects" {
                    return false;
                }
                return true;
            }
            if up == d || up_base == "projects" {
                return false;
            }
            d = up;
        }
        false
    }

    fn components_only_file(rel: &str) -> bool {
        !rel.contains('/') && !rel.contains('\\')
    }

    fn parent_base_name(rel: &str) -> String {
        Path::new(rel).parent().and_then(Path::file_name).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    }

    fn base_name(rel: &str) -> String {
        Path::new(rel).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// 与上游 `transform` 的分类完全一致。
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum FileRole {
        MainTranscript,
        SubagentTranscript,
        SessionsIndex,
        OtherUntouched,
    }

    pub fn classify_file_role(rel: &str, source_root: &Path) -> FileRole {
        if components_only_file(rel) && rel.ends_with(".jsonl") {
            return FileRole::MainTranscript;
        }
        let joined = source_root.join(rel);
        let sub = rel.ends_with(".jsonl")
            && is_subagent_session_path(&joined)
            && (parent_base_name(rel) == "subagents" || base_name(rel).starts_with("agent-"));
        if sub {
            return FileRole::SubagentTranscript;
        }
        if rel == "sessions-index.json" {
            return FileRole::SessionsIndex;
        }
        FileRole::OtherUntouched
    }

    /// 对单个文件内容执行迁移变换；`MainTranscript` 返回 `(bytes, true)`（计入 `sessions`）。
    pub fn transform_file(
        rel: &str,
        b: &[u8],
        role: FileRole,
        source_path_for_index: &str,
        dest_path_for_index: &str,
        from_project: &str,
        to_project: &str,
    ) -> RelocateResult<(Vec<u8>, bool)> {
        match role {
            FileRole::MainTranscript => {
                let (next, found) = relocate_claude_jsonl(b, from_project, to_project, true, rel)?;
                if !found {
                    return Err(RelocateError::TranscriptMissingCwd(rel.to_string()));
                }
                Ok((next, true))
            }
            FileRole::SubagentTranscript => {
                let (next, _) = relocate_claude_jsonl(b, from_project, to_project, false, rel)?;
                Ok((next, false))
            }
            FileRole::SessionsIndex => {
                let next = relocate_claude_index(b, source_path_for_index, dest_path_for_index, from_project, to_project)?;
                Ok((next, false))
            }
            FileRole::OtherUntouched => Ok((b.to_vec(), false)),
        }
    }
}

// ===========================================================================
// 4. 运行选项、原子 I/O 辅助、预检与执行
// ===========================================================================

/// 运行配置与可注入环境参数（默认配置零副作用预检；`now` 可注入以便无等待确定性边界测试）。
#[derive(Debug, Clone)]
pub struct RelocateOptions {
    /// 非 WSL 时的 Claude 配置根目录（默认读 `CLAUDE_CONFIG_DIR` 或 `~/.claude`）。WSL 模式由 `wsl_homes` 推导根目录。
    pub claude_dir: Option<PathBuf>,
    pub wsl_homes: Vec<os_contract::WslHome>,
    /// 注入“当前时间”（默认 `SystemTime::now()`）。
    pub now: Option<SystemTime>,
    /// 对齐上游 `ownOff()`（网关托管模式拒绝触碰 agent 文件 → `OwnOff`）。
    pub own_off: bool,
    pub max_files: usize,
    pub max_total_bytes: u64,
    /// 故障注入旋钮（仅用于真实文件系统级灾难恢复验收测试，默认全 false）：
    /// 暂存完成后、复验前向源目录写入一个 1 小时前 mtime 的新文件，验证复验哈希能捕获并发源变更且原文件未动。
    pub fault_touch_during_staging: bool,
    /// 在 `source -> original` 发布前于目标存储路径预创建一个空冲突目录，验证发布拒绝并真实回滚 `original -> source`。
    pub fault_create_dest_before_publish: bool,
}

impl Default for RelocateOptions {
    fn default() -> Self {
        Self {
            claude_dir: None,
            wsl_homes: Vec::new(),
            now: None,
            own_off: false,
            max_files: DEFAULT_MAX_FILES,
            max_total_bytes: DEFAULT_MAX_TOTAL_BYTES,
            fault_touch_during_staging: false,
            fault_create_dest_before_publish: false,
        }
    }
}

/// 上游 `ClaudeRelocation` 输入结构（JSON 字段名对齐 `from`/`to`/`wsl`/`token`）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaudeRelocation {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub wsl: String,
    #[serde(default)]
    pub token: String,
}

/// 上游 `ClaudeRelocationResult` 输出结构（JSON 字段名完全对齐上游）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaudeRelocationResult {
    pub from: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub wsl: String,
    pub sessions: usize,
    pub files: usize,
    pub bytes: u64,
    pub token: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub backup: String,
}

#[derive(Debug, Clone)]
pub(crate) struct PlannedFile {
    rel: PathBuf,
    rel_key: String,
    mtime: SystemTime,
    perms: u32,
}

pub(crate) struct PreviewInternal {
    pub result: ClaudeRelocationResult,
    pub source: PathBuf,
    pub dest: PathBuf,
    pub files: Vec<PlannedFile>,
    pub file_sha256: BTreeMap<String, String>,
    pub index_source: String,
    pub index_dest: String,
}

/// 设置路径 mtime（Windows 目录需 `FILE_WRITE_ATTRIBUTES` 访问权 + `FILE_FLAG_BACKUP_SEMANTICS`，纯 std 实现）。
pub fn set_path_mtime(path: &Path, t: SystemTime) -> RelocateResult<()> {
    let is_dir = fs::symlink_metadata(path).map(|m| m.is_dir()).unwrap_or(false);
    let mut oo = OpenOptions::new();
    oo.read(true);
    if is_dir {
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            oo.access_mode(FILE_WRITE_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
        }
    } else {
        oo.write(true);
    }
    let f = oo.open(path)?;
    f.set_times(FileTimes::new().set_accessed(t).set_modified(t))?;
    Ok(())
}

fn set_unix_permissions(path: &Path, perms: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(perms & 0o777))?;
    }
    #[cfg(not(unix))]
    {
        let _ = (path, perms);
    }
    Ok(())
}

fn meta_unix_perms(meta: &fs::Metadata, is_dir: bool) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o777
    }
    #[cfg(not(unix))]
    {
        if is_dir {
            0o755
        } else if meta.permissions().readonly() {
            0o444
        } else {
            0o666
        }
    }
}

fn go_mode_number(meta: &fs::Metadata) -> u64 {
    if meta.is_dir() {
        (1u64 << 31) | (meta_unix_perms(meta, true) as u64)
    } else {
        meta_unix_perms(meta, false) as u64
    }
}

fn atomic_write_file(path: &Path, data: &[u8], unix_mode: u32) -> RelocateResult<()> {
    let parent = path.parent().ok_or_else(|| RelocateError::Io("path has no parent".into()))?;
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(".{}.tmp-{}", path.file_name().map(|s| s.to_string_lossy()).unwrap_or_default(), random_hex4()));
    {
        let mut f = File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    set_unix_permissions(&tmp, unix_mode)?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(RelocateError::Io(format!("atomic rename failed: {e}")));
    }
    Ok(())
}

pub(crate) fn preview_internal(input: &ClaudeRelocation, opts: &RelocateOptions) -> RelocateResult<PreviewInternal> {
    if opts.own_off {
        return Err(RelocateError::OwnOff);
    }
    let (from_slug, to_slug) = os_contract::validate_relocation_paths(&input.from, &input.to, &input.wsl)?;

    let local_claude = opts.claude_dir.clone().unwrap_or_else(default_claude_config_dir);
    let (root, target_work_dir) = os_contract::wsl_root_and_target(&input.wsl, &input.to, &opts.wsl_homes, &local_claude)?;

    // 上游：目标“项目工作目录”必须已存在且是目录。
    let tmeta = fs::metadata(&target_work_dir).map_err(|_| RelocateError::TargetDirMissing)?;
    if !tmeta.is_dir() {
        return Err(RelocateError::TargetDirMissing);
    }

    let projects = root.join("projects");
    let source = projects.join(&from_slug);
    let dest = projects.join(&to_slug);

    // `projects` 与 `source` 必须存在、是目录且不是符号链接（Lstat 语义）。
    for dir in [&projects, &source] {
        let m = fs::symlink_metadata(dir).map_err(|_| RelocateError::SourceStoreMissingOrSymlink)?;
        if !m.is_dir() || m.file_type().is_symlink() {
            return Err(RelocateError::SourceStoreMissingOrSymlink);
        }
    }
    // 目标存储目录必须完全不存在（连空目录也不允许合并/替换）。
    match fs::symlink_metadata(&dest) {
        Ok(_) => return Err(RelocateError::TargetStoreExists),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(RelocateError::Io(e.to_string())),
    }

    let (index_source, index_dest) = if input.wsl.is_empty() {
        (source.to_string_lossy().into_owned(), dest.to_string_lossy().into_owned())
    } else {
        os_contract::wsl_index_store_paths(&root.to_string_lossy(), &from_slug, &to_slug)?
    };

    // 递归收集所有项（不跟随符号链接目录），按相对路径字典序固定遍历顺序保证哈希确定性。
    let mut all_entries: Vec<(String, PathBuf, PathBuf)> = Vec::new();
    let mut stack: Vec<PathBuf> = vec![source.clone()];
    while let Some(dir) = stack.pop() {
        let mut children: Vec<fs::DirEntry> = fs::read_dir(&dir)?.collect::<Result<Vec<_>, _>>()?;
        children.sort_by_key(|e| e.file_name());
        for entry in children {
            let full = entry.path();
            let rel_p = full.strip_prefix(&source).map_err(|e| RelocateError::Io(e.to_string()))?.to_path_buf();
            let rel_key = rel_p.to_string_lossy().into_owned();
            let is_real_dir = {
                let sm = fs::symlink_metadata(&full)?;
                sm.is_dir() && !sm.file_type().is_symlink()
            };
            if is_real_dir {
                stack.push(full.clone());
            }
            all_entries.push((rel_key, rel_p, full));
        }
    }
    all_entries.sort_by(|a, b| a.0.cmp(&b.0));

    let now = opts.now.unwrap_or_else(SystemTime::now);
    let now_nanos = system_time_unix_nanos(now);
    let active_window_nanos = (ACTIVE_WINDOW_SECS as i128) * 1_000_000_000;

    let mut hasher = Sha256::new();
    hasher.update(format!("{} {} {} {}\n", go_quote(&root.to_string_lossy()), go_quote(&input.from), go_quote(&input.to), go_quote(&input.wsl)).as_bytes());

    let mut sessions = 0usize;
    let mut files_count = 0usize;
    let mut total_bytes = 0u64;
    let mut planned: Vec<PlannedFile> = Vec::new();
    let mut file_sha256: BTreeMap<String, String> = BTreeMap::new();

    let mut ordered: Vec<(String, PathBuf, PathBuf, bool)> = Vec::with_capacity(all_entries.len() + 1);
    ordered.push((".".to_string(), PathBuf::from("."), source.clone(), true));
    for (rel_key, rel_p, full) in all_entries {
        ordered.push((rel_key, rel_p, full, false));
    }

    for (rel_key, rel_p, full, is_root_entry) in ordered {
        let meta = fs::symlink_metadata(&full)?;
        if meta.file_type().is_symlink() || (!meta.is_dir() && !meta.is_file()) {
            return Err(RelocateError::SymlinkOrSpecialFile(rel_key));
        }
        let mtime = meta.modified()?;
        let age_nanos = now_nanos - system_time_unix_nanos(mtime);
        if age_nanos < active_window_nanos {
            return Err(RelocateError::ActiveProject {
                path: full.to_string_lossy().into_owned(),
                age_millis: age_nanos / 1_000_000,
            });
        }

        let mode_num = go_mode_number(&meta);
        hasher.update(format!("{} {} {} {}\n", go_quote(&rel_key), meta.len(), system_time_unix_nanos(mtime), mode_num).as_bytes());

        if meta.is_dir() {
            continue;
        }

        let content = fs::read(&full)?;
        hasher.update(&content);
        files_count += 1;
        total_bytes += content.len() as u64;
        if files_count > opts.max_files {
            return Err(RelocateError::BudgetExceeded(format!("file count exceeds max_files={}", opts.max_files)));
        }
        if total_bytes > opts.max_total_bytes {
            return Err(RelocateError::BudgetExceeded(format!("total bytes exceeds max_total_bytes={}", opts.max_total_bytes)));
        }

        let role = transcript::classify_file_role(&rel_key, &source);
        let (_, is_main) = transcript::transform_file(&rel_key, &content, role, &index_source, &index_dest, &input.from, &input.to)?;
        if is_main {
            sessions += 1;
        }
        if !is_root_entry {
            planned.push(PlannedFile { rel: rel_p, rel_key: rel_key.clone(), mtime, perms: meta_unix_perms(&meta, false) });
            file_sha256.insert(rel_key, sha256_hex(&content));
        }
    }

    if sessions == 0 {
        return Err(RelocateError::NoSessionsFound);
    }

    let token = hex_lower(&hasher.finalize());
    Ok(PreviewInternal {
        result: ClaudeRelocationResult {
            from: input.from.clone(),
            to: input.to.clone(),
            wsl: input.wsl.clone(),
            sessions,
            files: files_count,
            bytes: total_bytes,
            token,
            backup: String::new(),
        },
        source,
        dest,
        files: planned,
        file_sha256,
        index_source,
        index_dest,
    })
}

/// 第一阶段：只读预览/预检（`token` 入参被忽略，恒不写盘、不创建 `magpie-relocations` 目录）。
pub fn preview_claude_relocation(input: &ClaudeRelocation, opts: &RelocateOptions) -> RelocateResult<ClaudeRelocationResult> {
    let mut clean = input.clone();
    clean.token = String::new();
    Ok(preview_internal(&clean, opts)?.result)
}

/// `publishClaudeRelocation`：同文件系统原子改名发布 `source -> original` 与 `staged -> dest`。
/// 发布第二步任何失败都立即逆序补偿把 `original` 移回 `source`；若补偿也失败，错误显式携带 `backup` 与 `original` 路径。
pub fn publish_claude_relocation(source: &Path, dest: &Path, backup: &Path) -> RelocateResult<()> {
    let original = backup.join("original");
    let stage = backup.join("staged");

    if let Err(e) = fs::rename(source, &original) {
        return Err(RelocateError::PublishFailed {
            backup: backup.to_path_buf(),
            detail: format!("rename source to original backup failed (source untouched): {e}"),
        });
    }

    let pub_result: Result<(), String> = (|| {
        match fs::symlink_metadata(dest) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                fs::rename(&stage, dest).map_err(|e| format!("rename staged to destination failed: {e}"))
            }
            Ok(_) => Err("target storage appeared during relocation (refusing to replace existing directory)".to_string()),
            Err(e) => Err(format!("lstat target storage failed: {e}")),
        }
    })();

    if let Err(pub_err) = pub_result {
        let restore = fs::rename(&original, source);
        let detail = match restore {
            Ok(()) => format!("{pub_err}; original source restored atomically from backup"),
            Err(re) => format!(
                "{pub_err}; CRITICAL: restore original to source also failed ({re}); byte-for-byte original remains at {} and manifest at {}",
                original.display(),
                backup.join("manifest.json").display()
            ),
        };
        return Err(RelocateError::PublishFailed { backup: backup.to_path_buf(), detail });
    }
    Ok(())
}

/// 第二阶段：确认执行迁移（强制校验 `input.token` 与现场重算指纹一致 + 暂存后二次哈希复验 + 崩溃安全 manifest + 原子发布/回滚）。
pub fn execute_claude_relocation(input: &ClaudeRelocation, opts: &RelocateOptions) -> RelocateResult<ClaudeRelocationResult> {
    if input.token.trim().is_empty() {
        return Err(RelocateError::TokenMalformed("execute requires non-empty preview token".into()));
    }
    let p = preview_internal(input, opts)?;
    if input.token != p.result.token {
        return Err(RelocateError::TokenMismatch);
    }

    let backup_root = p.source.parent().and_then(Path::parent).unwrap_or(&p.source).join("magpie-relocations");
    fs::create_dir_all(&backup_root)?;
    let brm = fs::symlink_metadata(&backup_root)?;
    if !brm.is_dir() || brm.file_type().is_symlink() {
        return Err(RelocateError::Io("backup location is not a regular directory".into()));
    }

    let mut backup: Option<PathBuf> = None;
    for _ in 0..32 {
        let candidate = backup_root.join(format!("project-{}", random_hex4()));
        match fs::create_dir(&candidate) {
            Ok(()) => {
                backup = Some(candidate);
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(RelocateError::Io(e.to_string())),
        }
    }
    let backup = backup.ok_or_else(|| RelocateError::Io("cannot allocate unique backup directory".into()))?;

    let stage_result = (|| -> RelocateResult<()> {
        let stage = backup.join("staged");
        fs::create_dir(&stage)?;
        for pf in &p.files {
            let src_file = p.source.join(&pf.rel);
            let b = fs::read(&src_file)?;
            let role = transcript::classify_file_role(&pf.rel_key, &p.source);
            let (next_b, _) = transcript::transform_file(&pf.rel_key, &b, role, &p.index_source, &p.index_dest, &input.from, &input.to)?;
            let target_file = stage.join(&pf.rel);
            if let Some(parent) = target_file.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&target_file, &next_b)?;
            set_unix_permissions(&target_file, pf.perms)?;
            set_path_mtime(&target_file, pf.mtime)?;
        }
        let mut dirs: Vec<PathBuf> = Vec::new();
        let mut dst_stack = vec![stage.clone()];
        while let Some(d) = dst_stack.pop() {
            for e in fs::read_dir(&d)? {
                let p2 = e?.path();
                if p2.is_dir() {
                    dst_stack.push(p2.clone());
                    dirs.push(p2);
                }
            }
        }
        dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
        for d in dirs {
            let rel_d = d.strip_prefix(&stage).unwrap_or(Path::new(""));
            let src_d = p.source.join(rel_d);
            if let Ok(m) = fs::metadata(&src_d) {
                if let Ok(t) = m.modified() {
                    let _ = set_path_mtime(&d, t);
                }
            }
        }

        if opts.fault_touch_during_staging {
            let extra = p.source.join(format!("fault-added-{}.txt", random_hex4()));
            fs::write(&extra, b"staged-race")?;
            let aged = (opts.now.unwrap_or_else(SystemTime::now)) - Duration::from_secs(3600);
            set_path_mtime(&extra, aged)?;
            set_path_mtime(&p.source, aged)?;
        }

        // 上游第 405–414 行：动任何原始文件之前，重新执行只读预检并核对指纹。
        let mut clean = input.clone();
        clean.token = String::new();
        let fresh = preview_internal(&clean, opts)?;
        if fresh.result.token != p.result.token {
            return Err(RelocateError::PlanChangedDuringStaging);
        }

        let manifest_val = json!({
            "from": p.source.to_string_lossy(),
            "to": p.dest.to_string_lossy(),
            "projectFrom": input.from,
            "projectTo": input.to,
            "original": backup.join("original").to_string_lossy(),
            "preview": p.result,
            "fileSha256": p.file_sha256,
        });
        let manifest_bytes = serde_json::to_vec_pretty(&manifest_val).map_err(|e| RelocateError::Io(e.to_string()))?;
        atomic_write_file(&backup.join("manifest.json"), &manifest_bytes, 0o600)?;

        if opts.fault_create_dest_before_publish {
            fs::create_dir(&p.dest).map_err(|e| RelocateError::Io(format!("fault injection create dest failed: {e}")))?;
        }
        Ok(())
    })();

    if let Err(e) = stage_result {
        // 若发布尚未开始（源目录仍在原处且未改名进 original），安全清理未发布的暂存目录。
        if p.source.exists() && !backup.join("original").exists() {
            let _ = fs::remove_dir_all(&backup);
        }
        return Err(e);
    }

    publish_claude_relocation(&p.source, &p.dest, &backup)?;

    let mut out = p.result.clone();
    out.backup = backup.to_string_lossy().into_owned();
    Ok(out)
}

// ===========================================================================
// 5. 增强 HMAC-SHA256 两段签名令牌与跨进程一次性消费台账
// ===========================================================================
pub mod token {
    use super::{hex_lower, RelocateError, RelocateResult};
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine as _;
    use hmac::{Hmac, Mac};
    use rand_core::{OsRng, RngCore};
    use serde::{Deserialize, Serialize};
    use sha2::Sha256;
    use std::collections::BTreeMap;
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, Write};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    pub const RELOCATE_TOKEN_OP: &str = "claude-project-relocate";
    pub const DEFAULT_TOKEN_TTL_SECS: i64 = 600;
    pub const DEFAULT_MAX_FUTURE_SKEW_SECS: i64 = 60;

    /// HMAC 签名密钥（Debug 输出自动脱敏，绝不打印密钥字节）。
    #[derive(Clone)]
    pub struct SigningKey(pub [u8; 32]);

    impl std::fmt::Debug for SigningKey {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("SigningKey(<redacted-32-bytes>)")
        }
    }

    impl SigningKey {
        pub fn generate() -> Self {
            let mut rng = OsRng;
            let mut b = [0u8; 32];
            rng.fill_bytes(&mut b);
            Self(b)
        }
        pub fn from_bytes(b: [u8; 32]) -> Self {
            Self(b)
        }
    }

    /// 签名令牌负载：绑定操作类型、from/to/wsl、`plan_hash`（源全量文件指纹）与 `iat/exp/jti`。
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct RelocateTokenPayload {
        pub token_id: String,
        pub jti: String,
        pub plan_hash: String,
        pub from: String,
        pub to: String,
        pub wsl: String,
        pub iat: i64,
        pub exp: i64,
        pub op: String,
    }

    pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
        if a.len() != b.len() {
            return false;
        }
        let mut diff: u8 = 0;
        for (x, y) in a.iter().zip(b.iter()) {
            diff |= x ^ y;
        }
        diff == 0
    }

    fn compute_mac(key: &SigningKey, msg: &[u8]) -> Vec<u8> {
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&key.0).expect("HMAC-SHA256 accepts 32-byte key");
        mac.update(msg);
        mac.finalize().into_bytes().to_vec()
    }

    /// 两段格式：`base64url_no_pad(payload_json).base64url_no_pad(hmac_sha256)`。
    pub fn issue_signed_token(key: &SigningKey, payload: &RelocateTokenPayload) -> RelocateResult<String> {
        if payload.exp <= payload.iat {
            return Err(RelocateError::TokenMalformed("exp must be greater than iat".into()));
        }
        if payload.plan_hash.is_empty() || payload.jti.is_empty() {
            return Err(RelocateError::TokenMalformed("plan_hash and jti must be non-empty".into()));
        }
        let raw = serde_json::to_vec(payload).map_err(|e| RelocateError::TokenMalformed(e.to_string()))?;
        let b64 = URL_SAFE_NO_PAD.encode(raw);
        let tag = compute_mac(key, b64.as_bytes());
        Ok(format!("{b64}.{}", URL_SAFE_NO_PAD.encode(tag)))
    }

    /// 纯签名与格式校验（不查时间与消费台账，便于单独测试密码学属性）。
    pub fn verify_signed_token_signature(key: &SigningKey, token: &str) -> RelocateResult<RelocateTokenPayload> {
        let mut parts = token.split('.');
        let seg1 = parts.next().unwrap_or("");
        let seg2 = parts.next();
        if seg2.is_none() || parts.next().is_some() || seg1.is_empty() {
            return Err(RelocateError::TokenMalformed("expected base64url(payload).base64url(hmac) two segments".into()));
        }
        let seg2 = seg2.unwrap_or("");
        let body = URL_SAFE_NO_PAD.decode(seg1).map_err(|_| RelocateError::TokenMalformed("payload base64url decode failed".into()))?;
        let sig = URL_SAFE_NO_PAD.decode(seg2).map_err(|_| RelocateError::TokenMalformed("signature base64url decode failed".into()))?;
        let expected = compute_mac(key, seg1.as_bytes());
        if !constant_time_eq(&expected, &sig) {
            return Err(RelocateError::TokenSignatureInvalid);
        }
        serde_json::from_slice::<RelocateTokenPayload>(&body).map_err(|e| RelocateError::TokenMalformed(format!("payload JSON invalid: {e}")))
    }

    struct LockFileGuard {
        // 持有打开的句柄直到 Drop 时显式关闭，避免 Windows 在临界区内文件处于 delete-pending 状态。
        file: Option<File>,
        path: PathBuf,
    }
    impl Drop for LockFileGuard {
        fn drop(&mut self) {
            drop(self.file.take());
            // 删除失败时有限重试（防 Windows 句柄关闭延迟），锁文件残留也有 120s 陈旧回收兜底。
            for _ in 0..10 {
                match fs::remove_file(&self.path) {
                    Ok(()) => break,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => break,
                    Err(_) => std::thread::sleep(Duration::from_millis(2)),
                }
            }
        }
    }

    fn acquire_lock_file(path: &Path, timeout: Duration) -> RelocateResult<LockFileGuard> {
        let start = Instant::now();
        loop {
            match OpenOptions::new().write(true).create_new(true).open(path) {
                Ok(mut f) => {
                    let _ = writeln!(f, "pid={}", std::process::id());
                    let _ = f.sync_all();
                    return Ok(LockFileGuard { file: Some(f), path: path.to_path_buf() });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists || e.kind() == io::ErrorKind::PermissionDenied => {
                    // Windows 上其他进程刚删除锁文件但句柄尚未完全关闭时，create_new 会返回 PermissionDenied(delete-pending)，属于可重试瞬态。
                    if e.kind() == io::ErrorKind::PermissionDenied {
                        if start.elapsed() > timeout {
                            return Err(RelocateError::Io(format!("timed out acquiring token ledger lock at {}", path.display())));
                        }
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    if let Ok(meta) = fs::metadata(path) {
                        if let Ok(mod_t) = meta.modified() {
                            if let Ok(age) = SystemTime::now().duration_since(mod_t) {
                                if age > Duration::from_secs(120) {
                                    let _ = fs::remove_file(path);
                                    continue;
                                }
                            }
                        }
                    }
                    if start.elapsed() > timeout {
                        return Err(RelocateError::Io(format!("timed out acquiring token ledger lock at {}", path.display())));
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) => return Err(RelocateError::Io(format!("open lock file failed: {e}"))),
            }
        }
    }

    /// 令牌颁发/校验权威：持有签名密钥与消费台账目录，支持注入固定时钟便于过期边界纯函数测试。
    pub struct RelocateTokenAuthority {
        key: SigningKey,
        ledger_dir: PathBuf,
        pub ttl_secs: i64,
        pub max_future_skew_secs: i64,
        clock: Arc<Mutex<Option<i64>>>,
    }

    impl RelocateTokenAuthority {
        pub fn new(key: SigningKey, ledger_dir: PathBuf, ttl_secs: i64) -> Self {
            Self {
                key,
                ledger_dir,
                ttl_secs,
                max_future_skew_secs: DEFAULT_MAX_FUTURE_SKEW_SECS,
                clock: Arc::new(Mutex::new(None)),
            }
        }

        /// 设置/清除固定时钟覆盖（`Some(t)` 时 `now_unix()` 恒返回 `t`）。
        pub fn set_fixed_now(&self, fixed: Option<i64>) {
            if let Ok(mut guard) = self.clock.lock() {
                *guard = fixed;
            }
        }

        pub fn now_unix(&self) -> i64 {
            if let Ok(guard) = self.clock.lock() {
                if let Some(t) = *guard {
                    return t;
                }
            }
            SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
        }

        pub fn ledger_dir(&self) -> &Path {
            &self.ledger_dir
        }

        /// 依据一阶段预检结果签发两段式签名确认令牌（绑定源全量文件指纹 `plan.token`）。
        pub fn issue_for_preview(&self, plan: &super::ClaudeRelocationResult) -> RelocateResult<String> {
            let now = self.now_unix();
            let payload = RelocateTokenPayload {
                token_id: format!("reloc-{}", uuid::Uuid::new_v4().simple()),
                jti: uuid::Uuid::new_v4().simple().to_string(),
                plan_hash: plan.token.clone(),
                from: plan.from.clone(),
                to: plan.to.clone(),
                wsl: plan.wsl.clone(),
                iat: now,
                exp: now + self.ttl_secs,
                op: RELOCATE_TOKEN_OP.to_string(),
            };
            issue_signed_token(&self.key, &payload)
        }

        /// 二阶段校验：签名常数时间比对、op 绑定、`exp` 严格过期（`now >= exp` 拒绝）、`iat` 未来漂移、
        /// `plan_hash` 与当前源指纹一致（防 TOCTOU）、`from/to/wsl` 精确绑定。本函数只读校验，不消费 `jti`。
        fn verify_claims_common(
            &self,
            token_str: &str,
            expected_from: &str,
            expected_to: &str,
            expected_wsl: &str,
            now_unix: i64,
        ) -> RelocateResult<RelocateTokenPayload> {
            let payload = verify_signed_token_signature(&self.key, token_str)?;
            if payload.op != RELOCATE_TOKEN_OP {
                return Err(RelocateError::TokenWrongOp(payload.op));
            }
            if now_unix >= payload.exp {
                return Err(RelocateError::TokenExpired);
            }
            if payload.iat > now_unix.saturating_add(self.max_future_skew_secs) {
                return Err(RelocateError::TokenNotYetValid);
            }
            if payload.from != expected_from || payload.to != expected_to || payload.wsl != expected_wsl {
                return Err(RelocateError::TokenMismatch);
            }
            Ok(payload)
        }

        /// 仅校验令牌自身声明（签名、op、exp/iat 时间、from/to/wsl 绑定），不要求源目录仍存在于磁盘。
        pub fn verify_claims_for_execute(
            &self,
            token_str: &str,
            expected_from: &str,
            expected_to: &str,
            expected_wsl: &str,
            now_unix: i64,
        ) -> RelocateResult<RelocateTokenPayload> {
            self.verify_claims_common(token_str, expected_from, expected_to, expected_wsl, now_unix)
        }

        pub fn verify_for_execute(
            &self,
            token_str: &str,
            expected_plan_hash: &str,
            expected_from: &str,
            expected_to: &str,
            expected_wsl: &str,
            now_unix: i64,
        ) -> RelocateResult<RelocateTokenPayload> {
            let payload = self.verify_claims_common(token_str, expected_from, expected_to, expected_wsl, now_unix)?;
            if payload.plan_hash != expected_plan_hash {
                return Err(RelocateError::TokenMismatch);
            }
            Ok(payload)
        }

        /// 只读查询 `jti` 是否已消费（在跨进程锁内读台账，损坏台账 fail-closed；不修改文件、不做保留清理）。
        pub fn is_jti_consumed(&self, jti: &str) -> RelocateResult<bool> {
            fs::create_dir_all(&self.ledger_dir)?;
            let lock_path = self.ledger_dir.join(".consume.lock");
            let _guard = acquire_lock_file(&lock_path, Duration::from_secs(15))?;
            let ledger_path = self.ledger_dir.join("consumed-jti.json");
            match fs::read(&ledger_path) {
                Ok(bytes) => {
                    let map: BTreeMap<String, i64> = serde_json::from_slice(&bytes)
                        .map_err(|e| RelocateError::TokenMalformed(format!("corrupt consumed-jti ledger (fail-closed): {e}")))?;
                    Ok(map.contains_key(jti))
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
                Err(e) => Err(RelocateError::Io(e.to_string())),
            }
        }

        /// 原子消费 `jti`：跨进程 `create_new` 锁文件 + 台账原子写替换 + 损坏台账 fail-closed。
        /// 多线程/多进程并发消费同一 `jti` 恰好只有 1 个调用返回 `Ok(())`，其余返回 `TokenAlreadyConsumed`。
        pub fn consume_jti_once(&self, payload: &RelocateTokenPayload) -> RelocateResult<()> {
            // 硬护栏：已过期 token 绝不写入消费台账（否则其 exp 会被保留清理立即剪掉，造成“可无限重放”漏洞）。
            let now_check = self.now_unix();
            if now_check >= payload.exp {
                return Err(RelocateError::TokenExpired);
            }
            fs::create_dir_all(&self.ledger_dir)?;
            let lock_path = self.ledger_dir.join(".consume.lock");
            let _guard = acquire_lock_file(&lock_path, Duration::from_secs(15))?;

            let ledger_path = self.ledger_dir.join("consumed-jti.json");
            let mut map: BTreeMap<String, i64> = match fs::read(&ledger_path) {
                Ok(bytes) => serde_json::from_slice(&bytes)
                    .map_err(|e| RelocateError::TokenMalformed(format!("corrupt consumed-jti ledger (fail-closed): {e}")))?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
                Err(e) => return Err(RelocateError::Io(e.to_string())),
            };

            let now = self.now_unix();
            map.retain(|_, exp| *exp >= now - 3600);

            if map.contains_key(&payload.jti) {
                return Err(RelocateError::TokenAlreadyConsumed);
            }
            map.insert(payload.jti.clone(), payload.exp);

            let bytes = serde_json::to_vec_pretty(&map).map_err(|e| RelocateError::Io(e.to_string()))?;
            let tmp = self.ledger_dir.join(format!(".consumed-jti.tmp-{}.json", hex_lower(&uuid::Uuid::new_v4().as_bytes()[..4])));
            {
                let mut f = File::create(&tmp)?;
                f.write_all(&bytes)?;
                f.sync_all()?;
            }
            if let Err(e) = fs::rename(&tmp, &ledger_path) {
                let _ = fs::remove_file(&tmp);
                return Err(RelocateError::Io(format!("atomic ledger replace failed: {e}")));
            }
            Ok(())
        }
    }
}

/// 使用 HMAC 签名令牌执行迁移（高阶两段式入口）：
/// 1. 只读重算源指纹得到当前 `plan.token`；
/// 2. 校验签名令牌并核对 `plan_hash/from/to/wsl/exp/iat`（源任何变化 → `TokenMismatch`）；
/// 3. 原子消费 `jti`（并发/重放 → `TokenAlreadyConsumed`，失败者绝不触碰任何用户文件）；
/// 4. 调用上游语义执行器做二次源指纹核对与暂存后复验并提交。
pub fn execute_claude_relocation_signed(
    base_input: &ClaudeRelocation,
    signed_token: &str,
    authority: &token::RelocateTokenAuthority,
    opts: &RelocateOptions,
) -> RelocateResult<ClaudeRelocationResult> {
    let now = authority.now_unix();
    // 1. 先校验令牌自身签名/过期/op/路径绑定（即使迁移已完成源目录已移走，重放也能确定性识别）。
    let payload = authority.verify_claims_for_execute(
        signed_token,
        &base_input.from,
        &base_input.to,
        &base_input.wsl,
        now,
    )?;
    // 2. 快速重放拦截（已消费 jti 立即拒绝，无需源目录仍存在）。
    if authority.is_jti_consumed(&payload.jti)? {
        return Err(RelocateError::TokenAlreadyConsumed);
    }
    // 3. 只读计算当前源指纹并比对令牌绑定的 plan_hash（防 TOCTOU）。
    let plan = preview_claude_relocation(base_input, opts)?;
    if payload.plan_hash != plan.token {
        return Err(RelocateError::TokenMismatch);
    }
    // 4. 跨进程锁内原子消费 jti（并发提交者在此裁决，只有 1 个能成功）。
    authority.consume_jti_once(&payload)?;

    let mut in2 = base_input.clone();
    in2.token = plan.token;
    execute_claude_relocation(&in2, opts)
}

// ===========================================================================
// 6. 安全手动 Undo、中断检查/恢复、备份完整性核验
// ===========================================================================

/// 手动 Undo 结果：`preserved_continued_dir` 为迁移后目标目录中**已继续产生的对话**被移出 `projects` 后保留的位置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoReport {
    pub restored_source: String,
    pub preserved_continued_dir: Option<String>,
    pub original_backup: String,
}

fn read_manifest_object(backup_dir: &Path) -> RelocateResult<serde_json::Map<String, Value>> {
    let bytes = fs::read(backup_dir.join("manifest.json")).map_err(|e| RelocateError::UndoRefused(format!("manifest.json unreadable: {e}")))?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|e| RelocateError::UndoRefused(format!("manifest.json invalid JSON: {e}")))?;
    match v {
        Value::Object(m) => Ok(m),
        _ => Err(RelocateError::UndoRefused("manifest.json root is not an object".into())),
    }
}

fn manifest_str(m: &serde_json::Map<String, Value>, key: &str) -> Option<String> {
    m.get(key).and_then(Value::as_str).map(|s| s.to_string())
}

/// 安全手动 Undo（对齐 `docs/session-relocation.md` Recovery 契约）：
/// - 绝不覆盖已存在的源存储目录 `manifest.from`；
/// - 先把当前目标存储目录 `manifest.to` 整体移出 `projects` 到 `<backup>/continued-*`（即使对话已继续也原样保留，绝不删除新对话）；
/// - 再把 `original` 移回 `manifest.from`；第二步失败时立即把 `continued-*` 移回 `to` 回滚，绝不造成双份 Session ID 或数据丢失。
pub fn undo_claude_relocation(backup_dir: &Path, opts: &RelocateOptions) -> RelocateResult<UndoReport> {
    if opts.own_off {
        return Err(RelocateError::OwnOff);
    }
    let manifest = read_manifest_object(backup_dir)?;
    let source_str = manifest_str(&manifest, "from").ok_or_else(|| RelocateError::UndoRefused("manifest missing from".into()))?;
    let dest_str = manifest_str(&manifest, "to").ok_or_else(|| RelocateError::UndoRefused("manifest missing to".into()))?;
    let original_str = manifest_str(&manifest, "original").unwrap_or_else(|| backup_dir.join("original").to_string_lossy().into_owned());

    let source_path = PathBuf::from(&source_str);
    let dest_path = PathBuf::from(&dest_str);
    let original_path = PathBuf::from(&original_str);

    let orig_meta = fs::metadata(&original_path).map_err(|_| RelocateError::UndoRefused("backup original directory missing or already restored".into()))?;
    if !orig_meta.is_dir() {
        return Err(RelocateError::UndoRefused("backup original is not a directory".into()));
    }
    match fs::symlink_metadata(&source_path) {
        Ok(_) => return Err(RelocateError::UndoRefused("source storage directory already exists; refusing to overwrite".into())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(RelocateError::Io(e.to_string())),
    }

    let mut preserved: Option<PathBuf> = None;
    match fs::symlink_metadata(&dest_path) {
        Ok(_) => {
            let cand = backup_dir.join(format!("continued-{}", uuid::Uuid::new_v4().simple()));
            fs::rename(&dest_path, &cand).map_err(|e| RelocateError::UndoRefused(format!("cannot move destination store out of projects: {e}")))?;
            preserved = Some(cand);
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(RelocateError::Io(e.to_string())),
    }

    if let Err(e) = fs::rename(&original_path, &source_path) {
        let rollback_note = match &preserved {
            Some(pres) => match fs::rename(pres, &dest_path) {
                Ok(()) => "continued destination rolled back to its original location".to_string(),
                Err(re) => format!("CRITICAL: rollback of continued destination also failed ({re}); continued data remains at {}", pres.display()),
            },
            None => "no destination directory had been moved".to_string(),
        };
        return Err(RelocateError::UndoRefused(format!("restore original to source failed: {e}; {rollback_note}")));
    }

    Ok(UndoReport {
        restored_source: source_str,
        preserved_continued_dir: preserved.map(|p| p.to_string_lossy().into_owned()),
        original_backup: original_str,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelocationBackupState {
    OriginalAtSource,
    InterruptedOriginalBackedUpNoDest,
    CompletedDestPublishedOriginalRetained,
    PartialNeedsInspection,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelocationBackupStatus {
    pub backup_dir: String,
    pub state: RelocationBackupState,
    pub source_exists: bool,
    pub dest_exists: bool,
    pub original_exists: bool,
    pub staged_exists: bool,
    pub project_from: String,
    pub project_to: String,
}

/// 只读扫描 `<claude_root>/magpie-relocations/project-*/manifest.json` 并分类现场状态（崩溃后人工/自动恢复前检查）。
pub fn inspect_relocation_backups(claude_root: &Path) -> RelocateResult<Vec<RelocationBackupStatus>> {
    let br = claude_root.join("magpie-relocations");
    let rd = match fs::read_dir(&br) {
        Ok(rd) => rd,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(RelocateError::Io(e.to_string())),
    };
    let mut dirs: Vec<PathBuf> = Vec::new();
    for entry in rd {
        let p = entry?.path();
        if p.is_dir() && p.file_name().map(|s| s.to_string_lossy().starts_with("project-")).unwrap_or(false) {
            dirs.push(p);
        }
    }
    dirs.sort();

    let mut out = Vec::new();
    for d in dirs {
        let manifest_path = d.join("manifest.json");
        if !manifest_path.is_file() {
            continue;
        }
        let m = match read_manifest_object(&d) {
            Ok(m) => m,
            Err(_) => continue,
        };
        let source_str = manifest_str(&m, "from").unwrap_or_default();
        let dest_str = manifest_str(&m, "to").unwrap_or_default();
        let original_str = manifest_str(&m, "original").unwrap_or_else(|| d.join("original").to_string_lossy().into_owned());

        let source_exists = fs::symlink_metadata(&source_str).is_ok();
        let dest_exists = fs::symlink_metadata(&dest_str).is_ok();
        let original_exists = fs::symlink_metadata(&original_str).is_ok();
        let staged_exists = fs::symlink_metadata(d.join("staged")).is_ok();

        let state = if original_exists && !source_exists && !dest_exists {
            RelocationBackupState::InterruptedOriginalBackedUpNoDest
        } else if source_exists && !original_exists {
            RelocationBackupState::OriginalAtSource
        } else if original_exists && !source_exists && dest_exists {
            RelocationBackupState::CompletedDestPublishedOriginalRetained
        } else {
            RelocationBackupState::PartialNeedsInspection
        };

        out.push(RelocationBackupStatus {
            backup_dir: d.to_string_lossy().into_owned(),
            state,
            source_exists,
            dest_exists,
            original_exists,
            staged_exists,
            project_from: manifest_str(&m, "projectFrom").unwrap_or_default(),
            project_to: manifest_str(&m, "projectTo").unwrap_or_default(),
        });
    }
    Ok(out)
}

/// 中断恢复（仅限 `original` 存在、`source` 不存在、`dest` 也不存在的“发布前中断”干净状态）：
/// 直接把 `original` 原子移回 `source`；若 `dest` 已存在（可能已继续对话）则拒绝自动覆盖并提示走 `undo_claude_relocation`。
pub fn recover_interrupted_relocation(backup_dir: &Path, opts: &RelocateOptions) -> RelocateResult<UndoReport> {
    if opts.own_off {
        return Err(RelocateError::OwnOff);
    }
    let m = read_manifest_object(backup_dir)?;
    let source_str = manifest_str(&m, "from").ok_or_else(|| RelocateError::UndoRefused("manifest missing from".into()))?;
    let dest_str = manifest_str(&m, "to").ok_or_else(|| RelocateError::UndoRefused("manifest missing to".into()))?;
    let original_str = manifest_str(&m, "original").unwrap_or_else(|| backup_dir.join("original").to_string_lossy().into_owned());

    let source_path = PathBuf::from(&source_str);
    let dest_path = PathBuf::from(&dest_str);
    let original_path = PathBuf::from(&original_str);

    if !original_path.is_dir() {
        return Err(RelocateError::UndoRefused("backup original directory missing".into()));
    }
    if source_path.exists() {
        return Err(RelocateError::UndoRefused("source storage already exists; nothing to restore".into()));
    }
    if dest_path.exists() {
        return Err(RelocateError::UndoRefused("destination storage exists (may contain continued sessions); inspect or call undo_claude_relocation instead of blind auto-restore".into()));
    }

    fs::rename(&original_path, &source_path).map_err(|e| RelocateError::UndoRefused(format!("restore original to source failed: {e}")))?;
    Ok(UndoReport {
        restored_source: source_str,
        preserved_continued_dir: None,
        original_backup: original_str,
    })
}

/// 备份完整性核验报告（按 `manifest.json` 中记录的原文件计数/字节/SHA-256 清单逐项复算，捕捉等长篡改）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelocationVerification {
    pub ok: bool,
    pub expected_files: u64,
    pub actual_files: u64,
    pub expected_bytes: u64,
    pub actual_bytes: u64,
    pub jsonl_lines: u64,
    pub mismatches: Vec<String>,
    pub original_dir: String,
}

pub fn verify_relocation(backup_dir: &Path) -> RelocateResult<RelocationVerification> {
    let bytes = fs::read(backup_dir.join("manifest.json"))?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|e| RelocateError::Io(format!("invalid manifest JSON: {e}")))?;
    let original_dir = v.get("original").and_then(Value::as_str).map(PathBuf::from).unwrap_or_else(|| backup_dir.join("original"));
    let preview = v.get("preview").cloned().unwrap_or(Value::Null);
    let expected_files = preview.get("files").and_then(Value::as_u64).unwrap_or(0);
    let expected_bytes = preview.get("bytes").and_then(Value::as_u64).unwrap_or(0);
    let expected_sha: BTreeMap<String, String> = v
        .get("fileSha256")
        .and_then(Value::as_object)
        .map(|m| m.iter().filter_map(|(k, val)| val.as_str().map(|s| (k.clone(), s.to_string()))).collect())
        .unwrap_or_default();

    let mut actual_files = 0u64;
    let mut actual_bytes = 0u64;
    let mut jsonl_lines = 0u64;
    let mut mismatches: Vec<String> = Vec::new();
    let mut actual_sha: BTreeMap<String, String> = BTreeMap::new();

    if !original_dir.is_dir() {
        mismatches.push(format!("original directory missing: {}", original_dir.display()));
    } else {
        let mut stack = vec![original_dir.clone()];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir)? {
                let p = entry?.path();
                let sm = fs::symlink_metadata(&p)?;
                if sm.file_type().is_symlink() {
                    mismatches.push(format!("symlink found inside original backup: {}", p.display()));
                    continue;
                }
                if sm.is_dir() {
                    stack.push(p);
                    continue;
                }
                if sm.is_file() {
                    let content = fs::read(&p)?;
                    actual_files += 1;
                    actual_bytes += content.len() as u64;
                    let rel_key = p.strip_prefix(&original_dir).map(|r| r.to_string_lossy().into_owned()).unwrap_or_default();
                    actual_sha.insert(rel_key, sha256_hex(&content));
                    if p.to_string_lossy().ends_with(".jsonl") {
                        for line in content.split(|&c| c == b'\n') {
                            if !line.iter().all(|c| c.is_ascii_whitespace()) {
                                jsonl_lines += 1;
                            }
                        }
                    }
                }
            }
        }
    }

    if actual_files != expected_files {
        mismatches.push(format!("file count mismatch: expected {expected_files}, got {actual_files}"));
    }
    if actual_bytes != expected_bytes {
        mismatches.push(format!("byte count mismatch: expected {expected_bytes}, got {actual_bytes}"));
    }
    for (rel, exp_sha) in &expected_sha {
        match actual_sha.get(rel) {
            Some(got) if got == exp_sha => {}
            Some(_) => mismatches.push(format!("SHA-256 mismatch (tampered content) for {rel}")),
            None => mismatches.push(format!("missing original file in backup: {rel}")),
        }
    }

    Ok(RelocationVerification {
        ok: mismatches.is_empty(),
        expected_files,
        actual_files,
        expected_bytes,
        actual_bytes,
        jsonl_lines,
        mismatches,
        original_dir: original_dir.to_string_lossy().into_owned(),
    })
}

#[cfg(test)]
#[path = "fusion_relocate_data/tests.rs"]
mod tests;
