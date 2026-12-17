//! 测试隔离工具（仅 `cfg(test)`）。
//!
//! `BUDDY_SWITCH_HOME` 是进程级全局环境变量：并行跑的用例若各自 `set_var` 而不还原，
//! 会互相串台账路径。[`HomeEnvGuard`] 在拿到进程级互斥锁后记录旧值，并在 drop（含
//! panic 路径）时把环境变量还原、清理临时目录。

#[cfg(test)]
use std::sync::{Mutex, MutexGuard};

#[cfg(test)]
static ENV_LOCK: Mutex<()> = Mutex::new(());

/// 隔离 `BUDDY_SWITCH_HOME` 的守卫：drop 时还原旧值并清理目录。
#[cfg(test)]
pub(crate) struct HomeEnvGuard {
    _lock: MutexGuard<'static, ()>,
    previous_new: Option<std::ffi::OsString>,
    /// 隔离 home 目录；测试可读回拼子路径，drop 时整体清理。
    pub(crate) home: std::path::PathBuf,
}

#[cfg(test)]
impl HomeEnvGuard {
    /// 把 home 指向隔离目录；返回的守卫在结束时负责还原环境变量与清理目录。
    pub(crate) fn set(home: std::path::PathBuf) -> Self {
        let lock = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let previous_new = std::env::var_os("BUDDY_SWITCH_HOME");
        std::fs::create_dir_all(&home).ok();
        std::env::set_var("BUDDY_SWITCH_HOME", &home);
        Self {
            _lock: lock,
            previous_new,
            home,
        }
    }
}

#[cfg(test)]
impl Drop for HomeEnvGuard {
    fn drop(&mut self) {
        match self.previous_new.take() {
            Some(value) => std::env::set_var("BUDDY_SWITCH_HOME", value),
            None => std::env::remove_var("BUDDY_SWITCH_HOME"),
        }
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// 隔离任意进程级 env 键：拿到共享互斥锁后记录旧值，drop（含 panic 路径）时
/// 把原值还原（原本无值则移除）。适用于非 `BUDDY_SWITCH_HOME` 的开关类 env。
#[cfg(test)]
pub(crate) struct EnvVarGuard {
    _lock: MutexGuard<'static, ()>,
    key: &'static str,
    previous: Option<std::ffi::OsString>,
}

#[cfg(test)]
impl EnvVarGuard {
    /// 把 `key` 置为 `value`；返回的守卫在结束时负责还原旧值。
    pub(crate) fn set(key: &'static str, value: &str) -> Self {
        let lock = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let previous = std::env::var_os(key);
        std::env::set_var(key, value);
        Self {
            _lock: lock,
            key,
            previous,
        }
    }
}

#[cfg(test)]
impl Drop for EnvVarGuard {
    fn drop(&mut self) {
        match self.previous.take() {
            Some(value) => std::env::set_var(self.key, value),
            None => std::env::remove_var(self.key),
        }
    }
}
