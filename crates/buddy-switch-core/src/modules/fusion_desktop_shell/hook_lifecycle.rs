//! 退出序列显式注销 `WH_CBT` 等钩子的状态机。
//!
//! 上游事故对照：Magpie `internal/gui/noactivate_windows.go` 在主线程安装线程局部
//! `WH_CBT` 钩子压低隐藏窗口的激活；若进程退出前未 `UnhookWindowsHookEx`，
//! `ExitProcess` 的 FLS 清理（`msctf!CicFlsCallback`）销毁线程 IME 窗口时会把
//! `HCBT_DESTROYWND` 回调进已退出的 Go 运行时，触发 `exitsyscall: syscall frame is
//! no longer valid`，`runtime.exit` 死锁（issue #6705，`TestUnhookNoActivatePreventsExitDeadlock`）。
//!
//! 本状态机把每个已安装钩子的注销动作交给可注入的 [`UnhookExecutor`]：
//! 退出序列逐个注销、单项失败不阻断其余钩子、二次退出幂等；迟到钩子回调在钩子已
//! 注销后直接忽略，不触碰已释放的窗口上下文。

use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// 钩子类型（Windows SDK 标准原生 ID）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HookKind {
    /// `WH_CBT = 5`。
    Cbt,
    /// `WH_KEYBOARD_LL = 13`。
    KeyboardLowLevel,
    /// `WH_MOUSE_LL = 14`。
    MouseLowLevel,
    /// `WH_CALLWNDPROC = 4`。
    CallWndProc,
}

impl HookKind {
    /// 对应的 Windows SDK 原生钩子常量值。
    pub const fn native_id(self) -> u32 {
        match self {
            HookKind::Cbt => 5,
            HookKind::KeyboardLowLevel => 13,
            HookKind::MouseLowLevel => 14,
            HookKind::CallWndProc => 4,
        }
    }
}

/// 钩子回调上下文：用 [`Arc`] 持有，退出注销后由管理器统一释放，测试可用
/// `Arc::strong_count` 验证无循环引用残留。
#[derive(Debug, Default)]
pub struct HookContext {
    pub label: String,
}

/// 已注册钩子的台账条目。
pub struct HookEntry {
    pub hook_id: u32,
    pub kind: HookKind,
    /// 注入的原生 OS 句柄或测试 token。
    pub native_handle_token: u64,
    pub active: bool,
    /// 安装途径标记（如 `main-thread` / `low-level`）。
    pub installed_via: String,
    context: Option<Arc<HookContext>>,
}

/// 注销执行器抽象：生产装配层可包真实 `UnhookWindowsHookEx`，测试用 spy 闭包记录调用。
pub trait UnhookExecutor {
    /// 注销指定钩子；返回 `Err` 时管理器继续注销其余钩子，不中断退出序列。
    fn unhook(&mut self, hook_id: u32, token: u64) -> Result<(), String>;
}

/// 把 `FnMut(u32, u64) -> Result<(), String>` 适配为 [`UnhookExecutor`]。
pub struct ClosureUnhook<F>
where
    F: FnMut(u32, u64) -> Result<(), String>,
{
    pub f: F,
}

impl<F> UnhookExecutor for ClosureUnhook<F>
where
    F: FnMut(u32, u64) -> Result<(), String>,
{
    fn unhook(&mut self, hook_id: u32, token: u64) -> Result<(), String> {
        (self.f)(hook_id, token)
    }
}

/// 迟到钩子回调的处置结论。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CallbackDisposition {
    /// 钩子仍活跃：继续转发/调用下一钩子。
    ForwardActive,
    /// 钩子已注销：忽略迟到回调，不触碰已释放的窗口上下文。
    IgnoreStale,
}

/// 退出序列注销报告。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShutdownReport {
    /// 成功注销的 `(hook_id, token)` 列表。
    pub unhooked: Vec<(u32, u64)>,
    /// 注销失败的钩子 token 列表（失败不阻断其余）。
    pub failed_tokens: Vec<u64>,
    /// 退出序列是否已跑完。
    pub shutdown_completed: bool,
    /// 是否为二次及以上调用（幂等，未再触发 executor）。
    pub already_completed: bool,
    /// executor 被调用的总次数。
    pub call_count: usize,
}

/// 钩子生命周期管理器。
pub struct HookLifecycleManager {
    entries: Vec<HookEntry>,
    executor: Box<dyn UnhookExecutor>,
    shutdown_completed: bool,
    calls: Vec<(u32, u64)>,
    attempt_count: usize,
}

impl HookLifecycleManager {
    /// 用给定注销执行器新建管理器。
    pub fn new(executor: Box<dyn UnhookExecutor>) -> Self {
        Self {
            entries: Vec::new(),
            executor,
            shutdown_completed: false,
            calls: Vec::new(),
            attempt_count: 0,
        }
    }

    /// 登记一个已安装钩子。
    pub fn register(
        &mut self,
        hook_id: u32,
        kind: HookKind,
        native_handle_token: u64,
        installed_via: String,
        context: Option<Arc<HookContext>>,
    ) {
        self.entries.push(HookEntry {
            hook_id,
            kind,
            native_handle_token,
            active: true,
            installed_via,
            context,
        });
    }

    /// 当前活跃钩子数。
    pub fn active_count(&self) -> usize {
        self.entries.iter().filter(|e| e.active).count()
    }

    /// 退出序列：逐个注销仍活跃的钩子；单项失败记入 `failed_tokens` 并继续；
    /// 跑完后释放全部上下文 `Arc`，并标记 `shutdown_completed`。
    ///
    /// 再次调用幂等：executor 调用次数不再增加，报告 `already_completed = true`。
    pub fn shutdown_sequence(&mut self) -> ShutdownReport {
        if self.shutdown_completed {
            return ShutdownReport {
                unhooked: self.calls.clone(),
                failed_tokens: Vec::new(),
                shutdown_completed: true,
                already_completed: true,
                call_count: self.attempt_count,
            };
        }

        let mut unhooked: Vec<(u32, u64)> = Vec::new();
        let mut failed_tokens: Vec<u64> = Vec::new();

        for entry in self.entries.iter_mut() {
            if !entry.active {
                continue;
            }
            self.attempt_count += 1;
            match self
                .executor
                .unhook(entry.hook_id, entry.native_handle_token)
            {
                Ok(()) => {
                    entry.active = false;
                    self.calls.push((entry.hook_id, entry.native_handle_token));
                    unhooked.push((entry.hook_id, entry.native_handle_token));
                }
                Err(_) => {
                    failed_tokens.push(entry.native_handle_token);
                }
            }
        }

        // 释放上下文 Arc：即使注销失败，退出阶段也不再保留窗口上下文引用。
        for entry in self.entries.iter_mut() {
            entry.context.take();
        }

        self.shutdown_completed = true;

        ShutdownReport {
            unhooked,
            failed_tokens,
            shutdown_completed: true,
            already_completed: false,
            call_count: self.attempt_count,
        }
    }

    /// 收到钩子回调时判定处置：token 对应的钩子仍活跃才转发，否则忽略迟到回调。
    pub fn callback_disposition(&self, token: u64) -> CallbackDisposition {
        match self.entries.iter().find(|e| e.native_handle_token == token) {
            Some(entry) if entry.active => CallbackDisposition::ForwardActive,
            _ => CallbackDisposition::IgnoreStale,
        }
    }

    /// 已登记钩子的强引用总数（测试核对上下文无残留用）。
    pub fn context_strong_count(&self) -> usize {
        self.entries
            .iter()
            .filter_map(|e| e.context.as_ref().map(Arc::strong_count))
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct SpyUnhook {
        calls: Vec<(u32, u64)>,
        fail_tokens: Vec<u64>,
    }

    impl UnhookExecutor for SpyUnhook {
        fn unhook(&mut self, hook_id: u32, token: u64) -> Result<(), String> {
            self.calls.push((hook_id, token));
            if self.fail_tokens.contains(&token) {
                return Err("spy: forced unhook failure".to_string());
            }
            Ok(())
        }
    }

    #[test]
    fn shutdown_unhooks_every_active_hook_once() {
        let mut manager = HookLifecycleManager::new(Box::new(SpyUnhook {
            calls: Vec::new(),
            fail_tokens: Vec::new(),
        }));
        manager.register(1, HookKind::Cbt, 101, "main-thread".into(), None);
        manager.register(2, HookKind::KeyboardLowLevel, 102, "low-level".into(), None);
        manager.register(3, HookKind::MouseLowLevel, 103, "low-level".into(), None);

        let report = manager.shutdown_sequence();
        assert_eq!(report.unhooked.len(), 3);
        assert_eq!(report.failed_tokens, Vec::<u64>::new());
        assert_eq!(report.call_count, 3);
        assert_eq!(manager.active_count(), 0);
    }

    #[test]
    fn single_failure_does_not_block_remaining_hooks() {
        let mut manager = HookLifecycleManager::new(Box::new(SpyUnhook {
            calls: Vec::new(),
            fail_tokens: vec![202],
        }));
        manager.register(1, HookKind::Cbt, 201, "main-thread".into(), None);
        manager.register(2, HookKind::CallWndProc, 202, "main-thread".into(), None);
        manager.register(3, HookKind::Cbt, 203, "main-thread".into(), None);

        let report = manager.shutdown_sequence();
        assert_eq!(report.failed_tokens, vec![202]);
        assert_eq!(report.unhooked.len(), 2);
        assert_eq!(report.call_count, 3);
    }

    #[test]
    fn second_shutdown_is_idempotent() {
        let mut manager = HookLifecycleManager::new(Box::new(SpyUnhook {
            calls: Vec::new(),
            fail_tokens: Vec::new(),
        }));
        manager.register(1, HookKind::Cbt, 301, "main-thread".into(), None);

        let first = manager.shutdown_sequence();
        let call_count_after_first = first.call_count;
        let second = manager.shutdown_sequence();
        assert!(second.already_completed);
        assert_eq!(second.call_count, call_count_after_first);
    }

    #[test]
    fn stale_callback_after_unhook_is_ignored() {
        let mut manager = HookLifecycleManager::new(Box::new(SpyUnhook {
            calls: Vec::new(),
            fail_tokens: Vec::new(),
        }));
        manager.register(1, HookKind::Cbt, 401, "main-thread".into(), None);
        assert_eq!(
            manager.callback_disposition(401),
            CallbackDisposition::ForwardActive
        );
        manager.shutdown_sequence();
        assert_eq!(
            manager.callback_disposition(401),
            CallbackDisposition::IgnoreStale
        );
        assert_eq!(
            manager.callback_disposition(999),
            CallbackDisposition::IgnoreStale
        );
    }

    #[test]
    fn arc_context_is_released_after_shutdown() {
        let context = Arc::new(HookContext {
            label: "cbt".to_string(),
        });
        let mut manager = HookLifecycleManager::new(Box::new(SpyUnhook {
            calls: Vec::new(),
            fail_tokens: Vec::new(),
        }));
        manager.register(1, HookKind::Cbt, 501, "main-thread".into(), Some(context.clone()));
        assert_eq!(Arc::strong_count(&context), 2);

        manager.shutdown_sequence();
        assert_eq!(Arc::strong_count(&context), 1);
        assert_eq!(manager.context_strong_count(), 0);
    }

    #[test]
    fn hook_kind_native_ids_match_sdk() {
        assert_eq!(HookKind::Cbt.native_id(), 5);
        assert_eq!(HookKind::KeyboardLowLevel.native_id(), 13);
        assert_eq!(HookKind::MouseLowLevel.native_id(), 14);
        assert_eq!(HookKind::CallWndProc.native_id(), 4);
    }
}
