//! 协议编解码共享辅助函数。

use serde_json::Value;
use super::ir::TranslateError;

/// 解析 `data:<mime>;base64,<payload>` 数据 URL，返回 `(mime, payload)`。
/// 非 data URL 返回 `None`。
pub fn parse_data_url(url: &str) -> Option<(Option<String>, String)> {
    let rest = url.strip_prefix("data:")?;
    // 形态：`<mime>;base64,<payload>` 或 `<mime>,<payload>` 或 `,<payload>`。
    if let Some(idx) = rest.find(";base64,") {
        let head = &rest[..idx];
        let payload = &rest[idx + ";base64,".len()..];
        return Some((
            if head.is_empty() { None } else { Some(head.to_string()) },
            payload.to_string(),
        ));
    }
    if let Some(idx) = rest.find(',') {
        let head = &rest[..idx];
        let payload = &rest[idx + 1..];
        return Some((
            if head.is_empty() { None } else { Some(head.to_string()) },
            payload.to_string(),
        ));
    }
    None
}

/// 把 image URL / data URL 规范化为 Image 块所需的 `(url, media_type)`。
/// data URL 的 media type 从头部取出，url 保留原样。
pub fn normalize_image_url(url: &str, media_type: Option<String>) -> (String, Option<String>) {
    if let Some((mime, _)) = parse_data_url(url) {
        let mt = media_type.or(mime);
        (url.to_string(), mt)
    } else {
        (url.to_string(), media_type)
    }
}

/// 取顶层字符串字段（空串视为缺省）。
pub fn top_str(obj: &serde_json::Map<String, Value>, key: &str) -> Option<String> {
    obj.get(key).and_then(|v| v.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// 取顶层 u64 字段（同时兼容 float 形态的数字）。
pub fn top_u64(obj: &serde_json::Map<String, Value>, key: &str) -> Option<u64> {
    obj.get(key).and_then(|v| match v {
        Value::Number(n) => n.as_u64(),
        _ => None,
    })
}

/// 把任意 `Value` 规范为字符串列表（字符串包成单元素，数组逐项取字符串）。
pub fn as_string_list(v: &Value) -> Vec<String> {
    match v {
        Value::String(s) => vec![s.clone()],
        Value::Array(arr) => arr.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
        _ => Vec::new(),
    }
}

/// 读取一个 JSON 值，`null` 归一为 `None`，否则返回 `Some(value)`。
pub fn non_null(v: Value) -> Option<Value> {
    match v {
        Value::Null => None,
        other => Some(other),
    }
}

/// 便捷：要求一个对象。
pub fn as_object(v: &Value) -> Result<&serde_json::Map<String, Value>, TranslateError> {
    v.as_object().ok_or_else(|| TranslateError::new("expected a JSON object"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_data_urls() {
        assert_eq!(
            parse_data_url("data:image/png;base64,Zm9v"),
            Some((Some("image/png".to_string()), "Zm9v".to_string()))
        );
        assert_eq!(
            parse_data_url("data:,plain"),
            Some((None, "plain".to_string()))
        );
        assert_eq!(parse_data_url("https://example.com/a.png"), None);
    }

    #[test]
    fn string_list() {
        assert_eq!(as_string_list(&Value::String("x".into())), vec!["x".to_string()]);
        assert_eq!(
            as_string_list(&serde_json::json!(["a", "b"])),
            vec!["a".to_string(), "b".to_string()]
        );
        assert!(as_string_list(&serde_json::json!(1)).is_empty());
    }
}
