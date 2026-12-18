//! 三个外部平台的**网页登录**规格：登录页 URL、凭据来源、收割规则。
//!
//! ## 三家的登录形态**根本不同**（不要试图统一成一个流程）
//!
//! | 平台 | 授权方式 | 凭据从哪来 | 收割判据 |
//! |:---|:---|:---|:---|
//! | 小浣熊 | 官方 browser-authorize + 本机 loopback 回调 | 授权码换 token（**已在 Rust 侧**） | 换码成功门（IAM 校验 / refresh 必需） |
//! | Loomy | 手机号 + 短信验证码（账号平面） | 校验码换 session（**已在 Rust 侧**） | 换码成功门 |
//! | 豆包 | **网页登录 + Cookie**（无第三方 OAuth） | 内嵌 webview 登录后收割 Cookie | 收割到 `sessionid` 且能读出余额 |
//!
//! ## ★ 豆包为什么没有 OAuth
//!
//! 豆包**确实**有官方 OAuth（`accounts.doubao.com/open-apis/authen/v1/authorize`），
//! 但那是**开放平台 OpenAPI 体系**（需 ISV 资质、建应用、后台配 `redirect_uri`），
//! 换到的 `user_access_token` 与 `www.doubao.com/alice/*` 的鉴权域**不同** ——
//! 没有任何来源显示它能直接调网页端额度接口。
//!
//! 而网页端登录态是**passport cookie jar**（`sessionid` / `sessionid_ss` / `sid_guard`
//! / `passport_auth_status` 等），本仓的余额端点
//! `POST /alice/ug/campaign/v3/detail/` 就是吃 `Cookie` 头的。
//!
//! ⇒ 豆包的「OAuth 授权」= **在内置浏览器里登录网页版 → 收割 Cookie**。
//!
//! ## ★ 豆包必须带哪些 cookie
//!
//! 实测与开源实现的共同结论：
//!
//! - **最小可用集**：`sessionid`（+ `passport_csrf_token`）；
//! - **强烈建议一起带上**：`ttwid`（匿名预热即下发）、`msToken`（设备指纹，
//!   域 `.bytedance.com`）、`s_v_web_id`（`www.doubao.com`）——
//!   缺设备类 cookie 时**豆包风控会拒**（社区反馈：缺 `ttwid` 时被拒，
//!   回到「手动复制整串 Cookie」才行）。
//!
//! ⇒ 本仓收割时**整段保留**该域下的 cookie（不裁剪），把取舍留给上游风控。
//!
//! ## ★ Loomy 的两族凭据（别混）
//!
//! - **account session**（`account.xfinfr.com` 签发，14 天）：桌面端
//!   `auth-session.json` 的 `session` 字段，打 `loomyad.xunfei.cn/api/v1`（本仓在用）；
//! - **web session**（`loomy.xunfei.cn` 的 `loomy_web_session` cookie）：打
//!   `loomy.xunfei.cn/web/api/*`，**另一族凭据**，打不到 `loomyad`。
//!
//! ⇒ Loomy 的「网页登录」必须走**短信验证码**（account 族），不能去收割
//! `loomy_web_session` —— 那是另一族凭据，拿它打本仓的余额端点必然 401。
//!
//! @module

use serde_json::{json, Value};

/// 平台标识（与 `external_credits` 的 provider 同名）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Doubao,
    Loomy,
    Raccoon,
    /// MiniMax Code 网页版（feat/minimax-web）：凭据在 localStorage（非 cookie），
    /// v0 用「系统浏览器登录 → 手动抄取」/ checkin-all 导入，不做 webview 收割。
    Minimax,
}

impl Provider {
    /// 从字符串解析（**fail-closed**）：未知拼写 ⇒ `None`。
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "doubao" => Some(Self::Doubao),
            "loomy" => Some(Self::Loomy),
            "raccoon" => Some(Self::Raccoon),
            "minimax" => Some(Self::Minimax),
            _ => None,
        }
    }

    /// provider 字符串（落库 / 传参用）。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Doubao => "doubao",
            Self::Loomy => "loomy",
            Self::Raccoon => "raccoon",
            Self::Minimax => "minimax",
        }
    }

    /// 平台展示名。
    pub fn label(self) -> &'static str {
        match self {
            Self::Doubao => "豆包",
            Self::Loomy => "Loomy",
            Self::Raccoon => "商汤小浣熊",
            Self::Minimax => "MiniMax Code",
        }
    }

    /// 这个平台的「网页登录」是什么形态。
    ///
    /// - [`LoginKind::WebviewCookie`]：内置浏览器登录 → **收割 Cookie**；
    /// - [`LoginKind::NativeFlow`]：由**平台自己的**授权流程完成
    ///   （小浣熊 = browser-authorize + loopback；Loomy = 短信验证码），
    ///   **凭据不经过浏览器窗口**，前端只负责发起与轮询。
    pub fn login_kind(self) -> LoginKind {
        match self {
            // 豆包：唯一可行路径是网页登录取 Cookie。
            Self::Doubao => LoginKind::WebviewCookie,
            // Loomy：短信验证码换 account session（与桌面端同一枚）。
            Self::Loomy => LoginKind::NativeFlow,
            // 小浣熊：官方 browser-authorize + loopback 回调。
            Self::Raccoon => LoginKind::NativeFlow,
            // MiniMax：凭据在 localStorage（cookie 收割拿不到）⇒ 应用内 webview 登录后
            // 注入脚本读 localStorage / cookie 收割（见 tauri `harvest_minimax`）。
            Self::Minimax => LoginKind::WebviewLocalStorage,
        }
    }

    /// 内置浏览器要打开的登录页 URL（[`LoginKind::WebviewCookie`] 与
    /// [`LoginKind::WebviewLocalStorage`] 需要）。
    ///
    /// 小浣熊的授权页 URL 由 `external_raccoon_login::start()` 现场生成
    /// （含本机随机端口与 64 位 state），**不能**在这里写死。
    pub fn login_url(self) -> Option<&'static str> {
        match self {
            Self::Doubao => Some("https://www.doubao.com/chat/"),
            Self::Minimax => Some("https://agent.minimax.cn/"),
            Self::Loomy | Self::Raccoon => None,
        }
    }

    /// 收割 Cookie 时要**保留**的 cookie 名（该平台必需 + 强烈建议）。
    ///
    /// 空集合 = 该平台不走 cookie 收割（不会保留任何 cookie）。
    pub fn cookie_keep(self) -> &'static [&'static str] {
        match self {
            // 身份 + 设备指纹 + CSRF（见模块头「豆包必须带哪些 cookie」）。
            Self::Doubao => &[
                "sessionid",
                "sessionid_ss",
                "sid_guard",
                "sid_tt",
                "uid_tt",
                "uid_tt_ss",
                "passport_auth_status",
                "passport_auth_status_ss",
                "passport_csrf_token",
                "passport_csrf_token_default",
                "ttwid",
                "msToken",
                "s_v_web_id",
                "odin_tt",
            ],
            Self::Loomy => &["loomy_web_session"],
            Self::Raccoon => &["xhx_token", "raccoon_refresh_token"],
            // MiniMax 凭据在 localStorage，不走 cookie 收割（专用路径 harvest_minimax 处理）；
            // 空集在 cookie_header_for 里等价于一个 cookie 都不保留。
            Self::Minimax => &[],
        }
    }

    /// 收割 Cookie 时要匹配的 cookie 域（后缀匹配）。
    pub fn cookie_domain(self) -> &'static str {
        match self {
            Self::Doubao => "doubao.com",
            Self::Loomy => "xunfei.cn",
            Self::Raccoon => "xiaohuanxiong.com",
            Self::Minimax => "minimax.cn",
        }
    }
}

/// 「网页登录」的两种形态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginKind {
    /// 内置浏览器登录 → 收割 Cookie（凭据**会**经过浏览器窗口）。
    WebviewCookie,
    /// 平台原生授权流程（凭据**不**经过浏览器窗口，后端直接换）。
    NativeFlow,
    /// 凭据在 localStorage（cookie 读不到）：应用内 webview 登录后由后端注入脚本读取；
    /// 前端流程与 [`LoginKind::WebviewCookie`] 相同（打开登录窗 → 点「我已登录」收割）。
    WebviewLocalStorage,
}

/// 平台的登录能力描述（前端据此决定抽屉里渲染哪条路径）。
///
/// 这份描述是**只读**的展示信息 —— 它**不含**任何凭据。
pub fn describe(provider: Provider) -> Value {
    let kind = provider.login_kind();
    json!({
        "provider": provider.as_str(),
        "label": provider.label(),
        "loginKind": match kind {
            LoginKind::WebviewCookie => "webviewCookie",
            LoginKind::NativeFlow => "nativeFlow",
            LoginKind::WebviewLocalStorage => "webviewLocalStorage",
        },
        // 内置浏览器要打开的地址（`null` = 由后端在发起时生成）。
        "loginUrl": provider.login_url(),
        // 收割规则（前端不需要，用于自证与诊断）。
        "cookieDomain": provider.cookie_domain(),
        "cookieCount": provider.cookie_keep().len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_is_fail_closed() {
        assert_eq!(Provider::parse("doubao"), Some(Provider::Doubao));
        assert_eq!(Provider::parse("  LOOMY "), Some(Provider::Loomy));
        assert_eq!(Provider::parse("raccoon"), Some(Provider::Raccoon));
        assert_eq!(Provider::parse("minimax"), Some(Provider::Minimax));
        assert_eq!(Provider::parse(""), None);
        assert_eq!(Provider::parse("unknown"), None);
        assert_eq!(Provider::parse("doubao2"), None);
    }

    #[test]
    fn doubao_keeps_the_identity_and_device_cookies() {
        let keep = Provider::Doubao.cookie_keep();
        // 身份 cookie：没有它就没有登录态。
        assert!(keep.contains(&"sessionid"));
        assert!(keep.contains(&"passport_auth_status"));
        // 设备指纹 cookie：缺了会被豆包风控拒。
        assert!(keep.contains(&"ttwid"));
        assert!(keep.contains(&"msToken"));
    }

    #[test]
    fn only_doubao_uses_the_webview_cookie_flow() {
        assert_eq!(Provider::Doubao.login_kind(), LoginKind::WebviewCookie);
        assert_eq!(Provider::Loomy.login_kind(), LoginKind::NativeFlow);
        assert_eq!(Provider::Raccoon.login_kind(), LoginKind::NativeFlow);
        // 小浣熊的授权页 URL 含本机随机端口与 state，只能由后端现场生成。
        assert_eq!(Provider::Raccoon.login_url(), None);
        assert!(Provider::Doubao.login_url().is_some());
    }
}
