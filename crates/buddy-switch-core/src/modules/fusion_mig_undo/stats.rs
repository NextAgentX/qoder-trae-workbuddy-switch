//! 按表迁移统计与汇总报告（`inserted / updated / unchanged / skipped / error` 精确区分）。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 单表迁移统计。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TableMigrationStat {
    /// 扫描到的源行总数。
    pub scanned: u64,
    /// 目标表不存在该主键，执行了插入。
    pub inserted: u64,
    /// 主键存在但内容 hash 不同，执行了更新。
    pub updated: u64,
    /// 主键存在且 hash 相同，未写库（幂等重跑）。
    pub unchanged: u64,
    /// 因策略跳过（dry-run 预览不计入写；被显式跳过的行）。
    pub skipped: u64,
    /// 处理失败的行。
    pub error: u64,
}

impl TableMigrationStat {
    /// 已处理行 = inserted + updated + unchanged + skipped + error。
    pub fn total_processed(&self) -> u64 {
        self.inserted
            .saturating_add(self.updated)
            .saturating_add(self.unchanged)
            .saturating_add(self.skipped)
            .saturating_add(self.error)
    }

    /// 闭合恒等式：`scanned == inserted + updated + unchanged + skipped + error`。
    pub fn is_closed(&self) -> bool {
        self.scanned == self.total_processed()
    }

    pub fn record_inserted(&mut self) {
        self.scanned = self.scanned.saturating_add(1);
        self.inserted = self.inserted.saturating_add(1);
    }

    pub fn record_updated(&mut self) {
        self.scanned = self.scanned.saturating_add(1);
        self.updated = self.updated.saturating_add(1);
    }

    pub fn record_unchanged(&mut self) {
        self.scanned = self.scanned.saturating_add(1);
        self.unchanged = self.unchanged.saturating_add(1);
    }

    pub fn record_skipped(&mut self) {
        self.scanned = self.scanned.saturating_add(1);
        self.skipped = self.skipped.saturating_add(1);
    }

    pub fn record_error(&mut self) {
        self.scanned = self.scanned.saturating_add(1);
        self.error = self.error.saturating_add(1);
    }
}

/// 脱敏后的单行错误（不含 secret 原文）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RedactedError {
    pub table: String,
    pub pk_key: String,
    pub message: String,
}

/// 整批迁移报告。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct MigrationReport {
    pub batch_id: String,
    pub dry_run: bool,
    pub tables: BTreeMap<String, TableMigrationStat>,
    pub total_inserted: u64,
    pub total_updated: u64,
    pub total_unchanged: u64,
    /// 批处理是否被中止（AbortAll）。
    pub aborted: bool,
    pub errors: Vec<RedactedError>,
}

impl MigrationReport {
    /// 汇总各表 `inserted` / `updated` / `unchanged`，与总量闭合校验。
    pub fn reconcile_totals(&mut self) {
        self.total_inserted = self.tables.values().map(|s| s.inserted).sum::<u64>();
        self.total_updated = self.tables.values().map(|s| s.updated).sum::<u64>();
        self.total_unchanged = self.tables.values().map(|s| s.unchanged).sum::<u64>();
    }

    /// 各表闭合且总量等于各表之和。
    pub fn is_consistent(&self) -> bool {
        self.tables.values().all(|s| s.is_closed())
            && self.total_inserted == self.tables.values().map(|s| s.inserted).sum::<u64>()
            && self.total_updated == self.tables.values().map(|s| s.updated).sum::<u64>()
            && self.total_unchanged == self.tables.values().map(|s| s.unchanged).sum::<u64>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_incrementers_keep_closed() {
        let mut s = TableMigrationStat::default();
        s.record_inserted();
        s.record_inserted();
        s.record_updated();
        s.record_unchanged();
        s.record_skipped();
        s.record_error();
        assert_eq!(s.scanned, 6);
        assert_eq!(s.total_processed(), 6);
        assert!(s.is_closed());
        assert_eq!((s.inserted, s.updated, s.unchanged, s.skipped, s.error), (2, 1, 1, 1, 1));
    }

    #[test]
    fn report_reconciles_totals() {
        let mut tables = BTreeMap::new();
        let mut a = TableMigrationStat::default();
        a.record_inserted();
        a.record_unchanged();
        let mut b = TableMigrationStat::default();
        b.record_updated();
        b.record_inserted();
        tables.insert("a".to_string(), a);
        tables.insert("b".to_string(), b);
        let mut report = MigrationReport {
            batch_id: "b".into(),
            dry_run: false,
            tables,
            ..Default::default()
        };
        report.reconcile_totals();
        assert_eq!(report.total_inserted, 2);
        assert_eq!(report.total_updated, 1);
        assert_eq!(report.total_unchanged, 1);
        assert!(report.is_consistent());
    }

    #[test]
    fn inconsistent_total_detected() {
        let report = MigrationReport {
            batch_id: "b".into(),
            dry_run: false,
            tables: BTreeMap::new(),
            total_inserted: 5,
            ..Default::default()
        };
        assert!(!report.is_consistent());
    }

    #[test]
    fn redacted_error_serde_roundtrip() {
        let e = RedactedError {
            table: "providers".into(),
            pk_key: r#"["p1","claude"]"#.into(),
            message: "boom".into(),
        };
        let v = serde_json::to_value(&e).unwrap();
        let back: RedactedError = serde_json::from_value(v).unwrap();
        assert_eq!(back, e);
    }
}
