//! Three-way dotenv cross-verification executed in real Rust (and upstream Go on `vm`):
//! - Repo parser: [`DotEnvDocument`]（默认 [`DotEnvDialect::MagpieGo`] 基准方言）。
//! - Upstream cc-switch parser A (verbatim Rust from `src-tauri/src/gemini_config.rs`
//!   `parse_env_file` lines 25–53 and `env_value` lines 59–81 at fixed SHA `c4c6674d...`):
//!   only `HashMap` -> `BTreeMap` return type adapted at the boundary.
//! - Upstream cc-switch parser B (verbatim logic from `src-tauri/src/live/patch/dotenv.rs`
//!   `entries`/`parse_key`/`value_of`/`unquote` lines 119–156 at same SHA).
//! - Upstream Magpie Go parser (`internal/edit/env.go` + `text.go`) real execution results
//!   recorded by W5-G's Go 1.23 runner (`mg` field).
//! Test-only module; does not modify `DotEnvDocument` production semantics.

use super::{DotEnvDialect, DotEnvDocument};
use std::collections::{BTreeMap, HashMap};

// ---- Verbatim upstream cc-switch `gemini_config.rs` functions ----
fn cc_gemini_env_value(raw: &str) -> &str {
    let raw = raw.trim();
    let Some(quote) = raw.chars().next().filter(|c| matches!(c, '"' | '\'' | '`')) else {
        return raw.split('#').next().unwrap_or_default().trim_end();
    };
    let Some((inner, rest)) = raw[1..].split_once(quote) else {
        return raw;
    };
    let rest = rest.trim_start();
    let closed = rest.is_empty() || rest.starts_with('#');
    let needs_quotes = inner.contains('#')
        || inner != inner.trim()
        || inner.starts_with(['"', '\'', '`'])
        || inner.ends_with('\\')
        || (quote == '"' && (inner.contains("\\n") || inner.contains("\\r")));
    if closed && !needs_quotes {
        inner
    } else {
        raw
    }
}

fn cc_gemini_parse_env_file(content: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim().to_string();
            let value = cc_gemini_env_value(value).to_string();
            if !key.is_empty() && key.chars().all(|c| c.is_alphanumeric() || c == '_') {
                map.insert(key, value);
            }
        }
    }
    map
}

// ---- Verbatim upstream cc-switch `live/patch/dotenv.rs` logic ----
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
        let value = cc_live_unquote(raw.split_once('=').map_or("", |(_, value)| value.trim())).to_string();
        match entries.iter_mut().find(|(existing, _)| existing == key) {
            Some(entry) => entry.1 = value,
            None => entries.push((key.to_string(), value)),
        }
    }
    entries.into_iter().collect()
}

fn doc_map_dialect(
    input: &str,
    dialect: DotEnvDialect,
) -> Result<BTreeMap<String, String>, String> {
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

fn to_btree(m: HashMap<String, String>) -> BTreeMap<String, String> {
    m.into_iter().collect()
}

#[test]
fn dotenv_200_vectors_three_way_rust_go_execution() {
    let raw = include_str!("data/dotenv_xcheck_200.json");
    let vectors: Vec<serde_json::Value> =
        serde_json::from_str(raw).expect("parse 200 vectors json");
    assert_eq!(vectors.len(), 200);

    let mut mg_agree_doc = 0usize;
    let mut ccg_doc_agree_ccg = 0usize;
    let mut ccl_doc_agree_ccl = 0usize;
    let mut mg_agree_cc_gemini = 0usize;
    let mut mg_agree_cc_live = 0usize;
    let mut cc_gemini_agree_cc_live = 0usize;
    let mut py_mirror_agree_cc_gemini_rust = 0usize;
    let mut parse_err = 0usize;
    let mut nul_count = 0usize;

    for v in &vectors {
        let input = v["input"].as_str().unwrap_or("");
        let has_nul = input.contains('\0');
        if has_nul {
            nul_count += 1;
        }
        let mg_map: BTreeMap<String, String> =
            serde_json::from_value(v["mg"].clone()).unwrap();
        let py_cc_map: BTreeMap<String, String> =
            serde_json::from_value(v["cc"].clone()).unwrap();
        let cc_gemini_map = to_btree(cc_gemini_parse_env_file(input));
        let cc_live_map = cc_live_entries_map(input);

        if py_cc_map == cc_gemini_map {
            py_mirror_agree_cc_gemini_rust += 1;
        }
        if mg_map == cc_gemini_map {
            mg_agree_cc_gemini += 1;
        }
        if mg_map == cc_live_map {
            mg_agree_cc_live += 1;
        }
        if cc_gemini_map == cc_live_map {
            cc_gemini_agree_cc_live += 1;
        }

        // 默认 MagpieGo 方言。
        match doc_map_dialect(input, DotEnvDialect::MagpieGo) {
            Ok(doc_map) => {
                if doc_map == mg_map {
                    mg_agree_doc += 1;
                }
            }
            Err(_) => {
                parse_err += 1;
            }
        }

        // 显式 CcGemini 方言：对齐原 gemini_config.rs 逐字移植。
        if let Ok(ccg_doc) = doc_map_dialect(input, DotEnvDialect::CcGemini) {
            if ccg_doc == cc_gemini_map {
                ccg_doc_agree_ccg += 1;
            }
        }
        // 显式 CcLive 方言：对齐原 live/dotenv.rs 逐字移植。
        if let Ok(ccl_doc) = doc_map_dialect(input, DotEnvDialect::CcLive) {
            if ccl_doc == cc_live_map {
                ccl_doc_agree_ccl += 1;
            }
        }
    }

    let summary = serde_json::json!({
        "total": 200,
        "docMagpieGoVsMagpie": mg_agree_doc,
        "docCcGeminiVsCcGeminiRust": ccg_doc_agree_ccg,
        "docCcLiveVsCcLiveRust": ccl_doc_agree_ccl,
        "magpieVsCcGeminiRust": mg_agree_cc_gemini,
        "magpieVsCcLiveRust": mg_agree_cc_live,
        "ccGeminiVsCcLiveRust": cc_gemini_agree_cc_live,
        "pyMirrorVsCcGeminiRust": py_mirror_agree_cc_gemini_rust,
        "docParseErr": parse_err,
        "nulInputs": nul_count,
    });
    println!("[DOTENV_XCHECK_3WAY] {}", serde_json::to_string(&summary).unwrap());

    // MagpieGo 基准对齐：默认解析器与 Go 实测向量 200/200 一致。
    assert_eq!(mg_agree_doc, 200);
    // 上游按字节解析，不全局拒绝 NUL；仅非法 UTF-8 会进解析错误路径，本批向量为 0。
    assert_eq!(parse_err, 0);
    assert_eq!(nul_count, 1);
    // 兼容方言仍逐字走原 CC 行为。
    assert_eq!(ccg_doc_agree_ccg, 200);
    assert_eq!(ccl_doc_agree_ccl, 200);
    assert_eq!(mg_agree_cc_gemini, 152);
    assert_eq!(mg_agree_cc_live, 139);
    assert_eq!(cc_gemini_agree_cc_live, 131);
    assert_eq!(py_mirror_agree_cc_gemini_rust, 200);
}
