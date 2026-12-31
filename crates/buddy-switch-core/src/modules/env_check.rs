//! 系统环境变量冲突检测（只读告警）—— 移植自 cc-switch `services/env_checker.rs`。
//!
//! 用户在系统里残留的 `ANTHROPIC_BASE_URL` / `OPENAI_API_KEY` 等变量会盖过本工具
//! 写入客户端的配置，表现为「切换了账号却还打到旧地址 / 旧 key」。本模块**只读扫描**
//! 并报告冲突，**不修改、不删除**任何系统环境变量（红线：自动清理系统 env 不做）。
//!
//! ## 扫描范围
//!
//! - Windows：注册表 `HKCU\Environment` 与
//!   `HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment`；
//! - Unix：`~/.bashrc` / `~/.bash_profile` / `~/.zshrc` / `~/.zprofile` / `~/.profile`
//!   以及 `/etc/profile` / `/etc/bashrc` 里的 `export VAR=...` / `VAR=...` 行。
//!
//! 刻意**不扫当前进程环境**：那通常是从启动它的父进程（IDE / 终端 / 客户端）继承来的，
//! 在应用内既不能改也不代表用户系统配置。
//!
//! ## 脱敏
//!
//! 输出只含变量名与来源位置，**不返回值**——值与凭据同义，体检报告可能被贴进 issue。

use serde::{Deserialize, Serialize};

/// 一条环境变量冲突（只含名字与来源，不含值）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvConflict {
    /// 变量名（如 `ANTHROPIC_BASE_URL`）。
    pub var_name: String,
    /// `"system"`（注册表 / 系统级文件）或 `"file"`（用户 shell 配置）。
    pub source_type: String,
    /// 来源位置：注册表键路径，或 `文件:行号`。
    pub source_path: String,
}

/// 变量名匹配规则：精确或前缀（大小写不敏感）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvKeyword {
    Exact(&'static str),
    Prefix(&'static str),
}

/// 各 Agent 会读的环境变量关键字（与 cc-switch 同口径）。
pub fn keywords_for_app(app: &str) -> Vec<EnvKeyword> {
    match app.to_lowercase().as_str() {
        "claude" => vec![EnvKeyword::Prefix("ANTHROPIC")],
        "codex" => vec![EnvKeyword::Prefix("OPENAI")],
        "gemini" => vec![
            EnvKeyword::Prefix("GEMINI"),
            EnvKeyword::Prefix("GOOGLE_GEMINI"),
        ],
        "grokbuild" | "grok" => vec![
            EnvKeyword::Exact("XAI_API_KEY"),
            EnvKeyword::Exact("GROK_DEFAULT_MODEL"),
        ],
        _ => vec![],
    }
}

/// 受检的 Agent 列表（顺序即展示顺序）。
pub const CHECKED_APPS: &[&str] = &["claude", "codex", "gemini", "grokbuild"];

/// 变量名是否命中任一关键字（大小写不敏感）。
pub fn matches_env_keyword(name: &str, keywords: &[EnvKeyword]) -> bool {
    let upper = name.to_uppercase();
    keywords.iter().any(|keyword| match keyword {
        EnvKeyword::Exact(exact) => upper == *exact,
        EnvKeyword::Prefix(prefix) => upper.starts_with(prefix),
    })
}

/// 解析 `reg query` 的一行输出：`    NAME    REG_SZ    VALUE` → 变量名。
///
/// 只取名字，值直接丢弃（不进入任何输出）。
fn parse_reg_line(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with("HKEY_") {
        return None;
    }
    let mut parts = trimmed.split_whitespace();
    let name = parts.next()?;
    let kind = parts.next()?;
    if !kind.starts_with("REG_") {
        return None;
    }
    Some(name.to_string())
}

/// 解析 shell 配置里的一行赋值：返回 `(变量名, 是否 export)`。
#[cfg_attr(windows, allow(dead_code))]
fn parse_shell_assignment(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.starts_with('#') {
        return None;
    }
    let export_line = trimmed.strip_prefix("export ").unwrap_or(trimmed);
    let (name, _value) = export_line.split_once('=')?;
    let name = name.trim();
    if name.is_empty() || name.contains(char::is_whitespace) {
        return None;
    }
    Some(name.to_string())
}

/// 扫描当前系统里与内置 Agent 相关的环境变量冲突（只读、不含值）。
pub fn scan_all() -> Vec<EnvConflict> {
    let mut conflicts = Vec::new();
    for app in CHECKED_APPS {
        conflicts.extend(scan_app(app));
    }
    conflicts.sort_by(|a, b| {
        a.var_name
            .cmp(&b.var_name)
            .then_with(|| a.source_path.cmp(&b.source_path))
    });
    conflicts.dedup();
    conflicts
}

/// 扫描某个 Agent 相关的环境变量冲突。
pub fn scan_app(app: &str) -> Vec<EnvConflict> {
    let keywords = keywords_for_app(app);
    if keywords.is_empty() {
        return Vec::new();
    }
    system_env(&keywords)
}

#[cfg(windows)]
fn system_env(keywords: &[EnvKeyword]) -> Vec<EnvConflict> {
    const KEYS: [&str; 2] = [
        "HKCU\\Environment",
        "HKLM\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment",
    ];
    let mut conflicts = Vec::new();
    for key in KEYS {
        let output = std::process::Command::new("reg")
            .args(["query", key])
            .output();
        let Ok(output) = output else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines() {
            let Some(name) = parse_reg_line(line) else {
                continue;
            };
            if matches_env_keyword(&name, keywords) {
                conflicts.push(EnvConflict {
                    var_name: name,
                    source_type: "system".to_string(),
                    source_path: key.to_string(),
                });
            }
        }
    }
    conflicts
}

#[cfg(not(windows))]
fn system_env(keywords: &[EnvKeyword]) -> Vec<EnvConflict> {
    let home = crate::modules::config::home_dir();
    let mut files: Vec<(bool, std::path::PathBuf)> = [
        ".bashrc",
        ".bash_profile",
        ".zshrc",
        ".zprofile",
        ".profile",
    ]
    .iter()
    .map(|name| (false, home.join(name)))
    .collect();
    files.push((true, std::path::PathBuf::from("/etc/profile")));
    files.push((true, std::path::PathBuf::from("/etc/bashrc")));

    let mut conflicts = Vec::new();
    for (system, path) in files {
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        for (index, line) in content.lines().enumerate() {
            let Some(name) = parse_shell_assignment(line) else {
                continue;
            };
            if matches_env_keyword(&name, keywords) {
                conflicts.push(EnvConflict {
                    var_name: name,
                    source_type: if system { "system" } else { "file" }.to_string(),
                    source_path: format!("{}:{}", path.display(), index + 1),
                });
            }
        }
    }
    conflicts
}

/// 是否存在会覆盖本工具配置的冲突（布尔摘要，供其它检查复用）。
pub fn has_conflicts() -> bool {
    !scan_all().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_match_cc_switch_truth_table() {
        assert_eq!(keywords_for_app("claude"), vec![EnvKeyword::Prefix("ANTHROPIC")]);
        assert_eq!(keywords_for_app("codex"), vec![EnvKeyword::Prefix("OPENAI")]);
        assert_eq!(
            keywords_for_app("gemini"),
            vec![EnvKeyword::Prefix("GEMINI"), EnvKeyword::Prefix("GOOGLE_GEMINI")]
        );
        assert_eq!(keywords_for_app("grokbuild"), keywords_for_app("grok"));
        assert!(keywords_for_app("unknown").is_empty());
    }

    #[test]
    fn broad_keywords_only_match_at_start() {
        let keywords = keywords_for_app("claude");
        assert!(matches_env_keyword("ANTHROPIC_API_KEY", &keywords));
        assert!(matches_env_keyword("anthropic_base_url", &keywords));
        assert!(!matches_env_keyword("MY_ANTHROPIC_API_KEY", &keywords));
        assert!(!matches_env_keyword("NOT_ANTHROPIC", &keywords));
    }

    #[test]
    fn grok_keywords_only_match_credentials_exactly() {
        let keywords = keywords_for_app("grokbuild");
        assert!(matches_env_keyword("XAI_API_KEY", &keywords));
        assert!(matches_env_keyword("xai_api_key", &keywords));
        assert!(matches_env_keyword("GROK_DEFAULT_MODEL", &keywords));
        assert!(!matches_env_keyword("XAI_API_KEY_BACKUP", &keywords));
        assert!(!matches_env_keyword("GROK_BIN_DIR", &keywords));
    }

    #[test]
    fn reg_line_parser_keeps_name_only() {
        assert_eq!(
            parse_reg_line("    ANTHROPIC_BASE_URL    REG_SZ    https://secret.example"),
            Some("ANTHROPIC_BASE_URL".to_string())
        );
        assert_eq!(parse_reg_line("HKEY_CURRENT_USER\\Environment"), None);
        assert_eq!(parse_reg_line(""), None);
        assert_eq!(parse_reg_line("no-kind-here"), None);
    }

    #[test]
    fn shell_assignment_parser_handles_export_comment_and_bad_lines() {
        assert_eq!(
            parse_shell_assignment("export ANTHROPIC_API_KEY=sk-hidden"),
            Some("ANTHROPIC_API_KEY".to_string())
        );
        assert_eq!(
            parse_shell_assignment("OPENAI_BASE_URL=https://x"),
            Some("OPENAI_BASE_URL".to_string())
        );
        assert_eq!(parse_shell_assignment("# export OPENAI_API_KEY=1"), None);
        assert_eq!(parse_shell_assignment("not an assignment"), None);
        assert_eq!(parse_shell_assignment("  =value"), None);
    }

    #[test]
    fn conflicts_never_serialize_values() {
        // 结构本身没有 value 字段；序列化结果只含名字与来源。
        let conflict = EnvConflict {
            var_name: "ANTHROPIC_API_KEY".to_string(),
            source_type: "system".to_string(),
            source_path: "HKCU\\Environment".to_string(),
        };
        let text = serde_json::to_string(&conflict).unwrap();
        assert!(!text.contains("sk-"));
        assert!(text.contains("ANTHROPIC_API_KEY"));
    }
}
