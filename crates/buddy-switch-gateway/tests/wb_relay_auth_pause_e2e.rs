//! WorkBuddy relay 鉴权拒绝 → 风控写回的回归测试（issue #351 / #343）。
//!
//! # 锁住的行为
//!
//! 1. HTTP 非 2xx 主链路（relay 里的 `AuthRejected` 分支，走 `risk_controls::record_auth_rejection`）
//!    与 200 信封/流内错误链路（`routes::relay::note_envelope_failure`）共用 core
//!    `response_risk_outcome` 这一份判定：
//!    - 裸 401（如 APISIX/openresty HTML）→ 只记短冷却（`Cooling`），到期自动恢复，
//!      **不再**写终态 `Paused`；
//!    - 403 → 终态 `Paused`；
//!    - 401/信封里带 `12153` / `Offline user session not found` → 终态 `Paused`；
//! 2. `risk_controls::recover_account` 返回「是否真的清掉了一条状态」（issue #351/#343：
//!    `/api/gateway/risk/recover` 的 `recovered` 曾是把 `()` 序列化出来的 `null`）。
//!
//! # 环境隔离
//!
//! 与 `wb_model_gate_pause_e2e.rs` 同套路：`BUDDY_SWITCH_HOME` 指向已存在的临时目录，
//! 同进程内用一把互斥锁串行化（env 是进程级全局状态）。

use std::sync::Mutex;

use buddy_switch_core::modules::region::Region;
use buddy_switch_core::modules::risk_control::{
    self, AccountRiskState, RiskControlSettings, RiskScope,
};
use buddy_switch_gateway::pool::UpstreamEvent;
use buddy_switch_gateway::protocol::error_sniffer::SniffedError;
use buddy_switch_gateway::routes::relay::note_envelope_failure;
use buddy_switch_gateway::{risk_controls, GatewayConfig, GatewayState};

/// 串行化所有触碰 `BUDDY_SWITCH_HOME` 的用例。
static ENV_LOCK: Mutex<()> = Mutex::new(());

fn guard() -> std::sync::MutexGuard<'static, ()> {
    ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn isolated_home(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "wb-gw-auth-pause-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    // `store_dir()` 派生为 `<home>/.buddy-switch`；`atomic_write` 不建父目录。
    std::fs::create_dir_all(dir.join(".buddy-switch")).expect("创建隔离目录");
    std::env::set_var("BUDDY_SWITCH_HOME", &dir);
    dir
}

fn enable_risk_controls() {
    let mut settings = RiskControlSettings::default();
    settings.enabled = true;
    settings.min_account_gap_ms = 0;
    settings.fallback_cooldown_secs = 60;
    risk_control::save_settings(&settings).expect("保存启用状态的风控配置");
}

/// 上报现场：APISIX/openresty 边缘返回的裸 401 HTML（无 12153，无 JSON）。
const APISIX_401_HTML: &str = "<html>\r\n<head><title>401 Authorization Required</title></head>\r\n\
<body>\r\n<center><h1>401 Authorization Required</h1></center>\r\n<hr><center>openresty</center>\r\n</body>\r\n</html>\r\n";

fn state_of(state: &GatewayState, uid: &str, now: u64) -> AccountRiskState {
    let scope = RiskScope::new("workbuddy", "cn").expect("scope");
    state
        .risk_store
        .as_ref()
        .expect("isolated risk store")
        .state_at(&scope, uid, now)
}

/// 裸 401（APISIX HTML）走 relay 写回：只记短冷却，不写终态暂停；过期自动恢复。
#[test]
fn relay_html_401_records_cooling_instead_of_terminal_pause() {
    let _guard = guard();
    let _home = isolated_home("html-401");
    enable_risk_controls();
    let state = GatewayState::new(GatewayConfig::default());
    let now = buddy_switch_gateway::timeutil::now_ms().max(0) as u64;

    risk_controls::record_auth_rejection(
        &state.risk_store,
        "workbuddy",
        "cn",
        "uid-html-401",
        401,
        APISIX_401_HTML.to_string(),
        now,
    )
    .expect("记录裸 401");

    match state_of(&state, "uid-html-401", now) {
        AccountRiskState::Cooling { until_ms, .. } => {
            assert!(
                until_ms >= now + 60_000 && until_ms <= now + 60_000 + 5_000,
                "冷却窗口应为配置的 60s：until_ms={until_ms} now={now}"
            );
        }
        other => panic!("裸 401 必须是 Cooling（可自愈），实际为 {other:?}"),
    }
    // 落盘文件的旁路只读查询看不到 Paused。
    assert_eq!(
        risk_control::risk_paused_reason("workbuddy", "cn", "uid-html-401"),
        None
    );
    // 冷却期内仍被选号排除（与既有语义一致）。
    assert!(risk_controls::account_blocked(
        &state.risk_store,
        "workbuddy",
        "cn",
        "uid-html-401",
        now + 1_000
    ));
    // 冷却到期后自动恢复，无需人工解除。
    assert_eq!(
        state_of(&state, "uid-html-401", now + 60_001),
        AccountRiskState::Active
    );
    assert!(!risk_controls::account_blocked(
        &state.risk_store,
        "workbuddy",
        "cn",
        "uid-html-401",
        now + 60_001
    ));
}

/// 403 仍是服务端明确拒绝 → 终态暂停，不随冷却窗口自动恢复。
#[test]
fn relay_403_still_pauses_terminal() {
    let _guard = guard();
    let _home = isolated_home("403");
    enable_risk_controls();
    let state = GatewayState::new(GatewayConfig::default());
    let now = buddy_switch_gateway::timeutil::now_ms().max(0) as u64;

    risk_controls::record_auth_rejection(
        &state.risk_store,
        "workbuddy",
        "cn",
        "uid-403",
        403,
        "403 Forbidden".to_string(),
        now,
    )
    .expect("记录 403");

    assert_eq!(
        state_of(&state, "uid-403", now),
        AccountRiskState::Paused {
            reason: "403 Forbidden".into()
        }
    );
    assert!(
        risk_controls::account_blocked(
            &state.risk_store,
            "workbuddy",
            "cn",
            "uid-403",
            now + 3_600_000
        ),
        "终态暂停不应随时间自动恢复"
    );
    assert_eq!(
        risk_control::risk_paused_reason("workbuddy", "cn", "uid-403").as_deref(),
        Some("403 Forbidden")
    );
}

/// 401 带会话作废标记（12153 / Offline user session not found）是真·凭据作废 → 仍暂停。
#[test]
fn relay_401_with_session_dead_marker_still_pauses() {
    let _guard = guard();
    let _home = isolated_home("12153");
    enable_risk_controls();
    let state = GatewayState::new(GatewayConfig::default());
    let now = buddy_switch_gateway::timeutil::now_ms().max(0) as u64;

    for (uid, reason) in [
        (
            "uid-12153",
            "{\"code\":12153,\"msg\":\"Offline user session not found\"}",
        ),
        ("uid-offline", "401 Offline user session not found"),
    ] {
        risk_controls::record_auth_rejection(
            &state.risk_store,
            "workbuddy",
            "cn",
            uid,
            401,
            reason.to_string(),
            now,
        )
        .expect("记录带作废标记的 401");
        assert!(
            matches!(state_of(&state, uid, now), AccountRiskState::Paused { .. }),
            "{reason} 应落终态暂停"
        );
        assert_eq!(
            risk_control::risk_paused_reason("workbuddy", "cn", uid).as_deref(),
            Some(reason),
            "暂停原因应原样保留"
        );
    }
}

/// 200 信封 / 流内错误（三条路由与 EnvelopeErrorSink 共用 `note_envelope_failure`）：
/// - 信封里裸 401 → 短冷却，不暂停；
/// - 信封里 403 → 终态暂停；
/// - 信封里带作废标记（`SessionDead`）→ 终态暂停。
#[tokio::test]
async fn envelope_bare_401_cools_while_403_and_session_dead_pause() {
    let _guard = guard();
    let _home = isolated_home("envelope");
    enable_risk_controls();
    let state = GatewayState::new(GatewayConfig::default());
    let model = "hy4flash-free";

    // ① 裸 401 信封（AuthRejected + 401）→ Cooling
    note_envelope_failure(
        &state,
        Region::Cn,
        "uid-env-401",
        model,
        &SniffedError {
            event: UpstreamEvent::AuthRejected,
            message: "401 Authorization Required".into(),
            status: 401,
        },
    )
    .await;
    let now = buddy_switch_gateway::timeutil::now_ms().max(0) as u64;
    assert!(
        matches!(
            state_of(&state, "uid-env-401", now),
            AccountRiskState::Cooling { .. }
        ),
        "信封裸 401 应为 Cooling，实际为 {:?}",
        state_of(&state, "uid-env-401", now)
    );
    assert_eq!(
        risk_control::risk_paused_reason("workbuddy", "cn", "uid-env-401"),
        None
    );

    // ② 403 信封（AuthRejected + 403）→ Paused
    note_envelope_failure(
        &state,
        Region::Cn,
        "uid-env-403",
        model,
        &SniffedError {
            event: UpstreamEvent::AuthRejected,
            message: "403 Forbidden".into(),
            status: 403,
        },
    )
    .await;
    assert!(
        matches!(
            state_of(&state, "uid-env-403", now),
            AccountRiskState::Paused { .. }
        ),
        "信封 403 应为 Paused，实际为 {:?}",
        state_of(&state, "uid-env-403", now)
    );

    // ③ 带作废标记的信封（SessionDead）→ Paused
    note_envelope_failure(
        &state,
        Region::Cn,
        "uid-env-12153",
        model,
        &SniffedError {
            event: UpstreamEvent::SessionDead,
            message: "12153 Offline user session not found".into(),
            status: 401,
        },
    )
    .await;
    assert!(
        matches!(
            state_of(&state, "uid-env-12153", now),
            AccountRiskState::Paused { .. }
        ),
        "带作废标记的 200 信封必须仍暂停，实际为 {:?}",
        state_of(&state, "uid-env-12153", now)
    );
}

/// `recover_account` 的返回值 = 是否真的清掉了一条持久化状态（供 `recovered` 字段回传）。
#[test]
fn recover_account_reports_whether_a_state_was_cleared() {
    let _guard = guard();
    let _home = isolated_home("recover");
    enable_risk_controls();
    let state = GatewayState::new(GatewayConfig::default());
    let now = buddy_switch_gateway::timeutil::now_ms().max(0) as u64;

    // 无状态时：false
    assert!(
        !risk_controls::recover_account(&state.risk_store, "workbuddy", "cn", "uid-rec")
            .expect("recover empty")
    );

    risk_controls::record_auth_rejection(
        &state.risk_store,
        "workbuddy",
        "cn",
        "uid-rec",
        403,
        "403 Forbidden".to_string(),
        now,
    )
    .expect("记录 403 暂停");
    assert!(risk_control::risk_paused_reason("workbuddy", "cn", "uid-rec").is_some());

    // 有状态时：true，且状态被清回 Active
    assert!(
        risk_controls::recover_account(&state.risk_store, "workbuddy", "cn", "uid-rec")
            .expect("recover paused")
    );
    assert_eq!(state_of(&state, "uid-rec", now), AccountRiskState::Active);
    assert_eq!(
        risk_control::risk_paused_reason("workbuddy", "cn", "uid-rec"),
        None
    );
    // 幂等：再清一次是 false
    assert!(
        !risk_controls::recover_account(&state.risk_store, "workbuddy", "cn", "uid-rec")
            .expect("recover again")
    );
}

/// 总开关关闭时 relay 写回什么都不落（与 `record_platform_response` 同口径）。
#[test]
fn disabled_risk_controls_record_nothing_from_relay() {
    let _guard = guard();
    let _home = isolated_home("disabled");
    // 不调用 enable_risk_controls：默认 enabled=false
    let state = GatewayState::new(GatewayConfig::default());
    let now = buddy_switch_gateway::timeutil::now_ms().max(0) as u64;

    for (uid, status, reason) in [
        ("uid-off-401", 401, APISIX_401_HTML),
        ("uid-off-403", 403, "403 Forbidden"),
        ("uid-off-12153", 401, "12153 Offline user session not found"),
    ] {
        risk_controls::record_auth_rejection(
            &state.risk_store,
            "workbuddy",
            "cn",
            uid,
            status,
            reason.to_string(),
            now,
        )
        .expect("记录（关闭态）");
        assert_eq!(
            state_of(&state, uid, now),
            AccountRiskState::Active,
            "风控关闭时 {status} 不应落状态"
        );
    }
}
