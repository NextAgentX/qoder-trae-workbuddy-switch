//! 小浣熊「网页登录授权」——官方桌面客户端自己的登录链路（browser-authorize + loopback）。
//!
//! ## 为什么需要它
//!
//! 本仓的小浣熊账号此前只能**手工粘贴** `xhx_token` / 整段 Cookie：用户要打开浏览器
//! DevTools、找到请求头、复制、再粘回来。网页登录授权把这一步换成「点按钮 → 在浏览器里
//! 登录 → 回来即完成」，且凭据**不经过前端**：换码在 Rust 侧完成，token 直接落账号库。
//!
//! ## 链路（协议事实，来自参考实现对官方客户端的实测）
//!
//! 1. 本机起一个**只绑 `127.0.0.1` 随机端口**的一次性接收器，路径固定 `/auth/callback`；
//! 2. 生成 64 位十六进制 `state`（CSRF，公开值，回来时做常量时间比对）；
//! 3. 在系统浏览器打开
//!    `https://xiaohuanxiong.com/authorize?login_source=desktop&appname=…&desktop_callback=loopback&redirect=<回调>&state=<state>`；
//! 4. 用户**在网页里**登录并同意（手机号 / 微信扫码都在官方页面上，与已下线的 `/login/mp` 无关）；
//! 5. 服务端按 `redirect` 把**一次性** `authorization_code` 跳回本机接收器；
//! 6. 接收器按七条规则校验后拿到 code，`POST /api/web/auth/v1/login_with_authorization_code` 换 token；
//! 7. 成功门与官方一致：`access_token` 非空，且 **IAM 型令牌**（`iss` 以 `/iam` 结尾）校验
//!    `iss/sub/exp`，**非 IAM 型**必须带 `refresh_token`（否则是无法续期的半对凭据，拒收）。
//!
//! ## 接收器的七条规则（缺一条就是一个凭据换码洞）
//!
//! 1. 只接受 `GET`；
//! 2. `Host` 必须等于 `127.0.0.1:<port>`（自等，挡 DNS rebinding）；
//! 3. 源地址必须是回环；
//! 4. `Origin` 在场时必须等于授权源 `https://xiaohuanxiong.com`；
//! 5. `Sec-Fetch-Dest` 在场时必须是 `document`；
//! 6. 路径恰为 `/auth/callback`、无 `#`、query 键**只允许** `code` / `state` 且各一次；
//! 7. `state` 64 位十六进制 + 常量时间比对；`code` 非空、≤ 4096 字节、无控制字符。
//!
//! 另外**一次性**：回调被收下后接收器**立即关闭**（端口释放），后续投递直接连接失败——
//! 上游的授权码是一次性凭据，本机不再提供第二次换码机会。
//!
//! ## 失败口径
//!
//! 拒绝响应只带**规则名**（`rejected: host`），绝不回显 code（code 是凭据形状的字符串）。
//! 结果经 [`poll`] 返回给界面：`pending` / `done` / `failed` / `canceled` / `expired`。
//! 换码失败不撤销已发出的 200（浏览器那一侧显示「授权完成」是诚实的——授权确实完成了，
//! 只是换码失败），但界面会显示可执行的原因。
//!
//! @module

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::external_credits;

/// 授权页主机（官方网页）。
pub const AUTHORIZE_ORIGIN: &str = "https://xiaohuanxiong.com";
/// 换码端点（网关 web-auth 族）。
const EXCHANGE_URL: &str =
    "https://xiaohuanxiong.com/api/web/auth/v1/login_with_authorization_code";
/// 授权页路径。
const AUTHORIZE_PATH: &str = "/authorize";
/// 接收器回调路径——由官方页面固定。
const CALLBACK_PATH: &str = "/auth/callback";
/// 同意页展示的应用名（官方客户端自己的字面量；实测走通过的那个）。
const APPNAME: &str = "办公小浣熊客户端";
/// 「授权码未知 / 过期 / 已使用」的信封码（实测值）。
const CODE_NOT_FOUND: i64 = 200035;
/// 等待用户完成网页登录的窗口（官方 loopback 的默认值，5 分钟）。
const AUTHORIZE_TIMEOUT: Duration = Duration::from_secs(300);
/// 终态在内存里保留多久（过后 `poll` 返回 `unknown`）。
const SESSION_KEEP_MS: i64 = 10 * 60 * 1000;
/// 请求头上限（挡畸形/滥用；正常回调 < 2 KiB）。
const MAX_HEADER_BYTES: usize = 16 * 1024;
/// 授权码上限（官方规则一致）。
const MAX_CODE_LEN: usize = 4096;

#[derive(Clone, Debug)]
enum Outcome {
    Pending,
    Done { account_id: String },
    Failed { reason: String },
    Canceled,
    Expired,
}

struct Session {
    created_ms: i64,
    cancel: Arc<AtomicBool>,
    outcome: Arc<Mutex<Outcome>>,
}

fn sessions() -> &'static Mutex<HashMap<String, Session>> {
    static SESSIONS: OnceLock<Mutex<HashMap<String, Session>>> = OnceLock::new();
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 清掉过期终态（`pending` 由任务自己的超时收尾；这里只兜「任务被丢弃」的极端情形）。
fn prune_sessions() {
    let now = chrono::Utc::now().timestamp_millis();
    let mut guard = sessions().lock().unwrap_or_else(|e| e.into_inner());
    guard.retain(|_, session| {
        let pending = matches!(
            *session.outcome.lock().unwrap_or_else(|e| e.into_inner()),
            Outcome::Pending
        );
        pending || now - session.created_ms < SESSION_KEEP_MS
    });
}

/// 发起一次网页登录授权。
///
/// 返回 `{ loginId, authorizeUrl, port, expiresIn }`：前端负责把 `authorizeUrl`
/// 交给系统浏览器（桌面端走 opener 插件，webui 走新标签页），随后按 `loginId` 轮询 [`poll`]。
pub async fn start() -> Result<Value, String> {
    prune_sessions();
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .await
        .map_err(|error| format!("无法在本机回环端口上监听：{error}"))?;
    let port = listener
        .local_addr()
        .map_err(|error| format!("读取监听端口失败：{error}"))?
        .port();
    let state = random_state();
    let authorize_url = build_authorize_url(port, &state);
    let login_id = uuid::Uuid::new_v4().to_string();
    let cancel = Arc::new(AtomicBool::new(false));
    let outcome = Arc::new(Mutex::new(Outcome::Pending));
    sessions()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(
            login_id.clone(),
            Session {
                created_ms: chrono::Utc::now().timestamp_millis(),
                cancel: Arc::clone(&cancel),
                outcome: Arc::clone(&outcome),
            },
        );
    tokio::spawn(run(listener, port, state, cancel, outcome));
    Ok(json!({
        "loginId": login_id,
        "authorizeUrl": authorize_url,
        "port": port,
        "expiresIn": AUTHORIZE_TIMEOUT.as_secs(),
    }))
}

/// 查询一次登录的终态。`status`：`pending` / `done` / `failed` / `canceled` / `expired` / `unknown`。
pub fn poll(login_id: &str) -> Value {
    prune_sessions();
    let guard = sessions().lock().unwrap_or_else(|error| error.into_inner());
    let Some(session) = guard.get(login_id) else {
        return json!({"status": "unknown"});
    };
    let outcome = session
        .outcome
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    match outcome {
        Outcome::Pending => json!({"status": "pending"}),
        Outcome::Done { account_id } => json!({"status": "done", "accountId": account_id}),
        Outcome::Failed { reason } => json!({"status": "failed", "error": reason}),
        Outcome::Canceled => json!({"status": "canceled"}),
        Outcome::Expired => json!({
            "status": "expired",
            "error": "网页登录超时（5 分钟），请重新发起",
        }),
    }
}

/// 取消一次登录（关闭接收器；幂等）。
pub fn cancel(login_id: &str) -> Value {
    if let Some(session) = sessions()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(login_id)
    {
        session.cancel.store(true, Ordering::Relaxed);
    }
    json!({ "ok": true })
}

/// 授权页 URL——每一个参数都是官方页面解析器的规则，构造处**先自证**（见单测）。
fn build_authorize_url(port: u16, state: &str) -> String {
    let redirect = format!("http://127.0.0.1:{port}{CALLBACK_PATH}");
    format!(
        "{AUTHORIZE_ORIGIN}{AUTHORIZE_PATH}?login_source=desktop&appname={}&desktop_callback=loopback&redirect={}&state={}",
        urlencoding::encode(APPNAME),
        urlencoding::encode(&redirect),
        state,
    )
}

fn random_state() -> String {
    use rand_core::RngCore;
    let mut rng = rand_core::OsRng;
    format!(
        "{:016x}{:016x}{:016x}{:016x}",
        rng.next_u64(),
        rng.next_u64(),
        rng.next_u64(),
        rng.next_u64()
    )
}

async fn run(
    listener: TcpListener,
    port: u16,
    state: String,
    cancel: Arc<AtomicBool>,
    outcome: Arc<Mutex<Outcome>>,
) {
    let settled = tokio::time::timeout(
        AUTHORIZE_TIMEOUT,
        wait_for_callback(&listener, port, &state, &cancel),
    )
    .await;
    let result = match settled {
        Err(_) => Outcome::Expired,
        Ok(Wait::Canceled) => Outcome::Canceled,
        Ok(Wait::Code(code)) => match exchange(&code).await {
            Err(reason) => Outcome::Failed { reason },
            Ok(credential) => match external_credits::add_account(
                "raccoon",
                &credential.label,
                &credential.access,
                credential.refresh.as_deref(),
            ) {
                Ok(value) => Outcome::Done {
                    account_id: value
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                },
                Err(reason) => Outcome::Failed { reason },
            },
        },
    };
    *outcome.lock().unwrap_or_else(|error| error.into_inner()) = result;
}

enum Wait {
    Code(String),
    Canceled,
}

async fn wait_for_callback(
    listener: &TcpListener,
    port: u16,
    state: &str,
    cancel: &AtomicBool,
) -> Wait {
    let authority = format!("127.0.0.1:{port}");
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Wait::Canceled;
        }
        let accepted = tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(150)) => continue,
            accepted = listener.accept() => accepted,
        };
        let Ok((stream, peer)) = accepted else {
            continue;
        };
        if !peer.ip().is_loopback() {
            let mut stream = stream;
            reply_text(&mut stream, 400, "rejected: source").await;
            continue;
        }
        let mut stream = stream;
        let Some(request) = read_request(&mut stream).await else {
            continue;
        };
        match validate(&request, &authority, state) {
            Err(reason) => {
                reply_text(&mut stream, 400, &format!("rejected: {reason}")).await;
            }
            Ok(code) => {
                reply_html(&mut stream, 200, AUTHORIZED_PAGE).await;
                return Wait::Code(code);
            }
        }
    }
}

/// 授权完成后浏览器里看到的那一页（无脚本、无外链）。
const AUTHORIZED_PAGE: &str =
    "<!doctype html><meta charset=\"utf-8\"><title>授权完成</title><p>授权完成，可以关闭此页回到 Buddy Switch。";

struct Request {
    method: String,
    target: String,
    /// 头名**小写**（HTTP 头大小写不敏感）。
    headers: HashMap<String, String>,
}

async fn read_request(stream: &mut TcpStream) -> Option<Request> {
    let mut buf: Vec<u8> = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..read]);
        if buf.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return None;
        }
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines = text.split("\r\n");
    let mut request_line = lines.next()?.split(' ');
    let method = request_line.next()?.to_string();
    let target = request_line.next()?.to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    Some(Request {
        method,
        target,
        headers,
    })
}

/// 接收器的**唯一**判定点：错误只回规则名，不回输入。
fn validate(request: &Request, authority: &str, state: &str) -> Result<String, &'static str> {
    if request.method != "GET" {
        return Err("method");
    }
    if request.headers.get("host").map(String::as_str) != Some(authority) {
        return Err("host");
    }
    if let Some(origin) = request.headers.get("origin") {
        if origin != AUTHORIZE_ORIGIN {
            return Err("origin");
        }
    }
    if let Some(dest) = request.headers.get("sec-fetch-dest") {
        if dest != "document" {
            return Err("fetch-dest");
        }
    }
    if request.target.contains('#') {
        return Err("path");
    }
    let url =
        reqwest::Url::parse(&format!("http://{authority}{}", request.target)).map_err(|_| "url")?;
    if url.path() != CALLBACK_PATH {
        return Err("path");
    }
    let mut code: Option<String> = None;
    let mut received_state: Option<String> = None;
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "code" => {
                if code.is_some() {
                    return Err("keys");
                }
                code = Some(value.into_owned());
            }
            "state" => {
                if received_state.is_some() {
                    return Err("keys");
                }
                received_state = Some(value.into_owned());
            }
            _ => return Err("keys"),
        }
    }
    let received_state = received_state.ok_or("keys")?;
    let code = code.ok_or("keys")?;
    let lexically_valid =
        received_state.len() == 64 && received_state.bytes().all(|byte| byte.is_ascii_hexdigit());
    if !lexically_valid || !constant_time_eq(received_state.as_bytes(), state.as_bytes()) {
        return Err("state");
    }
    if code.is_empty() || code.len() > MAX_CODE_LEN || code.chars().any(char::is_control) {
        return Err("code");
    }
    Ok(code)
}

async fn reply_text(stream: &mut TcpStream, status: u16, body: &str) {
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        if status == 200 { "OK" } else { "Bad Request" },
        body.len(),
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.flush().await;
}

async fn reply_html(stream: &mut TcpStream, status: u16, body: &str) {
    let head = format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len(),
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.flush().await;
}

/// 常量时间比较（长度不同直接 false，长度泄漏可接受：state 定长 64）。
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (left, right) in a.iter().zip(b.iter()) {
        diff |= left ^ right;
    }
    diff == 0
}

struct Credential {
    access: String,
    refresh: Option<String>,
    label: String,
}

/// 用一次性授权码换 token；成功门与官方一致（见模块头第 7 条）。
async fn exchange(code: &str) -> Result<Credential, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| format!("创建换码客户端失败：{error}"))?;
    let response = client
        .post(EXCHANGE_URL)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .json(&json!({ "authorization_code": code }))
        .send()
        .await
        .map_err(|error| format!("换码请求失败：{error}"))?;
    let status = response.status();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err("小浣熊登录态已失效，请重新发起网页登录".into());
    }
    let envelope_code = body.get("code").and_then(Value::as_i64).or_else(|| {
        body.get("code")
            .and_then(Value::as_str)
            .and_then(|text| text.trim().parse().ok())
    });
    if envelope_code == Some(CODE_NOT_FOUND) {
        return Err("授权码已失效或已被使用，请重新发起网页登录".into());
    }
    if !status.is_success() || envelope_code != Some(0) {
        return Err(match envelope_code {
            Some(code) => format!("小浣熊授权换码被拒（code {code}）"),
            None => format!("小浣熊授权换码失败（HTTP {status}）"),
        });
    }
    let data = body.get("data").unwrap_or(&body);
    let access = data
        .get("access_token")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    if access.is_empty() {
        return Err("授权响应缺少 access_token".into());
    }
    let refresh = data
        .get("refresh_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(str::to_string);
    let is_iam = jwt_claims(&access)
        .and_then(|claims| {
            claims
                .get("iss")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .is_some_and(|issuer| issuer.ends_with("/iam"));
    if is_iam {
        if !iam_token_is_valid(&access) {
            return Err("IAM 令牌校验失败（iss/sub/exp 不合法），请重新发起网页登录".into());
        }
    } else if refresh.is_none() {
        // 非 IAM 型却没有 refresh：一枚到期即死的半对凭据，存下来只会让用户困惑。
        return Err("授权响应缺少 refresh_token（旧式凭据无法续期）".into());
    }
    let label = extract_nickname(data, &access).unwrap_or_else(|| "小浣熊（网页登录）".to_string());
    Ok(Credential {
        access,
        refresh,
        label,
    })
}

/// 读 JWT 载荷（只用于取 `iss` / `sub` / `exp` / 昵称，绝不落日志）。
pub(crate) fn jwt_claims(token: &str) -> Option<Value> {
    let mut parts = token.split('.');
    let _header = parts.next()?;
    let payload = parts.next()?.trim_end_matches('=');
    let bytes = URL_SAFE_NO_PAD.decode(payload).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// 官方 `iamTokenIsValid` 的复述：同一 issuer、`sub` 非空、`exp` 在未来。
pub(crate) fn iam_token_is_valid(token: &str) -> bool {
    let Some(claims) = jwt_claims(token) else {
        return false;
    };
    let issuer_ok = claims
        .get("iss")
        .and_then(Value::as_str)
        .is_some_and(|issuer| {
            // 实测 `iss` 是**不带 scheme 的 host 形**（`xiaohuanxiong.com/iam`）；
            // 按带 scheme 严格等值会把每个真 token 误拒在成功门外。
            let bare = issuer
                .trim_start_matches("https://")
                .trim_start_matches("http://");
            bare == "xiaohuanxiong.com/iam"
        });
    let subject_ok = claims
        .get("sub")
        .and_then(Value::as_str)
        .is_some_and(|subject| !subject.trim().is_empty());
    let now_seconds = chrono::Utc::now().timestamp();
    let expiry_ok = claims
        .get("exp")
        .and_then(Value::as_i64)
        .is_some_and(|expiry| expiry > now_seconds);
    issuer_ok && subject_ok && expiry_ok
}

/// 从 IAM JWT 载荷取用户 ID（`sub`，形如 `pu-...`）。给「从客户端导入」起名用；
/// 读不到返回 `None`（调用方回落到默认名）。绝不落日志。
pub(crate) fn jwt_subject(token: &str) -> Option<String> {
    let claims = jwt_claims(token)?;
    claims
        .get("sub")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|subject| !subject.is_empty())
        .map(str::to_string)
}

/// 昵称：先看响应字段，再回落到 JWT 的 `nickname` / `name`。
fn extract_nickname(data: &Value, access: &str) -> Option<String> {
    for key in ["nickname", "nick_name", "display_name"] {
        if let Some(value) = data.get(key).and_then(Value::as_str) {
            if !value.trim().is_empty() {
                return Some(value.trim().to_string());
            }
        }
    }
    for container in ["user", "user_info", "account"] {
        if let Some(nested) = data.get(container) {
            for key in ["nickname", "nick_name", "name"] {
                if let Some(value) = nested.get(key).and_then(Value::as_str) {
                    if !value.trim().is_empty() {
                        return Some(value.trim().to_string());
                    }
                }
            }
        }
    }
    let claims = jwt_claims(access)?;
    for key in ["nickname", "nick_name", "name"] {
        if let Some(value) = claims.get(key).and_then(Value::as_str) {
            if !value.trim().is_empty() {
                return Some(value.trim().to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(method: &str, target: &str, headers: &[(&str, &str)]) -> Request {
        Request {
            method: method.to_string(),
            target: target.to_string(),
            headers: headers
                .iter()
                .map(|(name, value)| (name.to_ascii_lowercase(), value.to_string()))
                .collect(),
        }
    }

    const STATE: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const AUTHORITY: &str = "127.0.0.1:17388";

    #[test]
    fn state_is_64_lowercase_hex_and_unique() {
        let a = random_state();
        let b = random_state();
        assert_eq!(a.len(), 64);
        assert!(a.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_eq!(a, a.to_ascii_lowercase());
        assert_ne!(a, b, "两次生成的 state 不得相同");
    }

    #[test]
    fn authorize_url_carries_the_official_parameters() {
        let url = build_authorize_url(17388, STATE);
        assert!(url.starts_with("https://xiaohuanxiong.com/authorize?"));
        assert!(url.contains("login_source=desktop"));
        assert!(url.contains("desktop_callback=loopback"));
        assert!(url.contains(&format!("state={STATE}")));
        // redirect 被 URL 编码：`:` 与 `/` 都在编码集合里。
        assert!(
            url.contains("redirect=http%3A%2F%2F127.0.0.1%3A17388%2Fauth%2Fcallback")
                || url.contains("redirect=http://127.0.0.1:17388/auth/callback"),
            "redirect 必须指向本机回调：{url}"
        );
        // appname 是中文，必须被编码（否则授权页解析失败）。
        assert!(!url.contains("appname=办公小浣熊客户端"));
        let parsed = reqwest::Url::parse(&url).expect("URL 必须可解析");
        let params: HashMap<_, _> = parsed.query_pairs().into_owned().collect();
        assert_eq!(params.get("appname").map(String::as_str), Some(APPNAME));
        assert_eq!(
            params.get("redirect").map(String::as_str),
            Some("http://127.0.0.1:17388/auth/callback")
        );
    }

    #[test]
    fn validate_accepts_a_well_formed_callback() {
        let req = request(
            "GET",
            &format!("/auth/callback?code=ac-123&state={STATE}"),
            &[("host", AUTHORITY), ("sec-fetch-dest", "document")],
        );
        assert_eq!(validate(&req, AUTHORITY, STATE).unwrap(), "ac-123");
    }

    #[test]
    fn validate_accepts_origin_when_it_is_the_authorize_origin() {
        let req = request(
            "GET",
            &format!("/auth/callback?code=c&state={STATE}"),
            &[("host", AUTHORITY), ("origin", AUTHORIZE_ORIGIN)],
        );
        assert!(validate(&req, AUTHORITY, STATE).is_ok());
    }

    #[test]
    fn validate_rejects_each_rule_by_name() {
        let cases: Vec<(Request, &'static str)> = vec![
            (
                request(
                    "POST",
                    &format!("/auth/callback?code=c&state={STATE}"),
                    &[("host", AUTHORITY)],
                ),
                "method",
            ),
            (
                request(
                    "GET",
                    &format!("/auth/callback?code=c&state={STATE}"),
                    &[("host", "attacker.example:17388")],
                ),
                "host",
            ),
            (
                request(
                    "GET",
                    &format!("/auth/callback?code=c&state={STATE}"),
                    &[("host", AUTHORITY), ("origin", "https://attacker.example")],
                ),
                "origin",
            ),
            (
                request(
                    "GET",
                    &format!("/auth/callback?code=c&state={STATE}"),
                    &[("host", AUTHORITY), ("sec-fetch-dest", "empty")],
                ),
                "fetch-dest",
            ),
            (
                request(
                    "GET",
                    &format!("/other?code=c&state={STATE}"),
                    &[("host", AUTHORITY)],
                ),
                "path",
            ),
            (
                request(
                    "GET",
                    &format!("/auth/callback?code=c&state={STATE}&extra=1"),
                    &[("host", AUTHORITY)],
                ),
                "keys",
            ),
            (
                request(
                    "GET",
                    &format!("/auth/callback?code=c&code=d&state={STATE}"),
                    &[("host", AUTHORITY)],
                ),
                "keys",
            ),
            (
                request(
                    "GET",
                    "/auth/callback?code=c&state=ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
                    &[("host", AUTHORITY)],
                ),
                "state",
            ),
            (
                request(
                    "GET",
                    &format!("/auth/callback?code=c&state={STATE}#frag"),
                    &[("host", AUTHORITY)],
                ),
                "path",
            ),
        ];
        for (req, expected) in cases {
            assert_eq!(
                validate(&req, AUTHORITY, STATE),
                Err(expected),
                "应拒绝为 {expected}"
            );
        }
    }

    #[test]
    fn validate_rejects_control_characters_in_code() {
        let req = request(
            "GET",
            &format!("/auth/callback?code=a%0Ab&state={STATE}"),
            &[("host", AUTHORITY)],
        );
        assert_eq!(validate(&req, AUTHORITY, STATE), Err("code"));
    }

    #[test]
    fn constant_time_eq_matches_semantics() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }

    #[test]
    fn jwt_claims_reads_issuer() {
        let payload = serde_json::json!({"iss": "xiaohuanxiong.com/iam", "sub": "u-1", "exp": 4_000_000_000_i64});
        let encoded = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).unwrap());
        let token = format!("header.{encoded}.signature");
        let claims = jwt_claims(&token).expect("载荷必须可解");
        assert_eq!(
            claims.get("iss").and_then(Value::as_str),
            Some("xiaohuanxiong.com/iam")
        );
        assert!(iam_token_is_valid(&token));
    }

    #[test]
    fn iam_token_rejects_wrong_issuer_or_expired() {
        let wrong =
            serde_json::json!({"iss": "evil.example/iam", "sub": "u", "exp": 4_000_000_000_i64});
        let expired = serde_json::json!({"iss": "xiaohuanxiong.com/iam", "sub": "u", "exp": 1_i64});
        let no_sub = serde_json::json!({"iss": "xiaohuanxiong.com/iam", "sub": "  ", "exp": 4_000_000_000_i64});
        for claims in [wrong, expired, no_sub] {
            let encoded = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).unwrap());
            assert!(!iam_token_is_valid(&format!("h.{encoded}.s")));
        }
    }

    #[test]
    fn nickname_prefers_response_fields_then_jwt() {
        let payload = serde_json::json!({"nickname": "小明", "iss": "xiaohuanxiong.com/iam", "sub": "u", "exp": 4_000_000_000_i64});
        let encoded = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).unwrap());
        let token = format!("h.{encoded}.s");
        assert_eq!(
            extract_nickname(&serde_json::json!({"nickname": "响应里的名字"}), &token).as_deref(),
            Some("响应里的名字")
        );
        assert_eq!(
            extract_nickname(&serde_json::json!({}), &token).as_deref(),
            Some("小明")
        );
        assert_eq!(extract_nickname(&serde_json::json!({}), "not-a-jwt"), None);
    }

    #[test]
    fn poll_reports_unknown_for_unregistered_login() {
        assert_eq!(poll("does-not-exist")["status"], "unknown");
    }

    #[tokio::test]
    async fn receiver_answers_400_then_accepts_the_valid_callback() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = STATE.to_string();
        let handle = tokio::spawn(async move {
            let cancel = AtomicBool::new(false);
            wait_for_callback(&listener, port, &state, &cancel).await
        });

        // ① 坏 Host：400，且接收器**继续等**（不 settle）。
        let mut bad = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        let request = format!(
            "GET /auth/callback?code=c&state={STATE} HTTP/1.1\r\nHost: evil.example\r\n\r\n"
        );
        bad.write_all(request.as_bytes()).await.unwrap();
        let mut buf = [0u8; 512];
        let read = bad.read(&mut buf).await.unwrap();
        let head = String::from_utf8_lossy(&buf[..read]);
        assert!(head.starts_with("HTTP/1.1 400"), "{head}");
        assert!(head.contains("rejected: host"), "{head}");

        // ② 合法回调：200 + `authorized`，任务带出 code。
        let mut good = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        let request = format!(
            "GET /auth/callback?code=ac-9&state={STATE} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"
        );
        good.write_all(request.as_bytes()).await.unwrap();
        let read = good.read(&mut buf).await.unwrap();
        let head = String::from_utf8_lossy(&buf[..read]);
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        assert!(head.contains("授权完成"), "{head}");

        match handle.await.unwrap() {
            Wait::Code(code) => assert_eq!(code, "ac-9"),
            Wait::Canceled => panic!("合法回调不应被取消"),
        }
    }

    #[tokio::test]
    async fn receiver_cancels_without_waiting_for_the_full_window() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = STATE.to_string();
        let cancel = Arc::new(AtomicBool::new(false));
        let watcher = Arc::clone(&cancel);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            watcher.store(true, Ordering::Relaxed);
        });
        let result = tokio::time::timeout(
            Duration::from_secs(3),
            wait_for_callback(&listener, port, &state, &cancel),
        )
        .await
        .expect("取消应在 3 秒内生效");
        assert!(matches!(result, Wait::Canceled));
    }
}
