//! 配额/余额历史曲线与“无新读数原因”区间（COMP-23 子任务 2）。
//!
//! 上游母本（Magpie 固定 SHA）：
//! - `internal/provider/quota_history.go`：`quotaHistKey = provider + "|" + lower(user)`、
//!   `quotaHistKept = 45d`、`quotaHistMax = 6000`、`quotaHistGap = 5m`、`quotaHistSame = 30s`、
//!   `quotaHistSlack = 5m`、`QuotaPoint{at,left,start,resetsAt,limit}`、`addPoint` 折叠规则、
//!   `pointOf`（`left = round(clamp(0,100,100-used)*100)/100`）、缓存/旧读数（`AsOf != nil`）不作新点入库。
//! - `internal/provider/quota_misses.go`：`quotaMissJoin = 1h`、`quotaMissWhy = 300` runes 截断加 `…`、
//!   `quotaMissHeld = 10m`、`quotaMissMax = 400`、同 `(why, held)` 且间隔 ≤1h 合并且 `now >= last.To` 才合并、
//!   `now < last.To` 丢弃、`missOf` 四分支（失败原因、`AsOf` held、`Error` deferred 空 why 非 miss、`ReadAt` 超 10m held）。
//! - `internal/provider/quota_last.go`：`readDeferred` 7 个哨兵错误子串。
//!
//! 诚实性硬契约：
//! - `quota_history` 与 `balance_history` 表只存真实实测点（`source = "live"`）；拉取失败、缓存沿用、
//!   旧读数一律**不写入**实测点表，只记入 `quota_misses` 区间。
//! - 曲线 API（`get_quota_history`）对每个采样/区间显式标注 `source: "live"`（实测点）或
//!   `source: "cache"`（断网/失败/旧值沿用区间，并携带非空 `reason` 失败原因字段与 `asOf` 上次实测时间），
//!   绝不把缓存区间伪装成实时成功。

use rusqlite::{params, Connection};
use serde_json::{json, Map, Value};

use super::params::RawQuery;
use super::{format_rfc3339_ns, refuse_held_reply, write_error_reply, CallerIdentity, HttpReply, LedgerError};

pub const QUOTA_HIST_KEPT_SECS: i64 = 45 * 24 * 3600;
pub const QUOTA_HIST_MAX: usize = 6000;
pub const QUOTA_HIST_GAP_SECS: i64 = 5 * 60;
pub const QUOTA_HIST_SAME_SECS: i64 = 30;
pub const QUOTA_HIST_SLACK_SECS: i64 = 5 * 60;

pub const QUOTA_MISS_JOIN_SECS: i64 = 3600;
pub const QUOTA_MISS_WHY_RUNES: usize = 300;
pub const QUOTA_MISS_HELD_SECS: i64 = 600;
pub const QUOTA_MISS_MAX: usize = 400;

const READ_DEFERRED_SENTINELS: [&str; 7] = [
    "not read yet: magpie reads allowances only when you ask (Settings › Usage)",
    "not read yet: magpie reads Claude's usage by running Claude Code's /usage",
    "not read yet: refresh this account's card to have Claude Code's /usage read it",
    "not read yet: this subscription is switched off in magpie, so nothing is read for it",
    "not read yet: magpie reads allowances only when you ask (for agy-cli, refresh the account)",
    "not read yet: magpie reads allowances only when you ask (for agy, refresh this account)",
    "not read yet: this balance is asked less often (Read balance every, or slowed after a 429)",
];

/// 上游 `readDeferred`：错误串包含任一 deferred 哨兵子串即视为“本轮按计划没拉”（不记缺失原因区间）。
pub fn is_read_deferred(err: &str) -> bool {
    READ_DEFERRED_SENTINELS.iter().any(|s| err.contains(s))
}

/// 上游 `quotaHistKey(provider, user)`：`provider + "|" + strings.ToLower(user)`（Unicode 小写）。
pub fn quota_hist_key(provider: &str, user: &str) -> String {
    format!("{}|{}", provider, user.to_lowercase())
}

/// 上游 `clipWhy`：trim 后按 rune 截 300 字 + `"…"`（仅当超过 300 runes）。
pub fn clip_why(s: &str) -> String {
    let t = s.trim();
    let chars: Vec<char> = t.chars().collect();
    if chars.len() > QUOTA_MISS_WHY_RUNES {
        let head: String = chars[..QUOTA_MISS_WHY_RUNES].iter().collect();
        format!("{head}…")
    } else {
        t.to_string()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MissDecision {
    pub why: String,
    pub held_unix: Option<i64>,
    pub is_miss: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuotaInput {
    pub provider: String,
    pub user: String,
    pub error: String,
    pub read_error: String,
    pub read_deferred: bool,
    /// 读数实际读取时间（unix 秒）；`None` 视为 `now`。
    pub read_at: Option<i64>,
    /// 缓存卡片沿用时间（上游 `AsOf`）：非空表示这不是本轮新读数。
    pub as_of: Option<i64>,
    pub windows: Vec<QuotaWindowInput>,
    pub balance: Option<f64>,
    pub balance_limit: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuotaWindowInput {
    pub name: String,
    pub line_name: String,
    pub used: f64,
    pub resets_at: Option<i64>,
    pub reset_secs: i64,
    pub limit: f64,
    pub unlimited: bool,
    pub text: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuotaPointInput {
    pub at_unix: i64,
    pub left: f64,
    pub start_unix: Option<i64>,
    pub resets_at: Option<i64>,
    pub limit: f64,
}

/// 上游 `missOf(q, now)` 精确四分支（时间参数均为 unix 秒）。
pub fn miss_of(q: &QuotaInput, now: i64) -> MissDecision {
    if q.provider.is_empty() {
        return MissDecision {
            why: String::new(),
            held_unix: None,
            is_miss: false,
        };
    }
    let failed = if !q.read_error.is_empty() {
        q.read_error.as_str()
    } else {
        q.error.as_str()
    };
    if !failed.is_empty() && !q.read_deferred && !is_read_deferred(failed) {
        return MissDecision {
            why: clip_why(failed),
            held_unix: None,
            is_miss: true,
        };
    }
    if let Some(as_of) = q.as_of {
        return MissDecision {
            why: String::new(),
            held_unix: Some(as_of),
            is_miss: true,
        };
    }
    if !q.error.is_empty() {
        // nothing read, nothing kept: no line to say it of
        return MissDecision {
            why: String::new(),
            held_unix: None,
            is_miss: false,
        };
    }
    if let Some(read_at) = q.read_at {
        if now - read_at > QUOTA_MISS_HELD_SECS {
            return MissDecision {
                why: String::new(),
                held_unix: Some(read_at),
                is_miss: true,
            };
        }
    }
    MissDecision {
        why: String::new(),
        held_unix: None,
        is_miss: false,
    }
}

pub fn same_miss_at(a: Option<i64>, b: Option<i64>) -> bool {
    a == b
}

/// 上游 `pointOf`：把窗口读数转为 `QuotaPoint`；不可绘制（无限、纯文本、缺名、NaN）返回 `None`。
pub fn point_of(w: &QuotaWindowInput, at_unix: i64, now: i64) -> Option<QuotaPointInput> {
    let name = if w.line_name.is_empty() {
        w.name.as_str()
    } else {
        w.line_name.as_str()
    };
    if w.unlimited || w.text || name.is_empty() || w.used.is_nan() {
        return None;
    }
    let left = ((100.0 - w.used).clamp(0.0, 100.0) * 100.0).round() / 100.0;
    let reset = w
        .resets_at
        .or_else(|| if w.reset_secs > 0 { Some(now + w.reset_secs) } else { None });
    let limit = if reset.is_none() && w.limit > 0.0 && w.limit.is_finite() {
        w.limit
    } else {
        0.0
    };
    Some(QuotaPointInput {
        at_unix,
        left,
        start_unix: None,
        resets_at: reset,
        limit,
    })
}

fn same_point(a: &QuotaPointInput, b: &QuotaPointInput) -> bool {
    a.at_unix == b.at_unix
        && (a.left - b.left).abs() < 1e-12
        && a.start_unix == b.start_unix
        && a.resets_at == b.resets_at
        && (a.limit - b.limit).abs() < 1e-12
}

/// 上游 `newCycle(a, b)`（slack = 5m）。
pub fn new_cycle(a: &QuotaPointInput, b: &QuotaPointInput) -> bool {
    if a.resets_at.is_none() && b.resets_at.is_none() {
        return b.left > a.left + 5.0;
    }
    let (Some(ra), Some(rb)) = (a.resets_at, b.resets_at) else {
        return true;
    };
    if ra <= b.at_unix && !(rb > b.at_unix && (rb - ra).abs() <= QUOTA_HIST_SLACK_SECS) {
        return true;
    }
    let moved = rb - ra;
    let dt = b.at_unix - a.at_unix;
    let rolling = moved > 0 && (moved - dt).abs() <= QUOTA_HIST_SLACK_SECS;
    if !rolling && moved.abs() <= QUOTA_HIST_SLACK_SECS && b.left > a.left + 5.0 {
        return true;
    }
    moved > dt + QUOTA_HIST_SLACK_SECS || moved < -QUOTA_HIST_SLACK_SECS
}

pub fn blip(a: &QuotaPointInput, b: &QuotaPointInput, c: &QuotaPointInput) -> bool {
    let (Some(ra), Some(_)) = (a.resets_at, c.resets_at) else {
        return false;
    };
    if let Some(rb) = b.resets_at {
        if (rb - ra).abs() > QUOTA_HIST_SLACK_SECS {
            return false;
        }
    } else {
        // upstream: b.ResetsAt != nil && ... false when nil -> allowed
    }
    new_cycle(a, b) && !new_cycle(a, c)
}

/// 上游 `addPoint(pts, n)`：就地更新序列并返回是否变化。
pub fn add_point_in_place(pts: &mut Vec<QuotaPointInput>, n: QuotaPointInput) -> bool {
    let orig = pts.clone();
    let k = pts.len();
    if k > 0 && n.at_unix <= pts[k - 1].at_unix {
        return false;
    }
    if k >= 2 && blip(&pts[k - 2], &pts[k - 1], &n) {
        pts.truncate(k - 1);
    }
    let k2 = pts.len();
    if k2 >= 2 {
        let (p1, p2) = (pts[k2 - 2].clone(), pts[k2 - 1].clone());
        if !new_cycle(&p1, &p2) && !new_cycle(&p2, &n) && !new_cycle(&p1, &n) {
            let flat = (n.left - p2.left).abs() < 0.05
                && (p2.left - p1.left).abs() < 0.05
                && (n.limit - p2.limit).abs() < 1e-12
                && (p2.limit - p1.limit).abs() < 1e-12;
            if flat || n.at_unix - p1.at_unix < QUOTA_HIST_GAP_SECS {
                if let Some(last) = pts.last_mut() {
                    *last = n;
                }
                return pts != &orig;
            }
        }
    }
    if k2 >= 1 && n.at_unix - pts[k2 - 1].at_unix < QUOTA_HIST_SAME_SECS {
        if !new_cycle(&pts[k2 - 1].clone(), &n) {
            if let Some(last) = pts.last_mut() {
                *last = n;
            }
            return pts != &orig;
        }
    }
    pts.push(n);
    pts != &orig
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuotaMiss {
    pub from_unix: i64,
    pub to_unix: i64,
    pub why: String,
    pub held_unix: Option<i64>,
}

impl QuotaMiss {
    pub fn to_upstream_json(&self) -> Value {
        let mut m = Map::new();
        m.insert(
            "from".to_string(),
            json!(format_rfc3339_ns(self.from_unix * 1_000_000_000)),
        );
        m.insert(
            "to".to_string(),
            json!(format_rfc3339_ns(self.to_unix * 1_000_000_000)),
        );
        if !self.why.is_empty() {
            m.insert("why".to_string(), json!(self.why));
        }
        if let Some(h) = self.held_unix {
            m.insert(
                "held".to_string(),
                json!(format_rfc3339_ns(h * 1_000_000_000)),
            );
        }
        Value::Object(m)
    }
}

pub fn create_history_tables(conn: &Connection) -> Result<(), LedgerError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS quota_history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            account_key TEXT NOT NULL,
            provider TEXT NOT NULL,
            user TEXT NOT NULL,
            window_key TEXT NOT NULL,
            at_unix INTEGER NOT NULL,
            left_val REAL NOT NULL,
            start_unix INTEGER,
            resets_at INTEGER,
            limit_val REAL NOT NULL DEFAULT 0,
            source TEXT NOT NULL DEFAULT 'live'
        );
        CREATE INDEX IF NOT EXISTS idx_quota_hist_lookup
            ON quota_history (account_key, window_key, at_unix);

        CREATE TABLE IF NOT EXISTS balance_history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            account_key TEXT NOT NULL,
            provider TEXT NOT NULL,
            user TEXT NOT NULL,
            at_unix INTEGER NOT NULL,
            value REAL NOT NULL,
            limit_val REAL,
            source TEXT NOT NULL DEFAULT 'live'
        );
        CREATE INDEX IF NOT EXISTS idx_balance_hist_lookup
            ON balance_history (account_key, at_unix);

        CREATE TABLE IF NOT EXISTS quota_misses (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            account_key TEXT NOT NULL,
            provider TEXT NOT NULL,
            user TEXT NOT NULL,
            from_unix INTEGER NOT NULL,
            to_unix INTEGER NOT NULL,
            why TEXT NOT NULL DEFAULT '',
            held_unix INTEGER
        );
        CREATE INDEX IF NOT EXISTS idx_quota_misses_lookup
            ON quota_misses (account_key, from_unix, to_unix);
        ",
    )?;
    Ok(())
}

fn load_window_points(
    conn: &Connection,
    account_key: &str,
    window_key: &str,
) -> Result<Vec<QuotaPointInput>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT at_unix, left_val, start_unix, resets_at, limit_val FROM quota_history
         WHERE account_key = ?1 AND window_key = ?2 ORDER BY at_unix ASC",
    )?;
    let rows = stmt.query_map(params![account_key, window_key], |r| {
        Ok(QuotaPointInput {
            at_unix: r.get(0)?,
            left: r.get(1)?,
            start_unix: r.get(2)?,
            resets_at: r.get(3)?,
            limit: r.get(4)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn persist_window_points(
    conn: &Connection,
    provider: &str,
    user: &str,
    window_key: &str,
    before: &[QuotaPointInput],
    after: &[QuotaPointInput],
) -> Result<(), LedgerError> {
    let mut first_diff = 0usize;
    while first_diff < before.len()
        && first_diff < after.len()
        && same_point(&before[first_diff], &after[first_diff])
    {
        first_diff += 1;
    }
    if first_diff == before.len() && before.len() == after.len() {
        return Ok(());
    }
    let cutoff = after
        .get(first_diff)
        .map(|p| p.at_unix)
        .or_else(|| before.get(first_diff).map(|p| p.at_unix))
        .unwrap_or(i64::MIN);
    let account_key = quota_hist_key(provider, user);
    conn.execute(
        "DELETE FROM quota_history WHERE account_key = ?1 AND window_key = ?2 AND at_unix >= ?3",
        params![account_key, window_key, cutoff],
    )?;
    for p in &after[first_diff.min(after.len())..] {
        insert_quota_point_row(conn, &account_key, provider, user, window_key, p)?;
    }
    Ok(())
}

fn insert_quota_point_row(
    conn: &Connection,
    account_key: &str,
    provider: &str,
    user: &str,
    window_key: &str,
    p: &QuotaPointInput,
) -> Result<(), LedgerError> {
    conn.execute(
        "INSERT INTO quota_history (account_key, provider, user, window_key, at_unix, left_val, start_unix, resets_at, limit_val, source)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'live')",
        params![
            account_key,
            provider,
            user,
            window_key,
            p.at_unix,
            p.left,
            p.start_unix,
            p.resets_at,
            p.limit
        ],
    )?;
    Ok(())
}

fn prune_window_series(
    conn: &Connection,
    account_key: &str,
    window_key: &str,
    now: i64,
) -> Result<(), LedgerError> {
    let cut = now - QUOTA_HIST_KEPT_SECS;
    conn.execute(
        "DELETE FROM quota_history WHERE account_key = ?1 AND window_key = ?2 AND at_unix < ?3",
        params![account_key, window_key, cut],
    )?;
    conn.execute(
        "DELETE FROM quota_history WHERE account_key = ?1 AND window_key = ?2 AND id NOT IN (
            SELECT id FROM quota_history WHERE account_key = ?1 AND window_key = ?2
            ORDER BY at_unix DESC, id DESC LIMIT ?3
        )",
        params![account_key, window_key, QUOTA_HIST_MAX as i64],
    )?;
    Ok(())
}

fn prune_balance_series(
    conn: &Connection,
    account_key: &str,
    now: i64,
) -> Result<(), LedgerError> {
    let cut = now - QUOTA_HIST_KEPT_SECS;
    conn.execute(
        "DELETE FROM balance_history WHERE account_key = ?1 AND at_unix < ?2",
        params![account_key, cut],
    )?;
    conn.execute(
        "DELETE FROM balance_history WHERE account_key = ?1 AND id NOT IN (
            SELECT id FROM balance_history WHERE account_key = ?1
            ORDER BY at_unix DESC, id DESC LIMIT ?2
        )",
        params![account_key, QUOTA_HIST_MAX as i64],
    )?;
    Ok(())
}

fn note_quota_miss(
    conn: &Connection,
    q: &QuotaInput,
    m: &MissDecision,
    now: i64,
) -> Result<bool, LedgerError> {
    if !m.is_miss {
        return Ok(false);
    }
    let account_key = quota_hist_key(&q.provider, &q.user);
    let last: Option<QuotaMiss> = conn
        .query_row(
            "SELECT from_unix, to_unix, why, held_unix FROM quota_misses
             WHERE account_key = ?1 ORDER BY id DESC LIMIT 1",
            params![account_key],
            |r| {
                Ok(QuotaMiss {
                    from_unix: r.get(0)?,
                    to_unix: r.get(1)?,
                    why: r.get(2)?,
                    held_unix: r.get(3)?,
                })
            },
        )
        .ok();

    if let Some(mut last_m) = last {
        if last_m.why == m.why
            && same_miss_at(last_m.held_unix, m.held_unix)
            && now >= last_m.to_unix
            && now - last_m.to_unix <= QUOTA_MISS_JOIN_SECS
        {
            last_m.to_unix = now;
            conn.execute(
                "UPDATE quota_misses SET to_unix = ?1 WHERE id = (
                    SELECT id FROM quota_misses WHERE account_key = ?2 ORDER BY id DESC LIMIT 1
                )",
                params![now, account_key],
            )?;
        } else if now < last_m.to_unix {
            // not after what is kept
            return Ok(false);
        } else {
            conn.execute(
                "INSERT INTO quota_misses (account_key, provider, user, from_unix, to_unix, why, held_unix)
                 VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?6)",
                params![account_key, q.provider, q.user, now, m.why, m.held_unix],
            )?;
        }
    } else {
        conn.execute(
            "INSERT INTO quota_misses (account_key, provider, user, from_unix, to_unix, why, held_unix)
             VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?6)",
            params![account_key, q.provider, q.user, now, m.why, m.held_unix],
        )?;
    }

    // 上游 `writeQuotaMisses` 清理：`to < now - 45d` 丢弃，每账户最多留 `quotaMissMax` 段
    conn.execute(
        "DELETE FROM quota_misses WHERE account_key = ?1 AND to_unix < ?2",
        params![account_key, now - QUOTA_HIST_KEPT_SECS],
    )?;
    conn.execute(
        "DELETE FROM quota_misses WHERE account_key = ?1 AND id NOT IN (
            SELECT id FROM quota_misses WHERE account_key = ?1 ORDER BY from_unix DESC, id DESC LIMIT ?2
        )",
        params![account_key, QUOTA_MISS_MAX as i64],
    )?;
    Ok(true)
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecordHistoryOutcome {
    pub recorded_live_points: usize,
    pub miss_noted: bool,
    pub skipped_as_stale_or_failed: bool,
}

/// 上游 `noteQuotaHistory` 的单账户等价 + 余额曲线：
/// - `miss_of(q, now).is_miss` 为 true（失败 / `as_of` 旧读数 / `read_at` 超 10m）→ **不写实测点**，只记 `quota_misses`；
/// - deferred 空错（`!is_miss` 但 `error != ""`）→ 既不写实测点也不记 miss 区间（无新信息）；
/// - 全新实测读数 → 写入 `quota_history`（`source='live'`）与 `balance_history`（`source='live'`），
///   遵循 `addPoint` 折叠规则与 45 天 / 6000 点保留上限。
pub fn record_quota_observation(
    conn: &Connection,
    q: &QuotaInput,
    now: i64,
) -> Result<RecordHistoryOutcome, LedgerError> {
    let tx = conn.unchecked_transaction()?;
    let decision = miss_of(q, now);
    let account_key = quota_hist_key(&q.provider, &q.user);

    if decision.is_miss {
        let noted = note_quota_miss(&tx, q, &decision, now)?;
        tx.commit()?;
        return Ok(RecordHistoryOutcome {
            recorded_live_points: 0,
            miss_noted: noted,
            skipped_as_stale_or_failed: true,
        });
    }

    // 非 miss：但若 error 非空（如 deferred 没拉取），上游也不把它当新读数画点（`q.Error != ""` 跳过）
    if !q.error.is_empty() || !q.read_error.is_empty() {
        tx.commit()?;
        return Ok(RecordHistoryOutcome {
            recorded_live_points: 0,
            miss_noted: false,
            skipped_as_stale_or_failed: true,
        });
    }

    let at = match q.read_at {
        Some(r) if r <= now => r,
        _ => now,
    };
    let mut wrote = 0usize;
    for w in &q.windows {
        let Some(mut p) = point_of(w, at, now) else {
            continue;
        };
        p.at_unix = at;
        let wkey = if w.line_name.is_empty() {
            &w.name
        } else {
            &w.line_name
        };
        if wkey.is_empty() {
            continue;
        }
        // `pointOf` 返回的 name 由 window_key 表达；line_name 为空但 name 非空时也允许
        if w.line_name.is_empty() && w.name.is_empty() {
            continue;
        }
        let mut series = load_window_points(&tx, &account_key, wkey)?;
        let orig = series.clone();
        let changed = add_point_in_place(&mut series, p.clone());
        if changed {
            persist_window_points(&tx, &q.provider, &q.user, wkey, &orig, &series)?;
            prune_window_series(&tx, &account_key, wkey, now)?;
            wrote += 1;
        }
    }

    if let Some(bal) = q.balance {
        if bal.is_finite() && bal >= 0.0 {
            let last: Option<(i64, f64)> = tx
                .query_row(
                    "SELECT at_unix, value FROM balance_history WHERE account_key = ?1 ORDER BY at_unix DESC, id DESC LIMIT 1",
                    params![account_key],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .ok();
            let should_insert = match last {
                None => true,
                Some((last_at, last_val)) => {
                    // 与上游 addPoint 相同的合并精神：30s 内或同值同限 5m 内替换末点而非堆点；同值且 >=30s 追加形成水平线
                    at > last_at && (at - last_at >= QUOTA_HIST_SAME_SECS || (bal - last_val).abs() > 1e-9)
                }
            };
            if should_insert {
                tx.execute(
                    "INSERT INTO balance_history (account_key, provider, user, at_unix, value, limit_val, source)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'live')",
                    params![account_key, q.provider, q.user, at, bal, q.balance_limit],
                )?;
                wrote += 1;
            }
            prune_balance_series(&tx, &account_key, now)?;
        }
    }

    tx.commit()?;
    Ok(RecordHistoryOutcome {
        recorded_live_points: wrote,
        miss_noted: false,
        skipped_as_stale_or_failed: false,
    })
}

pub fn quota_misses_for(
    conn: &Connection,
    provider: &str,
    user: &str,
) -> Result<Vec<QuotaMiss>, LedgerError> {
    let account_key = quota_hist_key(provider, user);
    let mut stmt = conn.prepare(
        "SELECT from_unix, to_unix, why, held_unix FROM quota_misses
         WHERE account_key = ?1 ORDER BY from_unix ASC, id ASC",
    )?;
    let rows = stmt.query_map(params![account_key], |r| {
        Ok(QuotaMiss {
            from_unix: r.get(0)?,
            to_unix: r.get(1)?,
            why: r.get(2)?,
            held_unix: r.get(3)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn miss_reason_text(m: &QuotaMiss) -> String {
    if !m.why.is_empty() {
        return m.why.clone();
    }
    if let Some(h) = m.held_unix {
        return format!(
            "showing earlier reading held since {}: no fresh reading confirmed in this interval",
            format_rfc3339_ns(h * 1_000_000_000)
        );
    }
    "no new reading made in this interval (magpie not running, asleep, or nothing asked)".to_string()
}

fn find_covering_miss(misses: &[QuotaMiss], at_unix: i64) -> Option<&QuotaMiss> {
    misses
        .iter()
        .filter(|m| at_unix >= m.from_unix && at_unix <= m.to_unix)
        .max_by_key(|m| m.from_unix)
}

/// 点值查询：返回 `{t, value, left?, source: "live"|"cache", reason?, asOf?}`。
/// 处于断网/失败区间内的采样一律 `source: "cache"` 且带非空 `reason` 与 `asOf`，绝不伪装 `live`。
pub fn sample_at(
    conn: &Connection,
    provider: &str,
    user: &str,
    window_key: &str,
    kind: &str,
    at_unix: i64,
) -> Result<Option<Value>, LedgerError> {
    let account_key = quota_hist_key(provider, user);
    let (value, point_at, left_val): (f64, i64, Option<f64>) = if kind == "balance" {
        let row = conn.query_row(
            "SELECT at_unix, value FROM balance_history WHERE account_key = ?1 AND at_unix <= ?2 ORDER BY at_unix DESC, id DESC LIMIT 1",
            params![account_key, at_unix],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)),
        );
        match row {
            Ok((t, v)) => (v, t, None),
            Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
            Err(e) => return Err(LedgerError::Sqlite(e.to_string())),
        }
    } else {
        let row = conn.query_row(
            "SELECT at_unix, left_val FROM quota_history WHERE account_key = ?1 AND window_key = ?2 AND at_unix <= ?3 ORDER BY at_unix DESC, id DESC LIMIT 1",
            params![account_key, window_key, at_unix],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)),
        );
        match row {
            Ok((t, left)) => (left, t, Some(left)),
            Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
            Err(e) => return Err(LedgerError::Sqlite(e.to_string())),
        }
    };

    let misses = quota_misses_for(conn, provider, user)?;
    let mut obj = Map::new();
    obj.insert(
        "t".to_string(),
        json!(format_rfc3339_ns(at_unix.saturating_mul(1_000_000_000))),
    );
    if let Some(l) = left_val {
        obj.insert("left".to_string(), json!(l));
    } else {
        obj.insert("value".to_string(), json!(value));
    }

    // 若采样点恰好就是实测点本身且不在 miss 内 → live；否则若落在 miss 区间 → cache + reason
    if let Some(m) = find_covering_miss(&misses, at_unix) {
        // 实测点本身的时间戳如果恰好等于 from 且此后才有失败，仍优先信任实测点：
        if point_at != at_unix {
            obj.insert("source".to_string(), json!("cache"));
            obj.insert("reason".to_string(), json!(miss_reason_text(m)));
            obj.insert(
                "asOf".to_string(),
                json!(format_rfc3339_ns(point_at.saturating_mul(1_000_000_000))),
            );
            obj.insert(
                "interval".to_string(),
                json!({
                    "from": format_rfc3339_ns(m.from_unix.saturating_mul(1_000_000_000)),
                    "to": format_rfc3339_ns(m.to_unix.saturating_mul(1_000_000_000))
                }),
            );
            return Ok(Some(Value::Object(obj)));
        }
    }
    obj.insert("source".to_string(), json!("live"));
    obj.insert(
        "asOf".to_string(),
        json!(format_rfc3339_ns(point_at.saturating_mul(1_000_000_000))),
    );
    Ok(Some(Value::Object(obj)))
}

/// 实测点列表（全部明确带 `source: "live"`）与缺口区间 `misses`、等间隔诚实时间线 `series`。
pub fn quota_history_bundle(
    conn: &Connection,
    provider: &str,
    user: &str,
    window_key: &str,
    kind: &str,
    since_unix: i64,
    until_unix: i64,
    step_secs: i64,
) -> Result<Value, LedgerError> {
    let account_key = quota_hist_key(provider, user);
    let mut points = Vec::new();
    if kind == "balance" {
        let mut stmt = conn.prepare(
            "SELECT at_unix, value FROM balance_history WHERE account_key = ?1 AND at_unix >= ?2 AND at_unix <= ?3 ORDER BY at_unix ASC",
        )?;
        let rows = stmt.query_map(params![account_key, since_unix, until_unix], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?))
        })?;
        for r in rows {
            let (t, v) = r?;
            points.push(json!({
                "at": format_rfc3339_ns(t.saturating_mul(1_000_000_000)),
                "value": v,
                "source": "live"
            }));
        }
    } else {
        let mut stmt = conn.prepare(
            "SELECT at_unix, left_val, resets_at, limit_val FROM quota_history WHERE account_key = ?1 AND window_key = ?2 AND at_unix >= ?3 AND at_unix <= ?4 ORDER BY at_unix ASC",
        )?;
        let rows = stmt.query_map(
            params![account_key, window_key, since_unix, until_unix],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, f64>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, f64>(3)?,
                ))
            },
        )?;
        for r in rows {
            let (t, left, resets_at, limit) = r?;
            let mut m = Map::new();
            m.insert(
                "at".to_string(),
                json!(format_rfc3339_ns(t.saturating_mul(1_000_000_000))),
            );
            m.insert("left".to_string(), json!(left));
            m.insert("source".to_string(), json!("live"));
            if let Some(ra) = resets_at {
                m.insert(
                    "resetsAt".to_string(),
                    json!(format_rfc3339_ns(ra.saturating_mul(1_000_000_000))),
                );
            }
            if limit > 0.0 {
                m.insert("limit".to_string(), json!(limit));
            }
            points.push(Value::Object(m));
        }
    }

    let all_misses = quota_misses_for(conn, provider, user)?;
    let overlap_misses: Vec<&QuotaMiss> = all_misses
        .iter()
        .filter(|m| m.to_unix >= since_unix && m.from_unix <= until_unix)
        .collect();

    let step = if step_secs > 0 { step_secs } else { 3600 };
    let mut series = Vec::new();
    let mut t = since_unix;
    let mut guard = 0usize;
    while t <= until_unix && guard < 20_000 {
        if let Some(s) = sample_at(conn, provider, user, window_key, kind, t)? {
            series.push(s);
        }
        match t.checked_add(step) {
            Some(next_t) => t = next_t,
            None => break,
        }
        guard += 1;
    }

    Ok(json!({
        "provider": provider,
        "user": user.to_lowercase(),
        "kind": kind,
        "window": window_key,
        "since": format_rfc3339_ns(since_unix.saturating_mul(1_000_000_000)),
        "until": format_rfc3339_ns(until_unix.saturating_mul(1_000_000_000)),
        "points": points,
        "misses": overlap_misses.iter().map(|m| m.to_upstream_json()).collect::<Vec<_>>(),
        "series": series,
    }))
}


/// 上游 `GET /v1/magpie/quotas/history` 的非共享远端 403 文案（`gateway.go` `quotasHistory` 逐字）。
pub const QUOTAS_REFUSED: &str = "magpie's quotas are told to another machine only when magpie is shared on the local network (Settings → Network and sharing → Share on local network) and the request carries its API key (Authorization: Bearer <key> or x-api-key: <key>)";

/// 上游 `heldQuotasOff`（`usage_api.go` 逐字）：未开启 Quotas 授权的受限 Key 读配额历史的 403 文案。
pub const HELD_QUOTAS_OFF: &str = "this gateway key is held to a budget, models or accounts, so it is told nothing of this magpie's accounts until its owner turns on Quotas for it (Gateway → Gateway keys, or magpie gateway-key quotas <id> on); it is then told the accounts it may use of each provider whose every model it may use. GET /v1/magpie/limit tells it its own limit and what holds it";

/// 上游 `provider.QuotaHistorySince`：`days` 解析为非正、非数、NaN/Inf 或超过 45 天（`quotaHistKept`）时
/// 返回 `now - 45d`（注意上游**不是报错 400**，而是取全部保留的 45 天）；否则 `now - days`。
pub fn quotas_history_since_unix(days: &str, now_unix: i64) -> i64 {
    match days.parse::<f64>() {
        Ok(n) if n.is_finite() && n > 0.0 && n * 86_400.0 <= QUOTA_HIST_KEPT_SECS as f64 => {
            now_unix.saturating_sub((n * 86_400.0) as i64)
        }
        _ => now_unix.saturating_sub(QUOTA_HIST_KEPT_SECS),
    }
}

/// 上游 `GET /v1/magpie/quotas/history`（`gateway.go` `quotasHistory` + `QuotaHistories`）原生契约：
/// - 参数 `days` / `provider` / `user`（未知 query 参数按 Go `r.URL.Query().Get` 语义忽略，不报 400）；
/// - 响应 `{"object":"list","data":[...]}`，每项 `QuotaHistory`：`provider`（保持原大小写）、`user`（小写）、
///   `lines:[{"name","points":[QuotaPoint...]}]`（窗口名排序，`points` 最老在前，含区间起点 `i-1` 触边前一点；
///   `QuotaPoint` 严格按上游 `at,left,start?,resetsAt?,limit?` JSON tag，`limit` 为 0 时按 `omitempty` 省略）；
/// - 非共享非本机 → 403 `QUOTAS_REFUSED`；受限 Key（默认 `Quotas` 未开启授权）→ 403 `gateway_key_held`（`HELD_QUOTAS_OFF`）。
///
/// **COMP-23 诚实曲线增强（向后兼容的附加字段）**：
/// 在每条 `line` 上额外附带 `series`（`{t,left,source:"live"|"cache",reason?,asOf}`），实测点标 `live`，
/// 失败/断网区间标 `cache` 并带非空 `reason`；同时按上游 `QuotaHistory.Misses` 字段（`omitempty`）附上
/// `to >= since` 的 `misses` 区间供调用方直接对齐失败原因。上游 `points` 与顶层字段名完全不变。
pub fn quotas_history_list(
    conn: &Connection,
    raw_query: &str,
    now_unix: i64,
    caller: &CallerIdentity,
) -> HttpReply {
    if !caller.allowed_read() {
        return write_error_reply(403, QUOTAS_REFUSED, None, None);
    }
    if caller.is_held() {
        return refuse_held_reply(HELD_QUOTAS_OFF);
    }

    let q = RawQuery::parse(raw_query);
    let want_provider = q.get("provider");
    let want_user_lower = q.get("user").to_lowercase();
    let since_unix = quotas_history_since_unix(&q.get("days"), now_unix);

    let mut stmt = match conn.prepare(
        "SELECT DISTINCT account_key, provider, user FROM quota_history ORDER BY account_key ASC",
    ) {
        Ok(s) => s,
        Err(e) => return write_error_reply(500, &e.to_string(), None, None),
    };
    let acc_rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    });
    let mut accounts: Vec<(String, String, String)> = Vec::new();
    match acc_rows {
        Ok(rows) => {
            for r in rows {
                match r {
                    Ok(t) => accounts.push(t),
                    Err(e) => return write_error_reply(500, &e.to_string(), None, None),
                }
            }
        }
        Err(e) => return write_error_reply(500, &e.to_string(), None, None),
    }

    let mut data = Vec::new();
    for (account_key, provider_stored, user_stored) in accounts {
        let lower_user = user_stored.to_lowercase();
        if !want_provider.is_empty() && provider_stored != want_provider {
            continue;
        }
        if !want_user_lower.is_empty() && lower_user != want_user_lower {
            continue;
        }

        let mut wstmt = match conn.prepare(
            "SELECT DISTINCT window_key FROM quota_history WHERE account_key = ?1 ORDER BY window_key ASC",
        ) {
            Ok(s) => s,
            Err(e) => return write_error_reply(500, &e.to_string(), None, None),
        };
        let wkeys: Vec<String> = match wstmt.query_map(params![account_key], |r| r.get::<_, String>(0)) {
            Ok(rows) => rows.filter_map(|r| r.ok()).collect(),
            Err(e) => return write_error_reply(500, &e.to_string(), None, None),
        };

        let mut lines = Vec::new();
        for wkey in wkeys {
            let pts = match load_window_points(conn, &account_key, &wkey) {
                Ok(p) => p,
                Err(e) => return write_error_reply(500, &e.to_string(), None, None),
            };
            // 上游 slices.BinarySearchFunc(pts, since) 找首个 p.At >= since，再 i-1 触边
            let mut i = pts.partition_point(|p| p.at_unix < since_unix);
            if i > 0 {
                i -= 1;
            }
            if i >= pts.len() {
                continue;
            }

            let mut points_json = Vec::new();
            for p in &pts[i..] {
                let mut pm = Map::new();
                pm.insert(
                    "at".to_string(),
                    json!(format_rfc3339_ns(p.at_unix.saturating_mul(1_000_000_000))),
                );
                pm.insert("left".to_string(), json!(p.left));
                if let Some(s) = p.start_unix {
                    pm.insert(
                        "start".to_string(),
                        json!(format_rfc3339_ns(s.saturating_mul(1_000_000_000))),
                    );
                }
                if let Some(r) = p.resets_at {
                    pm.insert(
                        "resetsAt".to_string(),
                        json!(format_rfc3339_ns(r.saturating_mul(1_000_000_000))),
                    );
                }
                if p.limit != 0.0 {
                    pm.insert("limit".to_string(), json!(p.limit));
                }
                points_json.push(Value::Object(pm));
            }

            // 附加诚实 series：网格（≤120 格）∪ 真实点时刻，逐点复用 sample_at 的 cache+reason 契约
            let span = (now_unix - since_unix).max(60);
            let step = (span / 120).clamp(60, 86_400);
            let mut ts: Vec<i64> = Vec::new();
            let mut t = since_unix;
            while t <= now_unix && ts.len() < 512 {
                ts.push(t);
                match t.checked_add(step) {
                    Some(nt) => t = nt,
                    None => break,
                }
            }
            ts.push(now_unix);
            for p in &pts[i..] {
                ts.push(p.at_unix);
            }
            // 强制采样每个覆盖区间内 miss 的 from / 中点 / to，确保窄于网格步长的断网区间也必出 cache+reason
            if let Ok(mut s_miss) = conn.prepare(
                "SELECT from_unix, to_unix FROM quota_misses WHERE account_key = ?1 AND to_unix >= ?2 AND from_unix <= ?3",
            ) {
                let bounds: Vec<(i64, i64)> = s_miss
                    .query_map(params![account_key, since_unix, now_unix], |r| Ok((r.get(0)?, r.get(1)?)))
                    .map(|rows| rows.filter_map(|r| r.ok()).collect())
                    .unwrap_or_default();
                for (mf, mt) in bounds {
                    let lo = mf.max(since_unix);
                    let hi = mt.min(now_unix);
                    if lo <= hi {
                        ts.push(lo);
                        ts.push(hi);
                        let mid = lo + (hi - lo) / 2;
                        ts.push(mid);
                    }
                }
            }
            ts.sort_unstable();
            ts.dedup();

            let mut series = Vec::new();
            for t in ts {
                if let Ok(Some(v)) = sample_at(conn, &provider_stored, &lower_user, &wkey, "quota", t) {
                    series.push(v);
                }
            }

            lines.push(json!({
                "name": wkey,
                "points": points_json,
                "series": series,
            }));
        }

        if lines.is_empty() {
            continue;
        }

        // 上游 WithQuotaMisses：m.to >= since 才附带，`omitempty` 空则省略 misses 键
        let mut mstmt = match conn.prepare(
            "SELECT from_unix, to_unix, why, held_unix FROM quota_misses
             WHERE account_key = ?1 AND to_unix >= ?2 ORDER BY from_unix ASC",
        ) {
            Ok(s) => s,
            Err(e) => return write_error_reply(500, &e.to_string(), None, None),
        };
        let misses: Vec<Value> = match mstmt.query_map(params![account_key, since_unix], |r| {
            Ok(QuotaMiss {
                from_unix: r.get(0)?,
                to_unix: r.get(1)?,
                why: r.get(2)?,
                held_unix: r.get(3)?,
            })
        }) {
            Ok(rows) => rows
                .filter_map(|r| r.ok())
                .map(|m| m.to_upstream_json())
                .collect(),
            Err(e) => return write_error_reply(500, &e.to_string(), None, None),
        };

        let mut item = Map::new();
        item.insert("provider".to_string(), json!(provider_stored));
        item.insert("user".to_string(), json!(lower_user));
        item.insert("lines".to_string(), json!(lines));
        if !misses.is_empty() {
            item.insert("misses".to_string(), json!(misses));
        }
        data.push(Value::Object(item));
    }

    HttpReply::new(200, json!({"object": "list", "data": data}))
}
