//! 登录 flow 内存状态机：`pending → done | error | expired`，任意非终态可 `cancelled`。
//!
//! - 内存 store（`HashMap<flowId, FlowRecord>`），不落盘：登录会话是短生命周期（TTL 默认 15 分钟）；
//! - 终态（done / error / expired / cancelled）不再接受提交或轮询推进；
//! - 秘密（device_code / code_verifier / oauth_state）只在本进程内存里流转，不回应前端。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use serde_json::Value;

/// 默认登录流程 TTL（毫秒）：15 分钟。
pub const DEFAULT_TTL_MS: i64 = 15 * 60 * 1000;

/// flow 交互形态（对应 `login_start` 出参 `kind`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlowKind {
    Device,
    Browser,
    Paste,
    Cli,
    Snapshot,
}

impl FlowKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            FlowKind::Device => "device",
            FlowKind::Browser => "browser",
            FlowKind::Paste => "paste",
            FlowKind::Cli => "cli",
            FlowKind::Snapshot => "snapshot",
        }
    }
}

/// flow 状态（终态 = Done / Error / Expired / Cancelled）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlowState {
    Pending,
    Done { account_id: String },
    Error { message: String },
    Expired,
    Cancelled,
}

impl FlowState {
    pub fn is_terminal(&self) -> bool {
        !matches!(self, FlowState::Pending)
    }

    /// 对外轮询状态名：`pending | done | error | expired`（cancelled 映射为 error）。
    pub fn poll_status(&self) -> &'static str {
        match self {
            FlowState::Pending => "pending",
            FlowState::Done { .. } => "done",
            FlowState::Error { .. } | FlowState::Cancelled => "error",
            FlowState::Expired => "expired",
        }
    }
}

/// 一条登录流程记录。
#[derive(Clone, Debug)]
pub struct FlowRecord {
    pub id: String,
    pub agent_id: String,
    pub method: String,
    pub kind: FlowKind,
    pub state: FlowState,
    pub created_at: i64,
    pub expires_at: i64,
    /// 设备码流：用户输入码 / 验证页 / 设备码 / 轮询间隔（秒）。
    pub user_code: Option<String>,
    pub verify_url: Option<String>,
    pub device_code: Option<String>,
    pub interval_secs: u64,
    /// 浏览器 PKCE / 粘贴回调流：授权页 URL / PKCE verifier / state。
    pub url: Option<String>,
    pub code_verifier: Option<String>,
    pub oauth_state: Option<String>,
    /// relogin：完成后原地刷新该账号（不新建行）。
    pub relogin_account_id: Option<String>,
    /// adapter 私有状态（如 GHE domain / OIDC token_endpoint / issuer），仅内存。
    pub meta: Value,
    pub error: Option<String>,
}

impl FlowRecord {
    pub fn is_expired(&self, now: i64) -> bool {
        matches!(self.state, FlowState::Pending) && now >= self.expires_at
    }

    /// 按当前时间推进过期；返回推进后的状态（不修改自身）。
    pub fn effective_state(&self, now: i64) -> FlowState {
        if self.is_expired(now) {
            FlowState::Expired
        } else {
            self.state.clone()
        }
    }

    /// 对外投影 `login_poll` 出参（只回状态与 accountId / error）。
    pub fn poll_view(&self, now: i64) -> Value {
        let state = self.effective_state(now);
        match state {
            FlowState::Done { account_id } => serde_json::json!({
                "status": "done",
                "accountId": account_id,
                "error": Value::Null,
            }),
            FlowState::Error { message } => serde_json::json!({
                "status": "error",
                "accountId": Value::Null,
                "error": message,
            }),
            FlowState::Cancelled => serde_json::json!({
                "status": "error",
                "accountId": Value::Null,
                "error": "登录流程已取消",
            }),
            FlowState::Expired => serde_json::json!({
                "status": "expired",
                "accountId": Value::Null,
                "error": "登录流程已过期，请重新发起",
            }),
            FlowState::Pending => serde_json::json!({
                "status": "pending",
                "accountId": Value::Null,
                "error": Value::Null,
            }),
        }
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn store() -> &'static Mutex<HashMap<String, FlowRecord>> {
    static FLOWS: OnceLock<Mutex<HashMap<String, FlowRecord>>> = OnceLock::new();
    FLOWS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock_store() -> std::sync::MutexGuard<'static, HashMap<String, FlowRecord>> {
    store().lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 登记一条新 flow。
pub fn insert(record: FlowRecord) {
    lock_store().insert(record.id.clone(), record);
}

/// 读取一条 flow（克隆；含内部秘密字段，**不得直接回前端**）。
pub fn get(flow_id: &str) -> Option<FlowRecord> {
    lock_store().get(flow_id).cloned()
}

/// 原地修改一条 flow（不存在返回 `None`）。
pub fn update<R>(flow_id: &str, f: impl FnOnce(&mut FlowRecord) -> R) -> Option<R> {
    let mut guard = lock_store();
    guard.get_mut(flow_id).map(f)
}

/// 仅当 flow 处于 `Pending`（且未过期）时推进状态；已终态不改写，返回 `false`。
pub fn transition(flow_id: &str, next: impl FnOnce(&FlowRecord) -> FlowState, now: i64) -> bool {
    let mut guard = lock_store();
    let Some(record) = guard.get_mut(flow_id) else {
        return false;
    };
    if record.state.is_terminal() {
        return false;
    }
    if record.is_expired(now) {
        record.state = FlowState::Expired;
        record.error = Some("登录流程已过期，请重新发起".to_string());
        return false;
    }
    let next_state = next(record);
    if let FlowState::Error { message } = &next_state {
        record.error = Some(message.clone());
    }
    record.state = next_state;
    true
}

/// 标记完成（写入落账后的 accountId）。终态 flow 不改写。
pub fn mark_done(flow_id: &str, account_id: &str, now: i64) -> bool {
    transition(
        flow_id,
        |_| FlowState::Done {
            account_id: account_id.to_string(),
        },
        now,
    )
}

/// 标记失败。
pub fn mark_error(flow_id: &str, message: &str, now: i64) -> bool {
    transition(
        flow_id,
        |_| FlowState::Error {
            message: message.to_string(),
        },
        now,
    )
}

/// 取消：只对 `Pending` 生效；返回是否成功取消。
pub fn cancel(flow_id: &str, now: i64) -> bool {
    transition(flow_id, |_| FlowState::Cancelled, now)
}

/// 按当前时间把 pending 且过期的 flow 标成 Expired；返回推进后的记录。
pub fn refresh_expiry(flow_id: &str) -> Option<FlowRecord> {
    let now = now_ms();
    let mut guard = lock_store();
    let record = guard.get_mut(flow_id)?;
    if record.is_expired(now) {
        record.state = FlowState::Expired;
        record.error = Some("登录流程已过期，请重新发起".to_string());
    }
    Some(record.clone())
}

/// 当前毫秒时间戳（供 mod.rs / 测试使用）。
pub fn now_millis() -> i64 {
    now_ms()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: &str, ttl_ms: i64) -> FlowRecord {
        let now = now_ms();
        FlowRecord {
            id: id.to_string(),
            agent_id: "codex".to_string(),
            method: "deviceCode".to_string(),
            kind: FlowKind::Device,
            state: FlowState::Pending,
            created_at: now,
            expires_at: now + ttl_ms,
            user_code: Some("ABCD-1234".to_string()),
            verify_url: None,
            device_code: Some("secret-device-code".to_string()),
            interval_secs: 5,
            url: None,
            code_verifier: None,
            oauth_state: None,
            relogin_account_id: None,
            meta: Value::Null,
            error: None,
        }
    }

    #[test]
    fn pending_to_done_is_terminal() {
        let now = now_ms();
        let id = format!("t-done-{}", uuid::Uuid::new_v4());
        insert(record(&id, 60_000));
        assert_eq!(get(&id).unwrap().state, FlowState::Pending);
        assert!(mark_done(&id, "acc-1", now));
        let flow = get(&id).unwrap();
        assert_eq!(flow.state, FlowState::Done { account_id: "acc-1".into() });
        assert_eq!(flow.poll_view(now)["status"], "done");
        assert_eq!(flow.poll_view(now)["accountId"], "acc-1");
        // 终态不可再被 error / cancel 改写
        assert!(!mark_error(&id, "late", now));
        assert!(!cancel(&id, now));
        assert_eq!(get(&id).unwrap().state, FlowState::Done { account_id: "acc-1".into() });
        // 对外投影不含内部秘密
        let text = flow.poll_view(now).to_string();
        assert!(!text.contains("secret-device-code"));
    }

    #[test]
    fn pending_to_error_and_cancel() {
        let now = now_ms();
        let err_id = format!("t-err-{}", uuid::Uuid::new_v4());
        insert(record(&err_id, 60_000));
        assert!(mark_error(&err_id, "access_denied", now));
        let flow = get(&err_id).unwrap();
        assert_eq!(flow.poll_view(now)["status"], "error");
        assert_eq!(flow.poll_view(now)["error"], "access_denied");

        let cancel_id = format!("t-cancel-{}", uuid::Uuid::new_v4());
        insert(record(&cancel_id, 60_000));
        assert!(cancel(&cancel_id, now));
        // cancelled 对外映射为 error（带取消说明），且不可再推进
        let flow = get(&cancel_id).unwrap();
        assert_eq!(flow.state, FlowState::Cancelled);
        assert_eq!(flow.poll_view(now)["status"], "error");
        assert!(flow.poll_view(now)["error"].as_str().unwrap().contains("取消"));
        assert!(!mark_done(&cancel_id, "acc-x", now));
    }

    #[test]
    fn expired_flow_is_frozen() {
        let now = now_ms();
        let id = format!("t-exp-{}", uuid::Uuid::new_v4());
        insert(record(&id, -1)); // 已过期
        let flow = get(&id).unwrap();
        assert!(flow.is_expired(now));
        assert_eq!(flow.poll_view(now)["status"], "expired");
        assert!(!mark_done(&id, "acc-late", now), "过期 flow 不得完成");
        let refreshed = refresh_expiry(&id).unwrap();
        assert_eq!(refreshed.state, FlowState::Expired);
        assert!(!cancel(&id, now), "过期后不可取消");
    }

    #[test]
    fn terminal_poll_status_mapping() {
        assert_eq!(FlowState::Pending.poll_status(), "pending");
        assert_eq!(FlowState::Done { account_id: "a".into() }.poll_status(), "done");
        assert_eq!(FlowState::Error { message: "e".into() }.poll_status(), "error");
        assert_eq!(FlowState::Cancelled.poll_status(), "error");
        assert_eq!(FlowState::Expired.poll_status(), "expired");
        assert!(FlowState::Done { account_id: "a".into() }.is_terminal());
        assert!(!FlowState::Pending.is_terminal());
    }
}