//! `kept-calls` 数字保留与 `msgCalls` 去重的忠实移植。
//!
//! 对应 Magpie `internal/sessions/kept_calls.go`（全文 610 行逐函数核对）与 `calls.go:400-446`。
//! 存储布局与上游完全一致：`<settings_dir>/kept-calls/<agent>/<YYYY-MM>.json`（UTC 月份），内容为
//! `{"calls":[{"trash":"...", ...SessionCall 平铺字段...}]}`；写入前把上一代有效文件原子备份到 `<file>.bak`
//! （last-good），主文件损坏时读取自动回退 `.bak`；主文件与 `.bak` 均不可解析时先把损坏件复制到
//! `<file>.corrupt-<rand>` 旁路保存，绝不静默丢失损坏现场。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use super::{
    acquire_file_lock, atomic_write_bytes, format_rfc3339_ns, month_utc_of_ns, parse_rfc3339_ns,
    LedgerError,
};

static KEPT_WRITE_MUTEX: Mutex<()> = Mutex::new(());

fn is_false(v: &bool) -> bool {
    !*v
}
fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}
fn is_zero_f64(v: &f64) -> bool {
    *v == 0.0
}

/// 会话日志中的一条模型调用记录；JSON 字段名与上游 `sessions.Call`（含内嵌 `Tokens` 平铺字段）一致。
/// 额外携带可选 `cost_usd`（按有效价格计算的美元成本或客户端自报成本），使无价格表重算时保留精确美元成本。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SessionCall {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub response_id: String,
    #[serde(rename = "t")]
    pub t: String,
    pub agent: String,
    pub session: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub thread_id: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub requested: String,
    #[serde(default)]
    pub input: i64,
    #[serde(default)]
    pub output: i64,
    #[serde(default)]
    pub cache_read: i64,
    #[serde(default)]
    pub cache_write: i64,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub cache_write_1h: i64,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub reasoning: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub effort: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub request_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub upstream: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub account_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub user_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credits: Option<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error_text: String,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub ttft_ms: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub compaction: bool,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub ms: i64,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub compact_ms: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cwd: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub file: String,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub from: i64,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub to: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub msg: String,
    /// 本模块显式保留的美元成本（上游由 token 与价格表实时算得；此处保留避免价格表漂移或缺表丢数）。
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub cost_usd: f64,
}

impl Default for SessionCall {
    fn default() -> Self {
        Self {
            response_id: String::new(),
            t: "1970-01-01T00:00:00Z".to_string(),
            agent: String::new(),
            session: String::new(),
            thread_id: String::new(),
            model: String::new(),
            requested: String::new(),
            input: 0,
            output: 0,
            cache_read: 0,
            cache_write: 0,
            cache_write_1h: 0,
            reasoning: 0,
            effort: String::new(),
            request_id: String::new(),
            upstream: String::new(),
            account_id: String::new(),
            user_id: String::new(),
            credits: None,
            error: String::new(),
            error_text: String::new(),
            ttft_ms: 0,
            compaction: false,
            ms: 0,
            compact_ms: 0,
            cwd: String::new(),
            file: String::new(),
            from: 0,
            to: 0,
            msg: String::new(),
            cost_usd: 0.0,
        }
    }
}

impl SessionCall {
    pub fn at_unix_ms(&self, unix_ms: i64) -> Self {
        let mut c = self.clone();
        c.t = format_rfc3339_ns(unix_ms * 1_000_000);
        c
    }

    pub fn t_unix_ns(&self) -> Result<i64, LedgerError> {
        parse_rfc3339_ns(&self.t).ok_or_else(|| {
            LedgerError::Time(format!("session call has invalid RFC3339 time {:?}", self.t))
        })
    }

    pub fn t_unix_ms(&self) -> Result<i64, LedgerError> {
        Ok(self.t_unix_ns()?.div_euclid(1_000_000))
    }
}

/// 月文件里的一条保留记录（上游 `keptCall{Trash, Call}` 内嵌平铺 JSON 结构）。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct KeptCall {
    #[serde(default, rename = "trash", skip_serializing_if = "String::is_empty")]
    pub trash: String,
    #[serde(flatten)]
    pub call: SessionCall,
}

#[derive(Serialize, Deserialize, Debug)]
struct KeptDoc {
    calls: Vec<KeptCall>,
}

/// 上游 `keptAgent = ^[a-z0-9][a-z0-9-]{0,63}$`（不用 regex crate，逐字符精确校验）。
pub fn is_valid_kept_agent(agent: &str) -> bool {
    let bytes = agent.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    if !(bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit()) {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

/// 上游 `time.Parse("2006-01", month)` 的合法 UTC 月份（`YYYY-MM`，01..=12，年 0001..=9999）。
pub fn is_valid_kept_month(month: &str) -> bool {
    let b = month.as_bytes();
    if b.len() != 7 || b[4] != b'-' {
        return false;
    }
    if !b[..4].iter().all(u8::is_ascii_digit) || !b[5..].iter().all(u8::is_ascii_digit) {
        return false;
    }
    let year: u32 = month[..4].parse().unwrap_or(0);
    let m: u32 = month[5..].parse().unwrap_or(0);
    (1..=9999).contains(&year) && (1..=12).contains(&m)
}

pub fn is_kept_month_file_name(name: &str) -> bool {
    if name.len() != 12 || !name.ends_with(".json") {
        return false;
    }
    is_valid_kept_month(&name[..7])
}

/// 上游 `numbersOnly`：只剥掉错误文本、目录、文件位置偏移，保留全部数字、ID 与成本。
pub fn numbers_only(c: &SessionCall) -> SessionCall {
    let mut out = c.clone();
    out.error_text.clear();
    out.cwd.clear();
    out.file.clear();
    out.from = 0;
    out.to = 0;
    out
}

/// 上游 `keptKey` / `appendKeptKey` **逐字节等价**的 NUL 分隔键：
/// - `Msg` 非空：`agent + "\0m\0" + msg + "\0" + request_id`
/// - 否则 `ResponseID` 非空：`agent + "\0r\0" + response_id`
/// - 否则：`agent + "\0s\0" + session + "\0" + unixNano + "\0" + model + "\0" + in + "/" + out + "/" + cr + "/" + cw + "/" + reasoning`
pub fn kept_key(c: &SessionCall) -> String {
    let mut out = String::with_capacity(128);
    out.push_str(&c.agent);
    if !c.msg.is_empty() {
        out.push_str("\0m\0");
        out.push_str(&c.msg);
        out.push('\0');
        out.push_str(&c.request_id);
        return out;
    }
    if !c.response_id.is_empty() {
        out.push_str("\0r\0");
        out.push_str(&c.response_id);
        return out;
    }
    let ns = c.t_unix_ns().unwrap_or(0);
    out.push_str("\0s\0");
    out.push_str(&c.session);
    out.push('\0');
    out.push_str(&ns.to_string());
    out.push('\0');
    out.push_str(&c.model);
    out.push('\0');
    out.push_str(&c.input.to_string());
    out.push('/');
    out.push_str(&c.output.to_string());
    out.push('/');
    out.push_str(&c.cache_read.to_string());
    out.push('/');
    out.push_str(&c.cache_write.to_string());
    out.push('/');
    out.push_str(&c.reasoning.to_string());
    out
}

/// 上游 `msgCalls`（`calls.go:400-446`）：同一 message id 下多次 request id 的判重状态机。
#[derive(Default, Debug)]
pub struct MsgCalls {
    first: HashMap<String, String>,
    more: HashMap<String, Vec<String>>,
}

impl MsgCalls {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn lookup(&self, msg: &str) -> (String, Vec<String>, bool) {
        match self.first.get(msg) {
            None => (String::new(), Vec::new(), false),
            Some(first) => {
                let more = if !self.more.is_empty() {
                    self.more.get(msg).cloned().unwrap_or_default()
                } else {
                    Vec::new()
                };
                (first.clone(), more, true)
            }
        }
    }

    pub fn has(&self, msg: &str, request_id: &str) -> bool {
        let (first, more, ok) = self.lookup(msg);
        if !ok {
            return false;
        }
        if request_id.is_empty() {
            return more.is_empty() || first.is_empty() || more.iter().any(|m| m.is_empty());
        }
        first == request_id
            || more.iter().any(|m| m == request_id)
            || (more.is_empty() && first.is_empty())
    }

    pub fn has_call(&self, c: &SessionCall) -> bool {
        self.has(&c.msg, &c.request_id)
    }

    /// 返回 `true` 表示已经见过（重复）；`false` 表示首次见并已记录。
    pub fn seen(&mut self, msg: &str, request_id: &str) -> bool {
        let (first, more, ok) = self.lookup(msg);
        if !self.has(msg, request_id) {
            if ok {
                let mut m = more;
                m.push(request_id.to_string());
                self.more.insert(msg.to_string(), m);
            } else {
                self.first.insert(msg.to_string(), request_id.to_string());
            }
            return false;
        }
        if !request_id.is_empty() && more.is_empty() && first.is_empty() {
            self.first.insert(msg.to_string(), request_id.to_string());
        }
        true
    }

    pub fn seen_call(&mut self, c: &SessionCall) -> bool {
        self.seen(&c.msg, &c.request_id)
    }
}

/// 上游 `callBefore` / `sortCalls`：最新时间在前；同一时间按 `file` 大者在前，再按 `to` 大者在前。
pub fn sort_calls_newest_first(calls: &mut [SessionCall]) {
    calls.sort_by(|a, b| {
        let ta = a.t_unix_ns().unwrap_or(0);
        let tb = b.t_unix_ns().unwrap_or(0);
        tb.cmp(&ta)
            .then_with(|| b.file.cmp(&a.file))
            .then_with(|| b.to.cmp(&a.to))
    });
}

/// 上游 `withKept` 核心纯逻辑：返回 `(合并去重并按时间倒序排列的结果, 在 live 中已重新出现的保留项 again)`。
pub fn with_kept(live: &[SessionCall], kept: &[SessionCall]) -> (Vec<SessionCall>, Vec<SessionCall>) {
    if kept.is_empty() {
        let mut out = live.to_vec();
        sort_calls_newest_first(&mut out);
        return (out, Vec::new());
    }
    let sessions: HashSet<(String, String)> = kept
        .iter()
        .map(|c| (c.agent.clone(), c.session.clone()))
        .collect();
    let kept_msgs: HashSet<&str> = kept
        .iter()
        .filter(|c| !c.msg.is_empty())
        .map(|c| c.msg.as_str())
        .collect();

    let mut msgs = MsgCalls::new();
    let mut keys: HashSet<String> = HashSet::new();
    for c in live {
        if !c.msg.is_empty() && kept_msgs.contains(c.msg.as_str()) {
            msgs.seen_call(c);
        }
        if sessions.contains(&(c.agent.clone(), c.session.clone())) {
            keys.insert(kept_key(c));
        }
    }

    let mut out = live.to_vec();
    let mut again = Vec::new();
    let mut kmsgs = MsgCalls::new();
    for c in kept {
        if (!c.msg.is_empty() && msgs.has_call(c)) || keys.contains(&kept_key(c)) {
            again.push(c.clone());
            continue;
        }
        if !c.msg.is_empty() && kmsgs.seen_call(c) {
            continue;
        }
        out.push(c.clone());
    }
    sort_calls_newest_first(&mut out);
    (out, again)
}

fn kept_file_valid(bytes: &[u8]) -> bool {
    match serde_json::from_slice::<serde_json::Value>(bytes) {
        Ok(serde_json::Value::Object(map)) => match map.get("calls") {
            Some(serde_json::Value::Array(_)) => serde_json::from_slice::<KeptDoc>(bytes).is_ok(),
            _ => false,
        },
        _ => false,
    }
}

fn bak_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(".bak");
    PathBuf::from(s)
}

/// 上游 `keptChange` + `lastgood`：返回 `(out, changed)` 决定要不要写盘；`changed == false` 不动磁盘。
fn run_kept_change<F>(path: &Path, change: F) -> Result<(), LedgerError>
where
    F: FnOnce(Vec<KeptCall>) -> (Vec<KeptCall>, bool),
{
    let (had, main_exists, both_unreadable) = read_kept_file_internal(path)?;
    let (out, should_write) = change(had);
    if !should_write {
        return Ok(());
    }
    if out.is_empty() && !main_exists {
        return Ok(());
    }
    if both_unreadable {
        let corrupt_bytes = std::fs::read(path)?;
        let aside = path.with_file_name(format!(
            "{}.corrupt-{}",
            path.file_name().and_then(|s| s.to_str()).unwrap_or("month.json"),
            super::random_hex(4)
        ));
        std::fs::write(&aside, &corrupt_bytes)?;
    } else if main_exists {
        if let Ok(prev_good) = std::fs::read(path) {
            if kept_file_valid(&prev_good) {
                atomic_write_bytes(&bak_path(path), &prev_good)?;
            }
        }
    }

    let doc = KeptDoc { calls: out };
    let mut bytes = serde_json::to_vec(&doc)?;
    bytes.push(b'\n');
    atomic_write_bytes(path, &bytes)?;
    Ok(())
}

/// 返回 `(有效条目列表, 主文件是否存在, 主文件存在但主文件与 .bak 均不可解析)`。
fn read_kept_file_internal(path: &Path) -> Result<(Vec<KeptCall>, bool, bool), LedgerError> {
    match std::fs::read(path) {
        Ok(b) => {
            if kept_file_valid(&b) {
                let doc: KeptDoc = serde_json::from_slice(&b)?;
                return Ok((doc.calls, true, false));
            }
            match std::fs::read(&bak_path(path)) {
                Ok(bak) if kept_file_valid(&bak) => {
                    let doc: KeptDoc = serde_json::from_slice(&bak)?;
                    Ok((doc.calls, true, false))
                }
                Ok(_) => Ok((Vec::new(), true, true)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((Vec::new(), true, true)),
                Err(e) => Err(LedgerError::Io(e.to_string())),
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((Vec::new(), false, false)),
        Err(e) => Err(LedgerError::Io(e.to_string())),
    }
}

fn month_bounds_utc_ns(month: &str) -> Option<(i64, i64)> {
    if !is_valid_kept_month(month) {
        return None;
    }
    let year: i32 = month[..4].parse().ok()?;
    let m: u32 = month[5..].parse().ok()?;
    let start = chrono::NaiveDate::from_ymd_opt(year, m, 1)?.and_hms_opt(0, 0, 0)?;
    let next = start.date().checked_add_months(chrono::Months::new(1))?.and_hms_opt(0, 0, 0)?;
    let ns_of = |ndt: chrono::NaiveDateTime| -> Option<i64> {
        ndt.and_utc()
            .timestamp()
            .checked_mul(1_000_000_000)
            .map(|x| x + i64::from(ndt.and_utc().timestamp_subsec_nanos()))
    };
    Some((ns_of(start)?, ns_of(next)?))
}

/// 磁盘上的 `kept-calls/` 目录存储。`new(settings_dir)` 使用 `<settings_dir>/kept-calls/`。
#[derive(Debug, Clone)]
pub struct KeptStore {
    root: PathBuf,
}

impl KeptStore {
    pub fn new(settings_dir: impl AsRef<Path>) -> Self {
        Self {
            root: settings_dir.as_ref().join("kept-calls"),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn month_path(&self, agent: &str, month: &str) -> Result<PathBuf, LedgerError> {
        if !is_valid_kept_agent(agent) || !is_valid_kept_month(month) {
            return Err(LedgerError::InvalidArgument(format!(
                "invalid kept-calls agent/month: {agent:?}/{month:?}"
            )));
        }
        Ok(self.root.join(agent).join(format!("{month}.json")))
    }

    fn lock(&self) -> Result<(std::sync::MutexGuard<'static, ()>, super::FileLockGuard), LedgerError> {
        let guard = KEPT_WRITE_MUTEX
            .lock()
            .map_err(|_| LedgerError::Io("kept write mutex poisoned".to_string()))?;
        std::fs::create_dir_all(&self.root)?;
        let file_guard = acquire_file_lock(&self.root.join(".lock"), 10_000)?;
        Ok((guard, file_guard))
    }

    /// 上游 `keepCallNumbers(calls, trash)`：多重集并集去重，返回排序后的 `"<agent>/<YYYY-MM>"` 列表。
    pub fn keep_call_numbers(
        &self,
        calls: &[SessionCall],
        trash: &str,
    ) -> Result<Vec<String>, LedgerError> {
        let mut by: HashMap<String, Vec<SessionCall>> = HashMap::new();
        for c in calls {
            if !is_valid_kept_agent(&c.agent) {
                continue;
            }
            let month = month_utc_of_ns(c.t_unix_ns()?)
                .ok_or_else(|| LedgerError::Time("invalid call timestamp".to_string()))?;
            let k = format!("{}/{}", c.agent, month);
            by.entry(k).or_default().push(numbers_only(c));
        }
        if by.is_empty() {
            return Ok(Vec::new());
        }
        let mut months: Vec<String> = by.keys().cloned().collect();
        months.sort();
        let _guard = self.lock()?;
        for key in &months {
            let (agent, month) = key.split_once('/').unwrap_or(("", ""));
            let path = self.month_path(agent, month)?;
            let incoming = by.get(key).cloned().unwrap_or_default();
            run_kept_change(&path, move |had| {
                let had_len = had.len();
                let mut there: HashMap<String, usize> = HashMap::new();
                for item in &had {
                    *there.entry(kept_key(&item.call)).or_insert(0) += 1;
                }
                let mut seen: HashMap<String, usize> = HashMap::new();
                let mut out = had;
                for c in &incoming {
                    let k = kept_key(c);
                    let s = seen.entry(k.clone()).or_insert(0);
                    *s += 1;
                    if *s > *there.get(&k).unwrap_or(&0) {
                        out.push(KeptCall {
                            trash: trash.to_string(),
                            call: c.clone(),
                        });
                    }
                }
                let changed = out.len() != had_len;
                (out, changed)
            })?;
        }
        Ok(months)
    }

    /// 上游 `unkeepTrash(trash, months)`：仅删除指定月份文件中 `trash == trash` 的条目；空 `trash` 直接忽略。
    /// 返回实际移除的条目总数。
    pub fn unkeep_trash(&self, trash: &str, months: &[String]) -> Result<usize, LedgerError> {
        if trash.is_empty() || months.is_empty() {
            return Ok(0);
        }
        let _guard = self.lock()?;
        let mut total_removed = 0usize;
        for k in months {
            let Some((agent, month)) = k.split_once('/') else {
                continue;
            };
            if !is_valid_kept_agent(agent) || !is_valid_kept_month(month) {
                continue;
            }
            let path = self.month_path(agent, month)?;
            let mut removed_here = 0usize;
            run_kept_change(&path, |had| {
                let had_len = had.len();
                let out: Vec<KeptCall> = had.into_iter().filter(|c| c.trash != trash).collect();
                removed_here = had_len - out.len();
                let changed = removed_here > 0;
                (out, changed)
            })?;
            total_removed += removed_here;
        }
        Ok(total_removed)
    }

    /// 读取单个月文件的保留条目（主文件损坏时回退 `.bak`）。
    pub fn read_month(&self, agent: &str, month: &str) -> Result<Vec<KeptCall>, LedgerError> {
        let path = self.month_path(agent, month)?;
        let (calls, _, _) = read_kept_file_internal(&path)?;
        Ok(calls)
    }

    /// 列出所有合法月份文件键 `"<agent>/<YYYY-MM>"`（排序去重）。
    pub fn list_month_keys(&self) -> Result<Vec<String>, LedgerError> {
        let mut out = Vec::new();
        let entries = match std::fs::read_dir(&self.root) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(LedgerError::Io(e.to_string())),
        };
        for a in entries {
            let a = a.map_err(|e| LedgerError::Io(e.to_string()))?;
            let ft = a.file_type().map_err(|e| LedgerError::Io(e.to_string()))?;
            if !ft.is_dir() {
                continue;
            }
            let agent = a.file_name().to_string_lossy().into_owned();
            if !is_valid_kept_agent(&agent) {
                continue;
            }
            let months = match std::fs::read_dir(a.path()) {
                Ok(m) => m,
                Err(_) => continue,
            };
            for m in months.flatten() {
                let Ok(ft) = m.file_type() else { continue };
                if !ft.is_file() {
                    continue;
                }
                let name = m.file_name().to_string_lossy().into_owned();
                if is_kept_month_file_name(&name) {
                    let month = name[..7].to_string();
                    out.push(format!("{agent}/{month}"));
                }
            }
        }
        out.sort();
        out.dedup();
        Ok(out)
    }

    /// 上游 `keptCallsOf(since, agent)`：读取 `agent`（空串表示全部合法 agent）自 `since_ns`（含）以来的保留调用。
    pub fn kept_calls_of(
        &self,
        since_ns: Option<i64>,
        agent: &str,
    ) -> Result<Vec<SessionCall>, LedgerError> {
        let month_keys = self.list_month_keys()?;
        let mut out = Vec::new();
        for key in month_keys {
            let (a, month) = key.split_once('/').unwrap_or(("", ""));
            if !agent.is_empty() && a != agent {
                continue;
            }
            if let Some(since) = since_ns {
                if let Some((_, end)) = month_bounds_utc_ns(month) {
                    if end <= since {
                        continue;
                    }
                }
            }
            for entry in self.read_month(a, month)? {
                if entry.call.agent != a {
                    continue;
                }
                let t = entry.call.t_unix_ns()?;
                if let Some(since) = since_ns {
                    if t < since {
                        continue;
                    }
                }
                out.push(entry.call);
            }
        }
        Ok(out)
    }

    /// 上游 `keptDrop(calls, stamp)`：把保留库中已经重新出现在 live 文件中的同 `keptKey` 条目清除。
    /// 只打开确实含有匹配键的月份文件；返回删除条数。
    pub fn kept_drop(&self, calls: &[SessionCall]) -> Result<usize, LedgerError> {
        let mut by_path: HashMap<PathBuf, HashSet<String>> = HashMap::new();
        for c in calls {
            if !is_valid_kept_agent(&c.agent) {
                continue;
            }
            let Some(month) = month_utc_of_ns(c.t_unix_ns()?) else {
                continue;
            };
            let path = self.month_path(&c.agent, &month)?;
            by_path
                .entry(path)
                .or_default()
                .insert(kept_key(c));
        }
        if by_path.is_empty() {
            return Ok(0);
        }
        let _guard = self.lock()?;
        let mut removed_total = 0usize;
        let mut paths: Vec<PathBuf> = by_path.keys().cloned().collect();
        paths.sort();
        for p in paths {
            let keys = by_path.get(&p).cloned().unwrap_or_default();
            // 先只读检查是否确实含匹配键（上游 `some` 预检，避免无意义重写产生 .bak）
            let (had_now, _, _) = read_kept_file_internal(&p)?;
            if !had_now.iter().any(|item| keys.contains(&kept_key(&item.call))) {
                continue;
            }
            let mut removed_here = 0usize;
            run_kept_change(&p, |had| {
                let mut out = Vec::with_capacity(had.len());
                for item in had {
                    if keys.contains(&kept_key(&item.call)) {
                        removed_here += 1;
                    } else {
                        out.push(item);
                    }
                }
                let changed = removed_here > 0;
                (out, changed)
            })?;
            removed_total += removed_here;
        }
        Ok(removed_total)
    }

    /// 上游 `withKept(live, since, agent)` 完整行为（含命中已回来文件后的 `keptDrop` 自愈落盘）。
    pub fn merge_live_with_kept(
        &self,
        live: &[SessionCall],
        since_ns: Option<i64>,
        agent: &str,
        drop_refound: bool,
    ) -> Result<Vec<SessionCall>, LedgerError> {
        let kept = self.kept_calls_of(since_ns, agent)?;
        if kept.is_empty() {
            let mut out = live.to_vec();
            sort_calls_newest_first(&mut out);
            return Ok(out);
        }
        let (merged, again) = with_kept(live, &kept);
        if drop_refound && !again.is_empty() {
            self.kept_drop(&again)?;
        }
        Ok(merged)
    }

    /// 列出全部保留条目（含 `trash` 标签），供关系表镜像与审计核对。
    pub fn list_all_kept(&self) -> Result<Vec<KeptCall>, LedgerError> {
        let mut out = Vec::new();
        for key in self.list_month_keys()? {
            let (a, month) = key.split_once('/').unwrap_or(("", ""));
            out.extend(self.read_month(a, month)?);
        }
        Ok(out)
    }
}

/// 便捷函数：读取目录保留库与 live 合并并执行 `keptDrop` 自愈。
pub fn with_kept_and_drop(
    store: &KeptStore,
    live: &[SessionCall],
    since_ns: Option<i64>,
    agent: &str,
) -> Result<Vec<SessionCall>, LedgerError> {
    store.merge_live_with_kept(live, since_ns, agent, true)
}
