//! Toast 动作载荷路由与激活状态机（COMP-07 tasks 第 2 项剩余）。
//!
//! 对齐上游 Magpie fork `third_party/go-toast`（go-toast/v2 v2.0.3）的定制契约：上游删除了
//! PowerShell 兜底执行路径（防账户/厂商/目录名中的 `$(…)` 被当命令注入），拒绝时由上层走
//! 原生通知通道。本模块在 Rust core 只移植**动作载荷解析、按钮白名单路由、default 兜底、
//! 过期忽略、点击幂等消费**的纯状态机；GUI 弹窗渲染本身在前端 / 原生通知层，不在此触发。

/// 通知上注册的可点按钮。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastButton {
    pub id: String,
    pub label: String,
}

/// 一次点击激活事件的载荷（来自通知中心 / 原生回调）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastActivation {
    pub action_id: String,
    pub label: String,
}

/// 路由结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToastOutcome {
    /// 命中注册按钮（或兜底 default 动作），激活对应 action。
    Activated { action_id: String },
    /// 载荷未携带具体按钮，且通知没有注册 default 动作：空激活。
    DefaultActivated,
    /// 具名按钮不在白名单且无 default 兜底：丢弃。
    Dismissed,
    /// 通知已过期，点击忽略。
    IgnoredExpired,
    /// 该通知已被消费过一次：幂等忽略。
    AlreadyConsumed,
}

/// 一条待激活的桌面通知。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastNotification {
    pub id: String,
    pub buttons: Vec<ToastButton>,
    pub default_action: Option<String>,
    pub expires_at: Option<i64>,
    consumed: bool,
}

impl ToastNotification {
    pub fn new(
        id: String,
        buttons: Vec<ToastButton>,
        default_action: Option<String>,
        expires_at: Option<i64>,
    ) -> Self {
        Self {
            id,
            buttons,
            default_action,
            expires_at,
            consumed: false,
        }
    }

    /// 是否已消费（幂等）。
    pub fn is_consumed(&self) -> bool {
        self.consumed
    }

    /// 解析一次点击：过期忽略 → 已消费幂等 → 按钮白名单 → default 兜底 → 丢弃。
    /// 成功激活时标记已消费；其余结果不改变消费状态。
    pub fn resolve(&mut self, activation: &ToastActivation, now: i64) -> ToastOutcome {
        if self.consumed {
            return ToastOutcome::AlreadyConsumed;
        }
        if let Some(exp) = self.expires_at {
            if now > exp {
                return ToastOutcome::IgnoredExpired;
            }
        }

        let named = activation.action_id.trim();
        if named.is_empty() {
            return match &self.default_action {
                Some(def) => {
                    self.consumed = true;
                    ToastOutcome::Activated {
                        action_id: def.clone(),
                    }
                }
                None => ToastOutcome::DefaultActivated,
            };
        }

        if self.buttons.iter().any(|b| b.id == named) {
            self.consumed = true;
            return ToastOutcome::Activated {
                action_id: named.to_string(),
            };
        }

        match &self.default_action {
            Some(def) => {
                self.consumed = true;
                ToastOutcome::Activated {
                    action_id: def.clone(),
                }
            }
            None => ToastOutcome::Dismissed,
        }
    }
}

#[cfg(test)]
mod tests;
