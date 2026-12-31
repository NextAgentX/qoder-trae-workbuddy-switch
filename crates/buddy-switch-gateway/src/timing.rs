//! 出站耗时拆解（移植 magpie `gateway/nettrace.go` 的可观测子集）。
//!
//! ## 它回答什么
//!
//! 一次慢请求到底慢在哪：是网关自己（排队 / 选号 / 整形）、还是上游（网络 + 厂商处理）。
//! magpie 用 Go 的 `httptrace.ClientTrace` 把 DNS / Connect / TLS / Pool / Send / Wait
//! 全部拆开；本仓用 `reqwest`，拿不到 DNS / 连接 / TLS 挂点，**因此只记录拿得到的三个阶段**，
//! 不伪造缺失字段：
//!
//! - `queueMs`：等来源 / 账号并发与 RPM 闸（`sources::throttle`）的耗时；
//! - `upstreamMs`：真正发出请求 → 收到上游响应头（含网络与厂商等待）；
//! - `ownMs`：从请求进入统一入口到收到响应头之间的网关自有耗时
//!   （`headMs - queueMs - upstreamMs`，下限 0）；
//! - `totalMs`：整次请求总耗时（流式到流结束）。
//!
//! ## 诚实边界
//!
//! - 仅 **上游账本 / API Key 供应商** 两条来源写入 `timing`（唯一接入的两处中继）；
//!   平台中继（WB / Trae / Qoder）与外部平台不写 —— 缺字段即「未采集」，不写 0 冒充。
//! - 重试 / 换号时记的是**最后一次成功尝试**的排队与上游耗时。
//! - `reused` / `dnsMs` / `connectMs` / `tlsMs` 需要连接层挂点（reqwest 不提供），不落键。

use axum::response::Response;
use serde::{Deserialize, Serialize};
use std::time::Instant;

/// 一次成功尝试的阶段耗时（毫秒）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpstreamTiming {
    /// 等来源 / 账号并发与 RPM 闸的耗时。
    pub queue_ms: f64,
    /// 发出请求 → 收到上游响应头（含网络与厂商处理）。
    pub upstream_ms: f64,
    /// 本次请求尝试过的候选次数（含失败换号；至少 1）。
    #[serde(default)]
    pub asks: u32,
}

impl UpstreamTiming {
    /// 毫秒（保留一位小数，与 magpie `tenths` 同口径）。
    pub fn ms_from(started: Instant) -> f64 {
        round_tenth(started.elapsed().as_secs_f64() * 1000.0)
    }
}

/// 毫秒保留一位小数（对齐 magpie `tenths`）。
pub fn round_tenth(ms: f64) -> f64 {
    (ms * 10.0).round() / 10.0
}

/// 把阶段耗时挂到响应扩展上，由统一网关的日志上下文取出。
pub fn attach(response: &mut Response, timing: UpstreamTiming) {
    response.extensions_mut().insert(timing);
}

/// 从响应扩展里取出阶段耗时（取出后不再透传给客户端）。
pub fn take(response: &mut Response) -> Option<UpstreamTiming> {
    response.extensions_mut().remove::<UpstreamTiming>()
}

/// 组装写入请求日志的 `timing` 对象。
///
/// - `head_ms`：从请求进入统一入口到收到上游响应头的耗时；
/// - `total_ms`：整次请求总耗时（流式到流结束 / 非流式到读完响应体）。
pub fn log_value(timing: &UpstreamTiming, head_ms: f64, total_ms: f64) -> serde_json::Value {
    let own = round_tenth((head_ms - timing.queue_ms - timing.upstream_ms).max(0.0));
    serde_json::json!({
        "ownMs": own,
        "queueMs": round_tenth(timing.queue_ms),
        "upstreamMs": round_tenth(timing.upstream_ms),
        "headMs": round_tenth(head_ms),
        "totalMs": round_tenth(total_ms),
        "asks": timing.asks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_ms_is_residual_and_never_negative() {
        let timing = UpstreamTiming {
            queue_ms: 120.0,
            upstream_ms: 300.0,
            asks: 1,
        };
        let value = log_value(&timing, 500.0, 900.0);
        assert_eq!(value["ownMs"], 80.0);
        assert_eq!(value["queueMs"], 120.0);
        assert_eq!(value["upstreamMs"], 300.0);
        assert_eq!(value["headMs"], 500.0);
        assert_eq!(value["totalMs"], 900.0);
        assert_eq!(value["asks"], 1);
        // 阶段之和超过 head（时钟粒度）时不得写出负数。
        let overloaded = UpstreamTiming {
            queue_ms: 200.0,
            upstream_ms: 500.0,
            asks: 2,
        };
        assert_eq!(log_value(&overloaded, 300.0, 800.0)["ownMs"], 0.0);
    }

    #[test]
    fn timing_round_trips_through_response_extensions() {
        let mut response = Response::new(axum::body::Body::empty());
        let timing = UpstreamTiming {
            queue_ms: 1.5,
            upstream_ms: 20.25,
            asks: 1,
        };
        attach(&mut response, timing);
        assert_eq!(take(&mut response), Some(timing));
        assert_eq!(take(&mut response), None, "take 后不得重复取出");
    }

    #[test]
    fn round_tenth_matches_magpie_precision() {
        assert_eq!(round_tenth(1.24), 1.2);
        assert_eq!(round_tenth(1.25), 1.3);
    }
}
