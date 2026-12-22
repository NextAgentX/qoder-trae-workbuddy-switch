//! 凭据健康台账：回答「这次吊销，是我们复用了旧令牌，还是上游/别处把它作废了」。
//!
//! ## 为什么需要它（issue #259 的现场）
//!
//! 2026-12-04 的事故里 6 个 WorkBuddy 账号被上游批量吊销，但仓库里只有两条线索：
//! 刷新失败时的一行 `eprintln!`（含令牌指纹）与网关日志里的 401。没有任何一处把
//! **「账号最后一次刷新成功」与「下一次被吊销」放在同一条时间线上**，于是排查只能
//! 手工 grep 日志、逐个对时间 —— 用户原话是「这次全靠手工对日志才下结论」。
//!
//! 本模块把两类事件落到一份小台账里：
//!
//! - `refreshOk`：刷新成功（记录刷新前后的 refresh-token 指纹与时刻）；
//! - `revoked`：刷新被拒 / 网关鉴权失败（记录令牌指纹、错误码、来源与距上次刷新的间隔）。
//!
//! 判定口径刻意只有三条：
//!
//! | 条件 | 结论 | 含义 |
//! |:--|:--|:--|
//! | 被吊销的指纹 == 最近一次刷新**换来的**指纹 | `externalRevocation` | 我们刚换来的令牌被外部作废（上游风控 / 多设备竞争） |
//! | 被吊销的指纹 == 最近一次刷新**用掉的**指纹 | `reuseSuspected` | 我们拿已作废的旧令牌去刷（本进程复用） |
//! | 其它 / 没有指纹 | `unknown` | 指纹缺失或来自更早的轮换，不能据此归因 |
//!
//! ## 边界（刻意不做的事）
//!
//! - **不保存令牌本身**，只保存 `sha256` 前 8 位十六进制（与 `refresh.rs` 的
//!   `token_fingerprint` 同口径，但本模块不依赖它 —— 避免 refresh 反向依赖）。
//! - **不做任何治理动作**：暂停 / 恢复仍由 `risk_control` 与账号库负责。台账只记账，
//!   这样即使台账文件损坏，也不会影响账号是否可用。
//! - **不追求全量**：每账号保留最近 64 条事件、最多 256 个账号、保留 90 天。它是
//!   排查窗口，不是审计数据库。

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::modules::config::{now_ms, store_dir};
use crate::modules::state_store;

/// 台账文件名（在 `store_dir()` 下）。
const STORE_FILE: &str = "credential_health.json";

/// 每账号保留的事件条数。64 条约等于一个月的刷新次数上限（每天 2 次刷新 + 残留），
/// 再多对「最近一次吊销距上次刷新多久」没有增量信息。
const MAX_EVENTS_PER_ACCOUNT: usize = 64;

/// 最多保留的账号数。超出时淘汰「最久没有活动」的账号。
const MAX_ACCOUNTS: usize = 256;

/// 事件保留天数。超过的记录在写入时顺手清掉。
const EVENT_RETENTION_DAYS: i64 = 90;

const DAY_MS: i64 = 86_400_000;
const HOUR_MS: i64 = 3_600_000;

/// 令牌指纹：只用于**日志关联**，不可反推原文。
///
/// 取 `sha256` 前 8 个十六进制字符 —— 同一枚令牌在两条日志里指纹相同，
/// 不同令牌几乎必然不同，足够回答「这次用的是不是刚轮换掉的那一枚」。
/// 空串 / 纯空白回落 `<empty>`，便于在日志里一眼认出「根本没带令牌」。
pub fn token_fingerprint(token: &str) -> String {
    if token.trim().is_empty() {
        return "<empty>".to_string();
    }
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(token.as_bytes());
    digest[..4].iter().map(|b| format!("{b:02x}")).collect()
}

/// 从上游错误串里提取 HTTP 状态码；拿不到时返回 `None`。
///
/// 口径与网关侧一致：**只有真正拿到 HTTP status 的分支才透传 `Some(status)`**；
/// 网络层失败、业务码拒绝（`code=…`）等没有 HTTP 状态的分支统一 `None`，
/// 不伪造 `0` 充当状态码。错误串形态由各平台模块拼出（`HTTP 401 …` / `(HTTP 429)`），
/// 这里按空白分词、取 `HTTP` 后的首个 100–599 数字。
pub fn http_status_from_error(error: &str) -> Option<i64> {
    let lower = error.to_ascii_lowercase();
    let idx = lower.find("http")?;
    let rest = &error[idx + "http".len()..];
    let digits: String = rest
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect();
    let status: i64 = digits.parse().ok()?;
    (100..=599).contains(&status).then_some(status)
}

/// 被吊销的令牌正是最近一次刷新换来的那一枚。
pub const VERDICT_EXTERNAL: &str = "externalRevocation";
/// 被吊销的令牌是最近一次刷新用掉的旧令牌 —— 本进程复用嫌疑。
pub const VERDICT_REUSE: &str = "reuseSuspected";
/// 指纹缺失或无法对应到最近一次刷新。
pub const VERDICT_UNKNOWN: &str = "unknown";

#[derive(Debug, Default, Serialize, Deserialize)]
struct HealthStore {
    #[serde(default)]
    accounts: BTreeMap<String, AccountHealth>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct AccountHealth {
    last_refresh_at: Option<i64>,
    /// 最近一次刷新**换来**的 refresh-token 指纹。
    last_refresh_rt_fp: Option<String>,
    /// 最近一次刷新**用掉**的 refresh-token 指纹。
    last_refresh_previous_rt_fp: Option<String>,
    last_revoke_at: Option<i64>,
    last_revoke_rt_fp: Option<String>,
    last_revoke_reason: Option<String>,
    events: Vec<HealthEvent>,
}

impl AccountHealth {
    fn last_activity_at(&self) -> i64 {
        self.events
            .last()
            .map(|event| event.at)
            .or(self.last_refresh_at)
            .or(self.last_revoke_at)
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HealthEvent {
    at: i64,
    /// `refreshOk` / `revoked`。
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rt_fp: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ms_since_refresh: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    verdict: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
    /// B1 · 事件所属平台（`workbuddy` / `trae` / `qoder`）；旧记录缺省为 None。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    platform: Option<String>,
    /// B1 · 事件所属作用域（region 槽位，如 `cn` / `global`）；旧记录缺省为 None。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scope: Option<String>,
}

/// 一次吊销的即时结论（调用方据此决定是否打日志 / 聚合）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevocationInsight {
    pub verdict: String,
    pub ms_since_refresh: Option<i64>,
    pub previous_refresh_at: Option<i64>,
}

impl RevocationInsight {
    /// 距上次刷新是否在给定小时数内（用于「刷新后 N 小时内被吊销」的告警）。
    pub fn within_hours(&self, hours: i64) -> bool {
        self.ms_since_refresh
            .is_some_and(|delta| delta >= 0 && delta <= hours.saturating_mul(HOUR_MS))
    }
}

fn store_path() -> PathBuf {
    store_dir().join(STORE_FILE)
}

fn account_key(product: &str, region: &str, account_id: &str) -> String {
    format!(
        "{}:{}:{}",
        product.trim().to_ascii_lowercase(),
        region.trim().to_ascii_lowercase(),
        account_id.trim()
    )
}

fn parse_key(key: &str) -> Option<(&str, &str, &str)> {
    let mut parts = key.splitn(3, ':');
    let product = parts.next()?;
    let region = parts.next()?;
    let account = parts.next()?;
    (!product.is_empty() && !region.is_empty() && !account.is_empty())
        .then_some((product, region, account))
}

fn masked_account(account: &str) -> String {
    let chars: Vec<char> = account.chars().collect();
    if chars.len() <= 10 {
        return account.to_string();
    }
    let head: String = chars.iter().take(8).collect();
    format!("{head}…")
}

fn read_store(path: &Path) -> Result<HealthStore, String> {
    match state_store::load_json::<HealthStore>(path) {
        Ok(store) => Ok(store),
        Err(state_store::StateError::Io(error)) if error.kind() == ErrorKind::NotFound => {
            Ok(HealthStore::default())
        }
        Err(state_store::StateError::Corrupt { source, .. }) => {
            // 历史语义：纯空白文件（上次写盘前进程被杀留下的空壳）视为新台账，
            // 读改写时会被自愈覆盖；非空但解析失败才是「真损坏」，必须拒绝覆盖。
            // 用 `trim()` 判定以与历史 `text.trim().is_empty()` 完全一致（含 Unicode 空白）。
            let blank = std::fs::read_to_string(path)
                .map(|text| text.trim().is_empty())
                .unwrap_or(false);
            if blank {
                Ok(HealthStore::default())
            } else {
                Err(format!("解析凭据台账失败: {source}"))
            }
        }
        Err(error) => Err(format!("读取凭据台账失败: {error}")),
    }
}

fn prune(store: &mut HealthStore, now: i64) {
    let cutoff = now.saturating_sub(EVENT_RETENTION_DAYS.saturating_mul(DAY_MS));
    for account in store.accounts.values_mut() {
        account.events.retain(|event| event.at >= cutoff);
        if account.events.len() > MAX_EVENTS_PER_ACCOUNT {
            let drain_to = account.events.len() - MAX_EVENTS_PER_ACCOUNT;
            account.events.drain(..drain_to);
        }
    }
    if store.accounts.len() > MAX_ACCOUNTS {
        let mut by_activity: Vec<(String, i64)> = store
            .accounts
            .iter()
            .map(|(key, account)| (key.clone(), account.last_activity_at()))
            .collect();
        by_activity.sort_by_key(|(_, at)| *at);
        let remove_count = store.accounts.len() - MAX_ACCOUNTS;
        for (key, _) in by_activity.into_iter().take(remove_count) {
            store.accounts.remove(&key);
        }
    }
}

/// 在**跨进程文件锁**内读改写一份台账。
///
/// 桌面端与 webui 服务端可能同时写同一份文件（两宿主共用 `store_dir()`）——
/// 只在进程内加锁会让另一侧的更新丢失。JSON 损坏时**不覆盖**原文件（返回错误，
/// 调用方记录一次 warning 后跳过本次写入）。
fn with_store_locked<T>(
    path: &Path,
    prune_at: i64,
    operation: impl FnOnce(&mut HealthStore) -> T,
) -> Result<T, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("创建台账目录失败: {error}"))?;
    }
    // 跨进程排他锁：基座 FileLock 固定使用 `<台账>.lock`（与历史手搓锁同路径、
    // 同标准库 flock / LockFileEx 语义），Drop 只 unlock、不删除锁文件。
    let _lock = state_store::FileLock::lock(path).map_err(|error| match error {
        state_store::StateError::Io(io) => format!("打开台账锁失败: {io}"),
        other => format!("锁定台账失败: {other}"),
    })?;
    let mut store = read_store(path)?;
    let result = operation(&mut store);
    prune(&mut store, prune_at);
    state_store::write_json_atomic(path, &store).map_err(|error| match error {
        state_store::StateError::Serialize { source, .. } => {
            format!("序列化台账失败: {source}")
        }
        other => format!("写入台账失败: {other}"),
    })?;
    Ok(result)
}

fn record_refresh_success_at(
    path: &Path,
    product: &str,
    region: &str,
    account_id: &str,
    previous_rt_fp: Option<&str>,
    new_rt_fp: Option<&str>,
    at: i64,
) -> Result<(), String> {
    if account_id.trim().is_empty() {
        return Ok(());
    }
    with_store_locked(path, at, |store| {
        let key = account_key(product, region, account_id);
        let account = store.accounts.entry(key).or_default();
        account.last_refresh_at = Some(at);
        account.last_refresh_rt_fp = new_rt_fp.map(str::to_string);
        account.last_refresh_previous_rt_fp = previous_rt_fp.map(str::to_string);
        account.events.push(HealthEvent {
            at,
            kind: "refreshOk".to_string(),
            code: None,
            rt_fp: new_rt_fp.map(str::to_string),
            ms_since_refresh: None,
            verdict: None,
            source: Some("refresh".to_string()),
            detail: None,
            platform: Some(product.to_string()),
            scope: Some(region.to_string()),
        });
        if account.events.len() > MAX_EVENTS_PER_ACCOUNT {
            let drain_to = account.events.len() - MAX_EVENTS_PER_ACCOUNT;
            account.events.drain(..drain_to);
        }
    })
}

// 入参都是本次吊销记录的显式字段（产品 / 区域 / 账号 / 码 / 指纹 / 来源 / 详情 / 时刻），局部放行 too_many_arguments。
#[allow(clippy::too_many_arguments)]
fn record_revocation_at(
    path: &Path,
    product: &str,
    region: &str,
    account_id: &str,
    code: Option<i64>,
    rt_fp: Option<&str>,
    source: &str,
    detail: &str,
    at: i64,
) -> Result<Option<RevocationInsight>, String> {
    if account_id.trim().is_empty() {
        return Ok(None);
    }
    let mut insight_out = None;
    with_store_locked(path, at, |store| {
        let key = account_key(product, region, account_id);
        let account = store.accounts.entry(key).or_default();
        let ms_since_refresh = account
            .last_refresh_at
            .map(|refreshed| at.saturating_sub(refreshed))
            .filter(|delta| *delta >= 0);
        let verdict = match rt_fp.filter(|value| !value.trim().is_empty()) {
            Some(fingerprint) if account.last_refresh_rt_fp.as_deref() == Some(fingerprint) => {
                VERDICT_EXTERNAL
            }
            Some(fingerprint)
                if account.last_refresh_previous_rt_fp.as_deref() == Some(fingerprint) =>
            {
                VERDICT_REUSE
            }
            _ => VERDICT_UNKNOWN,
        };
        let detail = {
            let redacted = crate::modules::runtime_log::redact(detail);
            let trimmed: String = redacted.chars().take(160).collect();
            (!trimmed.trim().is_empty()).then_some(trimmed)
        };
        account.last_revoke_at = Some(at);
        account.last_revoke_rt_fp = rt_fp.map(str::to_string);
        account.last_revoke_reason = detail.clone();
        account.events.push(HealthEvent {
            at,
            kind: "revoked".to_string(),
            code,
            rt_fp: rt_fp.map(str::to_string),
            ms_since_refresh,
            verdict: Some(verdict.to_string()),
            source: Some(source.to_string()),
            detail,
            platform: Some(product.to_string()),
            scope: Some(region.to_string()),
        });
        if account.events.len() > MAX_EVENTS_PER_ACCOUNT {
            let drain_to = account.events.len() - MAX_EVENTS_PER_ACCOUNT;
            account.events.drain(..drain_to);
        }
        insight_out = Some(RevocationInsight {
            verdict: verdict.to_string(),
            ms_since_refresh,
            previous_refresh_at: account.last_refresh_at,
        });
    })?;
    Ok(insight_out)
}

/// 记一次刷新成功（刷新前后的 refresh-token 指纹，可选）。
///
/// 失败只写运行日志，**绝不**影响刷新结果 —— 台账是旁路能力。
pub fn record_refresh_success(
    product: &str,
    region: &str,
    account_id: &str,
    previous_rt_fp: Option<&str>,
    new_rt_fp: Option<&str>,
) {
    if let Err(error) = record_refresh_success_at(
        &store_path(),
        product,
        region,
        account_id,
        previous_rt_fp,
        new_rt_fp,
        now_ms(),
    ) {
        crate::modules::runtime_log::warn("credential", format!("记录刷新成功失败: {error}"));
    }
}

/// 记一次凭据被拒（刷新失败 / 网关 401·403 / 12153）。
///
/// 返回「距上次刷新多久、指纹归因」的即时结论；调用方只在真正可疑
/// （例如刷新后 24h 内被吊销）时打一条运行日志，避免把常态的 access token
/// 过期刷成告警。
pub fn record_revocation(
    product: &str,
    region: &str,
    account_id: &str,
    code: Option<i64>,
    rt_fp: Option<&str>,
    source: &str,
    detail: &str,
) -> Option<RevocationInsight> {
    match record_revocation_at(
        &store_path(),
        product,
        region,
        account_id,
        code,
        rt_fp,
        source,
        detail,
        now_ms(),
    ) {
        Ok(insight) => {
            // 通知中心：默认关闭；若用户启用了凭据告警渠道，在运行时内异步派发（同账号 5 分钟去重）。
            crate::modules::notify::spawn_credential_alert(
                product, region, account_id, code, source, detail,
            );
            insight
        }
        Err(error) => {
            crate::modules::runtime_log::warn("credential", format!("记录凭据吊销失败: {error}"));
            None
        }
    }
}

/// 近 `days` 天的聚合（按产品 + 可选区域过滤）。返回**可直接下发前端**的 JSON。
pub fn summary(product: &str, region: Option<&str>, days: i64) -> Value {
    let days = days.clamp(1, 90);
    match summary_at(&store_path(), product, region, days, now_ms()) {
        Ok(value) => value,
        Err(error) => json!({
            "ok": false,
            "error": error,
            "windowDays": days,
            "accounts": [],
            "totals": {},
        }),
    }
}

/// B1 · 单账号事件时间线（账号抽屉只读展示用）。
///
/// 返回按时刻升序的事件流：刷新成功 / 被吊销 / 归因 / 距上次刷新间隔，
/// 供前端在账号详情抽屉里画时间线。台账损坏时返回 `ok:false` 与空事件数组，
/// 不抛错到 UI。
pub fn timeline(product: &str, region: Option<&str>, account_id: &str) -> Value {
    match timeline_at(&store_path(), product, region, account_id, now_ms()) {
        Ok(value) => value,
        Err(error) => json!({ "ok": false, "error": error, "events": [] }),
    }
}

fn timeline_at(
    path: &Path,
    product: &str,
    region: Option<&str>,
    account_id: &str,
    at: i64,
) -> Result<Value, String> {
    let store = read_store(path)?;
    let key = account_key(product, region.unwrap_or(""), account_id);
    let events: Vec<Value> = store
        .accounts
        .get(&key)
        .map(|health| {
            health
                .events
                .iter()
                .map(|event| {
                    json!({
                        "at": event.at,
                        "kind": event.kind,
                        "code": event.code,
                        "verdict": event.verdict,
                        "source": event.source,
                        "detail": event.detail,
                        "msSinceRefresh": event.ms_since_refresh,
                        "platform": event.platform,
                        "scope": event.scope,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(json!({
        "ok": true,
        "product": product,
        "region": region.unwrap_or(""),
        "accountId": account_id,
        "events": events,
        "generatedAt": at,
    }))
}

/// B5 · 刷新成功后 `minutes` 分钟内又被吊销的账号预警清单（概览待办数据源）。
///
/// 口径沿用健康台账：只认「有指纹归因」的吊销事件；阈值内的账号上概览冒一条
/// 待办。本函数只读，不做任何治理动作。
pub fn pending_alerts(minutes: i64) -> Value {
    match pending_alerts_at(&store_path(), minutes, now_ms()) {
        Ok(value) => value,
        Err(error) => json!({ "ok": false, "error": error, "alerts": [] }),
    }
}

fn pending_alerts_at(path: &Path, minutes: i64, at: i64) -> Result<Value, String> {
    let store = read_store(path)?;
    let threshold = minutes.clamp(1, 60 * 24) * 60_000;
    let mut alerts: Vec<Value> = Vec::new();
    for (key, health) in &store.accounts {
        let Some((product, region, account_id)) = parse_key(key) else {
            continue;
        };
        let Some(last) = health.events.iter().filter(|e| e.kind == "revoked").last() else {
            continue;
        };
        let within = last
            .ms_since_refresh
            .is_some_and(|delta| delta >= 0 && delta <= threshold);
        if within {
            alerts.push(json!({
                "product": product,
                "region": region,
                "accountId": account_id,
                "accountLabel": masked_account(account_id),
                "verdict": last.verdict,
                "msSinceRefresh": last.ms_since_refresh,
                "reason": last.detail,
                "lastRevokeAt": health.last_revoke_at,
            }));
        }
    }
    alerts.sort_by(|left, right| {
        left.get("msSinceRefresh")
            .and_then(Value::as_i64)
            .unwrap_or(i64::MAX)
            .cmp(
                &right
                    .get("msSinceRefresh")
                    .and_then(Value::as_i64)
                    .unwrap_or(i64::MAX),
            )
    });
    Ok(json!({ "ok": true, "windowMinutes": minutes, "alerts": alerts, "generatedAt": at }))
}

fn summary_at(
    path: &Path,
    product: &str,
    region: Option<&str>,
    days: i64,
    at: i64,
) -> Result<Value, String> {
    let store = read_store(path)?;
    let cutoff = at.saturating_sub(days.saturating_mul(DAY_MS));
    let product = product.trim().to_ascii_lowercase();
    let region = region.map(|value| value.trim().to_ascii_lowercase());
    let mut accounts: Vec<Value> = Vec::new();
    let mut total_refreshes = 0i64;
    let mut total_revocations = 0i64;
    let mut total_within_1h = 0i64;
    let mut total_within_6h = 0i64;
    let mut total_within_24h = 0i64;

    for (key, health) in &store.accounts {
        let Some((key_product, key_region, account_id)) = parse_key(key) else {
            continue;
        };
        if key_product != product {
            continue;
        }
        if region.as_deref().is_some_and(|wanted| wanted != key_region) {
            continue;
        }
        let mut refreshes = 0i64;
        let mut revocations = 0i64;
        let mut within_1h = 0i64;
        let mut within_6h = 0i64;
        let mut within_24h = 0i64;
        let mut external = 0i64;
        let mut reuse = 0i64;
        let mut unknown = 0i64;
        let mut last_event_at = 0i64;
        for event in &health.events {
            if event.at < cutoff || event.at > at {
                continue;
            }
            last_event_at = last_event_at.max(event.at);
            match event.kind.as_str() {
                "refreshOk" => refreshes += 1,
                "revoked" => {
                    revocations += 1;
                    if let Some(delta) = event.ms_since_refresh.filter(|value| *value >= 0) {
                        if delta <= HOUR_MS {
                            within_1h += 1;
                        }
                        if delta <= 6 * HOUR_MS {
                            within_6h += 1;
                        }
                        if delta <= 24 * HOUR_MS {
                            within_24h += 1;
                        }
                    }
                    match event.verdict.as_deref() {
                        Some(VERDICT_EXTERNAL) => external += 1,
                        Some(VERDICT_REUSE) => reuse += 1,
                        _ => unknown += 1,
                    }
                }
                _ => {}
            }
        }
        if refreshes == 0 && revocations == 0 {
            continue;
        }
        total_refreshes += refreshes;
        total_revocations += revocations;
        total_within_1h += within_1h;
        total_within_6h += within_6h;
        total_within_24h += within_24h;
        accounts.push(json!({
            "accountId": account_id,
            "accountLabel": masked_account(account_id),
            "region": key_region,
            "refreshes": refreshes,
            "revocations": revocations,
            "revokedWithin1h": within_1h,
            "revokedWithin6h": within_6h,
            "revokedWithin24h": within_24h,
            "externalRevocations": external,
            "reuseSuspected": reuse,
            "unknownVerdicts": unknown,
            "lastRefreshAt": health.last_refresh_at,
            "lastRevokeAt": health.last_revoke_at,
            "lastRevokeReason": health.last_revoke_reason,
            "lastEventAt": last_event_at,
            "suspectedExternal": external > 0,
        }));
    }
    accounts.sort_by(|left, right| {
        let left_at = left.get("lastEventAt").and_then(Value::as_i64).unwrap_or(0);
        let right_at = right
            .get("lastEventAt")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        right_at.cmp(&left_at)
    });
    Ok(json!({
        "ok": true,
        "windowDays": days,
        "generatedAt": at,
        "accounts": accounts,
        "totals": {
            "accounts": accounts.len(),
            "refreshes": total_refreshes,
            "revocations": total_revocations,
            "revokedWithin1h": total_within_1h,
            "revokedWithin6h": total_within_6h,
            "revokedWithin24h": total_within_24h,
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-credential-{name}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(STORE_FILE)
    }

    #[test]
    fn http_status_from_error_reads_status_or_none() {
        // 各平台错误串形态：`HTTP 401 …` / `(HTTP 429)` / `HTTP 403 详情`。
        assert_eq!(
            http_status_from_error("刷新令牌失败: HTTP 401 凭据已失效"),
            Some(401)
        );
        assert_eq!(
            http_status_from_error("解析响应失败 (HTTP 429): 限流"),
            Some(429)
        );
        assert_eq!(
            http_status_from_error("PAT 交换失败: HTTP 403 禁止"),
            Some(403)
        );
        // 业务码拒绝 / 网络层失败：没有 HTTP 状态 ⇒ None，不伪造 0。
        assert_eq!(
            http_status_from_error("code=12153: refresh_token 已失效"),
            None
        );
        assert_eq!(http_status_from_error("请求失败: 无法连接到主机"), None);
        assert_eq!(http_status_from_error(""), None);
    }

    #[test]
    fn revocation_of_the_token_we_just_received_is_external() {
        let path = temp_path("external");
        record_refresh_success_at(
            &path,
            "workbuddy",
            "cn",
            "uid-1",
            Some("old00000"),
            Some("new00000"),
            1_000,
        )
        .unwrap();
        let insight = record_revocation_at(
            &path,
            "workbuddy",
            "cn",
            "uid-1",
            Some(401),
            Some("new00000"),
            "refresh",
            "invalid_grant",
            2_000,
        )
        .unwrap()
        .unwrap();
        assert_eq!(insight.verdict, VERDICT_EXTERNAL);
        assert_eq!(insight.ms_since_refresh, Some(1_000));
        assert!(insight.within_hours(1));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn revocation_of_the_previous_token_is_reuse_suspected() {
        let path = temp_path("reuse");
        record_refresh_success_at(
            &path,
            "workbuddy",
            "cn",
            "uid-2",
            Some("old11111"),
            Some("new11111"),
            1_000,
        )
        .unwrap();
        let insight = record_revocation_at(
            &path,
            "workbuddy",
            "cn",
            "uid-2",
            Some(401),
            Some("old11111"),
            "refresh",
            "invalid_grant",
            2_000,
        )
        .unwrap()
        .unwrap();
        assert_eq!(insight.verdict, VERDICT_REUSE);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn missing_fingerprint_is_unknown_and_does_not_invent_a_verdict() {
        let path = temp_path("unknown");
        let insight = record_revocation_at(
            &path,
            "workbuddy",
            "cn",
            "uid-3",
            Some(403),
            None,
            "gateway",
            "forbidden",
            5_000,
        )
        .unwrap()
        .unwrap();
        assert_eq!(insight.verdict, VERDICT_UNKNOWN);
        assert_eq!(insight.ms_since_refresh, None);
        assert!(!insight.within_hours(24));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn summary_counts_only_events_inside_the_window() {
        let path = temp_path("summary");
        let day = DAY_MS;
        record_refresh_success_at(
            &path,
            "workbuddy",
            "cn",
            "uid-4",
            Some("aaaa0000"),
            Some("bbbb0000"),
            10 * day,
        )
        .unwrap();
        record_revocation_at(
            &path,
            "workbuddy",
            "cn",
            "uid-4",
            Some(401),
            Some("bbbb0000"),
            "refresh",
            "revoked",
            10 * day + HOUR_MS,
        )
        .unwrap();
        // 窗口外的一条（第 1 天），不应计入近 7 天。
        record_revocation_at(
            &path,
            "workbuddy",
            "cn",
            "uid-4",
            Some(401),
            Some("bbbb0000"),
            "gateway",
            "old",
            1 * day,
        )
        .unwrap();
        let summary = summary_at(&path, "workbuddy", Some("cn"), 7, 11 * day).unwrap();
        assert_eq!(summary["totals"]["refreshes"], 1);
        assert_eq!(summary["totals"]["revocations"], 1);
        assert_eq!(summary["totals"]["revokedWithin1h"], 1);
        let account = &summary["accounts"][0];
        assert_eq!(account["externalRevocations"], 1);
        assert_eq!(account["accountId"], "uid-4");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn empty_store_is_treated_as_new() {
        let path = temp_path("empty");
        std::fs::write(&path, b"").unwrap();
        record_refresh_success_at(
            &path,
            "workbuddy",
            "cn",
            "uid-6",
            Some("old66666"),
            Some("new66666"),
            1_000,
        )
        .expect("空文件应视为新台账，而不是损坏");
        let summary = summary_at(&path, "workbuddy", Some("cn"), 7, 2_000).unwrap();
        assert_eq!(summary["totals"]["refreshes"], 1);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// WS-10 迁移到 state_store：磁盘产物仍是 pretty JSON（camelCase、无尾随换行），
    /// 锁文件固定为 `<台账>.json.lock` 常驻；空锁文件不得被当成台账状态读取。
    #[test]
    fn disk_format_is_pretty_json_and_lock_uses_base_convention() {
        let path = temp_path("disk-format");
        record_refresh_success_at(
            &path,
            "workbuddy",
            "cn",
            "uid-fmt",
            Some("old00000"),
            Some("new00000"),
            1_000,
        )
        .unwrap();

        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("\n  \"accounts\""), "应为 pretty JSON：{raw}");
        assert!(!raw.ends_with('\n'), "基座 pretty 产物无尾随换行");
        let parsed: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(
            parsed["accounts"]["workbuddy:cn:uid-fmt"]["lastRefreshAt"],
            json!(1_000)
        );

        // 锁文件按基座约定常驻，内容为空（advisory 占位，Drop 不删除）。
        let lock = path.with_file_name("credential_health.json.lock");
        assert!(lock.exists(), "锁文件应常驻：{}", lock.display());
        assert!(
            std::fs::read(&lock).unwrap().is_empty(),
            "锁文件是占位空文件"
        );

        // 空锁文件不是合法台账 JSON：基座 fail-closed 读取必须报错（不会把锁当状态读）。
        assert!(
            state_store::load_json::<HealthStore>(&lock).is_err(),
            "锁文件不得被当成台账状态读取"
        );

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// B1 · 三平台（workbuddy / trae / qoder）各一条「刷新成功 → 被吊销 → 归因」时间线。
    #[test]
    fn timeline_covers_three_platforms_with_verdict() {
        for (product, region, uid) in [
            ("workbuddy", "cn", "uid-wb"),
            ("trae", "cn", "uid-trae"),
            ("qoder", "global", "uid-qoder"),
        ] {
            let path = temp_path(product);
            record_refresh_success_at(
                &path,
                product,
                region,
                uid,
                Some("old00000"),
                Some("new00000"),
                1_000,
            )
            .unwrap();
            record_revocation_at(
                &path,
                product,
                region,
                uid,
                Some(401),
                Some("new00000"),
                "refresh",
                "invalid_grant",
                2_000,
            )
            .unwrap();

            let timeline = timeline_at(&path, product, Some(region), uid, 3_000).unwrap();
            let events = timeline["events"].as_array().unwrap();
            assert_eq!(events.len(), 2, "{product} 时间线应有刷新与吊销两条");
            assert_eq!(events[0]["kind"], json!("refreshOk"));
            assert_eq!(events[1]["kind"], json!("revoked"));
            assert_eq!(events[1]["verdict"], json!(VERDICT_EXTERNAL));
            // 事件上必须带上平台 / 作用域。
            assert_eq!(events[0]["platform"], json!(product));
            assert_eq!(events[0]["scope"], json!(region));
            let _ = std::fs::remove_dir_all(path.parent().unwrap());
        }
    }

    #[test]
    fn corrupt_store_is_not_overwritten() {
        let path = temp_path("corrupt");
        std::fs::write(&path, b"{not-json").unwrap();
        let result = record_revocation_at(
            &path,
            "workbuddy",
            "cn",
            "uid-5",
            Some(401),
            None,
            "refresh",
            "revoked",
            1_000,
        );
        assert!(result.is_err(), "损坏的台账必须拒绝写入，而不是被空表覆盖");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{not-json");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
