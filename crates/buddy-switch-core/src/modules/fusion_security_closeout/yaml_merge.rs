//! YAML 合并键 `<<`、锚点与别名的有界展开（COMP-07 tasks 第 2 项前半）。
//!
//! 对齐上游 Magpie fork `third_party/yaml.v3`（gopkg.in/yaml.v3 v3.0.1）实现的 YAML 1.1 合并键
//! 语义：**显式键优先于所有合并键**；合并键为序列时**靠前的 map 优先于靠后的 map**（后者只补缺）。
//! 锚点 / 别名由 `serde_yaml` 解析期解析为克隆；本模块在解析结果上做有界合并展开，
//! 深度 / 键数双重预算，深别名炸弹安全返回 `Err`，绝不栈溢出或 OOM。

use serde_yaml::Value;
use std::fmt;

/// YAML 合并展开过程中的错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YamlSafetyError {
    /// 原始 YAML 解析失败（serde_yaml 报错透传）。
    ParseError(String),
    /// 嵌套合并链深度超过硬上限。
    MaxDepthExceeded { limit: usize },
    /// 展开结果键数超过预算。
    BudgetExceeded { keys: usize },
    /// 合并键值既不是 mapping 也不是 mapping 序列。
    BadMerge(String),
}

impl fmt::Display for YamlSafetyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            YamlSafetyError::ParseError(e) => write!(f, "yaml parse error: {e}"),
            YamlSafetyError::MaxDepthExceeded { limit } => {
                write!(f, "yaml merge depth exceeds limit {limit}")
            }
            YamlSafetyError::BudgetExceeded { keys } => {
                write!(f, "yaml merged keys exceed budget ({keys})")
            }
            YamlSafetyError::BadMerge(m) => write!(f, "bad merge value: {m}"),
        }
    }
}

impl std::error::Error for YamlSafetyError {}

/// 展开预算。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct YamlMergePolicy {
    pub max_merge_depth: usize,
    pub max_result_keys: usize,
}

impl Default for YamlMergePolicy {
    fn default() -> Self {
        Self {
            max_merge_depth: 16,
            max_result_keys: 10_000,
        }
    }
}

fn collect_sources(value: &Value) -> Result<Vec<&Value>, YamlSafetyError> {
    match value {
        Value::Mapping(_) => Ok(vec![value]),
        Value::Sequence(seq) => {
            let mut out = Vec::with_capacity(seq.len());
            for item in seq {
                if item.as_mapping().is_none() {
                    return Err(YamlSafetyError::BadMerge(
                        "merge sequence entries must be mappings".to_string(),
                    ));
                }
                out.push(item);
            }
            Ok(out)
        }
        _ => Err(YamlSafetyError::BadMerge(
            "merge value must be a mapping or mapping sequence".to_string(),
        )),
    }
}

fn expand_value(
    v: &Value,
    depth: usize,
    policy: &YamlMergePolicy,
    used_keys: &mut usize,
) -> Result<Value, YamlSafetyError> {
    if depth > policy.max_merge_depth {
        return Err(YamlSafetyError::MaxDepthExceeded {
            limit: policy.max_merge_depth,
        });
    }
    match v {
        Value::Mapping(map) => {
            let mut merged: serde_yaml::Mapping = serde_yaml::Mapping::new();

            // 1. 合并键来源：先把来源映射自身的嵌套合并展开，靠前优先，依次补缺。
            if let Some(merge_val) = map.get("<<") {
                for source in collect_sources(merge_val)? {
                    let expanded_source = expand_value(source, depth + 1, policy, used_keys)?;
                    let src = expanded_source.as_mapping().expect("collect_sources 已校验");
                    for (k, sv) in src {
                        if !merged.contains_key(k) {
                            let ev = expand_value(sv, depth + 1, policy, used_keys)?;
                            merged.insert(k.clone(), ev);
                        }
                    }
                }
            }

            // 2. 显式键覆盖合并键（`<<` 本身从结果删除）。
            for (k, ev) in map {
                if k.as_str() == Some("<<") {
                    continue;
                }
                let expanded = expand_value(ev, depth + 1, policy, used_keys)?;
                merged.insert(k.clone(), expanded);
            }

            *used_keys += merged.len();
            if *used_keys > policy.max_result_keys {
                return Err(YamlSafetyError::BudgetExceeded {
                    keys: *used_keys,
                });
            }
            Ok(Value::Mapping(merged))
        }
        Value::Sequence(seq) => {
            let mut out = Vec::with_capacity(seq.len());
            for item in seq {
                out.push(expand_value(item, depth + 1, policy, used_keys)?);
            }
            Ok(Value::Sequence(out))
        }
        other => Ok(other.clone()),
    }
}

/// 解析 YAML 文本并展开所有合并键；返回展开后的 `serde_yaml::Value`。
pub fn expand_yaml_merges_bounded(input: &str) -> Result<Value, YamlSafetyError> {
    let parsed: Value =
        serde_yaml::from_str(input).map_err(|e| YamlSafetyError::ParseError(e.to_string()))?;
    let mut used_keys = 0usize;
    expand_value(&parsed, 0, &YamlMergePolicy::default(), &mut used_keys)
}

/// 把展开后的 `serde_yaml::Value` 转成 `serde_json::Value`；非字符串键按字符串化处理。
pub fn yaml_value_to_json(v: &Value) -> Result<serde_json::Value, String> {
    match v {
        Value::Null => Ok(serde_json::Value::Null),
        Value::Bool(b) => Ok(serde_json::Value::Bool(*b)),
        Value::Number(n) => n
            .as_i64()
            .map(serde_json::Value::from)
            .or_else(|| n.as_u64().map(serde_json::Value::from))
            .or_else(|| n.as_f64().map(serde_json::Value::from))
            .ok_or_else(|| "unsupported yaml number".to_string()),
        Value::String(s) => Ok(serde_json::Value::String(s.clone())),
        Value::Sequence(seq) => seq
            .iter()
            .map(yaml_value_to_json)
            .collect::<Result<Vec<_>, _>>()
            .map(serde_json::Value::Array),
        Value::Mapping(map) => {
            let mut out = serde_json::Map::new();
            for (k, vv) in map {
                let key = match k.as_str() {
                    Some(s) => s.to_string(),
                    None => serde_json::to_string(k).unwrap_or_else(|_| "key".to_string()),
                };
                out.insert(key, yaml_value_to_json(vv)?);
            }
            Ok(serde_json::Value::Object(out))
        }
        Value::Tagged(tagged) => {
            // 带标签节点：剥离标签后递归转换（标签名不进 JSON）。
            yaml_value_to_json(&tagged.value)
        }
    }
}

const MAX_YAML_INPUT_BYTES: usize = 512 * 1024;

/// 跨层入口：输入 YAML 字符串（≤512KB），返回合并键展开后的 JSON 预览。
///
/// 返回字段：`ok`、`expandedJson`、`error`。纯内存、零 IO。
pub fn yaml_merge_expand_preview(yaml_text: Option<String>) -> serde_json::Value {
    let Some(raw) = yaml_text.filter(|s| !s.is_empty()) else {
        return serde_json::json!({"ok": false, "expandedJson": serde_json::Value::Null, "error": "yaml input missing"});
    };
    if raw.len() > MAX_YAML_INPUT_BYTES {
        return serde_json::json!({"ok": false, "expandedJson": serde_json::Value::Null, "error": "yaml too large"});
    }
    match expand_yaml_merges_bounded(&raw) {
        Ok(v) => match yaml_value_to_json(&v) {
            Ok(json) => serde_json::json!({"ok": true, "expandedJson": json, "error": serde_json::Value::Null}),
            Err(e) => serde_json::json!({"ok": false, "expandedJson": serde_json::Value::Null, "error": e}),
        },
        Err(e) => serde_json::json!({"ok": false, "expandedJson": serde_json::Value::Null, "error": e.to_string()}),
    }
}

#[cfg(test)]
mod tests;
