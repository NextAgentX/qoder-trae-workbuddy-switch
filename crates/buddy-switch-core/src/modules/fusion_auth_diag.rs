//! 认证诊断导出脱敏与多信号运行状态判定矩阵（主方案 `docs/specs/DUAL-UPSTREAM-FUSION-ARCH.md` FP-05 COMP-12 子项 2、3）。
//!
//! 本子模块覆盖范围（诚实界定，**不含** COMP-12 子项 1 的 6 条需核对登录入口端到端核对）：
//! - **子项 2（CC-AUTH-37，`Authorization`/`Cookie`/`refresh_token`/私钥零明文）**：
//!   - [`SecretScanner`]：纯 Rust 手写多规则扫描器（零正则依赖），支持字段级结构化 JSON 指针定位 + 文本词法规则 +
//!     **多层嵌套展开**（JSON 字符串值内嵌 JSON、base64 / base64url 无填充编码载荷、URL 百分号编码参数、gzip 压缩日志、
//!     ZIP 归档内嵌套条目），设最大展开深度（默认 6）与每条目解码字节预算（默认 32 MiB）防解压炸弹；
//!     所有发现（[`SecretFinding`]）只保存规则 ID、文件/JSON 路径位置与命中长度，**绝不携带明文密钥片段**。
//!   - [`redact_secrets_in_text`] 与 [`sanitize_json_value`]：脱敏输出与扫描器自洽（脱敏后再扫描恒为 0 发现，且重复脱敏幂等）。
//!   - [`export_diagnostic_bundle`]：先脱敏生成 ZIP，落盘后用独立 `SecretScanner` 对成品 ZIP 做二次零泄密复扫（fail-closed：
//!     复扫非 0 立即删除文件并报错）；[`run_gitleaks_if_available`] 在本机 PATH 安装了 `gitleaks` 时自动以 `--redact=100` 模式
//!     执行外部 gitleaks 扫描并返回其 JSON 报告命中数，未安装时如实返回 [`GitleaksRunStatus::NotInstalled`]，绝不伪称已执行。
//!
//! - **子项 3（CC-AUTH-38，8 类客户端运行状态多信号交叉矩阵）**：
//!   - 8 类内置 `ClientSignalProfile`（`claude`、`codex`、`cursor`、`gemini`、`codebuddy`、`qoder`、`opencode`、`claude-desktop`），
//!     每个 profile 的可执行名均注明已核实来源锚点；不虚构 CLI 固定监听端口（`default_ports` 默认空，端口信号仅在显式传入端口与指纹时参与）。
//!   - 进程信号：排除 Unix zombie（或 Windows `cntThreads == 0` 将退出项）、Electron/Chromium 辅助子进程
//!     （`--type=renderer`/`--type=gpu-process`/`--type=utility`/`--type=crashpad-handler` 等）、安装/卸载临时进程参数（`--uninstall`/`--install`）。
//!   - 锁文件信号：解析纯文本 PID 与 JSON `{"pid":...}`；与存活主进程 PID 交叉核对——PID 已死为陈旧锁，PID 被其它程序占用为 PID 复用陈旧锁，
//!     均不判“运行”；锁文件存在本身从不构成运行证据。
//!   - 端口 + UA/服务指纹信号：端口监听但指纹属于其它服务不误判运行；指纹超时/未确认时不单独判运行（`Indeterminate`）；
//!     指纹匹配默认可独立支撑运行，也可通过矩阵策略收紧。判定结果区分 `Running` / `NotRunning` / `Indeterminate` 三态，
//!     同时提供 `strict_running_bool()` 保证调用方只有确认运行才拿到 `true`。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Cursor, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// ===========================================================================
// 子项 2：CC-AUTH-37 敏感字段深度扫描与零泄密诊断导出
// ===========================================================================

/// 严重级别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FindingSeverity {
    Critical,
    High,
}

/// 扫描发现（只含位置、规则与长度元信息，绝不存储匹配到的密钥明文或其可还原片段）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretFinding {
    pub rule_id: &'static str,
    pub severity: FindingSeverity,
    pub entry_path: String,
    pub locator: String,
    pub byte_len: usize,
    /// 命中子串的 SHA-256（便于跨文件核对“是不是同一个密钥泄漏到了多处”，本身不可逆推原文）。
    pub sha256_fingerprint: String,
}

/// 外部 gitleaks 执行情况。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitleaksRunStatus {
    /// 本机未找到 gitleaks 可执行文件（已如实跳过，未伪报执行）。
    NotInstalled,
    /// 已真实调用 gitleaks CLI 完成扫描。
    Executed {
        binary_path: PathBuf,
        findings_count: usize,
        report_used_full_redaction: bool,
    },
    /// 找到二进制但调用失败/超时。
    Failed { reason: String },
}

/// 深度扫描器配置。
#[derive(Debug, Clone)]
pub struct SecretScanner {
    pub max_depth: usize,
    pub max_surface_bytes: usize,
    pub max_findings_per_file: usize,
}

impl Default for SecretScanner {
    fn default() -> Self {
        Self {
            max_depth: 6,
            max_surface_bytes: 32 * 1024 * 1024,
            max_findings_per_file: 500,
        }
    }
}

fn sha256_hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(64);
    for x in Sha256::digest(b) {
        s.push_str(&format!("{x:02x}"));
    }
    s
}

fn is_placeholder_value(raw: &str) -> bool {
    let t = raw
        .trim()
        .trim_matches(|c| c == '"' || c == '\'' || c == ';' || c == ',' || c == ')')
        .trim();
    if t.is_empty() || t.eq_ignore_ascii_case("null") || t.eq_ignore_ascii_case("nil") || t.eq_ignore_ascii_case("none") {
        return true;
    }
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("<redacted") || lower.starts_with("[redacted") || lower == "redacted" || lower.starts_with("redacted:") {
        return true;
    }
    if lower.starts_with("<masked") || lower.starts_with("***") && t.chars().all(|c| c == '*' || c == '.') {
        return true;
    }
    const EXACT_OK: &[&str] = &[
        "***", "****", "*****", "******", "...", "<api_key>", "<api-key>", "<token>", "<password>",
        "<secret>", "<key>", "<bearer>", "{{api_key}}", "{{token}}", "${api_key}", "${token}",
        "${password}", "${secret}", "your-api-key", "your_api_key", "example-key", "example_key",
    ];
    if EXACT_OK.contains(&lower.as_str()) {
        return true;
    }
    if t.starts_with("{{") && t.ends_with("}}") && t.len() >= 5 {
        return true;
    }
    false
}

struct RawMatch {
    value_start: usize,
    value_end: usize,
    rule_id: &'static str,
    severity: FindingSeverity,
}

fn make_raw_match(value_start: usize, value_end: usize, rule_id: &'static str, severity: FindingSeverity) -> RawMatch {
    RawMatch { value_start, value_end, rule_id, severity }
}


/// 在单行或子串中定位敏感 key 后的值区间（支持 `"key": "val"`、`key=val`、`key: val`）。
fn find_key_value_ranges(text: &str, keys: &[&str]) -> Vec<(usize, usize, usize, &'static str, FindingSeverity)> {
    let lower = text.to_ascii_lowercase();
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    for &key in keys {
        let k = key.to_ascii_lowercase();
        let kb = k.as_bytes();
        let mut search_from = 0usize;
        while let Some(rel) = lower[search_from..].find(&k) {
            let pos = search_from + rel;
            search_from = pos + kb.len().max(1);
            // 边界：前一个字符不能是标识符字符（字母/数字），避免 `refresh_token_count` 中匹配或单词内部误报
            if pos > 0 {
                let prev = bytes[pos - 1];
                if prev.is_ascii_alphanumeric() {
                    continue;
                }
                // 裸 `token` 不匹配 `refresh_token` / `auth_token` 等复合键的内部子串（复合键由各自键名精确覆盖）
                if k == "token" && prev == b'_' {
                    continue;
                }
            }
            let after = pos + kb.len();
            if after < bytes.len() && bytes[after].is_ascii_alphanumeric() {
                continue;
            }
            // key 后可跟闭合引号 `"`/`'`，再跳过空白/反斜杠转义引号，必须是 `:` 或 `=`
            let mut i = after;
            let mut steps = 0usize;
            while i < bytes.len() && steps < 8 {
                let c = bytes[i];
                if c == b'"' || c == b'\'' || c == b'\\' || c.is_ascii_whitespace() {
                    i += 1;
                    steps += 1;
                    continue;
                }
                break;
            }
            if i >= bytes.len() || (bytes[i] != b':' && bytes[i] != b'=') {
                continue;
            }
            i += 1; // 跳过分隔符
            while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'\\') {
                i += 1;
            }
            let mut quote: Option<u8> = None;
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                quote = Some(bytes[i]);
                i += 1;
            }
            let value_start = i;
            if let Some(q) = quote {
                while i < bytes.len() {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == q {
                        break;
                    }
                    i += 1;
                }
            } else {
                while i < bytes.len()
                    && bytes[i] != b'\r'
                    && bytes[i] != b'\n'
                    && bytes[i] != b','
                    && bytes[i] != b';'
                    && bytes[i] != b'}'
                    && bytes[i] != b']'
                {
                    i += 1;
                }
                while i > value_start && bytes[i - 1].is_ascii_whitespace() {
                    i -= 1;
                }
            }
            let value_end = i;
            if value_start <= value_end {
                out.push((pos, value_end, value_start, rule_for_key(key), rule_severity(key)));
            }
        }
    }
    out
}

fn rule_for_key(k: &str) -> &'static str {
    let l = k.to_ascii_lowercase();
    if l.contains("refresh_token") || l.contains("refreshtoken") {
        "oauth-refresh-token"
    } else if l == "token" {
        "oauth-token-field"
    } else if l.contains("authorization") {
        "auth-header-present"
    } else if l.contains("cookie") {
        "cookie-header-present"
    } else if l.contains("access_token") || l.contains("id_token") {
        "oauth-access-or-id-token"
    } else {
        "credential-field-value"
    }
}

fn rule_severity(_k: &str) -> FindingSeverity {
    FindingSeverity::Critical
}

/// 敏感字段名判定（供 JSON 结构化脱敏器使用）：规范化去掉 `_`、`-` 与小写后精确匹配敏感字段集合。
pub fn is_sensitive_field_name(key: &str) -> bool {
    let norm: String = key
        .chars()
        .filter(|c| *c != '_' && *c != '-')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    matches!(
        norm.as_str(),
        "authorization"
            | "proxyauthorization"
            | "cookie"
            | "cookies"
            | "setcookie"
            | "refreshtoken"
            | "accesstoken"
            | "idtoken"
            | "authtoken"
            | "sessiontoken"
            | "csrftoken"
            | "bearertoken"
            | "token"
            | "apikey"
            | "xapikey"
            | "privatekey"
            | "privatekeypem"
            | "clientsecret"
            | "apisecret"
            | "secretkey"
            | "password"
            | "passwd"
            | "passphrase"
            | "credentials"
    )
}

/// 结构化 JSON 原地脱敏（敏感字段值替换为 `"<REDACTED>"`，其余字符串值做内嵌秘密/PEM/令牌词法脱敏，保留 `max_tokens` 等非敏感字段）。
pub fn sanitize_json_value(v: &mut Value) {
    match v {
        Value::Object(map) => {
            for (k, val) in map.iter_mut() {
                if is_sensitive_field_name(k) {
                    if !val.is_null() && !(val.as_str().map(is_placeholder_value).unwrap_or(false)) {
                        *val = Value::String("<REDACTED>".into());
                    } else if val.is_string() && !val.as_str().map(is_placeholder_value).unwrap_or(true) {
                        *val = Value::String("<REDACTED>".into());
                    }
                    // 即便值已是占位符也保持；若原值是嵌套对象（如 auth 对象挂在 authorization 键下）直接整对象替换为 <REDACTED>
                    continue;
                }
                sanitize_json_value(val);
            }
        }
        Value::Array(arr) => {
            for item in arr.iter_mut() {
                sanitize_json_value(item);
            }
        }
        Value::String(s) => {
            let red = redact_secrets_in_text(s);
            *s = red;
        }
        _ => {}
    }
}

fn is_private_key_header_at(text: &str, pos: usize) -> Option<usize> {
    // pos 指向 "-----BEGIN " 起点（11 字节），必须从第 11 字节之后查找标签结束的 "-----"
    let tail = &text[pos + 11..text.len().min(pos + 80)];
    let end_rel = tail.find("-----")?;
    let label = &tail[..end_rel];
    if label.contains("PRIVATE KEY") {
        Some(pos + 11 + end_rel + 5)
    } else {
        None
    }
}

fn pem_block_end(text: &str, begin_end: usize) -> usize {
    // 优先在 BEGIN 后 200 KiB 内找配对的 "-----END ..." 结束行
    let tail = &text[begin_end..];
    let window = &tail[..tail.len().min(200 * 1024)];
    if let Some(end_label) = window.find("-----END ") {
        if let Some(dashes) = window[end_label..].find("-----") {
            return begin_end + end_label + dashes + 5;
        }
    }
    // 截断 PEM（无 END 行）：跳过 BEGIN 后紧邻的 CRLF，逐行消费纯 base64 字符行，遇到非 base64 行立即停止，绝不只删头留体！
    let trimmed = tail.trim_start_matches(|c| c == '\r' || c == '\n');
    let mut pos = begin_end + (tail.len() - trimmed.len());
    let mut last_good_end = begin_end;
    for chunk in trimmed.split_inclusive('\n').take(5000) {
        let line = chunk.trim_end_matches(|c| c == '\r' || c == '\n');
        if line.is_empty() {
            pos += chunk.len();
            continue;
        }
        if line.starts_with("-----BEGIN ") {
            break;
        }
        if line.bytes().all(|b| b.is_ascii_alphanumeric() || b"=+/".contains(&b)) {
            last_good_end = (pos + line.len()).min(text.len());
            pos += chunk.len();
        } else {
            break;
        }
    }
    last_good_end
}

fn jwt_shaped_token_at(text: &str, pos: usize) -> Option<(usize, usize)> {
    let b = text.as_bytes();
    if pos + 3 > b.len() || &b[pos..pos + 3] != b"eyJ" {
        return None;
    }
    let seg_char = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'-';
    let mut segs = Vec::new();
    let mut cur = pos;
    for s in 0..3 {
        let start = cur;
        while cur < b.len() && seg_char(b[cur]) {
            cur += 1;
        }
        if cur - start < 8 {
            return None;
        }
        segs.push((start, cur));
        if s < 2 {
            if cur >= b.len() || b[cur] != b'.' {
                return None;
            }
            cur += 1;
        }
    }
    // 校验 header 段 base64url 解码确实是含 alg 或 typ 的 JSON 对象（避免误报普通点分字符串）
    use base64::Engine;
    let header_b64 = &text[segs[0].0..segs[0].1];
    let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(header_b64.as_bytes())
        .ok()
        .or_else(|| base64::engine::general_purpose::URL_SAFE.decode(header_b64.as_bytes()).ok())?;
    let hv: Value = serde_json::from_slice(&decoded).ok()?;
    let obj = hv.as_object()?;
    if obj.contains_key("alg") || obj.contains_key("typ") {
        Some((pos, segs[2].1))
    } else {
        None
    }
}

/// 收集一段文本中的所有敏感命中（返回对外发现的构建输入 RawMatch 列表）。
fn collect_lexical_matches(text: &str) -> Vec<RawMatch> {
    let mut out: Vec<RawMatch> = Vec::new();

    // 1. 头部与常见字段赋值
    let kv_keys = [
        "Authorization", "Proxy-Authorization", "Cookie", "Set-Cookie", "refresh_token", "refreshToken",
        "access_token", "accessToken", "id_token", "idToken", "api_key", "apiKey", "api-key",
        "client_secret", "clientSecret", "auth_token", "private_key", "token",
    ];
    for (_start, end, vs, rule_id, sev) in find_key_value_ranges(text, &kv_keys) {
        if vs >= end {
            continue;
        }
        let val = text.get(vs..end).unwrap_or("");
        // 若 key 是 Authorization/Cookie 且整行后续都是该 header 值（无引号情形），值范围已截到行尾/逗号/分号
        if !is_placeholder_value(val) {
            // 过滤明显是文档说明或提示占位（含空格且以 "your " 开头、含 "..." 的示意值）
            let t = val.trim();
            if t.starts_with("your ") && (t.contains("token") || t.contains("key") || t.contains("password")) {
                continue;
            }
            out.push(make_raw_match(vs, end, rule_id, sev));
        }
    }

    // 2. PEM 私钥块（含 ENCRYPTED / RSA / EC / OPENSSH 私钥，截断无 END 也抓）
    let mut from = 0usize;
    while let Some(rel) = text[from..].find("-----BEGIN ") {
        let p = from + rel;
        from = p + 11;
        if let Some(begin_end) = is_private_key_header_at(text, p) {
            let e = pem_block_end(text, begin_end);
            out.push(make_raw_match(p, e, "private-key-pem", FindingSeverity::Critical));
            from = e.max(from);
        }
    }

    // 3. 常见平台令牌字面量（前缀 + 固定长度字符集）
    let prefixes: &[(&str, usize, &str, FindingSeverity)] = &[
        ("sk-ant-", 16, "anthropic-api-key", FindingSeverity::Critical),
        ("sk-proj-", 20, "openai-api-key", FindingSeverity::Critical),
        ("ghp_", 20, "github-token", FindingSeverity::Critical),
        ("gho_", 20, "github-token", FindingSeverity::Critical),
        ("ghs_", 20, "github-token", FindingSeverity::Critical),
        ("github_pat_", 22, "github-fine-grained-pat", FindingSeverity::Critical),
        ("xoxb-", 20, "slack-token", FindingSeverity::Critical),
        ("xoxp-", 20, "slack-token", FindingSeverity::Critical),
        ("tok_", 20, "generic-tok-prefix-key", FindingSeverity::Critical),
        ("AKIA", 16, "aws-access-key-id", FindingSeverity::High),
    ];
    for &(pref, min_tail, rule_id, sev) in prefixes {
        let mut sf = 0usize;
        while let Some(rel) = text[sf..].find(pref) {
            let p = sf + rel;
            sf = p + pref.len();
            if p > 0 {
                let pb = text.as_bytes()[p - 1];
                if pb.is_ascii_alphanumeric() || pb == b'_' {
                    continue;
                }
            }
            let mut end = p + pref.len();
            let b = text.as_bytes();
            while end < b.len() {
                let c = b[end];
                let ok = match pref {
                    "AKIA" => c.is_ascii_uppercase() || c.is_ascii_digit(),
                    "github_pat_" => c.is_ascii_alphanumeric() || c == b'_',
                    _ => c.is_ascii_alphanumeric() || c == b'_' || c == b'-',
                };
                if !ok {
                    break;
                }
                end += 1;
            }
            if end - (p + pref.len()) >= min_tail {
                out.push(make_raw_match(p, end, rule_id, sev));
            }
        }
    }

    // 通用 `sk-`（OpenAI 旧式等）≥ 24 位且含数字和字母
    {
        let b = text.as_bytes();
        let mut sf = 0usize;
        while let Some(rel) = text[sf..].find("sk-") {
            let p = sf + rel;
            sf = p + 3;
            if p > 0 {
                let pb = b[p - 1];
                if pb.is_ascii_alphanumeric() || pb == b'_' || pb == b'-' {
                    continue;
                }
            }
            let mut end = p + 3;
            while end < b.len() && (b[end].is_ascii_alphanumeric() || b[end] == b'_' || b[end] == b'-') {
                end += 1;
            }
            if end - (p + 3) >= 24 {
                let body = &text[p + 3..end];
                if body.bytes().any(|c| c.is_ascii_digit()) && body.bytes().any(|c| c.is_ascii_alphabetic()) {
                    out.push(make_raw_match(p, end, "openai-or-generic-sk-key", FindingSeverity::Critical));
                }
            }
        }
    }

    // 4. JWT 三段式（要求 header 解码为含 alg/typ 的 JSON）
    {
        let b = text.as_bytes();
        let mut i = 0usize;
        while i + 3 <= b.len() {
            if &b[i..i + 3] == b"eyJ" && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_' || b[i - 1] == b'-')) {
                if let Some((_s, e)) = jwt_shaped_token_at(text, i) {
                    out.push(make_raw_match(i, e, "jwt-token", FindingSeverity::Critical));
                    i = e;
                    continue;
                }
            }
            i += 1;
        }
    }

    // 5. URL userinfo 密码（`scheme://user:password@host`）
    {
        let mut sf = 0usize;
        while let Some(rel) = text[sf..].find("://") {
            let scheme_end = sf + rel;
            let after_scheme = scheme_end + 3;
            if after_scheme >= text.len() {
                break;
            }
            sf = after_scheme;
            let rem = &text[after_scheme..];
            let stop = rem.find(['/', '?', '#', '"', '\'', ' ', '\r', '\n', ',']).unwrap_or(rem.len());
            let authority = &rem[..stop];
            if let Some(at_idx) = authority.rfind('@') {
                let userinfo = &authority[..at_idx];
                if let Some(colon) = userinfo.find(':') {
                    let pass_local = colon + 1;
                    if pass_local < userinfo.len() {
                        let pass = &userinfo[pass_local..];
                        if !is_placeholder_value(pass) {
                            let abs_pass_start = after_scheme + pass_local;
                            out.push(make_raw_match(abs_pass_start, abs_pass_start + pass.len(), "url-userinfo-credential", FindingSeverity::Critical));
                        }
                    }
                }
            }
        }
    }

    out
}

fn try_base64_candidates(text: &str, max_candidates: usize) -> Vec<(usize, usize, Vec<u8>)> {
    use base64::Engine;
    let b = text.as_bytes();
    let is_b64 = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/' | b'=' | b'-' | b'_');
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < b.len() && out.len() < max_candidates {
        if is_b64(b[i]) {
            let start = i;
            while i < b.len() && is_b64(b[i]) {
                i += 1;
            }
            let run = &text[start..i];
            // 只尝试看起来像编码载荷的长串（≥ 32 字符且含大小写/数字混合），跳过普通英文长单词或纯数字
            if run.len() >= 32 && run.len() <= 4 * 1024 * 1024 {
                let has_digit = run.bytes().any(|c| c.is_ascii_digit());
                let has_lower = run.bytes().any(|c| c.is_ascii_lowercase());
                let has_upper = run.bytes().any(|c| c.is_ascii_uppercase());
                if has_digit && has_lower && has_upper {
                    let mut decoded_opt: Option<Vec<u8>> = None;
                    if run.len() % 4 == 0 || run.contains('=') {
                        decoded_opt = base64::engine::general_purpose::STANDARD.decode(run.as_bytes()).ok();
                    }
                    if decoded_opt.is_none() {
                        decoded_opt = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(run.as_bytes()).ok();
                    }
                    if decoded_opt.is_none() {
                        // 补齐 padding 再试一次（JWT/日志中截掉 padding 的 base64）
                        let pad = (4 - run.len() % 4) % 4;
                        if pad > 0 {
                            let mut padded = run.to_string();
                            padded.extend(std::iter::repeat('=').take(pad));
                            decoded_opt = base64::engine::general_purpose::URL_SAFE_NO_PAD
                                .decode(padded.as_bytes())
                                .ok()
                                .or_else(|| base64::engine::general_purpose::STANDARD.decode(padded.as_bytes()).ok());
                        }
                    }
                    if let Some(dec) = decoded_opt {
                        if dec.len() >= 20 && dec.len() <= 8 * 1024 * 1024 {
                            // 检查是否像可打印文本/JSON/PEM，减少二进制噪音
                            let printable = dec.iter().filter(|&&c| c.is_ascii_graphic() || c.is_ascii_whitespace()).count();
                            if printable * 100 >= dec.len() * 85 {
                                out.push((start, i, dec));
                            }
                        }
                    }
                }
            }
        } else {
            i += 1;
        }
    }
    out
}

fn percent_decode(text: &str) -> Option<String> {
    if !text.contains('%') {
        return None;
    }
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut changed = false;
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let h1 = (b[i + 1] as char).to_digit(16);
            let h2 = (b[i + 2] as char).to_digit(16);
            if let (Some(x), Some(y)) = (h1, h2) {
                out.push(((x << 4) | y) as u8);
                i += 3;
                changed = true;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    if changed {
        String::from_utf8(out).ok().filter(|s| s != text)
    } else {
        None
    }
}

impl SecretScanner {
    pub fn new() -> Self {
        Self::default()
    }

    fn surface_add_finding(
        &self,
        entry_path: &str,
        locator: &str,
        rule_id: &'static str,
        sev: FindingSeverity,
        matched_slice: &str,
        out: &mut Vec<SecretFinding>,
    ) {
        if out.len() >= self.max_findings_per_file {
            return;
        }
        out.push(SecretFinding {
            rule_id,
            severity: sev,
            entry_path: entry_path.to_string(),
            locator: locator.to_string(),
            byte_len: matched_slice.len(),
            sha256_fingerprint: sha256_hex(matched_slice.as_bytes()),
        });
    }

    fn scan_surface_recursive(
        &self,
        entry_path: &str,
        base_locator: &str,
        text: &str,
        depth: usize,
        budget_remaining: &mut usize,
        out: &mut Vec<SecretFinding>,
    ) {
        if out.len() >= self.max_findings_per_file || *budget_remaining == 0 {
            return;
        }
        let cost = text.len().min(*budget_remaining);
        *budget_remaining -= cost;

        for m in collect_lexical_matches(text) {
            let loc = if base_locator.is_empty() {
                format!("byte:{}", m.value_start)
            } else {
                format!("{}@byte:{}", base_locator, m.value_start)
            };
            let slice = text.get(m.value_start..m.value_end).unwrap_or("");
            self.surface_add_finding(entry_path, &loc, m.rule_id, m.severity, slice, out);
        }

        if depth >= self.max_depth {
            return;
        }

        // 结构化 JSON：为每个字符串值生成精确的 JSON Pointer 定位并递归（捕捉 `{"config":"{\"token\":...}"}` 嵌套 JSON）
        let trimmed = text.trim_start();
        if (trimmed.starts_with('{') || trimmed.starts_with('[')) && text.len() <= self.max_surface_bytes {
            if let Ok(v) = serde_json::from_str::<Value>(text) {
                self.scan_json_leaves(entry_path, base_locator, &v, depth, budget_remaining, out);
            }
        }

        // base64 / base64url 嵌套编码展开（防编码藏密钥）
        for (s, e, dec) in try_base64_candidates(text, 256) {
            if *budget_remaining == 0 || out.len() >= self.max_findings_per_file {
                break;
            }
            if let Ok(dec_text) = std::str::from_utf8(&dec) {
                let loc = format!("{}@base64[{}..{}]", base_locator, s, e);
                self.scan_surface_recursive(entry_path, &loc, dec_text, depth + 1, budget_remaining, out);
            }
        }

        // URL 百分号编码参数展开（如 OAuth 回调 URL query 中 %7B%22refresh_token%22...）
        if text.len() <= 4 * 1024 * 1024 {
            if let Some(dec_text) = percent_decode(text) {
                let loc = format!("{base_locator}@urlencoded");
                self.scan_surface_recursive(entry_path, &loc, &dec_text, depth + 1, budget_remaining, out);
            }
        }
    }

    fn scan_json_leaves(
        &self,
        entry_path: &str,
        base_locator: &str,
        v: &Value,
        depth: usize,
        budget_remaining: &mut usize,
        out: &mut Vec<SecretFinding>,
    ) {
        match v {
            Value::String(s) => {
                let loc = if base_locator.is_empty() { "$".into() } else { base_locator.to_string() };
                self.scan_surface_recursive(entry_path, &loc, s, depth + 1, budget_remaining, out);
            }
            Value::Array(arr) => {
                for (i, item) in arr.iter().enumerate() {
                    let loc = format!("{base_locator}/{i}");
                    self.scan_json_leaves(entry_path, &loc, item, depth, budget_remaining, out);
                }
            }
            Value::Object(map) => {
                for (k, val) in map {
                    let key_escaped = k.replace('~', "~0").replace('/', "~1");
                    let loc = format!("{base_locator}/{key_escaped}");
                    // 敏感字段名本身带非占位字符串值时直接记录结构化命中（即使值太短不满足词法长度）
                    if is_sensitive_field_name(k) {
                        if let Some(s) = val.as_str() {
                            if !is_placeholder_value(s) {
                                self.surface_add_finding(
                                    entry_path,
                                    &loc,
                                    "sensitive-json-field",
                                    FindingSeverity::Critical,
                                    s,
                                    out,
                                );
                            }
                        } else if val.is_object() || val.is_array() {
                            // `Cookie`/`Authorization` 键下挂了对象数组：扫描其内部字符串
                            self.scan_json_leaves(entry_path, &loc, val, depth, budget_remaining, out);
                        }
                    }
                    self.scan_json_leaves(entry_path, &loc, val, depth, budget_remaining, out);
                }
            }
            _ => {}
        }
    }

    /// 扫描单个文本或字节块（若内容像 `.gz` 自动先尝试 gzip 解压）。
    pub fn scan_bytes(&self, entry_path: &str, data: &[u8]) -> Vec<SecretFinding> {
        let mut out = Vec::new();
        let mut budget = self.max_surface_bytes;
        // gzip 魔数 1f 8b：解压后扫描
        if data.len() >= 2 && data[0] == 0x1f && data[1] == 0x8b {
            let dec = flate2::read::GzDecoder::new(Cursor::new(data));
            let mut buf = Vec::new();
            let limit = self.max_surface_bytes.min(32 * 1024 * 1024) as u64;
            if dec.take(limit + 1).read_to_end(&mut buf).is_ok() && !buf.is_empty() {
                if buf.len() as u64 <= limit {
                    let inner_path = entry_path.strip_suffix(".gz").unwrap_or(entry_path);
                    let mut inner = self.scan_bytes(inner_path, &buf);
                    for f in inner.iter_mut() {
                        f.entry_path = entry_path.to_string();
                        f.locator = format!("gzip->{}", f.locator);
                    }
                    return inner;
                } else {
                    out.push(SecretFinding {
                        rule_id: "oversized-gzip-entry",
                        severity: FindingSeverity::High,
                        entry_path: entry_path.into(),
                        locator: "gzip-header".into(),
                        byte_len: 0,
                        sha256_fingerprint: sha256_hex(entry_path.as_bytes()),
                    });
                    return out;
                }
            }
        }

        if let Ok(text) = std::str::from_utf8(data) {
            self.scan_surface_recursive(entry_path, "", text, 0, &mut budget, &mut out);
        } else {
            // 非 UTF-8 二进制：抽取 ≥ 16 的可打印 ASCII 片段扫描（抓二进制中夹带的 token / PEM / Authorization 字符串）
            let mut cur = String::new();
            for &b in data {
                if b.is_ascii_graphic() || b == b' ' || b == b'\t' {
                    cur.push(b as char);
                } else {
                    if cur.len() >= 16 {
                        self.scan_surface_recursive(entry_path, "ascii-run", &cur, 0, &mut budget, &mut out);
                    }
                    cur.clear();
                    if out.len() >= self.max_findings_per_file {
                        break;
                    }
                }
            }
            if cur.len() >= 16 && out.len() < self.max_findings_per_file {
                self.scan_surface_recursive(entry_path, "ascii-run", &cur, 0, &mut budget, &mut out);
            }
        }
        out
    }

    /// 递归扫描目录树（不跟随符号链接；单文件超 64 MiB 拒读并标记高风险错误项）。
    pub fn scan_directory_tree(&self, root: &Path) -> Result<Vec<SecretFinding>, String> {
        let mut out = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        let mut visited_files = 0usize;
        while let Some(dir) = stack.pop() {
            let rd = std::fs::read_dir(&dir).map_err(|e| format!("读取目录 {} 失败：{e}", dir.display()))?;
            for ent in rd {
                let ent = ent.map_err(|e| format!("读取目录项失败：{e}"))?;
                let ft = ent.file_type().map_err(|e| format!("读取文件类型失败：{e}"))?;
                if ft.is_symlink() {
                    continue; // 安全：绝不跟随符号链接越界读取
                }
                let p = ent.path();
                if ft.is_dir() {
                    stack.push(p);
                } else if ft.is_file() {
                    visited_files += 1;
                    if visited_files > 20_000 {
                        return Err("目录文件数超过 20000 安全上限".into());
                    }
                    let meta = ent.metadata().map_err(|e| format!("读取元数据失败：{e}"))?;
                    if meta.len() > 64 * 1024 * 1024 {
                        out.push(SecretFinding {
                            rule_id: "oversized-unscanned-file",
                            severity: FindingSeverity::High,
                            entry_path: p.display().to_string(),
                            locator: "file-metadata".into(),
                            byte_len: 0,
                            sha256_fingerprint: sha256_hex(p.to_string_lossy().as_bytes()),
                        });
                        continue;
                    }
                    let data = std::fs::read(&p).map_err(|e| format!("读取文件 {} 失败：{e}", p.display()))?;
                    out.extend(self.scan_bytes(&p.display().to_string(), &data));
                }
            }
        }
        Ok(out)
    }

    /// 以只读内存流方式扫描 ZIP 归档内所有文件（不落地解压，天然免疫 Zip Slip 路径穿越；限制单条目与总解压字节防 Zip Bomb）。
    pub fn scan_zip_archive(&self, zip_path: &Path) -> Result<Vec<SecretFinding>, String> {
        let f = File::open(zip_path).map_err(|e| format!("打开 ZIP {} 失败：{e}", zip_path.display()))?;
        self.scan_zip_reader(f, &zip_path.display().to_string(), 0)
    }

    fn scan_zip_reader<R: Read + std::io::Seek>(
        &self,
        reader: R,
        label_prefix: &str,
        depth: usize,
    ) -> Result<Vec<SecretFinding>, String> {
        if depth > 3 {
            return Ok(Vec::new());
        }
        let mut archive = zip::ZipArchive::new(reader).map_err(|e| format!("解析 ZIP {label_prefix} 失败：{e}"))?;
        if archive.len() > 20_000 {
            return Err(format!("ZIP {label_prefix} 条目数超过 20000 安全上限"));
        }
        let mut out = Vec::new();
        let mut total_read_bytes: u64 = 0;
        const MAX_ENTRY_BYTES: u64 = 64 * 1024 * 1024;
        const MAX_TOTAL_ZIP_BYTES: u64 = 256 * 1024 * 1024;
        for i in 0..archive.len() {
            let entry = archive.by_index(i).map_err(|e| format!("读取 ZIP 条目 {i} 失败：{e}"))?;
            let name = entry.name().replace('\\', "/");
            if entry.is_dir() || name.ends_with('/') {
                continue;
            }
            let mut data = Vec::new();
            entry
                .take(MAX_ENTRY_BYTES + 1)
                .read_to_end(&mut data)
                .map_err(|e| format!("读取 ZIP 条目 {name} 失败：{e}"))?;
            total_read_bytes += data.len() as u64;
            if total_read_bytes > MAX_TOTAL_ZIP_BYTES {
                return Err(format!("ZIP {label_prefix} 累计解压超过 256 MiB 安全上限（疑似 Zip Bomb），已中止"));
            }
            if data.len() as u64 > MAX_ENTRY_BYTES {
                out.push(SecretFinding {
                    rule_id: "oversized-zip-entry",
                    severity: FindingSeverity::High,
                    entry_path: format!("{label_prefix}!/{name}"),
                    locator: "zip-entry-metadata".into(),
                    byte_len: 0,
                    sha256_fingerprint: sha256_hex(name.as_bytes()),
                });
                continue;
            }
            let sub_label = format!("{label_prefix}!/{name}");
            if name.to_ascii_lowercase().ends_with(".zip") {
                if let Ok(sub) = self.scan_zip_reader(Cursor::new(&data), &sub_label, depth + 1) {
                    out.extend(sub);
                    continue;
                }
            }
            out.extend(self.scan_bytes(&sub_label, &data));
        }
        Ok(out)
    }

    /// 对文本表面快速自检（供脱敏自洽断言使用）。
    pub fn scan_text(&self, label: &str, text: &str) -> Vec<SecretFinding> {
        self.scan_bytes(label, text.as_bytes())
    }
}

/// 对原始文本执行脱敏（与扫描器自洽：脱敏输出再次 `scan_text` 恒为 0 发现，且重复调用幂等）。
pub fn redact_secrets_in_text(text: &str) -> String {
    // 1. 先在行级别处理 header（Authorization / Proxy-Authorization / Cookie / Set-Cookie）确保整行 value 被替换
    let mut line_out: Vec<String> = Vec::new();
    for line in text.split('\n') {
        let lower = line.to_ascii_lowercase();
        let mut replaced_line: Option<String> = None;
        for hdr in ["proxy-authorization", "authorization", "set-cookie", "cookie"] {
            if let Some(hpos) = lower.find(hdr) {
                if hpos > 0 {
                    let prev = line.as_bytes()[hpos - 1];
                    if prev.is_ascii_alphanumeric() {
                        continue;
                    }
                }
                // 检查 header 名后是否紧跟分隔符（允许空格、引号、反斜杠）
                let after = &line[hpos + hdr.len()..];
                let colon_off = after.find(|c: char| c == ':' || c == '=');
                if let Some(co) = colon_off {
                    let between = &after[..co];
                    if between.bytes().all(|b| b == b' ' || b == b'\t' || b == b'"' || b == b'\'' || b == b'\\') {
                        let val_part = &after[co + 1..];
                        if !is_placeholder_value(val_part) {
                            // 若含尾部 `"` 或 `,` 等 JSON 尾随保留少量结构字符以尽量不破坏 JSON 语法
                            let trimmed = val_part.trim_end_matches(|c| c == '"' || c == ',' || c == ' ' || c == '}' || c == ']');
                            let tail_structure: String = val_part[trimmed.len()..].to_string();
                            // 只在看起来像 JSON 片段时保留闭合引号/逗号/括号（避免日志行尾误留无意义括号）
                            let keep_tail: String = tail_structure
                                .chars()
                                .filter(|c| !c.is_whitespace())
                                .collect();
                            let keep_tail = if keep_tail.chars().all(|c| c == '"' || c == ',' || c == '}' || c == ']') {
                                keep_tail
                            } else {
                                String::new()
                            };
                            let _ = trimmed;
                            let prefix = &line[..hpos + hdr.len() + co + 1];
                            replaced_line = Some(format!("{prefix} <REDACTED>{keep_tail}"));
                            break;
                        }
                    }
                }
            }
        }
        line_out.push(replaced_line.unwrap_or_else(|| line.to_string()));
    }
    let stage1 = line_out.join("\n");

    // 2. 词法匹配区间脱敏：仅替换 value_start..value_end（保留外层引号与字段名）
    let mut matches = collect_lexical_matches(&stage1);
    matches.sort_by_key(|m| (m.value_start, std::cmp::Reverse(m.value_end)));
    let mut accepted: Vec<(usize, usize)> = Vec::new();
    let mut last_end = 0usize;
    for m in &matches {
        if m.value_start < m.value_end && m.value_start >= last_end {
            accepted.push((m.value_start, m.value_end));
            last_end = m.value_end;
        }
    }

    // 3. 找出“解码后藏有秘密”的外层 base64 整块区间，整体替换为 `<REDACTED>`（防整块编码外泄）
    for (s, e, dec) in try_base64_candidates(&stage1, 256) {
        if s < last_end && e <= last_end {
            continue;
        }
        let overlaps = accepted.iter().any(|&(as_, ae)| s < ae && as_ < e);
        if overlaps {
            continue;
        }
        if let Ok(ds) = std::str::from_utf8(&dec) {
            let tmp_scan = SecretScanner::default();
            if !tmp_scan.scan_text("decoded-check", ds).is_empty() {
                // 整块 base64 区间追加进去，随后统一按起点排序去重叠
                accepted.push((s, e));
            }
        }
    }

    accepted.sort_by_key(|(s, e)| (*s, std::cmp::Reverse(*e)));
    let mut clean_intervals: Vec<(usize, usize)> = Vec::new();
    let mut cur_end = 0usize;
    for (s, e) in accepted {
        if s < cur_end {
            continue;
        }
        clean_intervals.push((s, e));
        cur_end = e;
    }

    let mut out = stage1;
    for (s, e) in clean_intervals.into_iter().rev() {
        if s <= e && e <= out.len() && out.is_char_boundary(s) && out.is_char_boundary(e) {
            out.replace_range(s..e, "<REDACTED>");
        }
    }
    out
}

/// 诊断包导出输入。
#[derive(Debug, Clone, Default)]
pub struct DiagnosticBundleInput {
    /// 结构化配置快照（会先做 JSON 字段级脱敏再做词法脱敏）。
    pub config_snapshot: Option<Value>,
    /// 日志条目 `(zip_entry_name, raw_log_text)`。
    pub logs: Vec<(String, String)>,
    /// 额外文本条目 `(zip_entry_name, raw_text)`。
    pub extra_text: Vec<(String, String)>,
    /// 额外原始磁盘文件路径（只读读取并脱敏后放入 ZIP 根目录 `files/` 下，文件名取原文件名并过滤路径分隔符）。
    pub raw_files: Vec<PathBuf>,
}

/// 诊断包导出报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleExportReport {
    pub zip_path: PathBuf,
    pub entry_count: usize,
    pub bytes_written: u64,
    pub post_scan_findings: usize,
    pub gitleaks: GitleaksRunStatus,
}

fn safe_zip_entry_name(name: &str, fallback: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '/' | ' ') { c } else { '_' })
        .collect();
    let cleaned = cleaned.replace('\\', "/");
    let parts: Vec<&str> = cleaned
        .split('/')
        .filter(|p| !p.is_empty() && *p != "." && *p != "..")
        .collect();
    if parts.is_empty() {
        fallback.to_string()
    } else {
        parts.join("/")
    }
}

/// 查找 `gitleaks` 可执行文件（检查 PATH 与用户常见本地 bin 目录，不执行 shell）。
pub fn locate_gitleaks_binary() -> Option<PathBuf> {
    let exe_name = if cfg!(target_os = "windows") { "gitleaks.exe" } else { "gitleaks" };
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(path_var) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path_var));
    }
    if let Some(home) = dirs::home_dir() {
        dirs.push(home.join(".local").join("bin"));
        dirs.push(home.join("bin"));
        dirs.push(home.join("go").join("bin"));
    }
    if cfg!(target_os = "windows") {
        if let Ok(pf) = std::env::var("ProgramFiles") {
            dirs.push(PathBuf::from(pf).join("gitleaks"));
        }
    }
    for d in dirs {
        let candidate = d.join(exe_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// 若本机存在 `gitleaks`，对指定诊断包（或目录）运行真实 gitleaks CLI 扫描。
/// 使用 `--no-git --redact=100 --exit-code=0 --report-format=json` 并解析报告 JSON 数组长度作为泄露命中数，
/// 从而区分“发现密钥（报告非空）”与“命令异常”；最长等待 30 秒防外部工具卡死。
pub fn run_gitleaks_if_available(target_path: &Path) -> GitleaksRunStatus {
    let Some(bin) = locate_gitleaks_binary() else {
        return GitleaksRunStatus::NotInstalled;
    };
    let tmp_dir = std::env::temp_dir().join(format!("wbs-gitleaks-report-{}", uuid::Uuid::new_v4().simple()));
    if std::fs::create_dir_all(&tmp_dir).is_err() {
        return GitleaksRunStatus::Failed { reason: "无法创建临时 gitleaks 报告目录".into() };
    }
    let report_path = tmp_dir.join("gitleaks-report.json");

    // gitleaks detect --no-git 支持对单文件/目录源码目录扫描；若为 ZIP 文件先解压到临时只读目录再扫（文件名清洗防穿越）
    let mut temp_extract_dir: Option<PathBuf> = None;
    let source_arg: PathBuf = if target_path
        .extension()
        .map(|e| e.eq_ignore_ascii_case("zip"))
        .unwrap_or(false)
    {
        let ex = tmp_dir.join("unpacked");
        let _ = std::fs::create_dir_all(&ex);
        if let Ok(file) = File::open(target_path) {
            if let Ok(mut arch) = zip::ZipArchive::new(file) {
                for i in 0..arch.len() {
                    if let Ok(mut e) = arch.by_index(i) {
                        if e.is_dir() {
                            continue;
                        }
                        let safe_rel = safe_zip_entry_name(e.name(), "entry.txt");
                        let dest = ex.join(&safe_rel);
                        if let Some(p) = dest.parent() {
                            let _ = std::fs::create_dir_all(p);
                        }
                        let mut out_f = match File::create(&dest) {
                            Ok(f) => f,
                            Err(_) => continue,
                        };
                        let mut limited = e.by_ref().take(32 * 1024 * 1024);
                        let _ = std::io::copy(&mut limited, &mut out_f);
                    }
                }
            }
        }
        temp_extract_dir = Some(ex.clone());
        ex
    } else {
        target_path.to_path_buf()
    };

    let mut child = match std::process::Command::new(&bin)
        .arg("detect")
        .arg("--no-banner")
        .arg("--no-git")
        .arg("--redact=100")
        .arg("--exit-code=0")
        .arg("--report-format=json")
        .arg("--report-path")
        .arg(&report_path)
        .arg("--source")
        .arg(&source_arg)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return GitleaksRunStatus::Failed { reason: format!("启动 gitleaks 失败：{e}") };
        }
    };

    let start = Instant::now();
    let exit_status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if start.elapsed() > Duration::from_secs(30) {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(80));
            }
            Err(_) => break None,
        }
    };

    let result = if exit_status.map(|s| s.success()).unwrap_or(false) {
        let raw = std::fs::read(&report_path).unwrap_or_default();
        if raw.is_empty() {
            GitleaksRunStatus::Executed {
                binary_path: bin.clone(),
                findings_count: 0,
                report_used_full_redaction: true,
            }
        } else {
            match serde_json::from_slice::<Vec<Value>>(&raw) {
                Ok(arr) => GitleaksRunStatus::Executed {
                    binary_path: bin.clone(),
                    findings_count: arr.len(),
                    report_used_full_redaction: true,
                },
                Err(e) => GitleaksRunStatus::Failed { reason: format!("解析 gitleaks JSON 报告失败：{e}") },
            }
        }
    } else {
        GitleaksRunStatus::Failed {
            reason: "gitleaks 未在 30 秒内成功退出（已超时终止或异常退出）".into(),
        }
    };

    let _ = temp_extract_dir;
    let _ = std::fs::remove_dir_all(&tmp_dir);
    result
}

/// 生成诊断 ZIP 包并执行零泄密门禁：
/// 1. 内存脱敏生成全部条目；2. 写入目标 ZIP；3. 用独立 `SecretScanner` 重新打开落盘 ZIP 全量复扫；
/// 若复扫发现 > 0 或启用外部 gitleaks 且发现 > 0，则删除文件并返回 `Err`（fail-closed，绝不留下泄密包）。
pub fn export_diagnostic_bundle(
    input: &DiagnosticBundleInput,
    dest_zip: &Path,
    scanner: &SecretScanner,
) -> Result<BundleExportReport, String> {
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut used_names = BTreeSet::new();
    let mut push_entry = |name: String, bytes: Vec<u8>| {
        let mut candidate = name.clone();
        let mut suffix = 1usize;
        while used_names.contains(&candidate) {
            candidate = format!("{name}.{suffix}");
            suffix += 1;
        }
        used_names.insert(candidate.clone());
        entries.push((candidate, bytes));
    };

    if let Some(cfg) = &input.config_snapshot {
        let mut cloned = cfg.clone();
        sanitize_json_value(&mut cloned);
        let pretty = serde_json::to_string_pretty(&cloned).map_err(|e| format!("序列化脱敏配置失败：{e}"))?;
        let safe_text = redact_secrets_in_text(&pretty);
        push_entry("config.sanitized.json".into(), safe_text.into_bytes());
    }

    for (idx, (name, raw)) in input.logs.iter().enumerate() {
        let safe_name = safe_zip_entry_name(name, &format!("logs/{idx}.log"));
        let full_name = if safe_name.starts_with("logs/") { safe_name } else { format!("logs/{safe_name}") };
        push_entry(full_name, redact_secrets_in_text(raw).into_bytes());
    }

    for (idx, (name, raw)) in input.extra_text.iter().enumerate() {
        let safe_name = safe_zip_entry_name(name, &format!("extra-{idx}.txt"));
        push_entry(safe_name, redact_secrets_in_text(raw).into_bytes());
    }

    for path in &input.raw_files {
        let raw_bytes = std::fs::read(path).map_err(|e| format!("读取待导出文件 {} 失败：{e}", path.display()))?;
        // 跳过 > 64 MiB 的超大文件而非截断泄露一半后报错含糊
        if raw_bytes.len() > 64 * 1024 * 1024 {
            return Err(format!("待导出文件 {} 超过 64 MiB 限制，已中止整个导出（防半截泄密）", path.display()));
        }
        let fname = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "file.bin".into());
        let text = String::from_utf8_lossy(&raw_bytes);
        push_entry(format!("files/{fname}"), redact_secrets_in_text(&text).into_bytes());
    }

    // 导出前内存自检（fail-closed 前置防线）
    for (name, bytes) in &entries {
        let findings = scanner.scan_bytes(name, bytes);
        if !findings.is_empty() {
            let first = &findings[0];
            return Err(format!(
                "导出前自检拦截：条目 `{name}` 在位置 {} 仍含疑似敏感信息（规则 {}），已拒绝写入诊断包",
                first.locator, first.rule_id
            ));
        }
    }

    if let Some(parent) = dest_zip.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建诊断包父目录失败：{e}"))?;
    }
    {
        let file = File::create(dest_zip).map_err(|e| format!("创建 ZIP 失败：{e}"))?;
        let mut zw = zip::ZipWriter::new(file);
        for (name, bytes) in &entries {
            zw.start_file(name, zip::write::FileOptions::<()>::default())
                .map_err(|e| format!("写入 ZIP 条目 {name} 头失败：{e}"))?;
            zw.write_all(bytes)
                .map_err(|e| format!("写入 ZIP 条目 {name} 内容失败：{e}"))?;
        }
        zw.finish().map_err(|e| format!("结束 ZIP 写入失败：{e}"))?;
    }

    // 落盘后独立复扫
    let post_findings = scanner.scan_zip_archive(dest_zip)?;
    if !post_findings.is_empty() {
        let _ = std::fs::remove_file(dest_zip);
        return Err(format!(
            "诊断包落盘后独立复扫发现 {} 处敏感残留（首条规则 {} @ {}），已删除该 ZIP 文件",
            post_findings.len(),
            post_findings[0].rule_id,
            post_findings[0].locator
        ));
    }

    // 外部 gitleaks 扫描（装了自动执行）
    let gitleaks = run_gitleaks_if_available(dest_zip);
    if let GitleaksRunStatus::Executed { findings_count, .. } = &gitleaks {
        if *findings_count > 0 {
            let _ = std::fs::remove_file(dest_zip);
            return Err(format!(
                "外部 gitleaks 扫描在诊断包中发现 {findings_count} 处敏感命中，已 fail-closed 删除 ZIP 文件"
            ));
        }
    }

    let meta = std::fs::metadata(dest_zip).map_err(|e| format!("读取导出文件大小失败：{e}"))?;
    Ok(BundleExportReport {
        zip_path: dest_zip.to_path_buf(),
        entry_count: entries.len(),
        bytes_written: meta.len(),
        post_scan_findings: post_findings.len(),
        gitleaks,
    })
}

#[cfg(test)]
mod cc37_tests {
    use super::*;
    use std::io::Write;

    fn planted_pem() -> String {
        let mut s = String::from("-----BEGIN OPENSSH PRIVATE KEY-----\n");
        for i in 0..12 {
            s.push_str(&format!("b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZWQyNTUxOQAAACD{}\n", format!("{i:02x}").repeat(28)));
        }
        s.push_str("-----END OPENSSH PRIVATE KEY-----\n");
        s
    }

    fn make_jwt() -> String {
        use base64::Engine;
        let h = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
        let p = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(br#"{"sub":"user-123","exp":1999999999}"#);
        let s = "SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c";
        format!("{h}.{p}.{s}")
    }

    #[test]
    fn scanner_catches_all_mandated_categories_and_nested_encodings() {
        let scanner = SecretScanner::default();
        let secret_key = "sk-ant-api03-FAKE0123456789abcdefghijklmnopqrstuvwxyz";
        let refresh = "rt-live-9f8e7d6c5b4a39281726354453627180abcdef";
        let cookie = "session_id=8f7e6d5c4b3a1928374650aabbccddeeff; user_token=abc123def456ghi789";
        let pat = "ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ1234567890";

        // 1. 原始 JSON 含敏感字段
        let dirty_json = serde_json::json!({
            "provider": { "apiKey": secret_key, "refresh_token": refresh },
            "headers": { "Authorization": format!("Bearer {secret_key}"), "Cookie": cookie },
            "max_tokens": 4096
        });
        let findings = scanner.scan_bytes("cfg.json", dirty_json.to_string().as_bytes());
        assert!(findings.iter().any(|f| f.rule_id == "oauth-refresh-token"), "必须识别 refresh_token");
        assert!(findings.iter().any(|f| f.rule_id == "cookie-header-present"), "必须识别 Cookie");
        assert!(findings.iter().any(|f| f.rule_id == "auth-header-present"), "必须识别 Authorization");
        assert!(findings.iter().any(|f| f.locator.contains("apiKey")), "JSON 定位应包含 apiKey JSON pointer");

        // 2. 多层嵌套：外层 JSON 的 `config` 字符串里放 base64 编码后的另一个 JSON（内藏 refresh_token 与私钥）
        let inner = serde_json::json!({ "inner_auth": { "refresh_token": refresh }, "pem": planted_pem() });
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD.encode(inner.to_string().as_bytes());
        let outer = serde_json::json!({ "config_blob": b64 });
        let f_nested = scanner.scan_bytes("bundle/nested.json", outer.to_string().as_bytes());
        assert!(f_nested.iter().any(|f| f.rule_id == "oauth-refresh-token" && f.locator.contains("base64")),
            "嵌套 base64 里的 refresh_token 必须被深度展开抓到，实际：{:?}", f_nested.iter().map(|x| &x.rule_id).collect::<Vec<_>>());
        assert!(f_nested.iter().any(|f| f.rule_id == "private-key-pem"));

        // 3. URL 百分号编码 OAuth 回调携带 refresh_token JSON
        use std::fmt::Write as _;
        let raw_cb = format!("refresh_token={refresh}");
        let mut pct = String::new();
        for b in raw_cb.as_bytes() {
            write!(&mut pct, "%{b:02X}").unwrap();
        }
        let f_pct = scanner.scan_text("oauth_callback.log", &format!("redirect=http://localhost/cb?{pct}"));
        assert!(f_pct.iter().any(|f| f.rule_id == "oauth-refresh-token"), "URL 编码中的 refresh_token 应被解码识别");

        // 4. 平台令牌 / JWT / URL 密码 / PAT / AKIA / 截断 PEM
        let jwt = make_jwt();
        // 固定的虚构输入，只覆盖扫描器所需的前缀、字符集与长度。
        let slack = format!(
            "xoxb-{}-{}-{}",
            "0".repeat(12),
            "1".repeat(12),
            "TEST".repeat(6)
        );
        let other = format!(
            "Authorization: Bearer {jwt}\n\
             github={pat}\n\
             aws=AKIAIOSFODNN7EXAMPLE and aws_secret_access_key=wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY\n\
             db=postgres://svc_admin:RealPassword998877@db.internal.local:5432/app\n\
             xox_token={slack}\n\
             --- truncated key ---\n-----BEGIN RSA PRIVATE KEY-----\nMIIEpAIBAAKCAQEA7f8e6d5c4b3a\nMIICqAKCAQEA123456789012345678901234567890\n"
        );
        let f_other = scanner.scan_text("misc.log", &other);
        for expected_rule in ["jwt-token", "github-token", "aws-access-key-id", "url-userinfo-credential", "slack-token", "private-key-pem"] {
            assert!(f_other.iter().any(|f| f.rule_id == expected_rule), "缺少规则 {expected_rule} 的发现：{:?}", f_other.iter().map(|x| x.rule_id).collect::<Vec<_>>());
        }

        // 5. 发现结构绝不包含明文密钥片段（检查 Debug 序列化与 JSON 序列化）
        for f in &f_other {
            let dbg = format!("{f:?}");
            let js = serde_json::to_string(f).unwrap();
            for secret_part in [refresh, cookie, pat, &jwt, &slack, "RealPassword998877", "wJalrXUtnFEMI", secret_key] {
                assert!(!dbg.contains(secret_part), "Debug 泄露了明文片段");
                assert!(!js.contains(secret_part), "JSON 序列化泄露了明文片段");
            }
        }
    }

    #[test]
    fn gzip_and_zip_archives_and_directory_scans_find_hidden_leaks() {
        let tmp = tempfile::tempdir().unwrap();
        let scanner = SecretScanner::default();

        // .log.gz 文件
        let gz_path = tmp.path().join("old.log.gz");
        {
            let f = File::create(&gz_path).unwrap();
            let mut enc = flate2::write::GzEncoder::new(f, flate2::Compression::default());
            enc.write_all(b"line1\nrefresh_token: \"rt-gz-hidden-998877665544332211\"\n").unwrap();
            enc.finish().unwrap();
        }
        let f_gz = scanner.scan_directory_tree(tmp.path()).unwrap();
        assert!(f_gz.iter().any(|f| f.rule_id == "oauth-refresh-token"), "gzip 内日志也必须扫描到");

        // 构造一个故意藏了秘密的 ZIP（非导出器产物），验证独立扫描器能抓出来
        let dirty_zip = tmp.path().join("manual-dirty.zip");
        {
            let f = File::create(&dirty_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            zw.start_file("logs/run.log", zip::write::FileOptions::<()>::default()).unwrap();
            zw.write_all(b"Authorization: Bearer sk-ant-api03-ZZZZ11112222333344445555666677778888\n").unwrap();
            // 内嵌一层嵌套 ZIP
            let mut inner_cursor = Cursor::new(Vec::new());
            {
                let mut izw = zip::ZipWriter::new(&mut inner_cursor);
                izw.start_file("inner/token.txt", zip::write::FileOptions::<()>::default()).unwrap();
                izw.write_all(br#"{"refresh_token":"rt-inside-inner-zip-1234567890abcdef"}"#).unwrap();
                izw.finish().unwrap();
            }
            zw.start_file("nested/inner.zip", zip::write::FileOptions::<()>::default()).unwrap();
            zw.write_all(&inner_cursor.into_inner()).unwrap();
            zw.finish().unwrap();
        }
        let f_zip = scanner.scan_zip_archive(&dirty_zip).unwrap();
        assert!(f_zip.iter().any(|f| f.rule_id == "auth-header-present"), "脏 ZIP 顶层 Authorization 应被抓");
        assert!(f_zip.iter().any(|f| f.rule_id == "oauth-refresh-token" && f.entry_path.contains("inner.zip")),
            "嵌套 inner.zip 里的 refresh_token 也应被抓，实际：{:?}", f_zip.iter().map(|x| (&x.entry_path, x.rule_id)).collect::<Vec<_>>());
    }

    #[test]
    fn false_positive_allowances_for_placeholders_non_jwt_and_max_tokens() {
        let scanner = SecretScanner::default();
        let clean = concat!(
            "Authorization: <REDACTED>\n",
            "{\"apiKey\": \"<REDACTED>\", \"refresh_token\": \"***\", \"max_tokens\": 8192, \"token_count\": 1024}\n",
            "Cookie: <redacted>\n",
            "url=https://github.com/user/repo.git (no credentials)\n",
            "id=550e8400-e29b-41d4-a716-446655440000\n",
            "digest=9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08\n",
            "NotJwt eyJhbGciOiJub3QtYWN0dWFsbHk=abc.defghi\n"
        );
        let f = scanner.scan_text("clean.log", clean);
        assert!(f.is_empty(), "占位符与正常非密文本不应误报：{:?}", f.iter().map(|x| (x.rule_id, x.locator.as_str(), x.byte_len)).collect::<Vec<_>>());

        let mut v = serde_json::json!({
            "max_tokens": 4096, "token_count": 12, "apiKey": "sk-live-abcdefghij1234567890",
            "Authorization": "Bearer abc", "nested": { "Cookie": "k=v123456" }, "note": "PEM? none"
        });
        sanitize_json_value(&mut v);
        assert_eq!(v["max_tokens"], 4096);
        assert_eq!(v["token_count"], 12);
        assert_eq!(v["apiKey"], "<REDACTED>");
        assert_eq!(v["Authorization"], "<REDACTED>");
        assert_eq!(v["nested"]["Cookie"], "<REDACTED>");
    }

    #[test]
    fn redaction_self_consistent_and_idempotent_on_dirty_text() {
        let raw = "2026-12-29 INFO auth failed Authorization: Bearer sk-ant-api03-REDACT12345678901234567890ABCDEFGH\n\
                   refresh_token=\"rt-raw-99887766554433221100\" Cookie: session=abc123xyz999\n\
                   POST https://alice:TopSecretPassw0rd!@api.example.com/v1/chat\n\
                   note=ghp_1234567890abcdefghijKLMNOPQRSTUV\n";
        let red = redact_secrets_in_text(raw);
        assert!(red.contains("<REDACTED>"));
        for secret in ["sk-ant-api03-REDACT", "rt-raw-998877", "session=abc123", "TopSecretPassw0rd", "ghp_1234567890"] {
            assert!(!red.contains(secret), "脱敏后仍残留秘密片段 {secret}：{red}");
        }
        let scanner = SecretScanner::default();
        let findings = scanner.scan_text("redacted.log", &red);
        assert!(findings.is_empty(), "脱敏后的文本再过扫描器应 0 发现：{:?}", findings.iter().map(|x| (x.rule_id, x.locator.as_str())).collect::<Vec<_>>());
        assert_eq!(redact_secrets_in_text(&red), red, "重复脱敏必须幂等");
    }

    #[test]
    fn redact_tok_live_bare_access_token_phrase_and_standalone_prefix() {
        let raw = "export GITHUB_TOKEN=ghp_A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5\naccess token tok_live_abcdef1234567890ABCDEFGHIJKLmnopqrstuvwxyz\n";
        let red = redact_secrets_in_text(raw);
        assert!(!red.contains("tok_live_abcdef"), "tok_live 明文仍残留: {red}");
        assert!(!red.contains("ghp_A1b2C3d4"), "ghp_ 明文仍残留: {red}");
        assert!(red.contains("<REDACTED>"));
        let scanner = SecretScanner::default();
        assert!(scanner.scan_text("redacted.log", &red).is_empty(), "脱敏后扫描器应 0 发现");
        assert_eq!(redact_secrets_in_text(&red), red, "重复脱敏必须幂等");

        // 原始未脱敏输入扫描器现在也应直接检出 tok_ 令牌
        let pre = scanner.scan_text("raw.log", raw);
        assert!(pre.iter().any(|f| f.rule_id == "generic-tok-prefix-key"), "扫描器应识别 tok_ 前缀令牌: {pre:?}");

        // 普通文档短词 `tok_`（无 >=20 尾部长度）不误伤
        let doc = "use the tok_ prefix notation in docs";
        assert_eq!(redact_secrets_in_text(doc), doc);
    }

    #[test]
    fn export_bundle_zero_leak_and_external_gitleaks_status_honest() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("diagnostic-export.zip");
        let extra_disk_file = tmp.path().join("auth_dump.txt");
        std::fs::write(&extra_disk_file, b"refresh_token=rt-disk-file-11223344556677889900\nCookie: k=v1122334455\n").unwrap();

        let input = DiagnosticBundleInput {
            config_snapshot: Some(serde_json::json!({
                "providers": [{"name": "p1", "api_key": "sk-ant-api03-EXPORT111122223333444455556666"}],
                "refresh_token": "rt-config-export-998877665544"
            })),
            logs: vec![("session.log".into(), "INFO start\nAuthorization: Bearer abcdefghijklmnop1234567890\n-----BEGIN EC PRIVATE KEY-----\nMHcCAQEEIExampleKeyBytes11112222333344445555\n".into())],
            extra_text: vec![("README.txt".into(), "This is clean diagnostic metadata. Version 4.0.65".into())],
            raw_files: vec![extra_disk_file.clone()],
        };

        let report = export_diagnostic_bundle(&input, &zip_path, &SecretScanner::default()).unwrap();
        assert_eq!(report.post_scan_findings, 0);
        assert_eq!(report.entry_count, 4);

        // 独立再开 zip 验证 0 发现 + 原始秘密字符串不存在 + README 原文保留
        let independent = SecretScanner::default().scan_zip_archive(&zip_path).unwrap();
        assert!(independent.is_empty());
        let f = File::open(&zip_path).unwrap();
        let mut arch = zip::ZipArchive::new(f).unwrap();
        let mut all_text = String::new();
        for i in 0..arch.len() {
            let mut e = arch.by_index(i).unwrap();
            let mut s = String::new();
            e.read_to_string(&mut s).unwrap();
            all_text.push_str(&s);
            all_text.push('\n');
        }
        for secret in ["sk-ant-api03-EXPORT", "rt-config-export", "abcdefghijklmnop1234567890", "MHcCAQEEIExampleKey", "rt-disk-file-112233", "k=v1122334455"] {
            assert!(!all_text.contains(secret), "导出包明文字节中泄露了秘密：{secret}");
        }
        assert!(all_text.contains("This is clean diagnostic metadata. Version 4.0.65"));

        // 外部 gitleaks 状态必须如实反映是否真执行
        let gl = run_gitleaks_if_available(&zip_path);
        match gl {
            GitleaksRunStatus::NotInstalled => {
                assert!(locate_gitleaks_binary().is_none(), "只有确实找不到二进制时才允许 NotInstalled");
                println!("Gitleaks 未安装于本机 PATH/常见目录：本次由内置多层深度扫描器完成零泄密验证，未伪称执行 gitleaks CLI。");
            }
            GitleaksRunStatus::Executed { findings_count, report_used_full_redaction, .. } => {
                assert_eq!(findings_count, 0, "gitleaks 真执行时必须 0 命中");
                assert!(report_used_full_redaction);
            }
            GitleaksRunStatus::Failed { reason } => {
                panic!("本机存在 gitleaks 二进制但运行失败：{reason}");
            }
        }
    }
}


// ===========================================================================
// 子项 3：CC-AUTH-38 8 类 AI 客户端运行中判定信号矩阵
// ===========================================================================

/// Electron / Chromium 辅助子进程命令行标记（这些进程单独存在或残留时绝不证明客户端主程序在运行）。
pub const AUXILIARY_CMDLINE_MARKERS: &[&str] = &[
    "--type=renderer",
    "--type=gpu-process",
    "--type=utility",
    "--type=crashpad-handler",
    "--crashpad-handler",
    "crashpad-handler",
    "crashpad_handler",
    "--type=zygote",
    "--type=ppapi",
    "--type=sandbox",
];

/// 安装/卸载器进程参数标记（安装或卸载过程的临时同名进程不等于客户端正在运行使用）。
pub const INSTALLER_CMDLINE_MARKERS: &[&str] = &[
    "--uninstall",
    "/uninstall",
    "--install",
    "--install-source",
    "--squirrel-install",
    "--squirrel-uninstall",
    "--squirrel-updated",
];

/// 客户端运行信号画像。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientSignalProfile {
    pub client_id: &'static str,
    pub display_name: &'static str,
    /// 主程序可执行文件名候选（含 `.exe` 后缀，仅取文件名不含目录）。
    pub process_names: &'static [&'static str],
    /// 默认监听端口：上游 CLI 工具默认不监听固定 HTTP 端口，故诚实置空；调用方如有 MCP/本地服务端口可通过输入显式传入。
    pub default_ports: &'static [u16],
    /// 显式探测端口时用于匹配本地服务 UA/产品指纹的子串（小写比较）。
    pub expected_service_markers: &'static [&'static str],
    /// 可执行名来源锚点（上游/本仓源码实证位置）。
    pub source_anchor: &'static str,
}

/// 8 类内置客户端画像（进程名来源全部可在上游固定快照或本仓源码中核实，不杜撰 exe 名）。
pub static CLIENT_SIGNAL_PROFILES: [ClientSignalProfile; 8] = [
    ClientSignalProfile {
        client_id: "claude",
        display_name: "Claude Code CLI",
        process_names: &["claude", "claude.exe"],
        default_ports: &[],
        expected_service_markers: &["claude"],
        source_anchor: "magpie internal/agent/claude.go Bin=\"claude\"; cc-switch src-tauri misc.rs bin/claude.exe",
    },
    ClientSignalProfile {
        client_id: "codex",
        display_name: "Codex CLI",
        process_names: &["codex", "codex.exe"],
        default_ports: &[],
        expected_service_markers: &["codex"],
        source_anchor: "magpie internal/agent/codex.go Bin=\"codex\"",
    },
    ClientSignalProfile {
        client_id: "cursor",
        display_name: "Cursor Agent CLI",
        process_names: &["cursor-agent", "cursor-agent.exe"],
        default_ports: &[],
        expected_service_markers: &["cursor"],
        source_anchor: "magpie internal/agent/agents.go cursor Bin=cursor-agent",
    },
    ClientSignalProfile {
        client_id: "gemini",
        display_name: "Gemini CLI",
        process_names: &["gemini", "gemini.exe"],
        default_ports: &[],
        expected_service_markers: &["gemini"],
        source_anchor: "magpie internal/agent/gemini.go Bin=\"gemini\"",
    },
    ClientSignalProfile {
        client_id: "codebuddy",
        display_name: "CodeBuddy CLI",
        process_names: &["codebuddy", "codebuddy.exe"],
        default_ports: &[],
        expected_service_markers: &["codebuddy"],
        source_anchor: "magpie internal/agent/codebuddy.go Bin=\"codebuddy\"",
    },
    ClientSignalProfile {
        client_id: "qoder",
        display_name: "Qoder CLI",
        process_names: &["qodercli", "qodercli.exe"],
        default_ports: &[],
        expected_service_markers: &["qoder"],
        source_anchor: "cc-switch src-tauri tool_uninstall.rs Homebrew qoder -> qodercli",
    },
    ClientSignalProfile {
        client_id: "opencode",
        display_name: "OpenCode CLI",
        process_names: &["opencode", "opencode.exe"],
        default_ports: &[],
        expected_service_markers: &["opencode"],
        source_anchor: "cc-switch src-tauri misc.rs bin/opencode.exe",
    },
    ClientSignalProfile {
        client_id: "claude-desktop",
        display_name: "Claude Desktop",
        process_names: &["Claude.exe", "Claude"],
        default_ports: &[],
        expected_service_markers: &["claude"],
        source_anchor: "cc-switch src-tauri desktop_app.rs Windows 主程序 Claude.exe（Electron 需过滤 --type= 子进程）",
    },
];

/// 按 client_id 查询内置画像。
pub fn find_client_profile(client_id: &str) -> Option<&'static ClientSignalProfile> {
    CLIENT_SIGNAL_PROFILES.iter().find(|p| p.client_id == client_id)
}

/// 单进程观测记录（命令行字段在能读取 OS 命令行时填入；读不到时留空并依赖父进程/存活表辅助规则）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessObservation {
    pub pid: u32,
    pub exe_name: String,
    pub command_line: String,
    pub parent_pid: Option<u32>,
    pub is_zombie: bool,
}

/// 进程分类结果（只有 `MainCandidate` 计入“主进程在运行”）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessRole {
    MainCandidate,
    AuxiliaryHelper,
    ZombieOrExiting,
    InstallerOrUninstaller,
    OrphanGuiChildWithoutParent,
    NotMatchingProfile,
}

fn exe_basename(s: &str) -> String {
    let norm = s.replace('\\', "/");
    norm.rsplit('/').next().unwrap_or(&norm).to_string()
}

fn exe_matches(profile: &ClientSignalProfile, exe_name: &str) -> bool {
    let base = exe_basename(exe_name);
    profile.process_names.iter().any(|n| {
        if cfg!(target_os = "windows") {
            base.eq_ignore_ascii_case(n)
        } else {
            base == *n
        }
    })
}

/// 对单个进程进行角色判定。
pub fn classify_process_role(profile: &ClientSignalProfile, obs: &ProcessObservation, alive_pids: &BTreeSet<u32>) -> ProcessRole {
    if !exe_matches(profile, &obs.exe_name) {
        return ProcessRole::NotMatchingProfile;
    }
    if obs.is_zombie {
        return ProcessRole::ZombieOrExiting;
    }
    let cmd_lower = obs.command_line.to_ascii_lowercase();
    if AUXILIARY_CMDLINE_MARKERS.iter().any(|m| cmd_lower.contains(m)) {
        return ProcessRole::AuxiliaryHelper;
    }
    if INSTALLER_CMDLINE_MARKERS.iter().any(|m| cmd_lower.contains(m)) {
        return ProcessRole::InstallerOrUninstaller;
    }
    // 补充交叉规则：多进程 GUI 桌面程序（如 claude-desktop）在 OS 拒绝提供命令行时，
    // 若父进程 PID 已不在系统存活表中（孤儿进程，典型为主进程退出后残留的 renderer/gpu 子进程），不计入运行主进程。
    if obs.command_line.trim().is_empty() && profile.client_id == "claude-desktop" {
        if let Some(ppid) = obs.parent_pid {
            if ppid != 0 && ppid != obs.pid && !alive_pids.contains(&ppid) {
                return ProcessRole::OrphanGuiChildWithoutParent;
            }
        }
    }
    ProcessRole::MainCandidate
}

/// 锁文件观测输入。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockObservation {
    pub path: PathBuf,
    pub exists: bool,
    pub readable: bool,
    pub content: String,
}

/// 读取锁文件（上限 64 KiB，拒绝跟随符号链接以防越权读取特殊文件）。
pub fn read_lock_observation(path: &Path) -> LockObservation {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(_) => {
            return LockObservation {
                path: path.to_path_buf(),
                exists: false,
                readable: false,
                content: String::new(),
            }
        }
    };
    if !meta.is_file() || meta.len() > 65_536 {
        return LockObservation {
            path: path.to_path_buf(),
            exists: true,
            readable: false,
            content: String::new(),
        };
    }
    match std::fs::read_to_string(path) {
        Ok(content) => LockObservation {
            path: path.to_path_buf(),
            exists: true,
            readable: true,
            content,
        },
        Err(_) => LockObservation {
            path: path.to_path_buf(),
            exists: true,
            readable: false,
            content: String::new(),
        },
    }
}

/// 解析锁文件 PID（支持裸数字文本与 `{"pid": 12345}` JSON 对象；负数、浮点、零、溢出均返回 None）。
pub fn parse_lock_pid(content: &str) -> Option<u32> {
    let t = content.trim();
    if let Ok(n) = t.parse::<u32>() {
        return if n > 0 { Some(n) } else { None };
    }
    if t.starts_with('{') {
        if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(t) {
            if let Some(n) = obj.get("pid").and_then(Value::as_u64) {
                let v = u32::try_from(n).ok()?;
                return if v > 0 { Some(v) } else { None };
            }
        }
    }
    None
}

/// 锁文件交叉核对状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LockState {
    Absent,
    UnreadableOrNonRegular,
    MalformedNoPid,
    HeldByLiveMainProcess { pid: u32 },
    /// PID 在系统存活表中，但该 PID 不是本客户端的活跃主进程（PID 被无关程序复用，或是残留子进程占用）。
    PidAliveOtherProcess { pid: u32 },
    /// PID 已不在系统存活表（崩溃残留的孤儿锁文件）。
    StaleOrphanPid { pid: u32 },
}

/// 端口探测与指纹观测输入。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortFingerprintInput {
    pub port: u16,
    pub listening: bool,
    pub http_status: Option<u16>,
    pub server_header: Option<String>,
    pub body_excerpt: Option<String>,
    pub probe_error: Option<String>,
}

/// 端口信号交叉分类。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortAssessment {
    Closed { port: u16 },
    FingerprintMatched { port: u16 },
    ListeningOtherService { port: u16 },
    ListeningUnverified { port: u16 },
}

/// 运行中判定矩阵策略。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunningMatrixPolicy {
    /// 当主进程未检出、但本机端口与 UA/服务指纹匹配时，是否允许判为 Running（默认 `true`：代表本地伴随服务已启动）；
    /// 设为 `false` 时该组合判为 `Indeterminate`（仅供需严格主进程语义的场景选择）。
    pub allow_port_fingerprint_without_main_process: bool,
}

impl Default for RunningMatrixPolicy {
    fn default() -> Self {
        Self {
            allow_port_fingerprint_without_main_process: true,
        }
    }
}

/// 三态运行判定结论（`Indeterminate` 与 `NotRunning` 严格分开，`strict_running_bool()` 只有 `Running` 为真）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunningVerdict {
    Running,
    NotRunning,
    Indeterminate,
}

/// 多信号交叉矩阵输入。
#[derive(Debug, Clone, Default)]
pub struct ClientSignalsInput {
    /// 系统全量进程观测（同时包含非本 profile 的进程，供锁文件 PID 复用检测使用）。
    pub all_processes: Vec<ProcessObservation>,
    pub locks: Vec<LockObservation>,
    pub ports: Vec<PortFingerprintInput>,
}

/// 矩阵判定结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignalMatrixVerdict {
    pub client_id: String,
    pub matrix_rule_version: String,
    pub verdict: RunningVerdict,
    pub user_label: String,
    pub reasons: Vec<String>,
    pub live_main_pids: Vec<u32>,
    pub excluded_process_counts: BTreeMap<String, usize>,
    pub lock_states: Vec<LockState>,
    pub port_details: Vec<PortAssessment>,
}

impl SignalMatrixVerdict {
    /// 严格布尔口径：只有确认为 Running 才返回 true（`Indeterminate` 与 `NotRunning` 均为 false，防调用方把未知当成运行或未运行）。
    pub fn strict_running_bool(&self) -> bool {
        self.verdict == RunningVerdict::Running
    }
}

fn classify_port_input(p: &PortFingerprintInput, profile: &ClientSignalProfile) -> PortAssessment {
    if !p.listening {
        return PortAssessment::Closed { port: p.port };
    }
    // 收到 HTTP 响应（有状态码）才谈得上比对服务指纹
    if let Some(status) = p.http_status {
        let _ = status;
        let mut hay = String::new();
        if let Some(sh) = &p.server_header {
            hay.push_str(sh);
            hay.push('\n');
        }
        if let Some(b) = &p.body_excerpt {
            hay.push_str(b);
        }
        let lower = hay.to_ascii_lowercase();
        let matched = profile
            .expected_service_markers
            .iter()
            .any(|m| !m.is_empty() && lower.contains(&m.to_ascii_lowercase()));
        if matched {
            return PortAssessment::FingerprintMatched { port: p.port };
        }
        return PortAssessment::ListeningOtherService { port: p.port };
    }
    PortAssessment::ListeningUnverified { port: p.port }
}

/// 核心信号交叉判定函数（纯函数，零副作用，输入所有信号后按矩阵规则确定性输出）。
pub fn evaluate_client_signals(
    profile: &ClientSignalProfile,
    input: &ClientSignalsInput,
    policy: &RunningMatrixPolicy,
) -> SignalMatrixVerdict {
    let alive_pids: BTreeSet<u32> = input
        .all_processes
        .iter()
        .filter(|p| !p.is_zombie)
        .map(|p| p.pid)
        .collect();

    let mut live_main_pids: Vec<u32> = Vec::new();
    let mut excluded_counts: BTreeMap<String, usize> = BTreeMap::new();
    let bump_excluded = |key: &str, map: &mut BTreeMap<String, usize>| {
        *map.entry(key.to_string()).or_insert(0) += 1;
    };

    for p in &input.all_processes {
        match classify_process_role(profile, p, &alive_pids) {
            ProcessRole::MainCandidate => live_main_pids.push(p.pid),
            ProcessRole::AuxiliaryHelper => bump_excluded("auxiliary_helper", &mut excluded_counts),
            ProcessRole::ZombieOrExiting => bump_excluded("zombie_or_exiting", &mut excluded_counts),
            ProcessRole::InstallerOrUninstaller => bump_excluded("installer_or_uninstaller", &mut excluded_counts),
            ProcessRole::OrphanGuiChildWithoutParent => bump_excluded("orphan_gui_child_without_parent", &mut excluded_counts),
            ProcessRole::NotMatchingProfile => {}
        }
    }
    live_main_pids.sort_unstable();
    live_main_pids.dedup();

    let lock_states: Vec<LockState> = input
        .locks
        .iter()
        .map(|l| {
            if !l.exists {
                LockState::Absent
            } else if !l.readable {
                LockState::UnreadableOrNonRegular
            } else {
                match parse_lock_pid(&l.content) {
                    None => LockState::MalformedNoPid,
                    Some(pid) => {
                        if live_main_pids.contains(&pid) {
                            LockState::HeldByLiveMainProcess { pid }
                        } else if alive_pids.contains(&pid) {
                            LockState::PidAliveOtherProcess { pid }
                        } else {
                            LockState::StaleOrphanPid { pid }
                        }
                    }
                }
            }
        })
        .collect();

    let port_details: Vec<PortAssessment> = input
        .ports
        .iter()
        .map(|p| classify_port_input(p, profile))
        .collect();

    let any_fp_match = port_details.iter().any(|p| matches!(p, PortAssessment::FingerprintMatched { .. }));
    let any_unverified_port = port_details.iter().any(|p| matches!(p, PortAssessment::ListeningUnverified { .. }));
    let any_other_service_port = port_details
        .iter()
        .any(|p| matches!(p, PortAssessment::ListeningOtherService { .. }));

    let has_main = !live_main_pids.is_empty();
    let mut reasons: Vec<String> = Vec::new();
    let verdict = if has_main {
        reasons.push(format!("检测到 {} 个活跃主进程 PID={:?}（已排除僵尸/辅助子进程/安装器）", live_main_pids.len(), live_main_pids));
        if !lock_states.iter().all(|l| matches!(l, LockState::HeldByLiveMainProcess { .. } | LockState::Absent)) {
            reasons.push("存在未对齐本进程 PID 的锁文件（陈旧锁或旁路锁），不推翻活跃主进程证据".into());
        }
        if any_other_service_port {
            reasons.push("有探测端口被非匹配服务占用，但主进程证据独立成立，仍判运行".into());
        }
        RunningVerdict::Running
    } else if any_fp_match {
        reasons.push("主进程未检出，但本机探测端口与期望 UA/服务指纹匹配".into());
        if policy.allow_port_fingerprint_without_main_process {
            reasons.push("矩阵策略允许端口+指纹双信号确认本地伴随服务运行".into());
            RunningVerdict::Running
        } else {
            reasons.push("矩阵策略未允许端口+指纹单独判运行（保守策略），返回 Indeterminate".into());
            RunningVerdict::Indeterminate
        }
    } else if any_unverified_port {
        reasons.push("有端口在监听但 HTTP/指纹探测未成功（可能为其它进程占用），且无活跃主进程与确认锁，判 Indeterminate 而非直接判运行或未运行".into());
        RunningVerdict::Indeterminate
    } else {
        // P == false, S == false, U == false：无论有没有锁文件、陈旧锁、PID 复用锁或无关服务端口，均判未运行
        if input.locks.iter().any(|l| l.exists) {
            let non_absent: Vec<&LockState> = lock_states.iter().filter(|s| **s != LockState::Absent).collect();
            reasons.push(format!(
                "存在锁文件但与活跃主进程不匹配（{:?}），锁文件单独存在不构成运行证据",
                non_absent.iter().map(|s| match s {
                    LockState::StaleOrphanPid { .. } => "StaleOrphanPid",
                    LockState::PidAliveOtherProcess { .. } => "PidAliveOtherProcess",
                    LockState::MalformedNoPid => "MalformedNoPid",
                    LockState::UnreadableOrNonRegular => "Unreadable",
                    _ => "Other",
                }).collect::<Vec<_>>()
            ));
        }
        if any_other_service_port {
            reasons.push("探测端口虽在监听但指纹属于其它服务，不误判为本客户端运行".into());
        }
        if !excluded_counts.is_empty() {
            reasons.push(format!("已排除非运行态同名进程（僵尸/辅助子进程/安装器/孤儿 GUI 子进程）：{:?}", excluded_counts));
        }
        if reasons.is_empty() {
            reasons.push("未检出活跃主进程、无确认锁匹配、无端口指纹匹配，判定未运行".into());
        }
        RunningVerdict::NotRunning
    };

    let user_label = match verdict {
        RunningVerdict::Running => "运行中",
        RunningVerdict::NotRunning => "未运行",
        RunningVerdict::Indeterminate => "无法确认，需人工查看",
    }
    .to_string();

    SignalMatrixVerdict {
        client_id: profile.client_id.to_string(),
        matrix_rule_version: "CC-AUTH-38.matrix.v1".to_string(),
        verdict,
        user_label,
        reasons,
        live_main_pids,
        excluded_process_counts: excluded_counts,
        lock_states,
        port_details,
    }
}

/// 对回环端口做只读 HTTP 服务指纹探测（默认 `GET /`，不发送任何凭据、不修改状态，连接超时限制在毫秒级）。
pub fn probe_loopback_port_fingerprint(port: u16, timeout: Duration) -> PortFingerprintInput {
    let addr: SocketAddr = match format!("127.0.0.1:{port}").parse() {
        Ok(a) => a,
        Err(e) => {
            return PortFingerprintInput {
                port,
                listening: false,
                http_status: None,
                server_header: None,
                body_excerpt: None,
                probe_error: Some(format!("端口地址无效：{e}")),
            }
        }
    };
    match TcpStream::connect_timeout(&addr, timeout) {
        Ok(mut s) => {
            let _ = s.set_read_timeout(Some(timeout));
            let _ = s.set_write_timeout(Some(timeout));
            let req = format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
            if let Err(e) = s.write_all(req.as_bytes()) {
                return PortFingerprintInput {
                    port,
                    listening: true,
                    http_status: None,
                    server_header: None,
                    body_excerpt: None,
                    probe_error: Some(format!("写探测请求失败：{e}")),
                };
            }
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            let started = Instant::now();
            loop {
                if started.elapsed() > timeout * 2 || buf.len() >= 65536 {
                    break;
                }
                match s.read(&mut tmp) {
                    Ok(0) => break,
                    Ok(n) => buf.extend_from_slice(&tmp[..n]),
                    Err(_) => break,
                }
            }
            if buf.is_empty() {
                return PortFingerprintInput {
                    port,
                    listening: true,
                    http_status: None,
                    server_header: None,
                    body_excerpt: None,
                    probe_error: Some("端口在监听但无 HTTP 响应".into()),
                };
            }
            let text = String::from_utf8_lossy(&buf).into_owned();
            let status = text
                .split_whitespace()
                .nth(1)
                .and_then(|x| x.parse::<u16>().ok());
            let mut server_header = None;
            for line in text.lines().take(64) {
                if let Some((k, v)) = line.split_once(':') {
                    if k.trim().eq_ignore_ascii_case("server") {
                        server_header = Some(v.trim().to_string());
                    }
                }
            }
            let body = text.split("\r\n\r\n").nth(1).unwrap_or("").chars().take(8192).collect::<String>();
            PortFingerprintInput {
                port,
                listening: true,
                http_status: status,
                server_header,
                body_excerpt: Some(body),
                probe_error: if status.is_some() { None } else { Some("响应非 HTTP/1.x 状态行".into()) },
            }
        }
        Err(e) => PortFingerprintInput {
            port,
            listening: false,
            http_status: None,
            server_header: None,
            body_excerpt: None,
            probe_error: Some(format!("连接失败：{e}")),
        },
    }
}

/// 采集本机真实进程快照（Windows ToolHelp；Linux `/proc`；其它平台返回空向量并在文档中如实说明）。
/// 注意 Windows ToolHelp 不返回完整命令行字符串，因此 `command_line` 为空字符串，GUI 子进程通过父 PID 存活交叉规则过滤；
/// Linux `/proc` 提供完整 `cmdline` 与 stat state `Z`（zombie 直接识别）。
pub fn collect_local_processes() -> Vec<ProcessObservation> {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Foundation::{CloseHandle, ERROR_NO_MORE_FILES, WIN32_ERROR};
        use windows::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
        };

        struct HandleGuard(windows::Win32::Foundation::HANDLE);
        impl Drop for HandleGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }

        let snapshot = match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) } {
            Ok(h) => HandleGuard(h),
            Err(_) => return Vec::new(),
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut out = Vec::new();
        let mut next = unsafe { Process32FirstW(snapshot.0, &mut entry) };
        loop {
            match next {
                Ok(()) => {
                    let raw: Vec<u16> = entry.szExeFile.to_vec();
                    let end = raw.iter().position(|u| *u == 0).unwrap_or(raw.len());
                    let image = String::from_utf16_lossy(&raw[..end]);
                    out.push(ProcessObservation {
                        pid: entry.th32ProcessID,
                        exe_name: image,
                        command_line: String::new(),
                        parent_pid: Some(entry.th32ParentProcessID),
                        // 本仓 process.rs 的既有系统观察：cntThreads == 0 为无执行线程的将退出/僵尸残留项
                        is_zombie: entry.cntThreads == 0,
                    });
                }
                Err(error) if WIN32_ERROR::from_error(&error) == Some(ERROR_NO_MORE_FILES) => break,
                Err(_) => break,
            }
            next = unsafe { Process32NextW(snapshot.0, &mut entry) };
        }
        return out;
    }

    #[cfg(target_os = "linux")]
    {
        let mut out = Vec::new();
        let rd = match std::fs::read_dir("/proc") {
            Ok(r) => r,
            Err(_) => return out,
        };
        for ent in rd.filter_map(|e| e.ok()) {
            let fname = ent.file_name().to_string_lossy().to_string();
            let Ok(pid) = fname.parse::<u32>() else { continue };
            let dir = ent.path();
            let Ok(stat) = std::fs::read_to_string(dir.join("stat")) else { continue };
            let Some(lp) = stat.find('(') else { continue };
            let Some(rp) = stat.rfind(')') else { continue };
            if rp <= lp {
                continue;
            }
            let comm = stat[lp + 1..rp].to_string();
            let rest: Vec<&str> = stat[rp + 1..].split_whitespace().collect();
            let state = rest.first().and_then(|s| s.chars().next()).unwrap_or('?');
            let ppid = rest.get(1).and_then(|s| s.parse::<u32>().ok());
            let cmdline = std::fs::read(dir.join("cmdline"))
                .map(|b| {
                    let mut s: String = b.iter().map(|&c| if c == 0 { ' ' } else { c as char }).collect();
                    while s.ends_with(' ') {
                        s.pop();
                    }
                    s
                })
                .unwrap_or_default();
            out.push(ProcessObservation {
                pid,
                exe_name: comm,
                command_line: cmdline,
                parent_pid: ppid,
                is_zombie: state == 'Z' || state == 'X',
            });
        }
        return out;
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        Vec::new()
    }
}

/// 用本机真实 OS 信号组装 `ClientSignalsInput`（锁路径与探测端口由调用方显式给出，绝不自行猜扫端口）。
pub fn collect_live_signals_input(
    profile: &ClientSignalProfile,
    lock_paths: &[PathBuf],
    probe_ports: &[u16],
) -> ClientSignalsInput {
    let ports = if probe_ports.is_empty() {
        profile
            .default_ports
            .iter()
            .map(|&p| probe_loopback_port_fingerprint(p, Duration::from_millis(400)))
            .collect()
    } else {
        probe_ports
            .iter()
            .map(|&p| probe_loopback_port_fingerprint(p, Duration::from_millis(400)))
            .collect()
    };
    ClientSignalsInput {
        all_processes: collect_local_processes(),
        locks: lock_paths.iter().map(|p| read_lock_observation(p)).collect(),
        ports,
    }
}


#[cfg(test)]
mod cc38_tests {
    use super::*;
    use std::net::TcpListener;

    fn mk_proc(pid: u32, exe: &str, cmd: &str, z: bool) -> ProcessObservation {
        ProcessObservation {
            pid,
            exe_name: exe.to_string(),
            command_line: cmd.to_string(),
            parent_pid: Some(1),
            is_zombie: z,
        }
    }

    fn lock_present(content: &str) -> LockObservation {
        LockObservation {
            path: PathBuf::from("C:/fake/lock"),
            exists: true,
            readable: true,
            content: content.to_string(),
        }
    }

    #[test]
    fn eight_profiles_registered_unique_and_grounded() {
        assert_eq!(CLIENT_SIGNAL_PROFILES.len(), 8);
        let mut ids = BTreeSet::new();
        for p in &CLIENT_SIGNAL_PROFILES {
            assert!(ids.insert(p.client_id), "重复 profile id");
            assert!(!p.process_names.is_empty());
            assert!(p.source_anchor.len() > 20, "必须有源码依据锚点：{}", p.client_id);
            assert!(p.default_ports.is_empty(), "不虚构 CLI 固定监听端口");
            assert!(find_client_profile(p.client_id).is_some());
        }
    }

    #[test]
    fn full_matrix_across_all_8_profiles_and_13_scenarios() {
        for profile in &CLIENT_SIGNAL_PROFILES {
            let exe = profile.process_names[0];
            let marker = profile.expected_service_markers[0];

            // S1 干净运行（主进程 + 对应 PID 的锁）
            let v1 = evaluate_client_signals(
                profile,
                &ClientSignalsInput {
                    all_processes: vec![mk_proc(1001, exe, "app", false), mk_proc(1, "systemd.exe", "", false)],
                    locks: vec![lock_present("1001\n")],
                    ports: Vec::new(),
                },
                &RunningMatrixPolicy::default(),
            );
            assert_eq!(v1.verdict, RunningVerdict::Running, "{} S1", profile.client_id);
            assert!(v1.strict_running_bool());
            assert!(matches!(v1.lock_states[0], LockState::HeldByLiveMainProcess { pid: 1001 }));

            // S2 运行中有僵尸进程 + 孤儿 renderer 辅助进程 → 仍 Running（僵尸与辅助进程被正确忽略但不干扰活跃主进程）
            let v2 = evaluate_client_signals(
                profile,
                &ClientSignalsInput {
                    all_processes: vec![
                        mk_proc(1001, exe, "app", false),
                        mk_proc(1002, exe, "app", true),
                        mk_proc(1003, exe, "--type=renderer", false),
                        mk_proc(1004, exe, "--type=gpu-process", false),
                    ],
                    locks: vec![lock_present("{\"pid\":1001}")],
                    ports: Vec::new(),
                },
                &RunningMatrixPolicy::default(),
            );
            assert_eq!(v2.verdict, RunningVerdict::Running, "{} S2", profile.client_id);
            assert_eq!(v2.excluded_process_counts.get("zombie_or_exiting"), Some(&1));
            assert_eq!(v2.excluded_process_counts.get("auxiliary_helper"), Some(&2));

            // S3 仅有僵尸进程（同 exe 名，is_zombie=true）→ NotRunning
            let v3 = evaluate_client_signals(
                profile,
                &ClientSignalsInput {
                    all_processes: vec![mk_proc(1002, exe, "app", true)],
                    locks: Vec::new(),
                    ports: Vec::new(),
                },
                &RunningMatrixPolicy::default(),
            );
            assert_eq!(v3.verdict, RunningVerdict::NotRunning, "{} S3 仅僵尸进程不能判运行", profile.client_id);
            assert!(!v3.strict_running_bool());

            // S4 僵尸进程 + 指向僵尸 PID 的锁文件 → NotRunning
            let v4 = evaluate_client_signals(
                profile,
                &ClientSignalsInput {
                    all_processes: vec![mk_proc(1002, exe, "app", true)],
                    locks: vec![lock_present("1002")],
                    ports: Vec::new(),
                },
                &RunningMatrixPolicy::default(),
            );
            assert_eq!(v4.verdict, RunningVerdict::NotRunning, "{} S4 僵尸锁 PID", profile.client_id);
            assert_eq!(v4.lock_states[0], LockState::StaleOrphanPid { pid: 1002 });

            // S5 PID 复用陈旧锁（锁里 PID 777 活着但是别的程序）→ NotRunning + PidAliveOtherProcess
            let v5 = evaluate_client_signals(
                profile,
                &ClientSignalsInput {
                    all_processes: vec![mk_proc(777, "unrelated_daemon.exe", "other", false)],
                    locks: vec![lock_present("777")],
                    ports: Vec::new(),
                },
                &RunningMatrixPolicy::default(),
            );
            assert_eq!(v5.verdict, RunningVerdict::NotRunning, "{} S5 PID 被无关进程占用不得误判运行", profile.client_id);
            assert_eq!(v5.lock_states[0], LockState::PidAliveOtherProcess { pid: 777 });

            // S6 仅孤儿 Electron 子进程（即使 exe 名完全一样，只要带 --type=renderer/gpu 参数）→ NotRunning
            let v6 = evaluate_client_signals(
                profile,
                &ClientSignalsInput {
                    all_processes: vec![
                        mk_proc(2001, exe, &format!("\"{exe}\" --type=renderer --enable-features=x"), false),
                        mk_proc(2002, exe, &format!("\"{exe}\" --type=gpu-process"), false),
                        mk_proc(2003, exe, "crashpad_handler.exe --monitor-self", false),
                    ],
                    locks: Vec::new(),
                    ports: Vec::new(),
                },
                &RunningMatrixPolicy::default(),
            );
            assert_eq!(v6.verdict, RunningVerdict::NotRunning, "{} S6 孤儿辅助子进程不得判运行", profile.client_id);

            // S7 仅安装/卸载临时进程（同名 exe 但带 --uninstall）→ NotRunning
            let v7 = evaluate_client_signals(
                profile,
                &ClientSignalsInput {
                    all_processes: vec![mk_proc(3001, exe, &format!("{exe} --uninstall --quiet"), false)],
                    locks: Vec::new(),
                    ports: Vec::new(),
                },
                &RunningMatrixPolicy::default(),
            );
            assert_eq!(v7.verdict, RunningVerdict::NotRunning, "{} S7 安装/卸载进程不算运行", profile.client_id);

            // S8 崩溃残留孤儿锁文件（PID 已死不在存活表）→ NotRunning
            let v8 = evaluate_client_signals(
                profile,
                &ClientSignalsInput {
                    all_processes: vec![mk_proc(1, "init", "", false)],
                    locks: vec![lock_present("{\"pid\": 99999}")],
                    ports: Vec::new(),
                },
                &RunningMatrixPolicy::default(),
            );
            assert_eq!(v8.verdict, RunningVerdict::NotRunning, "{} S8 孤儿锁", profile.client_id);
            assert_eq!(v8.lock_states[0], LockState::StaleOrphanPid { pid: 99999 });

            // S9 端口在监听但属于其它服务（返回 nginx 页无期望标记）→ NotRunning + ListeningOtherService
            let v9 = evaluate_client_signals(
                profile,
                &ClientSignalsInput {
                    all_processes: Vec::new(),
                    locks: Vec::new(),
                    ports: vec![PortFingerprintInput {
                        port: 8080, listening: true, http_status: Some(200),
                        server_header: Some("nginx/1.24".into()), body_excerpt: Some("Welcome to nginx".into()), probe_error: None,
                    }],
                },
                &RunningMatrixPolicy::default(),
            );
            assert_eq!(v9.verdict, RunningVerdict::NotRunning, "{} S9 端口被其它服务占用不误报", profile.client_id);
            assert_eq!(v9.port_details[0], PortAssessment::ListeningOtherService { port: 8080 });

            // S10 端口在监听但探测指纹超时/失败（非 HTTP 服务）→ Indeterminate 且 strict_running_bool=false
            let v10 = evaluate_client_signals(
                profile,
                &ClientSignalsInput {
                    all_processes: Vec::new(),
                    locks: Vec::new(),
                    ports: vec![PortFingerprintInput {
                        port: 9999, listening: true, http_status: None,
                        server_header: None, body_excerpt: None, probe_error: Some("read timed out".into()),
                    }],
                },
                &RunningMatrixPolicy::default(),
            );
            assert_eq!(v10.verdict, RunningVerdict::Indeterminate, "{} S10 仅端口监听指纹未知判 Indeterminate", profile.client_id);
            assert!(!v10.strict_running_bool(), "strict_running_bool 绝不能把 Indeterminate 当作运行");
            assert_eq!(v10.user_label, "无法确认，需人工查看");

            // S11a 无进程但端口 + UA 指纹双交叉匹配（默认策略允许本地服务确认）→ Running
            let v11a = evaluate_client_signals(
                profile,
                &ClientSignalsInput {
                    all_processes: vec![mk_proc(5000, exe, &format!("{exe} --type=renderer"), false)],
                    locks: Vec::new(),
                    ports: vec![PortFingerprintInput {
                        port: 23001, listening: true, http_status: Some(200),
                        server_header: Some(format!("{marker}-server/1.0")), body_excerpt: Some(format!("{{\"service\":\"{marker}\"}}")), probe_error: None,
                    }],
                },
                &RunningMatrixPolicy::default(),
            );
            assert_eq!(v11a.verdict, RunningVerdict::Running, "{} S11a 端口+指纹匹配默认策略", profile.client_id);

            // S11b 同样信号在保守策略（allow_port_fingerprint_without_main_process=false）下 → Indeterminate
            let v11b = evaluate_client_signals(
                profile,
                &ClientSignalsInput {
                    all_processes: Vec::new(), locks: Vec::new(),
                    ports: vec![PortFingerprintInput {
                        port: 23001, listening: true, http_status: Some(200),
                        server_header: Some(format!("{marker}-server")), body_excerpt: None, probe_error: None,
                    }],
                },
                &RunningMatrixPolicy { allow_port_fingerprint_without_main_process: false },
            );
            assert_eq!(v11b.verdict, RunningVerdict::Indeterminate, "{} S11b 保守策略下应判 Indeterminate", profile.client_id);
            assert!(!v11b.strict_running_bool());

            // S12 活跃主进程 + 无关服务占端口 + 僵尸残留锁 → 仍 Running
            let v12 = evaluate_client_signals(
                profile,
                &ClientSignalsInput {
                    all_processes: vec![mk_proc(4001, exe, "running", false)],
                    locks: vec![lock_present("40001")], // 已死 PID 的旧锁
                    ports: vec![PortFingerprintInput {
                        port: 8080, listening: true, http_status: Some(404),
                        server_header: Some("OtherServer".into()), body_excerpt: Some("not found".into()), probe_error: None,
                    }],
                },
                &RunningMatrixPolicy::default(),
            );
            assert_eq!(v12.verdict, RunningVerdict::Running, "{} S12 活跃进程优先", profile.client_id);
        }
    }

    #[test]
    fn claude_desktop_orphan_renderer_without_cmdline_uses_parent_alive_crosscheck() {
        let profile = find_client_profile("claude-desktop").unwrap();
        // 模拟 Windows ToolHelp 读不到命令行，但父进程 PID 88888 已死（孤儿 GUI 子进程）→ NotRunning
        let mut orphan_child = mk_proc(12345, "Claude.exe", "", false);
        orphan_child.parent_pid = Some(88888);
        let v = evaluate_client_signals(
            profile,
            &ClientSignalsInput {
                all_processes: vec![mk_proc(1, "explorer.exe", "", false), orphan_child],
                locks: Vec::new(),
                ports: Vec::new(),
            },
            &RunningMatrixPolicy::default(),
        );
        assert_eq!(v.verdict, RunningVerdict::NotRunning);
        assert_eq!(v.excluded_process_counts.get("orphan_gui_child_without_parent"), Some(&1));

        // 同样情况但父进程 PID 555 存活（父进程在主进程树内）→ MainCandidate
        let mut with_parent = mk_proc(12346, "Claude.exe", "", false);
        with_parent.parent_pid = Some(555);
        let v2 = evaluate_client_signals(
            profile,
            &ClientSignalsInput {
                all_processes: vec![mk_proc(555, "explorer.exe", "", false), with_parent],
                locks: Vec::new(),
                ports: Vec::new(),
            },
            &RunningMatrixPolicy::default(),
        );
        assert_eq!(v2.verdict, RunningVerdict::Running);
    }

    #[test]
    fn lock_pid_parser_rejects_invalid_and_accepts_plain_and_json() {
        assert_eq!(parse_lock_pid("12345\n"), Some(12345));
        assert_eq!(parse_lock_pid("{\"pid\": 67890, \"started\": \"x\"}"), Some(67890));
        assert_eq!(parse_lock_pid("0"), None);
        assert_eq!(parse_lock_pid("-12"), None);
        assert_eq!(parse_lock_pid("12.5"), None);
        assert_eq!(parse_lock_pid(""), None);
        assert_eq!(parse_lock_pid("{\"pid\": \"abc\"}"), None);
    }

    #[test]
    fn real_os_snapshot_and_live_pid_reuse_crosscheck_with_our_own_process() {
        let self_pid = std::process::id();
        let procs = collect_local_processes();
        assert!(!procs.is_empty(), "真实 OS 进程快照不应为空（Windows ToolHelp / Linux /proc）");
        let me = procs.iter().find(|p| p.pid == self_pid).expect("快照中必须包含当前测试进程自身 PID");
        assert!(!me.is_zombie && !me.exe_name.is_empty(), "当前进程应非僵尸且有可执行名：{:?}", me);

        // 拿当前真实进程的 PID 作为锁文件 PID 去给 `codex` profile 评估：这个 PID 活着但属于测试进程不是 codex。
        // 只用自身 PID 的子集做 hermetic 隔离评估，结果不依赖机器上是否恰有其它会话的真实 codex 进程在跑。
        let codex = find_client_profile("codex").unwrap();
        let only_me: Vec<ProcessObservation> = procs.iter().filter(|p| p.pid == self_pid).cloned().collect();
        assert_eq!(only_me.len(), 1);
        let v = evaluate_client_signals(
            codex,
            &ClientSignalsInput {
                all_processes: only_me,
                locks: vec![lock_present(&format!("{self_pid}\n"))],
                ports: Vec::new(),
            },
            &RunningMatrixPolicy::default(),
        );
        assert_eq!(v.verdict, RunningVerdict::NotRunning);
        assert_eq!(v.lock_states[0], LockState::PidAliveOtherProcess { pid: self_pid });
        assert!(!v.live_main_pids.contains(&self_pid));
    }

    #[test]
    fn real_loopback_fingerprint_probe_feeds_matrix_end_to_end() {
        use std::io::{Read as _, Write as _};
        // 1. 一个真实在监听且返回匹配指纹的服务
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                let mut b = [0u8; 256];
                let _ = s.read(&mut b);
                let body = "{\"service\":\"codex-local\"}";
                let resp = format!("HTTP/1.1 200 OK\r\nServer: codex-local-service\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
                let _ = s.write_all(resp.as_bytes());
            }
        });
        let pf = probe_loopback_port_fingerprint(port, Duration::from_secs(2));
        handle.join().unwrap();
        assert!(pf.listening);
        assert_eq!(pf.http_status, Some(200));

        let codex = find_client_profile("codex").unwrap();
        let v = evaluate_client_signals(
            codex,
            &ClientSignalsInput { all_processes: Vec::new(), locks: Vec::new(), ports: vec![pf] },
            &RunningMatrixPolicy::default(),
        );
        assert_eq!(v.verdict, RunningVerdict::Running);

        // 2. 关掉 listener 后同端口立即探测 → Closed
        let closed_port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let p = l.local_addr().unwrap().port();
            drop(l);
            p
        };
        let pf_closed = probe_loopback_port_fingerprint(closed_port, Duration::from_millis(300));
        assert!(!pf_closed.listening);
        assert_eq!(classify_port_input(&pf_closed, codex), PortAssessment::Closed { port: closed_port });
    }
}
