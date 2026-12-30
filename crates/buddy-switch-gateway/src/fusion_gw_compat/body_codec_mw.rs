//! COMP-13 请求体解码 / 出站编码协商（移植 cc-switch `content_encoding.rs` /
//! `forwarder/request_compression.rs`）。
//!
//! 解码算法、炸弹防护与错误类型全部复用 core 纯库
//! [`buddy_switch_core::modules::fusion_compression`]；本模块只做 HTTP 层适配：
//! - [`decode_incoming`]：按 `Content-Encoding` 列表逆序剥离（纯函数，便于单测）；
//! - [`decode_incoming_middleware`]：axum 中间件，解码后剥掉 `Content-Encoding`、
//!   重写 `Content-Length`；
//! - [`apply_outbound_encoding`]：出站按 `Accept-Encoding` 协商重压缩，正确更新
//!   `Content-Encoding` / `Content-Length` 头；协商为 identity 时移除编码头。
//!
//! 未知编码不在此层静默放行：解码失败统一返回错误信封，由调用方映射 413 / 422。

use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use buddy_switch_core::modules::fusion_compression::{
    ContentCoding, CompressionError, DecodeLimits, decode_chain, encode_one, negotiate_outbound,
};

/// 本网关可出站重压缩的编码集合（协商按客户端 `Accept-Encoding` 顺序挑选）。
pub const DEFAULT_OUTBOUND_SUPPORTED: [ContentCoding; 4] = [
    ContentCoding::Gzip,
    ContentCoding::Br,
    ContentCoding::Zstd,
    ContentCoding::Deflate,
];

/// 解码请求体（纯函数）。`content_encoding` 为 `Content-Encoding` 头原始值；
/// 缺省视为 identity，原样返回。
pub fn decode_incoming(
    content_encoding: Option<&str>,
    body: &[u8],
) -> Result<Vec<u8>, CompressionError> {
    let Some(value) = content_encoding.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(body.to_vec());
    };
    let codings = ContentCoding::parse_header(value)?;
    if codings.is_empty() {
        return Ok(body.to_vec());
    }
    decode_chain(&codings, body, &DecodeLimits::default())
}

/// 解码错误 → 网关错误信封响应。
pub fn compression_error_response(err: CompressionError) -> Response {
    let (status, code) = match &err {
        CompressionError::UnsupportedCoding(_) => (
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "err.compression.unsupported_coding",
        ),
        CompressionError::OutputTooLarge | CompressionError::ExpansionTooLarge => {
            (StatusCode::PAYLOAD_TOO_LARGE, "err.compression.bomb_rejected")
        }
        CompressionError::Malformed(_) => (StatusCode::UNPROCESSABLE_ENTITY, "err.compression.malformed"),
        CompressionError::Io(_) => (StatusCode::INTERNAL_SERVER_ERROR, "err.compression.io"),
    };
    let body = serde_json::json!({
        "error": {
            "message": err.to_string(),
            "type": "compression_error",
            "code": code,
        }
    });
    (
        status,
        [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
        body.to_string(),
    )
        .into_response()
}

/// axum 中间件：解码带 `Content-Encoding` 的请求体。
///
/// 解码成功后：移除 `Content-Encoding`，把 `Content-Length` 改写为解码后字节数；
/// 解码失败返回 413 / 422 错误信封，不进入下游处理器。
pub async fn decode_incoming_middleware(req: axum::extract::Request, next: Next) -> Response {
    let encoding = req
        .headers()
        .get(header::CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| v.to_string());

    let Some(encoding) = encoding else {
        return next.run(req).await;
    };

    // 先拆 parts 再读 body，避免 body 移动后无法复用请求头。
    let (mut parts, body) = req.into_parts();
    // 读取上限取解码硬顶；解码后体积由 core 库二次校验。
    let limits = DecodeLimits::default();
    let bytes = match to_bytes(body, limits.max_output_bytes).await {
        Ok(b) => b,
        Err(e) => {
            return compression_error_response(CompressionError::Io(e.to_string()));
        }
    };

    match decode_incoming(Some(&encoding), &bytes) {
        Ok(decoded) => {
            parts.headers.remove(header::CONTENT_ENCODING);
            parts.headers.insert(
                header::CONTENT_LENGTH,
                HeaderValue::from(decoded.len()),
            );
            let rebuilt = axum::extract::Request::from_parts(parts, Body::from(decoded));
            next.run(rebuilt).await
        }
        Err(err) => compression_error_response(err),
    }
}

/// 出站编码协商 + 重压缩。
///
/// 读取 `Accept-Encoding`，从 `supported` 中挑选第一种可出站编码；协商为 identity
/// 时返回明文并移除调用方后续要清理的编码头标记。返回 `(encoded, negotiated)`。
pub fn apply_outbound_encoding(
    headers: &HeaderMap,
    plain: &[u8],
    supported: &[ContentCoding],
) -> Result<(Vec<u8>, ContentCoding), CompressionError> {
    let accept = headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok());
    let chosen = negotiate_outbound(accept.unwrap_or(""), supported);
    let encoded = encode_one(chosen, plain)?;
    Ok((encoded, chosen))
}

/// 把出站响应头按协商结果写好：编码非 identity 时设 `Content-Encoding` 并把
/// `Content-Length` 改为压缩后长度；identity 时移除 `Content-Encoding`。
pub fn write_outbound_headers(
    headers: &mut HeaderMap,
    chosen: ContentCoding,
    encoded_len: usize,
) {
    match chosen {
        ContentCoding::Identity => {
            headers.remove(header::CONTENT_ENCODING);
        }
        coding => {
            headers.insert(
                header::CONTENT_ENCODING,
                HeaderValue::from_static(coding.header_value()),
            );
        }
    }
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(encoded_len));
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use buddy_switch_core::modules::fusion_compression::encode_one;
    use tower::ServiceExt;

    #[test]
    fn decode_incoming_plain_when_no_encoding() {
        let body = b"{}";
        assert_eq!(decode_incoming(None, body).unwrap(), body);
        assert_eq!(decode_incoming(Some(""), body).unwrap(), body);
    }

    #[test]
    fn decode_incoming_br_body() {
        let plain = r#"{"query":"今天上海天气","limit":5}"#;
        let encoded = encode_one(ContentCoding::Br, plain.as_bytes()).unwrap();
        let decoded = decode_incoming(Some("br"), &encoded).unwrap();
        assert_eq!(decoded, plain.as_bytes());
    }

    #[test]
    fn decode_incoming_unknown_coding_rejected() {
        match decode_incoming(Some("bzip2"), b"x") {
            Err(CompressionError::UnsupportedCoding(t)) => assert_eq!(t, "bzip2"),
            other => panic!("expected UnsupportedCoding, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn middleware_decodes_br_request_and_strips_header() {
        async fn echo_body(req: axum::extract::Request) -> Response {
            let bytes = to_bytes(req.into_body(), 1 << 20).await.unwrap();
            Response::new(Body::from(bytes))
        }
        let app = axum::Router::new()
            .route("/echo", axum::routing::post(echo_body))
            .route_layer(axum::middleware::from_fn(decode_incoming_middleware));

        let plain = r#"{"hello":"世界"}"#;
        let encoded = encode_one(ContentCoding::Br, plain.as_bytes()).unwrap();
        let req = Request::builder()
            .method("POST")
            .uri("/echo")
            .header(header::CONTENT_ENCODING, "br")
            .body(Body::from(encoded))
            .unwrap();

        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = to_bytes(res.into_body(), 1 << 20).await.unwrap();
        assert_eq!(body.as_ref(), plain.as_bytes());
    }

    #[tokio::test]
    async fn middleware_unknown_coding_returns_415() {
        async fn echo_body(_req: axum::extract::Request) -> Response {
            Response::new(Body::from("should-not-reach"))
        }
        let app = axum::Router::new()
            .route("/echo", axum::routing::post(echo_body))
            .route_layer(axum::middleware::from_fn(decode_incoming_middleware));

        let req = Request::builder()
            .method("POST")
            .uri("/echo")
            .header(header::CONTENT_ENCODING, "bzip2")
            .body(Body::from(vec![1, 2, 3]))
            .unwrap();
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }

    #[test]
    fn outbound_negotiation_and_headers() {
        let plain = "重复内容用于压缩测试 ".repeat(64);
        let mut headers = HeaderMap::new();
        headers.insert(header::ACCEPT_ENCODING, HeaderValue::from_static("gzip, br"));
        let (encoded, chosen) =
            apply_outbound_encoding(&headers, plain.as_bytes(), &DEFAULT_OUTBOUND_SUPPORTED).unwrap();
        assert_eq!(chosen, ContentCoding::Gzip);
        let mut out = HeaderMap::new();
        write_outbound_headers(&mut out, chosen, encoded.len());
        assert_eq!(
            out.get(header::CONTENT_ENCODING).unwrap(),
            HeaderValue::from_static("gzip")
        );
        assert_eq!(
            out.get(header::CONTENT_LENGTH).unwrap().to_str().unwrap(),
            encoded.len().to_string()
        );

        let identity_headers = HeaderMap::new();
        let (plain_back, identity) =
            apply_outbound_encoding(&identity_headers, plain.as_bytes(), &DEFAULT_OUTBOUND_SUPPORTED).unwrap();
        assert_eq!(identity, ContentCoding::Identity);
        assert_eq!(plain_back, plain.as_bytes());
        let mut out2 = HeaderMap::new();
        write_outbound_headers(&mut out2, identity, plain_back.len());
        assert!(out2.get(header::CONTENT_ENCODING).is_none());
    }
}
