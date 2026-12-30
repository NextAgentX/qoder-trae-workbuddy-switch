//! `toast_router` 单测：按钮白名单路由、default 兜底、过期忽略、幂等消费。

use super::*;

fn sample() -> ToastNotification {
    ToastNotification::new(
        "n1".to_string(),
        vec![
            ToastButton { id: "save".to_string(), label: "Save".to_string() },
            ToastButton { id: "discard".to_string(), label: "Discard".to_string() },
        ],
        Some("default".to_string()),
        None,
    )
}

#[test]
fn toast_activation_routes_named_button() {
    let mut n = sample();
    let out = n.resolve(&ToastActivation { action_id: "save".to_string(), label: "Save".to_string() }, 1000);
    assert_eq!(out, ToastOutcome::Activated { action_id: "save".to_string() });
    assert!(n.is_consumed());
}

#[test]
fn toast_activation_default_fallback() {
    // 不在白名单的 action id 走 default 兜底。
    let mut n = sample();
    let out = n.resolve(&ToastActivation { action_id: "ghost".to_string(), label: "?".to_string() }, 1000);
    assert_eq!(out, ToastOutcome::Activated { action_id: "default".to_string() });

    // 空 action id 走 default。
    let mut n2 = sample();
    let out2 = n2.resolve(&ToastActivation { action_id: String::new(), label: String::new() }, 1000);
    assert_eq!(out2, ToastOutcome::Activated { action_id: "default".to_string() });
}

#[test]
fn toast_expired_ignored() {
    let mut n = ToastNotification::new(
        "n1".to_string(),
        vec![ToastButton { id: "save".to_string(), label: "Save".to_string() }],
        None,
        Some(500),
    );
    let out = n.resolve(&ToastActivation { action_id: "save".to_string(), label: "Save".to_string() }, 1000);
    assert_eq!(out, ToastOutcome::IgnoredExpired);
    assert!(!n.is_consumed());
}

#[test]
fn toast_consumed_idempotent() {
    let mut n = sample();
    let first = n.resolve(&ToastActivation { action_id: "save".to_string(), label: "Save".to_string() }, 1000);
    assert_eq!(first, ToastOutcome::Activated { action_id: "save".to_string() });
    let second = n.resolve(&ToastActivation { action_id: "save".to_string(), label: "Save".to_string() }, 1000);
    assert_eq!(second, ToastOutcome::AlreadyConsumed);
}

#[test]
fn toast_dismissed_no_default() {
    let mut n = ToastNotification::new(
        "n1".to_string(),
        vec![ToastButton { id: "save".to_string(), label: "Save".to_string() }],
        None,
        None,
    );
    let out = n.resolve(&ToastActivation { action_id: "ghost".to_string(), label: "?".to_string() }, 1000);
    assert_eq!(out, ToastOutcome::Dismissed);
    assert!(!n.is_consumed());
}

#[test]
fn toast_default_empty_without_default_action() {
    let mut n = ToastNotification::new("n1".to_string(), vec![], None, None);
    let out = n.resolve(&ToastActivation { action_id: String::new(), label: String::new() }, 1000);
    assert_eq!(out, ToastOutcome::DefaultActivated);
    assert!(!n.is_consumed());
}
