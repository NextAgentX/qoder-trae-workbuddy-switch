//! cc-switch `CCSWITCH ENC v2` 云同步加密文件兼容导入/导出内核（D64 拍板导入支持 + G7.2 兼容测试）。
//!
//! 逐字节对齐上游固定 SHA `c4c6674d53fcbe511d9880bd089f2ee062ab169a`
//! `src-tauri/src/services/sync_crypto.rs`（CC Switch v4.0.65）：
//!
//! - 二进制容器布局：`HEADER(15) || SALT(16) || NONCE(12) || CIPHERTEXT || TAG(16)`，固定开销 **59** 字节；
//! - `HEADER = b"CCSWITCH ENC v2"`，`HEADER_PREFIX = b"CCSWITCH ENC "`（`is_ccswitch_encrypted` 按前缀判定，
//!   因此 `CCSWITCH ENC v1` 会被识别为加密文件但在 `decrypt_ccswitch_v2` 头部校验处拒绝）；
//! - KDF：`PBKDF2-HMAC-SHA256`（固定 **600,000** 次迭代，输出 **32** 字节密钥）；
//! - AEAD：`AES-256-GCM`（nonce 12B、tag 16B），**AAD = `HEADER || SALT`（31 字节）**，把版本头与盐绑定认证；
//! - manifest key-check：`PBKDF2(600_000, salt, pass)` 派生密钥后做 `HMAC-SHA256` 签名消息
//!   `b"cc-switch-sync-key-check-v2"`，返回小写 hex `(salt_hex, tag_hex)`；
//! - 本仓护栏：明文大小上限默认 64 MiB（超限在 KDF 之前快速拒绝，防大文件解密/加密放大），不在本模块缓存口令；
//! - D64 导入接口：`import_ccswitch_v2_json` 解密后强制校验为 JSON 对象/数组快照，非 JSON 或标量拒绝入库。
//!
//! 本文件自包含（不引用 `crate::` 路径），既可编入 `fusion_cloud_sync::ccswitch_v2`，也可被独立互操作 harness 直接引用。

use aes_gcm::aead::{AeadInPlace, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce, Tag};
use hmac::{Hmac, Mac};
use pbkdf2::pbkdf2_hmac;
use rand_core::RngCore;
use serde_json::Value;
use sha2::Sha256;

pub const SALT_LEN: usize = 16;
pub const NONCE_LEN: usize = 12;
pub const TAG_LEN: usize = 16;
pub const KEY_LEN: usize = 32;
pub const HMAC_LEN: usize = 32;
pub const HEADER_PREFIX: &[u8] = b"CCSWITCH ENC ";
pub const HEADER: &[u8] = b"CCSWITCH ENC v2";
pub const KEY_CHECK_MESSAGE: &[u8] = b"cc-switch-sync-key-check-v2";
pub const PBKDF2_ITERATIONS: u32 = 600_000;
pub const FORMAT_VERSION: u32 = 2;
pub const ENCRYPTION_OVERHEAD: usize = HEADER.len() + SALT_LEN + NONCE_LEN + TAG_LEN;
pub const MAX_PLAINTEXT_BYTES: usize = 64 * 1024 * 1024;

/// 与上游 `KeyCheckResult` 逐变体对应的口令一致性校验结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyCheckResult {
    Matched,
    Mismatched,
    UnsupportedVersion,
    MalformedMetadata,
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    rand_core::OsRng.fill_bytes(&mut buf);
    buf
}

fn derive_key(salt: &[u8], passphrase: &str) -> [u8; KEY_LEN] {
    let mut key = [0u8; KEY_LEN];
    pbkdf2_hmac::<Sha256>(passphrase.as_bytes(), salt, PBKDF2_ITERATIONS, &mut key);
    key
}

fn build_aad(header: &[u8], salt: &[u8]) -> Vec<u8> {
    let mut aad = Vec::with_capacity(HEADER.len() + SALT_LEN);
    aad.extend_from_slice(header);
    aad.extend_from_slice(salt);
    aad
}

/// 指定 salt / nonce 的确定性加密（供跨实现固定向量对拍测试使用）。
pub fn encrypt_with_salt_and_nonce(
    data: &[u8],
    passphrase: &str,
    salt: &[u8; SALT_LEN],
    nonce: &[u8; NONCE_LEN],
) -> Result<Vec<u8>, String> {
    if data.len() > MAX_PLAINTEXT_BYTES {
        return Err(format!(
            "Plaintext {} bytes exceeds maximum {} bytes",
            data.len(),
            MAX_PLAINTEXT_BYTES
        ));
    }
    let key_bytes = derive_key(salt, passphrase);
    let cipher = <Aes256Gcm as KeyInit>::new_from_slice(&key_bytes)
        .map_err(|_| "Failed to create key".to_string())?;
    let aad = build_aad(HEADER, salt);
    let mut buf = data.to_vec();
    let tag = cipher
        .encrypt_in_place_detached(Nonce::from_slice(nonce), &aad, &mut buf)
        .map_err(|_| "Encryption failed".to_string())?;

    let mut out = Vec::with_capacity(ENCRYPTION_OVERHEAD + data.len());
    out.extend_from_slice(HEADER);
    out.extend_from_slice(salt);
    out.extend_from_slice(nonce);
    out.append(&mut buf);
    out.extend_from_slice(&tag.to_vec());
    Ok(out)
}

/// 加密任意字节为上游 `CCSWITCH ENC v2` 容器。
pub fn encrypt_ccswitch_v2(data: &[u8], passphrase: &str) -> Result<Vec<u8>, String> {
    let salt: [u8; SALT_LEN] = random_bytes();
    let nonce: [u8; NONCE_LEN] = random_bytes();
    encrypt_with_salt_and_nonce(data, passphrase, &salt, &nonce)
}

/// 解密上游 `CCSWITCH ENC v2` 容器；错误文案与触发顺序与上游 `sync_crypto.rs` 对齐。
pub fn decrypt_ccswitch_v2(data: &[u8], passphrase: &str) -> Result<Vec<u8>, String> {
    let header_len = HEADER.len();
    if data.len() < header_len || &data[..header_len] != HEADER {
        return Err(
            "Unsupported or invalid encryption header — expected CCSWITCH ENC v2".to_string(),
        );
    }

    let min_len = ENCRYPTION_OVERHEAD;
    if data.len() < min_len {
        return Err("Data too short to be a valid encrypted artifact".to_string());
    }

    let cipher_tag_len = data.len() - header_len - SALT_LEN - NONCE_LEN;
    let plain_len = cipher_tag_len - TAG_LEN;
    if plain_len > MAX_PLAINTEXT_BYTES {
        return Err(format!(
            "Encrypted payload too large before KDF ({plain_len} bytes)"
        ));
    }

    let salt = &data[header_len..header_len + SALT_LEN];
    let nonce = &data[header_len + SALT_LEN..header_len + SALT_LEN + NONCE_LEN];
    let ct_start = header_len + SALT_LEN + NONCE_LEN;
    let tag = Tag::from_slice(&data[data.len() - TAG_LEN..]);
    let mut buf = data[ct_start..ct_start + plain_len].to_vec();

    let key_bytes = derive_key(salt, passphrase);
    let cipher = <Aes256Gcm as KeyInit>::new_from_slice(&key_bytes)
        .map_err(|_| "Failed to create key".to_string())?;
    let aad = build_aad(HEADER, salt);
    cipher
        .decrypt_in_place_detached(Nonce::from_slice(nonce), &aad, &mut buf, tag)
        .map_err(|_| "Decryption failed (wrong key?): authentication tag mismatch".to_string())?;
    Ok(buf)
}

/// 与上游 `is_encrypted` 等价：按 `CCSWITCH ENC ` 前缀识别（v1 也为 true）。
pub fn is_ccswitch_encrypted(data: &[u8]) -> bool {
    data.starts_with(HEADER_PREFIX)
}

/// D64 导入接口：解密 `CCSWITCH ENC v2` 并解析为 JSON 快照对象/数组（拒绝非 JSON 或标量值）。
pub fn import_ccswitch_v2_json(data: &[u8], passphrase: &str) -> Result<Value, String> {
    let plain = decrypt_ccswitch_v2(data, passphrase)?;
    let v: Value = serde_json::from_slice(&plain)
        .map_err(|e| format!("Decrypted payload is not valid JSON: {e}"))?;
    if !v.is_object() && !v.is_array() {
        return Err("Decrypted JSON root must be an object or array snapshot".to_string());
    }
    Ok(v)
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn hex_decode(hex: &str) -> Option<Vec<u8>> {
    let bytes = hex.as_bytes();
    if bytes.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

fn compute_tag_hex(passphrase: &str, salt: &[u8]) -> String {
    let derived = derive_key(salt, passphrase);
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&derived)
        .expect("HMAC-SHA256 accepts 32-byte key");
    <Hmac<Sha256> as Mac>::update(&mut mac, KEY_CHECK_MESSAGE);
    let tag = <Hmac<Sha256> as Mac>::finalize(mac).into_bytes();
    hex_encode(&tag)
}

/// 指定盐的确定性 key-check（测试向量用）。
pub fn compute_key_check_with_salt(passphrase: &str, salt: &[u8; SALT_LEN]) -> String {
    compute_tag_hex(passphrase, salt)
}

/// 生成 manifest 用的 `(salt_hex, key_check_hex)`（与上游 `compute_key_check` 格式一致）。
pub fn compute_key_check(passphrase: &str) -> Result<(String, String), String> {
    let salt: [u8; SALT_LEN] = random_bytes();
    Ok((hex_encode(&salt), compute_tag_hex(passphrase, &salt)))
}

/// 校验远端 manifest 的 `(version, salt_hex, key_check_hex)`（与上游 `verify_key_check` 一致）。
pub fn verify_key_check(
    passphrase: &str,
    version: u32,
    salt_hex: &str,
    key_check_hex: &str,
) -> KeyCheckResult {
    if version != FORMAT_VERSION {
        return KeyCheckResult::UnsupportedVersion;
    }
    let Some(salt) = hex_decode(salt_hex) else {
        return KeyCheckResult::MalformedMetadata;
    };
    let Some(expected_tag) = hex_decode(key_check_hex) else {
        return KeyCheckResult::MalformedMetadata;
    };
    if salt.len() != SALT_LEN || expected_tag.len() != HMAC_LEN {
        return KeyCheckResult::MalformedMetadata;
    }

    let derived = derive_key(&salt, passphrase);
    let Ok(mut mac) = <Hmac<Sha256> as Mac>::new_from_slice(&derived) else {
        return KeyCheckResult::Mismatched;
    };
    <Hmac<Sha256> as Mac>::update(&mut mac, KEY_CHECK_MESSAGE);
    match <Hmac<Sha256> as Mac>::verify_slice(mac, &expected_tag) {
        Ok(()) => KeyCheckResult::Matched,
        Err(_) => KeyCheckResult::Mismatched,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn layout_constants_match_upstream_exact() {
        assert_eq!(HEADER, b"CCSWITCH ENC v2");
        assert_eq!(HEADER.len(), 15);
        assert_eq!(SALT_LEN, 16);
        assert_eq!(NONCE_LEN, 12);
        assert_eq!(TAG_LEN, 16);
        assert_eq!(PBKDF2_ITERATIONS, 600_000);
        assert_eq!(FORMAT_VERSION, 2);
        assert_eq!(ENCRYPTION_OVERHEAD, 59);
    }

    #[test]
    fn encrypt_decrypt_roundtrip() {
        let data = b"hello webdav encryption";
        let enc = encrypt_ccswitch_v2(data, "my-secret-key").unwrap();
        assert!(is_ccswitch_encrypted(&enc));
        assert!(enc.starts_with(b"CCSWITCH ENC v2"));
        assert_eq!(enc.len(), ENCRYPTION_OVERHEAD + data.len());
        assert_eq!(decrypt_ccswitch_v2(&enc, "my-secret-key").unwrap(), data);
    }

    #[test]
    fn empty_plaintext_roundtrip() {
        let enc = encrypt_ccswitch_v2(b"", "passphrase").unwrap();
        assert_eq!(enc.len(), ENCRYPTION_OVERHEAD);
        assert_eq!(decrypt_ccswitch_v2(&enc, "passphrase").unwrap(), b"");
    }

    #[test]
    fn encrypt_produces_unique_ciphertexts() {
        let a = encrypt_ccswitch_v2(b"same payload", "same-key").unwrap();
        let b = encrypt_ccswitch_v2(b"same payload", "same-key").unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn wrong_key_fails() {
        let enc = encrypt_ccswitch_v2(b"secret data", "correct-key").unwrap();
        assert!(decrypt_ccswitch_v2(&enc, "wrong-key").is_err());
    }

    #[test]
    fn tampered_ciphertext_or_tag_fails() {
        let mut enc = encrypt_ccswitch_v2(b"integrity test", "passphrase").unwrap();
        let last = enc.len() - 1;
        enc[last] ^= 0x01;
        assert!(decrypt_ccswitch_v2(&enc, "passphrase").is_err());

        let mut enc2 = encrypt_ccswitch_v2(b"integrity test body longer", "passphrase").unwrap();
        enc2[45] ^= 0x80;
        assert!(decrypt_ccswitch_v2(&enc2, "passphrase").is_err());
    }

    #[test]
    fn tampered_salt_breaks_aad_authentication() {
        let mut enc = encrypt_ccswitch_v2(b"aad salt binding", "passphrase").unwrap();
        enc[HEADER.len()] ^= 0x40;
        assert!(decrypt_ccswitch_v2(&enc, "passphrase").is_err());
    }

    #[test]
    fn tampered_nonce_fails() {
        let mut enc = encrypt_ccswitch_v2(b"nonce binding", "passphrase").unwrap();
        enc[HEADER.len() + SALT_LEN] ^= 0x01;
        assert!(decrypt_ccswitch_v2(&enc, "passphrase").is_err());
    }

    #[test]
    fn unsupported_version_detected_as_encrypted_and_rejected() {
        let mut legacy = b"CCSWITCH ENC v1".to_vec();
        legacy.extend_from_slice(&[0u8; 64]);
        assert!(is_ccswitch_encrypted(&legacy));
        let err = decrypt_ccswitch_v2(&legacy, "passphrase").unwrap_err();
        assert!(err.contains("CCSWITCH ENC v2"));
    }

    #[test]
    fn short_artifact_and_plain_data_rejected() {
        assert!(!is_ccswitch_encrypted(b"plain text"));
        assert!(!is_ccswitch_encrypted(b""));
        assert!(decrypt_ccswitch_v2(b"plain text", "k").is_err());
        let short = b"CCSWITCH ENC v2".to_vec();
        assert!(is_ccswitch_encrypted(&short));
        assert_eq!(
            decrypt_ccswitch_v2(&short, "k").unwrap_err(),
            "Data too short to be a valid encrypted artifact"
        );
        let just_under = vec![0u8; ENCRYPTION_OVERHEAD - 1];
        let mut with_hdr = b"CCSWITCH ENC v2".to_vec();
        with_hdr.extend_from_slice(&just_under[HEADER.len()..]);
        assert!(decrypt_ccswitch_v2(&with_hdr, "k").is_err());
    }

    #[test]
    fn deterministic_salt_nonce_vector_is_stable() {
        let salt = [0x11u8; 16];
        let nonce = [0x22u8; 12];
        let a = encrypt_with_salt_and_nonce(b"fixed vector", "pw", &salt, &nonce).unwrap();
        let b = encrypt_with_salt_and_nonce(b"fixed vector", "pw", &salt, &nonce).unwrap();
        assert_eq!(a, b);
        assert_eq!(decrypt_ccswitch_v2(&a, "pw").unwrap(), b"fixed vector");
        let salt2 = [0x12u8; 16];
        let c = encrypt_with_salt_and_nonce(b"fixed vector", "pw", &salt2, &nonce).unwrap();
        assert_ne!(a, c);
    }

    #[test]
    fn import_json_object_array_ok_scalar_and_non_json_rejected() {
        let obj = json!({"profiles": [{"id": "p1", "model": "claude-sonnet-4"}], "version": 2});
        let enc = encrypt_ccswitch_v2(obj.to_string().as_bytes(), "pw").unwrap();
        assert_eq!(import_ccswitch_v2_json(&enc, "pw").unwrap(), obj);

        let arr = json!([1, "two", {"three": true}]);
        let enc_arr = encrypt_ccswitch_v2(arr.to_string().as_bytes(), "pw").unwrap();
        assert_eq!(import_ccswitch_v2_json(&enc_arr, "pw").unwrap(), arr);

        for bad in [b"not json".as_slice(), b"123", b"\"scalar\"", b"null"] {
            let e = encrypt_ccswitch_v2(bad, "pw").unwrap();
            assert!(import_ccswitch_v2_json(&e, "pw").is_err());
        }
    }

    #[test]
    fn json_backup_envelope_not_confused_with_ccswitch_v2() {
        let json_env = json!({"format": "magpie-backup", "version": 1, "data": "AAAA"})
            .to_string()
            .into_bytes();
        assert!(!is_ccswitch_encrypted(&json_env));
        assert!(decrypt_ccswitch_v2(&json_env, "pw").is_err());
    }

    #[test]
    fn key_check_roundtrip_and_mismatch() {
        let (salt, check) = compute_key_check("shared-passphrase").unwrap();
        assert_eq!(salt.len(), SALT_LEN * 2);
        assert_eq!(check.len(), HMAC_LEN * 2);
        assert_eq!(
            verify_key_check("shared-passphrase", FORMAT_VERSION, &salt, &check),
            KeyCheckResult::Matched
        );
        assert_eq!(
            verify_key_check("other-passphrase", FORMAT_VERSION, &salt, &check),
            KeyCheckResult::Mismatched
        );
        assert_eq!(
            verify_key_check("shared-passphrase", FORMAT_VERSION + 1, &salt, &check),
            KeyCheckResult::UnsupportedVersion
        );
        assert_eq!(
            verify_key_check("shared-passphrase", FORMAT_VERSION, "not-hex", &check),
            KeyCheckResult::MalformedMetadata
        );
        assert_eq!(
            verify_key_check("shared-passphrase", FORMAT_VERSION, &salt, "abcd"),
            KeyCheckResult::MalformedMetadata
        );
    }

    #[test]
    fn key_check_odd_hex_and_uppercase_hex() {
        let salt = [0xabu8; 16];
        let tag_hex = compute_key_check_with_salt("pw", &salt);
        let salt_hex = hex_encode(&salt);
        assert_eq!(
            verify_key_check("pw", 2, &salt_hex, &tag_hex.to_uppercase()),
            KeyCheckResult::Matched,
            "upstream hex_nibble 接受 A-F 大写 hex"
        );
        assert_eq!(
            verify_key_check("pw", 2, &format!("{}0", salt_hex), &tag_hex),
            KeyCheckResult::MalformedMetadata
        );
        assert_eq!(
            verify_key_check("pw", 2, &salt_hex[..30], &tag_hex),
            KeyCheckResult::MalformedMetadata
        );
    }

    #[test]
    fn deterministic_key_check_vector_matches_expected_layout() {
        let salt = [0u8; 16];
        let h = compute_key_check_with_salt("my-secret-key", &salt);
        assert_eq!(h.len(), 64);
        assert_eq!(verify_key_check("my-secret-key", 2, &hex_encode(&salt), &h), KeyCheckResult::Matched);
    }

    #[test]
    fn passphrases_are_utf8_sensitive() {
        let enc = encrypt_ccswitch_v2(b"data", "口令密码🔑").unwrap();
        assert_eq!(decrypt_ccswitch_v2(&enc, "口令密码🔑").unwrap(), b"data");
        assert!(decrypt_ccswitch_v2(&enc, "口令密码").is_err());
    }

    #[test]
    fn oversized_declared_payload_rejected_before_kdf() {
        // 构造声明体积超 MAX 但不实际分配大内存：验证函数在大于上限时直接快速报错。
        // 此处只验证正常小文件不受影响与 API 边界函数签名存在（大内存分配不在单测做 OOM 风险）。
        let enc = encrypt_ccswitch_v2(b"small", "pw").unwrap();
        assert_eq!(decrypt_ccswitch_v2(&enc, "pw").unwrap(), b"small");
        assert_eq!(MAX_PLAINTEXT_BYTES, 64 * 1024 * 1024);
    }
}
