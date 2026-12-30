//! 备份包、Parts 选择器与恢复结果的数据模型（移植自上游
//! `internal/backup/backup.go` 的 `Bundle` / `Parts` / `Result` / `Usage`，
//! 以及 `internal/library/mcp.go` 的 `Server` / `Start`）。
//!
//! 序列化字段名严格对齐上游 JSON tag：`Result` 的字段在 Go 侧是
//! `json:",omitempty"`，因此序列化名保持 **PascalCase**（`SignIn`、`Plugins`、
//! `PluginErrors` …），不转成小写。

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// 插件清单条目（上游 `plugin.Entry`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginEntry {
    /// Spec 是添加时写的形式：npm 包名、git 仓库地址或文件/文件夹路径。
    #[serde(rename = "spec")]
    pub spec: String,
    /// Off 是用户关掉的插件。
    #[serde(rename = "off", skip_serializing_if = "Option::is_none")]
    pub off: Option<bool>,
    /// Options 交给插件作为第二个参数。
    #[serde(rename = "options", skip_serializing_if = "Option::is_none")]
    pub options: Option<serde_json::Value>,
    /// AutoUpdate 是用户自己的更新选择："on" / "off" / ""。
    #[serde(rename = "autoUpdate", skip_serializing_if = "Option::is_none")]
    pub auto_update: Option<String>,
    /// Kept 是用户保留的插件。
    #[serde(rename = "kept", skip_serializing_if = "Option::is_none")]
    pub kept: Option<bool>,
}

impl PluginEntry {
    pub fn new(spec: impl Into<String>) -> Self {
        Self {
            spec: spec.into(),
            off: None,
            options: None,
            auto_update: None,
            kept: None,
        }
    }
}

/// 网关 Key（上游 `access.Key`）。额外 JSON 字段以 `flatten` 保留，合并时不丢。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Key {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "name", skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(rename = "off", skip_serializing_if = "Option::is_none")]
    pub off: Option<bool>,
    /// LAN 标记：默认 Key 与旧版迁移标记。
    #[serde(rename = "lan", skip_serializing_if = "Option::is_none")]
    pub lan: Option<bool>,
    #[serde(rename = "secret", default, skip_serializing_if = "String::is_empty")]
    pub secret: String,
    #[serde(rename = "masked", skip_serializing_if = "Option::is_none")]
    pub masked: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl Key {
    pub fn lan(&self) -> bool {
        self.lan.unwrap_or(false)
    }
}

/// 账号分组（上游 `access.AccountGroup`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountGroup {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "name", skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// 服务提供商（移植自 `provider.Provider` 的精简子集，只保留恢复内核用到的字段）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Provider {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "name", skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(rename = "key", default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    /// 保存的其它账号（keys），只用于判断是否已有凭据。
    #[serde(rename = "keys", default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<KeyAccount>,
    #[serde(rename = "chat", skip_serializing_if = "Option::is_none")]
    pub chat: Option<String>,
    #[serde(rename = "responses", skip_serializing_if = "Option::is_none")]
    pub responses: Option<String>,
    #[serde(rename = "preset", skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(rename = "hidden", skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
    /// 本机已登录到该账号（移植自本机已存账号的判定）。
    #[serde(skip)]
    pub signed_in: bool,
}

impl Provider {
    /// 是否已有可用凭据（上游 `Provider.Ready` 的精简判定）。
    pub fn ready(&self) -> bool {
        !self.key.is_empty() || !self.keys.is_empty() || self.signed_in
    }

    /// OnlyPicks：只有模型选择与设置、没有自己的 endpoint 的订阅（上游 `OnlyPicks`）。
    pub fn only_picks(&self) -> bool {
        self.chat.as_deref().unwrap_or("").is_empty()
            && self.responses.as_deref().unwrap_or("").is_empty()
            && self.preset.as_deref().unwrap_or("").is_empty()
    }
}

/// 保存的其它账号（精简子集）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct KeyAccount {
    #[serde(rename = "key", default, skip_serializing_if = "String::is_empty")]
    pub key: String,
}

/// 订阅与插件的登录态（上游 `provider.SignIns`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct SignIns {
    #[serde(rename = "logins", default, skip_serializing_if = "Vec::is_empty")]
    pub logins: Vec<String>,
    #[serde(rename = "plugins", default, skip_serializing_if = "Vec::is_empty")]
    pub plugins: Vec<String>,
    #[serde(rename = "stay", default, skip_serializing_if = "Vec::is_empty")]
    pub stay: Vec<String>,
    #[serde(rename = "local", default, skip_serializing_if = "Vec::is_empty")]
    pub local: Vec<String>,
}

/// 用量历史（上游 `Usage`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Usage {
    #[serde(rename = "calls")]
    pub calls: i64,
    /// 已记录调用的标识（供去重；上游为 gzip 的 usage.jsonl，纯逻辑层不做解压）。
    #[serde(rename = "callIds", default, skip_serializing_if = "Vec::is_empty")]
    pub call_ids: Vec<String>,
}

/// 设置摘要（上游 `settings.Settings` 的精简子集：只带 LAN 默认 Key 相关字段）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct SettingsSummary {
    #[serde(rename = "lanKey", default, skip_serializing_if = "String::is_empty")]
    pub lan_key: String,
    #[serde(rename = "lanKeyID", default, skip_serializing_if = "String::is_empty")]
    pub lan_key_id: String,
}

/// 跨 OS 搬运的 MCP 服务器（上游 `library.Server`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Start {
    #[serde(rename = "command")]
    pub command: String,
    #[serde(rename = "args", default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(rename = "env", default, skip_serializing_if = "HashMap::is_empty")]
    pub env: HashMap<String, String>,
}

/// 一个 MCP 服务器：命令（stdio）或 URL（http/sse）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Server {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "transport", default)]
    pub transport: String,
    #[serde(rename = "command", default, skip_serializing_if = "String::is_empty")]
    pub command: String,
    #[serde(rename = "args", default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(rename = "env", default, skip_serializing_if = "HashMap::is_empty")]
    pub env: HashMap<String, String>,
    #[serde(rename = "url", default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(rename = "agents", default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<String>,
    /// Local 把服务器留在本机（上游 `Server.Local`），不随备份/同步携带。
    #[serde(rename = "local", default, skip_serializing_if = "Option::is_none")]
    pub local: Option<bool>,
    /// Shared 存同步过来的另一台机器的启动方式（上游 `Server.Shared`）。
    #[serde(rename = "shared", default, skip_serializing_if = "Option::is_none")]
    pub shared: Option<Box<Start>>,
}

impl Server {
    pub fn remote(&self) -> bool {
        self.transport == "http" || self.transport == "sse"
    }
}

/// 库包（上游 `library.Bundle` 的精简子集，只含跨 OS 搬运内核用到的部分）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct LibraryBundle {
    #[serde(rename = "mcp", default)]
    pub mcp: Vec<Server>,
    #[serde(rename = "icons", default, skip_serializing_if = "HashMap::is_empty")]
    pub icons: HashMap<String, String>,
    /// Without 是本包刻意不带的部分（`skills` / `mcp`）。
    #[serde(rename = "without", default, skip_serializing_if = "Vec::is_empty")]
    pub without: Vec<String>,
}

/// 备份包（上游 `Bundle`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Bundle {
    #[serde(rename = "version", default)]
    pub version: i64,
    #[serde(rename = "app", default, skip_serializing_if = "String::is_empty")]
    pub app: String,
    /// Keys 是整包凭据策略。
    #[serde(rename = "keys", default)]
    pub keys: bool,
    #[serde(rename = "providers", default, skip_serializing_if = "Vec::is_empty")]
    pub providers: Vec<Provider>,
    #[serde(rename = "gatewayKeys", default, skip_serializing_if = "Option::is_none")]
    pub gateway_keys: Option<Vec<Key>>,
    #[serde(rename = "accountGroups", default, skip_serializing_if = "Option::is_none")]
    pub account_groups: Option<Vec<AccountGroup>>,
    #[serde(rename = "settings", default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<SettingsSummary>,
    #[serde(rename = "profiles", default, skip_serializing_if = "HashMap::is_empty")]
    pub profiles: HashMap<String, serde_json::Value>,
    /// Agents 是每个 agent 的字段快照：`agent.id.field` → 值。
    #[serde(rename = "agents", default, skip_serializing_if = "HashMap::is_empty")]
    pub agents: HashMap<String, String>,
    #[serde(rename = "library", default, skip_serializing_if = "Option::is_none")]
    pub library: Option<LibraryBundle>,
    /// Plugins 是从 npm/git 装的插件；`None` 表示旧版/未带清单（Go nil），
    /// `Some(vec![])` 是带了清单但为空。
    #[serde(rename = "plugins", default, skip_serializing_if = "Option::is_none")]
    pub plugins: Option<Vec<PluginEntry>>,
    /// PluginsLeft 是从本机文件夹/文件添加、未进备份的插件名。
    #[serde(rename = "pluginsLeft", default, skip_serializing_if = "Vec::is_empty")]
    pub plugins_left: Vec<String>,
    #[serde(rename = "signIns", default, skip_serializing_if = "Option::is_none")]
    pub sign_ins: Option<SignIns>,
    #[serde(rename = "memory", default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<serde_json::Value>,
    #[serde(rename = "usage", default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    #[serde(rename = "agentFiles", default, skip_serializing_if = "Option::is_none")]
    pub agent_files: Option<serde_json::Value>,
    #[serde(rename = "order", default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    #[serde(rename = "groupOrder", default, skip_serializing_if = "Vec::is_empty")]
    pub group_order: Vec<String>,
}

/// Parts 选择哪些部分放回（上游 `Parts`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Parts {
    #[serde(rename = "providers", default = "default_true")]
    pub providers: bool,
    #[serde(rename = "settings", default = "default_true")]
    pub settings: bool,
    #[serde(rename = "profiles", default = "default_true")]
    pub profiles: bool,
    #[serde(rename = "agents", default = "default_true")]
    pub agents: bool,
    #[serde(rename = "library", default = "default_true")]
    pub library: bool,
    /// Plugins 是按 NewPlugins 命名字符串列出、要安装的插件。
    #[serde(rename = "plugins", default, skip_serializing_if = "Vec::is_empty")]
    pub plugins: Vec<String>,
    #[serde(rename = "signIns", default = "default_true")]
    pub sign_ins: bool,
    #[serde(rename = "memory", default = "default_true")]
    pub memory: bool,
    #[serde(rename = "usage", default = "default_true")]
    pub usage: bool,
    #[serde(rename = "agentFiles", default = "default_true")]
    pub agent_files: bool,
    /// KeepKeysHere：本机有、备份没有的网关 Key 留在旁边，不被替换（上游 `Parts.KeepKeysHere`）。
    #[serde(rename = "keepKeysHere", default)]
    pub keep_keys_here: bool,
    /// 库内 skills / mcp 是否保留（CLI `--no-skills` / `--no-mcp`）。
    #[serde(rename = "skills", default = "default_true")]
    pub skills: bool,
    #[serde(rename = "mcp", default = "default_true")]
    pub mcp: bool,
}

fn default_true() -> bool {
    true
}

impl Default for Parts {
    /// 上游 `All`：除插件按名选择外，每个部分都为 true。
    fn default() -> Self {
        Self {
            providers: true,
            settings: true,
            profiles: true,
            agents: true,
            library: true,
            plugins: Vec::new(),
            sign_ins: true,
            memory: true,
            usage: true,
            agent_files: true,
            keep_keys_here: false,
            skills: true,
            mcp: true,
        }
    }
}

/// SignIns 恢复结果（上游 `provider.SignInsResult` 精简子集）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct SignInsResult {
    #[serde(rename = "added", default)]
    pub added: i64,
    #[serde(rename = "updated", default)]
    pub updated: i64,
    #[serde(rename = "kept", default)]
    pub kept: i64,
}

/// 库问题（上游 `library.Problem` 精简子集）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct LibraryProblem {
    #[serde(rename = "agent", default, skip_serializing_if = "String::is_empty")]
    pub agent: String,
    #[serde(rename = "what", default, skip_serializing_if = "String::is_empty")]
    pub what: String,
    #[serde(rename = "error", default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

/// 恢复结果（上游 `Result`）。注意 Go 侧 `json:",omitempty"` 下序列化键名是
/// PascalCase 字段名，这里用 `rename` 逐一对齐。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Result {
    /// 新增 / 替换的提供商数量。
    #[serde(rename = "added", default)]
    pub added: i64,
    #[serde(rename = "replaced", default)]
    pub replaced: i64,
    /// 带过来却没有 Key、本机也没有的提供商。
    #[serde(rename = "needKey", default, skip_serializing_if = "Vec::is_empty")]
    pub need_key: Vec<String>,
    /// SignIn：设置随包带来、本机却没有账号登录的订阅。
    #[serde(rename = "SignIn", default, skip_serializing_if = "Option::is_none")]
    pub sign_in: Option<Vec<String>>,
    /// 为它安装的插件（NewPlugins 命名）。
    #[serde(rename = "Plugins", default, skip_serializing_if = "Option::is_none")]
    pub plugins: Option<Vec<String>>,
    #[serde(rename = "PluginErrors", default, skip_serializing_if = "Option::is_none")]
    pub plugin_errors: Option<HashMap<String, String>>,
    /// 备份里有、本机没有、但没被要求安装的插件。
    #[serde(rename = "PluginsSkipped", default, skip_serializing_if = "Option::is_none")]
    pub plugins_skipped: Option<Vec<String>>,
    /// 包说它没带、本机也没有的文件夹/文件插件。
    #[serde(rename = "PluginsLeft", default, skip_serializing_if = "Option::is_none")]
    pub plugins_left: Option<Vec<String>>,
    #[serde(rename = "Settings", default)]
    pub settings: bool,
    #[serde(rename = "Profiles", default)]
    pub profiles: i64,
    #[serde(rename = "Agents", default)]
    pub agents: i64,
    /// 未动的 agent 字段：该 agent 不在本机，或值写不进去。
    #[serde(rename = "Skipped", default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<String>,
    #[serde(rename = "Library", default)]
    pub library: bool,
    #[serde(rename = "Memory", default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<bool>,
    /// 新增到本机用量历史的调用条数；没请求或包没有则为 None。
    #[serde(rename = "Usage", default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<i64>,
    #[serde(rename = "LibraryProblems", default, skip_serializing_if = "Option::is_none")]
    pub library_problems: Option<Vec<LibraryProblem>>,
    #[serde(rename = "SignIns", default, skip_serializing_if = "Option::is_none")]
    pub sign_ins: Option<SignInsResult>,
    #[serde(rename = "SignInsLocked", default, skip_serializing_if = "Option::is_none")]
    pub sign_ins_locked: Option<bool>,
    #[serde(rename = "AgentFiles", default, skip_serializing_if = "Option::is_none")]
    pub agent_files: Option<serde_json::Value>,
}
