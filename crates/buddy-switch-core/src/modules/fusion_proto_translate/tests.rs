//! W5-B 测试套件：12 向请求转换、12 向响应转换、跨协议流分片拼接、错误分支、
//! 上游 golden 样本。所有断言均为真实内容断言。

use super::*;
use serde_json::{json, Value};

fn body(s: &str) -> Value {
    serde_json::from_str(s).expect("fixture must be valid JSON")
}

fn get<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = v;
    for seg in path.split('.') {
        if seg == "[]" {
            cur = cur.as_array()?.first()?;
        } else if let Ok(idx) = seg.parse::<usize>() {
            cur = cur.as_array()?.get(idx)?;
        } else {
            cur = cur.get(seg)?;
        }
    }
    Some(cur)
}

fn get_str(v: &Value, path: &str) -> Option<String> {
    get(v, path).and_then(|x| x.as_str()).map(String::from)
}

fn get_u64(v: &Value, path: &str) -> Option<u64> {
    get(v, path).and_then(|x| x.as_u64())
}

// ---------------------------------------------------------------------------
// 上游 golden：Cursor agent Responses 请求（取自 Magpie `chat_responses_body_test.go`
// 的 `cursorAgentBody`），转 Chat 后核对角色序列、推理、工具调用与输出。
// ---------------------------------------------------------------------------
const CURSOR_RESPONSES: &str = r#"
{
  "model":"MODEL","stream":false,"store":false,"user":"u1",
  "reasoning":{"effort":"high","summary":"auto"},
  "text":{"verbosity":"low"},
  "instructions":"You are Cursor's agent.",
  "input":[
    {"role":"user","content":[{"type":"input_text","text":"Add notes.md"}]},
    {"type":"reasoning","id":"rs_1","summary":[{"type":"summary_text","text":"Look first."}]},
    {"type":"function_call","id":"fc_1","call_id":"call_1","name":"Shell","arguments":"{\"command\":\"ls\"}"},
    {"type":"function_call_output","call_id":"call_1","output":"README.md"},
    {"type":"custom_tool_call","id":"ctc_1","call_id":"call_2","name":"ApplyPatch","input":"*** Begin Patch"},
    {"type":"custom_tool_call_output","call_id":"call_2","output":"Done"},
    {"type":"message","role":"assistant","content":[{"type":"output_text","text":"Added notes.md."}]},
    {"role":"user","content":[{"type":"input_text","text":"Thanks"}]}
  ],
  "tools":[
    {"type":"function","name":"Shell","description":"Run a command.","parameters":{"type":"object","properties":{"command":{"type":"string"}},"required":["command"]},"strict":false},
    {"type":"custom","name":"ApplyPatch","description":"Edit files."}
  ],
  "tool_choice":"auto"
}"#;

#[test]
fn golden_responses_to_chat_roles_and_calls() {
    let out = convert_request(
        WireFormat::OpenAiResponses,
        WireFormat::OpenAiChat,
        &body(CURSOR_RESPONSES),
    )
    .unwrap();
    let msgs = out.get("messages").unwrap().as_array().unwrap();
    let roles: Vec<&str> = msgs.iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(roles, vec!["system", "user", "assistant", "tool", "assistant", "tool", "assistant", "user"]);

    // reasoning 文本落到下一条 assistant 的 reasoning_content。
    let assistant0 = &msgs[2];
    assert_eq!(assistant0["reasoning_content"].as_str(), Some("Look first."));
    let calls = assistant0["tool_calls"].as_array().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["id"].as_str(), Some("call_1"));
    assert_eq!(calls[0]["function"]["name"].as_str(), Some("Shell"));
    assert_eq!(calls[0]["function"]["arguments"].as_str(), Some("{\"command\":\"ls\"}"));

    // tool 输出保留。
    assert_eq!(msgs[3]["tool_call_id"].as_str(), Some("call_1"));
    assert_eq!(msgs[3]["content"].as_str(), Some("README.md"));
    assert_eq!(msgs[5]["tool_call_id"].as_str(), Some("call_2"));
    assert_eq!(msgs[5]["content"].as_str(), Some("Done"));
    assert_eq!(msgs[6]["content"].as_str(), Some("Added notes.md."));

    // 工具与档位透传。
    assert_eq!(out["tools"][0]["function"]["name"].as_str(), Some("Shell"));
    assert_eq!(out["tools"][1]["type"].as_str(), Some("custom"));
    assert_eq!(out["reasoning_effort"].as_str(), Some("high"));
    assert_eq!(out["user"].as_str(), Some("u1"));
}

// ---------------------------------------------------------------------------
// 12 向请求转换
// ---------------------------------------------------------------------------

fn chat_request() -> Value {
    body(r#"
    {
      "model":"gpt-x",
      "messages":[
        {"role":"system","content":"You are helpful."},
        {"role":"user","content":[{"type":"text","text":"hi"},{"type":"image_url","image_url":{"url":"data:image/png;base64,Zm9v"}}]},
        {"role":"assistant","content":"ok","tool_calls":[{"id":"call_1","type":"function","function":{"name":"Shell","arguments":"{\"cmd\":\"ls\"}"}}]},
        {"role":"tool","tool_call_id":"call_1","content":"README.md"}
      ],
      "tools":[{"type":"function","function":{"name":"Shell","description":"Run","parameters":{"type":"object","properties":{"cmd":{"type":"string"}}}}}],
      "tool_choice":"auto",
      "max_tokens":1024,"temperature":0.7,"stop":["\n"],"reasoning_effort":"high"
    }"#)
}

#[test]
fn req_chat_to_responses() {
    let out = convert_request(WireFormat::OpenAiChat, WireFormat::OpenAiResponses, &chat_request()).unwrap();
    assert_eq!(get_str(&out, "instructions"), Some("You are helpful.".to_string()));
    let input = out["input"].as_array().unwrap();
    // user message / assistant function_call / tool output
    assert!(input.iter().any(|i| i["type"] == json!("message") && i["role"] == json!("user")));
    assert!(input.iter().any(|i| i["type"] == json!("function_call") && i["call_id"] == json!("call_1")));
    assert!(input.iter().any(|i| i["type"] == json!("function_call_output") && i["call_id"] == json!("call_1")));
    assert_eq!(get_u64(&out, "max_output_tokens"), Some(1024));
    assert_eq!(get_str(&out, "reasoning.effort"), Some("high".to_string()));
    assert_eq!(out["tools"][0]["type"].as_str(), Some("function"));
    assert_eq!(out["tools"][0]["function"]["name"].as_str(), Some("Shell"));
}

#[test]
fn req_chat_to_anthropic() {
    let out = convert_request(WireFormat::OpenAiChat, WireFormat::AnthropicMessages, &chat_request()).unwrap();
    assert_eq!(get_str(&out, "system"), Some("You are helpful.".to_string()));
    assert_eq!(get_u64(&out, "max_tokens"), Some(1024));
    assert_eq!(out["stop_sequences"][0].as_str(), Some("\n"));
    // thinking 由 high 档位开启，预算 24000。
    assert_eq!(out["thinking"]["type"].as_str(), Some("enabled"));
    assert_eq!(get_u64(&out, "thinking.budget_tokens"), Some(24000));
    let msgs = out["messages"].as_array().unwrap();
    // 工具结果被并入 user 消息的 tool_result 块。
    let tool_msg = msgs.iter().find(|m| m["content"][0]["type"] == json!("tool_result")).unwrap();
    assert_eq!(tool_msg["role"].as_str(), Some("user"));
    assert_eq!(tool_msg["content"][0]["tool_use_id"].as_str(), Some("call_1"));
    // assistant 的 tool_use 块。
    let assistant = msgs.iter().find(|m| m["role"].as_str() == Some("assistant")).unwrap();
    assert!(assistant["content"].as_array().unwrap().iter().any(|b| b["type"] == json!("tool_use")));
    assert_eq!(out["tools"][0]["name"].as_str(), Some("Shell"));
    assert!(out["tools"][0].get("input_schema").is_some());
}

#[test]
fn req_chat_to_gemini() {
    let out = convert_request(WireFormat::OpenAiChat, WireFormat::GeminiGenerate, &chat_request()).unwrap();
    assert_eq!(get_str(&out, "systemInstruction.parts.0.text"), Some("You are helpful.".to_string()));
    assert_eq!(get_u64(&out, "generationConfig.maxOutputTokens"), Some(1024));
    assert_eq!(get_str(&out, "generationConfig.thinkingConfig.thinkingLevel"), Some("high".to_string()));
    assert_eq!(out["toolConfig"]["functionCallingConfig"]["mode"].as_str(), Some("AUTO"));
    let decl = &out["tools"][0]["functionDeclarations"][0];
    assert_eq!(decl["name"].as_str(), Some("Shell"));
    assert!(decl.get("parameters").is_some());
    // 多模态 data URL 还原为 inlineData。
    let contents = out["contents"].as_array().unwrap();
    let user = contents.iter().find(|c| c["role"] == json!("user")).unwrap();
    assert!(user["parts"].as_array().unwrap().iter().any(|p| p.get("inlineData").is_some()));
}

fn responses_request() -> Value {
    body(r#"
    {
      "model":"resp-x",
      "instructions":"Be terse.",
      "input":[
        {"type":"message","role":"user","content":[{"type":"input_text","text":"question"}]},
        {"type":"reasoning","summary":[{"type":"summary_text","text":"considering"}]},
        {"type":"function_call","call_id":"call_9","name":"Search","arguments":"{\"q\":\"x\"}"},
        {"type":"function_call_output","call_id":"call_9","output":"result"}
      ],
      "tools":[{"type":"function","function":{"name":"Search","description":"Search","parameters":{"type":"object"}}}],
      "tool_choice":{"type":"function","function":{"name":"Search"}},
      "max_output_tokens":512,
      "reasoning":{"effort":"medium"}
    }"#)
}

#[test]
fn req_responses_to_chat() {
    let out = convert_request(WireFormat::OpenAiResponses, WireFormat::OpenAiChat, &responses_request()).unwrap();
    assert_eq!(get_str(&out, "messages.0.content"), Some("Be terse.".to_string()));
    let msgs = out["messages"].as_array().unwrap();
    assert!(msgs.iter().any(|m| m["tool_calls"].as_array().map(|c| c.len() == 1).unwrap_or(false)));
    assert!(msgs.iter().any(|m| m["role"] == json!("tool")));
    assert_eq!(get_u64(&out, "max_completion_tokens"), Some(512));
    assert_eq!(get_str(&out, "reasoning_effort"), Some("medium".to_string()));
    // 指定工具选择转为嵌套 function。
    assert_eq!(out["tool_choice"]["type"].as_str(), Some("function"));
    assert_eq!(out["tool_choice"]["function"]["name"].as_str(), Some("Search"));
}

#[test]
fn req_responses_to_anthropic() {
    let out = convert_request(WireFormat::OpenAiResponses, WireFormat::AnthropicMessages, &responses_request()).unwrap();
    assert_eq!(get_str(&out, "system"), Some("Be terse.".to_string()));
    assert_eq!(get_u64(&out, "max_tokens"), Some(512));
    assert_eq!(out["tool_choice"]["type"].as_str(), Some("tool"));
    assert_eq!(out["tool_choice"]["name"].as_str(), Some("Search"));
    let msgs = out["messages"].as_array().unwrap();
    assert!(msgs.iter().any(|m| m["role"] == json!("user") && m["content"][0]["type"] == json!("tool_result")));
}

#[test]
fn req_responses_to_gemini() {
    let out = convert_request(WireFormat::OpenAiResponses, WireFormat::GeminiGenerate, &responses_request()).unwrap();
    assert_eq!(get_str(&out, "systemInstruction.parts.0.text"), Some("Be terse.".to_string()));
    assert_eq!(get_u64(&out, "generationConfig.maxOutputTokens"), Some(512));
    assert_eq!(get_str(&out, "generationConfig.thinkingConfig.thinkingLevel"), Some("medium".to_string()));
    assert_eq!(out["tools"][0]["functionDeclarations"][0]["name"].as_str(), Some("Search"));
}

fn anthropic_request() -> Value {
    body(r#"
    {
      "model":"claude-x",
      "system":"You are an assistant.",
      "max_tokens":2048,
      "temperature":0.2,
      "stop_sequences":["END"],
      "thinking":{"type":"enabled","budget_tokens":10000},
      "messages":[
        {"role":"user","content":[{"type":"text","text":"hello"},{"type":"image","source":{"type":"base64","media_type":"image/jpeg","data":"aGVsbG8"}}]},
        {"role":"assistant","content":[{"type":"thinking","thinking":"hmm"},{"type":"tool_use","id":"call_a","name":"Calc","input":{"expr":"1+1"}}]},
        {"role":"user","content":[{"type":"tool_result","tool_use_id":"call_a","content":"2"}]}
      ],
      "tools":[{"name":"Calc","description":"Calculate","input_schema":{"type":"object"}}],
      "tool_choice":{"type":"any"}
    }"#)
}

#[test]
fn req_anthropic_to_chat() {
    let out = convert_request(WireFormat::AnthropicMessages, WireFormat::OpenAiChat, &anthropic_request()).unwrap();
    assert_eq!(get_str(&out, "messages.0.content"), Some("You are an assistant.".to_string()));
    let msgs = out["messages"].as_array().unwrap();
    let assistant = msgs.iter().find(|m| m["role"] == json!("assistant")).unwrap();
    assert_eq!(assistant["reasoning_content"].as_str(), Some("hmm"));
    let calls = assistant["tool_calls"].as_array().unwrap();
    assert_eq!(calls[0]["id"].as_str(), Some("call_a"));
    assert_eq!(calls[0]["function"]["name"].as_str(), Some("Calc"));
    assert_eq!(calls[0]["function"]["arguments"].as_str(), Some("{\"expr\":\"1+1\"}"));
    let tool = msgs.iter().find(|m| m["role"] == json!("tool")).unwrap();
    assert_eq!(tool["tool_call_id"].as_str(), Some("call_a"));
    assert_eq!(get_u64(&out, "max_completion_tokens"), Some(2048));
    assert_eq!(get_str(&out, "reasoning_effort"), Some("medium".to_string()));
}

#[test]
fn req_anthropic_to_responses() {
    let out = convert_request(WireFormat::AnthropicMessages, WireFormat::OpenAiResponses, &anthropic_request()).unwrap();
    assert_eq!(get_str(&out, "instructions"), Some("You are an assistant.".to_string()));
    assert_eq!(get_u64(&out, "max_output_tokens"), Some(2048));
    let input = out["input"].as_array().unwrap();
    assert!(input.iter().any(|i| i["type"] == json!("function_call") && i["call_id"] == json!("call_a")));
    assert!(input.iter().any(|i| i["type"] == json!("function_call_output") && i["call_id"] == json!("call_a")));
}

#[test]
fn req_anthropic_to_gemini() {
    let out = convert_request(WireFormat::AnthropicMessages, WireFormat::GeminiGenerate, &anthropic_request()).unwrap();
    assert_eq!(get_str(&out, "systemInstruction.parts.0.text"), Some("You are an assistant.".to_string()));
    assert_eq!(get_u64(&out, "generationConfig.maxOutputTokens"), Some(2048));
    let contents = out["contents"].as_array().unwrap();
    // assistant tool_use → functionCall；tool_result → functionResponse。
    assert!(contents.iter().any(|c| c["parts"].as_array().unwrap().iter().any(|p| p.get("functionCall").is_some())));
    assert!(contents.iter().any(|c| c["parts"].as_array().unwrap().iter().any(|p| p.get("functionResponse").is_some())));
}

fn gemini_request() -> Value {
    body(r#"
    {
      "model":"gemini-x",
      "systemInstruction":{"parts":[{"text":"System says."}]},
      "contents":[
        {"role":"user","parts":[{"text":"hi"},{"inlineData":{"data":"aW1hZ2U=","mimeType":"image/png"}}]},
        {"role":"model","parts":[{"functionCall":{"name":"Lookup","args":{"id":"7"},"id":"call_g"}}]},
        {"role":"user","parts":[{"functionResponse":{"name":"Lookup","id":"call_g","response":{"output":"found"}}}]}
      ],
      "tools":[{"functionDeclarations":[{"name":"Lookup","description":"Look up","parameters":{"type":"object"}}]}],
      "toolConfig":{"functionCallingConfig":{"mode":"ANY"}},
      "generationConfig":{"maxOutputTokens":777,"temperature":0.3,"thinkingConfig":{"thinkingLevel":"low"}}
    }"#)
}

#[test]
fn req_gemini_to_chat() {
    let out = convert_request(WireFormat::GeminiGenerate, WireFormat::OpenAiChat, &gemini_request()).unwrap();
    assert_eq!(get_str(&out, "messages.0.content"), Some("System says.".to_string()));
    let msgs = out["messages"].as_array().unwrap();
    let assistant = msgs.iter().find(|m| m["role"] == json!("assistant")).unwrap();
    let calls = assistant["tool_calls"].as_array().unwrap();
    assert_eq!(calls[0]["function"]["name"].as_str(), Some("Lookup"));
    assert_eq!(calls[0]["id"].as_str(), Some("call_g"));
    let tool = msgs.iter().find(|m| m["role"] == json!("tool")).unwrap();
    assert_eq!(tool["tool_call_id"].as_str(), Some("call_g"));
    assert_eq!(get_u64(&out, "max_completion_tokens"), Some(777));
    assert_eq!(get_str(&out, "reasoning_effort"), Some("low".to_string()));
}

#[test]
fn req_gemini_to_responses() {
    let out = convert_request(WireFormat::GeminiGenerate, WireFormat::OpenAiResponses, &gemini_request()).unwrap();
    assert_eq!(get_str(&out, "instructions"), Some("System says.".to_string()));
    let input = out["input"].as_array().unwrap();
    assert!(input.iter().any(|i| i["type"] == json!("function_call")));
    assert!(input.iter().any(|i| i["type"] == json!("function_call_output")));
    assert_eq!(get_u64(&out, "max_output_tokens"), Some(777));
}

#[test]
fn req_gemini_to_anthropic() {
    let out = convert_request(WireFormat::GeminiGenerate, WireFormat::AnthropicMessages, &gemini_request()).unwrap();
    assert_eq!(get_str(&out, "system"), Some("System says.".to_string()));
    assert_eq!(get_u64(&out, "max_tokens"), Some(777));
    let msgs = out["messages"].as_array().unwrap();
    assert!(msgs.iter().any(|m| m["content"][0]["type"] == json!("tool_result")));
    assert!(msgs.iter().any(|m| m["content"].as_array().unwrap().iter().any(|b| b["type"] == json!("tool_use"))));
}

// ---------------------------------------------------------------------------
// 12 向响应转换
// ---------------------------------------------------------------------------

fn chat_response() -> Value {
    body(r#"
    {"id":"chat-1","model":"gpt-x",
      "choices":[{"index":0,"message":{"content":"Hello there","reasoning_content":"thinking hard",
        "tool_calls":[{"id":"call_1","type":"function","function":{"name":"Shell","arguments":"{\"cmd\":\"ls\"}"}}]},
        "finish_reason":"tool_calls"}],
      "usage":{"prompt_tokens":10,"completion_tokens":5,"total_tokens":15,
        "prompt_tokens_details":{"cached_tokens":2},"completion_tokens_details":{"reasoning_tokens":1}}}"#)
}

#[test]
fn resp_chat_to_anthropic() {
    let out = convert_response(WireFormat::OpenAiChat, WireFormat::AnthropicMessages, &chat_response()).unwrap();
    let blocks = out["content"].as_array().unwrap();
    assert!(blocks.iter().any(|b| b["type"] == json!("thinking") && b["thinking"] == json!("thinking hard")));
    assert!(blocks.iter().any(|b| b["type"] == json!("tool_use") && b["id"] == json!("call_1")));
    assert!(blocks.iter().any(|b| b["type"] == json!("text") && b["text"] == json!("Hello there")));
    assert_eq!(out["stop_reason"].as_str(), Some("tool_use"));
    assert_eq!(get_u64(&out, "usage.input_tokens"), Some(10));
    assert_eq!(get_u64(&out, "usage.output_tokens"), Some(5));
    assert_eq!(get_u64(&out, "usage.cache_read_input_tokens"), Some(2));
}

#[test]
fn resp_chat_to_responses() {
    let out = convert_response(WireFormat::OpenAiChat, WireFormat::OpenAiResponses, &chat_response()).unwrap();
    let output = out["output"].as_array().unwrap();
    assert!(output.iter().any(|i| i["type"] == json!("reasoning")));
    assert!(output.iter().any(|i| i["type"] == json!("function_call") && i["call_id"] == json!("call_1")));
    assert!(output.iter().any(|i| i["type"] == json!("message")));
    assert_eq!(get_u64(&out, "usage.input_tokens"), Some(10));
    assert_eq!(get_u64(&out, "usage.output_tokens"), Some(5));
    assert_eq!(get_u64(&out, "usage.input_tokens_details.cached_tokens"), Some(2));
    assert_eq!(get_u64(&out, "usage.output_tokens_details.reasoning_tokens"), Some(1));
}

#[test]
fn resp_chat_to_gemini() {
    let out = convert_response(WireFormat::OpenAiChat, WireFormat::GeminiGenerate, &chat_response()).unwrap();
    let parts = &out["candidates"][0]["content"]["parts"];
    assert!(parts.as_array().unwrap().iter().any(|p| p.get("functionCall").is_some()));
    assert!(parts.as_array().unwrap().iter().any(|p| p.get("text").is_some()));
    assert_eq!(out["candidates"][0]["finishReason"].as_str(), Some("OTHER"));
    assert_eq!(get_u64(&out, "usageMetadata.promptTokenCount"), Some(10));
    assert_eq!(get_u64(&out, "usageMetadata.candidatesTokenCount"), Some(5));
    assert_eq!(get_u64(&out, "usageMetadata.cachedContentTokenCount"), Some(2));
}

fn responses_response() -> Value {
    body(r#"
    {"id":"resp-1","model":"resp-x","status":"completed",
      "output":[
        {"type":"reasoning","summary":[{"type":"summary_text","text":"deduce"}]},
        {"type":"function_call","call_id":"call_9","name":"Search","arguments":"{\"q\":\"x\"}"},
        {"type":"message","role":"assistant","content":[{"type":"output_text","text":"answer"}]}
      ],
      "usage":{"input_tokens":20,"output_tokens":8,"total_tokens":28,
        "input_tokens_details":{"cached_tokens":3},"output_tokens_details":{"reasoning_tokens":2}}}"#)
}

#[test]
fn resp_responses_to_chat() {
    let out = convert_response(WireFormat::OpenAiResponses, WireFormat::OpenAiChat, &responses_response()).unwrap();
    let msg = &out["choices"][0]["message"];
    assert_eq!(msg["content"].as_str(), Some("answer"));
    assert_eq!(msg["reasoning_content"].as_str(), Some("deduce"));
    let calls = msg["tool_calls"].as_array().unwrap();
    assert_eq!(calls[0]["id"].as_str(), Some("call_9"));
    assert_eq!(calls[0]["function"]["name"].as_str(), Some("Search"));
    assert_eq!(get_u64(&out, "usage.prompt_tokens"), Some(20));
    assert_eq!(get_u64(&out, "usage.completion_tokens"), Some(8));
    assert_eq!(get_u64(&out, "usage.prompt_tokens_details.cached_tokens"), Some(3));
}

#[test]
fn resp_responses_to_anthropic() {
    let out = convert_response(WireFormat::OpenAiResponses, WireFormat::AnthropicMessages, &responses_response()).unwrap();
    let blocks = out["content"].as_array().unwrap();
    assert!(blocks.iter().any(|b| b["type"] == json!("thinking")));
    assert!(blocks.iter().any(|b| b["type"] == json!("tool_use") && b["id"] == json!("call_9")));
    assert!(blocks.iter().any(|b| b["type"] == json!("text") && b["text"] == json!("answer")));
    assert_eq!(get_u64(&out, "usage.input_tokens"), Some(20));
}

#[test]
fn resp_responses_to_gemini() {
    let out = convert_response(WireFormat::OpenAiResponses, WireFormat::GeminiGenerate, &responses_response()).unwrap();
    let parts = out["candidates"][0]["content"]["parts"].as_array().unwrap();
    assert!(parts.iter().any(|p| p.get("functionCall").is_some()));
    assert!(parts.iter().any(|p| p.get("text").is_some()));
    assert_eq!(get_u64(&out, "usageMetadata.promptTokenCount"), Some(20));
}

fn anthropic_response() -> Value {
    body(r#"
    {"id":"msg-1","model":"claude-x","type":"message",
      "content":[
        {"type":"thinking","thinking":"considering","signature":"sig-1"},
        {"type":"tool_use","id":"call_a","name":"Calc","input":{"expr":"1+1"}},
        {"type":"text","text":"done"}
      ],
      "stop_reason":"end_turn","stop_sequence":null,
      "usage":{"input_tokens":30,"output_tokens":12,"cache_read_input_tokens":4,"cache_creation_input_tokens":1}}"#)
}

#[test]
fn resp_anthropic_to_chat() {
    let out = convert_response(WireFormat::AnthropicMessages, WireFormat::OpenAiChat, &anthropic_response()).unwrap();
    let msg = &out["choices"][0]["message"];
    assert_eq!(msg["content"].as_str(), Some("done"));
    assert_eq!(msg["reasoning_content"].as_str(), Some("considering"));
    let calls = msg["tool_calls"].as_array().unwrap();
    assert_eq!(calls[0]["id"].as_str(), Some("call_a"));
    assert_eq!(calls[0]["function"]["name"].as_str(), Some("Calc"));
    assert_eq!(out["choices"][0]["finish_reason"].as_str(), Some("stop"));
    assert_eq!(get_u64(&out, "usage.prompt_tokens"), Some(30));
    assert_eq!(get_u64(&out, "usage.completion_tokens"), Some(12));
    assert_eq!(get_u64(&out, "usage.prompt_tokens_details.cached_tokens"), Some(4));
}

#[test]
fn resp_anthropic_to_responses() {
    let out = convert_response(WireFormat::AnthropicMessages, WireFormat::OpenAiResponses, &anthropic_response()).unwrap();
    let output = out["output"].as_array().unwrap();
    assert!(output.iter().any(|i| i["type"] == json!("reasoning")));
    assert!(output.iter().any(|i| i["type"] == json!("function_call")));
    assert_eq!(out["status"].as_str(), Some("completed"));
    assert_eq!(get_u64(&out, "usage.input_tokens"), Some(30));
}

#[test]
fn resp_anthropic_to_gemini() {
    let out = convert_response(WireFormat::AnthropicMessages, WireFormat::GeminiGenerate, &anthropic_response()).unwrap();
    let parts = out["candidates"][0]["content"]["parts"].as_array().unwrap();
    assert!(parts.iter().any(|p| p.get("functionCall").is_some()));
    assert_eq!(out["candidates"][0]["finishReason"].as_str(), Some("STOP"));
    assert_eq!(get_u64(&out, "usageMetadata.promptTokenCount"), Some(30));
}

fn gemini_response() -> Value {
    body(r#"
    {"candidates":[{"index":0,"content":{"role":"model","parts":[
        {"text":"gemini answer"},
        {"functionCall":{"name":"Lookup","args":{"id":"7"},"id":"call_g"}}
      ]},"finishReason":"MAX_TOKENS"}],
      "usageMetadata":{"promptTokenCount":40,"candidatesTokenCount":9,"cachedContentTokenCount":5,"thoughtTokenCount":2}}"#)
}

#[test]
fn resp_gemini_to_chat() {
    let out = convert_response(WireFormat::GeminiGenerate, WireFormat::OpenAiChat, &gemini_response()).unwrap();
    let msg = &out["choices"][0]["message"];
    assert_eq!(msg["content"].as_str(), Some("gemini answer"));
    let calls = msg["tool_calls"].as_array().unwrap();
    assert_eq!(calls[0]["function"]["name"].as_str(), Some("Lookup"));
    assert_eq!(out["choices"][0]["finish_reason"].as_str(), Some("length"));
    assert_eq!(get_u64(&out, "usage.prompt_tokens"), Some(40));
    assert_eq!(get_u64(&out, "usage.completion_tokens"), Some(9));
    assert_eq!(get_u64(&out, "usage.prompt_tokens_details.cached_tokens"), Some(5));
}

#[test]
fn resp_gemini_to_responses() {
    let out = convert_response(WireFormat::GeminiGenerate, WireFormat::OpenAiResponses, &gemini_response()).unwrap();
    let output = out["output"].as_array().unwrap();
    assert!(output.iter().any(|i| i["type"] == json!("message")));
    assert!(output.iter().any(|i| i["type"] == json!("function_call")));
    assert_eq!(out["status"].as_str(), Some("incomplete"));
    assert_eq!(out["incomplete_details"]["reason"].as_str(), Some("max_output_tokens"));
}

#[test]
fn resp_gemini_to_anthropic() {
    let out = convert_response(WireFormat::GeminiGenerate, WireFormat::AnthropicMessages, &gemini_response()).unwrap();
    let blocks = out["content"].as_array().unwrap();
    assert!(blocks.iter().any(|b| b["type"] == json!("tool_use")));
    assert_eq!(out["stop_reason"].as_str(), Some("max_tokens"));
    assert_eq!(get_u64(&out, "usage.input_tokens"), Some(40));
}

// ---------------------------------------------------------------------------
// 跨协议流转换（≥8 条路径，工具 arguments 拆 3 片拼接等价）
// ---------------------------------------------------------------------------

fn push_all(t: &mut StreamTranslator, events: &[(Option<&str>, Value)]) -> Vec<StreamOutEvent> {
    let mut out = Vec::new();
    for (name, data) in events {
        out.extend(t.push_event(*name, &serde_json::to_string(data).unwrap()).unwrap());
    }
    out.extend(t.finish().unwrap());
    out
}

fn chat_delta(delta: Value) -> Value {
    json!({"choices":[{"index":0,"delta":delta}]})
}

fn chat_tool(id: Option<&str>, name: Option<&str>, args: &str) -> Value {
    let mut fun = serde_json::Map::new();
    if let Some(n) = name {
        fun.insert("name".to_string(), json!(n));
    }
    fun.insert("arguments".to_string(), json!(args));
    let mut call = serde_json::Map::new();
    call.insert("index".to_string(), json!(0));
    if let Some(i) = id {
        call.insert("id".to_string(), json!(i));
    }
    call.insert("type".to_string(), json!("function"));
    call.insert("function".to_string(), Value::Object(fun));
    json!({"choices":[{"index":0,"delta":{"tool_calls":[Value::Object(call)]}}]})
}

#[test]
fn stream_chat_to_anthropic_reassembles_args() {
    let a: &str = r#"{"a":"#;
    let b: &str = r#""x"}"#;
    let mut t = StreamTranslator::new(WireFormat::OpenAiChat, WireFormat::AnthropicMessages);
    let events = [
        (None, chat_delta(json!({"content":" part one "}))),
        (None, chat_tool(Some("c1"), Some("Shell"), a)),
        (None, chat_tool(None, None, b)),
        (None, json!({"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]})),
    ];
    let out = push_all(&mut t, &events);
    let names: Vec<&str> = out.iter().filter_map(|e| e.event.as_deref()).collect();
    assert!(names.contains(&"message_start"));
    assert!(names.contains(&"content_block_start"));
    assert!(names.contains(&"content_block_delta"));
    assert!(names.contains(&"message_delta"));
    assert!(names.contains(&"message_stop"));
    // 三段 arguments 拼接成完整 JSON。
    let joined: String = out
        .iter()
        .filter_map(|e| serde_json::from_str::<Value>(&e.data).ok())
        .filter_map(|d| d.get("delta").and_then(|x| x.get("partial_json")).and_then(|x| x.as_str()).map(str::to_string))
        .collect();
    assert_eq!(joined, "{\"a\":\"x\"}");
    let last_delta = out.iter().find(|e| e.event.as_deref() == Some("message_delta")).unwrap();
    let d: Value = serde_json::from_str(&last_delta.data).unwrap();
    assert_eq!(d["stop_reason"].as_str(), Some("tool_use"));
}

#[test]
fn stream_chat_to_responses_reassembles_args() {
    let q: &str = r#"{"q":"#;
    let w: &str = r#""w"}"#;
    let mut t = StreamTranslator::new(WireFormat::OpenAiChat, WireFormat::OpenAiResponses);
    let events = [
        (None, chat_delta(json!({"content":"hi"}))),
        (None, chat_tool(Some("c2"), Some("Search"), q)),
        (None, chat_tool(None, None, w)),
    ];
    let out = push_all(&mut t, &events);
    let names: Vec<&str> = out.iter().filter_map(|e| e.event.as_deref()).collect();
    assert!(names.contains(&"response.created"));
    assert!(names.contains(&"response.output_item.added"));
    assert!(names.contains(&"response.function_call_arguments.delta"));
    assert!(names.contains(&"response.output_item.done"));
    assert!(names.contains(&"response.completed"));
    let joined: String = out
        .iter()
        .filter_map(|e| serde_json::from_str::<Value>(&e.data).ok())
        .filter_map(|d| d.get("delta").and_then(|x| x.as_str()).map(str::to_string))
        .collect();
    assert!(joined.contains("\"q\":\"w\""));
}

#[test]
fn stream_chat_to_gemini_collects_call() {
    let n: &str = r#"{"n": "#;
    let one: &str = r#"1}"#;
    let mut t = StreamTranslator::new(WireFormat::OpenAiChat, WireFormat::GeminiGenerate);
    let events = [
        (None, chat_delta(json!({"content":"text"}))),
        (None, chat_tool(Some("c3"), Some("F"), n)),
        (None, chat_tool(None, None, one)),
    ];
    let out = push_all(&mut t, &events);
    let last = out.last().unwrap();
    let d: Value = serde_json::from_str(&last.data).unwrap();
    let parts = &d["candidates"][0]["content"]["parts"];
    assert!(parts.as_array().unwrap().iter().any(|p| p.get("functionCall").is_some()));
    let call = parts.as_array().unwrap().iter().find_map(|p| p.get("functionCall")).unwrap();
    assert_eq!(call["args"], json!({"n": 1}));
}

#[test]
fn stream_anthropic_to_chat() {
    let fx: &str = r#"{"x":"#;
    let two: &str = r#"2}"#;
    let mut t = StreamTranslator::new(WireFormat::AnthropicMessages, WireFormat::OpenAiChat);
    let events = [
        (Some("message_start"), json!({"message":{"id":"m1","model":"claude"}})),
        (Some("content_block_start"), json!({"content_block":{"type":"text","text":""}})),
        (Some("content_block_delta"), json!({"delta":{"type":"text_delta","text":"hello"}})),
        (Some("content_block_start"), json!({"content_block":{"type":"tool_use","id":"c4","name":"Calc","input":{}}})),
        (Some("content_block_delta"), json!({"delta":{"type":"input_json_delta","partial_json":fx}})),
        (Some("content_block_delta"), json!({"delta":{"type":"input_json_delta","partial_json":two}})),
        (Some("content_block_stop"), json!({})),
        (Some("message_delta"), json!({"stop_reason":"tool_use","usage":{"output_tokens":7}})),
        (Some("message_stop"), json!({})),
    ];
    let out = push_all(&mut t, &events);
    let chunks: Vec<&str> = out.iter().filter_map(|e| e.event.as_deref()).collect();
    assert!(chunks.iter().all(|&c| c == "chat.completion.chunk" || c.is_empty()));
    let last = out.last().unwrap();
    assert_eq!(last.data, "[DONE]");
    let joined: String = out
        .iter()
        .filter_map(|e| serde_json::from_str::<Value>(&e.data).ok())
        .filter_map(|d| d["choices"][0]["delta"].get("tool_calls").and_then(|c| c.as_array()).and_then(|a| a.first()).and_then(|c| c.get("function")).and_then(|f| f.get("arguments")).and_then(|x| x.as_str()).map(str::to_string))
        .collect();
    assert_eq!(joined, "{\"x\":2}");
}

#[test]
fn stream_anthropic_to_responses() {
    let mut t = StreamTranslator::new(WireFormat::AnthropicMessages, WireFormat::OpenAiResponses);
    let events = [
        (Some("message_start"), json!({"message":{"id":"m2","model":"c"}})),
        (Some("content_block_delta"), json!({"delta":{"type":"text_delta","text":"hi"}})),
        (Some("message_delta"), json!({"stop_reason":"end_turn"})),
        (Some("message_stop"), json!({})),
    ];
    let out = push_all(&mut t, &events);
    let names: Vec<&str> = out.iter().filter_map(|e| e.event.as_deref()).collect();
    assert!(names.contains(&"response.created"));
    assert!(names.contains(&"response.completed"));
}

#[test]
fn stream_responses_to_chat() {
    let k: &str = r#"{"k":"#;
    let v: &str = r#""v"}"#;
    let mut t = StreamTranslator::new(WireFormat::OpenAiResponses, WireFormat::OpenAiChat);
    let events = [
        (Some("response.created"), json!({"response":{"id":"r1","model":"resp"}})),
        (Some("response.output_text.delta"), json!({"delta":"pong"})),
        (Some("response.output_item.added"), json!({"item":{"type":"function_call","call_id":"c5","name":"Do","arguments":""}})),
        (Some("response.function_call_arguments.delta"), json!({"item_id":"c5","delta":k})),
        (Some("response.function_call_arguments.delta"), json!({"item_id":"c5","delta":v})),
        (Some("response.output_item.done"), json!({"item":{"type":"function_call","call_id":"c5","name":"Do","arguments":r#"{"k":"v"}"#}})),
        (Some("response.completed"), json!({"response":{"status":"completed","usage":{"input_tokens":3,"output_tokens":2}}})),
    ];
    let out = push_all(&mut t, &events);
    let has_done = out.iter().any(|e| e.data == "[DONE]");
    assert!(has_done);
    let joined: String = out
        .iter()
        .filter_map(|e| serde_json::from_str::<Value>(&e.data).ok())
        .filter_map(|d| d["choices"][0]["delta"].get("tool_calls").and_then(|c| c.as_array()).and_then(|a| a.first()).and_then(|c| c.get("function")).and_then(|f| f.get("arguments")).and_then(|x| x.as_str()).map(str::to_string))
        .collect();
    assert_eq!(joined, "{\"k\":\"v\"}");
}

#[test]
fn stream_gemini_to_chat() {
    let mut t = StreamTranslator::new(WireFormat::GeminiGenerate, WireFormat::OpenAiChat);
    let events = [(
        Some("generateContent"),
        json!({"candidates":[{"content":{"parts":[{"text":"hi"},{"functionCall":{"name":"L","args":{"id":"1"},"id":"c6"}}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":5}}),
    )];
    let out = push_all(&mut t, &events);
    assert!(out.iter().any(|e| e.data == "[DONE]"));
    let has_content = out.iter().any(|e| e.data.contains("\"content\":\"hi\""));
    assert!(has_content);
}

#[test]
fn stream_gemini_to_anthropic() {
    let mut t = StreamTranslator::new(WireFormat::GeminiGenerate, WireFormat::AnthropicMessages);
    let events = [(
        Some("generateContent"),
        json!({"candidates":[{"content":{"parts":[{"text":"resp"}]},"finishReason":"MAX_TOKENS"}]}),
    )];
    let out = push_all(&mut t, &events);
    let names: Vec<&str> = out.iter().filter_map(|e| e.event.as_deref()).collect();
    assert!(names.contains(&"message_start"));
    assert!(names.contains(&"message_delta"));
    let stop = out.iter().find_map(|e| {
        let d: Value = serde_json::from_str(&e.data).ok()?;
        d.get("stop_reason").and_then(|x| x.as_str()).map(str::to_string)
    });
    assert_eq!(stop.as_deref(), Some("max_tokens"));
}

#[test]
fn stream_responses_to_anthropic() {
    let mut t = StreamTranslator::new(WireFormat::OpenAiResponses, WireFormat::AnthropicMessages);
    let events = [
        (Some("response.created"), json!({"response":{"id":"r2"}})),
        (Some("response.output_text.delta"), json!({"delta":"text"})),
        (Some("response.completed"), json!({"response":{"status":"completed"}})),
    ];
    let out = push_all(&mut t, &events);
    let names: Vec<&str> = out.iter().filter_map(|e| e.event.as_deref()).collect();
    assert!(names.contains(&"message_stop"));
}

// 错误分支
// ---------------------------------------------------------------------------

#[test]
fn error_non_object_request() {
    let body = json!([1, 2, 3]);
    assert!(convert_request(WireFormat::OpenAiChat, WireFormat::AnthropicMessages, &body).is_err());
    assert!(convert_response(WireFormat::GeminiGenerate, WireFormat::OpenAiChat, &body).is_err());
}

#[test]
fn error_bad_stream_json() {
    let mut t = StreamTranslator::new(WireFormat::OpenAiChat, WireFormat::OpenAiChat);
    assert!(t.push_event(None, "{not json").is_err());
}

#[test]
fn error_unknown_responses_item() {
    let body = body(r#"{"input":[{"type":"apply_patch_call","name":"X"}]}"#);
    let err = convert_request(WireFormat::OpenAiResponses, WireFormat::OpenAiChat, &body).unwrap_err();
    assert!(err.message.contains("apply_patch_call"));
}

#[test]
fn error_response_missing_choices() {
    let body = json!({"choices": []});
    assert!(convert_response(WireFormat::OpenAiChat, WireFormat::AnthropicMessages, &body).is_err());
}

// ---------------------------------------------------------------------------
// 其余上游规则核对
// ---------------------------------------------------------------------------

#[test]
fn anthropic_missing_max_tokens_defaults_to_16384() {
    let body = body(r#"{"model":"x","messages":[{"role":"user","content":"hi"}]}"#);
    let out = convert_request(WireFormat::OpenAiChat, WireFormat::AnthropicMessages, &body).unwrap();
    // Chat 请求没有 max_tokens，Anthropic 侧按上游 defaultMaxTokens=16384 补齐。
    assert_eq!(get_u64(&out, "max_tokens"), Some(16384));
}

#[test]
fn finish_reason_mapping_bidirectional() {
    assert_eq!(FinishReason::from_openai("length").to_anthropic(), "max_tokens");
    assert_eq!(FinishReason::from_anthropic("tool_use").to_openai(), "tool_calls");
    assert_eq!(FinishReason::from_gemini("SAFETY").to_openai(), "content_filter");
    assert_eq!(FinishReason::from_gemini("STOP").to_anthropic(), "end_turn");
    assert_eq!(FinishReason::from_anthropic("max_tokens").to_gemini(), "MAX_TOKENS");
}

#[test]
fn golden_schema_drops_x_keys_and_true() {
    let raw = json!({
        "type":"object",
        "properties":{
            "name":{"type":"string","x-mcp-header":"h"},
            "anything":true,
            "nothing":false
        }
    });
    let out = super::schema::prepare_schema(raw, true);
    let props = out["properties"].as_object().unwrap();
    assert!(props.contains_key("anything"));
    assert!(!props.contains_key("nothing"));
    assert!(!props["name"].as_object().unwrap().contains_key("x-mcp-header"));
}

#[test]
fn usage_cache_fields_align_anthropic_round_trip() {
    // Anthropic 缓存读取/创建 token 经 IR 对齐到 Chat 与 Gemini。
    let body = body(r#"{"content":[{"type":"text","text":"x"}],"stop_reason":"end_turn",
      "usage":{"input_tokens":40,"output_tokens":6,"cache_read_input_tokens":4,"cache_creation_input_tokens":1}}"#);
    let chat = convert_response(WireFormat::AnthropicMessages, WireFormat::OpenAiChat, &body).unwrap();
    assert_eq!(get_u64(&chat, "usage.prompt_tokens"), Some(40));
    assert_eq!(get_u64(&chat, "usage.prompt_tokens_details.cached_tokens"), Some(4));
    let gem = convert_response(WireFormat::AnthropicMessages, WireFormat::GeminiGenerate, &body).unwrap();
    assert_eq!(get_u64(&gem, "usageMetadata.cachedContentTokenCount"), Some(4));
}

#[test]
fn response_format_json_schema_preserved() {
    let body = json!({"messages":[{"role":"user","content":"j"}],"response_format":{
      "type":"json_schema","json_schema":{"name":"ans","schema":{"type":"object"}}}});
    let out = convert_request(WireFormat::OpenAiChat, WireFormat::OpenAiResponses, &body).unwrap();
    let format = &out["text"]["format"];
    assert_eq!(format["type"].as_str(), Some("json_schema"));
    assert_eq!(format["schema"]["type"].as_str(), Some("object"));
}

#[test]
fn stream_id_and_model_propagate() {
    let mut t = StreamTranslator::new(WireFormat::OpenAiResponses, WireFormat::OpenAiChat);
    let events = [(Some("response.created"), json!({"response":{"id":"abc","model":"m-1"}}))];
    let out = push_all(&mut t, &events);
    let first = out.first().unwrap();
    let d: Value = serde_json::from_str(&first.data).unwrap();
    assert_eq!(d["id"].as_str(), Some("abc"));
    assert_eq!(d["model"].as_str(), Some("m-1"));
}

// ---------------------------------------------------------------------------
// 扩展转换矩阵：标量透传、工具选择、多模态、用量对齐、收尾原因、补充 golden、
// 补充流路径与边界分支。均为对真实转换结果的字段断言。
// ---------------------------------------------------------------------------

fn chat_full_request() -> Value {
    body(r#"
    {
      "model":"m-x",
      "messages":[{"role":"user","content":"hi"}],
      "temperature":0.3,"top_p":0.9,"max_tokens":2048,"stop":["END"],
      "reasoning_effort":"medium"
    }"#)
}

#[test]
fn req_chat_scalars_to_anthropic() {
    let out = convert_request(WireFormat::OpenAiChat, WireFormat::AnthropicMessages, &chat_full_request()).unwrap();
    assert_eq!(get_str(&out, "model"), Some("m-x".to_string()));
    assert_eq!(get_u64(&out, "max_tokens"), Some(2048));
    assert_eq!(out["temperature"].as_f64(), Some(0.3));
    assert_eq!(out["top_p"].as_f64(), Some(0.9));
    assert_eq!(out["stop_sequences"][0].as_str(), Some("END"));
    assert_eq!(get_u64(&out, "thinking.budget_tokens"), Some(10000));
}

#[test]
fn req_chat_scalars_to_gemini() {
    let out = convert_request(WireFormat::OpenAiChat, WireFormat::GeminiGenerate, &chat_full_request()).unwrap();
    assert_eq!(get_str(&out, "model"), Some("m-x".to_string()));
    assert_eq!(get_u64(&out, "generationConfig.maxOutputTokens"), Some(2048));
    assert_eq!(get_str(&out, "generationConfig.thinkingConfig.thinkingLevel"), Some("medium".to_string()));
    let gc = &out["generationConfig"];
    assert_eq!(gc["temperature"].as_f64(), Some(0.3));
    assert_eq!(gc["topP"].as_f64(), Some(0.9));
    assert_eq!(gc["stopSequences"][0].as_str(), Some("END"));
}

#[test]
fn req_chat_model_and_tokens_to_responses() {
    let out = convert_request(WireFormat::OpenAiChat, WireFormat::OpenAiResponses, &chat_full_request()).unwrap();
    assert_eq!(get_str(&out, "model"), Some("m-x".to_string()));
    assert_eq!(get_u64(&out, "max_output_tokens"), Some(2048));
    assert_eq!(get_str(&out, "reasoning.effort"), Some("medium".to_string()));
}

#[test]
fn req_low_effort_anthropic_budget() {
    let body = json!({"messages":[{"role":"user","content":"x"}],"reasoning_effort":"low"});
    let out = convert_request(WireFormat::OpenAiChat, WireFormat::AnthropicMessages, &body).unwrap();
    assert_eq!(get_u64(&out, "thinking.budget_tokens"), Some(4096));
}

#[test]
fn req_high_effort_anthropic_budget() {
    let body = json!({"messages":[{"role":"user","content":"x"}],"reasoning_effort":"high"});
    let out = convert_request(WireFormat::OpenAiChat, WireFormat::AnthropicMessages, &body).unwrap();
    assert_eq!(get_u64(&out, "thinking.budget_tokens"), Some(24000));
}

#[test]
fn req_responses_disabled_maps_persistent_budget() {
    let body = body(r#"
    {"reasoning":{"effort":"disabled"},
     "input":[{"type":"message","role":"user","content":[{"type":"input_text","text":"x"}]}]}"#);
    let out = convert_request(WireFormat::OpenAiResponses, WireFormat::AnthropicMessages, &body).unwrap();
    assert_eq!(get_u64(&out, "thinking.budget_tokens"), Some(32000));
}

#[test]
fn req_tool_choice_none_across_targets() {
    let body = body(r#"{"messages":[{"role":"user","content":"x"}],"tool_choice":"none","tools":[{"type":"function","function":{"name":"Lookup"}}]}"#);
    let anthropic = convert_request(WireFormat::OpenAiChat, WireFormat::AnthropicMessages, &body).unwrap();
    assert_eq!(anthropic["tool_choice"]["type"].as_str(), Some("none"));
    let gemini = convert_request(WireFormat::OpenAiChat, WireFormat::GeminiGenerate, &body).unwrap();
    assert_eq!(gemini["toolConfig"]["functionCallingConfig"]["mode"].as_str(), Some("NONE"));
    let responses = convert_request(WireFormat::OpenAiChat, WireFormat::OpenAiResponses, &body).unwrap();
    assert_eq!(responses["tool_choice"].as_str(), Some("none"));
}

#[test]
fn req_tool_choice_required_across_targets() {
    let body = body(r#"{"messages":[{"role":"user","content":"x"}],"tool_choice":"required","tools":[{"type":"function","function":{"name":"Lookup"}}]}"#);
    let anthropic = convert_request(WireFormat::OpenAiChat, WireFormat::AnthropicMessages, &body).unwrap();
    assert_eq!(anthropic["tool_choice"]["type"].as_str(), Some("any"));
    let gemini = convert_request(WireFormat::OpenAiChat, WireFormat::GeminiGenerate, &body).unwrap();
    assert_eq!(gemini["toolConfig"]["functionCallingConfig"]["mode"].as_str(), Some("ANY"));
    let responses = convert_request(WireFormat::OpenAiChat, WireFormat::OpenAiResponses, &body).unwrap();
    assert_eq!(responses["tool_choice"].as_str(), Some("required"));
}

#[test]
fn req_external_image_to_gemini_file_data() {
    let body = body(r#"{"messages":[{"role":"user","content":[{"type":"image_url","image_url":{"url":"https://example.com/a.png"}}]}]}"#);
    let out = convert_request(WireFormat::OpenAiChat, WireFormat::GeminiGenerate, &body).unwrap();
    let user = &out["contents"].as_array().unwrap()[0];
    let part = user["parts"].as_array().unwrap().iter().find_map(|p| p.get("fileData")).unwrap();
    assert_eq!(part["fileUri"].as_str(), Some("https://example.com/a.png"));
}

#[test]
fn req_external_image_to_anthropic_source_url() {
    let body = body(r#"{"messages":[{"role":"user","content":[{"type":"image_url","image_url":{"url":"https://example.com/a.png"}}]}]}"#);
    let out = convert_request(WireFormat::OpenAiChat, WireFormat::AnthropicMessages, &body).unwrap();
    let block = &out["messages"].as_array().unwrap()[0]["content"].as_array().unwrap()[0];
    assert_eq!(block["source"]["type"].as_str(), Some("url"));
    assert_eq!(block["source"]["url"].as_str(), Some("https://example.com/a.png"));
}

#[test]
fn req_anthropic_image_to_gemini_inline_data() {
    let body = body(r#"{"messages":[{"role":"user","content":[{"type":"image","source":{"type":"base64","media_type":"image/jpeg","data":"aW1hZ2U="}}]}]}"#);
    let out = convert_request(WireFormat::AnthropicMessages, WireFormat::GeminiGenerate, &body).unwrap();
    let part = &out["contents"].as_array().unwrap()[0]["parts"].as_array().unwrap()[0];
    let inline = part.get("inlineData").unwrap();
    assert_eq!(inline["mimeType"].as_str(), Some("image/jpeg"));
    assert_eq!(inline["data"].as_str(), Some("aW1hZ2U="));
}

#[test]
fn req_gemini_stop_sequences_to_anthropic() {
    let body = body(r#"
    {"contents":[{"role":"user","parts":[{"text":"hi"}]}],
     "generationConfig":{"stopSequences":["END","STOP"]}}
    "#);
    let out = convert_request(WireFormat::GeminiGenerate, WireFormat::AnthropicMessages, &body).unwrap();
    assert_eq!(out["stop_sequences"].as_array().unwrap().len(), 2);
}

#[test]
fn req_system_string_to_gemini_system_instruction() {
    let body = json!({"messages":[{"role":"system","content":"System says."},{"role":"user","content":"x"}]});
    let out = convert_request(WireFormat::OpenAiChat, WireFormat::GeminiGenerate, &body).unwrap();
    assert_eq!(get_str(&out, "systemInstruction.parts.0.text"), Some("System says.".to_string()));
}

// ---------- 响应矩阵补充 ----------

#[test]
fn resp_usage_omitted_has_no_usage() {
    let body = body(r#"{"id":"r-9","model":"resp-x","choices":[{"index":0,"message":{"content":"hi"},"finish_reason":"stop"}]}"#);
    let out = convert_response(WireFormat::OpenAiChat, WireFormat::AnthropicMessages, &body).unwrap();
    assert!(out.get("usage").is_none());
}

#[test]
fn resp_responses_usage_carries_reasoning_to_chat() {
    let out = convert_response(WireFormat::OpenAiResponses, WireFormat::OpenAiChat, &responses_response()).unwrap();
    assert_eq!(get_u64(&out, "usage.prompt_tokens"), Some(20));
    assert_eq!(get_u64(&out, "usage.completion_tokens"), Some(8));
    assert_eq!(get_u64(&out, "usage.prompt_tokens_details.cached_tokens"), Some(3));
    assert_eq!(get_u64(&out, "usage.completion_tokens_details.reasoning_tokens"), Some(2));
}

#[test]
fn resp_gemini_usage_to_anthropic_aligns_cache() {
    let out = convert_response(WireFormat::GeminiGenerate, WireFormat::AnthropicMessages, &gemini_response()).unwrap();
    assert_eq!(get_u64(&out, "usage.input_tokens"), Some(40));
    assert_eq!(get_u64(&out, "usage.output_tokens"), Some(9));
    assert_eq!(get_u64(&out, "usage.cache_read_input_tokens"), Some(5));
}

#[test]
fn resp_responses_incomplete_maps_chat_length() {
    let body = body(r#"
    {"status":"incomplete","incomplete_details":{"reason":"max_output_tokens"},
     "output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"cut"}]}]}
    "#);
    let out = convert_response(WireFormat::OpenAiResponses, WireFormat::OpenAiChat, &body).unwrap();
    assert_eq!(out["choices"][0]["finish_reason"].as_str(), Some("length"));
}

#[test]
fn resp_gemini_safety_maps_content_filter() {
    let body = json!({"candidates":[{"content":{"parts":[{"text":"blocked"}]},"finishReason":"SAFETY"}]});
    let out = convert_response(WireFormat::GeminiGenerate, WireFormat::OpenAiChat, &body).unwrap();
    assert_eq!(out["choices"][0]["finish_reason"].as_str(), Some("content_filter"));
}

#[test]
fn resp_gemini_recitation_maps_content_filter() {
    let body = json!({"candidates":[{"content":{"parts":[{"text":"x"}]},"finishReason":"RECITATION"}]});
    let out = convert_response(WireFormat::GeminiGenerate, WireFormat::OpenAiChat, &body).unwrap();
    assert_eq!(out["choices"][0]["finish_reason"].as_str(), Some("content_filter"));
}

#[test]
fn resp_anthropic_max_tokens_to_gemini() {
    let body = body(r#"
    {"content":[{"type":"text","text":"cut"}],"stop_reason":"max_tokens",
     "usage":{"input_tokens":1,"output_tokens":2}}
    "#);
    let out = convert_response(WireFormat::AnthropicMessages, WireFormat::GeminiGenerate, &body).unwrap();
    assert_eq!(out["candidates"][0]["finishReason"].as_str(), Some("MAX_TOKENS"));
}

#[test]
fn resp_id_and_model_propagate_to_gemini() {
    let body = body(r#"{"id":"r-9","model":"resp-x","choices":[{"index":0,"message":{"content":"hi"},"finish_reason":"stop"}]}"#);
    let out = convert_response(WireFormat::OpenAiChat, WireFormat::GeminiGenerate, &body).unwrap();
    assert_eq!(out["responseId"].as_str(), Some("r-9"));
    assert_eq!(out["modelVersion"].as_str(), Some("resp-x"));
}

#[test]
fn resp_id_and_model_propagate_to_anthropic() {
    let body = body(r#"{"id":"r-9","model":"resp-x","choices":[{"index":0,"message":{"content":"hi"},"finish_reason":"stop"}]}"#);
    let out = convert_response(WireFormat::OpenAiChat, WireFormat::AnthropicMessages, &body).unwrap();
    assert_eq!(out["id"].as_str(), Some("r-9"));
    assert_eq!(out["model"].as_str(), Some("resp-x"));
}

#[test]
fn resp_responses_status_completed_on_stop() {
    let out = convert_response(WireFormat::OpenAiResponses, WireFormat::OpenAiResponses, &responses_response()).unwrap();
    assert_eq!(out["status"].as_str(), Some("completed"));
}

// ---------- 补充跨协议流路径 ----------

#[test]
fn stream_responses_to_gemini_text() {
    let mut t = StreamTranslator::new(WireFormat::OpenAiResponses, WireFormat::GeminiGenerate);
    let events = [
        (Some("response.created"), json!({"response":{"id":"r1"}})),
        (Some("response.output_text.delta"), json!({"delta":"yo"})),
        (Some("response.completed"), json!({"response":{"status":"completed"}})),
    ];
    let out = push_all(&mut t, &events);
    let last = out.last().unwrap();
    let d: Value = serde_json::from_str(&last.data).unwrap();
    let parts = &d["candidates"][0]["content"]["parts"];
    assert!(parts.as_array().unwrap().iter().any(|p| p.get("text") == Some(&json!("yo"))));
}

#[test]
fn stream_anthropic_to_gemini_text() {
    let mut t = StreamTranslator::new(WireFormat::AnthropicMessages, WireFormat::GeminiGenerate);
    let events = [
        (Some("message_start"), json!({"message":{"id":"m1","model":"claude"}})),
        (Some("content_block_delta"), json!({"delta":{"type":"text_delta","text":"hi"}})),
        (Some("message_delta"), json!({"stop_reason":"end_turn"})),
        (Some("message_stop"), json!({})),
    ];
    let out = push_all(&mut t, &events);
    let d: Value = serde_json::from_str(&out.last().unwrap().data).unwrap();
    let parts = &d["candidates"][0]["content"]["parts"];
    assert!(parts.as_array().unwrap().iter().any(|p| p.get("text") == Some(&json!("hi"))));
}

#[test]
fn stream_gemini_to_responses_text() {
    let mut t = StreamTranslator::new(WireFormat::GeminiGenerate, WireFormat::OpenAiResponses);
    let events = [(
        Some("generateContent"),
        json!({"candidates":[{"content":{"parts":[{"text":"yo"}]},"finishReason":"STOP"}]}),
    )];
    let out = push_all(&mut t, &events);
    let completed = out.iter().find(|e| e.event.as_deref() == Some("response.completed")).unwrap();
    let d: Value = serde_json::from_str(&completed.data).unwrap();
    assert!(d["response"]["output"].as_array().unwrap().iter().any(|i| i["type"] == json!("message")));
}

#[test]
fn stream_chat_text_to_gemini() {
    let mut t = StreamTranslator::new(WireFormat::OpenAiChat, WireFormat::GeminiGenerate);
    let events = [
        (None, body(r#"{"choices":[{"delta":{"content":"plain"}}]}"#)),
        (None, body(r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#)),
    ];
    let out = push_all(&mut t, &events);
    let d: Value = serde_json::from_str(&out.last().unwrap().data).unwrap();
    let parts = &d["candidates"][0]["content"]["parts"];
    assert!(parts.as_array().unwrap().iter().any(|p| p.get("text") == Some(&json!("plain"))));
}

#[test]
fn stream_usage_propagates_to_chat() {
    let mut t = StreamTranslator::new(WireFormat::OpenAiResponses, WireFormat::OpenAiChat);
    let events = [
        (Some("response.created"), json!({"response":{"id":"r1"}})),
        (Some("response.output_text.delta"), json!({"delta":"pong"})),
        (Some("response.completed"), json!({"response":{"status":"completed","usage":{"input_tokens":3,"output_tokens":2}}})),
    ];
    let out = push_all(&mut t, &events);
    let last = out.iter().filter(|e| e.data != "[DONE]").last().unwrap();
    let d: Value = serde_json::from_str(&last.data).unwrap();
    assert_eq!(d["usage"]["prompt_tokens"].as_u64(), Some(3));
    assert_eq!(d["usage"]["completion_tokens"].as_u64(), Some(2));
}

#[test]
fn stream_finish_reason_propagates_to_chat() {
    let mut t = StreamTranslator::new(WireFormat::OpenAiChat, WireFormat::OpenAiChat);
    let events = [(None, body(r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#))];
    let out = push_all(&mut t, &events);
    let final_chunk = out.iter().find(|e| e.data != "[DONE]").unwrap();
    let d: Value = serde_json::from_str(&final_chunk.data).unwrap();
    assert_eq!(d["choices"][0]["finish_reason"].as_str(), Some("tool_calls"));
}

#[test]
fn stream_id_model_propagate_to_anthropic() {
    let mut t = StreamTranslator::new(WireFormat::OpenAiResponses, WireFormat::AnthropicMessages);
    let events = [(Some("response.created"), json!({"response":{"id":"abc","model":"m-1"}}))];
    let out = push_all(&mut t, &events);
    let start = out.iter().find(|e| e.event.as_deref() == Some("message_start")).unwrap();
    let d: Value = serde_json::from_str(&start.data).unwrap();
    assert_eq!(d["message"]["id"].as_str(), Some("abc"));
    assert_eq!(d["message"]["model"].as_str(), Some("m-1"));
}

#[test]
fn stream_finish_only_is_valid() {
    let mut t = StreamTranslator::new(WireFormat::OpenAiChat, WireFormat::OpenAiChat);
    let out = t.finish().unwrap();
    assert!(out.iter().any(|e| e.data == "[DONE]"));
}

#[test]
fn stream_unknown_event_name_is_ignored() {
    let mut t = StreamTranslator::new(WireFormat::OpenAiChat, WireFormat::AnthropicMessages);
    assert!(t.push_event(Some("totally_unknown"), r#"{"ok":true}"#).is_ok());
    let out = t.finish().unwrap();
    assert!(out.iter().any(|e| e.event.as_deref() == Some("message_stop")));
}

// ---------- 补充 golden（上游形态） ----------

#[test]
fn golden_chat_multimodal_to_anthropic() {
    let body = body(r#"
    {"model":"gpt-x","messages":[
      {"role":"system","content":"Be helpful."},
      {"role":"user","content":[{"type":"text","text":"describe"},{"type":"image_url","image_url":{"url":"data:image/png;base64,Zm9v"}}]},
      {"role":"assistant","content":"ok","tool_calls":[{"id":"c1","type":"function","function":{"name":"Shell","arguments":"{\"cmd\":\"ls\"}"}}]},
      {"role":"tool","tool_call_id":"c1","content":"README.md"}
    ]}
    "#);
    let out = convert_request(WireFormat::OpenAiChat, WireFormat::AnthropicMessages, &body).unwrap();
    assert_eq!(get_str(&out, "system"), Some("Be helpful.".to_string()));
    let msgs = out["messages"].as_array().unwrap();
    let user = msgs.iter().find(|m| m["role"] == json!("user")).unwrap();
    assert!(user["content"].as_array().unwrap().iter().any(|b| b["type"] == json!("image")));
    assert!(msgs.iter().any(|m| m["role"] == json!("assistant") && m["content"].as_array().unwrap().iter().any(|b| b["type"] == json!("tool_use"))));
    assert!(msgs.iter().any(|m| m["role"] == json!("user") && m["content"].as_array().unwrap().iter().any(|b| b["type"] == json!("tool_result"))));
}

#[test]
fn golden_gemini_function_roundtrip() {
    let body = body(r#"{"contents":[{"role":"user","parts":[{"text":"hi"},{"inlineData":{"data":"aW1hZ2U=","mimeType":"image/png"}}]},{"role":"model","parts":[{"functionCall":{"name":"Lookup","args":{"id":"7"},"id":"call_g"}}]},{"role":"user","parts":[{"functionResponse":{"name":"Lookup","id":"call_g","response":{"output":"found"}}}]}]}"#);
    let chat = convert_request(WireFormat::GeminiGenerate, WireFormat::OpenAiChat, &body).unwrap();
    let msgs = chat["messages"].as_array().unwrap();
    let assistant = msgs.iter().find(|m| m["role"] == json!("assistant")).unwrap();
    assert_eq!(assistant["tool_calls"][0]["id"].as_str(), Some("call_g"));
    assert_eq!(assistant["tool_calls"][0]["function"]["name"].as_str(), Some("Lookup"));
    let tool = msgs.iter().find(|m| m["role"] == json!("tool")).unwrap();
    assert_eq!(tool["tool_call_id"].as_str(), Some("call_g"));
}

#[test]
fn golden_responses_reasoning_and_call() {
    let body = body(r#"
    {"instructions":"Be terse.","input":[
      {"type":"reasoning","summary":[{"type":"summary_text","text":"deduce"}]},
      {"type":"function_call","call_id":"c9","name":"Search","arguments":"{\"q\":\"x\"}"},
      {"type":"function_call_output","call_id":"c9","output":"result"},
      {"type":"message","role":"assistant","content":[{"type":"output_text","text":"answer"}]}
    ]}
    "#);
    let chat = convert_request(WireFormat::OpenAiResponses, WireFormat::OpenAiChat, &body).unwrap();
    let msgs = chat["messages"].as_array().unwrap();
    let assistant = msgs.iter().find(|m| m["role"] == json!("assistant")).unwrap();
    assert_eq!(assistant["reasoning_content"].as_str(), Some("deduce"));
    assert_eq!(assistant["tool_calls"][0]["function"]["name"].as_str(), Some("Search"));
    assert!(msgs.iter().any(|m| m["role"] == json!("tool")));
}

// ---------- 补充 schema / 工具边界 ----------

#[test]
fn schema_enum_integer_type_inferred() {
    let out = super::schema::prepare_schema(json!({"enum":[1,2,3]}), false);
    assert_eq!(out["type"].as_str(), Some("integer"));
}

#[test]
fn schema_array_items_inferred() {
    let out = super::schema::prepare_schema(json!({"items":{"type":"string"}}), false);
    assert_eq!(out["type"].as_str(), Some("array"));
}

#[test]
fn schema_true_becomes_empty_object() {
    let out = super::schema::prepare_schema(json!({"x":true}), false);
    assert!(out["x"].as_object().unwrap().is_empty());
}

#[test]
fn req_custom_tool_preserved_to_responses() {
    let body = body(r#"{"messages":[{"role":"user","content":"x"}],"tools":[{"type":"custom","name":"ApplyPatch","description":"patch"}]}"#);
    let out = convert_request(WireFormat::OpenAiChat, WireFormat::OpenAiResponses, &body).unwrap();
    let tools = out["tools"].as_array().unwrap();
    assert_eq!(tools[0]["type"].as_str(), Some("custom"));
    assert_eq!(tools[0]["name"].as_str(), Some("ApplyPatch"));
}

#[test]
fn req_response_format_preserved_to_responses() {
    let body = body(r#"{"messages":[{"role":"user","content":"x"}],"response_format":{"type":"json_object"}}"#);
    let out = convert_request(WireFormat::OpenAiChat, WireFormat::OpenAiResponses, &body).unwrap();
    assert_eq!(out["text"]["format"]["type"].as_str(), Some("json_object"));
}

#[test]
fn req_gemini_response_mime_to_format() {
    let body = body(r#"
    {"contents":[{"role":"user","parts":[{"text":"x"}]}],
     "generationConfig":{"responseMimeType":"application/json"}}
    "#);
    let out = convert_request(WireFormat::GeminiGenerate, WireFormat::OpenAiChat, &body).unwrap();
    assert_eq!(out["response_format"]["type"].as_str(), Some("json_object"));
}

#[test]
fn error_request_responses_unknown_item_still_errs() {
    let body = body(r#"{"input":[{"type":"web_search_call","id":"w1"}]}"#);
    let err = convert_request(WireFormat::OpenAiResponses, WireFormat::OpenAiChat, &body).unwrap_err();
    assert!(err.message.contains("web_search_call"));
}

// ---------- 补充边界 / 系统映射（第二批） ----------

#[test]
fn req_responses_instructions_to_chat_system() {
    let body = body(r#"{"instructions":"Be brief.","input":[{"type":"message","role":"user","content":[{"type":"input_text","text":"hi"}]}]}"#);
    let out = convert_request(WireFormat::OpenAiResponses, WireFormat::OpenAiChat, &body).unwrap();
    let sys = out["messages"].as_array().unwrap().iter().find(|m| m["role"] == json!("system")).unwrap();
    assert_eq!(sys["content"].as_str(), Some("Be brief."));
}

#[test]
fn req_anthropic_system_to_chat_system() {
    let body = body(r#"{"system":"You are helpful.","messages":[{"role":"user","content":"hi"}]}"#);
    let out = convert_request(WireFormat::AnthropicMessages, WireFormat::OpenAiChat, &body).unwrap();
    let sys = out["messages"].as_array().unwrap().iter().find(|m| m["role"] == json!("system")).unwrap();
    assert_eq!(sys["content"].as_str(), Some("You are helpful."));
}

#[test]
fn req_chat_system_to_responses_instructions() {
    let body = body(r#"{"messages":[{"role":"system","content":"Stay terse."},{"role":"user","content":"hi"}]}"#);
    let out = convert_request(WireFormat::OpenAiChat, WireFormat::OpenAiResponses, &body).unwrap();
    assert_eq!(get_str(&out, "instructions"), Some("Stay terse.".to_string()));
}

#[test]
fn error_request_null_body_rejected() {
    let body = Value::Null;
    assert!(convert_request(WireFormat::OpenAiChat, WireFormat::AnthropicMessages, &body).is_err());
}

#[test]
fn error_response_number_body_rejected() {
    let body = json!(42);
    assert!(convert_response(WireFormat::AnthropicMessages, WireFormat::OpenAiChat, &body).is_err());
}

#[test]
fn schema_nested_x_key_removed_from_property() {
    let raw = json!({"properties":{"a":{"type":"string","x-mcp-header":"h"}}});
    let out = super::schema::clean_schema(raw).unwrap();
    let a = out["properties"]["a"].as_object().unwrap();
    assert!(!a.contains_key("x-mcp-header"));
    assert_eq!(a.get("type"), Some(&json!("string")));
}

#[test]
fn stream_chat_text_to_responses_collected_message() {
    let mut t = StreamTranslator::new(WireFormat::OpenAiChat, WireFormat::OpenAiResponses);
    let events = [
        (None, body(r#"{"choices":[{"delta":{"content":"hello"}}]}"#)),
        (None, body(r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#)),
    ];
    let out = push_all(&mut t, &events);
    let decoded: Vec<Value> = out.iter()
        .filter_map(|e| serde_json::from_str::<Value>(&e.data).ok()).collect();
    let completed = decoded.iter()
        .find(|d| d.get("type") == Some(&json!("response.completed"))).unwrap();
    let msg = completed["response"]["output"].as_array().unwrap()
        .iter().find(|o| o.get("type") == Some(&json!("message"))).unwrap();
    assert_eq!(msg["content"][0]["text"].as_str(), Some("hello"));
}

#[test]
fn stream_responses_to_gemini_text_collected() {
    let mut t = StreamTranslator::new(WireFormat::OpenAiResponses, WireFormat::GeminiGenerate);
    let events = [
        (Some("response.created"), json!({"response":{"id":"r9"}})),
        (Some("response.output_text.delta"), json!({"delta":"hi "})),
        (Some("response.output_text.delta"), json!({"delta":"there"})),
        (Some("response.completed"), json!({"response":{"status":"completed"}})),
    ];
    let out = push_all(&mut t, &events);
    let mut joined = String::new();
    for e in &out {
        let Ok(d) = serde_json::from_str::<Value>(&e.data) else { continue };
        if let Some(parts) = d["candidates"][0]["content"].get("parts").and_then(|p| p.as_array()) {
            for p in parts {
                if let Some(t) = p.get("text").and_then(|x| x.as_str()) {
                    joined.push_str(t);
                }
            }
        }
    }
    assert_eq!(joined, "hi there");
}
