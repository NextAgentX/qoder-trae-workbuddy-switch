//! 清单内部一致性校验（S0 坏清单拒绝路径）。
//!
//! 与 [`LoadGate`](super::load_gate::LoadGate) 互补：闸门管「运行期能否加载」，本校验管
//! 「清单自身形状是否合法」——kind×runtime、kind×hooks、中间件必填项、超时区间、
//! v2 必填字段、id/name 形状、未知字段。校验失败返回稳定原因码，供审计 / 门禁复用。
//!
//! 两级校验：
//! - [`validate_raw_manifest`]：在反序列化前检查原始 JSON（未知字段、schemaVersion、
//!   v2 必填键是否存在、id 正则）；
//! - [`validate_manifest`]：在已解码结构上检查 kind×runtime、hooks 矩阵、中间件必填项、
//!   超时区间与隐私 fail-closed。

use serde_json::Value;

use crate::modules::plugins::{
    OnError, PluginKind, PluginManifest, HOST_API_VERSION,
};

use super::builtin::PRIVACY_MIDDLEWARE;
use super::load_gate::{runtime_allowed, GateReason};

/// 清单允许出现的全部键（v1 兼容键 + v2 键）；未列出的键一律视为未知字段（fail-closed）。
const KNOWN_MANIFEST_KEYS: &[&str] = &[
    "id",
    "name",
    "kind",
    "level",
    "enabled",
    "permissions",
    "trust",
    "endpoints",
    "note",
    "schemaVersion",
    "runtime",
    "apiVersion",
    "version",
    "order",
    "hooks",
    "onError",
    "timeoutMs",
    "optionsSchema",
    "defaultOptions",
    "compat",
    "risk",
    "riskNote",
    "officialAlternative",
    // v1 legacy 兼容字段（随仓平台 / 实验清单照读；v2 不再使用）。
    "scopes",
    "capabilities",
];

/// 各 kind 允许声明的钩子白名单（spec §2.2 扩展点矩阵 / §2.4 清单约束）。
///
/// | kind | 允许钩子 |
/// |:--|:--|
/// | middleware | `on_request` / `on_event` / `on_response` |
/// | routing | `strategy.rank` |
/// | entry | `entry.handle` |
/// | wiring | `wiring.detect / plan / apply / verify / restore / drift` |
/// | protocol / platform / export / script | 清单不声明钩子（动作经宿主 Broker API） |
pub fn hooks_for_kind(kind: PluginKind) -> &'static [&'static str] {
    match kind {
        PluginKind::Middleware => &["on_request", "on_event", "on_response"],
        PluginKind::Routing => &["strategy.rank"],
        PluginKind::Entry => &["entry.handle"],
        PluginKind::Wiring => &[
            "wiring.detect",
            "wiring.plan",
            "wiring.apply",
            "wiring.verify",
            "wiring.restore",
            "wiring.drift",
        ],
        PluginKind::Protocol
        | PluginKind::Platform
        | PluginKind::Export
        | PluginKind::Script => &[],
    }
}

/// 一条清单校验问题：稳定原因码 + 可读说明。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestIssue {
    pub reason: GateReason,
    pub message: String,
}

impl ManifestIssue {
    fn new(reason: GateReason, message: impl Into<String>) -> Self {
        Self {
            reason,
            message: message.into(),
        }
    }
}

/// id 正则：`^[a-z][a-z0-9-]*$`（kebab-case，不以 `-` 开头，不含大写 / 下划线）。
fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// 校验原始 JSON 清单（反序列化前）：未知字段、schemaVersion、id/name 形状、v2 必填键。
pub fn validate_raw_manifest(value: &Value) -> Result<(), ManifestIssue> {
    let obj = value.as_object().ok_or_else(|| {
        ManifestIssue::new(GateReason::ManifestInvalid, "清单必须是 JSON 对象")
    })?;

    // 未知字段：v1/v2 都只认白名单键（v1 legacy 键 `scopes` / `capabilities` 已列入）。
    for key in obj.keys() {
        if !KNOWN_MANIFEST_KEYS.contains(&key.as_str()) {
            return Err(ManifestIssue::new(
                GateReason::ManifestInvalid,
                format!("未知清单字段「{key}」"),
            ));
        }
    }

    // schemaVersion：缺省按 1 读入；只允许 1 / 2。
    let schema_version = match obj.get("schemaVersion") {
        Some(Value::Number(n)) => n
            .as_u64()
            .filter(|v| *v <= u8::MAX as u64)
            .ok_or_else(|| {
                ManifestIssue::new(GateReason::ManifestInvalid, "schemaVersion 必须是 0–255 整数")
            })? as u8,
        Some(_) => {
            return Err(ManifestIssue::new(
                GateReason::ManifestInvalid,
                "schemaVersion 必须是整数",
            ))
        }
        None => 1,
    };
    if !matches!(schema_version, 1 | 2) {
        return Err(ManifestIssue::new(
            GateReason::ManifestInvalid,
            format!("schemaVersion={schema_version} 非法（仅允许 1 / 2）"),
        ));
    }

    // id：必填、非空、kebab-case 正则。
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| ManifestIssue::new(GateReason::ManifestInvalid, "清单缺必填字段 `id`"))?;
    if id.trim().is_empty() {
        return Err(ManifestIssue::new(
            GateReason::ManifestInvalid,
            "清单 `id` 不能为空",
        ));
    }
    if !valid_id(id) {
        return Err(ManifestIssue::new(
            GateReason::ManifestInvalid,
            format!("id「{id}」不符合 ^[a-z][a-z0-9-]*$（kebab-case）"),
        ));
    }

    // name：必填、非空字符串。
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| ManifestIssue::new(GateReason::ManifestInvalid, "清单缺必填字段 `name`"))?;
    if name.trim().is_empty() {
        return Err(ManifestIssue::new(
            GateReason::ManifestInvalid,
            "清单 `name` 不能为空",
        ));
    }

    // kind：必填且为合法枚举。
    let kind = obj
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| ManifestIssue::new(GateReason::ManifestInvalid, "清单缺必填字段 `kind`"))?;
    let known_kind = matches!(
        kind,
        "platform"
            | "export"
            | "entry"
            | "protocol"
            | "middleware"
            | "routing"
            | "wiring"
            | "script"
    );
    if !known_kind {
        return Err(ManifestIssue::new(
            GateReason::ManifestInvalid,
            format!("kind「{kind}」非法（七类之一或 legacy `script`）"),
        ));
    }

    // hooks：若声明必须是字符串数组。
    if let Some(hooks) = obj.get("hooks") {
        let hooks = hooks.as_array().ok_or_else(|| {
            ManifestIssue::new(GateReason::ManifestInvalid, "`hooks` 必须是字符串数组")
        })?;
        for hook in hooks {
            hook.as_str().ok_or_else(|| {
                ManifestIssue::new(GateReason::ManifestInvalid, "hooks 元素必须是字符串")
            })?;
        }
    }

    // v2 必填：runtime / apiVersion / version / permissions / compat（缺省回落仅 v1 允许）。
    if schema_version == 2 {
        for required in ["runtime", "apiVersion", "version", "permissions", "compat"] {
            if !obj.contains_key(required) {
                return Err(ManifestIssue::new(
                    GateReason::ManifestInvalid,
                    format!("v2 清单缺必填字段 `{required}`"),
                ));
            }
        }
        let api_version = obj
            .get("apiVersion")
            .and_then(Value::as_u64)
            .ok_or_else(|| {
                ManifestIssue::new(GateReason::ManifestInvalid, "`apiVersion` 必须是正整数")
            })?;
        if api_version < 1 {
            return Err(ManifestIssue::new(
                GateReason::ManifestInvalid,
                "`apiVersion` 必须 ≥ 1",
            ));
        }
        let version = obj
            .get("version")
            .and_then(Value::as_str)
            .ok_or_else(|| ManifestIssue::new(GateReason::ManifestInvalid, "`version` 必须是字符串"))?;
        if version.trim().is_empty() {
            return Err(ManifestIssue::new(
                GateReason::ManifestInvalid,
                "`version` 不能为空",
            ));
        }
    }

    Ok(())
}

/// 校验已解码清单的内部一致性；首个问题即返回（fail-closed）。
pub fn validate_manifest(manifest: &PluginManifest) -> Result<(), ManifestIssue> {
    // schemaVersion 只允许 1 / 2。
    if !matches!(manifest.schema_version(), 1 | 2) {
        return Err(ManifestIssue::new(
            GateReason::ManifestInvalid,
            format!("schemaVersion={} 非法（仅允许 1 / 2）", manifest.schema_version()),
        ));
    }

    // id / name 形状（反序列化不丢空串，这里再拦一次）。
    if manifest.id.trim().is_empty() || !valid_id(&manifest.id) {
        return Err(ManifestIssue::new(
            GateReason::ManifestInvalid,
            format!("id「{}」不符合 ^[a-z][a-z0-9-]*$", manifest.id),
        ));
    }
    if manifest.name.trim().is_empty() {
        return Err(ManifestIssue::new(
            GateReason::ManifestInvalid,
            "清单 `name` 不能为空",
        ));
    }

    // kind × runtime 合法。
    let runtime = manifest.effective_runtime();
    if !runtime_allowed(manifest.kind, runtime) {
        return Err(ManifestIssue::new(
            GateReason::KindRuntimeIllegal,
            format!("kind × runtime 非法：{:?} × {:?}", manifest.kind, runtime),
        ));
    }

    // kind × hooks：未知或不属于该 kind 的钩子一律拒绝。
    let allowed = hooks_for_kind(manifest.kind);
    for hook in &manifest.hooks {
        if !allowed.contains(&hook.as_str()) {
            return Err(ManifestIssue::new(
                GateReason::ManifestInvalid,
                format!("kind {:?} 不允许钩子「{hook}」", manifest.kind),
            ));
        }
    }

    // 超时区间。
    if let Some(timeout_ms) = manifest.timeout_ms {
        if !(crate::modules::plugins::TIMEOUT_MS_MIN..=crate::modules::plugins::TIMEOUT_MS_MAX)
            .contains(&timeout_ms)
        {
            return Err(ManifestIssue::new(
                GateReason::ManifestInvalid,
                format!("timeoutMs={timeout_ms} 超出 1–2000 区间"),
            ));
        }
    }

    // 中间件必填：order / hooks / onError / timeoutMs。
    if manifest.kind == PluginKind::Middleware {
        if manifest.order.is_none() {
            return Err(ManifestIssue::new(
                GateReason::ManifestInvalid,
                "中间件必填 order",
            ));
        }
        if manifest.hooks.is_empty() {
            return Err(ManifestIssue::new(
                GateReason::ManifestInvalid,
                "中间件必填非空 hooks",
            ));
        }
        if manifest.on_error.is_none() {
            return Err(ManifestIssue::new(
                GateReason::ManifestInvalid,
                "中间件必填 onError（keep/reject）",
            ));
        }
        if manifest.timeout_ms.is_none() {
            return Err(ManifestIssue::new(
                GateReason::ManifestInvalid,
                "中间件必填 timeoutMs（1–2000）",
            ));
        }
        // 隐私类中间件强制 fail-closed：异常不得按原文发出。
        if PRIVACY_MIDDLEWARE.contains(&manifest.id.as_str())
            && manifest.on_error != Some(OnError::Reject)
        {
            return Err(ManifestIssue::new(
                GateReason::ManifestInvalid,
                format!(
                    "隐私中间件 {} 必须 onError=reject（fail-closed）",
                    manifest.id
                ),
            ));
        }
    }

    // v2：apiVersion 必须与宿主兼容（缺省回落仅 v1 允许；v2 缺键已在 raw 校验拦截）。
    if manifest.schema_version() == 2 && manifest.host_api_version() != HOST_API_VERSION {
        return Err(ManifestIssue::new(
            GateReason::ApiMismatch,
            format!(
                "apiVersion={} 与宿主 HOST_API_VERSION={HOST_API_VERSION} 不兼容",
                manifest.host_api_version()
            ),
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::plugins::{OnError, PluginKind, PluginManifest, PluginRuntimeKind};

    #[allow(clippy::field_reassign_with_default)]
    fn middleware_manifest() -> PluginManifest {
        let mut m = PluginManifest::default();
        m.schema_version = Some(2);
        m.id = "mw-test".into();
        m.name = "测试中间件".into();
        m.kind = PluginKind::Middleware;
        m.runtime = PluginRuntimeKind::Builtin;
        m.api_version = Some(1);
        m.version = Some("1.0.0".into());
        m.compat = Some(crate::modules::plugins::CompatPolicy::default());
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

    // ── raw JSON 校验（M-1）───────────────────────────────────────────────

    fn parse_raw(raw: &str) -> Result<(), ManifestIssue> {
        let value: Value = serde_json::from_str(raw).expect("夹具 JSON 合法");
        validate_raw_manifest(&value)
    }

    #[test]
    fn raw_v1_manifest_passes_with_legacy_fields() {
        let raw = r#"{
            "id": "minimax-code",
            "name": "MiniMax Code",
            "kind": "platform",
            "level": "experimental",
            "enabled": false,
            "permissions": {"readConfig": false},
            "trust": {"trusted": false, "sha256": null},
            "endpoints": [],
            "scopes": [],
            "capabilities": [],
            "compat": {"versions": {"min": null, "max": null}}
        }"#;
        assert!(parse_raw(raw).is_ok());
    }

    #[test]
    fn raw_v2_valid_manifest_passes() {
        let raw = r#"{
            "schemaVersion": 2,
            "id": "mw-history-trim",
            "name": "历史裁剪",
            "kind": "middleware",
            "runtime": "builtin",
            "apiVersion": 1,
            "version": "1.0.0",
            "level": "official",
            "permissions": {"gatewayBody": true},
            "compat": {"protocols": ["chat"]}
        }"#;
        assert!(parse_raw(raw).is_ok());
    }

    #[test]
    fn raw_schema_version_99_is_rejected() {
        let raw = r#"{
            "schemaVersion": 99,
            "id": "mw-x", "name": "X", "kind": "middleware",
            "permissions": {}, "trust": {"trusted": false}
        }"#;
        let issue = parse_raw(raw).expect_err("schemaVersion 99 应拒绝");
        assert_eq!(issue.reason, GateReason::ManifestInvalid);
    }

    #[test]
    fn raw_empty_or_illegal_id_is_rejected() {
        let empty = r#"{"id":"","name":"X","kind":"platform","permissions":{},"trust":{"trusted":false}}"#;
        assert!(parse_raw(empty).is_err());
        let bad = r#"{"id":"Bad_ID","name":"X","kind":"platform","permissions":{},"trust":{"trusted":false}}"#;
        assert!(parse_raw(bad).is_err());
        let starts_dash = r#"{"id":"-mw","name":"X","kind":"platform","permissions":{},"trust":{"trusted":false}}"#;
        assert!(parse_raw(starts_dash).is_err());
    }

    #[test]
    fn raw_empty_name_is_rejected() {
        let raw = r#"{"id":"mw-x","name":"  ","kind":"platform","permissions":{},"trust":{"trusted":false}}"#;
        assert!(parse_raw(raw).is_err());
    }

    #[test]
    fn raw_unknown_field_is_rejected() {
        let raw = r#"{
            "id": "mw-x", "name": "X", "kind": "middleware",
            "permissions": {}, "trust": {"trusted": false},
            "bogusField": 1
        }"#;
        let issue = parse_raw(raw).expect_err("未知字段应拒绝");
        assert_eq!(issue.reason, GateReason::ManifestInvalid);
    }

    #[test]
    fn raw_v2_missing_required_fields_is_rejected() {
        let missing_runtime = r#"{
            "schemaVersion": 2, "id": "mw-x", "name": "X", "kind": "middleware",
            "apiVersion": 1, "version": "1.0.0",
            "permissions": {}, "compat": {}
        }"#;
        assert!(parse_raw(missing_runtime).is_err());

        let missing_api = r#"{
            "schemaVersion": 2, "id": "mw-x", "name": "X", "kind": "middleware",
            "runtime": "builtin", "version": "1.0.0",
            "permissions": {}, "compat": {}
        }"#;
        assert!(parse_raw(missing_api).is_err());

        let missing_compat = r#"{
            "schemaVersion": 2, "id": "mw-x", "name": "X", "kind": "middleware",
            "runtime": "builtin", "apiVersion": 1, "version": "1.0.0",
            "permissions": {}
        }"#;
        assert!(parse_raw(missing_compat).is_err());
    }

    // ── kind × hooks 矩阵（M-2）────────────────────────────────────────────

    #[test]
    fn middleware_declaring_strategy_rank_is_rejected() {
        let mut m = middleware_manifest();
        m.hooks = vec!["strategy.rank".into()];
        let issue = validate_manifest(&m).expect_err("middleware 不得声明 strategy.rank");
        assert_eq!(issue.reason, GateReason::ManifestInvalid);
    }

    #[test]
    fn platform_declaring_on_request_is_rejected() {
        let mut m = middleware_manifest();
        m.kind = PluginKind::Platform;
        m.hooks = vec!["on_request".into()];
        assert!(validate_manifest(&m).is_err());
    }

    #[test]
    fn routing_and_wiring_hooks_match_matrix() {
        let mut routing = middleware_manifest();
        routing.kind = PluginKind::Routing;
        routing.hooks = vec!["strategy.rank".into()];
        assert!(validate_manifest(&routing).is_ok());

        let mut wiring = middleware_manifest();
        wiring.kind = PluginKind::Wiring;
        wiring.hooks = vec!["wiring.detect".into(), "wiring.drift".into()];
        assert!(validate_manifest(&wiring).is_ok());

        // routing 声明 wiring 钩子 ⇒ 拒绝。
        routing.hooks = vec!["wiring.plan".into()];
        assert!(validate_manifest(&routing).is_err());
    }
}
