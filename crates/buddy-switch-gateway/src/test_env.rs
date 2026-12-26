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

/// 同时隔离 `BUDDY_SWITCH_HOME` 与若干额外 env 键（与 HomeEnvGuard / EnvVarGuard 共用同一把锁，
/// 因此**不能**与它们嵌套持有——同一用例内需要 home + 额外 env 时用本守卫一次设齐）。
/// drop 时按逆序还原全部 env 并清理临时 home 目录。
#[cfg(test)]
pub(crate) struct IsolatedEnvGuard {
    _lock: MutexGuard<'static, ()>,
    previous: Vec<(&'static str, Option<std::ffi::OsString>)>,
    pub(crate) home: std::path::PathBuf,
}

#[cfg(test)]
impl IsolatedEnvGuard {
    pub(crate) fn set(home: std::path::PathBuf, vars: &[(&'static str, String)]) -> Self {
        let lock = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        std::fs::create_dir_all(&home).ok();
        let mut previous = Vec::with_capacity(vars.len() + 1);
        previous.push(("BUDDY_SWITCH_HOME", std::env::var_os("BUDDY_SWITCH_HOME")));
        std::env::set_var("BUDDY_SWITCH_HOME", &home);
        for (key, value) in vars {
            previous.push((*key, std::env::var_os(key)));
            std::env::set_var(key, value);
        }
        Self {
            _lock: lock,
            previous,
            home,
        }
    }
}

#[cfg(test)]
impl Drop for IsolatedEnvGuard {
    fn drop(&mut self) {
        for (key, value) in self.previous.drain(..).rev() {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// 测试专用：拼接某目录下所有 `.rs` 文件（按文件名排序），模拟 B2 目录化拆分后的源码集合。
///
/// 背景：`src-tauri/src/commands.rs` 与 `crates/buddy-switch-server/src/api.rs` 已被
/// 拆成 `src-tauri/src/commands/`、`crates/buddy-switch-server/src/api/` 目录；跨 crate
/// 接线护栏（`catalog_probe` / `model_probe` 的 `both_hosts_wire_*`）不能再读已删除的单文件。
/// 与 B2 tauri 侧 `all_command_sources()` 同构：排序后逐文件读取并以换行拼接。
///
/// 目录缺失 / 无 `.rs` 时返回空串（调用方 `assert!(combined.contains(marker))` 会失败并
/// 给出 marker 缺失信息，而不是在 `read_to_string` 处 panic）。
#[cfg(test)]
pub(crate) fn concat_rs_dir(dir: &std::path::Path) -> String {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return String::new();
    };
    let mut paths: Vec<std::path::PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("rs"))
        .collect();
    paths.sort();
    let mut combined = String::new();
    for path in paths {
        if let Ok(text) = std::fs::read_to_string(&path) {
            combined.push_str(&text);
            combined.push('\n');
        }
    }
    combined
}
