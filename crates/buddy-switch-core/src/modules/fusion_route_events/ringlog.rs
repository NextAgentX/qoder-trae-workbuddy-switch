//! 512 条环形游标日志（上游 `routeActivityLog`）：进程内保留最近
//! `routeEventsKeep = 512` 条变更，支持 `?after=<epoch:seq>` 重放、快照取当前
//! 在途路由；游标过期或来自旧进程时交由上层走 snapshot 重拉。

use super::activity::{activity_of, RouteActivity, RouteInput, PHASE_DROPPED};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// 上游 `routeEventsKeep`：环形缓冲保留条数。
pub const ROUTE_EVENTS_KEEP: i64 = 512;

/// 一条对外推送的活动事件（上游 `routeActivityEvent`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RouteActivityEvent {
    pub cursor: String,
    pub kind: String,
    /// 本次变更发生后仍在途的请求数（上游 `active`）。
    pub active: i32,
    pub route: RouteActivity,
}

impl Default for RouteActivityEvent {
    fn default() -> Self {
        RouteActivityEvent {
            cursor: String::new(),
            kind: String::new(),
            active: 0,
            route: RouteActivity {
                id: String::new(),
                time: String::new(),
                agent: String::new(),
                provider: String::new(),
                model: String::new(),
                attempt: 0,
                fallback: false,
                phase: String::new(),
                status: 0,
                failed: false,
                ms: 0,
                ttft_ms: 0,
            },
        }
    }
}

/// `after` 失败原因：格式不可解析 vs 游标过期/属于旧进程。
/// 上游 handler 两者都映射为 `snapshot_required`；内核层分开以便测试与预览区分。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterError {
    /// 游标不是 `epoch:seq` 形式、seq 不可解析为十进制 i64。
    InvalidCursor,
    ///  epoch 不属于本进程，或其后变更已不在 512 窗口内（需要重拉 snapshot）。
    StaleOrForeignEpoch,
}

/// snapshot 返回体（上游 `routeSnapshot` handler：`{cursor, active, routes}`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Snapshot {
    pub cursor: String,
    pub active: i32,
    pub routes: Vec<RouteActivity>,
}

static EPOCH_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 进程默认 epoch：上游用 `crypto/rand.Text()`；内核层用系统时间 + 进程 ID +
/// 原子计数做 SHA-256 十六进制前缀（确定性可测，不引入 rand crate）。
fn default_epoch() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let n = EPOCH_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut hasher = Sha256::new();
    hasher.update(now.to_string().as_bytes());
    hasher.update(b":");
    hasher.update(pid.to_string().as_bytes());
    hasher.update(b":");
    hasher.update(n.to_string().as_bytes());
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{:02x}", b)).take(16).collect()
}

/// 路由活动环形日志。
pub struct RouteActivityLog {
    epoch: String,
    seq: i64,
    events: Vec<RouteActivityEvent>,
    /// 当前在途路由（快照用），由宿主经 [`upsert`](Self::upsert) /
    /// [`drop_route`](Self::drop_route) 维护。
    routes: Vec<RouteActivity>,
}

impl RouteActivityLog {
    /// 以注入 epoch 构造（测试用，保证游标可预期）。
    pub fn new(epoch: impl Into<String>) -> Self {
        Self {
            epoch: epoch.into(),
            seq: 0,
            events: vec![RouteActivityEvent::default(); ROUTE_EVENTS_KEEP as usize],
            routes: Vec::new(),
        }
    }

    /// 用默认随机 epoch 构造。
    pub fn new_random_epoch() -> Self {
        Self::new(default_epoch())
    }

    pub fn epoch(&self) -> &str {
        &self.epoch
    }

    pub fn seq(&self) -> i64 {
        self.seq
    }

    /// 当前游标 `epoch:seq`（上游 `cursor()`）。
    pub fn cursor(&self) -> String {
        format!("{}:{}", self.epoch, self.seq)
    }

    /// 当前在途请求数。
    pub fn active(&self) -> i32 {
        self.routes.len() as i32
    }

    /// 把一条在途路由写入快照表（按 id 替换）。
    pub fn upsert(&mut self, a: RouteActivity) {
        if let Some(slot) = self.routes.iter_mut().find(|r| r.id == a.id) {
            *slot = a;
        } else {
            self.routes.push(a);
        }
    }

    /// 从快照表移除一条路由（按 id）。
    pub fn drop_route(&mut self, id: &str) {
        self.routes.retain(|r| r.id != id);
    }

    /// 记录一次活动变更（上游 `noteActivity`）。
    ///
    /// 路由已被标记 `off_feed`（未完成从 trace 移除）时不再上推送；迟到的
    /// Done 更新不会出现在事件流里。
    pub fn push_activity(&mut self, r: &RouteInput, kind: &str) {
        if r.off_feed {
            return;
        }
        let a = activity_of(r);
        self.seq += 1;
        let event = RouteActivityEvent {
            cursor: self.cursor(),
            kind: kind.to_string(),
            active: self.routes.len() as i32,
            route: a,
        };
        self.events[((self.seq - 1) as usize) % ROUTE_EVENTS_KEEP as usize] = event;
    }

    /// 记录一条未完成被移除的路由（上游 `noteDropped`）：phase 强制为
    /// `dropped`，kind 为 `request_dropped`，随后迟到更新不再推送。
    pub fn note_dropped(&mut self, r: &RouteInput) {
        if r.off_feed {
            return;
        }
        let mut a = activity_of(r);
        a.phase = PHASE_DROPPED.to_string();
        self.seq += 1;
        let event = RouteActivityEvent {
            cursor: self.cursor(),
            kind: "request_dropped".to_string(),
            active: self.routes.len() as i32,
            route: a,
        };
        self.events[((self.seq - 1) as usize) % ROUTE_EVENTS_KEEP as usize] = event;
    }

    /// 返回游标之后的全部变更（上游 `after`）。
    ///
    /// 窗口边界：`n == seq - 512` 合法（恰好补拉 512 条）；`n == seq - 513`
    /// 已失效；`n == seq` 返回空列表且 `Ok`；`n > seq` 报错。
    pub fn after(&self, cursor: &str) -> Result<Vec<RouteActivityEvent>, AfterError> {
        let Some(colon) = cursor.find(':') else {
            return Err(AfterError::InvalidCursor);
        };
        let (epoch, raw) = cursor.split_at(colon);
        let raw = &raw[1..];
        let n: i64 = raw
            .parse()
            .map_err(|_| AfterError::InvalidCursor)?;
        if epoch != self.epoch {
            return Err(AfterError::StaleOrForeignEpoch);
        }
        if n < 0 || n > self.seq || n < self.seq - ROUTE_EVENTS_KEEP {
            return Err(AfterError::StaleOrForeignEpoch);
        }
        let mut out = Vec::with_capacity((self.seq - n) as usize);
        for i in n..self.seq {
            let slot = self.events[(i as usize) % ROUTE_EVENTS_KEEP as usize].clone();
            out.push(slot);
        }
        Ok(out)
    }

    /// 当前快照：最后变更游标 + 在途路由（上游 `activitySnapshot`）。
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            cursor: self.cursor(),
            active: self.routes.len() as i32,
            routes: self.routes.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::activity::{TryInput, AGENT_CANCELED};

    fn sample_route(id: i64, agent: &str, done: bool, status: i32) -> RouteInput {
        RouteInput {
            id,
            time: "2026-12-30T00:00:00Z".to_string(),
            agent: agent.to_string(),
            tries: vec![TryInput {
                id: format!("seat-{id}"),
                model: "m".into(),
                status,
                done: true,
                ..Default::default()
            }],
            order: Vec::new(),
            done,
            status,
            error: String::new(),
            off_feed: false,
            millis: 100,
        }
    }

    #[test]
    fn cursor_format_epoch_seq() {
        let mut log = RouteActivityLog::new("ep");
        assert_eq!(log.cursor(), "ep:0");
        let r = sample_route(1, "codex", false, 200);
        log.push_activity(&r, "request_started");
        assert_eq!(log.cursor(), "ep:1");
        assert_eq!(log.epoch(), "ep");
        assert_eq!(log.seq(), 1);
    }

    #[test]
    fn push_increments_and_stores_event() {
        let mut log = RouteActivityLog::new("ep");
        let r = sample_route(1, "codex", false, 200);
        log.push_activity(&r, "request_started");
        let ev = log.after("ep:0").unwrap();
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].cursor, "ep:1");
        assert_eq!(ev[0].kind, "request_started");
    }

    #[test]
    fn after_exact_boundary_512() {
        let mut log = RouteActivityLog::new("ep");
        for i in 1..=600 {
            let r = sample_route(i, "codex", false, 200);
            log.push_activity(&r, "route_changed");
        }
        let ev = log.after("ep:88").unwrap(); // 600 - 88 = 512
        assert_eq!(ev.len(), 512);
        assert_eq!(ev.first().unwrap().cursor, "ep:89");
        assert_eq!(ev.last().unwrap().cursor, "ep:600");
    }

    #[test]
    fn after_513_behind_is_stale() {
        let mut log = RouteActivityLog::new("ep");
        for i in 1..=600 {
            let r = sample_route(i, "codex", false, 200);
            log.push_activity(&r, "route_changed");
        }
        assert_eq!(
            log.after("ep:87").unwrap_err(),
            AfterError::StaleOrForeignEpoch
        );
    }

    #[test]
    fn after_current_cursor_is_empty_ok() {
        let mut log = RouteActivityLog::new("ep");
        for i in 1..=600 {
            let r = sample_route(i, "codex", false, 200);
            log.push_activity(&r, "route_changed");
        }
        assert!(log.after("ep:600").unwrap().is_empty());
    }

    #[test]
    fn after_future_cursor_is_error() {
        let mut log = RouteActivityLog::new("ep");
        for i in 1..=10 {
            let r = sample_route(i, "codex", false, 200);
            log.push_activity(&r, "route_changed");
        }
        assert_eq!(
            log.after("ep:601").unwrap_err(),
            AfterError::StaleOrForeignEpoch
        );
    }

    #[test]
    fn after_foreign_epoch_is_stale() {
        let mut log = RouteActivityLog::new("ep");
        let r = sample_route(1, "codex", false, 200);
        log.push_activity(&r, "request_started");
        assert_eq!(
            log.after("other:100").unwrap_err(),
            AfterError::StaleOrForeignEpoch
        );
    }

    #[test]
    fn after_malformed_cursor_invalid() {
        let log = RouteActivityLog::new("ep");
        for bad in ["", "nonsense", "ep:", "ep:abc", "ep:-1", "ep:1.5"] {
            let err = log.after(bad).unwrap_err();
            assert!(matches!(err, AfterError::InvalidCursor | AfterError::StaleOrForeignEpoch), "{bad}");
        }
        assert_eq!(log.after("").unwrap_err(), AfterError::InvalidCursor);
        assert_eq!(log.after("nonsense").unwrap_err(), AfterError::InvalidCursor);
        assert_eq!(log.after("ep:abc").unwrap_err(), AfterError::InvalidCursor);
        assert_eq!(log.after("ep:-1").unwrap_err(), AfterError::StaleOrForeignEpoch);
    }

    #[test]
    fn note_dropped_marks_phase_and_off_feed() {
        let mut log = RouteActivityLog::new("ep");
        let mut r = sample_route(1, "codex", false, 200);
        log.note_dropped(&r);
        let ev = log.after("ep:0").unwrap();
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].kind, "request_dropped");
        assert_eq!(ev[0].route.phase, PHASE_DROPPED);
        // 迟到更新不再上推送
        r.off_feed = true;
        r.done = true;
        r.status = 200;
        log.push_activity(&r, "request_finished");
        let ev2 = log.after("ep:1").unwrap();
        assert!(ev2.is_empty());
    }

    #[test]
    fn snapshot_holds_current_routes() {
        let mut log = RouteActivityLog::new("ep");
        let r1 = sample_route(1, "codex", false, 200);
        let a1 = activity_of(&r1);
        log.upsert(a1.clone());
        let r2 = sample_route(2, "claude", false, 200);
        let a2 = activity_of(&r2);
        log.upsert(a2);
        log.drop_route(&a1.id);
        let snap = log.snapshot();
        assert_eq!(snap.active, 1);
        assert_eq!(snap.routes.len(), 1);
        assert_eq!(snap.cursor, log.cursor());
    }

    #[test]
    fn ring_overwrite_keeps_window_contiguous() {
        let mut log = RouteActivityLog::new("ep");
        // 推进到 seq=100 后断连，断开期间再产生 300 条（101..400）
        for i in 1..=100 {
            let r = sample_route(i, "codex", false, 200);
            log.push_activity(&r, "request_started");
        }
        let cursor = log.cursor();
        for i in 101..=400 {
            let r = sample_route(i, "codex", false, 200);
            log.push_activity(&r, "route_changed");
        }
        let ev = log.after(&cursor).unwrap();
        assert_eq!(ev.len(), 300);
        let seqs: Vec<i64> = ev
            .iter()
            .map(|e| e.cursor.split(':').nth(1).unwrap().parse::<i64>().unwrap())
            .collect();
        assert_eq!(seqs.first(), Some(&101));
        assert_eq!(seqs.last(), Some(&400));
        for w in seqs.windows(2) {
            assert_eq!(w[1], w[0] + 1);
        }
    }

    #[test]
    fn flood_beyond_window_requires_snapshot() {
        let mut log = RouteActivityLog::new("ep");
        for i in 1..=100 {
            let r = sample_route(i, "codex", false, 200);
            log.push_activity(&r, "request_started");
        }
        let old = log.cursor();
        for i in 101..=800 {
            let r = sample_route(i, "codex", false, 200);
            log.push_activity(&r, "route_changed");
        }
        assert!(log.after(&old).is_err());
        // 重拉 snapshot 得到当前最新游标
        let snap = log.snapshot();
        assert_eq!(snap.cursor, "ep:800");
        // snapshot 后再追加 50 条，按新游标接续无缺口
        for i in 801..=850 {
            let r = sample_route(i, "codex", false, 200);
            log.push_activity(&r, "route_changed");
        }
        let ev = log.after(&snap.cursor).unwrap();
        assert_eq!(ev.len(), 50);
        assert_eq!(ev.first().unwrap().cursor, "ep:801");
        assert_eq!(ev.last().unwrap().cursor, "ep:850");
    }

    #[test]
    fn twenty_random_reconnects_zero_loss_zero_dup() {
        let mut log = RouteActivityLog::new("ep");
        let mut expected: Vec<String> = Vec::new();
        let mut cursor = log.cursor();
        // 线性同余伪随机（确定性，不引入 rand crate）：1..480 条/轮
        let mut state: u64 = 42;
        let mut rand = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 33) % 480 + 1
        };
        let mut received: Vec<String> = Vec::new();
        for round in 0..20 {
            let n = rand();
            for i in 0..n {
                let id = round * 1000 + i as i64;
                let r = sample_route(id, "codex", false, 200);
                log.push_activity(&r, "route_changed");
                expected.push(log.cursor());
            }
            // 重连带旧游标
            match log.after(&cursor) {
                Ok(ev) => {
                    for e in &ev {
                        received.push(e.cursor.clone());
                    }
                    cursor = log.cursor();
                }
                Err(_) => {
                    // 窗口溢出：重拉 snapshot，再对齐到当前游标（本场景轮次内不丢已收）
                    cursor = log.snapshot().cursor;
                }
            }
        }
        // 溢出轮次按上游语义以 snapshot 对齐；把 snapshot 之后的剩余事件补齐
        let ev = log.after(&cursor).unwrap();
        for e in &ev {
            received.push(e.cursor.clone());
        }
        // 未溢出窗口内收到的序列必须与理论序列前缀一致且无重复
        received.sort();
        expected.sort();
        assert_eq!(received.len(), expected.len());
        assert_eq!(received, expected);
    }

    #[test]
    fn default_epochs_differ_and_nonempty() {
        let a = RouteActivityLog::new_random_epoch();
        let b = RouteActivityLog::new_random_epoch();
        assert!(!a.epoch().is_empty());
        assert_ne!(a.epoch(), b.epoch());
    }

    #[test]
    fn canceled_done_not_failed_in_event() {
        let mut r = sample_route(1, "codex", true, 499);
        r.error = AGENT_CANCELED.into();
        let mut log = RouteActivityLog::new("ep");
        log.push_activity(&r, "request_finished");
        let ev = log.after("ep:0").unwrap();
        assert!(!ev[0].route.failed);
        assert_eq!(ev[0].route.phase, super::super::activity::PHASE_DONE);
    }
}
