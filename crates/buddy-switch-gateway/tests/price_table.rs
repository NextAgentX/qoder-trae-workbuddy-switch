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

use buddy_switch_core::modules::pricing::{PriceCatalog, PriceEntry, MODELS_DEV_SOURCE};
use buddy_switch_gateway::state::{
    price_catalog_file, price_table_file, save_price_catalog, save_price_table, shared_prices,
    SharedPrices,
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

#[test]
fn synced_catalog_fills_unknown_models_without_overriding_table_entries() {
    let _guard = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let home = isolated_home("catalog");

    let mut catalog_entry = entry("gpt-5", 1.25, 10.0, 0.125);
    catalog_entry.source = MODELS_DEV_SOURCE.to_string();
    let mut catalog_overlap = entry("custom-overlap", 99.0, 99.0, 99.0);
    catalog_overlap.source = MODELS_DEV_SOURCE.to_string();
    let catalog = PriceCatalog::new(
        MODELS_DEV_SOURCE,
        "2026-12-17T00:00:00Z",
        vec![catalog_entry, catalog_overlap],
    );
    let summary = save_price_catalog(catalog).expect("目录保存应成功");
    assert_eq!(summary.count, 2);
    assert_eq!(summary.source, MODELS_DEV_SOURCE);
    assert_eq!(
        summary.synced_at, "2026-12-17T00:00:00Z",
        "同步时间应经接口返回"
    );

    // 用户显式条目优先于目录同模型条目。
    save_price_table(vec![entry("custom-overlap", 2.0, 6.0, 0.5)]).expect("保存用户条目");

    // 磁盘文件存在且可重新读取，新的 SharedPrices 能恢复目录与覆写表。
    let catalog_text =
        std::fs::read_to_string(price_catalog_file()).expect("价格目录文件应存在");
    assert!(catalog_text.contains("gpt-5"), "目录文件应包含同步模型");

    let prices = SharedPrices::from_file();
    let cost = prices.cost_usd("gpt-5", 1_000_000, 1_000_000, 0);
    assert!(
        (cost - (1.25 + 10.0)).abs() < 1e-9,
        "目录应补充未收录模型，实际 {cost}"
    );
    let overlap = prices.cost_usd("custom-overlap", 1_000_000, 1_000_000, 0);
    assert!(
        (overlap - (2.0 + 6.0)).abs() < 1e-9,
        "用户覆写应优先于目录，实际 {overlap}"
    );
    assert_eq!(
        prices.catalog_summary().count,
        2,
        "重启加载后目录汇总仍应可读"
    );
    assert_eq!(prices.cost_usd("still-unknown", 1_000_000, 0, 0), 0.0);

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn corrupted_or_missing_price_catalog_is_ignored() {
    let _guard = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let home = isolated_home("catalog-corrupt");
    std::fs::write(price_catalog_file(), "{not-json").expect("写入损坏目录");

    let prices = SharedPrices::from_file();
    assert_eq!(prices.catalog_summary().count, 0);
    assert_eq!(prices.cost_usd("gpt-5", 1_000_000, 0, 0), 0.0);

    let _ = std::fs::remove_dir_all(&home);
}
