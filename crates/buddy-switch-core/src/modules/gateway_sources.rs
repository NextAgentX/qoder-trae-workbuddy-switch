//! 统一网关「全供给源注册表」的合成底座。
//!
//! # 四类来源（[`SourceKind`]）
//!
//! | 种类 | 来源 | 顺序 | 默认启用 |
//! |:--|:--|:--|:--|
//! | [`SourceKind::Platform`] | 派生层平台作用域（`gateway_namespace` 静态表，6 条） | 0.. | 是 |
//! | [`SourceKind::External`] | 外部平台（豆包 / Loomy / 小浣熊，静态表 3 条） | 10.. | 否 |
//! | [`SourceKind::Upstream`] | 已接通的上游账本 Agent（按作用域逐条入册） | 20.. | 否 |
//! | [`SourceKind::Provider`] | `providers.json` 全部供应商记录（含未启用） | 30.. | 否 |
//!
//! # 判定口径
//!
//! - [`resolve`] 整段精确匹配；`conflict`（占用保留字）的供应商不返回；
//! - [`split`] 取第一个 `/` 或 `:`，命中在册来源才剥前缀；命中冲突供应商时带回 `conflict`；
//! - [`ready_state`] 回答「此刻能不能路由」：有凭据 `Ok` / 缺凭据 `NoCredential` /
//!   凭据被吊销需重登 `NeedsReauth` / 保留字冲突 `Conflict`。
//!
//! 本模块只做**注册表合成与就绪判定**，不发起网络请求；账号 / 供应商台账的读写在各自模块。

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use super::config;
use super::external_credits;
use super::gateway_namespace::{self, NamespaceSpec, NamespaceTarget, RelayTarget};
use super::product::Scope;
use super::providers;
use super::upstream_accounts;
use super::upstream_providers;

/// 来源可对接的上游线协议。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WireProtocol {
    /// OpenAI Chat Completions。
    Chat,
    /// OpenAI Responses。
    Responses,
    /// Anthropic Messages。
    Anthropic,
    /// Gemini 原生协议。
    Gemini,
}

impl WireProtocol {
    /// 稳定字面量（目录 / 观测字段，不得改名）。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Responses => "responses",
            Self::Anthropic => "anthropic",
            Self::Gemini => "gemini",
        }
    }

    /// 宽容解析：接受 `chat/openai-chat`、`responses/openai-responses`、`anthropic`、`gemini`；
    /// 未命中返回 `None`（fail-closed）。
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "chat" | "openai-chat" => Some(Self::Chat),
            "responses" | "openai-responses" => Some(Self::Responses),
            "anthropic" => Some(Self::Anthropic),
            "gemini" => Some(Self::Gemini),
            _ => None,
        }
    }
}

/// 来源种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Platform,
    External,
    Upstream,
    Provider,
}

impl SourceKind {
    /// 稳定字面量（日志 / 观测字段 `sourceKind`）。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Platform => "platform",
            Self::External => "external",
            Self::Upstream => "upstream",
            Self::Provider => "provider",
        }
    }
}

/// 来源定位（落到哪一套账号池 / 装配）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceRef {
    /// 平台派生层作用域（与 `Scope` 同源）。
    Scope(Scope),
    /// 外部平台（`external_credits` 的 provider key）。
    External(&'static str),
    /// 上游账本 Agent（按 `agent_id` 选账号池）。
    Upstream { agent_id: String },
    /// 供应商 Key（按 `provider_id` 装配）。
    Provider { provider_id: String },
}

/// 一条合成来源的元数据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceSpec {
    /// 对外字面量（模型名前缀），唯一事实来源。
    pub id: String,
    pub kind: SourceKind,
    pub source: SourceRef,
    /// 展示名文案键（平台 / 外部为静态键；上游 / 供应商为运行期字符串）。
    pub label_key: Cow<'static, str>,
    /// 可对接的线协议（主协议排前，槽位协议按固定顺序补入，去重）。
    pub protocols: Vec<WireProtocol>,
    /// 是否进默认启用集。
    pub default_on: bool,
    /// UI 展示顺序。
    pub order: u32,
    /// 是否占用保留字（仅供应商可能为真）。
    pub conflict: bool,
}

impl SourceSpec {
    /// 落到哪个中继目标。
    pub fn relay_target(&self) -> RelayTarget {
        match &self.source {
            SourceRef::Scope(scope) => {
                gateway_namespace::relay_target_of(gateway_namespace::spec_of_scope(*scope))
            }
            SourceRef::External(key) => RelayTarget::External(key),
            SourceRef::Upstream { agent_id } => RelayTarget::Upstream(agent_id.clone()),
            SourceRef::Provider { provider_id } => {
                RelayTarget::Provider(provider_id.clone())
            }
        }
    }

    /// 平台 / 外部来源可按 id 解析回静态命名空间表项；其余来源返回 `None`。
    pub fn to_namespace_spec(&self) -> Option<&'static NamespaceSpec> {
        match &self.source {
            SourceRef::Scope(_) | SourceRef::External(_) => gateway_namespace::parse(&self.id),
            SourceRef::Upstream { .. } | SourceRef::Provider { .. } => None,
        }
    }
}

/// 就绪状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadyState {
    /// 有可用凭据，可路由。
    Ok,
    /// 没有凭据 / 账号。
    NoCredential,
    /// 有账号但凭据被吊销，需要重新登录授权。
    NeedsReauth,
    /// 占用保留字，禁止作为供应商启用。
    Conflict,
}

impl ReadyState {
    /// 稳定字面量（对外 JSON / 观测字段）。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::NoCredential => "no_credential",
            Self::NeedsReauth => "needs_reauth",
            Self::Conflict => "conflict",
        }
    }
}

/// 一次模型名切分的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Split<'a> {
    /// 命中的来源；`None` = 模型名不带可识别前缀。
    pub source: Option<SourceSpec>,
    /// 剥离前缀后的模型名；无前缀时原样等于入参。
    pub bare: &'a str,
    /// 前段命中的冲突供应商 id（保留字占用，不可路由）。
    pub conflict: Option<String>,
}

/// 上游 Agent 是否入册：2API 已接通（`ready` 或已发现本地配置的 `config`）、非 mixed 协议、适配器带 base URL。
/// 协议能力取**适配器实际解析出的协议**（配置发现 / 显式覆盖可能把 `config` 位改写成
/// anthropic / gemini），不再只看静态 `upstream_protocol` 默认值。
fn upstream_ready(
    meta: &upstream_providers::UpstreamProviderMeta,
    adapter: &upstream_providers::UpstreamAdapter,
) -> bool {
    matches!(
        meta.api2_status.as_deref(),
        Some("ready") | Some("config")
    ) && meta.upstream_protocol.as_deref() != Some("mixed")
        && adapter.base_url.is_some()
}

/// 上游协议 → 线协议列表。
fn protocols_for_upstream(protocol: Option<&str>) -> Vec<WireProtocol> {
    match protocol {
        Some("anthropic") => vec![WireProtocol::Anthropic],
        Some("gemini") => vec![WireProtocol::Gemini],
        Some("openai") => vec![WireProtocol::Chat],
        _ => Vec::new(),
    }
}

/// 主 apiFormat → 线协议。
fn protocol_for_format(format: &str) -> WireProtocol {
    match format {
        "openai-responses" => WireProtocol::Responses,
        "anthropic" => WireProtocol::Anthropic,
        "gemini" => WireProtocol::Gemini,
        _ => WireProtocol::Chat,
    }
}

/// 供应商主协议 + 槽位协议（去重，主协议排前）。
fn protocols_for_provider(api_format: &str, slot_keys: &[String]) -> Vec<WireProtocol> {
    let mut out = vec![protocol_for_format(api_format)];
    for key in slot_keys {
        let protocol = match key.as_str() {
            "responses" => Some(WireProtocol::Responses),
            "anthropic" => Some(WireProtocol::Anthropic),
            "gemini" => Some(WireProtocol::Gemini),
            _ => None,
        };
        if let Some(protocol) = protocol {
            if !out.contains(&protocol) {
                out.push(protocol);
            }
        }
    }
    out
}

/// 全部合成来源（顺序 = 平台 6 → 外部 3 → 上游 ready → 供应商）。
pub fn all_sources() -> Vec<SourceSpec> {
    let mut specs: Vec<SourceSpec> = Vec::new();

    // 平台派生层（静态表 Scope 项）。
    let mut order = 0u32;
    for ns in gateway_namespace::all_specs() {
        if let NamespaceTarget::Scope(scope) = ns.target {
            specs.push(SourceSpec {
                id: ns.id.to_string(),
                kind: SourceKind::Platform,
                source: SourceRef::Scope(scope),
                label_key: Cow::Borrowed(ns.label_key),
                protocols: vec![
                    WireProtocol::Chat,
                    WireProtocol::Responses,
                    WireProtocol::Anthropic,
                ],
                default_on: true,
                order,
                conflict: false,
            });
            order += 1;
        }
    }

    // 外部平台（静态表 External 项）。
    order = 10;
    for ns in gateway_namespace::all_specs() {
        if let NamespaceTarget::External(key) = ns.target {
            specs.push(SourceSpec {
                id: ns.id.to_string(),
                kind: SourceKind::External,
                source: SourceRef::External(key),
                label_key: Cow::Borrowed(ns.label_key),
                protocols: vec![
                    WireProtocol::Chat,
                    WireProtocol::Responses,
                    WireProtocol::Anthropic,
                ],
                default_on: false,
                order,
                conflict: false,
            });
            order += 1;
        }
    }

    // 上游 ready（每个作用域一条）。
    order = 20;
    for meta in upstream_providers::registry() {
        let Some(adapter) = upstream_providers::adapter_for(&meta.id) else {
            continue;
        };
        if !upstream_ready(&meta, &adapter) {
            continue;
        }
        for scope in &meta.account_scopes {
            specs.push(SourceSpec {
                id: scope.clone(),
                kind: SourceKind::Upstream,
                source: SourceRef::Upstream {
                    agent_id: meta.id.clone(),
                },
                label_key: Cow::Owned(format!("gateway.namespace.upstream.{}", meta.id)),
                protocols: protocols_for_upstream(Some(adapter.protocol.as_str())),
                default_on: false,
                order,
                conflict: false,
            });
            order += 1;
        }
    }

    // 供应商（含未启用，保持文件顺序）。
    order = 30;
    let reserved: HashSet<String> = reserved_ids().into_iter().collect();
    for summary in providers::summaries() {
        let conflict = reserved.contains(&summary.id);
        specs.push(SourceSpec {
            id: summary.id.clone(),
            kind: SourceKind::Provider,
            source: SourceRef::Provider {
                provider_id: summary.id.clone(),
            },
            label_key: Cow::Owned(summary.name),
            protocols: protocols_for_provider(&summary.api_format, &summary.slot_keys),
            default_on: false,
            order,
            conflict,
        });
        order += 1;
    }

    specs
}

/// 整段精确匹配；`conflict` 的供应商不返回。
///
/// P5 改名史：当前 id 未命中时按供应商 `was` 列表回溯旧 id，返回**当前 id** 的
/// `SourceSpec`（旧 `{oldId}/model` 仍可达，日志 / 用量按当前 id 归因不断）。
pub fn resolve(id: &str) -> Option<SourceSpec> {
    if let Some(spec) = all_sources().into_iter().find(|spec| spec.id == id && !spec.conflict) {
        return Some(spec);
    }
    let reserved: HashSet<String> = reserved_ids().into_iter().collect();
    providers::summaries().into_iter().find_map(|summary| {
        if summary.id == id || !summary.was.iter().any(|old| old == id) {
            return None;
        }
        let conflict = reserved.contains(&summary.id);
        (!conflict).then(|| SourceSpec {
            id: summary.id.clone(),
            kind: SourceKind::Provider,
            source: SourceRef::Provider {
                provider_id: summary.id.clone(),
            },
            label_key: Cow::Owned(summary.name.clone()),
            protocols: protocols_for_provider(&summary.api_format, &summary.slot_keys),
            default_on: false,
            order: 30,
            conflict: false,
        })
    })
}

/// P5 改名史：返回当前 provider 来源 id 的历史别名（旧 id 列表）。
///
/// 仅供应商来源有 `was`；其他来源返回空。供统一入口的启用 / Key 授权判定兼容旧 id。
pub fn aliases_of(source_id: &str) -> Vec<String> {
    providers::summaries()
        .into_iter()
        .find(|summary| summary.id == source_id)
        .map(|summary| summary.was)
        .unwrap_or_default()
}

/// 按第一个 `/` 或 `:` 切分模型名。
///
/// - 前段命中在册来源 ⇒ 剥前缀；
/// - 前段命中某个冲突供应商 ⇒ `source=None, bare=model, conflict=Some(id)`；
/// - 其余情况原样保留裸名。
pub fn split(model: &str) -> Split<'_> {
    let Some((index, _)) = model
        .char_indices()
        .find(|(_, ch)| *ch == '/' || *ch == ':')
    else {
        return Split {
            source: None,
            bare: model,
            conflict: None,
        };
    };
    let head = &model[..index];
    let tail = &model[index + 1..];
    if let Some(spec) = resolve(head) {
        return Split {
            source: Some(spec),
            bare: tail,
            conflict: None,
        };
    }
    let conflict_id = if providers::summaries().iter().any(|summary| summary.id == head)
        && is_reserved(head)
    {
        Some(head.to_string())
    } else {
        None
    };
    if let Some(conflict_id) = conflict_id {
        return Split {
            source: None,
            bare: model,
            conflict: Some(conflict_id),
        };
    }
    Split {
        source: None,
        bare: model,
        conflict: None,
    }
}

/// 保留字：平台 6 + 外部 3 + 上游注册表全部作用域（含 planned）+ 内部路由前缀。
/// 去重保序。
pub fn reserved_ids() -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for ns in gateway_namespace::all_specs() {
        ids.push(ns.id.to_string());
    }
    for meta in upstream_providers::registry() {
        for scope in &meta.account_scopes {
            ids.push(scope.clone());
        }
    }
    for extra in ["v1", "api", "group", "auto"] {
        ids.push(extra.to_string());
    }
    let mut seen = HashSet::new();
    ids.into_iter().filter(|id| seen.insert(id.clone())).collect()
}

/// id 是否为保留字。
pub fn is_reserved(id: &str) -> bool {
    reserved_ids().iter().any(|reserved| reserved == id)
}

/// 失效供应商台账缓存（mtime+len 兜底刷新；保存 / 删除后由台账自身再清一次）。
pub fn invalidate() {
    providers::invalidate_cache();
}

/// 判定账号 `last_error` 是否属于**认证类失败**（凭据被吊销 / 过期 / 无权限）。
///
/// 大小写不敏感；`ready_state(Upstream)` 与池总览共用同一口径。
pub fn is_auth_error(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("401")
        || lower.contains("403")
        || lower.contains("unauthorized")
        || lower.contains("forbidden")
        || lower.contains("invalid_grant")
        || lower.contains("invalid token")
        || lower.contains("expired")
        || lower.contains("auth")
        || lower.contains("登录凭据")
        || lower.contains("登录态")
        || lower.contains("失效")
        || lower.contains("过期")
        || (lower.contains("token")
            && (lower.contains("invalid") || lower.contains("expired") || lower.contains("失效") || lower.contains("过期")))
}

/// 该来源当前是否有可用凭据。
pub fn ready_state(spec: &SourceSpec) -> ReadyState {
    match &spec.source {
        SourceRef::Scope(scope) => {
            let ns = gateway_namespace::spec_of_scope(*scope);
            if gateway_namespace::has_accounts(ns) {
                ReadyState::Ok
            } else {
                ReadyState::NoCredential
            }
        }
        SourceRef::External(key) => match external_credits::gateway_accounts(key) {
            Ok(rows) if !rows.is_empty() => ReadyState::Ok,
            _ => ReadyState::NoCredential,
        },
        SourceRef::Upstream { agent_id } => {
            let mine = upstream_accounts(agent_id);
            if mine.iter().any(|a| a.enabled && !a.credential.is_empty()) {
                return ReadyState::Ok;
            }
            // 账本里有启用账号但被标记「需重新登录」（refresh 失败 / 401）⇒ NeedsReauth。
            if upstream_accounts::runtime_accounts()
                .iter()
                .any(|a| &a.agent_id == agent_id && a.enabled && a.needs_relogin)
            {
                return ReadyState::NeedsReauth;
            }
            let enabled: Vec<&upstream_accounts::AccountRuntime> =
                mine.iter().filter(|a| a.enabled).collect();
            if !enabled.is_empty()
                && enabled
                    .iter()
                    .all(|a| a.last_error.as_deref().map(is_auth_error).unwrap_or(false))
            {
                ReadyState::NeedsReauth
            } else {
                ReadyState::NoCredential
            }
        }
        SourceRef::Provider { provider_id } => {
            if spec.conflict {
                return ReadyState::Conflict;
            }
            match providers::runtime(provider_id) {
                Some(rt)
                    if !rt.api_key.is_empty()
                        || rt.slots.values().any(|slot| {
                            slot.api_key.as_deref().is_some_and(|key| !key.is_empty())
                        }) =>
                {
                    ReadyState::Ok
                }
                _ => ReadyState::NoCredential,
            }
        }
    }
}

/// 该来源当前可用账号数（供应商单凭据维度恒为 0/1）。
pub fn account_count(spec: &SourceSpec) -> usize {
    match &spec.source {
        SourceRef::Scope(scope) => {
            gateway_namespace::account_count(gateway_namespace::spec_of_scope(*scope))
        }
        SourceRef::External(key) => external_credits::gateway_accounts(key)
            .map(|rows| rows.len())
            .unwrap_or(0),
        SourceRef::Upstream { agent_id } => upstream_accounts(agent_id)
            .iter()
            .filter(|a| a.enabled && !a.credential.is_empty())
            .count(),
        SourceRef::Provider { .. } => {
            if ready_state(spec) == ReadyState::Ok {
                1
            } else {
                0
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 上游账号运行时缓存（30s TTL）
// ---------------------------------------------------------------------------

struct UpstreamAccountsCache {
    loaded_at: i64,
    by_agent: HashMap<String, Vec<upstream_accounts::AccountRuntime>>,
}

const UPSTREAM_CACHE_TTL_MS: i64 = 30_000;

fn upstream_cache() -> &'static Mutex<Option<UpstreamAccountsCache>> {
    static CACHE: OnceLock<Mutex<Option<UpstreamAccountsCache>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

/// 取某 Agent 的全部运行时账号（30s TTL 进程内缓存；按 `agent_id` 过滤）。
///
/// 只返回**可进网关候选池**的账号：`snapshot`（桌面快照，永不入池）与
/// `needs_relogin`（凭据已吊销，待重新登录）被剔除；2API `manual` 与可路由的 `oauth`
/// 走同一 `AccountRuntime` 视图、同一候选池（无 `if auth` 分支）。
pub fn upstream_accounts(agent_id: &str) -> Vec<upstream_accounts::AccountRuntime> {
    let now = config::now_ms();
    let mut guard = upstream_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let stale = match guard.as_ref() {
        Some(cache) => now - cache.loaded_at > UPSTREAM_CACHE_TTL_MS,
        None => true,
    };
    if stale {
        let all = upstream_accounts::runtime_accounts();
        let mut by_agent: HashMap<String, Vec<upstream_accounts::AccountRuntime>> =
            HashMap::new();
        for account in all {
            if !account.gateway_pool_eligible() {
                continue;
            }
            by_agent
                .entry(account.agent_id.clone())
                .or_default()
                .push(account);
        }
        *guard = Some(UpstreamAccountsCache {
            loaded_at: now,
            by_agent,
        });
    }
    guard
        .as_ref()
        .and_then(|cache| cache.by_agent.get(agent_id))
        .cloned()
        .unwrap_or_default()
}

/// 立刻清空上游账号缓存（台账增删改 / 启停后调用）。
pub fn invalidate_upstream_accounts() {
    if let Ok(mut guard) = upstream_cache().lock() {
        *guard = None;
    }
}

/// 记录上游账号最近错误并失效缓存。
pub fn note_upstream_account_error(account_id: &str, error: &str) {
    let _ = upstream_accounts::set_last_error(account_id, Some(error));
    invalidate_upstream_accounts();
}

/// 全部来源 id（含 conflict 项；用于错误文案 / 候选清单）。
pub fn pretty_ids() -> Vec<String> {
    all_sources().iter().map(|spec| spec.id.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_six_and_external_three_are_registered() {
        let all = all_sources();
        let platforms: Vec<&SourceSpec> = all.iter().filter(|s| s.kind == SourceKind::Platform).collect();
        let externals: Vec<&SourceSpec> = all.iter().filter(|s| s.kind == SourceKind::External).collect();

        assert_eq!(platforms.len(), 6);
        assert_eq!(
            platforms.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            vec!["wb-cn", "wb-global", "trae-cn", "trae-global", "qoder-cn", "qoder-global"]
        );
        assert!(platforms.iter().all(|s| s.default_on));
        assert!(platforms.iter().all(|s| s.protocols.contains(&WireProtocol::Chat)));

        assert_eq!(externals.len(), 3);
        assert_eq!(
            externals.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            vec!["doubao", "loomy", "raccoon"]
        );
        assert!(externals.iter().all(|s| !s.default_on));
    }

    #[test]
    fn gateway_pool_eligibility_excludes_snapshot_and_needs_relogin() {
        use upstream_accounts::AccountRuntime;
        // 2API manual（credential_kind 缺省）与可路由 oauth 都能进候选池。
        let manual = AccountRuntime::default();
        assert_eq!(manual.credential_kind_or_default(), "manual");
        assert!(manual.gateway_pool_eligible());
        let oauth = AccountRuntime {
            credential_kind: Some("oauth".into()),
            ..Default::default()
        };
        assert!(oauth.gateway_pool_eligible());
        // 桌面快照永不入池；需重新登录的账号跳过。
        let snapshot = AccountRuntime {
            credential_kind: Some("snapshot".into()),
            ..Default::default()
        };
        assert!(!snapshot.gateway_pool_eligible());
        let relogin = AccountRuntime {
            credential_kind: Some("oauth".into()),
            needs_relogin: true,
            ..Default::default()
        };
        assert!(!relogin.gateway_pool_eligible());
    }

    #[test]
    fn reserved_ids_cover_platform_external_upstream_and_routes() {
        let reserved = reserved_ids();
        for id in ["wb-cn", "wb-global", "trae-cn", "trae-global", "qoder-cn", "qoder-global",
            "doubao", "loomy", "raccoon", "v1", "api", "group", "auto"]
        {
            assert!(is_reserved(id), "{id} 应为保留字");
        }
        // 上游 planned 作用域也进保留字（codebuddy-cn / grokbuild-cn 等）。
        assert!(reserved.contains(&"codebuddy-cn".to_string()));
        assert!(!is_reserved("prov_my-custom"));
        // 去重保序：平台 6 + 外部 3 不重复。
        assert_eq!(reserved.iter().filter(|id| id.as_str() == "wb-cn").count(), 1);
    }

    #[test]
    fn split_strips_known_prefix_and_keeps_unknown_bare() {
        let hit = split("wb-cn/deepseek-v4.1-flash");
        assert_eq!(hit.source.as_ref().map(|s| s.id.as_str()), Some("wb-cn"));
        assert_eq!(hit.bare, "deepseek-v4.1-flash");
        assert_eq!(hit.conflict, None);

        for model in ["vendor:model", "gpt-5.6-sol", "deepseek-v4.1-flash"] {
            let missed = split(model);
            assert_eq!(missed.source, None);
            assert_eq!(missed.bare, model);
            assert_eq!(missed.conflict, None);
        }
    }

    #[test]
    fn wire_protocol_parse_roundtrips_and_rejects_unknown() {
        for protocol in [
            WireProtocol::Chat,
            WireProtocol::Responses,
            WireProtocol::Anthropic,
            WireProtocol::Gemini,
        ] {
            assert_eq!(WireProtocol::parse(protocol.as_str()), Some(protocol));
        }
        assert_eq!(WireProtocol::parse("openai-chat"), Some(WireProtocol::Chat));
        assert_eq!(WireProtocol::parse("openai-responses"), Some(WireProtocol::Responses));
        assert_eq!(WireProtocol::parse("nope"), None);
        assert_eq!(WireProtocol::parse(""), None);
    }

    #[test]
    fn platform_ready_state_is_no_credential_in_empty_home() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());
        invalidate_upstream_accounts();

        let wb_cn = resolve("wb-cn").expect("wb-cn 应在册");
        assert_eq!(ready_state(&wb_cn), ReadyState::NoCredential);
        assert_eq!(account_count(&wb_cn), 0);
        let ns = wb_cn.to_namespace_spec().expect("平台应回静态表项");
        assert_eq!(ns.id, "wb-cn");
    }

    #[test]
    fn renamed_provider_was_alias_resolves_to_current_id() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());
        let store = dir.path().join(".buddy-switch");
        std::fs::create_dir_all(&store).unwrap();
        std::fs::write(
            store.join("providers.json"),
            serde_json::json!({
                "version": 1,
                "providers": [{
                    "id": "new-prov",
                    "name": "供应商",
                    "baseUrl": "https://api.example.com/v1",
                    "apiKey": "sk-x",
                    "apiFormat": "openai-chat",
                    "was": ["old-prov"]
                }]
            })
            .to_string(),
        )
        .unwrap();
        invalidate();

        let spec = resolve("old-prov").expect("旧 id 应按改名史解析到当前供应商");
        assert_eq!(spec.id, "new-prov", "路由与用量归因必须落在当前 id");
        assert_eq!(spec.kind, SourceKind::Provider);
        let split = split("old-prov/model-x");
        assert_eq!(split.source.as_ref().map(|s| s.id.as_str()), Some("new-prov"));
        assert_eq!(split.bare, "model-x");
    }

    #[test]
    fn aliases_of_returns_was_for_current_provider_and_empty_otherwise() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());
        let store = dir.path().join(".buddy-switch");
        std::fs::create_dir_all(&store).unwrap();
        std::fs::write(
            store.join("providers.json"),
            serde_json::json!({
                "version": 1,
                "providers": [{
                    "id": "new-prov",
                    "name": "供应商",
                    "baseUrl": "https://api.example.com/v1",
                    "apiKey": "sk-x",
                    "apiFormat": "openai-chat",
                    "was": ["old-prov", "older-prov"]
                }]
            })
            .to_string(),
        )
        .unwrap();
        invalidate();
        assert_eq!(aliases_of("new-prov"), vec!["old-prov".to_string(), "older-prov".to_string()]);
        assert!(aliases_of("unknown").is_empty());
    }

    #[test]
    fn provider_keys_pool_parses_weights_and_roundtrips() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();
        let saved = providers::save(serde_json::json!({
            "id": "pool-prov",
            "name": "池化供应商",
            "baseUrl": "https://api.example.com/v1",
            "apiKey": "primary-key",
            "apiFormat": "openai-chat",
            "keys": [
                { "apiKey": "k1", "weight": 3, "enabled": true },
                { "apiKey": "k2", "weight": 1, "enabled": false },
                "k3",
                { "apiKey": "", "weight": 5 }
            ]
        })).expect("保存供应商");
        assert!(saved.is_object());
        let rt = providers::runtime("pool-prov").expect("运行时");
        assert_eq!(rt.keys.len(), 3, "空 key 丢弃、字符串形态兼容");
        assert_eq!(rt.keys[0].api_key, "k1");
        assert_eq!(rt.keys[0].weight, 3);
        assert!(!rt.keys[1].enabled);
        assert_eq!(rt.keys[2].weight, 1, "字符串形态默认权重 1、启用");
        // 非法权重被拒绝。
        let err = providers::save(serde_json::json!({
            "id": "bad-pool",
            "name": "坏池",
            "baseUrl": "https://api.example.com/v1",
            "apiKey": "k",
            "apiFormat": "openai-chat",
            "keys": [{ "apiKey": "x", "weight": 999 }]
        })).expect_err("权重超限应报错");
        assert!(err.contains("provider_key_weight_invalid"));
    }

    #[test]
    fn only_ready_upstream_adapters_are_registered_as_sources() {
        let all = all_sources();
        let upstream_agents: Vec<&str> = all
            .iter()
            .filter_map(|spec| match &spec.source {
                SourceRef::Upstream { agent_id } => Some(agent_id.as_str()),
                _ => None,
            })
            .collect();

        // 已接通的 7 个客户端逐条入册（codex 有 `codex-cn` + `codex` 两个作用域 ⇒ 出现两次）；
        // agy（planned 阻断）与 codebuddy / grokbuild / omp（config 位，隔离环境未发现本地配置、
        // 无 base）不进全供给源 —— 过滤逻辑即 [`upstream_ready`]：ready/config + 非 mixed + 带 base。
        let mut ready = upstream_agents.clone();
        ready.sort();
        assert_eq!(
            ready,
            vec!["codex", "codex", "copilot", "gemini", "kimi", "mcode", "pi", "zcode"]
        );
        for planned in ["codebuddy", "grokbuild", "agy", "omp"] {
            assert!(
                !upstream_agents.contains(&planned),
                "未配置 base 的 {planned} 上游不得入册"
            );
        }

        // 上述作用域仍进保留字（供模型名前缀兼容），但不作为在册来源。
        for scope in ["codebuddy-cn", "grokbuild-cn", "agy-cn", "omp-cn"] {
            assert!(is_reserved(scope));
            assert!(resolve(scope).is_none(), "{scope} 不应解析为在册来源");
        }
    }

    #[test]
    fn config_upstream_registers_after_override_base_discovered() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());
        let store = dir.path().join(".buddy-switch");
        std::fs::create_dir_all(&store).unwrap();
        std::fs::write(
            store.join("upstream_adapters.json"),
            serde_json::json!({
                "codebuddy": { "baseUrl": "https://override.example.com/v1", "protocol": "openai", "models": ["cb-1"] }
            })
            .to_string(),
        )
        .unwrap();

        let all = all_sources();
        let cb = all
            .iter()
            .find(|s| match &s.source {
                SourceRef::Upstream { agent_id } => agent_id == "codebuddy",
                _ => false,
            })
            .expect("override 给出 base 后 config 位 codebuddy 应入册");
        assert!(cb.protocols.contains(&WireProtocol::Chat));
        // agy 仍为 planned 阻断，无论如何都不入册。
        let agy = all.iter().find(|s| match &s.source {
            SourceRef::Upstream { agent_id } => agent_id == "agy",
            _ => false,
        });
        assert!(agy.is_none());
    }

    #[test]
    fn config_upstream_protocols_follow_discovered_override() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());
        let store = dir.path().join(".buddy-switch");
        std::fs::create_dir_all(&store).unwrap();
        std::fs::write(
            store.join("upstream_adapters.json"),
            serde_json::json!({
                "omp": { "baseUrl": "https://omp.example.com/v1", "protocol": "gemini", "models": ["omp-gemini"] }
            })
            .to_string(),
        )
        .unwrap();

        let all = all_sources();
        let omp = all
            .iter()
            .find(|s| match &s.source {
                SourceRef::Upstream { agent_id } => agent_id == "omp",
                _ => false,
            })
            .expect("override 给出 base 后 config 位 omp 应入册");
        assert!(omp.protocols.contains(&WireProtocol::Gemini));
        assert!(!omp.protocols.contains(&WireProtocol::Chat));
    }

    /// 波次九：`codex/<model>` 与 `codex-cn/<model>` 都解析到同一个 codex 上游并选到 Codex OAuth 账号；
    /// 多作用域不重复入册（id 唯一、保留字齐全）。
    #[test]
    fn codex_namespace_resolves_codex_oauth_accounts_and_keeps_codex_cn_alias() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());
        upstream_accounts::add_authorized(upstream_accounts::AuthorizedAccountInput {
            agent_id: "codex",
            scope: "codex-cn",
            name: "codex@example.com",
            credential_kind: "oauth",
            secret_kind: "codex-oauth",
            credential: "codex-access-token",
            refresh_credential: Some("codex-refresh-token"),
            secret_envelope: None,
            identity: None,
            quota: None,
            expires_at: None,
            native_slot: None,
            relogin_account_id: None,
        })
        .expect("seed codex oauth account");
        invalidate_upstream_accounts();

        for id in ["codex", "codex-cn"] {
            let spec = resolve(id).unwrap_or_else(|| panic!("{id} 应在册"));
            assert_eq!(spec.kind, SourceKind::Upstream, "{id} 应是上游来源");
            assert_eq!(spec.id, id);
            match &spec.source {
                SourceRef::Upstream { agent_id } => assert_eq!(agent_id, "codex"),
                other => panic!("{id} 应指向 codex 上游: {other:?}"),
            }
            assert_eq!(
                ready_state(&spec),
                ReadyState::Ok,
                "{id} 应可选到 codex OAuth 账号"
            );
            assert_eq!(account_count(&spec), 1);
        }
        let accounts = upstream_accounts("codex");
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].credential, "codex-access-token");

        let hit = split("codex/gpt-5-codex");
        assert_eq!(hit.source.as_ref().map(|s| s.id.as_str()), Some("codex"));
        assert_eq!(hit.bare, "gpt-5-codex");
        let split_cn = split("codex-cn/gpt-5-codex");
        assert_eq!(
            split_cn.source.as_ref().map(|s| s.id.as_str()),
            Some("codex-cn")
        );
        assert_eq!(split_cn.bare, "gpt-5-codex");

        // 两个作用域各入册一次（不重复 / 不丢），且都进保留字。
        let ids = pretty_ids();
        assert_eq!(ids.iter().filter(|id| id.as_str() == "codex").count(), 1);
        assert_eq!(ids.iter().filter(|id| id.as_str() == "codex-cn").count(), 1);
        assert!(is_reserved("codex") && is_reserved("codex-cn"));
    }

    #[test]
    fn is_auth_error_recognizes_auth_failures() {
        assert!(is_auth_error("HTTP 401 Unauthorized"));
        assert!(is_auth_error("403 forbidden"));
        assert!(is_auth_error("invalid_grant: token expired"));
        assert!(is_auth_error("access token 失效，请重新登录"));
        assert!(is_auth_error("AUTH expired"));
        assert!(!is_auth_error("HTTP 500 Internal Server Error"));
        assert!(!is_auth_error("rate limit exceeded"));
    }
}
