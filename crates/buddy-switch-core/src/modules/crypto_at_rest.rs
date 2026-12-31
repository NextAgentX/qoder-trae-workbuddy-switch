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

/// 清零敏感字节缓冲：逐字节 `write_volatile` 写 0，再加编译器栅栏，避免编译器优化掉清零。
///
/// **已清零点（本文件内的临时主密钥 / 派生密钥 / 钥材缓冲）**：
/// - [`derive_key`] 返回的派生密钥在构造 AES  cipher 后，调用方清零本地副本；
/// - [`wincred::save`] 的 `blob` 堆 Vec（32B 主密钥副本）在 `CredWriteW` 返回后清零；
/// - [`read_master_key_file`] 读入 `master.key` 的堆 Vec 在拷贝进栈数组后清零；
/// - [`seal_local`] / [`open_local`] 的本地主密钥副本在构造 cipher 后清零。
///
/// **不能 / 不必清零的点及原因**：
/// - 作为返回值移出本函数的明文 / 密钥数组（move 语义，所有权交给调用方，本地槽位随返回拷贝失效）；
/// - AES cipher 内部保留的密钥材料（`aes-gcm` crate 实现，超出本文件范围，不在本层清零）；
/// - 凭据管理器 blob 由 `CredFree` 释放；salt / nonce / AAD / 信封头部非秘密，无需清零；
/// - 解密结果明文 buffer 即调用方要取回的明文，不能在返回前清零。
fn zeroize(buf: &mut [u8]) {
    for byte in buf.iter_mut() {
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
}

/// 主密钥版本标签：由主密钥确定性派生（SHA-256 首字节），用于把本机信封 AAD
/// 绑定到「当前主密钥版本」。
///
/// 主密钥轮换 / 误用别的机器钥材时标签不同，AAD 随之不同，GCM tag 必然校验失败；
/// 与纯密钥校验互为冗余上下文，便于排障时区分「钥材不符」。
fn master_key_version_tag(key: &[u8; MASTER_KEY_LEN]) -> u8 {
    use sha2::Digest;
    let mut hasher = Sha256::new();
    hasher.update(key);
    hasher.finalize()[0]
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
    let mut key = derive_key(password, &salt);

    let cipher = Aes256Gcm::new_from_slice(&key).expect("32B AES-256 密钥");
    zeroize(&mut key);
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
// 返回值是 5 元素元组，类型较深；局部放行 type_complexity，抽结构体不改变头部解析语义。
#[allow(clippy::type_complexity)]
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

    let mut key = derive_key(password, &salt);
    let cipher = Aes256Gcm::new_from_slice(&key).expect("32B AES-256 密钥");
    zeroize(&mut key);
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

/// 主密钥存储来源：系统钥匙串优先，失败 / 未接入回落文件兜底。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySource {
    /// 系统钥匙串（Windows 凭据管理器 / macOS 钥匙串）。
    Keyring,
    /// 文件兜底（`master.key`，0600 / Windows DACL）。
    FileFallback,
}

impl KeySource {
    fn as_str(self) -> &'static str {
        match self {
            KeySource::Keyring => "keyring",
            KeySource::FileFallback => "file",
        }
    }
}

/// 环境变量强制主密钥走文件兜底（headless / Docker / 测试 / 排障）。
/// 测试构建由 `key_store_forced_file` 恒 true 接管，该常量仅生产分支读取，故允许在测试构建闲置。
#[allow(dead_code)]
const KEY_STORE_ENV: &str = "BUDDY_SWITCH_KEY_STORE";

/// 是否强制文件兜底：`BUDDY_SWITCH_HOME` 隔离目录（开发 / 便携 / 集成测试）、测试构建
/// （`#[cfg(test)]`）恒为 true，避免覆盖默认 store 的全局系统钥匙串条目；生产构建还读取
/// 环境变量 `BUDDY_SWITCH_KEY_STORE=file`（headless / Docker / 排障）。
///
/// 显式钥匙串往返用例（`钥匙串凭据条目写入读回并清理`）直接调 [`wincred`]，不经过本判定。
fn key_store_forced_file() -> bool {
    #[cfg(test)]
    {
        true
    }
    #[cfg(not(test))]
    {
        key_store_forced_file_for(
            config::home_dir_overridden(),
            std::env::var(KEY_STORE_ENV).ok().as_deref(),
        )
    }
}

/// [`key_store_forced_file`] 的纯判定：隔离 home 或显式 `BUDDY_SWITCH_KEY_STORE=file`
/// 都必须完全跳过系统钥匙串读写（只走 `master.key` 文件）。单测可直接覆盖两条输入。
fn key_store_forced_file_for(home_overridden: bool, key_store_env: Option<&str>) -> bool {
    home_overridden || key_store_env == Some("file")
}

/// 系统钥匙串后端接缝：读取已有主密钥。
///
/// - Windows：凭据管理器（`advapi32` 直接 FFI，见 [`wincred`]）；
/// - macOS：系统 `security` 命令行（`find-generic-password`）；
/// - Linux：优先 `secret-tool`（libsecret），不可用 / 失败回落文件兜底；
/// - 其它未接入平台返回 `Err` 触发文件兜底。未找到钥材返回 `Ok(None)`，不算后端故障。
fn keyring_backend_load() -> Result<Option<[u8; MASTER_KEY_LEN]>, String> {
    #[cfg(windows)]
    {
        wincred::load()
    }
    #[cfg(target_os = "macos")]
    {
        backend_load(CliSpec::MacosSecurity, &ProcRunner)
    }
    #[cfg(target_os = "linux")]
    {
        if secret_tool_available() {
            backend_load(CliSpec::LinuxSecretTool, &ProcRunner)
        } else {
            Err("secret-tool 不可用，主密钥回落文件兜底".to_string())
        }
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        Err("当前平台未接入系统钥匙串，回落文件兜底".to_string())
    }
}

/// 系统钥匙串后端接缝：写入主密钥。失败由上层回落文件兜底。
fn keyring_backend_save(key: &[u8; MASTER_KEY_LEN]) -> Result<(), String> {
    #[cfg(windows)]
    {
        wincred::save(key)
    }
    #[cfg(target_os = "macos")]
    {
        backend_save(CliSpec::MacosSecurity, &ProcRunner, key)
    }
    #[cfg(target_os = "linux")]
    {
        if secret_tool_available() {
            backend_save(CliSpec::LinuxSecretTool, &ProcRunner, key)
        } else {
            Err("secret-tool 不可用，主密钥回落文件兜底".to_string())
        }
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        Err("当前平台未接入系统钥匙串，回落文件兜底".to_string())
    }
}

// ---------------------------------------------------------------------------
// 非 Windows CLI 钥匙串后端（可注入命令执行器；不引入第三方 crate）
// ---------------------------------------------------------------------------

/// 主密钥在 CLI 钥匙串里以十六进制串落库（避免原始非 UTF-8 字节穿过 argv / stdin）。
#[allow(dead_code)]
const KEY_HEX_LEN: usize = MASTER_KEY_LEN * 2;

/// CLI 后端规格：区分 macOS `security` 与 Linux `secret-tool`，命令构造为纯函数，
/// 便于在任意平台用注入 runner 单测覆盖。
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CliSpec {
    MacosSecurity,
    LinuxSecretTool,
}

/// 一条待执行的命令：程序、参数、可选 stdin 载荷。
#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq)]
struct CliCall {
    program: String,
    args: Vec<String>,
    stdin: Option<Vec<u8>>,
}

/// 命令执行结果（stdout 全量、stderr 文本、退出码；超时由 runner 判定）。
#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq)]
struct CmdOutput {
    exit_code: i32,
    stdout: Vec<u8>,
    stderr: String,
}

/// 可注入命令执行器：生产走 [`ProcRunner`] 真实子进程；测试注入内存 runner，
/// 不触发真实 `security` / `secret-tool`。
#[allow(dead_code)]
trait CommandRunner {
    fn run(&self, call: &CliCall) -> Result<CmdOutput, String>;
}

/// 生产 runner：spawn 子进程，最多等待 5 秒，超时杀进程并报错（避免挂死）。
#[allow(dead_code)]
struct ProcRunner;

impl CommandRunner for ProcRunner {
    fn run(&self, call: &CliCall) -> Result<CmdOutput, String> {
        use std::io::Read;
        use std::io::Write;
        use std::process::{Command, Stdio};

        let mut child = Command::new(&call.program)
            .args(&call.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("无法启动 {}：{error}", call.program))?;

        if let Some(stdin) = call.stdin.as_deref() {
            if let Some(mut stdin_handle) = child.stdin.take() {
                stdin_handle
                    .write_all(stdin)
                    .map_err(|error| format!("写入 stdin 失败：{error}"))?;
                stdin_handle
                    .flush()
                    .map_err(|error| format!("flush stdin 失败：{error}"))?;
            }
        }

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            match child.try_wait().map_err(|error| error.to_string())? {
                Some(status) => {
                    let mut stdout = Vec::new();
                    if let Some(mut out) = child.stdout.take() {
                        out.read_to_end(&mut stdout)
                            .map_err(|error| format!("读取 stdout 失败：{error}"))?;
                    }
                    let mut stderr = String::new();
                    if let Some(mut err) = child.stderr.take() {
                        err.read_to_string(&mut stderr)
                            .map_err(|error| format!("读取 stderr 失败：{error}"))?;
                    }
                    return Ok(CmdOutput {
                        exit_code: status.code().unwrap_or(-1),
                        stdout,
                        stderr,
                    });
                }
                None => {
                    if std::time::Instant::now() >= deadline {
                        let _ = child.kill();
                        // 超时杀掉后回收子进程，避免 Linux 上留下僵尸进程。
                        let _ = child.wait();
                        return Err(format!("{} 执行超时（>5s）", call.program));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        }
    }
}

/// 主密钥 → 十六进制串。
#[allow(dead_code)]
fn encode_key_hex(key: &[u8; MASTER_KEY_LEN]) -> String {
    let mut out = String::with_capacity(KEY_HEX_LEN);
    for byte in key {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// 十六进制串 → 主密钥；非 hex / 长度不符 / 含多余内容一律拒绝。
#[allow(dead_code)]
fn decode_key_hex(hex: &str) -> Result<[u8; MASTER_KEY_LEN], String> {
    let trimmed = hex.trim();
    if trimmed.len() != KEY_HEX_LEN {
        return Err(format!(
            "钥匙串主密钥长度异常（{} 字符），已拒绝取用",
            trimmed.len()
        ));
    }
    let mut key = [0u8; MASTER_KEY_LEN];
    for (index, pair) in trimmed.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let high = (pair[0] as char)
            .to_digit(16)
            .ok_or("钥材含非法十六进制字符")?;
        let low = (pair[1] as char)
            .to_digit(16)
            .ok_or("钥材含非法十六进制字符")?;
        key[index] = (high * 16 + low) as u8;
    }
    Ok(key)
}

/// 解析 CLI 输出：去掉首尾空白 / 换行后解码；空输出视为条目不存在。
#[allow(dead_code)]
fn parse_key_output(stdout: &[u8]) -> Result<Option<[u8; MASTER_KEY_LEN]>, String> {
    let text = String::from_utf8_lossy(stdout);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    Ok(Some(decode_key_hex(trimmed)?))
}

/// 读取命令构造：`security find-generic-password` / `secret-tool lookup`。
#[allow(dead_code)]
fn load_cmd(spec: CliSpec) -> CliCall {
    match spec {
        CliSpec::MacosSecurity => CliCall {
            program: "security".to_string(),
            args: vec![
                "find-generic-password".to_string(),
                "-s".to_string(),
                "buddy-switch".to_string(),
                "-a".to_string(),
                "master-key".to_string(),
                "-w".to_string(),
            ],
            stdin: None,
        },
        CliSpec::LinuxSecretTool => CliCall {
            program: "secret-tool".to_string(),
            args: vec![
                "lookup".to_string(),
                "service".to_string(),
                "buddy-switch".to_string(),
                "username".to_string(),
                "master-key".to_string(),
            ],
            stdin: None,
        },
    }
}

/// 写入命令构造：`security add-generic-password -U` / `secret-tool store`（secret 走 stdin）。
#[allow(dead_code)]
fn save_cmd(spec: CliSpec, key: &[u8; MASTER_KEY_LEN]) -> CliCall {
    let hex = encode_key_hex(key);
    match spec {
        CliSpec::MacosSecurity => CliCall {
            program: "security".to_string(),
            args: vec![
                "add-generic-password".to_string(),
                "-U".to_string(),
                "-s".to_string(),
                "buddy-switch".to_string(),
                "-a".to_string(),
                "master-key".to_string(),
                "-w".to_string(),
                hex,
            ],
            stdin: None,
        },
        CliSpec::LinuxSecretTool => CliCall {
            program: "secret-tool".to_string(),
            args: vec![
                "store".to_string(),
                "--label=buddy-switch master key".to_string(),
                "service".to_string(),
                "buddy-switch".to_string(),
                "username".to_string(),
                "master-key".to_string(),
            ],
            stdin: Some(hex.into_bytes()),
        },
    }
}

/// 删除命令构造：`security delete-generic-password` / `secret-tool clear`。
#[allow(dead_code)]
fn clear_cmd(spec: CliSpec) -> CliCall {
    match spec {
        CliSpec::MacosSecurity => CliCall {
            program: "security".to_string(),
            args: vec![
                "delete-generic-password".to_string(),
                "-s".to_string(),
                "buddy-switch".to_string(),
                "-a".to_string(),
                "master-key".to_string(),
            ],
            stdin: None,
        },
        CliSpec::LinuxSecretTool => CliCall {
            program: "secret-tool".to_string(),
            args: vec![
                "clear".to_string(),
                "service".to_string(),
                "buddy-switch".to_string(),
                "username".to_string(),
                "master-key".to_string(),
            ],
            stdin: None,
        },
    }
}

/// 读取命令非 0 退出时判定是否为「条目不存在」：
/// - macOS `security`：退出码 44，或 stderr 明示 not found；
/// - Linux `secret-tool`：退出码 1 且 stderr 为空（未命中无输出），或 stderr 明示 not found；
///   其它非 0 退出视为后端故障上抛，由上层回落文件兜底并明示 degraded 原因。
#[allow(dead_code)]
fn cli_load_not_found(spec: CliSpec, output: &CmdOutput) -> bool {
    if output.exit_code == 0 {
        return false;
    }
    let stderr = output.stderr.to_lowercase();
    let says_not_found = stderr.contains("not found")
        || stderr.contains("could not be found")
        || stderr.contains("no such");
    match spec {
        CliSpec::MacosSecurity => output.exit_code == 44 || says_not_found,
        CliSpec::LinuxSecretTool => {
            says_not_found || (output.exit_code == 1 && stderr.trim().is_empty())
        }
    }
}

/// 后端读取：条目不存在按 `Ok(None)` 处理；其它非 0 退出上抛为后端故障，输出解析失败上抛。
#[allow(dead_code)]
fn backend_load(
    spec: CliSpec,
    runner: &dyn CommandRunner,
) -> Result<Option<[u8; MASTER_KEY_LEN]>, String> {
    let call = load_cmd(spec);
    let output = runner.run(&call)?;
    if output.exit_code != 0 {
        if cli_load_not_found(spec, &output) {
            return Ok(None);
        }
        return Err(format!(
            "CLI 钥匙串读取失败（退出码 {}）：{}",
            output.exit_code, output.stderr
        ));
    }
    parse_key_output(&output.stdout)
}

/// 后端写入：非 0 退出上抛，由上层回落文件兜底。
#[allow(dead_code)]
fn backend_save(
    spec: CliSpec,
    runner: &dyn CommandRunner,
    key: &[u8; MASTER_KEY_LEN],
) -> Result<(), String> {
    let call = save_cmd(spec, key);
    let output = runner.run(&call)?;
    if output.exit_code != 0 {
        return Err(format!(
            "CLI 钥匙串写入失败（退出码 {}）：{}",
            output.exit_code, output.stderr
        ));
    }
    Ok(())
}

/// Linux：`secret-tool` 是否在 PATH 中可执行；缺失则回落文件兜底。
#[cfg(target_os = "linux")]
fn secret_tool_available() -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|dir| dir.join("secret-tool").is_file())
}

/// 非 Linux 编译占位（避免 `secret_tool_available` 未声明引用；其它平台不调用）。
#[cfg(not(target_os = "linux"))]
#[allow(dead_code)]
fn secret_tool_available() -> bool {
    false
}

/// Windows 凭据管理器 FFI 后端（`advapi32`，不引入第三方 crate）。
///
/// 主密钥以 `CRED_TYPE_GENERIC` 条目落在本机凭据管理器，目标名 `buddy-switch/master-key`；
/// 仅 `#[cfg(windows)]` 编译，macOS / Linux 走文件兜底并在 spec 注明边界。
#[cfg(windows)]
mod wincred {
    use super::zeroize;
    use super::MASTER_KEY_LEN;

    /// `CRED_TYPE_GENERIC`（凭据类型：通用凭据）。
    const CRED_TYPE_GENERIC: u32 = 1;
    /// `CRED_PERSIST_LOCAL_MACHINE`（仅本机持久化，不漫游域账号）。
    const CRED_PERSIST_LOCAL_MACHINE: u32 = 2;
    /// 凭据条目目标名（命名空间前缀避免与其它应用撞名）。
    const TARGET_NAME: &str = "buddy-switch/master-key";

    #[repr(C)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    /// `CREDENTIALW`（wincred.h）；字段顺序与宽字符指针对齐 ABI。
    #[repr(C)]
    struct CredentialW {
        flags: u32,
        credential_type: u32,
        target_name: *mut u16,
        comment: *mut u16,
        last_written: FileTime,
        blob_size: u32,
        blob: *mut u8,
        persist: u32,
        attribute_count: u32,
        attributes: *mut core::ffi::c_void,
        target_alias: *mut u16,
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn CredReadW(
            target: *const u16,
            credential_type: u32,
            flags: u32,
            credential: *mut *mut CredentialW,
        ) -> i32;
        fn CredWriteW(credential: *mut CredentialW, flags: u32) -> i32;
        #[allow(dead_code)]
        fn CredDeleteW(target: *const u16, credential_type: u32, flags: u32) -> i32;
        fn CredFree(buffer: *mut core::ffi::c_void);
    }

    fn target_name_wide() -> Vec<u16> {
        TARGET_NAME.encode_utf16().chain([0u16]).collect()
    }

    /// 读取主密钥；`Ok(None)` = 凭据管理器中尚无该条目（首次运行）。
    pub fn load() -> Result<Option<[u8; MASTER_KEY_LEN]>, String> {
        let name = target_name_wide();
        let mut cred: *mut CredentialW = core::ptr::null_mut();
        let ok = unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred) };
        if ok == 0 {
            // 读失败（含 ERROR_NOT_FOUND 1168）一律视为未找到；上层回落文件兜底。
            return Ok(None);
        }
        let result = unsafe {
            if cred.is_null() || (*cred).blob_size != MASTER_KEY_LEN as u32 {
                Err("钥匙串主密钥长度异常，已拒绝取用".to_string())
            } else {
                let mut key = [0u8; MASTER_KEY_LEN];
                core::ptr::copy_nonoverlapping((*cred).blob, key.as_mut_ptr(), MASTER_KEY_LEN);
                Ok(Some(key))
            }
        };
        unsafe { CredFree(cred as *mut core::ffi::c_void) };
        result
    }

    /// 写入主密钥到凭据管理器；`CredWriteW` 内部复制 blob，入参 vec 在调用期间存活。
    pub fn save(key: &[u8; MASTER_KEY_LEN]) -> Result<(), String> {
        let mut name = target_name_wide();
        let mut blob = key.to_vec();
        let mut credential = CredentialW {
            flags: 0,
            credential_type: CRED_TYPE_GENERIC,
            target_name: name.as_mut_ptr(),
            comment: core::ptr::null_mut(),
            last_written: FileTime { low: 0, high: 0 },
            blob_size: MASTER_KEY_LEN as u32,
            blob: blob.as_mut_ptr(),
            persist: CRED_PERSIST_LOCAL_MACHINE,
            attribute_count: 0,
            attributes: core::ptr::null_mut(),
            target_alias: core::ptr::null_mut(),
        };
        let ok = unsafe { CredWriteW(&mut credential, 0) };
        // CredWriteW 内部已复制 blob；返回后清零本地 32B 主密钥副本。
        zeroize(&mut blob);
        if ok == 0 {
            return Err("写入 Windows 凭据管理器失败".to_string());
        }
        Ok(())
    }

    /// 删除主密钥凭据条目（测试清理用；生产路径不主动删钥匙串条目）。
    #[allow(dead_code)]
    pub fn clear() -> Result<(), String> {
        let name = target_name_wide();
        let ok = unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) };
        if ok == 0 {
            return Err("删除凭据条目失败".to_string());
        }
        Ok(())
    }
}

/// 读取既有主密钥文件；字节长度不对判为 [`CryptoAtRestError::MasterKeyCorrupt`]。
///
/// 主密钥被全 0 / 截断时优先回退同目录 `master.key.bak`（写前由
/// [`write_master_key_file`] 保留）；`.bak` 也不可用才保持原错误（拒绝静默重建新钥）。
fn read_master_key_file() -> Result<[u8; MASTER_KEY_LEN], CryptoAtRestError> {
    let path = master_key_path();
    let mut bytes =
        std::fs::read(&path).map_err(|error| CryptoAtRestError::Io(error.to_string()))?;
    if bytes.len() != MASTER_KEY_LEN || bytes.iter().all(|byte| *byte == 0) {
        let reason = if bytes.len() != MASTER_KEY_LEN {
            "主密钥长度不对"
        } else {
            "主密钥全为 0"
        };
        if let Ok(mut backup) = std::fs::read(super::lastgood::bak_path(&path)) {
            if backup.len() == MASTER_KEY_LEN && backup.iter().any(|byte| *byte != 0) {
                let mut key = [0u8; MASTER_KEY_LEN];
                key.copy_from_slice(&backup);
                zeroize(&mut backup);
                zeroize(&mut bytes);
                super::lastgood::note_recovery(&path, reason);
                return Ok(key);
            }
            zeroize(&mut backup);
        }
        zeroize(&mut bytes);
        return Err(CryptoAtRestError::MasterKeyCorrupt);
    }
    let mut key = [0u8; MASTER_KEY_LEN];
    key.copy_from_slice(&bytes);
    zeroize(&mut bytes);
    Ok(key)
}

/// 把主密钥写入文件兜底（0600 / Windows DACL）。
///
/// 覆盖前把现有仍是 32B 的有效主密钥保留为 `master.key.bak`。
fn write_master_key_file(key: &[u8; MASTER_KEY_LEN]) -> Result<(), CryptoAtRestError> {
    let path = master_key_path();
    config::ensure_private_dir(&config::store_dir())
        .map_err(|error| CryptoAtRestError::Io(error.to_string()))?;
    super::lastgood::keep_before_write(&path, |candidate| {
        candidate.len() == MASTER_KEY_LEN && candidate.iter().any(|byte| *byte != 0)
    })
    .map_err(|error| CryptoAtRestError::Io(error.to_string()))?;
    config::atomic_write_bytes_with_fsync(&path, key, true)
        .map_err(|error| CryptoAtRestError::Io(error.to_string()))?;
    tighten_windows_dacl(&path)
}

/// 主密钥解析的纯决策结果（实际钥材由调用方按 `choice` 取用 / 生成）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MasterKeyChoice {
    /// 以 `master.key` 文件为准（历史密封数据由它加密）。
    File,
    /// 文件缺失，采用系统钥匙串中的既有钥材并落盘为 `master.key`。
    Keyring,
    /// 两者都不存在，生成新钥。
    Generate,
}

/// 主密钥解析后要执行的持久化写回动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MasterKeyDecision {
    choice: MasterKeyChoice,
    write_file: bool,
    write_keyring: bool,
}

/// 主密钥解析决策（纯函数，不读写文件 / 钥匙串）。
///
/// 规则（防止钥匙串条目被其它 home 覆盖后无法解开历史快照）：
/// - `master.key` 存在 ⇒ **文件优先**；钥匙串缺失或与文件不同 ⇒ 把文件钥材写回钥匙串同步；
/// - 文件不存在但钥匙串有钥材 ⇒ 采用钥匙串钥材并落盘成 `master.key`（不另生成新钥）；
/// - 两者都无 ⇒ 生成新钥并双写；
/// - `allow_keyring=false`（`BUDDY_SWITCH_HOME` 隔离目录 / 强制文件兜底）⇒ 完全忽略钥匙串，
///   既不读取也不写回；文件缺失时直接生成新文件钥。
fn decide_master_key(
    file_key: Option<&[u8; MASTER_KEY_LEN]>,
    keyring_key: Option<&[u8; MASTER_KEY_LEN]>,
    allow_keyring: bool,
) -> MasterKeyDecision {
    let keyring_key = if allow_keyring { keyring_key } else { None };
    match (file_key, keyring_key) {
        (Some(file), Some(keyring)) => MasterKeyDecision {
            choice: MasterKeyChoice::File,
            write_file: false,
            write_keyring: keyring != file,
        },
        (Some(_), None) => MasterKeyDecision {
            choice: MasterKeyChoice::File,
            write_file: false,
            write_keyring: allow_keyring,
        },
        (None, Some(_)) => MasterKeyDecision {
            choice: MasterKeyChoice::Keyring,
            write_file: true,
            write_keyring: false,
        },
        (None, None) => MasterKeyDecision {
            choice: MasterKeyChoice::Generate,
            write_file: true,
            write_keyring: allow_keyring,
        },
    }
}

/// 取本机主密钥：`master.key` 文件优先；文件缺失时采用钥匙串既有钥材并落盘；
/// 两者都无才生成新钥并双写。`BUDDY_SWITCH_HOME` 隔离目录下完全跳过系统钥匙串。
///
/// ⚠️ 主密钥文件**损坏**时拒绝重建：重建会让此前全部加密快照不可恢复，必须人工处置。
/// 既有文件权限偏宽（升级前落盘）也会在进程内首次读取时被收紧一次（见
/// [`tighten_windows_dacl_once`]）。
pub fn load_or_create_master_key() -> Result<[u8; MASTER_KEY_LEN], CryptoAtRestError> {
    let allow_keyring = !key_store_forced_file();

    // 1. 文件存在 ⇒ 以文件为准（损坏则直接报错，绝不拿钥匙串或新钥覆盖）。
    let path = master_key_path();
    let file_key = if path.exists() {
        let key = read_master_key_file()?;
        tighten_windows_dacl_once(&path)?;
        Some(key)
    } else {
        None
    };

    // 2. 仅当未强制文件兜底且不是隔离 home 时读取钥匙串；读取失败视为缺失。
    let keyring_key = if allow_keyring {
        keyring_backend_load().ok().flatten()
    } else {
        None
    };

    let decision = decide_master_key(file_key.as_ref(), keyring_key.as_ref(), allow_keyring);
    match decision.choice {
        MasterKeyChoice::File => {
            let key = file_key.ok_or(CryptoAtRestError::MasterKeyCorrupt)?;
            if decision.write_keyring {
                // 失败不影响文件主路径；下次启动会再次尝试同步。
                let _ = keyring_backend_save(&key);
            }
            Ok(key)
        }
        MasterKeyChoice::Keyring => {
            let key = keyring_key.ok_or(CryptoAtRestError::MasterKeyCorrupt)?;
            if decision.write_file {
                write_master_key_file(&key)?;
            }
            Ok(key)
        }
        MasterKeyChoice::Generate => {
            let mut key = [0u8; MASTER_KEY_LEN];
            rand_core::OsRng.fill_bytes(&mut key);
            if decision.write_file {
                write_master_key_file(&key)?;
            }
            if decision.write_keyring {
                let _ = keyring_backend_save(&key);
            }
            Ok(key)
        }
    }
}

/// 主密钥存储来源与降级状态（供 UI 明示「未使用系统钥匙串，文件兜底」）。
///
/// 返回 `{ source, degraded, reason }`：`degraded=true` 表示当前走文件兜底而非系统钥匙串。
/// v8 起 `master.key` 文件是权威来源：文件存在时 `source` 恒为 `file` 并说明原因；钥匙串
/// 仅在文件缺失时提供钥材，或在文件存在时作为同步副本。
pub fn master_key_status() -> Value {
    let forced_file = key_store_forced_file();
    let home_overridden = config::home_dir_overridden();
    let file_exists = master_key_path().exists();
    let (source, reason) = if file_exists {
        let reason = if forced_file && home_overridden {
            "主密钥文件 master.key 存在，按文件优先规则使用；当前为 BUDDY_SWITCH_HOME 隔离目录，不读写系统钥匙串。"
        } else if forced_file {
            "主密钥文件 master.key 存在，按文件优先规则使用；当前已强制文件兜底。"
        } else {
            "主密钥文件 master.key 存在，按文件优先规则使用；系统钥匙串缺失或不同时会自动回写同步。"
        };
        (KeySource::FileFallback, reason)
    } else if forced_file && home_overridden {
        (
            KeySource::FileFallback,
            "当前为 BUDDY_SWITCH_HOME 隔离目录，主密钥仅使用文件兜底，不读写系统钥匙串。",
        )
    } else if forced_file {
        (KeySource::FileFallback, "已通过环境变量强制文件兜底。")
    } else {
        match keyring_backend_load() {
            Ok(Some(_)) => (KeySource::Keyring, ""),
            Ok(None) => (
                KeySource::FileFallback,
                "系统钥匙串尚无主密钥条目，当前使用主密钥文件兜底。",
            ),
            Err(_) => (
                KeySource::FileFallback,
                "系统钥匙串不可用或未接入，主密钥落盘为 0600/DACL 文件兜底。",
            ),
        }
    };
    json!({
        "source": source.as_str(),
        "degraded": source == KeySource::FileFallback,
        "reason": reason,
    })
}

/// Windows 下收紧文件 DACL：关闭继承，仅授予当前登录用户完全控制（对齐 POSIX 0600 语义）。
///
/// 非 Windows 为 no-op（权限由 0600 位承担）。主体取不到 / `icacls` 失败时**保守报错**，
/// 不静默忽略权限放宽。
#[cfg(windows)]
fn tighten_windows_dacl(path: &Path) -> Result<(), CryptoAtRestError> {
    use std::os::windows::process::CommandExt;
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
    // `CREATE_NO_WINDOW`：GUI 进程（无控制台）每次 spawn 控制台程序都会弹窗，Windows 11
    // 默认交给 Windows Terminal ⇒ 标题为 `C:\WINDOWS\system32\icacls` 的窗口反复闪烁。
    let status = Command::new("icacls")
        .arg(path)
        .arg("/inheritance:r")
        .arg("/grant:r")
        .arg(format!("{trustee}:(F)"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(0x0800_0000)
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

/// 同一进程内每个路径只收紧一次 DACL（读取路径专用）。
///
/// 每次 [`seal_local`] / [`open_local`] 都会经 [`load_or_create_master_key`] 走到读取分支；
/// 若每次都 spawn `icacls`，界面轮询期间会每几秒起一个子进程（浪费开销，旧实现未隐藏窗口时
/// 还表现为终端反复闪）。收紧是幂等的，这里按路径记住已成功的收紧结果：进程内首次读取仍会
/// 纠正升级前落盘的宽权限文件，之后不再重复调用。
#[cfg(windows)]
fn tighten_windows_dacl_once(path: &Path) -> Result<(), CryptoAtRestError> {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};

    static DONE: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    let done = DONE.get_or_init(|| Mutex::new(HashSet::new()));
    if let Ok(guard) = done.lock() {
        if guard.contains(path) {
            return Ok(());
        }
    }
    tighten_windows_dacl(path)?;
    if let Ok(mut guard) = done.lock() {
        guard.insert(path.to_path_buf());
    }
    Ok(())
}

#[cfg(not(windows))]
fn tighten_windows_dacl_once(_path: &Path) -> Result<(), CryptoAtRestError> {
    Ok(())
}

/// 本机信封：`plaintext` → `BSWL` 信封字节（主密钥直作 AES-256-GCM 密钥）。
pub fn seal_local(plaintext: &[u8]) -> Result<Vec<u8>, CryptoAtRestError> {
    let mut key = load_or_create_master_key()?;
    let nonce = random_bytes::<NONCE_LEN>();
    let version_tag = master_key_version_tag(&key);
    let cipher = Aes256Gcm::new_from_slice(&key).expect("32B AES-256 密钥");
    zeroize(&mut key);
    let mut buffer = plaintext.to_vec();
    let aad = [&MAGIC_LOCAL[..], &nonce[..], &[version_tag]].concat();
    let tag = cipher
        .encrypt_in_place_detached(Nonce::from_slice(&nonce), &aad, &mut buffer)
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

    let mut key = load_or_create_master_key()?;
    let version_tag = master_key_version_tag(&key);
    let aad = [&data[..MAGIC_LOCAL.len() + NONCE_LEN], &[version_tag]].concat();
    let cipher = Aes256Gcm::new_from_slice(&key).expect("32B AES-256 密钥");
    zeroize(&mut key);
    cipher
        .decrypt_in_place_detached(Nonce::from_slice(nonce), &aad, &mut buffer, &tag)
        .map_err(|_| CryptoAtRestError::Tampered)?;
    Ok(buffer)
}

// ---------------------------------------------------------------------------
// 落盘文件信封（账号库 / 回收站等本机凭据文件）
// ---------------------------------------------------------------------------

/// 把明文以本机密封信封原子落盘（目录私有 + 0600 / Windows DACL）。
///
/// 写失败（密封失败 / 落盘失败 / 权限收紧失败）不落半成品：目标文件保持上一版内容。
pub fn seal_file(path: &Path, plaintext: &[u8]) -> Result<(), CryptoAtRestError> {
    if let Some(parent) = path.parent() {
        config::ensure_private_dir(parent)
            .map_err(|error| CryptoAtRestError::Io(error.to_string()))?;
    }
    // 写前保留上一份可解密副本到 `.bak`（损坏的旧文件旁存 `.bad-*`，不动既有 `.bak`）。
    super::lastgood::keep_before_write(path, |candidate| open_local(candidate).is_ok())
        .map_err(|error| CryptoAtRestError::Io(error.to_string()))?;
    let sealed = seal_local(plaintext)?;
    config::atomic_write_bytes_with_fsync(path, &sealed, true)
        .map_err(|error| CryptoAtRestError::Io(error.to_string()))?;
    tighten_windows_dacl(path)?;
    Ok(())
}

/// 读取落盘文件：`BSWL` 信封解密；旧明文文件原样返回（向后兼容读入）。
///
/// 密封信封解密失败（篡改 / 主密钥不符）时先尝试 `last-good` 的 `.bak` 副本；
/// 两者都不可用才显式报错，不回退成明文猜测。
pub fn open_file(path: &Path) -> Result<Vec<u8>, CryptoAtRestError> {
    let raw = std::fs::read(path).map_err(|error| CryptoAtRestError::Io(error.to_string()))?;
    match open_local(&raw) {
        Ok(plaintext) => Ok(plaintext),
        Err(error) => match recover_bak_plaintext(path, &raw) {
            Some(plaintext) => Ok(plaintext),
            None => Err(error),
        },
    }
}

/// 尝试从同目录 `.bak` 读回可解密的上一版；成功时登记恢复提示。
fn recover_bak_plaintext(path: &Path, bad: &[u8]) -> Option<Vec<u8>> {
    let backup = std::fs::read(super::lastgood::bak_path(path)).ok()?;
    if !super::lastgood::is_valid_nonempty(&backup, |candidate| open_local(candidate).is_ok()) {
        return None;
    }
    let plaintext = open_local(&backup).ok()?;
    super::lastgood::note_recovery(path, &super::lastgood::describe_bad(bad));
    Some(plaintext)
}

/// 受控读取落盘文件：区分「缺失」与「损坏」。
///
/// - `Ok(None)`：文件缺失 / 空文件（等价于空库，不是损坏）；但若存在有效 `.bak`，
///   空文件（崩溃残留）会从 `.bak` 恢复；
/// - `Ok(Some(bytes))`：明文字节（旧明文原样放行，或解密封装后的明文）；
/// - `Err`：信封损坏 / 篡改 / 主密钥不符（不回落明文猜测），调用方不得在损坏库上直接覆盖写。
pub fn open_file_checked(path: &Path) -> Result<Option<Vec<u8>>, CryptoAtRestError> {
    let raw = match std::fs::read(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(CryptoAtRestError::Io(error.to_string())),
    };
    if raw.is_empty() || raw.iter().all(|byte| *byte == 0) {
        if let Some(plaintext) = recover_bak_plaintext(path, &raw) {
            return Ok(Some(plaintext));
        }
        // 空文件与历史一致视为「无内容」；全 0 文件交给 open_local 按明文透传，
        // 由调用方 JSON 解析层发现损坏（不会静默当成已加密的空库）。
        if raw.is_empty() {
            return Ok(None);
        }
    }
    match open_local(&raw) {
        Ok(plaintext) => Ok(Some(plaintext)),
        Err(error) => match recover_bak_plaintext(path, &raw) {
            Some(plaintext) => Ok(Some(plaintext)),
            None => Err(error),
        },
    }
}

/// 待迁移明文库在首次密封落盘前备份到 `backup_dir/`（迁移幂等：已密封 / 缺失不重复备份）。
///
/// 备份失败返回 [`CryptoAtRestError`]，调用方必须停止覆盖原文件；备份文件名带文件 stem、
/// 毫秒时间戳与 uuid，避免并发写同一备份目录互相覆盖。
pub fn backup_plaintext_if_pending(path: &Path) -> Result<(), CryptoAtRestError> {
    let status = rest_store_status(path);
    if status.get("plaintext").and_then(Value::as_bool) != Some(true) {
        return Ok(());
    }
    let raw = std::fs::read(path).map_err(|error| CryptoAtRestError::Io(error.to_string()))?;
    let backup_dir = config::backup_dir();
    config::ensure_private_dir(&backup_dir)
        .map_err(|error| CryptoAtRestError::Io(error.to_string()))?;
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("store");
    let name = format!(
        "{}-seal-migration-{}-{}.json",
        stem,
        config::now_ms(),
        uuid::Uuid::new_v4()
    );
    let backup_path = backup_dir.join(name);
    config::atomic_write_bytes(&backup_path, &raw)
        .map_err(|error| CryptoAtRestError::Io(error.to_string()))?;
    Ok(())
}

/// 密封写库漏斗：先备份待迁移明文（幂等），再原子密封落盘并收紧目录私有权限。
///
/// 与 WB / Trae / Qoder 账号库同口径：备份 → 密封写 → 回读由 [`open_file_checked`] 在下次读取时完成；
/// 密封写本身失败不落半成品（[`seal_file`] 内部临时文件 + rename）。
pub fn seal_store_file(path: &Path, plaintext: &[u8]) -> Result<(), CryptoAtRestError> {
    backup_plaintext_if_pending(path)?;
    seal_file(path, plaintext)
}

/// 落盘文件的静态加密只读检测（供 UI / 迁移探针判断「已加密 / 明文待迁移 / 损坏」）。
///
/// 返回 `{ exists, sealed, plaintext, invalid, bytes }`：
/// - `sealed=true`：本机密封信封；
/// - `plaintext=true`：非信封明文（待迁移加密）；
/// - `invalid=true`：存在但无法判定（损坏 / 空文件）。
pub fn rest_store_status(path: &Path) -> Value {
    let raw = match std::fs::read(path) {
        Ok(raw) => raw,
        Err(_) => {
            return json!({ "exists": false, "sealed": false, "plaintext": false, "invalid": false, "bytes": 0 });
        }
    };
    if raw.is_empty() {
        return json!({ "exists": true, "sealed": false, "plaintext": false, "invalid": true, "bytes": 0 });
    }
    let sealed = is_local_sealed(&raw);
    let plaintext = !sealed;
    json!({
        "exists": true,
        "sealed": sealed,
        "plaintext": plaintext,
        "invalid": false,
        "bytes": raw.len(),
    })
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
    fn 主密钥解析_仅文件存在_返回文件并回写钥匙串() {
        let file = [0x11u8; MASTER_KEY_LEN];
        let decision = decide_master_key(Some(&file), None, true);
        assert_eq!(decision.choice, MasterKeyChoice::File);
        assert!(!decision.write_file);
        assert!(decision.write_keyring, "钥匙串缺失时要把文件钥材写回同步");
    }

    #[test]
    fn 主密钥解析_仅钥匙串存在_采用钥匙串并落盘() {
        let keyring = [0x22u8; MASTER_KEY_LEN];
        let decision = decide_master_key(None, Some(&keyring), true);
        assert_eq!(decision.choice, MasterKeyChoice::Keyring);
        assert!(decision.write_file, "应把钥匙串既有钥材落盘为 master.key");
        assert!(!decision.write_keyring);
    }

    #[test]
    fn 主密钥解析_两者相同_返回文件且不写回() {
        let key = [0x33u8; MASTER_KEY_LEN];
        let decision = decide_master_key(Some(&key), Some(&key), true);
        assert_eq!(decision.choice, MasterKeyChoice::File);
        assert!(!decision.write_file);
        assert!(!decision.write_keyring);
    }

    #[test]
    fn 主密钥解析_两者不同_以文件为准并回写钥匙串() {
        let file = [0x44u8; MASTER_KEY_LEN];
        let keyring = [0x55u8; MASTER_KEY_LEN];
        let decision = decide_master_key(Some(&file), Some(&keyring), true);
        assert_eq!(decision.choice, MasterKeyChoice::File, "历史密封数据由 master.key 加密，文件必须优先");
        assert!(!decision.write_file);
        assert!(decision.write_keyring, "钥匙串与文件不同时必须把文件钥材写回同步");
    }

    #[test]
    fn 主密钥解析_都不存在_生成新钥并双写() {
        let decision = decide_master_key(None, None, true);
        assert_eq!(decision.choice, MasterKeyChoice::Generate);
        assert!(decision.write_file);
        assert!(decision.write_keyring);
    }

    #[test]
    fn 隔离home_完全跳过系统钥匙串() {
        let home = isolated_home("isolated-keyring");
        let _guard = config::HomeOverrideGuard::set(&home);

        assert!(config::home_dir_overridden(), "合法 BUDDY_SWITCH_HOME 覆盖必须生效");
        assert!(key_store_forced_file(), "隔离 home 下必须强制文件兜底");
        let keyring = [0x66u8; MASTER_KEY_LEN];
        let decision = decide_master_key(None, Some(&keyring), false);
        assert_eq!(decision.choice, MasterKeyChoice::Generate, "不得采用全局钥匙串钥材");
        assert!(decision.write_file);
        assert!(!decision.write_keyring, "隔离 home 不得写回全局钥匙串");

        let file = [0x77u8; MASTER_KEY_LEN];
        let with_file = decide_master_key(Some(&file), Some(&keyring), false);
        assert_eq!(with_file.choice, MasterKeyChoice::File);
        assert!(!with_file.write_keyring, "即使钥匙串不同也不得触碰它");

        drop(_guard);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn 主密钥强制文件判定_覆盖与环境变量() {
        assert!(!key_store_forced_file_for(false, None));
        assert!(key_store_forced_file_for(false, Some("file")));
        assert!(!key_store_forced_file_for(false, Some("keyring")));
        assert!(key_store_forced_file_for(true, None), "隔离 home 无论环境变量如何都强制文件");
        assert!(key_store_forced_file_for(true, Some("keyring")));
    }

    #[test]
    fn 主密钥文件存在时优先且状态以文件为准() {
        let home = isolated_home("file-priority");
        let _guard = config::HomeOverrideGuard::set(&home);
        config::ensure_private_dir(&config::store_dir()).expect("create store dir");
        let expected = [0x5Au8; MASTER_KEY_LEN];
        std::fs::write(master_key_path(), expected).unwrap();

        assert_eq!(load_or_create_master_key().unwrap(), expected);
        let status = master_key_status();
        assert_eq!(status.get("source").and_then(Value::as_str), Some("file"));
        let reason = status.get("reason").and_then(Value::as_str).unwrap_or("");
        assert!(reason.contains("文件优先"), "有文件时状态需说明文件优先：{reason}");

        drop(_guard);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn 主密钥缺失时生成且二次读取一致() {
        let home = isolated_home("master-key");
        let _guard = config::HomeOverrideGuard::set(&home);
        // 测试构建默认强制文件兜底（见 `key_store_forced_file`），不落真实钥匙串。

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

    /// R2-4：主密钥版本标签确定性派生；不同钥材标签不同，同钥材标签稳定。
    #[test]
    fn 主密钥版本标签确定性且区分钥材() {
        let key_a = [0x11u8; MASTER_KEY_LEN];
        let mut key_b = [0x22u8; MASTER_KEY_LEN];
        key_b[0] = 0x33;
        let tag_a = master_key_version_tag(&key_a);
        assert_eq!(tag_a, master_key_version_tag(&key_a));
        assert_ne!(tag_a, master_key_version_tag(&key_b));
    }

    /// R5：内存假命令执行器，记录调用并按顺序返回预置输出；不触发真实 `security` / `secret-tool`。
    #[derive(Default)]
    struct FakeRunner {
        calls: std::cell::RefCell<Vec<CliCall>>,
        responses: std::cell::RefCell<Vec<CmdOutput>>,
    }

    impl CommandRunner for FakeRunner {
        fn run(&self, call: &CliCall) -> Result<CmdOutput, String> {
            self.calls.borrow_mut().push(call.clone());
            Ok(self.responses.borrow_mut().remove(0))
        }
    }

    #[test]
    fn cli_hex_encode_decode_roundtrip() {
        let key = [0x12u8; MASTER_KEY_LEN];
        let hex = encode_key_hex(&key);
        assert_eq!(hex.len(), KEY_HEX_LEN);
        assert_eq!(decode_key_hex(&hex).unwrap(), key);
    }

    #[test]
    fn cli_output_parsing_trims_whitespace_and_rejects_bad_hex() {
        let key = [0x55u8; MASTER_KEY_LEN];
        let hex = encode_key_hex(&key);
        // 多余换行 / 空白可解析
        let wrapped = format!("\n  {hex}\r\n");
        assert_eq!(parse_key_output(wrapped.as_bytes()).unwrap(), Some(key));
        // 空输出 / 纯空白 → None
        assert!(parse_key_output(b"").unwrap().is_none());
        assert!(parse_key_output(b"   \n ").unwrap().is_none());
        // 非法 hex / 长度错误 → Err
        assert!(parse_key_output(b"zzzz").is_err());
        assert!(parse_key_output(b"abcd").is_err());
    }

    #[test]
    fn cli_backend_load_missing_then_roundtrip() {
        // 条目不存在（非 0 退出）→ Ok(None)，不算后端故障。
        let runner = FakeRunner::default();
        runner.responses.borrow_mut().push(CmdOutput {
            exit_code: 44,
            stdout: Vec::new(),
            stderr: "not found".to_string(),
        });
        assert!(backend_load(CliSpec::MacosSecurity, &runner)
            .unwrap()
            .is_none());

        // 写入后读回一致（Linux 规格）；调用参数符合 `secret-tool lookup`。
        let key = [0x77u8; MASTER_KEY_LEN];
        let hex = encode_key_hex(&key);
        let runner2 = FakeRunner::default();
        runner2.responses.borrow_mut().push(CmdOutput {
            exit_code: 0,
            stdout: hex.into_bytes(),
            stderr: String::new(),
        });
        let loaded = backend_load(CliSpec::LinuxSecretTool, &runner2)
            .unwrap()
            .unwrap();
        assert_eq!(loaded, key);
        let call = runner2.calls.borrow()[0].clone();
        assert_eq!(call.program, "secret-tool");
        assert!(call
            .args
            .windows(2)
            .any(|w| w == ["service".to_string(), "buddy-switch".to_string()]));
    }

    #[test]
    fn cli_backend_load_distinguishes_missing_from_backend_failure() {
        // Linux secret-tool 未命中：退出码 1 且 stderr 为空 → Ok(None)。
        let missing = CmdOutput {
            exit_code: 1,
            stdout: Vec::new(),
            stderr: String::new(),
        };
        assert!(cli_load_not_found(CliSpec::LinuxSecretTool, &missing));
        // macOS security 未命中：退出码 44 → Ok(None)。
        let mac_missing = CmdOutput {
            exit_code: 44,
            stdout: Vec::new(),
            stderr: "security: SecKeychainSearchCopyNext: The specified item could not be found in the keychain.".to_string(),
        };
        assert!(cli_load_not_found(CliSpec::MacosSecurity, &mac_missing));
        // 后端故障（权限拒绝 / 工具异常）：不得静默当缺失，backend_load 上抛。
        let failed = CmdOutput {
            exit_code: 1,
            stdout: Vec::new(),
            stderr: "permission denied".to_string(),
        };
        assert!(!cli_load_not_found(CliSpec::LinuxSecretTool, &failed));
        let runner = FakeRunner::default();
        runner.responses.borrow_mut().push(failed);
        assert!(backend_load(CliSpec::LinuxSecretTool, &runner).is_err());
    }

    #[test]
    fn cli_backend_save_failure_and_secret_channel() {
        let key = [0x33u8; MASTER_KEY_LEN];
        let hex = encode_key_hex(&key);
        // 非 0 退出上抛，由上层回落文件兜底。
        let runner = FakeRunner::default();
        runner.responses.borrow_mut().push(CmdOutput {
            exit_code: 1,
            stdout: Vec::new(),
            stderr: "denied".to_string(),
        });
        assert!(backend_save(CliSpec::LinuxSecretTool, &runner, &key).is_err());

        // Linux `secret-tool store` secret 走 stdin，不进 argv；macOS `security add-generic-password` 走 argv。
        let save_linux = save_cmd(CliSpec::LinuxSecretTool, &key);
        assert_eq!(save_linux.stdin.as_deref(), Some(hex.as_bytes()));
        assert!(!save_linux.args.contains(&hex));
        let save_macos = save_cmd(CliSpec::MacosSecurity, &key);
        assert_eq!(save_macos.stdin, None);
        assert!(save_macos.args.contains(&hex));
    }

    #[test]
    fn cli_backend_save_success_and_clear_command() {
        let key = [0x99u8; MASTER_KEY_LEN];
        let runner = FakeRunner::default();
        runner.responses.borrow_mut().push(CmdOutput {
            exit_code: 0,
            stdout: Vec::new(),
            stderr: String::new(),
        });
        backend_save(CliSpec::MacosSecurity, &runner, &key).unwrap();

        let clear = clear_cmd(CliSpec::LinuxSecretTool);
        assert_eq!(clear.program, "secret-tool");
        assert!(clear.args.contains(&"clear".to_string()));
        let clear_macos = clear_cmd(CliSpec::MacosSecurity);
        assert_eq!(clear_macos.program, "security");
        assert!(clear_macos
            .args
            .contains(&"delete-generic-password".to_string()));
    }

    /// R2-2：强制文件兜底时主密钥二次读取一致；状态明示降级（`degraded=true`）。
    /// 钥匙串后端未接入 / 失败时链路回落文件兜底，文件钥材持久化且可读回。
    #[test]
    fn 主密钥文件兜底与降级状态可观测() {
        let home = isolated_home("key-fallback");
        let _guard = config::HomeOverrideGuard::set(&home);
        // 测试构建默认强制文件兜底（见 `key_store_forced_file`）。

        let first = load_or_create_master_key().unwrap();
        let second = load_or_create_master_key().unwrap();
        assert_eq!(first, second);

        let status = master_key_status();
        assert_eq!(status.get("source").and_then(Value::as_str), Some("file"));
        assert_eq!(status.get("degraded").and_then(Value::as_bool), Some(true));
        assert!(status.get("reason").and_then(Value::as_str).is_some());

        drop(_guard);
        let _ = std::fs::remove_dir_all(&home);
    }

    /// R3-3（仅 Windows）：凭据管理器目标条目真实写入 / 读回 / 删除往返；结束后清理测试条目，
    /// 不污染主密钥。非 Windows 不编译此用例。清理走 RAII 守卫，断言 panic 路径也会删条目。
    #[cfg(windows)]
    struct WincredCleanup;
    #[cfg(windows)]
    impl Drop for WincredCleanup {
        fn drop(&mut self) {
            let _ = wincred::clear();
        }
    }

    #[cfg(windows)]
    #[test]
    fn 钥匙串凭据条目写入读回并清理() {
        let mut key = [0u8; MASTER_KEY_LEN];
        key.copy_from_slice(b"0123456789abcdef0123456789abcdef");
        wincred::save(&key).expect("写入凭据管理器");
        let _guard = WincredCleanup;
        let loaded = wincred::load()
            .expect("读回凭据管理器")
            .expect("条目应存在");
        assert_eq!(loaded, key);
        wincred::clear().expect("清理测试凭据条目");
        assert!(wincred::load().expect("删除后读取").is_none());
    }

    /// F-1（仅 Windows）：主密钥落盘后 DACL 只授予当前用户，文件仍可读回。
    #[cfg(windows)]
    #[test]
    fn 主密钥文件权限仅授予当前用户() {
        use std::process::Command;
        let home = isolated_home("dacl");
        let _guard = config::HomeOverrideGuard::set(&home);
        // 测试构建默认强制文件兜底（见 `key_store_forced_file`），走文件 DACL 路径。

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
