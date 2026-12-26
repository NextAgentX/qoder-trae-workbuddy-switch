//! Electron/Chromium Safe Storage 注入（参数化：CodeBuddy 桌面 IDE 与 VS Code 扩展共用）。
//!
//! 把账号会话 JSON 加密写入 `state.vscdb` 的 ItemTable，键形如
//! `secret://{"extensionId":"<ext>","key":"<key>"}`。
//!
//! 各目标之间的差异点（数据目录 / secret key / macOS Keychain 服务名 /
//! Linux 密钥环应用名）全部收敛在 [`VscodeSafeStorageTarget`] 描述符，
//! CodeBuddy CN IDE（`codebuddy_cn_ide`）与 VS Code CodeBuddy 扩展（`vscode_ext`）
//! 复用同一套加解密与读写流程。
//!
//! 桌面 IDE 的「国内 CN / 国际版」档位用 [`CodeBuddyIdeFlavor`] 表达，
//! 并映射到对应的 [`VscodeSafeStorageTarget`] 常量描述符。
//!
//! 平台加密模型对齐 Chromium/Electron Safe Storage：
//! - macOS: Keychain「<app> Safe Storage」→ PBKDF2-SHA1(1003) → AES-128-CBC `v10`
//! - Windows: Local State `os_crypt.encrypted_key` + DPAPI → AES-256-GCM `v10`
//! - Linux: `secret-tool` 密钥 → AES-128-CBC `v11`，无密钥环时退回 peanuts 固定密钥 `v10`

use std::path::{Path, PathBuf};

#[cfg(not(target_os = "windows"))]
use aes::Aes128;
#[cfg(target_os = "windows")]
use aes_gcm::aead::generic_array::GenericArray;
#[cfg(target_os = "windows")]
use aes_gcm::aead::{Aead, AeadCore, OsRng};
#[cfg(target_os = "windows")]
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
#[cfg(target_os = "windows")]
use base64::{engine::general_purpose, Engine as _};
#[cfg(not(target_os = "windows"))]
use cbc::cipher::block_padding::Pkcs7;
#[cfg(not(target_os = "windows"))]
use cbc::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};
#[cfg(not(target_os = "windows"))]
use pbkdf2::pbkdf2_hmac;
use rusqlite::{Connection, OpenFlags};
#[cfg(not(target_os = "windows"))]
use sha1::Sha1;

#[cfg(target_os = "windows")]
use windows::Win32::Foundation::{LocalFree, HLOCAL};
#[cfg(target_os = "windows")]
use windows::Win32::Security::Cryptography::{CryptUnprotectData, CRYPT_INTEGER_BLOB};

#[cfg(not(target_os = "windows"))]
type Aes128CbcEnc = cbc::Encryptor<Aes128>;
#[cfg(not(target_os = "windows"))]
type Aes128CbcDec = cbc::Decryptor<Aes128>;

const V10_PREFIX: &[u8] = b"v10";
const V11_PREFIX: &[u8] = b"v11";
#[cfg(not(target_os = "windows"))]
const CBC_IV: [u8; 16] = [b' '; 16];
#[cfg(not(target_os = "windows"))]
const SALT: &[u8] = b"saltysalt";

/// CodeBuddy 系扩展共用的 marketplace 扩展 id（secret key 中的 `extensionId`）。
pub const SECRET_EXTENSION_ID: &str = "tencent-cloud.coding-copilot";
/// CodeBuddy CN IDE 的 secret key（secret key 中的 `key`）。
pub const SECRET_KEY: &str = "planning-genie.new.accessTokencn";
/// CodeBuddy 国际版 IDE 的 secret key（secret key 中的 `key`）。
pub const INTL_SECRET_KEY: &str = "planning-genie.new.accessToken";

/// 一个「基于 Electron/Chromium Safe Storage」的应用目标描述符。
///
/// 把各目标之间的差异点参数化后，[`read_secret_for`] / [`inject_secret_for`] 等
/// 流程可对任意目标复用。新增目标只需提供一个常量描述符。
pub struct VscodeSafeStorageTarget {
    /// 数据根目录解析函数；返回 `None` 表示当前平台无法定位。
    pub data_dir_resolver: fn() -> Option<PathBuf>,
    /// 目标展示名（用于错误文案）。
    pub display_name: &'static str,
    /// secret key 中的 `extensionId` 字段。
    pub secret_item_prefix_extension_id: &'static str,
    /// secret key 中的 `key` 字段。
    pub secret_key: &'static str,
    /// macOS Keychain 通用密码服务名。
    pub macos_keychain_service: &'static str,
    /// Linux 密钥环应用名候选（按顺序尝试，`secret-tool` 兜底路径按同一属性查询）。
    pub linux_secret_tool_app_names: &'static [&'static str],
}

/// CodeBuddy CN IDE（桌面客户端）目标描述符。
pub const CODEBUDDY_CN_TARGET: VscodeSafeStorageTarget = VscodeSafeStorageTarget {
    data_dir_resolver: codebuddy_cn_data_dir,
    display_name: "CodeBuddy CN",
    secret_item_prefix_extension_id: SECRET_EXTENSION_ID,
    secret_key: SECRET_KEY,
    macos_keychain_service: "CodeBuddy CN Safe Storage",
    linux_secret_tool_app_names: &[
        "CodeBuddy CN",
        "codebuddy cn",
        "codebuddy-cn",
        "codebuddycn",
    ],
};

/// CodeBuddy 国际版 IDE（桌面客户端）目标描述符。
pub const CODEBUDDY_INTL_TARGET: VscodeSafeStorageTarget = VscodeSafeStorageTarget {
    data_dir_resolver: codebuddy_intl_data_dir,
    display_name: "CodeBuddy",
    secret_item_prefix_extension_id: SECRET_EXTENSION_ID,
    secret_key: INTL_SECRET_KEY,
    macos_keychain_service: "CodeBuddy Safe Storage",
    linux_secret_tool_app_names: &["CodeBuddy", "codebuddy"],
};

/// CodeBuddy 桌面 IDE 档位：国内 CN 与国际版共用加密，密钥/目录不同。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeBuddyIdeFlavor {
    Cn,
    Intl,
}

impl CodeBuddyIdeFlavor {
    pub fn product_label(self) -> &'static str {
        match self {
            Self::Cn => "CodeBuddy CN",
            Self::Intl => "CodeBuddy",
        }
    }

    pub fn data_dir_name(self) -> &'static str {
        self.product_label()
    }

    pub fn secret_key(self) -> &'static str {
        match self {
            Self::Cn => SECRET_KEY,
            Self::Intl => INTL_SECRET_KEY,
        }
    }

    pub fn keychain_service(self) -> &'static str {
        match self {
            Self::Cn => "CodeBuddy CN Safe Storage",
            Self::Intl => "CodeBuddy Safe Storage",
        }
    }

    pub fn linux_secret_apps(self) -> &'static [&'static str] {
        match self {
            Self::Cn => &[
                "CodeBuddy CN",
                "codebuddy cn",
                "codebuddy-cn",
                "codebuddycn",
            ],
            Self::Intl => &["CodeBuddy", "codebuddy"],
        }
    }

    /// 映射到对应的静态目标描述符。
    pub fn target(self) -> &'static VscodeSafeStorageTarget {
        match self {
            Self::Cn => &CODEBUDDY_CN_TARGET,
            Self::Intl => &CODEBUDDY_INTL_TARGET,
        }
    }
}

/// ItemTable 完整 key（默认目标 = CodeBuddy CN，保持既有行为）。
pub fn secret_storage_item_key() -> String {
    secret_storage_item_key_for(&CODEBUDDY_CN_TARGET)
}

/// 构造指定目标的 ItemTable 完整 key。
pub fn secret_storage_item_key_for(target: &VscodeSafeStorageTarget) -> String {
    format!(
        r#"secret://{{"extensionId":"{}","key":"{}"}}"#,
        target.secret_item_prefix_extension_id, target.secret_key
    )
}

/// CodeBuddy 桌面 IDE 数据目录（按档位区分 CN / 国际版）。
pub fn codebuddy_ide_data_dir(flavor: CodeBuddyIdeFlavor) -> Option<PathBuf> {
    let name = flavor.data_dir_name();
    #[cfg(target_os = "macos")]
    {
        Some(
            crate::modules::config::home_dir()
                .join("Library/Application Support")
                .join(name),
        )
    }
    #[cfg(target_os = "windows")]
    {
        dirs::data_dir().map(|d| d.join(name))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        dirs::config_dir().map(|d| d.join(name))
    }
}

/// CodeBuddy CN 数据目录（保持既有行为）。
pub fn codebuddy_cn_data_dir() -> Option<PathBuf> {
    codebuddy_ide_data_dir(CodeBuddyIdeFlavor::Cn)
}

/// CodeBuddy 国际版数据目录。
pub fn codebuddy_intl_data_dir() -> Option<PathBuf> {
    codebuddy_ide_data_dir(CodeBuddyIdeFlavor::Intl)
}

/// CodeBuddy CN state.vscdb 路径（保持既有行为）。
pub fn codebuddy_cn_state_db_path() -> Option<PathBuf> {
    state_db_path_for(&CODEBUDDY_CN_TARGET)
}

/// 指定目标的 state.vscdb 路径。
pub fn state_db_path_for(target: &VscodeSafeStorageTarget) -> Option<PathBuf> {
    (target.data_dir_resolver)().map(|d| d.join("User").join("globalStorage").join("state.vscdb"))
}

/// 解析目标 state.vscdb 路径（保持既有行为）。
pub fn resolve_state_db_path(user_data_dir: Option<&Path>) -> Result<PathBuf, String> {
    resolve_state_db_path_for(&CODEBUDDY_CN_TARGET, user_data_dir)
}

/// 解析指定目标的 state.vscdb 路径；优先返回已存在的候选，否则准备首选路径。
pub fn resolve_state_db_path_for(
    target: &VscodeSafeStorageTarget,
    user_data_dir: Option<&Path>,
) -> Result<PathBuf, String> {
    let root = match user_data_dir {
        Some(p) => p.to_path_buf(),
        None => (target.data_dir_resolver)()
            .ok_or_else(|| format!("无法定位 {} 数据目录", target.display_name))?,
    };
    let candidates = [
        root.join("User").join("globalStorage").join("state.vscdb"),
        root.join("globalStorage").join("state.vscdb"),
        root.join("state.vscdb"),
    ];
    if let Some(path) = candidates.iter().find(|p| p.exists()) {
        return Ok(path.clone());
    }
    let preferred = candidates[0].clone();
    if let Some(parent) = preferred.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建 globalStorage 失败: {e}"))?;
    }
    Ok(preferred)
}

/// 只挑已存在的 state.vscdb 候选路径；找不到返回 `None`，**不创建任何目录或文件**。
///
/// 只读探测（读 secret、查行存在性）必须走这里，不要复用
/// [`resolve_state_db_path_for`]——它有 `create_dir_all` 副作用，会让
/// `installed`（依赖数据目录存在性）形成自我维持的误报（issue #91）。
fn find_existing_state_db_path(root: &Path) -> Option<PathBuf> {
    [
        root.join("User").join("globalStorage").join("state.vscdb"),
        root.join("globalStorage").join("state.vscdb"),
        root.join("state.vscdb"),
    ]
    .into_iter()
    .find(|path| path.exists())
}

fn data_root_from_db(db_path: &Path) -> Result<&Path, String> {
    db_path
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .ok_or_else(|| format!("无法从 db 路径推断数据目录: {}", db_path.display()))
}

fn decode_buffer_data(buffer: &serde_json::Value) -> Result<Vec<u8>, String> {
    let data_arr = buffer["data"]
        .as_array()
        .ok_or_else(|| "Secret data is not in Buffer format".to_string())?;
    let mut encrypted_bytes = Vec::with_capacity(data_arr.len());
    for (idx, v) in data_arr.iter().enumerate() {
        let n = v
            .as_u64()
            .ok_or_else(|| format!("Secret data element at index {idx} is not an integer"))?;
        if n > 255 {
            return Err(format!(
                "Secret data element at index {idx} is out of range ({n} > 255)"
            ));
        }
        encrypted_bytes.push(n as u8);
    }
    Ok(encrypted_bytes)
}

fn encode_secret_buffer(encrypted: Vec<u8>) -> Result<String, String> {
    let buffer_json = serde_json::json!({
        "type": "Buffer",
        "data": encrypted
    });
    serde_json::to_string(&buffer_json).map_err(|e| format!("Failed to serialize Buffer: {e}"))
}

fn detect_prefix(encrypted: &[u8]) -> Option<&'static str> {
    if encrypted.starts_with(V10_PREFIX) {
        Some("v10")
    } else if encrypted.starts_with(V11_PREFIX) {
        Some("v11")
    } else {
        None
    }
}

/// 「密钥与密文不配套」时的**平台专属**建议（issue #153）。
///
/// macOS 上这套密文的密钥来自钥匙串里的 `<App> Safe Storage` 条目；应用重装 / 换签名 /
/// 覆盖安装后，系统会认为是**另一个程序**，旧条目仍在但已与当前密文不配套
/// （现象：读取成功、解密失败）。Windows 走 DPAPI，没有这条对应关系 ⇒ 空串。
#[cfg(target_os = "macos")]
pub(crate) const STALE_KEY_HINT: &str =
    "；若密文前缀是 v10 却反复失败，说明钥匙串里那条同名 *Safe Storage* 条目已陈旧 —— \
     在「钥匙串访问」里删除它，再重开客户端登录一次";
#[cfg(not(target_os = "macos"))]
pub(crate) const STALE_KEY_HINT: &str = "";

/// 密文的**形态描述**（只看前 3 字节与长度）—— 失败文案用。
///
/// ## 为什么要把这个报出来（issue #153）
///
/// 「无法解密」有两种完全不同的成因，下一步动作也不同：
///
/// | 现象 | 事实 | 该做什么 |
/// |:--|:--|:--|
/// | 前缀不是 `v10` / `v11` | 客户端换了存储格式，或这个文件根本不是 safeStorage 密文 | 先让客户端重新登录重写一次；仍不行则是格式变更 |
/// | 前缀是 `v10` 却解不开 | **密钥与密文不配套** —— 多半是钥匙串里同名条目陈旧（重装 / 换过客户端） | 删掉那条 `* Safe Storage*` 条目，重开客户端登录一次 |
///
/// 不带这个信息时，上面两种成因在用户报告里**长得一模一样**（都只是「无法解密」）。
pub(crate) fn describe_ciphertext(encrypted: &[u8]) -> String {
    if encrypted.is_empty() {
        return "空密文".to_string();
    }
    if encrypted.starts_with(V10_PREFIX) {
        return "v10".to_string();
    }
    if encrypted.starts_with(V11_PREFIX) {
        return "v11".to_string();
    }
    format!(
        "未知前缀 {:?}（共 {} 字节）",
        &encrypted[..encrypted.len().min(3)],
        encrypted.len()
    )
}

#[cfg(not(target_os = "windows"))]
fn pbkdf2_sha1_key(password: &str, iterations: u32) -> [u8; 16] {
    let mut key = [0u8; 16];
    pbkdf2_hmac::<Sha1>(password.as_bytes(), SALT, iterations, &mut key);
    key
}

#[cfg(not(target_os = "windows"))]
fn decrypt_cbc_prefixed(
    encrypted: &[u8],
    expected_prefix: &[u8],
    key: &[u8; 16],
) -> Result<Vec<u8>, String> {
    if !encrypted.starts_with(expected_prefix) {
        return Err(format!(
            "Unexpected ciphertext prefix: {:?}",
            &encrypted[..encrypted.len().min(3)]
        ));
    }
    let raw = &encrypted[expected_prefix.len()..];
    let cipher = Aes128CbcDec::new_from_slices(key, &CBC_IV)
        .map_err(|e| format!("Failed to init AES-CBC decryptor: {e}"))?;
    let mut buf = raw.to_vec();
    let plain = cipher
        .decrypt_padded_mut::<Pkcs7>(&mut buf)
        .map_err(|e| format!("AES-CBC decryption failed: {e}"))?
        .to_vec();
    Ok(plain)
}

#[cfg(not(target_os = "windows"))]
fn encrypt_cbc_prefixed(
    prefix: &[u8],
    key: &[u8; 16],
    plaintext: &[u8],
) -> Result<Vec<u8>, String> {
    let cipher = Aes128CbcEnc::new_from_slices(key, &CBC_IV)
        .map_err(|e| format!("Failed to init AES-CBC encryptor: {e}"))?;
    let mut buf = plaintext.to_vec();
    let msg_len = buf.len();
    let pad_len = 16 - (msg_len % 16);
    buf.resize(msg_len + pad_len, 0);
    let ciphertext = cipher
        .encrypt_padded_mut::<Pkcs7>(&mut buf, msg_len)
        .map_err(|e| format!("AES-CBC encryption failed: {e}"))?
        .to_vec();
    let mut result = Vec::with_capacity(prefix.len() + ciphertext.len());
    result.extend_from_slice(prefix);
    result.extend_from_slice(&ciphertext);
    Ok(result)
}

/// 运行命令并取 trim 后的 stdout；带超时兜底。**只剩 Linux 的 `secret-tool` 在用**
/// （macOS 那条已改用 [`run_security`]：它要拿到 stderr 才能分清「条目不存在」与
/// 「授权被拒」，见 issue #94）。
///
/// 不能使用无超时的阻塞式 `.output()`；子进程输出也需并发读取
/// （复用 process 模块实现），避免写满管道死锁。
#[cfg(target_os = "linux")]
fn run_command_get_trimmed(program: &str, args: &[&str], timeout_secs: u64) -> Option<String> {
    let output = crate::modules::process::run_cmd_timeout(program, args, timeout_secs)?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

/// 从 `security dump-keychain` 的输出里抽出**服务名**（`svce` 属性）。
///
/// `dump-keychain` **只列元数据、不读密码** ⇒ 不会触发钥匙串授权弹窗，
/// 因此可以安全地作为「查不到就枚举」的兜底手段。
///
/// 输出形态（macOS 15，`security dump-keychain`）：
/// ```text
/// keychain: "/Users/x/Library/Keychains/login.keychain-db"
/// version: 512
/// class: "genp"
/// attributes:
///     "acct"<blob>="Qoder Key"
///     "svce"<blob>="Qoder Safe Storage"
/// ```
/// 只认以 `"svce"` 开头的行，取最后一个 `=` 之后的值并去引号；**去重 + 排序**，
/// 让结果可复现（同一条目可能在多个 keychain 里出现）。
pub fn parse_keychain_services(dump: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in dump.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("\"svce\"") {
            continue;
        }
        let Some((_, value)) = trimmed.rsplit_once('=') else {
            continue;
        };
        let name = value.trim().trim_matches('"').trim();
        if name.is_empty() {
            continue;
        }
        if !out.iter().any(|existing| existing == name) {
            out.push(name.to_string());
        }
    }
    out.sort();
    out
}

/// 在已发现的服务名里挑「可能是同一个应用」的候选。
///
/// ## 为什么需要它（issue #94）
///
/// 表里那三个服务名是**真机取证**得来的，但客户端一旦改名 / 换签名，
/// 服务名就会变（`Qoder Safe Storage` → 别的名字），而硬编码必然 miss ——
/// 与 issue #82 的 `.app` 包名同一类问题。**枚举 + 品牌词匹配**比继续猜名字可靠：
/// 新名字只要还带品牌词与 `Safe Storage` 就能命中。
///
/// 品牌词取**主服务名的第一个词**（`Qoder Safe Storage` → `qoder`），
/// 这样 `Qoder CN App Safe Storage` 与 `QoderWork Safe Storage` 都算同族，
/// 而 `CodeBuddy CN Safe Storage` 不会被误选。
///
/// `limit` 限制尝试次数：每个**确实存在**的条目都可能触发一次钥匙串授权弹窗，
/// 不能无上限地试。
pub fn pick_safe_storage_candidates(
    discovered: &[String],
    primary: &str,
    limit: usize,
) -> Vec<String> {
    let brand = primary
        .split_whitespace()
        .next()
        .unwrap_or(primary)
        .to_ascii_lowercase();
    /* ★ 「国内版 / 国际版」是同一品牌下的两个**不同应用**，密钥不通用：
    拿国内版的密码去解国际版的密文只会得到「解密失败」，比「读不到密码」更难查。
    ⇒ 同品牌候选里，**区域标记与主名不一致的排到最后**（不排除 —— 客户端改名时
    可能只剩它，那时宁可试一下也不要直接放弃）。 */
    let primary_is_cn = primary.to_ascii_lowercase().contains(" cn ");
    let mut same_region: Vec<String> = Vec::new();
    let mut other_region: Vec<String> = Vec::new();
    for name in discovered {
        let lower = name.to_ascii_lowercase();
        if !lower.contains("safe storage") || name.as_str() == primary {
            continue;
        }
        if !brand.is_empty() && !lower.contains(&brand) {
            continue;
        }
        if lower.contains(" cn ") == primary_is_cn {
            same_region.push(name.clone());
        } else {
            other_region.push(name.clone());
        }
    }
    same_region.extend(other_region);
    same_region.truncate(limit);
    same_region
}

/// 跑一次 `security`，成功返回 trim 后的 stdout，失败返回**可读原因**（stderr）。
///
/// 与 `run_command_get_trimmed` 的区别：那个把失败折成 `None`，于是调用方
/// 只能报「读不到」，分不清「条目不存在」与「授权被拒」—— 这两种的下一步完全不同。
#[cfg(target_os = "macos")]
fn run_security(args: &[&str], timeout_secs: u64) -> Result<String, String> {
    let output = crate::modules::process::run_cmd_timeout("security", args, timeout_secs)
        .ok_or_else(|| "无法启动 security 命令（超时或被拦截）".to_string())?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("security 退出码 {}", output.status)
        } else {
            err
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// 本机钥匙串里所有 `*Safe Storage*` 条目（**只读元数据**，不弹授权框）。
#[cfg(target_os = "macos")]
fn macos_safe_storage_services() -> Vec<String> {
    // 大钥匙串上 dump 可能较慢，给 15s；失败就是空列表（不影响主流程）。
    let Ok(dump) = run_security(&["dump-keychain"], 15) else {
        return Vec::new();
    };
    parse_keychain_services(&dump)
        .into_iter()
        .filter(|name| name.to_ascii_lowercase().contains("safe storage"))
        .collect()
}

/// 本进程内已读到的钥匙串密码（`service` → 密码），issue #104。
///
/// ## 为什么要缓存
///
/// `security find-generic-password -w` 每调一次都可能弹一次「允许访问钥匙串」框。
/// 而一次切换 / 读取会**多次**经过 `decrypt_secret_payload` / `encrypt_secret_payload`
/// （`state.vscdb` 的多条加密记录各解一次），于是用户看到的是「输入密码允许了还一直弹」。
///
/// ## 为什么可以缓存
///
/// - 同一进程内客户端的 Safe Storage 主密钥不会变（它由客户端在登录时写入一次）；
/// - 值只存在内存里，不落盘、不进日志；进程退出即消失。
///
/// ⚠️ **不要**把它做成跨进程文件缓存：那等于把系统钥匙串的密码复制到磁盘上。
#[cfg(target_os = "macos")]
fn safe_storage_password_cache(
) -> &'static std::sync::Mutex<std::collections::HashMap<String, String>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, String>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

#[cfg(target_os = "macos")]
fn get_macos_safe_storage_password(service: &str) -> Result<String, String> {
    // ① 进程内已读到过 ⇒ 直接返回，**不再调 security**（不再弹框）。
    if let Ok(cache) = safe_storage_password_cache().lock() {
        if let Some(hit) = cache.get(service) {
            return Ok(hit.clone());
        }
    }
    let password = read_macos_safe_storage_password(service)?;
    if let Ok(mut cache) = safe_storage_password_cache().lock() {
        cache.insert(service.to_string(), password.clone());
    }
    Ok(password)
}

#[cfg(target_os = "macos")]
fn read_macos_safe_storage_password(service: &str) -> Result<String, String> {
    // ① 先试表里的名字（真机取证值）。**只查一次** —— 每次查询都可能触发一次授权弹窗。
    let primary_error = match run_security(&["find-generic-password", "-w", "-s", service], 10) {
        Ok(value) if !value.is_empty() => return Ok(value),
        Ok(_) => "返回空密码".to_string(),
        Err(error) => error,
    };

    // ② 查不到就枚举兜底（issue #94）：客户端改名 / 换签名后服务名会变，
    //    硬编码必然 miss。枚举只读元数据，不弹框。
    let discovered = macos_safe_storage_services();
    for candidate in pick_safe_storage_candidates(&discovered, service, 3) {
        if let Ok(value) = run_security(&["find-generic-password", "-w", "-s", &candidate], 10) {
            if !value.is_empty() {
                return Ok(value);
            }
        }
    }

    // ③ 仍失败：把「为什么」和「本机到底有哪些条目」一起交出去 ——
    //    用户贴回这段就能一次定死是名字不对、授权被拒，还是客户端压根没登录过。
    Err(format!(
        "无法从 Keychain 读取「{service}」密码（{primary_error}）。\
         本机钥匙串里的 *Safe Storage* 条目：{}。\
         请先手动打开对应应用并登录一次；若客户端刚升级过，先在客户端里重新登录。",
        if discovered.is_empty() {
            "（未找到任何条目）".to_string()
        } else {
            discovered.join("、")
        }
    ))
}

#[cfg(target_os = "linux")]
const LINUX_V10_KEY: [u8; 16] = [
    0xfd, 0x62, 0x1f, 0xe5, 0xa2, 0xb4, 0x02, 0x53, 0x9d, 0xfa, 0x14, 0x7c, 0xa9, 0x27, 0x27, 0x78,
];
#[cfg(target_os = "linux")]
const LINUX_EMPTY_KEY: [u8; 16] = [
    0xd0, 0xd0, 0xec, 0x9c, 0x7d, 0x77, 0xd4, 0x3a, 0xc5, 0x41, 0x87, 0xfa, 0x48, 0x18, 0xd1, 0x7f,
];

#[cfg(target_os = "linux")]
fn get_linux_v11_key(app_names: &[&str]) -> Option<[u8; 16]> {
    // 本仓未内置 D-Bus Secret Service 客户端，直接按 `application` 属性用
    // `secret-tool` 检索（libsecret-tools）。
    for app in app_names {
        if let Some(password) =
            run_command_get_trimmed("secret-tool", &["lookup", "application", app], 10)
        {
            return Some(pbkdf2_sha1_key(&password, 1));
        }
    }
    None
}

/// v11 密钥缺失时的提示：直接说清「谁去开、怎么开」，不要只说一句加载失败。
///
/// 文案刻意不出现 "Safe Storage" / "Keychain"：cn-ide 的注入失败提示会按这两个词
/// 追加 macOS 钥匙串（Keychain）指引，那是平台错位的建议。
#[cfg(target_os = "linux")]
fn linux_v11_key_error(target: &VscodeSafeStorageTarget) -> String {
    format!(
        "无法从系统密钥环读取「{}」的登录凭证密钥（v11）。请确认 gnome-keyring / KWallet 已启动、登录密钥环已解锁，并先用 {} 手动登录一次。",
        target.display_name, target.display_name
    )
}

#[cfg(target_os = "windows")]
fn get_local_state_path(data_root: &Path) -> Result<PathBuf, String> {
    let path = data_root.join("Local State");
    if path.exists() {
        Ok(path)
    } else {
        Err(format!("未找到 Local State: {}", path.display()))
    }
}

#[cfg(target_os = "windows")]
fn dpapi_decrypt(encrypted: &[u8]) -> Result<Vec<u8>, String> {
    unsafe {
        let data_in = CRYPT_INTEGER_BLOB {
            cbData: encrypted.len() as u32,
            pbData: encrypted.as_ptr() as *mut u8,
        };
        let mut data_out = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };
        CryptUnprotectData(&data_in, None, None, None, None, 0, &mut data_out)
            .map_err(|e| format!("DPAPI CryptUnprotectData failed: {e}"))?;
        if data_out.pbData.is_null() || data_out.cbData == 0 {
            return Err("DPAPI returned empty data".to_string());
        }
        let slice = std::slice::from_raw_parts(data_out.pbData, data_out.cbData as usize);
        let result = slice.to_vec();
        let _ = LocalFree(HLOCAL(data_out.pbData as _));
        Ok(result)
    }
}

/// **仅测试用**（`cfg(all(test, windows))`）：DPAPI 加密，与 [`dpapi_decrypt`] 对称。
///
/// 生产构建**不编译**本函数 —— 生产特意不写回 DPAPI 密钥（见
/// [`encrypt_electron_safe_storage`] 文档）。它只用于离线往返用例：在测试里把随机
/// 32B 主密钥用 DPAPI 保护后写进隔离的 `Local State`（`os_crypt.encrypted_key`），
/// 从而用**真实** DPAPI 解密路径跑通 `qoder::switch` 的桌面槽公开入口。
#[cfg(all(test, windows))]
pub(crate) fn dpapi_encrypt_for_test(plain: &[u8]) -> Result<Vec<u8>, String> {
    use windows::Win32::Security::Cryptography::CryptProtectData;
    if plain.is_empty() {
        return Err("DPAPI plaintext 不能为空".to_string());
    }
    unsafe {
        let data_in = CRYPT_INTEGER_BLOB {
            cbData: plain.len() as u32,
            pbData: plain.as_ptr() as *mut u8,
        };
        let mut data_out = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };
        CryptProtectData(
            &data_in,
            windows::core::PCWSTR::null(),
            None,
            None,
            None,
            0,
            &mut data_out,
        )
        .map_err(|e| format!("DPAPI CryptProtectData failed: {e}"))?;
        if data_out.pbData.is_null() || data_out.cbData == 0 {
            return Err("DPAPI returned empty data".to_string());
        }
        let slice = std::slice::from_raw_parts(data_out.pbData, data_out.cbData as usize);
        let result = slice.to_vec();
        let _ = LocalFree(HLOCAL(data_out.pbData as _));
        Ok(result)
    }
}

#[cfg(target_os = "windows")]
fn get_windows_encryption_key(data_root: &Path) -> Result<Vec<u8>, String> {
    let local_state = get_local_state_path(data_root)?;
    let text =
        std::fs::read_to_string(&local_state).map_err(|e| format!("读取 Local State 失败: {e}"))?;
    let json: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("解析 Local State 失败: {e}"))?;
    let encrypted_key_b64 = json["os_crypt"]["encrypted_key"]
        .as_str()
        .ok_or_else(|| "Local State 缺少 os_crypt.encrypted_key".to_string())?;
    let encrypted_key_bytes = general_purpose::STANDARD
        .decode(encrypted_key_b64)
        .map_err(|e| format!("Base64 decode failed for encrypted_key: {e}"))?;
    if encrypted_key_bytes.len() < 6 {
        return Err("encrypted_key data too short".to_string());
    }
    let prefix = String::from_utf8_lossy(&encrypted_key_bytes[..5]);
    if prefix != "DPAPI" {
        return Err(format!("encrypted_key prefix is not DPAPI, got: {prefix}"));
    }
    dpapi_decrypt(&encrypted_key_bytes[5..])
}

#[cfg(target_os = "windows")]
fn decrypt_windows_gcm_v10(key: &[u8], encrypted: &[u8]) -> Result<Vec<u8>, String> {
    if encrypted.len() < 31 {
        return Err("ciphertext too short for AES-GCM".to_string());
    }
    if &encrypted[..3] != V10_PREFIX {
        return Err(format!(
            "Unexpected ciphertext prefix: {:?}",
            &encrypted[..3]
        ));
    }
    let nonce_bytes = &encrypted[3..15];
    let ciphertext = &encrypted[15..];
    let cipher = Aes256Gcm::new(GenericArray::from_slice(key));
    let nonce = Nonce::from_slice(nonce_bytes);
    cipher
        .decrypt(nonce, ciphertext)
        .map_err(|e| format!("AES-GCM decryption failed: {e}"))
}

#[cfg(target_os = "windows")]
fn encrypt_windows_gcm_v10(key: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let cipher = Aes256Gcm::new(GenericArray::from_slice(key));
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let ciphertext = cipher
        .encrypt(&nonce, plaintext)
        .map_err(|e| format!("AES-GCM encryption failed: {e}"))?;
    let mut result = Vec::with_capacity(3 + nonce.len() + ciphertext.len());
    result.extend_from_slice(V10_PREFIX);
    result.extend_from_slice(&nonce);
    result.extend_from_slice(&ciphertext);
    Ok(result)
}

fn decrypt_secret_payload(
    encrypted: &[u8],
    data_root: &Path,
    target: &VscodeSafeStorageTarget,
) -> Result<Vec<u8>, String> {
    decrypt_electron_safe_storage(
        encrypted,
        data_root,
        target.display_name,
        target.macos_keychain_service,
        target.linux_secret_tool_app_names,
    )
}

/// 解密**任意 Electron / Chromium 应用**的 `safeStorage` 密文（`v10` 布局）。
///
/// ## 为什么抽成公开入口
///
/// 本仓已有两个 Electron 系客户端要读凭据（CodeBuddy CN IDE、**Qoder 桌面版**），
/// 将来还会更多。DPAPI / Keychain / secret-tool 这三条平台分支与 `v10` 的
/// `[前缀 3B][nonce 12B][GCM 密文]` 布局是**同一份协议**，复制第二份必然漂移
/// （本仓在别处已经为「同款实现散落两处」付过代价）。
///
/// 因此把平台差异收敛到本函数，调用方只提供**该应用自己的**密钥环标识：
///
/// - `macos_keychain_service`：Keychain 里「<App> Safe Storage」的服务名；
/// - `linux_secret_tool_app_names`：`secret-tool` 的应用名候选（按顺序尝试）。
///
/// ⚠️ 两个标识是**每个应用各不相同**的，猜错会得到「密钥环里查不到」而不是解密失败
/// —— 调用方应在文案里把试过的名字带出来，便于用户/维护者定位。
pub(crate) fn decrypt_electron_safe_storage(
    encrypted: &[u8],
    data_root: &Path,
    display_name: &str,
    macos_keychain_service: &str,
    linux_secret_tool_app_names: &[&str],
) -> Result<Vec<u8>, String> {
    #[cfg(target_os = "windows")]
    {
        let _ = (
            display_name,
            macos_keychain_service,
            linux_secret_tool_app_names,
        );
        let key = get_windows_encryption_key(data_root)?;
        decrypt_windows_gcm_v10(&key, encrypted)
    }
    #[cfg(target_os = "macos")]
    {
        let _ = (data_root, display_name, linux_secret_tool_app_names);
        let password = get_macos_safe_storage_password(macos_keychain_service)?;
        let key = pbkdf2_sha1_key(&password, 1003);
        decrypt_cbc_prefixed(encrypted, V10_PREFIX, &key)
    }
    #[cfg(target_os = "linux")]
    {
        let _ = (data_root, macos_keychain_service);
        match detect_prefix(encrypted) {
            Some("v11") => {
                let key = get_linux_v11_key(linux_secret_tool_app_names).ok_or_else(|| {
                    format!(
                        "无法从系统密钥环读取「{display_name}」的登录凭证密钥（v11）。请确认 gnome-keyring / KWallet 已启动、登录密钥环已解锁，并先用 {display_name} 手动登录一次。"
                    )
                })?;
                match decrypt_cbc_prefixed(encrypted, V11_PREFIX, &key) {
                    Ok(value) => Ok(value),
                    Err(_) => decrypt_cbc_prefixed(encrypted, V11_PREFIX, &LINUX_EMPTY_KEY),
                }
            }
            Some("v10") => match decrypt_cbc_prefixed(encrypted, V10_PREFIX, &LINUX_V10_KEY) {
                Ok(value) => Ok(value),
                Err(_) => decrypt_cbc_prefixed(encrypted, V10_PREFIX, &LINUX_EMPTY_KEY),
            },
            _ => Err(format!(
                "Unsupported Linux ciphertext prefix: {:?}",
                &encrypted[..encrypted.len().min(3)]
            )),
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = (
            encrypted,
            data_root,
            display_name,
            macos_keychain_service,
            linux_secret_tool_app_names,
        );
        Err("Unsupported platform".to_string())
    }
}

fn encrypt_secret_payload(
    plaintext: &[u8],
    preferred_prefix: Option<&str>,
    data_root: &Path,
    target: &VscodeSafeStorageTarget,
) -> Result<Vec<u8>, String> {
    #[cfg(target_os = "windows")]
    {
        let _ = (preferred_prefix, target);
        let key = get_windows_encryption_key(data_root)?;
        encrypt_windows_gcm_v10(&key, plaintext)
    }
    #[cfg(target_os = "macos")]
    {
        let _ = (preferred_prefix, data_root);
        let password = get_macos_safe_storage_password(target.macos_keychain_service)?;
        let key = pbkdf2_sha1_key(&password, 1003);
        encrypt_cbc_prefixed(V10_PREFIX, &key, plaintext)
    }
    #[cfg(target_os = "linux")]
    {
        let _ = data_root;
        let target_prefix = if let Some(prefix) = preferred_prefix {
            prefix
        } else if get_linux_v11_key(target.linux_secret_tool_app_names).is_some() {
            "v11"
        } else {
            "v10"
        };
        if target_prefix == "v11" {
            let key = get_linux_v11_key(target.linux_secret_tool_app_names)
                .ok_or_else(|| linux_v11_key_error(target))?;
            return encrypt_cbc_prefixed(V11_PREFIX, &key, plaintext);
        }
        encrypt_cbc_prefixed(V10_PREFIX, &LINUX_V10_KEY, plaintext)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = (plaintext, preferred_prefix, data_root, target);
        Err("Unsupported platform".to_string())
    }
}

/// 目标描述符里「不参与加密」的字段的占位值。
///
/// [`VscodeSafeStorageTarget`] 还携带 `state.vscdb` 专用的 secret key 与扩展 id，
/// 而 [`encrypt_electron_safe_storage`] 只做「Electron safeStorage 加解密」这一件事，
/// 用不到它们；这里给一个恒定返回 `None` 的解析器，避免调用方为凑字段去编一个
/// 假的目录解析函数。
fn no_data_dir() -> Option<PathBuf> {
    None
}

/// 加密**任意 Electron / Chromium 应用**的 `safeStorage` 明文（`v10` 布局）。
///
/// 与 [`decrypt_electron_safe_storage`] 严格对称：调用方只提供**该应用自己的**
/// 密钥环标识（macOS Keychain 服务名 / Linux `secret-tool` 应用名候选），
/// 平台差异（DPAPI / Keychain / secret-tool）与 `v10` 布局全部收敛在本模块。
///
/// ## 新调用方
///
/// **Qoder 桌面版账号切换**（`qoder::switch`）需要把指定账号的凭据**写回**
/// `auth.v1.dat`：它先用 [`decrypt_electron_safe_storage`] 解出明文，改完字段后
/// 必须用同一套 `v10` 布局重新加密回去。本函数就是那条写回路径的加密入口。
///
/// ⚠️ **不重写 AES 密钥本身**：Windows 下密钥来自同目录 `Local State` 的
/// `os_crypt.encrypted_key`（DPAPI 解出），本函数只**读出来复用**，不做任何
/// `CryptProtectData` 之类的密钥写回。
///
/// `data_root` 必须与 [`decrypt_electron_safe_storage`] 传入的一致（Windows 下
/// 它就是 `Local State` 的父目录），否则会取到另一把密钥。
pub(crate) fn encrypt_electron_safe_storage(
    plaintext: &[u8],
    data_root: &Path,
    display_name: &'static str,
    macos_keychain_service: &'static str,
    linux_secret_tool_app_names: &'static [&'static str],
) -> Result<Vec<u8>, String> {
    // 平台分发入口 `encrypt_secret_payload` 接收的是 `state.vscdb` 专用的目标描述符，
    // 这里按调用方给的密钥环标识拼一个「只管加解密」的描述符；`preferred_prefix` 传
    // `None` ⇒ Linux 下沿用既有自动判定（有密钥环走 v11、否则退回 v10）。
    let target = VscodeSafeStorageTarget {
        data_dir_resolver: no_data_dir,
        display_name,
        secret_item_prefix_extension_id: "",
        secret_key: "",
        macos_keychain_service,
        linux_secret_tool_app_names,
    };
    encrypt_secret_payload(plaintext, None, data_root, &target)
}

fn decode_secret_storage_value(
    raw_value: &str,
    data_root: &Path,
    target: &VscodeSafeStorageTarget,
) -> Result<String, String> {
    let parsed: serde_json::Value = match serde_json::from_str(raw_value) {
        Ok(value) => value,
        Err(_) => return Ok(raw_value.to_string()),
    };
    if parsed.get("data").is_some() {
        let encrypted_bytes = decode_buffer_data(&parsed)?;
        let decrypted = decrypt_secret_payload(&encrypted_bytes, data_root, target)?;
        return String::from_utf8(decrypted)
            .map_err(|e| format!("Decrypted data is not valid UTF-8: {e}"));
    }
    if let Some(value) = parsed.as_str() {
        return Ok(value.to_string());
    }
    Ok(raw_value.to_string())
}

/// 读取并解密 CodeBuddy CN 当前登录 secret（明文 JSON 字符串）；保持既有行为。
pub fn read_codebuddy_cn_secret(user_data_dir: Option<&Path>) -> Result<Option<String>, String> {
    read_secret_for(&CODEBUDDY_CN_TARGET, user_data_dir)
}

/// 读取并解密指定桌面 IDE 档位的 secret（明文 JSON 字符串）。
pub fn read_codebuddy_ide_secret(
    flavor: CodeBuddyIdeFlavor,
    user_data_dir: Option<&Path>,
) -> Result<Option<String>, String> {
    read_secret_for(flavor.target(), user_data_dir)
}

/// 读取并解密指定目标的 secret（明文 JSON 字符串）。
///
/// 只读探测：即使 db 不存在也只返回 `Ok(None)`，绝不创建目录或文件（issue #91）。
pub fn read_secret_for(
    target: &VscodeSafeStorageTarget,
    user_data_dir: Option<&Path>,
) -> Result<Option<String>, String> {
    let root = match user_data_dir {
        Some(p) => p.to_path_buf(),
        None => (target.data_dir_resolver)()
            .ok_or_else(|| format!("无法定位 {} 数据目录", target.display_name))?,
    };
    let Some(db_path) = find_existing_state_db_path(&root) else {
        return Ok(None);
    };
    let data_root = data_root_from_db(&db_path)?.to_path_buf();
    let conn = Connection::open(&db_path).map_err(|e| format!("打开 state.vscdb 失败: {e}"))?;
    let key = secret_storage_item_key_for(target);
    let raw_value: Option<String> = match conn.query_row(
        "SELECT value FROM ItemTable WHERE key = ?1",
        [key.as_str()],
        |row| row.get(0),
    ) {
        Ok(value) => Some(value),
        Err(rusqlite::Error::QueryReturnedNoRows) => None,
        Err(err) => return Err(format!("查询 {} secret 失败: {err}", target.display_name)),
    };
    match raw_value {
        Some(value) => decode_secret_storage_value(&value, &data_root, target).map(Some),
        None => Ok(None),
    }
}

/// 目标 `state.vscdb` 中是否存在该 secret 行（只读查询、**不解密**）。
///
/// 供账号页轮询的状态接口使用：macOS 上解密会触发钥匙串授权弹窗，绝不能进轮询路径，
/// 因此这里只判断 key 是否存在（不读值、不解密）。
///
/// 与 [`resolve_state_db_path_for`] 的关键差异：**不创建任何目录或文件**——
/// 三个候选路径都不存在时直接返回 `Ok(false)`（`resolve_state_db_path_for` 会
/// `create_dir_all`，不能用于只读探测）。
pub fn has_secret_row_for(
    target: &VscodeSafeStorageTarget,
    user_data_dir: Option<&Path>,
) -> Result<bool, String> {
    let root = match user_data_dir {
        Some(path) => path.to_path_buf(),
        None => match (target.data_dir_resolver)() {
            Some(dir) => dir,
            None => return Ok(false),
        },
    };
    let Some(db_path) = find_existing_state_db_path(&root) else {
        return Ok(false);
    };
    // 只读打开：避免在「文件不存在」等边缘情况下由 SQLite 兜底新建空库。
    let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("打开 state.vscdb 失败: {e}"))?;
    let key = secret_storage_item_key_for(target);
    match conn.query_row(
        "SELECT 1 FROM ItemTable WHERE key = ?1 LIMIT 1",
        [key.as_str()],
        |row| row.get::<_, i64>(0),
    ) {
        Ok(_) => Ok(true),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(false),
        // 空库 / 尚未初始化 ItemTable：按「无该行」处理，不是失败。
        Err(err) if is_missing_table_error(&err) => Ok(false),
        Err(err) => Err(format!("查询 {} secret 行失败: {err}", target.display_name)),
    }
}

/// SQLite「表不存在」（`no such table`）：空库或尚未初始化 ItemTable。
fn is_missing_table_error(err: &rusqlite::Error) -> bool {
    err.to_string()
        .to_ascii_lowercase()
        .contains("no such table")
}

/// 加密并写入 CodeBuddy CN secret；保持既有行为。
pub fn inject_codebuddy_cn_secret(
    plaintext: &str,
    user_data_dir: Option<&Path>,
) -> Result<PathBuf, String> {
    inject_secret_for(&CODEBUDDY_CN_TARGET, plaintext, user_data_dir)
}

/// 加密并写入指定桌面 IDE 档位的 secret。
pub fn inject_codebuddy_ide_secret(
    flavor: CodeBuddyIdeFlavor,
    plaintext: &str,
    user_data_dir: Option<&Path>,
) -> Result<PathBuf, String> {
    inject_secret_for(flavor.target(), plaintext, user_data_dir)
}

/// 加密并写入指定目标 secret。
pub fn inject_secret_for(
    target: &VscodeSafeStorageTarget,
    plaintext: &str,
    user_data_dir: Option<&Path>,
) -> Result<PathBuf, String> {
    let db_path = resolve_state_db_path_for(target, user_data_dir)?;
    let data_root = data_root_from_db(&db_path)?.to_path_buf();
    if let Some(parent) = db_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建 state.vscdb 父目录失败: {e}"))?;
    }
    let conn = Connection::open(&db_path).map_err(|e| format!("打开 state.vscdb 失败: {e}"))?;
    conn.execute(
        "CREATE TABLE IF NOT EXISTS ItemTable (key TEXT PRIMARY KEY, value TEXT)",
        [],
    )
    .map_err(|e| format!("初始化 ItemTable 失败: {e}"))?;

    let db_key = secret_storage_item_key_for(target);
    let existing_prefix: Option<String> = match conn.query_row(
        "SELECT value FROM ItemTable WHERE key = ?",
        [db_key.as_str()],
        |row| row.get::<_, String>(0),
    ) {
        Ok(val) => {
            if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&val) {
                if let Ok(bytes) = decode_buffer_data(&parsed) {
                    detect_prefix(&bytes).map(|s| s.to_string())
                } else {
                    None
                }
            } else {
                None
            }
        }
        Err(_) => None,
    };

    let encrypted = encrypt_secret_payload(
        plaintext.as_bytes(),
        existing_prefix.as_deref(),
        &data_root,
        target,
    )?;
    let buffer_str = encode_secret_buffer(encrypted)?;
    conn.execute(
        "INSERT OR REPLACE INTO ItemTable (key, value) VALUES (?, ?)",
        rusqlite::params![db_key, buffer_str],
    )
    .map_err(|e| format!("写入 state.vscdb 失败: {e}"))?;

    // 写后校验：行存在且为 Buffer JSON
    let written: String = conn
        .query_row(
            "SELECT value FROM ItemTable WHERE key = ?",
            [db_key.as_str()],
            |row| row.get(0),
        )
        .map_err(|e| format!("写后校验失败: {e}"))?;
    let parsed: serde_json::Value =
        serde_json::from_str(&written).map_err(|e| format!("写后校验 JSON 失败: {e}"))?;
    if parsed.get("type").and_then(|v| v.as_str()) != Some("Buffer") {
        return Err("写后校验失败：value 不是 Buffer".to_string());
    }
    Ok(db_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ★ issue #153：「无法解密」必须能自证是**哪种**成因 —— 格式变了，还是密钥不配套。
    ///
    /// 可证伪：把 `describe_ciphertext` 改成恒返回 "v10" ⇒ 后两条断言红。
    #[test]
    fn describe_ciphertext_names_the_shape_of_the_blob() {
        assert_eq!(describe_ciphertext(b"v10\x01\x02"), "v10");
        assert_eq!(describe_ciphertext(b"v11\x01\x02"), "v11");
        assert_eq!(describe_ciphertext(b""), "空密文");
        let unknown = describe_ciphertext(br#"{"a":1}"#);
        assert!(unknown.contains("未知前缀"), "{unknown}");
        assert!(unknown.contains("字节"), "{unknown}");
    }

    #[test]
    fn secret_key_matches_verified_format() {
        let key = secret_storage_item_key();
        assert_eq!(
            key,
            r#"secret://{"extensionId":"tencent-cloud.coding-copilot","key":"planning-genie.new.accessTokencn"}"#
        );
        assert_eq!(
            secret_storage_item_key_for(&CODEBUDDY_INTL_TARGET),
            r#"secret://{"extensionId":"tencent-cloud.coding-copilot","key":"planning-genie.new.accessToken"}"#
        );
        assert_eq!(
            CodeBuddyIdeFlavor::Intl.keychain_service(),
            "CodeBuddy Safe Storage"
        );
        assert_ne!(
            CodeBuddyIdeFlavor::Cn.secret_key(),
            CodeBuddyIdeFlavor::Intl.secret_key()
        );
    }

    #[test]
    fn flavor_target_matches_flavor_fields() {
        for flavor in [CodeBuddyIdeFlavor::Cn, CodeBuddyIdeFlavor::Intl] {
            let target = flavor.target();
            assert_eq!(target.secret_key, flavor.secret_key());
            assert_eq!(target.macos_keychain_service, flavor.keychain_service());
            assert_eq!(
                target.linux_secret_tool_app_names,
                flavor.linux_secret_apps()
            );
            assert_eq!(target.display_name, flavor.product_label());
        }
    }

    #[test]
    fn secret_key_for_custom_target_uses_its_fields() {
        let target = VscodeSafeStorageTarget {
            data_dir_resolver: codebuddy_cn_data_dir,
            display_name: "Test",
            secret_item_prefix_extension_id: "tencent-cloud.coding-copilot",
            secret_key: "Tencent-Cloud.coding-copilot.new.accessToken",
            macos_keychain_service: "Code Safe Storage",
            linux_secret_tool_app_names: &["Code"],
        };
        assert_eq!(
            secret_storage_item_key_for(&target),
            r#"secret://{"extensionId":"tencent-cloud.coding-copilot","key":"Tencent-Cloud.coding-copilot.new.accessToken"}"#
        );
    }

    #[test]
    fn data_dir_contains_codebuddy_cn() {
        let Some(dir) = codebuddy_cn_data_dir() else {
            return;
        };
        let s = dir.to_string_lossy();
        assert!(
            s.contains("CodeBuddy CN"),
            "data dir should contain CodeBuddy CN: {s}"
        );
        let Some(intl) = codebuddy_ide_data_dir(CodeBuddyIdeFlavor::Intl) else {
            return;
        };
        let intl_s = intl.to_string_lossy();
        assert!(
            intl_s.contains("CodeBuddy") && !intl_s.contains("CodeBuddy CN"),
            "intl data dir should be CodeBuddy not CN: {intl_s}"
        );
    }

    #[test]
    fn state_db_path_ends_with_state_vscdb() {
        let Some(db) = codebuddy_cn_state_db_path() else {
            return;
        };
        assert!(db.ends_with("state.vscdb"));
        assert!(db.to_string_lossy().contains("globalStorage"));
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn cbc_roundtrip_with_known_password() {
        let key = pbkdf2_sha1_key("test-password", 1003);
        let plain = br#"{"token":"abc","accessToken":"uid+abc"}"#;
        let encrypted = encrypt_cbc_prefixed(V10_PREFIX, &key, plain).unwrap();
        assert!(encrypted.starts_with(V10_PREFIX));
        let decrypted = decrypt_cbc_prefixed(&encrypted, V10_PREFIX, &key).unwrap();
        assert_eq!(decrypted, plain);
    }

    #[test]
    fn resolve_prefers_existing_candidate() {
        let dir =
            std::env::temp_dir().join(format!("wb-cn-ide-path-test-{}", uuid::Uuid::new_v4()));
        let db = dir.join("User").join("globalStorage").join("state.vscdb");
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
        std::fs::write(&db, b"").unwrap();
        let resolved = resolve_state_db_path(Some(&dir)).unwrap();
        assert_eq!(resolved, db);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// `has_secret_row_for`：只看 key 是否存在（有行 / 无行 / 无文件三态），
    /// 且不读值、不解密、不创建任何目录或文件。
    #[test]
    fn has_secret_row_detects_row_without_creating_files() {
        let dir =
            std::env::temp_dir().join(format!("wb-cn-secret-row-test-{}", uuid::Uuid::new_v4()));
        let db = dir.join("User").join("globalStorage").join("state.vscdb");
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();

        // ① 库文件不存在 → false，且不得顺手创建目录/文件
        assert!(!has_secret_row_for(&CODEBUDDY_CN_TARGET, Some(&dir)).unwrap());
        assert!(!db.exists(), "只读探测不得创建 state.vscdb");

        let missing_root = dir.join("no-such-data-dir");
        assert!(!has_secret_row_for(&CODEBUDDY_CN_TARGET, Some(&missing_root)).unwrap());
        assert!(!missing_root.exists(), "只读探测不得创建数据目录");

        // ①b 空库（0 字节文件）：ItemTable 尚未初始化 → false，且不得报错
        std::fs::write(&db, b"").unwrap();
        assert!(!has_secret_row_for(&CODEBUDDY_CN_TARGET, Some(&dir)).unwrap());

        // ② 表存在但无该 key → false
        let conn = Connection::open(&db).unwrap();
        conn.execute(
            "CREATE TABLE ItemTable (key TEXT PRIMARY KEY, value TEXT)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO ItemTable (key, value) VALUES ('other', 'x')",
            [],
        )
        .unwrap();
        drop(conn);
        assert!(!has_secret_row_for(&CODEBUDDY_CN_TARGET, Some(&dir)).unwrap());

        // ③ 有该 key → true（值是不可解密的占位串，证明只查存在性、不走解密）
        let key = secret_storage_item_key();
        let conn = Connection::open(&db).unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO ItemTable (key, value) VALUES (?1, 'not-a-ciphertext')",
            [key.as_str()],
        )
        .unwrap();
        drop(conn);
        assert!(has_secret_row_for(&CODEBUDDY_CN_TARGET, Some(&dir)).unwrap());

        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 回归 issue #91：只读探测（`read_secret_for`）不得有任何建目录副作用，
    /// 否则 `installed` 会把探测自建的空数据目录误判为「已接入」，且用户删掉后
    /// 下次探测又会重建，形成自我维持的误报。国内版与国际版 target 一并断言。
    #[test]
    fn read_secret_probe_creates_nothing() {
        let base =
            std::env::temp_dir().join(format!("wb-cn-readonly-probe-{}", uuid::Uuid::new_v4()));

        for (label, target, root) in [
            (
                "cn/数据目录整体缺失",
                &CODEBUDDY_CN_TARGET,
                base.join("cn-missing"),
            ),
            (
                "cn/目录存在但无 globalStorage",
                &CODEBUDDY_CN_TARGET,
                base.join("cn-empty-root"),
            ),
            (
                "intl/数据目录整体缺失",
                &CODEBUDDY_INTL_TARGET,
                base.join("intl-missing"),
            ),
        ] {
            if label.ends_with("无 globalStorage") {
                std::fs::create_dir_all(&root).unwrap();
            }
            assert_eq!(
                read_secret_for(target, Some(&root)).unwrap(),
                None,
                "{label}: 无 db 时应返回 Ok(None)"
            );
            assert!(!root.join("User").exists(), "{label}: 不得创建 User/");
            assert!(
                !root.join("User").join("globalStorage").exists(),
                "{label}: 不得创建 User/globalStorage/"
            );
            assert!(
                !root.join("globalStorage").exists(),
                "{label}: 不得创建 globalStorage/"
            );
            assert!(
                !root.join("state.vscdb").exists(),
                "{label}: 不得创建 state.vscdb"
            );
        }

        std::fs::remove_dir_all(base).ok();
    }

    /// 回归 issue #91（写入路径不受影响）：db 不存在时注入仍会自动准备目录并写库成功。
    #[test]
    fn inject_still_prepares_directory() {
        let dir = std::env::temp_dir().join(format!("wb-cn-inject-mkdir-{}", uuid::Uuid::new_v4()));
        let plaintext = r#"{"token":"tok","accessToken":"uid+tok"}"#;
        let result = inject_secret_for(&CODEBUDDY_CN_TARGET, plaintext, Some(&dir));
        // Windows 上加密依赖系统 Safe Storage，无该条目会失败；只断言目录已准备好。
        let db = dir.join("User").join("globalStorage").join("state.vscdb");
        if result.is_ok() {
            assert!(db.exists(), "注入应创建 state.vscdb");
            let read = read_secret_for(&CODEBUDDY_CN_TARGET, Some(&dir)).unwrap();
            assert_eq!(read.as_deref(), Some(plaintext));
        } else {
            assert!(
                db.parent().map(|p| p.exists()).unwrap_or(false),
                "注入路径解析应准备 globalStorage 目录"
            );
        }
        std::fs::remove_dir_all(dir).ok();
    }

    /// ★ 从 `security dump-keychain` 的**真实输出形态**里抽服务名（issue #94）。
    ///
    /// 可证伪：把解析改成「按 `=` 前后 split 取第一个」会在 `<blob>` 这种带尖括号的
    /// 属性名上取错；改成不过滤 `svce` 会把 `acct` 也当成服务名。
    #[test]
    fn parse_keychain_services_extracts_only_svce() {
        let dump = r#"
keychain: "/Users/kana/Library/Keychains/login.keychain-db"
version: 512
class: "genp"
attributes:
    "acct"<blob>="Qoder Key"
    "svce"<blob>="Qoder Safe Storage"
keychain: "/Users/kana/Library/Keychains/login.keychain-db"
class: "genp"
attributes:
    "acct"<blob>="Qoder CN App Key"
    "svce"<blob>="Qoder CN App Safe Storage"
    "svce"<blob>="Qoder Safe Storage"
    "svce"<blob>="CodeBuddy CN Safe Storage"
"#;
        let services = parse_keychain_services(dump);
        assert_eq!(
            services,
            vec![
                "CodeBuddy CN Safe Storage".to_string(),
                "Qoder CN App Safe Storage".to_string(),
                "Qoder Safe Storage".to_string(),
            ],
            "只取 svce、去重、排序"
        );
        assert!(
            !services.iter().any(|name| name.contains("Qoder Key")),
            "acct 不能被当成服务名"
        );
    }

    /// ★ 枚举兜底只挑**同品牌**的 `*Safe Storage*` 条目（issue #94）。
    ///
    /// 现实场景：客户端改名后服务名从 `Qoder Safe Storage` 变成
    /// `QoderWork Safe Storage` —— 硬编码必然 miss，枚举 + 品牌词才能命中。
    ///
    /// 可证伪：去掉品牌词过滤 ⇒ `CodeBuddy CN Safe Storage` 会被选中，
    /// 拿它的密码去解 Qoder 的密文只会得到「解密失败」。
    #[test]
    fn pick_safe_storage_candidates_matches_same_brand_only() {
        let discovered = vec![
            "CodeBuddy CN Safe Storage".to_string(),
            "Qoder Safe Storage".to_string(),
            "QoderWork Safe Storage".to_string(),
            "Slack Safe Storage".to_string(),
        ];
        // 主名是国际版：排除它自己，剩下同品牌的两条里取第一条。
        let picked = pick_safe_storage_candidates(&discovered, "Qoder Safe Storage", 3);
        assert_eq!(picked, vec!["QoderWork Safe Storage".to_string()]);
        assert!(
            !picked
                .iter()
                .any(|name| name.contains("CodeBuddy") || name.contains("Slack")),
            "跨品牌必须排除"
        );

        // 主名是国内版：品牌词同样是 `qoder`，两条同族都算候选（顺序跟随发现顺序）。
        let picked_cn = pick_safe_storage_candidates(&discovered, "Qoder CN App Safe Storage", 3);
        assert_eq!(
            picked_cn,
            vec![
                "Qoder Safe Storage".to_string(),
                "QoderWork Safe Storage".to_string(),
            ]
        );

        // 上限生效：每个候选都可能弹一次授权框，不能无上限地试。
        let many: Vec<String> = (0..5).map(|i| format!("Qoder{i} Safe Storage")).collect();
        assert_eq!(
            pick_safe_storage_candidates(&many, "Qoder Safe Storage", 3).len(),
            3
        );

        /* ★ 区域标记不一致的排到最后：拿国内版的密码解国际版的密文只会「解密失败」，
        比「读不到密码」更难查（两者都是同一品牌，光看名字分不出来）。 */
        let mixed = vec![
            "Qoder CN App Safe Storage".to_string(),
            "QoderWork Safe Storage".to_string(),
        ];
        let global_first = pick_safe_storage_candidates(&mixed, "Qoder Safe Storage", 3);
        assert_eq!(
            global_first,
            vec![
                "QoderWork Safe Storage".to_string(),
                "Qoder CN App Safe Storage".to_string(),
            ],
            "主名不带 CN ⇒ 带 CN 的候选排后面"
        );
        let cn_first = pick_safe_storage_candidates(&mixed, "Qoder CN App Safe Storage", 3);
        assert_eq!(
            cn_first,
            vec!["QoderWork Safe Storage".to_string()],
            "主名带 CN ⇒ 同区域的（Work 那条不带 CN）先试"
        );
    }

    /// Linux 写入 → 读回必须还原原文：有密钥环走 v11、没有则退回 peanuts 的 v10，
    /// 两条路都要能自洽。
    #[cfg(target_os = "linux")]
    #[test]
    fn linux_inject_then_read_roundtrip() {
        let dir = std::env::temp_dir().join(format!("wb-linux-inject-{}", uuid::Uuid::new_v4()));
        let plaintext = r#"{"token":"tok","accessToken":"uid+tok"}"#;
        inject_secret_for(&CODEBUDDY_CN_TARGET, plaintext, Some(&dir)).unwrap();
        let read = read_secret_for(&CODEBUDDY_CN_TARGET, Some(&dir)).unwrap();
        assert_eq!(read.as_deref(), Some(plaintext));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
