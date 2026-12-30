//! Golden contract loading and typed model.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// Raw embedded golden manifest, produced by
/// `scripts/extract_cli_contract.py` from the fixed upstream source.
const GOLDEN_RAW: &str = include_str!("data/cli_contract_golden.json");

#[derive(Debug, Deserialize, Clone)]
pub struct FlagDef {
    pub name: String,
    pub kind: String,
    #[serde(rename = "valueType")]
    pub value_type: String,
    #[serde(default)]
    pub default: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct TopNode {
    pub name: String,
    pub aliases: Vec<String>,
    #[serde(default)]
    pub usage: String,
    #[serde(default, rename = "usageBySubcommand")]
    pub usage_by_subcommand: BTreeMap<String, String>,
    #[serde(default)]
    pub subcommands: Vec<String>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct JsonField {
    pub name: String,
    #[serde(rename = "goType")]
    pub go_type: String,
    #[serde(default)]
    pub omitempty: bool,
    #[serde(default)]
    pub nested: Option<Vec<JsonField>>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct JsonContract {
    pub kind: String,
    pub fields: Vec<JsonField>,
    pub note: String,
}

#[derive(Debug, Deserialize, Clone)]
pub struct GkSub {
    pub name: String,
    pub aliases: Vec<String>,
    #[serde(default)]
    pub subcommands: Vec<String>,
    #[serde(default)]
    pub flags: Vec<FlagDef>,
    #[serde(default)]
    pub usage: String,
    pub json: JsonContract,
}

#[derive(Debug, Deserialize, Clone)]
pub struct GatewayKey {
    pub count: u32,
    #[serde(rename = "acceptedKeywordCount")]
    pub accepted_keyword_count: u32,
    pub subcommands: Vec<GkSub>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct Summary {
    #[serde(rename = "commandNodeCount")]
    pub command_node_count: u32,
    #[serde(rename = "topLevelFamilyCount")]
    pub top_level_family_count: u32,
    #[serde(rename = "gatewayKeySubcommandCount")]
    pub gateway_key_subcommand_count: u32,
}

#[derive(Debug, Deserialize, Clone)]
pub struct Golden {
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    #[serde(default, rename = "rootUsage")]
    pub root_usage: String,
    #[serde(default, rename = "passesWords")]
    pub passes_words: Vec<String>,
    #[serde(rename = "globalFlags")]
    pub global_flags: Vec<FlagDef>,
    #[serde(rename = "topLevel")]
    pub top_level: Vec<TopNode>,
    #[serde(rename = "gatewayKey")]
    pub gateway_key: GatewayKey,
    pub summary: Summary,
    #[serde(rename = "manifestSha256")]
    pub manifest_sha256: String,
}

/// Handle to the parsed golden contract.
pub struct Contract {
    golden: Golden,
}

static CONTRACT: OnceLock<Contract> = OnceLock::new();

impl Contract {
    fn new(golden: Golden) -> Self {
        Self { golden }
    }

    pub fn golden(&self) -> &Golden {
        &self.golden
    }

    /// All top-level nodes in golden order.
    pub fn top_level_nodes(&self) -> &[TopNode] {
        &self.golden.top_level
    }

    /// Resolve a top-level command token by canonical name or alias.
    pub fn find_top_level(&self, token: &str) -> Option<&TopNode> {
        self.golden
            .top_level
            .iter()
            .find(|n| n.name == token || n.aliases.iter().any(|a| a == token))
    }

    /// Resolve a `gateway-key` subcommand token by canonical name or alias.
    pub fn gateway_key_sub(&self, token: &str) -> Option<&GkSub> {
        self.gateway_key()
            .subcommands
            .iter()
            .find(|n| n.name == token || n.aliases.iter().any(|a| a == token))
    }

    pub fn gateway_key(&self) -> &GatewayKey {
        &self.golden.gateway_key
    }

    pub fn root_usage(&self) -> &str {
        &self.golden.root_usage
    }

    pub fn global_flag_names(&self) -> Vec<&str> {
        self.golden
            .global_flags
            .iter()
            .map(|f| f.name.as_str())
            .collect()
    }

    pub fn passes_words(&self) -> &[String] {
        &self.golden.passes_words
    }
}

/// Load (once) the embedded golden contract.
pub fn contract() -> &'static Contract {
    CONTRACT.get_or_init(|| {
        let golden: Golden = serde_json::from_str(GOLDEN_RAW)
            .expect("embedded cli_contract_golden.json must parse");
        Contract::new(golden)
    })
}

/// Canonical JSON (sorted keys, two-space indent) matching the Python
/// `json.dumps(..., sort_keys=True, indent=2)` the extractor uses.
fn canonical_value(v: &serde_json::Value, out: &mut String, depth: usize) {
    match v {
        serde_json::Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            for (i, k) in keys.iter().enumerate() {
                let pad = "  ".repeat(depth + 1);
                out.push_str(&pad);
                out.push_str(&serde_json::to_string(k).unwrap());
                out.push_str(": ");
                canonical_value(&map[*k], out, depth + 1);
                if i + 1 < keys.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&"  ".repeat(depth));
            out.push('}');
        }
        serde_json::Value::Array(arr) => {
            if arr.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (i, item) in arr.iter().enumerate() {
                let pad = "  ".repeat(depth + 1);
                out.push_str(&pad);
                canonical_value(item, out, depth + 1);
                if i + 1 < arr.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&"  ".repeat(depth));
            out.push(']');
        }
        _ => {
            out.push_str(&serde_json::to_string(v).unwrap());
        }
    }
}

/// Recompute the SHA-256 of the canonical manifest payload (the manifest
/// with its own `manifestSha256` field stripped) and compare it to the
/// embedded hash. Pure Rust, no Python dependency, so it also passes on
/// the Windows host checkout.
pub fn verify_golden_self_hash() -> Result<String, String> {
    let value: serde_json::Value =
        serde_json::from_str(GOLDEN_RAW).map_err(|e| format!("golden JSON parse: {e}"))?;
    let expected = value
        .get("manifestSha256")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "manifestSha256 missing from golden".to_string())?
        .to_string();
    let mut payload = value.clone();
    if let Some(obj) = payload.as_object_mut() {
        obj.remove("manifestSha256");
    }
    let mut buf = String::new();
    canonical_value(&payload, &mut buf, 0);
    let digest = super::sandbox::sha256_hex(buf.as_bytes());
    if digest != expected {
        return Err(format!(
            "golden self-hash mismatch: embedded {expected}, recomputed {digest}"
        ));
    }
    Ok(digest)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_embedded_golden() {
        let c = contract();
        assert_eq!(c.golden().schema_version, 1);
        assert!(!c.root_usage().is_empty());
        assert!(!c.global_flag_names().is_empty());
    }

    #[test]
    fn summary_counts_are_consistent() {
        let c = contract();
        assert_eq!(c.top_level_nodes().len() as u32, c.golden().summary.top_level_family_count);
        assert_eq!(
            c.gateway_key().subcommands.len() as u32,
            c.golden().summary.gateway_key_subcommand_count
        );
        assert!(c.golden().summary.command_node_count >= 60);
    }

    #[test]
    fn self_hash_verifies() {
        verify_golden_self_hash().unwrap();
    }

    #[test]
    fn global_flags_are_known_tokens() {
        let c = contract();
        assert!(c.global_flag_names().iter().any(|f| *f == "--json"));
        assert!(c.global_flag_names().iter().any(|f| *f == "-h"));
    }
}

#[cfg(test)]
mod more_tests {
    use super::*;

    #[test]
    fn every_top_level_name_resolves() {
        let c = contract();
        for node in c.top_level_nodes() {
            assert!(c.find_top_level(&node.name).is_some());
            for alias in &node.aliases {
                assert!(c.find_top_level(alias).is_some(), "alias {alias}");
            }
        }
    }

    #[test]
    fn root_usage_names_the_app() {
        assert!(contract().root_usage().contains("magpie"));
    }

    #[test]
    fn gateway_key_accepted_keywords_include_aliases() {
        let c = contract();
        let alias_total: usize = c
            .gateway_key()
            .subcommands
            .iter()
            .map(|s| s.aliases.len())
            .sum();
        assert_eq!(
            c.gateway_key().accepted_keyword_count as usize,
            c.gateway_key().count as usize + alias_total
        );
    }

    #[test]
    fn global_flags_include_common_shorts() {
        let names = contract().global_flag_names();
        for f in ["-h", "-j", "-n", "-y"] {
            assert!(names.contains(&f));
        }
    }
}
