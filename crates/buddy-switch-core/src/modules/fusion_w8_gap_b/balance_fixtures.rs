//! COMP-04 子项：余额解析边界夹具（≥32 用例、≥12 厂商形状）。
//!
//! 纯函数入口 `providers_quota::parse_balance_amount`：数值 / 字符串 / 嵌套对象 /
//! `balance_infos` / `hard_limit_usd - total_usage` / 耗尽与欠费 / HTML 与畸形体。
//! 断言：可解析值必须是有限数；耗尽（≤0）有明确标记；HTML / 乱码 / 缺字段返回 None，
//! 不误报为无限额度或 `$NaN`。

use crate::modules::providers_quota::parse_balance_amount;
use std::collections::BTreeSet;

const FIXTURES_JSON: &str = include_str!("data/balance_fixtures.json");

#[test]
fn balance_fixtures_parse_boundaries() {
    let doc: serde_json::Value =
        serde_json::from_str(FIXTURES_JSON).expect("余额夹具 JSON 合法");
    let fixtures = doc["fixtures"].as_array().expect("fixtures 数组");
    assert!(fixtures.len() >= 32, "余额夹具必须 ≥32，实际 {}", fixtures.len());

    let mut vendors = BTreeSet::new();
    let mut exhausted = 0usize;
    let mut parsed = 0usize;

    for f in fixtures {
        let vendor = f["vendor"].as_str().unwrap_or("unknown");
        vendors.insert(vendor.to_string());
        let body = f["body"].clone();
        let expected = f["expected"].as_f64();

        let amount = parse_balance_amount(&body);

        match expected {
            Some(want) => {
                let got = amount.expect(&format!("{vendor} 应解析出余额"));
                assert!(got.is_finite(), "{vendor} 余额必须有限，got={got}");
                assert!(
                    (got - want).abs() < 1e-9,
                    "{vendor} 余额不符: want={want} got={got}"
                );
                parsed += 1;
                if got <= 0.0 {
                    exhausted += 1;
                }
            }
            None => {
                assert!(
                    amount.is_none(),
                    "{vendor} 应返回 None，got={:?}",
                    amount
                );
            }
        }
    }

    println!(
        "[BALANCE_FIX] 夹具={} 厂商={} 解析成功={} 耗尽/欠费={}",
        fixtures.len(),
        vendors.len(),
        parsed,
        exhausted
    );
    assert!(vendors.len() >= 12, "覆盖厂商形状必须 ≥12，实际 {}", vendors.len());
}
