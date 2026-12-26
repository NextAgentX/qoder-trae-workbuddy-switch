//! 来源 / 账号级并发与 RPM 排队闸（P5 第 2 项）。
//!
//! 与 Key 维度并发（`key_budget` + `GatePermit`）互补：这里限制的是**同一来源 / 同一上游账号**
//! 同时在途的请求数与每分钟请求数，避免多把 Key 并发打爆同一来源。
//!
//! 语义：
//! - 并发满或 RPM 窗口满 ⇒ 排队等待（不直接失败）；
//! - 等待超过 `max_wait` ⇒ 返回 429 `source_rate_limited`（调用方按来源映射错误）；
//! - 并发槽在 permit drop 时归还；RPM 为滑动 60s 窗口（进程内，重启清零）。

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

struct ThrottleState {
    sem: Arc<Semaphore>,
    rpm: Mutex<VecDeque<Instant>>,
    /// 当前在并发闸上排队等待的请求数（不含已持有票者）。
    waiting: Mutex<usize>,
}

static STATES: OnceLock<Mutex<HashMap<String, Arc<ThrottleState>>>> = OnceLock::new();

/// 排队闸许可；drop 时归还并发槽。
pub struct ThrottlePermit {
    _permit: OwnedSemaphorePermit,
}

fn state_for(key: &str, concurrency: usize) -> Arc<ThrottleState> {
    let map = STATES.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .entry(key.to_string())
        .or_insert_with(|| {
            Arc::new(ThrottleState {
                sem: Arc::new(Semaphore::new(concurrency.max(1))),
                rpm: Mutex::new(VecDeque::new()),
                waiting: Mutex::new(0),
            })
        })
        .clone()
}

/// 获取许可；`concurrency == 0` / `rpm == 0` 表示对应维度不限。
///
/// `key` 应包含作用域与限值（例如 `src|up:{id}|c8|r600`），限值变化时自动换桶。
/// 行为与旧版一致：不限制排队人数（等价于 [`Self::acquire_bounded`] 传 `queue_limit = None`）。
pub async fn acquire(
    key: &str,
    concurrency: usize,
    rpm: u32,
    max_wait: Duration,
) -> Result<ThrottlePermit, String> {
    acquire_bounded(key, concurrency, rpm, max_wait, None).await
}

/// 获取许可（带排队人数上限）。
///
/// - `queue_limit = None` / `Some(0)` ⇒ 排队人数不限（旧行为）；
/// - 否则当**排队等待者数（不含已持有票）**达到 `queue_limit` 时，后续请求立即返回
/// 「并发队列已满」错误（由调用方映射为 429 / 503），不再加入等待队列；
/// - `concurrency == 0` / `rpm == 0` 表示对应维度不限。
pub async fn acquire_bounded(
    key: &str,
    concurrency: usize,
    rpm: u32,
    max_wait: Duration,
    queue_limit: Option<usize>,
) -> Result<ThrottlePermit, String> {
    let state = if concurrency > 0 {
        Some(state_for(&format!("{key}|c{concurrency}"), concurrency))
    } else {
        None
    };
    let deadline = Instant::now() + max_wait;

    if let Some(state) = &state {
        let now = Instant::now();
        let remaining = deadline.saturating_duration_since(now);
        let permit = acquire_sem_bounded(
            state,
            remaining,
            queue_limit,
            "并发排队超时",
            "并发闸已关闭",
        )
        .await?;
        if rpm > 0 {
            return acquire_rpm(state, rpm, deadline, permit).await;
        }
        return Ok(ThrottlePermit { _permit: permit });
    }

    if rpm > 0 {
        // 无并发闸但有 RPM 闸：需要独立的半状态对象（并发数设 1 仅为构造许可）。
        let state = state_for(&format!("{key}|rpm{rpm}"), 1);
        let permit = acquire_sem_bounded(
            &state,
            deadline.saturating_duration_since(Instant::now()),
            queue_limit,
            "RPM 排队超时",
            "RPM 闸已关闭",
        )
        .await?;
        return acquire_rpm(&state, rpm, deadline, permit).await;
    }
    let state = state_for(&format!("{key}|nocc"), 1);
    // 无并发 / 无 RPM 闸：旧行为不设等待上限，直接拿票。
    let permit = state.sem.clone().acquire_owned().await.map_err(|_| "并发闸已关闭".to_string())?;
    Ok(ThrottlePermit { _permit: permit })
}

/// 在并发信号量上排队拿票；`queue_limit` 受限且等待者已满时立即拒绝。
async fn acquire_sem_bounded(
    state: &Arc<ThrottleState>,
    max_wait: Duration,
    queue_limit: Option<usize>,
    timeout_msg: &str,
    closed_msg: &str,
) -> Result<OwnedSemaphorePermit, String> {
    let unlimited = matches!(queue_limit, None | Some(0));
    if !unlimited {
        let limit = queue_limit.unwrap();
        {
            let mut waiting = state.waiting.lock().unwrap_or_else(|e| e.into_inner());
            if *waiting >= limit {
                return Err("并发队列已满".to_string());
            }
            *waiting += 1;
        }
        let result = tokio::time::timeout(max_wait, state.sem.clone().acquire_owned()).await;
        let mut waiting = state.waiting.lock().unwrap_or_else(|e| e.into_inner());
        *waiting = waiting.saturating_sub(1);
        match result {
            Ok(Ok(permit)) => Ok(permit),
            Ok(Err(_)) => Err(closed_msg.to_string()),
            Err(_) => Err(timeout_msg.to_string()),
        }
    } else {
        let result = tokio::time::timeout(max_wait, state.sem.clone().acquire_owned()).await;
        match result {
            Ok(Ok(permit)) => Ok(permit),
            Ok(Err(_)) => Err(closed_msg.to_string()),
            Err(_) => Err(timeout_msg.to_string()),
        }
    }
}

async fn acquire_rpm(
    state: &Arc<ThrottleState>,
    rpm: u32,
    deadline: Instant,
    permit: OwnedSemaphorePermit,
) -> Result<ThrottlePermit, String> {
    loop {
        let wait = {
            let mut guard = state.rpm.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            while let Some(front) = guard.front().copied() {
                if now.duration_since(front) >= Duration::from_secs(60) {
                    guard.pop_front();
                } else {
                    break;
                }
            }
            if guard.len() < rpm as usize {
                guard.push_back(now);
                return Ok(ThrottlePermit { _permit: permit });
            }
            guard
                .front()
                .copied()
                .map(|front| Duration::from_secs(60).saturating_sub(now.duration_since(front)))
                .unwrap_or(Duration::from_millis(50))
        };
        let now = Instant::now();
        if now + wait > deadline {
            return Err("RPM 排队超时".to_string());
        }
        tokio::time::sleep(wait.max(Duration::from_millis(10))).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn concurrency_queues_and_drop_releases() {
        let key = format!("test-{}", uuid::Uuid::new_v4().simple());
        let first = acquire(&key, 1, 0, Duration::from_millis(200)).await.unwrap();
        let waiter_key = key.clone();
        let waiter = tokio::spawn(async move {
            acquire(&waiter_key, 1, 0, Duration::from_millis(1000)).await
        });
        tokio::time::sleep(Duration::from_millis(30)).await;
        drop(first);
        assert!(waiter.await.unwrap().is_ok(), "释放后排队者应拿到槽位");
    }

    #[tokio::test]
    async fn concurrency_timeout_returns_error() {
        let key = format!("test-{}", uuid::Uuid::new_v4().simple());
        let _first = acquire(&key, 1, 0, Duration::from_millis(200)).await.unwrap();
        let err = acquire(&key, 1, 0, Duration::from_millis(30)).await.err();
        assert!(err.as_deref().unwrap_or("").contains("并发排队超时"));
    }

    #[tokio::test]
    async fn bounded_rejects_extra_waiters_when_queue_full_then_recovers() {
        let key = format!("test-bounded-{}", uuid::Uuid::new_v4().simple());
        // 第一张票被持有：waiting = 0。
        let first = acquire_bounded(&key, 1, 0, Duration::from_millis(500), Some(1))
            .await
            .unwrap();
        // 第二个：成为唯一排队者（waiting = 1），允许入队等待。
        let waiter_key = key.clone();
        let waiter = tokio::spawn(async move {
            acquire_bounded(&waiter_key, 1, 0, Duration::from_millis(1000), Some(1)).await
        });
        tokio::time::sleep(Duration::from_millis(30)).await;
        // 第三个：等待者已满 ⇒ 立即拒绝「队列已满」，不进入等待。
        let third = acquire_bounded(&key, 1, 0, Duration::from_millis(50), Some(1)).await;
        assert!(third.is_err(), "队列已满应立即拒绝");
        let third_err = third.err().unwrap();
        assert!(
            third_err.contains("队列已满"),
            "错误应为队列已满：{third_err}"
        );
        // 释放第一张票后，排队中的第二个应能拿到槽位。
        drop(first);
        assert!(waiter.await.unwrap().is_ok(), "释放后排队者应拿到槽位");
    }

    #[tokio::test]
    async fn bounded_none_limit_keeps_old_queuing_behavior() {
        let key = format!("test-bounded-none-{}", uuid::Uuid::new_v4().simple());
        let first = acquire_bounded(&key, 1, 0, Duration::from_millis(200), None)
            .await
            .unwrap();
        let waiter_key = key.clone();
        let waiter = tokio::spawn(async move {
            acquire_bounded(&waiter_key, 1, 0, Duration::from_millis(1000), None).await
        });
        tokio::time::sleep(Duration::from_millis(30)).await;
        // None 不限排队：第三个也能入队（不会立即「队列已满」）。
        let third = acquire_bounded(&key, 1, 0, Duration::from_millis(30), None).await;
        assert!(third.is_err(), "并发满 + 短等待 ⇒ 超时，而不是队列已满");
        assert!(third.err().unwrap().contains("并发排队超时"));
        drop(first);
        assert!(waiter.await.unwrap().is_ok());
    }
}