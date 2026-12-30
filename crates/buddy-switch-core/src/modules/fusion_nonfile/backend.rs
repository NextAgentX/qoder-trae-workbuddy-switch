//! 三类非文件通道共享的四阶段后端契约（`dry_run` / `apply` / `verify` / `restore`）、错误与快照辅助。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fmt;
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 通道类别（三类非文件通道）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    SqliteConfig,
    ImportLink,
    LocalApi,
}

/// `Added` 三态探测结果（精确对应上游 `Added func() (added, known bool)` 的四种取值情况）：
/// - `probe == nil`（App 不提供读取方式）→ `Unknown { reason: NoProbeExposed }`；
/// - `known == false`（读不出数据库或配置文件）→ `Unknown { reason: ProbeReadFailed }`；
/// - `(true, true)` → `Added`（只有这个状态允许显示“已接入”）；
/// - `(false, true)` → `NotAdded`（只有这个状态允许显示“未接入”）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AddedStatus {
    Added,
    NotAdded,
    Unknown { reason: UnknownReason },
}

/// 未知态原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnknownReason {
    NoProbeExposed,
    ProbeReadFailed,
}

impl AddedStatus {
    /// 面向用户的真实状态文案（未知态永远提示去目标应用确认，绝不谎报已接入/未接入）。
    pub fn user_facing_label(&self) -> &'static str {
        match self {
            Self::Added => "已接入",
            Self::NotAdded => "未接入",
            Self::Unknown { .. } => "请在目标应用确认",
        }
    }

    /// 是否已确认接入。
    pub fn is_confirmed_added(&self) -> bool {
        matches!(self, Self::Added)
    }
}

/// 由上游 `(added, known)` 返回值与 probe 是否存在推导 `AddedStatus`（`probe == None` 对应上游 `Added == nil`）。
pub fn added_status_from_probe(probe: Option<&dyn Fn() -> (bool, bool)>) -> AddedStatus {
    match probe {
        None => AddedStatus::Unknown {
            reason: UnknownReason::NoProbeExposed,
        },
        Some(f) => {
            let (added, known) = f();
            if !known {
                AddedStatus::Unknown {
                    reason: UnknownReason::ProbeReadFailed,
                }
            } else if added {
                AddedStatus::Added
            } else {
                AddedStatus::NotAdded
            }
        }
    }
}

/// 待执行的连接/导入计划。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConnectPlan {
    pub agent_id: String,
    pub channel_kind: ChannelKind,
    pub spec: Value,
}

/// 只读预检结果（零副作用）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DryRunPlan {
    /// 规范化 `ConnectPlan` 的 SHA-256 摘要，绑定后续 `apply` 只能执行同一份计划。
    pub plan_digest: String,
    /// 预检时目标外部状态的摘要，绑定乐观并发（预检后外部状态被改则拒绝 `apply`）。
    pub pre_state_digest: String,
    /// 人类可读的变更摘要（已脱敏，不含密钥明文）。
    pub summary: Value,
}

/// 已落盘的恢复快照句柄。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotHandle {
    pub snapshot_id: String,
    pub snapshot_dir: PathBuf,
    pub pre_state_digest: String,
}

/// `apply` 成功后返回的执行回执（供 `verify` 与 `restore` 使用）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApplyReceipt {
    pub receipt_id: String,
    pub channel_kind: ChannelKind,
    pub plan_digest: String,
    pub snapshot: Option<SnapshotHandle>,
    /// 执行结果摘要（不含明文密钥）。
    pub outcome: Value,
    pub restored: bool,
    pub created_at_unix_ms: i64,
}

/// `verify` 结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyReport {
    pub status: AddedStatus,
    pub checks_passed: Vec<String>,
    pub checks_failed: Vec<String>,
}

impl VerifyReport {
    /// 面向用户的展示文案。
    pub fn user_message(&self) -> &'static str {
        self.status.user_facing_label()
    }
}

/// `restore` 结果（恢复幂等：重复恢复返回 `already_restored = true` 而不破坏后续外部写入）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreReport {
    pub restored: bool,
    pub already_restored: bool,
    /// 若通道本身无法自动撤回外部副作用（如深链需用户在目标 App 内删），给出明确手动操作指引。
    pub manual_action_required: Option<String>,
    pub details: Vec<String>,
}

/// 统一后端错误（消息中绝不携带完整 API Key 或令牌）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendError {
    pub code: &'static str,
    pub message: String,
}

impl BackendError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// 构造错误并对已知密钥串做打码兜底（防御上游返回体回显 key）。
    pub fn with_secret_masked(code: &'static str, message: &str, secrets: &[&str]) -> Self {
        let mut m = message.to_string();
        for &s in secrets {
            if !s.is_empty() {
                m = m.replace(s, "***REDACTED***");
            }
        }
        Self { code, message: m }
    }
}

impl fmt::Display for BackendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}", self.code, self.message)
    }
}

impl std::error::Error for BackendError {}

/// 四阶段统一后端 trait（三类通道共用，调用顺序：`dry_run` → `apply` → `verify` → 可选 `restore`）。
pub trait AgentAdapterBackend: Send + Sync {
    fn channel_kind(&self) -> ChannelKind;
    /// 只读预检：绝不修改目标配置、数据库、外部进程或系统状态。
    fn dry_run(&self, plan: &ConnectPlan) -> Result<DryRunPlan, BackendError>;
    /// 校验预检令牌与状态新鲜度后执行写入/唤起，并留下可恢复快照（若该通道支持回滚）。
    fn apply(&self, plan: &ConnectPlan, dry_run: &DryRunPlan) -> Result<ApplyReceipt, BackendError>;
    /// 探测目标当前真实状态（四阶段测试中的验证环节）。
    fn verify(&self, plan: &ConnectPlan, receipt: &ApplyReceipt) -> Result<VerifyReport, BackendError>;
    /// 恢复到 apply 前状态或安全撤回（必须幂等）。
    fn restore(&self, receipt: &mut ApplyReceipt) -> Result<RestoreReport, BackendError>;
}

/// 规范化 JSON（对象键按字典序递归排序、无空白紧凑序列化）后计算 SHA-256 hex。
pub fn canonical_json_sha256(value: &Value) -> String {
    let mut s = String::new();
    write_canonical_json(value, &mut s);
    sha256_hex(s.as_bytes())
}

/// 字节 SHA-256 hex。
pub fn sha256_hex(b: &[u8]) -> String {
    let d = Sha256::digest(b);
    let mut s = String::with_capacity(64);
    for x in d {
        s.push_str(&format!("{x:02x}"));
    }
    s
}

fn write_canonical_json(v: &Value, out: &mut String) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => {
            out.push_str(&serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into()));
        }
        Value::Array(arr) => {
            out.push('[');
            for (i, item) in arr.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical_json(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(k.as_str()).unwrap_or_else(|_| "\"\"".into()));
                out.push(':');
                write_canonical_json(&map[*k], out);
            }
            out.push('}');
        }
    }
}

/// 计算计划摘要。
pub fn plan_digest(plan: &ConnectPlan) -> String {
    canonical_json_sha256(&serde_json::json!({
        "agent_id": plan.agent_id,
        "channel_kind": plan.channel_kind,
        "spec": plan.spec,
    }))
}

/// 当前 Unix 毫秒时间戳。
pub fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 对敏感密钥做展示脱敏（只保留末 4 位）。
pub fn mask_secret(secret: &str) -> String {
    let chars: Vec<char> = secret.chars().collect();
    if chars.len() <= 4 {
        "****".to_string()
    } else {
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("****{tail}")
    }
}

/// 校验本地 HTTP 端点 URL 必须仅使用 `http://` 且主机为回环地址（`localhost` / `127.0.0.0/8` / `::1`），不允许 userinfo。
pub fn ensure_loopback_http_base_url(raw: &str) -> Result<String, BackendError> {
    let u = reqwest::Url::parse(raw).map_err(|e| BackendError::new("invalid_url", format!("URL 解析失败：{e}")))?;
    if u.scheme() != "http" {
        return Err(BackendError::new("scheme_rejected", "本地 API 通道仅允许 http:// 回环地址"));
    }
    if !u.username().is_empty() || u.password().is_some() {
        return Err(BackendError::new("userinfo_rejected", "本地 API 地址不允许嵌入账号口令"));
    }
    let host_ok = match u.host_str() {
        Some(h) if h.eq_ignore_ascii_case("localhost") => true,
        Some(h) if h.trim_start_matches('[').trim_end_matches(']').parse::<std::net::IpAddr>().map(|ip| ip.is_loopback()).unwrap_or(false) => true,
        _ => false,
    };
    if !host_ok {
        return Err(BackendError::new(
            "non_loopback_host",
            format!("本地 API 通道拒绝非回环主机：{:?}", u.host_str()),
        ));
    }
    Ok(raw.trim_end_matches('/').to_string())
}

/// RFC 3986 path segment 百分号编码（对应 Go `url.PathEscape` 对路径段的编码）。
pub fn percent_encode_path_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        let unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~');
        if unreserved {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// 原子写入标记文件（供幂等恢复标记等场景使用）。
pub fn write_marker_file_atomic(path: &Path, bytes: &[u8]) -> Result<(), BackendError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| BackendError::new("marker_dir_error", e.to_string()))?;
    }
    let tmp = path.with_file_name(format!(
        ".marker-{}-{}.tmp",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::write(&tmp, bytes).map_err(|e| BackendError::new("marker_write_error", e.to_string()))?;
    if let Err(first) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(path);
        std::fs::rename(&tmp, path).map_err(|e| BackendError::new("marker_rename_error", format!("{first} / {e}")))?;
    }
    Ok(())
}

/// 跨进程文件互斥锁 RAII 守卫（`create_new` 原子创建锁文件；超时后返回错误；Drop 自动删除）。
/// 对存在超过 `stale_after`（默认 10 分钟）的残留锁文件做陈旧锁回收，避免上次进程崩溃留下死锁。
pub struct ExclusiveFileLock {
    lock_path: PathBuf,
}

impl ExclusiveFileLock {
    pub fn acquire(target_data_path: &Path, wait_timeout: Duration) -> Result<Self, BackendError> {
        Self::acquire_with_stale(target_data_path, wait_timeout, Duration::from_secs(600))
    }

    pub fn acquire_with_stale(
        target_data_path: &Path,
        wait_timeout: Duration,
        stale_after: Duration,
    ) -> Result<Self, BackendError> {
        let mut lock_name = target_data_path
            .file_name()
            .map(|s| s.to_os_string())
            .unwrap_or_else(|| "data".into());
        lock_name.push(".buddy-switch.lock");
        let lock_path = target_data_path.with_file_name(lock_name);
        if let Some(parent) = lock_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let start = std::time::Instant::now();
        loop {
            match OpenOptions::new().write(true).create_new(true).open(&lock_path) {
                Ok(mut f) => {
                    use std::io::Write;
                    let _ = write!(f, "{}", std::process::id());
                    let _ = f.flush();
                    return Ok(Self { lock_path });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let mut removed_stale = false;
                    if let Ok(meta) = std::fs::metadata(&lock_path) {
                        if let Ok(modified) = meta.modified() {
                            if let Ok(age) = SystemTime::now().duration_since(modified) {
                                if age > stale_after {
                                    removed_stale = std::fs::remove_file(&lock_path).is_ok();
                                }
                            }
                        }
                    }
                    if removed_stale {
                        continue;
                    }
                    if start.elapsed() >= wait_timeout {
                        return Err(BackendError::new(
                            "lock_timeout",
                            format!("等待目标配置文件锁超时：{}", lock_path.display()),
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(30));
                }
                Err(e) => {
                    return Err(BackendError::new("lock_io_error", format!("创建锁文件失败：{e}")));
                }
            }
        }
    }
}

impl Drop for ExclusiveFileLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.lock_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn added_three_state_mapping_exact_upstream() {
        assert_eq!(added_status_from_probe(None).user_facing_label(), "请在目标应用确认");
        assert_eq!(
            added_status_from_probe(Some(&|| (false, false))).user_facing_label(),
            "请在目标应用确认",
            "上游注释明确：known=false 是 unknown，绝不能当作 'not added'"
        );
        assert_eq!(added_status_from_probe(Some(&|| (true, false))).user_facing_label(), "请在目标应用确认");
        assert_eq!(added_status_from_probe(Some(&|| (false, true))).user_facing_label(), "未接入");
        assert_eq!(added_status_from_probe(Some(&|| (true, true))).user_facing_label(), "已接入");
        assert!(!added_status_from_probe(None).is_confirmed_added());
    }

    #[test]
    fn canonical_json_order_independent() {
        let a = serde_json::json!({"b": [1, {"z": true, "a": null}], "a": "你好"});
        let b = serde_json::json!({"a": "你好", "b": [1, {"a": null, "z": true}]});
        assert_eq!(canonical_json_sha256(&a), canonical_json_sha256(&b));
        assert_ne!(canonical_json_sha256(&serde_json::json!([1, 2])), canonical_json_sha256(&serde_json::json!([2, 1])));
    }

    #[test]
    fn loopback_http_url_guard_blocks_non_loopback() {
        assert!(ensure_loopback_http_base_url("http://localhost:23001/").is_ok());
        assert!(ensure_loopback_http_base_url("http://127.0.0.1:23001").is_ok());
        assert!(ensure_loopback_http_base_url("http://[::1]:23001").is_ok());
        assert!(ensure_loopback_http_base_url("https://localhost:23001").is_err());
        assert!(ensure_loopback_http_base_url("http://192.168.1.5:23001").is_err());
        assert!(ensure_loopback_http_base_url("http://0.0.0.0:23001").is_err());
        assert!(ensure_loopback_http_base_url("http://user:pw@localhost:23001").is_err());
        assert!(ensure_loopback_http_base_url("file:///etc/passwd").is_err());
    }

    #[test]
    fn exclusive_file_lock_serializes_and_cleans_up_on_drop() {
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("test.db");
        std::fs::write(&db, b"x").unwrap();
        let guard = ExclusiveFileLock::acquire(&db, Duration::from_millis(100)).unwrap();
        let lock_files: Vec<_> = std::fs::read_dir(tmp.path()).unwrap().filter_map(|e| e.ok()).collect();
        assert!(lock_files.iter().any(|e| e.file_name().to_string_lossy().contains(".lock")));
        let again = ExclusiveFileLock::acquire(&db, Duration::from_millis(80));
        assert!(again.is_err(), "锁未释放时其它获取者必须超时失败");
        drop(guard);
        assert!(ExclusiveFileLock::acquire(&db, Duration::from_millis(100)).is_ok(), "释放后必须立即可重新获取");
    }

    #[test]
    fn backend_error_masks_secrets_and_pathescape_matches_go() {
        let e = BackendError::with_secret_masked("http_err", "upstream failed with sk-secret-abcdef", &["sk-secret-abcdef"]);
        assert!(!e.to_string().contains("sk-secret-abcdef"));
        assert_eq!(mask_secret("sk-123456789"), "****6789");
        assert_eq!(mask_secret("abc"), "****");
        assert_eq!(percent_encode_path_segment("default profile/1"), "default%20profile%2F1");
        assert_eq!(percent_encode_path_segment("ok-_.~"), "ok-_.~");
    }
}
