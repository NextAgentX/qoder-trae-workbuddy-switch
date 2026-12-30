//! FP-28 · OTLP/HTTP 导出配置、信封规范、脱敏、分批与传输 trait（MG-25-01）。
//!
//! # 上游源码锚点（magpie 固定快照 `1161d7fa`，只读）
//!
//! - `internal/otlp/otel.go:25-36`：队列 / 批次 / 正文字节预算常量
//!   （`otelQueueSize=128`、`otelBatchSize=32`、`otelBodiesBatch=4`、
//!   `otelQueueBytes=128 MiB`、`otelBodiesBatchBytes=16 MiB`）。
//! - `internal/otlp/otel.go:338-433`：出站 `send`：端点拼接、415 编码自适应、
//!   重试分类（429 / 502 / 503 / 504 可重试）、`Retry-After` 优先、退避封顶 60s、
//!   最多 3 次尝试。
//! - `internal/otlp/otel.go:340-342`：通用端点去尾斜杠、剥离已有 `/v1/traces` /
//!   `/v1/metrics` 后缀后再追加 `/v1/<signal>`；信号专属端点原样保留。
//! - `internal/otlp/otel_wire.go:89-94`：`resourceSpans` / `scopeSpans` 信封结构。
//! - `internal/otlp/otel_wire.go:156-159`：span 字段 `traceId/spanId` hex、
//!   `startTimeUnixNano/endTimeUnixNano` **字符串**、`kind`、`flags`、`status.code`。
//! - `internal/otlp/otel_wire.go:21-26`：属性 AnyValue 编码（`stringValue` /
//!   `intValue` 十进制字符串）。
//! - `internal/otlp/otel_wire.go:254-275`：Histogram 点 `count` / `bucketCounts`
//!   为十进制字符串。
//! - `internal/settings/otel.go:63-94`：环境变量优先于保存设置；仅设 endpoint 不开
//!   导出；`MAGPIE_OTEL_HEADERS` 逗号分隔 `name=value`，值 percent-unescape。
//! - `internal/settings/otel.go:35-56`：端点必须 http/https、无凭据 / 查询 / 片段；
//!   禁止覆写 `Content-Type` / `Content-Length` / `Host`。
//!
//! 本仓实现同时识别 OpenTelemetry 标准变量族 `OTEL_EXPORTER_OTLP_*` 与上游
//! `MAGPIE_OTEL_*` 别名（标准名优先）。Protobuf wire 编码仅保留协商决策
//! （[`ContentType`]），JSON 信封为本仓自足实现，不依赖外部服务端。

use std::collections::BTreeMap;

use base64::Engine as _;
use serde_json::{Map, Value};

use super::err::ObsError;

/// OTLP 信号类别。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum OtlpSignal {
    Traces,
    Metrics,
    Logs,
}

impl OtlpSignal {
    /// OTLP/HTTP 路径尾段（`/v1/<signal>`）。
    pub fn wire_path(self) -> &'static str {
        match self {
            OtlpSignal::Traces => "traces",
            OtlpSignal::Metrics => "metrics",
            OtlpSignal::Logs => "logs",
        }
    }

    pub fn as_str(self) -> &'static str {
        self.wire_path()
    }
}

/// 编码形式（415 自适应决策用；上游 `otel.go:375-386`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentType {
    Json,
    Protobuf,
}

/// 收到 415 时切换编码形式：JSON ↔ Protobuf；未收到 415 保持现状。
pub fn negotiate_form(current: ContentType, got_415: bool) -> ContentType {
    match (current, got_415) {
        (ContentType::Json, true) => ContentType::Protobuf,
        (ContentType::Protobuf, true) => ContentType::Json,
        (form, _) => form,
    }
}

/// 出站重试分类（上游 `otel.go:411`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetryClass {
    /// 2xx：成功。
    Ok,
    /// 4xx（除 429）：不可重试。
    NonRetryable,
    /// 429 与 5xx：可重试。
    Retryable,
}

/// 最多重试次数（上游 `otel.go:351`：`attempt < 3`）。
pub const MAX_ATTEMPTS: u32 = 3;
/// 退避 / Retry-After 封顶秒数（上游 `otel.go:413,424`：`min(n, 60)`）。
pub const MAX_RETRY_DELAY_SECS: u32 = 60;

/// 按状态码分类：429 与 5xx 可重试，其余 4xx 不可重试。
pub fn classify_status(status: u16) -> RetryClass {
    match status {
        200..=299 => RetryClass::Ok,
        429 => RetryClass::Retryable,
        400..=499 => RetryClass::NonRetryable,
        500..=599 => RetryClass::Retryable,
        _ => RetryClass::NonRetryable,
    }
}

/// 计算第 `attempt`（0 起）次失败后的退避秒数。
///
/// `Retry-After`（秒）优先于本地指数退避；两者都封顶 [`MAX_RETRY_DELAY_SECS`]；
/// 已达 [`MAX_ATTEMPTS`] 次则返回 `None`（丢弃批次）。
pub fn retry_delay_secs(
    attempt: u32,
    retry_after: Option<u32>,
    base_secs: u32,
) -> Option<u32> {
    if attempt + 1 >= MAX_ATTEMPTS {
        return None;
    }
    let local = base_secs.saturating_mul(1u32 << attempt.min(4));
    let delay = retry_after.unwrap_or(local);
    Some(delay.min(MAX_RETRY_DELAY_SECS))
}

// ───────────────────────────── 配置 ─────────────────────────────

/// OTLP 导出配置（纯数据，可序列化快照）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtlpConfig {
    /// 显式开关；仅设 endpoint 不开启导出（上游 `settings/otel.go:59`）。
    pub enabled: bool,
    /// 通用 base URL（可含 Langfuse `/api/public/otel` 前缀）。
    pub endpoint: String,
    /// 信号专属端点（原样保留，不再追加 `/v1/<signal>`）。
    pub traces_endpoint: Option<String>,
    pub metrics_endpoint: Option<String>,
    pub logs_endpoint: Option<String>,
    /// 出站 headers（敏感值在快照 / Debug 中脱敏）。
    pub headers: BTreeMap<String, String>,
    /// 指标导出单独开关（默认关）。
    pub metrics: bool,
    /// 本地 Agent 会话追踪单独开关（默认关）。
    pub sessions: bool,
    /// 请求 / 响应正文随 span 导出（默认关）。
    pub bodies: bool,
    /// 正文不截断（仅 `bodies` 开启时有意义）。
    pub bodies_whole: bool,
    /// resource 属性（已合并 `OTEL_SERVICE_NAME` / `OTEL_RESOURCE_ATTRIBUTES`）。
    pub resource_attributes: BTreeMap<String, String>,
}

impl Default for OtlpConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            endpoint: String::new(),
            traces_endpoint: None,
            metrics_endpoint: None,
            logs_endpoint: None,
            headers: BTreeMap::new(),
            metrics: false,
            sessions: false,
            bodies: false,
            bodies_whole: false,
            resource_attributes: BTreeMap::new(),
        }
    }
}

fn env_pair(lookup: &dyn Fn(&str) -> Option<String>, standard: &str, alias: &str) -> Option<String> {
    lookup(standard).or_else(|| lookup(alias))
}

fn env_triple(
    lookup: &dyn Fn(&str) -> Option<String>,
    a: &str,
    b: &str,
    c: &str,
) -> Option<String> {
    lookup(a).or_else(|| lookup(b)).or_else(|| lookup(c))
}

fn parse_bool(raw: &str, name: &str) -> Result<bool, ObsError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "on" | "yes" => Ok(true),
        "false" | "0" | "off" | "no" => Ok(false),
        _ => Err(ObsError::InvalidInput(format!("{name} 必须为 true/false"))),
    }
}

/// percent-unescape 单个片段（`%XX`）；`+` 保持字面量（非 form 编码，上游
/// `otel_resource.go:97` 同语义）。
pub fn percent_unescape(s: &str) -> Result<String, ObsError> {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            match (hi, lo) {
                (Some(h), Some(l)) => {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                    continue;
                }
                _ => {
                    return Err(ObsError::InvalidInput(format!(
                        "非法 percent 转义：{}",
                        &s[i..]
                    )))
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).map_err(|e| ObsError::InvalidInput(e.to_string()))
}

/// 解析 `OTEL_EXPORTER_OTLP_HEADERS`：逗号分隔 `name=value`，值 percent-unescape。
pub fn parse_headers(raw: &str) -> Result<BTreeMap<String, String>, ObsError> {
    let mut headers = BTreeMap::new();
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(headers);
    }
    for pair in raw.split(',') {
        let pair = pair.trim();
        if pair.is_empty() {
            continue;
        }
        let (name, value) = pair
            .split_once('=')
            .ok_or_else(|| ObsError::Header(format!("header 缺少 '='：{pair}")))?;
        let name = name.trim().to_string();
        let value = percent_unescape(value.trim())?;
        if name.is_empty() {
            return Err(ObsError::Header("header 名为空".to_string()));
        }
        headers.insert(name, value);
    }
    Ok(headers)
}

/// 敏感 header 名（Authorization / token / secret / key / cookie 等）。
///
/// 与 `fusion_cfg_env::env_compat` 的脱敏口径一致：头信息 / 令牌 / 密钥 / 授权类
/// 键名的值在快照与日志中必须脱敏。
pub fn is_sensitive_header(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("authorization")
        || lower.contains("proxy-authorization")
        || lower.contains("cookie")
        || lower.contains("token")
        || lower.contains("secret")
        || lower.contains("password")
        || lower.contains("signature")
        || lower.contains("x-api-key")
        || lower.contains("api-key")
        || lower.ends_with("-key")
        || lower.ends_with("_key")
}

/// 禁止客户端覆写的 hop-by-hop / 框架保留头（上游 `settings/otel.go:46`）。
pub const RESERVED_HEADERS: &[&str] = &["content-type", "content-length", "host"];

/// 把 headers 中的敏感值替换为 `<redacted>`，键名保留。
pub fn redact_headers(headers: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    headers
        .iter()
        .map(|(k, v)| {
            let v = if is_sensitive_header(k) {
                "<redacted>".to_string()
            } else {
                v.clone()
            };
            (k.clone(), v)
        })
        .collect()
}

fn validate_endpoint(endpoint: &str) -> Result<(), ObsError> {
    if endpoint.is_empty() {
        return Ok(());
    }
    let rest = endpoint
        .split_once("://")
        .ok_or_else(|| ObsError::Endpoint("缺少 scheme（http/https）".to_string()))?;
    let scheme = rest.0;
    if scheme != "http" && scheme != "https" {
        return Err(ObsError::Endpoint(format!(
            "scheme 必须是 http/https，实际 {scheme}"
        )));
    }
    let host_part = rest.1.split('/').next().unwrap_or("");
    if host_part.is_empty() {
        return Err(ObsError::Endpoint("主机名为空".to_string()));
    }
    if host_part.contains('@') {
        return Err(ObsError::Endpoint("端点不允许内嵌凭据（userinfo）".to_string()));
    }
    if endpoint.contains('?') || endpoint.contains('#') {
        return Err(ObsError::Endpoint("端点不允许携带查询串或片段".to_string()));
    }
    Ok(())
}

impl OtlpConfig {
    /// 从环境变量 map 构建配置（`lookup` 为环境变量查表，测试可注入固定表）。
    pub fn from_env(lookup: &dyn Fn(&str) -> Option<String>) -> Result<Self, ObsError> {
        let enabled = env_pair(lookup, "OTEL_EXPORTER_OTLP_ENABLED", "MAGPIE_OTEL_ENABLED")
            .map(|v| parse_bool(&v, "OTEL_EXPORTER_OTLP_ENABLED"))
            .transpose()?
            .unwrap_or(false);
        let endpoint = env_pair(lookup, "OTEL_EXPORTER_OTLP_ENDPOINT", "MAGPIE_OTEL_ENDPOINT")
            .map(|v| v.trim().trim_end_matches('/').to_string())
            .unwrap_or_default();
        let traces_endpoint = lookup("OTEL_EXPORTER_OTLP_TRACES_ENDPOINT")
            .map(|v| v.trim().to_string());
        let metrics_endpoint = lookup("OTEL_EXPORTER_OTLP_METRICS_ENDPOINT")
            .map(|v| v.trim().to_string());
        let logs_endpoint = lookup("OTEL_EXPORTER_OTLP_LOGS_ENDPOINT")
            .map(|v| v.trim().to_string());
        let raw_headers = env_pair(lookup, "OTEL_EXPORTER_OTLP_HEADERS", "MAGPIE_OTEL_HEADERS")
            .unwrap_or_default();
        let headers = parse_headers(&raw_headers)?;

        let metrics = env_triple(
            lookup,
            "OTEL_EXPORTER_OTLP_METRICS_ENABLED",
            "OTEL_EXPORTER_OTLP_METRICS",
            "MAGPIE_OTEL_METRICS",
        )
        .map(|v| parse_bool(&v, "metrics"))
        .transpose()?
        .unwrap_or(false);
        let sessions = env_triple(
            lookup,
            "OTEL_EXPORTER_OTLP_SESSIONS_ENABLED",
            "OTEL_EXPORTER_OTLP_SESSIONS",
            "MAGPIE_OTEL_SESSIONS",
        )
        .map(|v| parse_bool(&v, "sessions"))
        .transpose()?
        .unwrap_or(false);
        let bodies = env_triple(
            lookup,
            "OTEL_EXPORTER_OTLP_BODIES_ENABLED",
            "OTEL_EXPORTER_OTLP_BODIES",
            "MAGPIE_OTEL_BODIES",
        )
        .map(|v| parse_bool(&v, "bodies"))
        .transpose()?
        .unwrap_or(false);
        let bodies_whole =
            env_pair(lookup, "OTEL_EXPORTER_OTLP_BODIES_WHOLE", "MAGPIE_OTEL_BODIES_WHOLE")
                .map(|v| parse_bool(&v, "bodies_whole"))
                .transpose()?
                .unwrap_or(false);

        let mut resource_attributes = BTreeMap::new();
        if let Some(attrs) = lookup("OTEL_RESOURCE_ATTRIBUTES") {
            for entry in attrs.split(',') {
                let entry = entry.trim();
                if entry.is_empty() {
                    continue;
                }
                let (k, v) = entry
                    .split_once('=')
                    .ok_or_else(|| ObsError::InvalidInput(format!("resource 属性缺少 '='：{entry}")))?;
                resource_attributes.insert(percent_unescape(k.trim())?, percent_unescape(v.trim())?);
            }
        }
        let service_name = lookup("OTEL_SERVICE_NAME").map(|v| v.trim().to_string());
        match service_name.as_deref() {
            Some(name) if !name.is_empty() => {
                resource_attributes.insert("service.name".to_string(), name.to_string());
            }
            _ => {
                resource_attributes
                    .entry("service.name".to_string())
                    .or_insert_with(|| "buddy-switch".to_string());
            }
        }

        let config = OtlpConfig {
            enabled,
            endpoint,
            traces_endpoint,
            metrics_endpoint,
            logs_endpoint,
            headers,
            metrics,
            sessions,
            bodies,
            bodies_whole,
            resource_attributes,
        };
        config.check()?;
        Ok(config)
    }

    /// 配置合法性校验（端点 / 保留头 / 敏感头值不参与出站校验，仅快照脱敏）。
    pub fn check(&self) -> Result<(), ObsError> {
        if self.enabled && self.endpoint.is_empty() {
            return Err(ObsError::Endpoint(
                "开启导出时必须提供 OTLP 端点".to_string(),
            ));
        }
        validate_endpoint(&self.endpoint)?;
        for ep in [
            self.traces_endpoint.as_deref(),
            self.metrics_endpoint.as_deref(),
            self.logs_endpoint.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            validate_endpoint(ep)?;
        }
        for name in self.headers.keys() {
            let lower = name.to_ascii_lowercase();
            if RESERVED_HEADERS.contains(&lower.as_str()) {
                return Err(ObsError::Header(format!(
                    "禁止覆写保留头 {name}"
                )));
            }
        }
        Ok(())
    }

    /// 快照 JSON：敏感 header 值脱敏；不输出正文 / 密钥原文。
    pub fn redacted_snapshot(&self) -> Value {
        let mut map = Map::new();
        map.insert("enabled".to_string(), Value::Bool(self.enabled));
        map.insert("endpoint".to_string(), Value::String(self.endpoint.clone()));
        map.insert("metrics".to_string(), Value::Bool(self.metrics));
        map.insert("sessions".to_string(), Value::Bool(self.sessions));
        map.insert("bodies".to_string(), Value::Bool(self.bodies));
        map.insert("bodiesWhole".to_string(), Value::Bool(self.bodies_whole));
        map.insert(
            "headers".to_string(),
            Value::Object(
                redact_headers(&self.headers)
                    .into_iter()
                    .map(|(k, v)| (k, Value::String(v)))
                    .collect(),
            ),
        );
        map.insert(
            "resourceAttributes".to_string(),
            Value::Object(
                self.resource_attributes
                    .iter()
                    .map(|(k, v)| (k.clone(), Value::String(v.clone())))
                    .collect(),
            ),
        );
        Value::Object(map)
    }
}

/// 解析信号出站端点：信号专属端点原样保留；通用端点去尾斜杠、剥离已有
/// `/v1/<signal>` 后缀后追加 `/v1/<signal>`（上游 `otel.go:340-342`）。
pub fn resolve_endpoint(
    general: &str,
    signal: OtlpSignal,
    specific: Option<&str>,
) -> String {
    if let Some(sp) = specific.filter(|s| !s.is_empty()) {
        return sp.trim_end_matches('/').to_string();
    }
    let base = general.trim_end_matches('/');
    let base = base
        .strip_suffix("/v1/traces")
        .or_else(|| base.strip_suffix("/v1/metrics"))
        .or_else(|| base.strip_suffix("/v1/logs"))
        .unwrap_or(base);
    format!("{base}/v1/{}", signal.wire_path())
}

// ───────────────────────────── Span / 属性模型 ─────────────────────────────

/// 单条属性值（OTLP AnyValue 的精简子集）。
#[derive(Clone, Debug, PartialEq)]
pub enum AttrValue {
    String(String),
    Int(i64),
    Double(f64),
    Bool(bool),
    Bytes(Vec<u8>),
}

/// 一条 span / metric 属性。
#[derive(Clone, Debug, PartialEq)]
pub struct Attribute {
    pub key: String,
    pub value: AttrValue,
}

impl Attribute {
    pub fn string(key: impl Into<String>, value: impl Into<String>) -> Self {
        Attribute {
            key: key.into(),
            value: AttrValue::String(value.into()),
        }
    }

    pub fn int(key: impl Into<String>, value: i64) -> Self {
        Attribute {
            key: key.into(),
            value: AttrValue::Int(value),
        }
    }
}

/// span 上的一条事件（异常 / 消息）。
#[derive(Clone, Debug, PartialEq)]
pub struct SpanEvent {
    pub name: String,
    pub time_ns: i64,
    pub body: String,
}

/// 单条 OTLP span（与 `internal/otlp/otel_wire.go:156-159` 字段对齐）。
#[derive(Clone, Debug, PartialEq)]
pub struct OtlpSpan {
    pub trace_id: String,
    pub span_id: String,
    pub parent_span_id: Option<String>,
    pub name: String,
    /// 1..=5（INTERNAL / SERVER / CLIENT / PRODUCER / CONSUMER）。
    pub kind: u8,
    pub start_ns: i64,
    pub end_ns: i64,
    pub attributes: Vec<Attribute>,
    /// 0..=2（Unset / Ok / Error）。
    pub status_code: u8,
    pub status_message: String,
    pub events: Vec<SpanEvent>,
}

const MAX_ATTRIBUTES: usize = 128;
const MAX_ATTR_VALUE_LEN: usize = 4096;
const MAX_EVENTS: usize = 16;
const MAX_EVENT_TEXT_LEN: usize = 1024;
const MAX_NAME_LEN: usize = 256;

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_string()
    } else {
        let mut end = max;
        while end > 0 && !s.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}…", &s[..end])
    }
}

fn is_hex_id(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b) || (b'A'..=b'F').contains(&b))
}

fn id_all_zero(s: &str) -> bool {
    s.bytes().all(|b| b == b'0')
}

/// 校验 span：ID 格式 / 非全 0、时间序、kind、status 取值合法。
pub fn validate_span(span: &OtlpSpan) -> Result<(), ObsError> {
    if !is_hex_id(&span.trace_id, 32) || id_all_zero(&span.trace_id) {
        return Err(ObsError::Validation(format!(
            "trace_id 必须为 32 位 hex 且非全 0，实际 {}",
            span.trace_id
        )));
    }
    if !is_hex_id(&span.span_id, 16) || id_all_zero(&span.span_id) {
        return Err(ObsError::Validation(format!(
            "span_id 必须为 16 位 hex 且非全 0，实际 {}",
            span.span_id
        )));
    }
    if let Some(parent) = &span.parent_span_id {
        if !is_hex_id(parent, 16) || id_all_zero(parent) {
            return Err(ObsError::Validation(format!(
                "parent_span_id 必须为 16 位 hex 且非全 0，实际 {parent}"
            )));
        }
    }
    if span.start_ns > span.end_ns {
        return Err(ObsError::Validation("startTime 晚于 endTime".to_string()));
    }
    if !(1..=5).contains(&span.kind) {
        return Err(ObsError::Validation(format!("kind 必须为 1..=5，实际 {}", span.kind)));
    }
    if !(0..=2).contains(&span.status_code) {
        return Err(ObsError::Validation(format!(
            "status.code 必须为 0..=2，实际 {}",
            span.status_code
        )));
    }
    Ok(())
}

/// 截断超长属性 / 事件 / 名称，并裁掉超额属性与事件（不丢弃合法 span）。
pub fn sanitize_span(mut span: OtlpSpan) -> OtlpSpan {
    span.name = truncate(&span.name, MAX_NAME_LEN);
    span.status_message = truncate(&span.status_message, MAX_EVENT_TEXT_LEN);
    for attr in span.attributes.iter_mut() {
        if let AttrValue::String(v) = &mut attr.value {
            *v = truncate(v, MAX_ATTR_VALUE_LEN);
        }
    }
    span.attributes.truncate(MAX_ATTRIBUTES);
    for event in span.events.iter_mut() {
        event.name = truncate(&event.name, MAX_NAME_LEN);
        event.body = truncate(&event.body, MAX_EVENT_TEXT_LEN);
    }
    span.events.truncate(MAX_EVENTS);
    span
}

fn encode_attribute(attr: &Attribute) -> Value {
    let value = match &attr.value {
        AttrValue::String(v) => Value::String(v.clone()),
        AttrValue::Int(v) => Value::String(v.to_string()),
        AttrValue::Double(v) => serde_json::Number::from_f64(*v)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        AttrValue::Bool(v) => Value::Bool(*v),
        AttrValue::Bytes(b) => Value::String(
            base64::engine::general_purpose::STANDARD.encode(b),
        ),
    };
    let key = match &attr.value {
        AttrValue::String(_) => "stringValue",
        AttrValue::Int(_) => "intValue",
        AttrValue::Double(_) => "doubleValue",
        AttrValue::Bool(_) => "boolValue",
        AttrValue::Bytes(_) => "bytesValue",
    };
    let mut value_map = Map::new();
    value_map.insert(key.to_string(), value);
    Value::Object(Map::from_iter([
        ("key".to_string(), Value::String(attr.key.clone())),
        ("value".to_string(), Value::Object(value_map)),
    ]))
}

fn encode_attributes(attrs: &[Attribute]) -> Value {
    Value::Array(attrs.iter().map(encode_attribute).collect())
}

fn span_to_json(span: &OtlpSpan) -> Value {
    let mut map = Map::new();
    map.insert("traceId".to_string(), Value::String(span.trace_id.clone()));
    map.insert("spanId".to_string(), Value::String(span.span_id.clone()));
    if let Some(parent) = &span.parent_span_id {
        map.insert("parentSpanId".to_string(), Value::String(parent.clone()));
    }
    map.insert("name".to_string(), Value::String(span.name.clone()));
    map.insert("kind".to_string(), Value::from(span.kind));
    map.insert("flags".to_string(), Value::from(1u8));
    map.insert(
        "startTimeUnixNano".to_string(),
        Value::String(span.start_ns.to_string()),
    );
    map.insert(
        "endTimeUnixNano".to_string(),
        Value::String(span.end_ns.to_string()),
    );
    map.insert("attributes".to_string(), encode_attributes(&span.attributes));
    map.insert(
        "status".to_string(),
        Value::Object(Map::from_iter([
            ("code".to_string(), Value::from(span.status_code)),
            ("message".to_string(), Value::String(span.status_message.clone())),
        ])),
    );
    let events: Vec<Value> = span
        .events
        .iter()
        .map(|e| {
            Value::Object(Map::from_iter([
                ("name".to_string(), Value::String(e.name.clone())),
                ("timeUnixNano".to_string(), Value::String(e.time_ns.to_string())),
                ("body".to_string(), Value::String(e.body.clone())),
            ]))
        })
        .collect();
    map.insert("events".to_string(), Value::Array(events));
    Value::Object(map)
}

/// 构建 traces 信封（`resourceSpans` → `scopeSpans` → `spans`）。
pub fn span_envelope(
    spans: &[OtlpSpan],
    resource_attributes: &BTreeMap<String, String>,
    scope_name: &str,
) -> Value {
    let resource_attrs: Vec<Value> = resource_attributes
        .iter()
        .map(|(k, v)| encode_attribute(&Attribute::string(k.clone(), v.clone())))
        .collect();
    let scope_spans = Value::Object(Map::from_iter([
        (
            "scope".to_string(),
            Value::Object(Map::from_iter([(
                "name".to_string(),
                Value::String(scope_name.to_string()),
            )])),
        ),
        (
            "spans".to_string(),
            Value::Array(spans.iter().map(span_to_json).collect()),
        ),
    ]));
    Value::Object(Map::from_iter([(
        "resourceSpans".to_string(),
        Value::Array(vec![Value::Object(Map::from_iter([
            (
                "resource".to_string(),
                Value::Object(Map::from_iter([(
                    "attributes".to_string(),
                    Value::Array(resource_attrs),
                )])),
            ),
            ("scopeSpans".to_string(), Value::Array(vec![scope_spans])),
        ]))]),
    )]))
}

// ───────────────────────────── Metrics ─────────────────────────────

/// 单条 Histogram 数据点（计数字段按 OTLP JSON 规范为十进制字符串）。
#[derive(Clone, Debug, PartialEq)]
pub struct HistogramPoint {
    pub attributes: Vec<Attribute>,
    pub start_ns: i64,
    pub time_ns: i64,
    pub count: u64,
    pub sum: f64,
    pub bounds: Vec<f64>,
    pub buckets: Vec<u64>,
}

/// 一条指标（上游 `otel_wire.go:277-323`：duration / token 两类 histogram）。
#[derive(Clone, Debug, PartialEq)]
pub struct Metric {
    pub name: String,
    pub unit: String,
    pub points: Vec<HistogramPoint>,
}

fn point_to_json(p: &HistogramPoint) -> Value {
    let buckets: Vec<Value> = p.buckets.iter().map(|b| Value::String(b.to_string())).collect();
    let bounds: Vec<Value> = p
        .bounds
        .iter()
        .map(|b| serde_json::Number::from_f64(*b).map(Value::Number).unwrap_or(Value::Null))
        .collect();
    Value::Object(Map::from_iter([
        ("attributes".to_string(), encode_attributes(&p.attributes)),
        ("startTimeUnixNano".to_string(), Value::String(p.start_ns.to_string())),
        ("timeUnixNano".to_string(), Value::String(p.time_ns.to_string())),
        ("count".to_string(), Value::String(p.count.to_string())),
        ("sum".to_string(), serde_json::Number::from_f64(p.sum).map(Value::Number).unwrap_or(Value::Null)),
        ("explicitBounds".to_string(), Value::Array(bounds)),
        ("bucketCounts".to_string(), Value::Array(buckets)),
    ]))
}

/// 构建 metrics 信封（`resourceMetrics` → `scopeMetrics` → `histogram`）。
pub fn metrics_envelope(
    metrics: &[Metric],
    resource_attributes: &BTreeMap<String, String>,
    scope_name: &str,
) -> Value {
    let resource_attrs: Vec<Value> = resource_attributes
        .iter()
        .map(|(k, v)| encode_attribute(&Attribute::string(k.clone(), v.clone())))
        .collect();
    let metrics_json: Vec<Value> = metrics
        .iter()
        .map(|m| {
            let points: Vec<Value> = m.points.iter().map(point_to_json).collect();
            Value::Object(Map::from_iter([
                ("name".to_string(), Value::String(m.name.clone())),
                ("unit".to_string(), Value::String(m.unit.clone())),
                (
                    "histogram".to_string(),
                    Value::Object(Map::from_iter([
                        ("aggregationTemporality".to_string(), Value::from(1u8)),
                        ("dataPoints".to_string(), Value::Array(points)),
                    ])),
                ),
            ]))
        })
        .collect();
    Value::Object(Map::from_iter([(
        "resourceMetrics".to_string(),
        Value::Array(vec![Value::Object(Map::from_iter([
            (
                "resource".to_string(),
                Value::Object(Map::from_iter([(
                    "attributes".to_string(),
                    Value::Array(resource_attrs),
                )])),
            ),
            (
                "scopeMetrics".to_string(),
                Value::Array(vec![Value::Object(Map::from_iter([
                    (
                        "scope".to_string(),
                        Value::Object(Map::from_iter([(
                            "name".to_string(),
                            Value::String(scope_name.to_string()),
                        )])),
                    ),
                    ("metrics".to_string(), Value::Array(metrics_json)),
                ]))]),
            ),
        ]))]),
    )]))
}

// ───────────────────────────── 分批 ─────────────────────────────

/// 按条目数与字节预算把记录切成多批（字节预算由 `size_of` 注入，便于测试）。
pub fn split_batches<T>(
    items: Vec<T>,
    max_items: usize,
    max_bytes: usize,
    size_of: &dyn Fn(&T) -> usize,
) -> Vec<Vec<T>> {
    let mut batches: Vec<Vec<T>> = Vec::new();
    let mut current: Vec<T> = Vec::new();
    let mut current_bytes = 0usize;
    for item in items {
        let bytes = size_of(&item);
        let overflow = !current.is_empty()
            && (current.len() >= max_items || current_bytes + bytes > max_bytes);
        if overflow {
            batches.push(std::mem::replace(&mut current, Vec::new()));
            current_bytes = 0;
        }
        current_bytes += bytes;
        current.push(item);
    }
    if !current.is_empty() {
        batches.push(current);
    }
    batches
}

// ───────────────────────────── 传输 trait / mock ─────────────────────────────

/// 传输结果（状态码 / Retry-After 秒数 / 响应体，截断由调用方约束）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransportOutcome {
    pub status: u16,
    pub retry_after_secs: Option<u32>,
    pub body: Vec<u8>,
}

/// OTLP 出站传输抽象；真实 HTTP 实现由宿主接线，测试用 [`MockTransport`]。
pub trait OtlpTransport: Send {
    fn send(
        &mut self,
        signal: OtlpSignal,
        endpoint: &str,
        headers: &[(&str, &str)],
        payload: &[u8],
    ) -> Result<TransportOutcome, ObsError>;
}

/// mock 记录的一次出站调用。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MockCall {
    pub signal: OtlpSignal,
    pub endpoint: String,
    pub headers: Vec<(String, String)>,
    pub payload: Vec<u8>,
}

/// 测试用传输：按队列返回预设结果，同时记录全部调用断言入参。
#[derive(Debug)]
pub struct MockTransport {
    pub calls: Vec<MockCall>,
    pub outcomes: Vec<Result<TransportOutcome, ObsError>>,
}

impl Default for MockTransport {
    fn default() -> Self {
        MockTransport {
            calls: Vec::new(),
            outcomes: Vec::new(),
        }
    }
}

impl MockTransport {
    pub fn new(outcomes: Vec<Result<TransportOutcome, ObsError>>) -> Self {
        MockTransport {
            calls: Vec::new(),
            outcomes,
        }
    }
}

impl OtlpTransport for MockTransport {
    fn send(
        &mut self,
        signal: OtlpSignal,
        endpoint: &str,
        headers: &[(&str, &str)],
        payload: &[u8],
    ) -> Result<TransportOutcome, ObsError> {
        self.calls.push(MockCall {
            signal,
            endpoint: endpoint.to_string(),
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            payload: payload.to_vec(),
        });
        match self.outcomes.pop() {
            Some(Ok(o)) => Ok(o),
            Some(Err(e)) => Err(e),
            None => Ok(TransportOutcome {
                status: 200,
                retry_after_secs: None,
                body: Vec::new(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lookup_from<'a>(map: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k: &str| map.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
    }

    #[test]
    fn default_config_is_off_and_endpoint_empty() {
        let cfg = OtlpConfig::from_env(&|_| None).unwrap();
        assert!(!cfg.enabled);
        assert!(cfg.endpoint.is_empty());
        assert!(!cfg.metrics);
        assert!(!cfg.bodies);
    }

    #[test]
    fn env_flags_parse_and_standard_name_wins_over_alias() {
        let map = [
            ("OTEL_EXPORTER_OTLP_ENABLED", "true"),
            ("MAGPIE_OTEL_ENABLED", "false"),
            ("OTEL_EXPORTER_OTLP_ENDPOINT", "https://collector.example.com"),
            ("OTEL_EXPORTER_OTLP_METRICS", "1"),
            ("OTEL_EXPORTER_OTLP_BODIES", "yes"),
        ];
        let cfg = OtlpConfig::from_env(&lookup_from(&map)).unwrap();
        assert!(cfg.enabled);
        assert!(cfg.metrics);
        assert!(cfg.bodies);
        assert!(!cfg.bodies_whole);
    }

    #[test]
    fn enabled_without_endpoint_rejected() {
        let map = [("OTEL_EXPORTER_OTLP_ENABLED", "true")];
        let err = OtlpConfig::from_env(&lookup_from(&map)).unwrap_err();
        assert!(matches!(err, ObsError::Endpoint(_)));
    }

    #[test]
    fn endpoint_with_userinfo_or_query_rejected() {
        for bad in [
            "https://user:pass@host:4318",
            "https://host:4318/path?x=1",
            "https://host:4318/#frag",
            "ftp://host:4318",
        ] {
            let map = [
                ("OTEL_EXPORTER_OTLP_ENABLED", "true"),
                ("OTEL_EXPORTER_OTLP_ENDPOINT", bad),
            ];
            assert!(OtlpConfig::from_env(&lookup_from(&map)).is_err(), "{bad}");
        }
    }

    #[test]
    fn headers_parse_and_percent_unescape() {
        let raw = "Authorization=Bearer%20abc123,X-Project=demo%2Fone";
        let headers = parse_headers(raw).unwrap();
        assert_eq!(headers.get("Authorization").unwrap(), "Bearer abc123");
        assert_eq!(headers.get("X-Project").unwrap(), "demo/one");
    }

    #[test]
    fn sensitive_headers_redacted_in_snapshot() {
        let map = [
            ("OTEL_EXPORTER_OTLP_ENABLED", "true"),
            (
                "OTEL_EXPORTER_OTLP_ENDPOINT",
                "https://collector.example.com",
            ),
            (
                "OTEL_EXPORTER_OTLP_HEADERS",
                "Authorization=Bearer%20secret-xyz,X-Project=demo",
            ),
        ];
        let cfg = OtlpConfig::from_env(&lookup_from(&map)).unwrap();
        let snap = cfg.redacted_snapshot();
        let headers = snap.get("headers").unwrap().as_object().unwrap();
        assert_eq!(headers.get("Authorization").unwrap(), "<redacted>");
        assert_eq!(headers.get("X-Project").unwrap(), "demo");
        assert!(!snap.to_string().contains("secret-xyz"));
    }

    #[test]
    fn reserved_header_rejected() {
        let map = [
            ("OTEL_EXPORTER_OTLP_ENABLED", "true"),
            ("OTEL_EXPORTER_OTLP_ENDPOINT", "https://h.example.com"),
            ("OTEL_EXPORTER_OTLP_HEADERS", "Host=evil.example.com"),
        ];
        assert!(OtlpConfig::from_env(&lookup_from(&map)).is_err());
    }

    #[test]
    fn generic_endpoint_appends_signal_suffix() {
        assert_eq!(
            resolve_endpoint("https://h:4318/", OtlpSignal::Traces, None),
            "https://h:4318/v1/traces"
        );
        assert_eq!(
            resolve_endpoint("https://h:4318/v1/metrics", OtlpSignal::Logs, None),
            "https://h:4318/v1/logs"
        );
    }

    #[test]
    fn signal_specific_endpoint_kept_as_is() {
        assert_eq!(
            resolve_endpoint(
                "https://generic",
                OtlpSignal::Metrics,
                Some("https://specific/metrics")
            ),
            "https://specific/metrics"
        );
    }

    #[test]
    fn validate_span_accepts_good_span_and_rejects_bad() {
        let good = OtlpSpan {
            trace_id: "a1b2c3d4e5f60718293a4b5c6d7e8f90".to_string(),
            span_id: "0123456789abcdef".to_string(),
            parent_span_id: None,
            name: "chat".to_string(),
            kind: 3,
            start_ns: 1_000,
            end_ns: 2_000,
            attributes: Vec::new(),
            status_code: 1,
            status_message: String::new(),
            events: Vec::new(),
        };
        validate_span(&good).unwrap();

        let mut bad = good.clone();
        bad.trace_id = "00000000000000000000000000000000".to_string();
        assert!(validate_span(&bad).is_err());

        let mut bad2 = good.clone();
        bad2.end_ns = 500;
        assert!(validate_span(&bad2).is_err());

        let mut bad3 = good.clone();
        bad3.kind = 9;
        assert!(validate_span(&bad3).is_err());
    }

    #[test]
    fn span_envelope_wire_shape() {
        let span = OtlpSpan {
            trace_id: "a1b2c3d4e5f60718293a4b5c6d7e8f90".to_string(),
            span_id: "0123456789abcdef".to_string(),
            parent_span_id: None,
            name: "chat gpt-4o".to_string(),
            kind: 3,
            start_ns: 1_700_000_000_000_000_000,
            end_ns: 1_700_000_001_000_000_000,
            attributes: vec![
                Attribute::string("gen_ai.request.model", "gpt-4o"),
                Attribute::int("http.response.status_code", 200),
            ],
            status_code: 1,
            status_message: String::new(),
            events: Vec::new(),
        };
        let env = span_envelope(&[span], &BTreeMap::new(), "buddy-switch");
        assert!(env.get("resourceSpans").is_some());
        let spans = env["resourceSpans"][0]["scopeSpans"][0]["spans"].as_array().unwrap();
        let wire = &spans[0];
        assert_eq!(wire["traceId"], "a1b2c3d4e5f60718293a4b5c6d7e8f90");
        assert_eq!(wire["startTimeUnixNano"], "1700000000000000000");
        assert_eq!(wire["kind"], json!(3));
        let attrs = wire["attributes"].as_array().unwrap();
        assert_eq!(attrs[0]["value"]["stringValue"], "gpt-4o");
        assert_eq!(attrs[1]["value"]["intValue"], "200");
    }

    #[test]
    fn metrics_envelope_counts_are_strings() {
        let point = HistogramPoint {
            attributes: Vec::new(),
            start_ns: 1,
            time_ns: 2,
            count: 3,
            sum: 9.0,
            bounds: vec![1.0, 4.0],
            buckets: vec![1u64, 1, 1],
        };
        let metric = Metric {
            name: "gen_ai.client.token.usage".to_string(),
            unit: "{token}".to_string(),
            points: vec![point],
        };
        let env = metrics_envelope(&[metric], &BTreeMap::new(), "buddy-switch");
        let dp = &env["resourceMetrics"][0]["scopeMetrics"][0]["metrics"][0]["histogram"]
            ["dataPoints"][0];
        assert_eq!(dp["count"], "3");
        assert_eq!(dp["bucketCounts"][0], "1");
        assert_eq!(dp["sum"], json!(9.0));
    }

    #[test]
    fn split_batches_respects_items_and_bytes() {
        let items: Vec<u8> = (0..10).collect();
        let batches = split_batches(items, 3, 100, &|_i: &u8| 1);
        assert_eq!(batches.len(), 4);
        let batches2 = split_batches((0..10).collect(), 10, 2, &|i: &u8| *i as usize + 1);
        assert!(batches2.len() >= 3);
    }

    #[test]
    fn retry_class_and_delay() {
        assert_eq!(classify_status(200), RetryClass::Ok);
        assert_eq!(classify_status(403), RetryClass::NonRetryable);
        assert_eq!(classify_status(429), RetryClass::Retryable);
        assert_eq!(classify_status(503), RetryClass::Retryable);
        assert_eq!(retry_delay_secs(0, None, 1).unwrap(), 1);
        assert_eq!(retry_delay_secs(1, Some(90), 1).unwrap(), 60);
        assert_eq!(retry_delay_secs(2, None, 1), None);
    }

    #[test]
    fn negotiate_form_switches_on_415() {
        assert_eq!(
            negotiate_form(ContentType::Json, true),
            ContentType::Protobuf
        );
        assert_eq!(
            negotiate_form(ContentType::Protobuf, true),
            ContentType::Json
        );
        assert_eq!(negotiate_form(ContentType::Json, false), ContentType::Json);
    }

    #[test]
    fn mock_transport_records_calls_and_returns_outcome() {
        let mut mock = MockTransport::new(vec![Ok(TransportOutcome {
            status: 429,
            retry_after_secs: Some(5),
            body: b"".to_vec(),
        })]);
        let outcome = mock
            .send(
                OtlpSignal::Traces,
                "https://h/v1/traces",
                &[("Authorization", "Bearer x")],
                b"{}",
            )
            .unwrap();
        assert_eq!(outcome.status, 429);
        assert_eq!(mock.calls.len(), 1);
        assert_eq!(mock.calls[0].endpoint, "https://h/v1/traces");
    }
}
