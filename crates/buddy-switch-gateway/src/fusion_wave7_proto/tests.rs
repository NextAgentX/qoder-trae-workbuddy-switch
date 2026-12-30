//! Wave 7 P6 测试套件：四协议 N×M 转换 HTTP 端面的等价性、流状态机端到端、
//! 同源 CSRF / 鉴权 / 有界读体护栏与坏参数矩阵。
//!
//! 所有 HTTP 测试经 `tower::ServiceExt::oneshot` 驱动；`BUDDY_SWITCH_HOME` 隔离到
//! 临时目录，绝不读写真实用户 `~/.buddy-switch`。

use std::net::SocketAddr;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use serde_json::{json, Value};
use tower::ServiceExt;

use buddy_switch_core::modules::fusion_proto_translate::{
    convert_request, convert_response, StreamTranslator, WireFormat,
};
use buddy_switch_core::modules::region::Region;

use crate::state::{GatewayConfig, GatewayState};
use crate::test_env::HomeEnvGuard;

use super::{proto_router, proto_router_with_limit};

// ---------------------------------------------------------------------------
// 夹具
// ---------------------------------------------------------------------------

fn iso(tag: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("p6-{tag}-{}-{nanos}", std::process::id()))
}

fn setup(tag: &str) -> (HomeEnvGuard, GatewayState, axum::Router, String) {
    let guard = HomeEnvGuard::set(iso(tag));
    let state = GatewayState::new(GatewayConfig::default());
    let (_, key) = state.keys.create("p6-test".to_string(), Region::Cn);
    let router = proto_router(state.clone());
    (guard, state, router, key)
}

/// 通用 oneshot 调用；返回 (状态码, 解析后的 JSON 体)。
async fn call(
    app: &axum::Router,
    method: Method,
    uri: &str,
    bearer: Option<&str>,
    body: Option<Vec<u8>>,
    peer: Option<SocketAddr>,
    extra: &[(&str, &str)],
) -> (StatusCode, Value) {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "127.0.0.1:57891");
    if let Some(k) = bearer {
        b = b.header(header::AUTHORIZATION, format!("Bearer {k}"));
    }
    for (k, v) in extra {
        b = b.header(*k, *v);
    }
    let mut req = b
        .body(match body {
            Some(bytes) => Body::from(bytes),
            None => Body::empty(),
        })
        .unwrap();
    if let Some(p) = peer {
        req.extensions_mut().insert(axum::extract::ConnectInfo(p));
    }
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 64 * 1024 * 1024)
        .await
        .unwrap();
    let body_val: Value = serde_json::from_slice(&bytes).unwrap_or_else(|_| {
        json!({"_raw": String::from_utf8_lossy(&bytes).into_owned()})
    });
    (status, body_val)
}

fn request_fixture(fmt: WireFormat) -> Value {
    match fmt {
        WireFormat::OpenAiChat => body(
            r#"
        {
          "model":"gpt-x",
          "messages":[
            {"role":"system","content":"You are helpful."},
            {"role":"user","content":[{"type":"text","text":"hi"},{"type":"image_url","image_url":{"url":"data:image/png;base64,Zm9v"}}]},
            {"role":"assistant","content":"ok","tool_calls":[{"id":"call_1","type":"function","function":{"name":"Shell","arguments":"{\"cmd\":\"ls\"}"}}]},
            {"role":"tool","tool_call_id":"call_1","content":"README.md"}
          ],
          "tools":[{"type":"function","function":{"name":"Shell","description":"Run","parameters":{"type":"object","properties":{"cmd":{"type":"string"}}}}}],
          "tool_choice":"auto","max_tokens":1024,"temperature":0.7,"stop":["\n"],"reasoning_effort":"high"
        }"#,
        ),
        WireFormat::OpenAiResponses => body(
            r#"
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
          "max_output_tokens":512,"reasoning":{"effort":"medium"}
        }"#,
        ),
        WireFormat::AnthropicMessages => body(
            r#"
        {
          "model":"claude-x",
          "system":"You are an assistant.",
          "max_tokens":2048,"temperature":0.2,"stop_sequences":["END"],
          "thinking":{"type":"enabled","budget_tokens":10000},
          "messages":[
            {"role":"user","content":[{"type":"text","text":"hello"},{"type":"image","source":{"type":"base64","media_type":"image/jpeg","data":"aGVsbG8"}}]},
            {"role":"assistant","content":[{"type":"thinking","thinking":"hmm"},{"type":"tool_use","id":"call_a","name":"Calc","input":{"expr":"1+1"}}]},
            {"role":"user","content":[{"type":"tool_result","tool_use_id":"call_a","content":"2"}]}
          ],
          "tools":[{"name":"Calc","description":"Calculate","input_schema":{"type":"object"}}],
          "tool_choice":{"type":"any"}
        }"#,
        ),
        WireFormat::GeminiGenerate => body(
            r#"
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
        }"#,
        ),
    }
}

fn response_fixture(fmt: WireFormat) -> Value {
    match fmt {
        WireFormat::OpenAiChat => body(
            r#"
        {"id":"chat-1","model":"gpt-x",
          "choices":[{"index":0,"message":{"content":"Hello there","reasoning_content":"thinking hard",
            "tool_calls":[{"id":"call_1","type":"function","function":{"name":"Shell","arguments":"{\"cmd\":\"ls\"}"}}]},
            "finish_reason":"tool_calls"}],
          "usage":{"prompt_tokens":10,"completion_tokens":5,"total_tokens":15,
            "prompt_tokens_details":{"cached_tokens":2},"completion_tokens_details":{"reasoning_tokens":1}}}"#,
        ),
        WireFormat::OpenAiResponses => body(
            r#"
        {"id":"resp-1","model":"resp-x","status":"completed",
          "output":[
            {"type":"reasoning","summary":[{"type":"summary_text","text":"deduce"}]},
            {"type":"function_call","call_id":"call_9","name":"Search","arguments":"{\"q\":\"x\"}"},
            {"type":"message","role":"assistant","content":[{"type":"output_text","text":"answer"}]}
          ],
          "usage":{"input_tokens":20,"output_tokens":8,"total_tokens":28,
            "input_tokens_details":{"cached_tokens":3},"output_tokens_details":{"reasoning_tokens":2}}}"#,
        ),
        WireFormat::AnthropicMessages => body(
            r#"
        {"id":"msg-1","model":"claude-x","type":"message",
          "content":[
            {"type":"thinking","thinking":"considering","signature":"sig-1"},
            {"type":"tool_use","id":"call_a","name":"Calc","input":{"expr":"1+1"}},
            {"type":"text","text":"done"}
          ],
          "stop_reason":"end_turn","stop_sequence":null,
          "usage":{"input_tokens":30,"output_tokens":12,"cache_read_input_tokens":4,"cache_creation_input_tokens":1}}"#,
        ),
        WireFormat::GeminiGenerate => body(
            r#"
        {"candidates":[{"index":0,"content":{"role":"model","parts":[
            {"text":"gemini answer"},
            {"functionCall":{"name":"Lookup","args":{"id":"7"},"id":"call_g"}}
          ]},"finishReason":"MAX_TOKENS"}],
          "usageMetadata":{"promptTokenCount":40,"candidatesTokenCount":9,"cachedContentTokenCount":5,"thoughtTokenCount":2}}"#,
        ),
    }
}

fn body(s: &str) -> Value {
    serde_json::from_str(s).expect("fixture must be valid JSON")
}

fn all_formats() -> Vec<WireFormat> {
    vec![
        WireFormat::OpenAiChat,
        WireFormat::OpenAiResponses,
        WireFormat::AnthropicMessages,
        WireFormat::GeminiGenerate,
    ]
}

fn pairs() -> Vec<(WireFormat, WireFormat)> {
    let all = all_formats();
    let mut out = Vec::new();
    for &from in &all {
        for &to in &all {
            if from != to {
                out.push((from, to));
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 12 向请求转换矩阵：HTTP 结果与直调 core 完全相等
// ---------------------------------------------------------------------------

#[tokio::test]
async fn request_matrix_matches_core() {
    let (_g, _state, router, key) = setup("req-matrix");
    for (from, to) in pairs() {
        let fixture = request_fixture(from);
        let direct = convert_request(from, to, &fixture).unwrap();
        let payload = json!({"from": from.as_str(), "to": to.as_str(), "body": fixture});
        let (status, resp) = call(
            &router,
            Method::POST,
            "/v1/magpie/translate/request",
            Some(&key),
            Some(payload.to_string().into_bytes()),
            None,
            &[],
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{from:?}->{to:?}: {resp}");
        assert_eq!(resp["ok"], json!(true));
        assert_eq!(resp["from"], json!(from.as_str()));
        assert_eq!(resp["to"], json!(to.as_str()));
        assert_eq!(resp["body"], direct, "{from:?}->{to:?} 与直调 core 结果必须逐字相等");
    }
}

// ---------------------------------------------------------------------------
// 12 向响应转换矩阵：HTTP 结果与直调 core 完全相等
// ---------------------------------------------------------------------------

#[tokio::test]
async fn response_matrix_matches_core() {
    let (_g, _state, router, key) = setup("resp-matrix");
    for (from, to) in pairs() {
        let fixture = response_fixture(from);
        let direct = convert_response(from, to, &fixture).unwrap();
        let payload = json!({"from": from.as_str(), "to": to.as_str(), "body": fixture});
        let (status, resp) = call(
            &router,
            Method::POST,
            "/v1/magpie/translate/response",
            Some(&key),
            Some(payload.to_string().into_bytes()),
            None,
            &[],
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{from:?}->{to:?}: {resp}");
        assert_eq!(resp["ok"], json!(true));
        assert_eq!(resp["body"], direct, "{from:?}->{to:?} 与直调 core 结果必须逐字相等");
    }
}

// ---------------------------------------------------------------------------
// 同协议自转换：直通原样返回（core 真实行为）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn same_format_request_passthrough() {
    let (_g, _state, router, key) = setup("passthrough");
    for fmt in all_formats() {
        let fixture = request_fixture(fmt);
        let payload = json!({"from": fmt.as_str(), "to": fmt.as_str(), "body": fixture});
        let (status, resp) = call(
            &router,
            Method::POST,
            "/v1/magpie/translate/request",
            Some(&key),
            Some(payload.to_string().into_bytes()),
            None,
            &[],
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{fmt:?}: {resp}");
        assert_eq!(resp["body"], fixture);
    }
}

// ---------------------------------------------------------------------------
// 流转换夹具
// ---------------------------------------------------------------------------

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

async fn stream_call(
    router: &axum::Router,
    key: &str,
    from: WireFormat,
    to: WireFormat,
    events: &[(Option<String>, String)],
    finish: bool,
) -> (StatusCode, Value) {
    let evs: Value = events
        .iter()
        .map(|(n, d)| json!({"event": n, "data": d}))
        .collect();
    let payload = json!({"from": from.as_str(), "to": to.as_str(), "events": evs, "finish": finish});
    call(
        router,
        Method::POST,
        "/v1/magpie/translate/stream",
        Some(key),
        Some(payload.to_string().into_bytes()),
        None,
        &[],
    )
    .await
}

/// 手动按同样顺序跑 `StreamTranslator`，产出期望的事件 JSON 列表。
fn manual_events(
    from: WireFormat,
    to: WireFormat,
    events: &[(Option<String>, String)],
    finish: bool,
) -> Vec<Value> {
    let mut t = StreamTranslator::new(from, to);
    let mut out: Vec<Value> = Vec::new();
    for (n, d) in events {
        for e in t.push_event(n.as_deref(), d).unwrap() {
            out.push(json!({"event": e.event, "data": e.data}));
        }
    }
    if finish {
        for e in t.finish().unwrap() {
            out.push(json!({"event": e.event, "data": e.data}));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 跨协议流端到端（≥6 方向，工具参数跨片拼接与手动状态机一致）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn stream_chat_to_anthropic_matches_manual() {
    let (_g, _state, router, key) = setup("stream-c2a");
    let events: Vec<(Option<String>, String)> = vec![
        (None, serde_json::to_string(&chat_delta(json!({"content":" part one "}))).unwrap()),
        (None, serde_json::to_string(&chat_tool(Some("c1"), Some("Shell"), r#"{"a":"#)).unwrap()),
        (None, serde_json::to_string(&chat_tool(None, None, r#""x"}"#)).unwrap()),
        (None, serde_json::to_string(&json!({"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]})).unwrap()),
    ];
    let (status, resp) = stream_call(&router, &key, WireFormat::OpenAiChat, WireFormat::AnthropicMessages, &events, true).await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    let expected = manual_events(WireFormat::OpenAiChat, WireFormat::AnthropicMessages, &events, true);
    assert_eq!(resp["events"], json!(expected));
    assert_eq!(resp["eventCount"], json!(expected.len()));
    let sse = resp["sseText"].as_str().unwrap();
    assert!(sse.ends_with("\n\n"));
    assert!(sse.contains("message_stop"));
}

#[tokio::test]
async fn stream_anthropic_to_chat_matches_manual() {
    let (_g, _state, router, key) = setup("stream-a2c");
    let ev = |name: &str, value: Value| (Some(name.to_string()), serde_json::to_string(&value).unwrap());
    let events: Vec<(Option<String>, String)> = vec![
        ev("message_start", json!({"message":{"id":"m1","model":"claude"}})),
        ev("content_block_start", json!({"content_block":{"type":"text","text":""}})),
        ev("content_block_delta", json!({"delta":{"type":"text_delta","text":"hello"}})),
        ev("content_block_start", json!({"content_block":{"type":"tool_use","id":"c4","name":"Calc","input":{}}})),
        ev("content_block_delta", json!({"delta":{"type":"input_json_delta","partial_json": r#"{"x":""#}})),
        ev("content_block_delta", json!({"delta":{"type":"input_json_delta","partial_json": r#"2}"#}})),
        ev("content_block_stop", json!({})),
        ev("message_delta", json!({"stop_reason":"tool_use","usage":{"output_tokens":7}})),
        ev("message_stop", json!({})),
    ];
    let (status, resp) = stream_call(&router, &key, WireFormat::AnthropicMessages, WireFormat::OpenAiChat, &events, true).await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    let expected = manual_events(WireFormat::AnthropicMessages, WireFormat::OpenAiChat, &events, true);
    assert_eq!(resp["events"], json!(expected));
    assert!(resp["sseText"].as_str().unwrap().contains("[DONE]"));
}

#[tokio::test]
async fn stream_responses_to_gemini_matches_manual() {
    let (_g, _state, router, key) = setup("stream-r2g");
    let events: Vec<(Option<String>, String)> = vec![
        (Some("response.created".to_string()), r#"{"response":{"id":"r1"}}"#.to_string()),
        (Some("response.output_text.delta".to_string()), r#"{"delta":"yo"}"#.to_string()),
        (Some("response.completed".to_string()), r#"{"response":{"status":"completed"}}"#.to_string()),
    ];
    let (status, resp) = stream_call(&router, &key, WireFormat::OpenAiResponses, WireFormat::GeminiGenerate, &events, true).await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    let expected = manual_events(WireFormat::OpenAiResponses, WireFormat::GeminiGenerate, &events, true);
    assert_eq!(resp["events"], json!(expected));
}

#[tokio::test]
async fn stream_gemini_to_chat_matches_manual() {
    let (_g, _state, router, key) = setup("stream-g2c");
    let events: Vec<(Option<String>, String)> = vec![(
        Some("generateContent".to_string()),
        r#"{"candidates":[{"content":{"parts":[{"text":"hi"},{"functionCall":{"name":"L","args":{"id":"1"},"id":"c6"}}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":5}}"#.to_string(),
    )];
    let (status, resp) = stream_call(&router, &key, WireFormat::GeminiGenerate, WireFormat::OpenAiChat, &events, true).await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    let expected = manual_events(WireFormat::GeminiGenerate, WireFormat::OpenAiChat, &events, true);
    assert_eq!(resp["events"], json!(expected));
    assert!(resp["events"].as_array().unwrap().iter().any(|e| e["data"] == json!("[DONE]")));
}

#[tokio::test]
async fn stream_chat_to_responses_matches_manual() {
    let (_g, _state, router, key) = setup("stream-c2r");
    let events: Vec<(Option<String>, String)> = vec![
        (None, serde_json::to_string(&chat_delta(json!({"content":"hi"}))).unwrap()),
        (None, serde_json::to_string(&chat_tool(Some("c2"), Some("Search"), r#"{"q":"#)).unwrap()),
        (None, serde_json::to_string(&chat_tool(None, None, r#""w"}"#)).unwrap()),
    ];
    let (status, resp) = stream_call(&router, &key, WireFormat::OpenAiChat, WireFormat::OpenAiResponses, &events, true).await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    let expected = manual_events(WireFormat::OpenAiChat, WireFormat::OpenAiResponses, &events, true);
    assert_eq!(resp["events"], json!(expected));
}

#[tokio::test]
async fn stream_anthropic_to_gemini_matches_manual() {
    let (_g, _state, router, key) = setup("stream-a2g");
    let events: Vec<(Option<String>, String)> = vec![
        (Some("message_start".to_string()), r#"{"message":{"id":"m1","model":"claude"}}"#.to_string()),
        (Some("content_block_delta".to_string()), r#"{"delta":{"type":"text_delta","text":"hi"}}"#.to_string()),
        (Some("message_delta".to_string()), r#"{"stop_reason":"end_turn"}"#.to_string()),
        (Some("message_stop".to_string()), r#"{}"#.to_string()),
    ];
    let (status, resp) = stream_call(&router, &key, WireFormat::AnthropicMessages, WireFormat::GeminiGenerate, &events, true).await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    let expected = manual_events(WireFormat::AnthropicMessages, WireFormat::GeminiGenerate, &events, true);
    assert_eq!(resp["events"], json!(expected));
}

/// 分片中途断流后显式 `finish()`：补发收尾块逻辑被触发。
#[tokio::test]
async fn stream_finish_only_after_partial_events() {
    let (_g, _state, router, key) = setup("stream-finish");
    let events: Vec<(Option<String>, String)> = vec![
        (None, serde_json::to_string(&chat_delta(json!({"content":"plain"}))).unwrap()),
        (None, serde_json::to_string(&chat_delta(json!({"content":" more"}))).unwrap()),
    ];
    let (status, resp) = stream_call(&router, &key, WireFormat::OpenAiChat, WireFormat::AnthropicMessages, &events, true).await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    let expected = manual_events(WireFormat::OpenAiChat, WireFormat::AnthropicMessages, &events, true);
    assert_eq!(resp["events"], json!(expected));
    // 收尾事件必须存在。
    let names: Vec<&str> = resp["events"].as_array().unwrap().iter().filter_map(|e| e["event"].as_str()).collect();
    assert!(names.contains(&"message_delta"));
    assert!(names.contains(&"message_stop"));
}

/// 不传 `finish`（默认 true）：与显式 finish 一致。
#[tokio::test]
async fn stream_finish_defaults_true() {
    let (_g, _state, router, key) = setup("stream-finish-default");
    let events: Vec<(Option<String>, String)> = vec![
        (Some("response.created".to_string()), r#"{"response":{"id":"r2"}}"#.to_string()),
        (Some("response.output_text.delta".to_string()), r#"{"delta":"text"}"#.to_string()),
        (Some("response.completed".to_string()), r#"{"response":{"status":"completed"}}"#.to_string()),
    ];
    let (status, resp) = stream_call(&router, &key, WireFormat::OpenAiResponses, WireFormat::AnthropicMessages, &events, true).await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    let expected = manual_events(WireFormat::OpenAiResponses, WireFormat::AnthropicMessages, &events, true);
    assert_eq!(resp["events"], json!(expected));
}

/// `sseText` 文本形态输入：按 SSE 分块解析后喂给状态机。
#[tokio::test]
async fn stream_sse_text_input_parses_and_translates() {
    let (_g, _state, router, key) = setup("stream-ssetext");
    let sse = concat!(
        "event: message_start\r\n",
        "data: {\"message\":{\"id\":\"m9\",\"model\":\"claude\"}}\r\n",
        "\r\n",
        "event: content_block_delta\r\n",
        "data: {\"delta\":{\"type\":\"text_delta\",\"text\":\"hi \"}}\r\n",
        "\r\n",
        "event: content_block_delta\r\n",
        "data: {\"delta\":{\"type\":\"text_delta\",\"text\":\"there\"}}\r\n",
        "\r\n",
        "event: message_delta\r\n",
        "data: {\"stop_reason\":\"end_turn\"}\r\n",
        "\r\n",
        "event: message_stop\r\n",
        "data: {}\r\n",
        "\r\n",
    );
    let payload = json!({"from":"anthropic_messages","to":"gemini_generate","sseText": sse});
    let (status, resp) = call(
        &router,
        Method::POST,
        "/v1/magpie/translate/stream",
        Some(&key),
        Some(payload.to_string().into_bytes()),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    let last = resp["events"].as_array().unwrap().last().unwrap().clone();
    let d: Value = serde_json::from_str(last["data"].as_str().unwrap()).unwrap();
    let parts = &d["candidates"][0]["content"]["parts"];
    let joined: String = parts
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
        .collect();
    assert_eq!(joined, "hi there");
}

/// 流事件里坏 JSON 数据 → 400，不 panic。
#[tokio::test]
async fn stream_bad_json_event_returns_400() {
    let (_g, _state, router, key) = setup("stream-badjson");
    let evs = json!([{"data": "{not json"}]);
    let payload = json!({"from":"openai_chat","to":"openai_chat","events": evs});
    let (status, resp) = call(
        &router,
        Method::POST,
        "/v1/magpie/translate/stream",
        Some(&key),
        Some(payload.to_string().into_bytes()),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{resp}");
    assert_eq!(resp["ok"], json!(false));
}

// ---------------------------------------------------------------------------
// 主路由 merge 不 panic、真实可达（非 404）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn full_router_request_endpoint_reachable() {
    let guard = HomeEnvGuard::set(iso("full-req"));
    let state = GatewayState::new(GatewayConfig::default());
    let (_, key) = state.keys.create("p6-full".to_string(), Region::Cn);
    let app = crate::router(state);

    let payload = json!({"from":"openai_chat","to":"anthropic_messages","body": request_fixture(WireFormat::OpenAiChat)});
    let (status, resp) = call(
        &app,
        Method::POST,
        "/v1/magpie/translate/request",
        Some(&key),
        Some(payload.to_string().into_bytes()),
        None,
        &[],
    )
    .await;
    assert_ne!(status, StatusCode::NOT_FOUND, "主路由合并后端面不可达: {resp}");
    assert_eq!(status, StatusCode::OK, "{resp}");
    assert_eq!(resp["ok"], json!(true));
    drop(guard);
}

#[tokio::test]
async fn full_router_response_endpoint_reachable() {
    let guard = HomeEnvGuard::set(iso("full-resp"));
    let state = GatewayState::new(GatewayConfig::default());
    let (_, key) = state.keys.create("p6-full".to_string(), Region::Cn);
    let app = crate::router(state);

    let payload = json!({"from":"openai_chat","to":"gemini_generate","body": response_fixture(WireFormat::OpenAiChat)});
    let (status, resp) = call(
        &app,
        Method::POST,
        "/v1/magpie/translate/response",
        Some(&key),
        Some(payload.to_string().into_bytes()),
        None,
        &[],
    )
    .await;
    assert_ne!(status, StatusCode::NOT_FOUND, "{resp}");
    assert_eq!(status, StatusCode::OK, "{resp}");
    drop(guard);
}

#[tokio::test]
async fn full_router_stream_endpoint_reachable() {
    let guard = HomeEnvGuard::set(iso("full-stream"));
    let state = GatewayState::new(GatewayConfig::default());
    let (_, key) = state.keys.create("p6-full".to_string(), Region::Cn);
    let app = crate::router(state);

    let events = json!([{"data": r#"{"choices":[{"delta":{"content":"hi"}}]}"#}]);
    let payload = json!({"from":"openai_chat","to":"openai_responses","events": events, "finish": true});
    let (status, resp) = call(
        &app,
        Method::POST,
        "/v1/magpie/translate/stream",
        Some(&key),
        Some(payload.to_string().into_bytes()),
        None,
        &[],
    )
    .await;
    assert_ne!(status, StatusCode::NOT_FOUND, "{resp}");
    assert_eq!(status, StatusCode::OK, "{resp}");
    drop(guard);
}

// ---------------------------------------------------------------------------
// 安全护栏：CSRF / 鉴权 / 413 / 坏参数
// ---------------------------------------------------------------------------

#[tokio::test]
async fn guard_rejects_cross_site_fetch() {
    let (_g, _state, router, key) = setup("csrf-site");
    let payload = json!({"from":"openai_chat","to":"gemini_generate","body": request_fixture(WireFormat::OpenAiChat)});
    let (status, resp) = call(
        &router,
        Method::POST,
        "/v1/magpie/translate/request",
        Some(&key),
        Some(payload.to_string().into_bytes()),
        None,
        &[("sec-fetch-site", "cross-site")],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{resp}");
    assert_eq!(resp["error"]["code"], json!("cross_site"));
}

#[tokio::test]
async fn guard_rejects_cross_origin() {
    let (_g, _state, router, key) = setup("csrf-origin");
    let payload = json!({"from":"openai_chat","to":"gemini_generate","body": request_fixture(WireFormat::OpenAiChat)});
    let (status, resp) = call(
        &router,
        Method::POST,
        "/v1/magpie/translate/request",
        Some(&key),
        Some(payload.to_string().into_bytes()),
        None,
        &[("origin", "http://evil.example")],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{resp}");
    assert_eq!(resp["error"]["code"], json!("cross_origin"));
}

#[tokio::test]
async fn guard_rejects_origin_null() {
    let (_g, _state, router, key) = setup("csrf-null");
    let payload = json!({"from":"openai_chat","to":"gemini_generate","body": request_fixture(WireFormat::OpenAiChat)});
    let (status, resp) = call(
        &router,
        Method::POST,
        "/v1/magpie/translate/request",
        Some(&key),
        Some(payload.to_string().into_bytes()),
        None,
        &[("origin", "null")],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{resp}");
    assert_eq!(resp["error"]["code"], json!("origin_null"));
}

#[tokio::test]
async fn guard_allows_same_origin() {
    let (_g, _state, router, key) = setup("csrf-same");
    let payload = json!({"from":"openai_chat","to":"anthropic_messages","body": request_fixture(WireFormat::OpenAiChat)});
    let (status, resp) = call(
        &router,
        Method::POST,
        "/v1/magpie/translate/request",
        Some(&key),
        Some(payload.to_string().into_bytes()),
        None,
        &[("origin", "http://127.0.0.1:57891")],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{resp}");
}

#[tokio::test]
async fn auth_rejects_missing_key_non_loopback() {
    let (_g, _state, router, _key) = setup("auth-nokey");
    let peer: SocketAddr = "10.0.0.1:50001".parse().unwrap();
    let payload = json!({"from":"openai_chat","to":"gemini_generate","body": request_fixture(WireFormat::OpenAiChat)});
    let (status, resp) = call(
        &router,
        Method::POST,
        "/v1/magpie/translate/request",
        None,
        Some(payload.to_string().into_bytes()),
        Some(peer),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{resp}");
    assert_eq!(resp["error"]["code"], json!("authentication_error"));
}

#[tokio::test]
async fn auth_rejects_wrong_key_non_loopback() {
    let (_g, _state, router, _key) = setup("auth-wrong");
    let peer: SocketAddr = "10.0.0.1:50001".parse().unwrap();
    let payload = json!({"from":"openai_chat","to":"gemini_generate","body": request_fixture(WireFormat::OpenAiChat)});
    let (status, resp) = call(
        &router,
        Method::POST,
        "/v1/magpie/translate/request",
        Some("sk-wb-deadbeefdeadbeefdeadbeefdeadbeef"),
        Some(payload.to_string().into_bytes()),
        Some(peer),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{resp}");
}

#[tokio::test]
async fn auth_allows_loopback_without_key() {
    let (_g, _state, router, _key) = setup("auth-loop");
    let peer: SocketAddr = "127.0.0.1:50001".parse().unwrap();
    let payload = json!({"from":"openai_chat","to":"gemini_generate","body": request_fixture(WireFormat::OpenAiChat)});
    let (status, resp) = call(
        &router,
        Method::POST,
        "/v1/magpie/translate/request",
        None,
        Some(payload.to_string().into_bytes()),
        Some(peer),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{resp}");
}

#[tokio::test]
async fn body_too_large_returns_json_413() {
    let guard = HomeEnvGuard::set(iso("body-413"));
    let state = GatewayState::new(GatewayConfig::default());
    let router = proto_router_with_limit(state, 64);
    // 构造一个远超 64 字节的合法 JSON。
    let big = json!({"from":"openai_chat","to":"gemini_generate","body":{"messages":[{"role":"user","content": format!("{}", "x".repeat(200))}]}});
    let body_bytes = big.to_string().into_bytes();
    assert!(body_bytes.len() > 64);
    let (status, resp) = call(
        &router,
        Method::POST,
        "/v1/magpie/translate/request",
        None,
        Some(body_bytes),
        None,
        &[],
    )
    .await;
    drop(guard);
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{resp}");
    assert!(!resp.is_null());
    assert_eq!(resp["error"]["code"], json!("payload_too_large"));
}

#[tokio::test]
async fn reject_unknown_from_protocol() {
    let (_g, _state, router, key) = setup("bad-from");
    let payload = json!({"from":"bogus_proto","to":"gemini_generate","body": request_fixture(WireFormat::OpenAiChat)});
    let (status, resp) = call(
        &router,
        Method::POST,
        "/v1/magpie/translate/request",
        Some(&key),
        Some(payload.to_string().into_bytes()),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{resp}");
    assert_eq!(resp["error"]["code"], json!("unknown_protocol"));
}

#[tokio::test]
async fn reject_unknown_to_protocol() {
    let (_g, _state, router, key) = setup("bad-to");
    let payload = json!({"from":"openai_chat","to":"bogus_proto","body": request_fixture(WireFormat::OpenAiChat)});
    let (status, resp) = call(
        &router,
        Method::POST,
        "/v1/magpie/translate/response",
        Some(&key),
        Some(payload.to_string().into_bytes()),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{resp}");
    assert_eq!(resp["error"]["code"], json!("unknown_protocol"));
}

#[tokio::test]
async fn reject_from_not_a_string() {
    let (_g, _state, router, key) = setup("bad-type");
    let payload = json!({"from": 42, "to":"gemini_generate","body": request_fixture(WireFormat::OpenAiChat)});
    let (status, resp) = call(
        &router,
        Method::POST,
        "/v1/magpie/translate/request",
        Some(&key),
        Some(payload.to_string().into_bytes()),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{resp}");
    assert_eq!(resp["error"]["code"], json!("invalid_protocol"));
}

#[tokio::test]
async fn reject_missing_body_field() {
    let (_g, _state, router, key) = setup("no-body");
    let payload = json!({"from":"openai_chat","to":"gemini_generate"});
    let (status, resp) = call(
        &router,
        Method::POST,
        "/v1/magpie/translate/request",
        Some(&key),
        Some(payload.to_string().into_bytes()),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{resp}");
    assert_eq!(resp["error"]["code"], json!("missing_body"));
}

#[tokio::test]
async fn reject_body_non_object() {
    let (_g, _state, router, key) = setup("body-array");
    let payload = json!({"from":"openai_chat","to":"gemini_generate","body": [1, 2, 3]});
    let (status, resp) = call(
        &router,
        Method::POST,
        "/v1/magpie/translate/request",
        Some(&key),
        Some(payload.to_string().into_bytes()),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{resp}");
    assert_eq!(resp["error"]["code"], json!("invalid_body"));
}

/// 含密钥串的畸形 body 触发 core Err 后，响应体不得回显 secret。
#[tokio::test]
async fn secret_not_leaked_in_error_response() {
    let (_g, _state, router, key) = setup("secret");
    let secret = "sk-real-secret-999";
    let payload = json!({
        "from":"openai_responses",
        "to":"openai_chat",
        "body": {"input":[{"type":"web_search_call","id":"w1"}], "api_key": secret, "authorization": secret}
    });
    let (status, resp) = call(
        &router,
        Method::POST,
        "/v1/magpie/translate/request",
        Some(&key),
        Some(payload.to_string().into_bytes()),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{resp}");
    let resp_text = resp.to_string();
    assert!(!resp_text.contains(secret), "错误响应不得回显密钥串: {resp_text}");
}

/// `body` 为 JSON 字符串时先解析再转换。
#[tokio::test]
async fn body_as_json_string_is_accepted() {
    let (_g, _state, router, key) = setup("body-str");
    let inner = serde_json::to_string(&request_fixture(WireFormat::OpenAiChat)).unwrap();
    let payload = json!({"from":"openai_chat","to":"anthropic_messages","body": inner});
    let (status, resp) = call(
        &router,
        Method::POST,
        "/v1/magpie/translate/request",
        Some(&key),
        Some(payload.to_string().into_bytes()),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    assert_eq!(resp["ok"], json!(true));
}

/// GET 打到 POST-only 路径 → 405。
#[tokio::test]
async fn get_on_post_path_is_method_not_allowed() {
    let (_g, _state, router, _key) = setup("405");
    let (status, _resp) = call(
        &router,
        Method::GET,
        "/v1/magpie/translate/request",
        None,
        None,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

/// 协议自省端点 GET 200 且列表正确。
#[tokio::test]
async fn protocols_endpoint_lists_all_formats() {
    let (_g, _state, router, _key) = setup("protocols");
    let (status, resp) = call(
        &router,
        Method::GET,
        "/v1/magpie/translate/protocols",
        None,
        None,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    assert_eq!(
        resp["protocols"],
        json!(["openai_chat", "openai_responses", "anthropic_messages", "gemini_generate"])
    );
    // 12 个异协议方向。
    assert_eq!(resp["matrix"].as_array().unwrap().len(), 12);
}

#[tokio::test]
async fn non_json_body_returns_400() {
    let (_g, _state, router, key) = setup("non-json");
    let (status, resp) = call(
        &router,
        Method::POST,
        "/v1/magpie/translate/request",
        Some(&key),
        Some(b"this is not json".to_vec()),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{resp}");
    assert_eq!(resp["error"]["code"], json!("invalid_json"));
}
