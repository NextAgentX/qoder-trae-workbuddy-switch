//! 109 个内置 Agent ID 与 4 类动态实例前缀规则的统一注册表与唯一性校验（COMP-04 验收要点）。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use super::builtin_ids_gen::BUILTIN_AGENT_ENTRIES;

/// Hermes 命名配置 profile 的 ID 前缀（上游 `hermes.go`：`"hermes#" + name`）。
pub const HERMES_PROFILE_PREFIX: &str = "hermes#";
/// OMP 命名 profile 的 ID 前缀（上游 `omp.go`：`"omp#" + name`；默认 profile 仍用裸 `"omp"`）。
pub const OMP_PROFILE_PREFIX: &str = "omp#";
/// WSL 发行版实例 ID 的分隔标记（上游 `wsl.go`：`k.id + "@wsl:" + d.Name`）。
pub const WSL_DISTRO_MARKER: &str = "@wsl:";

/// 4 类动态 Agent 规则类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DynamicRuleKind {
    HermesProfile,
    OmpProfile,
    WslDistroInstance,
    PluginAgent,
}

/// 动态前缀/生成规则的登记元数据。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DynamicPrefixRule {
    pub kind: DynamicRuleKind,
    pub rule_id: &'static str,
    pub prefix_literal: &'static str,
    pub upstream_source: &'static str,
}

/// 全部 4 类动态前缀生成规则清册（全部登记进 `AgentRegistry`）。
pub static DYNAMIC_PREFIX_RULES: [DynamicPrefixRule; 4] = [
    DynamicPrefixRule {
        kind: DynamicRuleKind::HermesProfile,
        rule_id: "hermes_profile_id",
        prefix_literal: HERMES_PROFILE_PREFIX,
        upstream_source: "internal/agent/hermes.go (`\"hermes#\" + name`)",
    },
    DynamicPrefixRule {
        kind: DynamicRuleKind::OmpProfile,
        rule_id: "omp_profile_id",
        prefix_literal: OMP_PROFILE_PREFIX,
        upstream_source: "internal/agent/omp.go (`\"omp#\" + name`)",
    },
    DynamicPrefixRule {
        kind: DynamicRuleKind::WslDistroInstance,
        rule_id: "wsl_distro_instance_id",
        prefix_literal: WSL_DISTRO_MARKER,
        upstream_source: "internal/agent/wsl.go (`k.id + \"@wsl:\" + d.Name`，后缀分隔标记)",
    },
    DynamicPrefixRule {
        kind: DynamicRuleKind::PluginAgent,
        rule_id: "agentplug_plugin_id",
        prefix_literal: "",
        upstream_source: "internal/agentplug/agentplug.go (`idOK` 语法 `^[a-z0-9][a-z0-9._-]{0,63}$`，插件声明的动态实例)",
    },
];

/// 上游 `agentplug` `idOK` 正则 `^[a-z0-9][a-z0-9._-]{0,63}$` 的等价纯字符判定（总长度 1..=64 字节）。
pub fn is_valid_plugin_agent_id(id: &str) -> bool {
    let b = id.as_bytes();
    if b.is_empty() || b.len() > 64 {
        return false;
    }
    let first_ok = b[0].is_ascii_lowercase() || b[0].is_ascii_digit();
    let rest_ok = b[1..]
        .iter()
        .all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-'));
    first_ok && rest_ok
}

fn valid_profile_component(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 96
        && !s.starts_with('.')
        && !s.contains(WSL_DISTRO_MARKER)
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

fn valid_distro_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 96
        && !s.contains('/')
        && !s.contains('\\')
        && !s.contains(WSL_DISTRO_MARKER)
        && !s.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// 生成 Hermes profile 动态 ID（`hermes#<profile>`）。
pub fn make_hermes_profile_id(profile: &str) -> Result<String, RegistryError> {
    if !valid_profile_component(profile) {
        return Err(RegistryError::InvalidComponent {
            component: "hermes profile",
            detail: "需为非空 `[A-Za-z0-9._-]` 字符串（不以 `.` 开头、长度 ≤ 96）".into(),
        });
    }
    Ok(format!("{HERMES_PROFILE_PREFIX}{profile}"))
}

/// 生成 OMP 命名 profile 动态 ID（`omp#<profile>`）。
pub fn make_omp_profile_id(profile: &str) -> Result<String, RegistryError> {
    if !valid_profile_component(profile) {
        return Err(RegistryError::InvalidComponent {
            component: "omp profile",
            detail: "需为非空 `[A-Za-z0-9._-]` 字符串（不以 `.` 开头、长度 ≤ 96）".into(),
        });
    }
    Ok(format!("{OMP_PROFILE_PREFIX}{profile}"))
}

/// 生成 WSL 发行版实例动态 ID（`<base_agent_id>@wsl:<distro>`，对齐上游 `wslAgent`）。
pub fn make_wsl_agent_id(base_agent_id: &str, distro_name: &str) -> Result<String, RegistryError> {
    if base_agent_id.is_empty() || base_agent_id.contains(WSL_DISTRO_MARKER) {
        return Err(RegistryError::InvalidComponent {
            component: "wsl base agent id",
            detail: "基底 Agent ID 非空且不能嵌套 `@wsl:` 标记".into(),
        });
    }
    if !valid_distro_name(distro_name) {
        return Err(RegistryError::InvalidComponent {
            component: "distro name",
            detail: "发行版名称不能含空白、控制字符、`/`、`\\` 或 `@wsl:`，长度 ≤ 96".into(),
        });
    }
    Ok(format!("{base_agent_id}{WSL_DISTRO_MARKER}{distro_name}"))
}

/// 按 ID 形态识别其所属动态规则类别（不查询是否已注册）。
pub fn classify_dynamic_shape(id: &str) -> Option<DynamicRuleKind> {
    if id.contains(WSL_DISTRO_MARKER) {
        if let Some((base, distro)) = id.split_once(WSL_DISTRO_MARKER) {
            if make_wsl_agent_id(base, distro).as_deref() == Ok(id) {
                return Some(DynamicRuleKind::WslDistroInstance);
            }
        }
        return None;
    }
    if let Some(profile) = id.strip_prefix(HERMES_PROFILE_PREFIX) {
        return make_hermes_profile_id(profile)
            .ok()
            .map(|_| DynamicRuleKind::HermesProfile);
    }
    if let Some(profile) = id.strip_prefix(OMP_PROFILE_PREFIX) {
        return make_omp_profile_id(profile)
            .ok()
            .map(|_| DynamicRuleKind::OmpProfile);
    }
    if is_valid_plugin_agent_id(id) {
        return Some(DynamicRuleKind::PluginAgent);
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    DuplicateAgentId(String),
    ReservedBuiltinCollision(String),
    DynamicKindMismatch { id: String, expected: DynamicRuleKind },
    InvalidComponent { component: &'static str, detail: String },
    InvalidPluginId(String),
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateAgentId(id) => write!(f, "Agent ID 重复注册：{id}"),
            Self::ReservedBuiltinCollision(id) => write!(f, "Agent ID 与 Magpie 内置 Agent 保留 ID 冲突：{id}"),
            Self::DynamicKindMismatch { id, expected } => {
                write!(f, "Agent ID `{id}` 形态与声明的动态规则 {expected:?} 不符")
            }
            Self::InvalidComponent { component, detail } => write!(f, "组件 `{component}` 非法：{detail}"),
            Self::InvalidPluginId(id) => write!(f, "插件 Agent ID `{id}` 不符合 `^[a-z0-9][a-z0-9._-]{{0,63}}$`"),
        }
    }
}

impl std::error::Error for RegistryError {}

/// 已注册 Agent 条目的来源信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegisteredOrigin {
    Builtin { on_machine_expr: &'static str },
    Dynamic(DynamicRuleKind),
}

/// 注册表条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredAgent {
    pub id: String,
    pub origin: RegisteredOrigin,
}

/// 内置 Agent 常见别名集合（防止插件动态 ID 抢注内置别名，对齐上游 `pluggedAgents` 的 `taken` 集合）。
pub static KNOWN_BUILTIN_ALIASES: &[&str] = &["claude-app", "claude_desktop", "step-code", "step_code"];

/// 全局 Agent 注册表：默认装载 109 个内置 ID，可追加注册动态实例并保证全局唯一。
pub struct AgentRegistry {
    entries: BTreeMap<String, RegisteredAgent>,
    taken_ids_and_aliases: BTreeSet<String>,
}

impl Default for AgentRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl AgentRegistry {
    /// 创建装载全部 109 个内置 Agent 的注册表。
    pub fn new() -> Self {
        let mut entries = BTreeMap::new();
        let mut taken = BTreeSet::new();
        for &(id, expr) in BUILTIN_AGENT_ENTRIES.iter() {
            entries.insert(
                id.to_string(),
                RegisteredAgent {
                    id: id.to_string(),
                    origin: RegisteredOrigin::Builtin { on_machine_expr: expr },
                },
            );
            taken.insert(id.to_string());
        }
        for &al in KNOWN_BUILTIN_ALIASES {
            taken.insert(al.to_string());
        }
        Self {
            entries,
            taken_ids_and_aliases: taken,
        }
    }

    pub fn builtin_count(&self) -> usize {
        BUILTIN_AGENT_ENTRIES.len()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn dynamic_rules(&self) -> &'static [DynamicPrefixRule; 4] {
        &DYNAMIC_PREFIX_RULES
    }

    pub fn contains(&self, id: &str) -> bool {
        self.entries.contains_key(id)
    }

    pub fn resolve(&self, id: &str) -> Option<&RegisteredAgent> {
        self.entries.get(id)
    }

    pub fn all_ids(&self) -> Vec<&str> {
        self.entries.keys().map(String::as_str).collect()
    }

    /// 注册一个由 4 类规则之一生成的动态 Agent ID（严格校验形态与全局唯一性）。
    pub fn register_dynamic(&mut self, id: &str, kind: DynamicRuleKind) -> Result<(), RegistryError> {
        if self.entries.get(id).map(|e| matches!(e.origin, RegisteredOrigin::Builtin { .. })).unwrap_or(false)
            || (KNOWN_BUILTIN_ALIASES.contains(&id) && !self.entries.contains_key(id))
        {
            return Err(RegistryError::ReservedBuiltinCollision(id.to_string()));
        }
        if self.entries.contains_key(id) {
            return Err(RegistryError::DuplicateAgentId(id.to_string()));
        }
        let shape_kind = classify_dynamic_shape(id);
        if shape_kind != Some(kind) {
            return Err(RegistryError::DynamicKindMismatch {
                id: id.to_string(),
                expected: kind,
            });
        }
        if kind == DynamicRuleKind::PluginAgent && !is_valid_plugin_agent_id(id) {
            return Err(RegistryError::InvalidPluginId(id.to_string()));
        }
        self.taken_ids_and_aliases.insert(id.to_string());
        self.entries.insert(
            id.to_string(),
            RegisteredAgent {
                id: id.to_string(),
                origin: RegisteredOrigin::Dynamic(kind),
            },
        );
        Ok(())
    }

    /// 上游 `pluggedAgents` 冲突检查等价函数：检查插件声明的 `Desc.ID` 是否可以接受（不修改注册表）。
    pub fn can_register_plugin_desc_id(&self, id: &str) -> Result<(), RegistryError> {
        if !is_valid_plugin_agent_id(id) {
            return Err(RegistryError::InvalidPluginId(id.to_string()));
        }
        if self.taken_ids_and_aliases.contains(id) {
            if BUILTIN_AGENT_ENTRIES.iter().any(|(b, _)| *b == id) || KNOWN_BUILTIN_ALIASES.contains(&id) {
                return Err(RegistryError::ReservedBuiltinCollision(id.to_string()));
            }
            return Err(RegistryError::DuplicateAgentId(id.to_string()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_109_exact_and_unique() {
        assert_eq!(BUILTIN_AGENT_ENTRIES.len(), 109);
        let mut set = BTreeSet::new();
        for (id, expr) in BUILTIN_AGENT_ENTRIES.iter() {
            assert!(!id.is_empty());
            assert!(!expr.is_empty());
            assert!(set.insert(*id), "内置 ID 重复：{id}");
        }
        let reg = AgentRegistry::new();
        assert_eq!(reg.builtin_count(), 109);
        assert_eq!(reg.len(), 109);
        assert!(reg.contains("claude"));
        assert!(reg.contains("codex"));
    }

    #[test]
    fn four_dynamic_rules_registered_and_generate_exact_upstream_shapes() {
        let reg = AgentRegistry::new();
        assert_eq!(reg.dynamic_rules().len(), 4);
        let prefixes: Vec<&str> = reg.dynamic_rules().iter().map(|r| r.prefix_literal).collect();
        assert_eq!(prefixes, vec!["hermes#", "omp#", "@wsl:", ""]);

        let h = make_hermes_profile_id("work").unwrap();
        assert_eq!(h, "hermes#work");
        assert_eq!(classify_dynamic_shape(&h), Some(DynamicRuleKind::HermesProfile));

        let o = make_omp_profile_id("default").unwrap();
        assert_eq!(o, "omp#default");
        assert_ne!(o, "omp");
        assert_eq!(classify_dynamic_shape(&o), Some(DynamicRuleKind::OmpProfile));

        let w = make_wsl_agent_id("codex", "Ubuntu-22.04").unwrap();
        assert_eq!(w, "codex@wsl:Ubuntu-22.04");
        assert_eq!(classify_dynamic_shape(&w), Some(DynamicRuleKind::WslDistroInstance));

        let p = "my-plugin.agent_1";
        assert!(is_valid_plugin_agent_id(p));
        assert_eq!(classify_dynamic_shape(p), Some(DynamicRuleKind::PluginAgent));
    }

    #[test]
    fn dynamic_generators_reject_bad_components() {
        assert!(make_hermes_profile_id("").is_err());
        assert!(make_hermes_profile_id(".hidden").is_err());
        assert!(make_omp_profile_id("bad name with space").is_err());
        assert!(make_wsl_agent_id("codex@wsl:Ubuntu", "Debian").is_err());
        assert!(make_wsl_agent_id("codex", "Ubuntu/other").is_err());
        assert!(make_wsl_agent_id("codex", "").is_err());
        assert!(make_wsl_agent_id("", "Ubuntu").is_err());
        for bad in ["", "Upper", "a b", "-start", ".start", "_start", "a/b"] {
            assert!(!is_valid_plugin_agent_id(bad), "非法插件 ID 不应通过：{bad}");
        }
        assert!(!is_valid_plugin_agent_id(&"a".repeat(65)));
        assert!(is_valid_plugin_agent_id(&"a".repeat(64)));
        assert!(is_valid_plugin_agent_id("a"));
    }

    #[test]
    fn registry_enforces_uniqueness_reserved_and_kind_match() {
        let mut reg = AgentRegistry::new();
        assert!(matches!(
            reg.register_dynamic("claude", DynamicRuleKind::PluginAgent),
            Err(RegistryError::ReservedBuiltinCollision(_))
        ));
        assert!(matches!(
            reg.register_dynamic("claude-app", DynamicRuleKind::PluginAgent),
            Err(RegistryError::ReservedBuiltinCollision(_))
        ));
        assert!(matches!(
            reg.register_dynamic("Invalid-Upper", DynamicRuleKind::PluginAgent),
            Err(RegistryError::DynamicKindMismatch { .. })
        ));
        assert!(matches!(
            reg.register_dynamic("hermes#ok", DynamicRuleKind::OmpProfile),
            Err(RegistryError::DynamicKindMismatch { .. })
        ));
        let h = make_hermes_profile_id("work").unwrap();
        reg.register_dynamic(&h, DynamicRuleKind::HermesProfile).unwrap();
        assert!(matches!(
            reg.register_dynamic(&h, DynamicRuleKind::HermesProfile),
            Err(RegistryError::DuplicateAgentId(_))
        ));
        assert_eq!(reg.len(), 110);
        assert_eq!(reg.dynamic_rules().len(), 4);
    }

    #[test]
    fn mass_dynamic_generation_has_zero_collisions_across_109_builtins() {
        let mut reg = AgentRegistry::new();
        let mut total = 109usize;
        for i in 0..100 {
            let h = make_hermes_profile_id(&format!("prof-{i}")).unwrap();
            let o = make_omp_profile_id(&format!("prof-{i}")).unwrap();
            reg.register_dynamic(&h, DynamicRuleKind::HermesProfile).unwrap();
            reg.register_dynamic(&o, DynamicRuleKind::OmpProfile).unwrap();
            total += 2;
        }
        for (id, _) in BUILTIN_AGENT_ENTRIES.iter() {
            for distro in ["Ubuntu", "Debian", "Alpine"] {
                let w = make_wsl_agent_id(id, distro).unwrap();
                reg.register_dynamic(&w, DynamicRuleKind::WslDistroInstance).unwrap();
                total += 1;
            }
        }
        for i in 0..50 {
            let p = format!("ext.plugin-{i}");
            reg.register_dynamic(&p, DynamicRuleKind::PluginAgent).unwrap();
            total += 1;
        }
        assert_eq!(reg.len(), total);
        for (id, _) in BUILTIN_AGENT_ENTRIES.iter() {
            assert!(reg.contains(id), "内置 ID {id} 必须保留在注册表");
        }
        assert_eq!(reg.all_ids().len(), total);
    }

    #[test]
    fn classify_dynamic_shape_edge_cases() {
        assert_eq!(classify_dynamic_shape("claude"), Some(DynamicRuleKind::PluginAgent));
        assert_eq!(classify_dynamic_shape("my-plugin"), Some(DynamicRuleKind::PluginAgent));
        assert_eq!(classify_dynamic_shape("hermes#"), None);
        assert_eq!(classify_dynamic_shape("codex@wsl:"), None);
        assert_eq!(classify_dynamic_shape("omp#bad space"), None);
    }
}
