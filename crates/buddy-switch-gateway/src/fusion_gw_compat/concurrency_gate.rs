//! COMP-17 `ConcurrencyGate` RAII 并发许可闸（主 Agent 集成补全 Wave 1 未完成子项）。
//!
//! 上游语义参照 Magpie `internal/gateway/concurrency.go`（`Lane{busy,waiting,limit}`、
//! `concurrency` 快照 `{object:"concurrency",data,requests,keys,waiting,tools,active}`）：
//! - 许可由 RAII `ConcurrencyPermit` 持有，Drop（含 panic unwind 与显式 `release`）恰好归还一次；
//! - `try_acquire` 非阻塞：车道满立即失败（fail-closed，不伪造就绪）；
//! - `acquire_timeout` 有界排队：`Condvar` 等待期间计入 `waiting`，唤醒/超时重拿锁后**立即扣回**
//!   `waiting`（虚假唤醒、超时、循环复查均不泄漏计数）；
//! - 队列上限 `max_waiting_per_lane` 满时立即拒绝（`is_served_busy_fail_closed`），防无限排队 OOM；
//! - 所有锁获取对 `PoisonError` 自动恢复（`into_inner`），单任务 panic 不会毒死整闸。

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::resilience_endpoints::{ConcurrencyLane, ConcurrencyProvider, ConcurrencySnapshot};

struct LaneCounter {
    busy: u64,
    waiting: u64,
    limit: u64,
}

struct GateInner {
    lanes: HashMap<String, LaneCounter>,
    total_requests: u64,
    rejected_busy_events: u64,
}

struct GateShared {
    mu: Mutex<GateInner>,
    cv: Condvar,
    default_limit: u64,
    max_waiting_per_lane: u64,
}

impl GateShared {
    fn lock(&self) -> MutexGuard<'_, GateInner> {
        self.mu.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// 可克隆句柄，内部共享同一并发闸状态。
#[derive(Clone)]
pub struct ConcurrencyGate {
    shared: Arc<GateShared>,
}

impl ConcurrencyGate {
    /// 新建并发闸：每条车道默认同发上限 `default_limit`（为 0 时该车道路由 fail-closed 全拒），
    /// 每车道最大等待队列长度默认 `max(16, default_limit * 2)`。
    pub fn new(default_limit: u64) -> Self {
        let max_waiting = (default_limit * 2).max(16);
        Self::with_limits(default_limit, max_waiting)
    }

    pub fn with_limits(default_limit: u64, max_waiting_per_lane: u64) -> Self {
        Self {
            shared: Arc::new(GateShared {
                mu: Mutex::new(GateInner {
                    lanes: HashMap::new(),
                    total_requests: 0,
                    rejected_busy_events: 0,
                }),
                cv: Condvar::new(),
                default_limit,
                max_waiting_per_lane: max_waiting_per_lane.max(1),
            }),
        }
    }

    /// 预配置某车道的许可上限（已存在的在途计数不清零）。
    pub fn set_lane_limit(&self, lane: &str, limit: u64) {
        let mut g = self.shared.lock();
        let e = g.lanes.entry(lane.to_string()).or_insert(LaneCounter {
            busy: 0,
            waiting: 0,
            limit,
        });
        e.limit = limit;
        drop(g);
        self.shared.cv.notify_all();
    }

    /// 非阻塞尝试获取许可：满员立即返回 `None`。
    pub fn try_acquire(&self, lane: &str) -> Option<ConcurrencyPermit> {
        let mut g = self.shared.lock();
        let def_limit = self.shared.default_limit;
        let e = g.lanes.entry(lane.to_string()).or_insert(LaneCounter {
            busy: 0,
            waiting: 0,
            limit: def_limit,
        });
        if e.limit == 0 || e.busy >= e.limit {
            g.rejected_busy_events += 1;
            return None;
        }
        e.busy += 1;
        g.total_requests += 1;
        Some(ConcurrencyPermit {
            shared: self.shared.clone(),
            lane: lane.to_string(),
            released: false,
        })
    }

    /// 有界超时获取：队列满或超时返回 `None`，`waiting` 绝不残留。
    pub fn acquire_timeout(&self, lane: &str, timeout: Duration) -> Option<ConcurrencyPermit> {
        let start = Instant::now();
        let deadline = start.checked_add(timeout).unwrap_or(start);
        let lane_key = lane.to_string();
        let mut g = self.shared.lock();
        let def_limit = self.shared.default_limit;
        let e = g.lanes.entry(lane_key.clone()).or_insert(LaneCounter {
            busy: 0,
            waiting: 0,
            limit: def_limit,
        });
        if e.limit == 0 {
            g.rejected_busy_events += 1;
            return None;
        }

        loop {
            let available = {
                let e = g.lanes.get(&lane_key).expect("lane inserted above");
                e.busy < e.limit
            };
            if available {
                let e = g.lanes.get_mut(&lane_key).expect("lane inserted above");
                e.busy += 1;
                g.total_requests += 1;
                return Some(ConcurrencyPermit {
                    shared: self.shared.clone(),
                    lane: lane_key,
                    released: false,
                });
            }

            let now = Instant::now();
            if now >= deadline {
                g.rejected_busy_events += 1;
                return None;
            }
            let waiting_now = g.lanes.get(&lane_key).map(|e| e.waiting).unwrap_or(0);
            if waiting_now >= self.shared.max_waiting_per_lane {
                g.rejected_busy_events += 1;
                return None;
            }

            let remaining = deadline.saturating_duration_since(now);
            if let Some(e) = g.lanes.get_mut(&lane_key) {
                e.waiting += 1;
            }
            // 释放锁等待；无论正常唤醒、超时还是 Err(poison) 都返回互斥锁守卫。
            let (g_after, _res) = match self.shared.cv.wait_timeout(g, remaining) {
                Ok(pair) => pair,
                Err(poison) => poison.into_inner(),
            };
            g = g_after;
            if let Some(e) = g.lanes.get_mut(&lane_key) {
                e.waiting = e.waiting.saturating_sub(1);
            }
        }
    }

    /// 是否处于上游 `ServedBusy` fail-closed 态（车道被禁用 `limit==0`，或满员且排队队列已满）。
    pub fn is_served_busy_fail_closed(&self, lane: &str) -> bool {
        let g = self.shared.lock();
        match g.lanes.get(lane) {
            None => self.shared.default_limit == 0,
            Some(e) => e.limit == 0 || (e.busy >= e.limit && e.waiting >= self.shared.max_waiting_per_lane),
        }
    }

    pub fn rejected_busy_events(&self) -> u64 {
        self.shared.lock().rejected_busy_events
    }

    pub fn lane_stats(&self, lane: &str) -> (u64, u64, u64) {
        let g = self.shared.lock();
        match g.lanes.get(lane) {
            Some(e) => (e.busy, e.waiting, e.limit),
            None => (0, 0, self.shared.default_limit),
        }
    }
}

/// RAII 许可守卫：Drop 或 `release()` 恰好归还一次。
pub struct ConcurrencyPermit {
    shared: Arc<GateShared>,
    lane: String,
    released: bool,
}

impl ConcurrencyPermit {
    pub fn lane(&self) -> &str {
        &self.lane
    }

    pub fn release(mut self) {
        self.release_inner();
    }

    fn release_inner(&mut self) {
        if self.released {
            return;
        }
        self.released = true;
        let mut g = self.shared.lock();
        if let Some(e) = g.lanes.get_mut(&self.lane) {
            e.busy = e.busy.saturating_sub(1);
        }
        drop(g);
        self.shared.cv.notify_all();
    }
}

impl Drop for ConcurrencyPermit {
    fn drop(&mut self) {
        self.release_inner();
    }
}

impl ConcurrencyProvider for ConcurrencyGate {
    fn snapshot(&self) -> ConcurrencySnapshot {
        let g = self.shared.lock();
        let mut lanes: Vec<ConcurrencyLane> = g
            .lanes
            .iter()
            .map(|(who, e)| ConcurrencyLane {
                who: who.clone(),
                busy: e.busy,
                waiting: e.waiting,
                limit: e.limit,
            })
            .collect();
        lanes.sort_by(|a, b| a.who.cmp(&b.who));

        let active = lanes.iter().map(|l| l.busy).sum();
        let waiting = lanes.iter().map(|l| l.waiting).sum();
        let max_wait = self.shared.max_waiting_per_lane;
        let served_busy = g.lanes.values().any(|e| {
            e.limit == 0 || (e.busy >= e.limit && e.waiting >= max_wait)
        });

        ConcurrencySnapshot {
            active,
            waiting,
            requests: g.total_requests,
            lanes,
            served_busy,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn permit_drop_and_explicit_release_exact_once() {
        let gate = ConcurrencyGate::new(2);
        assert_eq!(gate.lane_stats("m"), (0, 0, 2));
        let p1 = gate.try_acquire("m").expect("first permit");
        assert_eq!(gate.lane_stats("m").0, 1);
        let p2 = gate.try_acquire("m").expect("second permit");
        assert_eq!(gate.lane_stats("m").0, 2);
        assert!(gate.try_acquire("m").is_none(), "third permit exceeds limit 2");
        assert_eq!(gate.rejected_busy_events(), 1);

        drop(p1);
        assert_eq!(gate.lane_stats("m").0, 1);
        p2.release();
        assert_eq!(gate.lane_stats("m").0, 0);
        assert_eq!(gate.rejected_busy_events(), 1, "clean releases do not add rejected events");
    }

    #[test]
    fn limit_zero_lane_is_fail_closed_and_marked_served_busy() {
        let gate = ConcurrencyGate::with_limits(1, 4);
        gate.set_lane_limit("disabled", 0);
        assert!(gate.try_acquire("disabled").is_none());
        assert!(gate.acquire_timeout("disabled", Duration::from_millis(5)).is_none());
        assert!(gate.is_served_busy_fail_closed("disabled"));
        assert!(gate.snapshot().served_busy);
    }

    #[test]
    fn timeout_wait_does_not_leak_waiting_count() {
        let gate = Arc::new(ConcurrencyGate::with_limits(1, 8));
        let held = gate.try_acquire("q").unwrap();
        assert_eq!(gate.lane_stats("q").0, 1);
        // 50ms 超时，车道仍被占 → None，且等待计数归零
        let got = gate.acquire_timeout("q", Duration::from_millis(50));
        assert!(got.is_none());
        assert_eq!(gate.lane_stats("q"), (1, 0, 1), "waiting must return to 0 after timeout");
        drop(held);
        assert_eq!(gate.lane_stats("q").0, 0);
    }

    #[test]
    fn queue_full_rejects_immediately_without_waiting() {
        // 最大并发 1，最大等待队列 1：持有者 1 + 排队者 1 后，第三路 acquire_timeout 立即 fail-closed
        let gate = Arc::new(ConcurrencyGate::with_limits(1, 1));
        let _held = gate.try_acquire("q").unwrap();
        assert!(!gate.is_served_busy_fail_closed("q"));

        let g2 = gate.clone();
        let joiner = std::thread::spawn(move || {
            g2.acquire_timeout("q", Duration::from_secs(2)).is_some()
        });
        // 等待 joiner 进入 waiting=1
        let deadline = Instant::now() + Duration::from_secs(1);
        while gate.lane_stats("q").1 == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(gate.lane_stats("q").1, 1, "one waiter queued");
        assert!(gate.is_served_busy_fail_closed("q"), "queue at max_waiting is fail-closed");
        let t0 = Instant::now();
        assert!(gate.acquire_timeout("q", Duration::from_secs(2)).is_none());
        assert!(t0.elapsed() < Duration::from_millis(300), "queue-full refusal must not block for timeout");

        drop(_held);
        assert!(joiner.join().unwrap(), "queued waiter gets permit after release");
        assert_eq!(gate.lane_stats("q").1, 0);
    }

    #[test]
    fn multithread_concurrent_peak_never_exceeds_limit() {
        let gate = Arc::new(ConcurrencyGate::new(3));
        let peak = Arc::new(AtomicUsize::new(0));
        let ok_count = Arc::new(AtomicUsize::new(0));
        let mut handles = Vec::new();
        for _ in 0..12 {
            let g = gate.clone();
            let pk = peak.clone();
            let ok = ok_count.clone();
            handles.push(std::thread::spawn(move || {
                for _ in 0..5 {
                    if let Some(p) = g.acquire_timeout("pool", Duration::from_secs(2)) {
                        let busy_now = g.lane_stats("pool").0 as usize;
                        pk.fetch_max(busy_now, Ordering::SeqCst);
                        assert!(busy_now <= 3, "invariant: concurrent busy {busy_now} <= 3");
                        std::thread::sleep(Duration::from_millis(2));
                        drop(p);
                        ok.fetch_add(1, Ordering::SeqCst);
                    }
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(ok_count.load(Ordering::SeqCst), 60, "all 12*5 acquisitions succeed within timeout");
        assert!(peak.load(Ordering::SeqCst) <= 3);
        assert_eq!(gate.lane_stats("pool"), (0, 0, 3), "all permits returned after join");
    }

    #[test]
    fn drop_during_panic_unwind_releases_permit() {
        let gate = ConcurrencyGate::new(1);
        let g2 = gate.clone();
        let r = std::panic::catch_unwind(move || {
            let _p = g2.try_acquire("m").unwrap();
            panic!("intentional panic while holding permit");
        });
        assert!(r.is_err());
        assert_eq!(gate.lane_stats("m"), (0, 0, 1), "Drop during unwind returned permit");
        assert!(gate.try_acquire("m").is_some());
    }

    #[test]
    fn snapshot_provider_sorted_lanes_and_monotonic_requests() {
        let gate = ConcurrencyGate::new(5);
        let _b = gate.try_acquire("beta").unwrap();
        let _a = gate.try_acquire("alpha").unwrap();
        let s = ConcurrencyProvider::snapshot(&gate);
        assert_eq!(s.active, 2);
        assert_eq!(s.requests, 2);
        assert_eq!(s.lanes.len(), 2);
        assert_eq!(s.lanes[0].who, "alpha");
        assert_eq!(s.lanes[1].who, "beta");
        assert!(!s.served_busy);
    }

    #[tokio::test]
    async fn permit_is_send_and_held_across_await() {
        let gate = ConcurrencyGate::new(1);
        let p = gate.try_acquire("async-lane").unwrap();
        tokio::task::yield_now().await;
        assert_eq!(gate.lane_stats("async-lane").0, 1);
        drop(p);
        assert_eq!(gate.lane_stats("async-lane").0, 0);
    }
}
