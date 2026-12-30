//! 推理档位（reasoning effort）归一化与 Anthropic 思考预算映射。
//!
//! 依据上游 Magpie `internal/gateway/ir.go`（`effortOf` / `budgetOf` /
//! `effortOfBudget` / `responsesEffort`）与 `internal/provider/modelprefs.go`
//! （`Levels = ["none","minimal","low","medium","high","xhigh","max"]`）。

/// 上游档位排序（弱 → 强），与 `provider.Levels` 一致。
pub const LEVELS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

/// 归一化客户使用的档位名。空串/未知档位返回 `None`（上游 `effortOf` 返回 ""）。
pub fn normalize(raw: &str) -> Option<String> {
    let s = raw.trim().to_lowercase();
    if s.is_empty() {
        return None;
    }
    match s.as_str() {
        "minimal" | "none" => Some("low".to_string()),
        "low" | "medium" | "high" | "xhigh" | "max" => Some(s),
        "ultra" => Some("max".to_string()),
        "persistent" => Some("persistent".to_string()),
        _ => None,
    }
}

/// Responses 专属：`disabled` 是 Responses API 里 Codex persistent 的词。
pub fn normalize_responses(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("disabled") {
        return Some("persistent".to_string());
    }
    normalize(s)
}

/// 档位 → Anthropic `thinking.budget_tokens`（上游 `budgetOf`）。
pub fn budget_of(effort: &str) -> u64 {
    match effort {
        "low" => 4096,
        "medium" => 10000,
        "high" => 24000,
        "xhigh" | "max" | "persistent" => 32000,
        _ => 10000,
    }
}

/// Anthropic 预算 token → 档位（上游 `effortOfBudget`，反向）。
pub fn effort_of_budget(n: u64) -> &'static str {
    match n {
        0 => "",
        1..=4096 => "low",
        4097..=12000 => "medium",
        12001..=24000 => "high",
        _ => "xhigh",
    }
}

/// 该档位是否为关闭思考（上游 `offEffort`：none / minimal）。
pub fn is_off(effort: &str) -> bool {
    matches!(effort, "none" | "minimal")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_known_levels() {
        assert_eq!(normalize("Minimal").as_deref(), Some("low"));
        assert_eq!(normalize("none").as_deref(), Some("low"));
        assert_eq!(normalize("low").as_deref(), Some("low"));
        assert_eq!(normalize("medium").as_deref(), Some("medium"));
        assert_eq!(normalize("high").as_deref(), Some("high"));
        assert_eq!(normalize("xhigh").as_deref(), Some("xhigh"));
        assert_eq!(normalize("max").as_deref(), Some("max"));
        assert_eq!(normalize("ultra").as_deref(), Some("max"));
        assert_eq!(normalize("").as_deref(), None);
        assert_eq!(normalize("light").as_deref(), None);
    }

    #[test]
    fn responses_disabled_is_persistent() {
        assert_eq!(normalize_responses("disabled").as_deref(), Some("persistent"));
        assert_eq!(normalize_responses("Disabled").as_deref(), Some("persistent"));
        assert_eq!(normalize_responses("high").as_deref(), Some("high"));
    }

    #[test]
    fn budget_round_trip() {
        assert_eq!(budget_of("low"), 4096);
        assert_eq!(budget_of("medium"), 10000);
        assert_eq!(budget_of("high"), 24000);
        assert_eq!(budget_of("xhigh"), 32000);
        assert_eq!(budget_of("persistent"), 32000);
        assert_eq!(budget_of("unknown"), 10000);
        assert_eq!(effort_of_budget(0), "");
        assert_eq!(effort_of_budget(4096), "low");
        assert_eq!(effort_of_budget(8000), "medium");
        assert_eq!(effort_of_budget(12000), "medium");
        assert_eq!(effort_of_budget(24000), "high");
        assert_eq!(effort_of_budget(30000), "xhigh");
    }

    #[test]
    fn off_effort() {
        assert!(is_off("none"));
        assert!(is_off("minimal"));
        assert!(!is_off("low"));
    }
}
