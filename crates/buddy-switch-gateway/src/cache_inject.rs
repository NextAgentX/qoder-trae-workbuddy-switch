//! Prompt cache 断点注入（移植 cc-switch `proxy/cache_injector.rs`）。
//!
//! 在 **Anthropic Messages 格式**的出站请求体上，按最多 4 个断点的预算自动补
//! `cache_control: {"type": "ephemeral"}`（标准 5 分钟缓存）：
//! 1. `tools` 最后一个；
//! 2. `system` 最后一个（字符串 `system` 会先转成 `[{"type":"text","text":…}]`）；
//! 3. 最后一条消息里最后一个非 `thinking` / `redacted_thinking` block；
//! 4. 长对话（≥4 条消息）里倒数第二条 `user` 消息（长 tool-result 回合的第二锚点）。
//!
//! ## 边界
//!
//! - **调用方已声明的不动**：已有 `cache_control` 的 block 原样保留（包括调用方自己的
//!   `ttl`），只补空位；已有断点 ≥4 时直接 no-op，不静默删改调用方输入，也不越权替上游校验；
//! - 只在出站协议为 Anthropic 时调用（由调用方判定）；其它协议不碰请求体；
//! - 纯函数、无 IO、无出站；仅当统一网关配置 `cache_injection = true` 时才被调用（默认关）。

use serde_json::{json, Value};

/// 在请求体关键位置注入 `cache_control` 断点（最多补足到 4 个）。
pub fn inject(body: &mut Value) {
    let existing = count_existing(body);
    let mut budget = 4_usize.saturating_sub(existing);
    if budget == 0 {
        return;
    }

    // (a) tools 末尾
    if budget > 0 {
        if let Some(tools) = body.get_mut("tools").and_then(|t| t.as_array_mut()) {
            if let Some(last) = tools.last_mut() {
                if last.get("cache_control").is_none() {
                    if let Some(object) = last.as_object_mut() {
                        object.insert("cache_control".to_string(), make_cache_control());
                    }
                    budget -= 1;
                }
            }
        }
    }

    // (b) system 末尾（字符串 system → 转数组）
    if budget > 0 {
        if let Some(text) = body
            .get("system")
            .and_then(|system| system.as_str())
            .map(str::to_string)
        {
            body["system"] = json!([{ "type": "text", "text": text }]);
        }

        if let Some(system) = body.get_mut("system").and_then(|s| s.as_array_mut()) {
            if let Some(last) = system.last_mut() {
                if last.get("cache_control").is_none() {
                    if let Some(object) = last.as_object_mut() {
                        object.insert("cache_control".to_string(), make_cache_control());
                    }
                    budget -= 1;
                }
            }
        }
    }

    // (c) 最后一条可缓存消息的最后一个非 thinking block；
    // (d) 长对话再补倒数第二条 user 消息（长 tool-result 回合的第二锚点），仍受 4 断点上限约束。
    if budget > 0 {
        if let Some(messages) = body.get_mut("messages").and_then(|m| m.as_array_mut()) {
            for message in messages.iter_mut().rev() {
                if inject_message_breakpoint(message) {
                    budget -= 1;
                    break;
                }
            }

            if budget > 0 && messages.len() >= 4 {
                let mut user_count = 0;
                for message in messages.iter_mut().rev() {
                    if message.get("role").and_then(Value::as_str) != Some("user") {
                        continue;
                    }
                    user_count += 1;
                    if user_count == 2 {
                        let _ = inject_message_breakpoint(message);
                        break;
                    }
                }
            }
        }
    }
}

fn inject_message_breakpoint(message: &mut Value) -> bool {
    let Some(content) = message.get_mut("content").and_then(Value::as_array_mut) else {
        return false;
    };
    let Some(block) = content.iter_mut().rev().find(|block| {
        !matches!(
            block.get("type").and_then(Value::as_str),
            Some("thinking" | "redacted_thinking")
        )
    }) else {
        return false;
    };
    if block.get("cache_control").is_some() {
        return false;
    }
    let Some(object) = block.as_object_mut() else {
        return false;
    };
    object.insert("cache_control".to_string(), make_cache_control());
    true
}

fn make_cache_control() -> Value {
    json!({ "type": "ephemeral" })
}

/// 统计请求体里现有的 `cache_control` 断点数（tools + system + messages content）。
pub fn count_existing(body: &Value) -> usize {
    let mut count = 0;

    if let Some(tools) = body.get("tools").and_then(|t| t.as_array()) {
        count += tools
            .iter()
            .filter(|tool| tool.get("cache_control").is_some())
            .count();
    }

    if let Some(system) = body.get("system").and_then(|system| system.as_array()) {
        count += system
            .iter()
            .filter(|block| block.get("cache_control").is_some())
            .count();
    }

    if let Some(messages) = body.get("messages").and_then(|m| m.as_array()) {
        for message in messages {
            if let Some(content) = message.get("content").and_then(|c| c.as_array()) {
                count += content
                    .iter()
                    .filter(|block| block.get("cache_control").is_some())
                    .count();
            }
        }
    }

    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn single_user_text_block_gets_cache_control() {
        let mut body = json!({
            "model": "test",
            "messages": [{"role": "user", "content": [{"type": "text", "text": "hi"}]}]
        });
        inject(&mut body);
        assert!(body["messages"][0]["content"][0]
            .get("cache_control")
            .is_some());
    }

    #[test]
    fn injects_three_breakpoints() {
        let mut body = json!({
            "model": "test",
            "tools": [{"name": "tool1"}, {"name": "tool2"}],
            "system": [{"type": "text", "text": "sys prompt"}],
            "messages": [
                {"role": "user", "content": [{"type": "text", "text": "hi"}]},
                {"role": "assistant", "content": [{"type": "text", "text": "hello"}]}
            ]
        });
        inject(&mut body);
        // tools 最后一个（标准 5 分钟，不带 ttl）
        assert!(body["tools"][1].get("cache_control").is_some());
        assert!(body["tools"][1]["cache_control"].get("ttl").is_none());
        assert!(body["tools"][0].get("cache_control").is_none());
        // system 最后一个
        assert!(body["system"][0].get("cache_control").is_some());
        // 最新一条消息的最后一个文本 block
        assert!(body["messages"][1]["content"][0]
            .get("cache_control")
            .is_some());
    }

    #[test]
    fn long_history_uses_fourth_prior_user_breakpoint() {
        let mut body = json!({
            "model": "test",
            "tools": [{"name": "tool1"}],
            "system": [{"type": "text", "text": "sys"}],
            "messages": [
                {"role": "user", "content": [{"type": "text", "text": "first"}]},
                {"role": "assistant", "content": [{"type": "text", "text": "answer"}]},
                {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "c1", "content": "result"}]},
                {"role": "assistant", "content": [{"type": "text", "text": "latest"}]}
            ]
        });
        inject(&mut body);
        assert_eq!(count_existing(&body), 4);
        // 倒数第二条 user 消息（messages[0]）获得第二个锚点
        assert!(body["messages"][0]["content"][0]
            .get("cache_control")
            .is_some());
        // 最新消息也已标记
        assert!(body["messages"][3]["content"][0]
            .get("cache_control")
            .is_some());
    }

    #[test]
    fn injects_latest_tool_result_instead_of_older_assistant() {
        let mut body = json!({
            "messages": [
                {"role": "assistant", "content": [{"type": "tool_use", "id": "call_1", "name": "Read", "input": {}}]},
                {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "call_1", "content": "done"}]}
            ]
        });
        inject(&mut body);
        assert!(body["messages"][0]["content"][0]
            .get("cache_control")
            .is_none());
        assert!(body["messages"][1]["content"][0]
            .get("cache_control")
            .is_some());
    }

    #[test]
    fn existing_breakpoints_are_preserved_and_budget_is_respected() {
        let mut body = json!({
            "model": "test",
            "tools": [
                {"name": "t1", "cache_control": {"type": "ephemeral", "ttl": "1h"}},
                {"name": "t2", "cache_control": {"type": "ephemeral", "ttl": "1h"}}
            ],
            "system": [{"type": "text", "text": "sys"}],
            "messages": [
                {"role": "assistant", "content": [{"type": "text", "text": "ok"}]}
            ]
        });
        inject(&mut body);
        // 调用方自带的 ttl 原样保留
        assert_eq!(body["tools"][0]["cache_control"]["ttl"], "1h");
        assert_eq!(body["tools"][1]["cache_control"]["ttl"], "1h");
        // 预算 4 - 2 = 2 ⇒ 补 system + messages
        assert!(body["system"][0].get("cache_control").is_some());
        assert!(body["messages"][0]["content"][0]
            .get("cache_control")
            .is_some());
    }

    #[test]
    fn over_four_existing_breakpoints_are_left_untouched() {
        let mut body = json!({
            "model": "test",
            "tools": [
                {"name": "t1", "cache_control": {"type": "ephemeral"}},
                {"name": "t2", "cache_control": {"type": "ephemeral"}}
            ],
            "system": [
                {"type": "text", "text": "s1", "cache_control": {"type": "ephemeral"}},
                {"type": "text", "text": "s2", "cache_control": {"type": "ephemeral"}}
            ],
            "messages": [{"role": "user", "content": [
                {"type": "text", "text": "m1", "cache_control": {"type": "ephemeral"}},
                {"type": "text", "text": "m2"}
            ]}]
        });
        let original = body.clone();
        inject(&mut body);
        assert_eq!(body, original);
        assert_eq!(count_existing(&body), 5);
    }

    #[test]
    fn system_string_converted_to_array() {
        let mut body = json!({
            "model": "test",
            "system": "You are a helpful assistant",
            "messages": [{"role": "user", "content": [{"type": "text", "text": "hi"}]}]
        });
        inject(&mut body);
        assert!(body["system"].is_array());
        let system = body["system"].as_array().unwrap();
        assert_eq!(system.len(), 1);
        assert_eq!(system[0]["type"], "text");
        assert_eq!(system[0]["text"], "You are a helpful assistant");
        assert!(system[0].get("cache_control").is_some());
    }

    #[test]
    fn standard_five_minute_cache_control_omits_ttl() {
        let mut body = json!({
            "model": "test",
            "tools": [{"name": "tool1"}],
            "messages": [{"role": "user", "content": [{"type": "text", "text": "hi"}]}]
        });
        inject(&mut body);
        let cache_control = &body["tools"][0]["cache_control"];
        assert_eq!(cache_control["type"], "ephemeral");
        assert!(cache_control.get("ttl").is_none() || cache_control["ttl"].is_null());
    }

    #[test]
    fn skips_thinking_blocks_in_assistant() {
        let mut body = json!({
            "model": "test",
            "messages": [
                {"role": "assistant", "content": [
                    {"type": "thinking", "thinking": "hmm"},
                    {"type": "text", "text": "result"},
                    {"type": "redacted_thinking", "data": "xxx"}
                ]}
            ]
        });
        inject(&mut body);
        assert!(body["messages"][0]["content"][1]
            .get("cache_control")
            .is_some());
        assert!(body["messages"][0]["content"][0]
            .get("cache_control")
            .is_none());
        assert!(body["messages"][0]["content"][2]
            .get("cache_control")
            .is_none());
    }

    #[test]
    fn only_thinking_content_is_not_injected() {
        let mut body = json!({
            "messages": [
                {"role": "assistant", "content": [{"type": "thinking", "thinking": "hmm"}]}
            ]
        });
        let original = body.clone();
        inject(&mut body);
        assert_eq!(body, original);
    }
}
