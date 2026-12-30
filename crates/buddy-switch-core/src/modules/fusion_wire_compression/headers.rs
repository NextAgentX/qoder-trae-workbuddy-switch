//! 解压后 / 出站压缩后的实体头改写纯函数。
//!
//! 上游 `content_encoding.rs` 只做解压，未提供头改写助手；本模块按 HTTP 语义补全：
//! body 表示形式变化后，依赖 body 摘要的实体头（`Content-MD5`、`Digest`）必然失效，
//! 必须移除；`Content-Length` 改为新 body 长度；`Transfer-Encoding: chunked` 与
//! `Content-Length` 不能同时存在，设置新长度时一并剥除旧的 `Transfer-Encoding`。
//!
//! 头列表用 `Vec<(String, String)>` 表示，键比较一律大小写不敏感（HTTP 头名大小写不敏感）。

/// 实体头列表（键、值均为字符串；键比较大小写不敏感）。
pub type HeaderList = Vec<(String, String)>;

/// 按大小写不敏感键取值。
pub fn header_value<'a>(headers: &'a HeaderList, name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// 头列表中是否存在指定键。
pub fn has_header(headers: &HeaderList, name: &str) -> bool {
    headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name))
}

fn remove(headers: &mut HeaderList, name: &str) {
    headers.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
}

/// 随 body 内容变化而失效的摘要头：`Content-MD5`（RFC 1864）与 `Digest`（RFC 3230）。
fn remove_body_digest_headers(headers: &mut HeaderList) {
    remove(headers, "content-md5");
    remove(headers, "digest");
}

/// 改写为「已解码明文」的头：剥除 `Content-Encoding` 与失效摘要头，更新 `Content-Length`。
///
/// - 移除 `Content-Encoding`（解压后不再是压缩表示）；
/// - 移除 `Content-MD5`、`Digest`（明文摘要与原压缩体不一致）；
/// - 移除 `Transfer-Encoding`（与新的 `Content-Length` 冲突）；
/// - `Content-Length` 置为 `decoded_len`；其余头原样保留。
pub fn headers_for_decoded_body(headers: &HeaderList, decoded_len: u64) -> HeaderList {
    let mut out: HeaderList = headers.clone();
    remove(&mut out, "content-encoding");
    remove_body_digest_headers(&mut out);
    remove(&mut out, "transfer-encoding");
    remove(&mut out, "content-length");
    out.push((
        "content-length".to_string(),
        decoded_len.to_string(),
    ));
    out
}

/// 改写为「已压缩出站」的头：设置 `Content-Encoding`，更新 `Content-Length`，剥除失效摘要头。
///
/// - `Content-Encoding` 置为 `encoding`（如 `zstd`）；
/// - 移除旧的 `Content-MD5`、`Digest`（压缩体摘要与原文不一致）；
/// - 移除 `Transfer-Encoding`（与新的 `Content-Length` 冲突）；
/// - `Content-Length` 置为 `encoded_len`；其余头原样保留。
pub fn headers_for_encoded_body(
    headers: &HeaderList,
    encoding: &str,
    encoded_len: u64,
) -> HeaderList {
    let mut out: HeaderList = headers.clone();
    remove(&mut out, "content-encoding");
    remove_body_digest_headers(&mut out);
    remove(&mut out, "transfer-encoding");
    remove(&mut out, "content-length");
    out.push(("content-encoding".to_string(), encoding.to_string()));
    out.push((
        "content-length".to_string(),
        encoded_len.to_string(),
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> HeaderList {
        vec![
            ("Content-Type".to_string(), "application/json".to_string()),
            ("Authorization".to_string(), "Bearer secret".to_string()),
            ("Content-Encoding".to_string(), "zstd".to_string()),
            ("Content-Length".to_string(), "1234".to_string()),
            ("Content-MD5".to_string(), "old-md5".to_string()),
            ("Digest".to_string(), "sha256=old".to_string()),
            ("Transfer-Encoding".to_string(), "chunked".to_string()),
        ]
    }

    #[test]
    fn decoded_headers_drop_encoding_and_digests_and_set_length() {
        let out = headers_for_decoded_body(&sample(), 4096);
        assert!(!has_header(&out, "content-encoding"));
        assert!(!has_header(&out, "content-md5"));
        assert!(!has_header(&out, "digest"));
        assert!(!has_header(&out, "transfer-encoding"));
        assert_eq!(header_value(&out, "content-length"), Some("4096"));
        // 无关头原样保留
        assert_eq!(header_value(&out, "content-type"), Some("application/json"));
        assert_eq!(header_value(&out, "authorization"), Some("Bearer secret"));
    }

    #[test]
    fn encoded_headers_set_encoding_and_length() {
        let base: HeaderList = sample();
        let out = headers_for_encoded_body(&base, "zstd", 2048);
        assert_eq!(header_value(&out, "content-encoding"), Some("zstd"));
        assert_eq!(header_value(&out, "content-length"), Some("2048"));
        assert!(!has_header(&out, "content-md5"));
        assert!(!has_header(&out, "digest"));
        assert!(!has_header(&out, "transfer-encoding"));
    }

    #[test]
    fn header_value_is_case_insensitive() {
        let h = vec![("X-Custom".to_string(), "v".to_string())];
        assert_eq!(header_value(&h, "x-custom"), Some("v"));
        assert_eq!(header_value(&h, "X-CUSTOM"), Some("v"));
        assert!(has_header(&h, "X-CUSTOM"));
    }

    #[test]
    fn decoded_headers_preserve_other_entity_headers() {
        let h = vec![
            ("Accept".to_string(), "application/json".to_string()),
            ("Host".to_string(), "chatgpt.com".to_string()),
        ];
        let out = headers_for_decoded_body(&h, 100);
        assert_eq!(header_value(&out, "accept"), Some("application/json"));
        assert_eq!(header_value(&out, "host"), Some("chatgpt.com"));
        assert_eq!(header_value(&out, "content-length"), Some("100"));
    }

    #[test]
    fn encoded_headers_replace_existing_encoding_value() {
        let h = vec![
            ("Content-Encoding".to_string(), "gzip".to_string()),
            ("Content-Length".to_string(), "99".to_string()),
        ];
        let out = headers_for_encoded_body(&h, "zstd", 33);
        let encodings: Vec<_> = out
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("content-encoding"))
            .collect();
        assert_eq!(encodings.len(), 1);
        assert_eq!(encodings[0].1, "zstd");
        assert_eq!(header_value(&out, "content-length"), Some("33"));
    }
}
