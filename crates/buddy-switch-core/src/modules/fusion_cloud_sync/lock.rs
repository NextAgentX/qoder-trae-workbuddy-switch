//! 远端同步锁：TTL 过期判定与持有者校验。
//!
//! 上游锚点：`internal/davsync/lock.go` 锁互斥语义（行 13-14：另一同步进行中
//! 拒绝等待）与 `davsync.go` 状态里的活跃写记录。本内核把锁记录抽象为可注入
//! trait，TTL 由 `now_ms` 显式注入（测试传固定常量，保证确定性）。

use std::cell::RefCell;
use std::rc::Rc;

use super::types::RemoteError;

/// 远端锁记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteLock {
    /// 持有者设备 id。
    pub holder: String,
    /// 锁令牌（释放 / 校验用）。
    pub token: String,
    /// 获得锁的毫秒时间戳（注入）。
    pub issued_at_ms: u64,
    /// 存活时长（毫秒）。
    pub ttl_ms: u64,
}

impl RemoteLock {
    pub fn new(holder: impl Into<String>, token: impl Into<String>, issued_at_ms: u64, ttl_ms: u64) -> Self {
        Self {
            holder: holder.into(),
            token: token.into(),
            issued_at_ms,
            ttl_ms,
        }
    }

    /// 锁是否已过 TTL（上游 `stallAfter` 类陈旧判定：过期锁可被其它持有者接管）。
    pub fn is_stale(&self, now_ms: u64) -> bool {
        now_ms >= self.issued_at_ms.saturating_add(self.ttl_ms)
    }

    /// 剩余有效毫秒（过期为 0）。
    pub fn remaining_ms(&self, now_ms: u64) -> u64 {
        if self.is_stale(now_ms) {
            0
        } else {
            self.issued_at_ms + self.ttl_ms - now_ms
        }
    }

    /// 令牌是否匹配。
    pub fn matches(&self, token: &str) -> bool {
        self.token == token
    }
}

/// 锁存储抽象（内存实现供测试；真实后端可映射为远端锁对象 / 租约）。
pub trait LockStore {
    /// 尝试获取锁：被其它活跃持有者持有时返回 `Locked`；陈旧锁可接管。
    fn try_acquire(
        &mut self,
        holder: &str,
        token: &str,
        ttl_ms: u64,
        now_ms: u64,
    ) -> Result<(), RemoteError>;

    /// 释放锁：令牌必须匹配。
    fn release(&mut self, holder: &str, token: &str) -> Result<(), RemoteError>;

    /// 当前锁记录（含已过期但未释放的残留）。
    fn current(&self) -> Option<&RemoteLock>;
}

/// 内存锁keeper。
#[derive(Debug, Clone, Default)]
pub struct InMemoryLockKeeper {
    lock: Option<RemoteLock>,
}

impl InMemoryLockKeeper {
    pub fn new() -> Self {
        Self::default()
    }
}

impl LockStore for InMemoryLockKeeper {
    fn try_acquire(
        &mut self,
        holder: &str,
        token: &str,
        ttl_ms: u64,
        now_ms: u64,
    ) -> Result<(), RemoteError> {
        match &self.lock {
            Some(existing) if !existing.is_stale(now_ms) && existing.holder != holder => {
                Err(RemoteError::Locked)
            }
            _ => {
                self.lock = Some(RemoteLock::new(holder, token, now_ms, ttl_ms));
                Ok(())
            }
        }
    }

    fn release(&mut self, holder: &str, token: &str) -> Result<(), RemoteError> {
        match &self.lock {
            Some(l) if l.holder == holder && l.matches(token) => {
                self.lock = None;
                Ok(())
            }
            Some(_) => Err(RemoteError::Locked),
            None => Ok(()),
        }
    }

    fn current(&self) -> Option<&RemoteLock> {
        self.lock.as_ref()
    }
}

/// 共享引用计数包装：多引擎在同一进程内共享内存锁 keeper（测试 / 单进程注入用）。
impl LockStore for Rc<RefCell<InMemoryLockKeeper>> {
    fn try_acquire(
        &mut self,
        holder: &str,
        token: &str,
        ttl_ms: u64,
        now_ms: u64,
    ) -> Result<(), RemoteError> {
        self.borrow_mut()
            .try_acquire(holder, token, ttl_ms, now_ms)
    }

    fn release(&mut self, holder: &str, token: &str) -> Result<(), RemoteError> {
        self.borrow_mut().release(holder, token)
    }

    fn current(&self) -> Option<&RemoteLock> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_ttl_expiry() {
        let l = RemoteLock::new("dev-a", "tok-1", 1000, 5000);
        assert!(!l.is_stale(2000));
        assert_eq!(l.remaining_ms(2000), 4000);
        assert!(l.is_stale(6000));
        assert_eq!(l.remaining_ms(6000), 0);
    }

    #[test]
    fn acquire_rejects_active_other_holder() {
        let mut k = InMemoryLockKeeper::new();
        k.try_acquire("dev-a", "tok-a", 5000, 1000).unwrap();
        let err = k.try_acquire("dev-b", "tok-b", 5000, 2000).unwrap_err();
        assert_eq!(err, RemoteError::Locked);
    }

    #[test]
    fn acquire_takes_over_stale_lock() {
        let mut k = InMemoryLockKeeper::new();
        k.try_acquire("dev-a", "tok-a", 1000, 1000).unwrap();
        // 过期后 dev-b 可接管
        k.try_acquire("dev-b", "tok-b", 5000, 3000).unwrap();
        assert_eq!(k.current().unwrap().holder, "dev-b");
    }

    #[test]
    fn same_holder_reacquires() {
        let mut k = InMemoryLockKeeper::new();
        k.try_acquire("dev-a", "tok-a", 1000, 1000).unwrap();
        k.try_acquire("dev-a", "tok-a2", 2000, 1500).unwrap();
        assert_eq!(k.current().unwrap().token, "tok-a2");
    }

    #[test]
    fn release_requires_matching_token() {
        let mut k = InMemoryLockKeeper::new();
        k.try_acquire("dev-a", "tok-a", 5000, 1000).unwrap();
        assert!(k.release("dev-a", "wrong").is_err());
        assert!(k.release("dev-a", "tok-a").is_ok());
        assert!(k.current().is_none());
        // 重复释放幂等
        assert!(k.release("dev-a", "tok-a").is_ok());
    }
}
