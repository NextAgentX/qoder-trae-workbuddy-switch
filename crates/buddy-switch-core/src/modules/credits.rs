//! WorkBuddy 积分资源查询。
//!
//! WorkBuddy 套餐页使用 summary/paid/free 三个资源接口；旧的
//! `POST /v2/billing/meter/get-user-resource` 仍作为兼容回退。
//! 企业/教育公益版席位账号三条接口与旧接口**都返回空**，其额度在
//! `POST /billing/meter/get-enterprise-user-usage`（见 [`ENTERPRISE_USER_USAGE_PATH`]）
//! 上，作为最后一级兜底。
//! 这里仅返回脱敏后的资源摘要，不把 token 或完整响应交给前端。

use chrono::{Local, NaiveDate, NaiveDateTime};
use serde_json::{json, Value};
use std::collections::HashSet;

use crate::modules::account::{
    account_display_name, automation_paused, build_auth_headers, envelope_token_error,
};
use crate::modules::config::{http_request, load_checkin_config, now_ms, WORKBUDDY_API_ENDPOINT};
use crate::modules::credit_usage;
use crate::modules::refresh::{ensure_fresh_token_for, refresh_account_token_for, RefreshTrigger};
use crate::modules::region::{region_spec, Region};

const USER_RESOURCE_PATH: &str = "/v2/billing/meter/get-user-resource";
const WORKBUDDY_WEB_ENDPOINT: &str = "https://www.workbuddy.cn";
const RESOURCE_SUMMARY_PATH: &str = "/billing/meter/get-user-resource-summary";
const RESOURCE_PAID_PACKAGES_PATH: &str = "/billing/meter/get-user-resource-paid-packages";
const RESOURCE_FREE_PACKAGES_PATH: &str = "/billing/meter/get-user-resource-free-packages";

/// 企业（教育公益版等）席位账号的**月度配额**接口。
///
/// 为什么需要它（上游 issue #205「教师企业版读取不到积分」）：
/// 教师企业版账号 `type = "ultimate"`、带 `enterpriseId`，其额度不走个人资源包体系 ——
/// 实测同一个 token 打三条新接口与旧接口，返回分别是
/// `{"Packages":[],"IsPaidUser":false}` / `{"Accounts":[],"TotalCount":0}` /
/// `{"Accounts":null,"TotalDosage":0}`，**一个包都没有**，于是卡片恒显示 0。
///
/// 上游网页端（`profile/plans-usage`）对 `enterpriseId` 非空的账号改调本接口：
/// 空 body + `X-Enterprise-Id` 头（该头已由 [`build_auth_headers`] 按账号自带），
/// 返回 `credit`（**已用**额度，不是剩余）、`limitNum`（月度上限）、
/// `cycleStartTime` / `cycleEndTime` / `cycleResetTime`（UTC+8 墙钟）。
///
/// 「credit 是已用」有硬依据：上游 `UsageIntl` 组件直接算
/// `left = Math.max(0, limitNum - credit)` 并把它渲染成「剩余」，
/// `percent = credit / limitNum` 渲染成进度条。
const ENTERPRISE_USER_USAGE_PATH: &str = "/billing/meter/get-enterprise-user-usage";
const PRODUCT_CODE: &str = "p_tcaca";
const EXPIRING_SOON_DAYS: i64 = 7;

// WorkBuddy CN UserCenter 的商品码（来自其公开套餐配置）。解析器不会依赖
// 这些常量，因此上游新增商品时仍可通过 summary/明细返回资源。
const PAID_PACKAGE_CODES: &[&str] = &[
    "TCACA_code_002_AkiJS3ZHF5",
    "TCACA_code_023_4xbGhMrE6q",
    "TCACA_code_026_BaESVICNoi",
    "TCACA_code_027_0FCGVA6vSa",
    "TCACA_code_009_0XmEQc2xOf",
    "TCACA_code_038_OhvqZtiPKr",
];
const FREE_PACKAGE_CODES: &[&str] = &[
    "TCACA_code_008_cfWoLwvjU4",
    "TCACA_code_007_nzdH5h4Nl0",
    "TCACA_code_028_NtpWi0jzXs",
    "TCACA_code_029_6wCGEWquYy",
    "TCACA_code_030_BjSt89qTvr",
];

fn first_value<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|key| value.get(*key))
}

fn parse_number(value: Option<&Value>) -> Option<f64> {
    match value {
        Some(Value::Number(number)) => number.as_f64(),
        Some(Value::String(text)) => text.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn first_number(value: &Value, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|key| parse_number(value.get(*key)))
}

/// 腾讯 billing 接口返回的**墙钟**时区：固定 UTC+8，**与运行机器的时区无关**。
///
/// 依据：上游参照实现用 `time.ParseInLocation(layout, s, UTC+8)` 解析套餐到期时间；
/// 管理端实现（`ithtelab/workbuddy-manager`）在注释里同样明确记录
/// 「腾讯给的是 UTC+8 墙钟，与容器时区无关 —— 必须显式带 +08:00 解析」，
/// 并指出按本机时区解析会让到期时刻整体偏移数小时、倒计时跟着错。
const CN_WALLCLOCK_UTC_OFFSET_SECONDS: i64 = 8 * 3600;

/// 把腾讯返回的「UTC+8 墙钟」无时区时间转成绝对毫秒时间戳。
///
/// 做法：先按 UTC 解释拿到中间值，再减去 8 小时偏移 —— 等价于把它当作 `+08:00`
/// 时刻解析，但**不受本机时区影响**。
///
/// 相对 `Local.from_local_datetime` 另有一个好处：固定偏移没有夏令时跳变，
/// 不会出现「DST 缺口那一小时解析出 `None`」的静默丢失。
fn cn_wallclock_to_epoch_ms(naive: NaiveDateTime) -> i64 {
    naive.and_utc().timestamp_millis() - CN_WALLCLOCK_UTC_OFFSET_SECONDS * 1000
}

fn parse_timestamp_ms(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    if let Some(number) = parse_number(Some(value)) {
        let millis = if number.abs() < 10_000_000_000.0 {
            number * 1000.0
        } else {
            number
        };
        return Some(millis.round() as i64);
    }

    let text = value.as_str()?.trim();
    if text.is_empty() {
        return None;
    }

    // 带显式时区的形态原样采信（它自带偏移，与本机时区无关）。
    if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(text) {
        return Some(parsed.timestamp_millis());
    }
    // 以下三种都**不带时区**，按腾讯的 UTC+8 墙钟解释，见上方常量说明。
    if let Ok(parsed) = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S") {
        return Some(cn_wallclock_to_epoch_ms(parsed));
    }
    if let Ok(parsed) = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S%.f") {
        return Some(cn_wallclock_to_epoch_ms(parsed));
    }
    NaiveDate::parse_from_str(text, "%Y-%m-%d")
        .ok()
        .and_then(|date| date.and_hms_opt(23, 59, 59))
        .map(cn_wallclock_to_epoch_ms)
}

/// 到期时刻：取所有候选时间字段里**最早的非空值**。
///
/// 不能按字段优先级取「第一个存在的时间字段」（issue #51 的根因）：这些字段语义不同，
///
/// - `DeductionEndTime` 是**扣减窗口结束**，即包体层面的长期失效时刻
///   （实测恒等于 `CreateTime` + 8 年 3 个月）；
/// - `CycleEndTime` 才是**本周期额度的到期时刻**（额度每月重发，落在当月月底 23:59:59）；
/// - `ExpiredTime` 是包体显式失效时间，空串表示未设。
///
/// 按优先级取值会把 `CodeBuddy个人体验版` 判成 2034/2035 年才过期，界面上显示成
/// 「01-13 02:33」这种与当月月底无关的读数。裂变包 / 权益包两类恰好两个字段逐条相等，
/// 所以缺陷只在个人体验版上暴露 —— 也因此「取最早」对那两类是零影响。
///
/// 取最早值的语义：剩余额度在**最早**那个时刻之后都不再可用，它就是真实到期点。
fn earliest_timestamp_ms(raw: &Value, keys: &[&str]) -> Option<i64> {
    keys.iter()
        .filter_map(|key| parse_timestamp_ms(raw.get(*key)))
        .min()
}

fn value_at_path<'a>(mut current: &'a Value, path: &[&str]) -> Option<&'a Value> {
    for key in path {
        current = current.get(*key)?;
    }
    Some(current)
}

fn resource_accounts(response: &Value) -> Vec<&Value> {
    let paths: &[&[&str]] = &[
        &["data", "Accounts"],
        &["data", "data", "Accounts"],
        &["data", "Response", "Data", "Accounts"],
        &["data", "data", "Response", "Data", "Accounts"],
        &["data", "accounts"],
        &["data", "data", "accounts"],
    ];

    for path in paths {
        if let Some(items) = value_at_path(response, path).and_then(Value::as_array) {
            return items.iter().collect();
        }
    }
    Vec::new()
}

fn resource_packages(response: &Value) -> Vec<&Value> {
    let paths: &[&[&str]] = &[
        &["data", "Packages"],
        &["data", "data", "Packages"],
        &["data", "Response", "Data", "Packages"],
        &["data", "data", "Response", "Data", "Packages"],
        &["data", "packages"],
        &["data", "data", "packages"],
    ];

    for path in paths {
        if let Some(items) = value_at_path(response, path).and_then(Value::as_array) {
            return items.iter().collect();
        }
    }
    Vec::new()
}

fn has_resource_accounts(response: &Value) -> bool {
    let paths: &[&[&str]] = &[
        &["data", "Accounts"],
        &["data", "data", "Accounts"],
        &["data", "Response", "Data", "Accounts"],
        &["data", "data", "Response", "Data", "Accounts"],
        &["data", "accounts"],
        &["data", "data", "accounts"],
    ];
    paths.iter().any(|path| {
        value_at_path(response, path)
            .and_then(Value::as_array)
            .is_some()
    })
}

fn has_resource_packages(response: &Value) -> bool {
    let paths: &[&[&str]] = &[
        &["data", "Packages"],
        &["data", "data", "Packages"],
        &["data", "Response", "Data", "Packages"],
        &["data", "data", "Response", "Data", "Packages"],
        &["data", "packages"],
        &["data", "data", "packages"],
    ];
    paths.iter().any(|path| {
        value_at_path(response, path)
            .and_then(Value::as_array)
            .is_some()
    })
}

fn resource_summary(raw: &Value, now: i64) -> Value {
    let slice = first_value(raw, &["SlicePeriodUsageDetails", "slicePeriodUsageDetails"])
        .and_then(Value::as_array)
        .and_then(|items| items.first());
    let total_keys = [
        "CycleCapacitySizePrecise",
        "CycleCapacitySize",
        "CycleTotalCapacity",
        "CapacitySizePrecise",
        "CapacitySize",
        "SlicePeriodCapacitySizePrecise",
        "SlicePeriodCapacitySize",
    ];
    let remaining_keys = [
        "CycleCapacityRemainPrecise",
        "CycleCapacityRemain",
        "CycleRemainCapacity",
        "CapacityRemainPrecise",
        "CapacityRemain",
        "SlicePeriodCapacityRemainPrecise",
        "SlicePeriodCapacityRemain",
    ];
    let used_keys = [
        "CycleCapacityUsedPrecise",
        "CycleCapacityUsed",
        "CycleUsedCapacity",
        "CapacityUsedPrecise",
        "CapacityUsed",
        "SlicePeriodCapacityUsedPrecise",
        "SlicePeriodCapacityUsed",
    ];
    let raw_total = first_number(raw, &total_keys)
        .or_else(|| slice.and_then(|value| first_number(value, &total_keys)));
    let raw_remaining = first_number(raw, &remaining_keys)
        .or_else(|| slice.and_then(|value| first_number(value, &remaining_keys)));
    let raw_used = first_number(raw, &used_keys)
        .or_else(|| slice.and_then(|value| first_number(value, &used_keys)));
    let total = raw_total
        .or_else(|| {
            raw_remaining
                .zip(raw_used)
                .map(|(remaining, used)| remaining + used)
        })
        .or(raw_remaining)
        .or(raw_used)
        .unwrap_or(0.0)
        .max(0.0);
    let remaining = raw_remaining
        .unwrap_or_else(|| (total - raw_used.unwrap_or(0.0)).max(0.0))
        .max(0.0);
    let used = raw_used
        .unwrap_or_else(|| (total - remaining).max(0.0))
        .max(0.0);
    let expire_at = earliest_timestamp_ms(
        raw,
        &[
            "DeductionEndTime",
            "deductionEndTime",
            "ExpiredTime",
            "expiredTime",
            "CycleEndTime",
            "cycleEndTime",
        ],
    );
    let expired = expire_at.map(|value| value <= now).unwrap_or(false);
    let expiring_soon = expire_at
        .map(|value| value > now && value - now <= EXPIRING_SOON_DAYS * 24 * 3600 * 1000)
        .unwrap_or(false);
    let status = first_value(raw, &["Status", "status"])
        .and_then(|value| parse_number(Some(value)))
        .map(|value| value as i64);

    json!({
        "packageCode": first_value(raw, &["PackageCode", "packageCode"]),
        "packageName": first_value(raw, &["PackageName", "packageName"]),
        "total": total,
        "remaining": remaining,
        "used": used,
        "status": status,
        "expireAt": expire_at,
        "expired": expired,
        "expiringSoon": expiring_soon,
    })
}

/// 账号所属企业 ID —— 只有企业席位（含教育公益版）账号非空。
fn enterprise_id(account: &Value) -> Option<&str> {
    ["enterpriseId", "enterprise_id"]
        .iter()
        .find_map(|key| account.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

/// 取出企业配额响应里的**载荷**，兼容 `data` 与 `data.data` 两种包层。
///
/// 上游网页端自己就写了 `m.data?.data || m.data`，说明两种形状都在线上跑。
/// 只认带 `limitNum` 的那一层：`data` 层若存在却没有 `limitNum`，说明它是包层而非载荷。
fn enterprise_usage_payload(response: &Value) -> Option<&Value> {
    let data = response.get("data")?;
    let inner = data.get("data").unwrap_or(data);
    ["limitNum", "LimitNum"]
        .iter()
        .any(|key| inner.get(*key).is_some())
        .then_some(inner)
}

/// 把企业月度配额折成一条与个人资源包同形的资源摘要，复用既有聚合 / 展示链路。
///
/// 口径转换是本函数唯一的实质工作：
/// - `credit` 是**已用**额度，剩余 = `limitNum - credit`（依据见 [`ENTERPRISE_USER_USAGE_PATH`]）；
/// - 到期时刻取 `cycleEndTime`（当月月底 23:59:59，UTC+8 墙钟）。
///
/// `limitNum <= 0` 返回 `None`：没有配额就没有可展示的东西，调用方应继续走失败分支。
fn enterprise_usage_resource(response: &Value, now: i64) -> Option<Value> {
    let payload = enterprise_usage_payload(response)?;
    let total = first_number(payload, &["limitNum", "LimitNum"])?;
    let used = first_number(payload, &["credit", "Credit"])?;
    if !total.is_finite() || !used.is_finite() || total <= 0.0 {
        return None;
    }
    let used = used.max(0.0);
    let remaining = (total - used).max(0.0);
    let expire_at = earliest_timestamp_ms(payload, &["cycleEndTime", "CycleEndTime"]);
    let expired = expire_at.map(|value| value <= now).unwrap_or(false);
    let expiring_soon = expire_at
        .map(|value| value > now && value - now <= EXPIRING_SOON_DAYS * 24 * 3600 * 1000)
        .unwrap_or(false);
    let package_name = first_value(payload, &["packageName", "PackageName"])
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or("企业月度配额");

    Some(json!({
        "packageCode": "enterprise_monthly_quota",
        "packageName": package_name,
        "total": total,
        "remaining": remaining,
        "used": used.min(total),
        "status": 0,
        "expireAt": expire_at,
        "expired": expired,
        "expiringSoon": expiring_soon,
    }))
}

/// 上游把「会话已被吊销」与「token 过期」报成同一个 401，但用户的下一步完全不同：
///
/// - **过期**：等下一次自动刷新即可（`ensure_fresh_token_for` 会处理）；
/// - **吊销**（refresh token 被服务端作废，例如本机客户端登录了别的会话）：
///   刷新**永远**不会成功，只能从本机导入或重新登录。
///
/// 判据取上游业务码 12153 与 `invalid_grant: refresh token revoked` 文案 —— #246 的现场
/// 就是「本地 expiresAt 还有 27 天，服务端已吊销」，光看到期时间永远发现不了。
fn is_session_revoked(response: &Value) -> bool {
    if response_code(response) == Some(12153) {
        return true;
    }
    let text = response_error_text(response).to_lowercase();
    text.contains("invalid_grant") || text.contains("refresh token revoked")
}

/// 上游响应里的可读文案（message / msg / data.message / data.msg 四选一）。
fn response_error_text(response: &Value) -> String {
    let nested = response.get("data").filter(|value| value.is_object());
    response
        .get("message")
        .or_else(|| response.get("msg"))
        .or_else(|| nested.and_then(|value| value.get("message")))
        .or_else(|| nested.and_then(|value| value.get("msg")))
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .to_string()
}

/// 凭据被拒时给用户**能照做**的中文文案，不再回显 openresty / APISIX 的整页标题。
///
/// issue #246：卡片原本直接显示「服务端返回 HTML 错误页：401 Authorization Required」，
/// 用户既不知道发生了什么，也不知道该点哪里。这里按「能不能自愈」分两档：
///
/// - 吊销 ⇒ 只能导入 / 重新登录（刷新无效）；
/// - 其余 401/403 ⇒ 提示重新登录或从本机导入。
fn unauthorized_user_message(revoked: bool) -> String {
    if revoked {
        "该账号的登录会话已被服务端吊销（本地显示的到期时间不再可信）。下一步：在 WorkBuddy 客户端里确认登录同一账号后，用「从客户端导入」覆盖该条目；或直接重新扫码登录。自动续期无法恢复这种状态。"
            .to_string()
    } else {
        "该账号的登录凭据被服务端拒绝。下一步：重新登录该账号，或用「从客户端导入」覆盖成本机客户端当前的登录态。"
            .to_string()
    }
}

fn response_error(response: &Value) -> String {
    let code = response_code(response).unwrap_or(-1);
    let revoked = is_session_revoked(response);
    if code == 401 || code == 403 || revoked {
        return unauthorized_user_message(revoked);
    }
    let message = response_error_text(response);
    if message.trim().is_empty() {
        format!("积分查询失败（code={code}）")
    } else {
        message.chars().take(160).collect::<String>()
    }
}

fn response_code(response: &Value) -> Option<i64> {
    fn parse_code(value: &Value) -> Option<i64> {
        value.as_i64().or_else(|| {
            value
                .as_str()
                .and_then(|text| text.trim().parse::<i64>().ok())
        })
    }
    response
        .get("code")
        .and_then(parse_code)
        .or_else(|| response.get("data")?.get("code").and_then(parse_code))
}

fn is_success(response: &Value) -> bool {
    if !response.is_object() {
        return false;
    }
    match response_code(response) {
        Some(0) | Some(200) => true,
        Some(_) => false,
        None => {
            response.get("data").is_some()
                && response.get("ok").and_then(Value::as_bool) != Some(false)
                && response.get("success").and_then(Value::as_bool) != Some(false)
        }
    }
}

fn is_unauthorized(response: &Value) -> bool {
    let code = response_code(response).unwrap_or(-1);
    // 网关 WAF 10085 是客户端指纹拦截，不是 token 过期；刷新无效。
    if code == 10085 {
        return false;
    }
    if code == 401 || code == 403 {
        return true;
    }
    let message = response
        .get("message")
        .or_else(|| response.get("msg"))
        .or_else(|| response.get("data").and_then(|value| value.get("message")))
        .or_else(|| response.get("data").and_then(|value| value.get("msg")))
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .to_lowercase();
    ["unauthorized", "401", "登录", "失效", "过期", "token"]
        .iter()
        .any(|keyword| message.contains(keyword))
}

#[cfg(test)]
fn is_transport_error(response: &Value) -> bool {
    response_code(response) == Some(-1)
        && response
            .get("message")
            .and_then(Value::as_str)
            .is_some_and(|message| !message.trim().is_empty())
}

/// 发起需要账号身份的 JSON POST 请求（CN 薄包装）。
///
/// ⚠️ **跨 region 场景禁止使用本函数**，一律用 [`authenticated_post_for`]。
///
/// 本函数写死 `Region::Cn`，而这条链路在 token 陈旧时会
/// **刷新账号并把结果写回该 region 的账号库**（`upsert_account_for`）。
/// 拿它处理 global 账号的后果不是"请求打错域"这么轻，而是
/// **global 账号被写进 `accounts.json`（CN 账号库）** ——
/// `official_usage` 模块就这么踩过一次（Global 统计视图串出 global 账号，
/// 违反 PRD G1「两版互不污染」）。生产代码已无调用点，保留仅为 CN 语义入口。
pub async fn authenticated_post(account: &Value, url: &str, body: Value) -> Value {
    authenticated_post_for(Region::Cn, account, url, body).await
}

/// 按 region 发起需要账号身份的 JSON POST 请求。
///
/// 资源查询和官方用量查询必须共用这条链路：先按现有惰性策略保证 token
/// 新鲜，遇到未授权时使用 refresh token 重试一次。调用方只拿到上游 JSON，
/// 不会把认证字段拼进返回值。
pub async fn authenticated_post_for(
    region: Region,
    account: &Value,
    url: &str,
    body: Value,
) -> Value {
    // 加密信封凭据短路：不发空 Bearer，也不进入刷新重试链路（上游 PR #95 的同款处理）。
    // 放在 `ensure_fresh_token_for` **之前**：信封 `refresh_token` 本来就刷不动
    // （`as_str()` 取不到值 ⇒ 刷新链路会自己报「需重新登录」），先拦住能省一次无谓请求。
    if let Some(err) = envelope_token_error(account) {
        return json!({"code": -2, "message": err});
    }
    let config = load_checkin_config();
    // 官方用量统计等后台取数走 Automatic：暂停自动任务的账号不惰性换票（issue #332）。
    let working_account =
        ensure_fresh_token_for(region, account.clone(), &config, RefreshTrigger::Automatic).await;
    if let Some(error) = working_account
        .get("refresh_store_error")
        .and_then(Value::as_str)
    {
        return json!({"code": -3, "reason": "refresh_store_error", "message": error});
    }
    post_with_account(region, &working_account, url, body).await
}

async fn post_with_account(region: Region, account: &Value, url: &str, body: Value) -> Value {
    post_with_account_tenant_policy(region, account, url, body, true).await
}

/// Enterprise usage is scoped by the bearer token on the server. Keep client-supplied tenant
/// identifiers out of this request so account metadata cannot select another tenant's usage.
async fn post_with_account_tenant_policy(
    region: Region,
    account: &Value,
    url: &str,
    body: Value,
    include_tenant_headers: bool,
) -> Value {
    let uid = account.get("uid").and_then(Value::as_str).unwrap_or("");
    let _risk_permit = match crate::modules::risk_control::admit_platform_request(
        "workbuddy",
        region.as_str(),
        uid,
    )
    .await
    {
        Ok(permit) => permit,
        Err(error) => return json!({"code": -3, "message": format!("风控准入拦截：{error}")}),
    };
    let headers = resource_auth_headers(account, request_origin(url), include_tenant_headers);
    // POST 结果不确定时不自动重放；账号共用网关出口，不读取旧账号代理映射。
    let response = http_request(url, "POST", Some(body), Some(&headers)).await;
    let code = response.get("code").and_then(Value::as_i64).unwrap_or(-1);
    let reason = response
        .get("message")
        .or_else(|| response.get("msg"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let _ = crate::modules::risk_control::record_platform_response(
        "workbuddy",
        region.as_str(),
        uid,
        code,
        reason,
    );
    response
}

fn request_origin(url: &str) -> &'static str {
    if url.starts_with(WORKBUDDY_WEB_ENDPOINT) {
        WORKBUDDY_WEB_ENDPOINT
    } else {
        WORKBUDDY_API_ENDPOINT
    }
}

fn resource_auth_headers(
    account: &Value,
    origin: &str,
    include_tenant_headers: bool,
) -> std::collections::HashMap<String, String> {
    let mut headers = build_auth_headers(account);
    if !include_tenant_headers {
        headers.remove("X-Enterprise-Id");
        headers.remove("X-Tenant-Id");
    }
    // WorkBuddy 用户中心的 Axios 拦截器始终携带该头。桌面端使用同一组
    // billing 接口时也保持一致，避免网关把请求当成未知客户端。
    headers.insert("X-Client-Platform".to_string(), "web".to_string());
    headers.insert(
        "Accept".to_string(),
        "application/json, text/plain, */*".to_string(),
    );
    headers.insert("Origin".to_string(), origin.to_string());
    headers.insert(
        "Referer".to_string(),
        format!("{origin}/profile/plans-usage"),
    );
    headers
}

fn paid_packages_body() -> Value {
    json!({
        "PageNumber": 1,
        "PageSize": 200,
        "Status": [0, 3],
        "PackageCodes": PAID_PACKAGE_CODES,
        "NeedRenewInfo": true,
    })
}

fn free_packages_body() -> Value {
    let now = Local::now();
    let start = now
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .unwrap_or(now.naive_local());
    let end = now
        .date_naive()
        .and_hms_opt(23, 59, 59)
        .unwrap_or(now.naive_local());
    json!({
        "PageNumber": 1,
        "PageSize": 200,
        "Status": [0, 3],
        "SlicePeriodStartTime": start.format("%Y-%m-%d %H:%M:%S").to_string(),
        "SlicePeriodEndTime": end.format("%Y-%m-%d %H:%M:%S").to_string(),
        "PackageCodes": FREE_PACKAGE_CODES,
    })
}

fn new_resource_endpoint(account: &Value) -> &'static str {
    // 官网脚本使用相对路径，实际请求的是当前登录 origin。账号库中的 CN
    // OAuth token 默认签发给 www.codebuddy.cn；若把它固定发往
    // www.workbuddy.cn，令牌域和 X-Domain 会不一致并被网关拒绝。
    // 这里只在两个已知官方 origin 间选择，不允许账号数据拼出任意主机。
    match account
        .get("domain")
        .and_then(Value::as_str)
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("workbuddy.cn") | Some("www.workbuddy.cn") => WORKBUDDY_WEB_ENDPOINT,
        _ => WORKBUDDY_API_ENDPOINT,
    }
}

/// 按 region 选择资源查询 origin。
///
/// CN 复用既有域判定逻辑（保证零变化）；Global 使用该 region 的 billing 基址。
fn new_resource_endpoint_for(region: Region, account: &Value) -> &'static str {
    match region {
        Region::Cn => new_resource_endpoint(account),
        Region::Global => region_spec(region).billing_base,
    }
}

/// CN 资源 URL 拼接（旧签名，仅供单测使用）。
#[cfg(test)]
fn new_resource_url(account: &Value, path: &str) -> String {
    format!("{}{path}", new_resource_endpoint(account))
}

/// 按 region 拼资源 URL。
fn new_resource_url_for(region: Region, account: &Value, path: &str) -> String {
    format!("{}{path}", new_resource_endpoint_for(region, account))
}

struct NewResourceResponses {
    account: Value,
    summary: Value,
    paid: Value,
    free: Value,
    refresh_attempted: bool,
}

async fn retry_new_response_if_unauthorized(
    region: Region,
    account: &Value,
    response: Value,
    url: &str,
    body: Value,
) -> Value {
    if is_unauthorized(&response) {
        post_with_account(region, account, url, body).await
    } else {
        response
    }
}

/// 统一惰性刷新后并行请求三类新资源接口；若任一路返回未授权，只刷新一次，
/// 然后仅重试该分支，避免三个 future 同时刷新并覆盖账号库中的 token。
async fn fetch_new_resource_responses(region: Region, account: &Value) -> NewResourceResponses {
    let config = load_checkin_config();
    // 余额查询属于自动链路：暂停账号在公开入口已被短路（issue #332），这里再按
    // Automatic 兜一层，任何绕过入口的调用也不会提交暂停账号的 refresh token。
    let working_account =
        ensure_fresh_token_for(region, account.clone(), &config, RefreshTrigger::Automatic).await;
    if let Some(error) = working_account
        .get("refresh_store_error")
        .and_then(Value::as_str)
    {
        let error = json!({"code": -3, "reason": "refresh_store_error", "message": error});
        return NewResourceResponses {
            account: working_account,
            summary: error.clone(),
            paid: error.clone(),
            free: error,
            refresh_attempted: true,
        };
    }
    let summary_url = new_resource_url_for(region, &working_account, RESOURCE_SUMMARY_PATH);
    let paid_url = new_resource_url_for(region, &working_account, RESOURCE_PAID_PACKAGES_PATH);
    let free_url = new_resource_url_for(region, &working_account, RESOURCE_FREE_PACKAGES_PATH);
    let summary_body = json!({});
    let paid_body = paid_packages_body();
    let free_body = free_packages_body();
    let summary =
        post_with_account(region, &working_account, &summary_url, summary_body.clone()).await;
    let paid = post_with_account(region, &working_account, &paid_url, paid_body.clone()).await;
    let free = post_with_account(region, &working_account, &free_url, free_body.clone()).await;

    if !(is_unauthorized(&summary) || is_unauthorized(&paid) || is_unauthorized(&free)) {
        return NewResourceResponses {
            account: working_account,
            summary,
            paid,
            free,
            refresh_attempted: false,
        };
    }

    let can_refresh = working_account
        .get("refresh_token")
        .and_then(Value::as_str)
        .is_some_and(|token| !token.trim().is_empty());
    if !can_refresh {
        return NewResourceResponses {
            account: working_account,
            summary,
            paid,
            free,
            refresh_attempted: false,
        };
    }
    let refreshed =
        refresh_account_token_for(region, working_account, RefreshTrigger::Automatic).await;
    if let Some(error) = refreshed.get("refresh_store_error").and_then(Value::as_str) {
        let error = json!({"code": -3, "reason": "refresh_store_error", "message": error});
        return NewResourceResponses {
            account: refreshed,
            summary: error.clone(),
            paid: error.clone(),
            free: error,
            refresh_attempted: true,
        };
    }
    let (summary, paid, free) = tokio::join!(
        retry_new_response_if_unauthorized(region, &refreshed, summary, &summary_url, summary_body),
        retry_new_response_if_unauthorized(region, &refreshed, paid, &paid_url, paid_body),
        retry_new_response_if_unauthorized(region, &refreshed, free, &free_url, free_body),
    );
    NewResourceResponses {
        account: refreshed,
        summary,
        paid,
        free,
        refresh_attempted: true,
    }
}

async fn fetch_legacy_user_resource_for(region: Region, account: &Value) -> Value {
    let now = Local::now();
    let begin = now.format("%Y-%m-%d %H:%M:%S").to_string();
    let end = (now + chrono::Duration::days(365 * 101))
        .format("%Y-%m-%d %H:%M:%S")
        .to_string();
    let body = json!({
        "PageNumber": 1,
        "PageSize": 100,
        "ProductCode": PRODUCT_CODE,
        "Status": [0, 3],
        "PackageEndTimeRangeBegin": begin,
        "PackageEndTimeRangeEnd": end,
    });
    let url = format!("{}{USER_RESOURCE_PATH}", region_spec(region).billing_base);
    // 新接口编排已经统一执行过惰性刷新，并在任一路未授权时只刷新一次。
    // 旧接口回退必须直接复用该账号，不能重新进入 authenticated_post，
    // 否则可能重复刷新并用旧 refresh token 覆盖刚落盘的新 token。
    post_with_account(region, account, &url, body).await
}

/// 请求企业/教育公益版席位账号的月度配额。
///
/// 空 body；服务端按 Bearer 凭证推导所属企业，故意不发送账号资料中的企业 / tenant ID。
async fn fetch_enterprise_user_usage_for(region: Region, account: &Value) -> Value {
    let url = format!(
        "{}{ENTERPRISE_USER_USAGE_PATH}",
        new_resource_endpoint_for(region, account)
    );
    post_with_account_tenant_policy(region, account, &url, json!({}), false).await
}

/// 取企业月度配额并折成一条资源；条件不满足时返回 `None`，由调用方决定后续语义。
///
/// 覆盖两种「个人资源为空」的场景：三条新接口返回空包（还没走到旧接口就先命中），
/// 以及旧接口也返回空（走到函数末尾的兜底）。
async fn try_enterprise_quota_resource(region: Region, account: &Value, now: i64) -> Option<Value> {
    if region != Region::Cn || enterprise_id(account).is_none() {
        return None;
    }
    let usage = fetch_enterprise_user_usage_for(region, account).await;
    if !is_success(&usage) {
        return None;
    }
    enterprise_usage_resource(&usage, now)
}

/// 个人资源为空时，是否该再探一次企业月度配额。
///
/// 判据只看账号带不带 `enterpriseId`，**不看响应内容**：个人账号带上企业 ID 去请求
/// 同样返回 200 和 `limitNum`（只是 `credit=0`），从响应反推会把个人账号误判成企业账号。
/// 个人账号返回 false，保持「空包即无额度」的原语义，也不多发请求。
fn should_probe_enterprise_quota(resources: &[Value], account: &Value) -> bool {
    resources.is_empty() && enterprise_id(account).is_some()
}

fn merge_resources(summary_resources: Vec<Value>, detail_resources: Vec<Value>) -> Vec<Value> {
    let detail_codes: HashSet<String> = detail_resources
        .iter()
        .filter_map(|resource| {
            first_value(resource, &["packageCode", "PackageCode"])
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    let mut resources = detail_resources;
    resources.extend(summary_resources.into_iter().filter(|resource| {
        first_value(resource, &["packageCode", "PackageCode"])
            .and_then(Value::as_str)
            .map(|code| !detail_codes.contains(code))
            .unwrap_or(true)
    }));
    resources
}

fn normalized_new_resources(
    summary_response: &Value,
    paid_response: &Value,
    free_response: &Value,
    now: i64,
) -> Option<Vec<Value>> {
    let summary_ok = is_success(summary_response) && has_resource_packages(summary_response);
    let paid_ok = is_success(paid_response) && has_resource_accounts(paid_response);
    let free_ok = is_success(free_response) && has_resource_accounts(free_response);
    if !(summary_ok || paid_ok || free_ok) {
        return None;
    }

    let summary_resources: Vec<Value> = if summary_ok {
        resource_packages(summary_response)
            .into_iter()
            .map(|resource| resource_summary(resource, now))
            .collect()
    } else {
        Vec::new()
    };
    let mut detail_resources = Vec::new();
    if paid_ok {
        detail_resources.extend(
            resource_accounts(paid_response)
                .into_iter()
                .map(|resource| resource_summary(resource, now)),
        );
    }
    if free_ok {
        detail_resources.extend(
            resource_accounts(free_response)
                .into_iter()
                .map(|resource| resource_summary(resource, now)),
        );
    }
    // summary 成功时，它的 `Packages` 列表就是当前套餐**真正生效**的资源集合；
    // 明细接口（尤其 free-packages）会把已经不适用的历史包也一起返回 —— 实测
    // 标准版账号的明细里仍带着 500 分的「个人体验版」包（TCACA_code_008），
    // 而 summary 的 `Packages` / `CreditGroups` / `TotalCredits` 都不含它。
    // `merge_resources` 只按 packageCode 去重，挡不住「只在明细里」的包
    // ⇒ 被计入可用积分，显示比官方多 500、余额曲线整体抬高、网关选号加权也跟着偏。
    // 故 summary 可读且列了包时，以它的 packageCode 为白名单过滤明细；
    // 缺 packageCode 的条目不参与判定（保留，与 `merge_resources` 的 `unwrap_or(true)` 同口径）。
    if summary_ok && !summary_resources.is_empty() {
        let active_codes: HashSet<&str> = summary_resources
            .iter()
            .filter_map(|resource| resource.get("packageCode").and_then(Value::as_str))
            .collect();
        if !active_codes.is_empty() {
            detail_resources.retain(|resource| {
                resource
                    .get("packageCode")
                    .and_then(Value::as_str)
                    .map(|code| active_codes.contains(code))
                    .unwrap_or(true)
            });
        }
    }
    Some(merge_resources(summary_resources, detail_resources))
}

fn credit_result(account: &Value, resources: Vec<Value>, now: i64) -> Value {
    /* ★ 可用口径：已过期包的额度**不再计入** `totalRemaining` / `totalCapacity`。
    过期积分不能再用，计进去会让「还剩多少」偏大，也会与逐包明细（前端剔掉过期包）
    对不上 —— 同一屏的「共剩」和明细合计必须是同一个数。浪费掉的量仍单独由
    `expiredRemaining` 报告，两者相加才是「原始总量」。

    ⚠️ 快照落盘（下方 `record_snapshot`）用的是这两个值 ⇒ 2026-11-09 之前的历史快照
    是旧口径（含过期）。跨这条边界时余额曲线会出现一个台阶，属于已知的预期代价。 */
    let live_resources: Vec<&Value> = resources
        .iter()
        .filter(|resource| resource.get("expired").and_then(Value::as_bool) != Some(true))
        .collect();
    let total_remaining: f64 = live_resources
        .iter()
        .filter_map(|resource| resource.get("remaining").and_then(|value| value.as_f64()))
        .sum();
    let total_capacity: f64 = live_resources
        .iter()
        .filter_map(|resource| resource.get("total").and_then(|value| value.as_f64()))
        .sum();
    let soonest_expire_at = resources
        .iter()
        .filter(|resource| {
            resource
                .get("remaining")
                .and_then(|value| value.as_f64())
                .unwrap_or(0.0)
                > 0.0
        })
        .filter_map(|resource| resource.get("expireAt").and_then(|value| value.as_i64()))
        .min();
    let expiring_soon = resources.iter().any(|resource| {
        resource
            .get("expiringSoon")
            .and_then(|value| value.as_bool())
            == Some(true)
            && resource
                .get("remaining")
                .and_then(|value| value.as_f64())
                .unwrap_or(0.0)
                > 0.0
    });
    let expired = resources.iter().any(|resource| {
        resource.get("expired").and_then(|value| value.as_bool()) == Some(true)
            && resource
                .get("remaining")
                .and_then(|value| value.as_f64())
                .unwrap_or(0.0)
                > 0.0
    });
    let expiring_soon_remaining: f64 = resources
        .iter()
        .filter(|resource| {
            resource
                .get("expiringSoon")
                .and_then(|value| value.as_bool())
                == Some(true)
        })
        .filter_map(|resource| resource.get("remaining").and_then(|value| value.as_f64()))
        .sum();
    let expired_remaining: f64 = resources
        .iter()
        .filter(|resource| resource.get("expired").and_then(|value| value.as_bool()) == Some(true))
        .filter_map(|resource| resource.get("remaining").and_then(|value| value.as_f64()))
        .sum();
    let account_id = account.get("id").cloned().unwrap_or(Value::Null);
    let account_name = account_display_name(account);
    if let Some(account_id) = account_id.as_str() {
        let _ = credit_usage::record_snapshot(
            account_id,
            &account_name,
            total_capacity,
            total_remaining,
        );
    }

    json!({
        "ok": true,
        "accountId": account_id,
        "accountName": account_name,
        "updatedAt": now,
        "totalCapacity": total_capacity,
        "totalRemaining": total_remaining,
        "expiringSoonRemaining": expiring_soon_remaining,
        "expiredRemaining": expired_remaining,
        "soonestExpireAt": soonest_expire_at,
        "expiringSoon": expiring_soon,
        "expired": expired,
        "resources": resources,
    })
}

/// 查询单账号的积分资源及到期时间（CN）。
pub async fn get_credit_expiry(account: &Value) -> Value {
    get_credit_expiry_for(Region::Cn, account).await
}

/// 给账号落「会话已被吊销」标记（issue #246 / 总览 #247）。
///
/// ## 为什么只读路径也要落盘
///
/// `get_credit_expiry_for` 本来不该改账号库。但「服务端明确拒绝了这个账号的凭据」
/// 是一个**确定的失败态**：不落标记时，卡片徽章不变红，而卡片上那句话写着
/// 「会话已被吊销」—— 同一个账号，两个地方说着矛盾的话。
///
/// ## 防抖（与保活路径同款）
///
/// 积分查询是**只读路径**，用户点一下卡片就跑一次。若每次都写库，就是「点一次卡片
/// 写一次全库」，`updatedAt` 也会一直跳。所以：标记已为 true **且原因相同**才跳过；
/// 原因变了仍要更新（从「刷新失败」变成「会话被吊销」，用户该看到的提示不一样）。
///
/// ## 为什么按 id 重读而不是 upsert 传进来的快照
///
/// 调用方传的 `account` 可能已过期；直接 upsert 会把并发的其它更新
/// （例如刚落盘的新 `access_token`）覆盖回去。
fn mark_session_revoked(region: Region, account: &Value) {
    let reason = SESSION_REVOKED_REASON;
    let already = account.get("needs_relogin").and_then(Value::as_bool) == Some(true)
        && account.get("needs_relogin_reason").and_then(Value::as_str) == Some(reason);
    if already {
        return;
    }
    let Some(id) = account
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
    else {
        return;
    };
    let Some(mut stored) = crate::modules::account::find_account_for(region, id) else {
        return;
    };
    stored["needs_relogin"] = json!(true);
    stored["needs_relogin_reason"] = json!(reason);
    let _ = crate::modules::account::update_existing_account_for(region, &stored);
}

/// 失败结果的**机器可读**原因：登录会话已被服务端吊销（refresh token 失效）。
///
/// issue #246 的现场：本地 `expiresAt` 还有 27 天，服务端却 401 —— 「过期时间」
/// 这条线索永远发现不了吊销，只能靠业务码 12153 / `invalid_grant` 判。
///
/// 前端拿它决定要不要把「从本机导入 / 重新登录」这个出口摆在卡片上。
/// ⚠️ 与 [`ENCRYPTED_CREDENTIAL_REASON`] 同守一条契约：判据是**这个字段**，不是中文文案。
pub const SESSION_REVOKED_REASON: &str = "session_revoked";

/// 失败结果的**机器可读**原因：凭据被服务端拒绝，但**不是**吊销（普通 401/403）。
///
/// 与 [`SESSION_REVOKED_REASON`] 分开是因为下一步不同：这一类刷新有可能自愈，
/// 界面不必催着用户重新登录。
pub const UNAUTHORIZED_REASON: &str = "unauthorized";

/// 失败结果的**机器可读**原因：凭据是客户端 5.6 的加密信封（我方解不开）。
///
/// 前端拿它决定要不要在错误旁边挂「用 OAuth 扫码添加」按钮。
/// ⚠️ 这不是给用户看的文案 —— 展示文案是同一个结果里的 `error` 字段；
/// 它是**契约常量**，改值必须同步前端（`src/lib/types.ts` 的 `CreditExpiry.reason`
/// 与两处 `=== "encrypted_credential"` 比较）。
pub const ENCRYPTED_CREDENTIAL_REASON: &str = "encrypted_credential";

/// 失败结果的**机器可读**原因：账号已暂停自动任务，余额查询被跳过（issue #332）。
///
/// 与 [`ENCRYPTED_CREDENTIAL_REASON`] 同守一条契约：前端按 `reason` 字段判断，
/// 不解析中文文案。暂停账号的余额一律显示为「未知 / 已暂停」，**不是**红色错误，
/// 更不是假的 0。
///
/// 为什么必须在余额查询入口就短路：账号页打开（`ensureCredits`）与自动轮询
/// （`useCreditAutoRefresh`）都会对全部账号发起余额查询，而查询链路的
/// `ensure_fresh_token_for`（惰性换票）与 401 兜底 `refresh_account_token_for`
/// 会直接提交该账号的 refresh token。暂停账号的库内代次往往落后于客户端活会话
/// （#313 的回捕缺口），一提交就撞 12153 reuse detection，把整族令牌判死。
/// 与网关后台取数器（`credits_refresh.rs`）同一口径：返回未知、绝不写假数据、
/// 不发探测、不发刷新。
pub const AUTOMATION_PAUSED_REASON: &str = "automation_paused";

/// 按 region 查询单账号的积分资源及到期时间。
pub async fn get_credit_expiry_for(region: Region, account: &Value) -> Value {
    // ★ 暂停自动任务的账号短路（issue #332）：在信封短路之前先拦，暂停状态下
    //   余额就是「未知」，连「凭据解不开」都不该催用户去处理。
    if automation_paused(account) {
        return json!({
            "ok": false,
            "accountId": account.get("id").cloned().unwrap_or(Value::Null),
            "accountName": account_display_name(account),
            "reason": AUTOMATION_PAUSED_REASON,
            "error": "已暂停自动任务，余额查询已跳过（恢复自动任务后再试）",
        });
    }

    // ★ 加密信封凭据短路（2026-09-24 用户截图：卡片上显示
    // `服务端返回 HTML 错误页：401 Authorization Required`）。
    //
    // 为什么这里必须单独拦一次：本函数走的是 `post_with_account`（三条新接口 + 旧接口回退
    // + 401 重试全都用它），**不是** `authenticated_post_for` —— 后者开头那道
    // `envelope_token_error` 拦不到这条路径。而 `post_with_account` 会把信封
    // 静默折成**空 `Bearer`** ⇒ 上游 401 ⇒ openresty 的整页 HTML 被回显给用户。
    //
    // 在公开入口拦一次即可覆盖下面所有分支；返回结构与函数末尾的失败分支保持同形，
    // 前端 `credit.error` 会直接显示这句可照做的中文提示。
    if let Some(err) = envelope_token_error(account) {
        return json!({
            "ok": false,
            "accountId": account.get("id").cloned().unwrap_or(Value::Null),
            "accountName": account_display_name(account),
            "error": err,
            // ★ 机器可读的失败原因：前端要在 `credit.error` 旁边挂「用 OAuth 扫码添加」
            // 这个出口按钮，判据**不能**去解析上面那句中文文案（文案一改，按钮静默消失）。
            // 常量由 [`ENCRYPTED_CREDENTIAL_REASON`] 给出，改值时两边一起改。
            "reason": ENCRYPTED_CREDENTIAL_REASON,
        });
    }

    let account_id = account.get("id").cloned().unwrap_or(Value::Null);
    let now = now_ms();
    let responses = fetch_new_resource_responses(region, account).await;
    if let Some(error) = responses
        .account
        .get("refresh_store_error")
        .and_then(Value::as_str)
    {
        return json!({
            "ok": false,
            "accountId": account.get("id").cloned().unwrap_or(Value::Null),
            "accountName": account_display_name(account),
            "reason": "refresh_store_error",
            "error": error,
        });
    }
    if let Some(resources) =
        normalized_new_resources(&responses.summary, &responses.paid, &responses.free, now)
    {
        // ★ 空包不是终点 —— 第一版就死在这次提前 return 上。
        //
        // `has_resource_packages` 对 `{"Packages":[]}` 判 true ⇒ 企业 / 教育公益版账号
        // 拿到的是 `Some(vec![])`，在这里直接返回一个「0 额度」结果，下面那段企业配额
        // 兜底永远执行不到，合并后编译出来照样显示 0。
        //
        // 个人账号保持原语义：空就是没有额度，不额外发请求。
        if should_probe_enterprise_quota(&resources, &responses.account) {
            if let Some(resource) =
                try_enterprise_quota_resource(region, &responses.account, now).await
            {
                return credit_result(account, vec![resource], now);
            }
        }
        return credit_result(account, resources, now);
    }

    // 旧接口回退必须复用三路请求已刷新过的账号，避免再次拿原始 refresh token
    // 发起第二次刷新并把刚落盘的新 token 覆盖成失效状态。
    let mut fallback_account = responses.account;
    let mut response = fetch_legacy_user_resource_for(region, &fallback_account).await;
    if is_unauthorized(&response)
        && !responses.refresh_attempted
        && !fallback_account
            .get("refresh_token")
            .and_then(Value::as_str)
            .unwrap_or("")
            .is_empty()
    {
        // 新接口没有触发过 401 刷新时，仍保留旧接口原有的一次重试能力；
        // 若新接口已刷新过，则禁止这里再次刷新，保证一次查询最多一次 401 refresh。
        // 同样是自动链路（issue #332）：暂停账号不提交 refresh token，宁可余额未知。
        fallback_account =
            refresh_account_token_for(region, fallback_account, RefreshTrigger::Automatic).await;
        if let Some(error) = fallback_account
            .get("refresh_store_error")
            .and_then(Value::as_str)
        {
            return json!({
                "ok": false,
                "accountId": account_id,
                "accountName": account_display_name(account),
                "reason": "refresh_store_error",
                "error": error,
            });
        }
        response = fetch_legacy_user_resource_for(region, &fallback_account).await;
    }
    if is_success(&response) && has_resource_accounts(&response) {
        let resources = resource_accounts(&response)
            .into_iter()
            .map(|resource| resource_summary(resource, now))
            .collect();
        return credit_result(account, resources, now);
    }

    // ★ 企业 / 教育公益版席位账号兜底（上游 issue #205「教师企业版读取不到积分」）。
    //
    // 这类账号（`type = "ultimate"` + `enterpriseId`）在个人资源体系里是**真空**：
    // summary/paid/free 三接口与旧 `get-user-resource` 都返回零包，于是卡片恒显示 0。
    // 额度只有企业月度配额接口测得到，所以放在最后一级 —— 任何有个人资源包的账号
    // 都在上面两个分支返回了，行为完全不变。
    //
    // 不在这里再做一次 401 刷新：`fallback_account` 来自 `fetch_new_resource_responses`，
    // 若三条新接口撞过 401 已经刷新并落盘，这里携带的就是新 token；
    // 再刷一次会重蹈「用旧 refresh token 覆盖新 token」的覆辙，而收益为零。
    if let Some(resource) = try_enterprise_quota_resource(region, &fallback_account, now).await {
        return credit_result(account, vec![resource], now);
    }

    let revoked = is_session_revoked(&response);
    if revoked {
        mark_session_revoked(region, account);
    }
    let mut failure = json!({
        "ok": false,
        "accountId": account_id,
        "accountName": account_display_name(account),
        "error": response_error(&response),
    });
    // ★ 机器可读原因（issue #246）：前端据此在错误旁边挂「从本机导入 / 重新登录」出口。
    //   与 `encrypted_credential` 同一个契约字段，判据**不得**退化成匹配中文文案。
    if revoked {
        failure["reason"] = json!(SESSION_REVOKED_REASON);
    } else if response_code(&response).is_some_and(|code| code == 401 || code == 403) {
        failure["reason"] = json!(UNAUTHORIZED_REASON);
    }
    failure
}

#[cfg(test)]
mod tests {
    /// ★ 回归 #247（最后一条技术债）：吊销时**落 needs_relogin**，原因变化时会更新。
    ///
    /// 为什么需要防抖：积分查询是**只读路径**，用户点一下卡片就跑一次。若每次都
    /// `upsert_account_for`，就是「点一次卡片写一次全库」，`updatedAt` 也会一直跳 ——
    /// 用户看到的是「什么都没做，账号库却在变」。
    ///
    /// 可证伪：删掉 `mark_session_revoked` 的 `already` 早退，最后一条断言仍会过
    /// （原因相同），但「原因不同必须更新」那条会抓出「无脑早退」的错实现 ——
    /// 两个方向都钉住，才不是只测了一半。
    #[test]
    fn revoked_session_is_marked_and_reason_updates() {
        let home = std::env::temp_dir().join(format!(
            "credits-revoked-mark-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).expect("创建隔离目录");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);
        let region = Region::Cn;

        let account = json!({ "id": "acct-r", "uid": "uid-r", "email": "r@x.y" });
        crate::modules::account::upsert_account_for(region, &account).expect("铺账号库");
        let initial = crate::modules::account::find_account_for(region, "acct-r").unwrap();
        assert!(
            initial.get("needs_relogin").is_none(),
            "前置：初始不应带标记: {initial}"
        );

        mark_session_revoked(region, &account);
        let stored = crate::modules::account::find_account_for(region, "acct-r").unwrap();
        assert_eq!(stored["needs_relogin"], json!(true), "吊销必须落标记");
        assert_eq!(
            stored["needs_relogin_reason"],
            json!(SESSION_REVOKED_REASON)
        );

        // 原因不同的历史标记 ⇒ 必须被改写成吊销原因（用户该看到的提示不一样）。
        let mut other = stored.clone();
        other["needs_relogin_reason"] = json!("刷新失败(code=1): boom");
        crate::modules::account::upsert_account_for(region, &other).unwrap();
        mark_session_revoked(region, &other);
        let updated = crate::modules::account::find_account_for(region, "acct-r").unwrap();
        assert_eq!(
            updated["needs_relogin_reason"],
            json!(SESSION_REVOKED_REASON),
            "原因不同时必须更新，否则用户看到的是过时提示"
        );

        let _ = std::fs::remove_dir_all(&home);
    }

    /// ★ 回归 #246：401 不得再回显 openresty / APISIX 的整页标题，必须给可操作的话。
    ///
    /// 现场（用户截图原话）：卡片上一行「服务端返回 HTML 错误页：401 Authorization Required」，
    /// 用户既不知道发生了什么，也不知道该点哪里 —— 这类文案等于没有文案。
    #[test]
    fn unauthorized_response_yields_actionable_chinese_message() {
        // 上游把 HTML 页折成了 code=401 + message，就是现场的形态。
        let response = json!({
            "code": 401,
            "message": "服务端返回 HTML 错误页：401 Authorization Required"
        });
        let error = response_error(&response);
        assert!(!error.contains("HTML"), "不得回显 HTML 字面量: {error}");
        assert!(
            !error.contains("Authorization Required"),
            "不得回显上游英文标题: {error}"
        );
        assert!(
            error.contains("重新登录") || error.contains("从客户端导入"),
            "必须给出下一步动作: {error}"
        );
    }

    /// ★ 回归 #246：12153 / invalid_grant 是「被吊销」，不是「过期」。
    ///
    /// 两种状态的下一步完全不同：过期可以等自动刷新，吊销刷一百次也不会成功。
    /// 本地 expiresAt 还有 27 天这条线索也永远发现不了吊销，所以必须看业务码。
    #[test]
    fn revoked_session_is_distinguished_from_plain_expiry() {
        let revoked = json!({
            "code": 12153,
            "message": "refresh token failed: idsvc token: invalid_grant: refresh token revoked"
        });
        assert!(is_session_revoked(&revoked));
        let error = response_error(&revoked);
        assert!(error.contains("吊销"), "必须点明是被吊销: {error}");
        assert!(
            error.contains("自动续期无法恢复"),
            "必须说清刷新救不回来，否则用户会一直点刷新: {error}"
        );

        // 反向：普通业务失败不得被误判成吊销。
        let plain = json!({"code": 500, "message": "服务端开小差了"});
        assert!(!is_session_revoked(&plain), "非 12153 不得判成吊销");
        assert_eq!(response_error(&plain), "服务端开小差了");
    }

    /// 既不是凭据问题、也没有文案 ⇒ 保留原来的「带 code」兜底，不要退化成空串。
    #[test]
    fn error_without_message_keeps_the_code_hint() {
        let error = response_error(&json!({"code": 5000}));
        assert!(error.contains("5000"), "无文案时必须带 code: {error}");
    }

    use super::*;

    fn approx(left: f64, right: f64) {
        assert!((left - right).abs() < 1e-9, "期望 {right}，实际 {left}");
    }

    /// 回归上游 issue #205「教师企业版读取不到积分」。
    ///
    /// 教师企业版（`type = "ultimate"` + `enterpriseId`）账号在个人资源三接口与旧接口上
    /// 都返回零包，额度只存在于企业月度配额接口。本用例固定「响应 → 资源摘要」的映射：
    /// `credit` 是**已用**，剩余必须由 `limitNum - credit` 得出。
    ///
    /// 样本的结构取自 2026-11-19 的真实响应（企业名 `WorkBuddy教育公益版`），数值仅作示例。
    ///
    /// 可证伪：把 `remaining` 写成 `credit`（误以为 credit 是剩余）⇒ 红。
    #[test]
    fn enterprise_quota_maps_credit_as_used() {
        let response = json!({
            "code": 0,
            "msg": "OK",
            "requestId": "00000000-0000-0000-0000-000000000000",
            "data": {
                "credit": 124.72,
                "cycleStartTime": "2026-11-01 00:00:00",
                "cycleEndTime": "2026-11-30 23:59:59",
                "limitNum": 2000,
                "cycleResetTime": "2026-12-01 00:00:00"
            }
        });
        let now = 1_700_000_000_000; // 2023-11，早于周期结束
        let resource = enterprise_usage_resource(&response, now).expect("应折成一条资源");

        approx(resource["total"].as_f64().unwrap(), 2000.0);
        approx(resource["used"].as_f64().unwrap(), 124.72);
        approx(resource["remaining"].as_f64().unwrap(), 1875.28);
        assert_eq!(resource["expired"], false);
        assert_eq!(resource["packageCode"], "enterprise_monthly_quota");
        // `cycleEndTime` 是 UTC+8 墙钟，必须按 +08:00 解释，不能按本机时区。
        let expected = chrono::DateTime::parse_from_rfc3339("2026-11-30T23:59:59+08:00")
            .unwrap()
            .timestamp_millis();
        assert_eq!(resource["expireAt"], expected);
    }

    /// 上游网页端自己写了 `m.data?.data || m.data`，两种包层都在线上跑，解析器都要认。
    #[test]
    fn enterprise_quota_accepts_nested_payload() {
        let response = json!({
            "code": 0,
            "data": {"data": {"credit": 0, "limitNum": 500, "cycleEndTime": "2026-12-31 23:59:59"}}
        });
        let resource = enterprise_usage_resource(&response, 0).expect("嵌套形状应可解析");
        approx(resource["remaining"].as_f64().unwrap(), 500.0);
        // now = 0（1970）远早于周期结束 ⇒ 未过期。
        assert_eq!(resource["expired"], false);
    }

    /// 没有配额的响应不能折成资源 —— 否则会把「查不到」伪装成「额度 0」，
    /// 调用方也就不会继续走失败分支。
    #[test]
    fn enterprise_quota_without_limit_yields_nothing() {
        let zero = json!({"code": 0, "data": {"credit": 0, "limitNum": 0}});
        assert!(enterprise_usage_resource(&zero, 0).is_none());
        let missing = json!({"code": 0, "data": {"credit": 5}});
        assert!(enterprise_usage_resource(&missing, 0).is_none());
        let failure = json!({"code": 10085, "msg": "请求不合法"});
        assert!(enterprise_usage_resource(&failure, 0).is_none());
    }

    /// 缺少已用额度时余额未知，不能把它当成 0 已用并显示满额。
    #[test]
    fn enterprise_quota_missing_credit_is_unknown() {
        let response = json!({"code": 0, "data": {"limitNum": 500}});
        assert!(enterprise_usage_resource(&response, 0).is_none());
    }

    /// 超额使用（`credit > limitNum`）时剩余归零，已用截到上限 —— 不能让界面出现负数。
    #[test]
    fn enterprise_quota_clamps_overuse() {
        let response = json!({"data": {"credit": 2500, "limitNum": 2000}});
        let resource = enterprise_usage_resource(&response, 0).expect("仍应成资源");
        approx(resource["remaining"].as_f64().unwrap(), 0.0);
        approx(resource["used"].as_f64().unwrap(), 2000.0);
    }

    /// 企业兜底只对带 `enterpriseId` 的账号生效：个人账号必须继续走原路径，
    /// 不许多发一次企业接口请求。
    #[test]
    fn enterprise_id_only_matches_enterprise_accounts() {
        assert_eq!(
            enterprise_id(&json!({"enterpriseId": "fysxmvfpz6dc"})),
            Some("fysxmvfpz6dc")
        );
        assert_eq!(enterprise_id(&json!({"enterprise_id": "e-2"})), Some("e-2"));
        // 个人账号没有这个字段；空白串同样视为没有。
        assert_eq!(
            enterprise_id(&json!({"uid": "x", "type": "personal"})),
            None
        );
        assert_eq!(enterprise_id(&json!({"enterpriseId": "   "})), None);
        assert_eq!(enterprise_id(&json!({"enterpriseId": Value::Null})), None);
    }

    /// 回归：第一版把企业兜底放在旧接口回退之后，但 `{"Packages":[]}` 会被
    /// `has_resource_packages` 判成有效响应 ⇒ 主流程立刻 `return credit_result([])`，
    /// 兜底成了死代码。合并后编译出来仍然显示 0，用户报的就是这个。
    ///
    /// 可证伪：删掉 `get_credit_expiry_for` 里那段 `should_probe_enterprise_quota` 分支，
    /// 本用例不会红（它只测谓词），但真实链路会继续显示 0 —— 所以这里同时锁住
    /// 「空数组仍是有效响应」这个前提，免得有人把它改成 `None` 而以为已经修好。
    #[test]
    fn empty_personal_resources_still_probe_enterprise_quota() {
        let empty_body = json!({"code": 0, "data": {"Packages": []}});
        let resources = normalized_new_resources(
            &empty_body,
            &json!({"code": 0, "data": {"Accounts": []}}),
            &json!({"code": 0, "data": {"Accounts": []}}),
            1_800_000_000_000,
        )
        .expect("空数组是有效响应，不是 None");

        assert!(resources.is_empty());

        let enterprise = json!({"uid": "u", "enterpriseId": "ent-1", "type": "ultimate"});
        assert!(
            should_probe_enterprise_quota(&resources, &enterprise),
            "企业账号拿到空包时必须继续探企业配额，否则兜底不可达"
        );

        // 个人账号保持原语义：空包就是没有额度，不发多余请求。
        let personal = json!({"uid": "u", "type": "personal"});
        assert!(!should_probe_enterprise_quota(&resources, &personal));

        // 企业账号若自己也有个人资源包，优先用个人包，不该被企业配额覆盖。
        let non_empty = vec![json!({"packageCode": "TCACA_code_007", "remaining": 10.0})];
        assert!(!should_probe_enterprise_quota(&non_empty, &enterprise));
    }

    /// 企业额度接口按 Bearer 身份推导企业，不应把账号资料里的 tenant ID 当授权参数发送。
    #[test]
    fn enterprise_usage_headers_omit_client_supplied_tenant_ids() {
        let account = json!({
            "access_token": "access-token",
            "uid": "user-1",
            "enterpriseId": "enterprise-from-account"
        });
        let headers = resource_auth_headers(&account, WORKBUDDY_WEB_ENDPOINT, false);

        assert_eq!(headers.get("Authorization").unwrap(), "Bearer access-token");
        assert_eq!(headers.get("X-User-Id").unwrap(), "user-1");
        assert!(!headers.contains_key("X-Enterprise-Id"));
        assert!(!headers.contains_key("X-Tenant-Id"));
    }

    /// 回归上游 issue #94：信封凭据在 `authenticated_post_for` **入口**短路，
    /// 不发空 `Bearer`，也不进入刷新重试链路。
    ///
    /// 可证伪：删掉 `authenticated_post_for` 开头那段短路，本用例会进入
    /// `ensure_fresh_token_for` → 真的发网络请求 ⇒ `code` 不再是 `-2` ⇒ 红。
    #[tokio::test]
    async fn envelope_credentials_short_circuit_before_request() {
        let account = json!({
            "id": "envelope-only",
            "access_token": {"$wbEncrypted": 1, "envelope": "…"},
            "refresh_token": {"$wbEncrypted": 1, "envelope": "…"},
        });
        let resp = authenticated_post_for(
            Region::Cn,
            &account,
            "https://example.invalid/api",
            json!({}),
        )
        .await;
        assert_eq!(resp["code"], -2, "应在发请求之前短路：{resp}");
        let message = resp["message"].as_str().expect("message 应为字符串");
        assert!(message.contains("加密信封"), "文案应可读：{message}");

        // 阳性对照：明文凭据不得被这道护栏判定（问同一个谓词，不发网络请求）。
        assert!(
            envelope_token_error(&json!({"id": "plain", "access_token": "AT"})).is_none(),
            "明文凭据不得被信封护栏拦下"
        );
    }

    /// ★ 回归 2026-09-24 用户截图：卡片上显示
    /// `服务端返回 HTML 错误页：401 Authorization Required`。
    ///
    /// `get_credit_expiry_for` 走的是 `post_with_account`（三条新接口 + 旧接口回退 +
    /// 401 重试），**不经过** `authenticated_post_for` 那道短路 ⇒ 必须在**它自己的入口**
    /// 再拦一次，否则信封被折成空 `Bearer` 发出去，把 openresty 的整页 HTML 回显到卡片。
    ///
    /// 可证伪：删掉 `get_credit_expiry_for` 开头那段短路，本用例会真的发网络请求
    /// ⇒ 拿回 401 HTML ⇒ `error` 不再是可读中文 ⇒ 红。
    #[tokio::test]
    async fn credit_expiry_short_circuits_on_envelope_credential() {
        let account = json!({
            "id": "envelope-only",
            "uid": "uid-envelope",
            "domain": "www.workbuddy.cn",
            "access_token": {"$wbEncrypted": 1, "envelope": "…"},
            "refresh_token": {"$wbEncrypted": 1, "envelope": "…"},
        });
        let result = get_credit_expiry_for(Region::Cn, &account).await;

        assert_eq!(result["ok"], false, "信封凭据必须在入口短路：{result}");
        let message = result["error"].as_str().unwrap_or_default();
        assert!(
            message.contains("加密信封"),
            "必须给可读中文提示，而不是把上游 401 的 HTML 回显到卡片上：{message}"
        );
        assert!(
            !message.contains("Authorization Required"),
            "不得把 openresty 的错误页当作用户可见文案：{message}"
        );

        // ★ 机器可读原因：前端的「用 OAuth 扫码添加」按钮靠它决定是否出现。
        //
        // 为什么必须钉住：判据一旦退化成「解析 `error` 文案里含某几个字」，
        // 文案一改按钮就**静默消失**（不会变红）—— 本仓已有同类事故的纪律记录。
        assert_eq!(
            result["reason"],
            json!(ENCRYPTED_CREDENTIAL_REASON),
            "信封凭据必须带回契约常量 reason，前端不能靠解析中文文案判断：{result}"
        );
        assert_eq!(result["accountId"], json!("envelope-only"));

        // 阳性对照（**不发网络请求**）：明文凭据不进这个分支 ⇒ 结构上不可能带上
        // `encrypted_credential`。否则界面会对正常账号也喊「去扫码」。
        let plain = json!({
            "id": "plain-token",
            "uid": "uid-plain",
            "domain": "www.workbuddy.cn",
            "access_token": "AT",
        });
        assert!(
            envelope_token_error(&plain).is_none(),
            "明文凭据不得被信封判据命中（否则 `reason` 会误标到正常账号上）"
        );
        // 契约常量本身也钉住：改值必须同步前端 `src/lib/api.ts` 的同名常量。
        assert_eq!(ENCRYPTED_CREDENTIAL_REASON, "encrypted_credential");
    }

    /// ★ issue #332 现场：暂停自动任务（`automationPausedAt`）的账号，账号页打开
    /// 与自动轮询仍会发起余额查询；查询链路的 `ensure_fresh_token_for`（过期惰性换票）
    /// 与 401 兜底 `refresh_account_token_for` 会直接提交它的 refresh token ——
    /// 暂停账号的库内代次往往落后于客户端活会话，一提交就撞 12153 reuse detection，
    /// 把客户端里的活会话一起判死。
    ///
    /// 本用例钉住：余额查询在**公开入口**就短路，返回 `automation_paused` 的未知态，
    /// 不探测、不换票、不写库、不记凭据台账。
    ///
    /// 可证伪：删掉 `get_credit_expiry_for` 开头的 `automation_paused` 分支，本用例
    /// 会进入 `fetch_new_resource_responses` → `ensure_fresh_token_for`（`expiresAt`
    /// 已过期且带 `RT-OLD` ⇒ 提交 refresh token 发网络请求）⇒ `ok` / `reason` 立刻红。
    #[tokio::test]
    async fn paused_account_credit_query_short_circuits_without_refresh() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-credits-paused-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("create dir");
        let guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        let paused = json!({
            "id": "paused-credit",
            "uid": "uid-paused-credit",
            "name": "暂停号",
            "domain": "www.workbuddy.cn",
            "access_token": "AT-OLD",
            "refresh_token": "RT-OLD",
            "expiresAt": 1_i64,
            "automationPausedAt": 1_800_000_000_000_i64,
        });
        crate::modules::account::save_accounts_for(Region::Cn, std::slice::from_ref(&paused))
            .expect("seed paused account");

        let result = get_credit_expiry_for(Region::Cn, &paused).await;

        assert_eq!(result["ok"], false, "暂停账号余额查询必须短路：{result}");
        assert_eq!(
            result["reason"],
            json!(AUTOMATION_PAUSED_REASON),
            "必须带回契约常量 reason，前端不能靠解析中文文案判断：{result}"
        );
        assert_eq!(result["accountId"], json!("paused-credit"));
        let message = result["error"].as_str().unwrap_or_default();
        assert!(
            message.contains("暂停"),
            "文案应说明「已暂停自动任务而跳过」，而不是上游报错：{message}"
        );

        // 账号库原样：没有刷新、没有 needs_relogin、没有 refreshedAt。
        let stored = crate::modules::account::find_account_for(Region::Cn, "paused-credit")
            .expect("账号仍应在库中");
        assert_eq!(
            stored["access_token"],
            json!("AT-OLD"),
            "不得换票：{stored}"
        );
        assert_eq!(
            stored["refresh_token"],
            json!("RT-OLD"),
            "不得换票：{stored}"
        );
        assert!(
            stored.get("refreshedAt").is_none(),
            "不得落刷新时间：{stored}"
        );
        assert!(
            stored.get("needs_relogin").is_none(),
            "不得把暂停账号标成需重登：{stored}"
        );

        // 凭据台账不得出现该账号的新事件（也不该为此创建文件）。
        let health_file = crate::modules::config::store_dir().join("credential_health.json");
        assert!(
            !health_file.exists(),
            "暂停账号不得产生任何凭据台账事件：{}",
            health_file.display()
        );

        // 契约常量本身也钉住：改值必须同步前端 `src/lib/types.ts` 的 `CreditExpiry.reason`。
        assert_eq!(AUTOMATION_PAUSED_REASON, "automation_paused");

        // 阳性对照（不发网络请求）：没有 automationPausedAt 的账号不进这个分支。
        let normal = json!({"id": "normal-credit", "access_token": "AT"});
        assert!(
            !automation_paused(&normal),
            "未暂停账号不得被暂停短路命中（否则余额永远显示未知）"
        );

        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 资源查询 origin 必须按 region 选择。
    ///
    /// CN 复用既有域判定（保证零变化）；Global 固定用该 region 的 billing 基址。
    /// 若 Global 退化成 CN 的域判定，国际版请求会打到 CN 域名。
    #[test]
    fn new_resource_endpoint_for_is_region_scoped() {
        let web_domain = json!({"domain": "www.workbuddy.cn"});
        let cn_domain = json!({"domain": "www.codebuddy.cn"});

        // Global：与账号 domain 无关，恒为国际版 billing 基址。
        assert_eq!(
            new_resource_endpoint_for(Region::Global, &web_domain),
            "https://www.workbuddy.ai"
        );
        assert_eq!(
            new_resource_endpoint_for(Region::Global, &cn_domain),
            "https://www.workbuddy.ai"
        );

        // CN：沿用域判定（workbuddy.cn → web 端点，其余 → API 端点）。
        assert_eq!(
            new_resource_endpoint_for(Region::Cn, &web_domain),
            WORKBUDDY_WEB_ENDPOINT
        );
        assert_eq!(
            new_resource_endpoint_for(Region::Cn, &cn_domain),
            WORKBUDDY_API_ENDPOINT
        );

        // 两版端点必须不同（Global 不得复用 CN 的域判定）。
        assert_ne!(
            new_resource_endpoint_for(Region::Global, &web_domain),
            new_resource_endpoint_for(Region::Cn, &web_domain)
        );
    }

    #[test]
    fn parses_cockpit_resource_shape_and_marks_expiry() {
        let now = 1_800_000_000_000_i64;
        let resource = resource_summary(
            &json!({
                "PackageCode": "TCACA_code_007_nzdH5h4Nl0",
                "PackageName": "活动赠送包",
                "CycleCapacitySizePrecise": "100.5",
                "CycleCapacityRemainPrecise": "75.25",
                "DeductionEndTime": now + 2 * 24 * 3600 * 1000,
                "Status": 0,
            }),
            now,
        );

        assert_eq!(resource["packageName"], "活动赠送包");
        assert_eq!(resource["total"], 100.5);
        assert_eq!(resource["remaining"], 75.25);
        assert_eq!(resource["used"], 25.25);
        assert_eq!(resource["expiringSoon"], true);
        assert_eq!(resource["expired"], false);
    }

    /// ★★ 可用口径：已过期包的额度**不计入** `totalRemaining` / `totalCapacity`，
    /// 但仍计入 `expiredRemaining`。
    ///
    /// 变异：把 `live_resources` 的 `expired` 过滤器去掉 ⇒ 前两条断言变红（回到旧口径，
    /// 「共剩」比逐包明细合计多出过期那部分）；把 `expired_remaining` 也一起滤掉 ⇒
    /// 第三条变红（浪费量就没人报告了）。
    #[test]
    fn expired_packs_count_only_toward_expired_remaining() {
        // `account` 不带 `id` ⇒ `record_snapshot` 不落盘，测试无副作用。
        let result = credit_result(
            &json!({}),
            vec![
                json!({"total": 100.0, "remaining": 80.0, "expired": false}),
                json!({"total": 60.0, "remaining": 40.0, "expired": true}),
            ],
            1_800_000_000_000,
        );

        assert_eq!(result["totalRemaining"], json!(80.0));
        assert_eq!(result["totalCapacity"], json!(100.0));
        assert_eq!(result["expiredRemaining"], json!(40.0));
    }

    /// issue #51：`DeductionEndTime` 是包体生命周期（创建 + 8 年 3 个月），
    /// `CycleEndTime` 才是本周期额度到期。按字段优先级取值会把「个人体验版」
    /// 判成 2035 年才过期，界面显示 `01-13 02:33`。
    #[test]
    fn expiry_takes_the_earliest_candidate_not_the_first_present_one() {
        // 2026-10-31 23:59:59 (+08:00)
        const CYCLE_END: i64 = 1_793_462_399_000;
        // 2035-01-13 02:33:49 (+08:00)：问题报告里被误取的扣减窗口结束时刻
        const DEDUCTION_END: i64 = 2_052_239_629_000;

        let resource = resource_summary(
            &json!({
                "PackageCode": "TCACA_code_008_cfWoLwvjU4",
                "PackageName": "CodeBuddy个人体验版",
                "CycleCapacitySizePrecise": "500",
                "CycleCapacityRemainPrecise": "236.79",
                "CycleCapacityUsedPrecise": "263.21",
                "CycleStartTime": "2026-10-01 00:00:00",
                "CycleEndTime": "2026-10-31 23:59:59",
                "DeductionEndTime": DEDUCTION_END,
                "ExpiredTime": "",
            }),
            CYCLE_END - 24 * 3600 * 1000,
        );

        assert_eq!(resource["expireAt"], CYCLE_END);
        assert_eq!(resource["expired"], false);
        // 还剩不到 2 天 ⇒ 落在「即将到期」窗口内（这也是用户真正想看到的提示）。
        assert_eq!(resource["expiringSoon"], true);

        // 反向：扣减窗口**早于**周期结束时，扣减窗口才是真实失效点。
        let short = resource_summary(
            &json!({
                "CycleEndTime": "2026-10-31 23:59:59",
                "DeductionEndTime": CYCLE_END - 10 * 24 * 3600 * 1000,
            }),
            CYCLE_END - 30 * 24 * 3600 * 1000,
        );
        assert_eq!(short["expireAt"], CYCLE_END - 10 * 24 * 3600 * 1000);

        // 空串 / 缺失一律跳过，不得把包判成「没有到期时间」。
        let only_cycle = resource_summary(
            &json!({
                "ExpiredTime": "",
                "DeductionEndTime": "",
                "CycleEndTime": "2026-10-31 23:59:59",
            }),
            CYCLE_END - 24 * 3600 * 1000,
        );
        assert_eq!(only_cycle["expireAt"], CYCLE_END);
    }

    #[test]
    fn parses_second_millisecond_and_datetime_timestamps() {
        assert_eq!(
            parse_timestamp_ms(Some(&json!(1_800_000_000))),
            Some(1_800_000_000_000)
        );
        assert_eq!(
            parse_timestamp_ms(Some(&json!(1_800_000_000_000_i64))),
            Some(1_800_000_000_000)
        );
        // 无时区的墙钟字符串**必须**按 UTC+8 解释（见下个用例的精确断言）。
        assert_eq!(
            parse_timestamp_ms(Some(&json!("2099-01-02 03:04:05"))),
            Some(4_070_977_445_000)
        );
    }

    /// 腾讯返回的无时区时间戳是 **UTC+8 墙钟**，不是本机时区时间。
    ///
    /// 本用例断言的是**绝对时刻**，因此在任何机器时区下结果都必须相同 ——
    /// 若有人把实现改回 `Local.from_local_datetime`，在非 UTC+8 的机器上会真的变红
    /// （在 UTC+8 机器上两者恰好相等，所以这个断言是「钉死语义」而不是「钉死实现」）。
    #[test]
    fn wallclock_timestamps_are_utc_plus_8_regardless_of_machine_timezone() {
        // 2000-01-01 00:00:00 (+08:00) == 1999-12-31T16:00:00Z == 946656000 秒
        assert_eq!(
            parse_timestamp_ms(Some(&json!("2000-01-01 00:00:00"))),
            Some(946_656_000_000)
        );
        // 带小数的同款墙钟
        assert_eq!(
            parse_timestamp_ms(Some(&json!("2000-01-01 00:00:00.250"))),
            Some(946_656_000_250)
        );
        // 只有日期时按当天 23:59:59（+08:00）
        assert_eq!(
            parse_timestamp_ms(Some(&json!("2000-01-01"))),
            Some(946_656_000_000 + (23 * 3600 + 59 * 60 + 59) * 1000)
        );
        // 显式带时区的形态原样采信，不受 UTC+8 约定影响
        assert_eq!(
            parse_timestamp_ms(Some(&json!("2000-01-01T00:00:00Z"))),
            Some(946_684_800_000)
        );
    }

    #[test]
    fn extracts_nested_accounts() {
        let response = json!({
            "code": 0,
            "data": {"Response": {"Data": {"Accounts": [{"PackageName": "基础包"}]}}}
        });
        let accounts = resource_accounts(&response);
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0]["PackageName"], "基础包");
    }

    #[test]
    fn extracts_new_top_level_accounts_and_packages() {
        let response = json!({
            "code": 0,
            "data": {
                "Accounts": [{"PackageCode": "paid"}],
                "Packages": [{"PackageCode": "summary"}]
            }
        });
        assert_eq!(resource_accounts(&response).len(), 1);
        assert_eq!(resource_accounts(&response)[0]["PackageCode"], "paid");
        assert_eq!(resource_packages(&response).len(), 1);
        assert_eq!(resource_packages(&response)[0]["PackageCode"], "summary");
        assert!(has_resource_accounts(&response));
        assert!(has_resource_packages(&response));
    }

    #[test]
    fn parses_summary_capacity_fields_and_explicit_used_value() {
        let resource = resource_summary(
            &json!({
                "PackageCode": "summary",
                "CycleTotalCapacity": "4485",
                "CycleUsedCapacity": "2156.70999737",
                "CycleRemainCapacity": "2328.29000263",
                "CapacityUnit": "credits"
            }),
            1_800_000_000_000,
        );
        assert_eq!(resource["total"], 4485.0);
        assert_eq!(resource["used"], 2156.70999737);
        assert_eq!(resource["remaining"], 2328.29000263);
        assert_eq!(resource["expireAt"], Value::Null);
    }

    #[test]
    fn keeps_detail_batches_and_only_fills_missing_summary_packages() {
        let summary = vec![
            resource_summary(
                &json!({
                    "PackageCode": "activity",
                    "CycleTotalCapacity": 100,
                    "CycleRemainCapacity": 80
                }),
                1_800_000_000_000,
            ),
            resource_summary(
                &json!({
                    "PackageCode": "free",
                    "CycleTotalCapacity": 500,
                    "CycleRemainCapacity": 300
                }),
                1_800_000_000_000,
            ),
        ];
        let details = vec![
            resource_summary(
                &json!({
                    "PackageCode": "activity",
                    "CycleCapacitySizePrecise": "60",
                    "CycleCapacityRemainPrecise": "40",
                    "DeductionEndTime": 1_800_000_100_000_i64
                }),
                1_800_000_000_000,
            ),
            resource_summary(
                &json!({
                    "PackageCode": "activity",
                    "CycleCapacitySizePrecise": "40",
                    "CycleCapacityRemainPrecise": "40",
                    "DeductionEndTime": 1_800_000_200_000_i64
                }),
                1_800_000_000_000,
            ),
        ];
        let merged = merge_resources(summary, details);
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0]["remaining"], 40.0);
        assert_eq!(merged[1]["remaining"], 40.0);
        assert_eq!(merged[2]["packageCode"], "free");
        assert_eq!(merged[2]["remaining"], 300.0);
    }

    /// 回归：标准版（付费）账号的 free 明细仍返回 500 分的「个人体验版」包
    /// （TCACA_code_008_cfWoLwvjU4），但 summary 的 `Packages` / `CreditGroups` /
    /// `TotalCredits` 都已不含它 —— 官方余额 832.42，按明细求和会多出 500（显示 1332）。
    /// 样本取自 2026-12-17 的真实响应（只保留判定所需字段）。
    ///
    /// 可证伪：把 `normalized_new_resources` 里的白名单过滤删掉 ⇒ `len()` 变 8（多出体验版）、
    /// 列表里出现 `TCACA_code_008`、`totalRemaining` 变 1332.42265996 ⇒ 红。
    #[test]
    fn drops_detail_packages_absent_from_summary_whitelist() {
        // 2026-12-17 19:56:40 (+08:00)：体验版包的 CycleEndTime（12-31）还没到，
        // 「按过期剔除」挡不住它 —— 必须靠 summary 白名单。
        const NOW: i64 = 1_797_505_000_000;
        let summary = json!({"code": 0, "data": {"Packages": [
            {"PackageCode": "TCACA_code_002_AkiJS3ZHF5", "CycleTotalCapacity": "2000", "CycleRemainCapacity": "0", "CycleUsedCapacity": "2000"},
            {"PackageCode": "TCACA_code_007_nzdH5h4Nl0", "CycleTotalCapacity": "2944", "CycleRemainCapacity": "116.53242287", "CycleUsedCapacity": "2827.46757713"},
            {"PackageCode": "TCACA_code_029_6wCGEWquYy", "CycleTotalCapacity": "853", "CycleRemainCapacity": "715.89023709", "CycleUsedCapacity": "137.10976291"}
        ]}});
        let paid = json!({"code": 0, "data": {"Accounts": []}});
        let free = json!({"code": 0, "data": {"Accounts": [
            {"PackageCode": "TCACA_code_007_nzdH5h4Nl0", "CycleCapacitySizePrecise": "100", "CycleCapacityRemainPrecise": "89.53242287", "CycleEndTime": "2027-01-17 01:19:05"},
            {"PackageCode": "TCACA_code_007_nzdH5h4Nl0", "CycleCapacitySizePrecise": "27", "CycleCapacityRemainPrecise": "27", "CycleEndTime": "2027-11-14 07:22:16"},
            {"PackageCode": "TCACA_code_029_6wCGEWquYy", "CycleCapacitySizePrecise": "96", "CycleCapacityRemainPrecise": "34.89023709", "CycleEndTime": "2027-03-05 11:35:01"},
            {"PackageCode": "TCACA_code_029_6wCGEWquYy", "CycleCapacitySizePrecise": "300", "CycleCapacityRemainPrecise": "300", "CycleEndTime": "2027-03-07 11:36:38"},
            {"PackageCode": "TCACA_code_029_6wCGEWquYy", "CycleCapacitySizePrecise": "200", "CycleCapacityRemainPrecise": "200", "CycleEndTime": "2027-03-07 11:57:46"},
            {"PackageCode": "TCACA_code_029_6wCGEWquYy", "CycleCapacitySizePrecise": "181", "CycleCapacityRemainPrecise": "181", "CycleEndTime": "2027-03-09 11:29:23"},
            {"PackageCode": "TCACA_code_008_cfWoLwvjU4", "CycleCapacitySizePrecise": "500", "CycleCapacityRemainPrecise": "500", "CycleEndTime": "2026-12-31 23:59:59", "DeductionEndTime": 2_033_562_418_000_i64}
        ]}});

        let resources = normalized_new_resources(&summary, &paid, &free, NOW)
            .expect("summary 成功应返回资源列表");

        // 明细 6 条在册包 + summary 独有、余额为 0 的 code_002（由 merge_resources 补回）
        assert_eq!(
            resources.len(),
            7,
            "只在明细里、不在 summary.Packages 的体验版包必须被剔除"
        );
        assert!(resources
            .iter()
            .all(|resource| resource["packageCode"] != "TCACA_code_008_cfWoLwvjU4"));
        // code_002 只有 summary 有，保留（余额 0 不影响合计）
        assert!(resources
            .iter()
            .any(|resource| resource["packageCode"] == "TCACA_code_002_AkiJS3ZHF5"));

        // 官方 TotalCredits = 832.42265996；剔除体验版后「共剩」与官方一致。
        // `account` 不带 `id` ⇒ `record_snapshot` 不落盘，测试无副作用。
        let result = credit_result(&json!({}), resources, NOW);
        approx(
            result["totalRemaining"].as_f64().expect("数字"),
            832.42265996,
        );
    }

    /// 反向守卫：summary 不可用时没有白名单可依，明细里的包必须原样保留
    /// （不能把「拿不到 summary」误当成「一个包都不在册」而全部丢掉）。
    #[test]
    fn keeps_detail_only_packages_when_summary_is_unavailable() {
        const NOW: i64 = 1_797_505_000_000;
        let resources = normalized_new_resources(
            &json!({"code": 500, "message": "summary failed"}),
            &json!({"code": 0, "data": {"Accounts": []}}),
            &json!({"code": 0, "data": {"Accounts": [{
                "PackageCode": "TCACA_code_008_cfWoLwvjU4",
                "CycleCapacitySizePrecise": "500",
                "CycleCapacityRemainPrecise": "500"
            }]}}),
            NOW,
        )
        .expect("summary 失败时明细仍应可用");

        assert_eq!(resources.len(), 1);
        assert_eq!(resources[0]["packageCode"], "TCACA_code_008_cfWoLwvjU4");
        assert_eq!(resources[0]["remaining"], 500.0);
    }

    #[test]
    fn accepts_empty_detail_accounts_as_a_valid_success() {
        let response = json!({"code": 0, "data": {"Accounts": []}});
        assert!(is_success(&response));
        assert!(has_resource_accounts(&response));
        assert!(resource_accounts(&response).is_empty());
    }

    #[test]
    fn partial_new_success_returns_available_resources() {
        let resources = normalized_new_resources(
            &json!({"code": 500, "message": "summary failed"}),
            &json!({"code": 0, "data": {"Accounts": []}}),
            &json!({
                "code": 0,
                "data": {"data": {"Accounts": [{
                    "PackageCode": "free",
                    "CycleCapacitySizePrecise": "100",
                    "CycleCapacityRemainPrecise": "75"
                }]}}
            }),
            1_800_000_000_000,
        )
        .expect("合法空 paid 和可用 free 明细应视为部分成功");

        assert_eq!(resources.len(), 1);
        assert_eq!(resources[0]["packageCode"], "free");
        assert_eq!(resources[0]["remaining"], 75.0);
    }

    #[test]
    fn valid_empty_new_arrays_do_not_trigger_legacy_fallback() {
        let resources = normalized_new_resources(
            &json!({"code": 0, "data": {"Packages": []}}),
            &json!({"code": 0, "data": {"Accounts": []}}),
            &json!({"code": 0, "data": {"Accounts": []}}),
            1_800_000_000_000,
        );
        assert_eq!(resources, Some(Vec::new()));
    }

    #[test]
    fn all_invalid_new_responses_require_legacy_fallback() {
        let resources = normalized_new_resources(
            &json!({"code": 500, "message": "summary failed"}),
            &json!({"code": 500, "message": "paid failed"}),
            &json!({"code": 0, "data": {}}),
            1_800_000_000_000,
        );
        assert_eq!(resources, None);
    }

    #[test]
    fn new_request_bodies_match_workbuddy_filters() {
        let paid = paid_packages_body();
        assert_eq!(paid["PageNumber"], 1);
        assert_eq!(paid["PageSize"], 200);
        assert_eq!(paid["Status"], json!([0, 3]));
        assert_eq!(paid["NeedRenewInfo"], true);
        assert!(paid["PackageCodes"]
            .as_array()
            .is_some_and(|codes| codes.iter().any(|code| code == "TCACA_code_038_OhvqZtiPKr")));

        let free = free_packages_body();
        assert_eq!(free["PageNumber"], 1);
        assert_eq!(free["PageSize"], 200);
        assert_eq!(free["Status"], json!([0, 3]));
        assert!(free["SlicePeriodStartTime"].as_str().is_some());
        assert!(free["SlicePeriodEndTime"].as_str().is_some());
        assert!(free["PackageCodes"]
            .as_array()
            .is_some_and(|codes| codes.iter().any(|code| code == "TCACA_code_007_nzdH5h4Nl0")));
        assert!(paid.get("NeedInUsage").is_none());
        assert!(free.get("NeedInUsage").is_none());
    }

    #[test]
    fn selects_endpoint_from_known_account_domain_and_keeps_headers_aligned() {
        let codebuddy = json!({
            "domain": "www.codebuddy.cn",
            "access_token": "redacted",
            "uid": "u1"
        });
        let workbuddy = json!({
            "domain": "www.workbuddy.cn",
            "access_token": "redacted",
            "uid": "u2"
        });
        let unknown = json!({"domain": "attacker.example", "access_token": "redacted"});

        assert_eq!(
            new_resource_url(&codebuddy, RESOURCE_SUMMARY_PATH),
            "https://www.codebuddy.cn/billing/meter/get-user-resource-summary"
        );
        assert_eq!(
            new_resource_url(&workbuddy, RESOURCE_SUMMARY_PATH),
            "https://www.workbuddy.cn/billing/meter/get-user-resource-summary"
        );
        assert_eq!(
            new_resource_url(&unknown, RESOURCE_SUMMARY_PATH),
            "https://www.codebuddy.cn/billing/meter/get-user-resource-summary"
        );

        let headers = resource_auth_headers(&codebuddy, new_resource_endpoint(&codebuddy), true);
        assert_eq!(
            headers.get("X-Client-Platform").map(String::as_str),
            Some("web")
        );
        assert_eq!(
            headers.get("Accept").map(String::as_str),
            Some("application/json, text/plain, */*")
        );
        assert_eq!(
            headers.get("Authorization").map(String::as_str),
            Some("Bearer redacted")
        );
        assert_eq!(headers.get("X-User-Id").map(String::as_str), Some("u1"));
        assert_eq!(
            headers.get("X-Domain").map(String::as_str),
            Some("www.codebuddy.cn")
        );
        assert_eq!(
            headers.get("Origin").map(String::as_str),
            Some("https://www.codebuddy.cn")
        );
        assert_eq!(
            headers.get("Referer").map(String::as_str),
            Some("https://www.codebuddy.cn/profile/plans-usage")
        );

        let workbuddy_headers =
            resource_auth_headers(&workbuddy, new_resource_endpoint(&workbuddy), true);
        assert_eq!(
            workbuddy_headers.get("Origin").map(String::as_str),
            Some("https://www.workbuddy.cn")
        );
        assert_eq!(
            workbuddy_headers.get("Referer").map(String::as_str),
            Some("https://www.workbuddy.cn/profile/plans-usage")
        );
        assert_eq!(
            workbuddy_headers.get("X-Domain").map(String::as_str),
            Some("www.workbuddy.cn")
        );

        let unknown_headers =
            resource_auth_headers(&unknown, new_resource_endpoint(&unknown), true);
        assert_eq!(
            unknown_headers.get("Origin").map(String::as_str),
            Some("https://www.codebuddy.cn")
        );
        assert_eq!(
            unknown_headers.get("Referer").map(String::as_str),
            Some("https://www.codebuddy.cn/profile/plans-usage")
        );

        // 官方用量 URL 固定 workbuddy.cn，Origin 必须跟请求 host，X-Domain 仍用账号域。
        let usage_url = "https://www.workbuddy.cn/billing/meter/get-user-request-usage";
        assert_eq!(request_origin(usage_url), WORKBUDDY_WEB_ENDPOINT);
        let usage_headers = resource_auth_headers(&codebuddy, request_origin(usage_url), true);
        assert_eq!(
            usage_headers.get("Origin").map(String::as_str),
            Some("https://www.workbuddy.cn")
        );
        assert_eq!(
            usage_headers.get("X-Domain").map(String::as_str),
            Some("www.codebuddy.cn")
        );
        assert_eq!(
            request_origin("https://www.codebuddy.cn/v2/billing/meter/get-user-resource"),
            WORKBUDDY_API_ENDPOINT
        );
    }

    #[test]
    fn transport_error_is_code_minus_one_with_message() {
        assert!(is_transport_error(&json!({
            "code": -1,
            "message": "error sending request for url (https://www.workbuddy.cn/billing/meter/get-user-resource-summary)"
        })));
        assert!(!is_transport_error(&json!({"code": -1, "message": ""})));
        assert!(!is_transport_error(&json!({"code": -1, "message": "   "})));
        assert!(!is_transport_error(&json!({"code": -1})));
        assert!(!is_transport_error(&json!({
            "code": 10085,
            "msg": "请求不合法，如有疑问请联系客服"
        })));
        assert!(!is_transport_error(
            &json!({"code": 401, "message": "unauthorized"})
        ));
        assert!(!is_transport_error(&json!({"code": 0, "data": {}})));
        assert!(!is_unauthorized(&json!({
            "code": 10085,
            "msg": "请求不合法，如有疑问请联系客服"
        })));
    }

    #[test]
    fn accepts_object_response_without_code() {
        assert!(is_success(&json!({"data": {"Response": {"Data": {}}}})));
        assert!(is_success(
            &json!({"data": {"Response": {"Data": {"Accounts": []}}}})
        ));
        assert!(is_success(&json!({"code": "0", "data": {}})));
        assert!(!is_success(&json!({"message": "failed"})));
        assert!(!is_success(&json!({"data": {}, "ok": false})));
        assert!(!is_success(&Value::Null));
        assert!(!is_success(&json!({"code": 500, "message": "failed"})));
    }

    #[test]
    fn sums_only_resources_that_are_expiring_soon() {
        let now = 1_800_000_000_000_i64;
        let resources = [
            resource_summary(
                &json!({
                    "CycleCapacityRemainPrecise": 80,
                    "DeductionEndTime": now + 2 * 24 * 3600 * 1000,
                }),
                now,
            ),
            resource_summary(
                &json!({
                    "CycleCapacityRemainPrecise": 20,
                    "DeductionEndTime": now + 20 * 24 * 3600 * 1000,
                }),
                now,
            ),
        ];
        let expiring: f64 = resources
            .iter()
            .filter(|resource| resource["expiringSoon"] == true)
            .map(|resource| resource["remaining"].as_f64().unwrap())
            .sum();
        assert_eq!(expiring, 80.0);
    }
}
