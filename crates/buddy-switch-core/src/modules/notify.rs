//! 通知中心：可选的 Webhook / 即时通讯渠道推送与本地投递记录。
//!
//! ## 范围
//!
//! - 渠道：通用 Webhook、飞书、钉钉、企业微信、Telegram、ntfy；
//! - 事件：定时任务结果（`schedule_result`）、凭据失效告警（`credential_alert`）、
//!   供应商额度告警（`quota_alert`，由 `providers_quota.rs` 在 `quota.alerts[]` 阈值触发时派发）；
//! - 配置落盘 `<store_dir>/notify.json`，投递历史追加到 `<store_dir>/notify_log.jsonl`。
//!
//! ## 定向渠道（`alert.channel`）
//!
//! 供应商额度告警的 `alert.channel` 可以指向某个通知渠道：见 [`select_channels_for_target`]（纯函数）——
//! 命中启用渠道的 `name` / `kind`（如 `feishu`）/ `id`（忽略大小写与首尾空白）则只发那些渠道；
//! 缺省 / `inapp` / 未匹配一律回落**全部启用渠道**（未匹配不静默丢通知）。
//!
//! ## 红线
//!
//! - 通知配置 / 历史只存本机，不进入诊断导出、不写运行日志（webhook URL 本身可能带密钥）；
//! - 默认关闭（`enabled=false`、渠道为空）—— 不主动向任何外部地址发请求；
//! - 出站请求仅 POST，10s 超时；错误信息截断，避免把响应体整段回显到 UI / 日志。
//!
//! 本模块只做配置校验、请求构造、发送与记录；调度 / 凭据台账在各自的调用点接入。
//! 供应商额度告警由 `providers_quota.rs` 在 `quota.alerts[]` 阈值触发时经
//! [`dispatch_event_targeted`] / [`spawn_async_event_targeted`]（事件 [`EVENT_QUOTA_ALERT`]）接入。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Sha256;

use super::config::{now_ms, store_dir};
use super::state_store;

pub const EVENT_SCHEDULE_RESULT: &str = "schedule_result";
pub const EVENT_CREDENTIAL_ALERT: &str = "credential_alert";
/// 供应商额度告警（`quota.alerts[]` 阈值触发；派发点：`providers_quota.rs`）。
pub const EVENT_QUOTA_ALERT: &str = "quota_alert";
pub const EVENT_TEST: &str = "test";

const MAX_CHANNELS: usize = 50;
const MAX_LOG_BYTES: u64 = 512 * 1024;
const MAX_LOG_KEEP: usize = 200;
const MAX_RESPONSE_EXCERPT: usize = 200;
const REQUEST_TIMEOUT_SECS: u64 = 10;
const CREDENTIAL_ALERT_DEDUP_MS: i64 = 5 * 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotifyKind {
    Generic,
    Feishu,
    Dingtalk,
    Wecom,
    Telegram,
    Ntfy,
}

impl NotifyKind {
    pub fn as_str(self) -> &'static str {
        match self {
            NotifyKind::Generic => "generic",
            NotifyKind::Feishu => "feishu",
            NotifyKind::Dingtalk => "dingtalk",
            NotifyKind::Wecom => "wecom",
            NotifyKind::Telegram => "telegram",
            NotifyKind::Ntfy => "ntfy",
        }
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifyChannel {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub kind: NotifyKind,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub secret: String,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub chat_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifyEvents {
    #[serde(default = "default_true")]
    pub schedule_result: bool,
    #[serde(default = "default_true")]
    pub credential_alert: bool,
    /// 供应商额度告警（JSON `quotaAlert`）；缺省 `true`（旧 `notify.json` 无该字段时按开启处理）。
    #[serde(default = "default_true")]
    pub quota_alert: bool,
}

impl Default for NotifyEvents {
    fn default() -> Self {
        Self {
            schedule_result: true,
            credential_alert: true,
            quota_alert: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifyConfig {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub events: NotifyEvents,
    #[serde(default)]
    pub channels: Vec<NotifyChannel>,
}

fn default_version() -> u32 {
    1
}

impl Default for NotifyConfig {
    fn default() -> Self {
        Self {
            version: 1,
            enabled: false,
            events: NotifyEvents::default(),
            channels: Vec::new(),
        }
    }
}

impl NotifyConfig {
    pub fn has_enabled_channel(&self) -> bool {
        self.channels.iter().any(|channel| channel.enabled)
    }

    pub fn event_enabled(&self, event: &str) -> bool {
        match event {
            EVENT_SCHEDULE_RESULT => self.events.schedule_result,
            EVENT_CREDENTIAL_ALERT => self.events.credential_alert,
            EVENT_QUOTA_ALERT => self.events.quota_alert,
            EVENT_TEST => true,
            _ => false,
        }
    }
}

/// 按 `alert.channel` 目标选择本次通知渠道（**纯函数**，可单测）。
///
/// - `target` 为 `None` / 空白 / `"inapp"`（`evaluate_alerts` 的缺省占位 = 未指定具体渠道）
///   ⇒ 返回**全部启用渠道**；
/// - 否则在启用渠道里按 `id` / `name` / `kind`（`feishu`、`dingtalk` …）忽略大小写与首尾空白精确匹配，
///   命中 ⇒ 只返回命中的那些渠道；
/// - 未命中（或只命中了已停用渠道）⇒ 回落**全部启用渠道**（未匹配不静默丢通知）。
///
/// 停用渠道永远不出现在返回值里。
pub fn select_channels_for_target(config: &NotifyConfig, target: Option<&str>) -> Vec<NotifyChannel> {
    let enabled: Vec<NotifyChannel> = config
        .channels
        .iter()
        .filter(|channel| channel.enabled)
        .cloned()
        .collect();
    let Some(needle) = target.map(str::trim).filter(|value| !value.is_empty()) else {
        return enabled;
    };
    let needle = needle.to_ascii_lowercase();
    if needle == "inapp" || needle == "*" || needle == "all" {
        return enabled;
    }
    let matched: Vec<NotifyChannel> = enabled
        .iter()
        .filter(|channel| {
            channel.id.trim().to_ascii_lowercase() == needle
                || channel.name.trim().to_ascii_lowercase() == needle
                || channel.kind.as_str() == needle
        })
        .cloned()
        .collect();
    if matched.is_empty() {
        enabled
    } else {
        matched
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelSendResult {
    pub channel_id: String,
    pub channel_name: String,
    pub kind: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub latency_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifyLogEntry {
    #[serde(default)]
    pub id: String,
    pub at: i64,
    pub event: String,
    pub title: String,
    pub body: String,
    pub ok: bool,
    #[serde(default)]
    pub results: Vec<ChannelSendResult>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifyDispatchOutcome {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub log_id: String,
    #[serde(default)]
    pub results: Vec<ChannelSendResult>,
}

/// 通知配置文件路径。
pub fn notify_config_file() -> PathBuf {
    store_dir().join("notify.json")
}

/// 通知投递历史路径。
pub fn notify_log_file() -> PathBuf {
    store_dir().join("notify_log.jsonl")
}

fn load_config_at(path: &Path) -> NotifyConfig {
    // 历史语义：文件缺失 / 损坏均回落默认关闭（默认不发通知）。
    // 基座在文件存在但读取/解析失败时显式 eprintln 告警，返回值与旧实现一致。
    state_store::load_json_or_default::<NotifyConfig>(path)
}

fn save_config_at(path: &Path, config: NotifyConfig) -> Result<NotifyConfig, String> {
    let normalized = normalize_config(config)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("创建配置目录失败：{error}"))?;
    }
    let text = serde_json::to_string_pretty(&normalized)
        .map_err(|error| format!("序列化通知配置失败：{error}"))?;
    state_store::write_bytes_atomic(path, text.as_bytes())
        .map_err(|error| format!("写入通知配置失败：{error}"))?;
    Ok(normalized)
}

/// 读取通知配置；文件缺失 / 损坏回落默认（默认关闭）。
pub fn load_notify_config() -> NotifyConfig {
    load_config_at(&notify_config_file())
}

/// 校验并保存通知配置（空 id 自动生成、字段 trim、限制渠道数量）。
pub fn save_notify_config(config: NotifyConfig) -> Result<NotifyConfig, String> {
    save_config_at(&notify_config_file(), config)
}

fn normalize_config(mut config: NotifyConfig) -> Result<NotifyConfig, String> {
    if config.channels.len() > MAX_CHANNELS {
        return Err(format!("通知渠道最多 {MAX_CHANNELS} 个"));
    }
    config.version = 1;
    let mut seen_ids = HashSet::new();
    for channel in &mut config.channels {
        channel.name = channel.name.trim().to_string();
        channel.url = channel.url.trim().to_string();
        channel.secret = channel.secret.trim().to_string();
        channel.token = channel.token.trim().to_string();
        channel.chat_id = channel.chat_id.trim().to_string();
        if channel.id.trim().is_empty() {
            channel.id = uuid::Uuid::new_v4().to_string();
        } else {
            channel.id = channel.id.trim().to_string();
        }
        if !seen_ids.insert(channel.id.clone()) {
            return Err(format!("通知渠道 id 重复：{}", channel.id));
        }
        validate_channel_fields(channel)?;
    }
    Ok(config)
}

/// 单渠道必填字段校验。Telegram 走 token + chatId；其余渠道走 HTTP(S) Webhook 地址。
pub fn validate_channel_fields(channel: &NotifyChannel) -> Result<(), String> {
    if channel.name.trim().is_empty() {
        return Err("通知渠道名称不能为空".to_string());
    }
    match channel.kind {
        NotifyKind::Telegram => {
            if channel.token.trim().is_empty() {
                return Err("Telegram 渠道需要填写 Bot Token".to_string());
            }
            if channel.chat_id.trim().is_empty() {
                return Err("Telegram 渠道需要填写 Chat ID".to_string());
            }
            if !channel.url.trim().is_empty() && !is_http_url(&channel.url) {
                return Err("Telegram API 地址需以 http:// 或 https:// 开头".to_string());
            }
        }
        _ => {
            if !is_http_url(&channel.url) {
                return Err("Webhook 地址需以 http:// 或 https:// 开头".to_string());
            }
        }
    }
    Ok(())
}

fn is_http_url(url: &str) -> bool {
    let trimmed = url.trim();
    (trimmed.starts_with("http://") || trimmed.starts_with("https://"))
        && !trimmed.contains(char::is_whitespace)
}

#[derive(Debug, Clone, PartialEq)]
pub struct PreparedRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub json_body: Option<Value>,
    pub text_body: Option<String>,
}

fn feishu_sign(timestamp: &str, secret: &str) -> String {
    let key = format!("{timestamp}\n{secret}");
    let mut mac = Hmac::<Sha256>::new_from_slice(key.as_bytes()).expect("HMAC 支持任意长度密钥");
    mac.update(b"");
    base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes())
}

fn dingtalk_sign(timestamp: &str, secret: &str) -> String {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC 支持任意长度密钥");
    mac.update(format!("{timestamp}\n{secret}").as_bytes());
    base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes())
}

fn append_query(url: &str, query: &str) -> String {
    let separator = if url.contains('?') { '&' } else { '?' };
    format!("{url}{separator}{query}")
}

fn combined_text(title: &str, body: &str) -> String {
    if body.trim().is_empty() {
        title.to_string()
    } else {
        format!("{title}\n{body}")
    }
}

/// 构造某渠道的 HTTP 请求（纯函数，不发网络），供实际发送与单测共用。
pub fn prepare_request(
    channel: &NotifyChannel,
    event: &str,
    title: &str,
    body: &str,
    fields: &Value,
    at_ms: i64,
) -> Result<PreparedRequest, String> {
    validate_channel_fields(channel)?;
    let text = combined_text(title, body);
    match channel.kind {
        NotifyKind::Generic => {
            let mut headers = vec![("Content-Type".to_string(), "application/json".to_string())];
            if !channel.secret.trim().is_empty() {
                headers.push((
                    "Authorization".to_string(),
                    format!("Bearer {}", channel.secret.trim()),
                ));
            }
            Ok(PreparedRequest {
                url: channel.url.trim().to_string(),
                headers,
                json_body: Some(json!({
                    "event": event,
                    "title": title,
                    "body": body,
                    "fields": fields,
                    "timestamp": at_ms,
                })),
                text_body: None,
            })
        }
        NotifyKind::Feishu => {
            let mut payload = json!({
                "msg_type": "text",
                "content": { "text": text },
            });
            if !channel.secret.trim().is_empty() {
                let timestamp = (at_ms / 1000).to_string();
                let sign = feishu_sign(&timestamp, channel.secret.trim());
                payload["timestamp"] = json!(timestamp);
                payload["sign"] = json!(sign);
            }
            Ok(PreparedRequest {
                url: channel.url.trim().to_string(),
                headers: Vec::new(),
                json_body: Some(payload),
                text_body: None,
            })
        }
        NotifyKind::Dingtalk => {
            let mut url = channel.url.trim().to_string();
            if !channel.secret.trim().is_empty() {
                let timestamp = at_ms.to_string();
                let sign = dingtalk_sign(&timestamp, channel.secret.trim());
                url = append_query(
                    &url,
                    &format!(
                        "timestamp={timestamp}&sign={}",
                        urlencoding::encode(&sign)
                    ),
                );
            }
            Ok(PreparedRequest {
                url,
                headers: Vec::new(),
                json_body: Some(json!({
                    "msgtype": "text",
                    "text": { "content": text },
                })),
                text_body: None,
            })
        }
        NotifyKind::Wecom => Ok(PreparedRequest {
            url: channel.url.trim().to_string(),
            headers: Vec::new(),
            json_body: Some(json!({
                "msgtype": "text",
                "text": { "content": text },
            })),
            text_body: None,
        }),
        NotifyKind::Telegram => {
            let base = if channel.url.trim().is_empty() {
                "https://api.telegram.org"
            } else {
                channel.url.trim().trim_end_matches('/')
            };
            let url = format!("{base}/bot{}/sendMessage", channel.token.trim());
            Ok(PreparedRequest {
                url,
                headers: Vec::new(),
                json_body: Some(json!({
                    "chat_id": channel.chat_id.trim(),
                    "text": text,
                    "disable_web_page_preview": true,
                })),
                text_body: None,
            })
        }
        NotifyKind::Ntfy => {
            let mut headers = vec![("Content-Type".to_string(), "text/plain".to_string())];
            if !channel.secret.trim().is_empty() {
                headers.push((
                    "Authorization".to_string(),
                    format!("Bearer {}", channel.secret.trim()),
                ));
            }
            Ok(PreparedRequest {
                url: channel.url.trim().to_string(),
                headers,
                json_body: None,
                text_body: Some(text),
            })
        }
    }
}

fn excerpt(text: &str) -> String {
    let trimmed = text.trim();
    let mut chars = trimmed.chars();
    let excerpt: String = chars.by_ref().take(MAX_RESPONSE_EXCERPT).collect();
    if chars.next().is_some() {
        format!("{excerpt}…")
    } else {
        excerpt
    }
}

async fn send_prepared(
    client: &reqwest::Client,
    channel: &NotifyChannel,
    event: &str,
    title: &str,
    body: &str,
    fields: &Value,
    at_ms: i64,
) -> ChannelSendResult {
    let started = Instant::now();
    let kind = channel.kind.as_str().to_string();
    let prepared = match prepare_request(channel, event, title, body, fields, at_ms) {
        Ok(prepared) => prepared,
        Err(error) => {
            return ChannelSendResult {
                channel_id: channel.id.clone(),
                channel_name: channel.name.clone(),
                kind,
                ok: false,
                status: None,
                error: Some(error),
                latency_ms: started.elapsed().as_millis() as u64,
            };
        }
    };
    let mut request = client.post(&prepared.url);
    for (name, value) in &prepared.headers {
        request = request.header(name, value);
    }
    if let Some(json_body) = &prepared.json_body {
        request = request.json(json_body);
    } else if let Some(text_body) = &prepared.text_body {
        request = request.body(text_body.clone());
    }
    match request.send().await {
        Ok(response) => {
            let status = response.status();
            if status.is_success() {
                ChannelSendResult {
                    channel_id: channel.id.clone(),
                    channel_name: channel.name.clone(),
                    kind,
                    ok: true,
                    status: Some(status.as_u16()),
                    error: None,
                    latency_ms: started.elapsed().as_millis() as u64,
                }
            } else {
                let body_text = response.text().await.unwrap_or_default();
                let detail = excerpt(&body_text);
                ChannelSendResult {
                    channel_id: channel.id.clone(),
                    channel_name: channel.name.clone(),
                    kind,
                    ok: false,
                    status: Some(status.as_u16()),
                    error: Some(if detail.is_empty() {
                        format!("HTTP {}", status.as_u16())
                    } else {
                        format!("HTTP {}：{detail}", status.as_u16())
                    }),
                    latency_ms: started.elapsed().as_millis() as u64,
                }
            }
        }
        Err(error) => ChannelSendResult {
            channel_id: channel.id.clone(),
            channel_name: channel.name.clone(),
            kind,
            ok: false,
            status: None,
            error: Some(super::net::describe_transport_error(&error)),
            latency_ms: started.elapsed().as_millis() as u64,
        },
    }
}

fn append_log_at(path: &Path, entry: &NotifyLogEntry) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("创建通知日志目录失败：{error}"))?;
    }
    // 基座负责紧凑 JSON 行追加 + flush/sync_all；大小判定与轮转仍在本模块。
    state_store::append_json_line(path, entry)
        .map_err(|error| format!("写入通知日志失败：{error}"))?;
    if std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0) > MAX_LOG_BYTES {
        let _ = rotate_log_at(path);
    }
    Ok(())
}

fn rotate_log_at(path: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    let lines: Vec<&str> = text.lines().filter(|line| !line.trim().is_empty()).collect();
    let start = lines.len().saturating_sub(MAX_LOG_KEEP);
    let mut content = lines[start..].join("\n");
    if !content.is_empty() {
        content.push('\n');
    }
    state_store::write_bytes_atomic(path, content.as_bytes()).map_err(|error| error.to_string())
}

/// 读取最近的通知投递记录（最新在前）。
pub fn list_notify_logs(limit: usize) -> Vec<NotifyLogEntry> {
    list_logs_at(&notify_log_file(), limit)
}

fn list_logs_at(path: &Path, limit: usize) -> Vec<NotifyLogEntry> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut entries: Vec<NotifyLogEntry> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| serde_json::from_str::<NotifyLogEntry>(line).ok())
        .collect();
    entries.reverse();
    entries.truncate(limit.clamp(1, MAX_LOG_KEEP));
    entries
}

fn build_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .user_agent(format!("buddy-switch/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| error.to_string())
}

async fn dispatch_with_config(
    config: &NotifyConfig,
    event: &str,
    title: &str,
    body: &str,
    fields: Value,
) -> NotifyDispatchOutcome {
    let channels: Vec<NotifyChannel> = config
        .channels
        .iter()
        .filter(|channel| channel.enabled)
        .cloned()
        .collect();
    dispatch_with_channels(channels, event, title, body, fields).await
}

/// 向**给定渠道列表**派发（调用方已完成总开关 / 事件开关 / 渠道筛选）；空列表 ⇒ skipped。
async fn dispatch_with_channels(
    channels: Vec<NotifyChannel>,
    event: &str,
    title: &str,
    body: &str,
    fields: Value,
) -> NotifyDispatchOutcome {
    let at = now_ms();
    let log_id = uuid::Uuid::new_v4().to_string();
    if channels.is_empty() {
        return NotifyDispatchOutcome {
            ok: true,
            skipped: Some(true),
            reason: Some("no_channels".to_string()),
            log_id,
            results: Vec::new(),
        };
    }
    let results = match build_client() {
        Ok(client) => {
            let futures = channels.iter().map(|channel| {
                let client = client.clone();
                let channel = channel.clone();
                let fields = fields.clone();
                let title = title.to_string();
                let body = body.to_string();
                let event = event.to_string();
                async move {
                    send_prepared(&client, &channel, &event, &title, &body, &fields, at).await
                }
            });
            futures_util::future::join_all(futures).await
        }
        Err(error) => channels
            .iter()
            .map(|channel| ChannelSendResult {
                channel_id: channel.id.clone(),
                channel_name: channel.name.clone(),
                kind: channel.kind.as_str().to_string(),
                ok: false,
                status: None,
                error: Some(error.clone()),
                latency_ms: 0,
            })
            .collect(),
    };
    let ok = results.iter().all(|result| result.ok);
    let entry = NotifyLogEntry {
        id: log_id.clone(),
        at,
        event: event.to_string(),
        title: title.to_string(),
        body: body.chars().take(1000).collect(),
        ok,
        results: results.clone(),
    };
    let _ = append_log_at(&notify_log_file(), &entry);
    NotifyDispatchOutcome {
        ok,
        skipped: None,
        reason: None,
        log_id,
        results,
    }
}

/// 发送一条事件通知：按配置总开关、事件开关与启用渠道过滤；默认关闭时 0 出站。
pub async fn dispatch_event(
    event: &str,
    title: &str,
    body: &str,
    fields: Value,
) -> NotifyDispatchOutcome {
    let config = load_notify_config();
    if !config.enabled {
        return NotifyDispatchOutcome {
            ok: true,
            skipped: Some(true),
            reason: Some("disabled".to_string()),
            log_id: String::new(),
            results: Vec::new(),
        };
    }
    if !config.event_enabled(event) {
        return NotifyDispatchOutcome {
            ok: true,
            skipped: Some(true),
            reason: Some("event_disabled".to_string()),
            log_id: String::new(),
            results: Vec::new(),
        };
    }
    if !config.has_enabled_channel() {
        return NotifyDispatchOutcome {
            ok: true,
            skipped: Some(true),
            reason: Some("no_channels".to_string()),
            log_id: String::new(),
            results: Vec::new(),
        };
    }
    dispatch_with_config(&config, event, title, body, fields).await
}

/// 按 `target`（`alert.channel`）定向发送一条事件通知：闸门与 [`dispatch_event`] 相同
/// （总开关 / 事件开关 / 是否有启用渠道，任一关闭 ⇒ `skipped=true` + 0 出站），
/// 渠道选择走 [`select_channels_for_target`]（未指定 / `inapp` / 未匹配 ⇒ 全部启用渠道）。
pub async fn dispatch_event_targeted(
    event: &str,
    target: Option<&str>,
    title: &str,
    body: &str,
    fields: Value,
) -> NotifyDispatchOutcome {
    let config = load_notify_config();
    if !config.enabled {
        return NotifyDispatchOutcome {
            ok: true,
            skipped: Some(true),
            reason: Some("disabled".to_string()),
            log_id: String::new(),
            results: Vec::new(),
        };
    }
    if !config.event_enabled(event) {
        return NotifyDispatchOutcome {
            ok: true,
            skipped: Some(true),
            reason: Some("event_disabled".to_string()),
            log_id: String::new(),
            results: Vec::new(),
        };
    }
    if !config.has_enabled_channel() {
        return NotifyDispatchOutcome {
            ok: true,
            skipped: Some(true),
            reason: Some("no_channels".to_string()),
            log_id: String::new(),
            results: Vec::new(),
        };
    }
    let channels = select_channels_for_target(&config, target);
    dispatch_with_channels(channels, event, title, body, fields).await
}

/// 发送一条测试通知到单个渠道（不要求已保存配置），并写入投递记录。
pub async fn send_test_channel(mut channel: NotifyChannel) -> Result<NotifyDispatchOutcome, String> {
    channel.name = channel.name.trim().to_string();
    channel.url = channel.url.trim().to_string();
    channel.secret = channel.secret.trim().to_string();
    channel.token = channel.token.trim().to_string();
    channel.chat_id = channel.chat_id.trim().to_string();
    if channel.id.trim().is_empty() {
        channel.id = uuid::Uuid::new_v4().to_string();
    }
    validate_channel_fields(&channel)?;
    let client = build_client()?;
    let at = now_ms();
    let title = "Buddy Switch 通知测试";
    let body = "这是一条来自 Buddy Switch 的测试通知。";
    let result = send_prepared(
        &client,
        &channel,
        EVENT_TEST,
        title,
        body,
        &json!({}),
        at,
    )
    .await;
    let ok = result.ok;
    let log_id = uuid::Uuid::new_v4().to_string();
    let entry = NotifyLogEntry {
        id: log_id.clone(),
        at,
        event: EVENT_TEST.to_string(),
        title: title.to_string(),
        body: body.to_string(),
        ok,
        results: vec![result.clone()],
    };
    let _ = append_log_at(&notify_log_file(), &entry);
    Ok(NotifyDispatchOutcome {
        ok,
        skipped: None,
        reason: None,
        log_id,
        results: vec![result],
    })
}

/// 在 tokio 运行时内异步派发事件；无运行时 / 通知关闭时静默跳过。
pub fn spawn_async_event(event: &'static str, title: String, body: String, fields: Value) {
    let config = load_notify_config();
    if !config.enabled
        || !config.event_enabled(event)
        || !config.has_enabled_channel()
    {
        return;
    }
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };
    handle.spawn(async move {
        let _ = dispatch_with_config(&config, event, &title, &body, fields).await;
    });
}

/// 同步调用方用的**定向**异步派发（按 `alert.channel` 目标选渠道，见 [`select_channels_for_target`]）。
///
/// 返回 `None` = 已交给 tokio 任务派发（结果写 `notify_log.jsonl`）；返回 `Some(reason)` =
/// **0 出站跳过**，原因：`"disabled"`（通知总开关关闭）/ `"event_disabled"`（该事件开关关闭）/
/// `"no_channels"`（没有启用的渠道）/ `"no_runtime"`（当前不在 tokio 运行时内）。
/// 调用方据此决定是否把告警记成「已通知」（跳过的不得记为已通知）。
pub fn spawn_async_event_targeted(
    event: &'static str,
    target: Option<&str>,
    title: String,
    body: String,
    fields: Value,
) -> Option<&'static str> {
    let config = load_notify_config();
    if !config.enabled {
        return Some("disabled");
    }
    if !config.event_enabled(event) {
        return Some("event_disabled");
    }
    if !config.has_enabled_channel() {
        return Some("no_channels");
    }
    let channels = select_channels_for_target(&config, target);
    if channels.is_empty() {
        return Some("no_channels");
    }
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return Some("no_runtime");
    };
    handle.spawn(async move {
        let _ = dispatch_with_channels(channels, event, &title, &body, fields).await;
    });
    None
}

fn schedule_task_label(task: &str) -> &str {
    match task {
        "checkin" => "WorkBuddy 签到",
        "travel" => "WorkBuddy 旅行",
        "activity" => "WorkBuddy 活跃上报",
        "keepalive" => "WorkBuddy 保活",
        "cat" => "夜猫子",
        "trae_checkin" => "Trae 签到",
        "trae_jwt_refresh" => "Trae JWT 续期",
        "qoder_checkin" => "Qoder 签到",
        "qoder_keepalive" => "Qoder 保活",
        other => other,
    }
}

fn result_has_failure(value: &Value) -> bool {
    match value {
        Value::Object(map) => map.iter().any(|(key, child)| {
            if key == "ok" && child == &Value::Bool(false) {
                return true;
            }
            if key == "error" {
                return match child {
                    Value::Null => false,
                    Value::String(text) => !text.trim().is_empty(),
                    _ => true,
                };
            }
            if matches!(key.as_str(), "failed" | "failures" | "failCount")
                && child.as_u64().is_some_and(|count| count > 0) {
                    return true;
                }
            result_has_failure(child)
        }),
        Value::Array(items) => items.iter().any(result_has_failure),
        _ => false,
    }
}

/// 构造定时任务结果通知的标题 / 正文（纯函数，便于单测）。
pub fn build_schedule_notification(result: &Value) -> (String, String, bool) {
    let task = result
        .get("task")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let label = schedule_task_label(task);
    let failed = result_has_failure(result);
    let title = if failed {
        format!("定时任务需要关注：{label}")
    } else {
        format!("定时任务完成：{label}")
    };
    let compact = serde_json::to_string(result).unwrap_or_default();
    let body = if compact.chars().count() > 500 {
        format!("{}…", compact.chars().take(500).collect::<String>())
    } else {
        compact
    };
    (title, body, failed)
}

/// 定时任务完成 / 异常后的通知入口（调度器在每个任务返回后调用）。
pub async fn notify_schedule_result(result: &Value) {
    if result
        .get("skipped")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return;
    }
    let config = load_notify_config();
    if !config.enabled
        || !config.event_enabled(EVENT_SCHEDULE_RESULT)
        || !config.has_enabled_channel()
    {
        return;
    }
    let (title, body, failed) = build_schedule_notification(result);
    let task = result
        .get("task")
        .cloned()
        .unwrap_or(Value::Null);
    let _ = dispatch_with_config(
        &config,
        EVENT_SCHEDULE_RESULT,
        &title,
        &body,
        json!({ "task": task, "failed": failed }),
    )
    .await;
}

fn alert_dedup_store() -> &'static Mutex<HashMap<String, i64>> {
    static LAST: OnceLock<Mutex<HashMap<String, i64>>> = OnceLock::new();
    LAST.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 凭据失效告警入口（同步调用方使用；5 分钟内同账号去重）。
pub fn spawn_credential_alert(
    product: &str,
    region: &str,
    account_id: &str,
    code: Option<i64>,
    source: &str,
    detail: &str,
) {
    let config = load_notify_config();
    if !config.enabled
        || !config.event_enabled(EVENT_CREDENTIAL_ALERT)
        || !config.has_enabled_channel()
    {
        return;
    }
    let now = now_ms();
    let key = format!("{product}:{region}:{account_id}");
    {
        let Ok(mut last) = alert_dedup_store().lock() else {
            return;
        };
        if let Some(previous) = last.get(&key) {
            if now.saturating_sub(*previous) < CREDENTIAL_ALERT_DEDUP_MS {
                return;
            }
        }
        last.insert(key, now);
        if last.len() > 512 {
            last.retain(|_, at| now.saturating_sub(*at) < CREDENTIAL_ALERT_DEDUP_MS);
        }
    }
    let title = format!("凭据失效告警：{product} / {region}");
    let code_text = code
        .map(|value| value.to_string())
        .unwrap_or_else(|| "未知".to_string());
    let body = format!(
        "账号 {account_id} 在 {source} 被拒绝（HTTP {code_text}）：{}",
        detail.chars().take(200).collect::<String>()
    );
    spawn_async_event(
        EVENT_CREDENTIAL_ALERT,
        title,
        body,
        json!({
            "product": product,
            "region": region,
            "accountId": account_id,
            "code": code,
            "source": source,
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel(kind: NotifyKind, url: &str) -> NotifyChannel {
        NotifyChannel {
            id: "c1".to_string(),
            name: "测试渠道".to_string(),
            kind,
            enabled: true,
            url: url.to_string(),
            secret: String::new(),
            token: String::new(),
            chat_id: String::new(),
        }
    }

    #[test]
    fn validation_requires_webhook_url_or_telegram_fields() {
        let mut c = channel(NotifyKind::Feishu, "");
        assert!(validate_channel_fields(&c).is_err());
        c.url = "ftp://example.com/hook".to_string();
        assert!(validate_channel_fields(&c).is_err());
        c.url = "https://example.com/hook".to_string();
        assert!(validate_channel_fields(&c).is_ok());

        let telegram = channel(NotifyKind::Telegram, "");
        assert!(validate_channel_fields(&telegram).is_err());
        let mut telegram = telegram;
        telegram.token = "123:abc".to_string();
        assert!(validate_channel_fields(&telegram).is_err(), "缺 chatId");
        telegram.chat_id = "42".to_string();
        assert!(validate_channel_fields(&telegram).is_ok());
    }

    #[test]
    fn normalize_assigns_ids_and_rejects_duplicates_or_too_many() {
        let mut config = NotifyConfig {
            enabled: true,
            channels: vec![channel(NotifyKind::Generic, "https://example.com/hook")],
            ..NotifyConfig::default()
        };
        config.channels[0].id.clear();
        config.channels[0].name = "  群机器人  ".to_string();
        let saved = normalize_config(config).expect("配置应合法");
        assert!(!saved.channels[0].id.is_empty());
        assert_eq!(saved.channels[0].name, "群机器人");

        let mut dup = NotifyConfig {
            channels: vec![
                channel(NotifyKind::Generic, "https://example.com/a"),
                channel(NotifyKind::Generic, "https://example.com/b"),
            ],
            ..NotifyConfig::default()
        };
        assert!(normalize_config(dup.clone()).is_err());
        dup.channels[1].id = "c2".to_string();
        assert!(normalize_config(dup).is_ok());

        let too_many = NotifyConfig {
            channels: (0..=MAX_CHANNELS)
                .map(|index| {
                    let mut item = channel(NotifyKind::Generic, "https://example.com/hook");
                    item.id = format!("c{index}");
                    item
                })
                .collect(),
            ..NotifyConfig::default()
        };
        assert!(normalize_config(too_many).is_err());
    }

    #[test]
    fn request_payloads_match_each_channel_protocol() {
        let fields = json!({ "task": "checkin" });
        let at = 1_700_000_000_000i64;

        let generic = prepare_request(
            &{
                let mut c = channel(NotifyKind::Generic, "https://example.com/hook");
                c.secret = "s3cret".to_string();
                c
            },
            EVENT_SCHEDULE_RESULT,
            "标题",
            "正文",
            &fields,
            at,
        )
        .expect("generic");
        assert_eq!(generic.url, "https://example.com/hook");
        assert!(generic
            .headers
            .iter()
            .any(|(k, v)| k == "Authorization" && v == "Bearer s3cret"));
        let body = generic.json_body.expect("json body");
        assert_eq!(body["title"], "标题");
        assert_eq!(body["event"], EVENT_SCHEDULE_RESULT);
        assert_eq!(body["fields"]["task"], "checkin");

        let feishu = prepare_request(
            &channel(NotifyKind::Feishu, "https://open.feishu.cn/hook"),
            EVENT_TEST,
            "标题",
            "正文",
            &fields,
            at,
        )
        .expect("feishu");
        let body = feishu.json_body.expect("json");
        assert_eq!(body["msg_type"], "text");
        assert_eq!(body["content"]["text"], "标题\n正文");
        assert!(body.get("sign").is_none(), "无 secret 不签名");

        let mut signed_feishu = channel(NotifyKind::Feishu, "https://open.feishu.cn/hook");
        signed_feishu.secret = "secret".to_string();
        let signed = prepare_request(
            &signed_feishu,
            EVENT_TEST,
            "t",
            "b",
            &fields,
            at,
        )
        .expect("signed feishu");
        assert!(signed.json_body.unwrap().get("sign").is_some());

        let mut ding = channel(NotifyKind::Dingtalk, "https://oapi.dingtalk.com/robot/send?access_token=x");
        ding.secret = "SEC123".to_string();
        let signed_ding = prepare_request(&ding, EVENT_TEST, "t", "b", &fields, at).expect("ding");
        assert!(signed_ding.url.contains("&timestamp=1700000000000&sign="), "URL: {}", signed_ding.url);
        assert_eq!(
            signed_ding.json_body.unwrap()["msgtype"],
            json!("text")
        );

        let wecom = prepare_request(
            &channel(NotifyKind::Wecom, "https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=x"),
            EVENT_TEST,
            "t",
            "b",
            &fields,
            at,
        )
        .expect("wecom");
        assert_eq!(wecom.json_body.unwrap()["msgtype"], json!("text"));

        let mut telegram = channel(NotifyKind::Telegram, "");
        telegram.token = "123:abc".to_string();
        telegram.chat_id = "42".to_string();
        let tg = prepare_request(&telegram, EVENT_TEST, "标题", "正文", &fields, at).expect("tg");
        assert_eq!(tg.url, "https://api.telegram.org/bot123:abc/sendMessage");
        assert_eq!(tg.json_body.unwrap()["chat_id"], json!("42"));

        let ntfy = prepare_request(
            &channel(NotifyKind::Ntfy, "https://ntfy.sh/my-topic"),
            EVENT_TEST,
            "标题",
            "正文",
            &fields,
            at,
        )
        .expect("ntfy");
        assert_eq!(ntfy.text_body.as_deref(), Some("标题\n正文"));
        assert!(ntfy.json_body.is_none());
    }

    #[test]
    fn config_and_log_round_trip_isolated_paths() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config_path = dir.path().join("notify.json");
        let log_path = dir.path().join("notify_log.jsonl");
        assert!(!load_config_at(&config_path).enabled, "默认关闭");
        let saved = save_config_at(
            &config_path,
            NotifyConfig {
                enabled: true,
                channels: vec![channel(NotifyKind::Generic, "https://example.com/hook")],
                ..NotifyConfig::default()
            },
        )
        .expect("保存配置");
        assert!(saved.enabled);
        let loaded = load_config_at(&config_path);
        assert_eq!(loaded.channels.len(), 1);
        assert_eq!(loaded.channels[0].url, "https://example.com/hook");

        let entry = NotifyLogEntry {
            id: "log1".to_string(),
            at: 1,
            event: EVENT_TEST.to_string(),
            title: "t".to_string(),
            body: "b".to_string(),
            ok: true,
            results: Vec::new(),
        };
        append_log_at(&log_path, &entry).expect("写日志");
        let logs = list_logs_at(&log_path, 10);
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].id, "log1");

        // 损坏配置文件回落默认关闭，不 panic。
        std::fs::write(&config_path, "{broken").unwrap();
        assert!(!load_config_at(&config_path).enabled);
    }

    #[test]
    fn config_disk_format_pretty_json_and_no_tmp_leftover() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config_path = dir.path().join("notify.json");
        let saved = save_config_at(
            &config_path,
            NotifyConfig {
                enabled: true,
                channels: vec![channel(NotifyKind::Generic, "https://example.com/hook")],
                ..NotifyConfig::default()
            },
        )
        .expect("保存配置");

        // 磁盘原文 = pretty JSON（无尾随换行），与迁移前 config::atomic_write 产物一致。
        let raw = std::fs::read_to_string(&config_path).expect("读回原文");
        let expected = serde_json::to_string_pretty(&saved).expect("pretty 序列化");
        assert_eq!(raw, expected);

        // 原子写成功路径不应残留 *.tmp-* 临时文件。
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .filter(|name| name.contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "残留临时文件：{leftovers:?}");
    }

    #[test]
    fn schedule_notification_summary_detects_failures() {
        let ok_result = json!({
            "task": "checkin",
            "regions": [{ "region": "cn", "ok": true, "failed": 0 }]
        });
        let (title, body, failed) = build_schedule_notification(&ok_result);
        assert!(title.contains("WorkBuddy 签到"));
        assert!(!failed);
        assert!(body.contains("checkin"));

        let bad_result = json!({
            "task": "qoder_keepalive",
            "regions": [{ "region": "cn", "ok": true }, { "region": "global", "ok": false, "error": "token expired" }]
        });
        let (title, _, failed) = build_schedule_notification(&bad_result);
        assert!(failed);
        assert!(title.contains("需要关注"));
        assert!(title.contains("Qoder 保活"));
    }

    #[test]
    fn event_toggles_gate_dispatch() {
        let config = NotifyConfig {
            enabled: true,
            events: NotifyEvents {
                schedule_result: false,
                credential_alert: true,
                quota_alert: false,
            },
            channels: vec![channel(NotifyKind::Generic, "https://example.com/hook")],
            ..NotifyConfig::default()
        };
        assert!(!config.event_enabled(EVENT_SCHEDULE_RESULT));
        assert!(config.event_enabled(EVENT_CREDENTIAL_ALERT));
        assert!(!config.event_enabled(EVENT_QUOTA_ALERT));
        assert!(config.event_enabled(EVENT_TEST));
        assert!(!config.event_enabled("unknown"));

        // 默认：三个真实事件开关全开（quota_alert 新增后缺省 true）。
        let defaults = NotifyEvents::default();
        assert!(defaults.schedule_result && defaults.credential_alert && defaults.quota_alert);
        assert!(NotifyConfig::default().event_enabled(EVENT_QUOTA_ALERT));
    }

    #[test]
    fn quota_alert_event_defaults_true_for_legacy_config_json() {
        // 旧版 notify.json（没有 quotaAlert 字段）⇒ 反序列化后按 true 处理。
        let legacy: NotifyConfig =
            serde_json::from_value(json!({"version": 1, "enabled": true})).expect("旧配置可读");
        assert!(legacy.events.quota_alert, "缺省 quotaAlert 必须为 true");
        assert!(legacy.event_enabled(EVENT_QUOTA_ALERT));

        // 显式 false 必须被尊重，且 JSON 键名为 camelCase `quotaAlert`。
        let off: NotifyEvents =
            serde_json::from_value(json!({"scheduleResult": true, "credentialAlert": true, "quotaAlert": false}))
                .expect("事件开关可读");
        assert!(!off.quota_alert);
        let round = serde_json::to_value(NotifyEvents::default()).expect("序列化");
        assert_eq!(round["quotaAlert"], json!(true));
        assert_eq!(round["scheduleResult"], json!(true));
        assert_eq!(round["credentialAlert"], json!(true));
    }

    #[test]
    fn select_channels_for_target_matches_name_kind_or_falls_back_to_all_enabled() {
        let mut feishu = channel(NotifyKind::Feishu, "https://example.com/feishu");
        feishu.id = "c-feishu".to_string();
        feishu.name = "飞书主渠道".to_string();
        let mut generic = channel(NotifyKind::Generic, "https://example.com/hook");
        generic.id = "c-ops".to_string();
        generic.name = "Ops Hook".to_string();
        let mut disabled = channel(NotifyKind::Dingtalk, "https://example.com/ding");
        disabled.id = "c-off".to_string();
        disabled.name = "停用钉钉".to_string();
        disabled.enabled = false;
        let config = NotifyConfig {
            enabled: true,
            channels: vec![feishu.clone(), generic.clone(), disabled],
            ..NotifyConfig::default()
        };
        let ids = |channels: Vec<NotifyChannel>| -> Vec<String> {
            channels.into_iter().map(|channel| channel.id).collect()
        };

        // 未指定 / "inapp" / 通配 ⇒ 全部启用渠道（停用渠道永不出现）。
        assert_eq!(ids(select_channels_for_target(&config, None)), vec!["c-feishu", "c-ops"]);
        assert_eq!(ids(select_channels_for_target(&config, Some(""))), vec!["c-feishu", "c-ops"]);
        assert_eq!(ids(select_channels_for_target(&config, Some("inapp"))), vec!["c-feishu", "c-ops"]);
        assert_eq!(ids(select_channels_for_target(&config, Some("ALL"))), vec!["c-feishu", "c-ops"]);

        // 按名称（忽略大小写与首尾空白）、按类型、按 id 定向。
        assert_eq!(ids(select_channels_for_target(&config, Some("飞书主渠道"))), vec!["c-feishu"]);
        assert_eq!(ids(select_channels_for_target(&config, Some("  ops hook "))), vec!["c-ops"]);
        assert_eq!(ids(select_channels_for_target(&config, Some("feishu"))), vec!["c-feishu"]);
        assert_eq!(ids(select_channels_for_target(&config, Some("GENeric"))), vec!["c-ops"]);
        assert_eq!(ids(select_channels_for_target(&config, Some("c-ops"))), vec!["c-ops"]);

        // 未匹配 / 只命中停用渠道 ⇒ 回落全部启用渠道（不静默丢通知）。
        assert_eq!(ids(select_channels_for_target(&config, Some("不存在的渠道"))), vec!["c-feishu", "c-ops"]);
        assert_eq!(ids(select_channels_for_target(&config, Some("dingtalk"))), vec!["c-feishu", "c-ops"]);
        assert_eq!(ids(select_channels_for_target(&config, Some("停用钉钉"))), vec!["c-feishu", "c-ops"]);
    }

    #[tokio::test]
    async fn quota_alert_gates_skip_with_zero_outbound() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = super::super::config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();

        // ① 默认配置（总开关关）⇒ skipped / disabled，0 出站（渠道 URL 指向不可达地址也绝不发）。
        let outcome = dispatch_event_targeted(
            EVENT_QUOTA_ALERT,
            Some("飞书主渠道"),
            "t",
            "b",
            json!({}),
        )
        .await;
        assert!(outcome.skipped == Some(true));
        assert_eq!(outcome.reason.as_deref(), Some("disabled"));
        assert!(outcome.results.is_empty());
        assert_eq!(
            spawn_async_event_targeted(EVENT_QUOTA_ALERT, None, "t".into(), "b".into(), json!({})),
            Some("disabled")
        );

        // ② 总开关开、quotaAlert 事件开关关 ⇒ event_disabled，0 出站。
        save_notify_config(NotifyConfig {
            enabled: true,
            events: NotifyEvents {
                schedule_result: true,
                credential_alert: true,
                quota_alert: false,
            },
            channels: vec![channel(NotifyKind::Generic, "http://127.0.0.1:1/never-called")],
            ..NotifyConfig::default()
        })
        .expect("保存通知配置");
        let outcome = dispatch_event_targeted(EVENT_QUOTA_ALERT, None, "t", "b", json!({})).await;
        assert_eq!(outcome.skipped, Some(true));
        assert_eq!(outcome.reason.as_deref(), Some("event_disabled"));
        assert!(outcome.results.is_empty());
        assert_eq!(
            spawn_async_event_targeted(EVENT_QUOTA_ALERT, Some("feishu"), "t".into(), "b".into(), json!({})),
            Some("event_disabled")
        );

        // ③ 事件开但没有任何启用渠道 ⇒ no_channels，0 出站。
        save_notify_config(NotifyConfig {
            enabled: true,
            events: NotifyEvents::default(),
            channels: Vec::new(),
            ..NotifyConfig::default()
        })
        .expect("保存通知配置");
        let outcome = dispatch_event_targeted(EVENT_QUOTA_ALERT, None, "t", "b", json!({})).await;
        assert_eq!(outcome.reason.as_deref(), Some("no_channels"));
        assert!(outcome.results.is_empty());
        assert_eq!(
            spawn_async_event_targeted(EVENT_QUOTA_ALERT, None, "t".into(), "b".into(), json!({})),
            Some("no_channels")
        );
    }
}