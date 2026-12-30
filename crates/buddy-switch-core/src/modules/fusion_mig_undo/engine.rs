//! 迁移引擎：逐表统计、insert/update/unchanged 区分、台账生成、dry-run 预览。

use super::hash::{pk_key, row_hash};
use super::journal::{JournalEntry, MigrationBatchJournal};
use super::redact::{extract_provider_secrets, normalized_reference_view};
use super::schema::spec_for;
use super::stats::{MigrationReport, RedactedError, TableMigrationStat};
use super::store::{MigrationStore, PlannedWrite};
use serde_json::Value;
use std::collections::BTreeMap;

/// 源/目标表集合：表名 → 行列表。
pub type TableRows = BTreeMap<String, Vec<BTreeMap<String, Value>>>;

/// 迁移执行结果。
pub struct MigrationOutcome {
    pub report: MigrationReport,
    pub journal: MigrationBatchJournal,
    pub writes: Vec<PlannedWrite>,
    /// 从 provider 行抽离的明文秘密（仅测试断言用，不进报告/落库 JSON）。
    pub extracted_secrets: Vec<String>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 执行（或预览）整批迁移。
///
/// `target` 泛型化到 [`MigrationStore`]：同一个编排函数既可在 [`InMemoryStore`] 上跑，
/// 也可直接在真实落盘的 [`SqliteMigrationStore`](super::sqlite_store::SqliteMigrationStore)
/// 上执行并把数据写进 SQLite。
///
/// `dry_run == true`：在目标快照上模拟得出统计，真实存储 0 写入、不写台账；
/// `dry_run == false`：整批写入目标存储并生成 committed 台账。
pub fn run_migration<S: MigrationStore + ?Sized>(
    source: &TableRows,
    target: &mut S,
    dry_run: bool,
    batch_id: &str,
    source_fingerprint: &str,
) -> Result<MigrationOutcome, String> {
    let mut tables: BTreeMap<String, TableMigrationStat> = BTreeMap::new();
    let mut writes: Vec<PlannedWrite> = Vec::new();
    let mut entries: Vec<JournalEntry> = Vec::new();
    let mut errors: Vec<RedactedError> = Vec::new();
    let mut extracted_secrets: Vec<String> = Vec::new();
    let mut secret_sink = super::redact::MockEncryptedSecretStore::new();

    for (table, rows) in source {
        let spec = match spec_for(table) {
            Some(s) => s,
            None => {
                for row in rows {
                    errors.push(RedactedError {
                        table: table.clone(),
                        pk_key: pk_key(&[], row),
                        message: format!("unknown table '{table}'"),
                    });
                }
                let stat = tables.entry(table.clone()).or_default();
                for _ in rows {
                    stat.record_error();
                }
                continue;
            }
        };

        let stat = tables.entry(table.clone()).or_default();
        for row in rows.clone() {
            // provider 行：抽离秘密到 SecretSink，目标行只留引用 URI。
            let row = if table == "providers" {
                match extract_provider_secrets(row.clone(), &mut secret_sink) {
                    Ok((r, plain)) => {
                        extracted_secrets.extend(plain);
                        r
                    }
                    Err(e) => {
                        stat.record_error();
                        errors.push(RedactedError {
                            table: table.clone(),
                            pk_key: pk_key(spec.primary_key, &row),
                            message: e,
                        });
                        continue;
                    }
                }
            } else {
                row
            };

            let pk = pk_key(spec.primary_key, &row);
            match target.get(table, &pk)? {
                None => {
                    writes.push(PlannedWrite::Insert {
                        table: table.clone(),
                        pk_key: pk.clone(),
                        row: row.clone(),
                    });
                    if !dry_run {
                        entries.push(JournalEntry::Inserted {
                            table: table.clone(),
                            pk_key: pk.clone(),
                            row_hash_after: row_hash(&row),
                        });
                    }
                    stat.record_inserted();
                }
                Some(existing) => {
                    let existing_view = if table == "providers" {
                        normalized_reference_view(&existing)
                    } else {
                        existing.clone()
                    };
                    if row_hash(&existing_view) == row_hash(&row) {
                        stat.record_unchanged();
                    } else {
                        writes.push(PlannedWrite::Update {
                            table: table.clone(),
                            pk_key: pk.clone(),
                            row: row.clone(),
                        });
                        if !dry_run {
                            entries.push(JournalEntry::Updated {
                                table: table.clone(),
                                pk_key: pk.clone(),
                                before_row: existing,
                                after_row_hash: row_hash(&row),
                            });
                        }
                        stat.record_updated();
                    }
                }
            }
        }
    }

    if !dry_run {
        target.apply_batch(&writes)?;
    }

    let mut report = MigrationReport {
        batch_id: batch_id.to_string(),
        dry_run,
        tables: tables.clone(),
        total_inserted: 0,
        total_updated: 0,
        total_unchanged: 0,
        aborted: false,
        errors,
    };
    report.reconcile_totals();

    let journal = MigrationBatchJournal {
        batch_id: batch_id.to_string(),
        source_fingerprint: source_fingerprint.to_string(),
        started_ms: now_ms(),
        finished_ms: now_ms(),
        state: if dry_run { "preview" } else { "committed" }.to_string(),
        entries,
        table_stats: tables,
    };

    Ok(MigrationOutcome {
        report,
        journal,
        writes,
        extracted_secrets,
    })
}

/// 解析 `{ "tables": { "<table>": [ row, ... ] } }` JSON 为 `TableRows`。
pub fn parse_tables_json(input: &str) -> Result<TableRows, String> {
    let v: Value = serde_json::from_str(input).map_err(|e| e.to_string())?;
    let root = v
        .as_object()
        .ok_or_else(|| "expected an object root".to_string())?;
    let tables_obj = root
        .get("tables")
        .and_then(|t| t.as_object())
        .ok_or_else(|| "expected 'tables' object".to_string())?;
    let mut out: TableRows = BTreeMap::new();
    for (table, rows) in tables_obj {
        let rows_arr = rows
            .as_array()
            .ok_or_else(|| format!("table '{table}' rows must be an array"))?;
        let mut list = Vec::with_capacity(rows_arr.len());
        for row in rows_arr {
            let map = row
                .as_object()
                .ok_or_else(|| "each row must be an object".to_string())?
                .clone();
            list.push(map.into_iter().collect());
        }
        out.insert(table.clone(), list);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::hash::pk_key;
    use super::super::schema::{spec_for, MIGRATED_TABLE_COUNT};
    use super::super::store::InMemoryStore;

    fn provider_row(id: &str, name: &str, settings: &str) -> BTreeMap<String, Value> {
        let mut row = BTreeMap::new();
        row.insert("id".to_string(), Value::String(id.to_string()));
        row.insert("app_type".to_string(), Value::String("claude".to_string()));
        row.insert("name".to_string(), Value::String(name.to_string()));
        row.insert("settings_config".to_string(), Value::String(settings.to_string()));
        row
    }

    #[test]
    fn inserts_updates_unchanged_distinguished() {
        let mut target = InMemoryStore::new();
        let existing = provider_row("p1", "old", r#"{"apiKey":"sk-old"}"#);
        target.seed("providers", vec![(pk_key(spec_for("providers").unwrap().primary_key, &existing), existing)]);

        let source = serde_json::to_string(&serde_json::json!({
            "tables": {
                "providers": [
                    {"id":"p1","app_type":"claude","name":"old","settings_config":"{\"apiKey\":\"sk-old\"}"},
                    {"id":"p2","app_type":"claude","name":"new","settings_config":"{\"apiKey\":\"sk-new\"}"},
                    {"id":"p1","app_type":"claude","name":"changed","settings_config":"{\"apiKey\":\"sk-old\"}"}
                ]
            }
        }))
        .unwrap();
        let source = parse_tables_json(&source).unwrap();
        let outcome = run_migration(&source, &mut target, false, "b1", "fp").unwrap();
        assert_eq!(outcome.report.total_inserted, 1);
        assert_eq!(outcome.report.total_updated, 1);
        assert_eq!(outcome.report.total_unchanged, 1);
        assert!(outcome.report.is_consistent());
        assert_eq!(outcome.journal.entries.len(), 2);
    }

    #[test]
    fn dry_run_writes_nothing() {
        let mut target = InMemoryStore::new();
        let existing = provider_row("p1", "old", r#"{"apiKey":"sk-old"}"#);
        target.seed("providers", vec![(pk_key(spec_for("providers").unwrap().primary_key, &existing), existing)]);
        let snapshot = target.dump();

        let source = serde_json::to_string(&serde_json::json!({
            "tables": {"providers": [
                {"id":"p2","app_type":"claude","name":"new","settings_config":"{\"apiKey\":\"sk-new\"}"},
                {"id":"p3","app_type":"claude","name":"x","settings_config":"{\"apiKey\":\"sk-x\"}"}
            ]}
        }))
        .unwrap();
        let source = parse_tables_json(&source).unwrap();
        let outcome = run_migration(&source, &mut target, true, "b2", "fp").unwrap();
        assert_eq!(outcome.report.total_inserted, 2);
        assert_eq!(target.dump(), snapshot);
        assert_eq!(outcome.journal.entries.len(), 0);
    }

    #[test]
    fn table_count_matches_schema_spec() {
        assert_eq!(MIGRATED_TABLE_COUNT, 17);
    }

    #[test]
    fn unknown_table_recorded_as_error() {
        let mut target = InMemoryStore::new();
        let source = serde_json::to_string(&serde_json::json!({
            "tables": {
                "nonexistent_table": [{"id":"x"}]
            }
        }))
        .unwrap();
        let source = parse_tables_json(&source).unwrap();
        let outcome = run_migration(&source, &mut target, false, "b3", "fp").unwrap();
        assert_eq!(outcome.report.errors.len(), 1);
        assert_eq!(outcome.report.tables["nonexistent_table"].error, 1);
        assert_eq!(target.total_rows(), 0);
    }

    #[test]
    fn second_full_run_is_all_unchanged() {
        let mut target = InMemoryStore::new();
        let source_json = serde_json::to_string(&serde_json::json!({
            "tables": {
                "settings": [{"key":"theme","value":"dark"}, {"key":"locale","value":"zh"}]
            }
        }))
        .unwrap();
        let source = parse_tables_json(&source_json).unwrap();
        run_migration(&source, &mut target, false, "b4", "fp").unwrap();
        let again = run_migration(&source, &mut target, false, "b4", "fp").unwrap();
        assert_eq!(again.report.total_inserted, 0);
        assert_eq!(again.report.total_updated, 0);
        assert_eq!(again.report.total_unchanged, 2);
        assert!(again.report.is_consistent());
    }

    #[test]
    fn target_dump_contains_no_provider_secret() {
        let mut target = InMemoryStore::new();
        let source = serde_json::to_string(&serde_json::json!({
            "tables": {
                "providers": [{
                    "id":"p1","app_type":"claude","name":"P",
                    "settings_config":"{\"apiKey\":\"sk-secret-ABCDEF1234567890\",\"refreshToken\":\"rt-real-ABCDEF1234567890\"}"
                }]
            }
        }))
        .unwrap();
        let source = parse_tables_json(&source).unwrap();
        let outcome = run_migration(&source, &mut target, false, "b5", "fp").unwrap();
        let dumped = serde_json::to_string(&target.dump()).unwrap();
        assert!(!dumped.contains("sk-secret-ABCDEF1234567890"));
        assert!(!dumped.contains("rt-real-ABCDEF1234567890"));
        assert!(dumped.contains("encrypted://mock-secret/"));
        assert_eq!(outcome.extracted_secrets.len(), 2);
    }

    #[test]
    fn report_totals_reconcile() {
        let mut target = InMemoryStore::new();
        let source = serde_json::to_string(&serde_json::json!({
            "tables": {
                "settings": [{"key":"a","value":"1"}, {"key":"b","value":"2"}],
                "skill_repos": [{"owner":"o","name":"n","branch":"main"}]
            }
        }))
        .unwrap();
        let source = parse_tables_json(&source).unwrap();
        let outcome = run_migration(&source, &mut target, false, "b6", "fp").unwrap();
        assert!(outcome.report.is_consistent());
        assert_eq!(outcome.report.total_inserted, 3);
    }
}
