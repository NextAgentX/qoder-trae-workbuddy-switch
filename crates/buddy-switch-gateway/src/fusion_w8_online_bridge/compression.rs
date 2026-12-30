//! 入站压缩解压中间件。
//!
//! 复用 core `fusion_wire_compression::decode` 的有界解压：输出预算 8 MiB、膨胀比熔断、
//! 堆叠编码逆序剥离。坏流 / 截断 / 不支持编码 → 400；超输出预算 → 413；不 panic。

use axum::body::Body;
use axum::extract::Request;
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use buddy_switch_core::modules::fusion_wire_compression::decode::{
    decompress_body, DecodeError, DecodeLimits,
};

/// 本端面解压输出预算：8 MiB（超出按压缩炸弹拒绝 413）。
const MAX_DECOMPRESSED_BYTES: usize = 8 * 1024 * 1024;

/// 入站解压中间件：`Content-Encoding` 缺失 / `identity` 直通；其余先有界解压再放行。
pub async fn compression_inbound_mw(req: Request, next: Next) -> Response {
    let encoding = req
        .headers()
        .get(header::CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase());

    let (mut parts, body) = req.into_parts();
    let body = match axum::body::to_bytes(
        body,
        MAX_DECOMPRESSED_BYTES.saturating_add(1),
    )
    .await
    {
        Ok(b) if b.len() <= MAX_DECOMPRESSED_BYTES => b,
        Ok(_) => return payload_too_large(),
        Err(_) => return decode_failure("请求体读取失败：连接被中断或数据不完整"),
    };

    match decode_inbound(encoding.as_deref(), &body) {
        Ok(decoded) => {
            // 解压后移除 Content-Encoding / 陈旧 Content-Length，按解压后字节重建。
            parts.headers.remove(header::CONTENT_ENCODING);
            parts.headers.remove(header::CONTENT_LENGTH);
            parts
                .headers
                .insert(header::CONTENT_LENGTH, HeaderValue::from(decoded.len()));
            let rebuilt = Request::from_parts(parts, Body::from(decoded));
            next.run(rebuilt).await
        }
        Err(resp) => resp,
    }
}

/// 有界解压纯函数：供中间件与本模块测试共用。
///
/// 返回解压后的明文；失败时返回可直接下发的 JSON 错误响应。
pub(crate) fn decode_inbound(
    encoding: Option<&str>,
    body: &[u8],
) -> Result<Vec<u8>, Response> {
    let Some(encoding) = encoding else {
        return Ok(body.to_vec());
    };
    if encoding == "identity" {
        return Ok(body.to_vec());
    }

    let limits = DecodeLimits {
        max_output_bytes: MAX_DECOMPRESSED_BYTES,
        ..DecodeLimits::default()
    };
    match decompress_body(Some(encoding), body, &limits) {
        Ok(None) => Err(decode_failure(&format!("不支持的内容编码：{encoding}"))),
        Ok(Some(decoded)) => Ok(decoded),
        Err(DecodeError::TooLarge { .. }) => Err(payload_too_large()),
        Err(DecodeError::Io(e)) => Err(decode_failure(&format!("压缩流损坏或截断：{e}"))),
        Err(DecodeError::UnsupportedEncoding(c)) => {
            Err(decode_failure(&format!("不支持的内容编码：{c}")))
        }
    }
}

fn decode_failure(message: &str) -> Response {
    (
        StatusCode::BAD_REQUEST,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        serde_json::json!({
            "ok": false,
            "error": { "code": "invalid_compressed_body", "message": message },
        })
        .to_string(),
    )
        .into_response()
}

fn payload_too_large() -> Response {
    (
        StatusCode::PAYLOAD_TOO_LARGE,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        serde_json::json!({
            "ok": false,
            "error": {
                "code": "payload_too_large",
                "message": "解压后请求体超过 8 MiB 上限，已被拒绝",
            },
        })
        .to_string(),
    )
        .into_response()
}
