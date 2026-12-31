//! cc-switch「使用量（Usage Dashboard）」移植 —— 后端入口。
//!
//! 宿主两侧（Tauri command `usage_stats_*` / HTTP `/api/usage-stats/*`）已接好，
//! 本模块对外暴露 7 个入口，入参/出参均为 JSON `Value`（契约见
//! `src/lib/api/usage-stats.ts` 与 `.tmp-review/fix2-phase2-contract.md`）。实现拆在同目录私有子模块：
//!
//! - [`usage_stats_model`]：记录 / 快照 / 定价数据结构、原子 JSON 存储、金额与日期工具；
//! - [`usage_stats_pricing`]：内置默认价表 + 用户覆盖价合并与模型匹配；
//! - [`usage_stats_scan`]：Claude Code / Codex 会话日志扫描、解析、去重与同步；
//! - [`usage_stats_aggregate`]：过滤、`overview` 聚合与 `logs` 分页（含 offset/hasMore）；
//! - [`usage_stats_forecast`]：A3 本月耗尽预测纯函数；
//! - [`usage_stats_quality`]：A4 模型 × 账号质量账本聚合。
//!
//! 持久化目录：`store_dir()/usage_stats/`（`records.json` 快照 + `pricing.json` 覆盖价）。
//! 会话日志本身没有 provider 概念，Claude / Codex 记录分别归并到
//! `claude-code-sessions` / `codex-sessions`（口径见 `usage_stats_scan` 模块头）。

use std::path::PathBuf;

use serde_json::{json, Value};

use usage_stats_aggregate::{build_logs, build_overview, build_request_detail};
use usage_stats_forecast::build_forecast;
use usage_stats_model::{money6, parse_price, PricingEntry, PricingSyncMeta, UsageStore};
use usage_stats_pricing::effective_pricing_entries;
use usage_stats_quality::build_quality_ledger;
use usage_stats_scan::{reprice_all_records, scan_and_merge};

#[path = "usage_stats_model.rs"]
mod usage_stats_model;
#[path = "usage_stats_pricing.rs"]
mod usage_stats_pricing;
#[path = "usage_stats_scan.rs"]
mod usage_stats_scan;
#[path = "usage_stats_scan_extra.rs"]
mod usage_stats_scan_extra;
#[path = "usage_stats_peak.rs"]
mod usage_stats_peak;
#[path = "usage_stats_aggregate.rs"]
mod usage_stats_aggregate;
#[path = "usage_stats_forecast.rs"]
mod usage_stats_forecast;
#[path = "usage_stats_quality.rs"]
mod usage_stats_quality;
#[path = "usage_stats_models_dev.rs"]
mod usage_stats_models_dev;
#[path = "usage_stats_settings.rs"]
mod usage_stats_settings;
#[path = "usage_stats_events.rs"]
pub mod events;

/// 用量总览：`{ startDate?, endDate?, appType?, providerName?, model? }` →
/// `{ summary, daily, providers, models, appTypes, firstDate, lastSync }`。
pub fn overview(payload: Value) -> Result<Value, String> {
    build_overview(&UsageStore::default_store(), payload)
}

/// 请求明细分页：`{ filters?, page?, pageSize? }` → `{ data, total, page, pageSize }`。
pub fn logs(payload: Value) -> Result<Value, String> {
    build_logs(&UsageStore::default_store(), payload)
}

/// 单条请求明细（对齐 cc-switch `get_request_detail`）：`{ requestId }` →
/// `{ found, record }`；找不到时 `found=false`、`record=null`（诚实空态，不报错、不造记录）。
pub fn request_detail(payload: Value) -> Result<Value, String> {
    build_request_detail(&UsageStore::default_store(), payload)
}

/// A3 本月耗尽预测：`{ days? }`（days 前向兼容保留，v1 固定自然月口径）→
/// `{ monthStart, asOf, monthToDateUsd, elapsedDays, daysInMonth, remainingDays,
/// dailyAvgUsd, forecastUsd, basis }`。B2 暴露为只读命令 `get_quota_forecast`。
pub fn forecast(payload: Value) -> Result<Value, String> {
    build_forecast(&UsageStore::default_store(), payload)
}

/// A4 质量账本：`{ days? }`（默认 30）→ `{ days, generatedAt, groups[], totals }`，
/// 按模型 × 账号聚合成功率 / 平均延迟 / token / 成本 / 最高频错误。
/// B2 暴露为只读命令 `get_quality_ledger`。
pub fn quality_ledger(payload: Value) -> Result<Value, String> {
    build_quality_ledger(&UsageStore::default_store(), payload)
}

/// 会话日志扫描导入：`{}` → `{ imported, skipped, reconciled, filesScanned, suspectedDuplicates, deferredFiles, errors }`。
/// `reconciled` 为本轮对存量记录的回填/重算条数（codex unknown 模型补全、零成本记录按新价表重算）。
pub fn sync(_payload: Value) -> Result<Value, String> {
    let store = UsageStore::default_store();
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let outcome = scan_and_merge(&store, &home)?;
    serde_json::to_value(outcome).map_err(|e| format!("序列化同步结果失败：{e}"))
}

/// 模型定价清单：`{}` → `ModelPricing[]`（内置 + 用户已保存覆盖）。
pub fn pricing(_payload: Value) -> Result<Value, String> {
    let store = UsageStore::default_store();
    let overrides = store.load_pricing_overrides().entries;
    // 第五轮：v4_policies.pricing.modelOverrides 优先级最高（契约 §3）。
    let policies = crate::modules::v4_policies::load_v4_policies();
    let entries = effective_pricing_entries(&overrides, &policies);
    let value: Vec<Value> = entries
        .iter()
        .map(|e| {
            json!({
                "modelId": e.model_id,
                "displayName": e.display_name,
                "inputCostPerMillion": e.input_cost_per_million,
                "outputCostPerMillion": e.output_cost_per_million,
                "cacheReadCostPerMillion": e.cache_read_cost_per_million,
                "cacheCreationCostPerMillion": e.cache_creation_cost_per_million,
            })
        })
        .collect();
    Ok(Value::Array(value))
}

/// 保存模型定价：`{ entries: ModelPricing[] }` → `{ updated }`。
///
/// 按 `modelId` upsert 到 `pricing.json`；四项单价解析为非负 f64 后统一格式化为
/// 6 位小数字符串（非法值按 0 处理，不整体失败）。
pub fn save_pricing(payload: Value) -> Result<Value, String> {
    let store = UsageStore::default_store();
    let raw_entries = payload
        .get("entries")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let mut file = store.load_pricing_overrides();
    let mut updated = 0u64;
    for raw in raw_entries {
        let model_id = raw
            .get("modelId")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        if model_id.is_empty() {
            continue;
        }
        let display_name = raw
            .get("displayName")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let entry = PricingEntry {
            model_id: model_id.to_string(),
            display_name,
            input_cost_per_million: money6(parse_price(
                raw.get("inputCostPerMillion").and_then(|v| v.as_str()).unwrap_or("0"),
            )),
            output_cost_per_million: money6(parse_price(
                raw.get("outputCostPerMillion").and_then(|v| v.as_str()).unwrap_or("0"),
            )),
            cache_read_cost_per_million: money6(parse_price(
                raw.get("cacheReadCostPerMillion").and_then(|v| v.as_str()).unwrap_or("0"),
            )),
            cache_creation_cost_per_million: money6(parse_price(
                raw.get("cacheCreationCostPerMillion").and_then(|v| v.as_str()).unwrap_or("0"),
            )),
        };
        // 大小写不敏感 upsert（与 merge_pricing 的键口径一致）。
        if let Some(existing) = file
            .entries
            .iter_mut()
            .find(|e| e.model_id.eq_ignore_ascii_case(&entry.model_id))
        {
            *existing = entry;
        } else {
            file.entries.push(entry);
        }
        updated += 1;
    }

    store.save_pricing(&file)?;

    // 计费自动更新：定价落盘后按最新有效价表（内置 < pricing.json < v4 覆盖）
    // 全量重算存量记录成本，使历史 / 汇总 / 趋势成本随价格变更自动刷新；
    // 有重算落盘时通知前端失效重取（Tauri 事件 / SSE）。
    let repriced = reprice_with_store(&store, &crate::modules::v4_policies::load_v4_policies())?;
    events::notify_records_changed();

    Ok(json!({ "updated": updated, "repriced": repriced }))
}

/// 按最新有效价表（内置 < pricing.json < v4 覆盖）重算存量记录成本。
///
/// 抽取为 store 入参的内部函数：`save_pricing`、`models.dev` 同步与 v4 覆盖价
/// 保存（R1-4）共用同一套重算 + 通知口径，避免各处各写一遍价表合并逻辑。
fn reprice_with_store(store: &UsageStore, policies: &Value) -> Result<u64, String> {
    let overrides = store.load_pricing_overrides().entries;
    let entries = effective_pricing_entries(&overrides, policies);
    reprice_all_records(store, &entries, policies)
}

/// R1-4：v4 覆盖价（`pricing.modelOverrides`）落盘后调用。
///
/// 按最新 policies 重算存量记录成本并通知事件中枢，使前端失效重取；
/// 重算本身幂等（无变化不落盘），通知为尽力而为。返回被重算条数。
pub fn reprice_after_policy_save() -> Result<u64, String> {
    let store = UsageStore::default_store();
    let policies = crate::modules::v4_policies::load_v4_policies();
    let repriced = reprice_with_store(&store, &policies)?;
    events::notify_records_changed();
    Ok(repriced)
}

/// R1-3：models.dev 在线价同步入口（拉取目录 → 合并 pricing.json → 重算存量 → 通知）。
///
/// 网络 / 解析失败由子模块包成 `{ ok:false, lastError }`，不抛错、不清空本地价表。
pub async fn models_dev_sync(payload: Value) -> Result<Value, String> {
    let store = UsageStore::default_store();
    usage_stats_models_dev::sync_models_dev(&store, &payload).await
}

/// 应用启动级 models.dev 自动同步（固定 `force=false`，尊重 `autoSyncEnabled` 与 6h 窗口）。
///
/// 供 Tauri `setup` / server `serve` 后台 `spawn` 调用：显式关闭或 6h 内新鲜时
/// 直接 skip 且不触网；`Due` 时复用 [`models_dev_sync`]。skip / 失败均不抛错阻断启动，
/// 宿主侧只需 `if let Err(e) = … { 记录日志 }`。
pub async fn models_dev_startup_sync() -> Result<Value, String> {
    usage_stats_models_dev::models_dev_startup_sync().await
}

/// P5 models.dev KeepFresh 后台任务：每小时检查一次（6h 新鲜度由 core 决策），失败不抛出。
///
/// 宿主在启动级同步 spawn 之后调用即可；重复调用无额外保护（宿主只调用一次）。
pub fn spawn_models_dev_keepfresh() {
    tokio::spawn(async {
        let period = std::time::Duration::from_secs(
            usage_stats_models_dev::MODELS_DEV_KEEPFRESH_INTERVAL_SECS,
        );
        let mut ticker = tokio::time::interval(period);
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let result = usage_stats_models_dev::models_dev_keepfresh_tick().await;
            if result.get("ran").and_then(Value::as_bool) == Some(true)
                && result
                    .get("result")
                    .and_then(|r| r.get("ok"))
                    .and_then(Value::as_bool)
                    == Some(false)
            {
                crate::modules::runtime_log::warn(
                    "models-dev-keepfresh",
                    "后台刷新失败，保留本地缓存与价表（离线兜底）",
                );
            }
        }
    });
}

/// P5 models.dev KeepFresh 单次 tick（宿主后台任务定时调用）。
pub use usage_stats_models_dev::MODELS_DEV_KEEPFRESH_INTERVAL_SECS;

pub async fn models_dev_keepfresh_tick() -> Value {
    usage_stats_models_dev::models_dev_keepfresh_tick().await
}

/* ────────────────────────────────────────────────────────────────────────
 * 工作流 A（cc-switch 1:1）补齐命令：
 * 删除定价 / 汇率 / 重建 Codex / models.dev 配置读写 / 同步结果记录 / 在线目录。
 * 全部复用既有 store_dir()/usage_stats/ 存储，不引入新依赖、不改 Cargo.toml。
 * ──────────────────────────────────────────────────────────────────────── */

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 删除一条用户自定义定价覆盖（modelId 大小写不敏感）。
/// 命中后按最新有效价表重算存量成本并通知前端；未命中返回 `deleted:false`（不报错）。
pub fn delete_pricing(payload: Value) -> Result<Value, String> {
    let model_id = payload
        .get("modelId")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if model_id.is_empty() {
        return Err("modelId 不能为空".to_string());
    }
    let store = UsageStore::default_store();
    let mut file = store.load_pricing_overrides();
    let deleted = retain_pricing_entry(&mut file.entries, model_id);
    if deleted {
        store.save_pricing(&file)?;
        let repriced = reprice_with_store(&store, &crate::modules::v4_policies::load_v4_policies())?;
        events::notify_records_changed();
        return Ok(json!({ "deleted": true, "modelId": model_id, "repriced": repriced }));
    }
    Ok(json!({ "deleted": false, "modelId": model_id }))
}

/// 纯函数：从覆盖价列表中移除指定 modelId（大小写不敏感），返回是否移除。
fn retain_pricing_entry(entries: &mut Vec<PricingEntry>, model_id: &str) -> bool {
    let before = entries.len();
    entries.retain(|e| !e.model_id.eq_ignore_ascii_case(model_id));
    entries.len() < before
}

/// 读取 models.dev 同步配置（自动同步开关 / 常用模型 / 选中与排除 key / 最近同步状态）。
pub fn models_dev_config_get(_payload: Value) -> Result<Value, String> {
    let store = UsageStore::default_store();
    let file = store.load_pricing_overrides();
    let meta = file.meta.as_ref();
    Ok(json!({
        "config": {
            "autoSyncEnabled": meta.and_then(|m| m.auto_sync_enabled).unwrap_or(true),
            "includeCommonModels": meta.and_then(|m| m.include_common_models).unwrap_or(true),
            "selectedModelKeys": meta.and_then(|m| m.selected_model_keys.clone()).unwrap_or_default(),
            "excludedCommonModelKeys": meta.and_then(|m| m.excluded_common_model_keys.clone()).unwrap_or_default(),
            "lastSyncAt": meta.and_then(|m| m.last_sync_at),
            "lastSyncError": meta.and_then(|m| m.last_error.clone()),
        },
        "configPath": store.dir().join("pricing.json").to_string_lossy(),
    }))
}

/// 保存 models.dev 同步配置（部分字段合并；数组整体替换）。
pub fn save_models_dev_config(payload: Value) -> Result<Value, String> {
    let config = payload.get("config").ok_or("缺少 config 字段")?;
    let store = UsageStore::default_store();
    let mut file = store.load_pricing_overrides();
    let meta = file.meta.get_or_insert_with(PricingSyncMeta::default);
    apply_models_dev_config(meta, config);
    store.save_pricing(&file)?;
    Ok(json!({ "saved": true }))
}

/// 纯函数：把前端 config 合并进持久化 meta（仅更新出现的字段）。
fn apply_models_dev_config(meta: &mut PricingSyncMeta, config: &Value) {
    if let Some(v) = config.get("autoSyncEnabled").and_then(Value::as_bool) {
        meta.auto_sync_enabled = Some(v);
    }
    if let Some(v) = config.get("includeCommonModels").and_then(Value::as_bool) {
        meta.include_common_models = Some(v);
    }
    if let Some(arr) = config.get("selectedModelKeys").and_then(Value::as_array) {
        meta.selected_model_keys = Some(
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect(),
        );
    }
    if let Some(arr) = config.get("excludedCommonModelKeys").and_then(Value::as_array) {
        meta.excluded_common_model_keys = Some(
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect(),
        );
    }
}

/// 记录一次 models.dev 同步结果（手动同步 / 后台同步后回写最近时间与错误）。
/// `syncedAt` 为 null 时不更新时间；`error` 为 null 时清空错误。
pub fn record_models_dev_sync_result(payload: Value) -> Result<Value, String> {
    let synced_at = payload.get("syncedAt").and_then(Value::as_i64);
    let error = payload.get("error").and_then(Value::as_str).map(str::to_string);
    let store = UsageStore::default_store();
    let mut file = store.load_pricing_overrides();
    let meta = file.meta.get_or_insert_with(PricingSyncMeta::default);
    if let Some(ts) = synced_at {
        meta.last_sync_at = Some(ts);
    }
    meta.last_error = error;
    store.save_pricing(&file)?;
    Ok(json!({ "recorded": true }))
}

/// 读取用量页偏好设置（A2：usageDisplay / 刷新间隔 / 会话自动同步）。
pub fn settings_get(payload: Value) -> Result<Value, String> {
    usage_stats_settings::settings_get(payload)
}

/// 保存用量页偏好设置（部分字段合并；usageDisplay 整体替换）。
pub fn settings_save(payload: Value) -> Result<Value, String> {
    usage_stats_settings::settings_save(payload)
}

/// 拉取 models.dev 在线目录（供模型选择器）：
/// `{ providers: [{ id, name, models:[{ key, id, normalizedId, name, releaseDate, common, input, output, cacheRead, cacheWrite }] }], fetchedAt }`。
/// `common` 由 core 按 cc-switch 家族规则计算，前端选择器据此打「常见」标记。
pub async fn models_dev_catalog(payload: Value) -> Result<Value, String> {
    let store = UsageStore::default_store();
    let result = usage_stats_models_dev::catalog_models_dev_cached(&store, &payload).await?;
    let ok = result.get("ok").and_then(Value::as_bool).unwrap_or(false);
    let stale = result.get("stale").and_then(Value::as_bool).unwrap_or(false);
    let last_error = result.get("lastError").and_then(Value::as_str).map(str::to_string);
    if !ok && !stale {
        return Err(last_error.unwrap_or_else(|| "models.dev 响应无法解析".to_string()));
    }
    let mut catalog = result.get("catalog").cloned().unwrap_or_else(|| json!({ "providers": [] }));
    if let Some(obj) = catalog.as_object_mut() {
        obj.insert(
            "fetchedAt".to_string(),
            result.get("fetchedAt").cloned().unwrap_or_else(|| json!(now_ms())),
        );
        obj.insert("stale".to_string(), json!(stale));
        obj.insert("ok".to_string(), json!(ok));
        obj.insert(
            "source".to_string(),
            result.get("source").cloned().unwrap_or_else(|| json!("models.dev")),
        );
        if let Some(error) = last_error {
            obj.insert("lastError".to_string(), json!(error));
        }
    }
    Ok(catalog)
}

/// 获取 USD 基准汇率：优先 open.er-api.com，失败回退 floatrates.com；都失败返回错误（不造假）。
pub async fn fetch_exchange_rates(_payload: Value) -> Result<Value, String> {
    let primary = crate::modules::config::http_request(
        "https://open.er-api.com/v6/latest/USD",
        "GET",
        None,
        None,
    )
    .await;
    if let Some((rates, source)) = parse_open_er_rates(&primary) {
        return Ok(json!({ "rates": rates, "fetchedAt": now_ms(), "source": source }));
    }
    let fallback = crate::modules::config::http_request(
        "https://www.floatrates.com/daily/usd.json",
        "GET",
        None,
        None,
    )
    .await;
    if let Some(rates) = parse_floatrates(&fallback) {
        return Ok(json!({ "rates": rates, "fetchedAt": now_ms(), "source": "floatrates.com" }));
    }
    Err("汇率服务暂不可用，请稍后重试或在设置中手动填写汇率".to_string())
}

/// 解析 open.er-api.com 响应（兼容 `{code,data}` 信封与裸对象）。
fn parse_open_er_rates(body: &Value) -> Option<(serde_json::Map<String, Value>, &'static str)> {
    let root = body.get("data").filter(|d| d.is_object()).unwrap_or(body);
    let rates = root.get("rates").and_then(Value::as_object)?;
    let mut out = serde_json::Map::new();
    for (k, v) in rates {
        if let Some(n) = v.as_f64() {
            if n.is_finite() && n > 0.0 {
                out.insert(k.clone(), json!(n));
            }
        }
    }
    if out.is_empty() {
        None
    } else {
        Some((out, "open.er-api.com"))
    }
}

/// 解析 floatrates.com 每日 USD 响应：`{ CODE: { rate: number } }`（跳过 USD 自身）。
fn parse_floatrates(body: &Value) -> Option<serde_json::Map<String, Value>> {
    let root = body.get("data").filter(|d| d.is_object()).unwrap_or(body);
    let map = root.as_object()?;
    let mut out = serde_json::Map::new();
    for (code, v) in map {
        if code == "USD" {
            continue;
        }
        if let Some(rate) = v.get("rate").and_then(Value::as_f64) {
            if rate.is_finite() && rate > 0.0 {
                out.insert(code.clone(), json!(rate));
            }
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// 重建 Codex 用量：先从快照移除全部 Codex 记录，再重新扫描 `~/.codex/sessions`。
/// 只影响本机用量统计，不修改原始会话文件。
pub fn rebuild_codex(_payload: Value) -> Result<Value, String> {
    let store = UsageStore::default_store();
    let mut snapshot = store.load_records();
    let before = snapshot.records.len();
    snapshot
        .records
        .retain(|r| !is_codex_record(&r.app_type, &r.provider_id));
    let removed = before - snapshot.records.len();
    store.save_records(&snapshot)?;

    // 增量扫描缓存会让「文件未变」的 Codex 日志直接命中跳过，重建前必须清掉
    // Codex 相关缓存条目，否则刚移除的记录不会被重新导入。
    let mut cache = store.load_scan_cache();
    let cached_before = cache.files.len();
    cache
        .files
        .retain(|key, _| !key.replace('\\', "/").contains("/.codex/"));
    if cache.files.len() != cached_before {
        store.save_scan_cache(&cache)?;
    }

    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let outcome = scan_and_merge(&store, &home)?;
    events::notify_records_changed();

    let mut value = serde_json::to_value(outcome).map_err(|e| format!("序列化重建结果失败：{e}"))?;
    if let Some(obj) = value.as_object_mut() {
        obj.insert("removed".to_string(), json!(removed));
    }
    Ok(value)
}

/// 判定一条记录是否属于 Codex 会话导入（app_type=codex 或 provider_id 含 codex）。
fn is_codex_record(app_type: &str, provider_id: &str) -> bool {
    app_type.eq_ignore_ascii_case("codex") || provider_id.to_lowercase().contains("codex")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entry(id: &str) -> PricingEntry {
        PricingEntry {
            model_id: id.to_string(),
            display_name: id.to_string(),
            input_cost_per_million: "1".to_string(),
            output_cost_per_million: "2".to_string(),
            cache_read_cost_per_million: "0.1".to_string(),
            cache_creation_cost_per_million: "0.2".to_string(),
        }
    }

    #[test]
    fn delete_pricing_is_case_insensitive() {
        let mut entries = vec![sample_entry("gpt-4o"), sample_entry("claude-sonnet")];
        assert!(retain_pricing_entry(&mut entries, "GPT-4O"));
        assert_eq!(entries.len(), 1);
        assert!(!retain_pricing_entry(&mut entries, "missing"));
    }

    #[test]
    fn apply_models_dev_config_merges_partial() {
        let mut meta = PricingSyncMeta::default();
        let cfg = json!({ "autoSyncEnabled": false, "selectedModelKeys": ["a", "b"] });
        apply_models_dev_config(&mut meta, &cfg);
        assert_eq!(meta.auto_sync_enabled, Some(false));
        assert_eq!(
            meta.selected_model_keys,
            Some(vec!["a".to_string(), "b".to_string()])
        );
        assert!(meta.include_common_models.is_none());
    }

    #[test]
    fn parse_open_er_rates_extracts() {
        let body = json!({ "result": "success", "rates": { "CNY": 7.1, "USD": 1 } });
        let (rates, source) = parse_open_er_rates(&body).expect("rates");
        assert_eq!(source, "open.er-api.com");
        assert_eq!(rates.get("CNY").and_then(Value::as_f64), Some(7.1));
    }

    #[test]
    fn parse_floatrates_skips_usd() {
        let body = json!({ "CNY": { "rate": 7.2 }, "USD": { "rate": 1 } });
        let rates = parse_floatrates(&body).expect("rates");
        assert!(rates.contains_key("CNY"));
        assert!(!rates.contains_key("USD"));
    }

    #[test]
    fn codex_predicate_matches_app_and_provider() {
        assert!(is_codex_record("codex", "codex-sessions"));
        assert!(is_codex_record("other", "x-codex-y"));
        assert!(!is_codex_record("claude", "claude-code-sessions"));
    }
}
