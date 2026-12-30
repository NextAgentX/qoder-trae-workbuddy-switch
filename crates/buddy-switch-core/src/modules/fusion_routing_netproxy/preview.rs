//! 跨层接线入口（供 MainAgent 包装为 Tauri command / server HTTP `/api`）。
//!
//! 两个函数均为**纯内存、无副作用**：不读真实环境变量、不发起网络请求；
//! 返回 JSON 中代理 URL 只给脱敏版，绝不携带真实凭据。

use serde_json::Value;
use std::collections::BTreeMap;

use super::netproxy::{
    DefaultProxyPolicy, DomainProxyRule, NetproxyRouter, ProxyEnvSnapshot,
};
use super::strategies::{StrategyCandidate, StrategyContext, StrategySelector};

/// 候选数量护栏（上游 / 预览口径：单次预览候选 ≤ 1,000）。
pub const MAX_PREVIEW_CANDIDATES: usize = 1_000;
/// 预览轮次护栏（默认 8，上限 100）。
pub const MAX_PREVIEW_ROUNDS: i64 = 100;

/// 策略选择预览：用全新选择器连续跑 `count` 轮，返回候选 id / 下标序列。
///
/// - `strategy`：规范名或别名；缺省 `order`；未知策略返回错误。
/// - `candidates_json`：候选 JSON 数组（`StrategyCandidate` 结构）。
/// - `count`：轮次，缺省 8，钳制到 1..=100。
pub fn strategy_pick_preview(
    strategy: Option<String>,
    candidates_json: Option<String>,
    count: Option<i64>,
) -> Result<Value, String> {
    let strategy = strategy.unwrap_or_else(|| "order".to_string());
    let candidates: Vec<StrategyCandidate> = match candidates_json {
        Some(json) if !json.trim().is_empty() => {
            serde_json::from_str::<Vec<StrategyCandidate>>(&json)
                .map_err(|e| format!("[fusion_preview] 候选 JSON 解析失败: {e}"))?
        }
        _ => Vec::new(),
    };
    if candidates.len() > MAX_PREVIEW_CANDIDATES {
        return Err(format!(
            "[fusion_preview] 候选数 {} 超过护栏 {MAX_PREVIEW_CANDIDATES}",
            candidates.len()
        ));
    }
    let rounds = count
        .unwrap_or(8)
        .clamp(1, MAX_PREVIEW_ROUNDS);

    let mut selector = StrategySelector::new();
    let ctx = StrategyContext {
        strategy_name: Some(strategy.clone()),
        ..StrategyContext::default()
    };
    let mut sequence: Vec<String> = Vec::with_capacity(rounds as usize);
    let mut indices: Vec<usize> = Vec::with_capacity(rounds as usize);
    let mut error: Option<String> = None;
    for _ in 0..rounds {
        match selector.pick(&strategy, &candidates, &ctx) {
            Ok(Some(i)) => {
                indices.push(i);
                sequence.push(candidates[i].id.clone());
            }
            Ok(None) => {
                indices.push(usize::MAX);
                sequence.push(String::new());
            }
            Err(e) => {
                error = Some(e.to_string());
                break;
            }
        }
    }
    Ok(serde_json::json!({
        "strategy": strategy,
        "sequence": sequence,
        "indices": indices,
        "error": error,
    }))
}

/// 代理分流预览：按域名规则 + NO_PROXY 对目标 URL 做一次决策，只回脱敏结果。
///
/// - `rules_json`：`DomainProxyRule` 数组；缺省为空规则表。
/// - `no_proxy`：NO_PROXY 逗号分隔串；缺省空串。
/// - 返回 JSON **不含**含密码的 `proxy_url`；`redactedProxyUrl` 仅脱敏地址。
pub fn netproxy_decide_preview(
    target_url: Option<String>,
    rules_json: Option<String>,
    no_proxy: Option<String>,
) -> Result<Value, String> {
    let target = target_url.unwrap_or_default();
    let rules: Vec<DomainProxyRule> = match rules_json {
        Some(json) if !json.trim().is_empty() => {
            serde_json::from_str::<Vec<DomainProxyRule>>(&json)
                .map_err(|e| format!("[fusion_preview] 规则 JSON 解析失败: {e}"))?
        }
        _ => Vec::new(),
    };
    let router = NetproxyRouter::new(
        rules,
        BTreeMap::new(),
        DefaultProxyPolicy::InheritEnv,
        super::netproxy::NoProxyMatcher::parse(no_proxy.unwrap_or_default().as_str()),
    );
    let env = ProxyEnvSnapshot::default();
    let decision = router
        .decide(&target, None, &env)
        .map_err(|e| format!("[fusion_preview] 分流决策失败: {e}"))?;
    Ok(serde_json::json!({
        "targetUrl": target,
        "direct": decision.direct,
        "matchedRule": decision.matched_rule,
        "redactedProxyUrl": decision.redacted_proxy_url,
        "reason": decision.reason,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_strategy_sequence_basic() {
        let candidates = serde_json::json!([
            {"id": "a", "weight": 3, "used_units": 0},
            {"id": "b", "weight": 1, "used_units": 0}
        ])
        .to_string();
        let out = strategy_pick_preview(Some("weight".to_string()), Some(candidates), Some(8))
            .expect("预览成功");
        let seq: Vec<String> = serde_json::from_value(out["sequence"].clone()).unwrap();
        assert_eq!(seq, vec!["a", "a", "b", "a", "a", "a", "b", "a"]);
        assert!(out["error"].is_null());
    }

    #[test]
    fn preview_strategy_unknown_strategy_reports_error() {
        let out = strategy_pick_preview(Some("smart".to_string()), None, Some(2));
        // 未知策略经 pick 进入 error 字段，不 panic。
        let v = out.expect("未知策略不 panic");
        assert!(v["error"].is_string());
    }

    #[test]
    fn preview_netproxy_redacts_password() {
        let rules = serde_json::json!([
            {"domainSuffix": "api.openai.com", "proxyUrl": "http://bot:SuperSecretP@ssw0rd@proxy.example.com:8080", "priority": 0}
        ])
        .to_string();
        let out = netproxy_decide_preview(
            Some("https://api.openai.com/v1".to_string()),
            Some(rules),
            Some("example.com".to_string()),
        )
        .expect("决策成功");
        let text = serde_json::to_string(&out).unwrap();
        assert!(!text.contains("SuperSecretP@ssw0rd"));
        assert_eq!(out["matchedRule"], "domain_suffix");
        assert_eq!(
            out["redactedProxyUrl"].as_str(),
            Some("http://proxy.example.com:8080")
        );
    }

    #[test]
    fn preview_netproxy_no_proxy_direct() {
        let out = netproxy_decide_preview(
            Some("https://cdn.example.com/x".to_string()),
            None,
            Some("example.com".to_string()),
        )
        .expect("决策成功");
        assert_eq!(out["matchedRule"], "no_proxy");
        assert!(out["direct"].as_bool().unwrap());
        assert!(out["redactedProxyUrl"].is_null());
    }
}
