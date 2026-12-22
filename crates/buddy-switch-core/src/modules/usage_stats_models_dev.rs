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

use std::collections::HashMap;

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

/// 模型是否应进入计价表：未弃用、非非文本标记、输出模态含 text（或缺省放行）。
fn is_text_pricing_model(model_id: &str, model: &Value) -> bool {
    if model.get("status").and_then(Value::as_str) == Some("deprecated") {
        return false;
    }
    let name = model.get("name").and_then(Value::as_str).unwrap_or("");
    let haystack = format!("{model_id} {name}").to_lowercase();
    if NON_TEXT_MARKERS.iter().any(|marker| haystack.contains(marker)) {
        return false;
    }
    // 输出模态：显式给出但不含 text → 跳过；未给出（旧条目）按文本放行。
    if let Some(output) = model
        .get("modalities")
        .and_then(|m| m.get("output"))
        .and_then(Value::as_array)
    {
        let has_text = output.iter().any(|modality| {
            modality
                .as_str()
                .map(|s| s.eq_ignore_ascii_case("text"))
                .unwrap_or(false)
        });
        if !has_text {
            return false;
        }
    }
    true
}

/// 纯解析：models.dev 响应体 → 本仓定价条目（规范化 id 去重，第一家供应商胜出）。
///
/// 不触网、不落盘；网络 / 形状容错由 [`sync_models_dev`] 包裹。
pub fn parse_models_dev_pricing(body: &Value) -> Vec<PricingEntry> {
    let Some(providers) = body.as_object() else {
        return Vec::new();
    };
    let mut by_id: HashMap<String, PricingEntry> = HashMap::new();
    for (_provider_id, provider) in providers {
        let Some(models) = provider
            .get("models")
            .and_then(Value::as_object)
        else {
            continue;
        };
        for (raw_model_id, model) in models {
            if !is_text_pricing_model(raw_model_id, model) {
                continue;
            }
            let cost = model.get("cost").unwrap_or(&Value::Null);
            let Some(input) = cost_opt(cost, "input") else { continue };
            let Some(output) = cost_opt(cost, "output") else { continue };
            // 输入 / 输出都为 0 的条目不计价；缓存价缺省按 0。
            if input == 0.0 && output == 0.0 {
                continue;
            }
            let normalized = normalize_model_id(raw_model_id);
            if normalized.is_empty() || by_id.contains_key(&normalized) {
                continue;
            }
            let display_name = model
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or(raw_model_id)
                .to_string();
            by_id.insert(
                normalized.clone(),
                PricingEntry {
                    model_id: normalized,
                    display_name,
                    input_cost_per_million: money6(input),
                    output_cost_per_million: money6(output),
                    cache_read_cost_per_million: money6(cost_opt(cost, "cache_read").unwrap_or(0.0)),
                    cache_creation_cost_per_million: money6(cost_opt(cost, "cache_write").unwrap_or(0.0)),
                },
            );
        }
    }
    by_id.into_values().collect()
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

    let parsed = parse_models_dev_pricing(&body);
    if parsed.is_empty() {
        return Ok(json!({
            "ok": false,
            "skipped": false,
            "source": "models.dev",
            "lastSyncAt": existing.last_sync_at,
            "lastError": "models.dev 响应中无可计价模型（目录为空或形状不匹配）",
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

    file.meta = Some(PricingSyncMeta {
        last_sync_at: Some(now_ms()),
        source: Some("models.dev".to_string()),
        last_error: None,
        auto_sync_enabled,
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
                    "bad-model": { "name": "Bad", "cost": { "input": "nope", "output": 2.0 } },
                    "deprecated-model": { "name": "Old", "status": "deprecated", "cost": { "input": 1.0, "output": 2.0 } }
                }
            }
        })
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
}
