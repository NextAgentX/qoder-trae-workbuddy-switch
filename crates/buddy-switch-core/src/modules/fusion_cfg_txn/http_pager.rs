//! 真实 HTTP 分页拉取内核（COMP-09 尾款 ①）。
//!
//! 复用 G2 的记录提取 / 游标解析 / 护栏默认值与 G4 的出站 SSRF 守卫；本层只负责：
//! - 出站目标逐跳校验（含 3xx 重定向链）；
//! - 认证头注入（Bearer 或 `x-api-key`）；
//! - 429 / 5xx 指数退避重试、页数 / 条数 / 响应体积护栏；
//! - 跨页去重、游标死循环检测与停止原因归类。
//!
//! 注意：core 的 `reqwest` 无 `blocking` feature，本模块为 `async` 内核；调用方用
//! `tokio::runtime::Builder::new_current_thread()` 阻塞包裹（core 无 multi-thread runtime）。

use std::collections::BTreeSet;
use std::time::Duration;

use reqwest::Client;
use serde_json::Value;

use crate::modules::fusion_provider_schema::paged_fetch::{
    extract_cursor, extract_model_records, record_id, PagerConfig,
};
use crate::modules::fusion_proxy_hardening::ip::ParsedIp;
use crate::modules::fusion_proxy_hardening::url_target::{
    validate_target, DnsResolver, GuardError, GuardPolicy, ResolveError,
};

/// 分页认证信息。`header_name = None` 时按 `Authorization: Bearer <token>` 发送；
/// 指定名称时按该 header 发送（如 `x-api-key`）。
#[derive(Debug, Clone)]
pub struct PageAuth {
    pub header_name: Option<String>,
    pub token: String,
}

impl PageAuth {
    /// Bearer 认证。
    pub fn bearer(token: impl Into<String>) -> Self {
        Self {
            header_name: None,
            token: token.into(),
        }
    }

    /// 自定义 header 认证（如 `x-api-key`）。
    pub fn api_key(header_name: impl Into<String>, token: impl Into<String>) -> Self {
        Self {
            header_name: Some(header_name.into()),
            token: token.into(),
        }
    }
}

/// 分页拉取护栏与重试策略。
#[derive(Debug, Clone)]
pub struct PageFetchPolicy {
    /// 最大翻页数。
    pub max_pages: usize,
    /// 最大累计条数。
    pub max_items: usize,
    /// 可重试状态码（429 / 5xx）重试次数。
    pub retry_attempts: u32,
    /// 可重试状态码集合。
    pub retry_on_status: Vec<u16>,
    /// 单页响应字节上限（超限即中止，拒绝解析超大 JSON）。
    pub max_page_bytes: usize,
    /// 单条链路最大跟随重定向次数。
    pub max_redirects: u32,
    /// 退避基础毫秒数（`base * 2^attempt`）。
    pub backoff_base_ms: u64,
    /// 出站 SSRF 守卫策略。
    pub guard: GuardPolicy,
}

impl Default for PageFetchPolicy {
    fn default() -> Self {
        let cfg = PagerConfig::default();
        Self {
            max_pages: cfg.max_pages,
            max_items: cfg.max_items,
            retry_attempts: cfg.retry_attempts,
            retry_on_status: cfg.retry_on_status,
            max_page_bytes: 4 * 1024 * 1024,
            max_redirects: 4,
            backoff_base_ms: 200,
            guard: GuardPolicy::default(),
        }
    }
}

/// 分页拉取回执。
#[derive(Debug, Clone, Default)]
pub struct PageFetchReport {
    /// 去重后的模型记录（按首次出现顺序）。
    pub models: Vec<Value>,
    /// 去重后的唯一记录 id。
    pub unique_ids: Vec<String>,
    /// 实际拉取页数。
    pub pages_fetched: usize,
    /// 原始条目总数（去重前）。
    pub total_raw_items: usize,
    /// 被去重剔除的重复条目数。
    pub duplicates_removed: usize,
    /// 停止原因：`last_page` / `cursor_loop` / `max_pages` / `max_items` /
    /// `transient_exhausted` / `permanent_error` / `empty_page`。
    pub stop_reason: String,
}

/// 分页拉取错误（脱敏，不回显 token / 凭据 URL）。
#[derive(Debug, Clone)]
pub enum PageFetchError {
    /// 出站目标 / 重定向链被 SSRF 守卫拒绝。
    Ssrf(String),
    /// 上游不可重试错误（4xx 除 429）。
    Permanent { status: u16, message: String },
    /// 可重试错误重试预算耗尽。
    TransientExhausted { status: u16, message: String },
    /// 单页响应超过体积护栏。
    TooLarge(String),
    /// 响应不是合法 JSON 或记录形状无法识别。
    BadResponse(String),
    /// 网络层错误。
    Network(String),
}

impl std::fmt::Display for PageFetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PageFetchError::Ssrf(m) => write!(f, "出站目标被守卫拒绝: {m}"),
            PageFetchError::Permanent { status, message } => {
                write!(f, "上游不可重试错误（HTTP {status}）: {message}")
            }
            PageFetchError::TransientExhausted { status, message } => {
                write!(f, "上游暂时不可用，重试预算耗尽（HTTP {status}）: {message}")
            }
            PageFetchError::TooLarge(m) => write!(f, "响应超过体积护栏: {m}"),
            PageFetchError::BadResponse(m) => write!(f, "响应形状非法: {m}"),
            PageFetchError::Network(m) => write!(f, "网络错误: {m}"),
        }
    }
}

impl std::error::Error for PageFetchError {}

impl From<GuardError> for PageFetchError {
    fn from(e: GuardError) -> Self {
        PageFetchError::Ssrf(e.message)
    }
}

/// 未注入系统 resolver 时的兜底解析器：非字面量主机一律拒绝（fail-closed）。
struct DenyAllResolver;

impl DnsResolver for DenyAllResolver {
    fn resolve(&self, _host: &str) -> Result<Vec<ParsedIp>, ResolveError> {
        Err(ResolveError {
            message: "no DNS resolver configured".to_string(),
        })
    }
}

fn append_query(url: &str, key: &str, value: &str) -> String {
    let sep = if url.contains('?') { '&' } else { '?' };
    let encoded = urlencoding_lite(value);
    format!("{url}{sep}{key}={encoded}")
}

fn urlencoding_lite(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | '.' | '~' => c.to_string(),
            _ => format!("%{:02X}", c as u32),
        })
        .collect()
}

fn apply_auth(
    builder: reqwest::RequestBuilder,
    auth: Option<&PageAuth>,
) -> reqwest::RequestBuilder {
    let Some(auth) = auth else { return builder };
    match &auth.header_name {
        Some(name) => builder.header(name.as_str(), auth.token.as_str()),
        None => builder.bearer_auth(auth.token.as_str()),
    }
}

/// 拉取并聚合多页模型记录。
///
/// - `client`：调用方构造的 `reqwest::Client`（重定向策略应为 `Policy::none`，由本层手动跟随）。
/// - `start_url`：首页地址；后续页游标通过查询参数追加。
/// - `auth`：可选认证。
/// - `policy`：护栏 / 重试策略。
/// - `resolver`：可选 DNS 解析器；`None` 时非字面量主机按 fail-closed 拒绝。
pub async fn fetch_models_paged(
    client: &Client,
    start_url: &str,
    auth: Option<&PageAuth>,
    policy: &PageFetchPolicy,
    resolver: Option<&dyn DnsResolver>,
) -> Result<PageFetchReport, PageFetchError> {
    let resolver: &dyn DnsResolver = resolver.unwrap_or(&DenyAllResolver);

    let mut current_url = start_url.to_string();
    let mut cursor: Option<String> = None;
    let mut last_id: Option<String> = None;
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut models: Vec<Value> = Vec::new();
    let mut unique_ids: Vec<String> = Vec::new();
    let mut total_raw: usize = 0;
    let mut duplicates: usize = 0;
    let mut pages: usize = 0;
    let mut visited_cursors: BTreeSet<String> = BTreeSet::new();

    loop {
        if pages >= policy.max_pages {
            return Ok(finish(models, unique_ids, pages, total_raw, duplicates, "max_pages"));
        }
        if models.len() >= policy.max_items {
            return Ok(finish(models, unique_ids, pages, total_raw, duplicates, "max_items"));
        }

        let mut hop_url = current_url.clone();
        let mut redirects: u32 = 0;

        // 手动跟随重定向，逐跳校验。
        let body = loop {
            validate_target(&hop_url, resolver, &policy.guard)?;

            let mut attempt = 0u32;
            let response = loop {
                let mut url = hop_url.clone();
                if let Some(c) = &cursor {
                    url = append_query(&url, "cursor", c);
                }
                if let Some(l) = &last_id {
                    url = append_query(&url, "after_id", l);
                }

                let builder = apply_auth(client.get(&url), auth);
                let send = builder.send().await;

                match send {
                    Ok(resp) => break resp,
                    Err(e) => {
                        if attempt >= policy.retry_attempts {
                            return Err(PageFetchError::Network(e.to_string()));
                        }
                        attempt += 1;
                        sleep_backoff(policy.backoff_base_ms, attempt).await;
                    }
                }
            };

            let status = response.status();
            if status.is_redirection() {
                redirects += 1;
                if redirects > policy.max_redirects {
                    return Err(PageFetchError::TooLarge("重定向次数超限".to_string()));
                }
                let location = response
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| PageFetchError::BadResponse("重定向缺少 Location".to_string()))?;
                hop_url = join_url(&hop_url, location);
                continue;
            }

            if status.is_client_error() || status.is_server_error() {
                let code = status.as_u16();
                let retryable = policy.retry_on_status.contains(&code);
                if retryable && attempt < policy.retry_attempts {
                    attempt += 1;
                    sleep_backoff(policy.backoff_base_ms, attempt).await;
                    continue;
                }
                return if retryable {
                    Err(PageFetchError::TransientExhausted {
                        status: status.as_u16(),
                        message: "重试预算耗尽".to_string(),
                    })
                } else {
                    Err(PageFetchError::Permanent {
                        status: status.as_u16(),
                        message: "上游返回不可重试错误".to_string(),
                    })
                };
            }

            // 读取受体积护栏约束的响应体。
            let body = read_bounded(response, policy.max_page_bytes).await?;
            break body;
        };

        let body: Value = serde_json::from_slice(&body)
            .map_err(|e| PageFetchError::BadResponse(e.to_string()))?;

        let records = extract_model_records(&body);
        let (token, last_id_cursor, has_more) = extract_cursor(&body);
        pages += 1;

        for record in records {
            total_raw += 1;
            let Some(rid) = record_id(&record) else {
                duplicates += 1;
                continue;
            };
            if seen.contains(&rid) {
                duplicates += 1;
                continue;
            }
            seen.insert(rid.clone());
            unique_ids.push(rid);
            models.push(record);
        }

        if !has_more && token.is_none() && last_id_cursor.is_none() {
            return Ok(finish(models, unique_ids, pages, total_raw, duplicates, "last_page"));
        }
        if models.is_empty() {
            return Ok(finish(models, unique_ids, pages, total_raw, duplicates, "empty_page"));
        }

        let next_cursor = token.clone().or_else(|| last_id_cursor.clone());
        if let Some(c) = &next_cursor {
            if !visited_cursors.insert(c.clone()) {
                return Ok(finish(
                    models,
                    unique_ids,
                    pages,
                    total_raw,
                    duplicates,
                    "cursor_loop",
                ));
            }
        }
        cursor = token;
        last_id = last_id_cursor;

        // 下一页仍从当前 hop_url 派生；cursor/last_id 由循环顶部追加。
        current_url = hop_url;
    }
}

fn finish(
    models: Vec<Value>,
    unique_ids: Vec<String>,
    pages: usize,
    total_raw: usize,
    duplicates: usize,
    stop_reason: &str,
) -> PageFetchReport {
    PageFetchReport {
        models,
        unique_ids,
        pages_fetched: pages,
        total_raw_items: total_raw,
        duplicates_removed: duplicates,
        stop_reason: stop_reason.to_string(),
    }
}

async fn sleep_backoff(base_ms: u64, attempt: u32) {
    let factor = 1u64 << attempt.min(6);
    tokio::time::sleep(Duration::from_millis(base_ms.saturating_mul(factor))).await;
}

async fn read_bounded(
    response: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, PageFetchError> {
    use futures_util::StreamExt;
    let mut out = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| PageFetchError::Network(e.to_string()))?;
        out.extend_from_slice(&chunk);
        if out.len() > max_bytes {
            return Err(PageFetchError::TooLarge(format!(
                "单页响应超过 {max_bytes} 字节"
            )));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::fusion_proxy_hardening::url_target::GuardPolicy;
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn loopback_policy() -> PageFetchPolicy {
        let mut policy = PageFetchPolicy::default();
        policy.guard = GuardPolicy {
            allow_loopback: true,
            ..Default::default()
        };
        policy.backoff_base_ms = 1;
        policy
    }

    fn no_redirect_client() -> Client {
        Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap()
    }

    async fn spawn_router(handler: fn(&str) -> (u16, String)) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let (mut sock, _) = listener.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let n = sock.read(&mut buf).await.unwrap();
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let (status, body) = handler(&req);
                    let resp = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    sock.write_all(resp.as_bytes()).await.unwrap();
                });
            }
        });
        format!("http://{addr}/")
    }

    #[tokio::test]
    async fn paged_fetch_two_pages_dedupes() {
        let url = spawn_router(|req| {
            let body = if req.contains("cursor=p2") {
                json!({"models": [{"id": "m2"}, {"id": "m3"}], "has_more": false}).to_string()
            } else {
                json!({"models": [{"id": "m1"}, {"id": "m2"}], "next_page_token": "p2", "has_more": true}).to_string()
            };
            (200, body)
        })
        .await;

        let client = no_redirect_client();
        let report = fetch_models_paged(&client, &url, None, &loopback_policy(), None)
            .await
            .unwrap();

        assert_eq!(report.pages_fetched, 2);
        assert_eq!(report.models.len(), 3);
        assert_eq!(report.duplicates_removed, 1);
        assert_eq!(report.stop_reason, "last_page");
        assert_eq!(report.unique_ids, vec!["m1", "m2", "m3"]);
    }

    #[tokio::test]
    async fn ssrf_blocked_target_rejected_before_network() {
        let client = no_redirect_client();
        let err = fetch_models_paged(
            &client,
            "http://169.254.169.254/latest/meta-data/",
            None,
            &PageFetchPolicy::default(),
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, PageFetchError::Ssrf(_)));
    }

    #[tokio::test]
    async fn permanent_403_is_not_retried() {
        let url = spawn_router(|_req| (403, json!({"error": "forbidden"}).to_string())).await;
        let client = no_redirect_client();
        let err = fetch_models_paged(&client, &url, None, &loopback_policy(), None)
            .await
            .unwrap_err();
        match err {
            PageFetchError::Permanent { status, .. } => assert_eq!(status, 403),
            other => panic!("预期 Permanent 错误，得到 {other:?}"),
        }
    }

    #[tokio::test]
    async fn oversized_body_is_rejected() {
        let url = spawn_router(|_req| {
            (200, json!({"models": [{"id": "x"}], "padding": "x".repeat(200)}).to_string())
        })
        .await;
        let mut policy = loopback_policy();
        policy.max_page_bytes = 16;
        let client = no_redirect_client();
        let err = fetch_models_paged(&client, &url, None, &policy, None)
            .await
            .unwrap_err();
        assert!(matches!(err, PageFetchError::TooLarge(_)));
    }
}

fn join_url(base: &str, location: &str) -> String {
    if let Some(rest) = location.strip_prefix("http://").or_else(|| location.strip_prefix("https://")) {
        let scheme = base.split("://").next().unwrap_or("https");
        return format!("{scheme}://{rest}");
    }
    if location.starts_with('/') {
        let origin = origin_of(base);
        return format!("{origin}{location}");
    }
    // 相对路径：拼到 base 所在目录。
    let origin = origin_of(base);
    let dir = base.rsplit('/').next().unwrap_or("");
    let base_dir = base.strip_suffix(dir).unwrap_or(base);
    format!("{origin}{base_dir}{location}")
}

fn origin_of(url: &str) -> String {
    let mut it = url.split("://");
    let scheme = it.next().unwrap_or("https");
    let rest = it.next().unwrap_or("");
    let host = rest.split('/').next().unwrap_or("");
    format!("{scheme}://{host}")
}
