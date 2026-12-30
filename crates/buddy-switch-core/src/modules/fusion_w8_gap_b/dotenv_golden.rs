//! COMP-01 子项 1：Magpie Go `env.go` 基准 200/200 对拍 golden。
//!
//! 夹具来源：`target/agent-coord/cross-baseline-evidence/dotenv_go_vectors.json`（W5-G Go 1.23
//! 离线 runner 对上游固定 SHA `1161d7fa` 真实执行结果），已复制内嵌到本模块 `data/`。
//! 默认方言 [`DotEnvDialect::MagpieGo`] 必须与 Go 实测 `expected` 200/200 完全一致；
//! `CcGemini` / `CcLive` 显式兼容方言分别对齐原 cc-switch 解析器逐字移植结果。

use crate::modules::fusion_cfg_env::dotenv::{DotEnvDialect, DotEnvDocument};
use std::collections::BTreeMap;

const VECTORS_JSON: &str = include_str!("data/dotenv_go_vectors.json");

fn doc_map(input: &str, dialect: DotEnvDialect) -> Result<BTreeMap<String, String>, String> {
    let doc = DotEnvDocument::parse_with_dialect(input.as_bytes(), dialect)
        .map_err(|e| e.to_string())?;
    let mut out = BTreeMap::new();
    for k in doc.keys() {
        if let Some(v) = doc.get(k) {
            out.insert(k.to_string(), v.to_string());
        }
    }
    Ok(out)
}

// ---- 逐字移植的 cc-switch live/patch/dotenv.rs 参考镜像（与 cfg_env 交叉核对同一来源） ----

fn cc_live_unquote(value: &str) -> &str {
    for quote in ['"', '\''] {
        if let Some(inner) = value
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            return inner;
        }
    }
    value
}

fn cc_live_parse_key(raw: &str) -> Option<&str> {
    let line = raw.trim_start();
    if line.starts_with('#') {
        return None;
    }
    let line = line.strip_prefix("export ").unwrap_or(line);
    let (key, _) = line.split_once('=')?;
    let key = key.trim();
    (!key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).then_some(key)
}

fn cc_live_entries_map(text: &str) -> BTreeMap<String, String> {
    let mut entries: Vec<(String, String)> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        let Some(key) = cc_live_parse_key(raw) else {
            continue;
        };
        let value =
            cc_live_unquote(raw.split_once('=').map_or("", |(_, value)| value.trim())).to_string();
        match entries.iter_mut().find(|(existing, _)| existing == key) {
            Some(entry) => entry.1 = value,
            None => entries.push((key.to_string(), value)),
        }
    }
    entries.into_iter().collect()
}

#[test]
fn magpie_go_vectors_200_of_200_exact_match() {
    let vectors: serde_json::Value = serde_json::from_str(VECTORS_JSON).expect("内嵌向量 JSON 合法");
    let list = vectors["vectors"].as_array().expect("vectors 数组");
    assert_eq!(list.len(), 200, "golden 向量必须为 200 条");

    let mut disagree = 0usize;
    let mut parse_err = 0usize;
    let mut nul_count = 0usize;
    let mut per_category: BTreeMap<&str, (usize, usize)> = BTreeMap::new();

    for v in list {
        let input = v["input"].as_str().unwrap_or("");
        let expected: BTreeMap<String, String> =
            serde_json::from_value(v["expected"].clone()).unwrap_or_default();
        let category = v["category"].as_str().unwrap_or("unknown");
        let (agree, total) = per_category.entry(category).or_default();
        *total += 1;
        if input.contains('\0') {
            nul_count += 1;
        }

        match doc_map(input, DotEnvDialect::MagpieGo) {
            Ok(actual) => {
                if actual == expected {
                    *agree += 1;
                } else {
                    disagree += 1;
                    let diff_keys: Vec<_> = expected
                        .keys()
                        .filter(|k| actual.get(*k) != expected.get(*k))
                        .cloned()
                        .collect();
                    println!(
                        "[DOTENV_GOLDEN] 不一致 id={} cat={} input={:?} 差异键={:?} expected={:?} actual={:?}",
                        v["id"], category, input, diff_keys, expected, actual
                    );
                }
            }
            Err(err) => {
                parse_err += 1;
                println!("[DOTENV_GOLDEN] 解析失败 id={} err={}", v["id"], err);
            }
        }
    }

    println!(
        "[DOTENV_GOLDEN] 总数={} 一致={} 不一致={} 解析失败={} 含 NUL={}",
        list.len(),
        list.len() - disagree,
        disagree,
        parse_err,
        nul_count
    );
    for (cat, (agree, total)) in &per_category {
        println!("[DOTENV_GOLDEN] 分类 {cat}: {agree}/{total}");
    }

    assert_eq!(disagree, 0, "MagpieGo 基准必须 200/200 完全一致");
    // 上游按字节解析不全局拒绝 NUL；本批唯一含 NUL 向量按值原样保留并已计入一致。
    assert_eq!(parse_err, 0, "无解析失败项");
    let _ = nul_count;
}

#[test]
fn cc_gemini_dialect_matches_cc_mirror_200() {
    let vectors: serde_json::Value = serde_json::from_str(VECTORS_JSON).expect("内嵌向量 JSON 合法");
    let list = vectors["vectors"].as_array().expect("vectors 数组");
    let mut agree = 0usize;
    for v in list {
        let input = v["input"].as_str().unwrap_or("");
        let expected: BTreeMap<String, String> =
            serde_json::from_value(v["ccMirrorExpected"].clone()).unwrap_or_default();
        if let Ok(actual) = doc_map(input, DotEnvDialect::CcGemini) {
            if actual == expected {
                agree += 1;
            }
        }
    }
    println!("[DOTENV_GOLDEN] CcGemini 对齐 cc 镜像: {}/200", agree);
    assert_eq!(agree, 200);
}

#[test]
fn cc_live_dialect_matches_verbatim_port_200() {
    let vectors: serde_json::Value = serde_json::from_str(VECTORS_JSON).expect("内嵌向量 JSON 合法");
    let list = vectors["vectors"].as_array().expect("vectors 数组");
    let mut agree = 0usize;
    for v in list {
        let input = v["input"].as_str().unwrap_or("");
        let oracle = cc_live_entries_map(input);
        if let Ok(actual) = doc_map(input, DotEnvDialect::CcLive) {
            if actual == oracle {
                agree += 1;
            }
        }
    }
    println!("[DOTENV_GOLDEN] CcLive 对齐逐字移植: {}/200", agree);
    assert_eq!(agree, 200);
}
