//! 直连上游取 Trae 模型清单（issue #173）。

//!
//! ## 为什么需要第二条来源
//!
//! [`super::model_list`] 读的是客户端 `state.vscdb` —— 零网络、零鉴权，但它有个
//! 结构性前提：**客户端得先启动并登录过**。headless / Docker 部署（issue #62）里没有
//! 客户端，清单永远是 `missing`，只能退回内置兜底表（模型一多就过时）。
//!
//! issue #173 的取证证明存在一条**普通 HTTPS POST**：
//!
//! ```text
//! POST https://api5-normal.mchost.guru/api/ide/v1/batch_get_detail_param
//! body: {"functions":["chat_v3"]}
//! → HTTP 200，function_configs[0].config_info_list 共 59 条（38 条对用户可见）
//! ```
//!
//! 报错极具误导性：缺请求头时回 `{"error_code":2001,"error_message":"Config detail for
//! function: chat_v3 not found"}` —— 说的是「function 不存在」，而不是「缺头」。
//! 本模块的文件头把这条写下来，免得下一个人再走一遍。
//!
//! ## 三条口径红线
//!
//! 1. **opt-in**：这是**用账号 JWT 打 IDE 接口**。本仓对「替用户花上游成本」的默认
//!    一律是关（对照 `credit-refresh-pref` 的「打上游默认关」）。⇒ 只有用户**显式点**
//!    才发请求（见 [`refresh`]），不做后台轮询、不在渲染路径上打网络。
//! 2. **失败静默回落**：拿不到就回到客户端缓存 / 内置兜底，**不把「上游没回」当成
//!    「没有模型」**。缓存只是**优先**，不是唯一来源。
//! 3. **不冒充能力**：`batch_get_detail_param` 的可见条目里 `is_vl` **实测全为空**
//!    （issue #173）⇒ 图片能力**只能**来自客户端缓存或内置表。本模块**不得**用它推
//!    `multimodal`，否则就是拿「没声明」当「不支持」。同理 `display_config.max_mode`
//!    是 Max Mode 的支持声明，不是图片能力。
//!
//! ## 版本闸门（会过期的东西）
//!
//! `x-ide-version` / `x-ide-version-code` 是有**闸门作用**的：旧值会回
//! `4001 config item is empty`。它们来自抓包时的客户端版本（`3.4.4` / `20260924`），
//! 客户端升级后本路径**会失效** —— 失效时静默回落到客户端缓存，不会影响任何已有功能。
//! 更新方式：取一份新的客户端包，看 `resources/app/package.json` 里的版本与
//! `x-ide-version-code` 对应的构建号，再改这两个常量（有回归测试钉死取值，改了会红）。

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::modules::trae::account;
use crate::modules::trae::device;
use crate::modules::trae::jwt;
use crate::modules::trae::model_list::{
    parse_context_window_tokens, ClientModel, ClientModelGroup, ThinkingSupport,
};
use crate::modules::trae::paths;
use crate::modules::trae::variant::TraeVariant;
use crate::modules::trae::{store, versions, TRAE_OAUTH_APP_ID};

/// 清单来源：直连上游。界面按它选文案（与 [`super::model_list::SOURCE_CLIENT_CACHE`] 区分）。
pub const SOURCE_UPSTREAM: &str = "upstream";

/// 上游 IDE 服务基址（**仅国内版实测可用**）。
///
/// ⚠️ 国际版（`api.trae.ai` 那条线）**没有实测证据**能走同一个路径 —— 实测过的只有
/// CN 抓包。因此 [`is_supported`] 只对国内版放行，国际版回落客户端缓存并给出原因，
/// **不猜一个域名**（猜错就是把账号 JWT 发给一个陌生主机）。
const IDE_BASE_CN: &str = "https://api5-normal.mchost.guru";

/// 取 function 配置明细的路径（逐字照抄抓包）。
const DETAIL_PARAM_PATH: &str = "/api/ide/v1/batch_get_detail_param";

/// 缓存文件名（放在 `~/.buddy-switch/trae/` 下，按变体分家）。
const CACHE_FILE: &str = "model_list_upstream.json";

/// 缓存新鲜期默认值：6 小时（**改造前原值，保持不变**）。
///
/// 上游清单一天也变不了几次，但**过期不等于不能用** —— 超过这个时长后
/// [`super::model_list`] 会**优先读客户端缓存**（更新的那份），只有当客户端也读不到时
/// 才拿这份过期的顶上（并在 `note` 里注明是哪天抓的）。
///
/// ★ issue #154 B02：插件是 5 分钟，但本仓**从未真机对照**过直连清单的新鲜度，
/// 故**不顺手改默认**；需要调整走环境变量 [`ENV_MODEL_LIST_TTL_MS`]。
const DEFAULT_CACHE_TTL_MS: i64 = 6 * 3600 * 1000;

/// 直连清单缓存 TTL 环境变量（毫秒）。
///
/// `0` / 空 / 纯空白 / 非法 / 负数 ⇒ 回落 [`DEFAULT_CACHE_TTL_MS`]（`0` 视为「未配置」，
/// **不**表示永不过期，避免写错环境变量导致缓存永不刷新）。
pub const ENV_MODEL_LIST_TTL_MS: &str = "BUDDY_SWITCH_TRAE_MODEL_LIST_TTL_MS";

/// 解析 TTL 环境变量：空 / 空白 / 非正整数 / 非法 ⇒ 回落 `default`。
fn parse_ttl_ms(raw: Option<&str>, default: i64) -> i64 {
    let Some(text) = raw.map(str::trim).filter(|text| !text.is_empty()) else {
        return default;
    };
    match text.parse::<i64>() {
        Ok(value) if value > 0 => value,
        _ => default,
    }
}

/// 本次生效的直连清单缓存 TTL（可被 [`ENV_MODEL_LIST_TTL_MS`] 覆盖，默认 6h）。
fn cache_ttl_ms() -> i64 {
    parse_ttl_ms(
        std::env::var(ENV_MODEL_LIST_TTL_MS).ok().as_deref(),
        DEFAULT_CACHE_TTL_MS,
    )
}

// 抓包时的 IDE 版本 / 版本码（**闸门**，见模块头）。
// ★ issue #154 C03：字面量单点定义在 `super::versions`；真正发请求时用
//   `versions::list_ide_version()` / `versions::list_ide_version_code()`（可被环境变量覆盖）。

/// 一次 `batch_get_detail_param` 要问的**全部 function**（★ issue #154 B02）。
///
/// 来源：审计 `docs/history/trae-plugin-audit-2026-12-07.md` §B02 与本机 5 个清单键的
/// 实测分组（审计 §2 表，194–195 行）：
/// - IDE 下划线键：`builder / builder_v3 / chat_v3 / code_reviewer / code_review_summary /
///   refactor / solo_agent`；
/// - SOLO 冒号键：`solo_work_lite / solo_coder / solo_agent_lite / solo_work_remote /
///   solo_design_lite / solo_design_remote / agent`。
///
/// 去重后正好 **14 个**（`solo_agent` 两键都有，只列一次）。
///
/// **顺序即请求 / 聚合顺序**：先 IDE 后 SOLO，稳定可测（见
/// `functions_list_is_pinned_to_audit_set`）。网关 `trae::catalog` 复用同一份，避免两处漂移。
pub const TRAE_DETAIL_FUNCTIONS: &[&str] = &[
    "builder",
    "builder_v3",
    "chat_v3",
    "code_reviewer",
    "code_review_summary",
    "refactor",
    "solo_agent",
    "solo_work_lite",
    "solo_coder",
    "solo_agent_lite",
    "solo_work_remote",
    "solo_design_lite",
    "solo_design_remote",
    "agent",
];

/// 不是「模型」的配置项：摘要是节点功能、fast_apply 是补丁生成、标题生成与输入优化同理。
///
/// 上游把它们和模型放在同一个 `config_info_list` 里（同一份 function 配置），
/// 不过滤就会在模型下拉里出现 `summary` 这种**根本不是模型**的条目。
const INTERNAL_CONFIGS: [&str; 4] = [
    "summary",
    "fast_apply",
    "title_generation",
    "input_optimization",
];

/// Trae web billing endpoint. Unlike the IDE capability endpoint, every model
/// carries `consumption_rate`, time-window discounts, and free campaigns.
const WEB_MODELS_BASE_CN: &str = "https://www.trae.cn";
const WEB_MODELS_PATH: &str = "/api/remote/v1/models";
const WEB_BILLING_FUNCTIONS: [&str; 4] = [
    "solo_agent_remote",
    "solo_work_remote",
    "solo_design_remote",
    "solo_agent",
];

fn billing_catalog_from_response(response: &Value) -> BTreeMap<String, ClientModel> {
    let items = response
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| response.as_array());
    let Some(items) = items else {
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    for item in items {
        let Some(name) = item
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        let features = item
            .get("features")
            .and_then(Value::as_str)
            .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
            .or_else(|| item.get("features").cloned());
        if let Some(mut billing) =
            crate::modules::trae::model_list::parse_billing_features(features.as_ref())
        {
            billing.name = name.to_string();
            billing.display_name = item
                .get("display_name")
                .and_then(Value::as_str)
                .unwrap_or(name)
                .to_string();
            out.insert(name.to_string(), billing);
        }
    }
    out
}

async fn fetch_web_billing_catalog(
    jwt_value: &str,
) -> Result<BTreeMap<String, ClientModel>, String> {
    let url = format!(
        "{WEB_MODELS_BASE_CN}{WEB_MODELS_PATH}?functions={}&show_custom_model=true",
        WEB_BILLING_FUNCTIONS.join(",")
    );
    let request = crate::modules::trae::credits::trae_http_client()
        .get(url)
        .header("authorization", jwt::authorization_header(jwt_value))
        .header("accept", "application/json")
        .header("user-agent", "TraeClient/TTNet");
    let response = request.send().await.map_err(|error| {
        let app = crate::modules::net::transport_error(&error);
        format!("连接网页计费清单失败: {}", app.text())
    })?;
    let status = response.status().as_u16();
    let text = response.text().await.unwrap_or_default();
    if status != 200 {
        return Err(format!(
            "网页计费清单返回 HTTP {status}: {}",
            truncate(&text, 200)
        ));
    }
    let parsed: Value = serde_json::from_str(&text)
        .map_err(|_| format!("网页计费清单非 JSON: {}", truncate(&text, 200)))?;
    let catalog = billing_catalog_from_response(&parsed);
    if catalog.is_empty() {
        return Err("网页计费清单没有可识别模型".to_string());
    }
    Ok(catalog)
}

fn merge_billing_catalog(models: &mut [ClientModel], billing: BTreeMap<String, ClientModel>) {
    for model in models {
        let Some(rate) = billing.get(&model.name).or_else(|| {
            billing
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(&model.name))
                .map(|(_, model)| model)
        }) else {
            continue;
        };
        model.credits_rate = rate.credits_rate;
        model.discount_rate = rate.discount_rate;
        model.discount_before_rate = rate.discount_before_rate;
        model.discount_percent = rate.discount_percent;
        model.discount_time_windows = rate.discount_time_windows.clone();
        model.discount_time_zone = rate.discount_time_zone.clone();
        model.free_campaign = rate.free_campaign;
        model.free_activity_id = rate.free_activity_id.clone();
    }
}
/// 该变体是否支持直连（当前只有国内版有实测证据）。
pub fn is_supported(variant: TraeVariant) -> bool {
    matches!(
        variant.region(),
        crate::modules::trae::region::TraeRegion::Cn
    )
}

/// 缓存文件路径（按变体分家：两条产品线的清单本来就不同）。
pub fn cache_file_for(variant: TraeVariant) -> PathBuf {
    paths::trae_dir().join(format!(
        "{}_{}.json",
        CACHE_FILE.trim_end_matches(".json"),
        variant.as_str()
    ))
}

/// Billing failures remain visible beside a successful capability catalog.
///
/// The two upstream endpoints own different data. A billing outage must not
/// turn a valid capability list into an empty "missing" response, but the UI
/// still needs an explicit reason when rates could not be merged.
static BILLING_WARNINGS: OnceLock<std::sync::Mutex<BTreeMap<String, Arc<str>>>> = OnceLock::new();

fn billing_warning_slot() -> &'static std::sync::Mutex<BTreeMap<String, Arc<str>>> {
    BILLING_WARNINGS.get_or_init(|| std::sync::Mutex::new(BTreeMap::new()))
}

fn set_billing_warning(variant: TraeVariant, warning: Option<String>) {
    let Ok(mut warnings) = billing_warning_slot().lock() else {
        return;
    };
    match warning {
        Some(warning) => {
            warnings.insert(variant.as_str().to_string(), Arc::<str>::from(warning));
        }
        None => {
            warnings.remove(variant.as_str());
        }
    }
}

/// Warning for a successful capability fetch whose billing merge failed.
pub fn billing_warning(variant: TraeVariant) -> Option<String> {
    billing_warning_slot().lock().ok().and_then(|warnings| {
        warnings
            .get(variant.as_str())
            .map(|warning| warning.to_string())
    })
}

/// ★ issue #154 B02：本次直连抓取「没读到可用模型、沿用了上一份缓存」的显式说明。
///
/// 与 [`billing_warning`] 同机制（进程内、按变体），但语义不同：空列表保留旧缓存不是
/// 失败，却必须在管理面 `note` 里可见（红线：默认行为不得静默）。由 `refresh` 在
/// 「上游返回空但本地有旧缓存」时写入，`model_list` 组装 `ClientModelList.note` 时读出。
static FETCH_WARNINGS: OnceLock<std::sync::Mutex<BTreeMap<String, Arc<str>>>> = OnceLock::new();

fn fetch_warning_slot() -> &'static std::sync::Mutex<BTreeMap<String, Arc<str>>> {
    FETCH_WARNINGS.get_or_init(|| std::sync::Mutex::new(BTreeMap::new()))
}

fn set_fetch_warning(variant: TraeVariant, warning: Option<String>) {
    let Ok(mut warnings) = fetch_warning_slot().lock() else {
        return;
    };
    match warning {
        Some(warning) => {
            warnings.insert(variant.as_str().to_string(), Arc::<str>::from(warning));
        }
        None => {
            warnings.remove(variant.as_str());
        }
    }
}

/// 本次抓取沿用旧缓存的说明（`None` = 本次抓到了新数据 / 从未抓取）。
pub fn fetch_warning(variant: TraeVariant) -> Option<String> {
    fetch_warning_slot().lock().ok().and_then(|warnings| {
        warnings
            .get(variant.as_str())
            .map(|warning| warning.to_string())
    })
}

/// 落盘的缓存：**原文照存**，读的时候再解析。
///
/// 为什么不存解析结果：`ClientModel` 的字段会随版本增删，存成结构体后旧缓存会在
/// 新版本里变成「字段全 None」的僵尸数据；存原文则解析规则一改就自动生效。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CacheFile {
    fetched_at_ms: i64,
    #[serde(default)]
    response: Value,
}

/// 记下这次的原文与时刻。写失败不算错误（缓存是加速手段，不是数据）。
pub fn write_cache(variant: TraeVariant, response: &Value) -> Result<(), String> {
    let path = cache_file_for(variant);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    store::write_json(
        &path,
        &CacheFile {
            fetched_at_ms: crate::modules::config::now_ms(),
            response: response.clone(),
        },
    )
}

/// 读缓存的原文与抓取时刻；没有缓存 / 文件损坏 ⇒ `None`（**不是错误**）。
pub fn read_cache(variant: TraeVariant) -> Option<(i64, Value)> {
    let cache: CacheFile = store::read_json(&cache_file_for(variant));
    if cache.fetched_at_ms <= 0 || cache.response.is_null() {
        return None;
    }
    Some((cache.fetched_at_ms, cache.response))
}

/// 新鲜的 **function 分组**解析结果；没有缓存 / 已过期 / 解析为空 ⇒ `None`。
///
/// ★ P2-3：直连出口必须保留上游真实分组（[`parse_detail_groups`]），不能再拍平成
/// `Vec<ClientModel>` 后由 `ClientModelList::from_upstream` 硬塞一个 `chat_v3` 组 ——
/// 那会让 TraeWork 变体找不到 `solo_work_lite` 组，并把 14 个 function 的模型混进同一组。
pub fn fresh_groups(variant: TraeVariant, now_ms: i64) -> Option<Vec<ClientModelGroup>> {
    let (fetched_at, response) = read_cache(variant)?;
    if now_ms.saturating_sub(fetched_at) > cache_ttl_ms() {
        return None;
    }
    let groups = parse_detail_groups(&response);
    (!groups.is_empty()).then_some(groups)
}

/// 过期的 **function 分组**解析结果（客户端也读不到时的兜底），`None` = 从没抓过。
pub fn stale_groups(variant: TraeVariant) -> Option<(i64, Vec<ClientModelGroup>)> {
    let (fetched_at, response) = read_cache(variant)?;
    let groups = parse_detail_groups(&response);
    (!groups.is_empty()).then_some((fetched_at, groups))
}

/* ══════════════════════ 解析（纯函数）══════════════════════ */

/// 把上游响应解析成客户端清单同形的 [`ClientModel`]。
///
/// ## 只填**能证明**的字段
///
/// 上游条目的形状（issue #173 的实测）：
/// `config_name / config_source / config_switch / context_window_tokens / display_config /
/// display_contact_config / extra_config / is_default / is_invisible_to_user /
/// model_detail_list / reasoning_effort_config / usage`。
///
/// 与 `state.vscdb` 那份清单相比，**没有** `multimodal` / `is_vl` / `credits_rate`。
/// ⇒ 这些字段一律留默认值（`false` / `None`），界面按「未下发」呈现，
/// 而不是拿人形默认值冒充上游声明。
/// 把上游响应按 **function 分组**聚合（★ issue #154 B02：不再只取第一个 function）。
///
/// 遍历 `function_configs` 的**全部** function 视图，分组顺序即上游返回顺序（稳定）；
/// 同一 function 内按 `config_name` 去重（保留第一条）。空分组丢弃。
pub fn parse_detail_groups(response: &Value) -> Vec<ClientModelGroup> {
    let Some(configs) = response.get("function_configs").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut groups: Vec<ClientModelGroup> = Vec::new();
    for config in configs {
        let function = config
            .get("function")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or("unknown")
            .to_string();
        let Some(items) = config.get("config_info_list").and_then(Value::as_array) else {
            continue;
        };
        let mut models: Vec<ClientModel> = Vec::new();
        let mut seen = BTreeSet::new();
        for item in items {
            let Some(model) = model_of(item) else {
                continue;
            };
            // 同一 function 内重名保留第一条（上游顺序即优先级）。
            if !seen.insert(model.name.clone()) {
                continue;
            }
            models.push(model);
        }
        if models.is_empty() {
            continue;
        }
        groups.push(ClientModelGroup { function, models });
    }
    groups
}

/// 把上游响应解析成客户端清单同形的 [`ClientModel`]（跨 function 拍平、按名去重）。
///
/// 保留旧签名供缓存读取 / `refresh` / 既有单测使用；需要 function 分组用
/// [`parse_detail_groups`]。跨 function 同名时保留**最先出现**的那条（不做数值合并，
/// 避免把不同 function 视图的上下文/预算混在一起 —— 那正是 C05 要修的跨 function 污染）。
pub fn parse_detail_params(response: &Value) -> Vec<ClientModel> {
    let mut models: Vec<ClientModel> = Vec::new();
    let mut seen = BTreeSet::new();
    for group in parse_detail_groups(response) {
        for model in group.models {
            if seen.insert(model.name.clone()) {
                models.push(model);
            }
        }
    }
    models
}

/// 单条配置 → 模型；不是模型（不可见 / 内部功能 / 空名）时返回 `None`。
fn model_of(config: &Value) -> Option<ClientModel> {
    if config.get("is_invisible_to_user").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let name = config
        .get("config_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if name.is_empty() {
        return None;
    }
    // `custom_model_*` 是用户自建路由（`provider` 非空），网关发给上游无效（见 `ClientModel::is_bypass`）。
    if name.to_ascii_lowercase().starts_with("custom_model") {
        return None;
    }
    if INTERNAL_CONFIGS.contains(&name) {
        return None;
    }

    let display = config.get("display_config");
    let display_name = display
        .and_then(|value| value.get("display_name"))
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(name)
        .to_string();

    // 档位词表：实测形如 `{"options":["light","high"],"default_level":"high"}`。
    // 字段名拼错就退化成「未下发」，不会伪造出「支持」。
    let effort_config = config.get("reasoning_effort_config");
    let efforts: Vec<String> = effort_config
        .and_then(|value| value.get("options"))
        .and_then(Value::as_array)
        .map(|options| {
            options
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let default_effort = effort_config
        .and_then(|value| value.get("default_level"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|value| !value.is_empty());
    let thinking = if efforts.is_empty() {
        // 没下发 ≠ 不支持（与 `model_list` 的同一纪律）。
        ThinkingSupport::Unknown
    } else {
        ThinkingSupport::Supported
    };

    // ★ issue #154 B01：`context_window_tokens` 在 IDE 接口里是 `{dev,max}` 对象
    //   （旧夹具里也可能是裸整数）；解析后同时回填 `context_window(_max)` 与新字段。
    let context_tokens = parse_context_window_tokens(config.get("context_window_tokens"));
    let provider = optional_string_field(config, "provider");
    let custom_model_id = optional_string_field(config, "custom_model_id");
    let is_bypass = provider.is_some() || custom_model_id.is_some();
    let is_invisible = config
        .get("is_invisible_to_user")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let config_switch_off =
        crate::modules::trae::model_list::config_switch_disabled(config.get("config_switch"));

    let model = ClientModel {
        name: name.to_string(),
        display_name,
        // 上游这份条目没有 `model_type`；不猜 `chat_model`。
        model_type: String::new(),
        // ★ 红线：这份响应里没有图片能力声明（`is_vl` 实测全空），一律 false = 未声明。
        multimodal: false,
        is_default: config
            .get("is_default")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        // 名字来自上游下发的配置 ⇒ 对本工具而言就是「官方内置」。
        is_preset: true,
        is_new: false,
        is_beta: false,
        is_bypass,
        // `context_window_tokens` 为对象时取 `dev`（`__dev` 通道实际窗口）；
        // 裸整数形态由解析器归一成 `dev`。`max` 进 `context_window_max` 与新字段。
        context_window: context_tokens.as_ref().and_then(|tokens| tokens.dev),
        context_window_max: context_tokens.as_ref().and_then(|tokens| tokens.max),
        context_window_tokens: context_tokens,
        prompt_max_tokens: None,
        // 这份上游响应不带预算字段（实测），留给网关按「无条目 → 168000」降级。
        max_tokens: None,
        credits_rate: None,
        discount_rate: None,
        discount_before_rate: None,
        discount_percent: None,
        discount_time_windows: Vec::new(),
        discount_time_zone: None,
        free_campaign: false,
        free_activity_id: None,
        efforts,
        default_effort,
        thinking,
        config_source: config.get("config_source").and_then(Value::as_i64),
        status: config.get("status").and_then(Value::as_bool),
        usage: optional_string_field(config, "usage"),
        is_custom_model: config
            .get("is_custom_model")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        provider,
        display_contact_config: config.get("display_contact_config").cloned(),
        is_invisible,
        config_switch_off,
    };
    model.is_gateway_servable().then_some(model)
}

/// 取可选字符串字段；缺失 / 非字符串 / 纯空白 ⇒ `None`。
fn optional_string_field(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

/* ══════════════════════ 请求（opt-in）══════════════════════ */

/// 单飞后台同步状态：避免多个入口同时发现过期并并发打上游。
static SYNCING_REGIONS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

struct SyncSlotGuard {
    region_key: String,
}

impl Drop for SyncSlotGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = SYNCING_REGIONS
            .get_or_init(|| Mutex::new(HashSet::new()))
            .lock()
        {
            set.remove(&self.region_key);
        }
    }
}

/// TTL 过期且有可用凭据时单飞刷新一次 CN 上游清单；失败/无凭据静默跳过，由调用方回落本地缓存。
pub async fn ensure_fresh(variant: TraeVariant) {
    if !is_supported(variant) {
        return;
    }
    let now = crate::modules::config::now_ms();
    if fresh_groups(variant, now).is_some() {
        return;
    }
    let has_cred = account::load_accounts_for(variant)
        .accounts
        .iter()
        .any(|record| !jwt::normalize(&record.jwt).is_empty());
    if !has_cred {
        return;
    }
    let region_key = variant.region().as_str().to_string();
    {
        let Ok(mut set) = SYNCING_REGIONS
            .get_or_init(|| Mutex::new(HashSet::new()))
            .lock()
        else {
            return;
        };
        if !set.insert(region_key.clone()) {
            return;
        }
    }
    let _guard = SyncSlotGuard { region_key };
    let _ = refresh(variant).await;
}

/// 用**账号池里的第一条有效 JWT** 打一次上游并落盘缓存。
///
/// ## 只由用户的显式动作触发
///
/// 调用方只能是「刷新清单」这类用户点击路径（见管理面模型卡的「从上游拉取」）。
/// **不要**把它挂到渲染路径或定时器上：每次调用都是一次带账号凭据的上游请求。
///
/// ## 失败原因要能自证
///
/// 返回的 `Err` 里必须带上「哪一步失败」（没有账号 / 没有设备 / HTTP 状态 / 解析），
/// 否则用户只会看到「刷新失败」四个字 —— 那正是 issue #173 抱怨的报错质量。
pub async fn refresh(variant: TraeVariant) -> Result<Vec<ClientModel>, String> {
    if !is_supported(variant) {
        return Err("该区域暂无直连取清单的实测证据，请先启动客户端一次".to_string());
    }

    let accounts = account::load_accounts_for(variant);
    let account = accounts
        .accounts
        .iter()
        .find(|record| !jwt::normalize(&record.jwt).is_empty())
        .ok_or_else(|| "账号池里没有可用凭据（先登录一个 Trae 账号）".to_string())?;
    let uid = jwt::user_id_of(&account.jwt).unwrap_or_default();
    let _risk_permit = crate::modules::risk_control::admit_platform_request("trae", "cn", &uid)
        .await
        .map_err(|error| format!("风控准入拦截：{error}"))?;
    let device_entry = device::ensure_for_variant(variant, &uid)
        .map_err(|error| format!("读不到本机设备标识: {error}"))?;
    let machine_id = device::oauth_login_machine_for(variant).machine_id;

    let headers = build_headers(&account.jwt, &device_entry.device_id, &machine_id);
    let url = format!("{IDE_BASE_CN}{DETAIL_PARAM_PATH}");
    // ★ issue #154 B02：一次批量问审计全集 14 个 function（端点本身是 batch 接口，
    //   网关 `trae::catalog` 也用同一数组）；解析侧 `parse_detail_groups` 逐 function 聚合。
    let body = serde_json::json!({ "functions": TRAE_DETAIL_FUNCTIONS });

    let mut request = crate::modules::trae::credits::trae_http_client()
        .post(&url)
        .json(&body);
    for (key, value) in headers {
        request = request.header(key, value);
    }

    let response = request.send().await.map_err(|error| {
        // 与 credits 侧同一套传输错误归类（超时 / 连不上 / 响应体），不另拼一套说法。
        let app = crate::modules::net::transport_error(&error);
        format!("连接上游失败: {}", app.text())
    })?;
    let status = response.status().as_u16();
    let text = response.text().await.unwrap_or_default();
    let _ = crate::modules::risk_control::record_platform_response(
        "trae",
        "cn",
        &uid,
        i64::from(status),
        format!("模型目录请求 HTTP {status}"),
    );
    if status != 200 {
        return Err(format!("上游返回 HTTP {status}: {}", truncate(&text, 200)));
    }
    let parsed: Value = serde_json::from_str(&text)
        .map_err(|_| format!("上游返回非 JSON: {}", truncate(&text, 200)))?;
    // 业务错误码：2001 = 「function 找不到」，抓包证明它在**缺请求头**时也会出现。
    if let Some(code) = parsed.get("error_code").and_then(Value::as_i64) {
        if code != 0 {
            let message = parsed
                .get("error_message")
                .and_then(Value::as_str)
                .unwrap_or("未知错误");
            return Err(format!(
                "上游拒绝（{code}）：{message} —— 若看到「function not found」，实际多是请求头不全或 x-ide-version 过期"
            ));
        }
    }

    let mut models = parse_detail_params(&parsed);
    if models.is_empty() {
        // ★ issue #154 B02：上游返回空 / 解析不出模型 ⇒ **不覆盖**本地缓存文件，
        // 读上一份原文缓存解析出旧模型：有则保留并经 `fetch_warning` 显式标注「本次未读到」，
        // 返回 Ok(旧模型)（server 侧随后 `read_client_model_list` 仍能读到旧缓存）；
        // 连旧缓存都没有才报错（此时确实无数据，不是「保留」）。
        let previous = read_cache(variant).and_then(|(_, raw)| {
            let old = parse_detail_params(&raw);
            (!old.is_empty()).then_some(old)
        });
        match previous {
            Some(old) => {
                set_fetch_warning(
                    variant,
                    Some(
                        "本次上游返回 0 个可见模型，已保留上一份缓存（未覆盖本地缓存文件）"
                            .to_string(),
                    ),
                );
                return Ok(old);
            }
            None => {
                set_fetch_warning(variant, None);
                return Err(
                    "上游返回了 0 个可见模型（响应结构可能变了），且本地没有可保留的上一份缓存"
                        .to_string(),
                );
            }
        }
    }
    // 本次确实读到新模型 ⇒ 清掉上一轮的「沿用旧缓存」告警。
    set_fetch_warning(variant, None);
    // Capability metadata comes from the IDE endpoint; billing metadata comes
    // from the web endpoint. Merge by model name so neither source overwrites
    // the facts owned by the other. Billing failure is explicit but non-fatal.
    let billing_warning = match fetch_web_billing_catalog(&account.jwt).await {
        Ok(catalog) => {
            merge_billing_catalog(&mut models, catalog);
            None
        }
        Err(error) => Some(format!("网页计费字段未合并：{error}")),
    };
    set_billing_warning(variant, billing_warning.clone());
    // 落盘失败不影响本次结果：缓存是加速手段。
    let _ = write_cache(variant, &parsed);
    Ok(models)
}

/// 本次抓取与上一份缓存的合并结论（★ issue #154 B02，**纯函数**、无网络/文件，便于单测）。
#[derive(Debug, Clone, PartialEq)]
pub struct FetchMerge {
    /// 最终应采用的模型：新数据非空时为新数据；否则为上一份。
    pub models: Vec<ClientModel>,
    /// 本次是否「没读到可用模型」而沿用了上一份缓存。
    pub stale: bool,
    /// 显式说明（`stale = true` 时非空）；供界面 / 返回值透出，不只打日志。
    pub note: Option<String>,
}

/// 合并「本次抓取」与「上一份缓存」。
///
/// - `fetched` 非空 ⇒ 采用新数据，`stale = false`；
/// - `fetched` 为空且 `previous` 非空 ⇒ 保留上一份，`stale = true` 并给可读 note；
/// - 两者都空 ⇒ 空结果、`stale = false`（本来就没有，不算「保留」）。
pub fn merge_fetch_with_previous(
    fetched: Option<Vec<ClientModel>>,
    previous: Option<Vec<ClientModel>>,
) -> FetchMerge {
    match fetched {
        Some(models) if !models.is_empty() => FetchMerge {
            models,
            stale: false,
            note: None,
        },
        _ => match previous {
            Some(previous) if !previous.is_empty() => FetchMerge {
                models: previous,
                stale: true,
                note: Some("本次上游未返回可见模型，已保留上一份缓存".to_string()),
            },
            _ => FetchMerge {
                models: Vec::new(),
                stale: false,
                note: None,
            },
        },
    }
}

/// 构造请求头。
///
/// ## 哪些是账号/客户端相关的
///
/// `x-ide-token`（**不是** `Authorization` —— 这是 issue #173 最大的坑）/
/// `x-device-id` / `x-machine-id` / `x-app-id` / `x-ide-version*`。
/// 其余是固定值：照抄抓包，**不按主机平台改写** —— 「看起来更合理」的改动没有实测支撑，
/// 而失败时调用方已经会回落客户端缓存，代价只是这条 opt-in 路径不可用。
fn build_headers(jwt_value: &str, device_id: &str, machine_id: &str) -> Vec<(String, String)> {
    let token = jwt::normalize(jwt_value).to_string();
    vec![
        ("accept".into(), "*/*".into()),
        ("content-type".into(), "application/json".into()),
        ("request-traffic-type".into(), "prod".into()),
        ("user-agent".into(), "TraeClient/TTNet".into()),
        ("x-agent-host-type".into(), "0".into()),
        ("x-app-id".into(), TRAE_OAUTH_APP_ID.into()),
        ("x-app-version".into(), "default".into()),
        (
            "x-app-version-code".into(),
            versions::list_ide_version_code(),
        ),
        ("x-bridge-transport".into(), "aha".into()),
        // 每次请求唯一：上游用它做链路去重，复用同值会被判重复请求。
        (
            "x-custom-trace-id".into(),
            uuid::Uuid::new_v4().simple().to_string(),
        ),
        ("x-device-brand".into(), "MacBookPro18,3".into()),
        ("x-device-cpu".into(), "Apple".into()),
        ("x-device-id".into(), device_id.to_string()),
        ("x-device-type".into(), "mac".into()),
        ("x-ide-token".into(), token),
        ("x-ide-version".into(), versions::list_ide_version()),
        (
            "x-ide-version-code".into(),
            versions::list_ide_version_code(),
        ),
        ("x-ide-version-type".into(), "stable".into()),
        ("x-lgw-req-sdk-type".into(), "3".into()),
        ("x-machine-id".into(), machine_id.to_string()),
        ("x-os-version".into(), "macOS 27.0.1".into()),
        ("package-type".into(), "stable_cn".into()),
        (
            "x-request-id".into(),
            format!("req_{}", uuid::Uuid::new_v4().simple()),
        ),
        ("x-lscbd-aid".into(), "787976".into()),
        ("x-lscbd-platform".into(), "mac".into()),
        ("X-SS-DP".into(), "787976".into()),
    ]
}

fn truncate(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression for #262: the web billing response is a separate source, and
    /// merging it must populate rates/free status while preserving IDE
    /// capability fields from `batch_get_detail_param`.
    #[test]
    fn billing_catalog_merges_by_model_name_without_losing_capabilities() {
        let web = serde_json::json!({
            "data": [
                {
                    "name": "deepseek-v4.1-flash",
                    "features": r#"{
                        "consumption_rate":{"data":{"rate":0.12}},
                        "activity_discount":{
                            "consumption_rate":0.06,
                            "before_consumption_rate":0.12,
                            "discount":"50%",
                            "time_windows":["00:00-08:00","23:00-24:00"],
                            "time_zone":"Asia/Shanghai"
                        }
                    }"#
                },
                {
                    "name": "Kuka-T",
                    "features": {
                        "consumption_rate":{"data":{"rate":0.2}},
                        "activity_free":{"enable":true,"rate":0,"activity_id":"Kuka-T_2026_12"}
                    }
                }
            ]
        });
        let billing = billing_catalog_from_response(&web);
        assert_eq!(billing["deepseek-v4.1-flash"].credits_rate, Some(0.06));
        assert_eq!(
            billing["deepseek-v4.1-flash"].discount_before_rate,
            Some(0.12)
        );
        assert_eq!(billing["deepseek-v4.1-flash"].discount_percent, Some(50.0));
        assert_eq!(
            billing["deepseek-v4.1-flash"].discount_time_windows,
            vec!["00:00-08:00", "23:00-24:00"]
        );
        assert_eq!(billing["Kuka-T"].credits_rate, Some(0.0));
        assert!(billing["Kuka-T"].free_campaign);

        let mut capability = parse_detail_params(&fixture());
        let flash = capability
            .iter_mut()
            .find(|model| model.name == "deepseek-v4.1-flash")
            .expect("fixture has deepseek");
        flash.efforts = vec!["low".into(), "high".into()];
        flash.thinking = ThinkingSupport::Supported;
        merge_billing_catalog(&mut capability, billing);
        let flash = capability
            .iter()
            .find(|model| model.name == "deepseek-v4.1-flash")
            .expect("merged flash");
        assert_eq!(flash.credits_rate, Some(0.06));
        assert_eq!(flash.efforts, vec!["low", "high"]);
        assert_eq!(flash.thinking, ThinkingSupport::Supported);
        assert_eq!(flash.context_window, Some(200000));
    }
    /// issue #173 的真实形状（截取）：可见条目 + 隐藏条目 + 内部功能 + 自定义路由。
    fn fixture() -> Value {
        serde_json::json!({
            "function_configs": [{
                "function": "chat_v3",
                "config_info_list": [
                    {
                        "config_name": "deepseek-v4.1-flash",
                        "context_window_tokens": 200000,
                        "is_default": true,
                        "is_invisible_to_user": false,
                        "display_config": { "display_name": "DeepSeek V4.1 Flash" },
                        "reasoning_effort_config": { "options": ["low", "high", "max"], "default_level": "high" }
                    },
                    {
                        "config_name": "glm-5.3",
                        "is_invisible_to_user": false,
                        "reasoning_effort_config": { "options": [] }
                    },
                    { "config_name": "hidden-model", "is_invisible_to_user": true },
                    { "config_name": "custom_model_2445846658", "is_invisible_to_user": false },
                    { "config_name": "summary", "is_invisible_to_user": false },
                    { "config_name": "", "is_invisible_to_user": false },
                    { "config_name": "deepseek-v4.1-flash", "is_invisible_to_user": false }
                ]
            }]
        })
    }

    #[test]
    fn parse_keeps_only_user_visible_models() {
        let models = parse_detail_params(&fixture());
        let names: Vec<&str> = models.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["deepseek-v4.1-flash", "glm-5.3"],
            "隐藏条目 / 内部功能 / 自定义路由 / 空名都必须剔除，重名只留第一条"
        );
    }

    #[test]
    fn parse_maps_only_provable_fields() {
        let models = parse_detail_params(&fixture());
        let flash = &models[0];
        assert_eq!(flash.display_name, "DeepSeek V4.1 Flash");
        assert_eq!(flash.context_window, Some(200000));
        assert!(flash.is_default);
        assert_eq!(flash.efforts, vec!["low", "high", "max"]);
        assert_eq!(flash.default_effort.as_deref(), Some("high"));
        assert_eq!(flash.thinking, ThinkingSupport::Supported);
        // ★ 红线：这份响应没有图片能力声明 ⇒ 不得写 true，也不得据「没字段」判不支持。
        assert!(!flash.multimodal, "没有 is_vl 时不得声明支持图片");

        let glm = &models[1];
        // `options: []` = 下发了但为空 ⇒ 仍按「未下发」处理（不是「明确不支持」）。
        assert_eq!(glm.thinking, ThinkingSupport::Unknown);
        assert!(
            glm.display_name == "glm-5.3",
            "缺 display_name 时回落 config_name"
        );
    }

    #[test]
    fn parse_tolerates_malformed_responses() {
        assert!(parse_detail_params(&Value::Null).is_empty());
        assert!(parse_detail_params(&serde_json::json!({})).is_empty());
        assert!(parse_detail_params(&serde_json::json!({ "function_configs": [] })).is_empty());
        assert!(parse_detail_params(&serde_json::json!({
            "function_configs": [{ "config_info_list": "x" }]
        }))
        .is_empty());
    }

    #[test]
    fn only_cn_is_supported() {
        use crate::modules::trae::variant::TraeVariant;
        assert!(is_supported(TraeVariant::TraeMerged));
        assert!(
            !is_supported(TraeVariant::Global),
            "国际版没有实测证据，不得凭空放行（那是把账号 JWT 发给未经验证的主机）"
        );
    }

    #[test]
    fn headers_put_the_token_in_x_ide_token_not_authorization() {
        let headers = build_headers("Cloud-IDE-JWT abc.def.ghi", "123", "mach");
        let map: std::collections::HashMap<_, _> = headers.into_iter().collect();
        assert_eq!(
            map.get("x-ide-token").map(String::as_str),
            Some("abc.def.ghi")
        );
        assert!(
            !map.contains_key("authorization"),
            "issue #173：JWT 放在 x-ide-token 里，放 Authorization 会被回 2001"
        );
        assert_eq!(map.get("x-machine-id").map(String::as_str), Some("mach"));
        assert_eq!(map.get("x-device-id").map(String::as_str), Some("123"));
    }

    #[test]
    fn version_constants_are_pinned() {
        // 改了默认值必须是有意的（客户端升级后重新抓包），不是顺手美化。
        // ★ issue #154 C03：断言移到 `versions`（单点定义），这里只确认本模块用的是那一份。
        assert_eq!(versions::DEFAULT_LIST_IDE_VERSION, "3.4.4");
        assert_eq!(versions::DEFAULT_LIST_IDE_VERSION_CODE, "20260924");
    }

    /// ★ issue #154 B02：function 全集必须对得上审计的 14 个，且顺序稳定（定义顺序即输出顺序）。
    #[test]
    fn functions_list_is_pinned_to_audit_set() {
        assert_eq!(TRAE_DETAIL_FUNCTIONS.len(), 14);
        let expected = [
            "builder",
            "builder_v3",
            "chat_v3",
            "code_reviewer",
            "code_review_summary",
            "refactor",
            "solo_agent",
            "solo_work_lite",
            "solo_coder",
            "solo_agent_lite",
            "solo_work_remote",
            "solo_design_lite",
            "solo_design_remote",
            "agent",
        ];
        assert_eq!(TRAE_DETAIL_FUNCTIONS, expected);
        let mut seen = std::collections::BTreeSet::new();
        for function in TRAE_DETAIL_FUNCTIONS {
            assert!(seen.insert(*function), "function 不得重复：{function}");
        }
        for required in [
            "solo_work_lite",
            "solo_coder",
            "solo_agent_lite",
            "solo_design_lite",
            "solo_design_remote",
            "builder_v3",
            "chat_v3",
            "code_reviewer",
            "code_review_summary",
            "refactor",
            "solo_agent",
        ] {
            assert!(
                TRAE_DETAIL_FUNCTIONS.contains(&required),
                "审计点名项缺失：{required}"
            );
        }
    }

    /// 两个 function 视图的最小夹具（chat_v3 + solo_work_lite，同名模型数值不同）。
    fn multi_function_fixture() -> Value {
        serde_json::json!({
            "function_configs": [
                {"function": "chat_v3", "config_info_list": [
                    {"config_name": "deepseek", "context_window_tokens": {"dev": 116000, "max": 1000000}},
                    {"config_name": "glm", "context_window_tokens": {"dev": 200000}}
                ]},
                {"function": "solo_work_lite", "config_info_list": [
                    {"config_name": "solo-model", "context_window_tokens": {"dev": 168000}},
                    {"config_name": "deepseek", "context_window_tokens": {"dev": 32000}}
                ]}
            ]
        })
    }

    /// ★ issue #154 B02：解析必须遍历**全部** function_configs，不能再 `.first()` 只取一个。
    #[test]
    fn parse_detail_groups_aggregates_all_functions_not_first() {
        let groups = parse_detail_groups(&multi_function_fixture());
        assert_eq!(groups.len(), 2, "两个 function 都要聚合");
        assert_eq!(groups[0].function, "chat_v3");
        assert_eq!(
            groups[0]
                .models
                .iter()
                .map(|m| m.name.as_str())
                .collect::<Vec<_>>(),
            vec!["deepseek", "glm"]
        );
        assert_eq!(groups[1].function, "solo_work_lite");
        assert_eq!(
            groups[1]
                .models
                .iter()
                .map(|m| m.name.as_str())
                .collect::<Vec<_>>(),
            vec!["solo-model", "deepseek"]
        );
    }

    /// 拍平成 `Vec<ClientModel>` 时跨 function 同名保留首现，**不做数值合并**（防 C05 污染）。
    #[test]
    fn parse_detail_params_flattens_and_keeps_first_across_functions() {
        let models = parse_detail_params(&multi_function_fixture());
        let names: Vec<&str> = models.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, vec!["deepseek", "glm", "solo-model"]);
        let deepseek = models
            .iter()
            .find(|m| m.name == "deepseek")
            .expect("deepseek 在册");
        assert_eq!(
            deepseek.context_window,
            Some(116_000),
            "保留 chat_v3 首现 dev，不被 solo_work_lite 的 32000 覆盖"
        );
    }

    fn model_a() -> Vec<ClientModel> {
        parse_detail_params(&serde_json::json!({
            "function_configs": [{"function": "chat_v3", "config_info_list": [
                {"config_name": "A", "context_window_tokens": {"dev": 1000}}
            ]}]
        }))
    }

    /// ★ issue #154 B02：先读到 A，再遇到空（None 或空 Vec）⇒ 仍返回 A 且 `stale=true`、带 note。
    #[test]
    fn merge_fetch_keeps_previous_and_marks_stale_on_empty() {
        let previous = model_a();
        for fetched in [None, Some(Vec::new())] {
            let merged = merge_fetch_with_previous(fetched, Some(previous.clone()));
            assert!(merged.stale, "本次为空必须标 stale");
            assert_eq!(merged.models.len(), 1);
            assert_eq!(merged.models[0].name, "A");
            assert!(merged.note.is_some(), "必须给显式 note，不能只打日志");
        }
    }

    /// 本次抓到非空新数据 ⇒ 用新数据、`stale=false`。
    #[test]
    fn merge_fetch_uses_new_when_non_empty() {
        let fresh = model_a();
        let old = parse_detail_params(&serde_json::json!({
            "function_configs": [{"function": "chat_v3", "config_info_list": [
                {"config_name": "OLD", "context_window_tokens": {"dev": 1}}
            ]}]
        }));
        let merged = merge_fetch_with_previous(Some(fresh), Some(old));
        assert!(!merged.stale);
        assert_eq!(merged.models[0].name, "A");
        assert!(merged.note.is_none());
    }

    /// 新旧都空 ⇒ 空结果且不算 stale（本来就没有，谈不上「保留」）。
    #[test]
    fn merge_fetch_empty_both_not_stale() {
        let merged = merge_fetch_with_previous(None, None);
        assert!(!merged.stale);
        assert!(merged.models.is_empty());
        assert!(merged.note.is_none());
    }

    /// ★ issue #154 B02：TTL 环境变量 0/空/非法/负数回落默认；合法正值采用。
    #[test]
    fn parse_ttl_ms_falls_back_on_invalid() {
        let default = 6 * 3600 * 1000;
        for bad in [
            None,
            Some(""),
            Some("   "),
            Some("0"),
            Some("-5"),
            Some("abc"),
        ] {
            assert_eq!(parse_ttl_ms(bad, default), default, "{bad:?} 应回落默认");
        }
        assert_eq!(parse_ttl_ms(Some("60000"), default), 60_000);
        assert_eq!(parse_ttl_ms(Some("  120000 "), default), 120_000);
    }

    /// ★ issue #154 B01：直连条目也要解析对象形态上下文与 status/usage/custom/provider/contact。
    #[test]
    fn model_of_reads_b01_fields_and_object_context() {
        let response = serde_json::json!({
            "function_configs": [{"function": "chat_v3", "config_info_list": [{
                "config_name": "deepseek",
                "context_window_tokens": {"dev": 116000, "max": 1000000},
                "status": true,
                "usage": "chat_completion",
                "is_custom_model": false,
                "provider": "",
                "display_contact_config": {"access": {"data": {"identity_list": [2]}}}
            }]}]
        });
        let model = &parse_detail_params(&response)[0];
        assert_eq!(model.context_window, Some(116_000));
        assert_eq!(model.context_window_max, Some(1_000_000));
        assert_eq!(
            model.context_window_tokens.as_ref().unwrap().dev,
            Some(116_000)
        );
        assert_eq!(model.status, Some(true));
        assert_eq!(model.usage.as_deref(), Some("chat_completion"));
        assert!(!model.is_custom_model);
        assert_eq!(
            model.display_contact_config.as_ref().unwrap()["access"]["data"]["identity_list"][0],
            2
        );
    }

    #[test]
    fn parse_detail_groups_filters_offline_switch_usage_and_custom_slots() {
        let response = serde_json::json!({
            "function_configs": [{
                "function": "chat_v3",
                "config_info_list": [
                    {"config_name": "ok-chat", "status": true, "usage": "chat_completion"},
                    {"config_name": "ok-omitted"},
                    {"config_name": "offline", "status": false, "usage": "chat_completion"},
                    {"config_name": "invisible", "is_invisible_to_user": true},
                    {"config_name": "switch-off", "config_switch": false},
                    {"config_name": "switch-obj-off", "config_switch": {"enable": false}},
                    {"config_name": "non-chat", "usage": "embedding"},
                    {"config_name": "custom-flag", "is_custom_model": true},
                    {"config_name": "bypass-provider", "provider": "openrouter"},
                    {"config_name": "custom-slot", "config_source": 3}
                ]
            }]
        });
        let groups = parse_detail_groups(&response);
        assert_eq!(groups.len(), 1);
        let names: Vec<&str> = groups[0].models.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, vec!["ok-chat", "ok-omitted"]);
    }
}
