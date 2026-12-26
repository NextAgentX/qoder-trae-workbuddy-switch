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
    /// TTFT P99（毫秒；无样本 `None`）。
    pub ttft_p99_ms: Option<i64>,
    /// 流式阶段耗时（`totalMs - latencyMs`）均值 / P95（毫秒；无样本 `None`）。
    pub stream_avg_ms: Option<f64>,
    pub stream_p95_ms: Option<i64>,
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
    let mut stream_segment: Vec<i64> = Vec::new();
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
        if let (Some(latency), Some(total_ms)) = (
            entry.get("latencyMs").and_then(Value::as_i64),
            entry.get("totalMs").and_then(Value::as_i64),
        ) {
            if latency >= 0 && total_ms >= latency {
                stream_segment.push(total_ms - latency);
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
    stream_segment.sort_unstable();

    let rate = |numerator: u64| -> Option<f64> {
        (sample_count > 0).then_some(numerator as f64 / sample_count as f64)
    };

    let ttft_avg = if ttft.is_empty() {
        None
    } else {
        Some(ttft.iter().map(|v| *v as f64).sum::<f64>() / ttft.len() as f64)
    };

    let stream_avg = if stream_segment.is_empty() {
        None
    } else {
        Some(stream_segment.iter().map(|v| *v as f64).sum::<f64>() / stream_segment.len() as f64)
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
        ttft_p99_ms: percentile(&ttft, 99.0),
        ttft_avg_ms: ttft_avg,
        total_p95_ms: percentile(&total, 95.0),
        stream_avg_ms: stream_avg,
        stream_p95_ms: percentile(&stream_segment, 95.0),
        cache_hit_rate,
        prompt_tokens: prompt_sum,
        completion_tokens: completion_sum,
        cached_tokens: cached_sum,
    }
}

/// 单次请求的时延观测事件（Observer 插件与 TTFT 账本共用；字段与日志条目对齐）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestObservation {
    pub ts: i64,
    pub trace_id: Option<String>,
    pub namespace: Option<String>,
    pub source_kind: Option<String>,
    pub account: String,
    pub model: String,
    pub status: u16,
    pub stream: bool,
    /// 上游首字节（TTFT）。
    pub ttft_ms: i64,
    /// 整次请求总耗时。
    pub total_ms: i64,
    /// 流式阶段耗时（`totalMs - ttftMs`，下限 0）。
    pub stream_ms: i64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub cached_tokens: Option<u64>,
    pub attempts: u64,
    /// 请求体字节数（未读到 / 失败路径记 0）。
    #[serde(default)]
    pub request_bytes: u64,
    /// 响应体字节数（流式累计；未读到 / 失败路径记 0）。
    #[serde(default)]
    pub response_bytes: u64,
    /// SSE 事件条数（`data:` 帧计数；非流式记 0）。
    #[serde(default)]
    pub sse_events: u64,
    /// 流式分块数（收到的 chunk 条数；非流式记 0）。
    #[serde(default)]
    pub stream_chunks: u64,
}

impl RequestObservation {
    /// 从请求日志条目（`RequestMeta::to_value`）构建观测事件；老条目缺字段按 0 / 空兼容。
    pub fn from_log_entry(entry: &Value) -> Self {
        let text = |key: &str| entry.get(key).and_then(Value::as_str).map(str::to_string);
        let ttft_ms = entry.get("latencyMs").and_then(Value::as_i64).unwrap_or(0).max(0);
        let total_ms = entry.get("totalMs").and_then(Value::as_i64).unwrap_or(0).max(ttft_ms);
        let byte_count = |key: &str| entry.get(key).and_then(Value::as_u64).unwrap_or(0);
        Self {
            ts: entry.get("ts").and_then(Value::as_i64).unwrap_or(0),
            trace_id: text("traceId"),
            namespace: text("namespace"),
            source_kind: text("sourceKind"),
            account: text("account").unwrap_or_default(),
            model: text("model").unwrap_or_default(),
            status: entry.get("status").and_then(Value::as_u64).unwrap_or(0) as u16,
            stream: entry.get("stream").and_then(Value::as_bool).unwrap_or(false),
            ttft_ms,
            total_ms,
            stream_ms: total_ms.saturating_sub(ttft_ms),
            prompt_tokens: entry.get("promptTokens").and_then(Value::as_u64).unwrap_or(0),
            completion_tokens: entry.get("completionTokens").and_then(Value::as_u64).unwrap_or(0),
            cached_tokens: entry.get("cachedTokens").and_then(Value::as_u64),
            attempts: entry.get("attempts").and_then(Value::as_array).map(|list| list.len() as u64).unwrap_or(0),
            request_bytes: byte_count("requestBytes"),
            response_bytes: byte_count("responseBytes"),
            sse_events: byte_count("sseEvents"),
            stream_chunks: byte_count("streamChunks"),
        }
    }
}

/// 时延分段账本摘要（TTFT / 流式阶段 / 总耗时）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LatencyBreakdown {
    pub sample_count: u64,
    pub ttft_avg_ms: Option<f64>,
    pub ttft_p50_ms: Option<i64>,
    pub ttft_p95_ms: Option<i64>,
    pub ttft_p99_ms: Option<i64>,
    pub stream_avg_ms: Option<f64>,
    pub stream_p95_ms: Option<i64>,
    pub total_avg_ms: Option<f64>,
    pub total_p95_ms: Option<i64>,
    /// 吞吐（输出 token / 流式阶段秒；无有效样本 `None`）。
    pub output_tokens_per_sec: Option<f64>,
    /// 累计请求体字节（所有样本求和）。
    pub total_request_bytes: u64,
    /// 累计响应体字节（所有样本求和）。
    pub total_response_bytes: u64,
    /// 平均请求体字节（无样本 `None`）。
    pub avg_request_bytes: Option<f64>,
    /// 平均响应体字节（无样本 `None`）。
    pub avg_response_bytes: Option<f64>,
    /// 累计 SSE 事件条数。
    pub total_sse_events: u64,
    /// 累计流式分块数。
    pub total_stream_chunks: u64,
}

/// 从观测事件（或日志条目同形数据）计算时延分段摘要。
pub fn latency_breakdown_from_observations(samples: &[RequestObservation]) -> LatencyBreakdown {
    if samples.is_empty() {
        return LatencyBreakdown::default();
    }
    let mut ttft: Vec<i64> = samples.iter().map(|s| s.ttft_ms).filter(|v| *v >= 0).collect();
    let mut stream: Vec<i64> = samples.iter().map(|s| s.stream_ms).filter(|v| *v >= 0).collect();
    let mut total: Vec<i64> = samples.iter().map(|s| s.total_ms).filter(|v| *v >= 0).collect();
    ttft.sort_unstable();
    stream.sort_unstable();
    total.sort_unstable();
    let avg = |values: &[i64]| -> Option<f64> {
        (!values.is_empty()).then(|| values.iter().map(|v| *v as f64).sum::<f64>() / values.len() as f64)
    };
    let stream_total_ms: i64 = samples.iter().map(|s| s.stream_ms.max(0)).sum();
    let output_tokens: u64 = samples.iter().map(|s| s.completion_tokens).sum();
    let total_request_bytes: u64 = samples.iter().map(|s| s.request_bytes).sum();
    let total_response_bytes: u64 = samples.iter().map(|s| s.response_bytes).sum();
    let total_sse_events: u64 = samples.iter().map(|s| s.sse_events).sum();
    let total_stream_chunks: u64 = samples.iter().map(|s| s.stream_chunks).sum();
    let sample_count = samples.len() as f64;
    let avg_bytes = |total: u64| -> Option<f64> {
        if sample_count > 0.0 {
            Some(total as f64 / sample_count)
        } else {
            None
        }
    };
    LatencyBreakdown {
        sample_count: samples.len() as u64,
        ttft_avg_ms: avg(&ttft),
        ttft_p50_ms: percentile(&ttft, 50.0),
        ttft_p95_ms: percentile(&ttft, 95.0),
        ttft_p99_ms: percentile(&ttft, 99.0),
        stream_avg_ms: avg(&stream),
        stream_p95_ms: percentile(&stream, 95.0),
        total_avg_ms: avg(&total),
        total_p95_ms: percentile(&total, 95.0),
        output_tokens_per_sec: (stream_total_ms > 0)
            .then(|| output_tokens as f64 / (stream_total_ms as f64 / 1000.0)),
        total_request_bytes,
        total_response_bytes,
        avg_request_bytes: avg_bytes(total_request_bytes),
        avg_response_bytes: avg_bytes(total_response_bytes),
        total_sse_events,
        total_stream_chunks,
    }
}

/// 从日志条目计算时延分段摘要（供 HTTP API / 管理面直接消费）。
pub fn latency_breakdown(entries: &[Value]) -> LatencyBreakdown {
    let samples: Vec<RequestObservation> = entries
        .iter()
        .map(RequestObservation::from_log_entry)
        .collect();
    latency_breakdown_from_observations(&samples)
}

/// TTFT / 时延分段账本文件路径：`store_dir/latency_ledger.jsonl`。
pub fn latency_ledger_path() -> std::path::PathBuf {
    buddy_switch_core::modules::config::store_dir().join("latency_ledger.jsonl")
}

/// 追加一条时延样本到账本（best-effort；失败不影响请求）。
pub fn append_latency_ledger(sample: &RequestObservation) {
    let path = latency_ledger_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut line) = serde_json::to_string(sample) {
        line.push('\n');
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            use std::io::Write;
            let _ = file.write_all(line.as_bytes());
        }
    }
}

/// 读取最近 `limit` 条时延账本样本（文件缺失 / 坏行跳过）。
pub fn load_latency_ledger(limit: usize) -> Vec<RequestObservation> {
    let Ok(text) = std::fs::read_to_string(latency_ledger_path()) else {
        return Vec::new();
    };
    let mut samples: Vec<RequestObservation> = text
        .lines()
        .filter_map(|line| serde_json::from_str::<RequestObservation>(line).ok())
        .collect();
    if samples.len() > limit {
        samples.drain(..samples.len() - limit);
    }
    samples
}

/// 字节级账本文件路径：`store_dir/byte_ledger.jsonl`。
///
/// 与 [`latency_ledger_path`] 同一条 [`RequestObservation`]（带 `traceId` / `ts`），
/// 可按 `traceId` / 时间关联；字节字段缺失的老条目反序列化后按 0 兼容。
pub fn byte_ledger_path() -> std::path::PathBuf {
    buddy_switch_core::modules::config::store_dir().join("byte_ledger.jsonl")
}

/// 追加一条字节级样本到账本（best-effort；失败不影响请求）。
pub fn append_byte_ledger(sample: &RequestObservation) {
    let path = byte_ledger_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut line) = serde_json::to_string(sample) {
        line.push('\n');
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            use std::io::Write;
            let _ = file.write_all(line.as_bytes());
        }
    }
}

/// 读取最近 `limit` 条字节级账本样本（文件缺失 / 坏行跳过）。
pub fn load_byte_ledger(limit: usize) -> Vec<RequestObservation> {
    let Ok(text) = std::fs::read_to_string(byte_ledger_path()) else {
        return Vec::new();
    };
    let mut samples: Vec<RequestObservation> = text
        .lines()
        .filter_map(|line| serde_json::from_str::<RequestObservation>(line).ok())
        .collect();
    if samples.len() > limit {
        samples.drain(..samples.len() - limit);
    }
    samples
}

/// Observer 插件接口（§14.2）：请求完成写日志时被调用，可做账本 / 指标 / 外发集成。
///
/// 实现必须是**非阻塞、快速、幂等失败**：返回后不影响请求路径；插件内异常由实现自行兜底。
///
/// ## 外部 Observer 协议（`store_dir/observers.json`）
///
/// 配置为 JSON 数组，元素形如：
///
/// ```json
/// { "name": "my-observer", "command": "python", "args": ["observer.py"], "timeoutMs": 500, "enabled": true }
/// ```
///
/// - 每条观测事件序列化为**一行** camelCase JSON（[`RequestObservation`]），经子进程
///   **stdin** 写入；写完关闭 stdin（EOF）。
/// - `stdout` / `stderr` 一律忽略（`null`）；子进程退出码**忽略**，不据此判定成败。
/// - 投递走跨 Observer 共享的有界线程池（固定 worker、共享有界队列）；队满丢弃最新事件并计数。
/// - 投递有界超时（`timeoutMs`，缺省 500ms，下限 50ms）；超时整树终止子进程（Unix 进程组
///   `killpg(SIGKILL)`，Windows `taskkill /T /F`），失败兜底单进程 kill。
/// - 启动失败 / 写 stdin 失败 / 超时 / 等待异常：在有界次数内重试（[`EXTERNAL_OBSERVER_MAX_ATTEMPTS`]，
///   指数退避）；超限 / 重试队列满 / panic 记一条 `runtime_log` warn 并累计失败 / 丢弃，
///   **不 panic、不阻塞主链路**。
/// - 配置文件缺失 / 坏 JSON / `enabled: false` / 空 `name` / 空 `command`：静默跳过。
pub trait Observer: Send + Sync {
    fn name(&self) -> &str;
    fn on_observation(&self, observation: &RequestObservation);
}

/// 内置 Observer：把每条请求的 TTFT / 流式分段追加到全局时延账本，
/// 同时把字节级样本追加到字节账本（同一条 [`RequestObservation`]，可按 `traceId` 关联）。
pub struct LatencyLedgerObserver;

impl Observer for LatencyLedgerObserver {
    fn name(&self) -> &str {
        "latency-ledger"
    }

    fn on_observation(&self, observation: &RequestObservation) {
        append_latency_ledger(observation);
        append_byte_ledger(observation);
    }
}

/// 外部 Observer 配置（`store_dir/observers.json` 数组元素；camelCase）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalObserverConfig {
    /// Observer 名称（注册表同名替换；不得与内置 `latency-ledger` 冲突）。
    pub name: String,
    /// 可执行命令（PATH 查找或绝对路径）。
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// 单次投递超时（毫秒；缺省 500，下限 50）。
    #[serde(default = "default_observer_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_observer_enabled")]
    pub enabled: bool,
}

fn default_observer_timeout_ms() -> u64 {
    500
}

fn default_observer_enabled() -> bool {
    true
}

/// 共享池默认队列容量；溢出按丢弃策略处理，不阻塞主链路、不撑爆内存。
pub const EXTERNAL_OBSERVER_QUEUE_CAPACITY: usize = 256;
/// 单次投递超时下限（毫秒）。
pub const EXTERNAL_OBSERVER_MIN_TIMEOUT_MS: u64 = 50;
/// 单条事件默认最大投递尝试次数（含首次；失败后有界重试，不无限重放）。
pub const EXTERNAL_OBSERVER_MAX_ATTEMPTS: u8 = 3;
/// 重试退避默认基数（毫秒）；退避 = 基数 * 2^(attempt-1)。
const RETRY_BACKOFF_BASE_MS: u64 = 20;

// ---- 池参数上下限（保存时越界拒绝，不落盘）----
const POOL_MIN_WORKERS: u32 = 1;
const POOL_MAX_WORKERS: u32 = 16;
const POOL_MIN_QUEUE_CAPACITY: usize = 1;
const POOL_MAX_QUEUE_CAPACITY: usize = 4096;
const POOL_MIN_MAX_ATTEMPTS: u8 = 1;
const POOL_MAX_MAX_ATTEMPTS: u8 = 10;
const POOL_MIN_BACKOFF_BASE_MS: u64 = 0;
const POOL_MAX_BACKOFF_BASE_MS: u64 = 5000;

/// 主链路（`emit_observation`）上外部配置指纹检查的最小间隔；GET 管理面读取不节流、强制检查。
const CONFIG_POLL_INTERVAL_MS: u64 = 1000;

/// 外部 Observer 共享池可选配置（`observers.json` 的 `pool` 段；各字段可缺省，缺省走默认值）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExternalObserverPoolConfig {
    #[serde(default)]
    pub workers: Option<u32>,
    #[serde(default)]
    pub queue_capacity: Option<usize>,
    #[serde(default)]
    pub max_attempts: Option<u8>,
    #[serde(default)]
    pub backoff_base_ms: Option<u64>,
}

/// 解析并校验后的生效池参数（缺省字段回填默认值；对外序列化为 camelCase）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedPoolConfig {
    pub workers: usize,
    pub queue_capacity: usize,
    pub max_attempts: u8,
    pub backoff_base_ms: u64,
}

fn default_pool_workers() -> usize {
    std::thread::available_parallelism()
        .map(|parallelism| parallelism.get().clamp(2, 4))
        .unwrap_or(2)
}

impl Default for ResolvedPoolConfig {
    fn default() -> Self {
        Self {
            workers: default_pool_workers(),
            queue_capacity: EXTERNAL_OBSERVER_QUEUE_CAPACITY,
            max_attempts: EXTERNAL_OBSERVER_MAX_ATTEMPTS,
            backoff_base_ms: RETRY_BACKOFF_BASE_MS,
        }
    }
}

impl ResolvedPoolConfig {
    /// 转为可落盘的可选配置（显式写出当前生效值）。
    pub fn to_raw(&self) -> ExternalObserverPoolConfig {
        ExternalObserverPoolConfig {
            workers: Some(self.workers as u32),
            queue_capacity: Some(self.queue_capacity),
            max_attempts: Some(self.max_attempts),
            backoff_base_ms: Some(self.backoff_base_ms),
        }
    }
}

/// 单个 Observer 的运行期计数（成功 / 失败 / 丢弃 / 重试），快照对外序列化。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObserverCounterEntry {
    pub name: String,
    pub sent: u64,
    pub failed: u64,
    pub dropped: u64,
    pub retried: u64,
}

/// 全部外部 Observer 计数合计。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObserverCounterTotals {
    pub sent: u64,
    pub failed: u64,
    pub dropped: u64,
    pub retried: u64,
}

/// 外部 Observer 运行期统计快照：合计 + 按 Observer 明细（配置中已启用但尚无事件者计数为 0）。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObserverStatsSnapshot {
    pub totals: ObserverCounterTotals,
    pub observers: Vec<ObserverCounterEntry>,
}

/// 校验并解析池配置；任一越界字段返回中文错误，不静默截断。
pub fn normalize_external_observer_pool(
    pool: &ExternalObserverPoolConfig,
) -> Result<ResolvedPoolConfig, String> {
    let workers = match pool.workers {
        Some(value) if !(POOL_MIN_WORKERS..=POOL_MAX_WORKERS).contains(&value) => {
            return Err(format!(
                "pool.workers 须在 {POOL_MIN_WORKERS}..={POOL_MAX_WORKERS} 之间"
            ));
        }
        Some(value) => value as usize,
        None => default_pool_workers(),
    };
    let queue_capacity = match pool.queue_capacity {
        Some(value) if !(POOL_MIN_QUEUE_CAPACITY..=POOL_MAX_QUEUE_CAPACITY).contains(&value) => {
            return Err(format!(
                "pool.queueCapacity 须在 {POOL_MIN_QUEUE_CAPACITY}..={POOL_MAX_QUEUE_CAPACITY} 之间"
            ));
        }
        Some(value) => value,
        None => EXTERNAL_OBSERVER_QUEUE_CAPACITY,
    };
    let max_attempts = match pool.max_attempts {
        Some(value) if !(POOL_MIN_MAX_ATTEMPTS..=POOL_MAX_MAX_ATTEMPTS).contains(&value) => {
            return Err(format!(
                "pool.maxAttempts 须在 {POOL_MIN_MAX_ATTEMPTS}..={POOL_MAX_MAX_ATTEMPTS} 之间"
            ));
        }
        Some(value) => value,
        None => EXTERNAL_OBSERVER_MAX_ATTEMPTS,
    };
    let backoff_base_ms = match pool.backoff_base_ms {
        Some(value) if !(POOL_MIN_BACKOFF_BASE_MS..=POOL_MAX_BACKOFF_BASE_MS).contains(&value) => {
            return Err(format!(
                "pool.backoffBaseMs 须在 {POOL_MIN_BACKOFF_BASE_MS}..={POOL_MAX_BACKOFF_BASE_MS} 之间"
            ));
        }
        Some(value) => value,
        None => RETRY_BACKOFF_BASE_MS,
    };
    Ok(ResolvedPoolConfig {
        workers,
        queue_capacity,
        max_attempts,
        backoff_base_ms,
    })
}

/// 落盘形状：新对象 `{ observers, pool }`；读取兼容旧版裸数组文件。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExternalObserverStore {
    #[serde(default)]
    observers: Vec<ExternalObserverConfig>,
    #[serde(default)]
    pool: ExternalObserverPoolConfig,
}

/// 解析配置文本：先按对象 `{ observers, pool }` 解析；失败回落旧版裸数组；空文件 / 坏 JSON 降级。
fn parse_observer_store(text: &str) -> Result<ExternalObserverStore, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(ExternalObserverStore::default());
    }
    if let Ok(store) = serde_json::from_str::<ExternalObserverStore>(trimmed) {
        return Ok(store);
    }
    let observers: Vec<ExternalObserverConfig> = serde_json::from_str(trimmed)
        .map_err(|error| format!("解析 observers.json 失败：{error}"))?;
    Ok(ExternalObserverStore {
        observers,
        pool: ExternalObserverPoolConfig::default(),
    })
}

/// 外部 Observer 运行期计数（成功 / 失败 / 队满丢弃 / 触发重试）；经 `GET /api/external-observers`
/// 等管理面以 `stats` 暴露（合计 + 按 Observer 明细）。
#[derive(Clone, Default)]
struct ObserverCounters {
    sent: std::sync::Arc<std::sync::atomic::AtomicU64>,
    failed: std::sync::Arc<std::sync::atomic::AtomicU64>,
    dropped: std::sync::Arc<std::sync::atomic::AtomicU64>,
    retried: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

/// 按 Observer 名称保留的全局计数；重载同名 Observer 时沿用旧计数，不随注册表重建清零。
static PER_NAME_COUNTERS: std::sync::LazyLock<
    std::sync::RwLock<std::collections::HashMap<String, std::sync::Arc<ObserverCounters>>>,
> = std::sync::LazyLock::new(|| std::sync::RwLock::new(std::collections::HashMap::new()));

fn counters_for(name: &str) -> ObserverCounters {
    let mut map = PER_NAME_COUNTERS.write().unwrap_or_else(|error| error.into_inner());
    let entry = map
        .entry(name.to_string())
        .or_insert_with(|| std::sync::Arc::new(ObserverCounters::default()))
        .clone();
    ObserverCounters {
        sent: entry.sent.clone(),
        failed: entry.failed.clone(),
        dropped: entry.dropped.clone(),
        retried: entry.retried.clone(),
    }
}

/// 外部配置文件指纹 watch：记录上次观测到的内容指纹 / 存在性与最近检查时间。
struct ConfigWatch {
    fingerprint: Option<u64>,
    exists: bool,
    last_check: std::time::Instant,
}

impl Default for ConfigWatch {
    fn default() -> Self {
        Self {
            fingerprint: None,
            exists: false,
            last_check: std::time::Instant::now(),
        }
    }
}

static CONFIG_WATCH: std::sync::LazyLock<std::sync::RwLock<ConfigWatch>> =
    std::sync::LazyLock::new(|| std::sync::RwLock::new(ConfigWatch::default()));

/// 待投递任务：随共享线程池在 worker 间流转；重试任务仍回到同一有界队列。
#[derive(Clone)]
struct ObserverJob {
    config: ExternalObserverConfig,
    observation: RequestObservation,
    attempt: u8,
    counters: ObserverCounters,
}

/// 跨全部外部 Observer 共享的有界线程池：固定 worker 数、共享一条有界队列；
/// worker 数 / 队列容量变化时由 [`apply_pool_config`] 重建（旧池排空后退出）。
struct ObserverPool {
    tx: std::sync::mpsc::SyncSender<ObserverJob>,
    workers: usize,
    queue_capacity: usize,
}

impl Clone for ObserverPool {
    fn clone(&self) -> Self {
        Self {
            tx: self.tx.clone(),
            workers: self.workers,
            queue_capacity: self.queue_capacity,
        }
    }
}

/// 当前生效的池参数（重试次数 / 退避基数随新投递读取；worker 数 / 队列容量决定池结构）。
/// `None` 表示尚未从配置文件加载，回落 [`ResolvedPoolConfig::default`]。
static POOL_CONFIG: std::sync::RwLock<Option<ResolvedPoolConfig>> = std::sync::RwLock::new(None);
static OBSERVER_POOL: std::sync::RwLock<Option<ObserverPool>> = std::sync::RwLock::new(None);

fn current_pool_config() -> ResolvedPoolConfig {
    POOL_CONFIG
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
        .unwrap_or_default()
}

impl ObserverPool {
    /// 按生效参数拉起共享池 worker；线程启动失败时接收端随闭包释放，后续 try_send 记失败。
    fn spawn(cfg: &ResolvedPoolConfig) -> Self {
        let (tx, rx) = std::sync::mpsc::sync_channel::<ObserverJob>(cfg.queue_capacity.max(1));
        // `mpsc::Receiver` 非 `Sync`，用 `Mutex` 包裹后由固定 worker 共享取任务。
        let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));
        for index in 0..cfg.workers.max(1) {
            let rx = rx.clone();
            let _ = std::thread::Builder::new()
                .name(format!("observer-pool-{index}"))
                .spawn(move || loop {
                    let job = {
                        let guard = match rx.lock() {
                            Ok(guard) => guard,
                            Err(_) => return,
                        };
                        match guard.recv() {
                            Ok(job) => job,
                            Err(_) => return,
                        }
                        // guard 在取出任务后立即释放，投递 / 退避等待不占用锁。
                    };
                    run_observer_job(&job);
                });
        }
        Self {
            tx,
            workers: cfg.workers,
            queue_capacity: cfg.queue_capacity,
        }
    }
}

fn observer_pool() -> ObserverPool {
    if let Some(pool) = OBSERVER_POOL
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()
    {
        return pool.clone();
    }
    let mut guard = OBSERVER_POOL.write().unwrap_or_else(|error| error.into_inner());
    if guard.is_none() {
        let cfg = current_pool_config();
        *guard = Some(ObserverPool::spawn(&cfg));
    }
    guard.as_ref().expect("pool 已初始化").clone()
}

/// 应用新池参数：更新全局生效配置；worker 数 / 队列容量变化时重建共享池，旧池任务继续排空。
fn apply_pool_config(resolved: &ResolvedPoolConfig) {
    *POOL_CONFIG.write().unwrap_or_else(|error| error.into_inner()) = Some(resolved.clone());
    let mut guard = OBSERVER_POOL.write().unwrap_or_else(|error| error.into_inner());
    let rebuild = match guard.as_ref() {
        Some(pool) => {
            pool.workers != resolved.workers || pool.queue_capacity != resolved.queue_capacity
        }
        None => true,
    };
    if rebuild {
        *guard = Some(ObserverPool::spawn(resolved));
    }
}

/// 执行一条投递任务；失败在有界次数内回到同一队列重试，超限 / 无容量 / panic 均降级计数。
fn run_observer_job(job: &ObserverJob) {
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        dispatch_external_observation(&job.config, &job.observation)
    }));
    match outcome {
        Ok(Ok(())) => {
            job.counters.sent.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(Err(reason)) => {
            let pool_cfg = current_pool_config();
            if job.attempt < pool_cfg.max_attempts {
                job.counters.retried.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let backoff = std::time::Duration::from_millis(
                    pool_cfg.backoff_base_ms.saturating_mul(
                        1u64 << job.attempt.saturating_sub(1) as u32,
                    ),
                );
                std::thread::sleep(backoff);
                let retry = ObserverJob {
                    attempt: job.attempt.saturating_add(1),
                    ..job.clone()
                };
                match observer_pool().tx.try_send(retry) {
                    Ok(()) => {}
                    Err(std::sync::mpsc::TrySendError::Full(retry_job)) => {
                        retry_job.counters.dropped.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        warn_external_observer(&job.config.name, "重试队列已满，事件丢弃");
                    }
                    Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                        job.counters.failed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        warn_external_observer(&job.config.name, "投递线程池已停止");
                    }
                }
            } else {
                job.counters.failed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                warn_external_observer(&job.config.name, &reason);
            }
        }
        Err(_) => {
            job.counters.failed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            warn_external_observer(&job.config.name, "投递线程 panic，已隔离");
        }
    }
}

/// 外部 Observer：观测事件进入跨 Observer 共享的有界线程池异步投递；失败 / 超时 /
/// 队列满 / 重试超限均降级计数，不阻塞主链路、不 panic。
struct ExternalObserver {
    config: ExternalObserverConfig,
    counters: ObserverCounters,
}

impl ExternalObserver {
    fn new(config: ExternalObserverConfig) -> Self {
        // 同名重载沿用全局保留计数；计数归属按配置名，不随实例重建清零。
        let counters = counters_for(&config.name);
        Self { config, counters }
    }

    /// 成功投递计数（测试 / 诊断用）。
    #[allow(dead_code)]
    pub fn sent_count(&self) -> u64 {
        self.counters.sent.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// 失败投递计数（仅测试 / 诊断用）。
    #[cfg(test)]
    fn failed_count(&self) -> u64 {
        self.counters.failed.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// 队满丢弃计数（仅测试 / 诊断用）。
    #[cfg(test)]
    fn dropped_count(&self) -> u64 {
        self.counters.dropped.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// 触发过重试的事件计数（仅测试 / 诊断用）。
    #[cfg(test)]
    fn retried_count(&self) -> u64 {
        self.counters.retried.load(std::sync::atomic::Ordering::Relaxed)
    }
}

fn warn_external_observer(name: &str, reason: &str) {
    buddy_switch_core::modules::runtime_log::log(
        buddy_switch_core::modules::runtime_log::Level::Warn,
        "observer",
        &format!("外部 Observer `{name}` 投递失败：{reason}"),
    );
}

/// 拉起子进程；Unix 下放进独立进程组（便于按进程组连子孙一起终止）。
fn spawn_observer_child(config: &ExternalObserverConfig) -> std::io::Result<std::process::Child> {
    let mut command = std::process::Command::new(&config.command);
    command
        .args(&config.args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command.spawn()
}

/// Windows `taskkill /T /F /PID <pid>` 参数（供单测校验构造；`/T` 连子孙进程一起终止）。
#[cfg(windows)]
fn kill_tree_args(pid: u32) -> Vec<String> {
    vec!["/T".to_string(), "/F".to_string(), "/PID".to_string(), pid.to_string()]
}

#[cfg(windows)]
fn kill_tree_taskkill(pid: u32) -> std::io::Result<()> {
    let mut child = std::process::Command::new("taskkill")
        .args(kill_tree_args(pid))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    let _ = child.wait();
    Ok(())
}

/// 终止整个子进程树：Unix 按独立进程组 `killpg(SIGKILL)`；Windows 用 `taskkill /T /F`；
/// 上述失败时兜底 `child.kill()`。
fn kill_process_tree(child: &mut std::process::Child) {
    let pid = child.id();
    #[cfg(unix)]
    {
        // 子进程已被独立进程组接管（`process_group(0)`），按组 killpg 连子孙进程一起结束；
        // killpg 失败时兜底直接 kill 直接子进程，再 wait 回收。
        let killed = unsafe { libc::killpg(pid as i32, libc::SIGKILL) };
        if killed != 0 {
            let _ = child.kill();
        }
        let _ = child.wait();
    }
    #[cfg(windows)]
    {
        let _ = kill_tree_taskkill(pid);
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// 同步执行一次子进程投递（由共享池 worker 调用）；超时整树终止，返回 `Err` 表示已降级。
fn dispatch_external_observation(
    config: &ExternalObserverConfig,
    observation: &RequestObservation,
) -> Result<(), String> {
    let line = serde_json::to_string(observation).map_err(|error| error.to_string())?;
    let mut child = spawn_observer_child(config)
        .map_err(|error| format!("启动子进程失败：{error}"))?;

    let write_result = (|| {
        use std::io::Write;
        let mut stdin = child.stdin.take().ok_or("stdin 不可用")?;
        stdin.write_all(line.as_bytes()).map_err(|error| error.to_string())?;
        stdin.write_all(b"\n").map_err(|error| error.to_string())?;
        stdin.flush().map_err(|error| error.to_string())?;
        Ok::<(), String>(())
    })();
    // 关闭 stdin：子进程读到 EOF 后可退出；不等待其消费完 stdout。
    drop(child.stdin.take());
    if let Err(reason) = write_result {
        kill_process_tree(&mut child);
        return Err(reason);
    }

    let timeout = std::time::Duration::from_millis(
        config.timeout_ms.max(EXTERNAL_OBSERVER_MIN_TIMEOUT_MS),
    );
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    kill_process_tree(&mut child);
                    return Err("子进程超时，已终止".to_string());
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(error) => {
                kill_process_tree(&mut child);
                return Err(format!("等待子进程失败：{error}"));
            }
        }
    }
    Ok(())
}

impl Observer for ExternalObserver {
    fn name(&self) -> &str {
        &self.config.name
    }

    fn on_observation(&self, observation: &RequestObservation) {
        let job = ObserverJob {
            config: self.config.clone(),
            observation: observation.clone(),
            attempt: 1,
            counters: self.counters.clone(),
        };
        match observer_pool().tx.try_send(job) {
            Ok(()) => {}
            Err(std::sync::mpsc::TrySendError::Full(_)) => {
                // 背压策略：有界队列满时丢弃最新事件并计数，绝不在请求链路里阻塞等待。
                self.counters.dropped.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                self.counters.failed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                warn_external_observer(&self.config.name, "投递线程池已停止");
            }
        }
    }
}

/// 注册表条目：(Observer, 是否外部加载)。内置与进程内 Observer 标 `false`，
/// 重载时只替换标 `true` 的外部条目；内置 `latency-ledger` 不可被配置移除。
type RegistryEntry = (std::sync::Arc<dyn Observer>, bool);
type ObserverRegistry = std::sync::RwLock<Vec<RegistryEntry>>;
static OBSERVERS: std::sync::OnceLock<ObserverRegistry> = std::sync::OnceLock::new();

fn observer_registry() -> &'static ObserverRegistry {
    OBSERVERS.get_or_init(|| {
        let mut registry: Vec<RegistryEntry> = vec![(std::sync::Arc::new(LatencyLedgerObserver), false)];
        // 首次初始化自动加载外部 Observer；配置缺失 / 坏 JSON 静默降级为空。
        let external = load_external_observers_from(&observer_config_path());
        for observer in external {
            registry.push((observer, true));
        }
        std::sync::RwLock::new(registry)
    })
}

/// 外部 Observer 配置文件路径：`store_dir/observers.json`。
pub fn observer_config_path() -> std::path::PathBuf {
    buddy_switch_core::modules::config::store_dir().join("observers.json")
}

/// FNV-1a 64 位指纹（轻量、无需外部依赖；只用于变更检测，不做加密用途）。
fn fnv1a_64(bytes: &[u8]) -> u64 {
    const FNV_OFFSET: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;
    let mut hash = FNV_OFFSET;
    for &byte in bytes {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// 读取配置文件指纹：`(存在性, 内容 hash)`；缺失文件记 `(false, 0)`；坏 JSON 仍按原始字节指纹。
fn config_fingerprint(path: &std::path::Path) -> (bool, u64) {
    match std::fs::read(path) {
        Ok(bytes) => (true, fnv1a_64(&bytes)),
        Err(_) => (false, 0),
    }
}

/// 记录当前文件指纹 / 存在性 / 检查时间（reload 与保存后调用，避免下次轮询误判为变更）。
fn record_config_fingerprint(path: &std::path::Path) {
    let (exists, fingerprint) = config_fingerprint(path);
    let mut watch = CONFIG_WATCH.write().unwrap_or_else(|error| error.into_inner());
    watch.fingerprint = Some(fingerprint);
    watch.exists = exists;
    watch.last_check = std::time::Instant::now();
}

/// 检查外部配置是否相对上次观测发生变化；变化则 reload 注册表 / 池并记录新指纹，返回 `true`。
/// 坏 JSON / 缺失文件静默降级，不 panic；指纹仍按原始字节记录，避免每次轮询重复 reload。
pub fn poll_external_observer_config_change_from(path: &std::path::Path) -> bool {
    let (exists, fingerprint) = config_fingerprint(path);
    let changed = {
        let watch = CONFIG_WATCH.read().unwrap_or_else(|error| error.into_inner());
        match watch.fingerprint {
            Some(prev) => prev != fingerprint || watch.exists != exists,
            None => true,
        }
    };
    if !changed {
        // 未变化也刷新节流时间戳，避免空闲期持续空转。
        let mut watch = CONFIG_WATCH.write().unwrap_or_else(|error| error.into_inner());
        watch.last_check = std::time::Instant::now();
        return false;
    }
    reload_external_observers_from(path);
    record_config_fingerprint(path);
    true
}

/// 主链路节流检查：距上次指纹检查不足间隔则跳过；否则强制 poll 一次（不阻塞、不等待子进程）。
fn maybe_poll_external_observer_config() {
    let should_check = {
        let watch = CONFIG_WATCH.read().unwrap_or_else(|error| error.into_inner());
        watch.last_check.elapsed() >= std::time::Duration::from_millis(CONFIG_POLL_INTERVAL_MS)
    };
    if should_check {
        poll_external_observer_config_change_from(&observer_config_path());
    }
}

/// 汇总当前外部 Observer 运行期计数快照；注册表中已移除的历史名称不进明细。
pub fn external_observer_stats() -> ObserverStatsSnapshot {
    let registry = observer_registry()
        .read()
        .unwrap_or_else(|error| error.into_inner());
    let names: Vec<String> = registry
        .iter()
        .filter(|(_, is_external)| *is_external)
        .map(|(item, _)| item.name().to_string())
        .collect();
    let counters = PER_NAME_COUNTERS.read().unwrap_or_else(|error| error.into_inner());
    let mut totals = ObserverCounterTotals::default();
    let mut observers = Vec::with_capacity(names.len());
    for name in names {
        let counters = counters.get(&name).cloned().unwrap_or_default();
        let entry = ObserverCounterEntry {
            name,
            sent: counters.sent.load(std::sync::atomic::Ordering::Relaxed),
            failed: counters.failed.load(std::sync::atomic::Ordering::Relaxed),
            dropped: counters.dropped.load(std::sync::atomic::Ordering::Relaxed),
            retried: counters.retried.load(std::sync::atomic::Ordering::Relaxed),
        };
        totals.sent += entry.sent;
        totals.failed += entry.failed;
        totals.dropped += entry.dropped;
        totals.retried += entry.retried;
        observers.push(entry);
    }
    ObserverStatsSnapshot { totals, observers }
}

/// 解析配置文本（兼容旧版裸数组；坏 JSON / 空文件返回空）。
///
/// 被跳过：`enabled: false`、空 `name`、空 `command`。
pub fn parse_observer_configs(text: &str) -> Vec<ExternalObserverConfig> {
    parse_observer_store(text)
        .unwrap_or_default()
        .observers
        .into_iter()
        .filter(|config| {
            config.enabled
                && !config.name.trim().is_empty()
                && !config.command.trim().is_empty()
        })
        .collect()
}

/// 从给定路径加载外部 Observer（文件缺失 / 坏 JSON 静默降级为空）。
pub fn load_external_observers_from(path: &std::path::Path) -> Vec<std::sync::Arc<dyn Observer>> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    parse_observer_configs(&text)
        .into_iter()
        .map(|config| std::sync::Arc::new(ExternalObserver::new(config)) as std::sync::Arc<dyn Observer>)
        .collect()
}

/// 读取文件原始 Observer 条目 + 原始池配置（含 disabled，供管理面回填）；缺文件返回空 + 默认池。
pub fn load_external_observer_store_from(
    path: &std::path::Path,
) -> Result<(Vec<ExternalObserverConfig>, ExternalObserverPoolConfig), String> {
    match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok((Vec::new(), ExternalObserverPoolConfig::default())),
        Ok(text) => {
            let store = parse_observer_store(&text)?;
            Ok((store.observers, store.pool))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok((Vec::new(), ExternalObserverPoolConfig::default()))
        }
        Err(error) => Err(format!("读取 observers.json 失败：{error}")),
    }
}

/// 读取 `observers.json` 的全部条目（含 disabled，供管理面编辑）；缺文件返回空数组，
/// 文件损坏返回可读错误。
pub fn load_external_observer_configs_from(
    path: &std::path::Path,
) -> Result<Vec<ExternalObserverConfig>, String> {
    Ok(load_external_observer_store_from(path)?.0)
}

/// 管理面读取当前外部 Observer 配置（含 disabled）。
pub fn list_external_observer_configs() -> Result<Vec<ExternalObserverConfig>, String> {
    load_external_observer_configs_from(&observer_config_path())
}

/// 管理面读取：Observer 配置 + 生效后的池参数（缺省字段已回填默认值）+ 运行期计数统计。
/// GET 前强制检查一次外部改写（不节流），命中变更则自动 reload 重建池 / 注册表。
pub fn list_external_observer_store(
) -> Result<(Vec<ExternalObserverConfig>, ResolvedPoolConfig, ObserverStatsSnapshot), String> {
    poll_external_observer_config_change_from(&observer_config_path());
    let (configs, raw_pool) = load_external_observer_store_from(&observer_config_path())?;
    let resolved = normalize_external_observer_pool(&raw_pool)?;
    let stats = external_observer_stats();
    Ok((configs, resolved, stats))
}

/// 校验外部 Observer 配置：名称 / 命令非空、名称唯一且不得占用内置 `latency-ledger`、
/// 超时不得小于下限。返回规范化后的副本（名称 / 命令 trim）。
pub fn normalize_external_observer_configs(
    configs: &[ExternalObserverConfig],
) -> Result<Vec<ExternalObserverConfig>, String> {
    let mut names = std::collections::HashSet::new();
    let mut normalized = Vec::with_capacity(configs.len());
    for (index, config) in configs.iter().enumerate() {
        let name = config.name.trim().to_string();
        if name.is_empty() {
            return Err(format!("第 {} 个 Observer 的 name 不能为空", index + 1));
        }
        if name == "latency-ledger" {
            return Err("Observer 名称 `latency-ledger` 为内置保留名称".to_string());
        }
        if !names.insert(name.clone()) {
            return Err(format!("Observer 名称重复：{name}"));
        }
        let command = config.command.trim().to_string();
        if command.is_empty() {
            return Err(format!("Observer `{name}` 的 command 不能为空"));
        }
        if config.timeout_ms < EXTERNAL_OBSERVER_MIN_TIMEOUT_MS {
            return Err(format!(
                "Observer `{name}` 的 timeoutMs 不能小于 {EXTERNAL_OBSERVER_MIN_TIMEOUT_MS}"
            ));
        }
        normalized.push(ExternalObserverConfig {
            name,
            command,
            args: config.args.clone(),
            timeout_ms: config.timeout_ms,
            enabled: config.enabled,
        });
    }
    Ok(normalized)
}

/// 规范化 Observer 条目与池参数并写入配置（不 reload；供保存与单测复用）。
/// 返回规范化后的 Observer 条目与生效池参数。
fn write_external_observer_store_to(
    path: &std::path::Path,
    configs: &[ExternalObserverConfig],
    raw_pool: &ExternalObserverPoolConfig,
) -> Result<(Vec<ExternalObserverConfig>, ResolvedPoolConfig), String> {
    let normalized = normalize_external_observer_configs(configs)?;
    let resolved = normalize_external_observer_pool(raw_pool)?;
    let store = ExternalObserverStore {
        observers: normalized.clone(),
        pool: resolved.to_raw(),
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("创建 Observer 配置目录失败：{error}"))?;
    }
    let text = serde_json::to_string_pretty(&store)
        .map_err(|error| format!("序列化 observers.json 失败：{error}"))?;
    std::fs::write(path, text).map_err(|error| format!("写入 observers.json 失败：{error}"))?;
    Ok((normalized, resolved))
}

/// 写入给定路径的 Observer 配置 + 池参数并重载（失败返回可读错误，不 panic）。
/// 返回规范化条目、生效池参数、运行期计数快照与重载后外部 Observer 数量。
pub fn save_external_observer_store_to(
    path: &std::path::Path,
    configs: &[ExternalObserverConfig],
    raw_pool: &ExternalObserverPoolConfig,
) -> Result<(Vec<ExternalObserverConfig>, ResolvedPoolConfig, ObserverStatsSnapshot, usize), String> {
    let (normalized, resolved) = write_external_observer_store_to(path, configs, raw_pool)?;
    let active = reload_external_observers_from(path);
    // 保存即显式改写：刷新指纹，避免下次 GET / poll 误判为外部变更。
    record_config_fingerprint(path);
    let stats = external_observer_stats();
    Ok((normalized, resolved, stats, active))
}

/// 写入给定路径的外部 Observer 配置（沿用默认池参数）并重载；返回重载后的外部 Observer 数量。
pub fn save_external_observer_configs_to(
    path: &std::path::Path,
    configs: &[ExternalObserverConfig],
) -> Result<usize, String> {
    let (_, _, _, active) =
        save_external_observer_store_to(path, configs, &ExternalObserverPoolConfig::default())?;
    Ok(active)
}

/// 管理面保存外部 Observer 配置（`store_dir/observers.json`）并立即 reload；
/// 返回重载后的外部 Observer 数量（enabled 且合法）。
pub fn save_external_observer_configs(
    configs: &[ExternalObserverConfig],
) -> Result<usize, String> {
    save_external_observer_configs_to(&observer_config_path(), configs)
}

/// 管理面保存 Observer 配置 + 池参数并 reload；返回规范化条目、生效池参数与外部 Observer 数量。
pub fn save_external_observer_store(
    configs: &[ExternalObserverConfig],
    raw_pool: &ExternalObserverPoolConfig,
) -> Result<(Vec<ExternalObserverConfig>, ResolvedPoolConfig, ObserverStatsSnapshot, usize), String> {
    save_external_observer_store_to(&observer_config_path(), configs, raw_pool)
}

/// 重载外部 Observer：幂等替换同名外部条目；内置 `latency-ledger` 与进程内
/// 注册的非外部 Observer 一律保留。返回当前外部 Observer 数量。
pub fn reload_external_observers() -> usize {
    reload_external_observers_from(&observer_config_path())
}

fn reload_external_observers_from(path: &std::path::Path) -> usize {
    // 先应用池参数（文件缺失 / 坏 JSON 时回落默认），再重建注册表。
    let raw_pool = load_external_observer_store_from(path)
        .map(|(_, pool)| pool)
        .unwrap_or_default();
    if let Ok(resolved) = normalize_external_observer_pool(&raw_pool) {
        apply_pool_config(&resolved);
    }
    let external = load_external_observers_from(path);
    let external_names: Vec<String> = external
        .iter()
        .map(|observer| observer.name().to_string())
        .collect();
    let mut guard = observer_registry()
        .write()
        .unwrap_or_else(|error| error.into_inner());
    // 保留内置 / 非外部；移除旧的外部条目（含即将被同名替换的）。
    guard.retain(|(_, is_external)| !is_external);
    for observer in external {
        let name = observer.name().to_string();
        guard.retain(|(item, _)| item.name() != name);
        guard.push((observer, true));
    }
    external_names.len()
}

/// 注册一个 Observer（同名替换）；返回是否为新增。
pub fn register_observer(observer: std::sync::Arc<dyn Observer>) -> bool {
    let mut guard = observer_registry().write().unwrap_or_else(|error| error.into_inner());
    let added = !guard.iter().any(|(item, _)| item.name() == observer.name());
    guard.retain(|(item, _)| item.name() != observer.name());
    guard.push((observer, false));
    added
}

/// 按名称移除 Observer（内置 `latency-ledger` 也允许测试移除后恢复）。
pub fn unregister_observer(name: &str) -> bool {
    let mut guard = observer_registry().write().unwrap_or_else(|error| error.into_inner());
    let before = guard.len();
    guard.retain(|(item, _)| item.name() != name);
    guard.len() != before
}

/// 当前已注册 Observer 名称列表。
pub fn observer_names() -> Vec<String> {
    observer_registry()
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .iter()
        .map(|(item, _)| item.name().to_string())
        .collect()
}

/// 广播一条观测事件给全部 Observer；返回触发的插件数。
pub fn emit_observation(observation: &RequestObservation) -> usize {
    // 主链路节流检查外部改写；命中变更即时 reload 重建池 / 注册表（不等待子进程投递）。
    maybe_poll_external_observer_config();
    let observers: Vec<std::sync::Arc<dyn Observer>> = observer_registry()
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .iter()
        .map(|(item, _)| item.clone())
        .collect();
    for observer in &observers {
        observer.on_observation(observation);
    }
    observers.len()
}

/// 请求日志入口：从日志条目构建事件并广播给全部 Observer。
pub fn emit_from_log_entry(entry: &Value) -> usize {
    emit_observation(&RequestObservation::from_log_entry(entry))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// 外部 Observer 共享全局注册表 / 线程池 / 池参数；相关单测用此锁串行，避免并行互相清空
    /// 外部条目或改小队列导致随机失败。
    static OBSERVER_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn observer_test_guard() -> std::sync::MutexGuard<'static, ()> {
        OBSERVER_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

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
    fn latency_breakdown_reports_segments_and_throughput() {
        let samples = vec![
            RequestObservation { ts: 1, stream: true, ttft_ms: 100, total_ms: 1100, stream_ms: 1000, completion_tokens: 200, ..Default::default() },
            RequestObservation { ts: 2, stream: true, ttft_ms: 300, total_ms: 2300, stream_ms: 2000, completion_tokens: 400, ..Default::default() },
        ];
        let breakdown = latency_breakdown_from_observations(&samples);
        assert_eq!(breakdown.sample_count, 2);
        // percentile 采用最近秩（round）：两样本 P50 / P95 均取较大值 300。
        assert_eq!(breakdown.ttft_p50_ms, Some(300));
        assert_eq!(breakdown.ttft_p95_ms, Some(300));
        assert!((breakdown.ttft_avg_ms.unwrap() - 200.0).abs() < 1e-9);
        assert!((breakdown.stream_avg_ms.unwrap() - 1500.0).abs() < 1e-9);
        assert_eq!(breakdown.stream_p95_ms, Some(2000));
        // 600 tokens / 3s = 200 tok/s。
        assert!((breakdown.output_tokens_per_sec.unwrap() - 200.0).abs() < 1e-9);
        assert_eq!(latency_breakdown_from_observations(&[]), LatencyBreakdown::default());
    }

    #[test]
    fn aggregate_reports_stream_segment_and_p99() {
        let entries = vec![entry(200, 10, 110, 0, None), entry(200, 20, 220, 0, None)];
        let metrics = aggregate(&entries);
        assert_eq!(metrics.stream_p95_ms, Some(200));
        assert_eq!(metrics.ttft_p99_ms, Some(20));
        assert!((metrics.stream_avg_ms.unwrap() - 150.0).abs() < 1e-9);
    }

    #[test]
    fn observer_plugin_receives_emitted_observation() {
        let _serial = observer_test_guard();
        struct Recorder(std::sync::Mutex<Vec<RequestObservation>>);
        impl Observer for Recorder {
            fn name(&self) -> &str { "test-recorder" }
            fn on_observation(&self, observation: &RequestObservation) {
                self.0.lock().unwrap().push(observation.clone());
            }
        }
        let recorder = std::sync::Arc::new(Recorder(std::sync::Mutex::new(Vec::new())));
        assert!(register_observer(recorder.clone()));
        assert!(observer_names().iter().any(|name| name == "test-recorder"));
        let entry = json!({
            "ts": 99, "status": 200, "account": "acc", "model": "m", "stream": true,
            "latencyMs": 50, "totalMs": 250, "promptTokens": 10, "completionTokens": 20,
            "attempts": [], "namespace": "prov-a", "sourceKind": "provider"
        });
        let emitted = emit_from_log_entry(&entry);
        assert!(emitted >= 1);
        let received = recorder.0.lock().unwrap();
        assert_eq!(received.len(), 1);
        assert_eq!(received[0].ttft_ms, 50);
        assert_eq!(received[0].stream_ms, 200);
        assert_eq!(received[0].namespace.as_deref(), Some("prov-a"));
        assert!(unregister_observer("test-recorder"));
    }

    #[test]
    fn single_sample_percentiles_equal_value() {
        let metrics = aggregate(&[entry(200, 77, 500, 0, Some(10))]);
        assert_eq!(metrics.ttft_p50_ms, Some(77));
        assert_eq!(metrics.ttft_p95_ms, Some(77));
        assert_eq!(metrics.total_p95_ms, Some(500));
    }

    /// 临时隔离 home 目录：复用 `crate::test_env::HomeEnvGuard`（进程级 ENV 锁 + 唯一目录），
    /// drop 时还原 `BUDDY_SWITCH_HOME` 并清理临时目录。
    struct TempHome {
        _guard: crate::test_env::HomeEnvGuard,
    }

    impl TempHome {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "bs-obs-home-{}-{}",
                std::process::id(),
                uuid::Uuid::new_v4().simple()
            ));
            Self {
                _guard: crate::test_env::HomeEnvGuard::set(dir),
            }
        }
    }

    #[test]
    fn observation_byte_fields_round_trip_and_default_to_zero() {
        let observation = RequestObservation {
            ts: 1,
            trace_id: Some("t-1".to_string()),
            request_bytes: 1024,
            response_bytes: 2048,
            sse_events: 7,
            stream_chunks: 3,
            ..Default::default()
        };
        let line = serde_json::to_string(&observation).unwrap();
        let back: RequestObservation = serde_json::from_str(&line).unwrap();
        assert_eq!(back, observation);
        assert_eq!(back.request_bytes, 1024);
        assert_eq!(back.response_bytes, 2048);
        assert_eq!(back.sse_events, 7);
        assert_eq!(back.stream_chunks, 3);

        // 老条目缺字节字段 ⇒ 按 0 兼容。
        let legacy = json!({
            "ts": 2, "status": 200, "account": "acc", "model": "m",
            "latencyMs": 10, "totalMs": 40,
        });
        let parsed = RequestObservation::from_log_entry(&legacy);
        assert_eq!(parsed.request_bytes, 0);
        assert_eq!(parsed.response_bytes, 0);
        assert_eq!(parsed.sse_events, 0);
        assert_eq!(parsed.stream_chunks, 0);

        // 新条目 camelCase 字段原样读出。
        let rich = json!({
            "ts": 3, "status": 200, "account": "acc", "model": "m",
            "latencyMs": 10, "totalMs": 40,
            "requestBytes": 512, "responseBytes": 768,
            "sseEvents": 2, "streamChunks": 9,
        });
        let parsed = RequestObservation::from_log_entry(&rich);
        assert_eq!(parsed.request_bytes, 512);
        assert_eq!(parsed.response_bytes, 768);
        assert_eq!(parsed.sse_events, 2);
        assert_eq!(parsed.stream_chunks, 9);
    }

    #[test]
    fn byte_ledger_appends_and_loads_round_trip() {
        let _home = TempHome::new();
        let sample = RequestObservation {
            ts: 10,
            trace_id: Some("ledger-trace".to_string()),
            request_bytes: 120,
            response_bytes: 240,
            sse_events: 4,
            stream_chunks: 2,
            ..Default::default()
        };
        append_byte_ledger(&sample);
        append_byte_ledger(&sample);

        let loaded = load_byte_ledger(10);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].trace_id.as_deref(), Some("ledger-trace"));
        assert_eq!(loaded[0].request_bytes, 120);
        assert_eq!(loaded[0].response_bytes, 240);
        assert_eq!(loaded[0].sse_events, 4);
        assert_eq!(loaded[0].stream_chunks, 2);

        // 坏行跳过；缺失文件返回空。
        let path = byte_ledger_path();
        std::fs::write(&path, "{ broken\n").unwrap();
        assert!(load_byte_ledger(10).is_empty());
        std::fs::remove_file(&path).unwrap();
        assert!(load_byte_ledger(10).is_empty());
    }

    #[test]
    fn latency_breakdown_sums_byte_stats() {
        let samples = vec![
            RequestObservation { ts: 1, request_bytes: 100, response_bytes: 300, sse_events: 2, stream_chunks: 5, ..Default::default() },
            RequestObservation { ts: 2, request_bytes: 300, response_bytes: 500, sse_events: 4, stream_chunks: 7, ..Default::default() },
        ];
        let breakdown = latency_breakdown_from_observations(&samples);
        assert_eq!(breakdown.sample_count, 2);
        assert_eq!(breakdown.total_request_bytes, 400);
        assert_eq!(breakdown.total_response_bytes, 800);
        assert_eq!(breakdown.total_sse_events, 6);
        assert_eq!(breakdown.total_stream_chunks, 12);
        assert!((breakdown.avg_request_bytes.unwrap() - 200.0).abs() < 1e-9);
        assert!((breakdown.avg_response_bytes.unwrap() - 400.0).abs() < 1e-9);
        assert_eq!(latency_breakdown_from_observations(&[]), LatencyBreakdown::default());
    }

    #[test]
    fn observer_config_parse_filters_disabled_and_invalid() {
        let text = json!([
            { "name": "keep", "command": "echo", "enabled": true },
            { "name": "off", "command": "echo", "enabled": false },
            { "name": "", "command": "echo" },
            { "name": "no-cmd", "command": "" },
            { "name": "args", "command": "python", "args": ["obs.py"], "timeoutMs": 200 }
        ])
        .to_string();
        let configs = parse_observer_configs(&text);
        let names: Vec<&str> = configs.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["keep", "args"]);
        let args = configs.iter().find(|c| c.name == "args").unwrap();
        assert_eq!(args.args, vec!["obs.py"]);
        assert_eq!(args.timeout_ms, 200);

        // 坏 JSON / 空文件静默降级为空。
        assert!(parse_observer_configs("{ not json").is_empty());
        assert!(parse_observer_configs("").is_empty());
    }

    /// 可成功退出的本地脚本命令（跨平台；不消费 stdin，仅验证启动 / 写 stdin 不挂起）。
    ///
    /// 每次调用用独立临时目录（进程号 + 递增序号）：同一测试进程内多个用例并行、观察者
    /// 线程池又可能在脚本仍被 `cmd.exe` 读取时重跑 `happy_command()`，共用同一 `obs.cmd`
    /// 会在 Windows 上撞「另一个程序正在使用此文件，进程无法访问」（`std::fs::write` panic）。
    fn happy_command() -> (String, Vec<String>) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "bs-observer-ok-{}-{seq}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        #[cfg(windows)]
        {
            let script = dir.join("obs.cmd");
            std::fs::write(&script, "@exit /b 0\r\n").unwrap();
            ("cmd.exe".to_string(), vec!["/C".to_string(), script.to_string_lossy().to_string()])
        }
        #[cfg(unix)]
        {
            let script = dir.join("obs.sh");
            std::fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755));
            ("/bin/sh".to_string(), vec![script.to_string_lossy().to_string()])
        }
    }

    #[test]
    fn external_observer_degrades_on_missing_command_without_panic() {
        let _serial = observer_test_guard();
        let observer = ExternalObserver::new(ExternalObserverConfig {
            name: "ext-missing".to_string(),
            command: "definitely-not-a-real-binary-xyz-123".to_string(),
            args: Vec::new(),
            timeout_ms: 500,
            enabled: true,
        });
        let sample = RequestObservation { ts: 1, ..Default::default() };
        observer.on_observation(&sample);
        observer.on_observation(&sample);
        // 异步共享池投递失败、有界重试耗尽后累计 failed；主链路调用本身立即返回。
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while observer.failed_count() < 2 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(observer.sent_count(), 0);
        assert_eq!(observer.failed_count(), 2);
        // 两条事件各重试 `MAX_ATTEMPTS - 1` 次。
        assert_eq!(observer.retried_count(), 2 * (EXTERNAL_OBSERVER_MAX_ATTEMPTS - 1) as u64);
    }

    #[test]
    fn external_observer_retries_before_marking_failed() {
        let _serial = observer_test_guard();
        let observer = ExternalObserver::new(ExternalObserverConfig {
            name: "ext-retry".to_string(),
            command: "definitely-not-a-real-binary-xyz-123".to_string(),
            args: Vec::new(),
            timeout_ms: 100,
            enabled: true,
        });
        let sample = RequestObservation { ts: 1, ..Default::default() };
        observer.on_observation(&sample);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while observer.failed_count() < 1 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(observer.sent_count(), 0);
        assert_eq!(observer.failed_count(), 1);
        assert!(
            observer.retried_count() >= EXTERNAL_OBSERVER_MAX_ATTEMPTS as u64 - 1,
            "失败事件应在超限前进入有界重试"
        );
    }

    /// 跨平台慢命令：用来占住 worker，验证共享有界队列背压丢弃且 on_observation 不阻塞。
    fn slow_command() -> (String, Vec<String>) {
        #[cfg(windows)]
        {
            (
                "cmd.exe".to_string(),
                vec!["/C".to_string(), "ping -n 2 127.0.0.1 >nul".to_string()],
            )
        }
        #[cfg(unix)]
        {
            ("/bin/sh".to_string(), vec!["-c".to_string(), "sleep 1".to_string()])
        }
    }

    #[test]
    fn external_observer_shared_pool_drops_when_full_and_never_blocks() {
        let _serial = observer_test_guard();
        let (command, args) = slow_command();
        let observer = ExternalObserver::new(ExternalObserverConfig {
            name: "ext-slow".to_string(),
            command,
            args,
            timeout_ms: 200,
            enabled: true,
        });
        let sample = RequestObservation { ts: 1, ..Default::default() };
        // 超过共享队列容量一批灌进去；worker 被慢命令占住，队满部分应被丢弃而非阻塞。
        let total = EXTERNAL_OBSERVER_QUEUE_CAPACITY + 32;
        let started = std::time::Instant::now();
        for _ in 0..total {
            observer.on_observation(&sample);
        }
        assert!(
            started.elapsed() < std::time::Duration::from_millis(100),
            "on_observation 不得同步等待子进程"
        );
        assert!(observer.dropped_count() >= 1, "有界队列满时应丢弃并计数");
        let counted = observer.sent_count() + observer.failed_count() + observer.dropped_count();
        assert!(counted <= total as u64, "发送 {total} 条不得凭空多计");
    }

    #[cfg(windows)]
    #[test]
    fn kill_tree_taskkill_args_target_child_tree() {
        let args = kill_tree_args(12345);
        assert_eq!(args, vec!["/T", "/F", "/PID", "12345"]);
    }

    #[test]
    fn observer_configs_list_save_and_validate() {
        let dir = std::env::temp_dir().join(format!(
            "bs-observers-config-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("tempdir");
        let path = dir.join("observers.json");
        let configs = vec![ExternalObserverConfig {
            name: " ext-a ".to_string(),
            command: " echo ".to_string(),
            args: vec!["hi".to_string()],
            timeout_ms: 300,
            enabled: false,
        }];
        write_external_observer_store_to(&path, &configs, &Default::default()).unwrap();
        let loaded = load_external_observer_configs_from(&path).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "ext-a", "名称保存前 trim");
        assert_eq!(loaded[0].command, "echo");
        assert_eq!(loaded[0].timeout_ms, 300);
        assert!(!loaded[0].enabled, "disabled 条目仍可在管理面读取");

        let dup = vec![
            ExternalObserverConfig { name: "same".into(), command: "echo".into(), args: vec![], timeout_ms: 100, enabled: true },
            ExternalObserverConfig { name: "same".into(), command: "echo".into(), args: vec![], timeout_ms: 100, enabled: true },
        ];
        assert!(write_external_observer_store_to(&path, &dup, &Default::default()).unwrap_err().contains("重复"));
        let builtin = vec![ExternalObserverConfig { name: "latency-ledger".into(), command: "echo".into(), args: vec![], timeout_ms: 100, enabled: true }];
        assert!(write_external_observer_store_to(&path, &builtin, &Default::default()).unwrap_err().contains("内置"));
        let low_timeout = vec![ExternalObserverConfig { name: "x".into(), command: "echo".into(), args: vec![], timeout_ms: 10, enabled: true }];
        assert!(write_external_observer_store_to(&path, &low_timeout, &Default::default()).unwrap_err().contains("timeoutMs"));
        let empty_cmd = vec![ExternalObserverConfig { name: "x".into(), command: "  ".into(), args: vec![], timeout_ms: 100, enabled: true }];
        assert!(write_external_observer_store_to(&path, &empty_cmd, &Default::default()).unwrap_err().contains("command"));

        std::fs::write(&path, "{ bad").unwrap();
        assert!(load_external_observer_configs_from(&path).is_err());
        assert!(load_external_observer_configs_from(&dir.join("missing.json")).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn temp_observer_dir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bs-observer-pool-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("tempdir");
        dir
    }

    #[test]
    fn observer_store_legacy_bare_array_loads_default_pool() {
        let dir = temp_observer_dir();
        let path = dir.join("observers.json");
        let legacy = json!([
            { "name": "old", "command": "echo", "enabled": true }
        ])
        .to_string();
        std::fs::write(&path, legacy).unwrap();
        let (configs, raw_pool) = load_external_observer_store_from(&path).unwrap();
        assert_eq!(configs.len(), 1);
        let resolved = normalize_external_observer_pool(&raw_pool).unwrap();
        assert_eq!(resolved.queue_capacity, EXTERNAL_OBSERVER_QUEUE_CAPACITY);
        assert_eq!(resolved.max_attempts, EXTERNAL_OBSERVER_MAX_ATTEMPTS);
        assert_eq!(resolved.backoff_base_ms, RETRY_BACKOFF_BASE_MS);
        assert!(
            (POOL_MIN_WORKERS as usize..=POOL_MAX_WORKERS as usize).contains(&resolved.workers)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn observer_store_object_roundtrip_preserves_pool() {
        let dir = temp_observer_dir();
        let path = dir.join("observers.json");
        let configs = vec![ExternalObserverConfig {
            name: "a".into(),
            command: "echo".into(),
            args: vec![],
            timeout_ms: 200,
            enabled: true,
        }];
        let raw_pool = ExternalObserverPoolConfig {
            workers: Some(3),
            queue_capacity: Some(128),
            max_attempts: Some(2),
            backoff_base_ms: Some(40),
        };
        write_external_observer_store_to(&path, &configs, &raw_pool).unwrap();
        let (loaded, loaded_raw) = load_external_observer_store_from(&path).unwrap();
        assert_eq!(loaded.len(), 1);
        let resolved = normalize_external_observer_pool(&loaded_raw).unwrap();
        assert_eq!(resolved.workers, 3);
        assert_eq!(resolved.queue_capacity, 128);
        assert_eq!(resolved.max_attempts, 2);
        assert_eq!(resolved.backoff_base_ms, 40);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn observer_pool_config_rejects_out_of_bounds() {
        let cases = vec![
            (ExternalObserverPoolConfig { workers: Some(0), ..Default::default() }, "workers"),
            (ExternalObserverPoolConfig { workers: Some(17), ..Default::default() }, "workers"),
            (ExternalObserverPoolConfig { queue_capacity: Some(0), ..Default::default() }, "queueCapacity"),
            (ExternalObserverPoolConfig { queue_capacity: Some(4097), ..Default::default() }, "queueCapacity"),
            (ExternalObserverPoolConfig { max_attempts: Some(0), ..Default::default() }, "maxAttempts"),
            (ExternalObserverPoolConfig { max_attempts: Some(11), ..Default::default() }, "maxAttempts"),
            (ExternalObserverPoolConfig { backoff_base_ms: Some(5001), ..Default::default() }, "backoffBaseMs"),
        ];
        for (pool, field) in cases {
            let err = normalize_external_observer_pool(&pool).unwrap_err();
            assert!(err.contains(field), "字段 {field} 错误：{err}");
        }
        // 边界值合法。
        let edge = ExternalObserverPoolConfig {
            workers: Some(1),
            queue_capacity: Some(4096),
            max_attempts: Some(10),
            backoff_base_ms: Some(5000),
        };
        assert!(normalize_external_observer_pool(&edge).is_ok());
    }

    #[test]
    fn apply_pool_config_updates_effective_config_then_restores_default() {
        let _serial = observer_test_guard();
        let cfg = normalize_external_observer_pool(&ExternalObserverPoolConfig {
            workers: Some(2),
            queue_capacity: Some(16),
            max_attempts: Some(1),
            backoff_base_ms: Some(0),
        })
        .unwrap();
        apply_pool_config(&cfg);
        let current = current_pool_config();
        assert_eq!(current.max_attempts, 1);
        assert_eq!(current.backoff_base_ms, 0);
        assert_eq!(current.queue_capacity, 16);
        // 恢复默认，避免污染同进程其他测试。
        apply_pool_config(&ResolvedPoolConfig::default());
    }

    #[test]
    fn external_observer_reloads_and_preserves_builtin_and_internal() {
        let _serial = observer_test_guard();
        let _home = TempHome::new();
        let (cmd, args) = happy_command();

        struct Recorder(std::sync::Mutex<Vec<RequestObservation>>);
        impl Observer for Recorder {
            fn name(&self) -> &str { "internal-recorder" }
            fn on_observation(&self, observation: &RequestObservation) {
                self.0.lock().unwrap().push(observation.clone());
            }
        }
        let recorder = std::sync::Arc::new(Recorder(std::sync::Mutex::new(Vec::new())));
        register_observer(recorder.clone());

        let config_path = observer_config_path();
        if let Some(parent) = config_path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let configs = json!([
            { "name": "ext-ok", "command": cmd, "args": args, "enabled": true },
            { "name": "ext-off", "command": cmd, "enabled": false }
        ])
        .to_string();
        std::fs::write(&config_path, configs).unwrap();

        let external = load_external_observers_from(&config_path);
        assert_eq!(external.len(), 1);
        assert_eq!(external[0].name(), "ext-ok");

        let count = reload_external_observers_from(&config_path);
        assert_eq!(count, 1);
        let names = observer_names();
        assert!(names.iter().any(|n| n == "latency-ledger"), "内置 Observer 不可被配置移除");
        assert!(names.iter().any(|n| n == "internal-recorder"), "进程内 Observer 保留");
        assert!(names.iter().any(|n| n == "ext-ok"));
        assert!(!names.iter().any(|n| n == "ext-off"), "disabled 配置不加载");

        let sample = RequestObservation {
            ts: 42,
            request_bytes: 11,
            response_bytes: 22,
            sse_events: 3,
            stream_chunks: 4,
            ..Default::default()
        };
        let sent = emit_observation(&sample);
        assert!(sent >= 2);
        assert_eq!(recorder.0.lock().unwrap().len(), 1);
        assert!(unregister_observer("internal-recorder"));
    }

    #[test]
    fn poll_config_change_detects_external_rewrite_and_rebuilds_pool() {
        let _serial = observer_test_guard();
        let _home = TempHome::new();
        let dir = temp_observer_dir();
        let path = dir.join("observers.json");
        let (cmd, args) = happy_command();

        let seed = vec![ExternalObserverConfig {
            name: "poll-a".into(),
            command: cmd.clone(),
            args: args.clone(),
            timeout_ms: 300,
            enabled: true,
        }];
        let seed_pool = ExternalObserverPoolConfig {
            workers: Some(1),
            queue_capacity: Some(16),
            max_attempts: Some(3),
            backoff_base_ms: Some(20),
        };
        write_external_observer_store_to(&path, &seed, &seed_pool).unwrap();
        reload_external_observers_from(&path);
        record_config_fingerprint(&path);

        assert!(observer_names().contains(&"poll-a".to_string()));
        assert_eq!(current_pool_config().queue_capacity, 16);
        assert_eq!(current_pool_config().workers, 1);

        // 外部直接改写：换 Observer 名，且 workers / queueCapacity 同时变化。
        let rewritten = vec![ExternalObserverConfig {
            name: "poll-b".into(),
            command: cmd.clone(),
            args: args.clone(),
            timeout_ms: 300,
            enabled: true,
        }];
        let rewritten_pool = ExternalObserverPoolConfig {
            workers: Some(2),
            queue_capacity: Some(64),
            max_attempts: Some(3),
            backoff_base_ms: Some(20),
        };
        write_external_observer_store_to(&path, &rewritten, &rewritten_pool).unwrap();

        assert!(poll_external_observer_config_change_from(&path));
        let names = observer_names();
        assert!(names.contains(&"poll-b".to_string()));
        assert!(!names.contains(&"poll-a".to_string()));
        let pool = current_pool_config();
        assert_eq!(pool.queue_capacity, 64);
        assert_eq!(pool.workers, 2);

        // 无再次改写 → 指纹未变，不触发 reload。
        assert!(!poll_external_observer_config_change_from(&path));

        // 坏 JSON：reload 静默降级不 panic，指纹照常记录。
        std::fs::write(&path, "{ broken").unwrap();
        assert!(poll_external_observer_config_change_from(&path));

        // 文件被删除：存在性由 true→false，指纹检测同样命中。
        std::fs::remove_file(&path).unwrap();
        assert!(poll_external_observer_config_change_from(&path));

        // 清理：移除本测试注册的外部 Observer，恢复默认池参数，避免污染同进程其他用例。
        let _ = unregister_observer("poll-b");
        apply_pool_config(&ResolvedPoolConfig::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn external_observer_stats_snapshot_covers_sent_failed_dropped_retried() {
        let _serial = observer_test_guard();
        let _home = TempHome::new();
        // 使用 TempHome 下的真实 observer_config_path：emit_observation 的节流指纹检查
        // 也检查同一路径，避免测试期间被判定为「外部变更」而清空本测试注册的条目。
        let path = observer_config_path();
        let (happy_cmd, happy_args) = happy_command();
        let (slow_cmd, slow_args) = slow_command();
        let happy = ExternalObserverConfig {
            name: "stats-happy".into(),
            command: happy_cmd,
            args: happy_args,
            timeout_ms: 300,
            enabled: true,
        };
        let missing = ExternalObserverConfig {
            name: "stats-missing".into(),
            command: "definitely-not-a-real-binary-xyz-123".into(),
            args: vec![],
            timeout_ms: 100,
            enabled: true,
        };
        let slow = ExternalObserverConfig {
            name: "stats-slow".into(),
            command: slow_cmd,
            args: slow_args,
            timeout_ms: 200,
            enabled: true,
        };
        let sample = RequestObservation { ts: 1, ..Default::default() };

        // 阶段 1：只启用快速成功的 happy 与必失败的 missing（2 worker / 64 队列），
        // 等待 sent / failed / retried 三类计数落地，不被慢命令占满 worker 干扰。
        let pool_one = ExternalObserverPoolConfig {
            workers: Some(2),
            queue_capacity: Some(64),
            max_attempts: Some(2),
            backoff_base_ms: Some(0),
        };
        write_external_observer_store_to(&path, &[happy.clone(), missing.clone()], &pool_one)
            .unwrap();
        reload_external_observers_from(&path);
        for _ in 0..4 {
            emit_observation(&sample);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let snapshot = external_observer_stats();
            let ready = snapshot
                .observers
                .iter()
                .find(|e| e.name == "stats-happy")
                .map(|e| e.sent >= 1)
                .unwrap_or(false)
                && snapshot
                    .observers
                    .iter()
                    .find(|e| e.name == "stats-missing")
                    .map(|e| e.failed >= 1 && e.retried >= 1)
                    .unwrap_or(false);
            if ready || std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let phase_one = external_observer_stats();
        let entry_of = |snapshot: &ObserverStatsSnapshot, name: &str| {
            snapshot
                .observers
                .iter()
                .find(|e| e.name == name)
                .cloned()
        };
        let happy_stats = entry_of(&phase_one, "stats-happy").expect("stats-happy 应在明细中");
        let missing_stats =
            entry_of(&phase_one, "stats-missing").expect("stats-missing 应在明细中");
        assert!(happy_stats.sent >= 1, "happy 应有成功投递计数");
        assert!(missing_stats.failed >= 1, "missing 应累计失败计数");
        assert!(
            missing_stats.retried >= 1,
            "missing 应累计重试计数（maxAttempts=2 时首次失败触发重试）"
        );

        // 阶段 2：加入慢命令并切到单 worker / 容量 1 队列，灌入 32 条让队满丢弃落地；
        // 同时验证同名重载后阶段 1 的 sent / failed / retried 计数仍保留。
        let pool_two = ExternalObserverPoolConfig {
            workers: Some(1),
            queue_capacity: Some(1),
            max_attempts: Some(1),
            backoff_base_ms: Some(0),
        };
        write_external_observer_store_to(&path, &[happy, missing, slow], &pool_two).unwrap();
        reload_external_observers_from(&path);
        for _ in 0..32 {
            emit_observation(&sample);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let snapshot = loop {
            let snapshot = external_observer_stats();
            let dropped = snapshot
                .observers
                .iter()
                .find(|e| e.name == "stats-slow")
                .map(|e| e.dropped >= 1)
                .unwrap_or(false);
            if dropped || std::time::Instant::now() >= deadline {
                break snapshot;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };

        let happy_stats = entry_of(&snapshot, "stats-happy").expect("stats-happy 应在明细中");
        let missing_stats = entry_of(&snapshot, "stats-missing").expect("stats-missing 应在明细中");
        let slow_stats = entry_of(&snapshot, "stats-slow").expect("stats-slow 应在明细中");
        assert!(happy_stats.sent >= 1, "同名重载后 sent 计数应保留");
        assert!(missing_stats.failed >= 1, "同名重载后 failed 计数应保留");
        assert!(missing_stats.retried >= 1, "同名重载后 retried 计数应保留");
        assert!(slow_stats.dropped >= 1, "单 worker / 容量 1 队列应触发队满丢弃");

        // 合计 = 明细之和；四类计数都至少在合计中出现。
        assert_eq!(snapshot.totals.sent, snapshot.observers.iter().map(|e| e.sent).sum::<u64>());
        assert_eq!(snapshot.totals.failed, snapshot.observers.iter().map(|e| e.failed).sum::<u64>());
        assert_eq!(snapshot.totals.dropped, snapshot.observers.iter().map(|e| e.dropped).sum::<u64>());
        assert_eq!(snapshot.totals.retried, snapshot.observers.iter().map(|e| e.retried).sum::<u64>());
        assert!(
            snapshot.totals.sent >= 1
                && snapshot.totals.failed >= 1
                && snapshot.totals.dropped >= 1
                && snapshot.totals.retried >= 1
        );

        // 清理：移除本测试注册的外部 Observer，恢复默认池参数。
        for name in ["stats-happy", "stats-missing", "stats-slow"] {
            let _ = unregister_observer(name);
        }
        apply_pool_config(&ResolvedPoolConfig::default());
    }

    #[cfg(unix)]
    #[test]
    fn kill_process_tree_terminates_group_descendants() {
        use std::io::BufRead;
        use std::os::unix::process::CommandExt;

        // 直接子进程 `sh -c 'sleep 30 & echo $!; wait'`；stdout 管道只读第一行拿孙进程
        // （sleep）pid —— 不能用 read_to_string：shell 仍在 wait 时管道写端保持打开会阻塞。
        let mut child = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg("sleep 30 & echo $!; wait")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .process_group(0)
            .spawn()
            .expect("spawn shell");
        let stdout = child.stdout.take().expect("stdout");
        let mut reader = std::io::BufReader::new(stdout);
        let mut line = String::new();
        reader.read_line(&mut line).expect("read grandchild pid line");
        let grandchild_pid: u32 = line.trim().parse().expect("grandchild pid");
        let child_pid = child.id();

        kill_process_tree(&mut child);

        let alive = |pid: u32| unsafe { libc::kill(pid as i32, 0) == 0 };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while alive(child_pid) || alive(grandchild_pid) {
            if std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!alive(child_pid), "直接子进程应被进程组终止");
        assert!(!alive(grandchild_pid), "孙进程应随进程组一并终止");
    }
}
