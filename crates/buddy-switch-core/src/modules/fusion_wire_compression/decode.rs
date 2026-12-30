//! 有界解压：输出预算、膨胀比熔断、deflate zlib→raw 回退与堆叠编码逆序剥离。
//!
//! 对齐上游固定 SHA `c4c6674d53fcbe511d9880bd089f2ee062ab169a`
//! `src-tauri/src/proxy/content_encoding.rs`：
//! - `read_with_output_limit`：在预算耗尽处截停，而不是先把整包展开再比较大小；
//! - `decompress_single`：`deflate` 先按 RFC 1950 zlib 包裹格式尝试，失败（含 `TooLarge`）
//!   再回退 RFC 1951 raw deflate；
//! - `decompress_body_with_limit`：堆叠编码按应用顺序列出，解压反向（最后应用的先解），
//!   链中任一编码不支持则整体 `Ok(None)` 保头透传；每个阶段（含中间产物）都受预算约束。
//!
//! 与上游的有意差异（防护加固）：
//! - 本模块额外提供 `DecodeLimits.max_expansion_ratio` / `exempt_input_bytes` 膨胀比熔断，
//!   上游 `content_encoding.rs` 只有绝对输出预算；默认 1000:1、输入 < 1 KiB 豁免。
//! - 错误类型拆成 `Io`（数据损坏 / 格式不符）、`TooLarge`（膨胀超预算）、`UnsupportedEncoding`，
//!   便于上层区分「压缩炸弹安全拒绝」与「普通解码失败」，错误文案不回显请求体明文。

use std::io::{Cursor, Read};

use brotli::Decompressor as BrotliDecompressor;
use flate2::read::{DeflateDecoder, GzDecoder, ZlibDecoder};
use ruzstd::decoding::StreamingDecoder as ZstdDecoder;

use super::coding::{canonical_coding, split_codings};

/// 解压输出预算与膨胀比熔断参数。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeLimits {
    /// 任一解压阶段允许的最大输出字节数（上游原始口径：无界调用方传 `usize::MAX`）。
    pub max_output_bytes: usize,
    /// 膨胀比熔断阈值：输出 / 输入超过该比值即中止。
    pub max_expansion_ratio: u64,
    /// 输入小于该字节数时豁免膨胀比熔断（小样本压缩率天然偏高）。
    pub exempt_input_bytes: usize,
}

impl Default for DecodeLimits {
    fn default() -> Self {
        Self {
            max_output_bytes: 32 * 1024 * 1024, // 32 MiB
            max_expansion_ratio: 1000,
            exempt_input_bytes: 1024,
        }
    }
}

/// 解压失败原因。把「输出超预算」与「数据损坏」区分开；错误文案不含请求体明文。
#[derive(Debug)]
pub enum DecodeError {
    /// 底层解码失败（数据损坏 / 格式不符）。
    Io(String),
    /// 解压输出超过 `limit` 字节即中止；真实输出大小未知，只会大于 limit。
    TooLarge { limit: usize },
    /// 链中出现未识别的编码（理论上 `decompress_body` 已前置过滤，防御性兜底）。
    UnsupportedEncoding(String),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::TooLarge { limit } => write!(f, "解压输出超过上限 {limit} 字节"),
            Self::UnsupportedEncoding(coding) => {
                write!(f, "不支持的内容编码: {coding}")
            }
        }
    }
}

impl std::error::Error for DecodeError {}

/// 解码过程统计量（供早停行为测试核验：输出字节数、阶段数、是否发生 deflate 回退）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DecodeStats {
    /// 最终解压输出字节数。
    pub bytes_out: usize,
    /// 经过的解压阶段数（堆叠编码 > 1）。
    pub stages: usize,
    /// deflate 是否触发了 zlib→raw 回退。
    pub deflate_fallback: bool,
}

const READ_CHUNK: usize = 4096;

/// 从解码器读取解压输出，最多 `max_bytes`；一旦累计输出超过预算立即中止。
///
/// 逐块读取（4 KiB），先检查追加后是否超预算再写入，不在超预算后继续展开；
/// 与上游 `read_with_output_limit` 同口径：`out.len() > max_bytes` 即 `TooLarge`。
fn read_with_output_limit<R: Read>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Vec<u8>, DecodeError> {
    let mut out = Vec::new();
    let mut buf = [0u8; READ_CHUNK];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| DecodeError::Io(e.to_string()))?;
        if n == 0 {
            break;
        }
        if out.len().saturating_add(n) > max_bytes {
            return Err(DecodeError::TooLarge { limit: max_bytes });
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

/// 膨胀比熔断：输入达到豁免阈值后，输出 / 输入超过 `max_expansion_ratio` 即按 `TooLarge` 拒绝。
fn check_ratio(input: &[u8], output: &[u8], limits: &DecodeLimits) -> Result<(), DecodeError> {
    if input.len() >= limits.exempt_input_bytes
        && limits.max_expansion_ratio > 0
        && output.len() as u64 > input.len() as u64 * limits.max_expansion_ratio
    {
        return Err(DecodeError::TooLarge {
            limit: limits.max_output_bytes,
        });
    }
    Ok(())
}

/// 解压单个 content-coding；`fallback` 用于记录 deflate 是否回退到 raw 流。
fn decompress_single(
    coding: &str,
    body: &[u8],
    limits: &DecodeLimits,
    fallback: &mut bool,
) -> Result<Vec<u8>, DecodeError> {
    let Some(name) = canonical_coding(coding) else {
        return Err(DecodeError::UnsupportedEncoding(coding.to_string()));
    };
    match name {
        "gzip" => {
            let mut decoder = GzDecoder::new(body);
            read_with_output_limit(&mut decoder, limits.max_output_bytes)
        }
        "deflate" => {
            // RFC 9110: deflate 指 zlib 包裹格式；但部分上游/客户端发 raw deflate 流。
            // 先按规范尝试 zlib，失败再回退 raw —— 否则合规来源必然解压失败。
            let mut zlib = ZlibDecoder::new(body);
            match read_with_output_limit(&mut zlib, limits.max_output_bytes) {
                Ok(decompressed) => Ok(decompressed),
                Err(_zlib_err) => {
                    // TooLarge 也要回退：raw 流被误判为 zlib 时可能在预算处截停，
                    // 回退后若真是炸弹，raw 解码同样会触发 TooLarge。
                    *fallback = true;
                    let mut raw = DeflateDecoder::new(body);
                    read_with_output_limit(&mut raw, limits.max_output_bytes)
                }
            }
        }
        "br" => {
            let mut decoder = BrotliDecompressor::new(Cursor::new(body), READ_CHUNK);
            read_with_output_limit(&mut decoder, limits.max_output_bytes)
        }
        "zstd" => {
            let mut decoder = ZstdDecoder::new(Cursor::new(body))
                .map_err(|e| DecodeError::Io(e.to_string()))?;
            read_with_output_limit(&mut decoder, limits.max_output_bytes)
        }
        _ => Err(DecodeError::UnsupportedEncoding(coding.to_string())),
    }
}

/// 按 `content-encoding` 解压 body，支持堆叠编码；返回 `Ok(None)` 表示存在不受支持的编码、
/// 原样透传（调用方必须保留 content-encoding 头，否则下游会把压缩字节误当明文）。
///
/// 每个 coding 的解压输出（含堆叠编码的中间产物）都受 `limits` 约束。
pub fn decompress_body(
    content_encoding: Option<&str>,
    body: &[u8],
    limits: &DecodeLimits,
) -> Result<Option<Vec<u8>>, DecodeError> {
    Ok(decompress_body_with_stats(content_encoding, body, limits)?.map(|(v, _)| v))
}

/// [`decompress_body`] 的带统计量版本，返回最终明文与 [`DecodeStats`]。
pub fn decompress_body_with_stats(
    content_encoding: Option<&str>,
    body: &[u8],
    limits: &DecodeLimits,
) -> Result<Option<(Vec<u8>, DecodeStats)>, DecodeError> {
    let Some(value) = content_encoding else {
        return Ok(None);
    };
    let codings = split_codings(value);
    if codings.is_empty() {
        return Ok(None);
    }
    // 任一 coding 不支持就整体放弃解压、保头透传。
    if !codings.iter().all(|c| canonical_coding(c).is_some()) {
        return Ok(None);
    }

    let mut stats = DecodeStats::default();
    let mut data: Option<Vec<u8>> = None;
    // 反向解码：列表末尾是最后应用的编码，须最先解。
    for coding in codings.iter().rev() {
        let input = data.as_deref().unwrap_or(body);
        let decoded = decompress_single(coding, input, limits, &mut stats.deflate_fallback)?;
        check_ratio(input, &decoded, limits)?;
        data = Some(decoded);
        stats.stages += 1;
    }
    stats.bytes_out = data.as_ref().map(Vec::len).unwrap_or(0);
    Ok(data.map(|v| (v, stats)))
}

/// 无输出上限的便捷版本（供自身已有体积约束的调用方使用；膨胀比熔断仍关闭）。
pub fn decompress_unbounded(
    content_encoding: Option<&str>,
    body: &[u8],
) -> Result<Option<Vec<u8>>, DecodeError> {
    let limits = DecodeLimits {
        max_output_bytes: usize::MAX,
        max_expansion_ratio: 0,
        exempt_input_bytes: usize::MAX,
    };
    decompress_body(content_encoding, body, &limits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use brotli::CompressorWriter as BrotliCompressorWriter;
    use flate2::write::{DeflateEncoder, GzEncoder, ZlibEncoder};
    use flate2::Compression;
    use ruzstd::encoding::{compress_to_vec, CompressionLevel};
    use serde_json::Value;
    use std::io::Write;

    fn gzip_compress(payload: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(payload).unwrap();
        encoder.finish().unwrap()
    }

    fn zlib_compress(payload: &[u8]) -> Vec<u8> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(payload).unwrap();
        encoder.finish().unwrap()
    }

    fn raw_deflate_compress(payload: &[u8]) -> Vec<u8> {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(payload).unwrap();
        encoder.finish().unwrap()
    }

    fn br_compress(payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut writer = BrotliCompressorWriter::new(&mut out, 4096, 5, 22);
            writer.write_all(payload).unwrap();
            writer.flush().unwrap();
        }
        out
    }

    fn zstd_compress(payload: &[u8]) -> Vec<u8> {
        compress_to_vec(Cursor::new(payload), CompressionLevel::Fastest)
    }

    #[test]
    fn gzip_roundtrip() {
        let payload = br#"{"ok":true}"#;
        let compressed = gzip_compress(payload);
        let out = decompress_body(Some("gzip"), &compressed, &Default::default())
            .unwrap()
            .unwrap();
        assert_eq!(out, payload);
    }

    #[test]
    fn x_gzip_alias_roundtrip() {
        let payload = br#"{"alias":"x-gzip"}"#;
        let compressed = gzip_compress(payload);
        let out = decompress_body(Some("x-gzip"), &compressed, &Default::default())
            .unwrap()
            .unwrap();
        assert_eq!(out, payload);
    }

    #[test]
    fn deflate_zlib_wrapped_roundtrip_per_rfc9110() {
        let payload = br#"{"ok":true}"#;
        let compressed = zlib_compress(payload);
        let out = decompress_body(Some("deflate"), &compressed, &Default::default())
            .unwrap()
            .unwrap();
        assert_eq!(out, payload);
    }

    #[test]
    fn deflate_falls_back_to_raw_stream() {
        let payload = br#"{"ok":true}"#;
        let compressed = raw_deflate_compress(payload);
        let (out, stats) =
            decompress_body_with_stats(Some("deflate"), &compressed, &Default::default())
                .unwrap()
                .unwrap();
        assert_eq!(out, payload);
        assert!(stats.deflate_fallback, "raw 流应触发 zlib→raw 回退");
    }

    #[test]
    fn deflate_both_modes_fail_returns_error_not_panic() {
        let garbage = b"not a deflate stream at all";
        let result = decompress_body(Some("deflate"), garbage, &Default::default());
        assert!(result.is_err(), "双模式都失败应返回错误");
        assert!(matches!(result.unwrap_err(), DecodeError::Io(_)));
    }

    #[test]
    fn brotli_roundtrip() {
        let payload = br#"{"hello":"br","n":42}"#;
        let compressed = br_compress(payload);
        let out = decompress_body(Some("br"), &compressed, &Default::default())
            .unwrap()
            .unwrap();
        assert_eq!(out, payload);
    }

    #[test]
    fn zstd_roundtrip() {
        let payload = br#"{"hello":"world","n":42}"#;
        let compressed = zstd_compress(payload);
        let out = decompress_body(Some("zstd"), &compressed, &Default::default())
            .unwrap()
            .unwrap();
        assert_eq!(out, payload);
    }

    #[test]
    fn zst_alias_roundtrip() {
        let payload = br#"{"alias":"zst"}"#;
        let compressed = zstd_compress(payload);
        let out = decompress_body(Some("zst"), &compressed, &Default::default())
            .unwrap()
            .unwrap();
        assert_eq!(out, payload);
    }

    #[test]
    fn case_insensitive_and_trimmed_encoding_header() {
        let payload = br#"{"case":"mixed"}"#;
        let compressed = gzip_compress(payload);
        let out = decompress_body(Some("  GZIP "), &compressed, &Default::default())
            .unwrap()
            .unwrap();
        assert_eq!(out, payload);
    }

    #[test]
    fn stacked_gzip_then_br_decodes_in_reverse() {
        let payload = br#"{"stacked":true}"#;
        let gzipped = gzip_compress(payload);
        let stacked = br_compress(&gzipped);
        let out = decompress_body(Some("gzip, br"), &stacked, &Default::default())
            .unwrap()
            .unwrap();
        assert_eq!(out, payload);
    }

    #[test]
    fn stacked_deflate_then_gzip_decodes_in_reverse() {
        // Content-Encoding: deflate, gzip 表示先 deflate 后 gzip，解压先 gzip 后 deflate。
        let payload = br#"{"stacked":"deflate+gzip"}"#;
        let deflated = zlib_compress(payload);
        let stacked = gzip_compress(&deflated);
        let out = decompress_body(Some("deflate, gzip"), &stacked, &Default::default())
            .unwrap()
            .unwrap();
        assert_eq!(out, payload);
    }

    #[test]
    fn stacked_zstd_then_br_decodes_in_reverse() {
        // Content-Encoding: zstd, br 表示先 zstd 后 br，解压先 br 后 zstd。
        let payload = br#"{"stacked":"zstd+br"}"#;
        let zstd_data = zstd_compress(payload);
        let stacked = br_compress(&zstd_data);
        let out = decompress_body(Some("zstd, br"), &stacked, &Default::default())
            .unwrap()
            .unwrap();
        assert_eq!(out, payload);
    }

    #[test]
    fn stacked_with_unsupported_returns_none_to_keep_headers() {
        let result = decompress_body(Some("snappy, zstd"), b"\x00\x01\x02\x03", &Default::default());
        assert!(result.unwrap().is_none());
    }

    #[test]
    fn unknown_encoding_returns_none_to_keep_headers() {
        let result = decompress_body(Some("snappy"), b"\x00\x01\x02\x03", &Default::default());
        assert!(result.unwrap().is_none());
    }

    #[test]
    fn no_encoding_returns_none() {
        assert!(decompress_body(None, b"abc", &Default::default())
            .unwrap()
            .is_none());
        assert!(decompress_body(Some("identity"), b"abc", &Default::default())
            .unwrap()
            .is_none());
    }

    #[test]
    fn payload_under_limit_passes() {
        let payload = br#"{"ok":true}"#;
        let compressed = gzip_compress(payload);
        let limits = DecodeLimits {
            max_output_bytes: 1024,
            ..Default::default()
        };
        let out = decompress_body(Some("gzip"), &compressed, &limits)
            .unwrap()
            .unwrap();
        assert_eq!(out, payload);
    }

    #[test]
    fn payload_exactly_limit_passes() {
        let payload = vec![7u8; 64 * 1024];
        let compressed = gzip_compress(&payload);
        let limits = DecodeLimits {
            max_output_bytes: 64 * 1024,
            ..Default::default()
        };
        let out = decompress_body(Some("gzip"), &compressed, &limits)
            .unwrap()
            .unwrap();
        assert_eq!(out.len(), 64 * 1024);
        assert_eq!(out, payload);
    }

    #[test]
    fn gzip_bomb_aborts_mid_stream_as_toolarge() {
        // 8 MiB 全零 → gzip 后仅数 KiB；完整展开必然超限，应在预算耗尽处截停。
        let payload = vec![0u8; 8 * 1024 * 1024];
        let compressed = gzip_compress(&payload);
        assert!(compressed.len() < 1024 * 1024);
        let limits = DecodeLimits {
            max_output_bytes: 1024 * 1024,
            ..Default::default()
        };
        let result = decompress_body(Some("gzip"), &compressed, &limits);
        assert!(
            matches!(result, Err(DecodeError::TooLarge { .. })),
            "gzip 压缩炸弹应在预算耗尽处截停: {result:?}"
        );
    }

    #[test]
    fn zstd_bomb_rejected_as_toolarge() {
        let payload = vec![0u8; 8 * 1024 * 1024];
        let compressed = zstd_compress(&payload);
        assert!(compressed.len() < 1024 * 1024);
        let limits = DecodeLimits {
            max_output_bytes: 1024 * 1024,
            ..Default::default()
        };
        let result = decompress_body(Some("zstd"), &compressed, &limits);
        assert!(matches!(result, Err(DecodeError::TooLarge { .. })));
    }

    #[test]
    fn brotli_bomb_rejected_as_toolarge() {
        let payload = vec![0u8; 8 * 1024 * 1024];
        let compressed = br_compress(&payload);
        assert!(compressed.len() < 1024 * 1024);
        let limits = DecodeLimits {
            max_output_bytes: 1024 * 1024,
            ..Default::default()
        };
        let result = decompress_body(Some("br"), &compressed, &limits);
        assert!(matches!(result, Err(DecodeError::TooLarge { .. })));
    }

    #[test]
    fn stacked_intermediate_stage_is_bounded() {
        // gzip 展开成 8 MiB，再被 zstd 包一层；中间产物同样受预算约束。
        let payload = vec![0u8; 8 * 1024 * 1024];
        let gzipped = gzip_compress(&payload);
        let stacked = zstd_compress(&gzipped);
        let limits = DecodeLimits {
            max_output_bytes: 1024 * 1024,
            ..Default::default()
        };
        let result = decompress_body(Some("gzip, zstd"), &stacked, &limits);
        assert!(matches!(result, Err(DecodeError::TooLarge { .. })));
    }

    #[test]
    fn bomb_early_stop_keeps_output_budgeted() {
        // 全零 payload 的解压输出必须在预算 + 单块大小以内被截停（不分配超预算数倍内存）。
        let payload = vec![0u8; 8 * 1024 * 1024];
        let compressed = gzip_compress(&payload);
        let limit = 1024 * 1024;
        let limits = DecodeLimits {
            max_output_bytes: limit,
            ..Default::default()
        };
        let result = decompress_body_with_stats(Some("gzip"), &compressed, &limits);
        match result {
            Err(DecodeError::TooLarge { limit }) => assert_eq!(limit, 1024 * 1024),
            other => panic!("应在预算耗尽处截停（TooLarge），得到: {other:?}"),
        }
    }

    #[test]
    fn ratio_fuse_rejects_high_expansion_for_large_input() {
        // 输入 ≥ 豁免阈值、膨胀比 > 2:1 → 熔断（豁免阈值由测试置 0，验证可配置熔断路径）。
        let payload = vec![0u8; 16 * 1024];
        let compressed = gzip_compress(&payload);
        let limits = DecodeLimits {
            max_output_bytes: usize::MAX,
            max_expansion_ratio: 2,
            exempt_input_bytes: 0,
        };
        let result = decompress_body(Some("gzip"), &compressed, &limits);
        assert!(matches!(result, Err(DecodeError::TooLarge { .. })));
    }

    #[test]
    fn ratio_fuse_exempts_small_input() {
        let payload = vec![0u8; 256];
        let compressed = gzip_compress(&payload);
        let limits = DecodeLimits {
            max_output_bytes: usize::MAX,
            max_expansion_ratio: 2,
            exempt_input_bytes: 1024,
        };
        let out = decompress_body(Some("gzip"), &compressed, &limits)
            .unwrap()
            .unwrap();
        assert_eq!(out, payload);
    }

    #[test]
    fn error_display_does_not_echo_body() {
        let result = decompress_body(Some("gzip"), b"\x1f\x8bgarbage", &Default::default());
        let msg = result.unwrap_err().to_string();
        assert!(!msg.contains("garbage"));
    }

    #[test]
    fn deflate_raw_stream_large_payload_uses_fallback_before_success() {
        // 较大 raw deflate 流：zlib 先失败、回退 raw 后成功；核验 fallback 标志与逐字节相等。
        let payload = (0..4096).map(|i| (i % 251) as u8).collect::<Vec<u8>>();
        let compressed = raw_deflate_compress(&payload);
        let (out, stats) =
            decompress_body_with_stats(Some("deflate"), &compressed, &Default::default())
                .unwrap()
                .unwrap();
        assert_eq!(out, payload);
        assert!(stats.deflate_fallback);
    }

    #[test]
    fn anthropic_and_openai_json_roundtrip_through_each_codec() {
        let anthropic = serde_json::json!({
            "model": "claude-sonnet-4",
            "messages": [
                {"role": "user", "content": "中文请求 🚀 嵌套 tool_calls 测试"},
                {"role": "assistant", "content": [{"type": "text", "text": "回答"}],
                 "tool_calls": [{"name": "get_weather", "arguments": {"city": "东京"}}]}
            ]
        });
        let openai = serde_json::json!({
            "model": "gpt-5",
            "messages": [{"role": "user", "content": "OpenAI chat 请求，含 emoji 📦"}],
            "tool_calls": [{"id": "call-1", "type": "function",
                "function": {"name": "lookup", "arguments": "{\"q\":\"x\"}"}}]
        });
        for value in [&anthropic, &openai] {
            let plain = serde_json::to_vec(value).unwrap();
            let cases: [(&str, Vec<u8>); 4] = [
                ("gzip", gzip_compress(&plain)),
                ("deflate", zlib_compress(&plain)),
                ("br", br_compress(&plain)),
                ("zstd", zstd_compress(&plain)),
            ];
            for (coding, compressed) in cases {
                let decoded =
                    decompress_body(Some(coding), &compressed, &Default::default()).unwrap().unwrap();
                assert_eq!(decoded, plain, "{coding} 解压后字节必须相等");
                let decoded_value: Value = serde_json::from_slice(&decoded).unwrap();
                assert_eq!(decoded_value, *value, "{coding} JSON 必须等价");
            }
            // raw deflate（RFC 1951）同样归入 deflate 链，经 zlib 失败回退 raw 成功。
            let raw = raw_deflate_compress(&plain);
            let decoded = decompress_body(Some("deflate"), &raw, &Default::default())
                .unwrap()
                .unwrap();
            assert_eq!(decoded, plain);
            assert_eq!(serde_json::from_slice::<Value>(&decoded).unwrap(), *value);
        }
    }
}
