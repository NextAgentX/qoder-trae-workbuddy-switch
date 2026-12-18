//! MiniMax web 上游 HTTP 客户端（reqwest，rustls；指纹层已实测放行，见协议文档）。
//!
//! 职责只有两件事：建会话、发消息（SSE）。错误**原样透传**——上游报错体是
//! 最好的协议情报（dumate2api 的经验），不要在这里吞掉或改写。

use crate::minimax::cred::MinimaxWebCred;
use crate::minimax::sign::{device_query, sign_headers, AGENT_ID, ORIGIN_AGENT, ORIGIN_STREAM};

#[derive(Debug)]
pub struct UpstreamError {
    pub kind: UpstreamErrorKind,
    pub detail: String,
}

impl std::fmt::Display for UpstreamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{kind}: {detail}",
            kind = self.kind,
            detail = self.detail
        )
    }
}

impl std::error::Error for UpstreamError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpstreamErrorKind {
    /// HTTP 状态异常（含 WAF 401 空 body：先查 query 是否缺参，再查签名）。
    Http,
    /// 建会话成功但响应里没有 session_id。
    NoSession,
    /// 传输层失败（连接/超时）。
    Transport,
}

impl std::fmt::Display for UpstreamErrorKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UpstreamErrorKind::Http => write!(f, "upstream-http"),
            UpstreamErrorKind::NoSession => write!(f, "upstream-no-session"),
            UpstreamErrorKind::Transport => write!(f, "upstream-transport"),
        }
    }
}

/// 进程内复用的上游客户端：带连接/总超时，且不跟随重定向（避免把 `token` 头带去别处）。
///
/// v0 的上游是「一次收完 SSE」，总超时必须明显大于单次生成耗时（长回答可达 1–2 分钟），
/// 但也不能无限等：上游挂住时 axum handler 会一直占着连接。
fn client() -> reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(10))
                .timeout(std::time::Duration::from_secs(180))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap_or_else(|_| reqwest::Client::new())
        })
        .clone()
}

/// 建会话，返回 `session_id`。
pub async fn create_session(cred: &MinimaxWebCred) -> Result<String, UpstreamError> {
    let now_ms = now_ms_u128();
    let url = format!(
        "{ORIGIN_AGENT}/minimax-cloud/api/v1/agent/{AGENT_ID}/session?{}",
        device_query(cred, now_ms)
    );
    let body = "{}";
    let mut request = client()
        .post(&url)
        .header("accept", "application/json")
        .header("content-type", "application/json")
        .header("token", &cred.token);
    for (key, value) in sign_headers(now_ms, body) {
        request = request.header(key, value);
    }
    let response = request
        .body(body.to_owned())
        .send()
        .await
        .map_err(|error| UpstreamError {
            kind: UpstreamErrorKind::Transport,
            detail: error.to_string(),
        })?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(UpstreamError {
            kind: UpstreamErrorKind::Http,
            detail: format!("建会话 HTTP {status}：{}", truncate(&text)),
        });
    }
    let value: serde_json::Value = serde_json::from_str(&text).map_err(|error| UpstreamError {
        kind: UpstreamErrorKind::Http,
        detail: format!("建会话响应非 JSON：{} | {error}", truncate(&text)),
    })?;
    let base_status = value["base_resp"]["status_code"].as_i64().unwrap_or(0);
    if base_status != 0 {
        return Err(UpstreamError {
            kind: UpstreamErrorKind::Http,
            detail: format!(
                "建会话被拒 status_code={base_status}：{}",
                value["base_resp"]["status_msg"].as_str().unwrap_or("?")
            ),
        });
    }
    let session_id = value["session_id"].as_str().unwrap_or_default().to_owned();
    if session_id.is_empty() {
        return Err(UpstreamError {
            kind: UpstreamErrorKind::NoSession,
            detail: truncate(&text),
        });
    }
    Ok(session_id)
}

/// 发消息，返回**原始 SSE 全文**（v0 一次收完再翻译；流式逐块转发放 v1）。
pub async fn send_message(
    cred: &MinimaxWebCred,
    session_id: &str,
    content: &str,
    model_id: &str,
    reasoning: bool,
) -> Result<String, UpstreamError> {
    let now_ms = now_ms_u128();
    let body = serde_json::json!({
        "content": content,
        "model": {
            "provider_id": "minimax",
            "model_id": model_id,
            "reasoning": reasoning,
            "thinking": { "effort": "default" },
            "context_limit": 512000
        }
    })
    .to_string();
    let url = format!(
        "{ORIGIN_STREAM}/minimax-cloud/api/v1/session/{session_id}/message?{}",
        device_query(cred, now_ms)
    );
    let mut request = client()
        .post(&url)
        .header("accept", "text/event-stream")
        .header("content-type", "application/json")
        .header("token", &cred.token);
    for (key, value) in sign_headers(now_ms, &body) {
        request = request.header(key, value);
    }
    let response = request
        .body(body)
        .send()
        .await
        .map_err(|error| UpstreamError {
            kind: UpstreamErrorKind::Transport,
            detail: error.to_string(),
        })?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(UpstreamError {
            kind: UpstreamErrorKind::Http,
            detail: format!("发消息 HTTP {status}：{}", truncate(&text)),
        });
    }
    Ok(text)
}

fn truncate(text: &str) -> String {
    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = compact.chars().take(200).collect();
    if compact.chars().count() > 200 {
        out.push('…');
    }
    out
}

fn now_ms_u128() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}
