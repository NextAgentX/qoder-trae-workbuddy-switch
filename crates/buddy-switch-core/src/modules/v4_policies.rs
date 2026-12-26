//! v4 控制面轻量持久化（S5 残余）：RealRoutingPage / RealAutomationPage /
//! RealTrustPage / RealSettingsPage 的路由规则、中间件、路由组、自动化规则、
//! 隐私遮罩、出站策略与 UI 偏好。
//!
//! ## 落盘
//! `<store_dir>/v4-policies.json`：单 JSON 对象，pretty 格式，经
//! [`state_store::write_bytes_atomic`] 临时文件 + rename 原子覆盖写
//! （与 `app_prefs.json` / `notify.json` 同一模式与命名风格）。
//!
//! ## 边界（诚实声明，勿夸大）
//! - 这是 **v4 前端控制面配置的轻量真实持久化**：保存即落本机 JSON，刷新 / 重启后回读；
//! - 它**不是网关真实执行引擎**：路由规则 / 中间件 / 遮罩 / 出站策略不会被网关数据面执行；
//!   What-if 仿真在前端基于已保存规则做确定性回放（`src/v4/features/policies/whatif.ts`），
//!   不声称是网关真实仿真；
//! - 后端只做基础校验（JSON 对象 / 体积上限 / 已知字段形状），不做业务语义裁决；
//! - 读取永不失败：文件缺失 / 损坏 / 字段非法一律回落 [`default_policies`]（与 app_prefs 同策略）。

use std::path::Path;

use serde_json::{json, Value};

use super::config::store_dir;
use super::state_store;

/// 状态文件名（store_dir 根下，与 `app_prefs.json` / `notify.json` 同级）。
pub const FILE_NAME: &str = "v4-policies.json";

/// 单次保存的序列化体积上限（256 KiB）：控制面配置是小 JSON，超限直接拒绝。
const MAX_BYTES: usize = 256 * 1024;

/// 第六轮 §1：在线汇率多源回退的默认来源规格 `(source_id, url_template)`。
///
/// `{base}` 占位符由双宿主（server/tauri）替换为记账本位币；顺序即回退顺序。
/// 生产侧可用环境变量 `BUDDY_SWITCH_FX_API_BASE` / `BUDDY_SWITCH_FX_BACKUP_BASE`
/// 覆盖前两源的 host（见契约 §1），core 只提供默认规格与纯解析函数。
pub const FX_SOURCE_SPECS: &[(&str, &str)] = &[
    ("open.er-api.com", "https://open.er-api.com/v6/latest/{base}"),
    ("api.frankfurter.app", "https://api.frankfurter.app/latest?from={base}"),
];

/// 规范默认结构：所有集合为空；隐私遮罩是内置默认启用的插件，其余保守开关关闭。
///
/// 前端 `src/lib/api/policies.ts` 的 `V4Policies` 类型与 `screenshot-demo.ts`
/// 的 `get_v4_policies` 演示返回必须与本结构逐段对齐。
pub fn default_policies() -> Value {
    json!({
        "schemaVersion": 1,
        "routing": {
            "rules": [],
            "middleware": [],
            "middlewareOrder": [],
            "middlewareTimeout": {},
            "routeGroups": []
        },
        "automation": {
            "autoRules": [],
            "autoRuns": []
        },
        "privacy": {
            "maskOn": true,
            "maskMode": "mask",
            "maskModel": false,
            "maskCustom": [],
            "egress": []
        },
        "ui": {
            "compact": false
        },
        // 未接入后端插件目录的 Agent 开关（19 个）的真实持久化：id → bool。
        // 后端插件目录里有真实条目的（如 mcode → minimax-code）仍走 set_plugin_enabled。
        "agentPlugins": {
            "enabled": {}
        },
        // 项目配置（.buddy/profile.json 语义的 v4 控制面持久化）：
        // activeProject 为空串表示未绑定；projects 每项 { id, name, path, profile, overlay }，
        // profile / overlay 是用户编辑的 JSON 文本（后端只存文本，不解析业务语义）。
        "config": {
            "activeProject": "",
            "projects": []
        },
        // A5 订阅台账：items 每项 { id,name,provider,plan,monthlyCost,currency,quotaUsd,
        // startDate,renewDay,note,enabled }；后端只做形状归一，不做业务裁决。
        "subscriptions": { "items": [] },
        // A9 提示词 / 预设（本地策略与视图配置，不宣称网络同步能力）。
        "prompts": { "items": [] },
        "presets": { "items": [] },
        // A9 E2EE：仅本地开关与配置；algorithm 固定 aes-256-gcm，endpoint 为配置占位，
        // 本模块不实现任何网络同步 / 加解密执行。
        "sync": {
            "e2eeEnabled": false,
            "algorithm": "aes-256-gcm",
            "endpoint": null
        },
        // A9 远程只读：本地开关 + 配对码占位（不实现远程访问）。
        "remoteReadonly": {
            "enabled": false,
            "pairingCode": null
        },
        // A9 风险标签：tags 每项 { id,label,tone }。
        "riskTags": { "tags": [] },
        // 三.4 多币种（仅 core 存储与归一化；UI 换算归 B3a）：
        // baseCurrency 为记账本位币（ISO 4217 三字母，默认 CNY）；
        // fxRates 为「1 单位外币 = 多少 baseCurrency」的汇率表，如 { "USD": 7.18 }。
        "finance": {
            "baseCurrency": "CNY",
            "fxRates": {},
            // 第五轮：最近一次 FX 刷新的 UTC RFC3339 秒精度时间；缺省 null。
            "fetchedAt": null,
            // 第六轮 §1：在线汇率多源回退的刷新时间与成功来源 id；缺省 null。
            "fxFetchedAt": null,
            "fxSource": null
        },
        // 第四轮 forecast 账期口径：billingCycleStartDay 为账期起始日（1..=28）；
        // 默认 1 = 自然月（与旧行为完全一致），非法值在 normalize 回落 1。
        // 第五轮：followSubscriptionId 命中订阅时以其 renewDay 为账期锚点；缺省 null。
        "forecast": {
            "billingCycleStartDay": 1,
            "followSubscriptionId": null
        },
        // 第五轮：自定义模型单价覆盖（计费最高优先级）；键为模型 id（trim 后非空）。
        "pricing": {
            "modelOverrides": {}
        }
    })
}

/// 取对象字段为数组；缺失 / 类型不符回落空数组（不做逐条深校验，轻量持久化）。
fn as_array(obj: Option<&Value>, key: &str) -> Vec<Value> {
    obj.and_then(|o| o.get(key))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// 取对象字段为「对象数组」；缺失 / 非数组 / 数组内非对象元素一律丢弃（A5/A9 列表段）。
fn as_object_array(obj: Option<&Value>, key: &str) -> Vec<Value> {
    obj.and_then(|o| o.get(key))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| item.is_object())
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// 取对象字段为可空字符串：缺失 / 非字符串 / 空白 → `None`（A9 endpoint / pairingCode）。
fn as_opt_str(obj: Option<&Value>, key: &str) -> Option<String> {
    obj.and_then(|o| o.get(key))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// 取对象字段为布尔；缺失 / 类型不符回落 `default`。
fn as_bool(obj: Option<&Value>, key: &str, default: bool) -> bool {
    // A4-08：收敛到 modules::jsonutil（严格 bool，非 bool 回落 default）。
    crate::modules::jsonutil::bool_field_or(obj, key, default)
}

/// 取对象字段为字符串；缺失 / 类型不符回落 `default`。
fn as_str(obj: Option<&Value>, key: &str, default: &str) -> String {
    // A4-08：收敛到 modules::jsonutil（刻意不 trim，保留原值空格）。
    crate::modules::jsonutil::str_field_or(obj, key, default)
}

/// 取 `{id: bool}` 形式的开关表（Agent 插件开关持久化）；只保留布尔值，非布尔键丢弃。
fn as_bool_map(obj: Option<&Value>, key: &str) -> Value {
    let mut out = serde_json::Map::new();
    if let Some(map) = obj.and_then(|o| o.get(key)).and_then(Value::as_object) {
        for (k, v) in map {
            if let Some(flag) = v.as_bool() {
                out.insert(k.clone(), json!(flag));
            }
        }
    }
    Value::Object(out)
}

/// 取遮罩模式枚举；只接受 `mask` / `warn` / `block`，其余回落 `default`。
fn as_mask_mode(obj: Option<&Value>, key: &str, default: &str) -> String {
    match obj.and_then(|o| o.get(key)).and_then(Value::as_str) {
        Some(mode @ ("mask" | "warn" | "block")) => mode.to_string(),
        _ => default.to_string(),
    }
}

/// 取 `{id: number}` 形式的超时表；只保留值为非负数字的键。
fn as_number_map(obj: Option<&Value>, key: &str) -> Value {
    let mut out = serde_json::Map::new();
    if let Some(map) = obj.and_then(|o| o.get(key)).and_then(Value::as_object) {
        for (k, v) in map {
            if let Some(n) = v.as_u64() {
                out.insert(k.clone(), json!(n));
            }
        }
    }
    Value::Object(out)
}

/// 取本位币代码：trim + 大写后必须是 3 个 ASCII 字母（ISO 4217 形状），否则回落 `CNY`。
fn normalize_base_currency(obj: Option<&Value>, key: &str) -> String {
    let raw = obj
        .and_then(|o| o.get(key))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let upper = raw.to_ascii_uppercase();
    if upper.len() == 3 && upper.chars().all(|c| c.is_ascii_alphabetic()) {
        upper
    } else {
        "CNY".to_string()
    }
}

/// 取汇率表 `{ [currency]: number }`：键必须是 3 字母货币码，值必须是有限且 `> 0` 的数；
/// 非法键 / `<= 0` / NaN / 非数字一律剔除（不做汇率来源校验，仅保证存储形状与正值）。
fn as_fx_rates(obj: Option<&Value>, key: &str) -> Value {
    let mut out = serde_json::Map::new();
    if let Some(map) = obj.and_then(|o| o.get(key)).and_then(Value::as_object) {
        for (currency, rate) in map {
            let code = currency.trim().to_ascii_uppercase();
            let valid_key = code.len() == 3 && code.chars().all(|c| c.is_ascii_alphabetic());
            let Some(value) = rate.as_f64() else { continue };
            if valid_key && value.is_finite() && value > 0.0 {
                out.insert(code, json!(value));
            }
        }
    }
    Value::Object(out)
}

/// 归一化：以默认结构为底，只受理已知段与已知字段形状；未知键丢弃、错型回落默认。
///
/// 保存时整体覆盖写文件，但写入前先过一遍归一化，保证磁盘产物始终是规范形状
/// （前端回读值即此函数返回值，不假装写入了未校验的内容）。
pub fn normalize(input: &Value) -> Value {
    let Some(root) = input.as_object() else {
        return default_policies();
    };
    let routing = root.get("routing");
    let automation = root.get("automation");
    let privacy = root.get("privacy");
    let ui = root.get("ui");
    let agent_plugins = root.get("agentPlugins");
    let config = root.get("config");
    let subscriptions = root.get("subscriptions");
    let prompts = root.get("prompts");
    let presets = root.get("presets");
    let sync = root.get("sync");
    let remote_readonly = root.get("remoteReadonly");
    let risk_tags = root.get("riskTags");
    let finance = root.get("finance");
    let forecast = root.get("forecast");
    let pricing = root.get("pricing");

    json!({
        "schemaVersion": 1,
        "routing": {
            "rules": as_array(routing, "rules"),
            "middleware": as_array(routing, "middleware"),
            "middlewareOrder": as_array(routing, "middlewareOrder"),
            "middlewareTimeout": as_number_map(routing, "middlewareTimeout"),
            "routeGroups": as_array(routing, "routeGroups")
        },
        "automation": {
            "autoRules": as_array(automation, "autoRules"),
            "autoRuns": as_array(automation, "autoRuns")
        },
        "privacy": {
            "maskOn": as_bool(privacy, "maskOn", true),
            "maskMode": as_mask_mode(privacy, "maskMode", "mask"),
            "maskModel": as_bool(privacy, "maskModel", false),
            "maskCustom": as_array(privacy, "maskCustom"),
            "egress": as_array(privacy, "egress")
        },
        "ui": {
            "compact": as_bool(ui, "compact", false)
        },
        "agentPlugins": {
            "enabled": as_bool_map(agent_plugins, "enabled")
        },
        "config": {
            "activeProject": as_str(config, "activeProject", ""),
            "projects": as_array(config, "projects")
        },
        // A5/A9：新段缺省补空 / 错型回落，老数据无这些键时 normalize 自动补默认。
        // 第六轮 §4：subscriptions.items 额外清洗 billingCycle/anchorDate/cycleDays。
        "subscriptions": normalize_subscriptions(subscriptions),
        "prompts": {
            "items": as_object_array(prompts, "items")
        },
        "presets": {
            "items": as_object_array(presets, "items")
        },
        "sync": {
            "e2eeEnabled": as_bool(sync, "e2eeEnabled", false),
            // 仅接受固定算法；其它值（含未来算法名）回落 aes-256-gcm，避免前端拿到未实现值。
            "algorithm": match sync.and_then(|s| s.get("algorithm")).and_then(Value::as_str) {
                Some("aes-256-gcm") => "aes-256-gcm",
                _ => "aes-256-gcm",
            },
            "endpoint": as_opt_str(sync, "endpoint")
        },
        "remoteReadonly": {
            "enabled": as_bool(remote_readonly, "enabled", false),
            "pairingCode": as_opt_str(remote_readonly, "pairingCode")
        },
        "riskTags": {
            "tags": as_object_array(risk_tags, "tags")
        },
        // 三.4 多币种：缺段补默认；非法本位币回落 CNY，非法汇率剔除。
        "finance": {
            "baseCurrency": normalize_base_currency(finance, "baseCurrency"),
            "fxRates": as_fx_rates(finance, "fxRates"),
            "fetchedAt": as_opt_str(finance, "fetchedAt"),
            // 第六轮 §1：fxFetchedAt/fxSource 同 fetchedAt 口径（trim 非空才保留）。
            "fxFetchedAt": as_opt_str(finance, "fxFetchedAt"),
            "fxSource": as_opt_str(finance, "fxSource")
        },
        // 第四轮 forecast 账期：缺段补默认 1；非整数 / 越界 / 字符串一律回落 1（老数据兼容）。
        "forecast": {
            "billingCycleStartDay": normalize_billing_cycle_start_day(forecast),
            "followSubscriptionId": as_opt_str(forecast, "followSubscriptionId")
        },
        // 第五轮：自定义模型价格覆盖；非法条目整条剔除，不整体失败。
        "pricing": {
            "modelOverrides": normalize_model_overrides(pricing)
        }
    })
}

/// 第六轮 §4：归一化 `subscriptions.items[]` 的账期三字段。
///
/// 仅清洗 `billingCycle`（白名单 monthly/quarterly/yearly/custom，小写归一）、
/// `anchorDate`（trim 非空且为合法 `YYYY-MM-DD`；是否 <= 今天由 forecast 层按固定 today 判定）、
/// `cycleDays`（整数 1..=366）；缺失字段**不新增键**（旧条目形状不变），其余字段原样保留。
fn normalize_subscriptions(value: Option<&Value>) -> Value {
    let mut items = Vec::new();
    let Some(arr) = value
        .and_then(|v| v.get("items"))
        .and_then(Value::as_array)
    else {
        return json!({ "items": items });
    };
    for raw in arr {
        let Some(mut item) = raw.as_object().cloned() else { continue };
        if let Some(billing_cycle) = item
            .get("billingCycle")
            .and_then(Value::as_str)
            .map(str::trim)
            .map(str::to_ascii_lowercase)
        {
            if matches!(
                billing_cycle.as_str(),
                "monthly" | "quarterly" | "yearly" | "custom"
            ) {
                item.insert("billingCycle".to_string(), json!(billing_cycle));
            } else {
                item.remove("billingCycle");
            }
        }
        if let Some(anchor_date) = item
            .get("anchorDate")
            .and_then(Value::as_str)
            .map(str::trim)
        {
            let valid = !anchor_date.is_empty()
                && chrono::NaiveDate::parse_from_str(anchor_date, "%Y-%m-%d").is_ok();
            if valid {
                item.insert("anchorDate".to_string(), json!(anchor_date));
            } else {
                item.remove("anchorDate");
            }
        }
        if let Some(cycle_days) = item.get("cycleDays").and_then(Value::as_u64) {
            if (1..=366).contains(&cycle_days) {
                item.insert("cycleDays".to_string(), json!(cycle_days));
            } else {
                item.remove("cycleDays");
            }
        }
        items.push(Value::Object(item));
    }
    json!({ "items": items })
}

/// 归一化 `pricing.modelOverrides`（第六轮 §2 扩展 cacheWrite + 阶梯价）：
///
/// - 键 trim 后非空；`inputPer1M`/`outputPer1M` 必须是有限且 `>= 0` 的数（否则整条剔除）；
/// - `cachedPer1M` 缺失 / 非法时回落为 `inputPer1M`（归一化输出总是写 `cachedPer1M`）；
/// - `cacheWritePer1M` 仅当输入提供且有限 `>= 0` 时写出（缺省不写 = 计价 0，保持第五轮行为）；
/// - `tiers` 可选数组：每档 `{aboveInputTokens: 有限且 >0, inputPer1M, outputPer1M 有限 >=0,
///   cachedPer1M?: 缺省=tier.inputPer1M, cacheWritePer1M?: 仅合法时写出}`，非法档剔除；
///   按 `aboveInputTokens` 升序、同阈值后者胜；结果为空则**不写** `tiers` 键。
///   非对象 / 非法值丢弃，不整体失败。
fn normalize_model_overrides(obj: Option<&Value>) -> Value {
    let mut out = serde_json::Map::new();
    let Some(map) = obj
        .and_then(|o| o.get("modelOverrides"))
        .and_then(Value::as_object)
    else {
        return Value::Object(out);
    };
    for (raw_key, entry) in map {
        let key = raw_key.trim();
        if key.is_empty() {
            continue;
        }
        let Some(entry) = entry.as_object() else { continue };
        let Some(input) = entry.get("inputPer1M").and_then(Value::as_f64) else { continue };
        let Some(output) = entry.get("outputPer1M").and_then(Value::as_f64) else { continue };
        if !input.is_finite() || input < 0.0 || !output.is_finite() || output < 0.0 {
            continue;
        }
        // cachedPer1M 缺省 / 非有限 / 负值 → 回落 inputPer1M。
        let cached = entry
            .get("cachedPer1M")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(input);
        let mut normalized = serde_json::Map::new();
        normalized.insert("inputPer1M".to_string(), json!(input));
        normalized.insert("outputPer1M".to_string(), json!(output));
        normalized.insert("cachedPer1M".to_string(), json!(cached));
        // cacheWritePer1M：仅提供且合法时写出（缺省不写，计价按 0）。
        if let Some(cache_write) = entry
            .get("cacheWritePer1M")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
        {
            normalized.insert("cacheWritePer1M".to_string(), json!(cache_write));
        }
        // tiers：非法档剔除、同阈值后者胜、按阈值升序；空数组不写键。
        if let Some(tiers_raw) = entry.get("tiers").and_then(Value::as_array) {
            let mut tiers: Vec<(f64, Value)> = Vec::new();
            for tier in tiers_raw {
                let Some(tier) = tier.as_object() else { continue };
                let Some(threshold) = tier
                    .get("aboveInputTokens")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite() && *v > 0.0)
                else {
                    continue;
                };
                let Some(tier_input) = tier.get("inputPer1M").and_then(Value::as_f64) else {
                    continue;
                };
                let Some(tier_output) = tier.get("outputPer1M").and_then(Value::as_f64) else {
                    continue;
                };
                if !tier_input.is_finite()
                    || tier_input < 0.0
                    || !tier_output.is_finite()
                    || tier_output < 0.0
                {
                    continue;
                }
                let tier_cached = tier
                    .get("cachedPer1M")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite() && *v >= 0.0)
                    .unwrap_or(tier_input);
                let mut tier_norm = serde_json::Map::new();
                tier_norm.insert("aboveInputTokens".to_string(), json!(threshold));
                tier_norm.insert("inputPer1M".to_string(), json!(tier_input));
                tier_norm.insert("outputPer1M".to_string(), json!(tier_output));
                tier_norm.insert("cachedPer1M".to_string(), json!(tier_cached));
                if let Some(tier_cache_write) = tier
                    .get("cacheWritePer1M")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite() && *v >= 0.0)
                {
                    tier_norm.insert("cacheWritePer1M".to_string(), json!(tier_cache_write));
                }
                // 同阈值后者胜：先移除旧阈值档，再压入新档。
                tiers.retain(|(existing, _)| *existing != threshold);
                tiers.push((threshold, Value::Object(tier_norm)));
            }
            tiers.sort_by(|a, b| {
                a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal)
            });
            if !tiers.is_empty() {
                let array: Vec<Value> = tiers.into_iter().map(|(_, value)| value).collect();
                normalized.insert("tiers".to_string(), Value::Array(array));
            }
        }
        out.insert(key.to_string(), Value::Object(normalized));
    }
    Value::Object(out)
}

/// 解析 FX 刷新响应（双宿主复用的纯函数，第六轮 §1 多源兼容）。
///
/// 兼容两种上游形状：
/// - open.er-api.com：`{ result: "success", base, rates: {...} }`；
/// - api.frankfurter.app：`{ base, date, rates: {...} }`（**无 `result` 键**）。
///
/// 规则：`rates` 必须是对象；若 body 含 `result` 键则其值必须等于 `"success"`
/// （缺失 `result` 键不校验，以兼容 frankfurter）；若 body 含字符串 `base` 键，
/// 则必须与 `base_currency` 大小写不敏感相等；丢弃 base 自身、非数 / 非有限 / `<= 0`
/// 的汇率；把上游「1 base = rate 外币」反转为「1 外币 = 1/rate base」并四舍五入到 6 位小数；
/// 反转后为空（无有效汇率）视为错误。
pub fn parse_fx_refresh_response(
    base_currency: &str,
    body: &Value,
) -> Result<std::collections::BTreeMap<String, f64>, String> {
    // 含 result 键时必须为 "success"；无该键（frankfurter）放行。
    if let Some(result_value) = body.get("result") {
        if result_value.as_str() != Some("success") {
            return Err(format!("FX 刷新响应 result 非 success：{result_value:?}"));
        }
    }
    // 含字符串 base 键时必须与请求本位币大小写不敏感一致。
    if let Some(body_base) = body.get("base").and_then(Value::as_str) {
        if !body_base.trim().eq_ignore_ascii_case(base_currency.trim()) {
            return Err(format!(
                "FX 刷新响应 base 不匹配：请求 {base_currency:?}，响应 {body_base:?}"
            ));
        }
    }
    let rates = body
        .get("rates")
        .and_then(Value::as_object)
        .ok_or_else(|| "FX 刷新响应缺少 rates 对象".to_string())?;
    let base = base_currency.trim().to_ascii_uppercase();
    let mut out = std::collections::BTreeMap::new();
    for (code, rate) in rates {
        let code = code.trim().to_ascii_uppercase();
        if code.is_empty() || code == base {
            continue;
        }
        let Some(rate) = rate.as_f64() else { continue };
        if !rate.is_finite() || rate <= 0.0 {
            continue;
        }
        let inverted = (1.0 / rate * 1_000_000.0).round() / 1_000_000.0;
        out.insert(code, inverted);
    }
    if out.is_empty() {
        return Err("FX 刷新响应无有效汇率（反转后为空）".to_string());
    }
    Ok(out)
}

/// 归一化 `forecast.billingCycleStartDay`：仅接受 `1..=28` 的 JSON 整数；
/// 缺失 / 非整数（如 1.5）/ 字符串 / 越界（0、29）一律回落 1（自然月，向后兼容）。
fn normalize_billing_cycle_start_day(obj: Option<&Value>) -> u32 {
    let Some(value) = obj.and_then(|o| o.get("billingCycleStartDay")) else {
        return 1;
    };
    match value.as_u64() {
        Some(day) if (1..=28).contains(&day) => day as u32,
        _ => 1,
    }
}

/// 读取生产路径的策略；文件缺失 / 损坏 / 字段非法一律回落默认结构（永不失败）。
pub fn load_v4_policies() -> Value {
    load_v4_policies_at(&store_dir().join(FILE_NAME))
}

/// 可指定路径的读取（测试用临时目录；生产路径见 [`load_v4_policies`]）。
fn load_v4_policies_at(path: &Path) -> Value {
    let raw = state_store::load_json_or_default::<Value>(path);
    normalize(&raw)
}

/// 保存到生产路径：基础校验 + 归一化 + 原子覆盖写，返回归一化后的回读值。
pub fn save_v4_policies(input: &Value) -> Result<Value, String> {
    save_v4_policies_at(&store_dir().join(FILE_NAME), input)
}

/// 可指定路径的保存（测试用临时目录；生产路径见 [`save_v4_policies`]）。
fn save_v4_policies_at(path: &Path, input: &Value) -> Result<Value, String> {
    if !input.is_object() {
        return Err("v4-policies 必须是 JSON 对象".to_string());
    }
    let raw = serde_json::to_vec(input).map_err(|error| format!("序列化失败：{error}"))?;
    if raw.len() > MAX_BYTES {
        return Err(format!(
            "v4-policies 体积 {} 字节超过上限 {} 字节",
            raw.len(),
            MAX_BYTES
        ));
    }
    // 旧文件归一化值：仅用于判断 pricing.modelOverrides 是否发生变化，避免无关段保存
    // 也触发一次用量成本重算 + 事件通知（R1-4）。
    let prev = load_v4_policies_at(path);
    let normalized = normalize(input);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("创建数据目录失败：{error}"))?;
    }
    let text = serde_json::to_string_pretty(&normalized).map_err(|error| format!("序列化失败：{error}"))?;
    state_store::write_bytes_atomic(path, text.as_bytes())
        .map_err(|error| format!("写入 {} 失败：{error}", path.display()))?;

    // R1-4：覆盖价段落盘后触发用量成本重算 + 事件中枢通知（前端失效重取）。
    // 重算失败不回滚策略文件（策略持久化与用量计价解耦）；`let _ =` 记录不到也不阻断保存。
    let prev_overrides = prev.get("pricing").and_then(|p| p.get("modelOverrides"));
    let next_overrides = normalized.get("pricing").and_then(|p| p.get("modelOverrides"));
    if prev_overrides != next_overrides {
        let _ = crate::modules::usage_stats::reprice_after_policy_save();
    }
    Ok(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_shape_has_all_sections_and_empty_collections() {
        let d = default_policies();
        assert_eq!(d["schemaVersion"], 1);
        assert!(d["routing"]["rules"].as_array().unwrap().is_empty());
        assert!(d["routing"]["middleware"].as_array().unwrap().is_empty());
        assert!(d["routing"]["routeGroups"].as_array().unwrap().is_empty());
        assert!(d["automation"]["autoRules"].as_array().unwrap().is_empty());
        assert!(d["privacy"]["maskCustom"].as_array().unwrap().is_empty());
        // 隐私遮罩是内置默认插件（mw-privacy-mask enabled=true），新装 / 缺省即开启。
        assert_eq!(d["privacy"]["maskOn"], true);
        assert_eq!(d["privacy"]["maskMode"], "mask");
        assert_eq!(d["ui"]["compact"], false);
        assert!(d["agentPlugins"]["enabled"].as_object().unwrap().is_empty());
        assert_eq!(d["config"]["activeProject"], "");
        assert!(d["config"]["projects"].as_array().unwrap().is_empty());
        // A5/A9 新段默认空 / 关。
        assert!(d["subscriptions"]["items"].as_array().unwrap().is_empty());
        assert!(d["prompts"]["items"].as_array().unwrap().is_empty());
        assert!(d["presets"]["items"].as_array().unwrap().is_empty());
        assert_eq!(d["sync"]["e2eeEnabled"], false);
        assert_eq!(d["sync"]["algorithm"], "aes-256-gcm");
        assert!(d["sync"]["endpoint"].is_null());
        assert_eq!(d["remoteReadonly"]["enabled"], false);
        assert!(d["remoteReadonly"]["pairingCode"].is_null());
        assert!(d["riskTags"]["tags"].as_array().unwrap().is_empty());
        // 三.4 finance 默认 CNY + 空汇率表。
        assert_eq!(d["finance"]["baseCurrency"], "CNY");
        assert!(d["finance"]["fxRates"].as_object().unwrap().is_empty());
        // 第四轮 forecast 默认自然月账期起始日 1。
        assert_eq!(d["forecast"]["billingCycleStartDay"], 1);
    }

    #[test]
    fn finance_normalizes_base_currency_and_fx_rates() {
        // 缺段补默认。
        let missing = normalize(&json!({}));
        assert_eq!(missing["finance"]["baseCurrency"], "CNY");
        assert!(missing["finance"]["fxRates"].as_object().unwrap().is_empty());

        // 合法：小写转大写、汇率保留。
        let ok = normalize(&json!({
            "finance": {
                "baseCurrency": "usd",
                "fxRates": { "usd": 7.18, "EUR": 0.92, "jpy": 0.047 }
            }
        }));
        assert_eq!(ok["finance"]["baseCurrency"], "USD");
        assert_eq!(ok["finance"]["fxRates"]["USD"], 7.18);
        assert_eq!(ok["finance"]["fxRates"]["EUR"], 0.92);
        assert_eq!(ok["finance"]["fxRates"]["JPY"], 0.047);

        // 非法本位币（非 3 字母 / 含数字）回落 CNY；非法汇率（<=0 / 非数 / 坏键）剔除。
        // 注：本位币只做 ISO 4217 形状校验（3 个 ASCII 字母、转大写），不硬编码币种白名单，
        // 以免误杀 HKD/KRW/SGD 等合法代码；"RMB" 这类别名形状合法会被保留为 "RMB"。
        let bad = normalize(&json!({
            "finance": {
                "baseCurrency": "CN1",
                "fxRates": { "USD": -1.0, "EUR": 0.0, "GBP": "nope", "12": 1.0 }
            }
        }));
        assert_eq!(bad["finance"]["baseCurrency"], "CNY");
        let rates = bad["finance"]["fxRates"].as_object().unwrap();
        assert!(rates.is_empty(), "非法值（<=0/非数）与坏键（非 3 字母）必须剔除，实际：{rates:?}");

        // 合法的本位币自身汇率（CNY=7.0）应被保留（键形状合法、值为正）。
        let keep = normalize(&json!({
            "finance": { "baseCurrency": "CNY", "fxRates": { "CNY": 7.0 } }
        }));
        assert_eq!(keep["finance"]["fxRates"]["CNY"], 7.0);
    }

    #[test]
    fn forecast_billing_cycle_start_day_normalization() {
        // 缺段 / 缺字段 → 1（自然月）。
        assert_eq!(normalize(&json!({}))["forecast"]["billingCycleStartDay"], 1);
        assert_eq!(
            normalize(&json!({ "forecast": {} }))["forecast"]["billingCycleStartDay"],
            1
        );
        // 合法 1..=28 原样保留（含边界 1 与 28）。
        assert_eq!(
            normalize(&json!({ "forecast": { "billingCycleStartDay": 15 } }))
                ["forecast"]["billingCycleStartDay"],
            15
        );
        assert_eq!(
            normalize(&json!({ "forecast": { "billingCycleStartDay": 28 } }))
                ["forecast"]["billingCycleStartDay"],
            28
        );
        // 非法：0 / 29 / 1.5（非整数）/ 字符串 / 负数 → 全部回落 1。
        for bad in [0u64, 29u64] {
            assert_eq!(
                normalize(&json!({ "forecast": { "billingCycleStartDay": bad } }))
                    ["forecast"]["billingCycleStartDay"],
                1,
                "越界值 {bad} 必须回落 1"
            );
        }
        for bad in [json!(1.5), json!("15"), json!(-3)] {
            assert_eq!(
                normalize(&json!({ "forecast": { "billingCycleStartDay": bad } }))
                    ["forecast"]["billingCycleStartDay"],
                1,
                "错型值 {bad} 必须回落 1"
            );
        }
    }

    #[test]
    fn fifth_round_policy_new_fields_defaults_and_normalization() {
        let d = default_policies();
        assert_eq!(d["pricing"]["modelOverrides"].as_object().unwrap().len(), 0);
        assert!(d["finance"]["fetchedAt"].is_null());
        assert!(d["forecast"]["followSubscriptionId"].is_null());

        // 老数据无新段：normalize 自动补默认。
        let old = normalize(&json!({}));
        assert_eq!(old["pricing"]["modelOverrides"].as_object().unwrap().len(), 0);
        assert!(old["finance"]["fetchedAt"].is_null());
        assert!(old["forecast"]["followSubscriptionId"].is_null());

        // 合法覆盖保留 + cached 缺省回落 input；键 trim。
        let ok = normalize(&json!({
            "pricing": { "modelOverrides": {
                "  gpt-4o  ": { "inputPer1M": 2.5, "outputPer1M": 10.0 },
                "claude": { "inputPer1M": 3.0, "outputPer1M": 15.0, "cachedPer1M": 0.3 }
            }},
            "finance": { "fetchedAt": "2026-12-20T00:00:00Z" },
            "forecast": { "followSubscriptionId": "sub-1" }
        }));
        let overrides = ok["pricing"]["modelOverrides"].as_object().unwrap();
        assert!(overrides.contains_key("gpt-4o"), "键必须 trim：{overrides:?}");
        assert_eq!(overrides["gpt-4o"]["cachedPer1M"], 2.5, "cached 缺省回落 input");
        assert_eq!(overrides["claude"]["cachedPer1M"], 0.3);
        assert_eq!(ok["finance"]["fetchedAt"], "2026-12-20T00:00:00Z");
        assert_eq!(ok["forecast"]["followSubscriptionId"], "sub-1");

        // 非法条目整条剔除：空键、非对象、input/output 缺失/负/非数；cached 非法回落 input。
        let bad = normalize(&json!({
            "pricing": { "modelOverrides": {
                "  ": { "inputPer1M": 1.0, "outputPer1M": 2.0 },
                "bad-input": { "inputPer1M": -1.0, "outputPer1M": 2.0 },
                "bad-output": { "inputPer1M": 1.0, "outputPer1M": "x" },
                "not-object": 5,
                "cached-fallback": { "inputPer1M": 4.0, "outputPer1M": 8.0, "cachedPer1M": -9 }
            }},
            "finance": { "fetchedAt": "   " },
            "forecast": { "followSubscriptionId": "   " }
        }));
        let map = bad["pricing"]["modelOverrides"].as_object().unwrap();
        assert!(map.contains_key("cached-fallback"), "cached 非法应回落 input 而非剔除");
        assert_eq!(map["cached-fallback"]["cachedPer1M"], 4.0);
        assert_eq!(map.len(), 1, "其余非法条目必须剔除：{map:?}");
        assert!(bad["finance"]["fetchedAt"].is_null(), "空白 fetchedAt → null");
        assert!(bad["forecast"]["followSubscriptionId"].is_null(), "空白 followSubscriptionId → null");
    }

    #[test]
    fn parse_fx_refresh_response_inverts_and_validates() {
        // 正常 fixture：base CNY，USD 0.139 → 1/0.139 = 7.194245。
        let body = json!({
            "result": "success",
            "rates": { "USD": 0.139, "EUR": 0.1282, "CNY": 1.0, "JPY": 21.0 }
        });
        let rates = parse_fx_refresh_response("CNY", &body).expect("应解析");
        assert_eq!(rates["USD"], 7.194245);
        assert_eq!(rates["EUR"], ((1.0_f64 / 0.1282) * 1_000_000.0).round() / 1_000_000.0);
        assert!(!rates.contains_key("CNY"), "base 自身必须丢弃");
        assert_eq!(rates["JPY"], ((1.0_f64 / 21.0) * 1_000_000.0).round() / 1_000_000.0);

        // 坏 result / 非对象 rates。
        assert!(parse_fx_refresh_response("CNY", &json!({"result":"error","rates":{}})).is_err());
        assert!(parse_fx_refresh_response("CNY", &json!({"result":"success","rates":[1]})).is_err());

        // 含 0/负/字符串：跳过非法，保留有效 HKD。
        let dirty = json!({"result":"success","rates":{"USD":0.0,"EUR":-1.0,"JPY":"x","HKD":0.92}});
        let r = parse_fx_refresh_response("CNY", &dirty).expect("HKD 有效");
        assert_eq!(r["HKD"], ((1.0_f64 / 0.92) * 1_000_000.0).round() / 1_000_000.0);
        assert!(!r.contains_key("USD"));

        // 全无效 / 仅 base → 空结果 Err。
        assert!(parse_fx_refresh_response("CNY", &json!({"result":"success","rates":{"USD":0.0}})).is_err());
        assert!(parse_fx_refresh_response("CNY", &json!({"result":"success","rates":{"CNY":1.0}})).is_err());
    }

    #[test]
    fn parse_fx_accepts_frankfurter_shape_and_validates_base_case_insensitive() {
        // frankfurter 形状：无 result 键，带 base/date/rates。
        let body = json!({
            "base": "CNY",
            "date": "2026-12-21",
            "rates": { "USD": 0.139, "EUR": 0.1282, "CNY": 1.0 }
        });
        let rates = parse_fx_refresh_response("CNY", &body).expect("无 result 键的 frankfurter 形状应放行");
        assert_eq!(rates["USD"], 7.194245);
        assert!(!rates.contains_key("CNY"));

        // 请求本位币小写、响应 base 大写：大小写不敏感匹配。
        let body_lower = json!({ "base": "cny", "rates": { "USD": 0.139 } });
        assert!(parse_fx_refresh_response("cny", &body_lower).is_ok());

        // base 不匹配 → Err（防止把别的本位币汇率误当成本位币）。
        let mismatch = json!({ "base": "USD", "rates": { "CNY": 7.19 } });
        assert!(parse_fx_refresh_response("CNY", &mismatch).is_err());

        // 含 result 键但非 success（即使 rates 合法）仍 Err。
        let bad_result = json!({ "result": "error", "rates": { "USD": 0.139 } });
        assert!(parse_fx_refresh_response("CNY", &bad_result).is_err());

        // FX_SOURCE_SPECS 两源且占位符可替换。
        assert_eq!(FX_SOURCE_SPECS.len(), 2);
        assert_eq!(FX_SOURCE_SPECS[0].0, "open.er-api.com");
        assert!(FX_SOURCE_SPECS[0].1.contains("{base}"));
        assert_eq!(FX_SOURCE_SPECS[1].0, "api.frankfurter.app");
        assert_eq!(
            FX_SOURCE_SPECS[0].1.replace("{base}", "CNY"),
            "https://open.er-api.com/v6/latest/CNY"
        );
    }

    #[test]
    fn finance_fx_source_fields_normalize_and_default() {
        // 老数据缺段：fxFetchedAt/fxSource 补 null。
        let old = normalize(&json!({}));
        assert!(old["finance"]["fxFetchedAt"].is_null());
        assert!(old["finance"]["fxSource"].is_null());

        // 合法值保留（trim）。
        let ok = normalize(&json!({
            "finance": {
                "fxFetchedAt": "2026-12-21T00:00:00Z",
                "fxSource": "  open.er-api.com  "
            }
        }));
        assert_eq!(ok["finance"]["fxFetchedAt"], "2026-12-21T00:00:00Z");
        assert_eq!(ok["finance"]["fxSource"], "open.er-api.com");

        // 空白 → null。
        let blank = normalize(&json!({ "finance": { "fxFetchedAt": "   ", "fxSource": "" } }));
        assert!(blank["finance"]["fxFetchedAt"].is_null());
        assert!(blank["finance"]["fxSource"].is_null());
    }

    #[test]
    fn subscriptions_billing_cycle_anchor_date_cycle_days_normalize() {
        let input = json!({ "subscriptions": { "items": [
            { "id": "s1", "billingCycle": "QUARTERLY", "anchorDate": "2026-01-10", "cycleDays": 90, "note": "keep" },
            { "id": "s2", "billingCycle": "weekly", "anchorDate": "not-a-date", "cycleDays": 0 },
            { "id": "s3", "billingCycle": "custom", "cycleDays": 400 },
            { "id": "s4" }
        ]}});
        let out = normalize(&input);
        let items = out["subscriptions"]["items"].as_array().unwrap();
        assert_eq!(items.len(), 4);
        // 合法：小写归一、字段保留、未知 note 原样保留。
        assert_eq!(items[0]["billingCycle"], "quarterly");
        assert_eq!(items[0]["anchorDate"], "2026-01-10");
        assert_eq!(items[0]["cycleDays"], 90);
        assert_eq!(items[0]["note"], "keep");
        // 非法 billingCycle / anchorDate / cycleDays 被剔除（键不存在）。
        assert!(items[1].get("billingCycle").is_none());
        assert!(items[1].get("anchorDate").is_none());
        assert!(items[1].get("cycleDays").is_none());
        // cycleDays 超范围剔除；billingCycle=custom 合法保留。
        assert_eq!(items[2]["billingCycle"], "custom");
        assert!(items[2].get("cycleDays").is_none());
        // 旧条目无新字段：不新增键。
        assert!(items[3].get("billingCycle").is_none());
        assert!(items[3].get("anchorDate").is_none());
        assert!(items[3].get("cycleDays").is_none());
    }

    #[test]
    fn new_sections_default_when_missing_and_round_trip_items() {
        // 老数据只有 routing：normalize 必须补齐 A5/A9 全部新段。
        let normalized = normalize(&json!({ "routing": { "rules": [] } }));
        assert!(normalized["subscriptions"]["items"].as_array().unwrap().is_empty());
        assert!(normalized["prompts"]["items"].as_array().unwrap().is_empty());
        assert!(normalized["sync"]["algorithm"].as_str().is_some());
        assert_eq!(normalized["remoteReadonly"]["enabled"], false);
        assert!(normalized["riskTags"]["tags"].as_array().unwrap().is_empty());

        // 合法 items 原样保留；非对象元素丢弃；错型开关回落默认。
        let input = json!({
            "subscriptions": { "items": [
                { "id": "s1", "name": "Pro", "monthlyCost": 9.9, "currency": "USD", "enabled": true },
                "not-an-object"
            ]},
            "prompts": { "items": [{ "id": "p1", "name": "系统提示", "content": "x", "enabled": true }] },
            "sync": { "e2eeEnabled": "yes", "algorithm": "weird", "endpoint": "  https://x " },
            "remoteReadonly": { "enabled": true, "pairingCode": "  ABC123 " },
            "riskTags": { "tags": [{ "id": "t1", "label": "高风险", "tone": "red" }] }
        });
        let saved = normalize(&input);
        assert_eq!(saved["subscriptions"]["items"].as_array().unwrap().len(), 1);
        assert_eq!(saved["subscriptions"]["items"][0]["id"], "s1");
        assert_eq!(saved["prompts"]["items"][0]["content"], "x");
        assert_eq!(saved["sync"]["e2eeEnabled"], false, "非 bool 回落 false");
        assert_eq!(saved["sync"]["algorithm"], "aes-256-gcm", "未知算法回落固定值");
        assert_eq!(saved["sync"]["endpoint"], "https://x");
        assert_eq!(saved["remoteReadonly"]["enabled"], true);
        assert_eq!(saved["remoteReadonly"]["pairingCode"], "ABC123");
        assert_eq!(saved["riskTags"]["tags"][0]["tone"], "red");
    }

    #[test]
    fn save_then_load_round_trips_normalized_values() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);
        let input = json!({
            "routing": {
                "rules": [{ "id": "r1", "order": 10, "enabled": true }],
                "middlewareTimeout": { "mw-a": 80, "bad": "x" },
                "unknownSection": 1
            },
            "privacy": { "maskOn": true, "maskMode": "block", "maskCustom": [{ "pattern": "sk-" }] },
            "ui": { "compact": true },
            "agentPlugins": { "enabled": { "doubao": false, "claude": true, "bad": "x" } },
            "config": {
                "activeProject": "workbuddy-switch",
                "projects": [{ "id": "workbuddy-switch", "name": "workbuddy-switch", "path": "D:\\repo", "profile": "{}", "overlay": "" }]
            }
        });
        let saved = save_v4_policies_at(&path, &input).expect("保存成功");
        assert_eq!(saved["routing"]["rules"][0]["id"], "r1");
        // 非数字超时值被丢弃。
        assert_eq!(saved["routing"]["middlewareTimeout"]["mw-a"], 80);
        assert!(saved["routing"]["middlewareTimeout"]["bad"].is_null());
        // 未知段不进归一化产物。
        assert!(saved["routing"]["unknownSection"].is_null());
        assert_eq!(saved["privacy"]["maskMode"], "block");
        assert_eq!(saved["ui"]["compact"], true);
        // Agent 插件开关：只保留布尔值。
        assert_eq!(saved["agentPlugins"]["enabled"]["claude"], true);
        assert_eq!(saved["agentPlugins"]["enabled"]["doubao"], false);
        assert!(saved["agentPlugins"]["enabled"]["bad"].is_null());
        // 项目配置：activeProject 与 projects 原样保留（文本内容由前端校验）。
        assert_eq!(saved["config"]["activeProject"], "workbuddy-switch");
        assert_eq!(saved["config"]["projects"][0]["id"], "workbuddy-switch");

        let loaded = load_v4_policies_at(&path);
        assert_eq!(loaded, saved);
    }

    #[test]
    fn non_object_input_is_rejected() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);
        let error = save_v4_policies_at(&path, &json!([1, 2, 3])).expect_err("数组必须被拒绝");
        assert!(error.contains("JSON 对象"), "实际：{error}");
        assert!(!path.exists(), "校验失败不得落盘");
    }

    #[test]
    fn oversized_input_is_rejected() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);
        let big = "x".repeat(MAX_BYTES + 1);
        let input = json!({ "routing": { "rules": [{ "name": big }] } });
        let error = save_v4_policies_at(&path, &input).expect_err("超限必须被拒绝");
        assert!(error.contains("超过上限"), "实际：{error}");
    }

    #[test]
    fn bad_shapes_fall_back_to_defaults() {
        let input = json!({
            "routing": { "rules": "not-an-array", "middlewareTimeout": { "a": "nope" } },
            "privacy": { "maskOn": "yes", "maskMode": "weird" },
            "ui": { "compact": 1 }
        });
        let normalized = normalize(&input);
        assert!(normalized["routing"]["rules"].as_array().unwrap().is_empty());
        assert!(normalized["routing"]["middlewareTimeout"].as_object().unwrap().is_empty());
        assert_eq!(normalized["privacy"]["maskOn"], true);
        assert_eq!(normalized["privacy"]["maskMode"], "mask");
        assert_eq!(normalized["ui"]["compact"], false);
    }

    #[test]
    fn policy_save_with_overrides_notifies_usage_events() {
        // R1-4：pricing.modelOverrides 落盘后必须触发用量成本重算 + 事件中枢通知；
        // 重算口径复用 usage_stats::reprice_after_policy_save（default store 为空快照时
        // 不落盘），这里断言钩子已接线、事件版本相对自增。
        use crate::modules::usage_stats::events;
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE_NAME);
        let before = events::version();
        let input = json!({
            "pricing": { "modelOverrides": { "m": { "inputPer1M": 1.0, "outputPer1M": 2.0 } } }
        });
        save_v4_policies_at(&path, &input).expect("保存成功");
        assert!(events::version() > before, "覆盖价保存后必须通知事件中枢");

        // 回读：覆盖价已落盘。
        let loaded = load_v4_policies_at(&path);
        assert_eq!(loaded["pricing"]["modelOverrides"]["m"]["inputPer1M"], 1.0);
    }

    #[test]
    fn missing_or_corrupt_file_loads_default() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("absent.json");
        assert_eq!(load_v4_policies_at(&missing), default_policies());

        let broken = dir.path().join("broken.json");
        std::fs::write(&broken, "{not json").unwrap();
        assert_eq!(load_v4_policies_at(&broken), default_policies());
    }
}
