//! 条件路由规则子集（移植 magpie `internal/provider/grouprule.go` + `gateway/rules.go`）。
//!
//! ## 为什么是「子集」
//!
//! magpie 的完整规则集包含 `Where`（tokens / images / effort / agents / folders / compact /
//! time / intent ...）与 `Use` / `More` / `Pause` 组合、嵌套组、smart 策略。本仓网关没有
//! 「工作目录 / agent 名 / 压缩标记 / 意图分类」这些观测面，硬抄只会得到永远不会命中的
//! 规则。因此只保留能如实观测到的条件，**其余字段不落键**：
//!
//! | 条件 | 取值 | 观测来源 |
//! |:--|:--|:--|
//! | `tokens` | 估算请求 tokens（`JSON 字符数 / 4`）下限 | 请求体字符数 |
//! | `images` | `true` = 必须带图片块 | 请求体里的 `image_url` / `type: image` |
//! | `effort` | `off`/`low`/`medium`/`high`/`xhigh` 最低档，或 `on` = 任意非 off | `reasoning_effort` / `reasoning.effort` / `thinking.effort` |
//! | `time` | `{startHour, endHour}`（本地时间，左闭右开，`start > end` 跨零点） | 系统本地时钟 |
//!
//! 动作：
//! - `use`（首个优先账号）+ `more`（其后优先账号）→ 把命中的账号按规则顺序提前；
//! - `pause: true` → 把 `use` 指定的账号从本次候选里移出（全部暂停时回落原候选，不把请求打死）。
//!
//! 规则按数组顺序评估：排序规则取**首个**命中并给出 `use`/`more` 的规则（下标记在 `matched`，
//! 1 起）；`pause` 规则与排序规则互不吞并，命中即生效。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 时间段条件（本地小时，左闭右开；`start > end` 表示跨零点）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeWindow {
    pub start_hour: u8,
    pub end_hour: u8,
}

/// 一条条件路由规则（字段全部可选；无条件的规则 = 兜底命中）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutingRule {
    /// 首选账号 id。
    #[serde(rename = "use", default)]
    pub use_account: Option<String>,
    /// 其后优先的账号 id（按顺序）。
    #[serde(default)]
    pub more: Vec<String>,
    /// 暂停 `use` 指定的账号（本次请求不选它）。
    #[serde(default)]
    pub pause: bool,
    /// 估算请求 tokens 下限（0 = 不限）。
    #[serde(default)]
    pub tokens: u64,
    /// 仅匹配带图片块的请求。
    #[serde(default)]
    pub images: bool,
    /// 最低推理强度：`off` / `low` / `medium` / `high` / `xhigh`，或 `on`（任意非 off）。
    #[serde(default)]
    pub effort: Option<String>,
    /// 时间段条件。
    #[serde(default)]
    pub time: Option<TimeWindow>,
}

/// 评估一次请求所需的观测面。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleContext {
    pub estimated_tokens: u64,
    pub has_images: bool,
    pub effort: Option<String>,
    pub hour: u8,
}

/// 规则评估结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleDecision {
    /// 首个命中并给出 `use` / `more` 的规则（1 起）。
    pub matched: Option<usize>,
    /// 命中的优先账号顺序（`use` + `more`，去重）。
    pub preferred: Vec<String>,
    /// 命中暂停的账号 id。
    pub paused: Vec<String>,
}

/// 校验一条规则（保存配置时调用；错误信息带规则下标，便于定位）。
pub fn validate_rule(rule: &RoutingRule) -> Result<(), String> {
    let use_id = rule
        .use_account
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if rule.pause {
        if use_id.is_none() {
            return Err("pause 规则必须给出 use（要暂停的账号 id）".to_string());
        }
        if !rule.more.is_empty() {
            return Err("pause 规则不支持 more（暂停只针对 use 指定的账号）".to_string());
        }
    } else if use_id.is_none() && rule.more.iter().all(|id| id.trim().is_empty()) {
        return Err("规则必须给出 use 或 more（至少一个账号 id）".to_string());
    }
    if rule.more.iter().any(|id| id.trim().is_empty()) {
        return Err("more 里不能有空账号 id".to_string());
    }
    if let Some(time) = &rule.time {
        if time.start_hour >= 24 || time.end_hour > 24 {
            return Err("time.startHour 必须 < 24，time.endHour 必须 <= 24".to_string());
        }
    }
    if let Some(effort) = &rule.effort {
        let normalized = effort.trim().to_ascii_lowercase();
        if !matches!(
            normalized.as_str(),
            "off" | "low" | "medium" | "high" | "xhigh" | "on"
        ) {
            return Err(format!(
                "effort「{effort}」不受支持：可选 off / low / medium / high / xhigh / on"
            ));
        }
    }
    Ok(())
}

/// 从请求体与本地小时构造评估上下文（纯函数，便于单测）。
pub fn context_from_request(body: &Value, hour: u8) -> RuleContext {
    RuleContext {
        estimated_tokens: estimate_request_tokens(body),
        has_images: has_image_block(body),
        effort: request_effort(body),
        hour: hour.min(23),
    }
}

/// 估算请求 tokens：请求体 JSON 字符数 / 4（与 magpie 的粗估同量级，不依赖 tokenizer）。
pub fn estimate_request_tokens(body: &Value) -> u64 {
    let chars = count_chars(body);
    ((chars / 4) as u64).max(1)
}

fn count_chars(value: &Value) -> usize {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) => 1,
        Value::String(text) => text.chars().count(),
        Value::Array(items) => items.iter().map(count_chars).sum(),
        Value::Object(map) => map
            .iter()
            .map(|(key, value)| key.chars().count() + count_chars(value))
            .sum(),
    }
}

fn has_image_block(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.iter().any(has_image_block),
        Value::Object(map) => {
            if map.contains_key("image_url") {
                return true;
            }
            if matches!(
                map.get("type").and_then(Value::as_str),
                Some("image" | "input_image" | "image_url")
            ) {
                return true;
            }
            map.values().any(has_image_block)
        }
        _ => false,
    }
}

/// 从请求体提取推理强度：`reasoning_effort` / `reasoning.effort` / `thinking.effort`；
/// `thinking.type == "enabled"` 且没有显式档位时记为 `on`。
pub fn request_effort(body: &Value) -> Option<String> {
    let explicit = body
        .get("reasoning_effort")
        .and_then(Value::as_str)
        .or_else(|| {
            body.get("reasoning")
                .and_then(|value| value.get("effort"))
                .and_then(Value::as_str)
        })
        .or_else(|| {
            body.get("thinking")
                .and_then(|value| value.get("effort"))
                .and_then(Value::as_str)
        })
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty());
    if explicit.is_some() {
        return explicit;
    }
    let thinking_on = body
        .get("thinking")
        .and_then(|value| value.get("type"))
        .and_then(Value::as_str)
        .map(|value| value.eq_ignore_ascii_case("enabled"))
        .unwrap_or(false);
    thinking_on.then(|| "on".to_string())
}

fn effort_rank(value: &str) -> Option<u8> {
    match value.trim().to_ascii_lowercase().as_str() {
        "off" | "none" | "disabled" => Some(0),
        "minimal" => Some(1),
        "low" => Some(1),
        "medium" => Some(2),
        "high" => Some(3),
        "xhigh" | "max" => Some(4),
        "on" => Some(1),
        _ => None,
    }
}

fn window_contains(window: &TimeWindow, hour: u8) -> bool {
    let hour = hour.min(23);
    if window.start_hour <= window.end_hour {
        hour >= window.start_hour && hour < window.end_hour
    } else {
        hour >= window.start_hour || hour < window.end_hour
    }
}

/// 单条规则是否命中当前上下文。
pub fn rule_matches(rule: &RoutingRule, ctx: &RuleContext) -> bool {
    if rule.tokens > 0 && ctx.estimated_tokens < rule.tokens {
        return false;
    }
    if rule.images && !ctx.has_images {
        return false;
    }
    if let Some(want) = &rule.effort {
        let want = want.trim().to_ascii_lowercase();
        let Some(actual) = ctx.effort.as_deref().and_then(effort_rank) else {
            return false;
        };
        if want == "on" {
            if actual == 0 {
                return false;
            }
        } else {
            let Some(need) = effort_rank(&want) else {
                return false;
            };
            if actual < need {
                return false;
            }
        }
    }
    if let Some(window) = &rule.time {
        if !window_contains(window, ctx.hour) {
            return false;
        }
    }
    true
}

/// 评估一组规则（按数组顺序）。
pub fn evaluate(rules: &[RoutingRule], ctx: &RuleContext) -> RuleDecision {
    let mut decision = RuleDecision::default();
    for (index, rule) in rules.iter().enumerate() {
        if !rule_matches(rule, ctx) {
            continue;
        }
        if rule.pause {
            if let Some(use_id) = rule.use_account.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
                if !decision.paused.iter().any(|id| id == use_id) {
                    decision.paused.push(use_id.to_string());
                }
            }
            continue;
        }
        let mut ids: Vec<String> = Vec::new();
        if let Some(use_id) = rule.use_account.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
            ids.push(use_id.to_string());
        }
        for more in &rule.more {
            let more = more.trim();
            if !more.is_empty() && !ids.iter().any(|id| id == more) {
                ids.push(more.to_string());
            }
        }
        if ids.is_empty() {
            continue;
        }
        // 排序规则取**首个**命中（与 magpie 一致）；`pause` 规则不受影响、命中即生效。
        if decision.matched.is_some() {
            continue;
        }
        decision.matched = Some(index + 1);
        decision.preferred = ids;
    }
    decision
}

/// 未被暂停的优先账号按 `preferred` 顺序提前，其余候选保持原顺序。
fn order_preferred<T>(candidates: Vec<T>, preferred: &[String], id_of: impl Fn(&T) -> &str) -> Vec<T> {
    if preferred.is_empty() {
        return candidates;
    }
    let mut ranked: Vec<(usize, T)> = candidates
        .into_iter()
        .map(|item| {
            let rank = preferred
                .iter()
                .position(|id| id == id_of(&item))
                .unwrap_or(preferred.len());
            (rank, item)
        })
        .collect();
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.into_iter().map(|(_, item)| item).collect()
}

/// 组合入口：评估 + 应用（供 `sources::upstream` 调用）。
///
/// 全部账号被暂停时回落原候选（不把请求打死）。`hour` 由调用方传入本地小时。
pub fn apply_routing_rules<T>(
    rules: &[RoutingRule],
    body: &Value,
    hour: u8,
    candidates: Vec<T>,
    id_of: impl Fn(&T) -> &str,
) -> (Vec<T>, RuleDecision) {
    let ctx = context_from_request(body, hour);
    let decision = evaluate(rules, &ctx);
    if decision.paused.is_empty() && decision.preferred.is_empty() {
        return (candidates, decision);
    }
    let all_paused = !candidates.is_empty()
        && candidates
            .iter()
            .all(|item| decision.paused.iter().any(|id| id == id_of(item)));
    let filtered: Vec<T> = if all_paused {
        candidates
    } else {
        candidates
            .into_iter()
            .filter(|item| !decision.paused.iter().any(|id| id == id_of(item)))
            .collect()
    };
    (order_preferred(filtered, &decision.preferred, id_of), decision)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ctx(tokens: u64, images: bool, effort: Option<&str>, hour: u8) -> RuleContext {
        RuleContext {
            estimated_tokens: tokens,
            has_images: images,
            effort: effort.map(str::to_string),
            hour,
        }
    }

    #[test]
    fn context_extracts_tokens_images_and_effort() {
        let body = json!({
            "model": "x",
            "reasoning_effort": "high",
            "messages": [{
                "role": "user",
                "content": [
                    {"type": "text", "text": "describe"},
                    {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAAA"}}
                ]
            }]
        });
        let context = context_from_request(&body, 9);
        assert!(context.estimated_tokens > 0);
        assert!(context.has_images);
        assert_eq!(context.effort.as_deref(), Some("high"));
        assert_eq!(context.hour, 9);

        let thinking = json!({"thinking": {"type": "enabled", "budget_tokens": 2048}});
        assert_eq!(request_effort(&thinking).as_deref(), Some("on"));
        assert_eq!(request_effort(&json!({"messages": []})), None);
        let nested = json!({"reasoning": {"effort": "xhigh"}});
        assert_eq!(request_effort(&nested).as_deref(), Some("xhigh"));
    }

    #[test]
    fn conditions_match_tokens_images_effort_and_time_window() {
        let big = RoutingRule {
            tokens: 1000,
            ..Default::default()
        };
        assert!(!rule_matches(&big, &ctx(999, false, None, 9)));
        assert!(rule_matches(&big, &ctx(1000, false, None, 9)));

        let with_images = RoutingRule {
            images: true,
            ..Default::default()
        };
        assert!(!rule_matches(&with_images, &ctx(10, false, None, 9)));
        assert!(rule_matches(&with_images, &ctx(10, true, None, 9)));

        let at_least_high = RoutingRule {
            effort: Some("high".into()),
            ..Default::default()
        };
        assert!(!rule_matches(&at_least_high, &ctx(1, false, Some("medium"), 9)));
        assert!(rule_matches(&at_least_high, &ctx(1, false, Some("xhigh"), 9)));
        assert!(!rule_matches(&at_least_high, &ctx(1, false, None, 9)));
        let any_effort = RoutingRule {
            effort: Some("on".into()),
            ..Default::default()
        };
        assert!(rule_matches(&any_effort, &ctx(1, false, Some("low"), 9)));
        assert!(!rule_matches(&any_effort, &ctx(1, false, Some("off"), 9)));

        // 跨零点窗口：22:00–06:00。
        let night = RoutingRule {
            time: Some(TimeWindow {
                start_hour: 22,
                end_hour: 6,
            }),
            ..Default::default()
        };
        assert!(rule_matches(&night, &ctx(1, false, None, 23)));
        assert!(rule_matches(&night, &ctx(1, false, None, 5)));
        assert!(!rule_matches(&night, &ctx(1, false, None, 6)));
        assert!(!rule_matches(&night, &ctx(1, false, None, 12)));
    }

    #[test]
    fn evaluates_order_and_pause_rules() {
        let rules = vec![
            RoutingRule {
                use_account: Some("acct-b".into()),
                more: vec!["acct-a".into()],
                tokens: 500,
                ..Default::default()
            },
            RoutingRule {
                use_account: Some("acct-c".into()),
                pause: true,
                ..Default::default()
            },
            RoutingRule {
                use_account: Some("acct-fallback".into()),
                ..Default::default()
            },
        ];
        let big = evaluate(&rules, &ctx(800, false, None, 12));
        assert_eq!(big.matched, Some(1), "matched 取首个给出 use/more 的规则（1 起）");
        assert_eq!(big.preferred, vec!["acct-b", "acct-a"]);
        assert_eq!(big.paused, vec!["acct-c"]);

        let small = evaluate(&rules, &ctx(100, false, None, 12));
        assert_eq!(small.matched, Some(3), "tokens 不够时跳过第一条，命中兜底");
        assert_eq!(small.preferred, vec!["acct-fallback"]);
        assert_eq!(small.paused, vec!["acct-c"]);
    }

    #[test]
    fn pause_removes_candidates_but_falls_back_when_all_paused() {
        let ids = ["a", "b", "c"];
        let cells: Vec<(usize, &str)> = ids.iter().enumerate().map(|(i, id)| (i, *id)).collect();
        let rules = vec![
            RoutingRule {
                use_account: Some("b".into()),
                ..Default::default()
            },
            RoutingRule {
                use_account: Some("c".into()),
                pause: true,
                ..Default::default()
            },
        ];
        let (ordered, decision) = apply_routing_rules(
            &rules,
            &json!({"messages": [{"role": "user", "content": "hi"}]}),
            12,
            cells,
            |(_, id)| id,
        );
        let order: Vec<&str> = ordered.iter().map(|(_, id)| *id).collect();
        assert_eq!(order, vec!["b", "a"], "c 被暂停移出，b 提前，a 保持原顺序");
        assert_eq!(decision.matched, Some(1));

        // 全部暂停：回落原候选（不把请求打死）。
        let pause_all = vec![
            RoutingRule {
                use_account: Some("a".into()),
                pause: true,
                ..Default::default()
            },
            RoutingRule {
                use_account: Some("b".into()),
                pause: true,
                ..Default::default()
            },
        ];
        let sparse = vec!["a", "b"];
        let (ordered, _) =
            apply_routing_rules(&pause_all, &json!({}), 12, sparse, |id| id);
        assert_eq!(ordered, vec!["a", "b"]);
    }

    #[test]
    fn validates_rule_shape() {
        assert!(validate_rule(&RoutingRule::default()).is_err());
        assert!(validate_rule(&RoutingRule {
            use_account: Some("a".into()),
            pause: true,
            ..Default::default()
        })
        .is_ok());
        assert!(validate_rule(&RoutingRule {
            use_account: Some("a".into()),
            pause: true,
            more: vec!["b".into()],
            ..Default::default()
        })
        .is_err());
        assert!(validate_rule(&RoutingRule {
            use_account: Some("a".into()),
            effort: Some("turbo".into()),
            ..Default::default()
        })
        .is_err());
        assert!(validate_rule(&RoutingRule {
            use_account: Some("a".into()),
            time: Some(TimeWindow {
                start_hour: 24,
                end_hour: 6
            }),
            ..Default::default()
        })
        .is_err());
    }

    #[test]
    fn rule_serializes_use_with_exact_key() {
        let rule: RoutingRule = serde_json::from_value(json!({
            "use": "acct-1",
            "more": ["acct-2"],
            "tokens": 4000,
            "images": true,
            "effort": "high",
            "time": {"startHour": 9, "endHour": 18}
        }))
        .unwrap();
        assert_eq!(rule.use_account.as_deref(), Some("acct-1"));
        let back = serde_json::to_value(&rule).unwrap();
        assert_eq!(back["use"], "acct-1");
        assert_eq!(back["time"]["startHour"], 9);
    }
}
