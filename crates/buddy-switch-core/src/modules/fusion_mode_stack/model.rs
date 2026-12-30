//! 可移植的供应商模型与通用工具（忠实移植上游 `src-tauri/src/provider.rs`、
//! `src-tauri/src/live/project/claude.rs`、`src-tauri/src/proxy/model_mapper.rs`、
//! `src-tauri/src/live/engine.rs` 中的对应语义）。
//!
//! 本模块不依赖上游 crate：`Provider` 是上游 `crate::provider::Provider` 的最小可移植投影，
//! 只保留 Stack 叠加与模式状态内核用到的字段。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// 1M 上下文标记（客户端写法，小写）。对应上游 `ONE_M_MARKER_FOR_CLIENT` /
/// `ONE_M_CONTEXT_MARKER`（`[1m]`）。
pub const ONE_M_MARKER: &str = "[1m]";

/// Claude Code 在没有 `CLAUDE_CODE_MAX_CONTEXT_TOKENS` 时按这个窗口算。
/// 对应上游 `stack.rs::CLAUDE_DEFAULT_WINDOW`。
pub const CLAUDE_DEFAULT_WINDOW: u64 = 200_000;

/// 应用类型。只保留 Stack 叠加与模式切换内核需要的判别项；序列化字符串与上游
/// `AppType::as_str` 对齐。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AppType {
    Claude,
    ClaudeDesktop,
    Codex,
    Gemini,
    GrokBuild,
    Agy,
}

impl AppType {
    /// 上游 `AppType::as_str` 对应的应用 ID。
    pub fn as_str(self) -> &'static str {
        match self {
            AppType::Claude => "claude",
            AppType::ClaudeDesktop => "claude-desktop",
            AppType::Codex => "codex",
            AppType::Gemini => "gemini",
            AppType::GrokBuild => "grokbuild",
            AppType::Agy => "agy",
        }
    }

    /// 按应用 ID 解析；未知值返回 `None`。
    pub fn from_str(id: &str) -> Option<Self> {
        Some(match id {
            "claude" => AppType::Claude,
            "claude-desktop" => AppType::ClaudeDesktop,
            "codex" => AppType::Codex,
            "gemini" => AppType::Gemini,
            "grokbuild" => AppType::GrokBuild,
            "agy" => AppType::Agy,
            _ => return None,
        })
    }
}

/// 十六进制小写 SHA-256。对应上游 `live::engine::sha256_hex`。
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// 文件内容的 hash；文件不存在是 `None`。对应上游 `live::engine::digest`。
pub fn digest(bytes: Option<&[u8]>) -> Option<String> {
    bytes.map(sha256_hex)
}

/// 行里 env 取一个去空白的字符串；空串按没有。对应上游 `env_string`。
pub fn env_string<'a>(env: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    env.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

/// 模型名末尾是否带 1M 标记（大小写不敏感）。对应上游 `has_one_m_marker`。
pub fn has_one_m_marker(model: &str) -> bool {
    model
        .trim_end()
        .to_ascii_lowercase()
        .ends_with(ONE_M_MARKER)
}

/// 剥掉模型名末尾的 1M 标记（大小写不敏感）。对应上游
/// `strip_one_m_suffix_for_upstream`。
pub fn strip_one_m_suffix_for_upstream(model: &str) -> &str {
    let trimmed = model.trim_end();
    let marker = ONE_M_MARKER.as_bytes();
    let bytes = trimmed.as_bytes();
    if bytes.len() >= marker.len()
        && bytes[bytes.len() - marker.len()..].eq_ignore_ascii_case(marker)
    {
        return trimmed[..trimmed.len() - marker.len()].trim_end();
    }
    model
}

/// Stack 模型列表（`meta.stackModels`）里的一条。对应上游 `ClaudeStackModel`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StackModelEntry {
    /// 发往上游的模型名。
    pub model: String,
    /// 选择器里的显示名，没有时用模型名。
    #[serde(default, rename = "displayName", skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// 上游是 1M 窗口。
    #[serde(default, rename = "oneM")]
    pub one_m: bool,
}

/// Claude Desktop 映射表里的一条路由。对应上游 `ClaudeDesktopModelRoute`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesktopModelRoute {
    /// 真实上游模型名。
    pub model: String,
    /// 菜单显示名（`labelOverride`）。
    #[serde(default, rename = "labelOverride", skip_serializing_if = "Option::is_none")]
    pub label_override: Option<String>,
    /// 1M 上下文能力标记。
    #[serde(default, rename = "supports1m", skip_serializing_if = "Option::is_none")]
    pub supports_1m: Option<bool>,
}

/// 供应商元数据里本模块用到的部分。对应上游 `ProviderMeta` 的子集。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProviderMeta {
    /// 自定义 Stack 模型列表；`None` 表示没配，跟随 env 模型映射。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack_models: Option<Vec<StackModelEntry>>,
    /// Claude Desktop 映射表。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub desktop_routes: Vec<DesktopModelRoute>,
}

/// 一行供应商配置。对应上游 `crate::provider::Provider` 的最小可移植投影。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Provider {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// 整行配置（含 `env`、`config`、`modelCatalog`、`gateway` 等）。
    #[serde(rename = "settingsConfig")]
    pub settings_config: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<ProviderMeta>,
}

impl Provider {
    pub fn new(id: impl Into<String>, name: impl Into<String>, settings_config: Value) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            icon: None,
            category: None,
            settings_config,
            meta: None,
        }
    }

    /// 行里的 `env` 对象。对应上游 `claude_env`。
    pub fn env(&self) -> Option<&Map<String, Value>> {
        self.settings_config
            .get("env")
            .and_then(Value::as_object)
    }
}

/// key 的最大长度：只是为了模型 id 不至于太长。对应上游 `KEY_MAX_LEN`。
pub(crate) const KEY_MAX_LEN: usize = 24;

/// 小写 ASCII，只保留 `[a-z0-9-]`，其余字符换成 `-`，连续的 `-` 合并，首尾的 `-` 去掉。
/// 结果里不会有 `--`（Claude id 的分隔符）和 `/`（Codex id 的分隔符）。
/// 对应上游 `slug`。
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

/// 判断图标是否为自定义（base64 data URL）。对应上游 `icon::is_custom_icon` 的判定。
pub fn is_custom_icon(icon: &str) -> bool {
    icon.starts_with("data:") || icon.contains("base64")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn marker_detection_and_strip_match_upstream() {
        assert!(has_one_m_marker("glm-5.2[1M]"));
        assert!(has_one_m_marker("glm-5.2[1m]"));
        assert!(!has_one_m_marker("glm-5.2"));
        assert_eq!(strip_one_m_suffix_for_upstream("glm-5.2[1M]"), "glm-5.2");
        assert_eq!(strip_one_m_suffix_for_upstream("glm-5.2[1m]"), "glm-5.2");
        assert_eq!(strip_one_m_suffix_for_upstream("glm-5.2"), "glm-5.2");
        assert_eq!(strip_one_m_suffix_for_upstream("x[1M]  "), "x");
    }

    #[test]
    fn slug_strips_separators_and_stays_short() {
        for text in ["a--b", "a/b", "--edge--", "UPPER__lower", &"x".repeat(80)] {
            let key = slug(text);
            assert!(!key.contains("--") && !key.contains('/'), "{text} → {key}");
            assert!(!key.starts_with('-') && !key.ends_with('-'), "{text} → {key}");
            assert!(key.len() <= KEY_MAX_LEN, "{text} → {key}");
        }
        assert_eq!(slug("UPPER__lower"), "upper-lower");
    }

    #[test]
    fn env_string_trims_and_drops_empty() {
        let env = json!({"A": "  x ", "B": "  "})
            .as_object()
            .cloned()
            .unwrap();
        assert_eq!(env_string(&env, "A"), Some("x"));
        assert_eq!(env_string(&env, "B"), None);
        assert_eq!(env_string(&env, "C"), None);
    }

    #[test]
    fn app_type_roundtrips_through_str() {
        for app in [
            AppType::Claude,
            AppType::ClaudeDesktop,
            AppType::Codex,
            AppType::Gemini,
            AppType::GrokBuild,
            AppType::Agy,
        ] {
            assert_eq!(AppType::from_str(app.as_str()), Some(app));
        }
        assert_eq!(AppType::from_str("nope"), None);
    }

    #[test]
    fn sha256_hex_matches_known_vector() {
        // sha256("") = e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(digest(None), None);
        assert_eq!(digest(Some(b"")), Some(sha256_hex(b"")));
    }
}
