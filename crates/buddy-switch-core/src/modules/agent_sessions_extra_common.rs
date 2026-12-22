//! 新增多 provider 会话扫描器共享的小工具（kimi / copilot / codebuddy / pi / grokbuild / agy / dsh）。
//!
//! 与 `agent_sessions.rs` 顶层助手保持一致：纯函数、不做文件 I/O；消息归一化输出沿用
//! `{role, ts, id, turnId, blocks|content, meta:{model, tokens}}` 既有契约。

use serde_json::{json, Map, Value};

use super::{extract_plain_text, truncate_chars};

pub(crate) const TITLE_MAX_CHARS: usize = 80;
pub(crate) const SUMMARY_MAX_CHARS: usize = 160;

/// 从任意内容形态抽取纯文本（字符串 / 文本块数组 / 对象）。
pub(crate) fn content_text(value: Option<&Value>) -> String {
    value.map(extract_plain_text).unwrap_or_default()
}

/// 构造一个 text 块。
pub(crate) fn text_block(text: &str) -> Option<Value> {
    if text.trim().is_empty() {
        None
    } else {
        Some(json!({ "type": "text", "text": text }))
    }
}

/// 构造一个 thinking 块。
pub(crate) fn thinking_block(text: &str) -> Option<Value> {
    if text.trim().is_empty() {
        None
    } else {
        Some(json!({ "type": "thinking", "text": text }))
    }
}

/// 构造一个 tool_call 块。
pub(crate) fn tool_call_block(id: Option<&str>, name: Option<&str>, input: Option<&Value>) -> Value {
    json!({
        "type": "tool_call",
        "id": id.unwrap_or(""),
        "name": name.unwrap_or("unknown"),
        "input": input.cloned().unwrap_or_else(|| json!({})),
    })
}

/// 构造一个 tool_result 块。
pub(crate) fn tool_result_block(call_id: Option<&str>, text: &str, is_error: bool) -> Value {
    json!({
        "type": "tool_result",
        "callId": call_id.unwrap_or(""),
        "text": text,
        "isError": is_error,
    })
}

/// 从 `meta.model`（可能是字符串，也可能是 `{ provider, model }` 对象）解析展示用模型名。
pub(crate) fn model_from_meta(model: Option<&Value>) -> Option<String> {
    let model = model?;
    match model {
        Value::String(s) => {
            let s = s.trim();
            (!s.is_empty()).then(|| s.to_string())
        }
        Value::Object(map) => {
            let provider = map
                .get("provider")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let model = map
                .get("model")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            match (provider, model) {
                (Some(p), Some(m)) => Some(format!("{p}/{m}")),
                (None, Some(m)) => Some(m.to_string()),
                (Some(p), None) => Some(p.to_string()),
                _ => None,
            }
        }
        _ => None,
    }
}

/// token 用量对象 → 归一化 meta.tokens（未知键忽略；空对象返回 None）。
pub(crate) fn tokens_meta(usage: Option<&Value>) -> Option<Value> {
    let usage = usage.and_then(Value::as_object)?;
    let mut tokens = Map::new();
    for (source, target) in [
        ("input", "inputTokens"),
        ("inputTokens", "inputTokens"),
        ("input_tokens", "inputTokens"),
        ("inputOther", "inputTokens"),
        ("output", "outputTokens"),
        ("outputTokens", "outputTokens"),
        ("output_tokens", "outputTokens"),
        ("input_tokens", "inputTokens"),
        ("output_tokens", "outputTokens"),
        ("inputCacheRead", "cacheReadTokens"),
        ("inputCacheCreation", "cacheWriteTokens"),
        ("cache_read_input_tokens", "cacheReadTokens"),
        ("cache_creation_input_tokens", "cacheWriteTokens"),
    ] {
        if let Some(n) = usage.get(source).and_then(Value::as_u64) {
            tokens.insert(target.into(), json!(n));
        }
    }
    if tokens.is_empty() {
        None
    } else {
        Some(Value::Object(tokens))
    }
}

/// 拼装单条消息 meta：模型 + token 用量；两者皆空返回 None。
pub(crate) fn message_meta(model: Option<&str>, tokens: Option<&Value>) -> Option<Value> {
    let mut meta = Map::new();
    if let Some(model) = model.filter(|s| !s.trim().is_empty()) {
        meta.insert("model".into(), json!(model));
    }
    if let Some(tokens) = tokens {
        meta.insert("tokens".into(), tokens.clone());
    }
    if meta.is_empty() {
        None
    } else {
        Some(Value::Object(meta))
    }
}

/// 会话 meta 标题 / 摘要截断助手。
pub(crate) fn title_of(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        None
    } else {
        Some(truncate_chars(t, TITLE_MAX_CHARS))
    }
}

pub(crate) fn summary_of(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        None
    } else {
        Some(truncate_chars(t, SUMMARY_MAX_CHARS))
    }
}

/// 拒绝删除的通用 handler：返回 success=false + 说明文案（不做任何文件写操作）。
pub(crate) fn refuse_delete(why: &str) -> Result<Value, String> {
    Ok(json!({ "success": false, "error": why }))
}
