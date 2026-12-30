//! `gateway-key` subcommand contract.
//!
//! Upstream anchor: `internal/cli/gateway_keys_cli.go` (dispatch table) and
//! `internal/access/issue.go` (`Issue`, `Issued` structs). The upstream
//! `gateway-key issue --json` is a **business** output: it marshals the
//! issued `access.Issued` value. Upstream has no help JSON contract under
//! `gateway-key`; every other subcommand takes no `--json` at all.

use super::contract::contract;
use serde_json::Value;

/// Real upstream `gateway-key` canonical subcommand count (verified from
/// the dispatch table in `gateway_keys_cli.go`). The model ACC text says
/// "12"; the source actually dispatches this many.
pub const GATEWAY_KEY_EXPECTED_COUNT: u32 = 29;

/// Inputs accepted by `gateway-key issue`, mirroring the upstream
/// `access.Issue` struct (`internal/access/issue.go`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IssueInput {
    pub name: String,
    /// TTL in seconds (upstream `time.Duration`).
    pub ttl_secs: i64,
    pub models: Vec<String>,
    pub accounts: Vec<String>,
    pub tokens: i64,
    pub cost: f64,
    pub read_only: bool,
    pub issuer: String,
}

/// Validate issue inputs the way the upstream hand-written parser does:
/// TTL is required; tokens (when set) must be above 0; cost (when set)
/// must be above 0.
pub fn validate_issue_input(input: &IssueInput) -> Result<(), String> {
    if input.ttl_secs <= 0 {
        return Err("--ttl is a duration such as 30m, 1h or 24h".to_string());
    }
    if input.tokens < 0 {
        return Err("--tokens is a whole number above 0".to_string());
    }
    if input.cost < 0.0 {
        return Err("--cost is an amount in USD above 0".to_string());
    }
    Ok(())
}

/// Build the business JSON object for `gateway-key issue --json`, field
/// names and omitempty rules taken from the upstream `Issued` struct.
/// `id`, `secret` and `expires_ms` are supplied by the caller (the kernel
/// performs no store access); `expires_ms` is a Unix timestamp in
/// milliseconds, rendered as an RFC3339-ish numeric epoch for the schema
/// check.
pub fn build_issue_json(
    input: &IssueInput,
    id: &str,
    secret: &str,
    expires_ms: i64,
) -> Result<Value, String> {
    validate_issue_input(input)?;
    let mut obj = serde_json::Map::new();
    obj.insert("id".to_string(), Value::String(id.to_string()));
    obj.insert("name".to_string(), Value::String(input.name.clone()));
    obj.insert("key".to_string(), Value::String(secret.to_string()));
    obj.insert("expires".to_string(), Value::from(expires_ms));
    if !input.issuer.is_empty() {
        obj.insert("issuer".to_string(), Value::String(input.issuer.clone()));
    }
    if !input.models.is_empty() {
        obj.insert(
            "models".to_string(),
            Value::Array(input.models.iter().map(|m| Value::String(m.clone())).collect()),
        );
    }
    if !input.accounts.is_empty() {
        obj.insert(
            "accounts".to_string(),
            Value::Array(input.accounts.iter().map(|a| Value::String(a.clone())).collect()),
        );
    }
    if input.tokens > 0 || input.cost > 0.0 {
        let mut limit = serde_json::Map::new();
        limit.insert("period".to_string(), Value::String("total".to_string()));
        if input.tokens > 0 {
            limit.insert("tokens".to_string(), Value::from(input.tokens));
        }
        if input.cost > 0.0 {
            limit.insert("cost".to_string(), Value::from(input.cost));
        }
        obj.insert("limit".to_string(), Value::Object(limit));
    }
    if input.read_only {
        obj.insert("readOnly".to_string(), Value::Bool(true));
    }
    Ok(Value::Object(obj))
}

/// Names of every canonical `gateway-key` subcommand in golden order.
pub fn expected_subcommand_names() -> Vec<String> {
    contract()
        .gateway_key()
        .subcommands
        .iter()
        .map(|s| s.name.clone())
        .collect()
}

/// Look up a subcommand contract by name or alias.
pub fn subcommand(token: &str) -> Option<&'static super::contract::GkSub> {
    contract().gateway_key_sub(token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::contract::contract;

    #[test]
    fn golden_matches_expected_count() {
        assert_eq!(contract().gateway_key().count, GATEWAY_KEY_EXPECTED_COUNT);
        assert_eq!(expected_subcommand_names().len() as u32, GATEWAY_KEY_EXPECTED_COUNT);
    }

    #[test]
    fn subcommand_names_are_source_derived() {
        let names = expected_subcommand_names();
        for expected in [
            "list", "add", "rotate", "remove", "limit", "models", "aliases", "accounts",
            "groups", "key-group", "quotas", "kinds", "concurrency", "sessions", "skydive",
            "tier", "levels", "routing", "redact", "mcp", "access", "admin", "memory",
            "usage", "library", "move", "issue", "issuer", "oidc",
        ] {
            assert!(names.contains(&expected.to_string()), "missing {expected}");
        }
    }

    #[test]
    fn aliases_group_and_masking() {
        let groups = subcommand("group").unwrap();
        assert_eq!(groups.name, "groups");
        let redact = subcommand("masking").unwrap();
        assert_eq!(redact.name, "redact");
    }

    #[test]
    fn issue_json_is_business_output() {
        let issue = subcommand("issue").unwrap();
        assert_eq!(issue.json.kind, "business");
        let fields: Vec<&str> = issue.json.fields.iter().map(|f| f.name.as_str()).collect();
        for required in ["id", "name", "key", "expires"] {
            assert!(fields.contains(&required), "issue json missing {required}");
        }
    }

    #[test]
    fn other_subcommands_have_no_json_contract() {
        for sub in contract().gateway_key().subcommands.iter() {
            if sub.name != "issue" {
                assert_eq!(sub.json.kind, "none", "{} unexpected json", sub.name);
                assert!(sub.json.fields.is_empty());
            }
        }
    }

    #[test]
    fn every_subcommand_has_usage_naming_it() {
        for sub in contract().gateway_key().subcommands.iter() {
            assert!(!sub.usage.is_empty(), "{} usage empty", sub.name);
            assert!(sub.usage.contains(&sub.name), "{} usage does not name itself", sub.name);
        }
    }

    #[test]
    fn validate_issue_input_requires_ttl() {
        let mut input = IssueInput::default();
        assert!(validate_issue_input(&input).is_err());
        input.ttl_secs = 3600;
        assert!(validate_issue_input(&input).is_ok());
        input.tokens = -1;
        assert!(validate_issue_input(&input).is_err());
        input.tokens = 5;
        input.cost = -1.0;
        assert!(validate_issue_input(&input).is_err());
    }

    #[test]
    fn build_issue_json_schema_shape() {
        let input = IssueInput {
            name: "demo".to_string(),
            ttl_secs: 3600,
            models: vec!["deepseek/x".to_string()],
            accounts: vec![],
            tokens: 1000,
            cost: 0.0,
            read_only: true,
            issuer: "k1".to_string(),
        };
        let json = build_issue_json(&input, "id-1", "secret-once", 1_700_000_000_000).unwrap();
        let obj = json.as_object().unwrap();
        assert_eq!(obj["id"], serde_json::Value::String("id-1".into()));
        assert_eq!(obj["name"], serde_json::Value::String("demo".into()));
        assert_eq!(obj["key"], serde_json::Value::String("secret-once".into()));
        assert!(obj.contains_key("expires"));
        assert_eq!(obj["issuer"], serde_json::Value::String("k1".into()));
        assert!(obj.contains_key("models"));
        assert!(!obj.contains_key("accounts"));
        assert_eq!(obj["readOnly"], serde_json::Value::Bool(true));
        assert!(obj["limit"].as_object().unwrap().contains_key("tokens"));
    }

    #[test]
    fn build_issue_json_omits_empty_optional_fields() {
        let input = IssueInput {
            name: "min".to_string(),
            ttl_secs: 60,
            ..Default::default()
        };
        let json = build_issue_json(&input, "id-2", "s", 1_700_000_000_000).unwrap();
        let obj = json.as_object().unwrap();
        assert!(!obj.contains_key("issuer"));
        assert!(!obj.contains_key("models"));
        assert!(!obj.contains_key("accounts"));
        assert!(!obj.contains_key("limit"));
        assert!(!obj.contains_key("readOnly"));
    }

    #[test]
    fn build_issue_json_rejects_bad_input() {
        let input = IssueInput::default();
        assert!(build_issue_json(&input, "id", "s", 0).is_err());
    }
}

#[cfg(test)]
mod more_gk_tests {
    use super::*;

    #[test]
    fn issue_flags_are_source_derived() {
        let issue = subcommand("issue").unwrap();
        for f in ["--ttl", "--name", "--models", "--accounts", "--tokens", "--cost", "--read-only", "--from", "--json"] {
            assert!(issue.flags.iter().any(|x| x.name == f), "missing {f}");
        }
    }

    #[test]
    fn oidc_flags_are_source_derived() {
        let oidc = subcommand("oidc").unwrap();
        for f in ["--key", "--repo", "--ref", "--environment", "--claim", "--ttl", "--issuer", "--audience"] {
            assert!(oidc.flags.iter().any(|x| x.name == f), "missing {f}");
        }
    }

    #[test]
    fn limit_flags_are_source_derived() {
        let limit = subcommand("limit").unwrap();
        for f in ["--tokens", "--cost", "--cache-reads", "--model", "--account", "--stop-at"] {
            assert!(limit.flags.iter().any(|x| x.name == f), "missing {f}");
        }
    }

    #[test]
    fn issue_json_note_is_recorded() {
        let issue = subcommand("issue").unwrap();
        assert!(!issue.json.note.is_empty());
        assert_eq!(issue.json.kind, "business");
    }

    #[test]
    fn build_issue_json_carries_cost_limit() {
        let input = IssueInput {
            name: "c".to_string(),
            ttl_secs: 600,
            cost: 1.5,
            ..Default::default()
        };
        let json = build_issue_json(&input, "id", "s", 1).unwrap();
        let limit = json["limit"].as_object().unwrap();
        assert!(limit.contains_key("cost"));
        assert!(!limit.contains_key("tokens"));
    }

    #[test]
    fn subcommand_lookup_by_canonical_and_alias() {
        assert_eq!(subcommand("groups").unwrap().name, "groups");
        assert_eq!(subcommand("group").unwrap().name, "groups");
        assert!(subcommand("does-not-exist").is_none());
    }
}

#[cfg(test)]
mod flag_type_tests {
    use super::*;

    #[test]
    fn issue_flag_types_match_source() {
        let issue = subcommand("issue").unwrap();
        let by: std::collections::BTreeMap<&str, &str> = issue
            .flags
            .iter()
            .map(|f| (f.name.as_str(), f.value_type.as_str()))
            .collect();
        assert_eq!(by["--ttl"], "duration");
        assert_eq!(by["--tokens"], "int");
        assert_eq!(by["--cost"], "float");
        assert_eq!(by["--read-only"], "bool");
        assert_eq!(by["--json"], "bool");
        assert_eq!(by["--name"], "string");
        assert_eq!(by["--models"], "string-list");
    }

    #[test]
    fn issue_flag_defaults_match_source_zero_values() {
        let issue = subcommand("issue").unwrap();
        let by: std::collections::BTreeMap<&str, Option<&serde_json::Value>> = issue
            .flags
            .iter()
            .map(|f| (f.name.as_str(), f.default.as_ref()))
            .collect();
        assert_eq!(by["--read-only"], Some(&serde_json::Value::Bool(false)));
        assert_eq!(by["--tokens"], Some(&serde_json::Value::from(0)));
        assert_eq!(by["--name"], Some(&serde_json::Value::String(String::new())));
    }
}
