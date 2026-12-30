//! 字段值校验与脱敏（纯 Rust，无 regex / 无 chrono serde 依赖）。
//!
//! 校验口径对齐上游 zod 规则（`src/lib/schemas/provider.ts`）与共享字段组件的前端提示：
//! URL、HTTP token 头名、控制字符、枚举候选、数值范围、数组 / 映射条目上限。

use serde_json::Value;

use super::field_spec::{FieldCondition, FieldKind, FieldSpec, ProviderSchema};

/// 单条校验问题。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldIssue {
    /// 字段键。
    pub field: String,
    /// 人类可读问题（不含敏感值）。
    pub message: String,
}

/// 字符是否为 C0 控制字符或 DEL（0x7F）。
pub fn has_control_chars(s: &str) -> bool {
    s.chars().any(|c| (c as u32) <= 0x1F || c as u32 == 0x7F)
}

/// 合法 http/https URL 的纯字符校验（不做完整 URL 解析，等价于上游 zod url 的基线）。
pub fn is_valid_url(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.len() > 2048 || trimmed.contains(' ') {
        return false;
    }
    let rest = if let Some(rest) = trimmed.strip_prefix("https://") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        rest
    } else {
        return false;
    };
    if rest.is_empty() {
        return false;
    }
    // host 部分：取到第一个 '/' 或 '?' 或 ':' 之前，必须含至少一个 '.' 或为 localhost。
    let host_end = rest
        .find(|c| c == '/' || c == '?' || c == ':' || c == '#')
        .unwrap_or(rest.len());
    let host = &rest[..host_end];
    !host.is_empty() && (host.contains('.') || host == "localhost")
}

/// HTTP token 字符集（RFC 7230 `token`）：数字 / 字母 / `!#$%&'*+-.^_`|~`。
pub fn is_valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= super::field_spec::MAX_HEADER_NAME_BYTES
        && name.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(b, b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*' | b'+' | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~')
        })
}

fn value_is_empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        Value::Bool(_) | Value::Number(_) => false,
    }
}

/// 条件是否成立（依赖字段在取值表里满足 equals / not_empty）。
pub fn condition_matches(condition: &FieldCondition, values: &Value) -> bool {
    let dep = values
        .get(&condition.depends_on)
        .or_else(|| values.get(condition.depends_on.as_str()));
    match dep {
        Some(dep) => {
            if condition.empty {
                value_is_empty(dep)
            } else if condition.not_empty {
                !value_is_empty(dep)
            } else if let Some(expected) = &condition.equals {
                dep == expected
            } else {
                true
            }
        }
        None => condition.empty,
    }
}

/// 校验单个字段值；返回问题列表（空列表 = 通过）。
pub fn validate_field(spec: &FieldSpec, value: Option<&Value>) -> Vec<String> {
    let mut issues = Vec::new();

    let Some(v) = value else {
        if spec.required {
            issues.push("必填项缺失".to_string());
        }
        return issues;
    };

    if spec.required && value_is_empty(v) {
        issues.push("必填项不能为空".to_string());
        return issues;
    }
    if value_is_empty(v) {
        return issues;
    }

    match spec.kind {
        FieldKind::String => {
            if let Some(s) = v.as_str() {
                check_length(s, &spec.validation, &mut issues);
                if spec.validation.no_control_chars && has_control_chars(s) {
                    issues.push("不允许包含控制字符（换行 / 制表等）".to_string());
                }
            } else {
                issues.push("应为文本字符串".to_string());
            }
        }
        FieldKind::Url => {
            if let Some(s) = v.as_str() {
                if spec.validation.no_control_chars && has_control_chars(s) {
                    issues.push("不允许包含控制字符".to_string());
                }
                if !is_valid_url(s) {
                    issues.push("应为合法的 http/https 地址".to_string());
                }
            } else {
                issues.push("应为 URL 字符串".to_string());
            }
        }
        FieldKind::Secret => {
            if let Some(s) = v.as_str() {
                if spec.validation.no_control_chars && has_control_chars(s) {
                    issues.push("不允许包含控制字符".to_string());
                }
            } else {
                issues.push("应为密钥字符串".to_string());
            }
        }
        FieldKind::Integer => {
            let n = v.as_i64();
            if let Some(n) = n {
                check_int_range(n, spec, &mut issues);
            } else {
                issues.push("应为整数".to_string());
            }
        }
        FieldKind::Float => {
            let n = v.as_f64();
            if let Some(n) = n {
                check_float_range(n, spec, &mut issues);
            } else {
                issues.push("应为数值".to_string());
            }
        }
        FieldKind::Boolean => {
            if !v.is_boolean() {
                issues.push("应为布尔值".to_string());
            }
        }
        FieldKind::Enum => {
            if let Some(s) = v.as_str() {
                match &spec.choices {
                    None => issues.push("枚举字段未配置候选项".to_string()),
                    Some(choices) => {
                        if !choices.iter().any(|c| c == s) {
                            issues.push(format!("取值不在候选列表: {}", choices.join(" / ")));
                        }
                    }
                }
            } else {
                issues.push("应为枚举字符串".to_string());
            }
        }
        FieldKind::HeaderMap => {
            if let Some(arr) = v.as_array() {
                check_max_items(arr.len(), spec.validation.max_items, &mut issues);
                for entry in arr {
                    let name = entry.get("name").and_then(|n| n.as_str());
                    let value = entry.get("value").and_then(|n| n.as_str());
                    match (name, value) {
                        (Some(name), Some(value)) => {
                            if !is_valid_header_name(name) {
                                issues.push(format!("非法请求头名: {name}"));
                            }
                            if has_control_chars(value) {
                                issues.push(format!("请求头 {name} 含控制字符"));
                            }
                        }
                        _ => issues.push("请求头条目必须为 {\"name\": 字符串, \"value\": 字符串}".to_string()),
                    }
                }
            } else {
                issues.push("应为请求头数组".to_string());
            }
        }
        FieldKind::ModelList => {
            if let Some(arr) = v.as_array() {
                check_max_items(arr.len(), spec.validation.max_items, &mut issues);
                for item in arr {
                    match item.as_str() {
                        Some(s) if s.is_empty() => issues.push("模型 ID 不能为空".to_string()),
                        Some(s) if has_control_chars(s) => {
                            issues.push("模型 ID 含控制字符".to_string())
                        }
                        Some(_) => {}
                        None => issues.push("模型列表条目应为字符串".to_string()),
                    }
                }
            } else {
                issues.push("应为模型 ID 数组".to_string());
            }
        }
        FieldKind::EnvMap => {
            if let Some(obj) = v.as_object() {
                check_max_items(obj.len(), spec.validation.max_items, &mut issues);
                for (k, val) in obj {
                    if has_control_chars(k) {
                        issues.push("环境变量名含控制字符".to_string());
                    }
                    match val.as_str() {
                        Some(s) if has_control_chars(s) => {
                            issues.push(format!("环境变量 {k} 含控制字符"))
                        }
                        Some(_) => {}
                        None => issues.push(format!("环境变量 {k} 的值应为字符串")),
                    }
                }
            } else {
                issues.push("应为环境变量映射对象".to_string());
            }
        }
        FieldKind::JsonConfig => {
            let ok = v.is_object() || v.is_array() || v.as_str().map_or(false, |s| {
                serde_json::from_str::<Value>(s).is_ok()
            });
            if !ok {
                issues.push("应为 JSON 对象 / 数组或可解析的 JSON 字符串".to_string());
            }
        }
    }

    issues
}

fn check_length(s: &str, v: &super::field_spec::FieldValidation, issues: &mut Vec<String>) {
    if let Some(min) = v.min_length {
        if s.chars().count() < min {
            issues.push(format!("长度不少于 {min} 个字符"));
        }
    }
    if let Some(max) = v.max_length {
        if s.chars().count() > max {
            issues.push(format!("长度不超过 {max} 个字符"));
        }
    }
}

fn check_max_items(len: usize, max: Option<usize>, issues: &mut Vec<String>) {
    if let Some(max) = max {
        if len > max {
            issues.push(format!("条目数不超过 {max}"));
        }
    }
}

fn check_int_range(n: i64, spec: &FieldSpec, issues: &mut Vec<String>) {
    if let Some(min) = spec.min.as_ref().and_then(|m| m.as_i64()) {
        if n < min {
            issues.push(format!("数值不小于 {min}"));
        }
    }
    if let Some(max) = spec.max.as_ref().and_then(|m| m.as_i64()) {
        if n > max {
            issues.push(format!("数值不大于 {max}"));
        }
    }
}

fn check_float_range(n: f64, spec: &FieldSpec, issues: &mut Vec<String>) {
    if let Some(min) = spec.min.as_ref().and_then(|m| m.as_f64()) {
        if n < min {
            issues.push(format!("数值不小于 {min}"));
        }
    }
    if let Some(max) = spec.max.as_ref().and_then(|m| m.as_f64()) {
        if n > max {
            issues.push(format!("数值不大于 {max}"));
        }
    }
}

/// 按 Schema 校验整份取值；条件不满足（隐藏）的字段跳过。
pub fn validate_provider_schema(schema: &ProviderSchema, values: &Value) -> Vec<FieldIssue> {
    let mut issues = Vec::new();
    for spec in &schema.fields {
        let visible = match &spec.condition {
            Some(cond) => condition_matches(cond, values),
            None => true,
        };
        if !visible {
            continue;
        }
        let value = values.get(&spec.key).or_else(|| values.get(spec.key.as_str()));
        for message in validate_field(spec, value) {
            issues.push(FieldIssue {
                field: spec.key.clone(),
                message,
            });
        }
    }
    issues
}

/// 递归脱敏：secret 字段值 / 任意字符串在对外描述中替换为 `***`。
pub fn redact_secret(value: &Value) -> Value {
    match value {
        Value::Null => Value::Null,
        Value::Bool(b) => Value::Bool(*b),
        Value::Number(n) => Value::Number(n.clone()),
        Value::String(_) => Value::String("***".to_string()),
        Value::Array(arr) => Value::Array(arr.iter().map(redact_secret).collect()),
        Value::Object(obj) => Value::Object(
            obj.iter()
                .map(|(k, v)| (k.clone(), redact_secret(v)))
                .collect(),
        ),
    }
}

/// 校验 secret 字段的默认值是否安全：只能为 `null` / 缺失 / 空串，不允许携带真实密钥。
pub fn secret_default_is_safe(spec: &FieldSpec) -> bool {
    if !spec.secret {
        return true;
    }
    match &spec.default_value {
        None => true,
        Some(Value::Null) => true,
        Some(Value::String(s)) => s.is_empty(),
        Some(_) => false,
    }
}

/// 整份 Schema 的 secret 默认值安全性（供注册表自检与测试断言）。
pub fn schema_secret_defaults_safe(schema: &ProviderSchema) -> bool {
    schema.fields.iter().all(secret_default_is_safe)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::fusion_provider_schema::field_spec::{
        FieldCondition, FieldKind, FieldSpec, FieldValidation,
    };
    use crate::modules::fusion_provider_schema::registry::build_schema;
    use crate::modules::fusion_provider_schema::AppType;
    use serde_json::json;

    fn string_spec(required: bool) -> FieldSpec {
        let mut f = FieldSpec::new("text", "文本", FieldKind::String);
        f.required = required;
        f
    }

    #[test]
    fn valid_urls_pass() {
        for u in [
            "https://example.com",
            "http://localhost:3000/v1",
            "https://api.openai.com/v1/models",
        ] {
            assert!(is_valid_url(u), "{u} 应通过 URL 校验");
        }
    }

    #[test]
    fn invalid_urls_rejected() {
        for u in ["example.com", "ftp://example.com", "", "https://", "https://example.com/has space"] {
            assert!(!is_valid_url(u), "{u} 应被 URL 校验拒绝");
        }
    }

    #[test]
    fn header_name_valid_tokens() {
        for n in ["X-API-Key", "Content-Type", "x-request-id", "Token"] {
            assert!(is_valid_header_name(n), "{n} 应为合法头名");
        }
    }

    #[test]
    fn header_name_invalid_chars() {
        for n in ["X API", "Bad@Header", "", "头名"] {
            assert!(!is_valid_header_name(n), "{n} 应为非法头名");
        }
    }

    #[test]
    fn control_chars_detected() {
        assert!(has_control_chars("line\nbreak"));
        assert!(has_control_chars("tab\t"));
        assert!(!has_control_chars("plain text 123"));
    }

    #[test]
    fn required_missing_reports_issue() {
        let spec = string_spec(true);
        let issues = validate_field(&spec, None);
        assert_eq!(issues.len(), 1);
        assert!(issues[0].contains("必填"));
    }

    #[test]
    fn required_empty_string_reports_issue() {
        let spec = string_spec(true);
        let issues = validate_field(&spec, Some(&json!("")));
        assert!(!issues.is_empty());
    }

    #[test]
    fn optional_empty_is_ok() {
        let spec = string_spec(false);
        assert!(validate_field(&spec, Some(&json!(""))).is_empty());
        assert!(validate_field(&spec, None).is_empty());
    }

    #[test]
    fn enum_rejects_invalid_choice() {
        let mut spec = FieldSpec::new("mode", "模式", FieldKind::Enum);
        spec.choices = Some(vec!["auto".into(), "stream".into()]);
        let issues = validate_field(&spec, Some(&json!("burst")));
        assert!(!issues.is_empty());
    }

    #[test]
    fn enum_accepts_valid_choice() {
        let mut spec = FieldSpec::new("mode", "模式", FieldKind::Enum);
        spec.choices = Some(vec!["auto".into(), "stream".into()]);
        assert!(validate_field(&spec, Some(&json!("stream"))).is_empty());
    }

    #[test]
    fn header_map_rejects_bad_entry() {
        let spec = FieldSpec::new("headers", "请求头", FieldKind::HeaderMap);
        let value = json!([{ "name": "X Bad", "value": "v" }]);
        assert!(!validate_field(&spec, Some(&value)).is_empty());
    }

    #[test]
    fn header_map_accepts_valid_entry() {
        let spec = FieldSpec::new("headers", "请求头", FieldKind::HeaderMap);
        let value = json!([{ "name": "X-API-Key", "value": "sk-abc" }]);
        assert!(validate_field(&spec, Some(&value)).is_empty());
    }

    #[test]
    fn condition_hidden_field_is_skipped_by_schema_validation() {
        let schema = build_schema(AppType::Kimi);
        // apiKey 已填 → apiKeyEnv 条件隐藏，不参与校验
        let values = json!({ "apiKey": "sk-filled" });
        let issues = validate_provider_schema(&schema, &values);
        assert!(issues.iter().all(|i| i.field != "apiKeyEnv"));
    }

    #[test]
    fn condition_empty_field_is_visible() {
        let schema = build_schema(AppType::Kimi);
        // apiKey 为空 → apiKeyEnv 可见；可选空值不报错
        let values = json!({ "name": "provider", "apiKey": "" });
        let issues = validate_provider_schema(&schema, &values);
        assert!(issues.iter().all(|i| i.message != "必填项缺失"));
    }

    #[test]
    fn condition_matches_equals_and_not_empty() {
        let cond = FieldCondition {
            depends_on: "mode".into(),
            equals: Some(json!("stream")),
            not_empty: false,
            empty: false,
        };
        assert!(condition_matches(&cond, &json!({ "mode": "stream" })));
        assert!(!condition_matches(&cond, &json!({ "mode": "auto" })));

        let not_empty = FieldCondition {
            depends_on: "apiKey".into(),
            equals: None,
            not_empty: true,
            empty: false,
        };
        assert!(condition_matches(&not_empty, &json!({ "apiKey": "x" })));
        assert!(!condition_matches(&not_empty, &json!({ "apiKey": "" })));
    }

    #[test]
    fn redact_secret_redacts_recursively() {
        let value = json!({
            "apiKey": "sk-real-secret",
            "nested": { "accessToken": "tok-123" },
            "tags": ["a", "b"],
            "count": 3,
        });
        let redacted = redact_secret(&value);
        assert_eq!(redacted["apiKey"], json!("***"));
        assert_eq!(redacted["nested"]["accessToken"], json!("***"));
        assert_eq!(redacted["tags"][0], json!("***"));
        assert_eq!(redacted["count"], json!(3));
    }

    #[test]
    fn model_list_rejects_empty_item() {
        let spec = FieldSpec::new("models", "模型", FieldKind::ModelList);
        let issues = validate_field(&spec, Some(&json!(["ok/model", ""])));
        assert!(!issues.is_empty());
    }

    #[test]
    fn env_map_rejects_control_char_value() {
        let spec = FieldSpec::new("env", "环境变量", FieldKind::EnvMap);
        let issues = validate_field(&spec, Some(&json!({ "KEY": "bad\nvalue" })));
        assert!(!issues.is_empty());
    }

    #[test]
    fn url_field_rejects_non_url() {
        let mut spec = FieldSpec::new("baseUrl", "地址", FieldKind::Url);
        spec.validation = FieldValidation {
            url: true,
            no_control_chars: true,
            ..Default::default()
        };
        assert!(!validate_field(&spec, Some(&json!("not a url"))).is_empty());
    }

    #[test]
    fn integer_enforces_range() {
        let mut spec = FieldSpec::new("timeout", "超时", FieldKind::Integer);
        spec.min = Some(json!(1));
        spec.max = Some(json!(600));
        assert!(validate_field(&spec, Some(&json!(30))).is_empty());
        assert!(!validate_field(&spec, Some(&json!(0))).is_empty());
        assert!(!validate_field(&spec, Some(&json!(900))).is_empty());
    }
}
