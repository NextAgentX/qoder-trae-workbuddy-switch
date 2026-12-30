//! B5 补充断言套件（不计入生产逻辑，仅测试）。
//!
//! 覆盖 `apply_target` 落定合并语义、压缩解码边界、dotenv 三方方言已知行为、余额解析边界，
//! 以及路由选择器的可用性过滤与实例隔离。每条用例都有明确断言，不空跑。

use crate::modules::fusion_cfg_env::dotenv::{DotEnvDialect, DotEnvDocument};
use crate::modules::fusion_mode_stack::operation::apply_target;
use crate::modules::fusion_mode_stack::state::{
    Contract, LiveState, Mode, ModeState, PendingTarget, StackRoleBindings,
    StackRoleTarget, StackState, Written,
};
use crate::modules::fusion_routing_netproxy::strategies::{
    StrategyCandidate, StrategyContext, StrategySelector,
};
use crate::modules::fusion_wire_compression::decode::{
    decompress_body, DecodeLimits,
};
use crate::modules::providers_quota::parse_balance_amount;

fn plain(bytes: &[u8]) -> Vec<u8> {
    bytes.to_vec()
}

fn gzip_compress(plain: &[u8]) -> Vec<u8> {
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut enc, plain).expect("gzip 写入");
    enc.finish().expect("gzip 完成")
}

fn mode_state(mode: Option<Mode>, route: Option<&str>, contract: bool) -> ModeState {
    ModeState {
        mode,
        attached: mode == Some(Mode::Proxy),
        proxy_route: route.map(str::to_string),
        contract: contract.then(|| Contract {
            version: 1,
            key: "ct".to_string(),
            exclusive: serde_json::Map::new(),
        }),
    }
}

fn written(tag: &str) -> Written {
    Written {
        tables: vec![format!("[model.\"{tag}\"]")],
        extra: serde_json::Map::new(),
    }
}

fn stack(tag: &str) -> StackState {
    StackState {
        enabled: true,
        members: vec![format!("member-{tag}")],
        keys: std::collections::BTreeMap::from([(format!("key-{tag}"), format!("member-{tag}"))]),
        role_bindings: StackRoleBindings {
            haiku: Some(StackRoleTarget {
                provider_id: format!("prov-{tag}"),
                model_id: format!("model-{tag}"),
            }),
            sonnet: None,
            opus: None,
            fable: None,
        },
        extra: serde_json::Map::new(),
    }
}

// ---- apply_target 落定合并语义 ----

#[test]
fn apply_target_sets_mode_state_on_first_commit() {
    let mut state = LiveState::default();
    let target = PendingTarget {
        pointer: None,
        state: Some(mode_state(Some(Mode::Proxy), Some("route-a"), true)),
        written: Some(written("a")),
        stack: Some(stack("a")),
        extra: serde_json::Map::new(),
    };
    apply_target(&mut state, "claude", &target);
    let e = state.apps.get("claude").expect("条目已落定");
    assert_eq!(e.mode, Some(Mode::Proxy));
    assert!(e.attached);
    assert_eq!(e.proxy_route.as_deref(), Some("route-a"));
    assert!(e.contract.is_some());
    assert_eq!(e.written.as_ref(), Some(&written("a")));
    assert_eq!(e.stack.members, vec!["member-a".to_string()]);
}

#[test]
fn apply_target_state_replaces_route_and_contract_when_none() {
    let mut state = LiveState::default();
    let first = PendingTarget {
        pointer: None,
        state: Some(mode_state(Some(Mode::Proxy), Some("route-a"), true)),
        written: None,
        stack: None,
        extra: serde_json::Map::new(),
    };
    apply_target(&mut state, "claude", &first);
    let second = PendingTarget {
        pointer: None,
        state: Some(mode_state(Some(Mode::Direct), None, false)),
        written: None,
        stack: None,
        extra: serde_json::Map::new(),
    };
    apply_target(&mut state, "claude", &second);
    let e = state.apps.get("claude").expect("二次落定条目");
    assert_eq!(e.mode, Some(Mode::Direct));
    assert!(!e.attached);
    assert_eq!(e.proxy_route, None);
    assert_eq!(e.contract, None);
}

#[test]
fn apply_target_keeps_written_when_target_written_none() {
    let mut state = LiveState::default();
    let first = PendingTarget {
        pointer: None,
        state: Some(mode_state(Some(Mode::Proxy), Some("r"), false)),
        written: Some(written("keep")),
        stack: None,
        extra: serde_json::Map::new(),
    };
    apply_target(&mut state, "claude", &first);
    let second = PendingTarget {
        pointer: None,
        state: Some(mode_state(Some(Mode::Direct), None, false)),
        written: None,
        stack: None,
        extra: serde_json::Map::new(),
    };
    apply_target(&mut state, "claude", &second);
    let e = state.apps.get("claude").expect("条目");
    assert_eq!(e.written.as_ref(), Some(&written("keep")));
}

#[test]
fn apply_target_replaces_written_when_target_written_some() {
    let mut state = LiveState::default();
    let first = PendingTarget {
        pointer: None,
        state: Some(mode_state(Some(Mode::Proxy), Some("r"), false)),
        written: Some(written("old")),
        stack: None,
        extra: serde_json::Map::new(),
    };
    apply_target(&mut state, "claude", &first);
    let second = PendingTarget {
        pointer: None,
        state: Some(mode_state(Some(Mode::Direct), None, false)),
        written: Some(written("new")),
        stack: None,
        extra: serde_json::Map::new(),
    };
    apply_target(&mut state, "claude", &second);
    let e = state.apps.get("claude").expect("条目");
    assert_eq!(e.written.as_ref(), Some(&written("new")));
}

#[test]
fn apply_target_keeps_stack_when_target_stack_none() {
    let mut state = LiveState::default();
    let first = PendingTarget {
        pointer: None,
        state: Some(mode_state(Some(Mode::Proxy), Some("r"), false)),
        written: None,
        stack: Some(stack("keep")),
        extra: serde_json::Map::new(),
    };
    apply_target(&mut state, "claude", &first);
    let second = PendingTarget {
        pointer: None,
        state: Some(mode_state(Some(Mode::Direct), None, false)),
        written: None,
        stack: None,
        extra: serde_json::Map::new(),
    };
    apply_target(&mut state, "claude", &second);
    let e = state.apps.get("claude").expect("条目");
    assert_eq!(e.stack.members, vec!["member-keep".to_string()]);
}

#[test]
fn apply_target_replaces_stack_when_target_stack_some() {
    let mut state = LiveState::default();
    let first = PendingTarget {
        pointer: None,
        state: Some(mode_state(Some(Mode::Proxy), Some("r"), false)),
        written: None,
        stack: Some(stack("old")),
        extra: serde_json::Map::new(),
    };
    apply_target(&mut state, "claude", &first);
    let second = PendingTarget {
        pointer: None,
        state: Some(mode_state(Some(Mode::Direct), None, false)),
        written: None,
        stack: Some(stack("new")),
        extra: serde_json::Map::new(),
    };
    apply_target(&mut state, "claude", &second);
    let e = state.apps.get("claude").expect("条目");
    assert_eq!(e.stack.members, vec!["member-new".to_string()]);
}

// ---- 压缩解码边界 ----

#[test]
fn gzip_valid_payload_roundtrips() {
    let limits = DecodeLimits::default();
    let plain_text = "the quick brown fox 中文 0123456789".as_bytes();
    let body = gzip_compress(plain_text);
    let out = decompress_body(Some("gzip"), &body, &limits)
        .expect("合法 gzip 解压")
        .expect("应有明文");
    assert_eq!(out, plain(plain_text));
}

#[test]
fn empty_body_without_coding_returns_none() {
    let limits = DecodeLimits::default();
    let out = decompress_body(None, &[], &limits).expect("无编码透传");
    assert_eq!(out, None);
}

#[test]
fn unknown_coding_passthrough_none() {
    let limits = DecodeLimits::default();
    let out = decompress_body(Some("snappy"), &[1, 2, 3], &limits).expect("未知编码保头透传");
    assert_eq!(out, None);
}

#[test]
fn garbage_gzip_rejected_no_panic() {
    let limits = DecodeLimits::default();
    let result = decompress_body(Some("gzip"), &[0x1f, 0x8b, 0xff, 0xff, 0xff], &limits);
    assert!(result.is_err(), "乱码 gzip 必须解压失败");
}

#[test]
fn short_random_bytes_do_not_panic() {
    let limits = DecodeLimits::default();
    for coding in ["gzip", "deflate", "zstd", "br"] {
        let _ = decompress_body(Some(coding), &[3, 7, 1, 41], &limits);
    }
}

// ---- dotenv 三方方言已知行为 ----

#[test]
fn cc_gemini_keeps_quote_required_raw_text() {
    let doc = DotEnvDocument::parse_with_dialect(
        b"K=\"a#b\"\n",
        DotEnvDialect::CcGemini,
    )
    .unwrap();
    assert_eq!(doc.get("K"), Some("\"a#b\""));
}

#[test]
fn cc_live_strips_surrounding_quotes() {
    let doc = DotEnvDocument::parse_with_dialect(b"K='literal'\n", DotEnvDialect::CcLive).unwrap();
    assert_eq!(doc.get("K"), Some("literal"));
}

#[test]
fn magpie_unclosed_double_quote_tolerated() {
    let doc = DotEnvDocument::parse(b"OK=1\nBAD=\"oops\n").unwrap();
    assert_eq!(doc.get("OK"), Some("1"));
    assert_eq!(doc.get("BAD"), Some("oops"));
}

// ---- 余额解析边界 ----

#[test]
fn balance_numeric_and_string_parsed() {
    assert_eq!(parse_balance_amount(&serde_json::json!(42.5)), Some(42.5));
    assert_eq!(parse_balance_amount(&serde_json::json!({"credits": "3.20"})), Some(3.20));
    assert_eq!(
        parse_balance_amount(&serde_json::json!({"remaining": 7})),
        Some(7.0)
    );
}

#[test]
fn balance_missing_or_garbage_none() {
    assert_eq!(parse_balance_amount(&serde_json::json!("abc")), None);
    assert_eq!(parse_balance_amount(&serde_json::json!({"balance": "abc"})), None);
    assert_eq!(parse_balance_amount(&serde_json::json!({})), None);
}

// ---- 路由选择器可用性过滤与实例隔离 ----

fn route_candidate(id: &str, resting: bool, spent: bool) -> StrategyCandidate {
    StrategyCandidate {
        id: id.to_string(),
        weight: 1,
        priority: 0,
        active_requests: 0,
        used_units: 0.0,
        remaining_ratio: 0.0,
        reset_unix: None,
        latency_ms: None,
        cost_per_unit: 0.0,
        healthy: true,
        lapsing: 0.0,
        lapse_unix: None,
        free: false,
        free_plan: false,
        tps: 0.0,
        upload_ms: 0.0,
        cache_cost: 0.0,
        priced: false,
        window: 0,
        tokens: 0.0,
        resting,
        spent,
        learns: false,
        credits: false,
        first: false,
        trial: false,
        lead: false,
        week_low: false,
        left_in: String::new(),
        pace: 0.0,
        untimed: false,
        meta: std::collections::BTreeMap::new(),
    }
}

fn route_ctx() -> StrategyContext {
    StrategyContext {
        now_unix_ms: 1_767_052_800_000,
        window_unix_ms: None,
        strategy_name: Some("order".to_string()),
        params: std::collections::BTreeMap::new(),
    }
}

#[test]
fn selector_excludes_resting_and_spent() {
    let cands = vec![
        route_candidate("resting", true, false),
        route_candidate("spent", false, true),
        route_candidate("healthy", false, false),
    ];
    let mut selector = StrategySelector::new();
    let pick = selector
        .pick("order", &cands, &route_ctx())
        .expect("策略名有效")
        .expect("存在可用席位");
    assert_eq!(cands[pick].id, "healthy");
}

#[test]
fn selector_rotate_cursor_is_per_instance() {
    let cands = vec![
        route_candidate("a", false, false),
        route_candidate("b", false, false),
    ];
    let mut first = StrategySelector::new();
    let _ = first.pick("rotate", &cands, &route_ctx()).unwrap();
    let _ = first.pick("rotate", &cands, &route_ctx()).unwrap();

    // 全新选择器游标从 0 起，不继承前一个实例的轮转位置。
    let mut fresh = StrategySelector::new();
    let pick = fresh
        .pick("rotate", &cands, &route_ctx())
        .expect("策略名有效")
        .expect("存在可用席位");
    assert_eq!(cands[pick].id, "a");
}
