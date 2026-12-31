//! DeepSeek Harness（DSH 平台授权）adapter：PKCE 浏览器登录 + 身份 + 钱包额度 + 原生收集。
//!
//! 常量与请求形状对齐只读参考 `cc-switch/src-tauri/src/services/dsh_account.rs` 与
//! `dsh_config.rs`：
//! - Platform origin `https://platform.deepseek.com`；
//! - `POST /auth-api/v0/dsh/auth_init`（PKCE S256 + state + redirect_uri），
//!   `POST /auth-api/v0/dsh/auth_exchange`（code + verifier + 设备信息）；
//! - 身份 `GET /auth-api/v0/users/current`，钱包 `GET /api/v0/users/get_user_summary`；
//! - 平台请求头：`x-client-platform: web`、`x-client-bundle-id: ""`、`x-client-locale: zh_CN`、
//!   `x-client-timezone-offset: <秒>`，带令牌的请求另加 `x-dsh-auth-token`（无 Bearer 前缀）；
//! - 响应外层 `{ code: 0, data: { biz_data: {...} } }`，`code == 0` 才取 `biz_data`；
//! - 本机凭据落在 `$DSH_HOME/.credentials.yaml`（缺省 `~/.dsh/`），记录键
//!   `deepseek-account-platform/default`（grant: `{version, token, issuer}`），
//!   设备记录 `deepseek-account-platform/device`（payload.id，uuid）。
//!
//! 纪律：本模块只构造请求描述 + 解析 JSON；出站 HTTP 由 `super::super::http::HttpTransport`
//! 发出。离线单测只喂 fixture JSON 与 `FakeTransport`，不读真实账号 / 真实钥匙串。

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::super::http::{HttpRequest, HttpTransport};
use super::{
    f64_field, now_ms, pkce_challenge, random_code_verifier, random_state, str_field,
    NativeAccount, SwitchOutcome,
};
use crate::modules::auth_center::native::{env_nonempty, write_file};
use crate::modules::upstream_accounts::{
    AccountIdentity, AccountQuotaCache, AccountQuotaCredits,
};

/// DSH 平台 origin（令牌只发往这里）。
pub const PLATFORM_ORIGIN: &str = "https://platform.deepseek.com";
/// 固定 loopback 回调地址。本仓不监听该端口：用户粘贴回调 URL，由上层解析 `code`。
pub const FIXED_REDIRECT_URI: &str = "http://127.0.0.1:53682/oauth/callback";
/// 账号 grant 记录键。
const ACCOUNT_RECORD: &str = "deepseek-account-platform/default";
/// 设备记录键。
const DEVICE_RECORD: &str = "deepseek-account-platform/device";
const DEFAULT_EXPIRES_IN: u64 = 600;

/// auth_init 解析结果（上层据此打开授权页并保存 flow 上下文）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DshAuthInit {
    pub authorize_url: String,
    pub authorize_id: String,
    pub expires_in: u64,
}

// ─────────────────────────── 本地路径 / 凭据文档 ───────────────────────────

/// 解析 DSH home：显式 env 优先，否则回落当前进程 home 下的 `.dsh`。
/// 纯函数（env 由调用方传入），便于离线测试 env 分支而不碰全局环境变量。
fn resolve_home(env: Option<&str>) -> PathBuf {
    match env.filter(|value| !value.trim().is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => crate::modules::config::home_dir().join(".dsh"),
    }
}

/// 当前进程读到的 DSH home（env `DSH_HOME`，缺省 `~/.dsh`）。
pub fn home_dir() -> PathBuf {
    resolve_home(env_nonempty("DSH_HOME").as_deref())
}

/// `.credentials.yaml` 路径。
pub fn credentials_path() -> PathBuf {
    home_dir().join(".credentials.yaml")
}

/// 读凭据 YAML；文件不存在 → 空文档（不创建文件）；解析失败 → Err。
fn load_document(path: &Path) -> Result<Value, String> {
    #[cfg(test)]
    if !crate::modules::config::fixture_allows(path) {
        return Err("测试读取路径超出夹具目录".into());
    }
    let text = match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => return Ok(json!({ "version": 1, "refs": {}, "records": {} })),
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(json!({ "version": 1, "refs": {}, "records": {} }))
        }
        Err(error) => return Err(format!("读取 DSH 凭据失败 {}: {error}", path.display())),
    };
    serde_yaml::from_str::<Value>(&text)
        .map_err(|error| format!("解析 DSH 凭据 YAML 失败 {}: {error}", path.display()))
}

fn write_document(path: &Path, document: &Value) -> Result<(), String> {
    let yaml = serde_yaml::to_string(document)
        .map_err(|error| format!("序列化 DSH 凭据 YAML 失败: {error}"))?;
    write_file(path, yaml.as_bytes())
}

/// 取文档里的设备 id；合法 UUID 才沿用，否则返回 None。
fn existing_device_id(document: &Value) -> Option<String> {
    let id = document["records"][DEVICE_RECORD]["payload"]["id"].as_str()?;
    uuid::Uuid::parse_str(id).ok()?;
    Some(id.to_string())
}

/// 确保文档里有设备 id；返回 (id, 是否新生成)。
fn ensure_device_id(document: &mut Value) -> (String, bool) {
    if let Some(id) = existing_device_id(document) {
        return (id, false);
    }
    let id = uuid::Uuid::new_v4().to_string();
    document["records"][DEVICE_RECORD] = json!({ "kind": "grant", "payload": { "id": id } });
    (id, true)
}

// ─────────────────────────── 请求头 / 响应封装 ───────────────────────────

/// 平台客户端身份头；带令牌时再加 `x-dsh-auth-token`（无 Bearer 前缀）。
fn platform_headers(mut request: HttpRequest, token: Option<&str>) -> HttpRequest {
    let timezone_offset = chrono::Local::now().offset().local_minus_utc();
    request = request
        .with_header("x-client-platform", "web")
        .with_header("x-client-bundle-id", "")
        .with_header("x-client-locale", "zh_CN")
        .with_header("x-client-timezone-offset", &timezone_offset.to_string());
    if let Some(token) = token {
        request = request.with_header("x-dsh-auth-token", token);
    }
    request
}

/// 取 `data.biz_data`；若响应已是裸 biz_data（无外层信封）则原样返回。
fn biz_data(body: &Value) -> &Value {
    body.get("data")
        .and_then(|data| data.get("biz_data"))
        .filter(|v| !v.is_null())
        .unwrap_or(body)
}

/// 校验授权 URL：同 origin、同 path `/dsh/authorize`，不带 userinfo / fragment。
fn validate_authorize_url(url: &str) -> Result<String, String> {
    let trimmed = url.trim();
    let prefix = format!("{PLATFORM_ORIGIN}/dsh/authorize");
    let Some(rest) = trimmed.strip_prefix(&prefix) else {
        return Err("DeepSeek 授权地址不属于官方平台".to_string());
    };
    if trimmed.contains('@') || trimmed.contains('#') {
        return Err("DeepSeek 授权地址带不允许的 userinfo / fragment".to_string());
    }
    if !rest.is_empty() && !rest.starts_with('?') {
        return Err("DeepSeek 授权地址路径不符合预期".to_string());
    }
    Ok(trimmed.to_string())
}

// ─────────────────────────── PKCE 登录 ───────────────────────────

/// 生成本机设备模型 / 系统版本标识（对齐参考 `device_model` / `os_version` 口径；
/// 系统版本号无法离线读取，按 `os arch` 简化填充，保证非空不被平台拒绝）。
fn device_model_os() -> (String, String) {
    let os = match std::env::consts::OS {
        "windows" => "win32",
        "macos" => "darwin",
        other => other,
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "ia32",
        other => other,
    };
    (format!("{os}-{arch}"), format!("{os} {arch}"))
}

/// 发起 PKCE 登录：读/建设备 id，构造 auth_init 请求与 flow 上下文 meta。
///
/// meta = `{ state, verifier, redirectUri, deviceId }`；交换阶段由上层原样带回。
pub fn auth_init_request() -> Result<(HttpRequest, Value), String> {
    let path = credentials_path();
    let mut document = load_document(&path)?;
    let (device_id, created) = ensure_device_id(&mut document);
    if created {
        write_document(&path, &document)?;
    }

    let verifier = random_code_verifier();
    let challenge = pkce_challenge(&verifier);
    let state = random_state();

    let body = json!({
        "code_challenge": challenge,
        "code_challenge_method": "S256",
        "state": state,
        "redirect_uri": FIXED_REDIRECT_URI,
        "locale": "zh_CN",
        "login_source": "web",
    });
    let request = platform_headers(
        HttpRequest::post_json(format!("{PLATFORM_ORIGIN}/auth-api/v0/dsh/auth_init"), body),
        None,
    );
    let meta = json!({
        "state": state,
        "verifier": verifier,
        "redirectUri": FIXED_REDIRECT_URI,
        "deviceId": device_id,
    });
    Ok((request, meta))
}

/// 解析 auth_init 响应：授权页地址 / 授权 id / 有效期。
pub fn parse_auth_init(body: &Value) -> Result<DshAuthInit, String> {
    let biz = biz_data(body);
    let authorize_url = str_field(biz, "authorize_url")
        .ok_or_else(|| "DeepSeek 登录响应缺少 authorize_url".to_string())?;
    let authorize_url = validate_authorize_url(&authorize_url)?;
    let authorize_id = str_field(biz, "authorize_id")
        .ok_or_else(|| "DeepSeek 登录响应缺少 authorize_id".to_string())?;
    let expires_in = f64_field(biz, "expires_in")
        .filter(|v| *v > 0.0)
        .map(|v| v as u64)
        .unwrap_or(DEFAULT_EXPIRES_IN);
    Ok(DshAuthInit {
        authorize_url,
        authorize_id,
        expires_in,
    })
}

/// 兑换授权码：POST `/auth-api/v0/dsh/auth_exchange`。
/// verifier / redirect_uri / device_id 取自 auth_init 保存的 meta。
pub fn exchange_request(code: &str, meta: &Value) -> HttpRequest {
    let verifier = str_field(meta, "verifier").unwrap_or_default();
    let redirect_uri = str_field(meta, "redirectUri").unwrap_or_else(|| FIXED_REDIRECT_URI.to_string());
    let device_id = str_field(meta, "deviceId").unwrap_or_default();
    let (device_model, os_version) = device_model_os();

    let body = json!({
        "code": code,
        "code_verifier": verifier,
        "redirect_uri": redirect_uri,
        "device_id": device_id,
        "device_model": device_model,
        "os_version": os_version,
    });
    platform_headers(
        HttpRequest::post_json(format!("{PLATFORM_ORIGIN}/auth-api/v0/dsh/auth_exchange"), body),
        None,
    )
}

/// 解析兑换响应：`biz_data.token`（非空且可打印 ASCII）。
pub fn parse_exchange(body: &Value) -> Result<String, String> {
    let biz = biz_data(body);
    let token = str_field(biz, "token")
        .ok_or_else(|| "DeepSeek 登录失败：平台没有返回令牌".to_string())?;
    let printable = token.bytes().all(|b| (0x21..=0x7e).contains(&b));
    if !printable {
        return Err("DeepSeek 登录失败：令牌格式不合法".to_string());
    }
    Ok(token)
}

// ─────────────────────────── 身份 / 钱包 ───────────────────────────

/// 身份请求：GET `/auth-api/v0/users/current`。
pub fn profile_request(token: &str) -> HttpRequest {
    platform_headers(
        HttpRequest::get(format!("{PLATFORM_ORIGIN}/auth-api/v0/users/current")),
        Some(token),
    )
}

/// 解析身份响应：login 取 `id_profile.name`（回落手机号 / 邮箱），org 取 `id`。
pub fn parse_profile(body: &Value) -> AccountIdentity {
    let biz = biz_data(body);
    let id_profile = biz.get("id_profile");
    let login = id_profile
        .and_then(|p| str_field(p, "name"))
        .or_else(|| str_field(biz, "mobile"))
        .or_else(|| str_field(biz, "mobile_number"))
        .or_else(|| str_field(biz, "email"));
    AccountIdentity {
        login,
        plan: None,
        org: str_field(biz, "id"),
        edition: None,
    }
}

/// 钱包请求：GET `/api/v0/users/get_user_summary`。
pub fn wallet_request(token: &str) -> HttpRequest {
    platform_headers(
        HttpRequest::get(format!("{PLATFORM_ORIGIN}/api/v0/users/get_user_summary")),
        Some(token),
    )
}

/// 把钱包数组里的余额累加为 f64（字符串或数字都容忍）。
fn sum_wallets(wallets: Option<&Value>) -> f64 {
    wallets
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|wallet| f64_field(wallet, "balance"))
        .sum()
}

/// 解析钱包响应：充值钱包 + 赠钱包余额求和，落到 credits.balance 与 cache.balance。
pub fn parse_wallet(body: &Value) -> AccountQuotaCache {
    let biz = biz_data(body);
    let normal = sum_wallets(biz.get("normal_wallets"));
    let bonus = sum_wallets(biz.get("bonus_wallets"));
    let total = normal + bonus;
    let credits = Some(AccountQuotaCredits {
        balance: Some(total),
        used: None,
        remaining: Some(total),
        ..Default::default()
    });
    AccountQuotaCache {
        plan: None,
        windows: Vec::new(),
        credits,
        balance: Some(total),
        fetched_at: Some(now_ms()),
        source: Some("dsh".to_string()),
        last_error: None,
    }
}

// ─────────────────────────── 落账账号 ───────────────────────────

/// 令牌 → 可落账的本机原生账号。
pub fn native_from_token(token: &str, issuer: &str, identity: AccountIdentity) -> NativeAccount {
    let name = identity
        .clone()
        .login
        .unwrap_or_else(|| "DeepSeek 当前登录".to_string());
    let envelope = json!({
        "kind": "dsh-grant",
        "token": token,
        "issuer": issuer,
    });
    NativeAccount {
        name,
        identity,
        credential: token.to_string(),
        refresh_credential: None,
        envelope,
        expires_at: None,
        native_slot: Some("file-set"),
        in_use: true,
        credential_kind: "oauth",
        secret_kind: "dsh-grant",
    }
}

/// 读本机 DSH 凭据文档里的账号 grant；没有记录 → `Ok(None)`，不创建文件。
pub fn collect_native() -> Result<Option<NativeAccount>, String> {
    let path = credentials_path();
    let document = match std::fs::metadata(&path) {
        Ok(meta) if meta.is_file() => load_document(&path)?,
        _ => return Ok(None),
    };
    let record = &document["records"][ACCOUNT_RECORD];
    if record.is_null() {
        return Ok(None);
    }
    let payload = &record["payload"];
    match (
        record["kind"].as_str(),
        payload["token"].as_str(),
        payload["issuer"].as_str(),
    ) {
        (Some("grant"), Some(token), Some(issuer)) if !token.is_empty() => Ok(Some(
            native_from_token(token, issuer, AccountIdentity::default()),
        )),
        _ => Err("未识别的 DeepSeek 账号登录记录（.credentials.yaml）".to_string()),
    }
}

/// DSH 为单账号服务：不支持把另一个账号写回原生槽位。
pub fn switch_native(_account_id: &str, _envelope: &Value) -> Result<SwitchOutcome, String> {
    Err("DSH 为单账号服务，不支持切换原生槽位".to_string())
}

/// 把授权码兑换得到的 grant 写回本机 DSH 凭据文档
/// （`records["deepseek-account-platform/default"] = {kind: grant, payload: {version: 1, token, issuer}}`），
/// 保留文档里的其它记录（如设备 id）。对齐参考 `dsh_account::finish_login` 的
/// `store_account_grant(token, PLATFORM_ORIGIN)`：DSH 重新加载该文件即完成登录。
pub fn store_account_grant(token: &str, issuer: &str) -> Result<(), String> {
    let path = credentials_path();
    let mut document = load_document(&path)?;
    if !document.is_object() {
        document = json!({ "version": 1, "refs": {}, "records": {} });
    }
    document["records"][ACCOUNT_RECORD] = json!({
        "kind": "grant",
        "payload": { "version": 1, "token": token, "issuer": issuer }
    });
    write_document(&path, &document)
}

// ─────────────────────────── 额度刷新 ───────────────────────────

/// 经出站 transport 拉取钱包额度；信封取 `token` / `issuer`，issuer 必须是官方平台。
pub fn quota_refresh(
    transport: &dyn HttpTransport,
    envelope: &Value,
) -> Result<AccountQuotaCache, String> {
    let token = str_field(envelope, "token")
        .ok_or_else(|| "DSH 额度刷新信封缺少 token".to_string())?;
    let issuer = str_field(envelope, "issuer")
        .ok_or_else(|| "DSH 额度刷新信封缺少 issuer".to_string())?;
    if issuer.trim_end_matches('/') != PLATFORM_ORIGIN {
        return Err("DSH 凭据的 issuer 与官方平台不一致，请重新登录".to_string());
    }
    let response = transport.send(&wallet_request(&token))?;
    if !response.is_success() {
        return Err(format!("DSH 额度刷新失败: HTTP {}", response.status));
    }
    Ok(parse_wallet(&response.body))
}

// ─────────────────────────── 离线单测 ───────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::auth_center::http::{FakeTransport, HttpResponse};
    use serde_json::json;

    #[test]
    fn auth_init_request_shape_and_meta() {
        let _lock = super::super::env_test_lock();
        let dir = tempfile::tempdir().expect("tmp");
        let _home = crate::modules::config::HomeOverrideGuard::set(dir.path());
        assert_eq!(home_dir(), dir.path().join(".dsh"));

        let (request, meta) = auth_init_request().expect("auth init");
        assert_eq!(request.url, format!("{PLATFORM_ORIGIN}/auth-api/v0/dsh/auth_init"));
        let body = request.json_body.as_ref().expect("json body");
        assert_eq!(body["code_challenge_method"], "S256");
        assert_eq!(body["redirect_uri"], FIXED_REDIRECT_URI);
        assert_eq!(body["login_source"], "web");
        assert!(!body["code_challenge"].as_str().unwrap().is_empty());
        assert!(!body["state"].as_str().unwrap().is_empty());

        assert_eq!(meta["redirectUri"], FIXED_REDIRECT_URI);
        assert!(!meta["verifier"].as_str().unwrap().is_empty());
        assert!(!meta["deviceId"].as_str().unwrap().is_empty());
        // 设备 id 是合法 UUID，且已落进隔离临时目录的凭据文档。
        let device_id = meta["deviceId"].as_str().unwrap();
        assert!(uuid::Uuid::parse_str(device_id).is_ok());
        let saved = load_document(&credentials_path()).expect("saved");
        assert_eq!(saved["records"][DEVICE_RECORD]["payload"]["id"], device_id);

        // 重复发起：沿用既有设备 id，不新建。
        let (_, meta2) = auth_init_request().expect("auth init 2");
        assert_eq!(meta2["deviceId"], meta["deviceId"]);
    }

    #[test]
    fn parse_auth_init_accepts_official_url_and_rejects_others() {
        let ok = parse_auth_init(&json!({
            "code": 0,
            "data": { "biz_data": {
                "authorize_url": "https://platform.deepseek.com/dsh/authorize?state=abc",
                "authorize_id": "auth-1",
                "expires_in": 600
            } }
        }))
        .expect("parse");
        assert_eq!(ok.authorize_id, "auth-1");
        assert_eq!(ok.expires_in, 600);

        assert!(parse_auth_init(&json!({
            "data": { "biz_data": {
                "authorize_url": "https://evil.example.com/dsh/authorize",
                "authorize_id": "x"
            } }
        }))
        .is_err());
        assert!(parse_auth_init(&json!({
            "data": { "biz_data": {
                "authorize_url": "https://platform.deepseek.com/other",
                "authorize_id": "x"
            } }
        }))
        .is_err());
        assert!(parse_auth_init(&json!({
            "authorize_url": "https://platform.deepseek.com/dsh/authorize",
            "authorize_id": "auth-2"
        }))
        .is_ok());
    }

    #[test]
    fn exchange_request_and_parse() {
        let meta = json!({
            "state": "st",
            "verifier": "verifier-1",
            "redirectUri": FIXED_REDIRECT_URI,
            "deviceId": "device-123"
        });
        let req = exchange_request("code-9", &meta);
        assert_eq!(req.url, format!("{PLATFORM_ORIGIN}/auth-api/v0/dsh/auth_exchange"));
        let body = req.json_body.as_ref().expect("json body");
        assert_eq!(body["code"], "code-9");
        assert_eq!(body["code_verifier"], "verifier-1");
        assert_eq!(body["device_id"], "device-123");
        assert!(!body["device_model"].as_str().unwrap().is_empty());
        assert!(!body["os_version"].as_str().unwrap().is_empty());

        let token = parse_exchange(&json!({
            "code": 0,
            "data": { "biz_data": { "token": "dshtoken_ABC123" } }
        }))
        .expect("token");
        assert_eq!(token, "dshtoken_ABC123");
        assert!(parse_exchange(&json!({ "data": { "biz_data": { "token": "" } } })).is_err());
        // 含非 ASCII / 控制字符的令牌拒绝。
        assert!(parse_exchange(&json!({ "token": "bad\x00token" })).is_err());
    }

    #[test]
    fn parse_profile_maps_name_and_id() {
        let identity = parse_profile(&json!({
            "code": 0,
            "data": { "biz_data": {
                "id": "u-100",
                "id_profile": { "name": "DeepSeek 用户" },
                "mobile": "138****0000"
            } }
        }));
        assert_eq!(identity.login.as_deref(), Some("DeepSeek 用户"));
        assert_eq!(identity.org.as_deref(), Some("u-100"));

        let fallback = parse_profile(&json!({ "email": "u@example.com", "id": "u-2" }));
        assert_eq!(fallback.login.as_deref(), Some("u@example.com"));
    }

    #[test]
    fn parse_wallet_sums_normal_and_bonus() {
        let wallet = parse_wallet(&json!({
            "code": 0,
            "data": { "biz_data": {
                "normal_wallets": [
                    { "currency": "CNY", "balance": "120.5" },
                    { "currency": "CNY", "balance": 30 }
                ],
                "bonus_wallets": [ { "currency": "CNY", "balance": "19.5" } ]
            } }
        }));
        assert_eq!(wallet.source.as_deref(), Some("dsh"));
        assert_eq!(wallet.balance, Some(170.0));
        let credits = wallet.credits.expect("credits");
        assert_eq!(credits.balance, Some(170.0));
        assert_eq!(credits.remaining, Some(170.0));
    }

    #[test]
    fn collect_native_fixture_and_missing() {
        let _lock = super::super::env_test_lock();
        let dir = tempfile::tempdir().expect("tmp");
        let _home = crate::modules::config::HomeOverrideGuard::set(dir.path());
        assert_eq!(credentials_path(), dir.path().join(".dsh/.credentials.yaml"));

        // 无凭据文件 → Ok(None)，且不创建文件。
        assert!(collect_native().expect("collect").is_none());
        assert!(!credentials_path().exists());

        let yaml = format!(
            "version: 1\nrefs: {{}}\nrecords:\n  {ACCOUNT_RECORD}:\n    kind: grant\n    payload:\n      version: 1\n      token: dsh-native-token\n      issuer: {PLATFORM_ORIGIN}\n"
        );
        if let Some(parent) = credentials_path().parent() {
            std::fs::create_dir_all(parent).expect("mkdir dsh home");
        }
        std::fs::write(credentials_path(), yaml).expect("write fixture");

        let account = collect_native().expect("collect").expect("some");
        assert_eq!(account.credential, "dsh-native-token");
        assert_eq!(account.secret_kind, "dsh-grant");
        assert_eq!(account.credential_kind, "oauth");
        assert_eq!(account.native_slot, Some("file-set"));
        assert!(account.in_use);
        assert_eq!(account.refresh_credential, None);
        assert_eq!(account.envelope["token"], "dsh-native-token");
        assert_eq!(account.envelope["issuer"], PLATFORM_ORIGIN);
    }

    #[test]
    fn switch_native_is_rejected() {
        match switch_native("ignored", &json!({ "token": "x" })) {
            Err(message) => assert!(message.contains("单账号")),
            Ok(_) => panic!("switch_native 应返回 Err"),
        }
    }

    #[test]
    fn quota_refresh_succeeds_and_errors_on_bad_issuer_or_failure() {
        let ok = FakeTransport::new(vec![Ok(HttpResponse {
            status: 200,
            body: json!({
                "code": 0,
                "data": { "biz_data": {
                    "normal_wallets": [ { "currency": "CNY", "balance": "50" } ],
                    "bonus_wallets": [ { "currency": "CNY", "balance": "10" } ]
                } }
            }),
            ..Default::default()
        })]);
        let quota = quota_refresh(
            &ok,
            &json!({ "token": "dsh-token", "issuer": PLATFORM_ORIGIN }),
        )
        .expect("quota");
        assert_eq!(quota.balance, Some(60.0));
        let reqs = ok.take_requests();
        assert_eq!(reqs.len(), 1);
        assert!(reqs[0].url.ends_with("/api/v0/users/get_user_summary"));
        assert!(reqs[0].headers.iter().any(|(k, v)| k == "x-dsh-auth-token" && v == "dsh-token"));

        // issuer 不匹配 → Err（不发请求）。
        let bad_issuer = FakeTransport::new(vec![]);
        assert!(quota_refresh(
            &bad_issuer,
            &json!({ "token": "t", "issuer": "https://evil.example.com" })
        )
        .is_err());

        // 平台 500 → Err。
        let failed = FakeTransport::new(vec![Ok(HttpResponse {
            status: 500,
            body: json!({ "raw": "oops" }),
            ..Default::default()
        })]);
        assert!(quota_refresh(
            &failed,
            &json!({ "token": "t", "issuer": PLATFORM_ORIGIN })
        )
        .is_err());
    }
}
