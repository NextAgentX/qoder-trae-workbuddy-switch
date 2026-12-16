//! B4 / F4 静态加密与加密备份：PBKDF2-HMAC-SHA256 + AES-256-GCM 信封、本机主密钥兜底、
//! 迁移冻结标记。
//!
//! ## 范围
//!
//! 本模块是 B4「凭据静态加密 + 加密备份」与 F4「加密备份 + 跨机迁移 + 迁移冻结」的
//! **密码学与标记层**，不直接改写既有账号库落盘格式（逐文件迁移属后续步骤，见
//! `docs/specs/AT-REST-ENCRYPTION.md` 的缺口一节）。提供三件可复用的东西：
//!
//! 1. **口令派生信封**（换机导出 `.buddy-backup`）：[`encrypt_with_password`] /
//!    [`decrypt_with_password`]，PBKDF2-HMAC-SHA256 派生 32B 密钥，AES-256-GCM 认证加密；
//!    口令错误 / 密文篡改必须**显式报错**，不做静默降级。
//! 2. **本机主密钥**（快照 / 自动备份落盘前加密）：[`load_or_create_master_key`] 取 32B
//!    随机主密钥，存于 `store_dir()/master.key`（POSIX 0600；Windows 靠 `%USERPROFILE%`
//!    ACL）；[`seal_local`] / [`open_local`] 用主密钥做 AES-256-GCM 信封。既有明文 JSON
//!    快照仍可被 [`open_local`] 读入（向后兼容）。
//! 3. **迁移冻结标记**：导出加密备份成功后写 `migration_frozen_at` 标记；调度层读到
//!    标记即跳过后台刷新 / 签到（见 [`is_migration_frozen`]），直至手动 [`clear_migration_frozen`]。
//!
//! ## 信封二进制布局（导出 `.buddy-backup`）
//!
//! ```text
//! magic(4) = b"BSWP" | version(1) | salt(16) | nonce(12) | cipher_len(4, LE) | ciphertext(cipher_len)
//! ```
//!
//! GCM 认证附加数据（AAD）= 头部前 33 字节（magic / version / salt / nonce），把派生参数
//! 与密文绑定，防止头部被替换。`ciphertext` 内含 16B GCM tag。
//!
//! ## 红线
//!
//! - 解密失败（口令错 / 篡改 / 格式坏）一律返回 [`CryptoAtRestError`]，**不返回明文**；
//! - 主密钥文件损坏时拒绝生成新钥（否则旧快照全部不可恢复），显式报错；
//! - 本模块不打印、不落盘任何口令 / 主密钥明文。

use std::path::{Path, PathBuf};

use aes_gcm::aead::{AeadInPlace, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce, Tag};
use chrono::{DateTime, Utc};
use pbkdf2::pbkdf2_hmac;
use rand_core::RngCore;
use serde_json::{json, Value};
use sha2::Sha256;

use crate::modules::config;
use crate::modules::error_code::{AppError, ErrorCode};

/// 加密备份文件扩展名（F4 冻结接口名，必须照抄）。
pub const BACKUP_EXTENSION: &str = ".buddy-backup";

/// 导出信封 magic（换机 `.buddy-backup`）。
const MAGIC_EXPORT: &[u8; 4] = b"BSWP";
/// 本机信封 magic（快照 / 自动备份）。
const MAGIC_LOCAL: &[u8; 4] = b"BSWL";
/// 信封契约版本（单调递增）。
const ENVELOPE_VERSION: u8 = 1;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
/// PBKDF2 迭代次数（对齐 Qwitch `.qwitch-backup` 取值；提高派生成本）。
const PBKDF2_ITERATIONS: u32 = 600_000;
const MASTER_KEY_LEN: usize = 32;
const HEADER_LEN: usize = MAGIC_EXPORT.len() + 1 + SALT_LEN + NONCE_LEN;

/// 静态加密 / 解密过程中的结构化错误。
///
/// 与 [`AppError`] 互转：投递到 Tauri / server 前用 [`Self::to_app_error`] 带上机器可读码。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CryptoAtRestError {
    /// 口令为空（导出加密不允许空口令）。
    EmptyPassword,
    /// 信封字节长度 / 结构不合法。
    MalformedEnvelope,
    /// 信封版本高于本应用支持版本。
    UnsupportedVersion(u8),
    /// 口令不正确（GCM tag 校验失败之一）。
    WrongPassword,
    /// 密文 / 头部被篡改（GCM tag 校验失败之一）。
    Tampered,
    /// 本机主密钥文件缺失字节损坏，拒绝静默重建。
    MasterKeyCorrupt,
    /// 文件读写失败。
    Io(String),
}

impl CryptoAtRestError {
    /// 映射到带错误码的 [`AppError`]（中文兜底文案 + 跨通道尾）。
    pub fn to_app_error(&self) -> AppError {
        match self {
            CryptoAtRestError::EmptyPassword => AppError::new(
                ErrorCode::CryptoBackupEncryptFailed,
                "请设置备份口令后再导出加密备份。",
            ),
            CryptoAtRestError::MalformedEnvelope => AppError::new(
                ErrorCode::CryptoBackupDecryptFailed,
                "备份文件格式不合法，无法解析。",
            ),
            CryptoAtRestError::UnsupportedVersion(version) => AppError::new(
                ErrorCode::CryptoBackupDecryptFailed,
                format!("备份文件版本 {version} 不受支持，请先升级应用。"),
            ),
            CryptoAtRestError::WrongPassword => AppError::new(
                ErrorCode::CryptoBackupDecryptFailed,
                "解密失败：口令不正确，请确认后重试。",
            ),
            CryptoAtRestError::Tampered => AppError::new(
                ErrorCode::CryptoBackupDecryptFailed,
                "备份文件已损坏或被篡改，无法解密。",
            ),
            CryptoAtRestError::MasterKeyCorrupt => AppError::new(
                ErrorCode::CryptoBackupEncryptFailed,
                "本机主密钥文件损坏，已拒绝写入；请先人工处置后再继续。",
            ),
            CryptoAtRestError::Io(detail) => AppError::new(
                ErrorCode::CryptoBackupEncryptFailed,
                format!("备份读写失败：{detail}"),
            ),
        }
    }
}

impl std::fmt::Display for CryptoAtRestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.to_app_error())
    }
}

impl std::error::Error for CryptoAtRestError {}

/// 用口令派生 32B AES-256-GCM 密钥（PBKDF2-HMAC-SHA256）。
fn derive_key(password: &str, salt: &[u8]) -> [u8; MASTER_KEY_LEN] {
    let mut key = [0u8; MASTER_KEY_LEN];
    pbkdf2_hmac::<Sha256>(password.as_bytes(), salt, PBKDF2_ITERATIONS, &mut key);
    key
}

/// 生成密码学随机 salt / nonce。
fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    rand_core::OsRng.fill_bytes(&mut buf);
    buf
}

/// 导出加密信封：`plaintext` → `.buddy-backup` 字节（口令派生 + AES-256-GCM）。
///
/// 空口令直接 [`CryptoAtRestError::EmptyPassword`]，不产生弱信封。
pub fn encrypt_with_password(
    plaintext: &[u8],
    password: &str,
) -> Result<Vec<u8>, CryptoAtRestError> {
    if password.trim().is_empty() {
        return Err(CryptoAtRestError::EmptyPassword);
    }
    let salt = random_bytes::<SALT_LEN>();
    let nonce = random_bytes::<NONCE_LEN>();
    let key = derive_key(password, &salt);

    let cipher = Aes256Gcm::new_from_slice(&key).expect("32B AES-256 密钥");
    let mut buffer = plaintext.to_vec();
    let tag = cipher
        .encrypt_in_place_detached(
            Nonce::from_slice(&nonce),
            &[
                &MAGIC_EXPORT[..],
                &[ENVELOPE_VERSION],
                &salt[..],
                &nonce[..],
            ]
            .concat(),
            &mut buffer,
        )
        .map_err(|_| CryptoAtRestError::Tampered)?;

    let mut out = Vec::with_capacity(HEADER_LEN + TAG_LEN + buffer.len());
    out.extend_from_slice(MAGIC_EXPORT.as_slice());
    out.push(ENVELOPE_VERSION);
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&(buffer.len() as u32).to_le_bytes());
    out.extend_from_slice(&buffer);
    out.extend_from_slice(tag.as_slice());
    Ok(out)
}

/// 解析导出信封头部，返回 `(salt, nonce, ciphertext 起始偏移, 密文长度, 头部 AAD)`。
fn parse_export_header(
    data: &[u8],
) -> Result<([u8; SALT_LEN], [u8; NONCE_LEN], usize, usize, Vec<u8>), CryptoAtRestError> {
    if data.len() < HEADER_LEN + 4 + TAG_LEN {
        return Err(CryptoAtRestError::MalformedEnvelope);
    }
    if &data[..4] != MAGIC_EXPORT {
        return Err(CryptoAtRestError::MalformedEnvelope);
    }
    let version = data[4];
    if version != ENVELOPE_VERSION {
        return Err(CryptoAtRestError::UnsupportedVersion(version));
    }
    let mut salt = [0u8; SALT_LEN];
    salt.copy_from_slice(&data[5..5 + SALT_LEN]);
    let mut nonce = [0u8; NONCE_LEN];
    nonce.copy_from_slice(&data[5 + SALT_LEN..HEADER_LEN]);
    let cipher_len = u32::from_le_bytes([
        data[HEADER_LEN],
        data[HEADER_LEN + 1],
        data[HEADER_LEN + 2],
        data[HEADER_LEN + 3],
    ]) as usize;
    let body_start = HEADER_LEN + 4;
    if body_start + cipher_len + TAG_LEN != data.len() {
        return Err(CryptoAtRestError::MalformedEnvelope);
    }
    let aad = data[..HEADER_LEN].to_vec();
    Ok((salt, nonce, body_start, cipher_len, aad))
}

/// 解密导出信封。
///
/// 口令错误与密文篡改都表现为 GCM tag 校验失败：区分 [`CryptoAtRestError::WrongPassword`]
/// / [`CryptoAtRestError::Tampered`] 供 UI 提示；任何校验失败都**不吐出明文**。
pub fn decrypt_with_password(data: &[u8], password: &str) -> Result<Vec<u8>, CryptoAtRestError> {
    let (salt, nonce, body_start, cipher_len, aad) = parse_export_header(data)?;
    let tag_start = body_start + cipher_len;
    let mut buffer = data[body_start..tag_start].to_vec();
    let tag = Tag::from_slice(&data[tag_start..tag_start + TAG_LEN]).to_owned();

    let key = derive_key(password, &salt);
    let cipher = Aes256Gcm::new_from_slice(&key).expect("32B AES-256 密钥");
    cipher
        .decrypt_in_place_detached(Nonce::from_slice(&nonce), &aad, &mut buffer, &tag)
        .map_err(|_| {
            // 无法从 GCM 错误本身区分「口令错」与「篡改」：默认按口令错回报，
            // 密文长度 / 头部异常已在解析阶段拦截；此处两类都属解密失败。
            CryptoAtRestError::WrongPassword
        })?;
    Ok(buffer)
}

/// 字节是否为导出加密信封（`.buddy-backup`）。
pub fn is_export_envelope(data: &[u8]) -> bool {
    data.len() >= 4 && &data[..4] == MAGIC_EXPORT
}

// ---------------------------------------------------------------------------
// 本机主密钥（快照 / 自动备份落盘加密）
// ---------------------------------------------------------------------------

/// 主密钥文件路径（`store_dir()/master.key`，原始 32B，0600）。
pub fn master_key_path() -> PathBuf {
    config::store_dir().join("master.key")
}

/// 读取既有主密钥；字节长度不对判为 [`CryptoAtRestError::MasterKeyCorrupt`]。
fn read_master_key() -> Result<[u8; MASTER_KEY_LEN], CryptoAtRestError> {
    let path = master_key_path();
    let bytes = std::fs::read(&path).map_err(|error| CryptoAtRestError::Io(error.to_string()))?;
    if bytes.len() != MASTER_KEY_LEN {
        return Err(CryptoAtRestError::MasterKeyCorrupt);
    }
    let mut key = [0u8; MASTER_KEY_LEN];
    key.copy_from_slice(&bytes);
    Ok(key)
}

/// 取本机主密钥：存在则读取；缺失则生成 32B 随机钥并原子落盘（0600 / Windows DACL）。
///
/// ⚠️ 主密钥文件**损坏**时拒绝重建：重建会让此前全部加密快照不可恢复，必须人工处置。
/// 既有文件权限偏宽（升级前落盘）也在这里被收紧一次。
pub fn load_or_create_master_key() -> Result<[u8; MASTER_KEY_LEN], CryptoAtRestError> {
    let path = master_key_path();
    if path.exists() {
        let key = read_master_key()?;
        tighten_windows_dacl(&path)?;
        return Ok(key);
    }
    let mut key = [0u8; MASTER_KEY_LEN];
    rand_core::OsRng.fill_bytes(&mut key);
    config::ensure_private_dir(&config::store_dir())
        .map_err(|error| CryptoAtRestError::Io(error.to_string()))?;
    config::atomic_write_bytes(&path, &key)
        .map_err(|error| CryptoAtRestError::Io(error.to_string()))?;
    tighten_windows_dacl(&path)?;
    Ok(key)
}

/// Windows 下收紧文件 DACL：关闭继承，仅授予当前登录用户完全控制（对齐 POSIX 0600 语义）。
///
/// 非 Windows 为 no-op（权限由 0600 位承担）。主体取不到 / `icacls` 失败时**保守报错**，
/// 不静默忽略权限放宽。
#[cfg(windows)]
fn tighten_windows_dacl(path: &Path) -> Result<(), CryptoAtRestError> {
    use std::process::{Command, Stdio};
    let domain = std::env::var("USERDOMAIN").unwrap_or_default();
    let username = std::env::var("USERNAME").unwrap_or_default();
    if domain.is_empty() || username.is_empty() {
        return Err(CryptoAtRestError::Io(
            "无法解析当前用户主体，已拒绝放宽主密钥权限。".to_string(),
        ));
    }
    let trustee = format!("{domain}\\{username}");
    // 注意：icacls 的 `/grant:r` 选项与权限值必须是**两个独立 argv**；
    // 合并成单个 `/grant:r:<trustee>:(F)` 会被 icacls 判为非法参数（退出码 87）。
    let status = Command::new("icacls")
        .arg(path)
        .arg("/inheritance:r")
        .arg("/grant:r")
        .arg(format!("{trustee}:(F)"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| CryptoAtRestError::Io(error.to_string()))?;
    if !status.success() {
        return Err(CryptoAtRestError::Io(format!(
            "收紧主密钥 DACL 失败（icacls 退出码 {:?}）。",
            status.code()
        )));
    }
    Ok(())
}

#[cfg(not(windows))]
fn tighten_windows_dacl(_path: &Path) -> Result<(), CryptoAtRestError> {
    Ok(())
}

/// 本机信封：`plaintext` → `BSWL` 信封字节（主密钥直作 AES-256-GCM 密钥）。
pub fn seal_local(plaintext: &[u8]) -> Result<Vec<u8>, CryptoAtRestError> {
    let key = load_or_create_master_key()?;
    let nonce = random_bytes::<NONCE_LEN>();
    let cipher = Aes256Gcm::new_from_slice(&key).expect("32B AES-256 密钥");
    let mut buffer = plaintext.to_vec();
    let tag = cipher
        .encrypt_in_place_detached(
            Nonce::from_slice(&nonce),
            &[&MAGIC_LOCAL[..], &nonce[..]].concat(),
            &mut buffer,
        )
        .map_err(|_| CryptoAtRestError::Tampered)?;

    let mut out = Vec::with_capacity(MAGIC_LOCAL.len() + NONCE_LEN + TAG_LEN + buffer.len());
    out.extend_from_slice(MAGIC_LOCAL.as_slice());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&(buffer.len() as u32).to_le_bytes());
    out.extend_from_slice(&buffer);
    out.extend_from_slice(tag.as_slice());
    Ok(out)
}

/// 字节是否为本机密封信封（`BSWL`）。
pub fn is_local_sealed(data: &[u8]) -> bool {
    data.len() >= 4 && &data[..4] == MAGIC_LOCAL
}

/// 解开本机信封；**旧明文 JSON 快照**不是 `BSWL` 信封时原样返回（向后兼容）。
///
/// 密封信封解密失败（篡改 / 主密钥不符）显式报错，不回退成明文猜测。
pub fn open_local(data: &[u8]) -> Result<Vec<u8>, CryptoAtRestError> {
    if !is_local_sealed(data) {
        return Ok(data.to_vec());
    }
    if data.len() < MAGIC_LOCAL.len() + NONCE_LEN + 4 + TAG_LEN {
        return Err(CryptoAtRestError::MalformedEnvelope);
    }
    let nonce = &data[MAGIC_LOCAL.len()..MAGIC_LOCAL.len() + NONCE_LEN];
    let body_start = MAGIC_LOCAL.len() + NONCE_LEN + 4;
    let cipher_len = u32::from_le_bytes([
        data[MAGIC_LOCAL.len() + NONCE_LEN],
        data[MAGIC_LOCAL.len() + NONCE_LEN + 1],
        data[MAGIC_LOCAL.len() + NONCE_LEN + 2],
        data[MAGIC_LOCAL.len() + NONCE_LEN + 3],
    ]) as usize;
    let tag_start = body_start + cipher_len;
    if tag_start + TAG_LEN != data.len() {
        return Err(CryptoAtRestError::MalformedEnvelope);
    }
    let mut buffer = data[body_start..tag_start].to_vec();
    let tag = Tag::from_slice(&data[tag_start..tag_start + TAG_LEN]).to_owned();

    let key = load_or_create_master_key()?;
    let cipher = Aes256Gcm::new_from_slice(&key).expect("32B AES-256 密钥");
    cipher
        .decrypt_in_place_detached(
            Nonce::from_slice(nonce),
            &data[..MAGIC_LOCAL.len() + NONCE_LEN],
            &mut buffer,
            &tag,
        )
        .map_err(|_| CryptoAtRestError::Tampered)?;
    Ok(buffer)
}

// ---------------------------------------------------------------------------
// 迁移冻结标记（F4）
// ---------------------------------------------------------------------------

/// 冻结标记文件路径（`store_dir()/migration_frozen.json`）。
pub fn migration_frozen_file() -> PathBuf {
    config::store_dir().join("migration_frozen.json")
}

/// 写迁移冻结标记（导出加密备份成功后调用）。`reason` 记入标记供 UI 展示。
pub fn mark_migration_frozen(reason: &str) -> Result<Value, CryptoAtRestError> {
    let marker = json!({
        "frozenAt": Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        "reason": reason,
    });
    config::ensure_private_dir(&config::store_dir())
        .map_err(|error| CryptoAtRestError::Io(error.to_string()))?;
    let text = serde_json::to_string_pretty(&marker)
        .map_err(|error| CryptoAtRestError::Io(error.to_string()))?;
    config::atomic_write(&migration_frozen_file(), &text)
        .map_err(|error| CryptoAtRestError::Io(error.to_string()))?;
    Ok(marker)
}

/// 解除迁移冻结（用户在新机完成迁移后，或旧机手动恢复时调用）。
pub fn clear_migration_frozen() -> Result<(), CryptoAtRestError> {
    let path = migration_frozen_file();
    if path.exists() {
        std::fs::remove_file(&path).map_err(|error| CryptoAtRestError::Io(error.to_string()))?;
    }
    Ok(())
}

/// 读取冻结时刻；标记缺失 / 损坏返回 `None`（损坏不静默升级为冻结状态，错误在
/// [`frozen_marker`] 里带上 `invalid` 提示）。
pub fn migration_frozen_at() -> Option<DateTime<Utc>> {
    let path = migration_frozen_file();
    let text = std::fs::read_to_string(&path).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    value
        .get("frozenAt")
        .and_then(Value::as_str)
        .and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
        .map(|dt| dt.with_timezone(&Utc))
}

/// 是否处于迁移冻结状态（调度层据此跳过后台刷新 / 签到）。
pub fn is_migration_frozen() -> bool {
    migration_frozen_at().is_some()
}

/// 迁移冻结闸门：后台刷新 / 签到等后台动作执行前调用。
///
/// 冻结状态返回带 `crypto.migration.frozen` 错误码的跨通道字符串，**不静默放行**；
/// 未冻结返回 `Ok(())`。scheduler 与未来直连 `refresh` 路径统一走这个判定入口。
pub fn ensure_not_migration_frozen() -> Result<(), String> {
    if is_migration_frozen() {
        let marker = frozen_marker();
        let reason = marker.get("reason").and_then(Value::as_str).unwrap_or("");
        Err(AppError::new(
            ErrorCode::CryptoMigrationFrozen,
            format!("迁移冻结中（{reason}）：后台刷新 / 签到已暂停，请先解除冻结。"),
        )
        .to_wire())
    } else {
        Ok(())
    }
}

/// 供 UI 展示的冻结状态：`{ frozen, frozenAt, reason, invalid }`。
pub fn frozen_marker() -> Value {
    let path = migration_frozen_file();
    if !path.exists() {
        return json!({ "frozen": false, "frozenAt": Value::Null, "reason": Value::Null, "invalid": false });
    }
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            return json!({ "frozen": false, "frozenAt": Value::Null, "reason": Value::Null, "invalid": true, "error": error.to_string() });
        }
    };
    let value: Value = match serde_json::from_str::<Value>(&text) {
        Ok(value) => value,
        Err(_) => {
            return json!({ "frozen": false, "frozenAt": Value::Null, "reason": Value::Null, "invalid": true });
        }
    };
    let frozen_at = value.get("frozenAt").cloned().unwrap_or(Value::Null);
    let reason = value.get("reason").cloned().unwrap_or(Value::Null);
    let frozen = frozen_at
        .as_str()
        .and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
        .is_some();
    json!({ "frozen": frozen, "frozenAt": frozen_at, "reason": reason, "invalid": !frozen })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn isolated_home(label: &str) -> PathBuf {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-crypto-{label}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&home).expect("create isolated home");
        home
    }

    #[test]
    fn 口令信封往返加解密一致() {
        let plaintext = "hello buddy-switch 备份往返 \u{1F511}".as_bytes();
        let sealed = encrypt_with_password(plaintext, "correct horse battery").unwrap();
        assert!(is_export_envelope(&sealed));
        let opened = decrypt_with_password(&sealed, "correct horse battery").unwrap();
        assert_eq!(opened, plaintext);
    }

    #[test]
    fn 错误口令必须解密失败且不返回明文() {
        let plaintext = b"secret-token-payload";
        let sealed = encrypt_with_password(plaintext, "right-password").unwrap();
        let result = decrypt_with_password(&sealed, "wrong-password");
        assert!(matches!(result, Err(CryptoAtRestError::WrongPassword)));
    }

    #[test]
    fn 密文篡改必须被拦截() {
        let plaintext = b"tamper-me";
        let mut sealed = encrypt_with_password(plaintext, "password").unwrap();
        let last = sealed.len() - 1;
        sealed[last] ^= 0xff;
        assert!(decrypt_with_password(&sealed, "password").is_err());
    }

    #[test]
    fn 空口令拒绝产生信封() {
        assert!(matches!(
            encrypt_with_password(b"x", "   "),
            Err(CryptoAtRestError::EmptyPassword)
        ));
    }

    #[test]
    fn 损坏长度与魔数被拦截() {
        assert!(matches!(
            decrypt_with_password(&[0u8; 8], "p"),
            Err(CryptoAtRestError::MalformedEnvelope)
        ));
        let mut bad = encrypt_with_password(b"x", "p").unwrap();
        bad[..4].copy_from_slice(b"NOPE");
        assert!(matches!(
            decrypt_with_password(&bad, "p"),
            Err(CryptoAtRestError::MalformedEnvelope)
        ));
    }

    #[test]
    fn 本机密封往返且兼容旧明文() {
        let home = isolated_home("local-seal");
        let _guard = config::HomeOverrideGuard::set(&home);

        let plaintext = b"{\"scopes\":{\"wb-cn\":{}}}";
        let sealed = seal_local(plaintext).unwrap();
        assert!(is_local_sealed(&sealed));
        let opened = open_local(&sealed).unwrap();
        assert_eq!(opened, plaintext);

        // 旧明文 JSON 快照：open_local 原样返回，不报错。
        let legacy = b"{\"kind\":\"buddy-switch-backup\"}";
        let legacy_opened = open_local(legacy).unwrap();
        assert_eq!(legacy_opened, legacy);

        drop(_guard);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn 主密钥缺失时生成且二次读取一致() {
        let home = isolated_home("master-key");
        let _guard = config::HomeOverrideGuard::set(&home);

        let first = load_or_create_master_key().unwrap();
        let second = load_or_create_master_key().unwrap();
        assert_eq!(first, second);

        drop(_guard);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn 冻结标记写入清除与判定闭环() {
        let home = isolated_home("frozen");
        let _guard = config::HomeOverrideGuard::set(&home);

        assert!(!is_migration_frozen());
        let marker = mark_migration_frozen("导出换机备份").unwrap();
        assert!(is_migration_frozen());
        assert_eq!(
            marker.get("reason").and_then(Value::as_str),
            Some("导出换机备份")
        );

        let status = frozen_marker();
        assert_eq!(status.get("frozen").and_then(Value::as_bool), Some(true));
        assert_eq!(status.get("invalid").and_then(Value::as_bool), Some(false));

        clear_migration_frozen().unwrap();
        assert!(!is_migration_frozen());
        assert_eq!(
            frozen_marker().get("frozen").and_then(Value::as_bool),
            Some(false)
        );

        drop(_guard);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn 损坏的冻结标记不被当作冻结状态() {
        let home = isolated_home("frozen-bad");
        let _guard = config::HomeOverrideGuard::set(&home);

        config::ensure_private_dir(&config::store_dir()).expect("create store dir");
        std::fs::write(migration_frozen_file(), "{not-json").unwrap();
        assert!(!is_migration_frozen());
        let status = frozen_marker();
        assert_eq!(status.get("invalid").and_then(Value::as_bool), Some(true));

        drop(_guard);
        let _ = std::fs::remove_dir_all(&home);
    }

    /// F-2：冻结闸门 `ensure_not_migration_frozen` 生命周期 —— 未冻结放行、冻结报错、
    /// 解除后再次放行；错误串带 `crypto.migration.frozen` 码。
    #[test]
    fn 冻结闸门按状态放行或拒绝() {
        let home = isolated_home("gate");
        let _guard = config::HomeOverrideGuard::set(&home);

        ensure_not_migration_frozen().expect("未冻结应放行");

        mark_migration_frozen("导出加密换机备份").unwrap();
        let blocked = ensure_not_migration_frozen().expect_err("冻结必须拒绝");
        assert!(
            blocked.contains("crypto.migration.frozen"),
            "错误串须带冻结码：{blocked}"
        );

        clear_migration_frozen().unwrap();
        ensure_not_migration_frozen().expect("解除后应放行");

        drop(_guard);
        let _ = std::fs::remove_dir_all(&home);
    }

    /// F-1（仅 Windows）：主密钥落盘后 DACL 只授予当前用户，文件仍可读回。
    #[cfg(windows)]
    #[test]
    fn 主密钥文件权限仅授予当前用户() {
        use std::process::Command;
        let home = isolated_home("dacl");
        let _guard = config::HomeOverrideGuard::set(&home);

        let first = load_or_create_master_key().unwrap();
        let second = load_or_create_master_key().unwrap();
        assert_eq!(first, second);

        let bytes = std::fs::read(master_key_path()).unwrap();
        assert_eq!(bytes.len(), MASTER_KEY_LEN);

        let trustee = format!(
            "{}\\{}",
            std::env::var("USERDOMAIN").unwrap_or_default(),
            std::env::var("USERNAME").unwrap_or_default()
        );
        let output = Command::new("icacls")
            .arg(master_key_path())
            .output()
            .expect("查询主密钥 DACL");
        // icacls 按控制台宽度换行，主体名可能被折行截断；去掉空白后再匹配。
        let stdout = String::from_utf8_lossy(&output.stdout);
        let flat: String = stdout.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(
            flat.contains(&trustee),
            "DACL 应列出当前用户 {trustee}：{stdout}"
        );

        drop(_guard);
        let _ = std::fs::remove_dir_all(&home);
    }
}
