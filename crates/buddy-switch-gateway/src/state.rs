//! 网关配置（持久化到 `~/.buddy-switch/gateway_config.json`）与可 Arc 共享的运行状态。
//!
//! ## 已移除的配置位（保留设计意图，避免后人重复踩坑）
//!
//! **`dual_port`（2026-09-28 移除）** —— 「按 region 分别监听独立端口」的配置位。
//! 它长期**只有字段、没有任何读取方**：设置页曾据此渲染一个开关，但打开与否对监听行为
//! 毫无影响（典型的假控件），UI 早已摘掉，只剩字段本身。保留的两条理由都不成立：
//! ① 「契约测试钉死键集合」是我们自己维护的测试，不是外部约束；② 「老配置文件里可能有该键」
//! —— serde 默认忽略未知字段，删字段不会让旧配置加载失败。故按「不保留死代码」整条移除。
//!
//! 若日后确要实现该能力，需要一并补：第二端口的配置位、监听生命周期、按 region 的路由分发。
//! 那时应按新需求重新设计，**不要只是把字段加回来**（加回来又是一个空开关）。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use buddy_switch_core::modules::account;
use buddy_switch_core::modules::catalog::CatalogStore;
use buddy_switch_core::modules::config as core_config;
#[cfg(test)]
use buddy_switch_core::modules::pricing::BudgetReason;
use buddy_switch_core::modules::pricing::{
    BudgetPolicy, BudgetVerdict, PriceCatalog, PriceCatalogSummary, PriceEntry, PriceTable,
    MODELS_DEV_SOURCE, MODELS_DEV_URL,
};
use buddy_switch_core::modules::region::{self, Region};
use buddy_switch_core::modules::risk_control::RiskStore;
use buddy_switch_core::modules::upstream::UpstreamClient;

use crate::account_strategy::{load_strategies, AccountStrategy};
use crate::apikey::ApiKeyStore;
use crate::disabled_models::DisabledModels;
use crate::logging::RequestLog;
use crate::outbound::{DegradeGate, PromptSettings};
use crate::pool::{Pool, PoolConfig, PoolSummary, RealmTag};
use crate::robustness;
use crate::sticky::StickyTable;

/// 网关运行配置。
///
/// 字段名为 snake_case（对齐设计文档 A-3.4），同时接受常见 camelCase 别名，
/// 以容忍前端不同写法；缺失字段回落到 [`Default`]。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GatewayConfig {
    /// 是否启用独立监听（默认 false）。合并进宿主的 `/v1/*` 路由不受该开关影响。
    pub enabled: bool,
    /// 监听地址，默认 `127.0.0.1`。
    #[serde(alias = "bindAddr")]
    pub bind_addr: String,
    /// 监听端口，默认 57891。
    pub port: u16,
    /// 是否允许非回环监听（默认 false）。
    #[serde(alias = "allowNonLoopback")]
    pub allow_non_loopback: bool,
    /// 来源 IP 白名单（单 IP 或 CIDR；空 = 不限制）。移植 magpie `allow.go`：
    /// 名单非空时，除回环外的连接必须命中名单，否则在鉴权前返回 403。
    #[serde(default, alias = "allowIps")]
    pub allow_ips: Vec<String>,
    /// 请求日志保留条数，默认 200。
    #[serde(alias = "logKeep")]
    pub log_keep: usize,
    /// 是否记录 prompt/response 正文（默认 false，Q5）。
    #[serde(alias = "logBodies")]
    pub log_bodies: bool,
    /// 每 Key 限流（P1，默认 None=不限流）。
    #[serde(alias = "perKeyRateLimit")]
    pub per_key_rate_limit: Option<u32>,
    /// 单轮请求的最大换号次数（默认 3）。
    #[serde(alias = "maxRotate")]
    pub max_rotate: usize,
    /// **账号故障时自动切换**（issue #129，默认 `false`）。
    ///
    /// 开启后，流中途的账号级失败不再被「补终止标记」伪装成成功，而是先发一条
    /// **可重试**的错误帧（`429` / `502`，见 [`crate::failover`]），让客户端整步重跑；
    /// 失败的账号同时写冷却、解绑粘性 ⇒ 重试必然落到另一个号。
    ///
    /// 默认关闭是刻意的：它改变对外字节语义（从「假成功」变成「显式错误」），
    /// 不能让升级悄悄改变既有表现；也让「不勾选 = 回归基线」成为天然的回归测试。
    ///
    /// ★ 放在 config **顶层**而不是 `PoolConfig` 里：`PoolConfig` 是**启动期固化**的
    /// （`Pool::new` 克隆一次、运行期无 setter），而本开关必须热生效 ⇒ 每轮从
    /// `config_snapshot()` 读，与 `max_rotate` 同一处。
    #[serde(alias = "autoFailover")]
    pub auto_failover: bool,
    /// 是否启用出站指纹脱敏（默认 true）。
    #[serde(alias = "sanitizeFingerprints")]
    pub sanitize_fingerprints: bool,
    /// 系统提示词模式：`passthrough`（默认）或 `custom`。
    #[serde(alias = "promptMode")]
    pub prompt_mode: String,
    /// `custom` 模式下的提示词文件路径；缺省用内置默认提示词。
    #[serde(alias = "promptFile")]
    pub prompt_file: Option<String>,
    /// 会话粘性绑定有效期（毫秒，默认 30 分钟）。
    #[serde(alias = "stickyTtlMs")]
    pub sticky_ttl_ms: i64,
    /// 路由决策台账（`route_decisions.jsonl`）环形保留条数，默认 200。
    ///
    /// 设置键 `route_log_keep`；`<= 0` 回落默认值。
    #[serde(alias = "routeLogKeep")]
    pub route_log_keep: usize,
    /// 账号池治理配置。
    pub pool: PoolConfig,
    /// 是否允许用模型名前缀（`cn:` / `global:`）**跨域**路由（默认 `false`）。
    ///
    /// 默认关闭是**有意的安全取舍**：API Key 与其 region 强绑定，客户端不应能自行把
    /// 请求导向另一个域。关闭时同域前缀仍会被剥离（纯归一化），跨域前缀返回可诊断的
    /// 400 而不是静默改名。详见 [`crate::model_route`]。
    #[serde(alias = "allowModelRegionPrefix")]
    pub allow_model_region_prefix: bool,
    /// 请求体大小上限（MB，默认 64；`0` 视为未设置并回落默认）。
    ///
    /// 为什么需要它：axum 的 `DefaultBodyLimit` **默认只有 2MB**，大上下文（长代码文件、
    /// 长对话）会撞上一个**裸 413**，用户几乎无法自行定位原因。参考实现用
    /// `server.max_body_mb`（默认 64）。
    ///
    /// **生效边界**：axum 的限制在 **router 构建期**固化，因此修改本项后**需重启网关**
    /// （不能像其它配置那样热生效）。
    #[serde(alias = "maxBodyMb")]
    pub max_body_mb: usize,
    /// **上下文上限策略**（默认 `true`）：模型清单声明上游的**上限**窗口
    /// （`maxInputTokens`），关闭则声明**默认**窗口（`contextWindow.defaultLength`）。
    ///
    /// 上游给两档（如 300k 默认 / 1M 上限）；过去国际版直接拿默认档当窗口，
    /// 用户会误以为 300k 就是上限。
    #[serde(alias = "maxContext")]
    pub max_context: bool,
    /// **按模型配置的默认思考档**（可选）。键为模型名，值为档位。优先于静态表使用。
    #[serde(default, alias = "modelEfforts")]
    pub model_efforts: std::collections::HashMap<String, String>,
    /// **上游请求是否走系统代理**（默认 `false` = 直连）。
    ///
    /// 为什么默认直连：`reqwest::Client::builder()` 不带 `.no_proxy()` 时会自动读取
    /// `HTTP_PROXY` / `HTTPS_PROXY` / `ALL_PROXY`。这些变量一旦以 **User 作用域**残留
    /// （代理客户端关掉后很常见），每一条上游请求都会先去连一个已死或半死的本地代理：
    /// 端口没了 ⇒ 连接被拒；端口还在但链路坏 ⇒ 代理侧把 TLS 握手中断
    /// （`UNEXPECTED_EOF_WHILE_READING`）。两种表现都是「**必须开着代理才能用**」。
    ///
    /// 实测（2026-11-08）：`www.workbuddy.ai` 直连 0.20s 可用，经本地代理必失败；
    /// `www.codebuddy.cn` / `qoder.com` 两侧都通。故 WB 与 Qoder / Trae 统一走直连
    /// （后两者分别在 `qoder/mod.rs` / `trae/mod.rs` 硬编码 `.no_proxy()`）。
    ///
    /// 逃生口：若所在网络只有代理能到上游，把本项置 `true`。
    /// ⚠️ 客户端在网关状态初始化时构建一次 ⇒ **改本项需重启应用生效**。
    #[serde(default, alias = "upstreamViaProxy")]
    pub upstream_via_proxy: bool,
    /// 企业 CA 自定义根证书 PEM 文件路径（可选，默认 `None` = 不附加）。
    ///
    /// 用于企业内网 TLS 中间人（MITM）场景：上游证书由企业根 CA 签发，而 reqwest 走
    /// `rustls-tls`（内置 webpki-roots 公共根，不读 Windows 证书库），默认信任库里没有
    /// 该根时握手失败。配置后把文件内**一张或多张** PEM 证书追加到上游 client 的根信任库。
    ///
    /// 安全边界：只**追加**信任根，**不**关闭证书校验（不使用 `danger_accept_invalid_certs`），
    /// 内置根仍然保留；空串视为未配置。文件缺失 / 读取或解析失败时在启动期写入
    /// `last_error` 并打印日志（见 [`crate::upstream_tls`]），不会静默忽略。
    ///
    /// ⚠️ 与 `upstream_via_proxy` 同为**启动期固化**：client 在 [`GatewayState::new`]
    /// 构建一次 ⇒ **改本项需重启应用生效**。
    #[serde(default, alias = "upstreamCaPath")]
    pub upstream_ca_path: Option<String>,
}

impl Default for GatewayConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bind_addr: "127.0.0.1".to_string(),
            port: 57891,
            allow_non_loopback: false,
            allow_ips: Vec::new(),
            log_keep: 200,
            log_bodies: false,
            per_key_rate_limit: None,
            max_rotate: 3,
            auto_failover: false,
            sanitize_fingerprints: true,
            prompt_mode: "passthrough".to_string(),
            prompt_file: None,
            sticky_ttl_ms: 30 * 60 * 1000,
            route_log_keep: 200,
            pool: PoolConfig::default(),
            allow_model_region_prefix: false,
            max_body_mb: DEFAULT_MAX_BODY_MB,
            max_context: true,
            model_efforts: std::collections::HashMap::new(),
            upstream_via_proxy: false,
            upstream_ca_path: None,
        }
    }
}

impl GatewayConfig {
    /// 从 `~/.buddy-switch/gateway_config.json` 读取；缺失/损坏回落默认值。
    pub fn load() -> Self {
        let file = region::gateway_config_file();
        if let Ok(text) = std::fs::read_to_string(&file) {
            if let Ok(mut config) = serde_json::from_str::<GatewayConfig>(&text) {
                // 存量用户文件里固化的旧默认 8 视为未设置，升级后自动获得新默认；
                // 手工改过的其它值原样保留。
                if config.max_body_mb == LEGACY_DEFAULT_MAX_BODY_MB {
                    config.max_body_mb = DEFAULT_MAX_BODY_MB;
                }
                return config;
            }
        }
        GatewayConfig::default()
    }

    /// 原子写回配置文件。
    pub fn save(&self) -> Result<(), String> {
        let file = region::gateway_config_file();
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let content = serde_json::to_string_pretty(self).map_err(|error| error.to_string())?;
        core_config::atomic_write(&file, &content).map_err(|error| error.to_string())
    }

    /// 对外**根地址**（含协议与端口，**不含 `/v1`**）。
    ///
    /// OpenAI 系 Base URL 由前端派生（`src/lib/gateway-url.ts`），本字段只给根地址 ——
    /// 两条分支返回不同形态曾导致「接入地址」少一层 `/v1`（#165）。
    pub fn base_url(&self) -> String {
        let host = if self.bind_addr.trim().is_empty() {
            "127.0.0.1"
        } else {
            self.bind_addr.trim()
        };
        format!("http://{host}:{}", self.port)
    }
}

/// 网关运行状态的**对外响应契约**（`GET /api/gateway/status`，见 A-3.7）。
///
/// 字段命名统一为 **snake_case**，与 [`GatewayConfig`] 的序列化风格一致，避免同一
/// 管理面里两套命名风格并存导致前端契约漂移（此前该响应由 `json!{}` 手工拼
/// camelCase，与配置的 snake_case 不一致）。
///
/// `running` / `addr` / `version` 来自运行时而非持久化配置，故 [`From<&GatewayConfig>`]
/// 只填充配置派生字段，这三项由调用方补充。
//
// ⚠️ 只 derive `PartialEq`（**不含 `Eq`**）：池视图带 `f64`（`total_credits`）与
// `serde_json::Value`（`accounts`），两者都没有 `Eq`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GatewayStatusView {
    /// 配置中的启用开关（与 [`GatewayConfig::enabled`] 同步）。
    pub enabled: bool,
    /// 网关进程是否实际在监听独立端口。
    pub running: bool,
    /// 实际监听地址；未监听时为 `None`。
    pub addr: Option<String>,
    /// 对外**根地址**（含协议与端口，**不含 `/v1`**；OpenAI 基址由前端派生）。
    pub base_url: String,
    /// 配置中的监听地址。
    pub bind_addr: String,
    /// 配置中的监听端口。
    pub port: u16,
    /// 是否允许非回环（局域网）监听。
    pub allow_non_loopback: bool,
    /// 来源 IP 白名单（单 IP / CIDR；空 = 不限制）。
    #[serde(default)]
    pub allow_ips: Vec<String>,
    /// 应用版本号。
    pub version: String,
    /// 账号池五态计数，**按域分家**（键恒为 `cn` / `global`）。
    ///
    /// 形状与 Trae 侧 `TraeGatewayStatusView::pool` 同源（同一张管理面卡片读它）。
    pub pools: BTreeMap<String, PoolSummary>,
    /// 逐账号状态（含 `realm`，前端按域过滤）。键名与 Trae 侧 `accounts` 一致。
    pub accounts: Vec<serde_json::Value>,
    /// 逐账号「此刻为什么（不）能路由」，供排查「没有可用账号」。
    pub diagnose: Vec<String>,
    /// **最近一次请求失败**的可读原因（`None` = 本进程内还没失败过）。
    ///
    /// 与 Trae 侧 `TraeGatewayStatusView::last_error` 同名同义，管理面共用同一块展示。
    pub last_error: Option<String>,
}

impl Default for GatewayStatusView {
    fn default() -> Self {
        Self {
            enabled: false,
            running: false,
            addr: None,
            base_url: String::new(),
            bind_addr: String::new(),
            port: 0,
            allow_non_loopback: false,
            allow_ips: Vec::new(),
            version: String::new(),
            pools: default_pool_summaries(),
            accounts: Vec::new(),
            diagnose: Vec::new(),
            last_error: None,
        }
    }
}

/// `pools` 的缺省值：**两个域的键恒定存在**（该域没有账号时计数全为 0）。
///
/// 让前端不必处理键缺失 —— 「CN 版一个号都没有」是正常状态，不该显示成「未知」。
pub fn default_pool_summaries() -> BTreeMap<String, PoolSummary> {
    BTreeMap::from([
        ("cn".to_string(), PoolSummary::default()),
        ("global".to_string(), PoolSummary::default()),
    ])
}

impl From<&GatewayConfig> for GatewayStatusView {
    /// 由配置派生响应视图；`running` / `addr` / `version` / 池视图需由调用方补充。
    fn from(config: &GatewayConfig) -> Self {
        Self {
            enabled: config.enabled,
            running: false,
            addr: None,
            base_url: config.base_url(),
            bind_addr: config.bind_addr.clone(),
            port: config.port,
            allow_non_loopback: config.allow_non_loopback,
            allow_ips: config.allow_ips.clone(),
            version: String::new(),
            pools: default_pool_summaries(),
            accounts: Vec::new(),
            diagnose: Vec::new(),
            last_error: None,
        }
    }
}

impl GatewayStatusView {
    /// 填入账号池视图（`pools` / `accounts` / `diagnose`）；**只读**，不改动池。
    ///
    /// 由两侧宿主（server / 桌面端）在 [`sync_pool_with_accounts`] 之后调用。
    /// 之所以不在这里自己取锁：桌面端那条命令是**同步**的，只能 `try_write`。
    ///
    /// ★ 保持只读是**有意的**：本函数被单测直接覆盖，一旦它自己去读账号库
    /// （无入参的全局路径函数），用例就会被**本机真实账号库**污染（踩过）。
    pub fn fill_pool(&mut self, pool: &Pool, now_ms: i64) {
        self.pools = BTreeMap::from([
            ("cn".to_string(), pool.summary(now_ms, Some(RealmTag::Cn))),
            (
                "global".to_string(),
                pool.summary(now_ms, Some(RealmTag::Global)),
            ),
        ]);
        self.accounts = pool.status_list(now_ms);
        self.diagnose = pool.diagnose(now_ms);
    }
}

/// 用**账号库** + **排除表**对齐池（增量 upsert，不删条目、不动治理状态）。
///
/// ★ 为什么管理面读状态前必须先对齐一次：池条目平时只在有请求经过
/// （[`crate::routes::relay::relay`]）时才同步，于是「刚导入账号、还没发过请求」
/// 时池是空的 —— 用户打开管理页会看到「账号池为空」，而账号管理页明明列着好几个号。
///
/// ★★ **排除表必须一起同步**（2026-10-22 修 bug）：池内的 `excluded` 快照原先只在
/// ①真实 relay 请求（`routes/relay.rs`）②`pool_admin::set` 两处被填充。于是进程刚启动、
/// 还没发生过任何网关请求时，管理面 `status_list` 的 `excluded` 恒为 `false`：
/// 已经在排除表里的账号在 UI 上显示成「排除」按钮，用户点它只会**再排除一次**
/// （`excluded=true` 幂等），永远走不到「取消排除」——症状就是「点了排除却取消不掉，
/// 账号一直被排除在外」，刷新页面也不恢复（只有发过一次请求才会「突然正常」）。
///
/// 与请求路径同款（同一函数 + 同一 `scope_key`），因此不会引入第二套对齐语义。
pub fn sync_pool_with_accounts(pool: &mut Pool) {
    for (region, realm) in [
        (Region::Cn, RealmTag::Cn),
        (Region::Global, RealmTag::Global),
    ] {
        pool.sync_accounts(&account::load_accounts_for(region), Some(realm));
        // 按 scope 替换（`sync_exclusions` 只动该 scope 的条目），两个 region 各一次正好覆盖全池。
        let scope = crate::routes::relay::scope_key(region);
        pool.sync_exclusions(scope, &crate::pool::exclusions::load_for(scope));
    }
}

/// 请求日志文件路径。
pub fn gateway_log_file() -> PathBuf {
    region::gateway_config_file().with_file_name("gateway_logs.json")
}

/// 账号池状态文件路径（`state.json`）。
pub fn gateway_state_file() -> PathBuf {
    region::gateway_config_file().with_file_name("state.json")
}

/// 按 Key 预算水位文件路径（`key_budgets.json`，C4 持久化）。
pub fn gateway_key_budget_file() -> PathBuf {
    region::gateway_config_file().with_file_name("key_budgets.json")
}

/// 镜像产品线（trae/qoder/unified）按作用域读**共享账本**快照。
///
/// 与 WB 落同一份 `key_budgets.json`，键 `{scope}:{key_id}`（见
/// [`crate::key_budget::scoped_key`]）。无台账时保持 0 水位（沿用旧 `zero_snapshot`
/// 语义）；一旦镜像 relay 记过账，这里必须反映真实花费，不再是固定 0。
pub fn mirror_budget_snapshot(
    scope: &str,
    key_id: &str,
    policy: &BudgetPolicy,
) -> crate::key_budget::BudgetSnapshot {
    crate::key_budget::BudgetStore::new(gateway_key_budget_file())
        .snapshot_scoped(scope, key_id, policy)
}

/// 价格表文件路径（`<home>/price_table.json`，C4 用户覆写）。
pub fn price_table_file() -> PathBuf {
    core_config::home_dir().join("price_table.json")
}

/// 远端价格目录文件路径（与 `price_table.json` 同目录，独立于用户覆写）。
pub fn price_catalog_file() -> PathBuf {
    price_table_file().with_file_name("price_catalog.json")
}

/// v4 策略文件路径（`<store_dir>/v4-policies.json`，env `BUDDY_SWITCH_HOME` 生效）。
fn v4_policies_path() -> PathBuf {
    core_config::store_dir().join(buddy_switch_core::modules::v4_policies::FILE_NAME)
}

/// v4 文件内容签名 `(len, FNV-1a 64)`。
///
/// 不用 `(mtime, len)`：同一毫秒内**等长改写**（如 `1.0` → `9.0`）mtime 粒度内无法区分，
/// 热更新会漏读（并行测试负载下表现为偶发）。内容指纹与时钟/文件系统粒度无关。
type V4FileSignature = (usize, u64);

/// FNV-1a 64 位内容指纹（v4 策略文件只有几 KB，单次读 + 指纹开销可忽略）。
fn v4_content_signature(text: &str) -> V4FileSignature {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (text.len(), hash)
}

/// 读取 v4 策略文件：返回 `(签名, 原文)`；文件缺失 / 不可读返回 `None`（视作空覆盖层）。
fn read_v4_policy_file(path: &std::path::Path) -> Option<(V4FileSignature, String)> {
    let text = std::fs::read_to_string(path).ok()?;
    let signature = v4_content_signature(&text);
    Some((signature, text))
}

/// 读取并经 core 归一化 `v4_policies.pricing.modelOverrides` 为网关 v4 覆盖条目；
/// 复用 core normalize（非法条目/档位剔除、cached 回落、tiers 排序去重），并保留
/// `cacheWritePer1M` 与 `tiers`（第六轮 §2）。文件缺失 / 损坏 / 无有效条目返回空 Vec。
#[cfg(test)]
fn load_v4_model_overrides(path: &std::path::Path) -> Vec<V4OverrideEntry> {
    let Some((_, text)) = read_v4_policy_file(path) else {
        return Vec::new();
    };
    parse_v4_model_overrides(&text)
}

/// 解析 v4 策略原文（`load_v4_model_overrides` 的纯文本半边，热更新复用同一次读取）。
fn parse_v4_model_overrides(text: &str) -> Vec<V4OverrideEntry> {
    let Ok(raw) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    let normalized = buddy_switch_core::modules::v4_policies::normalize(&raw);
    let Some(map) = normalized
        .pointer("/pricing/modelOverrides")
        .and_then(|value| value.as_object())
    else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for (model, entry) in map {
        let Some(entry) = entry.as_object() else { continue };
        let input = entry.get("inputPer1M").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let output = entry.get("outputPer1M").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let cached = entry
            .get("cachedPer1M")
            .and_then(|v| v.as_f64())
            .unwrap_or(input);
        let cache_write = entry
            .get("cacheWritePer1M")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let tiers = entry
            .get("tiers")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|tier| {
                        let tier = tier.as_object()?;
                        let above = tier.get("aboveInputTokens").and_then(|v| v.as_f64())?;
                        let tier_input = tier.get("inputPer1M").and_then(|v| v.as_f64())?;
                        let tier_output = tier.get("outputPer1M").and_then(|v| v.as_f64())?;
                        let tier_cached = tier
                            .get("cachedPer1M")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(tier_input);
                        let tier_cache_write = tier
                            .get("cacheWritePer1M")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(0.0);
                        Some(V4Tier {
                            above_input_tokens: above,
                            input: tier_input,
                            output: tier_output,
                            cached: tier_cached,
                            cache_write: tier_cache_write,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        entries.push(V4OverrideEntry {
            model: model.clone(),
            input,
            output,
            cached,
            cache_write,
            tiers,
        });
    }
    entries
}

/// 进程内共享、**可热更新**的价格表：四条产品线同一套 USD 计价口径；
/// 管理面保存后立即替换内存表，新请求按新价计费（不必重启网关）。
///
/// 计价优先级：`price_table.json`（内置 + 用户覆写）> 远端同步目录 `price_catalog.json`
/// > 未收录按 0。远端目录只补未收录模型，不覆盖用户显式声明的条目。
///
/// 内部用 `std::sync::RwLock`：成本估算是中继同步路径上的短临界区，不跨 `.await`，
/// 不用 tokio 锁。对外保留与原 `PriceTable` 同名的 `cost_usd`，既有计费调用点无需改。
pub struct SharedPrices {
    inner: std::sync::RwLock<PriceTable>,
    catalog: std::sync::RwLock<PriceCatalog>,
    /// 第五轮：`v4_policies.pricing.modelOverrides` 最高优先级热更新层。
    v4: std::sync::RwLock<V4OverrideLayer>,
    /// 测试注入的 v4 策略路径；生产恒为 `None`（每次 cost_usd 按 `store_dir()` 解析）。
    v4_path_override: Option<PathBuf>,
}

/// 第六轮 §2：v4 阶梯价档位（严格 `aboveInputTokens < input` 时命中）。
#[derive(Debug, Clone)]
struct V4Tier {
    above_input_tokens: f64,
    input: f64,
    output: f64,
    cached: f64,
    /// 缓存写单价（解析保留；网关四参 `cost_usd` 无 cache_creation token 源，故不计费）。
    #[allow(dead_code)]
    cache_write: f64,
}

/// v4 覆盖模型条目：基础三价 + 可选缓存写价 + 阶梯档。
#[derive(Debug, Clone)]
struct V4OverrideEntry {
    model: String,
    input: f64,
    output: f64,
    cached: f64,
    /// 缓存写单价（解析保留；四参 `cost_usd` 无 cache_creation token 源，故不计费——由 core usage_stats 估算使用）。
    #[allow(dead_code)]
    cache_write: f64,
    tiers: Vec<V4Tier>,
}

impl V4OverrideEntry {
    /// 按 input tokens 选档后计算（`cached` 为缓存读 tokens，与通用 `PriceEntry` 同口径拆分）。
    fn cost_usd(&self, input: u64, output: u64, cached: u64) -> f64 {
        let input_f = input as f64;
        let selected = self
            .tiers
            .iter()
            .filter(|tier| tier.above_input_tokens < input_f)
            .max_by(|a, b| {
                a.above_input_tokens
                    .partial_cmp(&b.above_input_tokens)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        let (input_price, output_price, cached_price) = match selected {
            Some(tier) => (tier.input, tier.output, tier.cached),
            None => (self.input, self.output, self.cached),
        };
        let cached = cached.min(input);
        let uncached = input.saturating_sub(cached);
        let per_m = |tokens: u64, price: f64| tokens as f64 * price / 1_000_000.0;
        per_m(uncached, input_price)
            + per_m(cached, cached_price)
            + per_m(output, output_price)
    }
}

/// v4 覆盖价缓存层：按 `(path, 内容签名)` 失效重读，变更即热更新。
struct V4OverrideLayer {
    path: PathBuf,
    signature: Option<V4FileSignature>,
    entries: Vec<V4OverrideEntry>,
}

impl SharedPrices {
    /// 从 `price_table.json` / `price_catalog.json` 加载；任一文件缺失 / 损坏回落空层
    /// （不臆造价格）。
    pub fn from_file() -> Self {
        let entries: Vec<PriceEntry> = std::fs::read_to_string(price_table_file())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let catalog = std::fs::read_to_string(price_catalog_file())
            .ok()
            .and_then(|text| serde_json::from_str::<PriceCatalog>(&text).ok())
            .map(|catalog| PriceCatalog::new(catalog.source, catalog.synced_at, catalog.entries))
            .unwrap_or_default();
        Self::from_parts(entries, catalog)
    }

    /// 用给定条目构造（同名内置条目被覆写）；测试与热更新复用同一合并口径。
    #[cfg(test)]
    fn from_entries(entries: Vec<PriceEntry>) -> Self {
        Self::from_parts(entries, PriceCatalog::default())
    }

    fn from_parts(entries: Vec<PriceEntry>, catalog: PriceCatalog) -> Self {
        let v4_path = v4_policies_path();
        let (v4_signature, v4_entries) = read_v4_policy_file(&v4_path)
            .map(|(signature, text)| (Some(signature), parse_v4_model_overrides(&text)))
            .unwrap_or((None, Vec::new()));
        Self {
            inner: std::sync::RwLock::new(PriceTable::new(entries)),
            catalog: std::sync::RwLock::new(catalog),
            v4: std::sync::RwLock::new(V4OverrideLayer {
                path: v4_path,
                signature: v4_signature,
                entries: v4_entries,
            }),
            v4_path_override: None,
        }
    }

    /// 测试专用：注入 v4 策略文件路径（避免进程级 `BUDDY_SWITCH_HOME` 竞争）。
    #[cfg(test)]
    fn from_entries_with_v4(entries: Vec<PriceEntry>, v4_path: PathBuf) -> Self {
        let mut prices = Self::from_parts(entries, PriceCatalog::default());
        prices.v4_path_override = Some(v4_path);
        prices.refresh_v4_if_changed();
        prices
    }

    /// 全量可编辑条目（克隆快照，供管理面编辑回填；不含远端目录的数千条只读参考价）。
    pub fn entries(&self) -> Vec<PriceEntry> {
        self.inner
            .read()
            .unwrap_or_else(|err| err.into_inner())
            .entries()
            .to_vec()
    }

    /// 远端价格目录汇总（计数 + 来源 + 同步时间）。
    pub fn catalog_summary(&self) -> PriceCatalogSummary {
        self.catalog
            .read()
            .unwrap_or_else(|err| err.into_inner())
            .summary()
    }

    /// 估算单次调用成本（美元）；未收录模型返回 0.0（不臆造价格）。
    ///
    /// 第五轮契约 §3 优先级：`v4_policies.pricing.modelOverrides`（最高，热更新）
    /// > `price_table.json` > `price_catalog.json` > 0。
    pub fn cost_usd(&self, model: &str, input: u64, output: u64, cached: u64) -> f64 {
        if let Some(cost) = self.v4_cost_usd(model, input, output, cached) {
            return cost;
        }
        let primary = {
            let table = self
                .inner
                .read()
                .unwrap_or_else(|err| err.into_inner());
            table
                .price(model)
                .map(|entry| entry.cost_usd(input, output, cached))
        };
        if let Some(cost) = primary {
            return cost;
        }
        let catalog = self
            .catalog
            .read()
            .unwrap_or_else(|err| err.into_inner());
        catalog
            .price(model)
            .map(|entry| entry.cost_usd(input, output, cached))
            .unwrap_or(0.0)
    }

    /// 每次 cost_usd 前调用：解析当前 v4 路径（生产按 `store_dir()`，env 生效），
    /// 内容签名变化（含 env 改路径 / 文件改写，即使等长同粒度 mtime）即重读。
    fn refresh_v4_if_changed(&self) {
        let path = self
            .v4_path_override
            .clone()
            .unwrap_or_else(v4_policies_path);
        let read = read_v4_policy_file(&path);
        let signature = read.as_ref().map(|(signature, _)| *signature);
        let needs_reload = {
            let layer = self.v4.read().unwrap_or_else(|err| err.into_inner());
            layer.path != path || layer.signature != signature
        };
        if !needs_reload {
            return;
        }
        let entries = read
            .map(|(_, text)| parse_v4_model_overrides(&text))
            .unwrap_or_default();
        let mut layer = self.v4.write().unwrap_or_else(|err| err.into_inner());
        layer.path = path;
        layer.signature = signature;
        layer.entries = entries;
    }

    /// v4 覆盖价（最高优先级）：先 trim 后精确匹配，再 trim + 小写大小写不敏感。
    fn v4_cost_usd(&self, model: &str, input: u64, output: u64, cached: u64) -> Option<f64> {
        self.refresh_v4_if_changed();
        let layer = self.v4.read().unwrap_or_else(|err| err.into_inner());
        let raw = model.trim();
        let entry = layer
            .entries
            .iter()
            .find(|e| e.model == raw)
            .or_else(|| {
                layer
                    .entries
                    .iter()
                    .find(|e| e.model.trim().eq_ignore_ascii_case(raw))
            })?;
        Some(entry.cost_usd(input, output, cached))
    }

    /// 用给定条目重建价格表（同名内置条目被覆写）；调用方先做字段校验。
    fn replace(&self, entries: Vec<PriceEntry>) {
        *self.inner.write().unwrap_or_else(|err| err.into_inner()) = PriceTable::new(entries);
    }

    /// 热替换远端价格目录。
    fn replace_catalog(&self, catalog: PriceCatalog) {
        *self
            .catalog
            .write()
            .unwrap_or_else(|err| err.into_inner()) = catalog;
    }
}

/// 进程内**唯一**共享的预算水位句柄：WB / Trae / Qoder / Unified 网关共用同一份
/// `key_budgets.json`（与 [`mirror_budget_snapshot`] 同一文件），避免各持内存副本
/// 丢更新。镜像状态只持有这个 `Arc` 的克隆。
pub fn shared_budget() -> Arc<crate::key_budget::BudgetStore> {
    static SHARED: OnceLock<Arc<crate::key_budget::BudgetStore>> = OnceLock::new();
    SHARED
        .get_or_init(|| {
            Arc::new(crate::key_budget::BudgetStore::new(
                gateway_key_budget_file(),
            ))
        })
        .clone()
}

/// 进程内**唯一**共享的价格表句柄：四条产品线同一套 USD 计价口径；保存即热更新。
pub fn shared_prices() -> Arc<SharedPrices> {
    static SHARED: OnceLock<Arc<SharedPrices>> = OnceLock::new();
    SHARED
        .get_or_init(|| Arc::new(SharedPrices::from_file()))
        .clone()
}

/// 价格条目校验：模型名 trim 后非空；输入 / 输出 / 缓存三档单价均 ≥ 0。
fn validate_price_entries(entries: &[PriceEntry]) -> Result<(), String> {
    for entry in entries {
        if entry.model.trim().is_empty() {
            return Err("模型名不能为空".to_string());
        }
        if entry.input_per_mtok < 0.0 || entry.output_per_mtok < 0.0 || entry.cached_per_mtok < 0.0
        {
            return Err("单价不能为负数".to_string());
        }
    }
    Ok(())
}

/// 校验并保存价格表：原子写 `price_table.json`，同时热更新进程内共享表。
///
/// 同名内置条目被用户条目覆写；未收录模型仍按 0 成本（不臆造价格）。
pub fn save_price_table(entries: Vec<PriceEntry>) -> Result<Vec<PriceEntry>, String> {
    validate_price_entries(&entries)?;
    let table = PriceTable::new(entries);
    let entries = table.entries().to_vec();
    let text = serde_json::to_string_pretty(&entries).map_err(|err| err.to_string())?;
    core_config::atomic_write(&price_table_file(), &text).map_err(|err| err.to_string())?;
    shared_prices().replace(entries.clone());
    Ok(entries)
}

/// 保存远端同步的价格目录：原子写 `<home>/price_catalog.json` 并热替换进程内目录。
///
/// 目录条目只作为 `price_table.json` 未收录模型的参考层；写入前同样校验非空模型名与
/// 非负单价，避免脏数据进入计费链路。
pub fn save_price_catalog(catalog: PriceCatalog) -> Result<PriceCatalogSummary, String> {
    validate_price_entries(&catalog.entries)?;
    let catalog = PriceCatalog::new(catalog.source, catalog.synced_at, catalog.entries);
    let text = serde_json::to_string(&catalog).map_err(|err| err.to_string())?;
    core_config::atomic_write(&price_catalog_file(), &text).map_err(|err| err.to_string())?;
    let summary = catalog.summary();
    shared_prices().replace_catalog(catalog);
    Ok(summary)
}

/// 在线同步 models.dev 公开价格目录，落盘并热更新。
///
/// 网络失败 / 非 2xx / 非法 JSON / 空目录均返回可读错误，不改动现有目录。
pub async fn sync_price_catalog() -> Result<PriceCatalogSummary, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .user_agent(format!("buddy-switch/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| error.to_string())?;
    let response = client
        .get(MODELS_DEV_URL)
        .send()
        .await
        .map_err(|error| buddy_switch_core::modules::net::describe_transport_error(&error))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("models.dev 返回 HTTP {}", status.as_u16()));
    }
    let text = response
        .text()
        .await
        .map_err(|error| buddy_switch_core::modules::net::describe_transport_error(&error))?;
    let entries = buddy_switch_core::modules::pricing::parse_models_dev_prices(&text)?;
    if entries.is_empty() {
        return Err("models.dev 返回空价格目录".to_string());
    }
    let synced_at = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let catalog = PriceCatalog::new(MODELS_DEV_SOURCE, synced_at, entries);
    save_price_catalog(catalog)
}

/// 请求体上限的默认值（MB）。
///
/// 2026-12（issue #281）由 8 提到 64：图片多的请求在 axum `DefaultBodyLimit`
/// 阶段就被 413，8MB 太小。
pub const DEFAULT_MAX_BODY_MB: usize = 64;

/// 2026-12 之前的旧默认值（MB），**仅用于迁移判定**：存量配置文件里若仍是这个值，
/// 视为用户没改过，加载时在内存中提升为 [`DEFAULT_MAX_BODY_MB`]（不主动写盘）。
pub const LEGACY_DEFAULT_MAX_BODY_MB: usize = 8;

/// 单请求体上限（MB）→ 字节数；`0` 视为未设置并回落默认。
///
/// 独立成纯函数，是为了让「配置 → 字节」这一步可被单测直接覆盖（含 `0` 与极大值边界），
/// 而不必构造整个 [`GatewayState`]。
pub fn body_limit_bytes(max_body_mb: usize) -> usize {
    let mb = if max_body_mb == 0 {
        DEFAULT_MAX_BODY_MB
    } else {
        max_body_mb
    };
    mb.saturating_mul(1024 * 1024)
}

/// 可 Arc 共享的网关状态。
#[derive(Clone)]
pub struct GatewayState {
    pub config: Arc<RwLock<GatewayConfig>>,
    /// 账号请求准入与暂停状态；损坏的状态文件保留为初始化错误，调用时 fail-closed。
    pub risk_store: Result<RiskStore, String>,
    pub keys: Arc<ApiKeyStore>,
    /// ★ 按密钥的用量账本（issue #76）：与 Key 台账**分文件** ——
    /// 台账低频写（创建/吊销/改策略），用量每请求写；合并在一个文件里
    /// 既放大写放大，也让「改策略」与「记一笔」在锁上打架。
    pub key_usage: Arc<crate::key_usage::KeyUsageStore>,
    /// 按 Key 隔离的预算 / 并发运行水位（日账 / 月账 / 在途）。持久化到
    /// `key_budgets.json`，跨重启保留；跨日 / 跨月自动重置。键 = Key id。
    pub budget: Arc<crate::key_budget::BudgetStore>,
    /// 价格表（内置 + 用户 `price_table.json` 覆写，可热更新）。未收录模型成本按 0，不臆造价格。
    pub prices: Arc<SharedPrices>,
    pub catalogs: Arc<CatalogStore>,
    pub strategies: Arc<RwLock<HashMap<Region, AccountStrategy>>>,
    /// 用户禁用的模型（P11）：**两个出口共用**（`/v1/models` 过滤 + 调用拒绝）。
    ///
    /// 进程内**唯一**实例（[`crate::disabled_models::shared`]）—— 与 Trae 网关、命令面
    /// 读的是同一个 `Arc`，否则「命令改了一份、网关读另一份」就是假开关。
    pub disabled: Arc<RwLock<DisabledModels>>,
    /// 模型降级链（主模型失败 ⇒ 改用备选重发一次）。
    ///
    /// 与 `disabled` 同一套纪律：进程内**唯一**实例（[`crate::model_fallback::shared`]）、
    /// 独立文件、**保存即生效**（不进 `Pool.config`，否则改完要重启网关）。
    pub fallback: Arc<RwLock<crate::model_fallback::ModelFallback>>,
    pub upstream: Arc<UpstreamClient>,
    pub log: Arc<RequestLog>,
    /// ★ E1：代理 KPI 的热计数（今日代理请求 / 今日换号）。
    /// 落盘由 [`crate::proxy_kpi::flush`] 负责（跨网关重启不丢，见该模块文档）。
    pub proxy_kpi: Arc<crate::proxy_kpi::ProxyCounters>,
    pub started_at: i64,
    /// 账号池（多账号治理：选号 / 冷却 / 熔断 / 账本）。
    pub pool: Arc<RwLock<Pool>>,
    /// 生效中的系统提示词设置。
    pub prompt: Arc<RwLock<PromptSettings>>,
    /// 内容拦截降级门。
    pub degrade: Arc<RwLock<DegradeGate>>,
    /// 会话粘性绑定表。
    pub sticky: Arc<RwLock<StickyTable>>,
    /// 提示词加载失败原因（`None` 表示加载正常）；用于 `/status` 透出，
    /// 避免「配置写错但静默回落 passthrough」这种无声失效。
    pub prompt_error: Option<String>,
    /// **最近一次请求失败**的可读原因（`None` = 本次进程内还没失败过）。
    ///
    /// 由 [`crate::routes::relay::relay`] 在失败出口写入（一处覆盖全部失败路径），
    /// 管理面「网关卡」直接展示 —— 用户不必去翻请求日志才知道刚才为什么 502。
    /// **成功不清空**（与 Trae 侧同语义）：残留一条历史失败比「什么都没显示」更利于排查。
    pub last_error: Arc<RwLock<Option<String>>>,
    /// 请求体上限的**字节数**（由配置在构造时固化）。
    ///
    /// 之所以在构造时算一次而不是每次读配置：axum 的 `DefaultBodyLimit` 是 **layer**，
    /// 只在 router 构建期生效，因此本项天然是**启动期配置**。
    pub body_limit_bytes: usize,
}

impl GatewayState {
    /// 依据配置构造一份完整运行状态。
    pub fn new(config: GatewayConfig) -> Self {
        let keys = Arc::new(ApiKeyStore::new(region::gateway_keys_file()));
        let key_usage = Arc::new(crate::key_usage::KeyUsageStore::new(
            region::gateway_key_usage_file(),
        ));
        let catalogs = Arc::new(CatalogStore::new());
        let prices = shared_prices();
        let budget = shared_budget();
        let log = Arc::new(RequestLog::new(
            gateway_log_file(),
            config.log_keep,
            config.log_bodies,
        ));
        /* ★ 用量流水：`token_daily` 的「今日网关桶」事实源。
        环形日志只留 `log_keep` 条（缺省 200），高峰时统计侧会丢量；流水 append-only
        按日分片，窗口怎么滚都不影响它。只给主网关启用 —— Trae / Qoder 有自己的账本。 */
        log.enable_usage_stream(gateway_log_file().with_file_name("gateway_usage"));
        // ★ 上游客户端默认 **直连**：`reqwest` 不带 `.no_proxy()` 会读 `HTTPS_PROXY`，
        //   而该变量常以 User 作用域残留 ⇒ 上游请求被迫走本地代理。实测
        //   `www.workbuddy.ai` 直连可用、经本地代理被掐断 TLS，表现为「只有开代理才能用」。
        //   与 Qoder / Trae 同一条纪律（它们硬编码 `.no_proxy()`）；WB 用配置项，
        //   给「只有代理能到上游」的网络留逃生口。
        // ★ 出站客户端的**超时纪律**与 Qoder / Trae 统一（`qoder/mod.rs:87-96`、
        //   `trae/mod.rs:560-570`）：**只设 `connect_timeout` + `read_timeout`，
        //   不设总超时**。
        //
        //   改造前这里是一个 `timeout(600s)` 总超时 —— 四种完全不同的故障
        //   （连不上 / 等不到响应头 / 流卡住 / 非流式读不完）共用一把尺子，
        //   而且它会在正常的长回答上触发：SSE 的合法时长由模型输出长度决定。
        //
        //   - `connect_timeout`：TCP/TLS 建连，取自 `robustness::CONNECT_TIMEOUT_SECS`。
        //   - `read_timeout`：**两次读之间的间隔**上限（不是总时长）。300 秒是保守外
        //     兜底，足够覆盖「上游思考很久才吐第一个字节」；流式 chunk 之间的更细闸门
        //     由 `robustness::stream_idle_timeout()` 口径的 `relay::stream_with_idle_timeout`
        //     在字节流层兜底。
        //   - `read_timeout` 必须**不小于**流式 idle 的期望值，否则它会在 idle 闸门
        //     之前先触发、让错误分类走错分支（表现为「超时」而非「流卡住」）。
        let mut builder = reqwest::Client::builder()
            .connect_timeout(robustness::connect_timeout())
            .read_timeout(Duration::from_secs(300))
            .pool_max_idle_per_host(20)
            // WS-4：上游重定向限制（同主机 + 最多 3 跳），防 Authorization/请求体被
            // 3xx 带到其他主机（SSRF/凭据泄露）。详见 crate::upstream_http。
            .redirect(crate::upstream_http::upstream_redirect_policy());
        if !config.upstream_via_proxy {
            builder = builder.no_proxy();
        }
        // WS-28：企业 CA 自定义根证书（可选）。未配置时 apply_upstream_tls 原样返回，
        // 不产生任何额外 IO / 错误路径；配置了但文件缺失 / 坏 PEM 必须显式记录，
        // 不静默忽略，也绝不关闭 TLS 校验（详见 crate::upstream_tls）。
        // GatewayState::new 是 infallible（调用方含 server 与大量测试，不在本任务改动范围），
        // 故错误写入 last_error（管理面 /status 可见）并打印日志；client 仍按默认根构建，
        // 若企业 CA 确实必需，首个上游请求会在 TLS 握手时明确失败，而不是被悄悄吞掉。
        let mut ca_error: Option<String> = None;
        if let Err(error) = crate::upstream_tls::apply_upstream_tls(
            &mut builder,
            config.upstream_ca_path.as_deref(),
        ) {
            eprintln!(
                "[gateway] 企业 CA 根证书加载失败，上游 client 未附加自定义根（TLS 校验仍开启）：{error}"
            );
            ca_error = Some(error);
        }
        // 构建失败时回落默认 Client（不携带上面的重定向策略）；保持既有回落行为，不 panic。
        let http = builder.build().unwrap_or_else(|_| reqwest::Client::new());
        let upstream = Arc::new(UpstreamClient::new(http));
        let strategies = Arc::new(RwLock::new(load_strategies()));
        let (prompt, prompt_error) = match PromptMode_::parse(&config.prompt_mode) {
            Ok(mode) => {
                let file = config.prompt_file.as_deref().map(std::path::Path::new);
                match PromptSettings::load(mode, file) {
                    Ok(settings) => (settings, None),
                    Err(error) => (
                        PromptSettings::default(),
                        Some(format!("{}；已回落 passthrough", error)),
                    ),
                }
            }
            Err(error) => (
                PromptSettings::default(),
                Some(format!("{}；已回落 passthrough", error)),
            ),
        };

        let mut pool = Pool::new(config.pool.clone());
        let state_file = gateway_state_file();
        pool.load(&state_file, core_config::now_ms());

        Self {
            config: Arc::new(RwLock::new(config.clone())),
            risk_store: RiskStore::open_shared(
                gateway_state_file().with_file_name("risk_control.json"),
            ),
            keys,
            key_usage,
            budget,
            prices,
            catalogs,
            strategies,
            disabled: crate::disabled_models::shared(),
            fallback: crate::model_fallback::shared(),
            upstream,
            log,
            // 进程启动即把上次落盘的台账**并进来**，避免重启后「今日」从零起算。
            proxy_kpi: Arc::new({
                let counters = crate::proxy_kpi::ProxyCounters::new();
                if let Some(day) = crate::proxy_kpi::today() {
                    counters.restore(day.requests, day.switches);
                }
                counters
            }),
            started_at: core_config::now_ms(),
            pool: Arc::new(RwLock::new(pool)),
            prompt: Arc::new(RwLock::new(prompt)),
            degrade: Arc::new(RwLock::new(DegradeGate::new())),
            sticky: Arc::new(RwLock::new(if cfg!(test) {
                // 单测不落盘：避免多个用例共享真实用户目录里的 affinity.json。
                StickyTable::new(config.sticky_ttl_ms)
            } else {
                StickyTable::with_store(
                    config.sticky_ttl_ms,
                    buddy_switch_core::modules::config::store_dir().join("affinity.json"),
                    "workbuddy",
                    buddy_switch_core::modules::config::now_ms(),
                )
            })),
            prompt_error,
            // WS-28：企业 CA 加载失败的启动期错误在这里对管理面可见（成功时为 None）。
            last_error: Arc::new(RwLock::new(ca_error)),
            body_limit_bytes: body_limit_bytes(config.max_body_mb),
        }
    }

    /// 记下「最近一次请求失败」的可读原因（管理面 `last_error`）。
    pub async fn note_last_error(&self, message: impl Into<String>) {
        *self.last_error.write().await = Some(message.into());
    }

    /// 预算 / 并发闸：原子判定并占槽，返回 RAII 许可（drop 自动归还）。`scope` 空串 = WB 既有账本键。
    /// 超限时返回 [`BudgetReason`]，不占槽。
    pub fn budget_try_acquire_scoped(
        &self,
        scope: &str,
        key_id: &str,
        policy: &BudgetPolicy,
    ) -> Result<crate::key_budget::BudgetPermit, buddy_switch_core::modules::pricing::BudgetReason> {
        self.budget.try_acquire_permit(scope, key_id, policy)
    }

    /// 预算 / 并发闸判定（不改水位）。`policy` 由 Key 策略派生。
    pub fn budget_check(&self, key_id: &str, policy: &BudgetPolicy) -> BudgetVerdict {
        self.budget.check(key_id, policy)
    }

    /// 在途 +1（放行后调用）。
    pub fn budget_acquire(&self, key_id: &str) {
        self.budget.acquire(key_id);
    }

    /// 在途 -1（请求结束 / 失败配平用）。
    pub fn budget_release(&self, key_id: &str) {
        self.budget.release(key_id);
    }

    /// 累加一笔美元成本（日账 + 月账），落盘持久化。
    pub fn budget_record_cost(&self, key_id: &str, usd: f64) {
        self.budget.record_cost(key_id, usd);
    }

    /// 读取某把 Key 的预算水位视图（供查询接口 / 前端展示）。
    pub fn budget_snapshot(
        &self,
        key_id: &str,
        policy: &BudgetPolicy,
    ) -> crate::key_budget::BudgetSnapshot {
        self.budget.snapshot(key_id, policy)
    }

    /// 解析请求模型名的档位别名：先读用户 `model_aliases.json`，再用当前目录内真实
    /// 模型名校验目标；目标未收录则原样透传，最后兜底走内置别名表。
    ///
    /// 禁用判断与思考档位在**别名解析之后**才生效，映射不改变既有准入闸。
    pub fn resolve_model_alias(&self, name: &str, region: Region) -> String {
        let aliases =
            crate::model_route::load_aliases_cached(&crate::model_route::alias_config_file());
        let known: HashSet<String> = self
            .catalogs
            .current(region)
            .models
            .iter()
            .map(|model| model.id.clone())
            .collect();
        let known_aliases = crate::model_route::filter_known(&aliases, &known);
        let resolved = crate::model_route::resolve_known(name, &known_aliases, &known);
        if resolved == name {
            crate::model_route::resolve_request_model(name)
        } else {
            resolved
        }
    }

    /// 读取配置快照。
    pub async fn config_snapshot(&self) -> GatewayConfig {
        self.config.read().await.clone()
    }

    /// 某 region 当前生效的账号策略（缺省 `sequential`：粘住一个号、限流才换）。
    pub async fn strategy_for(&self, region: Region) -> AccountStrategy {
        self.strategies
            .read()
            .await
            .get(&region)
            .cloned()
            .unwrap_or_default()
    }

    /// 当前是否处于内容拦截降级期。
    pub async fn degrade_active(&self, now_ms: i64) -> bool {
        self.degrade.read().await.active(now_ms)
    }

    /// 尝试开启降级期；返回 `true` 表示本次开启了（已在期内则 `false`，不续期）。
    pub async fn trip_degrade(&self, now_ms: i64) -> bool {
        self.degrade.write().await.trigger(now_ms)
    }

    /// 本次请求的出站改写选项（配置 + 生效提示词）。
    pub async fn outbound_options(&self) -> crate::outbound::OutboundOptions {
        let config = self.config_snapshot().await;
        crate::outbound::OutboundOptions {
            sanitize_fingerprints: config.sanitize_fingerprints,
            prompt: self.prompt.read().await.clone(),
        }
    }

    /// 把池状态落盘（失败只记录，不影响请求链路）。
    pub async fn persist_pool(&self) {
        let mut pool = self.pool.write().await;
        if let Err(error) = pool.flush_if_dirty(&gateway_state_file()) {
            eprintln!("[gateway] 账号池状态落盘失败: {error}");
        }
    }
}

/// 仅供 `PromptMode` 解析引用，避免在 `state.rs` 顶层额外引入类型名。
use crate::outbound::PromptMode as PromptMode_;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn keys_of(value: &serde_json::Value) -> BTreeSet<&str> {
        value
            .as_object()
            .expect("serialized value must be an object")
            .keys()
            .map(String::as_str)
            .collect()
    }

    /// 上游客户端**默认直连**（`upstream_via_proxy == false`）。
    ///
    /// 阳性对照：把 `Default` 里的值改回 `true` ⇒ 本用例必红。这条默认值是有意为之：
    /// `reqwest` 不带 `.no_proxy()` 会读 `HTTPS_PROXY`，而该变量常以 User 作用域残留，
    /// 导致「只有开着代理才能用」（实测 `www.workbuddy.ai` 直连可用、经本地代理被掐断）。
    #[test]
    fn upstream_client_defaults_to_direct_connection() {
        let config = GatewayConfig::default();
        assert!(
            !config.upstream_via_proxy,
            "上游默认必须直连，否则会重新被 HTTPS_PROXY 劫持"
        );
        // 反序列化缺该键时也必须是直连（旧配置文件里没有这个键）。
        let parsed: GatewayConfig =
            serde_json::from_str(r#"{"enabled":true,"port":57891}"#).expect("deserialize");
        assert!(!parsed.upstream_via_proxy, "旧配置缺键 ⇒ 默认直连");
        // camelCase 别名必须被接受（前端某些路径会发 camelCase）。
        let aliased: GatewayConfig =
            serde_json::from_str(r#"{"upstreamViaProxy":true}"#).expect("deserialize alias");
        assert!(aliased.upstream_via_proxy, "必须接受 camelCase 别名");
    }

    #[test]
    fn gateway_status_view_serializes_with_pinned_snake_case_contract() {
        let config = GatewayConfig {
            enabled: true,
            bind_addr: "0.0.0.0".to_string(),
            port: 12345,
            allow_non_loopback: true,
            ..GatewayConfig::default()
        };
        let mut view = GatewayStatusView::from(&config);
        view.running = true;
        view.addr = Some("0.0.0.0:12345".to_string());
        view.version = "9.9.9".to_string();

        let value = serde_json::to_value(&view).expect("serialize status view");
        let expected: BTreeSet<&str> = [
            "enabled",
            "running",
            "addr",
            "base_url",
            "bind_addr",
            "port",
            "allow_non_loopback",
            "allow_ips",
            "version",
            // 账号池视图（与 Trae 侧 `trae_gateway_status` 的 pool/accounts/diagnose 对位）。
            "pools",
            "accounts",
            "diagnose",
            "last_error",
        ]
        .into_iter()
        .collect();
        // 精确匹配：多一个少一个都会失败，防止契约再次漂移。
        assert_eq!(
            keys_of(&value),
            expected,
            "gateway_status key set must be pinned"
        );

        // 「某域一个账号都没有」是正常状态，`pools` 的两个键必须**恒定存在**，
        // 否则前端会把「空池」显示成「未知」。
        let pools = value["pools"].as_object().expect("pools 对象");
        assert_eq!(keys_of(&value["pools"]), BTreeSet::from(["cn", "global"]));
        assert_eq!(pools["cn"]["total"], 0);

        // 不得再出现 camelCase 键（此前手工拼装的风格）。
        assert!(!value.as_object().unwrap().contains_key("baseUrl"));
        assert!(!value.as_object().unwrap().contains_key("bindAddr"));
        assert!(!value.as_object().unwrap().contains_key("allowNonLoopback"));

        // 值必须来自配置 / 运行时。
        assert_eq!(value["enabled"], true);
        assert_eq!(value["running"], true);
        assert_eq!(value["addr"], "0.0.0.0:12345");
        assert_eq!(value["base_url"], "http://0.0.0.0:12345");
        assert_eq!(value["bind_addr"], "0.0.0.0");
        assert_eq!(value["port"], 12345);
        assert_eq!(value["allow_non_loopback"], true);
        assert_eq!(value["version"], "9.9.9");
    }

    #[test]
    fn gateway_status_view_from_config_populates_config_derived_fields() {
        let config = GatewayConfig {
            enabled: true,
            bind_addr: "127.0.0.1".to_string(),
            port: 57891,
            allow_non_loopback: false,
            ..GatewayConfig::default()
        };
        let view = GatewayStatusView::from(&config);
        assert_eq!(view.base_url, "http://127.0.0.1:57891");
        assert_eq!(view.bind_addr, "127.0.0.1");
        assert_eq!(view.port, 57891);
        assert!(view.enabled);
        assert!(!view.allow_non_loopback);
        // 运行时字段保持默认，由调用方补充。
        assert!(!view.running);
        assert_eq!(view.addr, None);
        assert_eq!(view.version, "");
    }

    /// 池视图由 [`GatewayStatusView::fill_pool`] 填入：`pools` 按域分家、`accounts`
    /// 逐账号带 `realm`、`diagnose` 逐账号一行。
    ///
    /// ⚠️ 这里**只测 `fill_pool`（纯读）**：`sync_pool_with_accounts` 会读本机账号库
    /// （无入参的全局路径函数），在本进程并行跑的 lib 单测里必然读到**真实数据**，
    /// 断言只能写成「≥ 0 条」这种不痛不痒的形式 —— 那还不如不写。
    #[test]
    fn fill_pool_splits_counts_by_realm_and_tags_every_account() {
        let mut pool = Pool::new(PoolConfig::default());
        pool.upsert("cn-1", Some(RealmTag::Cn), "CN 一号");
        pool.upsert("g-1", Some(RealmTag::Global), "国际一号");
        pool.set_credits("cn-1", 7, 0);
        pool.mark_credits_refreshed("cn-1", 1_000);

        let mut view = GatewayStatusView::default();
        view.fill_pool(&pool, 1_000);

        assert_eq!(view.pools["cn"].total, 1);
        assert_eq!(view.pools["global"].total, 1);
        assert_eq!(view.pools["cn"].total_credits, 7.0);
        assert_eq!(
            view.accounts.len(),
            2,
            "两个域的账号都给出，由前端按 realm 过滤"
        );
        assert_eq!(view.diagnose.len(), 2);

        let realms: BTreeSet<&str> = view
            .accounts
            .iter()
            .map(|item| item["realm"].as_str().unwrap_or(""))
            .collect();
        assert_eq!(realms, BTreeSet::from(["cn", "global"]));
    }

    #[test]
    fn gateway_config_serializes_with_snake_case_keys() {
        let value = serde_json::to_value(GatewayConfig::default()).expect("serialize config");
        let expected: BTreeSet<&str> = [
            "enabled",
            "bind_addr",
            "port",
            "allow_non_loopback",
            "allow_ips",
            "log_keep",
            "log_bodies",
            "per_key_rate_limit",
            "max_rotate",
            "auto_failover",
            "sanitize_fingerprints",
            "prompt_mode",
            "prompt_file",
            "sticky_ttl_ms",
            "route_log_keep",
            "pool",
            "allow_model_region_prefix",
            "max_body_mb",
            "max_context",
            // 按模型默认思考档（issue：Qoder/WB 思考档位可配）
            "model_efforts",
            // 上游是否走系统代理（默认 false = 直连，见字段文档）
            "upstream_via_proxy",
            // WS-28：企业 CA 自定义根证书 PEM 路径（可选，见字段文档）
            "upstream_ca_path",
        ]
        .into_iter()
        .collect();
        assert_eq!(keys_of(&value), expected);
    }

    #[test]
    fn gateway_config_deserializes_missing_fields_to_default() {
        let config: GatewayConfig = serde_json::from_str("{}").expect("empty config must parse");
        let default = GatewayConfig::default();
        assert_eq!(config.enabled, default.enabled);
        assert_eq!(config.bind_addr, default.bind_addr);
        assert_eq!(config.port, default.port);
        assert_eq!(config.allow_non_loopback, default.allow_non_loopback);
        assert_eq!(config.log_keep, default.log_keep);
        assert_eq!(config.log_bodies, default.log_bodies);
        assert_eq!(config.per_key_rate_limit, default.per_key_rate_limit);
    }

    #[test]
    fn gateway_config_accepts_camel_case_aliases() {
        let config: GatewayConfig = serde_json::from_str(
            r#"{
                "enabled": true,
                "bindAddr": "0.0.0.0",
                "port": 60000,
                "allowNonLoopback": true,
                "logKeep": 10,
                "logBodies": true,
                "perKeyRateLimit": 5
            }"#,
        )
        .expect("camelCase aliases must deserialize");
        assert!(config.enabled);
        assert_eq!(config.bind_addr, "0.0.0.0");
        assert_eq!(config.port, 60000);
        assert!(config.allow_non_loopback);
        assert_eq!(config.log_keep, 10);
        assert!(config.log_bodies);
        assert_eq!(config.per_key_rate_limit, Some(5));
    }

    /// 移除 `dual_port` 后，**老配置文件仍必须能加载**。
    ///
    /// 这是「删字段会不会让升级用户炸掉」的直接证据：serde 默认忽略未知字段，
    /// 因此老配置里的 `dualPort` / `dual_port` 只是被丢掉，不会反序列化失败。
    /// 若有人给 `GatewayConfig` 加上 `deny_unknown_fields`，本用例立刻变红。
    #[test]
    fn legacy_dual_port_key_is_ignored_not_rejected() {
        for body in [
            r#"{"port":60000,"dualPort":true}"#,
            r#"{"port":60000,"dual_port":true}"#,
        ] {
            let config: GatewayConfig = serde_json::from_str(body)
                .unwrap_or_else(|e| panic!("老配置必须能加载 {body}: {e}"));
            assert_eq!(config.port, 60000, "其余字段不受影响");
        }
        // 序列化出口也不得再出现该键（契约测试另行钉死键集合）
        let value = serde_json::to_value(GatewayConfig::default()).expect("serialize config");
        assert!(
            value.get("dual_port").is_none(),
            "已移除的字段不得重新出现在序列化出口"
        );
    }

    #[test]
    fn gateway_config_round_trips_through_snake_case_json() {
        let config = GatewayConfig {
            enabled: true,
            bind_addr: "127.0.0.1".to_string(),
            port: 1234,
            log_keep: 7,
            per_key_rate_limit: Some(3),
            ..GatewayConfig::default()
        };
        let text = serde_json::to_string(&config).expect("serialize");
        let back: GatewayConfig = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(back.enabled, config.enabled);
        assert_eq!(back.bind_addr, config.bind_addr);
        assert_eq!(back.port, config.port);
        assert_eq!(back.log_keep, config.log_keep);
        assert_eq!(back.per_key_rate_limit, config.per_key_rate_limit);
    }

    /// 预算门禁单测一律用**临时目录**的 [`BudgetStore`]，不落真实 home；
    /// 避免测试把花费水位写进用户 `~/.buddy-switch/key_budgets.json`。
    fn test_budget_store() -> crate::key_budget::BudgetStore {
        let dir = std::env::temp_dir().join(format!("state-budget-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp budget dir");
        crate::key_budget::BudgetStore::new(dir.join("key_budgets.json"))
    }

    #[test]
    fn budget_gate_blocks_daily_budget_exceeded() {
        let store = test_budget_store();
        store.record_cost("k1", 6.0);
        let policy = BudgetPolicy {
            windows: Vec::new(),
            daily_usd: Some(5.0),
            monthly_usd: None,
            max_concurrency: None,
        };
        assert_eq!(
            store.check("k1", &policy),
            BudgetVerdict::Exceeded(BudgetReason::DailyBudget)
        );
    }

    #[test]
    fn budget_gate_blocks_monthly_budget_exceeded() {
        let store = test_budget_store();
        store.record_cost("k2", 100.0);
        let policy = BudgetPolicy {
            windows: Vec::new(),
            daily_usd: None,
            monthly_usd: Some(100.0),
            max_concurrency: None,
        };
        assert_eq!(
            store.check("k2", &policy),
            BudgetVerdict::Exceeded(BudgetReason::MonthlyBudget)
        );
    }

    #[test]
    fn budget_gate_blocks_concurrency_after_limit_and_reopens_on_release() {
        let store = test_budget_store();
        let policy = BudgetPolicy {
            windows: Vec::new(),
            daily_usd: None,
            monthly_usd: None,
            max_concurrency: Some(2),
        };
        store.acquire("k3");
        store.acquire("k3");
        assert_eq!(
            store.check("k3", &policy),
            BudgetVerdict::Exceeded(BudgetReason::Concurrency)
        );
        store.release("k3");
        assert_eq!(store.check("k3", &policy), BudgetVerdict::Ok);
    }

    #[test]
    fn budget_gate_unlimited_policy_never_blocks() {
        let store = test_budget_store();
        store.record_cost("k4", f64::MAX);
        for _ in 0..32 {
            store.acquire("k4");
        }
        assert_eq!(
            store.check("k4", &BudgetPolicy::default()),
            BudgetVerdict::Ok
        );
    }

    /// C4 · 镜像请求闭环：trae 作用域记一笔 USD ⇒ 快照花费 > 0；超日账被闸拦截；
    /// qoder 同名键作用域隔离不串账（与三镜像状态访问器同一套 scoped 方法）。
    #[test]
    fn mirror_scoped_request_records_cost_and_blocks_over_daily_limit() {
        let store = test_budget_store();
        let policy = BudgetPolicy {
            windows: Vec::new(),
            daily_usd: Some(5.0),
            monthly_usd: None,
            max_concurrency: None,
        };
        // 一次镜像请求计费。
        store.record_cost_scoped("trae", "k1", 2.0);
        let snap = store.snapshot_scoped("trae", "k1", &policy);
        assert!(snap.spent_today > 0.0, "镜像键计费后快照花费必须 > 0");
        // 作用域隔离：qoder 同名键仍为空账。
        assert_eq!(
            store.snapshot_scoped("qoder", "k1", &policy).spent_today,
            0.0
        );
        // 再记 6.0 ⇒ 累计 8.0 ≥ 5.0，日账闸门拒绝。
        store.record_cost_scoped("trae", "k1", 6.0);
        assert_eq!(
            store.check_scoped("trae", "k1", &policy),
            BudgetVerdict::Exceeded(BudgetReason::DailyBudget)
        );
    }

    /// C4 · 共享预算 / 价格表是进程内同一 `Arc` 句柄：四条产品线不各持内存副本。
    #[test]
    fn shared_budget_and_prices_are_process_singletons() {
        assert!(Arc::ptr_eq(&shared_budget(), &shared_budget()));
        assert!(Arc::ptr_eq(&shared_prices(), &shared_prices()));
    }

    fn test_price_entry(model: &str, input: f64, output: f64, cached: f64) -> PriceEntry {
        PriceEntry {
            model: model.to_string(),
            input_per_mtok: input,
            output_per_mtok: output,
            cached_per_mtok: cached,
            free: false,
            context_window: None,
            source: "user".to_string(),
        }
    }

    #[test]
    fn price_table_rejects_empty_model_and_negative_price() {
        assert!(validate_price_entries(&[test_price_entry("  ", 1.0, 2.0, 0.5)]).is_err());
        assert!(validate_price_entries(&[test_price_entry("m", -1.0, 2.0, 0.5)]).is_err());
        assert!(validate_price_entries(&[test_price_entry("m", 1.0, 2.0, 0.5)]).is_ok());
    }

    /// C4 · 保存即热更新：替换内存表后，后续成本估算按新价；未收录模型仍按 0（不臆造）。
    #[test]
    fn shared_prices_hot_reload_recomputes_cost_after_replace() {
        let prices = SharedPrices::from_entries(vec![test_price_entry("m", 2.0, 8.0, 0.5)]);
        // 1M 输入 @ 2.0 / Mtok = 2.0 USD。
        assert!((prices.cost_usd("m", 1_000_000, 0, 0) - 2.0).abs() < 1e-9);
        prices.replace(vec![test_price_entry("m", 4.0, 16.0, 1.0)]);
        assert!((prices.cost_usd("m", 1_000_000, 0, 0) - 4.0).abs() < 1e-9);
        assert_eq!(prices.cost_usd("nope", 1_000_000, 1_000_000, 0), 0.0);
    }

    fn temp_v4_path(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-gw-v4-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("v4-policies.json")
    }

    fn write_v4_policies(path: &std::path::Path, body: &serde_json::Value) {
        std::fs::write(path, serde_json::to_vec(body).unwrap()).unwrap();
    }

    #[test]
    fn v4_overrides_unknown_model_zero_when_file_absent() {
        let path = temp_v4_path("absent");
        let prices = SharedPrices::from_entries_with_v4(vec![], path);
        assert_eq!(prices.cost_usd("unknown-model", 1_000_000, 0, 0), 0.0);
    }

    #[test]
    fn v4_overrides_beat_price_table_and_match_case_insensitive() {
        let path = temp_v4_path("precedence");
        write_v4_policies(
            &path,
            &serde_json::json!({
                "pricing": { "modelOverrides": {
                    "  custom-model  ": { "inputPer1M": 9.99, "outputPer1M": 20.0, "cachedPer1M": 1.0 }
                }}
            }),
        );
        // price_table 层同名条目低价；v4 必须压过。
        let prices = SharedPrices::from_entries_with_v4(
            vec![test_price_entry("custom-model", 1.0, 1.0, 0.0)],
            path,
        );
        // 1M 输入 @9.99 + 1M 输出 @20 = 29.99。
        let cost = prices.cost_usd("CUSTOM-MODEL", 1_000_000, 1_000_000, 0);
        assert!((cost - 29.99).abs() < 1e-6, "实际 {cost}");
        // trim + 小写命中。
        let cost2 = prices.cost_usd("  custom-model  ", 1_000_000, 0, 0);
        assert!((cost2 - 9.99).abs() < 1e-6, "实际 {cost2}");
    }

    #[test]
    fn v4_overrides_hot_reload_after_file_rewrite() {
        let path = temp_v4_path("hot");
        write_v4_policies(
            &path,
            &serde_json::json!({
                "pricing": {"modelOverrides": {"hot-model": {"inputPer1M": 1.0, "outputPer1M": 0.0}}}
            }),
        );
        let prices = SharedPrices::from_entries_with_v4(vec![], path.clone());
        assert!((prices.cost_usd("hot-model", 1_000_000, 0, 0) - 1.0).abs() < 1e-9);
        // 改写为不同长度的新价（len 变化保证签名失效；同实例下一次 cost_usd 立即按新价）。
        write_v4_policies(
            &path,
            &serde_json::json!({
                "pricing": {"modelOverrides": {"hot-model": {"inputPer1M": 12.5, "outputPer1M": 0.0}}}
            }),
        );
        let cost = prices.cost_usd("hot-model", 1_000_000, 0, 0);
        assert!((cost - 12.5).abs() < 1e-9, "改写后必须按新价，实际 {cost}");
    }

    #[test]
    fn v4_overrides_drop_invalid_entries() {
        let path = temp_v4_path("invalid");
        write_v4_policies(
            &path,
            &serde_json::json!({
                "pricing": {"modelOverrides": {
                    "bad-negative": {"inputPer1M": -1.0, "outputPer1M": 1.0},
                    "bad-missing": {"outputPer1M": 1.0},
                    "bad-type": {"inputPer1M": "x", "outputPer1M": 1.0},
                    "good": {"inputPer1M": 2.0, "outputPer1M": 4.0}
                }}
            }),
        );
        let prices = SharedPrices::from_entries_with_v4(vec![], path);
        // good: 1M 输入 @2 + 1M 输出 @4 = 6。
        assert!((prices.cost_usd("good", 1_000_000, 1_000_000, 0) - 6.0).abs() < 1e-9);
        assert_eq!(prices.cost_usd("bad-negative", 1_000_000, 0, 0), 0.0);
        assert_eq!(prices.cost_usd("bad-missing", 1_000_000, 0, 0), 0.0);
        assert_eq!(prices.cost_usd("bad-type", 1_000_000, 0, 0), 0.0);
    }

    #[test]
    fn v4_overrides_tiers_select_by_input_and_keep_cache_write() {
        let path = temp_v4_path("tiers");
        write_v4_policies(
            &path,
            &serde_json::json!({
                "pricing": { "modelOverrides": {
                    "tier-gw": {
                        "inputPer1M": 1.0, "outputPer1M": 2.0, "cachedPer1M": 0.5,
                        "cacheWritePer1M": 0.1,
                        "tiers": [
                            {"aboveInputTokens": 1000, "inputPer1M": 3.0, "outputPer1M": 4.0,
                             "cachedPer1M": 1.0, "cacheWritePer1M": 0.2},
                            {"aboveInputTokens": 10000, "inputPer1M": 5.0, "outputPer1M": 6.0,
                             "cachedPer1M": 2.0, "cacheWritePer1M": 0.3}
                        ]
                    }
                }}
            }),
        );
        let prices = SharedPrices::from_entries_with_v4(vec![], path.clone());
        // input=500 无档命中 → 顶层价（cached=0）：500*1 + 1000*2 = 0.0025。
        let low = prices.cost_usd("tier-gw", 500, 1000, 0);
        assert!((low - 0.0025).abs() < 1e-9, "low={low}");
        // input=1500 命中 1000 档：1500*3 + 1000*4 = 0.0085。
        let mid = prices.cost_usd("tier-gw", 1500, 1000, 0);
        assert!((mid - 0.0085).abs() < 1e-9, "mid={mid}");
        // input=20000 命中最高 10000 档：20000*5 + 1000*6 = 0.106。
        let high = prices.cost_usd("tier-gw", 20000, 1000, 0);
        assert!((high - 0.106).abs() < 1e-9, "high={high}");
        // cached 读拆分：input=1500/cached=500 命中 1000 档，uncached=1000@3 + cached=500@1 + output@4。
        let with_cached = prices.cost_usd("tier-gw", 1500, 1000, 500);
        assert!((with_cached - 0.0075).abs() < 1e-9, "with_cached={with_cached}");
        // cacheWrite 与 tiers 被解析保留（网关四参无 cache_creation 源，故不计费但字段不丢）。
        let loaded = load_v4_model_overrides(&path);
        assert_eq!(loaded.len(), 1);
        let entry = &loaded[0];
        assert!((entry.cache_write - 0.1).abs() < 1e-12);
        assert_eq!(entry.tiers.len(), 2);
        assert!((entry.tiers[0].cache_write - 0.2).abs() < 1e-12);
        assert!((entry.tiers[1].cache_write - 0.3).abs() < 1e-12);
    }

    #[test]
    fn v4_overrides_tiers_hot_reload_after_rewrite() {
        let path = temp_v4_path("tiers-hot");
        let before = serde_json::json!({
            "pricing": {"modelOverrides": {
                "tier-hot": {"inputPer1M": 1.0, "outputPer1M": 0.0,
                    "tiers": [{"aboveInputTokens": 1000, "inputPer1M": 3.0, "outputPer1M": 0.0}]}
            }}
        });
        // 改写前后等长（1.0 → 9.0）：只有内容指纹能识别，`(mtime, len)` 在时钟粒度内会漏读。
        let after = serde_json::json!({
            "pricing": {"modelOverrides": {
                "tier-hot": {"inputPer1M": 1.0, "outputPer1M": 0.0,
                    "tiers": [{"aboveInputTokens": 1000, "inputPer1M": 9.0, "outputPer1M": 0.0}]}
            }}
        });
        assert_eq!(
            serde_json::to_vec(&before).unwrap().len(),
            serde_json::to_vec(&after).unwrap().len(),
            "本用例必须等长改写，才能覆盖同 mtime 粒度下的热更新"
        );
        write_v4_policies(&path, &before);
        let prices = SharedPrices::from_entries_with_v4(vec![], path.clone());
        assert!((prices.cost_usd("tier-hot", 1500, 0, 0) - 0.0045).abs() < 1e-9);
        // 改写档位单价（内容变化触发签名失效），同实例立即按新档计价 —— 不等时钟、不 sleep。
        write_v4_policies(&path, &after);
        let cost = prices.cost_usd("tier-hot", 1500, 0, 0);
        assert!((cost - 0.0135).abs() < 1e-9, "改写后必须按新档，实际 {cost}");
    }
}
