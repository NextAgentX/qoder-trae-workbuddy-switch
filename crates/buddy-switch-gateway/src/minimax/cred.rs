//! MiniMax web 凭据读取：外部账号库（`external_credit_accounts.json`）里
//! provider=`minimax` 的账号，`credential` 是 JSON blob
//! `{"token","uuid","deviceId","userId"}`（入库时已验完整性）。

use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct MinimaxWebCred {
    pub token: String,
    pub uuid: String,
    #[serde(rename = "deviceId")]
    pub device_id: String,
    #[serde(rename = "userId")]
    pub user_id: String,
}

#[derive(Debug)]
pub enum CredError {
    /// 账号库里有 provider=minimax 的账号但凭据解析失败（不应发生，入库已验）。
    Malformed(String),
    /// 没有可用账号。
    NoEntry,
}

impl std::fmt::Display for CredError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(detail) => {
                write!(f, "MiniMax 凭据格式无效：{detail}（删除后重新粘贴）")
            }
            Self::NoEntry => write!(
                f,
                "还没有 MiniMax 账号：到 MiniMax 平台页「账号」添加（粘贴 localStorage 凭据 JSON）"
            ),
        }
    }
}

impl MinimaxWebCred {
    /// 取第一个**可路由**的启用账号（与其它平台网关同一判据：跳过
    /// needs_login / 未恢复的 needs_verification / 冷却中的 rate_limited；
    /// 多账号轮询归 runtime，v0 单账号面）。
    pub fn load() -> Result<Self, CredError> {
        let accounts = buddy_switch_core::modules::external_credits::gateway_accounts("minimax")
            .map_err(|_| CredError::NoEntry)?;
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis() as i64)
            .unwrap_or(0);
        let account = accounts
            .iter()
            .find(|account| {
                buddy_switch_core::modules::external_credits::gateway_account_routable(
                    account, now_ms,
                )
            })
            .ok_or(CredError::NoEntry)?;
        serde_json::from_str(&account.credential)
            .map_err(|error| CredError::Malformed(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blob_parses_into_cred() {
        let cred: MinimaxWebCred =
            serde_json::from_str(r#"{"token":"t","uuid":"u","deviceId":"d","userId":"1"}"#)
                .unwrap();
        assert_eq!(cred.device_id, "d");
    }

    #[test]
    fn missing_field_is_a_parse_error() {
        let result: Result<MinimaxWebCred, _> = serde_json::from_str(r#"{"token":"t","uuid":"u"}"#);
        assert!(result.is_err());
    }
}
