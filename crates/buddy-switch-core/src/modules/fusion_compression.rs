//! FP-06 COMP-13：请求体压缩编解码纯库（zstd / gzip / deflate / br 逆序剥离 + 解压炸弹防护）。
//!
//! 上游锚点：
//! - cc-switch `src-tauri/src/proxy/content_encoding.rs`：编码识别 / 剥离 / 重压缩；
//! - cc-switch `src-tauri/src/proxy/forwarder/request_compression.rs`：出站重压缩选择。
//!
//! 32 MiB 解压上限、1000:1 膨胀比来自本仓
//! `docs/specs/DUAL-UPSTREAM-FUSION-ARCH.md` §8.6.3 COMP-13 子项 1/3（「解压上限 32 MiB
//! + 膨胀比上限」「1000:1 膨胀炸弹请求在解压超过阈值前中止」）。
//!
//! 本模块不依赖 HTTP 层，可被 gateway 中间件与单元测试直接复用；解码错误一律以
//! [`CompressionError`] 暴露，由上层映射为 413 / 422 错误信封。

use std::fmt;
use std::io::{Read, Write};

// ---------------------------------------------------------------------------
// 常量（阈值与上游/主方案对齐，改动前先回查上述锚点）
// ---------------------------------------------------------------------------

/// 解压后明文字节硬顶：32 MiB（主方案 §8.6.3 COMP-13 子项 1/3）。
pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 32 * 1024 * 1024;

/// 膨胀比硬顶：1000:1（主方案验收「1000:1 膨胀炸弹请求在解压超过阈值前中止」）。
pub const DEFAULT_MAX_EXPANSION_RATIO: u64 = 1000;

/// 输入小于该阈值（1 KiB）时不启用膨胀比判定：避免 100 字节压成 20 KB 的正常 JSON
/// 被小样本比例误杀。上游 cc-switch 未实现比例豁免，此处为本仓防护策略。
pub const DEFAULT_MIN_INPUT_FOR_RATIO_CHECK: usize = 1024;

/// 出站 br 压缩质量（与 cc-switch `request_compression.rs` 实测一致，q=5）。
pub const DEFAULT_BROTLI_QUALITY: u32 = 5;

/// brotli 滑动窗口位数（22 = 4 MiB，cc-switch 实测取值）。
const BROTLI_LGWIN: u32 = 22;

/// 解码器/编码器缓冲块大小。
const CODEC_BUF: usize = 4096;

// ---------------------------------------------------------------------------
// 编码标识
// ---------------------------------------------------------------------------

/// 支持的请求体传输编码（Content-Encoding 取值）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ContentCoding {
    /// 不压缩（identity，Content-Encoding 头可省略）。
    Identity,
    /// gzip（RFC 1952）。
    Gzip,
    /// deflate（RFC 1950 zlib 封装；与 cc-switch `content_encoding.rs` 一致，
    /// 不采用历史上的裸 deflate 流）。
    Deflate,
    /// brotli（RFC 7932）。
    Br,
    /// zstd（RFC 8878）。
    Zstd,
}

impl ContentCoding {
    /// 解析单个 Content-Encoding token（大小写不敏感、去空白）。
    /// 无法识别的 token 返回 `None`。
    pub fn from_token(token: &str) -> Option<Self> {
        match token.trim().to_ascii_lowercase().as_str() {
            "identity" | "" => Some(Self::Identity),
            "gzip" | "x-gzip" => Some(Self::Gzip),
            "deflate" => Some(Self::Deflate),
            "br" => Some(Self::Br),
            "zstd" => Some(Self::Zstd),
            _ => None,
        }
    }

    /// 解析 `Content-Encoding` 头值（逗号分隔列表）。
    ///
    /// `identity` 条目被跳过；列表为空或全为 identity 时返回空 Vec。
    /// 出现未知编码时返回 [`CompressionError::UnsupportedCoding`]，由上层决定
    /// 拒绝还是透传（本仓策略：拒绝带未知编码的请求体，不解码后误当作明文）。
    pub fn parse_header(value: &str) -> Result<Vec<Self>, CompressionError> {
        let mut out = Vec::new();
        for token in value.split(',') {
            match Self::from_token(token) {
                Some(Self::Identity) => continue,
                Some(coding) => out.push(coding),
                None => {
                    return Err(CompressionError::UnsupportedCoding(
                        token.trim().to_string(),
                    ))
                }
            }
        }
        Ok(out)
    }

    /// 写入 `Content-Encoding` 头时使用的值（identity 返回空串）。
    pub fn header_value(&self) -> &'static str {
        match self {
            Self::Identity => "",
            Self::Gzip => "gzip",
            Self::Deflate => "deflate",
            Self::Br => "br",
            Self::Zstd => "zstd",
        }
    }

    /// 是否为不压缩编码。
    pub fn is_identity(&self) -> bool {
        matches!(self, Self::Identity)
    }
}

impl fmt::Display for ContentCoding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.header_value())
    }
}

// ---------------------------------------------------------------------------
// 解压限制
// ---------------------------------------------------------------------------

/// 解码炸弹防护阈值。
#[derive(Clone, Copy, Debug)]
pub struct DecodeLimits {
    /// 解压后明文字节硬顶。
    pub max_output_bytes: usize,
    /// 膨胀比硬顶（输出 / 输入，整数除法）。
    pub max_expansion_ratio: u64,
    /// 输入小于该字节数时不做膨胀比判定。
    pub min_input_for_ratio_check: usize,
}

impl Default for DecodeLimits {
    fn default() -> Self {
        Self {
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
            max_expansion_ratio: DEFAULT_MAX_EXPANSION_RATIO,
            min_input_for_ratio_check: DEFAULT_MIN_INPUT_FOR_RATIO_CHECK,
        }
    }
}

impl DecodeLimits {
    /// 校验「解压后输出」相对「压缩输入」是否在阈值内；超限返回对应错误。
    pub fn check(&self, input_len: usize, output_len: usize) -> Result<(), CompressionError> {
        if output_len > self.max_output_bytes {
            return Err(CompressionError::OutputTooLarge);
        }
        if input_len >= self.min_input_for_ratio_check {
            let ratio = output_len as u64 / input_len.max(1) as u64;
            if ratio > self.max_expansion_ratio {
                return Err(CompressionError::ExpansionTooLarge);
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// 错误类型
// ---------------------------------------------------------------------------

/// 编解码失败。错误信封映射由 gateway 层负责。
#[derive(Debug)]
pub enum CompressionError {
    /// 请求体声明了本仓不认识的传输编码。
    UnsupportedCoding(String),
    /// 压缩流损坏 / 截断 / 校验失败。
    Malformed(String),
    /// 解压后字节数超过 [`DecodeLimits::max_output_bytes`]。
    OutputTooLarge,
    /// 膨胀比超过 [`DecodeLimits::max_expansion_ratio`]。
    ExpansionTooLarge,
    /// 底层 IO / 编码库错误。
    Io(String),
}

impl fmt::Display for CompressionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedCoding(token) => write!(f, "unsupported content coding: {token}"),
            Self::Malformed(reason) => write!(f, "malformed compressed body: {reason}"),
            Self::OutputTooLarge => f.write_str("decompressed body exceeds max output bytes"),
            Self::ExpansionTooLarge => f.write_str("compression expansion ratio exceeds limit"),
            Self::Io(reason) => write!(f, "codec IO error: {reason}"),
        }
    }
}

impl std::error::Error for CompressionError {}

// ---------------------------------------------------------------------------
// 解码
// ---------------------------------------------------------------------------

/// 按单一编码解压 `input`，套用 `limits` 的炸弹防护。
pub fn decode_one(
    coding: ContentCoding,
    input: &[u8],
    limits: &DecodeLimits,
) -> Result<Vec<u8>, CompressionError> {
    if coding.is_identity() {
        return Ok(input.to_vec());
    }
    if input.is_empty() {
        // 空压缩体对 gzip/zstd/br/deflate 是非法流；identity 才允许空。
        return Err(CompressionError::Malformed("empty compressed body".into()));
    }
    let out = match coding {
        ContentCoding::Identity => unreachable!(),
        ContentCoding::Gzip => decode_gzip(input, limits)?,
        ContentCoding::Deflate => decode_deflate(input, limits)?,
        ContentCoding::Br => decode_brotli(input, limits)?,
        ContentCoding::Zstd => decode_zstd(input, limits)?,
    };
    limits.check(input.len(), out.len())?;
    Ok(out)
}

/// 按 `Content-Encoding` 列表逆序解码：列表 `[A, B]` 表示编码顺序为 A 后叠 B，
/// 解码必须先解 B 再解 A（RFC 9110 §8.3.1 逆序剥离）。
pub fn decode_chain(
    codings: &[ContentCoding],
    input: &[u8],
    limits: &DecodeLimits,
) -> Result<Vec<u8>, CompressionError> {
    let mut current: Vec<u8> = input.to_vec();
    for &coding in codings.iter().rev() {
        current = decode_one(coding, &current, limits)?;
    }
    Ok(current)
}

fn decode_gzip(input: &[u8], limits: &DecodeLimits) -> Result<Vec<u8>, CompressionError> {
    use flate2::read::GzDecoder;
    let mut decoder = GzDecoder::new(input);
    read_limited(&mut decoder, limits.max_output_bytes)
}

fn decode_deflate(input: &[u8], limits: &DecodeLimits) -> Result<Vec<u8>, CompressionError> {
    use flate2::read::ZlibDecoder;
    let mut decoder = ZlibDecoder::new(input);
    read_limited(&mut decoder, limits.max_output_bytes)
}

fn decode_brotli(input: &[u8], limits: &DecodeLimits) -> Result<Vec<u8>, CompressionError> {
    use brotli::Decompressor;
    let mut decoder = Decompressor::new(input, CODEC_BUF);
    read_limited(&mut decoder, limits.max_output_bytes)
}

fn decode_zstd(input: &[u8], limits: &DecodeLimits) -> Result<Vec<u8>, CompressionError> {
    use ruzstd::decoding::errors::FrameDecoderError;
    use ruzstd::decoding::FrameDecoder;

    let mut out: Vec<u8> = Vec::new();
    let mut capacity = input.len().max(4096);
    loop {
        out.clear();
        out.reserve(capacity.min(limits.max_output_bytes));
        let mut decoder = FrameDecoder::new();
        match decoder.decode_all_to_vec(input, &mut out) {
            Ok(()) => break,
            Err(FrameDecoderError::TargetTooSmall) => {
                capacity *= 2;
                if capacity > limits.max_output_bytes {
                    return Err(CompressionError::OutputTooLarge);
                }
                continue;
            }
            Err(e) => return Err(CompressionError::Malformed(e.to_string())),
        }
    }
    Ok(out)
}

/// 以固定缓冲块读取解码流，累计长度超过 `max` 立即中止（不等到流结束）。
fn read_limited<R: Read>(reader: &mut R, max: usize) -> Result<Vec<u8>, CompressionError> {
    let mut out = Vec::new();
    let mut buf = [0u8; CODEC_BUF];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if out.len() + n > max {
                    return Err(CompressionError::OutputTooLarge);
                }
                out.extend_from_slice(&buf[..n]);
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(CompressionError::Malformed(e.to_string())),
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// 编码
// ---------------------------------------------------------------------------

/// 按单一编码压缩 `plain`。`Identity` 原样返回。
pub fn encode_one(coding: ContentCoding, plain: &[u8]) -> Result<Vec<u8>, CompressionError> {
    match coding {
        ContentCoding::Identity => Ok(plain.to_vec()),
        ContentCoding::Gzip => encode_gzip(plain),
        ContentCoding::Deflate => encode_deflate(plain),
        ContentCoding::Br => encode_brotli(plain),
        ContentCoding::Zstd => encode_zstd(plain),
    }
}

fn encode_gzip(plain: &[u8]) -> Result<Vec<u8>, CompressionError> {
    use flate2::write::GzEncoder;
    use flate2::Compression;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(plain)
        .map_err(|e| CompressionError::Io(e.to_string()))?;
    encoder
        .finish()
        .map_err(|e| CompressionError::Io(e.to_string()))
}

fn encode_deflate(plain: &[u8]) -> Result<Vec<u8>, CompressionError> {
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(plain)
        .map_err(|e| CompressionError::Io(e.to_string()))?;
    encoder
        .finish()
        .map_err(|e| CompressionError::Io(e.to_string()))
}

fn encode_brotli(plain: &[u8]) -> Result<Vec<u8>, CompressionError> {
    use brotli::CompressorWriter;
    let mut encoder = CompressorWriter::new(Vec::new(), CODEC_BUF, DEFAULT_BROTLI_QUALITY, BROTLI_LGWIN);
    encoder
        .write_all(plain)
        .map_err(|e| CompressionError::Io(e.to_string()))?;
    Ok(encoder.into_inner())
}

fn encode_zstd(plain: &[u8]) -> Result<Vec<u8>, CompressionError> {
    use ruzstd::encoding::{compress_to_vec, CompressionLevel};
    Ok(compress_to_vec(plain, CompressionLevel::Fastest))
}

/// 出站编码协商：按客户端 `Accept-Encoding` 顺序挑选第一种本仓支持的编码；
/// 均不支持时返回 [`ContentCoding::Identity`]（明文发送）。
///
/// `supported` 为本网关可出站编码的集合；`*` 按不做特殊声明处理（落在 identity）。
pub fn negotiate_outbound(accept_encoding: &str, supported: &[ContentCoding]) -> ContentCoding {
    for token in accept_encoding.split(',') {
        let candidate = match ContentCoding::from_token(token) {
            Some(c) => c,
            None => continue,
        };
        if candidate.is_identity() {
            continue;
        }
        if supported.contains(&candidate) {
            return candidate;
        }
    }
    ContentCoding::Identity
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "hello, workbuddy fusion compression! 0123456789 \
        重复文本用于让压缩产生收益：重复文本用于让压缩产生收益。";

    fn sample() -> &'static [u8] {
        SAMPLE.as_bytes()
    }

    fn roundtrip(coding: ContentCoding) {
        let plain = sample();
        let encoded = encode_one(coding, plain).expect("encode");
        assert_ne!(encoded, plain);
        let decoded = decode_one(coding, &encoded, &DecodeLimits::default()).expect("decode");
        assert_eq!(decoded, plain);
    }

    #[test]
    fn roundtrip_gzip() {
        roundtrip(ContentCoding::Gzip);
    }

    #[test]
    fn roundtrip_deflate() {
        roundtrip(ContentCoding::Deflate);
    }

    #[test]
    fn roundtrip_brotli() {
        roundtrip(ContentCoding::Br);
    }

    #[test]
    fn roundtrip_zstd() {
        roundtrip(ContentCoding::Zstd);
    }

    #[test]
    fn identity_passthrough() {
        assert_eq!(
            decode_one(ContentCoding::Identity, sample(), &DecodeLimits::default()).unwrap(),
            sample()
        );
        assert_eq!(encode_one(ContentCoding::Identity, sample()).unwrap(), sample());
    }

    #[test]
    fn parse_header_lists_and_unknown() {
        assert_eq!(
            ContentCoding::parse_header("gzip, br").unwrap(),
            vec![ContentCoding::Gzip, ContentCoding::Br]
        );
        assert!(ContentCoding::parse_header("identity").unwrap().is_empty());
        assert!(ContentCoding::parse_header("").unwrap().is_empty());
        match ContentCoding::parse_header("bzip2") {
            Err(CompressionError::UnsupportedCoding(t)) => assert_eq!(t, "bzip2"),
            other => panic!("expected UnsupportedCoding, got {other:?}"),
        }
    }

    #[test]
    fn decode_chain_strips_in_reverse_order() {
        // 编码顺序：先 gzip 再 br；解码必须先解 br 再解 gzip。
        let gzipped = encode_one(ContentCoding::Gzip, sample()).unwrap();
        let double = encode_one(ContentCoding::Br, &gzipped).unwrap();
        let chain = vec![ContentCoding::Gzip, ContentCoding::Br];
        let decoded = decode_chain(&chain, &double, &DecodeLimits::default()).unwrap();
        assert_eq!(decoded, sample());
    }

    #[test]
    fn decode_rejects_empty_body() {
        for coding in [
            ContentCoding::Gzip,
            ContentCoding::Deflate,
            ContentCoding::Br,
            ContentCoding::Zstd,
        ] {
            match decode_one(coding, &[], &DecodeLimits::default()) {
                Err(CompressionError::Malformed(_)) => {}
                other => panic!("{coding} expected Malformed, got {other:?}"),
            }
        }
    }

    #[test]
    fn decode_rejects_truncated_or_garbage() {
        let limits = DecodeLimits::default();
        // 伪造的 gzip 头。
        let garbage = b"not a real gzip stream";
        assert!(decode_one(ContentCoding::Gzip, garbage, &limits).is_err());
        // 截断的 brotli 流。
        let br_full = encode_one(ContentCoding::Br, sample()).unwrap();
        let br_truncated = &br_full[..br_full.len().saturating_sub(3)];
        assert!(decode_one(ContentCoding::Br, br_truncated, &limits).is_err());
    }

    #[test]
    fn output_too_large_aborts_before_finishing() {
        let encoded = encode_one(ContentCoding::Gzip, sample()).unwrap();
        let limits = DecodeLimits {
            max_output_bytes: 8,
            ..Default::default()
        };
        match decode_one(ContentCoding::Gzip, &encoded, &limits) {
            Err(CompressionError::OutputTooLarge) => {}
            other => panic!("expected OutputTooLarge, got {other:?}"),
        }
    }

    #[test]
    fn expansion_ratio_check() {
        let limits = DecodeLimits {
            max_expansion_ratio: 2,
            min_input_for_ratio_check: 10,
            ..Default::default()
        };
        // 输入 100 字节 → 输出 300 字节：比例 3，超限。
        assert!(limits.check(100, 300).is_err());
        // 输入 100 字节 → 输出 200 字节：比例 2，通过。
        assert!(limits.check(100, 200).is_ok());
        // 小输入（<1 KiB）豁免比例判定。
        assert!(limits.check(5, 5_000).is_ok());
    }

    #[test]
    fn negotiate_picks_first_supported() {
        let supported = vec![ContentCoding::Br, ContentCoding::Gzip];
        assert_eq!(
            negotiate_outbound("gzip, br", &supported),
            ContentCoding::Gzip
        );
        assert_eq!(
            negotiate_outbound("br", &supported),
            ContentCoding::Br
        );
        assert_eq!(
            negotiate_outbound("zstd", &supported),
            ContentCoding::Identity
        );
        assert_eq!(
            negotiate_outbound("*", &supported),
            ContentCoding::Identity
        );
    }

    #[test]
    fn coding_header_values_roundtrip() {
        for coding in [
            ContentCoding::Gzip,
            ContentCoding::Deflate,
            ContentCoding::Br,
            ContentCoding::Zstd,
        ] {
            assert_eq!(ContentCoding::from_token(coding.header_value()).unwrap(), coding);
        }
    }
}
