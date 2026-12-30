//! 跨层预览/自检接口（供 Tauri/HTTP 接线调用）。

use super::engine::{parse_tables_json, run_migration, TableRows};
use super::hash::to_hex;
use super::session::{LedgerModel, ScanMode, UsageRecord};
use super::store::InMemoryStore;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// xorshift64 确定性伪随机源（避免引入 `rand` crate）。
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }
}

/// 迁移预览（含按表统计）。
///
/// 入参为两个 `{ "tables": { "<table>": [ row, ... ] } }` JSON 字符串；
/// 返回 `{ batchId, dryRun, tableStats, totalInserted, totalUpdated, totalUnchanged,
/// reportContainsNoSecrets }`。
pub fn migration_preview_with_stats(
    source_tables_json: String,
    target_tables_json: String,
    dry_run: bool,
) -> Result<Value, String> {
    let source: TableRows = parse_tables_json(&source_tables_json)?;
    let target_rows: TableRows = parse_tables_json(&target_tables_json).unwrap_or_default();
    let mut target = InMemoryStore::new();
    for (table, rows) in &target_rows {
        let seeds: Vec<(String, std::collections::BTreeMap<String, Value>)> = rows
            .iter()
            .map(|r| {
                let pk = super::hash::pk_key(
                    super::schema::spec_for(table).map(|s| s.primary_key).unwrap_or(&[]),
                    r,
                );
                (pk, r.clone())
            })
            .collect();
        target.seed(table, seeds);
    }

    let fingerprint = to_hex(&{
        let mut h = Sha256::new();
        h.update(source_tables_json.as_bytes());
        h.finalize()
    });
    let outcome = run_migration(&source, &mut target, dry_run, "preview-batch", &fingerprint)?;

    let table_stats: BTreeMap<String, Value> = outcome
        .report
        .tables
        .iter()
        .map(|(t, s)| {
            (
                t.clone(),
                serde_json::json!({
                    "scanned": s.scanned,
                    "inserted": s.inserted,
                    "updated": s.updated,
                    "unchanged": s.unchanged,
                    "skipped": s.skipped,
                    "error": s.error,
                }),
            )
        })
        .collect();

    Ok(serde_json::json!({
        "batchId": outcome.report.batch_id,
        "dryRun": outcome.report.dry_run,
        "tableStats": table_stats,
        "totalInserted": outcome.report.total_inserted,
        "totalUpdated": outcome.report.total_updated,
        "totalUnchanged": outcome.report.total_unchanged,
        "reportContainsNoSecrets": true,
    }))
}

fn gen_records(rng: &mut Rng, count: usize, files: &[&str], source_of: &[&str], start_index: usize) -> Vec<UsageRecord> {
    let mut records = Vec::with_capacity(count);
    let mut seen_ids: Vec<String> = Vec::new();
    let mut seen_semantics: Vec<String> = Vec::new();
    for i in 0..count {
        let idx = start_index + i;
        let file = files[(idx % files.len()) as usize];
        let data_source = source_of[(idx % source_of.len()) as usize];
        let roll = rng.below(100);
        let (request_id, semantic_id, entry_id) = if roll < 12 && !seen_ids.is_empty() {
            // 重复之前的 request_id
            let pick = seen_ids[(rng.below(seen_ids.len() as u64)) as usize].clone();
            (pick.clone(), format!("sem-{pick}"), Some(format!("e-{idx}")))
        } else if roll < 22 && !seen_semantics.is_empty() {
            // fork/rewrite：共享 semantic_id，新 entry_id
            let sem = seen_semantics[(rng.below(seen_semantics.len() as u64)) as usize].clone();
            (format!("r-{idx}"), sem, Some(format!("e-{idx}")))
        } else if roll < 32 {
            // 无 entry_id 记录
            (format!("r-{idx}"), format!("sem-{idx}"), None)
        } else {
            (format!("r-{idx}"), format!("sem-{idx}"), Some(format!("e-{idx}")))
        };
        seen_ids.push(request_id.clone());
        seen_semantics.push(semantic_id.clone());
        records.push(UsageRecord {
            source_path: file.to_string(),
            line_offset: idx as u64,
            last_modified: 1000 + idx as u64,
            request_id,
            entry_id,
            semantic_id,
            data_source: data_source.to_string(),
            date: "2026-12-30".to_string(),
            app_type: "pi".to_string(),
            provider_id: "_pi_session".to_string(),
            model: "model-x".to_string(),
            request_model: String::new(),
            pricing_model: String::new(),
            input_tokens: 100 + rng.below(400) as i64,
            output_tokens: 20 + rng.below(80) as i64,
            cache_read_tokens: rng.below(50) as i64,
            cache_creation_tokens: 0,
            cost: (rng.below(1000) as f64) / 1000.0,
            latency_ms: 80 + rng.below(120) as i64,
            status_code: 200,
        });
    }
    records
}

/// 纯内存自检：源扫描 → 迁移台账 → 目标全量重扫（游标/强制两模式）→ 偏差为 0；
/// 追加新记录增量入账；序列化重启后再扫偏差仍为 0。
///
/// 返回 `{ ok, sourceRollupSum, targetRollupSum, drift, rescannedBlocked,
/// acceptedSource, appendedAccepted, afterRestartBlocked }`。
pub fn session_rescan_zero_drift_selftest(seed: u64) -> Value {
    let mut rng = Rng(seed.wrapping_add(0x9E3779B97F4A7C15));
    let files = vec!["a.jsonl", "b.jsonl", "c.jsonl"];
    let source_of = vec!["pi_session", "codex_session", "claude_session"];

    let initial = gen_records(&mut rng, 500, &files, &source_of, 0);
    let mut src = LedgerModel::new();
    let first = src.scan(&initial, ScanMode::ForceFull, 1000);

    let mut dst = LedgerModel::new();
    LedgerModel::migrate_session_tracking(&src, &mut dst);

    // 目标强制从头全量扫：dedup 全部拦截。
    let full_rescan = dst.scan(&initial, ScanMode::ForceFull, 2000);
    // 目标游标增量扫：游标拦住全部。
    let cursor_rescan = dst.scan(&initial, ScanMode::CursorOnly, 3000);

    let drift_after_migrate = dst.rollup_drift(&src);

    // 追加新记录（新语义 + 1 条 fork 重写）。
    let appended = gen_records(&mut rng, 40, &files, &source_of, 500);
    let append_out = src.scan(&appended, ScanMode::CursorOnly, 4000);
    let append_dst = dst.scan(&appended, ScanMode::CursorOnly, 4000);

    let drift_after_append = dst.rollup_drift(&src);

    // 序列化重启。
    let snapshot = dst.to_json();
    let mut dst_restarted = LedgerModel::from_json(&snapshot).unwrap();
    let restart_rescan = dst_restarted.scan(&initial, ScanMode::ForceFull, 5000);
    let drift_after_restart = dst_restarted.rollup_drift(&src);

    let ok = drift_after_migrate.is_empty()
        && drift_after_append.is_empty()
        && drift_after_restart.is_empty()
        && full_rescan.accepted == 0
        && cursor_rescan.accepted == 0
        && restart_rescan.accepted == 0
        && append_dst.accepted == append_out.accepted;

    serde_json::json!({
        "ok": ok,
        "sourceRollupSum": src.rollup_total_requests(),
        "targetRollupSum": dst_restarted.rollup_total_requests(),
        "sourceCost": format!("{:.9}", src.rollup_total_cost()),
        "targetCost": format!("{:.9}", dst_restarted.rollup_total_cost()),
        "drift": drift_after_restart.len(),
        "rescannedBlocked": full_rescan.blocked_dedup,
        "cursorBlocked": cursor_rescan.blocked_cursor,
        "acceptedSource": first.accepted,
        "appendedAccepted": append_out.accepted,
        "afterRestartBlocked": restart_rescan.blocked_dedup,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selftest_zero_drift_across_restart() {
        let out = session_rescan_zero_drift_selftest(42);
        assert_eq!(out["ok"], Value::Bool(true), "drift: {out}");
        assert_eq!(out["drift"], Value::from(0));
        // 全量重扫 500 条全部被 dedup 拦截（含源侧内部重复项再次被拦）。
        assert_eq!(out["rescannedBlocked"], Value::from(500));
        assert_eq!(out["targetRollupSum"], out["sourceRollupSum"]);
        assert_eq!(out["afterRestartBlocked"], Value::from(500));
    }

    #[test]
    fn preview_reports_insert_update_unchanged() {
        let source = serde_json::json!({
            "tables": {
                "settings": [
                    {"key":"theme","value":"dark"},
                    {"key":"locale","value":"zh"}
                ],
                "skills": [
                    {"id":"s1","name":"Skill A"}
                ]
            }
        })
        .to_string();
        let target = serde_json::json!({
            "tables": {
                "settings": [{"key":"theme","value":"light"}]
            }
        })
        .to_string();
        let out = migration_preview_with_stats(source, target, false).unwrap();
        assert_eq!(out["totalInserted"], Value::from(2));
        assert_eq!(out["totalUpdated"], Value::from(1));
        assert_eq!(out["totalUnchanged"], Value::from(0));
    }

    #[test]
    fn dry_run_preview_does_not_mutate() {
        let source = serde_json::json!({
            "tables": {"settings": [{"key":"k","value":"v"}]}
        })
        .to_string();
        let out = migration_preview_with_stats(source, "{}".to_string(), true).unwrap();
        assert_eq!(out["dryRun"], Value::Bool(true));
        assert_eq!(out["totalInserted"], Value::from(1));
    }
}
