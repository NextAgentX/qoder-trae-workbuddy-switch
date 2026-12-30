//! 链路追踪有界环形存储与查询（Rust 等价上游 Magpie `internal/gateway/trace.go`
//! 的 `/v1/magpie/trace` 路由追踪记录模型）。
//!
//! 上游对齐（只读固定 SHA `1161d7fa`）：
//! - 记录字段对齐上游 `Route`：`time / agent / session / model / provider /
//!   route / status / error / ms / done`；`after` 游标按记录 id 续翻；
//! - 隐私：会话 id 等身份字段落库前做 HMAC 键控哈希占位（不复刻明文），
//!   与上游 `masking` / `ForReport` 脱敏口径一致；
//! - 容量上限：环形缓冲满则淘汰最旧记录；查询支持 trace_id / 时间窗 /
//!   route / 状态码 / 错误过滤，游标分页。
//!
//! 边界诚实声明：本模块为内存有界存储，未接 SQLite 持久化，也未在 gateway
//! 挂载 HTTP 端点。

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::VecDeque;

type HmacSha256 = Hmac<Sha256>;

/// 一条路由追踪记录（字段名对齐上游 `Route` JSON）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TraceRecord {
    pub id: i64,
    pub trace_id: String,
    pub time_ms: i64,
    pub agent: String,
    /// 会话 id（落库前已脱敏为键控哈希占位）。
    pub session: String,
    pub model: String,
    pub provider: String,
    /// 路由 / 分组定位（上游 group ref / provider 定位）。
    pub route: String,
    pub status: Option<i32>,
    pub error: String,
    pub ms: i64,
    pub done: bool,
}

/// 查询过滤条件（`None` 表示不过滤）。
#[derive(Debug, Clone, Default)]
pub struct TraceQuery {
    pub trace_id: Option<String>,
    pub route: Option<String>,
    pub status: Option<i32>,
    /// 只看带错误的记录。
    pub error_only: bool,
    pub from_ms: Option<i64>,
    pub to_ms: Option<i64>,
    /// 每页条数；`0` 按默认上限处理。
    pub limit: usize,
    /// 游标：返回 id 严格小于该值的记录（上游 `after` 语义）。
    pub cursor: Option<u64>,
}

/// 一页追踪记录。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TracePage {
    pub records: Vec<TraceRecord>,
    pub next_cursor: Option<u64>,
    pub total_matched: usize,
}

fn hex16(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 键控哈希占位标签：`h:<hex 12>`；空值保留空串。
pub fn hash_tag(kind: &str, value: &str, key: &[u8]) -> String {
    if value.is_empty() {
        return String::new();
    }
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC 支持任意长度密钥");
    mac.update(kind.as_bytes());
    mac.update(b"\0");
    mac.update(value.as_bytes());
    let digest = mac.finalize().into_bytes();
    let hex = hex16(&digest);
    format!("h:{}", &hex[..12])
}

/// 有界环形追踪存储。
pub struct TraceStore {
    capacity: usize,
    records: VecDeque<TraceRecord>,
    next_id: i64,
    redact_key: Vec<u8>,
}

impl TraceStore {
    pub fn new(capacity: usize, redact_key: &[u8]) -> Self {
        Self {
            capacity: capacity.max(1),
            records: VecDeque::with_capacity(capacity.max(1)),
            next_id: 1,
            redact_key: redact_key.to_vec(),
        }
    }

    /// 插入一条记录；会话 id 落库前脱敏；超容量淘汰最旧记录。
    pub fn insert(&mut self, mut record: TraceRecord) -> i64 {
        record.id = self.next_id;
        self.next_id += 1;
        record.session = hash_tag("session", &record.session, &self.redact_key);
        if self.records.len() >= self.capacity {
            self.records.pop_front();
        }
        let id = record.id;
        self.records.push_back(record);
        id
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn clear(&mut self) {
        self.records.clear();
    }

    /// 按条件查询；结果按 id 倒序（最新在前），游标分页。
    pub fn query(&self, q: &TraceQuery) -> TracePage {
        let limit = if q.limit == 0 { 50 } else { q.limit };
        let mut matched: Vec<&TraceRecord> = self
            .records
            .iter()
            .filter(|r| self.matches(r, q))
            .collect();
        // 倒序：最新在前。
        matched.sort_by(|a, b| b.id.cmp(&a.id));

        let total_matched = matched.len();
        if let Some(cursor) = q.cursor {
            matched.retain(|r| (r.id as u64) < cursor);
        }
        let page: Vec<TraceRecord> = matched
            .iter()
            .take(limit)
            .copied()
            .cloned()
            .collect();
        let next_cursor = page.last().map(|last| last.id as u64);
        let has_more = page.len() < matched.len();
        TracePage {
            records: page,
            next_cursor: if has_more { next_cursor } else { None },
            total_matched,
        }
    }

    fn matches(&self, r: &TraceRecord, q: &TraceQuery) -> bool {
        if let Some(trace_id) = &q.trace_id {
            if r.trace_id != *trace_id {
                return false;
            }
        }
        if let Some(route) = &q.route {
            if r.route != *route {
                return false;
            }
        }
        if let Some(status) = q.status {
            if r.status != Some(status) {
                return false;
            }
        }
        if q.error_only && r.error.is_empty() {
            return false;
        }
        if let Some(from) = q.from_ms {
            if r.time_ms < from {
                return false;
            }
        }
        if let Some(to) = q.to_ms {
            if r.time_ms > to {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id_seq: i64, trace_id: &str, route: &str, status: Option<i32>, error: &str, time_ms: i64, session: &str) -> TraceRecord {
        TraceRecord {
            id: id_seq,
            trace_id: trace_id.to_string(),
            time_ms,
            agent: "codex".to_string(),
            session: session.to_string(),
            model: "gpt-5".to_string(),
            provider: "openai".to_string(),
            route: route.to_string(),
            status,
            error: error.to_string(),
            ms: 120,
            done: true,
        }
    }

    fn store() -> TraceStore {
        TraceStore::new(10, b"test-key")
    }

    #[test]
    fn insert_and_query_by_trace_id() {
        let mut s = store();
        s.insert(record(0, "tr-1", "/v1/chat/completions", Some(200), "", 1000, "sess-a"));
        s.insert(record(0, "tr-2", "/v1/responses", Some(500), "boom", 1001, "sess-b"));
        let page = s.query(&TraceQuery {
            trace_id: Some("tr-1".to_string()),
            ..Default::default()
        });
        assert_eq!(page.total_matched, 1);
        assert_eq!(page.records[0].trace_id, "tr-1");
    }

    #[test]
    fn filter_by_route() {
        let mut s = store();
        s.insert(record(0, "a", "/v1/chat/completions", Some(200), "", 1, "s1"));
        s.insert(record(0, "b", "/v1/responses", Some(200), "", 2, "s2"));
        let page = s.query(&TraceQuery {
            route: Some("/v1/responses".to_string()),
            ..Default::default()
        });
        assert_eq!(page.total_matched, 1);
        assert_eq!(page.records[0].trace_id, "b");
    }

    #[test]
    fn filter_by_status() {
        let mut s = store();
        s.insert(record(0, "a", "r", Some(200), "", 1, "s1"));
        s.insert(record(0, "b", "r", Some(429), "rate limited", 2, "s2"));
        let page = s.query(&TraceQuery {
            status: Some(429),
            ..Default::default()
        });
        assert_eq!(page.total_matched, 1);
        assert_eq!(page.records[0].trace_id, "b");
    }

    #[test]
    fn error_only_filters_ok_out() {
        let mut s = store();
        s.insert(record(0, "a", "r", Some(200), "", 1, "s1"));
        s.insert(record(0, "b", "r", Some(500), "boom", 2, "s2"));
        let page = s.query(&TraceQuery {
            error_only: true,
            ..Default::default()
        });
        assert_eq!(page.total_matched, 1);
        assert_eq!(page.records[0].trace_id, "b");
    }

    #[test]
    fn time_window_filter() {
        let mut s = store();
        s.insert(record(0, "a", "r", Some(200), "", 1000, "s1"));
        s.insert(record(0, "b", "r", Some(200), "", 2000, "s2"));
        s.insert(record(0, "c", "r", Some(200), "", 3000, "s3"));
        let page = s.query(&TraceQuery {
            from_ms: Some(1500),
            to_ms: Some(2500),
            ..Default::default()
        });
        assert_eq!(page.total_matched, 1);
        assert_eq!(page.records[0].trace_id, "b");
    }

    #[test]
    fn ring_buffer_evicts_oldest_at_capacity() {
        let mut s = TraceStore::new(3, b"k");
        for i in 0..5 {
            s.insert(record(0, &format!("tr-{i}"), "r", Some(200), "", i, "s"));
        }
        assert_eq!(s.len(), 3);
        let page = s.query(&TraceQuery::default());
        let ids: Vec<String> = page.records.iter().map(|r| r.trace_id.clone()).collect();
        assert_eq!(ids, vec!["tr-4", "tr-3", "tr-2"]);
    }

    #[test]
    fn cursor_pagination_is_stable() {
        let mut s = store();
        for i in 0..5 {
            s.insert(record(0, &format!("tr-{i}"), "r", Some(200), "", i, "s"));
        }
        let first = s.query(&TraceQuery {
            limit: 2,
            ..Default::default()
        });
        assert_eq!(first.records.len(), 2);
        assert!(first.next_cursor.is_some());
        let second = s.query(&TraceQuery {
            limit: 2,
            cursor: first.next_cursor,
            ..Default::default()
        });
        assert_eq!(second.records.len(), 2);
        // 两页不重叠
        let first_ids: Vec<i64> = first.records.iter().map(|r| r.id).collect();
        let second_ids: Vec<i64> = second.records.iter().map(|r| r.id).collect();
        assert!(first_ids.iter().all(|a| !second_ids.contains(a)));
        let third = s.query(&TraceQuery {
            limit: 2,
            cursor: second.next_cursor,
            ..Default::default()
        });
        assert_eq!(third.records.len(), 1);
        assert!(third.next_cursor.is_none());
    }

    #[test]
    fn next_cursor_none_at_end() {
        let mut s = store();
        s.insert(record(0, "a", "r", Some(200), "", 1, "s1"));
        let page = s.query(&TraceQuery {
            limit: 10,
            ..Default::default()
        });
        assert!(page.next_cursor.is_none());
    }

    #[test]
    fn session_is_redacted_at_insert() {
        let mut s = store();
        let id = s.insert(record(0, "a", "r", Some(200), "", 1, "plain-session-1"));
        let page = s.query(&TraceQuery {
            trace_id: Some("a".to_string()),
            ..Default::default()
        });
        let rec = page.records.into_iter().find(|r| r.id == id).unwrap();
        assert!(rec.session.starts_with("h:"));
        assert_ne!(rec.session, "plain-session-1");
    }

    #[test]
    fn redaction_tag_is_stable_and_nonempty() {
        let a = hash_tag("session", "sess-1", b"k");
        let b = hash_tag("session", "sess-1", b"k");
        let c = hash_tag("session", "sess-2", b"k");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(!a.is_empty());
        assert_eq!(hash_tag("session", "", b"k"), "");
    }

    #[test]
    fn empty_store_query_returns_empty_page() {
        let s = store();
        let page = s.query(&TraceQuery::default());
        assert!(page.records.is_empty());
        assert_eq!(page.total_matched, 0);
        assert!(page.next_cursor.is_none());
    }

    #[test]
    fn results_are_latest_first() {
        let mut s = store();
        s.insert(record(0, "old", "r", Some(200), "", 1, "s1"));
        s.insert(record(0, "new", "r", Some(200), "", 2, "s2"));
        let page = s.query(&TraceQuery::default());
        assert_eq!(page.records[0].trace_id, "new");
        assert_eq!(page.records[1].trace_id, "old");
    }

    #[test]
    fn clear_resets_store() {
        let mut s = store();
        s.insert(record(0, "a", "r", Some(200), "", 1, "s1"));
        s.clear();
        assert!(s.is_empty());
        assert!(s.query(&TraceQuery::default()).records.is_empty());
    }

    #[test]
    fn combined_filters_intersect() {
        let mut s = store();
        s.insert(record(0, "a", "r1", Some(200), "", 1, "s1"));
        s.insert(record(0, "b", "r1", Some(500), "boom", 2, "s2"));
        s.insert(record(0, "c", "r2", Some(500), "boom", 3, "s3"));
        let page = s.query(&TraceQuery {
            route: Some("r1".to_string()),
            error_only: true,
            ..Default::default()
        });
        assert_eq!(page.total_matched, 1);
        assert_eq!(page.records[0].trace_id, "b");
    }
}
