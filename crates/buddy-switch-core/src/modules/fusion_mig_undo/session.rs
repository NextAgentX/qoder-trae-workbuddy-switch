//! 会话用量台账内存模型：`usage_daily_rollups` / `session_log_sync` / `session_usage_dedup`。
//!
//! 列名、主键、去重规则逐字对齐上游固定 SHA cc-switch：
//! - `usage_daily_rollups` 主键 `(date, app_type, provider_id, model, request_model, pricing_model)`；
//! - `session_log_sync` 主键 `file_path`，游标列 `last_line_offset` / `last_byte_offset` /
//!   `last_tail_fingerprint` / `parser_state` / `reasoning_effort_synced`；
//! - `session_usage_dedup` 主键 `(data_source, request_id)`，语义索引
//!   `(data_source, semantic_id, has_entry_id)`，用于 fork/rewrite 去重。
//!
//! 去重判定镜像上游 `pi_record_seen`：先按 `(data_source, request_id)` 精确命中；
//! 未命中再按 `(data_source, semantic_id)` 语义命中——记录带 entry_id 时只拦
//! `has_entry_id=0` 的旧语义行，无 entry_id 时拦任意同语义行。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// 单条会话用量记录（扫描器输入的规范化形态）。
#[derive(Debug, Clone, PartialEq)]
pub struct UsageRecord {
    pub source_path: String,
    pub line_offset: u64,
    pub last_modified: u64,
    /// 台账合成请求 ID（对应 `session_usage_dedup.request_id`）。
    pub request_id: String,
    /// 原始 entry_id；`None` 对应 `has_entry_id = 0`。
    pub entry_id: Option<String>,
    pub semantic_id: String,
    pub data_source: String,
    pub date: String,
    pub app_type: String,
    pub provider_id: String,
    pub model: String,
    pub request_model: String,
    pub pricing_model: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_creation_tokens: i64,
    pub cost: f64,
    pub latency_ms: i64,
    pub status_code: i32,
}

impl UsageRecord {
    pub fn has_entry_id(&self) -> bool {
        self.entry_id.is_some()
    }
}

/// 扫描模式：游标增量 / 强制从头全量。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanMode {
    /// 正常按游标扫：游标已到尾的文件跳过。
    CursorOnly,
    /// 强制从头全量扫：忽略游标，由 dedup 台账兜底拦截。
    ForceFull,
}

/// `usage_daily_rollups` 行。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RollupRow {
    pub request_count: u64,
    pub success_count: u64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_creation_tokens: i64,
    pub input_token_semantics: i64,
    pub total_cost_usd: String,
    pub avg_latency_ms: i64,
}

/// `session_log_sync` 游标行。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncCursorRow {
    pub file_path: String,
    pub last_modified: u64,
    pub last_line_offset: u64,
    pub last_synced_at: u64,
    pub last_byte_offset: Option<u64>,
    pub last_tail_fingerprint: Option<i64>,
    pub parser_state: Option<String>,
    pub reasoning_effort_synced: i64,
}

/// `session_usage_dedup` 去重行。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DedupRow {
    pub data_source: String,
    pub request_id: String,
    pub semantic_id: String,
    pub has_entry_id: i64,
}

/// 扫描结果统计。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanOutcome {
    /// 读取到的记录总数。
    pub scanned: u64,
    /// 新入账数量。
    pub accepted: u64,
    /// 被 dedup 台账拦截。
    pub blocked_dedup: u64,
    /// 被游标拦截。
    pub blocked_cursor: u64,
}

/// 三个上游台账表的内存模型。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct LedgerModel {
    rollups: BTreeMap<String, RollupRow>,
    sync: BTreeMap<String, SyncCursorRow>,
    dedup: BTreeMap<String, DedupRow>,
}

fn dedup_key(data_source: &str, request_id: &str) -> String {
    serde_json::to_string(&(data_source, request_id)).unwrap_or_default()
}

impl LedgerModel {
    pub fn new() -> Self {
        Self::default()
    }

    fn rollup_key(r: &UsageRecord) -> String {
        serde_json::to_string(&(
            r.date.clone(),
            r.app_type.clone(),
            r.provider_id.clone(),
            r.model.clone(),
            r.request_model.clone(),
            r.pricing_model.clone(),
        ))
        .unwrap_or_default()
    }

    fn semantic_seen(&self, r: &UsageRecord) -> bool {
        let has_entry = r.has_entry_id() as i64;
        self.dedup.values().any(|d| {
            d.data_source == r.data_source
                && d.semantic_id == r.semantic_id
                && (has_entry == 0 || d.has_entry_id == 0)
        })
    }

    /// 扫描一批记录，按模式入账。
    pub fn scan(&mut self, records: &[UsageRecord], mode: ScanMode, now_ms: u64) -> ScanOutcome {
        let mut outcome = ScanOutcome::default();
        for r in records {
            outcome.scanned += 1;

            if mode == ScanMode::CursorOnly {
                if let Some(cursor) = self.sync.get(&r.source_path) {
                    if cursor.last_line_offset >= r.line_offset {
                        outcome.blocked_cursor += 1;
                        continue;
                    }
                }
            }

            if self.dedup.contains_key(&dedup_key(&r.data_source, &r.request_id)) {
                outcome.blocked_dedup += 1;
                continue;
            }
            if self.semantic_seen(r) {
                outcome.blocked_dedup += 1;
                continue;
            }

            // 入账：dedup 台账
            self.dedup.insert(
                dedup_key(&r.data_source, &r.request_id),
                DedupRow {
                    data_source: r.data_source.clone(),
                    request_id: r.request_id.clone(),
                    semantic_id: r.semantic_id.clone(),
                    has_entry_id: r.has_entry_id() as i64,
                },
            );

            // 游标推进
            let cursor = self.sync.entry(r.source_path.clone()).or_insert(SyncCursorRow {
                file_path: r.source_path.clone(),
                last_modified: r.last_modified,
                last_line_offset: r.line_offset,
                last_synced_at: now_ms,
                last_byte_offset: Some(r.line_offset),
                last_tail_fingerprint: None,
                parser_state: None,
                reasoning_effort_synced: 0,
            });
            cursor.last_line_offset = cursor.last_line_offset.max(r.line_offset);
            cursor.last_modified = r.last_modified;
            cursor.last_synced_at = now_ms;
            cursor.last_byte_offset = Some(r.line_offset);

            // 日汇总累加（镜像上游 rollup：count/token/cost 累加，latency 加权平均）。
            let key = Self::rollup_key(r);
            let success = (200..300).contains(&r.status_code);
            match self.rollups.entry(key) {
                std::collections::btree_map::Entry::Occupied(mut occ) => {
                    let row = occ.get_mut();
                    let old_count = row.request_count;
                    row.request_count += 1;
                    row.success_count += u64::from(success);
                    row.input_tokens += r.input_tokens;
                    row.output_tokens += r.output_tokens;
                    row.cache_read_tokens += r.cache_read_tokens;
                    row.cache_creation_tokens += r.cache_creation_tokens;
                    row.input_token_semantics += 0;
                    let old_cost: f64 = row.total_cost_usd.parse().unwrap_or(0.0);
                    row.total_cost_usd = format!("{:.9}", old_cost + r.cost);
                    let total_lat = row.avg_latency_ms as i64 * old_count as i64 + r.latency_ms;
                    row.avg_latency_ms = total_lat / row.request_count as i64;
                }
                std::collections::btree_map::Entry::Vacant(occ) => {
                    occ.insert(RollupRow {
                        request_count: 1,
                        success_count: u64::from(success),
                        input_tokens: r.input_tokens,
                        output_tokens: r.output_tokens,
                        cache_read_tokens: r.cache_read_tokens,
                        cache_creation_tokens: r.cache_creation_tokens,
                        input_token_semantics: 0,
                        total_cost_usd: format!("{:.9}", r.cost),
                        avg_latency_ms: r.latency_ms,
                    });
                }
            }
            outcome.accepted += 1;
        }
        outcome
    }

    /// 把源侧台账幂等迁入目标：
    /// - 游标行整体覆盖；
    /// - dedup 行按主键补缺（OR IGNORE 语义）；
    /// - rollup 按主键整体替换，**不与目标已有行盲目相加**（避免翻倍）。
    pub fn migrate_session_tracking(src: &LedgerModel, dst: &mut LedgerModel) {
        for (path, cursor) in &src.sync {
            dst.sync.insert(path.clone(), cursor.clone());
        }
        for (d, row) in &src.dedup {
            dst.dedup.entry(d.clone()).or_insert_with(|| row.clone());
        }
        for (k, row) in &src.rollups {
            dst.rollups.insert(k.clone(), row.clone());
        }
    }

    /// 两个模型 rollup 逐主键比对偏差；返回非零偏差项。
    pub fn rollup_drift(&self, other: &LedgerModel) -> Vec<DriftItem> {
        let mut drifts = Vec::new();
    let all_keys: std::collections::BTreeSet<&String> =
        self.rollups.keys().chain(other.rollups.keys()).collect();
        for key in all_keys {
            let a = self.rollups.get(key);
            let b = other.rollups.get(key);
            match (a, b) {
                (Some(x), Some(y)) => {
                    if x.request_count != y.request_count
                        || x.success_count != y.success_count
                        || x.input_tokens != y.input_tokens
                        || x.output_tokens != y.output_tokens
                        || x.cache_read_tokens != y.cache_read_tokens
                        || x.cache_creation_tokens != y.cache_creation_tokens
                        || (x.total_cost_usd.parse::<f64>().unwrap_or(0.0)
                            - y.total_cost_usd.parse::<f64>().unwrap_or(0.0))
                            .abs()
                            > 1e-9
                    {
                        drifts.push(DriftItem {
            key: key.clone(),
            reason: format!("row mismatch: {x:?} vs {y:?}"),
                        });
                    }
                }
                (Some(_), None) | (None, Some(_)) => {
                    drifts.push(DriftItem {
                        key: key.clone(),
                        reason: "rollup row missing on one side".to_string(),
                    });
                }
                (None, None) => {}
            }
        }
        drifts
    }

    pub fn rollup_total_requests(&self) -> u64 {
        self.rollups.values().map(|r| r.request_count).sum()
    }

    pub fn rollup_total_cost(&self) -> f64 {
        self.rollups
            .values()
            .map(|r| r.total_cost_usd.parse::<f64>().unwrap_or(0.0))
            .sum()
    }

    pub fn dedup_count(&self) -> usize {
        self.dedup.len()
    }

    pub fn sync_count(&self) -> usize {
        self.sync.len()
    }

    /// 序列化整个台账（进程重启模拟）。
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// 从 JSON 反序列化。
    pub fn from_json(v: &Value) -> Result<LedgerModel, String> {
        serde_json::from_value(v.clone()).map_err(|e| e.to_string())
    }
}

/// 偏差明细。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriftItem {
    pub key: String,
    pub reason: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(
        source: &str,
        offset: u64,
        request_id: &str,
        semantic: &str,
        entry_id: Option<&str>,
        date: &str,
        input: i64,
        cost: f64,
    ) -> UsageRecord {
        UsageRecord {
            source_path: source.to_string(),
            line_offset: offset,
            last_modified: 1000 + offset,
            request_id: request_id.to_string(),
            entry_id: entry_id.map(|s| s.to_string()),
            semantic_id: semantic.to_string(),
            data_source: "pi_session".to_string(),
            date: date.to_string(),
            app_type: "pi".to_string(),
            provider_id: "_pi_session".to_string(),
            model: "model-x".to_string(),
            request_model: "".to_string(),
            pricing_model: "".to_string(),
            input_tokens: input,
            output_tokens: 10,
            cache_read_tokens: 0,
            cache_creation_tokens: 0,
            cost,
            latency_ms: 100,
            status_code: 200,
        }
    }

    #[test]
    fn dedup_blocks_repeat_and_semantic_fork_rule() {
        let mut led = LedgerModel::new();
        let records = vec![
            rec("a.jsonl", 1, "r1", "sem-a", Some("e1"), "2026-12-30", 100, 0.1),
            // 完全重复 request_id
            rec("a.jsonl", 2, "r1", "sem-a", Some("e1"), "2026-12-30", 100, 0.1),
            // fork 共享 semantic、不同 entry_id、带 entry_id：上游语义只拦 has_entry_id=0 的旧行，不拦
            rec("a.jsonl", 3, "r2", "sem-a", Some("e2"), "2026-12-30", 100, 0.1),
            // 无 entry_id 的新语义行
            rec("b.jsonl", 1, "r3", "sem-b", None, "2026-12-30", 200, 0.2),
            // 无 entry_id 且共享 sem-a：被旧语义行拦截
            rec("b.jsonl", 2, "r4", "sem-a", None, "2026-12-30", 200, 0.2),
        ];
        let out = led.scan(&records, ScanMode::ForceFull, 1000);
        assert_eq!(out.accepted, 3);
        assert_eq!(out.blocked_dedup, 2);
        assert_eq!(led.rollup_total_requests(), 3);
    }

    #[test]
    fn cursor_mode_blocks_already_scanned_file() {
        let mut led = LedgerModel::new();
        let first = vec![rec("a.jsonl", 5, "r1", "sem-a", None, "2026-12-30", 100, 0.1)];
        led.scan(&first, ScanMode::CursorOnly, 1000);
        let rescan = vec![
            rec("a.jsonl", 1, "r1", "sem-a", None, "2026-12-30", 100, 0.1),
            rec("a.jsonl", 7, "r2", "sem-b", None, "2026-12-30", 50, 0.05),
        ];
        let out = led.scan(&rescan, ScanMode::CursorOnly, 2000);
        assert_eq!(out.blocked_cursor, 1);
        assert_eq!(out.accepted, 1);
    }

    #[test]
    fn migrate_is_idempotent_no_double_count() {
        let mut src = LedgerModel::new();
        let records = vec![
            rec("a.jsonl", 1, "r1", "sem-a", None, "2026-12-30", 100, 0.1),
            rec("a.jsonl", 2, "r2", "sem-b", None, "2026-12-30", 200, 0.2),
        ];
        src.scan(&records, ScanMode::ForceFull, 1000);

        let mut dst = LedgerModel::new();
        LedgerModel::migrate_session_tracking(&src, &mut dst);
        LedgerModel::migrate_session_tracking(&src, &mut dst);
        assert_eq!(dst.rollup_total_requests(), 2);
        assert!(dst.rollup_drift(&src).is_empty());
    }

    #[test]
    fn roundtrip_json_preserves_ledger() {
        let mut led = LedgerModel::new();
        let records = vec![rec("a.jsonl", 1, "r1", "sem-a", None, "2026-12-30", 100, 0.1)];
        led.scan(&records, ScanMode::ForceFull, 1000);
        let v = led.to_json();
        let restored = LedgerModel::from_json(&v).unwrap();
        assert_eq!(restored, led);
    }

    #[test]
    fn rollup_accumulates_counts_tokens_cost_and_avg_latency() {
        let mut led = LedgerModel::new();
        let records = vec![
            rec("a.jsonl", 1, "r1", "sem-a", None, "2026-12-30", 100, 0.1),
            rec("a.jsonl", 2, "r2", "sem-b", None, "2026-12-30", 200, 0.2),
            rec("a.jsonl", 3, "r3", "sem-c", None, "2026-12-30", 300, 0.3),
        ];
        led.scan(&records, ScanMode::ForceFull, 1000);
        let row = led.rollups.values().next().unwrap();
        assert_eq!(row.request_count, 3);
        assert_eq!(row.success_count, 3);
        assert_eq!(row.input_tokens, 600);
        assert_eq!(row.output_tokens, 30);
        assert!((row.total_cost_usd.parse::<f64>().unwrap() - 0.6).abs() < 1e-9);
        assert_eq!(row.avg_latency_ms, 100);
    }

    #[test]
    fn migrate_copies_cursors_and_dedup_rows() {
        let mut src = LedgerModel::new();
        let records = vec![
            rec("a.jsonl", 1, "r1", "sem-a", None, "2026-12-30", 100, 0.1),
            rec("b.jsonl", 1, "r2", "sem-b", Some("e1"), "2026-12-30", 100, 0.1),
        ];
        src.scan(&records, ScanMode::ForceFull, 1000);
        let mut dst = LedgerModel::new();
        LedgerModel::migrate_session_tracking(&src, &mut dst);
        assert_eq!(dst.sync_count(), 2);
        assert_eq!(dst.dedup_count(), 2);
        assert_eq!(dst.rollup_total_requests(), 2);
        assert!(dst.rollup_drift(&src).is_empty());
    }

    #[test]
    fn force_full_rescan_accepts_nothing_new() {
        let mut led = LedgerModel::new();
        let records: Vec<_> = (0..5).map(|i| rec("a.jsonl", i + 1, &format!("r{i}"), &format!("sem-{i}"), None, "2026-12-30", 100, 0.1)).collect();
        led.scan(&records, ScanMode::ForceFull, 1000);
        let again = led.scan(&records, ScanMode::ForceFull, 2000);
        assert_eq!(again.accepted, 0);
        assert_eq!(again.blocked_dedup, 5);
        assert_eq!(led.rollup_total_requests(), 5);
    }

    #[test]
    fn appended_records_after_migration_match_source() {
        let mut src = LedgerModel::new();
        let mut dst = LedgerModel::new();
        let batch1 = vec![rec("a.jsonl", 1, "r1", "sem-a", None, "2026-12-30", 100, 0.1)];
        src.scan(&batch1, ScanMode::CursorOnly, 1000);
        LedgerModel::migrate_session_tracking(&src, &mut dst);
        let batch2 = vec![rec("a.jsonl", 2, "r2", "sem-b", None, "2026-12-30", 50, 0.05)];
        src.scan(&batch2, ScanMode::CursorOnly, 2000);
        dst.scan(&batch2, ScanMode::CursorOnly, 2000);
        assert!(dst.rollup_drift(&src).is_empty());
        assert_eq!(dst.rollup_total_requests(), 2);
    }

    #[test]
    fn drift_detects_rollup_mismatch() {
        let mut src = LedgerModel::new();
        src.scan(&[rec("a.jsonl", 1, "r1", "sem-a", None, "2026-12-30", 100, 0.1)], ScanMode::ForceFull, 1000);
        let mut dst = LedgerModel::new();
        dst.scan(&[rec("a.jsonl", 1, "r1", "sem-a", None, "2026-12-30", 999, 0.1)], ScanMode::ForceFull, 1000);
        assert!(!dst.rollup_drift(&src).is_empty());
    }

    #[test]
    fn different_data_source_does_not_share_dedup() {
        let mut led = LedgerModel::new();
        let mut r1 = rec("a.jsonl", 1, "r1", "sem-a", None, "2026-12-30", 100, 0.1);
        r1.data_source = "pi_session".to_string();
        let mut r2 = rec("a.jsonl", 2, "r1", "sem-a", None, "2026-12-30", 100, 0.1);
        r2.data_source = "claude_session".to_string();
        let out = led.scan(&[r1, r2], ScanMode::ForceFull, 1000);
        assert_eq!(out.accepted, 2);
        assert_eq!(out.blocked_dedup, 0);
    }

    #[test]
    fn cursor_blocks_equal_offset_but_passes_greater() {
        let mut led = LedgerModel::new();
        led.scan(&[rec("a.jsonl", 5, "r1", "sem-a", None, "2026-12-30", 100, 0.1)], ScanMode::CursorOnly, 1000);
        let out = led.scan(
            &[rec("a.jsonl", 5, "r2", "sem-b", None, "2026-12-30", 100, 0.1), rec("a.jsonl", 6, "r3", "sem-c", None, "2026-12-30", 100, 0.1)],
            ScanMode::CursorOnly,
            2000,
        );
        assert_eq!(out.blocked_cursor, 1);
        assert_eq!(out.accepted, 1);
    }

    #[test]
    fn force_full_twice_keeps_single_rollup_count() {
        let mut led = LedgerModel::new();
        let batch: Vec<_> = (0..4).map(|i| rec("a.jsonl", i + 1, &format!("r{i}"), &format!("s{i}"), None, "2026-12-30", 100, 0.1)).collect();
        led.scan(&batch, ScanMode::ForceFull, 1000);
        led.scan(&batch, ScanMode::ForceFull, 2000);
        assert_eq!(led.rollup_total_requests(), 4);
    }
}
