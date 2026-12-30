//! 内容摘要、十六进制编解码与逻辑路径 / manifest 完整性校验。
//!
//! 移植自上游 Magpie `internal/davsync/davsync.go`（`sum`，行 1166-1169：
//! SHA-256 后小写十六进制）与 `internal/davsync/github.go`（blob 内容摘要校验）。
//! 主仓 core 未引入 `hex` crate，这里自带 8 行编解码（遵守 COMMON-RULES-W5 §3）。

use serde::Deserialize;
use serde::Serialize;
use sha2::{Digest, Sha256};

/// 当前 manifest 支持的主版本号。上游备份信封以 `"format":"magpie-backup"`
/// 区分；本内核的清单结构不匹配主版本号时拒绝解析（见 `validate_manifest`）。
pub const MANIFEST_VERSION: u32 = 1;

/// 逻辑路径最长字节数（防超长键 / 路径穿越放大）。
pub const MAX_KEY_LEN: usize = 1024;

/// 摘要 / 路径校验失败原因。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyError {
    /// 空键。
    Empty,
    /// 仅为 `.`。
    Dot,
    /// 段为 `..`（目录穿越）。
    ParentSegment,
    /// 前导 `/`（绝对路径）。
    LeadingSlash,
    /// 反斜杠（Windows 分隔符逃逸）。
    Backslash,
    /// 盘符绝对路径，如 `C:/...`。
    DriveLetter,
    /// 含 NUL 字节。
    NulByte,
    /// 超长路径。
    TooLong,
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeyError::Empty => write!(f, "sync key is empty"),
            KeyError::Dot => write!(f, "sync key is '.'"),
            KeyError::ParentSegment => write!(f, "sync key contains a '..' segment"),
            KeyError::LeadingSlash => write!(f, "sync key starts with '/'"),
            KeyError::Backslash => write!(f, "sync key contains a backslash"),
            KeyError::DriveLetter => write!(f, "sync key looks like a drive-letter absolute path"),
            KeyError::NulByte => write!(f, "sync key contains a NUL byte"),
            KeyError::TooLong => write!(f, "sync key is longer than {MAX_KEY_LEN} bytes"),
        }
    }
}

impl std::error::Error for KeyError {}

/// 计算字节内容的 SHA-256 小写十六进制摘要（对齐上游 `sum`）。
pub fn sha256_hex(data: &[u8]) -> String {
    let h = Sha256::digest(data);
    hex_lower(&h)
}

/// 字节数组 → 小写十六进制字符串（自带，避免引入 `hex` crate）。
pub fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(byte_to_hex(b >> 4));
        out.push(byte_to_hex(b & 0x0f));
    }
    out
}

fn byte_to_hex(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        10..=15 => (b'a' + n - 10) as char,
        _ => unreachable!("n is a nibble"),
    }
}

/// 十六进制字符串 → 字节；非法字符 / 奇数长度返回错误。
pub fn hex_decode(s: &str) -> Result<Vec<u8>, String> {
    if s.len() % 2 != 0 {
        return Err(format!("odd hex length {}: {}", s.len(), s));
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0;
    while i < bytes.len() {
        let hi = hex_nibble(bytes[i])?;
        let lo = hex_nibble(bytes[i + 1])?;
        out.push((hi << 4) | lo);
        i += 2;
    }
    Ok(out)
}

fn hex_nibble(c: u8) -> Result<u8, String> {
    match c {
        b'0'..=b'9' => Ok(c - b'0'),
        b'a'..=b'f' => Ok(c - b'a' + 10),
        b'A'..=b'F' => Ok(c - b'A' + 10),
        _ => Err(format!("invalid hex character: {}", c as char)),
    }
}

/// 远端 / 本地字节先验长度再验摘要：任一不符拒绝写入或采信。
///
/// 移植上游 `internal/davsync/dav.go` `check`（行 706-726）与
/// `github.go` `bytes`（行 356-358：解码后长度必须等于声明 `size`）的
/// 防截断原则：短文件即整体失败，不靠后续下载补救。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BodyMismatch {
    /// 实际长度与声明不符。
    Length { actual: u64, expected: u64 },
    /// 摘要与声明不符。
    Digest { actual: String, expected: String },
}

impl std::fmt::Display for BodyMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BodyMismatch::Length { actual, expected } => {
                write!(f, "body length {actual} != expected {expected}")
            }
            BodyMismatch::Digest { actual, expected } => {
                write!(f, "body digest {actual} != expected {expected}")
            }
        }
    }
}

impl std::error::Error for BodyMismatch {}

/// 校验 `bytes` 的长度与 SHA-256 摘要；`expected_digest` 为空（墓碑 / 空体）时
/// 只校验长度为 0。
pub fn verify_body(
    bytes: &[u8],
    expected_digest: &str,
    expected_size: u64,
) -> Result<(), BodyMismatch> {
    let actual = bytes.len() as u64;
    if actual != expected_size {
        return Err(BodyMismatch::Length {
            actual,
            expected: expected_size,
        });
    }
    if expected_digest.is_empty() {
        if actual != 0 {
            return Err(BodyMismatch::Length {
                actual,
                expected: 0,
            });
        }
        return Ok(());
    }
    let actual_digest = sha256_hex(bytes);
    if actual_digest != expected_digest {
        return Err(BodyMismatch::Digest {
            actual: actual_digest,
            expected: expected_digest.to_string(),
        });
    }
    Ok(())
}

/// 校验逻辑路径键：拒绝绝对路径、盘符、反斜杠、`..` 穿越与超长路径。
///
/// 上游 GitHub 后端在 `newGitHub`（github.go 行 148-167）逐段拒绝空 / `.` /
/// `..` / 反斜杠 / 控制字符；本内核把同一套约束提升为所有后端共用的键校验。
pub fn validate_key(key: &str) -> Result<(), KeyError> {
    if key.is_empty() {
        return Err(KeyError::Empty);
    }
    if key.len() > MAX_KEY_LEN {
        return Err(KeyError::TooLong);
    }
    if key.contains('\0') {
        return Err(KeyError::NulByte);
    }
    if key.starts_with('/') {
        return Err(KeyError::LeadingSlash);
    }
    if key.contains('\\') {
        return Err(KeyError::Backslash);
    }
    // 盘符绝对路径：单字母 + `:` 开头（如 `C:/`、`d:\`）。
    let b = key.as_bytes();
    if b.len() >= 2 && b[1] == b':' && (b[0].is_ascii_alphabetic()) {
        return Err(KeyError::DriveLetter);
    }
    if key == "." {
        return Err(KeyError::Dot);
    }
    for seg in key.split('/') {
        if seg == ".." {
            return Err(KeyError::ParentSegment);
        }
    }
    Ok(())
}

/// 清单主版本校验：不支持的主版本号拒绝解析（对齐上游 `restore.go` 中
/// 拒绝另一应用 / 损坏信封的原则）。
pub fn validate_manifest_version(version: u32) -> Result<(), String> {
    if version != MANIFEST_VERSION {
        return Err(format!(
            "unsupported manifest version {version}: expected {MANIFEST_VERSION}"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_known_vector() {
        // 空串 SHA-256 已知向量。
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn hex_round_trip() {
        let raw = [0x00, 0x0f, 0x10, 0xff, 0xab, 0xcd];
        let s = hex_lower(&raw);
        assert_eq!(s, "000f10ffabcd");
        assert_eq!(hex_decode(&s).unwrap(), raw);
    }

    #[test]
    fn hex_decode_rejects_bad_input() {
        assert!(hex_decode("abc").is_err());
        assert!(hex_decode("zz").is_err());
        assert!(hex_decode("g0").is_err());
    }

    #[test]
    fn verify_body_accepts_matching() {
        let body = b"hello sync";
        let digest = sha256_hex(body);
        assert!(verify_body(body, &digest, body.len() as u64).is_ok());
    }

    #[test]
    fn verify_body_rejects_truncated() {
        let body = b"hello sync";
        let digest = sha256_hex(body);
        let short = &body[..body.len() - 2];
        let err = verify_body(short, &digest, body.len() as u64).unwrap_err();
        assert!(matches!(err, BodyMismatch::Length { .. }));
    }

    #[test]
    fn verify_body_rejects_wrong_digest() {
        let a = b"one";
        let b = b"two";
        let err = verify_body(b, &sha256_hex(a), 3).unwrap_err();
        assert!(matches!(err, BodyMismatch::Digest { .. }));
    }

    #[test]
    fn verify_body_empty_only_zero() {
        assert!(verify_body(b"", "", 0).is_ok());
        assert!(verify_body(b"x", "", 1).is_err());
        assert!(verify_body(b"", &sha256_hex(b"x"), 1).is_err());
    }

    #[test]
    fn key_validation_accepts_relative() {
        for k in ["providers.json", "magpie/settings.json", "a/b/c.txt", "file-1_2"] {
            assert!(validate_key(k).is_ok(), "{k}");
        }
    }

    #[test]
    fn key_validation_rejects_traversal_and_absolute() {
        assert!(validate_key("").is_err());
        assert!(validate_key("..").is_err());
        assert!(validate_key("../etc/passwd").is_err());
        assert!(validate_key("a/../../b").is_err());
        assert!(validate_key("/etc/passwd").is_err());
        assert!(validate_key("C:/Windows").is_err());
        assert!(validate_key("d:\\x").is_err());
        assert!(validate_key("a\\b").is_err());
        assert!(validate_key(".").is_err());
    }

    #[test]
    fn key_validation_rejects_overlong_and_nul() {
        let long = "a".repeat(MAX_KEY_LEN + 1);
        assert!(validate_key(&long).is_err());
        assert!(validate_key("a\0b").is_err());
    }

    #[test]
    fn manifest_version_gate() {
        assert!(validate_manifest_version(MANIFEST_VERSION).is_ok());
        assert!(validate_manifest_version(0).is_err());
        assert!(validate_manifest_version(2).is_err());
    }

    #[test]
    fn hex_decode_uppercase_round_trip() {
        let raw = [0x1a, 0x2b, 0xff, 0x00];
        let upper = "1A2BFF00";
        assert_eq!(hex_decode(upper).unwrap(), raw);
        assert_eq!(hex_decode(&hex_lower(&raw)).unwrap(), raw);
    }

    #[test]
    fn key_error_variants_are_specific() {
        assert!(matches!(validate_key("."), Err(KeyError::Dot)));
        assert!(matches!(validate_key(".."), Err(KeyError::ParentSegment)));
        assert!(matches!(validate_key("a/../b"), Err(KeyError::ParentSegment)));
        assert!(matches!(validate_key("/abs"), Err(KeyError::LeadingSlash)));
        assert!(matches!(validate_key("a\\b"), Err(KeyError::Backslash)));
        assert!(matches!(validate_key("C:/x"), Err(KeyError::DriveLetter)));
        assert!(matches!(validate_key("a\0b"), Err(KeyError::NulByte)));
        assert!(matches!(validate_key(""), Err(KeyError::Empty)));
        let long = "a".repeat(MAX_KEY_LEN + 1);
        assert!(matches!(validate_key(&long), Err(KeyError::TooLong)));
    }
}
