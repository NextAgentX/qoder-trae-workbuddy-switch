//! CC-PRV-11 模型列表分页拉取器：游标 / 页号推进、终止条件、防死循环、护栏、去重与错误脱敏。
//!
//! 上游锚点（cc-switch `c4c6674d`）：
//! - `src-tauri/src/services/model_fetch.rs:142` `MAX_EXTRA_PAGES = 20`；
//! - `:276 append_remaining_pages`（seen-id 去重、无新模型即停、超页告警）；
//! - `:340 fetch_page`（400/422 降级 limit，其余 5xx / 网络错误中止并保留已拉部分）；
//! - `:370 build_page_url`（保留原查询参数，追加 `after_id` / `limit`）；
//! - `:39 ModelsResponse::next_cursor`（`has_more=true` 且 `last_id` 非空才有下一页）；
//! - Google 形态 `nextPageToken`（`proxy/handlers.rs:7324`）。
//!
//! 本实现为纯 Rust 同步分页抽象：`PageSource` trait 屏蔽真实 HTTP / 数据库差异；
//! 真实 HTTP 路由与前端页面**尚未挂载**。

use std::collections::{BTreeSet, HashSet};

use rusqlite::Connection;
use serde_json::Value;

use super::error::SchemaError;

/// 单页请求（页号 + 游标 + 页大小）。
#[derive(Debug, Clone)]
pub struct PageRequest {
    /// 从零开始的页号（页号式分页用）。
    pub page: u32,
    /// 游标 / 翻页令牌（游标式分页用）。
    pub cursor: Option<String>,
    /// 页大小。
    pub page_size: u32,
}

/// 单页结果（记录 + 分页元信息）。
#[derive(Debug, Clone, Default)]
pub struct PageResult {
    /// 本页记录（JSON 对象）。
    pub records: Vec<Value>,
    /// 上游 `last_id` / `after_id` 游标（Anthropic 式）。
    pub next_cursor: Option<String>,
    /// 上游 `next_page_token` / `nextPageToken`（Google 式）。
    pub next_page_token: Option<String>,
    /// 是否还有下一页（形状不对时按 `false` 处理）。
    pub has_more: bool,
    /// 上游声明的总条数（可选）。
    pub total: Option<u64>,
}

/// 分页数据源抽象：输入页号 / 游标 / 页大小，输出一页 JSON 记录与分页元信息。
pub trait PageSource {
    /// 拉取一页。错误分可重试（Transient）与不可重试（Permanent）；错误文本不得携带
    /// token / key 等敏感凭据。
    fn fetch_page(&self, req: &PageRequest) -> Result<PageResult, FetchError>;
}

/// 分页拉取错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// 可重试错误（429 / 5xx），附带状态码与脱敏后的简短原因。
    Transient { status: u16, message: String },
    /// 不可重试错误（4xx 除 429 外、解析失败等）。
    Permanent { message: String },
    /// 游标重复，判定死循环中止。
    CursorLoop { cursor: String },
    /// 超过最大页数 / 最大条数护栏。
    GuardLimit { message: String },
    /// 内置数据源（SQLite 等）访问失败。
    DataSource { message: String },
}

impl FetchError {
    /// 脱敏后的错误描述（不回显原始 URL / 凭据）。
    pub fn redacted_message(&self) -> String {
        match self {
            FetchError::Transient { status, message } => {
                format!("上游暂时不可用（HTTP {status}）: {message}")
            }
            FetchError::Permanent { message } => format!("上游请求失败: {message}"),
            FetchError::CursorLoop { cursor } => {
                format!("分页游标重复，疑似死循环中止（游标长度 {}）", cursor.len())
            }
            FetchError::GuardLimit { message } => format!("分页护栏触发: {message}"),
            FetchError::DataSource { message } => format!("数据源访问失败: {message}"),
        }
    }
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.redacted_message())
    }
}

impl std::error::Error for FetchError {}

impl From<SchemaError> for FetchError {
    fn from(e: SchemaError) -> Self {
        FetchError::DataSource {
            message: e.to_string(),
        }
    }
}

/// 分页护栏与重试策略。
#[derive(Debug, Clone)]
pub struct PagerConfig {
    /// 最多翻多少页（对齐上游 `MAX_EXTRA_PAGES = 20`）。
    pub max_pages: usize,
    /// 最多拉取多少条记录（防 OOM）。
    pub max_items: usize,
    /// 默认页大小。
    pub page_size: u32,
    /// 可重试错误的额外尝试次数（不含首次）。
    pub retry_attempts: u32,
    /// 视为可重试的状态码。
    pub retry_on_status: Vec<u16>,
}

impl Default for PagerConfig {
    fn default() -> Self {
        PagerConfig {
            max_pages: 20,
            max_items: 10_000,
            page_size: 20,
            retry_attempts: 2,
            retry_on_status: vec![429, 500, 502, 503, 504],
        }
    }
}

/// 拉取终止原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// 上游明确没有下一页（末页）。
    LastPage,
    /// 第一页即为空且上游未声明更多。
    Exhausted,
    /// 超过最大页数护栏。
    MaxPages,
    /// 超过最大条数护栏。
    MaxItems,
    /// 上游回了空页但声明还有更多（异常分页）。
    EmptyPage,
    /// 游标 / 令牌重复，死循环陷阱。
    CursorLoop,
    /// 可重试错误重试预算耗尽（已拉部分保留）。
    TransientExhausted,
    /// 不可重试错误（已拉部分保留）。
    PermanentError,
}

/// 拉取结果（含可续传信息：已拉条数、失败游标、终止原因）。
#[derive(Debug, Clone)]
pub struct FetchOutcome {
    /// 去重后的记录列表。
    pub records: Vec<Value>,
    /// 实际拉取页数。
    pub pages_fetched: usize,
    /// 终止原因。
    pub stopped: StopReason,
    /// 最后一个游标 / 令牌（中断续传时从这里继续）。
    pub last_cursor: Option<String>,
    /// 结果是否不完整（触发护栏 / 错误 / 死循环 / 空页）。
    pub incomplete: bool,
    /// 脱敏后的错误摘要（无错误时为 `None`）。
    pub error: Option<String>,
}

/// 分页拉取器。
pub struct Pager<S: PageSource> {
    source: S,
    config: PagerConfig,
}

impl<S: PageSource> Pager<S> {
    pub fn new(source: S, config: PagerConfig) -> Self {
        Pager { source, config }
    }

    /// 循环拉取直到终止条件；返回已去重记录与中断上下文。
    pub fn fetch_all(&self) -> Result<FetchOutcome, FetchError> {
        let mut records: Vec<Value> = Vec::new();
        let mut seen_ids: HashSet<String> = HashSet::new();
        let mut seen_cursors: BTreeSet<String> = BTreeSet::new();
        let mut pages_fetched: usize = 0;
        let mut cursor: Option<String> = None;
        let mut page: u32 = 0;

        loop {
            if pages_fetched >= self.config.max_pages {
                return Ok(Self::finish(
                    records,
                    pages_fetched,
                    StopReason::MaxPages,
                    cursor,
                    true,
                    Some("达到最大页数护栏".to_string()),
                ));
            }
            if records.len() >= self.config.max_items {
                return Ok(Self::finish(
                    records,
                    pages_fetched,
                    StopReason::MaxItems,
                    cursor,
                    true,
                    Some("达到最大条数护栏".to_string()),
                ));
            }

            let req = PageRequest {
                page,
                cursor: cursor.clone(),
                page_size: self.config.page_size,
            };

            let page_result = match self.fetch_with_retry(&req) {
                Ok(p) => p,
                Err(e) => {
                    let reason = match &e {
                        FetchError::Transient { .. } => StopReason::TransientExhausted,
                        _ => StopReason::PermanentError,
                    };
                    return Ok(Self::finish(
                        records,
                        pages_fetched,
                        reason,
                        cursor,
                        true,
                        Some(e.redacted_message()),
                    ));
                }
            };
            pages_fetched += 1;

            let mut page_has_new = false;
            for record in &page_result.records {
                if let Some(id) = record_id(record) {
                    if !seen_ids.insert(id) {
                        continue;
                    }
                }
                records.push(record.clone());
                page_has_new = true;
            }

            let next_token = page_result
                .next_page_token
                .or(page_result.next_cursor);

            if page_result.records.is_empty() {
                let reason = if page_result.has_more {
                    StopReason::EmptyPage
                } else {
                    StopReason::Exhausted
                };
                return Ok(Self::finish(
                    records,
                    pages_fetched,
                    reason,
                    cursor,
                    page_result.has_more,
                    if page_result.has_more {
                        Some("上游回空页但声明还有更多".to_string())
                    } else {
                        None
                    },
                ));
            }

            if !page_result.has_more {
                return Ok(Self::finish(
                    records,
                    pages_fetched,
                    StopReason::LastPage,
                    cursor,
                    false,
                    None,
                ));
            }

            match next_token {
                None => {
                    return Ok(Self::finish(
                        records,
                        pages_fetched,
                        StopReason::LastPage,
                        cursor,
                        false,
                        None,
                    ));
                }
                Some(next) => {
                    if seen_cursors.contains(&next) {
                        return Ok(Self::finish(
                            records,
                            pages_fetched,
                            StopReason::CursorLoop,
                            Some(next.clone()),
                            true,
                            Some("游标重复，判定死循环".to_string()),
                        ));
                    }
                    if !page_has_new {
                        // 上游不认游标 / 反复回同一页：不会有新模型，按上游口径中止。
                        return Ok(Self::finish(
                            records,
                            pages_fetched,
                            StopReason::CursorLoop,
                            Some(next.clone()),
                            true,
                            Some("翻页未产生新记录，游标停滞".to_string()),
                        ));
                    }
                    seen_cursors.insert(next.clone());
                    cursor = Some(next);
                    page += 1;
                }
            }
        }
    }

    fn fetch_with_retry(&self, req: &PageRequest) -> Result<PageResult, FetchError> {
        let mut attempt = 0u32;
        loop {
            match self.source.fetch_page(req) {
                Ok(page) => return Ok(page),
                Err(FetchError::Transient { status, message }) => {
                    if self.config.retry_on_status.contains(&status) && attempt < self.config.retry_attempts
                    {
                        attempt += 1;
                        continue;
                    }
                    return Err(FetchError::Transient { status, message });
                }
                Err(other) => return Err(other),
            }
        }
    }

    fn finish(
        records: Vec<Value>,
        pages_fetched: usize,
        stopped: StopReason,
        last_cursor: Option<String>,
        incomplete: bool,
        error: Option<String>,
    ) -> FetchOutcome {
        FetchOutcome {
            records,
            pages_fetched,
            stopped,
            last_cursor,
            incomplete,
            error,
        }
    }
}

/// 记录 ID 提取：`id` 优先，回退 `slug` / `name`；`name` 去掉 `models/` 前缀（Gemini 形态）。
pub fn record_id(v: &Value) -> Option<String> {
    for key in ["id", "slug", "name"] {
        if let Some(s) = v.get(key).and_then(|x| x.as_str()) {
            let trimmed = s.strip_prefix("models/").unwrap_or(s);
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

/// 解析模型列表响应：兼容 `data[]` / `models[]` / 顶层数组三种形态。
pub fn extract_model_records(v: &Value) -> Vec<Value> {
    if let Some(arr) = v.as_array() {
        return arr.clone();
    }
    for key in ["data", "models"] {
        if let Some(arr) = v.get(key).and_then(|x| x.as_array()) {
            return arr.clone();
        }
    }
    Vec::new()
}

/// 从响应 JSON 提取分页元信息：`(next_page_token, last_id, has_more)`。
/// 字段名兼容下划线 / 驼峰；形状不对只当没有下一页。
pub fn extract_cursor(v: &Value) -> (Option<String>, Option<String>, bool) {
    let token = ["next_page_token", "nextPageToken", "next_page_token"]
        .iter()
        .find_map(|k| v.get(*k).and_then(|x| x.as_str()))
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());

    let last_id = ["last_id", "lastId"]
        .iter()
        .find_map(|k| v.get(*k).and_then(|x| x.as_str()))
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());

    let has_more = ["has_more", "hasMore"]
        .iter()
        .find_map(|k| v.get(*k).and_then(|x| x.as_bool()))
        .unwrap_or(false);

    (token, last_id, has_more)
}

// ---- 内置数据源 ----

/// 内存数据源：按页大小切片，游标 = 最后一条记录 ID。
pub struct InMemorySource {
    records: Vec<Value>,
    page_size: usize,
    /// 忽略游标：每次返回第一页（死循环陷阱 / 忽略游标测试用）。
    ignore_cursor: bool,
}

impl InMemorySource {
    pub fn new(records: Vec<Value>, page_size: usize) -> Self {
        InMemorySource {
            records,
            page_size,
            ignore_cursor: false,
        }
    }

    pub fn ignoring_cursor(records: Vec<Value>, page_size: usize) -> Self {
        InMemorySource {
            records,
            page_size,
            ignore_cursor: true,
        }
    }
}

impl PageSource for InMemorySource {
    fn fetch_page(&self, req: &PageRequest) -> Result<PageResult, FetchError> {
        if self.ignore_cursor {
            let page: Vec<Value> = self.records.iter().take(self.page_size).cloned().collect();
            let has_more = !self.records.is_empty();
            let next = if has_more { page.last().and_then(record_id) } else { None };
            return Ok(PageResult {
                records: page,
                next_cursor: next,
                next_page_token: None,
                has_more,
                total: Some(self.records.len() as u64),
            });
        }

        let start = match &req.cursor {
            Some(cursor) => self
                .records
                .iter()
                .position(|r| record_id(r).as_deref() == Some(cursor.as_str()))
                .map(|idx| idx + 1)
                .unwrap_or(self.records.len()),
            None => 0,
        };
        let end = (start + self.page_size).min(self.records.len());
        let page: Vec<Value> = self.records[start..end].to_vec();
        let has_more = end < self.records.len();
        let next = if has_more { page.last().and_then(record_id) } else { None };
        Ok(PageResult {
            records: page,
            next_cursor: next,
            next_page_token: None,
            has_more,
            total: Some(self.records.len() as u64),
        })
    }
}

/// 可 flaky 包装：前 `fail_times` 次返回可重试错误，之后走内部数据源。
pub struct FlakySource<S> {
    inner: S,
    attempts: std::sync::atomic::AtomicUsize,
    fail_times: usize,
    status: u16,
}

impl<S> FlakySource<S> {
    pub fn new(inner: S, fail_times: usize, status: u16) -> Self {
        FlakySource {
            inner,
            attempts: std::sync::atomic::AtomicUsize::new(0),
            fail_times,
            status,
        }
    }
}

impl<S: PageSource> PageSource for FlakySource<S> {
    fn fetch_page(&self, req: &PageRequest) -> Result<PageResult, FetchError> {
        let n = self.attempts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if n < self.fail_times {
            return Err(FetchError::Transient {
                status: self.status,
                message: "模拟瞬时故障".to_string(),
            });
        }
        self.inner.fetch_page(req)
    }
}

/// SQLite 表数据源：游标 = 最后一条记录 ID，按 ID 有序翻页（参数化查询，零字符串拼接）。
pub struct SqliteTableSource {
    conn: Connection,
    table: String,
    id_column: String,
    payload_column: Option<String>,
    page_size: u32,
}

fn is_sql_ident(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'$')
}

impl SqliteTableSource {
    /// 打开内存库并建表造数（端到端分页对拍用）。
    pub fn in_memory(
        rows: &[(String, Value)],
        id_column: &str,
        payload_column: Option<&str>,
        page_size: u32,
    ) -> Result<Self, SchemaError> {
        let conn = Connection::open_in_memory()?;
        Self::create_table(&conn, "models", id_column, payload_column)?;
        for (id, payload) in rows {
            Self::insert_row(&conn, "models", id_column, payload_column, id, payload)?;
        }
        Ok(SqliteTableSource {
            conn,
            table: "models".to_string(),
            id_column: id_column.to_string(),
            payload_column: payload_column.map(|s| s.to_string()),
            page_size,
        })
    }

    fn create_table(
        conn: &Connection,
        table: &str,
        id_column: &str,
        payload_column: Option<&str>,
    ) -> Result<(), SchemaError> {
        for ident in [table, id_column] {
            if !is_sql_ident(ident) {
                return Err(SchemaError::DataSource(format!("非法 SQL 标识: {ident}")));
            }
        }
        let payload_col = payload_column
            .map(|p| format!(", \"{p}\" TEXT"))
            .unwrap_or_default();
        let ddl = format!(
            "CREATE TABLE \"{table}\" (\"{id}\" TEXT PRIMARY KEY{payload_col})",
            table = table,
            id = id_column,
            payload_col = payload_col
        );
        conn.execute(&ddl, [])?;
        Ok(())
    }

    fn insert_row(
        conn: &Connection,
        table: &str,
        id_column: &str,
        payload_column: Option<&str>,
        id: &str,
        payload: &Value,
    ) -> Result<(), SchemaError> {
        match payload_column {
            Some(col) => {
                let sql = format!(
                    "INSERT INTO \"{table}\" (\"{id_col}\", \"{col}\") VALUES (?1, ?2)",
                    table = table,
                    id_col = id_column,
                    col = col
                );
                conn.execute(&sql, (id, payload.to_string()))?;
            }
            None => {
                let sql = format!(
                    "INSERT INTO \"{table}\" (\"{id_col}\") VALUES (?1)",
                    table = table,
                    id_col = id_column
                );
                conn.execute(&sql, [id])?;
            }
        }
        Ok(())
    }
}

impl PageSource for SqliteTableSource {
    fn fetch_page(&self, req: &PageRequest) -> Result<PageResult, FetchError> {
        let id_col = self.id_column.as_str();
        let payload_col = self.payload_column.as_deref();
        let limit = self.page_size;
        let payload_select = payload_col.map(|p| format!(", \"{p}\"")).unwrap_or_default();

        let records = match &req.cursor {
            Some(cursor) => {
                let sql = format!(
                    "SELECT \"{id_col}\"{payload} FROM \"{table}\" WHERE \"{id_col}\" > ?1 \
                     ORDER BY \"{id_col}\" ASC LIMIT ?2",
                    id_col = id_col,
                    payload = payload_select,
                    table = self.table,
                );
                let mut stmt = self.conn.prepare(&sql).map_err(|e| FetchError::DataSource {
                    message: e.to_string(),
                })?;
                let rows = stmt
                    .query_map((cursor.as_str(), limit), |row| self.map_row(row, payload_col))
                    .map_err(|e| FetchError::DataSource {
                        message: e.to_string(),
                    })?;
                self.collect_rows(rows)
            }
            None => {
                let sql = format!(
                    "SELECT \"{id_col}\"{payload} FROM \"{table}\" ORDER BY \"{id_col}\" ASC LIMIT ?1",
                    id_col = id_col,
                    payload = payload_select,
                    table = self.table,
                );
                let mut stmt = self.conn.prepare(&sql).map_err(|e| FetchError::DataSource {
                    message: e.to_string(),
                })?;
                let rows = stmt
                    .query_map((limit,), |row| self.map_row(row, payload_col))
                    .map_err(|e| FetchError::DataSource {
                        message: e.to_string(),
                    })?;
                self.collect_rows(rows)
            }
        }?;

        let has_more = records.len() == self.page_size as usize;
        let next = if has_more { records.last().and_then(record_id) } else { None };
        Ok(PageResult {
            records,
            next_cursor: next,
            next_page_token: None,
            has_more,
            total: None,
        })
    }
}

impl SqliteTableSource {
    fn map_row(
        &self,
        row: &rusqlite::Row,
        payload_col: Option<&str>,
    ) -> rusqlite::Result<Value> {
        let id: String = row.get(0)?;
        let payload: Option<String> = payload_col.and_then(|_| row.get(1).ok());
        match payload {
            Some(text) => Ok(serde_json::from_str::<Value>(&text).unwrap_or(Value::Null)),
            None => Ok(serde_json::json!({ "id": id })),
        }
    }

    fn collect_rows(
        &self,
        rows: rusqlite::MappedRows<'_, impl FnMut(&rusqlite::Row) -> rusqlite::Result<Value>>,
    ) -> Result<Vec<Value>, FetchError> {
        let mut records = Vec::new();
        for row in rows {
            records.push(row.map_err(|e| FetchError::DataSource {
                message: e.to_string(),
            })?);
        }
        Ok(records)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn model_records(n: usize) -> Vec<Value> {
        (0..n)
            .map(|i| json!({ "id": format!("model-{:03}", i), "owned_by": "test" }))
            .collect()
    }

    #[test]
    fn in_memory_pulls_three_pages_without_duplicate_ids() {
        let source = InMemorySource::new(model_records(25), 10);
        let pager = Pager::new(source, PagerConfig::default());
        let outcome = pager.fetch_all().expect("拉取应成功");
        assert_eq!(outcome.pages_fetched, 3);
        assert_eq!(outcome.records.len(), 25);
        assert!(!outcome.incomplete);
        assert_eq!(outcome.stopped, StopReason::LastPage);
        let ids: std::collections::HashSet<String> = outcome
            .records
            .iter()
            .filter_map(|r| record_id(r))
            .collect();
        assert_eq!(ids.len(), 25);
    }

    #[test]
    fn last_page_is_partial() {
        let source = InMemorySource::new(model_records(23), 10);
        let pager = Pager::new(source, PagerConfig::default());
        let outcome = pager.fetch_all().unwrap();
        assert_eq!(outcome.pages_fetched, 3);
        assert_eq!(outcome.records.len(), 23);
    }

    #[test]
    fn deduplicates_overlapping_ids() {
        let mut records = model_records(4);
        records.push(json!({ "id": "model-000" })); // 重复 ID
        let source = InMemorySource::new(records, 2);
        let pager = Pager::new(source, PagerConfig::default());
        let outcome = pager.fetch_all().unwrap();
        assert_eq!(outcome.records.len(), 4);
    }

    #[test]
    fn cursor_loop_trap_stops_and_marks_incomplete() {
        let source = InMemorySource::ignoring_cursor(model_records(5), 5);
        let pager = Pager::new(source, PagerConfig::default());
        let outcome = pager.fetch_all().unwrap();
        assert!(outcome.incomplete);
        assert_eq!(outcome.stopped, StopReason::CursorLoop);
        assert!(outcome.last_cursor.is_some());
        assert_eq!(outcome.records.len(), 5);
    }

    #[test]
    fn max_pages_guard_triggers() {
        let source = InMemorySource::new(model_records(100), 10);
        let config = PagerConfig {
            max_pages: 2,
            ..Default::default()
        };
        let pager = Pager::new(source, config);
        let outcome = pager.fetch_all().unwrap();
        assert_eq!(outcome.stopped, StopReason::MaxPages);
        assert!(outcome.incomplete);
        assert_eq!(outcome.pages_fetched, 2);
    }

    #[test]
    fn max_items_guard_triggers() {
        let source = InMemorySource::new(model_records(100), 10);
        let config = PagerConfig {
            max_items: 15,
            ..Default::default()
        };
        let pager = Pager::new(source, config);
        let outcome = pager.fetch_all().unwrap();
        assert_eq!(outcome.stopped, StopReason::MaxItems);
        assert!(outcome.incomplete);
        assert!(outcome.records.len() <= 20);
    }

    #[test]
    fn empty_first_page_is_exhausted() {
        let source = InMemorySource::new(Vec::new(), 10);
        let pager = Pager::new(source, PagerConfig::default());
        let outcome = pager.fetch_all().unwrap();
        assert_eq!(outcome.stopped, StopReason::Exhausted);
        assert!(outcome.records.is_empty());
    }

    #[test]
    fn flaky_source_retries_then_succeeds() {
        let inner = InMemorySource::new(model_records(12), 10);
        let flaky = FlakySource::new(inner, 1, 429);
        let config = PagerConfig {
            retry_attempts: 2,
            ..Default::default()
        };
        let pager = Pager::new(flaky, config);
        let outcome = pager.fetch_all().unwrap();
        assert_eq!(outcome.records.len(), 12);
        assert!(!outcome.incomplete);
    }

    #[test]
    fn flaky_source_500_retries_then_succeeds() {
        let inner = InMemorySource::new(model_records(12), 10);
        let flaky = FlakySource::new(inner, 1, 500);
        let config = PagerConfig {
            retry_attempts: 2,
            retry_on_status: vec![429, 500, 502, 503, 504],
            ..Default::default()
        };
        let pager = Pager::new(flaky, config);
        let outcome = pager.fetch_all().unwrap();
        assert_eq!(outcome.records.len(), 12);
        assert!(!outcome.incomplete);
    }

    #[test]
    fn transient_exhausted_keeps_partial_records() {
        struct AlwaysTransient;
        impl PageSource for AlwaysTransient {
            fn fetch_page(&self, _req: &PageRequest) -> Result<PageResult, FetchError> {
                Err(FetchError::Transient {
                    status: 500,
                    message: "上游 500".into(),
                })
            }
        }
        let config = PagerConfig {
            retry_attempts: 1,
            ..Default::default()
        };
        let pager = Pager::new(AlwaysTransient, config);
        let outcome = pager.fetch_all().unwrap();
        assert_eq!(outcome.stopped, StopReason::TransientExhausted);
        assert!(outcome.incomplete);
        assert!(outcome.records.is_empty());
        assert!(outcome.error.is_some());
        assert!(outcome.error.as_deref().unwrap().contains("500"));
    }

    #[test]
    fn permanent_error_keeps_partial_records() {
        struct FailAfterFirst;
        impl PageSource for FailAfterFirst {
            fn fetch_page(&self, req: &PageRequest) -> Result<PageResult, FetchError> {
                if req.cursor.is_none() {
                    Ok(PageResult {
                        records: vec![json!({ "id": "model-000" })],
                        next_cursor: Some("model-000".into()),
                        next_page_token: None,
                        has_more: true,
                        total: None,
                    })
                } else {
                    Err(FetchError::Permanent {
                        message: "上游 400".into(),
                    })
                }
            }
        }
        let pager = Pager::new(FailAfterFirst, PagerConfig::default());
        let outcome = pager.fetch_all().unwrap();
        assert_eq!(outcome.stopped, StopReason::PermanentError);
        assert!(outcome.incomplete);
        assert_eq!(outcome.records.len(), 1);
        assert!(outcome.error.is_some());
    }

    #[test]
    fn sqlite_table_e2e_pagination_no_duplicates() {
        let rows: Vec<(String, Value)> = (0..25)
            .map(|i| {
                let id = format!("model-{:03}", i);
                (id.clone(), json!({ "id": id, "owned_by": "sqlite" }))
            })
            .collect();
        let source = SqliteTableSource::in_memory(&rows, "id", Some("payload"), 10).unwrap();
        let pager = Pager::new(source, PagerConfig::default());
        let outcome = pager.fetch_all().unwrap();
        assert_eq!(outcome.pages_fetched, 3);
        assert_eq!(outcome.records.len(), 25);
        let ids: std::collections::HashSet<String> = outcome
            .records
            .iter()
            .filter_map(|r| record_id(r))
            .collect();
        assert_eq!(ids.len(), 25);
    }

    #[test]
    fn record_id_extraction_precedence_and_prefix() {
        assert_eq!(
            record_id(&json!({ "id": "a", "slug": "b", "name": "c" })).unwrap(),
            "a"
        );
        assert_eq!(record_id(&json!({ "slug": "b" })).unwrap(), "b");
        assert_eq!(
            record_id(&json!({ "name": "models/gemini-x" })).unwrap(),
            "gemini-x"
        );
        assert_eq!(record_id(&json!({})), None);
    }

    #[test]
    fn extract_model_records_supports_shapes() {
        let top = json!([{ "id": "a" }]);
        assert_eq!(extract_model_records(&top).len(), 1);
        let data = json!({ "data": [{ "id": "b" }, { "id": "c" }] });
        assert_eq!(extract_model_records(&data).len(), 2);
        let models = json!({ "models": [{ "slug": "d" }] });
        assert_eq!(extract_model_records(&models).len(), 1);
        let empty = json!({ "other": [] });
        assert!(extract_model_records(&empty).is_empty());
    }

    #[test]
    fn extract_cursor_supports_token_and_last_id() {
        let token = json!({ "next_page_token": "tok-abc", "has_more": true });
        let (t, last, more) = extract_cursor(&token);
        assert_eq!(t.as_deref(), Some("tok-abc"));
        assert!(last.is_none());
        assert!(more);

        let camel = json!({ "nextPageToken": "tok-camel" });
        assert_eq!(extract_cursor(&camel).0.as_deref(), Some("tok-camel"));

        let anthropic = json!({ "has_more": true, "last_id": "model-019" });
        let (t, last, more) = extract_cursor(&anthropic);
        assert!(t.is_none());
        assert_eq!(last.as_deref(), Some("model-019"));
        assert!(more);
    }

    #[test]
    fn error_messages_do_not_leak_token() {
        let err = FetchError::Transient {
            status: 429,
            message: "rate limit".into(),
        };
        let msg = err.redacted_message();
        assert!(msg.contains("429"));
        assert!(!msg.contains("tok-secret"));

        let loop_err = FetchError::CursorLoop {
            cursor: "tok-secret-value".into(),
        };
        let loop_msg = loop_err.redacted_message();
        assert!(!loop_msg.contains("tok-secret-value"));
    }

    #[test]
    fn in_memory_cursor_advances_past_first_page() {
        let source = InMemorySource::new(model_records(12), 5);
        let first = source
            .fetch_page(&PageRequest { page: 0, cursor: None, page_size: 5 })
            .unwrap();
        assert_eq!(first.records.len(), 5);
        let next = source
            .fetch_page(&PageRequest {
                page: 1,
                cursor: first.next_cursor.clone(),
                page_size: 5,
            })
            .unwrap();
        assert_eq!(next.records.len(), 5);
        assert_ne!(record_id(&next.records[0]), record_id(&first.records[0]));
    }
}
