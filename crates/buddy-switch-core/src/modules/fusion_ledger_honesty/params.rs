//! 用量查询 API 参数校验与 period/filter 解析。
//!
//! 逐行对应 Magpie `internal/usageapi/params.go`、`internal/usage/period_range.go` 与
//! `internal/usage/ledger.go` 的 `Filter`/`SourceOf`。所有无法识别的参数名、非法取值一律返回
//! `ParamError`（HTTP 400，`type: invalid_request_error`，`code: invalid_parameter`，携带 `param`），
//! 绝不静默回退到 `30d` 或空页。

use chrono::{Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde::Serialize;
use serde_json::{json, Map, Value};

use super::HttpReply;

pub const PICK_SEP: &str = "\n";
pub const QUERY_MOST: usize = 32 << 10;
pub const PICKS_MOST: usize = 200;
pub const NO_CALLER_KEY: &str = "none";

pub const SOURCE_GATEWAY: &str = "through";
pub const SOURCE_SESSION: &str = "direct";
pub const SOURCE_REPORTED: &str = "reported";

pub const SUMMARY_PARAMS: [&str; 8] = [
    "period",
    "agent",
    "callerKey",
    "model",
    "provider",
    "account",
    "purpose",
    "computer",
];

pub const REQUESTS_PARAMS: [&str; 18] = [
    "period", "day", "offset", "limit", "cursor", "stream", "route", "model", "agent", "provider",
    "purpose", "account", "callerKey", "failed", "retried", "q", "via", "computer",
];

pub const PERIOD_HELP: &str = "today, 7d, 30d, all, days picked as YYYY-MM-DD..YYYY-MM-DD (either end may name its minute, YYYY-MM-DDTHH:MM), or a rolling window ending now as last:<duration> (last:24h, last:90m)";

pub const AHEAD_KEPT_NS: i64 = 5 * 60 * 1_000_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamError {
    pub param: String,
    pub message: String,
}

impl ParamError {
    pub fn new(param: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            param: param.into(),
            message: message.into(),
        }
    }

    pub fn to_reply(&self) -> HttpReply {
        let mut err = Map::new();
        err.insert("message".to_string(), json!(self.message));
        err.insert("type".to_string(), json!("invalid_request_error"));
        err.insert("code".to_string(), json!("invalid_parameter"));
        err.insert("param".to_string(), json!(self.param));
        HttpReply::new(400, Value::Object(Map::from_iter([("error".to_string(), Value::Object(err))])))
    }
}

impl std::fmt::Display for ParamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// 保留原始 query 顺序和重复键的解析结果（Go `url.Values` 语义 + `queryOrder` 顺序）。
#[derive(Debug, Clone, Default)]
pub struct RawQuery {
    pairs: Vec<(String, String)>,
    raw_len: usize,
}

fn form_decode(s: &str) -> String {
    let plus = s.replace('+', " ");
    match urlencoding::decode(&plus) {
        Ok(c) => c.into_owned(),
        Err(_) => plus,
    }
}

impl RawQuery {
    pub fn parse(raw: &str) -> Self {
        let mut pairs = Vec::new();
        if !raw.is_empty() {
            for part in raw.split('&') {
                if part.is_empty() {
                    continue;
                }
                let (k, v) = match part.split_once('=') {
                    Some((k, v)) => (k, v),
                    None => (part, ""),
                };
                pairs.push((form_decode(k), form_decode(v)));
            }
        }
        Self {
            pairs,
            raw_len: raw.len(),
        }
    }

    pub fn from_pairs(pairs: Vec<(String, String)>) -> Self {
        let raw_len = pairs
            .iter()
            .map(|(k, v)| k.len() + v.len() + 2)
            .sum::<usize>()
            .saturating_sub(1);
        Self { pairs, raw_len }
    }

    pub fn raw_len(&self) -> usize {
        self.raw_len
    }

    /// 第一个匹配值（Go `Values.Get`）；不存在返回 `""`。
    pub fn get(&self, name: &str) -> String {
        self.pairs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    }

    pub fn all(&self, name: &str) -> Vec<String> {
        self.pairs
            .iter()
            .filter(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
            .collect()
    }

    /// 键是否出现（哪怕值为空，如 `?cursor=`；对应 Go `_, ok := q["cursor"]`）。
    pub fn has(&self, name: &str) -> bool {
        self.pairs.iter().any(|(k, _)| k == name)
    }

    pub fn ordered_keys(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (k, _) in &self.pairs {
            if !out.contains(k) {
                out.push(k.clone());
            }
        }
        out
    }
}

/// 与 Go `time.ParseDuration` 兼容的时长解析（纳秒）：支持 `+/-` 前缀、小数、连续段（`1h30m`、`1.5h`）
/// 和单位 `ns/us/µs/μs/ms/s/m/h`；单独 `"0"` 合法返回 0。
pub fn parse_go_duration_nanos(s: &str) -> Option<i64> {
    let mut rest = s;
    if rest.is_empty() {
        return None;
    }
    let neg = if let Some(r) = rest.strip_prefix('-') {
        rest = r;
        true
    } else if let Some(r) = rest.strip_prefix('+') {
        rest = r;
        false
    } else {
        false
    };
    if rest == "0" {
        return Some(0);
    }
    if rest.is_empty() {
        return None;
    }
    let mut total: f64 = 0.0;
    let mut consumed_any = false;
    while !rest.is_empty() {
        let b = rest.as_bytes();
        let mut i = 0usize;
        let mut saw_digit = false;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            saw_digit = true;
        }
        if i < b.len() && b[i] == b'.' {
            i += 1;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
                saw_digit = true;
            }
        }
        if !saw_digit {
            return None;
        }
        let num: f64 = rest[..i].parse().ok()?;
        rest = &rest[i..];
        let (unit_ns, ulen): (f64, usize) = if rest.starts_with("ns") {
            (1.0, 2)
        } else if rest.starts_with("us") {
            (1_000.0, 2)
        } else if rest.starts_with("µs") {
            (1_000.0, "µs".len())
        } else if rest.starts_with("μs") {
            (1_000.0, "μs".len())
        } else if rest.starts_with("ms") {
            (1_000_000.0, 2)
        } else if rest.starts_with('s') {
            (1_000_000_000.0, 1)
        } else if rest.starts_with('m') {
            (60_000_000_000.0, 1)
        } else if rest.starts_with('h') {
            (3_600_000_000_000.0, 1)
        } else {
            return None;
        };
        total += num * unit_ns;
        if total > (i64::MAX as f64) {
            return None;
        }
        rest = &rest[ulen..];
        consumed_any = true;
    }
    if !consumed_any {
        return None;
    }
    let v = total.round();
    if neg {
        Some(-(v as i64))
    } else {
        Some(v as i64)
    }
}

/// Go `time.Duration.String()`（精确到秒的常用窗口 + 小数秒），供 `shortDuration` 格式化提示。
fn go_duration_string(nanos: i64) -> String {
    if nanos == 0 {
        return "0s".to_string();
    }
    let sign = if nanos < 0 { "-" } else { "" };
    let abs = nanos.unsigned_abs();
    if abs < 1_000_000_000 {
        if abs < 1_000 {
            return format!("{sign}{abs}ns");
        }
        if abs < 1_000_000 {
            let us = abs as f64 / 1000.0;
            return format!("{sign}{}µs", trim_float(us, 3));
        }
        let ms = abs as f64 / 1_000_000.0;
        return format!("{sign}{}ms", trim_float(ms, 6));
    }
    let total_secs = abs / 1_000_000_000;
    let sub = abs % 1_000_000_000;
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    let mut sec_part = format!("{s}");
    if sub > 0 {
        let frac = format!("{sub:09}");
        sec_part.push('.');
        sec_part.push_str(frac.trim_end_matches('0'));
    }
    sec_part.push('s');
    let mut out = sign.to_string();
    if h > 0 {
        out.push_str(&format!("{h}h"));
    }
    if h > 0 || m > 0 {
        out.push_str(&format!("{m}m"));
    }
    out.push_str(&sec_part);
    out
}

fn trim_float(v: f64, precision: usize) -> String {
    let s = format!("{:.*}", precision, v);
    let t = s.trim_end_matches('0').trim_end_matches('.');
    if t.is_empty() {
        "0".to_string()
    } else {
        t.to_string()
    }
}

/// 上游 `params.go` `shortDuration`：去掉 `"m0s"` 的 `"0s"` 与 `"h0m"` 的 `"0m"`。
pub fn short_duration(nanos: i64) -> String {
    let mut s = go_duration_string(nanos);
    if s.ends_with("m0s") {
        s.truncate(s.len() - 2);
    }
    if s.ends_with("h0m") {
        s.truncate(s.len() - 2);
    }
    s
}

pub fn loose_window(s: &str) -> Option<String> {
    let sl = s.trim().to_lowercase();
    if let Some(n) = sl.strip_suffix('d') {
        if let Ok(f) = n.parse::<f64>() {
            if f.is_finite() && f > 0.0 && f <= 100.0 * 365.0 {
                return Some(short_duration((f * 24.0 * 3600.0 * 1e9).round() as i64));
            }
        }
        return None;
    }
    if let Some(d) = parse_go_duration_nanos(&sl) {
        if d > 0 {
            return Some(short_duration(d));
        }
    }
    None
}

fn window_hint(name: &str) -> Option<&'static str> {
    Some(match name {
        "last" => "use period=last:<duration> (period=last:24h)",
        "days" => "use period=last:<duration> (period=last:72h for 3 days), or a preset: today, 7d, 30d, all",
        "hours" => "use period=last:<duration> (period=last:6h)",
        "window" => "use period=",
        "range" => "use period=YYYY-MM-DD..YYYY-MM-DD",
        "since" => "use period=YYYY-MM-DD..YYYY-MM-DD, or period=last:<duration>",
        "until" => "use period=YYYY-MM-DD..YYYY-MM-DD",
        "from" => "use period=YYYY-MM-DD..YYYY-MM-DD",
        "to" => "use period=YYYY-MM-DD..YYYY-MM-DD",
        "start" => "use period=YYYY-MM-DD..YYYY-MM-DD",
        "end" => "use period=YYYY-MM-DD..YYYY-MM-DD",
        "tz" => "the days are read in this magpie's own time zone",
        "key" => "use callerKey=<gateway key id>, or callerKey=none",
        "agents" => "use agent=",
        "models" => "use model=",
        "keys" => "use callerKey=",
        _ => return None,
    })
}

fn parse_local_date(s: &str) -> Option<NaiveDate> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    if !b[..4].iter().all(u8::is_ascii_digit)
        || !b[5..7].iter().all(u8::is_ascii_digit)
        || !b[8..].iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    let y: i32 = s[..4].parse().ok()?;
    let m: u32 = s[5..7].parse().ok()?;
    let d: u32 = s[8..].parse().ok()?;
    NaiveDate::from_ymd_opt(y, m, d)
}

fn parse_local_minute(s: &str) -> Option<NaiveDate> {
    // 返回当天日期（时间分量由调用方校验后取）；此处直接返回午夜日期仅供类型区分
    let b = s.as_bytes();
    if b.len() != 16 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' {
        return None;
    }
    for idx in [0..4, 5..7, 8..10, 11..13, 14..16] {
        if !s.as_bytes()[idx].iter().all(u8::is_ascii_digit) {
            return None;
        }
    }
    let y: i32 = s[..4].parse().ok()?;
    let m: u32 = s[5..7].parse().ok()?;
    let d: u32 = s[8..10].parse().ok()?;
    let hh: u32 = s[11..13].parse().ok()?;
    let mm: u32 = s[14..16].parse().ok()?;
    if hh >= 24 || mm >= 60 {
        return None;
    }
    NaiveDate::from_ymd_opt(y, m, d)
}

fn local_naive_to_unix_ns(ndt: NaiveDateTime) -> Option<i64> {
    let dt = Local
        .from_local_datetime(&ndt)
        .earliest()
        .or_else(|| Local.from_local_datetime(&ndt).latest())?;
    let ts = dt.timestamp();
    Some(ts.checked_mul(1_000_000_000)? + i64::from(dt.timestamp_subsec_nanos()))
}

fn midnight_local_ns(d: NaiveDate) -> Option<i64> {
    local_naive_to_unix_ns(d.and_hms_opt(0, 0, 0)?)
}

/// 上游 `Period.bounds`：range 字符串解析为 `[since_ns, until_ns)`；失败返回 `None`。
fn range_bounds_ns(s: &str) -> Option<(i64, i64)> {
    let (from, to) = s.split_once("..")?;
    if to.contains("..") {
        return None;
    }
    let a = if let Some(d) = parse_local_date(from) {
        midnight_local_ns(d)?
    } else if parse_local_minute(from).is_some() {
        let dt = NaiveDateTime::parse_from_str(from, "%Y-%m-%dT%H:%M").ok()?;
        local_naive_to_unix_ns(dt)?
    } else {
        return None;
    };
    let b = if let Some(d) = parse_local_date(to) {
        midnight_local_ns(d.checked_add_days(chrono::Days::new(1))?)? // timed=false 整日后一天午夜
    } else if parse_local_minute(to).is_some() {
        let dt = NaiveDateTime::parse_from_str(to, "%Y-%m-%dT%H:%M").ok()?;
        local_naive_to_unix_ns(dt)? // timed=true 精确到该分钟，不含这一分钟
    } else {
        return None;
    };
    if a < b {
        Some((a, b))
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PeriodSpec {
    Today,
    Week,
    Month,
    All,
    Range(String),
    Last { duration_ns: i64, canonical: String },
}

impl PeriodSpec {
    pub fn raw(&self) -> String {
        match self {
            PeriodSpec::Today => "today".to_string(),
            PeriodSpec::Week => "7d".to_string(),
            PeriodSpec::Month => "30d".to_string(),
            PeriodSpec::All => "all".to_string(),
            PeriodSpec::Range(s) => s.clone(),
            PeriodSpec::Last { canonical, .. } => canonical.clone(),
        }
    }

    pub fn is_all(&self) -> bool {
        matches!(self, PeriodSpec::All)
    }

    /// 上游 `Period.Since`：起始纳秒（`All` 返回 `None` 表示无上界/下界起点限制）。
    pub fn since_ns(&self, now_ns: i64) -> Option<i64> {
        match self {
            PeriodSpec::Range(s) => range_bounds_ns(s).map(|(a, _)| a),
            PeriodSpec::Last { duration_ns, .. } => Some(now_ns - *duration_ns),
            PeriodSpec::Today | PeriodSpec::Week | PeriodSpec::Month => {
                let now_dt = chrono::DateTime::<Utc>::from_timestamp(
                    now_ns.div_euclid(1_000_000_000),
                    now_ns.rem_euclid(1_000_000_000) as u32,
                )
                .unwrap_or_else(Utc::now)
                .with_timezone(&Local);
                let today = now_dt.date_naive();
                let offset_days: u64 = match self {
                    PeriodSpec::Today => 0,
                    PeriodSpec::Week => 6,
                    PeriodSpec::Month => 29,
                    _ => 0,
                };
                let start_day = today.checked_sub_days(chrono::Days::new(offset_days))?;
                midnight_local_ns(start_day)
            }
            PeriodSpec::All => None,
        }
    }

    /// 上游 `Period.Until`：结束边界（`t < until` 才算在内，`after(until, t)` 语义）；`All` 返回 `None`。
    pub fn until_ns(&self, now_ns: i64) -> Option<i64> {
        match self {
            PeriodSpec::Range(s) => range_bounds_ns(s).map(|(_, b)| b),
            PeriodSpec::Last { .. } => Some(now_ns + AHEAD_KEPT_NS),
            PeriodSpec::Today | PeriodSpec::Week | PeriodSpec::Month => {
                let now_dt = chrono::DateTime::<Utc>::from_timestamp(
                    now_ns.div_euclid(1_000_000_000),
                    now_ns.rem_euclid(1_000_000_000) as u32,
                )
                .unwrap_or_else(Utc::now)
                .with_timezone(&Local);
                let tomorrow = now_dt.date_naive().checked_add_days(chrono::Days::new(1))?;
                midnight_local_ns(tomorrow)
            }
            PeriodSpec::All => None,
        }
    }
}

impl Serialize for PeriodSpec {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.raw())
    }
}

pub fn is_known_period(s: &str) -> bool {
    match s {
        "today" | "7d" | "30d" | "all" => true,
        _ if s.starts_with("last:") => parse_go_duration_nanos(&s[5..]).map(|d| d > 0).unwrap_or(false),
        _ if s.contains("..") => range_bounds_ns(s).is_some(),
        _ => false,
    }
}

pub fn period_param(q: &RawQuery) -> Result<PeriodSpec, ParamError> {
    let s = q.get("period");
    if s.is_empty() {
        return Ok(PeriodSpec::Month);
    }
    match s.as_str() {
        "today" => return Ok(PeriodSpec::Today),
        "7d" => return Ok(PeriodSpec::Week),
        "30d" => return Ok(PeriodSpec::Month),
        "all" => return Ok(PeriodSpec::All),
        _ => {}
    }
    if let Some(rest) = s.strip_prefix("last:") {
        if let Some(d) = parse_go_duration_nanos(rest) {
            if d > 0 {
                return Ok(PeriodSpec::Last {
                    duration_ns: d,
                    canonical: format!("last:{rest}"),
                });
            }
        }
    } else if s.contains("..") && range_bounds_ns(&s).is_some() {
        return Ok(PeriodSpec::Range(s));
    }

    let mut msg = format!(
        "period {s:?} is not a period magpie reads: it takes {PERIOD_HELP}"
    );
    if let Some(d) = loose_window(&s) {
        msg = format!(
            "period {s:?} is not a period magpie reads: a rolling window is written period=last:{d}; it also takes today, 7d, 30d, all and YYYY-MM-DD..YYYY-MM-DD"
        );
    }
    Err(ParamError::new("period", msg))
}

fn check_picks(q: &RawQuery) -> Result<(), ParamError> {
    for name in ["agent", "model", "provider"] {
        let mut n = 0usize;
        for v in q.all(name) {
            n += 1 + v.matches(PICK_SEP).count();
        }
        if n > PICKS_MOST {
            return Err(ParamError::new(
                name,
                format!("{name} names {n} values: at most {PICKS_MOST} are read at once"),
            ));
        }
    }
    Ok(())
}

fn check_names(q: &RawQuery, allowed: &[&str]) -> Result<(), ParamError> {
    if q.raw_len() > QUERY_MOST {
        return Err(ParamError::new(
            "",
            format!(
                "the query is {} bytes long: at most {QUERY_MOST} are read",
                q.raw_len()
            ),
        ));
    }
    for name in q.ordered_keys() {
        if allowed.contains(&name.as_str()) {
            continue;
        }
        let mut msg = format!(
            "unknown query parameter {name:?}: this endpoint takes {}",
            allowed.join(", ")
        );
        if let Some(h) = window_hint(&name) {
            msg = format!("unknown query parameter {name:?}: {h}");
        }
        let mut v = q.get(&name);
        if name == "days" && !v.is_empty() && !v.ends_with('d') {
            v.push('d');
        }
        if let Some(d) = loose_window(&v) {
            if name == "last" || name == "days" || (name == "hours" && v.ends_with('h')) {
                msg = format!(
                    "unknown query parameter {name:?}: a rolling window ending now is written period=last:{d}"
                );
            }
        }
        return Err(ParamError::new(name, msg));
    }
    check_picks(q)
}

fn flag_param(q: &RawQuery, name: &str) -> Result<bool, ParamError> {
    match q.get(name).as_str() {
        "" | "0" | "false" => Ok(false),
        "1" | "true" => Ok(true),
        v => Err(ParamError::new(
            name,
            format!("{name} {v:?} is not 1, true, 0 or false"),
        )),
    }
}

fn count_param(q: &RawQuery, name: &str) -> Result<i64, ParamError> {
    let v = q.get(name);
    if v.is_empty() {
        return Ok(0);
    }
    match v.parse::<i64>() {
        Ok(n) if n >= 0 => Ok(n),
        _ => Err(ParamError::new(
            name,
            format!("{name} {v:?} is not a whole number of 0 or more"),
        )),
    }
}

/// 上游 `picksParam`：同一参数多次给出或以 `\n` 分隔，trim 后去重保序。
pub fn picks_param(q: &RawQuery, name: &str) -> String {
    let mut picks: Vec<String> = Vec::new();
    for v in q.all(name) {
        for one in v.split(PICK_SEP) {
            let t = one.trim();
            if !t.is_empty() && !picks.iter().any(|p| p == t) {
                picks.push(t.to_string());
            }
        }
    }
    picks.join(PICK_SEP)
}

/// 上游 `AgentPicks` + `ReportedAs`：把 app 展示的 User-Agent 名归一为 agent id（无 `/` 的小写原样保留）。
pub fn reported_as(ua: &str) -> String {
    let trimmed = ua.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let head = trimmed.split('/').next().unwrap_or(trimmed).trim().to_lowercase();
    match head.as_str() {
        "claude-code" | "claude-cli" => "claude".to_string(),
        "claude-desktop" | "claude" => "claude-desktop".to_string(),
        "codex-cli" | "codex-tui" | "codex" => "codex".to_string(),
        other => other.to_string(),
    }
}

pub fn agent_picks(s: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    let mut norm: Vec<String> = Vec::new();
    for a in s.split(PICK_SEP) {
        let r = reported_as(a);
        if !r.is_empty() && !norm.contains(&r) {
            norm.push(r);
        }
    }
    norm.join(PICK_SEP)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Default)]
pub struct Filter {
    pub day: String,
    pub caller_key: String,
    pub route_id: i64,
    pub model: String,
    pub agent: String,
    pub provider: String,
    pub purpose: String,
    pub account: String,
    pub computer: String,
    pub q: String,
    pub via: String,
    pub failed: bool,
    pub retried: bool,
}

impl Filter {
    pub fn keeps(&self, row: &crate::modules::fusion_ledger_honesty::api::UsageRow) -> bool {
        self.keeps_inner(row, true)
    }

    /// feed 模式下 `day` 与 `period` 不限制行（`reference.md`：`period` and `day` have no say in it）。
    pub fn keeps_inner(
        &self,
        row: &crate::modules::fusion_ledger_honesty::api::UsageRow,
        apply_day: bool,
    ) -> bool {
        if apply_day && !self.day.is_empty() {
            let row_day = row.local_date();
            if row_day != self.day {
                return false;
            }
        }
        if !self.caller_key.is_empty() {
            let matches_ck = if self.caller_key == NO_CALLER_KEY {
                row.caller_key_id.is_empty()
            } else {
                row.caller_key_id == self.caller_key
            };
            if !matches_ck {
                return false;
            }
        }
        if self.route_id != 0 && row.route_id != self.route_id {
            return false;
        }
        if !self.model.is_empty() {
            let ok = self.model.split(PICK_SEP).any(|m| {
                !m.is_empty()
                    && (row.model.eq_ignore_ascii_case(m) || row.req.eq_ignore_ascii_case(m))
            });
            if !ok {
                return false;
            }
        }
        if !self.agent.is_empty() {
            let ra = reported_as(&row.agent);
            let ok = self.agent.split(PICK_SEP).any(|a| !a.is_empty() && ra == a);
            if !ok {
                return false;
            }
        }
        if !self.provider.is_empty() {
            let ok = self
                .provider
                .split(PICK_SEP)
                .any(|p| !p.is_empty() && row.provider == p);
            if !ok {
                return false;
            }
        }
        if !self.purpose.is_empty() && row.effective_purpose() != self.purpose {
            return false;
        }
        if !self.account.is_empty() {
            let acct = row.effective_account();
            if acct != self.account {
                return false;
            }
        }
        if !self.computer.is_empty() && row.computer != self.computer {
            return false;
        }
        if self.via.is_empty() {
            // no via filter
        } else if row.via() != self.via {
            return false;
        }
        if self.failed && !row.failed_try() {
            return false;
        }
        if self.retried && !row.retried_request() {
            return false;
        }
        let q = self.q.trim().to_lowercase();
        if !q.is_empty() {
            let fields = [
                &row.req,
                &row.model,
                &row.served,
                &row.upstream,
                &row.provider,
                &row.host,
                &row.session,
                &row.effort,
                &row.account,
                &row.caller_key_id,
                &row.caller_key_name,
            ];
            if !fields.iter().any(|f| f.to_lowercase().contains(&q)) {
                return false;
            }
        }
        true
    }
}

fn summary_filter(q: &RawQuery) -> Filter {
    Filter {
        agent: agent_picks(&picks_param(q, "agent")),
        model: picks_param(q, "model"),
        provider: picks_param(q, "provider"),
        caller_key: q.get("callerKey"),
        account: q.get("account"),
        purpose: q.get("purpose"),
        computer: q.get("computer"),
        ..Filter::default()
    }
}

pub fn summary_query(q: &RawQuery) -> Result<(PeriodSpec, Filter), ParamError> {
    check_names(q, &SUMMARY_PARAMS)?;
    let p = period_param(q)?;
    Ok((p, summary_filter(q)))
}

#[derive(Clone, Debug)]
pub struct RequestsQuery {
    pub period: PeriodSpec,
    pub filter: Filter,
    pub offset: i64,
    pub limit: i64,
    /// `Some(v)` 表示 query 里出现了 `cursor` 键（哪怕空字符串）。
    pub cursor: Option<String>,
    pub stream: bool,
}

pub fn read_requests_query(q: &RawQuery) -> Result<RequestsQuery, ParamError> {
    check_names(q, &REQUESTS_PARAMS)?;
    let period = period_param(q)?;
    let offset = count_param(q, "offset")?;
    let limit = count_param(q, "limit")?;
    let day = q.get("day");
    if !day.is_empty() && parse_local_date(&day).is_none() {
        return Err(ParamError::new(
            "day",
            format!("day {day:?} is not a date written YYYY-MM-DD"),
        ));
    }
    let route_s = q.get("route");
    let mut route_id = 0i64;
    if !route_s.is_empty() {
        match route_s.parse::<i64>() {
            Ok(n) if n > 0 => route_id = n,
            _ => {
                return Err(ParamError::new(
                    "route",
                    format!("route {route_s:?} is not a route id"),
                ))
            }
        }
    }
    let via = q.get("via");
    if !via.is_empty() && via != SOURCE_GATEWAY && via != SOURCE_SESSION && via != SOURCE_REPORTED {
        return Err(ParamError::new(
            "via",
            format!("via {via:?} is not {SOURCE_GATEWAY}, {SOURCE_SESSION} or {SOURCE_REPORTED}"),
        ));
    }
    let failed = flag_param(q, "failed")?;
    let retried = flag_param(q, "retried")?;
    let stream = flag_param(q, "stream")?;
    let mut filter = Filter {
        day,
        route_id,
        purpose: q.get("purpose"),
        account: q.get("account"),
        caller_key: q.get("callerKey"),
        q: q.get("q"),
        via,
        failed,
        retried,
        ..Filter::default()
    };
    let sf = summary_filter(q);
    filter.agent = sf.agent;
    filter.model = sf.model;
    filter.provider = sf.provider;
    filter.computer = q.get("computer");
    let cursor = if q.has("cursor") {
        Some(q.get("cursor"))
    } else {
        None
    };
    Ok(RequestsQuery {
        period,
        filter,
        offset,
        limit,
        cursor,
        stream,
    })
}
