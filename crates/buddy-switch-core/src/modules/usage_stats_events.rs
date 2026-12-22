//! 用量记录变更的进程内通知中枢。
//!
//! 背景：`usage_stats` 记录由 core 的会话扫描（`scan_and_merge`）写入
//! `~/.buddy-switch/usage_stats/records.json`。桌面端（Tauri）与独立 Web server
//! 都在同一进程内调用 core，因此 core 不直接依赖 Tauri / axum，而是暴露一个
//! 极简的订阅/通知列表：
//!
//! - Tauri 启动时注册监听，把通知桥接成前端事件 `usage-log-recorded`；
//! - Web server 为每个 SSE 连接注册监听，把通知推给浏览器；
//! - 前端收到事件后失效/重取 overview 与 logs（见 `useUsageStatsData`）。
//!
//! 通知是「边沿触发 + 版本号」的尽力而为信号：订阅者错过通知也可以通过
//! 轮询/可见性刷新兜底，因此这里不做持久化、不保证投递顺序。

use std::sync::{Arc, Mutex, OnceLock};

/// 变更回调：无参数、无返回值；回调内 panic 会被捕获，避免拖垮扫描线程。
type ChangeListener = Arc<dyn Fn() + Send + Sync + 'static>;

struct UsageEventsHub {
    next_id: u64,
    version: u64,
    listeners: Vec<(u64, ChangeListener)>,
}

impl UsageEventsHub {
    fn new() -> Self {
        Self {
            next_id: 1,
            version: 0,
            listeners: Vec::new(),
        }
    }
}

static HUB: OnceLock<Mutex<UsageEventsHub>> = OnceLock::new();

fn hub() -> &'static Mutex<UsageEventsHub> {
    HUB.get_or_init(|| Mutex::new(UsageEventsHub::new()))
}

/// 订阅用量记录变更；返回订阅 id，可用 [`unsubscribe`] 取消。
pub fn subscribe<F>(listener: F) -> u64
where
    F: Fn() + Send + Sync + 'static,
{
    let mut hub = hub().lock().expect("usage events hub lock poisoned");
    let id = hub.next_id;
    hub.next_id += 1;
    hub.listeners.push((id, Arc::new(listener)));
    id
}

/// 取消订阅；id 不存在时为空操作。
pub fn unsubscribe(id: u64) {
    if let Ok(mut hub) = hub().lock() {
        hub.listeners.retain(|(listener_id, _)| *listener_id != id);
    }
}

/// 记录变更版本号（每次 [`notify_records_changed`] 自增），便于测试与调试。
pub fn version() -> u64 {
    hub().lock().map(|h| h.version).unwrap_or(0)
}

/// 通知所有订阅者「用量记录已写入/回填」。
///
/// 由 `scan_and_merge` 在确实有新增或回填落盘后调用；回调 panic 被隔离，
/// 不影响记录保存主流程。回调在锁外执行（仅做通道 send / emit），避免持锁回调
/// 再次 subscribe 造成死锁。
pub fn notify_records_changed() {
    let snapshot: Vec<ChangeListener> = {
        let mut hub = hub().lock().expect("usage events hub lock poisoned");
        hub.version += 1;
        hub.listeners.iter().map(|(_, listener)| listener.clone()).collect()
    };
    for listener in snapshot {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| listener()));
        if result.is_err() {
            // 回调 panic 不应影响其他订阅者；记录到 stderr 便于排查。
            eprintln!("[usage_stats_events] listener panicked during notify");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn subscribe_notify_unsubscribe_lifecycle() {
        let calls = Arc::new(AtomicU64::new(0));
        let calls_clone = calls.clone();
        let id = subscribe(move || {
            calls_clone.fetch_add(1, Ordering::SeqCst);
        });
        // 全局中枢被同进程其它测试共享，version 只断言相对增量。
        let version_before = version();
        notify_records_changed();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(version(), version_before + 1);
        notify_records_changed();
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(version(), version_before + 2);
        unsubscribe(id);
        notify_records_changed();
        assert_eq!(calls.load(Ordering::SeqCst), 2, "取消订阅后不应再收到通知");
    }

    #[test]
    fn notify_isolates_panicking_listener() {
        let ok = Arc::new(AtomicU64::new(0));
        let ok_clone = ok.clone();
        let bad_id = subscribe(|| panic!("boom"));
        let ok_id = subscribe(move || {
            ok_clone.fetch_add(1, Ordering::SeqCst);
        });
        notify_records_changed();
        assert_eq!(ok.load(Ordering::SeqCst), 1, "panic 回调不应阻断其他订阅者");
        unsubscribe(bad_id);
        unsubscribe(ok_id);
    }
}
