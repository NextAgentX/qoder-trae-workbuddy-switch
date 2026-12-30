//! CC-PRX-31 入站鉴权边界：本机回环无 Key 放行 vs 远端必须持 Key；管理端点的 Key 范围判定。
//!
//! 上游基准：Magpie `1161d7fa` `internal/gateway/admin.go`（管理 API：回环也需要
//! Admin Key；无 Key 401；无 Admin 范围 403；本地 Key 远端访问 403；浏览器 Origin/
//! Sec-Fetch 头一律 403）与 `access.Identity`（模型路由：本机回环可无 Key，远端需
//! 共享 Key）。本模块只做纯判定，宿主把请求对象的 peer 地址、Key 状态填充进来。

/// 调用方上下文（宿主从连接 peer、请求头、Key 台账填充）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CallerAccess {
    /// 请求来自本机回环连接。
    pub peer_loopback: bool,
    /// 请求携带了网关 Key（台账可识别）。
    pub has_key: bool,
    /// Key 带管理（Admin/Library）范围。
    pub key_admin: bool,
    /// Key 仅限本机使用（非 AdminAny，远端不可用）。
    pub key_local_only: bool,
    /// 携带浏览器来源标记（Origin / Sec-Fetch-*）。
    pub browser_origin: bool,
}

/// 访问判定结果（映射 HTTP 状态：Allow=200 放行，Unauthorized=401，Forbidden=403）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessDecision {
    Allow,
    Unauthorized,
    Forbidden,
}

impl AccessDecision {
    /// 对应 HTTP 状态码。
    pub fn status(self) -> u16 {
        match self {
            AccessDecision::Allow => 200,
            AccessDecision::Unauthorized => 401,
            AccessDecision::Forbidden => 403,
        }
    }
}

/// 判定入站访问是否放行。
///
/// - `admin_route = true`：管理 API（`/v1/magpie/admin/`、Library 等）。
/// - `admin_route = false`：模型/代理业务路由。
pub fn decide_access(ctx: &CallerAccess, admin_route: bool) -> AccessDecision {
    // 浏览器页面一律拒绝（管理 API 与模型路由都不允许页面脚本直连）。
    if ctx.browser_origin {
        return AccessDecision::Forbidden;
    }
    if admin_route {
        if !ctx.has_key {
            return AccessDecision::Unauthorized;
        }
        if !ctx.key_admin {
            return AccessDecision::Forbidden;
        }
        if !ctx.peer_loopback && ctx.key_local_only {
            return AccessDecision::Forbidden;
        }
        return AccessDecision::Allow;
    }
    // 模型路由：本机回环可无 Key；远端必须持 Key。
    if !ctx.peer_loopback && !ctx.has_key {
        return AccessDecision::Unauthorized;
    }
    AccessDecision::Allow
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_route_allows_local_anonymous_and_remote_keyed() {
        let local = CallerAccess {
            peer_loopback: true,
            has_key: false,
            ..Default::default()
        };
        assert_eq!(decide_access(&local, false), AccessDecision::Allow);

        let remote_keyed = CallerAccess {
            peer_loopback: false,
            has_key: true,
            ..Default::default()
        };
        assert_eq!(decide_access(&remote_keyed, false), AccessDecision::Allow);
    }

    #[test]
    fn model_route_rejects_remote_anonymous() {
        let remote = CallerAccess {
            peer_loopback: false,
            has_key: false,
            ..Default::default()
        };
        assert_eq!(decide_access(&remote, false), AccessDecision::Unauthorized);
        assert_eq!(decide_access(&remote, false).status(), 401);
    }

    #[test]
    fn admin_route_requires_admin_key_even_on_loopback() {
        let local_anonymous = CallerAccess {
            peer_loopback: true,
            has_key: false,
            ..Default::default()
        };
        assert_eq!(decide_access(&local_anonymous, true), AccessDecision::Unauthorized);

        let local_non_admin = CallerAccess {
            peer_loopback: true,
            has_key: true,
            key_admin: false,
            ..Default::default()
        };
        assert_eq!(decide_access(&local_non_admin, true), AccessDecision::Forbidden);

        let local_admin = CallerAccess {
            peer_loopback: true,
            has_key: true,
            key_admin: true,
            key_local_only: false,
            ..Default::default()
        };
        assert_eq!(decide_access(&local_admin, true), AccessDecision::Allow);
    }

    #[test]
    fn admin_local_only_key_refused_from_remote() {
        let remote_local_only = CallerAccess {
            peer_loopback: false,
            has_key: true,
            key_admin: true,
            key_local_only: true,
            ..Default::default()
        };
        assert_eq!(decide_access(&remote_local_only, true), AccessDecision::Forbidden);

        let remote_admin_any = CallerAccess {
            peer_loopback: false,
            has_key: true,
            key_admin: true,
            key_local_only: false,
            ..Default::default()
        };
        assert_eq!(decide_access(&remote_admin_any, true), AccessDecision::Allow);
    }

    #[test]
    fn browser_origin_refused_everywhere() {
        let browser = CallerAccess {
            peer_loopback: true,
            has_key: true,
            key_admin: true,
            browser_origin: true,
            ..Default::default()
        };
        assert_eq!(decide_access(&browser, true), AccessDecision::Forbidden);
        assert_eq!(decide_access(&browser, false), AccessDecision::Forbidden);
    }
}
