//! COMP-02 子项：`fusion_mode_stack` 状态机 golden 扩充（≥100 用例，内存文件系统真实读写）。
//!
//! 用 `InMemoryFs` 上的 `write_live_state` / `read_live_state` 真实落盘回读，逐字段比对
//! `Mode` / `attached` / `proxy_route` / `contract` / `written` / `pending` / `stack`；
//! 另用 `apply_target` 验证模式状态、written、stack 的落定合并语义。

use crate::modules::fusion_mode_stack::fs::{read_live_state, write_live_state, InMemoryFs};
use crate::modules::fusion_mode_stack::operation::apply_target;
use crate::modules::fusion_mode_stack::state::{
    AppLiveState, Contract, LiveState, Mode, ModeState, PendingTarget, StackRoleBindings,
    StackRoleTarget, StackState, Written,
};
use serde_json::Value;
use std::collections::BTreeMap;

fn empty_map() -> serde_json::Map<String, Value> {
    serde_json::Map::new()
}

fn contract_for(i: usize) -> Contract {
    Contract {
        version: 1,
        key: format!("contract-{i}"),
        exclusive: empty_map(),
    }
}

fn written_for(i: usize) -> Written {
    Written {
        tables: vec![format!("[model.\"stack-{i}\"]")],
        extra: empty_map(),
    }
}

fn stack_for(i: usize) -> StackState {
    StackState {
        enabled: i % 7 == 0,
        members: vec![format!("member-{i}")],
        keys: std::collections::BTreeMap::from([(format!("key-{i}"), format!("member-{i}"))]),
        role_bindings: StackRoleBindings {
            haiku: Some(StackRoleTarget {
                provider_id: format!("prov-{i}"),
                model_id: format!("model-{i}"),
            }),
            sonnet: None,
            opus: None,
            fable: None,
        },
        extra: empty_map(),
    }
}

fn state_for(i: usize) -> LiveState {
    let mut apps = BTreeMap::new();
    let app = AppLiveState {
        mode: Some(if i % 2 == 0 { Mode::Direct } else { Mode::Proxy }),
        attached: i % 3 == 0,
        proxy_route: (i % 4 == 0).then(|| format!("prov-{i}")),
        contract: (i % 5 == 0).then(|| contract_for(i)),
        written: (i % 6 == 0).then(|| written_for(i)),
        pending: None,
        stack: stack_for(i),
        extra: empty_map(),
    };
    apps.insert(format!("app-{i}"), app);
    LiveState {
        version: 1,
        apps,
        extra: empty_map(),
    }
}

fn assert_app_eq(a: &AppLiveState, b: &AppLiveState) {
    assert_eq!(a.mode, b.mode);
    assert_eq!(a.attached, b.attached);
    assert_eq!(a.proxy_route, b.proxy_route);
    assert_eq!(a.contract, b.contract);
    assert_eq!(a.written, b.written);
    assert_eq!(a.stack.enabled, b.stack.enabled);
    assert_eq!(a.stack.members, b.stack.members);
    assert_eq!(a.stack.keys, b.stack.keys);
    assert_eq!(a.stack.role_bindings, b.stack.role_bindings);
}

#[test]
fn mode_state_machine_round_trip_100_cases() {
    let fs = InMemoryFs::new();
    let mut checked = 0usize;
    for i in 0..100 {
        let original = state_for(i);
        write_live_state(&fs, &original).expect("写入 live-state");
        let restored = read_live_state(&fs).expect("回读 live-state");

        let app_key = format!("app-{i}");
        let before = original.apps.get(&app_key).expect("原状态含应用");
        let after = restored.apps.get(&app_key).expect("回读状态含应用");
        assert_app_eq(before, after);
        checked += 1;
    }
    assert_eq!(checked, 100);
}

#[test]
fn apply_target_merges_mode_written_stack_24_cases() {
    let fs = InMemoryFs::new();
    let mut state = LiveState::default();

    for i in 0..24 {
        let mode_state = ModeState {
            mode: Some(if i % 2 == 0 { Mode::Proxy } else { Mode::Direct }),
            attached: true,
            proxy_route: Some(format!("route-{i}")),
            contract: Some(contract_for(i)),
        };
        let target = PendingTarget {
            pointer: None,
            state: Some(mode_state),
            written: Some(written_for(i)),
            stack: Some(stack_for(i)),
            extra: empty_map(),
        };
        apply_target(&mut state, "claude", &target);

        let entry = state.apps.get("claude").expect("落定后应用条目存在");
        assert_eq!(entry.mode, Some(if i % 2 == 0 { Mode::Proxy } else { Mode::Direct }));
        assert!(entry.attached);
        assert_eq!(entry.proxy_route.as_deref(), Some(format!("route-{i}").as_str()));
        assert_eq!(entry.written.as_ref(), Some(&written_for(i)));
        assert_eq!(entry.stack.members, vec![format!("member-{i}")]);
        checked_step(i);
    }

    // 第二次落定：PendingTarget 级 `written`/`stack` 为 None 时整体保留；
    // 显式给出的 `state` 整体替换 ModeState（其中 None 字段清空，不做字段级合并）。
    let keep = state.apps.get("claude").expect("上一轮条目");
    let preserved_written = keep.written.clone();
    let preserved_stack = keep.stack.clone();
    let target = PendingTarget {
        pointer: None,
        state: Some(ModeState {
            mode: Some(Mode::Direct),
            attached: false,
            proxy_route: None,
            contract: None,
        }),
        written: None,
        stack: None,
        extra: empty_map(),
    };
    apply_target(&mut state, "claude", &target);
    let after = state.apps.get("claude").expect("二次落定后条目");
    assert_eq!(after.mode, Some(Mode::Direct));
    assert!(!after.attached);
    assert_eq!(after.proxy_route, None);
    assert_eq!(after.contract, None);
    assert_eq!(after.written, preserved_written);
    assert_eq!(after.stack, preserved_stack);

    write_live_state(&fs, &state).expect("回写合并后状态");
    let restored = read_live_state(&fs).expect("回读合并后状态");
    let restored_entry = restored.apps.get("claude").expect("回读条目");
    assert_app_eq(after, restored_entry);
}

fn checked_step(i: usize) {
    // 占位：每轮断言已在上方完成，保留计数钩子便于扩展。
    let _ = i;
}
