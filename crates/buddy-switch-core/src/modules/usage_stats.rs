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

use usage_stats_aggregate::{build_logs, build_overview};
use usage_stats_forecast::build_forecast;
use usage_stats_model::{money6, parse_price, PricingEntry, UsageStore};
use usage_stats_pricing::effective_pricing_entries;
use usage_stats_quality::build_quality_ledger;
use usage_stats_scan::{reprice_all_records, scan_and_merge};

#[path = "usage_stats_model.rs"]
mod usage_stats_model;
#[path = "usage_stats_pricing.rs"]
mod usage_stats_pricing;
#[path = "usage_stats_scan.rs"]
mod usage_stats_scan;
#[path = "usage_stats_aggregate.rs"]
mod usage_stats_aggregate;
#[path = "usage_stats_forecast.rs"]
mod usage_stats_forecast;
#[path = "usage_stats_quality.rs"]
mod usage_stats_quality;
#[path = "usage_stats_models_dev.rs"]
mod usage_stats_models_dev;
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
