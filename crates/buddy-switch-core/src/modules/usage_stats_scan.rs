//! 使用量统计 —— 本机 Agent 会话日志扫描与请求级记录导入。
//!
//! ## 覆盖的 Agent（首版）
//!
//! 1. **Claude Code**：`~/.claude/projects/**/*.jsonl`。
//!    只取 `type=="assistant"` 行的 `message.usage`
//!    （`input_tokens / output_tokens / cache_read_input_tokens /
//!    cache_creation_input_tokens`）、`message.model`、顶层 `timestamp`、`message.id`。
//!    同一 `message.id` 在流式输出中会写多行快照：按「有 stop_reason 优先、否则
//!    output 更大者」在文件内折叠为一条（口径参考 cc-switch `session_usage.rs`）。
//! 2. **Codex**：`~/.codex/sessions/**/*.jsonl`（`YYYY/MM/DD` 布局）。
//!    取 `event_msg` / `token_count` 事件的 `payload.info`：优先用 `last_token_usage`
//!    （本轮增量）；缺失时用 `total_token_usage` 与上一条累计值做**单调差值**，
//!    累计值回退（新会话 / 压缩）时直接取当前累计，避免重复计数。
//! 3. **Gemini CLI**：`~/.gemini/tmp/<project_hash>/chats/session-*.json(l)`。
//!    会话文件 `{ sessionId, messages:[{ type:"gemini", id, model, timestamp,
//!    tokens:{ input, output, thoughts, cached } }] }`；`.jsonl` 按回放规则还原
//!    （同 id 覆盖 / `$set` / `$rewindTo`），同名 `.json` 与 `.jsonl` 并存只认
//!    `.jsonl`。`thoughts` 合并进 output，`cached` 记为 cache_read。
//! 4. **OpenCode**：`~/.local/share/opencode/opencode.db`（SQLite；尊重
//!    `XDG_DATA_HOME` 与 `OPENCODE_DB` 覆盖）。兼容 V1 `session`/`message` 与
//!    V2 `session_v2`/`session_message` 两套表；只取已完成 assistant（及 V2
//!    compaction）消息的 `tokens.{input,output,reasoning,cache.read,cache.write}`。
//!
//! ## 口径说明（会话日志没有 provider 概念）
//!
//! - Claude Code 记录统一归并为 `providerId="claude-code-sessions"`、
//!   `providerName="Claude Code 会话日志"`、`appType="claude-code"`；
//! - Codex 记录统一归并为 `providerId="codex-sessions"`、
//!   `providerName="Codex 会话日志"`、`appType="codex"`；
//! - Gemini 记录归并为 `providerId="gemini-sessions"`、
//!   `providerName="Gemini CLI 会话日志"`、`appType="gemini"`；
//! - OpenCode 记录归并为 `providerId="opencode-sessions"`、
//!   `providerName="OpenCode 会话日志"`、`appType="opencode"`。
//!   后续若接入网关请求日志，可按真实 provider 覆盖这些字段。
//!
//! ## 容错与去重
//!
//! - 坏行（非 JSON / 缺字段）跳过，不整体失败；单文件 IO / 解析错误记入 `errors`
//!   并计入 `deferredFiles`，继续扫描其它文件。
//! - 快照按 `requestId` 全局去重：已在 `records.json` 中的 id 计 `skipped`；
//!   同一轮扫描内重复出现的 id 另计 `suspectedDuplicates`。
//! - 不引入新依赖：仅 `std` + `serde_json` + 本 crate 的 `state_store`。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::usage_stats_model::{
    now_ms, parse_iso_to_ms, PricingEntry, ScanCacheEntry, ScanCacheFile, UsageRecord, UsageStore,
    RECORDS_VERSION,
};
use super::usage_stats_pricing::{
    cost_breakdown_with_v4_overrides, cost_breakdown_with_v4_overrides_tiered,
    effective_pricing_entries,
};
use super::usage_stats_peak::{PeakSchedule, PeakTier};
#[cfg(test)]
use super::usage_stats_pricing::merge_pricing;

/// `sync` 入口返回结构（字段与前端 `SessionSyncResult` 对齐，camelCase 序列化）。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SyncOutcome {
    pub imported: u64,
    pub skipped: u64,
    /// 本轮对存量记录的回填/重算条数（codex unknown 模型补全、零成本记录按新价表重算）。
    pub reconciled: u64,
    pub files_scanned: u64,
    pub suspected_duplicates: u64,
    pub deferred_files: u64,
    pub errors: Vec<String>,
}

/// 解析规则版本：解析口径 / 记录字段变化时 +1，使旧 `scan_cache.json` 整体作废、
/// 强制重扫一轮后再建立新缓存（例如给存量记录回填字段后，需要全量重扫一次）。
///
/// v2：Codex `token_usage_record` / `token_count` 配对去重、`output_tokens` 不再叠加
/// reasoning、`service_tier=priority` 记 2 倍费率、`requestId` 改为 `线程:ordinal`。
/// v4：深寻峰谷档位（pricing_tier）+ 流式 zstd 读取超大 rollout。
const SCAN_CACHE_VERSION: u32 = 4;

/// 文件指纹（`mtime_ms:size`）；读不到元数据返回空串（空指纹永不命中缓存）。
fn file_stamp(path: &Path) -> String {
    let Ok(meta) = fs::metadata(path) else {
        return String::new();
    };
    let mtime_ms = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    format!("{mtime_ms}:{}", meta.len())
}

/// OpenCode SQLite 库指纹：主库 + `-wal` 伴随文件（WAL 模式下新写入可能只在 wal 里）。
fn opencode_stamp(db_path: &Path) -> String {
    let base = file_stamp(db_path);
    if base.is_empty() {
        return base;
    }
    let wal = PathBuf::from(format!("{}-wal", db_path.display()));
    format!("{base}|{}", file_stamp(&wal))
}

/// 待解析的会话日志文件：
/// `app_type` 同时决定解析器（claude-code / codex / gemini / opencode / dsh / agy）。
struct ScanFile {
    app_type: &'static str,
    path: PathBuf,
    /// 缓存 key（路径字符串）。
    key: String,
    /// 本轮读到的指纹；空串表示读不到元数据（解析成功后也不写缓存，下轮重试）。
    stamp: String,
}

/// 扫描 `home` 下的 Agent 会话日志并合并进存储快照。
///
/// `home` 生产侧传 `dirs::home_dir()`；单测传临时目录（在其下构造
/// `.claude/projects` / `.codex/sessions` 夹具）。
///
/// 增量策略：`usage_stats/scan_cache.json` 记录每个文件上次成功解析时的指纹
/// （`mtime_ms:size`）。指纹一致的文件直接跳过（不读盘、不解析，仅把上次的记录条数
/// 计入 `skipped`）；只有新增 / 变化的文件才解析并合并。本轮没有新记录时**不重写**
/// `records.json`（73 MB 级快照），只刷新 scan_cache 的 `lastSync` 标记，避免每分钟
/// 一次的全量重扫 + 全量写盘把界面拖卡。
pub(crate) fn scan_and_merge(store: &UsageStore, home: &Path) -> Result<SyncOutcome, String> {
    let peak_schedule = super::usage_stats_peak::resolve_session_schedule();
    scan_and_merge_with_schedule(store, home, peak_schedule)
}

/// 同 [`scan_and_merge`]，显式指定峰谷时段（`None` = 不分峰谷；单测注入用）。
pub(crate) fn scan_and_merge_with_schedule(
    store: &UsageStore,
    home: &Path,
    peak_schedule: Option<super::usage_stats_peak::PeakSchedule>,
) -> Result<SyncOutcome, String> {
    let mut outcome = SyncOutcome::default();

    // 1) 载入扫描缓存；解析规则版本变化时整体作废，强制全量重扫一轮。
    //    记录快照口径版本落后（如 v1 的 Codex 双计记录）时同样作废缓存并清空旧记录，
    //    由本轮全量重扫重建，避免旧口径数据继续参与汇总。
    let prior_version = store.load_records_arc().version;
    let stale_records = prior_version < RECORDS_VERSION;
    let mut cache = store.load_scan_cache();
    if stale_records || cache.version != SCAN_CACHE_VERSION {
        cache = ScanCacheFile {
            version: SCAN_CACHE_VERSION,
            ..ScanCacheFile::default()
        };
    }

    // 2) 发现全部候选文件，按指纹分成「命中缓存（跳过）」与「待解析」。
    let mut seen_keys: HashSet<String> = HashSet::new();
    let mut pending: Vec<ScanFile> = Vec::new();
    let collect = |app_type: &'static str,
                       path: PathBuf,
                       stamp: String,
                       seen_keys: &mut HashSet<String>,
                       pending: &mut Vec<ScanFile>,
                       outcome: &mut SyncOutcome| {
        outcome.files_scanned += 1;
        let key = path.to_string_lossy().to_string();
        seen_keys.insert(key.clone());
        if !stamp.is_empty() {
            if let Some(entry) = cache.files.get(&key) {
                if entry.fingerprint == stamp {
                    outcome.skipped += entry.records;
                    return;
                }
            }
        }
        pending.push(ScanFile {
            app_type,
            path,
            key,
            stamp,
        });
    };

    let roots: [(&'static str, PathBuf); 2] = [
        ("claude-code", home.join(".claude").join("projects")),
        ("codex", home.join(".codex").join("sessions")),
    ];
    for (app_type, root) in roots {
        if !root.exists() {
            continue;
        }
        let mut files = Vec::new();
        walk_jsonl(&root, &mut files, 0);
        for file in files {
            let stamp = file_stamp(&file);
            collect(app_type, file, stamp, &mut seen_keys, &mut pending, &mut outcome);
        }
    }
    for file in collect_gemini_files(home) {
        let stamp = file_stamp(&file);
        collect("gemini", file, stamp, &mut seen_keys, &mut pending, &mut outcome);
    }
    for file in super::usage_stats_scan_extra::collect_dsh_files(home) {
        let stamp = file_stamp(&file);
        collect("dsh", file, stamp, &mut seen_keys, &mut pending, &mut outcome);
    }
    for file in super::usage_stats_scan_extra::collect_agy_files(home) {
        let stamp = file_stamp(&file);
        collect("agy", file, stamp, &mut seen_keys, &mut pending, &mut outcome);
    }
    let db_path = opencode_db_path(home);
    if db_path.is_file() {
        let stamp = opencode_stamp(&db_path);
        collect("opencode", db_path, stamp, &mut seen_keys, &mut pending, &mut outcome);
    }

    // 3) 清理已消失文件的缓存条目。
    cache.files.retain(|key, _| seen_keys.contains(key));

    // 4) 只解析新增 / 变化的文件。
    let mut changed = stale_records;
    if !pending.is_empty() {
        let mut snapshot = store.load_records();
        if stale_records {
            // 旧口径快照整份丢弃：本轮从零重建（旧 requestId / 双计记录不再保留）。
            snapshot.records.clear();
        }
        let mut known: HashMap<String, UsageRecord> = snapshot
            .records
            .drain(..)
            .map(|record| (record.request_id.clone(), record))
            .collect();
        // 本轮开始前已存在的 requestId：只有这些记录允许被「回填/重算」，
        // 新导入记录本身就是按最新解析逻辑生成的，无需再 reconcile。
        let preexisting: HashSet<String> = known.keys().cloned().collect();

        let overrides = store.load_pricing_overrides().entries;
        // 第五轮：扫描成本估算同样吃 v4_policies 覆盖（优先级 v4 > pricing.json > 内置）。
        let policies = crate::modules::v4_policies::load_v4_policies();
        let entries = effective_pricing_entries(&overrides, &policies);

        let mut scan_seen: HashSet<String> = HashSet::new();
        // 本轮重扫解析出的全部记录（含因去重被跳过的），按 requestId 索引，
        // 供存量 unknown 记录回填模型 / 重算成本使用。
        let mut scanned_by_id: HashMap<String, UsageRecord> = HashMap::new();

        for file in &pending {
            let parsed = match file.app_type {
                "claude-code" => parse_claude_file(&file.path, &entries, &policies),
                "codex" => parse_codex_file(&file.path, &entries, &policies),
                "gemini" => parse_gemini_file(&file.path, &entries, &policies),
                "dsh" => super::usage_stats_scan_extra::parse_dsh_file(&file.path, &entries, &policies),
                "agy" => super::usage_stats_scan_extra::parse_agy_file(&file.path, &entries, &policies),
                _ => parse_opencode_db(&file.path, &entries, &policies),
            };
            match parsed {
                Ok(mut records) => {
                    apply_session_peak_pricing(
                        &mut records,
                        &entries,
                        &policies,
                        peak_schedule,
                    );
                    let count = records.len() as u64;
                    merge_into(
                        &records,
                        &mut known,
                        &mut scan_seen,
                        &mut scanned_by_id,
                        &mut outcome,
                    );
                    // 解析成功才写缓存条目；失败的文件下轮自动重试。
                    if !file.stamp.is_empty() {
                        cache.files.insert(
                            file.key.clone(),
                            ScanCacheEntry {
                                fingerprint: file.stamp.clone(),
                                records: count,
                            },
                        );
                    }
                }
                Err(error) => push_scan_error(&mut outcome, &file.path, &error),
            }
        }

        // 存量记录回填：旧版本落盘的 codex model="unknown" / 成本全 0 记录，
        // 用本轮重扫结果补全模型，并按最新价表重算零成本记录（deepseek 等新定价）。
        let mut reconciled = 0u64;
        for (request_id, record) in known.iter_mut() {
            if !preexisting.contains(request_id) {
                continue;
            }
            if reconcile_existing_record(record, &scanned_by_id, &entries, &policies) {
                reconciled += 1;
            }
        }
        outcome.reconciled = reconciled;

        changed = changed || outcome.imported > 0 || outcome.reconciled > 0;
        if changed {
            let mut records: Vec<UsageRecord> = known.into_values().collect();
            records.sort_by(|a, b| {
                b.created_at
                    .cmp(&a.created_at)
                    .then_with(|| b.request_id.cmp(&a.request_id))
            });
            snapshot.records = records;
            snapshot.version = RECORDS_VERSION;
            snapshot.last_sync = Some(now_ms());
            store.save_records(&snapshot)?;
        }
    } else if stale_records {
        // 本机一个会话文件都没有时也要把旧口径快照作废，避免界面继续展示旧数据。
        let mut snapshot = store.load_records();
        snapshot.records.clear();
        snapshot.version = RECORDS_VERSION;
        snapshot.last_sync = Some(now_ms());
        store.save_records(&snapshot)?;
    }

    // 5) 刷新同步时间标记（即使本轮没有新数据，也让界面「最近同步」保持新鲜）。
    cache.version = SCAN_CACHE_VERSION;
    cache.last_sync = Some(now_ms());
    store.save_scan_cache(&cache)?;

    // 有新增或回填落盘时通知前端（Tauri 桥接为 usage-log-recorded 事件；
    // Web server 桥接为 SSE）。纯跳过（无变化）不发事件，避免无谓刷新。
    if changed {
        super::events::notify_records_changed();
    }
    Ok(outcome)
}

/// 峰谷档位带来的统一成本倍率（对齐 cc-switch `peak_pricing::adjust`）。
///
/// 表价等于官方高峰价时空闲档 ×0.5，否则高峰档 ×2；无档位 / 不分峰谷 / 表价全 0 时 ×1。
fn peak_multiplier(
    policies: &serde_json::Value,
    entries: &[PricingEntry],
    record: &UsageRecord,
    tier: Option<PeakTier>,
) -> f64 {
    let Some(tier) = tier else {
        return 1.0;
    };
    let base = cost_breakdown_with_v4_overrides(
        policies,
        entries,
        &record.model,
        &record.app_type,
        record.input_tokens,
        record.output_tokens,
        record.cache_read_tokens,
        record.cache_creation_tokens,
    );
    if base.total_cost <= 0.0 {
        return 1.0;
    }
    let tiered = cost_breakdown_with_v4_overrides_tiered(
        policies,
        entries,
        &record.model,
        &record.app_type,
        record.input_tokens,
        record.output_tokens,
        record.cache_read_tokens,
        record.cache_creation_tokens,
        Some(tier),
    );
    tiered.total_cost / base.total_cost
}

/// 给一批刚解析出的会话记录补上 DeepSeek 峰谷档位并换算成本。
///
/// 会话日志本身不记请求地址，时段由供应商台账解析（见 [`super::usage_stats_peak`]）；
/// 档位写进 `pricing_tier`，后续按价表重算（[`recompute_record_cost`]）会保留同一档。
fn apply_session_peak_pricing(
    records: &mut [UsageRecord],
    entries: &[PricingEntry],
    policies: &serde_json::Value,
    schedule: Option<PeakSchedule>,
) {
    for record in records.iter_mut() {
        let model = record.pricing_model.as_deref().unwrap_or(&record.model);
        let Some(tier) = super::usage_stats_peak::tier(schedule, model, record.created_at) else {
            continue;
        };
        let factor = peak_multiplier(policies, entries, record, Some(tier));
        if (factor - 1.0).abs() > 1e-12 {
            record.input_cost_usd *= factor;
            record.output_cost_usd *= factor;
            record.cache_read_cost_usd *= factor;
            record.cache_creation_cost_usd *= factor;
            record.total_cost_usd *= factor;
        }
        record.pricing_tier = Some(tier.as_str().to_string());
    }
}

/// 按当前有效价表 / v4 覆盖重算单条记录的四项成本与总成本。
///
/// 仅对「有 token 且模型可识别」的记录计价；未知模型保持 0（不臆造成本）。
/// 返回成本是否发生变更（用于计数与决定是否落盘 / 通知）。
pub(crate) fn recompute_record_cost(
    record: &mut UsageRecord,
    entries: &[PricingEntry],
    policies: &serde_json::Value,
) -> bool {
    let has_tokens = record.input_tokens
        + record.output_tokens
        + record.cache_read_tokens
        + record.cache_creation_tokens
        > 0;
    let model_priced = !record.model.trim().is_empty()
        && !record.model.eq_ignore_ascii_case("unknown");
    if !has_tokens || !model_priced {
        return false;
    }
    let cost = cost_breakdown_with_v4_overrides(
        policies,
        entries,
        &record.model,
        &record.app_type,
        record.input_tokens,
        record.output_tokens,
        record.cache_read_tokens,
        record.cache_creation_tokens,
    );
    // 峰谷档位（DeepSeek）：保留记录已判定的档位，按同一档位换算本次重算的单价。
    let peak_factor = peak_multiplier(
        policies,
        entries,
        record,
        PeakTier::parse(record.pricing_tier.as_deref()),
    );
    // 优先档倍率（Codex service_tier=priority → 2.0）；缺失 / 非法值按 1.0 处理。
    let multiplier = if record.cost_multiplier.is_finite() && record.cost_multiplier > 0.0 {
        record.cost_multiplier
    } else {
        1.0
    };
    let input_cost = cost.input_cost * multiplier * peak_factor;
    let output_cost = cost.output_cost * multiplier * peak_factor;
    let cache_read_cost = cost.cache_read_cost * multiplier * peak_factor;
    let cache_creation_cost = cost.cache_creation_cost * multiplier * peak_factor;
    let total_cost = cost.total_cost * multiplier * peak_factor;
    let changed = (record.total_cost_usd - total_cost).abs() > f64::EPSILON
        || record.pricing_model != cost.pricing_model;
    record.pricing_model = cost.pricing_model;
    record.input_cost_usd = input_cost;
    record.output_cost_usd = output_cost;
    record.cache_read_cost_usd = cache_read_cost;
    record.cache_creation_cost_usd = cache_creation_cost;
    record.total_cost_usd = total_cost;
    changed
}

/// 全量重算存量记录成本（定价变更后调用）：
/// 遍历快照中所有有 token 的记录，按当前有效价表 / v4 覆盖重新计价；
/// 有变更才写回快照。返回被重算（成本发生变化）的条数。
pub(crate) fn reprice_all_records(
    store: &UsageStore,
    entries: &[PricingEntry],
    policies: &serde_json::Value,
) -> Result<u64, String> {
    let mut snapshot = store.load_records();
    let mut repriced = 0u64;
    for record in snapshot.records.iter_mut() {
        if recompute_record_cost(record, entries, policies) {
            repriced += 1;
        }
    }
    if repriced > 0 {
        store.save_records(&snapshot)?;
    }
    Ok(repriced)
}

/// 回填一条存量记录：
/// 1. codex 旧记录 model 为 unknown 时，用同 requestId 的本轮重扫记录补全模型；
/// 2. 零成本但有 token、且模型可识别的记录，按当前价表 / v4 覆盖重算成本。
///
/// 返回是否发生了字段变更（用于计数与决定是否通知）。
fn reconcile_existing_record(
    record: &mut UsageRecord,
    scanned_by_id: &HashMap<String, UsageRecord>,
    entries: &[PricingEntry],
    policies: &serde_json::Value,
) -> bool {
    let mut changed = false;

    let model_missing = record.model.trim().is_empty()
        || record.model.eq_ignore_ascii_case("unknown");
    if model_missing && record.app_type == "codex" {
        if let Some(fresh) = scanned_by_id.get(&record.request_id) {
            let fresh_model = fresh.model.trim();
            if !fresh_model.is_empty() && !fresh_model.eq_ignore_ascii_case("unknown") {
                record.model = fresh.model.clone();
                record.request_model = fresh.request_model.clone();
                changed = true;
            }
        }
    }

    let has_tokens = record.input_tokens
        + record.output_tokens
        + record.cache_read_tokens
        + record.cache_creation_tokens
        > 0;
    let model_priced = !record.model.trim().is_empty()
        && !record.model.eq_ignore_ascii_case("unknown");
    if record.total_cost_usd <= 0.0 && has_tokens && model_priced
        && recompute_record_cost(record, entries, policies)
    {
        changed = true;
    }

    changed
}

/// 把一次解析得到的记录并入 `known`（按 `requestId` 去重并累计计数）。
/// 无论是否去重，都写入 `scanned_by_id`，供存量回填按 requestId 取最新解析结果。
fn merge_into(
    records: &[UsageRecord],
    known: &mut HashMap<String, UsageRecord>,
    scan_seen: &mut HashSet<String>,
    scanned_by_id: &mut HashMap<String, UsageRecord>,
    outcome: &mut SyncOutcome,
) {
    for record in records {
        scanned_by_id.insert(record.request_id.clone(), record.clone());
        if !scan_seen.insert(record.request_id.clone()) {
            outcome.suspected_duplicates += 1;
        }
        if known.contains_key(&record.request_id) {
            outcome.skipped += 1;
        } else {
            known.insert(record.request_id.clone(), record.clone());
            outcome.imported += 1;
        }
    }
}

/// 单文件 / 单库错误计入 `deferredFiles` + `errors`（截断 300 字符），不中断整轮扫描。
fn push_scan_error(outcome: &mut SyncOutcome, file: &Path, error: &str) {
    outcome.deferred_files += 1;
    let mut message = format!("{}：{error}", file.display());
    if message.chars().count() > 300 {
        message = message.chars().take(300).collect();
    }
    outcome.errors.push(message);
}

/// 递归收集目录下全部会话转录：明文 `.jsonl` 与压缩 `.jsonl.zst` / `.jsonl.zstd`
/// （Codex 压缩 rollout 开关打开后落盘为压缩份）。深度上限 12，防符号链接环 / 异常深目录。
fn walk_jsonl(dir: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    if depth > 12 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_jsonl(&path, out, depth + 1);
        } else {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let lower = name.to_ascii_lowercase();
            if lower.ends_with(".jsonl")
                || lower.ends_with(".jsonl.zst")
                || lower.ends_with(".jsonl.zstd")
            {
                out.push(path);
            }
        }
    }
}

/// 读取会话转录明文（压缩份整块 zstd 解码，明文直接读），供按行解析器统一使用。
pub(crate) fn read_transcript_text(path: &Path) -> Result<String, String> {
    if crate::modules::agent_sessions::is_compressed_transcript(path) {
        let bytes = fs::read(path).map_err(|e| format!("读取失败：{e}"))?;
        crate::modules::agent_sessions::decompress_zstd_text(&bytes)
    } else {
        fs::read_to_string(path).map_err(|e| format!("读取失败：{e}"))
    }
}

/// 流式按行打开转录（压缩份透明流式解压，不把整份明文读进内存）。
///
/// Codex 压缩 rollout 可到数百 MB（解开后更大），`read_transcript_text` 的 128MB
/// 整份解压上限会把它们判为「打开失败」而漏账；对齐 cc-switch `codex_rollout_file::open_reader`
/// 的流式读法，逐行解码即可覆盖任意大小文件。
fn open_transcript_lines(path: &Path) -> Result<Box<dyn BufRead>, String> {
    let file = fs::File::open(path).map_err(|e| format!("打开失败：{e}"))?;
    if crate::modules::agent_sessions::is_compressed_transcript(path) {
        let decoder = ruzstd::decoding::StreamingDecoder::new(file)
            .map_err(|e| format!("打开失败：zstd 初始化失败：{e}"))?;
        Ok(Box::new(BufReader::with_capacity(64 * 1024, decoder)))
    } else {
        Ok(Box::new(BufReader::new(file)))
    }
}

/// 文件修改时间（毫秒），作为缺失时间戳时的兜底。
fn file_mtime_ms(path: &Path) -> Option<i64> {
    fs::metadata(path)
        .ok()
        .and_then(|meta| meta.modified().ok())
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
}

// ---------------------------------------------------------------------------
// Claude Code
// ---------------------------------------------------------------------------

/// Claude 单文件解析草稿：在折叠同 `message.id` 的流式快照时保留选择依据。
struct ClaudeDraft {
    record: UsageRecord,
    has_stop_reason: bool,
    output_tokens: u64,
}

fn parse_claude_file(
    path: &Path,
    entries: &[PricingEntry],
    policies: &serde_json::Value,
) -> Result<Vec<UsageRecord>, String> {
    let file = fs::File::open(path).map_err(|e| format!("打开失败：{e}"))?;
    let reader = BufReader::new(file);
    let fallback_ts = file_mtime_ms(path).unwrap_or_else(now_ms);

    let mut drafts: HashMap<String, ClaudeDraft> = HashMap::new();

    for line in reader.lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => continue, // 坏行跳过，不整体失败
        };
        if line.trim().is_empty() {
            continue;
        }
        let value: serde_json::Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if value.get("type").and_then(|t| t.as_str()) != Some("assistant") {
            continue;
        }
        let Some(message) = value.get("message") else { continue };
        let Some(msg_id) = message.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(usage) = message.get("usage") else { continue };

        let model = message
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        let input = usage
            .get("input_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let output = usage
            .get("output_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let cache_read = usage
            .get("cache_read_input_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let cache_creation = usage
            .get("cache_creation_input_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        // 任一计费维度为 0 才跳过（Anthropic 在请求开始即对 input/cache 计费，
        // 不能强制要求 output>0 或 stop_reason，参考 cc-switch 的放宽口径）。
        if input == 0 && output == 0 && cache_read == 0 && cache_creation == 0 {
            continue;
        }

        let created_at = value
            .get("timestamp")
            .and_then(|v| v.as_str())
            .and_then(parse_iso_to_ms)
            .unwrap_or(fallback_ts);
        let is_error = message
            .get("is_error")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let status_code = if is_error { 500 } else { 200 };
        let error_message = if is_error { claude_error_text(message) } else { None };
        let has_stop_reason = message
            .get("stop_reason")
            .and_then(|v| v.as_str())
            .is_some();

        let request_id = format!("claude-session:{msg_id}");
        let record = build_record(
            request_id.clone(),
            "claude-code-sessions",
            "Claude Code 会话日志",
            "claude-code",
            model,
            input,
            output,
            cache_read,
            cache_creation,
            Some(input),
            status_code,
            error_message,
            created_at,
            "claude_session",
            entries,
            policies,
        );

        let should_replace = match drafts.get(&request_id) {
            None => true,
            Some(old) => {
                if has_stop_reason && !old.has_stop_reason {
                    true
                } else if has_stop_reason == old.has_stop_reason {
                    output > old.output_tokens
                } else {
                    false
                }
            }
        };
        if should_replace {
            drafts.insert(
                request_id,
                ClaudeDraft {
                    record,
                    has_stop_reason,
                    output_tokens: output,
                },
            );
        }
    }

    Ok(drafts.into_values().map(|draft| draft.record).collect())
}

/// 从 Claude 错误 assistant 消息的 content 数组里抽取文本（截断 500 字符）。
fn claude_error_text(message: &serde_json::Value) -> Option<String> {
    let content = message.get("content")?.as_array()?;
    let mut parts = Vec::new();
    for item in content {
        if item.get("type").and_then(|t| t.as_str()) == Some("text") {
            if let Some(text) = item.get("text").and_then(|v| v.as_str()) {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    parts.push(trimmed.to_string());
                }
            }
        }
    }
    if parts.is_empty() {
        None
    } else {
        let joined = parts.join(" ");
        Some(joined.chars().take(500).collect())
    }
}

// ---------------------------------------------------------------------------
// Codex
// ---------------------------------------------------------------------------

/// Codex 一组 token 计数。
///
/// `output` 直接取 `output_tokens`（OpenAI 语义里 `total_tokens = input + output`，
/// reasoning 已含在 `output_tokens` 内，不再二次叠加；与 cc-switch `codex_session`
/// 口径一致）。`reasoning` 仅保留原始值，用于 `token_usage_record` / `token_count`
/// 的配对签名（同一次请求两条事件的两个字段完全一致）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct CodexCounters {
    input: u64,
    cached: u64,
    cache_write: u64,
    output: u64,
    reasoning: u64,
}

impl CodexCounters {
    fn any_positive(&self) -> bool {
        self.input > 0 || self.cached > 0 || self.cache_write > 0 || self.output > 0
    }

    /// 同一次请求的用量指纹：新版 Codex 先落一条 `token_usage_record`（payload.usage），
    /// 随后又落一条 `event_msg/token_count`（info.last_token_usage 与 usage 相同）。
    fn signature(&self) -> (u64, u64, u64, u64, u64) {
        (self.input, self.cached, self.cache_write, self.output, self.reasoning)
    }

    fn saturating_sub(&self, prev: &CodexCounters) -> CodexCounters {
        CodexCounters {
            input: self.input.saturating_sub(prev.input),
            cached: self.cached.saturating_sub(prev.cached),
            cache_write: self.cache_write.saturating_sub(prev.cache_write),
            output: self.output.saturating_sub(prev.output),
            reasoning: self.reasoning.saturating_sub(prev.reasoning),
        }
    }
}

fn parse_codex_file(
    path: &Path,
    entries: &[PricingEntry],
    policies: &serde_json::Value,
) -> Result<Vec<UsageRecord>, String> {
    let reader = open_transcript_lines(path)?;
    let fallback_ts = file_mtime_ms(path).unwrap_or_else(now_ms);
    let file_name = {
        // 逻辑文件名：压缩份去掉 `.zst` / `.zstd` 后缀，使 requestId 与明文口径一致
        // （同一文件压缩前后不会产生重复用量记录）。
        let raw = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "unknown".to_string());
        raw.strip_suffix(".zstd")
            .or_else(|| raw.strip_suffix(".zst"))
            .unwrap_or(&raw)
            .to_string()
    };

    let mut records = Vec::new();
    let mut prev_total: Option<CodexCounters> = None;
    // 跨事件维护会话级模型：token_count 事件本身常不带 model，模型先在
    // thread_settings_applied / response_item / token_usage_record 等事件里出现。
    let mut current_model: Option<String> = None;
    // 会话线程 id（session_meta.id / payload.thread_id）：与 ordinal 一起构成跨 rollout
    // 文件稳定的 requestId（续写 / 恢复的会话会生成新文件，但线程 id 与 ordinal 连续）。
    let mut current_thread: Option<String> = None;
    // 当前 Codex 速率档位（对齐 cc-switch `SpeedTier`）：
    // `thread_settings_applied` 是完整快照（缺 service_tier = Standard），
    // `turn_context` 是局部补丁（缺 service_tier = 沿用上一档）。
    let mut current_speed = CodexSpeedTier::Standard;
    // 已产出的 `token_usage_record` 用量签名：配对的 `token_count` 直接跳过。
    let mut pending_direct: Vec<(u64, u64, u64, u64, u64)> = Vec::new();
    let mut line_no: u64 = 0;

    for line in reader.lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => continue, // 坏行 / 截断行跳过，不整体失败
        };
        line_no += 1;
        if line.trim().is_empty() {
            continue;
        }
        let value: serde_json::Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => continue,
        };

        // 任何携带 model / 线程 / service_tier 的事件都更新会话状态（在 token 事件早退之前）。
        if let Some(model) = codex_model_from_value(&value) {
            current_model = Some(normalize_codex_model(&model));
        }
        if let Some(thread) = codex_thread_from_value(&value) {
            current_thread = Some(thread);
        }
        codex_apply_speed_event(&value, &mut current_speed);

        let created_at = value
            .get("timestamp")
            .or_else(|| value.get("payload").and_then(|p| p.get("timestamp")))
            .and_then(|v| v.as_str())
            .and_then(parse_iso_to_ms)
            .unwrap_or(fallback_ts);

        // 新格式：顶层 type=="token_usage_record"，payload.usage 即本轮请求用量，
        // 直接作为增量（参考 cc-switch session_usage_codex.rs 的 token_usage_record 分支）。
        let direct_usage = if value.get("type").and_then(|t| t.as_str()) == Some("token_usage_record")
        {
            value
                .get("payload")
                .and_then(|p| p.get("usage"))
                .and_then(codex_counters)
        } else {
            None
        };

        let delta: Option<CodexCounters> = if let Some(usage) = direct_usage {
            if usage.any_positive() {
                pending_direct.push(usage.signature());
                if pending_direct.len() > 16 {
                    pending_direct.remove(0);
                }
                Some(usage)
            } else {
                None
            }
        } else {
            let Some(info) = codex_token_info(&value) else { continue };

            let last = info.get("last_token_usage").and_then(codex_counters);
            let total = info.get("total_token_usage").and_then(codex_counters);

            // 同一次请求既写了 token_usage_record 又写了 token_count：用量签名一致，
            // 该条 token_count 直接丢弃（避免一次请求被计两遍）。
            if let Some(last) = last {
                if let Some(pos) = pending_direct
                    .iter()
                    .position(|sig| *sig == last.signature())
                {
                    pending_direct.remove(pos);
                    if let Some(total) = total {
                        prev_total = Some(total);
                    }
                    continue;
                }
            }

            // 优先 last_token_usage（本轮增量）；否则用累计值差分。
            let mut delta: Option<CodexCounters> = None;
            if let Some(last) = last {
                if last.any_positive() {
                    delta = Some(last);
                }
            }
            if delta.is_none() {
                if let Some(total) = total {
                    if let Some(prev) = prev_total {
                        let monotonic = total.input >= prev.input
                            && total.cached >= prev.cached
                            && total.cache_write >= prev.cache_write
                            && total.output >= prev.output;
                        if monotonic {
                            let diff = total.saturating_sub(&prev);
                            if diff.any_positive() {
                                delta = Some(diff);
                            }
                        } else if total.any_positive() {
                            // 累计回退（新 rollout / 上下文压缩）：当前累计即本轮可见量。
                            delta = Some(total);
                        }
                    }
                    // 首个 total 快照不直接当增量：它是会话累计，会把历史重复计入。
                    prev_total = Some(total);
                }
            } else if let Some(total) = total {
                prev_total = Some(total);
            }
            delta
        };

        let Some(delta) = delta else { continue };
        if !delta.any_positive() {
            continue;
        }

        // 本行同事件已先写过 current_model（归一化后的），这里直接取；都没有才 unknown。
        let model = current_model
            .clone()
            .unwrap_or_else(|| "unknown".to_string());
        // 线程 id + ordinal 作为 requestId：续写 / 恢复会话的新 rollout 文件会重复
        // 携带同一线程的历史事件（ordinal 连续），按此去重；缺字段时退回文件名 + 行号。
        let ordinal = value.get("ordinal").and_then(|v| v.as_u64());
        let request_id = match (current_thread.as_deref(), ordinal) {
            (Some(thread), Some(ord)) => format!("codex-session:{thread}:{ord}"),
            _ => format!("codex-session:{file_name}:L{line_no}"),
        };

        let mut record = build_record(
            request_id,
            "codex-sessions",
            "Codex 会话日志",
            "codex",
            model.clone(),
            delta.input,
            delta.output,
            delta.cached,
            delta.cache_write,
            Some(delta.input),
            200,
            None,
            created_at,
            "codex_session",
            entries,
            policies,
        );
        // Codex 输入是缓存包含口径（input 含 cache read/write）：语义 1，聚合时扣桶还原新鲜输入。
        record.input_token_semantics = Some(1);
        // Codex 加价（对齐 cc-switch codex_pricing）：
        // 1) 速率档：Fast ×2（仅 supports_tiers 模型）；Ultrafast 按模型/促销期 ×3 或 ×6；
        // 2) 长上下文：input > 272000 时整单 input/cache 读写信 ×2、output ×1.5；
        //    两者可叠加，且长上下文判定用的是原始 input（含缓存桶）。
        let speed_rate = codex_speed_rate(&model, current_speed, created_at);
        let long_context = codex_supports_tiers(&model) && delta.input > 272_000;
        if speed_rate != 1 || long_context {
            let in_factor = speed_rate as f64 * if long_context { 2.0 } else { 1.0 };
            let out_factor = speed_rate as f64 * if long_context { 1.5 } else { 1.0 };
            record.input_cost_usd *= in_factor;
            record.cache_read_cost_usd *= in_factor;
            record.cache_creation_cost_usd *= in_factor;
            record.output_cost_usd *= out_factor;
            record.total_cost_usd = record.input_cost_usd
                + record.output_cost_usd
                + record.cache_read_cost_usd
                + record.cache_creation_cost_usd;
            // 化简为单一倍率，供后续重算沿用（长上下文时输出项实际为 1.5×，仅影响二次重算的细差）。
            record.cost_multiplier = in_factor;
        }
        records.push(record);
    }

    Ok(records)
}

/// Codex 速率档（对齐 cc-switch `codex_pricing::SpeedTier`）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum CodexSpeedTier {
    #[default]
    Standard,
    Fast,
    Ultrafast,
}

impl CodexSpeedTier {
    fn parse(tier: Option<&str>) -> Self {
        match tier {
            Some("priority" | "fast") => Self::Fast,
            Some("ultrafast") => Self::Ultrafast,
            _ => Self::Standard,
        }
    }
}

/// 按事件更新会话速率档：`thread_settings_applied`（完整快照，缺失=Standard）与
/// `turn_context`（局部补丁，缺失=沿用）。参考 cc-switch 同源逻辑。
fn codex_apply_speed_event(value: &serde_json::Value, current: &mut CodexSpeedTier) {
    let Some(payload) = value.get("payload") else {
        return;
    };
    let event_payload_type = payload.get("type").and_then(|v| v.as_str());
    let event_type = value.get("type").and_then(|v| v.as_str());
    let snapshot = if event_payload_type == Some("thread_settings_applied") {
        payload.get("thread_settings")
    } else if event_type == Some("thread_settings_applied") {
        Some(payload)
    } else {
        None
    };
    if let Some(settings) = snapshot {
        *current = settings
            .get("service_tier")
            .map(|v| CodexSpeedTier::parse(v.as_str()))
            .unwrap_or_default();
        return;
    }
    if event_type == Some("turn_context") {
        if payload.get("service_tier").is_some() {
            *current = CodexSpeedTier::parse(payload.get("service_tier").and_then(|v| v.as_str()));
        }
    }
}

/// 支持速率档 / 长上下文加价的模型（对齐 cc-switch `codex_pricing::supports_tiers`）。
fn codex_supports_tiers(model: &str) -> bool {
    matches!(
        model,
        "gpt-6.3-astra"
            | "gpt-6.2-astra"
            | "gpt-6.2-sol"
            | "gpt-6.1-sol"
            | "gpt-6.1-terra"
            | "gpt-6-astra"
            | "gpt-6-sol"
            | "gpt-6-luna"
    )
}

/// Ultrafast 加价：GPT-6.2 在 2027-03-01 前 ×3，之后与其它支持机型一致 ×6。
fn codex_ultrafast_rate(model: &str, created_at_ms: i64) -> Option<u32> {
    const PROMO_ENDS_AT_MS: i64 = 1_803_888_000_000;
    match model {
        "gpt-6.2-astra" | "gpt-6.2-sol" if created_at_ms < PROMO_ENDS_AT_MS => Some(3),
        "gpt-6.2-astra" | "gpt-6.2-sol" | "gpt-6.1-sol" | "gpt-6-astra" => Some(6),
        _ => None,
    }
}

fn codex_speed_rate(model: &str, speed: CodexSpeedTier, created_at_ms: i64) -> u32 {
    match speed {
        CodexSpeedTier::Fast if codex_supports_tiers(model) => 2,
        CodexSpeedTier::Ultrafast => codex_ultrafast_rate(model, created_at_ms).unwrap_or(1),
        _ => 1,
    }
}

/// 归一化 Codex 模型名（对齐 cc-switch `normalize_codex_model`）：
/// 小写 → 去 `provider/` 前缀 → 去 ISO 日期 `-YYYY-MM-DD` → 去紧凑日期 `-YYYYMMDD`。
fn normalize_codex_model(raw: &str) -> String {
    let mut name = raw.trim().to_lowercase();
    if let Some(pos) = name.rfind('/') {
        name = name[pos + 1..].to_string();
    }
    if name.len() > 11 && name.is_char_boundary(name.len() - 11) {
        let suffix = &name[name.len() - 11..];
        if suffix.is_ascii()
            && suffix.as_bytes()[0] == b'-'
            && suffix[1..5].chars().all(|c| c.is_ascii_digit())
            && suffix.as_bytes()[5] == b'-'
            && suffix[6..8].chars().all(|c| c.is_ascii_digit())
            && suffix.as_bytes()[8] == b'-'
            && suffix[9..11].chars().all(|c| c.is_ascii_digit())
        {
            name.truncate(name.len() - 11);
        }
    }
    if name.len() > 9 {
        if let Some((prefix, suffix)) = name.rsplit_once('-') {
            if suffix.len() == 8 && suffix.chars().all(|c| c.is_ascii_digit()) {
                name = prefix.to_string();
            }
        }
    }
    name
}

/// 从 codex rollout 事件中提取所在线程 id：`payload.thread_id` 或 `session_meta.id/session_id`。
fn codex_thread_from_value(value: &serde_json::Value) -> Option<String> {
    let payload = value.get("payload");
    if let Some(thread) = nonempty_str(payload.and_then(|p| p.get("thread_id"))) {
        return Some(thread.to_string());
    }
    if value.get("type").and_then(|t| t.as_str()) == Some("session_meta") {
        let payload = payload?;
        return nonempty_str(payload.get("id"))
            .or_else(|| nonempty_str(payload.get("session_id")))
            .map(str::to_string);
    }
    None
}

/// 定位 Codex `token_count` 事件的 `info` 对象（兼容 event_msg 包裹与直出两种布局）。
fn codex_token_info(value: &serde_json::Value) -> Option<&serde_json::Value> {
    if value.get("type").and_then(|t| t.as_str()) == Some("event_msg") {
        let payload = value.get("payload")?;
        if payload.get("type").and_then(|t| t.as_str()) == Some("token_count") {
            return payload.get("info");
        }
    }
    if value.get("type").and_then(|t| t.as_str()) == Some("token_count") {
        return value.get("info");
    }
    None
}

/// 从 Codex token 计数对象提取四项（`output` 取 `output_tokens` 原值，reasoning 已含在内）。
fn codex_counters(obj: &serde_json::Value) -> Option<CodexCounters> {
    let o = obj.as_object()?;
    let input = o.get("input_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
    let cached = o
        .get("cached_input_tokens")
        .or_else(|| o.get("cache_read_input_tokens"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let cache_write = o
        .get("cache_write_input_tokens")
        .or_else(|| o.get("cache_creation_input_tokens"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let output = o.get("output_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
    let reasoning = o
        .get("reasoning_output_tokens")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    Some(CodexCounters {
        input,
        cached,
        cache_write,
        output,
        reasoning,
    })
}

/// 从任意 codex rollout 事件中尽力提取模型 id。
///
/// 真实会话里 model 可能出现在多个位置（按优先级）：
/// 1. `payload.model`：token_usage_record / response_item / 部分 event_msg 直出；
/// 2. 顶层 `model`；
/// 3. `payload.info.model` / `payload.info.model_name`：token_count 事件；
/// 4. `payload.thread_settings.model`：thread_settings_applied 事件（正确路径）；
/// 5. 旧布局 `payload.thread_settings_applied.model`（历史误写路径，兼容）；
/// 6. `payload.turn_context.model` / `payload.turn_context.info.model`。
///
/// 返回 `None` 表示该事件不含模型，调用方应回退到跨事件维护的 `current_model`。
fn codex_model_from_value(value: &serde_json::Value) -> Option<String> {
    let payload = value.get("payload");

    if let Some(m) = nonempty_str(payload.and_then(|p| p.get("model"))) {
        return Some(m.to_string());
    }
    if let Some(m) = nonempty_str(value.get("model")) {
        return Some(m.to_string());
    }
    if let Some(info) = payload.and_then(|p| p.get("info")) {
        if let Some(m) = nonempty_str(info.get("model")).or_else(|| nonempty_str(info.get("model_name"))) {
            return Some(m.to_string());
        }
    }
    if let Some(thread_settings) = payload.and_then(|p| p.get("thread_settings")) {
        if let Some(m) = nonempty_str(thread_settings.get("model")) {
            return Some(m.to_string());
        }
    }
    if let Some(legacy) = payload.and_then(|p| p.get("thread_settings_applied")) {
        if let Some(m) = nonempty_str(legacy.get("model")) {
            return Some(m.to_string());
        }
    }
    if let Some(turn_context) = payload.and_then(|p| p.get("turn_context")) {
        if let Some(m) = nonempty_str(turn_context.get("model")) {
            return Some(m.to_string());
        }
        if let Some(info) = turn_context.get("info") {
            if let Some(m) = nonempty_str(info.get("model")).or_else(|| nonempty_str(info.get("model_name"))) {
                return Some(m.to_string());
            }
        }
    }
    None
}

/// 取 JSON 值的非空 trim 字符串（辅助 codex 模型提取，避免闭包生命周期推断问题）。
fn nonempty_str(v: Option<&serde_json::Value>) -> Option<&str> {
    v.and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

// ---------------------------------------------------------------------------
// Gemini CLI（~/.gemini/tmp/<project_hash>/chats/session-*.json(l)）
// ---------------------------------------------------------------------------

/// 扫描 `~/.gemini/tmp/*/chats/session-*.json(l)` 并合并进台账。
///
/// 口径参考 cc-switch `session_usage_gemini.rs`：
/// - 单个会话文件为 JSON 对象 `{ sessionId, messages: [{ type:"gemini", id, model,
///   timestamp, tokens:{input,output,thoughts,cached} }] }`；新版 Gemini CLI 写
///   `.jsonl`（逐行记录，同 id 原位覆盖，`$set` 合并元数据，`$rewindTo` 回退），
///   回放成同一形状后解析；同名的 `.json` 与 `.jsonl` 并存时只认 `.jsonl`。
/// - `tokens` 是 per-message 独立值（不需要 delta）；`thoughts` 按输出计费
///   （合并进 output_tokens），`cached` 记为 cache_read_tokens。
/// 收集 Gemini CLI 会话文件：`~/.gemini/tmp/<project_hash>/chats/session-*.json(l)`；
/// 同名 `.json` 与 `.jsonl` 并存只认 `.jsonl`（回放规则口径）。
#[allow(clippy::doc_lazy_continuation)]
fn collect_gemini_files(home: &Path) -> Vec<PathBuf> {
    let tmp_dir = home.join(".gemini").join("tmp");
    if !tmp_dir.is_dir() {
        return Vec::new();
    }
    let Ok(projects) = fs::read_dir(&tmp_dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = Vec::new();
    for project in projects.flatten() {
        let chats_dir = project.path().join("chats");
        if !chats_dir.is_dir() {
            continue;
        }
        let Ok(chat_files) = fs::read_dir(&chats_dir) else {
            continue;
        };
        for entry in chat_files.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name_ok = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| name.starts_with("session-"));
            if !name_ok {
                continue;
            }
            let ext = path
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.to_ascii_lowercase());
            let is_jsonl = ext.as_deref() == Some("jsonl");
            let is_json = ext.as_deref() == Some("json");
            if !is_jsonl && !is_json {
                continue;
            }
            if is_json && path.with_extension("jsonl").exists() {
                continue;
            }
            files.push(path);
        }
    }
    files.sort();
    files
}

fn parse_gemini_file(
    path: &Path,
    entries: &[PricingEntry],
    policies: &serde_json::Value,
) -> Result<Vec<UsageRecord>, String> {
    let content = fs::read_to_string(path).map_err(|e| format!("读取失败：{e}"))?;
    let fallback_ts = file_mtime_ms(path).unwrap_or_else(now_ms);
    let doc = parse_gemini_document(&content).ok_or_else(|| "JSON 解析失败".to_string())?;
    let session_id = doc
        .get("sessionId")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown")
        .to_string();
    let Some(messages) = doc.get("messages").and_then(|v| v.as_array()) else {
        return Ok(Vec::new());
    };

    let mut records = Vec::new();
    for message in messages {
        if message.get("type").and_then(|t| t.as_str()) != Some("gemini") {
            continue;
        }
        let Some(tokens) = message.get("tokens").filter(|t| t.is_object()) else {
            continue;
        };
        let input = tokens.get("input").and_then(|v| v.as_u64()).unwrap_or(0);
        let output = tokens.get("output").and_then(|v| v.as_u64()).unwrap_or(0);
        let thoughts = tokens.get("thoughts").and_then(|v| v.as_u64()).unwrap_or(0);
        let cached = tokens.get("cached").and_then(|v| v.as_u64()).unwrap_or(0);
        if input == 0 && output == 0 && thoughts == 0 && cached == 0 {
            continue;
        }
        let message_id = message.get("id").and_then(|v| v.as_str()).unwrap_or("unknown");
        let model = message
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        let created_at = message
            .get("timestamp")
            .and_then(|v| v.as_str())
            .and_then(parse_iso_to_ms)
            .unwrap_or(fallback_ts);
        let request_id = format!("gemini_session:{session_id}:{message_id}");
        records.push(build_record(
            request_id,
            "gemini-sessions",
            "Gemini CLI 会话日志",
            "gemini",
            model,
            input,
            output.saturating_add(thoughts),
            cached,
            0,
            Some(input),
            200,
            None,
            created_at,
            "gemini_session",
            entries,
            policies,
        ));
    }
    Ok(records)
}

/// 把 Gemini 会话文件还原成 `{ sessionId, ..., messages: [...] }` 形状。
///
/// 旧版 `.json` 整个文件就是该对象；新版 `.jsonl` 按 Gemini CLI 的回放规则：
/// 带 `sessionId` 的行是元数据；带 `id` 的行是消息（同 id 原位覆盖）；`$set`
/// 合并元数据（含 `messages` 时整体替换）；`$rewindTo` 删掉该条及之后的消息。
fn parse_gemini_document(data: &str) -> Option<serde_json::Value> {
    if let Ok(serde_json::Value::Object(mut map)) = serde_json::from_str::<serde_json::Value>(data) {
        map.entry("messages".to_string())
            .or_insert_with(|| serde_json::Value::Array(Vec::new()));
        return Some(serde_json::Value::Object(map));
    }

    let mut metadata = serde_json::Map::new();
    let mut messages: Vec<serde_json::Value> = Vec::new();
    let mut seen_record = false;
    for line in data.lines() {
        let Ok(serde_json::Value::Object(mut record)) = serde_json::from_str::<serde_json::Value>(line)
        else {
            continue;
        };
        seen_record = true;
        if let Some(id) = record.get("$rewindTo").and_then(|v| v.as_str()) {
            match messages
                .iter()
                .position(|m| m.get("id").and_then(|v| v.as_str()) == Some(id))
            {
                Some(pos) => messages.truncate(pos),
                None => messages.clear(),
            }
        } else if record.get("id").is_some_and(|v| v.is_string()) {
            let id = record
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let position = messages
                .iter()
                .position(|m| m.get("id").and_then(|v| v.as_str()) == Some(id.as_str()));
            match position {
                Some(pos) => messages[pos] = serde_json::Value::Object(record),
                None => messages.push(serde_json::Value::Object(record)),
            }
        } else if let Some(serde_json::Value::Object(mut set)) = record.remove("$set") {
            if let Some(serde_json::Value::Array(list)) = set.remove("messages") {
                messages = list;
            }
            metadata.extend(set);
        } else if record.get("sessionId").is_some_and(|v| v.is_string()) {
            if let Some(serde_json::Value::Array(list)) = record.remove("messages") {
                messages.extend(list);
            }
            metadata.extend(record);
        }
    }
    if !seen_record {
        return None;
    }
    metadata.insert(
        "messages".to_string(),
        serde_json::Value::Array(messages),
    );
    Some(serde_json::Value::Object(metadata))
}

// ---------------------------------------------------------------------------
// OpenCode（~/.local/share/opencode/opencode.db，SQLite）
// ---------------------------------------------------------------------------

/// OpenCode 数据库路径（口径参考 cc-switch `opencode_config.rs`）：
/// `OPENCODE_DB` 环境变量可覆盖（绝对路径直接用，相对路径基于数据目录）；
/// 数据目录尊重 `XDG_DATA_HOME`，空值视为未设置；OpenCode 使用 xdg-basedir，
/// 所有平台默认都落在 `~/.local/share/opencode`。
fn opencode_db_path(home: &Path) -> PathBuf {
    let data_dir = std::env::var("XDG_DATA_HOME")
        .ok()
        .filter(|value| !value.is_empty())
        .map(|xdg| PathBuf::from(xdg).join("opencode"))
        .unwrap_or_else(|| home.join(".local").join("share").join("opencode"));
    if let Ok(custom) = std::env::var("OPENCODE_DB") {
        if !custom.is_empty() {
            let path = PathBuf::from(custom);
            if path.is_absolute() {
                return path;
            }
            return data_dir.join(path);
        }
    }
    data_dir.join("opencode.db")
}

/// 解析 OpenCode SQLite：兼容 V1（`session` / `message`）与 V2（`session_v2` /
/// `session_message`）两套布局，两套并存时先读 V2、同消息 id 以 V2 为准。
///
/// 口径参考 cc-switch `session_usage_opencode.rs`：
/// - assistant 消息的 `data` JSON 里 `tokens.{input,output,reasoning,cache.read,cache.write}`；
/// - 只看已完成消息（assistant 看 `time.completed`；V2 `compaction` 看 `status`）；
/// - `model` 取 V1 `modelID` 字符串或 V2 `model.id`（也兼容纯字符串）；
/// - 耗时优先 `time.streamed - time.created`，缺失时退回 `time.completed - time.created`。
fn parse_opencode_db(
    path: &Path,
    entries: &[PricingEntry],
    policies: &serde_json::Value,
) -> Result<Vec<UsageRecord>, String> {
    use rusqlite::{Connection, OpenFlags};

    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("打开失败：{e}"))?;

    let has_table = |table: &str| -> bool {
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
            [table],
            |row| row.get::<_, i64>(0),
        )
        .map(|value| value != 0)
        .unwrap_or(false)
    };
    let has_v1 = has_table("session") && has_table("message");
    let has_v2 = has_table("session_v2") && has_table("session_message");
    if !has_v1 && !has_v2 {
        return Ok(Vec::new());
    }

    let fallback_ts = file_mtime_ms(path).unwrap_or_else(now_ms);
    // (message_id, session_id, data, type)
    let mut rows: Vec<(String, String, String, Option<String>)> = Vec::new();
    if has_v2 {
        let mut stmt = conn
            .prepare(
                "SELECT id, session_id, data, type FROM session_message \
                 WHERE type IN ('assistant', 'compaction') ORDER BY time_created",
            )
            .map_err(|e| format!("查询失败：{e}"))?;
        let mapped = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })
            .map_err(|e| format!("查询失败：{e}"))?;
        for row in mapped.flatten() {
            rows.push(row);
        }
    }
    if has_v1 {
        let mut stmt = conn
            .prepare("SELECT id, session_id, data FROM message ORDER BY time_created")
            .map_err(|e| format!("查询失败：{e}"))?;
        let mapped = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| format!("查询失败：{e}"))?;
        for row in mapped.flatten() {
            let (id, session_id, data) = row;
            rows.push((id, session_id, data, None));
        }
    }

    let mut seen: HashSet<String> = HashSet::new();
    let mut records = Vec::new();
    for (message_id, session_id, data_json, message_type) in rows {
        if !seen.insert(message_id.clone()) {
            continue;
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&data_json) else {
            continue;
        };
        // V2 的 assistant 消息由 type 列标识、没有 role 字段；V1 需按 data.role 过滤。
        if message_type.is_none()
            && value.get("role").and_then(|v| v.as_str()) != Some("assistant")
        {
            continue;
        }
        let Some(tokens) = value.get("tokens") else { continue };

        let is_completed = if message_type.as_deref() == Some("compaction") {
            matches!(
                value.get("status").and_then(|v| v.as_str()),
                Some("completed") | Some("failed")
            )
        } else {
            value.get("time").and_then(|t| t.get("completed")).is_some()
        };
        if !is_completed {
            continue;
        }

        let input = tokens.get("input").and_then(|v| v.as_u64()).unwrap_or(0);
        let output = tokens.get("output").and_then(|v| v.as_u64()).unwrap_or(0);
        let reasoning = tokens.get("reasoning").and_then(|v| v.as_u64()).unwrap_or(0);
        let cache_read = tokens
            .get("cache")
            .and_then(|c| c.get("read"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let cache_write = tokens
            .get("cache")
            .and_then(|c| c.get("write"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        if input == 0 && output == 0 && reasoning == 0 && cache_read == 0 && cache_write == 0 {
            continue;
        }

        let model = value
            .get("modelID")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .or_else(|| match value.get("model") {
                Some(serde_json::Value::String(model)) => Some(model.clone()),
                Some(model) => model
                    .get("id")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                None => None,
            })
            .unwrap_or_else(|| "unknown".to_string());

        let time = value.get("time");
        let created_at = time
            .and_then(|t| t.get("created"))
            .and_then(|v| v.as_i64())
            .filter(|ts| *ts > 0)
            .unwrap_or(fallback_ts);
        let request_id = format!("opencode_session:{session_id}:{message_id}");
        let mut record = build_record(
            request_id,
            "opencode-sessions",
            "OpenCode 会话日志",
            "opencode",
            model,
            input,
            output.saturating_add(reasoning),
            cache_read,
            cache_write,
            Some(input),
            200,
            None,
            created_at,
            "opencode_session",
            entries,
            policies,
        );
        if let Some(time) = time {
            let start = time.get("created").and_then(|v| v.as_i64()).unwrap_or(0);
            let end = time
                .get("streamed")
                .and_then(|v| v.as_i64())
                .filter(|end| *end > start)
                .or_else(|| time.get("completed").and_then(|v| v.as_i64()));
            if let Some(end) = end {
                if start > 0 && end > start {
                    record.latency_ms = Some((end - start) as u64);
                }
            }
        }
        records.push(record);
    }
    Ok(records)
}

// ---------------------------------------------------------------------------
// 公共构造
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_record(
    request_id: String,
    provider_id: &str,
    provider_name: &str,
    app_type: &str,
    model: String,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_creation_tokens: u64,
    fresh_input_tokens: Option<u64>,
    status_code: u32,
    error_message: Option<String>,
    created_at: i64,
    data_source: &str,
    entries: &[PricingEntry],
    policies: &serde_json::Value,
) -> UsageRecord {
    let cost = cost_breakdown_with_v4_overrides(
        policies,
        entries,
        &model,
        app_type,
        input_tokens,
        output_tokens,
        cache_read_tokens,
        cache_creation_tokens,
    );
    UsageRecord {
        request_id,
        provider_id: provider_id.to_string(),
        provider_name: provider_name.to_string(),
        app_type: app_type.to_string(),
        model,
        request_model: None,
        pricing_model: cost.pricing_model,
        input_tokens,
        fresh_input_tokens,
        input_token_semantics: None,
        output_tokens,
        cache_read_tokens,
        cache_creation_tokens,
        input_cost_usd: cost.input_cost,
        output_cost_usd: cost.output_cost,
        cache_read_cost_usd: cost.cache_read_cost,
        cache_creation_cost_usd: cost.cache_creation_cost,
        cost_multiplier: 1.0,
        pricing_tier: None,
        total_cost_usd: cost.total_cost,
        latency_ms: None,
        status_code,
        error_message,
        created_at,
        data_source: data_source.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::usage_stats_model::RecordsSnapshot;
    use std::fs;

    fn write_file(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    #[test]
    fn claude_assistant_usage_parsed_and_collapsed_by_message_id() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("session-a.jsonl");
        // 同一 message.id 两条流式快照：第二条 output 更大且有 stop_reason，应被选中。
        let line1 = r#"{"type":"assistant","message":{"id":"msg_1","model":"claude-sonnet-4-6","usage":{"input_tokens":100,"output_tokens":10,"cache_read_input_tokens":1000,"cache_creation_input_tokens":50},"stop_reason":null},"timestamp":"2026-12-18T10:00:00Z"}"#;
        let line2 = r#"{"type":"assistant","message":{"id":"msg_1","model":"claude-sonnet-4-6","usage":{"input_tokens":100,"output_tokens":120,"cache_read_input_tokens":1000,"cache_creation_input_tokens":50},"stop_reason":"end_turn"},"timestamp":"2026-12-18T10:00:01Z"}"#;
        let line3 = r#"{"type":"user","message":{"role":"user","content":"hi"},"timestamp":"2026-12-18T09:59:59Z"}"#;
        write_file(&file, &format!("{line1}\n{line2}\n{line3}\n"));

        let entries = merge_pricing(&[]);
        let records = parse_claude_file(&file, &entries, &serde_json::Value::Null).unwrap();
        assert_eq!(records.len(), 1);
        let r = &records[0];
        assert_eq!(r.request_id, "claude-session:msg_1");
        assert_eq!(r.app_type, "claude-code");
        assert_eq!(r.provider_id, "claude-code-sessions");
        assert_eq!(r.model, "claude-sonnet-4-6");
        assert_eq!(r.input_tokens, 100);
        assert_eq!(r.output_tokens, 120);
        assert_eq!(r.cache_read_tokens, 1000);
        assert_eq!(r.cache_creation_tokens, 50);
        assert_eq!(r.status_code, 200);
        assert_eq!(r.created_at, parse_iso_to_ms("2026-12-18T10:00:01Z").unwrap());
        // 成本按内置价计算（input 3 / output 15 / cache read 0.30 / cache write 3.75 每百万）。
        assert!(r.total_cost_usd > 0.0);
        assert_eq!(r.pricing_model.as_deref(), Some("claude-sonnet-4-6"));
    }

    #[test]
    fn claude_bad_lines_skipped_and_error_message_extracted() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("session-b.jsonl");
        let bad = "{not json";
        let err = r#"{"type":"assistant","message":{"id":"msg_err","model":"claude-sonnet-4-6","is_error":true,"content":[{"type":"text","text":"API rate limit reached"}],"usage":{"input_tokens":10,"output_tokens":0,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}},"timestamp":"2026-12-18T11:00:00Z"}"#;
        write_file(&file, &format!("{bad}\n{err}\n"));
        let entries = merge_pricing(&[]);
        let records = parse_claude_file(&file, &entries, &serde_json::Value::Null).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].status_code, 500);
        assert!(records[0].error_message.as_deref().unwrap().contains("rate limit"));
    }

    #[test]
    fn codex_last_token_usage_used_directly() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("rollout-1.jsonl");
        let line = r#"{"type":"event_msg","payload":{"type":"token_count","info":{"model":"gpt-4o","last_token_usage":{"input_tokens":200,"cached_input_tokens":50,"output_tokens":30,"reasoning_output_tokens":10},"total_token_usage":{"input_tokens":200,"cached_input_tokens":50,"output_tokens":40}}},"timestamp":"2026-12-18T12:00:00Z"}"#;
        write_file(&file, line);
        let entries = merge_pricing(&[]);
        let records = parse_codex_file(&file, &entries, &serde_json::Value::Null).unwrap();
        assert_eq!(records.len(), 1);
        let r = &records[0];
        assert_eq!(r.app_type, "codex");
        assert_eq!(r.provider_id, "codex-sessions");
        assert_eq!(r.model, "gpt-4o");
        assert_eq!(r.input_tokens, 200);
        assert_eq!(r.cache_read_tokens, 50);
        assert_eq!(r.output_tokens, 30); // output 原值（reasoning 已含在 output_tokens 内）
        assert_eq!(r.status_code, 200);
    }

    #[test]
    fn codex_compressed_rollout_is_scanned_with_logical_name() {
        use ruzstd::encoding::{compress_to_vec, CompressionLevel};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("rollout-zst.jsonl.zst");
        let line = r#"{"type":"event_msg","payload":{"type":"token_count","info":{"model":"gpt-4o","last_token_usage":{"input_tokens":120,"cached_input_tokens":20,"output_tokens":12}}},"timestamp":"2026-12-18T12:00:00Z"}"#;
        let compressed = compress_to_vec(format!("{line}\n").as_bytes(), CompressionLevel::Fastest);
        fs::write(&file, &compressed).unwrap();
        let entries = merge_pricing(&[]);
        let records = parse_codex_file(&file, &entries, &serde_json::Value::Null).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].input_tokens, 120);
        assert_eq!(records[0].cache_read_tokens, 20);
        assert!(
            records[0].request_id.starts_with("codex-session:rollout-zst.jsonl:"),
            "压缩份 requestId 用去后缀逻辑名: {}",
            records[0].request_id
        );

        // walk_jsonl 也要收集压缩转录。
        let mut found = Vec::new();
        walk_jsonl(dir.path(), &mut found, 0);
        assert_eq!(found, vec![file]);
    }

    #[test]
    fn codex_cumulative_total_deltas_do_not_double_count() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("rollout-2.jsonl");
        // 第一条只有累计快照（首个 total 不当增量）；第二条累计增长 100→160，差分 60。
        let l1 = r#"{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":100,"cached_input_tokens":0,"output_tokens":20}}},"timestamp":"2026-12-18T12:00:00Z"}"#;
        let l2 = r#"{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":160,"cached_input_tokens":0,"output_tokens":30}}},"timestamp":"2026-12-18T12:01:00Z"}"#;
        write_file(&file, &format!("{l1}\n{l2}\n"));
        let entries = merge_pricing(&[]);
        let records = parse_codex_file(&file, &entries, &serde_json::Value::Null).unwrap();
        assert_eq!(records.len(), 1, "只有第二条产生差分记录");
        assert_eq!(records[0].input_tokens, 60);
        assert_eq!(records[0].output_tokens, 10);
    }

    #[test]
    fn sync_end_to_end_dedup_and_counts() {
        let home = tempfile::tempdir().unwrap();
        let store_base = tempfile::tempdir().unwrap();
        let claude_file = home.path().join(".claude/projects/proj/session.jsonl");
        write_file(
            &claude_file,
            r#"{"type":"assistant","message":{"id":"m1","model":"claude-sonnet-4-6","usage":{"input_tokens":10,"output_tokens":5,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}},"timestamp":"2026-12-18T10:00:00Z"}"#,
        );
        let codex_file = home.path().join(".codex/sessions/2026/12/18/rollout.jsonl");
        write_file(
            &codex_file,
            r#"{"type":"event_msg","payload":{"type":"token_count","info":{"model":"gpt-4o","last_token_usage":{"input_tokens":20,"cached_input_tokens":0,"output_tokens":8}}},"timestamp":"2026-12-18T11:00:00Z"}"#,
        );

        let store = UsageStore::new(store_base.path());
        let outcome = scan_and_merge(&store, home.path()).unwrap();
        assert_eq!(outcome.files_scanned, 2);
        assert_eq!(outcome.imported, 2);
        assert_eq!(outcome.skipped, 0);
        assert!(outcome.errors.is_empty());

        // 第二次同步：全部命中去重。
        let outcome2 = scan_and_merge(&store, home.path()).unwrap();
        assert_eq!(outcome2.imported, 0);
        assert_eq!(outcome2.skipped, 2);
        assert_eq!(outcome2.files_scanned, 2);

        let snapshot = store.load_records();
        assert_eq!(snapshot.records.len(), 2);
        assert!(snapshot.last_sync.is_some());
    }

    #[test]
    fn sync_missing_agent_dirs_is_empty_success() {
        let home = tempfile::tempdir().unwrap();
        let store_base = tempfile::tempdir().unwrap();
        let store = UsageStore::new(store_base.path());
        let outcome = scan_and_merge(&store, home.path()).unwrap();
        assert_eq!(outcome.files_scanned, 0);
        assert_eq!(outcome.imported, 0);
        assert!(outcome.errors.is_empty());
    }

    fn with_clean_opencode_env<T>(f: impl FnOnce() -> T) -> T {
        // 测试期间清掉可能影响路径解析的环境变量，保证解析到临时 home 下的 db。
        let prev_db = std::env::var("OPENCODE_DB").ok();
        let prev_xdg = std::env::var("XDG_DATA_HOME").ok();
        std::env::remove_var("OPENCODE_DB");
        std::env::remove_var("XDG_DATA_HOME");
        let result = f();
        if let Some(value) = prev_db {
            std::env::set_var("OPENCODE_DB", value);
        }
        if let Some(value) = prev_xdg {
            std::env::set_var("XDG_DATA_HOME", value);
        }
        result
    }

    #[test]
    fn gemini_json_session_imported_with_thoughts_and_cache() {
        let home = tempfile::tempdir().unwrap();
        let store_base = tempfile::tempdir().unwrap();
        let file = home.path().join(".gemini/tmp/hash1/chats/session-2026-12-18.json");
        let doc = r#"{"sessionId":"gem-1","messages":[
            {"type":"user","id":"u1","content":"hi"},
            {"type":"gemini","id":"g1","model":"gemini-2.5-pro","timestamp":"2026-12-18T10:00:00Z","tokens":{"input":1000,"output":200,"thoughts":50,"cached":400}},
            {"type":"gemini","id":"g2","model":"gemini-2.5-pro","timestamp":"2026-12-18T10:01:00Z","tokens":{"input":0,"output":0,"thoughts":0,"cached":0}}
        ]}"#;
        write_file(&file, doc);
        let store = UsageStore::new(store_base.path());
        let outcome = with_clean_opencode_env(|| scan_and_merge(&store, home.path())).unwrap();
        assert_eq!(outcome.files_scanned, 1);
        assert_eq!(outcome.imported, 1);
        let snapshot = store.load_records();
        let r = &snapshot.records[0];
        assert_eq!(r.request_id, "gemini_session:gem-1:g1");
        assert_eq!(r.app_type, "gemini");
        assert_eq!(r.provider_id, "gemini-sessions");
        assert_eq!(r.model, "gemini-2.5-pro");
        assert_eq!(r.input_tokens, 1000);
        assert_eq!(r.output_tokens, 250); // output + thoughts
        assert_eq!(r.cache_read_tokens, 400);
        assert_eq!(r.created_at, parse_iso_to_ms("2026-12-18T10:00:00Z").unwrap());
    }

    #[test]
    fn gemini_jsonl_replay_handles_upsert_and_rewind() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("session-1.jsonl");
        let lines = [
            r#"{"sessionId":"gem-2","projectHash":"h"}"#,
            r#"{"id":"g1","type":"gemini","model":"gemini-2.5-pro","timestamp":"2026-12-18T10:00:00Z","tokens":{"input":100,"output":10,"thoughts":0,"cached":0}}"#,
            r#"{"id":"g1","type":"gemini","model":"gemini-2.5-pro","timestamp":"2026-12-18T10:00:00Z","tokens":{"input":100,"output":90,"thoughts":10,"cached":0}}"#,
            r#"{"id":"g2","type":"gemini","model":"gemini-2.5-pro","timestamp":"2026-12-18T10:05:00Z","tokens":{"input":999,"output":999,"thoughts":0,"cached":0}}"#,
            r#"{"$rewindTo":"g2"}"#,
        ];
        write_file(&file, &lines.join("\n"));
        let entries = merge_pricing(&[]);
        let records = parse_gemini_file(&file, &entries, &serde_json::Value::Null).unwrap();
        assert_eq!(records.len(), 1, "g2 被 rewind 删掉，g1 被同 id 覆盖");
        assert_eq!(records[0].request_id, "gemini_session:gem-2:g1");
        assert_eq!(records[0].output_tokens, 100); // 90 + 10 thoughts
    }

    #[test]
    fn opencode_v1_sqlite_assistant_messages_parsed() {
        use rusqlite::Connection;
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("opencode.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE session (id TEXT PRIMARY KEY, time_updated INTEGER);
                 CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);",
            )
            .unwrap();
            conn.execute(
                "INSERT INTO message (id, session_id, time_created, time_updated, data) VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![
                    "m1",
                    "s1",
                    1000_i64,
                    2000_i64,
                    r#"{"role":"assistant","modelID":"deepseek-chat","tokens":{"input":1000,"output":200,"reasoning":50,"cache":{"read":300,"write":20}},"time":{"created":1000,"completed":2600,"streamed":1800}}"#
                ],
            )
            .unwrap();
            // 用户消息：跳过
            conn.execute(
                "INSERT INTO message (id, session_id, time_created, time_updated, data) VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params!["m2", "s1", 1000_i64, 2000_i64, r#"{"role":"user","tokens":{"input":999,"output":0}}"#],
            )
            .unwrap();
            // 未完成（无 time.completed）：跳过
            conn.execute(
                "INSERT INTO message (id, session_id, time_created, time_updated, data) VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params!["m3", "s1", 1000_i64, 2000_i64, r#"{"role":"assistant","modelID":"deepseek-chat","tokens":{"input":10,"output":0},"time":{"created":3000}}"#],
            )
            .unwrap();
        }
        let entries = merge_pricing(&[]);
        let records = parse_opencode_db(&db_path, &entries, &serde_json::Value::Null).unwrap();
        assert_eq!(records.len(), 1);
        let r = &records[0];
        assert_eq!(r.request_id, "opencode_session:s1:m1");
        assert_eq!(r.app_type, "opencode");
        assert_eq!(r.provider_id, "opencode-sessions");
        assert_eq!(r.model, "deepseek-chat");
        assert_eq!(r.input_tokens, 1000);
        assert_eq!(r.output_tokens, 250); // output + reasoning
        assert_eq!(r.cache_read_tokens, 300);
        assert_eq!(r.cache_creation_tokens, 20);
        assert_eq!(r.latency_ms, Some(800)); // streamed - created
        assert_eq!(r.created_at, 1000);
    }

    #[test]
    fn opencode_v2_sqlite_message_type_and_model_object() {
        use rusqlite::Connection;
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("opencode.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE session_v2 (id TEXT PRIMARY KEY, time_updated INTEGER);
                 CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT, type TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);",
            )
            .unwrap();
            conn.execute(
                "INSERT INTO session_message (id, session_id, type, time_created, time_updated, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    "m1",
                    "s2",
                    "assistant",
                    1000_i64,
                    2000_i64,
                    r#"{"model":{"id":"claude-sonnet-4-5","providerID":"anthropic"},"tokens":{"input":500,"output":100},"time":{"created":1000,"completed":1500}}"#
                ],
            )
            .unwrap();
            // V2 compaction：没有 time.completed，用 status 判终态
            conn.execute(
                "INSERT INTO session_message (id, session_id, type, time_created, time_updated, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    "m2",
                    "s2",
                    "compaction",
                    3000_i64,
                    4000_i64,
                    r#"{"status":"completed","model":"claude-haiku-4-5","tokens":{"input":200,"output":20},"time":{"created":3000}}"#
                ],
            )
            .unwrap();
        }
        let entries = merge_pricing(&[]);
        let records = parse_opencode_db(&db_path, &entries, &serde_json::Value::Null).unwrap();
        assert_eq!(records.len(), 2);
        let m1 = records.iter().find(|r| r.request_id == "opencode_session:s2:m1").unwrap();
        assert_eq!(m1.model, "claude-sonnet-4-5");
        assert_eq!(m1.output_tokens, 100);
        assert_eq!(m1.latency_ms, Some(500));
        let m2 = records.iter().find(|r| r.request_id == "opencode_session:s2:m2").unwrap();
        assert_eq!(m2.model, "claude-haiku-4-5");
        assert_eq!(m2.input_tokens, 200);
    }

    #[test]
    fn opencode_db_path_respects_home_and_env() {
        with_clean_opencode_env(|| {
            let home = Path::new("C:/Users/demo");
            let path = opencode_db_path(home);
            assert!(path.ends_with("opencode/opencode.db") || path.ends_with("opencode\\opencode.db"));
            assert!(path.to_string_lossy().contains("demo"));
        });
    }

    // ---- codex 模型识别（回归 unknown 模型问题）----

    #[test]
    fn codex_model_from_value_extracts_all_known_locations() {
        let cases: Vec<(&str, &str)> = vec![
            (r#"{"payload":{"model":"gpt-6-luna"}}"#, "gpt-6-luna"),
            (r#"{"model":"gpt-6-astra"}"#, "gpt-6-astra"),
            (r#"{"payload":{"info":{"model_name":"gpt-6.2-sol"}}}"#, "gpt-6.2-sol"),
            (r#"{"payload":{"type":"thread_settings_applied","thread_settings":{"model":"gpt-6-luna"}}}"#, "gpt-6-luna"),
            (r#"{"payload":{"thread_settings_applied":{"model":"legacy-model"}}}"#, "legacy-model"),
            (r#"{"payload":{"turn_context":{"model":"gpt-6.1-terra"}}}"#, "gpt-6.1-terra"),
            (r#"{"payload":{"turn_context":{"info":{"model":"gpt-6.3-astra"}}}}"#, "gpt-6.3-astra"),
        ];
        for (json, expected) in cases {
            let value: serde_json::Value = serde_json::from_str(json).unwrap();
            assert_eq!(
                codex_model_from_value(&value).as_deref(),
                Some(expected),
                "json={json}"
            );
        }
        // 不含模型的事件返回 None（由调用方回退 current_model）。
        let value: serde_json::Value = serde_json::from_str(r#"{"type":"response_item","payload":{"type":"message"}}"#).unwrap();
        assert_eq!(codex_model_from_value(&value), None);
    }

    #[test]
    fn codex_token_usage_record_new_format_parsed_with_model_and_cost() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("rollout-new.jsonl");
        // 新版 codex：顶层 token_usage_record，payload.model + payload.usage 直出。
        let line = r#"{"type":"token_usage_record","timestamp":"2026-12-21T01:21:28.112Z","payload":{"model":"gpt-6-luna","usage":{"input_tokens":1000,"cached_input_tokens":800,"cache_write_input_tokens":0,"output_tokens":100,"reasoning_output_tokens":20,"total_tokens":1100}}}"#;
        write_file(&file, line);
        let entries = merge_pricing(&[]);
        let records = parse_codex_file(&file, &entries, &serde_json::Value::Null).unwrap();
        assert_eq!(records.len(), 1);
        let r = &records[0];
        assert_eq!(r.model, "gpt-6-luna");
        assert_eq!(r.input_tokens, 1000);
        assert_eq!(r.cache_read_tokens, 800);
        assert_eq!(r.output_tokens, 100); // output 原值（reasoning 已含在内）
        assert!(r.total_cost_usd > 0.0, "gpt-6-luna 应按内置价非零计费");
        assert_eq!(r.pricing_model.as_deref(), Some("gpt-6-luna"));
    }

    #[test]
    fn codex_cross_line_model_from_thread_settings_when_token_event_lacks_model() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("rollout-cross.jsonl");
        // 第 1 行 thread_settings_applied 携带模型；第 2 行 token_count 事件本身无 model。
        let l1 = r#"{"type":"event_msg","payload":{"type":"thread_settings_applied","thread_settings":{"model":"gpt-6-luna","service_tier":"default"}},"timestamp":"2026-12-21T09:21:27.000Z"}"#;
        let l2 = r#"{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":1000,"cached_input_tokens":800,"output_tokens":100}}},"timestamp":"2026-12-21T09:21:28.000Z"}"#;
        write_file(&file, &format!("{l1}\n{l2}\n"));
        let entries = merge_pricing(&[]);
        let records = parse_codex_file(&file, &entries, &serde_json::Value::Null).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].model, "gpt-6-luna", "跨事件 current_model 应补全模型");
        assert!(records[0].total_cost_usd > 0.0);
    }

    /// 构造一条旧版本落盘的零成本记录（用于存量回填测试）。
    fn seed_legacy_record(
        request_id: &str,
        app_type: &str,
        model: &str,
        input: u64,
        output: u64,
        cache_read: u64,
    ) -> UsageRecord {
        UsageRecord {
            request_id: request_id.to_string(),
            provider_id: "legacy".into(),
            provider_name: "Legacy".into(),
            app_type: app_type.to_string(),
            model: model.to_string(),
            request_model: None,
            pricing_model: None,
            input_tokens: input,
            fresh_input_tokens: None,
            input_token_semantics: None,
            output_tokens: output,
            cache_read_tokens: cache_read,
            cache_creation_tokens: 0,
            input_cost_usd: 0.0,
            output_cost_usd: 0.0,
            cache_read_cost_usd: 0.0,
            cache_creation_cost_usd: 0.0,
            cost_multiplier: 1.0,
            pricing_tier: None,
            total_cost_usd: 0.0,
            latency_ms: None,
            status_code: 200,
            error_message: None,
            created_at: 1,
            data_source: "test".into(),
        }
    }

    #[test]
    fn sync_reconciles_legacy_unknown_codex_records_with_model_and_cost() {
        let home = tempfile::tempdir().unwrap();
        let store_base = tempfile::tempdir().unwrap();
        let codex_file = home.path().join(".codex/sessions/2026/12/21/rollout-legacy.jsonl");
        let l1 = r#"{"type":"event_msg","payload":{"type":"thread_settings_applied","thread_settings":{"model":"gpt-6-luna"}},"timestamp":"2026-12-21T09:21:27.000Z"}"#;
        let l2 = r#"{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":1000,"cached_input_tokens":800,"output_tokens":100}}},"timestamp":"2026-12-21T09:21:28.000Z"}"#;
        write_file(&codex_file, &format!("{l1}\n{l2}\n"));

        let store = UsageStore::new(store_base.path());
        let request_id = "codex-session:rollout-legacy.jsonl:L2";
        let snapshot = RecordsSnapshot {
            version: RECORDS_VERSION,
            last_sync: None,
            records: vec![seed_legacy_record(request_id, "codex", "unknown", 1000, 100, 800)],
        };
        store.save_records(&snapshot).unwrap();

        let outcome = scan_and_merge(&store, home.path()).unwrap();
        assert_eq!(outcome.imported, 0, "旧记录已存在，不应重复导入");
        assert_eq!(outcome.reconciled, 1, "unknown 旧记录应被回填");

        let loaded = store.load_records();
        let r = loaded
            .records
            .iter()
            .find(|r| r.request_id == request_id)
            .unwrap();
        assert_eq!(r.model, "gpt-6-luna");
        assert_eq!(r.pricing_model.as_deref(), Some("gpt-6-luna"));
        assert!(r.total_cost_usd > 0.0, "回填后成本必须非零，got {}", r.total_cost_usd);
    }

    #[test]
    fn sync_reprices_zero_cost_deepseek_records_after_pricing_added() {
        let home = tempfile::tempdir().unwrap();
        let store_base = tempfile::tempdir().unwrap();
        let claude_file = home.path().join(".claude/projects/proj/session-ds.jsonl");
        write_file(
            &claude_file,
            r#"{"type":"assistant","message":{"id":"msg_ds","model":"deepseek-v4.1-flash","usage":{"input_tokens":1000000,"output_tokens":1000000,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}},"timestamp":"2026-12-21T10:00:00Z"}"#,
        );

        let store = UsageStore::new(store_base.path());
        let request_id = "claude-session:msg_ds";
        let snapshot = RecordsSnapshot {
            version: RECORDS_VERSION,
            last_sync: None,
            records: vec![seed_legacy_record(
                request_id,
                "claude-code",
                "deepseek-v4.1-flash",
                1_000_000,
                1_000_000,
                0,
            )],
        };
        store.save_records(&snapshot).unwrap();

        let outcome = scan_and_merge_with_schedule(&store, home.path(), None).unwrap();
        assert_eq!(outcome.imported, 0);
        assert_eq!(outcome.reconciled, 1);

        let loaded = store.load_records();
        let r = loaded
            .records
            .iter()
            .find(|r| r.request_id == request_id)
            .unwrap();
        // deepseek-v4.1-flash: input 0.3 + output 1.2 = 1.5 USD / 百万 token。
        assert!((r.total_cost_usd - 1.5).abs() < 1e-6, "got {}", r.total_cost_usd);
        assert_eq!(r.pricing_model.as_deref(), Some("deepseek-v4.1-flash"));
    }

    fn priced_entry(
        model: &str,
        input_per_million: &str,
        output_per_million: &str,
        cache_read_per_million: &str,
        cache_write_per_million: &str,
    ) -> PricingEntry {
        PricingEntry {
            model_id: model.to_string(),
            display_name: model.to_string(),
            input_cost_per_million: input_per_million.to_string(),
            output_cost_per_million: output_per_million.to_string(),
            cache_read_cost_per_million: cache_read_per_million.to_string(),
            cache_creation_cost_per_million: cache_write_per_million.to_string(),
        }
    }

    #[test]
    fn reprice_recomputes_cost_after_price_change() {
        let store_base = tempfile::tempdir().unwrap();
        let store = UsageStore::new(store_base.path());
        let request_id = "claude-session:msg_reprice";
        let snapshot = RecordsSnapshot {
            version: 1,
            last_sync: None,
            records: vec![seed_legacy_record(
                request_id,
                "claude-code",
                "claude-sonnet-4-6",
                1_000,
                100,
                1_000,
            )],
        };
        store.save_records(&snapshot).unwrap();

        // 新价表：input 6 / output 30 / cache read 0.6 / cache write 7.5（每百万 tokens）。
        let entries = vec![priced_entry("claude-sonnet-4-6", "6", "30", "0.6", "7.5")];
        let repriced = reprice_all_records(&store, &entries, &serde_json::Value::Null).unwrap();

        assert_eq!(repriced, 1, "有 token 且模型可识别的记录必须被重算");
        let loaded = store.load_records();
        let r = loaded.records.iter().find(|r| r.request_id == request_id).unwrap();
        // seed 记录 cache_creation_tokens=0：成本 = 1000/1e6*6 + 100/1e6*30 + 1000/1e6*0.6
        let expected = 0.006 + 0.003 + 0.0006;
        assert!((r.total_cost_usd - expected).abs() < 1e-9, "got {}", r.total_cost_usd);
        assert_eq!(r.pricing_model.as_deref(), Some("claude-sonnet-4-6"));
    }

    #[test]
    fn reprice_leaves_unknown_model_and_tokenless_records_at_zero() {
        let store_base = tempfile::tempdir().unwrap();
        let store = UsageStore::new(store_base.path());
        let snapshot = RecordsSnapshot {
            version: 1,
            last_sync: None,
            records: vec![
                // 模型未知：不臆造成本。
                seed_legacy_record("rid-unknown", "codex", "unknown", 1_000, 100, 0),
                // 无 token：无可计价基数。
                seed_legacy_record("rid-empty", "claude-code", "claude-sonnet-4-6", 0, 0, 0),
            ],
        };
        store.save_records(&snapshot).unwrap();

        let entries = vec![priced_entry("claude-sonnet-4-6", "6", "30", "0.6", "7.5")];
        let repriced = reprice_all_records(&store, &entries, &serde_json::Value::Null).unwrap();

        assert_eq!(repriced, 0, "未知模型 / 无 token 记录不得改写成非零成本");
        for r in store.load_records().records.iter() {
            assert_eq!(r.total_cost_usd, 0.0);
        }
    }

    #[test]
    fn sync_unchanged_files_are_skipped_without_rewriting_records() {
        let home = tempfile::tempdir().unwrap();
        let store_base = tempfile::tempdir().unwrap();
        let file = home.path().join(".claude/projects/proj/session.jsonl");
        write_file(
            &file,
            r#"{"type":"assistant","message":{"id":"m1","model":"claude-sonnet-4-6","usage":{"input_tokens":10,"output_tokens":5,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}},"timestamp":"2026-12-18T10:00:00Z"}"#,
        );
        let store = UsageStore::new(store_base.path());

        let first = with_clean_opencode_env(|| scan_and_merge(&store, home.path())).unwrap();
        assert_eq!(first.imported, 1);
        assert_eq!(first.files_scanned, 1);

        let records_path = store_base.path().join("usage_stats").join("records.json");
        let mtime_before = fs::metadata(&records_path).unwrap().modified().unwrap();

        // 第二次同步：文件指纹没变 ⇒ 命中缓存跳过，不解析、不重写 records.json。
        let second = with_clean_opencode_env(|| scan_and_merge(&store, home.path())).unwrap();
        assert_eq!(second.imported, 0);
        assert_eq!(second.skipped, 1, "缓存命中按上次记录条数还原 skipped");
        assert_eq!(second.files_scanned, 1);

        let mtime_after = fs::metadata(&records_path).unwrap().modified().unwrap();
        assert_eq!(
            mtime_before, mtime_after,
            "没有新记录时不应重写 records.json（73MB 级快照）"
        );
        assert!(store.last_sync_marker().is_some(), "每轮同步都要刷新 lastSync 标记");
        let cache = store.load_scan_cache();
        assert_eq!(cache.version, SCAN_CACHE_VERSION);
        assert_eq!(cache.files.len(), 1);
    }

    #[test]
    fn sync_reparses_only_changed_files() {
        let home = tempfile::tempdir().unwrap();
        let store_base = tempfile::tempdir().unwrap();
        let a = home.path().join(".claude/projects/proj/a.jsonl");
        let b = home.path().join(".claude/projects/proj/b.jsonl");
        let line = |id: &str| {
            format!(
                r#"{{"type":"assistant","message":{{"id":"{id}","model":"claude-sonnet-4-6","usage":{{"input_tokens":10,"output_tokens":5,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}},"timestamp":"2026-12-18T10:00:00Z"}}"#
            )
        };
        write_file(&a, &format!("{}\n", line("m1")));
        write_file(&b, &format!("{}\n", line("m2")));
        let store = UsageStore::new(store_base.path());

        let first = with_clean_opencode_env(|| scan_and_merge(&store, home.path())).unwrap();
        assert_eq!(first.imported, 2);
        assert_eq!(first.skipped, 0);

        // 只给 a 追加一条新消息：下一轮只重解析 a，b 走缓存跳过。
        write_file(&a, &format!("{}\n{}\n", line("m1"), line("m3")));
        let second = with_clean_opencode_env(|| scan_and_merge(&store, home.path())).unwrap();
        assert_eq!(second.imported, 1);
        assert_eq!(second.skipped, 2, "未变化的 b 命中缓存(1) + a 内的旧记录 m1 去重(1)");
        assert_eq!(second.files_scanned, 2);
        assert_eq!(store.load_records().records.len(), 3);
    }

    #[test]
    fn scan_cache_version_mismatch_forces_full_rescan() {
        let home = tempfile::tempdir().unwrap();
        let store_base = tempfile::tempdir().unwrap();
        let file = home.path().join(".claude/projects/proj/session.jsonl");
        write_file(
            &file,
            r#"{"type":"assistant","message":{"id":"m1","model":"claude-sonnet-4-6","usage":{"input_tokens":10,"output_tokens":5,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}},"timestamp":"2026-12-18T10:00:00Z"}"#,
        );
        let store = UsageStore::new(store_base.path());
        let first = with_clean_opencode_env(|| scan_and_merge(&store, home.path())).unwrap();
        assert_eq!(first.imported, 1);

        // 模拟旧版解析规则写下的缓存 + 被清空的快照：版本号不一致时缓存整体作废、重新解析导入。
        let mut snapshot = store.load_records();
        snapshot.records.clear();
        store.save_records(&snapshot).unwrap();
        let mut cache = store.load_scan_cache();
        cache.version = 0;
        store.save_scan_cache(&cache).unwrap();

        let second = with_clean_opencode_env(|| scan_and_merge(&store, home.path())).unwrap();
        assert_eq!(second.imported, 1, "版本不一致 ⇒ 忽略旧缓存，全量重扫");
        assert_eq!(store.load_scan_cache().version, SCAN_CACHE_VERSION);
        assert_eq!(store.load_records().records.len(), 1);
    }

    // ---- Codex 口径修正（v2）：TUR/TC 配对去重、output 原值、优先档 2 倍费率 ----

    #[test]
    fn codex_token_usage_record_and_paired_token_count_counted_once() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("rollout-pair.jsonl");
        // 同一次请求：先落 token_usage_record（payload.usage），随后落 token_count
        // （last_token_usage 与 usage 完全一致）——只能记一条。
        let tur = r#"{"timestamp":"2026-12-24T07:57:12.230Z","ordinal":121546,"type":"token_usage_record","payload":{"thread_id":"th-1","model":"gpt-6-luna","usage":{"input_tokens":1000,"cached_input_tokens":800,"output_tokens":100,"reasoning_output_tokens":20,"total_tokens":1100}}}"#;
        let tc = r#"{"timestamp":"2026-12-24T07:57:13.949Z","ordinal":121549,"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":1000,"cached_input_tokens":800,"output_tokens":100,"reasoning_output_tokens":20}},"total_token_usage":{"input_tokens":1000,"cached_input_tokens":800,"output_tokens":100}}}}"#;
        // 仅有 token_count 的旧格式事件仍要照常入账。
        let tc_only = r#"{"timestamp":"2026-12-24T07:58:00.000Z","ordinal":121560,"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":200,"cached_input_tokens":0,"output_tokens":10}}}}"#;
        write_file(&file, &format!("{tur}\n{tc}\n{tc_only}\n"));

        let entries = merge_pricing(&[]);
        let records = parse_codex_file(&file, &entries, &serde_json::Value::Null).unwrap();
        assert_eq!(records.len(), 2, "配对后的 token_count 不得重复入账");
        let paired = &records[0];
        assert_eq!(paired.request_id, "codex-session:th-1:121546");
        assert_eq!(paired.input_tokens, 1000);
        assert_eq!(paired.cache_read_tokens, 800);
        assert_eq!(paired.output_tokens, 100, "output 不叠加 reasoning");
        let fallback = &records[1];
        assert_eq!(fallback.request_id, "codex-session:th-1:121560");
        assert_eq!(fallback.input_tokens, 200);
    }

    #[test]
    fn codex_priority_tier_doubles_cost() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("rollout-tier.jsonl");
        let tier = r#"{"type":"event_msg","payload":{"type":"thread_settings_applied","thread_settings":{"model":"gpt-6-luna","service_tier":"priority"}},"timestamp":"2026-12-24T07:00:00.000Z"}"#;
        let tc = r#"{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":100000,"cached_input_tokens":0,"output_tokens":100000}}},"timestamp":"2026-12-24T07:00:05.000Z"}"#;
        write_file(&file, &format!("{tier}\n{tc}\n"));
        let entries = merge_pricing(&[]);
        let records = parse_codex_file(&file, &entries, &serde_json::Value::Null).unwrap();
        assert_eq!(records.len(), 1);
        // gpt-6-luna 基准价 input 0.10 + output 0.50 = 0.06；priority 档 ×2 = 0.12。
        assert_eq!(records[0].cost_multiplier, 2.0);
        assert!((records[0].total_cost_usd - 0.12).abs() < 1e-9, "got {}", records[0].total_cost_usd);

        // default 档不加价。
        let file2 = dir.path().join("rollout-default.jsonl");
        let tier_default = r#"{"type":"event_msg","payload":{"type":"thread_settings_applied","thread_settings":{"model":"gpt-6-luna","service_tier":"default"}},"timestamp":"2026-12-24T07:00:00.000Z"}"#;
        write_file(&file2, &format!("{tier_default}\n{tc}\n"));
        let records2 = parse_codex_file(&file2, &entries, &serde_json::Value::Null).unwrap();
        assert_eq!(records2.len(), 1);
        assert_eq!(records2[0].cost_multiplier, 1.0);
        assert!((records2[0].total_cost_usd - 0.06).abs() < 1e-9, "got {}", records2[0].total_cost_usd);

        // 长上下文（input > 272,000）：input/cache ×2、output ×1.5；priority 档叠加。
        let long_tc = r#"{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":300000,"cached_input_tokens":0,"output_tokens":300000}}},"timestamp":"2026-12-24T07:00:06.000Z"}"#;
        let file3 = dir.path().join("rollout-long.jsonl");
        let tier_long = r#"{"type":"event_msg","payload":{"type":"thread_settings_applied","thread_settings":{"model":"gpt-6-luna","service_tier":"priority"}},"timestamp":"2026-12-24T07:00:00.000Z"}"#;
        write_file(&file3, &format!("{tier_long}\n{long_tc}\n"));
        let records3 = parse_codex_file(&file3, &entries, &serde_json::Value::Null).unwrap();
        assert_eq!(records3.len(), 1);
        // input 0.3M*0.1*2(长上下文)*2(priority)=0.12；output 0.3M*0.5*1.5*2=0.45。
        assert!((records3[0].total_cost_usd - 0.57).abs() < 1e-9, "got {}", records3[0].total_cost_usd);
    }

    #[test]
    fn codex_thread_ordinal_request_id_dedupes_across_resumed_rollout_files() {
        let home = tempfile::tempdir().unwrap();
        let store_base = tempfile::tempdir().unwrap();
        let dir = home.path().join(".codex/sessions/2026/12/24");
        let meta = r#"{"type":"session_meta","payload":{"id":"thread-A","session_id":"thread-A"},"timestamp":"2026-12-24T07:00:00.000Z"}"#;
        let ev = r#"{"timestamp":"2026-12-24T07:00:05.000Z","ordinal":42,"type":"token_usage_record","payload":{"thread_id":"thread-A","model":"gpt-6-luna","usage":{"input_tokens":100,"cached_input_tokens":0,"output_tokens":10}}}"#;
        // 同一线程被续写进两个 rollout 文件（历史事件重复出现）：按 线程:ordinal 只记一条。
        write_file(&dir.join("rollout-a.jsonl"), &format!("{meta}\n{ev}\n"));
        write_file(&dir.join("rollout-b.jsonl"), &format!("{meta}\n{ev}\n"));

        let store = UsageStore::new(store_base.path());
        let outcome = with_clean_opencode_env(|| scan_and_merge(&store, home.path())).unwrap();
        assert_eq!(outcome.imported, 1);
        let records = store.load_records().records;
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].request_id, "codex-session:thread-A:42");
    }

    #[test]
    fn sync_purges_stale_records_version_and_rebuilds() {
        let home = tempfile::tempdir().unwrap();
        let store_base = tempfile::tempdir().unwrap();
        let file = home.path().join(".claude/projects/proj/session.jsonl");
        write_file(
            &file,
            r#"{"type":"assistant","message":{"id":"m1","model":"claude-sonnet-4-6","usage":{"input_tokens":10,"output_tokens":5,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}},"timestamp":"2026-12-18T10:00:00Z"}"#,
        );
        let store = UsageStore::new(store_base.path());
        // 旧口径快照（version=1）里一条已过期 / 双计的旧记录：升级后必须整份作废重建。
        let snapshot = RecordsSnapshot {
            version: 1,
            last_sync: Some(1),
            records: vec![seed_legacy_record("stale-id", "codex", "unknown", 999, 1, 0)],
        };
        store.save_records(&snapshot).unwrap();

        let outcome = with_clean_opencode_env(|| scan_and_merge(&store, home.path())).unwrap();
        assert_eq!(outcome.imported, 1);
        let loaded = store.load_records();
        assert_eq!(loaded.version, RECORDS_VERSION);
        assert_eq!(loaded.records.len(), 1);
        assert_eq!(loaded.records[0].request_id, "claude-session:m1");
    }

    #[test]
    fn deepseek_peak_pricing_applies_tier_and_factor() {
        let home = tempfile::tempdir().unwrap();
        let store_base = tempfile::tempdir().unwrap();
        // 2026-12-21T02:00:00Z = 北京时间周一 10:00（高峰，DeepSeek 官方时段 09:00–12:00）。
        let peak_file = home.path().join(".claude/projects/proj/session-peak.jsonl");
        write_file(
            &peak_file,
            r#"{"type":"assistant","message":{"id":"msg_peak","model":"deepseek-flash","usage":{"input_tokens":1000000,"output_tokens":1000000,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}},"timestamp":"2026-12-21T02:00:00Z"}"#,
        );
        // 2026-12-21T12:00:00Z = 北京时间周一 20:00（空闲）。
        let off_file = home.path().join(".claude/projects/proj/session-off.jsonl");
        write_file(
            &off_file,
            r#"{"type":"assistant","message":{"id":"msg_off","model":"deepseek-flash","usage":{"input_tokens":1000000,"output_tokens":1000000,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}},"timestamp":"2026-12-21T12:00:00Z"}"#,
        );

        let store = UsageStore::new(store_base.path());
        scan_and_merge_with_schedule(&store, home.path(), Some(PeakSchedule::DeepSeek)).unwrap();
        let loaded = store.load_records();
        let peak = loaded
            .records
            .iter()
            .find(|r| r.request_id == "claude-session:msg_peak")
            .unwrap();
        let off = loaded
            .records
            .iter()
            .find(|r| r.request_id == "claude-session:msg_off")
            .unwrap();
        // deepseek-flash 表价 0.15/0.6 为空闲价：高峰翻倍 0.3/1.2 → 1.5 USD；空闲 0.75 USD。
        assert_eq!(peak.pricing_tier.as_deref(), Some("peak"));
        assert_eq!(off.pricing_tier.as_deref(), Some("off_peak"));
        assert!((peak.total_cost_usd - 1.5).abs() < 1e-9, "{}", peak.total_cost_usd);
        assert!((off.total_cost_usd - 0.75).abs() < 1e-9, "{}", off.total_cost_usd);

        // 按价表重算时保留已记录的峰谷档位。
        let entries = merge_pricing(&[]);
        let mut copy = peak.clone();
        copy.total_cost_usd = 0.0;
        recompute_record_cost(&mut copy, &entries, &serde_json::Value::Null);
        assert!((copy.total_cost_usd - 1.5).abs() < 1e-9, "{}", copy.total_cost_usd);
    }

    #[test]
    fn normalize_codex_model_strips_namespace_and_dates() {
        assert_eq!(normalize_codex_model("openai/gpt-6.3-astra"), "gpt-6.3-astra");
        assert_eq!(
            normalize_codex_model("ccs-buddy/wb-cn/DeepSeek-V4.1-Flash"),
            "deepseek-v4.1-flash"
        );
        assert_eq!(normalize_codex_model("gpt-6.2-sol-2026-03-05"), "gpt-6.2-sol");
        assert_eq!(normalize_codex_model("gpt-6.2-sol-20260305"), "gpt-6.2-sol");
    }
}
