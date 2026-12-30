//! JSONL 持久化：原子写、损坏 fail-closed、进程内互斥防丢更新。
//!
//! ## 上游锚点（Magpie 固定快照 `1161d7fa`，只读）
//!
//! - 上游为「一记忆一 Markdown 文件 + meta.json + journal 事务日志」
//!   （`internal/memory/store.go:18,61,727-817`）；本移植按任务书收敛为**单文件 JSONL**，
//!   语义对齐：一次写多个记录先落临时文件再 rename（原子替换），损坏文件不静默清空。
//! - 损坏未知原则：读不出的库视为未知，绝不覆盖写坏数据（`internal/memory/memory.go:11-13`）。
//! - 去重规则：同 scope 同规范化正文不再新增，合并来源/标签（`internal/memory/memory.go:500-543`）。

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::model::{MemoryError, MemoryRecord, MAX_SOURCES, ORIGIN_USER};

/// JSONL 记忆存储（进程内互斥；跨进程协作锁由宿主接线时再叠加）。
pub struct MemoryStore {
    path: PathBuf,
    records: Mutex<Vec<MemoryRecord>>,
}

impl MemoryStore {
    /// 打开存储；文件不存在视为空库。损坏时备份原文件并返回类型化错误（fail-closed）。
    pub fn open(path: impl AsRef<Path>) -> Result<Self, MemoryError> {
        let path = path.as_ref().to_path_buf();
        let records = Self::load(&path)?;
        Ok(Self {
            path,
            records: Mutex::new(records),
        })
    }

    /// 存储文件路径。
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 读出全部记录的快照（克隆）。
    pub fn records(&self) -> Result<Vec<MemoryRecord>, MemoryError> {
        let guard = self.records.lock().map_err(|e| MemoryError::Io(e.to_string()))?;
        Ok(guard.clone())
    }

    /// 按 ID 读取。
    pub fn get(&self, id: &str) -> Result<Option<MemoryRecord>, MemoryError> {
        let guard = self.records.lock().map_err(|e| MemoryError::Io(e.to_string()))?;
        Ok(guard.iter().find(|m| m.id == id).cloned())
    }

    /// 记录数。
    pub fn len(&self) -> Result<usize, MemoryError> {
        let guard = self.records.lock().map_err(|e| MemoryError::Io(e.to_string()))?;
        Ok(guard.len())
    }

    /// 是否空库。
    pub fn is_empty(&self) -> Result<bool, MemoryError> {
        Ok(self.len()? == 0)
    }

    /// 新增或更新：同 ID 替换；同 scope 同规范化正文则合并来源/标签（不重复建档）。
    /// 返回（记录, 是否新建）。
    pub fn upsert(&self, mut record: MemoryRecord) -> Result<(MemoryRecord, bool), MemoryError> {
        record.validate()?;
        record.recompute_hash();
        let mut guard = self.records.lock().map_err(|e| MemoryError::Io(e.to_string()))?;

        // 同 ID 替换
        if let Some(existing) = guard.iter_mut().find(|m| m.id == record.id) {
            *existing = record.clone();
            self.save_locked(&guard)?;
            return Ok((record, false));
        }

        // 同 scope 同正文：合并（上游 Save 去重，`memory.go:500-543`）。
        let normed = record.normalized_text();
        let merged_record = match guard
            .iter_mut()
            .find(|m| m.scope == record.scope && m.normalized_text() == normed)
        {
            Some(existing) => {
                merge_into(existing, &record);
                Some(existing.clone())
            }
            None => None,
        };
        if let Some(merged) = merged_record {
            self.save_locked(&guard)?;
            return Ok((merged, false));
        }

        guard.push(record.clone());
        self.save_locked(&guard)?;
        Ok((record, true))
    }

    /// 删除指定 ID，返回删除条数。
    pub fn remove(&self, ids: &[String]) -> Result<usize, MemoryError> {
        let mut guard = self.records.lock().map_err(|e| MemoryError::Io(e.to_string()))?;
        let before = guard.len();
        guard.retain(|m| !ids.contains(&m.id));
        let removed = before - guard.len();
        if removed > 0 {
            self.save_locked(&guard)?;
        }
        Ok(removed)
    }

    /// 批量导入：跳过已存在 ID 或同 scope 同正文的记录（上游 `newOnes`，`import.go:134-163`）。
    /// 返回实际新增条数。
    pub fn import_records(&self, incoming: &[MemoryRecord]) -> Result<usize, MemoryError> {
        let mut guard = self.records.lock().map_err(|e| MemoryError::Io(e.to_string()))?;
        let mut added = 0;
        for candidate in incoming {
            candidate.validate()?;
            let exists = guard.iter().any(|m| {
                m.id == candidate.id
                    || (m.scope == candidate.scope
                        && m.normalized_text() == candidate.normalized_text())
            });
            if exists {
                continue;
            }
            let c = candidate.clone();
            let c = c.finalize()?;
            guard.push(c);
            added += 1;
        }
        if added > 0 {
            self.save_locked(&guard)?;
        }
        Ok(added)
    }

    // ── 内部：加载 ──

    fn load(path: &Path) -> Result<Vec<MemoryRecord>, MemoryError> {
        let bytes = match fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(MemoryError::Io(e.to_string())),
        };
        if bytes.is_empty() {
            return Ok(Vec::new());
        }
        let text = String::from_utf8(bytes)
            .map_err(|e| MemoryError::Corrupt {
                path: path.display().to_string(),
                detail: format!("非 UTF-8：{e}"),
            })?;

        let mut records = Vec::new();
        for (row, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let rec: MemoryRecord = serde_json::from_str(line).map_err(|e| {
                Self::backup_corrupt(path, &text);
                MemoryError::Corrupt {
                    path: path.display().to_string(),
                    detail: format!("第 {} 行 JSON 解析失败：{e}", row + 1),
                }
            })?;
            let rec = rec.finalize().map_err(|e| {
                Self::backup_corrupt(path, &text);
                MemoryError::Corrupt {
                    path: path.display().to_string(),
                    detail: format!("第 {} 行校验失败：{e}", row + 1),
                }
            })?;
            records.push(rec);
        }
        Ok(records)
    }

    /// 损坏原文件旁证备份（不删除原件，fail-closed）。
    fn backup_corrupt(path: &Path, text: &str) {
        let stamp = chrono::Utc::now().timestamp_millis();
        let mut backup = path.as_os_str().to_owned();
        backup.push(format!(".corrupt-{stamp}"));
        let _ = fs::write(PathBuf::from(backup), text);
    }

    // ── 内部：原子写 ──

    fn save_locked(&self, records: &[MemoryRecord]) -> Result<(), MemoryError> {
        let mut body = String::new();
        for m in records {
            let line = serde_json::to_string(m)?;
            body.push_str(&line);
            body.push('\n');
        }
        write_atomic(&self.path, body.as_bytes())
    }
}

/// 临时文件 + fsync + rename 原子替换；Unix 临时文件 0600。
fn write_atomic(path: &Path, content: &[u8]) -> Result<(), MemoryError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let stamp = chrono::Utc::now().timestamp_millis();
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".tmp-{stamp}"));
    let tmp_path = PathBuf::from(tmp);

    {
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp_path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
        }
        file.write_all(content)?;
        file.sync_all()?;
    }

    fs::rename(&tmp_path, path)?;

    // best-effort 父目录 fsync（Windows 无标准库接口，依赖 NTFS 元数据语义）。
    if let Some(parent) = path.parent() {
        if let Ok(dir) = File::open(parent) {
            let _ = dir.sync_all();
        }
    }
    Ok(())
}

/// 合并到既有记录：标签并集、来源追加（上限 [`MAX_SOURCES`]）；fixed 记录的 kind/why 不被覆盖。
fn merge_into(existing: &mut MemoryRecord, incoming: &MemoryRecord) {
    let mut tags: std::collections::HashSet<String> = existing
        .tags
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .cloned()
        .collect();
    if let Some(it) = &incoming.tags {
        for t in it {
            tags.insert(t.clone());
        }
    }
    let mut tags: Vec<String> = tags.into_iter().collect();
    tags.sort();
    existing.tags = Some(tags);

    let mut sources: Vec<super::model::SourceRecord> = existing
        .sources
        .clone()
        .unwrap_or_default();
    if let Some(ss) = &incoming.sources {
        sources.extend(ss.iter().cloned());
    }
    sources.truncate(MAX_SOURCES);
    existing.sources = Some(sources);

    if !existing.is_fixed() {
        existing.kind = incoming.kind.clone();
        if incoming.why.is_some() {
            existing.why = incoming.why.clone();
        }
    }
    existing.updated = incoming.updated;
    if existing.origin.as_deref() != Some(ORIGIN_USER) && incoming.origin.is_some() {
        existing.origin = incoming.origin.clone();
    }
}
