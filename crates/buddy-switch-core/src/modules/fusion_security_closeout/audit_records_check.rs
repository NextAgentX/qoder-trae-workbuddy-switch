//! fork-delta 审计 JSON 自洽性校验（COMP-07 验收 1）。
//!
//! 读取本目录 `audit_records/` 下 5 份 fork 记录与 `summary.json`，核对：
//! - 恰好 5 份、`forkName` 非空且唯一、每份 `items` 非空；
//! - 每条差异 `category` 非空、`disposition` 合法；
//! - `rust_equivalent_tested` 条目引用的测试函数名在本模块 `.rs` 源码中真实存在；
//! - `explicitly_not_triggered` 条目理由长度 ≥ 20 字符；
//! - 全部 `id` 唯一，`summary.json` 统计与分文件汇总一致。

use serde_json::Value;
use std::collections::HashSet;

fn as_usize(v: &Value) -> Option<usize> {
    v.as_u64().map(|n| n as usize)
}

const FORK_RECORDS: [(&str, &str); 5] = [
    ("fork_01_yaml_v3.json", include_str!("audit_records/fork_01_yaml_v3.json")),
    ("fork_02_jsonschema.json", include_str!("audit_records/fork_02_jsonschema.json")),
    ("fork_03_govalidator.json", include_str!("audit_records/fork_03_govalidator.json")),
    ("fork_04_go-toast.json", include_str!("audit_records/fork_04_go-toast.json")),
    ("fork_05_clipboard.json", include_str!("audit_records/fork_05_clipboard.json")),
];

const SUMMARY: &str = include_str!("audit_records/summary.json");

/// 本模块全部 Rust 源码（用于反向核对审计引用的测试名真实存在）。
fn module_source_haystack() -> String {
    [
        include_str!("mod.rs"),
        include_str!("json_schema_safety.rs"),
        include_str!("json_schema_safety/tests.rs"),
        include_str!("yaml_merge.rs"),
        include_str!("yaml_merge/tests.rs"),
        include_str!("toast_router.rs"),
        include_str!("toast_router/tests.rs"),
        include_str!("standins.rs"),
        include_str!("standins/tests.rs"),
        include_str!("audit_records_check.rs"),
    ]
    .join("\n")
}

/// 跑全部对账校验；失败返回带明细的错误字符串。
pub fn validate_audit_records() -> Result<(), String> {
    let haystack = module_source_haystack();
    let mut fork_names = Vec::new();
    let mut all_ids = Vec::new();
    let mut total_items = 0usize;
    let mut total_tested = 0usize;
    let mut total_not_triggered = 0usize;
    let mut per_file: Vec<(String, usize, usize, usize)> = Vec::new();

    for (file, raw) in FORK_RECORDS {
        let record: Value = serde_json::from_str(raw)
            .map_err(|e| format!("{file}: JSON 解析失败: {e}"))?;
        let name = record
            .get("forkName")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("{file}: 缺少 forkName"))?
            .to_string();
        if name.is_empty() {
            return Err(format!("{file}: forkName 为空"));
        }
        fork_names.push(name.clone());

        let items = record
            .get("items")
            .and_then(|v| v.as_array())
            .ok_or_else(|| format!("{file}: 缺少 items 数组"))?;
        if items.is_empty() {
            return Err(format!("{file}: items 为空"));
        }
        let mut tested = 0usize;
        let mut not_triggered = 0usize;
        for item in items {
            let id = item
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| format!("{file}: 条目缺少 id"))?
                .to_string();
            all_ids.push(id.clone());
            let category = item
                .get("category")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            if category.is_empty() {
                return Err(format!("{file}/{id}: category 为空"));
            }
            let disposition = item
                .get("disposition")
                .and_then(|v| v.as_str())
                .ok_or_else(|| format!("{file}/{id}: 缺少 disposition"))?;
            let reason = item
                .get("rustTestOrReason")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            match disposition {
                "rust_equivalent_tested" => {
                    tested += 1;
                    for name_ref in reason.split(';').map(|s| s.trim()).filter(|s| !s.is_empty()) {
                        if !haystack.contains(&format!("fn {name_ref}")) {
                            return Err(format!(
                                "{file}/{id}: 引用的测试名 `{name_ref}` 在源码中不存在"
                            ));
                        }
                    }
                }
                "explicitly_not_triggered" => {
                    not_triggered += 1;
                    if reason.chars().count() < 20 {
                        return Err(format!("{file}/{id}: 不触发理由不足 20 字符"));
                    }
                }
                other => return Err(format!("{file}/{id}: 非法 disposition: {other}")),
            }
        }
        total_items += items.len();
        total_tested += tested;
        total_not_triggered += not_triggered;
        per_file.push((name, items.len(), tested, not_triggered));
    }

    if fork_names.len() != fork_names.iter().cloned().collect::<HashSet<String>>().len() {
        return Err("forkName 存在重复".to_string());
    }
    if all_ids.len() != all_ids.iter().cloned().collect::<HashSet<String>>().len() {
        return Err("审计条目 id 存在重复".to_string());
    }

    let summary: Value = serde_json::from_str(SUMMARY).map_err(|e| format!("summary.json 解析失败: {e}"))?;
    let totals = summary
        .get("totals")
        .ok_or_else(|| "summary.json 缺少 totals".to_string())?;
    if totals.get("items").and_then(|v| as_usize(v)) != Some(total_items) {
        return Err(format!("summary items 不一致: 期望 {total_items}"));
    }
    if totals.get("rustEquivalentTested").and_then(|v| as_usize(v)) != Some(total_tested) {
        return Err(format!("summary tested 不一致: 期望 {total_tested}"));
    }
    if totals.get("explicitlyNotTriggered").and_then(|v| as_usize(v)) != Some(total_not_triggered) {
        return Err(format!("summary not-triggered 不一致: 期望 {total_not_triggered}"));
    }
    let summary_forks = summary
        .get("forks")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "summary.json 缺少 forks 数组")?;
    if summary_forks.len() != per_file.len() {
        return Err("summary forks 数量与分文件不一致".to_string());
    }
    for (entry, (name, hunks, tested, not_triggered)) in summary_forks.iter().zip(per_file.iter()) {
        let s_name = entry.get("forkName").and_then(|v| v.as_str()).unwrap_or_default();
        if s_name != *name {
            return Err(format!("summary fork 顺序/名称不一致: {s_name} != {name}"));
        }
        if entry.get("hunks").and_then(|v| as_usize(v)) != Some(*hunks) {
            return Err(format!("summary {name} hunks 不一致"));
        }
        if entry.get("rustEquivalentTested").and_then(|v| as_usize(v)) != Some(*tested) {
            return Err(format!("summary {name} tested 不一致"));
        }
        if entry.get("explicitlyNotTriggered").and_then(|v| as_usize(v)) != Some(*not_triggered) {
            return Err(format!("summary {name} not-triggered 不一致"));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_records_self_consistent() {
        validate_audit_records().expect("审计记录对账必须通过");
    }

    #[test]
    fn audit_records_source_diff_totals_and_coverage_match_go_diff() {
        // Golden values from W5-G real GNU `diff -u -r -N` over `go mod download` official zips
        // (source scope: modified, added, deleted files and addedLines, deletedLines).
        let expected: [(u64, u64, u64, u64, u64); 5] = [
            (12, 0, 0, 203, 164),
            (3, 0, 0, 29, 7),
            (3, 1, 0, 154, 90),
            (3, 0, 2, 6, 349),
            (6, 0, 0, 35, 23),
        ];
        assert_eq!(FORK_RECORDS.len(), expected.len());
        for ((file, raw), (m, a, d, add, del)) in FORK_RECORDS.iter().zip(expected.iter()) {
            let r: Value = serde_json::from_str(raw).expect("parse fork record json");
            let sum = r.get("officialModuleSum").and_then(|v| v.as_str()).unwrap_or("");
            assert!(sum.starts_with("h1:"), "{file}: officialModuleSum missing h1 prefix: {sum}");
            let sd = r.get("sourceDiff").expect("sourceDiff object");
            assert_eq!(sd.get("modifiedFiles").and_then(as_usize), Some(*m as usize), "{file} modifiedFiles");
            assert_eq!(sd.get("addedFiles").and_then(as_usize), Some(*a as usize), "{file} addedFiles");
            assert_eq!(sd.get("deletedFiles").and_then(as_usize), Some(*d as usize), "{file} deletedFiles");
            assert_eq!(r.get("addedLines").and_then(as_usize), Some(*add as usize), "{file} addedLines");
            assert_eq!(r.get("deletedLines").and_then(as_usize), Some(*del as usize), "{file} deletedLines");

            let cov = r.get("diffFileCoverage").and_then(|v| v.as_array()).expect("diffFileCoverage array");
            let items = r.get("items").and_then(|v| v.as_array()).expect("items array");
            let item_ids: std::collections::HashSet<&str> = items
                .iter()
                .filter_map(|it| it.get("id").and_then(|v| v.as_str()))
                .collect();
            let mut sum_a = 0u64;
            let mut sum_d = 0u64;
            for c in cov {
                sum_a += c.get("added").and_then(as_usize).unwrap_or(0) as u64;
                sum_d += c.get("deleted").and_then(as_usize).unwrap_or(0) as u64;
                let ids = c.get("coveredByItemIds").and_then(|v| v.as_array()).expect("coveredByItemIds");
                assert!(!ids.is_empty(), "{file}: uncovered source diff file in coverage");
                for idv in ids {
                    let id = idv.as_str().unwrap_or("");
                    assert!(item_ids.contains(id), "{file}: coverage references unknown item id {id}");
                }
            }
            assert_eq!(sum_a, *add, "{file} coverage added sum");
            assert_eq!(sum_d, *del, "{file} coverage deleted sum");
        }
    }
}
