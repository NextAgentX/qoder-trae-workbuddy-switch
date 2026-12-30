//! JSON Schema → Gemini Schema 对象清洗与类型推断。
//!
//! 依据上游 Magpie `internal/gateway/gemini_schema.go`：
//! - `geminiSchemaShapes`：删除 `x-` 厂商私有键；布尔 schema `true` → `{}`，`false` 整块省略；
//! - `collectGeminiUntyped` / `geminiSchemaType`：为缺省 `type` 的节点补 Vertex 需要的类型。
//!
//! 本模块在 `serde_json::Value` 上做递归清理（上游是字节级原地插入，语义等价），
//! 不引入 `regex`。

use serde_json::Value;

/// 持有「名字 → schema 映射」的键。
const MAP_KEYS: &[&str] = &[
    "properties",
    "patternProperties",
    "$defs",
    "definitions",
    "dependentSchemas",
];
/// 持有单个 schema 的键。
const ONE_KEYS: &[&str] = &[
    "items",
    "contains",
    "propertyNames",
    "not",
    "if",
    "then",
    "else",
    "contentSchema",
];
/// 持有 schema 数组的键。
const LIST_KEYS: &[&str] = &["anyOf", "oneOf", "allOf", "prefixItems"];

fn value_type(v: &Value) -> Option<&'static str> {
    match v {
        Value::Object(_) => Some("object"),
        Value::Array(_) => Some("array"),
        Value::String(_) => Some("string"),
        Value::Number(n) => Some(if n.is_i64() { "integer" } else { "number" }),
        Value::Bool(_) => Some("boolean"),
        Value::Null => None,
    }
}

/// 递归清洗 schema：去 `x-` 键、规范化布尔 schema。返回 `None` 表示整块应省略（false）。
pub fn clean_schema(v: Value) -> Option<Value> {
    match v {
        Value::Bool(true) => Some(Value::Object(serde_json::Map::new())),
        Value::Bool(false) => None,
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, val) in map.into_iter() {
                if k.starts_with("x-") {
                    continue;
                }
                let kind = MAP_KEYS.contains(&k.as_str())
                    .then_some("map")
                    .unwrap_or_else(|| {
                        if ONE_KEYS.contains(&k.as_str()) { "one" } else if LIST_KEYS.contains(&k.as_str()) { "list" } else { "scalar" }
                    });
                match kind {
                    "map" => {
                        if let Value::Object(sub) = val {
                            let mut kept = serde_json::Map::new();
                            for (name, subv) in sub {
                                if let Some(clean) = clean_schema(subv) {
                                    kept.insert(name, clean);
                                }
                            }
                            out.insert(k, Value::Object(kept));
                        }
                    }
                    "one" => {
                        if let Some(clean) = clean_schema(val) {
                            out.insert(k, clean);
                        }
                    }
                    "list" => {
                        if let Value::Array(items) = val {
                            let mut kept = Vec::new();
                            for item in items {
                                if let Some(clean) = clean_schema(item) {
                                    kept.push(clean);
                                }
                            }
                            out.insert(k, Value::Array(kept));
                        }
                    }
                    _ => {
                        if let Some(clean) = clean_schema(val) {
                            out.insert(k, clean);
                        }
                    }
                }
            }
            Some(Value::Object(out))
        }
        Value::Array(items) => {
            let kept: Vec<Value> = items.into_iter().filter_map(clean_schema).collect();
            Some(Value::Array(kept))
        }
        other => Some(other),
    }
}

/// 推断一个缺省 `type` 的节点应补的类型（上游 `geminiSchemaType`）。
/// `is_root` 表示工具根 schema（根缺省类型视为 `object`）。
pub fn infer_type(node: &Value, is_root: bool) -> Option<&'static str> {
    let obj = node.as_object()?;

    // 1. properties / items 关键字先行（object/array）。
    if obj.contains_key("properties") {
        return Some("object");
    }
    if obj.contains_key("items") {
        return Some("array");
    }

    // 2. enum / const：按取值推断。
    if let Some(enumer) = obj.get("enum").and_then(|v| v.as_array()) {
        if let Some(first) = enumer.iter().find(|x| !x.is_null()) {
            return value_type(first);
        }
    }
    if let Some(constant) = obj.get("const") {
        return value_type(constant);
    }

    // 3. 收集分支类型；number 优先于 integer；多于一种则不补。
    let mut types: Vec<&'static str> = Vec::new();
    if let Some(any_of) = obj.get("anyOf").and_then(|v| v.as_array()) {
        for b in any_of {
            if let Some(t) = value_type(b) {
                if !types.contains(&t) {
                    types.push(t);
                }
            }
        }
    }
    if let Some(one_of) = obj.get("oneOf").and_then(|v| v.as_array()) {
        for b in one_of {
            if let Some(t) = value_type(b) {
                if !types.contains(&t) {
                    types.push(t);
                }
            }
        }
    }
    types.retain(|&t| t != "null");
    if types.contains(&"number") {
        types.retain(|&t| t != "integer");
    }
    match types.len() {
        1 => return Some(types[0]),
        n if n > 1 => return None,
        _ => {}
    }

    if is_root {
        return Some("object");
    }

    if obj.contains_key("$ref") || obj.contains_key("anyOf") || obj.contains_key("oneOf")
        || obj.contains_key("allOf")
    {
        return None;
    }

    // 4. description 对象/数组。
    if let Some(desc) = obj.get("description") {
        match desc {
            Value::Object(_) => return Some("object"),
            Value::Array(_) => return Some("array"),
            _ => {}
        }
    }

    Some("string")
}

/// 清洗并为缺省类型补类型，得到可下发给 Gemini 的 schema。
pub fn prepare_schema(v: Value, is_root: bool) -> Value {
    let cleaned = match clean_schema(v) {
        Some(c) => c,
        None => return Value::Object(serde_json::Map::new()),
    };
    let Some(obj) = cleaned.as_object() else {
        return cleaned;
    };
    if obj.contains_key("type") {
        return cleaned;
    }
    if let Some(t) = infer_type(&cleaned, is_root) {
        let mut mut_obj = obj.clone();
        mut_obj.insert("type".to_string(), Value::String(t.to_string()));
        return Value::Object(mut_obj);
    }
    cleaned
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn drops_x_keys_and_boolean_schemas() {
        let raw = json!({
            "type": "object",
            "properties": {
                "name": {"type": "string", "x-mcp-header": "h"},
                "anything": true,
                "nothing": false
            },
            "x-owner": "me"
        });
        let out = clean_schema(raw).unwrap();
        let props = out["properties"].as_object().unwrap();
        assert!(props.contains_key("name"));
        assert!(props.contains_key("anything"));
        assert!(props["anything"].as_object().unwrap().is_empty());
        assert!(!props.contains_key("nothing"));
        assert!(!out.as_object().unwrap().contains_key("x-owner"));
    }

    #[test]
    fn infers_types() {
        let obj = json!({"properties": {"a": {"type": "string"}}});
        assert_eq!(infer_type(&obj, false), Some("object"));
        assert_eq!(infer_type(&json!({"items": {"type": "string"}}), false), Some("array"));
        assert_eq!(infer_type(&json!({"enum": ["a", "b"]}), false), Some("string"));
        assert_eq!(infer_type(&json!({"const": 5}), false), Some("integer"));
        assert_eq!(infer_type(&json!({"$ref": "#/$defs/X"}), false), None);
        assert_eq!(infer_type(&json!({}), true), Some("object"));
        assert_eq!(infer_type(&json!({}), false), Some("string"));
    }

    #[test]
    fn prepares_root_object_schema() {
        let raw = json!({"properties": {"cmd": {"type": "string"}}});
        let out = prepare_schema(raw, true);
        assert_eq!(out["type"], json!("object"));
    }
}
