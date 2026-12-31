//! B3 拒绝学习（sentShapes）：上游 400 指出「不支持某字段」时，记住并按需剥离。
//!
//! 语义（对照 magpie `anthropic_shapes.go` 的 sentShapes）：
//! - 只处理 **400** 且错误文案能解析出字段名的情况；
//! - 学到后**同进程内**对该「上游 host + 模型族」不再发送该字段；**不落盘**（重启即忘）；
//! - 只剥离**顶层**字段（嵌套字段名不带 `.` 才收录），并保护请求骨架字段
//!   （`model` / `messages` / `input` / `contents` / `stream` / `tools` / `system`）——
//!   学错时宁可多试一次 400，也不把请求改到不可用；
//! - 记忆有界（最多 [`MAX_ENTRIES`] 个 host+模型族键）。
//!
//! 集成点：`sources/provider.rs` 出站前按记忆剥离；400 时解析 → 剥离 → 同 Key 重试一次。

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, OnceLock};

use regex::Regex;
use serde_json::Value;

/// 记忆条目上限（host+模型族）；超出时淘汰最早插入的一条。
pub const MAX_ENTRIES: usize = 256;

/// 请求骨架字段：即便上游文案点名也不剥离（剥离会让请求不可用）。
const PROTECTED_FIELDS: &[&str] = &[
    "model", "messages", "input", "contents", "stream", "tools", "system",
];

/// 进程内记忆：`{host}|{model_family}` → 已拒绝字段。
static LEARNED: OnceLock<Mutex<BTreeMap<String, BTreeSet<String>>>> = OnceLock::new();

fn store() -> &'static Mutex<BTreeMap<String, BTreeSet<String>>> {
    LEARNED.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// 模型族：小写后去掉末尾的纯数字 / `vN` / 8 位日期段（`gpt-4o-mini-2024-07-18` → `gpt-4o-mini`）。
pub fn model_family(model: &str) -> String {
    let lower = model.trim().to_ascii_lowercase();
    let base = lower.split(':').next().unwrap_or(&lower);
    let segments: Vec<&str> = base
        .split('-')
        .filter(|segment| !segment.is_empty())
        .collect();
    if segments.is_empty() {
        return base.to_string();
    }
    let mut keep = segments.len();
    while keep > 1 {
        let last = segments[keep - 1];
        let numerish = last.chars().all(|ch| ch.is_ascii_digit());
        let v_number = last.len() > 1
            && last.starts_with('v')
            && last[1..].chars().all(|ch| ch.is_ascii_digit());
        if numerish || v_number {
            keep -= 1;
        } else {
            break;
        }
    }
    segments[..keep].join("-")
}

/// 记忆键：`{host}|{model_family}`（host 大小写不敏感）。
fn memory_key(host: &str, model: &str) -> String {
    format!(
        "{}|{}",
        host.trim().to_ascii_lowercase(),
        model_family(model)
    )
}

/// 该 host + 模型族已学到的字段（副本；空表示没有）。
pub fn learned_fields(host: &str, model: &str) -> Vec<String> {
    let guard = store().lock().unwrap_or_else(|error| error.into_inner());
    guard
        .get(&memory_key(host, model))
        .map(|fields| fields.iter().cloned().collect())
        .unwrap_or_default()
}

/// 从上游 400 文案里解析「被拒绝的字段名」（只取顶层风格的名字：`[A-Za-z0-9_]`）。
pub fn parse_rejected_fields(message: &str) -> Vec<String> {
    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    let patterns = PATTERNS.get_or_init(|| {
        [
            r#"(?i)unrecognized request argument(?: supplied)?[: ]+["'`]?([A-Za-z0-9_]+)"#,
            r#"(?i)unsupported (?:parameter|field|argument)s?[^A-Za-z0-9_]{0,4}([A-Za-z0-9_]+)"#,
            r#"(?i)unexpected (?:field|parameter)[^A-Za-z0-9_]{0,4}([A-Za-z0-9_]+)"#,
            r#"(?i)unknown name ["'`]([A-Za-z0-9_]+)["'`]"#,
            r#"(?i)invalid (?:parameter|field)[^A-Za-z0-9_]{0,4}([A-Za-z0-9_]+)"#,
            r#"(?i)(?:parameter|field) ["'`]([A-Za-z0-9_]+)["'`] is not supported"#,
            r#"(?i)["'`]([A-Za-z0-9_]+)["'`] is not allowed"#,
        ]
        .iter()
        .filter_map(|pattern| Regex::new(pattern).ok())
        .collect()
    });
    let mut fields: Vec<String> = Vec::new();
    for pattern in patterns {
        for capture in pattern.captures_iter(message) {
            let Some(field) = capture.get(1).map(|value| value.as_str()) else {
                continue;
            };
            let field = field.to_ascii_lowercase();
            if PROTECTED_FIELDS.contains(&field.as_str()) {
                continue;
            }
            if !fields.contains(&field) {
                fields.push(field);
            }
        }
    }
    fields
}

/// 记录学到的字段（有界；`fields` 为空时 no-op）。
pub fn remember_fields(host: &str, model: &str, fields: &[String]) {
    if host.trim().is_empty() || fields.is_empty() {
        return;
    }
    let key = memory_key(host, model);
    let mut guard = store().lock().unwrap_or_else(|error| error.into_inner());
    if !guard.contains_key(&key) && guard.len() >= MAX_ENTRIES {
        if let Some(oldest) = guard.keys().next().cloned() {
            guard.remove(&oldest);
        }
    }
    let entry = guard.entry(key).or_default();
    for field in fields {
        entry.insert(field.clone());
    }
}

/// 从入站（上游请求体）剥离给定顶层字段；返回实际剥离数量。
pub fn strip_fields(body: &mut Value, fields: &[String]) -> usize {
    let Some(object) = body.as_object_mut() else {
        return 0;
    };
    let mut removed = 0;
    for field in fields {
        let normalized = field.to_ascii_lowercase();
        if PROTECTED_FIELDS.contains(&normalized.as_str()) {
            continue;
        }
        // 大小写不敏感地移除对应顶层字段（兼容历史记忆里的小写名）。
        let target = object
            .keys()
            .find(|key| key.eq_ignore_ascii_case(field))
            .cloned();
        if let Some(target) = target {
            if object.remove(&target).is_some() {
                removed += 1;
            }
        }
    }
    removed
}

/// 按记忆剥离该 host + 模型族已学到的字段；返回剥离数量。
pub fn strip_learned_fields(body: &mut Value, host: &str, model: &str) -> usize {
    let fields = learned_fields(host, model);
    if fields.is_empty() {
        return 0;
    }
    strip_fields(body, &fields)
}

/// 处理一次 400：解析文案 → 只保留请求体里真实存在的顶层字段 → 记录到记忆。
///
/// 返回本次应从请求体剥离的字段（`None` = 文案没指出字段 / 字段不在顶层 / 已被保护）。
pub fn learn_from_rejection(
    host: &str,
    model: &str,
    body: &Value,
    message: &str,
) -> Option<Vec<String>> {
    if host.trim().is_empty() {
        return None;
    }
    let object = body.as_object()?;
    // 解析结果统一小写，但请求体字段可以是 camelCase（如 `reasoningEffort`）：
    // 按大小写不敏感匹配回真实键名再记忆，否则这类字段永远学不到、剥离不掉。
    let present: Vec<String> = parse_rejected_fields(message)
        .into_iter()
        .filter_map(|field| {
            object
                .keys()
                .find(|key| key.eq_ignore_ascii_case(&field))
                .cloned()
        })
        .collect();
    if present.is_empty() {
        return None;
    }
    remember_fields(host, model, &present);
    Some(present)
}

/// 清空记忆（测试用）。
#[cfg(test)]
pub fn clear_learned() {
    let mut guard = store().lock().unwrap_or_else(|error| error.into_inner());
    guard.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_common_unsupported_field_messages() {
        assert_eq!(
            parse_rejected_fields("Unrecognized request argument supplied: reasoning_effort"),
            vec!["reasoning_effort".to_string()]
        );
        assert_eq!(
            parse_rejected_fields(
                "Unsupported parameter: 'temperature' is not supported with this model."
            ),
            vec!["temperature".to_string()]
        );
        assert_eq!(
            parse_rejected_fields("Unknown name \"thinking\": Cannot find field."),
            vec!["thinking".to_string()]
        );
        assert_eq!(
            parse_rejected_fields("Unexpected field `stream_options`."),
            vec!["stream_options".to_string()]
        );
        assert_eq!(
            parse_rejected_fields("Invalid parameter: top_p"),
            vec!["top_p".to_string()]
        );
        // 保护骨架字段：文案点名也不学。
        assert!(parse_rejected_fields("Unsupported parameter: 'messages'").is_empty());
        // 无关文案不臆造字段。
        assert!(parse_rejected_fields("rate limit exceeded").is_empty());
    }

    #[test]
    fn model_family_strips_trailing_versions_and_dates() {
        assert_eq!(model_family("gpt-4o-mini-2024-07-18"), "gpt-4o-mini");
        assert_eq!(
            model_family("claude-3-5-sonnet-20241022"),
            "claude-3-5-sonnet"
        );
        assert_eq!(model_family("deepseek-v4-pro"), "deepseek-v4-pro");
        assert_eq!(model_family("GLM-5.2:free"), "glm-5.2");
        assert_eq!(model_family("o3"), "o3");
    }

    #[test]
    fn learns_once_and_strips_only_known_top_level_fields() {
        clear_learned();
        let mut body = json!({
            "model": "m",
            "messages": [],
            "reasoning_effort": "high",
            "temperature": 0.7,
            "nested": {"reasoning_effort": "keep"}
        });
        // 第一次 400：学到 reasoning_effort（顶层存在）。
        let learned = learn_from_rejection(
            "api.example.com",
            "gpt-4o-mini-2024-07-18",
            &body,
            "Unrecognized request argument supplied: reasoning_effort",
        )
        .expect("应学到字段");
        assert_eq!(learned, vec!["reasoning_effort".to_string()]);
        assert_eq!(strip_fields(&mut body, &learned), 1);
        assert!(body.get("reasoning_effort").is_none());
        assert_eq!(
            body["nested"]["reasoning_effort"],
            json!("keep"),
            "只剥顶层"
        );

        // 同 host + 同模型族（不同日期后缀）⇒ 出站前直接剥离。
        let mut next = json!({"model": "m", "messages": [], "reasoning_effort": "low"});
        assert_eq!(
            strip_learned_fields(&mut next, "api.example.com", "gpt-4o-mini-2025-01-01"),
            1
        );
        assert!(next.get("reasoning_effort").is_none());

        // 不同 host 不受影响。
        let mut other = json!({"model": "m", "messages": [], "reasoning_effort": "low"});
        assert_eq!(
            strip_learned_fields(&mut other, "other.example.com", "gpt-4o-mini"),
            0
        );
        assert_eq!(other["reasoning_effort"], json!("low"));
        clear_learned();
    }

    #[test]
    fn learns_camel_case_top_level_field_and_strips_it() {
        clear_learned();
        let mut body = json!({
            "model": "m",
            "messages": [],
            "reasoningEffort": "high"
        });
        let learned = learn_from_rejection(
            "api.example.com",
            "gpt-4o-mini",
            &body,
            "Unrecognized request argument supplied: reasoningEffort",
        )
        .expect("camelCase 字段也要学到");
        assert_eq!(learned, vec!["reasoningEffort".to_string()]);
        assert_eq!(strip_fields(&mut body, &learned), 1);
        assert!(body.get("reasoningEffort").is_none());

        // 预置小写记忆也能剥离 camelCase 键（大小写不敏感）。
        let mut second = json!({"model": "m", "messages": [], "reasoningEffort": "low"});
        assert_eq!(
            strip_fields(&mut second, &["reasoningeffort".to_string()]),
            1
        );
        assert!(second.get("reasoningEffort").is_none());
        clear_learned();
    }

    #[test]
    fn learn_ignores_fields_not_present_or_protected() {
        clear_learned();
        let body = json!({"model": "m", "messages": []});
        assert!(
            learn_from_rejection(
                "api.example.com",
                "m",
                &body,
                "Unsupported parameter: 'temperature'"
            )
            .is_none(),
            "字段不在请求体里 ⇒ 不学"
        );
        let body = json!({"model": "m", "messages": []});
        assert!(
            learn_from_rejection(
                "api.example.com",
                "m",
                &body,
                "Unsupported parameter: 'messages'"
            )
            .is_none(),
            "骨架字段不学"
        );
        assert!(learned_fields("api.example.com", "m").is_empty());
    }

    #[test]
    fn memory_is_bounded() {
        clear_learned();
        for index in 0..(MAX_ENTRIES + 10) {
            remember_fields(
                &format!("host-{index}.example.com"),
                "m",
                &["temperature".to_string()],
            );
        }
        let guard = store().lock().unwrap_or_else(|error| error.into_inner());
        assert!(
            guard.len() <= MAX_ENTRIES,
            "记忆必须保持有界: {}",
            guard.len()
        );
        drop(guard);
        clear_learned();
    }
}
