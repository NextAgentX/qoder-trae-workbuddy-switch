//! Command-line resolution and flag parsing against the upstream-derived
//! golden tree. Aliases resolve to their canonical name; unknown flags
//! return a structured `UnknownFlag` (never silently ignored), mirroring
//! upstream's `strayFlag` rejection rule.

use super::contract::contract;
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlagValue {
    /// Bare bool flag, or an explicit `--flag=true|false`.
    Bool(bool),
    /// Value carried after `--flag value` or `--flag=value`.
    Value(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedFlag {
    pub name: String,
    pub value: FlagValue,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedInvocation {
    /// Canonical command path, e.g. `["gateway-key", "issue"]`.
    pub path: Vec<String>,
    pub flags: Vec<ParsedFlag>,
    pub positional: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliParseError {
    /// First token matches no known top-level command or agent.
    UnknownCommand { token: String, candidates: Vec<String> },
    /// A flag no command takes.
    UnknownFlag {
        path: Vec<String>,
        token: String,
        candidates: Vec<String>,
    },
    /// `--flag=not-a-bool` on a bool flag.
    BadBoolValue { flag: String, value: String },
    /// Command line could not be interpreted at all.
    InvalidInvocation(String),
}

impl std::fmt::Display for CliParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CliParseError::UnknownCommand { token, .. } => {
                write!(f, "unknown command `{token}`")
            }
            CliParseError::UnknownFlag { path, token, .. } => {
                write!(f, "unknown flag `{token}` for `{}`", path.join(" "))
            }
            CliParseError::BadBoolValue { flag, value } => {
                write!(f, "`{flag}` is a bool flag, got `{value}`")
            }
            CliParseError::InvalidInvocation(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for CliParseError {}

fn candidate_flags(path: &[String]) -> Vec<String> {
    let c = contract();
    let mut out: BTreeSet<String> = BTreeSet::new();
    for g in c.global_flag_names() {
        out.insert(g.to_string());
    }
    if let Some(node) = c.find_top_level(path.first().map(|s| s.as_str()).unwrap_or("")) {
        if node.name == "gateway-key" {
            if let Some(sub) = path.get(1).and_then(|s| c.gateway_key_sub(s.as_str())) {
                for f in &sub.flags {
                    out.insert(f.name.clone());
                }
            }
        }
    }
    out.into_iter().collect()
}

/// Parse a raw argument vector (without the program name) into a resolved
/// invocation. `--` stops flag parsing; everything after it is positional.
pub fn parse_command(args: &[String]) -> Result<ParsedInvocation, CliParseError> {
    let c = contract();
    let first = match args.first() {
        Some(t) => t.as_str(),
        None => {
            return Err(CliParseError::UnknownCommand {
                token: String::new(),
                candidates: c.top_level_nodes().iter().map(|n| n.name.clone()).collect(),
            })
        }
    };

    let node = c.find_top_level(first).ok_or_else(|| CliParseError::UnknownCommand {
        token: first.to_string(),
        candidates: c.top_level_nodes().iter().map(|n| n.name.clone()).collect(),
    })?;

    let mut path = vec![node.name.clone()];
    let mut rest: &[String] = &args[1..];

    // gateway-key <subcommand>
    if node.name == "gateway-key" {
        if let Some(sub) = rest.first() {
            match c.gateway_key_sub(sub.as_str()) {
                Some(gk) => {
                    path.push(gk.name.clone());
                    rest = &rest[1..];
                }
                None => {
                    // Unknown subcommand: keep the top-level path but record
                    // the token as positional, mirroring upstream dispatch
                    // which reports a usage error for the bad subcommand.
                }
            }
        }
    }

    let allowed = candidate_flags(&path);
    let mut flags: Vec<ParsedFlag> = Vec::new();
    let mut positional: Vec<String> = Vec::new();
    let mut after_dash_dash = false;
    let mut i = 0;

    while i < rest.len() {
        let tok = &rest[i];
        if after_dash_dash {
            positional.push(tok.clone());
            i += 1;
            continue;
        }
        if tok == "--" {
            after_dash_dash = true;
            i += 1;
            continue;
        }
        if !tok.starts_with('-') || tok == "-" {
            positional.push(tok.clone());
            i += 1;
            continue;
        }

        let (name, inline_value) = match tok.split_once('=') {
            Some((n, v)) => (n.to_string(), Some(v.to_string())),
            None => (tok.clone(), None),
        };

        if !allowed.contains(&name) {
            return Err(CliParseError::UnknownFlag {
                path: path.clone(),
                token: tok.clone(),
                candidates: allowed,
            });
        }

        let value = match inline_value {
            Some(v) => {
                if v == "true" {
                    FlagValue::Bool(true)
                } else if v == "false" {
                    FlagValue::Bool(false)
                } else {
                    FlagValue::Value(v)
                }
            }
            None => {
                // Value-taking flag: consume the next token unless it is a
                // flag or absent. Bare bool otherwise.
                match rest.get(i + 1) {
                    Some(next) if next.starts_with('-') && next != "-" => FlagValue::Bool(true),
                    Some(next) => {
                        i += 1;
                        FlagValue::Value(next.clone())
                    }
                    None => FlagValue::Bool(true),
                }
            }
        };
        flags.push(ParsedFlag { name, value });
        i += 1;
    }

    Ok(ParsedInvocation {
        path,
        flags,
        positional,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unknown_command_with_candidates() {
        let err = parse_command(&["definitely-not-a-cmd".to_string()]).unwrap_err();
        match err {
            CliParseError::UnknownCommand { candidates, .. } => {
                assert!(candidates.contains(&"gateway-key".to_string()));
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}

#[cfg(test)]
mod more_tests {
    use super::*;

    fn v(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn resolves_top_level_by_canonical_name() {
        let p = parse_command(&v(&["accounts", "--json"])).unwrap();
        assert_eq!(p.path, vec!["accounts"]);
        assert!(p.flags.iter().any(|f| f.name == "--json"));
    }

    #[test]
    fn resolves_top_level_alias() {
        let p = parse_command(&v(&["account"])).unwrap();
        assert_eq!(p.path, vec!["accounts"]);
        let p = parse_command(&v(&["artifact"])).unwrap();
        assert_eq!(p.path, vec!["artifacts"]);
    }

    #[test]
    fn resolves_gateway_key_subcommand() {
        let p = parse_command(&v(&["gateway-key", "issue", "--ttl", "1h"])).unwrap();
        assert_eq!(p.path, vec!["gateway-key", "issue"]);
        assert!(p.flags.iter().any(|f| f.name == "--ttl"));
    }

    #[test]
    fn resolves_gateway_key_sub_alias() {
        let p = parse_command(&v(&["gateway-key", "group"])).unwrap();
        assert_eq!(p.path, vec!["gateway-key", "groups"]);
        let p = parse_command(&v(&["gateway-key", "masking"])).unwrap();
        assert_eq!(p.path, vec!["gateway-key", "redact"]);
    }

    #[test]
    fn unknown_gateway_key_subcommand_is_positional() {
        let p = parse_command(&v(&["gateway-key", "nope"])).unwrap();
        assert_eq!(p.path, vec!["gateway-key"]);
        assert_eq!(p.positional, vec!["nope"]);
    }

    #[test]
    fn rejects_unknown_flag() {
        let err = parse_command(&v(&["accounts", "--totally-unknown"])).unwrap_err();
        match err {
            CliParseError::UnknownFlag { path, token, candidates } => {
                assert_eq!(path, vec!["accounts"]);
                assert_eq!(token, "--totally-unknown");
                assert!(candidates.iter().any(|c| c == "--json"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn parses_flag_equals_value() {
        let p = parse_command(&v(&["gateway-key", "issue", "--ttl=1h"])).unwrap();
        let f = p.flags.iter().find(|f| f.name == "--ttl").unwrap();
        assert_eq!(f.value, FlagValue::Value("1h".to_string()));
    }

    #[test]
    fn parses_bare_bool_flag() {
        let p = parse_command(&v(&["gateway-key", "issue", "--read-only"])).unwrap();
        let f = p.flags.iter().find(|f| f.name == "--read-only").unwrap();
        assert_eq!(f.value, FlagValue::Bool(true));
    }

    #[test]
    fn parses_bool_flag_equals_false() {
        let p = parse_command(&v(&["gateway-key", "issue", "--read-only=false"])).unwrap();
        let f = p.flags.iter().find(|f| f.name == "--read-only").unwrap();
        assert_eq!(f.value, FlagValue::Bool(false));
    }

    #[test]
    fn dash_dash_makes_rest_positional() {
        let p = parse_command(&v(&["accounts", "--", "--json", "x"])).unwrap();
        assert!(p.flags.is_empty());
        assert_eq!(p.positional, vec!["--json", "x"]);
    }

    #[test]
    fn consumes_next_token_as_value() {
        let p = parse_command(&v(&["gateway-key", "issue", "--name", "demo"])).unwrap();
        let f = p.flags.iter().find(|f| f.name == "--name").unwrap();
        assert_eq!(f.value, FlagValue::Value("demo".to_string()));
    }

    #[test]
    fn unknown_following_flag_is_rejected_not_ignored() {
        let err = parse_command(&v(&["accounts", "--json", "--next"])).unwrap_err();
        match err {
            CliParseError::UnknownFlag { token, .. } => assert_eq!(token, "--next"),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn bare_flag_without_value_is_bool() {
        let p = parse_command(&v(&["accounts", "--json"])).unwrap();
        let f = p.flags.iter().find(|f| f.name == "--json").unwrap();
        assert_eq!(f.value, FlagValue::Bool(true));
    }

    #[test]
    fn empty_args_unknown_command() {
        let err = parse_command(&[]).unwrap_err();
        assert!(matches!(err, CliParseError::UnknownCommand { .. }));
    }

    #[test]
    fn positional_args_collected() {
        let p = parse_command(&v(&["provider", "add", "deepseek", "sk-123"])).unwrap();
        assert_eq!(p.positional, vec!["add", "deepseek", "sk-123"]);
    }
}

#[cfg(test)]
mod more_parser_tests {
    use super::*;

    fn v(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn resolves_webdav_and_library_aliases() {
        assert_eq!(parse_command(&v(&["dav"])).unwrap().path, vec!["webdav"]);
        assert_eq!(parse_command(&v(&["lib"])).unwrap().path, vec!["library"]);
        assert_eq!(parse_command(&v(&["plugins"])).unwrap().path, vec!["plugin"]);
    }

    #[test]
    fn resolves_redact_alias() {
        let p = parse_command(&v(&["gateway-key", "masking"])).unwrap();
        assert_eq!(p.path, vec!["gateway-key", "redact"]);
    }

    #[test]
    fn parses_multiple_flags() {
        let p = parse_command(&v(&["gateway-key", "issue", "--ttl", "1h", "--name", "n", "--read-only"])).unwrap();
        assert!(p.flags.iter().any(|f| f.name == "--ttl"));
        assert!(p.flags.iter().any(|f| f.name == "--name"));
        assert!(p.flags.iter().any(|f| f.name == "--read-only"));
    }

    #[test]
    fn positional_after_value_flag() {
        let p = parse_command(&v(&["provider", "add", "deepseek", "sk-1", "--json"])).unwrap();
        assert!(p.positional.contains(&"deepseek".to_string()));
        assert!(p.flags.iter().any(|f| f.name == "--json"));
    }

    #[test]
    fn strict_bool_true_value() {
        let p = parse_command(&v(&["accounts", "--json=true"])).unwrap();
        let f = p.flags.iter().find(|f| f.name == "--json").unwrap();
        assert_eq!(f.value, FlagValue::Bool(true));
    }

    #[test]
    fn rejects_unknown_short_flag() {
        let err = parse_command(&v(&["accounts", "-z"])).unwrap_err();
        assert!(matches!(err, CliParseError::UnknownFlag { .. }));
    }

    #[test]
    fn gk_issue_candidates_include_ttl() {
        let err = parse_command(&v(&["gateway-key", "issue", "--nope"])).unwrap_err();
        match err {
            CliParseError::UnknownFlag { candidates, .. } => {
                assert!(candidates.contains(&"--ttl".to_string()));
                assert!(candidates.contains(&"--json".to_string()));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn unknown_command_candidates_are_nonempty() {
        let err = parse_command(&v(&["zzz"])).unwrap_err();
        match err {
            CliParseError::UnknownCommand { candidates, .. } => assert!(!candidates.is_empty()),
            other => panic!("{other:?}"),
        }
    }
}
