//! models.dev 在线价同步（R1-3）：拉取 `https://models.dev/api.json`，
//! 转为本仓 [`PricingEntry`] 结构合并进 `pricing.json`，并复用
//! [`reprice_all_records`] 触发存量成本重算 + 事件中枢通知。
//!
//! ## 口径与容错（诚实声明，勿夸大）
//! - models.dev 价格单位为 **USD / 百万 tokens**（与本仓定价表口径一致）；
//!   字段 `cost.input / cost.output / cost.cache_read / cost.cache_write`。
//! - 目录结构：`Record<providerId, { name, models: Record<modelId, Model> }>`；
//!   同一规范化模型 id 多家供应商出现时，**第一家胜出**（与 cc-switch 口径一致）。
//! - 非文本计价模型（audio / embedding / image / video / tts / transcribe /
//!   deprecated / moderation / realtime，或输出模态不含 text）整条跳过，不进价表。
//! - **网络失败不崩**：返回 `{ ok:false, lastError }`，既有 `pricing.json` 与上次
//!   同步时间原样保留（离线兜底 = 明确错误，不臆造价格、不清空缓存）。
//! - 解析得到 0 个可计价模型时同样视为本轮失败，不写空表覆盖本地价表。

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{json, Value};

use super::usage_stats_model::{money6, now_ms, PricingEntry, PricingSyncMeta, UsageStore};
use super::usage_stats_pricing::effective_pricing_entries;
use super::usage_stats_scan::reprice_all_records;
use super::events;

/// models.dev 公共目录地址（对照 cc-switch `modelsDev.ts`）。
pub const MODELS_DEV_API_URL: &str = "https://models.dev/api.json";

/// 在线价同步新鲜度窗口（对照 cc-switch `modelsDevAutoSync.ts:39`
/// `MODELS_DEV_STARTUP_SYNC_INTERVAL_MS = 6h`）：6h 内已成功同步过，未强制则不重复打目录接口。
pub const MODELS_DEV_STARTUP_SYNC_INTERVAL_MS: i64 = 6 * 60 * 60 * 1000;

/// 非文本计价模型的名称 / id 标记（命中任一即跳过）。
const NON_TEXT_MARKERS: &[&str] = &[
    "audio",
    "deprecated",
    "embedding",
    "image",
    "moderation",
    "realtime",
    "transcribe",
    "tts",
    "video",
];

/// 规范化模型 id：去命名空间前缀（`vendor/`）、`:变体` 后缀与 `[1m]` 标记，小写。
///
/// 与 cc-switch `normalizeModelsDevModelId` 同形；空串由调用方丢弃。
fn normalize_model_id(raw: &str) -> String {
    let after_slash = raw.rsplit('/').next().unwrap_or(raw);
    let before_colon = after_slash.split(':').next().unwrap_or("");
    let mut normalized = before_colon.trim().replace('@', "-").to_lowercase();
    if let Some(stripped) = normalized.strip_suffix("[1m]") {
        normalized = stripped.trim().to_string();
    }
    normalized
}

/// 取上游 cost 对象里的非负有限数；缺失 / 非法返回 None（调用方据此丢弃条目）。
fn cost_opt(cost: &Value, key: &str) -> Option<f64> {
    cost.get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && *v >= 0.0)
}

/// models.dev 目录扁平化后的单条模型（保留原始 `providerId/modelId` key 与发布日期，
/// 供 common 家族筛选 / 选择器 / 定价转换共用；对齐 cc-switch `ModelsDevEntry`）。
#[derive(Debug, Clone)]
pub(crate) struct ModelsDevEntry {
    /// 原始键 `providerId/modelId`（选择器 selectedModelKeys / excludedCommonModelKeys 用它精确匹配）。
    pub key: String,
    pub provider_id: String,
    pub provider_name: String,
    pub model_id: String,
    pub normalized_id: String,
    pub model_name: String,
    pub release_date: String,
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    // ── 模型事实（移植 magpie catalog/model_facts）：上限 / 能力 / 输入模态 ──
    pub limit_context: Option<u64>,
    pub limit_output: Option<u64>,
    pub tool_call: Option<bool>,
    pub reasoning: Option<bool>,
    pub attachment: Option<bool>,
    pub input_modalities: Vec<String>,
    pub output_modalities: Vec<String>,
    pub knowledge: Option<String>,
    pub open_weights: Option<bool>,
    pub temperature: Option<bool>,
}

/// 正整数（过滤 0 / 非数 / 负数）。
fn positive_u64(value: Option<&Value>) -> Option<u64> {
    value
        .and_then(Value::as_u64)
        .filter(|number| *number > 0)
}

fn optional_bool(value: Option<&Value>) -> Option<bool> {
    value.and_then(Value::as_bool)
}

fn optional_trimmed(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

fn lowercase_string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|item| item.trim().to_lowercase())
                .filter(|item| !item.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// 模型是否应进入计价表（对齐 cc-switch `isTextPricingModel`）：
/// 未弃用；输出模态显式给出时必须含 text 且不含 audio/image/video；
/// 名称 / id 不含非文本标记（audio / embedding / image / video / tts / transcribe /
/// deprecated / moderation / realtime）。
fn is_text_pricing_model(model_id: &str, model: &Value) -> bool {
    if model
        .get("status")
        .and_then(Value::as_str)
        .is_some_and(|s| s.eq_ignore_ascii_case("deprecated"))
    {
        return false;
    }
    // 输出模态：显式给出时，不含 text 或混入 audio/image/video 都跳过；未给出按文本放行。
    if let Some(output) = model
        .get("modalities")
        .and_then(|m| m.get("output"))
        .and_then(Value::as_array)
    {
        let modalities: Vec<String> = output
            .iter()
            .filter_map(|m| m.as_str().map(str::to_lowercase))
            .collect();
        if !modalities.is_empty() {
            let has_text = modalities.iter().any(|m| m == "text");
            let has_non_text = modalities
                .iter()
                .any(|m| matches!(m.as_str(), "audio" | "image" | "video"));
            if !has_text || has_non_text {
                return false;
            }
        }
    }
    let name = model.get("name").and_then(Value::as_str).unwrap_or("");
    let haystack = format!("{model_id} {name}").to_lowercase();
    !NON_TEXT_MARKERS.iter().any(|marker| haystack.contains(marker))
}

/// 纯解析：models.dev 响应体 → 扁平化条目（不触网、不落盘）。
///
/// 与 cc-switch `flattenModels` 同口径：
/// - 输入 / 输出成本都缺失（null）才跳过；只缺其一时按 0 计；缓存价缺省 0；
/// - 规范化 id 为空丢弃；
/// - 按发布日期倒序、模型名升序排序（common 家族每族取前 6 依赖此顺序）。
pub fn flatten_models_dev(body: &Value) -> Vec<ModelsDevEntry> {
    let Some(providers) = body.as_object() else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for (provider_id, provider) in providers {
        let Some(provider_obj) = provider.as_object() else {
            continue;
        };
        let provider_name = provider_obj
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(provider_id);
        let Some(models) = provider_obj.get("models").and_then(Value::as_object) else {
            continue;
        };
        for (raw_model_id, model) in models {
            if !is_text_pricing_model(raw_model_id, model) {
                continue;
            }
            let cost = model.get("cost").unwrap_or(&Value::Null);
            let input = cost_opt(cost, "input");
            let output = cost_opt(cost, "output");
            // 输入 / 输出都缺失（null / 非法）才跳过；只缺一个按 0 计（对齐 cc-switch）。
            if input.is_none() && output.is_none() {
                continue;
            }
            let normalized_id = normalize_model_id(raw_model_id);
            if normalized_id.is_empty() {
                continue;
            }
            entries.push(ModelsDevEntry {
                key: format!("{provider_id}/{raw_model_id}"),
                provider_id: provider_id.clone(),
                provider_name: provider_name.to_string(),
                model_id: raw_model_id.clone(),
                normalized_id,
                model_name: model
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(raw_model_id)
                    .to_string(),
                release_date: model
                    .get("release_date")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                input: input.unwrap_or(0.0),
                output: output.unwrap_or(0.0),
                cache_read: cost_opt(cost, "cache_read").unwrap_or(0.0),
                cache_write: cost_opt(cost, "cache_write").unwrap_or(0.0),
                limit_context: positive_u64(model.get("limit").and_then(|l| l.get("context"))),
                limit_output: positive_u64(model.get("limit").and_then(|l| l.get("output"))),
                tool_call: optional_bool(model.get("tool_call")),
                reasoning: optional_bool(model.get("reasoning")),
                attachment: optional_bool(model.get("attachment")),
                input_modalities: lowercase_string_list(
                    model.get("modalities").and_then(|m| m.get("input")),
                ),
                output_modalities: lowercase_string_list(
                    model.get("modalities").and_then(|m| m.get("output")),
                ),
                knowledge: optional_trimmed(model.get("knowledge")),
                open_weights: optional_bool(model.get("open_weights")),
                temperature: optional_bool(model.get("temperature")),
            });
        }
    }
    entries.sort_by(|a, b| {
        b.release_date
            .cmp(&a.release_date)
            .then_with(|| a.model_name.cmp(&b.model_name))
    });
    entries
}

/// 每个家族最多挑 6 个近期常见模型（对齐 cc-switch `COMMON_MODEL_LIMIT_PER_FAMILY`）。
const COMMON_MODEL_LIMIT_PER_FAMILY: usize = 6;

/// 常见模型家族规则：provider 精确匹配 + 模型 id 小写前缀匹配（对齐 cc-switch）。
struct CommonFamilyRule {
    /// 家族标识（仅文档 / 调试用，选择逻辑不读取）。
    #[allow(dead_code)]
    id: &'static str,
    providers: &'static [&'static str],
    prefixes: &'static [&'static str],
}

const COMMON_FAMILY_RULES: &[CommonFamilyRule] = &[
    CommonFamilyRule { id: "claude", providers: &["anthropic"], prefixes: &["claude-"] },
    CommonFamilyRule {
        id: "gpt",
        providers: &["openai"],
        prefixes: &["gpt-", "o1-", "o3-", "o4-"],
    },
    CommonFamilyRule { id: "gemini", providers: &["google"], prefixes: &["gemini-"] },
    CommonFamilyRule { id: "grok", providers: &["xai"], prefixes: &["grok-"] },
    CommonFamilyRule { id: "deepseek", providers: &["deepseek"], prefixes: &["deepseek-"] },
    CommonFamilyRule { id: "qwen", providers: &["alibaba"], prefixes: &["qwen"] },
    CommonFamilyRule { id: "mimo", providers: &["xiaomi"], prefixes: &["mimo-"] },
    CommonFamilyRule { id: "longcat", providers: &["longcat"], prefixes: &["longcat-"] },
    CommonFamilyRule { id: "kimi", providers: &["moonshotai"], prefixes: &["kimi-"] },
    CommonFamilyRule { id: "minimax", providers: &["minimax-cn"], prefixes: &["minimax-m"] },
    CommonFamilyRule { id: "glm", providers: &["zai"], prefixes: &["glm-"] },
];

/// 挑选有界、规范的近期热门聊天 / 编程模型集合（对齐 cc-switch `getCommonModelKeys`）。
///
/// 入参条目需已按发布日期倒序排列（[`flatten_models_dev`] 保证）；每族按序取前 6 个。
pub fn get_common_model_keys(entries: &[ModelsDevEntry]) -> HashSet<String> {
    let mut keys = HashSet::new();
    for rule in COMMON_FAMILY_RULES {
        let mut count = 0usize;
        for entry in entries {
            let provider_match = rule
                .providers
                .iter()
                .any(|p| *p == entry.provider_id);
            if !provider_match {
                continue;
            }
            let model_lower = entry.model_id.to_lowercase();
            let prefix_match = rule.prefixes.iter().any(|prefix| model_lower.starts_with(prefix));
            if prefix_match {
                keys.insert(entry.key.clone());
                count += 1;
                if count >= COMMON_MODEL_LIMIT_PER_FAMILY {
                    break;
                }
            }
        }
    }
    keys
}

/// 模型范围选择（对齐 cc-switch `resolveModelsDevSelection`）：
/// - 显式 `selectedModelKeys`（原始 `provider/model` 键，精确匹配）始终保留，**不受排除影响**；
/// - 否则当 `include_common_models=true` 时，命中 common 家族且不在 `excludedCommonModelKeys`
///   （原始键精确匹配）中的模型保留；
/// - `include_common_models=false` 且无显式选择时结果为空。
pub fn resolve_models_dev_selection(
    entries: &[ModelsDevEntry],
    include_common: bool,
    selected_keys: &[String],
    excluded_keys: &[String],
) -> Vec<ModelsDevEntry> {
    let explicit: HashSet<&str> = selected_keys.iter().map(String::as_str).collect();
    let excluded: HashSet<&str> = excluded_keys.iter().map(String::as_str).collect();
    let common = if include_common {
        get_common_model_keys(entries)
    } else {
        HashSet::new()
    };
    entries
        .iter()
        .filter(|entry| {
            explicit.contains(entry.key.as_str())
                || (common.contains(&entry.key) && !excluded.contains(entry.key.as_str()))
        })
        .cloned()
        .collect()
}

/// 扁平化条目 → 本仓定价条目：按规范化 id 去重，第一家供应商胜出（对齐 `toModelPricing`）。
pub fn entries_to_pricing(entries: &[ModelsDevEntry]) -> Vec<PricingEntry> {
    let mut by_id: HashMap<String, PricingEntry> = HashMap::new();
    for entry in entries {
        if by_id.contains_key(&entry.normalized_id) {
            continue;
        }
        by_id.insert(
            entry.normalized_id.clone(),
            PricingEntry {
                model_id: entry.normalized_id.clone(),
                display_name: entry.model_name.clone(),
                input_cost_per_million: money6(entry.input),
                output_cost_per_million: money6(entry.output),
                cache_read_cost_per_million: money6(entry.cache_read),
                cache_creation_cost_per_million: money6(entry.cache_write),
            },
        );
    }
    by_id.into_values().collect()
}

/// 纯解析：models.dev 响应体 → 本仓定价条目（全量文本模型，规范化 id 去重，第一家胜出）。
///
/// 不触网、不落盘；网络 / 形状容错由 [`sync_models_dev`] 包裹。
/// 生产同步走 [`flatten_models_dev`] + [`resolve_models_dev_selection`]；此函数保留给
/// 单测与潜在的离线全量解析入口。
#[allow(dead_code)]
pub fn parse_models_dev_pricing(body: &Value) -> Vec<PricingEntry> {
    entries_to_pricing(&flatten_models_dev(body))
}

/// 目录选择器数据：在扁平化基础上标注 `key`（provider/model 原始键）、`common`
/// （是否命中常见家族）、价格与发布日期，供前端 ModelsDevPickerDialog 使用。
pub fn catalog_models_dev(body: &Value) -> Value {
    let entries = flatten_models_dev(body);
    let common = get_common_model_keys(&entries);
    let mut providers: BTreeMap<String, Value> = BTreeMap::new();
    for entry in &entries {
        let provider = providers
            .entry(entry.provider_id.clone())
            .or_insert_with(|| {
                json!({
                    "id": entry.provider_id,
                    "name": entry.provider_name,
                    "models": [],
                })
            });
        if let Some(models) = provider.get_mut("models").and_then(Value::as_array_mut) {
            models.push(json!({
                "key": entry.key,
                "id": entry.model_id,
                "normalizedId": entry.normalized_id,
                "name": entry.model_name,
                "releaseDate": entry.release_date,
                "common": common.contains(&entry.key),
                "input": entry.input,
                "output": entry.output,
                "cacheRead": entry.cache_read,
                "cacheWrite": entry.cache_write,
                // 模型事实（移植 magpie model_facts）：未收录的字段为 null，不填假值。
                "facts": {
                    "contextWindow": entry.limit_context,
                    "maxOutput": entry.limit_output,
                    "toolCall": entry.tool_call,
                    "reasoning": entry.reasoning,
                    "attachment": entry.attachment,
                    "inputModalities": entry.input_modalities,
                    "outputModalities": entry.output_modalities,
                    "knowledge": entry.knowledge,
                    "openWeights": entry.open_weights,
                    "temperature": entry.temperature,
                },
            }));
        }
    }
    json!({ "providers": providers.into_values().collect::<Vec<_>>() })
}

/// 全量目录本地缓存路径（离线兜底）：`store_dir()/models_dev_catalog.json`。
fn catalog_cache_path() -> std::path::PathBuf {
    crate::modules::config::store_dir().join("models_dev_catalog.json")
}

/// 全量目录缓存信封：`{ fetchedAt, body }`，`body` 是 models.dev 原始 `api.json`。
fn cached_catalog_envelope(body: &Value, fetched_at: i64) -> Value {
    json!({ "fetchedAt": fetched_at, "body": body })
}

/// 读取本地缓存的全量目录；文件缺失 / 损坏 / 非对象一律返回 `None`（不报错）。
pub fn load_cached_models_dev_catalog() -> Option<(i64, Value)> {
    let bytes = std::fs::read(catalog_cache_path()).ok()?;
    let envelope: Value = serde_json::from_slice(&bytes).ok()?;
    let fetched_at = envelope.get("fetchedAt").and_then(Value::as_i64).unwrap_or(0);
    let body = envelope.get("body")?.clone();
    body.is_object().then_some((fetched_at, body))
}

/// 写入全量目录缓存（best-effort；失败只返回错误，不影响在线结果）。
pub fn save_cached_models_dev_catalog(body: &Value) -> Result<(), String> {
    let dir = crate::modules::config::store_dir();
    std::fs::create_dir_all(&dir).map_err(|error| format!("创建目录缓存失败：{error}"))?;
    let bytes = serde_json::to_vec(&cached_catalog_envelope(body, now_ms()))
        .map_err(|error| format!("序列化目录缓存失败：{error}"))?;
    crate::modules::state_store::write_bytes_atomic(catalog_cache_path(), &bytes)
        .map_err(|error| format!("写入目录缓存失败：{error}"))
}

/// 离线兜底：在线拉取失败时用缓存目录回包（`ok:false` 但带 `catalog` 与 `stale:true`）。
pub fn offline_catalog_fallback(cached: Option<&Value>, last_error: &str) -> Value {
    let catalog = cached.map(catalog_models_dev).unwrap_or_else(|| json!({ "providers": [] }));
    json!({
        "ok": false,
        "stale": cached.is_some(),
        "source": "offline-fallback",
        "lastError": last_error,
        "catalog": catalog,
    })
}

/// P5 models.dev **全量目录**入口（带本地缓存与离线兜底）。
///
/// - `refresh=true`：强制在线拉取，成功后写缓存；
/// - `refresh=false`：优先返回本地缓存（不触网），无缓存才在线拉取；
/// - 在线失败：有缓存则回 `offline_catalog_fallback`（`ok:false, stale:true, catalog`），
///   无缓存返回 `ok:false, catalog:{providers:[]}`，绝不崩、不清空缓存。
pub async fn catalog_models_dev_cached(store: &UsageStore, payload: &Value) -> Result<Value, String> {
    let _ = store;
    let refresh = payload.get("refresh").and_then(Value::as_bool).unwrap_or(false);
    let cached = load_cached_models_dev_catalog();
    if !refresh {
        if let Some((fetched_at, body)) = cached.clone() {
            return Ok(json!({
                "ok": true,
                "stale": false,
                "source": "cache",
                "fetchedAt": fetched_at,
                "lastError": Value::Null,
                "catalog": catalog_models_dev(&body),
            }));
        }
    }
    let body = crate::modules::config::http_request(MODELS_DEV_API_URL, "GET", None, None).await;
    let transport_code = body.get("code").and_then(Value::as_i64);
    let transport_failed = !transport_code.is_some_and(|code| (200..400).contains(&code));
    if transport_failed || !body.is_object() {
        let last_error = body
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("models.dev 响应无法解析")
            .to_string();
        return Ok(offline_catalog_fallback(cached.as_ref().map(|(_, body)| body), &last_error));
    }
    let _ = save_cached_models_dev_catalog(&body);
    Ok(json!({
        "ok": true,
        "stale": false,
        "source": "models.dev",
        "fetchedAt": now_ms(),
        "lastError": Value::Null,
        "catalog": catalog_models_dev(&body),
    }))
}

/// KeepFresh 后台刷新间隔：每小时检查一次新鲜度（6h 窗口由 `startup_sync_decision` 把关）。
pub const MODELS_DEV_KEEPFRESH_INTERVAL_SECS: u64 = 60 * 60;

/// KeepFresh 单次 tick：按 6h 新鲜度 / 开关判定，Due 时触发一次 `sync_models_dev`；
/// 离线失败会落在 `ok:false`，不抛错、不清本地价表与目录缓存。
pub async fn module_keepfresh_tick(store: &UsageStore) -> Value {
    let file = store.load_pricing_overrides();
    let meta = file.meta.as_ref();
    let decision = startup_sync_decision(
        meta.and_then(|m| m.auto_sync_enabled),
        meta.and_then(|m| m.last_sync_at),
        now_ms(),
    );
    match decision {
        StartupSyncDecision::Disabled => json!({ "ran": false, "decision": "disabled" }),
        StartupSyncDecision::Fresh => json!({ "ran": false, "decision": "fresh" }),
        StartupSyncDecision::Due => {
            let result = sync_models_dev(store, &json!({ "force": false })).await;
            json!({
                "ran": true,
                "decision": "due",
                "result": result.unwrap_or_else(|error| json!({ "ok": false, "lastError": error })),
            })
        }
    }
}

/// 默认 store 的 KeepFresh 单次 tick（宿主 / 测试使用）。
pub async fn models_dev_keepfresh_tick() -> Value {
    module_keepfresh_tick(&UsageStore::default_store()).await
}

/// 未强制时的跳过判定：显式关闭 或 6h 内已同步过 → 不打目录接口。
/// 纯函数，便于单测覆盖各分支而不触网（对照 cc-switch `modelsDevAutoSync.ts:78-84`）。
fn should_skip(auto_sync_enabled: Option<bool>, recent: bool, force: bool) -> bool {
    !force && (auto_sync_enabled == Some(false) || recent)
}

/// 启动级自动同步的纯判定结果（对照 cc-switch `modelsDevAutoSync.ts:78-84,156-166`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupSyncDecision {
    /// 显式 `autoSyncEnabled=false`：启动不请求目录接口。
    Disabled,
    /// 6h 内已成功同步（或缺省启用但新鲜）：不重复请求。
    Fresh,
    /// 启用且已过期 / 从未同步：应发起一次 `force=false` 同步。
    Due,
}

/// 启动时是否应同步 models.dev 的纯决策（不触网、不读盘，便于单测覆盖三分支）。
///
/// 与 [`should_skip`] 同口径：未强制时，显式关闭优先于新鲜度；缺省（`None`）按启用，
/// 但仍受 6h 窗口约束。`now_ms` 显式入参以便测试注入固定时钟。
pub fn startup_sync_decision(
    auto_sync_enabled: Option<bool>,
    last_sync_at: Option<i64>,
    now_ms: i64,
) -> StartupSyncDecision {
    if auto_sync_enabled == Some(false) {
        return StartupSyncDecision::Disabled;
    }
    let recent = last_sync_at
        .is_some_and(|t| now_ms.saturating_sub(t) < MODELS_DEV_STARTUP_SYNC_INTERVAL_MS);
    if recent {
        StartupSyncDecision::Fresh
    } else {
        StartupSyncDecision::Due
    }
}

/// 宿主层「启动是否触发 models.dev 同步」的纯判定（桌面 setup / server 无头宿主共用）。
///
/// 与 [`startup_sync_decision`] 的区别：后者从持久化时间戳推导新鲜度；本函数接收宿主
/// 已算好的 `recent` / `force` 布尔，便于不读盘的宿主策略判定与单测。
///
/// ★ `hidden`（`--hidden` 静默托盘启动）**显式不参与决策**：静默启动与普通启动走同一套
/// 口径 —— `force=true`（手动「立即同步」payload `force:true`）→ [`StartupSyncDecision::Due`]；
/// 否则显式 `autoSyncEnabled=false` → [`StartupSyncDecision::Disabled`]；6h 新鲜窗口内
/// `recent=true` → [`StartupSyncDecision::Fresh`]；其余 → [`StartupSyncDecision::Due`]。
/// 截图 demo 模式由宿主外层守卫（`src-tauri/src/lib.rs` setup 的 `if !is_screenshot_demo()`）
/// 排除，不在本函数职责内。v17.2 产品裁决 A：`--hidden` 保留触发 models.dev 同步
/// （只读价表同步，非账号签到 / 保活），但仍尊重开关与新鲜窗口。
// 宿主接线（src-tauri/src/lib.rs 启动流程）属共享文件，整合前在 core lib 内暂无调用方；
// 保留 pub 纯函数与单测，整合后即被使用。
#[allow(dead_code)]
pub fn should_trigger_startup_sync(
    hidden: bool,
    auto_sync_enabled: Option<bool>,
    recent: bool,
    force: bool,
) -> StartupSyncDecision {
    // `hidden` 只表达启动形态（静默托盘 vs 普通窗口），不改变价表同步策略；
    // 显式忽略以锁定「hidden 不参与决策」契约（见 hidden_does_not_change_startup_trigger_decision）。
    let _ = hidden;
    if force {
        return StartupSyncDecision::Due;
    }
    if auto_sync_enabled == Some(false) {
        return StartupSyncDecision::Disabled;
    }
    if recent {
        StartupSyncDecision::Fresh
    } else {
        StartupSyncDecision::Due
    }
}

/// 对比既有条目与新条目：价格四项是否有差异（字符串口径，与落盘格式一致）。
fn entry_differs(existing: &PricingEntry, next: &PricingEntry) -> bool {
    existing.input_cost_per_million != next.input_cost_per_million
        || existing.output_cost_per_million != next.output_cost_per_million
        || existing.cache_read_cost_per_million != next.cache_read_cost_per_million
        || existing.cache_creation_cost_per_million != next.cache_creation_cost_per_million
}

/// 在线价同步入口：拉取目录 → 合并进 `pricing.json` → 重算存量成本 → 通知前端。
///
/// 入参 `payload`：`{ force?: bool, autoSyncEnabled?: bool }`。
/// - `force = true`：手动「立即同步」，绕过新鲜度判断；
/// - `autoSyncEnabled` 显式 `true/false`：回写进 `pricing.json` 元信息，缺省沿用既有值（无既有值按启用）。
///
/// 新鲜度口径（对照 cc-switch `modelsDevAutoSync.ts:78-84`）：未强制时，显式关闭
/// 或 6h 内已成功同步过 → 不打目录接口，沿用本地价表，返回 `skipped:true`。
///
/// 返回 `{ ok, skipped, source, lastSyncAt, imported, changed, repriced, lastError? }`。
/// 网络 / 解析失败时不改动本地价表，`ok:false` 并带 `lastError`；成功时 `lastError:null`。
pub async fn sync_models_dev(store: &UsageStore, payload: &Value) -> Result<Value, String> {
    let mut file = store.load_pricing_overrides();
    let existing = file.meta.clone().unwrap_or_default();

    let force = payload.get("force").and_then(Value::as_bool).unwrap_or(false);
    let requested_enabled = payload.get("autoSyncEnabled").and_then(Value::as_bool);
    let auto_sync_enabled = requested_enabled.or(existing.auto_sync_enabled);

    let recent = existing.last_sync_at.is_some_and(|t| {
        now_ms().saturating_sub(t) < MODELS_DEV_STARTUP_SYNC_INTERVAL_MS
    });

    // 未强制：显式关闭 或 6h 内已同步过 → 跳过目录接口，本地价表原样保留。
    if should_skip(auto_sync_enabled, recent, force) {
        // 开关变更（显式传入 autoSyncEnabled）即使命中「已禁用 / 6h 新鲜度」而跳过网络，
        // 也必须把选择落盘：否则前端在「最近同步过 / 已禁用」时切换开关会被 skip 分支吞掉，
        // 重开抽屉又回到旧值（对齐 cc-switch modelsDevAutoSync 的 config 持久化语义）。
        if let Some(requested) = requested_enabled {
            let mut meta = file.meta.clone().unwrap_or_default();
            meta.auto_sync_enabled = Some(requested);
            if meta.source.is_none() {
                meta.source = Some("models.dev".to_string());
            }
            file.meta = Some(meta);
            store.save_pricing(&file)?;
        }
        return Ok(json!({
            "ok": true,
            "skipped": true,
            "force": false,
            "autoSyncEnabled": auto_sync_enabled,
            "source": existing.source.clone().unwrap_or_else(|| "models.dev".to_string()),
            "lastSyncAt": existing.last_sync_at,
            "lastError": existing.last_error,
            "imported": 0,
            "changed": 0,
            "repriced": 0,
        }));
    }

    let body = crate::modules::config::http_request(MODELS_DEV_API_URL, "GET", None, None).await;

    // 失败信封：`{ code: -1, message }`（网络错误）或 `{ code: 4xx/5xx, message }`；
    // 成功体为 models.dev 目录对象。Null / 非对象 / 负码一律按失败处理。
    let transport_code = body.get("code").and_then(Value::as_i64);
    let transport_failed = !transport_code.is_some_and(|code| (200..400).contains(&code));
    if transport_failed || !body.is_object() {
        let last_error = body
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("models.dev 响应无法解析")
            .to_string();
        return Ok(json!({
            "ok": false,
            "skipped": false,
            "source": "models.dev",
            "lastSyncAt": existing.last_sync_at,
            "lastError": last_error,
            "imported": 0,
            "changed": 0,
            "repriced": 0,
        }));
    }

    // 应用 ModelsDevAutoSyncPanel / PickerDialog 持久化的模型范围（对齐 cc-switch
    // resolveModelsDevSelection，键为原始 `providerId/modelId`）：
    // - selectedModelKeys：显式勾选，始终保留（不受 excluded 影响）；
    // - includeCommonModels：开启时纳入每族前 6 个常见模型；
    // - excludedCommonModelKeys：仅对 common 集合生效的排除黑名单。
    let entries = flatten_models_dev(&body);
    let include_common = file
        .meta
        .as_ref()
        .and_then(|m| m.include_common_models)
        .unwrap_or(true);
    let selected_keys = file
        .meta
        .as_ref()
        .and_then(|m| m.selected_model_keys.clone())
        .unwrap_or_default();
    let excluded_keys = file
        .meta
        .as_ref()
        .and_then(|m| m.excluded_common_model_keys.clone())
        .unwrap_or_default();
    let selected_entries = resolve_models_dev_selection(
        &entries,
        include_common,
        &selected_keys,
        &excluded_keys,
    );
    let parsed: Vec<PricingEntry> = entries_to_pricing(&selected_entries);
    if parsed.is_empty() {
        return Ok(json!({
            "ok": false,
            "skipped": false,
            "source": "models.dev",
            "lastSyncAt": existing.last_sync_at,
            "lastError": "models.dev 响应中无可计价模型（目录为空、形状不匹配或选中范围过滤后为空）",
            "imported": 0,
            "changed": 0,
            "repriced": 0,
        }));
    }

    let mut imported = 0u64;
    let mut changed = 0u64;
    for next in parsed {
        match file
            .entries
            .iter_mut()
            .find(|entry| entry.model_id.eq_ignore_ascii_case(&next.model_id))
        {
            Some(existing) => {
                if entry_differs(existing, &next) {
                    *existing = next;
                    changed += 1;
                }
            }
            None => {
                file.entries.push(next);
                imported += 1;
            }
        }
    }

    // 保留用户在选择器 / 设置里维护的模型范围配置，仅刷新同步状态字段。
    let prev_meta = file.meta.as_ref();
    file.meta = Some(PricingSyncMeta {
        last_sync_at: Some(now_ms()),
        source: Some("models.dev".to_string()),
        last_error: None,
        auto_sync_enabled,
        include_common_models: prev_meta.and_then(|m| m.include_common_models),
        selected_model_keys: prev_meta.and_then(|m| m.selected_model_keys.clone()),
        excluded_common_model_keys: prev_meta.and_then(|m| m.excluded_common_model_keys.clone()),
    });
    store.save_pricing(&file)?;

    // 合并 v4 覆盖价后按最新有效价表全量重算存量记录，并通知前端失效重取。
    let policies = crate::modules::v4_policies::load_v4_policies();
    let entries = effective_pricing_entries(&file.entries, &policies);
    let repriced = reprice_all_records(store, &entries, &policies)?;
    events::notify_records_changed();

    Ok(json!({
        "ok": true,
        "skipped": false,
        "force": true,
        "autoSyncEnabled": auto_sync_enabled,
        "source": "models.dev",
        "lastSyncAt": file.meta.as_ref().and_then(|meta| meta.last_sync_at),
        "imported": imported,
        "changed": changed,
        "repriced": repriced,
        "lastError": null,
    }))
}

/// 应用启动后台触发的 models.dev 自动同步（固定 `force=false`）。
///
/// 与 [`sync_models_dev`] 的区别：入口语义固定为「启动一次、不接受外部 payload」，
/// 先读持久化 meta 做纯判定 —— `Disabled` / `Fresh` 直接返回 skip 信封且**不触网**；
/// `Due` 复用完整 [`sync_models_dev`]（其内部会再判一次，竞态下也安全）。
/// 显式 `autoSyncEnabled=false` 与 6h 窗口均被尊重；网络 / 解析失败由底层包成
/// `ok:false`，本函数不抛错，供 Tauri setup / server 启动 `spawn` 后静默记录。
pub async fn models_dev_startup_sync_with_store(store: &UsageStore) -> Result<Value, String> {
    let file = store.load_pricing_overrides();
    let meta = file.meta.as_ref();
    let decision = startup_sync_decision(
        meta.and_then(|m| m.auto_sync_enabled),
        meta.and_then(|m| m.last_sync_at),
        now_ms(),
    );
    match decision {
        StartupSyncDecision::Disabled | StartupSyncDecision::Fresh => {
            let reason = match decision {
                StartupSyncDecision::Disabled => "disabled",
                StartupSyncDecision::Fresh => "fresh",
                StartupSyncDecision::Due => unreachable!(),
            };
            Ok(json!({
                "ok": true,
                "skipped": true,
                "startup": true,
                "reason": reason,
                "force": false,
                "autoSyncEnabled": meta.and_then(|m| m.auto_sync_enabled),
                "source": meta
                    .and_then(|m| m.source.clone())
                    .unwrap_or_else(|| "models.dev".to_string()),
                "lastSyncAt": meta.and_then(|m| m.last_sync_at),
            }))
        }
        StartupSyncDecision::Due => sync_models_dev(store, &json!({ "force": false })).await,
    }
}

/// 默认 store 的启动入口（Tauri setup / server `serve` 调用）。
pub async fn models_dev_startup_sync() -> Result<Value, String> {
    models_dev_startup_sync_with_store(&UsageStore::default_store()).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::usage_stats_model::PricingFile;

    fn fixture() -> Value {
        json!({
            "anthropic": {
                "name": "Anthropic",
                "models": {
                    "claude-opus-4": {
                        "name": "Claude Opus 4",
                        "cost": { "input": 15.0, "output": 75.0, "cache_read": 1.5, "cache_write": 18.75 }
                    },
                    "claude-haiku-4": {
                        "name": "Claude Haiku 4",
                        "cost": { "input": 1.0, "output": 5.0 }
                    }
                }
            },
            "openai": {
                "name": "OpenAI",
                "models": {
                    "gpt-4o": { "name": "GPT-4o", "cost": { "input": 2.5, "output": 10.0 } },
                    "whisper-1": { "name": "Whisper 1", "modalities": { "output": ["audio"] }, "cost": { "input": 0.006, "output": 0.006 } },
                    "bad-model": { "name": "Bad", "cost": { "input": "nope", "output": "nope" } },
                    "deprecated-model": { "name": "Old", "status": "deprecated", "cost": { "input": 1.0, "output": 2.0 } }
                }
            }
        })
    }

    #[test]
    fn catalog_cached_offline_fallback_keeps_catalog_and_marks_stale() {
        let body = fixture();
        let catalog = catalog_models_dev(&body);
        let providers = catalog["providers"].as_array().expect("providers 数组");
        assert_eq!(providers.len(), 2, "全量目录包含全部 provider（不按选择器裁剪）");
        let all_models: Vec<&str> = providers
            .iter()
            .flat_map(|provider| provider["models"].as_array().into_iter().flatten())
            .filter_map(|model| model["key"].as_str())
            .collect();
        assert!(all_models.iter().any(|key| key.ends_with("/gpt-4o")));
        assert!(all_models.iter().any(|key| key.ends_with("/claude-opus-4")));

        let fallback = offline_catalog_fallback(Some(&body), "network down");
        assert_eq!(fallback["ok"], false);
        assert_eq!(fallback["stale"], true);
        assert_eq!(fallback["source"], "offline-fallback");
        assert_eq!(fallback["lastError"], "network down");
        assert_eq!(fallback["catalog"]["providers"].as_array().unwrap().len(), 2);

        let empty = offline_catalog_fallback(None, "network down");
        assert_eq!(empty["ok"], false);
        assert_eq!(empty["stale"], false);
        assert_eq!(empty["catalog"]["providers"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn catalog_envelope_roundtrips_body_and_timestamp() {
        let body = fixture();
        let envelope = cached_catalog_envelope(&body, 1234);
        assert_eq!(envelope["fetchedAt"], 1234);
        assert_eq!(envelope["body"], body);
        let parsed: Value = serde_json::from_slice(&serde_json::to_vec(&envelope).unwrap()).unwrap();
        assert_eq!(parsed["body"]["openai"]["models"]["gpt-4o"]["name"], "GPT-4o");
    }

    #[test]
    fn parse_flattens_text_models_and_skips_non_text() {
        let entries = parse_models_dev_pricing(&fixture());
        let by_id: HashMap<_, _> = entries.iter().map(|e| (e.model_id.clone(), e)).collect();

        assert!(by_id.contains_key("claude-opus-4"));
        let opus = &by_id["claude-opus-4"];
        assert_eq!(opus.input_cost_per_million, "15.000000");
        assert_eq!(opus.output_cost_per_million, "75.000000");
        assert_eq!(opus.cache_read_cost_per_million, "1.500000");
        assert_eq!(opus.cache_creation_cost_per_million, "18.750000");

        assert!(by_id.contains_key("claude-haiku-4"));
        assert_eq!(by_id["claude-haiku-4"].cache_read_cost_per_million, "0.000000");
        assert!(by_id.contains_key("gpt-4o"));

        // whisper（音频转写）/ deprecated / 坏值（input 非数）必须剔除。
        assert!(!by_id.contains_key("whisper-1"));
        assert!(!by_id.contains_key("deprecated-model"));
        assert!(!by_id.contains_key("bad-model"));
    }

    #[test]
    fn normalize_strips_variant_and_marker() {
        assert_eq!(normalize_model_id("anthropic/claude-opus-4:beta"), "claude-opus-4");
        assert_eq!(normalize_model_id("gpt-4o[1m]"), "gpt-4o");
        assert_eq!(normalize_model_id("vendor/gpt-4o@mini"), "gpt-4o-mini");
    }

    #[test]
    fn parse_non_object_body_returns_empty() {
        assert!(parse_models_dev_pricing(&json!([1, 2, 3])).is_empty());
        assert!(parse_models_dev_pricing(&Value::Null).is_empty());
    }

    #[test]
    fn dedupe_keeps_first_provider_wins() {
        let body = json!({
            "provider-a": { "models": { "shared-model": { "cost": { "input": 1.0, "output": 2.0 } } } },
            "provider-b": { "models": { "shared-model": { "cost": { "input": 9.0, "output": 8.0 } } } }
        });
        let entries = parse_models_dev_pricing(&body);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].input_cost_per_million, "1.000000");
    }

    #[test]
    fn should_skip_covers_freshness_and_disabled_branches() {
        // 6h 内已同步：未强制 → 跳过（缺省按启用，仍受新鲜度约束）。
        assert!(should_skip(None, true, false));
        // 显式关闭：无论是否新近都跳过。
        assert!(should_skip(Some(false), false, false));
        assert!(should_skip(Some(false), true, false));
        // 显式启用且不新近 → 不跳过。
        assert!(!should_skip(Some(true), false, false));
        // 强制：绕过关闭与新鲜度判断。
        assert!(!should_skip(Some(false), true, true));
        assert!(!should_skip(Some(true), true, true));
    }

    #[tokio::test]
    async fn recent_sync_is_skipped_without_network() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = UsageStore::new(dir.path());
        let file = PricingFile {
            entries: vec![],
            meta: Some(PricingSyncMeta {
                last_sync_at: Some(now_ms()),
                source: Some("models.dev".to_string()),
                last_error: None,
                auto_sync_enabled: None,
                ..Default::default()
            }),
        };
        store.save_pricing(&file).expect("写既有定价文件");

        // 未强制 + 6h 内已同步 → 跳过目录接口；不触网，保留既有 lastSyncAt。
        let result = sync_models_dev(&store, &json!({})).await.expect("同步结果");
        assert_eq!(result["ok"], serde_json::Value::Bool(true));
        assert_eq!(result["skipped"], serde_json::Value::Bool(true));
        assert_eq!(result["lastSyncAt"], serde_json::Value::from(file.meta.as_ref().unwrap().last_sync_at));
    }

    #[tokio::test]
    async fn disabled_auto_sync_is_skipped_without_network() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = UsageStore::new(dir.path());
        let file = PricingFile {
            entries: vec![],
            meta: Some(PricingSyncMeta {
                last_sync_at: None,
                source: Some("models.dev".to_string()),
                last_error: None,
                auto_sync_enabled: Some(false),
                ..Default::default()
            }),
        };
        store.save_pricing(&file).expect("写既有定价文件");

        let result = sync_models_dev(&store, &json!({})).await.expect("同步结果");
        assert_eq!(result["skipped"], serde_json::Value::Bool(true));
        assert_eq!(result["lastSyncAt"], serde_json::Value::Null);
    }

    #[tokio::test]
    async fn skip_persists_requested_auto_sync_without_network() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = UsageStore::new(dir.path());
        store
            .save_pricing(&PricingFile { entries: vec![], meta: None })
            .expect("写空定价文件");

        // 显式关闭 + 未强制 → 禁用分支跳过网络；开关选择仍应落盘（不被 skip 吞掉）。
        let result = sync_models_dev(&store, &json!({ "autoSyncEnabled": false }))
            .await
            .expect("同步结果");
        assert_eq!(result["skipped"], serde_json::Value::Bool(true));
        assert_eq!(result["autoSyncEnabled"], serde_json::Value::Bool(false));

        let reloaded = store.load_pricing_overrides();
        assert_eq!(
            reloaded.meta.expect("meta 已写入").auto_sync_enabled,
            Some(false)
        );
    }

    #[tokio::test]
    async fn recent_skip_persists_requested_enable() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = UsageStore::new(dir.path());
        let file = PricingFile {
            entries: vec![],
            meta: Some(PricingSyncMeta {
                last_sync_at: Some(now_ms()),
                source: Some("models.dev".to_string()),
                last_error: None,
                auto_sync_enabled: Some(false),
                ..Default::default()
            }),
        };
        store.save_pricing(&file).expect("写既有定价文件");

        // 6h 内已同步 + 未强制 → 新鲜度跳过；显式开启仍应落盘。
        let result = sync_models_dev(&store, &json!({ "autoSyncEnabled": true }))
            .await
            .expect("同步结果");
        assert_eq!(result["skipped"], serde_json::Value::Bool(true));
        assert_eq!(result["autoSyncEnabled"], serde_json::Value::Bool(true));

        let reloaded = store.load_pricing_overrides();
        assert_eq!(reloaded.meta.unwrap().auto_sync_enabled, Some(true));
    }

    #[test]
    fn startup_decision_covers_disabled_fresh_due() {
        let now = 1_700_000_000_000i64;
        let fresh_ts = now - 10 * 60 * 1000; // 10 分钟前
        let stale_ts = now - 7 * 60 * 60 * 1000; // 7 小时前

        // 显式关闭：无论是否新鲜都 Disabled（开关优先于窗口）。
        assert_eq!(
            startup_sync_decision(Some(false), None, now),
            StartupSyncDecision::Disabled
        );
        assert_eq!(
            startup_sync_decision(Some(false), Some(fresh_ts), now),
            StartupSyncDecision::Disabled
        );
        // 缺省按启用，但 6h 内新鲜 ⇒ Fresh（不重复打目录接口）。
        assert_eq!(
            startup_sync_decision(None, Some(fresh_ts), now),
            StartupSyncDecision::Fresh
        );
        assert_eq!(
            startup_sync_decision(Some(true), Some(fresh_ts), now),
            StartupSyncDecision::Fresh
        );
        // 启用且过期 / 从未同步 ⇒ Due（需要同步时的判定，纯函数不触网）。
        assert_eq!(
            startup_sync_decision(Some(true), Some(stale_ts), now),
            StartupSyncDecision::Due
        );
        assert_eq!(startup_sync_decision(None, None, now), StartupSyncDecision::Due);
        assert_eq!(
            startup_sync_decision(Some(true), None, now),
            StartupSyncDecision::Due
        );
        // 边界：恰好 6h 不算新鲜（判定用严格 `<`）。
        let exactly_6h = now - MODELS_DEV_STARTUP_SYNC_INTERVAL_MS;
        assert_eq!(
            startup_sync_decision(Some(true), Some(exactly_6h), now),
            StartupSyncDecision::Due
        );
    }

    #[test]
    fn startup_sync_decision_requested_branches() {
        let now = 1_700_000_000_000i64;
        let fresh_ts = now - 10 * 60 * 1000;
        let stale_ts = now - 7 * 60 * 60 * 1000;

        // 显式关闭优先：无论是否新鲜都 Disabled（任务书 Some(false)→SkipDisabled）。
        assert_eq!(
            startup_sync_decision(Some(false), None, now),
            StartupSyncDecision::Disabled
        );
        assert_eq!(
            startup_sync_decision(Some(false), Some(fresh_ts), now),
            StartupSyncDecision::Disabled
        );
        // 缺省启用 + 新鲜 → Fresh（不发 HTTP；任务书 None+recent→Fresh）。
        assert_eq!(
            startup_sync_decision(None, Some(fresh_ts), now),
            StartupSyncDecision::Fresh
        );
        // 缺省启用 + 从未同步 / 过期 → Due（任务书 None+不新鲜→Sync/Due）。
        assert_eq!(startup_sync_decision(None, None, now), StartupSyncDecision::Due);
        assert_eq!(
            startup_sync_decision(None, Some(stale_ts), now),
            StartupSyncDecision::Due
        );
        // force 语义在 should_skip：强制绕过关闭与新鲜窗口（任务书 force→Force，按真实定义）。
        assert!(!should_skip(None, true, true));
        assert!(!should_skip(Some(false), true, true));
        assert!(!should_skip(Some(true), true, true));
    }

    #[test]
    fn hidden_does_not_change_startup_trigger_decision() {
        // v17.2 裁决 A：`--hidden` 静默启动与普通启动对同一组输入必须得到同一决策。
        for (auto, recent, force) in [
            (None, false, false),
            (None, true, false),
            (Some(false), false, false),
            (Some(false), true, false),
            (Some(true), false, false),
            (Some(true), true, false),
            (Some(false), true, true),
            (None, true, true),
        ] {
            let normal = should_trigger_startup_sync(false, auto, recent, force);
            let hidden = should_trigger_startup_sync(true, auto, recent, force);
            assert_eq!(
                normal, hidden,
                "hidden 不得改变决策: auto={auto:?} recent={recent} force={force}"
            );
        }

        // hidden=true 路径的显式分支断言。
        assert_eq!(
            should_trigger_startup_sync(true, Some(false), false, false),
            StartupSyncDecision::Disabled
        );
        assert_eq!(
            should_trigger_startup_sync(true, None, true, false),
            StartupSyncDecision::Fresh
        );
        assert_eq!(
            should_trigger_startup_sync(true, None, false, false),
            StartupSyncDecision::Due
        );
        // force 绕过禁用 / 新鲜窗口（手动强制同步）。
        assert_eq!(
            should_trigger_startup_sync(true, Some(false), true, true),
            StartupSyncDecision::Due
        );
    }

    #[tokio::test]
    async fn startup_sync_disabled_skips_without_network() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = UsageStore::new(dir.path());
        store
            .save_pricing(&PricingFile {
                entries: vec![],
                meta: Some(PricingSyncMeta {
                    last_sync_at: None,
                    source: Some("models.dev".to_string()),
                    last_error: None,
                    auto_sync_enabled: Some(false),
                    ..Default::default()
                }),
            })
            .expect("写定价文件");

        // 未启用 ⇒ 启动入口直接 skip，不触网（返回 reason=disabled）。
        let result = models_dev_startup_sync_with_store(&store)
            .await
            .expect("启动同步结果");
        assert_eq!(result["skipped"], serde_json::Value::Bool(true));
        assert_eq!(result["reason"], serde_json::Value::String("disabled".to_string()));
        assert_eq!(result["autoSyncEnabled"], serde_json::Value::Bool(false));
    }

    #[tokio::test]
    async fn startup_sync_fresh_skips_without_network() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = UsageStore::new(dir.path());
        let fresh_ts = now_ms();
        store
            .save_pricing(&PricingFile {
                entries: vec![],
                meta: Some(PricingSyncMeta {
                    last_sync_at: Some(fresh_ts),
                    source: Some("models.dev".to_string()),
                    last_error: None,
                    // 缺省启用，但 6h 内已同步 ⇒ 新鲜跳过。
                    auto_sync_enabled: None,
                    ..Default::default()
                }),
            })
            .expect("写定价文件");

        let result = models_dev_startup_sync_with_store(&store)
            .await
            .expect("启动同步结果");
        assert_eq!(result["skipped"], serde_json::Value::Bool(true));
        assert_eq!(result["reason"], serde_json::Value::String("fresh".to_string()));
        assert_eq!(result["lastSyncAt"], serde_json::Value::from(fresh_ts));
    }

    /* ── A2 任务2：include_common_models / selected / excluded 同口径单测 ── */

    fn provider_body(pid: &str, pname: &str, models: Vec<(String, Value)>) -> Value {
        let mut model_map = serde_json::Map::new();
        for (mid, m) in models {
            model_map.insert(mid, m);
        }
        let mut provider = serde_json::Map::new();
        provider.insert("name".to_string(), json!(pname));
        provider.insert("models".to_string(), Value::Object(model_map));
        let mut root = serde_json::Map::new();
        root.insert(pid.to_string(), Value::Object(provider));
        Value::Object(root)
    }

    fn dev_model(name: &str, release: &str, input: f64, output: f64) -> Value {
        json!({
            "name": name,
            "release_date": release,
            "cost": { "input": input, "output": output }
        })
    }

    #[test]
    fn common_family_picks_at_most_six_recent_per_family() {
        let mut models = Vec::new();
        // 8 个 claude 模型，发布日期递增；flatten 按日期倒序，每族只取前 6。
        for i in 0..8 {
            models.push((
                format!("claude-{i}"),
                dev_model(&format!("Claude {i}"), &format!("2026-01-{:02}", i + 1), 1.0, 2.0),
            ));
        }
        let body = provider_body("anthropic", "Anthropic", models);
        let entries = flatten_models_dev(&body);
        assert_eq!(entries.len(), 8);
        let common = get_common_model_keys(&entries);
        assert_eq!(common.len(), 6);
        assert!(common.contains("anthropic/claude-7"));
        assert!(!common.contains("anthropic/claude-0"));
    }

    #[test]
    fn common_family_requires_provider_and_prefix() {
        let body = json!({
            "anthropic": { "name": "Anthropic", "models": {
                "gpt-4o": { "name": "GPT", "cost": { "input": 1.0, "output": 2.0 } },
                "claude-opus-4": { "name": "Opus", "cost": { "input": 1.0, "output": 2.0 } }
            }},
            "openai": { "name": "OpenAI", "models": {
                "claude-3-5-sonnet": { "name": "Claude", "cost": { "input": 1.0, "output": 2.0 } },
                "gpt-4o": { "name": "GPT", "cost": { "input": 1.0, "output": 2.0 } }
            }}
        });
        let entries = flatten_models_dev(&body);
        let common = get_common_model_keys(&entries);
        assert!(common.contains("anthropic/claude-opus-4"));
        assert!(common.contains("openai/gpt-4o"));
        // 跨 provider / 跨前缀的组合不得命中。
        assert!(!common.contains("anthropic/gpt-4o"));
        assert!(!common.contains("openai/claude-3-5-sonnet"));
    }

    #[test]
    fn selection_explicit_keys_bypass_excluded_and_common_switch() {
        let body = json!({
            "anthropic": { "name": "Anthropic", "models": {
                "claude-opus-4": { "name": "Opus", "cost": { "input": 1.0, "output": 2.0 } },
                "claude-haiku-4": { "name": "Haiku", "cost": { "input": 1.0, "output": 2.0 } }
            }}
        });
        let entries = flatten_models_dev(&body);

        // include_common=true + excluded 排除 opus → 只剩 haiku（excluded 仅作用于 common）。
        let selected = resolve_models_dev_selection(
            &entries,
            true,
            &[],
            &["anthropic/claude-opus-4".to_string()],
        );
        let keys: Vec<&str> = selected.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(keys, vec!["anthropic/claude-haiku-4"]);

        // 显式 selected 不受 excluded 影响：opus 同时在排除名单仍保留；
        // include_common=true 时未被排除的 common（haiku）仍按并集自动纳入。
        let selected = resolve_models_dev_selection(
            &entries,
            true,
            &["anthropic/claude-opus-4".to_string()],
            &["anthropic/claude-opus-4".to_string()],
        );
        let keys: Vec<&str> = selected.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(keys.len(), 2);
        assert!(keys.contains(&"anthropic/claude-opus-4"));
        assert!(keys.contains(&"anthropic/claude-haiku-4"));

        // include_common=false 且无显式选择 → 空。
        assert!(resolve_models_dev_selection(&entries, false, &[], &[]).is_empty());

        // include_common=false 但显式选择 → 保留。
        let selected = resolve_models_dev_selection(
            &entries,
            false,
            &["anthropic/claude-haiku-4".to_string()],
            &[],
        );
        assert_eq!(selected.len(), 1);
    }

    #[test]
    fn flatten_sorts_by_release_date_desc_then_name() {
        let body = json!({
            "openai": { "name": "OpenAI", "models": {
                "gpt-old": { "name": "Zeta", "release_date": "2025-01-01", "cost": { "input": 1.0, "output": 2.0 } },
                "gpt-new": { "name": "Alpha", "release_date": "2026-01-01", "cost": { "input": 1.0, "output": 2.0 } },
                "gpt-mid": { "name": "Mid", "release_date": "2026-01-01", "cost": { "input": 1.0, "output": 2.0 } }
            }}
        });
        let entries = flatten_models_dev(&body);
        let ids: Vec<&str> = entries.iter().map(|e| e.model_id.as_str()).collect();
        assert_eq!(ids, vec!["gpt-new", "gpt-mid", "gpt-old"]);
    }

    #[test]
    fn entries_to_pricing_dedupes_normalized_first_wins() {
        let body = json!({
            "provider-a": { "models": { "shared-model": { "name": "A", "cost": { "input": 1.0, "output": 2.0 } } } },
            "provider-b": { "models": { "shared-model": { "name": "B", "cost": { "input": 9.0, "output": 8.0 } } } }
        });
        let entries = flatten_models_dev(&body);
        let pricing = entries_to_pricing(&entries);
        assert_eq!(pricing.len(), 1);
        assert_eq!(pricing[0].input_cost_per_million, "1.000000");
    }

    #[test]
    fn catalog_marks_key_common_and_costs() {
        let body = json!({
            "anthropic": { "name": "Anthropic", "models": {
                "claude-opus-4": { "name": "Claude Opus 4", "release_date": "2026-01-01", "cost": { "input": 15.0, "output": 75.0, "cache_read": 1.5, "cache_write": 18.75 } }
            }}
        });
        let catalog = catalog_models_dev(&body);
        let providers = catalog["providers"].as_array().expect("providers 数组");
        assert_eq!(providers.len(), 1);
        let model = &providers[0]["models"][0];
        assert_eq!(model["key"], "anthropic/claude-opus-4");
        assert_eq!(model["common"], true);
        assert_eq!(model["input"], 15.0);
        assert_eq!(model["cacheWrite"], 18.75);
    }

    #[test]
    fn text_modality_with_audio_is_rejected() {
        let body = json!({
            "openai": { "models": {
                "gpt-voice": { "name": "Voice", "modalities": { "output": ["text", "audio"] }, "cost": { "input": 1.0, "output": 2.0 } }
            }}
        });
        assert!(flatten_models_dev(&body).is_empty());
    }

    #[test]
    fn model_facts_capture_limits_capabilities_and_modalities() {
        let body = json!({
            "anthropic": { "name": "Anthropic", "models": {
                "claude-opus-4": {
                    "name": "Claude Opus 4",
                    "release_date": "2026-01-01",
                    "cost": { "input": 15.0, "output": 75.0 },
                    "limit": { "context": 200000, "output": 32000 },
                    "tool_call": true,
                    "reasoning": true,
                    "attachment": true,
                    "modalities": { "input": ["Text", "image"], "output": ["text"] },
                    "knowledge": "2025-03",
                    "open_weights": false,
                    "temperature": true
                }
            }}
        });
        let catalog = catalog_models_dev(&body);
        let facts = &catalog["providers"][0]["models"][0]["facts"];
        assert_eq!(facts["contextWindow"], 200000);
        assert_eq!(facts["maxOutput"], 32000);
        assert_eq!(facts["toolCall"], true);
        assert_eq!(facts["reasoning"], true);
        assert_eq!(facts["attachment"], true);
        assert_eq!(facts["inputModalities"], json!(["text", "image"]));
        assert_eq!(facts["outputModalities"], json!(["text"]));
        assert_eq!(facts["knowledge"], "2025-03");
        assert_eq!(facts["openWeights"], false);
        assert_eq!(facts["temperature"], true);
    }

    #[test]
    fn model_facts_are_null_when_models_dev_does_not_say() {
        let body = json!({
            "openai": { "models": {
                "gpt-x": { "name": "GPT X", "cost": { "input": 1.0, "output": 2.0 }, "limit": { "context": 0 } }
            }}
        });
        let catalog = catalog_models_dev(&body);
        let facts = &catalog["providers"][0]["models"][0]["facts"];
        assert!(facts["contextWindow"].is_null(), "0 上限不得当成已知事实");
        assert!(facts["reasoning"].is_null());
        assert_eq!(facts["inputModalities"], json!([]));
    }
}
