//! Port of upstream `help_cli.go` / `flags_cli.go` help and stray-flag rules.
//!
//! Upstream anchor: `internal/cli/help_cli.go` (`helpAsked`, `helpFor`,
//! `usageLines`) and `internal/cli/flags_cli.go` (`strayFlag`, `isFlag`,
//! `passesWords`). Semantics are copied verbatim, including the fact that
//! `helpAsked` does **not** stop scanning at a `--` token.

use super::contract::contract;
use super::parser::CliParseError;

/// Port of upstream `helpAsked(args)`: `-h`/`--help` anywhere in args, or
/// `args[1] == "help"`. Faithful to upstream: a `--` token does not stop
/// the scan.
pub fn help_asked(args: &[String]) -> bool {
    for a in args {
        if a == "-h" || a == "--help" {
            return true;
        }
    }
    args.len() > 1 && args[1] == "help"
}

/// Port of upstream `isFlag`: a `-`-prefixed token that is neither `-`
/// alone nor a numeric value.
pub fn is_flag(s: &str) -> bool {
    if !s.starts_with('-') || s == "-" {
        return false;
    }
    s.parse::<f64>().is_err()
}

/// Port of upstream `passesWords`: commands whose words are another
/// program's own flags, which must not be audited as stray magpie flags.
pub fn passes_words(args: &[String]) -> bool {
    let c = match args.first() {
        Some(c) => c.as_str(),
        None => return false,
    };
    if contract().passes_words().iter().any(|p| p == c) {
        return true;
    }
    // Upstream special cases: `library lib mcp add|here` and
    // `provider models|refresh|fetch`.
    if (c == "library" || c == "lib") && args.len() > 2 && args[1] == "mcp"
        && (args[2] == "add" || args[2] == "here")
    {
        return true;
    }
    c == "provider" && args.len() > 1 && ["models", "refresh", "fetch"].contains(&args[1].as_str())
}

/// Port of upstream `strayFlag`: first unknown `-`-prefixed token in
/// `args[1..]`, stopping at `--`. Returns the full offending token.
pub fn stray_flag(args: &[String]) -> Option<String> {
    if args.len() < 2 || args[0].starts_with('-') || passes_words(args) {
        return None;
    }
    let known = contract().global_flag_names();
    for a in &args[1..] {
        if a == "--" {
            return None;
        }
        if !is_flag(a) {
            continue;
        }
        let name = a.split('=').next().unwrap_or(a);
        if !known.iter().any(|k| *k == name) {
            return Some(a.clone());
        }
    }
    None
}

/// Port of upstream `helpFor(args)`: the command's own usage where it has
/// one, otherwise the whole-app root usage. Returns the trimmed help text
/// (upstream `strings.TrimRight(helpFor(args), "\n")`).
pub fn render_help(args: &[String]) -> Result<String, CliParseError> {
    let c = contract();
    let cmd = match args.first() {
        Some(c) => c.as_str(),
        None => return Ok(c.root_usage().trim_end_matches('\n').to_string()),
    };
    if ["-h", "--help", "help"].contains(&cmd) {
        return Ok(c.root_usage().trim_end_matches('\n').to_string());
    }

    let node = match c.find_top_level(cmd) {
        Some(n) => n,
        None => return Ok(c.root_usage().trim_end_matches('\n').to_string()),
    };

    // Second-token specific usage (e.g. `model spec`, `library project`).
    if let Some(sub) = args.get(1) {
        if let Some(usage) = node.usage_by_subcommand.get(sub.as_str()) {
            return Ok(usage.trim_end_matches('\n').to_string());
        }
    }

    if node.name == "gateway-key" {
        if let Some(sub) = args.get(1) {
            if let Some(gk) = c.gateway_key_sub(sub.as_str()) {
                if !gk.usage.is_empty() {
                    return Ok(gk.usage.trim_end_matches('\n').to_string());
                }
            }
        }
        if !node.usage.is_empty() {
            return Ok(node.usage.trim_end_matches('\n').to_string());
        }
        return Ok(c.root_usage().trim_end_matches('\n').to_string());
    }

    if !node.usage.is_empty() {
        Ok(node.usage.trim_end_matches('\n').to_string())
    } else {
        Ok(c.root_usage().trim_end_matches('\n').to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn help_asked_basic() {
        assert!(!help_asked(&v(&[])));
        assert!(!help_asked(&v(&["cmd"])));
        assert!(help_asked(&v(&["cmd", "--help"])));
        assert!(help_asked(&v(&["cmd", "-h"])));
        assert!(help_asked(&v(&["--help"])));
        assert!(help_asked(&v(&["-h"])));
    }

    #[test]
    fn help_asked_help_word_at_index_one() {
        assert!(help_asked(&v(&["cmd", "help"])));
        assert!(help_asked(&v(&["cmd", "help", "x"])));
        // `help` later in the vector is not the positional help word.
        assert!(!help_asked(&v(&["cmd", "x", "help"])));
        // A lone `help` carries no second token.
        assert!(!help_asked(&v(&["help"])));
    }

    #[test]
    fn help_asked_flag_anywhere() {
        assert!(help_asked(&v(&["cmd", "x", "--help"])));
        assert!(help_asked(&v(&["cmd", "x", "y", "-h"])));
        assert!(help_asked(&v(&["cmd", "--help", "x"])));
    }

    #[test]
    fn help_asked_does_not_stop_at_dash_dash() {
        // Upstream helpAsked scans the whole vector; a `--` token does not
        // terminate the scan (faithful port of help_cli.go).
        assert!(help_asked(&v(&["cmd", "--", "--help"])));
        assert!(help_asked(&v(&["cmd", "--", "-h"])));
    }

    #[test]
    fn help_asked_non_flag_words() {
        assert!(!help_asked(&v(&["cmd", "--verbose"])));
        assert!(!help_asked(&v(&["cmd", "model", "opus"])));
    }

    #[test]
    fn stray_flag_none_for_known_flags() {
        assert!(stray_flag(&v(&["cmd", "--json"])).is_none());
        assert!(stray_flag(&v(&["cmd", "--addr", "x"])).is_none());
        assert!(stray_flag(&v(&["cmd", "-y"])).is_none());
    }

    #[test]
    fn stray_flag_reports_unknown_token() {
        let got = stray_flag(&v(&["cmd", "--bogus"])).unwrap();
        assert_eq!(got, "--bogus");
        let got = stray_flag(&v(&["cmd", "--bogus=value"])).unwrap();
        assert_eq!(got, "--bogus=value");
        let got = stray_flag(&v(&["cmd", "-z"])).unwrap();
        assert_eq!(got, "-z");
    }

    #[test]
    fn stray_flag_stops_at_dash_dash() {
        assert!(stray_flag(&v(&["cmd", "--", "--bogus"])).is_none());
    }

    #[test]
    fn stray_flag_leading_dash_command_and_passthrough() {
        assert!(stray_flag(&v(&["-Embedding", "--bogus"])).is_none());
        assert!(stray_flag(&v(&["tool", "--bogus"])).is_none());
        assert!(stray_flag(&v(&["tools", "--bogus"])).is_none());
        assert!(stray_flag(&v(&["mcp", "--bogus"])).is_none());
    }

    #[test]
    fn stray_flag_numbers_and_dash_are_values() {
        assert!(stray_flag(&v(&["cmd", "-1"])).is_none());
        assert!(stray_flag(&v(&["cmd", "-"])).is_none());
        assert!(stray_flag(&v(&["cmd", "123"])).is_none());
    }

    #[test]
    fn render_help_root_for_help_words() {
        let root = render_help(&v(&["-h"])).unwrap();
        assert!(!root.is_empty());
        assert!(render_help(&v(&["--help"])).unwrap() == root);
        assert!(render_help(&v(&["help"])).unwrap() == root);
    }

    #[test]
    fn render_help_known_top_level_non_empty() {
        for cmd in ["accounts", "model", "provider", "quota", "status", "settings", "webdav"] {
            let out = render_help(&v(&[cmd])).unwrap();
            assert!(!out.is_empty(), "{cmd} help empty");
        }
    }

    #[test]
    fn render_help_gateway_key_combined() {
        let out = render_help(&v(&["gateway-key"])).unwrap();
        assert!(out.contains("gateway-key"));
        assert!(out.contains("list"));
    }

    #[test]
    fn render_help_gateway_key_subcommand() {
        let out = render_help(&v(&["gateway-key", "issue"])).unwrap();
        assert!(out.contains("issue"));
        assert!(out.contains("--ttl"));
    }

    #[test]
    fn render_help_second_token_specific() {
        let out = render_help(&v(&["sessions", "search"])).unwrap();
        assert!(out.contains("search"));
        let out = render_help(&v(&["model", "spec"])).unwrap();
        assert!(out.contains("spec"));
    }

    #[test]
    fn render_help_unknown_command_falls_back_root() {
        let root = render_help(&v(&["-h"])).unwrap();
        let out = render_help(&v(&["no-such-command"])).unwrap();
        assert_eq!(out, root);
    }

    #[test]
    fn render_help_gateway_key_unknown_sub_falls_back_combined() {
        let combined = render_help(&v(&["gateway-key"])).unwrap();
        let out = render_help(&v(&["gateway-key", "no-such-sub"])).unwrap();
        assert_eq!(out, combined);
    }

    #[test]
    fn render_help_trims_trailing_newline() {
        let out = render_help(&v(&["doctor"])).unwrap();
        assert!(!out.ends_with('\n'));
    }
}

#[cfg(test)]
mod more_tests {
    use super::*;

    fn v(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn help_asked_trailing_dash_dash_only() {
        assert!(!help_asked(&v(&["cmd", "--"])));
        assert!(!help_asked(&v(&["cmd", "x", "--"])));
    }

    #[test]
    fn help_asked_flag_after_other_words() {
        assert!(help_asked(&v(&["cmd", "x", "-x", "--help"])));
        assert!(help_asked(&v(&["--help", "x"])));
        assert!(help_asked(&v(&["cmd", "help", "--help"])));
    }

    #[test]
    fn help_asked_version_flag_is_not_help() {
        assert!(!help_asked(&v(&["-v"])));
        assert!(!help_asked(&v(&["--version"])));
    }

    #[test]
    fn stray_flag_passes_provider_subcommand() {
        assert!(stray_flag(&v(&["provider", "models", "--bogus"])).is_none());
        assert!(stray_flag(&v(&["provider", "refresh", "--bogus"])).is_none());
    }

    #[test]
    fn stray_flag_passes_library_mcp_add() {
        assert!(stray_flag(&v(&["library", "mcp", "add", "--bogus"])).is_none());
        assert!(stray_flag(&v(&["lib", "mcp", "here", "--bogus"])).is_none());
    }

    #[test]
    fn stray_flag_known_value_with_equals() {
        assert!(stray_flag(&v(&["cmd", "--addr=host:1"])).is_none());
    }

    #[test]
    fn stray_flag_unknown_short_token() {
        assert_eq!(stray_flag(&v(&["cmd", "-z"])).unwrap(), "-z");
    }

    #[test]
    fn render_help_alias_resolves_to_canonical() {
        let accounts = render_help(&v(&["accounts"])).unwrap();
        assert_eq!(render_help(&v(&["account"])).unwrap(), accounts);
        let lib = render_help(&v(&["library"])).unwrap();
        assert_eq!(render_help(&v(&["lib"])).unwrap(), lib);
    }

    #[test]
    fn render_help_gateway_key_issuer_and_oidc() {
        assert!(render_help(&v(&["gateway-key", "issuer"])).unwrap().contains("issuer"));
        assert!(render_help(&v(&["gateway-key", "oidc"])).unwrap().contains("oidc"));
    }

    #[test]
    fn render_help_root_contains_command_family() {
        let root = render_help(&v(&["-h"])).unwrap();
        assert!(root.contains("gateway-key"));
        assert!(root.contains("accounts"));
    }

    #[test]
    fn render_help_model_spec_second_token() {
        let out = render_help(&v(&["model", "spec"])).unwrap();
        assert!(!out.is_empty());
    }
}
