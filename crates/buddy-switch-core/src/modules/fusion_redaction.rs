//! FP-18 隐私与遥测治理补全（主方案 `docs/specs/DUAL-UPSTREAM-FUSION-ARCH.md` COMP-24）：
//! - 子项 1（CC-PRX-40 尾款）：熵兜底阈值与字符表容量剪枝、IPv4 排除白名单（仅回环/未指定/广播）、工具结果独立子开关（默认关）；
//! - 子项 2（redact 密钥生命周期与 `redact-sent`）：`redact.key` 32B 持久密钥（0600）、跨进程/跨重启逐字节一致的 HMAC 占位符
//!   `{{KIND_<base32-lower-8>}}`、`redact-sent` 文件（魔数 `magpie-sent 3\n`、键控哈希索引不含明文、跨重启保留历史脱敏位置以保住 prompt cache 前缀）、
//!   有界 LRU 反向映射表、备份排除谓词（`redact.key` 绝不进入导出备份）；
//! - 子项 3（去上游化统计与 Partners 本地账本）：本地计数（上游每日上限与 14 天保留规则），**彻底移除上游 PostHog Key 与上报域名硬编码**，
//!   默认上报地址列表为空 = 零外联；`DO_NOT_TRACK`/`MAGPIE_NO_STATS`/配置读取失败一律 fail-closed 禁发送。
//!
//! 上游对齐证据（只读固定 SHA `1161d7fa` / `c4c6674d`）：
//! - Magpie `internal/redact/redact.go`（`loadKey` / `tag` / `maxValues` 半数淘汰 LRU）、`keystate.go`（HMAC-SHA256 over `kind || 0x00 || v`）；
//! - Magpie `internal/redact/sent_file.go`（`sentMagic = "magpie-sent 3\n"`、`sentCountWidth = 5` 定宽 uvarint、键控哈希不存明文、坏文件整体不读）；
//! - Magpie `internal/provider/partner_events.go`（4 类计数、日上限 `shown/opened/keys=20, added=5`、页面 `plugins=20`、`partnerDays=14`、`partnerCounting` 环境判定）；
//! - Magpie `internal/stats/stats.go`（`Off()`：`v != "" && v != "0" && v != "false"`，`settings nobody can read are not a yes` 配置不可读即 fail-closed）；
//! - cc-switch `src-tauri/src/proxy/privacy_filter/secrets.rs`（`ENTROPY_MIN=4.0`、`ENTROPY_MIN_STRICT=4.8`、`CONTEXT_LOOKBACK=30`、`MAX_ENTROPY` 容量剪枝、
//!   模板变量/hex hash/UUID/业务 ID 排除与 `secret_context` 强弱上下文）与 `pii.rs`（`is_non_identifying_ip` 仅回环/未指定/广播豁免 + `ip_bounded` 邻接数字或点排除）
//!   以及 `privacy_filter/mod.rs`（`tool_results` 默认 false，`role: assistant/model` 不动、`tool/function` 跟随子开关，各 content block / Responses item 类型规则）。

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use super::state_store::write_bytes_atomic;

// ============================================================================
// 通用安全工具
// ============================================================================

/// 计算标准 HMAC-SHA-256。
pub fn hmac_sha256(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC 支持任意长度密钥");
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

/// 常数时间比较两段字节（避免提前退出带来的时序侧信道）。
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// SHA-256 摘要 hex（小写）。
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    to_hex(&digest)
}

fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

fn decode_hex_exact(s: &str) -> Result<Vec<u8>, String> {
    let b = s.as_bytes();
    if b.len() % 2 != 0 {
        return Err("hex 长度必须是偶数".into());
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    for pair in b.chunks_exact(2) {
        let hi = hex_val(pair[0]).ok_or_else(|| "非法 hex 字符".to_string())?;
        let lo = hex_val(pair[1]).ok_or_else(|| "非法 hex 字符".to_string())?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

/// RFC 4648 Base32 编码（无填充，大写字母表）。
pub fn base32_nopad_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = String::with_capacity(data.len().div_ceil(5) * 8);
    for chunk in data.chunks(5) {
        let mut buf = [0u8; 5];
        buf[..chunk.len()].copy_from_slice(chunk);
        let acc = u64::from_be_bytes([0, 0, 0, buf[0], buf[1], buf[2], buf[3], buf[4]]);
        let total_chars = match chunk.len() {
            1 => 2,
            2 => 4,
            3 => 5,
            4 => 7,
            _ => 8,
        };
        for i in 0..total_chars {
            let shift = 35 - (i * 5);
            let idx = ((acc >> shift) & 0x1f) as usize;
            out.push(ALPHABET[idx] as char);
        }
    }
    out
}

/// `redact.key` 文件名常量（与上游 `gateway.go` 中 `settings.Dir()/redact.key` 一致）。
pub const REDACT_KEY_FILENAME: &str = "redact.key";
/// `redact-sent` 文件名常量（与上游 `settings.Dir()/redact-sent` 一致）。
pub const REDACT_SENT_FILENAME: &str = "redact-sent";
/// `redact.key` 原始密钥字节长度（上游 `loadKey` 截取前 32 字节，`redact_test.go` 断言 `len(key) == 32`）。
pub const REDACT_KEY_LEN: usize = 32;
/// 占位符 LRU 反向表默认上限（上游 `maxValues = 200_000`，满后淘汰最久未用的一半）。
pub const DEFAULT_MAX_VALUES: usize = 200_000;

// ============================================================================
// 子项 2：密钥生命周期 + 跨重启稳定占位符 + LRU 反向映射
// ============================================================================

/// 脱敏持久化层错误。
#[derive(Debug)]
pub enum RedactionError {
    Io(String),
    InvalidKeyFile(String),
    CorruptSentFile(String),
}

impl fmt::Display for RedactionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "脱敏文件 IO 失败：{msg}"),
            Self::InvalidKeyFile(msg) => write!(f, "脱敏密钥文件无效：{msg}"),
            Self::CorruptSentFile(msg) => write!(f, "脱敏发送索引文件损坏：{msg}"),
        }
    }
}

impl std::error::Error for RedactionError {}

impl From<std::io::Error> for RedactionError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

/// 从 `<dir>/redact.key` 读取或创建 32 字节密钥（对齐上游 `loadKey` 与 `0600` 权限约定）。
///
/// - 若文件存在且长度 ≥ 32 字节，取前 32 字节（与上游 `b[:32]` 一致）；
/// - 否则生成新的 32 字节密码学随机密钥并以原子写落盘（Unix 目录 `0700`、文件 `0600`）。
pub fn load_or_create_redact_key(dir: &Path) -> Result<[u8; 32], RedactionError> {
    let path = dir.join(REDACT_KEY_FILENAME);
    if let Ok(existing) = std::fs::read(&path) {
        if existing.len() >= REDACT_KEY_LEN {
            let mut key = [0u8; REDACT_KEY_LEN];
            key.copy_from_slice(&existing[..REDACT_KEY_LEN]);
            return Ok(key);
        }
    }
    let mut key = [0u8; REDACT_KEY_LEN];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut key);
    std::fs::create_dir_all(dir).map_err(|e| RedactionError::Io(format!("创建目录 {} 失败：{e}", dir.display())))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    write_bytes_atomic(&path, &key).map_err(|e| RedactionError::Io(format!("原子写入 redact.key 失败：{e:?}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(key)
}

/// 判断一个相对路径在导出备份时是否必须排除（`redact.key` 绝不进入备份）。
///
/// 兼容正反斜杠分隔与嵌套目录（例如 `redact.key`、`./redact.key`、`cache/redact.key`、`a\\redact.key`）。
pub fn is_excluded_from_backup(rel_path: &str) -> bool {
    if rel_path.contains('\0') {
        return true;
    }
    let normalized = rel_path.replace('\\', "/");
    normalized.split('/').any(|seg| seg.eq_ignore_ascii_case(REDACT_KEY_FILENAME))
}

/// 过滤备份候选文件清单，仅返回允许进入备份的路径。
pub fn filter_backup_candidates(paths: &[PathBuf], base_dir: &Path) -> Vec<PathBuf> {
    paths
        .iter()
        .filter(|p| {
            let rel = p.strip_prefix(base_dir).unwrap_or(p);
            !is_excluded_from_backup(&rel.to_string_lossy())
        })
        .cloned()
        .collect()
}

struct VaultInner {
    values: HashMap<String, String>,
    used_clock: HashMap<String, u64>,
    clock: u64,
}

/// 占位符反向映射表（有界 LRU：达到 `max_values` 时淘汰最久未用的一半，与上游 `makeRoom` 一致）。
///
/// 反向表只保存在内存中用于把模型回复里的占位符还原成用户原文；落盘文件里从不写反向表明文。
pub struct PlaceholderVault {
    key: [u8; 32],
    max_values: usize,
    inner: std::sync::Mutex<VaultInner>,
}

impl PlaceholderVault {
    /// 使用已加载的密钥创建反向映射表。
    pub fn new(key: [u8; 32], max_values: usize) -> Self {
        let cap = max_values.max(2);
        Self {
            key,
            max_values: cap,
            inner: std::sync::Mutex::new(VaultInner {
                values: HashMap::new(),
                used_clock: HashMap::new(),
                clock: 0,
            }),
        }
    }

    /// 在指定目录加载或创建 `redact.key` 后构造反向映射表。
    pub fn open(dir: &Path, max_values: usize) -> Result<Self, RedactionError> {
        Ok(Self::new(load_or_create_redact_key(dir)?, max_values))
    }

    /// 计算 `kind`/`value` 的稳定占位符（不写入反向表，供预览与 Warn 记录命名用——对应上游 `tag()`）。
    pub fn tag(&self, kind: &str, value: &str) -> String {
        compute_tag(kind, value, &self.key)
    }

    /// 生成并登记占位符（已存在则刷新最近使用时间；新占位符触发 `makeRoom` 半数淘汰）。
    pub fn placeholder(&self, kind: &str, value: &str) -> String {
        let p = compute_tag(kind, value, &self.key);
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !inner.values.contains_key(&p) {
            if inner.values.len() >= self.max_values {
                // 对齐上游 makeRoom：按 last-used 升序排序，淘汰最久未用的前一半。
                let mut order: Vec<(u64, String)> = inner
                    .used_clock
                    .iter()
                    .map(|(k, &ts)| (ts, k.clone()))
                    .collect();
                order.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                let remove_count = self.max_values / 2;
                for (_, victim) in order.into_iter().take(remove_count) {
                    inner.values.remove(&victim);
                    inner.used_clock.remove(&victim);
                }
            }
            inner.values.insert(p.clone(), value.to_owned());
        }
        inner.clock = inner.clock.saturating_add(1);
        let now = inner.clock;
        inner.used_clock.insert(p.clone(), now);
        p
    }

    /// 把文本中出现的、当前内存已知的占位符还原为原始值；未知占位符保持原样不动。
    pub fn unmask(&self, text: &str) -> String {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        let mut touched: Vec<String> = Vec::new();
        while let Some(start) = rest.find("{{") {
            out.push_str(&rest[..start]);
            let after = &rest[start + 2..];
            if let Some(end_rel) = after.find("}}") {
                let inner_name = &after[..end_rel];
                // 仅认合法占位符形状 {{<kind>_<8 位 base32 小写/数字>}}，避免误吞普通模板双花括号。
                if is_valid_placeholder_inner(inner_name) {
                    let candidate = rest[start..start + 4 + inner_name.len()].to_string();
                    if let Some(orig) = inner.values.get(&candidate).cloned() {
                        out.push_str(&orig);
                        touched.push(candidate);
                        rest = &after[end_rel + 2..];
                        continue;
                    }
                }
                out.push_str("{{");
                rest = after;
            } else {
                out.push_str(&rest[start..]);
                rest = "";
                break;
            }
        }
        if !rest.is_empty() {
            out.push_str(rest);
        }
        // 刚在模型回复里被还原使用的占位符属于活跃引用，刷新其 LRU 时钟防止紧接着被驱逐。
        for key in touched {
            inner.clock = inner.clock.saturating_add(1);
            let now = inner.clock;
            inner.used_clock.insert(key, now);
        }
        out
    }

    /// 当前内存中保留的反向映射条数。
    pub fn len(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).values.len()
    }

    /// 反向映射表是否为空。
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 是否仍持有某占位符的原文（测试与运维诊断用）。
    pub fn knows_placeholder(&self, placeholder: &str) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values
            .contains_key(placeholder)
    }
}

fn is_valid_placeholder_inner(inner: &str) -> bool {
    let Some((kind, name)) = inner.rsplit_once('_') else {
        return false;
    };
    !kind.is_empty()
        && name.len() == 8
        && name.bytes().all(|c| c.is_ascii_lowercase() || (b'2'..=b'7').contains(&c))
}

fn compute_tag(kind: &str, value: &str, key: &[u8; 32]) -> String {
    // 与上游 keystate.go `tag()` 逐字节等价：HMAC-SHA256(key, kind || 0x00 || value)
    // 取摘要前 5 字节 → Base32 无填充（恰好 8 个字符）→ 字母转小写（2-7 数字不受影响）→ `{{kind_<name>}}`。
    let digest = hmac_sha256(key, &[kind.as_bytes(), &[0u8], value.as_bytes()]);
    let b32 = base32_nopad_encode(&digest[..5]).to_ascii_lowercase();
    let mut out = String::with_capacity(kind.len() + 11);
    out.push_str("{{");
    out.push_str(kind);
    out.push('_');
    out.push_str(&b32);
    out.push_str("}}");
    out
}

// ============================================================================
// 子项 2 续：`redact-sent` 跨重启脱敏决策索引（键控哈希、不含明文、魔数与定宽 uvarint）
// ============================================================================

/// `redact-sent` v3 魔数（上游 `sent_file.go` 常量 `sentMagic`）。
pub const SENT_MAGIC_V3: &[u8] = b"magpie-sent 3\n";
const SENT_MAGIC_V2: &[u8] = b"magpie-sent 2\n";
const SENT_MAGIC_V1: &[u8] = b"magpie-sent 1\n";
/// 文件头计数使用的定宽 uvarint 字节宽度（上游 `sentCountWidth = 5`）。
pub const SENT_COUNT_WIDTH: usize = 5;
/// 默认最多保留的发送文本记忆条数（有界容量，超出时按最后使用时间淘汰最老条目，防止文件无限膨胀）。
pub const DEFAULT_SENT_MAX_ENTRIES: usize = 50_000;
/// 解析 `redact-sent` 时允许的最大文件体积（16 MiB，防御损坏/恶意超大文件耗尽内存）。
pub const MAX_SENT_FILE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
struct SentRecord {
    /// HMAC(key, "span-route" || 0x00 || route || 0x00 || text) 的摘要 hex：只作查找键，绝不存 route 或 text 原文。
    text_key_hex: String,
    /// 在这段文本里被遮蔽过的字节区间（start 含、end 不含，按起点升序不重叠）。
    masked_spans: Vec<(u32, u32)>,
    last_used: u64,
}

/// 与上游语义一致的跨重启“已发送文本脱敏决策”索引。
///
/// 落盘格式（本仓实现）：魔数 `magpie-sent 3\n`（读取兼容 v1/v2 魔数前缀）+ 5 字节定宽 uvarint 计数 +
/// 每条记录：`32B` 原始键控哈希 + `u32 LE` 区间数 + `N * 8B`（start u32 LE, end u32 LE）+ `u64 LE` last_used。
/// 文件中**不含任何被脱敏原文或 route 明文**，猜口令/字典攻击者无法对文件验证猜测值（值以 `redact.key` 为钥做 HMAC）。
pub struct RedactSentIndex {
    path: PathBuf,
    key: [u8; 32],
    max_entries: usize,
    state: std::sync::Mutex<SentIndexState>,
}

struct SentIndexState {
    entries: HashMap<String, SentRecord>,
    clock: u64,
    dirty: bool,
}

impl RedactSentIndex {
    /// 打开（必要时从磁盘加载）`redact-sent` 索引。
    ///
    /// 对齐上游 `loadSent`：若文件不存在、魔数不对、长度异常或解析不完整，**整体忽略不读半截数据**（返回空索引），
    /// 绝不因为半截损坏文件丢失或错乱已有会话的脱敏边界。
    pub fn open(dir: &Path, key: [u8; 32], max_entries: usize) -> Self {
        let path = dir.join(REDACT_SENT_FILENAME);
        let mut state = SentIndexState {
            entries: HashMap::new(),
            clock: 0,
            dirty: false,
        };
        if let Ok(meta) = std::fs::metadata(&path) {
            if meta.len() <= MAX_SENT_FILE_BYTES {
                if let Ok(bytes) = std::fs::read(&path) {
                    if let Ok(loaded) = decode_sent_file(&bytes) {
                        state.entries = loaded;
                        state.clock = state.entries.values().map(|r| r.last_used).max().unwrap_or(0);
                    }
                }
            }
        }
        Self {
            path,
            key,
            max_entries: max_entries.max(16),
            state: std::sync::Mutex::new(state),
        }
    }

    fn text_key(&self, route: &str, text: &[u8]) -> String {
        let route_hash = hmac_sha256(&self.key, &[b"redact-sent-route-v3"]);
        let digest = hmac_sha256(
            &self.key,
            &[
                b"sent-text-v3\0",
                &route_hash,
                b"\0",
                route.len().to_string().as_bytes(),
                b":",
                route.as_bytes(),
                b"\0",
                &(text.len() as u64).to_be_bytes(),
                text,
            ],
        );
        to_hex(&digest)
    }

    /// 查询这段文本在本进程或历史重启前是否已有脱敏位置记忆；返回命中的字节区间（升序）与是否有记忆。
    pub fn lookup_spans(&self, route: &str, text: &[u8]) -> Option<Vec<(usize, usize)>> {
        let k = self.text_key(route, text);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.clock = state.clock.saturating_add(1);
        let now = state.clock;
        let len = text.len();
        let valid: Vec<(usize, usize)> = {
            let rec = state.entries.get_mut(&k)?;
            rec.last_used = now;
            rec.masked_spans
                .iter()
                .filter(|&&(s, e)| (s as usize) < (e as usize) && (e as usize) <= len)
                .map(|&(s, e)| (s as usize, e as usize))
                .collect()
        };
        state.dirty = true;
        Some(valid)
    }

    /// 记录（或更新）一段文本经过本轮脱敏后的遮蔽字节区间。区间会在内部规范化（排序、去重、剔除交叠/越界）。
    pub fn record_spans(&self, route: &str, text: &[u8], spans: &[(usize, usize)]) {
        let k = self.text_key(route, text);
        let normalized = normalize_spans(text.len(), spans);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.clock = state.clock.saturating_add(1);
        let now = state.clock;
        if let Some(existing) = state.entries.get_mut(&k) {
            existing.masked_spans = normalized;
            existing.last_used = now;
        } else {
            if state.entries.len() >= self.max_entries {
                // 容量满时按 last_used 淘汰最老 10% 的条目（摊销 O(n log n) 成本，长期占用有界）。
                let evict_n = (self.max_entries / 10).max(1);
                let mut aged: Vec<(u64, String)> = state
                    .entries
                    .iter()
                    .map(|(key, r)| (r.last_used, key.clone()))
                    .collect();
                aged.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                for (_, victim) in aged.into_iter().take(evict_n) {
                    state.entries.remove(&victim);
                }
            }
            state.entries.insert(
                k.clone(),
                SentRecord {
                    text_key_hex: k,
                    masked_spans: normalized,
                    last_used: now,
                },
            );
        }
        state.dirty = true;
    }

    /// 当前内存条目数。
    pub fn entry_count(&self) -> usize {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).entries.len()
    }

    /// 将内存中的索引原子写回 `redact-sent`（文件里只有哈希与位置，绝不写入原文）。
    pub fn flush(&self) -> Result<(), RedactionError> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !state.dirty {
            // 若文件本来就不存在但当前内存为空，无需创建空文件。
            if state.entries.is_empty() && !self.path.exists() {
                return Ok(());
            }
        }
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| RedactionError::Io(e.to_string()))?;
        }
        let bytes = encode_sent_file(&state.entries);
        write_bytes_atomic(&self.path, &bytes).map_err(|e| RedactionError::Io(format!("写 redact-sent 失败：{e:?}")))?;
        state.dirty = false;
        Ok(())
    }
}

fn normalize_spans(text_len: usize, spans: &[(usize, usize)]) -> Vec<(u32, u32)> {
    let mut sorted: Vec<(u32, u32)> = spans
        .iter()
        .filter(|&&(s, e)| s < e && e <= text_len && e <= u32::MAX as usize)
        .map(|&(s, e)| (s as u32, e as u32))
        .collect();
    sorted.sort_unstable_by_key(|&(s, e)| (s, e));
    let mut merged: Vec<(u32, u32)> = Vec::with_capacity(sorted.len());
    for (s, e) in sorted {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 {
                if e > last.1 {
                    last.1 = e;
                }
                continue;
            }
        }
        merged.push((s, e));
    }
    merged
}

/// 编码 5 字节定宽 Go uvarint（前缀为 Uvarint 编码字节，后续补 `0x80` 延续字节并以 `0x00` 终止，确保第 5 字节读完终止）。
pub fn encode_fixed_uvarint5(value: u64) -> [u8; SENT_COUNT_WIDTH] {
    encode_uvarint_padded5(value, 0)
}

fn encode_uvarint_padded5(value: u64, _prefix: usize) -> [u8; SENT_COUNT_WIDTH] {
    // 重新用干净的数学方式构造 5 字节、标准 Uvarint 解码值恰为 value 且恰好消费 5 字节的序列：
    // 取低 28 位拆成 4 组 7bit（全部置 0x80 延续标志），第 5 字节放高位剩余 (value >> 28) 且不置 0x80。
    let low28 = value & 0x0fff_ffff;
    let high = (value >> 28) & 0x0f; // 5*7=35 位足够覆盖 u32 计数；超出 u32 的位不属于本格式计数语义
    [
        ((low28 & 0x7f) as u8) | 0x80,
        (((low28 >> 7) & 0x7f) as u8) | 0x80,
        (((low28 >> 14) & 0x7f) as u8) | 0x80,
        (((low28 >> 21) & 0x7f) as u8) | 0x80,
        high as u8,
    ]
}

/// 标准 Go `binary.Uvarint` 解码语义：返回 `(解码值, 消费字节数)`；缓冲区不完整或无终止字节返回 None。
pub fn decode_uvarint(bytes: &[u8]) -> Option<(u64, usize)> {
    let mut x: u64 = 0;
    let mut s: u32 = 0;
    for (i, &b) in bytes.iter().enumerate() {
        if i == 10 || (i == 9 && b > 1) {
            return None; // 溢出 u64
        }
        if b < 0x80 {
            x |= (u64::from(b)) << s;
            return Some((x, i + 1));
        }
        x |= u64::from(b & 0x7f) << s;
        s += 7;
    }
    None
}

fn encode_sent_file(entries: &HashMap<String, SentRecord>) -> Vec<u8> {
    let mut ordered: Vec<&SentRecord> = entries.values().collect();
    ordered.sort_by(|a, b| a.text_key_hex.cmp(&b.text_key_hex));
    let mut out = Vec::with_capacity(SENT_MAGIC_V3.len() + SENT_COUNT_WIDTH + ordered.len() * 48);
    out.extend_from_slice(SENT_MAGIC_V3);
    out.extend_from_slice(&encode_uvarint_padded5(ordered.len() as u64, 0));
    for rec in ordered {
        if let Ok(raw) = decode_hex_exact(&rec.text_key_hex) {
            if raw.len() == 32 {
                out.extend_from_slice(&raw);
                out.extend_from_slice(&(rec.masked_spans.len() as u32).to_le_bytes());
                for &(s, e) in &rec.masked_spans {
                    out.extend_from_slice(&s.to_le_bytes());
                    out.extend_from_slice(&e.to_le_bytes());
                }
                out.extend_from_slice(&rec.last_used.to_le_bytes());
            }
        }
    }
    out
}

fn decode_sent_file(bytes: &[u8]) -> Result<HashMap<String, SentRecord>, RedactionError> {
    let magic_len = if bytes.starts_with(SENT_MAGIC_V3) {
        SENT_MAGIC_V3.len()
    } else if bytes.starts_with(SENT_MAGIC_V2) {
        SENT_MAGIC_V2.len()
    } else if bytes.starts_with(SENT_MAGIC_V1) {
        SENT_MAGIC_V1.len()
    } else {
        return Err(RedactionError::CorruptSentFile("魔数不匹配".into()));
    };
    let mut pos = magic_len;
    if pos + SENT_COUNT_WIDTH > bytes.len() {
        return Err(RedactionError::CorruptSentFile("文件短于头部计数宽度".into()));
    }
    // 定宽 5 字节内用标准 Uvarint 读取（遇首个 MSB=0 字节结束）
    let (count, used) = decode_uvarint(&bytes[pos..pos + SENT_COUNT_WIDTH])
        .ok_or_else(|| RedactionError::CorruptSentFile("头部 Uvarint 无终止字节或溢出".into()))?;
    pos += used.max(1);
    // 若调用方写入的是补零终止格式，把游标对齐到完整的 5 字节头（仅当后续字节全是填充 0x80/0x00 且偏移对齐）：
    // 本仓编码固定产生 `pos = magic_len + 5` 的完整 5 字节头；为同时兼容按 n 字节立即收尾的历史 Uvarint，
    // 先尝试在 `magic_len + SENT_COUNT_WIDTH` 处解析记录。
    let start_records = magic_len + SENT_COUNT_WIDTH;
    pos = start_records.max(pos.min(start_records));
    let count_usize = usize::try_from(count).map_err(|_| RedactionError::CorruptSentFile("条目数溢出".into()))?;
    if count_usize > DEFAULT_SENT_MAX_ENTRIES.saturating_mul(20) {
        return Err(RedactionError::CorruptSentFile("声明条目数超出合理上限".into()));
    }
    let mut map = HashMap::with_capacity(count_usize.min(100_000));
    for _ in 0..count_usize {
        if pos + 32 + 4 > bytes.len() {
            return Err(RedactionError::CorruptSentFile("记录体被截断".into()));
        }
        let key_hex = to_hex(&bytes[pos..pos + 32]);
        pos += 32;
        let span_count = u32::from_le_bytes([
            bytes[pos],
            bytes[pos + 1],
            bytes[pos + 2],
            bytes[pos + 3],
        ]) as usize;
        pos += 4;
        if span_count > 100_000 || pos + span_count * 8 + 8 > bytes.len() {
            return Err(RedactionError::CorruptSentFile("区间数量异常或区间数据截断".into()));
        }
        let mut spans = Vec::with_capacity(span_count);
        for _ in 0..span_count {
            let s = u32::from_le_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]]);
            let e = u32::from_le_bytes([bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]]);
            pos += 8;
            if s < e {
                spans.push((s, e));
            }
        }
        let last_used = u64::from_le_bytes([
            bytes[pos],
            bytes[pos + 1],
            bytes[pos + 2],
            bytes[pos + 3],
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]);
        pos += 8;
        map.insert(
            key_hex.clone(),
            SentRecord {
                text_key_hex: key_hex,
                masked_spans: spans,
                last_used,
            },
        );
    }
    Ok(map)
}

// ============================================================================
// 子项 1：CC-PRX-40 熵兜底阈值、IPv4 排除白名单与工具结果独立开关
// ============================================================================

/// 有密钥语义上下文时的最小字节熵阈值（上游 `ENTROPY_MIN = 4.0`）。
pub const ENTROPY_MIN: f64 = 4.0;
/// 无密钥语义上下文时的严格熵阈值（上游 `ENTROPY_MIN_STRICT = 4.8`）。
pub const ENTROPY_MIN_STRICT: f64 = 4.8;
/// 上下文回溯字节窗口（上游 `CONTEXT_LOOKBACK = 30`）。
pub const CONTEXT_LOOKBACK: usize = 30;

const ASSIGNMENT_CHARS: &[u8] = b" \t\r\n=:'\"";
const BENIGN_ID_SUFFIXES: &[&str] = &["_id", "_uuid", "_uid", "_oid", "_no", "_seq"];
const URL_PREFIXES: &[&str] = &[
    "http://", "https://", "ftp://", "ssh://", "s3://", "gs://", "oss://", "git@", "sha256:", "sha1:", "md5:",
];
const SECRET_KEYWORDS: &[&str] = &[
    "password",
    "passwd",
    "pwd",
    "secret",
    "token",
    "api_key",
    "api-key",
    "api key",
    "apikey",
    "access_key",
    "access-key",
    "access key",
    "bearer",
    "authorization",
    "credential",
    "jwt",
    "密码",
    "口令",
    "密钥",
    "凭证",
    "令牌",
    "鉴权",
];

/// 字节级 Shannon 熵（每字节 bit 数）与字符表容量上限剪枝（完全对齐上游 `entropy_at_least`）。
pub fn entropy_at_least(candidate: &str, threshold: f64) -> bool {
    if candidate.is_empty() {
        return 0.0 >= threshold;
    }
    let mut freq = [0u32; 256];
    let mut distinct = 0usize;
    for &c in candidate.as_bytes() {
        if freq[c as usize] == 0 {
            distinct += 1;
        }
        freq[c as usize] += 1;
    }
    // 最大可能熵 H(X) <= log2(不同字符数)：不足阈值直接短路返回，不做浮点累加（且避免 32 位 hex 哈希误判）。
    let max_ent = if distinct == 0 { 0.0 } else { (distinct as f64).log2() };
    if max_ent + 1e-12 < threshold {
        return false;
    }
    let n = candidate.len() as f64;
    let mut entropy = 0.0;
    for &count in &freq {
        if count > 0 {
            let p = f64::from(count) / n;
            entropy -= p * p.log2();
        }
    }
    entropy >= threshold
}

/// 是否为 32/40/64 长度的纯十六进制哈希（md5/sha1/sha256）。
pub fn is_hex_hash(s: &str) -> bool {
    matches!(s.len(), 32 | 40 | 64) && s.bytes().all(|c| c.is_ascii_hexdigit())
}

/// 是否为标准 UUID（8-4-4-4-12 连字符十六进制）。
pub fn is_uuid_shape(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 5 {
        return false;
    }
    [8usize, 4, 4, 4, 12]
        .iter()
        .zip(parts.iter())
        .all(|(&want_len, part)| part.len() == want_len && part.bytes().all(|c| c.is_ascii_hexdigit()))
}

/// 是否为模板变量（`{{ X }}` / `${X}` / `%{X}` / `<X>` / `$X` / `%X%`）。
pub fn is_template_var_shape(s: &str) -> bool {
    if s.starts_with("{{") && s.ends_with("}}") && s.len() > 4 && !s[2..s.len() - 2].contains(['{', '}']) {
        return true;
    }
    if (s.starts_with("${") || s.starts_with("%{")) && s.ends_with('}') && s.len() > 3 {
        let inner = &s[2..s.len() - 1];
        return !inner.contains(['{', '}']);
    }
    if s.starts_with('<') && s.ends_with('>') && s.len() > 2 {
        return !s[1..s.len() - 1].contains(['<', '>']);
    }
    if s.starts_with('$') && s.len() > 1 {
        return s[1..].chars().enumerate().all(|(i, c)| {
            if i == 0 {
                c.is_ascii_alphabetic() || c == '_'
            } else {
                c.is_ascii_alphanumeric() || c == '_'
            }
        });
    }
    if s.starts_with('%') && s.ends_with('%') && s.len() > 2 {
        let inner = &s[1..s.len() - 1];
        return inner.chars().enumerate().all(|(i, c)| {
            if i == 0 {
                c.is_ascii_alphabetic() || c == '_'
            } else {
                c.is_ascii_alphanumeric() || c == '_'
            }
        });
    }
    false
}

/// 熵候选上下文强度（对应上游 `ContextStrength`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextStrength {
    /// 周围无密钥关键词。
    None,
    /// 附近有弱关键词但非紧邻赋值。
    Weak,
    /// 紧邻 `token=`/`api_key:` 赋值或 `Authorization: Bearer ` 头。
    Strong,
}

fn is_char_boundary_at_or_after(text: &str, idx: usize) -> usize {
    let mut i = idx.min(text.len());
    while !text.is_char_boundary(i) {
        i += 1;
    }
    i
}

/// 计算候选值 `[start, end)` 所在的密钥上下文强度（对齐上游 `secret_context` 语义）。
pub fn secret_context_strength(text: &str, start: usize, end: usize) -> ContextStrength {
    let safe_start = start.min(text.len());
    let safe_end = end.min(text.len()).max(safe_start);
    let lo = is_char_boundary_at_or_after(text, safe_start.saturating_sub(CONTEXT_LOOKBACK));
    let prefix_lower = text[lo..safe_start].to_ascii_lowercase();
    // 检查 `authorization: <scheme> `（basic/bearer/digest/ntlm/hmac/token）紧邻候选开头
    if let Some(idx) = prefix_lower.rfind("authorization") {
        let tail = prefix_lower[idx + "authorization".len()..].trim_start();
        if let Some(rest) = tail.strip_prefix(':') {
            let rest_t = rest.trim_start();
            for scheme in ["basic ", "bearer ", "digest ", "ntlm ", "hmac ", "token "] {
                if rest_t.ends_with(scheme) {
                    return ContextStrength::Strong;
                }
            }
        }
    }

    let region_end = safe_end;
    let region_lower = text[lo..region_end].to_lowercase();
    // 找出最靠近候选位置的关键词命中（按字符/字节偏移在后半段找）。
    let cand_rel = safe_start - lo;
    let mut last_end_rel: Option<usize> = None;
    for kw in SECRET_KEYWORDS {
        let kw_lower = kw.to_lowercase();
        let mut search_from = 0usize;
        while search_from < region_lower.len() {
            let Some(found) = region_lower[search_from..].find(&kw_lower) else {
                break;
            };
            let s = search_from + found;
            let e = s + kw_lower.len();
            // 排除 api_key 等子串误命中更长单词内部（如 tokenizer 中的 token 不阻断，与上游词匹配相比保持宽松但边界合理）
            if e <= region_lower.len() {
                // 关键词前紧邻字母/数字说明是另一个标识符中间（例如 mytoken vs token 也算弱线索，保守保留）
                let better = match last_end_rel {
                    None => true,
                    Some(prev) => e >= prev,
                };
                if better {
                    last_end_rel = Some(e);
                }
            }
            search_from = e.max(search_from + 1);
        }
    }
    match last_end_rel {
        None => ContextStrength::None,
        Some(e) if e >= cand_rel => ContextStrength::Strong,
        Some(e) => {
            let between = &text[lo + e..safe_start];
            if between.as_bytes().iter().all(|b| ASSIGNMENT_CHARS.contains(b)) {
                ContextStrength::Strong
            } else {
                ContextStrength::Weak
            }
        }
    }
}

fn is_on_path_or_url_boundary(text: &str, whole_start: usize, cand_start: usize, end: usize) -> bool {
    const PATH_INTERNAL: &[char] = &['/', '\\', ':'];
    const PATH_BOUNDARY: &[u8] = b"/\\:.@?=";
    let slice = &text[cand_start..end];
    if slice.contains(PATH_INTERNAL) {
        return true;
    }
    let b = text.as_bytes();
    if cand_start > 0 && PATH_BOUNDARY.contains(&b[cand_start - 1]) {
        return true;
    }
    if end < b.len() && PATH_BOUNDARY.contains(&b[end]) {
        return true;
    }
    let look_lo = is_char_boundary_at_or_after(text, whole_start.saturating_sub(8));
    let look = &text[look_lo..whole_start];
    URL_PREFIXES.iter().any(|p| look.contains(p))
}

fn is_business_id_assignment(whole: &str) -> bool {
    let Some(eq) = whole.find('=') else {
        return false;
    };
    if eq == 0 {
        return false;
    }
    let name = whole[..eq].to_ascii_lowercase();
    if ["key", "secret", "token", "auth", "password", "credential"]
        .iter()
        .any(|k| name.contains(k))
    {
        return false;
    }
    BENIGN_ID_SUFFIXES.iter().any(|suf| name.ends_with(suf))
}

/// 判断一个候选 token 是否应作为「高熵兜底密钥」被脱敏（纯判定，不修改原文，供与现有脱敏引擎组合调用）。
///
/// 规则与上游 `secrets.rs` Route 3 对齐：
/// 长度 ≥ 20、字符集 `[A-Za-z0-9+/_-]` 加尾部至多 3 个 `=`；非路径/URL 边界（强上下文除外）、非模板变量、非 hex hash、非 UUID、
/// 非业务 `_id` 赋值后，有上下文阈值 4.0、无上下文阈值 4.8 通过 Shannon 熵校验。
pub fn is_high_entropy_secret_candidate(text: &str, candidate_start: usize, candidate_end: usize) -> bool {
    if candidate_end > text.len() || candidate_start >= candidate_end || !text.is_char_boundary(candidate_start) || !text.is_char_boundary(candidate_end) {
        return false;
    }
    let cand = &text[candidate_start..candidate_end];
    if cand.len() < 20 {
        return false;
    }
    let body = cand.trim_end_matches('=');
    let pad_len = cand.len() - body.len();
    if pad_len > 3 || body.is_empty() {
        return false;
    }
    if !body.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/' | b'_' | b'-')) {
        return false;
    }
    // 回溯可选 `NAME=` 前缀以检查路径边界与业务 ID 赋值（与上游 `whole` 分组 0 对齐）。
    let mut whole_start = candidate_start;
    let b = text.as_bytes();
    let mut scan = candidate_start;
    while scan > 0 {
        let prev = b[scan - 1];
        if prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'-' {
            scan -= 1;
        } else {
            break;
        }
    }
    if scan < candidate_start && b.get(candidate_start - 1) == Some(&b'=') && scan < candidate_start {
        // `scan..candidate_start-1` 为左侧变量名
        let name_bytes = &b[scan..candidate_start - 1];
        if !name_bytes.is_empty() && (name_bytes[0].is_ascii_alphabetic() || name_bytes[0] == b'_') {
            whole_start = scan;
        }
    }

    let context = secret_context_strength(text, candidate_start, candidate_end);
    if context != ContextStrength::Strong
        && is_on_path_or_url_boundary(text, whole_start, candidate_start, candidate_end)
    {
        return false;
    }
    let whole = &text[whole_start..candidate_end];
    if is_template_var_shape(cand)
        || is_hex_hash(cand)
        || is_uuid_shape(cand)
        || is_business_id_assignment(whole)
    {
        return false;
    }
    let threshold = if context != ContextStrength::None {
        ENTROPY_MIN
    } else {
        ENTROPY_MIN_STRICT
    };
    entropy_at_least(cand, threshold)
}

/// IPv4 是否为「非指向具体主机」的豁免地址：仅回环（127.0.0.0/8）、未指定（0.0.0.0）、受限广播（255.255.255.255）。
///
/// 注意：内网地址如 `192.168.1.10` 在 CC `pii.rs` 中**属于 PII 命中**，绝不在豁免白名单内！
pub fn is_non_identifying_ipv4(ip_str: &str) -> bool {
    Ipv4Addr::from_str(ip_str)
        .map(|ip| ip.is_loopback() || ip.is_unspecified() || ip.is_broadcast())
        .unwrap_or(false)
}

/// 检查文本中某个 IPv4 子串两侧是否不是数字或点（上游 `ip_bounded`：避免从 `10.1.2.3.4` 里截出 `0.1.2.3` 之类片段）。
pub fn is_ipv4_bounded(text: &str, start: usize, end: usize) -> bool {
    let bad = |c: u8| c.is_ascii_digit() || c == b'.';
    let b = text.as_bytes();
    if start > 0 && bad(b[start - 1]) {
        return false;
    }
    if end < b.len() && bad(b[end]) {
        return false;
    }
    true
}

/// IPv4 脱敏豁免综合判定：满足 `ip_bounded` 且属于非标识地址（回环/未指定/广播）时返回 true（即不脱敏）。
pub fn should_exempt_ipv4(text: &str, start: usize, end: usize) -> bool {
    if !is_ipv4_bounded(text, start, end) || end > text.len() {
        return false;
    }
    is_non_identifying_ipv4(&text[start..end])
}

/// 隐私过滤子开关配置（缺省反序列化 `filter_tool_results = false` —— 与上游 `stored_config_without_sub_switch_keeps_tool_results_off` 一致）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolPrivacySubSwitch {
    #[serde(default)]
    pub filter_tool_results: bool,
}

/// 消息角色是否应脱敏（`assistant`/`model` 跳过；`tool`/`function` 跟随 `tool_results` 子开关）。
pub fn should_redact_message_role(role: Option<&str>, tool_results: bool) -> bool {
    match role {
        Some("assistant" | "model") => false,
        Some("tool" | "function") => tool_results,
        _ => true, // 未知角色按用户文本处理，宁可多脱敏（上游注释原意）
    }
}

/// 内容块 `type` 的文本字段名（返回该块里应该脱敏的字段名列表；不触碰的块返回空数组）。
///
/// - `text`/`input_text`/`output_text` → `["text"]`（始终脱敏）
/// - `tool_result` → 仅当 `tool_results=true` 返回 `["content"]`
/// - `thinking`/`redacted_thinking`/`tool_use`/`image` 等 → `[]`（绝不触碰！）
pub fn content_block_fields_to_redact(block_type: Option<&str>, tool_results: bool) -> &'static [&'static str] {
    match block_type {
        Some("text" | "input_text" | "output_text") => &["text"],
        Some("tool_result") if tool_results => &["content"],
        _ => &[],
    }
}

/// Responses `input` 条目类型的目标字段（与上游 `redact_responses_input` 对齐）。
/// `None` 返回（不改动），否则返回 `Some(field_name)`。
pub fn responses_item_field_to_redact(
    item_role: Option<&str>,
    item_type: Option<&str>,
    tool_results: bool,
) -> Option<&'static str> {
    if matches!(item_role, Some("assistant" | "model")) {
        return None;
    }
    match item_type {
        None | Some("message") => Some("content"),
        Some("function_call_output" | "custom_tool_call_output" | "tool_search_output") if tool_results => Some("output"),
        _ => None,
    }
}

fn redact_value_string_or_array(
    target: &mut Value,
    filter_text: &dyn Fn(&str) -> String,
    tool_results: bool,
    count: &mut usize,
) {
    match target {
        Value::String(s) => {
            let next = filter_text(s);
            if &next != s {
                *count += 1;
                *s = next;
            }
        }
        Value::Array(blocks) => {
            for b in blocks.iter_mut() {
                let Some(obj) = b.as_object_mut() else { continue };
                let bt = obj.get("type").and_then(Value::as_str);
                for field in content_block_fields_to_redact(bt, tool_results) {
                    if let Some(val) = obj.get_mut(*field) {
                        redact_value_string_or_array(val, filter_text, tool_results, count);
                    }
                }
            }
        }
        _ => {}
    }
}

/// 对 Anthropic `messages` / OpenAI Chat `messages` JSON 消息数组应用「工具结果独立子开关」过滤（返回深拷贝，不改入参）。
///
/// 返回 `(过滤后的新 Value, 实际改写文本字段数)`；`thinking`、`redacted_thinking`、`tool_use`（含 input）与 `image` 一律原样保留。
pub fn filter_chat_messages_privacy(
    body: &Value,
    messages_key: &str,
    filter_text: &dyn Fn(&str) -> String,
    tool_results: bool,
) -> (Value, usize) {
    let mut out = body.clone();
    let mut count = 0usize;
    if let Some(msgs) = out.get_mut(messages_key).and_then(Value::as_array_mut) {
        for msg in msgs.iter_mut() {
            let Some(obj) = msg.as_object_mut() else { continue };
            let role = obj.get("role").and_then(Value::as_str);
            if !should_redact_message_role(role, tool_results) {
                continue;
            }
            if let Some(content) = obj.get_mut("content") {
                redact_value_string_or_array(content, filter_text, tool_results, &mut count);
            }
        }
    }
    (out, count)
}

/// 对 OpenAI Responses API `input` 字段应用同样的工具结果子开关规则（返回深拷贝与改写计数）。
pub fn filter_responses_input_privacy(
    body: &Value,
    filter_text: &dyn Fn(&str) -> String,
    tool_results: bool,
) -> (Value, usize) {
    let mut out = body.clone();
    let mut count = 0usize;
    if let Some(input) = out.get_mut("input") {
        match input {
            Value::String(s) => {
                let next = filter_text(s);
                if &next != s {
                    *s = next;
                    count += 1;
                }
            }
            Value::Array(items) => {
                for item in items.iter_mut() {
                    let Some(obj) = item.as_object_mut() else { continue };
                    let role = obj.get("role").and_then(Value::as_str);
                    let ty = obj.get("type").and_then(Value::as_str);
                    if let Some(field) = responses_item_field_to_redact(role, ty, tool_results) {
                        if let Some(val) = obj.get_mut(field) {
                            redact_value_string_or_array(val, filter_text, tool_results, &mut count);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    (out, count)
}

// ============================================================================
// 子项 3：去上游化的本地统计聚合与 Partners 本地账本（零外联、fail-closed）
// ============================================================================

/// 上游 PostHog Key 在本模块中的常量值：**恒为 `None`**（彻底去除硬编码上报密钥）。
pub const UPSTREAM_POSTHOG_KEY: Option<&str> = None;
/// 默认上报目标地址列表：**恒为空切片**（默认安装零外联，任何启动/切换/崩溃路径都没有默认上报地址可发）。
pub const DEFAULT_STATS_ENDPOINTS: &[&str] = &[];

/// Partners 本地计数事件类型（与上游 `partner_events.go` 常量一致）。
pub const PARTNER_SHOWN: &str = "shown";
pub const PARTNER_OPENED: &str = "opened";
pub const PARTNER_KEYS: &str = "keys";
pub const PARTNER_ADDED: &str = "added";
/// 被统计的页面常量（与上游 `PagePlugins` 一致）。
pub const PAGE_PLUGINS: &str = "plugins";
/// 最多保留未结算本地计数的天数（上游 `partnerDays = 14`）。
pub const PARTNER_DAYS_KEPT: u64 = 14;

/// 某类 Partner 计数的每日上限（上游 `partnerCaps`：防循环渲染把计数刷爆）。
pub fn partner_daily_cap(what: &str) -> Option<u32> {
    match what {
        PARTNER_SHOWN | PARTNER_OPENED | PARTNER_KEYS => Some(20),
        PARTNER_ADDED => Some(5),
        _ => None,
    }
}

/// 页面计数每日上限（上游 `pageCaps`）。
pub fn page_daily_cap(page: &str) -> Option<u32> {
    match page {
        PAGE_PLUGINS => Some(20),
        _ => None,
    }
}

/// 一条本地 Partner 日计数（JSON 字段与上游 `PartnerCount` 兼容）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartnerDailyCount {
    pub day: String,
    pub id: String,
    pub what: String,
    pub count: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub slot: String,
}

/// 一条本地页面打开计数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageDailyCount {
    pub day: String,
    pub page: String,
    pub count: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PartnerCountsDisk {
    /// day (YYYY-MM-DD UTC) -> partner_id -> what -> count
    #[serde(default)]
    days: BTreeMap<String, BTreeMap<String, BTreeMap<String, u32>>>,
    /// day -> page -> count
    #[serde(default)]
    pages: BTreeMap<String, BTreeMap<String, u32>>,
}

/// 统计开关（来自本仓/上游 `settings.Counted()` 语义）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatsSwitchSettings {
    /// 用户是否允许做匿名活跃计数（`used`）。
    pub counted_enabled: bool,
}

/// 对应上游 `partnerCounting()` / `stats.Off()` 的环境变量硬关闭检查：
/// `DO_NOT_TRACK` 或 `MAGPIE_NO_STATS` 的值非空且不等于 `"0"` 或 `"false"`（区分大小写，与上游逐字一致）即强制关闭。
pub fn env_hard_disables_stats(lookup: &dyn Fn(&str) -> Option<String>) -> bool {
    for key in ["DO_NOT_TRACK", "MAGPIE_NO_STATS"] {
        if let Some(v) = lookup(key) {
            if !v.is_empty() && v != "0" && v != "false" {
                return true;
            }
        }
    }
    false
}

/// 统计是否应关闭（fail-closed：环境硬关、settings 读取失败或 `counted_enabled == false` 都返回 true）。
pub fn stats_send_disabled(
    lookup: &dyn Fn(&str) -> Option<String>,
    settings: &Result<StatsSwitchSettings, String>,
) -> bool {
    if env_hard_disables_stats(lookup) {
        return true;
    }
    match settings {
        Ok(s) => !s.counted_enabled,
        Err(_) => true, // 上游 Off() 注释：settings nobody can read are not a yes
    }
}

/// 生命周期触发点（用于验证任何路径下默认安装都不产生外联请求）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TelemetryLifecycle {
    Startup,
    ProviderSwitch,
    AccountSwitch,
    CrashRecovery,
    DailyTick,
}

/// 一次拟发出的统计 HTTP 请求描述（本模块从不执行网络发送，只返回经多重门控后的计划）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedTelemetryRequest {
    pub url: String,
    pub body_json: Vec<u8>,
}

/// 生成本地统计计划：默认上报地址列表为空 ⇒ 任何生命周期、任何配置组合都返回空 Vec（零外联）。
///
/// 即使调用方通过自建遥测后端显式传入了自定义端点 `custom_endpoints`，也必须同时满足：
/// ① 环境变量未硬关闭；② settings 可读且 `counted_enabled == true`；③ 当天尚未发送过（`already_sent_for_day`）。
/// 本函数与所在模块**绝不包含任何 HTTP 客户端或 socket 调用代码**——保证抓包视角零外联的结构性事实。
pub fn plan_telemetry_outbound(
    lifecycle: TelemetryLifecycle,
    custom_endpoints: &[&str],
    lookup: &dyn Fn(&str) -> Option<String>,
    settings: &Result<StatsSwitchSettings, String>,
    already_sent_for_day: bool,
    version: &str,
) -> Vec<PlannedTelemetryRequest> {
    let _ = lifecycle; // 生命周期参数只用于契约测试枚举覆盖，发送条件不依赖生命周期放宽
    if !custom_endpoints.is_empty() == false {
        return Vec::new();
    }
    if stats_send_disabled(lookup, settings) || already_sent_for_day {
        return Vec::new();
    }
    custom_endpoints
        .iter()
        .filter(|u| u.starts_with("https://"))
        .map(|base| {
            let url = format!("{}/batch/", base.trim_end_matches('/'));
            let body = serde_json::json!({
                "schema": "buddy-switch-local-aggregate-v1",
                "version": version,
                "event": "local_active_aggregate",
                "api_key": Value::Null,
            });
            let body_json = serde_json::to_vec(&body).unwrap_or_default();
            PlannedTelemetryRequest { url, body_json }
        })
        .collect()
}

/// Partners 本地账本（只落盘本地计数 JSON，不包含任何上报/联网逻辑；移除上游 PostHog key 与上报域名后完整保留本地统计语义）。
pub struct LocalPartnerStatsLedger {
    dir: PathBuf,
    inner: std::sync::Mutex<PartnerCountsDisk>,
}

impl LocalPartnerStatsLedger {
    /// 打开 `<dir>/partner-counts.json`（损坏或不存在时从空账本开始，读写只发生在显式本地调用中）。
    pub fn open(dir: &Path) -> Self {
        let file = dir.join("partner-counts.json");
        let disk = std::fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice::<PartnerCountsDisk>(&b).ok())
            .unwrap_or_default();
        Self {
            dir: dir.to_path_buf(),
            inner: std::sync::Mutex::new(disk),
        }
    }

    fn persist_locked(&self, disk: &PartnerCountsDisk) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec_pretty(disk).map_err(|e| e.to_string())?;
        write_bytes_atomic(self.dir.join("partner-counts.json"), &bytes).map_err(|e| format!("{e:?}"))
    }

    /// 计数一次 Partner 曝光/打开/密钥页/添加行为（`partner_id` 必须是当前仍上架的 Partner；用户自己的 provider 永不计入）。
    ///
    /// 返回本次计数后的累计值；若 `partner_id` 不在 `live_partner_ids` 中则返回 `None` 且不改账本（与上游 `livePartner` 一致）。
    pub fn record_partner_event(
        &self,
        what: &str,
        partner_ids: &[&str],
        live_partner_ids: &BTreeSet<String>,
        _slot: &str,
        utc_day: &str,
        user_counting_enabled: bool,
    ) -> Result<Option<u32>, String> {
        if !user_counting_enabled {
            return Ok(None); // 用户关掉计数则本地也不累积
        }
        let cap = partner_daily_cap(what).ok_or_else(|| format!("未知 Partner 计数类型：{what}"))?;
        let mut disk = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut first_after: Option<u32> = None;
        let mut changed = false;
        for &pid in partner_ids {
            if !live_partner_ids.contains(pid) {
                continue;
            }
            let day_map = disk.days.entry(utc_day.to_string()).or_default();
            let what_map = day_map.entry(pid.to_string()).or_default();
            let entry = what_map.entry(what.to_string()).or_insert(0);
            if *entry < cap {
                *entry += 1;
                changed = true;
            }
            if first_after.is_none() {
                first_after = Some(*entry);
            }
        }
        if changed {
            // 顺便裁剪超出 14 天保留窗口的旧日期（由 prune_old_days 显式执行亦可，这里只做容量安全裁剪）
            self.persist_locked(&disk)?;
        }
        Ok(first_after)
    }

    /// 记录 Plugins 页面打开（每日最多 `page_daily_cap("plugins")` = 20 次）。
    pub fn record_page_open(
        &self,
        page: &str,
        utc_day: &str,
        user_counting_enabled: bool,
    ) -> Result<u32, String> {
        if !user_counting_enabled {
            return Ok(0);
        }
        let cap = page_daily_cap(page).ok_or_else(|| format!("未知统计页面：{page}"))?;
        let mut disk = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let entry = disk
            .pages
            .entry(utc_day.to_string())
            .or_default()
            .entry(page.to_string())
            .or_insert(0);
        if *entry < cap {
            *entry += 1;
        }
        let val = *entry;
        self.persist_locked(&disk)?;
        Ok(val)
    }

    /// 返回指定 UTC 日之前（不含今天，今天还没结束不计入）且处于最近 14 天窗口内的本地计数快照。
    pub fn ended_day_counts(&self, today_utc_day: &str) -> Vec<PartnerDailyCount> {
        let disk = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let cutoff_day = shift_day_minus(today_utc_day, PARTNER_DAYS_KEPT as i64).unwrap_or_default();
        let mut out = Vec::new();
        for (day, partners) in &disk.days {
            if day.as_str() >= today_utc_day || day.as_str() < cutoff_day.as_str() {
                continue;
            }
            for (pid, whats) in partners {
                for (what, &count) in whats {
                    out.push(PartnerDailyCount {
                        day: day.clone(),
                        id: pid.clone(),
                        what: what.clone(),
                        count,
                        slot: String::new(),
                    });
                }
            }
        }
        out.sort_by(|a, b| (&a.day, &a.id, &a.what).cmp(&(&b.day, &b.id, &b.what)));
        out
    }

    /// 裁剪本地账本，仅保留 `[today - 13, today]` 共 14 天的数据并落盘，返回删除的旧天数日期列表。
    pub fn prune_to_14_days(&self, today_utc_day: &str) -> Result<Vec<String>, String> {
        let cutoff = shift_day_minus(today_utc_day, PARTNER_DAYS_KEPT as i64 - 1)
            .ok_or_else(|| "非法日期格式（需要 YYYY-MM-DD）".to_string())?;
        let mut disk = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let removed: Vec<String> = disk.days.keys().filter(|d| d.as_str() < cutoff.as_str()).cloned().collect();
        for d in &removed {
            disk.days.remove(d);
        }
        let removed_pages: Vec<String> = disk.pages.keys().filter(|d| d.as_str() < cutoff.as_str()).cloned().collect();
        for d in removed_pages {
            disk.pages.remove(&d);
        }
        self.persist_locked(&disk)?;
        Ok(removed)
    }

    /// 本地汇总快照（纯本地 JSON 字符串，只含计数，不发送网络请求）。
    pub fn local_snapshot_json(&self) -> Value {
        let disk = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        serde_json::to_value(&*disk).unwrap_or_else(|_| serde_json::json!({}))
    }
}

fn shift_day_minus(day: &str, days: i64) -> Option<String> {
    use chrono::{Duration, NaiveDate};
    let d = NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    Some((d - Duration::days(days)).format("%Y-%m-%d").to_string())
}

// ============================================================================
// 单元与集成测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::sync::Arc;

#[test]
    fn hmac_sha256_matches_rfc4231_case1_and_case2() {
        // RFC 4231 Test Case 1
        let key1 = vec![0x0bu8; 20];
        let out1 = hmac_sha256(&key1, &[b"Hi There"]);
        assert_eq!(
            to_hex(&out1),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        // RFC 4231 Test Case 2
        let out2 = hmac_sha256(b"Jefe", &[b"what do ya want ", b"for nothing?"]);
        assert_eq!(
            to_hex(&out2),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn tag_placeholders_match_python_cross_language_golden_vectors() {
        // Python: key=bytes(range(32)), HMAC-SHA256(kind + b"\x00" + value)[:5] -> base64.b32encode().decode().lower()
        let mut key = [0u8; 32];
        for (i, b) in key.iter_mut().enumerate() {
            *b = i as u8;
        }
        assert_eq!(compute_tag("secret", "sk-test-123", &key), "{{secret_scjsa7h7}}");
        assert_eq!(
            compute_tag("SECRET", "sk-ant-api03-abcdef", &key),
            "{{SECRET_5mtx4lxk}}"
        );
        assert_eq!(
            compute_tag("WALLET_KEY", "0xdeadbeef", &key),
            "{{WALLET_KEY_zyp5i2nc}}"
        );
    }

    #[test]
    fn base32_nopad_encoder_known_vectors() {
        // RFC 4648 Section 10 标准测试向量（去掉 '=' 填充）
        assert_eq!(base32_nopad_encode(b""), "");
        assert_eq!(base32_nopad_encode(b"f"), "MY");
        assert_eq!(base32_nopad_encode(b"fo"), "MZXQ");
        assert_eq!(base32_nopad_encode(b"foo"), "MZXW6");
        assert_eq!(base32_nopad_encode(b"foob"), "MZXW6YQ");
        assert_eq!(base32_nopad_encode(b"fooba"), "MZXW6YTB");
        assert_eq!(base32_nopad_encode(b"foobar"), "MZXW6YTBOI");
    }

    #[test]
    fn constant_time_eq_works() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
    }

    #[test]
    fn redact_key_created_32_bytes_and_survives_reload() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("redact-home");
        let k1 = load_or_create_redact_key(&dir).unwrap();
        assert_eq!(k1.len(), 32);
        assert!(!k1.iter().all(|&b| b == 0), "随机密钥不能全零");
        let raw = std::fs::read(dir.join(REDACT_KEY_FILENAME)).unwrap();
        assert_eq!(raw.len(), 32);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join(REDACT_KEY_FILENAME)).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "redact.key 权限必须为 0600");
        }
        // 不同实例（模拟网关重启）读到同一份密钥
        let k2 = load_or_create_redact_key(&dir).unwrap();
        assert_eq!(k1, k2);
        let v1 = PlaceholderVault::new(k1, 100);
        let v2 = PlaceholderVault::new(k2, 100);
        assert_eq!(
            v1.placeholder("SECRET", "sk-super-secret-9999"),
            v2.placeholder("SECRET", "sk-super-secret-9999"),
            "跨实例/重启同一密钥与原文生成的占位符必须逐字节一致"
        );
    }

    #[test]
    fn redact_key_load_truncates_long_existing_file_like_upstream() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(REDACT_KEY_FILENAME);
        let mut long = vec![0x42u8; 40];
        long[0] = 0x7f;
        std::fs::write(&path, &long).unwrap();
        let k = load_or_create_redact_key(tmp.path()).unwrap();
        assert_eq!(k, &long[..32], "上游 loadKey 对 >=32B 文件取前 32B");
    }

    #[test]
    fn unmask_roundtrip_and_lru_half_eviction() {
        let key = [7u8; 32];
        let vault = PlaceholderVault::new(key, 8); // max=8 -> 达到 8 后插入第 9 个触发淘汰最老一半（4 个）
        let mut placeholders = Vec::new();
        for i in 0..8 {
            placeholders.push(vault.placeholder("SECRET", &format!("val-{i}-secret")));
        }
        assert_eq!(vault.len(), 8);
        // 刷新第 0 个为最新使用
        assert_eq!(vault.unmask(&placeholders[0]), "val-0-secret");
        // 再插入 2 个使 len=9/10 >= 8 触发淘汰（第 9 个插入时 len=8 >= 8 触发 makeRoom）
        let p8 = vault.placeholder("SECRET", "val-8-secret");
        assert_eq!(vault.len(), 5, "8 条满容量后插入第 9 条应淘汰最久未用 4 条，保留 5 条");
        // 刚访问过的 p0 应保留，最老的 p1..p4 应被淘汰
        assert!(vault.knows_placeholder(&placeholders[0]));
        assert!(!vault.knows_placeholder(&placeholders[1]));
        assert!(!vault.knows_placeholder(&placeholders[2]));
        assert!(!vault.knows_placeholder(&placeholders[3]));
        assert!(!vault.knows_placeholder(&placeholders[4]));
        assert!(vault.knows_placeholder(&p8));
        // 被驱逐的占位符还原时原样保留不 panic
        assert_eq!(vault.unmask(&placeholders[1]), placeholders[1]);
        // 正常占位符与模板双花括号混排时不误吞
        let mixed = format!("Hello {} and ", placeholders[0]) + "{{user_input}} end " + &p8;
        assert_eq!(vault.unmask(&mixed), "Hello val-0-secret and {{user_input}} end val-8-secret");
    }

    #[test]
    fn sentinel_placeholder_validity_strict() {
        assert!(is_valid_placeholder_inner("secret_scjsa7h7"));
        assert!(!is_valid_placeholder_inner("short_abc"));
        assert!(!is_valid_placeholder_inner("_scjsa7h7"));
        assert!(!is_valid_placeholder_inner("kind_scjsa7h!"));
    }

    #[test]
    fn redact_sent_file_has_magic_count_width_and_zero_plaintext() {
        let tmp = tempfile::tempdir().unwrap();
        let key = [11u8; 32];
        let secret = "Wm6cacheCc29qy-super-sensitive-token";
        let other = "Xy7knownAcross42-another-secret";
        let route = "relay-anthropic-user-tenant-a";
        let idx = RedactSentIndex::open(tmp.path(), key, 100);
        let text1 = format!("system prefix with {secret} here, and later {other}");
        let start1 = text1.find(secret).unwrap();
        idx.record_spans(route, text1.as_bytes(), &[(start1, start1 + secret.len())]);
        idx.flush().unwrap();

        let raw = std::fs::read(tmp.path().join(REDACT_SENT_FILENAME)).unwrap();
        assert!(raw.starts_with(b"magpie-sent 3\n"), "魔数必须为 magpie-sent 3\\n");
        assert_eq!(
            &raw[SENT_MAGIC_V3.len()..SENT_MAGIC_V3.len() + 5],
            &encode_uvarint_padded5(1, 0),
            "头部 5 字节定宽 Uvarint 编码必须精确一致"
        );
        let (_, consumed) = decode_uvarint(&raw[SENT_MAGIC_V3.len()..SENT_MAGIC_V3.len() + 5]).unwrap();
        assert!(consumed <= 5);
        for needle in [secret.as_bytes(), other.as_bytes(), route.as_bytes()] {
            assert!(
                !raw.windows(needle.len()).any(|w| w == needle),
                "redact-sent 文件中绝不能包含明文 secret 或 route 原文"
            );
        }
    }

    #[test]
    fn redact_sent_decisions_outlive_restart_and_keep_prior_boundaries() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let k1 = load_or_create_redact_key(dir).unwrap();
        let idx1 = RedactSentIndex::open(dir, k1, 100);

        // 场景（对齐上游 TestSentMaskingOutlivesARestart 核心不变量）：
        // secret S 在系统提示词里本轮**已知道**所以要脱敏；但另一个值 other 只在后面工具输出里才知道，
        // 在系统提示词第一次发送时它**没有**被脱敏。跨重启后重放整段会话时，系统提示词里 other 必须仍保持明文（否则 cache 前缀失效）。
        let sys_prefix = "You are an agent. Staging key is S, and internal hint is HINT_VALUE_XYZ.";
        let sys_bytes = sys_prefix.as_bytes();
        let s_start = sys_prefix.find('S').unwrap();
        // 本轮：只遮蔽了 S 的位置，没遮蔽 HINT_VALUE_XYZ 的位置
        idx1.record_spans("relay-chat", sys_bytes, &[(s_start, s_start + 1)]);
        idx1.flush().unwrap();

        // 模拟重启：新建内存索引实例
        let k2 = load_or_create_redact_key(dir).unwrap();
        let idx2 = RedactSentIndex::open(dir, k2, 100);
        let remembered = idx2.lookup_spans("relay-chat", sys_bytes).expect("重启后应命中已有发送记忆");
        assert_eq!(remembered, vec![(s_start, s_start + 1)], "重启后该文本的脱敏位置必须与重启前完全一致");
        // 不同 route 不应串用别的会话的记忆
        assert!(idx2.lookup_spans("relay-other-route", sys_bytes).is_none());

        // 用占位符验证跨重启占位字符串也一致（保证 prompt 文本逐字节相同）
        let v1 = PlaceholderVault::new(k1, 100);
        let v2 = PlaceholderVault::new(k2, 100);
        assert_eq!(v1.placeholder("API_KEY", "S"), v2.placeholder("API_KEY", "S"));
    }

    #[test]
    fn redact_sent_corrupt_or_truncated_files_are_not_partially_loaded() {
        let tmp = tempfile::tempdir().unwrap();
        let key = [3u8; 32];
        let idx = RedactSentIndex::open(tmp.path(), key, 100);
        for i in 0..10u32 {
            idx.record_spans("r", format!("text-{i}").as_bytes(), &[(0, 4)]);
        }
        idx.flush().unwrap();
        let raw = std::fs::read(tmp.path().join(REDACT_SENT_FILENAME)).unwrap();

        for cut in [0usize, 3, 14, 16, 19, raw.len() / 2, raw.len() - 2] {
            std::fs::write(tmp.path().join(REDACT_SENT_FILENAME), &raw[..cut]).unwrap();
            let reopened = RedactSentIndex::open(tmp.path(), key, 100);
            assert_eq!(
                reopened.entry_count(),
                0,
                "截断长度 {cut} 的文件不应被部分加载（对齐上游 'A file that can't be read whole is not read at all'）"
            );
        }
        // 未知魔数
        let mut bad = raw.clone();
        bad[0] = b'X';
        std::fs::write(tmp.path().join(REDACT_SENT_FILENAME), &bad).unwrap();
        assert_eq!(RedactSentIndex::open(tmp.path(), key, 100).entry_count(), 0);
        // 版本 v2 魔数兼容读取（记录布局相同）
        let mut v2 = raw.clone();
        v2[..SENT_MAGIC_V3.len()].copy_from_slice(b"magpie-sent 2\n");
        std::fs::write(tmp.path().join(REDACT_SENT_FILENAME), &v2).unwrap();
        assert_eq!(RedactSentIndex::open(tmp.path(), key, 100).entry_count(), 10);
    }

    #[test]
    fn redact_sent_bounded_entries_capacity() {
        let tmp = tempfile::tempdir().unwrap();
        let idx = RedactSentIndex::open(tmp.path(), [5u8; 32], 20); // 最小 16，传 20 即 cap=20
        for i in 0..100 {
            idx.record_spans("r", format!("unique-body-{i}").as_bytes(), &[(0, 2)]);
        }
        assert!(idx.entry_count() <= 20, "条目数应有界，实际 {}", idx.entry_count());
    }

    #[test]
    fn uvarint_fixed_width_and_standard_decode_agree() {
        for value in [0u64, 1, 127, 128, 300, 65535, 1_000_000, 10_000_000] {
            let buf = encode_uvarint_padded5(value, 0);
            assert_eq!(buf.len(), 5);
            let (decoded, used) = decode_uvarint(&buf).expect("定宽 5 字节必定有终止字节");
            assert_eq!(decoded, value, "Uvarint 解出的值应与原值一致");
            assert_eq!(used, 5, "前 4 字节全部延续、第 5 字节终止，故消费长度恰好是 5");
        }
        assert!(decode_uvarint(&[0x80, 0x80]).is_none(), "无终止字节应返回 None");
    }

    #[test]
    fn redact_key_never_enters_backups() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("sub")).unwrap();
        let key_file = tmp.path().join(REDACT_KEY_FILENAME);
        let nested_key = tmp.path().join("sub").join(REDACT_KEY_FILENAME);
        let cfg_file = tmp.path().join("providers.json");
        std::fs::write(&key_file, [1u8; 32]).unwrap();
        std::fs::write(&nested_key, [2u8; 32]).unwrap();
        std::fs::write(&cfg_file, b"{}").unwrap();

        let candidates = vec![key_file.clone(), nested_key.clone(), cfg_file.clone()];
        let filtered = filter_backup_candidates(&candidates, tmp.path());
        assert_eq!(filtered, vec![cfg_file], "根目录和子目录下的 redact.key 都必须被排除在备份之外");

        assert!(is_excluded_from_backup("redact.key"));
        assert!(is_excluded_from_backup("REDacT.KeY"));
        assert!(is_excluded_from_backup("a\\b\\redact.key"));
        assert!(!is_excluded_from_backup("my-redact.key.json"));
    }

    #[test]
    fn entropy_thresholds_and_alphabet_cap_match_reference() {
        // 全同字符熵为 0
        assert!(!entropy_at_least("aaaaaaaaaaaaaaaaaaaa", ENTROPY_MIN));
        // 不同字符数上限剪枝：32 种不同字符最大熵 log2(32)=5.0 < 5.1 → false
        let thirty_two_distinct = "0123456789abcdefghijklmnopqrstuv"; // 32 个不同字符（每字符 1 次）
        assert_eq!(thirty_two_distinct.len(), 32);
        assert!(!entropy_at_least(thirty_two_distinct, 5.1));
        assert!(entropy_at_least(thirty_two_distinct, 5.0));
        // 纯 hex 字符最多 16 个不同字符，最大熵 4.0 → 达不到 4.8 严格阈值
        let hex64 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert!(entropy_at_least(hex64, 4.0));
        assert!(!entropy_at_least(hex64, 4.8), "hex 字符表上限 4.0 bits 不应通过 4.8 严格阈值");
    }

    #[test]
    fn high_entropy_candidates_respect_context_hex_uuid_template_and_path() {
        // 真高熵随机 token（大小写数字混合 32 字节）
        let token = "aB3xK9pLmN2qR7sT5vW1zY8cD4fG6hJ0kL";
        assert!(token.len() >= 20);
        // 无关键词上下文需要 >=4.8
        assert!(is_high_entropy_secret_candidate(token, 0, token.len()), "真随机混合 token 熵足够高，无上下文也应命中");

        // 赋值强上下文：`api_key=<token>` 只应判定值本身，左侧变量名不参与 value 判定
        let assigned = format!("api_key={token}");
        let vs = assigned.find('=').unwrap() + 1;
        assert!(is_high_entropy_secret_candidate(&assigned, vs, assigned.len()));

        // 32 位纯 hex MD5 / UUID / 模板变量即使前置 token= 也豁免
        let md5 = "d41d8cd98f00b204e9800998ecf8427e";
        assert!(!is_high_entropy_secret_candidate(md5, 0, md5.len()));
        let with_key_md5 = format!("token={md5}");
        assert!(!is_high_entropy_secret_candidate(&with_key_md5, 6, with_key_md5.len()), "纯 hex 哈希明确豁免");
        let uuid = "550e8400-e29b-41d4-a716-446655440000";
        let with_key_uuid = format!("token={uuid}");
        assert!(!is_high_entropy_secret_candidate(&with_key_uuid, 6, with_key_uuid.len()));
        let tpl = "${MY_SECRET_TOKEN_VALUE}";
        let wrapped = format!("token={tpl}");
        let ts = wrapped.find('$').unwrap();
        assert!(!is_high_entropy_secret_candidate(&wrapped, ts, wrapped.len()), "模板变量不命中");

        // 路径边界中的片段（无强上下文）不误报
        let path_text = format!("https://example.com/{token}");
        assert!(!is_high_entropy_secret_candidate(&path_text, 20, 20 + token.len()), "URL 路径片段无强上下文豁免");

        // 业务 ID 赋值豁免
        let biz = "order_id=9xY8wZ7vU6tR5sQ4pO3nM2kL";
        assert!(!is_high_entropy_secret_candidate(biz, 9, biz.len()));
        // 但含 key/secret/token 的变量名结尾 _id 不能豁免（如 AWS_ACCESS_KEY_ID 长度≥20 时按密钥上下文处理）
        assert!(!is_business_id_assignment("AWS_ACCESS_KEY_ID=AbCdEfGhIjKlMnOpQrStUvWxYz"));
    }

    #[test]
    fn context_strength_distinguishes_strong_weak_and_none() {
        assert_eq!(secret_context_strength("password = abcdef", 11, 17), ContextStrength::Strong);
        assert_eq!(secret_context_strength("Authorization: Bearer abcdef", 22, 28), ContextStrength::Strong);
        let no_kw = "hello world, ordinary prose text";
        assert_eq!(secret_context_strength(no_kw, 15, 20), ContextStrength::None);
        let weak_text = "token random words between abcdef";
        let ws = weak_text.find("abcdef").unwrap();
        assert_eq!(secret_context_strength(weak_text, ws, ws + 6), ContextStrength::Weak);
    }

    #[test]
    fn ipv4_exemption_only_loopback_unspecified_broadcast_and_bounded() {
        // 回环、未指定、广播豁免
        assert!(should_exempt_ipv4("server at 127.0.0.1 ok", 10, 19));
        assert!(should_exempt_ipv4("127.255.255.254", 0, 15));
        assert!(should_exempt_ipv4("0.0.0.0", 0, 7));
        assert!(should_exempt_ipv4("255.255.255.255", 0, 15));
        // 内网 192.168.x / 10.x 属于 PII 不豁免（上游 tests.rs 明确 assert_hit("内网机器 192.168.1.10", "[IP]")）
        assert!(!should_exempt_ipv4("内网机器 192.168.1.10", 11, 22));
        assert!(!should_exempt_ipv4("http://10.0.0.5:3000", 7, 15));
        // 邻接数字或点不算独立 IP（版本号 10.1.2.3.4 不能截出子串）
        let embedded = "v10.0.0.5.1";
        let s = embedded.find("10.0.0.5").unwrap();
        assert!(!is_ipv4_bounded(embedded, s, s + 8), "左侧紧邻 '.' 或右侧紧邻 '.' 均应判定非边界");
        assert!(!is_ipv4_bounded("2127.0.0.1", 1, 9));
    }

    #[test]
    fn tool_results_subswitch_defaults_off_and_respects_blocks() {
        // 反序列化缺字段时默认 false（上游同名测试契约）
        let cfg: ToolPrivacySubSwitch = serde_json::from_str("{}").unwrap();
        assert!(!cfg.filter_tool_results);

        let secret = "MY_SECRET_TOKEN_123";
        let body = serde_json::json!({
            "messages": [
                {"role": "user", "content": format!("user has {secret}")},
                {"role": "assistant", "content": format!("assistant repeats {secret}")},
                {"role": "user", "content": [
                    {"type": "text", "text": format!("see {secret}")},
                    {"type": "tool_result", "tool_use_id": "t1", "content": format!("tool out {secret}")},
                    {"type": "tool_use", "id": "t2", "name": "bash", "input": {"cmd": format!("cat {secret}")}}
                ]},
                {"role": "tool", "tool_call_id": "t3", "content": format!("openai tool {secret}")},
                {"role": "user", "content": [{"type": "thinking", "thinking": format!("think {secret}")}]}
            ]
        });
        let marker = |s: &str| s.replace(secret, "[MASKED]");

        // 默认关：工具结果和 OpenAI tool 角色原文不动，user 文本照常脱敏
        let (off, changed_off) = filter_chat_messages_privacy(&body, "messages", &marker, false);
        let msgs_off = off["messages"].as_array().unwrap();
        assert_eq!(msgs_off[0]["content"], "user has [MASKED]");
        assert_eq!(msgs_off[1]["content"], format!("assistant repeats {secret}"), "assistant 消息绝不改动");
        let blocks_off = msgs_off[2]["content"].as_array().unwrap();
        assert_eq!(blocks_off[0]["text"], "see [MASKED]");
        assert_eq!(blocks_off[1]["content"], format!("tool out {secret}"), "子开关关闭时 tool_result 不动");
        assert_eq!(blocks_off[2]["input"]["cmd"], format!("cat {secret}"), "tool_use 参数永不改动");
        assert_eq!(msgs_off[3]["content"], format!("openai tool {secret}"));
        assert_eq!(msgs_off[4]["content"][0]["thinking"], format!("think {secret}"), "thinking 块永不改动");
        assert!(changed_off >= 2);

        // 打开子开关：tool_result 与 tool/function 角色都被脱敏，thinking/tool_use 仍不动
        let (on, _) = filter_chat_messages_privacy(&body, "messages", &marker, true);
        let msgs_on = on["messages"].as_array().unwrap();
        assert_eq!(msgs_on[2]["content"][1]["content"], "tool out [MASKED]");
        assert_eq!(msgs_on[3]["content"], "openai tool [MASKED]");
        assert_eq!(msgs_on[2]["content"][2]["input"]["cmd"], format!("cat {secret}"));
        assert_eq!(msgs_on[4]["content"][0]["thinking"], format!("think {secret}"));
    }

    #[test]
    fn responses_input_tool_results_subswitch() {
        let secret = "TOK_SECRET_999";
        let body = serde_json::json!({
            "input": [
                {"role": "user", "content": [{"type": "input_text", "text": format!("u {secret}")}]},
                {"type": "function_call_output", "call_id": "c1", "output": format!("out {secret}")},
                {"type": "custom_tool_call_output", "output": [{"type": "output_text", "text": format!("custom {secret}")}]},
                {"type": "tool_search_output", "output": format!("search {secret}"), "tools": [{"name": "keep_me"}]},
                {"type": "function_call", "arguments": format!("{{\"k\":\"{secret}\"}}")}
            ]
        });
        let marker = |s: &str| s.replace(secret, "[R]");
        let (off, _) = filter_responses_input_privacy(&body, &marker, false);
        assert_eq!(off["input"][0]["content"][0]["text"], "u [R]");
        assert_eq!(off["input"][1]["output"], format!("out {secret}"));
        assert_eq!(off["input"][4]["arguments"], format!("{{\"k\":\"{secret}\"}}"));

        let (on, _) = filter_responses_input_privacy(&body, &marker, true);
        assert_eq!(on["input"][1]["output"], "out [R]");
        assert_eq!(on["input"][2]["output"][0]["text"], "custom [R]");
        assert_eq!(on["input"][3]["output"], "search [R]");
        assert_eq!(on["input"][3]["tools"][0]["name"], "keep_me", "工具定义本体不改动");
        assert_eq!(on["input"][4]["arguments"], format!("{{\"k\":\"{secret}\"}}"), "function_call 参数非 tool_result 不动");
    }

    #[test]
    fn stats_env_truthy_exact_and_fail_closed_settings() {
        let lookup_with = |pairs: &[(&str, &str)]| {
            let m: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            move |k: &str| m.get(k).cloned()
        };
        // 上游精确语义：非空且 != "0" 且 != "false" → 关闭
        assert!(!env_hard_disables_stats(&lookup_with(&[])));
        assert!(!env_hard_disables_stats(&lookup_with(&[("DO_NOT_TRACK", "0"), ("MAGPIE_NO_STATS", "false")])));
        assert!(env_hard_disables_stats(&lookup_with(&[("DO_NOT_TRACK", "1")])));
        assert!(env_hard_disables_stats(&lookup_with(&[("MAGPIE_NO_STATS", "yes")])));
        assert!(env_hard_disables_stats(&lookup_with(&[("DO_NOT_TRACK", "false")])).not());
        // 大小写敏感核对上游：`v != "false"`（"False" 大写 F 在上游原代码中属于 != "false"，因此也会触发 off）
        assert!(env_hard_disables_stats(&lookup_with(&[("DO_NOT_TRACK", "False")])));

        // settings 不可读 fail-closed
        assert!(stats_send_disabled(&lookup_with(&[]), &Err("io error".into())));
        assert!(stats_send_disabled(&lookup_with(&[]), &Ok(StatsSwitchSettings { counted_enabled: false })));
        assert!(!stats_send_disabled(&lookup_with(&[]), &Ok(StatsSwitchSettings { counted_enabled: true })));
    }

    trait BoolNot {
        fn not(self) -> bool;
    }
    impl BoolNot for bool {
        fn not(self) -> bool {
            !self
        }
    }

    #[test]
    fn zero_egress_across_all_lifecycles_and_switch_combinations() {
        assert_eq!(UPSTREAM_POSTHOG_KEY, None);
        assert!(DEFAULT_STATS_ENDPOINTS.is_empty(), "默认上报地址列表必须为空 = 零外联");
        let lifecycles = [
            TelemetryLifecycle::Startup,
            TelemetryLifecycle::ProviderSwitch,
            TelemetryLifecycle::AccountSwitch,
            TelemetryLifecycle::CrashRecovery,
            TelemetryLifecycle::DailyTick,
        ];
        let env_cases: Vec<Vec<(&str, &str)>> = vec![
            vec![],
            vec![("DO_NOT_TRACK", "1")],
            vec![("MAGPIE_NO_STATS", "1")],
            vec![("DO_NOT_TRACK", "0")],
        ];
        let settings_cases = [
            Err("unreadable".to_string()),
            Ok(StatsSwitchSettings { counted_enabled: false }),
            Ok(StatsSwitchSettings { counted_enabled: true }),
        ];
        for lc in lifecycles {
            for env in &env_cases {
                let map: HashMap<String, String> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
                let lookup = |k: &str| map.get(k).cloned();
                for s in &settings_cases {
                    // 默认安装（custom_endpoints 传空）：所有组合一律 0 请求
                    let reqs = plan_telemetry_outbound(lc, DEFAULT_STATS_ENDPOINTS, &lookup, s, false, "1.2.3");
                    assert!(reqs.is_empty(), "默认安装下任何路径都不得产生外联请求：lc={lc:?} env={env:?}");
                }
            }
        }
        // 即便用户显式配置了自建 https 收集端点：环境硬关、配置不可读、当天已发送三种情况下也都不能发
        let custom = ["https://collector.example.invalid"];
        let no_env = |_k: &str| None;
        assert!(plan_telemetry_outbound(
            TelemetryLifecycle::Startup,
            &custom,
            &no_env,
            &Ok(StatsSwitchSettings { counted_enabled: true }),
            false,
            "1.0"
        ).len() == 1);
        assert!(plan_telemetry_outbound(
            TelemetryLifecycle::Startup,
            &custom,
            &|k: &str| if k == "DO_NOT_TRACK" { Some("1".into()) } else { None },
            &Ok(StatsSwitchSettings { counted_enabled: true }),
            false,
            "1.0"
        ).is_empty());
        assert!(plan_telemetry_outbound(
            TelemetryLifecycle::Startup,
            &custom,
            &no_env,
            &Err("read fail".into()),
            false,
            "1.0"
        ).is_empty());
        assert!(plan_telemetry_outbound(
            TelemetryLifecycle::Startup,
            &custom,
            &no_env,
            &Ok(StatsSwitchSettings { counted_enabled: true }),
            true,
            "1.0"
        ).is_empty());
    }

    #[test]
    fn partner_local_ledger_caps_live_only_14_days_and_persistence() {
        let tmp = tempfile::tempdir().unwrap();
        let ledger = LocalPartnerStatsLedger::open(tmp.path());
        let live: BTreeSet<String> = ["partner-a", "partner-b"].iter().map(|s| s.to_string()).collect();
        let day = "2026-12-20";

        // 不在上架列表的 partner（如用户自建 provider）不计入
        assert_eq!(
            ledger.record_partner_event(PARTNER_SHOWN, &["not-live"], &live, "plugins", day, true).unwrap(),
            None
        );
        // 日上限：shown 上限 20（连续 25 次只累计到 20）
        let mut last = 0;
        for _ in 0..25 {
            last = ledger
                .record_partner_event(PARTNER_SHOWN, &["partner-a"], &live, "plugins", day, true)
                .unwrap()
                .unwrap();
        }
        assert_eq!(last, 20, "shown 每日上限必须为 20，超出不增长");
        // added 上限 5
        for _ in 0..8 {
            ledger.record_partner_event(PARTNER_ADDED, &["partner-b"], &live, "", day, true).unwrap();
        }
        // 关用户开关不累计
        assert_eq!(
            ledger.record_partner_event(PARTNER_OPENED, &["partner-a"], &live, "", day, false).unwrap(),
            None
        );
        // 页面计数上限 20
        for _ in 0..25 {
            ledger.record_page_open(PAGE_PLUGINS, day, true).unwrap();
        }

        // 重开持久化检查
        let reopened = LocalPartnerStatsLedger::open(tmp.path());
        let snap = reopened.local_snapshot_json();
        assert_eq!(snap["days"]["2026-12-20"]["partner-a"]["shown"], 20);
        assert_eq!(snap["days"]["2026-12-20"]["partner-b"]["added"], 5);
        assert_eq!(snap["pages"]["2026-12-20"]["plugins"], 20);
        // 未结束当天不包含在 ended_day_counts
        assert_eq!(reopened.ended_day_counts("2026-12-20").len(), 0);
        let ended = reopened.ended_day_counts("2026-12-21");
        assert!(ended.iter().any(|c| c.id == "partner-a" && c.what == PARTNER_SHOWN && c.count == 20));

        // 跨 14 天裁剪：含当天共 14 天窗口为 [2026-12-16, 2026-12-29]；12-15 被删、12-16 保留、12-20 在窗口内也保留
        ledger.record_partner_event(PARTNER_SHOWN, &["partner-a"], &live, "", "2026-12-15", true).unwrap();
        ledger.record_partner_event(PARTNER_SHOWN, &["partner-a"], &live, "", "2026-12-16", true).unwrap();
        ledger.record_partner_event(PARTNER_SHOWN, &["partner-a"], &live, "", "2026-12-28", true).unwrap();
        let removed = ledger.prune_to_14_days("2026-12-29").unwrap();
        assert!(removed.contains(&"2026-12-15".to_string()));
        assert!(!removed.contains(&"2026-12-16".to_string()));
        assert!(!removed.contains(&"2026-12-20".to_string()));
        assert!(!removed.contains(&"2026-12-28".to_string()));
        let after = LocalPartnerStatsLedger::open(tmp.path()).local_snapshot_json();
        assert!(after["days"].get("2026-12-15").is_none());
        assert!(after["days"].get("2026-12-16").is_some());
        assert!(after["days"].get("2026-12-28").is_some());
    }

    #[test]
    fn multi_thread_placeholder_consistency_under_concurrency() {
        let vault = Arc::new(PlaceholderVault::new([99u8; 32], 200_000));
        let mut handles = Vec::new();
        for t in 0..8 {
            let v = Arc::clone(&vault);
            handles.push(std::thread::spawn(move || {
                let mut out = Vec::new();
                for i in 0..50 {
                    let raw = format!("thread-{t}-secret-{i}");
                    let p = v.placeholder("SECRET", &raw);
                    out.push((raw, p));
                }
                out
            }));
        }
        let results: Vec<Vec<(String, String)>> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        let mut seen_raw_to_tag: HashMap<String, String> = HashMap::new();
        for batch in results {
            for (raw, tag) in batch {
                if let Some(prev) = seen_raw_to_tag.get(&raw) {
                    assert_eq!(prev, &tag);
                }
                seen_raw_to_tag.insert(raw, tag);
            }
        }
        // 全部不同原文（8*50=400）占位符应无冲突
        let distinct_tags: HashSet<&String> = seen_raw_to_tag.values().collect();
        assert_eq!(distinct_tags.len(), 400, "400 个不同密钥不应出现占位符哈希碰撞");
    }
}
