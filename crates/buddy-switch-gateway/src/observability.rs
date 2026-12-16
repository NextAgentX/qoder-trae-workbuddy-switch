//! 路由观测看板聚合（方向 C3）。
//!
//! 看板数值**全部由账本 / 请求日志复算**，不在前端另造一套口径。无样本时
//! 所有比率 / 分位数返回 `None`（前端显示「—」），**不回落 0**：0 是「确实为 0」，
//! 读不到是「不知道」，两者不能混（与 `proxy_kpi` 同一诚实纪律）。
//!
//! 输入是请求日志条目（`logging::RequestMeta::to_value` 同形），字段：
//! `status` / `latencyMs`（TTFB）/ `totalMs`（总耗时）/ `attempts`（换号链）/
//! `cachedTokens`（命中缓存的输入 token）。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 看板聚合指标（无样本时标量字段为 `None`）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteMetrics {
    /// 参与统计的样本数。
    pub sample_count: u64,
    /// 成功请求数（2xx 且无失败摘要）。
    pub success_count: u64,
    /// 发生过换号（failover）的请求数。
    pub failover_count: u64,
    /// 成功率（0..=1；无样本 `None`）。
    pub success_rate: Option<f64>,
    /// failover 占比（0..=1；无样本 `None`）。
    pub failover_rate: Option<f64>,
    /// TTFB 中位数（毫秒；无样本 `None`）。
    pub ttft_p50_ms: Option<i64>,
    /// TTFB P95（毫秒；无样本 `None`）。
    pub ttft_p95_ms: Option<i64>,
    /// TTFB 均值（毫秒；无样本 `None`）。
    pub ttft_avg_ms: Option<f64>,
    /// 总耗时 P95（毫秒；无样本 `None`）。
    pub total_p95_ms: Option<i64>,
    /// 缓存命中率（命中缓存输入 token / 可判定缓存状态的输入 token；无观测 `None`）。
    pub cache_hit_rate: Option<f64>,
    /// 三桶累计 token：prompt（输入）/ completion（输出）/ cached（命中缓存的输入）。
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub cached_tokens: u64,
}

/// 判断一条日志是否为成功请求：2xx 且没有失败摘要。
fn is_success(entry: &Value) -> bool {
    let status = entry.get("status").and_then(Value::as_u64).unwrap_or(0);
    let error = entry.get("error").and_then(Value::as_str);
    (200..300).contains(&status) && error.map(str::is_empty).unwrap_or(true)
}

/// 是否发生过换号（`attempts` 非空即本轮尝试过不止一个号）。
fn is_failover(entry: &Value) -> bool {
    entry
        .get("attempts")
        .and_then(Value::as_array)
        .map(|attempts| !attempts.is_empty())
        .unwrap_or(false)
}

/// 取有序升序数组的百分位（0..=100）；空数组返回 `None`。
fn percentile(sorted: &[i64], p: f64) -> Option<i64> {
    if sorted.is_empty() {
        return None;
    }
    let rank = (p / 100.0 * (sorted.len() as f64 - 1.0)).round() as usize;
    Some(sorted[rank.min(sorted.len() - 1)])
}

/// 从日志条目复算看板指标。
pub fn aggregate(entries: &[Value]) -> RouteMetrics {
    let mut success = 0u64;
    let mut failover = 0u64;
    let mut ttft: Vec<i64> = Vec::new();
    let mut total: Vec<i64> = Vec::new();
    // 缓存命中口径：cachedTokens > 0 记命中；条目带缓存字段（含 0）才进分母。
    let mut cached_input: u64 = 0;
    let mut observed_input: u64 = 0;
    // 三桶累计 token（prompt 输入 / completion 输出 / cached 命中缓存输入）。
    let mut prompt_sum: u64 = 0;
    let mut completion_sum: u64 = 0;
    let mut cached_sum: u64 = 0;

    for entry in entries {
        if is_success(entry) {
            success += 1;
        }
        if is_failover(entry) {
            failover += 1;
        }
        if let Some(latency) = entry.get("latencyMs").and_then(Value::as_i64) {
            if latency >= 0 {
                ttft.push(latency);
            }
        }
        if let Some(total_ms) = entry.get("totalMs").and_then(Value::as_i64) {
            if total_ms >= 0 {
                total.push(total_ms);
            }
        }
        let prompt = entry
            .get("promptTokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let completion = entry
            .get("completionTokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let cached = entry
            .get("cachedTokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        prompt_sum = prompt_sum.saturating_add(prompt);
        completion_sum = completion_sum.saturating_add(completion);
        cached_sum = cached_sum.saturating_add(cached);
        if entry.get("cachedTokens").and_then(Value::as_u64).is_some() {
            cached_input = cached_input.saturating_add(cached);
            observed_input = observed_input.saturating_add(prompt.max(cached));
        }
    }

    let sample_count = entries.len() as u64;
    ttft.sort_unstable();
    total.sort_unstable();

    let rate = |numerator: u64| -> Option<f64> {
        (sample_count > 0).then_some(numerator as f64 / sample_count as f64)
    };

    let ttft_avg = if ttft.is_empty() {
        None
    } else {
        Some(ttft.iter().map(|v| *v as f64).sum::<f64>() / ttft.len() as f64)
    };

    let cache_hit_rate = if observed_input > 0 {
        Some(cached_input as f64 / observed_input as f64)
    } else {
        None
    };

    RouteMetrics {
        sample_count,
        success_count: success,
        failover_count: failover,
        success_rate: rate(success),
        failover_rate: rate(failover),
        ttft_p50_ms: percentile(&ttft, 50.0),
        ttft_p95_ms: percentile(&ttft, 95.0),
        ttft_avg_ms: ttft_avg,
        total_p95_ms: percentile(&total, 95.0),
        cache_hit_rate,
        prompt_tokens: prompt_sum,
        completion_tokens: completion_sum,
        cached_tokens: cached_sum,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry(status: u64, latency: i64, total: i64, attempts: usize, cached: Option<u64>) -> Value {
        json!({
            "status": status,
            "latencyMs": latency,
            "totalMs": total,
            "attempts": vec![json!({"uid": "x"}); attempts],
            "cachedTokens": cached,
            "promptTokens": 100,
            "error": null,
        })
    }

    #[test]
    fn empty_sample_reports_none_not_zero() {
        let metrics = aggregate(&[]);
        assert_eq!(metrics.sample_count, 0);
        assert!(metrics.success_rate.is_none());
        assert!(metrics.failover_rate.is_none());
        assert!(metrics.ttft_p50_ms.is_none());
        assert!(metrics.ttft_p95_ms.is_none());
        assert!(metrics.ttft_avg_ms.is_none());
        assert!(metrics.total_p95_ms.is_none());
        assert!(metrics.cache_hit_rate.is_none());
    }

    #[test]
    fn rates_and_percentiles_recomputed_from_ledger() {
        let entries = vec![
            entry(200, 10, 100, 0, Some(40)),
            entry(200, 20, 200, 1, Some(20)),
            entry(200, 30, 300, 0, Some(0)),
            entry(500, 40, 400, 1, Some(0)),
        ];
        let metrics = aggregate(&entries);
        assert_eq!(metrics.sample_count, 4);
        assert_eq!(metrics.success_count, 3);
        assert_eq!(metrics.failover_count, 2);
        assert_eq!(metrics.success_rate, Some(0.75));
        assert_eq!(metrics.failover_rate, Some(0.5));
        // TTFT 有序 [10,20,30,40]：最近秩 p50→index 2=30，p95→index 3=40。
        assert_eq!(metrics.ttft_p50_ms, Some(30));
        assert_eq!(metrics.ttft_p95_ms, Some(40));
        assert!((metrics.ttft_avg_ms.unwrap() - 25.0).abs() < 1e-9);
        // 总耗时有序 [100,200,300,400]：p95≈400。
        assert_eq!(metrics.total_p95_ms, Some(400));
        // 缓存命中 = (40+20)/(100*4) = 0.15。
        assert!((metrics.cache_hit_rate.unwrap() - 0.15).abs() < 1e-9);
        // 三桶累计：prompt 4×100，cached 40+20，completion 样本未填按 0。
        assert_eq!(metrics.prompt_tokens, 400);
        assert_eq!(metrics.cached_tokens, 60);
        assert_eq!(metrics.completion_tokens, 0);
    }

    #[test]
    fn failed_request_with_error_summary_is_not_success() {
        let mut failed = entry(200, 30, 300, 0, None);
        failed["error"] = json!("upstream reset");
        let metrics = aggregate(&[failed]);
        assert_eq!(metrics.success_count, 0);
        assert_eq!(metrics.success_rate, Some(0.0));
    }

    #[test]
    fn cache_hit_rate_none_when_no_cache_observed() {
        let entries = vec![entry(200, 10, 100, 0, None), entry(200, 20, 200, 0, None)];
        let metrics = aggregate(&entries);
        assert!(metrics.cache_hit_rate.is_none());
    }

    #[test]
    fn single_sample_percentiles_equal_value() {
        let metrics = aggregate(&[entry(200, 77, 500, 0, Some(10))]);
        assert_eq!(metrics.ttft_p50_ms, Some(77));
        assert_eq!(metrics.ttft_p95_ms, Some(77));
        assert_eq!(metrics.total_p95_ms, Some(500));
    }
}
