//! `[1m]` 1M 上下文能力标记的剥离与识别（对齐上游 `proxy/model_mapper.rs`
//! `strip_one_m_suffix_for_upstream` 与 `live/project/claude.rs` `has_one_m_marker`）。

/// Claude Code / Codex env 中通过 `[1M]` 后缀声明 1M 上下文能力（大小写不敏感匹配）。
pub const ONE_M_MARKER: &str = "[1m]";

/// 发布给客户端的 id 上使用的同一标记（上游 `ONE_M_MARKER_FOR_CLIENT`）。
pub const ONE_M_MARKER_FOR_CLIENT: &str = "[1m]";

/// 判断模型名末尾是否携带 1M 标记（大小写不敏感）。
pub fn has_one_m_marker(model: &str) -> bool {
    model
        .trim_end()
        .to_ascii_lowercase()
        .ends_with(ONE_M_MARKER)
}

/// 剥离模型名末尾的 1M 标记（大小写不敏感），返回去掉标记并 `trim_end` 后的切片。
/// 没有标记时原样返回（不做额外 trim）。
pub fn strip_one_m_suffix(model: &str) -> &str {
    let trimmed = model.trim_end();
    let marker = ONE_M_MARKER.as_bytes();
    let bytes = trimmed.as_bytes();
    if bytes.len() >= marker.len() && bytes[bytes.len() - marker.len()..].eq_ignore_ascii_case(marker) {
        return trimmed[..trimmed.len() - marker.len()].trim_end();
    }
    model
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_one_m_marker_case_insensitively() {
        assert!(has_one_m_marker("kimi-k3[1M]"));
        assert!(has_one_m_marker("kimi-k3[1m]"));
        assert!(has_one_m_marker(" kimi-k3[1m] "));
        assert!(!has_one_m_marker("kimi-k3"));
        assert!(!has_one_m_marker(""));
    }

    #[test]
    fn strips_one_m_suffix_and_keeps_model() {
        assert_eq!(strip_one_m_suffix("kimi-k3[1M]"), "kimi-k3");
        assert_eq!(strip_one_m_suffix("kimi-k3[1m]"), "kimi-k3");
        assert_eq!(strip_one_m_suffix("claude-opus-5-5[1m]"), "claude-opus-5-5");
        assert_eq!(strip_one_m_suffix("plain"), "plain");
    }

    #[test]
    fn strip_then_detect_roundtrip() {
        let raw = "deepseek-v4-flash[1m]";
        assert_eq!(strip_one_m_suffix(raw), "deepseek-v4-flash");
        assert!(has_one_m_marker(raw));
        assert!(!has_one_m_marker(strip_one_m_suffix(raw)));
    }

    #[test]
    fn marker_inside_name_is_not_treated_as_suffix() {
        // 标记必须出现在末尾；中间出现不算。
        assert_eq!(strip_one_m_suffix("a[1m]b"), "a[1m]b");
        assert!(!has_one_m_marker("a[1m]b"));
    }
}
