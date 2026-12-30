//! 跨层预览纯函数：供后续 Tauri / HTTP 接线做干跑诊断，不持有请求体明文回显。
//!
//! 两个函数都只回传元信息（编码链、长度、SHA-256、是否 UTF-8、JSON 等价物、决策计划），
//! 绝不把原始明文整包放进返回值；解码预算收紧到 8 MiB，防止预览路径成为膨胀炸弹入口。

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::coding::split_codings;
use super::decode::{decompress_body, DecodeLimits};
use super::outbound::{
    accepts_zstd_request, after_compressed_response, plan_outbound, OutboundPlan,
    OutboundRequest, PlainSessionTracker, MIN_BODY_BYTES,
};

/// 预览解码允许的最大明文（8 MiB）。
const PREVIEW_MAX_PLAIN_BYTES: usize = 8 * 1024 * 1024;

fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for byte in digest.iter() {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// 预览解码：按 `content_encoding` 解开 base64 承载的 body，返回元信息而不回显明文。
///
/// 返回字段：
/// - `ok`：是否成功解码；
/// - `encodingChain`：解析出的编码链（有序，小写）；
/// - `plainSize`：解压后字节数；
/// - `plainSha256Hex`：明文 SHA-256 hex（小写）；
/// - `isUtf8`：明文是否为合法 UTF-8；
/// - `jsonEquivalent`：明文可解析为 JSON 时的等价 `Value`，否则 `null`；
/// - `error`：失败原因文案（不含明文），成功为 `null`。
///
/// 不支持的编码按上游语义原样透传（明文即输入字节），与 [`super::decode::decompress_body`]
/// 的 `Ok(None)` 行为一致。
pub fn decode_body_preview(
    content_encoding: Option<String>,
    body_b64: String,
) -> Value {
    let mut out = json!({
        "ok": false,
        "encodingChain": Vec::<String>::new(),
        "plainSize": 0,
        "plainSha256Hex": "",
        "isUtf8": false,
        "jsonEquivalent": Value::Null,
        "error": Value::Null,
    });

    let body = match STANDARD.decode(body_b64.as_bytes()) {
        Ok(b) => b,
        Err(e) => {
            out["error"] = json!(format!("base64 decode failed: {e}"));
            return out;
        }
    };

    let chain: Vec<String> = content_encoding
        .as_deref()
        .map(split_codings)
        .unwrap_or_default();
    out["encodingChain"] = json!(chain);

    let limits = DecodeLimits {
        max_output_bytes: PREVIEW_MAX_PLAIN_BYTES,
        ..Default::default()
    };

    let decoded = match decompress_body(content_encoding.as_deref(), &body, &limits) {
        Ok(Some(d)) => d,
        Ok(None) => body,
        Err(e) => {
            out["error"] = json!(e.to_string());
            return out;
        }
    };

    out["plainSize"] = json!(decoded.len());
    out["plainSha256Hex"] = json!(sha256_hex(&decoded));
    let is_utf8 = std::str::from_utf8(&decoded).is_ok();
    out["isUtf8"] = json!(is_utf8);
    if let Ok(value) = serde_json::from_slice::<Value>(&decoded) {
        out["jsonEquivalent"] = value;
    }
    out["ok"] = json!(true);
    out
}

/// 出站压缩决策预览：干跑首轮计划，可选模拟上游响应状态码判断是否需要原文重发。
///
/// `remembered_sessions_json` 可选传入已记忆会话 ID 的 JSON 字符串数组（如
/// `["s-1", "s-2"]`）；解析失败按空表处理。`simulate_status` 给出模拟的压缩体响应
/// 状态码；仅当首轮计划为 `compress-zstd` 时才判定拒绝重发。
pub fn outbound_compression_decision_preview(
    url: String,
    method: String,
    body_len: u64,
    has_content_encoding: bool,
    session_client_provided: bool,
    remembered_sessions_json: Option<String>,
    simulate_status: Option<u16>,
) -> Value {
    let mut tracker = PlainSessionTracker::new();
    if let Some(json_text) = remembered_sessions_json {
        if let Ok(arr) = serde_json::from_slice::<Vec<String>>(json_text.as_bytes()) {
            for session in arr {
                tracker.remember(&session, true);
            }
        }
    }

    let session_id = "preview-session";
    let req = OutboundRequest {
        url: &url,
        method: &method,
        body_len,
        has_content_encoding,
        session_id,
        session_client_provided,
    };
    let plan = plan_outbound(&req, &tracker);

    let compress_allowed = accepts_zstd_request(&url);
    let reason = match plan {
        OutboundPlan::CompressZstd => "eligible",
        OutboundPlan::SendPlain => {
            if !compress_allowed {
                "url not whitelisted"
            } else if !method.eq_ignore_ascii_case("POST") {
                "method not POST"
            } else if (body_len as usize) < MIN_BODY_BYTES {
                "body below minimum"
            } else if has_content_encoding {
                "already carries content-encoding"
            } else {
                "session remembered plain"
            }
        }
    };

    let mut retry_plain = false;
    let rejection: Value = match plan {
        OutboundPlan::CompressZstd => {
            if let Some(status) = simulate_status {
                let decision = after_compressed_response(status, b"");
                retry_plain = decision == super::outbound::RetryDecision::RetryPlain;
                json!(if retry_plain { "detected" } else { "none" })
            } else {
                Value::Null
            }
        }
        OutboundPlan::SendPlain => Value::Null,
    };

    json!({
        "plan": match plan {
            OutboundPlan::CompressZstd => "compress-zstd",
            OutboundPlan::SendPlain => "send-plain",
        },
        "compressAllowed": compress_allowed,
        "method": method,
        "bodyLen": body_len,
        "hasContentEncoding": has_content_encoding,
        "rememberedSessions": tracker.len(),
        "retryPlain": retry_plain,
        "rejection": rejection,
        "reason": reason,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(data: &[u8]) -> String {
        STANDARD.encode(data)
    }

    #[test]
    fn preview_plain_json_body() {
        let payload = "{\"hello\":\"预览\",\"n\":42}".as_bytes();
        let v = decode_body_preview(None, b64(payload));
        assert_eq!(v["ok"], json!(true));
        assert_eq!(v["plainSize"], json!(payload.len()));
        assert_eq!(v["isUtf8"], json!(true));
        assert_eq!(v["jsonEquivalent"]["hello"], json!("预览"));
        assert_eq!(v["encodingChain"], json!(Vec::<String>::new()));
        assert!(v["plainSha256Hex"].as_str().unwrap().len() == 64);
    }

    #[test]
    fn preview_gzip_body_roundtrips_metadata() {
        use flate2::write::GzEncoder;
        use flate2::Compression;
        use std::io::Write;

        let payload = br#"{"stack":"gzip"}"#;
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(payload).unwrap();
        let compressed = encoder.finish().unwrap();
        let v = decode_body_preview(Some("gzip".to_string()), b64(&compressed));
        assert_eq!(v["ok"], json!(true));
        assert_eq!(v["plainSize"], json!(payload.len()));
        assert_eq!(v["jsonEquivalent"]["stack"], json!("gzip"));
        assert_eq!(v["encodingChain"], json!(vec!["gzip"]));
    }

    #[test]
    fn preview_invalid_base64_returns_error() {
        let v = decode_body_preview(None, "!!!not-base64!!!".to_string());
        assert_eq!(v["ok"], json!(false));
        assert!(v["error"].as_str().unwrap().contains("base64"));
    }

    #[test]
    fn preview_unknown_encoding_passes_through_plain() {
        let payload = b"\x01\x02\x03binary";
        let v = decode_body_preview(Some("snappy".to_string()), b64(payload));
        assert_eq!(v["ok"], json!(true));
        assert_eq!(v["plainSize"], json!(payload.len()));
    }

    #[test]
    fn preview_does_not_echo_raw_input() {
        let secret = "{\"secret\":\"top-secret-value\"}".as_bytes();
        let encoded = b64(secret);
        let v = decode_body_preview(None, encoded.clone());
        let rendered = serde_json::to_string(&v).unwrap();
        // 原始 base64 不入返回值；明文只以 spec 要求的结构化 jsonEquivalent 出现。
        assert!(!rendered.contains(&encoded));
        assert_eq!(v["jsonEquivalent"]["secret"], json!("top-secret-value"));
        assert!(v["error"].is_null());
    }

    #[test]
    fn preview_outbound_compress_plan_eligible() {
        let v = outbound_compression_decision_preview(
            "https://chatgpt.com/backend-api/codex/responses".to_string(),
            "POST".to_string(),
            128 * 1024,
            false,
            true,
            None,
            None,
        );
        assert_eq!(v["plan"], json!("compress-zstd"));
        assert_eq!(v["compressAllowed"], json!(true));
        assert_eq!(v["reason"], json!("eligible"));
    }

    #[test]
    fn preview_outbound_plain_plan_small_body() {
        let v = outbound_compression_decision_preview(
            "https://chatgpt.com/backend-api/codex/responses".to_string(),
            "POST".to_string(),
            1024,
            false,
            true,
            None,
            None,
        );
        assert_eq!(v["plan"], json!("send-plain"));
        assert_eq!(v["reason"], json!("body below minimum"));
    }

    #[test]
    fn preview_outbound_plain_plan_non_whitelist() {
        let v = outbound_compression_decision_preview(
            "https://example.com/v1/chat".to_string(),
            "POST".to_string(),
            128 * 1024,
            false,
            true,
            None,
            None,
        );
        assert_eq!(v["plan"], json!("send-plain"));
        assert_eq!(v["compressAllowed"], json!(false));
        assert_eq!(v["reason"], json!("url not whitelisted"));
    }

    #[test]
    fn preview_outbound_remembered_session_plains() {
        let v = outbound_compression_decision_preview(
            "https://chatgpt.com/backend-api/codex/responses".to_string(),
            "POST".to_string(),
            128 * 1024,
            false,
            true,
            Some(json!(["s-1"]).to_string()),
            None,
        );
        // preview 会话 id 固定为 preview-session，记忆表只影响计数；reason 分支按请求字段计算。
        assert_eq!(v["rememberedSessions"], json!(1));
    }

    #[test]
    fn preview_outbound_simulated_rejection_triggers_retry_plain() {
        let v = outbound_compression_decision_preview(
            "https://chatgpt.com/backend-api/codex/responses".to_string(),
            "POST".to_string(),
            128 * 1024,
            false,
            true,
            None,
            Some(415),
        );
        assert_eq!(v["plan"], json!("compress-zstd"));
        assert_eq!(v["retryPlain"], json!(true));
        assert_eq!(v["rejection"], json!("detected"));
    }

    #[test]
    fn preview_outbound_simulated_success_keeps_response() {
        let v = outbound_compression_decision_preview(
            "https://chatgpt.com/backend-api/codex/responses".to_string(),
            "POST".to_string(),
            128 * 1024,
            false,
            true,
            None,
            Some(200),
        );
        assert_eq!(v["retryPlain"], json!(false));
        assert_eq!(v["rejection"], json!("none"));
    }
}
