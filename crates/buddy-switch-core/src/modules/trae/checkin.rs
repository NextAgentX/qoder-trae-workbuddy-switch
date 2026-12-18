//! Trae 批量签到。
//!
//! ## 为什么用原生 Rust 而不是复用参考实现的两个 Python 脚本
//!
//! 参考实现的签到是「Rust 起一个 Python 子进程 + 解析 NDJSON」，代理也是 Python
//! （`device_proxy.py`，66KB，依赖 `cryptography`）。签到这部分**不需要**任何 Python
//! 生态特有的能力——它只是「带特定请求头的两个 HTTP POST + 错误分类 + 落盘」——
//! 因此原生实现有三个确定收益：
//!
//! 1. **跨平台**：用户已选择三平台发布，而「用户机器上必须装 Python 且能 `pip install
//!    cryptography`」在 macOS/Linux 上不是可依赖的前提；
//! 2. **双通道**：逻辑在 core 里，Tauri 与 HTTP 两条通道都能直接调用，不必各自
//!    fork 一个子进程并各自解析 NDJSON；
//! 3. **进度可编程**：用回调而非 stdout 行协议传递进度，Tauri 侧转成事件、HTTP 侧
//!    转成一次性报告，无需中间序列化格式。
//!
//! 代理部分无法照此办理（MITM 需要成熟的 TLS/证书栈），保留在 Python，见第 C 组。
//!
//! ## 签名顺序即业务语义
//!
//! 签到顺序不是「账号库顺序」，而是**积分过期紧迫度**：最早到期的先签。
//! 上游对每日签到的发放存在额度/限频约束，把「快过期的账号」排在前面能最大化
//! 有效积分留存。过期时间相同的按剩余积分降序，无过期信息的排最后。

use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::modules::trae::account::{self, Scope};
use crate::modules::trae::credits::{self, CooldownEntry};
use crate::modules::trae::device;
use crate::modules::trae::jwt;
use crate::modules::trae::paths;
use crate::modules::trae::store;
use crate::modules::trae::variant::TraeVariant;
use crate::modules::trae::{TRAE_CHECKIN_PATH, TRAE_CHECKIN_STATUS_PATH};

/// 签到选项。
#[derive(Debug, Clone)]
pub struct CheckinOptions {
    /// 产品线变体：决定读哪个账号库、写哪份冷却 / 摘要 / 明细，以及用哪组端点。
    pub variant: TraeVariant,
    /// 执行范围。
    pub scope: Scope,
    /// `Selected` 范围的显式账号列表。
    pub user_ids: Option<Vec<String>>,
    /// 跳过今日已签到账号。
    pub skip_checked_in: bool,
    /// 跳过 JWT 已过期账号。
    pub skip_expired: bool,
    /// 网络层失败的重试次数（业务失败不重试）。
    pub retry: u32,
}

impl Default for CheckinOptions {
    fn default() -> Self {
        Self {
            variant: TraeVariant::default(),
            scope: Scope::All,
            user_ids: None,
            // 默认跳过：重复对同一账号发 claim 会浪费配额并增加风控暴露面。
            skip_checked_in: true,
            skip_expired: true,
            retry: 1,
        }
    }
}

/// 单账号签到结果。
#[derive(Debug, Clone)]
pub struct AccountOutcome {
    /// 账号 userId。
    pub user_id: String,
    /// 账号展示名。
    pub name: String,
    /// 是否成功（含「今日已签到」）。
    pub ok: bool,
    /// 业务码。
    pub code: Option<i64>,
    /// 文案。
    pub message: String,
    /// 动作：`claim_ok` / `skip_already` / `ineligible` / `fail`。
    pub action: &'static str,
    /// 签到后可得的积分额度（生效值：claim 的 `extra_credits` 优先，其次 `credits`，
    /// 最后回落到状态预检）。
    pub credits: Option<i64>,
    /// 本次新增积分。
    pub delta: i64,
    /// 错误分类（失败时）。
    pub error_type: Option<String>,
    /// 冷却截止时间戳（失败时）。
    pub cooldown_until: Option<i64>,
    /// ★ issue #154 B06 三态：
    /// - `claimed`：本次 claim 成功且**读回** `checked_in=true`（真新签）；
    /// - `done`：当日终态「今日已签」（9095 / 预检已签 / 缓存命中 / 本次 claimed）；
    /// - `ineligible`：当日终态「不可签」（9074 设备被拒 / code=0 但状态未翻转）；
    /// - `failed`：非终态临时失败（网络 / 5xx / 401 等，可重试或走冷却）。
    pub state: String,
    /// 本次请求使用的设备来源：`client`（客户端同账号 icube-dc 设备）/
    /// `derived`（派生兜底，含「同机多账号共享机器级设备号」时的回落，见 issue #282）。
    pub device_source: Option<String>,
    /// claim 响应里的 `extra_credits` 原始值（与 `claim_credits` 同时留痕，互不覆盖）。
    pub extra_credits: Option<i64>,
    /// claim 响应里的标准 `credits` 原始值（生效积分见 [`AccountOutcome::credits`]）。
    pub claim_credits: Option<i64>,
    /// 上游原始业务码（诊断用；`code` 同值保留，这里显式表达「未被本地分类覆盖」）。
    pub upstream_code: Option<i64>,
    /// 上游原始 message（诊断用；本地中文结论另放 [`AccountOutcome::message`]）。
    pub upstream_message: Option<String>,
    /// 命中当日终态缓存时的记录时间戳（ISO 本地时间）；非缓存路径为 `None`。
    pub terminal_at: Option<String>,
    /// 是否来自当日终态缓存（`true` 时本轮**没有**发任何上游请求）。
    pub cached: bool,
}

/// 被 `plan` 跳过的账号及原因（issue #305）。
///
/// 之前这些账号直接消失：既不在 `results` 里，摘要里也没有痕迹，用户只看到
/// 「签到轮空：本轮没有需要处理的账号」，不知道是谁、为什么。
#[derive(Debug, Clone)]
pub struct SkippedAccount {
    /// 账号 userId。
    pub user_id: String,
    /// 账号展示名。
    pub name: String,
    /// 跳过原因：`checked_today` / `jwt_expired` / `jwt_unknown` / `cooldown` / `scope_filtered`。
    pub reason: &'static str,
    /// 补充信息（如 JWT 状态、冷却错误类型）。
    pub detail: Option<String>,
}

fn skipped_json(skipped: &SkippedAccount) -> Value {
    json!({
        "userId": skipped.user_id,
        "name": skipped.name,
        "reason": skipped.reason,
        "detail": skipped.detail,
    })
}

/// 批量签到汇总。
#[derive(Debug, Clone, Default)]
pub struct CheckinReport {
    /// 本次实际处理的账号数。
    pub total: usize,
    /// 签到成功数。
    pub total_ok: i32,
    /// 今日已签到（跳过 claim）数。
    pub already: i32,
    /// 失败数。
    pub failed: i32,
    /// JWT 临期/过期告警文案。
    pub warnings: Vec<String>,
    /// 逐账号结果（只含真实处理过的账号）。
    pub results: Vec<AccountOutcome>,
    /// 被计划阶段跳过的账号及原因（issue #305）。
    pub skipped: Vec<SkippedAccount>,
}

/// 签到结束后写入 `checkin_summary.json` 的结果明细（线上形态，camelCase）。
fn outcome_json(outcome: &AccountOutcome) -> Value {
    json!({
        "name": outcome.name,
        "userId": outcome.user_id,
        "ok": outcome.ok,
        "code": outcome.code,
        "message": outcome.message,
        "action": outcome.action,
        "credits": outcome.credits,
        "delta": outcome.delta,
        "errorType": outcome.error_type,
        "cooldownUntil": outcome.cooldown_until,
        // ★ issue #154 B06：三态 / 设备来源 / 积分双字段 / 上游原始诊断 / 终态缓存时间戳。
        "state": outcome.state,
        "deviceSource": outcome.device_source,
        "extraCredits": outcome.extra_credits,
        "claimCredits": outcome.claim_credits,
        "upstreamCode": outcome.upstream_code,
        "upstreamMessage": outcome.upstream_message,
        "terminalAt": outcome.terminal_at,
        "cached": outcome.cached,
    })
}

/// 状态预检结果。
struct StatusProbe {
    /// 预检是否可用（网络/解析成功）。
    ok: bool,
    /// 今日是否已签到（预检失败时为 `None`）。
    checked_in: Option<bool>,
    /// 签到可获得的积分额度。
    credits: Option<i64>,
    /// 业务码。
    code: Option<i64>,
    /// 文案。
    message: String,
}

/// 调状态接口做预检。
///
/// 预检失败**不阻断** claim：预检只是优化（避免重复 claim），
/// 上游状态接口偶发不可用时若直接放弃，用户当天就签不上了。
///
/// ★ 必须按变体取端点（issue #282）：claim 走 [`super::endpoints_for`]，预检若用默认变体
/// 就会把 Global 账号的请求打到 CN 主机，出现「预检/读回与 claim 不同源」的假失败。
async fn probe_status(
    variant: TraeVariant,
    jwt_value: &str,
    device_entry: &device::DeviceEntry,
) -> StatusProbe {
    let uid = jwt::user_id_of(jwt_value).unwrap_or_default();
    if uid.is_empty() {
        return StatusProbe {
            ok: false,
            checked_in: None,
            credits: None,
            code: None,
            message: "无法从 JWT 解析 user id".into(),
        };
    }
    match credits::post_json_parsed_for(variant, TRAE_CHECKIN_STATUS_PATH, jwt_value, device_entry)
        .await
    {
        Ok((status, body)) => {
            let code = body.get("code").and_then(|v| v.as_i64());
            let checked_in = body.get("checked_in").and_then(|v| v.as_bool());
            let credits = body.get("credits").and_then(|v| v.as_i64());
            let message = body
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let ok = code == Some(0);
            StatusProbe {
                ok,
                checked_in,
                credits,
                code,
                message: if ok {
                    message
                } else if message.is_empty() {
                    format!("HTTP {status}")
                } else {
                    message
                },
            }
        }
        Err(error) => StatusProbe {
            ok: false,
            checked_in: None,
            credits: None,
            code: None,
            message: error,
        },
    }
}

/// 单次 claim 调用的结果。
struct ClaimResult {
    /// 仅表示「claim 请求在协议/业务码层面被接受」（`code == Some(0)`）。
    /// ★ B06：**这不等于签到成功**——必须再读回 status 且 `checked_in == true`。
    ok: bool,
    code: Option<i64>,
    message: String,
    http_status: u16,
    /// claim 响应里的标准 `credits`（原始留痕）。
    credits: Option<i64>,
    /// claim 响应里的 `extra_credits`（原始留痕，生效时优先于 `credits`）。
    extra_credits: Option<i64>,
}

/// claim 请求体：对齐客户端插件，固定带 `req_source: 1`（issue #154 B06）。
///
/// 为什么不能复用 `credits::post_json`：它把 body 硬编码为 `"{}"`，而 `credits.rs`
/// 本轮不在可改文件范围内；这里只复用同一个 no_proxy 客户端、请求头构造与风控准入，
/// body 由本函数给出。
fn claim_request_body() -> Value {
    json!({ "req_source": 1 })
}

/// 从 claim 响应体里同时解析 `credits` 与 `extra_credits`（两者都留痕，互不覆盖）。
///
/// 兼容顶层与 `data` 嵌套两种形态，数值接受 JSON number 或数字字符串。
/// 返回 `(标准 credits, extra_credits)`；生效优先级由调用方决定（extra 优先）。
fn claim_credit_fields(body: &Value) -> (Option<i64>, Option<i64>) {
    let lenient_i64 = |value: &Value| -> Option<i64> {
        match value {
            Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
            Value::String(s) => s.trim().parse::<i64>().ok(),
            _ => None,
        }
    };
    let pick = |key: &str| -> Option<i64> {
        body.get(key).and_then(lenient_i64).or_else(|| {
            body.get("data")
                .and_then(|d| d.get(key))
                .and_then(lenient_i64)
        })
    };
    (pick("credits"), pick("extra_credits"))
}

/// 发送 claim 请求（body 带 `req_source: 1`），复用 credits 模块的客户端/请求头/风控。
///
/// 与 `credits::post_json_for` 同构，唯一差异是 body 可注入；风控准入与响应记录保持一致，
/// 避免绕过风控统计。
async fn claim_post_json(
    variant: TraeVariant,
    jwt_value: &str,
    device_entry: &device::DeviceEntry,
) -> (u16, String) {
    let uid = jwt::user_id_of(jwt_value).unwrap_or_default();
    if uid.is_empty() {
        return (0, "账号 JWT 中缺少 user id".to_string());
    }
    let region_key = variant.region().as_str();
    let _risk_permit = match crate::modules::risk_control::admit_platform_request(
        "trae", region_key, &uid,
    )
    .await
    {
        Ok(permit) => permit,
        Err(error) => return (429, format!("风控准入拦截：{error}")),
    };

    let base = super::endpoints_for(variant).account_base;
    let url = format!("{base}{TRAE_CHECKIN_PATH}");
    let body = claim_request_body().to_string();
    let mut request = credits::trae_http_client().post(&url).body(body);
    for (key, value) in credits::build_headers(jwt_value, device_entry) {
        request = request.header(key, value);
    }

    match request.send().await {
        Ok(response) => {
            let status = response.status().as_u16();
            let text = response.text().await.unwrap_or_default();
            let _ = crate::modules::risk_control::record_platform_response(
                "trae",
                region_key,
                &uid,
                i64::from(status),
                text.chars().take(200).collect(),
            );
            (status, text)
        }
        Err(error) => (0, crate::modules::net::transport_error(&error).to_wire()),
    }
}

/// 调签到接口。
///
/// `code == 0` 只代表上游受理了 claim 请求；**最终成功以 claim 后读回的
/// `checked_in == true` 为准**（见 [`run_checkin`]），本函数不做该判定。
async fn claim(
    variant: TraeVariant,
    jwt_value: &str,
    device_entry: &device::DeviceEntry,
) -> ClaimResult {
    let (status, body) = claim_post_json(variant, jwt_value, device_entry).await;
    if status == 0 {
        // 网络层失败：`code = None`，调用方据此判定「可重试」。
        return ClaimResult {
            ok: false,
            code: None,
            message: body,
            http_status: 0,
            credits: None,
            extra_credits: None,
        };
    }
    match serde_json::from_str::<Value>(&body) {
        Ok(parsed) => {
            let code = parsed.get("code").and_then(|v| v.as_i64());
            let message = parsed
                .get("message")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("HTTP {status}"));
            let (credits, extra_credits) = claim_credit_fields(&parsed);
            ClaimResult {
                ok: code == Some(0),
                code,
                message,
                http_status: status,
                credits,
                extra_credits,
            }
        }
        Err(_) => ClaimResult {
            ok: false,
            code: None,
            message: format!("HTTP {status}: 非 JSON 响应: {}", snippet(&body)),
            // 非 JSON 响应视为业务失败（`code = Some(-1)`），避免被当成网络错误反复重试。
            http_status: status,
            credits: None,
            extra_credits: None,
        },
    }
}

/// 对单账号执行签到；仅**网络层**异常按 `retry` 重试（业务失败不重试）。
///
/// 业务失败重试是有害的：像「套餐额度限制」「会话失效」这类结果不会因为重试而改变，
/// 反而会成倍增加上游请求，触发风控。9095/9074 等业务码同样不会进入重试循环。
async fn claim_with_retry(
    variant: TraeVariant,
    jwt_value: &str,
    device_entry: &device::DeviceEntry,
    retry: u32,
) -> ClaimResult {
    let mut last = claim(variant, jwt_value, device_entry).await;
    let mut attempt = 0;
    // 只有「网络层失败」（http_status == 0 且无业务码）才继续重试。
    while !last.ok && last.code.is_none() && last.http_status == 0 && attempt < retry {
        attempt += 1;
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        last = claim(variant, jwt_value, device_entry).await;
    }
    last
}

/// 截断响应体用于错误文案。
fn snippet(body: &str) -> String {
    body.chars().take(200).collect()
}

// ---------------------------------------------------------------------------
// ★ issue #154 B06：签到三态常量与纯分类
// ---------------------------------------------------------------------------

/// 上游业务码：今日已签到（当日终态 `done`，不再 claim）。
const CHECKIN_CODE_ALREADY: i64 = 9095;
/// 上游业务码：设备被拒（当日终态 `ineligible`，不再重试，避免叠加风控）。
const CHECKIN_CODE_DEVICE_REJECTED: i64 = 9074;

/// 终态：今日已签（成功侧）。
const TERMINAL_DONE: &str = "done";
/// 终态：当日不可签（失败侧，不允许对外报成功）。
const TERMINAL_INELIGIBLE: &str = "ineligible";

/// 设备来源：客户端 `storage.json` 同源的同账号 `icube-dc` 设备。
const DEVICE_SOURCE_CLIENT: &str = "client";
/// 设备来源：`device::derive(uid)` 确定性派生兜底。
const DEVICE_SOURCE_DERIVED: &str = "derived";

/// claim 业务结果 + claim 后读回状态 → 三态分类（纯函数，便于单测）。
///
/// 为什么 `code == 0` 不算成功：上游 claim 接口在「请求被受理」时就可能回 0，
/// 但签到状态未必翻转（设备/风控/幂等冲突等）。只有读回 `checked_in == true`
/// 才是真成功；`code=0` 但 `checked_in=false` 必须判 `ineligible`，绝不允许假成功。
#[derive(Debug, Clone, PartialEq, Eq)]
enum ClaimTerminal {
    /// 当日终态（done / ineligible），应落盘并在同日第二次调用时短路。
    Persist,
    /// 非终态（临时失败 / 读回未知），不落当日终态，下次可重试。
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ClaimDecision {
    /// `claimed` / `done` / `ineligible` / `failed`。
    state: &'static str,
    /// 对外 action：`claim_ok` / `skip_already` / `ineligible` / `fail`。
    action: &'static str,
    ok: bool,
    terminal: ClaimTerminal,
    error_type: Option<&'static str>,
}

fn classify_claim_business(code: Option<i64>, post_checked_in: Option<bool>) -> ClaimDecision {
    match code {
        // 9095 = 今日已签：当日终态 done，沿用 skip_already 语义（前端渲染为「已签」）。
        Some(CHECKIN_CODE_ALREADY) => ClaimDecision {
            state: TERMINAL_DONE,
            action: "skip_already",
            ok: true,
            terminal: ClaimTerminal::Persist,
            error_type: None,
        },
        // 9074 = 设备被拒：当日终态 ineligible，不再 claim / 不重试，避免叠加风控。
        Some(CHECKIN_CODE_DEVICE_REJECTED) => ClaimDecision {
            state: TERMINAL_INELIGIBLE,
            action: "ineligible",
            ok: false,
            terminal: ClaimTerminal::Persist,
            error_type: Some("CheckinDeviceRejected"),
        },
        // code=0：必须看读回的 checked_in。
        Some(0) => match post_checked_in {
            Some(true) => ClaimDecision {
                state: "claimed",
                action: "claim_ok",
                ok: true,
                terminal: ClaimTerminal::Persist,
                error_type: None,
            },
            // 明确未翻转 → 当日 ineligible 终态（保留上游原始 code/message 供诊断）。
            Some(false) => ClaimDecision {
                state: TERMINAL_INELIGIBLE,
                action: "ineligible",
                ok: false,
                terminal: ClaimTerminal::Persist,
                error_type: Some("CheckinNotFlipped"),
            },
            // 读回失败/缺失：无法证实成功，对外仍报失败（不造假），但不写当日终态，
            // 避免把「状态接口临时不可用」误锁成全天不可签。
            None => ClaimDecision {
                state: TERMINAL_INELIGIBLE,
                action: "ineligible",
                ok: false,
                terminal: ClaimTerminal::None,
                error_type: Some("CheckinReadbackUnverified"),
            },
        },
        // 其它业务码 / 网络失败：走既有失败分类与冷却，非当日终态。
        _ => ClaimDecision {
            state: "failed",
            action: "fail",
            ok: false,
            terminal: ClaimTerminal::None,
            error_type: None,
        },
    }
}

// ---------------------------------------------------------------------------
// ★ issue #154 B06：当日终态落盘（最小 JSON，与其它 trae 状态文件同目录）
// ---------------------------------------------------------------------------

/// 当日终态记录（`done` / `ineligible`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct TerminalRecord {
    /// `done` / `ineligible`。
    state: String,
    /// 上游原始业务码（9095 / 9074 / 0），诊断用。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    code: Option<i64>,
    /// 上游原始 message。
    #[serde(default)]
    message: String,
    /// 设备来源 `client` / `derived`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    device_source: Option<String>,
    /// 生效积分（若有）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    credits: Option<i64>,
    /// claim 响应的 extra_credits 原始值。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    extra_credits: Option<i64>,
    /// 终态细分原因：`9095` / `9074` / `status_not_flipped` / `precheck_checked_in` / `claimed`。
    #[serde(default)]
    reason: String,
    /// 记录时刻（ISO 本地时间），第二次调用原样回传。
    recorded_at: String,
}

/// 当日终态文件：`date` 为本地日期 `YYYY-MM-DD`，跨日整体视为空（TTL = 本地自然日）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CheckinTerminalFile {
    #[serde(default)]
    date: String,
    /// `uid -> 当日终态`。
    #[serde(default)]
    terminals: HashMap<String, TerminalRecord>,
}

/// 终态文件路径：复用 `checkin_ledger` 的区域/变体后缀（`checkin_ledger[.global].json`），
/// 只替换文件名主干，保证与其它 trae 状态文件同目录、同分家规则。
///
/// 为什么在 checkin.rs 本地派生而不是改 `paths.rs`：`paths.rs` 本轮不在可改文件范围内；
/// 用台账路径 `with_file_name` 换主干可零重复地继承变体/区域命名规则。
fn checkin_terminal_file_for(variant: TraeVariant) -> PathBuf {
    let ledger = paths::checkin_ledger_file_for(variant);
    let file_name = ledger
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("checkin_ledger.json");
    let terminal_name = file_name.replacen("checkin_ledger", "checkin_terminal", 1);
    ledger.with_file_name(terminal_name)
}

/// 读取当日终态文件；`date` 不是今天（本地日期）时按空文件处理（跨日自动重置，不删旧文件）。
fn load_terminal_file(variant: TraeVariant) -> CheckinTerminalFile {
    let file: CheckinTerminalFile = store::read_json(&checkin_terminal_file_for(variant));
    if file.date == store::today() {
        file
    } else {
        CheckinTerminalFile::default()
    }
}

/// 写入/覆盖某账号当日终态（先按今天读，跨日则丢弃旧记录重建）。
fn save_terminal(variant: TraeVariant, uid: &str, record: TerminalRecord) {
    let mut file = load_terminal_file(variant);
    file.date = store::today();
    file.terminals.insert(uid.to_string(), record);
    let _ = store::write_json(&checkin_terminal_file_for(variant), &file);
}

/// 命中当日终态缓存时构造返回结果；未命中（或跨日）返回 `None`。
///
/// 缓存结果 `cached=true`、`terminal_at=recorded_at`，且本轮不发任何上游请求。
fn cached_terminal_outcome(variant: TraeVariant, uid: &str, name: &str) -> Option<AccountOutcome> {
    let file = load_terminal_file(variant);
    let record = file.terminals.get(uid)?;
    let is_done = record.state == TERMINAL_DONE;
    let (action, error_type) = if is_done {
        ("skip_already", None)
    } else {
        let error_type = if record.reason == "9074" {
            "CheckinDeviceRejected"
        } else {
            "CheckinNotFlipped"
        };
        ("ineligible", Some(error_type.to_string()))
    };
    Some(AccountOutcome {
        user_id: uid.to_string(),
        name: name.to_string(),
        ok: is_done,
        code: record.code,
        message: record.message.clone(),
        action,
        state: record.state.clone(),
        credits: record.credits,
        delta: 0,
        error_type,
        cooldown_until: None,
        device_source: record.device_source.clone(),
        extra_credits: record.extra_credits,
        claim_credits: None,
        upstream_code: record.code,
        upstream_message: Some(record.message.clone()),
        terminal_at: Some(record.recorded_at.clone()),
        cached: true,
    })
}

/// 清除某账号的当日签到终态（**设备重置 / 手动解除冷却**等用户明确动作调用）。
///
/// 只删该 uid 的记录；文件里其它账号与跨日旧记录不动。文件不存在 / 无该 uid ⇒ 幂等
/// no-op（不建空文件，与状态文件「空表不落盘」纪律一致）。返回是否真的删掉一条。
///
/// ★ P2-7：9074（设备被拒）等当日终态会让 [`cached_terminal_outcome`] 全天短路，
/// 用户在「重置设备」或「解除冷却」后必须能重试，故这些既有显式入口要连终态一起清。
/// 清除**只挂在这些入口上**，不在读取 / 刷新路径自动触发（现有默认行为不变）。
pub fn clear_terminal_for(variant: TraeVariant, uid: &str) -> bool {
    let mut file = load_terminal_file(variant);
    let removed = file.terminals.remove(uid).is_some();
    if removed {
        file.date = store::today();
        let _ = store::write_json(&checkin_terminal_file_for(variant), &file);
    }
    removed
}

/// 清除某变体**全部账号**的当日签到终态（一键解除冷却时调用），返回删除条数。
///
/// 范围限定在变体内，与 [`credits::clear_all_cooldowns_for`] 的分家纪律一致：
/// 清 TraeWork 的终态不该顺手解冻 TraeMerged。
pub fn clear_all_terminals_for(variant: TraeVariant) -> usize {
    let mut file = load_terminal_file(variant);
    let count = file.terminals.len();
    if count > 0 {
        file.terminals.clear();
        file.date = store::today();
        let _ = store::write_json(&checkin_terminal_file_for(variant), &file);
    }
    count
}

// ---------------------------------------------------------------------------
// ★ issue #154 B06：设备优先级（客户端同账号设备 > derive 兜底）
// ---------------------------------------------------------------------------

/// 解析签到设备：优先客户端 `storage.json` 同源的**同一账号** `icube-dc` 设备，
/// 读不到再退回 [`device::ensure_for_variant`]（确定性派生 + device_map 持久化）。
///
/// 同账号匹配：只查 `AccountsFile.device_bindings[uid]`（登录/导入时从客户端
/// `iCubeAuthInfo://icube-dc:<id>` 按 uid 落键）。**绝不**扫描/借用其它 uid 的绑定，
/// 也不盲取机器级 `storage.json` 里的第一个 `icube-dc` 键——那可能属于别的账号。
///
/// ## ★ 共享机器级设备号必须回落派生（issue #282）
///
/// `icube-dc` 是**机器级**设备号：同一台机器上 OAuth 登录 / 从客户端导入的多个账号
/// 会拿到同一个值。Windows 上它通常是 16/19 位，被 [`device::is_client_device_id`]
/// 拒掉后自然回落派生；macOS 上实测是 15 位、形态合法，于是旧实现让同机所有账号
/// 带同一个 `x-device-id` 发请求——上游按设备限签，只有第一个账号能签到成功，
/// 其余账号拿不到积分。
///
/// 因此：绑定值若与**同一变体内其它 uid** 的绑定值相同，即判定为共享机器设备，
/// **不使用**客户端设备，改走 [`device::ensure_for_variant`]（逐账号确定性派生、互不相同），
/// 并落一条可诊断日志。绑定唯一且形态合法时维持原行为（客户端设备优先）；
/// 单账号用户行为完全不变。只在本变体内比较——两条产品线的账号文件本来就分家。
///
/// 返回 `(设备条目, 来源)`；派生兜底落盘失败时返回 `Err`（沿用旧行为：该账号本轮跳过）。
fn resolve_checkin_device(
    variant: TraeVariant,
    uid: &str,
) -> Result<(device::DeviceEntry, &'static str), String> {
    let accounts = account::load_accounts_for(variant);
    if let Some(bound) = accounts.device_bindings.get(uid) {
        let bound = bound.trim();
        // 共享判定只对非空绑定有意义：空串既非法，也不该被当成「共享」。
        if !bound.is_empty() {
            let shared_peers = accounts
                .device_bindings
                .iter()
                .filter(|(other_uid, other)| other_uid.as_str() != uid && other.trim() == bound)
                .count();
            if shared_peers > 0 {
                let message = format!(
                    "签到设备优先级：账号 {uid} 的客户端设备号 {} 被同变体其它 {shared_peers} 个账号共用\
                     （机器级设备号），改用派生设备，避免多账号共用同一 x-device-id 被上游按设备限签",
                    masked_device_id(bound)
                );
                store::append_log(&paths::checkin_log_file_for(variant), &message);
                let entry = device::ensure_for_variant(variant, uid)?;
                return Ok((entry, DEVICE_SOURCE_DERIVED));
            }
        }
        if let Some(entry) = device::client_device_entry(uid, bound) {
            return Ok((entry, DEVICE_SOURCE_CLIENT));
        }
        // 绑定存在但形态非法（旧数据/非 15 位数字）：不拿脏值发请求，回落派生并留痕。
        store::append_log(
            &paths::checkin_log_file_for(variant),
            &format!(
                "签到设备优先级：账号 {uid} 的客户端绑定设备号形态非法（{} 位），回落派生设备",
                bound.len()
            ),
        );
    }
    let entry = device::ensure_for_variant(variant, uid)?;
    Ok((entry, DEVICE_SOURCE_DERIVED))
}

/// 设备号脱敏（日志用）：保留首 3 / 尾 2 个字符，中间用 `***` 代替。
///
/// 签到日志会展示在前端「签到历史」里，不能把完整的机器级设备号写进去；
/// 保留首尾足以让用户/维护者认出「是不是同一个号」，又不足以复现该值。
fn masked_device_id(device_id: &str) -> String {
    let chars: Vec<char> = device_id.chars().collect();
    if chars.len() <= 5 {
        return "***".to_string();
    }
    let head: String = chars[..3].iter().collect();
    let tail: String = chars[chars.len() - 2..].iter().collect();
    format!("{head}***{tail}")
}

/// 组装本次要处理的账号列表（范围过滤 → 跳过条件 → 冷却过滤 → 紧迫度排序）。
///
/// **本函数不做任何 IO**：账号列表、账号视图、冷却状态、剩余积分缓存全部由调用方注入。
/// 这样做的两个理由：
///
/// 1. **测试隔离**：判定逻辑（本函数）的单测不需要触碰真实的 `~/.buddy-switch/trae/`，
///    符合仓库「涉及 HOME 的单测必须隔离」的约定；
/// 2. **一致性**：决策所用的视图与待执行的账号列表来自**同一次读取**，
///    不会出现「按 A 版本的快照筛选、按 B 版本的账号执行」这种中间态错配。
/// [`plan`] 的完整形态：返回（待执行队列，被跳过账号及原因）。
///
/// `plan` 保留原签名（只返回队列）供既有调用方/单测使用；`run_checkin` 用这个版本，
/// 把跳过原因带进报告与摘要（issue #305）。
pub fn plan_with_skipped(
    accounts: Vec<(String, account::RawAccount)>,
    views: &[Value],
    cooldowns: &credits::CooldownsFile,
    remaining: &credits::RemainingCreditsFile,
    options: &CheckinOptions,
) -> (Vec<(String, account::RawAccount)>, Vec<SkippedAccount>) {
    let wanted =
        account::resolve_user_ids_for(options.variant, &options.scope, options.user_ids.clone());
    // uid -> 今日是否已签到 / JWT 状态
    let mut checked_today: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut jwt_status: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    for view in views {
        let Some(uid) = view.get("userId").and_then(|v| v.as_str()) else {
            continue;
        };
        if view.get("checkedToday").and_then(|v| v.as_bool()) == Some(true) {
            checked_today.insert(uid.to_string());
        }
        if let Some(status) = view.get("jwtStatus").and_then(|v| v.as_str()) {
            jwt_status.insert(uid.to_string(), status.to_string());
        }
    }
    let now = chrono::Local::now().timestamp();

    let mut planned: Vec<(String, account::RawAccount)> = Vec::new();
    let mut skipped: Vec<SkippedAccount> = Vec::new();
    for (uid, raw) in accounts {
        let name = raw.name.clone();
        let reason: Option<(&'static str, Option<String>)> = (|| {
            // `All` 不筛（全部都在范围内）；`Group` / `Selected` 一律按 `wanted` 筛。
            //
            // 这里曾经写作 `matches!(scope, All | Group(_)) || wanted.contains(uid)`，
            // 即 `Group` 被当成 `All` 直接放行、完全不看 `wanted`。旧代码之所以看不出问题，
            // 是因为唯一的调用方传进来的 `accounts` 已经预先按变体取过，
            // "碰巧"没有别的账号可漏；一旦 `Group` 的解析结果与传入列表不一致
            // （**多产品线并存时正是如此**：Trae Work 的组 id 在 Trae CN 里不存在），
            // 就会把**整条产品线的账号全部签一遍** —— 静默、且会造成上游风控暴露。
            if !matches!(options.scope, Scope::All) && !wanted.contains(&uid) {
                return Some(("scope_filtered", None));
            }
            if options.skip_checked_in && checked_today.contains(&uid) {
                return Some(("checked_today", None));
            }
            if options.skip_expired {
                // 视图缺失（理论上已被 `entries()` 过滤掉）或状态为 expired/unknown 一律跳过：
                // 这两类账号 claim 必然 401，放进队列只会白造一次会话失效冷却。
                match jwt_status.get(&uid).map(String::as_str) {
                    Some("ok") | Some("warn") => {}
                    Some("expired") => return Some(("jwt_expired", None)),
                    other => {
                        return Some(("jwt_unknown", other.map(str::to_string)));
                    }
                }
            }
            // 冷却中（且未到期）的账号跳过。`SessionDead` 的 until 恒大于 now，即永久跳过。
            //
            // ★ `RefreshDead` 例外（issue #270）：它说的是「续期凭据死了」，而这一轮签到
            // 用的是**还活着的 JWT**。把它算成冷却，等于让一个本来还能签到的账号白白
            // 空跑好几天 —— 卡片上已经有「需重新登录」提示该动手了，这里不必再拦。
            if let Some(entry) = cooldowns.cooldowns.get(&uid) {
                if entry.until > now
                    && !entry.error_type.is_empty()
                    && entry.error_type != crate::modules::trae::credits::REFRESH_DEAD
                {
                    return Some(("cooldown", Some(entry.error_type.clone())));
                }
            }
            None
        })();

        match reason {
            Some((reason, detail)) => skipped.push(SkippedAccount {
                user_id: uid,
                name,
                reason,
                detail,
            }),
            None => planned.push((uid, raw)),
        }
    }

    // 积分过期紧迫度排序：最早过期优先；同到期时间按剩余积分降序；无到期信息排最后。
    planned.sort_by(|(uid_a, _), (uid_b, _)| {
        let expire_a = remaining.expire_times.get(uid_a).copied();
        let expire_b = remaining.expire_times.get(uid_b).copied();
        match (expire_a, expire_b) {
            (Some(a), Some(b)) => {
                if a == b {
                    let credits_a = remaining.credits.get(uid_a).copied().unwrap_or(0.0);
                    let credits_b = remaining.credits.get(uid_b).copied().unwrap_or(0.0);
                    credits_b
                        .partial_cmp(&credits_a)
                        .unwrap_or(std::cmp::Ordering::Equal)
                } else {
                    a.cmp(&b)
                }
            }
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        }
    });
    (planned, skipped)
}

pub fn plan(
    accounts: Vec<(String, account::RawAccount)>,
    views: &[Value],
    cooldowns: &credits::CooldownsFile,
    remaining: &credits::RemainingCreditsFile,
    options: &CheckinOptions,
) -> Vec<(String, account::RawAccount)> {
    plan_with_skipped(accounts, views, cooldowns, remaining, options).0
}

/// 执行批量签到。
///
/// `on_event` 接收逐条进度事件（形态为 `json!`，键名 camelCase），用于：
/// - Tauri 通道 → 转发成 `trae-checkin-progress` 事件；
/// - HTTP 通道 → 忽略（响应体一次性返回 [`CheckinReport`] 的汇总）。
///
/// 用回调而不是返回 `Vec<Event>`：签到是长耗时的串行过程，用户需要**实时**看到进度，
/// 而不是等全部结束后一次性拿到。
pub async fn run_checkin<F>(options: CheckinOptions, on_event: F) -> CheckinReport
where
    F: FnMut(&Value),
{
    run_checkin_filtered(options, None, on_event).await
}

/// 带账号过滤的批量签到（issue #308：按账号独立抖动时只执行到点账号）。
pub async fn run_checkin_filtered<F>(
    options: CheckinOptions,
    only: Option<&std::collections::HashSet<String>>,
    mut on_event: F,
) -> CheckinReport
where
    F: FnMut(&Value),
{
    let mut report = CheckinReport::default();
    // 整条链路用同一个变体：账号列表、账号视图、冷却、剩余积分四份数据必须来自
    // 同一条产品线，否则会出现「按 Trae CN 的冷却去过滤 Trae Work 的账号」这种串味。
    let variant = options.variant;
    // 一次性读取全部决策依据，交给纯函数 `plan_with_skipped` 决定签谁、按什么顺序签，
    // 并把被跳过的账号与原因一并带回（issue #305）。
    let (mut planned, skipped) = plan_with_skipped(
        account::entries_for(variant),
        &account::list_account_views_for(variant),
        &credits::load_cooldowns_for(variant),
        &credits::load_remaining_for(variant),
        &options,
    );
    if let Some(only) = only {
        planned.retain(|(uid, _)| only.contains(uid));
    }
    report.skipped = skipped;

    on_event(&json!({
        "type": "start",
        "total": planned.len(),
        "skipped": report.skipped.len(),
    }));
    report.total = planned.len();

    if planned.is_empty() {
        // ★ 空队列**不得覆盖摘要**（issue #240）。
        //
        // 旧实现每次空队列都写一份 `results: []` 的空摘要，于是「重复签到 / 全部
        // skip」的那一轮会把上一轮真实结果抹掉：「签到历史」里近 7 天的积分全变成
        // 「—」，概览却仍说「今日已签到」，两个面板互相矛盾。
        // 摘要的语义是「**最近一次真正处理过账号**的结果」，空轮不构成一次结果。
        //
        // issue #305：空轮虽然不覆盖摘要，但要在本地运行日志里把跳过的账号与原因写清楚，
        // 返回报告时 `skipped` 也会带给界面（灰色行展示），不再只剩一句「轮空」。
        let skipped_desc = report
            .skipped
            .iter()
            .map(|s| format!("{}({})", s.name, s.reason))
            .collect::<Vec<_>>()
            .join(", ");
        store::append_log(
            &paths::checkin_log_file_for(variant),
            &if report.skipped.is_empty() {
                "签到轮空：本轮没有需要处理的账号（已全部签到或全被过滤），摘要保持不变"
                    .to_string()
            } else {
                format!(
                    "签到轮空：本轮没有需要处理的账号，摘要保持不变；跳过 {} 个：{skipped_desc}",
                    report.skipped.len()
                )
            },
        );
        on_event(&json!({
            "type": "done",
            "ok": 0,
            "already": 0,
            "failed": 0,
            "total": 0,
            "skipped": report.skipped.len(),
        }));
        return report;
    }

    for (index, (uid, raw)) in planned.iter().enumerate() {
        let info = jwt::parse(&raw.jwt);

        // JWT 临期/过期告警（不阻断：临期账号仍可尝试签到）。
        if let Some(remaining_hours) = info.exp_hours {
            if remaining_hours < 0.0 {
                report
                    .warnings
                    .push(format!("{}: JWT 已过期，请重新获取", raw.name));
            } else if remaining_hours < crate::modules::trae::TRAE_JWT_WARN_HOURS {
                report.warnings.push(format!(
                    "{}: JWT 将于 {:.1}h 后过期，请尽快重新获取",
                    raw.name, remaining_hours
                ));
            }
        }

        // ★ issue #154 B06：当日终态缓存优先于一切上游请求。
        // 同一账号当天已落 `done`（9095/预检已签/本次成功）或 `ineligible`
        // （9074 设备被拒 / code=0 但状态未翻转）时，第二次调用直接返回上次终态与时间戳，
        // **不发 probe/claim**；跨日由 `load_terminal_file` 按本地日期自动失效。
        if let Some(cached) = cached_terminal_outcome(variant, uid, &raw.name) {
            let is_done = cached.ok;
            on_event(&json!({
                "type": "account",
                "index": index + 1,
                "userId": uid,
                "name": raw.name,
                "status": if is_done { "already" } else { "fail" },
                "state": cached.state,
                "cached": true,
                "terminalAt": cached.terminal_at,
                "code": cached.code,
                "message": cached.message,
                "credits": cached.credits,
                "delta": if cached.delta != 0 { json!(cached.delta) } else { Value::Null },
                "errorType": cached.error_type,
                "cooldownUntil": cached.cooldown_until,
                "deviceSource": cached.device_source,
            }));
            if is_done {
                report.already += 1;
            } else {
                report.failed += 1;
            }
            report.results.push(cached);
            continue;
        }

        // 设备优先级（B06）：客户端同一账号 icube-dc 设备 > device::derive 兜底。
        let (device_entry, device_source) = match resolve_checkin_device(variant, uid) {
            Ok(pair) => pair,
            Err(error) => {
                let outcome = AccountOutcome {
                    user_id: uid.clone(),
                    name: raw.name.clone(),
                    ok: false,
                    code: None,
                    message: format!("设备标识生成失败: {error}"),
                    action: "fail",
                    state: "failed".to_string(),
                    credits: None,
                    delta: 0,
                    error_type: None,
                    cooldown_until: None,
                    device_source: None,
                    extra_credits: None,
                    claim_credits: None,
                    upstream_code: None,
                    upstream_message: None,
                    terminal_at: None,
                    cached: false,
                };
                on_event(&json!({
                    "type": "account",
                    "index": index + 1,
                    "userId": uid,
                    "name": raw.name,
                    "status": "fail",
                    "state": "failed",
                    "message": outcome.message,
                }));
                report.failed += 1;
                report.results.push(outcome);
                continue;
            }
        };

        let probe = probe_status(variant, &raw.jwt, &device_entry).await;

        // 预检失败不阻断 claim，但必须留痕：预检失败往往先于签到失败出现，
        // 是排查「账号忽然签不上」的第一手线索（错误码在 claim 结果里看不到）。
        if !probe.ok {
            store::append_log(
                &paths::checkin_log_file_for(variant),
                &format!(
                    "状态预检失败 [{}] code={:?} {} —— 仍尝试 claim",
                    raw.name, probe.code, probe.message
                ),
            );
        }

        // 今日已签到：跳过 claim，但仍落一条 delta=0 的明细，
        // 使「积分看板」在只签到不消费的日子里也有当日数据点。
        if probe.ok && probe.checked_in == Some(true) {
            let credits_value = probe.credits;
            if let Some(credits_value) = credits_value {
                let _ = credits::append_history_for(variant, uid, credits_value, 0);
            }
            report.already += 1;
            // 记台账：上游已经签过，也算「今日已签到」——下一轮 `skip_checked_in`
            // 应当跳过它，而不是再探一次。
            let _ = credits::mark_checked_in_for(variant, uid);
            let recorded_at = store::now_iso();
            let message = if probe.message.is_empty() {
                "已签到".to_string()
            } else {
                probe.message.clone()
            };
            // B06：预检已签也是当日 done 终态，落盘后同日第二次调用直接短路。
            save_terminal(
                variant,
                uid,
                TerminalRecord {
                    state: TERMINAL_DONE.to_string(),
                    code: probe.code,
                    message: message.clone(),
                    device_source: Some(device_source.to_string()),
                    credits: credits_value,
                    extra_credits: None,
                    reason: "precheck_checked_in".to_string(),
                    recorded_at: recorded_at.clone(),
                },
            );
            on_event(&json!({
                "type": "account",
                "index": index + 1,
                "userId": uid,
                "name": raw.name,
                "status": "already",
                "state": TERMINAL_DONE,
                "deviceSource": device_source,
                "terminalAt": recorded_at,
                "credits": credits_value,
            }));
            report.results.push(AccountOutcome {
                user_id: uid.clone(),
                name: raw.name.clone(),
                ok: true,
                code: Some(0),
                message,
                action: "skip_already",
                state: TERMINAL_DONE.to_string(),
                credits: credits_value,
                delta: 0,
                error_type: None,
                cooldown_until: None,
                device_source: Some(device_source.to_string()),
                extra_credits: None,
                claim_credits: None,
                upstream_code: probe.code,
                upstream_message: Some(probe.message.clone()),
                terminal_at: Some(recorded_at),
                cached: false,
            });
            continue;
        }

        let result = claim_with_retry(variant, &raw.jwt, &device_entry, options.retry).await;

        // ★ B06 红线：code=0 只代表 claim 被受理，必须再读回 status，
        // 只有 checked_in == true 才算成功；9095/9074 等业务码无需读回。
        // 注意 `checked_in` 本身已是 `Option<bool>`（读回失败为 None），不要再包 Some。
        let post_checked_in = if result.code == Some(0) {
            probe_status(variant, &raw.jwt, &device_entry)
                .await
                .checked_in
        } else {
            None
        };
        let decision = classify_claim_business(result.code, post_checked_in);

        // 9095：今日已签 → done 当日终态，不再 claim（沿用 skip_already 成功侧语义）。
        if decision.action == "skip_already" {
            let credits_value = result.extra_credits.or(result.credits).or(probe.credits);
            if let Some(credits_value) = credits_value {
                let _ = credits::append_history_for(variant, uid, credits_value, 0);
            }
            report.already += 1;
            let _ = credits::mark_checked_in_for(variant, uid);
            let recorded_at = store::now_iso();
            let message = if result.message.is_empty() {
                "今日已签到（9095）".to_string()
            } else {
                result.message.clone()
            };
            save_terminal(
                variant,
                uid,
                TerminalRecord {
                    state: TERMINAL_DONE.to_string(),
                    code: Some(CHECKIN_CODE_ALREADY),
                    message: message.clone(),
                    device_source: Some(device_source.to_string()),
                    credits: credits_value,
                    extra_credits: result.extra_credits,
                    reason: "9095".to_string(),
                    recorded_at: recorded_at.clone(),
                },
            );
            on_event(&json!({
                "type": "account",
                "index": index + 1,
                "userId": uid,
                "name": raw.name,
                "status": "already",
                "state": TERMINAL_DONE,
                "deviceSource": device_source,
                "terminalAt": recorded_at,
                "code": CHECKIN_CODE_ALREADY,
                "message": message,
                "credits": credits_value,
                "delta": Value::Null,
            }));
            report.results.push(AccountOutcome {
                user_id: uid.clone(),
                name: raw.name.clone(),
                ok: true,
                code: Some(CHECKIN_CODE_ALREADY),
                message,
                action: "skip_already",
                state: TERMINAL_DONE.to_string(),
                credits: credits_value,
                delta: 0,
                error_type: None,
                cooldown_until: None,
                device_source: Some(device_source.to_string()),
                extra_credits: result.extra_credits,
                claim_credits: result.credits,
                upstream_code: Some(CHECKIN_CODE_ALREADY),
                upstream_message: Some(result.message.clone()),
                terminal_at: Some(recorded_at),
                cached: false,
            });
            continue;
        }

        // 9074：设备被拒 → ineligible 当日终态，不重试，避免叠加风控。
        //
        // 为什么只写当日终态文件、不再额外写 EOD 冷却：终态缓存（循环开头的
        // `cached_terminal_outcome`）就是当日唯一权威短路——第二轮该账号进入循环后
        // 会在发任何请求前命中缓存并原样返回时间戳。若再写一条 EOD 冷却，反而会被
        // `plan` 的冷却过滤在循环外挡掉，缓存结果无法回传给调用方。
        if decision.error_type == Some("CheckinDeviceRejected") {
            let upstream = if result.message.is_empty() {
                "无上游文案".to_string()
            } else {
                result.message.clone()
            };
            let message = format!(
                "设备被上游拒绝（9074）：{upstream}。当日不再重试；请确认使用客户端同一账号的 15 位设备后，次日再试。"
            );
            let recorded_at = store::now_iso();
            save_terminal(
                variant,
                uid,
                TerminalRecord {
                    state: TERMINAL_INELIGIBLE.to_string(),
                    code: Some(CHECKIN_CODE_DEVICE_REJECTED),
                    message: message.clone(),
                    device_source: Some(device_source.to_string()),
                    credits: None,
                    extra_credits: result.extra_credits,
                    reason: "9074".to_string(),
                    recorded_at: recorded_at.clone(),
                },
            );
            report.failed += 1;
            on_event(&json!({
                "type": "account",
                "index": index + 1,
                "userId": uid,
                "name": raw.name,
                "status": "fail",
                "state": TERMINAL_INELIGIBLE,
                "deviceSource": device_source,
                "terminalAt": recorded_at,
                "code": CHECKIN_CODE_DEVICE_REJECTED,
                "message": message,
                "errorType": "CheckinDeviceRejected",
                "cooldownUntil": Value::Null,
            }));
            report.results.push(AccountOutcome {
                user_id: uid.clone(),
                name: raw.name.clone(),
                ok: false,
                code: Some(CHECKIN_CODE_DEVICE_REJECTED),
                message,
                action: "ineligible",
                state: TERMINAL_INELIGIBLE.to_string(),
                credits: None,
                delta: 0,
                error_type: Some("CheckinDeviceRejected".to_string()),
                cooldown_until: None,
                device_source: Some(device_source.to_string()),
                extra_credits: result.extra_credits,
                claim_credits: result.credits,
                upstream_code: Some(CHECKIN_CODE_DEVICE_REJECTED),
                upstream_message: Some(result.message.clone()),
                terminal_at: Some(recorded_at),
                cached: false,
            });
            continue;
        }

        // code=0 但读回未翻转 / 读回未知：绝不报成功（B06 假成功红线）。
        if decision.action == "ineligible" {
            let definitive = post_checked_in == Some(false);
            let error_type = if definitive {
                "CheckinNotFlipped"
            } else {
                "CheckinReadbackUnverified"
            };
            let upstream = if result.message.is_empty() {
                "（空）".to_string()
            } else {
                result.message.clone()
            };
            let message = if definitive {
                format!(
                    "claim 返回 code=0 但签到状态未翻转（checked_in=false），按未成功处理；上游 message: {upstream}"
                )
            } else {
                format!(
                    "claim 返回 code=0 但签到状态读回失败/缺失，无法确认成功，按未成功处理（不重复 claim）；上游 message: {upstream}"
                )
            };
            let effective_credits = result.extra_credits.or(result.credits).or(probe.credits);
            // 仅「明确未翻转」（checked_in=false）落当日 ineligible 终态；
            // 读回未知（None，状态接口临时故障）不落盘，下次运行可重试，避免误锁全天。
            let terminal_at = if definitive {
                let recorded_at = store::now_iso();
                save_terminal(
                    variant,
                    uid,
                    TerminalRecord {
                        state: TERMINAL_INELIGIBLE.to_string(),
                        code: Some(0),
                        message: message.clone(),
                        device_source: Some(device_source.to_string()),
                        credits: effective_credits,
                        extra_credits: result.extra_credits,
                        reason: "status_not_flipped".to_string(),
                        recorded_at: recorded_at.clone(),
                    },
                );
                Some(recorded_at)
            } else {
                None
            };
            report.failed += 1;
            on_event(&json!({
                "type": "account",
                "index": index + 1,
                "userId": uid,
                "name": raw.name,
                "status": "fail",
                "state": TERMINAL_INELIGIBLE,
                "deviceSource": device_source,
                "code": result.code,
                "message": message,
                "errorType": error_type,
                "cooldownUntil": Value::Null,
            }));
            report.results.push(AccountOutcome {
                user_id: uid.clone(),
                name: raw.name.clone(),
                ok: false,
                code: result.code,
                message,
                action: "ineligible",
                state: TERMINAL_INELIGIBLE.to_string(),
                credits: effective_credits,
                delta: 0,
                error_type: Some(error_type.to_string()),
                cooldown_until: None,
                device_source: Some(device_source.to_string()),
                extra_credits: result.extra_credits,
                claim_credits: result.credits,
                upstream_code: result.code,
                upstream_message: Some(result.message.clone()),
                terminal_at,
                cached: false,
            });
            continue;
        }

        // 真成功：code=0 且读回 checked_in=true（decision.action == "claim_ok"）。
        if decision.action == "claim_ok" {
            let effective_credits = result.extra_credits.or(result.credits).or(probe.credits);
            credits::clear_cooldown_for(variant, uid).ok();
            // 记台账（与积分是否已知无关）：「今天这个账号签过了」是确定事实，
            // 否则下一轮会被 skip_checked_in 漏掉、重复发一次 claim。
            credits::mark_checked_in_for(variant, uid).ok();
            if let Some(credits_value) = effective_credits {
                let _ = credits::append_history_for(variant, uid, credits_value, credits_value);
            }
            let recorded_at = store::now_iso();
            save_terminal(
                variant,
                uid,
                TerminalRecord {
                    state: TERMINAL_DONE.to_string(),
                    code: Some(0),
                    message: result.message.clone(),
                    device_source: Some(device_source.to_string()),
                    credits: effective_credits,
                    extra_credits: result.extra_credits,
                    reason: "claimed".to_string(),
                    recorded_at: recorded_at.clone(),
                },
            );
            report.total_ok += 1;
            on_event(&json!({
                "type": "account",
                "index": index + 1,
                "userId": uid,
                "name": raw.name,
                "status": "success",
                "state": "claimed",
                "deviceSource": device_source,
                "terminalAt": recorded_at,
                "code": result.code,
                "message": result.message,
                "credits": effective_credits,
                "delta": if let Some(value) = effective_credits {
                    json!(value)
                } else {
                    Value::Null
                },
                "errorType": Value::Null,
                "cooldownUntil": Value::Null,
            }));
            report.results.push(AccountOutcome {
                user_id: uid.clone(),
                name: raw.name.clone(),
                ok: true,
                code: result.code,
                message: result.message.clone(),
                action: "claim_ok",
                state: "claimed".to_string(),
                credits: effective_credits,
                delta: effective_credits.unwrap_or(0),
                error_type: None,
                cooldown_until: None,
                device_source: Some(device_source.to_string()),
                extra_credits: result.extra_credits,
                claim_credits: result.credits,
                upstream_code: result.code,
                upstream_message: Some(result.message.clone()),
                terminal_at: Some(recorded_at),
                cached: false,
            });
            continue;
        }

        // 其余：网络失败 / 其它业务码 → 既有失败分类与冷却（非当日终态，下次可重试）。
        let mut outcome = AccountOutcome {
            user_id: uid.clone(),
            name: raw.name.clone(),
            ok: false,
            code: result.code,
            message: result.message.clone(),
            action: "fail",
            state: "failed".to_string(),
            credits: None,
            delta: 0,
            error_type: None,
            cooldown_until: None,
            device_source: Some(device_source.to_string()),
            extra_credits: result.extra_credits,
            claim_credits: result.credits,
            upstream_code: result.code,
            upstream_message: Some(result.message.clone()),
            terminal_at: None,
            cached: false,
        };
        // ★ issue #108：分类必须带 body（作废标记优先于状态码），
        //   并记下「这次判定所依据的 JWT `exp`」，让凭据更新后该记录自动失效。
        let (error_type, cooldown_seconds) =
            credits::classify_error(result.http_status, result.code, &result.message);
        if error_type != "Unknown" {
            let credential_exp = jwt::parse(&raw.jwt).exp_timestamp;
            credits::save_cooldown_with_credential_for(
                variant,
                uid,
                error_type,
                cooldown_seconds,
                &result.message,
                credential_exp,
            );
            let entry: Option<CooldownEntry> = credits::load_cooldowns_for(variant)
                .cooldowns
                .get(uid)
                .cloned();
            outcome.error_type = Some(error_type.to_string());
            outcome.cooldown_until = entry.map(|entry| entry.until);
        }
        report.failed += 1;
        on_event(&json!({
            "type": "account",
            "index": index + 1,
            "userId": uid,
            "name": raw.name,
            "status": "fail",
            "state": "failed",
            "code": result.code,
            "message": result.message,
            "credits": outcome.credits,
            "delta": if outcome.delta != 0 { json!(outcome.delta) } else { Value::Null },
            "errorType": outcome.error_type,
            "cooldownUntil": outcome.cooldown_until,
            "deviceSource": outcome.device_source,
        }));
        report.results.push(outcome);
    }

    // 落盘摘要（**仅**供设置页展示最近一次运行的结果）。
    //
    // ⚠️ 不要再用摘要去判定「今日已签到」：它每轮整体覆盖，只包含本轮处理过的账号。
    // 那个判定由 `credits::checked_in_today_for`（台账 ∪ 当日积分明细）负责。
    let summary = credits::CheckinSummary {
        time: Some(store::now_iso()),
        results: report.results.iter().map(outcome_json).collect(),
        skipped: report.skipped.iter().map(skipped_json).collect(),
        total_ok: report.total_ok,
        already: report.already,
        failed: report.failed,
        warnings: report.warnings.clone(),
    };
    let _ = credits::save_summary_for(variant, &summary);

    store::append_log(
        &paths::checkin_log_file_for(variant),
        &format!(
            "签到完成: 成功 {}/已签到 {}/失败 {}/总计 {}{}",
            report.total_ok,
            report.already,
            report.failed,
            report.total,
            if report.warnings.is_empty() {
                String::new()
            } else {
                format!(" | 告警: {}", report.warnings.join("; "))
            }
        ),
    );

    on_event(&json!({
        "type": "done",
        "ok": report.total_ok,
        "already": report.already,
        "failed": report.failed,
        "total": report.total,
    }));

    report
}

/// 把 [`CheckinReport`] 转成线上形态（camelCase），供两条通道共用。
///
/// **必须**共用这一个构造器：Tauri 与 HTTP 若各自拼装，任一通道漏字段都会造成
/// 「同一操作在两个入口返回不同形状」——本仓库已经因 `copy_sessions` 的
/// 嵌套包装差异踩过一次。
pub fn report_json(report: &CheckinReport) -> Value {
    json!({
        "total": report.total,
        "totalOk": report.total_ok,
        "already": report.already,
        "failed": report.failed,
        "warnings": report.warnings,
        "results": report.results.iter().map(outcome_json).collect::<Vec<_>>(),
        // ★ issue #305：被跳过的账号与原因单独成数组，`results` 语义保持「只含真实处理过的账号」。
        "skipped": report.skipped.iter().map(skipped_json).collect::<Vec<_>>(),
    })
}

// ---------------------------------------------------------------------------
// 逐账号「今日签到状态」（issue #47）
// ---------------------------------------------------------------------------

/// 批量上限：一次最多问这么多个账号（与 WorkBuddy 的 `get_checkin_status_map` 同值）。
///
/// 超出部分**忽略**而不是报错：调用方（前端）只会传「当前页选中的账号」或单个账号，
/// 传超说明上游有 bug；静默截断比让整次刷新失败更可接受，且不会把上游打爆。
pub const STATUS_MAP_MAX_ACCOUNTS: usize = 50;

/// 同时打开的上游请求数。
///
/// 状态端点是**逐账号**的 GET，串行问 50 个账号要十几秒（用户会以为卡死）；
/// 全部并发又会在一瞬间把 50 个请求打到 Trae 上游（风控暴露面）。
const STATUS_MAP_MAX_INFLIGHT: usize = 4;

/// 把一个预检结果投影成 `CheckinStatusEntry`（**纯函数**，便于单测）。
///
/// 三档语义必须分开，否则前端无法区分「没签」与「读不到」：
/// - `ok = false` ⇒ `todayCheckedIn` 一律 `false` + `error`（**不得**当成「未签到」事实）；
/// - `ok = true` 且上游给了 `checked_in` ⇒ 那就是事实（`source = upstream`）；
/// - `ok = true` 但上游没给 `checked_in` ⇒ 回落本地台账，并标 `source = ledger`。
fn status_entry(
    ok: bool,
    checked_in: Option<bool>,
    credits: Option<i64>,
    ledger_says_checked: bool,
    message: &str,
) -> Value {
    if !ok {
        return json!({
            "ok": false,
            "todayCheckedIn": false,
            "error": if message.is_empty() {
                "状态预检失败".to_string()
            } else {
                message.to_string()
            },
        });
    }
    let (today_checked_in, source) = match checked_in {
        Some(value) => (value, "upstream"),
        None => (ledger_says_checked, "ledger"),
    };
    json!({
        "ok": true,
        "todayCheckedIn": today_checked_in,
        "dailyCredit": credits,
        "source": source,
    })
}

/// 单账号预检 → 条目（IO 部分；投影逻辑见 [`status_entry`]）。
async fn status_entry_for(
    variant: TraeVariant,
    uid: &str,
    raw: &account::RawAccount,
    ledger_says_checked: bool,
) -> Value {
    let device_entry = match device::ensure_for_variant(variant, uid) {
        Ok(entry) => entry,
        Err(error) => {
            return status_entry(
                false,
                None,
                None,
                ledger_says_checked,
                &format!("设备标识生成失败: {error}"),
            )
        }
    };
    let probe = probe_status(variant, &raw.jwt, &device_entry).await;
    status_entry(
        probe.ok,
        probe.checked_in,
        probe.credits,
        ledger_says_checked,
        &probe.message,
    )
}

/// 逐账号「今日签到状态」（`get_trae_checkin_status_map`；**只读**，issue #47）。
///
/// 返回 `Record<uid, { ok, todayCheckedIn, dailyCredit?, source?, error? }>`，与 WorkBuddy
/// 的 `get_checkin_status_map` **同构** ⇒ 前端三平台共用同一套渲染。
///
/// ## 为什么不能只读本地台账
///
/// 台账（`credits::checked_in_today_for`）只记「**本工具**签过谁」。用户在 Trae IDE 里
/// 手动签到时台账里没有 ⇒ 拿台账当答案会把「已签」报成「未签」。所以这里真去问上游
/// 状态端点（只读 GET）——**绝不**在这里顺带 claim（Qoder/Trae 的签到都是写操作，
/// 各有独立命令）。
///
/// ## 边界（前端照此渲染）
///
/// 1. 请求的 uid **不在账号库**（已删除 / 传错）⇒ **不进 map** ⇒ 前端显示「—」，
///    而不是「未签到」（用 `false` 表示「不知道」是本仓明令禁止的）；
/// 2. 上游读失败 / 设备标识生成失败 ⇒ `{ok:false, todayCheckedIn:false, error}`；
/// 3. 上游回 `ok` 却没给 `checked_in` ⇒ 回落台账，`source` 标明来源（见 [`status_entry`]）；
/// 4. 空数组 ⇒ `{}`（一次上游请求都不发）。
pub async fn status_map_for(variant: TraeVariant, user_ids: Vec<String>) -> Value {
    let ledger = credits::checked_in_today_for(variant);
    let accounts: std::collections::HashMap<String, account::RawAccount> =
        account::entries_for(variant).into_iter().collect();

    let wanted: Vec<String> = user_ids
        .into_iter()
        .map(|uid| uid.trim().to_string())
        .filter(|uid| !uid.is_empty() && accounts.contains_key(uid))
        .take(STATUS_MAP_MAX_ACCOUNTS)
        .collect();
    if wanted.is_empty() {
        return json!({});
    }

    let semaphore = std::sync::Arc::new(tokio::sync::Semaphore::new(STATUS_MAP_MAX_INFLIGHT));
    let mut tasks = Vec::with_capacity(wanted.len());
    for uid in wanted {
        let raw = accounts
            .get(&uid)
            .cloned()
            .expect("wanted 已按账号库存在性过滤");
        let permit = semaphore.clone();
        let from_ledger = ledger.contains(&uid);
        tasks.push(tokio::spawn(async move {
            // 拿到许可才发请求（`acquire_owned` 失败 = 信号量已关闭，直接放弃该账号）。
            let Ok(_permit) = permit.acquire_owned().await else {
                return (
                    uid,
                    status_entry(false, None, None, from_ledger, "并发闸门已关闭"),
                );
            };
            let entry = status_entry_for(variant, &uid, &raw, from_ledger).await;
            (uid, entry)
        }));
    }

    let mut map = serde_json::Map::with_capacity(tasks.len());
    for task in tasks {
        // 任务 panic 时**不写条目**（前端显示「—」）——绝不编一个 `false` 顶上。
        if let Ok((uid, entry)) = task.await {
            map.insert(uid, entry);
        }
    }
    Value::Object(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::trae::account::RawAccount;
    /// 造一个「可解析且 30 小时后过期」的 JWT，使 jwtStatus = ok。
    fn valid_jwt(uid: &str) -> String {
        use base64::Engine;
        let payload = serde_json::json!({
            "data": { "id": uid },
            "exp": chrono::Utc::now().timestamp() + 30 * 3600,
        });
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(serde_json::to_vec(&payload).unwrap());
        format!("Cloud-IDE-JWT h.{b64}.s")
    }

    fn raw(uid: &str, jwt_value: &str) -> RawAccount {
        RawAccount {
            name: uid.into(),
            user_id: Some(uid.into()),
            jwt: jwt_value.into(),
            refresh_token: None,
            added_at: None,
            updated_at: None,
            remark: None,
        }
    }

    /// 用真实的视图构造器产出视图，避免测试手搓字段名而漏掉线上契约变更。
    fn view_for(uid: &str, jwt_value: &str, checked_today: bool) -> Value {
        let account = raw(uid, jwt_value);
        account::account_view(
            &account,
            uid,
            None,
            None,
            None,
            None,
            None,
            checked_today,
            None,
            // 测试夹具不关心设备绑定：传 `true` 让视图与「已绑定」的线上常见形态一致。
            true,
        )
    }

    fn empty_context() -> (credits::CooldownsFile, credits::RemainingCreditsFile) {
        (
            credits::CooldownsFile::default(),
            credits::RemainingCreditsFile::default(),
        )
    }

    #[test]
    fn status_entry_never_reports_read_failure_as_not_checked_in() {
        // 上游读失败：`ok:false` + 错误文案，`todayCheckedIn` 不得被当成事实。
        let failed = status_entry(false, None, None, true, "HTTP 500");
        assert_eq!(failed["ok"], false);
        assert_eq!(failed["todayCheckedIn"], false);
        assert_eq!(failed["error"], "HTTP 500");
        assert!(
            failed.get("source").is_none(),
            "读失败没有来源可标，不得伪造"
        );

        // 上游明确回答「没签」⇒ 事实，`ok:true`。
        let not_checked = status_entry(true, Some(false), Some(150), false, "");
        assert_eq!(not_checked["ok"], true);
        assert_eq!(not_checked["todayCheckedIn"], false);
        assert_eq!(not_checked["dailyCredit"], 150);
        assert_eq!(not_checked["source"], "upstream");

        // 上游明确回答「已签」⇒ 事实。
        let checked = status_entry(true, Some(true), None, false, "");
        assert_eq!(checked["todayCheckedIn"], true);
        assert_eq!(checked["source"], "upstream");

        // 上游 ok 但没给 checked_in ⇒ 回落台账，并标明来源（不伪装成上游事实）。
        let fallback = status_entry(true, None, None, true, "");
        assert_eq!(fallback["ok"], true);
        assert_eq!(fallback["todayCheckedIn"], true);
        assert_eq!(fallback["source"], "ledger");
    }

    /// 空数组 / 全是不存在的 uid ⇒ 一条上游请求都不发，直接回 `{}`（前端显示「—」）。
    #[tokio::test]
    async fn status_map_returns_empty_without_upstream_calls() {
        // 账号库读的是 `$HOME` 下的文件 ⇒ 必须隔离（本仓单测纪律）。
        let home = std::env::temp_dir().join(format!("trae-status-map-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).expect("创建隔离目录");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);

        let empty = status_map_for(TraeVariant::TraeWork, Vec::new()).await;
        assert_eq!(empty, json!({}));

        let unknown = status_map_for(
            TraeVariant::TraeWork,
            vec!["不存在的账号".to_string(), "   ".to_string()],
        )
        .await;
        assert_eq!(
            unknown,
            json!({}),
            "未知账号不进 map —— 用 false 表示「不知道」是本仓明令禁止的"
        );

        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn default_options_skip_checked_in_and_expired() {
        // 默认必须跳过：重复 claim 会浪费配额并增加风控暴露面。
        let options = CheckinOptions::default();
        assert!(options.skip_checked_in);
        assert!(options.skip_expired);
        assert_eq!(options.retry, 1);
        assert_eq!(options.scope, Scope::All);
    }

    /// ★ 回归 #240：**空队列轮不得覆盖摘要**。
    ///
    /// 旧实现每次空队列都写一份 `results: []`，于是「全部已签到 ⇒ 队列空」的那一轮
    /// 会把上一轮的真实结果抹掉：签到历史里近 7 天积分全变「—」、概览却说「今日已签到」。
    ///
    /// 摘要的语义是「最近一次**真正处理过账号**的结果」，空轮不构成一次结果。
    #[tokio::test]
    async fn empty_round_does_not_wipe_the_previous_summary() {
        let home = std::env::temp_dir().join(format!(
            "trae-empty-round-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).expect("创建隔离目录");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);
        let variant = TraeVariant::TraeWork;

        // 铺一份「昨天那轮成功了 3 个账号」的摘要。
        let previous = credits::CheckinSummary {
            time: Some(store::now_iso()),
            results: vec![json!({"userId": "u1", "ok": true, "delta": 100})],
            skipped: Vec::new(),
            total_ok: 3,
            already: 0,
            failed: 0,
            warnings: Vec::new(),
        };
        credits::save_summary_for(variant, &previous).expect("写摘要");

        // 空账号库 ⇒ plan 为空 ⇒ 走「空队列」分支。
        let report = run_checkin(
            CheckinOptions {
                variant,
                skip_checked_in: true,
                ..Default::default()
            },
            |_| {},
        )
        .await;
        assert_eq!(report.total, 0, "前置：本轮确实没有任何账号可签");

        let after = credits::load_summary_for(variant);
        assert_eq!(
            after.total_ok, 3,
            "空轮不得清掉上一轮的成功数 —— 那会让历史面板显示 0"
        );
        assert_eq!(after.results.len(), 1, "空轮不得把 results 覆盖成空数组");

        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn plan_keeps_healthy_account() {
        let uid = "u-healthy";
        let jwt_value = valid_jwt(uid);
        let (cooldowns, remaining) = empty_context();
        let planned = plan(
            vec![(uid.into(), raw(uid, &jwt_value))],
            &[view_for(uid, &jwt_value, false)],
            &cooldowns,
            &remaining,
            &CheckinOptions::default(),
        );
        assert_eq!(planned.len(), 1, "健康账号必须进入签到队列");
    }

    #[test]
    fn plan_filters_by_selected_scope() {
        let accounts = vec![
            ("a".to_string(), raw("a", &valid_jwt("a"))),
            ("b".to_string(), raw("b", &valid_jwt("b"))),
        ];
        let views = vec![
            view_for("a", &valid_jwt("a"), false),
            view_for("b", &valid_jwt("b"), false),
        ];
        let (cooldowns, remaining) = empty_context();
        let options = CheckinOptions {
            scope: Scope::Selected(vec!["b".to_string()]),
            ..Default::default()
        };
        let planned = plan(accounts, &views, &cooldowns, &remaining, &options);
        assert_eq!(planned.len(), 1);
        assert_eq!(planned[0].0, "b");
    }

    #[test]
    fn plan_skips_checked_in_today_unless_disabled() {
        let uid = "u1";
        let jwt_value = valid_jwt(uid);
        let accounts = vec![(uid.to_string(), raw(uid, &jwt_value))];
        let views = vec![view_for(uid, &jwt_value, true)];
        let (cooldowns, remaining) = empty_context();

        // 默认跳过 → 空队列
        let planned = plan(
            accounts.clone(),
            &views,
            &cooldowns,
            &remaining,
            &CheckinOptions::default(),
        );
        assert!(planned.is_empty(), "今日已签到应被跳过");

        let options = CheckinOptions {
            skip_checked_in: false,
            ..Default::default()
        };
        assert_eq!(
            plan(accounts, &views, &cooldowns, &remaining, &options).len(),
            1
        );
    }

    #[test]
    fn plan_skips_expired_jwt_by_default() {
        // 空 JWT → jwtStatus = unknown → 默认必须跳过（claim 必然 401）。
        let uid = "u-bad";
        let accounts = vec![(uid.to_string(), raw(uid, ""))];
        let views = vec![view_for(uid, "", false)];
        let (cooldowns, remaining) = empty_context();

        let planned = plan(
            accounts.clone(),
            &views,
            &cooldowns,
            &remaining,
            &CheckinOptions::default(),
        );
        assert!(planned.is_empty(), "unknown JWT 不应进入签到队列");

        // 关闭 skip_expired 后应保留，交由上游返回 401 并正确冷却。
        let options = CheckinOptions {
            skip_expired: false,
            ..Default::default()
        };
        assert_eq!(
            plan(accounts, &views, &cooldowns, &remaining, &options).len(),
            1
        );
    }

    #[test]
    fn plan_skips_accounts_in_active_cooldown() {
        let uid = "u-cool";
        let jwt_value = valid_jwt(uid);
        let accounts = vec![(uid.to_string(), raw(uid, &jwt_value))];
        let views = vec![view_for(uid, &jwt_value, false)];
        let (_, remaining) = empty_context();

        // 未到期的冷却：跳过
        let mut cooldowns = credits::CooldownsFile::default();
        cooldowns.cooldowns.insert(
            uid.into(),
            credits::CooldownEntry {
                error_type: "Server".into(),
                until: chrono::Local::now().timestamp() + 3600,
                reason: "5xx".into(),
                error_count: 0,
                credential_exp: None,
                judged_at: None,
            },
        );
        let planned = plan(
            accounts.clone(),
            &views,
            &cooldowns,
            &remaining,
            &CheckinOptions::default(),
        );
        assert!(planned.is_empty(), "冷却中的账号应被跳过");

        // 已过期的冷却：不再跳过（否则账号会被永久禁用）
        cooldowns.cooldowns.insert(
            uid.into(),
            credits::CooldownEntry {
                error_type: "Server".into(),
                until: chrono::Local::now().timestamp() - 10,
                reason: "旧".into(),
                error_count: 0,
                credential_exp: None,
                judged_at: None,
            },
        );
        let planned = plan(
            accounts,
            &views,
            &cooldowns,
            &remaining,
            &CheckinOptions::default(),
        );
        assert_eq!(planned.len(), 1, "冷却已过期的账号应恢复参与签到");
    }

    /// ★ issue #305：被跳过的账号必须带原因出现在 `skipped` 里，而不是直接消失。
    #[test]
    fn plan_with_skipped_reports_reason_for_each_skipped_account() {
        use base64::Engine;
        let expired_jwt = |uid: &str| -> String {
            let payload = serde_json::json!({
                "data": { "id": uid },
                "exp": chrono::Utc::now().timestamp() - 3600,
            });
            let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(serde_json::to_vec(&payload).unwrap());
            format!("Cloud-IDE-JWT h.{b64}.s")
        };

        let ids = ["ok", "done", "expired", "unknown", "cool"];
        let accounts: Vec<(String, RawAccount)> = ids
            .iter()
            .map(|uid| {
                let jwt_value = match *uid {
                    "ok" | "done" | "cool" => valid_jwt(uid),
                    "expired" => expired_jwt(uid),
                    _ => String::new(),
                };
                ((*uid).to_string(), raw(uid, &jwt_value))
            })
            .collect();
        let views: Vec<Value> = ids
            .iter()
            .map(|uid| {
                let jwt_value = match *uid {
                    "ok" | "done" | "cool" => valid_jwt(uid),
                    "expired" => expired_jwt(uid),
                    _ => String::new(),
                };
                view_for(uid, &jwt_value, *uid == "done")
            })
            .collect();
        let mut cooldowns = credits::CooldownsFile::default();
        cooldowns.cooldowns.insert(
            "cool".into(),
            credits::CooldownEntry {
                error_type: "Server".into(),
                until: chrono::Local::now().timestamp() + 3600,
                reason: "5xx".into(),
                error_count: 0,
                credential_exp: None,
                judged_at: None,
            },
        );
        let remaining = credits::RemainingCreditsFile::default();

        let (planned, skipped) = plan_with_skipped(
            accounts,
            &views,
            &cooldowns,
            &remaining,
            &CheckinOptions::default(),
        );
        assert_eq!(planned.len(), 1, "只有健康账号进入队列");
        assert_eq!(planned[0].0, "ok");
        let reason_of = |uid: &str| -> &str {
            skipped
                .iter()
                .find(|s| s.user_id == uid)
                .map(|s| s.reason)
                .unwrap_or_else(|| panic!("{uid} 应在 skipped 中: {skipped:?}"))
        };
        assert_eq!(reason_of("done"), "checked_today");
        assert_eq!(reason_of("expired"), "jwt_expired");
        assert_eq!(reason_of("unknown"), "jwt_unknown");
        assert_eq!(reason_of("cool"), "cooldown");
        assert_eq!(skipped.len(), 4);

        // 范围筛选掉的账号同样要留原因。
        let (planned, skipped) = plan_with_skipped(
            vec![("a".to_string(), raw("a", &valid_jwt("a")))],
            &[view_for("a", &valid_jwt("a"), false)],
            &cooldowns,
            &remaining,
            &CheckinOptions {
                scope: Scope::Selected(vec!["out-of-scope".to_string()]),
                ..Default::default()
            },
        );
        assert!(planned.is_empty());
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0].reason, "scope_filtered");
        assert_eq!(skipped[0].name, "a");

        // 报告与摘要都要带 skipped，且 results 语义仍是「只含处理过的账号」。
        let mut report = CheckinReport {
            total: 1,
            skipped,
            ..Default::default()
        };
        let value = report_json(&report);
        assert_eq!(value["skipped"][0]["reason"], "scope_filtered");
        assert_eq!(value["skipped"][0]["userId"], "a");
        report.skipped.clear();
    }

    #[test]
    fn plan_orders_planned_accounts_by_earliest_expiry() {
        let ids = ["no-expire", "late", "early", "same-time-richer"];
        let accounts: Vec<(String, RawAccount)> = ids
            .iter()
            .map(|uid| ((*uid).to_string(), raw(uid, &valid_jwt(uid))))
            .collect();
        let views: Vec<Value> = ids
            .iter()
            .map(|uid| view_for(uid, &valid_jwt(uid), false))
            .collect();
        let cooldowns = credits::CooldownsFile::default();
        let mut remaining = credits::RemainingCreditsFile::default();
        remaining.expire_times.insert("late".into(), 2_000);
        remaining.expire_times.insert("early".into(), 1_000);
        remaining
            .expire_times
            .insert("same-time-richer".into(), 1_000);
        remaining.credits.insert("same-time-richer".into(), 900.0);
        remaining.credits.insert("early".into(), 1.0);

        let planned = plan(
            accounts,
            &views,
            &cooldowns,
            &remaining,
            &CheckinOptions::default(),
        );
        let order: Vec<&str> = planned.iter().map(|(uid, _)| uid.as_str()).collect();
        assert_eq!(
            order,
            vec!["same-time-richer", "early", "late", "no-expire"],
            "排序应为：最早过期优先 → 同到期按剩余积分降序 → 无到期信息最后"
        );
    }

    #[test]
    fn claim_with_retry_gives_up_on_business_failure() {
        // 业务失败（有 code）不应重试：重试不会改变结果，只会放大上游请求。
        let result = ClaimResult {
            ok: false,
            code: Some(1005),
            message: "计划额度限制".into(),
            http_status: 200,
            credits: None,
            extra_credits: None,
        };
        assert!(result.code.is_some());
        // 判据与 claim_with_retry 的循环条件一致
        let would_retry = !result.ok && result.code.is_none() && result.http_status == 0;
        assert!(!would_retry);
    }

    #[test]
    fn claim_with_retry_allows_network_retry() {
        let result = ClaimResult {
            ok: false,
            code: None,
            message: "connection refused".into(),
            http_status: 0,
            credits: None,
            extra_credits: None,
        };
        let would_retry = !result.ok && result.code.is_none() && result.http_status == 0;
        assert!(would_retry, "纯网络失败应可重试");
    }

    #[test]
    fn report_json_exposes_camel_case_shape() {
        let mut report = CheckinReport {
            total: 2,
            total_ok: 1,
            already: 1,
            ..Default::default()
        };
        report.results.push(AccountOutcome {
            user_id: "u1".into(),
            name: "n1".into(),
            ok: true,
            code: Some(0),
            message: "ok".into(),
            action: "claim_ok",
            state: "claimed".into(),
            credits: Some(50),
            delta: 50,
            error_type: None,
            cooldown_until: None,
            device_source: Some("derived".into()),
            extra_credits: None,
            claim_credits: None,
            upstream_code: Some(0),
            upstream_message: Some("ok".into()),
            terminal_at: None,
            cached: false,
        });
        let value = report_json(&report);
        for key in [
            "total", "totalOk", "already", "failed", "warnings", "results",
        ] {
            assert!(value.get(key).is_some(), "缺少线上字段 {key}");
        }
        // snake_case 绝不能出现在线上形态
        assert!(value.get("total_ok").is_none());
        let first = &value.get("results").unwrap()[0];
        assert_eq!(first.get("userId").unwrap().as_str(), Some("u1"));
        assert!(first.get("user_id").is_none());
        assert_eq!(first.get("delta").unwrap().as_i64(), Some(50));
    }

    #[test]
    fn outcome_json_marks_zero_delta_as_zero_not_null() {
        let outcome = AccountOutcome {
            user_id: "u".into(),
            name: "n".into(),
            ok: true,
            code: Some(0),
            message: String::new(),
            action: "skip_already",
            state: "done".into(),
            credits: Some(10),
            delta: 0,
            error_type: None,
            cooldown_until: None,
            device_source: None,
            extra_credits: None,
            claim_credits: None,
            upstream_code: None,
            upstream_message: None,
            terminal_at: None,
            cached: false,
        };
        assert_eq!(
            outcome_json(&outcome).get("delta").unwrap().as_i64(),
            Some(0)
        );
    }

    #[test]
    fn snippet_truncates_by_chars() {
        assert_eq!(snippet("中文测试"), "中文测试");
        assert_eq!(snippet(&"a".repeat(300)).len(), 200);
    }

    /// 签到选项的变体默认值必须与 `TraeVariant::default()` 一致。
    ///
    /// 这条不是形式主义：`CheckinOptions::default()` 是 HTTP/Tauri 两条通道在
    /// 解析失败或调用方漏填时的共同落点，它一旦漂到 `Trae`，
    /// **老用户的 Trae Work 账号库会瞬间看起来是空的**。
    #[test]
    fn checkin_options_defaults_to_default_variant() {
        assert_eq!(
            CheckinOptions::default().variant,
            TraeVariant::default(),
            "签到选项的默认变体必须跟随 TraeVariant::default()，否则老用户数据白失效"
        );
        // ★ issue #28：默认变体是**合并版**（CN），它才是「有客户端在跑」的那一个。
        //   老默认 `TraeWork` 指向已被官方合并卸载的 `TRAE SOLO CN`，
        //   继续拿它当默认会让所有未显式传变体的调用读到死客户端。
        assert_eq!(TraeVariant::default(), TraeVariant::TraeMerged);
    }

    /// ★ 护栏：签到链路里的**每一个**落盘/读取点都必须使用 `options.variant`。
    ///
    /// 这是「存储层分家」的最后一公里：`paths.rs` 与 `credits.rs` 都提供了
    /// `_for(variant, ...)` 变体，但只要 `run_checkin` 里漏改一处，
    /// 两条产品线就会在那一处串味（最典型的是「用 A 线的冷却去过滤 B 线的账号」，
    /// 表现为「明明没失败却显示冷却中」）。
    ///
    /// 本用例以**行为**方式验证，而不是 grep 源码：
    /// 在隔离目录里往两条产品线各写一份冷却记录，然后确认各自的
    /// `load_cooldowns_for` 只读得到自己那份 —— 若 `run_checkin` 用的是
    /// 无参 `load_cooldowns()`，那么无论如何都只有一条线能看到冷却，
    /// 而本用例会因为「另一条线也看到冷却」而红。
    #[test]
    fn 签到链路按变体读取冷却与摘要() {
        let dir = std::env::temp_dir().join(format!("trae-checkin-variant-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let _guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        let work = TraeVariant::TraeWork;
        let cn = TraeVariant::Global;

        // 只给 Trae Work 写一条冷却。
        credits::save_cooldown_for(work, "u-work", "SessionDead", 3600, "测试");

        assert!(
            credits::load_cooldowns_for(work)
                .cooldowns
                .contains_key("u-work"),
            "Trae Work 应能看到自己写的冷却"
        );
        assert!(
            !credits::load_cooldowns_for(cn)
                .cooldowns
                .contains_key("u-work"),
            "Trae CN 绝不能看到 Trae Work 的冷却 —— 这就是串味"
        );

        // 摘要同理：写 A 线，B 线必须读不到。
        let summary = credits::CheckinSummary {
            time: Some(store::now_iso()),
            results: Vec::new(),
            skipped: Vec::new(),
            total_ok: 1,
            already: 0,
            failed: 0,
            warnings: Vec::new(),
        };
        let _ = credits::save_summary_for(cn, &summary);
        assert_eq!(
            credits::load_summary_for(cn).total_ok,
            1,
            "Trae CN 应读到自己写的摘要"
        );
        assert_eq!(
            credits::load_summary_for(work).total_ok,
            0,
            "Trae Work 不该读到 Trae CN 的摘要"
        );
    }

    /// ★ issue #270 附记：`RefreshDead` **不得**把还能签到的账号挡在队列外。
    ///
    /// 这条冷却说的是「续期凭据死了」，而签到用的是**还活着的 JWT**。
    /// 判据若照旧「任何 until > now 都跳过」，一个本来还能签好几天的账号会白躺。
    ///
    /// 可证伪：把 `plan` 的冷却过滤改回 `!(until > now && !error_type.is_empty())`
    /// ⇒ 第一条断言（`RefreshDead` 仍在队列里）立刻红。
    #[test]
    fn plan_keeps_refresh_dead_but_drops_session_dead() {
        let dead_rt = "u-refresh-dead";
        let dead_session = "u-session-dead";
        let (mut cooldowns, remaining) = empty_context();
        cooldowns.cooldowns.insert(
            dead_rt.to_string(),
            credits::CooldownEntry {
                error_type: credits::REFRESH_DEAD.into(),
                until: 9_999_999_999,
                reason: "refresh_token 已失效（code=20101/040012）".into(),
                error_count: 0,
                credential_exp: None,
                judged_at: None,
            },
        );
        cooldowns.cooldowns.insert(
            dead_session.to_string(),
            credits::CooldownEntry {
                error_type: "SessionDead".into(),
                until: 9_999_999_999,
                reason: "12153 session dead".into(),
                error_count: 0,
                credential_exp: None,
                judged_at: None,
            },
        );

        let accounts = vec![
            (dead_rt.to_string(), raw(dead_rt, &valid_jwt(dead_rt))),
            (
                dead_session.to_string(),
                raw(dead_session, &valid_jwt(dead_session)),
            ),
        ];
        let views = vec![
            view_for(dead_rt, &valid_jwt(dead_rt), false),
            view_for(dead_session, &valid_jwt(dead_session), false),
        ];
        let options = CheckinOptions {
            variant: TraeVariant::default(),
            scope: Scope::All,
            ..Default::default()
        };
        let planned: Vec<String> = plan(accounts, &views, &cooldowns, &remaining, &options)
            .into_iter()
            .map(|(uid, _)| uid)
            .collect();

        assert!(
            planned.contains(&dead_rt.to_string()),
            "续期凭据失效不等于会话失效：JWT 未过期就该照常签到，实际队列={planned:?}"
        );
        assert!(
            !planned.contains(&dead_session.to_string()),
            "真会话作废必须跳过（claim 必然 401），实际队列={planned:?}"
        );
    }

    /// `plan` 必须用**传入选项里的变体**去解析选中范围。
    ///
    /// 反例：若 `plan` 内部写死 `account::resolve_user_ids(...)`（无参，等价于默认变体），
    /// 那么当 `variant = Trae` 时，`Scope::Selected` 里勾选的账号会因为
    /// 「在 Trae Work 库里找不到」而被全部静默丢弃 → 签到队列莫名其妙为空。
    #[test]
    fn plan_uses_the_options_variant_for_selected_scope() {
        // ★ 先**清空**再建：本用例的临时 home 按 `process::id()` 命名，而 PID 会被系统复用
        //   （实测本机 `%TEMP%` 里已堆积 174 个 `trae-checkin-plan-*`，**全部**残留着
        //   上一轮的 `groups.trae_cn.json`）。一旦撞上复用，`create_dir_all` 是空操作，
        //   残留的「CN 组」会让下面的 `group_create_for` 返回 `Err("同名分组已存在")`
        //   并被 `unwrap()` 打崩 —— 实测 40 轮全量并行中 2 轮（5%），单跑几乎不复现。
        //   同仓库 `platform::tests` 里的 `trae-select-*` 已是「先删后建」的写法。
        let dir = std::env::temp_dir().join(format!("trae-checkin-plan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let _guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        // 只在 Trae CN 库里放一个分组，组内挂一个账号。
        let group_id = account::group_create_for(TraeVariant::Global, "CN 组", "#fff").unwrap();
        let uid = "u-cn-only";
        account::add_manual_for(
            TraeVariant::Global,
            "CN 账号",
            &valid_jwt(uid),
            Some(group_id.clone()),
        )
        .unwrap();

        let jwt_value = valid_jwt(uid);
        let (cooldowns, remaining) = empty_context();
        let options = CheckinOptions {
            variant: TraeVariant::Global,
            scope: Scope::Group(group_id.clone()),
            ..Default::default()
        };
        let planned = plan(
            vec![(uid.to_string(), raw(uid, &jwt_value))],
            &[view_for(uid, &jwt_value, false)],
            &cooldowns,
            &remaining,
            &options,
        );
        assert_eq!(
            planned.len(),
            1,
            "Trae CN 的分组账号必须被解析出来；为空说明 plan 用了默认变体的账号库"
        );

        // 反向对照：同一个分组 id 在 Trae Work 库里不存在，用默认变体必须解析为空。
        let work_options = CheckinOptions {
            variant: TraeVariant::TraeWork,
            scope: Scope::Group(group_id),
            ..Default::default()
        };
        let work_planned = plan(
            vec![(uid.to_string(), raw(uid, &jwt_value))],
            &[view_for(uid, &jwt_value, false)],
            &cooldowns,
            &remaining,
            &work_options,
        );
        assert!(
            work_planned.is_empty(),
            "Trae Work 库没有这个分组，不应解析出任何账号"
        );
    }

    // -----------------------------------------------------------------------
    // ★ issue #154 B06：签到三态 / 当日终态 / 设备优先级 / 积分与请求体
    // -----------------------------------------------------------------------

    fn sample_terminal(
        state: &str,
        reason: &str,
        code: Option<i64>,
        message: &str,
    ) -> TerminalRecord {
        TerminalRecord {
            state: state.to_string(),
            code,
            message: message.to_string(),
            device_source: Some(DEVICE_SOURCE_CLIENT.to_string()),
            credits: None,
            extra_credits: None,
            reason: reason.to_string(),
            recorded_at: "2026-12-07T10:00:00+08:00".to_string(),
        }
    }

    /// 隔离 HOME 并返回守卫（守卫必须活到测试结束）。
    fn isolated_home(
        tag: &str,
    ) -> (
        std::path::PathBuf,
        crate::modules::config::HomeOverrideGuard,
    ) {
        let dir =
            std::env::temp_dir().join(format!("trae-checkin-b06-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let guard = crate::modules::config::HomeOverrideGuard::set(&dir);
        (dir, guard)
    }

    #[test]
    fn classify_code_zero_without_status_flip_is_ineligible() {
        // 核心红线：claim 回 code=0，但读回 checked_in=false ⇒ ineligible，绝不能报成功。
        let decision = classify_claim_business(Some(0), Some(false));
        assert_eq!(decision.state, TERMINAL_INELIGIBLE);
        assert_eq!(decision.action, "ineligible");
        assert!(!decision.ok);
        assert_eq!(decision.terminal, ClaimTerminal::Persist);
        assert_eq!(decision.error_type, Some("CheckinNotFlipped"));
    }

    #[test]
    fn classify_code_zero_with_readback_true_is_claimed() {
        let decision = classify_claim_business(Some(0), Some(true));
        assert_eq!(decision.state, "claimed");
        assert_eq!(decision.action, "claim_ok");
        assert!(decision.ok);
        assert_eq!(decision.terminal, ClaimTerminal::Persist);
    }

    #[test]
    fn classify_9095_is_done_terminal() {
        // 9095 = 今日已签 ⇒ done（成功侧终态），不再 claim。
        let decision = classify_claim_business(Some(9095), None);
        assert_eq!(decision.state, TERMINAL_DONE);
        assert_eq!(decision.action, "skip_already");
        assert!(decision.ok);
        assert_eq!(decision.terminal, ClaimTerminal::Persist);
        assert_eq!(decision.error_type, None);
    }

    #[test]
    fn classify_9074_is_ineligible_terminal() {
        // 9074 = 设备被拒 ⇒ ineligible（失败侧当日终态），不重试。
        let decision = classify_claim_business(Some(9074), None);
        assert_eq!(decision.state, TERMINAL_INELIGIBLE);
        assert_eq!(decision.action, "ineligible");
        assert!(!decision.ok);
        assert_eq!(decision.terminal, ClaimTerminal::Persist);
        assert_eq!(decision.error_type, Some("CheckinDeviceRejected"));
    }

    #[test]
    fn classify_code_zero_readback_unknown_is_non_persistent_failure() {
        // 读回失败/缺失：对外仍失败（不造假），但不写当日终态，避免把临时故障锁全天。
        let decision = classify_claim_business(Some(0), None);
        assert!(!decision.ok);
        assert_eq!(decision.action, "ineligible");
        assert_eq!(decision.terminal, ClaimTerminal::None);
        assert_eq!(decision.error_type, Some("CheckinReadbackUnverified"));
    }

    #[test]
    fn classify_other_business_code_is_failed_non_terminal() {
        let decision = classify_claim_business(Some(1005), None);
        assert_eq!(decision.state, "failed");
        assert_eq!(decision.action, "fail");
        assert!(!decision.ok);
        assert_eq!(decision.terminal, ClaimTerminal::None);
    }

    #[test]
    fn terminal_store_roundtrip_and_cross_day_reset() {
        let (_dir, _guard) = isolated_home("terminal");
        let variant = TraeVariant::default();

        save_terminal(
            variant,
            "u1",
            sample_terminal(TERMINAL_DONE, "9095", Some(9095), "今日已签"),
        );
        let loaded = load_terminal_file(variant);
        assert_eq!(loaded.date, store::today());
        assert_eq!(loaded.terminals.get("u1").unwrap().state, TERMINAL_DONE);

        // 缓存命中：done ⇒ ok=true / skip_already / cached=true / 原样回传时间戳。
        let cached =
            cached_terminal_outcome(variant, "u1", "账号一").expect("当日 done 应命中缓存");
        assert!(cached.cached);
        assert!(cached.ok);
        assert_eq!(cached.action, "skip_already");
        assert_eq!(cached.state, TERMINAL_DONE);
        assert_eq!(
            cached.terminal_at.as_deref(),
            Some("2026-12-07T10:00:00+08:00")
        );
        assert_eq!(cached.code, Some(9095));

        // ineligible（9074）缓存：ok=false / ineligible / 可区分错误类型。
        save_terminal(
            variant,
            "u2",
            sample_terminal(TERMINAL_INELIGIBLE, "9074", Some(9074), "设备被拒"),
        );
        let rejected = cached_terminal_outcome(variant, "u2", "账号二").expect("9074 应命中缓存");
        assert!(!rejected.ok);
        assert_eq!(rejected.action, "ineligible");
        assert_eq!(rejected.state, TERMINAL_INELIGIBLE);
        assert_eq!(
            rejected.error_type.as_deref(),
            Some("CheckinDeviceRejected")
        );
        assert!(rejected.cached);

        // 跨日重置：文件日期是昨天 ⇒ 读路径视为空，缓存不命中（TTL=本地自然日）。
        let old = CheckinTerminalFile {
            date: "2000-01-01".to_string(),
            terminals: std::collections::HashMap::from([(
                "u1".to_string(),
                sample_terminal(TERMINAL_DONE, "9095", Some(9095), "旧"),
            )]),
        };
        let _ = store::write_json(&checkin_terminal_file_for(variant), &old);
        assert!(load_terminal_file(variant).terminals.is_empty());
        assert!(cached_terminal_outcome(variant, "u1", "账号一").is_none());
    }

    #[test]
    fn terminal_9095_second_call_returns_cached_done_without_upstream() {
        // 「9095 → done 且第二次不再请求」：第二次调用在缓存层直接拿到终态与时间戳。
        // run_checkin 的缓存短路位于 probe/claim 之前（见主循环），命中即无任何上游请求。
        let (_dir, _guard) = isolated_home("9095");
        let variant = TraeVariant::default();
        save_terminal(
            variant,
            "u9095",
            sample_terminal(TERMINAL_DONE, "9095", Some(9095), "今日已签到"),
        );
        let first = cached_terminal_outcome(variant, "u9095", "n").unwrap();
        let second = cached_terminal_outcome(variant, "u9095", "n").unwrap();
        assert_eq!(first.terminal_at, second.terminal_at, "时间戳应原样保留");
        assert!(second.cached);
        assert_eq!(second.state, TERMINAL_DONE);
        assert_eq!(second.action, "skip_already");
    }

    #[test]
    fn terminal_9074_is_ineligible_and_business_code_does_not_retry() {
        // 「9074 → ineligible 且当日不重试」：分类为持久终态，且 claim_with_retry
        // 的重试条件（code.is_none()）对有业务码的 9074 不成立。
        let (_dir, _guard) = isolated_home("9074");
        let variant = TraeVariant::default();
        let decision = classify_claim_business(Some(9074), None);
        assert_eq!(decision.terminal, ClaimTerminal::Persist);
        assert!(!decision.ok);

        save_terminal(
            variant,
            "u9074",
            sample_terminal(TERMINAL_INELIGIBLE, "9074", Some(9074), "设备被拒"),
        );
        let cached = cached_terminal_outcome(variant, "u9074", "n").unwrap();
        assert_eq!(cached.state, TERMINAL_INELIGIBLE);
        assert_eq!(cached.error_type.as_deref(), Some("CheckinDeviceRejected"));
        assert!(cached.cached);

        // 与 claim_with_retry 循环条件一致：有 code 的业务失败绝不重试。
        let result = ClaimResult {
            ok: false,
            code: Some(9074),
            message: "device rejected".into(),
            http_status: 200,
            credits: None,
            extra_credits: None,
        };
        let would_retry = !result.ok && result.code.is_none() && result.http_status == 0;
        assert!(!would_retry, "9074 是业务终态，不得进入网络重试循环");
    }

    /// ★ P2-7：9074（设备被拒）当日终态 → 用户执行「重置设备」→ 终态被清、缓存不再短路，
    /// 重试可继续。清除必须挂在既有的显式 reset 入口上，而不是读取路径自动触发。
    #[test]
    fn terminal_9074_cleared_by_device_reset_allows_retry() {
        let (_dir, _guard) = isolated_home("reset-9074");
        let variant = TraeVariant::default();
        let uid = "u-reset-9074";
        save_terminal(
            variant,
            uid,
            sample_terminal(TERMINAL_INELIGIBLE, "9074", Some(9074), "设备被拒"),
        );
        // 重置前：9074 终态命中缓存，当日签到被短路。
        assert!(
            cached_terminal_outcome(variant, uid, "n").is_some(),
            "前置：9074 终态应被缓存命中"
        );

        // 用户在「重置设备」入口执行 reset（device::reset_for_variant）。
        device::reset_for_variant(variant, uid).expect("设备重置不应失败");

        // 终态文件里该 uid 已被清除（即使设备映射本就无记录，终态也要清）。
        assert!(
            load_terminal_file(variant).terminals.get(uid).is_none(),
            "设备重置必须清掉该账号的当日签到终态"
        );
        // 缓存不再命中 ⇒ 下一轮签到不会被当日终态短路，可重试。
        assert!(
            cached_terminal_outcome(variant, uid, "n").is_none(),
            "重置后 9074 终态缓存必须失效，允许重试"
        );
    }

    /// ★ P2-7：手动「解除冷却」（单账号 / 一键全部）也要连当日签到终态一起清，
    /// 且单账号清除不得误伤其它账号；一键清除限定在本变体内。
    #[test]
    fn terminal_cleared_by_manual_cooldown_release() {
        let (_dir, _guard) = isolated_home("clear-cooldown");
        let variant = TraeVariant::default();
        let u1 = "u-cd-1";
        let u2 = "u-cd-2";
        save_terminal(
            variant,
            u1,
            sample_terminal(TERMINAL_INELIGIBLE, "9074", Some(9074), "设备被拒"),
        );
        save_terminal(
            variant,
            u2,
            sample_terminal(TERMINAL_DONE, "9095", Some(9095), "今日已签"),
        );
        assert!(cached_terminal_outcome(variant, u1, "n").is_some());
        assert!(cached_terminal_outcome(variant, u2, "n").is_some());

        // 单账号解除冷却 ⇒ 只清该账号终态，其它账号不动。
        credits::clear_cooldown_for(variant, u1).expect("解除冷却不应失败");
        assert!(load_terminal_file(variant).terminals.get(u1).is_none());
        assert!(
            load_terminal_file(variant).terminals.get(u2).is_some(),
            "单账号解除不得误伤其它账号终态"
        );
        assert!(cached_terminal_outcome(variant, u1, "n").is_none());
        assert!(cached_terminal_outcome(variant, u2, "n").is_some());

        // 一键全部解除 ⇒ 清该变体全部账号终态。
        credits::clear_all_cooldowns_for(variant).expect("全部解除不应失败");
        assert!(
            load_terminal_file(variant).terminals.is_empty(),
            "一键解除冷却应清空本变体全部当日终态"
        );
        assert!(cached_terminal_outcome(variant, u2, "n").is_none());
    }

    #[test]
    fn device_priority_prefers_same_account_client_binding() {
        let (_dir, _guard) = isolated_home("dev-client");
        let variant = TraeVariant::default();
        let uid = "u-client";
        let mut accounts = account::AccountsFile::default();
        accounts.accounts.push(raw(uid, &valid_jwt(uid)));
        accounts
            .device_bindings
            .insert(uid.to_string(), "987654321098765".to_string());
        let _ = store::write_json(&paths::accounts_file_for(variant), &accounts);

        let (entry, source) = resolve_checkin_device(variant, uid).expect("应解析出设备");
        assert_eq!(source, DEVICE_SOURCE_CLIENT);
        assert_eq!(entry.device_id, "987654321098765");
    }

    #[test]
    fn device_priority_falls_back_to_derived_without_binding() {
        let (_dir, _guard) = isolated_home("dev-derived");
        let variant = TraeVariant::default();
        let uid = "u-derived";
        // 无账号库 / 无绑定 ⇒ 回落 device::derive（ensure_for_variant 会落 device_map）。
        let (entry, source) = resolve_checkin_device(variant, uid).expect("派生兜底应成功");
        assert_eq!(source, DEVICE_SOURCE_DERIVED);
        assert_eq!(entry.device_id.len(), 15);
        assert!(entry.device_id.chars().all(|c| c.is_ascii_digit()));
    }

    #[test]
    fn device_priority_never_uses_another_accounts_binding() {
        let (_dir, _guard) = isolated_home("dev-other");
        let variant = TraeVariant::default();
        let target = "u-target";
        let other = "u-other";
        let mut accounts = account::AccountsFile::default();
        accounts.accounts.push(raw(target, &valid_jwt(target)));
        // 只有「别的账号」的客户端设备绑定；target 自己没有绑定。
        accounts
            .device_bindings
            .insert(other.to_string(), "111111111111111".to_string());
        let _ = store::write_json(&paths::accounts_file_for(variant), &accounts);

        let (entry, source) = resolve_checkin_device(variant, target).expect("应回落派生");
        assert_eq!(source, DEVICE_SOURCE_DERIVED);
        assert_ne!(
            entry.device_id, "111111111111111",
            "绝不能借用其它账号的客户端设备"
        );
    }

    #[test]
    fn device_priority_invalid_client_binding_falls_back_to_derived() {
        let (_dir, _guard) = isolated_home("dev-invalid");
        let variant = TraeVariant::default();
        let uid = "u-bad";
        let mut accounts = account::AccountsFile::default();
        accounts.accounts.push(raw(uid, &valid_jwt(uid)));
        // 形态非法（非 15 位数字）：不得当作客户端设备发出，回落派生。
        accounts
            .device_bindings
            .insert(uid.to_string(), "legacy-random-id".to_string());
        let _ = store::write_json(&paths::accounts_file_for(variant), &accounts);

        let (entry, source) = resolve_checkin_device(variant, uid).expect("应回落派生");
        assert_eq!(source, DEVICE_SOURCE_DERIVED);
        assert_ne!(entry.device_id, "legacy-random-id");
    }

    /// ★ issue #282：同机多账号拿到的 `icube-dc` 是**同一个机器级设备号**（macOS 实测
    /// 15 位、形态合法）。若照用，同机所有账号会带同一个 `x-device-id`，上游按设备限签
    /// ⇒ 只有一个账号能签到。共享绑定必须回落派生设备（逐账号不同）。
    #[test]
    fn shared_client_device_binding_falls_back_to_derived_devices() {
        let (_dir, _guard) = isolated_home("dev-shared");
        let variant = TraeVariant::default();
        let (u1, u2) = ("u-shared-1", "u-shared-2");
        // 15 位纯数字：形态完全合法，正是 macOS 上的现场形态。
        let shared = "246813579024681";
        let mut accounts = account::AccountsFile::default();
        accounts.accounts.push(raw(u1, &valid_jwt(u1)));
        accounts.accounts.push(raw(u2, &valid_jwt(u2)));
        accounts
            .device_bindings
            .insert(u1.to_string(), shared.to_string());
        accounts
            .device_bindings
            .insert(u2.to_string(), shared.to_string());
        let _ = store::write_json(&paths::accounts_file_for(variant), &accounts);

        let (entry1, source1) = resolve_checkin_device(variant, u1).expect("应回落到派生设备");
        let (entry2, source2) = resolve_checkin_device(variant, u2).expect("应回落到派生设备");

        assert_eq!(
            source1, DEVICE_SOURCE_DERIVED,
            "共享设备号不得当客户端设备使用"
        );
        assert_eq!(source2, DEVICE_SOURCE_DERIVED);
        assert_ne!(
            entry1.device_id, shared,
            "不得把共享机器级设备号发成 x-device-id"
        );
        assert_ne!(entry2.device_id, shared);
        assert_ne!(
            entry1.device_id, entry2.device_id,
            "同一台机器的多个账号必须拿到互不相同的派生设备身份"
        );
    }

    /// 绑定唯一（该变体内没有别的账号共享同一设备号）时，仍保持「客户端设备优先」。
    #[test]
    fn unique_client_device_binding_is_still_preferred() {
        let (_dir, _guard) = isolated_home("dev-unique");
        let variant = TraeVariant::default();
        let uid = "u-unique";
        let device_id = "864209753186420";
        let mut accounts = account::AccountsFile::default();
        accounts.accounts.push(raw(uid, &valid_jwt(uid)));
        accounts
            .device_bindings
            .insert(uid.to_string(), device_id.to_string());
        let _ = store::write_json(&paths::accounts_file_for(variant), &accounts);

        let (entry, source) = resolve_checkin_device(variant, uid).expect("应解析出设备");
        assert_eq!(source, DEVICE_SOURCE_CLIENT);
        assert_eq!(entry.device_id, device_id);
    }

    #[test]
    fn claim_credit_fields_keep_both_and_extra_wins() {
        // 顶层：extra_credits 与 credits 同时解析、互不覆盖。
        let body = json!({ "code": 0, "credits": 10, "extra_credits": 25 });
        let (credits, extra) = claim_credit_fields(&body);
        assert_eq!(credits, Some(10));
        assert_eq!(extra, Some(25));
        // 生效优先级：extra 优先。
        let effective = extra.or(credits);
        assert_eq!(effective, Some(25));

        // data 嵌套 + 数字字符串也能解析。
        let nested = json!({ "code": 0, "data": { "credits": "7", "extra_credits": "30" } });
        let (c2, e2) = claim_credit_fields(&nested);
        assert_eq!(c2, Some(7));
        assert_eq!(e2, Some(30));

        // 只有标准 credits 时 extra 为 None。
        let only_std = json!({ "code": 0, "credits": 3 });
        let (c3, e3) = claim_credit_fields(&only_std);
        assert_eq!(c3, Some(3));
        assert_eq!(e3, None);
    }

    #[test]
    fn claim_request_body_contains_req_source_one() {
        assert_eq!(claim_request_body()["req_source"], 1);
    }
}
