//! 自用小工具：SHA-256 hex、hex 编解码（规则禁止引入 `hex` crate，自写 8 行版本）。

use sha2::{Digest, Sha256};

/// 计算 SHA-256 并输出小写 hex 字符串。
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    hex_encode(&digest)
}

/// 字节 → 小写 hex。
pub fn hex_encode(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len() * 2);
    for byte in b {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// 小写/大写 hex 解码；非法长度或字符返回错误。
pub fn hex_decode(s: &str) -> Result<Vec<u8>, String> {
    let s = s.trim();
    if s.len() % 2 != 0 {
        return Err("hex string has odd length".to_string());
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let bytes = s.as_bytes();
    let digit = |c: u8| -> Result<u8, String> {
        match c {
            b'0'..=b'9' => Ok(c - b'0'),
            b'a'..=b'f' => Ok(c - b'a' + 10),
            b'A'..=b'F' => Ok(c - b'A' + 10),
            _ => Err(format!("invalid hex character: {}", c as char)),
        }
    };
    for pair in bytes.chunks(2) {
        let hi = digit(pair[0])?;
        let lo = digit(pair[1])?;
        out.push(hi << 4 | lo);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_known_vector() {
        // sha256("abc")
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn hex_roundtrip() {
        let raw = [0x00u8, 0x0f, 0xff, 0x7a, 0x5b];
        let h = hex_encode(&raw);
        assert_eq!(h, "000fff7a5b");
        assert_eq!(hex_decode(&h).unwrap(), raw);
        assert!(hex_decode("0").is_err());
        assert!(hex_decode("0g").is_err());
    }
}
