//! `pull.sh` 脚本模板内嵌、渲染与 base URL 校验（对应上游 `skills_pull.go` 62–92 行）。
//!
//! 模板逐字复制自上游固定 SHA `1161d7fa77716470b9113980abd2404f0cfa0b2b` 的
//! `internal/gateway/skills_pull.sh`（见本模块 `templates/skills_pull.sh`），
//! 渲染仅做 `@BASE@` 精确替换，与上游 `strings.ReplaceAll(..., "@BASE@", base)` 一致。

/// 上游 `skills_pull.sh` 原文（`//go:embed skills_pull.sh` 的字节）。
pub const PULL_SCRIPT: &str = include_str!("templates/skills_pull.sh");

/// 上游 `skillsBaseOK` 正则：`^https?://[A-Za-z0-9.\-_~:\[\]%/@]+$`。
///
/// 只允许 URL 字面量字符，杜绝单引号、换行、反引号、反斜杠等会终结 shell 单引号字面量的字符。
pub fn skills_base_ok(base: &str) -> bool {
    let rest = match base.strip_prefix("http://").or_else(|| base.strip_prefix("https://")) {
        Some(r) => r,
        None => return false,
    };
    !rest.is_empty()
        && rest.chars().all(|c| {
            matches!(
                c,
                'A'..='Z' | 'a'..='z' | '0'..='9' | '.' | '_' | '-' | '~' | ':' | '[' | ']' | '%' | '/' | '@'
            )
        })
}

/// 渲染脚本；base 不合法时返回上游同款 400 错误文案（`this magpie's address can't go in a script: ...`）。
pub fn render_pull_script(base: &str) -> Result<String, String> {
    if !skills_base_ok(base) {
        return Err(format!("this magpie's address can't go in a script: {base}"));
    }
    Ok(PULL_SCRIPT.replace("@BASE@", base))
}

/// 不做校验的原始替换（测试 / 预览用，调用方自行保证 base 合法）。
pub fn render_pull_script_raw(base: &str) -> String {
    PULL_SCRIPT.replace("@BASE@", base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_ok_positive() {
        assert!(skills_base_ok("http://127.0.0.1:8080"));
        assert!(skills_base_ok("https://magpie.example.com"));
        assert!(skills_base_ok("http://nas.local:3425"));
        assert!(skills_base_ok("https://example.com/a/b"));
    }

    #[test]
    fn base_ok_negative() {
        assert!(!skills_base_ok(""));
        assert!(!skills_base_ok("ftp://example.com"));
        assert!(!skills_base_ok("http://host'$(id)"));
        assert!(!skills_base_ok("http://host\n"));
        assert!(!skills_base_ok("http://host`whoami`"));
        assert!(!skills_base_ok("http://host\\x"));
        assert!(!skills_base_ok("http://host\"x"));
        assert!(!skills_base_ok("http://host;x"));
    }

    #[test]
    fn render_replaces_placeholder_and_keeps_key_via_stdin() {
        let script = render_pull_script("http://127.0.0.1:8080").unwrap();
        assert!(!script.contains("@BASE@"));
        assert!(script.contains("base='http://127.0.0.1:8080'"));
        // Key 经 `curl -K -` 从 stdin 配置传入，不出现在 argv；转义规则保留
        assert!(script.contains("-K -"));
        assert!(script.contains("s/[\\\\\"]/\\\\&/g"));
    }

    #[test]
    fn render_rejects_bad_base() {
        let err = render_pull_script("http://evil'$(id)").unwrap_err();
        assert!(err.contains("can't go in a script"));
    }

    #[test]
    fn template_keeps_protection_braces() {
        // 五大保护分支文案必须逐字保留
        for marker in [
            "a link, not magpie's",
            "yours, not pulled from magpie",
            "pulled from ",
            "changed here since it was pulled",
            "gone from magpie's Library, but changed here",
            "gone from magpie's Library",
        ] {
            assert!(PULL_SCRIPT.contains(marker), "missing: {marker}");
        }
    }
}
