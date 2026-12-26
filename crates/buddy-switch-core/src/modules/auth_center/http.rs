//! 授权中心 HTTP 传输抽象。
//!
//! - 生产实现 [`ReqwestTransport`]：复用 core 既有 reqwest(rustls) 出站栈；每次请求在独立 OS 线程 +
//!   单线程 tokio runtime 上执行，因此在同步函数 / 异步 handler / Tauri 命令里都能安全调用
//!   （不会触发 “Cannot start a runtime from within a runtime”）。
//! - 测试注入 [`FakeTransport`]：按顺序吐预设响应并记录请求，零网络。

use std::future::Future;
#[cfg(test)]
use std::collections::VecDeque;
#[cfg(test)]
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};

/// 一次出站请求描述（adapter 只产出它，不发网络）。
#[derive(Clone, Debug, PartialEq)]
pub struct HttpRequest {
    /// `GET` | `POST`
    pub method: &'static str,
    pub url: String,
    /// `application/x-www-form-urlencoded` 表单体（OAuth 设备流 / token 交换）。
    pub form: Option<Vec<(String, String)>>,
    /// JSON 请求体（额度查询等）。
    pub json_body: Option<Value>,
    /// 原始字节体（gRPC-web 二进制帧等，如 Grok 账单端点）。
    pub raw_body: Option<Vec<u8>>,
    pub headers: Vec<(String, String)>,
}

impl HttpRequest {
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            method: "GET",
            url: url.into(),
            form: None,
            json_body: None,
            raw_body: None,
            headers: Vec::new(),
        }
    }

    pub fn post_form(url: impl Into<String>, form: Vec<(String, String)>) -> Self {
        Self {
            method: "POST",
            url: url.into(),
            form: Some(form),
            json_body: None,
            raw_body: None,
            headers: vec![(
                "Accept".to_string(),
                "application/json".to_string(),
            )],
        }
    }

    pub fn post_json(url: impl Into<String>, body: Value) -> Self {
        Self {
            method: "POST",
            url: url.into(),
            form: None,
            json_body: Some(body),
            raw_body: None,
            headers: vec![(
                "Accept".to_string(),
                "application/json".to_string(),
            )],
        }
    }

    /// 原始字节体 POST（gRPC-web 等非 JSON 请求体）。
    pub fn post_raw(url: impl Into<String>, content_type: &str, body: Vec<u8>) -> Self {
        Self {
            method: "POST",
            url: url.into(),
            form: None,
            json_body: None,
            raw_body: Some(body),
            headers: vec![("Content-Type".to_string(), content_type.to_string())],
        }
    }

    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    pub fn with_json(mut self, body: Value) -> Self {
        self.json_body = Some(body);
        self
    }

    pub fn bearer(mut self, token: &str) -> Self {
        self.headers
            .push(("Authorization".to_string(), format!("Bearer {token}")));
        self
    }
}

/// 出站响应：状态码 + 已解析 JSON 体（非 JSON 时回退 `{ "raw": "<text>" }`）+ 响应头 + 原始字节。
///
/// `raw_bytes` 供二进制响应（gRPC-web protobuf）使用；`headers` 让调用方能读到
/// trailers-only 响应头里的 `grpc-status`（名字统一小写）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Value,
    pub headers: Vec<(String, String)>,
    pub raw_bytes: Option<Vec<u8>>,
}

impl HttpResponse {
    pub fn ok(body: Value) -> Self {
        Self {
            status: 200,
            body,
            headers: Vec::new(),
            raw_bytes: None,
        }
    }

    /// 200 + 原始字节体（测试 / 二进制响应）。
    pub fn ok_bytes<B: Into<Vec<u8>>>(bytes: B) -> Self {
        Self {
            status: 200,
            body: Value::Null,
            headers: Vec::new(),
            raw_bytes: Some(bytes.into()),
        }
    }

    /// 读某个响应头（大小写不敏感）。
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

pub trait HttpTransport: Send + Sync {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, String>;
}

/// 生产实现：reqwest 阻塞桥（独立线程 + current_thread runtime）。
#[derive(Debug, Default)]
pub struct ReqwestTransport;

impl ReqwestTransport {
    pub fn new() -> Self {
        Self
    }
}

fn run_blocking<F: Future<Output = Result<HttpResponse, String>> + Send + 'static>(
    future_factory: impl FnOnce() -> F + Send + 'static,
) -> Result<HttpResponse, String> {
    let handle = std::thread::Builder::new()
        .name("auth-center-http".to_string())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| format!("初始化 HTTP 运行时失败: {error}"))?;
            runtime.block_on(future_factory())
        })
        .map_err(|error| format!("启动 HTTP 线程失败: {error}"))?;
    match handle.join() {
        Ok(result) => result,
        Err(_) => Err("HTTP 请求线程异常退出".to_string()),
    }
}

impl HttpTransport for ReqwestTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
        let request = request.clone();
        run_blocking(move || async move {
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .map_err(|error| format!("初始化 HTTP 客户端失败: {error}"))?;
            let method = if request.method.eq_ignore_ascii_case("GET") {
                reqwest::Method::GET
            } else {
                reqwest::Method::POST
            };
            let mut builder = client.request(method, &request.url);
            for (name, value) in &request.headers {
                builder = builder.header(name, value);
            }
            if let Some(form) = &request.form {
                builder = builder.form(form);
            }
            if let Some(body) = &request.json_body {
                builder = builder.json(body);
            }
            if let Some(raw) = &request.raw_body {
                builder = builder.body(raw.clone());
            }
            let response = builder
                .send()
                .await
                .map_err(|error| format!("请求 {} 失败: {error}", request.url))?;
            let status = response.status().as_u16();
            let headers: Vec<(String, String)> = response
                .headers()
                .iter()
                .filter_map(|(name, value)| {
                    value
                        .to_str()
                        .ok()
                        .map(|text| (name.as_str().to_ascii_lowercase(), text.to_string()))
                })
                .collect();
            let bytes = response
                .bytes()
                .await
                .map_err(|error| format!("读取 {} 响应失败: {error}", request.url))?;
            let body = match serde_json::from_slice::<Value>(&bytes) {
                Ok(value) => value,
                Err(_) => json!({ "raw": String::from_utf8_lossy(&bytes) }),
            };
            Ok(HttpResponse {
                status,
                body,
                headers,
                raw_bytes: Some(bytes.to_vec()),
            })
        })
    }
}

/// 测试替身：按队列吐响应（用尽后返回 500），并记录收到的全部请求。
#[cfg(test)]
pub struct FakeTransport {
    queued: Mutex<VecDeque<Result<HttpResponse, String>>>,
    pub requests: Mutex<Vec<HttpRequest>>,
}

#[cfg(test)]
impl FakeTransport {
    pub fn new(responses: Vec<Result<HttpResponse, String>>) -> Self {
        Self {
            queued: Mutex::new(responses.into()),
            requests: Mutex::new(Vec::new()),
        }
    }

    pub fn push(&self, response: Result<HttpResponse, String>) {
        self.queued.lock().unwrap().push_back(response);
    }

    pub fn take_requests(&self) -> Vec<HttpRequest> {
        std::mem::take(&mut *self.requests.lock().unwrap())
    }
}

#[cfg(test)]
impl HttpTransport for FakeTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
        self.requests.lock().unwrap().push(request.clone());
        self.queued
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Ok(HttpResponse {
                status: 500,
                body: json!({ "error": "fake_exhausted" }),
                ..Default::default()
            }))
    }
}