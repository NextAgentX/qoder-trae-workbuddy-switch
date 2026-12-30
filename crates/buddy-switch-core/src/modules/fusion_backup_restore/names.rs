//! 插件清单的展示名与控制字符清洗（移植自上游
//! `internal/backup/backup.go` 的 `shownSpec` / `ShownNames` / `oneLine`，
//! 以及 `internal/plugin/store.go` 的 `Name` / `IsPath` 与
//! `internal/plugin/gituser.go` 的 `WithoutUser`）。

use super::bundle::PluginEntry;
use std::collections::HashSet;

/// `unicode.IsPrint` 的精简移植：字母、数字、标记、标点、符号与可打印空格；
/// 控制字符、格式字符、零宽字符、代理项一律不可打印。
fn is_print(r: char) -> bool {
    r.is_alphanumeric() || r.is_ascii_punctuation() || r.is_ascii_graphic() || r == ' '
}

/// `unicode.IsSpace` 的精简移植。
fn is_space(r: char) -> bool {
    matches!(
        r,
        '\t' | '\n' | '\x0b' | '\x0c' | '\r' | ' ' | '\u{85}' | '\u{a0}'
    )
}

fn quote_rune(r: char, ascii: bool) -> String {
    let code = r as u32;
    match r {
        '"' => "\\\"".to_string(),
        '\\' => "\\\\".to_string(),
        '\n' => "\\n".to_string(),
        '\t' => "\\t".to_string(),
        '\r' => "\\r".to_string(),
        '\x07' => "\\a".to_string(),
        '\x08' => "\\b".to_string(),
        '\x0c' => "\\f".to_string(),
        '\x0b' => "\\v".to_string(),
        _ if code < 0x20 || (!ascii && !is_print(r)) || (ascii && code > 0x7e) => {
            if code <= 0xff {
                format!("\\x{:02x}", code)
            } else if code <= 0xffff {
                format!("\\u{:04x}", code)
            } else {
                format!("\\U{:08x}", code)
            }
        }
        c => c.to_string(),
    }
}

/// `strconv.QuoteToASCII`：双引号包裹，非 ASCII 与不可打印字符转义成 `\xXX` / `\uXXXX`。
fn quote_to_ascii(spec: &str) -> String {
    let mut out = String::with_capacity(spec.len() + 2);
    out.push('"');
    for r in spec.chars() {
        out.push_str(&quote_rune(r, true));
    }
    out.push('"');
    out
}

/// `strconv.Quote`（非 ASCII 原样保留，只转义不可打印字符）。
fn quote_go(spec: &str) -> String {
    let mut out = String::with_capacity(spec.len() + 2);
    out.push('"');
    for r in spec.chars() {
        out.push_str(&quote_rune(r, false));
    }
    out.push('"');
    out
}

/// `shownSpec`：清单里展示的插件 spec。除普通字母、数字与普通符号外
/// （空格、引号、其它文字等）一律加引号并把不可写字符写出。
pub fn shown_spec(spec: &str) -> String {
    let needs = spec.chars().any(|r| r <= ' ' || r > '~' || r == '"' || r == '\\');
    if needs {
        quote_to_ascii(spec)
    } else {
        spec.to_string()
    }
}

/// `ShownNames`：名字里有不可写字符时加引号并写出该字符。
pub fn shown_names(names: &[String]) -> Vec<String> {
    names
        .iter()
        .map(|n| {
            if n.chars().any(|r| !is_print(r)) {
                quote_go(n)
            } else {
                n.clone()
            }
        })
        .collect()
}

/// `oneLine`：把 s 压成一行，去掉没有样子的字符，空白折叠成单个空格。
pub fn one_line(s: &str) -> String {
    let mapped: String = s
        .chars()
        .map(|r| {
            if is_space(r) {
                ' '
            } else if !is_print(r) {
                '\0'
            } else {
                r
            }
        })
        .collect();
    let collapsed: String = mapped.chars().filter(|c| *c != '\0').collect();
    collapsed.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `IsPath`：spec 是文件或文件夹路径而不是包名。
pub fn is_path(spec: &str) -> bool {
    let s = spec.trim();
    s.starts_with("file://")
        || s.starts_with('.')
        || s.starts_with('/')
        || s.starts_with('\\')
        || drive_rooted(s)
}

fn drive_rooted(s: &str) -> bool {
    let b: Vec<char> = s.chars().collect();
    b.len() >= 3
        && b[0].is_ascii_alphabetic()
        && b[1] == ':'
        && (b[2] == '\\' || b[2] == '/')
}

/// `WithoutUser`：去掉 `git+https://user:token@host/...` 里的用户信息部分；
/// 没有 `://` 的原样返回。
pub fn without_user(spec: &str) -> String {
    if !spec.contains("://") {
        return spec.to_string();
    }
    let Some(scheme_end) = spec.find("://") else {
        return spec.to_string();
    };
    let scheme = &spec[..scheme_end + 3];
    let rest = &spec[scheme_end + 3..];
    let Some(at) = rest.find('@') else {
        return spec.to_string();
    };
    // 用户信息段里不允许出现 `/`（否则会被当成主机路径的一部分）。
    let userinfo = &rest[..at];
    if userinfo.contains('/') {
        return spec.to_string();
    }
    format!("{}{}", scheme, &rest[at + 1..])
}

/// `Name`：spec 命名的包名（去掉版本号）；git 仓库/路径原样返回。
pub fn name(spec: &str) -> String {
    let spec = spec.trim();
    if is_path(spec) {
        return spec.to_string();
    }
    // IsGit 的精简判定：不含路径分隔、且是 `host:owner/repo` 或 `git+…` / `http…` 形式。
    if looks_like_git(spec) {
        return without_user(spec);
    }
    match spec.rfind('@') {
        Some(at) if at > 0 => spec[..at].to_string(),
        _ => spec.to_string(),
    }
}

fn looks_like_git(spec: &str) -> bool {
    if spec.starts_with('@') {
        return false;
    }
    spec.starts_with("github:")
        || spec.starts_with("gitlab:")
        || spec.starts_with("bitbucket:")
        || spec.starts_with("git+")
        || spec.starts_with("git://")
        || spec.starts_with("https://")
        || spec.starts_with("http://")
        || spec.contains('/')
}

/// `PluginsNotHere`：另一台机器带来的插件里，本机还没有的那些；
/// 空 spec、路径型、本机已有的跳过，按包名去重。
pub fn plugins_not_here(entries: &[PluginEntry], here_names: &[String]) -> Vec<PluginEntry> {
    let mut here: HashSet<String> = here_names.iter().cloned().collect();
    let mut out: Vec<PluginEntry> = Vec::new();
    for e in entries {
        let mut e = e.clone();
        e.spec = without_user(e.spec.trim());
        if e.spec.is_empty() || is_path(&e.spec) || here.contains(&name(&e.spec)) {
            continue;
        }
        here.insert(name(&e.spec));
        out.push(e);
    }
    out
}

/// `NewPlugins`：备份要在本机安装的插件，按 `shownSpec` 命名。
/// `None` 是旧版/未带清单（Go nil），返回 `None`；空清单返回空列表。
pub fn new_plugins(
    bundle_plugins: Option<&[PluginEntry]>,
    here_names: &[String],
) -> Option<Vec<String>> {
    match bundle_plugins {
        None => None,
        Some(es) => Some(
            plugins_not_here(es, here_names)
                .iter()
                .map(|e| shown_spec(&e.spec))
                .collect(),
        ),
    }
}

/// `pluginsNotInFile`：`PluginsLeft` 里本机（文件夹/文件插件）还没有的名字，
/// 经 `ShownNames` 展示。
pub fn plugins_not_in_file(plugins_left: &[String], here_local: &[String]) -> Vec<String> {
    if plugins_left.is_empty() {
        return Vec::new();
    }
    let here: HashSet<&str> = here_local.iter().map(|s| s.as_str()).collect();
    let out: Vec<String> = plugins_left
        .iter()
        .filter(|n| !here.contains(n.as_str()))
        .cloned()
        .collect();
    shown_names(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shown_spec_plain_unquoted() {
        assert_eq!(shown_spec("@scope/x@1.2"), "@scope/x@1.2");
        assert_eq!(shown_spec("mcp-server-git"), "mcp-server-git");
    }

    #[test]
    fn shown_spec_quoted_with_spaces() {
        assert_eq!(shown_spec("my plugin"), "\"my plugin\"");
    }

    #[test]
    fn shown_spec_quotes_backslash_and_quote() {
        assert_eq!(shown_spec("a\\b"), "\"a\\\\b\"");
        assert_eq!(shown_spec("say \"hi\""), "\"say \\\"hi\\\"\"");
    }

    #[test]
    fn shown_spec_escapes_ansi_escape() {
        // 上游测试 `NOT A\u001b[31m\nPACKAGE\u202e`
        let spec = "NOT A\u{1b}[31m\nPACKAGE\u{202e}";
        assert_eq!(
            shown_spec(spec),
            "\"NOT A\\x1b[31m\\nPACKAGE\\u202e\""
        );
    }

    #[test]
    fn one_line_keeps_plain_text() {
        assert_eq!(one_line("npx -y @mcp/fetch"), "npx -y @mcp/fetch");
    }

    #[test]
    fn one_line_folds_whitespace() {
        assert_eq!(one_line("a\t b\n c"), "a b c");
    }

    #[test]
    fn one_line_drops_control_and_bidi() {
        let s = "ok\u{1b}[31m\u{202e}red\u{202d}";
        // 不可打印的 ESC 与双向控制符被删掉；CSI 的可打印参数保留。
        assert_eq!(one_line(s), "ok[31mred");
    }

    #[test]
    fn one_line_drops_zero_width() {
        assert_eq!(one_line("a\u{200b}b"), "ab");
    }

    #[test]
    fn one_line_folds_cr_tab() {
        assert_eq!(one_line("a\r\nb\tc"), "a b c");
    }

    #[test]
    fn shown_spec_escapes_cr_tab() {
        let s = "a\r\tb";
        let out = shown_spec(s);
        assert!(out.contains("\\r"));
        assert!(out.contains("\\t"));
        assert!(!out.contains('\r'));
    }

    #[test]
    fn shown_spec_escapes_bidi_202d() {
        let s = "x\u{202d}y";
        let out = shown_spec(s);
        assert!(out.contains("\\u202d"));
        assert!(!out.contains('\u{202d}'));
    }

    #[test]
    fn shown_names_quotes_nonprintable() {
        let out = shown_names(&["plain".to_string(), "x\ny".to_string()]);
        assert_eq!(out, vec!["plain", "\"x\\ny\""]);
    }

    #[test]
    fn name_strips_version() {
        assert_eq!(name("@scope/x@1.2.3"), "@scope/x");
        assert_eq!(name("mcp-server-git"), "mcp-server-git");
    }

    #[test]
    fn name_keeps_path() {
        assert_eq!(name("/Users/me/my-plugin"), "/Users/me/my-plugin");
        assert_eq!(name("./my-plugin"), "./my-plugin");
    }

    #[test]
    fn name_keeps_git_remote() {
        assert_eq!(
            name("git+https://ghp_abc@github.com/owner/repo.git"),
            "git+https://github.com/owner/repo.git"
        );
    }

    #[test]
    fn without_user_strips_token() {
        assert_eq!(
            without_user("https://ghp_abc@github.com/a/b"),
            "https://github.com/a/b"
        );
        assert_eq!(without_user("npx"), "npx");
    }

    #[test]
    fn plugins_not_here_skips_local_and_dupes() {
        let entries = vec![
            PluginEntry::new("a@1"),
            PluginEntry::new("a@2"),
            PluginEntry::new("/Users/me/local"),
            PluginEntry::new(""),
        ];
        let out = plugins_not_here(&entries, &["a".to_string()]);
        assert_eq!(out.len(), 0);
    }

    #[test]
    fn plugins_not_here_lists_new() {
        let entries = vec![PluginEntry::new("mcp-server-git")];
        let out = plugins_not_here(&entries, &[]);
        assert_eq!(out.len(), 1);
        assert_eq!(shown_spec(&out[0].spec), "mcp-server-git");
    }

    #[test]
    fn new_plugins_nil_vs_empty() {
        let none: Option<Vec<PluginEntry>> = None;
        assert_eq!(new_plugins(none.as_deref(), &[]), None);
        let empty: Option<Vec<PluginEntry>> = Some(vec![]);
        assert_eq!(new_plugins(empty.as_deref(), &[]), Some(vec![]));
    }

    #[test]
    fn plugins_not_in_file_skips_here_local() {
        let left = vec!["my-plugin".to_string(), "other".to_string()];
        let out = plugins_not_in_file(&left, &["my-plugin".to_string()]);
        assert_eq!(out, vec!["other"]);
    }
}
