//! P4 `request.*` 出站整形策略：纯函数族（Magpie `request.*` 能力 → 网关执行点）。
//!
//! 设计依据：`docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md` §5.6。
//! 本模块只做**请求体整形**的纯计算 / 台账只读，不访问网络；调用方（`sources/provider.rs`）
//! 在出站前按 `ProviderRequest` 配置逐项套用。每个函数都有 on/off 可观察差异的离线单测。
//!
//! 语义对齐说明（与 Magpie 的等价 / 差异）：
//! - 布尔开关均为 `Option<bool>`：`Some(true)` 开启、`Some(false)` 关闭、`None` 沿用默认
//!   （与既有 `streamOff` 同口径）；
//! - 本模块只做**请求体形状**调整，不改写模型名、不改协议信封；错误透传在 `error.rs`；
//! - 脱敏复用 [`crate::outbound::sanitize`] 既有指纹规则，不另立一套黑名单。

use buddy_switch_core::modules::providers::{self, ProviderRequest};
use serde_json::Value;

/// `request.searches=true`：把入站内置搜索工具并入出站 `tools[]`。
///
/// 语义等价于 Magpie：OpenAI Responses 的 `web_search` / `web_search_preview` 等内置搜索
/// 工具，在出站 chat 兼容形状里需要显式声明；按 `(type, name)` 去重并入，缺省数组时新建。
/// 非开启状态（`None` / `Some(false)`）原样返回 0。
///
/// 返回实际并入的工具条数（0 = 未改动）。
pub fn apply_searches_tools(
    inbound_body: &Value,
    upstream_body: &mut Value,
    cfg: Option<&ProviderRequest>,
) -> usize {
    if !cfg.and_then(|c| c.searches).unwrap_or(false) {
        return 0;
    }
    let Some(inbound_tools) = inbound_body.get("tools").and_then(Value::as_array) else {
        return 0;
    };
    let Some(obj) = upstream_body.as_object_mut() else {
        return 0;
    };
    let entry = obj.entry("tools").or_insert_with(|| Value::Array(Vec::new()));
    let Some(upstream_tools) = entry.as_array_mut() else {
        return 0;
    };
    let mut added = 0;
    for tool in inbound_tools.iter().filter(|tool| is_search_tool(tool)) {
        let duplicated = upstream_tools.iter().any(|existing| {
            existing.get("type") == tool.get("type")
                && existing.get("name") == tool.get("name")
                || existing == tool
        });
        if !duplicated {
            upstream_tools.push(tool.clone());
            added += 1;
        }
    }
    added
}

/// 判定一个工具是否为内置搜索工具（`type` / `name` 任一命中即算）。
fn is_search_tool(tool: &Value) -> bool {
    let Some(obj) = tool.as_object() else {
        return false;
    };
    let ty = obj.get("type").and_then(Value::as_str);
    let name = obj.get("name").and_then(Value::as_str);
    let type_hit = ty.map(|t| t == "web_search" || t == "web_search_preview" || t.starts_with("web_search_"))
        .unwrap_or(false);
    let name_hit = name.map(|n| n.starts_with("web_search_")).unwrap_or(false);
    type_hit || name_hit
}

/// `request.codexAsSent=true`：原样转发入站 Responses 请求体（只换模型名）。
///
/// 语义：上游是 Codex 类后端时，`input` 序列、工具声明、指令等**无条件原样保留**，
/// 只把 `model` 替换为上游模型名；出站体不做协议降级 / 字段裁剪。
///
/// 入站不是 Responses 形状（缺 `input` 字段）或开关未开启时返回 `None`（调用方沿用常规转换路径）。
pub fn codex_as_sent_body(
    inbound_body: &Value,
    upstream_model: &str,
    cfg: Option<&ProviderRequest>,
) -> Option<Value> {
    if !cfg.and_then(|c| c.codex_as_sent).unwrap_or(false) {
        return None;
    }
    if !inbound_body.is_object() || inbound_body.get("input").is_none() {
        return None;
    }
    let mut body = inbound_body.clone();
    if let Some(obj) = body.as_object_mut() {
        obj.insert("model".to_string(), Value::String(upstream_model.to_string()));
    }
    Some(body)
}

/// `request.promptAsWritten=false`：出站前对提示类字段做既有指纹脱敏。
///
/// 注意口径：**只有 `prompt_as_written == Some(false)` 才脱敏**；`Some(true)` / `None` 表示
/// 保留原文，原样返回（默认行为零变化）。脱敏规则复用 [`crate::outbound::sanitize`]：
/// - Chat：`messages[].content` / `reasoning_content` / `tool_calls[].arguments`；
/// - Responses：`instructions`、`input[]` 消息项的文本；
/// - Messages：`system`（字符串 / 数组）、`messages[].content`。
///
/// 返回是否发生改动（false = 出站体未被改写）。本函数只做指纹剥离 / 措辞改写，不做 prompt 重写。
pub fn apply_prompt_sanitize(upstream_body: &mut Value, cfg: Option<&ProviderRequest>) -> bool {
    if !cfg.and_then(|c| c.prompt_as_written).is_some_and(|value| !value) {
        return false;
    }
    let mut changed = false;
    if let Some(messages) = upstream_body.get_mut("messages").and_then(Value::as_array_mut) {
        if crate::outbound::sanitize::sanitize_messages(messages) {
            changed = true;
        }
    }
    if let Some(Value::String(instructions)) = upstream_body.get_mut("instructions") {
        let cleaned = crate::outbound::sanitize::sanitize_text(instructions);
        if cleaned != *instructions {
            *instructions = cleaned;
            changed = true;
        }
    }
    if let Some(system) = upstream_body.get_mut("system") {
        if sanitize_system_field(system) {
            changed = true;
        }
    }
    if let Some(input) = upstream_body.get_mut("input").and_then(Value::as_array_mut) {
        for item in input.iter_mut() {
            if sanitize_input_item(item) {
                changed = true;
            }
        }
    }
    changed
}

/// 净化 Anthropic `system` 字段（字符串或数组消息项）。
fn sanitize_system_field(value: &mut Value) -> bool {
    match value {
        Value::String(text) => {
            let cleaned = crate::outbound::sanitize::sanitize_text(text);
            if cleaned == *text {
                return false;
            }
            *value = Value::String(cleaned);
            true
        }
        Value::Array(items) => {
            let mut changed = false;
            for item in items.iter_mut() {
                if let Some(content) = item.get_mut("content") {
                    if sanitize_content_text(content) {
                        changed = true;
                    }
                }
            }
            changed
        }
        _ => false,
    }
}

/// 净化一段 `content`（字符串或含 `text` part 的数组）。
fn sanitize_content_text(value: &mut Value) -> bool {
    match value {
        Value::String(text) => {
            let cleaned = crate::outbound::sanitize::sanitize_text(text);
            if cleaned == *text {
                return false;
            }
            *value = Value::String(cleaned);
            true
        }
        Value::Array(parts) => {
            let mut changed = false;
            for part in parts.iter_mut() {
                let Some(Value::String(text)) = part.get_mut("text") else {
                    continue;
                };
                let cleaned = crate::outbound::sanitize::sanitize_text(text);
                if cleaned != *text {
                    *text = cleaned;
                    changed = true;
                }
            }
            changed
        }
        _ => false,
    }
}

/// 净化 Responses `input[]` 消息项的文本（`content` 数组或裸 `text`）。
fn sanitize_input_item(item: &mut Value) -> bool {
    let Some(obj) = item.as_object_mut() else {
        return false;
    };
    let mut changed = false;
    if let Some(content) = obj.get_mut("content") {
        if sanitize_content_text(content) {
            changed = true;
        }
    }
    if let Some(Value::String(text)) = obj.get_mut("text") {
        let cleaned = crate::outbound::sanitize::sanitize_text(text);
        if cleaned != *text {
            *text = cleaned;
            changed = true;
        }
    }
    changed
}

/// `request.nativeCompaction=true`：保留入站 compaction 项（Responses 出站）。
///
/// 语义：上游是 Responses 后端时，把入站 `input` 里的 compaction / compaction_trigger 项
/// 在出站体中保留；出站缺失则按原相对顺序补回（按 `type` + `id` 去重）。
/// 非 Responses 出站、开关未开启、或入站无 `input` 数组时返回 0。
pub fn apply_native_compaction(
    inbound_body: &Value,
    upstream_body: &mut Value,
    upstream_is_responses: bool,
    cfg: Option<&ProviderRequest>,
) -> usize {
    if !upstream_is_responses || !cfg.and_then(|c| c.native_compaction).unwrap_or(false) {
        return 0;
    }
    let Some(inbound_input) = inbound_body.get("input").and_then(Value::as_array) else {
        return 0;
    };
    let Some(obj) = upstream_body.as_object_mut() else {
        return 0;
    };
    let entry = obj.entry("input").or_insert_with(|| Value::Array(Vec::new()));
    let Some(upstream_input) = entry.as_array_mut() else {
        return 0;
    };
    let mut restored = 0;
    for item in inbound_input.iter().filter(|item| is_compaction_item(item)) {
        let duplicated = upstream_input.iter().any(|existing| {
            compaction_key(existing) == compaction_key(item) && existing.get("id") == item.get("id")
        });
        if !duplicated {
            upstream_input.push(item.clone());
            restored += 1;
        }
    }
    restored
}

/// 判定是否为 compaction 项（`type` 为 `compaction` / `compaction_trigger`）。
fn is_compaction_item(item: &Value) -> bool {
    matches!(
        item.get("type").and_then(Value::as_str),
        Some("compaction") | Some("compaction_trigger")
    )
}

/// compaction 项去重键：`type`（缺省按整体值比较兜底）。
fn compaction_key(item: &Value) -> Option<&str> {
    item.get("type").and_then(Value::as_str)
}

/// `request.imageFilesOff=true`：去掉图片块的文件引用、保留内联 data URL。
///
/// 语义：出站体里带 `file_id` / `fileId` 的图片块，若同时带有内联 data URL
/// （`image_url.url` 为 `data:`，或 `inline_data` / `source` 内有 `data`），则剥离文件引用
/// 键、保留内联数据；没有内联数据时不臆造图片，原样保留。
///
/// 降级说明：本仓未实现 Files 上传流程，请求体里的图片恒为内联；本函数是防御性规范化，
/// 防止上游形状把内联图片回挂成文件引用。返回被规范化的图片块条数。
pub fn apply_image_files_off(upstream_body: &mut Value, cfg: Option<&ProviderRequest>) -> usize {
    if !cfg.and_then(|c| c.image_files_off).unwrap_or(false) {
        return 0;
    }
    let mut count = 0;
    strip_image_file_refs(upstream_body, &mut count);
    count
}

fn strip_image_file_refs(value: &mut Value, count: &mut usize) {
    match value {
        Value::Object(map) => {
            if has_inline_image_data(map) {
                let mut removed = 0;
                for key in ["file_id", "fileId"] {
                    if map.remove(key).is_some() {
                        removed += 1;
                    }
                }
                if removed > 0 {
                    *count += 1;
                }
            }
            for inner in map.values_mut() {
                strip_image_file_refs(inner, count);
            }
        }
        Value::Array(items) => {
            for inner in items.iter_mut() {
                strip_image_file_refs(inner, count);
            }
        }
        _ => {}
    }
}

/// 图片块是否带有内联数据（data URL / inline_data / source.data）。
fn has_inline_image_data(map: &serde_json::Map<String, Value>) -> bool {
    if map
        .get("image_url")
        .and_then(|v| v.get("url"))
        .and_then(Value::as_str)
        .is_some_and(|url| url.starts_with("data:"))
    {
        return true;
    }
    for key in ["inline_data", "inlineData", "source"] {
        if let Some(inner) = map.get(key) {
            if inner.get("data").and_then(Value::as_str).is_some_and(|data| !data.is_empty()) {
                return true;
            }
        }
    }
    false
}

/// `request.unredacted`：当前模型所属供应商是否关闭出站脱敏。
///
/// 模型名按 `providerId/model` 解析（与 unified 路由的 `<namespace>/<bare>` 口径一致）；
/// 取 `providers` 台账中该记录的 `request.unredacted == Some(true)`。缺省 / 找不到记录 /
/// 裸模型名（无 `/`）一律返回 `false`（仍脱敏，默认行为零变化）。
pub fn model_provider_unredacted(model: &str) -> bool {
    let Some((provider_id, _)) = model.split_once('/') else {
        return false;
    };
    let Some(runtime) = providers::runtime(provider_id) else {
        return false;
    };
    runtime
        .request
        .as_ref()
        .and_then(|request| request.unredacted)
        .unwrap_or(false)
}

/// `request.pinUpstream`：上游不可用是否钉住当前供应商（不做故障转移到其它供应商）。
///
/// 纯布尔读取；`None` / `Some(false)` 均为 `false`（默认可切换）。
pub fn pin_upstream_enabled(cfg: Option<&ProviderRequest>) -> bool {
    cfg.and_then(|c| c.pin_upstream).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use buddy_switch_core::modules::providers::ProviderRequest;

    fn cfg(apply: impl FnOnce(&mut ProviderRequest)) -> ProviderRequest {
        let mut request = ProviderRequest::default();
        apply(&mut request);
        request
    }

    #[test]
    fn searches_tools_merge_builtin_search_and_respect_off() {
        let inbound = serde_json::json!({
            "tools": [
                { "type": "web_search", "name": "web_search" },
                { "type": "web_search_preview", "name": "web_search_preview" },
                { "type": "function", "name": "do_thing" }
            ]
        });
        // 开启：两条内置搜索并入，普通 function 不动。
        let mut upstream = serde_json::json!({ "tools": [] });
        let added = apply_searches_tools(&inbound, &mut upstream, Some(&cfg(|c| c.searches = Some(true))));
        assert_eq!(added, 2);
        let tools = upstream["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 2);
        // 去重：已有同 type+name 不再重复并入。
        let mut upstream = serde_json::json!({ "tools": [{ "type": "web_search", "name": "web_search" }] });
        let added = apply_searches_tools(&inbound, &mut upstream, Some(&cfg(|c| c.searches = Some(true))));
        assert_eq!(added, 1);
        assert_eq!(upstream["tools"].as_array().unwrap().len(), 2);
        // 关闭 / 未配置：原样返回 0。
        let mut off = serde_json::json!({ "tools": [] });
        assert_eq!(apply_searches_tools(&inbound, &mut off, Some(&cfg(|c| c.searches = Some(false)))), 0);
        assert_eq!(apply_searches_tools(&inbound, &mut off, None), 0);
        assert!(off["tools"].as_array().unwrap().is_empty());
    }

    #[test]
    fn codex_as_sent_body_keeps_input_and_replaces_model() {
        let inbound = serde_json::json!({
            "model": "alias-model",
            "instructions": "do the thing",
            "input": [{ "type": "message", "role": "user", "content": "hi" }],
            "tools": [{ "type": "web_search" }]
        });
        // 开启：返回克隆体，model 替换为上游名，input / tools 原样保留。
        let out = codex_as_sent_body(&inbound, "upstream-model", Some(&cfg(|c| c.codex_as_sent = Some(true))))
            .expect("开启且为 Responses 形状应返回体");
        assert_eq!(out["model"], "upstream-model");
        assert_eq!(out["input"], inbound["input"]);
        assert_eq!(out["tools"], inbound["tools"]);
        // 关闭：None。
        assert!(codex_as_sent_body(&inbound, "upstream-model", Some(&cfg(|c| c.codex_as_sent = Some(false)))).is_none());
        assert!(codex_as_sent_body(&inbound, "upstream-model", None).is_none());
        // 非 Responses（缺 input）：None。
        let chat = serde_json::json!({ "model": "x", "messages": [] });
        assert!(codex_as_sent_body(&chat, "upstream-model", Some(&cfg(|c| c.codex_as_sent = Some(true)))).is_none());
    }

    #[test]
    fn prompt_sanitize_only_runs_when_as_written_false() {
        // 含裸数字指纹 11128（sanitize_text 改写为 11-128）。
        let mut body = serde_json::json!({
            "messages": [{ "role": "system", "content": "trace id 11128" }]
        });
        // 未配置 / Some(true)：原样保留。
        let mut untouched = body.clone();
        assert!(!apply_prompt_sanitize(&mut untouched, None));
        assert_eq!(untouched, body);
        let mut as_written = body.clone();
        assert!(!apply_prompt_sanitize(&mut as_written, Some(&cfg(|c| c.prompt_as_written = Some(true)))));
        assert_eq!(as_written, body);
        // Some(false)：脱敏生效。
        let changed = apply_prompt_sanitize(&mut body, Some(&cfg(|c| c.prompt_as_written = Some(false))));
        assert!(changed, "as_written=false 必须发生改写");
        let content = body["messages"][0]["content"].as_str().unwrap();
        assert!(content.contains("11-128"), "指纹应被改写：{content}");
        assert!(!content.contains("11128"), "裸数字指纹不应残留：{content}");
    }

    #[test]
    fn native_compaction_restores_missing_items_in_order() {
        let inbound = serde_json::json!({
            "input": [
                { "type": "message", "role": "user", "content": "hi" },
                { "type": "compaction", "id": "cmp-1", "summary": "prior context" },
                { "type": "compaction_trigger", "id": "cmp-2" }
            ]
        });
        // Responses 出站 + 开启：两条 compaction 补回，保持原相对顺序。
        let mut upstream = serde_json::json!({ "input": [{ "type": "message", "role": "user", "content": "hi" }] });
        let restored = apply_native_compaction(
            &inbound,
            &mut upstream,
            true,
            Some(&cfg(|c| c.native_compaction = Some(true))),
        );
        assert_eq!(restored, 2);
        let types: Vec<&str> = upstream["input"].as_array().unwrap().iter()
            .map(|item| item["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, ["message", "compaction", "compaction_trigger"]);
        // 非 Responses 出站：不补。
        let mut chat = serde_json::json!({ "messages": [] });
        assert_eq!(apply_native_compaction(&inbound, &mut chat, false, Some(&cfg(|c| c.native_compaction = Some(true)))), 0);
        // 关闭：不补。
        let mut upstream_off = serde_json::json!({ "input": [] });
        assert_eq!(apply_native_compaction(&inbound, &mut upstream_off, true, Some(&cfg(|c| c.native_compaction = Some(false)))), 0);
        assert!(upstream_off["input"].as_array().unwrap().is_empty());
    }

    #[test]
    fn image_files_off_strips_file_id_keeps_inline_data_url() {
        let original = serde_json::json!({
            "messages": [{
                "role": "user",
                "content": [{
                    "type": "image_url",
                    "image_url": { "url": "data:image/png;base64,iVBORw0KGgo=" },
                    "file_id": "file-123"
                }]
            }]
        });
        // 开启：剥离 file_id，保留内联 data URL。
        let mut body = original.clone();
        let processed = apply_image_files_off(&mut body, Some(&cfg(|c| c.image_files_off = Some(true))));
        assert_eq!(processed, 1);
        let part = &body["messages"][0]["content"][0];
        assert!(part.get("file_id").is_none(), "file_id 应被剥离");
        assert!(part["image_url"]["url"].as_str().unwrap().starts_with("data:"));
        // 关闭：原样保留 file_id。
        let mut untouched = original.clone();
        assert_eq!(apply_image_files_off(&mut untouched, Some(&cfg(|c| c.image_files_off = Some(false)))), 0);
        assert!(untouched["messages"][0]["content"][0].get("file_id").is_some());
    }

    #[test]
    fn model_provider_unredacted_reads_provider_request_flag() {
        let home = std::env::temp_dir().join(format!("buddy-switch-provider-request-{}", std::process::id()));
        let _guard = crate::test_env::HomeEnvGuard::set(home.clone());
        let store = home.join(".buddy-switch");
        std::fs::create_dir_all(&store).expect("创建隔离台账目录");
        let records = serde_json::json!({
            "version": 1,
            "providers": [
                { "id": "unredacted-p", "name": "unredacted", "request": { "unredacted": true } },
                { "id": "redacted-p", "name": "redacted", "request": { "unredacted": false } },
                { "id": "default-p", "name": "default" }
            ]
        });
        std::fs::write(store.join("providers.json"), serde_json::to_string(&records).unwrap())
            .expect("写隔离 providers.json");
        providers::invalidate_cache();

        assert!(model_provider_unredacted("unredacted-p/gpt-x"));
        assert!(!model_provider_unredacted("redacted-p/gpt-x"));
        assert!(!model_provider_unredacted("default-p/gpt-x"));
        // 裸模型名 / 未知供应商 ⇒ false（仍脱敏）。
        assert!(!model_provider_unredacted("gpt-x"));
        assert!(!model_provider_unredacted("missing-p/gpt-x"));
    }

    #[test]
    fn pin_upstream_enabled_reads_bool() {
        assert!(pin_upstream_enabled(Some(&cfg(|c| c.pin_upstream = Some(true)))));
        assert!(!pin_upstream_enabled(Some(&cfg(|c| c.pin_upstream = Some(false)))));
        assert!(!pin_upstream_enabled(None));
    }
}
