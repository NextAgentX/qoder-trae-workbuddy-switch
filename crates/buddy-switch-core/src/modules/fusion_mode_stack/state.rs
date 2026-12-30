//! `live-state.json`：这台设备上每个应用的客户端文件状态。
//!
//! 忠实移植上游 `src-tauri/src/mode/state.rs` 的全量 serde 结构：`LiveState`、`AppLiveState`、
//! `Mode`、`Contract`、`ModeState`、`Written`、`StackRoleTarget`、`StackRoleBindings`、
//! `StackState`、`Pending`/`PendingFile`/`PendingTarget`。字段名、`serde(rename_all)`、
//! `skip_serializing_if` 规则与上游逐字对齐；不认识的顶层字段经 `#[serde(flatten)]` 原样保留。

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// 状态文件版本号。对应上游 `STATE_VERSION`。
pub const STATE_VERSION: u32 = 1;

/// 解析状态 JSON 时的结构化错误（损坏 JSON / 版本不支持等）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateError {
    /// JSON 反序列化失败，附带上游 serde_json 消息。
    InvalidJson(String),
    /// 状态版本高于本内核支持的版本。
    UnsupportedVersion(u32),
}

impl std::fmt::Display for StateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StateError::InvalidJson(msg) => write!(f, "live-state.json 无法解析: {msg}"),
            StateError::UnsupportedVersion(version) => {
                write!(f, "live-state.json 版本 {version} 不受支持")
            }
        }
    }
}

impl std::error::Error for StateError {}

fn state_version() -> u32 {
    STATE_VERSION
}

/// 设备本地的全量状态：所有应用共用一份，读写要串行。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveState {
    #[serde(default = "state_version")]
    pub version: u32,
    #[serde(default)]
    pub apps: BTreeMap<String, AppLiveState>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for LiveState {
    fn default() -> Self {
        Self {
            version: STATE_VERSION,
            apps: BTreeMap::new(),
            extra: Map::new(),
        }
    }
}

impl LiveState {
    /// 从 JSON 字符串解析；损坏 JSON 返回 [`StateError::InvalidJson`]。
    /// 版本是否受支持用 [`Self::check_supported_version`] 单独判定（旧版本读到新版本写的
    /// 文件也要能解析、保留未知字段，见上游 `state.rs::load`）。
    pub fn from_json_str(text: &str) -> Result<Self, StateError> {
        serde_json::from_str(text).map_err(|err| StateError::InvalidJson(err.to_string()))
    }

    /// 版本高于本内核支持版本时报 [`StateError::UnsupportedVersion`]。
    pub fn check_supported_version(&self) -> Result<(), StateError> {
        if self.version > STATE_VERSION {
            Err(StateError::UnsupportedVersion(self.version))
        } else {
            Ok(())
        }
    }

    /// 序列化为 JSON 字符串（紧凑格式；落盘用 pretty 格式见 [`Self::to_json_pretty`]）。
    pub fn to_json_string(&self) -> Result<String, StateError> {
        serde_json::to_string(self).map_err(|err| StateError::InvalidJson(err.to_string()))
    }

    /// 序列化为 pretty JSON（与上游 `save` 的 `to_vec_pretty` 对齐）。
    pub fn to_json_pretty(&self) -> Result<String, StateError> {
        serde_json::to_string_pretty(self).map_err(|err| StateError::InvalidJson(err.to_string()))
    }

    /// 裁掉空应用条目（对应上游 `state::update` 的 `apps.retain(|_, app| !app.is_empty())`）。
    pub fn prune_empty(&mut self) {
        self.apps.retain(|_, app| !app.is_empty());
    }
}

/// 直连 / 代理两种模式。序列化小写（`direct`/`proxy`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Direct,
    Proxy,
}

/// 进入代理时写进客户端文件的契约。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Contract {
    pub version: u32,
    /// 契约内容的摘要：切换路由时摘要相同，客户端文件就不用动。
    pub key: String,
    /// 契约写进客户端的独有字段。退出代理时按它删除（值相同才删）：路由供应商的行之后可能
    /// 被编辑过，不能到时再按行重新计算。
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub exclusive: Map<String, Value>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// 一个应用的模式状态。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ModeState {
    /// 没有值：这台设备还没运行过有双模式的版本，启动时按旧版遗留的接管状态定下来。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    /// 客户端文件当前是否指向代理。退出 CC Switch 时分离、下次启动再接上。
    #[serde(default, skip_serializing_if = "is_false")]
    pub attached: bool,
    /// 代理模式下路由到的供应商。和直连指针互相独立，退出代理时保留。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_route: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract: Option<Contract>,
}

impl ModeState {
    pub fn is_proxy(&self) -> bool {
        self.mode == Some(Mode::Proxy)
    }

    /// 代理模式下路由到的就是 `id` 这家。
    pub fn routes_to(&self, id: &str) -> bool {
        self.is_proxy() && self.proxy_route.as_deref() == Some(id)
    }
}

/// CC Switch 上次写进客户端文件、切走时要按记录删掉的东西。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Written {
    /// Grok Build `config.toml` 里 CC Switch 写的 `[model."<名称>"]` 表。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tables: Vec<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Claude 聚合模式四档之一的模型绑定。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StackRoleTarget {
    pub provider_id: String,
    pub model_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StackRoleBindings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub haiku: Option<StackRoleTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sonnet: Option<StackRoleTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opus: Option<StackRoleTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fable: Option<StackRoleTarget>,
}

impl StackRoleBindings {
    pub fn is_empty(&self) -> bool {
        self.haiku.is_none()
            && self.sonnet.is_none()
            && self.opus.is_none()
            && self.fable.is_none()
    }
}

/// 代理模式的 Stack 模型：这些供应商的模型以带前缀的 id 发布给客户端，选中后请求直达那一家。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StackState {
    /// Stack 模式：代理模式下发布 Stack 模型、不做故障转移。只在代理模式下有意义。
    #[serde(default, skip_serializing_if = "is_false")]
    pub enabled: bool,
    /// 当前 Stack 里的供应商 id，按加入顺序。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<String>,
    /// key 登记簿：key → 供应商 id。一经分配永久归这家。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub keys: BTreeMap<String, String>,
    /// Claude 聚合模式下各档可选的已发布模型；缺省时跟随默认供应商的首个模型。
    #[serde(default, skip_serializing_if = "StackRoleBindings::is_empty")]
    pub role_bindings: StackRoleBindings,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl StackState {
    pub fn is_empty(&self) -> bool {
        !self.enabled
            && self.members.is_empty()
            && self.keys.is_empty()
            && self.role_bindings.is_empty()
            && self.extra.is_empty()
    }

    /// 这家在登记簿里的 key。
    pub fn key_of(&self, provider_id: &str) -> Option<&str> {
        self.keys
            .iter()
            .find(|(_, id)| id.as_str() == provider_id)
            .map(|(key, _)| key.as_str())
    }

    pub fn is_member(&self, provider_id: &str) -> bool {
        self.members.iter().any(|id| id == provider_id)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AppLiveState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub attached: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_route: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract: Option<Contract>,
    /// 没有值：这台设备上还没有新版写过这个应用的文件。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written: Option<Written>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<Pending>,
    #[serde(default, skip_serializing_if = "StackState::is_empty")]
    pub stack: StackState,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl AppLiveState {
    pub(crate) fn is_empty(&self) -> bool {
        self.pending.is_none()
            && self.written.is_none()
            && self.stack.is_empty()
            && self.mode_state() == ModeState::default()
            && self.extra.is_empty()
    }

    pub fn mode_state(&self) -> ModeState {
        ModeState {
            mode: self.mode,
            attached: self.attached,
            proxy_route: self.proxy_route.clone(),
            contract: self.contract.clone(),
        }
    }

    pub fn set_mode_state(&mut self, state: ModeState) {
        self.mode = state.mode;
        self.attached = state.attached;
        self.proxy_route = state.proxy_route;
        self.contract = state.contract;
    }
}

/// 操作名。用字符串而不是枚举，旧版本读到新版本写的操作名也能照常前滚或丢弃。
pub mod op {
    /// 切换供应商（会改指针）。
    pub const SWITCH: &str = "switch";
    /// 把当前供应商重新写进客户端文件（编辑、同步等）。
    pub const APPLY: &str = "apply";
    /// 进入代理模式：客户端文件写成代理契约。
    pub const ENTER: &str = "enter";
    /// 退出代理模式：客户端文件写回直连供应商。
    pub const EXIT: &str = "exit";
    /// 退出 CC Switch 时把客户端指回直连，模式不变。
    pub const DETACH: &str = "detach";
    /// 启动时把客户端重新指向代理。
    pub const ATTACH: &str = "attach";
    /// 代理模式下换路由（契约变了时同一操作里先改写客户端）。
    pub const ROUTE: &str = "route";
    /// 增删 Stack 模型（契约变了时同一操作里先改写客户端）。
    pub const STACK: &str = "stack";
    /// Codex 改用 CC Switch 生成的模型目录。
    pub const CATALOG: &str = "catalog";
}

/// 一次操作的写前意图。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    pub op: String,
    pub files: Vec<PendingFile>,
    #[serde(default)]
    pub target: PendingTarget,
    /// 已经开始发布：换进第一个文件之前记下，所以只要有文件发布过它就一定在。
    #[serde(default, skip_serializing_if = "is_false")]
    pub published: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingFile {
    pub path: PathBuf,
    /// 写前内容的 hash；`None` 表示写前文件不存在。
    pub pre: Option<String>,
    /// 写后内容的 hash；`None` 表示这个操作要删掉它。
    #[serde(default)]
    pub planned: Option<String>,
    /// 已写好写后内容、等着 rename 的临时文件；删文件时没有。
    #[serde(default)]
    pub staged: Option<PathBuf>,
}

/// 文件都写完之后要落定的状态。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PendingTarget {
    /// 直连指针：切换成功后当前供应商是谁。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pointer: Option<String>,
    /// 模式状态：有值时整体替换这个应用的 mode、attached、proxy_route、contract。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<ModeState>,
    /// 写入记录：有值时整体替换。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written: Option<Written>,
    /// Stack 模型：有值时整体替换这个应用的 `stack`（成员和登记簿一起）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack: Option<StackState>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl PendingTarget {
    /// 只改直连指针（`None` 表示不改）。
    pub fn pointer(pointer: Option<String>) -> Self {
        Self {
            pointer,
            ..Self::default()
        }
    }

    /// 只落定模式状态。
    pub fn mode(state: ModeState) -> Self {
        Self {
            state: Some(state),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn old_stack_state_defaults_to_no_role_bindings() {
        let old = json!({
            "enabled": true,
            "members": ["a"],
            "keys": { "a": "a" }
        });
        let stack: StackState = serde_json::from_value(old.clone()).unwrap();
        assert!(stack.role_bindings.is_empty());
        assert_eq!(serde_json::to_value(&stack).unwrap(), old);

        let mut updated = stack;
        updated.role_bindings.opus = Some(StackRoleTarget {
            provider_id: "a".into(),
            model_id: "ccs-claude-a--m".into(),
        });
        let roundtrip: StackState =
            serde_json::from_value(serde_json::to_value(&updated).unwrap()).unwrap();
        assert_eq!(roundtrip.role_bindings, updated.role_bindings);
        assert!(!updated.is_empty());
    }

    #[test]
    fn pending_round_trips_and_clears() {
        let mut state = LiveState::default();
        let pending = Pending {
            op: op::SWITCH.to_string(),
            files: vec![PendingFile {
                path: PathBuf::from("/tmp/settings.json"),
                pre: None,
                planned: Some("abc".to_string()),
                staged: Some(PathBuf::from("/tmp/settings.json.tmp.1")),
            }],
            target: PendingTarget::pointer(Some("p1".to_string())),
            published: false,
        };
        state
            .apps
            .entry("claude".to_string())
            .or_default()
            .pending = Some(pending.clone());
        assert_eq!(
            state.apps.get("claude").unwrap().pending,
            Some(pending.clone())
        );

        state.apps.entry("claude".to_string()).or_default().pending = None;
        state.prune_empty();
        let value = serde_json::to_value(&state).expect("serialize");
        let raw: Value = serde_json::from_value(value).unwrap();
        assert_eq!(raw, json!({"version": 1, "apps": {}}));
    }

    #[test]
    fn unknown_fields_survive_a_rewrite() {
        let text = r#"{"version": 2, "future": true, "apps": {"codex": {"mode": "proxy"}}}"#;
        let state = LiveState::from_json_str(text).unwrap();
        // 版本 2 高于本内核支持版本 1：按上游 fail-closed 语义报不支持。
        assert_eq!(state.version, 2);
        let restored: Value = serde_json::from_str(&state.to_json_string().unwrap()).unwrap();
        assert_eq!(restored["future"], json!(true));
        assert_eq!(
            restored["apps"]["codex"]["mode"],
            json!("proxy")
        );
    }

    #[test]
    fn corrupt_state_file_is_rejected() {
        assert!(matches!(
            LiveState::from_json_str("{ not json"),
            Err(StateError::InvalidJson(_))
        ));
        let future = LiveState::from_json_str(r#"{"version": 99}"#).unwrap();
        assert!(matches!(
            future.check_supported_version(),
            Err(StateError::UnsupportedVersion(99))
        ));
    }

    #[test]
    fn mode_serde_is_lowercase() {
        assert_eq!(serde_json::to_value(Mode::Direct).unwrap(), json!("direct"));
        assert_eq!(serde_json::to_value(Mode::Proxy).unwrap(), json!("proxy"));
        assert_eq!(
            serde_json::from_value::<Mode>(json!("direct")).unwrap(),
            Mode::Direct
        );
    }

    #[test]
    fn mode_state_helpers() {
        let mut state = ModeState::default();
        assert!(!state.is_proxy());
        state.mode = Some(Mode::Proxy);
        state.proxy_route = Some("a".to_string());
        assert!(state.is_proxy());
        assert!(state.routes_to("a"));
        assert!(!state.routes_to("b"));
    }

    #[test]
    fn contract_exclusive_skipped_when_empty() {
        let contract = Contract {
            version: 1,
            key: "k".to_string(),
            exclusive: Map::new(),
        };
        let value = serde_json::to_value(&contract).unwrap();
        assert!(value.get("exclusive").is_none());
    }

    #[test]
    fn role_target_uses_camel_case() {
        let target = StackRoleTarget {
            provider_id: "a".to_string(),
            model_id: "m".to_string(),
        };
        let value = serde_json::to_value(&target).unwrap();
        assert_eq!(value["providerId"], json!("a"));
        assert_eq!(value["modelId"], json!("m"));
    }

    #[test]
    fn app_state_extra_flattened() {
        let text = r#"{"mode":"direct","notes":"keep-me","stack":{"enabled":false}}"#;
        let app: AppLiveState = serde_json::from_str(text).unwrap();
        assert_eq!(app.extra.get("notes"), Some(&json!("keep-me")));
    }
}
