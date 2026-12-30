//! COMP-23 账本诚实性强化（FP-17 / `CC-PRX-43` / `MG-16-05` / `MG-16-06` / `MG-04-04` 部分）。
//!
//! 设计依据（固定 SHA 上游源码）：
//! - Magpie `1161d7fa77716470b9113980abd2404f0cfa0b2b`：
//!   - `internal/sessions/kept_calls.go`、`internal/sessions/calls.go`（`msgCalls`）
//!   - `internal/provider/quota_history.go`、`quota_misses.go`、`quota_last.go`、
//!     `quota_alert.go`、`checkin_alert.go`
//!   - `internal/usage/ledger.go`、`period_range.go`、`feed.go`、`request_query.go`、
//!     `usage.go`、`internal/usageapi/params.go`、`usageapi.go`、
//!     `internal/gateway/usage_api.go`、`usage_ingest.go`、`docs/reference.md`
//! - cc-switch `c4c6674d53fcbe511d9880bd089f2ee062ab169a`：
//!   - `src-tauri/src/proxy/usage/logger.rs`（`CC-PRX-43`：`proxy_request_logs` 的
//!     `request_id` 语义去重、会话先导行替换、`UsageSemantic` 元组 JSON 的 SHA-256
//!     碰撞回退 `<id>:collision:<sha256>`、SHA 真冲突拒写）。
//!
//! 编号口径诚实说明：
//! 模型 `fp-model-v2.json` 给 `COMP-23.mg_ids` 填的是 `MG-13-01`/`MG-13-02`，但在同一模型的
//! `mg_desc` 中这两个编号分别是“结构化长期记忆库”和“对话记忆蒸馏/Dreaming”（属于记忆域，
//! 已由 `fusion_memory` 覆盖）。与账本诚实性、配额/余额曲线、用量 API 实际对应的上游条目是
//! `MG-16-05`（多维用量查询 API 与 `/v1/magpie/quotas[/history]`）、`MG-16-06`（会话日志用量
//! 聚合）及 `docs/reference.md` Files 节中的 `kept-calls/`、`quota-misses.json`、
//! `usage-alerts.json`/`checkin-alerts.json` 契约。本模块以真实上游源码契约为准。

pub mod alerts;
pub mod api;
pub mod history;
pub mod ingest;
pub mod kept;
pub mod params;
pub mod store;

pub use api::{LedgerStore, UsageRow};
pub use history::{MissDecision, QuotaInput, QuotaPointInput, QuotaWindowInput};
pub use ingest::{ingest_reported, parse_ingest_records, ReportedRecord};
pub use kept::{numbers_only, with_kept, with_kept_and_drop, KeptCall, KeptStore, SessionCall};
pub use params::{Filter, ParamError, PeriodSpec, RawQuery};
pub use store::ProxyLogOutcome;

#[cfg(test)]
mod tests;

use std::fmt;

use chrono::{DateTime, SecondsFormat, TimeZone, Utc};
use rand_core::{OsRng, RngCore};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

/// 网关 usage API 的统一 HTTP 结果（纯逻辑层返回状态码与 JSON 体，供宿主 axum 直接转响应）。
#[derive(Debug, Clone, PartialEq)]
pub struct HttpReply {
    pub status: u16,
    pub body: Value,
}

impl HttpReply {
    pub fn new(status: u16, body: Value) -> Self {
        Self { status, body }
    }

    pub fn to_json_string(&self) -> String {
        serde_json::to_string(&self.body).unwrap_or_else(|_| "{}".to_string())
    }
}

pub const USAGE_REFUSED: &str = "magpie's usage is told to another machine only when magpie is shared on the local network (Settings → Network and sharing → Share on local network) and the request carries its API key (Authorization: Bearer <key> or x-api-key: <key>)";
pub const KEY_HELD_CODE: &str = "gateway_key_held";

/// 上游 `errorTypeFor(status)`（OpenAI/Chat 协议形状）：400/403/404/413/429/529 各自精确映射。
pub fn error_type_for(status: u16) -> &'static str {
    match status {
        400 => "invalid_request_error",
        401 => "authentication_error",
        403 => "permission_error",
        404 => "not_found_error",
        413 => "request_too_large",
        429 => "rate_limit_error",
        529 => "overloaded_error",
        _ => "api_error",
    }
}

/// 上游 `writeError`（`writeErrorAs`）OpenAI chat 错误信封：
/// `{"error":{"message":...,"type":<error_type_for>}}`；`code`/`param` 仅在给定时附带。
/// 上游 `writeErrorAs` 默认（Chat）分支：固定输出 `message`、`type`、`code`、`param` 四个键（无值时为 `null`）。
pub fn write_error_reply(status: u16, msg: &str, code: Option<&str>, param: Option<&str>) -> HttpReply {
    let mut err = Map::new();
    err.insert("message".to_string(), json!(msg));
    err.insert("type".to_string(), json!(error_type_for(status)));
    err.insert("code".to_string(), code.map_or(Value::Null, |c| json!(c)));
    err.insert("param".to_string(), param.map_or(Value::Null, |p| json!(p)));
    HttpReply::new(
        status,
        Value::Object(Map::from_iter([("error".to_string(), Value::Object(err))])),
    )
}

/// 上游 `refuseHeld`：受限/预算/模型/账户受限的网关 Key 的 403（`type=permission_error`, `code=gateway_key_held`，无 `param` 键）。
pub fn refuse_held_reply(msg: &str) -> HttpReply {
    HttpReply::new(
        403,
        json!({"error": {"message": msg, "type": "permission_error", "code": KEY_HELD_CODE}}),
    )
}

/// 上游 `access.Identity` 的调用方摘要（供纯逻辑层判定 local/shared/held/browser/key）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CallerIdentity {
    /// 是否本机回环调用。
    pub local: bool,
    /// 是否远端在开启局域网共享且携带有效网关 Key 时放行。
    pub shared_with_key: bool,
    /// 网关 Key id（无 Key 为空串）。
    pub key_id: String,
    /// 是否带浏览器来源标记（Origin 等）。
    pub from_browser: bool,
    /// 是否受额度限制（budget / spend cap，`access.Identity.Limited()`）。
    pub limited: bool,
    /// 是否受模型或账户限制（`access.Identity.Restricted()`）。
    pub restricted: bool,
}

impl CallerIdentity {
    pub fn local() -> Self {
        Self {
            local: true,
            ..Self::default()
        }
    }

    /// 上游 `heldKey(who)`：`KeyID != "" && (Limited() || Restricted())`。
    pub fn is_held(&self) -> bool {
        !self.key_id.is_empty() && (self.limited || self.restricted)
    }

    pub fn allowed_read(&self) -> bool {
        self.local || self.shared_with_key
    }
}

/// 账本/保留记录/历史/告警子系统的内部错误类型。
#[derive(Debug, Clone, PartialEq)]
pub enum LedgerError {
    Sqlite(String),
    Io(String),
    Json(String),
    Time(String),
    InvalidArgument(String),
    Unreadable(String),
    CollisionConflict(String),
}

impl fmt::Display for LedgerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LedgerError::Sqlite(m) => write!(f, "sqlite error: {m}"),
            LedgerError::Io(m) => write!(f, "io error: {m}"),
            LedgerError::Json(m) => write!(f, "json error: {m}"),
            LedgerError::Time(m) => write!(f, "time error: {m}"),
            LedgerError::InvalidArgument(m) => write!(f, "invalid argument: {m}"),
            LedgerError::Unreadable(m) => write!(f, "unreadable file: {m}"),
            LedgerError::CollisionConflict(m) => write!(f, "collision conflict: {m}"),
        }
    }
}

impl std::error::Error for LedgerError {}

impl From<rusqlite::Error> for LedgerError {
    fn from(e: rusqlite::Error) -> Self {
        LedgerError::Sqlite(e.to_string())
    }
}

impl From<serde_json::Error> for LedgerError {
    fn from(e: serde_json::Error) -> Self {
        LedgerError::Json(e.to_string())
    }
}

impl From<std::io::Error> for LedgerError {
    fn from(e: std::io::Error) -> Self {
        LedgerError::Io(e.to_string())
    }
}

pub(crate) fn sha256_hex(data: &[u8]) -> String {
    let sum = Sha256::digest(data);
    let mut s = String::with_capacity(64);
    for b in sum {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

pub(crate) fn random_hex(byte_len: usize) -> String {
    let mut buf = vec![0u8; byte_len];
    OsRng.fill_bytes(&mut buf);
    let mut s = String::with_capacity(byte_len * 2);
    for b in buf {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// 按 Unicode 字符（code point）截断

/// 与 Go `time.Time.MarshalJSON` 的 `time.RFC3339Nano` 格式一致（UTC，整秒不带小数，小数去尾零）。
pub fn format_rfc3339_ns(ns: i64) -> String {
    let secs = ns.div_euclid(1_000_000_000);
    let sub_nanos = ns.rem_euclid(1_000_000_000) as u32;
    let Some(dt) = Utc.timestamp_opt(secs, sub_nanos).single() else {
        return "1970-01-01T00:00:00Z".to_string();
    };
    if sub_nanos == 0 {
        dt.to_rfc3339_opts(SecondsFormat::Secs, true)
    } else {
        let base = dt.format("%Y-%m-%dT%H:%M:%S").to_string();
        let frac = format!("{sub_nanos:09}");
        let trimmed = frac.trim_end_matches('0');
        format!("{base}.{trimmed}Z")
    }
}

/// 解析 RFC 3339 时间串为 Unix 纳秒；支持 `Z` 或 `±HH:MM` 偏移及可变长度小数秒。
pub fn parse_rfc3339_ns(s: &str) -> Option<i64> {
    let dt: DateTime<chrono::FixedOffset> = DateTime::parse_from_rfc3339(s).ok()?;
    let secs = dt.timestamp();
    let nanos = i64::from(dt.timestamp_subsec_nanos());
    secs.checked_mul(1_000_000_000)?.checked_add(nanos)
}

/// Unix 纳秒 -> `YYYY-MM`（UTC 月份键）。
pub(crate) fn month_utc_of_ns(ns: i64) -> Option<String> {
    let secs = ns.div_euclid(1_000_000_000);
    let sub = ns.rem_euclid(1_000_000_000) as u32;
    let dt = Utc.timestamp_opt(secs, sub).single()?;
    Some(dt.format("%Y-%m").to_string())
}

/// Windows 下 `std::fs::rename` 不覆盖已存在的目标文件；用 `MoveFileExW(REPLACE_EXISTING|WRITE_THROUGH)`
/// 做真正原子替换。非 Windows 平台 `rename` 本身原子覆盖。
pub(crate) fn atomic_replace_file(tmp: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        extern "system" {
            fn MoveFileExW(existing: *const u16, new_path: *const u16, flags: u32) -> i32;
        }
        const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
        const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
        let src: Vec<u16> = tmp.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let dst_w: Vec<u16> = dst.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let ok = unsafe {
            MoveFileExW(
                src.as_ptr(),
                dst_w.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok != 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }
    #[cfg(not(windows))]
    {
        std::fs::rename(tmp, dst)
    }
}

pub(crate) fn atomic_write_bytes(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp_name = format!(
        ".{}.tmp-{}",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("ledger"),
        random_hex(6)
    );
    let tmp_path = path.with_file_name(tmp_name);
    let write_res = (|| {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        atomic_replace_file(&tmp_path, path)
    })();
    if write_res.is_err() {
        let _ = std::fs::remove_file(&tmp_path);
    }
    write_res
}

/// 跨进程互斥文件锁（Windows delete-pending 下 `create_new` 可能返回 `PermissionDenied`，
/// 持有句柄直到 Drop 时先关闭句柄再删除锁文件，与 `fusion_relocate` 同一纪律）。
pub(crate) struct FileLockGuard {
    path: std::path::PathBuf,
    file: Option<std::fs::File>,
}

impl Drop for FileLockGuard {
    fn drop(&mut self) {
        drop(self.file.take());
        for attempt in 0..40 {
            match std::fs::remove_file(&self.path) {
                Ok(()) => break,
                Err(_) if attempt < 39 => std::thread::sleep(std::time::Duration::from_millis(5)),
                Err(_) => break,
            }
        }
    }
}

pub(crate) fn acquire_file_lock(path: &std::path::Path, timeout_ms: u64) -> Result<FileLockGuard, LedgerError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
    loop {
        match std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
            Ok(f) => {
                return Ok(FileLockGuard {
                    path: path.to_path_buf(),
                    file: Some(f),
                })
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::AlreadyExists
                    || e.kind() == std::io::ErrorKind::PermissionDenied =>
            {
                if std::time::Instant::now() >= deadline {
                    return Err(LedgerError::Io(format!(
                        "timed out waiting for file lock {}",
                        path.display()
                    )));
                }
                std::thread::sleep(std::time::Duration::from_millis(8));
            }
            Err(e) => return Err(LedgerError::Io(e.to_string())),
        }
    }
}
