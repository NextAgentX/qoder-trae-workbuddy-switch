//! 内置插件影子注册（§2.6，S0 先注册、行为 0 变化）。
//!
//! 本清单是现有硬编码表的**对照源**：只做声明注册，不改变现有执行路径。随仓官方内置
//! 与外部插件走同一契约；冲突时内置优先并在扫描阶段记 `id_conflict`。
//!
//! 注册面：
//! - protocol 3：`proto-openai-chat` / `proto-anthropic-messages` / `proto-openai-responses`
//! - routing strategy 5：`strategy-current` / `strategy-pinned` / `strategy-max-credits`
//!   / `strategy-random` / `strategy-sequential`
//! - middleware 8：`mw-model-map` / `mw-param-override` / `mw-history-trim` /
//!   `mw-think-tags` / `mw-empty-reply` / `mw-codex-history` / `mw-system-prompt` /
//!   `mw-privacy-mask`（隐私遮罩强制 `onError: reject`，fail-closed）
//! - wiring 4：`wiring-claude-code` / `wiring-codex` / `wiring-opencode` / `wiring-dsh`
//! - entry 4：`entry-unified` / `entry-workbuddy` / `entry-trae` / `entry-qoder`

use crate::modules::plugins::{
    OnError, PluginKind, PluginLevel, PluginManifest, PluginRuntimeKind, RiskLevel,
};

/// 内置影子插件全部 id（门禁冲突核对用；与 [`builtin_shadow_manifests`] 一一对应）。
pub const BUILTIN_SHADOW_IDS: &[&str] = &[
    // protocol
    "proto-openai-chat",
    "proto-anthropic-messages",
    "proto-openai-responses",
    // routing strategy
    "strategy-current",
    "strategy-pinned",
    "strategy-max-credits",
    "strategy-random",
    "strategy-sequential",
    // middleware
    "mw-model-map",
    "mw-privacy-mask",
    "mw-system-prompt",
    "mw-param-override",
    "mw-history-trim",
    "mw-codex-history",
    "mw-think-tags",
    "mw-empty-reply",
    // wiring
    "wiring-claude-code",
    "wiring-codex",
    "wiring-opencode",
    "wiring-dsh",
    // entry
    "entry-unified",
    "entry-workbuddy",
    "entry-trae",
    "entry-qoder",
];

/// 判断 id 是否属于内置影子集合。
pub fn is_builtin_id(id: &str) -> bool {
    BUILTIN_SHADOW_IDS.contains(&id)
}

/// 隐私类中间件：强制 fail-closed（`onError=reject`，异常不得按原文发出）。
pub const PRIVACY_MIDDLEWARE: &[&str] = &["mw-privacy-mask"];

fn v2(
    id: &str,
    name: &str,
    kind: PluginKind,
    runtime: PluginRuntimeKind,
    hooks: Vec<&str>,
    order: Option<u32>,
    on_error: Option<OnError>,
    risk: RiskLevel,
    protocols: Vec<&str>,
) -> PluginManifest {
    let mut manifest = PluginManifest::default();
    manifest.id = id.to_string();
    manifest.name = name.to_string();
    manifest.kind = kind;
    manifest.level = PluginLevel::Official;
    manifest.schema_version = Some(2);
    manifest.runtime = runtime;
    manifest.api_version = Some(1);
    manifest.version = Some("1.0.0".to_string());
    manifest.order = order;
    manifest.hooks = hooks.into_iter().map(str::to_string).collect();
    manifest.on_error = on_error;
    manifest.timeout_ms = Some(crate::modules::plugins::TIMEOUT_MS_DEFAULT);
    manifest.risk = Some(risk);
    manifest.compat = Some(crate::modules::plugins::CompatPolicy {
        min_app: Some("2026.12.171100".to_string()),
        protocols: protocols.into_iter().map(str::to_string).collect(),
        ..Default::default()
    });
    manifest
}

/// 中间件条目（顺序 / 钩子 / 失败语义 / 超时取自 §3.1 内置顺序表）。
fn middleware(
    id: &str,
    name: &str,
    order: u32,
    hooks: Vec<&str>,
    on_error: OnError,
    risk: RiskLevel,
) -> PluginManifest {
    v2(
        id,
        name,
        PluginKind::Middleware,
        PluginRuntimeKind::Builtin,
        hooks,
        Some(order),
        Some(on_error),
        risk,
        vec!["chat", "messages", "responses"],
    )
}

/// 随仓内置影子插件清单（S0 对照源；行为 0 变化）。
pub fn builtin_shadow_manifests() -> Vec<PluginManifest> {
    vec![
        // ── protocol 3 ──────────────────────────────────────────────────
        v2(
            "proto-openai-chat",
            "OpenAI Chat 协议",
            PluginKind::Protocol,
            PluginRuntimeKind::Builtin,
            vec![],
            None,
            None,
            RiskLevel::Low,
            vec!["chat"],
        ),
        v2(
            "proto-anthropic-messages",
            "Anthropic Messages 协议",
            PluginKind::Protocol,
            PluginRuntimeKind::Builtin,
            vec![],
            None,
            None,
            RiskLevel::Low,
            vec!["messages"],
        ),
        v2(
            "proto-openai-responses",
            "OpenAI Responses 协议",
            PluginKind::Protocol,
            PluginRuntimeKind::Builtin,
            vec![],
            None,
            None,
            RiskLevel::Low,
            vec!["responses"],
        ),
        // ── routing strategy 5 ─────────────────────────────────────────
        v2(
            "strategy-current",
            "当前账号策略",
            PluginKind::Routing,
            PluginRuntimeKind::Builtin,
            vec!["strategy.rank"],
            None,
            None,
            RiskLevel::Low,
            vec![],
        ),
        v2(
            "strategy-pinned",
            "钉扎账号策略",
            PluginKind::Routing,
            PluginRuntimeKind::Builtin,
            vec!["strategy.rank"],
            None,
            None,
            RiskLevel::Low,
            vec![],
        ),
        v2(
            "strategy-max-credits",
            "最大额度策略",
            PluginKind::Routing,
            PluginRuntimeKind::Builtin,
            vec!["strategy.rank"],
            None,
            None,
            RiskLevel::Low,
            vec![],
        ),
        v2(
            "strategy-random",
            "随机策略",
            PluginKind::Routing,
            PluginRuntimeKind::Builtin,
            vec!["strategy.rank"],
            None,
            None,
            RiskLevel::Low,
            vec![],
        ),
        v2(
            "strategy-sequential",
            "顺序策略",
            PluginKind::Routing,
            PluginRuntimeKind::Builtin,
            vec!["strategy.rank"],
            None,
            None,
            RiskLevel::Low,
            vec![],
        ),
        // ── middleware 8（§3.1 顺序表）─────────────────────────────────
        middleware(
            "mw-model-map",
            "模型别名 / 重定向",
            0,
            vec!["on_request"],
            OnError::Keep,
            RiskLevel::Low,
        ),
        middleware(
            "mw-privacy-mask",
            "隐私遮罩 / 回填",
            10,
            vec!["on_request", "on_event", "on_response"],
            OnError::Reject,
            RiskLevel::Medium,
        ),
        middleware(
            "mw-system-prompt",
            "固定系统指令注入",
            20,
            vec!["on_request"],
            OnError::Keep,
            RiskLevel::Low,
        ),
        middleware(
            "mw-param-override",
            "参数覆写",
            30,
            vec!["on_request"],
            OnError::Keep,
            RiskLevel::Low,
        ),
        middleware(
            "mw-history-trim",
            "历史裁剪",
            40,
            vec!["on_request"],
            OnError::Keep,
            RiskLevel::Low,
        ),
        middleware(
            "mw-codex-history",
            "Codex 历史清理",
            50,
            vec!["on_request"],
            OnError::Keep,
            RiskLevel::Low,
        ),
        middleware(
            "mw-think-tags",
            "思考标签互转",
            60,
            vec!["on_event", "on_response"],
            OnError::Keep,
            RiskLevel::Low,
        ),
        middleware(
            "mw-empty-reply",
            "空回复丢弃",
            70,
            vec!["on_event", "on_response"],
            OnError::Keep,
            RiskLevel::Low,
        ),
        // ── wiring 4 ────────────────────────────────────────────────────
        v2(
            "wiring-claude-code",
            "Claude Code 接入",
            PluginKind::Wiring,
            PluginRuntimeKind::Builtin,
            vec![
                "wiring.detect",
                "wiring.plan",
                "wiring.apply",
                "wiring.verify",
                "wiring.restore",
                "wiring.drift",
            ],
            None,
            None,
            RiskLevel::Low,
            vec![],
        ),
        v2(
            "wiring-codex",
            "Codex 接入",
            PluginKind::Wiring,
            PluginRuntimeKind::Builtin,
            vec![
                "wiring.detect",
                "wiring.plan",
                "wiring.apply",
                "wiring.verify",
                "wiring.restore",
                "wiring.drift",
            ],
            None,
            None,
            RiskLevel::Low,
            vec![],
        ),
        v2(
            "wiring-opencode",
            "OpenCode 接入",
            PluginKind::Wiring,
            PluginRuntimeKind::Builtin,
            vec![
                "wiring.detect",
                "wiring.plan",
                "wiring.apply",
                "wiring.verify",
                "wiring.restore",
                "wiring.drift",
            ],
            None,
            None,
            RiskLevel::Low,
            vec![],
        ),
        v2(
            "wiring-dsh",
            "DSH 接入",
            PluginKind::Wiring,
            PluginRuntimeKind::Builtin,
            vec![
                "wiring.detect",
                "wiring.plan",
                "wiring.apply",
                "wiring.verify",
                "wiring.restore",
                "wiring.drift",
            ],
            None,
            None,
            RiskLevel::Low,
            vec![],
        ),
        // ── entry 4 ────────────────────────────────────────────────────
        v2(
            "entry-unified",
            "统一网关入口",
            PluginKind::Entry,
            PluginRuntimeKind::Builtin,
            vec!["entry.handle"],
            None,
            None,
            RiskLevel::Low,
            vec!["chat", "messages", "responses"],
        ),
        v2(
            "entry-workbuddy",
            "WorkBuddy 入口",
            PluginKind::Entry,
            PluginRuntimeKind::Builtin,
            vec!["entry.handle"],
            None,
            None,
            RiskLevel::Low,
            vec!["chat"],
        ),
        v2(
            "entry-trae",
            "Trae 入口",
            PluginKind::Entry,
            PluginRuntimeKind::Builtin,
            vec!["entry.handle"],
            None,
            None,
            RiskLevel::Low,
            vec!["chat"],
        ),
        v2(
            "entry-qoder",
            "Qoder 入口",
            PluginKind::Entry,
            PluginRuntimeKind::Builtin,
            vec!["entry.handle"],
            None,
            None,
            RiskLevel::Low,
            vec!["chat"],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadow_ids_match_manifest_count() {
        let manifests = builtin_shadow_manifests();
        assert_eq!(manifests.len(), BUILTIN_SHADOW_IDS.len());
        let ids: Vec<&str> = manifests.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, BUILTIN_SHADOW_IDS);
    }

    #[test]
    fn privacy_mask_is_fail_closed() {
        let mask = builtin_shadow_manifests()
            .into_iter()
            .find(|m| m.id == "mw-privacy-mask")
            .expect("隐私遮罩在影子注册内");
        assert_eq!(mask.on_error, Some(OnError::Reject));
    }
}
