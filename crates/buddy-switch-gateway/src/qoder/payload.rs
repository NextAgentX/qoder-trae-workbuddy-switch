//! Qoder 请求整形 / 模型清单（**薄层**）—— 协议实现在
//! [`buddy_switch_core::modules::qoder::api`]，这里只做网关特有的取数选择：
//! 默认模型回落、粘性键、模型清单响应形状、清单元数据查找。

use std::collections::{BTreeSet, HashSet};

use serde_json::{json, Value};

use buddy_switch_core::modules::qoder::region::QoderRegion;

/// 本次请求要用的模型名：显式 `model` → 配置默认 →（调用方保证非空）。
pub fn model_of(parsed: &Value, default_model: &str) -> String {
    if let Some(model) = parsed.get("model").and_then(Value::as_str) {
        if !model.is_empty() {
            return model.to_string();
        }
    }
    default_model.to_string()
}

/// 上游这次回答**是不是「没有计费」** —— 唯一判据在 `usage` 里：
///
/// | `usage.billable` | 判定 | 依据 |
/// |:--|:--|:--|
/// | `true` | 计费 | 正常模型回答（真机 2026-12-14：`credits > 0`） |
/// | `false` | **未计费** | 真机复现：清单外模型名（`doesnotexist` / `q37fmodel`）照回 200 + 正常正文，`credits` 恒为 0 |
/// | 字段缺失 | 不判定 | 上游没给 ⇒ 不猜（本地 mock 与旧快照都不带这个字段） |
///
/// ⚠️ **只能当提示，不能当拒绝**：清单外但仍计费的旧别名真机存在
/// （`performance` / `gm51model` 实测 `billable:true`）⇒ 按「不在本地清单」拒绝会误杀它们；
/// 上游未计费的回答也可能是**真的免费档**，本仓无从区分 ⇒ 只把事实告诉客户端。
pub fn usage_is_unbilled(usage: Option<&Value>) -> bool {
    usage
        .and_then(|usage| usage.get("billable"))
        .and_then(Value::as_bool)
        == Some(false)
}

/// 未计费回答的可读提示（**不改状态码**：仍是 200，客户端拿到的正文逐字不变）。
///
/// 必须给出「下一步看哪里」：名字多半来自 `GET /v1/models` 之外（拼错、漏了命名空间前缀、
/// 或官方已下线的旧别名），而不是让用户对着一个「看起来正常」的回答猜。
pub fn unbilled_hint(model: &str, scope: buddy_switch_core::modules::product::Scope) -> String {
    format!(
        "上游对模型 `{model}`（{}）的这次回答未计费（usage.billable=false，credits=0）。\
         这通常说明该名字不在官方模型清单里：上游没有按它计费，可能并没有真的用到你要的模型。\
         可用 id 见 `GET /v1/models`（统一网关需带命名空间前缀，如 `qoder-global/…`）",
        crate::disabled_models::scope_display(scope),
    )
}

/// 提示头 + 提示体字段的**名字**（三处出口与测试共用，避免拼错漂移）。
pub const UNBILLED_WARNING_HEADER: &str = "x-buddy-switch-unbilled-model";
pub const UNBILLED_WARNING_FIELD: &str = "x_buddy_switch_unbilled_model";

/// 是否流式（OpenAI 语义：缺省 `false`；上游**恒**走流式，由聚合层本地折叠）。
pub fn wants_stream(parsed: &Value) -> bool {
    parsed
        .get("stream")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// 会话粘性键（`metadata.conversation_id` 优先，回落 `metadata.session_id`；
/// Responses 客户端（Codex 等）没有 `metadata`，用 `prompt_cache_key`
/// —— 它本身就是「同一段会话复用同一前缀」的语义，与粘性同目的；Chat 请求缺少
/// 显式 ID 时以 system + 首条 user 内容的哈希指纹兜底，固定 `user` 不用于粘性。
pub fn sticky_key_of(parsed: &Value) -> Option<String> {
    crate::protocol::responses::session_identity_of(parsed)
        .map(str::to_string)
        .or_else(|| crate::session_headers::chat_content_identity(parsed))
}

/// Resolve explicit body/header identity first, then fall back to content in the
/// original or translated Chat payload. The translated payload is required for
/// Responses and Anthropic inputs, whose wire formats do not contain `messages`.
pub fn sticky_identity_for_request(
    parsed: &Value,
    headers: &axum::http::HeaderMap,
    chat_payload: &Value,
) -> Option<String> {
    crate::protocol::responses::session_identity_of(parsed)
        .map(str::to_string)
        .or_else(|| crate::session_headers::response_session_identity(parsed, headers))
        .or_else(|| crate::session_headers::chat_content_identity(parsed))
        .or_else(|| crate::session_headers::chat_content_identity(chat_payload))
}

/// Responses 请求（`POST /v1/responses`）→ 上游 chat 形态。
///
/// 与 WB 那条线**共用** [`crate::protocol::responses::to_upstream_request`]
/// （`input` / `instructions` / `tools` / `tool_choice` / `max_output_tokens`
/// 的翻译只有一份）；这里只补 Qoder 上游额外认的**思考档位**：
/// Responses 把它放在 `reasoning.effort` 里，而 `build_chat_body` 读的是
/// `payload.reasoning.effort` / `reasoning_effort` —— 不搬过来就等于用户设了
/// `model_reasoning_effort = "high"` 却拿到默认档。
pub fn responses_to_chat(parsed: &Value) -> Value {
    let mut payload = crate::protocol::responses::to_upstream_request(parsed);
    if let Some(reasoning) = parsed.get("reasoning") {
        if let Some(object) = payload.as_object_mut() {
            object.insert("reasoning".to_string(), reasoning.clone());
        }
    }
    payload
}

/// 本次请求声明的工具名集合（供泄漏回声回读的守卫；无 tools ⇒ `None`）。
pub fn allowed_tool_names(parsed: &Value) -> Option<HashSet<String>> {
    let tools = parsed.get("tools").and_then(Value::as_array)?;
    let mut names = HashSet::new();
    for tool in tools {
        let name = tool
            .get("function")
            .and_then(|function| function.get("name"))
            .and_then(Value::as_str)
            .or_else(|| tool.get("name").and_then(Value::as_str));
        if let Some(name) = name {
            if !name.is_empty() {
                names.insert(name.to_string());
            }
        }
    }
    if names.is_empty() {
        None
    } else {
        Some(names)
    }
}

/// `/v1/models` 响应：清单元数据 + **禁用过滤**（`disabled` 是该区域作用域的集合）。
///
/// ★ 图片能力（issue #101）：Qoder 的官方清单**没有**多模态字段 ⇒ `upstream = None`，
/// 能下发的只有用户在「模型」页手动指定的覆盖（`model_capability` 是唯一解析点）。
pub fn models_response(
    catalog: &[Value],
    disabled: &BTreeSet<String>,
    max_context: bool,
    scope: buddy_switch_core::modules::product::Scope,
) -> Value {
    let data: Vec<Value> = catalog
        .iter()
        .filter(|entry| {
            let id = entry
                .get("id")
                .or_else(|| entry.get("key"))
                .and_then(Value::as_str)
                .unwrap_or("");
            !crate::disabled_models::is_disabled_in(disabled, id)
        })
        .map(|entry| {
            let id = entry
                .get("id")
                .or_else(|| entry.get("key"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let mut value = json!({
                "id": id,
                "object": "model",
                "created": 0,
                "owned_by": "qoder",
                "display_name": entry.get("display_name").cloned().unwrap_or(Value::String(id.to_string())),
                "is_reasoning": entry.get("is_reasoning").cloned().unwrap_or(Value::Bool(false)),
                "max_input_tokens": entry.get("max_input_tokens").cloned(),
                // 与 WB / Trae 对齐：OpenAI 兼容客户端读 `context_length`。
                // 开关开 ⇒ 上游最大档（如 1M）；关 ⇒ 默认档（如 200K）。
                // ★ 全部收窄到客户端安全档（理由见 `routes::models::CLIENT_SAFE_CONTEXT_WINDOW`）；
                //   管理面（[`admin_models_response`]）**不压**，那里要显示上游真实值。
                "context_length": selected_window(entry, max_context)
                    .map(crate::routes::models::client_safe_window_i64),
                // 两档原值（前端本地即时切换用）。
                "context_length_default": context_windows(entry)
                    .0
                    .map(crate::routes::models::client_safe_window_i64),
                "context_length_max": context_windows(entry)
                    .1
                    .map(crate::routes::models::client_safe_window_i64),
            });
            if let Some(object) = value.as_object_mut() {
                crate::model_capability::apply(object, scope, id, None);
            }
            value
        })
        .collect();
    json!({ "object": "list", "data": data })
}

/// 管理面模型清单（**未过滤**禁用 + 逐条 `disabled` 标记 + 来源三级）—— 两宿主共用的**唯一**形状。
///
/// ## 与 [`models_response`]（网关出口 ①）的分工
///
/// - 出口 ①：**过滤掉**被禁用的模型（外部客户端就该看不到它们）；
/// - 管理面：**全都给**（否则用户会以为禁用过的模型从上游消失了），逐条标 `disabled`，
///   由前端据此渲染「已禁用 + 启用」那一行 —— 「网关真正暴露的条数」= 全量 − 已禁用，
///   与出口 ① **同源同判据**（`is_disabled_in`）。
///
/// ⚠️ 形状由本函数**唯一产出**（`MEMORY.md §二`：两条通道不得各自拼装 JSON ——
/// `copy_sessions` 事故的直接对策：webui 与桌面端各自拼形状，一处改了另一处静默漂移）。
pub fn admin_models_response(
    region: QoderRegion,
    catalog: &super::CatalogView,
    disabled: &BTreeSet<String>,
    max_context: bool,
) -> Value {
    let data: Vec<Value> = catalog
        .models
        .iter()
        .map(|entry| {
            let id = entry
                .get("id")
                .or_else(|| entry.get("key"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let mut value = json!({
                "id": id,
                "object": "model",
                "owned_by": "qoder",
                "display_name": entry
                    .get("display_name")
                    .cloned()
                    .unwrap_or_else(|| Value::String(id.to_string())),
                "is_reasoning": entry
                    .get("is_reasoning")
                    .cloned()
                    .unwrap_or(Value::Bool(false)),
                "max_input_tokens": entry.get("max_input_tokens").cloned(),
                "context_length": selected_window(entry, max_context),
                "context_length_default": context_windows(entry).0,
                "context_length_max": context_windows(entry).1,
                "disabled": crate::disabled_models::is_disabled_in(disabled, id),
                // ★ 官方清单里的**计费与能力事实**原样带上（2026-10-21 补）：
                // 管理面要能显示「峰谷价 / 免费 / 思考档位」，否则用户只能去官网查。
                // `price_factor` 是**倍率**（官方以它为计价系数），`promotion` 才是错峰活动。
                "price_factor": entry.get("price_factor").cloned(),
                "is_free": entry.get("is_free").cloned().unwrap_or(Value::Bool(false)),
                "promotion": entry.get("promotion").cloned(),
                "thinking_efforts": thinking_efforts(entry),
            });
            // 图片能力与出口 ① 同一解析点（管理面显示必须等于网关真正下发的）。
            if let Some(object) = value.as_object_mut() {
                crate::model_capability::apply(
                    object,
                    buddy_switch_core::modules::product::scope_of_qoder_region(region),
                    id,
                    None,
                );
            }
            value
        })
        .collect();
    json!({
        "object": "list",
        "region": region.as_str(),
        "source": catalog.source,
        "fetchedAt": catalog.fetched_at,
        "note": catalog.note,
        "data": data,
    })
}

/// 官方 `thinking_config.enabled.efforts` 的档位名（按官方顺序排好）。
///
/// 结构形如 `{"enabled":{"efforts":{"xhigh":{},"low":{},"medium":{"is_default":true}}}}`；
/// 只有 `disabled` 时返回空数组（= 该模型不支持选档位，**不编**「默认档」）。
fn thinking_efforts(entry: &Value) -> Value {
    let Some(efforts) = entry
        .get("thinking_config")
        .and_then(|config| config.get("enabled"))
        .and_then(|enabled| enabled.get("efforts"))
        .and_then(Value::as_object)
    else {
        return json!([]);
    };
    // 官方词表的展示顺序（低 → 高）；未知档位按字母序接在后面，不丢。
    const ORDER: [&str; 5] = ["minimal", "low", "medium", "high", "xhigh"];
    let mut names: Vec<String> = efforts.keys().cloned().collect();
    names.sort_by_key(|name| {
        ORDER
            .iter()
            .position(|known| known == name)
            .unwrap_or(ORDER.len())
    });
    json!(names)
}

/// 从 `context_config` 里取 (默认窗口, 最大窗口)。
///
/// 上游形态：`{"200K":{"token_count":200000,"is_default":true},"400K":{...},"1M":{...}}`
/// —— 默认档与上限档是**两个数**；没有 `context_config` 时回落 `max_input_tokens`（单档）。
pub fn context_windows(entry: &Value) -> (Option<i64>, Option<i64>) {
    let mut default = None;
    let mut max = None;
    if let Some(config) = entry.get("context_config").and_then(Value::as_object) {
        for window in config.values() {
            let Some(tokens) = window.get("token_count").and_then(Value::as_i64) else {
                continue;
            };
            if tokens <= 0 {
                continue;
            }
            max = Some(max.map_or(tokens, |current: i64| current.max(tokens)));
            if window.get("is_default").and_then(Value::as_bool) == Some(true) {
                default = Some(tokens);
            }
        }
    }
    if max.is_none() {
        max = entry.get("max_input_tokens").and_then(Value::as_i64);
    }
    (default.filter(|value| Some(*value) < max), max)
}

/// 按开关选要用的窗口（默认取上限）。
pub fn selected_window(entry: &Value, max_context: bool) -> Option<i64> {
    let (default, max) = context_windows(entry);
    if max_context {
        max.or(default)
    } else {
        default.or(max)
    }
}

/// 从清单里找某模型的元数据（大小写不敏感 —— 上游对模型名大小写不敏感）。
///
/// 找不到 ⇒ 合成一份**中性元数据**（`key = 用户传的名字`）：不虚构
/// `is_reasoning` / 上下文长度，上游收到不认识的 key 会自己报错 ——
/// 比本地猜一个「像真的」的值诚实。
pub fn meta_for(
    catalog: &[Value],
    model: &str,
    max_context: bool,
) -> buddy_switch_core::modules::qoder::api::ModelMeta {
    for entry in catalog {
        let key = entry
            .get("key")
            .or_else(|| entry.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if key.eq_ignore_ascii_case(model) {
            let mut meta =
                buddy_switch_core::modules::qoder::api::ModelMeta::from_catalog_entry(entry);
            // ★ 请求里的窗口跟着开关走：开 = 上限档，关 = 默认档。
            //   上游 `max_input_tokens` 是**单值**，所以这里直接覆盖成选中的窗口。
            if let Some(window) = selected_window(entry, max_context) {
                meta.max_input_tokens = window;
            }
            return meta;
        }
    }
    buddy_switch_core::modules::qoder::api::ModelMeta {
        key: model.to_string(),
        display_name: model.to_string(),
        is_vl: false,
        is_reasoning: false,
        max_input_tokens: 180_000,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ★ issue #101：没有覆盖、上游也不声明时，出口 ① **不得**出现 `supports_images`。
    ///
    /// 「未声明」与「不支持」是两件事：写 `false` 会让客户端以为这是网关的结论，
    /// 而 Qoder 官方清单根本没有这个字段。
    #[test]
    fn models_response_omits_image_capability_when_undeclared() {
        let catalog = vec![json!({
            "key": "issue101-qoder-probe",
            "display_name": "probe",
            "max_input_tokens": 200_000,
        })];
        let body = models_response(
            &catalog,
            &BTreeSet::new(),
            true,
            buddy_switch_core::modules::product::Scope::QoderCn,
        );
        assert!(
            body["data"][0].get("supports_images").is_none(),
            "上游没声明时不得下发能力断言：{}",
            body["data"][0]
        );
    }

    /// ★ 出口①必须带 `context_length`（OpenAI 兼容客户端读这个字段），
    /// 与 Trae / WB 三平台同名同义；`max_input_tokens` 保留为上游原字段。
    #[test]
    fn models_response_declares_openai_context_length() {
        let catalog = vec![json!({
            "key": "Qwen3.8-Max",
            "display_name": "Qwen3.8-Max",
            "max_input_tokens": 200_000,
        })];
        let body = models_response(
            &catalog,
            &BTreeSet::new(),
            true,
            buddy_switch_core::modules::product::Scope::QoderCn,
        );
        assert_eq!(body["data"][0]["context_length"], 200_000);
        assert_eq!(body["data"][0]["max_input_tokens"], 200_000);
    }

    /// ★ 多窗口：开关开 ⇒ 声明 `context_config` 的最大档（1M），关 ⇒ `is_default` 档（200K）；
    /// 请求里的 `model_config.max_input_tokens` 同源。
    #[test]
    fn context_switch_picks_max_or_default_window() {
        let catalog = vec![json!({
            "key": "qmodel_38max",
            "display_name": "Qwen3.8-Max",
            "max_input_tokens": 180_000,
            "context_config": {
                "200K": {"token_count": 200_000, "is_default": true},
                "400K": {"token_count": 400_000},
                "1M": {"token_count": 1_000_000}
            }
        })];

        let max = models_response(
            &catalog,
            &BTreeSet::new(),
            true,
            buddy_switch_core::modules::product::Scope::QoderCn,
        );
        // 1M 目录值被压到客户端安全档（`CLIENT_SAFE_CONTEXT_WINDOW`）；
        // 低于安全档的默认档原样透出。
        assert_eq!(max["data"][0]["context_length"], 900_000);
        assert_eq!(max["data"][0]["context_length_default"], 200_000);
        assert_eq!(max["data"][0]["context_length_max"], 900_000);
        let lower = models_response(
            &catalog,
            &BTreeSet::new(),
            false,
            buddy_switch_core::modules::product::Scope::QoderCn,
        );
        assert_eq!(lower["data"][0]["context_length"], 200_000);

        assert_eq!(
            meta_for(&catalog, "qmodel_38max", true).max_input_tokens,
            1_000_000
        );
        assert_eq!(
            meta_for(&catalog, "qmodel_38max", false).max_input_tokens,
            200_000
        );
    }

    /// 没有 `context_config` 的老条目 ⇒ 用 `max_input_tokens` 单档，开关不改变结果。
    #[test]
    fn context_switch_handles_single_window_entries() {
        let catalog = [json!({"key": "legacy", "max_input_tokens": 128_000})];
        assert_eq!(selected_window(&catalog[0], true), Some(128_000));
        assert_eq!(selected_window(&catalog[0], false), Some(128_000));
    }

    /// ★ 未计费判据：**只看上游显式的 `billable: false`**；字段缺失一律不判。
    ///
    /// 可证伪：把 `== Some(false)` 改成 `!= Some(true)` ⇒ 第二条断言红
    /// （上游没给 `billable` 的 mock / 旧快照会被误判成未计费，凭空多出警告）。
    #[test]
    fn unbilled_is_only_an_explicit_false() {
        let explicit_false = serde_json::json!({"billable": false, "credits": 0.0});
        assert!(usage_is_unbilled(Some(&explicit_false)));
        assert!(usage_is_unbilled(Some(
            &serde_json::json!({"billable": false})
        )));

        // 真机形态：正常模型回答恒为 `billable: true`。
        let billed = serde_json::json!({"billable": true, "credits": 0.2323});
        assert!(!usage_is_unbilled(Some(&billed)));

        // 缺失 / 非法 / 完全没有 usage ⇒ 一律不判（不猜）。
        assert!(!usage_is_unbilled(None));
        assert!(!usage_is_unbilled(Some(
            &serde_json::json!({"credits": 0.0})
        )));
        assert!(!usage_is_unbilled(Some(
            &serde_json::json!({"billable": "false"})
        )));
    }

    /// 提示文案必须点名**请求的模型**与**作用域**，并指出「去 `/v1/models` 核对名字」。
    #[test]
    fn unbilled_hint_names_model_scope_and_next_step() {
        let hint = unbilled_hint(
            "doesnotexist",
            buddy_switch_core::modules::product::scope_of_qoder_region(QoderRegion::Global),
        );
        assert!(hint.contains("doesnotexist"), "{hint}");
        assert!(hint.contains("Qoder 国际版"), "{hint}");
        assert!(hint.contains("/v1/models"), "{hint}");
    }

    #[test]
    fn model_defaulting_and_stream_flag() {
        assert_eq!(model_of(&json!({"model": "ultimate"}), "x"), "ultimate");
        assert_eq!(model_of(&json!({}), "fallback"), "fallback");
        assert_eq!(model_of(&json!({"model": ""}), "fallback"), "fallback");
        assert!(!wants_stream(&json!({})));
        assert!(wants_stream(&json!({"stream": true})));
    }

    #[test]
    fn sticky_key_requires_metadata_ids() {
        assert_eq!(
            sticky_key_of(&json!({"metadata": {"conversation_id": "c-1"}})),
            Some("c-1".into())
        );
        assert_eq!(
            sticky_key_of(&json!({"metadata": {"session_id": "s-1"}})),
            Some("s-1".into())
        );
        // Responses 客户端（Codex）没有 `metadata`，靠 `prompt_cache_key` 粘同一段会话。
        assert_eq!(
            sticky_key_of(&json!({"prompt_cache_key": "p-1"})),
            Some("p-1".into())
        );
        // `metadata` 优先（同一请求两处都给时以显式会话 id 为准）。
        assert_eq!(
            sticky_key_of(&json!({
                "metadata": {"conversation_id": "c-1"},
                "prompt_cache_key": "p-1",
            })),
            Some("c-1".into())
        );
        assert_eq!(sticky_key_of(&json!({})), None);
        assert_eq!(sticky_key_of(&json!({"metadata": {}})), None);
        assert_eq!(sticky_key_of(&json!({"prompt_cache_key": ""})), None);
    }

    #[test]
    fn responses_identity_uses_converted_messages_and_keeps_project_isolation() {
        let request = |instructions: &str| {
            json!({
                "instructions": instructions,
                "input": [{
                    "type": "message",
                    "role": "user",
                    "content": [{"type": "input_text", "text": "Fix the failing test"}]
                }]
            })
        };
        let a = request("Project A: use Rust");
        let b = request("Project B: use TypeScript");
        let a_chat = responses_to_chat(&a);
        let b_chat = responses_to_chat(&b);
        let identity_a = sticky_identity_for_request(&a, &axum::http::HeaderMap::new(), &a_chat);
        let identity_b = sticky_identity_for_request(&b, &axum::http::HeaderMap::new(), &b_chat);
        assert!(
            identity_a.is_some(),
            "Responses without cache/session IDs need a fallback"
        );
        assert_ne!(
            identity_a, identity_b,
            "project instructions must separate sessions"
        );

        let mut headers = axum::http::HeaderMap::new();
        headers.insert("x-session-id", "qoder-session".parse().unwrap());
        assert_eq!(
            sticky_identity_for_request(&a, &headers, &a_chat),
            crate::session_headers::response_session_identity(&a, &headers),
            "explicit client session headers must win over content fallback"
        );
    }

    /// Responses → chat：复用 `protocol::responses` 的那份翻译，并按 Qoder 上游
    /// 的读法补上思考档位（`reasoning.effort`）。
    #[test]
    fn responses_to_chat_keeps_translation_and_reasoning_effort() {
        let parsed = json!({
            "model": "ultimate",
            "instructions": "be terse",
            "input": [
                {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "hi"}]},
            ],
            "tools": [{"type": "function", "name": "pwsh", "description": "d"}],
            "reasoning": {"effort": "high", "summary": "auto"},
            "max_output_tokens": 256,
        });
        let payload = responses_to_chat(&parsed);
        assert_eq!(payload["model"], "ultimate");
        assert_eq!(payload["messages"][0]["role"], "system");
        assert_eq!(payload["messages"][0]["content"], "be terse");
        assert_eq!(payload["messages"][1]["content"], "hi");
        assert_eq!(payload["tools"][0]["function"]["name"], "pwsh");
        assert_eq!(payload["max_tokens"], 256);
        // Qoder 的 `build_chat_body` 读 `reasoning.effort` 定档位。
        assert_eq!(payload["reasoning"]["effort"], "high");
        // 翻译结果必须能过 `build_chat_body` 的思考档位解析。
        assert_eq!(
            buddy_switch_core::modules::qoder::api::extract_requested_effort(&payload),
            Some("high".into())
        );
        // 无 `reasoning` 时不凭空插一个空对象。
        assert!(responses_to_chat(&json!({"model": "m", "input": "hi"}))
            .get("reasoning")
            .is_none());
    }

    /// 禁用过滤走**唯一判断点**的 `is_disabled_in`（大小写不敏感）。
    #[test]
    fn models_response_filters_disabled() {
        let catalog = vec![
            json!({"id": "Ultimate", "display_name": "Ultimate"}),
            json!({"id": "Qwen3.8-Max", "display_name": "Qwen3.8-Max"}),
        ];
        let mut disabled = BTreeSet::new();
        disabled.insert("ultimate".to_string());
        let response = models_response(
            &catalog,
            &disabled,
            true,
            buddy_switch_core::modules::product::Scope::QoderCn,
        );
        let ids: Vec<&str> = response["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["Qwen3.8-Max"], "被禁模型必须消失（大小写不敏感）");
    }

    #[test]
    fn meta_lookup_is_case_insensitive_with_neutral_fallback() {
        let catalog = vec![
            json!({"key": "qwen3.8-max", "display_name": "Qwen3.8-Max", "is_reasoning": true}),
        ];
        let meta = meta_for(&catalog, "QWEN3.8-MAX", true);
        assert_eq!(meta.key, "qwen3.8-max");
        assert!(meta.is_reasoning);
        // 未知名 ⇒ 中性合成（不猜 is_reasoning）。
        let unknown = meta_for(&catalog, "mystery-model", true);
        assert_eq!(unknown.key, "mystery-model");
        assert!(!unknown.is_reasoning);
    }

    #[test]
    fn allowed_tool_names_reads_both_shapes() {
        let parsed = json!({"tools": [
            {"type": "function", "function": {"name": "a"}},
            {"type": "function", "name": "b"},
        ]});
        let names = allowed_tool_names(&parsed).unwrap();
        assert!(names.contains("a") && names.contains("b"));
        assert!(allowed_tool_names(&json!({})).is_none());
    }

    /// 管理面清单：**未过滤**（禁用的仍在，但带标记）+ 来源三级原样透出。
    ///
    /// 变异：把 `admin_models_response` 改成走 [`models_response`] 的过滤 ⇒
    /// 第一条断言红（禁用行消失，用户会以为它从上游没了）。
    #[test]
    fn admin_models_response_keeps_disabled_rows_but_marks_them() {
        let catalog = super::super::CatalogView {
            models: vec![
                json!({"id": "Ultimate", "display_name": "Ultimate", "is_reasoning": true}),
                json!({"key": "glm-5.1", "display_name": "GLM-5.1"}),
            ],
            source: "cached",
            fetched_at: Some(1_700_000_000_000),
            note: Some("本次拉取失败".to_string()),
        };
        let mut disabled = BTreeSet::new();
        disabled.insert("ultimate".to_string());

        let body = admin_models_response(QoderRegion::Global, &catalog, &disabled, true);
        assert_eq!(body["region"], "global");
        assert_eq!(body["source"], "cached");
        assert_eq!(body["fetchedAt"], 1_700_000_000_000i64);
        assert_eq!(body["note"], "本次拉取失败");
        let rows = body["data"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "禁用的行**必须留着**（全量清单）");
        assert_eq!(rows[0]["id"], "Ultimate");
        assert_eq!(
            rows[0]["disabled"], true,
            "大小写不敏感（`ultimate` ↔ `Ultimate`）"
        );
        assert_eq!(rows[0]["is_reasoning"], true);
        assert_eq!(rows[1]["id"], "glm-5.1", "无 `id` 时回落 `key`");
        assert_eq!(rows[1]["disabled"], false);
    }

    /// 管理面必须带上**计费与能力事实**：峰谷价（`promotion`）、免费、思考档位。
    ///
    /// 可证伪：把 `admin_models_response` 新增的四行删掉 ⇒ 本用例四条断言全红，
    /// 界面只能显示「名称 / 上下文」，用户查价格得去官网（参考实现已展示这些）。
    #[test]
    fn admin_models_carry_price_promotion_and_thinking_efforts() {
        let catalog = super::super::CatalogView {
            models: vec![json!({
                "key": "qmodel_latest",
                "display_name": "Qwen3.7-Max",
                "price_factor": 0.5,
                "is_free": false,
                "promotion": {
                    "active": false,
                    "badge": {"zh": "错峰2折", "en": "Off-Peak 80% off"},
                    "window_start": "22:00",
                    "window_end": "08:00",
                },
                "thinking_config": {"enabled": {"efforts": {"xhigh": {}, "low": {}, "medium": {"is_default": true}}}},
            })],
            source: "live",
            fetched_at: Some(1),
            note: None,
        };
        let body = admin_models_response(QoderRegion::Cn, &catalog, &BTreeSet::new(), false);
        let row = &body["data"][0];
        assert_eq!(row["price_factor"], 0.5);
        assert_eq!(row["is_free"], false);
        assert_eq!(row["promotion"]["badge"]["zh"], "错峰2折");
        assert_eq!(row["promotion"]["window_start"], "22:00");
        // 档位按官方词表顺序，不按 JSON 键序（`xhigh` 必须排在最后）。
        assert_eq!(
            row["thinking_efforts"],
            json!(["low", "medium", "xhigh"]),
            "{row}"
        );

        // 只有 `disabled`（不支持选档位）⇒ 空数组，不编默认档。
        let bare = super::super::CatalogView {
            models: vec![json!({"key": "m", "thinking_config": {"disabled": {}}})],
            source: "live",
            fetched_at: None,
            note: None,
        };
        let body = admin_models_response(QoderRegion::Cn, &bare, &BTreeSet::new(), false);
        assert_eq!(body["data"][0]["thinking_efforts"], json!([]));
    }
}
