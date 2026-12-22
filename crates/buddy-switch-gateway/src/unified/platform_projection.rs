//! §13.2 平台订阅账号投影的**宿主层模型富化**（只读）。
//!
//! core 的 `providers::list` 负责合成 `platformProviders`（账号计数 / 启用态 /
//! 网关端点 / 元数据），但平台**动态模型目录**（WB 目录缓存 / Trae 客户端清单 /
//! Qoder 缓存）只在 gateway crate 的 `unified::routes::collect_namespace_models`
//! 里收集。为了让 server 与 Tauri 两条宿主路径拿到**同一份**模型数据，
//! 两个 `gateway_providers_list` handler 都在 core 列表返回后调用本 helper。
//!
//! 本模块**只读**：不修改统一网关合并 / 转发逻辑，不触发写操作；
//! 模型收集复用 [`super::routes::models_preview`]（`refresh=false`，走缓存 / 内置降级）。
//!
//! 投影契约（v17.2 方案 A）：`platformProviders[].models` 统一为**对象数组**，
//! 每项至少含 `{ "id": "<bare>" }`；预览项真实存在的结构化字段（思考档位 / 上下文 /
//! 模态等）按白名单透传为 camelCase，其余字段（credits / badges / architecture 等）
//! 不泄漏。前端同时兼容旧的字符串形态。

use std::collections::HashMap;

use buddy_switch_core::modules::gateway_namespace;
use serde_json::{json, Value};

use super::routes;

/// 预览模型项 → 平台投影对象的字段白名单：`(预览键, 投影键)`。
///
/// 仅当预览项里该字段存在且非 `null` 时才写入；`model_entry` 当前实际输出
/// `reasoning_efforts/default_effort/efforts_source/context_window/max_tokens`，
/// `name/input` 为防御性透传（其它预览路径若下发则一并保留）。
const PROJECTION_FIELDS: &[(&str, &str)] = &[
    ("name", "name"),
    ("reasoning_efforts", "reasoningEfforts"),
    ("default_effort", "defaultEffort"),
    ("efforts_source", "effortsSource"),
    ("context_window", "contextWindow"),
    ("max_tokens", "maxTokens"),
    ("input", "input"),
];

/// 把单个预览模型项裁剪为平台投影对象：id 已剥离 `<ns>/` 前缀，其余只保留白名单字段。
fn projection_model_entry(item: &Value, bare: &str) -> Value {
    let mut object = serde_json::Map::new();
    object.insert("id".to_string(), json!(bare));
    if let Some(source) = item.as_object() {
        for (source_key, target_key) in PROJECTION_FIELDS {
            if let Some(value) = source.get(*source_key) {
                if !value.is_null() {
                    object.insert((*target_key).to_string(), value.clone());
                }
            }
        }
    }
    Value::Object(object)
}

/// 把 `models_preview` 响应里的 `<ns>/<bare>` 模型 id 按命名空间分组（纯函数）。
/// 无前缀 / 空前缀的条目忽略；每组元素为保留结构化字段的投影对象。
pub fn group_models_by_namespace(preview: &Value) -> HashMap<String, Vec<Value>> {
    let mut by_namespace: HashMap<String, Vec<Value>> = HashMap::new();
    let Some(data) = preview.get("data").and_then(Value::as_array) else {
        return by_namespace;
    };
    for item in data {
        let Some(id) = item.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some((namespace, bare)) = id.split_once('/') else {
            continue;
        };
        if bare.is_empty() {
            continue;
        }
        by_namespace
            .entry(namespace.to_string())
            .or_default()
            .push(projection_model_entry(item, bare));
    }
    by_namespace
}

/// 把分组结果稳定排序、按 id 去重后覆盖写入 `platformProviders[].models`（纯函数）。
/// 仅覆盖分组中出现的命名空间；未命中的平台保持 core 给出的原值（通常为空数组）。
fn write_grouped_models(value: &mut Value, by_namespace: &HashMap<String, Vec<Value>>) {
    let Some(providers) = value
        .get_mut("platformProviders")
        .and_then(Value::as_array_mut)
    else {
        return;
    };

    for provider in providers.iter_mut() {
        let Some(namespace) = provider.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(models) = by_namespace.get(namespace) else {
            continue;
        };
        if let Some(object) = provider.as_object_mut() {
            // group_models_by_namespace 已剥离 `<ns>/` 前缀；这里只做稳定排序与去重。
            let mut models = models.clone();
            models.sort_by(|a, b| {
                a.get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .cmp(b.get("id").and_then(Value::as_str).unwrap_or(""))
            });
            models.dedup_by(|a, b| a.get("id") == b.get("id"));
            object.insert("models".to_string(), json!(models));
        }
    }
}

/// 用统一网关模型预览填充 `platformProviders[].models`。
///
/// - 仅当预览里出现该命名空间的模型时覆盖 core 的空数组；
/// - 预览只含**已启用**命名空间（`models_preview` 走 `usable_namespaces`），
///   未启用 / 无模型的平台保持 `models: []`，与「只读投影 + 动态目录」语义一致；
/// - 模型收集内部已静默降级（缓存 / 内置），这里再对结构缺失做防御，绝不阻断列表。
pub async fn enrich_platform_projection(value: &mut Value) {
    let preview = routes::models_preview(false).await;
    let mut by_namespace = group_models_by_namespace(&preview);

    // `models_preview` 只含已启用且可用的命名空间；§13.2 平台绑定允许选择尚未启用的
    // 平台（apply 时自动启用命名空间）。对已有账号但尚未出现在预览里的平台补拉一次，
    // 避免前端因 models 为空把可绑定平台误禁用。
    let missing: Vec<&'static gateway_namespace::NamespaceSpec> = value
        .get("platformProviders")
        .and_then(Value::as_array)
        .map(|providers| {
            providers
                .iter()
                .filter(|provider| {
                    provider
                        .get("accountCount")
                        .and_then(Value::as_u64)
                        .is_some_and(|count| count > 0)
                        && provider
                            .get("id")
                            .and_then(Value::as_str)
                            .is_some_and(|id| !by_namespace.contains_key(id))
                })
                .filter_map(|provider| {
                    provider
                        .get("id")
                        .and_then(Value::as_str)
                        .and_then(gateway_namespace::parse)
                })
                .collect()
        })
        .unwrap_or_default();
    if !missing.is_empty() {
        let extra = routes::models_preview_for(&missing, false).await;
        for (namespace, models) in group_models_by_namespace(&extra) {
            by_namespace.entry(namespace).or_default().extend(models);
        }
    }

    write_grouped_models(value, &by_namespace);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_prefixed_ids_into_namespace_model_objects() {
        let preview = json!({
            "object": "list",
            "data": [
                { "id": "wb-cn/deepseek-v4.1-flash" },
                { "id": "wb-cn/glm-5" },
                { "id": "trae-cn/sonnet" },
                { "id": "bare-model-without-prefix" },
                { "id": "doubao/" }
            ]
        });
        let grouped = group_models_by_namespace(&preview);
        assert_eq!(
            grouped["wb-cn"]
                .iter()
                .map(|m| m["id"].as_str().unwrap())
                .collect::<Vec<_>>(),
            vec!["deepseek-v4.1-flash", "glm-5"]
        );
        assert_eq!(grouped["trae-cn"][0]["id"], "sonnet");
        // 无档位等结构化字段时对象仅含 id。
        assert_eq!(grouped["wb-cn"][0], json!({ "id": "deepseek-v4.1-flash" }));
        assert!(!grouped.contains_key("doubao"), "空前缀模型应被忽略");
        assert!(!grouped.contains_key("bare-model-without-prefix"));
    }

    #[test]
    fn preserves_real_reasoning_fields_as_camelcase_and_drops_unknown() {
        let preview = json!({
            "data": [
                {
                    "id": "wb-cn/deepseek-r1",
                    "name": "DeepSeek R1",
                    "reasoning_efforts": ["low", "high"],
                    "default_effort": "high",
                    "efforts_source": "upstream",
                    "context_window": 128000,
                    "max_tokens": 8192,
                    "input": ["text"],
                    // 非白名单字段不得泄漏到平台投影。
                    "credits": 0.0,
                    "badges": ["hot"],
                    "supports_images": false,
                    "architecture": { "input_modalities": ["text"] }
                },
                { "id": "wb-cn/plain-model" }
            ]
        });
        let grouped = group_models_by_namespace(&preview);
        let rich = &grouped["wb-cn"][0];
        assert_eq!(rich["id"], "deepseek-r1");
        assert_eq!(rich["name"], "DeepSeek R1");
        assert_eq!(rich["reasoningEfforts"], json!(["low", "high"]));
        assert_eq!(rich["defaultEffort"], json!("high"));
        assert_eq!(rich["effortsSource"], json!("upstream"));
        assert_eq!(rich["contextWindow"], json!(128000));
        assert_eq!(rich["maxTokens"], json!(8192));
        assert_eq!(rich["input"], json!(["text"]));
        for dropped in ["credits", "badges", "supports_images", "architecture"] {
            assert!(rich.get(dropped).is_none(), "字段 {dropped} 不应透传");
        }
        // 无档位模型仅含 id，不编造空档位。
        assert_eq!(grouped["wb-cn"][1], json!({ "id": "plain-model" }));
    }

    #[test]
    fn write_grouped_models_overwrites_matching_projection_only_and_sorts_dedups() {
        let grouped = HashMap::from([
            (
                "wb-cn".to_string(),
                vec![
                    json!({ "id": "z-model" }),
                    json!({ "id": "a-model", "reasoningEfforts": ["low"] }),
                    json!({ "id": "a-model" }),
                ],
            ),
            ("trae-cn".to_string(), vec![json!({ "id": "t1" })]),
        ]);
        let mut value = json!({
            "platformProviders": [
                { "id": "wb-cn", "models": [] },
                { "id": "doubao", "models": [] }
            ]
        });
        write_grouped_models(&mut value, &grouped);
        assert_eq!(
            value["platformProviders"][0]["models"],
            json!([
                { "id": "a-model", "reasoningEfforts": ["low"] },
                { "id": "z-model" }
            ])
        );
        // 未命中命名空间保持原值（core 空数组）。
        assert_eq!(value["platformProviders"][1]["models"], json!([]));
    }

    #[test]
    fn enrich_fills_matching_projection_only() {
        let preview = json!({
            "data": [ { "id": "wb-cn/m1" }, { "id": "trae-cn/t1" } ]
        });
        let mut value = json!({
            "platformProviders": [
                { "id": "wb-cn", "models": [] },
                { "id": "doubao", "models": [] }
            ]
        });
        // 直接调用同步分组 + 纯写入 helper（enrich 是 async 且依赖全局状态，这里验证映射口径）。
        let grouped = group_models_by_namespace(&preview);
        write_grouped_models(&mut value, &grouped);
        assert_eq!(value["platformProviders"][0]["models"], json!([{ "id": "m1" }]));
        assert_eq!(value["platformProviders"][1]["models"], json!([]));
    }
}
