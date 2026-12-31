//! 统一网关的 API Key 存储（`~/.buddy-switch/gateway_unified_keys.json`）。
//!
//! # 与两个既有 Key 库的关系：**独立的第三份**
//!
//! WB（`gateway_keys.json`，键绑 region）与 Trae（`trae/api_gateway_keys.json`，键绑 variant）
//! 各持一份；统一入口**不复用它们**，理由有两条：
//!
//! 1. **语义不同**：前两者的归属是一个产品线内的域/程序位；统一入口的归属是
//!    **命名空间集合**（一把 Key 可同时授权 `wb-*` 与 `trae-*`，这是「合并入口」的全部意义）。
//! 2. **越权风险**：复用任何一份都会让「改统一入口的 Key」与「改那个产品线自己的 Key」
//!    互相影响 —— 用户在两处看到的是同一把 Key，却只有一处能改，排查时无法推理。
//!
//! ⇒ 老 Key **不能**用于统一入口（会 401）。这是有意的：三个入口的 Key 库互不牵连，
//! 关掉统一入口不影响任何既有客户端。
//!
//! # 与 WB 那份的三处差异（其余逐字同构，便于对照阅读）
//!
//! | 处 | WB | 统一入口 |
//! |:--|:--|:--|
//! | 归属 | `region: Region` | `namespaces: Vec<String>` + `biz_namespace: Option<String>` |
//! | 前缀 | `sk-wb-` | `sk-uni-` |
//! | `create` | 不会失败 | **会失败**（要校验命名空间在册、业务转发只能是 `wb-*`） |
//!
//! 其余（`sha256` 校验 + 前 4 / 后 4 位掩码、每次操作实时读盘、吊销可逆 / 删除只允许已吊销）
//! **逐条照搬** —— 这些是既有实现踩出来的，不重新发明。
//! ★ 2026-11-04：明文**不随创建落盘** —— 创建响应带明文，用户在面板里点「保存到本软件」
//!   才由 `save_plaintext` 写入 `plaintext` 字段（旧记录为 `None`，列表不显示眼睛）。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use buddy_switch_core::modules::config as core_config;

/* ★ issue #76：策略类型**直接复用** WorkBuddy 侧那一套（`crate::apikey`）。
四条产品线的 Key 策略语义完全相同，各定义一份必然漂移。 */
use crate::apikey::{
    key_taken_message, resolve_key_plaintext, KeyPolicy, QuotaMode, QuotaPeriod, QuotaUnit,
    ScopeMode,
};
use buddy_switch_core::modules::agent_wiring;
use buddy_switch_core::modules::gateway_namespace;
use buddy_switch_core::modules::gateway_sources;

use super::config::unified_keys_file;
use crate::apikey::{constant_time_eq, sha256_hex};

/// 统一网关 Key 的前缀（与 `sk-wb-` / `sk-trae-` 同族，一眼认出来源）。
pub const UNIFIED_KEY_PREFIX: &str = "sk-uni-";

/// 单条统一密钥记录。`plaintext` 仅在用户选择「保存到本软件」后有值，旧记录为 `None`。
///
/// ⚠️ **不加 `deny_unknown_fields`**：将来前端加了字段而宿主还没升级时，
/// 严格模式会让**整份台账解析失败** ⇒ 回落空表 ⇒ 用户的全部 Key「凭空消失」。
/// 未知字段原样保留，只忽略即可。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnifiedApiKeyRecord {
    /// 稳定标识。
    pub id: String,
    /// 用户起的名字。
    pub name: String,
    /// 前缀，如 `sk-uni-a1b2`（列表脱敏展示用）。
    pub prefix: String,
    /// 尾部 4 位（如 `9f3c`）—— 与 `prefix` 同为**非敏感**片段，
    /// 列表里显示成 `sk-uni-a1b2••••••••9f3c`，用户才能确认是哪一把。
    #[serde(default)]
    pub suffix: String,
    /// `sha256(hex)` of 完整明文。
    pub hash: String,
    /// 完整明文；旧记录缺字段时为 `None`。
    #[serde(default)]
    pub plaintext: Option<String>,
    /// ★ 授权使用的命名空间集合（空数组 ⇒ **无授权**，fail-closed，不等于「全开」）。
    #[serde(default)]
    pub namespaces: Vec<String>,
    /// 业务转发（`/biz/*path`）用哪个命名空间。仅 `wb-*` 合法；`None` ⇒ 该端点返回 400。
    ///
    /// 为什么落在 Key 上而不是请求头：业务转发的**真实调用方是客户端自身**，
    /// 它加不了自定义头（见 `UNIFIED-GATEWAY-ARCH.md` §4.5）。
    #[serde(default)]
    pub biz_namespace: Option<String>,
    /// 创建时间（毫秒）。
    pub created_at: i64,
    /// 吊销时间；`None` = 启用中。
    pub revoked_at: Option<i64>,
    /// 最近使用时间（60 秒节流写盘）。
    #[serde(default)]
    pub last_used_at: Option<i64>,
    /* ── 策略（issue #76）—— 与另三条产品线同形同义。
    ⚠️ 本台账已有**一维授权**（`namespaces` / `biz_namespace`）：那是「能访问哪些平台」，
    是**最外层**；这里是「账号范围 + 配额」，属于更内层。UI 顺序：
    命名空间 → 账号范围 → 配额（规范 §6.1）。 ── */
    #[serde(default)]
    pub quota_mode: QuotaMode,
    #[serde(default)]
    pub quota_limit: u64,
    #[serde(default)]
    pub quota_unit: QuotaUnit,
    #[serde(default)]
    pub quota_period: QuotaPeriod,
    #[serde(default)]
    pub scope_mode: ScopeMode,
    /// 允许访问的账号 uid（`scope_mode == Selected` 时有效；uid 空间按**目标产品线**解读）。
    #[serde(default)]
    pub scope_accounts: Vec<String>,
    #[serde(default)]
    pub scope_groups: Vec<String>,
    #[serde(default)]
    pub budget_usd_daily: Option<f64>,
    #[serde(default)]
    pub budget_usd_monthly: Option<f64>,
    #[serde(default)]
    pub concurrency: Option<u32>,
    /// 绑定的接入目标 id（`claude-code` / `codex` / `opencode` / `dsh`）；`None` ⇒ 通用 Key。
    ///
    /// 与 `namespaces`（能访问哪些平台）正交：这把 Key 预留给哪个 Agent 客户端使用。
    #[serde(default)]
    pub client: Option<String>,
    /// 模型方案：`primary`（主用）/ `backup`（备用）/ `default`（跟随默认）；`None` ⇒ 跟随默认。
    #[serde(default)]
    pub model_plan: Option<String>,
    /// 该客户端 Key 可用的模型清单（空 ⇒ 不限制）；模型方案映射的落点。
    #[serde(default)]
    pub models: Vec<String>,
    /// P5 模式化授权：`{sourceId}/{model}`、`{sourceId}/*` 或裸 `model`（支持 `*` 通配），与 `models` 取并集。
    #[serde(default)]
    pub model_patterns: Vec<String>,
    /// P5 模型别名：别名（或 `{sourceId}/别名`）→ 目标 `{sourceId}/{model}`；命中后按目标重新把关。
    #[serde(default, rename = "aliases")]
    pub model_aliases: std::collections::BTreeMap<String, String>,
    /// P5 多窗口 / 账号窗口预算（magpie Limit/More 对齐）；旧记录缺省为空。
    #[serde(default)]
    pub budget_windows: Vec<buddy_switch_core::modules::pricing::BudgetWindowLimit>,
    /// 过期时间（Unix 毫秒）；`None` = 永不过期。过期后鉴权返回 401 `key_expired`（移植 magpie
    /// `access/issue.go` 的 Key 过期语义，但不像 magpie 那样后台清理：记录保留，便于续期）。
    #[serde(default)]
    pub expires_at: Option<i64>,
    /// 只读 Key（移植 magpie `gateway/readonly.go`）：只允许读元数据端点（`/status`、`/v1/models`），
    /// 拒绝一切模型调用与业务转发。
    #[serde(default)]
    pub read_only: bool,
    /// 按 Key 路由（移植 magpie `access.Key.Routing`）：覆盖来源级 `upstream_routing` 的选号策略名
    /// （内置策略或已注册自定义策略）。`None` = 跟随来源 / 分组策略。
    #[serde(default)]
    pub routing: Option<String>,
}

/// Key 的访问约束（创建 / 更新共用）：过期时间与只读标记。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyAccessLimits {
    pub expires_at: Option<i64>,
    pub read_only: bool,
}

impl KeyAccessLimits {
    /// 校验过期时间：若设置，必须晚于当前时刻（不拒绝创建一把出生即过期的 Key）。
    pub fn validate(&self, now_ms: i64) -> Result<(), String> {
        if let Some(at) = self.expires_at {
            if at <= now_ms {
                return Err("过期时间必须晚于当前时间".to_string());
            }
        }
        Ok(())
    }
}

impl UnifiedApiKeyRecord {
    /// 是否处于启用态。
    pub fn is_active(&self) -> bool {
        self.revoked_at.is_none()
    }

    /// 是否已过有效期（`expires_at <= now_ms`）。
    pub fn is_expired(&self, now_ms: i64) -> bool {
        self.expires_at.map(|at| at <= now_ms).unwrap_or(false)
    }

    /// 该 Key 是否被授权使用某个命名空间（精确匹配；`namespaces` 含 `*` = 全部命名空间）。
    pub fn authorizes(&self, namespace: &str) -> bool {
        self.namespaces.iter().any(|id| id == "*" || id == namespace)
    }

    /// 列表视图（**不含 `hash`**，含可空 `plaintext`）。
    pub fn masked(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id,
            "name": self.name,
            "prefix": self.prefix,
            "suffix": self.suffix,
            "plaintext": self.plaintext,
            "namespaces": self.namespaces,
            "bizNamespace": self.biz_namespace,
            "createdAt": self.created_at,
            "revokedAt": self.revoked_at,
            "revoked": self.revoked_at.is_some(),
            "lastUsedAt": self.last_used_at,
            /* 策略七件套（issue #76）—— 与另三条产品线同形，前端共用一套构件。 */
            "quotaMode": self.quota_mode,
            "quotaLimit": self.quota_limit,
            "quotaUnit": self.quota_unit,
            "quotaPeriod": self.quota_period,
            "scopeMode": self.scope_mode,
            "scopeAccounts": self.scope_accounts,
            "scopeGroups": self.scope_groups,
            "budgetUsdDaily": self.budget_usd_daily,
            "budgetUsdMonthly": self.budget_usd_monthly,
            "concurrency": self.concurrency,
            "client": self.client,
            "modelPlan": self.model_plan,
            "models": self.models,
            "modelPatterns": self.model_patterns,
            "aliases": self.model_aliases,
            "budgetWindows": self.budget_windows,
            "expiresAt": self.expires_at,
            "readOnly": self.read_only,
            "expired": self.is_expired(core_config::now_ms()),
            "routing": self.routing,
        })
    }

    /// 取出策略部分（中继层只认策略，不认 hash / 明文 / 命名空间授权）。
    pub fn policy(&self) -> KeyPolicy {
        KeyPolicy {
            quota_mode: self.quota_mode,
            quota_limit: self.quota_limit,
            quota_unit: self.quota_unit,
            quota_period: self.quota_period,
            scope_mode: self.scope_mode,
            scope_accounts: self.scope_accounts.clone(),
            scope_groups: self.scope_groups.clone(),
            budget_usd_daily: self.budget_usd_daily,
            budget_usd_monthly: self.budget_usd_monthly,
            concurrency: self.concurrency,
            budget_windows: self.budget_windows.clone(),
        }
    }
}

/// 读写 `gateway_unified_keys.json` 的 Key 存储。
///
/// 与 WB 那份一样**每次操作都读盘、无进程内缓存** —— 宿主的管理面与独立监听是两份实例，
/// 缓存会让「刚创建的 Key」在另一份里看不见。
pub struct UnifiedApiKeyStore {
    path: PathBuf,
}

impl Default for UnifiedApiKeyStore {
    fn default() -> Self {
        Self::new(unified_keys_file())
    }
}

impl UnifiedApiKeyStore {
    /// 使用指定文件（便于测试）。
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    fn load(&self) -> Vec<UnifiedApiKeyRecord> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => serde_json::from_str::<Vec<UnifiedApiKeyRecord>>(&text).unwrap_or_default(),
            Err(_) => Vec::new(),
        }
    }

    fn save(&self, records: &[UnifiedApiKeyRecord]) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let content = serde_json::to_string_pretty(records).map_err(|error| error.to_string())?;
        core_config::atomic_write(&self.path, &content).map_err(|error| error.to_string())
    }

    /// 校验一份授权集（创建与修改共用，**唯一判断点**）。
    ///
    /// 规则：
    /// - 每个 id 必须**在册**（拼错的 id 静默丢弃 = 用户「加了却没生效」，故明确报错）；
    /// - 至少一条（空授权集的 Key 能创建出来，但什么都调不动 —— 是纯粹的坑）；
    /// - `biz_namespace` 若有，必须**同时**在本 Key 的授权集内、且是 **WorkBuddy** 命名空间
    ///   （业务转发只有 WB 有这条通道；Trae 业务域不可配）。
    pub fn validate_authorization(
        namespaces: &[String],
        biz_namespace: Option<&str>,
    ) -> Result<(), String> {
        if namespaces.is_empty() {
            return Err("至少要授权一个命名空间".to_string());
        }
        for id in namespaces {
            if id == "*" {
                continue;
            }
            if gateway_namespace::parse(id).is_none() && gateway_sources::resolve(id).is_none() {
                return Err(format!(
                    "命名空间「{id}」不在册。当前在册：{}",
                    super::config::known_ids().join(" / ")
                ));
            }
        }
        if let Some(biz) = biz_namespace {
            let spec = gateway_namespace::parse(biz).ok_or_else(|| {
                format!(
                    "业务转发命名空间「{biz}」不在册。当前在册：{}",
                    super::config::known_ids().join(" / ")
                )
            })?;
            if !namespaces.iter().any(|id| id == "*" || id == biz) {
                return Err(format!(
                    "业务转发命名空间「{biz}」必须也在本 Key 的授权集内"
                ));
            }
            if gateway_namespace::wb_region_of(spec).is_none() {
                return Err(format!(
                    "业务转发命名空间「{biz}」不是 WorkBuddy 命名空间 —— 业务转发只有 WorkBuddy 有这条通道"
                ));
            }
        }
        Ok(())
    }

    /// 校验客户端绑定（创建与改绑共用，**唯一判断点**）。
    ///
    /// - `client` 若有，必须是在册接入目标 id；
    /// - `model_plan` 若有，必须是 `primary` / `backup` / `default`；
    /// - `models` 不得含空值。
    pub fn validate_client_binding(
        client: Option<&str>,
        model_plan: Option<&str>,
        models: &[String],
    ) -> Result<(), String> {
        if let Some(client) = client {
            if !agent_wiring::TARGETS.iter().any(|spec| spec.id == client) {
                return Err(format!("未知的接入客户端：{client}"));
            }
        }
        if let Some(plan) = model_plan {
            if !matches!(plan, "primary" | "backup" | "default") {
                return Err(format!(
                    "模型方案必须是 primary / backup / default，收到：{plan}"
                ));
            }
        }
        if models.iter().any(|model| model.trim().is_empty()) {
            return Err("模型清单不能含空值".to_string());
        }
        Ok(())
    }

    /// P5：校验模型模式（`{sourceId}/{model}`、`{sourceId}/*`、裸模型或 `*`）。
    pub fn validate_model_patterns(patterns: &[String]) -> Result<(), String> {
        for raw in patterns {
            let pattern = raw.trim();
            if pattern.is_empty() {
                return Err("模型模式不能包含空值".to_string());
            }
            if pattern == "*" {
                continue;
            }
            crate::model_binding::validate_model_pattern_regex(pattern)?;
            let (source, model) = match pattern.split_once('/') {
                Some((source, model)) => (source.trim(), model.trim()),
                None => ("", pattern),
            };
            if source == "group" || source == "auto" {
                if model.is_empty() {
                    return Err(format!("模型模式 `{pattern}` 缺少模型名"));
                }
                continue;
            }
            if source == "re" {
                // 兼容旧写法 `re/<expr>`？拒绝并提示标准 `re:<expr>`。
                return Err(format!(
                    "模型模式 `{pattern}` 的正则写法应为 `re:<正则>` 或 `{{sourceId}}/re:<正则>`"
                ));
            }
            if model.is_empty() {
                return Err(format!("模型模式 `{pattern}` 缺少模型名"));
            }
            crate::model_binding::validate_model_pattern_regex(pattern)?;
        }
        Ok(())
    }

    /// P5：校验多窗口预算（金额必须有限且 > 0；账号维度非空；定长周期自洽；每 Key ≤3 条且不重复）。
    pub fn validate_budget_windows(
        windows: &[buddy_switch_core::modules::pricing::BudgetWindowLimit],
    ) -> Result<(), String> {
        if windows.len() > buddy_switch_core::modules::pricing::MAX_BUDGET_WINDOWS {
            return Err(format!(
                "每把 Key 最多 {} 条窗口预算，收到 {} 条",
                buddy_switch_core::modules::pricing::MAX_BUDGET_WINDOWS,
                windows.len()
            ));
        }
        for (index, limit) in windows.iter().enumerate() {
            limit.validate()?;
            if windows[..index].iter().any(|prev| prev.same_window(limit)) {
                return Err(format!(
                    "窗口预算重复：`{}`/`{}`（账号 {}）",
                    limit.window.as_str(),
                    limit.metric.as_str(),
                    limit.account.as_deref().unwrap_or("*")
                ));
            }
        }
        Ok(())
    }

    /// P5：校验模型别名：别名非空、目标为 `{sourceId}/{model}`、不得自指或链式别名。
    pub fn validate_model_aliases(
        aliases: &std::collections::BTreeMap<String, String>,
    ) -> Result<(), String> {
        for (alias, target) in aliases {
            let alias = alias.trim();
            let target = target.trim();
            if alias.is_empty() || target.is_empty() {
                return Err("模型名不能为空".to_string());
            }
            if alias == target {
                return Err(format!("模型「{alias}」不能指向自身"));
            }
            if !target.contains('/') {
                return Err(format!(
                    "别名 `{alias}` 的目标必须是 `{{命名空间}}/{{模型}}`，收到 `{target}`"
                ));
            }
            if aliases.contains_key(target) {
                return Err(format!("模型「{alias}」的目标不能是另一个别名"));
            }
        }
        Ok(())
    }

    /// 生成 Key：明文 `sk-uni-` + 32 位 hex；返回 (记录, 明文)。
    /// 保留三参签名 ⇒ 存量调用点零改动（等价于「不自定义密钥、不绑客户端」）。
    pub fn create(
        &self,
        name: String,
        namespaces: Vec<String>,
        biz_namespace: Option<String>,
    ) -> Result<(UnifiedApiKeyRecord, String), String> {
        self.create_with_binding(
            name,
            namespaces,
            biz_namespace,
            None,
            None,
            None,
            Vec::new(),
        )
    }

    /// 自定义密钥的**创建前查重**（与另三条产品线同一规则）：`sha256(明文)` 不得与台账里
    /// 任何一条记录相同；已吊销的记录也算占用 —— 正确动作是 [`Self::restore`]。
    pub fn ensure_custom_key_available(&self, custom_key: Option<&str>) -> Result<(), String> {
        let Some(raw) = custom_key else {
            return Ok(());
        };
        let plaintext = raw.trim();
        if plaintext.is_empty() {
            return Ok(());
        }
        let hash = sha256_hex(plaintext);
        match self.load().iter().find(|record| record.hash == hash) {
            Some(existing) => Err(key_taken_message(
                &existing.name,
                existing.revoked_at.is_some(),
            )),
            None => Ok(()),
        }
    }

    /// 生成 / 接收 Key；返回 (记录, 明文)。
    ///
    /// `custom_key` 非空 ⇒ 原样使用该密钥；为空 ⇒ 按原规则生成。
    /// 客户端绑定 / 模型方案 / 模型清单留空 ⇒ 通用 Key（等价改造前行为）。
    ///
    /// 与 WB 那份不同，本方法**会失败**（授权集不合法 / 自定义密钥重复 / 绑定不合法）——
    /// 故先校验再落盘，避免「创建成功但一把废 Key」。各项校验都在写盘之前，顺序无关。
    ///
    /// ★ 2026-11-04：**创建时不落盘明文**（`plaintext: None`），
    ///   改由用户点「保存到本软件」时走 [`Self::save_plaintext`]。
    pub fn create_with_key(
        &self,
        name: String,
        namespaces: Vec<String>,
        biz_namespace: Option<String>,
        custom_key: Option<String>,
    ) -> Result<(UnifiedApiKeyRecord, String), String> {
        self.create_with_binding(
            name,
            namespaces,
            biz_namespace,
            custom_key,
            None,
            None,
            Vec::new(),
        )
    }

    /// 生成 / 接收 Key，并带上客户端绑定（D3：每客户端独立 Key + 模型方案）。
    #[allow(clippy::too_many_arguments)]
    pub fn create_with_binding(
        &self,
        name: String,
        namespaces: Vec<String>,
        biz_namespace: Option<String>,
        custom_key: Option<String>,
        client: Option<String>,
        model_plan: Option<String>,
        models: Vec<String>,
    ) -> Result<(UnifiedApiKeyRecord, String), String> {
        self.create_with_binding_ext(
            name,
            namespaces,
            biz_namespace,
            custom_key,
            client,
            model_plan,
            models,
            Vec::new(),
            std::collections::BTreeMap::new(),
            Vec::new(),
        )
    }

    /// P5：创建 Key 并附带模式化授权（`model_patterns`）与模型别名（`aliases`）。
    ///
    /// 保留十参签名 ⇒ 存量调用点零改动（等价于「永不过期 + 非只读」）。
    #[allow(clippy::too_many_arguments)]
    pub fn create_with_binding_ext(
        &self,
        name: String,
        namespaces: Vec<String>,
        biz_namespace: Option<String>,
        custom_key: Option<String>,
        client: Option<String>,
        model_plan: Option<String>,
        models: Vec<String>,
        model_patterns: Vec<String>,
        model_aliases: std::collections::BTreeMap<String, String>,
        budget_windows: Vec<buddy_switch_core::modules::pricing::BudgetWindowLimit>,
    ) -> Result<(UnifiedApiKeyRecord, String), String> {
        self.create_with_binding_ext_limits(
            name,
            namespaces,
            biz_namespace,
            custom_key,
            client,
            model_plan,
            models,
            model_patterns,
            model_aliases,
            budget_windows,
            KeyAccessLimits::default(),
        )
    }

    /// 创建 Key 并附带访问约束（过期时间 / 只读标记；`expires_at` 需晚于当前时间）。
    #[allow(clippy::too_many_arguments)]
    pub fn create_with_binding_ext_limits(
        &self,
        name: String,
        namespaces: Vec<String>,
        biz_namespace: Option<String>,
        custom_key: Option<String>,
        client: Option<String>,
        model_plan: Option<String>,
        models: Vec<String>,
        model_patterns: Vec<String>,
        model_aliases: std::collections::BTreeMap<String, String>,
        budget_windows: Vec<buddy_switch_core::modules::pricing::BudgetWindowLimit>,
        limits: KeyAccessLimits,
    ) -> Result<(UnifiedApiKeyRecord, String), String> {
        self.ensure_custom_key_available(custom_key.as_deref())?;
        Self::validate_authorization(&namespaces, biz_namespace.as_deref())?;
        Self::validate_client_binding(client.as_deref(), model_plan.as_deref(), &models)?;
        Self::validate_model_patterns(&model_patterns)?;
        Self::validate_model_aliases(&model_aliases)?;
        Self::validate_budget_windows(&budget_windows)?;
        limits.validate(core_config::now_ms())?;
        let (plaintext, prefix, suffix) = resolve_key_plaintext(
            custom_key,
            || format!("{UNIFIED_KEY_PREFIX}{}", uuid::Uuid::new_v4().simple()),
            UNIFIED_KEY_PREFIX,
        );
        let record = UnifiedApiKeyRecord {
            id: uuid::Uuid::new_v4().to_string(),
            name,
            prefix,
            suffix,
            hash: sha256_hex(&plaintext),
            plaintext: None,
            namespaces,
            biz_namespace,
            created_at: core_config::now_ms(),
            revoked_at: None,
            last_used_at: None,
            // 策略默认值：不限额 + 全部账号（= 改造前行为；命名空间授权仍在 namespaces 里）。
            quota_mode: QuotaMode::Unlimited,
            quota_limit: 0,
            quota_unit: QuotaUnit::Token,
            quota_period: QuotaPeriod::None,
            scope_mode: ScopeMode::All,
            scope_accounts: Vec::new(),
            scope_groups: Vec::new(),
            budget_usd_daily: None,
            budget_usd_monthly: None,
            concurrency: None,
            client,
            model_plan,
            models,
            model_patterns,
            model_aliases,
            budget_windows,
            expires_at: limits.expires_at,
            read_only: limits.read_only,
            routing: None,
        };
        let mut records = self.load();
        records.push(record.clone());
        self.save(&records)?;
        Ok((record, plaintext))
    }

    /// 把「本次创建返回的明文」写入台账（用户点「保存到本软件」才走这里）。
    ///
    /// 与另三条产品线同一规则：id 必须存在、`sha256(明文)` 必须等于 `hash`、已有明文幂等不覆盖。
    pub fn save_plaintext(&self, id: &str, plaintext: &str) -> Result<(), String> {
        let plaintext = plaintext.trim();
        if plaintext.is_empty() {
            return Err("明文为空".to_string());
        }
        let digest = sha256_hex(plaintext);
        let mut records = self.load();
        let mut found = false;
        for record in records.iter_mut() {
            if record.id != id {
                continue;
            }
            found = true;
            if record.plaintext.is_some() {
                return Ok(());
            }
            if !constant_time_eq(record.hash.as_bytes(), digest.as_bytes()) {
                return Err("明文与该密钥不匹配".to_string());
            }
            record.plaintext = Some(plaintext.to_string());
            break;
        }
        if !found {
            return Err("API Key 不存在".to_string());
        }
        self.save(&records)
    }

    /// 改绑客户端 / 模型方案 / 模型清单；不动 hash、命名空间授权、策略与明文台账。
    pub fn update_client_binding(
        &self,
        id: &str,
        client: Option<String>,
        model_plan: Option<String>,
        models: Vec<String>,
    ) -> Result<(), String> {
        self.update_client_binding_ext(
            id,
            client,
            model_plan,
            models,
            Vec::new(),
            std::collections::BTreeMap::new(),
            None,
        )
    }

    /// P5：改绑模型清单，并同步模式化授权与别名；`budget_windows: Some` 时一并替换窗口预算
    /// （`None` = 保持原窗口不动，避免「只改模型」意外清空限额）。
    pub fn update_client_binding_ext(
        &self,
        id: &str,
        client: Option<String>,
        model_plan: Option<String>,
        models: Vec<String>,
        model_patterns: Vec<String>,
        model_aliases: std::collections::BTreeMap<String, String>,
        budget_windows: Option<Vec<buddy_switch_core::modules::pricing::BudgetWindowLimit>>,
    ) -> Result<(), String> {
        Self::validate_client_binding(client.as_deref(), model_plan.as_deref(), &models)?;
        Self::validate_model_patterns(&model_patterns)?;
        Self::validate_model_aliases(&model_aliases)?;
        if let Some(windows) = &budget_windows {
            Self::validate_budget_windows(windows)?;
        }
        let mut records = self.load();
        let mut found = false;
        for record in records.iter_mut() {
            if record.id != id {
                continue;
            }
            found = true;
            record.client = client;
            record.model_plan = model_plan;
            record.models = models;
            record.model_patterns = model_patterns;
            record.model_aliases = model_aliases;
            if let Some(windows) = budget_windows.clone() {
                record.budget_windows = windows;
            }
            break;
        }
        if !found {
            return Err("API Key 不存在".to_string());
        }
        self.save(&records)
    }

    /// 列出绑定到指定接入客户端的 Key（已吊销与否由调用方筛）。
    pub fn list_for_client(&self, client: &str) -> Vec<UnifiedApiKeyRecord> {
        self.load()
            .into_iter()
            .filter(|record| record.client.as_deref() == Some(client))
            .collect()
    }

    /// 常量时间比较哈希；无效 / 不存在 / **已吊销** 一律 `None`。
    pub fn verify(&self, presented: &str) -> Option<UnifiedApiKeyRecord> {
        let presented = presented.trim();
        if presented.is_empty() {
            return None;
        }
        let digest = sha256_hex(presented);
        for record in self.load() {
            if constant_time_eq(record.hash.as_bytes(), digest.as_bytes()) {
                if !record.is_active() {
                    return None;
                }
                return Some(record);
            }
        }
        None
    }

    /// 更新最近使用时间（60 秒节流，避免每个请求都写盘）。
    pub fn touch(&self, id: &str) {
        let mut records = self.load();
        let now = core_config::now_ms();
        let mut changed = false;
        for record in records.iter_mut() {
            if record.id == id {
                let stale = record
                    .last_used_at
                    .map(|last| now - last > 60_000)
                    .unwrap_or(true);
                if stale {
                    record.last_used_at = Some(now);
                    changed = true;
                }
                break;
            }
        }
        if changed {
            let _ = self.save(&records);
        }
    }

    /// 吊销（置 `revoked_at`，**不物理删除** —— 恢复是同一把 Key，客户端无需改配置）。
    /// 更新策略（配额 + 账号范围）。**不动** id / hash / 吊销态 / **命名空间授权**。
    ///
    /// ★ 命名空间不在这里改：它是「能访问哪些平台」，与配额是**两个维度**，
    /// 混进同一个更新入口会让「只改配额」的调用意外清掉授权。
    pub fn update_policy(&self, id: &str, policy: KeyPolicy) -> Result<(), String> {
        Self::validate_budget_windows(&policy.budget_windows)?;
        let policy = policy.normalized()?;
        let mut records = self.load();
        let mut found = false;
        for record in records.iter_mut() {
            if record.id == id {
                record.quota_mode = policy.quota_mode;
                record.quota_limit = policy.quota_limit;
                record.quota_unit = policy.quota_unit;
                record.quota_period = policy.quota_period;
                record.scope_mode = policy.scope_mode;
                record.scope_accounts = policy.scope_accounts;
                record.scope_groups = policy.scope_groups;
                record.budget_usd_daily = policy.budget_usd_daily;
                record.budget_usd_monthly = policy.budget_usd_monthly;
                record.concurrency = policy.concurrency;
                record.budget_windows = policy.budget_windows.clone();
                found = true;
                break;
            }
        }
        if !found {
            return Err("API Key 不存在".to_string());
        }
        self.save(&records)
    }

    /// 更新某把 Key 的**命名空间授权**（`namespaces` + `biz_namespace`）。
    ///
    /// ## 为什么单独一个入口（不并进 `update_policy`）
    ///
    /// 命名空间是「能访问哪些平台」，配额 / 账号范围是「能用多少、用哪些账号」——
    /// 两个维度。并进去的后果：任何「只改配额」的调用都要连带回写一份命名空间，
    /// 前端漏传就会**悄悄清空授权**（`update_policy` 的注释已经写明这个坑）。
    ///
    /// ## 为什么要能改（此前不能，只能吊销重建）
    ///
    /// 授权集在**创建时冻结**：之后给统一网关新启用一个命名空间（如 Qoder 接入后加
    /// `qoder-global`），存量 Key 无法补授权 —— 客户端清单里永远刷不出那段，
    /// 用户只能新建一把 Key 再改所有客户端配置。本方法让原 Key 原地扩权 / 缩权。
    ///
    /// 校验与创建**同一份**（[`Self::validate_authorization`]）：空集 / 不在册 /
    /// 业务转发非 WB 或不在授权集内 一律拒绝，且**落盘前**校验（不留半改状态）。
    /// 不改 id / hash / 明文 / 吊销态 / 策略。
    pub fn update_authorization(
        &self,
        id: &str,
        namespaces: Vec<String>,
        biz_namespace: Option<String>,
    ) -> Result<(), String> {
        Self::validate_authorization(&namespaces, biz_namespace.as_deref())?;
        let mut records = self.load();
        let mut found = false;
        for record in records.iter_mut() {
            if record.id == id {
                record.namespaces = namespaces;
                record.biz_namespace = biz_namespace;
                found = true;
                break;
            }
        }
        if !found {
            return Err("API Key 不存在".to_string());
        }
        self.save(&records)
    }

    /// 校验并归一「按 Key 路由」策略名（移植 magpie `CleanRouting`）。
    ///
    /// - 空 / `follow` / `group` / `default` ⇒ `None`（跟随来源策略）；
    /// - 内置策略（含别名）或已注册自定义策略 ⇒ 归一成小写名字；
    /// - 其余（含 `smart` —— 本仓没有 magpie 的组内 smart 语义）明确拒绝，不静默回落。
    pub fn validate_routing(raw: Option<&str>) -> Result<Option<String>, String> {
        let value = raw.unwrap_or("").trim().to_ascii_lowercase();
        if matches!(value.as_str(), "" | "follow" | "group" | "default") {
            return Ok(None);
        }
        // `RoutingStrategy::parse` 覆盖内置规范名 / 别名与已注册自定义策略；未注册回落 None。
        if crate::sources::routing::RoutingStrategy::parse(Some(&value)).is_some() {
            return Ok(Some(value));
        }
        Err(format!(
            "routing 策略名不受支持：{raw:?}（留空跟随来源；可选内置 {} 或已注册自定义策略名）",
            crate::sources::routing::SUPPORTED_ROUTINGS.join(" / ")
        ))
    }

    /// 更新某把 Key 的**按 Key 路由**（覆盖来源级选号策略）。不动其它任何字段。
    pub fn update_routing(&self, id: &str, routing: Option<String>) -> Result<(), String> {
        let normalized = Self::validate_routing(routing.as_deref())?;
        let mut records = self.load();
        let mut found = false;
        for record in records.iter_mut() {
            if record.id == id {
                record.routing = normalized;
                found = true;
                break;
            }
        }
        if !found {
            return Err("API Key 不存在".to_string());
        }
        self.save(&records)
    }

    /// 更新某把 Key 的访问约束（过期时间 / 只读标记；移植 magpie `Key expires` + `readOnly`）。
    ///
    /// 独立入口（不并进 `update_policy` / `update_authorization`）：这两个维度分别是
    /// 「这把 Key 何时失效、是否只读」，与配额策略、命名空间授权正交，混在一起会导致
    /// 「只续期」意外覆盖策略 / 授权。
    /// 校验：`expires_at` 若设置必须晚于当前时间；不改 id / hash / 明文 / 吊销态 / 其它字段。
    pub fn update_access(
        &self,
        id: &str,
        limits: KeyAccessLimits,
    ) -> Result<(), String> {
        limits.validate(core_config::now_ms())?;
        let mut records = self.load();
        let mut found = false;
        for record in records.iter_mut() {
            if record.id == id {
                record.expires_at = limits.expires_at;
                record.read_only = limits.read_only;
                found = true;
                break;
            }
        }
        if !found {
            return Err("API Key 不存在".to_string());
        }
        self.save(&records)
    }

    pub fn revoke(&self, id: &str) -> Result<(), String> {
        let mut records = self.load();
        if !records.iter().any(|record| record.id == id) {
            return Err("密钥不存在".to_string());
        }
        for record in records.iter_mut() {
            if record.id == id {
                record.revoked_at = Some(core_config::now_ms());
                break;
            }
        }
        self.save(&records)
    }

    /// 撤销吊销（清 `revoked_at` ⇒ 同一把 Key **重新可用**）。
    ///
    /// 与 [`Self::delete`] 同构但方向相反：**只接受已吊销的** Key ——
    /// 对一把本来就能用的 Key「恢复」是空操作，静默成功会让用户以为它曾被吊销过。
    ///
    /// 恢复的判据看**行为**（`verify` 重新通过），不是看字段被清。
    pub fn restore(&self, id: &str) -> Result<(), String> {
        let mut records = self.load();
        match records.iter().find(|record| record.id == id) {
            None => return Err("密钥不存在".to_string()),
            Some(record) if record.is_active() => return Err("该密钥未吊销，无需恢复".to_string()),
            Some(_) => {}
        }
        for record in records.iter_mut() {
            if record.id == id {
                record.revoked_at = None;
                break;
            }
        }
        self.save(&records)
    }

    /// 物理删除（**仅允许删除已吊销的** Key）。
    pub fn delete(&self, id: &str) -> Result<(), String> {
        let mut records = self.load();
        let before = records.len();
        match records.iter().find(|record| record.id == id) {
            None => return Err("密钥不存在".to_string()),
            Some(record) if record.is_active() => return Err("请先吊销该密钥再删除".to_string()),
            Some(_) => {}
        }
        records.retain(|record| record.id != id);
        debug_assert!(records.len() < before);
        self.save(&records)
    }

    /// 列出全部 Key（含已吊销）。
    pub fn list(&self) -> Vec<UnifiedApiKeyRecord> {
        self.load()
    }

    /// 吊销前的**防自锁**检查：吊销这一把后是否还剩至少一把可用。
    /// 见 WB 侧同名方法的完整说明。
    pub fn would_lock_out(&self, id: &str) -> bool {
        let records = self.load();
        let target_is_live = records
            .iter()
            .any(|record| record.id == id && record.revoked_at.is_none());
        if !target_is_live {
            return false;
        }
        !records
            .iter()
            .any(|record| record.id != id && record.revoked_at.is_none())
    }

    /// 存储文件路径（测试与诊断用）。
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_store() -> (UnifiedApiKeyStore, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-unified-keys-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        (UnifiedApiKeyStore::new(dir.join("keys.json")), dir)
    }

    fn all_four() -> Vec<String> {
        vec![
            "wb-cn".into(),
            "wb-global".into(),
            "trae-cn".into(),
            "trae-global".into(),
        ]
    }

    /// Key expires / readOnly：创建落盘、masked 暴露、过期校验、update_access 可改且不碰其它字段。
    #[test]
    fn access_limits_validate_and_update_without_touching_other_fields() {
        let (store, _dir) = temp_store();
        let now = buddy_switch_core::modules::config::now_ms();
        let (record, _) = store
            .create_with_binding_ext_limits(
                "只读".into(),
                all_four(),
                None,
                Some("uni-access-key-0001".into()),
                None,
                None,
                Vec::new(),
                Vec::new(),
                std::collections::BTreeMap::new(),
                Vec::new(),
                KeyAccessLimits {
                    expires_at: Some(now + 60_000),
                    read_only: true,
                },
            )
            .expect("创建带访问限制的 Key");
        assert!(record.read_only);
        assert_eq!(record.expires_at, Some(now + 60_000));
        let masked = record.masked();
        assert_eq!(masked["readOnly"], true);
        assert_eq!(masked["expired"], false);
        assert_eq!(masked["expiresAt"], now + 60_000);

        // 出生即过期 ⇒ 拒绝且不落盘。
        let count_before = store.list().len();
        let error = store
            .create_with_binding_ext_limits(
                "过期".into(),
                all_four(),
                None,
                None,
                None,
                None,
                Vec::new(),
                Vec::new(),
                std::collections::BTreeMap::new(),
                Vec::new(),
                KeyAccessLimits {
                    expires_at: Some(now - 1),
                    read_only: false,
                },
            )
            .expect_err("过期时间必须晚于当前时间");
        assert!(error.contains("晚于当前时间"), "{error}");
        assert_eq!(store.list().len(), count_before, "被拒时不得落盘");

        // update_access：清过期 + 取消只读，不动命名空间 / hash / 明文。
        store
            .update_access(
                &record.id,
                KeyAccessLimits {
                    expires_at: None,
                    read_only: false,
                },
            )
            .expect("更新访问限制");
        let listed = store
            .list()
            .into_iter()
            .find(|item| item.id == record.id)
            .expect("记录仍在");
        assert!(!listed.read_only);
        assert_eq!(listed.expires_at, None);
        assert_eq!(listed.hash, record.hash);
        assert_eq!(listed.namespaces, record.namespaces);
        // 明文仍可通过原明文校验（verify 仍认这把 Key）。
        assert!(store.verify("uni-access-key-0001").is_some());

        // 非法过期时间 / 不存在的 id 一律拒绝。
        assert!(store
            .update_access(
                &record.id,
                KeyAccessLimits {
                    expires_at: Some(now - 1),
                    read_only: true,
                },
            )
            .is_err());
        assert!(store
            .update_access(
                "no-such-id",
                KeyAccessLimits {
                    expires_at: None,
                    read_only: true,
                },
            )
            .is_err());

        // 过期判定 + masked 的 expired 字段。
        let mut expired = listed;
        expired.expires_at = Some(now - 1);
        assert!(expired.is_expired(now));
        assert_eq!(expired.masked()["expired"], true);
    }

    /// 自定义密钥查重：同 `hash` 只能有一条记录，被拒时不落盘。
    ///
    /// 变异：删掉 `create_with_key` 里的 `ensure_custom_key_available(...)?` ⇒ 本测试红。
    #[test]
    fn duplicate_custom_key_is_rejected() {
        let (store, _dir) = temp_store();
        let key = "dup-uni-key-0001";
        let (record, _) = store
            .create_with_key("甲".into(), all_four(), None, Some(key.into()))
            .expect("首次创建");

        let error = store
            .create_with_key("乙".into(), all_four(), None, Some(key.into()))
            .expect_err("重复的自定义密钥必须被拒");
        assert!(error.contains("甲"), "要点名占用者: {error}");
        assert_eq!(store.load().len(), 1, "被拒时不得落盘");

        store.revoke(&record.id).expect("吊销");
        let error = store
            .create_with_key("丙".into(), all_four(), None, Some(key.into()))
            .expect_err("已吊销也占用");
        assert!(error.contains("恢复"), "应提示走恢复: {error}");
        assert_eq!(store.load().len(), 1);
    }

    /// ★ 一把 Key 可**同时**授权两个产品线的命名空间 —— 这是「合并入口」的全部意义。
    #[test]
    fn legacy_ledger_without_policy_fields_reads_as_before() {
        // ★ 统一网关台账落盘是 **snake_case**（struct 上**没有** `rename_all`，
        //   camelCase 只在 `masked()` 里出现）—— 与 Trae / Qoder 相反。
        //   四条产品线两种落盘形态，写「零迁移」测试时必须对准真台账。
        let legacy = serde_json::json!([{
            "id": "old", "name": "old", "prefix": "sk-uni-a1b2", "suffix": "9f3c",
            "hash": "h", "namespaces": ["wb-cn"], "biz_namespace": null,
            "created_at": 1, "revoked_at": null, "last_used_at": null
        }]);
        let records: Vec<UnifiedApiKeyRecord> = serde_json::from_value(legacy).unwrap();
        let record = &records[0];
        assert_eq!(record.quota_mode, QuotaMode::Unlimited);
        assert_eq!(record.scope_mode, ScopeMode::All);
        assert_eq!(
            crate::apikey::quota_verdict_for_policy(&record.policy(), u64::MAX),
            crate::apikey::QuotaVerdict::Ok,
            "老 Key 不得被限额"
        );
    }

    /// ★ 命名空间授权**可改**（此前冻结在创建那一刻 ⇒ 启用新命名空间后存量 Key 只能吊销重建）。
    ///
    /// 本用例钉三件事：① 原地扩权 / 缩权生效且**不动 hash / 明文 / 策略**；
    /// ② 校验与创建同一份（空集 / 不在册 / 业务转发非 WB ⇒ 拒绝且**不落半改状态**）；
    /// ③ 不存在的 id 报错。
    #[test]
    fn update_authorization_changes_namespaces_and_validates_before_writing() {
        let (store, dir) = temp_store();
        let (record, plaintext) = store
            .create("k".into(), vec!["wb-cn".into()], Some("wb-cn".into()))
            .unwrap();
        store.save_plaintext(&record.id, &plaintext).unwrap();

        // ① 扩权：加 qoder-global，业务转发保持不变
        store
            .update_authorization(
                &record.id,
                vec!["wb-cn".into(), "qoder-global".into()],
                Some("wb-cn".into()),
            )
            .unwrap();
        let after = store
            .list()
            .into_iter()
            .find(|r| r.id == record.id)
            .unwrap();
        assert_eq!(
            after.namespaces,
            vec!["wb-cn".to_string(), "qoder-global".to_string()]
        );
        assert_eq!(after.biz_namespace, Some("wb-cn".to_string()));
        assert_eq!(after.hash, record.hash, "hash 不得被动");
        assert_eq!(after.plaintext, Some(plaintext.clone()), "明文不得被动");
        assert!(
            store.verify(&plaintext).is_some(),
            "同一把明文必须仍然可用（客户端不用改配置）"
        );

        // 缩权：去掉 qoder-global 与业务转发
        store
            .update_authorization(&record.id, vec!["wb-cn".into()], None)
            .unwrap();
        let after = store
            .list()
            .into_iter()
            .find(|r| r.id == record.id)
            .unwrap();
        assert_eq!(after.namespaces, vec!["wb-cn".to_string()]);
        assert_eq!(after.biz_namespace, None);

        // ② 非法授权集：拒绝，且原授权保持不变
        for (namespaces, biz) in [
            (vec![], None),
            (vec!["wb-cnx".to_string()], None),
            (vec!["wb-cn".to_string()], Some("wb-global".to_string())),
            (
                vec!["qoder-global".to_string()],
                Some("qoder-global".to_string()),
            ),
        ] {
            assert!(
                store
                    .update_authorization(&record.id, namespaces, biz)
                    .is_err(),
                "非法授权集必须被拒绝"
            );
        }
        let after = store
            .list()
            .into_iter()
            .find(|r| r.id == record.id)
            .unwrap();
        assert_eq!(
            after.namespaces,
            vec!["wb-cn".to_string()],
            "被拒后不得半改"
        );

        // ③ 不存在的 id
        assert!(store
            .update_authorization("no-such-id", vec!["wb-cn".into()], None)
            .is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★ `update_policy` **不得**碰命名空间授权 —— 两者是两个维度。
    ///
    /// 可证伪：把 `namespaces` 也纳入「归一/清空」逻辑 ⇒ 本条红。
    #[test]
    fn update_policy_never_touches_namespace_authorization() {
        let dir = std::env::temp_dir().join(format!(
            "unified-key-policy-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = UnifiedApiKeyStore::new(dir.join("keys.json"));
        let (record, _) = store
            .create(
                "k".to_string(),
                vec!["wb-cn".to_string()],
                Some("wb-cn".to_string()),
            )
            .unwrap();

        store
            .update_policy(
                &record.id,
                KeyPolicy {
                    quota_mode: QuotaMode::Limited,
                    quota_limit: 100,
                    quota_unit: QuotaUnit::Token,
                    quota_period: QuotaPeriod::Daily,
                    scope_mode: ScopeMode::Selected,
                    scope_accounts: vec!["u1".into()],
                    scope_groups: vec![],
                    ..KeyPolicy::default()
                },
            )
            .unwrap();
        let after = store
            .list()
            .into_iter()
            .find(|r| r.id == record.id)
            .unwrap();
        assert_eq!(after.quota_limit, 100);
        assert_eq!(
            after.namespaces,
            vec!["wb-cn".to_string()],
            "命名空间授权不得被动"
        );
        assert_eq!(after.biz_namespace, Some("wb-cn".to_string()));
        assert_eq!(after.hash, record.hash);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_key_can_authorize_both_products() {
        let (store, dir) = temp_store();
        let (record, plaintext) = store
            .create("主力".into(), all_four(), Some("wb-cn".into()))
            .unwrap();
        assert!(plaintext.starts_with(UNIFIED_KEY_PREFIX));
        assert_eq!(plaintext.len(), UNIFIED_KEY_PREFIX.len() + 32);
        assert_eq!(record.prefix.len(), UNIFIED_KEY_PREFIX.len() + 4);
        assert_eq!(record.suffix.len(), 4);
        for ns in ["wb-cn", "wb-global", "trae-cn", "trae-global"] {
            assert!(record.authorizes(ns), "应授权 {ns}");
        }
        assert!(!record.authorizes("traework-cn"), "未授权的不该被认");
        assert!(!record.authorizes("wb-cnx"), "必须是精确匹配");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 明文**只在用户选择保存后**才落盘；列表视图仍不得含 hash。
    #[test]
    fn plaintext_persists_only_after_save_and_masked_hides_hash() {
        let (store, dir) = temp_store();
        let (record, plaintext) = store
            .create("k".into(), vec!["wb-cn".into()], None)
            .unwrap();
        let raw = std::fs::read_to_string(store.path()).unwrap();
        assert!(!raw.contains(&plaintext), "创建时不得落盘明文");
        assert!(raw.contains(&record.hash), "hash 仍要落盘（校验链路）");
        assert!(record.masked()["plaintext"].is_null());

        store.save_plaintext(&record.id, &plaintext).unwrap();
        let raw = std::fs::read_to_string(store.path()).unwrap();
        assert!(raw.contains(&plaintext), "保存后台账应含明文");
        let masked = store.list()[0].masked();
        assert!(masked.get("hash").is_none(), "列表视图不得含 hash");
        assert_eq!(masked["plaintext"], serde_json::json!(plaintext));
        assert_eq!(masked["namespaces"][0], "wb-cn");
        assert_eq!(masked["revoked"], false);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 验证：正确明文通过；改一个字符 / 空串 / 未知串一律不过。
    #[test]
    fn verify_accepts_only_the_exact_plaintext() {
        let (store, dir) = temp_store();
        let (_record, plaintext) = store
            .create("k".into(), vec!["wb-cn".into()], None)
            .unwrap();
        assert!(store.verify(&plaintext).is_some());
        assert!(store.verify(&format!("{plaintext}x")).is_none());
        assert!(store.verify("").is_none());
        assert!(store.verify("sk-uni-0000").is_none());
        // 前后空白被裁剪（客户端复制粘贴常带空格）
        assert!(store.verify(&format!("  {plaintext}\n")).is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★ 三态动作：吊销可逆（同一把 Key 重新可用）· 删除**仅限已吊销**。
    ///
    /// 恢复的判据锚**行为**（`verify` 重新通过），不是看字段被清。
    #[test]
    fn revoke_is_reversible_and_delete_requires_revocation() {
        let (store, dir) = temp_store();
        let (record, plaintext) = store
            .create("k".into(), vec!["wb-cn".into()], None)
            .unwrap();

        // 启用中：不能直接删
        assert!(
            store.delete(&record.id).is_err(),
            "启用中的密钥不该能直接删"
        );
        assert!(
            store.restore(&record.id).is_err(),
            "未吊销的密钥「恢复」应报错而不是空操作"
        );

        // 吊销 ⇒ verify 立刻不过
        store.revoke(&record.id).unwrap();
        assert!(store.verify(&plaintext).is_none(), "吊销后必须立刻失效");

        // 恢复 ⇒ 同一把明文重新可用（客户端无需改配置）
        store.restore(&record.id).unwrap();
        assert!(
            store.verify(&plaintext).is_some(),
            "恢复的判据是 verify 重新通过"
        );

        // 再吊销后删除
        store.revoke(&record.id).unwrap();
        assert!(store.verify(&plaintext).is_none());
        store.delete(&record.id).unwrap();
        assert!(store.list().is_empty());

        // 幂等 / 不存在
        assert!(store.delete(&record.id).is_err(), "删除不存在的密钥应报错");
        assert!(store.revoke(&record.id).is_err(), "吊销不存在的密钥应报错");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★ 授权集校验：空集 / 不在册 / 业务转发不合法（不在授权集内、或不是 WB）都拒绝。
    #[test]
    fn authorization_validation_rejects_the_four_bad_shapes() {
        // ① 空授权集
        assert!(UnifiedApiKeyStore::validate_authorization(&[], None).is_err());
        // ② 不在册
        let error =
            UnifiedApiKeyStore::validate_authorization(&["wb-cnx".into()], None).unwrap_err();
        assert!(error.contains("wb-cnx"), "应回显出错的那个 id：{error}");
        // ③ 业务转发不在授权集内
        let error =
            UnifiedApiKeyStore::validate_authorization(&["wb-cn".into()], Some("wb-global"))
                .unwrap_err();
        assert!(error.contains("必须也在本 Key 的授权集内"), "{error}");
        // ④ 业务转发是 Trae 命名空间（Trae 业务域不可配）
        let error = UnifiedApiKeyStore::validate_authorization(
            &["wb-cn".into(), "trae-cn".into()],
            Some("trae-cn"),
        )
        .unwrap_err();
        assert!(error.contains("只有 WorkBuddy"), "{error}");

        // 合法：两条都在授权集内且是 WB
        UnifiedApiKeyStore::validate_authorization(
            &["wb-cn".into(), "wb-global".into()],
            Some("wb-global"),
        )
        .unwrap();
    }

    /// 波次九：授权集必须接受动态来源命名空间（上游 OAuth 作用域、供应商来源），
    /// 不再强迫用户用 `*` 通配；未知 id 仍拒绝；业务转发依旧只允许 WB。
    #[test]
    fn authorization_validation_accepts_upstream_and_provider_source_namespaces() {
        for id in ["codex", "codex-cn", "copilot-cn", "kimi-cn"] {
            assert!(
                gateway_sources::resolve(id).is_some(),
                "前提：{id} 应是已注册的动态来源名称"
            );
        }
        UnifiedApiKeyStore::validate_authorization(
            &["codex".into(), "codex-cn".into(), "copilot-cn".into()],
            None,
        )
        .unwrap();
        let error = UnifiedApiKeyStore::validate_authorization(
            &["no-such-source".into()],
            None,
        )
        .unwrap_err();
        assert!(error.contains("no-such-source"), "{error}");
        // 动态来源不能充当业务转发命名空间（业务转发只有 WB）。
        let error = UnifiedApiKeyStore::validate_authorization(
            &["codex".into(), "wb-cn".into()],
            Some("codex"),
        )
        .unwrap_err();
        assert!(error.contains("不在册"), "{error}");
    }

    /// `create` 的校验发生在**落盘之前** —— 不能留下「一把废 Key」。
    #[test]
    fn create_validates_before_writing_anything() {
        let (store, dir) = temp_store();
        assert!(store.create("bad".into(), vec![], None).is_err());
        assert!(store
            .create("bad".into(), vec!["nope".into()], None)
            .is_err());
        assert!(store.list().is_empty(), "校验失败不该落盘任何记录");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 每次操作实时读盘：**另一份实例**刚创建的 Key 必须立刻可见（无进程内缓存）。
    #[test]
    fn a_second_instance_sees_new_keys_immediately() {
        let (store, dir) = temp_store();
        let other = UnifiedApiKeyStore::new(dir.join("keys.json"));
        let (_record, plaintext) = store
            .create("k".into(), vec!["wb-cn".into()], None)
            .unwrap();
        assert!(
            other.verify(&plaintext).is_some(),
            "无缓存 ⇒ 另一份实例必须立刻看到新 Key（宿主的管理面与独立监听是两份实例）"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 台账损坏 ⇒ 回落空表（不 panic）；未知字段被忽略（老日志兼容）。
    #[test]
    fn corrupt_ledger_falls_back_to_empty_and_unknown_fields_are_ignored() {
        let (store, dir) = temp_store();
        std::fs::write(dir.join("keys.json"), "not json").unwrap();
        assert!(store.list().is_empty());

        std::fs::write(
            dir.join("keys.json"),
            r#"[{"id":"a","name":"n","prefix":"sk-uni-0000","hash":"h","created_at":1,"revoked_at":null,"future_field":42}]"#,
        )
        .unwrap();
        let records = store.list();
        assert_eq!(records.len(), 1, "未知字段不该让整份台账解析失败");
        assert_eq!(records[0].suffix, "", "缺失字段回落空串（显示时省略尾部）");
        assert!(
            records[0].namespaces.is_empty(),
            "缺失授权集 = 无授权（fail-closed）"
        );
        assert!(!records[0].authorizes("wb-cn"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// `touch` 更新最近使用时间，且**不会**影响吊销态 / 授权集。
    #[test]
    fn touch_updates_last_used_without_touching_the_rest() {
        let (store, dir) = temp_store();
        let (record, _plaintext) = store
            .create("k".into(), vec!["wb-cn".into(), "trae-cn".into()], None)
            .unwrap();
        assert!(record.last_used_at.is_none());
        store.touch(&record.id);
        let after = store
            .list()
            .into_iter()
            .find(|r| r.id == record.id)
            .unwrap();
        assert!(after.last_used_at.is_some(), "touch 应写入 last_used_at");
        assert_eq!(after.namespaces, vec!["wb-cn", "trae-cn"], "授权集不该被动");
        assert!(after.is_active());
        // 不存在的 id：静默无操作（不 panic、不新建）
        store.touch("nonexistent");
        assert_eq!(store.list().len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// D3：客户端绑定 + 模型方案 + 模型清单随 Key 落盘，重载后不丢。
    #[test]
    fn client_binding_persists_on_key() {
        let (store, dir) = temp_store();
        let (record, _) = store
            .create_with_binding(
                "claude 专用".into(),
                vec!["wb-cn".into()],
                None,
                None,
                Some("claude-code".into()),
                Some("primary".into()),
                vec!["wb-model-a".into(), "wb-model-b".into()],
            )
            .unwrap();

        let reloaded = store
            .list()
            .into_iter()
            .find(|r| r.id == record.id)
            .unwrap();
        assert_eq!(reloaded.client.as_deref(), Some("claude-code"));
        assert_eq!(reloaded.model_plan.as_deref(), Some("primary"));
        assert_eq!(reloaded.models, vec!["wb-model-a", "wb-model-b"]);

        let masked = reloaded.masked();
        assert_eq!(masked["client"], json!("claude-code"));
        assert_eq!(masked["modelPlan"], json!("primary"));
        assert_eq!(masked["models"], json!(["wb-model-a", "wb-model-b"]));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// D3：未知接入客户端 / 非法模型方案 ⇒ 拒绝且不落盘。
    #[test]
    fn unknown_client_and_invalid_plan_rejected() {
        let (store, dir) = temp_store();
        let err = store
            .create_with_binding(
                "x".into(),
                vec!["wb-cn".into()],
                None,
                None,
                Some("does-not-exist".into()),
                None,
                Vec::new(),
            )
            .expect_err("未知客户端必须被拒");
        assert!(err.contains("未知的接入客户端"));
        assert!(store.list().is_empty());

        let err = store
            .create_with_binding(
                "y".into(),
                vec!["wb-cn".into()],
                None,
                None,
                Some("codex".into()),
                Some("hot".into()),
                Vec::new(),
            )
            .expect_err("非法模型方案必须被拒");
        assert!(err.contains("模型方案"));
        assert!(store.list().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// D3：改绑只动绑定字段，hash / 命名空间 / 明文台账保持不变。
    #[test]
    fn update_binding_preserves_hash_and_namespaces() {
        let (store, dir) = temp_store();
        let (record, plaintext) = store
            .create("通用".into(), vec!["wb-cn".into(), "trae-cn".into()], None)
            .unwrap();
        // 先把明文存进台账，改绑后该台账字段不得被改写或清空。
        store.save_plaintext(&record.id, &plaintext).unwrap();
        let before = store
            .list()
            .into_iter()
            .find(|r| r.id == record.id)
            .unwrap();

        store
            .update_client_binding(
                &record.id,
                Some("opencode".into()),
                Some("backup".into()),
                vec!["wb-model-c".into()],
            )
            .unwrap();

        let after = store
            .list()
            .into_iter()
            .find(|r| r.id == record.id)
            .unwrap();
        assert_eq!(after.hash, before.hash, "hash 不得被动");
        assert_eq!(after.namespaces, before.namespaces, "授权集不得被动");
        assert_eq!(after.client.as_deref(), Some("opencode"));
        assert_eq!(after.model_plan.as_deref(), Some("backup"));
        assert_eq!(after.models, vec!["wb-model-c"]);
        assert_eq!(after.plaintext.as_deref(), Some(plaintext.as_str()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// B1：改绑时可替换窗口预算；`None` 保持原窗口；非法周期拒绝且不改动已存窗口。
    #[test]
    fn update_binding_can_replace_budget_windows() {
        use buddy_switch_core::modules::pricing::{BudgetMetric, BudgetWindowKind, BudgetWindowLimit};
        let (store, dir) = temp_store();
        let (record, _) = store
            .create("k".into(), vec!["wb-cn".into()], None)
            .unwrap();

        let window = BudgetWindowLimit {
            window: BudgetWindowKind::Days,
            metric: BudgetMetric::Usd,
            amount: 3.0,
            account: None,
            days: Some(7),
            hours: None,
            models: Vec::new(),
        };
        store
            .update_client_binding_ext(
                &record.id,
                None,
                None,
                Vec::new(),
                Vec::new(),
                Default::default(),
                Some(vec![window.clone()]),
            )
            .unwrap();
        let stored = store.list().into_iter().find(|r| r.id == record.id).unwrap();
        assert_eq!(stored.budget_windows, vec![window.clone()]);

        // None ⇒ 保持原窗口不动（只改客户端绑定）。
        store
            .update_client_binding_ext(
                &record.id,
                Some("codex".into()),
                None,
                Vec::new(),
                Vec::new(),
                Default::default(),
                None,
            )
            .unwrap();
        let stored = store.list().into_iter().find(|r| r.id == record.id).unwrap();
        assert_eq!(stored.budget_windows, vec![window]);

        // 非法周期（days 缺失）⇒ 拒绝；已存窗口不变。
        let bad = BudgetWindowLimit {
            window: BudgetWindowKind::Days,
            metric: BudgetMetric::Usd,
            amount: 1.0,
            account: None,
            days: None,
            hours: None,
            models: Vec::new(),
        };
        let error = store
            .update_client_binding_ext(
                &record.id,
                None,
                None,
                Vec::new(),
                Vec::new(),
                Default::default(),
                Some(vec![bad]),
            )
            .unwrap_err();
        assert!(error.contains("days"), "{error}");
        let stored = store.list().into_iter().find(|r| r.id == record.id).unwrap();
        assert_eq!(stored.budget_windows.len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// D3：按客户端过滤 Key。
    #[test]
    fn list_for_client_filters_bindings() {
        let (store, dir) = temp_store();
        let (a, _) = store
            .create_with_binding(
                "a".into(),
                vec!["wb-cn".into()],
                None,
                None,
                Some("claude-code".into()),
                None,
                Vec::new(),
            )
            .unwrap();
        let (b, _) = store
            .create_with_binding(
                "b".into(),
                vec!["wb-cn".into()],
                None,
                None,
                Some("dsh".into()),
                None,
                Vec::new(),
            )
            .unwrap();
        let _ = store
            .create("通用".into(), vec!["wb-cn".into()], None)
            .unwrap();

        let claude: Vec<_> = store.list_for_client("claude-code").into_iter().collect();
        assert_eq!(claude.len(), 1);
        assert_eq!(claude[0].id, a.id);
        let dsh: Vec<_> = store.list_for_client("dsh").into_iter().collect();
        assert_eq!(dsh.len(), 1);
        assert_eq!(dsh[0].id, b.id);
        assert!(store.list_for_client("codex").is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// D3：老台账记录绑定字段回落 `None` / 空清单。
    #[test]
    fn legacy_record_reads_empty_binding() {
        let legacy = serde_json::json!([{
            "id": "old", "name": "old", "prefix": "sk-uni-a1b2", "suffix": "9f3c",
            "hash": "h", "namespaces": ["wb-cn"], "biz_namespace": null,
            "created_at": 1, "revoked_at": null, "last_used_at": null
        }]);
        let records: Vec<UnifiedApiKeyRecord> = serde_json::from_value(legacy).unwrap();
        assert!(records[0].client.is_none());
        assert!(records[0].model_plan.is_none());
        assert!(records[0].models.is_empty());
        assert!(records[0].routing.is_none());
    }

    /// 按 Key 路由（移植 magpie `access.Key.Routing`）：校验、落盘、清空都不动其它字段。
    #[test]
    fn key_routing_validates_and_updates_without_touching_other_fields() {
        let (store, dir) = temp_store();
        let (record, _) = store.create("r".into(), vec!["wb-cn".into()], None).unwrap();
        // 非法 / 本仓不支持的策略名明确拒绝，不静默回落。
        let err = store.update_routing(&record.id, Some("bogus".into())).unwrap_err();
        assert!(err.contains("routing"), "{err}");
        assert!(store.update_routing(&record.id, Some("smart".into())).is_err());
        // 内置规范名 / 别名归一为小写。
        store.update_routing(&record.id, Some(" FAST ".into())).unwrap();
        let stored = store.list().into_iter().find(|r| r.id == record.id).unwrap();
        assert_eq!(stored.routing.as_deref(), Some("fast"));
        assert_eq!(stored.masked()["routing"], json!("fast"));
        // 授权 / 策略未被动。
        assert_eq!(stored.namespaces, vec!["wb-cn".to_string()]);
        assert_eq!(stored.quota_mode, QuotaMode::Unlimited);
        // follow / 空 / null ⇒ 清空为 None。
        store.update_routing(&record.id, Some("follow".into())).unwrap();
        assert!(store.list().into_iter().all(|r| r.routing.is_none()));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
