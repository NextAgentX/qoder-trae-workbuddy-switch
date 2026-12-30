//! 作用域层级、特性枚举、应用标识与本模块共用的类型定义。
//!
//! # 上游锚点（cc-switch 固定 SHA `c4c6674d53fcbe511d9880bd089f2ee062ab169a`）
//!
//! - `src-tauri/src/scope.rs:39-59`：[`Feature`] 9 个变体；`:62-72` `ALL` 顺序；
//!   `:74-86` `as_str`；`:104-106` 聚合依赖路由；`:118-151` 应用/功能门控口径。
//! - `src-tauri/src/settings.rs:726` `managed_apps`（应用名单，`None`＝全部启用）；
//!   `:733` `disabled_features`（功能黑名单，`None`＝全部开启）；`:1083-1088` 首启判定。
//! - `src-tauri/src/app_config.rs:599-620`：应用 `ALL` 默认顺序；`:383-556` 各应用 `id`；
//!   `:575-595` 应用展示名；`:665-685` 别名解析。
//!
//! 本模块只移植纯逻辑层：不接 Tauri command、不读写前端，名单/开关的持久化见 [`super::store`]，
//! 求值与门控见 [`super::resolver`] / [`super::gate`]。

use serde::{Deserialize, Serialize};

/// 作用域层级（从通用到具体）。
///
/// 上游 cc-switch 的两级名单落在设备级 `settings.json`（[`Feature`] 与应用名单），
/// 应用级门控见 `scope.rs:118 enabled_for`；资源绑定（MCP server / Skill / 路由）
/// 是融合侧为「某资源绑定到哪些应用/功能」补的最具体一层。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeLevel {
    /// 注册表默认值兜底（最通用）。
    Global,
    /// 设备级设置（`settings.json`）。
    Device,
    /// 单个客户端应用。
    App,
    /// 具体资源：某个 MCP server / Skill / 代理路由。
    Resource,
}

impl ScopeLevel {
    /// 特异性排名：数字越大越具体。求值时从大到小取第一条有效取值。
    pub fn specificity_rank(self) -> u8 {
        match self {
            ScopeLevel::Global => 0,
            ScopeLevel::Device => 1,
            ScopeLevel::App => 2,
            ScopeLevel::Resource => 3,
        }
    }

    /// 层级名（序列化/日志用），与上游设置字段的小写口径一致。
    pub fn as_str(self) -> &'static str {
        match self {
            ScopeLevel::Global => "global",
            ScopeLevel::Device => "device",
            ScopeLevel::App => "app",
            ScopeLevel::Resource => "resource",
        }
    }
}

/// 作用域键：层级 + 实体标识。
///
/// 字符串格式：`<level>` 或 `<level>:<entity>`。`global` / `device` 不带实体；
/// `app` / `resource` 的实体只允许小写字母、数字、`-`、`_`、分段 `:`，
/// 拒绝目录穿越（`..`）、控制字符、空白、反斜杠与超长标识。
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ScopeKey {
    pub level: ScopeLevel,
    pub entity: String,
}

/// 作用域标识最大长度（实体部分）。
pub const SCOPE_ENTITY_MAX_LEN: usize = 128;

impl ScopeKey {
    pub fn global() -> Self {
        ScopeKey {
            level: ScopeLevel::Global,
            entity: String::new(),
        }
    }

    pub fn device() -> Self {
        ScopeKey {
            level: ScopeLevel::Device,
            entity: String::new(),
        }
    }

    pub fn app(entity: impl Into<String>) -> Self {
        ScopeKey {
            level: ScopeLevel::App,
            entity: entity.into(),
        }
    }

    pub fn resource(entity: impl Into<String>) -> Self {
        ScopeKey {
            level: ScopeLevel::Resource,
            entity: entity.into(),
        }
    }

    /// `self` 是否是 `other` 的祖先作用域（含相等）：祖先作用域下的取值覆盖后代。
    pub fn is_ancestor_of(&self, other: &ScopeKey) -> bool {
        if self.level == other.level {
            return self.entity == other.entity;
        }
        self.level < other.level
    }

    /// 从具体到通用的优先级链：`self` → 上层祖先 → … → global。
    pub fn chain_from_specific(&self) -> Vec<ScopeKey> {
        let mut chain = Vec::with_capacity(4);
        chain.push(self.clone());
        let mut cursor = self.level;
        while cursor > ScopeLevel::Global {
            cursor = match cursor {
                ScopeLevel::Resource => ScopeLevel::App,
                ScopeLevel::App => ScopeLevel::Device,
                ScopeLevel::Device => ScopeLevel::Global,
                ScopeLevel::Global => ScopeLevel::Global,
            };
            chain.push(ScopeKey {
                level: cursor,
                entity: String::new(),
            });
        }
        chain
    }

    /// 序列化为稳定字符串（含实体时 `level:entity`）。
    pub fn to_string(&self) -> String {
        if self.entity.is_empty() {
            self.level.as_str().to_string()
        } else {
            format!("{}:{}", self.level.as_str(), self.entity)
        }
    }
}

/// 作用域键解析/校验错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeParseError {
    pub input: String,
    pub reason: String,
}

impl std::fmt::Display for ScopeParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "非法作用域 `{}`：{}", self.input, self.reason)
    }
}

impl std::error::Error for ScopeParseError {}

/// 校验实体片段：小写字母/数字/`-`/`_`/`:`，无穿越与控制字符。
fn validate_entity(entity: &str, input: &str) -> Result<(), ScopeParseError> {
    if entity.is_empty() {
        return Err(ScopeParseError {
            input: input.to_string(),
            reason: "实体标识不能为空".to_string(),
        });
    }
    if entity.len() > SCOPE_ENTITY_MAX_LEN {
        return Err(ScopeParseError {
            input: input.to_string(),
            reason: format!("实体标识超过 {SCOPE_ENTITY_MAX_LEN} 字符"),
        });
    }
    if entity.contains("..") {
        return Err(ScopeParseError {
            input: input.to_string(),
            reason: "禁止目录穿越段 `..`".to_string(),
        });
    }
    let bad = entity.chars().any(|c| {
        c.is_whitespace()
            || c.is_control()
            || c == '/'
            || c == '\\'
            || c == '.'
            || c.is_uppercase()
    });
    if bad {
        return Err(ScopeParseError {
            input: input.to_string(),
            reason: "实体标识只能含小写字母、数字、-、_、分段 :".to_string(),
        });
    }
    Ok(())
}

impl std::str::FromStr for ScopeKey {
    type Err = ScopeParseError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let input = value.to_string();
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return Err(ScopeParseError {
                input,
                reason: "作用域字符串不能为空".to_string(),
            });
        }
        let mut parts = trimmed.splitn(2, ':');
        let level_raw = parts.next().unwrap_or("");
        let entity = parts.next().unwrap_or("");
        let level = match level_raw {
            "global" => ScopeLevel::Global,
            "device" => ScopeLevel::Device,
            "app" => ScopeLevel::App,
            "resource" => ScopeLevel::Resource,
            other => {
                return Err(ScopeParseError {
                    input,
                    reason: format!("未知层级 `{other}`（global/device/app/resource）"),
                })
            }
        };
        match level {
            ScopeLevel::Global | ScopeLevel::Device => {
                if !entity.is_empty() {
                    return Err(ScopeParseError {
                        input,
                        reason: format!("{level_raw} 作用域不带实体"),
                    });
                }
                Ok(ScopeKey { level, entity: String::new() })
            }
            ScopeLevel::App | ScopeLevel::Resource => {
                validate_entity(entity, &input)?;
                Ok(ScopeKey { level, entity: entity.to_string() })
            }
        }
    }
}

/// 可整项关掉的功能（上游 `scope.rs:39-59`）。
///
/// 黑名单口径：存在名单＝该功能关着；名单为空/缺失＝全部开着。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Feature {
    Mcp,
    Skills,
    Prompts,
    /// 只有界面：插件由各应用自己的命令行管，后端没有后台任务要停（上游 `scope.rs:43-44`）。
    Plugins,
    Sessions,
    /// 授权中心。只有界面：官方卡、额度和路由都要用里面的账号，关掉只隐藏侧栏入口，
    /// 后端不拿它做门控（上游 `scope.rs:47-49`）。
    Auth,
    /// 用量统计页与会话日志里的用量导入；路由请求记账不受影响（上游 `scope.rs:50-51`）。
    Usage,
    /// 本地路由。关掉时在用路由/聚合的应用先退回直连（上游 `scope.rs:52-55`）。
    Routing,
    /// 聚合模式。请求也要经过路由服务，路由关着时它一定关着（上游 `scope.rs:56-58`）。
    Stack,
}

impl Feature {
    /// 上游 `scope.rs:62-72` 的固定顺序。
    pub const ALL: [Feature; 9] = [
        Feature::Mcp,
        Feature::Skills,
        Feature::Prompts,
        Feature::Plugins,
        Feature::Sessions,
        Feature::Auth,
        Feature::Usage,
        Feature::Routing,
        Feature::Stack,
    ];

    /// `settings.json` `disabledFeatures` 的值，也是前端 FeatureId（上游 `scope.rs:74-86`）。
    pub fn as_str(self) -> &'static str {
        match self {
            Feature::Mcp => "mcp",
            Feature::Skills => "skills",
            Feature::Prompts => "prompts",
            Feature::Plugins => "plugins",
            Feature::Sessions => "sessions",
            Feature::Auth => "auth",
            Feature::Usage => "usage",
            Feature::Routing => "routing",
            Feature::Stack => "stack",
        }
    }

    /// 报错里用的显示名（中文, 英文），对齐上游 `scope.rs:89-101`。
    pub fn names(self) -> (&'static str, &'static str) {
        match self {
            Feature::Mcp => ("MCP", "MCP"),
            Feature::Skills => ("Skills", "Skills"),
            Feature::Prompts => ("提示词", "Prompts"),
            Feature::Plugins => ("插件", "Plugins"),
            Feature::Sessions => ("会话", "Sessions"),
            Feature::Auth => ("授权中心", "Accounts"),
            Feature::Usage => ("用量统计", "Usage"),
            Feature::Routing => ("路由", "Routing"),
            Feature::Stack => ("聚合", "Aggregation"),
        }
    }

    /// 纯界面功能：后端门控不依赖它（Auth、Plugins，上游 `scope.rs:43-49`）。
    pub fn is_ui_only(self) -> bool {
        matches!(self, Feature::Auth | Feature::Plugins)
    }

    /// 依赖的功能：聚合依赖路由（上游 `scope.rs:103-106`）。
    pub fn depends_on(self) -> &'static [Feature] {
        match self {
            Feature::Stack => &[Feature::Routing],
            _ => &[],
        }
    }

    /// 自己的开关是否拨到「开」（不看依赖功能）。
    pub fn switched_on(self, disabled: &[Feature]) -> bool {
        !disabled.contains(&self)
    }

    /// 这项功能是否开着：自己开着，且依赖的功能也开着。
    pub fn enabled(self, disabled: &[Feature]) -> bool {
        self.switched_on(disabled)
            && self
                .depends_on()
                .iter()
                .all(|dep| dep.switched_on(disabled))
    }
}

impl std::str::FromStr for Feature {
    type Err = UnknownFeature;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Feature::ALL
            .into_iter()
            .find(|f| f.as_str() == value)
            .ok_or_else(|| UnknownFeature {
                input: value.to_string(),
            })
    }
}

/// 未知功能 ID。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownFeature {
    pub input: String,
}

impl std::fmt::Display for UnknownFeature {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "未知功能 `{}`", self.input)
    }
}

impl std::error::Error for UnknownFeature {}

/// 客户端应用标识（上游 `app_config.rs` 的 20 个应用）。
///
/// 只持有规范化后的 id；展示名与别名表仅供门控报错/日志，解析口径对齐上游 `app_config.rs:665-685`。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AppId {
    pub id: String,
}

impl AppId {
    /// 上游 `app_config.rs:599-620` 默认顺序的 `(id, 展示名)`。
    pub const KNOWN: [(&'static str, &'static str); 20] = [
        ("claude", "Claude Code"),
        ("claude-desktop", "Claude Desktop"),
        ("codex", "Codex"),
        ("gemini", "Gemini CLI"),
        ("grokbuild", "Grok Build"),
        ("opencode", "OpenCode"),
        ("openclaw", "OpenClaw"),
        ("hermes", "Hermes"),
        ("pi", "Pi"),
        ("mcode", "MiniMax Code"),
        ("kimi", "Kimi Code"),
        ("dsh", "DeepSeek Harness"),
        ("agy", "Antigravity"),
        ("omp", "Oh My Pi"),
        ("copilot", "Copilot CLI"),
        ("workbuddy", "WorkBuddy"),
        ("codebuddy", "CodeBuddy CLI"),
        ("zcode", "ZCode"),
        ("qoder", "Qoder CLI"),
        ("stepcode", "Step Code"),
    ];

    /// 上游别名表（`app_config.rs:665-685`）：规范化别名 → 规范 id。
    const ALIASES: &'static [(&'static str, &'static str)] = &[
        ("claude", "claude"),
        ("claude-desktop", "claude-desktop"),
        ("claude_desktop", "claude-desktop"),
        ("claudedesktop", "claude-desktop"),
        ("codex", "codex"),
        ("gemini", "gemini"),
        ("grokbuild", "grokbuild"),
        ("grok-build", "grokbuild"),
        ("grok_build", "grokbuild"),
        ("grok", "grokbuild"),
        ("opencode", "opencode"),
        ("openclaw", "openclaw"),
        ("hermes", "hermes"),
        ("pi", "pi"),
        ("mcode", "mcode"),
        ("kimi", "kimi"),
        ("kimi-code", "kimi"),
        ("dsh", "dsh"),
        ("deepseek-harness", "dsh"),
        ("agy", "agy"),
        ("omp", "omp"),
        ("oh-my-pi", "omp"),
        ("oh_my_pi", "omp"),
        ("ohmypi", "omp"),
        ("copilot", "copilot"),
        ("workbuddy", "workbuddy"),
        ("work-buddy", "workbuddy"),
        ("work_buddy", "workbuddy"),
        ("codebuddy", "codebuddy"),
        ("zcode", "zcode"),
        ("qoder", "qoder"),
        ("qoder-cli", "qoder"),
        ("qodercli", "qoder"),
        ("stepcode", "stepcode"),
    ];

    pub fn new(id: impl Into<String>) -> Self {
        AppId { id: id.into() }
    }

    /// 规范 id。
    pub fn as_str(&self) -> &str {
        &self.id
    }

    /// 展示名（未知 id 回退为 id 本身）。
    pub fn display_name(&self) -> &str {
        Self::KNOWN
            .into_iter()
            .find(|(id, _)| *id == self.id)
            .map(|(_, name)| name)
            .unwrap_or(&self.id)
    }

    /// 是否是上游已知应用。
    pub fn is_known(&self) -> bool {
        Self::KNOWN.iter().any(|(id, _)| *id == self.id)
    }

    /// 按上游别名表解析；未知返回 [`UnknownApp`]。
    pub fn parse(input: &str) -> Result<Self, UnknownApp> {
        let normalized = input.trim().to_ascii_lowercase();
        let canonical = Self::ALIASES
            .iter()
            .find(|(alias, _)| *alias == normalized)
            .map(|(_, id)| *id)
            .or_else(|| {
                Self::KNOWN
                    .iter()
                    .find(|(id, _)| *id == normalized)
                    .map(|(id, _)| *id)
            });
        match canonical {
            Some(id) => Ok(AppId { id: id.to_string() }),
            None => Err(UnknownApp {
                input: input.to_string(),
            }),
        }
    }
}

impl std::str::FromStr for AppId {
    type Err = UnknownApp;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        AppId::parse(value)
    }
}

/// 未知应用 ID。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownApp {
    pub input: String,
}

impl std::fmt::Display for UnknownApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "未知应用 `{}`", self.input)
    }
}

impl std::error::Error for UnknownApp {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn scope_level_rank_ordering() {
        assert!(ScopeLevel::Global.specificity_rank() < ScopeLevel::Device.specificity_rank());
        assert!(ScopeLevel::Device.specificity_rank() < ScopeLevel::App.specificity_rank());
        assert!(ScopeLevel::App.specificity_rank() < ScopeLevel::Resource.specificity_rank());
    }

    #[test]
    fn scope_parse_round_trip() {
        assert_eq!(ScopeKey::from_str("global").unwrap(), ScopeKey::global());
        assert_eq!(ScopeKey::from_str("device").unwrap(), ScopeKey::device());
        assert_eq!(
            ScopeKey::from_str("app:codex").unwrap(),
            ScopeKey::app("codex")
        );
        let res = ScopeKey::from_str("resource:mcp:notes").unwrap();
        assert_eq!(res.level, ScopeLevel::Resource);
        assert_eq!(res.entity, "mcp:notes");
        assert_eq!(res.to_string(), "resource:mcp:notes");
    }

    #[test]
    fn scope_parse_rejects_traversal() {
        assert!(ScopeKey::from_str("app:../etc").is_err());
        assert!(ScopeKey::from_str("app:..").is_err());
    }

    #[test]
    fn scope_parse_rejects_invalid_chars() {
        assert!(ScopeKey::from_str("app:Codex").is_err());
        assert!(ScopeKey::from_str("resource:a/b").is_err());
        assert!(ScopeKey::from_str(r"resource:a\b").is_err());
        assert!(ScopeKey::from_str("app:codex x").is_err());
    }

    #[test]
    fn scope_parse_rejects_empty_and_unknown_level() {
        assert!(ScopeKey::from_str("app:").is_err());
        assert!(ScopeKey::from_str("device:extra").is_err());
        assert!(ScopeKey::from_str("bogus:codex").is_err());
        assert!(ScopeKey::from_str("").is_err());
    }

    #[test]
    fn scope_parse_rejects_too_long_entity() {
        let long = format!("app:{}", "a".repeat(SCOPE_ENTITY_MAX_LEN));
        assert!(ScopeKey::from_str(&long).is_ok());
        let too_long = format!("app:{}", "a".repeat(SCOPE_ENTITY_MAX_LEN + 1));
        assert!(ScopeKey::from_str(&too_long).is_err());
    }

    #[test]
    fn scope_ancestor_relation() {
        let app = ScopeKey::app("codex");
        let res = ScopeKey::resource("mcp:notes");
        assert!(app.is_ancestor_of(&res));
        assert!(res.is_ancestor_of(&res));
        assert!(!res.is_ancestor_of(&app));
        let other = ScopeKey::app("claude");
        assert!(!app.is_ancestor_of(&other));
    }

    #[test]
    fn scope_chain_from_specific_to_general() {
        let chain = ScopeKey::resource("mcp:notes").chain_from_specific();
        assert_eq!(
            chain.iter().map(|s| s.level).collect::<Vec<_>>(),
            vec![
                ScopeLevel::Resource,
                ScopeLevel::App,
                ScopeLevel::Device,
                ScopeLevel::Global
            ]
        );
    }

    #[test]
    fn feature_round_trip_and_unknown() {
        for f in Feature::ALL {
            assert_eq!(Feature::from_str(f.as_str()).unwrap(), f);
        }
        assert!(Feature::from_str("not-a-feature").is_err());
    }

    #[test]
    fn feature_dependency_stack_on_routing() {
        assert_eq!(Feature::Stack.depends_on(), &[Feature::Routing]);
        assert!(Feature::Mcp.depends_on().is_empty());
        let off = [Feature::Routing];
        assert!(!Feature::Stack.enabled(&off));
        assert!(Feature::Stack.switched_on(&off));
    }

    #[test]
    fn app_alias_normalizes_to_canonical() {
        assert_eq!(AppId::parse("grok-build").unwrap().as_str(), "grokbuild");
        assert_eq!(AppId::parse("work_buddy").unwrap().as_str(), "workbuddy");
        assert_eq!(AppId::parse("Kimi-Code").unwrap().as_str(), "kimi");
        assert!(AppId::parse("no-such-app").is_err());
    }

    #[test]
    fn app_known_count_and_display_name() {
        assert_eq!(AppId::KNOWN.len(), 20);
        let codex = AppId::parse("codex").unwrap();
        assert_eq!(codex.display_name(), "Codex");
        assert!(codex.is_known());
    }
}

