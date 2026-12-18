//! MiniMax Code（issue #269）实验级适配器最小形态（G）。
//!
//! ## 边界（诚实口径）
//!
//! 仓库内**没有** MiniMax Code 的上游接口、认证文件格式或客户端版本探测证据。按
//! 「不臆造」纪律，本适配器**不实现**登录 / 签到 / 额度 / 切号中的任何一项；四类动作
//! 一律标记不可用并给出明确原因。待上游可稳定观察、有真实账号治理需求后，再按 E4
//! 准入门槛补齐（端点白名单、权限声明、审计随之落地）。
//!
//! 清单出厂 `enabled=false`、`level=experimental`，默认隐藏、不加载；用户可在设置里
//! 显式启用，但启用只越过启用门，仍需信任门 / 权限门通过才会执行动作。

use super::PluginManifest;

/// 适配器可承载的四类动作（与清单 `permissions` 逐项对齐）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MiniMaxAction {
    /// 登录 / 导入凭据。
    Login,
    /// 每日签到。
    Checkin,
    /// 额度 / 积分查询。
    Credits,
    /// 切换账号。
    SwitchAccount,
}

impl MiniMaxAction {
    /// 动作标识（进诊断 / 审计文案）。
    pub fn as_str(self) -> &'static str {
        match self {
            MiniMaxAction::Login => "login",
            MiniMaxAction::Checkin => "checkin",
            MiniMaxAction::Credits => "credits",
            MiniMaxAction::SwitchAccount => "switch_account",
        }
    }

    /// 不可用原因（仓库内无证据时不臆造端点 / 凭据键）。
    pub fn unavailable_reason(self) -> &'static str {
        match self {
            MiniMaxAction::Login => "上游登录链路与认证文件格式未在仓库内观测到，登录暂不实现",
            MiniMaxAction::Checkin => "无签到活动证据，签到暂不实现",
            MiniMaxAction::Credits => "无额度查询端点证据，额度查询暂不实现",
            MiniMaxAction::SwitchAccount => "账号库形态与切号协议未确认，切号暂不实现",
        }
    }
}

/// 实验级适配器：只持有清单形状与能力可用性裁决，不发起任何外联 / 写操作。
pub struct MiniMaxAdapter {
    manifest: PluginManifest,
}

impl MiniMaxAdapter {
    /// 由插件清单构建适配器。
    pub fn from_manifest(manifest: PluginManifest) -> Self {
        Self { manifest }
    }

    /// 只读清单引用。
    pub fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }

    /// 动作是否可用。当前四项均不可用：返回 `(false, 不可用原因)`。
    pub fn action_status(&self, action: MiniMaxAction) -> (bool, &str) {
        (false, action.unavailable_reason())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::plugins::{
        evaluate_load_s, LoadDecision, PluginLevel, PluginPermissions, PluginRuntime, PluginSource,
    };

    fn load_manifest() -> PluginManifest {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../plugins/minimax-code/manifest.json"
        );
        let raw = std::fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("读不到 MiniMax 插件清单：{error}"));
        serde_json::from_str(&raw)
            .unwrap_or_else(|error| panic!("MiniMax 插件清单 JSON 解析失败：{error}"))
    }

    /// 清单形状：实验级、出厂停用、权限全闭、未信任。
    #[test]
    fn manifest_is_experimental_disabled_and_untrusted() {
        let manifest = load_manifest();
        assert_eq!(manifest.level, PluginLevel::Experimental);
        assert!(!manifest.enabled);
        assert!(!manifest.trust.trusted);
        assert_eq!(
            manifest.permissions,
            PluginPermissions {
                read_config: false,
                write_config: false,
                switch_account: false,
                checkin: false,
                ..PluginPermissions::default()
            }
        );
    }

    /// 四类动作当前均不可用，且原因非空。
    #[test]
    fn all_actions_are_unavailable_with_reasons() {
        let adapter = MiniMaxAdapter::from_manifest(load_manifest());
        for action in [
            MiniMaxAction::Login,
            MiniMaxAction::Checkin,
            MiniMaxAction::Credits,
            MiniMaxAction::SwitchAccount,
        ] {
            let (available, reason) = adapter.action_status(action);
            assert!(!available, "{} 不应可用", action.as_str());
            assert!(!reason.is_empty(), "{} 必须给出不可用原因", action.as_str());
        }
    }

    /// 出厂停用 ⇒ 加载裁决 DisabledByDefault；用户显式启用后仍被信任门拦下（Untrusted）。
    #[test]
    fn enablement_does_not_bypass_trust_gate() {
        let manifest = load_manifest();
        assert_eq!(
            evaluate_load_s(&manifest, None, PluginSource::Bundled),
            LoadDecision::DisabledByDefault
        );

        let path = std::env::temp_dir().join(format!(
            "buddy-switch-minimax-{}-{}",
            std::process::id(),
            line!()
        ));
        let mut runtime = PluginRuntime::load(path);
        runtime
            .set_enabled(&manifest.id, true)
            .expect("状态写入应成功");
        assert_eq!(
            runtime.load_decision_s(&manifest, None, PluginSource::Bundled),
            LoadDecision::Untrusted
        );
    }
}
