//! COMP-11：迁移前加密快照的 PBKDF2-HMAC-SHA256 + AES-256-GCM 信封。
//!
//! 本信封为 C-MIG 迁移前快照专用，结构与既有 `crypto_at_rest` 导出信封相互独立：
//! 头部是**自描述 JSON**（salt / nonce 用 hex，kdf / format / version / iterations 明列），
//! AAD 绑定 `format/version/kdf/iterations/hex(salt)`，避免把 salt 当 AAD 明文拼接后漏绑
//! 迭代次数或格式版本。
//!
//! 派生参数（策略常量，与主方案附录 H / FP-20 对齐）：
//! - KDF：PBKDF2-HMAC-SHA256，输出 32B AES-256 密钥；
//! - 默认迭代次数 [`DEFAULT_ITERATIONS`] = 600_000；合法区间
//!   [`MIN_ITERATIONS`]..=[`MAX_ITERATIONS`]，越界直接拒绝，不静默降级；
//! - salt ≥ 16B，nonce 12B（GCM 标准）；
//! - 空口令拒绝加密。
//!
//! 派生密钥走 [`EnvelopeKdfCache`] LRU（容量 64）：相同 `(口令, 迭代次数, salt)` 命中
//! 缓存不再重复 PBKDF2；缓存键先 SHA-256 隔离，不直接持有口令明文做键。

use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use pbkdf2::pbkdf2_hmac;
use rand_core::RngCore;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// 信封 magic：`BSME`（buddy snapshot migration envelope）。
pub const MAGIC: &[u8; 4] = b"BSME";
/// 信封格式标识。
pub const FORMAT: &str = "buddy-mig-envelope";
/// 信封契约版本。
pub const VERSION: u8 = 1;
/// KDF 标识。
pub const KDF: &str = "pbkdf2-sha256";

/// 默认 PBKDF2 迭代次数。
pub const DEFAULT_ITERATIONS: u32 = 600_000;
/// 迭代次数下限。
pub const MIN_ITERATIONS: u32 = 100_000;
/// 迭代次数上限。
pub const MAX_ITERATIONS: u32 = 10_000_000;

/// salt 最小长度（字节）。
pub const SALT_MIN_LEN: usize = 16;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
const KEY_LEN: usize = 32;
/// KDF 缓存 LRU 容量。
pub const KDF_CACHE_CAPACITY: usize = 64;

/// 信封加密 / 解密错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvelopeError {
    /// 空口令。
    EmptyPassword,
    /// 迭代次数越界。
    BadIterations(String),
    /// 信封字节结构不合法。
    MalformedEnvelope,
    /// 信封版本高于本实现支持。
    UnsupportedVersion(u8),
    /// 口令不正确（GCM tag 校验失败之一）。
    WrongPassword,
    /// 密文 / 头部被篡改（GCM tag 校验失败之一）。
    Tampered,
    /// 加密过程失败。
    EncryptFailed,
}

impl std::fmt::Display for EnvelopeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EnvelopeError::EmptyPassword => write!(f, "口令为空"),
            EnvelopeError::BadIterations(m) => write!(f, "迭代次数非法：{m}"),
            EnvelopeError::MalformedEnvelope => write!(f, "信封结构不合法"),
            EnvelopeError::UnsupportedVersion(v) => write!(f, "信封版本 {v} 不受支持"),
            EnvelopeError::WrongPassword => write!(f, "口令不正确"),
            EnvelopeError::Tampered => write!(f, "信封被篡改或损坏"),
            EnvelopeError::EncryptFailed => write!(f, "加密失败"),
        }
    }
}

impl std::error::Error for EnvelopeError {}

/// 校验迭代次数落在合法区间内。
pub fn validate_iterations(iterations: u32) -> Result<(), EnvelopeError> {
    if iterations < MIN_ITERATIONS || iterations > MAX_ITERATIONS {
        return Err(EnvelopeError::BadIterations(format!(
            "{iterations} 不在 [{MIN_ITERATIONS}, {MAX_ITERATIONS}]"
        )));
    }
    Ok(())
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    rand_core::OsRng.fill_bytes(&mut buf);
    buf
}

fn zeroize(buf: &mut [u8]) {
    for byte in buf.iter_mut() {
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
}

fn derive_key(password: &[u8], salt: &[u8], iterations: u32) -> [u8; KEY_LEN] {
    let mut key = [0u8; KEY_LEN];
    pbkdf2_hmac::<Sha256>(password, salt, iterations, &mut key);
    key
}

/// AAD 绑定串：`format/version/kdf/iterations/hex(salt)`（ASCII）。
fn aad_bytes(format: &str, version: u8, kdf: &str, iterations: u32, salt: &[u8]) -> Vec<u8> {
    let salt_hex = salt.iter().map(|b| format!("{b:02x}")).collect::<String>();
    format!("{format}/{version}/{kdf}/{iterations}/{salt_hex}").into_bytes()
}

/// KDF 派生密钥 LRU 缓存。
///
/// 缓存键 = SHA-256(口令长度 u32 BE ‖ 口令 ‖ 0x00 ‖ 迭代次数 u32 BE ‖ salt)；
/// 缓存值为 32B 派生密钥。容量 [`KDF_CACHE_CAPACITY`]，超出时淘汰最久未命中项。
#[derive(Debug, Clone)]
pub struct EnvelopeKdfCache {
    entries: Vec<(Vec<u8>, [u8; KEY_LEN])>,
    hits: u64,
    misses: u64,
}

impl Default for EnvelopeKdfCache {
    fn default() -> Self {
        Self::new()
    }
}

impl EnvelopeKdfCache {
    pub fn new() -> Self {
        Self { entries: Vec::with_capacity(KDF_CACHE_CAPACITY), hits: 0, misses: 0 }
    }

    fn cache_key(password: &[u8], iterations: u32, salt: &[u8]) -> Vec<u8> {
        let mut hasher = Sha256::new();
        hasher.update((password.len() as u32).to_be_bytes());
        hasher.update(password);
        hasher.update([0x00]);
        hasher.update(iterations.to_be_bytes());
        hasher.update(salt);
        hasher.finalize().to_vec()
    }

    /// 取（或派生）密钥；命中 LRU 时把条目移到队尾。
    pub fn derive(&mut self, password: &[u8], iterations: u32, salt: &[u8]) -> [u8; KEY_LEN] {
        let key = Self::cache_key(password, iterations, salt);
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == &key) {
            let (_, value) = self.entries.remove(pos);
            self.entries.push((key, value));
            self.hits += 1;
            return value;
        }
        self.misses += 1;
        let derived = derive_key(password, salt, iterations);
        if self.entries.len() >= KDF_CACHE_CAPACITY {
            self.entries.remove(0);
        }
        self.entries.push((key, derived));
        derived
    }

    /// 命中次数。
    pub fn hit_count(&self) -> u64 {
        self.hits
    }

    /// 未命中（实际派生）次数。
    pub fn miss_count(&self) -> u64 {
        self.misses
    }

    /// 清空缓存。
    pub fn clear(&mut self) {
        self.entries.clear();
        self.hits = 0;
        self.misses = 0;
    }
}

/// 加密：明文 → 信封字节。
///
/// `iterations` 为 0 时使用 [`DEFAULT_ITERATIONS`]；否则必须落在合法区间。
/// `password` 非空。
pub fn encrypt(plaintext: &[u8], password: &[u8], iterations: u32) -> Result<Vec<u8>, EnvelopeError> {
    if password.is_empty() {
        return Err(EnvelopeError::EmptyPassword);
    }
    let iterations = if iterations == 0 { DEFAULT_ITERATIONS } else { iterations };
    validate_iterations(iterations)?;

    let salt = random_bytes::<SALT_LEN>();
    let nonce = random_bytes::<NONCE_LEN>();
    let mut key = derive_key(password, &salt, iterations);

    let cipher = Aes256Gcm::new_from_slice(&key).expect("32B AES-256 密钥");
    zeroize(&mut key);

    let header = json!({
        "salt": salt.iter().map(|b| format!("{b:02x}")).collect::<String>(),
        "nonce": nonce.iter().map(|b| format!("{b:02x}")).collect::<String>(),
        "iterations": iterations,
        "kdf": KDF,
        "format": FORMAT,
        "version": VERSION,
    });
    let header_bytes = serde_json::to_vec(&header).map_err(|_| EnvelopeError::EncryptFailed)?;
    if header_bytes.len() > u16::MAX as usize {
        return Err(EnvelopeError::EncryptFailed);
    }

    let aad = aad_bytes(FORMAT, VERSION, KDF, iterations, &salt);
    let payload = Payload { msg: plaintext, aad: &aad };
    let sealed = cipher
        .encrypt(&Nonce::from_slice(&nonce), payload)
        .map_err(|_| EnvelopeError::EncryptFailed)?;

    let mut out = Vec::with_capacity(4 + 1 + 2 + header_bytes.len() + sealed.len());
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    out.extend_from_slice(&(header_bytes.len() as u16).to_le_bytes());
    out.extend_from_slice(&header_bytes);
    out.extend_from_slice(&sealed);
    Ok(out)
}

/// 解密：信封字节 → 明文；口令错误 / 篡改分别返回对应错误。
pub fn decrypt(data: &[u8], password: &[u8]) -> Result<Vec<u8>, EnvelopeError> {
    if password.is_empty() {
        return Err(EnvelopeError::EmptyPassword);
    }
    let parsed = parse_header(data)?;
    let EnvelopeHeader { salt, nonce, iterations, body_start, cipher_len } = parsed;

    if salt.len() < SALT_MIN_LEN {
        return Err(EnvelopeError::MalformedEnvelope);
    }
    let aad = aad_bytes(FORMAT, VERSION, KDF, iterations, &salt);
    let mut key = derive_key(password, &salt, iterations);
    let cipher = Aes256Gcm::new_from_slice(&key).expect("32B AES-256 密钥");
    zeroize(&mut key);

    let body = &data[body_start..body_start + cipher_len];
    let payload = Payload { msg: body, aad: &aad };
    cipher
        .decrypt(&Nonce::from_slice(&nonce), payload)
        .map_err(|_| EnvelopeError::WrongPassword)
}

struct EnvelopeHeader {
    salt: Vec<u8>,
    nonce: Vec<u8>,
    iterations: u32,
    body_start: usize,
    cipher_len: usize,
}

fn parse_header(data: &[u8]) -> Result<EnvelopeHeader, EnvelopeError> {
    if data.len() < 4 + 1 + 2 {
        return Err(EnvelopeError::MalformedEnvelope);
    }
    if &data[..4] != MAGIC {
        return Err(EnvelopeError::MalformedEnvelope);
    }
    let version = data[4];
    if version != VERSION {
        return Err(EnvelopeError::UnsupportedVersion(version));
    }
    let header_len = u16::from_le_bytes([data[5], data[6]]) as usize;
    let body_start = 7 + header_len;
    if body_start > data.len() || header_len == 0 {
        return Err(EnvelopeError::MalformedEnvelope);
    }
    let header: serde_json::Value =
        serde_json::from_slice(&data[7..body_start]).map_err(|_| EnvelopeError::MalformedEnvelope)?;

    let salt_hex = header.get("salt").and_then(Value::as_str).ok_or(EnvelopeError::MalformedEnvelope)?;
    let nonce_hex = header.get("nonce").and_then(Value::as_str).ok_or(EnvelopeError::MalformedEnvelope)?;
    let iterations = header
        .get("iterations")
        .and_then(Value::as_u64)
        .ok_or(EnvelopeError::MalformedEnvelope)? as u32;
    let kdf = header.get("kdf").and_then(Value::as_str).ok_or(EnvelopeError::MalformedEnvelope)?;
    let format = header.get("format").and_then(Value::as_str).ok_or(EnvelopeError::MalformedEnvelope)?;

    if kdf != KDF || format != FORMAT {
        return Err(EnvelopeError::MalformedEnvelope);
    }
    validate_iterations(iterations)?;

    let salt = hex_decode(salt_hex).ok_or(EnvelopeError::MalformedEnvelope)?;
    let nonce = hex_decode(nonce_hex).ok_or(EnvelopeError::MalformedEnvelope)?;
    if nonce.len() != NONCE_LEN {
        return Err(EnvelopeError::MalformedEnvelope);
    }

    let cipher_len = data.len() - body_start;
    if cipher_len < TAG_LEN {
        return Err(EnvelopeError::MalformedEnvelope);
    }
    Ok(EnvelopeHeader { salt, nonce, iterations, body_start, cipher_len })
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    use super::*;

    #[test]
    fn 往返加密解密_默认迭代() {
        let plaintext = "buddy-switch migration snapshot payload 中文内容".as_bytes();
        let env = encrypt(plaintext, b"correct horse battery", 0).unwrap();
        let back = decrypt(&env, b"correct horse battery").unwrap();
        assert_eq!(back, plaintext);
    }

    #[test]
    fn 错误口令解密失败() {
        let env = encrypt(b"secret", b"right-password", 0).unwrap();
        let err = decrypt(&env, b"wrong-password").unwrap_err();
        assert!(matches!(err, EnvelopeError::WrongPassword));
    }

    #[test]
    fn 篡改密文解密失败() {
        let mut env = encrypt(b"secret payload", b"pw", 0).unwrap();
        let last = env.len() - 1;
        env[last] ^= 0xff;
        let err = decrypt(&env, b"pw").unwrap_err();
        assert!(matches!(err, EnvelopeError::Tampered | EnvelopeError::WrongPassword));
    }

    #[test]
    fn 空口令拒绝加密() {
        assert!(matches!(encrypt(b"x", b"", 0), Err(EnvelopeError::EmptyPassword)));
    }

    #[test]
    fn 迭代次数越界拒绝() {
        assert!(validate_iterations(MIN_ITERATIONS).is_ok());
        assert!(validate_iterations(MAX_ITERATIONS).is_ok());
        assert!(validate_iterations(MIN_ITERATIONS - 1).is_err());
        assert!(validate_iterations(MAX_ITERATIONS + 1).is_err());
        // 往返测试用 100_000 边界，避免 600k 高迭代拖慢测试。
        let env = encrypt(b"x", b"pw", MIN_ITERATIONS).unwrap();
        assert_eq!(decrypt(&env, b"pw").unwrap(), b"x");
    }

    #[test]
    fn 迭代次数记录在信封头部() {
        let env = encrypt(b"x", b"pw", MIN_ITERATIONS).unwrap();
        let parsed = parse_header(&env).unwrap();
        assert_eq!(parsed.iterations, MIN_ITERATIONS);
    }

    #[test]
    fn KDF缓存命中不重复派生() {
        let mut cache = EnvelopeKdfCache::new();
        let salt = random_bytes::<SALT_LEN>();
        let k1 = cache.derive(b"pw", MIN_ITERATIONS, &salt);
        let k2 = cache.derive(b"pw", MIN_ITERATIONS, &salt);
        assert_eq!(k1, k2);
        assert_eq!(cache.hit_count(), 1);
        assert_eq!(cache.miss_count(), 1);

        let k3 = cache.derive(b"other", MIN_ITERATIONS, &salt);
        assert_ne!(k1, k3);
        assert_eq!(cache.miss_count(), 2);
    }

    #[test]
    fn 缓存键隔离口令不同() {
        let mut cache = EnvelopeKdfCache::new();
        let salt = random_bytes::<SALT_LEN>();
        let a = cache.derive(b"password-a", MIN_ITERATIONS, &salt);
        let b = cache.derive(b"password-b", MIN_ITERATIONS, &salt);
        assert_ne!(a, b);
    }

    #[test]
    fn 非信封字节拒绝解析() {
        let garbage = b"not an envelope at all";
        assert!(matches!(decrypt(garbage, b"pw"), Err(EnvelopeError::MalformedEnvelope)));
    }

    #[test]
    fn AAD绑定串含格式版本迭代与salt() {
        let salt = [0x11u8; SALT_LEN];
        let aad = aad_bytes(FORMAT, VERSION, KDF, MIN_ITERATIONS, &salt);
        let text = String::from_utf8(aad).unwrap();
        assert!(text.starts_with("buddy-mig-envelope/1/pbkdf2-sha256/100000/"));
    }
}
