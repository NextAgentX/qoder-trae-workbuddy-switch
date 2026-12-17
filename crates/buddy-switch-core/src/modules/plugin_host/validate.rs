//! 清单内部一致性校验（S0 坏清单拒绝路径）。
//!
//! 与 [`LoadGate`](super::load_gate::LoadGate) 互补：闸门管「运行期能否加载」，本校验管
//! 「清单自身形状是否合法」——kind×runtime、中间件必填项、超时区间、钩子白名单。
//! 校验失败返回稳定原因码，供审计 / 门禁复用。

use crate::modules::plugins::{OnError, PluginManifest};

use super::builtin::PRIVACY_MIDDLEWARE;
use super::load_gate::{runtime_allowed, GateReason};

/// 合法钩子集合（中间件钩子 + kind 专属钩子）。
pub const KNOWN_HOOKS: [&str; 11] = [
    "on_request",
    "on_event",
    "on_response",
    "strategy.rank",
    "entry.handle",
    "wiring.detect",
    "wiring.plan",
    "wiring.apply",
    "wiring.verify",
    "wiring.restore",
    "wiring.drift",
];

/// 一条清单校验问题：稳定原因码 + 可读说明。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestIssue {
    pub reason: GateReason,
    pub message: String,
}

/// 校验清单内部一致性；首个问题即返回（fail-closed）。
pub fn validate_manifest(manifest: &PluginManifest) -> Result<(), ManifestIssue> {
    let runtime = manifest.effective_runtime();
    if !runtime_allowed(manifest.kind, runtime) {
        return Err(ManifestIssue {
            reason: GateReason::KindRuntimeIllegal,
            message: format!(
                "kind × runtime 非法：{:?} × {:?}",
                manifest.kind, runtime
            ),
        });
    }

    for hook in &manifest.hooks {
        if !KNOWN_HOOKS.contains(&hook.as_str()) {
            return Err(ManifestIssue {
                reason: GateReason::ManifestInvalid,
                message: format!("未知钩子「{hook}」"),
            });
        }
    }

    if let Some(timeout_ms) = manifest.timeout_ms {
        if !(crate::modules::plugins::TIMEOUT_MS_MIN..=crate::modules::plugins::TIMEOUT_MS_MAX)
            .contains(&timeout_ms)
        {
            return Err(ManifestIssue {
                reason: GateReason::ManifestInvalid,
                message: format!("timeoutMs={timeout_ms} 超出 1–2000 区间"),
            });
        }
    }

    // 中间件必填：order / hooks / onError / timeoutMs。
    if manifest.kind == crate::modules::plugins::PluginKind::Middleware {
        if manifest.order.is_none() {
            return Err(ManifestIssue {
                reason: GateReason::ManifestInvalid,
                message: "中间件必填 order".to_string(),
            });
        }
        if manifest.hooks.is_empty() {
            return Err(ManifestIssue {
                reason: GateReason::ManifestInvalid,
                message: "中间件必填非空 hooks".to_string(),
            });
        }
        if manifest.on_error.is_none() {
            return Err(ManifestIssue {
                reason: GateReason::ManifestInvalid,
                message: "中间件必填 onError（keep/reject）".to_string(),
            });
        }
        if manifest.timeout_ms.is_none() {
            return Err(ManifestIssue {
                reason: GateReason::ManifestInvalid,
                message: "中间件必填 timeoutMs（1–2000）".to_string(),
            });
        }
        // 隐私类中间件强制 fail-closed：异常不得按原文发出。
        if PRIVACY_MIDDLEWARE.contains(&manifest.id.as_str())
            && manifest.on_error != Some(OnError::Reject)
        {
            return Err(ManifestIssue {
                reason: GateReason::ManifestInvalid,
                message: format!(
                    "隐私中间件 {} 必须 onError=reject（fail-closed）",
                    manifest.id
                ),
            });
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::plugins::{OnError, PluginKind, PluginManifest, PluginRuntimeKind};

    fn middleware_manifest() -> PluginManifest {
        let mut m = PluginManifest::default();
        m.id = "mw-test".into();
        m.name = "测试中间件".into();
        m.kind = PluginKind::Middleware;
        m.runtime = PluginRuntimeKind::Builtin;
        m.order = Some(10);
        m.hooks = vec!["on_request".into()];
        m.on_error = Some(OnError::Keep);
        m.timeout_ms = Some(50);
        m
    }

    #[test]
    fn valid_middleware_passes() {
        assert!(validate_manifest(&middleware_manifest()).is_ok());
    }

    #[test]
    fn illegal_kind_runtime_combo_is_rejected() {
        let mut m = middleware_manifest();
        // protocol 不允许 sidecar。
        m.kind = PluginKind::Protocol;
        m.runtime = PluginRuntimeKind::Sidecar;
        let issue = validate_manifest(&m).expect_err("非法组合应拒绝");
        assert_eq!(issue.reason, GateReason::KindRuntimeIllegal);
    }

    #[test]
    fn middleware_missing_required_fields_is_rejected() {
        let mut m = middleware_manifest();
        m.order = None;
        assert!(validate_manifest(&m).is_err());

        let mut m = middleware_manifest();
        m.hooks = vec![];
        assert!(validate_manifest(&m).is_err());

        let mut m = middleware_manifest();
        m.on_error = None;
        assert!(validate_manifest(&m).is_err());

        let mut m = middleware_manifest();
        m.timeout_ms = None;
        assert!(validate_manifest(&m).is_err());
    }

    #[test]
    fn timeout_out_of_range_is_rejected() {
        let mut m = middleware_manifest();
        m.timeout_ms = Some(5000);
        let issue = validate_manifest(&m).expect_err("超时越界应拒绝");
        assert_eq!(issue.reason, GateReason::ManifestInvalid);
    }

    #[test]
    fn unknown_hook_is_rejected() {
        let mut m = middleware_manifest();
        m.hooks = vec!["on_shutdown".into()];
        assert!(validate_manifest(&m).is_err());
    }

    #[test]
    fn privacy_middleware_must_fail_closed() {
        // 隐私遮罩配 keep（fail-open）必须被拒绝。
        let mut privacy = middleware_manifest();
        privacy.id = "mw-privacy-mask".into();
        privacy.on_error = Some(OnError::Keep);
        let issue = validate_manifest(&privacy).expect_err("隐私中间件 keep 应拒绝");
        assert_eq!(issue.reason, GateReason::ManifestInvalid);

        // 配 reject（fail-closed）合法；其他普通中间件 keep 仍合法。
        privacy.on_error = Some(OnError::Reject);
        assert!(validate_manifest(&privacy).is_ok());
        assert!(validate_manifest(&middleware_manifest()).is_ok());
    }
}
