//! Loomy（讯飞办公助手）短信验证码登录。
//!
//! ## 为什么需要它
//!
//! Loomy 的常规登录态来自桌面客户端的 `auth-session.json`（见 [`super::external_loomy_import`]），
//! 但那条路要求「装了客户端、且已经登录过」。短信登录补的是另一半：
//! **在装了客户端、但想登另一个账号**（或客户端登录态已过期）时，用户不必卸装重装，
//! 直接在本仓里用手机号 + 验证码登录，结果落进本仓账号库。
//!
//! ## 协议（照官方桌面客户端的账号平面）
//!
//! 账号平面是**独立主机** `account.xfinfr.com`，请求用 HMAC-SHA1 签名：
//!
//! ```text
//! stringToSign = METHOD \n 逐段编码后的 path \n query \n base64(md5(body)) \n
//!                content-type \n date \n nonce \n 空行 \n 空行      （九行，末尾两个换行）
//! authorization: account <accessKeyId>:<base64(HMAC-SHA1(secret, stringToSign))>
//! ```
//!
//! 两条端点：
//! - `POST /login/phone/sendMsgCode`  `{base, param:{ccode:"86", phone, expire:300}}` → `data.msgid`
//! - `POST /login/phone/checkCode`    `{base, param:{ccode:"86", phone, mcode, msgid, expire:1209600}}` → `data.session`
//!
//! ## 凭据从哪来
//!
//! 签名用的 `accessKeyId` / `accessKeySecret` / `appId` 是**客户端自己**的资源：
//! 它们被加密在安装包的 `.env.prod` 里（`LOOMYENC1:` 前缀 = scrypt 派生密钥 + AES-256-GCM）。
//! 本模块**运行时解密**、只在内存里用，绝不内置副本、绝不落盘、绝不进日志——
//! 与参考实现同一取舍：能读客户端写下的登录态，也就能读它自己的配置。
//! 找不到安装（或配置解不开）时返回**可执行**的原因，而不是「登录失败」。
//!
//! @module

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use hmac::{Hmac, Mac};
use md5::{Digest as _, Md5};
use serde_json::{json, Value};
use sha1::Sha1;

use super::external_credits;

const ENV_MAGIC: &str = "LOOMYENC1";
/// 客户端自带的「混淆」口令——不是秘密（app 自己的源码里就写着），只是防止明文直读。
const ENV_PASSPHRASE: &str = "loomy::env::3f9c1d2a7b6e4f08::local-obfuscation::v1";
const SEND_PATH: &str = "/login/phone/sendMsgCode";
const CHECK_PATH: &str = "/login/phone/checkCode";
/// 账号平面发码的冷却（服务端也会拦，这里先挡一轮，避免用户连点）。
pub const SEND_COOLDOWN_MS: i64 = 60_000;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

type HmacSha1 = Hmac<Sha1>;

struct XfyunConfig {
    base_url: String,
    access_key_id: String,
    access_key_secret: String,
    app_id: String,
}

/// 客户端 `.env.prod` 的候选位置（macOS 是实测路径；Windows / Linux 是 Electron 安装的
/// 常见布局——读不到就给出「需要安装 Loomy 桌面端」的可执行原因）。
fn env_candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    #[cfg(target_os = "macos")]
    {
        paths.push(PathBuf::from(
            "/Applications/Loomy.app/Contents/Resources/.env.prod",
        ));
        if let Some(home) = dirs::home_dir() {
            paths.push(home.join("Applications/Loomy.app/Contents/Resources/.env.prod"));
        }
    }
    #[cfg(target_os = "windows")]
    {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        let roaming = std::env::var_os("APPDATA").map(PathBuf::from);
        let program_files = std::env::var_os("PROGRAMFILES").map(PathBuf::from);
        if let Some(local) = &local {
            for product in ["Programs/loomy", "Programs/Loomy", "loomy", "Loomy"] {
                paths.push(local.join(product).join("resources/.env.prod"));
            }
        }
        if let Some(roaming) = &roaming {
            for product in ["loomy", "Loomy"] {
                paths.push(roaming.join(product).join("resources/.env.prod"));
            }
        }
        if let Some(program_files) = &program_files {
            paths.push(program_files.join("Loomy/resources/.env.prod"));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for product in ["Loomy", "loomy"] {
            paths.push(PathBuf::from(format!("/opt/{product}/resources/.env.prod")));
        }
    }
    paths
}

/// 解析签名配置；失败时给出「为什么不能用短信登录」。
fn resolve_config() -> Result<XfyunConfig, String> {
    let mut seen: Vec<String> = Vec::new();
    for path in env_candidates() {
        seen.push(path.display().to_string());
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(env) = decrypt_env(&raw) else {
            continue;
        };
        if let Some(config) = config_from_env(&env) {
            return Ok(config);
        }
    }
    Err(format!(
        "短信登录需要本机安装 Loomy 桌面端（用它自带的账号配置签名）。已查看 {} 个位置都没找到可用配置。",
        seen.len()
    ))
}

fn config_from_env(env: &HashMap<String, String>) -> Option<XfyunConfig> {
    let pick = |suffix: &str| {
        env.get(&format!("LOOMY_XFYUN_{suffix}"))
            .or_else(|| env.get(&format!("VITE_XFYUN_{suffix}")))
            .cloned()
    };
    Some(XfyunConfig {
        base_url: pick("BASE_URL")?,
        access_key_id: pick("ACCESS_KEY_ID")?,
        access_key_secret: pick("ACCESS_KEY_SECRET")?,
        app_id: pick("APP_ID")?,
    })
}

/// `LOOMYENC1:salt16|iv12|tag16|ciphertext`，密钥 = scrypt(passphrase, salt, 32)。
fn decrypt_env(raw: &str) -> Result<HashMap<String, String>, String> {
    let raw = raw.trim();
    let Some(payload) = raw.strip_prefix(&format!("{ENV_MAGIC}:")) else {
        return Ok(parse_dotenv(raw));
    };
    let bytes = B64
        .decode(payload.trim())
        .map_err(|_| "客户端配置的加密载荷不是合法 base64".to_string())?;
    const SALT_LEN: usize = 16;
    const IV_LEN: usize = 12;
    const TAG_LEN: usize = 16;
    if bytes.len() <= SALT_LEN + IV_LEN + TAG_LEN {
        return Err("客户端配置的加密载荷过短".to_string());
    }
    let salt = &bytes[..SALT_LEN];
    let iv = &bytes[SALT_LEN..SALT_LEN + IV_LEN];
    let tag = &bytes[SALT_LEN + IV_LEN..SALT_LEN + IV_LEN + TAG_LEN];
    let data = &bytes[SALT_LEN + IV_LEN + TAG_LEN..];
    // Node `scryptSync` 的默认参数：N=16384（log_n=14）、r=8、p=1。
    let params = scrypt::Params::new(14, 8, 1, 32).map_err(|_| "scrypt 参数无效".to_string())?;
    let mut key = [0u8; 32];
    scrypt::scrypt(ENV_PASSPHRASE.as_bytes(), salt, &params, &mut key)
        .map_err(|_| "scrypt 派生失败".to_string())?;
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| "AES 密钥无效".to_string())?;
    let mut sealed = data.to_vec();
    sealed.extend_from_slice(tag);
    let plaintext = cipher
        .decrypt(Nonce::from_slice(iv), sealed.as_ref())
        .map_err(|_| "客户端配置解密失败（版本可能已变）".to_string())?;
    let text = String::from_utf8(plaintext).map_err(|_| "客户端配置不是 UTF-8".to_string())?;
    Ok(parse_dotenv(&text))
}

fn parse_dotenv(text: &str) -> HashMap<String, String> {
    let mut values = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty()
            || !key
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
        {
            continue;
        }
        values.insert(key.to_string(), value.trim().to_string());
    }
    values
}

/// RFC 3986 逐段编码（等价 `encodeURIComponent` + 对 `!'()*` 补转义）。
fn escape_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        let keep = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/');
        if keep {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// 九行签名串（末尾两个换行，与服务端逐字节一致）。
fn string_to_sign(
    method: &str,
    path: &str,
    query: &str,
    body_md5: &str,
    content_type: &str,
    date: &str,
    nonce: &str,
) -> String {
    format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}\n\n",
        method,
        escape_path(path),
        query,
        body_md5,
        content_type,
        date,
        nonce
    )
}

fn md5_b64(text: &str) -> String {
    B64.encode(Md5::digest(text.as_bytes()))
}

fn signature(secret: &str, string_to_sign: &str) -> Result<String, String> {
    let mut mac = <HmacSha1 as Mac>::new_from_slice(secret.as_bytes())
        .map_err(|_| "HMAC 密钥无效".to_string())?;
    mac.update(string_to_sign.as_bytes());
    Ok(B64.encode(mac.finalize().into_bytes()))
}

fn phone_is_valid(phone: &str) -> bool {
    let bytes = phone.as_bytes();
    bytes.len() == 11
        && bytes[0] == b'1'
        && (b'3'..=b'9').contains(&bytes[1])
        && bytes.iter().all(u8::is_ascii_digit)
}

/// 发一条登录短信；返回后续校验要用的 `msgid`。
pub async fn send_code(phone: &str) -> Result<Value, String> {
    let phone = phone.trim();
    if !phone_is_valid(phone) {
        return Err("请填写 11 位中国大陆手机号".into());
    }
    let config = resolve_config()?;
    let body = json!({
        "base": xfyun_base(&config.app_id),
        "param": { "ccode": "86", "phone": phone, "expire": 300 },
    });
    let data = request_account(&config, SEND_PATH, &body).await?;
    let msgid = data
        .get("msgid")
        .and_then(Value::as_str)
        .filter(|msgid| !msgid.is_empty())
        .ok_or("账号服务未返回 msgid（短信可能没发出去）")?;
    Ok(json!({ "msgid": msgid, "cooldownMs": SEND_COOLDOWN_MS }))
}

/// 校验验证码并落库。成功返回新账号的 `id` / `name`。
pub async fn verify_code(phone: &str, code: &str, msgid: &str) -> Result<Value, String> {
    let phone = phone.trim();
    let code = code.trim();
    if !phone_is_valid(phone) {
        return Err("请填写 11 位中国大陆手机号".into());
    }
    if code.is_empty() || code.chars().any(char::is_control) {
        return Err("请填写短信验证码".into());
    }
    if msgid.is_empty() {
        return Err("请先点「发送验证码」".into());
    }
    let config = resolve_config()?;
    let body = json!({
        "base": xfyun_base(&config.app_id),
        "param": {
            "ccode": "86",
            "phone": phone,
            "mcode": code,
            "msgid": msgid,
            // 与官方客户端一致：会话有效期 14 天。
            "expire": 14 * 24 * 3600,
        },
    });
    let data = request_account(&config, CHECK_PATH, &body).await?;
    let session = data
        .get("session")
        .and_then(Value::as_str)
        .filter(|session| session.len() >= 16 && !session.chars().any(char::is_whitespace))
        .ok_or("账号服务未返回可用的 session（登录可能被拒绝，请重试）")?;
    // 上游不一定回带号码；用**用户亲手输入**的那个兜底，账号才有可辨认的名字。
    let display_phone = data
        .get("phone")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(phone);
    let label = format!("Loomy {display_phone}");
    let saved = external_credits::add_account("loomy", &label, session, None)?;
    Ok(json!({
        "id": saved.get("id").cloned().unwrap_or(Value::Null),
        "name": label,
    }))
}

fn xfyun_base(app_id: &str) -> Value {
    json!({
        "appid": app_id,
        "modelid": "Web",
        "version": "1.0.0",
        "devid": "web",
        "ua": "Loomy|Desktop|Electron|macOS",
        "traceid": uuid::Uuid::new_v4().simple().to_string(),
    })
}

/// 发一条签名请求并剥信封：成功时返回 `data`，失败时返回可读原因。
async fn request_account(config: &XfyunConfig, path: &str, body: &Value) -> Result<Value, String> {
    let body_text = serde_json::to_string(body).map_err(|error| error.to_string())?;
    let date = chrono::Utc::now()
        .format("%a, %d %b %Y %H:%M:%S GMT")
        .to_string();
    let nonce = uuid::Uuid::new_v4().to_string();
    let content_type = "application/json";
    let body_md5 = md5_b64(&body_text);
    let to_sign = string_to_sign("POST", path, "", &body_md5, content_type, &date, &nonce);
    let signature = signature(&config.access_key_secret, &to_sign)?;
    let client = reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| format!("创建账号请求客户端失败：{error}"))?;
    let response = client
        .post(format!("{}{}", config.base_url.trim_end_matches('/'), path))
        .header(
            "authorization",
            format!("account {}:{}", config.access_key_id, signature),
        )
        .header("date", &date)
        .header("nonce", &nonce)
        .header("content-type", content_type)
        .header("content-md5", &body_md5)
        .body(body_text)
        .send()
        .await
        .map_err(|error| format!("账号请求失败：{error}"))?;
    let status = response.status();
    let payload: Value = response.json().await.unwrap_or(Value::Null);
    let code = payload
        .get("code")
        .map(|code| match code {
            Value::String(text) => text.trim().to_string(),
            Value::Number(number) => number.to_string(),
            _ => String::new(),
        })
        .unwrap_or_default();
    if !matches!(code.as_str(), "" | "0" | "200" | "000000") {
        let desc = payload
            .get("desc")
            .or_else(|| payload.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("账号服务返回错误");
        return Err(format!("{desc}（code {code}）"));
    }
    if !status.is_success() {
        return Err(format!("账号服务返回 HTTP {status}"));
    }
    Ok(payload.get("data").cloned().unwrap_or(payload))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_to_sign_is_nine_lines_ending_with_two_newlines() {
        let text = string_to_sign(
            "POST",
            "/login/phone/sendMsgCode",
            "",
            "abc=",
            "application/json",
            "Mon, 01 Dec 2026 10:00:00 GMT",
            "nonce-1",
        );
        assert_eq!(
            text,
            "POST\n/login/phone/sendMsgCode\n\nabc=\napplication/json\nMon, 01 Dec 2026 10:00:00 GMT\nnonce-1\n\n"
        );
        assert_eq!(text.matches('\n').count(), 8, "九行 = 8 个换行");
    }

    #[test]
    fn md5_matches_known_vector() {
        // md5("") 的 base64 = 1B2M2Y8AsgTpgAmY7PhCfg==（RFC 1321 空串向量）。
        assert_eq!(md5_b64(""), "1B2M2Y8AsgTpgAmY7PhCfg==");
        assert_eq!(md5_b64("abc"), "kAFQmDzST7DWlj99KOF/cg==");
    }

    #[test]
    fn hmac_sha1_matches_known_vector() {
        // RFC 2202 用例 2：key = "Jefe"，data = "what do ya want for nothing?"。
        let sig = signature("Jefe", "what do ya want for nothing?").unwrap();
        assert_eq!(sig, "7/zfauXrL6LSdBbV8YTfnCWafHk=");
    }

    #[test]
    #[allow(clippy::unnecessary_get_then_check)]
    fn dotenv_parses_only_upper_keys() {
        let env = parse_dotenv(
            "LOOMY_XFYUN_APP_ID=app-1\n# comment\nlower=skip\nVITE_XFYUN_BASE_URL=https://example\n\nEMPTY=\n",
        );
        assert_eq!(
            env.get("LOOMY_XFYUN_APP_ID").map(String::as_str),
            Some("app-1")
        );
        assert_eq!(
            env.get("VITE_XFYUN_BASE_URL").map(String::as_str),
            Some("https://example")
        );
        assert_eq!(env.get("EMPTY").map(String::as_str), Some(""));
        assert!(env.get("lower").is_none());
    }

    #[test]
    fn plain_dotenv_passes_through_decrypt() {
        let env = decrypt_env("LOOMY_XFYUN_APP_ID=app-2").unwrap();
        assert_eq!(
            env.get("LOOMY_XFYUN_APP_ID").map(String::as_str),
            Some("app-2")
        );
    }

    #[test]
    fn encrypted_payload_must_be_well_formed() {
        assert!(decrypt_env("LOOMYENC1:not-base64!!").is_err());
        assert!(decrypt_env("LOOMYENC1:AAAA").is_err(), "过短载荷必须拒绝");
    }

    #[test]
    fn config_requires_all_four_fields() {
        let mut env = HashMap::new();
        env.insert("LOOMY_XFYUN_BASE_URL".to_string(), "https://a".to_string());
        env.insert("LOOMY_XFYUN_ACCESS_KEY_ID".to_string(), "id".to_string());
        env.insert(
            "LOOMY_XFYUN_ACCESS_KEY_SECRET".to_string(),
            "sk".to_string(),
        );
        assert!(config_from_env(&env).is_none(), "缺 app_id 必须失败");
        env.insert("LOOMY_XFYUN_APP_ID".to_string(), "app".to_string());
        let config = config_from_env(&env).unwrap();
        assert_eq!(config.base_url, "https://a");
        assert_eq!(config.app_id, "app");
    }

    #[test]
    fn phone_validation_follows_the_account_api() {
        assert!(phone_is_valid("13800000000"));
        assert!(phone_is_valid("19912345678"));
        assert!(!phone_is_valid("12800000000"), "第二位必须是 3-9");
        assert!(!phone_is_valid("1380000000"), "必须 11 位");
        assert!(!phone_is_valid("1380000000a"), "必须全数字");
    }

    #[test]
    fn path_escaping_keeps_slashes_and_encodes_the_rest() {
        assert_eq!(
            escape_path("/login/phone/sendMsgCode"),
            "/login/phone/sendMsgCode"
        );
        assert_eq!(escape_path("/a b/c"), "/a%20b/c");
        assert_eq!(escape_path("/a(b)"), "/a%28b%29");
    }

    #[test]
    fn trace_id_is_32_hex_characters() {
        let base = xfyun_base("app");
        let trace = base.get("traceid").and_then(Value::as_str).unwrap();
        assert_eq!(trace.len(), 32);
        assert!(trace.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_eq!(base.get("modelid").and_then(Value::as_str), Some("Web"));
        assert_eq!(base.get("devid").and_then(Value::as_str), Some("web"));
    }

    #[test]
    fn env_candidates_are_absolute_and_named_dotenv_prod() {
        for path in env_candidates() {
            assert!(path.is_absolute(), "候选必须是绝对路径：{}", path.display());
            assert_eq!(
                path.file_name().and_then(|name| name.to_str()),
                Some(".env.prod")
            );
        }
    }
}
