//! Magpie `internal/redact` 脱敏引擎的 Rust 移植（核心语义 1:1）：
//!
//! - 占位符 `{{KIND_xxxxxxxx}}`：HMAC-SHA256(key, kind || 0x00 || value) 前 5 字节
//!   的 RFC4648 base32（去填充、小写，8 字符）；同值同 kind 得到同一占位符；
//! - 反向映射只保存在进程内存（LRU 上限 200,000），密钥可落盘到 `redact.key` 以跨重启回填；
//! - 内置规则覆盖 Magpie 的密钥 / 凭据 / 个人信息规则（API Key、私钥、JWT、GitHub / AWS /
//!   Google / Slack / Stripe / Cloudflare 等 token、URL 密码、secret 赋值、Authorization /
//!   Cookie 头、邮箱、手机号、身份证（校验位）、银行卡（Luhn）、SSN、护照、IBAN、MAC、
//!   生日、序列号、统一社会信用代码、公网 IP、钱包 / 助记词前缀等）；
//!   并已对齐 gitleaks 高频规则族（阿里云 `LTAI` / 腾讯云 `AKID` / GitLab runner / Shopify /
//!   Google OAuth `GOCSPX-` / Linear / Postman / Figma / Notion / Replicate / Perplexity /
//!   Mailgun / Twilio `SK…` / Telegram Bot / Discord Bot / Slack 与 Discord Webhook /
//!   AWS Secret Access Key 上下文形态）；gitleaks 的熵检测类通用规则**不引入**
//!   （只按显式前缀与上下文匹配，避免把随机串误判为凭据）；
//! - 支持 用户自定义规则（正则 / 字面量）、自定义词、allow 通配白名单、warn / block / mask 动作；
//! - `Preview` 不写入反向映射；`Scrub` 把秘密永久替换为 `[REDACTED:KIND]`，不生成占位符；
//! - `Restore` / `RestoreWriter` 支持跨 chunk（流式 / 工具参数）回填。

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub const MAX_VALUES: usize = 200_000;

/// 脱敏动作：与 Magpie `Options.Actions` / `Warn` / `Block` 对应。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    #[default]
    Mask,
    Warn,
    Block,
}

impl Action {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "mask" => Some(Action::Mask),
            "warn" => Some(Action::Warn),
            "block" => Some(Action::Block),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Action::Mask => "mask",
            Action::Warn => "warn",
            Action::Block => "block",
        }
    }
}

/// 一条用户自定义规则（对应 Magpie `redact.Rule`：Kind + Regex/Prefix；这里额外允许
/// 控制面使用的字面量 pattern 与规则级动作）。
#[derive(Debug, Clone, Default)]
pub struct CustomRule {
    pub kind: String,
    /// 正则（Rust regex 语法，与 RE2 同源；有捕获组 1 时优先取 group 1）。
    pub regex: String,
    /// 字面量（控制面 `maskCustom[].pattern` 语义：按普通文本匹配，不是正则）。
    pub literal: Option<String>,
    /// 仅支持规则级 `Block`（与前端预览一致：规则级 block 优先，其余合并全局 maskMode）。
    pub mode: Option<Action>,
}

/// Magpie `redact.Options` 的 Rust 对应物。
#[derive(Debug, Clone, Default)]
pub struct MaskOptions {
    pub secrets: bool,
    pub personal: bool,
    /// JSON 字段名上下文（用于 Magpie `phoneAt` / `orderIDAt` 的“订单号/ID 不误判为手机/卡号”判断）。
    pub field_name: Option<String>,
    /// 分类开关覆盖（ssn / passport / iban / birthday / mac / serial / uscc / home /
    /// userhost / ip / bucket）；未指定时沿用 Magpie 默认（ssn/passport/iban/birthday/mac/serial 开）。
    pub categories: HashMap<String, bool>,
    pub words: Vec<String>,
    pub words_any_case: bool,
    pub words_whole: bool,
    pub rules: Vec<CustomRule>,
    pub allow: Vec<String>,
    /// Magpie `Options.Shape`：密钥类敏感值替换为同形状伪键（HMAC 派生、可回填），
    /// 而不是 `{{KIND_xxx}}` 占位符；USERNAME / IP 的 stand-in 与开关无关、始终生效。
    pub shape: bool,
    /// Magpie `Options.Model`：启用本地小模型（AstrLink Guard）补充规则找不到的
    /// PII（姓名/地址/密码等）；模型未安装时会按固定 revision 自动下载，
    /// 下载/加载失败则退回仅规则脱敏。
    pub local_model: bool,
    /// Magpie `Options.Route`：厂商路由。allowkept 记忆按 route 隔离——同一文本在
    /// 路由 A 已遮罩过的值，加入 allow 后在路由 A 仍保持遮罩；路由 B / 新文本放行。
    /// 空串表示未发送到具体厂商（不记忆）。
    pub route: String,
    pub action: Action,
}

impl MaskOptions {
    pub fn mask_mode(action: Action) -> Self {
        Self {
            secrets: true,
            personal: true,
            action,
            ..Default::default()
        }
    }

    fn category_on(&self, id: &str) -> bool {
        if let Some(v) = self.categories.get(id) {
            return *v;
        }
        matches!(id, "ssn" | "passport" | "iban" | "birthday" | "mac" | "serial")
    }
}

/// 一次命中的元数据。与 Magpie `Hit` 一致：**绝不包含原值**。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hit {
    pub kind: String,
    pub by: String,
    pub placeholder: String,
    /// `""`（mask）/ `"warn"` / `"block"`。
    pub action: String,
    /// 首字符或短前缀提示，便于 UI 展示。
    pub head: String,
    pub len: usize,
}

/// 文本脱敏结果。
#[derive(Debug, Clone, Default)]
pub struct MaskResult {
    pub text: String,
    pub hits: Vec<Hit>,
}

impl MaskResult {
    pub fn blocked(&self) -> bool {
        self.hits.iter().any(|h| h.action == "block")
    }
}

/* ── 占位符密钥与反向映射表 ─────────────────────────────────────────── */

#[derive(Default)]
struct Store {
    key: Option<[u8; 32]>,
    key_path: Option<PathBuf>,
    values: HashMap<String, StoredValue>,
    clock: u64,
}

struct StoredValue {
    value: String,
    last_used: u64,
    /// Some 时该值是以伪形 / stand-in 形式发给上游的（需要按普通文本扫描回填）。
    shape: Option<ShapeInfo>,
}

#[derive(Clone)]
struct ShapeInfo {
    kind: String,
    /// USERNAME / IP 的 stand-in 允许大小写不敏感回填；密钥伪形必须原样匹配。
    fold: bool,
}

static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
static KEY_PATH: RwLock<Option<PathBuf>> = RwLock::new(None);

fn store() -> &'static Mutex<Store> {
    STORE.get_or_init(|| Mutex::new(Store::default()))
}

fn lock_store() -> std::sync::MutexGuard<'static, Store> {
    store().lock().unwrap_or_else(|e| e.into_inner())
}

/// 指定占位符密钥落盘路径（`redact.key`，32 字节）；必须在首次脱敏前调用。
/// 空路径恢复为纯内存密钥（与 Magpie `SetKeyPath` 一致）。
pub fn set_key_path(path: Option<PathBuf>) {
    let mut guard = KEY_PATH.write().unwrap_or_else(|e| e.into_inner());
    *guard = path.filter(|p| !p.as_os_str().is_empty());
    let mut s = lock_store();
    if s.key.is_none() {
        s.key_path = guard.clone();
    }
}

fn ensure_key(s: &mut Store) -> [u8; 32] {
    if let Some(key) = s.key {
        return key;
    }
    let path = s
        .key_path
        .clone()
        .or_else(|| KEY_PATH.read().unwrap_or_else(|e| e.into_inner()).clone());
    if let Some(path) = path {
        if let Ok(bytes) = std::fs::read(&path) {
            if bytes.len() >= 32 {
                let mut key = [0u8; 32];
                key.copy_from_slice(&bytes[..32]);
                s.key = Some(key);
                return key;
            }
        }
        let key = random_key();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::write(&path, key).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
            }
        }
        s.key = Some(key);
        return key;
    }
    let key = random_key();
    s.key = Some(key);
    key
}

fn random_key() -> [u8; 32] {
    let mut key = [0u8; 32];
    key[..16].copy_from_slice(Uuid::new_v4().as_bytes());
    key[16..].copy_from_slice(Uuid::new_v4().as_bytes());
    key
}

/// 清空反向映射（测试用；密钥保持不变，已发出的占位符仍按同值生成）。
pub fn clear_values() {
    let mut s = lock_store();
    s.values.clear();
    s.clock = 0;
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut normalized = [0u8; BLOCK];
    if key.len() > BLOCK {
        let digest = Sha256::digest(key);
        normalized[..32].copy_from_slice(&digest);
    } else {
        normalized[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0u8; BLOCK];
    let mut opad = [0u8; BLOCK];
    for i in 0..BLOCK {
        ipad[i] = normalized[i] ^ 0x36;
        opad[i] = normalized[i] ^ 0x5c;
    }
    let inner = Sha256::new().chain_update(ipad).chain_update(data).finalize();
    let outer = Sha256::new().chain_update(opad).chain_update(inner).finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&outer);
    out
}

fn base32_lower_8(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut out = String::with_capacity(8);
    let mut buffer: u32 = 0;
    let mut bits = 0u32;
    for &b in bytes {
        buffer = (buffer << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[((buffer >> bits) & 0x1f) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(ALPHABET[((buffer << (5 - bits)) & 0x1f) as usize] as char);
    }
    out
}

/// 占位符标签：`{{KIND_xxxxxxxx}}`（不记忆原值；Warn / Preview 使用）。
pub fn tag(kind: &str, value: &str) -> String {
    let key = {
        let mut s = lock_store();
        ensure_key(&mut s)
    };
    let mut data = Vec::with_capacity(kind.len() + 1 + value.len());
    data.extend_from_slice(kind.as_bytes());
    data.push(0);
    data.extend_from_slice(value.as_bytes());
    let mac = hmac_sha256(&key, &data);
    let hash = base32_lower_8(&mac[..5]);
    format!("{{{{{kind}_{hash}}}}}")
}

fn placeholder_and_remember(kind: &str, value: &str) -> String {
    let p = tag(kind, value);
    let mut s = lock_store();
    if !s.values.contains_key(&p) {
        if s.values.len() >= MAX_VALUES {
            make_room(&mut s);
        }
        s.clock += 1;
        let clock = s.clock;
        s.values.insert(
            p.clone(),
            StoredValue {
                value: value.to_string(),
                last_used: clock,
                shape: None,
            },
        );
    } else {
        s.clock += 1;
        let clock = s.clock;
        if let Some(entry) = s.values.get_mut(&p) {
            entry.last_used = clock;
        }
    }
    p
}

fn current_key() -> [u8; 32] {
    let mut s = lock_store();
    ensure_key(&mut s)
}

fn split_name(v: &str) -> (&str, &str) {
    static NAMED_VALUE: OnceLock<Regex> = OnceLock::new();
    let re = NAMED_VALUE.get_or_init(|| {
        Regex::new(r"^[A-Za-z_][A-Za-z0-9_.-]*[ \t]*[=:][ \t]*").unwrap()
    });
    if let Some(m) = re.find(v) {
        (&v[..m.end()], &v[m.end()..])
    } else {
        ("", v)
    }
}

fn is_personal_shape_kind(kind: &str) -> bool {
    matches!(
        kind,
        "EMAIL"
            | "PHONE"
            | "ID_CARD"
            | "BANK_CARD"
            | "SSN"
            | "PASSPORT"
            | "IBAN"
            | "BIRTHDAY"
            | "MAC"
            | "SERIAL"
            | "USCC"
            | "USERNAME"
            | "HOSTNAME"
            | "IP"
            | "BUCKET"
            | "TERM"
    )
}

fn shape_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.')
}

fn key_head(v: &str) -> &str {
    const KEY_PREFIXES: &[&str] = &[
        "sk-ant-api03-",
        "sk-ant-oat01-",
        "sk-ant-admin01-",
        "sk-proj-",
        "sk-svcacct-",
        "sk-or-v1-",
        "github_pat_",
    ];
    for p in KEY_PREFIXES {
        if v.starts_with(p) {
            return &v[..p.len()];
        }
    }
    if v.starts_with("AKIA") || v.starts_with("ASIA") {
        return &v[..4];
    }
    let bytes = v.as_bytes();
    for i in 0..bytes.len().min(5) {
        let c = bytes[i];
        if c == b'-' || c == b'_' {
            if i > 0 {
                return &v[..i + 1];
            }
            break;
        }
        if !c.is_ascii_alphabetic() {
            break;
        }
    }
    ""
}

/// Magpie `shapeOf`：把密钥形值变成同前缀 / 同长度 / 同字符类别的伪键（HMAC 确定性）。
fn shape_of(kind: &str, v: &str) -> Option<String> {
    if is_personal_shape_kind(kind) || v.len() < 8 {
        return None;
    }
    let head = key_head(v);
    if head.is_empty() && !v.bytes().any(|c| c.is_ascii_digit()) {
        return None;
    }
    if !v.bytes().all(shape_byte) {
        return None;
    }
    let rest = &v[head.len()..];
    let mut hex_lower = true;
    let mut hex_upper = true;
    for c in rest.bytes() {
        match c {
            b'0'..=b'9' | b'-' | b'_' | b'.' => {}
            b'a'..=b'f' => hex_upper = false,
            b'A'..=b'F' => hex_lower = false,
            _ => {
                hex_lower = false;
                hex_upper = false;
            }
        }
    }
    let key = current_key();
    let mut msg = Vec::with_capacity(6 + kind.len() + 1 + v.len());
    msg.extend_from_slice(b"shape\0");
    msg.extend_from_slice(kind.as_bytes());
    msg.push(0);
    msg.extend_from_slice(v.as_bytes());
    let seed = hmac_sha256(&key, &msg);
    let mut stream: Vec<u8> = Vec::new();
    let mut counter: u64 = 0;
    let mut next = |k: usize| -> u8 {
        if stream.is_empty() {
            let block = hmac_sha256(&seed, &counter.to_be_bytes());
            stream = block.to_vec();
            counter += 1;
        }
        let b = stream.remove(0);
        b % (k as u8)
    };
    const UPPER: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    const LOWER: &[u8] = b"abcdefghijklmnopqrstuvwxyz";
    const DIGIT: &[u8] = b"0123456789";
    let mut out: Vec<u8> = head.as_bytes().to_vec();
    let mut made = 0usize;
    for c in rest.bytes() {
        let set: &[u8] = if matches!(c, b'-' | b'_' | b'.') {
            &[]
        } else if hex_lower {
            b"0123456789abcdef"
        } else if hex_upper {
            b"0123456789ABCDEF"
        } else if c.is_ascii_uppercase() {
            UPPER
        } else if c.is_ascii_lowercase() {
            LOWER
        } else {
            DIGIT
        };
        if set.is_empty() {
            out.push(c);
            continue;
        }
        made += 1;
        out.push(set[next(set.len()) as usize]);
    }
    if made < 6 {
        return None;
    }
    let f = String::from_utf8(out).ok()?;
    if f == v {
        None
    } else {
        Some(f)
    }
}

/// Magpie `standInOf`：USERNAME 的 8 位小写字母化名（默认始终启用）。
fn standin_username(v: &str) -> String {
    let key = current_key();
    let mut msg = b"user\0".to_vec();
    msg.extend_from_slice(v.as_bytes());
    let sum = hmac_sha256(&key, &msg);
    let mut out = String::with_capacity(8);
    for b in sum.iter().take(8) {
        out.push((b'a' + (b % 26)) as char);
    }
    out
}

/// Magpie `ipStandIns`：公网 IP 的 `public-ip-` + 8 位小写字母化名候选（最多 8 个）。
fn ip_standin_candidates(v: &str) -> Option<Vec<String>> {
    let ip: std::net::IpAddr = v.parse().ok()?;
    let canonical = match ip {
        std::net::IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map(|v4| v4.to_string())
            .unwrap_or_else(|| v6.to_string()),
        std::net::IpAddr::V4(v4) => v4.to_string(),
    };
    let key = current_key();
    let mut out = Vec::with_capacity(8);
    for i in 0u64..8 {
        let mut msg = b"ip\0".to_vec();
        msg.extend_from_slice(canonical.as_bytes());
        msg.extend_from_slice(&i.to_be_bytes());
        let sum = hmac_sha256(&key, &msg);
        let mut cand = String::from("public-ip-");
        for b in sum.iter().take(8) {
            cand.push((b'a' + (b % 26)) as char);
        }
        out.push(cand);
    }
    Some(out)
}

/// 记住伪形 token -> 原值；若 token 已属于别的原值则拒绝（占位符兜底）。
fn remember_shape(token: &str, value: &str, kind: &str, fold: bool) -> bool {
    let mut s = lock_store();
    if let Some(existing) = s.values.get(token) {
        if existing.shape.is_some() && existing.value == value {
            s.clock += 1;
            let clock = s.clock;
            if let Some(entry) = s.values.get_mut(token) {
                entry.last_used = clock;
            }
            return true;
        }
        return false;
    }
    if s.values.len() >= MAX_VALUES {
        make_room(&mut s);
    }
    s.clock += 1;
    let clock = s.clock;
    s.values.insert(
        token.to_string(),
        StoredValue {
            value: value.to_string(),
            last_used: clock,
            shape: Some(ShapeInfo {
                kind: kind.to_string(),
                fold,
            }),
        },
    );
    true
}

#[allow(clippy::doc_lazy_continuation)]
fn remember_ip_standin(value: &str) -> Option<String> {
    let candidates = ip_standin_candidates(value)?;
    let mut s = lock_store();
    let mut free: Option<String> = None;
    for cand in &candidates {
        match s.values.get(cand) {
            Some(existing) if existing.shape.is_some() && existing.value == value => {
                s.clock += 1;
                let clock = s.clock;
                if let Some(entry) = s.values.get_mut(cand) {
                    entry.last_used = clock;
                }
                return Some(cand.clone());
            }
            Some(_) => continue,
            None => {
                if free.is_none() {
                    free = Some(cand.clone());
                }
            }
        }
    }
    let token = free?;
    if s.values.len() >= MAX_VALUES {
        make_room(&mut s);
    }
    s.clock += 1;
    let clock = s.clock;
    s.values.insert(
        token.clone(),
        StoredValue {
            value: value.to_string(),
            last_used: clock,
            shape: Some(ShapeInfo {
                kind: "IP".to_string(),
                fold: true,
            }),
        },
    );
    Some(token)
}

/// 按 Magpie `put()` 语义生成实际发给上游的 token：
/// - USERNAME -> 8 位小写化名；IP -> `public-ip-` 化名（可回填，默认即生效）；
/// - `opts.shape` 且非个人信息类秘密 -> 同形状伪键；其余 -> `{{KIND_xxx}}`。
/// `remember=false`（Preview）不写入反向映射；`PutMode::Scrub` 不走这里。
#[allow(clippy::doc_lazy_continuation)]
fn put_value(kind: &str, value: &str, opts: &MaskOptions, remember: bool) -> String {
    if remember {
        if kind == "USERNAME" {
            let f = standin_username(value);
            if f != value && remember_shape(&f, value, "USERNAME", true) {
                return f;
            }
            return placeholder_and_remember(kind, value);
        }
        if kind == "IP" {
            if let Some(f) = remember_ip_standin(value) {
                return f;
            }
            return placeholder_and_remember(kind, value);
        }
        if opts.shape {
            let (name, k) = split_name(value);
            if let Some(f) = shape_of(kind, k) {
                let token = format!("{name}{f}");
                if token != value && remember_shape(&token, value, kind, false) {
                    return token;
                }
            }
        }
        return placeholder_and_remember(kind, value);
    }
    if kind == "USERNAME" {
        let f = standin_username(value);
        if f != value {
            return f;
        }
    }
    if kind == "IP" {
        if let Some(cands) = ip_standin_candidates(value) {
            if let Some(first) = cands.into_iter().next() {
                return first;
            }
        }
    }
    if opts.shape {
        let (name, k) = split_name(value);
        if let Some(f) = shape_of(kind, k) {
            return format!("{name}{f}");
        }
    }
    tag(kind, value)
}

/// 生成占位符并记住原值（供 JSON 命名字段脱敏复用）。
pub(crate) fn placeholder_remember(kind: &str, value: &str) -> String {
    placeholder_and_remember(kind, value)
}

fn touch_placeholder(p: &str) {
    let mut s = lock_store();
    s.clock += 1;
    let clock = s.clock;
    if let Some(entry) = s.values.get_mut(p) {
        entry.last_used = clock;
    }
}

fn make_room(s: &mut Store) {
    let mut keys: Vec<(String, u64)> = s
        .values
        .iter()
        .map(|(k, v)| (k.clone(), v.last_used))
        .collect();
    keys.sort_by_key(|(_, used)| *used);
    for (k, _) in keys.into_iter().take(s.values.len() / 2) {
        s.values.remove(&k);
    }
}

/// Magpie `Value(p)`：取占位符背后的原值（进程内记忆）。
pub fn value_of(placeholder: &str) -> Option<String> {
    let s = lock_store();
    s.values.get(placeholder).map(|v| v.value.clone())
}

/// 占位符语法校验：`{{KIND_xxxxxxxx}}`。
fn is_placeholder_syntax(s: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\{\{[A-Z][A-Z0-9_]{0,23}_[a-z2-7]{8}\}\}$").unwrap())
        .is_match(s)
}

fn lookup_placeholder(p: &str) -> Option<String> {
    // 先取原值，再刷新 LRU；锁不可重入，分两次取。
    let value = {
        let s = lock_store();
        s.values.get(p).map(|v| v.value.clone())
    };
    if value.is_some() {
        touch_placeholder(p);
    }
    value
}

/// Magpie `HasPlaceholder(s)`：文本中是否含已知占位符。
pub fn has_placeholder(s: &str) -> bool {
    let mut rest = s;
    while let Some(start) = rest.find("{{") {
        let tail = &rest[start..];
        if let Some(end) = tail.find("}}") {
            let cand = &tail[..end + 2];
            if is_placeholder_syntax(cand) && lookup_placeholder(cand).is_some() {
                return true;
            }
            rest = &tail[end + 2..];
        } else {
            break;
        }
    }
    false
}

/// Magpie `Preview(s, o)`：只展示替换效果，不记忆原值。
pub fn preview(text: &str, opts: &MaskOptions) -> String {
    mask_core(text, opts, PutMode::Tag).text
}

/// Magpie `cleanmemo.go`：标准配置下无命中的长文本做两代记忆化，后续轮次重复扫描整段
/// （典型是长对话里未改动的历史消息）可直接短路返回原文。只缓存「零命中且零改写」结果，
/// 且只在默认规则集下启用（自定义规则 / 词表 / shape / allow / 字段上下文都不走缓存）。
const CLEAN_MEMO_MIN: usize = 1024;
const CLEAN_MEMO_ENTRIES: usize = 1 << 15;

#[derive(Default)]
struct CleanMemo {
    cur: HashSet<[u8; 32]>,
    old: HashSet<[u8; 32]>,
}

static CLEAN_MEMO: OnceLock<Mutex<CleanMemo>> = OnceLock::new();

fn clean_memo_eligible(opts: &MaskOptions) -> bool {
    opts.secrets
        && opts.personal
        && opts.action == Action::Mask
        && opts.rules.is_empty()
        && opts.words.is_empty()
        && !opts.shape
        && !opts.local_model
        && opts.field_name.is_none()
        && opts.allow.is_empty()
        && opts.categories.is_empty()
}

fn clean_memo_has(digest: &[u8; 32]) -> bool {
    let state = CLEAN_MEMO
        .get_or_init(|| Mutex::new(CleanMemo::default()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    state.cur.contains(digest) || state.old.contains(digest)
}

fn clean_memo_add(digest: [u8; 32]) {
    let mut state = CLEAN_MEMO
        .get_or_init(|| Mutex::new(CleanMemo::default()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if state.cur.len() >= CLEAN_MEMO_ENTRIES {
        state.old = std::mem::take(&mut state.cur);
    }
    state.cur.insert(digest);
}

/// 测试 / 诊断用：清空 clean memo。
pub fn reset_clean_memo() {
    let mut state = CLEAN_MEMO
        .get_or_init(|| Mutex::new(CleanMemo::default()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    state.cur.clear();
    state.old.clear();
}

/// Magpie `Mask(s, o)`：返回脱敏文本与命中元数据（hit 不含原值）。
pub fn mask(text: &str, opts: &MaskOptions) -> MaskResult {
    let memo_key = if text.len() >= CLEAN_MEMO_MIN && clean_memo_eligible(opts) {
        Some(<[u8; 32]>::from(Sha256::digest(text.as_bytes())))
    } else {
        None
    };
    if let Some(key) = &memo_key {
        if clean_memo_has(key) {
            return MaskResult {
                text: text.to_string(),
                hits: Vec::new(),
            };
        }
    }
    let result = mask_core(text, opts, PutMode::Remember);
    if let Some(key) = memo_key {
        // 只有确实零命中且文本未被改写才进 clean memo；含允许名单时不会进入（eligible 已排除）。
        if result.hits.is_empty() && result.text == text {
            clean_memo_add(key);
        }
    }
    result
}

/// Magpie `Restore(s)`：把已知占位符回填为原值；未知占位符保持原样。
pub fn restore(text: &str) -> String {
    let mut writer = RestoreWriter::default();
    let mut out = writer.write(text);
    out.push_str(&writer.flush());
    out
}

/// 跨 chunk 回填器（对应 Magpie `redact.Writer`）：占位符与伪形 / stand-in 都可被拆到多个
/// delta 中，跨 chunk 缓冲到足够判定为止。
#[derive(Debug, Default, Clone)]
pub struct RestoreWriter {
    pending: String,
}

#[derive(Clone)]
struct ShapeToken {
    token: String,
    lower: String,
    value: String,
    fold: bool,
    is_ip: bool,
}

fn shape_tokens() -> Vec<ShapeToken> {
    let s = lock_store();
    s.values
        .iter()
        .filter_map(|(token, entry)| {
            let info = entry.shape.as_ref()?;
            Some(ShapeToken {
                token: token.clone(),
                lower: token.to_ascii_lowercase(),
                value: entry.value.clone(),
                fold: info.fold,
                is_ip: info.kind == "IP",
            })
        })
        .collect()
}

fn name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

/// IP stand-in 只在作为完整主机名时回填（Magpie `wholeAddr`）。
fn whole_address(s: &str, a: usize, z: usize) -> bool {
    let bytes = s.as_bytes();
    !((a > 0 && (name_byte(bytes[a - 1]) || bytes[a - 1] == b'.'))
        || (z < bytes.len() && name_byte(bytes[z]))
        || (z + 1 < bytes.len() && bytes[z] == b'.' && name_byte(bytes[z + 1])))
}

fn find_shape_match(text: &str, tokens: &[ShapeToken]) -> Option<(usize, usize, String)> {
    if tokens.is_empty() {
        return None;
    }
    let need_lower = tokens.iter().any(|t| t.fold);
    let lower_text = if need_lower {
        text.to_ascii_lowercase()
    } else {
        String::new()
    };
    let mut best: Option<(usize, usize, String)> = None;
    for t in tokens {
        let (hay, needle) = if t.fold {
            (lower_text.as_str(), t.lower.as_str())
        } else {
            (text, t.token.as_str())
        };
        let mut from = 0usize;
        while from <= hay.len() {
            let Some(rel) = hay[from..].find(needle) else { break };
            let pos = from + rel;
            let end = pos + t.token.len();
            from = pos + 1;
            if !text.is_char_boundary(pos) || !text.is_char_boundary(end) {
                continue;
            }
            if t.is_ip && !whole_address(text, pos, end) {
                continue;
            }
            let better = match &best {
                None => true,
                Some((bs, be, _)) => pos < *bs || (pos == *bs && end > *be),
            };
            if better {
                best = Some((pos, end, t.value.clone()));
            }
            break;
        }
    }
    best
}

/// 文本末尾可能是某个伪形 token 开头的最早字节位置（用于跨 chunk 缓冲）。
fn partial_shape_start(text: &str, tokens: &[ShapeToken]) -> Option<usize> {
    let bytes = text.as_bytes();
    let lower_text = if tokens.iter().any(|t| t.fold) {
        text.to_ascii_lowercase()
    } else {
        String::new()
    };
    let lower_bytes = lower_text.as_bytes();
    let mut best: Option<usize> = None;
    for t in tokens {
        let needle = if t.fold {
            t.lower.as_bytes()
        } else {
            t.token.as_bytes()
        };
        let max_k = needle.len().saturating_sub(1).min(bytes.len());
        for k in (1..=max_k).rev() {
            let start = bytes.len() - k;
            if !text.is_char_boundary(start) {
                continue;
            }
            let hay = if t.fold {
                &lower_bytes[start..]
            } else {
                &bytes[start..]
            };
            if hay == &needle[..k] {
                if best.is_none_or(|b| start < b) {
                    best = Some(start);
                }
                break;
            }
        }
    }
    best
}

#[allow(clippy::question_mark)]
fn next_placeholder_match(text: &str) -> Option<(usize, usize, String)> {
    let mut from = 0usize;
    while from + 1 < text.len() {
        let rel = text[from..].find("{{")?;
        let start = from + rel;
        let tail = &text[start..];
        let Some(rel_end) = tail.find("}}") else {
            return None;
        };
        let end = start + rel_end + 2;
        let cand = &text[start..end];
        if is_placeholder_syntax(cand) {
            if let Some(val) = lookup_placeholder(cand) {
                return Some((start, end, val));
            }
        }
        from = start + 1;
    }
    None
}

fn partial_placeholder_start(text: &str) -> Option<usize> {
    let mut best: Option<usize> = None;
    if text.ends_with('{') {
        best = Some(text.len() - 1);
    }
    if let Some(pos) = text.rfind("{{") {
        let tail = &text[pos..];
        if !tail.contains("}}") && tail.len() <= 48 {
            best = Some(best.map_or(pos, |b| b.min(pos)));
        }
    }
    best
}

impl RestoreWriter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn write(&mut self, chunk: &str) -> String {
        if chunk.is_empty() {
            return String::new();
        }
        self.pending.push_str(chunk);
        let shapes = shape_tokens();
        let mut out = String::new();
        loop {
            let ph = next_placeholder_match(&self.pending);
            let sh = find_shape_match(&self.pending, &shapes);
            let chosen = match (ph, sh) {
                (Some(a), Some(b)) => {
                    if a.0 <= b.0 {
                        Some(a)
                    } else {
                        Some(b)
                    }
                }
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            };
            if let Some((start, end, replacement)) = chosen {
                out.push_str(&self.pending[..start]);
                out.push_str(&replacement);
                self.pending.drain(..end);
                continue;
            }
            let len = self.pending.len();
            let mut keep_start = len;
            if let Some(s) = partial_placeholder_start(&self.pending) {
                keep_start = keep_start.min(s);
            }
            if let Some(s) = partial_shape_start(&self.pending, &shapes) {
                keep_start = keep_start.min(s);
            }
            if keep_start >= len {
                out.push_str(&self.pending);
                self.pending.clear();
            } else {
                out.push_str(&self.pending[..keep_start]);
                self.pending.drain(..keep_start);
            }
            break;
        }
        out
    }

    pub fn flush(&mut self) -> String {
        std::mem::take(&mut self.pending)
    }

    pub fn pending(&self) -> &str {
        &self.pending
    }
}

/* ── 规则表 ─────────────────────────────────────────────────────────── */

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Category {
    Secret,
    Personal,
    Ssn,
    Passport,
    Iban,
    Birthday,
    Mac,
    Serial,
    Uscc,
    Home,
    Userhost,
    Ip,
    Bucket,
    Crypto,
}

type Validator = fn(&str) -> bool;

struct BuiltinRule {
    kind: &'static str,
    re: Regex,
    category: Category,
    /// 紧邻这些字符时视为更长 token 的一部分（Magpie `bound`）。
    bound: &'static str,
    validator: Option<Validator>,
    markers: &'static [&'static str],
}

static RULES: OnceLock<Vec<BuiltinRule>> = OnceLock::new();

fn rule(
    kind: &'static str,
    pattern: &str,
    category: Category,
    bound: &'static str,
    validator: Option<Validator>,
    markers: &'static [&'static str],
) -> BuiltinRule {
    BuiltinRule {
        kind,
        re: Regex::new(pattern).unwrap_or_else(|e| panic!("builtin privacy regex {kind}: {e}")),
        category,
        bound,
        validator,
        markers,
    }
}

fn builtin_rules() -> &'static [BuiltinRule] {
    RULES.get_or_init(|| {
        vec![
            rule(
                "PRIVATE_KEY",
                r"-----BEGIN (?:[A-Z0-9]+ )*PRIVATE KEY(?: BLOCK)?-----[\s\S]+?-----END (?:[A-Z0-9]+ )*PRIVATE KEY(?: BLOCK)?-----",
                Category::Secret,
                "",
                None,
                &["PRIVATE KEY"],
            ),
            rule(
                "API_KEY",
                r"sk-(?:ant-|proj-|or-|svcacct-|admin-)?[A-Za-z0-9_-]{20,}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                Some(not_a_slug),
                &["sk-"],
            ),
            rule(
                "API_KEY",
                r"[a-z]{2,4}_sk_[A-Za-z0-9_-]{20,}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["_sk_"],
            ),
            rule(
                "API_KEY",
                r"ark-[A-Za-z0-9][A-Za-z0-9_-]{15,}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["ark-"],
            ),
            rule(
                "API_KEY",
                r"(?:gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{40,}|glpat-[A-Za-z0-9_-]{20,})",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["gh", "github_pat_", "glpat-"],
            ),
            rule(
                "API_KEY",
                r"AIza[0-9A-Za-z_-]{35}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["AIza"],
            ),
            rule(
                "TOKEN",
                r"ya29\.[A-Za-z0-9_.-]{19,}[A-Za-z0-9_-]",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["ya29."],
            ),
            rule(
                "TOKEN",
                r"ao[ar]A{4}[A-Za-z0-9_-]{40,}(?::[A-Za-z0-9+/=]{20,})?",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["aoaAAAA", "aorAAAA"],
            ),
            rule(
                "API_KEY",
                r"xox[abposr]-[0-9A-Za-z-]{10,}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["xox"],
            ),
            rule(
                "API_KEY",
                r"(?:sk|rk)_live_[0-9A-Za-z]{20,}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["_live_"],
            ),
            rule(
                "API_KEY",
                r"(?:AKIA|ASIA)[0-9A-Z]{16}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789",
                None,
                &["AKIA", "ASIA"],
            ),
            rule(
                "API_KEY",
                r"(?:hf_[A-Za-z0-9]{30,}|gsk_[A-Za-z0-9]{40,}|xai-[A-Za-z0-9]{40,}|npm_[A-Za-z0-9]{36}|pypi-[A-Za-z0-9_-]{50,}|dop_v1_[a-f0-9]{64}|SG\.[A-Za-z0-9_-]{22}\.[A-Za-z0-9_-]{43})",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["hf_", "gsk_", "xai-", "npm_", "pypi-", "dop_v1_", "SG."],
            ),
            rule(
                "API_KEY",
                r"cf(?:ut|at|k|oat)_[A-Za-z0-9_-]{40,}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["cfut_", "cfat_", "cfk_", "cfoat_"],
            ),
            // B10 · gitleaks 高频规则族对齐：国内云 AccessKey / 研发与协作工具 / IM 机器人 / Webhook。
            rule(
                "API_KEY",
                r"LTAI[A-Za-z0-9]{12,20}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["LTAI"],
            ),
            rule(
                "API_KEY",
                r"AKID[A-Za-z0-9]{13,40}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["AKID"],
            ),
            rule(
                "API_KEY",
                r"gl(?:rt|dt|ptt)-[A-Za-z0-9_-]{20,}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["glrt-", "gldt-", "glptt-"],
            ),
            rule(
                "API_KEY",
                r"shp(?:at|ca|pa|ss)_[A-Fa-f0-9]{32}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["shpat_", "shpca_", "shppa_", "shpss_"],
            ),
            rule(
                "API_KEY",
                r"GOCSPX-[A-Za-z0-9_-]{28}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["GOCSPX-"],
            ),
            rule(
                "API_KEY",
                r"lin_api_[A-Za-z0-9]{40}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["lin_api_"],
            ),
            rule(
                "API_KEY",
                r"PMAK-[A-Fa-f0-9]{24}-[A-Fa-f0-9]{34}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["PMAK-"],
            ),
            rule(
                "API_KEY",
                r"figd_[A-Za-z0-9_-]{40,}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["figd_"],
            ),
            rule(
                "API_KEY",
                r"ntn_[0-9]{11}[A-Za-z0-9]{32}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["ntn_"],
            ),
            rule(
                "API_KEY",
                r"r8_[A-Za-z0-9]{37}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["r8_"],
            ),
            rule(
                "API_KEY",
                r"pplx-[A-Za-z0-9]{40,}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["pplx-"],
            ),
            rule(
                "API_KEY",
                r"key-[a-f0-9]{32}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["key-"],
            ),
            rule(
                "TOKEN",
                r"SK[0-9a-f]{32}",
                Category::Secret,
                "0123456789abcdefABCDEF",
                None,
                &["SK"],
            ),
            rule(
                "TOKEN",
                r"\d{8,10}:AA[A-Za-z0-9_-]{33}",
                Category::Secret,
                "0123456789",
                None,
                &[":AA"],
            ),
            rule(
                "TOKEN",
                r"[MNO][A-Za-z0-9]{23}\.[A-Za-z0-9_-]{6}\.[A-Za-z0-9_-]{27,}",
                Category::Secret,
                "",
                None,
                &["."],
            ),
            rule(
                "TOKEN",
                r"https://hooks\.slack\.com/services/T[A-Z0-9]{8,12}/B[A-Z0-9]{8,12}/[A-Za-z0-9]{20,}",
                Category::Secret,
                "",
                None,
                &["hooks.slack.com"],
            ),
            rule(
                "TOKEN",
                r"https://(?:ptb\.|canary\.)?discord(?:app)?\.com/api/webhooks/\d{17,20}/[A-Za-z0-9_-]{60,}",
                Category::Secret,
                "",
                None,
                &["discord.com/api/webhooks", "discordapp.com/api/webhooks"],
            ),
            rule(
                "SECRET",
                r#"(?i)aws(?:[ \t_-]*(?:secret|private))?[ \t_-]*access[ \t_-]*key[ \t]*["']?[ \t]*[:=][ \t]*["']?([0-9A-Za-z/+]{40})"#,
                Category::Secret,
                "",
                None,
                &["aws", "AWS"],
            ),
            rule(
                "API_KEY",
                r"v1\.0-[A-Za-z0-9]{16,}-[A-Za-z0-9]{40,}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["v1.0-"],
            ),
            rule(
                "TOKEN",
                r"eyJhIjoi[A-Za-z0-9+/_-]{40,}={0,2}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["eyJhIjoi"],
            ),
            rule(
                "TOKEN",
                r"eyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["eyJ"],
            ),
            rule(
                "TOKEN",
                r"(?i)\bBearer[ \t]+([A-Za-z0-9._~+/=-]{16,})",
                Category::Secret,
                "",
                None,
                &["Bearer", "bearer"],
            ),
            rule(
                "TOKEN",
                r"(?:^|[^A-Za-z0-9_:/.-])(1//0[A-Za-z0-9_-]{20,})",
                Category::Secret,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-",
                None,
                &["1//0"],
            ),
            rule(
                "PASSWORD",
                r#"[A-Za-z][A-Za-z0-9+.-]*://[^\s:@/?#"']*:([^\s/?#"']{3,})@"#,
                Category::Secret,
                "",
                Some(not_variable_like),
                &["://"],
            ),
            // password = … / api_key: "…" / secret=… / access_token=… 等赋值
            rule(
                "SECRET",
                r#"(?i)[A-Za-z0-9_.-]*(?:api[_-]?key|apikey|secret|token|password|passwd|passphrase|passcode|credential|authorization|cookie|auth)[A-Za-z0-9_.-]*["']?[ \t]*[:=][ \t]*["']?([^\s"'`,;]{8,})"#,
                Category::Secret,
                "",
                Some(not_variable_like),
                &["=", ":", "："],
            ),
            // 仅有 key/pass 结尾的变量名（大写 env）
            rule(
                "SECRET",
                r#"(?:^|[^A-Za-z0-9_.-])[A-Za-z0-9_.-]*_(?:KEY|PASS)["']?[ \t]*[:=][ \t]*["']?([^\s"'`,;]{8,})"#,
                Category::Secret,
                "",
                Some(not_variable_like),
                &["=", ":"],
            ),
            // Authorization / Cookie 头（HTTP dump / curl -v 形态）
            rule(
                "SECRET",
                r#"(?im)^[ \t]*(?:[<>][ \t]*)?(?:proxy-)?(?:authorization|cookie)[ \t]*:[ \t]*(\S[^\r\n]{7,})"#,
                Category::Secret,
                "",
                None,
                &["authorization", "Authorization", "cookie", "Cookie"],
            ),
            // curl -H 'Cookie: …' / JSON 文本里的 "Cookie": "…"
            rule(
                "SECRET",
                r#"(?i)(?:(?:^|\s)(?:-H|--header)[ \t]*=?[ \t]*\\?["']|\\?["'])(?:proxy-)?(?:authorization|cookie)(?:\\?["'])?[ \t]*:[ \t]*(?:\[[ \t]*)?(?:\\?["'])?(\S[^\r\n"'\\]{7,})"#,
                Category::Secret,
                "",
                None,
                &["authorization", "Authorization", "cookie", "Cookie"],
            ),
            rule(
                "SECRET",
                r#"(?im)^[ \t]*(?:[<>][ \t]*)?set-cookie2?[ \t]*:[ \t]*[^=;\s]+[ \t]*=[ \t]*"?([^;\s"]{8,})"#,
                Category::Secret,
                "",
                Some(not_variable_like),
                &["set-cookie", "Set-Cookie"],
            ),
            // "key": "…"
            rule(
                "SECRET",
                r#"(?i)(?:^|[^A-Za-z0-9_.-])["']key["'][ \t]*[:=][ \t]*["']([A-Za-z0-9_\-+/=.~!@#%^&*]{16,})"#,
                Category::Secret,
                "",
                None,
                &["key"],
            ),
            // 中文 / 日文 / 韩文命名密码、密钥、令牌
            rule(
                "PASSWORD",
                r#"(?:密码|密碼|パスワード|비밀번호)[ \t]*(?:[:：=]|是|为|為|は)?[ \t]*["'“「]?([^\s"'“”「」]{4,})"#,
                Category::Secret,
                "",
                Some(not_variable_like),
                &["密码", "密碼", "パスワード", "비밀번호"],
            ),
            rule(
                "SECRET",
                r#"(?:密钥|密鑰|金钥|金鑰|令牌|secret|api[ ]?key|apikey|token)[ \t]*(?:[:：=]|为|為|是|は)[ \t]*["'“「]?([A-Za-z0-9_\-/+=]{3,})"#,
                Category::Secret,
                "",
                Some(not_variable_like),
                &["密钥", "密鑰", "金钥", "金鑰", "令牌", "secret", "apikey", "token"],
            ),
            // 个人信息
            rule(
                "EMAIL",
                r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z0-9-]{2,}",
                Category::Personal,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_%+-",
                Some(real_email),
                &["@"],
            ),
            rule(
                "ID_CARD",
                r"[1-9]\d{5}(?:18|19|20)\d{2}(?:0[1-9]|1[0-2])(?:0[1-9]|[12]\d|3[01])\d{3}[\dXx]",
                Category::Personal,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789",
                Some(chinese_id),
                &[],
            ),
            rule(
                "PHONE",
                r"1[3-9]\d{9}",
                Category::Personal,
                "0123456789",
                None,
                &[],
            ),
            rule(
                "BANK_CARD",
                r"[3-6]\d{3}(?:[ -]?\d{4}){2,3}(?:[ -]?\d{1,3})?",
                Category::Personal,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789",
                Some(luhn),
                &[],
            ),
            // SSN / 护照 / IBAN / 生日 / MAC / 序列号
            rule(
                "SSN",
                r"\d{3}-\d{2}-\d{4}",
                Category::Ssn,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-",
                Some(ssn_ok),
                &["-"],
            ),
            rule(
                "SSN",
                r#"(?i)(?:\bssn|\bsocial[ \t]+security(?:[ \t]+(?:number|no\.?|#))?)[ \t]*["']?[ \t]*(?:[:#=：][ \t]*)?(?:is[ \t]+)?["']?(\d{9}|\d{3} \d{2} \d{4})"#,
                Category::Ssn,
                "0123456789",
                Some(ssn_ok),
                &["ssn", "SSN", "social"],
            ),
            rule(
                "PASSPORT",
                r#"(?i)(?:\bpassport(?:[ \t]*(?:no\.?|number|num|#))?|\breisepass(?:nummer)?)[ \t]*["']?[ \t]*(?:[:#=：][ \t]*)?(?:is[ \t]+)?["']?([A-Z0-9]{6,9})|(?:护照(?:号码|号)?|護照(?:號碼|号码|番号)?|パスポート(?:番号)?)[ \t]*(?:[:：=][ \t]*)?(?:是[ \t]*|は[ \t]*)?["']?([A-Z0-9]{6,9})"#,
                Category::Passport,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789",
                None,
                &["passport", "PASSPORT", "护照", "護照", "パスポート"],
            ),
            rule(
                "IBAN",
                r"[A-Z]{2}\d{2}(?:[A-Z0-9]{11,30}|(?: [A-Z0-9]{4}){2,7}(?: [A-Z0-9]{1,3})?)",
                Category::Iban,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789",
                Some(iban_ok),
                &[],
            ),
            rule(
                "BIRTHDAY",
                r#"(?i)(?:\bdate[ \t]+of[ \t]+birth|\bbirth[ \t_-]?date|\bbirthday|\bdob\b|\bd\.o\.b\.?|\bborn(?:[ \t]+on)?|\bgeburtsdatum|\bgeboren(?:[ \t]+am)?|生日|出生日期|出生年月日|出生于|出生於|誕生日|生年月日)[ \t]*["']?[ \t]*(?:[:#=：][ \t]*)?(?:is|was|是|为|為|は)?[ \t]*["']?(\d{4}[-/.]\d{1,2}[-/.]\d{1,2}|\d{4}[ \t]*年[ \t]*\d{1,2}[ \t]*月[ \t]*\d{1,2}[ \t]*日?|\d{1,2}[-/.]\d{1,2}[-/.]\d{4})"#,
                Category::Birthday,
                "0123456789",
                None,
                &["birth", "dob", "born", "生日", "出生", "誕生日", "生年月日"],
            ),
            rule(
                "MAC",
                r"[0-9A-Fa-f]{2}(?::[0-9A-Fa-f]{2}){5}|[0-9A-Fa-f]{2}(?:-[0-9A-Fa-f]{2}){5}",
                Category::Mac,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789:-",
                None,
                &[":", "-"],
            ),
            rule(
                "SERIAL",
                r#"(?i)(?:\bserial[ \t_-]?(?:number|num|no\.?|#)?|\bs/n|\bsn)(?:[ \t]*\([^)\n]{1,20}\))?["']?[ \t]*[:#=：][ \t]*["']?([A-Za-z0-9][A-Za-z0-9-]{4,39})|(?:序列号|序列號|シリアル番号|seriennummer)[ \t]*[:：=]?[ \t]*["']?([A-Za-z0-9][A-Za-z0-9-]{4,39})"#,
                Category::Serial,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-",
                Some(serial_ok),
                &["serial", "s/n", "sn", "序列", "シリアル", "seriennummer"],
            ),
            // 统一社会信用代码（18 位 + 校验码）
            rule(
                "USCC",
                r"[0-9A-HJ-NPQRTUWXY]{2}\d{6}[0-9A-HJ-NPQRTUWXY]{10}",
                Category::Uscc,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789",
                Some(uscc_ok),
                &["统一社会信用代码", "統一社會信用代碼", "unified", "uscc", "USCC"],
            ),
            // 家目录用户名 / user@host / 主机名
            rule(
                "USERNAME",
                r#"(?:^|[^A-Za-z0-9_.~/\\-])(?:file://)?(?:/mnt/[a-z])?/(?:Users|home)/([^\s/\\:*?'"<>|,;()\[\]{}`$%]{1,64})"#,
                Category::Home,
                "",
                None,
                &["/Users/", "/users/", "/home/"],
            ),
            rule(
                "USERNAME",
                r#"(?:^|[^A-Za-z0-9])[A-Za-z]:(?:\\{1,4}|/)(?i:users|documents and settings)(?:\\{1,4}|/)(?:([A-Za-z0-9._-]+(?: [A-Za-z0-9._-]+)+)(?:\\|/)|([^\s/\\:*?'"<>|,;()\[\]{}`$%]{1,64}))"#,
                Category::Home,
                "",
                None,
                &["\\Users\\", "\\users\\", "Documents and Settings"],
            ),
            rule(
                "USERNAME",
                r#"(?i)\b(?:ssh|scp|sftp|rsync|mosh|ssh-copy-id)\b[^\n@]{0,80}?[ \t"']([a-z_][a-z0-9_.-]{0,31})@([A-Za-z0-9][A-Za-z0-9-]{0,62}(?:\.[A-Za-z0-9-]{1,63})*)"#,
                Category::Userhost,
                "",
                None,
                &["@"],
            ),
            rule(
                "HOSTNAME",
                r#"(?m)^[ \t]*["']?(?i:host[ \t_-]?name|computer[ \t_-]?name|machine[ \t_-]?name|device[ \t_-]?name|主机名|主機名|計算機名|コンピュータ名|コンピューター名)["']?[ \t]*[:=：][ \t]*(?:["']([A-Za-z0-9][A-Za-z0-9-]{0,62}(?:\.[A-Za-z0-9-]{1,63})*)["'][ \t]*[,;]?|([A-Za-z0-9][A-Za-z0-9-]{0,62}(?:\.[A-Za-z0-9-]{1,63})*))[ \t]*$|^[ \t]+HostName[ \t]+([A-Za-z0-9][A-Za-z0-9-]{0,62}(?:\.[A-Za-z0-9-]{1,63})*)[ \t]*$"#,
                Category::Userhost,
                "",
                None,
                &["name", "name", "主机", "主機", "計算機", "コンピュータ"],
            ),
            rule(
                "USERNAME",
                r#"(?m)^[ \t]*["']?(?i:user[ \t_-]?name|login[ \t_-]?name|user|login|logname|用户名|用戶名|ユーザー名)["']?[ \t]*[:=：][ \t]*(?:["']([A-Za-z0-9_][A-Za-z0-9._-]{0,31})["'][ \t]*[,;]?|([A-Za-z0-9_][A-Za-z0-9._-]{0,31}))[ \t]*$|^[ \t]+User[ \t]+([A-Za-z0-9_][A-Za-z0-9._-]{0,31})[ \t]*$"#,
                Category::Userhost,
                "",
                None,
                &["user", "login", "logname", "用户", "用戶", "ユーザー"],
            ),
            // 公网 IPv4 / IPv6
            rule(
                "IP",
                r"(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)(?:\.(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)){3}",
                Category::Ip,
                "0123456789.",
                Some(is_public_ipv4),
                &["."],
            ),
            rule(
                "IP",
                r"[0-9A-Fa-f]{1,4}(?::[0-9A-Fa-f]{0,4}){2,7}",
                Category::Ip,
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789:_",
                Some(is_public_ipv6),
                &[":"],
            ),
            // 云存储桶
            rule(
                "BUCKET",
                r#"(?i)\b(?:s3a?|s3n|gs|oss|cosn?|obs|r2|ks3|bos|tos|az|azure|wasbs?|abfss?)://([A-Za-z0-9][A-Za-z0-9._-]{0,61}[A-Za-z0-9]?)(?:@([a-z0-9]{3,24})\.(?:blob|dfs)\.core\.windows\.net)?"#,
                Category::Bucket,
                "",
                None,
                &["://"],
            ),
            // 钱包 / 助记词前缀（WIF / BIP32 / Solana / near / sui / aptos / stellar / nostr / age / zcash）
            rule(
                "WIF_KEY",
                r"[5KL9c][1-9A-HJ-NP-Za-km-z]{50,51}",
                Category::Crypto,
                "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz",
                None,
                &[],
            ),
            rule(
                "BIP32_KEY",
                r"(?:xprv|tprv|yprv|zprv|Yprv|Zprv)[1-9A-HJ-NP-Za-km-z]{80,}",
                Category::Crypto,
                "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz",
                None,
                &["prv"],
            ),
            rule(
                "SOLANA_KEY",
                r"[1-9A-HJ-NP-Za-km-z]{85,88}",
                Category::Crypto,
                "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz",
                None,
                &[],
            ),
            rule(
                "NEAR_KEY",
                r"ed25519:[1-9A-HJ-NP-Za-km-z]{40,}",
                Category::Crypto,
                "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz:",
                None,
                &["ed25519:"],
            ),
            rule(
                "SUI_KEY",
                r"suiprivkey1[0-9a-z]{40,}",
                Category::Crypto,
                "0123456789abcdefghijklmnopqrstuvwxyz",
                None,
                &["suiprivkey1"],
            ),
            rule(
                "APTOS_KEY",
                r"aptos[0-9A-Za-z_-]*-priv-0x[0-9a-fA-F]{32,}",
                Category::Crypto,
                "",
                None,
                &["-priv-0x"],
            ),
            rule(
                "NOSTR_KEY",
                r"nsec1[02-9ac-hj-np-z]{50,62}",
                Category::Crypto,
                "0123456789abcdefghijklmnopqrstuvwxyz",
                None,
                &["nsec1"],
            ),
            rule(
                "AGE_KEY",
                r"AGE-SECRET-KEY-1[0-9A-Z]{40,}",
                Category::Crypto,
                "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ",
                None,
                &["AGE-SECRET-KEY-"],
            ),
            rule(
                "ZCASH_KEY",
                r"secret-extended-key-[0-9a-zA-Z+/=]{80,}",
                Category::Crypto,
                "",
                None,
                &["secret-extended-key-"],
            ),
        ]
    })
}

fn category_enabled(rule: &BuiltinRule, opts: &MaskOptions) -> bool {
    match rule.category {
        Category::Secret | Category::Crypto => opts.secrets,
        Category::Personal => opts.personal,
        Category::Ssn => opts.personal && opts.category_on("ssn"),
        Category::Passport => opts.personal && opts.category_on("passport"),
        Category::Iban => opts.personal && opts.category_on("iban"),
        Category::Birthday => opts.personal && opts.category_on("birthday"),
        Category::Mac => opts.personal && opts.category_on("mac"),
        Category::Serial => opts.personal && opts.category_on("serial"),
        Category::Uscc => opts.personal && opts.category_on("uscc"),
        Category::Home => opts.personal && opts.category_on("home"),
        Category::Userhost => opts.personal && opts.category_on("userhost"),
        Category::Ip => opts.personal && opts.category_on("ip"),
        Category::Bucket => opts.personal && opts.category_on("bucket"),
    }
}

/* ── 校验器 ─────────────────────────────────────────────────────────── */

fn not_a_slug(v: &str) -> bool {
    if v.chars().any(|c| c.is_ascii_uppercase()) {
        return true;
    }
    let rest = v.strip_prefix("sk-").unwrap_or(v);
    if !rest
        .chars()
        .any(|c| c != '-' && c != '_' && !c.is_ascii_digit() && !('a'..='f').contains(&c))
    {
        return true;
    }
    v.split(['-', '_']).any(|w| w.len() >= 16)
}

fn not_variable_like(v: &str) -> bool {
    let t = v.trim();
    if t.len() < 3 {
        return false;
    }
    if t.starts_with("{{") && t.ends_with("}}") {
        return false;
    }
    if t.starts_with('$') || t.starts_with('%') || t.starts_with('<') || t.starts_with("process.env") || t.starts_with("os.") || t.starts_with("import.") || t.starts_with("self.") || t.starts_with("this.") {
        return false;
    }
    if t.chars().all(|c| c == '*' || c == 'x' || c == 'X' || c == '.' || c == '_' || c == '-') {
        return false;
    }
    true
}

pub(crate) fn real_email(v: &str) -> bool {
    let Some(at) = v.rfind('@') else { return false };
    let local = &v[..at];
    let mut host = v[at + 1..].to_ascii_lowercase();
    if local.eq_ignore_ascii_case("git") {
        return false;
    }
    if !mail_host(local, &host) {
        return false;
    }
    if file_host(&host) {
        host = file_stem(host);
        if !host.contains('.') || file_host(&host) || !mail_host(local, &host) {
            return false;
        }
    }
    let tld = host.rsplit('.').next().unwrap_or("");
    if doc_files(&host) || !mail_tld(tld) {
        return false;
    }
    for fake in ["example.com", "example.org", "example.net", "localhost"] {
        if host == fake {
            return false;
        }
    }
    for suffix in [".test", ".invalid", ".example"] {
        if host.ends_with(suffix) {
            return false;
        }
    }
    !host.starts_with("noreply") && !v.contains("noreply@")
}

/// 邮箱尾部紧跟 `.12` / `.x_y` 这类版本号、属性名时不算邮箱（如 `x@build.io.12`）。
fn email_right_boundary_ok(raw: &str, end: usize) -> bool {
    let tail = &raw[end..];
    if let Some(rest) = tail.strip_prefix('.') {
        if let Some(c) = rest.chars().next() {
            if c.is_ascii_alphanumeric() || c == '_' {
                return false;
            }
        }
    }
    true
}

fn mail_host(local: &str, host: &str) -> bool {
    if local.ends_with('@') || !host.contains('.') || host.trim_matches('.') != host {
        return false;
    }
    let mut linker = true;
    for label in host.split('.') {
        if label.is_empty() {
            return false;
        }
        if label
            .chars()
            .any(|c| c.is_ascii() && c != '-' && !(c.is_ascii_lowercase() || c.is_ascii_digit()))
        {
            return false;
        }
        if !matches!(label, "plt" | "got" | "sec" | "iplt" | "igot") {
            linker = false;
        }
    }
    !linker
}

fn mail_tld(tld: &str) -> bool {
    if matches!(
        tld,
        "local" | "internal" | "lan" | "corp" | "home" | "intranet" | "localdomain"
    ) {
        return true;
    }
    static TLDS: OnceLock<HashSet<&'static str>> = OnceLock::new();
    TLDS.get_or_init(|| super::tlds::ICANN_TLDS.split_whitespace().collect())
        .contains(tld)
}

fn doc_files(host: &str) -> bool {
    matches!(
        host,
        "agents.md"
            | "claude.md"
            | "gemini.md"
            | "readme.md"
            | "skill.md"
            | "changelog.md"
            | "contributing.md"
            | "license.md"
            | "lessons.md"
            | "todo.md"
            | "copilot-instructions.md"
            | "crush.md"
            | "qwen.md"
            | "iflow.md"
            | "warp.md"
    )
}

fn file_host(host: &str) -> bool {
    let Some(dot) = host.rfind('.') else { return false };
    let ext = &host[dot + 1..];
    const FILE_EXT: &[&str] = &[
        "jpg", "jpeg", "png", "gif", "webp", "svg", "heic", "heif", "avif", "bmp", "tif",
        "tiff", "ico", "icns", "pdf", "svgz", "apng", "jxl", "psd", "eps", "lottie", "mp4",
        "m4v", "webm", "mkv", "avi", "mp3", "m4a", "wav", "ogg", "flac", "aac", "ttf", "otf",
        "woff", "woff2", "eot", "json", "yaml", "yml", "toml", "xml", "txt", "csv", "tsv",
        "log", "html", "htm", "css", "scss", "less", "js", "mjs", "cjs", "jsx", "ts", "tsx",
        "doc", "docx", "xls", "xlsx", "ppt", "pptx", "gz", "tgz", "tar", "rar", "7z", "dmg",
    ];
    if FILE_EXT.contains(&ext) {
        return true;
    }
    if dot > 0 && matches!(ext, "zip" | "mov" | "md" | "map") {
        static SCALE_RE: OnceLock<Regex> = OnceLock::new();
        let re = SCALE_RE.get_or_init(|| Regex::new(r"^[0-9]+(?:\.[0-9]+)?x$").unwrap());
        return re.is_match(&host[..dot]);
    }
    false
}

fn file_stem(mut host: String) -> String {
    loop {
        const FILE_EXT: &[&str] = &[
            "jpg", "jpeg", "png", "gif", "webp", "svg", "heic", "heif", "avif", "bmp", "tif",
            "tiff", "ico", "icns", "pdf", "svgz", "apng", "jxl", "psd", "eps", "lottie",
            "mp4", "m4v", "webm", "mkv", "avi", "mp3", "m4a", "wav", "ogg", "flac", "aac",
            "ttf", "otf", "woff", "woff2", "eot", "json", "yaml", "yml", "toml", "xml", "txt",
            "csv", "tsv", "log", "html", "htm", "css", "scss", "less", "js", "mjs", "cjs",
            "jsx", "ts", "tsx", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "gz", "tgz",
            "tar", "rar", "7z", "dmg",
        ];
        let Some(dot) = host.rfind('.') else { return host };
        if !FILE_EXT.contains(&&host[dot + 1..]) {
            return host;
        }
        host.truncate(dot);
    }
}

fn chinese_id(v: &str) -> bool {
    if v.len() != 18 || !v.is_char_boundary(17) {
        return false;
    }
    let bytes = v.as_bytes();
    let weights = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2];
    let mut sum = 0usize;
    for i in 0..17 {
        if !bytes[i].is_ascii_digit() {
            return false;
        }
        sum += (bytes[i] - b'0') as usize * weights[i];
    }
    let check = "10X98765432".as_bytes()[sum % 11] as char;
    v[17..].eq_ignore_ascii_case(&check.to_string())
}

fn luhn(v: &str) -> bool {
    let digits: Vec<u32> = v
        .chars()
        .filter(|c| c.is_ascii_digit())
        .map(|c| c.to_digit(10).unwrap())
        .collect();
    if !(15..=19).contains(&digits.len()) {
        return false;
    }
    let mut sum = 0u32;
    for (i, &d) in digits.iter().rev().enumerate() {
        if i % 2 == 1 {
            let mut x = d * 2;
            if x > 9 {
                x -= 9;
            }
            sum += x;
        } else {
            sum += d;
        }
    }
    sum.is_multiple_of(10)
}

fn ssn_ok(v: &str) -> bool {
    let d: String = v.chars().filter(|c| c.is_ascii_digit()).collect();
    if d.len() != 9 {
        return false;
    }
    if &d[..3] == "000" || &d[..3] == "666" || d.starts_with('9') || &d[3..5] == "00" || &d[5..] == "0000" {
        return false;
    }
    !matches!(d.as_str(), "123456789" | "078051120" | "219099999") && d.chars().any(|c| c != d.chars().next().unwrap())
}

fn iban_ok(v: &str) -> bool {
    let clean: String = v.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.len() < 15 || clean.len() > 34 {
        return false;
    }
    let mut rearranged = String::with_capacity(clean.len() * 2);
    rearranged.push_str(&clean[4..]);
    rearranged.push_str(&clean[..4]);
    let mut rem = 0u32;
    for c in rearranged.chars() {
        if c.is_ascii_digit() {
            rem = (rem * 10 + c.to_digit(10).unwrap()) % 97;
        } else if c.is_ascii_alphabetic() {
            let n = c.to_ascii_uppercase() as u32 - 'A' as u32 + 10;
            rem = (rem * 100 + n) % 97;
        } else {
            return false;
        }
    }
    rem == 1
}

fn serial_ok(v: &str) -> bool {
    let lower = v.to_ascii_lowercase();
    !matches!(lower.as_str(), "serial" | "number" | "port" | "version" | "println" | "config" | "example")
}

fn uscc_ok(v: &str) -> bool {
    const CHARSET: &str = "0123456789ABCDEFGHJKLMNPQRTUWXY";
    if v.chars().count() != 18 {
        return false;
    }
    let chars: Vec<char> = v.chars().collect();
    let weights = [1, 3, 9, 27, 19, 26, 16, 17, 20, 29, 25, 13, 8, 24, 10, 30, 28];
    let mut sum = 0usize;
    for i in 0..17 {
        let Some(pos) = CHARSET.find(chars[i]) else { return false };
        sum += pos * weights[i];
    }
    let check = ((31 - sum % 31) % 31) as u8;
    let Some(last) = CHARSET.find(chars[17]) else { return false };
    last as u8 == check
}

fn is_public_ipv4(v: &str) -> bool {
    let parts: Vec<&str> = v.split('.').collect();
    if parts.len() != 4 {
        return false;
    }
    let mut octets = [0u16; 4];
    for (i, part) in parts.iter().enumerate() {
        let Ok(n) = part.parse::<u16>() else { return false };
        if n > 255 {
            return false;
        }
        octets[i] = n;
    }
    let a = octets[0];
    let b = octets[1];
    if a == 0 || a == 10 || a == 127 || a >= 224 {
        return false;
    }
    if a == 169 && b == 254 {
        return false;
    }
    if a == 172 && (16..=31).contains(&b) {
        return false;
    }
    if a == 192 && b == 168 {
        return false;
    }
    if a == 100 && (64..=127).contains(&b) {
        return false;
    }
    // 文档 / 示例地址段：192.0.2.0/24, 198.51.100.0/24, 203.0.113.0/24
    if (a == 192 && b == 0 && octets[2] == 2)
        || (a == 198 && b == 51 && octets[2] == 100)
        || (a == 203 && b == 0 && octets[2] == 113)
    {
        return false;
    }
    true
}

fn is_public_ipv6(v: &str) -> bool {
    let lower = v.to_ascii_lowercase();
    if lower == "::1" || lower == "::" || lower.starts_with("fe80:") || lower.starts_with("fc") || lower.starts_with("fd") {
        return false;
    }
    // 至少含 3 个冒号才是 IPv6 地址，避免时间 / 端口被误判
    lower.matches(':').count() >= 3
}

fn wildcard_match(pattern: &str, value: &str) -> bool {
    if pattern.is_empty() {
        return false;
    }
    if pattern == "*" {
        return true;
    }
    let p: Vec<char> = pattern.chars().collect();
    let v: Vec<char> = value.chars().collect();
    let (mut pi, mut vi) = (0usize, 0usize);
    let (mut star, mut mark) = (None, 0usize);
    while vi < v.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == v[vi]) {
            pi += 1;
            vi += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = vi;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            vi = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/* ── allow 白名单历史（Magpie allowkept.go） ─────────────────────────── */

/// 已发送文本里遮过的值，用户之后把它加进 allow（Never mask）时，同一文本仍保持遮罩，
/// 避免已缓存的对话前缀被改写。只记 64 位哈希，不存原文；两代轮换控内存。
const ALLOW_KEPT_ENTRIES: usize = 1 << 17;

#[derive(Default)]
struct AllowKept {
    cur: HashSet<(u64, u64)>,
    old: HashSet<(u64, u64)>,
}

static ALLOW_KEPT: OnceLock<Mutex<AllowKept>> = OnceLock::new();

fn hash64(bytes: &[u8]) -> u64 {
    let mut h = Sha256::new();
    h.update(bytes);
    let d = h.finalize();
    u64::from_be_bytes([d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]])
}

fn kept_text(route: &str, text: &str) -> u64 {
    // Magpie `keptText(route, s)`：hash(route + 0 + text)，按路由隔离。
    let mut buf = Vec::with_capacity(route.len() + 1 + text.len());
    buf.extend_from_slice(route.as_bytes());
    buf.push(0);
    buf.extend_from_slice(text.as_bytes());
    hash64(&buf)
}

fn kept_value(value: &str) -> u64 {
    hash64(value.trim().to_ascii_lowercase().as_bytes())
}

fn allow_kept_lock() -> std::sync::MutexGuard<'static, AllowKept> {
    ALLOW_KEPT
        .get_or_init(|| Mutex::new(AllowKept::default()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn kept_add(state: &mut AllowKept, key: (u64, u64)) {
    if state.cur.is_empty() {
        // 首次使用 / 重置后不急着轮换，直接装第一代。
    } else if state.cur.len() >= ALLOW_KEPT_ENTRIES {
        state.old = std::mem::take(&mut state.cur);
    }
    state.cur.insert(key);
}

fn masked_before(text: u64, value: u64) -> bool {
    let key = (text, value);
    let mut state = allow_kept_lock();
    if state.cur.contains(&key) {
        return true;
    }
    if state.old.contains(&key) {
        kept_add(&mut state, key);
        return true;
    }
    false
}

fn keep_masked(route: &str, text: &str, value: &str) {
    if route.is_empty() {
        return;
    }
    let key = (kept_text(route, text), kept_value(value));
    let mut state = allow_kept_lock();
    if !state.cur.contains(&key) {
        kept_add(&mut state, key);
    }
}

/// 测试 / 诊断用：清空 allow-kept 记忆。
pub fn reset_allow_kept() {
    let mut state = allow_kept_lock();
    state.cur.clear();
    state.old.clear();
}

/* ── 核心匹配与应用 ─────────────────────────────────────────────────── */

#[derive(Debug, Clone)]
struct Span {
    start: usize,
    end: usize,
    kind: String,
    by: &'static str,
    mode: Option<Action>,
    priority: usize,
    value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PutMode {
    Remember,
    Tag,
    Scrub,
}

fn effective_action(rule_mode: Option<Action>, global: Action) -> Action {
    match rule_mode {
        Some(Action::Block) => Action::Block,
        _ => global,
    }
}

fn normalize_kind(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_uppercase());
        } else if (ch == ' ' || ch == '-' || ch == '.' || ch == '_')
            && !out.ends_with('_') {
                out.push('_');
            }
    }
    let trimmed = out.trim_matches('_');
    let mut kind = if trimmed.is_empty() {
        "CUSTOM".to_string()
    } else if trimmed.chars().next().map(|c| c.is_ascii_alphabetic()).unwrap_or(false) {
        trimmed.to_string()
    } else {
        format!("CUSTOM_{trimmed}")
    };
    if kind.len() > 24 {
        kind.truncate(24);
        while kind.ends_with('_') {
            kind.pop();
        }
    }
    if kind.is_empty() {
        kind = "CUSTOM".to_string();
    }
    kind
}

fn custom_rule_regex(rule: &CustomRule) -> Option<(Regex, String)> {
    let literal = rule.literal.as_deref().map(str::trim).unwrap_or("");
    let kind = normalize_kind(&rule.kind);
    if !literal.is_empty() {
        return Regex::new(&regex::escape(literal)).ok().map(|re| (re, kind));
    }
    let regex = rule.regex.trim();
    if regex.is_empty() || regex.len() > 500 {
        return None;
    }
    Regex::new(regex).ok().map(|re| (re, kind))
}

fn find_word_spans(text: &str, opts: &MaskOptions, found: &mut Vec<Span>, next_priority: &mut usize) {
    let lower_text = if opts.words_any_case {
        Some(text.to_ascii_lowercase())
    } else {
        None
    };
    for raw_word in &opts.words {
        let word = raw_word.trim();
        if word.chars().count() < 2 {
            continue;
        }
        let needle = if opts.words_any_case {
            word.to_ascii_lowercase()
        } else {
            word.to_string()
        };
        let hay: &str = lower_text.as_deref().unwrap_or(text);
        let mut from = 0usize;
        while from <= hay.len() {
            let Some(rel) = hay[from..].find(&needle) else { break };
            let start = from + rel;
            let end = start + needle.len();
            from = if end > start { end } else { start + 1 };
            if !text.is_char_boundary(start) || !text.is_char_boundary(end) {
                continue;
            }
            if opts.words_whole {
                let before = text[..start].chars().next_back();
                let after = text[end..].chars().next();
                let is_word = |c: Option<char>| c.map(|c| c.is_alphanumeric() || c == '_').unwrap_or(false);
                if is_word(before) || is_word(after) {
                    continue;
                }
            }
            found.push(Span {
                start,
                end,
                kind: "TERM".to_string(),
                by: "word",
                mode: None,
                priority: *next_priority,
                value: text[start..end].to_string(),
            });
            *next_priority += 1;
        }
    }
}

/// 取第一条参与匹配的捕获组（group 1..），没有捕获组时用整段匹配。
fn first_capture<'h>(caps: &regex::Captures<'h>) -> Option<regex::Match<'h>> {
    for idx in 1..caps.len() {
        if let Some(m) = caps.get(idx) {
            if m.start() < m.end() {
                return Some(m);
            }
        }
    }
    caps.get(0).filter(|m| m.start() < m.end())
}

fn phone_field_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    const PHONE_WORDS: &[&str] = &[
        "phone", "mobile", "tel", "telephone", "cell", "cellphone", "contact", "whatsapp",
        "sms", "msisdn", "fax", "手机", "电话", "電話", "联系", "聯繫", "联络",
    ];
    PHONE_WORDS.iter().any(|w| n.contains(w))
}

fn id_like_field_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    let trimmed = n.trim();
    if matches!(trimmed, "id" | "uid" | "order_id" | "orderid" | "trace_id" | "request_id" | "session_id") {
        return true;
    }
    trimmed.ends_with("_id")
        || trimmed.ends_with("id")
        || trimmed.contains("order")
        || trimmed.contains("trace")
        || trimmed.contains("session")
        || trimmed.contains("ticket")
        || trimmed.contains("invoice")
        || trimmed.contains("uid")
        || trimmed.contains("sku")
}

fn char_window_before(raw: &str, start: usize, max_chars: usize) -> &str {
    let mut idx = start;
    let mut count = 0;
    while idx > 0 && count < max_chars {
        let ch = raw[..idx].chars().next_back().unwrap();
        idx -= ch.len_utf8();
        count += 1;
    }
    &raw[idx..start]
}

/// 数字前 32 字符是否以 ID 词结尾（Magpie `idWordBefore` 的简化版）。
fn id_context_before(raw: &str, start: usize) -> bool {
    let slice = char_window_before(raw, start, 32);
    let before = slice
        .trim_end_matches(|c: char| {
            c.is_whitespace()
                || matches!(c, '(' | '"' | '\'' | '“' | '「' | '_' | '-' | ':' | '=' | '#' | '，' | ',')
        })
        .trim_end_matches(['是', '为', '為'])
        .trim_end_matches([' ', '\t']);
    let lower = before.to_ascii_lowercase();
    const ID_WORDS: &[&str] = &[
        "order_id", "orderid", "user_id", "session_id", "trace_id", "request_id", "order",
        "id", "uid", "no", "no.", "#", "number", "ticket", "invoice", "trace", "span", "req",
        "request", "build", "run", "job", "task", "commit", "session", "inode", "offset", "seq",
        "pid", "tweet", "item", "sku", "tx", "txn", "block", "isbn", "nonce", "seed",
        "订单", "订单号", "单号", "编号", "流水号", "工单", "工单号", "运单号", "快递单号",
        "交易号", "序号", "账单号", "批次号", "批号",
    ];
    // 中文词直接后缀匹配；英文词要求整词边界，避免 recorder / valid 误判。
    for word in ID_WORDS {
        if !lower.ends_with(word) {
            continue;
        }
        if word.is_ascii() {
            let rest = &lower[..lower.len() - word.len()];
            let boundary_ok = rest
                .chars()
                .next_back()
                .map(|c| !c.is_ascii_alphanumeric())
                .unwrap_or(true);
            if !boundary_ok {
                continue;
            }
        }
        return true;
    }
    false
}

fn count_or_amount_after(raw: &str, end: usize) -> bool {
    let after = raw[end..].trim_start();
    let lower = after.to_ascii_lowercase();
    const UNITS: &[&str] = &[
        "ns", "us", "ms", "s", "sec", "secs", "second", "seconds", "min", "mins", "minutes",
        "hour", "hours", "b", "byte", "bytes", "kb", "kib", "mb", "mib", "gb", "gib", "tb", "tib",
        "bit", "bits", "token", "tokens", "row", "rows", "line", "lines", "item", "items",
        "record", "records", "entries", "ops", "allocs/op", "条", "个", "次", "元", "字节",
        "毫秒", "纳秒", "微秒", "秒", "行", "笔", "万", "亿",
    ];
    UNITS.iter().any(|unit| {
        lower.starts_with(unit)
            && lower[unit.len()..]
                .chars()
                .next()
                .map(|c| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(true)
    })
}

fn amount_before(raw: &str, start: usize) -> bool {
    let before = char_window_before(raw, start, 8).trim_end().to_ascii_lowercase();
    ["$", "¥", "￥", "€", "£", "usd", "cny", "rmb", "eur", "gbp"]
        .iter()
        .any(|cur| before.ends_with(cur))
}

/// Magpie `phoneAt`：区分手机号与 11 位订单号 / 用户 id / 计数。
fn phone_allowed(raw: &str, start: usize, end: usize, opts: &MaskOptions) -> bool {
    // 带 +86 / 86 前缀的国际写法直接视为手机号。
    let prefix = raw[..start].trim_end();
    if prefix.ends_with("+86") || prefix.ends_with("86") {
        return true;
    }
    if let Some(name) = opts.field_name.as_deref() {
        if phone_field_name(name) || name.eq_ignore_ascii_case("number") {
            return true;
        }
        if id_like_field_name(name) {
            return false;
        }
        // 其他字段名：如果长得像标识字段（key/secret）也不当作手机号。
        let lower = name.to_ascii_lowercase();
        if lower.contains("key") || lower.contains("token") || lower.contains("code") {
            return false;
        }
        return !id_context_before(raw, start);
    }
    if raw[..start].ends_with('#') {
        return false;
    }
    if amount_before(raw, start) || count_or_amount_after(raw, end) {
        return false;
    }
    // 路径的一段由前一段命名：/api/users/15012345678/profile 是 user id。
    let before = &raw[..start];
    if let Some(slash) = before.rfind('/') {
        let seg = before[slash + 1..].trim();
        if !seg.is_empty() && !phone_field_name(seg) {
            return false;
        }
    }
    !id_context_before(raw, start)
}

/// 订单 / ID 上下文里的卡号 / 身份证号不当作个人信息（Magpie `orderIDAt`）。
fn order_id_context(raw: &str, start: usize, opts: &MaskOptions) -> bool {
    if let Some(name) = opts.field_name.as_deref() {
        if phone_field_name(name) {
            return false;
        }
        if id_like_field_name(name) {
            return true;
        }
    }
    if raw[..start].ends_with('#') {
        return true;
    }
    id_context_before(raw, start)
}

/* ── 本地模型 span 后处理（Magpie redact/model.go 的与规则共用的过滤） ── */

fn model_is_word_byte(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn model_is_delimiter(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '"' | '\'' | ',' | ';' | ':')
}

fn model_hex_literal(v: &str) -> bool {
    let b = v.as_bytes();
    if b.len() < 3 || b[0] != b'0' || (b[1] != b'x' && b[1] != b'X') || b.len() - 2 > 16 {
        return false;
    }
    b[2..].iter().all(|c| c.is_ascii_hexdigit())
}

fn model_made_id(v: &str) -> bool {
    let Some(pos) = v.find('_') else { return false };
    let (p, rest) = (&v[..pos], &v[pos + 1..]);
    if p.len() < 2 || p.len() > 8 || rest.len() < 8 || !p.bytes().all(|c| c.is_ascii_lowercase()) {
        return false;
    }
    let mut plain = true;
    for c in rest.chars() {
        if c == '_' || c == '-' {
            plain = false;
        } else if !c.is_ascii_alphanumeric() {
            return false;
        }
    }
    plain || !matches!(p, "sk" | "rk" | "pk" | "whsec" | "shpat" | "shpss" | "xoxb" | "xoxp")
}

fn model_snake_word(v: &str) -> bool {
    v.contains('_')
        && !v.trim_matches('_').is_empty()
        && v.chars().all(|c| c == '_' || c.is_ascii_alphanumeric())
}

fn model_words_only(v: &str) -> bool {
    let t = v.trim_matches('_');
    let f = t.trim_end_matches('/');
    if f.is_empty() {
        return false;
    }
    let mut parts = f.split(['-', '.', '_']);
    let Some(first) = parts.next() else { return false };
    !first.is_empty()
        && first.bytes().all(|c| c.is_ascii_lowercase())
        && parts.all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_lowercase()))
}

fn model_program_words(v: &str) -> bool {
    if v.contains('_') {
        return true;
    }
    let ascii = v.is_ascii();
    let has_letter = v.chars().any(|c| c.is_ascii_alphabetic());
    let has_upper_or_digit = v.chars().any(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
    ascii && has_letter && !has_upper_or_digit
}

fn model_version_value(v: &str) -> bool {
    let b = v.as_bytes();
    let core = if b.first() == Some(&b'v') || b.first() == Some(&b'V') { &v[1..] } else { v };
    if core.is_empty() || !core.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '-') {
        return false;
    }
    core.contains('.') && core.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false)
}

fn model_math_value(v: &str) -> bool {
    if v.is_empty() || !v.chars().any(|c| c.is_ascii_digit()) {
        return false;
    }
    v.chars().all(|c| {
        c.is_ascii_digit()
            || matches!(c, '+' | '-' | '*' | '/' | '^' | '%' | '(' | ')' | '.' | 'e' | 'E' | ' ' | '=')
    })
}

fn model_char_class_value(v: &str) -> bool {
    v.contains("\\d") || v.contains("\\w") || v.contains("\\s") || v.contains("\\D") || v.contains("\\W") || v.contains("\\S")
}

fn model_uuid(v: &str) -> bool {
    let b = v.as_bytes();
    if b.len() != 36 {
        return false;
    }
    for (i, &c) in b.iter().enumerate() {
        if matches!(i, 8 | 13 | 18 | 23) {
            if c != b'-' {
                return false;
            }
        } else if !c.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

fn model_filename(v: &str) -> bool {
    let b = v.as_bytes();
    if b.is_empty() || !b[0].is_ascii_lowercase() && !b[0].is_ascii_digit() {
        return false;
    }
    if v.contains('/') || v.contains('\\') || v.contains(' ') {
        return false;
    }
    let Some(dot) = v.rfind('.') else { return false };
    let ext = &v[dot + 1..];
    if ext.is_empty() || ext.len() > 5 || !ext.bytes().all(|c| c.is_ascii_lowercase()) {
        return false;
    }
    v.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'-' || c == b'.')
}

fn model_names_thing(v: &str) -> bool {
    if model_uuid(v) || model_filename(v) {
        return true;
    }
    // 路径
    if v.starts_with('/')
        || v.starts_with("~/")
        || v.starts_with("./")
        || v.starts_with("../")
        || (v.len() > 3 && v.as_bytes()[1] == b':' && v.as_bytes()[2] == b'\\')
    {
        return true;
    }
    // qwen/qwen3-14b 之类的 repo/model 名
    if v.contains('/') && v.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'@' | b'-' | b'/')) {
        return true;
    }
    // 摘要算法 + hex
    let lower = v.to_ascii_lowercase();
    for algo in ["md5", "sha1", "sha-1", "sha256", "sha-256", "sha512", "sha-512", "blake3"] {
        if let Some(rest) = lower.strip_prefix(algo) {
            let rest = rest.trim_start_matches([' ', ':', '=', '-']);
            if rest.len() >= 32 && rest.len() <= 128 && rest.bytes().all(|c| c.is_ascii_hexdigit()) {
                return true;
            }
        }
    }
    // 小写连字符模型名（含尺寸/日期段）
    if v.contains('-') && v.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'-')) {
        return v.split('-').any(|p| {
            let p = p.trim_end_matches(|c: char| !c.is_ascii_digit() && !c.is_ascii_alphabetic());
            (p.ends_with('b') || p.ends_with('k') || p.ends_with('m'))
                && p[..p.len().saturating_sub(1)].chars().all(|c| c.is_ascii_digit() || c == 'x' || c == '.')
                && p[..p.len().saturating_sub(1)].chars().any(|c| c.is_ascii_digit())
                || p.len() == 8 && p.starts_with("20") && p.chars().all(|c| c.is_ascii_digit())
        });
    }
    false
}

/// Magpie `redact.modelTakes`：按值本身过滤模型误报。
fn model_takes(kind: &str, v: &str) -> bool {
    if v.is_empty() || model_hex_literal(v) {
        return false;
    }
    match kind {
        "SECRET" => {
            v.len() >= 8
                && !model_made_id(v)
                && !model_names_thing(v)
                && !model_version_value(v)
                && !model_math_value(v)
                && !model_char_class_value(v)
        }
        "PERSON" => {
            v.chars().count() >= 2
                && v.chars().any(|c| c.is_alphabetic())
                && !model_snake_word(v)
        }
        "ACCOUNT" => !model_made_id(v) && !model_math_value(v) && !model_char_class_value(v),
        "EMAIL" => v.contains('@') && real_email(v),
        _ => true,
    }
}

/// Magpie `redact.modelSpans` + `modelFits` 的核心安全过滤：去掉规则/模型边界误报。
fn model_candidate_fits(raw: &str, start: usize, end: usize, kind: &str, v: &str) -> bool {
    let before = raw[..start].chars().next_back();
    let after = raw[end..].chars().next();
    let word_before = before.map(model_is_word_byte).unwrap_or(false);
    let word_after = after.map(model_is_word_byte).unwrap_or(false);
    if (word_before && v.chars().next().map(model_is_word_byte).unwrap_or(false))
        || (word_after && v.chars().next_back().map(model_is_word_byte).unwrap_or(false))
    {
        return false;
    }
    match kind {
        "PERSON" | "ADDRESS" => {
            if model_program_words(v) {
                return false;
            }
            if kind == "ADDRESS" && v.is_ascii() && !v.chars().any(|c| c.is_ascii_alphabetic()) {
                return false;
            }
            true
        }
        "ACCOUNT" => {
            if v.len() >= 7 && v.len() <= 64 && v.bytes().all(|c| c.is_ascii_hexdigit()) && v.bytes().any(|c| c.is_ascii_lowercase()) {
                return false;
            }
            if model_version_value(v) {
                return false;
            }
            true
        }
        "PHONE" => v.chars().filter(|c| c.is_ascii_digit()).count() >= 7,
        "SECRET" => {
            if model_words_only(v) {
                return false;
            }
            if v.contains(' ') && (v.contains("\": ") || v.contains("\", \"")) {
                return false;
            }
            true
        }
        "EMAIL" => !raw[..start].ends_with('/') && !raw[..start].ends_with(':'),
        _ => true,
    }
}

fn model_spans(raw: &str, opts: &MaskOptions) -> Vec<(usize, usize, String, String)> {
    let Some(found) = crate::privacy_mask::local_model::find(raw) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for sp in found {
        if sp.score < crate::privacy_mask::local_model::MIN_SCORE {
            continue;
        }
        if sp.start >= sp.end || sp.end > raw.len() || !raw.is_char_boundary(sp.start) || !raw.is_char_boundary(sp.end) {
            continue;
        }
        // guard 标签 -> Magpie redact.modelKinds 的占位符 kind（private_url / ip_address /
        // private_date 与 Magpie 一样不进入 mask：URL 由密钥规则处理、日期多为版本/日志）。
        let (kind, secret) = match sp.label.as_str() {
            "private_person" => ("PERSON", false),
            "private_address" => ("ADDRESS", false),
            "phone" => ("PHONE", false),
            "email" => ("EMAIL", false),
            "account" | "payment_card" => ("ACCOUNT", false),
            "common_secret" => ("SECRET", true),
            _ => continue,
        };
        if secret && !opts.secrets || !secret && !opts.personal {
            continue;
        }
        let mut a = sp.start;
        let mut b = sp.end;
        if kind == "SECRET" {
            if let Some(k) = raw[a..b].rfind("\":\"") {
                a += k + 3;
            }
            while a < b && raw[a..].chars().next().map(|c| matches!(c, ' ' | '\t' | '\n' | '\r')).unwrap_or(false) {
                a += raw[a..].chars().next().unwrap().len_utf8();
            }
            while b > a && raw[..b].chars().next_back().map(|c| matches!(c, ' ' | '\t' | '\n' | '\r')).unwrap_or(false) {
                b -= raw[..b].chars().next_back().unwrap().len_utf8();
            }
        } else {
            while a < b && raw[a..].chars().next().map(model_is_delimiter).unwrap_or(false) {
                a += raw[a..].chars().next().unwrap().len_utf8();
            }
            while b > a && raw[..b].chars().next_back().map(model_is_delimiter).unwrap_or(false) {
                b -= raw[..b].chars().next_back().unwrap().len_utf8();
            }
        }
        if a >= b || !raw.is_char_boundary(a) || !raw.is_char_boundary(b) {
            continue;
        }
        let value = &raw[a..b];
        if !model_takes(kind, value) || !model_candidate_fits(raw, a, b, kind, value) {
            continue;
        }
        out.push((a, b, kind.to_string(), value.to_string()));
    }
    out
}

fn mask_core(raw: &str, opts: &MaskOptions, put: PutMode) -> MaskResult {
    if raw.len() < 3 {
        return MaskResult {
            text: raw.to_string(),
            hits: Vec::new(),
        };
    }
    let mut found: Vec<Span> = Vec::new();
    let mut priority = 0usize;

    // 1) 用户自定义规则（优先于内置规则，与 Magpie `customRules` 在前一致）
    for custom in &opts.rules {
        let Some((re, kind)) = custom_rule_regex(custom) else { continue };
        for caps in re.captures_iter(raw) {
            let Some(m) = first_capture(&caps) else { continue };
            if m.start() >= m.end() {
                continue;
            }
            let value = &raw[m.start()..m.end()];
            if blocked_by_allow(value, raw, opts, put) {
                continue;
            }
            found.push(Span {
                start: m.start(),
                end: m.end(),
                kind: kind.clone(),
                by: "yours",
                mode: custom.mode,
                priority,
                value: value.to_string(),
            });
            priority += 1;
        }
    }

    // 2) 用户自定义词
    find_word_spans(raw, opts, &mut found, &mut priority);

    // 3) 内置规则
    for rule in builtin_rules() {
        if !category_enabled(rule, opts) {
            continue;
        }
        if !rule.markers.is_empty() && !rule.markers.iter().any(|m| raw.contains(m)) {
            continue;
        }
        for caps in rule.re.captures_iter(raw) {
            let Some(m) = first_capture(&caps) else { continue };
            if m.start() >= m.end() {
                continue;
            }
            let start = m.start();
            let end = m.end();
            let value = &raw[start..end];
            if !rule.bound.is_empty() {
                let before = raw[..start].chars().next_back();
                let after = raw[end..].chars().next();
                let is_bound = |c: Option<char>| c.map(|c| rule.bound.contains(c)).unwrap_or(false);
                if is_bound(before) || is_bound(after) {
                    continue;
                }
            }
            if let Some(validate) = rule.validator {
                if !validate(value) {
                    continue;
                }
            }
            if rule.kind == "EMAIL" && !email_right_boundary_ok(raw, end) {
                continue;
            }
            if rule.kind == "PHONE" && !phone_allowed(raw, start, end, opts) {
                continue;
            }
            if matches!(rule.kind, "BANK_CARD" | "ID_CARD")
                && order_id_context(raw, start, opts)
            {
                continue;
            }
            if blocked_by_allow(value, raw, opts, put) {
                continue;
            }
            found.push(Span {
                start,
                end,
                kind: rule.kind.to_string(),
                by: "rule",
                mode: None,
                priority,
                value: value.to_string(),
            });
            priority += 1;
        }
    }

    // 3.5) 本地小模型（AstrLink Guard）：补充规则漏掉的 PII / 无上下文密钥。
    // 优先级排在规则之后，与规则重叠时规则胜出（与 Magpie `modelSpans` 并列合成一致）。
    if opts.local_model && (opts.secrets || opts.personal) {
        for (start, end, kind, value) in model_spans(raw, opts) {
            found.push(Span {
                start,
                end,
                kind,
                by: "model",
                mode: None,
                priority,
                value,
            });
            priority += 1;
        }
    }

    if found.is_empty() {
        return MaskResult {
            text: raw.to_string(),
            hits: Vec::new(),
        };
    }

    // 4) 去除重叠：按优先级（规则顺序）选，高优先级先占位；最后按位置输出。
    found.sort_by(|a, b| {
        a.priority
            .cmp(&b.priority)
            .then_with(|| (b.end - b.start).cmp(&(a.end - a.start)))
            .then_with(|| a.start.cmp(&b.start))
    });
    let mut accepted: Vec<Span> = Vec::new();
    for span in found {
        if accepted.iter().any(|s| span.start < s.end && s.start < span.end) {
            continue;
        }
        accepted.push(span);
    }
    accepted.sort_by_key(|s| s.start);

    let mut out = String::with_capacity(raw.len());
    let mut hits = Vec::new();
    let mut cursor = 0usize;
    for span in accepted {
        if span.start < cursor {
            continue;
        }
        out.push_str(&raw[cursor..span.start]);
        let action = effective_action(span.mode, opts.action);
        let mut placeholder = tag(&span.kind, &span.value);
        let head = span
            .value
            .chars()
            .next()
            .map(|c| c.to_string())
            .unwrap_or_default();
        match put {
            PutMode::Scrub => {
                out.push_str(&format!("[REDACTED:{}]", span.kind));
            }
            PutMode::Tag => {
                if action == Action::Warn {
                    out.push_str(&span.value);
                } else {
                    let token = put_value(&span.kind, &span.value, opts, false);
                    placeholder = token.clone();
                    out.push_str(&token);
                }
            }
            PutMode::Remember => {
                if action == Action::Warn {
                    out.push_str(&span.value);
                } else {
                    let token = put_value(&span.kind, &span.value, opts, true);
                    placeholder = token.clone();
                    out.push_str(&token);
                    if action == Action::Mask {
                        keep_masked(&opts.route, raw, &span.value);
                    }
                }
            }
        }
        hits.push(Hit {
            kind: span.kind.clone(),
            by: span.by.to_string(),
            placeholder,
            action: if put == PutMode::Scrub {
                "mask".to_string()
            } else {
                action.as_str().to_string()
            },
            head,
            len: span.value.chars().count(),
        });
        cursor = span.end;
    }
    out.push_str(&raw[cursor..]);
    MaskResult { text: out, hits }
}

fn is_allowed(value: &str, opts: &MaskOptions) -> bool {
    opts.allow.iter().any(|pattern| wildcard_match(pattern, value))
}

/// allow 命中时，若该值在这段文本里之前已经遮罩过（且这次是真正要发出的 Remember 路径），
/// 仍保持遮罩，对应 Magpie `allowkept.go`。
fn blocked_by_allow(value: &str, raw: &str, opts: &MaskOptions, put: PutMode) -> bool {
    if !is_allowed(value, opts) {
        return false;
    }
    // Magpie：仅真正发往某路由（sent && Route != ""，对应 Remember）才查记忆；
    // 命中则保持遮罩（不视作放行）；路由不同 / 未记忆则按 allow 放行。
    let remember = put == PutMode::Remember && !opts.route.is_empty();
    !(remember && masked_before(kept_text(&opts.route, raw), kept_value(value)))
}

/* ── Scrub ──────────────────────────────────────────────────────────── */

/// Magpie `Scrub(s)`：把 Mask 能识别的密钥永久移除为 `[REDACTED:KIND]`，不生成占位符、
/// 不记忆原值（用于请求归档 / 日志等“只保留”场景）。
/// 对 >= 256 字节的长文本做两代记忆化（Magpie `scrubMemo`），长对话每轮重复整段
/// scrub 时不必重跑全部规则；结果与直接 scrub 完全一致。
pub fn scrub(text: &str) -> String {
    const SCRUB_MEMO_MIN: usize = 256;
    const SCRUB_MEMO_ENTRIES: usize = 1 << 15;
    const SCRUB_MEMO_BYTES: usize = 32 << 20;

    #[derive(Default)]
    struct ScrubMemo {
        cur: HashMap<[u8; 32], String>,
        old: HashMap<[u8; 32], String>,
        cur_bytes: usize,
    }
    static SCRUB_MEMO: OnceLock<Mutex<ScrubMemo>> = OnceLock::new();

    if text.len() < SCRUB_MEMO_MIN {
        return scrub_uncached(text);
    }
    let digest: [u8; 32] = Sha256::digest(text.as_bytes()).into();
    {
        let state = SCRUB_MEMO
            .get_or_init(|| Mutex::new(ScrubMemo::default()))
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(out) = state.cur.get(&digest).or_else(|| state.old.get(&digest)) {
            return out.clone();
        }
    }
    let out = scrub_uncached(text);
    {
        let mut state = SCRUB_MEMO
            .get_or_init(|| Mutex::new(ScrubMemo::default()))
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if state.cur.len() >= SCRUB_MEMO_ENTRIES
            || state.cur_bytes + out.len() > SCRUB_MEMO_BYTES
        {
            state.old = std::mem::take(&mut state.cur);
            state.cur_bytes = 0;
        }
        state.cur_bytes += out.len();
        state.cur.insert(digest, out.clone());
    }
    out
}

fn scrub_uncached(text: &str) -> String {
    let opts = MaskOptions {
        secrets: true,
        personal: false,
        action: Action::Mask,
        ..Default::default()
    };
    mask_core(text, &opts, PutMode::Scrub).text
}

/// 字段 / 头名称是否表示秘密值（Magpie `SecretName`）：token / key / password / secret /
/// cookie / authorization / credential；排除 `max_tokens`、`token_count`、`tokens` 等计数。
pub fn secret_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    if n.len() < 3 {
        return false;
    }
    if n.ends_with("tokens") || n.ends_with("token_count") || n == "cursor" || n.ends_with("_cursor") && n.contains("token") {
        return false;
    }
    if n == "key" || n == "pass" || n.ends_with("_pass") {
        return true;
    }
    if n.contains("password") || n.contains("passwd") || n.contains("passphrase") || n.contains("passcode") {
        return true;
    }
    if n.contains("token") || n.contains("secret") || n.contains("cookie") || n.contains("credential") {
        return true;
    }
    if n.contains("authorization") || n.contains("authorisation") {
        return true;
    }
    // 仅以 key 结尾的字段：只认明确前缀（api_key / access_key / private_key / api-key 等）
    for suffix in ["api_key", "apikey", "api-key", "access_key", "access-key", "secret_key", "private_key", "priv_key", "signing_key", "encryption_key", "auth_key"] {
        if n == suffix || n.ends_with(&format!("_{suffix}")) || n.ends_with(&format!("-{suffix}")) {
            return true;
        }
    }
    false
}

/// 键名判断用 kind：优先更具体的名字，便于 UI 统计。
pub fn secret_kind_for_name(name: &str) -> String {
    let n = name.to_ascii_lowercase();
    if n.contains("pass") {
        "PASSWORD".to_string()
    } else if n.contains("token") {
        "TOKEN".to_string()
    } else if n.contains("cookie") {
        "COOKIE".to_string()
    } else if n.contains("authorization") || n.contains("authorisation") {
        "AUTH_HEADER".to_string()
    } else if n.contains("key") {
        "API_KEY".to_string()
    } else if n.contains("credential") {
        "CREDENTIAL".to_string()
    } else {
        "SECRET".to_string()
    }
}

/// Base64 辅助导出（供上层构造 data URL 等场景复用 base64 crate，不额外拉依赖）。
pub fn encode_base64(input: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(input)
}

/// 返回当前 Unix 毫秒（maskrec 记录时间用）。
pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

/// 测试 / 诊断用：当前记住的占位符数量。
pub fn remembered_count() -> usize {
    lock_store().values.len()
}

/// 测试 / 诊断用：占位符格式自检（供调试断言）。
pub fn is_valid_placeholder(s: &str) -> bool {
    is_placeholder_syntax(s)
}

/// 防止未使用警告：保留 HashSet 导入给未来 known 扩展。
#[allow(dead_code)]
fn _unused_hashset(_: HashSet<String>) {}
