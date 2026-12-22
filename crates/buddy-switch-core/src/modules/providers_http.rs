//! 供应商连通性测试与模型列表抓取（同步入口 + 内部 async reqwest）。
//!
//! 宿主两侧（Tauri `async fn` 命令 / axum `async fn` handler）都以**同步**方式调用
//! `providers::test/models`，而 core 的 reqwest 只启用了 async feature（无 `blocking`）。
//! 这里用「独立工作线程 + 线程内 current-thread tokio runtime + mpsc 回传」把 async
//! 未来阻塞成同步结果：既不会在已有 tokio runtime 的线程里嵌套 `block_on`（会 panic），
//! 也不需要给 Cargo.toml 加新依赖。
//!
//! 安全口径：
//! - 只向用户填写的 baseUrl 自身发请求，不跟随重定向（`Policy::none`），避免被 302 引到内网；
//! - 鉴权头只发给该 origin；错误文案 / 日志不包含完整 API Key（reqwest 错误 Display 不含请求头）；
//! - 总超时 8s、连接超时 5s，避免 UI 长时间挂起。

use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

/// 连通性测试结果（序列化为前端 `ProviderTestResult`）。
#[derive(Debug, Clone)]
pub struct ProbeOutcome {
    pub ok: bool,
    pub status: Option<u16>,
    pub latency_ms: u64,
    pub message: String,
    pub models: Option<Vec<String>>,
}

/// 模型抓取结果（序列化为前端 `ProviderModelsResult`）。
#[derive(Debug, Clone)]
pub struct ModelsOutcome {
    pub ok: bool,
    pub models: Vec<String>,
    pub message: Option<String>,
}

/// 归一化用户填写的 Base URL：去首尾空白、去掉误贴的完整端点后缀与尾部 `/`。
///
/// 注意保留 `https://` 这种「协议后只剩斜杠」的形态（虽然实际不会单独出现）。
pub fn normalize_base_url(input: &str) -> String {
    // 先去首尾空白与尾部斜杠，再剥端点后缀：否则 `/v1/messages/`（带尾斜杠）
    // 匹配不到 `/messages` 后缀而被原样保留。
    let trimmed = input.trim().trim_end_matches('/');
    let stripped = trimmed
        .strip_suffix("/chat/completions")
        .or_else(|| trimmed.strip_suffix("/messages"))
        .or_else(|| trimmed.strip_suffix("/responses"))
        .unwrap_or(trimmed);
    stripped.to_string()
}

/// Anthropic 协议兼容子路径后缀（按长度降序，最长前缀优先匹配）。
///
/// baseURL 命中这些后缀时，候选列表会追加「剥离后缀再拼 `/v1/models`、`/models`」的版本，
/// 对齐 cc-switch `services/model_fetch.rs::KNOWN_COMPAT_SUFFIXES`。
const KNOWN_COMPAT_SUFFIXES: &[&str] = &[
    "/api/claudecode",
    "/api/anthropic",
    "/apps/anthropic",
    "/api/coding",
    "/claudecode",
    "/anthropic",
    "/step_plan",
    "/coding",
    "/claude",
];

/// 判断 path 最后一段是否为 OpenAI 风格版本段（`v1` / `v4` / `v10` …，数字）。
fn ends_with_version_segment(url: &str) -> bool {
    let after_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let last_seg = after_scheme
        .rsplit('/')
        .find(|seg| !seg.is_empty())
        .unwrap_or("");
    last_seg
        .strip_prefix('v')
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

/// 若 baseURL 以任一已知兼容子路径结尾，返回剥离后的剩余部分；否则 `None`。
fn strip_compat_suffix(base: &str) -> Option<&str> {
    KNOWN_COMPAT_SUFFIXES
        .iter()
        .find(|suffix| base.ends_with(**suffix))
        .map(|suffix| &base[..base.len() - suffix.len()])
}

/// 由 baseUrl 推导模型列表端点候选列表（按尝试顺序，去重保序）。
///
/// 规则（对齐 cc-switch `build_models_url_candidates`）：
/// - 已以 `/models` 结尾：原样使用；
/// - path 最后一段是版本号（`v1` / `v4` …）：追加 `/models`；版本段非 `/v1` 时再追加 `/v1/models` 兜底；
/// - 否则（如 `https://api.anthropic.com`、`https://api.deepseek.com/anthropic`）：追加 `/v1/models`；
/// - 命中兼容子路径后缀时，剥离后缀再补 `/v1/models`、`/models`。
pub fn models_url_candidates(base: &str) -> Vec<String> {
    models_url_candidates_with_override(base, None)
}

/// 同 [`models_url_candidates`]，但支持显式 `modelsUrl` 覆写（对齐 cc-switch
/// `services/model_fetch.rs::build_models_url_candidates(base, is_full_url, models_url_override)`）：
/// 覆写值 trim 后非空时**只返回该地址**，不再做 base 推导（用户显式指定的模型列表端点优先）。
pub fn models_url_candidates_with_override(
    base: &str,
    models_url_override: Option<&str>,
) -> Vec<String> {
    if let Some(raw) = models_url_override {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return vec![trimmed.to_string()];
        }
    }
    let b = normalize_base_url(base);
    if b.is_empty() {
        return Vec::new();
    }
    let mut candidates: Vec<String> = Vec::new();
    if b.ends_with("/models") {
        candidates.push(b.clone());
    } else if ends_with_version_segment(&b) {
        candidates.push(format!("{b}/models"));
        if !b.ends_with("/v1") {
            candidates.push(format!("{b}/v1/models"));
        }
    } else {
        candidates.push(format!("{b}/v1/models"));
    }

    if let Some(stripped) = strip_compat_suffix(&b) {
        let root = stripped.trim_end_matches('/');
        if !root.is_empty() && root.contains("://") {
            candidates.push(format!("{root}/v1/models"));
            candidates.push(format!("{root}/models"));
            // 阿里云百炼 / 千问 Token Plan：`/apps/anthropic` 入口不提供 /v1/models，
            // 模型列表只在 OpenAI 兼容路径 `/compatible-mode/v1/models` 下
            // （对齐 cc-switch `services/model_fetch.rs:379-383`）。
            if b.ends_with("/apps/anthropic") {
                candidates.push(format!("{root}/compatible-mode/v1/models"));
            }
        }
    }

    let mut unique: Vec<String> = Vec::with_capacity(candidates.len());
    for c in candidates {
        if !unique.contains(&c) {
            unique.push(c);
        }
    }
    unique
}

/// 由 baseUrl 推导模型列表端点（首选候选；保留旧签名，避免尾斜杠产生 `//`、也避免 `/v1` 被重复拼接）。
#[allow(dead_code)]
pub fn models_url(base: &str) -> String {
    models_url_candidates(base)
        .into_iter()
        .next()
        .unwrap_or_default()
}

/// 去掉 Google/Gemini 目录 `models/<id>` 形式的前缀；无前缀原样返回。
fn strip_models_prefix(name: &str) -> &str {
    name.strip_prefix("models/").unwrap_or(name)
}

/// 从目录条目对象里取模型 id：`slug` 优先 → `id` → `name`（剥离 `models/` 前缀）。
///
/// 对齐 cc-switch `catalog_model_ids`：Codex 远端目录 / 智谱 `/models` 用 `slug`，
/// OpenAI 形用 `id`，Google 目录用 `name`。
fn catalog_id(item: &Value) -> Option<&str> {
    item.get("slug")
        .and_then(Value::as_str)
        .or_else(|| item.get("id").and_then(Value::as_str))
        .or_else(|| item.get("name").and_then(Value::as_str).map(strip_models_prefix))
}

/// 宽容解析 `/models` 响应：兼容 OpenAI 形 `{data:[{id}]}`、`{models:[...]}`、
/// 顶层数组、`data[].name`、`models[].slug` 等；去空白、去重（保序）、上限 500。
pub fn parse_models_response(body: &Value) -> Vec<String> {
    use std::collections::HashSet;
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push = |raw: &str| {
        let item = raw.trim();
        if item.is_empty() || item.len() > 200 {
            return;
        }
        if seen.insert(item.to_string()) {
            out.push(item.to_string());
        }
    };

    if let Some(arr) = body.get("data").and_then(Value::as_array) {
        for item in arr {
            if let Some(id) = catalog_id(item) {
                push(id);
            }
        }
    }
    if let Some(arr) = body.get("models").and_then(Value::as_array) {
        for item in arr {
            if let Some(s) = item.as_str() {
                push(s);
            } else if let Some(id) = catalog_id(item) {
                push(id);
            }
        }
    }
    if let Some(arr) = body.as_array() {
        for item in arr {
            if let Some(s) = item.as_str() {
                push(s);
            } else if let Some(id) = catalog_id(item) {
                push(id);
            }
        }
    }
    out.truncate(500);
    out
}

/// 同步执行一个返回 `Result<T, String>` 的 async 未来（独立工作线程 + 独立 runtime）。
fn run_blocking<F, T>(fut: F) -> Result<T, String>
where
    F: std::future::Future<Output = Result<T, String>> + Send + 'static,
    T: Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::channel::<Result<T, String>>();
    std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                let _ = tx.send(Err(format!("HTTP 运行时初始化失败：{e}")));
                return;
            }
        };
        let _ = tx.send(runtime.block_on(fut));
    });
    rx.recv().map_err(|e| format!("HTTP 工作线程异常：{e}"))?
}

fn build_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .connect_timeout(Duration::from_secs(5))
        .user_agent("buddy-switch-providers/1.0")
        // 不跟随跨主机重定向，避免用户填的地址被 302 引到内网/元数据地址。
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| format!("HTTP 客户端初始化失败：{e}"))
}

/// 按协议加鉴权头：anthropic 用 `x-api-key` + `anthropic-version`；其余用 Bearer。
fn apply_auth(
    req: reqwest::RequestBuilder,
    api_format: &str,
    api_key: &str,
) -> reqwest::RequestBuilder {
    if api_key.is_empty() {
        return req;
    }
    if api_format == "anthropic" {
        req.header("x-api-key", api_key)
            .header("anthropic-version", "2023-06-01")
    } else {
        req.header("Authorization", format!("Bearer {api_key}"))
    }
}

/// 连通性测试（同步）。任何探测级失败都返回 `Ok(ProbeOutcome{ok:false,..})`，
/// 仅在工作线程/运行时异常时返回 `Err`。
///
/// `models_url` 为供应商显式配置的模型列表 URL（O5）；`None` 时按 baseUrl 自动推导。
pub fn probe(
    base_url: &str,
    api_format: &str,
    api_key: &str,
    models_url: Option<&str>,
) -> ProbeOutcome {
    let candidates = models_url_candidates_with_override(base_url, models_url);
    if candidates.is_empty() {
        return ProbeOutcome {
            ok: false,
            status: None,
            latency_ms: 0,
            message: "缺少 Base URL，无法测试连接".to_string(),
            models: None,
        };
    }
    match run_blocking(probe_async(candidates, api_format.to_string(), api_key.to_string())) {
        Ok(outcome) => outcome,
        Err(message) => ProbeOutcome {
            ok: false,
            status: None,
            latency_ms: 0,
            message,
            models: None,
        },
    }
}

async fn probe_async(
    candidates: Vec<String>,
    api_format: String,
    api_key: String,
) -> Result<ProbeOutcome, String> {
    let client = build_client()?;
    let started = Instant::now();
    let mut last_err: Option<String> = None;

    for url in candidates {
        let response = match apply_auth(client.get(&url), &api_format, &api_key).send().await {
            Ok(resp) => resp,
            Err(e) => {
                return Ok(ProbeOutcome {
                    ok: false,
                    status: None,
                    latency_ms: started.elapsed().as_millis() as u64,
                    message: format!("无法连接：{e}"),
                    models: None,
                });
            }
        };
        let latency_ms = started.elapsed().as_millis() as u64;
        let status = response.status();
        let status_code = status.as_u16();
        let text = response.text().await.unwrap_or_default();

        if status.is_success() {
            let parsed: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            let models = if parsed.is_null() {
                None
            } else {
                let list = parse_models_response(&parsed);
                if list.is_empty() { None } else { Some(list) }
            };
            let message = match models.as_ref().map(|m| m.len()) {
                Some(n) => format!("连接成功 · 解析到 {n} 个模型"),
                None => "连接成功（HTTP 200）".to_string(),
            };
            return Ok(ProbeOutcome {
                ok: true,
                status: Some(status_code),
                latency_ms,
                message,
                models,
            });
        }

        if status_code == 401 || status_code == 403 {
            return Ok(ProbeOutcome {
                ok: false,
                status: Some(status_code),
                latency_ms,
                message: format!("Key 无效或无权限（HTTP {status_code}），请检查 API Key 与账号权限"),
                models: None,
            });
        }

        // 404 / 405：端点路径不对，换剥离后缀后的次候选再试；其余状态码直接判失败。
        if status_code == 404 || status_code == 405 {
            let snippet: String = text.chars().take(200).collect();
            last_err = Some(format!("上游返回 HTTP {status_code}：{}", snippet.trim()));
            continue;
        }

        let snippet: String = text.chars().take(200).collect();
        let snippet = snippet.trim();
        let message = if snippet.is_empty() {
            format!("上游返回 HTTP {status_code}")
        } else {
            format!("上游返回 HTTP {status_code}：{snippet}")
        };
        return Ok(ProbeOutcome {
            ok: false,
            status: Some(status_code),
            latency_ms,
            message,
            models: None,
        });
    }

    Ok(ProbeOutcome {
        ok: false,
        status: None,
        latency_ms: started.elapsed().as_millis() as u64,
        message: last_err.unwrap_or_else(|| "所有模型端点候选均不可用".to_string()),
        models: None,
    })
}

/// 抓取模型列表（同步）。失败返回 `ok:false` 结构化结果，不 panic。
///
/// `models_url` 为供应商显式配置的模型列表 URL（O5）；`None` 时按 baseUrl 自动推导。
pub fn fetch_models(
    base_url: &str,
    api_format: &str,
    api_key: &str,
    models_url: Option<&str>,
) -> ModelsOutcome {
    let candidates = models_url_candidates_with_override(base_url, models_url);
    if candidates.is_empty() {
        return ModelsOutcome {
            ok: false,
            models: Vec::new(),
            message: Some("缺少 Base URL，无法抓取模型".to_string()),
        };
    }
    match run_blocking(fetch_async(candidates, api_format.to_string(), api_key.to_string())) {
        Ok(outcome) => outcome,
        Err(message) => ModelsOutcome {
            ok: false,
            models: Vec::new(),
            message: Some(message),
        },
    }
}

async fn fetch_async(
    candidates: Vec<String>,
    api_format: String,
    api_key: String,
) -> Result<ModelsOutcome, String> {
    let client = build_client()?;
    let mut last_err: Option<String> = None;

    for url in candidates {
        let response = match apply_auth(client.get(&url), &api_format, &api_key).send().await {
            Ok(resp) => resp,
            Err(e) => {
                return Ok(ModelsOutcome {
                    ok: false,
                    models: Vec::new(),
                    message: Some(format!("无法连接：{e}")),
                });
            }
        };
        let status = response.status();
        let status_code = status.as_u16();
        let text = response.text().await.unwrap_or_default();

        if status.is_success() {
            let parsed: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            let models = parse_models_response(&parsed);
            if models.is_empty() {
                return Ok(ModelsOutcome {
                    ok: true,
                    models: Vec::new(),
                    message: Some(
                        "连接成功，但未从响应中解析到模型列表（响应格式可能不被支持）".to_string(),
                    ),
                });
            }
            let count = models.len();
            return Ok(ModelsOutcome {
                ok: true,
                models,
                message: Some(format!("获取到 {count} 个模型")),
            });
        }

        // 404 / 405：端点路径不对，换剥离后缀后的次候选再试；其余状态码直接判失败。
        if status_code == 404 || status_code == 405 {
            let snippet: String = text.chars().take(200).collect();
            last_err = Some(format!("上游返回 HTTP {status_code}：{}", snippet.trim()));
            continue;
        }

        let snippet: String = text.chars().take(200).collect();
        let snippet = snippet.trim();
        let message = if snippet.is_empty() {
            format!("上游返回 HTTP {status_code}")
        } else {
            format!("上游返回 HTTP {status_code}：{snippet}")
        };
        return Ok(ModelsOutcome {
            ok: false,
            models: Vec::new(),
            message: Some(message),
        });
    }

    Ok(ModelsOutcome {
        ok: false,
        models: Vec::new(),
        message: Some(last_err.unwrap_or_else(|| "所有模型端点候选均不可用".to_string())),
    })
}

// ---------------------------------------------------------------------------
// O1 · 多端点并发速度测试（对齐 cc-switch services/speedtest.rs）
// ---------------------------------------------------------------------------

/// 单个端点测速结果（序列化为前端 `SpeedtestEndpointResult`）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedtestEndpointResult {
    pub url: String,
    pub latency_ms: Option<u128>,
    pub status: Option<u16>,
    pub error: Option<String>,
}

/// 测速超时钳制：默认 8s，允许 2–30s（对齐 cc-switch speedtest.rs:8-10,120-128）。
pub fn sanitize_speedtest_timeout(timeout_secs: Option<u64>) -> u64 {
    timeout_secs.unwrap_or(8).clamp(2, 30)
}

/// 探测 URL 校验：必须 http(s)、有主机名、禁止内嵌凭据；http 仅限本机回环（防 SSRF）。
/// 与 `providers.rs::validate_base_url` 同口径，供测速 / 可达性探测复用。
pub fn validate_probe_url(raw: &str) -> Result<String, String> {
    let url = raw.trim();
    if url.is_empty() {
        return Err("URL 不能为空".to_string());
    }
    let parsed = reqwest::Url::parse(url)
        .map_err(|_| "URL 无效（需以 http:// 或 https:// 开头）".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("仅支持 http/https URL".to_string());
    }
    if parsed.host_str().is_none() {
        return Err("URL 缺少主机名".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("URL 不能包含用户名/密码（user:pass@）".to_string());
    }
    if parsed.scheme() == "http" {
        let host = parsed.host_str().unwrap_or("");
        let loopback = host == "localhost" || host == "::1" || host.starts_with("127.");
        if !loopback {
            return Err("非本机地址必须使用 https://（http 仅允许 127.0.0.1 / localhost）".to_string());
        }
    }
    if url.chars().count() > 512 {
        return Err("URL 过长（≤512 字符）".to_string());
    }
    Ok(url.to_string())
}

/// 把 reqwest 错误归类为固定中文文案；**不使用 `e.to_string()`**，避免 URL 查询参数里的
/// Key/token 进入错误信息（对齐 cc-switch stream_check.rs:348-365「去掉 URL」的安全口径）。
fn classify_probe_error(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "请求超时".to_string()
    } else if e.is_connect() {
        "连接失败（连接被拒绝 / DNS 解析失败 / TLS 握手失败）".to_string()
    } else {
        "网络请求失败".to_string()
    }
}

/// 并发测速（同步入口）。单端点校验 / 请求失败都收敛为该端点的 `error` 字段，不整体 Err。
pub fn speedtest_endpoints(
    urls: Vec<String>,
    timeout_secs: Option<u64>,
) -> Vec<SpeedtestEndpointResult> {
    match run_blocking(speedtest_endpoints_async(urls, timeout_secs)) {
        Ok(results) => results,
        Err(message) => vec![SpeedtestEndpointResult {
            url: String::new(),
            latency_ms: None,
            status: None,
            error: Some(message),
        }],
    }
}

/// 并发测速异步实现：每端点先热身请求（忽略结果，复用连接），第二次请求计时。
pub async fn speedtest_endpoints_async(
    urls: Vec<String>,
    timeout_secs: Option<u64>,
) -> Result<Vec<SpeedtestEndpointResult>, String> {
    if urls.is_empty() {
        return Ok(Vec::new());
    }
    let timeout = Duration::from_secs(sanitize_speedtest_timeout(timeout_secs));
    let client = build_client()?;
    let mut results: Vec<Option<SpeedtestEndpointResult>> = vec![None; urls.len()];
    let mut tasks = Vec::new();

    for (idx, raw) in urls.into_iter().enumerate() {
        let trimmed = raw.trim().to_string();
        if trimmed.is_empty() {
            results[idx] = Some(SpeedtestEndpointResult {
                url: raw,
                latency_ms: None,
                status: None,
                error: Some("URL 不能为空".to_string()),
            });
            continue;
        }
        match validate_probe_url(&trimmed) {
            Ok(url) => tasks.push((idx, url)),
            Err(err) => results[idx] = Some(SpeedtestEndpointResult {
                url: trimmed,
                latency_ms: None,
                status: None,
                error: Some(err),
            }),
        }
    }

    let futures = tasks.into_iter().map(|(idx, url)| {
        let client = client.clone();
        async move {
            // 热身：忽略结果，仅用于复用连接 / 绕过首包惩罚（cc-switch speedtest.rs:74-79）。
            let _ = client.get(&url).timeout(timeout).send().await;

            let start = Instant::now();
            let outcome = match client.get(&url).timeout(timeout).send().await {
                Ok(resp) => SpeedtestEndpointResult {
                    url: url.clone(),
                    latency_ms: Some(start.elapsed().as_millis()),
                    status: Some(resp.status().as_u16()),
                    error: None,
                },
                Err(e) => SpeedtestEndpointResult {
                    url: url.clone(),
                    latency_ms: None,
                    status: e.status().map(|s| s.as_u16()),
                    error: Some(classify_probe_error(&e)),
                },
            };
            (idx, outcome)
        }
    });

    for (idx, outcome) in futures_util::future::join_all(futures).await {
        results[idx] = Some(outcome);
    }
    Ok(results.into_iter().flatten().collect())
}

// ---------------------------------------------------------------------------
// O2 · 纯可达性流检查（对齐 cc-switch services/stream_check.rs）
//
// 语义：GET baseUrl 仅读响应头，**任意 HTTP 状态码（200/401/403/404/5xx）即可达**；
// 只有 DNS / 连接被拒 / TLS / 超时等网络级错误判不可达。不发模型请求、不带鉴权头。
// ---------------------------------------------------------------------------

/// 可达性检查结果（序列化为前端 `ReachabilityResult`）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReachabilityResult {
    /// operational / degraded / failed
    pub status: String,
    pub success: bool,
    pub message: String,
    pub response_time_ms: Option<u64>,
    pub http_status: Option<u16>,
    /// timeout / connect / network / invalid / runtime
    pub error_kind: Option<String>,
    pub retry_count: u32,
}

/// 可达性降级阈值（毫秒）：TTFB 超过该值标 degraded（对齐 cc-switch stream_check.rs:61）。
pub const REACHABILITY_DEGRADED_THRESHOLD_MS: u64 = 6000;

/// 成功时按 TTFB 判定 operational / degraded（纯函数，便于单测）。
pub fn reachability_health_label(response_time_ms: u64) -> &'static str {
    if response_time_ms <= REACHABILITY_DEGRADED_THRESHOLD_MS {
        "operational"
    } else {
        "degraded"
    }
}

/// 把探测原始结果包装成 [`ReachabilityResult`]（纯函数；任意 HTTP 状态即成功）。
pub fn build_reachability_result(
    result: Result<u16, (String, String)>,
    response_time_ms: u64,
    retry_count: u32,
) -> ReachabilityResult {
    match result {
        Ok(status) => ReachabilityResult {
            status: reachability_health_label(response_time_ms).to_string(),
            success: true,
            message: format!("可达（HTTP {status}）"),
            response_time_ms: Some(response_time_ms),
            http_status: Some(status),
            error_kind: None,
            retry_count,
        },
        Err((kind, message)) => ReachabilityResult {
            status: "failed".to_string(),
            success: false,
            message,
            response_time_ms: Some(response_time_ms),
            http_status: None,
            error_kind: Some(kind),
            retry_count,
        },
    }
}

/// 可达性检查（同步入口）。超时类失败最多重试 1 次（对齐 cc-switch stream_check.rs:97-138）。
pub fn reachability_check(base_url: &str, timeout_secs: Option<u64>) -> ReachabilityResult {
    match run_blocking(reachability_check_async(base_url.to_string(), timeout_secs)) {
        Ok(result) => result,
        Err(message) => ReachabilityResult {
            status: "failed".to_string(),
            success: false,
            message,
            response_time_ms: None,
            http_status: None,
            error_kind: Some("runtime".to_string()),
            retry_count: 0,
        },
    }
}

async fn reachability_check_async(
    base_url: String,
    timeout_secs: Option<u64>,
) -> Result<ReachabilityResult, String> {
    let timeout = Duration::from_secs(sanitize_speedtest_timeout(timeout_secs));
    let client = build_client()?;
    let mut retry_count = 0u32;
    loop {
        let start = Instant::now();
        let probe = probe_reachability_once(&client, &base_url, timeout).await;
        let elapsed = start.elapsed().as_millis() as u64;
        match probe {
            Ok(status) => {
                return Ok(build_reachability_result(Ok(status), elapsed, retry_count));
            }
            Err((kind, message)) => {
                // 仅超时类网络抖动值得重试；连接被拒 / DNS 失败立即返回。
                if kind == "timeout" && retry_count < 1 {
                    retry_count += 1;
                    continue;
                }
                return Ok(build_reachability_result(
                    Err((kind, message)),
                    elapsed,
                    retry_count,
                ));
            }
        }
    }
}

/// 单次可达性探测：GET baseUrl，收到响应头即返回状态码；不读 body、不跟随重定向。
async fn probe_reachability_once(
    client: &reqwest::Client,
    base_url: &str,
    timeout: Duration,
) -> Result<u16, (String, String)> {
    let url = base_url.trim();
    if url.is_empty() {
        return Err(("invalid".to_string(), "Base URL 为空".to_string()));
    }
    let request = client
        .get(url)
        .timeout(timeout)
        .header("accept", "*/*")
        .header("accept-encoding", "identity");
    match request.send().await {
        Ok(resp) => Ok(resp.status().as_u16()),
        Err(e) => Err(classify_reachability_error(&e)),
    }
}

/// 可达性错误分类（kind, 中文消息）；消息不含 URL。
fn classify_reachability_error(e: &reqwest::Error) -> (String, String) {
    if e.is_timeout() {
        ("timeout".to_string(), "请求超时".to_string())
    } else if e.is_connect() {
        (
            "connect".to_string(),
            "无法连接（连接被拒绝 / DNS 解析失败 / TLS 握手失败）".to_string(),
        )
    } else {
        ("network".to_string(), "网络请求失败".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn normalize_base_url_strips_slash_and_endpoint_suffix() {
        assert_eq!(normalize_base_url("  https://api.x.com/v1/  "), "https://api.x.com/v1");
        assert_eq!(normalize_base_url("https://api.x.com/v1/chat/completions"), "https://api.x.com/v1");
        assert_eq!(normalize_base_url("https://api.x.com/v1/messages/"), "https://api.x.com/v1");
        assert_eq!(normalize_base_url("https://api.x.com"), "https://api.x.com");
    }

    #[test]
    fn models_url_avoids_double_slash_and_duplicated_v1() {
        assert_eq!(models_url("https://api.deepseek.com/v1/"), "https://api.deepseek.com/v1/models");
        assert_eq!(models_url("https://api.deepseek.com/v1"), "https://api.deepseek.com/v1/models");
        assert_eq!(models_url("https://open.bigmodel.cn/api/paas/v4"), "https://open.bigmodel.cn/api/paas/v4/models");
        assert_eq!(models_url("https://api.anthropic.com"), "https://api.anthropic.com/v1/models");
        assert_eq!(models_url("https://api.deepseek.com/anthropic"), "https://api.deepseek.com/anthropic/v1/models");
        assert_eq!(models_url("http://localhost:11434/v1"), "http://localhost:11434/v1/models");
        // 已带 /models 不重复拼接
        assert_eq!(models_url("https://api.x.com/v1/models"), "https://api.x.com/v1/models");
        // 空地址
        assert_eq!(models_url(""), "");
    }

    #[test]
    fn parse_models_openai_data_shape() {
        let body = json!({"object":"list","data":[{"id":"gpt-4o","object":"model"},{"id":"gpt-4o-mini"}]});
        assert_eq!(parse_models_response(&body), vec!["gpt-4o", "gpt-4o-mini"]);
    }

    #[test]
    fn parse_models_models_array_and_name_fallback() {
        let body = json!({"models":[{"id":"a"},{"name":"b"},"c"]});
        assert_eq!(parse_models_response(&body), vec!["a", "b", "c"]);
    }

    #[test]
    fn parse_models_top_level_array_and_dedup() {
        let body = json!([{"id":"x"},{"id":"x"},"y"]);
        assert_eq!(parse_models_response(&body), vec!["x", "y"]);
    }

    #[test]
    fn parse_models_empty_and_garbage() {
        assert!(parse_models_response(&json!({})).is_empty());
        assert!(parse_models_response(&json!({"data":[]})).is_empty());
        assert!(parse_models_response(&json!("nope")).is_empty());
    }

    #[test]
    fn candidates_plain_root_and_trailing_slash() {
        assert_eq!(
            models_url_candidates("https://api.siliconflow.cn"),
            vec!["https://api.siliconflow.cn/v1/models"]
        );
        assert_eq!(
            models_url_candidates("https://api.siliconflow.cn/"),
            vec!["https://api.siliconflow.cn/v1/models"]
        );
        assert!(models_url_candidates("").is_empty());
    }

    #[test]
    fn candidates_version_segment_adds_models_then_v1_fallback() {
        // 智谱 / Z.ai Coding Plan 端点以 /v4 结尾：{base}/models 在前，{base}/v1/models 兜底。
        assert_eq!(
            models_url_candidates("https://open.bigmodel.cn/api/coding/paas/v4"),
            vec![
                "https://open.bigmodel.cn/api/coding/paas/v4/models",
                "https://open.bigmodel.cn/api/coding/paas/v4/v1/models"
            ]
        );
        // 已是 /v1：不再追加 v1/models 兜底。
        assert_eq!(
            models_url_candidates("https://api.example.com/v1"),
            vec!["https://api.example.com/v1/models"]
        );
    }

    #[test]
    fn candidates_strip_compat_suffix_and_dedupe() {
        assert_eq!(
            models_url_candidates("https://api.deepseek.com/anthropic"),
            vec![
                "https://api.deepseek.com/anthropic/v1/models",
                "https://api.deepseek.com/v1/models",
                "https://api.deepseek.com/models"
            ]
        );
        // 最长后缀优先：/api/anthropic 整体剥离，不留残缺的 /api 根。
        assert_eq!(
            models_url_candidates("https://api.z.ai/api/anthropic"),
            vec![
                "https://api.z.ai/api/anthropic/v1/models",
                "https://api.z.ai/v1/models",
                "https://api.z.ai/models"
            ]
        );
        // 命中兼容后缀但已是版本段路径，去重后不重复。
        assert_eq!(
            models_url_candidates("https://ark.cn-beijing.volces.com/api/coding"),
            vec![
                "https://ark.cn-beijing.volces.com/api/coding/v1/models",
                "https://ark.cn-beijing.volces.com/v1/models",
                "https://ark.cn-beijing.volces.com/models"
            ]
        );
    }

    #[test]
    fn candidates_apps_anthropic_adds_compatible_mode() {
        // 阿里云百炼 / 千问 Token Plan：/apps/anthropic 入口的模型列表只在
        // /compatible-mode/v1/models 下（cc-switch model_fetch.rs:379-383）。
        assert_eq!(
            models_url_candidates("https://dashscope.aliyuncs.com/apps/anthropic"),
            vec![
                "https://dashscope.aliyuncs.com/apps/anthropic/v1/models",
                "https://dashscope.aliyuncs.com/v1/models",
                "https://dashscope.aliyuncs.com/models",
                "https://dashscope.aliyuncs.com/compatible-mode/v1/models"
            ]
        );
        // 非 /apps/anthropic 后缀不追加该候选。
        assert!(
            !models_url_candidates("https://api.deepseek.com/anthropic")
                .iter()
                .any(|u| u.contains("compatible-mode"))
        );
    }

    #[test]
    fn parse_models_slug_precedence_and_models_prefix_strip() {
        // Codex / 智谱目录：slug 优先于 id；Google 目录 name 剥掉 models/ 前缀。
        let body = json!({"models":[
            {"slug":"glm-4.7","id":"openai-shaped"},
            {"id":"openai-id"},
            {"name":"models/gemini-a"},
            {"name":"models/"},
            {}
        ]});
        assert_eq!(
            parse_models_response(&body),
            vec!["glm-4.7", "openai-id", "gemini-a"]
        );
    }

    #[test]
    fn parse_models_data_uses_slug_then_id_then_name() {
        let body = json!({"data":[
            {"slug":"codex-1","id":"dup"},
            {"id":"plain"},
            {"name":"models/claude-sonnet"}
        ]});
        assert_eq!(
            parse_models_response(&body),
            vec!["codex-1", "plain", "claude-sonnet"]
        );
    }

    // ---- O5 modelsUrl 显式覆写 -------------------------------------------

    #[test]
    fn models_url_override_wins_and_blank_falls_back() {
        // 覆写非空：只返回该地址，不做 base 推导。
        assert_eq!(
            models_url_candidates_with_override(
                "https://api.x.com/v1",
                Some("https://custom.example.com/models")
            ),
            vec!["https://custom.example.com/models"]
        );
        // 空白覆写 / None：回退到 base 候选推导。
        assert_eq!(
            models_url_candidates_with_override("https://api.x.com/v1", Some("   ")),
            models_url_candidates("https://api.x.com/v1")
        );
        assert_eq!(
            models_url_candidates_with_override("https://api.x.com/v1", None),
            models_url_candidates("https://api.x.com/v1")
        );
    }

    // ---- O1 speedtest 纯逻辑 ---------------------------------------------

    #[test]
    fn speedtest_timeout_clamps_to_2_30_default_8() {
        assert_eq!(sanitize_speedtest_timeout(None), 8);
        assert_eq!(sanitize_speedtest_timeout(Some(1)), 2);
        assert_eq!(sanitize_speedtest_timeout(Some(999)), 30);
        assert_eq!(sanitize_speedtest_timeout(Some(10)), 10);
    }

    #[test]
    fn probe_url_validation_blocks_credentials_and_nonloopback_http() {
        assert!(validate_probe_url("https://u:p@api.x.com").is_err());
        assert!(validate_probe_url("http://192.168.1.10:11434/v1").is_err());
        assert!(validate_probe_url("http://127.0.0.1:11434/v1").is_ok());
        assert!(validate_probe_url("http://localhost:11434").is_ok());
        assert!(validate_probe_url("ftp://api.x.com").is_err());
        assert!(validate_probe_url("not-a-url").is_err());
        assert!(validate_probe_url("").is_err());
    }

    // ---- O2 reachability 纯逻辑 ------------------------------------------

    #[test]
    fn reachability_any_http_status_is_reachable_and_slow_is_degraded() {
        for status in [200u16, 401, 403, 404, 429, 500, 503] {
            let result = build_reachability_result(Ok(status), 100, 0);
            assert!(result.success, "HTTP {status} 应判可达");
            assert_eq!(result.http_status, Some(status));
            assert_eq!(result.status, "operational");
        }
        let slow = build_reachability_result(Ok(200), 7000, 0);
        assert_eq!(slow.status, "degraded");
        assert!(slow.success);

        let failed = build_reachability_result(
            Err(("timeout".to_string(), "请求超时".to_string())),
            8000,
            1,
        );
        assert!(!failed.success);
        assert_eq!(failed.status, "failed");
        assert_eq!(failed.error_kind.as_deref(), Some("timeout"));
        assert_eq!(failed.retry_count, 1);
        assert!(failed.http_status.is_none());
    }

    // ---- O1/O2 本地 mock server 端到端（不联网） -------------------------

    async fn spawn_raw_server(response: &'static str) -> std::net::SocketAddr {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = [0u8; 2048];
                let _ = socket.read(&mut buf).await;
                let _ = socket.write_all(response.as_bytes()).await;
            }
        });
        addr
    }

    #[tokio::test]
    async fn speedtest_async_reports_latency_and_status() {
        let addr = spawn_raw_server(
            "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok",
        )
        .await;
        let results = speedtest_endpoints_async(vec![format!("http://{addr}/")], Some(5))
            .await
            .unwrap();
        assert_eq!(results.len(), 1);
        let result = &results[0];
        assert_eq!(result.status, Some(200));
        assert!(result.latency_ms.is_some());
        assert!(result.error.is_none());
    }

    #[tokio::test]
    async fn reachability_404_is_reachable() {
        let addr = spawn_raw_server(
            "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
        )
        .await;
        let result = reachability_check_async(format!("http://{addr}/"), Some(5))
            .await
            .unwrap();
        assert!(result.success, "{}", result.message);
        assert_eq!(result.http_status, Some(404));
        assert_eq!(result.status, "operational");
    }

    #[tokio::test]
    async fn reachability_redirect_301_is_reachable_without_following() {
        let addr = spawn_raw_server(
            "HTTP/1.1 301 Moved Permanently\r\nlocation: /v1\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
        )
        .await;
        let result = reachability_check_async(format!("http://{addr}/"), Some(5))
            .await
            .unwrap();
        assert!(result.success, "{}", result.message);
        assert_eq!(result.http_status, Some(301));
    }

    #[tokio::test]
    async fn reachability_closed_port_is_failed_network_error() {
        // 关闭刚绑定的临时端口：不同 OS / 沙箱可能回 RST（connect）或丢 SYN（timeout），
        // 这里只锁定「网络级不可达 → failed 且带错误类别」，不把平台相关的细分归类写死。
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let result = reachability_check_async(format!("http://{addr}/"), Some(2))
            .await
            .unwrap();
        assert!(!result.success);
        assert!(matches!(
            result.error_kind.as_deref(),
            Some("connect" | "timeout" | "network")
        ));
        assert!(result.message.contains("无法连接") || result.message.contains("超时") || result.message.contains("网络"));
    }
}
