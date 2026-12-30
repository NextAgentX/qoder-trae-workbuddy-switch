//! 配额/余额告警与签到告警的持久去重（COMP-23 子任务 3）。
//!
//! 上游母本（Magpie 固定 SHA）：
//! - `internal/provider/quota_alert.go`：`alertMark{at, until?, usable?}`、`alertSameRun = 10m`、
//!   `alertKeep = 40d`、窗口/余额低于阈值重臂（re-arm）、同一重置周期 `sameRun` 去重、
//!   读取失败/缓存旧值既不告警也不清除标记。
//! - `internal/provider/checkin_alert.go`：`checkin-alerts.json`、已展示通知落盘后不重复弹窗、
//!   文件损坏（`readCheckinMarks` 返回 `known=false`）时**宁可不告警也绝不把未知当成“从未提醒”重发**，
//!   且不覆盖损坏的标记文件。
//! - 文件与 SQLite 双后端共享同一套纯状态机：`<dir>/usage-alerts.json`、`<dir>/checkin-alerts.json`
//!   与 `alert_marks` 表；重启后新开实例加载标记即不重发已展示通知。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{json, Map, Value};

use super::{atomic_write_bytes, format_rfc3339_ns, parse_rfc3339_ns, LedgerError};

pub const ALERT_SAME_RUN_SECS: i64 = 10 * 60;
pub const ALERT_KEEP_SECS: i64 = 40 * 24 * 3600;
pub const REMINDER_UNDER_PCT: f64 = 85.0;
pub const REMINDER_SPAN_SECS: i64 = 24 * 3600;

/// 上游 `alertMark`；JSON 时间字段与 Go `time.Time` 一样用 RFC3339 字符串序列化。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertMark {
    pub at_unix: i64,
    pub until_unix: Option<i64>,
    pub usable_unix: Option<i64>,
}

impl Serialize for AlertMark {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = BTreeMap::new();
        map.insert("at", format_rfc3339_ns(self.at_unix * 1_000_000_000));
        if let Some(u) = self.until_unix {
            map.insert("until", format_rfc3339_ns(u * 1_000_000_000));
        }
        if let Some(u) = self.usable_unix {
            map.insert("usable", format_rfc3339_ns(u * 1_000_000_000));
        }
        map.serialize(s)
    }
}

impl<'de> Deserialize<'de> for AlertMark {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let obj = serde_json::Map::<String, Value>::deserialize(d)?;
        let at_str = obj
            .get("at")
            .and_then(Value::as_str)
            .ok_or_else(|| serde::de::Error::custom("alertMark missing string field at"))?;
        let at_ns = parse_rfc3339_ns(at_str)
            .ok_or_else(|| serde::de::Error::custom("alertMark invalid RFC3339 at"))?;
        let opt_time = |key: &str| -> Result<Option<i64>, D::Error> {
            match obj.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(s)) => {
                    let ns = parse_rfc3339_ns(s)
                        .ok_or_else(|| serde::de::Error::custom("alertMark invalid time field"))?;
                    Ok(Some(ns.div_euclid(1_000_000_000)))
                }
                _ => Err(serde::de::Error::custom("alertMark time field must be string")),
            }
        };
        Ok(AlertMark {
            at_unix: at_ns.div_euclid(1_000_000_000),
            until_unix: opt_time("until")?,
            usable_unix: opt_time("usable")?,
        })
    }
}

pub type AlertMarks = BTreeMap<String, AlertMark>;

pub fn alert_prefix(provider: &str, user: &str) -> String {
    format!("{provider}|{user}|")
}

/// 上游 `sameRun(was, now, alertSameRun)`：两次 reset 时间都在允许偏差内（或都没有 reset）视为同一轮窗口。
pub fn same_run(was: Option<i64>, now: Option<i64>, tolerance_secs: i64) -> bool {
    match (was, now) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            let d = (a - b).abs();
            d < tolerance_secs
        }
        _ => false,
    }
}

/// 上游 `toldAside`：`pool` 的 7 天周窗口或配额组（`group`）即使 aside 也要告知。
pub fn told_aside(aside: bool, pool: &str, span_secs: i64, group: bool) -> bool {
    (pool != "" && span_secs == 7 * 24 * 3600) || group || !aside
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AlertWindow {
    pub name: String,
    pub model: String,
    pub used: f64,
    pub alert_at: i64,
    pub resets_at: Option<i64>,
    pub reset_secs: i64,
    pub span_secs: i64,
    pub aside: bool,
    pub pool: String,
    pub group: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuotaAlertAccount {
    pub provider: String,
    pub name: String,
    pub user: String,
    pub balance: String,
    pub error: String,
    pub as_of: Option<i64>,
    pub windows: Vec<AlertWindow>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuotaAlert {
    pub provider: String,
    pub name: String,
    pub user: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub window: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub group: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub balance: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// 上游 `BalanceNumber`：拒绝含 `%` 文本；取第一个 `[-+]?\d[\d,]*(\.\d+)?` 数，去逗号解析；
/// 数字后紧邻（去空白后）`k`/`K` 乘 1000、`M` 乘 1,000,000；非有限或负数返回 `(n, false)`。
pub fn balance_number(s: &str) -> (f64, bool) {
    if s.contains('%') {
        return (0.0, false);
    }
    let chars: Vec<char> = s.chars().collect();
    let n = chars.len();
    let mut i = 0usize;
    while i < n {
        let start = i;
        if chars[i] == '-' {
            i += 1;
        }
        if i < n && chars[i].is_ascii_digit() {
            while i < n && (chars[i].is_ascii_digit() || chars[i] == ',') {
                i += 1;
            }
            if i < n && chars[i] == '.' {
                i += 1;
                while i < n && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let token: String = chars[start..i].iter().collect();
            let cleaned: String = token.chars().filter(|c| *c != ',').collect();
            let Ok(mut val) = cleaned.parse::<f64>() else {
                i = start + 1;
                continue;
            };
            let rest: String = chars[i..].iter().collect();
            let trimmed = rest.trim_start();
            if trimmed.starts_with('k') || trimmed.starts_with('K') {
                val *= 1_000.0;
            } else if trimmed.starts_with('M') {
                val *= 1_000_000.0;
            }
            let ok = val.is_finite() && val >= 0.0;
            return (val, ok);
        }
        i = start + 1;
    }
    (0.0, false)
}

/// 上游 `dueAlerts` 完整逻辑（窗口按传入列表已折叠同一池子窗口处理）：就地更新 `marks` 并返回本轮应弹出的告警。
pub fn due_alerts(
    qs: &[QuotaAlertAccount],
    marks: &mut AlertMarks,
    pct: i64,
    bal: f64,
    now: i64,
) -> Vec<QuotaAlert> {
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for q in qs {
        let prefix = alert_prefix(&q.provider, &q.user);
        if !q.error.is_empty() || q.as_of.is_some() {
            for k in marks.keys() {
                if k.starts_with(&prefix) {
                    seen.insert(k.clone());
                }
            }
            continue;
        }
        for w in &q.windows {
            if w.aside && !told_aside(w.aside, &w.pool, w.span_secs, w.group) {
                continue;
            }
            let key = format!("{prefix}w|{}|{}", w.name, w.model);
            seen.insert(key.clone());
            let resets = w
                .resets_at
                .or_else(|| if w.reset_secs > 0 { Some(now + w.reset_secs) } else { None });
            let at = if w.alert_at > 0 { w.alert_at } else { pct };
            if at <= 0 || w.used < at as f64 {
                marks.remove(&key);
                continue;
            }
            if marks
                .get(&key)
                .map(|m| same_run(m.until_unix, resets, ALERT_SAME_RUN_SECS))
                .unwrap_or(false)
            {
                continue;
            }
            marks.insert(
                key,
                AlertMark {
                    at_unix: now,
                    until_unix: resets,
                    usable_unix: None,
                },
            );
            out.push(QuotaAlert {
                provider: q.provider.clone(),
                name: q.name.clone(),
                user: q.user.clone(),
                window: w.name.clone(),
                group: w.group,
                used: Some(w.used),
                resets_at: resets.map(|r| format_rfc3339_ns(r * 1_000_000_000)),
                balance: String::new(),
                kind: String::new(),
            });
        }
    }

    // 余额按账户折叠（同一账户多个 key 读到同一余额只报一次）
    let mut folded_accounts: HashSet<String> = HashSet::new();
    for q in qs {
        let fold_key = format!("{}\u{1}{}", q.provider, q.user.to_lowercase());
        let prefix = alert_prefix(&q.provider, &q.user);
        let key = format!("{prefix}b");
        if !folded_accounts.insert(fold_key) {
            continue;
        }
        if q.balance.is_empty() || !q.error.is_empty() {
            continue;
        }
        seen.insert(key.clone());
        let (n, ok) = balance_number(&q.balance);
        if !ok || q.as_of.is_some() {
            continue;
        }
        if bal <= 0.0 || n > bal {
            marks.remove(&key);
            continue;
        }
        if marks.contains_key(&key) {
            continue;
        }
        marks.insert(
            key,
            AlertMark {
                at_unix: now,
                until_unix: None,
                usable_unix: None,
            },
        );
        out.push(QuotaAlert {
            provider: q.provider.clone(),
            name: q.name.clone(),
            user: q.user.clone(),
            window: String::new(),
            group: false,
            used: None,
            resets_at: None,
            balance: q.balance.clone(),
            kind: String::new(),
        });
    }

    marks.retain(|k, m| seen.contains(k) || now - m.at_unix <= ALERT_KEEP_SECS);
    out
}

fn account_from_read_marks_json(bytes: &[u8]) -> Option<AlertMarks> {
    let v: Value = serde_json::from_slice(bytes).ok()?;
    let obj = v.as_object()?;
    let mut out = AlertMarks::new();
    for (k, val) in obj {
        let mark: AlertMark = serde_json::from_value(val.clone()).ok()?;
        out.insert(k.clone(), mark);
    }
    Some(out)
}

/// 上游 `readAlertMarks`/`readCheckinMarks`：返回 `(marks, known)`。
/// 文件不存在 → `(空, true)`；文件存在但不可读/JSON 损坏/结构非法/`null` → `(空, false)`（未知而非未提醒）。
pub fn read_alert_marks_file(path: &Path) -> (AlertMarks, bool) {
    match std::fs::read(path) {
        Ok(b) => match account_from_read_marks_json(&b) {
            Some(m) => (m, true),
            None => (AlertMarks::new(), false),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (AlertMarks::new(), true),
        Err(_) => (AlertMarks::new(), false),
    }
}

pub fn write_alert_marks_file(path: &Path, marks: &AlertMarks) -> Result<(), LedgerError> {
    let bytes = serde_json::to_vec(marks)?;
    atomic_write_bytes(path, &bytes)?;
    Ok(())
}

/// 文件后端配额/余额告警一轮：跨进程锁文件 `<path>.lock` 保护读-改-写，原子写 `usage-alerts.json`。
pub fn check_quota_alerts_file(
    dir: &Path,
    qs: &[QuotaAlertAccount],
    pct: i64,
    bal: f64,
    now: i64,
) -> Result<Vec<QuotaAlert>, LedgerError> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join("usage-alerts.json");
    let _lock = super::acquire_file_lock(&dir.join("usage-alerts.json.lock"), 10_000)?;
    let mut marks = read_alert_marks_file(&path).0;
    let alerts = due_alerts(qs, &mut marks, pct, bal, now);
    write_alert_marks_file(&path, &marks)?;
    Ok(alerts)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CheckinAlert {
    pub provider: String,
    pub name: String,
    pub user: String,
    pub outcome: String,
    pub reason: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub account: String,
}

#[derive(Clone, Debug)]
pub struct CheckinCandidate {
    pub mark_key: String,
    pub alert: CheckinAlert,
    /// 是否有该条签到记录（上游在 `recs` 里：参与 settle 判断是否已恢复或过期清理）。
    pub record_present: bool,
    /// 上游 `r.toTell(now)`：该记录当前是否属于 `due`（待提醒的签到失败/异常）子集。
    /// 已成功签到的记录 `record_present=true, due_to_tell=false, worked_since_mark=true`，只会清标记而绝不在本轮弹窗。
    pub due_to_tell: bool,
    /// 自上次告警 `m.at` 以来是否已成功签到（上游 `r.workedSince(m.At)`）→ 清除标记，允许下次失败再提醒。
    pub worked_since_mark: bool,
    /// 签到历史文件当前是否不可读（上游 `unread[...]`）：不可读时不因未找到记录而清理标记。
    pub file_unread: bool,
}

fn settle_checkin_marks(
    marks: &mut AlertMarks,
    candidates: &[CheckinCandidate],
    now: i64,
) -> bool {
    let by_key: HashMap<&str, &CheckinCandidate> = candidates
        .iter()
        .map(|c| (c.mark_key.as_str(), c))
        .collect();
    let before = marks.len();
    let keys: Vec<String> = marks.keys().cloned().collect();
    for k in keys {
        let Some(m) = marks.get(&k).cloned() else {
            continue;
        };
        match by_key.get(k.as_str()) {
            Some(c) if c.record_present && c.worked_since_mark => {
                marks.remove(&k);
            }
            Some(c) if c.record_present => {}
            Some(c) if c.file_unread => {}
            _ if now - m.at_unix > ALERT_KEEP_SECS => {
                marks.remove(&k);
            }
            _ => {}
        }
    }
    marks.len() != before
}

/// 上游 `checkinAlerts.look` + `tellCheckins` 核心落盘去重（不含 30s gather 攒批延迟——同步一轮直接出结果）：
/// - `checkin-alerts.json` 损坏（`known=false`）→ **返回 0 条告警、不写文件**（上游：“a mark lost would tell every failure again”）；
/// - 进程重启后新开实例重读同一文件 → 已标记告警不再弹出；
/// - 加锁后二次重读标记，避免两个 magpie 进程同时把同一条通知各发一遍。
pub fn check_checkin_alerts_file(
    dir: &Path,
    candidates: &[CheckinCandidate],
    now: i64,
) -> Result<Vec<CheckinAlert>, LedgerError> {
    std::fs::create_dir_all(dir)?;
    let path: PathBuf = dir.join("checkin-alerts.json");
    let (mut marks, known) = read_alert_marks_file(&path);
    if !known {
        return Ok(Vec::new());
    }
    let settled = settle_checkin_marks(&mut marks, candidates, now);
    let to_tell: Vec<&CheckinCandidate> = candidates
        .iter()
        .filter(|c| c.record_present && c.due_to_tell && !marks.contains_key(&c.mark_key))
        .collect();
    if to_tell.is_empty() && !settled {
        return Ok(Vec::new());
    }

    let _lock = super::acquire_file_lock(&dir.join("checkin-alerts.json.lock"), 10_000)?;
    // 锁内重读（上游 `tellCheckins` 346 行），二次过滤其它进程刚写过的标记
    let (mut locked_marks, still_known) = read_alert_marks_file(&path);
    if !still_known {
        return Ok(Vec::new());
    }
    settle_checkin_marks(&mut locked_marks, candidates, now);
    let mut out = Vec::new();
    let mut changed = false;
    for c in to_tell {
        if locked_marks.contains_key(&c.mark_key) {
            continue;
        }
        locked_marks.insert(
            c.mark_key.clone(),
            AlertMark {
                at_unix: now,
                until_unix: None,
                usable_unix: None,
            },
        );
        changed = true;
        out.push(c.alert.clone());
    }
    if changed || settled {
        // 将首次读时已 settle 的非冲突标记合并（上游一次以锁内 marks 为准）
        write_alert_marks_file(&path, &locked_marks)?;
    }
    Ok(out)
}

pub fn create_alert_tables(conn: &Connection) -> Result<(), LedgerError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS alert_marks (
            kind TEXT NOT NULL,
            mark_key TEXT NOT NULL,
            at_unix INTEGER NOT NULL,
            until_unix INTEGER,
            usable_unix INTEGER,
            PRIMARY KEY (kind, mark_key)
        );",
    )?;
    Ok(())
}

fn load_marks_db(conn: &Connection, kind: &str) -> Result<AlertMarks, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT mark_key, at_unix, until_unix, usable_unix FROM alert_marks WHERE kind = ?1 ORDER BY mark_key",
    )?;
    let rows = stmt.query_map(params![kind], |r| {
        Ok((
            r.get::<_, String>(0)?,
            AlertMark {
                at_unix: r.get(1)?,
                until_unix: r.get(2)?,
                usable_unix: r.get(3)?,
            },
        ))
    })?;
    let mut out = AlertMarks::new();
    for row in rows {
        let (k, m) = row?;
        out.insert(k, m);
    }
    Ok(out)
}

fn save_marks_db(conn: &Connection, kind: &str, marks: &AlertMarks) -> Result<(), LedgerError> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM alert_marks WHERE kind = ?1", params![kind])?;
    {
        let mut stmt = tx.prepare(
            "INSERT INTO alert_marks (kind, mark_key, at_unix, until_unix, usable_unix) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for (k, m) in marks {
            stmt.execute(params![kind, k, m.at_unix, m.until_unix, m.usable_unix])?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn check_quota_alerts_db(
    conn: &Connection,
    qs: &[QuotaAlertAccount],
    pct: i64,
    bal: f64,
    now: i64,
) -> Result<Vec<QuotaAlert>, LedgerError> {
    let mut marks = load_marks_db(conn, "usage")?;
    let alerts = due_alerts(qs, &mut marks, pct, bal, now);
    save_marks_db(conn, "usage", &marks)?;
    Ok(alerts)
}

pub fn check_checkin_alerts_db(
    conn: &Connection,
    candidates: &[CheckinCandidate],
    now: i64,
) -> Result<Vec<CheckinAlert>, LedgerError> {
    let mut marks = load_marks_db(conn, "checkin")?;
    let settled = settle_checkin_marks(&mut marks, candidates, now);
    let mut out = Vec::new();
    for c in candidates {
        if !c.record_present || !c.due_to_tell || marks.contains_key(&c.mark_key) {
            continue;
        }
        marks.insert(
            c.mark_key.clone(),
            AlertMark {
                at_unix: now,
                until_unix: None,
                usable_unix: None,
            },
        );
        out.push(c.alert.clone());
    }
    if !out.is_empty() || settled {
        save_marks_db(conn, "checkin", &marks)?;
    }
    Ok(out)
}

/// 便捷导出：`usage-alerts.json` 与 SQLite `alert_marks` 互转 JSON 对象。
pub fn marks_to_json_object(marks: &AlertMarks) -> Value {
    let mut m = Map::new();
    for (k, v) in marks {
        m.insert(k.clone(), json!(v));
    }
    Value::Object(m)
}
