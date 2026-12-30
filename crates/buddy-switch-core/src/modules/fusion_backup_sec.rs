//! COMP-25 · 双上游加密备份信封（PBKDF2-HMAC-SHA256 + AES-256-GCM）。
//!
//! 上游证据锚点（固定 SHA `internal/backup/backup.go` / `data.go` 只读提取）：
//!
//! - 信封 JSON：`{ format, version, kdf, iterations, salt, nonce, data }`，盐 / nonce /
//!   密文以 Base64 出现在 JSON（`[]byte` 默认 JSON 编码）；
//! - `format = "magpie-backup"`，`kdf = "pbkdf2-sha256"`，默认迭代 **600_000**；
//!   打开时迭代区间 **[100_000, 10_000_000]**，nonce 长度 **12**，salt 长度 **≥16**；
//!   信封版本 **1..=3**；
//! - KDF：PBKDF2-HMAC-SHA256 派生 32B 密钥；AES-256-GCM；
//! - AAD（认证附加数据）= `format/version/kdf/iterations/{hex(salt)}`（小写 hex），
//!   把派生参数与密文绑定，头部任一字段被改都会导致 GCM tag 校验失败；
//! - 口令错误与密文篡改在 GCM 层都表现为 tag 校验失败，本模块不回退明文猜测。
//!
//! ## 本仓硬化边界（与上游读取语义对齐 + 任务书加固）
//!
//! - 明文上限 **16 MiB**，容器（信封 JSON）上限 **32 MiB**，防解压 / 解密炸弹；
//! - 派生密钥按 `(口令, 迭代, salt)` 做进程内缓存，缓存键为
//!   `SHA-256(len(pass)_u32_be || pass || 0x00 || iterations_u32_be || salt)`（长度前缀
//!   消除不同口令 / 盐拼接带来的前缀碰撞）；缓存只存派生密钥，不落口令；
//! - 还原归档成员路径前做路径穿越校验（`..` / 绝对路径 / 盘符 / 反斜杠）。
//!
//! ## 红线
//!
//! - 不引入 `regex`；不打印、不落盘口令或派生密钥明文；
//! - 解密失败一律 [`BackupError`]，不吐出明文。

use aes_gcm::aead::{AeadInPlace, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce, Tag};
use pbkdf2::pbkdf2_hmac;
use rand_core::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;

// ---------------------------------------------------------------------------
// 常量（上游逐字对齐）
// ---------------------------------------------------------------------------

/// 信封格式标识（上游 `format`）。
pub const FORMAT: &str = "magpie-backup";
/// KDF 标识（上游 `kdf`）。
pub const KDF: &str = "pbkdf2-sha256";
/// 默认 PBKDF2 迭代次数（上游 `iterations = 600_000`）。
pub const DEFAULT_ITERATIONS: u32 = 600_000;
/// 允许的最小迭代次数（上游 Open 校验）。
pub const MIN_ITERATIONS: u32 = 100_000;
/// 允许的最大迭代次数（上游 Open 校验）。
pub const MAX_ITERATIONS: u32 = 10_000_000;
/// 信封版本上限（上游 `maxSealVersion = 3`）。
pub const MAX_ENVELOPE_VERSION: u32 = 3;

const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
const KEY_LEN: usize = 32;

/// 明文（待密封 bundle）字节上限：16 MiB。
pub const MAX_PLAINTEXT_BYTES: usize = 16 << 20;
/// 信封容器字节上限：32 MiB（防解密 / 压缩炸弹）。
pub const MAX_CONTAINER_BYTES: usize = 32 << 20;

// ---------------------------------------------------------------------------
// 错误
// ---------------------------------------------------------------------------

/// 备份信封加解密 / 校验失败的结构化错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackupError {
    /// 口令为空（密封不允许空口令）。
    EmptyPassword,
    /// 信封不是合法 JSON，或字段缺失 / 类型不符。
    MalformedEnvelope,
    /// 信封格式标识不匹配 `magpie-backup`。
    NotBackup,
    /// 版本 / KDF 由更新版本产生，本仓不识别。
    UnsupportedEnvelope(String),
    /// 迭代次数 / nonce / salt 长度不满足上游约束。
    WeakKdfParams(String),
    /// 明文或容器超过大小上限。
    TooLarge(String),
    /// 口令不正确（GCM tag 校验失败之一）。
    WrongPassword,
    /// 密文 / 头部被篡改（GCM tag 校验失败之一）。
    Tampered,
    /// 归档成员路径穿越。
    PathTraversal(String),
}

impl std::fmt::Display for BackupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BackupError::EmptyPassword => write!(f, "备份需要非空口令"),
            BackupError::MalformedEnvelope => write!(f, "备份信封格式损坏"),
            BackupError::NotBackup => write!(f, "这不是 magpie-backup 备份"),
            BackupError::UnsupportedEnvelope(d) => write!(f, "信封版本 / KDF 不支持：{d}"),
            BackupError::WeakKdfParams(d) => write!(f, "KDF 参数不合法：{d}"),
            BackupError::TooLarge(d) => write!(f, "超过大小上限：{d}"),
            BackupError::WrongPassword => write!(f, "口令不正确，或备份已被改动"),
            BackupError::Tampered => write!(f, "备份已损坏或被篡改"),
            BackupError::PathTraversal(p) => write!(f, "归档路径穿越：{p}"),
        }
    }
}

impl std::error::Error for BackupError {}

// ---------------------------------------------------------------------------
// 信封结构
// ---------------------------------------------------------------------------

/// 上游信封 JSON（字段名逐字对齐 `envelope`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Envelope {
    format: String,
    version: u32,
    kdf: String,
    iterations: u32,
    salt: Vec<u8>,
    nonce: Vec<u8>,
    data: Vec<u8>,
}

// ---------------------------------------------------------------------------
// 派生密钥缓存
// ---------------------------------------------------------------------------

/// 派生密钥缓存键：`SHA-256(len(pass)_u32_be || pass || 0x00 || iterations_u32_be || salt)`。
fn cache_key(password: &str, iterations: u32, salt: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update((password.len() as u32).to_be_bytes());
    hasher.update(password.as_bytes());
    hasher.update([0x00u8]);
    hasher.update(iterations.to_be_bytes());
    hasher.update(salt);
    hasher.finalize().into()
}

/// 进程内派生密钥缓存（只存 32B 派生密钥，不存口令）。
static KEY_CACHE: Mutex<Option<HashMap<[u8; 32], [u8; KEY_LEN]>>> = Mutex::new(None);

fn derive_cached(password: &str, iterations: u32, salt: &[u8]) -> [u8; KEY_LEN] {
    let key_hash = cache_key(password, iterations, salt);
    if let Some(cached) = KEY_CACHE
        .lock()
        .ok()
        .as_ref()
        .and_then(|map| map.as_ref())
        .and_then(|m| m.get(&key_hash))
        .copied()
    {
        return cached;
    }

    let mut key = [0u8; KEY_LEN];
    pbkdf2_hmac::<Sha256>(password.as_bytes(), salt, iterations, &mut key);

    if let Ok(mut guard) = KEY_CACHE.lock() {
        let map = guard.get_or_insert_with(HashMap::new);
        map.insert(key_hash, key);
    }
    key
}

/// 清空进程内派生密钥缓存（测试 / 轮转口令后调用）。
pub fn clear_key_cache() {
    if let Ok(mut guard) = KEY_CACHE.lock() {
        *guard = None;
    }
}

// ---------------------------------------------------------------------------
// 内部密码学
// ---------------------------------------------------------------------------

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    rand_core::OsRng.fill_bytes(&mut buf);
    buf
}

/// AAD：`format/version/kdf/iterations/{hex(salt)}`（上游 `header(e)`）。
fn aad(envelope: &Envelope) -> Vec<u8> {
    let mut hex = String::with_capacity(envelope.salt.len() * 2);
    for byte in &envelope.salt {
        hex.push_str(&format!("{byte:02x}"));
    }
    format!(
        "{}/{}/{}/{}/{}",
        envelope.format, envelope.version, envelope.kdf, envelope.iterations, hex
    )
    .into_bytes()
}

/// 校验信封 KDF 参数区间（上游 Open 624 行）。
fn validate_kdf(envelope: &Envelope) -> Result<(), BackupError> {
    if envelope.iterations < MIN_ITERATIONS || envelope.iterations > MAX_ITERATIONS {
        return Err(BackupError::WeakKdfParams(format!(
            "迭代次数 {} 不在 [{MIN_ITERATIONS}, {MAX_ITERATIONS}]",
            envelope.iterations
        )));
    }
    if envelope.nonce.len() != NONCE_LEN {
        return Err(BackupError::WeakKdfParams(format!(
            "nonce 长度 {} != {NONCE_LEN}",
            envelope.nonce.len()
        )));
    }
    if envelope.salt.len() < SALT_LEN {
        return Err(BackupError::WeakKdfParams(format!(
            "salt 长度 {} < {SALT_LEN}",
            envelope.salt.len()
        )));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 公开 API
// ---------------------------------------------------------------------------

/// 密封明文：`plaintext` → 上游格式信封 JSON 字节。
///
/// 空口令直接 [`BackupError::EmptyPassword`]；明文超过 [`MAX_PLAINTEXT_BYTES`] 拒绝。
pub fn seal(plaintext: &[u8], password: &str) -> Result<Vec<u8>, BackupError> {
    if password.trim().is_empty() {
        return Err(BackupError::EmptyPassword);
    }
    if plaintext.len() > MAX_PLAINTEXT_BYTES {
        return Err(BackupError::TooLarge(format!(
            "明文 {} 字节超过 {} 字节上限",
            plaintext.len(),
            MAX_PLAINTEXT_BYTES
        )));
    }

    let salt = random_bytes::<SALT_LEN>();
    let nonce = random_bytes::<NONCE_LEN>();
    let envelope = Envelope {
        format: String::from(FORMAT),
        version: MAX_ENVELOPE_VERSION,
        kdf: String::from(KDF),
        iterations: DEFAULT_ITERATIONS,
        salt: salt.to_vec(),
        nonce: nonce.to_vec(),
        data: Vec::new(),
    };

    let key = derive_cached(password, envelope.iterations, &envelope.salt);
    let cipher = Aes256Gcm::new_from_slice(&key).expect("32B AES-256 密钥");

    let mut buffer = plaintext.to_vec();
    let aad = aad(&envelope);
    let tag = cipher
        .encrypt_in_place_detached(Nonce::from_slice(&envelope.nonce), &aad, &mut buffer)
        .map_err(|_| BackupError::Tampered)?;

    let mut sealed = Envelope {
        data: [buffer, tag.to_vec()].concat(),
        ..envelope
    };
    let out = serde_json::to_vec_pretty(&sealed).map_err(|_| BackupError::MalformedEnvelope)?;
    sealed.data.clear();
    if out.len() > MAX_CONTAINER_BYTES {
        return Err(BackupError::TooLarge(format!(
            "信封 {} 字节超过 {} 字节上限",
            out.len(),
            MAX_CONTAINER_BYTES
        )));
    }
    Ok(out)
}

/// 打开上游格式信封；返回明文。口令错 / 篡改 / 损坏都不吐明文。
pub fn open(envelope_bytes: &[u8], password: &str) -> Result<Vec<u8>, BackupError> {
    if envelope_bytes.len() > MAX_CONTAINER_BYTES {
        return Err(BackupError::TooLarge(format!(
            "信封 {} 字节超过 {} 字节上限",
            envelope_bytes.len(),
            MAX_CONTAINER_BYTES
        )));
    }
    // 容忍 Windows 编辑器留下的 BOM（上游 `edit.TrimBOM`）。
    let body = match envelope_bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        Some(rest) => rest,
        None => envelope_bytes,
    };

    let envelope: Envelope =
        serde_json::from_slice(body).map_err(|_| BackupError::MalformedEnvelope)?;

    if envelope.format != FORMAT {
        return Err(BackupError::NotBackup);
    }
    if envelope.version < 1 || envelope.version > MAX_ENVELOPE_VERSION {
        return Err(BackupError::UnsupportedEnvelope(format!(
            "version {}",
            envelope.version
        )));
    }
    if envelope.kdf != KDF {
        return Err(BackupError::UnsupportedEnvelope(format!("kdf {}", envelope.kdf)));
    }
    validate_kdf(&envelope)?;

    let tag_start = envelope
        .data
        .len()
        .checked_sub(TAG_LEN)
        .ok_or(BackupError::MalformedEnvelope)?;
    let mut buffer = envelope.data[..tag_start].to_vec();
    let tag = Tag::from_slice(&envelope.data[tag_start..]).to_owned();

    let key = derive_cached(password, envelope.iterations, &envelope.salt);
    let cipher = Aes256Gcm::new_from_slice(&key).expect("32B AES-256 密钥");
    let aad = aad(&envelope);

    cipher
        .decrypt_in_place_detached(Nonce::from_slice(&envelope.nonce), &aad, &mut buffer, &tag)
        .map_err(|_| {
            // 无法从 GCM 错误本身区分口令错与篡改；参数区间已在上面拦截，这里归口令错。
            BackupError::WrongPassword
        })?;
    Ok(buffer)
}

/// 字节看起来像备份信封（格式标识匹配；不做密码学校验）。
pub fn is_backup_envelope(data: &[u8]) -> bool {
    let body = data.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(data);
    let envelope: Result<Envelope, _> = serde_json::from_slice(body);
    matches!(envelope, Ok(ref e) if e.format == FORMAT)
}

/// 归档成员路径穿越校验：拒绝空路径、绝对路径、Windows 盘符、反斜杠与 `..` 分量。
pub fn check_member_path(member: &str) -> Result<(), BackupError> {
    if member.is_empty() {
        return Err(BackupError::PathTraversal("空路径".to_string()));
    }
    if member.starts_with('/') {
        return Err(BackupError::PathTraversal(format!("绝对路径：{member}")));
    }
    if member.contains('\\') {
        return Err(BackupError::PathTraversal(format!("反斜杠路径：{member}")));
    }
    // Windows 盘符 `X:`。
    if let Some(colon) = member.find(':') {
        if colon == 1 && member.as_bytes()[0].is_ascii_alphabetic() {
            return Err(BackupError::PathTraversal(format!("盘符路径：{member}")));
        }
    }
    for component in member.split('/') {
        if component == ".." {
            return Err(BackupError::PathTraversal(format!("包含 .. 分量：{member}")));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 测试（拆文件：fusion_backup_sec_data/tests_backup.rs）
// ---------------------------------------------------------------------------

#[cfg(test)]
#[path = "fusion_backup_sec_data/tests_backup.rs"]
mod backup_tests;
