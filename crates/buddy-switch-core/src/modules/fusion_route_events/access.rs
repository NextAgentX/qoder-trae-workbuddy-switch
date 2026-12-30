//! route-events / snapshot 访问门闸（上游 `routeEventsAllowed` + 前置 Key 校验中间件）。
//!
//! 上游口径（以固定 SHA 源码为准，纠正 T4 台账「模型受限按模型过滤」的转述）：
//! - 本机（loopback）可读，无需 Key；
//! - 另一台机器：必须 magpie 在 LAN 共享且携带启用的 gateway Key（read-only Key
//!   也可读）；
//! - **受预算 held / 模型受限 / 账号受限的 Key 直接拒绝读取整条 feed**，
//!   不是只过滤部分模型事件。

use serde::Deserialize;

/// 上游 `provider.KeyHeldCode`：held Key 被拒时的错误码。
pub const KEY_HELD_CODE: &str = "gateway_key_held";
/// 上游 `provider.KeyReadOnlyCode`（read-only Key 访问写路由时的错误码；本 feed 可读）。
pub const KEY_READ_ONLY_CODE: &str = "gateway_key_read_only";

/// 上游 `routeEventsRefused`（LAN 未共享文案，line 50）。
pub const ROUTE_EVENTS_REFUSED: &str =
    "magpie's routing events are told to another machine only when magpie is shared on the local network (Settings → Network and sharing → Share on local network) and the request carries an enabled gateway key (Authorization: Bearer <key> or x-api-key: <key>); a read-only key reads them too";

/// 上游 line 227 held Key 拒绝文案。
pub const HELD_REFUSED: &str = "this gateway key is held to a budget, models or accounts, so it is told no one else's routing: GET /v1/magpie/usage/requests tells it its own calls";

fn no_key_message() -> &'static str {
    "no API key was sent: send a magpie gateway key as Authorization: Bearer <key> (or x-api-key)"
}

fn disabled_key_message() -> &'static str {
    "the API key sent is not an enabled magpie gateway key: it is disabled, removed or mistyped (the magpie answering lists its keys under Gateway → Gateway keys)"
}

/// 门闸入参（宿主从请求/上下文中解析后显式注入，内核不读环境变量）。
#[derive(Debug, Clone, Copy, Default, Deserialize)]
pub struct AccessParams {
    /// 请求来自本机 loopback（上游 `local(r)`）。
    pub peer_is_loopback: bool,
    /// magpie 当前在 LAN 共享开启（上游 `sharedWith(r)`）。
    pub shared_on_lan: bool,
    /// 请求是否携带了 Key（上游 callerKeys 非空）。
    pub key_present: bool,
    /// 携带的 Key 是否为启用状态（未被禁用/删除/输错）。
    pub key_enabled: bool,
    /// Key 是否 read-only（read-only 可读本 feed，不构成拒绝）。
    #[serde(default)]
    pub key_read_only: bool,
    /// Key 受预算额度限制（上游 `Identity.Limited()`）。
    #[serde(default)]
    pub key_held_budget: bool,
    /// Key 受模型白名单限制（上游 `Identity.Restricted()` 的 Models）。
    #[serde(default)]
    pub key_restricted_models: bool,
    /// Key 受账号白名单限制（上游 `Identity.Restricted()` 的 Accounts）。
    #[serde(default)]
    pub key_restricted_accounts: bool,
}

/// 门闸裁决：允许时 `status=200`；拒绝时带 HTTP 状态码、错误码与精确文案。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessDecision {
    pub allowed: bool,
    pub status: u16,
    pub code: Option<String>,
    pub message: String,
}

impl AccessDecision {
    fn allow() -> Self {
        AccessDecision {
            allowed: true,
            status: 200,
            code: None,
            message: String::new(),
        }
    }

    fn deny(status: u16, code: Option<&str>, message: &str) -> Self {
        AccessDecision {
            allowed: false,
            status,
            code: code.map(|s| s.to_string()),
            message: message.to_string(),
        }
    }
}

/// Key 是否 held：存在且启用，且受预算 / 模型 / 账号任一限制（上游 `heldKey`）。
fn is_held(p: &AccessParams) -> bool {
    p.key_present
        && p.key_enabled
        && (p.key_held_budget || p.key_restricted_models || p.key_restricted_accounts)
}

/// 纯函数门闸。裁决顺序照上游：
///
/// 1. 非本机且未携带启用 Key → 401（前置 Key 校验中间件，`refusedKey`）；
/// 2. 非本机且未共享 → 403 [`ROUTE_EVENTS_REFUSED`]；
/// 3. held Key（本机或远端）→ 403 [`HELD_REFUSED`]，错误码 [`KEY_HELD_CODE`]；
/// 4. 其余放行。read-only Key 不在拒绝之列。
pub fn route_events_access(p: &AccessParams) -> AccessDecision {
    if !p.peer_is_loopback && (!p.key_present || !p.key_enabled) {
        let msg = if !p.key_present {
            no_key_message()
        } else {
            disabled_key_message()
        };
        return AccessDecision::deny(401, None, msg);
    }
    if !p.peer_is_loopback && !p.shared_on_lan {
        return AccessDecision::deny(403, None, ROUTE_EVENTS_REFUSED);
    }
    if is_held(p) {
        return AccessDecision::deny(403, Some(KEY_HELD_CODE), HELD_REFUSED);
    }
    AccessDecision::allow()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(loopback: bool, shared: bool, present: bool, enabled: bool) -> AccessParams {
        AccessParams {
            peer_is_loopback: loopback,
            shared_on_lan: shared,
            key_present: present,
            key_enabled: enabled,
            key_read_only: false,
            key_held_budget: false,
            key_restricted_models: false,
            key_restricted_accounts: false,
        }
    }

    #[test]
    fn loopback_without_key_is_allowed() {
        let d = route_events_access(&params(true, false, false, false));
        assert!(d.allowed);
        assert_eq!(d.status, 200);
    }

    #[test]
    fn loopback_read_only_key_allowed() {
        let mut p = params(true, false, true, true);
        p.key_read_only = true;
        let d = route_events_access(&p);
        assert!(d.allowed);
    }

    #[test]
    fn lan_shared_enabled_full_key_allowed() {
        let d = route_events_access(&params(false, true, true, true));
        assert!(d.allowed);
    }

    #[test]
    fn lan_shared_read_only_key_allowed() {
        let mut p = params(false, true, true, true);
        p.key_read_only = true;
        let d = route_events_access(&p);
        assert!(d.allowed);
    }

    #[test]
    fn lan_no_key_is_401() {
        let d = route_events_access(&params(false, true, false, false));
        assert!(!d.allowed);
        assert_eq!(d.status, 401);
        assert!(d.message.contains("no API key was sent"));
    }

    #[test]
    fn lan_disabled_or_wrong_key_is_401() {
        let d = route_events_access(&params(false, true, true, false));
        assert!(!d.allowed);
        assert_eq!(d.status, 401);
        assert!(d.message.contains("not an enabled magpie gateway key"));
    }

    #[test]
    fn lan_not_shared_with_enabled_key_is_403_refused() {
        let d = route_events_access(&params(false, false, true, true));
        assert!(!d.allowed);
        assert_eq!(d.status, 403);
        assert_eq!(d.message, ROUTE_EVENTS_REFUSED);
    }

    #[test]
    fn held_budget_key_is_403_held() {
        let mut p = params(false, true, true, true);
        p.key_held_budget = true;
        let d = route_events_access(&p);
        assert!(!d.allowed);
        assert_eq!(d.status, 403);
        assert_eq!(d.code.as_deref(), Some(KEY_HELD_CODE));
        assert_eq!(d.message, HELD_REFUSED);
    }

    #[test]
    fn restricted_models_key_is_403_held() {
        let mut p = params(false, true, true, true);
        p.key_restricted_models = true;
        let d = route_events_access(&p);
        assert!(!d.allowed);
        assert_eq!(d.status, 403);
        assert_eq!(d.code.as_deref(), Some(KEY_HELD_CODE));
    }

    #[test]
    fn restricted_accounts_key_is_403_held() {
        let mut p = params(false, true, true, true);
        p.key_restricted_accounts = true;
        let d = route_events_access(&p);
        assert!(!d.allowed);
        assert_eq!(d.status, 403);
        assert_eq!(d.code.as_deref(), Some(KEY_HELD_CODE));
    }

    #[test]
    fn held_key_on_loopback_is_still_403() {
        let mut p = params(true, false, true, true);
        p.key_held_budget = true;
        let d = route_events_access(&p);
        assert!(!d.allowed);
        assert_eq!(d.status, 403);
        assert_eq!(d.code.as_deref(), Some(KEY_HELD_CODE));
    }

    #[test]
    fn read_only_is_not_held_and_still_allowed() {
        let mut p = params(false, true, true, true);
        p.key_read_only = true;
        p.key_held_budget = false;
        let d = route_events_access(&p);
        assert!(d.allowed);
    }

    #[test]
    fn held_key_refused_message_names_usage_requests() {
        let mut p = params(false, true, true, true);
        p.key_restricted_models = true;
        let d = route_events_access(&p);
        assert!(d.message.contains("/v1/magpie/usage/requests"));
    }
}
