//! 迁移事务台账（journal）与逆向 Undo。
//!
//! - 台账可 serde 序列化落盘，重开进程可读取；
//! - Undo 逆序回放：`Inserted` → Delete，`Updated` → 恢复 before-image；
//! - 迁移后被用户改过的行不盲覆盖；整批逆向写入单事务原子提交；
//! - 已 Undo 的台账再次 Undo 幂等返回 0 变更。

use super::hash::row_hash;
use super::stats::TableMigrationStat;
use super::store::{MigrationStore, PlannedWrite};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// 台账中的单条变更记录。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind")]
pub enum JournalEntry {
    /// 迁移新增的行：Undo 时在「当前行 == 迁移后内容」前提下删除。
    Inserted {
        table: String,
        pk_key: String,
        row_hash_after: String,
    },
    /// 迁移更新的行：Undo 时在「当前行 == 迁移后内容」前提下恢复 before-image。
    Updated {
        table: String,
        pk_key: String,
        before_row: BTreeMap<String, serde_json::Value>,
        after_row_hash: String,
    },
}

/// 整批迁移台账。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MigrationBatchJournal {
    pub batch_id: String,
    pub source_fingerprint: String,
    pub started_ms: u64,
    pub finished_ms: u64,
    /// `"committed"` | `"undone"`。
    pub state: String,
    pub entries: Vec<JournalEntry>,
    pub table_stats: BTreeMap<String, TableMigrationStat>,
}

/// Undo 冲突处理策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UndoConflictMode {
    /// 跳过被用户改过的行（默认，保护用户后续修改），记入 conflicts。
    SkipChanged,
    /// 任一冲突即整个 Undo 中止，一条都不回滚。
    FailAll,
}

/// 冲突明细（表 + 主键 + 原因）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConflictRecord {
    pub table: String,
    pub pk_key: String,
    pub reason: String,
}

/// Undo 结果报告。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct UndoReport {
    pub undone: bool,
    pub already_undone: bool,
    /// 删除的迁移新增行数。
    pub deleted: u64,
    /// 恢复 before-image 的更新行数。
    pub restored: u64,
    /// 当前已不存在（无需动作）。
    pub already_gone: u64,
    /// 因用户改过而跳过的冲突数。
    pub conflicts_skipped: u64,
    pub conflicts: Vec<ConflictRecord>,
}

const STATE_COMMITTED: &str = "committed";
const STATE_UNDONE: &str = "undone";

/// 原子写台账：先写临时文件再 rename（崩溃不留半截台账）。
pub fn save_journal(path: &str, journal: &MigrationBatchJournal) -> Result<(), String> {
    let body = serde_json::to_string_pretty(journal).map_err(|e| e.to_string())?;
    let p = Path::new(path);
    if let Some(parent) = p.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let tmp = format!("{path}.tmp-{}", std::process::id());
    fs::write(&tmp, body.as_bytes()).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok(())
}

/// 从磁盘读取台账。
pub fn load_journal(path: &str) -> Result<MigrationBatchJournal, String> {
    let body = fs::read_to_string(path).map_err(|e| e.to_string())?;
    serde_json::from_str(&body).map_err(|e| e.to_string())
}

/// 对台账执行逆向 Undo。
///
/// `batch_id` 用于校验台账归属；`mode` 决定遇到用户改过的行时跳过还是中止。
pub fn undo_batch(
    store: &mut dyn MigrationStore,
    journal_path: &str,
    batch_id: &str,
    mode: UndoConflictMode,
) -> Result<UndoReport, String> {
    let mut journal = load_journal(journal_path)?;
    if journal.batch_id != batch_id {
        return Err(format!(
            "batch_id mismatch: journal has '{}', requested '{batch_id}'",
            journal.batch_id
        ));
    }

    if journal.state == STATE_UNDONE {
        return Ok(UndoReport {
            undone: false,
            already_undone: true,
            ..Default::default()
        });
    }
    if journal.state != STATE_COMMITTED {
        return Err(format!("unknown journal state: '{}'", journal.state));
    }

    let mut undo_writes: Vec<PlannedWrite> = Vec::with_capacity(journal.entries.len());
    let mut report = UndoReport::default();
    let mut conflicts: Vec<ConflictRecord> = Vec::new();

    // 逆序回放。
    for entry in journal.entries.iter().rev() {
        match entry {
            JournalEntry::Inserted {
                table,
                pk_key,
                row_hash_after,
            } => match store.get(table, pk_key)? {
                None => {
                    report.already_gone += 1;
                }
                Some(cur) => {
                    if row_hash(&cur) == *row_hash_after {
                        undo_writes.push(PlannedWrite::Delete {
                            table: table.clone(),
                            pk_key: pk_key.clone(),
                        });
                        report.deleted += 1;
                    } else {
                        let reason = "row changed after migration".to_string();
                        if mode == UndoConflictMode::FailAll {
                            return Err(format!(
                                "FailAll abort: {table}/{pk_key} {reason}"
                            ));
                        }
                        report.conflicts_skipped += 1;
                        conflicts.push(ConflictRecord {
                            table: table.clone(),
                            pk_key: pk_key.clone(),
                            reason,
                        });
                    }
                }
            },
            JournalEntry::Updated {
                table,
                pk_key,
                before_row,
                after_row_hash,
            } => match store.get(table, pk_key)? {
                None => {
                    // 原行已不存在：无法恢复 before-image，按冲突处理。
                    let reason = "row missing before undo".to_string();
                    if mode == UndoConflictMode::FailAll {
                        return Err(format!("FailAll abort: {table}/{pk_key} {reason}"));
                    }
                    report.conflicts_skipped += 1;
                    conflicts.push(ConflictRecord {
                        table: table.clone(),
                        pk_key: pk_key.clone(),
                        reason,
                    });
                }
                Some(cur) => {
                    if row_hash(&cur) == *after_row_hash {
                        undo_writes.push(PlannedWrite::Update {
                            table: table.clone(),
                            pk_key: pk_key.clone(),
                            row: before_row.clone(),
                        });
                        report.restored += 1;
                    } else {
                        let reason = "row changed after migration".to_string();
                        if mode == UndoConflictMode::FailAll {
                            return Err(format!("FailAll abort: {table}/{pk_key} {reason}"));
                        }
                        report.conflicts_skipped += 1;
                        conflicts.push(ConflictRecord {
                            table: table.clone(),
                            pk_key: pk_key.clone(),
                            reason,
                        });
                    }
                }
            },
        }
    }

    // 单事务原子提交：失败则台账保持 committed，可重试。
    store.apply_batch(&undo_writes).map_err(|e| {
        format!("undo transaction rolled back: {e}")
    })?;

    journal.state = STATE_UNDONE.to_string();
    save_journal(journal_path, &journal)?;

    report.undone = true;
    report.already_undone = false;
    report.conflicts = conflicts;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::hash::{pk_key, row_hash};
    use super::super::schema::spec_for;
    use super::super::store::InMemoryStore;
    use serde_json::Value;
    use std::fs;

    fn row(table: &str, pk_vals: &[Value], extra: Vec<(&str, Value)>) -> BTreeMap<String, Value> {
        let spec = spec_for(table).expect("spec");
        let mut row: BTreeMap<String, Value> = BTreeMap::new();
        for (col, val) in spec.primary_key.iter().zip(pk_vals.iter()) {
            row.insert((*col).to_string(), val.clone());
        }
        for (k, v) in extra {
            row.insert(k.to_string(), v.clone());
        }
        row
    }

    fn pk_of(table: &str, row: &BTreeMap<String, Value>) -> String {
        pk_key(spec_for(table).unwrap().primary_key, row)
    }

    fn journal_path(tag: &str) -> String {
        let dir = std::env::temp_dir().join(format!("w6-g-journal-{}-{}-{}", std::process::id(), tag, std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join("journal.json").to_string_lossy().to_string()
    }

    #[test]
    fn journal_persists_roundtrip() {
        let path = journal_path("roundtrip");
        let row = row("providers", &["p1".into(), "claude".into()], vec![("name", "P".into())]);
        let journal = MigrationBatchJournal {
            batch_id: "b1".to_string(),
            source_fingerprint: "fp".to_string(),
            started_ms: 10,
            finished_ms: 20,
            state: STATE_COMMITTED.to_string(),
            entries: vec![JournalEntry::Inserted {
                table: "providers".to_string(),
                pk_key: pk_of("providers", &row),
                row_hash_after: row_hash(&row),
            }],
            table_stats: BTreeMap::new(),
        };
        save_journal(&path, &journal).unwrap();
        let loaded = load_journal(&path).unwrap();
        assert_eq!(loaded, journal);
    }

    #[test]
    fn undo_inserted_deletes_untouched_row() {
        let mut store = InMemoryStore::new();
        let r = row("settings", &["k1".into()], vec![("value", "v1".into())]);
        let pk = pk_of("settings", &r);
        store.apply_batch(&[PlannedWrite::Insert { table: "settings".into(), pk_key: pk.clone(), row: r.clone() }]).unwrap();
        let journal = MigrationBatchJournal {
            batch_id: "u1".into(),
            source_fingerprint: "fp".into(),
            started_ms: 1,
            finished_ms: 2,
            state: STATE_COMMITTED.into(),
            entries: vec![JournalEntry::Inserted { table: "settings".into(), pk_key: pk.clone(), row_hash_after: row_hash(&r) }],
            table_stats: BTreeMap::new(),
        };
        let path = journal_path("undo-insert");
        save_journal(&path, &journal).unwrap();
        let report = undo_batch(&mut store, &path, "u1", UndoConflictMode::SkipChanged).unwrap();
        assert_eq!(report.deleted, 1);
        assert_eq!(report.restored, 0);
        assert!(store.get("settings", &pk).unwrap().is_none());
        assert_eq!(load_journal(&path).unwrap().state, STATE_UNDONE);
    }

    #[test]
    fn undo_updated_restores_before_image() {
        let mut store = InMemoryStore::new();
        let before = row("settings", &["k1".into()], vec![("value", "old".into())]);
        let after = row("settings", &["k1".into()], vec![("value", "new".into())]);
        let pk = pk_of("settings", &before);
        store.apply_batch(&[PlannedWrite::Insert { table: "settings".into(), pk_key: pk.clone(), row: before.clone() }]).unwrap();
        store.apply_batch(&[PlannedWrite::Update { table: "settings".into(), pk_key: pk.clone(), row: after.clone() }]).unwrap();
        let journal = MigrationBatchJournal {
            batch_id: "u2".into(),
            source_fingerprint: "fp".into(),
            started_ms: 1,
            finished_ms: 2,
            state: STATE_COMMITTED.into(),
            entries: vec![JournalEntry::Updated { table: "settings".into(), pk_key: pk.clone(), before_row: before.clone(), after_row_hash: row_hash(&after) }],
            table_stats: BTreeMap::new(),
        };
        let path = journal_path("undo-update");
        save_journal(&path, &journal).unwrap();
        let report = undo_batch(&mut store, &path, "u2", UndoConflictMode::SkipChanged).unwrap();
        assert_eq!(report.restored, 1);
        assert_eq!(store.get("settings", &pk).unwrap().unwrap(), before);
    }

    #[test]
    fn skip_changed_protects_user_modified_row() {
        let mut store = InMemoryStore::new();
        let after = row("settings", &["k1".into()], vec![("value", "new".into())]);
        let pk = pk_of("settings", &after);
        store.apply_batch(&[PlannedWrite::Insert { table: "settings".into(), pk_key: pk.clone(), row: after.clone() }]).unwrap();
        // 用户事后改过
        let user = row("settings", &["k1".into()], vec![("value", "user".into())]);
        store.apply_batch(&[PlannedWrite::Update { table: "settings".into(), pk_key: pk.clone(), row: user.clone() }]).unwrap();
        let journal = MigrationBatchJournal {
            batch_id: "u3".into(),
            source_fingerprint: "fp".into(),
            started_ms: 1,
            finished_ms: 2,
            state: STATE_COMMITTED.into(),
            entries: vec![JournalEntry::Inserted { table: "settings".into(), pk_key: pk.clone(), row_hash_after: row_hash(&after) }],
            table_stats: BTreeMap::new(),
        };
        let path = journal_path("undo-skip");
        save_journal(&path, &journal).unwrap();
        let report = undo_batch(&mut store, &path, "u3", UndoConflictMode::SkipChanged).unwrap();
        assert_eq!(report.conflicts_skipped, 1);
        assert_eq!(report.deleted, 0);
        assert_eq!(store.get("settings", &pk).unwrap().unwrap(), user);
        assert_eq!(load_journal(&path).unwrap().state, STATE_UNDONE);
    }

    #[test]
    fn failall_aborts_on_conflict() {
        let mut store = InMemoryStore::new();
        let after = row("settings", &["k1".into()], vec![("value", "new".into())]);
        let pk = pk_of("settings", &after);
        store.apply_batch(&[PlannedWrite::Insert { table: "settings".into(), pk_key: pk.clone(), row: after.clone() }]).unwrap();
        let user = row("settings", &["k1".into()], vec![("value", "user".into())]);
        store.apply_batch(&[PlannedWrite::Update { table: "settings".into(), pk_key: pk.clone(), row: user.clone() }]).unwrap();
        let journal = MigrationBatchJournal {
            batch_id: "u4".into(),
            source_fingerprint: "fp".into(),
            started_ms: 1,
            finished_ms: 2,
            state: STATE_COMMITTED.into(),
            entries: vec![JournalEntry::Inserted { table: "settings".into(), pk_key: pk.clone(), row_hash_after: row_hash(&after) }],
            table_stats: BTreeMap::new(),
        };
        let path = journal_path("undo-failall");
        save_journal(&path, &journal).unwrap();
        let res = undo_batch(&mut store, &path, "u4", UndoConflictMode::FailAll);
        assert!(res.is_err());
        assert_eq!(store.get("settings", &pk).unwrap().unwrap(), user);
        assert_eq!(load_journal(&path).unwrap().state, STATE_COMMITTED);
    }

    #[test]
    fn undo_is_idempotent_when_already_undone() {
        let mut store = InMemoryStore::new();
        let path = journal_path("undo-idem");
        let journal = MigrationBatchJournal {
            batch_id: "u5".into(),
            source_fingerprint: "fp".into(),
            started_ms: 1,
            finished_ms: 2,
            state: STATE_UNDONE.into(),
            entries: vec![],
            table_stats: BTreeMap::new(),
        };
        save_journal(&path, &journal).unwrap();
        let report = undo_batch(&mut store, &path, "u5", UndoConflictMode::SkipChanged).unwrap();
        assert!(report.already_undone);
        assert!(!report.undone);
        assert_eq!(report.deleted, 0);
        assert_eq!(report.restored, 0);
    }

    #[test]
    fn batch_id_mismatch_is_rejected() {
        let mut store = InMemoryStore::new();
        let path = journal_path("undo-mismatch");
        let journal = MigrationBatchJournal {
            batch_id: "real".into(),
            source_fingerprint: "fp".into(),
            started_ms: 1,
            finished_ms: 2,
            state: STATE_COMMITTED.into(),
            entries: vec![],
            table_stats: BTreeMap::new(),
        };
        save_journal(&path, &journal).unwrap();
        assert!(undo_batch(&mut store, &path, "other", UndoConflictMode::SkipChanged).is_err());
    }

    #[test]
    fn undo_transaction_failure_keeps_state_and_committed() {
        let mut store = InMemoryStore::new();
        let r = row("settings", &["k1".into()], vec![("value", "v1".into())]);
        let pk = pk_of("settings", &r);
        store.apply_batch(&[PlannedWrite::Insert { table: "settings".into(), pk_key: pk.clone(), row: r.clone() }]).unwrap();
        let snapshot = store.dump();
        let journal = MigrationBatchJournal {
            batch_id: "u6".into(),
            source_fingerprint: "fp".into(),
            started_ms: 1,
            finished_ms: 2,
            state: STATE_COMMITTED.into(),
            entries: vec![JournalEntry::Inserted { table: "settings".into(), pk_key: pk.clone(), row_hash_after: row_hash(&r) }],
            table_stats: BTreeMap::new(),
        };
        let path = journal_path("undo-txfail");
        save_journal(&path, &journal).unwrap();
        store.fail_at_write_index = Some(0);
        let res = undo_batch(&mut store, &path, "u6", UndoConflictMode::SkipChanged);
        assert!(res.is_err());
        assert_eq!(store.dump(), snapshot);
        assert_eq!(load_journal(&path).unwrap().state, STATE_COMMITTED);
    }

    #[test]
    fn undo_combined_leaves_only_original_snapshot() {
        let mut store = InMemoryStore::new();
        let orig = vec![
            row("settings", &["o1".into()], vec![("value", "a".into())]),
            row("settings", &["o2".into()], vec![("value", "b".into())]),
            row("settings", &["o3".into()], vec![("value", "c".into())]),
        ];
        for o in &orig {
            let pk = pk_of("settings", o);
            store.apply_batch(&[PlannedWrite::Insert { table: "settings".into(), pk_key: pk, row: o.clone() }]).unwrap();
        }
        let orig_snapshot = store.dump();

        let mut entries = Vec::new();
        // 迁移新增 5 条
        for i in 0..5 {
            let ins = row("settings", &[format!("n{i}").into()], vec![("value", format!("n{i}").into())]);
            let pk = pk_of("settings", &ins);
            store.apply_batch(&[PlannedWrite::Insert { table: "settings".into(), pk_key: pk.clone(), row: ins.clone() }]).unwrap();
            entries.push(JournalEntry::Inserted { table: "settings".into(), pk_key: pk, row_hash_after: row_hash(&ins) });
        }
        // 迁移更新 1 条
        let before = orig[0].clone();
        let after = row("settings", &["o1".into()], vec![("value", "changed".into())]);
        let pk = pk_of("settings", &before);
        store.apply_batch(&[PlannedWrite::Update { table: "settings".into(), pk_key: pk.clone(), row: after.clone() }]).unwrap();
        entries.insert(0, JournalEntry::Updated { table: "settings".into(), pk_key: pk, before_row: before, after_row_hash: row_hash(&after) });

        let journal = MigrationBatchJournal {
            batch_id: "u7".into(),
            source_fingerprint: "fp".into(),
            started_ms: 1,
            finished_ms: 2,
            state: STATE_COMMITTED.into(),
            entries,
            table_stats: BTreeMap::new(),
        };
        let path = journal_path("undo-combined");
        save_journal(&path, &journal).unwrap();
        let report = undo_batch(&mut store, &path, "u7", UndoConflictMode::SkipChanged).unwrap();
        assert_eq!(report.deleted, 5);
        assert_eq!(report.restored, 1);
        assert_eq!(store.dump(), orig_snapshot);
    }

    #[test]
    fn already_gone_inserted_row_counted() {
        let mut store = InMemoryStore::new();
        let r = row("settings", &["k1".into()], vec![("value", "v1".into())]);
        let pk = pk_of("settings", &r);
        // 目标库本来就没有该行（已被外部删除）
        let journal = MigrationBatchJournal {
            batch_id: "u8".into(),
            source_fingerprint: "fp".into(),
            started_ms: 1,
            finished_ms: 2,
            state: STATE_COMMITTED.into(),
            entries: vec![JournalEntry::Inserted { table: "settings".into(), pk_key: pk, row_hash_after: row_hash(&r) }],
            table_stats: BTreeMap::new(),
        };
        let path = journal_path("undo-gone");
        save_journal(&path, &journal).unwrap();
        let report = undo_batch(&mut store, &path, "u8", UndoConflictMode::SkipChanged).unwrap();
        assert_eq!(report.already_gone, 1);
        assert_eq!(report.deleted, 0);
    }
}
