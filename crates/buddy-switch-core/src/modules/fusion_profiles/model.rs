//! FP-14 数据模型：工作区 Profile、情景组合、校验与规范化工具。
//!
//! ## 上游锚点
//!
//! - cc-switch `src-tauri/src/services/profile.rs:33-87` [`ProfileScope`] 分组；
//!   `:130-141` [`ProfilePayload`]（provider / mcp / skills / prompts 槽位）；
//!   `:93` `NO_ACTIVE_PROMPT` 空槽语义（空串=停用，`None`=未拍过不动）。
//! - cc-switch `src-tauri/src/commands/profile.rs:131` `PROFILE_LOCK` 写串行化。
//! - Magpie `internal/profile/profile.go:22-34` [`Profile`]（Fields / Library / Models）；
//!   `:148-151` Field 空值回到默认；`internal/agent/agent.go:151-218` Field 模型
//!   （`Follows` 跟随键、`Own` 用户自有字段不被覆写）。
//!
//! 本层只承载纯数据与词法校验；合并 / 快照 / 切换分别在 [`super::overlay`]、
//! [`super::snapshot`]、[`super::engine`]。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::error::ProfileError;

/// Profile id 最大长度（cc-switch 用 UUID，上限放宽到 64）。
pub const PROFILE_ID_MAX_LEN: usize = 64;
/// Profile 名称最大长度。
pub const PROFILE_NAME_MAX_LEN: usize = 128;
/// `extends` 继承链最大深度（spec 硬性上限 ≤16）。
pub const MAX_EXTENDS_DEPTH: usize = 16;

/// 覆写合并模式（spec overlay 子项）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeMode {
    /// RFC 7396 JSON Merge Patch：对象递归合并；`null` 删键；数组整体替换。
    RecursivePatch,
    /// 严格覆写：提供的值整体覆盖基底（对象/数组均替换，不做递归补全）。
    StrictOverride,
}

/// 数组合并策略。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArrayStrategy {
    /// 数组整体替换。
    Replace,
    /// 按主键合并对象数组：基底中未出现于补丁的条目保留；补丁条目按主键更新/追加。
    MergeByKey { key: String },
}

impl Default for ArrayStrategy {
    fn default() -> Self {
        ArrayStrategy::Replace
    }
}

/// Profile 绑定引用（provider / model / mcp / skill / prompt 白名单 id）。
///
/// 对齐 cc-switch `ProfilePayload` 的四类槽位；本层只记录引用，不解析实体。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileRefs {
    pub providers: Vec<String>,
    pub models: Vec<String>,
    pub mcp_servers: Vec<String>,
    pub skills: Vec<String>,
    pub prompts: Vec<String>,
}

/// 工作区 Profile：项目覆写 + 快照 + 情景三合一中的单条 Profile 实体。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceProfile {
    /// 稳定 id（见 [`validate_id`]）。
    pub id: String,
    /// 展示名称（见 [`validate_name`]）。
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// 项目 / 工作区作用域绑定：规范化后的项目路径；`None` 表示全局 Profile。
    #[serde(default)]
    pub workspace: Option<String>,
    /// 配置 patch JSON（对象；按 [`MergeMode`] 解释）。
    pub patch: Value,
    #[serde(default)]
    pub refs: ProfileRefs,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// 继承父 Profile id（`extends`）；环检测见 [`super::overlay`]。
    #[serde(default)]
    pub extends: Option<String>,
    /// 乐观锁 revision。
    pub revision: u64,
    pub created_at_unix_ms: i64,
    pub updated_at_unix_ms: i64,
}

fn default_true() -> bool {
    true
}

/// 情景组合：有序 profile 列表 + 互斥标签 + 参数覆写。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scenario {
    pub id: String,
    pub name: String,
    /// 有序组合的 Profile id 列表（先后即优先级）。
    pub profile_ids: Vec<String>,
    /// 互斥标签：与其它激活 Profile 的标签不得相交。
    #[serde(default)]
    pub mutex_tags: Vec<String>,
    /// 情景参数覆写（透传给 patch 解释层）。
    #[serde(default)]
    pub params: Value,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub revision: u64,
    pub updated_at_unix_ms: i64,
}

/// 快照记录的来源 Profile revision（溯源用，不含明文值）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileRevision {
    pub profile_id: String,
    pub revision: u64,
}

/// JSON 值分类（审计 diff 只记类型，绝不记明文密钥值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    Null,
    Bool,
    Number,
    String,
    Array,
    Object,
}

impl ValueKind {
    /// 从 JSON 值取分类。
    pub fn from_value(value: &Value) -> Self {
        match value {
            Value::Null => ValueKind::Null,
            Value::Bool(_) => ValueKind::Bool,
            Value::Number(_) => ValueKind::Number,
            Value::String(_) => ValueKind::String,
            Value::Array(_) => ValueKind::Array,
            Value::Object(_) => ValueKind::Object,
        }
    }
}

/// 校验 Profile id：非空、≤64、仅 `[A-Za-z0-9._-]`。
pub fn validate_id(id: &str) -> Result<(), ProfileError> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err(ProfileError::InvalidInput("Profile id 不能为空".to_string()));
    }
    if trimmed.len() > PROFILE_ID_MAX_LEN {
        return Err(ProfileError::InvalidInput(format!(
            "Profile id 长度超过 {PROFILE_ID_MAX_LEN}"
        )));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
    {
        return Err(ProfileError::InvalidInput(format!(
            "Profile id 含非法字符：{trimmed}"
        )));
    }
    Ok(())
}

/// 校验 Profile / 情景名称：去空白后非空、≤128、不含控制字符。
pub fn validate_name(name: &str) -> Result<(), ProfileError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(ProfileError::InvalidInput("Profile 名称不能为空".to_string()));
    }
    if trimmed.len() > PROFILE_NAME_MAX_LEN {
        return Err(ProfileError::InvalidInput(format!(
            "Profile 名称长度超过 {PROFILE_NAME_MAX_LEN}"
        )));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(ProfileError::InvalidInput("Profile 名称含控制字符".to_string()));
    }
    Ok(())
}

/// 项目路径纯词法规范化：`\` → `/`、折叠重复斜杠、消解 `.` 段、拒绝 `..` 逃逸。
///
/// 不访问文件系统（不做 canonicalize）；Windows 盘符段（如 `C:`）原样保留。
pub fn normalize_workspace(raw: &str) -> Result<String, ProfileError> {
    let normalized = raw.replace('\\', "/");
    let mut stack: Vec<String> = Vec::new();
    for seg in normalized.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if stack.pop().is_none() {
                    return Err(ProfileError::InvalidInput(
                        "工作区路径逃逸：超出根目录的 `..` 段".to_string(),
                    ));
                }
            }
            other => stack.push(other.to_string()),
        }
    }
    if stack.is_empty() {
        return Err(ProfileError::InvalidInput("工作区路径为空".to_string()));
    }
    Ok(stack.join("/"))
}

/// 校验 [`WorkspaceProfile`] 自身字段合法。
impl WorkspaceProfile {
    pub fn validate(&self) -> Result<(), ProfileError> {
        validate_id(&self.id)?;
        validate_name(&self.name)?;
        if let Some(ws) = &self.workspace {
            normalize_workspace(ws)?;
        }
        if !self.patch.is_object() {
            return Err(ProfileError::InvalidInput(
                "patch 必须是 JSON 对象".to_string(),
            ));
        }
        if let Some(parent) = &self.extends {
            validate_id(parent)?;
        }
        Ok(())
    }
}

impl Scenario {
    pub fn validate(&self) -> Result<(), ProfileError> {
        validate_id(&self.id)?;
        validate_name(&self.name)?;
        if self.profile_ids.is_empty() {
            return Err(ProfileError::InvalidInput(
                "情景至少组合一个 Profile".to_string(),
            ));
        }
        Ok(())
    }
}

/// 把 JSON 规范化为「对象键递归按字典序」的紧凑 JSON 字符串（内容寻址哈希基准）。
///
/// 不依赖 serde_json 的 Map 排序特性（默认特性下可能是 IndexMap），自顶向下
/// 重排键顺序，保证同一逻辑值在任何 Map 实现下产生同一字节序列。
pub fn canonical_json(value: &Value) -> String {
    let mut out = String::new();
    write_canonical(value, &mut out);
    out
}

fn write_canonical(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => {
            // 走 serde_json 的字符串转义，避免手写漏转义。
            let escaped = serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into());
            out.push_str(&escaped);
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let escaped = serde_json::to_string(*key).unwrap_or_else(|_| "\"\"".into());
                out.push_str(&escaped);
                out.push(':');
                write_canonical(&map[*key], out);
            }
            out.push('}');
        }
    }
}

/// SHA-256 十六进制摘要（内容寻址 snapshot_id / 哈希校验基准）。
pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for byte in digest.iter() {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validate_id_accepts_safe_chars_rejects_bad() {
        assert!(validate_id("p1").is_ok());
        assert!(validate_id("deep.code-2").is_ok());
        assert!(validate_id("").is_err());
        assert!(validate_id("  ").is_err());
        assert!(validate_id("has space").is_err());
        assert!(validate_id("has/ slash").is_err());
        assert!(validate_id("emoji😀").is_err());
        let long = "a".repeat(PROFILE_ID_MAX_LEN + 1);
        assert!(validate_id(&long).is_err());
    }

    #[test]
    fn validate_name_rejects_empty_and_control() {
        assert!(validate_name("工作深度编码").is_ok());
        assert!(validate_name("").is_err());
        assert!(validate_name("\t").is_err());
        assert!(validate_name("line\nbreak").is_err());
        let long = "x".repeat(PROFILE_NAME_MAX_LEN + 1);
        assert!(validate_name(&long).is_err());
    }

    #[test]
    fn normalize_workspace_backslashes_and_dots() {
        assert_eq!(
            normalize_workspace("D:\\work\\proj\\.").unwrap(),
            "D:/work/proj"
        );
        assert_eq!(normalize_workspace("proj//./src").unwrap(), "proj/src");
        assert_eq!(normalize_workspace("/a/b/").unwrap(), "a/b");
        assert!(normalize_workspace("../escape").is_err());
        assert!(normalize_workspace("a/../../b").is_err());
        assert!(normalize_workspace("").is_err());
    }

    #[test]
    fn canonical_json_sorts_keys_recursively() {
        let a = json!({"z": 1, "a": {"y": 2, "x": 3}});
        let b = json!({"a": {"x": 3, "y": 2}, "z": 1});
        assert_eq!(canonical_json(&a), canonical_json(&b));
        assert_eq!(canonical_json(&a), r#"{"a":{"x":3,"y":2},"z":1}"#);
    }

    #[test]
    fn sha256_hex_is_64_hex_and_stable() {
        let h1 = sha256_hex("hello");
        let h2 = sha256_hex("hello");
        assert_eq!(h1, h2);
        assert_eq!(h1.len(), 64);
        assert!(h1.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(sha256_hex("hello"), sha256_hex("world"));
    }

    #[test]
    fn profile_roundtrip_serde() {
        let profile = WorkspaceProfile {
            id: "p1".into(),
            name: "深度编码".into(),
            description: "d".into(),
            tags: ["work".into()].into(),
            workspace: Some("D:/proj".into()),
            patch: json!({"provider": "p", "token": "secret"}),
            refs: ProfileRefs {
                providers: ["p".into()].into(),
                ..Default::default()
            },
            enabled: true,
            extends: Some("base".into()),
            revision: 3,
            created_at_unix_ms: 1000,
            updated_at_unix_ms: 2000,
        };
        let value = serde_json::to_value(&profile).unwrap();
        let back: WorkspaceProfile = serde_json::from_value(value).unwrap();
        assert_eq!(back, profile);
    }

    #[test]
    fn validate_profile_rejects_non_object_patch() {
        let mut profile = WorkspaceProfile {
            id: "p1".into(),
            name: "n".into(),
            description: String::new(),
            tags: Vec::new(),
            workspace: None,
            patch: json!([1, 2, 3]),
            refs: ProfileRefs::default(),
            enabled: true,
            extends: None,
            revision: 0,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        };
        assert!(profile.validate().is_err());
        profile.patch = json!({});
        assert!(profile.validate().is_ok());
    }

    #[test]
    fn value_kind_classifies() {
        assert_eq!(ValueKind::from_value(&json!(null)), ValueKind::Null);
        assert_eq!(ValueKind::from_value(&json!(true)), ValueKind::Bool);
        assert_eq!(ValueKind::from_value(&json!(1)), ValueKind::Number);
        assert_eq!(ValueKind::from_value(&json!("s")), ValueKind::String);
        assert_eq!(ValueKind::from_value(&json!([])), ValueKind::Array);
        assert_eq!(ValueKind::from_value(&json!({})), ValueKind::Object);
    }

    #[test]
    fn scenario_requires_non_empty_profiles() {
        let mut scenario = Scenario {
            id: "s1".into(),
            name: "情景".into(),
            profile_ids: vec!["p1".into()],
            mutex_tags: Vec::new(),
            params: json!({}),
            enabled: true,
            revision: 0,
            updated_at_unix_ms: 0,
        };
        assert!(scenario.validate().is_ok());
        scenario.profile_ids.clear();
        assert!(scenario.validate().is_err());
    }
}
