//! 聚合成员模型 id 的前缀编码 / 解码内核。
//!
//! 忠实移植上游 `src-tauri/src/mode/stack.rs` 的编码规则：
//!
//! | 客户端 | 发布 id 形态 | 分隔符 |
//! | --- | --- | --- |
//! | Claude Code | `ccs-claude-<key>--<model>[1m]` | `--` |
//! | Codex | `ccs-<key>/<model>` | `/` |
//! | Antigravity | `ccs-<key>--<model>` | `--` |
//! | Claude Desktop | `claude-fable-ccs-<6 位数字>` | （FNV-1a 散列反查码） |
//!
//! 上游 `AppType` 的其余变体（GrokBuild 等）在本内核里归为 `AppType::Other`。

use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::one_m::{has_one_m_marker, strip_one_m_suffix};

/// Claude Code 的 Stack 模型 id 前缀。
const CLAUDE_PREFIX: &str = "ccs-claude-";
const CLAUDE_SEPARATOR: &str = "--";
/// Codex 的 Stack 模型 id 前缀。
const CODEX_PREFIX: &str = "ccs-";
const CODEX_SEPARATOR: char = '/';
/// Claude Desktop 的 Stack 模型 id 前缀。
const DESKTOP_PREFIX: &str = "claude-fable-ccs-";
/// Antigravity 的 Stack 模型 id 前缀。
const AGY_PREFIX: &str = "ccs-";
const AGY_SEPARATOR: &str = "--";
/// Desktop 反查码位数（末尾 8 位数字会被当成日期剥掉，故为 6 位）。
const DESKTOP_CODE_DIGITS: usize = 6;

/// key 的最大长度（只是为了模型 id 不至于太长）。
const KEY_MAX_LEN: usize = 24;

/// 客户端类型（对应上游 `AppType`，本内核只暴露聚合目录需要的变体）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AppType {
    Claude,
    Codex,
    Agy,
    ClaudeDesktop,
    Other,
}

impl AppType {
    /// 从配置里的小写标识解析（预览入口 / JSON 反序列化用）。
    pub fn from_slug(value: &str) -> Self {
        match value {
            "claude" | "claude_code" => AppType::Claude,
            "codex" => AppType::Codex,
            "agy" | "antigravity" => AppType::Agy,
            "claude_desktop" | "desktop" => AppType::ClaudeDesktop,
            _ => AppType::Other,
        }
    }

    /// 归一化为 slug（预览输出用）。
    pub fn as_slug(self) -> &'static str {
        match self {
            AppType::Claude => "claude",
            AppType::Codex => "codex",
            AppType::Agy => "agy",
            AppType::ClaudeDesktop => "claude_desktop",
            AppType::Other => "other",
        }
    }
}

/// 小写 ASCII slug：只保留 `[a-z0-9-]`，其余字符换成 `-`，连续 `-` 合并，首尾 `-` 去掉。
/// 结果里不会有 `--`（Claude/Agy 分隔符）和 `/`（Codex 分隔符）。对齐上游 `stack.rs::slug`。
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= KEY_MAX_LEN {
            break;
        }
    }
    out.trim_end_matches('-').to_string()
}

/// Claude Desktop Stack 模型 id 里的数字：key 和上游模型名的 FNV-1a 散列取 6 位。
/// 不用标准库散列：它不保证跨版本稳定，客户端会一直带着选中过的 id。
/// 对齐上游 `stack.rs::desktop_code`。
pub fn desktop_code(key: &str, model: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key.bytes().chain([0u8]).chain(model.bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!(
        "{:0width$}",
        hash % 10u64.pow(DESKTOP_CODE_DIGITS as u32),
        width = DESKTOP_CODE_DIGITS
    )
}

/// 编码聚合成员模型 id（对齐上游 `stack.rs::encode`）。
pub fn encode(app: AppType, key: &str, model: &str, one_m: bool) -> String {
    match app {
        AppType::Codex => format!("{CODEX_PREFIX}{key}{CODEX_SEPARATOR}{model}"),
        AppType::ClaudeDesktop => {
            format!("{DESKTOP_PREFIX}{}", desktop_code(key, model))
        }
        AppType::Agy => format!("{AGY_PREFIX}{key}{AGY_SEPARATOR}{model}"),
        AppType::Claude => {
            let marker = if one_m { super::one_m::ONE_M_MARKER_FOR_CLIENT } else { "" };
            format!("{CLAUDE_PREFIX}{key}{CLAUDE_SEPARATOR}{model}{marker}")
        }
        AppType::Other => model.to_string(),
    }
}

/// 解码结果（对齐上游 `stack.rs::Decoded`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decoded<'a> {
    /// 不带保留前缀：普通模型名，照旧走代理路由。
    Plain,
    /// 带保留前缀，但切不出 key 和模型。
    Malformed,
    /// 带保留前缀。`model` 可以含 `/` 和 `--`（key 里没有这两种分隔符，在第一个处切开）。
    Stack {
        key: &'a str,
        model: &'a str,
        one_m: bool,
    },
    /// Claude Desktop 的 Stack id：只有数字，key 和模型要按名单反查。
    Code(&'a str),
}

/// 按客户端格式解码模型 id（对齐上游 `stack.rs::decode`）。
pub fn decode(app: AppType, id: &str) -> Decoded<'_> {
    let (rest, separator, one_m) = match app {
        AppType::Claude => {
            let Some(rest) = id.strip_prefix(CLAUDE_PREFIX) else {
                return Decoded::Plain;
            };
            let stripped = strip_one_m_suffix(rest);
            (stripped, CLAUDE_SEPARATOR, stripped.len() != rest.len())
        }
        AppType::Codex => {
            let Some(rest) = id.strip_prefix(CODEX_PREFIX) else {
                return Decoded::Plain;
            };
            if !rest.contains(CODEX_SEPARATOR) {
                return Decoded::Plain;
            }
            (rest, "/", false)
        }
        AppType::Agy => {
            let Some(rest) = id.strip_prefix(AGY_PREFIX) else {
                return Decoded::Plain;
            };
            if !rest.contains(AGY_SEPARATOR) {
                return Decoded::Plain;
            }
            (rest, AGY_SEPARATOR, false)
        }
        AppType::ClaudeDesktop => {
            let Some(rest) = id.strip_prefix(DESKTOP_PREFIX) else {
                return Decoded::Plain;
            };
            // 1M 条目 Desktop 发请求时用 `<id>[1m]`（prefer1m 自动补）。
            let code = strip_one_m_suffix(rest);
            return if code.len() == DESKTOP_CODE_DIGITS && code.bytes().all(|b| b.is_ascii_digit()) {
                Decoded::Code(code)
            } else {
                Decoded::Malformed
            };
        }
        AppType::Other => return Decoded::Plain,
    };
    match rest.split_once(separator) {
        Some((key, model)) if !key.is_empty() && !model.is_empty() => Decoded::Stack {
            key,
            model,
            one_m,
        },
        _ => Decoded::Malformed,
    }
}

/// 判断 id 是否带任一保留 `ccs-` 前缀（不区分客户端）。
pub fn is_reserved_ccs_id(id: &str) -> bool {
    id.starts_with(CODEX_PREFIX) || id.starts_with(CLAUDE_PREFIX)
}

/// 便捷双向包装：成员模型 id 编码。
pub fn encode_member_model_id(key: &str, model: &str, one_m: bool, app: AppType) -> String {
    encode(app, key, model, one_m)
}

/// 便捷双向包装：成员模型 id 解码。
pub fn decode_member_model_id(id: &str, app: AppType) -> Decoded<'_> {
    decode(app, id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_normalizes_chinese_and_symbols() {
        assert_eq!(slug("Kimi For Coding"), "kimi-for-coding");
        assert_eq!(slug("GLM 5.2V"), "glm-5-2v");
        assert_eq!(slug("deepseek/k3-ccs"), "deepseek-k3-ccs");
        assert_eq!(slug("  中文模型 "), "");
        assert!(slug(&"x".repeat(40)).len() <= KEY_MAX_LEN);
    }

    #[test]
    fn slug_merges_dashes_and_trims_edges() {
        assert_eq!(slug("a---b"), "a-b");
        assert_eq!(slug("-a-b-"), "a-b");
        assert_eq!(slug("  "), "");
    }

    #[test]
    fn codex_encode_decode_is_reversible() {
        let id = encode(AppType::Codex, "kimi", "kimi-k3", false);
        assert_eq!(id, "ccs-kimi/kimi-k3");
        match decode(AppType::Codex, &id) {
            Decoded::Stack { key, model, one_m } => {
                assert_eq!(key, "kimi");
                assert_eq!(model, "kimi-k3");
                assert!(!one_m);
            }
            other => panic!("expected Stack, got {other:?}"),
        }
    }

    #[test]
    fn codex_model_may_contain_slash() {
        let id = encode(AppType::Codex, "deepseek", "deepseek/deepseek-v4-pro", false);
        assert_eq!(id, "ccs-deepseek/deepseek/deepseek-v4-pro");
        match decode(AppType::Codex, &id) {
            Decoded::Stack { key, model, .. } => {
                assert_eq!(key, "deepseek");
                assert_eq!(model, "deepseek/deepseek-v4-pro");
            }
            other => panic!("expected Stack, got {other:?}"),
        }
    }

    #[test]
    fn claude_encode_carries_one_m_marker() {
        let id = encode(AppType::Claude, "z", "glm-5.2", true);
        assert_eq!(id, "ccs-claude-z--glm-5.2[1m]");
        match decode(AppType::Claude, &id) {
            Decoded::Stack { key, model, one_m } => {
                assert_eq!(key, "z");
                assert_eq!(model, "glm-5.2");
                assert!(one_m);
            }
            other => panic!("expected Stack, got {other:?}"),
        }
    }

    #[test]
    fn claude_decode_without_marker_is_plain_one_m() {
        let id = "ccs-claude-alt--new-sonnet";
        match decode(AppType::Claude, id) {
            Decoded::Stack { key, model, one_m } => {
                assert_eq!(key, "alt");
                assert_eq!(model, "new-sonnet");
                assert!(!one_m);
            }
            other => panic!("expected Stack, got {other:?}"),
        }
    }

    #[test]
    fn agy_encode_uses_double_dash() {
        let id = encode(AppType::Agy, "k", "m", false);
        assert_eq!(id, "ccs-k--m");
        match decode(AppType::Agy, &id) {
            Decoded::Stack { key, model, .. } => {
                assert_eq!(key, "k");
                assert_eq!(model, "m");
            }
            other => panic!("expected Stack, got {other:?}"),
        }
    }

    #[test]
    fn desktop_code_is_six_digit_zero_padded() {
        let code = desktop_code("kimi", "kimi-k3");
        assert_eq!(code.len(), DESKTOP_CODE_DIGITS);
        assert!(code.bytes().all(|b| b.is_ascii_digit()));
        // 同样输入稳定复现。
        assert_eq!(code, desktop_code("kimi", "kimi-k3"));
    }

    #[test]
    fn desktop_encode_decodes_to_code() {
        let id = encode(AppType::ClaudeDesktop, "kimi", "kimi-k3", false);
        assert!(id.starts_with(DESKTOP_PREFIX));
        match decode(AppType::ClaudeDesktop, &id) {
            Decoded::Code(code) => assert_eq!(code.len(), DESKTOP_CODE_DIGITS),
            other => panic!("expected Code, got {other:?}"),
        }
    }

    #[test]
    fn plain_ids_decode_as_plain() {
        assert_eq!(decode(AppType::Codex, "gpt-5.5"), Decoded::Plain);
        assert_eq!(decode(AppType::Claude, "claude-sonnet-5"), Decoded::Plain);
        assert_eq!(decode(AppType::ClaudeDesktop, "claude-fable-5"), Decoded::Plain);
    }

    #[test]
    fn codex_without_separator_is_plain() {
        // 对齐上游：`ccs-` 开头但不含 `/` 时判 Plain。
        assert_eq!(decode(AppType::Codex, "ccs-without-separator"), Decoded::Plain);
    }

    #[test]
    fn malformed_when_key_or_model_empty() {
        assert!(matches!(decode(AppType::Codex, "ccs-/m"), Decoded::Malformed));
        assert!(matches!(decode(AppType::Codex, "ccs-k/"), Decoded::Malformed));
        assert!(matches!(decode(AppType::Claude, "ccs-claude---m"), Decoded::Malformed));
    }

    #[test]
    fn desktop_malformed_when_non_digit_code() {
        assert!(matches!(
            decode(AppType::ClaudeDesktop, "claude-fable-ccs-abcdef"),
            Decoded::Malformed
        ));
        assert!(matches!(
            decode(AppType::ClaudeDesktop, "claude-fable-ccs-123"),
            Decoded::Malformed
        ));
    }

    #[test]
    fn reserved_prefix_detection() {
        assert!(is_reserved_ccs_id("ccs-kimi/k3"));
        assert!(is_reserved_ccs_id("ccs-claude-z--m"));
        assert!(!is_reserved_ccs_id("claude-fable-5"));
        assert!(!is_reserved_ccs_id("kimi-k3"));
    }

    #[test]
    fn app_type_slug_roundtrip() {
        assert_eq!(AppType::from_slug("codex").as_slug(), "codex");
        assert_eq!(AppType::from_slug("desktop").as_slug(), "claude_desktop");
        assert_eq!(AppType::from_slug("nope"), AppType::Other);
    }

    #[test]
    fn chinese_model_id_survives_codex_encode_decode() {
        let id = encode(AppType::Codex, "provider-a", "模型-甲", false);
        match decode(AppType::Codex, &id) {
            Decoded::Stack { key, model, .. } => {
                assert_eq!(key, "provider-a");
                assert_eq!(model, "模型-甲");
            }
            other => panic!("expected Stack, got {other:?}"),
        }
    }

    #[test]
    fn has_one_m_marker_used_in_decode() {
        assert!(has_one_m_marker("x[1M]"));
        assert!(!has_one_m_marker("x"));
    }
}
