//! MG-10-01 客户端能力描述符矩阵。
//!
//! golden 由 `scripts/extract_agent_matrix.py` 从上游 Magpie `internal/agent/` 非测试
//! Go 源码静态抽取。闭包 / 调用结果字段无法静态求值，保留在 `sourceExpr` 中，不编造字面量。
//! Rust 侧用 `include_str!` 内嵌 + `OnceLock` 加载；golden 校验纯 Rust 完成，不依赖
//! python 子进程，保证后续 Windows 主仓测试可独立通过。

use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// 描述符内嵌的 golden 文本（与 `data/agent_matrix_golden.json` 一致）。
const GOLDEN_JSON: &str = include_str!("data/agent_matrix_golden.json");

static DOC: OnceLock<GoldenDoc> = OnceLock::new();

/// 一个客户端（编码 agent / 桌面应用 / 非 agent 客户端）的静态描述符。
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct AgentDescriptor {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub bin: String,
    pub dir: String,
    pub path: String,
    pub plugin: String,
    pub website: String,
    pub description: String,
    pub spelled: String,
    pub aliases: Vec<String>,
    pub ua: Vec<String>,
    #[serde(default)]
    pub lists_models: bool,
    #[serde(default)]
    pub menu_live: bool,
    #[serde(default)]
    pub no_names: bool,
    #[serde(default)]
    pub nested: bool,
    #[serde(default)]
    pub list_only: bool,
    pub source_file: String,
    pub literal_type: String,
    #[serde(default, rename = "sourceExpr")]
    pub source_expr: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Deserialize)]
struct ManifestMeta {
    manifest_sha256: String,
    entry_count: usize,
    unique_ids: usize,
    alias_total: usize,
}

#[derive(Debug, Deserialize)]
struct GoldenDoc {
    manifest: ManifestMeta,
    agents: Vec<AgentDescriptor>,
}

fn doc() -> &'static GoldenDoc {
    DOC.get_or_init(|| {
        serde_json::from_str(GOLDEN_JSON)
            .expect("agent_matrix golden JSON is malformed")
    })
}

/// 全量客户端描述符（golden 顺序 = 抽取脚本按 id 排序的确定性顺序）。
pub fn all_agents() -> &'static [AgentDescriptor] {
    &doc().agents
}

/// 按 id 或别名查找。匹配规则忠实上游 `Starter`：
/// `strings.EqualFold(a.ID, q)` 或别名列表包含 `strings.ToLower(q)`。
pub fn agent_by_id(id: &str) -> Option<&'static AgentDescriptor> {
    let q = id.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    doc().agents.iter().find(|a| {
        a.id.to_lowercase() == q || a.aliases.iter().any(|al| al.to_lowercase() == q)
    })
}

/// 能力矩阵查询：返回在该能力键上“有声明”的客户端。
///
/// 支持的能力键：
/// - `ua` / `aliases` / `website` / `description` / `plugin`：对应字段非空；
/// - `lists_models` / `menu_live` / `no_names` / `nested` / `list_only`：对应标志为真；
/// - `source_expr`：保留了未静态求值的源码表达式。
pub fn agents_supporting(capability_key: &str) -> Vec<&'static AgentDescriptor> {
    let out: Vec<&AgentDescriptor> = doc()
        .agents
        .iter()
        .filter(|a| matches_capability(a, capability_key))
        .collect();
    out
}

/// golden 中唯一 id 数（manifest 统计口径）。
pub fn unique_id_count() -> usize {
    doc().manifest.unique_ids
}

/// golden 中别名总数（manifest 统计口径）。
pub fn alias_total() -> usize {
    doc().manifest.alias_total
}

/// 内嵌 golden 的 manifest SHA-256（hex）。
pub fn golden_sha256() -> String {
    doc().manifest.manifest_sha256.clone()
}

fn matches_capability(a: &AgentDescriptor, key: &str) -> bool {
    match key {
        "ua" => !a.ua.is_empty(),
        "aliases" => !a.aliases.is_empty(),
        "website" => !a.website.is_empty(),
        "description" => !a.description.is_empty(),
        "plugin" => !a.plugin.is_empty(),
        "lists_models" => a.lists_models,
        "menu_live" => a.menu_live,
        "no_names" => a.no_names,
        "nested" => a.nested,
        "list_only" => a.list_only,
        "source_expr" => a.source_expr.is_some(),
        _ => false,
    }
}

/// 重算 golden 的 SHA-256 对拍，并校验 ID 唯一、必填字段非空。
///
/// 返回通过校验的条目数。校验口径：把内嵌 JSON 解析为 `serde_json::Value`，
/// 去掉 `manifest.manifest_sha256` 字段后做紧凑序列化，重算 SHA-256，与内嵌摘要比对。
pub fn verify_golden_integrity() -> Result<usize, String> {
    let value: Value = serde_json::from_str(GOLDEN_JSON)
        .map_err(|e| format!("golden JSON parse failed: {e}"))?;

    let stored = doc().manifest.manifest_sha256.clone();

    let recomputed = {
        let mut without = value.clone();
        if let Some(obj) = without.get_mut("manifest").and_then(|m| m.as_object_mut()) {
            obj.remove("manifest_sha256");
        }
        let canonical = serde_json::to_string(&without)
            .map_err(|e| format!("canonical encode failed: {e}"))?;
        sha256_hex(canonical.as_bytes())
    };

    if recomputed != stored {
        return Err(format!(
            "golden SHA-256 mismatch: recomputed {recomputed}, stored {stored}"
        ));
    }

    let agents = match value.get("agents").and_then(|a| a.as_array()) {
        Some(a) => a,
        None => return Err("golden missing agents array".to_string()),
    };

    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for entry in agents {
        let id = entry
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "agent entry missing id".to_string())?;
        if id.is_empty() {
            return Err("agent entry has empty id".to_string());
        }
        let name = entry
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("agent {id} missing name"))?;
        if name.is_empty() {
            return Err(format!("agent {id} has empty name"));
        }
        *seen.entry(id.to_string()).or_insert(0) += 1;
    }
    for (id, n) in &seen {
        if *n > 1 {
            return Err(format!("duplicate agent id: {id} x{n}"));
        }
    }

    if agents.len() != doc().manifest.entry_count {
        return Err(format!(
            "entry_count mismatch: golden {} vs manifest {}",
            agents.len(),
            doc().manifest.entry_count
        ));
    }
    Ok(agents.len())
}

/// SHA-256 十六进制（小写），自写 hex，避免引入 `hex` crate。
fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    hex_lower(&digest)
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integrity_check_passes() {
        let n = verify_golden_integrity().expect("golden integrity must pass");
        assert!(n >= 15, "expected a non-trivial matrix, got {n}");
    }

    #[test]
    fn required_agents_present() {
        for id in ["stepcode", "mothx", "penguin", "zoo-code", "vscodium"] {
            assert!(agent_by_id(id).is_some(), "{id} missing");
        }
    }

    #[test]
    fn stepcode_descriptor_fields_match_source() {
        let a = agent_by_id("stepcode").expect("stepcode");
        assert_eq!(a.name, "StepCode");
        assert_eq!(a.icon, "stepfun");
        assert_eq!(a.bin, "step");
        assert_eq!(a.aliases, vec!["step"]);
        assert_eq!(a.ua, vec!["stepcode"]);
        assert_eq!(a.source_file, "internal/agent/stepcode.go");
    }

    #[test]
    fn mothx_descriptor_fields_match_source() {
        let a = agent_by_id("mothx").expect("mothx");
        assert_eq!(a.name, "MothX");
        assert_eq!(a.icon, "mothx");
        assert_eq!(a.bin, "mothx");
        assert_eq!(a.aliases, vec!["vibecoding"]);
        assert!(a.list_only);
    }

    #[test]
    fn penguin_descriptor_fields_match_source() {
        let a = agent_by_id("penguin").expect("penguin");
        assert_eq!(a.name, "PenguinHarness");
        assert_eq!(a.icon, "penguin-color");
        assert_eq!(a.bin, "penguin");
        assert_eq!(
            a.aliases,
            vec!["penguin-harness", "penguinharness"]
        );
        assert!(a.list_only);
    }

    #[test]
    fn zoocode_descriptor_fields_match_source() {
        let a = agent_by_id("zoo-code").expect("zoo-code");
        assert_eq!(a.name, "Zoo Code");
        assert_eq!(a.icon, "zoo-code");
        assert_eq!(a.aliases, vec!["zoo", "zoocode"]);
    }

    #[test]
    fn vscodium_descriptor_fields_match_source() {
        let a = agent_by_id("vscodium").expect("vscodium");
        assert_eq!(a.name, "VSCodium");
        assert_eq!(a.bin, "codium");
        assert_eq!(a.aliases, vec!["codium", "vscodium-chat"]);
        assert_eq!(a.icon, "vscode");
    }

    #[test]
    fn lookup_is_case_insensitive_and_alias_aware() {
        assert!(agent_by_id("STEPCODE").is_some());
        assert!(agent_by_id("StepCode").is_some());
        assert!(agent_by_id("penguinharness").is_some());
        assert!(agent_by_id("zoocode").is_some());
        assert!(agent_by_id("").is_none());
        assert!(agent_by_id("does-not-exist").is_none());
    }

    #[test]
    fn ids_are_unique_and_count_matches() {
        let agents = all_agents();
        let ids: std::collections::HashSet<&str> = agents.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids.len(), agents.len());
        assert_eq!(ids.len(), doc().manifest.unique_ids);
    }

    #[test]
    fn capability_query_ua() {
        let with_ua = agents_supporting("ua");
        assert!(with_ua.iter().any(|a| a.id == "stepcode"));
        assert!(with_ua.iter().all(|a| !a.ua.is_empty()));
    }

    #[test]
    fn capability_query_flags() {
        let list_only = agents_supporting("list_only");
        assert!(list_only.iter().any(|a| a.id == "penguin"));
        assert!(list_only.iter().all(|a| a.list_only));
    }

    #[test]
    fn source_expr_preserved_not_fabricated() {
        let a = agent_by_id("stepcode").expect("stepcode");
        let exprs = a.source_expr.as_ref().expect("stepcode keeps sourceExpr");
        assert!(exprs.contains_key("Check"));
        assert!(exprs.contains_key("Fields"));
        // 表达式字段不被填成字面量
        assert!(exprs.contains_key("Dir"));
    }

    #[test]
    fn matrix_summary_counts_consistent() {
        let agents = all_agents();
        let alias_total: usize = agents.iter().map(|a| a.aliases.len()).sum();
        assert_eq!(alias_total, doc().manifest.alias_total);
        assert_eq!(agents.len(), doc().manifest.entry_count);
    }

    #[test]
    fn vscode_family_present() {
        for id in ["vscode", "vscode-insiders", "vscodium"] {
            assert!(agent_by_id(id).is_some(), "{id} missing");
        }
    }

    #[test]
    fn accessors_match_golden() {
        assert_eq!(unique_id_count(), all_agents().len());
        assert_eq!(alias_total(), all_agents().iter().map(|a| a.aliases.len()).sum::<usize>());
        assert!(!golden_sha256().is_empty());
    }

    #[test]
    fn lookup_by_alias_case_insensitive() {
        assert!(agent_by_id("PENGUINHARNESS").is_some());
        assert!(agent_by_id("ZOO").is_some());
    }

    #[test]
    fn capability_lists_models() {
        let with_models = agents_supporting("lists_models");
        assert!(!with_models.is_empty());
        assert!(with_models.iter().all(|a| a.lists_models));
    }

    #[test]
    fn every_entry_has_nonempty_id_and_name() {
        for a in all_agents() {
            assert!(!a.id.is_empty());
            assert!(!a.name.is_empty());
        }
    }
}
