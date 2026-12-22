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

use std::collections::HashMap;

use buddy_switch_core::modules::gateway_namespace;
use serde_json::{json, Value};

use super::routes;

/// 把 `models_preview` 响应里的 `<ns>/<bare>` 模型 id 按命名空间分组（纯函数）。
/// 无前缀 / 空前缀的条目忽略。
pub fn group_models_by_namespace(preview: &Value) -> HashMap<String, Vec<String>> {
    let mut by_namespace: HashMap<String, Vec<String>> = HashMap::new();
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
            .push(bare.to_string());
    }
    by_namespace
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
        by_namespace.extend(group_models_by_namespace(&extra));
    }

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
        if let Some(ids) = by_namespace.get(namespace) {
            if let Some(object) = provider.as_object_mut() {
                // group_models_by_namespace 已剥离 `<ns>/` 前缀；这里只做稳定排序与去重。
                let mut models = ids.clone();
                models.sort();
                models.dedup();
                object.insert("models".to_string(), json!(models));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_prefixed_ids_into_namespace_models() {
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
        assert_eq!(grouped["wb-cn"], vec!["deepseek-v4.1-flash", "glm-5"]);
        assert_eq!(grouped["trae-cn"], vec!["sonnet"]);
        assert!(!grouped.contains_key("doubao"), "空前缀模型应被忽略");
        assert!(!grouped.contains_key("bare-model-without-prefix"));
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
        // 直接调用同步分组 + 注入逻辑（enrich 是 async 且依赖全局状态，这里验证映射口径）。
        let grouped = group_models_by_namespace(&preview);
        for provider in value["platformProviders"].as_array_mut().unwrap() {
            if let Some(models) = grouped.get(provider["id"].as_str().unwrap()) {
                provider["models"] = json!(models);
            }
        }
        assert_eq!(value["platformProviders"][0]["models"], json!(["m1"]));
        assert_eq!(value["platformProviders"][1]["models"], json!([]));
    }
}
