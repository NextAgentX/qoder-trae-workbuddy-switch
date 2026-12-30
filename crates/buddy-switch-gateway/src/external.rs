//! 独立第三方消费账号网关（豆包、Loomy、小浣熊）。
//!
//! 每个 provider 使用自己的 listener、API key 与凭据池，不接入 WorkBuddy/Trae/Qoder
//! 账号池。服务只监听本机回环地址；上游域名固定在代码中，避免凭据转发到用户指定地址。

use crate::protocol::codex_continuation::{self, Mode, Retry};
use axum::{
    body::Body,
    extract::{Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use buddy_switch_core::modules::{config, external_credits, runtime_log};
use futures_util::StreamExt;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use tokio::{net::TcpListener, sync::oneshot};

const LOOMY_CHAT: &str = "https://loomyad.xunfei.cn/api/v1/chat/completions";
const LOOMY_VERSION: &str = "0.9.38";
const RACCOON_CHAT: &str = "https://xiaohuanxiong.com/api/web/llm/v2/chat/completions";
const TIMEOUT: Duration = Duration::from_secs(180);

// ── 小浣熊桌面客户端身份（issue #348，上游风控 200109）─────────────────────
//
// 小浣熊 token 由桌面端授权页签发（`login_source=desktop`，IAM 签发），请求必须
// 呈现**桌面客户端**身份。此前照搬浏览器端逆向的一套（Chrome UA、
// `x-client-device-id`、`Origin`/`Referer`）配在桌面签发的会话上自相矛盾，
// 上游按「非官方客户端」定性，触发 200109「检测到异常调用行为」。身份头对齐
// 官方 办公小浣熊客户端 逆向结果（参考 Agent2Providers
// `providers/raccoon/client_identity.rs` / `conversation.rs`）。
/// 官方桌面客户端版本（跟随官方客户端；上游升级后需同步更新）。
const RACCOON_CLIENT_VERSION: &str = "v1.2.9";
/// 桌面端内嵌 OpenAI Python SDK 版本（UA 与 `X-Stainless-Package-Version` 同源）。
const RACCOON_SDK_VERSION: &str = "2.8.0";
const RACCOON_PYTHON_VERSION: &str = "3.12.13";
const RACCOON_CLIENT_NAME: &str = "@raccoon/office-desktop";

// 豆包桌面端（DoubaoWork）客户端标识，对齐 147.0.7727.149 / 前端包 3.45.5 /
// 应用 2.36.15 的取证结果（与参考实现 Doubao2API 的常量一致）。
const DOUBAO_APP_ID: &str = "1044603";
const DOUBAO_PC_VERSION: &str = "2.36.15";
const DOUBAO_RUNTIME_VERSION: &str = "3.45.5";
const DOUBAO_CHROMIUM: &str = "147.0.7727.149";
const DOUBAO_CHANNEL: &str = "win";
const DOUBAO_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/147.0.7727.149 Safari/537.36 SamanthaDoubaoWork/2.36.15";
const DOUBAO_ACCEPT_LANGUAGE: &str = "zh-CN,zh;q=0.9";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Doubao,
    Loomy,
    Raccoon,
    /// MiniMax Code 网页版通道（feat/minimax-web）：上游凭据读 checkin-all secrets，
    /// 不走第三方粘贴 Key 的账号库（见 [`Runtime::start`] 的就绪分支）。
    Minimax,
}

impl Provider {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "doubao" => Ok(Self::Doubao),
            "loomy" => Ok(Self::Loomy),
            "raccoon" => Ok(Self::Raccoon),
            "minimax" => Ok(Self::Minimax),
            _ => Err("不支持的第三方网关".into()),
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Doubao => "doubao",
            Self::Loomy => "loomy",
            Self::Raccoon => "raccoon",
            Self::Minimax => "minimax",
        }
    }
    pub fn port(self) -> u16 {
        match self {
            Self::Doubao => 57896,
            Self::Loomy => 57897,
            Self::Raccoon => 57898,
            Self::Minimax => 57899,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AccountPolicy {
    #[default]
    RoundRobin,
    SessionSwitch,
}

impl AccountPolicy {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "round_robin" => Ok(Self::RoundRobin),
            "session_switch" => Ok(Self::SessionSwitch),
            _ => Err("不支持的账号调用机制".into()),
        }
    }
    fn key(self) -> &'static str {
        match self {
            Self::RoundRobin => "round_robin",
            Self::SessionSwitch => "session_switch",
        }
    }
}

#[derive(Default)]
struct RaccoonSessionBindings {
    entries: std::collections::HashMap<String, (String, u64)>,
    clock: u64,
}

impl RaccoonSessionBindings {
    fn get(&mut self, key: &str) -> Option<String> {
        self.clock += 1;
        let now = self.clock;
        let entry = self.entries.get_mut(key)?;
        entry.1 = now;
        Some(entry.0.clone())
    }

    fn bind(&mut self, key: String, account_id: String) {
        self.clock += 1;
        if !self.entries.contains_key(&key) && self.entries.len() >= 1024 {
            if let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(key, _)| key.clone())
            {
                self.entries.remove(&oldest);
            }
        }
        self.entries.insert(key, (account_id, self.clock));
    }
}

/// 内存账号冷却参数（仅作用于进程内，不写 `state` 字段，避免污染持久状态机）。
///
/// - 429 限流：讯飞算力池繁忙在秒级波动，冷却 15s 起步指数退避、上限 120s，
///   不用持久 `rate_limited` 的 5 分钟（5 分钟会把小池子全部冷死导致 503）。
/// - 402 额度不足：与 429 不同，原地重试不会恢复；冷却 2 小时后再放回池子，
///   避免像「已领完今日额度的号」每个请求都被白试一次。
const RATE_LIMIT_COOLDOWN_BASE_MS: i64 = 15_000;
const RATE_LIMIT_COOLDOWN_MAX_MS: i64 = 120_000;
const QUOTA_EXHAUSTED_COOLDOWN_MS: i64 = 2 * 60 * 60 * 1000;
const FIVE_XX_COOLDOWN_MS: i64 = 10_000;
/// 换号循环整体软预算：超过后不再换号，把当前已有最佳错误返回给客户端。
const ROTATION_BUDGET: Duration = Duration::from_secs(25);
/// 单账号 429 后原地退避等待时间（测试可覆盖为 0）。
const RATE_LIMIT_RETRY_DELAY_MS: u64 = 800;
/// 429 时同账号原地重试次数（不含首次请求）。
const RATE_LIMIT_RETRY_PER_ACCOUNT: usize = 1;
/// 单次错误响应体最多缓冲多少字节用于选最佳错误（错误体通常只有几百字节）。
const MAX_ERROR_BODY_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy)]
struct CooldownEntry {
    until_ms: i64,
    strikes: u32,
}

fn lock_cooldowns(
    map: &Mutex<HashMap<String, CooldownEntry>>,
) -> std::sync::MutexGuard<'_, HashMap<String, CooldownEntry>> {
    map.lock().unwrap_or_else(|e| e.into_inner())
}

fn compute_cooldown_until(now_ms: i64, kind: RotationCooldownKind, strikes: u32) -> i64 {
    let duration_ms = match kind {
        RotationCooldownKind::RateLimit => {
            let shift = strikes.saturating_sub(1).min(4);
            RATE_LIMIT_COOLDOWN_BASE_MS
                .saturating_mul(1i64 << shift)
                .min(RATE_LIMIT_COOLDOWN_MAX_MS)
        }
        RotationCooldownKind::QuotaExhausted => QUOTA_EXHAUSTED_COOLDOWN_MS,
        RotationCooldownKind::ServerError => FIVE_XX_COOLDOWN_MS,
    };
    now_ms.saturating_add(duration_ms)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RotationCooldownKind {
    RateLimit,
    QuotaExhausted,
    ServerError,
}

fn apply_memory_cooldown(
    cooldowns: &Mutex<HashMap<String, CooldownEntry>>,
    account_id: &str,
    kind: RotationCooldownKind,
    now_ms: i64,
) -> i64 {
    let mut map = lock_cooldowns(cooldowns);
    let prev_strikes = map.get(account_id).map(|entry| entry.strikes).unwrap_or(0);
    let strikes = match kind {
        RotationCooldownKind::RateLimit => prev_strikes.saturating_add(1).max(1),
        _ => 1,
    };
    let until_ms = compute_cooldown_until(now_ms, kind, strikes);
    map.insert(account_id.to_string(), CooldownEntry { until_ms, strikes });
    until_ms
}

fn clear_memory_cooldown(cooldowns: &Mutex<HashMap<String, CooldownEntry>>, account_id: &str) {
    lock_cooldowns(cooldowns).remove(account_id);
}

#[derive(Clone)]
struct StateData {
    provider: Provider,
    api_key: Arc<String>,
    client: reqwest::Client,
    cursor: Arc<AtomicUsize>,
    account_policy: Arc<std::sync::RwLock<AccountPolicy>>,
    session_bindings: Arc<Mutex<RaccoonSessionBindings>>,
    cooldowns: Arc<Mutex<HashMap<String, CooldownEntry>>>,
    /// 仅测试覆盖上游 chat URL；生产恒为 `None`（上游域名仍固定）。
    chat_url_override: Option<String>,
}

fn account_policy_path() -> PathBuf {
    config::store_dir().join("external_gateway_raccoon_policy.json")
}

pub fn account_policy(provider: Provider) -> Result<Value, String> {
    if provider != Provider::Raccoon {
        return Err("仅小浣熊网关支持账号调用机制配置".into());
    }
    let stored = std::fs::read_to_string(account_policy_path())
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| {
            value
                .get("accountPolicy")
                .and_then(Value::as_str)
                .map(str::to_string)
        });
    let policy = stored
        .as_deref()
        .map(AccountPolicy::parse)
        .transpose()?
        .unwrap_or_default();
    Ok(json!({"provider":provider.key(),"accountPolicy":policy.key()}))
}

pub fn set_account_policy(provider: Provider, value: &str) -> Result<Value, String> {
    if provider != Provider::Raccoon {
        return Err("仅小浣熊网关支持账号调用机制配置".into());
    }
    let policy = AccountPolicy::parse(value)?;
    config::ensure_private_dir(&config::store_dir()).map_err(|e| e.to_string())?;
    let content = serde_json::to_string_pretty(&json!({"accountPolicy":policy.key()}))
        .map_err(|e| e.to_string())?;
    config::atomic_write(&account_policy_path(), &content).map_err(|e| e.to_string())?;
    if let Some(state) = RACCOON_STATE.get() {
        *state.account_policy.write().unwrap() = policy;
    }
    account_policy(provider)
}

static RACCOON_STATE: OnceLock<StateData> = OnceLock::new();

fn key_path(provider: Provider) -> PathBuf {
    config::store_dir().join(format!("external_gateway_{}.key", provider.key()))
}

/// Return an existing local key or create one with private directory permissions.
pub fn api_key(provider: Provider) -> Result<String, String> {
    let path = key_path(provider);
    if let Ok(key) = std::fs::read_to_string(&path) {
        let key = key.trim();
        if key.starts_with("sk-ext-") {
            return Ok(key.to_string());
        }
    }
    config::ensure_private_dir(&config::store_dir())
        .map_err(|e| format!("创建网关配置目录失败：{e}"))?;
    let key = format!(
        "sk-ext-{}-{}",
        provider.key(),
        uuid::Uuid::new_v4().simple()
    );
    config::atomic_write(&path, &key).map_err(|e| format!("保存网关 API Key 失败：{e}"))?;
    Ok(key)
}

/// 生成并落盘一把新的本地 Key（旧 Key 立即失效）。
///
/// 只写文件，不自动重启监听；运行中的网关由 [`Runtime::rotate_key`] 负责重启。
pub fn rotate_api_key(provider: Provider) -> Result<String, String> {
    config::ensure_private_dir(&config::store_dir())
        .map_err(|e| format!("创建网关配置目录失败：{e}"))?;
    let key = format!(
        "sk-ext-{}-{}",
        provider.key(),
        uuid::Uuid::new_v4().simple()
    );
    config::atomic_write(&key_path(provider), &key)
        .map_err(|e| format!("保存网关 API Key 失败：{e}"))?;
    Ok(key)
}

/// 小浣熊桌面客户端身份头（聊天转发使用；目录等只读接口只带 Authorization）。
///
/// 身份头不含本地网关标识，也不透传客户端（CodeBuddy）自身的 UA / Origin：
/// 上游只认桌面客户端这一套指纹，混入浏览器或网关标识会被定性为非官方客户端。
fn raccoon_desktop_headers(token: &str) -> Vec<(String, String)> {
    let token = token.strip_prefix("Bearer ").unwrap_or(token).trim();
    let desktop_os = match std::env::consts::OS {
        "windows" => "windows",
        "macos" => "macos",
        "linux" => "linux",
        _ => "unknown",
    };
    let desktop_arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "x86" => "x86",
        "aarch64" => "arm64",
        "arm" => "arm",
        _ => "unknown",
    };
    let stainless_os = match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "MacOS",
        "linux" => "Linux",
        _ => "Unknown",
    };
    // Python 的 platform.machine() 在 Windows x64 上返回 AMD64。
    let stainless_arch = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "other:amd64",
        (_, "x86_64") => "x64",
        (_, "x86") => "x32",
        (_, "aarch64") => "arm64",
        (_, "arm") => "arm",
        _ => "unknown",
    };
    vec![
        ("Authorization".to_string(), format!("Bearer {token}")),
        (
            "User-Agent".to_string(),
            format!("AsyncOpenAI/Python {RACCOON_SDK_VERSION}"),
        ),
        ("X-Stainless-Lang".to_string(), "python".to_string()),
        (
            "X-Stainless-Package-Version".to_string(),
            RACCOON_SDK_VERSION.to_string(),
        ),
        ("X-Stainless-OS".to_string(), stainless_os.to_string()),
        ("X-Stainless-Arch".to_string(), stainless_arch.to_string()),
        ("X-Stainless-Runtime".to_string(), "CPython".to_string()),
        (
            "X-Stainless-Runtime-Version".to_string(),
            RACCOON_PYTHON_VERSION.to_string(),
        ),
        ("X-Stainless-Async".to_string(), "async:asyncio".to_string()),
        ("X-Stainless-Retry-Count".to_string(), "0".to_string()),
        (
            "X-Stainless-Read-Timeout".to_string(),
            format!("{}.0", TIMEOUT.as_secs()),
        ),
        ("X-Client-Name".to_string(), RACCOON_CLIENT_NAME.to_string()),
        (
            "X-Client-Platform".to_string(),
            format!("desktop-{desktop_os}-{desktop_arch}"),
        ),
        (
            "X-Client-Version".to_string(),
            RACCOON_CLIENT_VERSION.to_string(),
        ),
        ("X-Client-Channel".to_string(), "official".to_string()),
    ]
}

/// 每轮对话必带的会话 / 轮次标识（官方桌面客户端行为）。
///
/// - `X-RACCOON-Session-ID`：同一段对话内稳定。按账号 + 首条用户消息的哈希派生，
///   同一账号同一对话多次请求保持一致；不同对话得到不同 session id。
/// - `X-RACCOON-Turn-ID`：每轮新生成，不复用历史轮次。
fn raccoon_conversation_headers(
    account: &external_credits::GatewayAccount,
    body: &Value,
) -> Vec<(String, String)> {
    let mut session = Sha256::new();
    session.update(account.id.as_bytes());
    let first_user = body
        .get("messages")
        .and_then(Value::as_array)
        .and_then(|messages| {
            messages
                .iter()
                .find(|message| message.get("role").and_then(Value::as_str) == Some("user"))
        });
    match first_user {
        Some(message) => session.update(message.to_string().as_bytes()),
        None => session.update(body.to_string().as_bytes()),
    }
    let session_id = raccoon_uuid(&session.finalize());
    let turn_id = uuid::Uuid::new_v4().to_string();
    vec![
        ("X-RACCOON-Session-ID".to_string(), session_id),
        ("X-RACCOON-Turn-ID".to_string(), turn_id),
    ]
}

/// 取 SHA-256 摘要前 16 字节构造标准 UUID 字符串（确定性会话标识用）。
fn raccoon_uuid(digest: impl AsRef<[u8]>) -> String {
    let bytes = digest.as_ref();
    let mut uuid_bytes = [0u8; 16];
    uuid_bytes.copy_from_slice(&bytes[..16]);
    uuid::Uuid::from_bytes(uuid_bytes).to_string()
}

pub async fn models_snapshot(provider: Provider) -> Result<Value, String> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|error| format!("创建本地网关客户端失败：{error}"))?;
    let url = format!("http://127.0.0.1:{}/v1/models", provider.port());
    let response = client
        .get(url)
        .bearer_auth(api_key(provider)?)
        .send()
        .await
        .map_err(|_| "该平台网关当前未运行".to_string())?;
    if !response.status().is_success() {
        return Err(format!("读取模型清单失败（HTTP {}）", response.status()));
    }
    response
        .json()
        .await
        .map_err(|_| "上游模型清单格式无效".to_string())
}

pub fn router(provider: Provider, key: String) -> Result<Router, String> {
    router_with_chat_url(provider, key, None)
}

fn router_with_chat_url(
    provider: Provider,
    key: String,
    chat_url_override: Option<String>,
) -> Result<Router, String> {
    if provider == Provider::Minimax {
        // MiniMax 通道是独立最小实现（上游网页版协议），不进豆包家族的通用面。
        return Ok(crate::minimax::router(key));
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| format!("创建代理客户端失败：{e}"))?;
    let state = StateData {
        provider,
        api_key: Arc::new(key),
        client,
        cursor: Arc::new(AtomicUsize::new(0)),
        account_policy: Arc::new(std::sync::RwLock::new(AccountPolicy::RoundRobin)),
        session_bindings: Arc::new(Mutex::new(RaccoonSessionBindings::default())),
        cooldowns: Arc::new(Mutex::new(HashMap::new())),
        chat_url_override,
    };
    let initial_policy = account_policy(provider)
        .ok()
        .and_then(|value| {
            value
                .get("accountPolicy")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .map(|value| AccountPolicy::parse(&value))
        .transpose()?
        .unwrap_or_default();
    *state.account_policy.write().unwrap() = initial_policy;
    if provider == Provider::Raccoon {
        let _ = RACCOON_STATE.set(state.clone());
    }
    Ok(Router::new()
        .route("/health", get(|| async { Json(json!({"ok": true})) }))
        .route("/v1/models", get(models))
        .route("/v1/chat/completions", post(chat))
        .route("/v1/messages", post(chat))
        .route("/v1/responses", post(chat))
        .route("/v1/images/generations", post(generate_images))
        .route("/v1/audio/generations", post(generate_music))
        .route("/v1/video/generations", post(generate_videos))
        .route("/v1/usage", get(request_usage))
        .route("/v1/probe/chat", post(probe_chat))
        .layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024))
        .with_state(state))
}

async fn models(State(state): State<StateData>, headers: HeaderMap) -> Response {
    if !authorized(&state, &headers) {
        return auth_error();
    }
    let accounts = match external_credits::gateway_accounts(state.provider.key()) {
        Ok(accounts) => accounts,
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error":{"message":error,"type":"server_error"}})),
            )
                .into_response()
        }
    };
    let Some(account) = accounts.first() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error":{"message":"当前平台没有已添加的账号凭据","type":"server_error"}})),
        )
            .into_response();
    };
    if state.provider == Provider::Loomy {
        let response = state
            .client
            .get("https://loomyad.xunfei.cn/api/v1/models")
            .header(
                header::AUTHORIZATION,
                format!("Bearer {}", account.credential),
            )
            .header("token", &account.credential)
            .header("traceparent", new_traceparent())
            .header("loomy-version", LOOMY_VERSION)
            .send()
            .await;
        return match response {
            Ok(response) if response.status().is_success() => {
                let status = StatusCode::from_u16(response.status().as_u16())
                    .unwrap_or(StatusCode::BAD_GATEWAY);
                let content_type = response
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .cloned()
                    .unwrap_or(HeaderValue::from_static("application/json"));
                let stream = response
                    .bytes_stream()
                    .map(|chunk| chunk.map_err(std::io::Error::other));
                let mut result = Response::new(Body::from_stream(stream));
                *result.status_mut() = status;
                result
                    .headers_mut()
                    .insert(header::CONTENT_TYPE, content_type);
                result
            }
            _ => upstream_error(),
        };
    }
    if state.provider == Provider::Raccoon {
        let token = account
            .credential
            .strip_prefix("Bearer ")
            .unwrap_or(&account.credential);
        let response = state
            .client
            .get("https://xiaohuanxiong.com/api/web/llm/v2/model_catalog")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::ACCEPT, "application/json")
            .send()
            .await;
        if let Ok(response) = response {
            if let Ok(body) = response.json::<Value>().await {
                let mut ids = Vec::new();
                collect_raccoon_models(&body, &mut ids);
                ids.sort();
                ids.dedup();
                if !ids.is_empty() {
                    return Json(json!({"object":"list","data":ids.iter().map(|id| json!({"id":id,"object":"model","owned_by":"raccoon"})).collect::<Vec<_>>()})).into_response();
                }
            }
        }
        return upstream_error();
    }
    // Doubao2API exposes its model list from the local desktop Preferences cache;
    // the credit-only account credential does not include that client-side cache.
    let ids = [
        "auto",
        "doubao-2.1-lite",
        "doubao-2.1-pro",
        "deepseek-v4-flash",
        "kimi-k3.1-pro",
        "kimi-k3.1-pro-fast",
        "kimi-k3",
        "glm-5.3",
        "glm-5.3-flash",
        "deepseek-v4-pro",
        "doubao",
        "doubao-think",
        "doubao-expert",
        "doubao-image",
        "doubao-music",
        "doubao-video",
    ];
    Json(json!({"object":"list","data":ids.iter().map(|id| json!({"id":id,"object":"model","owned_by":"doubao"})).collect::<Vec<_>>()})).into_response()
}

async fn generate_images(
    State(state): State<StateData>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Response {
    if !authorized(&state, &headers) {
        return auth_error();
    }
    if state.provider != Provider::Doubao {
        return unsupported("当前平台未提供图像生成接口");
    }
    let prompt = payload
        .get("prompt")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if prompt.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":{"message":"prompt is required","type":"invalid_request_error"}})),
        )
            .into_response();
    }
    let model = payload
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("doubao-image");
    if model != "doubao-image" {
        return (StatusCode::BAD_REQUEST, Json(json!({"error":{"message":"图像生成仅支持 doubao-image","type":"invalid_request_error"}}))).into_response();
    }
    if payload
        .get("n")
        .and_then(Value::as_u64)
        .is_some_and(|n| n != 1)
    {
        return unsupported("豆包图像生成当前每次仅支持生成一张图片");
    }
    let ratio = payload
        .get("ratio")
        .and_then(Value::as_str)
        .or_else(|| {
            payload
                .get("size")
                .and_then(Value::as_str)
                .map(|size| match size {
                    "1792x1024" => "16:9",
                    "1024x1792" => "9:16",
                    "1024x768" => "4:3",
                    "768x1024" => "3:4",
                    _ => "1:1",
                })
        })
        .unwrap_or("1:1");
    if !matches!(ratio, "1:1" | "16:9" | "9:16" | "4:3" | "3:4") {
        return (StatusCode::BAD_REQUEST, Json(json!({"error":{"message":"ratio must be 1:1, 16:9, 9:16, 4:3, or 3:4","type":"invalid_request_error"}}))).into_response();
    }
    let accounts = match external_credits::gateway_accounts(state.provider.key()) {
        Ok(accounts) => accounts,
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error":{"message":error,"type":"server_error"}})),
            )
                .into_response()
        }
    };
    let Some(account) = accounts.first() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error":{"message":"当前平台没有已添加的账号凭据","type":"server_error"}})),
        )
            .into_response();
    };
    match doubao_generate_image(&state, &account.credential, prompt, ratio).await {
        Ok(images) if !images.is_empty() => {
            save_usage_record(
                Provider::Doubao,
                Protocol::OpenAi,
                "doubao-image",
                StatusCode::OK,
                None,
                None,
                None,
            );
            Json(json!({
                "created": chrono::Utc::now().timestamp(),
                "data": images.iter().map(|image| json!({"url":image["url"]})).collect::<Vec<_>>()
            }))
            .into_response()
        }
        Ok(_) | Err(_) => {
            save_usage_record(
                Provider::Doubao,
                Protocol::OpenAi,
                "doubao-image",
                StatusCode::BAD_GATEWAY,
                None,
                None,
                Some("media_generation_failed"),
            );
            upstream_error()
        }
    }
}

async fn doubao_generate_image(
    state: &StateData,
    cookie: &str,
    prompt: &str,
    ratio: &str,
) -> Result<Vec<Value>, String> {
    let csrf = refresh_doubao_csrf(&state.client, cookie).await;
    let message = json!({
        "content": serde_json::to_string(&json!({"text":prompt,"ratio":ratio})).map_err(|_| "invalid prompt")?,
        "content_type":2009, "attachments":[], "references":[],
        "skill":{"skill_type":3,"skill_type_no_default":3,"skill_id":"3","skill_id_no_default":"3"}
    });
    let body = json!({
        "messages":[message],
        "completion_option":{
            "is_regen":false,"with_suggest":true,"need_create_conversation":true,"launch_stage":1,
            "is_replace":false,"is_delete":false,"is_ai_playground":false,"memory_type":2,
            "message_from":0,"use_deep_think":false,"use_auto_cot":false,"resend_for_regen":false,
            "enable_commerce_credit":false,"action_bar_skill_id":3
        },
        "evaluate_option":{"web_ab_params":""},
        "local_conversation_id":uuid::Uuid::new_v4().to_string(),
        "local_message_id":uuid::Uuid::new_v4().to_string()
    });
    let device = DoubaoDevice::from_cookie(cookie);
    let mut request = state
        .client
        .post(doubao_url(
            "/samantha/chat/completion",
            &device,
            true,
            true,
        )?)
        .header(header::COOKIE, cookie)
        .header(header::ACCEPT, "text/event-stream")
        .header(header::ORIGIN, "https://www.doubao.com")
        .header(header::REFERER, "https://www.doubao.com/chat/")
        .header(header::USER_AGENT, DOUBAO_UA)
        .header("agw-js-conv", "str")
        .json(&body);
    if let Some(csrf) = csrf {
        request = request.header("x-tt-passport-csrf-token", csrf);
    }
    let response = request.send().await.map_err(|_| "图像生成请求失败")?;
    if !response.status().is_success() {
        return Err("豆包图像生成服务拒绝请求".into());
    }
    let raw = response.text().await.map_err(|_| "图像生成响应读取失败")?;
    let mut images = Vec::new();
    for event in raw.replace("\r\n", "\n").split("\n\n") {
        let Some(data) = event.lines().find_map(|line| line.strip_prefix("data:")) else {
            continue;
        };
        let Ok(envelope) = serde_json::from_str::<Value>(data.trim()) else {
            continue;
        };
        if envelope.get("event_type").and_then(Value::as_i64) == Some(2005) {
            return Err("豆包图像生成失败".into());
        }
        if envelope.get("event_type").and_then(Value::as_i64) != Some(2001) {
            continue;
        }
        let event_data = envelope.get("event_data").cloned().unwrap_or(Value::Null);
        let event_data = if let Some(text) = event_data.as_str() {
            serde_json::from_str::<Value>(text).unwrap_or(Value::Null)
        } else {
            event_data
        };
        let message = event_data.get("message").cloned().unwrap_or(Value::Null);
        if message.get("content_type").and_then(Value::as_i64) != Some(2010) {
            continue;
        }
        let content = message.get("content").cloned().unwrap_or(Value::Null);
        let content = if let Some(text) = content.as_str() {
            serde_json::from_str::<Value>(text).unwrap_or(Value::Null)
        } else {
            content
        };
        let Some(rows) = content.get("data").and_then(Value::as_array) else {
            continue;
        };
        for row in rows {
            let url = row
                .pointer("/image_ori/url")
                .and_then(Value::as_str)
                .or_else(|| row.pointer("/image_raw/url").and_then(Value::as_str));
            if let Some(url) = url.filter(|url| url.starts_with("https://")) {
                images.push(json!({"url":url}));
            }
        }
    }
    Ok(images)
}

async fn generate_music(
    State(state): State<StateData>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Response {
    if !authorized(&state, &headers) {
        return auth_error();
    }
    if state.provider != Provider::Doubao {
        return unsupported("当前平台未提供音频生成接口");
    }
    let Some(prompt) = payload
        .get("prompt")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":{"message":"prompt is required","type":"invalid_request_error"}})),
        )
            .into_response();
    };
    let accounts = match external_credits::gateway_accounts(state.provider.key()) {
        Ok(accounts) => accounts,
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error":{"message":error,"type":"server_error"}})),
            )
                .into_response()
        }
    };
    let Some(account) = accounts.first() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error":{"message":"当前平台没有已添加的账号凭据","type":"server_error"}})),
        )
            .into_response();
    };
    match doubao_generate_music(&state, &account.credential, prompt, &payload).await {
        Ok(tracks) if !tracks.is_empty() => {
            save_usage_record(
                Provider::Doubao,
                Protocol::OpenAi,
                "doubao-music",
                StatusCode::OK,
                None,
                None,
                None,
            );
            Json(json!({"created":chrono::Utc::now().timestamp(),"data":tracks})).into_response()
        }
        _ => {
            save_usage_record(
                Provider::Doubao,
                Protocol::OpenAi,
                "doubao-music",
                StatusCode::BAD_GATEWAY,
                None,
                None,
                Some("media_generation_failed"),
            );
            upstream_error()
        }
    }
}

async fn generate_videos(
    State(state): State<StateData>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Response {
    if !authorized(&state, &headers) {
        return auth_error();
    }
    if state.provider != Provider::Doubao {
        return unsupported("当前平台未提供视频生成接口");
    }
    let Some(prompt) = payload
        .get("prompt")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":{"message":"prompt is required","type":"invalid_request_error"}})),
        )
            .into_response();
    };
    let ratio = payload
        .get("ratio")
        .and_then(Value::as_str)
        .or_else(|| {
            payload
                .get("size")
                .and_then(Value::as_str)
                .map(|size| match size {
                    "1792x1024" => "16:9",
                    "1024x1792" => "9:16",
                    "1024x768" => "4:3",
                    "768x1024" => "3:4",
                    _ => "1:1",
                })
        })
        .unwrap_or("16:9");
    if !matches!(ratio, "1:1" | "16:9" | "9:16" | "4:3" | "3:4") {
        return (StatusCode::BAD_REQUEST, Json(json!({"error":{"message":"ratio must be 1:1, 16:9, 9:16, 4:3, or 3:4","type":"invalid_request_error"}}))).into_response();
    }
    let accounts = match external_credits::gateway_accounts(state.provider.key()) {
        Ok(accounts) => accounts,
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error":{"message":error,"type":"server_error"}})),
            )
                .into_response()
        }
    };
    let Some(account) = accounts.first() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error":{"message":"当前平台没有已添加的账号凭据","type":"server_error"}})),
        )
            .into_response();
    };
    match doubao_generate_video(&state, &account.credential, prompt, ratio).await {
        Ok(videos) if !videos.is_empty() => {
            save_usage_record(
                Provider::Doubao,
                Protocol::OpenAi,
                "doubao-video",
                StatusCode::OK,
                None,
                None,
                None,
            );
            Json(json!({"created":chrono::Utc::now().timestamp(),"data":videos})).into_response()
        }
        _ => {
            save_usage_record(
                Provider::Doubao,
                Protocol::OpenAi,
                "doubao-video",
                StatusCode::BAD_GATEWAY,
                None,
                None,
                Some("media_generation_failed"),
            );
            upstream_error()
        }
    }
}

fn doubao_sse_events(raw: &str) -> std::vec::IntoIter<Value> {
    raw.replace("\r\n", "\n")
        .split("\n\n")
        .filter_map(|event| {
            event
                .lines()
                .find_map(|line| line.strip_prefix("data:"))
                .and_then(|data| serde_json::from_str(data.trim()).ok())
        })
        .collect::<Vec<_>>()
        .into_iter()
}

fn doubao_event_data(event: &Value) -> Value {
    let value = event.get("event_data").cloned().unwrap_or(Value::Null);
    value
        .as_str()
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or(value)
}

async fn submit_doubao_media(
    state: &StateData,
    cookie: &str,
    content_type: i64,
    skill_id: i64,
    content: Value,
) -> Result<String, String> {
    let csrf = refresh_doubao_csrf(&state.client, cookie).await;
    let message = json!({"content":serde_json::to_string(&content).map_err(|_| "生成参数无效")?,"content_type":content_type,"attachments":[],"references":[],"skill":{"skill_type":skill_id,"skill_type_no_default":skill_id,"skill_id":skill_id.to_string(),"skill_id_no_default":skill_id.to_string()}});
    let body = json!({"messages":[message],"completion_option":{"is_regen":false,"with_suggest":true,"need_create_conversation":true,"launch_stage":1,"is_replace":false,"is_delete":false,"is_ai_playground":false,"memory_type":2,"message_from":0,"use_deep_think":false,"use_auto_cot":false,"resend_for_regen":false,"enable_commerce_credit":false,"action_bar_skill_id":skill_id},"evaluate_option":{"web_ab_params":""},"local_conversation_id":uuid::Uuid::new_v4().to_string(),"local_message_id":uuid::Uuid::new_v4().to_string()});
    let device = DoubaoDevice::from_cookie(cookie);
    let mut request = state
        .client
        .post(doubao_url(
            "/samantha/chat/completion",
            &device,
            true,
            true,
        )?)
        .header(header::COOKIE, cookie)
        .header(header::ACCEPT, "text/event-stream")
        .header(header::ORIGIN, "https://www.doubao.com")
        .header(header::REFERER, "https://www.doubao.com/chat/")
        .header(header::USER_AGENT, DOUBAO_UA)
        .header("agw-js-conv", "str")
        .json(&body);
    if let Some(csrf) = csrf {
        request = request.header("x-tt-passport-csrf-token", csrf);
    }
    let response = request.send().await.map_err(|_| "豆包媒体生成请求失败")?;
    if !response.status().is_success() {
        return Err("豆包媒体生成服务拒绝请求".into());
    }
    response
        .text()
        .await
        .map_err(|_| "豆包媒体生成响应读取失败".into())
}

async fn doubao_generate_music(
    state: &StateData,
    cookie: &str,
    prompt: &str,
    payload: &Value,
) -> Result<Vec<Value>, String> {
    let mut content = json!({"text":prompt});
    for name in [
        "lyric",
        "genre",
        "mood",
        "gender",
        "theme",
        "generation_type",
    ] {
        if let Some(value) = payload.get(name).and_then(Value::as_str) {
            content[name] = json!(value);
        }
    }
    let raw = submit_doubao_media(state, cookie, 2005, 9, content).await?;
    let mut final_content = None;
    for event in doubao_sse_events(&raw) {
        if event.get("event_type").and_then(Value::as_i64) == Some(2005) {
            return Err("豆包音乐生成失败".into());
        }
        if event.get("event_type").and_then(Value::as_i64) != Some(2001) {
            continue;
        }
        let data = doubao_event_data(&event);
        let message = data.get("message").cloned().unwrap_or(Value::Null);
        if !matches!(
            message.get("content_type").and_then(Value::as_i64),
            Some(2006 | 2004)
        ) {
            continue;
        }
        let value = message.get("content").cloned().unwrap_or(Value::Null);
        let parsed = value
            .as_str()
            .and_then(|text| serde_json::from_str(text).ok())
            .unwrap_or(value);
        if data
            .get("is_finish")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || final_content.is_none()
        {
            final_content = Some(parsed);
        }
    }
    let tasks = final_content
        .and_then(|v| v.get("tasks").cloned())
        .unwrap_or(Value::Null);
    let rows: Vec<Value> = match tasks {
        Value::Array(rows) => rows,
        Value::Object(map) => map.into_values().collect(),
        _ => Vec::new(),
    };
    Ok(rows.into_iter().filter_map(|task| {
        let vm = task.get("video_model").cloned().unwrap_or(Value::Null);
        let vm = vm.as_str().and_then(|text| serde_json::from_str::<Value>(text).ok()).unwrap_or(vm);
        let duration = vm.get("video_duration").cloned().unwrap_or(json!(0));
        let audio_url = vm.get("video_list").and_then(Value::as_object).and_then(|list| list.values().find_map(|entry| entry.get("main_url").and_then(Value::as_str).and_then(|encoded| BASE64.decode(encoded).ok()).and_then(|bytes| String::from_utf8(bytes).ok()))).unwrap_or_default();
        (!audio_url.is_empty()).then(|| json!({"audio_url":audio_url,"title":task.get("title"),"duration":duration,"lyrics":task.get("lyrics"),"cover_url":task.pointer("/cover/image_ori/url")}))
    }).collect())
}

async fn doubao_generate_video(
    state: &StateData,
    cookie: &str,
    prompt: &str,
    ratio: &str,
) -> Result<Vec<Value>, String> {
    let raw = submit_doubao_media(
        state,
        cookie,
        2020,
        17,
        json!({"text":prompt,"ratio":ratio}),
    )
    .await?;
    let task_id = doubao_sse_events(&raw).find_map(|event| {
        if event.get("event_type").and_then(Value::as_i64) != Some(2001) {
            return None;
        }
        doubao_event_data(&event)
            .pointer("/fin_reason/async_task/id")
            .and_then(Value::as_str)
            .map(str::to_string)
    });
    let raw = if let Some(task_id) = task_id {
        let device = DoubaoDevice::from_cookie(cookie);
        let url = doubao_url("/samantha/chat/async/stream", &device, true, true)?;
        let csrf = refresh_doubao_csrf(&state.client, cookie).await;
        let mut request = state
            .client
            .post(url)
            .header(header::COOKIE, cookie)
            .header(header::ACCEPT, "text/event-stream")
            .header(header::ORIGIN, "https://www.doubao.com")
            .header(header::REFERER, "https://www.doubao.com/chat/")
            .header(header::USER_AGENT, DOUBAO_UA)
            .json(&json!({"task_id":task_id,"event_id":0}));
        if let Some(csrf) = csrf {
            request = request.header("x-tt-passport-csrf-token", csrf);
        }
        let response = request
            .timeout(Duration::from_secs(300))
            .send()
            .await
            .map_err(|_| "豆包视频任务查询失败")?;
        if !response.status().is_success() {
            return Err("豆包视频任务查询被拒绝".into());
        }
        response
            .text()
            .await
            .map_err(|_| "豆包视频结果读取失败".to_string())?
    } else {
        raw
    };
    let mut videos = Vec::new();
    for event in doubao_sse_events(&raw) {
        if event.get("event_type").and_then(Value::as_i64) == Some(2005) {
            return Err("豆包视频生成失败".into());
        }
        if event.get("event_type").and_then(Value::as_i64) != Some(2001) {
            continue;
        }
        let data = doubao_event_data(&event);
        let message = data.get("message").cloned().unwrap_or(Value::Null);
        if message.get("content_type").and_then(Value::as_i64) != Some(2021) {
            continue;
        }
        let value = message.get("content").cloned().unwrap_or(Value::Null);
        let content = value
            .as_str()
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .unwrap_or(value);
        let rows = content
            .get("data")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_else(|| vec![content]);
        for item in rows {
            let vm = item.get("video_model").cloned().unwrap_or(Value::Null);
            let vm = vm
                .as_str()
                .and_then(|text| serde_json::from_str::<Value>(text).ok())
                .unwrap_or(vm);
            let video_url = item
                .get("video_url")
                .or_else(|| item.get("url"))
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| {
                    vm.get("video_list")
                        .and_then(Value::as_object)
                        .and_then(|list| {
                            list.values().find_map(|v| {
                                v.get("main_url")
                                    .and_then(Value::as_str)
                                    .and_then(|encoded| BASE64.decode(encoded).ok())
                                    .and_then(|bytes| String::from_utf8(bytes).ok())
                            })
                        })
                });
            if let Some(url) = video_url.filter(|url| url.starts_with("https://")) {
                videos.push(json!({"url":url,"cover_url":item.get("cover_url").or_else(|| item.pointer("/cover/url")),"width":item.get("width"),"height":item.get("height"),"duration":item.get("duration")}));
            }
        }
    }
    Ok(videos)
}

fn collect_raccoon_models(value: &Value, ids: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            let id = map
                .get("name")
                .or_else(|| map.get("model_name"))
                .or_else(|| map.get("id"))
                .and_then(Value::as_str);
            if let Some(id) = id.filter(|id| !id.trim().is_empty()) {
                ids.push(id.trim().to_string());
            }
            for child in map.values() {
                collect_raccoon_models(child, ids);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_raccoon_models(item, ids);
            }
        }
        _ => {}
    }
}

async fn chat(State(state): State<StateData>, headers: HeaderMap, request: Request) -> Response {
    if !authorized(&state, &headers) {
        return auth_error();
    }
    let endpoint = request.uri().path().to_string();
    let bytes =
        match axum::body::to_bytes(request.into_body(), 16 * 1024 * 1024).await {
            Ok(bytes) => bytes,
            Err(_) => return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error":{"message":"无法读取请求体","type":"invalid_request_error"}})),
            )
                .into_response(),
        };
    let payload: Value =
        match serde_json::from_slice(&bytes) {
            Ok(value) => value,
            Err(_) => return (
                StatusCode::BAD_REQUEST,
                Json(
                    json!({"error":{"message":"请求体必须是 JSON","type":"invalid_request_error"}}),
                ),
            )
                .into_response(),
        };
    let protocol = match endpoint.as_str() {
        "/v1/messages" => Protocol::Anthropic,
        "/v1/responses" => Protocol::Responses,
        _ => Protocol::OpenAi,
    };
    let client_stream = payload
        .get("stream")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let upstream_payload = match protocol {
        Protocol::OpenAi => payload.clone(),
        Protocol::Anthropic => {
            crate::protocol::anthropic::to_upstream_request_with_images(&payload)
        }
        Protocol::Responses => crate::protocol::responses::to_upstream_request(&payload),
    };
    let mut upstream_payload = upstream_payload;
    let codex = if state.provider == Provider::Raccoon && protocol == Protocol::Responses {
        codex_continuation::prepare(&headers, &payload, &mut upstream_payload)
    } else {
        Mode::Off
    };
    upstream_payload["stream"] = json!(true);
    upstream_payload["stream_options"] = json!({"include_usage": true});
    let model = payload
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if model.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":{"message":"model is required","type":"invalid_request_error"}})),
        )
            .into_response();
    }
    let accounts = match external_credits::gateway_accounts(state.provider.key()) {
        Ok(accounts) => accounts,
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error":{"message":error,"type":"server_error"}})),
            )
                .into_response()
        }
    };
    if accounts.is_empty() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error":{"message":"当前平台没有已添加的账号凭据","type":"server_error"}})),
        )
            .into_response();
    }
    // 统一网关转发时会带上该 Key 的账号白名单（逗号分隔的账号 id）；
    // 直接访问外部网关时没有这个头 ⇒ 不受限。
    const ACCOUNT_ALLOW_HEADER: &str = "x-buddy-account-allow";
    let allowed: Option<std::collections::HashSet<&str>> =
        headers.get(ACCOUNT_ALLOW_HEADER).map(|value| {
            // 头存在但无法解码 / 为空 ⇒ 空集合 ⇒ 下面按 `account_forbidden`
            // fail-closed，绝不因为「解析不出」退化成全池。
            value
                .to_str()
                .unwrap_or("")
                .split(',')
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .collect()
        });
    let accounts = accounts
        .into_iter()
        .filter(|account| {
            allowed
                .as_ref()
                .map_or(true, |ids| ids.contains(account.id.as_str()))
        })
        .collect::<Vec<_>>();
    if accounts.is_empty() {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({
                "error": {
                    "message": "该 API Key 的可访问账号里没有当前平台的可用账号（统一网关的账号白名单是硬约束，不会回退全池）",
                    "type": "account_forbidden"
                }
            })),
        )
            .into_response();
    }
    // 账号治理：停用 / 登录失效 / 待人工验证 / 持久限流冷却中的账号不参与选号。
    let now_ms = chrono::Utc::now().timestamp_millis();
    let total = accounts.len();
    let persistently_routable: Vec<_> = accounts
        .into_iter()
        .filter(|account| external_credits::gateway_account_routable(account, now_ms))
        .collect();
    if persistently_routable.is_empty() {
        let message = if state.provider == Provider::Doubao {
            "所有豆包账号当前都不可用（需重新登录或到官网完成人工验证）；\
             在「账号」里处理后可点「试跑验证」恢复"
        } else {
            "所有账号当前都不可用（已停用或登录失效）"
        };
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error":{"message":message,"type":"account_unavailable","total":total}})),
        )
            .into_response();
    }
    if state.provider == Provider::Doubao {
        let index = state.cursor.fetch_add(1, Ordering::Relaxed) % persistently_routable.len();
        let ordered_accounts = persistently_routable
            .iter()
            .cycle()
            .skip(index)
            .take(persistently_routable.len())
            .collect::<Vec<_>>();
        upstream_payload.as_object_mut().map(|object| {
            object.remove("stream_options");
        });
        if protocol != Protocol::OpenAi {
            // Doubao's private web endpoint is text-only and does not expose the
            // stable tool-call semantics required by Anthropic/Responses.
            if has_nonempty_tools(&upstream_payload) {
                return unsupported(
                    "豆包上游当前不支持工具调用，Anthropic/Responses 请求无法安全转换",
                );
            }
        }
        let mut last = upstream_error();
        for account in ordered_accounts {
            let response = doubao_chat(&state, account, upstream_payload.clone()).await;
            if response.status().is_success() || !retryable_status(response.status()) {
                /* ⚠️ OpenAI 协议也要走 `adapt_doubao_response`：上游被强制 `stream=true`，
                直接透传会让 `"stream": false` 的调用方收到 SSE 原文。
                适配器对 OpenAI 的非流式分支会把增量聚合成一个 `chat.completion` 对象。 */
                return adapt_doubao_response(response, protocol, &model, client_stream, &payload)
                    .await;
            }
            last = response;
        }
        return tap_axum_response(last, state.provider, protocol, &model);
    }

    // ── Loomy / 小浣熊：内存冷却过滤 + 原号退避重试 + 最佳错误优先 ──────────────
    // 池空兜底：内存冷却只代表「刚才不太好使」，一旦所有未持久拉黑账号都在冷却，
    // 仍放回可路由池去试，绝不因短冷却把请求掐成 503。
    let cooled: Vec<_> = persistently_routable
        .iter()
        .filter(|account| !is_in_memory_cooldown(&state.cooldowns, &account.id, now_ms))
        .cloned()
        .collect();
    let accounts_to_use = if cooled.is_empty() {
        runtime_log::info(
            "external-gateway",
            format!(
                "provider={} 全部 {} 个可用账号均在内存冷却中，兜底放行",
                state.provider.key(),
                persistently_routable.len()
            ),
        );
        persistently_routable
    } else {
        cooled
    };
    let session_key = if state.provider == Provider::Raccoon
        && *state.account_policy.read().unwrap() == AccountPolicy::SessionSwitch
    {
        crate::session_headers::session_key_or_content_identity(
            &payload,
            &headers,
            &upstream_payload,
        )
    } else {
        None
    };
    // 会话粘滞：若该会话已绑定可用账号且账号未被冷却剔除，则优先从绑定账号开始。
    let rotated_accounts: Vec<external_credits::GatewayAccount> = accounts_to_use.clone();
    let mut pinned_index: Option<usize> = None;
    if let Some(key) = session_key.as_deref() {
        let mut bindings = state.session_bindings.lock().unwrap();
        let bound = bindings
            .get(key)
            .and_then(|bound_id| rotated_accounts.iter().position(|a| a.id == bound_id));
        if let Some(pos) = bound {
            pinned_index = Some(pos);
        }
    }
    let ordered_vec: Vec<&external_credits::GatewayAccount> = if let Some(pin_pos) = pinned_index {
        let pinned = &rotated_accounts[pin_pos];
        let mut vec = vec![pinned];
        for (i, acc) in rotated_accounts.iter().enumerate() {
            if i != pin_pos {
                vec.push(acc);
            }
        }
        vec
    } else {
        let index = state.cursor.fetch_add(1, Ordering::Relaxed) % rotated_accounts.len();
        rotated_accounts
            .iter()
            .cycle()
            .skip(index)
            .take(rotated_accounts.len())
            .collect()
    };
    let url = match &state.chat_url_override {
        Some(overridden) => overridden.as_str(),
        None => match state.provider {
            Provider::Loomy => LOOMY_CHAT,
            Provider::Raccoon => RACCOON_CHAT,
            Provider::Doubao | Provider::Minimax => unreachable!(),
        },
    };
    run_non_doubao_rotation(
        &state,
        ordered_vec,
        RotationParams {
            session_key: session_key.clone(),
            upstream_payload,
            protocol,
            model: model.to_string(),
            client_stream,
            original_request: payload,
            url: url.to_string(),
            retry_delay_ms: RATE_LIMIT_RETRY_DELAY_MS,
            rotation_budget: ROTATION_BUDGET,
            codex,
        },
    )
    .await
}

struct RotationParams {
    session_key: Option<String>,
    upstream_payload: Value,
    protocol: Protocol,
    model: String,
    client_stream: bool,
    original_request: Value,
    url: String,
    retry_delay_ms: u64,
    rotation_budget: Duration,
    codex: Mode,
}

async fn run_non_doubao_rotation(
    state: &StateData,
    ordered_accounts: Vec<&external_credits::GatewayAccount>,
    params: RotationParams,
) -> Response {
    let RotationParams {
        session_key,
        upstream_payload,
        protocol,
        model,
        client_stream,
        original_request,
        url,
        retry_delay_ms,
        rotation_budget,
        codex,
    } = params;
    let model = model.as_str();
    let original_request = &original_request;
    let started = Instant::now();
    let total_accounts = ordered_accounts.len();
    let mut attempts: Vec<Value> = Vec::new();
    let mut best_failure: Option<BufferedFailure> = None;

    for (pos, account) in ordered_accounts.iter().enumerate() {
        if started.elapsed() >= rotation_budget {
            runtime_log::warn(
                "external-gateway",
                format!(
                    "provider={} 换号耗时超过预算 {}s，停止继续换号并返回当前最佳错误",
                    state.provider.key(),
                    rotation_budget.as_secs()
                ),
            );
            break;
        }

        let mut in_place_retry_used = 0usize;
        loop {
            let attempt_no = attempts.len() + 1;
            let req_started = Instant::now();
            let builder = build_upstream_chat_request(state, account, &url, &upstream_payload);
            // The exact same converted payload is retried on another account only
            // before a successful upstream response starts streaming.
            // 只保留实际命中账号的请求模板；补救不再推进轮询游标。
            let template = codex.can_retry().then(|| builder.try_clone()).flatten();
            let sent = builder.send().await;
            let latency_ms = req_started.elapsed().as_millis().min(i64::MAX as u128) as i64;
            let now_ms = chrono::Utc::now().timestamp_millis();

            match sent {
                Ok(response) if !retryable_status(response.status()) => {
                    let status = response.status();
                    let mut all_attempts = attempts.clone();
                    let is_ok = status.is_success();
                    all_attempts.push(attempt_json_with_detail(
                        account,
                        status.as_u16(),
                        latency_ms,
                        attempt_no,
                        if is_ok { "ok" } else { "non_retryable_http" },
                        if is_ok {
                            ""
                        } else {
                            "非换号状态码，原样透传"
                        },
                        "return",
                    ));
                    clear_memory_cooldown(&state.cooldowns, &account.id);
                    if let Some(key) = session_key.as_deref() {
                        state
                            .session_bindings
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .bind(key.to_string(), account.id.clone());
                    }
                    // 只在账号之前不是完全干净的状态时去清持久状态，避免每次成功都加锁写盘。
                    if account.state != "ready"
                        || account.verification_restored
                        || account.failure_at.is_some()
                    {
                        let _ = external_credits::mark_account_success(
                            state.provider.key(),
                            &account.id,
                        );
                    }
                    runtime_log::info(
                        "external-gateway",
                        format!(
                            "provider={} attempt={}/{} account={} status={} latency_ms={} action=return",
                            state.provider.key(),
                            pos + 1,
                            total_accounts,
                            account_label(account),
                            status.as_u16(),
                            latency_ms
                        ),
                    );
                    let retry = template.map(|builder| {
                        let client = state.client.clone();
                        let name = model.to_owned();
                        let retry_body = upstream_payload.clone();
                        codex_continuation::retry(retry_body, move |body| async move {
                            let mut req = builder.json(&body).build().ok()?;
                            req.headers_mut().insert(
                                "x-raccoon-turn-id",
                                HeaderValue::from_str(&uuid::Uuid::new_v4().to_string()).ok()?,
                            );
                            let res = client.execute(req).await.ok()?;
                            let status = res.status();
                            let stream = record_stream(
                                res.bytes_stream(),
                                Provider::Raccoon,
                                Protocol::Responses,
                                &name,
                                status,
                                Vec::new(),
                            );
                            let acc = codex_continuation::collect(stream).await;
                            if status.is_success() {
                                acc
                            } else {
                                None
                            }
                        })
                    });
                    let mut resp = adapt_response(
                        response,
                        state.provider,
                        protocol,
                        model,
                        client_stream,
                        original_request,
                        all_attempts.clone(),
                        (codex, retry),
                    )
                    .await;
                    attach_attempts_to_response(&mut resp, &all_attempts);
                    return resp;
                }
                Ok(response) => {
                    let status = response.status();
                    let code_u16 = status.as_u16();
                    // 判定冷却类型（402 额度不足 vs 429 限流 vs 5xx 服务错误）
                    let kind = classify_rotation_cooldown(status);
                    let retryable_in_place = matches!(kind, RotationCooldownKind::RateLimit)
                        && in_place_retry_used < RATE_LIMIT_RETRY_PER_ACCOUNT
                        && started.elapsed() < rotation_budget;
                    let action = if retryable_in_place {
                        "retry_same_account"
                    } else {
                        "rotate"
                    };

                    let summary = read_failure_summary(response).await;

                    if retryable_in_place {
                        in_place_retry_used += 1;
                    }
                    apply_memory_cooldown(&state.cooldowns, &account.id, kind, now_ms);

                    // 401/403（凭据失效）：写持久 needs_login，下一次选号直接跳过；
                    // 402 / 429 只走内存冷却，不写 state，避免污染持久状态机。
                    if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
                        let _ = external_credits::mark_account_failure(
                            state.provider.key(),
                            &account.id,
                            "needs_login",
                            Some(status.as_u16() as i64),
                            summary.request_id.as_deref(),
                            &summary.error_summary,
                        );
                    }

                    attempts.push(attempt_json_with_detail(
                        account,
                        code_u16,
                        latency_ms,
                        attempt_no,
                        kind.as_str(),
                        &summary.error_summary,
                        action,
                    ));
                    runtime_log::warn(
                        "external-gateway",
                        format!(
                            "provider={} attempt={}/{} account={} status={} kind={} latency_ms={} action={} msg={}",
                            state.provider.key(),
                            pos + 1,
                            total_accounts,
                            account_label(account),
                            code_u16,
                            kind.as_str(),
                            latency_ms,
                            action,
                            runtime_log::redact(&summary.error_summary),
                        ),
                    );

                    let candidate = BufferedFailure {
                        status: summary.status,
                        content_type: summary.content_type,
                        body: summary.body,
                        error_summary: summary.error_summary,
                        priority: failure_priority(status),
                        is_502_fallback: false,
                    };
                    let better = match &best_failure {
                        Some(existing) => candidate.priority < existing.priority,
                        None => true,
                    };
                    if better {
                        best_failure = Some(candidate);
                    }

                    if retryable_in_place {
                        if retry_delay_ms > 0 {
                            tokio::time::sleep(Duration::from_millis(retry_delay_ms)).await;
                        }
                        continue;
                    }
                    break;
                }
                Err(err) => {
                    let now_ms = chrono::Utc::now().timestamp_millis();
                    apply_memory_cooldown(
                        &state.cooldowns,
                        &account.id,
                        RotationCooldownKind::ServerError,
                        now_ms,
                    );
                    let error_summary = format!("连接上游失败：{}", err.without_url());
                    attempts.push(attempt_json_with_detail(
                        account,
                        502,
                        latency_ms,
                        attempt_no,
                        "connection_failed",
                        &error_summary,
                        "rotate",
                    ));
                    runtime_log::warn(
                        "external-gateway",
                        format!(
                            "provider={} attempt={}/{} account={} status=connection_failed latency_ms={} action=rotate msg={}",
                            state.provider.key(),
                            pos + 1,
                            total_accounts,
                            account_label(account),
                            latency_ms,
                            runtime_log::redact(&error_summary),
                        ),
                    );
                    let candidate = BufferedFailure {
                        status: StatusCode::BAD_GATEWAY,
                        content_type: HeaderValue::from_static("application/json"),
                        body: serde_json::to_vec(&json!({
                            "error": {
                                "message": "连接上游失败",
                                "type": "upstream_error",
                                "code": "connection_failed",
                            }
                        }))
                        .unwrap_or_default(),
                        error_summary,
                        priority: 2,
                        is_502_fallback: true,
                    };
                    // 只有真实上游响应的优先级高于 502 时才替换；多个 502 则保留最早一次。
                    let better = match &best_failure {
                        Some(existing) => candidate.priority < existing.priority,
                        None => true,
                    };
                    if better {
                        best_failure = Some(candidate);
                    }
                    break;
                }
            }
        }
    }

    match best_failure {
        Some(best) => {
            let summary_for_ledger = format!(
                "{}（共尝试 {} 次：{}）",
                best.error_summary,
                attempts.len(),
                attempts_summary_text(&attempts)
            );
            let mut resp =
                if best.is_502_fallback && attempts.iter().all(|a| a["status"] == json!(502)) {
                    save_usage_record_values(
                        state.provider,
                        &protocol_name(protocol),
                        model,
                        StatusCode::BAD_GATEWAY,
                        None,
                        None,
                        Some(&summary_for_ledger),
                        Some(attempts.clone()),
                    );
                    upstream_error()
                } else {
                    build_buffered_error_response(
                        state.provider,
                        protocol,
                        model,
                        client_stream,
                        &best,
                        &summary_for_ledger,
                        attempts.clone(),
                    )
                };
            attach_attempts_to_response(&mut resp, &attempts);
            resp
        }
        None => {
            let summary = "未尝试任何账号";
            save_usage_record_values(
                state.provider,
                &protocol_name(protocol),
                model,
                StatusCode::BAD_GATEWAY,
                None,
                None,
                Some(summary),
                Some(attempts.clone()),
            );
            upstream_error()
        }
    }
}

struct BufferedFailure {
    status: StatusCode,
    content_type: HeaderValue,
    body: Vec<u8>,
    error_summary: String,
    /// 数值越小越优先作为最终错误返回：429(0) < 5xx/网络(2) < 402(3) < 401/403(4)。
    priority: u8,
    is_502_fallback: bool,
}

struct FailureSummary {
    status: StatusCode,
    content_type: HeaderValue,
    body: Vec<u8>,
    error_summary: String,
    request_id: Option<String>,
}

fn failure_priority(status: StatusCode) -> u8 {
    match status {
        StatusCode::TOO_MANY_REQUESTS => 0,
        StatusCode::PAYMENT_REQUIRED => 3,
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => 4,
        _ => 2,
    }
}

impl RotationCooldownKind {
    fn as_str(self) -> &'static str {
        match self {
            RotationCooldownKind::RateLimit => "rate_limit",
            RotationCooldownKind::QuotaExhausted => "insufficient_quota",
            RotationCooldownKind::ServerError => "server_error",
        }
    }
}

fn classify_rotation_cooldown(status: StatusCode) -> RotationCooldownKind {
    match status {
        StatusCode::TOO_MANY_REQUESTS => RotationCooldownKind::RateLimit,
        StatusCode::PAYMENT_REQUIRED => RotationCooldownKind::QuotaExhausted,
        _ => RotationCooldownKind::ServerError,
    }
}

async fn read_failure_summary(response: reqwest::Response) -> FailureSummary {
    let status = response.status();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .cloned()
        .unwrap_or(HeaderValue::from_static("application/json"));
    let request_id = response
        .headers()
        .get("x-request-id")
        .or_else(|| response.headers().get("x-tt-logid"))
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let raw = response.bytes().await.unwrap_or_default();
    let truncated = raw.len() > MAX_ERROR_BODY_BYTES;
    let body: Vec<u8> = raw[..raw.len().min(MAX_ERROR_BODY_BYTES)].to_vec();
    let value: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let error_obj = value.get("error").unwrap_or(&value);
    let message = error_obj
        .get("message")
        .or_else(|| value.get("message"))
        .or_else(|| value.get("msg"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let mut error_summary = if message.is_empty() {
        format!("上游返回 HTTP {}", status.as_u16())
    } else {
        format!(
            "HTTP {}: {}",
            status.as_u16(),
            message.chars().take(200).collect::<String>()
        )
    };
    if truncated {
        error_summary.push_str("（响应体已截断）");
    }
    FailureSummary {
        status,
        content_type,
        body,
        error_summary,
        request_id,
    }
}

fn build_buffered_error_response(
    provider: Provider,
    protocol: Protocol,
    model: &str,
    _client_stream: bool,
    best: &BufferedFailure,
    ledger_error: &str,
    attempts: Vec<Value>,
) -> Response {
    let mut response = Response::new(Body::from(best.body.clone()));
    *response.status_mut() = best.status;
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, best.content_type.clone());
    save_usage_record_values(
        provider,
        &protocol_name(protocol),
        model,
        best.status,
        None,
        None,
        Some(ledger_error),
        if attempts.is_empty() {
            None
        } else {
            Some(attempts)
        },
    );
    response
}

/// 在响应头附带本次请求每次尝试的紧凑摘要（纯 ASCII，避免中文错误文案导致 HeaderValue 编码失败）。
/// 完整字段（含上游错误文案）保存在 `external_gateway_usage.json` 账本的 `attempts` 字段。
fn attach_attempts_to_response(resp: &mut Response, attempts: &[Value]) {
    let compact: Vec<Value> = attempts
        .iter()
        .map(|item| {
            json!({
                "status": item.get("status").and_then(Value::as_u64).unwrap_or(0),
                "outcome": item.get("outcome").and_then(Value::as_str).unwrap_or(""),
                "latencyMs": item.get("latencyMs").and_then(Value::as_i64).unwrap_or(0),
            })
        })
        .collect();
    if let Some(header_value) = serde_json::to_string(&compact)
        .ok()
        .and_then(|text| HeaderValue::from_str(&text).ok())
    {
        resp.headers_mut().insert("x-buddy-attempts", header_value);
    }
}

fn is_in_memory_cooldown(
    cooldowns: &Mutex<HashMap<String, CooldownEntry>>,
    account_id: &str,
    now_ms: i64,
) -> bool {
    lock_cooldowns(cooldowns)
        .get(account_id)
        .map(|entry| entry.until_ms > now_ms)
        .unwrap_or(false)
}

fn account_label(account: &external_credits::GatewayAccount) -> String {
    let short_id: String = account.id.chars().take(8).collect();
    let masked_name = account.name.chars().take(32).collect::<String>();
    format!("{short_id}({masked_name})")
}

fn attempt_json_with_detail(
    account: &external_credits::GatewayAccount,
    status: u16,
    latency_ms: i64,
    attempt_no: usize,
    outcome: &str,
    detail: &str,
    action: &str,
) -> Value {
    json!({
        "accountId": account.id,
        "accountName": account.name,
        "status": status,
        "latencyMs": latency_ms,
        "outcome": outcome,
        "attempt": attempt_no,
        "detail": detail,
        "action": action,
    })
}

fn attempts_summary_text(attempts: &[Value]) -> String {
    let parts: Vec<String> = attempts
        .iter()
        .map(|item| {
            let name = item
                .get("accountName")
                .and_then(Value::as_str)
                .unwrap_or("?");
            // 只保留尾号或名字前 12 字，避免汇总串过长
            let short: String = name.chars().take(16).collect();
            format!(
                "{}:{}",
                short,
                item.get("status").and_then(Value::as_u64).unwrap_or(0)
            )
        })
        .collect();
    parts.join(" → ")
}

fn build_upstream_chat_request(
    state: &StateData,
    account: &external_credits::GatewayAccount,
    url: &str,
    upstream_payload: &Value,
) -> reqwest::RequestBuilder {
    let mut upstream = state
        .client
        .post(url)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "text/event-stream");
    match state.provider {
        Provider::Minimax => unreachable!(),
        Provider::Loomy => {
            upstream = upstream
                .header("token", &account.credential)
                .header(
                    header::AUTHORIZATION,
                    format!("Bearer {}", account.credential),
                )
                .header("loomy-version", LOOMY_VERSION)
                .header("x-loomy-request-purpose", "chat.message")
                .header("traceparent", new_traceparent())
        }
        Provider::Raccoon => {
            let token = account
                .credential
                .strip_prefix("Bearer ")
                .unwrap_or(&account.credential);
            for (name, value) in raccoon_desktop_headers(token) {
                upstream = upstream.header(name, value);
            }
            for (name, value) in raccoon_conversation_headers(account, upstream_payload) {
                upstream = upstream.header(name, value);
            }
        }
        Provider::Doubao => unreachable!(),
    }
    upstream.json(upstream_payload)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Protocol {
    OpenAi,
    Anthropic,
    Responses,
}

async fn adapt_doubao_response(
    response: Response,
    protocol: Protocol,
    model: &str,
    client_stream: bool,
    original: &Value,
) -> Response {
    let status = response.status();
    if !status.is_success() {
        return response;
    }
    if client_stream {
        // The Doubao adapter already emits OpenAI SSE. Pass its live byte stream
        // directly into the shared protocol decoders so Claude/Codex receive
        // deltas as soon as Doubao sends them.
        let (mut parts, body) = response.into_parts();
        let input = record_stream(
            body.into_data_stream(),
            Provider::Doubao,
            protocol,
            model,
            status,
            Vec::new(),
        );
        let output = match protocol {
            Protocol::Anthropic => {
                Body::from_stream(crate::protocol::anthropic::AnthropicSseStream::new(
                    Box::pin(input),
                    model.to_string(),
                ))
            }
            Protocol::Responses => {
                Body::from_stream(crate::protocol::responses::ResponsesSseStream::new(
                    Box::pin(input),
                    model.to_string(),
                    std::sync::Arc::new(crate::protocol::responses::custom_tool_names(original)),
                ))
            }
            Protocol::OpenAi => Body::from_stream(input),
        };
        parts.headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/event-stream"),
        );
        parts
            .headers
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        return Response::from_parts(parts, output);
    }
    let bytes = match axum::body::to_bytes(response.into_body(), 16 * 1024 * 1024).await {
        Ok(bytes) => bytes,
        Err(_) => return upstream_error(),
    };
    let raw = String::from_utf8_lossy(&bytes).to_string();
    let sse = if raw.trim_start().starts_with("data:") {
        raw
    } else {
        let Ok(value) = serde_json::from_str::<Value>(&raw) else {
            return upstream_error();
        };
        let acc = crate::protocol::openai::CompletionAccumulator::from_response(&value);
        format!(
            "data: {}\n\ndata: [DONE]\n\n",
            json!({
                "id": acc.id.unwrap_or_else(|| format!("chatcmpl_{}", uuid::Uuid::new_v4().simple())),
                "object":"chat.completion.chunk", "created":chrono::Utc::now().timestamp(),
                "model":acc.model.unwrap_or_else(|| model.to_string()),
                "choices":[{"index":0,"delta":{"role":"assistant","content":acc.content},"finish_reason":"stop"}],
                "usage":{"prompt_tokens":acc.prompt_tokens.unwrap_or(0),"completion_tokens":acc.completion_tokens.unwrap_or(0)}
            })
        )
    };
    if !client_stream {
        let acc = crate::protocol::openai::CompletionAccumulator::from_sse(&sse);
        save_usage_record_values(
            Provider::Doubao,
            &protocol_name(protocol),
            model,
            status,
            acc.prompt_tokens,
            acc.completion_tokens,
            None,
            None,
        );
        let body = match protocol {
            Protocol::Anthropic => crate::protocol::anthropic::aggregate_message(&sse, model),
            Protocol::Responses => crate::protocol::responses::to_response_object(
                &acc,
                model,
                &crate::protocol::responses::custom_tool_names(original),
            ),
            Protocol::OpenAi => openai_response(&acc, model),
        };
        return Json(body).into_response();
    }
    unreachable!("client_stream returned above")
}

fn retryable_status(status: StatusCode) -> bool {
    status == StatusCode::UNAUTHORIZED
        || status == StatusCode::FORBIDDEN
        || status == StatusCode::PAYMENT_REQUIRED
        || status == StatusCode::TOO_MANY_REQUESTS
        || status.is_server_error()
}

async fn adapt_response(
    upstream: reqwest::Response,
    provider: Provider,
    protocol: Protocol,
    model: &str,
    client_stream: bool,
    original_request: &Value,
    attempts: Vec<Value>,
    codex: (Mode, Option<Retry>),
) -> Response {
    let status =
        StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let protocol_content_type = match protocol {
        Protocol::OpenAi => "text/event-stream",
        Protocol::Anthropic | Protocol::Responses => "text/event-stream",
    };
    if !status.is_success() {
        let content_type = upstream
            .headers()
            .get(header::CONTENT_TYPE)
            .cloned()
            .unwrap_or(HeaderValue::from_static("application/json"));
        let body_stream = record_stream(
            upstream.bytes_stream(),
            provider,
            protocol,
            model,
            status,
            attempts,
        );
        let mut response = Response::new(Body::from_stream(body_stream));
        *response.status_mut() = status;
        response
            .headers_mut()
            .insert(header::CONTENT_TYPE, content_type);
        return response;
    }
    if client_stream {
        let stream = record_stream(
            upstream.bytes_stream(),
            provider,
            protocol,
            model,
            status,
            attempts,
        );
        let mut response = match protocol {
            Protocol::OpenAi => Response::new(Body::from_stream(stream)),
            Protocol::Anthropic => {
                let mapped = crate::protocol::anthropic::AnthropicSseStream::new(
                    Box::pin(stream),
                    model.to_string(),
                );
                Response::new(Body::from_stream(mapped))
            }
            Protocol::Responses => {
                let custom = std::sync::Arc::new(crate::protocol::responses::custom_tool_names(
                    original_request,
                ));
                let mapped = crate::protocol::responses::ResponsesSseStream::new(
                    Box::pin(stream),
                    model.to_string(),
                    custom,
                )
                .with_codex(codex.0, codex.1);
                Response::new(Body::from_stream(mapped))
            }
        };
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static(protocol_content_type),
        );
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        return response;
    }
    let text = match upstream.text().await {
        Ok(text) => text,
        Err(_) => return upstream_error(),
    };
    let accumulator = crate::protocol::openai::CompletionAccumulator::from_sse(&text);
    save_usage_record_values(
        provider,
        &protocol_name(protocol),
        model,
        status,
        accumulator.prompt_tokens,
        accumulator.completion_tokens,
        None,
        if attempts.is_empty() {
            None
        } else {
            Some(attempts)
        },
    );
    let body = match protocol {
        Protocol::Anthropic => crate::protocol::anthropic::aggregate_message(&text, model),
        Protocol::Responses => crate::protocol::responses::to_response_object(
            &accumulator,
            model,
            &crate::protocol::responses::custom_tool_names(original_request),
        ),
        Protocol::OpenAi => openai_response(&accumulator, model),
    };
    Json(body).into_response()
}

fn record_stream<S, E>(
    stream: S,
    provider: Provider,
    protocol: Protocol,
    model: &str,
    status: StatusCode,
    attempts: Vec<Value>,
) -> impl futures_util::Stream<Item = Result<axum::body::Bytes, std::io::Error>> + Send
where
    S: futures_util::Stream<Item = Result<axum::body::Bytes, E>> + Send + 'static,
    E: std::fmt::Display + Send + 'static,
{
    let provider = provider;
    let model = model.to_string();
    let protocol = protocol_name(protocol);
    let attempts = if attempts.is_empty() {
        None
    } else {
        Some(attempts)
    };
    async_stream::stream! {
        let mut stream = Box::pin(stream);
        let mut captured = Vec::new();
        let mut failure: Option<String> = None;
        while let Some(item) = stream.next().await {
            match item {
                Ok(bytes) => {
                    if captured.len() < 2 * 1024 * 1024 {
                        let remaining = 2 * 1024 * 1024 - captured.len();
                        captured.extend_from_slice(&bytes[..bytes.len().min(remaining)]);
                    }
                    yield Ok(bytes);
                }
                Err(error) => {
                    failure = Some(error.to_string());
                    yield Err(std::io::Error::other(error.to_string()));
                }
            }
        }
        let text = String::from_utf8_lossy(&captured);
        let acc = crate::protocol::openai::CompletionAccumulator::from_sse(&text);
        match failure {
            Some(error) => save_usage_record_values(
                provider,
                &protocol,
                &model,
                status,
                acc.prompt_tokens,
                None,
                Some(&format!("stream_interrupted | {error}")),
                attempts.clone(),
            ),
            None => save_usage_record_values(
                provider,
                &protocol,
                &model,
                status,
                acc.prompt_tokens,
                acc.completion_tokens,
                None,
                attempts.clone(),
            ),
        }
    }
}

fn protocol_name(protocol: Protocol) -> String {
    match protocol {
        Protocol::OpenAi => "openai",
        Protocol::Anthropic => "anthropic",
        Protocol::Responses => "responses",
    }
    .into()
}

fn usage_path() -> PathBuf {
    config::store_dir().join("external_gateway_usage.json")
}
fn usage_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn save_usage_record(
    provider: Provider,
    protocol: Protocol,
    model: &str,
    status: StatusCode,
    input: Option<u64>,
    output: Option<u64>,
    error: Option<&str>,
) {
    save_usage_record_values(
        provider,
        &protocol_name(protocol),
        model,
        status,
        input,
        output,
        error,
        None,
    )
}

fn save_usage_record_values(
    provider: Provider,
    protocol: &str,
    model: &str,
    status: StatusCode,
    input: Option<u64>,
    output: Option<u64>,
    error: Option<&str>,
    attempts: Option<Vec<Value>>,
) {
    let _guard = usage_lock().lock().unwrap_or_else(|e| e.into_inner());
    let path = usage_path();
    let mut records = std::fs::read(&path)
        .ok()
        .and_then(|data| serde_json::from_slice::<Vec<Value>>(&data).ok())
        .unwrap_or_default();
    let mut row = json!({
        "id": uuid::Uuid::new_v4().to_string(), "provider": provider.key(), "protocol": protocol,
        "model": model, "status": status.as_u16(), "inputTokens": input, "outputTokens": output,
        "totalTokens": input.zip(output).map(|(a,b)| a + b), "completedAt": chrono::Utc::now().timestamp_millis(),
        "error": error,
    });
    if let Some(attempts) = attempts {
        row["attempts"] = Value::Array(attempts);
    }
    records.push(row);
    if records.len() > 500 {
        records.drain(0..records.len() - 500);
    }
    if let Ok(text) = serde_json::to_string(&records) {
        let _ = config::ensure_private_dir(&config::store_dir());
        let _ = config::atomic_write(&path, &text);
    }
}

async fn request_usage(State(state): State<StateData>, headers: HeaderMap) -> Response {
    if !authorized(&state, &headers) {
        return auth_error();
    }
    match usage_snapshot(state.provider) {
        Ok(value) => Json(value).into_response(),
        Err(_) => upstream_error(),
    }
}

/// Read locally persisted request records for one provider. Used by the desktop
/// and server control planes so their UIs do not need cross-origin browser fetches.
pub fn usage_snapshot(provider: Provider) -> Result<Value, String> {
    let records = std::fs::read(usage_path())
        .ok()
        .and_then(|data| serde_json::from_slice::<Vec<Value>>(&data).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|row| row.get("provider").and_then(Value::as_str) == Some(provider.key()))
        .collect::<Vec<_>>();
    Ok(json!({"object":"list","data":records}))
}

/// 对话接口连通探测：真正向豆包上游发一条最小消息，而不是只校验本地 Key /
/// 余额接口。「测试连接能连通、实际对话失败」的差距就出在这里 —— 余额接口有效
/// 不代表对话接口没被风控。
///
/// 返回结构：`{ok, kind, message, code?, requestId?, model}`，`kind` 取值与
/// 聊天错误分类一致（`ok` / `account_login_required` /
/// `account_verification_required` / `rate_limit_error` / `account_unavailable` /
/// `upstream_error` / `server_error`）。
async fn probe_chat(State(state): State<StateData>, headers: HeaderMap) -> Response {
    if !authorized(&state, &headers) {
        return auth_error();
    }
    if state.provider != Provider::Doubao {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(json!({"ok":false,"kind":"unsupported","message":"当前平台暂不支持对话连通探测"})),
        )
            .into_response();
    }
    let accounts = match external_credits::gateway_accounts(state.provider.key()) {
        Ok(accounts) => accounts,
        Err(error) => {
            return Json(json!({"ok":false,"kind":"server_error","message":error})).into_response();
        }
    };
    let now_ms = chrono::Utc::now().timestamp_millis();
    let routable: Vec<_> = accounts
        .into_iter()
        .filter(|account| external_credits::gateway_account_routable(account, now_ms))
        .collect();
    let Some(account) = routable.first() else {
        return Json(json!({"ok":false,"kind":"account_unavailable","message":"所有豆包账号当前都不可用（需重新登录或到官网完成人工验证）；在「账号」里处理后可点「试跑验证」恢复"})).into_response();
    };
    let payload =
        json!({"model":"doubao","messages":[{"role":"user","content":"ping"}],"stream":false});
    let response = doubao_chat(&state, account, payload).await;
    let status = response.status();
    if status.is_success() {
        return Json(json!({"ok":true,"kind":"ok","message":"豆包对话接口可达","model":"doubao"}))
            .into_response();
    }
    let parts = axum::body::to_bytes(response.into_body(), 16 * 1024 * 1024)
        .await
        .unwrap_or_default();
    let body: Value = serde_json::from_slice(&parts).unwrap_or(Value::Null);
    let error = body.get("error").unwrap_or(&body);
    let kind = error
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("upstream_error")
        .to_string();
    let code = error.get("code").and_then(Value::as_i64);
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("豆包对话接口不可达")
        .to_string();
    let request_id = error
        .get("requestId")
        .and_then(Value::as_str)
        .map(str::to_string);
    Json(json!({"ok":false,"kind":kind,"message":message,"code":code,"requestId":request_id,"model":"doubao"})).into_response()
}

/// 经本地网关调用 [`probe_chat`]，供桌面 / 服务端管理面展示「对话接口可达」这一级状态。
///
/// 与余额探针（`probe_doubao_credential`）区分开：余额接口只证明 Cookie 没过期，
/// 对话探针打到真正会失败的聊天链路。
pub async fn probe_chat_snapshot(provider: Provider) -> Result<Value, String> {
    // 探针要走完整的「CSRF 刷新 + 上游聊天」链路，冷请求可能超过 15s；
    // 45s 总超时既覆盖正常慢响应，又不会让界面长时间挂起。
    let client = reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(45))
        .build()
        .map_err(|error| format!("创建探测客户端失败：{error}"))?;
    let url = format!("http://127.0.0.1:{}/v1/probe/chat", provider.port());
    let response = client
        .post(url)
        .bearer_auth(api_key(provider)?)
        .send()
        .await
        .map_err(|error| {
            // 只有「连不上本地端口」才是网关未运行；超时 / 连接重置要把真实原因
            // 透给前端，避免把「上游慢 / 网关内部报错」误报成网关没启动。
            if error.is_connect() {
                "该平台网关当前未运行，无法探测对话接口".to_string()
            } else {
                format!("对话探测请求失败：{error}")
            }
        })?;
    response
        .json::<Value>()
        .await
        .map_err(|_| "对话探测响应格式无效".to_string())
}

fn openai_response(
    acc: &crate::protocol::openai::CompletionAccumulator,
    fallback_model: &str,
) -> Value {
    let tool_calls = acc
        .tool_calls
        .iter()
        .enumerate()
        .map(|(i, call)| {
            json!({
                "index": i, "id": call.id, "type": "function",
                "function": {"name": call.name, "arguments": call.arguments}
            })
        })
        .collect::<Vec<_>>();
    let mut message = json!({"role":"assistant", "content": if acc.content.is_empty() { Value::Null } else { json!(acc.content) }});
    if !tool_calls.is_empty() {
        message["tool_calls"] = json!(tool_calls);
    }
    let mut body = json!({
        "id": acc.id.clone().unwrap_or_else(|| format!("chatcmpl_{}", uuid::Uuid::new_v4().simple())),
        "object":"chat.completion", "created":acc.created.unwrap_or_else(|| chrono::Utc::now().timestamp()),
        "model":acc.model.as_deref().unwrap_or(fallback_model),
        "choices":[{"index":0,"message":message,"finish_reason":acc.finish_reason.as_deref().unwrap_or("stop")}]
    });
    if let (Some(input), Some(output)) = (acc.prompt_tokens, acc.completion_tokens) {
        body["usage"] =
            json!({"prompt_tokens":input,"completion_tokens":output,"total_tokens":input+output});
    }
    body
}

fn tap_axum_response(
    response: Response,
    provider: Provider,
    protocol: Protocol,
    model: &str,
) -> Response {
    let (parts, body) = response.into_parts();
    let status = parts.status;
    let stream = record_stream(
        body.into_data_stream(),
        provider,
        protocol,
        model,
        status,
        Vec::new(),
    );
    Response::from_parts(parts, Body::from_stream(stream))
}

fn new_traceparent() -> String {
    format!(
        "00-{}-{}-01",
        uuid::Uuid::new_v4().simple(),
        &uuid::Uuid::new_v4().simple().to_string()[..16]
    )
}

async fn doubao_chat(
    state: &StateData,
    account: &external_credits::GatewayAccount,
    payload: Value,
) -> Response {
    let cookie = account.credential.as_str();
    let raw_model = payload
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("doubao")
        .to_string();
    let model = normalize_doubao_model(&raw_model);
    let Some((model_key, think_level, agent_mode)) = doubao_model_config(&model) else {
        let available = DOUBAO_CHAT_MODELS.join("、");
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":{"message":format!("所选模型「{raw_model}」未映射到豆包对话；可用模型：{available}"),"type":"model_not_mapped"}})),
        )
            .into_response();
    };
    let messages = match payload.get("messages").and_then(Value::as_array) {
        Some(messages) if !messages.is_empty() => messages,
        _ => return (StatusCode::BAD_REQUEST, Json(json!({"error":{"message":"messages must be a non-empty array","type":"invalid_request_error"}}))).into_response(),
    };
    let csrf = refresh_doubao_csrf(&state.client, cookie).await;
    let mut prompt = String::new();
    let mut image_attachments = Vec::<Value>::new();
    for message in messages {
        let role = message
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("user");
        if message_has_tool_call(message) {
            return unsupported("豆包网页适配暂不支持工具调用消息");
        }
        let content = match message.get("content") {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Array(parts)) => {
                let mut text = String::new();
                for part in parts {
                    match part.get("type").and_then(Value::as_str) {
                        Some("text") => {
                            if let Some(value) = part.get("text").and_then(Value::as_str) {
                                text.push_str(value);
                            }
                        }
                        Some("image_url") => {
                            let Some(image_url) =
                                part.pointer("/image_url/url").and_then(Value::as_str)
                            else {
                                return unsupported("豆包图片输入需要 image_url.url");
                            };
                            let (mime, image) = if let Some((mime, encoded)) =
                                parse_image_data_url(image_url)
                            {
                                let image = match BASE64.decode(encoded) {
                                    Ok(image) if image.len() <= 8 * 1024 * 1024 => image,
                                    Ok(_) => return unsupported("单张豆包图片不能超过 8 MiB"),
                                    Err(_) => {
                                        return unsupported("图片 data URL 的 base64 内容无效")
                                    }
                                };
                                (mime, image)
                            } else {
                                match download_remote_image(image_url).await {
                                    Ok(image) => image,
                                    Err(RemoteImageError::Invalid(message)) => return (
                                        StatusCode::BAD_REQUEST,
                                        Json(json!({"error":{"message":message,"type":"invalid_request_error"}})),
                                    ).into_response(),
                                    Err(RemoteImageError::Fetch(message)) => return (
                                        StatusCode::BAD_GATEWAY,
                                        Json(json!({"error":{"message":message,"type":"upstream_error"}})),
                                    ).into_response(),
                                }
                            };
                            match upload_doubao_image(state, cookie, csrf.as_deref(), mime, image)
                                .await
                            {
                                Ok(image) => image_attachments.push(image),
                                Err(error) => return (
                                    StatusCode::BAD_GATEWAY,
                                    Json(
                                        json!({"error":{"message":error,"type":"upstream_error"}}),
                                    ),
                                )
                                    .into_response(),
                            }
                        }
                        _ => return unsupported("豆包网页适配目前只接受文本和图片消息"),
                    }
                }
                text
            }
            _ => return unsupported("豆包网页适配目前只接受文本消息"),
        };
        if !prompt.is_empty() {
            prompt.push_str("\n\n");
        }
        if role == "system" || role == "assistant" {
            prompt.push_str(if role == "system" {
                "系统："
            } else {
                "助手："
            });
        }
        prompt.push_str(&content);
    }
    /* issue #319：此前对不在白名单里的请求参数直接回 501（`xxx` 暂不支持），
    导致任何 OpenAI 兼容客户端默认附带的 `max_completion_tokens` /
    `reasoning_effort` / `thinking` / `store` / `metadata` / `user` 等参数
    都会让模型看起来「完全不能用」。豆包网页适配实际只消费 `model` /
    `messages` / `stream`，其余可选参数本来就是被忽略的 —— 这里改为宽容
    忽略而不是拒绝整个请求；真正有语义冲突的消息形态仍在上方返回 501。 */
    let wants_stream = payload
        .get("stream")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let device = DoubaoDevice::from_cookie(cookie);
    let url = match doubao_url("/chat/completion", &device, true, true) {
        Ok(url) => url,
        Err(_) => return upstream_error(),
    };
    let mut content_block = vec![
        json!({"block_type":10000,"block_id":uuid::Uuid::new_v4().to_string(),"parent_id":"","meta_info":[],"extra_info":{},"append_fields":[],"is_finish":true,"patch_type":2,"content":{"text_block":{"text":prompt,"icon_url":"","icon_url_dark":"","summary":""},"pc_event_block":""}}),
    ];
    if !image_attachments.is_empty() {
        let attachments = image_attachments.iter().map(|image| json!({
            "type":1,
            "identifier":uuid::Uuid::new_v4().to_string(),
            "image":{
                "name":image["name"],
                "uri":image["uri"],
                "image_ori":{"url":image["cdnUrl"],"width":64,"height":64,"format":image["format"],"url_formats":{}}
            },
            "size":0,"parse_state":1,"review_state":1,"upload_status":1,"progress":100,"src":""
        })).collect::<Vec<_>>();
        content_block.push(json!({"block_type":10052,"block_id":uuid::Uuid::new_v4().to_string(),"parent_id":"","meta_info":[],"append_fields":[],"content":{"attachment_block":{"attachments":attachments},"pc_event_block":""}}));
    }
    let option = doubao_chat_option(think_level, agent_mode, model_key);
    let deep_think = option["need_deep_think"]
        .as_i64()
        .unwrap_or(think_level as i64);
    let body = json!({
      "client_meta":{"local_conversation_id":format!("local_{}",uuid::Uuid::new_v4().simple()),"conversation_id":"0","bot_id":"7338286299411103781","last_section_id":"","last_message_index":0},
      "messages":[{"local_message_id":uuid::Uuid::new_v4().to_string(),"content_block":content_block,"message_status":0}],
      "option":option,
      "chat_ability":{},"ext":doubao_ext(deep_think, &device)
    });
    let mut request = state
        .client
        .post(url)
        .header(header::COOKIE, cookie)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "text/event-stream")
        .header(header::ORIGIN, "https://www.doubao.com")
        .header(header::REFERER, "https://www.doubao.com/chat/")
        .header(header::USER_AGENT, DOUBAO_UA)
        .header(header::ACCEPT_LANGUAGE, DOUBAO_ACCEPT_LANGUAGE)
        .header("agw-js-conv", "str")
        .json(&body);
    if let Some(csrf) = csrf {
        request = request.header("x-tt-passport-csrf-token", csrf);
    }
    let upstream = match request.send().await {
        Ok(response) => response,
        Err(error) => {
            save_usage_record_values(
                Provider::Doubao,
                "openai",
                &model,
                StatusCode::BAD_GATEWAY,
                None,
                None,
                Some(&format!("connection_failed | {error}")),
                None,
            );
            return upstream_error();
        }
    };
    let status = upstream.status();
    let request_id = upstream
        .headers()
        .get("x-tt-logid")
        .or_else(|| upstream.headers().get("x-request-id"))
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    if !status.is_success() {
        let text = upstream.text().await.unwrap_or_default();
        let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let code = body.get("code").and_then(Value::as_i64);
        let message = body
            .get("message")
            .or_else(|| body.get("msg"))
            .and_then(Value::as_str)
            .filter(|message| !message.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("豆包上游拒绝请求（HTTP {status}）"));
        // 账号状态机：把「这堵墙」写进账号库，下一次选号直接跳过它。
        let (state, kind) = match (status, code) {
            (StatusCode::TOO_MANY_REQUESTS, _) => ("rate_limited", "rate_limit_error"),
            (_, Some(710022004)) => ("needs_verification", "account_verification_required"),
            (_, Some(710012001)) => ("needs_login", "account_login_required"),
            (StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN, _) => {
                ("needs_login", "account_login_required")
            }
            _ => ("ready", "upstream_error"),
        };
        if state != "ready" {
            let _ = external_credits::mark_account_failure(
                "doubao",
                &account.id,
                state,
                code,
                request_id.as_deref(),
                &message,
            );
        }
        let record_status = match kind {
            "rate_limit_error" => StatusCode::TOO_MANY_REQUESTS,
            "account_verification_required" => StatusCode::FORBIDDEN,
            "account_login_required" => StatusCode::UNAUTHORIZED,
            _ => StatusCode::BAD_GATEWAY,
        };
        save_usage_record_values(
            Provider::Doubao,
            "openai",
            &model,
            record_status,
            None,
            None,
            Some(&doubao_error_summary(
                kind,
                code,
                &message,
                request_id.as_deref(),
            )),
            None,
        );
        let status = record_status;
        return doubao_error(status, kind, &message, code, request_id.as_deref());
    }

    // ★ 关键缺口修复：豆包被风控时会返回 **HTTP 200 + JSON 错误体**
    // （如 `{"code":710022004,"message":"..."}`）。旧实现把它当 SSE 流往下灌，
    // 客户端只收到一条空回复，既看不到「需要人工验证」，账号也不会被降级。
    let content_type = upstream
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !content_type.contains("text/event-stream") {
        let bytes = upstream.bytes().await.unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let code = body.get("code").and_then(Value::as_i64);
        let message = body
            .get("message")
            .or_else(|| body.get("msg"))
            .and_then(Value::as_str)
            .unwrap_or("豆包上游返回了非 SSE 响应")
            .to_string();
        let (state, kind, record_status) = match code {
            Some(710022004) => (
                "needs_verification",
                "account_verification_required",
                StatusCode::FORBIDDEN,
            ),
            Some(710012001) => (
                "needs_login",
                "account_login_required",
                StatusCode::UNAUTHORIZED,
            ),
            _ => ("ready", "upstream_error", StatusCode::BAD_GATEWAY),
        };
        if state != "ready" {
            let _ = external_credits::mark_account_failure(
                "doubao",
                &account.id,
                state,
                code,
                request_id.as_deref(),
                &message,
            );
        }
        save_usage_record_values(
            Provider::Doubao,
            "openai",
            &model,
            record_status,
            None,
            None,
            Some(&doubao_error_summary(
                kind,
                code,
                &message,
                request_id.as_deref(),
            )),
            None,
        );
        return doubao_error(record_status, kind, &message, code, request_id.as_deref());
    }
    if account.state != "ready" || account.verification_restored {
        let _ = external_credits::mark_account_success("doubao", &account.id);
    }
    let stream = upstream.bytes_stream();
    if wants_stream {
        let mapped = async_stream::stream! {
            let mut pending = String::new();
            let id = format!("chatcmpl-{}", uuid::Uuid::new_v4().simple());
            let mut thinking_count = 0usize;
            futures_util::pin_mut!(stream);
            while let Some(chunk) = stream.next().await {
                let Ok(chunk) = chunk else { break };
                pending.push_str(&String::from_utf8_lossy(&chunk));
                pending = pending.replace("\r\n", "\n");
                while let Some(end) = pending.find("\n\n") {
                    let event = pending.drain(..end + 2).collect::<String>();
                    let data = event.lines().find_map(|line| line.strip_prefix("data: "));
                    let Some(data) = data else { continue };
                    let Ok(value) = serde_json::from_str::<Value>(data) else { continue };
                    for (text, is_thinking) in doubao_event_chunks(&value, &mut thinking_count) {
                        let delta = if is_thinking { json!({"reasoning_content":text}) } else { json!({"content":text}) };
                        let chunk = json!({"id":id,"object":"chat.completion.chunk","created":chrono::Utc::now().timestamp(),"model":model,"choices":[{"index":0,"delta":delta,"finish_reason":null}]});
                        yield Ok::<_, std::io::Error>(format!("data: {}\n\n", chunk).into_bytes());
                    }
                    if event.contains("SSE_REPLY_END") || event.contains("event: SSE_REPLY_END") {
                        let chunk = json!({"id":id,"object":"chat.completion.chunk","created":chrono::Utc::now().timestamp(),"model":model,"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]});
                        yield Ok(format!("data: {}\n\n",chunk).into_bytes());
                        yield Ok(b"data: [DONE]\n\n".to_vec());
                        return;
                    }
                }
            }
            yield Ok(b"data: [DONE]\n\n".to_vec());
        };
        let mut response = Response::new(Body::from_stream(mapped));
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/event-stream"),
        );
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        return response;
    }
    let mut pending = String::new();
    let mut answer = String::new();
    let mut reasoning = String::new();
    let mut thinking_count = 0usize;
    futures_util::pin_mut!(stream);
    while let Some(chunk) = stream.next().await {
        if let Ok(chunk) = chunk {
            pending.push_str(&String::from_utf8_lossy(&chunk));
            pending = pending.replace("\r\n", "\n");
            while let Some(end) = pending.find("\n\n") {
                let event = pending.drain(..end + 2).collect::<String>();
                if let Some(data) = event.lines().find_map(|line| line.strip_prefix("data: ")) {
                    if let Ok(value) = serde_json::from_str::<Value>(data) {
                        for (text, is_thinking) in doubao_event_chunks(&value, &mut thinking_count)
                        {
                            if is_thinking {
                                reasoning.push_str(&text);
                            } else {
                                answer.push_str(&text);
                            }
                        }
                    }
                }
            }
        }
    }
    Json(json!({"id":format!("chatcmpl-{}",uuid::Uuid::new_v4().simple()),"object":"chat.completion","created":chrono::Utc::now().timestamp(),"model":model,"choices":[{"index":0,"message":{"role":"assistant","content":answer,"reasoning_content":reasoning},"finish_reason":"stop"}]})).into_response()
}

fn parse_image_data_url(value: &str) -> Option<(&'static str, &str)> {
    let value = value.strip_prefix("data:")?;
    let (mime, encoded) = value.split_once(";base64,")?;
    let mime = match mime.to_ascii_lowercase().as_str() {
        "image/png" => "image/png",
        "image/jpeg" | "image/jpg" => "image/jpeg",
        "image/webp" => "image/webp",
        _ => return None,
    };
    (!encoded.is_empty()).then_some((mime, encoded))
}

enum RemoteImageError {
    Invalid(&'static str),
    Fetch(&'static str),
}

async fn download_remote_image(value: &str) -> Result<(&'static str, Vec<u8>), RemoteImageError> {
    const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
    let url =
        reqwest::Url::parse(value).map_err(|_| RemoteImageError::Invalid("图片 URL 格式无效"))?;
    let host = url
        .host_str()
        .ok_or(RemoteImageError::Invalid("图片 URL 必须包含主机名"))?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some_and(|port| port != 443)
        || host.parse::<IpAddr>().is_ok()
    {
        return Err(RemoteImageError::Invalid(
            "远程图片只允许使用 HTTPS 域名 URL（默认端口）",
        ));
    }

    // Resolve once, reject any non-public answer, then pin reqwest to the checked
    // addresses. This prevents redirects and DNS rebinding from reaching local nets.
    let addresses = tokio::net::lookup_host((host, 443))
        .await
        .map_err(|_| RemoteImageError::Fetch("远程图片域名解析失败"))?
        .collect::<Vec<_>>();
    if addresses.is_empty() {
        return Err(RemoteImageError::Fetch("远程图片域名没有可用地址"));
    }
    if addresses.iter().any(|address| !is_public_ip(address.ip())) {
        return Err(RemoteImageError::Invalid(
            "远程图片 URL 解析到了非公网地址，已拒绝访问",
        ));
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(host, &addresses)
        .build()
        .map_err(|_| RemoteImageError::Fetch("创建远程图片客户端失败"))?;
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|_| RemoteImageError::Fetch("读取远程图片失败"))?;
    if !response.status().is_success() {
        return Err(RemoteImageError::Fetch("远程图片服务器返回错误状态"));
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_IMAGE_BYTES as u64)
    {
        return Err(RemoteImageError::Invalid("单张豆包图片不能超过 8 MiB"));
    }
    let mime = match response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("image/png") => "image/png",
        Some("image/jpeg") => "image/jpeg",
        Some("image/webp") => "image/webp",
        _ => {
            return Err(RemoteImageError::Invalid(
                "远程图片只接受 PNG、JPEG 或 WebP 格式",
            ))
        }
    };
    let mut body = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| RemoteImageError::Fetch("远程图片读取中断"))?;
        if body.len().saturating_add(chunk.len()) > MAX_IMAGE_BYTES {
            return Err(RemoteImageError::Invalid("单张豆包图片不能超过 8 MiB"));
        }
        body.extend_from_slice(&chunk);
    }
    let valid_signature = match mime {
        "image/png" => body.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/jpeg" => body.starts_with(&[0xff, 0xd8, 0xff]),
        "image/webp" => body.len() >= 12 && &body[0..4] == b"RIFF" && &body[8..12] == b"WEBP",
        _ => false,
    };
    if !valid_signature {
        return Err(RemoteImageError::Invalid("远程图片格式与内容类型不匹配"));
    }
    Ok((mime, body))
}

fn is_public_ip(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_broadcast()
                || ip.is_multicast()
                || ip.is_unspecified()
                || a == 0
                || a >= 224
                || (a == 100 && (64..=127).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 192 && b == 0 && c == 2)
                || (a == 192 && b == 88 && c == 99)
                || (a == 198 && (b == 18 || b == 19))
                || (a == 198 && b == 51 && c == 100)
                || (a == 203 && b == 0 && c == 113))
        }
        IpAddr::V6(ip) => {
            let segments = ip.segments();
            // Only global-unicast 2000::/3, excluding documentation, protocol
            // assignment, and 6to4 ranges that can embed non-public IPv4 targets.
            (segments[0] & 0xe000) == 0x2000
                && !(segments[0] == 0x2001 && (segments[1] == 0x0db8 || segments[1] <= 0x01ff)
                    || segments[0] == 0x2002)
        }
    }
}

/// 从凭据 Cookie 派生的稳定设备指纹。
///
/// 参考实现把 `device_id` / `web_id` / `fp` / `web_tab_id` 持久化在账号上；本仓账号库
/// 只存 Cookie 串，这里按 Cookie 内容做确定性派生：同一账号每次请求得到同一组指纹，
/// 避免每次请求都换新设备而被风控盯住；不同账号互不相同。
#[derive(Debug, Clone)]
struct DoubaoDevice {
    device_id: String,
    web_id: String,
    iid: String,
    fp: String,
    web_tab_id: String,
    ms_token: String,
}

fn hash_digits(input: &str, salt: &str, len: usize) -> String {
    let mut hasher = Sha256::new();
    hasher.update(salt.as_bytes());
    hasher.update(input.as_bytes());
    let digest = hasher.finalize();
    let mut digits = String::with_capacity(len);
    for byte in digest.iter() {
        digits.push_str(&format!("{:03}", *byte as u16 % 1000));
    }
    digits.chars().take(len).collect()
}

fn hash_hex(input: &str, salt: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(salt.as_bytes());
    hasher.update(input.as_bytes());
    let digest = hasher.finalize();
    digest.iter().map(|byte| format!("{:02x}", byte)).collect()
}

fn cookie_value<'a>(cookie: &'a str, name: &str) -> Option<&'a str> {
    cookie.split(';').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        if key.trim().eq_ignore_ascii_case(name) {
            Some(value.trim())
        } else {
            None
        }
    })
}

impl DoubaoDevice {
    fn from_cookie(cookie: &str) -> Self {
        let device_id = hash_digits(cookie, "device", 15);
        let web_id = hash_digits(cookie, "web", 19);
        let iid = hash_digits(cookie, "iid", 15);
        let fp = format!("verify_{device_id}");
        let web_tab_id = hash_hex(cookie, "web_tab_id").chars().take(32).collect();
        let ms_token = cookie_value(cookie, "msToken")
            .unwrap_or_default()
            .to_string();
        Self {
            device_id,
            web_id,
            iid,
            fp,
            web_tab_id,
            ms_token,
        }
    }
}

/// 豆包上游请求的公参（对齐桌面端 3.45.5 的 `getCommonParams`）。
///
/// `include_ms_token` / `include_real_aid` 供 CSRF 接口裁剪：参考实现里 CSRF 拉取
/// 不带 `real_aid` 与 `msToken`，其余聊天 / 上传接口带全量公参。
fn doubao_url(
    path: &str,
    device: &DoubaoDevice,
    include_ms_token: bool,
    include_real_aid: bool,
) -> Result<reqwest::Url, String> {
    let mut url = reqwest::Url::parse(&format!("https://www.doubao.com{path}"))
        .map_err(|error| format!("豆包接口地址无效：{error}"))?;
    let mut params: Vec<(&str, String)> = vec![
        ("aid", DOUBAO_APP_ID.to_string()),
        ("device_id", device.device_id.clone()),
        ("tea_uuid", device.device_id.clone()),
        ("web_id", device.web_id.clone()),
        ("iid", device.iid.clone()),
        ("device_platform", "web".to_string()),
        ("doubao_device_platform", "desktop".to_string()),
        ("web_platform", "desktop".to_string()),
        ("language", "zh".to_string()),
        ("region", "CN".to_string()),
        ("sys_region", "CN".to_string()),
        ("pkg_type", "release_version".to_string()),
        ("version_code", "20800".to_string()),
        ("pc_version", DOUBAO_PC_VERSION.to_string()),
        ("doubao_pc_version", DOUBAO_PC_VERSION.to_string()),
        ("chromium_version", DOUBAO_CHROMIUM.to_string()),
        ("client_platform", "pc_client".to_string()),
        ("channel", DOUBAO_CHANNEL.to_string()),
        ("runtime", "web".to_string()),
        ("runtime_version", DOUBAO_RUNTIME_VERSION.to_string()),
        ("samantha_web", "1".to_string()),
        ("use-olympus-account", "1".to_string()),
        ("fp", device.fp.clone()),
        ("web_tab_id", device.web_tab_id.clone()),
    ];
    if include_real_aid {
        params.insert(1, ("real_aid", DOUBAO_APP_ID.to_string()));
    }
    for (name, value) in params {
        url.query_pairs_mut().append_pair(name, &value);
    }
    if include_ms_token && !device.ms_token.is_empty() {
        url.query_pairs_mut()
            .append_pair("msToken", &device.ms_token);
    }
    Ok(url)
}

async fn upload_doubao_image(
    state: &StateData,
    cookie: &str,
    csrf: Option<&str>,
    mime: &str,
    bytes: Vec<u8>,
) -> Result<Value, String> {
    let extension = match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        _ => return Err("豆包图片格式不支持".into()),
    };
    let filename = format!("image-{}.{}", uuid::Uuid::new_v4().simple(), extension);
    let device = DoubaoDevice::from_cookie(cookie);
    let part = reqwest::multipart::Part::bytes(bytes)
        .file_name(filename.clone())
        .mime_str(mime)
        .map_err(|_| "豆包图片上传类型无效".to_string())?;
    let form = reqwest::multipart::Form::new()
        .part("data", part)
        .text("file_type", extension.to_string());
    let upload_url = doubao_url("/samantha/pages/upload_image", &device, true, true)?;
    let mut request = state
        .client
        .post(upload_url)
        .header(header::COOKIE, cookie)
        .header(header::ORIGIN, "https://www.doubao.com")
        .header(header::REFERER, "https://www.doubao.com/chat/")
        .header(header::USER_AGENT, DOUBAO_UA)
        .multipart(form);
    if let Some(csrf) = csrf {
        request = request.header("x-tt-passport-csrf-token", csrf);
    }
    let uploaded: Value = request
        .send()
        .await
        .map_err(|_| "豆包图片上传连接失败".to_string())?
        .json()
        .await
        .map_err(|_| "豆包图片上传响应无效".to_string())?;
    if uploaded.get("code").and_then(Value::as_i64) != Some(0) {
        return Err("豆包图片上传未成功，请确认账号 Cookie 有效".into());
    }
    let uri = uploaded
        .pointer("/data/uri")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "豆包图片上传未返回文件标识".to_string())?;
    let file_url = doubao_url("/alice/message/get_file_url", &device, true, true)?;
    let mut request = state
        .client
        .post(file_url)
        .header(header::COOKIE, cookie)
        .header(header::ORIGIN, "https://www.doubao.com")
        .header(header::REFERER, "https://www.doubao.com/chat/")
        .header(header::USER_AGENT, DOUBAO_UA)
        .json(&json!({"uris":[uri],"type":"image","format":extension,"expire_second":3600}));
    if let Some(csrf) = csrf {
        request = request.header("x-tt-passport-csrf-token", csrf);
    }
    let urls: Value = request
        .send()
        .await
        .map_err(|_| "读取豆包图片地址失败".to_string())?
        .json()
        .await
        .map_err(|_| "豆包图片地址响应无效".to_string())?;
    if urls.get("code").and_then(Value::as_i64) != Some(0) {
        return Err("豆包未能生成图片预览地址".into());
    }
    let file = urls
        .pointer("/data/file_urls/0")
        .ok_or_else(|| "豆包未返回图片预览地址".to_string())?;
    let file_uri = file
        .get("uri")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "豆包图片响应缺少文件标识".to_string())?;
    let cdn_url = file
        .get("main_url")
        .and_then(Value::as_str)
        .filter(|value| value.starts_with("https://"))
        .ok_or_else(|| "豆包图片响应缺少安全的 HTTPS 地址".to_string())?;
    Ok(json!({"uri":file_uri,"cdnUrl":cdn_url,"name":filename,"format":extension}))
}

/// 豆包网关可以对外声明的**规范模型 id**（不含别名）。
///
/// 统一网关的 `/v1/models` 与管理面清单都读这一份，避免两处各写一张表。
pub const DOUBAO_CHAT_MODELS: &[&str] = &[
    "doubao",
    "auto",
    "doubao-think",
    "doubao-expert",
    "doubao-auto",
    "doubao-2.1-lite",
    "doubao-2.1-pro",
    "doubao-pro",
    "deepseek-v4-flash",
    "deepseek-v4-pro",
    "kimi-k3",
    "kimi-k3.1-pro",
    "kimi-k3.1-pro-fast",
    "glm-5.3",
    "glm-5.3-flash",
];

/// 某平台在统一网关里可列出的聊天模型（目前只有豆包接入统一入口）。
pub fn chat_model_ids(provider: Provider) -> &'static [&'static str] {
    match provider {
        Provider::Doubao => DOUBAO_CHAT_MODELS,
        Provider::Minimax => crate::minimax::routes::CHAT_MODELS,
        Provider::Loomy | Provider::Raccoon => &[],
    }
}

/// 归一化客户端传来的模型名：去空白、去 `doubao/` 命名空间前缀、转小写。
///
/// 统一网关 / 部分客户端会把模型名写成 `doubao/doubao-pro`；不归一化会在映射表里
/// 直接落空，回一个「模型不存在」的笼统错误。
fn normalize_doubao_model(raw: &str) -> String {
    // 先整体小写再剥离 `doubao/` 命名空间前缀：前缀大小写不敏感，
    // 客户端可能传 `Doubao/doubao-pro` 这类大写前缀。
    let lowered = raw.trim().to_ascii_lowercase();
    lowered
        .strip_prefix("doubao/")
        .map(str::to_string)
        .unwrap_or(lowered)
}

/// 构造豆包聊天请求的 `option` 段。
///
/// 工作模式（`agent_mode > 0`，即第三方模型分身）对齐桌面端：`conversation_mode=2`、
/// `mode_id=3`、`answer_with_suggest=false`、`need_deep_think=10001`；普通对话模式
/// 保留原有的思考档位。
fn doubao_chat_option(think_level: i32, agent_mode: i32, model_key: Option<&str>) -> Value {
    let work_mode = agent_mode > 0;
    let deep_think = if work_mode { 10001 } else { think_level };
    let mut option = json!({
      "send_message_scene":"", "create_time_ms":0, "collect_id":"", "is_audio":false,
      "answer_with_suggest":!work_mode, "tts_switch":false,
      "need_deep_think":deep_think,
      "click_clear_context":false, "is_regen":false,
      "unique_key":uuid::Uuid::new_v4().to_string(),
      "start_seq":0, "need_create_conversation":true,
      "conversation_init_option":{"need_ack_conversation":true},
      "action_bar_skill_id":0,
      "sse_recv_event_options":{"support_chunk_delta":true},
    });
    if work_mode {
        option["agent_mode"] = json!(agent_mode);
        option["conversation_mode"] = json!(2);
        option["mode_id"] = json!(3);
    }
    if let Some(model_key) = model_key {
        option["model_config"] = json!({"model_item_key":model_key});
        option["aggregate_params"] = json!({"model_item_key":model_key});
        option["conversation_init_ext"] =
            json!({"model_item_key":model_key,"reasoning_effort":"4","mode_id":"3"});
    }
    option
}

/// 构造请求体的 `ext` 段；`fp` 与公参里的设备指纹对齐。
fn doubao_ext(deep_think: i64, device: &DoubaoDevice) -> Value {
    json!({
      "use_deep_think": deep_think.to_string(),
      "use_submit_pipeline":"1",
      "commerce_credit_config_enable":"0",
      "sub_conv_firstmet_type":"1",
      "fp": device.fp,
    })
}

/// 失败记录落账的错误摘要：分类 + 上游业务码 + requestId + 脱敏后的消息。
fn doubao_error_summary(
    kind: &str,
    code: Option<i64>,
    message: &str,
    request_id: Option<&str>,
) -> String {
    let mut parts = vec![kind.to_string()];
    if let Some(code) = code {
        parts.push(format!("code={code}"));
    }
    if let Some(request_id) = request_id {
        parts.push(format!("requestId={request_id}"));
    }
    parts.push(runtime_log::redact(message));
    parts.join(" | ")
}

fn doubao_model_config(model: &str) -> Option<(Option<&'static str>, i32, i32)> {
    Some(match model {
        "doubao" | "doubao-fast" => (None, 0, 0),
        "doubao-think" | "doubao-reason" | "doubao-thinking" => (None, 1, 0),
        "doubao-expert" | "doubao-max" | "doubao-deep" => (None, 3, 0),
        "auto" | "doubao-auto" => (Some("9"), 1, 1),
        "doubao-2.1-lite" | "doubao-lite" => (Some("seed-lite-7b"), 1, 1),
        "doubao-2.1-pro" | "doubao-pro" => (Some("5"), 1, 1),
        "deepseek-v4-flash" => (Some("person-deepseek-v4-1-flash-261017"), 1, 1),
        "kimi-k3.1-pro" => (Some("person-kimi-k3-1-pro-261111"), 3, 1),
        "kimi-k3.1-pro-fast" => (Some("person-kimi-k3-1-pro-highspeed-261111"), 1, 1),
        "kimi-k3" => (Some("person-kimi-k3-261111"), 1, 1),
        "glm-5.3" => (Some("person-glm-5-3-261111"), 1, 1),
        "glm-5.3-flash" => (Some("person-glm-5-3-flash-261111"), 1, 1),
        "deepseek-v4-pro" => (Some("person-deepseek-v4-pro-ga-260813"), 3, 1),
        _ => return None,
    })
}

fn doubao_event_chunks(event: &Value, thinking_count: &mut usize) -> Vec<(String, bool)> {
    if let Some(text) = event.get("text").and_then(Value::as_str) {
        return vec![(text.to_string(), *thinking_count == 1)];
    }
    fn visit(value: &Value, thinking_count: &mut usize, output: &mut Vec<(String, bool)>) {
        match value {
            Value::Object(map) => {
                if let Some(text) = map.get("text").and_then(Value::as_str) {
                    output.push((text.to_string(), *thinking_count == 1));
                    return;
                }
                if map.get("block_type").and_then(Value::as_i64) == Some(10040) {
                    *thinking_count += 1;
                    return;
                }
                if map.get("block_type").and_then(Value::as_i64) == Some(10000) {
                    if let Some(text) = value
                        .pointer("/content/text_block/text")
                        .and_then(Value::as_str)
                    {
                        output.push((text.to_string(), *thinking_count == 1));
                    }
                    return;
                }
                if let Some(raw) = map.get("content").and_then(Value::as_str) {
                    if let Ok(content) = serde_json::from_str::<Value>(raw) {
                        visit(&content, thinking_count, output);
                    }
                } else {
                    for (key, child) in map {
                        if key != "text_block" {
                            visit(child, thinking_count, output);
                        }
                    }
                }
            }
            Value::Array(values) => {
                for child in values {
                    visit(child, thinking_count, output);
                }
            }
            _ => {}
        }
    }
    let mut output = Vec::new();
    visit(event, thinking_count, &mut output);
    output
}

async fn refresh_doubao_csrf(client: &reqwest::Client, cookie: &str) -> Option<String> {
    let device = DoubaoDevice::from_cookie(cookie);
    let url = doubao_url("/passport/safe/csrf_token/", &device, false, false).ok()?;
    let response = client
        .get(url)
        .header(header::COOKIE, cookie)
        .header(header::ORIGIN, "https://www.doubao.com")
        .header(header::REFERER, "https://www.doubao.com/")
        .header(header::USER_AGENT, DOUBAO_UA)
        .send()
        .await
        .ok()?;
    response
        .json::<Value>()
        .await
        .ok()?
        .pointer("/data/passport_csrf_token")
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn unsupported(message: &str) -> Response {
    (
        StatusCode::NOT_IMPLEMENTED,
        Json(json!({"error":{"message":message,"type":"unsupported_request"}})),
    )
        .into_response()
}

/// payload 是否带**非空**工具声明：`tools` 缺失 / `null` / 空数组都视为未带工具。
///
/// issue #350：纯文本对话时部分客户端仍会发 `tools: []`；旧判断只看字段是否存在，
/// 把空数组也当成工具调用，误回 501「豆包上游当前不支持工具调用」。
fn has_nonempty_tools(payload: &Value) -> bool {
    payload
        .get("tools")
        .and_then(Value::as_array)
        .is_some_and(|tools| !tools.is_empty())
}

/// 单条消息是否带工具调用：`role=tool`（工具结果）或非空 `tool_calls` 数组。
/// 缺失 / `null` / 空数组视为没有。
fn message_has_tool_call(message: &Value) -> bool {
    message.get("role").and_then(Value::as_str) == Some("tool")
        || message
            .get("tool_calls")
            .and_then(Value::as_array)
            .is_some_and(|calls| !calls.is_empty())
}
fn upstream_error() -> Response {
    (
        StatusCode::BAD_GATEWAY,
        Json(json!({"error":{"message":"连接上游失败","type":"upstream_error"}})),
    )
        .into_response()
}

/// 豆包上游错误 → 协议层错误。
///
/// 带上 `code` 与 `requestId`：前者让前端能区分「人工验证 / 登录失效 / 限流」，
/// 后者是用户找官方客服时唯一有用的线索（参考实现把它显示在账号卡片上）。
fn doubao_error(
    status: StatusCode,
    kind: &str,
    message: &str,
    code: Option<i64>,
    request_id: Option<&str>,
) -> Response {
    let mut error = json!({"message": message, "type": kind});
    if let Some(code) = code {
        error["code"] = json!(code);
    }
    if let Some(request_id) = request_id {
        error["requestId"] = json!(request_id);
    }
    (status, Json(json!({"error": error}))).into_response()
}

fn authorized(state: &StateData, headers: &HeaderMap) -> bool {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .is_some_and(|key| key.as_bytes() == state.api_key.as_bytes())
        || headers
            .get("x-api-key")
            .and_then(|h| h.to_str().ok())
            .is_some_and(|key| key.as_bytes() == state.api_key.as_bytes())
}
fn auth_error() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({"error":{"message":"Invalid API key","type":"authentication_error"}})),
    )
        .into_response()
}

pub async fn spawn_listener(
    provider: Provider,
    key: String,
) -> Result<crate::GatewayHandle, String> {
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let addr = SocketAddr::new(ip, provider.port());
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|error| format!("无法监听 {addr}：{error}"))?;
    let actual = listener.local_addr().unwrap_or(addr);
    let app = router(provider, key)?;
    let (tx, rx) = oneshot::channel();
    let join = tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = rx.await;
            })
            .await;
    });
    Ok(crate::GatewayHandle::new(actual, tx, join))
}

#[derive(Default)]
pub struct Runtime {
    handles: Mutex<std::collections::HashMap<String, crate::GatewayHandle>>,
}

impl Runtime {
    pub fn status(&self, provider: Provider) -> Result<Value, String> {
        Ok(
            json!({"provider":provider.key(),"baseUrl":format!("http://127.0.0.1:{}",provider.port()),"apiKey":api_key(provider)?,"running":self.handles.lock().unwrap().contains_key(provider.key()),"port":provider.port()}),
        )
    }
    pub async fn start(&self, provider: Provider) -> Result<Value, String> {
        if self.handles.lock().unwrap().contains_key(provider.key()) {
            return self.status(provider);
        }
        // minimax 的账号行同样来自 external_credits 账号库（provider=minimax；无凭据 = 空列表）。
        if external_credits::gateway_accounts(provider.key())?.is_empty() {
            let hint = if provider == Provider::Minimax {
                "（MiniMax 需先在 MiniMax 平台页添加账号/网页登录）"
            } else {
                ""
            };
            return Err(format!("请先在账号入口添加至少一个有效账号{hint}"));
        }
        let handle = spawn_listener(provider, api_key(provider)?).await?;
        self.handles
            .lock()
            .unwrap()
            .insert(provider.key().to_string(), handle);
        self.status(provider)
    }
    pub async fn stop(&self, provider: Provider) -> Result<Value, String> {
        let handle = self.handles.lock().unwrap().remove(provider.key());
        if let Some(handle) = handle {
            handle.shutdown().await;
        }
        self.status(provider)
    }
    /// 轮换本地 Key；网关正在运行时用新 Key 重启监听。
    ///
    /// 不重启会让「界面上的新 Key」与「实际监听用的旧 Key」分叉 ——
    /// 用户复制新 Key 调不通，还以为网关坏了。
    pub async fn rotate_key(&self, provider: Provider) -> Result<Value, String> {
        rotate_api_key(provider)?;
        let running = self.handles.lock().unwrap().contains_key(provider.key());
        if running {
            let handle = self.handles.lock().unwrap().remove(provider.key());
            if let Some(handle) = handle {
                handle.shutdown().await;
            }
            let handle = spawn_listener(provider, api_key(provider)?).await?;
            self.handles
                .lock()
                .unwrap()
                .insert(provider.key().to_string(), handle);
        }
        self.status(provider)
    }
}

static RUNTIME: OnceLock<Runtime> = OnceLock::new();
pub fn runtime() -> &'static Runtime {
    RUNTIME.get_or_init(Runtime::default)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use tower::ServiceExt;

    #[tokio::test]
    async fn provider_gateway_requires_its_own_bearer_key() {
        let app = router(Provider::Raccoon, "local-test-key".into()).unwrap();
        let denied = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/v1/models")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
        let accepted = app
            .oneshot(
                Request::builder()
                    .uri("/v1/models")
                    .header(header::AUTHORIZATION, "Bearer local-test-key")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        // No real account store is touched by this test. Reaching the account-pool
        // gate proves the correct Bearer key passed auth; the route then fails closed.
        assert_eq!(accepted.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[test]
    fn account_policy_defaults_and_accepts_only_the_two_supported_values() {
        assert_eq!(
            AccountPolicy::parse("round_robin").unwrap(),
            AccountPolicy::RoundRobin
        );
        assert_eq!(
            AccountPolicy::parse("session_switch").unwrap(),
            AccountPolicy::SessionSwitch
        );
        assert!(AccountPolicy::parse("sticky").is_err());
    }

    #[test]
    fn session_binding_reuses_account_and_successful_failover_rebinds() {
        let mut table = RaccoonSessionBindings::default();
        table.bind("session-a".into(), "account-a".into());
        assert_eq!(table.get("session-a").as_deref(), Some("account-a"));
        table.bind("session-a".into(), "account-b".into());
        assert_eq!(table.get("session-a").as_deref(), Some("account-b"));
        table.bind("session-b".into(), "account-b".into());
        assert_eq!(table.get("session-b").as_deref(), Some("account-b"));
    }

    #[test]
    fn session_binding_evicts_least_recently_used_session() {
        let mut table = RaccoonSessionBindings::default();
        for index in 0..1024 {
            table.bind(format!("session-{index}"), "account-a".into());
        }
        assert_eq!(table.get("session-0").as_deref(), Some("account-a"));
        table.bind("session-new".into(), "account-b".into());
        assert!(table.get("session-1").is_none());
        assert_eq!(table.get("session-0").as_deref(), Some("account-a"));
        assert_eq!(table.entries.len(), 1024);
    }

    #[test]
    fn doubao_sse_chunks_map_to_openai_content() {
        let mut thinking_count = 0;
        assert_eq!(
            doubao_event_chunks(&json!({"text":"hello"}), &mut thinking_count),
            vec![("hello".into(), false)]
        );
        assert!(doubao_event_chunks(&json!({"patch_op":[{"patch_value":{"content_block":[{"block_type":10040,"content":{"thinking_block":{}}}]}}]}), &mut thinking_count).is_empty());
        assert_eq!(
            doubao_event_chunks(
                &json!({"patch_op":[{"patch_value":{"content_block":[{"block_type":10000,"content":{"text_block":{"text":"reasoning"}}}]}}]}),
                &mut thinking_count
            ),
            vec![("reasoning".into(), true)]
        );
        assert!(doubao_event_chunks(&json!({"patch_op":[{"patch_value":{"content_block":[{"block_type":10040,"content":{"thinking_block":{}}}]}}]}), &mut thinking_count).is_empty());
        assert_eq!(
            doubao_event_chunks(
                &json!({"patch_op":[{"patch_value":{"content_block":[{"block_type":10000,"content":{"text_block":{"text":"answer"}}}]}}]}),
                &mut thinking_count
            ),
            vec![("answer".into(), false)]
        );
    }

    #[test]
    fn doubao_model_ids_map_only_to_verified_upstream_keys() {
        assert_eq!(doubao_model_config("doubao-think"), Some((None, 1, 0)));
        assert_eq!(
            doubao_model_config("deepseek-v4-flash"),
            Some((Some("person-deepseek-v4-1-flash-261017"), 1, 1))
        );
        assert_eq!(doubao_model_config("made-up-model"), None);
    }

    #[test]
    fn normalize_doubao_model_strips_prefix_and_lowercases() {
        assert_eq!(normalize_doubao_model(" Doubao/doubao-pro "), "doubao-pro");
        assert_eq!(normalize_doubao_model("DOUBAO-THINK"), "doubao-think");
        assert_eq!(normalize_doubao_model("auto"), "auto");
    }

    #[test]
    fn doubao_device_fingerprint_is_stable_and_distinct() {
        let a = DoubaoDevice::from_cookie("sessionid=aaa; msToken=mt123");
        let a2 = DoubaoDevice::from_cookie("sessionid=aaa; msToken=mt123");
        let b = DoubaoDevice::from_cookie("sessionid=bbb; msToken=mt456");
        assert_eq!(a.device_id, a2.device_id);
        assert_eq!(a.web_id, a2.web_id);
        assert_eq!(a.fp, format!("verify_{}", a.device_id));
        assert_eq!(a.ms_token, "mt123");
        assert_ne!(a.device_id, b.device_id);
        assert_ne!(a.web_tab_id, b.web_tab_id);
    }

    #[test]
    fn doubao_url_carries_public_params_and_ms_token() {
        let device = DoubaoDevice::from_cookie("sessionid=aaa; msToken=mt123");
        let url = doubao_url("/chat/completion", &device, true, true).unwrap();
        let pairs: Vec<(String, String)> = url
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        assert!(pairs.contains(&("aid".into(), "1044603".into())));
        assert!(pairs.contains(&("real_aid".into(), "1044603".into())));
        assert!(pairs.contains(&("fp".into(), device.fp.clone())));
        assert!(pairs.contains(&("device_id".into(), device.device_id.clone())));
        assert!(pairs.contains(&("web_id".into(), device.web_id.clone())));
        assert!(pairs.contains(&("msToken".into(), "mt123".into())));
        assert!(pairs.contains(&("chromium_version".into(), DOUBAO_CHROMIUM.into())));
        assert!(pairs.contains(&("channel".into(), DOUBAO_CHANNEL.into())));

        let csrf = doubao_url("/passport/safe/csrf_token/", &device, false, false).unwrap();
        let csrf_pairs: Vec<String> = csrf.query_pairs().map(|(k, _)| k.into_owned()).collect();
        assert!(!csrf_pairs.contains(&"real_aid".to_string()));
        assert!(!csrf_pairs.contains(&"msToken".to_string()));
    }

    #[test]
    fn doubao_chat_option_work_mode_flags_match_desktop_client() {
        let work = doubao_chat_option(1, 1, Some("person-kimi-k3-261111"));
        assert_eq!(work["agent_mode"], json!(1));
        assert_eq!(work["conversation_mode"], json!(2));
        assert_eq!(work["mode_id"], json!(3));
        assert_eq!(work["answer_with_suggest"], json!(false));
        assert_eq!(work["need_deep_think"], json!(10001));
        assert_eq!(
            work["model_config"]["model_item_key"],
            json!("person-kimi-k3-261111")
        );

        let plain = doubao_chat_option(1, 0, None);
        assert!(plain.get("agent_mode").is_none());
        assert!(plain.get("conversation_mode").is_none());
        assert_eq!(plain["answer_with_suggest"], json!(true));
        assert_eq!(plain["need_deep_think"], json!(1));
    }

    #[test]
    fn doubao_error_summary_keeps_kind_code_request_id_and_redacts_message() {
        let summary = doubao_error_summary(
            "account_login_required",
            Some(710012001),
            "Bearer abc123 凭据失效",
            Some("logid-1"),
        );
        assert!(
            summary.starts_with("account_login_required | code=710012001 | requestId=logid-1 |")
        );
        assert!(!summary.contains("abc123"));
    }

    #[test]
    fn doubao_chat_model_catalog_entries_are_all_mapped() {
        // 目录（/v1/models 与报错可用列表）里的每个名字都必须能落到请求映射，
        // 否则用户在模型列表里看到、选中后却收到「未映射」错误。
        for model in DOUBAO_CHAT_MODELS {
            assert!(
                doubao_model_config(model).is_some(),
                "目录模型 {model} 缺少 doubao_model_config 映射"
            );
        }
        // issue #319 明确提到客户端会请求 `auto`，它必须在目录里。
        assert!(DOUBAO_CHAT_MODELS.contains(&"auto"));
    }

    #[test]
    fn doubao_ext_carries_device_fp_and_work_mode_deep_think() {
        let device = DoubaoDevice::from_cookie("sessionid=aaa");
        let ext = doubao_ext(10001, &device);
        assert_eq!(ext["fp"], json!(device.fp));
        assert_eq!(ext["use_deep_think"], json!("10001"));
        assert_eq!(ext["use_submit_pipeline"], json!("1"));

        let plain = doubao_ext(1, &device);
        assert_eq!(plain["use_deep_think"], json!("1"));
    }

    #[test]
    fn raccoon_model_catalog_names_are_extracted_without_duplicates() {
        let mut ids = Vec::new();
        collect_raccoon_models(
            &json!({"data":{"categories":[{"models":[{"name":"sn-glm-5-3"},{"model_name":"sn-kimi-k3"},{"id":"sn-glm-5-3"}]}]}}),
            &mut ids,
        );
        ids.sort();
        ids.dedup();
        assert_eq!(ids, vec!["sn-glm-5-3", "sn-kimi-k3"]);
    }

    fn raccoon_header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
        headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn raccoon_test_account(id: &str) -> external_credits::GatewayAccount {
        external_credits::GatewayAccount {
            id: id.to_string(),
            provider: "raccoon".to_string(),
            name: "测试账号".to_string(),
            credential: "test-token".to_string(),
            refresh_credential: String::new(),
            enabled: true,
            state: "ready".to_string(),
            failure_at: None,
            verification_restored: false,
            auto_checkin: false,
        }
    }

    /// issue #348：聊天转发必须呈现官方桌面客户端身份，不能再带浏览器/网关那套
    /// 自相矛盾的标识（Origin / Referer / 伪造 UA / 设备 id），否则触发 200109。
    #[test]
    fn raccoon_desktop_headers_present_official_identity_and_no_web_markers() {
        let headers = raccoon_desktop_headers("Bearer abc123");

        assert_eq!(
            raccoon_header_value(&headers, "Authorization"),
            Some("Bearer abc123")
        );
        assert_eq!(
            raccoon_header_value(&headers, "User-Agent"),
            Some("AsyncOpenAI/Python 2.8.0")
        );
        assert_eq!(
            raccoon_header_value(&headers, "X-Client-Channel"),
            Some("official")
        );
        assert_eq!(
            raccoon_header_value(&headers, "X-Client-Name"),
            Some("@raccoon/office-desktop")
        );
        assert_eq!(
            raccoon_header_value(&headers, "X-Client-Version"),
            Some("v1.2.9")
        );
        let platform = raccoon_header_value(&headers, "X-Client-Platform").unwrap();
        assert!(platform.starts_with("desktop-"), "平台头形态：{platform}");
        assert_eq!(
            raccoon_header_value(&headers, "X-Stainless-Lang"),
            Some("python")
        );
        assert_eq!(
            raccoon_header_value(&headers, "X-Stainless-Package-Version"),
            Some("2.8.0")
        );
        assert_eq!(
            raccoon_header_value(&headers, "X-Stainless-Runtime"),
            Some("CPython")
        );

        // 旧的浏览器端 / 伪造标识一律不得出现在上游请求上。
        for banned in [
            "Origin",
            "Referer",
            "X-Client-Device-Id",
            "X-Raccoon-Language",
        ] {
            assert!(
                raccoon_header_value(&headers, banned).is_none(),
                "上游请求不应再带 {banned}"
            );
        }
        assert_ne!(
            raccoon_header_value(&headers, "User-Agent"),
            Some("office-raccoon/1.0.0")
        );

        // 裸 token（不带 Bearer 前缀）也应被正确规整，不能拼出双重前缀。
        let bare = raccoon_desktop_headers("xyz");
        assert_eq!(
            raccoon_header_value(&bare, "Authorization"),
            Some("Bearer xyz")
        );
    }

    /// 会话 id 同一段对话内稳定、跨对话变化；轮次 id 每轮新生成；两者都是 UUID。
    #[test]
    fn raccoon_conversation_ids_are_stable_per_session_and_fresh_per_turn() {
        let account = raccoon_test_account("acc-1");
        let body_a = json!({"messages":[
            {"role":"user","content":"你好"},
            {"role":"assistant","content":"你好，有什么可以帮你？"},
            {"role":"user","content":"继续"}
        ]});
        let body_b =
            json!({"messages":[{"role":"user","content":"你好"},{"role":"user","content":"继续"}]});
        let body_c = json!({"messages":[{"role":"user","content":"别的问题"}]});

        let headers_a = raccoon_conversation_headers(&account, &body_a);
        let headers_a2 = raccoon_conversation_headers(&account, &body_a);
        let headers_b = raccoon_conversation_headers(&account, &body_b);
        let headers_c = raccoon_conversation_headers(&account, &body_c);

        let session = |h: &[(String, String)]| {
            raccoon_header_value(h, "X-RACCOON-Session-ID")
                .unwrap()
                .to_string()
        };
        let turn = |h: &[(String, String)]| {
            raccoon_header_value(h, "X-RACCOON-Turn-ID")
                .unwrap()
                .to_string()
        };

        assert_eq!(
            session(&headers_a),
            session(&headers_a2),
            "同一会话 session id 稳定"
        );
        assert_eq!(
            session(&headers_a),
            session(&headers_b),
            "首条用户消息相同即同一会话"
        );
        assert_ne!(
            session(&headers_a),
            session(&headers_c),
            "不同对话 session id 不同"
        );

        assert_ne!(turn(&headers_a), turn(&headers_a2), "轮次 id 每轮新生成");

        for id in [session(&headers_a), turn(&headers_a)] {
            assert!(uuid::Uuid::parse_str(&id).is_ok(), "{id} 不是 UUID");
        }
    }

    /// issue #350：空 `tools: []` / `null` 不应被判成工具调用（误回 501）。
    #[test]
    fn empty_tools_and_tool_calls_are_not_tool_messages() {
        let no_tools = json!({"messages": []});
        assert!(!has_nonempty_tools(&no_tools));
        assert!(!has_nonempty_tools(&json!({"tools": null})));
        assert!(!has_nonempty_tools(&json!({"tools": []})));
        assert!(has_nonempty_tools(
            &json!({"tools": [{"type": "function", "function": {"name": "x"}}]})
        ));

        let user = json!({"role": "user", "content": "hi"});
        assert!(!message_has_tool_call(&user));
        let empty_calls = json!({"role": "assistant", "tool_calls": []});
        assert!(!message_has_tool_call(&empty_calls));
        let null_calls = json!({"role": "assistant", "tool_calls": null});
        assert!(!message_has_tool_call(&null_calls));
        let tool_result = json!({"role": "tool", "tool_call_id": "call_1", "content": "ok"});
        assert!(message_has_tool_call(&tool_result));
        let real_calls = json!({"role": "assistant", "tool_calls": [{"id": "call_1"}]});
        assert!(message_has_tool_call(&real_calls));
    }

    // -----------------------------------------------------------------------
    // Loomy / 非豆包换号策略回归测试（冷却、原号重试、最佳错误优先、账本与日志）
    // -----------------------------------------------------------------------

    fn rotation_test_lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    struct IsolatedHome {
        dir: PathBuf,
        prev: Option<std::ffi::OsString>,
        _guard: std::sync::MutexGuard<'static, ()>,
    }

    impl IsolatedHome {
        fn new(tag: &str) -> Self {
            let guard = rotation_test_lock();
            let dir = std::env::temp_dir().join(format!(
                "buddy-switch-ext-rotation-{tag}-{}-{}",
                std::process::id(),
                uuid::Uuid::new_v4().simple()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            let prev = std::env::var_os(buddy_switch_core::modules::config::BUDDY_SWITCH_HOME_ENV);
            std::env::set_var(
                buddy_switch_core::modules::config::BUDDY_SWITCH_HOME_ENV,
                &dir,
            );
            Self {
                dir,
                prev,
                _guard: guard,
            }
        }
    }

    impl Drop for IsolatedHome {
        fn drop(&mut self) {
            match &self.prev {
                Some(value) => std::env::set_var(
                    buddy_switch_core::modules::config::BUDDY_SWITCH_HOME_ENV,
                    value,
                ),
                None => {
                    std::env::remove_var(buddy_switch_core::modules::config::BUDDY_SWITCH_HOME_ENV)
                }
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn loomy_test_state() -> StateData {
        StateData {
            provider: Provider::Loomy,
            api_key: Arc::new("sk-test-key".to_string()),
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
            cursor: Arc::new(AtomicUsize::new(0)),
            account_policy: Arc::new(std::sync::RwLock::new(AccountPolicy::RoundRobin)),
            session_bindings: Arc::new(Mutex::new(RaccoonSessionBindings::default())),
            cooldowns: Arc::new(Mutex::new(HashMap::new())),
            chat_url_override: None,
        }
    }

    fn loomy_test_account(id: &str, phone: &str, token: &str) -> external_credits::GatewayAccount {
        external_credits::GatewayAccount {
            id: id.to_string(),
            provider: "loomy".to_string(),
            name: format!("Loomy {phone}"),
            credential: token.to_string(),
            refresh_credential: String::new(),
            enabled: true,
            state: "ready".to_string(),
            failure_at: None,
            verification_restored: false,
            auto_checkin: false,
        }
    }

    /// 极简 HTTP mock server：对每个请求用 `plan` 闭包根据 (credential, 第几次打到该 token)
    /// 返回 (status, content_type, body)。返回服务地址和调用记录句柄。
    struct MockUpstream {
        addr: SocketAddr,
        calls: Arc<Mutex<Vec<(String, String)>>>,
        handle: tokio::task::JoinHandle<()>,
    }

    async fn spawn_mock_upstream<F>(plan: F) -> MockUpstream
    where
        F: Fn(&str, usize) -> (u16, String) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let calls: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let calls_clone = calls.clone();
        let plan = Arc::new(plan);
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let calls = calls_clone.clone();
                let plan = plan.clone();
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let header_end = loop {
                        let Ok(n) = socket.read(&mut chunk).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break pos + 4;
                        }
                        if buf.len() > 64 * 1024 {
                            return;
                        }
                    };
                    let headers_str = String::from_utf8_lossy(&buf[..header_end]).to_string();
                    let content_length: usize = headers_str
                        .lines()
                        .find_map(|line| {
                            let (k, v) = line.split_once(':')?;
                            if k.trim().eq_ignore_ascii_case("content-length") {
                                v.trim().parse().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    while buf.len() < header_end + content_length {
                        let Ok(n) = socket.read(&mut chunk).await else {
                            break;
                        };
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    let token = headers_str
                        .lines()
                        .find_map(|line| {
                            let (k, v) = line.split_once(':')?;
                            if k.trim().eq_ignore_ascii_case("token") {
                                Some(v.trim().to_string())
                            } else {
                                None
                            }
                        })
                        .unwrap_or_default();
                    let attempt_index = {
                        let mut records = calls.lock().unwrap();
                        records.push((token.clone(), headers_str.clone()));
                        records.iter().filter(|(t, _)| t == &token).count()
                    };
                    let (status, body) = plan(&token, attempt_index);
                    let reason = match status {
                        200 => "OK",
                        401 => "Unauthorized",
                        402 => "Payment Required",
                        429 => "Too Many Requests",
                        _ => "Error",
                    };
                    let resp = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        MockUpstream {
            addr,
            calls,
            handle,
        }
    }

    impl MockUpstream {
        fn url(&self) -> String {
            format!("http://{}/chat/completions", self.addr)
        }
        fn token_hits(&self) -> Vec<String> {
            self.calls
                .lock()
                .unwrap()
                .iter()
                .map(|(t, _)| t.clone())
                .collect()
        }
        fn stop(self) {
            self.handle.abort();
        }
    }

    const OK_SSE: &str = "data: {\"id\":\"chatcmpl-1\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"hi\"},\"finish_reason\":null}]}\n\ndata: [DONE]\n\n";
    const ERR_402: &str = "{\"error\":{\"message\":\"积分余额不足，请获取积分后再试\",\"type\":\"insufficient_quota\",\"code\":402}}";
    const ERR_429: &str = "{\"error\":{\"message\":\"模型服务当前繁忙，请稍候\",\"type\":\"rate_limit_error\",\"code\":429}}";

    #[test]
    fn cooldown_durations_match_policy() {
        let now = 1_000_000i64;
        // 429：15s 起步，指数退避，上限 120s
        assert_eq!(
            compute_cooldown_until(now, RotationCooldownKind::RateLimit, 1) - now,
            15_000
        );
        assert_eq!(
            compute_cooldown_until(now, RotationCooldownKind::RateLimit, 2) - now,
            30_000
        );
        assert_eq!(
            compute_cooldown_until(now, RotationCooldownKind::RateLimit, 3) - now,
            60_000
        );
        assert_eq!(
            compute_cooldown_until(now, RotationCooldownKind::RateLimit, 99) - now,
            RATE_LIMIT_COOLDOWN_MAX_MS
        );
        // 402：长冷却 2 小时
        assert_eq!(
            compute_cooldown_until(now, RotationCooldownKind::QuotaExhausted, 1) - now,
            2 * 60 * 60 * 1000
        );
        // 失败优先级：429 最优先，401/403 最后
        assert!(
            failure_priority(StatusCode::TOO_MANY_REQUESTS)
                < failure_priority(StatusCode::BAD_GATEWAY)
        );
        assert!(
            failure_priority(StatusCode::BAD_GATEWAY)
                < failure_priority(StatusCode::PAYMENT_REQUIRED)
        );
        assert!(
            failure_priority(StatusCode::PAYMENT_REQUIRED)
                < failure_priority(StatusCode::UNAUTHORIZED)
        );
        assert!(
            failure_priority(StatusCode::FORBIDDEN)
                > failure_priority(StatusCode::PAYMENT_REQUIRED)
        );
    }

    async fn post_chat_via_router(
        app: &Router,
        payload: &Value,
    ) -> (StatusCode, axum::http::HeaderMap, String) {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt;
        let req = Request::builder()
            .method("POST")
            .uri("/v1/chat/completions")
            .header("authorization", "Bearer sk-test-key")
            .header("content-type", "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let headers = resp.headers().clone();
        let bytes = axum::body::to_bytes(resp.into_body(), 65536).await.unwrap();
        (status, headers, String::from_utf8_lossy(&bytes).to_string())
    }

    /// 在隔离 HOME 的 `external_credit_accounts.json` 写入一组测试账号。
    fn seed_external_accounts(home_dir: &PathBuf, specs: &[(&str, &str, &str)]) {
        let rows: Vec<Value> = specs
            .iter()
            .map(|(id, name, token)| json!({
                "id": id, "provider": "loomy", "name": name, "credential": token,
                "refreshCredential": "", "remaining": 5000, "dailyRemaining": 5000, "updatedAt": 1,
                "lastError": null, "enabled": true, "state": "ready", "upstreamCode": null,
                "failureAt": null, "lastRequestId": null, "verificationRestored": false,
                "autoCheckin": true, "deletedAt": null
            }))
            .collect();
        let store_path = home_dir
            .join(".buddy-switch")
            .join("external_credit_accounts.json");
        std::fs::create_dir_all(store_path.parent().unwrap()).unwrap();
        std::fs::write(store_path, json!({ "accounts": rows }).to_string()).unwrap();
    }

    #[tokio::test]
    async fn quota_exhausted_402_is_cooled_and_skipped_next_request() {
        let home = IsolatedHome::new("402-cooldown-e2e");
        let upstream = spawn_mock_upstream(|token, _| match token {
            "tok-bad" => (402, ERR_402.to_string()),
            _ => (200, OK_SSE.to_string()),
        })
        .await;

        // 注意轮询 cursor 从 0 开始：账户列表 [good, bad] 时第一个请求起点 0 先打 good。
        // 为了确定性地先撞到 bad，把 bad 放在列表首位，第二个请求 cursor=1 会按 (1)%filtered 重算。
        seed_external_accounts(
            &home.dir,
            &[
                ("id-bad", "Loomy 186****9033", "tok-bad"),
                ("id-good", "Loomy 166****8046", "tok-good"),
            ],
        );
        let app = router_with_chat_url(
            Provider::Loomy,
            "sk-test-key".to_string(),
            Some(upstream.url()),
        )
        .unwrap();

        let payload =
            json!({"model":"m","stream":false,"messages":[{"role":"user","content":"hi"}]});
        // 请求 1：起点 index=0 → [bad, good]，bad 返回 402 后被冷却，good 返回 200
        let (s1, _, _) = post_chat_via_router(&app, &payload).await;
        assert_eq!(s1, StatusCode::OK);
        assert_eq!(
            upstream.token_hits(),
            vec!["tok-bad".to_string(), "tok-good".to_string()]
        );

        // 请求 2：cursor=1，但候选池已剔除冷却中的 bad（只剩 good，len=1，1%1=0 仍选 good）
        // 连续发 3 次，确认 bad 再没被碰过。
        for _ in 0..3 {
            let (s, _, _) = post_chat_via_router(&app, &payload).await;
            assert_eq!(s, StatusCode::OK);
        }
        let after_bad = upstream
            .token_hits()
            .iter()
            .filter(|t| *t == "tok-bad")
            .count();
        assert_eq!(after_bad, 1, "402 冷却中的坏号不得被后续请求再次调用");

        // 账本中成功的那条请求也带上了 attempts（含前面的 402 失败记录）
        let usage_raw = std::fs::read_to_string(
            home.dir
                .join(".buddy-switch")
                .join("external_gateway_usage.json"),
        )
        .unwrap();
        let usage: Vec<Value> = serde_json::from_str(&usage_raw).unwrap();
        let first_row = &usage[0];
        let row_attempts = first_row
            .get("attempts")
            .and_then(Value::as_array)
            .expect("attempts 字段存在");
        assert_eq!(row_attempts.len(), 2);
        assert_eq!(row_attempts[0]["status"], json!(402));
        assert_eq!(row_attempts[1]["status"], json!(200));

        upstream.stop();
    }

    #[tokio::test]
    async fn all_accounts_in_cooldown_falls_back_instead_of_503() {
        let home = IsolatedHome::new("pool-empty-fallback-e2e");
        let upstream = spawn_mock_upstream(|_, _| (200, OK_SSE.to_string())).await;

        seed_external_accounts(&home.dir, &[("id-1", "Loomy 166****8046", "tok-1")]);
        // 第一次请求：首发 429 + 原号重试 429 = 2 次 429，唯一账号进入 15s 冷却；
        // 第二次请求若没有池空兜底会直接返回 503 account_unavailable，这里期望兜底放行后拿到 200。
        upstream.stop();
        let always_429_then_ok = spawn_mock_upstream(|_, idx| {
            // 第一次请求：首发 429 + 原号重试 429 = 2 次 429，账号进入冷却；
            // 第二次请求（fallback 放行）：第 3 次返回 200
            if idx <= 2 {
                (429, ERR_429.to_string())
            } else {
                (200, OK_SSE.to_string())
            }
        })
        .await;
        let app = router_with_chat_url(
            Provider::Loomy,
            "sk-test-key".to_string(),
            Some(always_429_then_ok.url()),
        )
        .unwrap();

        let payload =
            json!({"model":"m","stream":false,"messages":[{"role":"user","content":"hi"}]});
        let (s1, _, _) = post_chat_via_router(&app, &payload).await;
        assert_eq!(s1, StatusCode::TOO_MANY_REQUESTS, "只有 429 号时应返回 429");

        let (s2, _, _) = post_chat_via_router(&app, &payload).await;
        assert_eq!(
            s2,
            StatusCode::OK,
            "账号已在冷却中时不得返回 503 掐死请求，必须兜底放行再试一次"
        );

        always_429_then_ok.stop();
    }

    #[tokio::test]
    async fn unauthorized_401_persists_needs_login_state() {
        let home = IsolatedHome::new("401-persist");
        // 用 core 公开接口无法直接种入带 id 的记录（私有 store 字段），改为直接写 store 文件
        // external_credit_accounts.json 的 schema（与 core 测试一致）。
        let store_path = home
            .dir
            .join(".buddy-switch")
            .join("external_credit_accounts.json");
        std::fs::create_dir_all(store_path.parent().unwrap()).unwrap();
        std::fs::write(&store_path, json!({
            "accounts": [
                {"id":"id-401","provider":"loomy","name":"Loomy 186****9033","credential":"tok-401",
                 "refreshCredential":"","remaining":5000,"dailyRemaining":5000,"updatedAt":1,
                 "lastError":null,"enabled":true,"state":"ready","upstreamCode":null,
                 "failureAt":null,"lastRequestId":null,"verificationRestored":false,
                 "autoCheckin":true,"deletedAt":null}
            ]
        }).to_string()).unwrap();

        let upstream = spawn_mock_upstream(|_, _| {
            (
                401,
                "{\"error\":{\"message\":\"token expired\",\"code\":401}}".to_string(),
            )
        })
        .await;
        let state = loomy_test_state();
        let acc = loomy_test_account("id-401", "186****9033", "tok-401");
        let payload = json!({"model":"m","messages":[{"role":"user","content":"hi"}]});
        let resp = run_non_doubao_rotation(
            &state,
            vec![&acc],
            RotationParams {
                session_key: None,
                upstream_payload: payload.clone().clone(),
                protocol: Protocol::OpenAi,
                model: "m".to_string(),
                client_stream: true,
                original_request: payload.clone(),
                url: upstream.url(),
                retry_delay_ms: 0,
                rotation_budget: Duration::from_secs(10),
                codex: Mode::Off,
            },
        )
        .await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        // 内存表+持久表都同步更新：gateway_accounts 重新读盘后 routable=false
        let after = external_credits::gateway_accounts("loomy").unwrap();
        assert_eq!(after.len(), 1);
        assert_eq!(
            after[0].state, "needs_login",
            "401 必须持久化为 needs_login"
        );
        assert!(
            !external_credits::gateway_account_routable(
                &after[0],
                chrono::Utc::now().timestamp_millis()
            ),
            "needs_login 账号不得再参与选号"
        );

        // 账本里记录了这次失败尝试
        let usage = std::fs::read_to_string(
            home.dir
                .join(".buddy-switch")
                .join("external_gateway_usage.json"),
        )
        .unwrap();
        assert!(
            usage.contains("\"attempts\""),
            "账本必须含 attempts 字段: {usage}"
        );
        assert!(usage.contains("id-401"));

        upstream.stop();
    }

    #[tokio::test]
    async fn rate_limit_429_retries_same_account_once_before_rotating() {
        let _home = IsolatedHome::new("429-in-place");
        let upstream = spawn_mock_upstream(|_token, attempt_idx| {
            if attempt_idx == 1 {
                (429, ERR_429.to_string())
            } else {
                (200, OK_SSE.to_string())
            }
        })
        .await;

        let state = loomy_test_state();
        let a1 = loomy_test_account("id-a", "166****8046", "tok-a");
        let a2 = loomy_test_account("id-b", "150****4725", "tok-b");
        let payload = json!({"model":"m","messages":[{"role":"user","content":"hi"}]});
        let resp = run_non_doubao_rotation(
            &state,
            vec![&a1, &a2],
            RotationParams {
                session_key: None,
                upstream_payload: payload.clone().clone(),
                protocol: Protocol::OpenAi,
                model: "m".to_string(),
                client_stream: true,
                original_request: payload.clone(),
                url: upstream.url(),
                retry_delay_ms: 0,
                rotation_budget: Duration::from_secs(10),
                codex: Mode::Off,
            },
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        // 第一个账号第 1 次 429，原地重试第 2 次 200 成功，不再碰第二个账号
        assert_eq!(
            upstream.token_hits(),
            vec!["tok-a".to_string(), "tok-a".to_string()]
        );
        upstream.stop();
    }

    #[tokio::test]
    async fn all_failed_prefers_429_over_402_regardless_of_order() {
        let _home = IsolatedHome::new("best-err");
        let upstream = spawn_mock_upstream(|token, _| match token {
            "tok-quota" => (402, ERR_402.to_string()),
            _ => (429, ERR_429.to_string()),
        })
        .await;

        let state = loomy_test_state();
        let quota = loomy_test_account("id-quota", "186****9033", "tok-quota");
        let busy1 = loomy_test_account("id-busy1", "166****8046", "tok-busy1");
        let busy2 = loomy_test_account("id-busy2", "150****4725", "tok-busy2");
        let payload = json!({"model":"m","messages":[{"role":"user","content":"hi"}]});

        // 场景 1：402 排在最后，最终也不能返回 402
        let resp = run_non_doubao_rotation(
            &state,
            vec![&busy1, &busy2, &quota],
            RotationParams {
                session_key: None,
                upstream_payload: payload.clone().clone(),
                protocol: Protocol::OpenAi,
                model: "m".to_string(),
                client_stream: true,
                original_request: payload.clone(),
                url: upstream.url(),
                retry_delay_ms: 0,
                rotation_budget: Duration::from_secs(10),
                codex: Mode::Off,
            },
        )
        .await;
        assert_eq!(
            resp.status(),
            StatusCode::TOO_MANY_REQUESTS,
            "429 必须优先于 402 返回"
        );
        let hdr = resp
            .headers()
            .get("x-buddy-attempts")
            .unwrap()
            .to_str()
            .unwrap();
        assert!(
            hdr.contains("402") && hdr.contains("429"),
            "响应头应含每次尝试: {hdr}"
        );
        let bytes = axum::body::to_bytes(resp.into_body(), 65536).await.unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            text.contains("模型服务当前繁忙"),
            "错误体也应是 429 的文案: {text}"
        );

        upstream.stop();
    }

    #[test]
    fn pool_empty_fallback_keeps_persistently_routable_accounts() {
        let cooldowns = Mutex::new(HashMap::new());
        let now = chrono::Utc::now().timestamp_millis();
        apply_memory_cooldown(&cooldowns, "acc-1", RotationCooldownKind::RateLimit, now);
        assert!(is_in_memory_cooldown(&cooldowns, "acc-1", now));
        assert!(!is_in_memory_cooldown(
            &cooldowns,
            "acc-1",
            now + RATE_LIMIT_COOLDOWN_BASE_MS + 1
        ));
        clear_memory_cooldown(&cooldowns, "acc-1");
        assert!(!is_in_memory_cooldown(&cooldowns, "acc-1", now));
    }
}
