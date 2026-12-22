//! v15 R3：可自动化的上游设备码登录编排（纯解析 + 真实 reqwest 表单请求）。
//!
//! 当前唯一参考齐备、可自跑的设备流是 **GitHub Copilot**（对齐 magpie `copilot_signin.go`）：
//! - 设备码请求：`https://github.com/login/device/code`，form `client_id` + `scope=read:user`；
//! - 令牌轮询：`https://github.com/login/oauth/access_token`，form `client_id` + `device_code`
//!   + `grant_type=urn:ietf:params:oauth:grant-type:device_code`；
//! - 轮询错误：`authorization_pending` 继续；`expired_token` 过期；`access_denied` 拒绝。
//!
//! 凭据落账本由命令 / handler 层调用 `upstream_accounts::add` 完成（复用本轮加密落盘）；
//! 本模块只负责设备流编排与结果解析，不直接写账本。

use serde_json::Value;
use serde::Serialize;

use super::qoder::api::shared_client;

const COPILOT_CLIENT_ID: &str = "Iv1.b507a08c87ecfe98";
const COPILOT_DEVICE_URL: &str = "https://github.com/login/device/code";
const COPILOT_TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
const DEVICE_GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// 设备码发起结果（供前端展示 user code / 校验链接 / 超时 / 轮询间隔）。
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceStart {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: Option<String>,
    pub expires_in: i64,
    pub interval: i64,
}

/// 设备码轮询结果。
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DevicePoll {
    /// `pending`（待确认）/ `authorized`（已授权，带 accessToken）/ `expired` / `denied` / `failed`。
    pub status: String,
    pub access_token: Option<String>,
    pub message: String,
}

impl DevicePoll {
    /// 纯解析：把令牌响应 JSON 映射为轮询结果（可单测，不发网络）。
    fn from_value(value: &Value) -> Self {
        if let Some(error) = as_str(value, "error") {
            let message = as_str(value, "error_description").unwrap_or_else(|| error.clone());
            let status = match error.as_str() {
                "authorization_pending" => "pending",
                "expired_token" => "expired",
                "access_denied" => "denied",
                _ => "failed",
            };
            return Self {
                status: status.to_string(),
                access_token: None,
                message,
            };
        }
        let access_token = as_str(value, "access_token").filter(|token| !token.is_empty());
        match access_token {
            Some(token) => Self {
                status: "authorized".to_string(),
                access_token: Some(token),
                message: "授权成功".to_string(),
            },
            None => Self {
                status: "failed".to_string(),
                access_token: None,
                message: "令牌响应缺少 access_token".to_string(),
            },
        }
    }
}

fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// 发一次表单 POST，返回解析后的 JSON（网络 / 解析失败转 `Err`）。
async fn post_form(url: &str, pairs: &[(&str, &str)]) -> Result<Value, String> {
    let body = pairs
        .iter()
        .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let client = shared_client()?;
    let response = client
        .post(url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("Accept", "application/json")
        .body(body)
        .timeout(std::time::Duration::from_secs(30))
        .send()
        .await
        .map_err(|error| format!("设备码请求失败: {error}"))?;
    let status = response.status().as_u16();
    let text = response
        .text()
        .await
        .map_err(|error| format!("读取设备码响应失败: {error}"))?;
    if status == 401 || status == 403 {
        return Err("设备码请求被拒绝（401/403）".to_string());
    }
    serde_json::from_str::<Value>(&text).map_err(|error| format!("设备码响应解析失败: {error}"))
}

fn as_str(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(|v| v.as_str()).map(str::to_string)
}

/// 发起 Copilot 设备码登录。
pub async fn copilot_device_start() -> Result<DeviceStart, String> {
    let value = post_form(
        COPILOT_DEVICE_URL,
        &[
            ("client_id", COPILOT_CLIENT_ID),
            ("scope", "read:user"),
        ],
    )
    .await?;
    let device_code = as_str(&value, "device_code").ok_or("设备码响应缺少 device_code")?;
    let user_code = as_str(&value, "user_code").ok_or("设备码响应缺少 user_code")?;
    let verification_uri =
        as_str(&value, "verification_uri").ok_or("设备码响应缺少 verification_uri")?;
    let verification_uri_complete = as_str(&value, "verification_uri_complete");
    let expires_in = value
        .get("expires_in")
        .and_then(|v| v.as_i64())
        .unwrap_or(900);
    let interval = value.get("interval").and_then(|v| v.as_i64()).unwrap_or(5);
    Ok(DeviceStart {
        device_code,
        user_code,
        verification_uri,
        verification_uri_complete,
        expires_in,
        interval,
    })
}

/// 轮询 Copilot 设备码令牌。`authorization_pending` 返回 `pending`，由调用方按间隔再轮询。
pub async fn copilot_device_poll(device_code: &str) -> Result<DevicePoll, String> {
    let value = post_form(
        COPILOT_TOKEN_URL,
        &[
            ("client_id", COPILOT_CLIENT_ID),
            ("device_code", device_code),
            ("grant_type", DEVICE_GRANT_TYPE),
        ],
    )
    .await?;

    Ok(DevicePoll::from_value(&value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_device_start_fields() {
        let value = json!({
            "device_code": "dc_1",
            "user_code": "ABCD-1234",
            "verification_uri": "https://github.com/login/device",
            "verification_uri_complete": "https://github.com/login/device?code=ABCD-1234",
            "expires_in": 900,
            "interval": 5
        });
        let start = DeviceStart {
            device_code: as_str(&value, "device_code").unwrap(),
            user_code: as_str(&value, "user_code").unwrap(),
            verification_uri: as_str(&value, "verification_uri").unwrap(),
            verification_uri_complete: as_str(&value, "verification_uri_complete"),
            expires_in: value.get("expires_in").unwrap().as_i64().unwrap(),
            interval: value.get("interval").unwrap().as_i64().unwrap(),
        };
        assert_eq!(start.user_code, "ABCD-1234");
        assert_eq!(start.expires_in, 900);
    }

    #[test]
    fn poll_maps_pending_expired_denied_and_authorized() {
        let pending = json!({ "error": "authorization_pending" });
        assert_eq!(DevicePoll::from_value(&pending).status, "pending");

        let expired = json!({ "error": "expired_token", "error_description": "已过期" });
        assert_eq!(DevicePoll::from_value(&expired).status, "expired");

        let denied = json!({ "error": "access_denied" });
        assert_eq!(DevicePoll::from_value(&denied).status, "denied");

        let ok = json!({ "access_token": "ghu_xxx" });
        let poll = DevicePoll::from_value(&ok);
        assert_eq!(poll.status, "authorized");
        assert_eq!(poll.access_token.as_deref(), Some("ghu_xxx"));
    }

    #[test]
    fn percent_encode_keeps_unreserved() {
        assert_eq!(percent_encode("read:user"), "read%3Auser");
        assert_eq!(percent_encode("abc-123_~."), "abc-123_~.");
    }
}
