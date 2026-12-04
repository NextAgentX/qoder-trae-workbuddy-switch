use buddy_switch_core::modules::trae::variant::TraeVariant;
use buddy_switch_gateway::protocol::responses;
use buddy_switch_gateway::trae::payload::prepare_llm_chat_body;
use serde_json::{json, Value};

#[test]
fn responses_translation_keeps_multiturn_text_images_and_latest_instruction() {
    let long_history = "older context from the conversation. ".repeat(20_000);
    let request = json!({
        "model": "m",
        "instructions": "Follow the current project rules.",
        "input": [
            {
                "type": "message",
                "role": "user",
                "content": [
                    {"type": "input_text", "text": long_history},
                    {"type": "input_image", "image_url": "data:image/png;base64,OLD_IMAGE"}
                ]
            },
            {"type": "message", "role": "assistant", "content": "The screenshot shows a red button."},
            {
                "type": "message",
                "role": "user",
                "content": [
                    {"type": "input_text", "text": "Latest instruction: compare it with the new screenshot."},
                    {"type": "input_image", "image_url": {"url": "https://example.test/new.png"}}
                ]
            }
        ]
    });

    let upstream = responses::to_upstream_request(&request);
    let messages = upstream["messages"].as_array().expect("upstream messages");
    assert_eq!(
        messages.len(),
        4,
        "system plus all three conversation turns: {messages:?}"
    );
    assert_eq!(
        messages[0],
        json!({"role":"system", "content":"Follow the current project rules."})
    );
    assert_eq!(messages[1]["role"], "user");
    assert_eq!(messages[1]["content"][0]["text"], long_history);
    assert_eq!(
        messages[1]["content"][1]["image_url"]["url"],
        "data:image/png;base64,OLD_IMAGE"
    );
    assert_eq!(
        messages[2],
        json!({"role":"assistant", "content":"The screenshot shows a red button."})
    );
    assert_eq!(
        messages[3]["content"][0]["text"],
        "Latest instruction: compare it with the new screenshot."
    );
    assert_eq!(
        messages[3]["content"][1]["image_url"]["url"],
        "https://example.test/new.png"
    );
}

#[test]
fn chat_upstream_payload_keeps_multiturn_text_images_and_latest_instruction() {
    let long_history = "older context from the conversation. ".repeat(20_000);
    let request = json!({
        "model": "m",
        "messages": [
            {
                "role": "user",
                "content": [
                    {"type": "text", "text": long_history},
                    {"type": "image_url", "image_url": {"url": "data:image/png;base64,OLD_IMAGE"}}
                ]
            },
            {"role": "assistant", "content": "The screenshot shows a red button."},
            {
                "role": "user",
                "content": [
                    {"type": "text", "text": "Latest instruction: compare it with the new screenshot."},
                    {"type": "image_url", "image_url": {"url": "https://example.test/new.png"}}
                ]
            }
        ]
    });

    let bytes = prepare_llm_chat_body(
        &serde_json::to_vec(&request).expect("serialize Chat request"),
        TraeVariant::TraeWork,
        "m",
        "uid",
        "device",
        "machine",
        false,
    );
    let upstream: Value = serde_json::from_slice(&bytes).expect("upstream JSON");
    let messages = upstream["messages"].as_array().expect("upstream messages");
    assert_eq!(
        messages.len(),
        3,
        "all conversation turns must reach upstream: {messages:?}"
    );
    assert_eq!(messages[0]["content"][0]["text"], long_history);
    assert_eq!(
        messages[0]["content"][1]["image_url"]["url"],
        "data:image/png;base64,OLD_IMAGE"
    );
    assert_eq!(
        messages[1]["content"][0]["text"],
        "The screenshot shows a red button."
    );
    assert_eq!(
        messages[2]["content"][0]["text"],
        "Latest instruction: compare it with the new screenshot."
    );
    assert_eq!(
        messages[2]["content"][1]["image_url"]["url"],
        "https://example.test/new.png"
    );
}
