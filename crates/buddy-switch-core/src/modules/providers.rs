//! §C 供应商（magpie Provider）台账与统一网关「供应商」tab 后端。
//!
//! 宿主契约（前端封装 `src/lib/api/providers.ts`，命令名/`{ payload }` 包装不可改）：
//! - `list(payload)`   → `{ providers: GatewayProvider[], presets: GatewayProviderPreset[] }`
//! - `save(payload)`   → 保存后的完整 `GatewayProvider`（payload 为 `{ provider }`）
//! - `delete(payload)` → `{ ok }`（payload 为 `{ id }`）
//! - `test(payload)`   → `{ ok, status?, latencyMs, message, models? }`（payload 为 provider 字段平铺）
//! - `models(payload)`  → `{ ok, models, message? }`
//!
//! 台账文件：`config::store_dir()/providers.json`（原子写；缺失返回空；损坏由
//! `state_store::load_json_or_default` 兜底为空并 eprintln，不 panic）。
//!
//! 安全边界：对前端 / HTTP / Tauri 下发的 `list` / `save` 返回 **默认脱敏**
//! （`apiKey`、`keys[].apiKey`、`slots.*.apiKey` 用 `mask_secret` 掩码）；
//! 仅进程内可信消费方（§D Agent 绑定、独立端口对账）使用显式
//! `list_with_secrets` / `runtime` 获取明文。编辑回填兼容：更新时不传或传空串保留旧密钥；
//! 若误把掩码值回传，保存会以 `provider_key_masked` 拒绝，避免把掩码写进台账。

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::modules::config;
use crate::modules::gateway_namespace;
use crate::modules::gateway_sources;
use crate::modules::routing_registry;
use crate::modules::state_store;

use crate::modules::providers_presets as presets;
#[path = "providers_http.rs"]
pub(crate) mod http;

/// D4 多协议槽位（对齐 magpie `internal/provider/provider.go:109-118` 的
/// Chat / Responses / Anthropic / Gemini 四套端点）。
///
/// 主槽位仍是记录顶层 `baseUrl` + `apiFormat` + `apiKey`（Chat Completions）；
/// 其余协议（`responses` / `anthropic` / `gemini`）以 `slots` map 保存各自的
/// baseUrl / modelsUrl / apiKey（apiKey 缺省回退主 key）与少量协议参数。
/// 所有字段可选，旧 providers.json 反序列化不受影响（`#[serde(default)]`）。
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProtocolSlot {
    /// 该协议的 API 根地址（如 Anthropic `https://api.anthropic.com`）。
    pub base_url: Option<String>,
    /// 该协议显式模型列表端点（缺省按 baseUrl 推导）。
    pub models_url: Option<String>,
    /// 该协议独立 API Key；`None` = 复用供应商主 apiKey。
    pub api_key: Option<String>,
    /// 协议级附加参数（如 `anthropic-version`、Gemini `api-version`），仅台账保存与校验。
    pub params: BTreeMap<String, String>,
}

/// D4 模型目录过滤 / 映射（对齐 magpie `internal/provider/modelprefs.go:624-669`
/// 的 per-model `Override`/`Upstream` 与通配过滤思路；本仓只做目录层的 include/exclude
/// 通配与 id 映射，不做请求级改写——后者属统一网关 relay 域）。
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ModelFilterConfig {
    /// 白名单通配模式（`*`/`?`，大小写不敏感）；非空时模型必须命中至少一条。
    pub include: Vec<String>,
    /// 黑名单通配模式；命中即剔除（include 之后再判 exclude）。
    pub exclude: Vec<String>,
    /// 模型 id 精确映射（上游 id → 展示/别名 id），拉取目录后应用。
    pub mappings: BTreeMap<String, String>,
}

impl ModelFilterConfig {
    /// 目录展示名：有映射别名取别名，否则原样返回上游 id。
    pub fn display_model(&self, upstream_id: &str) -> String {
        self.mappings
            .get(upstream_id)
            .cloned()
            .unwrap_or_else(|| upstream_id.to_string())
    }

    /// 请求模型反查：入参是展示别名时返回对应上游 id（映射值命中），否则原样返回。
    pub fn resolve_request_model(&self, requested: &str) -> String {
        self.mappings
            .iter()
            .find(|(_, alias)| *alias == requested)
            .map(|(upstream, _)| upstream.clone())
            .unwrap_or_else(|| requested.to_string())
    }
}

/// P5 供应商多 Key 池条目（camelCase：`apiKey` / `weight` / `enabled`）。
///
/// 主 `apiKey` 仍是兜底 key；池内启用的 key 按权重轮询，失败进入冷却（gateway 域）。
///
/// P3（docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md §5.5）：**原地扩字段**——
/// `id / name / protocol / plan / models / proxy / caps / spendCap` 全部可选（旧 `keys` 样本无损）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderKey {
    pub api_key: String,
    #[serde(default = "default_key_weight")]
    pub weight: u32,
    #[serde(default = "default_key_enabled")]
    pub enabled: bool,
    /// Key 级标识 / 名称（用于 `keySpendCaps`、日志归因）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// 该 Key 允许走的协议槽位（`chat` / `responses` / `anthropic` / `gemini`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<String>,
    /// 套餐名（展示与计费用）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    /// 该 Key 限定的模型（空 = 全量）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    /// Key 级代理（覆盖供应商 `transport.proxy`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<String>,
    /// Key 级限额（并发 / RPM / 金额）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caps: Option<ProviderKeyCaps>,
    /// Key 级累计消费封顶（金额，币种随账本）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spend_cap: Option<f64>,
}

/// Key 级限额（`keys[].caps`，全部可选；缺省 = 继承供应商 / 全局）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderKeyCaps {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_concurrency: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_rpm: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily_amount: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monthly_amount: Option<f64>,
}

/// P3 B1 身份与元数据（`meta.*`，全部可选）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys_url: Option<String>,
    /// 图标来源（`auto` = 自动抓取；其余为来源标记）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
    /// 改名去向（与既有 `was` 合并解析为改名链）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gave: Vec<String>,
    /// 峰谷计价显式开关（对齐 cc-switch `ProviderMeta::peak_pricing` / `meta.peakPricing`）：
    /// `None` = 按地址是否命中已知分峰谷供应商默认名单，`Some(true/false)` 强制开 / 关。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_pricing: Option<bool>,
}

/// P3 B8 模型目录（`catalog.*`，全部可选；与旧 `models / modelsUrl / modelFilters` 合并解析）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderCatalog {
    /// 关闭 `/models` 拉取，只用显式 `models` / `picked`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_off: Option<bool>,
    /// 从模型清单隐藏（通配）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unlisted: Vec<String>,
    /// 显式挑选保留的模型（非空时作为白名单）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub picked: Vec<String>,
    /// 已下架模型（通配，永不出现）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub delisted: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_every_sec: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_only: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub best_in_family: Option<bool>,
    /// 模型上下文窗口覆盖（模型 → tokens）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub contexts: BTreeMap<String, u64>,
    /// 模型 → 家族名。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub families: BTreeMap<String, String>,
    /// 模型别名（别名 → 真实模型 id）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub aliases: BTreeMap<String, String>,
    /// 模型 → 思考档覆盖（如 `high`）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub effort_overrides: BTreeMap<String, String>,
    /// 模型 → 价格倍率覆盖。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub price_overrides: BTreeMap<String, f64>,
}

/// P3/P4 B5 故障转移与首字门槛（`failover.*`，全部可选）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderFailover {
    /// 显式降级链（`{sourceId}/model` 或 `{sourceId}/*`）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallback: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sink: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_first: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_stand_in: Option<bool>,
    /// 会话粘性有效期（毫秒）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub affinity_ttl_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patience_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_token_timeout_ms: Option<u64>,
}

/// P4 B6 并发 / 限速 / 会话（`limits.*`，全部可选；缺省继承全局）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderLimits {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_concurrency: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_accounts: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_concurrency: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_limit: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_wait_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_rpm: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_sessions: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_images: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quota_rest_sec: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quota_reset_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rest_cap: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_rest_off: Option<bool>,
}

/// 余额探测配置（`quota.balanceProbe`）；`token` 是 secret，列表响应里必须掩码。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderBalanceProbe {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_own_balances: Option<bool>,
}

/// 额度告警（`quota.alerts[]`）：用量达到 `atPct` 时按渠道提醒。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderQuotaAlert {
    pub at_pct: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

impl Default for ProviderQuotaAlert {
    fn default() -> Self {
        Self { at_pct: 80.0, channel: None, enabled: Some(true) }
    }
}

/// P5 B7 额度 / 余额 / 预算 / 签到 / 预热（`quota.*`，全部可选）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderQuota {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance_probe: Option<ProviderBalanceProbe>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub key_spend_caps: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alerts: Vec<ProviderQuotaAlert>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warmup_daily: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkin: Option<bool>,
}

/// 分时价格窗口（`pricing.rateWindows[]`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderRateWindow {
    pub start: String,
    pub end: String,
    pub rate: f64,
}

impl Default for ProviderRateWindow {
    fn default() -> Self {
        Self { start: String::new(), end: String::new(), rate: 1.0 }
    }
}

/// P4 B9 定价与计费（`pricing.*`，全部可选）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderPricing {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_rate: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_free: Option<bool>,
    /// `plan`（订阅）/ `payg`（按量）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rate_windows: Vec<ProviderRateWindow>,
    /// P6 `pricing.topUpRate`：充值倍率（>0 且 `keyRateFactors[key]` 命中时参与 key 成本倍率计算）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_up_rate: Option<f64>,
    /// P6 `pricing.keyPriceRates`：按 `key_ref`（小写）指定的固定成本倍率（优先级最高）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub key_price_rates: BTreeMap<String, f64>,
    /// P6 `pricing.keyRateFactors`：按 `key_ref`（小写）指定的费率因子（与 `topUpRate` 相乘）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub key_rate_factors: BTreeMap<String, f64>,
    /// P6 `pricing.endpointPriceRates`：按端点类型（chat/responses/anthropic/gemini）指定的成本倍率。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub endpoint_price_rates: BTreeMap<String, f64>,
}

/// P4 B10 请求形状与协议开关（`request.*`，全部可选；叠加在既有 requestHeaders / userAgent / slots 之上）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderRequest {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra_body: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reply_headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pass_headers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pass_errors: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_off: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub searches: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_as_sent: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flex: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_as_written: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additional_tools: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_compaction: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_upstream: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_files_off: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unredacted: Option<bool>,
}

/// P4/P6 B11 传输与网络（`transport.*`，全部可选；`proxy` 未设时回落旧 `proxyUrl`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderTransport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insecure_tls: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http1: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_cert: Option<String>,
    /// PEM 私钥（secret：列表响应掩码）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_ca: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_pin: Option<String>,
    /// P6 `transport.resolve`：host → 地址列表（`IP[:port]` 或 `dns:<name>`；等价 curl `--resolve`）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub resolve: BTreeMap<String, Vec<String>>,
    /// P6 `transport.addresses`：备用根 URL 列表（主 base 连接失败时按序替换前缀重试）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<String>,
}

/// P4 B4 账号池关联（`accountPool.*`：引用某 Agent 的账号池，不复制账号）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderAccountPool {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub account_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub account_caps: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub window_caps: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub amounts: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub account_models: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub account_proxies: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_switch: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_login: Option<bool>,
}

/// 网关全局默认值（`gateway_unified.json` 既有 5 个参数的只读快照）。
///
/// 与 `crates/buddy-switch-gateway/src/unified/config.rs::UnifiedGatewayConfig` 的
/// `source_max_concurrency / source_max_rpm / account_max_concurrency / account_max_rpm /
/// queue_max_wait_ms / sticky_ttl_ms` 同名同义；`first_token_timeout_ms` 网关暂无全局项（None = 不设）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct GlobalDefaults {
    pub max_concurrency: u32,
    pub max_rpm: u32,
    pub account_concurrency: u32,
    pub account_max_rpm: u32,
    pub queue_wait_ms: u64,
    pub sticky_ttl_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_token_timeout_ms: Option<u64>,
}

impl Default for GlobalDefaults {
    fn default() -> Self {
        // 与 UnifiedGatewayConfig::default() 的内置默认逐项一致。
        Self {
            max_concurrency: 8,
            max_rpm: 0,
            account_concurrency: 4,
            account_max_rpm: 0,
            queue_wait_ms: 30_000,
            sticky_ttl_ms: 1_800_000,
            first_token_timeout_ms: None,
        }
    }
}

impl GlobalDefaults {
    /// 从 `gateway_unified.json` 的 JSON 视图读取全局值（缺失 / 类型不符回落内置默认）。
    /// 字段名与 `UnifiedGatewayConfig` 的 serde 字段一致（snake_case）。
    pub fn from_unified_config(cfg: &Value) -> Self {
        let d = Self::default();
        let u32_of = |key: &str, fallback: u32| {
            cfg.get(key)
                .and_then(Value::as_u64)
                .map(|v| v.min(u32::MAX as u64) as u32)
                .unwrap_or(fallback)
        };
        let u64_of = |key: &str, fallback: u64| cfg.get(key).and_then(Value::as_u64).unwrap_or(fallback);
        Self {
            max_concurrency: u32_of("source_max_concurrency", d.max_concurrency),
            max_rpm: u32_of("source_max_rpm", d.max_rpm),
            account_concurrency: u32_of("account_max_concurrency", d.account_concurrency),
            account_max_rpm: u32_of("account_max_rpm", d.account_max_rpm),
            queue_wait_ms: u64_of("queue_max_wait_ms", d.queue_wait_ms),
            sticky_ttl_ms: u64_of("sticky_ttl_ms", d.sticky_ttl_ms),
            first_token_timeout_ms: cfg
                .get("first_token_timeout_ms")
                .and_then(Value::as_u64)
                .filter(|v| *v > 0),
        }
    }
}

/// 当前生效的全局默认（来自 `gateway_unified.json`；文件缺失 / 损坏 = 内置默认）。
fn global_defaults() -> GlobalDefaults {
    GlobalDefaults::from_unified_config(&load_unified_config())
}

fn default_key_weight() -> u32 {
    1
}
fn default_key_enabled() -> bool {
    true
}

/// 合法策略名格式：`[a-z0-9][a-z0-9-]{0,31}`（小写字母 / 数字开头，可含连字符，长度 ≤32）。
///
/// 注意：这只是**格式**判定；内置名 / 别名 / 保留名 / 已注册自定义名的归类统一走
/// `routing_registry`，避免两处口径漂移。
fn is_valid_provider_routing_name(raw: &str) -> bool {
    let len = raw.len();
    if len == 0 || len > 32 {
        return false;
    }
    let mut chars = raw.chars();
    match chars.next() {
        Some(first) if first.is_ascii_digit() || first.is_ascii_lowercase() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

impl Default for ProviderKey {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            weight: 1,
            enabled: true,
            id: None,
            name: None,
            protocol: None,
            plan: None,
            models: Vec::new(),
            proxy: None,
            caps: None,
            spend_cap: None,
        }
    }
}

/// 台账记录（camelCase 序列化，与前端 `GatewayProvider` 字段契约一致，不得改名）。
///
/// P3（docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md §5.5）：既有 26 字段一个不删不改名；
/// 新增的 9 个能力域子对象（`meta / catalog / failover / limits / quota / pricing / request /
/// transport / accountPool`）全部可选，**无 `*V2` 命名**。`pub` 供 gateway crate 在 P4 读扩展字段。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderRecord {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub api_key: String,
    pub api_format: String,
    pub models: Vec<String>,
    pub preset_id: Option<String>,
    pub enabled: bool,
    pub notes: Option<String>,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
    /// 最近一次连通性测试时间（RFC3339 UTC 秒精度字符串，如 `2026-12-20T08:00:00Z`；从未测试为 None）。
    pub last_tested_at: Option<String>,
    /// 最近一次测试结果："ok" / "failed"（从未测试为 None）。
    pub last_test_status: Option<String>,
    /// A2 §13.5 独立端口（opt-in，默认关）：`None`=关；`Some(1024..=65535)` 为该 provider
    /// 专属本地监听端口（只回环、统一 Key 鉴权、裸模型名、共用同一 relay/配额）。
    /// 运行时起停 / 冲突 bind 由宿主（B2）的 DedicatedPortManager 负责，core 只存字段 + 校验。
    #[serde(default)]
    pub dedicated_port: Option<u16>,
    /// O5 显式模型列表 URL（camelCase `modelsUrl`）：`None`=按 baseUrl 自动推导候选；
    /// `Some(url)`=拉取 / 测试模型时只使用该地址（对齐 cc-switch modelsUrlOverride）。
    #[serde(default)]
    pub models_url: Option<String>,
    /// O6 自定义 Logo（camelCase `logoDataUrl`）：仅接受 `data:image/png;base64,` 内联 PNG，
    /// 保存时做前缀 / 大小 / magic bytes / IHDR 尺寸校验；`None`=使用确定性品牌瓦片。
    #[serde(default)]
    pub logo_data_url: Option<String>,
    /// O5 自定义 User-Agent（camelCase `userAgent`）：`None`=用内置默认 UA；空串清除。
    #[serde(default)]
    pub user_agent: Option<String>,
    /// O5 自定义请求头（camelCase `requestHeaders`）：name→value，≤64 条、名≤256B、值≤16KB；
    /// `None`=不附加自定义头；空对象清除。
    #[serde(default)]
    pub request_headers: Option<BTreeMap<String, String>>,
    /// O5 是否保留图片 / 视频 / 向量等非聊天模型（camelCase `includeNonChatModels`）；
    /// `None`/`false`=抓取模型时过滤已知非聊天类型（仅当上游声明了对应 endpoint 类型）。
    #[serde(default)]
    pub include_non_chat_models: Option<bool>,
    /// D4 多协议槽位（camelCase `slots`）：key ∈ `responses`/`anthropic`/`gemini`；
    /// `None`=仅主槽位（Chat Completions）。
    #[serde(default)]
    pub slots: Option<BTreeMap<String, ProtocolSlot>>,
    /// D4 供应商级代理（camelCase `proxyUrl`）：http/https/socks5/socks5h；`None`=直连/系统代理。
    /// 仅作用于模型拉取 / 连通测试 / SSE 流检查（core HTTP 客户端真实使用）。
    #[serde(default)]
    pub proxy_url: Option<String>,
    /// D4 单模型代理（camelCase `modelProxies`）：模型 id/通配 → 代理 URL 或
    /// `direct`/`global` 标记。core 负责校验与解析纯函数；统一网关 relay 转发执行属
    /// gateway 域（D4 报告未闭合项），故前端暂不提供编辑入口，避免“存了不生效”的假可用。
    #[serde(default)]
    pub model_proxies: Option<BTreeMap<String, String>>,
    /// D4 模型目录过滤 / 映射（camelCase `modelFilters`）；`None`=不过滤。
    #[serde(default)]
    pub model_filters: Option<ModelFilterConfig>,
    /// P5 多 Key 池（camelCase `keys`）：空 = 只用主 `apiKey`。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<ProviderKey>,
    /// P5+ Key 池路由策略（camelCase `routing`）：`order`/`rotate`/`usage`/`pace`/`weight`/
    /// `fast`/`drain`/`pace-drain`/`cheap` 等；空 / `smart` = 沿用默认权重轮转。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing: Option<String>,
    /// P5 改名史（camelCase `was`）：曾用供应商 id 列表；旧 `{oldId}/model` 仍解析到当前记录，
    /// 日志 / 用量按当前 id 归因不断（学 magpie `Was / Gave`）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub was: Vec<String>,
    /// P3 B1 身份与元数据（camelCase `meta`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<ProviderMeta>,
    /// P3 B8 模型目录（camelCase `catalog`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog: Option<ProviderCatalog>,
    /// P4 B5 路由与故障转移（camelCase `failover`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failover: Option<ProviderFailover>,
    /// P4 B6 并发 / 限速 / 会话（camelCase `limits`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<ProviderLimits>,
    /// P5 B7 额度 / 余额 / 预算 / 签到 / 预热（camelCase `quota`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quota: Option<ProviderQuota>,
    /// P4 B9 定价与计费（camelCase `pricing`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pricing: Option<ProviderPricing>,
    /// P4 B10 请求形状与协议开关（camelCase `request`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<ProviderRequest>,
    /// P4/P6 B11 传输与网络（camelCase `transport`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<ProviderTransport>,
    /// P4 B4 账号池关联（camelCase `accountPool`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_pool: Option<ProviderAccountPool>,
    /// Q10 墓碑（camelCase `tombstonedAt`）：删除时先清空全部密钥并标记时间，
    /// `purgeAfter` 之前对运行时 / 列表完全不可见，到期后由下一次读取物理删除。
    /// 存进记录本身而不是独立日志 ⇒ 崩溃后重新读台账即可续删（无需额外恢复步骤）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tombstoned_at: Option<i64>,
    /// 墓碑到期时间（epoch 毫秒）；`tombstoned_at + TTL`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purge_after: Option<i64>,
}

impl Default for ProviderRecord {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            base_url: String::new(),
            api_key: String::new(),
            api_format: "openai-chat".to_string(),
            models: Vec::new(),
            preset_id: None,
            enabled: true,
            notes: None,
            created_at: None,
            updated_at: None,
            last_tested_at: None,
            last_test_status: None,
            dedicated_port: None,
            models_url: None,
            logo_data_url: None,
            user_agent: None,
            request_headers: None,
            include_non_chat_models: None,
            slots: None,
            proxy_url: None,
            model_proxies: None,
            model_filters: None,
            keys: Vec::new(),
            routing: None,
            was: Vec::new(),
            meta: None,
            catalog: None,
            failover: None,
            limits: None,
            quota: None,
            pricing: None,
            request: None,
            transport: None,
            account_pool: None,
            tombstoned_at: None,
            purge_after: None,
        }
    }
}

/// 台账文件外层结构（`version` 便于将来迁移）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct ProvidersFile {
    version: u32,
    providers: Vec<ProviderRecord>,
}

/// 同进程内 save/delete 的读-改-写串行化（用户低频操作，简单互斥即可）。
static STORE_LOCK: Mutex<()> = Mutex::new(());

// ---------------------------------------------------------------------------
// §13.2 平台订阅账号只读投影（kind = "platform"）
// ---------------------------------------------------------------------------

/// 稳定错误码：对 platform 只读投影执行编辑 / 删除。
pub const CODE_PROVIDER_READONLY: &str = "provider_readonly";
/// 稳定错误码：平台命名空间无可用账号（或未启用），无法绑定。
pub const CODE_PLATFORM_UNAVAILABLE: &str = "provider_platform_unavailable";

/// 把 core 错误字符串里的 `[code]` 前缀拆成 `(code, message)`。
///
/// core 宿主入口统一用 `[code] 中文文案` 传递稳定码（Tauri 原样透传给前端；
/// server handler 据此写 HTTP 信封的精确 `code`）。无前缀 / 码形非法时返回 `None`。
pub fn split_coded_error(error: &str) -> Option<(&str, &str)> {
    let trimmed = error.trim_start();
    let rest = trimmed.strip_prefix('[')?;
    let (code, tail) = rest.split_once(']')?;
    let valid = !code.is_empty()
        && code
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !valid {
        return None;
    }
    Some((code, tail.trim_start()))
}

/// 构造带稳定码前缀的错误字符串。
pub fn coded_error(code: &str, message: impl Into<String>) -> String {
    format!("[{code}] {}", message.into())
}

/// 平台命名空间的中文展示名（core 不接 i18n 文案键，这里给稳定中文兜底；
/// 前端 providers 页另有自己的 SCOPES 文案，二者仅用于台账 / 错误回显）。
pub(crate) fn platform_display_name(id: &str) -> String {
    let label = match id {
        "wb-cn" => "WorkBuddy 国内版",
        "wb-global" => "WorkBuddy 国际版",
        "trae-cn" => "Trae 国内版",
        "trae-global" => "Trae 国际版",
        "qoder-cn" => "Qoder 国内版",
        "qoder-global" => "Qoder 国际版",
        "doubao" => "豆包",
        other => other,
    };
    label.to_string()
}

/// 读取统一网关配置（`gateway_unified.json`）；缺失 / 损坏按空对象处理。
fn load_unified_config() -> Value {
    let path = config::store_dir().join("gateway_unified.json");
    state_store::load_json_or_default::<Value>(path)
}

/// 统一网关本机端点 `(base_url 含 /v1, root_url 不含 /v1)`。
/// 配置缺失时回落 `http://127.0.0.1:57892`（与前端默认端口一致）。
fn unified_endpoint_from_config(cfg: &Value) -> (String, String) {
    let bind = cfg
        .get("bind_addr")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("127.0.0.1");
    let port = cfg
        .get("port")
        .and_then(Value::as_u64)
        .filter(|p| (1..=65535).contains(p))
        .unwrap_or(57892);
    let root = format!("http://{bind}:{port}");
    (format!("{root}/v1"), root)
}

/// 命名空间是否在统一网关配置里启用（`namespaces` 数组精确包含 id）。
fn unified_namespace_enabled(cfg: &Value, id: &str) -> bool {
    cfg.get("namespaces")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .any(|ns| ns == id)
        })
        .unwrap_or(false)
}

/// 单个平台命名空间 → 只读 ProviderView 投影（纯函数，便于单测）。
///
/// 字段契约与前端 `ProviderPlatformProjection`
/// （`src/v4/features/providers/providers-impact.ts`）及规格 §13.2 对齐：
/// `kind:"platform"`、`readOnly:true`、`source:"platform-projection"`、
/// 账号计数 / 启用态 / 网关端点；`models` 由宿主层
/// `buddy_switch_gateway::unified::platform_projection::enrich_platform_projection` 富化。
pub fn platform_projection_json(
    spec: &gateway_namespace::NamespaceSpec,
    account_count: usize,
    enabled: bool,
    base_url: &str,
) -> Value {
    let product = spec.product.as_str();
    let region = match spec.id {
        "wb-cn" | "trae-cn" | "qoder-cn" => "cn",
        "wb-global" | "trae-global" | "qoder-global" => "global",
        _ => "external",
    };
    json!({
        "id": spec.id,
        "name": platform_display_name(spec.id),
        "kind": "platform",
        "readOnly": true,
        "source": "platform-projection",
        "platform": product,
        "platformKey": product,
        "namespace": spec.id,
        "region": region,
        "enabled": enabled,
        "accountCount": account_count,
        "usableAccountCount": account_count,
        "models": [],
        "baseUrl": base_url,
    })
}

/// 合成全部平台命名空间的只读投影（真实账号计数 + 统一网关启用态 / 端点）。
pub fn build_platform_projections() -> Vec<Value> {
    let cfg = load_unified_config();
    let (base_url, _root) = unified_endpoint_from_config(&cfg);
    gateway_namespace::all_specs()
        .iter()
        .map(|spec| {
            let count = gateway_namespace::account_count(spec);
            let enabled = unified_namespace_enabled(&cfg, spec.id);
            platform_projection_json(spec, count, enabled, &base_url)
        })
        .collect()
}

/// 若 id 命中平台命名空间，返回只读错误（save/delete/test/models 共用）。
fn ensure_not_platform(id: &str) -> Result<(), String> {
    if gateway_namespace::parse(id).is_some() {
        return Err(coded_error(
            CODE_PROVIDER_READONLY,
            format!("平台订阅账号「{id}」为只读投影，不能编辑或删除；账号管理请前往「账号池」"),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 宿主入口（签名固定为 `Result<Value, String>`，被 Tauri command 与 server handler 同步调用）
// ---------------------------------------------------------------------------

/// 对下发给前端 / API 的密钥做掩码：短串全掩码；长串保留前 4 / 后 4，中间 `••••`。
/// 与前端 `maskApiKey` 口径一致（对已掩码串再次处理结果不变，回填展示幂等）。
pub fn mask_secret(secret: &str) -> String {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 8 {
        return "•".repeat(chars.len());
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}••••{tail}")
}

/// 判断是否为掩码值（`••••` 中段或全 `•`）；用于拒绝把脱敏串回写到台账。
pub(crate) fn is_masked_secret(value: &str) -> bool {
    let trimmed = value.trim();
    !trimmed.is_empty()
        && (trimmed.contains("••••") || trimmed.chars().all(|c| c == '•'))
}

fn masked_record_value(record: &ProviderRecord) -> Value {
    let mut value = serde_json::to_value(record).unwrap_or(Value::Null);
    let Some(object) = value.as_object_mut() else {
        return value;
    };
    if let Some(key) = object.get("apiKey").and_then(Value::as_str).map(str::to_string) {
        object.insert("apiKey".to_string(), Value::String(mask_secret(&key)));
    }
    if let Some(keys) = object.get_mut("keys").and_then(Value::as_array_mut) {
        for item in keys {
            if let Some(entry) = item.as_object_mut() {
                if let Some(key) = entry.get("apiKey").and_then(Value::as_str).map(str::to_string) {
                    entry.insert("apiKey".to_string(), Value::String(mask_secret(&key)));
                }
            }
        }
    }
    if let Some(slots) = object.get_mut("slots").and_then(Value::as_object_mut) {
        for slot in slots.values_mut() {
            if let Some(entry) = slot.as_object_mut() {
                if let Some(key) = entry.get("apiKey").and_then(Value::as_str).map(str::to_string) {
                    entry.insert("apiKey".to_string(), Value::String(mask_secret(&key)));
                }
            }
        }
    }
    // P3：扩展域里的 secret（余额探测 token / 客户端证书私钥）同样掩码下发。
    if let Some(token) = object
        .get("quota")
        .and_then(|q| q.get("balanceProbe"))
        .and_then(|b| b.get("token"))
        .and_then(Value::as_str)
        .map(str::to_string)
    {
        if let Some(probe) = object.get_mut("quota").and_then(|q| q.get_mut("balanceProbe")) {
            probe["token"] = Value::String(mask_secret(&token));
        }
    }
    if let Some(key) = object
        .get("transport")
        .and_then(|t| t.get("clientKey"))
        .and_then(Value::as_str)
        .map(str::to_string)
    {
        if let Some(transport) = object.get_mut("transport") {
            transport["clientKey"] = Value::String(mask_secret(&key));
        }
    }
    value
}

/// 列出全部供应商（**密钥已脱敏**）+ 内置预设；前端 / HTTP / Tauri 的默认入口。
pub fn list(_payload: Value) -> Result<Value, String> {
    purge_tombstones_at(&providers_file_path(), tombstone_now_ms());
    let records = load_records_at(&providers_file_path());
    let preset_values: Vec<Value> = presets::all()
        .iter()
        .map(|p| serde_json::to_value(p).unwrap_or(Value::Null))
        .collect();
    // §13.2：platform 订阅账号池以只读投影进同一列表（不落 providers.json）。
    let platform_providers = build_platform_projections();
    let global = global_defaults();
    let providers: Vec<Value> = records.iter().map(|r| attach_resolved(masked_record_value(r), r, &global)).collect();
    Ok(json!({
        "providers": providers,
        "presets": preset_values,
        "platformProviders": platform_providers,
    }))
}

/// P3：把 `ProviderRecord::resolve()` 的「生效预览」挂到脱敏投影上（`resolved` 键；列表与保存响应同口径）。
fn attach_resolved(mut value: Value, record: &ProviderRecord, global: &GlobalDefaults) -> Value {
    if let Some(obj) = value.as_object_mut() {
        let resolved = record.resolve(global);
        obj.insert(
            "resolved".to_string(),
            serde_json::to_value(&resolved).unwrap_or(Value::Null),
        );
    }
    value
}

/// 进程内显式明文通道：供 §D Agent 绑定写配置、独立端口对账等可信消费方使用。
/// **不得**直接暴露为 HTTP / Tauri 列表接口。
pub fn list_with_secrets(_payload: Value) -> Result<Value, String> {
    purge_tombstones_at(&providers_file_path(), tombstone_now_ms());
    let records = load_records_at(&providers_file_path());
    let providers: Vec<Value> = records
        .iter()
        .map(|r| serde_json::to_value(r).unwrap_or(Value::Null))
        .collect();
    let preset_values: Vec<Value> = presets::all()
        .iter()
        .map(|p| serde_json::to_value(p).unwrap_or(Value::Null))
        .collect();
    let platform_providers = build_platform_projections();
    Ok(json!({
        "providers": providers,
        "presets": preset_values,
        "platformProviders": platform_providers,
    }))
}

/// 保存 / 删除 / 测试供应商后清掉它在冷却台账里的 rest（幂等，失败静默）。
fn clear_provider_rests(provider_id: &str) {
    let id = provider_id.trim();
    if id.is_empty() {
        return;
    }
    crate::modules::gateway_rests::clear_member(id, id);
    crate::modules::gateway_rests::clear_source(id);
}

/// 按 id upsert 一个供应商；返回保存后的完整记录。
pub fn save(payload: Value) -> Result<Value, String> {
    // 宿主包装为 `{ provider }`；同时容忍直接传 provider 对象（webui 直连形态）。
    let incoming = payload.get("provider").unwrap_or(&payload);
    let id = incoming.get("id").and_then(Value::as_str).unwrap_or("");
    // §13.2：platform 投影只读，禁止编辑（返回稳定码 provider_readonly）。
    ensure_not_platform(id)?;
    // 保留字冲突：平台 / 外部 / 上游作用域等内置命名空间 id 不得被供应商占用。
    if gateway_sources::is_reserved(id) {
        return Err(coded_error(
            "provider_namespace_reserved",
            format!("供应商 id「{id}」与内置命名空间保留字冲突，请改用其它 id"),
        ));
    }
    let record = upsert_record(&providers_file_path(), incoming)?;
    clear_provider_rests(&record.id);
    gateway_sources::invalidate();
    // 保存响应与列表同口径脱敏；调用方后续需要明文应走 `runtime` / `list_with_secrets`。
    // P3：同时附带 `resolved`（生效预览），前端保存后直接用返回值刷新。
    Ok(attach_resolved(masked_record_value(&record), &record, &global_defaults()))
}

/// 按 id 删除；不存在也返回 `{ ok: false }`，不报错崩溃。
pub fn delete(payload: Value) -> Result<Value, String> {
    let id = field_str(&payload, "id").unwrap_or_default();
    if id.is_empty() {
        return Ok(json!({ "ok": false }));
    }
    // §13.2：platform 投影只读，禁止删除（返回稳定码 provider_readonly）。
    ensure_not_platform(&id)?;
    let removed = delete_record_at(&providers_file_path(), &id)?;
    if removed {
        clear_provider_rests(&id);
        gateway_sources::invalidate();
    }
    Ok(json!({ "ok": removed }))
}

// ---------------------------------------------------------------------------
// A2 §13.5 独立端口校验（纯函数；core 不持有网关运行时端口，主网关/平台端口由宿主传入）
// ---------------------------------------------------------------------------

/// 独立端口合法区间：仅 1024–65535；`None`（null/缺省）表示关闭，始终合法。
pub fn validate_dedicated_port(port: Option<u16>) -> Result<(), String> {
    match port {
        None => Ok(()),
        Some(port) if (1024..=65535).contains(&port) => Ok(()),
        Some(port) => Err(coded_error(
            "provider_port_invalid",
            format!("独立端口 {port} 非法：仅允许 1024–65535（传 null 表示关闭）"),
        )),
    }
}

/// 端口冲突检测（纯函数，入参用 `Value` 以便宿主直接复用 `list_providers` 的返回）：
/// 1. 与其它 provider 的 `dedicatedPort` 冲突（`exclude_id` 为当前保存记录，排除自身）；
/// 2. 与宿主传入的外部网关端口冲突（统一网关 57892 / 平台网关 57891/57894/57895 等）。
///    返回可读冲突原因；无冲突返回 `None`。
pub fn dedicated_port_conflict(
    port: u16,
    exclude_id: Option<&str>,
    records: &[Value],
    external_ports: &[u16],
) -> Option<String> {
    for record in records {
        let id = record.get("id").and_then(Value::as_str);
        if exclude_id.is_some() && id == exclude_id {
            continue;
        }
        let occupied = record
            .get("dedicatedPort")
            .and_then(Value::as_u64)
            .map(|value| value as u16);
        if occupied == Some(port) {
            let name = record
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("未命名供应商");
            return Some(coded_error(
                "provider_port_conflict",
                format!("端口 {port} 已被供应商「{name}」的独立端口占用"),
            ));
        }
    }
    if external_ports.contains(&port) {
        return Some(coded_error(
            "provider_port_conflict",
            format!("端口 {port} 与主网关 / 平台网关的监听端口冲突"),
        ));
    }
    None
}

/// 解析保存载荷里的 `dedicatedPort`：null/缺省 → `None`（关闭）；
/// 数字 → 校验区间后返回 `Some(u16)`；布尔/字符串/越界 → Err。
fn parse_dedicated_port(value: Option<&Value>) -> Result<Option<u16>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let raw = value
        .as_u64()
        .or_else(|| value.as_f64().map(|f| f as u64))
        .ok_or_else(|| {
            coded_error(
                "provider_port_invalid",
                "独立端口必须是 1024–65535 的整数或 null",
            )
        })?;
    let port = u16::try_from(raw).map_err(|_| {
        coded_error(
            "provider_port_invalid",
            format!("独立端口 {raw} 超出 16 位范围（最大 65535）"),
        )
    })?;
    validate_dedicated_port(Some(port))?;
    Ok(Some(port))
}

/// 解析保存载荷里的 `requestHeaders`（O5）：null/缺省 → `Ok(None)`（清除）；
/// 空对象 → `Ok(None)`；非对象 / 非字符串值 / 超条数 / 超长名值 / 非法头名值 → 稳定码错误。
fn parse_request_headers(value: Option<&Value>) -> Result<Option<BTreeMap<String, String>>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let Some(object) = value.as_object() else {
        return Err(coded_error(
            "provider_request_headers_invalid",
            "自定义请求头必须是对象（name → value）",
        ));
    };
    if object.is_empty() {
        return Ok(None);
    }
    if object.len() > http::MAX_CUSTOM_REQUEST_HEADERS {
        return Err(coded_error(
            "provider_request_headers_invalid",
            format!(
                "自定义请求头最多 {} 条（当前 {} 条）",
                http::MAX_CUSTOM_REQUEST_HEADERS,
                object.len()
            ),
        ));
    }
    let mut headers = BTreeMap::new();
    for (raw_name, raw_value) in object {
        let name = raw_name.trim();
        let Some(header_value) = raw_value.as_str() else {
            return Err(coded_error(
                "provider_request_headers_invalid",
                format!("请求头「{name}」的值必须是字符串"),
            ));
        };
        http::validate_custom_header(name, header_value).map_err(|e| {
            coded_error("provider_request_headers_invalid", format!("自定义请求头非法：{e}"))
        })?;
        headers.insert(name.to_string(), header_value.to_string());
    }
    Ok(Some(headers))
}

// ---------------------------------------------------------------------------
// D4 多协议槽位 / 代理 / 模型过滤解析与纯逻辑
// ---------------------------------------------------------------------------

/// 允许的协议槽位键（Chat 是顶层主槽位，不进 slots）。
const SLOT_KEYS: &[&str] = &["responses", "anthropic", "gemini"];
const MAX_SLOT_PARAMS: usize = 32;
const MAX_MODEL_PROXIES: usize = 128;
const MAX_FILTER_PATTERNS: usize = 64;
const MAX_FILTER_MAPPINGS: usize = 128;

/// 解析保存载荷里的 `slots`（D4）：null/缺省 → `Ok(None)`；键白名单；
/// 每个槽位的 baseUrl/modelsUrl 走与主地址同口径校验，apiKey ≤256 字符，params 为字符串 map。
/// 全空槽位跳过；最终无有效槽位 → `None`。
fn parse_slots(value: Option<&Value>) -> Result<Option<BTreeMap<String, ProtocolSlot>>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let Some(object) = value.as_object() else {
        return Err(coded_error(
            "provider_slots_invalid",
            "协议槽位必须是对象（responses / anthropic / gemini → 槽位配置）",
        ));
    };
    let mut out: BTreeMap<String, ProtocolSlot> = BTreeMap::new();
    for (raw_key, raw_slot) in object {
        let key = raw_key.trim().to_ascii_lowercase();
        if !SLOT_KEYS.contains(&key.as_str()) {
            return Err(coded_error(
                "provider_slots_invalid",
                format!("不支持的协议槽位「{raw_key}」（仅 responses / anthropic / gemini）"),
            ));
        }
        if raw_slot.is_null() {
            continue;
        }
        let Some(slot_object) = raw_slot.as_object() else {
            return Err(coded_error(
                "provider_slots_invalid",
                format!("槽位 {key} 必须是对象"),
            ));
        };
        let mut slot = ProtocolSlot::default();
        if let Some(url) = slot_object.get("baseUrl").and_then(Value::as_str) {
            let trimmed = url.trim();
            if !trimmed.is_empty() {
                slot.base_url = Some(http::validate_probe_url(trimmed).map_err(|e| {
                    coded_error("provider_slots_invalid", format!("槽位 {key} baseUrl 非法：{e}"))
                })?);
            }
        }
        if let Some(url) = slot_object.get("modelsUrl").and_then(Value::as_str) {
            let trimmed = url.trim();
            if !trimmed.is_empty() {
                slot.models_url = Some(http::validate_probe_url(trimmed).map_err(|e| {
                    coded_error("provider_slots_invalid", format!("槽位 {key} modelsUrl 非法：{e}"))
                })?);
            }
        }
        if let Some(key_value) = slot_object.get("apiKey").and_then(Value::as_str) {
            let trimmed = key_value.trim();
            if !trimmed.is_empty() {
                if is_masked_secret(trimmed) {
                    return Err(coded_error(
                        "provider_key_masked",
                        format!("槽位 {key} 收到脱敏后的 apiKey；请留空保留旧密钥，或提交新的明文密钥"),
                    ));
                }
                if trimmed.chars().count() > 256 {
                    return Err(coded_error(
                        "provider_slots_invalid",
                        format!("槽位 {key} apiKey 过长（≤256 字符）"),
                    ));
                }
                slot.api_key = Some(trimmed.to_string());
            }
        }
        if let Some(params) = slot_object.get("params") {
            if !params.is_null() {
                let params_object = params.as_object().ok_or_else(|| {
                    coded_error("provider_slots_invalid", format!("槽位 {key} params 必须是对象"))
                })?;
                if params_object.len() > MAX_SLOT_PARAMS {
                    return Err(coded_error(
                        "provider_slots_invalid",
                        format!("槽位 {key} params 最多 {MAX_SLOT_PARAMS} 条"),
                    ));
                }
                for (param_name, param_value) in params_object {
                    let name = param_name.trim();
                    let Some(value) = param_value.as_str() else {
                        return Err(coded_error(
                            "provider_slots_invalid",
                            format!("槽位 {key} 参数「{name}」的值必须是字符串"),
                        ));
                    };
                    if name.is_empty() || name.chars().count() > 64 || value.chars().count() > 2048 {
                        return Err(coded_error(
                            "provider_slots_invalid",
                            format!("槽位 {key} 参数「{name}」名/值超长"),
                        ));
                    }
                    slot.params.insert(name.to_string(), value.to_string());
                }
            }
        }
        if slot.base_url.is_none()
            && slot.models_url.is_none()
            && slot.api_key.is_none()
            && slot.params.is_empty()
        {
            continue;
        }
        out.insert(key, slot);
    }
    Ok(if out.is_empty() { None } else { Some(out) })
}

/// 解析 `modelProxies`（D4 单模型代理台账）：null/空 → None；
/// 值为 `direct`/`global` 标记或合法代理 URL。core 只校验 + 提供解析纯函数，
/// 实际 relay 转发由 gateway 域消费（见 D4 报告未闭合项）。
fn parse_model_proxies(value: Option<&Value>) -> Result<Option<BTreeMap<String, String>>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let Some(object) = value.as_object() else {
        return Err(coded_error(
            "provider_model_proxy_invalid",
            "单模型代理必须是对象（模型 id/通配 → 代理地址）",
        ));
    };
    if object.len() > MAX_MODEL_PROXIES {
        return Err(coded_error(
            "provider_model_proxy_invalid",
            format!("单模型代理最多 {MAX_MODEL_PROXIES} 条"),
        ));
    }
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    for (raw_key, raw_value) in object {
        let key = raw_key.trim();
        if key.is_empty() || key.chars().count() > 200 {
            return Err(coded_error(
                "provider_model_proxy_invalid",
                "单模型代理的模型名/通配不能为空且 ≤200 字符",
            ));
        }
        let Some(raw) = raw_value.as_str() else {
            return Err(coded_error(
                "provider_model_proxy_invalid",
                format!("模型「{key}」的代理值必须是字符串"),
            ));
        };
        let trimmed = raw.trim();
        // 仅对「标记词」做大小写不敏感匹配；URL 必须按原样保留（大小写敏感的
        // userinfo / 密码 / 路径一旦被 to_ascii_lowercase 改写就是静默坏配置）。
        let normalized = match trimmed.to_ascii_lowercase().as_str() {
            "direct" | "none" | "off" | "no-proxy" => "direct".to_string(),
            "global" | "system" | "default" | "provider" => "global".to_string(),
            _ => http::validate_proxy_url(trimmed).map_err(|e| {
                coded_error("provider_model_proxy_invalid", format!("模型「{key}」代理非法：{e}"))
            })?,
        };
        out.insert(key.to_string(), normalized);
    }
    Ok(if out.is_empty() { None } else { Some(out) })
}

/// 解析 `modelFilters`（D4 模型目录 include/exclude 通配 + 精确映射）。
fn parse_model_filters(value: Option<&Value>) -> Result<Option<ModelFilterConfig>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let Some(object) = value.as_object() else {
        return Err(coded_error(
            "provider_model_filters_invalid",
            "模型过滤必须是对象（include / exclude / mappings）",
        ));
    };
    let mut config = ModelFilterConfig::default();
    if let Some(include) = object.get("include") {
        config.include = parse_filter_pattern_list(include, "include")?;
    }
    if let Some(exclude) = object.get("exclude") {
        config.exclude = parse_filter_pattern_list(exclude, "exclude")?;
    }
    if let Some(mappings) = object.get("mappings") {
        if !mappings.is_null() {
            let mapping_object = mappings.as_object().ok_or_else(|| {
                coded_error("provider_model_filters_invalid", "mappings 必须是对象（上游 id → 展示 id）")
            })?;
            if mapping_object.len() > MAX_FILTER_MAPPINGS {
                return Err(coded_error(
                    "provider_model_filters_invalid",
                    format!("模型映射最多 {MAX_FILTER_MAPPINGS} 条"),
                ));
            }
            for (raw_from, raw_to) in mapping_object {
                let from = raw_from.trim();
                let Some(to) = raw_to.as_str() else {
                    return Err(coded_error(
                        "provider_model_filters_invalid",
                        format!("映射「{from}」的目标必须是字符串"),
                    ));
                };
                let to = to.trim();
                if from.is_empty() || to.is_empty() || from.chars().count() > 200 || to.chars().count() > 200 {
                    return Err(coded_error(
                        "provider_model_filters_invalid",
                        "模型映射的源/目标 id 不能为空且 ≤200 字符",
                    ));
                }
                // 别名不得携带命名空间分隔符：否则对外模型名会被切成两段前缀。
                if to.contains('/') || to.contains(':') {
                    return Err(coded_error(
                        "provider_model_mapping_invalid",
                        format!("模型映射别名「{to}」不得包含 / 或 :"),
                    ));
                }
                config.mappings.insert(from.to_string(), to.to_string());
            }
        }
    }
    if config.include.is_empty() && config.exclude.is_empty() && config.mappings.is_empty() {
        Ok(None)
    } else {
        Ok(Some(config))
    }
}

fn parse_filter_pattern_list(value: &Value, field: &str) -> Result<Vec<String>, String> {
    let array = value.as_array().ok_or_else(|| {
        coded_error("provider_model_filters_invalid", format!("{field} 必须是字符串数组"))
    })?;
    if array.len() > MAX_FILTER_PATTERNS {
        return Err(coded_error(
            "provider_model_filters_invalid",
            format!("{field} 最多 {MAX_FILTER_PATTERNS} 条"),
        ));
    }
    let mut out = Vec::new();
    for item in array {
        let pattern = item.as_str().ok_or_else(|| {
            coded_error("provider_model_filters_invalid", format!("{field} 每项必须是字符串"))
        })?;
        let trimmed = pattern.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.chars().count() > 100 {
            return Err(coded_error(
                "provider_model_filters_invalid",
                format!("{field} 模式「{trimmed}」过长（≤100 字符）"),
            ));
        }
        out.push(trimmed.to_string());
    }
    Ok(out)
}

/// 通配匹配（`*` 匹配任意序列、`?` 匹配单个字符；大小写不敏感）。纯函数，DP 实现。
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().flat_map(char::to_lowercase).collect();
    let t: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let mut dp = vec![vec![false; t.len() + 1]; p.len() + 1];
    dp[0][0] = true;
    for i in 1..=p.len() {
        if p[i - 1] == '*' {
            dp[i][0] = dp[i - 1][0];
        }
    }
    for i in 1..=p.len() {
        for j in 1..=t.len() {
            if p[i - 1] == '*' {
                dp[i][j] = dp[i - 1][j] || dp[i][j - 1];
            } else if p[i - 1] == '?' || p[i - 1] == t[j - 1] {
                dp[i][j] = dp[i - 1][j - 1];
            }
        }
    }
    dp[p.len()][t.len()]
}

/// 对拉取到的模型目录应用 include/exclude 通配与精确映射（D4）。
/// 无过滤配置时原样返回；映射后去重保序、上限 500。
pub fn apply_model_filters(models: &[String], filter: Option<&ModelFilterConfig>) -> Vec<String> {
    let Some(config) = filter else {
        return models.to_vec();
    };
    if config.include.is_empty() && config.exclude.is_empty() && config.mappings.is_empty() {
        return models.to_vec();
    }
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for model in models {
        if !config.include.is_empty() && !config.include.iter().any(|p| glob_match(p, model)) {
            continue;
        }
        if config.exclude.iter().any(|p| glob_match(p, model)) {
            continue;
        }
        let mapped = config.mappings.get(model).map(String::as_str).unwrap_or(model.as_str());
        let mapped = mapped.trim();
        if mapped.is_empty() || mapped.chars().count() > 200 {
            continue;
        }
        if seen.insert(mapped.to_string()) {
            out.push(mapped.to_string());
        }
    }
    out.truncate(500);
    out
}

/// 单模型代理解析结果（D4）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelProxyChoice {
    /// 显式直连（覆盖供应商级代理）。
    Direct,
    /// 回退到供应商级代理（无则 None）。
    Global,
    /// 具体代理 URL。
    Url(String),
}

/// 解析某个模型实际应使用的代理：精确键 → 最长通配键 → 供应商级代理。
/// `direct` 显式直连；`global` 回退供应商代理；具体 URL 直接使用。
pub fn resolve_model_proxy(
    provider_proxy: Option<&str>,
    model_proxies: Option<&BTreeMap<String, String>>,
    model: &str,
) -> Option<ModelProxyChoice> {
    let entry = model_proxies.and_then(|map| {
        if let Some(exact) = map.get(model) {
            return Some(exact.clone());
        }
        map.iter()
            .filter(|(key, _)| key.contains('*') || key.contains('?'))
            .filter(|(key, _)| glob_match(key, model))
            .max_by_key(|(key, _)| key.len())
            .map(|(_, value)| value.clone())
    });
    let provider_choice = provider_proxy
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(|url| ModelProxyChoice::Url(url.to_string()));
    match entry.as_deref().map(str::trim) {
        Some("direct") => Some(ModelProxyChoice::Direct),
        // `global` / 空串（历史数据）一律按「未指定」→ 回落 provider 级代理。
        Some("global") | Some("") | None => provider_choice,
        Some(url) => Some(ModelProxyChoice::Url(url.to_string())),
    }
}

/// 连通性测试：探测 `GET {baseUrl}/v1/models`（按 apiFormat 带鉴权头）。
///
/// 测试完成后**最佳努力**把 `lastTestedAt` / `lastTestStatus` 写回台账对应记录
/// （仅当 payload 带 id 且记录已存在）；落盘失败、无 id、记录不存在都静默降级，
/// 绝不改变测试结果本身（测试是只读探测，持久化是附加观测）。
pub fn test(payload: Value) -> Result<Value, String> {
    let id = field_str(&payload, "id")
        .or_else(|| payload.get("provider").and_then(|p| field_str(p, "id")))
        .unwrap_or_default();
    // §13.2：platform 投影无独立 baseUrl/Key，禁止走供应商连通性探测。
    ensure_not_platform(&id)?;
    let target = resolve_probe_target(&payload)?;
    let outcome = http::probe(
        &target.base_url,
        &target.api_format,
        &target.api_key,
        target.models_url.as_deref(),
        &target.options,
    );
    if !id.is_empty() {
        // 与 backup.rs / crypto_at_rest.rs 的冻结时间同口径：RFC3339 UTC 秒精度。
        let tested_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        record_test_result_at(&providers_file_path(), &id, outcome.ok, tested_at);
        // 用户主动测试 ⇒ 清掉该 member 的冷却/错误标记（§5.4）。
        clear_provider_rests(&id);
    }
    let filtered_models = apply_model_filters(
        outcome.models.as_deref().unwrap_or(&[]),
        target.model_filters.as_ref(),
    );
    Ok(json!({
        "ok": outcome.ok,
        "status": outcome.status,
        "latencyMs": outcome.latency_ms,
        "message": outcome.message,
        "models": filtered_models,
    }))
}

/// D4 真实 SSE 流检查（只读探测，不落盘）。
///
/// 入参（payload 平铺）：`id`（从台账补全）或 `baseUrl`/`apiFormat`/`apiKey`；
/// 可选 `model`（缺省取台账第一个模型）、`modelsUrl`、`proxyUrl`、`slots`、`userAgent`、
/// `requestHeaders`。返回序列化的 [`http::StreamProbeOutcome`]（camelCase）。
/// 与 O2 `stream_check`（纯 GET 可达性）区分：本函数发最小流式 POST 并读首个 SSE 事件。
pub fn stream_probe(payload: Value) -> Result<Value, String> {
    let id = field_str(&payload, "id")
        .or_else(|| payload.get("provider").and_then(|p| field_str(p, "id")))
        .unwrap_or_default();
    if !id.is_empty() {
        ensure_not_platform(&id)?;
    }
    let target = resolve_probe_target(&payload)?;
    let model = field_str(&payload, "model")
        .or_else(|| target.models.first().cloned())
        .filter(|m| !m.trim().is_empty());
    let outcome = http::stream_probe(
        &target.base_url,
        &target.api_format,
        &target.api_key,
        model.as_deref(),
        &target.options,
    );
    serde_json::to_value(outcome).map_err(|e| format!("序列化流检查结果失败：{e}"))
}

/// 抓取模型列表：解析 `data[].id` / `models[]` 等形态。
pub fn models(payload: Value) -> Result<Value, String> {
    let id = field_str(&payload, "id")
        .or_else(|| payload.get("provider").and_then(|p| field_str(p, "id")))
        .unwrap_or_default();
    // §13.2：platform 模型由统一网关模型目录提供，禁止走供应商抓取。
    ensure_not_platform(&id)?;
    let target = resolve_probe_target(&payload)?;
    let outcome = http::fetch_models(
        &target.base_url,
        &target.api_format,
        &target.api_key,
        target.models_url.as_deref(),
        &target.options,
    );
    let filtered_models = match id.is_empty() {
        true => apply_model_filters(&outcome.models, target.model_filters.as_ref()),
        false => match load_records_at(&providers_file_path()).into_iter().find(|r| r.id == id) {
            Some(record) if record.catalog.is_some() => {
                // P3：`catalog.listOff / picked / unlisted / delisted` 在拉取结果上立即生效。
                crate::modules::provider_capabilities::apply_catalog_to_models(&record, &outcome.models)
            }
            _ => apply_model_filters(&outcome.models, target.model_filters.as_ref()),
        },
    };
    Ok(json!({
        "ok": outcome.ok,
        "models": filtered_models,
        "message": outcome.message,
    }))
}

/// O1 多端点并发速度测试（只读探测，不落盘）。
///
/// 入参（payload 平铺）：`urls: string[]`（优先）或 `url` / `baseUrl: string`；
/// 可选 `timeoutSecs: number`（2–30，默认 8）。返回 `{ ok:true, results: [...] }`。
pub fn speedtest(payload: Value) -> Result<Value, String> {
    let mut urls: Vec<String> = Vec::new();
    if let Some(arr) = payload.get("urls").and_then(Value::as_array) {
        for item in arr {
            if let Some(s) = item.as_str() {
                urls.push(s.to_string());
            }
        }
    }
    if urls.is_empty() {
        if let Some(single) = field_str(&payload, "url").or_else(|| field_str(&payload, "baseUrl")) {
            urls.push(single);
        }
    }
    let timeout_secs = payload.get("timeoutSecs").and_then(Value::as_u64);
    let results = http::speedtest_endpoints(urls, timeout_secs);
    Ok(json!({ "ok": true, "results": results }))
}

/// O2 纯可达性流检查（只读探测，不发模型请求、不带鉴权，不落盘）。
///
/// 入参：`baseUrl` / `url` 显式地址；或 `id`（从台账补全 baseUrl，platform 只读投影拒绝）。
/// 返回序列化的 [`http::ReachabilityResult`]（camelCase）。
pub fn stream_check(payload: Value) -> Result<Value, String> {
    let id = field_str(&payload, "id").unwrap_or_default();
    if !id.is_empty() {
        ensure_not_platform(&id)?;
    }
    let base_url = field_str(&payload, "baseUrl")
        .or_else(|| field_str(&payload, "url"))
        .or_else(|| {
            if id.is_empty() {
                None
            } else {
                load_records_at(&providers_file_path())
                    .into_iter()
                    .find(|r| r.id == id)
                    .map(|r| r.base_url)
            }
        })
        .unwrap_or_default();
    if base_url.trim().is_empty() {
        return Ok(json!({
            "status": "failed",
            "success": false,
            "message": "缺少 Base URL，无法进行连通探活",
            "responseTimeMs": null,
            "httpStatus": null,
            "errorKind": "invalid",
            "retryCount": 0,
        }));
    }
    let timeout_secs = payload.get("timeoutSecs").and_then(Value::as_u64);
    let result = http::reachability_check(&base_url, timeout_secs);
    serde_json::to_value(result).map_err(|e| format!("序列化探活结果失败：{e}"))
}

// ---------------------------------------------------------------------------
// 台账读写
// ---------------------------------------------------------------------------

fn providers_file_path() -> PathBuf {
    config::store_dir().join("providers.json")
}

/// Q10：墓碑 TTL —— 删除后 24 小时内密钥已清空但记录保留，到期物理删除。
const TOMBSTONE_TTL_MS: i64 = 24 * 60 * 60 * 1000;

/// 读**对外可见**的记录（墓碑隐藏；`purge_after` 到期的由 [`purge_tombstones_at`] 清理）。
fn load_records_at(path: &Path) -> Vec<ProviderRecord> {
    load_all_records_at(path)
        .into_iter()
        .filter(|record| record.tombstoned_at.is_none())
        .collect()
}

/// 读**全部**记录（含墓碑；仅删除 / 复活 / 清理使用）。
fn load_all_records_at(path: &Path) -> Vec<ProviderRecord> {
    // 文件缺失 → Default（空）；损坏 → eprintln 后返回 Default（空），不 panic。
    let file: ProvidersFile = state_store::load_json_or_default(path);
    file.providers
}

/// Q10：到期的墓碑物理删除；未到期的保留（崩溃后重新读台账即可续删）。
/// 返回实际删除的条数；无变化不写盘。
fn purge_tombstones_at(path: &Path, now_ms: i64) -> usize {
    let _lock = match STORE_LOCK.lock() {
        Ok(lock) => lock,
        Err(error) => {
            eprintln!("[providers] 清理墓碑拿不到台账锁（下次读取重试）：{error}");
            return 0;
        }
    };
    let records = load_all_records_at(path);
    let before = records.len();
    let kept: Vec<ProviderRecord> = records
        .into_iter()
        .filter(|record| match (record.tombstoned_at, record.purge_after) {
            (Some(_), Some(purge_after)) => purge_after > now_ms,
            (Some(_), None) => true, // 缺到期时间的旧墓碑按「未到期」保留，下一次删除会补齐
            (None, _) => true,
        })
        .collect();
    let purged = before - kept.len();
    if purged > 0 {
        if let Err(error) = save_records_at(path, &kept) {
            eprintln!("[providers] 清理墓碑失败（下次读取重试）：{error}");
            return 0;
        }
    }
    purged
}

/// 当前时间（epoch 毫秒）；测试用 `*_at` 变体注入。
fn tombstone_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

/// Q10：把记录变成墓碑 —— **先清空全部密钥**（含多 Key 池 / 协议槽 / 客户端私钥 /
/// 自定义头 / 全部代理 URL），再标记 `tombstonedAt` 与 `purgeAfter`；记录本体不动其它字段。
fn tombstone_record(record: &mut ProviderRecord, now: i64) {
    record.api_key.clear();
    for key in &mut record.keys {
        key.api_key.clear();
        // Key 级代理 URL 也可能带 user:pass。
        key.proxy = None;
    }
    if let Some(slots) = record.slots.as_mut() {
        for slot in slots.values_mut() {
            slot.api_key = None;
        }
    }
    if let Some(transport) = record.transport.as_mut() {
        transport.client_key = None;
        transport.proxy = None;
    }
    if let Some(pool) = record.account_pool.as_mut() {
        pool.account_proxies.clear();
    }
    // 自定义头 / 代理 URL 也可能携带凭据：一并清空。
    record.request_headers = None;
    record.proxy_url = None;
    record.model_proxies = None;
    record.enabled = false;
    record.tombstoned_at = Some(now);
    record.purge_after = Some(now + TOMBSTONE_TTL_MS);
}

fn save_records_at(path: &Path, records: &[ProviderRecord]) -> Result<(), String> {
    let file = ProvidersFile { version: 1, providers: records.to_vec() };
    let result = state_store::write_json_atomic(path, &file).map_err(|e| format!("写入 providers.json 失败：{e}"));
    invalidate_records_cache();
    result
}

/// 删除指定 id；返回是否真的删除了记录。
///
/// Q10：不是立刻抹掉，而是先写「墓碑」—— 清空密钥 + 标记到期时间，记录在到期前
/// 对列表 / 运行时不可见，到期后由下一次读取物理删除（崩溃续删靠记录本身）。
fn delete_record_at(path: &Path, id: &str) -> Result<bool, String> {
    delete_record_at_with_now(path, id, tombstone_now_ms())
}

fn delete_record_at_with_now(path: &Path, id: &str, now: i64) -> Result<bool, String> {
    let _lock = STORE_LOCK.lock().map_err(|e| format!("台账锁中毒：{e}"))?;
    let mut records = load_all_records_at(path);
    let Some(index) = records.iter().position(|r| r.id == id) else {
        return Ok(false);
    };
    // 幂等：已是墓碑（重复删除 / 崩溃后重试）不再重复写盘。
    if records[index].tombstoned_at.is_some() {
        return Ok(false);
    }
    tombstone_record(&mut records[index], now);
    save_records_at(path, &records)?;
    Ok(true)
}

// ---------------------------------------------------------------------------
// 只读运行时视图（gateway_sources 合成注册表消费；台账结构不对外暴露）
// ---------------------------------------------------------------------------

/// 单协议槽位的公开视图（Chat 主槽位走顶层字段，不进 slots）。
#[derive(Debug, Clone, Default)]
pub struct ProviderSlot {
    pub base_url: Option<String>,
    pub models_url: Option<String>,
    pub api_key: Option<String>,
    pub params: BTreeMap<String, String>,
}

/// 供应商列表项摘要（不含明文密钥；`has_api_key` 只给有无判定）。
#[derive(Debug, Clone)]
pub struct ProviderSummary {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub api_format: String,
    pub slot_keys: Vec<String>,
    pub has_api_key: bool,
    pub base_url: String,
    pub models: Vec<String>,
    /// P5 改名史（旧 id 仍可达当前供应商）。
    pub was: Vec<String>,
}

/// 供应商运行时视图（含明文 apiKey；仅本机进程内 relay 装配使用，不下发前端列表）。
///
/// P4：`limits / failover / pricing / request / transport / account_pool` 是
/// `ProviderRecord` 扩展子对象在网关执行层的直通引用（`runtime()` 从台账原样带入）。
#[derive(Debug, Clone, Default)]
pub struct ProviderRuntime {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub base_url: String,
    pub api_key: String,
    pub api_format: String,
    pub models: Vec<String>,
    pub models_url: Option<String>,
    pub slots: BTreeMap<String, ProviderSlot>,
    pub proxy_url: Option<String>,
    pub model_proxies: Option<BTreeMap<String, String>>,
    pub model_filters: Option<ModelFilterConfig>,
    pub request_headers: Option<BTreeMap<String, String>>,
    pub user_agent: Option<String>,
    /// 拉取 `/models` 时是否保留非聊天模型（`false` = 按 `supported_endpoint_types` 过滤）。
    pub include_non_chat_models: bool,
    /// P4 模型目录偏好（`catalog.*`：别名 / 思考档 / 价格倍率覆盖等；网关 `resolve_model` 与计费读取）。
    pub catalog: Option<ProviderCatalog>,
    /// P5 多 Key 池（启用 + 权重；冷却由 gateway 运行时维护）。
    pub keys: Vec<ProviderKey>,
    /// P5+ Key 池路由策略（空 = 默认权重轮转）。
    pub routing: Option<String>,
    /// P4 B6 并发 / 限速 / 冷却（`limits.*`；缺省继承网关全局）。
    pub limits: Option<ProviderLimits>,
    /// P4 B5 故障转移与首字门槛（`failover.*`）。
    pub failover: Option<ProviderFailover>,
    /// P4 B9 定价与计费（`pricing.*`）。
    pub pricing: Option<ProviderPricing>,
    /// P4 B10 请求形状与协议开关（`request.*`）。
    pub request: Option<ProviderRequest>,
    /// P4/P6 B11 传输与网络（`transport.*`；`proxy` 未设回落旧 `proxy_url`）。
    pub transport: Option<ProviderTransport>,
    /// P4 B4 账号池关联（`accountPool.*`）。
    pub account_pool: Option<ProviderAccountPool>,
    /// P5 B7 额度 / 预算 / 签到 / 预热（`quota.*`；网关前检 `budget` / `keySpendCaps` 读取）。
    pub quota: Option<ProviderQuota>,
}

#[derive(Debug, Clone, Default)]
struct RecordsCache {
    mtime_ms: i64,
    len: u64,
    records: Vec<ProviderRecord>,
}

/// 台账读缓存（mtime + len 兜底刷新；stat 失败视为空缓存，下次重读）。
static RECORDS_CACHE: Mutex<Option<RecordsCache>> = Mutex::new(None);

fn invalidate_records_cache() {
    if let Ok(mut cache) = RECORDS_CACHE.lock() {
        *cache = None;
    }
}

/// 清台账读缓存（`gateway_sources::invalidate` 调用；mtime+len 兜底刷新）。
pub fn invalidate_cache() {
    invalidate_records_cache();
}

fn cached_records() -> Vec<ProviderRecord> {
    let path = providers_file_path();
    let (mtime_ms, len) = match std::fs::metadata(&path) {
        Ok(meta) => (
            meta.modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0),
            meta.len(),
        ),
        Err(_) => (0, 0),
    };
    if let Ok(mut guard) = RECORDS_CACHE.lock() {
        if let Some(cache) = guard.as_ref() {
            if cache.mtime_ms == mtime_ms && cache.len == len {
                return cache.records.clone();
            }
        }
        let records = load_records_at(&path);
        *guard = Some(RecordsCache {
            mtime_ms,
            len,
            records: records.clone(),
        });
        records
    } else {
        load_records_at(&path)
    }
}

fn slot_view(slot: &ProtocolSlot) -> ProviderSlot {
    ProviderSlot {
        base_url: slot.base_url.clone(),
        models_url: slot.models_url.clone(),
        api_key: slot.api_key.clone(),
        params: slot.params.clone(),
    }
}

fn slots_view(record: &ProviderRecord) -> BTreeMap<String, ProviderSlot> {
    let Some(slots) = &record.slots else {
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    for key in SLOT_KEYS {
        if let Some(slot) = slots.get(*key) {
            out.insert((*key).to_string(), slot_view(slot));
        }
    }
    out
}

fn record_has_api_key(record: &ProviderRecord) -> bool {
    !record.api_key.is_empty()
        || record.keys.iter().any(|key| key.enabled && !key.api_key.trim().is_empty())
        || record
            .slots
            .as_ref()
            .map(|slots| {
                slots
                    .values()
                    .any(|slot| slot.api_key.as_deref().is_some_and(|k| !k.is_empty()))
            })
            .unwrap_or(false)
}

/// 全部可见供应商记录快照（不含墓碑；供本机消费方如用量峰谷计价读取完整字段）。
pub(crate) fn records_snapshot() -> Vec<ProviderRecord> {
    cached_records()
}

/// 全部供应商摘要（含未启用；保持文件顺序）。
pub fn summaries() -> Vec<ProviderSummary> {
    cached_records()
        .iter()
        .map(|r| ProviderSummary {
            id: r.id.clone(),
            name: r.name.clone(),
            enabled: r.enabled,
            api_format: r.api_format.clone(),
            slot_keys: slots_view(r).into_keys().collect(),
            has_api_key: record_has_api_key(r),
            base_url: r.base_url.clone(),
            models: r.models.clone(),
            was: r.was.clone(),
        })
        .collect()
}

/// 模型清单 URL 候选（显式 `modelsUrl` 优先，否则按 `api_format` + base 推导）。
pub fn models_url_candidates_for_format(
    base_url: &str,
    models_url: Option<&str>,
    api_format: &str,
) -> Vec<String> {
    http::models_url_candidates_for_format(base_url, models_url, api_format)
}

/// 宽容解析 `/models` 响应（去重保序，按 `include_non_chat_models` 决定是否滤非聊天模型）。
pub fn parse_models_response(body: &serde_json::Value, include_non_chat_models: bool) -> Vec<String> {
    http::parse_models_response_filtered(body, include_non_chat_models)
}

/// 按 id 取供应商运行时视图；不存在返回 `None`。
pub fn runtime(id: &str) -> Option<ProviderRuntime> {
    let record = cached_records().into_iter().find(|r| r.id == id)?;
    Some(ProviderRuntime {
        id: record.id.clone(),
        name: record.name.clone(),
        enabled: record.enabled,
        base_url: record.base_url.clone(),
        api_key: record.api_key.clone(),
        api_format: record.api_format.clone(),
        models: record.models.clone(),
        models_url: record.models_url.clone(),
        slots: slots_view(&record),
        proxy_url: record.proxy_url.clone(),
        model_proxies: record.model_proxies.clone(),
        model_filters: record.model_filters.clone(),
        request_headers: record.request_headers.clone(),
        user_agent: record.user_agent.clone(),
        include_non_chat_models: record.include_non_chat_models.unwrap_or(false),
        catalog: record.catalog.clone(),
        keys: record.keys.clone(),
        routing: record.routing.clone(),
        limits: record.limits.clone(),
        failover: record.failover.clone(),
        pricing: record.pricing.clone(),
        request: record.request.clone(),
        transport: record.transport.clone(),
        account_pool: record.account_pool.clone(),
        quota: record.quota.clone(),
    })
}

/// 按 id 取完整台账记录（含扩展字段与明文；仅本机进程内消费方使用，**不得**下发前端）。
///
/// P3 起 gateway 执行层（P4）通过本函数读取 `ProviderRecord` 的 9 个扩展子对象。
pub fn get_record(id: &str) -> Option<ProviderRecord> {
    cached_records().into_iter().find(|r| r.id == id)
}

/// P5 `providers_models_refresh` 的写回口：把刷新得到的模型目录写进既有记录的 `models`
/// （同时刷新 `updatedAt`；其余字段原样保留，不做任何合并/清洗）。
///
/// - 记录不存在：`Ok(None)`（不新增记录）；
/// - platform 只读投影：`Err([provider_readonly] …)`；
/// - 写盘失败：`Err(写入 providers.json 失败：…)`。
pub fn set_models(id: &str, models: &[String]) -> Result<Option<Value>, String> {
    if id.is_empty() {
        return Ok(None);
    }
    ensure_not_platform(id)?;
    let _lock = STORE_LOCK.lock().map_err(|e| format!("台账锁中毒：{e}"))?;
    let path = providers_file_path();
    let mut records = load_records_at(&path);
    {
        let Some(record) = records.iter_mut().find(|record| record.id == id) else {
            return Ok(None);
        };
        record.models = models.to_vec();
        record.updated_at = Some(now_ms());
    }
    save_records_at(&path, &records)?;
    gateway_sources::invalidate();
    Ok(records.iter().find(|record| record.id == id).map(masked_record_value))
}

/// P3 校验用：代理 URL 校验（与保存路径同口径，供 `provider_capabilities::validate_provider_extensions` 调用）。
pub(crate) fn validate_proxy_url_for_extension(raw: &str) -> Result<String, String> {
    http::validate_proxy_url(raw)
}

/// P3 测试用：暴露掩码投影（`provider_capabilities` 单测断言扩展域 secret 不回传明文）。
#[cfg(test)]
pub(crate) fn masked_record_value_for_test(record: &ProviderRecord) -> Value {
    masked_record_value(record)
}

/// 供应商是否启用（记录不存在按未启用处理）。
pub fn is_enabled(id: &str) -> bool {
    runtime(id).map(|r| r.enabled).unwrap_or(false)
}

/// 把一次测试结果合并进记录（纯函数，便于单测）。`tested_at` 为 RFC3339 UTC 字符串。
fn merge_test_result(record: &mut ProviderRecord, ok: bool, tested_at: String) {
    record.last_tested_at = Some(tested_at);
    record.last_test_status = Some(if ok { "ok".to_string() } else { "failed".to_string() });
}

/// 把测试结果写回台账（仅更新**已存在**记录；无 id / 记录不存在 / 写盘失败均静默返回，
/// 调用方（`test`）不把持久化失败当成测试失败）。
fn record_test_result_at(path: &Path, id: &str, ok: bool, tested_at: String) {
    if id.is_empty() {
        return;
    }
    let Ok(_lock) = STORE_LOCK.lock() else {
        return;
    };
    let mut records = load_records_at(path);
    let Some(idx) = records.iter().position(|r| r.id == id) else {
        return;
    };
    merge_test_result(&mut records[idx], ok, tested_at);
    // 写盘失败静默降级：测试结果已通过返回体给前端，落盘只是附加观测。
    let _ = save_records_at(path, &records);
}

/// test/models/stream_probe 解析出的探测目标（含 O5 请求选项与 D4 槽位/代理/过滤）。
struct ProbeTarget {
    base_url: String,
    api_format: String,
    api_key: String,
    models_url: Option<String>,
    options: http::ModelFetchOptions,
    /// 台账模型目录（stream_probe 未显式传 model 时取第一个）。
    models: Vec<String>,
    /// D4 模型目录过滤 / 映射（拉取后应用）。
    model_filters: Option<ModelFilterConfig>,
}

/// 解析 test/models 的有效目标：payload 字段优先；带 id 且密钥/地址缺失时从台账补全。
/// `models_url` 为 O5 显式覆写（可空）；O5 自定义 UA / 头 / 过滤开关同样 payload 优先、台账补全。
/// D4：激活协议非 Chat 且对应 `slots` 槽位提供端点时，用槽位 baseUrl/modelsUrl/apiKey；
/// `proxyUrl` 注入 HTTP 客户端；`modelFilters` 供拉取后过滤。
fn resolve_probe_target(payload: &Value) -> Result<ProbeTarget, String> {
    let id = field_str(payload, "id").unwrap_or_default();
    let stored = if !id.is_empty() {
        load_records_at(&providers_file_path()).into_iter().find(|r| r.id == id)
    } else {
        None
    };
    let mut base_url = field_str(payload, "baseUrl")
        .or_else(|| stored.as_ref().map(|r| r.base_url.clone()))
        .unwrap_or_default();
    let api_format = normalize_api_format(
        &field_str(payload, "apiFormat")
            .or_else(|| stored.as_ref().map(|r| r.api_format.clone()))
            .unwrap_or_else(|| "openai-chat".to_string()),
    );
    let mut api_key = field_str(payload, "apiKey")
        .or_else(|| stored.as_ref().map(|r| r.api_key.clone()))
        .unwrap_or_default();
    let mut models_url = field_str(payload, "modelsUrl")
        .or_else(|| stored.as_ref().and_then(|r| r.models_url.clone()));

    // D4 协议槽位：payload 显式带 slots 时按保存口径解析（探测载荷可能只含部分槽位，
    // parse_slots 对缺失字段宽容）；否则回退台账。
    let effective_slots: Option<BTreeMap<String, ProtocolSlot>> = if payload.get("slots").is_some() {
        parse_slots(payload.get("slots"))?
    } else {
        stored.as_ref().and_then(|r| r.slots.clone())
    };
    if let Some(slot_key) = slot_key_for_format(&api_format) {
        if let Some(slot) = effective_slots.as_ref().and_then(|m| m.get(slot_key)) {
            if let Some(url) = slot.base_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                base_url = http::normalize_base_url(url);
            }
            if models_url.is_none() {
                if let Some(url) = slot.models_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    models_url = Some(url.to_string());
                }
            }
            if api_key.is_empty() {
                if let Some(key) = slot.api_key.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    api_key = key.to_string();
                }
            }
        }
    }

    // O5 userAgent：payload 显式给出时走保存同口径校验；否则回退台账。
    let user_agent = match field_str(payload, "userAgent") {
        Some(ua) => {
            http::validate_user_agent_value(&ua).map_err(|e| {
                coded_error("provider_user_agent_invalid", format!("自定义 User-Agent 非法：{e}"))
            })?;
            Some(ua)
        }
        None => stored.as_ref().and_then(|r| r.user_agent.clone()),
    };
    // O5 requestHeaders：payload 显式带字段（含 null/空对象）时按保存口径解析；否则回退台账。
    let request_headers = if payload.get("requestHeaders").is_some() {
        parse_request_headers(payload.get("requestHeaders"))?
    } else {
        stored.as_ref().and_then(|r| r.request_headers.clone())
    };
    let include_non_chat_models = payload
        .get("includeNonChatModels")
        .and_then(Value::as_bool)
        .or_else(|| stored.as_ref().and_then(|r| r.include_non_chat_models))
        .unwrap_or(false);

    // D4 供应商级代理：payload 显式给出（含空串=清除回退台账？探测场景空串视为不覆盖，
    // 与其它可选字段一致；显式 null 也回退台账，避免测试按钮被部分更新载荷误清）。
    let proxy_url = match field_str(payload, "proxyUrl") {
        Some(raw) if !raw.trim().is_empty() => Some(
            http::validate_proxy_url(raw.trim())
                .map_err(|e| coded_error("provider_proxy_invalid", format!("代理地址非法：{e}")))?,
        ),
        _ => stored.as_ref().and_then(|r| r.proxy_url.clone()),
    };

    // D4 模型过滤 / 映射：payload 显式带 modelFilters 时解析；否则回退台账。
    let model_filters = if payload.get("modelFilters").is_some() {
        parse_model_filters(payload.get("modelFilters"))?
    } else {
        stored.as_ref().and_then(|r| r.model_filters.clone())
    };

    let models = stored.as_ref().map(|r| r.models.clone()).unwrap_or_default();

    Ok(ProbeTarget {
        base_url,
        api_format,
        api_key,
        models_url,
        options: http::ModelFetchOptions {
            user_agent,
            request_headers: request_headers.unwrap_or_default().into_iter().collect(),
            include_non_chat_models,
            proxy_url,
        },
        models,
        model_filters,
    })
}

// ---------------------------------------------------------------------------
// upsert 与字段归一化 / 校验
// ---------------------------------------------------------------------------

/// 按 id upsert（`incoming` 为 provider 对象，而非 `{ provider }` 包装）。
fn upsert_record(path: &Path, incoming: &Value) -> Result<ProviderRecord, String> {
    let _lock = STORE_LOCK.lock().map_err(|e| format!("台账锁中毒：{e}"))?;
    let mut records = load_all_records_at(path);

    let provided_id = field_str(incoming, "id").unwrap_or_default();
    let id = if provided_id.is_empty() {
        let suffix = &uuid::Uuid::new_v4().simple().to_string()[..12];
        format!("prov_{suffix}")
    } else {
        provided_id
    };

    // P5 改名史：`previousId` / `oldId` 声明本次改名前的旧 id；也可显式传 `was` 数组。
    let previous_id = incoming
        .get("previousId")
        .or_else(|| incoming.get("oldId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|old| !old.is_empty() && *old != id)
        .map(str::to_string);

    let existing_idx = records.iter().position(|r| r.id == id).or_else(|| {
        previous_id
            .as_ref()
            .and_then(|old| records.iter().position(|r| r.id == *old))
    });
    let mut merged = match existing_idx {
        Some(idx) => records[idx].clone(),
        None => ProviderRecord { id: id.clone(), ..ProviderRecord::default() },
    };
    // Q10：同 id 重新保存 = 复活墓碑（清掉标记；密钥由本次入参重新提供 / 留空）。
    merged.tombstoned_at = None;
    merged.purge_after = None;
    merged.id = id.clone();
    // 改名史：保留已有 was，并入显式 was 与 previousId；去掉当前 id 与重复项。
    let mut was: Vec<String> = merged.was.clone();
    if let Some(list) = incoming.get("was").and_then(Value::as_array) {
        for old in list {
            if let Some(old) = old.as_str() {
                was.push(old.trim().to_string());
            }
        }
    }
    if let Some(old) = &previous_id {
        was.push(old.clone());
    }
    let mut seen_was: HashSet<String> = HashSet::new();
    merged.was = was
        .into_iter()
        .filter(|old| !old.is_empty() && *old != id)
        .filter(|old| seen_was.insert(old.clone()))
        .collect();

    // name：非空才覆盖（toggle 等部分更新不带 name，保留旧值）。
    if let Some(name) = field_str(incoming, "name") {
        merged.name = name;
    }
    // baseUrl：非空时归一化（去尾斜杠 / 误贴端点后缀）。
    if let Some(base_url) = field_str(incoming, "baseUrl") {
        merged.base_url = http::normalize_base_url(&base_url);
    }
    // apiFormat：归一到三种契约值。
    if let Some(api_format) = field_str(incoming, "apiFormat") {
        merged.api_format = normalize_api_format(&api_format);
    }
    // apiKey：非空覆盖；空串/缺省保留旧 key（编辑时前端不必回传密钥）。
    if let Some(api_key) = field_str(incoming, "apiKey") {
        if is_masked_secret(&api_key) {
            return Err(coded_error(
                "provider_key_masked",
                "收到脱敏后的 apiKey；请留空保留旧密钥，或提交新的明文密钥".to_string(),
            ));
        }
        merged.api_key = api_key;
    }
    // models：字段存在即整体替换（兼容数组与换行/逗号分隔字符串）。
    if let Some(models_value) = incoming.get("models") {
        merged.models = normalize_models_value(models_value);
    }
    // enabled：显式布尔才覆盖；新建缺省 true。
    if let Some(enabled) = incoming.get("enabled").and_then(Value::as_bool) {
        merged.enabled = enabled;
    } else if existing_idx.is_none() {
        merged.enabled = true;
    }
    // notes：字段存在即覆盖；空白 → None。
    if let Some(notes) = incoming.get("notes") {
        merged.notes = notes
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
    }
    // presetId：字段存在即覆盖；空白 → None。
    if let Some(preset_id) = incoming.get("presetId") {
        merged.preset_id = preset_id
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
    }
    // A2 dedicatedPort：字段存在即覆盖（null 显式关闭）；缺省保留旧值（toggle 部分更新不带它）。
    // `get` 对显式 null 返回 Some(Null)，可区分「字段存在但为 null」与「缺省」。
    if incoming.get("dedicatedPort").is_some() {
        merged.dedicated_port = parse_dedicated_port(incoming.get("dedicatedPort"))?;
    }
    // O5 modelsUrl：字段存在即覆盖（null/空白 → None 清除）；非空走与 Base URL 同口径校验。
    if incoming.get("modelsUrl").is_some() {
        let raw = incoming.get("modelsUrl").and_then(Value::as_str).unwrap_or("");
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            merged.models_url = None;
        } else {
            merged.models_url = Some(http::validate_probe_url(trimmed).map_err(|e| {
                coded_error("provider_models_url_invalid", format!("模型列表 URL 非法：{e}"))
            })?);
        }
    }
    // O6 logoDataUrl：字段存在即覆盖（null/空白 → None 清除）；仅接受合法内联 PNG data URI。
    if incoming.get("logoDataUrl").is_some() {
        let raw = incoming.get("logoDataUrl").and_then(Value::as_str).unwrap_or("");
        merged.logo_data_url = validate_logo_data_url(raw)?;
    }
    // O5 userAgent：字段存在即覆盖（null/空白 → None 清除）；必须是合法 HTTP 头值。
    if incoming.get("userAgent").is_some() {
        let raw = incoming.get("userAgent").and_then(Value::as_str).unwrap_or("");
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            merged.user_agent = None;
        } else {
            http::validate_user_agent_value(trimmed).map_err(|e| {
                coded_error("provider_user_agent_invalid", format!("自定义 User-Agent 非法：{e}"))
            })?;
            merged.user_agent = Some(trimmed.to_string());
        }
    }
    // O5 requestHeaders：字段存在即覆盖（null/空对象 → None 清除）；条数/名长/值长/头合法性校验。
    if incoming.get("requestHeaders").is_some() {
        merged.request_headers = parse_request_headers(incoming.get("requestHeaders"))?;
    }
    // O5 includeNonChatModels：显式布尔才覆盖；缺省保留旧值（新建默认 None=过滤）。
    if let Some(flag) = incoming.get("includeNonChatModels").and_then(Value::as_bool) {
        merged.include_non_chat_models = Some(flag);
    }
    // D4 slots：字段存在即覆盖（null/空对象 → None 清除）；键白名单 + URL/Key/参数校验。
    if incoming.get("slots").is_some() {
        merged.slots = parse_slots(incoming.get("slots"))?;
    }
    // D4 proxyUrl：字段存在即覆盖（null/空白 → None 清除）；http/https/socks5 校验。
    if incoming.get("proxyUrl").is_some() {
        let raw = incoming.get("proxyUrl").and_then(Value::as_str).unwrap_or("");
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            merged.proxy_url = None;
        } else {
            merged.proxy_url = Some(
                http::validate_proxy_url(trimmed)
                    .map_err(|e| coded_error("provider_proxy_invalid", format!("代理地址非法：{e}")))?,
            );
        }
    }
    // D4 modelProxies：字段存在即覆盖（null/空对象 → None 清除）；core 只做校验与解析，
    // 实际 relay 转发由 gateway 域消费（见 D4 报告未闭合项）。
    if incoming.get("modelProxies").is_some() {
        merged.model_proxies = parse_model_proxies(incoming.get("modelProxies"))?;
    }
    // D4 modelFilters：字段存在即覆盖（null/空 → None 清除）；include/exclude 通配 + 映射。
    if incoming.get("modelFilters").is_some() {
        merged.model_filters = parse_model_filters(incoming.get("modelFilters"))?;
    }

    // P3：9 个能力域子对象与 keys[] 是整体替换；域内 secret 收到空串 / 脱敏值时继承旧值
    // （前端列表只拿到脱敏值，编辑同域其它字段时不至于把已保存的 token / 私钥 / Key 冲掉）。
    let old_quota_token = merged
        .quota
        .as_ref()
        .and_then(|q| q.balance_probe.as_ref())
        .and_then(|b| b.token.clone());
    let old_client_key = merged.transport.as_ref().and_then(|t| t.client_key.clone());
    let old_keys = merged.keys.clone();

    // P5 keys：字段存在即整体替换（null/空数组清除）；空 key 丢弃，weight 0..=100。
    if incoming.get("keys").is_some() {
        merged.keys = parse_provider_keys_merged(incoming.get("keys"), &old_keys)?;
    }
    // P5+ routing：字段存在即覆盖（null/空 → None 恢复默认）。
    // 自定义策略名同口径 `[a-z0-9][a-z0-9-]{0,31}`；内置策略名照常放行，保留名拒绝。
    if incoming.get("routing").is_some() {
        let raw = incoming
            .get("routing")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if raw.is_empty() {
            merged.routing = None;
        } else if !is_valid_provider_routing_name(&raw) {
            return Err(coded_error(
                "provider_routing_invalid",
                "routing 必须是策略名（小写字母/数字开头，可含连字符，长度 ≤32）".to_string(),
            ));
        } else if routing_registry::is_reserved(&raw) {
            // 旧配置兼容：smart/default/none/... 一直按「默认策略」解析（见 gateway
            // `RoutingStrategy::parse`）。保存时归一为 None；保留名只禁止用于
            // `custom_routings` 自定义注册，不拒绝老 provider 记录。
            merged.routing = None;
        } else if routing_registry::is_builtin(&raw)
            || routing_registry::resolve_custom_base(&raw).is_some()
        {
            merged.routing = Some(raw);
        } else {
            // 格式合法但既非内置 / 别名，也未在共享注册表中注册：明确报错，不再静默
            // 回落默认策略。注册表由 gateway 配置 `custom_routings` 加载 / 保存后同步。
            return Err(coded_error(
                "routing_strategy_unregistered",
                format!("routing 策略 `{raw}` 未注册：需为内置策略或已注册的自定义策略名"),
            ));
        }
    }

    // P3（docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md §5.5）：9 个能力域子对象。
    // 字段存在即整体覆盖（null → None 清除）；缺省保留旧值（部分更新不丢配置）。
    if incoming.get("meta").is_some() {
        merged.meta = parse_extension_object::<ProviderMeta>(incoming.get("meta"), "meta")?;
    }
    if incoming.get("catalog").is_some() {
        merged.catalog = parse_extension_object::<ProviderCatalog>(incoming.get("catalog"), "catalog")?;
    }
    if incoming.get("failover").is_some() {
        merged.failover = parse_extension_object::<ProviderFailover>(incoming.get("failover"), "failover")?;
    }
    if incoming.get("limits").is_some() {
        merged.limits = parse_extension_object::<ProviderLimits>(incoming.get("limits"), "limits")?;
    }
    if incoming.get("quota").is_some() {
        merged.quota = parse_extension_object::<ProviderQuota>(incoming.get("quota"), "quota")?;
    }
    if incoming.get("pricing").is_some() {
        merged.pricing = parse_extension_object::<ProviderPricing>(incoming.get("pricing"), "pricing")?;
    }
    if incoming.get("request").is_some() {
        merged.request = parse_extension_object::<ProviderRequest>(incoming.get("request"), "request")?;
    }
    if incoming.get("transport").is_some() {
        merged.transport = parse_extension_object::<ProviderTransport>(incoming.get("transport"), "transport")?;
    }
    if incoming.get("accountPool").is_some() {
        merged.account_pool =
            parse_extension_object::<ProviderAccountPool>(incoming.get("accountPool"), "accountPool")?;
    }
    // P3：扩展域 secret 继承（空串 / 掩码 → 旧值；旧值也没有则保持空 / None）。
    if let Some(quota) = merged.quota.as_mut() {
        if let Some(probe) = quota.balance_probe.as_mut() {
            if matches!(probe.token.as_deref(), Some(v) if v.trim().is_empty() || is_masked_secret(v)) {
                probe.token = old_quota_token.clone();
            }
        }
    }
    if let Some(transport) = merged.transport.as_mut() {
        if matches!(transport.client_key.as_deref(), Some(v) if v.trim().is_empty() || is_masked_secret(v)) {
            transport.client_key = old_client_key.clone();
        }
    }
    crate::modules::provider_capabilities::validate_provider_extensions(&merged)?;

    // 合并后校验（支持只传 {id, enabled} 的启停更新）。
    if merged.name.trim().is_empty() {
        return Err("供应商名称不能为空".to_string());
    }
    if merged.name.chars().count() > 40 {
        return Err("供应商名称不能超过 40 个字符".to_string());
    }
    if merged.base_url.trim().is_empty() {
        return Err("Base URL 不能为空".to_string());
    }
    validate_base_url(&merged.base_url)?;
    if merged.api_format.is_empty() {
        merged.api_format = "openai-chat".to_string();
    }
    // A2：同台账内 dedicated_port 冲突（排除自身）。主网关 / 平台网关端口由宿主 B2 调
    // `dedicated_port_conflict(port, id, records, external_ports)` 预检（core 不持网关运行时配置）。
    if let Some(port) = merged.dedicated_port {
        let record_values: Vec<Value> = records
            .iter()
            .map(|record| serde_json::to_value(record).unwrap_or(Value::Null))
            .collect();
        if let Some(conflict) =
            dedicated_port_conflict(port, Some(&merged.id), &record_values, &[])
        {
            return Err(conflict);
        }
    }

    let now = now_ms();
    if let Some(idx) = existing_idx {
        if merged.created_at.is_none() {
            merged.created_at = Some(now);
        }
        merged.updated_at = Some(now);
        records[idx] = merged.clone();
    } else {
        merged.created_at = Some(now);
        merged.updated_at = Some(now);
        records.push(merged.clone());
    }

    save_records_at(path, &records)?;
    Ok(merged)
}

/// 解析 P3 扩展子对象：`null` → `None`（显式清除）；对象 → 反序列化；类型不符 → 稳定错误码。
fn parse_extension_object<T: serde::de::DeserializeOwned>(
    value: Option<&Value>,
    field: &str,
) -> Result<Option<T>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    if !value.is_object() {
        return Err(coded_error(
            format!("provider_{field}_invalid").as_str(),
            format!("{field} 必须是对象（或 null 清除）"),
        ));
    }
    serde_json::from_value::<T>(value.clone())
        .map(Some)
        .map_err(|e| coded_error(format!("provider_{field}_invalid").as_str(), format!("{field} 非法：{e}")))
}

/// P3：`keys[]` 整体替换时，`apiKey` 为空串或脱敏值的条目继承旧池明文 Key：
/// - 带 `id` 的条目按 `id` 精确匹配（命中：空串 / 脱敏都继承旧明文；脱敏匹配不到 → `provider_key_masked`）；
/// - 不带 `id` 的条目：空串按原位置继承（无旧位则丢弃）；脱敏值无 `id` 无法确认归属 → `provider_key_masked`。
/// 合法的新明文照常写入；空 Key 丢弃；重复明文去重。
fn parse_provider_keys_merged(value: Option<&Value>, existing: &[ProviderKey]) -> Result<Vec<ProviderKey>, String> {
    let Some(value) = value.filter(|v| !v.is_null()) else {
        return Ok(Vec::new());
    };
    let Some(items) = value.as_array() else {
        return Err(coded_error("provider_keys_invalid", "keys 必须是数组".to_string()));
    };
    let mut out: Vec<ProviderKey> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for (idx, item) in items.iter().enumerate() {
        let key = match item {
            Value::String(raw) => ProviderKey { api_key: raw.trim().to_string(), ..ProviderKey::default() },
            Value::Object(_) => serde_json::from_value::<ProviderKey>(item.clone())
                .map_err(|e| coded_error("provider_keys_invalid", format!("Key 条目非法：{e}")))?,
            _ => return Err(coded_error("provider_keys_invalid", "Key 条目必须是字符串或对象".to_string())),
        };
        let mut key = ProviderKey { api_key: key.api_key.trim().to_string(), ..key };
        if key.api_key.is_empty() || is_masked_secret(&key.api_key) {
            let masked = is_masked_secret(&key.api_key);
            let id_given = key.id.as_deref().map(str::trim).filter(|id| !id.is_empty());
            let inherited = match id_given {
                Some(id) => existing.iter().find(|k| k.id.as_deref() == Some(id)).map(|k| k.api_key.clone()),
                // 无 id：只有空串可按原位置继承；脱敏值归属不明，直接拒绝（不静默继承 / 不静默丢弃）。
                None if masked => None,
                None => existing.get(idx).map(|k| k.api_key.clone()),
            };
            match inherited {
                Some(old) if !old.is_empty() => key.api_key = old,
                _ if masked => {
                    return Err(coded_error(
                        "provider_key_masked",
                        "keys 收到脱敏后的 apiKey；请带 id 匹配旧池 Key 继承，或提交新的明文密钥".to_string(),
                    ));
                }
                _ => continue,
            }
        }
        if is_masked_secret(&key.api_key) {
            return Err(coded_error(
                "provider_key_masked",
                "keys 收到脱敏后的 apiKey；请省略/留空保留旧池，或提交新的明文密钥".to_string(),
            ));
        }
        if key.api_key.is_empty() {
            continue;
        }
        if key.api_key.len() > 4096 {
            return Err(coded_error("provider_key_too_long", "Key 长度超过 4096".to_string()));
        }
        if key.weight > 100 {
            return Err(coded_error("provider_key_weight_invalid", "Key 权重必须在 0..=100".to_string()));
        }
        if !seen.insert(key.api_key.clone()) {
            continue;
        }
        out.push(key);
    }
    Ok(out)
}

fn normalize_api_format(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "anthropic" | "claude" => "anthropic".to_string(),
        "openai-responses" | "responses" => "openai-responses".to_string(),
        // D4：Gemini 原生协议（:streamGenerateContent / v1beta/models）。
        "gemini" | "google" => "gemini".to_string(),
        _ => "openai-chat".to_string(),
    }
}

/// 主协议格式 → `slots` map 的键（Chat 是顶层主槽位，不进 slots）。
fn slot_key_for_format(api_format: &str) -> Option<&'static str> {
    match api_format {
        "openai-responses" => Some("responses"),
        "anthropic" => Some("anthropic"),
        "gemini" => Some("gemini"),
        _ => None,
    }
}

/// 兼容 `models: string[]` 与 `models: "a,b\nc"` 两种入参，归一化为去空/去重数组。
fn normalize_models_value(value: &Value) -> Vec<String> {
    let mut raw: Vec<String> = Vec::new();
    if let Some(arr) = value.as_array() {
        for item in arr {
            if let Some(s) = item.as_str() {
                raw.push(s.to_string());
            } else if let Some(id) = item.get("id").and_then(Value::as_str) {
                raw.push(id.to_string());
            }
        }
    } else if let Some(s) = value.as_str() {
        raw.extend(s.split([',', '，', '\n', ';', '；']).map(str::to_string));
    }
    normalize_models(raw)
}

fn normalize_models(raw: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for item in raw {
        let trimmed = item.trim();
        if trimmed.is_empty() || trimmed.len() > 200 {
            continue;
        }
        if seen.insert(trimmed.to_string()) {
            out.push(trimmed.to_string());
        }
    }
    out.truncate(500);
    out
}

/// 轻量 URL 校验：必须 http(s)、禁止内嵌凭据、http 仅限本机回环（防 SSRF/明文外发）。
fn validate_base_url(url: &str) -> Result<(), String> {
    let lower = url.to_ascii_lowercase();
    let scheme = if lower.starts_with("https://") {
        "https"
    } else if lower.starts_with("http://") {
        "http"
    } else {
        return Err("Base URL 必须以 http:// 或 https:// 开头".to_string());
    };
    let rest = &url[scheme.len() + 3..];
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() {
        return Err("Base URL 缺少主机名".to_string());
    }
    if authority.contains('@') {
        return Err("Base URL 不能包含用户名/密码（user:pass@），请直接在 API Key 字段填写密钥".to_string());
    }
    if scheme == "http" {
        let host = if let Some(rest) = authority.strip_prefix('[') {
            rest.split(']').next().unwrap_or("")
        } else {
            authority.split(':').next().unwrap_or("")
        };
        let loopback = host == "localhost" || host == "::1" || host.starts_with("127.");
        if !loopback {
            return Err("非本机地址必须使用 https://（http 仅允许 127.0.0.1 / localhost）".to_string());
        }
    }
    if url.chars().count() > 512 {
        return Err("Base URL 过长（≤512 字符）".to_string());
    }
    Ok(())
}

/// O6 自定义 Logo data URI 前缀（与前端 `providers-logo-upload.ts` 一致）。
const LOGO_DATA_PREFIX: &str = "data:image/png;base64,";
/// 整个 data URI 字符串上限（前端输出 96×96 PNG，最坏 base64 约 50KB，留余量）。
const LOGO_MAX_STRING_LEN: usize = 64 * 1024;
/// base64 解码后字节上限（防止超大图撑爆 providers.json）。
const LOGO_MAX_DECODED_LEN: usize = 64 * 1024;
/// PNG 宽高上限（前端只输出 96×96，留余量到 256）。
const LOGO_MAX_DIMENSION: u32 = 256;
/// PNG 8 字节签名。
const PNG_SIGNATURE: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];

/// 校验并归一化自定义 Logo（O6）。
///
/// 对齐 cc-switch `services/provider/icon.rs::validate_icon` 的安全口径，但我方不引入
/// `png` crate（Cargo.toml 不在允许修改域），改用「前缀 + 大小上限 + base64 解码 +
/// PNG magic bytes + IHDR 宽高字段」轻量校验：
/// - 空串 / null → `Ok(None)`（清除自定义 Logo，回退品牌瓦片）；
/// - 非 `data:image/png;base64,` 前缀（含 SVG / 任意文件路径 / http URL）→ 拒绝；
/// - 字符串 / 解码字节超上限、base64 非法、magic 不符、IHDR 宽高为 0 或超 256 → 拒绝。
///
/// 文件名由前端 canvas 生成 data URI，服务端不接受任意路径，故无路径穿越面。
fn validate_logo_data_url(raw: &str) -> Result<Option<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let invalid = || coded_error("provider_logo_invalid", "自定义 Logo 无效：仅支持 ≤64KB 的 PNG 图片（data:image/png;base64）");
    if !trimmed.starts_with(LOGO_DATA_PREFIX) {
        return Err(invalid());
    }
    if trimmed.len() > LOGO_MAX_STRING_LEN {
        return Err(coded_error("provider_logo_invalid", "自定义 Logo 过大（data URI 上限 64KB）"));
    }
    let encoded = &trimmed[LOGO_DATA_PREFIX.len()..];
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| invalid())?;
    if bytes.len() > LOGO_MAX_DECODED_LEN {
        return Err(coded_error("provider_logo_invalid", "自定义 Logo 解码后过大（上限 64KB）"));
    }
    if bytes.len() < 24 || bytes[..8] != PNG_SIGNATURE {
        return Err(invalid());
    }
    // IHDR 块：签名后 4 字节长度 + 4 字节 "IHDR"，随后是大端 u32 宽 / 高。
    if &bytes[12..16] != b"IHDR" {
        return Err(invalid());
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    if width == 0 || height == 0 || width > LOGO_MAX_DIMENSION || height > LOGO_MAX_DIMENSION {
        return Err(coded_error(
            "provider_logo_invalid",
            "自定义 Logo 尺寸非法：宽高需在 1–256px 之间",
        ));
    }
    Ok(Some(trimmed.to_string()))
}

// ---------------------------------------------------------------------------
// O6 「我的图标」库（custom_icons.json；core 侧可选存储 + 校验 + 读取）
//
// 与 cc-switch `services/provider/icon.rs` 的 settings `custom_icons` 键等价的最小形态：
// 本仓 core 供应商域用 `config::store_dir()/custom_icons.json` 文件存储（settings 模块不在
// 本轮允许改动域）；条目 data 与 ProviderRecord.logo_data_url 同形态（内联 PNG data URI），
// 复用 [`validate_logo_data_url`] 校验。前端选择器 / Tauri 命令注册留阶段 2。
// ---------------------------------------------------------------------------

/// 图标库条目（camelCase 序列化；`data` 为内联 PNG data URI）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct CustomIconRecord {
    id: String,
    name: String,
    data: String,
    created_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct CustomIconsFile {
    version: u32,
    icons: Vec<CustomIconRecord>,
}

/// 图标库上限（参考 cc-switch `MAX_LIBRARY_ICONS`，取 64）。
const CUSTOM_ICONS_MAX: usize = 64;
/// 图标名称长度上限（字符）。
const CUSTOM_ICON_NAME_MAX_CHARS: usize = 40;

fn custom_icons_file_path() -> PathBuf {
    config::store_dir().join("custom_icons.json")
}

fn load_custom_icons_at(path: &Path) -> Vec<CustomIconRecord> {
    let file: CustomIconsFile = state_store::load_json_or_default(path);
    file.icons
}

fn save_custom_icons_at(path: &Path, icons: &[CustomIconRecord]) -> Result<(), String> {
    let file = CustomIconsFile { version: 1, icons: icons.to_vec() };
    state_store::write_json_atomic(path, &file).map_err(|e| format!("写入 custom_icons.json 失败：{e}"))
}

/// 校验图标库条目名称 + data URI（复用 Logo 校验口径；data 必须非空合法）。
fn validate_custom_icon_entry(name: &str, data: &str) -> Result<(), String> {
    let trimmed_name = name.trim();
    if trimmed_name.is_empty() {
        return Err(coded_error("provider_custom_icons_invalid", "图标名称不能为空"));
    }
    if trimmed_name.chars().count() > CUSTOM_ICON_NAME_MAX_CHARS {
        return Err(coded_error(
            "provider_custom_icons_invalid",
            format!("图标名称不能超过 {CUSTOM_ICON_NAME_MAX_CHARS} 个字符"),
        ));
    }
    match validate_logo_data_url(data)? {
        Some(_) => Ok(()),
        None => Err(coded_error("provider_custom_icons_invalid", "图标数据不能为空")),
    }
}

/// 列出图标库（宿主入口；Tauri 命令 / server handler 共用）。
pub fn custom_icons_list(_payload: Value) -> Result<Value, String> {
    let icons = load_custom_icons_at(&custom_icons_file_path());
    Ok(json!({ "icons": icons }))
}

/// 新增 / 更新图标库条目（宿主入口）。
///
/// payload 为 `{ icon: { id?, name, data } }`，也容忍平铺 `{ id?, name, data }`。
/// - 带 `id` 且命中：更新名称 / 数据（重新校验），返回 `{ icon, updated: true }`；
/// - 无 id 或未命中：按 data 去重（已存在则原样返回 `existed: true`），否则新增到最前；
///   超 [`CUSTOM_ICONS_MAX`] 返回稳定码 `provider_custom_icons_full`。
pub fn custom_icons_upsert(payload: Value) -> Result<Value, String> {
    custom_icons_upsert_at(&custom_icons_file_path(), &payload)
}

fn custom_icons_upsert_at(path: &Path, payload: &Value) -> Result<Value, String> {
    let _lock = STORE_LOCK.lock().map_err(|e| format!("台账锁中毒：{e}"))?;
    let incoming = payload.get("icon").unwrap_or(payload);
    let id = field_str(incoming, "id").unwrap_or_default();
    let name = incoming.get("name").and_then(Value::as_str).unwrap_or("");
    let data = incoming.get("data").and_then(Value::as_str).unwrap_or("");
    validate_custom_icon_entry(name, data)?;
    let name = name.trim().to_string();
    let data = data.trim().to_string();

    let mut icons = load_custom_icons_at(path);

    // 更新既有条目（按 id）。
    if !id.is_empty() {
        if let Some(idx) = icons.iter().position(|icon| icon.id == id) {
            icons[idx].name = name.clone();
            icons[idx].data = data.clone();
            save_custom_icons_at(path, &icons)?;
            return Ok(json!({ "icon": icons[idx], "updated": true, "existed": false }));
        }
    }

    // 按 data 去重：同一张图已在库中则原样返回（参考 cc-switch add_library_icon）。
    if let Some(existing) = icons.iter().find(|icon| icon.data == data) {
        return Ok(json!({ "icon": existing, "updated": false, "existed": true }));
    }

    if icons.len() >= CUSTOM_ICONS_MAX {
        return Err(coded_error(
            "provider_custom_icons_full",
            format!("「我的图标」最多保存 {CUSTOM_ICONS_MAX} 个，请先删除一些"),
        ));
    }

    let record = CustomIconRecord {
        id: format!("icon_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]),
        name,
        data,
        created_at: Some(now_ms()),
    };
    icons.insert(0, record.clone());
    save_custom_icons_at(path, &icons)?;
    Ok(json!({ "icon": record, "updated": false, "existed": false }))
}

/// 删除图标库条目（宿主入口）；不存在也返回 `{ ok: false }`，不报错崩溃。
pub fn custom_icons_delete(payload: Value) -> Result<Value, String> {
    let id = field_str(&payload, "id").unwrap_or_default();
    if id.is_empty() {
        return Ok(json!({ "ok": false }));
    }
    let removed = custom_icons_delete_at(&custom_icons_file_path(), &id)?;
    Ok(json!({ "ok": removed }))
}

fn custom_icons_delete_at(path: &Path, id: &str) -> Result<bool, String> {
    let _lock = STORE_LOCK.lock().map_err(|e| format!("台账锁中毒：{e}"))?;
    let mut icons = load_custom_icons_at(path);
    let before = icons.len();
    icons.retain(|icon| icon.id != id);
    let removed = icons.len() < before;
    if removed {
        save_custom_icons_at(path, &icons)?;
    }
    Ok(removed)
}

fn field_str(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

// ---------------------------------------------------------------------------
// 单元测试（全部使用 tempfile 隔离台账，不发真实网络请求）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    #[test]
    fn upsert_creates_record_with_generated_id_and_normalized_models() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        let incoming = json!({
            "name": "测试供应商",
            "baseUrl": "https://api.example.com/v1/",
            "apiKey": "sk-secret",
            "apiFormat": "openai-chat",
            "models": ["gpt-4o", " gpt-4o ", "", "gpt-4o-mini"],
            "notes": " 备注 "
        });
        let saved = upsert_record(&path, &incoming).unwrap();
        assert!(saved.id.starts_with("prov_"), "新 id 应以 prov_ 开头：{}", saved.id);
        assert_eq!(saved.name, "测试供应商");
        assert_eq!(saved.base_url, "https://api.example.com/v1");
        assert_eq!(saved.api_key, "sk-secret");
        assert_eq!(saved.models, vec!["gpt-4o", "gpt-4o-mini"]);
        assert_eq!(saved.notes.as_deref(), Some("备注"));
        assert!(saved.created_at.is_some() && saved.updated_at.is_some());
        assert!(saved.enabled);

        // 落盘后可重新读出，且 list 形态含明文 apiKey（§D 依赖）。
        let reloaded = load_records_at(&path);
        assert_eq!(reloaded.len(), 1);
        assert_eq!(reloaded[0].api_key, "sk-secret");
        let value = serde_json::to_value(&reloaded[0]).unwrap();
        assert_eq!(value["apiKey"].as_str(), Some("sk-secret"));
        assert_eq!(value["baseUrl"].as_str(), Some("https://api.example.com/v1"));
        assert_eq!(value["apiFormat"].as_str(), Some("openai-chat"));
    }

    #[test]
    fn upsert_inherits_masked_or_blank_secrets_in_extension_domains() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        let cert_pem = "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----";
        let key_pem = "-----BEGIN PRIVATE KEY-----\nPEM-SECRET\n-----END PRIVATE KEY-----";
        upsert_record(
            &path,
            &json!({
                "id": "p1", "name": "n", "baseUrl": "https://api.example.com/v1", "apiKey": "sk-main",
                "quota": { "balanceProbe": { "url": "https://api.example.com/balance", "token": "tok-secret" }, "budget": 10.0 },
                "transport": { "proxy": "http://127.0.0.1:7890", "clientCert": cert_pem, "clientKey": key_pem },
                "keys": [
                    { "apiKey": "sk-k1", "id": "k1", "name": "主 Key", "weight": 5 },
                    { "apiKey": "sk-k2", "name": "次 Key" }
                ]
            }),
        )
        .unwrap();

        // 模拟前端「列表只拿到脱敏值 → 编辑其它字段 → 整域提交」：secret 留空 / 带掩码。
        let saved = upsert_record(
            &path,
            &json!({
                "id": "p1",
                "quota": { "balanceProbe": { "url": "https://api.example.com/balance2", "token": "" }, "budget": 20.0 },
                "transport": { "proxy": "http://127.0.0.1:7890", "clientCert": cert_pem, "clientKey": "sk-••••CRET" },
                "keys": [
                    { "apiKey": "", "id": "k1", "name": "主 Key 改名", "weight": 7 },
                    { "apiKey": "sk-new", "id": "k3", "name": "新增 Key" }
                ]
            }),
        )
        .unwrap();
        assert_eq!(saved.quota.as_ref().unwrap().balance_probe.as_ref().unwrap().token.as_deref(), Some("tok-secret"));
        assert_eq!(saved.quota.as_ref().unwrap().budget, Some(20.0));
        assert_eq!(saved.transport.as_ref().unwrap().client_cert.as_deref(), Some(cert_pem));
        assert_eq!(saved.transport.as_ref().unwrap().client_key.as_deref(), Some(key_pem));
        assert_eq!(saved.keys.len(), 2);
        assert_eq!(saved.keys[0].api_key, "sk-k1");
        assert_eq!(saved.keys[0].weight, 7);
        assert_eq!(saved.keys[0].name.as_deref(), Some("主 Key 改名"));
        assert_eq!(saved.keys[1].api_key, "sk-new");
        assert_eq!(saved.keys[1].id.as_deref(), Some("k3"));

        // 彻底清除：域内不再带 balanceProbe → 整个域替换，旧 token 随之清除（不是继承）。
        let cleared = upsert_record(&path, &json!({ "id": "p1", "quota": { "budget": 5.0 } })).unwrap();
        assert!(cleared.quota.as_ref().unwrap().balance_probe.is_none());
        // 找不到旧 Key 的掩码条目仍被拒绝。
        let err = upsert_record(
            &path,
            &json!({ "id": "p1", "keys": [{ "apiKey": "sk-••••zzzz", "id": "ghost" }] }),
        )
        .unwrap_err();
        assert!(err.contains("provider_key_masked"), "{err}");
        // 无 id 的脱敏条目归属不明：直接拒绝，不按位置静默继承。
        let err = upsert_record(
            &path,
            &json!({ "id": "p1", "keys": [{ "apiKey": "sk-••••k2", "name": "无 id 脱敏" }] }),
        )
        .unwrap_err();
        assert!(err.contains("provider_key_masked"), "{err}");
    }

    #[test]
    fn list_and_save_attach_resolved_preview() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        let record = upsert_record(
            &path,
            &json!({
                "id": "p1", "name": "n", "baseUrl": "https://api.example.com/v1",
                "limits": { "maxConcurrency": 2 }, "meta": { "website": "https://example.com" }
            }),
        )
        .unwrap();
        let global = GlobalDefaults::default();
        let value = attach_resolved(masked_record_value(&record), &record, &global);
        assert_eq!(value["resolved"]["limits"]["maxConcurrency"], 2);
        assert_eq!(value["resolved"]["limits"]["maxRpm"], 0);
        assert_eq!(value["resolved"]["limits"]["queueWaitMs"], 30_000);
        assert_eq!(value["resolved"]["limits"]["overridden"], json!(["maxConcurrency"]));
        assert_eq!(value["resolved"]["catalog"]["models"], json!([]));
        // 旧全局配置读取：gateway_unified.json 的 snake_case 字段覆盖内置默认。
        let global2 = GlobalDefaults::from_unified_config(&json!({ "source_max_concurrency": 16, "queue_max_wait_ms": 5000 }));
        let value2 = attach_resolved(masked_record_value(&record), &record, &global2);
        assert_eq!(value2["resolved"]["limits"]["maxConcurrency"], 2, "供应商覆盖优先于全局");
        assert_eq!(value2["resolved"]["limits"]["queueWaitMs"], 5000, "未覆盖字段跟随全局");
        // 脱敏后的 secret 不进 resolved。
        assert!(value["resolved"].get("quota").is_none());
    }

    #[test]
    fn upsert_preserves_created_at_and_api_key_when_blank() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        let first = json!({"id": "p1", "name": "旧名", "baseUrl": "https://api.example.com/v1", "apiKey": "sk-old"});
        let saved1 = upsert_record(&path, &first).unwrap();
        let created = saved1.created_at.unwrap();

        // 模拟编辑保存：不传 apiKey（留空表示不修改），只改名称。
        let second = json!({"id": "p1", "name": "新名", "baseUrl": "https://api.example.com/v1", "apiKey": ""});
        let saved2 = upsert_record(&path, &second).unwrap();
        assert_eq!(saved2.api_key, "sk-old", "空 apiKey 应保留旧密钥");
        assert_eq!(saved2.created_at, Some(created), "createdAt 不应被覆盖");
        assert!(saved2.updated_at.unwrap() >= created);
        assert_eq!(saved2.name, "新名");
    }

    #[test]
    fn upsert_replaces_api_key_when_provided() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        upsert_record(&path, &json!({"id": "p1", "name": "n", "baseUrl": "https://api.example.com/v1", "apiKey": "sk-old"})).unwrap();
        let saved = upsert_record(&path, &json!({"id": "p1", "name": "n", "baseUrl": "https://api.example.com/v1", "apiKey": "sk-new"})).unwrap();
        assert_eq!(saved.api_key, "sk-new");
    }

    #[test]
    fn upsert_rename_records_was_and_moves_record() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        upsert_record(
            &path,
            &json!({"id": "old-prov", "name": "旧名", "baseUrl": "https://api.example.com/v1", "apiKey": "sk-1"}),
        )
        .unwrap();
        let saved = upsert_record(
            &path,
            &json!({
                "id": "new-prov",
                "previousId": "old-prov",
                "name": "新名",
                "baseUrl": "https://api.example.com/v1",
                "apiKey": "sk-1",
                "was": ["older-prov", "old-prov", "new-prov"]
            }),
        )
        .unwrap();
        assert_eq!(saved.id, "new-prov");
        assert_eq!(saved.was, vec!["older-prov".to_string(), "old-prov".to_string()]);
        assert_eq!(saved.api_key, "sk-1", "改名应沿用旧记录密钥");
        let records = load_records_at(&path);
        assert_eq!(records.len(), 1, "旧 id 记录应被替换而不是并存");
        assert_eq!(records[0].id, "new-prov");
    }

    #[test]
    fn upsert_supports_partial_toggle_without_name_and_url() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        upsert_record(&path, &json!({"id": "p1", "name": "n", "baseUrl": "https://api.example.com/v1", "enabled": true})).unwrap();
        // Toggle 只回传 {id, enabled}
        let saved = upsert_record(&path, &json!({"id": "p1", "enabled": false})).unwrap();
        assert!(!saved.enabled);
        assert_eq!(saved.name, "n", "部分更新不应清空 name");
        assert_eq!(saved.base_url, "https://api.example.com/v1");
    }

    #[test]
    fn upsert_rejects_empty_name_and_base_url() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        assert!(upsert_record(&path, &json!({"name": "", "baseUrl": "https://api.example.com/v1"})).is_err());
        assert!(upsert_record(&path, &json!({"name": "n", "baseUrl": "   "})).is_err());
        // 新记录缺 name/baseUrl 时不应落盘
        assert!(load_records_at(&path).is_empty());
    }

    #[test]
    fn upsert_rejects_bad_urls() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        assert!(upsert_record(&path, &json!({"name": "n", "baseUrl": "ftp://x/v1"})).is_err());
        assert!(upsert_record(&path, &json!({"name": "n", "baseUrl": "https://user:pass@api.x.com/v1"})).is_err());
        // 非本机 http 被拒；本机回环 http 允许
        assert!(upsert_record(&path, &json!({"name": "n", "baseUrl": "http://192.168.1.10:11434/v1"})).is_err());
        assert!(upsert_record(&path, &json!({"name": "local", "baseUrl": "http://127.0.0.1:11434/v1"})).is_ok());
        assert!(upsert_record(&path, &json!({"name": "local2", "baseUrl": "http://localhost:1234/v1"})).is_ok());
    }

    #[test]
    fn delete_existing_and_missing_never_errors() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        upsert_record(&path, &json!({"id": "p1", "name": "n", "baseUrl": "https://api.example.com/v1"})).unwrap();
        assert!(delete_record_at(&path, "p1").unwrap());
        assert!(!delete_record_at(&path, "p1").unwrap(), "重复删除应返回 false 而非报错");
        assert!(load_records_at(&path).is_empty());
    }

    #[test]
    fn normalize_models_dedup_and_split_text() {
        assert_eq!(
            normalize_models_value(&json!("a, b，c\n d;e；a")),
            vec!["a", "b", "c", "d", "e"]
        );
        assert_eq!(normalize_models_value(&json!(["x", " x ", "", "y"])), vec!["x", "y"]);
        assert!(normalize_models_value(&json!(123)).is_empty());
    }

    #[test]
    fn normalize_api_format_maps_aliases() {
        assert_eq!(normalize_api_format("ANTHROPIC"), "anthropic");
        assert_eq!(normalize_api_format("claude"), "anthropic");
        assert_eq!(normalize_api_format("responses"), "openai-responses");
        assert_eq!(normalize_api_format("openai-chat"), "openai-chat");
        assert_eq!(normalize_api_format("gemini"), "gemini");
        assert_eq!(normalize_api_format("google"), "gemini");
        assert_eq!(normalize_api_format("weird"), "openai-chat");
    }

    #[test]
    fn slot_key_for_format_maps_non_chat_protocols() {
        assert_eq!(slot_key_for_format("openai-responses"), Some("responses"));
        assert_eq!(slot_key_for_format("anthropic"), Some("anthropic"));
        assert_eq!(slot_key_for_format("gemini"), Some("gemini"));
        assert_eq!(slot_key_for_format("openai-chat"), None);
    }

    #[test]
    fn presets_are_available_from_list_shape() {
        let value = serde_json::to_value(presets::all()).unwrap();
        let arr = value.as_array().unwrap();
        assert!(arr.len() >= 20);
        assert_eq!(arr[0]["id"].as_str().unwrap(), "anthropic");
        assert!(arr[0]["baseUrl"].as_str().unwrap().starts_with("https://"));
    }

    #[test]
    fn merge_test_result_records_ok_then_failed() {
        let mut record = ProviderRecord::default();
        assert_eq!(record.last_tested_at, None);
        assert_eq!(record.last_test_status, None);

        merge_test_result(&mut record, true, "2026-12-20T00:00:00Z".to_string());
        assert_eq!(record.last_tested_at.as_deref(), Some("2026-12-20T00:00:00Z"));
        assert_eq!(record.last_test_status.as_deref(), Some("ok"));

        // 失败也必须落时间戳与 failed 状态（覆盖最近一次结果）。
        merge_test_result(&mut record, false, "2026-12-20T00:01:00Z".to_string());
        assert_eq!(record.last_tested_at.as_deref(), Some("2026-12-20T00:01:00Z"));
        assert_eq!(record.last_test_status.as_deref(), Some("failed"));
    }

    #[test]
    fn test_result_persists_to_existing_record_and_skips_missing() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        upsert_record(
            &path,
            &json!({"id": "p1", "name": "n", "baseUrl": "https://api.example.com/v1"}),
        )
        .unwrap();

        record_test_result_at(&path, "p1", true, "2026-12-20T00:00:00Z".to_string());
        let records = load_records_at(&path);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].last_tested_at.as_deref(), Some("2026-12-20T00:00:00Z"));
        assert_eq!(records[0].last_test_status.as_deref(), Some("ok"));

        // 不存在的 id 不创建记录、不报错（草稿态测试不落盘）。
        record_test_result_at(&path, "missing", false, "2026-12-20T00:01:00Z".to_string());
        assert_eq!(load_records_at(&path).len(), 1);

        // list 序列化带出 camelCase 字段，供前端直接消费。
        let value = serde_json::to_value(&load_records_at(&path)[0]).unwrap();
        assert_eq!(value["lastTestedAt"].as_str(), Some("2026-12-20T00:00:00Z"));
        assert_eq!(value["lastTestStatus"].as_str(), Some("ok"));
    }

    #[test]
    fn dedicated_port_validation_and_conflict() {
        assert!(validate_dedicated_port(None).is_ok());
        assert!(validate_dedicated_port(Some(1024)).is_ok());
        assert!(validate_dedicated_port(Some(65535)).is_ok());
        assert!(validate_dedicated_port(Some(1023)).is_err());
        assert!(validate_dedicated_port(Some(0)).is_err());

        let records = vec![json!({ "id": "a", "name": "甲", "dedicatedPort": 5800 })];

        // 与其它 provider 冲突。
        assert!(dedicated_port_conflict(5800, Some("b"), &records, &[]).is_some());
        // 排除自身（编辑同一记录不判冲突）。
        assert!(dedicated_port_conflict(5800, Some("a"), &records, &[]).is_none());
        // 与外部主网关端口冲突。
        assert!(dedicated_port_conflict(57892, Some("b"), &records, &[57892]).is_some());
        // 空闲端口无冲突。
        assert!(dedicated_port_conflict(5801, Some("b"), &records, &[57892]).is_none());

        // 稳定错误码：前端 mapDedicatedPortSaveError 依赖 provider_port_* 前缀
        // （Tauri 字符串原样透传；server 经 map_provider_coded_error 写 HTTP 信封 code）。
        let invalid = validate_dedicated_port(Some(1023)).unwrap_err();
        let (code, _) = split_coded_error(&invalid).expect("端口非法错误应带 [provider_port_invalid] 前缀");
        assert_eq!(code, "provider_port_invalid");
        let conflict = dedicated_port_conflict(5800, Some("b"), &records, &[]).unwrap();
        let (code, _) = split_coded_error(&conflict).expect("端口冲突错误应带 [provider_port_conflict] 前缀");
        assert_eq!(code, "provider_port_conflict");
    }

    #[test]
    fn dedicated_port_parse_and_upsert_roundtrip() {
        assert_eq!(parse_dedicated_port(Some(&json!(null))).unwrap(), None);
        assert_eq!(parse_dedicated_port(Some(&json!(5801))).unwrap(), Some(5801));
        assert!(parse_dedicated_port(Some(&json!(80))).is_err());
        assert!(parse_dedicated_port(Some(&json!("5801"))).is_err());

        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        upsert_record(
            &path,
            &json!({"id":"p1","name":"n","baseUrl":"https://api.example.com/v1","dedicatedPort":5801}),
        )
        .unwrap();
        let saved = load_records_at(&path);
        assert_eq!(saved[0].dedicated_port, Some(5801));
        let value = serde_json::to_value(&saved[0]).unwrap();
        assert_eq!(value["dedicatedPort"], 5801);

        // 第二个 provider 占用同端口 → 保存被拒。
        let err = upsert_record(
            &path,
            &json!({"id":"p2","name":"n2","baseUrl":"https://api.example.com/v1","dedicatedPort":5801}),
        );
        assert!(err.is_err());

        // 显式 null 关闭。
        let updated = upsert_record(
            &path,
            &json!({"id":"p1","dedicatedPort":null}),
        )
        .unwrap();
        assert_eq!(updated.dedicated_port, None);
    }

    // ---- §13.2 平台订阅账号只读投影 ---------------------------------------

    #[test]
    fn platform_projection_has_readonly_contract() {
        let spec = gateway_namespace::parse("wb-cn").expect("wb-cn 命名空间在册");
        let value = platform_projection_json(spec, 3, true, "http://127.0.0.1:57892/v1");
        assert_eq!(value["id"], "wb-cn");
        assert_eq!(value["kind"], "platform");
        assert_eq!(value["readOnly"], true);
        assert_eq!(value["source"], "platform-projection");
        assert_eq!(value["platform"], "workbuddy");
        assert_eq!(value["platformKey"], "workbuddy");
        assert_eq!(value["region"], "cn");
        assert_eq!(value["enabled"], true);
        assert_eq!(value["accountCount"], 3);
        assert_eq!(value["usableAccountCount"], 3);
        assert_eq!(value["baseUrl"], "http://127.0.0.1:57892/v1");
        // models 由宿主层富化，core 投影先给空数组（契约字段必须存在）。
        assert!(value["models"].is_array());
    }

    #[test]
    fn split_coded_error_parses_prefix() {
        let (code, message) =
            split_coded_error("[provider_readonly] 平台为只读投影").expect("应拆出码");
        assert_eq!(code, "provider_readonly");
        assert_eq!(message, "平台为只读投影");

        assert!(split_coded_error("普通中文错误").is_none());
        assert!(split_coded_error("[bad code!] 非法码形").is_none());
        assert!(split_coded_error("").is_none());
    }

    #[test]
    fn save_and_delete_reject_platform_id_with_readonly_code() {
        // save：platform id 在写盘前被拒，错误带稳定码。
        let save_err = save(json!({
            "provider": { "id": "wb-cn", "name": "篡改", "baseUrl": "https://x" }
        }))
        .expect_err("platform 投影禁止编辑");
        let (code, _) = split_coded_error(&save_err).expect("save 错误应带码前缀");
        assert_eq!(code, CODE_PROVIDER_READONLY);

        // delete：同样拒绝。
        let delete_err = delete(json!({ "id": "trae-global" }))
            .expect_err("platform 投影禁止删除");
        let (code, _) = split_coded_error(&delete_err).expect("delete 错误应带码前缀");
        assert_eq!(code, CODE_PROVIDER_READONLY);

        // test / models 也不允许对 platform 走供应商探测。
        assert!(test(json!({ "id": "doubao" })).is_err());
        assert!(models(json!({ "id": "qoder-cn" })).is_err());
    }

    #[test]
    fn list_includes_platform_providers() {
        let value = list(json!({})).expect("list 不应失败");
        let platforms = value["platformProviders"]
            .as_array()
            .expect("list 必须返回 platformProviders 数组");
        let expected = gateway_namespace::all_specs().len();
        assert_eq!(platforms.len(), expected, "七个命名空间都应投影");
        for item in platforms {
            assert_eq!(item["kind"], "platform");
            assert_eq!(item["readOnly"], true);
            assert!(item["id"].as_str().is_some_and(|id| gateway_namespace::parse(id).is_some()));
            assert!(item["accountCount"].is_u64());
            assert!(item["models"].is_array());
        }
        // 既有字段不被破坏。
        assert!(value["providers"].is_array());
        assert!(value["presets"].is_array());
    }

    // ---- O5 modelsUrl 显式覆写 -------------------------------------------

    #[test]
    fn models_url_upsert_roundtrip_invalid_rejected_and_clear() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        let saved = upsert_record(
            &path,
            &json!({"id":"p1","name":"n","baseUrl":"https://api.x.com/v1","modelsUrl":"https://custom.example.com/models"}),
        )
        .unwrap();
        assert_eq!(saved.models_url.as_deref(), Some("https://custom.example.com/models"));
        let value = serde_json::to_value(&saved).unwrap();
        assert_eq!(value["modelsUrl"].as_str(), Some("https://custom.example.com/models"));

        // 非法 scheme / 内嵌凭据被拒。
        assert!(upsert_record(
            &path,
            &json!({"id":"p1","name":"n","baseUrl":"https://api.x.com/v1","modelsUrl":"ftp://x"})
        )
        .is_err());
        assert!(upsert_record(
            &path,
            &json!({"id":"p1","name":"n","baseUrl":"https://api.x.com/v1","modelsUrl":"https://u:p@x.com/m"})
        )
        .is_err());

        // 显式 null 清除（部分更新只带 id + modelsUrl）。
        let cleared = upsert_record(&path, &json!({"id":"p1","modelsUrl":null})).unwrap();
        assert_eq!(cleared.models_url, None);
    }

    // ---- O6 logoDataUrl 校验与落盘 ---------------------------------------

    const PNG_1X1: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

    #[test]
    fn logo_data_url_validation_accepts_png_rejects_others() {
        let valid = format!("data:image/png;base64,{PNG_1X1}");
        assert_eq!(validate_logo_data_url(&valid).unwrap().as_deref(), Some(valid.as_str()));
        // 空串清除。
        assert_eq!(validate_logo_data_url("").unwrap(), None);
        assert_eq!(validate_logo_data_url("   ").unwrap(), None);
        // SVG / 非 data URI / 非法 base64 / 错误 magic 均拒绝。
        assert!(validate_logo_data_url("data:image/svg+xml;base64,PHN2Zz4=").is_err());
        assert!(validate_logo_data_url("data:image/png;base64,!!!not-base64").is_err());
        assert!(validate_logo_data_url("https://example.com/a.png").is_err());
        assert!(validate_logo_data_url("data:image/png;base64,AAAA").is_err());

        // 伪造 IHDR 宽 300（超 256 上限）：magic + IHDR 类型 + 宽高字段。
        let mut fake = Vec::new();
        fake.extend_from_slice(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]);
        fake.extend_from_slice(&13u32.to_be_bytes());
        fake.extend_from_slice(b"IHDR");
        fake.extend_from_slice(&300u32.to_be_bytes());
        fake.extend_from_slice(&1u32.to_be_bytes());
        let encoded = base64::engine::general_purpose::STANDARD.encode(&fake);
        assert!(validate_logo_data_url(&format!("data:image/png;base64,{encoded}")).is_err());
    }

    #[test]
    fn logo_data_url_upsert_roundtrip_and_clear() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        let valid = format!("data:image/png;base64,{PNG_1X1}");
        let saved = upsert_record(
            &path,
            &json!({"id":"p1","name":"n","baseUrl":"https://api.x.com/v1","logoDataUrl":valid}),
        )
        .unwrap();
        assert_eq!(saved.logo_data_url.as_deref(), Some(valid.as_str()));
        let value = serde_json::to_value(&saved).unwrap();
        assert_eq!(value["logoDataUrl"].as_str(), Some(valid.as_str()));

        // 非法 logo 保存被拒（不覆盖旧值）。
        assert!(upsert_record(
            &path,
            &json!({"id":"p1","logoDataUrl":"data:image/svg+xml;base64,PHN2Zz4="})
        )
        .is_err());
        // 显式 null 清除。
        let cleared = upsert_record(&path, &json!({"id":"p1","logoDataUrl":null})).unwrap();
        assert_eq!(cleared.logo_data_url, None);
    }

    // ---- O1 speedtest / O2 stream_check 宿主入口 -------------------------

    #[test]
    fn speedtest_host_entry_reports_invalid_urls_without_network() {
        let value = speedtest(json!({"urls": ["not-a-url", ""]})).unwrap();
        assert_eq!(value["ok"], true);
        let results = value["results"].as_array().expect("results 数组");
        assert_eq!(results.len(), 2);
        assert!(results[0]["error"].as_str().unwrap_or("").contains("URL"));
        assert_eq!(results[1]["error"].as_str(), Some("URL 不能为空"));
    }

    #[test]
    fn stream_check_without_target_returns_failed_structured() {
        let value = stream_check(json!({})).unwrap();
        assert_eq!(value["success"], false);
        assert_eq!(value["errorKind"], "invalid");
        assert!(value["message"].as_str().unwrap_or("").contains("Base URL"));
        // platform 只读投影禁止探活。
        assert!(stream_check(json!({"id": "wb-cn"})).is_err());
    }

    // ---- O5 自定义 UA / 请求头 / 非聊天过滤开关 ---------------------------

    #[test]
    fn custom_ua_headers_and_non_chat_flag_upsert_roundtrip() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        let saved = upsert_record(
            &path,
            &json!({
                "id": "p1",
                "name": "n",
                "baseUrl": "https://api.x.com/v1",
                "userAgent": "MyAgent/1.0",
                "requestHeaders": {"X-Token": "abc", "X-Trace": "t"},
                "includeNonChatModels": true,
            }),
        )
        .unwrap();
        assert_eq!(saved.user_agent.as_deref(), Some("MyAgent/1.0"));
        assert_eq!(
            saved.request_headers.as_ref().and_then(|h| h.get("X-Token").map(String::as_str)),
            Some("abc")
        );
        assert_eq!(saved.include_non_chat_models, Some(true));
        let value = serde_json::to_value(&saved).unwrap();
        assert_eq!(value["userAgent"], "MyAgent/1.0");
        assert_eq!(value["requestHeaders"]["X-Trace"], "t");
        assert_eq!(value["includeNonChatModels"], true);

        // 非法 UA（CRLF 注入）被拒。
        assert!(upsert_record(&path, &json!({"id": "p1", "userAgent": "bad\r\nUA"})).is_err());

        // 超 64 条头被拒。
        let mut many = serde_json::Map::new();
        for i in 0..65 {
            many.insert(format!("X-{i}"), json!("v"));
        }
        assert!(upsert_record(&path, &json!({"id": "p1", "requestHeaders": many})).is_err());

        // 头名超长 / 值超长被拒。
        let mut bad_name = serde_json::Map::new();
        bad_name.insert(format!("X-{}", "n".repeat(257)), json!("v"));
        assert!(upsert_record(&path, &json!({"id": "p1", "requestHeaders": bad_name})).is_err());
        let big_value = "v".repeat(16 * 1024 + 1);
        assert!(upsert_record(
            &path,
            &json!({"id": "p1", "requestHeaders": {"X-Big": big_value}})
        )
        .is_err());
        // 非对象被拒。
        assert!(upsert_record(&path, &json!({"id": "p1", "requestHeaders": ["a"]})).is_err());

        // 空对象 / null 清除；includeNonChatModels=false 显式落盘。
        let cleared = upsert_record(
            &path,
            &json!({"id": "p1", "userAgent": null, "requestHeaders": {}, "includeNonChatModels": false}),
        )
        .unwrap();
        assert_eq!(cleared.user_agent, None);
        assert_eq!(cleared.request_headers, None);
        assert_eq!(cleared.include_non_chat_models, Some(false));
    }

    #[test]
    fn test_rejects_invalid_payload_ua_before_network() {
        let err = test(json!({"userAgent": "bad\r\nUA"})).unwrap_err();
        let (code, _) = split_coded_error(&err).expect("应带稳定码前缀");
        assert_eq!(code, "provider_user_agent_invalid");
    }

    // ---- O6 custom_icons 图标库 ------------------------------------------

    /// 构造仅含 PNG magic + IHDR（宽高合法）的 data URI；本仓校验不解码像素，足够测试。
    fn fake_png_data_uri(width: u32, height: u32) -> String {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]);
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
        format!("data:image/png;base64,{encoded}")
    }

    #[test]
    fn custom_icons_upsert_dedupe_update_delete_roundtrip() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("custom_icons.json");
        let valid = format!("data:image/png;base64,{PNG_1X1}");

        // 新增。
        let first = custom_icons_upsert_at(&path, &json!({"name": "甲图标", "data": valid})).unwrap();
        assert_eq!(first["existed"], false);
        assert_eq!(first["icon"]["name"], "甲图标");
        let id = first["icon"]["id"].as_str().unwrap().to_string();
        assert!(id.starts_with("icon_"));
        assert_eq!(load_custom_icons_at(&path).len(), 1);

        // 同 data 去重：不同名称也不重复存、不改原名。
        let dup = custom_icons_upsert_at(&path, &json!({"name": "另一个名字", "data": valid})).unwrap();
        assert_eq!(dup["existed"], true);
        assert_eq!(dup["icon"]["id"], id);
        assert_eq!(dup["icon"]["name"], "甲图标");
        assert_eq!(load_custom_icons_at(&path).len(), 1);

        // 第二条不同 data：新增到最前。
        let second_data = fake_png_data_uri(2, 1);
        let second = custom_icons_upsert_at(&path, &json!({"name": "乙", "data": second_data})).unwrap();
        assert_eq!(second["existed"], false);
        assert_eq!(load_custom_icons_at(&path).len(), 2);
        assert_eq!(load_custom_icons_at(&path)[0].name, "乙");

        // 按 id 更新名称。
        let updated =
            custom_icons_upsert_at(&path, &json!({"id": id, "name": "甲改名", "data": valid})).unwrap();
        assert_eq!(updated["updated"], true);
        assert_eq!(updated["icon"]["name"], "甲改名");
        assert_eq!(load_custom_icons_at(&path).len(), 2);

        // 非法 data / 空白名称被拒，且不落盘。
        assert!(custom_icons_upsert_at(
            &path,
            &json!({"name": "坏", "data": "data:image/svg+xml;base64,PHN2Zz4="})
        )
        .is_err());
        assert!(custom_icons_upsert_at(&path, &json!({"name": "  ", "data": valid})).is_err());
        assert_eq!(load_custom_icons_at(&path).len(), 2);

        // 删除：存在 → true；重复删除 → false。
        assert!(custom_icons_delete_at(&path, &id).unwrap());
        assert!(!custom_icons_delete_at(&path, &id).unwrap());
        assert_eq!(load_custom_icons_at(&path).len(), 1);

        // 宿主入口：空 id 删除不报错。
        assert_eq!(custom_icons_delete(json!({})).unwrap()["ok"], false);
    }

    #[test]
    fn custom_icons_rejects_over_capacity() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("custom_icons.json");
        for i in 0..CUSTOM_ICONS_MAX {
            let data = fake_png_data_uri(1 + (i % 255) as u32, 1);
            custom_icons_upsert_at(&path, &json!({"name": format!("图标{i}"), "data": data})).unwrap();
        }
        assert_eq!(load_custom_icons_at(&path).len(), CUSTOM_ICONS_MAX);
        // width=200 不在 1..=64 循环区间内，保证 data 唯一、不被去重分支提前返回。
        let extra = fake_png_data_uri(200, 1);
        let err =
            custom_icons_upsert_at(&path, &json!({"name": "溢出", "data": extra})).unwrap_err();
        let (code, _) = split_coded_error(&err).expect("应带稳定码前缀");
        assert_eq!(code, "provider_custom_icons_full");
    }

    // ---- D4 多协议槽位 / 代理 / 模型过滤 ----------------------------------

    #[test]
    fn slots_upsert_roundtrip_validates_keys_and_urls() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        let saved = upsert_record(
            &path,
            &json!({
                "id": "p1", "name": "n", "baseUrl": "https://api.x.com/v1",
                "slots": {
                    "anthropic": {"baseUrl": "https://api.anthropic.com", "apiKey": "sk-ant-x"},
                    "gemini": {"baseUrl": "https://generativelanguage.googleapis.com/v1beta", "modelsUrl": "https://generativelanguage.googleapis.com/v1beta/models"},
                }
            }),
        )
        .unwrap();
        let slots = saved.slots.as_ref().unwrap();
        assert_eq!(slots["anthropic"].base_url.as_deref(), Some("https://api.anthropic.com"));
        assert_eq!(slots["anthropic"].api_key.as_deref(), Some("sk-ant-x"));
        assert!(slots.contains_key("gemini"));
        let value = serde_json::to_value(&saved).unwrap();
        assert_eq!(value["slots"]["anthropic"]["baseUrl"], "https://api.anthropic.com");

        // 未知槽位键被拒。
        assert!(upsert_record(
            &path,
            &json!({"id": "p1", "slots": {"chat": {"baseUrl": "https://x.com"}}})
        )
        .is_err());
        // 槽位 URL 非法被拒。
        assert!(upsert_record(
            &path,
            &json!({"id": "p1", "slots": {"anthropic": {"baseUrl": "ftp://x.com"}}})
        )
        .is_err());
        // null 清除。
        let cleared = upsert_record(&path, &json!({"id": "p1", "slots": null})).unwrap();
        assert_eq!(cleared.slots, None);
    }

    #[test]
    fn proxy_url_upsert_validation_and_clear() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        let saved = upsert_record(
            &path,
            &json!({"id": "p1", "name": "n", "baseUrl": "https://api.x.com/v1", "proxyUrl": "socks5://127.0.0.1:1080"}),
        )
        .unwrap();
        assert_eq!(saved.proxy_url.as_deref(), Some("socks5://127.0.0.1:1080"));
        // socks5h（由代理解析远端域名）与 socks5 同样合法。
        let remote_dns = upsert_record(
            &path,
            &json!({"id": "p1", "proxyUrl": "  socks5h://Proxy.User:PaSs@127.0.0.1:1080  "}),
        )
        .unwrap();
        assert_eq!(
            remote_dns.proxy_url.as_deref(),
            Some("socks5h://Proxy.User:PaSs@127.0.0.1:1080"),
            "socks5h 合法且 userinfo 大小写原样保留"
        );
        // 非法协议被拒。
        assert!(upsert_record(&path, &json!({"id": "p1", "proxyUrl": "ftp://x"})).is_err());
        // 空串清除。
        let cleared = upsert_record(&path, &json!({"id": "p1", "proxyUrl": ""})).unwrap();
        assert_eq!(cleared.proxy_url, None);
    }

    #[test]
    fn model_proxies_parse_markers_and_resolve_precedence() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        let saved = upsert_record(
            &path,
            &json!({
                "id": "p1", "name": "n", "baseUrl": "https://api.x.com/v1",
                "proxyUrl": "http://global:7890",
                "modelProxies": {
                    "gpt-4o": "direct",
                    "deepseek-*": "http://ds:8080",
                    "global-model": "global",
                }
            }),
        )
        .unwrap();
        let proxies = saved.model_proxies.as_ref().unwrap();
        assert_eq!(proxies["gpt-4o"], "direct");
        assert_eq!(proxies["deepseek-*"], "http://ds:8080");

        // 精确键 → Direct（覆盖供应商代理）。
        assert_eq!(
            resolve_model_proxy(Some("http://global:7890"), Some(proxies), "gpt-4o"),
            Some(ModelProxyChoice::Direct)
        );
        // 最长通配键 → 具体 URL。
        assert_eq!(
            resolve_model_proxy(Some("http://global:7890"), Some(proxies), "deepseek-chat"),
            Some(ModelProxyChoice::Url("http://ds:8080".to_string()))
        );
        // global 标记回退供应商代理。
        assert_eq!(
            resolve_model_proxy(Some("http://global:7890"), Some(proxies), "global-model"),
            Some(ModelProxyChoice::Url("http://global:7890".to_string()))
        );
        // 无条目 → 供应商代理。
        assert_eq!(
            resolve_model_proxy(Some("http://global:7890"), Some(proxies), "other-model"),
            Some(ModelProxyChoice::Url("http://global:7890".to_string()))
        );
        // 无任何代理 → None。
        assert_eq!(resolve_model_proxy(None, None, "m"), None);
        // global 但无供应商代理 → None。
        let only_global = BTreeMap::from([("m".to_string(), "global".to_string())]);
        assert_eq!(resolve_model_proxy(None, Some(&only_global), "m"), None);
        // 单模型代理 URL 的大小写敏感部分（userinfo/路径）不得被统一小写化。
        let mixed_case = BTreeMap::from([(
            "alias-model".to_string(),
            "socks5h://User:SecRet@10.0.0.2:1080".to_string(),
        )]);
        assert_eq!(
            resolve_model_proxy(None, Some(&mixed_case), "alias-model"),
            Some(ModelProxyChoice::Url("socks5h://User:SecRet@10.0.0.2:1080".to_string()))
        );
        // 空串条目（历史数据）按未指定处理 → 回落供应商代理，而不是静默直连。
        let blank = BTreeMap::from([("m".to_string(), "  ".to_string())]);
        assert_eq!(
            resolve_model_proxy(Some("http://global:7890"), Some(&blank), "m"),
            Some(ModelProxyChoice::Url("http://global:7890".to_string()))
        );
    }

    #[test]
    fn glob_match_supports_star_question_and_case_insensitive() {
        assert!(glob_match("deepseek-*", "DeepSeek-Chat"));
        // `?` 仅匹配单个字符：gpt-4o? 命中 gpt-4o1，不命中更长的 gpt-4o-mini。
        assert!(glob_match("gpt-4o?", "gpt-4o1"));
        assert!(!glob_match("gpt-4o?", "gpt-4o-mini"));
        assert!(glob_match("gpt-4o-*", "gpt-4o-mini"));
        assert!(!glob_match("gpt-4o", "gpt-4o-mini"));
        assert!(glob_match("*", "anything"));
        assert!(!glob_match("claude-*", "gpt-4o"));
    }

    #[test]
    fn apply_model_filters_include_exclude_mapping_dedupe() {
        let models = vec![
            "gpt-4o".to_string(),
            "gpt-4o-mini".to_string(),
            "deepseek-chat".to_string(),
            "img-gen".to_string(),
            "gpt-4o".to_string(),
        ];
        // 无配置原样返回（含重复，拉取层已去重，这里不额外处理）。
        assert_eq!(apply_model_filters(&models, None), models);

        let config = ModelFilterConfig {
            include: vec!["gpt-*".to_string(), "deepseek-*".to_string()],
            exclude: vec!["*-mini".to_string()],
            mappings: BTreeMap::from([("deepseek-chat".to_string(), "ds-chat".to_string())]),
        };
        let filtered = apply_model_filters(&models, Some(&config));
        assert_eq!(filtered, vec!["gpt-4o".to_string(), "ds-chat".to_string()]);

        // 仅映射：不做 include/exclude，映射后去重。
        let only_map = ModelFilterConfig {
            include: vec![],
            exclude: vec![],
            mappings: BTreeMap::from([("gpt-4o".to_string(), "alias".to_string())]),
        };
        assert_eq!(
            apply_model_filters(&models, Some(&only_map)),
            vec!["alias".to_string(), "gpt-4o-mini".to_string(), "deepseek-chat".to_string(), "img-gen".to_string()]
        );
    }

    #[test]
    fn model_filters_upsert_validation_and_clear() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        let saved = upsert_record(
            &path,
            &json!({
                "id": "p1", "name": "n", "baseUrl": "https://api.x.com/v1",
                "modelFilters": {
                    "include": ["gpt-*"],
                    "exclude": ["*-mini"],
                    "mappings": {"old-id": "new-id"}
                }
            }),
        )
        .unwrap();
        let filters = saved.model_filters.as_ref().unwrap();
        assert_eq!(filters.include, vec!["gpt-*"]);
        assert_eq!(filters.mappings["old-id"], "new-id");
        // 非数组 include 被拒。
        assert!(upsert_record(&path, &json!({"id": "p1", "modelFilters": {"include": "gpt-*"}})).is_err());
        // 空对象清除。
        let cleared = upsert_record(&path, &json!({"id": "p1", "modelFilters": {}})).unwrap();
        assert_eq!(cleared.model_filters, None);
    }

    #[test]
    fn list_and_save_mask_secrets_and_reject_masked_writeback() {
        let dir = tempdir().unwrap();
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();
        let raw = "sk-secret-123456";
        let pool_a = "key-aaaaaaaa-1111";
        let pool_b = "key-bbbbbbbb-2222";
        let slot_key = "sk-ant-secret-9999";
        let saved = save(json!({
            "id": "mask-prov",
            "name": "脱敏测试",
            "baseUrl": "https://api.example.com/v1",
            "apiKey": raw,
            "apiFormat": "openai-chat",
            "keys": [pool_a, pool_b],
            "slots": { "anthropic": { "apiKey": slot_key } },
            "routing": "Order"
        }))
        .expect("保存供应商");
        assert_eq!(saved["routing"].as_str(), Some("order"), "策略名归一为小写");
        assert_ne!(saved["apiKey"].as_str(), Some(raw), "save 返回不泄露明文主密钥");
        assert_eq!(saved["apiKey"].as_str(), Some(mask_secret(raw).as_str()));

        let listed = list(json!({})).expect("列表");
        let provider = &listed["providers"][0];
        assert_eq!(provider["apiKey"].as_str(), Some(mask_secret(raw).as_str()));
        assert_eq!(provider["keys"][0]["apiKey"].as_str(), Some(mask_secret(pool_a).as_str()));
        assert_eq!(provider["keys"][1]["apiKey"].as_str(), Some(mask_secret(pool_b).as_str()));
        assert_eq!(
            provider["slots"]["anthropic"]["apiKey"].as_str(),
            Some(mask_secret(slot_key).as_str())
        );
        let text = serde_json::to_string(&listed).unwrap();
        assert!(!text.contains(raw) && !text.contains(pool_a) && !text.contains(slot_key));

        // 显式内部明文通道仍可供独立端口 / Agent 绑定读取。
        let internal = list_with_secrets(json!({})).expect("内部列表");
        assert_eq!(internal["providers"][0]["apiKey"].as_str(), Some(raw));
        assert_eq!(internal["providers"][0]["keys"][0]["apiKey"].as_str(), Some(pool_a));
        assert_eq!(internal["providers"][0]["slots"]["anthropic"]["apiKey"].as_str(), Some(slot_key));

        // 编辑回填兼容：空 / 缺省 apiKey 保留旧值；掩码回传被明确拒绝。
        save(json!({
            "id": "mask-prov", "name": "改名", "baseUrl": "https://api.example.com/v1", "apiKey": ""
        }))
        .expect("空 apiKey 保留旧值");
        let err = save(json!({
            "id": "mask-prov", "name": "改名", "baseUrl": "https://api.example.com/v1",
            "apiKey": mask_secret(raw)
        }))
        .expect_err("掩码 apiKey 应拒绝");
        assert!(err.contains("provider_key_masked"));
        let err = save(json!({
            "id": "mask-prov", "name": "改名", "baseUrl": "https://api.example.com/v1",
            "keys": [mask_secret(pool_a)]
        }))
        .expect_err("掩码池 key 应拒绝");
        assert!(err.contains("provider_key_masked"));
        let internal_after = list_with_secrets(json!({})).expect("内部列表");
        assert_eq!(internal_after["providers"][0]["apiKey"].as_str(), Some(raw), "拒绝后原密钥未被破坏");

        // routing 非法字符拒绝、空串恢复默认。
        let err = save(json!({"id": "mask-prov", "routing": "order;drop"})).expect_err("非法策略名");
        assert!(err.contains("provider_routing_invalid"));
        let cleared = save(json!({"id": "mask-prov", "routing": ""})).expect("空串清除策略");
        assert!(cleared.get("routing").is_none());

        // 未注册的自定义策略名：保存时明确报错，不再静默回落默认策略。
        routing_registry::clear_custom_registry();
        let unregistered = save(json!({"id": "mask-prov", "routing": "fast-pool-a"}))
            .expect_err("未注册自定义策略名应拒绝");
        assert!(unregistered.contains("routing_strategy_unregistered"));

        // 注册后放行；内置别名 / 内置规范名放行；旧保留名（smart 等）按默认策略归一为 None。
        routing_registry::register_custom_strategy("fast-pool-a", "fast").unwrap();
        let custom = save(json!({"id": "mask-prov", "routing": "fast-pool-a"})).expect("已注册自定义策略名放行");
        assert_eq!(custom["routing"].as_str(), Some("fast-pool-a"));
        let alias = save(json!({"id": "mask-prov", "routing": "least-used"})).expect("内置别名放行");
        assert_eq!(alias["routing"].as_str(), Some("least-used"));
        let legacy = save(json!({"id": "mask-prov", "routing": "smart"})).expect("旧 smart 配置兼容");
        assert!(legacy.get("routing").is_none(), "保留名归一为默认策略");
        routing_registry::clear_custom_registry();
    }

    #[test]
    fn stream_probe_host_entry_without_target_returns_structured_failure() {
        let value = stream_probe(json!({})).unwrap();
        assert_eq!(value["ok"], false);
        assert!(value["message"].as_str().unwrap_or("").contains("Base URL"));
        // platform 只读投影禁止流检查。
        assert!(stream_probe(json!({"id": "wb-cn"})).is_err());
    }

    /// Q10 墓碑：删除先把全部密钥清空，记录在 TTL 内对外不可见、到期后物理删除。
    #[test]
    fn delete_writes_tombstone_with_blank_secrets_then_purges_after_ttl() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        let saved = upsert_record(
            &path,
            &json!({
                "id": "prov-tomb", "name": "Tomb", "baseUrl": "https://api.x.com/v1",
                "apiKey": "sk-secret",
                "keys": [{ "apiKey": "sk-pool", "proxy": "http://proxy-key:pw@127.0.0.1:8080" }],
                "slots": { "anthropic": { "baseUrl": "https://api.anthropic.com", "apiKey": "sk-slot" } },
                "transport": {
                    "proxy": "http://proxy-transport:pw@127.0.0.1:8081",
                    "clientCert": "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----",
                    "clientKey": "-----BEGIN PRIVATE KEY-----\nPEM-SECRET\n-----END PRIVATE KEY-----"
                },
                "accountPool": { "accountProxies": { "acct-1": "http://proxy-pool:pw@127.0.0.1:8082" } },
                "requestHeaders": { "Authorization": "Bearer x" }
            }),
        )
        .unwrap();
        assert_eq!(saved.api_key, "sk-secret");
        assert_eq!(
            saved.transport.as_ref().and_then(|transport| transport.proxy.as_deref()),
            Some("http://proxy-transport:pw@127.0.0.1:8081")
        );

        let now = 1_700_000_000_000;
        assert!(delete_record_at_with_now(&path, "prov-tomb", now).unwrap());

        // 对外不可见（列表 / 运行时都走 load_records_at）。
        assert!(load_records_at(&path).is_empty());

        // 盘上仍有墓碑，但全部密钥字段已清空。
        let raw = load_all_records_at(&path);
        assert_eq!(raw.len(), 1);
        let record = &raw[0];
        assert!(record.api_key.is_empty(), "主 Key 必须清空");
        assert!(record.keys.iter().all(|key| key.api_key.is_empty()), "Key 池必须清空");
        assert!(
            record
                .slots
                .as_ref()
                .and_then(|slots| slots.get("anthropic"))
                .and_then(|slot| slot.api_key.as_deref())
                .is_none(),
            "协议槽 Key 必须清空"
        );
        assert!(
            record
                .transport
                .as_ref()
                .and_then(|transport| transport.client_key.as_deref())
                .is_none(),
            "客户端私钥必须清空"
        );
        assert!(record.request_headers.is_none(), "自定义头可能携带凭据，必须清空");
        assert!(record.keys.iter().all(|key| key.proxy.is_none()), "Key 级代理 URL 必须清空");
        assert!(
            record.transport.as_ref().and_then(|transport| transport.proxy.as_deref()).is_none(),
            "传输层代理 URL 必须清空"
        );
        assert!(
            record
                .account_pool
                .as_ref()
                .map(|pool| pool.account_proxies.is_empty())
                .unwrap_or(true),
            "账号池代理 URL 必须清空"
        );
        assert!(!record.enabled);
        assert_eq!(record.tombstoned_at, Some(now));
        assert_eq!(record.purge_after, Some(now + TOMBSTONE_TTL_MS));

        // 未到期不物理删除（崩溃后重新读盘即续删）。
        assert_eq!(purge_tombstones_at(&path, now + 1), 0);
        assert_eq!(load_all_records_at(&path).len(), 1);
        // 到期清理。
        assert_eq!(purge_tombstones_at(&path, now + TOMBSTONE_TTL_MS + 1), 1);
        assert!(load_all_records_at(&path).is_empty());
    }

    /// Q10：同 id 重新保存 = 复活墓碑（清标记、写回新密钥），不产生重复记录。
    #[test]
    fn saving_same_id_revives_tombstone() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        upsert_record(
            &path,
            &json!({"id": "prov-tomb", "name": "Tomb", "baseUrl": "https://api.x.com/v1", "apiKey": "sk-old"}),
        )
        .unwrap();
        let now = 1_700_000_000_000;
        assert!(delete_record_at_with_now(&path, "prov-tomb", now).unwrap());
        assert!(load_records_at(&path).is_empty());

        let revived = upsert_record(
            &path,
            &json!({"id": "prov-tomb", "name": "Back", "baseUrl": "https://api.y.com/v1", "apiKey": "sk-new"}),
        )
        .unwrap();
        assert_eq!(revived.api_key, "sk-new");
        assert!(revived.tombstoned_at.is_none());
        assert!(revived.purge_after.is_none());
        assert_eq!(revived.name, "Back");

        let raw = load_all_records_at(&path);
        assert_eq!(raw.len(), 1, "复活必须复用原记录，不产生墓碑 + 新记录两份");
        assert_eq!(raw[0].id, "prov-tomb");
        assert_eq!(load_records_at(&path).len(), 1);
    }
}
