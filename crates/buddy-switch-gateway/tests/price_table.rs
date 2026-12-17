// 测试串行锁：本文件用例都会改进程级 `BUDDY_SWITCH_HOME`，必须串行化。
#![allow(clippy::await_holding_lock)]
//! C4 · 价格表持久化切片：`<home>/price_table.json` 读写 + 损坏回落默认 + 保存即热更新。
//!
//! # 为什么必须有这个测试
//!
//! 价格表是四条产品线共用的 USD 计价口径。若保存只写内存不落盘，重启后用户覆写
//! 丢失；若落盘后内存表不热更新，新请求仍按旧价计费；若文件损坏直接 `panic`，网关
//! 启动即崩。这三类缺陷读类型看不出，只能落盘往返 + 重读断言。
//!
//! # 环境隔离
//!
//! 价格表路径取自 `~/.buddy-switch/price_table.json`；集成测试是独立进程，先把
//! `BUDDY_SWITCH_HOME` 指向已存在的临时目录，避免触碰真实用户价格表。

use std::sync::Mutex;

use buddy_switch_core::modules::pricing::PriceEntry;
use buddy_switch_gateway::state::{
    price_table_file, save_price_table, shared_prices, SharedPrices,
};

/// 串行化所有触碰 `BUDDY_SWITCH_HOME` 的用例。
static ENV_LOCK: Mutex<()> = Mutex::new(());

/// 把 `BUDDY_SWITCH_HOME` 指向一个已存在的临时目录，返回该目录。
fn isolated_home(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("wb-gw-price-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("创建隔离目录");
    std::env::set_var("BUDDY_SWITCH_HOME", &dir);
    dir
}

fn entry(model: &str, input: f64, output: f64, cached: f64) -> PriceEntry {
    PriceEntry {
        model: model.to_string(),
        input_per_mtok: input,
        output_per_mtok: output,
        cached_per_mtok: cached,
        free: false,
        context_window: None,
        source: "user".to_string(),
    }
}

#[test]
fn saved_price_table_persists_to_file_and_hot_reloads_memory() {
    let _guard = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let home = isolated_home("save");

    // 先存一条自定义模型价格（1M 输入 @ 4.0 / Mtok）。
    let saved = save_price_table(vec![entry("zz-price-test", 4.0, 16.0, 1.0)])
        .expect("合法价格表应保存成功");
    assert!(saved.iter().any(|e| e.model == "zz-price-test"));

    // 文件确实落盘，且可被重新解析。
    let text = std::fs::read_to_string(price_table_file()).expect("价格表文件应存在");
    let on_disk: Vec<PriceEntry> = serde_json::from_str(&text).expect("落盘内容应为合法 JSON");
    assert!(on_disk.iter().any(|e| e.model == "zz-price-test"));

    // 内存共享表热更新：新请求按新价计费（而不是重启后才生效）。
    let prices = shared_prices();
    let cost = prices.cost_usd("zz-price-test", 1_000_000, 0, 0);
    assert!(
        (cost - 4.0).abs() < 1e-9,
        "热更新后应按新价 4.0 计费，实际 {cost}"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn corrupted_price_table_falls_back_to_defaults_without_panic() {
    let _guard = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let home = isolated_home("corrupt");

    // 写入损坏 JSON：加载必须回落内置默认表，不 panic、不臆造用户价格。
    std::fs::write(price_table_file(), "{not-json").expect("写入损坏文件");
    let prices = SharedPrices::from_file();
    // 损坏文件里的自定义模型不在默认表中，成本按 0（不臆造价格）。
    assert_eq!(
        prices.cost_usd("zz-price-test", 1_000_000, 1_000_000, 0),
        0.0
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn save_rejects_empty_model_and_negative_price() {
    let _guard = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let _home = isolated_home("reject");

    assert!(save_price_table(vec![entry("  ", 1.0, 2.0, 0.5)]).is_err());
    assert!(save_price_table(vec![entry("m", 1.0, -2.0, 0.5)]).is_err());
}
