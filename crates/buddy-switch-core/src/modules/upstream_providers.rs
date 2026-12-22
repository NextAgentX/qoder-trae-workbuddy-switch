//! v14 W9：跨 Agent 上游适配注册表 + 通用签到执行器（纯决策 / 解析 + 真实 HTTP 编排）。
//!
//! # 背景
//!
//! 用户原话：「账号需要支持登录所有 agent，都需要支持转 api，能支持签到的就实现签到」。
//! 本模块把既有 6 个账号型 Agent 与图2 的 10 个客户端 Agent（Kimi / ZCode / CodeBuddy /
//! Gemini / Copilot / Pi / Grok Build / MiniMax Code / Antigravity / Oh My Pi）统一成
//! 「可登录账号 + 可转 2API 上游 + （有协议的）可签到」的适配位。
//!
//! # 诚实标注口径（W10 验收 P1）
//!
//! - `api2` / `checkin` 只表示**已接通可调度**；未接线的适配位 `api2=false` / `checkin=false`，
//!   并在 `api2_status` / `checkin_status` 标 `planned`（转发待接线），前端不得呈现为可用。
//! - 签到协议口径以 magpie `internal/provider/minimax_checkin.go` 为准；本模块只放决策 /
//!   解析纯逻辑（可单测 mock JSON），真实 HTTP 编排在 `run_minimax_checkin` 内调用
//!   `config::http_request` 完成。
//!
//! # 状态枚举
//!
//! `claimed`（本次签到成功）/ `done`（今日已签）/ `ineligible`（无资格）/
//! `inactive`（当前无可领签到日）/ `auth`（凭据失效，需重新登录）/ `failed`（接口或业务失败）/
//! `unknown`（该 Agent 暂无签到协议）。

use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use md5::{Digest as _, Md5};

use super::config;
use super::upstream_accounts;

/// 单个 Agent 的上游适配元数据（不含任何凭据）。
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpstreamProviderMeta {
    /// 插件 id（与前端 agent-plugins.ts 对齐）。
    pub id: String,
    /// 展示名。
    pub name: String,
    /// `account`（既有账号型）/ `client`（图2 客户端型）。
    pub kind: String,
    /// 是否可在账号页登录。
    pub loginable: bool,
    /// 可行登录方式（机器枚举：browser-oauth / device-code / oauth-callback / sms /
    /// manual-credential / local-import / cli-signin）。
    pub login_kinds: Vec<String>,
    /// 是否可转换为 2API 上游（仅指「已接通可调度」；适配位未接线为 false）。
    pub api2: bool,
    /// 2API 真实状态：`ready`（已接通）/ `planned`（适配位，转发待接线）/ None。
    pub api2_status: Option<String>,
    /// 上游协议：openai / anthropic / gemini / mixed。
    pub upstream_protocol: Option<String>,
    /// 上游 base URL；后端按区域覆盖时为 None。
    pub upstream_base: Option<String>,
    /// 是否存在真实可调度签到。
    pub checkin: bool,
    /// 签到真实状态：`ready` / `planned` / None。
    pub checkin_status: Option<String>,
    /// 签到端点（magpie / cc-switch 协议为准）；无签到时为 None。
    pub checkin_endpoint: Option<String>,
    /// 账号作用域。
    pub account_scopes: Vec<String>,
}

/// 2API 上游适配器：鉴权头 / 路径 / 模型 / 错误映射的静态位。
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpstreamAdapter {
    pub protocol: String,
    pub base_url: Option<String>,
    /// 鉴权头名：Authorization / x-api-key / x-goog-api-key / Cookie。
    pub auth_header: String,
    /// 鉴权方案前缀：Bearer / Token；无方案时为 None。
    pub auth_scheme: Option<String>,
    /// 已知模型；运行时由上游 `/models` 补全。
    pub models: Vec<String>,
}

/// 签到两步：先 GET 状态，满足条件再 POST 领取。
#[derive(Clone, Debug, PartialEq)]
pub struct CheckinPlan {
    pub status_url: String,
    pub claim_url: Option<String>,
}

/// 签到结果（与前端 `UpstreamCheckinResult` 对齐）。
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckinOutcome {
    pub status: String,
    pub message: String,
    pub reward: Option<f64>,
    pub streak: Option<i64>,
}

impl CheckinOutcome {
    pub fn new(status: &str, message: &str, reward: Option<f64>, streak: Option<i64>) -> Self {
        Self {
            status: status.to_string(),
            message: message.to_string(),
            reward,
            streak,
        }
    }

    fn failed(message: impl Into<String>) -> Self {
        Self::new("failed", &message.into(), None, None)
    }
}

/// 注册表（顺序同前端 AGENT_PLUGINS）。
pub fn registry() -> Vec<UpstreamProviderMeta> {
    vec![
        UpstreamProviderMeta {
            id: "workbuddy".into(),
            name: "WorkBuddy".into(),
            kind: "account".into(),
            loginable: true,
            login_kinds: vec!["browser-oauth".into(), "manual-credential".into(), "local-import".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("mixed".into()),
            upstream_base: None,
            checkin: true,
            checkin_status: Some("ready".into()),
            checkin_endpoint: None,
            account_scopes: vec!["wb-cn".into(), "wb-global".into()],
        },
        UpstreamProviderMeta {
            id: "trae".into(),
            name: "Trae".into(),
            kind: "account".into(),
            loginable: true,
            login_kinds: vec!["browser-oauth".into(), "manual-credential".into(), "local-import".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("mixed".into()),
            upstream_base: None,
            checkin: true,
            checkin_status: Some("ready".into()),
            checkin_endpoint: Some("https://api.trae.cn/trae/api/v2/ug/checkin_credits".into()),
            account_scopes: vec!["trae-cn".into(), "trae-global".into()],
        },
        UpstreamProviderMeta {
            id: "qoder".into(),
            name: "Qoder".into(),
            kind: "account".into(),
            loginable: true,
            login_kinds: vec!["device-code".into(), "manual-credential".into(), "local-import".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("mixed".into()),
            upstream_base: None,
            checkin: true,
            checkin_status: Some("ready".into()),
            checkin_endpoint: Some("https://openapi.qoder.com.cn/sash/api/v1/me/campaigns".into()),
            account_scopes: vec!["qoder-cn".into(), "qoder-global".into()],
        },
        UpstreamProviderMeta {
            id: "doubao".into(),
            name: "豆包".into(),
            kind: "account".into(),
            loginable: true,
            login_kinds: vec!["browser-oauth".into(), "manual-credential".into(), "local-import".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: None,
            checkin: true,
            checkin_status: Some("ready".into()),
            checkin_endpoint: None,
            account_scopes: vec!["doubao-cn".into()],
        },
        UpstreamProviderMeta {
            id: "loomy".into(),
            name: "Loomy".into(),
            kind: "account".into(),
            loginable: true,
            login_kinds: vec!["sms".into(), "local-import".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: None,
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["loomy-cn".into()],
        },
        UpstreamProviderMeta {
            id: "raccoon".into(),
            name: "小浣熊".into(),
            kind: "account".into(),
            loginable: true,
            login_kinds: vec!["oauth-callback".into(), "manual-credential".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: None,
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["raccoon-cn".into()],
        },
        UpstreamProviderMeta {
            id: "kimi".into(),
            name: "Kimi".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["manual-credential".into(), "local-import".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: Some("https://api.moonshot.cn/v1".into()),
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["kimi-cn".into()],
        },
        UpstreamProviderMeta {
            id: "zcode".into(),
            name: "ZCode".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["local-import".into(), "manual-credential".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("anthropic".into()),
            upstream_base: Some("https://api.z.ai/api/anthropic".into()),
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["zcode-cn".into()],
        },
        UpstreamProviderMeta {
            id: "codebuddy".into(),
            name: "CodeBuddy".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["cli-signin".into(), "manual-credential".into(), "local-import".into()],
            api2: false,
            api2_status: Some("planned".into()),
            upstream_protocol: Some("anthropic".into()),
            upstream_base: None,
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["codebuddy-cn".into()],
        },
        UpstreamProviderMeta {
            id: "gemini".into(),
            name: "Gemini".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["local-import".into(), "manual-credential".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("gemini".into()),
            upstream_base: Some("https://generativelanguage.googleapis.com/v1beta".into()),
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["gemini-cn".into()],
        },
        UpstreamProviderMeta {
            id: "copilot".into(),
            name: "GitHub Copilot".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["device-code".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: Some("https://api.githubcopilot.com".into()),
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["copilot-cn".into()],
        },
        UpstreamProviderMeta {
            id: "pi".into(),
            name: "Pi".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["local-import".into(), "manual-credential".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: Some("https://chatgpt.com/backend-api/codex".into()),
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["pi-cn".into()],
        },
        UpstreamProviderMeta {
            id: "grokbuild".into(),
            name: "Grok Build".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["cli-signin".into(), "local-import".into()],
            api2: false,
            api2_status: Some("planned".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: None,
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["grokbuild-cn".into()],
        },
        UpstreamProviderMeta {
            id: "mcode".into(),
            name: "MiniMax Code".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["manual-credential".into(), "local-import".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: Some("https://api.minimaxi.com/v1".into()),
            checkin: true,
            checkin_status: Some("ready".into()),
            checkin_endpoint: Some("https://agent.minimax.cn/minimax-cloud/api/v1/signin".into()),
            account_scopes: vec!["mcode-cn".into()],
        },
        UpstreamProviderMeta {
            id: "agy".into(),
            name: "Antigravity".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["oauth-callback".into(), "local-import".into()],
            api2: false,
            api2_status: Some("planned".into()),
            upstream_protocol: Some("mixed".into()),
            upstream_base: None,
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["agy-cn".into()],
        },
        UpstreamProviderMeta {
            id: "omp".into(),
            name: "Oh My Pi".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["manual-credential".into()],
            api2: false,
            api2_status: Some("planned".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: None,
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["omp-cn".into()],
        },
    ]
}

/// 按 id 取注册表元数据。
pub fn provider(id: &str) -> Option<UpstreamProviderMeta> {
    registry().into_iter().find(|p| p.id == id)
}

/// 2API 适配器：按 provider 给出鉴权头 / 方案 / base / 协议。
pub fn adapter_for(id: &str) -> Option<UpstreamAdapter> {
    let meta = provider(id)?;
    let (auth_header, auth_scheme) = match id {
        "gemini" => ("x-goog-api-key".into(), None),
        _ => ("Authorization".into(), Some("Bearer".into())),
    };
    Some(UpstreamAdapter {
        protocol: meta.upstream_protocol.unwrap_or_else(|| "openai".into()),
        base_url: meta.upstream_base,
        auth_header,
        auth_scheme,
        models: Vec::new(),
    })
}

/// 签到计划：状态端点 + 领取端点。
pub fn checkin_plan(id: &str) -> Option<CheckinPlan> {
    let meta = provider(id)?;
    if !meta.checkin {
        return None;
    }
    let base = meta.checkin_endpoint?;
    Some(CheckinPlan {
        status_url: format!("{base}/status"),
        claim_url: Some(format!("{base}/claim")),
    })
}

/* ------------------------------------------------------------------ */
/* MiniMax Code 签到协议（对齐 magpie `minimax_checkin.go`）             */
/* ------------------------------------------------------------------ */

/// 页面签名密钥（magpie 常量；MiniMax 当前不校验签名，仍按页面口径带上）。
const MM_SIGN_SECRET: &str = "I*7Cf%WZ#S&%1RlZJ&C2";

/// 面板日状态：1 未开始 / 2 可领取 / 3 已领取 / 4 已关闭。
const MM_DAY_CLAIMED: i64 = 3;
const MM_DAY_DISABLED: i64 = 4;

fn mm_headers(token: &str, body: &str) -> HashMap<String, String> {
    let ts = chrono::Utc::now().timestamp().to_string();
    let mut hasher = Md5::new();
    hasher.update(format!("{}{}{}", ts, MM_SIGN_SECRET, body).as_bytes());
    let signature = format!("{:x}", hasher.finalize());
    let mut headers = HashMap::new();
    headers.insert("Accept".into(), "application/json".into());
    headers.insert("Authorization".into(), format!("Bearer {token}"));
    headers.insert("x-timestamp".into(), ts);
    headers.insert("x-signature".into(), signature);
    headers
}

fn mm_base_code(value: &Value) -> Option<(i64, String)> {
    let base = value.get("base_resp")?;
    let code = base.get("status_code").and_then(|v| v.as_i64())?;
    let msg = base.get("status_msg").and_then(|v| v.as_str()).unwrap_or_default().to_string();
    Some((code, msg))
}

/// 401 / 403（或登录头过期）判为凭据失效。
fn mm_is_auth_envelope(value: &Value) -> bool {
    matches!(value.get("code").and_then(|v| v.as_u64()), Some(401) | Some(403))
}

/// 解析 MiniMax `/status` 响应（纯 JSON 决策，可单测）。
pub fn parse_minimax_status(value: &Value) -> CheckinOutcome {
    if mm_is_auth_envelope(value) {
        return CheckinOutcome::new("auth", "登录凭据已失效，请重新登录", None, None);
    }
    if let Some((code, msg)) = mm_base_code(value) {
        if code != 0 {
            return CheckinOutcome::failed(format!("code {code}: {msg}"));
        }
    }
    let days = value
        .get("data")
        .and_then(|d| d.get("days"))
        .and_then(|d| d.as_array());
    let today = days.and_then(|arr| arr.iter().find(|d| d.get("is_today").and_then(|v| v.as_bool()).unwrap_or(false)));
    let Some(today) = today else {
        return CheckinOutcome::new("inactive", "当前无可领取的签到日", None, None);
    };
    let status = today.get("status").and_then(|v| v.as_i64()).unwrap_or(0);
    let points = today.get("points").and_then(|v| v.as_f64());
    let day_no = today.get("day_no").and_then(|v| v.as_i64());
    match status {
        MM_DAY_CLAIMED => CheckinOutcome::new("done", "今日已签到", points, day_no),
        MM_DAY_DISABLED => CheckinOutcome::new("ineligible", "今日签到对该账号未开放", None, None),
        _ => CheckinOutcome::new("claimable", "可领取今日签到奖励", points, day_no),
    }
}

/// 解析 MiniMax `/claim` 响应（纯 JSON 决策，可单测）。
pub fn parse_minimax_claim(value: &Value) -> CheckinOutcome {
    if mm_is_auth_envelope(value) {
        return CheckinOutcome::new("auth", "登录凭据已失效，请重新登录", None, None);
    }
    if let Some((code, msg)) = mm_base_code(value) {
        if code != 0 {
            return CheckinOutcome::failed(format!("code {code}: {msg}"));
        }
    }
    let data = value.get("data");
    let claim_result = data.and_then(|d| d.get("claim_result")).and_then(|v| v.as_i64()).unwrap_or(0);
    let points = data.and_then(|d| d.get("points")).and_then(|v| v.as_f64());
    let day_no = data.and_then(|d| d.get("day_no")).and_then(|v| v.as_i64());
    match claim_result {
        1 => CheckinOutcome::new("claimed", "签到成功", points, day_no),
        2 => CheckinOutcome::new("done", "今日已签到", points, day_no),
        other => CheckinOutcome::failed(format!("claim_result {other}")),
    }
}

/// 通用签到入口：按 provider 分派。非 MiniMax Code 返回结构化 unknown，不伪造成功。
pub async fn run_checkin(provider_id: &str, access_token: &str) -> CheckinOutcome {
    if provider_id != "mcode" {
        return CheckinOutcome::new("unknown", "该 Agent 暂无签到协议", None, None);
    }
    run_minimax_checkin(access_token).await
}

/// 遍历账本内未停用、且有签到协议的账号执行一次签到（供每日调度通道接入）。
/// 无协议 / 凭据缺失的账号跳过；返回结构化结果列表（与 checkin.rs 既有账号结果同形）。
pub async fn run_ledger_checkins() -> Vec<Value> {
    let mut out = Vec::new();
    for (id, agent_id, token) in upstream_accounts::list_enabled_credentials() {
        let Some(meta) = provider(&agent_id) else {
            continue;
        };
        if !meta.checkin || token.is_empty() {
            continue;
        }
        let outcome = run_checkin(&agent_id, &token).await;
        out.push(json!({
            "accountId": id,
            "agentId": agent_id,
            "result": outcome.status,
            "message": outcome.message,
            "reward": outcome.reward,
            "streak": outcome.streak,
        }));
    }
    out
}

/// MiniMax Code 真实 HTTP 编排：GET `/status` → 可领取则 POST `/claim`。
async fn run_minimax_checkin(access_token: &str) -> CheckinOutcome {
    let base = match provider("mcode").and_then(|m| m.checkin_endpoint) {
        Some(base) => base,
        None => return CheckinOutcome::failed("MiniMax Code 未配置签到端点"),
    };
    let status_url = format!("{base}/status?timezone_id=Asia%2FShanghai");
    let status_headers = mm_headers(access_token, "");
    let status = config::http_request(&status_url, "GET", None, Some(&status_headers)).await;
    let parsed = parse_minimax_status(&status);
    match parsed.status.as_str() {
        "done" | "ineligible" | "inactive" | "auth" | "failed" => parsed,
        _ => {
            let claim_url = format!("{base}/claim?timezone_id=Asia%2FShanghai");
            let claim_body = json!({});
            let claim_headers = mm_headers(access_token, "{}");
            let claim = config::http_request(&claim_url, "POST", Some(claim_body), Some(&claim_headers)).await;
            parse_minimax_claim(&claim)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn registry_covers_all_loginable_agents() {
        let all = registry();
        let ids: Vec<&str> = all.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "workbuddy", "trae", "qoder", "doubao", "loomy", "raccoon",
                "kimi", "zcode", "codebuddy", "gemini", "copilot", "pi", "grokbuild",
                "mcode", "agy", "omp"
            ]
        );
        for p in &all {
            assert!(p.loginable);
            assert!(!p.login_kinds.is_empty());
        }
        // 6 个账号型 2API 已接通；10 个客户端里参考有固定上游事实的 6 家标 ready，
        // 其余 4 家（codebuddy / grokbuild / agy / omp）参考无固定 base，保持 planned。
        for p in all.iter().filter(|p| p.kind == "account") {
            assert!(p.api2);
            assert_eq!(p.api2_status.as_deref(), Some("ready"));
        }
        let ready_clients: Vec<&str> = all
            .iter()
            .filter(|p| p.kind == "client" && p.api2)
            .map(|p| p.id.as_str())
            .collect();
        assert_eq!(
            ready_clients,
            vec!["kimi", "zcode", "gemini", "copilot", "pi", "mcode"]
        );
        let planned_clients: Vec<&str> = all
            .iter()
            .filter(|p| p.kind == "client" && !p.api2)
            .map(|p| p.id.as_str())
            .collect();
        assert_eq!(planned_clients, vec!["codebuddy", "grokbuild", "agy", "omp"]);
        let checkin: Vec<&str> = all.iter().filter(|p| p.checkin).map(|p| p.id.as_str()).collect();
        assert_eq!(checkin, vec!["workbuddy", "trae", "qoder", "doubao", "mcode"]);
    }

    #[test]
    fn adapter_maps_protocol_and_auth_header() {
        let gemini = adapter_for("gemini").expect("gemini adapter");
        assert_eq!(gemini.protocol, "gemini");
        assert_eq!(gemini.auth_header, "x-goog-api-key");
        assert!(gemini.auth_scheme.is_none());

        let zcode = adapter_for("zcode").expect("zcode adapter");
        assert_eq!(zcode.protocol, "anthropic");
        assert_eq!(zcode.auth_header, "Authorization");
        assert_eq!(zcode.auth_scheme, Some("Bearer".into()));

        assert!(adapter_for("not-an-agent").is_none());
    }

    #[test]
    fn checkin_plan_returns_status_and_claim_urls_for_mcode() {
        let plan = checkin_plan("mcode").expect("mcode plan");
        assert_eq!(plan.status_url, "https://agent.minimax.cn/minimax-cloud/api/v1/signin/status");
        assert_eq!(plan.claim_url, Some("https://agent.minimax.cn/minimax-cloud/api/v1/signin/claim".into()));
        assert!(checkin_plan("kimi").is_none());
    }

    #[test]
    fn mcode_status_auth_when_unauthorized() {
        let outcome = parse_minimax_status(&json!({ "code": 401 }));
        assert_eq!(outcome.status, "auth");
    }

    #[test]
    fn mcode_status_done_when_today_already_claimed() {
        let outcome = parse_minimax_status(
            &json!({
                "base_resp": { "status_code": 0, "status_msg": "ok" },
                "data": { "days": [
                    { "day_no": 3, "points": 100, "status": 3, "is_today": true }
                ] }
            }),
        );
        assert_eq!(outcome.status, "done");
        assert_eq!(outcome.reward, Some(100.0));
        assert_eq!(outcome.streak, Some(3));
    }

    #[test]
    fn mcode_status_ineligible_when_day_closed() {
        let outcome = parse_minimax_status(
            &json!({
                "base_resp": { "status_code": 0, "status_msg": "ok" },
                "data": { "days": [
                    { "day_no": 4, "points": 0, "status": 4, "is_today": true }
                ] }
            }),
        );
        assert_eq!(outcome.status, "ineligible");
    }

    #[test]
    fn mcode_status_claimable_when_reward_open() {
        let outcome = parse_minimax_status(
            &json!({
                "base_resp": { "status_code": 0, "status_msg": "ok" },
                "data": { "days": [
                    { "day_no": 2, "points": 120, "status": 2, "is_today": true }
                ] }
            }),
        );
        assert_eq!(outcome.status, "claimable");
        assert_eq!(outcome.reward, Some(120.0));
    }

    #[test]
    fn mcode_status_inactive_when_no_today_day() {
        let outcome = parse_minimax_status(
            &json!({ "base_resp": { "status_code": 0, "status_msg": "ok" }, "data": { "days": [] } }),
        );
        assert_eq!(outcome.status, "inactive");
    }

    #[test]
    fn mcode_claim_success_and_already_today() {
        let ok = parse_minimax_claim(
            &json!({ "base_resp": { "status_code": 0 }, "data": { "claim_result": 1, "day_no": 4, "points": 120 } }),
        );
        assert_eq!(ok.status, "claimed");
        assert_eq!(ok.reward, Some(120.0));
        assert_eq!(ok.streak, Some(4));

        let done = parse_minimax_claim(
            &json!({ "base_resp": { "status_code": 0 }, "data": { "claim_result": 2, "day_no": 4, "points": 120 } }),
        );
        assert_eq!(done.status, "done");
    }

    #[test]
    fn mcode_claim_failed_on_business_code() {
        let bad = parse_minimax_claim(
            &json!({ "base_resp": { "status_code": 1001, "status_msg": "no quota" } }),
        );
        assert_eq!(bad.status, "failed");
    }

    #[test]
    fn non_mcode_status_parser_is_inactive() {
      let outcome = parse_minimax_status(&json!({}));
      assert_eq!(outcome.status, "inactive");
    }

    #[tokio::test]
    async fn non_mcode_provider_has_no_checkin() {
      // 非 mcode 走通用入口返回 unknown（纯分支，不触网）。
      let unknown = run_checkin("kimi", "tok").await;
      assert_eq!(unknown.status, "unknown");
    }
}
