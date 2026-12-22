//! JSON `Value` 容错读取的统一纯函数 helper（A4-08 收敛）。
//!
//! 语义逐条对齐历史分散实现，**勿在未核对调用点的情况下「顺手增强」**：
//! - 布尔**只认真 JSON bool**（对齐 `v4_policies::as_bool` / `trae/model_list::bool_field`）：
//!   字符串 `"true"` 不会被当成 `true`；字符串布尔解析仅 [`parse_bool_str`] 显式使用
//!   （对齐 `skill::parse_bool`）。
//! - 字符串 trim 分两档：[`opt_str`] / [`as_str_trimmed`] 去空白且纯空白 → `None`；
//!   [`str_field_or`] **不 trim**（对齐 `v4_policies::as_str`，保留原值首尾空格）。
//! - 所有函数均为无副作用纯函数，便于单测；不引入外部依赖。

use serde_json::Value;

/// `Value::as_str` 的薄包装（缺失 / 非字符串 → `None`）。
pub fn as_str(v: &Value) -> Option<&str> {
    v.as_str()
}

/// 取字符串并 trim；纯空白 / 非字符串 → `None`。
pub fn as_str_trimmed(v: &Value) -> Option<&str> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty())
}

/// 从对象取 `key` 的字符串值：trim 后非空才返回 owned `String`。
///
/// 对齐 `qoder/export_import.rs` 历史私有 `opt_str`：非字符串值（数字 / 布尔 / 对象）
/// 一律 `None`（不做数字转文本）。
pub fn opt_str(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(as_str_trimmed).map(str::to_string)
}

/// 从 `Option<&Value>` 对象取 `key` 字符串；**不 trim**，缺失 / 类型不符回落 `default`。
///
/// 对齐 `v4_policies.rs` 历史私有 `as_str`：原值首尾空格保留（与 [`opt_str`] 的
/// trim 语义刻意不同，迁移时不得合并）。
pub fn str_field_or(obj: Option<&Value>, key: &str, default: &str) -> String {
    obj.and_then(|o| o.get(key))
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| default.to_string())
}

/// 严格布尔字段：只接受 JSON `bool`，缺失 / 非 bool → `false`。
///
/// 对齐 `trae/model_list.rs` 历史私有 `bool_field`。
pub fn bool_field(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// 严格布尔字段带默认值：只接受 JSON `bool`，缺失 / 非 bool → `default`。
///
/// 对齐 `v4_policies.rs` 历史私有 `as_bool`。
pub fn bool_field_or(obj: Option<&Value>, key: &str, default: bool) -> bool {
    obj.and_then(|o| o.get(key))
        .and_then(Value::as_bool)
        .unwrap_or(default)
}

/// 解析字符串布尔：trim 后大小写不敏感 `true` / `false`，其余 → `None`。
///
/// 对齐 `skill.rs` 历史私有 `parse_bool`（frontmatter 文本解析，非 JSON 值）。
pub fn parse_bool_str(value: &str) -> Option<bool> {
    let v = value.trim();
    if v.eq_ignore_ascii_case("true") {
        Some(true)
    } else if v.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    }
}

/// `Option<String>` 经 trim / 非空过滤后回落 `fallback`。
///
/// 对齐 `trae/oauth_client.rs` 历史私有 `pick`。
pub fn pick_nonempty(value: Option<String>, fallback: &str) -> String {
    value
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| fallback.to_string())
}

/// `Option<String>` 经 trim / 非空过滤（空串 / 纯空白 → `None`）。
///
/// 对齐 `trae/oauth_client.rs` 历史私有 `pick_opt`。
pub fn pick_opt(value: Option<String>) -> Option<String> {
    value
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

/// 宽松整数：JSON 数字取 `i64`，数字字符串 trim 后解析，其余 → `None`。
///
/// 对齐 `trae/model_list.rs` 历史私有 `as_i64`（上游个别字段把数字塞进字符串）。
pub fn as_i64_lenient(v: &Value) -> Option<i64> {
    match v {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn opt_str_trims_and_rejects_blank_and_non_string() {
        let v = json!({"a": "  hello  ", "b": "   ", "c": 42, "d": true});
        assert_eq!(opt_str(&v, "a").as_deref(), Some("hello"));
        assert_eq!(opt_str(&v, "b"), None);
        assert_eq!(opt_str(&v, "c"), None, "数字不做字符串转换");
        assert_eq!(opt_str(&v, "d"), None);
        assert_eq!(opt_str(&v, "missing"), None);
        assert_eq!(as_str_trimmed(&json!("  x ")), Some("x"));
        assert_eq!(as_str(&json!("x")), Some("x"));
    }

    #[test]
    fn strict_bool_does_not_coerce_string_and_defaults() {
        let v = json!({"t": true, "f": false, "s": "true", "n": 1});
        assert!(bool_field(&v, "t"));
        assert!(!bool_field(&v, "f"));
        assert!(!bool_field(&v, "s"), "字符串 \"true\" 不得被当布尔");
        assert!(!bool_field(&v, "n"));
        assert!(!bool_field(&v, "missing"));
        assert!(bool_field_or(Some(&v), "missing", true));
        // 非 bool（字符串 "true"）不被强转，按契约回落传入的 default（true/false 都验证）。
        assert!(bool_field_or(Some(&v), "s", true));
        assert!(!bool_field_or(Some(&v), "s", false));
        assert!(bool_field_or(None, "t", true));
    }

    #[test]
    fn parse_bool_str_is_case_insensitive_and_trimmed() {
        assert_eq!(parse_bool_str("true"), Some(true));
        assert_eq!(parse_bool_str("  TrUe "), Some(true));
        assert_eq!(parse_bool_str("FALSE"), Some(false));
        assert_eq!(parse_bool_str("yes"), None);
        assert_eq!(parse_bool_str(""), None);
    }

    #[test]
    fn pick_helpers_trim_and_fallback() {
        assert_eq!(pick_nonempty(Some("  a ".into()), "fb"), "a");
        assert_eq!(pick_nonempty(Some("   ".into()), "fb"), "fb");
        assert_eq!(pick_nonempty(None, "fb"), "fb");
        assert_eq!(pick_opt(Some(" x ".into())).as_deref(), Some("x"));
        assert_eq!(pick_opt(Some("  ".into())), None);
        assert_eq!(pick_opt(None), None);
    }

    #[test]
    fn str_field_or_keeps_spaces_and_as_i64_lenient() {
        // v4 as_str 不 trim：首尾空格必须保留。
        let v = json!({"name": "  原名  "});
        assert_eq!(str_field_or(Some(&v), "name", "d"), "  原名  ");
        assert_eq!(str_field_or(Some(&v), "missing", "d"), "d");
        assert_eq!(str_field_or(None, "name", "d"), "d");

        assert_eq!(as_i64_lenient(&json!(12)), Some(12));
        assert_eq!(as_i64_lenient(&json!("  -7 ")), Some(-7));
        assert_eq!(as_i64_lenient(&json!(1.5)), None, "浮点不走 i64");
        assert_eq!(as_i64_lenient(&json!("abc")), None);
    }
}
