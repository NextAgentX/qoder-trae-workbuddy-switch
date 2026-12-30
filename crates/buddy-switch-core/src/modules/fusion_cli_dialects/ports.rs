//! 结构化方言端口：JSON / YAML / TOML / `.env` 的解析、合并与渲染。
//!
//! 纪律（与上游 cc-switch `read_providers` / `read` 口径一致）：
//! - **fail-closed**：现有文件解析失败即返回错误，调用方不得覆盖原文件字节；
//! - **块外保留**：只 upsert 托管块内的值，块外键、顺序与注释（文本目标由 `fusion_cfg_env::splice_managed_block` 保字节）不动；
//! - 渲染只产出托管片段，不整文件重排（JSON 根级合并除外）。

use serde::Deserialize;
use serde_json::Value;
use toml_edit::{Array, DocumentMut, Item, Table, Value as TomlValue};

use super::error::DialectError;

// ---------------------------------------------------------------------------
// JSON
// ---------------------------------------------------------------------------

/// 严格解析 JSON；尾随非空白内容按损坏处理（fail-closed）。
pub fn parse_json(bytes: &[u8]) -> Result<Value, DialectError> {
    let mut de = serde_json::Deserializer::from_slice(bytes);
    let value = Value::deserialize(&mut de)?;
    if de.end().is_err() {
        return Err(DialectError::shape("JSON 文档后存在尾随非空白内容"));
    }
    Ok(value)
}

/// 读取现有 JSON 文件；不存在视为空对象 `{}`；空白内容同样视为空对象。
pub fn parse_json_or_empty(bytes: Option<&[u8]>) -> Result<Value, DialectError> {
    match bytes {
        None => Ok(Value::Object(Default::default())),
        Some(b) => {
            if b.iter().all(u8::is_ascii_whitespace) {
                Ok(Value::Object(Default::default()))
            } else {
                parse_json(b)
            }
        }
    }
}

/// 根级合并：`managed` 覆盖同键，既有其余根键原样保留。
pub fn merge_json_root(existing: &Value, managed: &Value) -> Value {
    let mut out = existing.clone();
    if let Some(target) = out.as_object_mut() {
        if let Some(src) = managed.as_object() {
            for (k, v) in src {
                target.insert(k.clone(), v.clone());
            }
        }
    } else {
        out = managed.clone();
    }
    out
}

/// 把托管对象块 upsert 进文档顶层 `block`；既有块必须是对象（损坏形状 fail-closed）。
pub fn merge_json_block_object(
    doc: &mut Value,
    block: &str,
    managed: Value,
) -> Result<(), DialectError> {
    if block == "__root__" {
        *doc = merge_json_root(doc, &managed);
        return Ok(());
    }
    let root = doc
        .as_object_mut()
        .ok_or_else(|| DialectError::shape("JSON 根节点必须是对象"))?;
    match root.get_mut(block) {
        Some(existing) => {
            if !existing.is_object() {
                return Err(DialectError::shape(format!(
                    "托管块 `{block}` 既有值不是对象，拒绝覆盖"
                )));
            }
            let target = existing.as_object_mut().unwrap();
            if let Some(src) = managed.as_object() {
                for (k, v) in src {
                    target.insert(k.clone(), v.clone());
                }
            }
        }
        None => {
            root.insert(block.to_string(), managed);
        }
    }
    Ok(())
}

/// 数组条目归属谓词：返回条目的稳定身份键。
pub type IdentityFn = fn(&Value) -> Option<String>;

/// 按身份键原位替换；新条目追加到末尾；其余条目与顺序保留。
///
/// `block` 为顶层数组键；`identity` 从条目取出身份键（如 `name` 或 `provider:id` 复合键）。
pub fn upsert_json_array(
    doc: &mut Value,
    block: &str,
    entries: &[Value],
    identity: IdentityFn,
) -> Result<(), DialectError> {
    if entries.is_empty() {
        return Ok(());
    }
    let root = doc
        .as_object_mut()
        .ok_or_else(|| DialectError::shape("JSON 根节点必须是对象"))?;
    let arr = match root.get_mut(block) {
        Some(existing) => existing
            .as_array_mut()
            .ok_or_else(|| DialectError::shape(format!("托管块 `{block}` 既有值不是数组")))?,
        None => {
            root.insert(block.to_string(), Value::Array(Vec::new()));
            root.get_mut(block).unwrap().as_array_mut().unwrap()
        }
    };

    for entry in entries {
        let Some(id) = identity(entry) else {
            return Err(DialectError::invalid("数组条目缺少身份键"));
        };
        match arr.iter().position(|item| identity(item) == Some(id.clone())) {
            Some(pos) => arr[pos] = entry.clone(),
            None => arr.push(entry.clone()),
        }
    }
    Ok(())
}

/// 移除归属本工具的数组条目；身份键匹配即删，其余不动。
pub fn remove_json_array(
    doc: &mut Value,
    block: &str,
    identity: IdentityFn,
    owned: &str,
) -> Result<(), DialectError> {
    let Some(root) = doc.as_object_mut() else {
        return Err(DialectError::shape("JSON 根节点必须是对象"));
    };
    let Some(arr) = root.get_mut(block).and_then(|v| v.as_array_mut()) else {
        return Ok(());
    };
    arr.retain(|item| identity(item) != Some(owned.to_string()));
    Ok(())
}

/// 渲染紧凑 JSON（托管片段用；带尾随换行）。
pub fn render_json(value: &Value) -> Result<String, DialectError> {
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    Ok(text)
}

// ---------------------------------------------------------------------------
// YAML
// ---------------------------------------------------------------------------

/// 解析 YAML；空文档视为空 mapping。
pub fn parse_yaml(bytes: &[u8]) -> Result<serde_yaml::Value, DialectError> {
    let text = std::str::from_utf8(bytes).map_err(|_| DialectError::shape("YAML 不是合法 UTF-8"))?;
    let value: serde_yaml::Value = serde_yaml::from_str(text)?;
    if value.is_null() {
        Ok(serde_yaml::Value::Mapping(Default::default()))
    } else {
        Ok(value)
    }
}

/// 读取现有 YAML；不存在 / 空白视为空 mapping。
pub fn parse_yaml_or_empty(bytes: Option<&[u8]>) -> Result<serde_yaml::Value, DialectError> {
    match bytes {
        None => Ok(serde_yaml::Value::Mapping(Default::default())),
        Some(b) => {
            if b.iter().all(u8::is_ascii_whitespace) {
                Ok(serde_yaml::Value::Mapping(Default::default()))
            } else {
                parse_yaml(b)
            }
        }
    }
}

/// 根级合并 YAML mapping。
pub fn merge_yaml_root(existing: &serde_yaml::Value, managed: &serde_yaml::Value) -> serde_yaml::Value {
    let mut out = existing.clone();
    if let Some(target) = out.as_mapping_mut() {
        if let Some(src) = managed.as_mapping() {
            for (k, v) in src {
                target.insert(k.clone(), v.clone());
            }
        }
    } else {
        out = managed.clone();
    }
    out
}

/// 托管对象块 upsert 进 YAML 顶层 mapping。
pub fn merge_yaml_block_object(
    doc: &mut serde_yaml::Value,
    block: &str,
    managed: serde_yaml::Value,
) -> Result<(), DialectError> {
    if block == "__root__" {
        *doc = merge_yaml_root(doc, &managed);
        return Ok(());
    }
    let root = doc
        .as_mapping_mut()
        .ok_or_else(|| DialectError::shape("YAML 根节点必须是 mapping"))?;
    match root.get_mut(&serde_yaml::Value::String(block.to_string())) {
        Some(existing) => {
            if !existing.is_mapping() {
                return Err(DialectError::shape(format!(
                    "托管块 `{block}` 既有值不是 mapping，拒绝覆盖"
                )));
            }
            let target = existing.as_mapping_mut().unwrap();
            if let Some(src) = managed.as_mapping() {
                for (k, v) in src {
                    target.insert(k.clone(), v.clone());
                }
            }
        }
        None => {
            root.insert(serde_yaml::Value::String(block.to_string()), managed);
        }
    }
    Ok(())
}

/// 渲染 YAML（托管片段用；带尾随换行）。
pub fn render_yaml(value: &serde_yaml::Value) -> Result<String, DialectError> {
    let text = serde_yaml::to_string(value)?;
    Ok(text)
}

// ---------------------------------------------------------------------------
// TOML
// ---------------------------------------------------------------------------

/// 解析现有 TOML；不存在 / 空白视为空文档。
pub fn parse_toml_or_empty(bytes: Option<&[u8]>) -> Result<DocumentMut, DialectError> {
    match bytes {
        None => Ok(DocumentMut::new()),
        Some(b) => {
            let text = std::str::from_utf8(b).map_err(|_| DialectError::shape("TOML 不是合法 UTF-8"))?;
            if text.trim().is_empty() {
                Ok(DocumentMut::new())
            } else {
                Ok(text.parse::<DocumentMut>()?)
            }
        }
    }
}

/// 把 `[<table_key>.<id>]` 表 upsert 进 TOML 文档，写入标量字段；表外内容保留。
///
/// `fields` 为扁平键值（字符串 / 整数 / 布尔 / 字符串数组）；嵌套表由调用方先展开。
pub fn upsert_toml_table(
    doc: &mut DocumentMut,
    table_key: &str,
    id: &str,
    fields: &Value,
) -> Result<(), DialectError> {
    let root = doc.as_table_mut();
    if !root.contains_key(table_key) {
        root[table_key] = Item::Table(Table::new());
    }
    let parent = root[table_key]
        .as_table_mut()
        .ok_or_else(|| DialectError::shape(format!("TOML 表 `{table_key}` 形状异常")))?;
    if !parent.contains_key(id) {
        parent[id] = Item::Table(Table::new());
    }
    let table = parent[id]
        .as_table_mut()
        .ok_or_else(|| DialectError::shape(format!("TOML 表 `{id}` 形状异常")))?;
    let obj = fields
        .as_object()
        .ok_or_else(|| DialectError::invalid("TOML 托管字段必须是对象"))?;
    for (k, v) in obj {
        let decoded = match v {
            Value::String(s) => TomlValue::from(s.as_str()),
            Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    TomlValue::from(i)
                } else if let Some(f) = n.as_f64() {
                    TomlValue::from(f)
                } else {
                    return Err(DialectError::invalid(format!("TOML 字段 `{k}` 数值类型不支持")));
                }
            }
            Value::Bool(b) => TomlValue::from(*b),
            Value::Array(arr) => {
                let mut toml_array = Array::new();
                for item in arr {
                    match item {
                        Value::String(s) => toml_array.push(TomlValue::from(s.as_str())),
                        other => {
                            return Err(DialectError::invalid(format!(
                                "TOML 数组字段 `{k}` 元素类型不支持: {other}"
                            )))
                        }
                    }
                }
                TomlValue::Array(toml_array)
            }
            other => {
                return Err(DialectError::invalid(format!(
                    "TOML 字段 `{k}` 类型不支持: {other}"
                )))
            }
        };
        table[k] = Item::Value(decoded);
    }
    Ok(())
}

/// 渲染 TOML 文档文本（带尾随换行）。
pub fn render_toml(doc: &DocumentMut) -> Result<String, DialectError> {
    Ok(doc.to_string())
}

// ---------------------------------------------------------------------------
// .env
// ---------------------------------------------------------------------------

/// 把键值投影成 `KEY=VALUE` 行（每行一个，尾随换行）。值内的 `\n`/`\r` 归一为空格。
pub fn render_env_lines(kv: &std::collections::BTreeMap<String, String>) -> String {
    let mut out = String::new();
    for (k, v) in kv {
        let safe = v
            .chars()
            .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
            .collect::<String>();
        out.push_str(k);
        out.push('=');
        out.push_str(safe.trim_matches('"'));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_json_rejects_trailing_garbage() {
        assert!(parse_json("{\"a\": 1} \"tail\"".as_bytes()).is_err());
    }

    #[test]
    fn parse_json_rejects_corrupt_document() {
        assert!(parse_json("{\"providers\": [ {\"name\": \"x\", ".as_bytes()).is_err());
    }

    #[test]
    fn parse_json_or_empty_missing_is_empty_object() {
        let v = parse_json_or_empty(None).unwrap();
        assert!(v.is_object());
        assert!(v.as_object().unwrap().is_empty());
    }

    #[test]
    fn json_block_object_preserves_root_outside_keys() {
        let mut doc = serde_json::json!({
            "other": { "keep": true },
            "mcp": { "existing": 1 },
        });
        merge_json_block_object(&mut doc, "mcp", serde_json::json!({ "added": 2 })).unwrap();
        assert_eq!(doc["other"]["keep"], true);
        assert_eq!(doc["mcp"]["existing"], 1);
        assert_eq!(doc["mcp"]["added"], 2);
    }

    #[test]
    fn json_block_object_rejects_non_object_block() {
        let mut doc = serde_json::json!({ "mcp": [1, 2] });
        assert!(merge_json_block_object(&mut doc, "mcp", serde_json::json!({ "a": 1 })).is_err());
    }

    #[test]
    fn json_array_upsert_replaces_in_place_and_appends() {
        let mut doc = serde_json::json!({
            "models": [{ "id": "old" }, { "id": "keep" }]
        });
        let entries = vec![
            serde_json::json!({ "id": "old", "v": 2 }),
            serde_json::json!({ "id": "new", "v": 3 }),
        ];
        let identity: IdentityFn = |v| v.get("id").and_then(Value::as_str).map(str::to_string);
        upsert_json_array(&mut doc, "models", &entries, identity).unwrap();
        let arr = doc["models"].as_array().unwrap();
        assert_eq!(arr.len(), 3);
        assert_eq!(arr[0]["id"], "old");
        assert_eq!(arr[0]["v"], 2);
        assert_eq!(arr[1]["id"], "keep");
        assert_eq!(arr[2]["id"], "new");
    }

    #[test]
    fn json_array_remove_only_owned_entry() {
        let mut doc = serde_json::json!({
            "providers": [{ "name": "owned" }, { "name": "other" }]
        });
        let identity: IdentityFn = |v| v.get("name").and_then(Value::as_str).map(str::to_string);
        remove_json_array(&mut doc, "providers", identity, "owned").unwrap();
        let arr = doc["providers"].as_array().unwrap();
        assert_eq!(arr.len(), 1);
        assert_eq!(arr[0]["name"], "other");
    }

    #[test]
    fn yaml_root_merge_preserves_existing_keys() {
        let existing = serde_yaml::from_str("other: keep\n").unwrap();
        let managed = serde_yaml::from_str("added: true\n").unwrap();
        let merged = merge_yaml_root(&existing, &managed);
        assert_eq!(merged["other"], serde_yaml::Value::String("keep".into()));
        assert_eq!(merged["added"], serde_yaml::Value::Bool(true));
    }

    #[test]
    fn yaml_corrupt_document_fails_closed() {
        assert!(parse_yaml("a: [\n  broken: :".as_bytes()).is_err());
    }

    #[test]
    fn toml_upsert_preserves_other_tables() {
        let mut doc = DocumentMut::new();
        upsert_toml_table(&mut doc, "model_providers", "buddy-switch", &serde_json::json!({
            "base_url": "https://x.example.com/v1",
        }))
        .unwrap();
        let mut second = doc.clone();
        upsert_toml_table(&mut second, "model_providers", "other", &serde_json::json!({
            "base_url": "https://y.example.com/v1",
        }))
        .unwrap();
        let text = render_toml(&second).unwrap();
        assert!(text.contains("[model_providers.buddy-switch]"));
        assert!(text.contains("[model_providers.other]"));
        assert!(text.contains("https://x.example.com/v1"));
    }

    #[test]
    fn toml_corrupt_document_fails_closed() {
        assert!(parse_toml_or_empty(Some("[model_providers\n  = ".as_bytes())).is_err());
    }

    #[test]
    fn env_lines_normalize_newlines_and_strip_quotes() {
        let mut kv = std::collections::BTreeMap::new();
        kv.insert("KEY".into(), "\"line1\nline2\"".into());
        let out = render_env_lines(&kv);
        assert!(out.contains("KEY=line1 line2"));
        assert!(!out.contains('"'));
    }
}
