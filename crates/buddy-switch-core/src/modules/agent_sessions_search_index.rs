//! B2 会话全文索引（对照 cc-switch `session_manager/search.rs` + `search_revision.rs`）。
//!
//! ## 本仓约束与等价实现
//! - 不改 `Cargo.toml`、不引入新依赖；core 虽已启用 `rusqlite 0.32 (bundled)`，但为避免
//!   FTS5 建表 / 增量 revision 的额外复杂度，本轮采用 **`store_dir()/agent_sessions_search_index.json`
//!   持久化 + 内存 `Arc<Vec<IndexSource>>` 倒排扫描** 的等价实现：
//!   - 后台线程 [`start_sync`] 枚举 jsonl 类 provider 会话、解析消息、按文件 mtime/size 增量更新；
//!   - [`search_index`] 在索引就绪时优先走内存索引（命中 snippet 带 `messageIndex`），
//!     未就绪 / 无数据时由调用方回退到既有实时扫描（`search_content_with_home`）；
//!   - 搜索取消用全局 `requestId -> Arc<AtomicBool>` 注册表（对齐 cc-switch `cancel_search`）。
//!
//! ## 覆盖范围
//! - jsonl 类 provider（claude/codex/gemini/kimi/codebuddy/copilot/pi/omp/grokbuild/agy/dsh）
//!   按会话文件路径建键；SQLite 共享库 provider（opencode/zcode/mcode）通过只读 rusqlite
//!   扫描库内会话，按 `库路径#sessionId` 复合键建条目，指纹并入 `-wal/-shm`，按指纹增量。
//! - 索引消息文本做长度上限截断（[`MAX_INDEX_MSG_CHARS`]），避免超大会话撑爆 JSON。
//! - 与 cc-switch `search.rs` 的差异：本仓不建 FTS5 虚表，采用内存倒排扫描 + JSON 持久化，
//!   语义等价（子串/多 token AND、snippet 带 messageIndex、requestId 取消）。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{collect_jsonl_files, make_search_snippet, message_search_text, providers};

/// 单条消息入索引的最大字符数（超出截断，防止 JSON 索引膨胀）。
const MAX_INDEX_MSG_CHARS: usize = 12_000;
/// 单个会话入索引的最大消息条数。
const MAX_INDEX_MESSAGES_PER_SOURCE: usize = 3_000;

#[derive(Serialize, Deserialize, Clone, Default)]
struct IndexMessage {
    index: usize,
    text: String,
}

#[derive(Serialize, Deserialize, Clone)]
struct IndexSource {
    /// 索引去重键：jsonl 类 = source_path；SQLite 共享库 = `source_path#session_id`
    /// （多会话共库，不能只用库路径）。旧版 JSON 缺省该字段时回退 source_path。
    #[serde(default)]
    key: String,
    provider_id: String,
    session_id: String,
    title: String,
    source_path: String,
    mtime_ms: i64,
    len: u64,
    messages: Vec<IndexMessage>,
}

/// 计算索引条目键。jsonl 单文件单会话用路径；SQLite 多会话共库用 `库路径#sessionId`。
fn source_key(source_path: &str, session_id: &str, sqlite: bool) -> String {
    if sqlite && !session_id.is_empty() {
        format!("{source_path}#{session_id}")
    } else {
        source_path.to_string()
    }
}

/// 单文件指纹（mtime 毫秒 + 字节数）。
fn file_fingerprint(path: &Path) -> (i64, u64) {
    let metadata = fs::metadata(path).ok();
    let mtime_ms = metadata
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let len = metadata.map(|m| m.len()).unwrap_or(0);
    (mtime_ms, len)
}

/// SQLite 共享库指纹：主库 + `-wal` + `-shm` 的 mtime/size 合并，
/// 使 WAL 未 checkpoint 时的写入也能触发增量重建。
fn sqlite_fingerprint(db: &Path) -> (i64, u64) {
    let mut mtime_ms = 0i64;
    let mut len = 0u64;
    let mut consider = |p: PathBuf| {
        if let Ok(meta) = fs::metadata(&p) {
            if let Ok(mt) = meta.modified() {
                if let Ok(d) = mt.duration_since(UNIX_EPOCH) {
                    mtime_ms = mtime_ms.max(d.as_millis() as i64);
                }
            }
            len = len.saturating_add(meta.len());
        }
    };
    consider(db.to_path_buf());
    consider(PathBuf::from(format!("{}-wal", db.display())));
    consider(PathBuf::from(format!("{}-shm", db.display())));
    (mtime_ms, len)
}

#[derive(Serialize, Deserialize)]
struct IndexFile {
    version: u32,
    last_sync_at: Option<i64>,
    sources: Vec<IndexSource>,
}

// ── 紧凑二进制持久化格式（R2）──────────────────────────────────────────────
//
// 81.6 MB JSON 每次新进程首搜都要 serde 全量解析（含转义 / 逐 token 开销），冷加载
// 592–828 ms。改为长度前缀的二进制：magic + version + 逐字段长度前缀 + 原始 UTF-8
// 字节，加载时按字节切片构造 String，避免 JSON 转义与逐 token 解析。
//
// 布局（全部小端）：
// - magic: b"BIDX"（4）；version: u32；
// - last_sync_at: u8 tag（0=None / 1=Some）+ i64；
// - source_count: u32；
// - 每条 source：key / provider_id / session_id / title / source_path（u32 长度前缀
//   + UTF-8 字节），mtime_ms i64，len u64，message_count u32；
// - 每条 message：index u32，text（u32 长度前缀 + 字节）。

const INDEX_MAGIC: &[u8; 4] = b"BIDX";
const INDEX_BINARY_VERSION: u32 = 1;

fn put_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}
fn put_u64(buf: &mut Vec<u8>, v: u64) {
    buf.extend_from_slice(&v.to_le_bytes());
}
fn put_i64(buf: &mut Vec<u8>, v: i64) {
    buf.extend_from_slice(&v.to_le_bytes());
}
fn put_str(buf: &mut Vec<u8>, s: &str) {
    put_u32(buf, s.len() as u32);
    buf.extend_from_slice(s.as_bytes());
}

/// 二进制游标读取；越界 / 非 UTF-8 一律返回 `Err`，由上层按空索引降级。
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.pos.checked_add(n).map(|e| e <= self.data.len()) != Some(true) {
            return None;
        }
        let out = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Some(out)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn i64(&mut self) -> Option<i64> {
        Some(i64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn str(&mut self) -> Option<&'a str> {
        let len = self.u32()? as usize;
        let bytes = self.take(len)?;
        std::str::from_utf8(bytes).ok()
    }
}

/// 序列化为紧凑二进制字节。
fn encode_binary(file: &IndexFile) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(INDEX_MAGIC);
    put_u32(&mut buf, INDEX_BINARY_VERSION);
    match file.last_sync_at {
        Some(ts) => {
            buf.push(1);
            put_i64(&mut buf, ts);
        }
        None => buf.push(0),
    }
    put_u32(&mut buf, file.sources.len() as u32);
    for source in &file.sources {
        put_str(&mut buf, &source.key);
        put_str(&mut buf, &source.provider_id);
        put_str(&mut buf, &source.session_id);
        put_str(&mut buf, &source.title);
        put_str(&mut buf, &source.source_path);
        put_i64(&mut buf, source.mtime_ms);
        put_u64(&mut buf, source.len);
        put_u32(&mut buf, source.messages.len() as u32);
        for message in &source.messages {
            put_u32(&mut buf, message.index as u32);
            put_str(&mut buf, &message.text);
        }
    }
    buf
}

/// 从紧凑二进制反序列化；校验失败返回 `None`（上层按空索引降级 / 重建）。
fn decode_binary(data: &[u8]) -> Option<IndexFile> {
    let mut cur = Cursor::new(data);
    if cur.take(4)? != INDEX_MAGIC {
        return None;
    }
    let version = cur.u32()?;
    if version != INDEX_BINARY_VERSION {
        return None;
    }
    let tag = cur.take(1)?[0];
    let last_sync_at = match tag {
        1 => Some(cur.i64()?),
        0 => None,
        _ => return None,
    };
    let source_count = cur.u32()? as usize;
    let mut sources = Vec::with_capacity(source_count);
    for _ in 0..source_count {
        let key = cur.str()?.to_string();
        let provider_id = cur.str()?.to_string();
        let session_id = cur.str()?.to_string();
        let title = cur.str()?.to_string();
        let source_path = cur.str()?.to_string();
        let mtime_ms = cur.i64()?;
        let len = cur.u64()?;
        let message_count = cur.u32()? as usize;
        let mut messages = Vec::with_capacity(message_count);
        for _ in 0..message_count {
            let index = cur.u32()? as usize;
            let text = cur.str()?.to_string();
            messages.push(IndexMessage { index, text });
        }
        sources.push(IndexSource {
            key,
            provider_id,
            session_id,
            title,
            source_path,
            mtime_ms,
            len,
            messages,
        });
    }
    Some(IndexFile {
        version,
        last_sync_at,
        sources,
    })
}

/// 读取落盘索引：优先二进制；旧版 JSON（首字节 `{`）走 serde 兼容解析；损坏按空索引。
fn load_index_file(data: &[u8]) -> Option<IndexFile> {
    if data.first() == Some(&b'{') {
        let raw = std::str::from_utf8(data).ok()?;
        return serde_json::from_str::<IndexFile>(raw).ok();
    }
    decode_binary(data)
}

struct IndexState {
    /// None = 尚未从磁盘加载；Some(空 vec) = 已加载但无数据。
    data: Option<Arc<Vec<IndexSource>>>,
    last_sync_at: Option<i64>,
    started_at: Option<i64>,
    finished_at: Option<i64>,
    /// idle | syncing | done | error
    state: String,
    indexed: usize,
    total: usize,
    error: Option<String>,
    errors: Vec<String>,
}

static INDEX: LazyLock<Mutex<IndexState>> = LazyLock::new(|| {
    Mutex::new(IndexState {
        data: None,
        last_sync_at: None,
        started_at: None,
        finished_at: None,
        state: "idle".to_string(),
        indexed: 0,
        total: 0,
        error: None,
        errors: Vec::new(),
    })
});

/// 后台同步是否在跑（防止重复起线程）。
static SYNC_RUNNING: AtomicBool = AtomicBool::new(false);

/// 搜索取消令牌注册表：requestId -> 取消标志。
static SEARCH_CANCELS: LazyLock<Mutex<HashMap<String, Arc<AtomicBool>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn index_file() -> PathBuf {
    super::super::config::store_dir().join("agent_sessions_search_index.json")
}

/// 首次访问时从磁盘加载索引文件（失败 / 缺失视为空索引，不报错）。
/// 回填 `indexed / total / state`，使新进程从落盘索引恢复后状态与内存索引一致。
/// 单测下不读真实 home 的落盘索引，避免真机索引污染用例的兜底扫描路径。
fn ensure_loaded() {
    let mut st = INDEX.lock().unwrap();
    #[cfg(test)]
    {
        st.data = None;
        st.last_sync_at = None;
        st.state = "idle".to_string();
        st.indexed = 0;
        st.total = 0;
        st.error = None;
        st.errors.clear();
    }
    #[cfg(not(test))]
    {
        // 已从磁盘加载过：复用内存索引，避免每次状态/搜索调用都重新解析整份索引。
        if st.data.is_some() {
            return;
        }
        let loaded = fs::read(index_file())
            .ok()
            .and_then(|data| load_index_file(&data))
            .map(|file| {
                if file.last_sync_at.is_some() {
                    st.last_sync_at = file.last_sync_at;
                }
                file.sources
            })
            .unwrap_or_default();
        st.indexed = loaded.len();
        st.total = loaded.len();
        if st.last_sync_at.is_some() {
            st.state = "done".to_string();
        }
        st.data = Some(Arc::new(loaded));
    }
}

/// 索引状态响应（`agent_sessions_index_status` 与 sync 立即返回共用）。
pub(crate) fn status_value() -> Value {
    ensure_loaded();
    let st = INDEX.lock().unwrap();
    let index_ready = st.last_sync_at.is_some();
    json!({
        "state": st.state,
        "indexed": st.indexed,
        "total": st.total,
        "indexReady": index_ready,
        "lastSyncAt": st.last_sync_at,
        "startedAt": st.started_at,
        "finishedAt": st.finished_at,
        "error": st.error,
        "errors": st.errors,
    })
}

fn parse_provider_filter(payload: &Value) -> Option<Vec<String>> {
    payload
        .get("providerIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
}

/// `agent_sessions_sync_index`：立即返回当前状态；若空闲则起后台线程构建 / 更新索引。
pub(crate) fn start_sync(payload: &Value) -> Value {
    let filter = parse_provider_filter(payload);
    if SYNC_RUNNING.swap(true, Ordering::SeqCst) {
        // 已有同步在跑：直接回当前进度（state=syncing）。
        return status_value();
    }
    {
        let mut st = INDEX.lock().unwrap();
        st.state = "syncing".to_string();
        st.started_at = Some(now_ms());
        st.finished_at = None;
        st.error = None;
        st.errors.clear();
        st.indexed = 0;
        st.total = 0;
    }
    let home = super::home_dir();
    std::thread::spawn(move || {
        let outcome =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_sync(filter, &home)));
        SYNC_RUNNING.store(false, Ordering::SeqCst);
        match outcome {
            Ok(Ok(())) => {
                let mut st = INDEX.lock().unwrap();
                st.state = "done".to_string();
                st.finished_at = Some(now_ms());
                st.last_sync_at = Some(now_ms());
                st.error = None;
            }
            Ok(Err(err)) => {
                let mut st = INDEX.lock().unwrap();
                st.state = "error".to_string();
                st.finished_at = Some(now_ms());
                st.error = Some(err);
            }
            Err(_) => {
                let mut st = INDEX.lock().unwrap();
                st.state = "error".to_string();
                st.finished_at = Some(now_ms());
                st.error = Some("索引同步线程 panic".to_string());
            }
        }
    });
    status_value()
}

/// 一个待索引候选会话：jsonl 文件，或 SQLite 共享库内的单个会话。
struct IndexCandidate {
    provider_id: String,
    source_path: String,
    session_id: String,
    title: String,
    sqlite: bool,
}

/// 把会话消息投影为索引消息行（截断 + 空文本过滤 + 条数上限）。
fn index_messages(messages: &[Value]) -> Vec<IndexMessage> {
    let mut rows = Vec::new();
    for (mi, message) in messages.iter().enumerate() {
        if rows.len() >= MAX_INDEX_MESSAGES_PER_SOURCE {
            break;
        }
        let text = message_search_text(message);
        if text.trim().is_empty() {
            continue;
        }
        let truncated: String = text.chars().take(MAX_INDEX_MSG_CHARS).collect();
        rows.push(IndexMessage {
            index: mi,
            text: truncated,
        });
    }
    rows
}

/// 纯构建：枚举候选会话 → 增量解析 → 返回 `(sources, errors, total)`。
/// 不触碰全局状态 / 磁盘，便于单测；`on_progress(done)` 供后台同步回报进度。
#[allow(clippy::unnecessary_unwrap)]
fn build_sources(
    filter: Option<Vec<String>>,
    home: &Path,
    existing: &HashMap<String, IndexSource>,
    mut on_progress: impl FnMut(usize),
) -> (Vec<IndexSource>, Vec<String>, usize) {
    let mut by_key = existing.clone();
    let specs = providers();

    // 1) 枚举候选：SQLite 类 provider 扫库内会话；jsonl 类 provider 扫会话文件。
    let mut candidates: Vec<IndexCandidate> = Vec::new();
    for spec in &specs {
        if filter.as_ref().is_some_and(|f| !f.iter().any(|id| id == spec.id)) {
            continue;
        }
        // SQLite 共享库 provider（opencode/zcode/mcode）：scan_sqlite 返回库内会话 meta。
        if spec.scan_sqlite.is_some() && spec.parse_sqlite_messages.is_some() {
            let metas = (spec.scan_sqlite.unwrap())(home);
            for meta in metas {
                let source_path = meta
                    .get("sourcePath")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let session_id = meta
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if source_path.is_empty() || session_id.is_empty() {
                    continue;
                }
                let title = meta.get("title").and_then(Value::as_str).unwrap_or("").to_string();
                candidates.push(IndexCandidate {
                    provider_id: spec.id.to_string(),
                    source_path,
                    session_id,
                    title,
                    sqlite: true,
                });
            }
            continue;
        }
        // jsonl 类 provider。
        let (Some(_scan), Some(_parse)) = (spec.scan_file, spec.parse_messages) else {
            continue;
        };
        for root in (spec.roots)(home) {
            if !root.is_dir() {
                continue;
            }
            let mut files = Vec::new();
            collect_jsonl_files(&root, &mut files);
            for file in files {
                candidates.push(IndexCandidate {
                    provider_id: spec.id.to_string(),
                    source_path: file.to_string_lossy().into_owned(),
                    session_id: String::new(),
                    title: String::new(),
                    sqlite: false,
                });
            }
        }
    }
    let total = candidates.len();

    let mut scanned_keys: HashSet<String> = HashSet::new();
    let mut errors: Vec<String> = Vec::new();

    for (idx, cand) in candidates.iter().enumerate() {
        let key = source_key(&cand.source_path, &cand.session_id, cand.sqlite);
        scanned_keys.insert(key.clone());

        let (mtime_ms, len) = if cand.sqlite {
            sqlite_fingerprint(Path::new(&cand.source_path))
        } else {
            file_fingerprint(Path::new(&cand.source_path))
        };

        // 增量：同键 + 同指纹 + 已有消息 → 跳过解析。
        let unchanged = by_key.get(&key).is_some_and(|existing| {
            existing.mtime_ms == mtime_ms && existing.len == len && !existing.messages.is_empty()
        });
        if !unchanged {
            if let Some(spec) = specs.iter().find(|p| p.id == cand.provider_id) {
                if cand.sqlite {
                    if let Some(parse_sqlite) = spec.parse_sqlite_messages {
                        match parse_sqlite(Path::new(&cand.source_path), &cand.session_id) {
                            Ok((messages, _meta)) => {
                                let rows = index_messages(&messages);
                                by_key.insert(
                                    key.clone(),
                                    IndexSource {
                                        key: key.clone(),
                                        provider_id: cand.provider_id.clone(),
                                        session_id: cand.session_id.clone(),
                                        title: cand.title.clone(),
                                        source_path: cand.source_path.clone(),
                                        mtime_ms,
                                        len,
                                        messages: rows,
                                    },
                                );
                            }
                            Err(err) => errors.push(format!(
                                "{}#{}: {err}",
                                cand.source_path, cand.session_id
                            )),
                        }
                    }
                } else if let (Some(scan_file), Some(parse_messages)) =
                    (spec.scan_file, spec.parse_messages)
                {
                    let file = Path::new(&cand.source_path);
                    match scan_file(file) {
                        Some(meta) => {
                            let session_id = meta
                                .get("sessionId")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            let title =
                                meta.get("title").and_then(Value::as_str).unwrap_or("").to_string();
                            match parse_messages(file) {
                                Ok((messages, _meta)) => {
                                    let rows = index_messages(&messages);
                                    let entry_key = source_key(&cand.source_path, &session_id, false);
                                    by_key.insert(
                                        entry_key.clone(),
                                        IndexSource {
                                            key: entry_key,
                                            provider_id: cand.provider_id.clone(),
                                            session_id,
                                            title,
                                            source_path: cand.source_path.clone(),
                                            mtime_ms,
                                            len,
                                            messages: rows,
                                        },
                                    );
                                }
                                Err(err) => errors.push(format!("{}: {err}", cand.source_path)),
                            }
                        }
                        None => {
                            // 非会话文件（scan_file 返回 None）：若旧索引有则移除。
                            by_key.remove(&key);
                        }
                    }
                }
            }
        }

        on_progress(idx + 1);
    }

    // 未按 provider 过滤时，清理已删除会话/文件的旧索引条目。
    if filter.is_none() {
        by_key.retain(|key, _| scanned_keys.contains(key));
    }

    (by_key.into_values().collect(), errors, total)
}

/// 后台同步主体：构建 → 落盘 → 替换内存 Arc。
fn run_sync(filter: Option<Vec<String>>, home: &Path) -> Result<(), String> {
    ensure_loaded();
    let existing: HashMap<String, IndexSource> = {
        let st = INDEX.lock().unwrap();
        st.data
            .as_ref()
            .map(|data| {
                data.iter()
                    .cloned()
                    .map(|s| {
                        // 旧版索引 JSON 无 key 字段时回退 source_path。
                        let key = if s.key.is_empty() {
                            s.source_path.clone()
                        } else {
                            s.key.clone()
                        };
                        (key, s)
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    {
        let mut st = INDEX.lock().unwrap();
        st.total = 0;
        st.indexed = 0;
    }
    let (sources, errors, total) = build_sources(filter, home, &existing, |done| {
        let mut st = INDEX.lock().unwrap();
        st.indexed = done;
    });

    let file = IndexFile {
        version: 1,
        last_sync_at: Some(now_ms()),
        sources: sources.clone(),
    };
    let path = index_file();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    let raw = encode_binary(&file);
    fs::write(&tmp, &raw).map_err(|e| format!("写入索引临时文件失败：{e}"))?;
    fs::rename(&tmp, &path).map_err(|e| format!("替换索引文件失败：{e}"))?;

    {
        let mut st = INDEX.lock().unwrap();
        st.data = Some(Arc::new(sources));
        st.total = total;
        st.indexed = total;
        st.errors = errors;
    }
    Ok(())
}

/// `agent_sessions_clear_index`：清空内存与磁盘索引。
pub(crate) fn clear_index() -> Value {
    let removed = {
        let mut st = INDEX.lock().unwrap();
        let n = st.data.as_ref().map(|d| d.len()).unwrap_or(0);
        st.data = Some(Arc::new(Vec::new()));
        st.last_sync_at = None;
        st.state = "idle".to_string();
        st.indexed = 0;
        st.total = 0;
        st.error = None;
        st.errors.clear();
        n
    };
    let _ = fs::remove_file(index_file());
    json!({ "cleared": true, "removed": removed })
}

/// 注册一次搜索的取消令牌；返回令牌供实时扫描循环检查。
pub(crate) fn register_search(request_id: &str) -> Option<Arc<AtomicBool>> {
    if request_id.is_empty() {
        return None;
    }
    let flag = Arc::new(AtomicBool::new(false));
    SEARCH_CANCELS
        .lock()
        .unwrap()
        .insert(request_id.to_string(), flag.clone());
    Some(flag)
}

/// 搜索结束后移除令牌。
pub(crate) fn unregister_search(request_id: &str) {
    if !request_id.is_empty() {
        SEARCH_CANCELS.lock().unwrap().remove(request_id);
    }
}

/// `agent_sessions_cancel_content_search`：置位取消标志。
pub(crate) fn cancel_content_search(request_id: &str) -> bool {
    if request_id.is_empty() {
        return false;
    }
    SEARCH_CANCELS
        .lock()
        .unwrap()
        .get(request_id)
        .map(|flag| {
            flag.store(true, Ordering::Relaxed);
            true
        })
        .unwrap_or(false)
}

/// 索引搜索结果。
pub(crate) enum IndexSearchResult {
    /// 索引就绪并完成搜索（可能为空 hits）。
    Ready(Value),
    /// 索引未就绪 / 无数据，调用方应回退实时扫描。
    NotReady,
    /// 搜索被取消。
    Cancelled,
}

/// 优先走内存索引；`cancel` 为本次搜索的取消令牌（可选）。
pub(crate) fn search_index(
    query: &str,
    tokens: &[String],
    provider_filter: &Option<Vec<String>>,
    limit: usize,
    cancel: Option<&AtomicBool>,
) -> IndexSearchResult {
    ensure_loaded();
    let data = {
        let st = INDEX.lock().unwrap();
        st.data.clone()
    };
    let Some(data) = data else {
        return IndexSearchResult::NotReady;
    };
    if data.is_empty() {
        return IndexSearchResult::NotReady;
    }

    let mut hits: Vec<Value> = Vec::new();
    let mut scanned_files = 0usize;
    for source in data.iter() {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return IndexSearchResult::Cancelled;
        }
        scanned_files += 1;
        if provider_filter
            .as_ref()
            .is_some_and(|f| !f.iter().any(|id| id == &source.provider_id))
        {
            continue;
        }
        let mut match_count = 0usize;
        let mut snippets: Vec<Value> = Vec::new();
        for message in &source.messages {
            let lower = message.text.to_lowercase();
            if !tokens.iter().all(|token| lower.contains(token)) {
                continue;
            }
            match_count += 1;
            if snippets.len() < 5 {
                snippets.push(json!({
                    "messageIndex": message.index,
                    "text": make_search_snippet(&message.text, tokens),
                }));
            }
        }
        if match_count > 0 {
            hits.push(json!({
                "providerId": source.provider_id,
                "sessionId": source.session_id,
                "title": source.title,
                "sourcePath": source.source_path,
                "matchCount": match_count,
                "snippets": snippets,
            }));
            if hits.len() >= limit {
                break;
            }
        }
    }

    hits.sort_by(|a, b| {
        let ca = a.get("matchCount").and_then(Value::as_u64).unwrap_or(0);
        let cb = b.get("matchCount").and_then(Value::as_u64).unwrap_or(0);
        cb.cmp(&ca)
    });

    IndexSearchResult::Ready(json!({
        "query": query,
        "total": hits.len(),
        "scannedFiles": scanned_files,
        "hits": hits,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn cancel_registry_lifecycle() {
        assert!(!cancel_content_search(""));
        let flag = register_search("req-1").expect("应注册");
        assert!(!flag.load(Ordering::Relaxed));
        assert!(cancel_content_search("req-1"));
        assert!(flag.load(Ordering::Relaxed));
        // 重复取消幂等。
        assert!(cancel_content_search("req-1"));
        unregister_search("req-1");
        assert!(!cancel_content_search("req-1"));
    }

    #[test]
    fn binary_index_round_trip_is_field_equal() {
        let file = IndexFile {
            version: 1,
            last_sync_at: Some(1735000000000),
            sources: vec![
                IndexSource {
                    key: "a.jsonl#ses-1".to_string(),
                    provider_id: "codex".to_string(),
                    session_id: "ses-1".to_string(),
                    title: "中文标题 🚀".to_string(),
                    source_path: "/p/a.jsonl".to_string(),
                    mtime_ms: 1735000000111,
                    len: 4096,
                    messages: vec![
                        IndexMessage {
                            index: 0,
                            text: "第一条消息 中文".to_string(),
                        },
                        IndexMessage {
                            index: 2,
                            text: "第二条".to_string(),
                        },
                    ],
                },
                IndexSource {
                    key: "b.jsonl".to_string(),
                    provider_id: "claude".to_string(),
                    session_id: "".to_string(),
                    title: String::new(),
                    source_path: "/p/b.jsonl".to_string(),
                    mtime_ms: 0,
                    len: 0,
                    messages: vec![],
                },
            ],
        };
        let bytes = encode_binary(&file);
        let decoded = decode_binary(&bytes).expect("二进制应能反序列化");
        assert_eq!(decoded.last_sync_at, file.last_sync_at);
        assert_eq!(decoded.sources.len(), file.sources.len());
        for (left, right) in decoded.sources.iter().zip(file.sources.iter()) {
            assert_eq!(left.key, right.key);
            assert_eq!(left.provider_id, right.provider_id);
            assert_eq!(left.session_id, right.session_id);
            assert_eq!(left.title, right.title);
            assert_eq!(left.source_path, right.source_path);
            assert_eq!(left.mtime_ms, right.mtime_ms);
            assert_eq!(left.len, right.len);
            assert_eq!(left.messages.len(), right.messages.len());
            for (lm, rm) in left.messages.iter().zip(right.messages.iter()) {
                assert_eq!(lm.index, rm.index);
                assert_eq!(lm.text, rm.text);
            }
        }
    }

    #[test]
    fn load_index_file_accepts_legacy_json() {
        let file = IndexFile {
            version: 1,
            last_sync_at: Some(1735000000000),
            sources: vec![IndexSource {
                key: String::new(),
                provider_id: "claude".to_string(),
                session_id: "sess-legacy".to_string(),
                title: "旧版无 key 字段".to_string(),
                source_path: "/p/legacy.jsonl".to_string(),
                mtime_ms: 1,
                len: 2,
                messages: vec![IndexMessage {
                    index: 0,
                    text: "legacy".to_string(),
                }],
            }],
        };
        let raw = serde_json::to_string(&file).unwrap();
        let loaded = load_index_file(raw.as_bytes()).expect("旧 JSON 应兼容加载");
        assert_eq!(loaded.last_sync_at, file.last_sync_at);
        assert_eq!(loaded.sources.len(), 1);
        assert_eq!(loaded.sources[0].session_id, "sess-legacy");
    }

    #[test]
    fn load_index_file_rejects_corrupt_binary() {
        // 错误 magic / 截断 / 非法 UTF-8 都应降级为 None，不 panic。
        assert!(load_index_file(b"").is_none());
        let mut bad = encode_binary(&IndexFile {
            version: 1,
            last_sync_at: None,
            sources: vec![],
        });
        bad[0] = b'X';
        assert!(load_index_file(&bad).is_none());
        bad.truncate(bad.len().saturating_sub(4));
        assert!(load_index_file(&bad).is_none());
    }

    #[test]
    fn build_sources_indexes_claude_session_messages() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let proj = home.join(".claude").join("projects").join("proj");
        fs::create_dir_all(&proj).unwrap();
        let session = proj.join("sess-b2.jsonl");
        let jsonl = [
            r#"{"type":"user","sessionId":"sess-b2","cwd":"/p","timestamp":"2026-12-23T10:00:00Z","message":{"role":"user","content":"索引标记词 zzzindexmarker"}}"#,
            r#"{"type":"assistant","sessionId":"sess-b2","timestamp":"2026-12-23T10:00:01Z","message":{"role":"assistant","content":[{"type":"text","text":"好的"}]}}"#,
        ]
        .join("\n");
        fs::write(&session, jsonl).unwrap();

        let (sources, errors, total) = build_sources(None, home, &HashMap::new(), |_done| {});
        assert!(errors.is_empty(), "解析错误：{errors:?}");
        assert_eq!(total, 1);
        assert_eq!(sources.len(), 1);
        let source = &sources[0];
        assert_eq!(source.provider_id, "claude");
        assert_eq!(source.session_id, "sess-b2");
        let joined: String = source
            .messages
            .iter()
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("zzzindexmarker"));
        // 索引消息序号与全量消息位置对齐（user 消息为 0）。
        assert_eq!(source.messages[0].index, 0);
    }

    #[test]
    fn build_sources_respects_provider_filter() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let (sources, _errors, total) = build_sources(
            Some(vec!["codex".to_string()]),
            home,
            &HashMap::new(),
            |_| {},
        );
        assert_eq!(total, 0);
        assert!(sources.is_empty());
    }

    /// 构造与真机同构的最小 opencode.db（两个会话共库），验证 SQLite 进索引 + 复合键 + 增量。
    fn seed_opencode_db(home: &Path) -> PathBuf {
        let db_dir = home.join(".local").join("share").join("opencode");
        fs::create_dir_all(&db_dir).unwrap();
        let db = db_dir.join("opencode.db");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE session_v2 (
                id TEXT PRIMARY KEY, project_id TEXT NOT NULL, title TEXT, model TEXT,
                time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, directory TEXT,
                slug TEXT NOT NULL DEFAULT 's', version TEXT NOT NULL DEFAULT '1');
             CREATE TABLE session_message (
                id TEXT PRIMARY KEY, session_id TEXT NOT NULL, type TEXT NOT NULL, seq INTEGER NOT NULL,
                time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL);",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_v2 (id,project_id,title,model,time_created,time_updated,directory)
             VALUES ('ses_a','p','SQLite 会话 A',NULL,1000,2000,'/p/a')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_v2 (id,project_id,title,model,time_created,time_updated,directory)
             VALUES ('ses_b','p','SQLite 会话 B',NULL,1001,2001,'/p/b')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_message (id,session_id,type,seq,time_created,time_updated,data)
             VALUES ('m1','ses_a','user',1,1000,1000,'{\"text\":\"sqlite 索引标记 zzzsqlitea\"}')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_message (id,session_id,type,seq,time_created,time_updated,data)
             VALUES ('m2','ses_b','user',1,1001,1001,'{\"text\":\"sqlite 索引标记 zzzsqliteb\"}')",
            [],
        )
        .unwrap();
        db
    }

    #[test]
    fn build_sources_indexes_sqlite_opencode_with_composite_key() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        seed_opencode_db(home);

        let (sources, errors, total) = build_sources(None, home, &HashMap::new(), |_| {});
        assert!(errors.is_empty(), "解析错误：{errors:?}");
        assert_eq!(total, 2, "两个库内会话都应成为候选");
        let mut ids: Vec<&str> = sources.iter().map(|s| s.session_id.as_str()).collect();
        ids.sort_unstable();
        assert_eq!(ids, vec!["ses_a", "ses_b"]);
        // 多会话共库必须用 `库路径#sessionId` 复合键区分。
        let keys: HashSet<&str> = sources.iter().map(|s| s.key.as_str()).collect();
        assert!(keys.iter().any(|k| k.ends_with("#ses_a")));
        assert!(keys.iter().any(|k| k.ends_with("#ses_b")));
        let joined: String = sources
            .iter()
            .flat_map(|s| s.messages.iter().map(|m| m.text.clone()))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("zzzsqlitea"));
        assert!(joined.contains("zzzsqliteb"));

        // 增量：指纹未变时复用 existing，结果条数一致且无错误。
        let existing: HashMap<String, IndexSource> = sources
            .iter()
            .cloned()
            .map(|s| (s.key.clone(), s))
            .collect();
        let (sources2, errors2, total2) = build_sources(None, home, &existing, |_| {});
        assert!(errors2.is_empty());
        assert_eq!(total2, 2);
        assert_eq!(sources2.len(), 2);

        // provider 过滤：只选 codex 时 SQLite 候选被排除。
        let (filtered, _e, filtered_total) = build_sources(
            Some(vec!["codex".to_string()]),
            home,
            &HashMap::new(),
            |_| {},
        );
        assert_eq!(filtered_total, 0);
        assert!(filtered.is_empty());
    }
}
