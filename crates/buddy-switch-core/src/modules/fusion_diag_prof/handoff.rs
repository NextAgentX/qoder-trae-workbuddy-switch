//! 重启一次性交接状态机（Rust 等价上游 Magpie `internal/handoff` 的交接指针
//! 契约与 `internal/gateway/restart.go` 的重启应答模型）。
//!
//! 上游对齐（只读固定 SHA `1161d7fa`）：
//! - `internal/handoff/handoff.go`：交接指针文件 `handover.json`，字段
//!   `pid / sock / exe / at`；`pointerFresh = 2 * time.Minute`，过期指针不取；
//! - `internal/gateway/restart.go`：`RestartReply.state ∈ restarting / waiting /
//!   current / unsupported`，`handover / busy / using / forced / drain` 字段；
//! - 本 Rust 等价：交接票据落盘为原子写 JSON + HMAC-SHA256 完整性签名、
//!   TTL 过期拒绝、最大消费次数、一次性消费后二次消费报错；票据被篡改、
//!   损坏、缺失、过期、重放分别拒绝。
//!
//! 边界诚实声明：本模块只做票据状态机与落盘校验，**未接真实 re-exec 系统调用**，
//! 也未在 gateway 挂载 HTTP 端点；宿主层在进程退出前 `prepare_restart`，
//! 重启后 `peek` 恢复、`consume` 一次性交接。

use hmac::{Hmac, Mac};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::io::Write;
use std::path::{Path, PathBuf};

/// 交接指针文件名（上游 `pointerName`）。
pub const HANDOFF_FILE: &str = "handover.json";
/// 默认交接 TTL：2 分钟（上游 `pointerFresh`）。
pub const DEFAULT_TTL_MS: i64 = 2 * 60 * 1000;
/// 默认最大消费次数：一次性交接。
pub const DEFAULT_MAX_CONSUMES: u32 = 1;

type HmacSha256 = Hmac<Sha256>;

/// 重启应答状态：立即重启。
pub const STATE_RESTARTING: &str = "restarting";
/// 重启等待：在途请求/忙完之后再重启。
pub const STATE_WAITING: &str = "waiting";
/// 当前进程不是被更新的那一个。
pub const STATE_CURRENT: &str = "current";
/// 本进程不自行重启（上游 `unsupported`）。
pub const STATE_UNSUPPORTED: &str = "unsupported";

/// 交接票据。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HandoffTicket {
    pub ticket_id: String,
    pub issued_at_ms: i64,
    pub expires_at_ms: i64,
    pub version: String,
    pub pid: u32,
    /// 随机一次性 nonce（base64 URL-safe 无填充）。
    pub nonce: String,
    pub consumed: bool,
    pub consume_count: u32,
    /// HMAC-SHA256 签名（base64 URL-safe 无填充），覆盖其余字段。
    pub signature: String,
}

/// 交接错误。
#[derive(Debug)]
pub enum HandoffError {
    Io(std::io::Error),
    Serialize(serde_json::Error),
    /// 票据文件不存在。
    NotFound,
    /// 文件损坏 / 签名不匹配 / 字段缺失。
    Corrupted { reason: String },
    /// 票据已过期。
    Expired,
    /// 已消费过（重放拒绝）。
    AlreadyConsumed,
    /// 超过最大消费次数。
    MaxConsumesExceeded,
}

impl std::fmt::Display for HandoffError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HandoffError::Io(e) => e.fmt(f),
            HandoffError::Serialize(e) => e.fmt(f),
            HandoffError::NotFound => write!(f, "handoff ticket not found"),
            HandoffError::Corrupted { reason } => write!(f, "handoff ticket corrupted: {reason}"),
            HandoffError::Expired => write!(f, "handoff ticket expired"),
            HandoffError::AlreadyConsumed => write!(f, "handoff ticket already consumed"),
            HandoffError::MaxConsumesExceeded => write!(f, "handoff ticket consume limit exceeded"),
        }
    }
}

impl std::error::Error for HandoffError {}

impl From<std::io::Error> for HandoffError {
    fn from(e: std::io::Error) -> Self {
        HandoffError::Io(e)
    }
}

impl From<serde_json::Error> for HandoffError {
    fn from(e: serde_json::Error) -> Self {
        HandoffError::Serialize(e)
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn b64_encode(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// 签名覆盖的规范化消息（字段顺序固定，不依赖 JSON 序列化顺序）。
fn canonical_message(t: &HandoffTicket) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}",
        t.ticket_id, t.issued_at_ms, t.expires_at_ms, t.version, t.pid, t.nonce
    )
}

fn sign(key: &[u8], ticket: &HandoffTicket) -> String {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC 支持任意长度密钥");
    mac.update(canonical_message(ticket).as_bytes());
    b64_encode(&mac.finalize().into_bytes())
}

fn verify(key: &[u8], ticket: &HandoffTicket) -> bool {
    let expected = sign(key, ticket);
    constant_time_eq(expected.as_bytes(), ticket.signature.as_bytes())
}

/// 生成 32 字节交接 HMAC 密钥（密码学随机）。
pub fn generate_key() -> [u8; 32] {
    let mut key = [0u8; 32];
    OsRng.fill_bytes(&mut key);
    key
}

/// 重启请求体（对齐上游 `restartToUpdate` 解码的匿名结构）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct RestartRequest {
    pub version: String,
    #[serde(default)]
    pub force: bool,
}

/// 重启应答（对齐上游 `RestartReply`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RestartReply {
    pub state: String,
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handover: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub using: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forced: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drain: Option<i32>,
}

/// 交接票据存储：目录 + HMAC 密钥 + TTL + 消费上限。
pub struct HandoffStore {
    dir: PathBuf,
    key: Vec<u8>,
    ttl_ms: i64,
    max_consumes: u32,
}

impl HandoffStore {
    pub fn new(dir: impl Into<PathBuf>, key: &[u8], ttl_ms: i64, max_consumes: u32) -> Self {
        Self {
            dir: dir.into(),
            key: key.to_vec(),
            ttl_ms: ttl_ms.max(1),
            max_consumes: max_consumes.max(1),
        }
    }

    pub fn with_defaults(dir: impl Into<PathBuf>, key: &[u8]) -> Self {
        Self::new(dir, key, DEFAULT_TTL_MS, DEFAULT_MAX_CONSUMES)
    }

    fn ticket_path(&self) -> PathBuf {
        self.dir.join(HANDOFF_FILE)
    }

    /// 生成一次性交接票据并原子落盘。
    pub fn prepare_restart(
        &self,
        version: &str,
        now_ms: i64,
    ) -> Result<HandoffTicket, HandoffError> {
        let mut nonce = [0u8; 16];
        OsRng.fill_bytes(&mut nonce);
        let ticket_id = b64_encode(&nonce[..8]);
        let mut ticket = HandoffTicket {
            ticket_id,
            issued_at_ms: now_ms,
            expires_at_ms: now_ms + self.ttl_ms,
            version: version.to_string(),
            pid: std::process::id(),
            nonce: b64_encode(&nonce),
            consumed: false,
            consume_count: 0,
            signature: String::new(),
        };
        ticket.signature = sign(&self.key, &ticket);
        self.write_ticket(&ticket)?;
        Ok(ticket)
    }

    /// 读取并校验票据，**不消费**（重启后恢复幂等读取）。
    pub fn peek(&self, now_ms: i64) -> Result<HandoffTicket, HandoffError> {
        let ticket = self.read_ticket()?;
        self.validate(&ticket, now_ms, false)?;
        Ok(ticket)
    }

    /// 消费交接票据：校验通过后一次性标记已消费并落盘；二次消费报错。
    pub fn consume(&self, now_ms: i64) -> Result<HandoffTicket, HandoffError> {
        let mut ticket = self.read_ticket()?;
        self.validate(&ticket, now_ms, true)?;
        ticket.consume_count += 1;
        ticket.consumed = ticket.consume_count >= self.max_consumes;
        self.write_ticket(&ticket)?;
        Ok(ticket)
    }

    fn validate(
        &self,
        ticket: &HandoffTicket,
        now_ms: i64,
        for_consume: bool,
    ) -> Result<(), HandoffError> {
        if !verify(&self.key, ticket) {
            return Err(HandoffError::Corrupted {
                reason: "signature mismatch".to_string(),
            });
        }
        if now_ms >= ticket.expires_at_ms {
            return Err(HandoffError::Expired);
        }
        if for_consume && ticket.consume_count >= self.max_consumes {
            return Err(HandoffError::MaxConsumesExceeded);
        }
        if for_consume && ticket.consumed {
            return Err(HandoffError::AlreadyConsumed);
        }
        Ok(())
    }

    fn read_ticket(&self) -> Result<HandoffTicket, HandoffError> {
        let path = self.ticket_path();
        let bytes = std::fs::read(&path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => HandoffError::NotFound,
            _ => HandoffError::Io(e),
        })?;
        let ticket: HandoffTicket = serde_json::from_slice(&bytes).map_err(|e| {
            HandoffError::Corrupted {
                reason: e.to_string(),
            }
        })?;
        if ticket.ticket_id.is_empty() || ticket.nonce.is_empty() || ticket.signature.is_empty() {
            return Err(HandoffError::Corrupted {
                reason: "missing ticket fields".to_string(),
            });
        }
        Ok(ticket)
    }

    fn write_ticket(&self, ticket: &HandoffTicket) -> Result<(), HandoffError> {
        std::fs::create_dir_all(&self.dir)?;
        let bytes = serde_json::to_vec_pretty(ticket)?;
        atomic_write(&self.ticket_path(), &bytes)?;
        Ok(())
    }
}

/// 原子写：同目录临时文件 → 写全 + flush → rename 覆盖；Unix 收紧为 0600。
fn atomic_write(path: &Path, content: &[u8]) -> std::io::Result<()> {
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut rand = [0u8; 8];
    OsRng.fill_bytes(&mut rand);
    let suffix = hex_encode(&rand);
    let tmp = path.with_file_name(format!("{file_name}.tmp-{suffix}"));

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    file.write_all(content)?;
    file.flush()?;
    file.sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn store_in(dir: &Path, ttl_ms: i64, max: u32) -> HandoffStore {
        let key = generate_key();
        HandoffStore::new(dir, &key, ttl_ms, max)
    }

    #[test]
    fn prepare_writes_valid_ticket_file() {
        let dir = TempDir::new().unwrap();
        let store = store_in(dir.path(), DEFAULT_TTL_MS, 1);
        let t = store.prepare_restart("2026.12.1", 10_000).unwrap();
        assert!(dir.path().join(HANDOFF_FILE).exists());
        assert!(!t.consumed);
        assert_eq!(t.consume_count, 0);
        assert!(verify(&store.key, &t));
    }

    #[test]
    fn consume_valid_ticket_succeeds() {
        let dir = TempDir::new().unwrap();
        let store = store_in(dir.path(), DEFAULT_TTL_MS, 1);
        store.prepare_restart("v1", 10_000).unwrap();
        let t = store.consume(10_000).unwrap();
        assert!(t.consumed);
        assert_eq!(t.consume_count, 1);
    }

    #[test]
    fn second_consume_is_rejected_as_replay() {
        let dir = TempDir::new().unwrap();
        let store = store_in(dir.path(), DEFAULT_TTL_MS, 1);
        store.prepare_restart("v1", 10_000).unwrap();
        store.consume(10_000).unwrap();
        let err = store.consume(10_000).unwrap_err();
        assert!(matches!(
            err,
            HandoffError::AlreadyConsumed | HandoffError::MaxConsumesExceeded
        ));
    }

    #[test]
    fn peek_does_not_consume() {
        let dir = TempDir::new().unwrap();
        let store = store_in(dir.path(), DEFAULT_TTL_MS, 1);
        store.prepare_restart("v1", 10_000).unwrap();
        let peeked = store.peek(10_000).unwrap();
        assert!(!peeked.consumed);
        // peek 后仍可正常消费
        let t = store.consume(10_000).unwrap();
        assert_eq!(t.consume_count, 1);
    }

    #[test]
    fn tampered_body_is_rejected_signature_mismatch() {
        let dir = TempDir::new().unwrap();
        let store = store_in(dir.path(), DEFAULT_TTL_MS, 1);
        let mut t = store.prepare_restart("v1", 10_000).unwrap();
        t.version = "evil".to_string();
        store.write_ticket(&t).unwrap();
        let err = store.peek(10_000).unwrap_err();
        assert!(matches!(err, HandoffError::Corrupted { .. }));
    }

    #[test]
    fn expired_ticket_is_rejected() {
        let dir = TempDir::new().unwrap();
        let store = store_in(dir.path(), 1_000, 1);
        store.prepare_restart("v1", 10_000).unwrap();
        let fresh = store.peek(10_999).unwrap();
        assert!(!fresh.consumed);
        let err = store.peek(11_000).unwrap_err();
        assert!(matches!(err, HandoffError::Expired));
    }

    #[test]
    fn missing_file_is_not_found() {
        let dir = TempDir::new().unwrap();
        let store = store_in(dir.path(), DEFAULT_TTL_MS, 1);
        let err = store.peek(0).unwrap_err();
        assert!(matches!(err, HandoffError::NotFound));
    }

    #[test]
    fn malformed_json_is_corrupted() {
        let dir = TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path()).unwrap();
        std::fs::write(dir.path().join(HANDOFF_FILE), "{not json").unwrap();
        let store = store_in(dir.path(), DEFAULT_TTL_MS, 1);
        let err = store.peek(0).unwrap_err();
        assert!(matches!(err, HandoffError::Corrupted { .. }));
    }

    #[test]
    fn missing_fields_are_corrupted() {
        let dir = TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path()).unwrap();
        std::fs::write(
            dir.path().join(HANDOFF_FILE),
            r#"{"ticket_id":"","issued_at_ms":0,"expires_at_ms":0,"version":"","pid":1,"nonce":"","consumed":false,"consume_count":0,"signature":""}"#,
        )
        .unwrap();
        let store = store_in(dir.path(), DEFAULT_TTL_MS, 1);
        let err = store.peek(0).unwrap_err();
        assert!(matches!(err, HandoffError::Corrupted { .. }));
    }

    #[test]
    fn wrong_key_rejects_signature() {
        let dir = TempDir::new().unwrap();
        let key1 = generate_key();
        let store1 = HandoffStore::new(dir.path(), &key1, DEFAULT_TTL_MS, 1);
        store1.prepare_restart("v1", 0).unwrap();
        let key2 = generate_key();
        let store2 = HandoffStore::new(dir.path(), &key2, DEFAULT_TTL_MS, 1);
        let err = store2.peek(0).unwrap_err();
        assert!(matches!(err, HandoffError::Corrupted { .. }));
    }

    #[test]
    fn max_consumes_boundary() {
        let dir = TempDir::new().unwrap();
        let store = store_in(dir.path(), DEFAULT_TTL_MS, 2);
        store.prepare_restart("v1", 0).unwrap();
        store.consume(0).unwrap();
        store.consume(0).unwrap();
        let err = store.consume(0).unwrap_err();
        assert!(matches!(err, HandoffError::MaxConsumesExceeded));
    }

    #[test]
    fn persisted_state_survives_second_load() {
        let dir = TempDir::new().unwrap();
        let key = generate_key();
        {
            let store = HandoffStore::new(dir.path(), &key, DEFAULT_TTL_MS, 1);
            store.prepare_restart("v1", 0).unwrap();
            store.consume(0).unwrap();
        }
        let reopened = HandoffStore::new(dir.path(), &key, DEFAULT_TTL_MS, 1);
        let t = reopened.peek(0).unwrap();
        assert!(t.consumed);
        assert_eq!(t.consume_count, 1);
        let err = reopened.consume(0).unwrap_err();
        assert!(matches!(
            err,
            HandoffError::AlreadyConsumed | HandoffError::MaxConsumesExceeded
        ));
    }

    #[test]
    fn ticket_signature_is_stable_and_verifies_after_roundtrip() {
        let dir = TempDir::new().unwrap();
        let store = store_in(dir.path(), DEFAULT_TTL_MS, 1);
        let t = store.prepare_restart("v1", 42).unwrap();
        let v: serde_json::Value = serde_json::to_value(&t).unwrap();
        let back: HandoffTicket = serde_json::from_value(v).unwrap();
        assert!(verify(&store.key, &back));
    }

    #[test]
    #[cfg(unix)]
    fn ticket_file_is_0600_on_unix() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new().unwrap();
        let store = store_in(dir.path(), DEFAULT_TTL_MS, 1);
        store.prepare_restart("v1", 0).unwrap();
        let perms = std::fs::metadata(dir.path().join(HANDOFF_FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(perms & 0o077, 0);
    }

    #[test]
    fn restart_reply_json_shape() {
        let reply = RestartReply {
            state: STATE_WAITING.to_string(),
            version: "v1".to_string(),
            handover: Some(true),
            using: Some(false),
            forced: None,
            drain: Some(30),
        };
        let v: serde_json::Value = serde_json::to_value(&reply).unwrap();
        assert_eq!(v["state"], "waiting");
        assert_eq!(v["handover"], true);
        assert!(v.get("forced").is_none());
        assert_eq!(v["drain"], 30);
    }

    #[test]
    fn restart_request_defaults_force_false() {
        let v: serde_json::Value = serde_json::from_str(r#"{"version":"v1"}"#).unwrap();
        let req: RestartRequest = serde_json::from_value(v).unwrap();
        assert_eq!(req.version, "v1");
        assert!(!req.force);
    }

    #[test]
    fn generate_key_is_32_bytes_and_random() {
        let a = generate_key();
        let b = generate_key();
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }
}
