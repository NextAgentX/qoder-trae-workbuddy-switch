//! `RefreshDead` 在 Trae 账号池里的**可用性语义**（issue #270 附记）。
//!
//! # 这条链此前没有任何断言
//!
//! 池的 `disabled` / `cooldown_until` 都是每次 `sync_for` 从冷却文件派生的：
//!
//! ```text
//! disabled      = cooldowns[uid].error_type == "SessionDead"
//! cooldown_until = cooldowns[uid].until      （任何类型都照搬）
//! ```
//!
//! `RefreshDead` 的 `until` 是 `-1` 的语义（9_999_999_999）。如果照搬它，
//! 选号会被「永久冷却」挡掉 —— 而这个账号的 **JWT 其实还有效**，签到、网关都能用。
//! 界面（`account_view`）又会显示「需重新登录」而不是「冷却中」，于是变成
//! 「界面说能等、网关永远不选」。
//!
//! # 环境隔离
//!
//! 同 `trae_pool_revive.rs`：把 `BUDDY_SWITCH_HOME` 指向一个**已存在**的临时目录
//! （该变量要求目录存在，否则静默回落真实 home）。本文件只放一个用例、单独一个
//! 测试二进制（独立进程），不与其它文件抢 `BUDDY_SWITCH_HOME`。

use std::collections::HashMap;

use buddy_switch_core::modules::trae::account::{self, AccountsFile, RawAccount};
use buddy_switch_core::modules::trae::credits;
use buddy_switch_core::modules::trae::variant::TraeVariant;
use buddy_switch_gateway::trae::now_secs;
use buddy_switch_gateway::trae::pool::TraePool;

#[test]
fn refresh_dead_keeps_the_account_routable_on_the_gateway() {
    let dir = std::env::temp_dir().join(format!(
        "buddy-switch-trae-refresh-dead-{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&dir).expect("临时 home 应可创建");
    std::env::set_var("BUDDY_SWITCH_HOME", &dir);

    let variant = TraeVariant::default();
    let uid = "trae-user-refresh-dead";

    let file = AccountsFile {
        accounts: vec![RawAccount {
            name: "续期凭据已死".to_string(),
            user_id: Some(uid.to_string()),
            jwt: "fake-jwt".to_string(),
            refresh_token: Some("dead-rt".to_string()),
            added_at: None,
            updated_at: None,
            remark: None,
        }],
        device_bindings: HashMap::new(),
    };
    account::save_accounts_for_region(variant.region(), &file).expect("账号库应可写");

    // ① `SessionDead`（真会话作废）⇒ 禁用。这是反向对照，缺了它「RefreshDead 不禁用」
    //    可能只是「这条冷却根本没被读到」的空转。
    credits::save_cooldown_for(variant, uid, "SessionDead", -1, "12153 session dead");
    let mut pool = TraePool::for_variant(variant);
    pool.sync_for(variant);
    let entry = &pool.entries()[0];
    assert!(entry.disabled, "SessionDead 必须禁用");
    assert!(!entry.healthy(now_secs()), "禁用的账号不得判为可用");

    // ② `RefreshDead`（续期凭据作废，JWT 仍有效）⇒ **不禁用、不算冷却**。
    credits::save_cooldown_for(
        variant,
        uid,
        credits::REFRESH_DEAD,
        -1,
        "refresh_token 已失效（code=20101/040012）",
    );
    let mut pool = TraePool::for_variant(variant);
    pool.sync_for(variant);
    let entry = &pool.entries()[0];
    assert!(
        !entry.disabled,
        "RefreshDead 不是会话失效：JWT 到期前网关必须照常路由"
    );
    assert_eq!(
        entry.cooldown_until, 0,
        "不得把 `until = -1` 的永久值带进池里，否则选号把它当永不冷却完"
    );
    assert!(
        entry.healthy(now_secs()),
        "RefreshDead 的账号必须是可用状态（可用性是 JWT 说了算）"
    );
    // 原因仍然带出来：池卡/诊断要能看到「为什么该去重新登录」。
    assert!(
        entry.cooldown_reason.contains("refresh_token"),
        "诊断原因必须保留: {}",
        entry.cooldown_reason
    );

    let summary = pool.summary(now_secs());
    assert_eq!(summary.disabled, 0, "RefreshDead 不计入禁用数");
    assert_eq!(summary.available, 1, "RefreshDead 的账号计入可用数");

    std::fs::remove_dir_all(&dir).ok();
}
