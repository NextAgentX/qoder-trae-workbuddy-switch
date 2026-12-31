//! **统一网关**：把多个产品线的模型合成一个入口（新格式 `wb-cn/` / `trae-global/`，兼容旧冒号格式）。
//!
//! 设计依据：`docs/specs/UNIFIED-GATEWAY-ARCH.md`（架构与契约）+ `UNIFIED-GATEWAY-UI.md`（交互）。
//!
//! # 现状（**逐步落地中，别把「已建文件」当成「已完成」**）
//!
//! | 部分 | 状态 |
//! |:--|:--|
//! | 命名空间表（`core::modules::gateway_namespace`） | ✅ 已落地 |
//! | 运行配置（[`config`]） | ✅ 已落地 |
//! | 密钥与命名空间授权（[`apikey`]） | ✅ 已落地 |
//! | 运行状态（[`state`]） | ✅ 已落地 |
//! | `GatewayProduct` + 路由 + `/health`（兼容 `/healthz`）`/status` `/v1/models`（[`routes`]） | ✅ 已落地 |
//! | 业务端点 `/v1/chat/completions` `/v1/messages` `/v1/responses` `/biz/*path` | ⬜ 待 P3（抽 `pub(crate) relay_*`） |
//! | 两处宿主接线（server / src-tauri）+ 管理面四处同步 | ⬜ 待做 |
//! | 前端「统一入口」子导航页 | ⬜ 待做（原型已可点：`docs/prototype/buddy-switch-prototype.html`） |
//!
//! # 为什么是**第三个**产品线，而不是合并两个 router
//!
//! 两个网关的 `/v1/models`、`/v1/chat/completions` **逐字相同**，axum 对同路径 `merge`
//! 会**运行期 panic**（不是编译期）。本仓有一条护栏测试
//! （`lib.rs::two_products_own_overlapping_paths`）专门把这个重叠钉死，就是为了防止有人去 merge。
//!
//! ⇒ 统一网关**只挂一份路径**，在 handler 内按模型名前缀分派到两条既有产品线的既有中继实现。
//! **合并的是入口，不是 router。**
//!
//! # 独立 Key 库（不复用两个既有库）
//!
//! 见 [`apikey`] 的模块头：归属语义不同（命名空间集合 vs 单个域/程序位），
//! 且复用会让「改统一入口的 Key」与「改那个产品线自己的 Key」互相影响。

pub mod apikey;
pub mod config;
pub mod platform_projection;
pub mod routes;
pub mod state;

use std::net::{IpAddr, SocketAddr};

use tokio::net::TcpListener;
use tokio::sync::oneshot;

pub use apikey::{UnifiedApiKeyRecord, UnifiedApiKeyStore, UNIFIED_KEY_PREFIX};
pub use config::{
    known_ids, unified_config_file, unified_keys_file, UnifiedGatewayConfig, DEFAULT_MAX_BODY_MB,
    DEFAULT_STICKY_TTL_MS, DEFAULT_UNIFIED_PORT,
};
pub use state::UnifiedGatewayState;
pub use routes::{
    usage_breakdown_from_sse_tail, usage_total_from_sse_tail, SseUsageBreakdown,
};

use crate::{GatewayHandle, GatewayProduct};

/// 统一网关（第三个产品线）。
pub struct UnifiedGateway;

impl GatewayProduct for UnifiedGateway {
    type State = UnifiedGatewayState;

    /// ★ 只声明**已经挂上**的路径。
    ///
    /// `OWNED_PATHS` 是「路径所有权」的显式声明，泛型层正靠它判断「两个 router 能不能 merge」
    /// —— 声明了却没挂就是撒谎（有专门用例钉住两侧一致）。**七个路径全部已挂**；
    /// 新增路由必须同步本表，否则泛型层会拿一份过期的所有权去判断两个 router 能否 merge。
    const OWNED_PATHS: &'static [&'static str] = &[
        "/health",
        "/healthz",
        "/status",
        "/v1/models",
        "/v1/chat/completions",
        "/v1/messages",
        "/v1/responses",
        // ⚠️ 通配符必须是 axum 0.7 的 `*path`（**不是** 0.8 的 `{*path}`）——
        //   写错会在 **router 构建期 panic**，而 `cargo check` 全绿（本仓踩过这个坑）。
        "/biz/*path",
    ];

    fn shared_state() -> UnifiedGatewayState {
        state::shared_state().clone()
    }

    fn is_enabled(state: &UnifiedGatewayState) -> impl std::future::Future<Output = bool> + Send {
        let state = state.clone();
        async move { state.config_snapshot().await.enabled }
    }

    fn router(state: UnifiedGatewayState) -> axum::Router {
        router(state)
    }

    fn spawn_listener(
        state: UnifiedGatewayState,
    ) -> impl std::future::Future<Output = anyhow::Result<GatewayHandle>> + Send {
        spawn_listener_with_state(state)
    }
}

/// 管理面（`/api/unified-gateway/*`）的**共享响应构造**。
///
/// # 为什么必须有这一层（实测事故，不是洁癖）
///
/// 两处宿主（`buddy-switch-server` / `src-tauri`）各写一份 `json!({...})` 时，
/// `list_unified_api_keys` 曾经在 **tauri 侧返回裸数组**、server 侧返回 `{ keys: [...] }`。
/// 前端按 `{ keys }` 取值 ⇒ 桌面端拿到的是 **`Array.prototype.keys` 这个函数**
/// （数组的 `.keys` 是原型方法！）⇒ `setState(函数)` 被 React 当成 updater 调用
/// ⇒ `TypeError: Cannot convert undefined or null to object`，**整页白屏**。
///
/// 形状不一致**在任何门禁里都看不出来**：`check:api` 只校验命令名 / 路径 / 形参，
/// 从不校验返回体。⇒ 只能靠「**只有一处构造函数**」在结构上杜绝。
pub mod admin {
    use serde_json::{json, Value};

    use buddy_switch_core::modules::gateway_namespace::RelayTarget;
    use buddy_switch_core::modules::gateway_sources::{
        self, ReadyState, SourceKind, SourceSpec,
    };
    use buddy_switch_core::modules::product::{
        scope_of_qoder_region, scope_of_trae_region, scope_of_wb_region,
    };
    use buddy_switch_core::modules::qoder::region::QoderRegion;
    use buddy_switch_core::modules::region::Region;
    use buddy_switch_core::modules::trae::variant::TraeVariant;

    use super::apikey::UnifiedApiKeyStore;
    use super::state::UnifiedGatewayState;
    use crate::pool::RealmTag;

    /// `GET /api/unified-gateway/keys` 的响应体：`{ "keys": [ …脱敏… ] }`。
    ///
    /// ★ 字段名与两个既有网关的 `list_api_keys` **同形**（`{ keys: [...] }`），
    /// 前端消费方式一模一样 —— 不发明第三种形状。
    pub fn keys_list_payload(store: &UnifiedApiKeyStore) -> Value {
        let keys: Vec<Value> = store.list().iter().map(|record| record.masked()).collect();
        json!({ "keys": keys })
    }

    /// `GET /api/unified-gateway/config` 的响应体**中两处宿主共同的那部分**。
    ///
    /// ⚠️ **不含** `running` / `addr`：那两项来自各宿主自己的监听运行时
    /// （server 是 `unified_gateway_host::status()`，桌面端是 `UnifiedGatewayRuntime`）。
    /// 宿主在返回值上补这两个字段即可，**其余一律不得各自重写**。
    pub async fn config_payload(state: &UnifiedGatewayState) -> Value {
        let config = state.config_snapshot().await;
        let keys = state.keys.list();
        // 每个在册命名空间**此刻有几个账号**（全部在册，不只是已启用）——
        // 界面据此把「无账号」的命名空间标出来、不让勾选 / 不让授权给 Key。
        let all_sources = gateway_sources::all_sources();
        // 每个在册来源**此刻有几个账号**（全部在册，不只是已启用）——
        // 界面据此把「无账号」的命名空间标出来、不让勾选 / 不让授权给 Key。
        let accounts: serde_json::Map<String, Value> = all_sources
            .iter()
            .map(|spec| {
                (
                    spec.id.clone(),
                    json!(gateway_sources::account_count(spec)),
                )
            })
            .collect();
        // §9.1 四类来源统一载荷：前端命名空间页 / 密钥抽屉据此分 4 组、直接读健康态。
        let sources: Vec<Value> = all_sources
            .iter()
            .map(|spec| {
                let ready = gateway_sources::ready_state(spec);
                let models_count = match &spec.source {
                    buddy_switch_core::modules::gateway_sources::SourceRef::Provider { provider_id } => {
                        buddy_switch_core::modules::providers::runtime(provider_id).map(|rt| {
                            let filters = rt.model_filters.as_ref();
                            let mut shown: Vec<String> = rt
                                .models
                                .iter()
                                .map(|model| {
                                    filters
                                        .map(|f| f.display_model(model))
                                        .unwrap_or_else(|| model.clone())
                                })
                                .collect();
                            shown.sort();
                            shown.dedup();
                            shown.len()
                        })
                    }
                    _ => None,
                };
                json!({
                    "id": spec.id,
                    "kind": spec.kind.as_str(),
                    "labelKey": spec.label_key,
                    "enabled": config.is_enabled(&spec.id),
                    "usable": ready == ReadyState::Ok,
                    "readyState": ready.as_str(),
                    "accountCount": gateway_sources::account_count(spec),
                    "protocols": spec.protocols.iter().map(|p| p.as_str()).collect::<Vec<_>>(),
                    "modelsCount": models_count,
                    "conflict": spec.conflict,
                })
            })
            .collect();
        json!({
            "config": config,
            // **实际可用**的命名空间（已启用 ∩ 有账号），按命名空间表顺序。
            "namespaces": config
                .usable_namespaces()
                .iter()
                .map(|spec| spec.id.clone())
                .collect::<Vec<_>>(),
            "allNamespaces": super::config::known_ids(),
            "namespaceAccounts": Value::Object(accounts),
            "sources": sources,
            // 只给计数：明细走专门的 keys 命令（一个命令不承担两件事）
            "keys": {
                "total": keys.len(),
                "active": keys.iter().filter(|key| key.is_active()).count(),
            },
        })
    }

    // ─────────────────── 账号池总览（只读投影）───────────────────
    //
    // 统一网关**没有自己的池** —— 它按命名空间把请求分派到三条产品线各自的池
    // （`gateway_namespace::relay_target_of`）。管理面此前**完全没有池数据**
    // （只有 keys / config），前端「账号池」分区因此无从渲染。
    // 本组函数把三条产品线**已有的**池视图投影成一份跨平台汇总：
    // **纯投影，不新增任何选号 / 冷却判定**。

    /// 一组「已启用命名空间 → 同一个池」的归并结果。
    #[derive(Debug, Clone, PartialEq)]
    pub struct PoolGroup {
        /// 池标识 —— 作用域字面量（`wb-cn` / `trae-global` / `qoder-cn` / `doubao` / `kimi-cn` / 供应商 id）。
        pub target: String,
        /// 指向该池的**已启用**命名空间（命名空间表顺序；分组依据 = 去重后的 target）。
        pub namespaces: Vec<String>,
        /// 该组**首个**命名空间的中继目标 —— 取池数据时的依据。
        pub relay: RelayTarget,
        /// 来源类型（`platform` / `external` / `upstream` / `provider`）—— 决定池的 `platform` 字段。
        pub kind: SourceKind,
    }

    /// 中继目标 → **池标识**（唯一折算点；不另建映射表）。
    ///
    /// ★ Trae 刻意折算到**区域**（`variant.region()` → `trae-cn` / `trae-global`），
    /// 而不是变体自身：Trae 的账号库 / 冷却 / 积分缓存都按区域分家
    /// （core `trae::paths::scoped_file` → `scoped_file_for_region`），
    /// `traework-*` / `traecode-*` 只是同一本区域库的另外两条程序线
    /// ⇒ 它们与 `trae-*` 必须是**同一个池**（否则「看池」会列出两份互相打架的账号）。
    pub fn pool_target_of(relay: &RelayTarget) -> String {
        match relay {
            RelayTarget::Wb(region) => scope_of_wb_region(*region).as_str().to_string(),
            RelayTarget::Trae(variant) => scope_of_trae_region(variant.region()).as_str().to_string(),
            RelayTarget::Qoder(region) => scope_of_qoder_region(*region).as_str().to_string(),
            RelayTarget::External(provider) => provider.to_string(),
            // 上游账本 / 供应商：调用方在 `group_pools` 里用命名空间 id 作为 target，
            // 这里回退到内部 id（仅单测可能直接调用）。
            RelayTarget::Upstream(agent_id) => agent_id.clone(),
            RelayTarget::Provider(provider_id) => provider_id.clone(),
        }
    }

    /// 已启用来源按池归并（**纯函数**；顺序 = 注册表顺序 = 首次出现顺序）。
    ///
    /// 归并依据一律来自 [`SourceSpec::relay_target`]（+ [`pool_target_of`]），
    /// ⇒ 「哪条命名空间落在哪个池」与真实分派**同源**，不存在第二份映射。
    pub fn group_pools(specs: &[SourceSpec]) -> Vec<PoolGroup> {
        let mut groups: Vec<PoolGroup> = Vec::new();
        for spec in specs {
            let relay = spec.relay_target();
            let target = match &relay {
                RelayTarget::Upstream(_) | RelayTarget::Provider(_) => spec.id.clone(),
                other => pool_target_of(other),
            };
            match groups.iter_mut().find(|group| group.target == target) {
                Some(group) => group.namespaces.push(spec.id.clone()),
                None => groups.push(PoolGroup {
                    target,
                    namespaces: vec![spec.id.clone()],
                    relay,
                    kind: spec.kind,
                }),
            }
        }
        groups
    }

    /// 平台稳定标识：`wb` / `trae` / `qoder` / `external` / `upstream` / `provider`。
    fn platform_slug(target: &str, kind: SourceKind) -> &'static str {
        match kind {
            SourceKind::Upstream => "upstream",
            SourceKind::Provider => "provider",
            SourceKind::External => "external",
            SourceKind::Platform => match target {
                t if t.starts_with("wb-") => "wb",
                t if t.starts_with("trae-") => "trae",
                t if t.starts_with("qoder-") => "qoder",
                _ => "external",
            },
        }
    }

    /// 把各产品线账号行归并到**同一套规范字段**（向后兼容：原有字段全部保留）。
    ///
    /// 三产品线视图已经各自给了 `status` / `cooling` / `disabled` / `excluded`，
    /// 这里只做两件事：① 补齐缺失的规范布尔位（缺省 `false`，不拿 status 反推覆盖原值）；
    /// ② 把 `needsRelogin` / `needs_relogin` 两种写法、Qoder 的 `authDead` 归并出一个
    /// `needsRelogin`。状态文案仍以 `status` 为准（排除 > 禁用 > 冷却 的优先级由各产品视图给出）。
    fn normalize_account_row(row: Value) -> Value {
        let mut object = match row {
            Value::Object(map) => map,
            other => return other,
        };
        let status = object.get("status").and_then(Value::as_str).unwrap_or("available");
        let as_bool = |key: &str| object.get(key).and_then(Value::as_bool).unwrap_or(false);
        let disabled = as_bool("disabled");
        let excluded = as_bool("excluded");
        let cooling = as_bool("cooling");
        let needs_relogin = as_bool("needsRelogin") || as_bool("needs_relogin") || as_bool("authDead");
        object.insert("status".to_string(), json!(status));
        object.insert("disabled".to_string(), json!(disabled));
        object.insert("excluded".to_string(), json!(excluded));
        object.insert("cooling".to_string(), json!(cooling));
        object.insert("needsRelogin".to_string(), json!(needs_relogin));
        Value::Object(object)
    }

    /// 组装一个池对象 —— **唯一形状构造点**（两处宿主只调 [`pool_overview_payload`]，不各自拼装）。
    ///
    /// 计数从摘要对象**摊平**到顶层（`total` / `available` / `cooling` / `disabled` /
    /// `expired` / `zero_credits` / `total_credits`，Qoder 另有 `model_cooling`）；
    /// 账号行先经 [`normalize_account_row`] 归并到统一字段，再由前端按同一套列渲染 ——
    /// `credits: null` 必须保持 `null`：0 会被读成「这个账号没额度了」，而真相是「不可知」。
    pub fn pool_object(
        target: &str,
        namespaces: &[String],
        summary: Value,
        accounts: Vec<Value>,
        kind: SourceKind,
    ) -> Value {
        let platform = platform_slug(target, kind);
        let normalized: Vec<Value> = accounts.into_iter().map(normalize_account_row).collect();
        let mut object = serde_json::Map::new();
        object.insert("target".to_string(), json!(target));
        object.insert("platform".to_string(), json!(platform));
        object.insert("namespaces".to_string(), json!(namespaces));
        object.insert("accounts".to_string(), json!(normalized));
        if let Value::Object(counts) = summary {
            for (key, value) in counts {
                object.insert(key, value);
            }
        }
        Value::Object(object)
    }

    /// `GET /api/unified-gateway/pool-overview` 的响应体：`{ "pools": [ …按池分组… ] }`。
    ///
    /// ## 数据从哪来（**纯投影**）
    ///
    /// 池状态全部来自三条产品线**已有的**视图，本函数一行选号 / 冷却判定都不做：
    /// - WB → `Pool::summary` / `Pool::status_list`（与 `/status`、`gateway_status` 同一对函数）；
    /// - Trae → `TraePool::summary` / `TraePool::status_list`（与 `trae_gateway_status` 同一对）；
    /// - Qoder → `QoderPool::summary` / `QoderPool::accounts_view`（与 `qoder_gateway_status` 同一对）。
    ///
    /// 只列**已启用**命名空间指向的池（未启用段不出现）；多条命名空间共用一个池时
    /// 只出一条（见 [`group_pools`] 的 `namespaces`）。
    pub async fn pool_overview_payload() -> Value {
        let specs = super::state::shared_state()
            .config_snapshot()
            .await
            .usable_namespaces();
        let mut pools: Vec<Value> = Vec::new();
        for group in group_pools(&specs) {
            pools.push(pool_of(&group).await);
        }
        json!({ "pools": pools })
    }

    /// 取一个池的状态并组装（分派依据 = 分组时记下的 `relay`）。
    async fn pool_of(group: &PoolGroup) -> Value {
        let (summary, accounts) = match &group.relay {
            RelayTarget::Wb(region) => wb_pool(*region).await,
            RelayTarget::Trae(variant) => trae_pool(*variant).await,
            RelayTarget::Qoder(region) => qoder_pool(*region).await,
            RelayTarget::External(provider) => external_pool(provider).await,
            RelayTarget::Upstream(agent_id) => upstream_pool(&group.target, agent_id).await,
            RelayTarget::Provider(provider_id) => provider_pool(provider_id).await,
        };
        pool_object(
            &group.target,
            &group.namespaces,
            summary,
            accounts,
            group.kind,
        )
    }

    /// 上游账本（P2）：行 = 该 agent 的账号（凭据不落出来），冷却取 `gateway_rests` 快照。
    async fn upstream_pool(source_id: &str, agent_id: &str) -> (Value, Vec<Value>) {
        use buddy_switch_core::modules::gateway_rests;
        let now = buddy_switch_core::modules::config::now_ms();
        let accounts = gateway_sources::upstream_accounts(agent_id);
        let resting = gateway_rests::resting_until_ms(source_id, now);
        let mut total = 0usize;
        let mut available = 0usize;
        let mut cooling = 0usize;
        let mut disabled = 0usize;
        let mut expired = 0usize;
        let mut rows = Vec::new();
        for account in accounts {
            total += 1;
            let has_credential = !account.credential.trim().is_empty();
            let status = if !account.enabled {
                disabled += 1;
                "disabled"
            } else if !has_credential {
                expired += 1;
                "expired"
            } else if resting.contains_key(&account.id) {
                cooling += 1;
                "cooling"
            } else {
                available += 1;
                "available"
            };
            rows.push(json!({
                "uid": account.id,
                "name": account.name,
                "credits": null,
                "status": status,
                "cooling": resting.contains_key(&account.id),
                "disabled": !account.enabled,
                "excluded": false,
                "needsRelogin": account
                    .last_error
                    .as_deref()
                    .map(buddy_switch_core::modules::gateway_sources::is_auth_error)
                    .unwrap_or(false),
                "lastError": account.last_error,
            }));
        }
        (
            json!({
                "total": total,
                "available": available,
                "cooling": cooling,
                "disabled": disabled,
                "expired": expired,
                "zero_credits": 0,
                "total_credits": 0.0,
            }),
            rows,
        )
    }

    /// 供应商（P3）：单凭据，一行；额度不可知（`credits: null`）。
    async fn provider_pool(provider_id: &str) -> (Value, Vec<Value>) {
        let Some(runtime) = buddy_switch_core::modules::providers::runtime(provider_id) else {
            return (json!({"total": 0, "available": 0}), Vec::new());
        };
        let has_key = !runtime.api_key.trim().is_empty()
            || runtime
                .slots
                .values()
                .any(|slot| slot.api_key.as_deref().map(str::trim).is_some_and(|k| !k.is_empty()));
        let (status, available, disabled, expired) = if !runtime.enabled {
            ("disabled", 0, 1, 0)
        } else if !has_key {
            ("expired", 0, 0, 1)
        } else {
            ("available", 1, 0, 0)
        };
        let rows = vec![json!({
            "uid": runtime.id,
            "name": runtime.name,
            "credits": null,
            "status": status,
            "cooling": false,
            "disabled": !runtime.enabled,
            "excluded": false,
            "needsRelogin": runtime.enabled && !has_key,
        })];
        (
            json!({
                "total": 1,
                "available": available,
                "cooling": 0,
                "disabled": disabled,
                "expired": expired,
                "zero_credits": 0,
                "total_credits": 0.0,
            }),
            rows,
        )
    }

    /// 外部平台（豆包）：直接读积分来源账号库，**不碰凭据**。
    ///
    /// 账号可用性与网关选号同源（`external_credits::gateway_account_routable`），
    /// 因此「池里显示可用」与「请求真的会被路由到它」不会各说各话。
    async fn external_pool(provider: &str) -> (Value, Vec<Value>) {
        let provider = match crate::external::Provider::parse(provider) {
            Ok(provider) => provider,
            Err(_) => return (json!({"total": 0, "available": 0}), Vec::new()),
        };
        let listed =
            buddy_switch_core::modules::external_credits::list_accounts_for(Some(provider.key()))
                .unwrap_or_else(|_| json!({"accounts": []}));
        let balances: std::collections::HashMap<String, (String, Option<i64>)> = listed
            .get("accounts")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(|row| {
                        let id = row.get("id").and_then(Value::as_str)?.to_string();
                        let name = row.get("name").and_then(Value::as_str)?.to_string();
                        let credits = row.get("remaining").and_then(|value| {
                            value
                                .as_i64()
                                .or_else(|| value.as_f64().map(|number| number as i64))
                        });
                        Some((id, (name, credits)))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let gateway =
            buddy_switch_core::modules::external_credits::gateway_accounts(provider.key())
                .unwrap_or_default();
        let now = chrono::Utc::now().timestamp_millis();
        let mut total = 0usize;
        let mut available = 0usize;
        let mut cooling = 0usize;
        let mut disabled = 0usize;
        let mut expired = 0usize;
        let mut zero_credits = 0usize;
        let mut total_credits = 0f64;
        let mut rows = Vec::new();
        for account in gateway {
            total += 1;
            let routable = buddy_switch_core::modules::external_credits::gateway_account_routable(
                &account, now,
            );
            let status = if !account.enabled {
                disabled += 1;
                "disabled"
            } else if account.state == "needs_login" {
                expired += 1;
                "expired"
            } else if account.state == "rate_limited" {
                cooling += 1;
                "cooling"
            } else if account.state == "needs_verification" {
                cooling += 1;
                "needs_verification"
            } else if routable {
                available += 1;
                "available"
            } else {
                cooling += 1;
                "cooling"
            };
            let (name, credits) = balances
                .get(&account.id)
                .cloned()
                .unwrap_or_else(|| (account.name.clone(), None));
            if credits == Some(0) {
                zero_credits += 1;
            }
            if let Some(value) = credits {
                total_credits += value as f64;
            }
            rows.push(json!({
                "uid": account.id,
                "name": name,
                "credits": credits,
                "status": status,
            }));
        }
        (
            json!({
                "total": total,
                "available": available,
                "cooling": cooling,
                "disabled": disabled,
                "expired": expired,
                "zero_credits": zero_credits,
                "total_credits": total_credits,
            }),
            rows,
        )
    }

    /// WorkBuddy：与账号库对齐（同 `gateway_status`，否则「刚导入、还没发过请求」的账号不在池里）
    /// 后，取**该域**的摘要与账号。
    ///
    /// ★ 账号行按 `realm` 过滤 —— 与 `summary(now, Some(realm))` 的域过滤**同一口径**
    /// （否则计数与行数会互相打架；`realm = "unknown"` 的游离条目两侧都不算）。
    async fn wb_pool(region: Region) -> (Value, Vec<Value>) {
        let state = <crate::WbGateway as crate::GatewayProduct>::shared_state();
        let now = crate::timeutil::now_ms();
        let realm = match region {
            Region::Cn => RealmTag::Cn,
            Region::Global => RealmTag::Global,
        };
        let mut pool = state.pool.write().await;
        crate::state::sync_pool_with_accounts(&mut pool);
        let summary = serde_json::to_value(pool.summary(now, Some(realm))).unwrap_or(Value::Null);
        let realm_key = crate::pool::realm_key(Some(realm));
        let accounts = pool
            .status_list(now)
            .into_iter()
            .filter(|row| row["realm"].as_str() == Some(realm_key))
            .collect();
        (summary, accounts)
    }

    /// Trae：池按**变体**取（分组首个命名空间的变体）。同一区域的三条程序线读的是
    /// 同一本区域库 / 同一份冷却（见 [`pool_target_of`]）⇒ 取哪个变体都得到同一份数据。
    async fn trae_pool(variant: TraeVariant) -> (Value, Vec<Value>) {
        let state = <crate::trae::TraeGateway as crate::GatewayProduct>::shared_state();
        // ★ Trae 的池用**秒**（与 `trae::now_secs` / 冷却文件同口径），不是毫秒。
        let now = crate::trae::now_secs();
        let (summary, accounts) = {
            let mut pools = state.pools.lock().await;
            let pool = pools
                .entry(variant)
                .or_insert_with(|| crate::trae::pool::TraePool::for_variant(variant));
            pool.sync_for(variant);
            (
                serde_json::to_value(pool.summary(now)).unwrap_or(Value::Null),
                pool.status_list(now),
            )
        };
        (summary, accounts)
    }

    /// Qoder：区域池的摘要（含 Qoder 独有的一格 `model_cooling` —— 上游 429 是**按模型**
    /// 报的，与账号级 `cooling` 正交，有现成字段故一并透出）。
    async fn qoder_pool(region: QoderRegion) -> (Value, Vec<Value>) {
        let state = <crate::qoder::QoderGateway as crate::GatewayProduct>::shared_state();
        let now = buddy_switch_core::modules::config::now_ms();
        let mut pools = state.pools.lock().await;
        let pool = pools.entry(region).or_default();
        pool.sync_for(region);
        (pool.summary(now), pool.accounts_view(now))
    }

    // ─────────────────── 请求日志聚合（跨三产品线日志环的只读投影）───────────────────
    //
    // 统一网关**不另建日志环**：统一入口的请求经 `routes::dispatch_with_fallback` 进入
    // 三条产品线既有的中继实现，中继层已把每条请求写进对应产品的 `RequestLog`
    // （`RequestMeta.key_scope = "unified"` 标记统一入口来源，见 `logging.rs`）。
    // 管理面若只读 WB 环（`get_gateway_logs`），Trae / Qoder 命名空间的请求在 v4
    // 「请求日志」子视图里整体消失 —— 这正是独立网关并入统一网关后要补的缺口。
    // 本组函数把三个环**合并排序**成一份只读投影：不重复记录、不改变各产品环，
    // 桌面端与 server 两处宿主共用同一构造点（与 pool_overview 同纪律）。

    /// 合并 WB / Trae / Qoder 三个日志环并按 `ts` **倒序**（**纯函数**）。
    ///
    /// 缺 `ts` 的旧条目按 0 参与排序（稳定排在最后）；同 `ts` 保持入参顺序
    /// （WB → Trae → Qoder），`sort_by` 是稳定排序。
    pub fn merge_log_lists(wb: Vec<Value>, trae: Vec<Value>, qoder: Vec<Value>) -> Vec<Value> {
        let mut merged = Vec::with_capacity(wb.len() + trae.len() + qoder.len());
        merged.extend(wb);
        merged.extend(trae);
        merged.extend(qoder);
        merged.sort_by(|a, b| {
            let ta = a.get("ts").and_then(Value::as_i64).unwrap_or(0);
            let tb = b.get("ts").and_then(Value::as_i64).unwrap_or(0);
            tb.cmp(&ta)
        });
        merged
    }

    /// `GET /api/unified-gateway/logs` 的响应体：`{ "logs": [ …三产品环合并倒序… ] }`。
    ///
    /// 三个环都是进程内 `Arc<RequestLog>`（与 `get_gateway_logs` /
    /// `get_trae_gateway_logs` / `get_qoder_gateway_logs` 同源），这里只做跨环聚合。
    /// 统一入口与独立兼容端口的请求都在环内（按 `keyScope` 区分来源），
    /// 因此本投影同时覆盖「统一网关 57892」与保留的独立兼容入口。
    pub fn logs_payload() -> Value {
        let wb = <crate::WbGateway as crate::GatewayProduct>::shared_state().log.list();
        let trae = <crate::trae::TraeGateway as crate::GatewayProduct>::shared_state()
            .log
            .list();
        let qoder = <crate::qoder::QoderGateway as crate::GatewayProduct>::shared_state()
            .log
            .list();
        json!({ "logs": merge_log_lists(wb, trae, qoder) })
    }

    /// `POST /api/unified-gateway/rests/clear` 的响应体：显式清掉上游 / 供应商冷却台账里的 rest。
    ///
    /// - `source_id` + `member` 都非空 ⇒ 只清该成员；
    /// - 只有 `source_id` ⇒ 清该来源全部成员；
    /// - 都为空 ⇒ 清全部（管理面「清除错误」显式操作，§5.4）。
    pub fn clear_rests_payload(source_id: Option<&str>, member: Option<&str>) -> Value {
        use buddy_switch_core::modules::gateway_rests;
        let source = source_id.map(str::trim).filter(|s| !s.is_empty());
        let member = member.map(str::trim).filter(|s| !s.is_empty());
        match (source, member) {
            (Some(source), Some(member)) => gateway_rests::clear_member(source, member),
            (Some(source), None) => gateway_rests::clear_source(source),
            (None, None) => gateway_rests::clear_all(),
            (None, Some(_)) => {}
        }
        json!({ "ok": true, "rests": gateway_rests::snapshot() })
    }
}

/// 组装统一网关的路由（**只挂 [`UnifiedGateway::OWNED_PATHS`] 里声明过的路径**）。
pub fn router(state: UnifiedGatewayState) -> axum::Router {
    use axum::routing::{get, post};
    crate::privacy_mask::ensure_installed();
    // 请求体上限在 **router 构建期**固化：改配置需重启（与两个既有网关同款语义）。
    let body_limit = state.body_limit_bytes;
    axum::Router::new()
        .merge(crate::health_routes(routes::health))
        .route("/status", get(routes::status))
        .route("/v1/models", get(routes::models))
        // ★ 三个 LLM 端点：**共用一份分派**（`relay_llm`），差异只有错误体形状与 Trae 是否支持。
        .route("/v1/chat/completions", post(routes::chat_completions))
        .route("/v1/messages", post(routes::messages))
        .route("/v1/responses", post(routes::responses))
        // ★ 业务转发：命名空间来自**统一 Key 的 `biz_namespace`**（没有模型名可解析）。
        //   **同时接 GET 与 POST** —— 白名单里两种方法混在一起，只挂 POST 会让
        //   GET-only 的路径（`/activity/growth/streak`）经网关不可达（真实环境实测）。
        .route("/biz/*path", get(routes::biz).post(routes::biz))
        // P4 B7：浏览器来源守卫（拒绝网页调用 / DNS rebinding）。
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::browser_guard::guard::<UnifiedGatewayState>,
        ))
        .layer(axum::extract::DefaultBodyLimit::max(body_limit))
        .with_state(state)
    // 不设 fallback：宿主可能把它 merge 进更大的 Router。
}

/// 用**调用方提供的**状态启动独立监听（与 [`crate::spawn_listener_with_state`] 同款语义）。
///
/// - 监听地址 / 端口 / 是否允许非回环均取自状态内的配置快照；
/// - 非回环地址需 `allow_non_loopback`（否则明确拒绝，并说明为什么）；
/// - 端口占用 / 地址非法时返回**可读错误**（不是 panic）。
pub async fn spawn_listener_with_state(
    state: UnifiedGatewayState,
) -> anyhow::Result<GatewayHandle> {
    let config = state.config_snapshot().await;
    let bind_addr = config.bind_addr.clone();
    let port = config.port;

    let ip: IpAddr = bind_addr.parse().map_err(|_| {
        anyhow::anyhow!("统一网关监听地址无效：{bind_addr}（应为 IPv4/IPv6 字面量）")
    })?;

    if !ip.is_loopback() && !config.allow_non_loopback {
        return Err(anyhow::anyhow!(
            "已拒绝监听非回环地址 {bind_addr}：局域网内任何设备都可消耗你的额度，\
             请确认可信网络后，在设置中显式开启『允许局域网访问』再重试"
        ));
    }

    let addr = SocketAddr::new(ip, port);
    let listener = TcpListener::bind(addr).await.map_err(|error| {
        anyhow::anyhow!(
            "无法监听 {addr}：端口可能被占用或不可用（{error}）。\
             注意 5789x 一段已排满：57890 界面 · 57891 WB 网关 · 57893 hook · 57894 Trae 网关 · 57895 Qoder 网关，另有 8899 Trae 登录代理。"
        )
    })?;
    let local = listener.local_addr().unwrap_or(addr);

    let app = router(state);

    let (tx, rx) = oneshot::channel::<()>();
    let join = tokio::spawn(async move {
        crate::socket_stats::serve_router(listener, app, async move {
            let _ = rx.await;
        })
        .await;
    });

    Ok(GatewayHandle::new(local, tx, join))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GatewayProduct;
    use buddy_switch_core::modules::gateway_sources::{SourceKind, SourceSpec};

    /// §5.4：显式清除入口按 source + member 清掉对应 rest，返回 `{ ok, rests }` 形状。
    #[test]
    fn clear_rests_payload_clears_member_and_source() {
        use buddy_switch_core::modules::gateway_rests::{self, RestReason};
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-rests-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let _guard = crate::test_env::HomeEnvGuard::set(dir.clone());
        let source = format!("test-clear-rests-{}", uuid::Uuid::new_v4().simple());
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        gateway_rests::note_failure(&source, "m1", RestReason::RateLimit, Some(600), now);
        gateway_rests::note_failure(&source, "m2", RestReason::Quota, Some(600), now);

        let payload = super::admin::clear_rests_payload(Some(&source), Some("m1"));
        assert_eq!(payload["ok"], true);
        assert!(payload["rests"].is_object());
        let left = gateway_rests::snapshot();
        let members = left["rests"][source.as_str()].as_object();
        assert!(
            members.map(|m| !m.contains_key("m1")).unwrap_or(true),
            "m1 的 rest 应被清除：{left}"
        );
        assert!(
            members.map(|m| m.contains_key("m2")).unwrap_or(false),
            "未指定的 m2 应保留：{left}"
        );

        let payload = super::admin::clear_rests_payload(Some(&source), None);
        assert_eq!(payload["ok"], true);
        let left = gateway_rests::snapshot();
        assert!(
            left["rests"].get(source.as_str()).is_none(),
            "只给 source 时整源清除：{left}"
        );
    }

    fn temp_state(tag: &str) -> (UnifiedGatewayState, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-unified-{tag}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let state = UnifiedGatewayState::with_keys(
            UnifiedGatewayConfig::default(),
            UnifiedApiKeyStore::new(dir.join("keys.json")),
        );
        (state, dir)
    }

    /// ★★ 管理面响应体的**形状护栏**（钉住 [`admin`] 的两个构造函数）。
    ///
    /// ## 这条守的是实测事故
    ///
    /// `list_unified_api_keys` 曾在 tauri 侧返回裸数组、server 侧返回 `{ keys: […] }`；
    /// 前端按 `{ keys }` 取 ⇒ 桌面端拿到 `Array.prototype.keys`（**函数**）
    /// ⇒ `setState(函数)` 被 React 当 updater 调用 ⇒ 整页白屏。
    /// 形状不一致**任何门禁都抓不到**，故用测试把「唯一构造函数」的输出钉死：
    /// 谁把 `keys` 从**数组**改成别的形状（或索性返回裸数组），本用例立刻红。
    #[tokio::test]
    async fn admin_payloads_pin_the_documented_shape() {
        let (state, dir) = temp_state("admin-shape");
        let keys = super::admin::keys_list_payload(&state.keys);
        assert!(
            keys.is_object(),
            "keys 载荷必须是**对象** `{{ keys: [...] }}`（裸数组曾让桌面端整页白屏）：{keys}"
        );
        assert!(
            keys["keys"].is_array(),
            "keys 载荷里必须有 `keys` **数组**：{keys}"
        );

        let config = super::admin::config_payload(&state).await;
        for field in [
            "config",
            "namespaces",
            "allNamespaces",
            "namespaceAccounts",
            "sources",
            "keys",
        ] {
            assert!(
                config.get(field).is_some(),
                "config 载荷缺字段 `{field}`（两处宿主与前端都按它取值）：{config}"
            );
        }
        assert!(config["namespaces"].is_array());
        assert!(config["allNamespaces"].is_array());
        assert!(
            config["namespaceAccounts"].is_object(),
            "namespaceAccounts 必须是 `{{ 命名空间 id → 账号数 }}` 对象：{config}"
        );
        // 每个在册命名空间都有一格计数（前端据此禁用无账号命名空间的勾选 / 授权）。
        // §9.1 四类来源载荷：每条至少含 id / kind / readyState / protocols / conflict。
        let sources = config["sources"].as_array().expect("sources 必须是数组");
        assert!(
            sources.len() >= 9,
            "至少含平台 6 + 外部 3：{}",
            sources.len()
        );
        for source in sources {
            for field in ["id", "kind", "labelKey", "enabled", "usable", "readyState", "protocols", "conflict"] {
                assert!(
                    source.get(field).is_some(),
                    "sources 条目缺字段 `{field}`：{source}"
                );
            }
        }
        for id in config["allNamespaces"].as_array().unwrap() {
            let id = id.as_str().unwrap();
            assert!(
                config["namespaceAccounts"][id].is_u64(),
                "namespaceAccounts 缺 `{id}` 的计数：{config}"
            );
        }
        assert!(config["keys"]["total"].is_number());
        assert!(config["keys"]["active"].is_number());
        // ⚠️ 这两个字段**刻意不在共享载荷里**（各宿主自己补），
        //    这里断言它缺席 ⇒ 谁把它塞进共享层，本用例会提醒他核对两处宿主。
        assert!(
            config.get("running").is_none(),
            "running 应由各宿主补，不在共享载荷里"
        );
        assert!(
            config.get("addr").is_none(),
            "addr 应由各宿主补，不在共享载荷里"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★★ 账号池总览的**分组**：已启用命名空间按 `relay_target_of` 归并到池；
    /// 扩展层四条（`traework-*` / `traecode-*`）必须归并进 Trae 的**两个区域池**。
    ///
    /// 可证伪：把 `admin::pool_target_of` 改成拿 `spec.id` 当池标识 ⇒ 第二个断言的池数
    /// 变成 10（每条命名空间各算一个池）立即变红；改成 `variant.as_str()` ⇒ 第一个断言的
    /// 目标序列变成 `trae_merged` 这类变体标识，同样红。
    #[test]
    fn pool_groups_merge_extension_namespaces_into_the_trae_region_pools() {
        use buddy_switch_core::modules::gateway_namespace;
        use buddy_switch_core::modules::gateway_sources::all_sources;

        // 默认启用集 = 平台默认 6 条 ⇒ 6 个池，每条命名空间一个。
        let all_sources = all_sources();
        let defaults: Vec<SourceSpec> = all_sources
            .iter()
            .filter(|spec| spec.default_on)
            .cloned()
            .collect();
        let groups = super::admin::group_pools(&defaults);
        assert_eq!(
            groups.iter().map(|group| group.target.clone()).collect::<Vec<_>>(),
            vec![
                "wb-cn",
                "wb-global",
                "trae-cn",
                "trae-global",
                "qoder-cn",
                "qoder-global"
            ],
            "池标识必须是作用域字面量（由 relay_target 折算，不另建映射表）"
        );
        assert!(
            groups.iter().all(|group| group.namespaces.len() == 1),
            "默认集里不该有两条命名空间共用一个池"
        );

        // 静态表 = 6 条平台 + 3 条外部（豆包 / Loomy / 小浣熊）；每条各成一个池。
        let static_specs: Vec<SourceSpec> = all_sources
            .iter()
            .filter(|spec| matches!(spec.kind, SourceKind::Platform | SourceKind::External))
            .cloned()
            .collect();
        assert_eq!(
            static_specs.len(),
            9,
            "静态命名空间 = 6 条平台 + 3 条外部（doubao / loomy / raccoon）"
        );
        assert_eq!(
            static_specs
                .iter()
                .filter(|spec| !spec.default_on)
                .map(|spec| spec.id.as_str())
                .collect::<Vec<_>>(),
            vec!["doubao", "loomy", "raccoon"],
            "只有外部 3 条不进默认集"
        );
        let groups = super::admin::group_pools(&static_specs);
        assert_eq!(
            groups.len(),
            9,
            "每个作用域 / 外部平台各成一个池：{:?}",
            groups.iter().map(|group| group.target.clone()).collect::<Vec<_>>()
        );
        let trae_cn = groups
            .iter()
            .find(|group| group.target == "trae-cn")
            .unwrap();
        assert_eq!(trae_cn.namespaces, vec!["trae-cn".to_string()]);
        let trae_global = groups
            .iter()
            .find(|group| group.target == "trae-global")
            .unwrap();
        assert_eq!(trae_global.namespaces, vec!["trae-global".to_string()]);
        for external in ["doubao", "loomy", "raccoon"] {
            let group = groups
                .iter()
                .find(|group| group.target == external)
                .unwrap_or_else(|| panic!("{external} 必须自成一个池"));
            assert_eq!(group.namespaces, vec![external.to_string()]);
        }
        // 退役的四条**不得**再出现（它们指向已卸载的客户端）。
        for retired in [
            "traework-cn",
            "traework-global",
            "traecode-cn",
            "traecode-global",
        ] {
            assert!(
                gateway_namespace::parse(retired).is_none(),
                "退役命名空间 {retired} 仍在册"
            );
        }
    }

    /// ★★ 池对象形状：计数从摘要**摊平**到顶层、账号行**原样**透出
    /// （`credits: null` 不许被 0 顶替）。
    ///
    /// 可证伪：把计数嵌回 `summary` 子对象（前端按 `pool.total` 取 ⇒ 全 0）⇒ 计数断言红；
    /// 把 `credits` 的 `null` 兜成 0 ⇒ 最后一条断言红。
    #[test]
    fn pool_object_flattens_summary_and_keeps_null_credits() {
        let object = super::admin::pool_object(
            "qoder-cn",
            &["qoder-cn".to_string()],
            serde_json::json!({
                "total": 2,
                "available": 1,
                "cooling": 0,
                "disabled": 1,
                "expired": 0,
                "zero_credits": 0,
                "total_credits": 0,
                "model_cooling": 1,
            }),
            vec![serde_json::json!({
                "uid": "u1",
                "name": "jackey",
                "status": "available",
                "credits": serde_json::Value::Null,
            })],
            SourceKind::Platform,
        );
        assert!(
            object.is_object(),
            "池对象必须是对象（裸数组曾让桌面端整页白屏）：{object}"
        );
        assert_eq!(object["target"], "qoder-cn");
        assert_eq!(object["namespaces"][0], "qoder-cn");
        assert_eq!(
            object["total"], 2,
            "计数必须摊平到池对象顶层（前端按 `pool.total` 取）"
        );
        assert_eq!(object["available"], 1);
        assert_eq!(object["disabled"], 1);
        assert_eq!(
            object["model_cooling"], 1,
            "Qoder 的按模型冷却计数应一并透出"
        );
        assert_eq!(object["accounts"][0]["uid"], "u1");
        assert_eq!(
            object["accounts"][0]["credits"],
            serde_json::Value::Null,
            "credits 不可知必须保持 null（0 会被读成「这个账号没额度了」）"
        );
    }

    /// ★★ 护栏：**统一网关的路由必须真的能构建出来，且真的能应答**。
    ///
    /// ## 为什么必须有这条（血的教训，同 `lib.rs` 的同款用例）
    ///
    /// `cargo check` / `cargo build` 全绿、`OWNED_PATHS` 声明齐全、字符串断言也全绿，
    /// 但 axum 语法不对（如把 0.7 的 `*path` 写成 0.8 的 `{*path}`）⇒ **router 构建期 panic**
    /// ⇒ 网关根本起不来，而编译期完全测不出来。故本用例**真的构建 router 并真的发一条请求**。
    #[tokio::test]
    async fn router_builds_and_answers_both_health_paths() {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt; // oneshot

        let (state, dir) = temp_state("router");

        // ★ 两个路径都必须 200，且返回体逐字相同（同一个处理器）。
        let mut bodies = Vec::new();
        for path in crate::HEALTH_PATHS {
            let app = router(state.clone());
            let response = app
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .expect("router 必须能构建并响应（构建期 panic 会让网关完全起不来）");
            assert_eq!(
                response.status(),
                axum::http::StatusCode::OK,
                "{path} 必须 200"
            );

            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(body["service"], "unified-gateway");
            assert_eq!(body["running"], true);
            assert_eq!(
                body["namespaces"].as_array().unwrap().len(),
                6,
                "默认启用集应是派生层 6 条（3 平台 × 2 区域）"
            );
            bodies.push(bytes.to_vec());
        }
        assert_eq!(
            bodies[0], bodies[1],
            "`/health` 与 `/healthz` 必须由同一个处理器产出（返回体逐字相同）"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★ 未声明的业务端点**在本端口是 404** —— 不是「假装能用」。
    ///
    /// 可证伪：往 `router()` 里加一条 `/v1/chat/completions` 却忘了更新 `OWNED_PATHS`
    /// （或反过来）⇒ 本用例的两侧断言至少一条变红。
    #[tokio::test]
    async fn business_endpoints_are_not_mounted_yet() {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt;

        let (state, dir) = temp_state("404");
        let app = router(state);

        // ★ 七个路径**全部已挂** —— 声明与实现两侧必须一致（加路由忘改 OWNED_PATHS，
        //   泛型层就会拿一份过期的所有权去判断两个 router 能否 merge）。
        assert_eq!(
            UnifiedGateway::OWNED_PATHS,
            &[
                "/health",
                "/healthz",
                "/status",
                "/v1/models",
                "/v1/chat/completions",
                "/v1/messages",
                "/v1/responses",
                "/biz/*path",
            ],
            "路由表变更必须同步本断言与 OWNED_PATHS（两侧一起改）"
        );
        // ★ 不设 fallback：未知路径必须 404 —— 否则宿主把它 merge 进更大的 Router 时
        //   会把别人的路径一起吞掉（axum 同路径 merge 是运行期 panic，fallback 则是静默吞）。
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/definitely-not-a-route")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            axum::http::StatusCode::NOT_FOUND,
            "未知路径必须 404（说明没有 fallback 会吞掉宿主的其它路由）"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 声明过的路径都真的挂上了（防「声明与实现脱节」，同 `lib.rs` 的既有护栏口径）。
    #[tokio::test]
    async fn every_owned_path_is_actually_mounted() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::ServiceExt;

        let (state, dir) = temp_state("owned");
        let app = router(state);

        for path in UnifiedGateway::OWNED_PATHS {
            let response = app
                .clone()
                .oneshot(Request::builder().uri(*path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_ne!(
                response.status(),
                StatusCode::NOT_FOUND,
                "{path} 声明了所有权却没挂上 —— handler 写了但没人调（本项目已出过三次同类事故）"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★★ **真机验证**：真的起监听、走**真实 TCP** 打一条 HTTP 请求。
    ///
    /// 与上一条的区别：那条走 `tower::oneshot`（不碰 socket），本条走真实 socket。
    /// 本仓的纪律是「**路由在不在册要真的发一条请求**」—— 曾出现「`cargo check` 全绿、
    /// `OWNED_PATHS` 齐全、字符串断言全绿，但网关根本起不来」的 bug，只有真打一条才能暴露。
    ///
    /// 端口用 `0`（内核分配）⇒ 不与并发跑的其它测试抢固定端口（本沙箱踩过「抢端口假红」）。
    #[tokio::test]
    async fn listener_serves_http_on_a_real_socket() {
        let (mut state, dir) = temp_state("tcp");
        {
            let mut config = state.config_snapshot().await;
            config.port = 0; // 内核分配
            config.enabled = true;
            state.set_config(config).await;
        }
        state.body_limit_bytes = crate::state::body_limit_bytes(8);

        let handle = spawn_listener_with_state(state).await.expect("应能起监听");
        let addr = handle.addr();
        assert_ne!(addr.port(), 0, "端口 0 应由内核分配成真实端口");

        let response = reqwest::get(format!("http://{addr}/health"))
            .await
            .expect("真实 HTTP 请求应成功（起不来会在这里连不上）");
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        let body: serde_json::Value = response.json().await.expect("响应应是 JSON");
        assert_eq!(body["service"], "unified-gateway");
        assert_eq!(body["enabled"], true);

        // 已挂的业务端点：真实端口上**存在**（无凭据 ⇒ 401，而不是 404）
        let unauthorized = reqwest::Client::new()
            .post(format!("http://{addr}/v1/chat/completions"))
            .body("{}")
            .send()
            .await
            .expect("请求应送达");
        assert_eq!(
            unauthorized.status(),
            reqwest::StatusCode::UNAUTHORIZED,
            "/v1/chat/completions 已挂上，缺凭据应是 401 而不是 404"
        );

        // `/v1/messages` 与 `/v1/responses` 也已挂上（无凭据 ⇒ 401）
        for path in ["/v1/messages", "/v1/responses"] {
            let response = reqwest::Client::new()
                .post(format!("http://{addr}{path}"))
                .body("{}")
                .send()
                .await
                .expect("请求应送达");
            assert_eq!(
                response.status(),
                reqwest::StatusCode::UNAUTHORIZED,
                "{path} 已挂上，缺凭据应是 401 而不是 404"
            );
        }

        // `/biz/*path` 也已挂上（无凭据 ⇒ 401）
        let biz = reqwest::Client::new()
            .post(format!("http://{addr}/biz/anything"))
            .body("{}")
            .send()
            .await
            .expect("请求应送达");
        assert_eq!(biz.status(), reqwest::StatusCode::UNAUTHORIZED);

        // ★ 未知路径：真实端口上必须 404（证明没有 fallback）
        let not_found = reqwest::Client::new()
            .post(format!("http://{addr}/definitely-not-a-route"))
            .body("{}")
            .send()
            .await
            .expect("请求应送达");
        assert_eq!(not_found.status(), reqwest::StatusCode::NOT_FOUND);

        handle.shutdown().await;
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★ 非回环监听必须被拒绝（除非显式允许）—— 与两个既有网关同款安全默认。
    #[tokio::test]
    async fn non_loopback_bind_is_refused_without_the_flag() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-unified-bind-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        // 用一个几乎不可能被占用的端口；拒绝发生在 bind **之前**，故不会真的占端口
        let config = UnifiedGatewayConfig {
            bind_addr: "0.0.0.0".to_string(),
            allow_non_loopback: false,
            port: 57997,
            ..Default::default()
        };
        let state =
            UnifiedGatewayState::with_keys(config, UnifiedApiKeyStore::new(dir.join("keys.json")));

        // 不用 `expect_err`：它要求 `Ok` 侧实现 `Debug`，而 `GatewayHandle` 刻意不实现
        // （持有 shutdown sender / join handle，没有可读的 Debug 形态）。
        let error = match spawn_listener_with_state(state).await {
            Ok(_handle) => panic!("未开启 allow_non_loopback 时必须拒绝"),
            Err(error) => error,
        };
        let message = error.to_string();
        assert!(
            message.contains("允许局域网访问"),
            "错误文案要给出出路：{message}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★ 非法监听地址 ⇒ **可读错误**（不是 panic）。
    #[tokio::test]
    async fn invalid_bind_addr_yields_a_readable_error() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-unified-badaddr-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let config = UnifiedGatewayConfig {
            bind_addr: "not-an-ip".to_string(),
            ..Default::default()
        };
        let state =
            UnifiedGatewayState::with_keys(config, UnifiedApiKeyStore::new(dir.join("keys.json")));

        let error = match spawn_listener_with_state(state).await {
            Ok(_handle) => panic!("非法地址必须报可读错误"),
            Err(error) => error,
        };
        assert!(error.to_string().contains("监听地址无效"), "{error}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 三产品日志环合并必须：① 不丢条目；② 按 `ts` 倒序；③ 缺 `ts` 的旧条目兜底排尾。
    #[test]
    fn merge_log_lists_merges_three_rings_and_sorts_desc() {
        let wb = vec![
            serde_json::json!({ "ts": 100, "model": "wb-old" }),
            serde_json::json!({ "ts": 300, "model": "wb-new" }),
        ];
        let trae = vec![serde_json::json!({ "ts": 200, "model": "trae" })];
        let qoder = vec![serde_json::json!({ "ts": 400, "model": "qoder" })];

        let merged = admin::merge_log_lists(wb, trae, qoder);
        let ts: Vec<i64> = merged
            .iter()
            .map(|entry| entry["ts"].as_i64().expect("测试条目都带 ts"))
            .collect();
        assert_eq!(ts, vec![400, 300, 200, 100], "必须按 ts 倒序合并");
        assert_eq!(merged.len(), 4, "三个环的条目一条都不能丢");
    }

    /// 空环 / 缺 `ts` 条目不报错，缺字段条目按 0 稳定排在有 ts 条目之后。
    #[test]
    fn merge_log_lists_tolerates_empty_rings_and_missing_ts() {
        let merged = admin::merge_log_lists(
            vec![serde_json::json!({ "model": "legacy-no-ts" })],
            vec![],
            vec![serde_json::json!({ "ts": 1, "model": "qoder" })],
        );
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0]["ts"].as_i64(), Some(1), "有 ts 的条目在前");
        assert!(
            merged[1].get("ts").is_none(),
            "缺 ts 的旧条目保留原样（不伪造时间戳）"
        );
    }
}
