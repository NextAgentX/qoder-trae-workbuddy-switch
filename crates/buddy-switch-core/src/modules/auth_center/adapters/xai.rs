//! xAI（Grok Build 授权来源）adapter：OIDC discovery + 设备码流 + 刷新 + 订阅额度。
//!
//! 常量与端点对齐参考实现：
//! - 登录：`cc-switch/src-tauri/src/proxy/providers/xai_oauth_auth.rs` ——
//!   Issuer `https://auth.x.ai`，discovery `https://auth.x.ai/.well-known/openid-configuration`；
//!   client_id `b1a00492-073a-47ea-816f-4c329264a828`，scope
//!   `openid profile email offline_access grok-cli:access api:access`；
//!   设备码端点从 discovery 文档读取（`device_authorization_endpoint` / `token_endpoint`）。
//! - 额度：`cc-switch/src-tauri/src/services/subscription_grok.rs` ——
//!   Grok CLI 的 OAuth 凭据（同一 OAuth client）调 grok.com 的 gRPC-web 账单端点
//!   `GrokBuildBilling/GetGrokCreditsConfig` 取 SuperGrok 订阅 credit 用量（响应无公开
//!   .proto，用通用 protobuf 扫描按字段路径启发式提取已用百分比与重置时间）；套餐名
//!   另问 Grok CLI 设置端点 `https://cli-chat-proxy.grok.com/v1/settings`（失败不影响额度）。

use serde_json::Value;

use super::super::http::{HttpRequest, HttpTransport};
use super::{decode_jwt_payload, int_field, now_ms, str_field};
use crate::modules::upstream_accounts::{AccountIdentity, AccountQuotaCache, AccountQuotaWindow};

/// 允许的 xAI 认证端点主机（防 discovery 文档把 token 端点指向任意域）。
const ALLOWED_HOST: &str = "auth.x.ai";

pub const ISSUER: &str = "https://auth.x.ai";
pub const DISCOVERY_URL: &str = "https://auth.x.ai/.well-known/openid-configuration";
pub const CLIENT_ID: &str = "b1a00492-073a-47ea-816f-4c329264a828";
pub const SCOPE: &str = "openid profile email offline_access grok-cli:access api:access";
pub const DEFAULT_EXPIRES_IN: u64 = 900;
pub const MAX_DEVICE_LIFETIME_SECS: u64 = 24 * 60 * 60;
pub const DEFAULT_TOKEN_LIFETIME_SECS: i64 = 3_600;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discovery {
    pub device_authorization_endpoint: String,
    pub token_endpoint: String,
    pub userinfo_endpoint: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceStart {
    pub device_code: String,
    pub user_code: String,
    pub verify_url: String,
    pub expires_in: u64,
    pub interval_secs: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DevicePoll {
    Pending,
    SlowDown(u64),
    Authorized(TokenSet),
    Expired,
    Denied(String),
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TokenSet {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub id_token: Option<String>,
    pub expires_at: Option<i64>,
}

/// 端点校验：必须 https、无 userinfo、无显式端口、主机属于 `auth.x.ai`。
pub fn validate_endpoint(url: &str) -> Result<String, String> {
    let trimmed = url.trim();
    let Some(rest) = trimmed.strip_prefix("https://") else {
        return Err(format!("xAI 端点必须使用 https: {url}"));
    };
    if rest.contains('@') {
        return Err(format!("xAI 端点不得带 userinfo: {url}"));
    }
    let host_port = rest.split('/').next().unwrap_or("");
    if host_port.contains(':') {
        return Err(format!("xAI 端点不得带显式端口: {url}"));
    }
    if !host_port.eq_ignore_ascii_case(ALLOWED_HOST) {
        return Err(format!("xAI 端点主机不在白名单（{ALLOWED_HOST}）: {url}"));
    }
    Ok(trimmed.to_string())
}

pub fn discovery_request() -> HttpRequest {
    HttpRequest::get(DISCOVERY_URL).with_header("Accept", "application/json")
}

pub fn parse_discovery(body: &Value) -> Result<Discovery, String> {
    let device_endpoint = str_field(body, "device_authorization_endpoint")
        .ok_or_else(|| "xAI discovery 缺少 device_authorization_endpoint".to_string())?;
    let token_endpoint = str_field(body, "token_endpoint")
        .ok_or_else(|| "xAI discovery 缺少 token_endpoint".to_string())?;
    Ok(Discovery {
        device_authorization_endpoint: validate_endpoint(&device_endpoint)?,
        token_endpoint: validate_endpoint(&token_endpoint)?,
        userinfo_endpoint: str_field(body, "userinfo_endpoint")
            .and_then(|url| validate_endpoint(&url).ok()),
    })
}

pub fn device_start_request(discovery: &Discovery) -> HttpRequest {
    HttpRequest::post_form(
        discovery.device_authorization_endpoint.clone(),
        vec![
            ("client_id".into(), CLIENT_ID.to_string()),
            ("scope".into(), SCOPE.to_string()),
        ],
    )
}

pub fn device_poll_request(discovery: &Discovery, device_code: &str) -> HttpRequest {
    HttpRequest::post_form(
        discovery.token_endpoint.clone(),
        vec![
            ("grant_type".into(), "urn:ietf:params:oauth:grant-type:device_code".into()),
            ("client_id".into(), CLIENT_ID.to_string()),
            ("device_code".into(), device_code.to_string()),
        ],
    )
}

pub fn refresh_request(discovery: &Discovery, refresh_token: &str) -> HttpRequest {
    HttpRequest::post_form(
        discovery.token_endpoint.clone(),
        vec![
            ("grant_type".into(), "refresh_token".into()),
            ("client_id".into(), CLIENT_ID.to_string()),
            ("refresh_token".into(), refresh_token.to_string()),
        ],
    )
}

pub fn parse_device_start(body: &Value) -> Result<DeviceStart, String> {
    let device_code =
        str_field(body, "device_code").ok_or_else(|| "xAI 设备码响应缺少 device_code".to_string())?;
    let user_code =
        str_field(body, "user_code").ok_or_else(|| "xAI 设备码响应缺少 user_code".to_string())?;
    let verify_url = str_field(body, "verification_uri_complete")
        .or_else(|| str_field(body, "verification_uri"))
        .unwrap_or_else(|| "https://auth.x.ai/device".to_string());
    let expires_in = int_field(body, "expires_in")
        .filter(|v| *v > 0)
        .map(|v| v as u64)
        .unwrap_or(DEFAULT_EXPIRES_IN)
        .min(MAX_DEVICE_LIFETIME_SECS);
    let interval_secs = int_field(body, "interval")
        .filter(|v| *v > 0)
        .map(|v| v as u64)
        .unwrap_or(5)
        .clamp(1, 60);
    Ok(DeviceStart {
        device_code,
        user_code,
        verify_url,
        expires_in,
        interval_secs,
    })
}

pub fn parse_token_response(body: &Value) -> Result<TokenSet, String> {
    let access_token = str_field(body, "access_token")
        .ok_or_else(|| "xAI token 响应缺少 access_token".to_string())?;
    let refresh_token = str_field(body, "refresh_token");
    let id_token = str_field(body, "id_token");
    let expires_at = int_field(body, "expires_in")
        .filter(|v| *v > 0)
        .map(|secs| now_ms() + secs * 1000)
        .or_else(|| {
            decode_jwt_payload(&access_token)
                .and_then(|claims| claims.get("exp").and_then(Value::as_i64))
                .map(|secs| secs * 1000)
        });
    Ok(TokenSet {
        access_token,
        refresh_token,
        id_token,
        expires_at,
    })
}

pub fn parse_device_poll(status: u16, body: &Value) -> DevicePoll {
    if let Some(code) = super::oauth_error_code(body) {
        return match code.as_str() {
            "authorization_pending" => DevicePoll::Pending,
            "slow_down" => DevicePoll::SlowDown(5),
            "expired_token" => DevicePoll::Expired,
            "access_denied" => DevicePoll::Denied("用户拒绝了授权".to_string()),
            other => DevicePoll::Failed(format!("xAI 设备码轮询失败: {other}")),
        };
    }
    if !(200..300).contains(&status) {
        return DevicePoll::Failed(format!("xAI 设备码轮询失败: HTTP {status}"));
    }
    match parse_token_response(body) {
        Ok(tokens) => DevicePoll::Authorized(tokens),
        Err(error) => DevicePoll::Failed(error),
    }
}

/// 从 token 集合提取脱敏身份（email / name；org / edition 暂缺）。
pub fn identity_from_tokens(tokens: &TokenSet) -> AccountIdentity {
    let claims = tokens
        .id_token
        .as_deref()
        .and_then(decode_jwt_payload)
        .or_else(|| decode_jwt_payload(&tokens.access_token));
    let Some(claims) = claims else {
        return AccountIdentity::default();
    };
    AccountIdentity {
        login: str_field(&claims, "email")
            .or_else(|| str_field(&claims, "preferred_username"))
            .or_else(|| str_field(&claims, "name")),
        plan: str_field(&claims, "plan"),
        org: str_field(&claims, "org"),
        edition: str_field(&claims, "edition"),
    }
}

// ─────────────────────────── 订阅额度（grok.com gRPC-web 账单） ───────────────────────────

/// Grok CLI 账单 gRPC-web 端点（SuperGrok 订阅 credit 用量）。
///
/// 端口对齐 `cc-switch` `services/subscription_grok.rs`（其又移植自 CodexBar
/// `GrokWebBillingFetcher.swift`）：POST 空 gRPC-web 帧（1 字节 flags + 4 字节大端长度 0）。
pub const GROK_BILLING_URL: &str =
    "https://grok.com/grok_api_v2.GrokBuildBilling/GetGrokCreditsConfig";
/// Grok CLI 设置端点（套餐显示名 `subscription_tier_display` / `subscription_tier`）。
pub const GROK_SETTINGS_URL: &str = "https://cli-chat-proxy.grok.com/v1/settings";

/// 额度窗口 tier 兜底名（与 cc-switch 三档命名一致：按重置距离归入周 / 月 / 通用 credit）。
const TIER_CREDITS: &str = "credits";
const TIER_WEEKLY_LIMIT: &str = "weekly_limit";
const TIER_MONTHLY: &str = "monthly";

fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Grok 账单查询请求（空 gRPC-web 帧；头集逐字对齐参考实现）。
pub fn quota_request(access_token: &str) -> HttpRequest {
    HttpRequest::post_raw(GROK_BILLING_URL.to_string(), "application/grpc-web+proto", vec![0u8; 5])
        .with_header("Accept", "*/*")
        .with_header("x-grpc-web", "1")
        .with_header("x-user-agent", "connect-es/2.1.1")
        .with_header("Origin", "https://grok.com")
        .with_header("Referer", "https://grok.com/?_s=usage")
        .with_header("User-Agent", "buddy-switch")
        .bearer(access_token)
}

/// 套餐显示名查询请求（Grok CLI `/v1/settings`，JSON）。
pub fn plan_request(access_token: &str) -> HttpRequest {
    HttpRequest::get(GROK_SETTINGS_URL)
        .with_header("Accept", "application/json")
        .with_header("User-Agent", "buddy-switch")
        .bearer(access_token)
}

fn read_varint(bytes: &[u8], index: &mut usize) -> Option<u64> {
    let mut value: u64 = 0;
    let mut shift: u32 = 0;
    while *index < bytes.len() && shift < 64 {
        let byte = bytes[*index];
        *index += 1;
        value |= u64::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
        shift += 7;
    }
    None
}

/// protobuf 扫描收集到的字段（路径 = 从根到该字段的 field number 链）。
#[derive(Default)]
struct ProtobufScan {
    /// (path, float 值, 出现顺序)
    fixed32_fields: Vec<(Vec<u64>, f32, usize)>,
    /// (path, varint 值)
    varint_fields: Vec<(Vec<u64>, u64)>,
}

/// 递归扫描 protobuf 消息，收集 varint 与 fixed32 字段。
///
/// 无 .proto 定义，length-delimited 字段一律当嵌套消息试扫（深度 ≤4）；
/// 无法解析的字节从字段起点 +1 重新同步。返回下一个 fixed32 序号。
fn scan_protobuf(
    bytes: &[u8],
    depth: usize,
    path: &[u64],
    order: usize,
    scan: &mut ProtobufScan,
) -> usize {
    let mut index = 0;
    let mut next_order = order;

    while index < bytes.len() {
        let field_start = index;
        let key = match read_varint(bytes, &mut index) {
            Some(k) if k != 0 => k,
            _ => {
                index = field_start + 1;
                continue;
            }
        };
        let field_number = key >> 3;
        let wire_type = key & 0x07;
        let mut field_path = path.to_vec();
        field_path.push(field_number);

        match wire_type {
            0 => match read_varint(bytes, &mut index) {
                Some(value) => scan.varint_fields.push((field_path, value)),
                None => index = field_start + 1,
            },
            1 => {
                if index + 8 > bytes.len() {
                    return next_order;
                }
                index += 8;
            }
            2 => {
                let length = match read_varint(bytes, &mut index) {
                    Some(l) if l <= (bytes.len() - index) as u64 => l as usize,
                    _ => {
                        index = field_start + 1;
                        continue;
                    }
                };
                let end = index + length;
                if depth < 4 {
                    next_order =
                        scan_protobuf(&bytes[index..end], depth + 1, &field_path, next_order, scan);
                }
                index = end;
            }
            5 => {
                if index + 4 > bytes.len() {
                    return next_order;
                }
                let bits = u32::from_le_bytes([
                    bytes[index],
                    bytes[index + 1],
                    bytes[index + 2],
                    bytes[index + 3],
                ]);
                scan.fixed32_fields
                    .push((field_path, f32::from_bits(bits), next_order));
                next_order += 1;
                index += 4;
            }
            _ => index = field_start + 1,
        }
    }

    next_order
}

/// 拆出 gRPC-web data 帧（flags 高位 0x80 的 trailer 帧跳过）。
/// 任一帧长度非法时返回空——调用方再按裸 protobuf 兜底。
fn grpc_web_data_frames(data: &[u8]) -> Vec<&[u8]> {
    let mut frames = Vec::new();
    let mut index = 0;
    while index < data.len() {
        if index + 5 > data.len() {
            return Vec::new();
        }
        let flags = data[index];
        let length = u32::from_be_bytes([
            data[index + 1],
            data[index + 2],
            data[index + 3],
            data[index + 4],
        ]) as usize;
        let start = index + 5;
        let end = start + length;
        if end > data.len() {
            return Vec::new();
        }
        if flags & 0x80 == 0 {
            frames.push(&data[start..end]);
        }
        index = end;
    }
    frames
}

/// 响应体没有帧头时，看首字节是否像合法 protobuf tag（某些成功请求直接返回裸 protobuf）。
fn looks_like_protobuf_payload(data: &[u8]) -> bool {
    match data.first() {
        Some(&first) => {
            let field_number = first >> 3;
            let wire_type = first & 0x07;
            field_number > 0 && matches!(wire_type, 0 | 1 | 2 | 5)
        }
        None => false,
    }
}

/// 从 trailer 帧（flags & 0x80）解析 `grpc-status` / `grpc-message` 等字段。
fn grpc_web_trailer_fields(data: &[u8]) -> std::collections::HashMap<String, String> {
    let mut fields = std::collections::HashMap::new();
    let mut index = 0;
    while index + 5 <= data.len() {
        let flags = data[index];
        let length = u32::from_be_bytes([
            data[index + 1],
            data[index + 2],
            data[index + 3],
            data[index + 4],
        ]) as usize;
        let start = index + 5;
        let end = start + length;
        if end > data.len() {
            break;
        }
        if flags & 0x80 != 0 {
            if let Ok(text) = std::str::from_utf8(&data[start..end]) {
                for line in text.lines().filter(|l| !l.is_empty()) {
                    if let Some((key, value)) = line.split_once(':') {
                        fields.insert(
                            key.trim().to_lowercase(),
                            super::percent_decode(value.trim()),
                        );
                    }
                }
            }
        }
        index = end;
    }
    fields
}

/// 解析出的账单快照。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GrokBillingSnapshot {
    pub used_percent: f64,
    /// Unix 秒。
    pub resets_at: Option<i64>,
}

/// 从响应体提取已用百分比与重置时间（CodexBar `parseGRPCWebResponse` 的移植）。
///
/// 启发式：
/// - 百分比：wire-type 5 (float) 中路径末段为 1、值域 [0,100] 的字段，
///   取路径最浅、出现最早的那个；
/// - 重置时间：varint 中值落在合理 Unix 秒区间且晚于当前时刻的字段，
///   优先精确路径 [1,5,1]，否则取最近的未来时间；
/// - 零用量特判：proto3 会省略值为 0 的 percent 字段，此时若存在重置时间
///   和用量周期标记（路径 [1,6,*] 或 [1,8,1]=1/2），按 0% 处理。
fn parse_billing_payload(data: &[u8], now_secs: i64) -> Result<GrokBillingSnapshot, String> {
    let mut payloads = grpc_web_data_frames(data);
    if payloads.is_empty() && looks_like_protobuf_payload(data) {
        payloads = vec![data];
    }
    if payloads.is_empty() {
        return Err("Grok billing response contained no protobuf payload".to_string());
    }

    let mut scan = ProtobufScan::default();
    for payload in payloads {
        // 与 CodexBar 一致：fixed32 序号在每个顶层 data 帧内独立从 0 计数
        scan_protobuf(payload, 0, &[], 0, &mut scan);
    }

    let parsed_percent = scan
        .fixed32_fields
        .iter()
        .filter(|(path, value, _)| {
            path.last() == Some(&1) && value.is_finite() && *value >= 0.0 && *value <= 100.0
        })
        .min_by_key(|(path, _, order)| (path.len(), *order))
        .map(|(_, value, _)| f64::from(*value));

    let reset_candidates: Vec<(&[u64], i64)> = scan
        .varint_fields
        .iter()
        .filter(|(_, value)| (1_700_000_000..=2_100_000_000).contains(value))
        .map(|(path, value)| (path.as_slice(), *value as i64))
        .filter(|(_, ts)| *ts > now_secs)
        .collect();
    let reset = reset_candidates
        .iter()
        .filter(|(path, _)| *path == [1, 5, 1])
        .map(|(_, ts)| *ts)
        .min()
        .or_else(|| reset_candidates.iter().map(|(_, ts)| *ts).min());

    let has_usage_period = scan.varint_fields.iter().any(|(path, value)| {
        path.starts_with(&[1, 6]) || (path.as_slice() == [1, 8, 1] && (*value == 1 || *value == 2))
    });
    let no_usage_yet = parsed_percent.is_none()
        && scan.fixed32_fields.is_empty()
        && reset.is_some()
        && has_usage_period;

    let used_percent = match parsed_percent.or(if no_usage_yet { Some(0.0) } else { None }) {
        Some(p) => p,
        None => return Err("Could not locate usage percent in Grok billing response".to_string()),
    };

    Ok(GrokBillingSnapshot {
        used_percent,
        resets_at: reset,
    })
}

/// 认证类失败（token 无效/过期）的 gRPC 状态判定。
fn is_grpc_auth_failure(status: i64, message: &str) -> bool {
    if status == 16 {
        return true;
    }
    if status != 7 {
        return false;
    }
    let lower = message.to_lowercase();
    lower.contains("bad-credentials")
        || lower.contains("unauthenticated")
        || (lower.contains("oauth2") && lower.contains("could not be validated"))
        || (lower.contains("access token")
            && (lower.contains("invalid")
                || lower.contains("expired")
                || lower.contains("could not be validated")))
}

/// xAI 尚未提供团队主体的用量接口，识别其专属失败以给出可读提示。
fn is_team_billing_unavailable(status: i64, message: &str) -> bool {
    status == 9
        && matches!(
            message.trim().to_lowercase().as_str(),
            "no personal team" | "no personal team."
        )
}

/// 非 0 gRPC 状态 → 可读错误文案。
fn grpc_status_error_text(status: i64, message: &str) -> String {
    if is_grpc_auth_failure(status, message) {
        format!("Grok 凭据被拒绝（grpc-status {status}），请重新登录 grok")
    } else if is_team_billing_unavailable(status, message) {
        "Grok 团队额度的账单接口暂未开放".to_string()
    } else {
        format!("Grok 账单 RPC 失败（grpc-status {status}）：{message}")
    }
}

/// 套餐显示名：先 `subscription_tier_display`，再把 `subscription_tier` 规整成展示写法。
fn parse_grok_plan(body: &Value) -> Option<String> {
    let settings = body.get("settings").unwrap_or(body);
    let text = |key: &str| {
        settings
            .get(key)
            .or_else(|| body.get(key))?
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
    };
    if let Some(display) = text("subscription_tier_display") {
        return Some(display.to_string());
    }
    let raw = text("subscription_tier")?;
    let letters: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .collect::<String>()
        .to_ascii_lowercase();
    Some(match letters.as_str() {
        "supergrokheavy" | "heavy" => "SuperGrok Heavy".to_string(),
        "supergrok" => "SuperGrok".to_string(),
        other => other.to_string(),
    })
}

/// 按重置时间距今的天数推断窗口 tier 名：4–12 天 → 周窗口，20–45 天 → 月窗口，
/// 其余 → 通用 credit 额度。
fn tier_name_for_reset(resets_at: Option<i64>, now_secs: i64) -> &'static str {
    if let Some(ts) = resets_at {
        let days = ((ts - now_secs) as f64 / 86400.0).round() as i64;
        if (4..=12).contains(&days) {
            return TIER_WEEKLY_LIMIT;
        }
        if (20..=45).contains(&days) {
            return TIER_MONTHLY;
        }
    }
    TIER_CREDITS
}

/// 从 gRPC-web 响应构造额度缓存（纯函数，可单测）。
///
/// - HTTP 401/403 → 凭据被拒（Err）；
/// - 响应头（trailers-only）或响应体 trailer 里的非 0 `grpc-status` → 映射为 Err；
/// - 成功 → 单窗口 `AccountQuotaCache`（`used`/`limit` 均为 0–100 百分比口径）。
pub fn parse_quota_response(
    status: u16,
    headers: &[(String, String)],
    raw: &[u8],
    now_secs: i64,
) -> Result<AccountQuotaCache, String> {
    if status == 401 || status == 403 {
        return Err(format!("Grok 凭据被拒绝（HTTP {status}），请重新登录 grok"));
    }
    if !(200..300).contains(&status) {
        return Err(format!("Grok 额度查询失败：HTTP {status}"));
    }
    let header_value = |name: &str| {
        headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.trim().to_string())
    };
    if let Some(code) = header_value("grpc-status").and_then(|text| text.parse::<i64>().ok()) {
        if code != 0 {
            let message = header_value("grpc-message")
                .map(|text| super::percent_decode(&text))
                .unwrap_or_default();
            return Err(grpc_status_error_text(code, &message));
        }
    }
    let trailers = grpc_web_trailer_fields(raw);
    if let Some(code) = trailers
        .get("grpc-status")
        .and_then(|text| text.parse::<i64>().ok())
    {
        if code != 0 {
            let message = trailers
                .get("grpc-message")
                .map(String::as_str)
                .unwrap_or("");
            return Err(grpc_status_error_text(code, message));
        }
    }
    let snapshot = parse_billing_payload(raw, now_secs)
        .map_err(|error| format!("Grok 账单响应解析失败：{error}"))?;
    let tier = tier_name_for_reset(snapshot.resets_at, now_secs);
    Ok(AccountQuotaCache {
        plan: None,
        windows: vec![AccountQuotaWindow {
            id: tier.to_string(),
            used: Some(snapshot.used_percent.clamp(0.0, 100.0)),
            limit: Some(100.0),
            reset_at: snapshot.resets_at.map(|secs| secs * 1000),
            label: Some("Grok 订阅额度".to_string()),
        }],
        credits: None,
        balance: None,
        fetched_at: Some(now_ms()),
        source: Some("grokbuild".to_string()),
        last_error: None,
    })
}

/// 刷新 grokbuild 账号的订阅额度缓存。
///
/// 用账号的 OAuth access token 调 grok.com 账单 gRPC-web 端点；套餐名是加分项
/// （`/v1/settings` 失败/缺字段都不影响额度结果）。失败一律 `Err`（上层保留旧缓存）。
pub fn quota_refresh(
    transport: &dyn HttpTransport,
    access_token: &str,
) -> Result<AccountQuotaCache, String> {
    let token = access_token.trim();
    if token.is_empty() {
        return Err("grokbuild 账号缺少 access token".to_string());
    }
    let response = transport.send(&quota_request(token))?;
    let raw = response.raw_bytes.as_deref().unwrap_or(&[]);
    let mut quota = parse_quota_response(response.status, &response.headers, raw, now_secs())?;
    if let Ok(plan_response) = transport.send(&plan_request(token)) {
        if plan_response.is_success() {
            if let Some(plan) = parse_grok_plan(&plan_response.body) {
                quota.plan = Some(plan);
            }
        }
    }
    Ok(quota)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fixture_discovery_validates_endpoint_host() {
        let discovery = parse_discovery(&json!({
            "device_authorization_endpoint": "https://auth.x.ai/oauth2/device/code",
            "token_endpoint": "https://auth.x.ai/oauth2/token",
            "userinfo_endpoint": "https://auth.x.ai/oauth2/userinfo"
        }))
        .expect("discovery");
        assert_eq!(discovery.device_authorization_endpoint, "https://auth.x.ai/oauth2/device/code");
        assert_eq!(discovery.token_endpoint, "https://auth.x.ai/oauth2/token");
        assert_eq!(discovery.userinfo_endpoint.as_deref(), Some("https://auth.x.ai/oauth2/userinfo"));

        // 非白名单主机 / 明文 http / 显式端口 / userinfo 一律拒绝
        assert!(validate_endpoint("https://attacker.example/token").is_err());
        assert!(validate_endpoint("http://auth.x.ai/oauth2/token").is_err());
        assert!(validate_endpoint("https://auth.x.ai:8443/oauth2/token").is_err());
        assert!(validate_endpoint("https://user@auth.x.ai/oauth2/token").is_err());
        assert!(parse_discovery(&json!({ "token_endpoint": "https://auth.x.ai/t" })).is_err());
    }

    #[test]
    fn fixture_device_start_and_poll() {
        let discovery = parse_discovery(&json!({
            "device_authorization_endpoint": "https://auth.x.ai/oauth2/device/code",
            "token_endpoint": "https://auth.x.ai/oauth2/token"
        }))
        .unwrap();
        let start = parse_device_start(&json!({
            "device_code": "xai-dev-1",
            "user_code": "XAI-CODE",
            "verification_uri_complete": "https://auth.x.ai/device?user_code=XAI-CODE",
            "expires_in": 1800,
            "interval": 10
        }))
        .expect("start");
        assert_eq!(start.device_code, "xai-dev-1");
        assert_eq!(start.user_code, "XAI-CODE");
        assert_eq!(start.verify_url, "https://auth.x.ai/device?user_code=XAI-CODE");
        assert_eq!(start.expires_in, 1800);
        assert_eq!(start.interval_secs, 10);

        let req = device_start_request(&discovery);
        assert_eq!(req.url, "https://auth.x.ai/oauth2/device/code");
        let form = req.form.expect("form");
        assert!(form.contains(&("client_id".into(), CLIENT_ID.into())));
        assert!(form.contains(&("scope".into(), SCOPE.into())));

        let poll = device_poll_request(&discovery, "xai-dev-1");
        assert_eq!(poll.url, "https://auth.x.ai/oauth2/token");
        let form = poll.form.expect("form");
        assert!(form.contains(&("grant_type".into(), "urn:ietf:params:oauth:grant-type:device_code".into())));
        assert!(form.contains(&("device_code".into(), "xai-dev-1".into())));

        assert_eq!(
            parse_device_poll(400, &json!({ "error": "authorization_pending" })),
            DevicePoll::Pending
        );
        assert_eq!(
            parse_device_poll(429, &json!({ "error": "slow_down" })),
            DevicePoll::SlowDown(5)
        );
        assert_eq!(
            parse_device_poll(400, &json!({ "error": "expired_token" })),
            DevicePoll::Expired
        );
        match parse_device_poll(200, &json!({ "access_token": "xai-at", "refresh_token": "xai-rt", "expires_in": 3600 })) {
            DevicePoll::Authorized(tokens) => {
                assert_eq!(tokens.access_token, "xai-at");
                assert_eq!(tokens.refresh_token.as_deref(), Some("xai-rt"));
                assert!(tokens.expires_at.unwrap() > now_ms());
            }
            other => panic!("unexpected poll: {other:?}"),
        }
    }

    #[test]
    fn fixture_identity_and_refresh_request() {
        // {"email":"grok@example.com","preferred_username":"grokuser","plan":"SuperGrok"}
        let claims_b64 = "eyJlbWFpbCI6Imdyb2tAZXhhbXBsZS5jb20iLCJwcmVmZXJyZWRfdXNlcm5hbWUiOiJncm9rdXNlciIsInBsYW4iOiJTdXBlckdyb2sifQ";
        let id_token = format!("hdr.{claims_b64}.sig");
        let tokens = parse_token_response(&json!({ "access_token": "at", "id_token": id_token })).unwrap();
        let identity = identity_from_tokens(&tokens);
        assert_eq!(identity.login.as_deref(), Some("grok@example.com"));
        assert_eq!(identity.plan.as_deref(), Some("SuperGrok"));

        let discovery = parse_discovery(&json!({
            "device_authorization_endpoint": "https://auth.x.ai/oauth2/device/code",
            "token_endpoint": "https://auth.x.ai/oauth2/token"
        }))
        .unwrap();
        let refresh = refresh_request(&discovery, "xai-rt");
        assert_eq!(refresh.url, "https://auth.x.ai/oauth2/token");
        let form = refresh.form.expect("form");
        assert!(form.contains(&("grant_type".into(), "refresh_token".into())));
        assert!(form.contains(&("refresh_token".into(), "xai-rt".into())));
    }

    // ── 订阅额度（gRPC-web 账单）测试辅助：与参考 subscription_grok.rs 测试同款 protobuf 构造 ──

    fn varint(mut value: u64) -> Vec<u8> {
        let mut out = Vec::new();
        loop {
            let byte = (value & 0x7F) as u8;
            value >>= 7;
            if value == 0 {
                out.push(byte);
                break;
            }
            out.push(byte | 0x80);
        }
        out
    }

    fn field_varint(number: u64, value: u64) -> Vec<u8> {
        let mut out = varint(number << 3);
        out.extend(varint(value));
        out
    }

    fn field_float(number: u64, value: f32) -> Vec<u8> {
        let mut out = varint((number << 3) | 5);
        out.extend(value.to_bits().to_le_bytes());
        out
    }

    fn field_message(number: u64, payload: &[u8]) -> Vec<u8> {
        let mut out = varint((number << 3) | 2);
        out.extend(varint(payload.len() as u64));
        out.extend(payload);
        out
    }

    fn grpc_web_frame(flags: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![flags];
        out.extend((payload.len() as u32).to_be_bytes());
        out.extend(payload);
        out
    }

    const NOW: i64 = 1_750_000_000;

    #[test]
    fn billing_payload_parses_percent_and_reset_from_framed_and_bare_bodies() {
        // message { 1: { 1: 37.5f, 5: { 1: reset_ts } } }
        let reset_ts = (NOW + 30 * 86400) as u64;
        let inner = [
            field_float(1, 37.5),
            field_message(5, &field_varint(1, reset_ts)),
        ]
        .concat();
        let payload = field_message(1, &inner);
        let framed = grpc_web_frame(0, &payload);
        let snapshot = parse_billing_payload(&framed, NOW).expect("parse ok");
        assert_eq!(snapshot.used_percent, 37.5);
        assert_eq!(snapshot.resets_at, Some(reset_ts as i64));

        // 裸 protobuf 兜底（无帧头）。
        let bare = field_message(1, &field_float(1, 12.0));
        let snapshot = parse_billing_payload(&bare, NOW).expect("parse ok");
        assert_eq!(snapshot.used_percent, 12.0);
        assert_eq!(snapshot.resets_at, None);

        // 深层 [1,2,1]=99.0 不应盖过浅层 [1,1]=25.0。
        let inner = [
            field_message(2, &field_float(1, 99.0)),
            field_float(1, 25.0),
        ]
        .concat();
        let data = grpc_web_frame(0, &field_message(1, &inner));
        assert_eq!(parse_billing_payload(&data, NOW).unwrap().used_percent, 25.0);

        // proto3 省略 0 值 percent：仅有 [1,5,1] 重置时间 + [1,6,1] 周期标记 ⇒ 0%。
        let reset_ts = (NOW + 7 * 86400) as u64;
        let inner = [
            field_message(5, &field_varint(1, reset_ts)),
            field_message(6, &field_varint(1, 3)),
        ]
        .concat();
        let data = grpc_web_frame(0, &field_message(1, &inner));
        let snapshot = parse_billing_payload(&data, NOW).expect("0% 特判");
        assert_eq!(snapshot.used_percent, 0.0);
        assert_eq!(snapshot.resets_at, Some(reset_ts as i64));

        // 既无 percent 也无周期标记 ⇒ 解析错误（不退化成 0）。
        let data = grpc_web_frame(0, &field_message(1, &field_varint(7, 42)));
        assert!(parse_billing_payload(&data, NOW).is_err());
    }

    #[test]
    fn trailer_frames_are_excluded_and_expose_grpc_status() {
        let payload = field_message(1, &field_float(1, 50.0));
        let mut data = grpc_web_frame(0, &payload);
        data.extend(grpc_web_frame(0x80, b"grpc-status: 0\r\ngrpc-message: ok"));
        let snapshot = parse_billing_payload(&data, NOW).expect("parse ok");
        assert_eq!(snapshot.used_percent, 50.0);
        let trailers = grpc_web_trailer_fields(&data);
        assert_eq!(trailers.get("grpc-status").map(String::as_str), Some("0"));

        // 非 0 trailer ⇒ parse_quota_response 映射为 Err。
        let mut failed = grpc_web_frame(0, &payload);
        failed.extend(grpc_web_frame(0x80, b"grpc-status: 16\r\ngrpc-message: bad%20token"));
        let err = parse_quota_response(200, &[], &failed, NOW).unwrap_err();
        assert!(err.contains("凭据被拒绝") && err.contains("16"), "err={err}");
    }

    #[test]
    fn parse_quota_response_maps_status_headers_and_tier_names() {
        // 成功 + 7 天重置 ⇒ weekly_limit 窗口（used=百分比、reset_at 转毫秒）。
        let reset_ts = (NOW + 7 * 86400) as u64;
        let inner = [
            field_float(1, 42.0),
            field_message(5, &field_varint(1, reset_ts)),
        ]
        .concat();
        let data = grpc_web_frame(0, &field_message(1, &inner));
        let quota = parse_quota_response(200, &[], &data, NOW).expect("quota");
        assert_eq!(quota.source.as_deref(), Some("grokbuild"));
        assert_eq!(quota.windows.len(), 1);
        assert_eq!(quota.windows[0].id, "weekly_limit");
        assert_eq!(quota.windows[0].used, Some(42.0));
        assert_eq!(quota.windows[0].limit, Some(100.0));
        assert_eq!(quota.windows[0].reset_at, Some(reset_ts as i64 * 1000));

        // 30 天重置 ⇒ monthly；无重置 ⇒ credits。
        assert_eq!(tier_name_for_reset(Some(NOW + 30 * 86400), NOW), "monthly");
        assert_eq!(tier_name_for_reset(None, NOW), "credits");

        // HTTP 401/403 ⇒ 凭据被拒；5xx ⇒ 失败。
        assert!(parse_quota_response(401, &[], b"", NOW)
            .unwrap_err()
            .contains("凭据被拒绝"));
        assert!(parse_quota_response(503, &[], b"", NOW)
            .unwrap_err()
            .contains("HTTP 503"));

        // trailers-only：grpc-status 在响应头里。
        let headers = vec![
            ("grpc-status".to_string(), "7".to_string()),
            ("grpc-message".to_string(), "Bad-Credentials%3A%20expired".to_string()),
        ];
        let err = parse_quota_response(200, &headers, b"", NOW).unwrap_err();
        assert!(err.contains("凭据被拒绝"), "err={err}");
        let headers = vec![("grpc-status".to_string(), "9".to_string()), ("grpc-message".to_string(), "No Personal Team".to_string())];
        assert!(parse_quota_response(200, &headers, b"", NOW)
            .unwrap_err()
            .contains("团队额度"));
    }

    #[test]
    fn quota_refresh_sends_billing_request_and_best_effort_plan() {
        use crate::modules::auth_center::http::{FakeTransport, HttpResponse};
        let reset_ts = (NOW + 7 * 86400) as u64;
        let inner = [
            field_float(1, 18.0),
            field_message(5, &field_varint(1, reset_ts)),
        ]
        .concat();
        let framed = grpc_web_frame(0, &field_message(1, &inner));
        let fake = FakeTransport::new(vec![
            Ok(HttpResponse::ok_bytes(framed)),
            Ok(HttpResponse::ok(json!({
                "settings": { "subscription_tier_display": "SuperGrok" }
            }))),
        ]);
        let quota = quota_refresh(&fake, "xai-at-1").expect("quota");
        assert_eq!(quota.plan.as_deref(), Some("SuperGrok"));
        assert_eq!(quota.windows.len(), 1);
        assert_eq!(quota.windows[0].used, Some(18.0));

        let requests = fake.take_requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].method, "POST");
        assert_eq!(requests[0].url, GROK_BILLING_URL);
        assert_eq!(requests[0].raw_body.as_deref(), Some(&[0u8; 5][..]));
        assert!(requests[0]
            .headers
            .iter()
            .any(|(k, v)| k == "Authorization" && v == "Bearer xai-at-1"));
        assert!(requests[0]
            .headers
            .iter()
            .any(|(k, v)| k == "Content-Type" && v == "application/grpc-web+proto"));
        assert!(requests[0]
            .headers
            .iter()
            .any(|(k, v)| k == "x-grpc-web" && v == "1"));
        assert_eq!(requests[1].url, GROK_SETTINGS_URL);

        // 套餐端点失败不影响额度。
        let inner = [field_float(1, 5.0)].concat();
        let framed = grpc_web_frame(0, &field_message(1, &inner));
        let fake = FakeTransport::new(vec![
            Ok(HttpResponse::ok_bytes(framed)),
            Ok(HttpResponse { status: 500, body: json!({}), ..Default::default() }),
        ]);
        let quota = quota_refresh(&fake, "xai-at-2").expect("quota");
        assert_eq!(quota.plan, None);
        assert_eq!(quota.windows[0].id, "credits");

        // 空令牌直接拒绝（不发请求）。
        let fake = FakeTransport::new(vec![]);
        assert!(quota_refresh(&fake, "  ").is_err());
        assert!(fake.take_requests().is_empty());
    }

    #[test]
    fn grok_plan_parses_display_and_raw_tier() {
        assert_eq!(
            parse_grok_plan(&json!({
                "settings": { "subscription_tier": null, "subscription_tier_display": "SuperGrok" }
            }))
            .as_deref(),
            Some("SuperGrok")
        );
        assert_eq!(
            parse_grok_plan(&json!({ "subscription_tier": "SUPERGROK_HEAVY" })).as_deref(),
            Some("SuperGrok Heavy")
        );
        assert_eq!(parse_grok_plan(&json!({ "settings": {} })), None);
    }

    /// 真机探针（默认忽略；本机无 Grok 账号 ⇒ 离线测试仍不代表线上已验证）：
    ///   `GROK_LIVE_ACCESS_TOKEN=… cargo test -p buddy-switch-core --lib live_grok_quota_probe -- --ignored --nocapture`
    ///
    /// 成功应打印 `source=grokbuild`、单窗口 `weekly_limit/monthly/credits`、`used ∈ [0,100]` 与套餐名
    /// （若 `/v1/settings` 可用）；失败时错误文案应能区分 401/403、grpc-status 16/7、团队额度 status 9。
    #[test]
    #[ignore = "真机探针：需 GROK_LIVE_ACCESS_TOKEN（本机无 Grok 账号）"]
    fn live_grok_quota_probe() {
        let token = std::env::var("GROK_LIVE_ACCESS_TOKEN").expect("需 GROK_LIVE_ACCESS_TOKEN");
        let transport = crate::modules::auth_center::http::ReqwestTransport::new();
        let quota = quota_refresh(&transport, &token).expect("真机 Grok 额度查询失败");
        eprintln!("live_grok_quota_probe => {quota:?}");
        assert_eq!(quota.source.as_deref(), Some("grokbuild"));
        assert_eq!(quota.windows.len(), 1);
        let used = quota.windows[0].used.expect("used percent");
        assert!((0.0..=100.0).contains(&used), "used={used}");
    }
}