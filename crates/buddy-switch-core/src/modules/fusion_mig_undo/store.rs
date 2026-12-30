//! 抽象存储层：`MigrationStore` trait + 克隆后原子提交的 `InMemoryStore`。
//!
//! 上游真实接线点：主仓合入后由调用方实现一个 `rusqlite` 适配器，把
//! `get` 映射为 `SELECT ... WHERE <pk>`，`apply_batch` 映射为单事务
//! `BEGIN ... COMMIT`（中途失败 `ROLLBACK`）。本模块在 vm 上只以内存事务模型
//! 验证语义，未连接真实 `.db` 文件（见 HANDOFF.md 诚实边界）。

use serde_json::Value;
use std::collections::BTreeMap;

/// 一批待写入操作（迁移正向写入 / Undo 逆向写入共用）。
#[derive(Debug, Clone, PartialEq)]
pub enum PlannedWrite {
    Insert {
        table: String,
        pk_key: String,
        row: BTreeMap<String, Value>,
    },
    Update {
        table: String,
        pk_key: String,
        row: BTreeMap<String, Value>,
    },
    Delete {
        table: String,
        pk_key: String,
    },
}

/// 迁移存储抽象。
pub trait MigrationStore {
    /// 读取指定表主键行；不存在返回 `Ok(None)`。
    fn get(&self, table: &str, pk_key: &str) -> Result<Option<BTreeMap<String, Value>>, String>;

    /// 原子提交整批写入：全部成功才生效；任一失败时存储状态与调用前完全一致。
    fn apply_batch(&mut self, writes: &[PlannedWrite]) -> Result<(), String>;
}

type Inner = BTreeMap<String, BTreeMap<String, BTreeMap<String, Value>>>;

/// 内存事务存储：先在克隆上应用整批，全部成功后才替换自身。
#[derive(Debug, Default, Clone)]
pub struct InMemoryStore {
    inner: Inner,
    /// 故障注入：在第 N 条写入处返回 Err，用于验证原子回滚。`None` 不注入。
    pub fail_at_write_index: Option<usize>,
}

impl InMemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// 直接按表种子数据（测试/预览用，绕过事务）。
    pub fn seed(&mut self, table: &str, rows: Vec<(String, BTreeMap<String, Value>)>) {
        let map = self.inner.entry(table.to_string()).or_default();
        for (pk, row) in rows {
            map.insert(pk, row);
        }
    }

    /// 某表全部行（副本）。
    pub fn rows_of(&self, table: &str) -> Vec<(String, BTreeMap<String, Value>)> {
        self.inner
            .get(table)
            .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default()
    }

    /// 全库 dump（表 → 主键 → 行），用于快照对比与报告序列化。
    pub fn dump(&self) -> Inner {
        self.inner.clone()
    }

    /// 全库行数。
    pub fn total_rows(&self) -> usize {
        self.inner.values().map(|m| m.len()).sum()
    }

    fn apply_one(candidate: &mut Inner, write: &PlannedWrite) {
        match write {
            PlannedWrite::Insert { table, pk_key, row }
            | PlannedWrite::Update { table, pk_key, row } => {
                candidate
                    .entry(table.clone())
                    .or_default()
                    .insert(pk_key.clone(), row.clone());
            }
            PlannedWrite::Delete { table, pk_key } => {
                if let Some(map) = candidate.get_mut(table) {
                    map.remove(pk_key);
                }
            }
        }
    }
}

impl MigrationStore for InMemoryStore {
    fn get(&self, table: &str, pk_key: &str) -> Result<Option<BTreeMap<String, Value>>, String> {
        Ok(self
            .inner
            .get(table)
            .and_then(|m| m.get(pk_key))
            .cloned())
    }

    fn apply_batch(&mut self, writes: &[PlannedWrite]) -> Result<(), String> {
        let mut candidate = self.inner.clone();
        for (index, write) in writes.iter().enumerate() {
            if self.fail_at_write_index == Some(index) {
                return Err(format!("injected failure at write index {index}"));
            }
            Self::apply_one(&mut candidate, write);
        }
        self.inner = candidate;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn row(v: &str) -> BTreeMap<String, Value> {
        let mut m = BTreeMap::new();
        m.insert("v".to_string(), Value::String(v.to_string()));
        m
    }

    #[test]
    fn batch_insert_update_delete_applies() {
        let mut s = InMemoryStore::new();
        s.apply_batch(&[
            PlannedWrite::Insert { table: "settings".into(), pk_key: r#"["k1"]"#.into(), row: row("a") },
            PlannedWrite::Insert { table: "settings".into(), pk_key: r#"["k2"]"#.into(), row: row("b") },
        ])
        .unwrap();
        assert_eq!(s.total_rows(), 2);
        s.apply_batch(&[
            PlannedWrite::Update { table: "settings".into(), pk_key: r#"["k1"]"#.into(), row: row("a2") },
            PlannedWrite::Delete { table: "settings".into(), pk_key: r#"["k2"]"#.into() },
        ])
        .unwrap();
        assert_eq!(s.get("settings", r#"["k1"]"#).unwrap().unwrap()["v"], Value::String("a2".into()));
        assert!(s.get("settings", r#"["k2"]"#).unwrap().is_none());
        assert_eq!(s.total_rows(), 1);
    }

    #[test]
    fn get_missing_returns_none() {
        let s = InMemoryStore::new();
        assert!(s.get("settings", r#"["x"]"#).unwrap().is_none());
    }

    #[test]
    fn injected_failure_rolls_back_entire_batch() {
        let mut s = InMemoryStore::new();
        s.apply_batch(&[
            PlannedWrite::Insert { table: "t".into(), pk_key: "1".into(), row: row("a") },
        ])
        .unwrap();
        let snapshot = s.dump();
        s.fail_at_write_index = Some(1);
        let res = s.apply_batch(&[
            PlannedWrite::Insert { table: "t".into(), pk_key: "2".into(), row: row("b") },
            PlannedWrite::Insert { table: "t".into(), pk_key: "3".into(), row: row("c") },
        ]);
        assert!(res.is_err());
        assert_eq!(s.dump(), snapshot);
        assert_eq!(s.total_rows(), 1);
    }

    #[test]
    fn failure_on_first_write_rolls_back() {
        let mut s = InMemoryStore::new();
        s.apply_batch(&[
            PlannedWrite::Insert { table: "t".into(), pk_key: "1".into(), row: row("a") },
        ])
        .unwrap();
    let snapshot = s.dump();
        s.fail_at_write_index = Some(0);
        assert!(s.apply_batch(&[
            PlannedWrite::Insert { table: "t".into(), pk_key: "2".into(), row: row("b") },
        ]).is_err());
        assert_eq!(s.dump(), snapshot);
    }

    #[test]
    fn seed_and_dump_roundtrip() {
        let mut s = InMemoryStore::new();
        s.seed("settings", vec![(r#"["k"]"#.into(), row("v"))]);
        assert_eq!(s.rows_of("settings").len(), 1);
        assert!(s.rows_of("missing").is_empty());
    }
}
