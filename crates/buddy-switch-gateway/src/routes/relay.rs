//! 上游请求中继：选号 → 在途租约 → 出站 → 失败治理 → 换号重试。
//!
//! 这是「把一个请求可靠地送到上游」的唯一实现，OpenAI（`/v1/chat/completions`）
//! 与 Anthropic（`/v1/messages`）两条路由共用它，避免两套轮换逻辑各自演化。
//!
//! 轮换语义（对照参考实现 `handler.go` 的轮转循环）：
//! - 单轮最多尝试 `max_rotate` 次，`tried` 集合保证**同一账号不试第二次**；
//! - 每次失败按事件类型写入池的冷却/熔断状态，下一次选号自然避开；
//! - 账号被禁用（12153 三振）时立即跳出——继续重试没有意义；
//! - 全部失败时返回**最后一个**上游错误（而非第一个），它对用户更有诊断价值。
//!
//! 已知偏差（有意为之，非缺陷）：在途租约在**拿到响应头**后即释放，而非持有到流
//! 结束。流式场景下这会略微放松并发保护，换取实现不需要把池句柄塞进响应流；
//! 非流式场景无差别（响应体在 handler 内被消费完毕）。

use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

use serde_json::Value;
use sha2::{Digest, Sha256};

use buddy_switch_core::modules::account;
use buddy_switch_core::modules::config as core_config;
use buddy_switch_core::modules::region::Region;
use buddy_switch_core::modules::upstream::UpstreamChatResult;

use crate::account_strategy::{AccountSelector, AccountStrategy};
use crate::error::{GatewayError, NoCredentialCause, UpstreamAttempt};
use crate::outbound::{self, DegradeGate, OutboundMeta};
use crate::pool::{
    classify_event, exclusions, InFlightLease, PickMode, Pool, PoolEntryLike, PoolSummary,
    RealmTag, UpstreamEvent,
};
use crate::route_recording::{self, SelectionRecord};
use crate::session_headers::{self, ConversationContext};

/// C5 · 长流心跳间隔（复用 robustness 口径，出口侧按 `relay::keepalive_interval()` 调）。
pub use crate::robustness::keepalive_interval;
/// 会话 id 提取已提到共用层（[`crate::session_headers`]）—— Trae 网关复用同一份实现。
/// 这里 `pub use` 让既有调用点（`chat.rs` / `messages.rs`）与测试的路径保持不变。
pub use crate::session_headers::conversation_id_of;
use crate::state::GatewayState;
use crate::sticky;
use crate::timeutil;

/// 本轮中继的**协议类型** —— 决定「路径 + 头 + body 处理」，**不影响治理层**。
///
/// ⚠️ 这是 P12 T03（本地路由）加入的：**业务请求要复用同一条**换号/熔断逻辑，
/// 而不是另写一份 —— `relay` 是「把请求送到上游」的**唯一实现**（见模块文档）。
#[derive(Debug, Clone)]
pub enum RelayKind {
    /// LLM：路径 `/v2/chat/completions`，头走 `build_chat_headers`，body 走 `chat_body_for`。
    Llm,
    /// **业务请求**（签到 / 积分 / 旅行）：路径由调用方给（**已在白名单内**），
    /// 头走 `build_auth_headers`，**body 原样透传**（不是 LLM 协议，不做改写）。
    ///
    /// ★ **必须带 `method`**：白名单按前缀收，同前缀下 GET-only 与 POST-only 混在一起
    /// （`/activity/growth/streak` 是 GET、`/lottery/draw` 是 POST）。一律 POST 出去会让
    /// GET-only 的路径被上游回 `404 page not found`（真实环境实测）。
    Biz {
        /// 目标路径（已含前导 `/`）。
        path: String,
        /// 出站方法（**透传客户端的原方法**）。
        method: BizMethod,
    },
}

/// 业务转发的**出站方法**（只允许 GET / POST —— 白名单里的端点只有这两种）。
///
/// 用本仓自己的小枚举而不是 `reqwest::Method`：中继层不该暴露整个 HTTP 方法空间，
/// 且新增方法必须**显式**在这里出现（编译期强制复核白名单是否也支持它）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BizMethod {
    /// 只读查询（`/activity/growth/streak`、`/heatmap`）。
    Get,
    /// 写操作（签到 / 领奖 / 抽奖）。
    Post,
}

impl BizMethod {
    /// 转成出站用的 `reqwest::Method`。
    pub fn as_reqwest(self) -> reqwest::Method {
        match self {
            BizMethod::Get => reqwest::Method::GET,
            BizMethod::Post => reqwest::Method::POST,
        }
    }
}

/// 本轮中继的输入。
///
/// `Clone` 是**降级循环**要的：每一跳都要一份把 `model` / `prepared_body` 换掉的副本，
/// 其余字段（Key 策略、会话、region）逐跳相同。逐字段手抄会在加字段时静默漏掉一个
/// —— 那类漏法只在特定请求上才现形，最难查。
#[derive(Clone)]
pub struct RelayRequest {
    /// 归属域（由 API Key 决定，不接受客户端声明）。
    pub region: Region,
    /// ★ **协议类型**（P12 T03 新增）。
    pub kind: RelayKind,
    /// 入口是不是 **OpenAI 形态**（`/v1/chat/completions`）。
    ///
    /// ## 为什么跨作用域降级要看它
    /// 目标产品线的入口**只吃 OpenAI body、只吐 OpenAI SSE**。而 `/v1/messages`
    /// （Anthropic）与 `/v1/responses` 的客户端拿到 OpenAI SSE 会**解析失败** ——
    /// 那比不降级更糟（用户看到一串乱码事件）。
    ///
    /// `prepared_body` 在三种入口下都是 OpenAI 形态（Anthropic / Responses 在进中继前
    /// 已转换），所以**发出去**没问题；问题在**回来的响应格式**。
    /// ⇒ 非 OpenAI 入口只允许同作用域降级。
    pub openai_shape: bool,
    /// 客户端声明的模型名（原样，仅用于冷却与账本）。
    pub model: String,
    /// 已由 [`outbound::prepare_outbound_body`] 处理过的请求体。
    pub prepared_body: String,
    /// 本轮出站改写是否动过黑名单指纹（决定「渠道校验文案」下的降级判定）。
    ///
    /// 由 [`prepare_body`] 从 [`outbound::PreparedOutbound::sanitized`] 透传，
    /// 失败时随 [`RelayFailure`] 回到路由层 —— 见 [`should_degrade_retry`]。
    pub sanitized: bool,
    /// 会话轮主键（轮内复用）。
    pub conversation_request_id: String,
    /// 客户端会话 id。
    pub conversation_id: Option<String>,
    /// 调用方 trace id。
    pub trace_id: Option<String>,
    /// ★ 这把 API Key 的策略（issue #76；`None` = 无 Key 的调用，如本地直连）。
    ///
    /// 带它进来只为两件事：**配额判定**（超限 ⇒ 429，不进换号循环）与
    /// **账号白名单**（选号候选过滤）。身份字段（hash / prefix）一概不带 ——
    /// 中继层不需要知道 Key 长什么样。
    pub key_policy: Option<crate::apikey::KeyPolicy>,
    /// 用量账本的键（= Key id）。与 `key_policy` **同生同空**：
    /// 没带 Key 的调用（本地直连）两个都是 `None` ⇒ 不记账、不判配额。
    pub key_id: Option<String>,
    /// 接入客户端绑定（统一网关 Key 的 `client`）；随决策台账落盘供归因。
    pub client: Option<String>,
}

impl RelayRequest {
    /// 账本键：无 Key 的调用给一个**稳定的空键**（`""`）而不是 `Option` ——
    /// 调用点（`record_request`）不想为「没有 Key」再分一支。
    fn key_id_for_policy(&self) -> &str {
        self.key_id.as_deref().unwrap_or("")
    }
}

/// 中继结果。
pub enum RelayOutcome {
    /// 上游 2xx，交回原始响应（由调用方决定透传/聚合）。
    Ok {
        /// 上游响应（首块可能已被 [`peek_first_frame`] 取走 —— 见 `prefix`）。
        response: reqwest::Response,
        /// 已被 peek 取走、**必须补回**的首块字节（`None` = 没取过）。
        ///
        /// 为什么是这个形状：`reqwest::Response` **没有**「放回去」的构造入口，
        /// 所以「看一眼首帧」必然要把它单独交出来。调用方按「prefix + 剩余流」的顺序
        /// 拼接后，客户端收到的字节与顺序**完全不变**。
        prefix: Option<axum::body::Bytes>,
        /// 命中账号的展示名。
        account: String,
        /// 命中账号的 uid（用于后续记账本）。
        uid: String,
        /// 本次响应是否**由降级产生**（`None` = 用的就是主模型）。
        ///
        /// 客户端看到的 `model` 字段会变成目标模型 —— 不给这个摘要，用户只会以为网关串号了。
        fallback: Option<FallbackInfo>,
        /// 本轮**换号链**（空 = 一次就成功）。
        ///
        /// 由 `relay_once` 带出来供入口写请求日志：成功请求的换号过程此前**完全不可见**
        /// （错误信封只在失败时有 `attempts`）。见 `logging::RequestMeta::attempts`。
        attempts: Vec<UpstreamAttempt>,
        /// 选号**原因**（`None` = 未开启诊断，见 `BUDDY_SWITCH_DIAG_SESSION_ROUTING`）。
        selection_reason: Option<String>,
    },
    /// **已完全成型**的响应，调用方直接返回、不再加工。
    ///
    /// 跨作用域降级用它：目标产品线的入口函数返回的是 `axum::Response`
    /// （它自己已经把 SSE / JSON / 错误体都封装好了），与 `Ok { response: reqwest::Response }`
    /// 是两种不同的类型，不能互转。硬要转就得把整条流读进内存 —— 那会毁掉流式。
    Ready {
        response: axum::response::Response,
        /// 实际服务这次请求的**目标模型**（`trae-cn:claude-4` 这种带作用域的形式）。
        ///
        /// 必须带出来：入口要用它写请求日志。不带的话日志只能记原模型，
        /// 用户会以为「降级了但日志还显示原模型」。
        model: String,
    },
}

/// 一次降级的可读摘要：从谁、降到谁、为什么、跳过了哪些。
///
/// 路由层据此注入三个响应头（见 `crate::routes::fallback_headers`）。
#[derive(Debug, Clone)]
pub struct FallbackInfo {
    /// 客户端原本请求的模型。
    pub from: String,
    /// 实际使用的模型。
    pub to: String,
    /// 触发原因（稳定标识见 `Trigger::as_str`）。
    pub reason: crate::model_fallback::Trigger,
    /// 被跳过的跳：`(model, 原因)`。原因 ∈ `disabled` / `gated`。
    pub skipped: Vec<(String, &'static str)>,
}

/// 中继失败。
/// 单跳允许的最大尝试次数（`max_rotate` 的合法上限）。
///
/// 上限定 6：单次上游失败多为 1–2s，6 次 ≈ 12s，仍在客户端 30–60s 超时内。
/// 再往上调只会把「池里号很多」变成「一个请求跑一分钟」。
pub const MAX_ATTEMPTS_PER_HOP: usize = 6;

pub struct RelayFailure {
    /// 对外错误。
    pub error: GatewayError,
    /// 最后一次尝试的账号展示名（诊断用）。
    pub account: String,
    /// 最后一次尝试的账号 uid（写日志用；选不出账号时为空）。
    pub uid: String,
    /// 上游返回体片段（可能为空）。
    pub upstream_message: String,
    /// 本轮出站改写是否动过黑名单指纹（成因判定用，见 [`should_degrade_retry`]）。
    pub sanitized: bool,
    /// 归因到**模型**的上游事件（降级判据用）。
    ///
    /// 只有真正打到上游并拿到结论的出口才带它；配额 / 闸门 / 选不出号这类
    /// 「一次请求都没发」的出口是 `None` —— 那几类本来也不该降级。
    pub event: Option<UpstreamEvent>,
    /// 降级尝试的轨迹（仅在「配了链且真的走过降级」时出现）。
    pub fallback: Option<FallbackSummary>,
}

/// 一次降级尝试的完整轨迹（失败时用，写进错误消息与请求日志）。
///
/// ## 为什么不塞进 `GatewayError`
///
/// `GatewayError` 的每个变体都被 `error.rs` 的契约测试钉着（状态码、`type_name`、
/// 对外 JSON 形状）。为一个可选诊断字段改那个契约，收益远小于风险。
/// ⇒ v1 把轨迹**并进错误消息文本**（用户能读、日志能查），结构化字段留到有客户端
/// 真的需要编程判断时再开。
#[derive(Debug, Clone)]
pub struct FallbackSummary {
    /// 客户端原本请求的模型。
    pub origin: String,
    /// 真正尝试过的备选（按顺序）。
    pub tried: Vec<String>,
    /// 被跳过的跳。
    pub skipped: Vec<(String, &'static str)>,
    /// 最后一跳的触发原因。
    pub trigger: Option<crate::model_fallback::Trigger>,
}

/// 等**首帧**再决定：先取一块字节，若它本身就是错误信封就判成失败（可换号）。
///
/// ## 为什么必须在这里做
///
/// 这是整个链路里**唯一**还能换号的位置：再往后（路由把 `Response` 交给 axum）
/// 状态码与响应头就已经发出去了，错误只能「记冷却」，客户端必然拿到 200。
///
/// ## 为什么可以安全地「取一块再还回去」
///
/// 把 body 拆成 `data_stream`，取出首块后用 `iter(head).chain(rest)` 重新拼回去
/// —— 客户端收到的**字节序列与顺序完全不变**（首块只是被网关看了一眼）。
///
/// ## 超时
///
/// 上游迟迟不发首块时**不能**把整个请求卡在这里（此前卡住的是客户端读流，
/// 网关自己的 handler 是空闲的）。所以等待有上限，超时即原样交出去 ——
/// 宁可不判，也不能把「上游慢」变成「网关挂」。
pub(crate) async fn peek_first_frame(
    mut response: reqwest::Response,
) -> (
    reqwest::Response,
    Option<axum::body::Bytes>,
    Option<crate::protocol::error_sniffer::SniffedError>,
) {
    // 等首帧（响应头）的上限：取自 `robustness::HEADER_TIMEOUT_SECS`，不再各自硬编码。
    let first_frame_wait = crate::robustness::header_timeout();

    let first = match tokio::time::timeout(first_frame_wait, response.chunk()).await {
        Ok(Ok(Some(chunk))) => chunk,
        // 超时 / 传输错误 / 空体：都不判，原样交回。
        _ => return (response, None, None),
    };

    if let Ok(text) = std::str::from_utf8(&first) {
        if let Some(found) = crate::protocol::error_sniffer::sniff_sse_chunk(text) {
            // 首帧即错误 ⇒ 调用方丢弃这个响应换号（客户端一个字节都没收到）。
            return (response, None, Some(found));
        }
    }
    // 不是错误：把这一块交回调用方补到流首（`reqwest::Response` 不能「放回去」）。
    (response, Some(first), None)
}

/// 把 peek 取走的首块**拼回流首**，得到完整的字节流。
///
/// `prefix = None` 时与 `response.bytes_stream()` 逐字等价 —— 没 peek 过的请求零开销。
pub fn prefix_stream(
    prefix: Option<axum::body::Bytes>,
    response: reqwest::Response,
) -> impl futures_util::Stream<Item = Result<axum::body::Bytes, reqwest::Error>> {
    use futures_util::StreamExt;
    let head: Vec<Result<axum::body::Bytes, reqwest::Error>> = prefix.into_iter().map(Ok).collect();
    futures_util::stream::iter(head).chain(response.bytes_stream())
}

/// 把上游字节流包装成「逐 chunk 喂入统计累计器」的透明流：**不改字节**，只观测
/// 响应字节数 / chunk 数 / SSE `data:` 事件数。
pub(crate) fn counted_stream<S, E>(
    stream: S,
    stats: std::sync::Arc<crate::logging::SharedStreamStats>,
) -> futures_util::stream::BoxStream<'static, Result<axum::body::Bytes, E>>
where
    S: futures_util::Stream<Item = Result<axum::body::Bytes, E>> + Send + 'static,
    E: std::fmt::Debug,
{
    use futures_util::StreamExt;
    stream
        .map(move |item| {
            if let Ok(ref chunk) = item {
                stats.push_chunk(chunk);
            }
            item
        })
        .boxed()
}

/// Ready 响应外层日志的一次性回填守卫。
///
/// 跨作用域降级返回的是成型 `axum::Response`（SSE / JSON / 错误体），外层 WB 入口拿不到
/// 内层统计句柄；这里在响应 body 上挂透明 tap，随 body 耗尽 / 被 Drop 时把已累计的响应字节 /
/// SSE 事件 / 分块回填进外层日志条目。重复 `finish` 幂等（只写一条）。
///
/// 口径：统计的是「已交给 body 流产出（yield）的部分」——每个 chunk 在交出一刻计入，
/// 客户端断开 / 提前 Drop 时只回填已产出的帧，未拉取的帧不计。handler 层无法感知内核
/// socket 实际写成功字节，这里不做伪精确（不承诺对端已收齐）。
pub(crate) struct ReadyLogGuard {
    log: Arc<crate::logging::RequestLog>,
    template: crate::logging::RequestMeta,
    stats: Arc<crate::logging::SharedStreamStats>,
    done: Arc<std::sync::atomic::AtomicBool>,
    /// 连接层统计句柄（无连接上下文 = `None`，如 oneshot 测试 / 直接调用）。
    conn: Option<Arc<crate::socket_stats::ConnectionByteStats>>,
}

impl ReadyLogGuard {
    /// 回填外层日志（幂等）：快照统计后覆盖模板里的三项 body 统计，其余字段原样保留。
    pub(crate) fn finish(&self) {
        if self
            .done
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }
        let (response_bytes, sse_events, stream_chunks) = self.stats.snapshot();
        // R8：有连接上下文时先挂到连接统计上，待连接收尾、socket 字节写完后再回填落盘；
        // 无连接上下文（oneshot 测试 / 直接调用）保持即时落盘。
        let meta = crate::logging::RequestMeta {
            response_bytes,
            sse_events,
            stream_chunks,
            ..self.template.clone()
        };
        match &self.conn {
            Some(conn) => conn.push_pending(crate::socket_stats::PendingEntry {
                log: self.log.clone(),
                meta,
            }),
            None => self.log.record(meta.to_value()),
        };
    }
}

impl Drop for ReadyLogGuard {
    fn drop(&mut self) {
        self.finish();
    }
}

/// 给一条成型 Ready 响应挂外层 body 统计 tap，并在流结束 / 被丢弃时回填外层日志。
///
/// 返回的新响应字节与顺序与原响应完全一致；tap 只观测、不改写。守卫由被包装的流持有，
/// body 耗尽或被提前 Drop 时随流一起释放，触发 [`ReadyLogGuard::finish`] 回填。
/// 统计口径同 [`ReadyLogGuard`]：只计已 yield 给 body 流的部分，不承诺 socket 写成功。
pub(crate) fn attach_ready_log(
    response: axum::response::Response,
    log: Arc<crate::logging::RequestLog>,
    template: crate::logging::RequestMeta,
) -> axum::response::Response {
    use futures_util::StreamExt;
    let stats = Arc::new(crate::logging::SharedStreamStats::default());
    // R8：取当前连接统计句柄；HTTP/1 下注册一个响应槽，供回填时按响应归因 socket 字节。
    let conn = crate::socket_stats::current_connection();
    if let Some(conn) = &conn {
        conn.register_response();
    }
    let guard = Arc::new(ReadyLogGuard {
        log,
        template,
        stats: stats.clone(),
        done: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        conn,
    });
    let (parts, body) = response.into_parts();
    // 守卫由闭包持有，随被包装的流一起 Drop（`map` 闭包无方法调用，仅作 keep-alive）。
    let guard_keep = guard.clone();
    let tapped = body.into_data_stream().map(move |item| {
        if let Ok(ref chunk) = item {
            stats.push_chunk(chunk);
        }
        let _ = &guard_keep;
        item
    });
    let new_body = axum::body::Body::from_stream(tapped);
    axum::response::Response::from_parts(parts, new_body)
}

/// WorkBuddy CN 流式请求的上游字节 idle 超时环境变量。
pub const STREAM_IDLE_TIMEOUT_SECS_ENV: &str = "BUDDY_SWITCH_STREAM_IDLE_TIMEOUT_SECS";
/// 缺省的上游字节 idle 超时（秒）。
pub const DEFAULT_STREAM_IDLE_TIMEOUT_SECS: u64 = 60;

/// 读取上游字节 idle 超时；未设置或非法值回退到 60 秒，`0` 表示禁用。
pub fn stream_idle_timeout() -> std::time::Duration {
    match std::env::var(STREAM_IDLE_TIMEOUT_SECS_ENV)
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
    {
        Some(seconds) => std::time::Duration::from_secs(seconds),
        None => std::time::Duration::from_secs(DEFAULT_STREAM_IDLE_TIMEOUT_SECS),
    }
}

/// 在上游字节流上按「相邻 chunk」增加 idle 闸门。
///
/// reqwest 传输错误转成 `Other`，idle 超时转成 `TimedOut`；后者由 `UsageTap`
/// 作为明确的 `UpstreamEvent::Timeout` 记录。`forwarded_bytes` 由最终 SSE 输出层更新，
/// 因此超时详情只统计已经交给下游的字节，不含后续生成的错误帧和 `[DONE]`。
pub fn stream_with_idle_timeout<S>(
    stream: S,
    timeout: std::time::Duration,
    forwarded_bytes: std::sync::Arc<std::sync::atomic::AtomicU64>,
) -> futures_util::stream::BoxStream<'static, Result<axum::body::Bytes, std::io::Error>>
where
    S: futures_util::Stream<Item = Result<axum::body::Bytes, reqwest::Error>> + Send + 'static,
{
    use futures_util::StreamExt;

    let stream = stream
        .map(|item| {
            item.map_err(|error| std::io::Error::other(error.to_string()))
        })
        .boxed();
    if timeout.is_zero() {
        return stream;
    }

    futures_util::stream::unfold(
        (stream, forwarded_bytes, false),
        move |(mut stream, forwarded_bytes, finished)| async move {
            if finished {
                return None;
            }
            match tokio::time::timeout(timeout, stream.next()).await {
                Ok(Some(Ok(chunk))) => Some((Ok(chunk), (stream, forwarded_bytes, false))),
                Ok(Some(Err(error))) => Some((Err(error), (stream, forwarded_bytes, true))),
                Ok(None) => None,
                Err(_) => {
                    let error = std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        crate::protocol::usage_tap::StreamIdleTimeoutError {
                            idle_ms: timeout.as_millis(),
                            forwarded_bytes: forwarded_bytes
                                .load(std::sync::atomic::Ordering::Relaxed),
                        },
                    );
                    Some((Err(error), (stream, forwarded_bytes, true)))
                }
            }
        },
    )
    .boxed()
}

/// SSE 长流心跳帧（SSE 规范允许的注释行；客户端解析器忽略，不构成事件）。
pub const KEEPALIVE_PING_FRAME: &[u8] = b": ping\n\n";

/// 上游在 `interval` 内沉默时，向下游补一帧 SSE 注释心跳，避免中间层（网关 / CDN /
/// 代理）把空闲连接掐断。注释帧不改动上游字节语义，也不进入下游事件序列。
pub fn keepalive_ping<S>(
    stream: S,
    interval: std::time::Duration,
) -> futures_util::stream::BoxStream<'static, Result<axum::body::Bytes, std::io::Error>>
where
    S: futures_util::Stream<Item = Result<axum::body::Bytes, std::io::Error>> + Send + 'static,
{
    use futures_util::StreamExt;
    let stream = stream.boxed();
    if interval.is_zero() {
        return stream;
    }
    futures_util::stream::unfold((stream, false), move |(mut s, done)| async move {
        if done {
            return None;
        }
        match tokio::time::timeout(interval, s.next()).await {
            Ok(Some(Ok(chunk))) => Some((Ok(chunk), (s, false))),
            Ok(Some(Err(error))) => Some((Err(error), (s, true))),
            Ok(None) => None,
            // 沉默超时：补发一帧注释心跳，不消费上游新字节。
            Err(_) => Some((
                Ok(axum::body::Bytes::from(KEEPALIVE_PING_FRAME)),
                (s, false),
            )),
        }
    })
    .boxed()
}

/// 首块前缀拼回 + reqwest→io 错误归一 + [`keepalive_ping`] 心跳的一站式包装，
/// 供未接 idle 闸门的 Responses / Anthropic 出口统一复用。
pub fn prefix_with_keepalive(
    prefix: Option<axum::body::Bytes>,
    response: reqwest::Response,
    interval: std::time::Duration,
) -> futures_util::stream::BoxStream<'static, Result<axum::body::Bytes, std::io::Error>> {
    use futures_util::StreamExt;
    let mapped = prefix_stream(prefix, response).map(|item| {
        item.map_err(|error| std::io::Error::other(error.to_string()))
    });
    keepalive_ping(mapped, interval)
}

/// 非流式：把 peek 取走的首块拼回正文，再读出剩余全部字节。
pub async fn body_text_with_prefix(
    prefix: Option<axum::body::Bytes>,
    response: reqwest::Response,
) -> String {
    let mut text = String::new();
    if let Some(bytes) = prefix {
        text.push_str(&String::from_utf8_lossy(&bytes));
    }
    text.push_str(&response.text().await.unwrap_or_default());
    text
}

/// 进程内的请求序号（半开探针票的归属标识，不需要密码学随机）。
static PROBE_TAG_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn next_probe_tag() -> String {
    format!(
        "req-{}",
        PROBE_TAG_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}

#[allow(clippy::result_large_err)]
// `RelayFailure` 承载完整上游响应与诊断上下文，装箱会丢掉「一次就能定位」的可读性。
/// 把一次请求送到上游；内含**模型降级**与换号轮换两层循环。
///
/// ## 三层结构（顺序不能换）
///
/// ```text
/// relay()          ← 请求级收尾：归还验证票
///  └ relay_hops()  ← 模型维度：主模型 → 备选1 → 备选2
///     └ relay_once() ← 账号维度：换号重试（原来的 relay_inner）
/// ```
///
/// **为什么降级在换号外层**：换号是「同一个模型换一个账号」，降级是「换一个模型」。
/// 塞进换号循环里会出现「A 号 + glm 失败 → 换 deepseek 再试 A 号」—— 同一个账号被反复用，
/// 且 `tried` 集合的语义被污染（它本该只表示「本轮试过哪些账号」）。
///
/// ## ★ 探针票必须按 hop 归还
///
/// 半开探针票绑定的是 `(model, request_tag)`。跨 hop 时 `model` 变了，所以归还必须在
/// **每一跳结束时**各自做一次。漏了会让上一跳的模型在半开态卡满 `PROBE_LEASE_MS`（120s），
/// 表现为「配好降级之后主模型彻底不可用」，而且日志里一个错都没有 —— 这是本功能最容易
/// 写错的一处，`relay_hops` 里那句 `release_probe(model, ...)` 不能挪走。
pub async fn relay(
    state: &GatewayState,
    request: RelayRequest,
) -> Result<RelayOutcome, RelayFailure> {
    // ★★ Key 配额判定必须在**降级循环之外**（2026-10-29 审查发现）。
    //
    // 改造前它在 `relay_once` 里 —— 而 `relay_once` 现在每跳都会跑一次，
    // 于是一次降级请求会消耗 2-3 份配额（`check_and_record` 每次都记账），
    // 且每跳多一次全量落盘。配额是**按请求**计的，与「试了几个模型」无关。
    //
    // ★ issue #76：**判定在选号之前** —— 超限的请求不占用在途额度、不触发换号，
    //   一步都不发。记账口径（period）按 Key 自己的策略走，与账号库无关。
    if let Some(policy) = request.key_policy.as_ref() {
        let now = timeutil::now_ms();
        let key_id = request.key_id_for_policy();
        // ★★ 安全审计 P2-17：**判定与记账必须是同一个原子操作**，且**超限不记账**。
        //
        // 改造前是「`used_for` 判 → `record_request` 记 → 再判」—— 两个问题：
        // ① **被拒的请求仍然计入分母**（用户会看到 101/100 这种越界数字，且分母被
        //    持续抬高，越拒越难通过）；② 读-判-写不在同一把锁里，并发会同时通过判定
        //    并丢计数（`KeyUsageStore::check_and_record` 的文档已就此论证过）。
        //
        // `check_and_record` 本来就实现了正确口径（同一把锁、超限不记），
        // `KeyActor::check_quota_and_count` 也一直用它 —— 只有这条主路径是手写的两步版。
        if let Some((used, limit, unit, period)) =
            state.key_usage.check_and_record(key_id, policy, now)
        {
            return Err(RelayFailure {
                error: GatewayError::KeyQuotaExceeded {
                    used,
                    limit,
                    unit,
                    period,
                },
                // 配额拒绝发生在**选号之前** ⇒ 没有账号可报（与模型闸门短路同一形状）。
                account: String::new(),
                uid: String::new(),
                upstream_message: String::new(),
                sanitized: false,
                // Key 配额按 Key 计量、与模型无关 ⇒ 不降级（见 `model_fallback` 模块文档）。
                event: None,
                fallback: None,
            });
        }
    }

    // C4 · 预算 / 并发闸（同样在选号之前；超限不占在途、不发请求）。
    let mut _budget_permit: Option<crate::key_budget::BudgetPermit> = None;
    if let Some(policy) = request.key_policy.as_ref() {
        let key_id = request.key_id_for_policy();
        let budget_policy = policy.budget_policy();
        // 原子「判定 + 占槽」：避免 check 与 acquire 之间的竞态；permit drop 自动归还。
        _budget_permit = match state.budget_try_acquire_scoped("", key_id, &budget_policy) {
            Ok(permit) => Some(permit),
            Err(reason) => {
                return Err(RelayFailure {
                    error: GatewayError::KeyBudgetExceeded { reason },
                    account: String::new(),
                    uid: String::new(),
                    upstream_message: String::new(),
                    sanitized: false,
                    event: None,
                    fallback: None,
                });
            }
        };
    }

    let probe_tag = next_probe_tag();
    let outcome = relay_hops(state, request, &probe_tag).await;
    // 在途配平：`_budget_permit` 在函数返回时 drop 自动归还并发槽位。
    // 唯一失败出口 ⇒ 在这里记一次，覆盖全部失败路径（含无可用账号、含 biz）。
    // 上游原文优先于错误码文案：用户排查时「402 余额不足」比「no_credential」有用。
    if let Err(failure) = &outcome {
        state
            .note_last_error(if failure.upstream_message.is_empty() {
                failure.error.message()
            } else {
                failure.upstream_message.clone()
            })
            .await;
    }
    // 验证票是**请求级**的（与模型无关）：整轮含所有跳结束后才归还一次。
    state.pool.write().await.release_verify_tickets(&probe_tag);
    outcome
}

/// 把降级摘要写进响应头（**成功路径**）。
///
/// 三个头是客户端区分「降级」与「故障」的**唯一**依据：响应体里的 `model` 字段已经变成
/// 目标模型，不给来源与原因，用户只会以为网关串号了。
///
/// 用 `insert`（不是 `append`）：这些头不该出现多次，追加会让客户端拿到一串值。
pub fn apply_fallback_headers(response: &mut axum::response::Response, info: &FallbackInfo) {
    use axum::http::HeaderValue;
    let headers = response.headers_mut();
    for (name, value) in [
        ("x-buddy-fallback-from", info.from.as_str()),
        ("x-buddy-fallback-to", info.to.as_str()),
        ("x-buddy-fallback-reason", info.reason.as_str()),
    ] {
        if let Ok(value) = HeaderValue::from_str(value) {
            headers.insert(name, value);
        }
    }
}

/// 模型维度的一轮：主模型失败且命中链的触发条件时，改用备选重发。
#[allow(clippy::result_large_err)]
async fn relay_hops(
    state: &GatewayState,
    request: RelayRequest,
    probe_tag: &str,
) -> Result<RelayOutcome, RelayFailure> {
    let origin = request.model.clone();
    let scope = fallback_scope(request.region);

    // 业务请求（签到 / 积分 / 旅行）没有「模型」概念，一律不降级。
    let plan: Vec<crate::model_fallback::FallbackTarget> = if matches!(request.kind, RelayKind::Llm)
    {
        let fb = state.fallback.read().await;
        crate::model_fallback::plan_for(&fb, scope, &origin)
    } else {
        vec![crate::model_fallback::FallbackTarget::same_scope(
            origin.clone(),
        )]
    };

    // 没有链（或链里没有有效备选）⇒ 走原路径。绝大多数用户是这一条，零额外开销。
    let chain = if plan.len() > 1 {
        let fb = state.fallback.read().await;
        crate::model_fallback::chain_of(&fb, scope, &origin)
    } else {
        None
    };
    let Some(chain) = chain else {
        let outcome = relay_once(state, request, probe_tag, None).await;
        state.pool.write().await.release_probe(&origin, probe_tag);
        return outcome;
    };

    let mut body = request.prepared_body.clone();
    let mut last: Option<RelayFailure> = None;
    let mut tried: Vec<String> = Vec::new();
    let mut skipped: Vec<(String, &'static str)> = Vec::new();
    let mut reason: Option<crate::model_fallback::Trigger> = None;
    // 当前跳要用的归属域。
    //
    // 跨作用域的目标全部走 `cross::relay_on_scope` 并**直接 return**，
    // 所以这里不再需要 `mut`（CI 的 `-D warnings` 会把 unused_mut 当错误）。
    let hop_region = request.region;
    // ★ 总请求预算：**延迟由请求次数决定，不由跳数决定**。
    //   每跳分到 `min(max_rotate, 剩余预算)` 次尝试，用完即停（不论链还剩几跳）。
    let mut remaining_budget = crate::model_fallback::TOTAL_REQUEST_BUDGET;
    let per_hop_cap = state
        .config_snapshot()
        .await
        .max_rotate
        .clamp(1, MAX_ATTEMPTS_PER_HOP);
    let started = std::time::Instant::now();

    for (hop, target) in plan.iter().enumerate() {
        let model = &target.model;
        if hop > 0 {
            // ★ 跨作用域的目标分两种，处置完全不同：
            //
            //   1. **同平台跨区域**（`wb-cn` → `wb-global`）：换 region 走正常路径即可 ——
            //      协议一致，只是账号池与上游域名不同。这是零成本的兜底，优先支持。
            //   2. **跨平台**（`wb-cn` → `trae-cn`）：需要换 relay。暂不支持，且**不静默**：
            //      记进 `skipped` 并在卡片上显示原因，否则用户配了链却等不到降级。
            if target.crosses_scope(scope) {
                // 非 OpenAI 入口不能跨作用域：目标产品线只吐 OpenAI SSE，
                // Anthropic / Responses 的客户端解析不了（详见 `openai_shape` 的文档）。
                if !request.openai_shape {
                    skipped.push((
                        format!("{}:{}", target.scope_or(scope).as_str(), target.model),
                        "cross_scope_openai_only",
                    ));
                    continue;
                }
                let target_scope = target.scope_or(scope);
                // 目标平台在当前构建里不可用（变体缺失）⇒ 跳过，不发请求。
                if !crate::routes::cross::is_reachable(target_scope) {
                    skipped.push((
                        format!("{}:{}", target_scope.as_str(), target.model),
                        "target_unavailable",
                    ));
                    continue;
                }
                // ★ 跨作用域统一走 `cross::relay_on_scope`：它在**同一进程**内把请求交给
                //   目标产品线的入口（入站/出站都是 OpenAI 形态，无需协议转换）。
                //   `key: None` —— 配额在入口已判过一次，再判会让一次降级吃两份配额。
                // ★ 与同平台分支同一条硬约束：body 里没有 `model` 字段 ⇒ 改写是 no-op ⇒
                //   每跳实际发同一个模型，却告诉客户端「降到了备选」= 撒谎。
                if !crate::model_route::body_has_model(&body) {
                    break;
                }
                let mut hop_body_bytes = body.clone().into_bytes();
                // 改模型名：跨平台时 body 里的 `model` 必须是**目标作用域**的模型名。
                hop_body_bytes = crate::model_route::rewrite_body_model(
                    &String::from_utf8_lossy(&hop_body_bytes),
                    &target.model,
                )
                .into_bytes();
                // ★ `Box::pin` 是**编译期**要求：`relay_on_scope` → 目标平台入口 → 它们的
                //   relay 与本函数同型，编译器无法证明不递归（async fn 的 future 大小必须
                //   在编译期确定）。
                //
                //   **运行时不会无限递归**：目标平台的中继（`trae` / `qoder` 的
                //   `FallbackLoop::plan`）**过滤掉跨作用域目标**，所以它不会再调回这里。
                //   这条不变量由 `cross_scope_targets_are_not_self_loops_and_dedupe_by_scope`
                //   与 `FallbackLoop::plan` 的 retain 共同保证。
                let response = Box::pin(crate::routes::cross::relay_on_scope(
                    target_scope,
                    // 入口的 headers 不在 `RelayRequest` 里（它只带归属域与 body）。
                    // 跨平台降级不依赖入口的会话头：目标产品线用自己的粘性键。
                    axum::http::HeaderMap::new(),
                    axum::body::Bytes::from(hop_body_bytes),
                    None,
                ))
                .await;

                if response.status().is_success() {
                    if hop > 0 {
                        crate::model_fallback::record_event(crate::model_fallback::FallbackEvent {
                            scope: scope.as_str().to_string(),
                            at_ms: timeutil::now_ms(),
                            from: origin.clone(),
                            path: vec![format!("{}:{}", target_scope.as_str(), target.model)],
                            reason: reason
                                .map(|value| value.as_str().to_string())
                                .unwrap_or_default(),
                            account: String::new(),
                            ms: started.elapsed().as_millis() as i64,
                            result: "degraded",
                        });
                    }
                    let mut response = response;
                    if hop > 0 {
                        if let Some(trigger) = reason {
                            crate::routes::relay::apply_fallback_headers(
                                &mut response,
                                &FallbackInfo {
                                    from: origin.clone(),
                                    to: format!("{}:{}", target_scope.as_str(), target.model),
                                    reason: trigger,
                                    skipped: skipped.clone(),
                                },
                            );
                        }
                    }
                    return Ok(RelayOutcome::Ready {
                        response,
                        model: format!("{}:{}", target_scope.as_str(), target.model),
                    });
                }

                // 失败：只有 5xx / 429 值得继续降级（其余是请求本身的问题）。
                let status = response.status();
                let (event, kind) = if status == axum::http::StatusCode::TOO_MANY_REQUESTS {
                    (
                        UpstreamEvent::SoftRate {
                            reset_at_ms: None,
                            model_scoped: true,
                        },
                        buddy_switch_core::modules::upstream::UpstreamErrorKind::SoftRate,
                    )
                } else if status.is_server_error() {
                    (
                        UpstreamEvent::Server,
                        buddy_switch_core::modules::upstream::UpstreamErrorKind::Server,
                    )
                } else {
                    // 4xx 不可降级 —— 直接原样抛（含 401/402/审核）。
                    let trigger = crate::model_fallback::trigger_for(
                        &GatewayError::Upstream {
                            kind: buddy_switch_core::modules::upstream::UpstreamErrorKind::Client,
                            status: status.as_u16(),
                            message: format!("降级目标 {} 返回 {}", target_scope.as_str(), status),
                            attempts: Vec::new(),
                        },
                        None,
                    );
                    let _ = trigger;
                    return Err(RelayFailure {
                        error: GatewayError::Upstream {
                            kind: buddy_switch_core::modules::upstream::UpstreamErrorKind::Client,
                            status: status.as_u16(),
                            message: format!("降级目标 {} 返回 {}", target_scope.as_str(), status),
                            attempts: Vec::new(),
                        },
                        account: String::new(),
                        uid: String::new(),
                        upstream_message: String::new(),
                        sanitized: false,
                        event: None,
                        fallback: None,
                    });
                };
                let failure = RelayFailure {
                    error: GatewayError::Upstream {
                        kind,
                        status: status.as_u16(),
                        message: format!("降级目标 {} 返回 {}", target_scope.as_str(), status),
                        attempts: Vec::new(),
                    },
                    account: String::new(),
                    uid: String::new(),
                    upstream_message: String::new(),
                    sanitized: false,
                    event: Some(event),
                    fallback: None,
                };
                // 走与同平台失败**完全一样**的收口：判 allowed、记 tried、决定是否下一跳。
                let trigger =
                    crate::model_fallback::trigger_for(&failure.error, failure.event.as_ref());
                let allowed =
                    trigger.is_some_and(|value| crate::model_fallback::allows(&chain, value));
                if hop > 0 {
                    tried.push(format!("{}:{}", target_scope.as_str(), target.model));
                }
                last = Some(failure);
                if allowed && plan.len() > hop + 1 {
                    if reason.is_none() {
                        reason = trigger;
                    }
                    continue;
                }
                break;
            }
            // 目标不可用（已禁用 / 闸门暂停中）⇒ **跳过这一跳，不发请求**。
            // 发出去只会拿到一个必然失败的响应，白烧一次配额与延迟。
            if let Some(why) =
                fallback_skip_reason(state, scope, request.region, model, &body).await
            {
                skipped.push((model.clone(), why));
                continue;
            }
            // ★ body 里没有 `model` 字段 ⇒ 改写不了 ⇒ **不降级**：
            //   客户端没传 model 时中继用的是配置默认模型，而我们不知道那是哪个 ——
            //   硬改写会变成「改了一个不存在的字段」，每跳实际发同一个模型，
            //   却告诉客户端「降到了备选」= 对客户端撒谎。
            if !crate::model_route::body_has_model(&body) {
                break;
            }
            // 改名复用 `model_route` 的现成实现（它已经是「改 body 顶层 model」的唯一入口）。
            body = crate::model_route::rewrite_body_model(&body, model);
        }
        let hop_attempts = per_hop_cap.min(remaining_budget.max(1));
        remaining_budget = remaining_budget.saturating_sub(hop_attempts);
        let hop_request = RelayRequest {
            model: model.clone(),
            prepared_body: body.clone(),
            region: hop_region,
            ..request.clone()
        };
        let outcome = relay_once(state, hop_request, probe_tag, Some(hop_attempts)).await;
        // ★ 见 `relay` 的文档：按 hop 归还，不能挪到循环外。
        state.pool.write().await.release_probe(model, probe_tag);

        match outcome {
            // `relay_once` 不产 `Ready`（它只走本平台的上游）；透传是为了穷尽 match。
            Ok(RelayOutcome::Ready { response, model }) => {
                return Ok(RelayOutcome::Ready { response, model })
            }
            Ok(RelayOutcome::Ok {
                response,
                prefix,
                account,
                uid,
                ..
            }) => {
                if hop > 0 {
                    // 只有**真的降级成功**才记事件：主模型成功不产生噪音。
                    let mut path = tried.clone();
                    path.push(model.clone());
                    crate::model_fallback::record_event(crate::model_fallback::FallbackEvent {
                        scope: scope.as_str().to_string(),
                        at_ms: timeutil::now_ms(),
                        from: origin.clone(),
                        path,
                        reason: reason
                            .map(|value| value.as_str().to_string())
                            .unwrap_or_default(),
                        account: account.clone(),
                        ms: started.elapsed().as_millis() as i64,
                        result: "degraded",
                    });
                }
                return Ok(RelayOutcome::Ok {
                    response,
                    prefix,
                    account,
                    uid,
                    fallback: (hop > 0).then(|| FallbackInfo {
                        from: origin.clone(),
                        to: model.clone(),
                        // hop > 0 且走到了成功分支 ⇒ 必然经过一次 `allowed` 判定，
                        // `reason` 一定被设过。兜底成 Gate 会说谎（把一个 6004 报成闸门）。
                        reason: reason.expect("hop > 0 的成功路径必然设置过 reason"),
                        skipped: skipped.clone(),
                    }),
                    // 降级成功这一跳的换号链在 `relay_once` 内部，此处拿不到；
                    // 空数组 = 「本次跳内零换号」，不是「没有记录」。
                    attempts: Vec::new(),
                    selection_reason: None,
                });
            }
            Err(failure) => {
                let trigger =
                    crate::model_fallback::trigger_for(&failure.error, failure.event.as_ref());
                let allowed =
                    trigger.is_some_and(|value| crate::model_fallback::allows(&chain, value));
                // `tried` 只收**备选**：主模型不在「降级到过谁」里 ——
                // 事件路径与错误消息都按这个口径读（`tried.is_empty()` = 一次都没降级）。
                if hop > 0 {
                    tried.push(model.clone());
                }
                last = Some(failure);
                // 不可降级（参数错 / 审核 / 402 / 401）或已无下一跳 ⇒ 原样抛出。
                if allowed && plan.len() > hop + 1 {
                    // ★ 记**第一次**触发原因：后续跳的失败通常是「换一个也不行」，
                    //   覆盖它会把最有诊断价值的原始原因冲掉（审查 2026-10-29 发现）。
                    if reason.is_none() {
                        reason = trigger;
                    }
                    continue;
                }
                break;
            }
        }
    }

    // 失败出口：`tried` 只装备选 ⇒ `!tried.is_empty()` 说明**确实试过降级**。
    // 两者的诊断价值不同：「备选也失败」与「按规则不降级」不能混成一条。
    crate::model_fallback::record_event(crate::model_fallback::FallbackEvent {
        scope: scope.as_str().to_string(),
        at_ms: timeutil::now_ms(),
        from: origin.clone(),
        path: tried.clone(),
        reason: reason
            .map(|value| value.as_str().to_string())
            .unwrap_or_default(),
        account: last.as_ref().map(|f| f.account.clone()).unwrap_or_default(),
        ms: started.elapsed().as_millis() as i64,
        result: if tried.is_empty() {
            "blocked"
        } else {
            "failed"
        },
    });

    let mut failure = last.expect("plan 至少含主模型，循环必然产出 failure");
    // 只有**真的动过降级**（试过备选，或跳过了某一跳）才留轨迹。
    // 一条 `tried: []` 的空轨迹只会让客户端以为「降级过但没成」——
    // 而实际原因是「这次失败压根不在白名单里」（如没有可用账号）。
    if !tried.is_empty() || !skipped.is_empty() {
        failure.fallback = Some(FallbackSummary {
            origin,
            tried,
            skipped,
            trigger: reason,
        });
        append_fallback_note(&mut failure);
    }
    Err(failure)
}

/// WB 的 region → 作用域（降级配置按作用域分家）。
fn fallback_scope(region: Region) -> buddy_switch_core::modules::product::Scope {
    use buddy_switch_core::modules::product::Scope;
    match region {
        Region::Cn => Scope::WbCn,
        Region::Global => Scope::WbGlobal,
    }
}

/// 这一跳**该不该跳过**（跳过 = 一次上游请求都不发）。
///
/// 三类判据，都要求**明确的否定证据**；任一处「不知道」都放行：
///
/// 1. 用户禁用；
/// 2. 闸门暂停中；
/// 3. **图片能力**：请求带图、而目标模型明确不支持图片输入。
///
/// ## 为什么只校验图片
///
/// 目录里只有「图片输入」是有权威声明的（`supports_images` + 用户覆盖，见
/// `model_capability`）。tools / json_schema / 上下文窗口都**没有**可靠数据 ——
/// 猜一个阈值去拦，会把本来能成功的请求跳掉，比不拦更糟。
/// 这三项留给 P1（见 `docs/specs/MODEL-FALLBACK.md` §10.4）。
async fn fallback_skip_reason(
    state: &GatewayState,
    scope: buddy_switch_core::modules::product::Scope,
    region: Region,
    model: &str,
    body: &str,
) -> Option<&'static str> {
    {
        let disabled = state.disabled.read().await;
        if crate::disabled_models::is_disabled(&disabled, scope, model) {
            return Some("disabled");
        }
    }
    let now = timeutil::now_ms();
    let pool = state.pool.read().await;
    let gated = pool
        .model_gates()
        .iter()
        .any(|gate| gate.model.eq_ignore_ascii_case(model) && gate.until_ms > now);
    if gated {
        return Some("gated");
    }
    drop(pool);

    if wants_image(body) && image_support(state, scope, region, model) == Some(false) {
        return Some("no_vision");
    }
    None
}

/// 这次请求是否带图片输入。
///
/// 用**字符串匹配**而不是解析整份 body：这段在每个候选跳上都要跑一遍，
/// 为两个固定字段名解析一次 JSON 不值得。字段名来自协议本身
/// （Chat Completions 的 `image_url` / Responses 的 `input_image`），不会漂移。
fn wants_image(body: &str) -> bool {
    body.contains("\"image_url\"") || body.contains("\"input_image\"")
}

/// 某模型是否支持图片输入（用户覆盖 > 目录声明；两边都没有 ⇒ `None` = 不知道）。
fn image_support(
    state: &GatewayState,
    scope: buddy_switch_core::modules::product::Scope,
    region: Region,
    model: &str,
) -> Option<bool> {
    let snapshot = state.catalogs.current(region);
    let upstream = snapshot
        .models
        .iter()
        .find(|entry| entry.name.eq_ignore_ascii_case(model))
        .map(|entry| entry.supports_images);
    crate::model_capability::resolve_effective(scope, model, upstream).map(|cap| cap.supports)
}

/// 降级轨迹 → 错误体顶层要用的 JSON（`None` = 这次根本没走降级）。
///
/// 与 [`append_fallback_note`] 并存：文本给**人**读（错误消息里一句话），
/// JSON 给**客户端**编程判断（哪些跳试过、哪些被跳过、触发原因）。
pub fn fallback_summary_json(failure: &RelayFailure) -> Option<serde_json::Value> {
    let summary = failure.fallback.as_ref()?;
    let skipped: Vec<serde_json::Value> = summary
        .skipped
        .iter()
        .map(|(model, why)| serde_json::json!({ "model": model, "reason": why }))
        .collect();
    Some(serde_json::json!({
        "origin": summary.origin,
        "tried": summary.tried,
        "skipped": skipped,
        "trigger": summary.trigger.map(|value| value.as_str()),
    }))
}

/// 把降级轨迹并进错误消息（给**人**读的那一句）。
fn append_fallback_note(failure: &mut RelayFailure) {
    let Some(summary) = failure.fallback.as_ref() else {
        return;
    };
    let mut parts: Vec<String> = Vec::new();
    if !summary.tried.is_empty() {
        parts.push(format!("已尝试降级到 {}", summary.tried.join(" → ")));
    }
    if !summary.skipped.is_empty() {
        let list: Vec<String> = summary
            .skipped
            .iter()
            .map(|(model, why)| {
                format!(
                    "{model}（{}）",
                    match *why {
                        "disabled" => "已禁用",
                        "no_vision" => "不支持图片输入",
                        _ => "闸门暂停",
                    }
                )
            })
            .collect();
        parts.push(format!("跳过 {}", list.join("、")));
    }
    if parts.is_empty() {
        return;
    }
    let note = format!("；降级未成功：{}", parts.join("；"));
    if let GatewayError::Upstream { message, .. } = &mut failure.error {
        message.push_str(&note);
    }
}

/// 判定「刷新后的账号」是否真的可以重试同一账号。
///
/// 抽成纯函数是为了让三种失败形态可单测：`refresh_account_token_for` **失败时也返回
/// 账号本身**，只挂 `needs_relogin` / `refresh_transient_error`，所以不能只看
/// 「有没有返回」，必须比对 access_token 是否真的变了。
///
/// 返回 `Ok(新 token 末四位)` = 可重试；`Err(原因)` = 刷新没带来新凭据。
fn refresh_outcome(previous: &str, fresh: &Value) -> Result<String, String> {
    if let Some(error) = fresh.get("refresh_store_error").and_then(Value::as_str) {
        return Err(error.to_string());
    }
    if fresh.get("needs_relogin").and_then(Value::as_bool) == Some(true) {
        let reason = fresh
            .get("needs_relogin_reason")
            .and_then(Value::as_str)
            .unwrap_or("需要重新登录");
        return Err(reason.to_string());
    }
    if let Some(error) = fresh.get("refresh_transient_error").and_then(Value::as_str) {
        return Err(format!("暂时性失败（{error}）"));
    }
    let after =
        buddy_switch_core::modules::account::get_str(fresh, "access_token").unwrap_or_default();
    if after.is_empty() {
        return Err("刷新响应缺少 access_token".to_string());
    }
    if after == previous {
        return Err("刷新返回的仍是同一个 access_token".to_string());
    }
    Ok(format!(
        "令牌已更新（…{}）",
        &after[after.len().saturating_sub(4)..]
    ))
}

/// 401 / 会话失效后尝试刷新该账号的凭证。
///
/// 返回：
/// - `Ok(Some(描述))` —— 刷新拿到**不同的** access_token 且未标 `needs_relogin`，可以重试同一账号；
/// - `Ok(None)` —— 账号库里找不到这个 uid（例如池里有、库里已删），静默跳过；
/// - `Err(原因)` —— 找到了但刷新没成功（凭据被拒 / 网络失败 / 缺 refresh token）。
///
/// `refresh_account_token_for` **失败时也返回账号本身**（只挂 `needs_relogin` 或
/// `refresh_transient_error`），所以必须比对 access_token 是否真的变了，不能只看有没有返回。
///
/// 刷新会自己落盘（`upsert_account_for`），因此下一轮 `load_accounts_for` 就能拿到新 token。
async fn try_refresh_credential(
    state: &GatewayState,
    region: Region,
    uid: &str,
    now_ms: i64,
) -> Result<Option<String>, String> {
    // 与选号同样先过一次风控准入：刷新也是一次对外请求，不该绕过风控。
    let _ = state; // 预留：风控状态在 core 侧，这里不重复持有
    let account = buddy_switch_core::modules::account::load_accounts_for(region)
        .into_iter()
        .find(|record| {
            buddy_switch_core::modules::account::get_str(record, "uid").as_deref() == Some(uid)
        });
    let Some(account) = account else {
        return Ok(None);
    };
    let before =
        buddy_switch_core::modules::account::get_str(&account, "access_token").unwrap_or_default();
    let fresh =
        buddy_switch_core::modules::refresh::refresh_account_token_for(region, account).await;
    let _ = now_ms;
    refresh_outcome(&before, &fresh).map(Some)
}

#[allow(clippy::result_large_err)]
async fn relay_once(
    state: &GatewayState,
    request: RelayRequest,
    probe_tag: &str,
    // 本次允许的**上游尝试次数**（由外层按总预算分配）。
    // 传 `None` = 用配置里的 `max_rotate`（非降级路径 / 无预算概念时）。
    attempts: Option<usize>,
) -> Result<RelayOutcome, RelayFailure> {
    let mut now_ms = timeutil::now_ms();
    let realm = realm_of(request.region);
    let config = state.config_snapshot().await;
    // ★ `max_rotate` 现在可配（1–6），且会被**总请求预算**进一步压小：
    //   外层按「剩余预算」分配，避免「跳数 × 轮次」把单请求拖到客户端超时。
    let tries = attempts
        .unwrap_or(config.max_rotate)
        .clamp(1, MAX_ATTEMPTS_PER_HOP);

    // 与账号库对齐（增量 upsert，不删除既有账号以保留治理历史）。
    //
    // ★ 排除表也在这里同步进池：它是**硬约束**，选号 / 兜底 / 偏好都要看它。
    //   放在「取账号」同一处，是为了让「池内容」与「排除集」永远同源同版本 ——
    //   两处各同步一次，迟早出现「新加的排除项要等下一次请求才生效」。
    {
        let scope = scope_key(request.region);
        let accounts = account::load_accounts_for(request.region);
        let mut pool = state.pool.write().await;
        pool.sync_accounts(&accounts, Some(realm));
        pool.sync_exclusions(scope, &exclusions::load_for(scope));
    }

    // 会话粘性键；客户端没给会话 id 时为 `None`（整段跳过粘性，保持原行为）。
    let sticky_key = sticky_key_of(&request);

    // 诊断只覆盖 LLM 路由：Biz（签到 / 积分）没有模型与会话缓存语义。
    // 指纹必须基于**实际生效**的会话 id，而不是只基于入站原始值。
    let has_session_identity = request
        .conversation_id
        .as_deref()
        .map(str::trim)
        .is_some_and(|value| !value.is_empty())
        || sticky_key.is_some();
    // 会话上下文：轮内所有重试复用同一实例。
    let context = ConversationContext {
        conversation_id: session_headers::resolve_conversation_id(
            request.conversation_id.as_deref(),
            sticky_key.as_deref(),
        ),
        conversation_request_id: request.conversation_request_id.clone(),
        trace_id: request.trace_id.clone(),
    };
    let message_id = session_headers::new_hex_id();
    let route_diag = SessionRouteDiag::new(
        matches!(&request.kind, RelayKind::Llm),
        has_session_identity.then_some(context.conversation_id.as_str()),
    );
    let diag_strategy = if route_diag.enabled {
        Some(state.strategy_for(request.region).await)
    } else {
        None
    };

    let mut tried: HashSet<String> = HashSet::new();
    let mut last: Option<RelayFailure> = None;
    // 已经因 401 刷新并重试过的账号。每个 uid 只给**一次**刷新机会：
    // 刷新后仍 401 说明问题是凭据真坏了（不是过期），继续刷只会空耗上游配额。
    let mut refreshed_uids: HashSet<String> = HashSet::new();
    // 本轮尝试轨迹（换号链路）。**每个失败出口都要带上它**，否则用户无法自查
    // 「到底换号了没有、换到了谁、为什么都不行」。
    let mut attempts: Vec<UpstreamAttempt> = Vec::new();
    // 同一模型在本轮**已经失败过几个账号**。达到 2 个即判定为模型级问题、停止换号
    // （方案 §9.4：继续把第 3 次重试撞在同一堵墙上只会烧配额）。
    let mut model_failures = 0usize;

    // ★ issue #76：本密钥的允许名单（`None` = 不限额）。
    //
    // **整轮只算一次**：分组展开要读一次账号库，而名单在一次请求内不会变 ——
    // 放进循环只是白读 N 次。更关键的是循环外的失败兜底也要用它算名单口径。
    let allowed = request
        .key_policy
        .as_ref()
        .and_then(|policy| allowed_uids_for(policy, request.region));

    for attempt in 0..tries {
        // ★ 每轮重取时间：冷却靠**墙钟**到期，而重试之间真的会过去几十毫秒~几秒。
        //   用入口那个快照会让「刚到期」的号在这一轮里仍被判为冷却中。
        now_ms = timeutil::now_ms();
        // ★ 模型闸门（跨请求）：同一模型已在多个账号上失败 ⇒ 这一轮**一个请求都不发**。
        //
        // 与下面的「本轮第 2 个账号失败即停」是两个层次：那条只能挽回**当前**这一轮，
        // 这条让**后续请求**也直接快速失败 —— 否则每个新请求都要重新撞一遍同样的墙。
        if let Some(block) = state
            .pool
            .write()
            .await
            .admit_model(&request.model, now_ms, probe_tag)
        {
            // ★★ issue #106：闸门短路必须**自带错误**，不能落到下面 `last == None` 的兜底。
            //
            // 改造前这里只 push 一条 attempt 就 `break`，于是 `last` 仍是 `None` ⇒ 走
            // `pool_unavailable_error`，而 `PoolBusy` 的判据（可用号全在途满）在这种场景
            // 不成立 ⇒ 一律 **401 `no_credential`**。客户端把 401 归为 `AUTH`、不可重试、
            // 渲染成「API 密钥无效」⇒ 整轮会话终止。实测证据：那次耗时 19ms、账号列为空。
            //
            // 语义上这是「上游此刻对该模型整体限流」= 可重试的临时不可用 ⇒ 503 + Retry-After。
            let remain_secs = (block.remain_ms.max(0) as u64).div_ceil(1000);
            // ★ 安全审计 P1-3：`remain_ms` 现在给的是**探针租约的真实剩余**（不再是 0），
            //   所以两种情形可以分开说清 —— 且都不再撒谎。
            let reason = if block.failures > 0 {
                format!(
                    "{} 整体暂停（窗口内已失败 {} 次，剩 {}s）",
                    block.model, block.failures, remain_secs
                )
            } else {
                format!(
                    "{} 半开试探中：另一个请求正在探路，最多再等 {}s",
                    block.model, remain_secs
                )
            };
            attempts.push(UpstreamAttempt {
                account: String::new(),
                uid: String::new(),
                status: 0,
                reason,
            });
            // 本轮**一次都没打到上游**时才用它：否则用户更需要看的是「第 1 轮为什么失败」
            // （那条错误自身已经带着完整的 `attempts`）。
            if last.is_none() {
                last = Some(RelayFailure {
                    error: GatewayError::ModelGatePaused {
                        model: block.model,
                        remain_secs,
                        failures: block.failures,
                        // 闸门路径：成因是「窗口内失败次数够了」，不是「没号可换」。
                        cooled_accounts: 0,
                        attempts: attempts.clone(),
                    },
                    account: String::new(),
                    uid: String::new(),
                    upstream_message: String::new(),
                    sanitized: request.sanitized,
                    // 闸门暂停没有上游事件（一次请求都没发）—— 降级判据按错误类型判 Gate。
                    event: None,
                    fallback: None,
                });
            }
            break;
        }
        // 粘性只是**偏好**：查不到就按原逻辑选号（读锁，不占选号要用的写锁）。
        let preferred_uid = match sticky_key.as_deref() {
            Some(key) => state
                .sticky
                .read()
                .await
                .get(key, now_ms)
                .map(str::to_string),
            None => None,
        };
        let selection_diag = if route_diag.enabled {
            let pool = state.pool.read().await;
            let previous_uid = pool
                .entries()
                .filter(|entry| entry.realm() == Some(realm))
                .max_by_key(|entry| entry.used_seq())
                .map(|entry| entry.uid().to_string());
            let sticky_reason = preferred_uid.as_deref().map(|uid| {
                unavailable_reason(
                    &pool,
                    uid,
                    &request.model,
                    now_ms,
                    allowed.as_ref(),
                    &config,
                    &tried,
                )
            });
            let previous_reason = previous_uid.as_deref().map(|uid| {
                unavailable_reason(
                    &pool,
                    uid,
                    &request.model,
                    now_ms,
                    allowed.as_ref(),
                    &config,
                    &tried,
                )
            });
            Some((previous_uid, previous_reason, sticky_reason))
        } else {
            None
        };
        // ★ issue #76：本密钥的允许名单（循环外已算好，见函数上方注释）。
        let selected = select_account(
            state,
            request.region,
            &request.model,
            realm,
            &tried,
            now_ms,
            attempt,
            preferred_uid.as_deref(),
            allowed.as_ref(),
            // ★ #88 4.2：到期验证票按请求归属 —— 同一格同一时刻只放一个探针。
            probe_tag,
        )
        .await;

        let Some(account_value) = selected else {
            if let Some((previous_uid, previous_reason, sticky_reason)) = selection_diag {
                route_diag.record_selection(
                    request.region,
                    &request.model,
                    diag_strategy.as_ref(),
                    attempt,
                    preferred_uid.as_deref(),
                    sticky_reason,
                    previous_uid.as_deref(),
                    previous_reason,
                    None,
                    "no_eligible_account",
                );
            }
            // 池与策略都给不出账号：若已有失败记录，返回它（更有诊断价值）。
            //
            // ★ 只有当**本轮一次都没打到上游**时才补这条 —— 否则它会污染换号轨迹
            //   （第 2 轮选不出号时，用户更需要看的是「第 1 轮为什么失败」）。
            if attempts.is_empty() {
                attempts.push(UpstreamAttempt {
                    account: String::new(),
                    uid: String::new(),
                    status: 0,
                    reason: "没有满足条件的账号（已排除 / 冷却 / 在途满 / 全被限流）".to_string(),
                });
            }
            break;
        };

        let uid = account::get_str(&account_value, "uid").unwrap_or_default();
        let account_name = account::account_display_name(&account_value);

        // C2 · 落路由决策台账（best-effort：写失败只记运行日志，不阻断请求）。
        {
            let home = core_config::home_dir();
            let scope = scope_key(request.region);
            let keep = buddy_switch_core::modules::route_decision::resolve_keep(Some(
                config.route_log_keep,
            ));
            let candidates = {
                let pool = state.pool.read().await;
                route_recording::build_candidates(
                    &pool,
                    &request.model,
                    now_ms,
                    Some(realm),
                    &tried,
                    allowed.as_ref(),
                    config.pool.max_in_flight,
                    config.pool.max_in_flight_global,
                    &pool.decision_policy(),
                )
            };
            let sticky = preferred_uid.as_deref() == Some(uid.as_str());
            let record = SelectionRecord {
                trace_id: request.trace_id.clone().unwrap_or_default(),
                ts: now_ms,
                model: request.model.clone(),
                policy: strategy_label(diag_strategy.as_ref()).to_string(),
                sticky,
                chosen: Some(uid.clone()),
                failover: !attempts.is_empty(),
                client: request.client.clone(),
                model_fallback: None,
                middleware: Vec::new(),
            };
            let log = route_recording::open_log(&home, scope, keep);
            if let Err(err) = route_recording::record_selection(&log, record, candidates) {
                buddy_switch_core::modules::runtime_log::log(
                    buddy_switch_core::modules::runtime_log::Level::Warn,
                    "route-recording",
                    &format!("写入路由决策台账失败：{err}"),
                );
            }
        }
        let _risk_permit = match crate::risk_controls::admit_request(
            &state.risk_store,
            "workbuddy",
            request.region.as_str(),
            &uid,
            now_ms.max(0) as u64,
        ) {
            Ok(permit) => permit,
            Err(error) => {
                attempts.push(UpstreamAttempt {
                    account: account_name.clone(),
                    uid: uid.clone(),
                    status: 429,
                    reason: error.clone(),
                });
                last = Some(RelayFailure {
                    error: GatewayError::Upstream {
                        kind: buddy_switch_core::modules::upstream::UpstreamErrorKind::SoftRate,
                        status: 429,
                        message: format!("请求被风控准入拦截：{error}"),
                        attempts: attempts.clone(),
                    },
                    account: account_name,
                    uid,
                    upstream_message: error,
                    sanitized: request.sanitized,
                    event: None,
                    fallback: None,
                });
                break;
            }
        };
        // 选号原因（供 `RelayOutcome::Ok` 带出入口写日志）。诊断关闭时保持 `None`，
        // 不给每条日志加字段 —— 与「关闭时不产生额外字段」的既有纪律一致。
        let mut selected_reason: Option<String> = None;
        if let Some((previous_uid, previous_reason, sticky_reason)) = selection_diag {
            let selection_reason =
                if matches!(diag_strategy.as_ref(), Some(AccountStrategy::Sequential)) {
                    if preferred_uid
                        .as_deref()
                        .is_some_and(|preferred| preferred != uid)
                        && sticky_reason == Some("usable")
                    {
                        "session_sticky_ignored_by_sequential"
                    } else if previous_uid.as_deref() == Some(uid.as_str()) {
                        "kept_sequential_account"
                    } else if previous_reason
                        .is_some_and(|reason| reason != "usable")
                    {
                        previous_reason.unwrap_or("previous_unavailable")
                    } else if previous_uid.is_some() {
                        "selection_changed_while_previous_usable"
                    } else {
                        "initial_selection"
                    }
                } else if preferred_uid.as_deref() == Some(uid.as_str()) {
                    "kept_session_account"
                } else if preferred_uid.is_some() {
                    let sticky = sticky_reason;
                    if sticky == Some("usable")
                        && matches!(diag_strategy.as_ref(), Some(AccountStrategy::Current))
                    {
                        // ★ issue #286 S2：粘性号**可用**却没被选中 —— Soft 偏好
                        //   （`pick_account_sticky`）里唯一能走到这儿的路径就是
                        //   「另一个可用号显著更临期」，让路给六因子权重。
                        "session_sticky_overridden_by_expiry"
                    } else {
                        sticky
                            .filter(|reason| *reason != "usable")
                            .unwrap_or("session_sticky_not_selected")
                    }
                } else {
                    "no_session_binding"
                };
            route_diag.record_selection(
                request.region,
                &request.model,
                diag_strategy.as_ref(),
                attempt,
                preferred_uid.as_deref(),
                sticky_reason,
                previous_uid.as_deref(),
                previous_reason,
                Some(&uid),
                selection_reason,
            );
            selected_reason = Some(selection_reason.to_string());
        }

        // ★ E1：走到第 2 轮及以后说明**上一轮没能用这个账号** ⇒ 记一次「换号」。
        //   判据放在**选号成功之后**：只有真的换到另一个账号才算，「同一账号重试」不计。
        if attempt > 0 && !uid.is_empty() {
            state.proxy_kpi.record_switch();
        }

        // 在途租约：占满则**先排队等一会儿**（`acquire_timeout_ms`），超时才换号。
        //
        // ★ 为什么不是「满了立刻换号」：并发稍高（客户端并行 tool calls）时，
        //   账号只是**此刻**忙，立即换号会把「忙」误报成「这个号不可用」——
        //   用户看到的是「网关拒绝服务」。排队 2s 能吃掉绝大部分瞬时拥塞。
        //
        // ★★ 租约必须绑定到变量（PR #41）：`Drop` 归还额度，于是正常返回、
        //   提前 `continue`、以及**handler future 被 axum 取消**都会归还；
        //   手写的「用完再 release」在取消路径上那行永不执行 ⇒ in_flight 漏到整池拒绝。
        let _lease = if uid.is_empty() {
            None
        } else {
            acquire_with_wait(state, &uid, config.pool.acquire_timeout_ms).await
        };
        if !uid.is_empty() && _lease.is_none() {
            attempts.push(UpstreamAttempt {
                account: account_name.clone(),
                uid: uid.clone(),
                status: 0,
                reason: "在途已满（排队超时）".to_string(),
            });
            tried.insert(uid);
            continue;
        }

        // ★ 出站按 `kind` 分派 —— **治理层（本函数其余部分：选号 / 在途 / 冷却 / 熔断 / 换号）完全共用**。
        let result = match &request.kind {
            RelayKind::Llm => {
                let prepared_body = if uid.is_empty() {
                    request.prepared_body.clone()
                } else {
                    outbound::rebind_prompt_cache_key(
                        &request.prepared_body,
                        &uid,
                        request.conversation_id.as_deref(),
                    )
                };
                // 只补会话关联头；沿用官方客户端设备身份。
                let extra = session_headers::conversation_headers(&context, &message_id);
                state
                    .upstream
                    .chat_stream_with(
                        request.region,
                        &account_value,
                        &prepared_body,
                        None,
                        Some(&extra),
                    )
                    .await
            }
            // 业务请求：**body 原样透传**（不是 LLM 协议，不做改写）。
            RelayKind::Biz { path, method } => {
                state
                    .upstream
                    .forward_biz_with(
                        request.region,
                        &account_value,
                        path,
                        &request.prepared_body,
                        None,
                        method.as_reqwest(),
                    )
                    .await
            }
        };

        // ★ 这里原本有一句手写的 `release(&uid)`。现在归还由 `_lease` 的 `Drop` 负责
        //   （见上），**不要再加回来**：两句 release 会把计数压成负数（虽然有幂等保护，
        //   但语义上会让「同账号并发数」永久少算）。

        match result {
            UpstreamChatResult::Ok(ok) => {
                // ★★ **等首帧再决定**（2026-10-17）。
                //
                // 上游最常见的「200 信封错误」形态是：状态码 2xx、**第一帧**就是
                // `{"code":6004,...}` 或 `event: error`。此时一个字节都还没发给客户端 ——
                // 这是唯一还能**换号重试**的时机。
                //
                // 判据放在 `note_success` **之前**：一旦先记了成功再发现是错误，
                // EMA 与模型闸门都会被污染（「失败被记成成功」比不记更坏）。
                let (response, prefix, first_frame_error) = peek_first_frame(ok.response).await;
                if let Some(envelope) = first_frame_error {
                    if !uid.is_empty() {
                        let event = envelope.event.clone();
                        let (disabled, gate_opened) = {
                            let mut pool = state.pool.write().await;
                            let disabled =
                                pool.apply_upstream_error(&uid, &request.model, &event, now_ms);
                            let gate_opened = if is_model_level(&event) {
                                pool.note_model_failure(&request.model, &uid, now_ms)
                            } else {
                                false
                            };
                            (disabled, gate_opened)
                        };
                        tried.insert(uid.clone());
                        // 粘性立刻解绑：这个号在这一轮已经失败过，下一轮必须换。
                        if let Some(key) = sticky_key.as_deref() {
                            state.sticky.write().await.unbind(key);
                        }
                        attempts.push(UpstreamAttempt {
                            account: account_name.clone(),
                            uid: uid.clone(),
                            status: envelope.status,
                            reason: format!("200 但首帧即错误：{}", envelope.message),
                        });
                        last = Some(RelayFailure {
                            error: GatewayError::Upstream {
                                kind: upstream_kind_of(&event),
                                status: envelope.status,
                                message: envelope.message.clone(),
                                attempts: attempts.clone(),
                            },
                            account: account_name,
                            uid,
                            upstream_message: envelope.message,
                            sanitized: request.sanitized,
                            event: Some(event.clone()),
                            fallback: None,
                        });
                        if disabled || gate_opened || !should_rotate(&event, attempt) {
                            break;
                        }
                        continue;
                    }
                }
                if !uid.is_empty() {
                    // 成功：清熔断域与退避指数。此处 usage 尚未到达，故不写账本——
                    // 账本由调用方在拿到 usage 后经 [`record_ledger`] 回填。
                    //
                    // ★ 同一次锁里顺手**关掉模型闸门**：这一次真的通了，就是「该模型可用」
                    //   最强的证据，不该再让它被一个陈旧的暂停挡着。
                    {
                        let mut pool = state.pool.write().await;
                        pool.note_success(&uid, &request.model, 0.0, 0, now_ms);
                        pool.note_model_success(&request.model);
                    }
                    // 会话粘性：**只在成功之后**绑定，让下一轮优先复用这个账号。
                    if let Some(key) = sticky_key.as_deref() {
                        state.sticky.write().await.bind(key, &uid, now_ms);
                    }
                }
                return Ok(RelayOutcome::Ok {
                    response,
                    prefix,
                    account: account_name,
                    uid,
                    fallback: None,
                    attempts,
                    selection_reason: selected_reason,
                });
            }
            UpstreamChatResult::Err {
                kind,
                status,
                message,
            } => {
                // ★★ **本地失败**（`UpstreamErrorKind::Local`，`status` 恒为 0）：
                //   请求一个字节都没发出去 —— UA / 客户端身份解析失败、`client_for_account`
                //   构造失败、调用方取消。这不是上游的错误，也不属于任何一个账号。
                //
                //   为什么必须在这里**早退**（而不是交给 `classify_event`）：
                //   `classify_event` 只看得到 `status + body`，`status == 0` 与真正的
                //   传输层失败（连接复位 / DNS / TLS）无法区分（PR #285 把 0 归为
                //   `Server`，这是对的）。若把本地失败也按 `Server` 处置，一次「本机代理
                //   配错了」会把池里的号**逐个送进熔断**，界面表现为「所有账号都被冷却、
                //   上游全挂」—— 排查方向被彻底带偏。
                //
                //   处置：不冷却、不计失败、不解绑粘性、不换号（换号救不了本机配置），
                //   直接按网关自身故障返回；`event: None` 保证也不触发模型降级。
                if matches!(
                    kind,
                    buddy_switch_core::modules::upstream::UpstreamErrorKind::Local
                ) {
                    attempts.push(UpstreamAttempt {
                        account: account_name.clone(),
                        uid: uid.clone(),
                        status,
                        reason: "本地失败（请求未发出），不计入账号".to_string(),
                    });
                    return Err(RelayFailure {
                        error: GatewayError::Upstream {
                            kind,
                            status,
                            message: message.clone(),
                            attempts: attempts.clone(),
                        },
                        account: account_name,
                        uid,
                        upstream_message: message,
                        sanitized: request.sanitized,
                        event: None,
                        fallback: None,
                    });
                }

                // ★ 传输层超时**不经过** `classify_event`（它只看得见 status + body，
                //   而超时的 status 是 0、body 是描述文案）。用 `kind` 直判：
                //   `UpstreamErrorKind::Timeout` 由 `reqwest::Error::is_timeout()` 产出。
                let event = if matches!(
                    kind,
                    buddy_switch_core::modules::upstream::UpstreamErrorKind::Timeout
                ) {
                    UpstreamEvent::Timeout
                } else {
                    classify_event(status, &message)
                };

                // ★★ 401/会话失效：**先尝试刷新凭证，再决定要不要算这个号失败**。
                //
                // ## 为什么必须做（否则账号会被白白判死）
                //
                // `SessionDead` 走 `note_session_dead`（`pool/entry.rs:785`），累计到
                // `session_dead_threshold` 就 `disable()` —— 账号**永久禁用**，只能靠人工恢复
                // （`pool/mod.rs:1480-1500` 记录了「界面找不到出口」的 issue #26）。
                // 而很多 401 只是 **access_token 过期**：refresh 一次就能继续用。
                // 不刷新直接换号，等于把「一个过期的 token」升级成「一个被禁用的账号」。
                //
                // ## 成功判据
                //
                // 刷新**拿到不同的 access_token** 才算成功（`refresh_account_token_for`
                // 失败时也返回账号本身，只是带上 `needs_relogin` / `refresh_transient_error`）。
                // 成功 ⇒ 重试**同一个账号一次**（换号留给下次失败）；
                // 失败 ⇒ 继续走原来的失败处置（冷却 / 三振），行为与改造前一致。
                let mut refreshed_retry = false;
                if !uid.is_empty()
                    && matches!(event, UpstreamEvent::SessionDead)
                    && !refreshed_uids.contains(&uid)
                {
                    refreshed_uids.insert(uid.clone());
                    match try_refresh_credential(state, request.region, &uid, now_ms).await {
                        Ok(Some(fresh)) => {
                            attempts.push(UpstreamAttempt {
                                account: account_name.clone(),
                                uid: uid.clone(),
                                status,
                                reason: format!("401 后已刷新凭证，重试同一账号：{fresh}"),
                            });
                            // 刷新成功后**不**计这次 SessionDead（下面 continue 跳过），
                            // 且要清掉本轮已记录的 tried，允许再选它一次。
                            tried.remove(&uid);
                            refreshed_retry = true;
                        }
                        Ok(None) => {}
                        Err(reason) => {
                            attempts.push(UpstreamAttempt {
                                account: account_name.clone(),
                                uid: uid.clone(),
                                status,
                                reason: format!("401 后刷新凭证失败：{reason}"),
                            });
                        }
                    }
                }
                if refreshed_retry {
                    // 重新读库（刷新已落盘）后重来一轮。`last` 不设，
                    // 让「刷新后仍失败」的那次成为真实失败事件。
                    //
                    // ⚠️ 这会消耗一次 `tries` 配额——**刻意如此**：刷新是有成本的
                    // 外部请求，不该让它无限重来。每个 uid 只刷一次（`refreshed_uids`），
                    // 所以最坏情况是多花一次尝试，绝不会循环。
                    continue;
                }

                if !uid.is_empty() {
                    match &event {
                        UpstreamEvent::AuthRejected | UpstreamEvent::SessionDead => {
                            let _ = crate::risk_controls::pause_account(
                                &state.risk_store,
                                "workbuddy",
                                request.region.as_str(),
                                &uid,
                                message.clone(),
                                now_ms.max(0) as u64,
                            );
                            // issue #259：网关侧看到 401/403/12153 时也落一条凭据台账。
                            // 这里**没有** refresh-token 指纹（网关不读凭据库），
                            // 台账会按「最近一次刷新」给出时间间隔，指纹归因留 `unknown`。
                            buddy_switch_core::modules::credential_health::record_revocation(
                                "workbuddy",
                                request.region.as_str(),
                                &uid,
                                None,
                                None,
                                "gateway",
                                &message,
                            );
                        }
                        UpstreamEvent::SoftRate {
                            reset_at_ms,
                            model_scoped: false,
                        } => {
                            let _ = crate::risk_controls::record_rate_limit(
                                &state.risk_store,
                                "workbuddy",
                                request.region.as_str(),
                                &uid,
                                message.clone(),
                                reset_at_ms.and_then(|value| u64::try_from(value).ok()),
                                now_ms.max(0) as u64,
                            );
                        }
                        _ => {}
                    }
                }
                let (disabled, gate_opened) = if uid.is_empty() {
                    (false, false)
                } else {
                    let mut pool = state.pool.write().await;
                    let disabled = pool.apply_upstream_error(&uid, &request.model, &event, now_ms);
                    // 只有**模型级**失败才计入闸门：账号级 429 / 402 / 5xx 是「那个号的事」，
                    // 计进来会让「一个号额度耗尽」把整个模型停掉（误触发比不触发更糟）。
                    let gate_opened = if is_model_level(&event) {
                        pool.note_model_failure(&request.model, &uid, now_ms)
                    } else {
                        false
                    };
                    (disabled, gate_opened)
                };
                if !uid.is_empty() {
                    tried.insert(uid.clone());
                    // 会话粘性：这个账号刚失败 ⇒ 立刻**解绑**，下一轮换号重新绑。
                    // 粘性是优化而非约束，绝不能因为粘性而反复撞同一堵墙。
                    if let Some(key) = sticky_key.as_deref() {
                        state.sticky.write().await.unbind(key);
                    }
                }

                attempts.push(UpstreamAttempt {
                    account: account_name.clone(),
                    uid: uid.clone(),
                    status,
                    reason: describe_event(&event),
                });

                last = Some(RelayFailure {
                    error: GatewayError::Upstream {
                        // ★ issue #297：对外类别必须走 `upstream_kind_of`，不能直接用
                        //   `classify_upstream_error` 的原始 `kind`（401/403 会落成
                        //   `Client` ⇒ 对外 400 `client` ⇒ 客户端判为「不可重试」，
                        //   整轮会话直接中断）。同文件「200 但首帧即错误」的分支
                        //   早就用的是映射后的类别，这里对齐，消除两条出口的漂移。
                        kind: upstream_kind_of(&event),
                        status,
                        message: message.clone(),
                        attempts: attempts.clone(),
                    },
                    account: account_name,
                    uid,
                    upstream_message: message,
                    sanitized: request.sanitized,
                    event: Some(event.clone()),
                    fallback: None,
                });

                // 账号已禁用 → 重试无意义。
                if disabled {
                    break;
                }

                // 会话失效标记：此处 `matches!` 仅用于文档化分支意图。
                debug_assert!(
                    !matches!(event, UpstreamEvent::SessionDead) || disabled,
                    "会话失效未达阈值时不禁用，应继续换号重试"
                );

                // ① 按**失败类型**决定值不值得换号（方案 §9.2）。
                //    参数错（400/422）换号只是把同一份坏参数喂给下一个号 —— 白烧配额。
                if !should_rotate(&event, attempt) {
                    break;
                }

                // ② 模型级失败累计到 2 个账号 ⇒ 判定为**模型**的问题，停止换号。
                //    这是「更合理」的关键：3 次重试全打在同一个模型上没有任何收益。
                if is_model_level(&event) {
                    model_failures += 1;
                    // 闸门刚被打开（跨请求阈值命中）⇒ 立即停：这一轮再换号也没有意义。
                    if gate_opened || model_failures >= MODEL_FAILURE_LIMIT {
                        break;
                    }
                }
            }
        }
    }

    let failure = match last {
        Some(failure) => failure,
        // 首轮就选不出账号 ⇒ 这里能给出**具体原因**，而不是笼统的「未找到已登录账号」。
        //
        // ★ issue #26：改造前这一档与「从没登录过」共用同一句文案（「请在桌面端登录
        //   该版本后重试」），于是「号在库里、但全被禁用 / 冷却」的用户被引去做了一件
        //   **不可能有用**的事（报障人：切换过多个账号、桌面端和 Buddy Switch 都试过）。
        //   池快照就在手边，把事实摆出来即可。
        None => {
            let (summary, scoped, model_cooling) = {
                let pool = state.pool.read().await;
                let summary = pool.summary(now_ms, Some(realm));
                // ★ issue #76：白名单生效时再取一份**名单口径**快照（同一个读锁，
                //   不多占锁）。白名单用户看到的必须是「他允许用的那几个号」的状态。
                let scoped = allowed
                    .as_ref()
                    .map(|uids| pool.summary_of(uids, now_ms, Some(realm)));
                // ★★ issue #134：`summary.model_cooling` 是「有**任意**模型冷却的账号数」，
                //   与本次请求的模型无关 ⇒ 不能拿它判「这个模型整体被限流」。
                //   必须逐账号问该模型的截止时刻（与选号同一套硬约束），见
                //   `pool::pick::model_cooling_until`。
                //
                //   为什么这条判据必须存在：`#125` 把闸门开闸判据改成「去重账号数 ≥ 2」
                //   ⇒ **单账号池里闸门永远不会开**，模型限流于是落回这里的兜底，
                //   而兜底只有 `pool_busy`(503) / `no_credential`(401)，前者判据不成立
                //   ⇒ 401 ⇒ 客户端判 AUTH、整轮终止（正是 #106 修掉的那个症状）。
                let model_cooling = pool.model_cooling_until(
                    now_ms,
                    Some(realm),
                    &request.model,
                    &tried,
                    allowed.as_ref(),
                );
                (summary, scoped, model_cooling)
            };
            let error = match model_cooling {
                // 该模型在**全部**可试账号上都在冷却 ⇒ 与闸门暂停同语义（503 + Retry-After）。
                Some((until_ms, accounts)) => GatewayError::ModelGatePaused {
                    model: request.model.clone(),
                    remain_secs: (until_ms.saturating_sub(now_ms).max(0) as u64)
                        .div_ceil(1000)
                        .max(1),
                    failures: 0,
                    cooled_accounts: accounts,
                    attempts: attempts.clone(),
                },
                // ★ 不要再写死 `NoCredential`：全部健康只是在途占满时那是 401 误报，
                //   会让客户端去重建登录态（见 `pool_unavailable_error`）。
                None => pool_unavailable_error(request.region, &summary, scoped.as_ref()),
            };
            RelayFailure {
                error,
                account: String::new(),
                uid: String::new(),
                upstream_message: String::new(),
                sanitized: request.sanitized,
                // 选不出账号 ⇒ 一次请求都没发，没有可降级的依据。
                event: None,
                fallback: None,
            }
        }
    };
    // `note_last_error` 已上移到 `relay()` 的出口：`relay_once` 现在每跳都跑，
    // 留在这里会让 3 跳请求写 3 次（每次覆盖，最终只剩最后一跳的原因，
    // 而最有诊断价值的往往是第 1 跳）。
    Err(failure)
}

/// 同一模型在本轮失败多少个账号后**停止换号**。
///
/// 2 就够了：第 1 个号 429 可能是这个号的事，第 2 个号也 429 就基本可以判定
/// 「是这个模型此刻整体不可用」。继续换第 3 个号只会再烧一次配额，
/// 而用户拿到的错误反而更晚 —— 方案 §9.4 的第 1 条。
const MODEL_FAILURE_LIMIT: usize = 2;

/// WB 侧排除表的作用域键（与 `exclusions` 文件里的键一一对应）。
pub fn scope_key(region: Region) -> &'static str {
    match region {
        Region::Cn => "wb:cn",
        Region::Global => "wb:global",
    }
}

/// 这类失败值不值得**换号重试**（方案 §9.2 的决策矩阵，唯一实现）。
///
/// 两条反例最贵：
/// - **400 / 422 参数错**：同一份坏参数喂给下一个号 = 白烧 N 个账号的配额；
/// - **404**：可能是「该账号的模型清单里没有它」，换 **1 次**足够，第 3 次纯浪费。
fn should_rotate(event: &UpstreamEvent, attempt: usize) -> bool {
    let _ = (event, attempt);
    // Relay 调用是非幂等 POST。对任何上游失败自动换账号重发，都可能重复执行
    // 已被上游接收的操作；认证拒绝、封禁、限流与额度不足也必须由当前账号处理。
    false
}

/// 流内信封错误的接收方：把治理副作用丢到**后台任务**（`poll_next` 里不能 `.await`）。
///
/// 为什么敢 spawn：治理是幂等的（写冷却 / 计数闸门），晚几十毫秒无影响；
/// 而阻塞流会让客户端感知到「卡住」——那是更坏的结果。
pub struct EnvelopeErrorSink {
    state: GatewayState,
    uid: String,
    model: String,
    region: Region,
    /// 会话粘性键（`None` = 客户端没给会话 id ⇒ 本来就没绑定）。
    ///
    /// ★ issue #129 §5.2 改动 3：首帧前的两条失败路径早已解绑粘性，首帧后的
    /// sink 路径**漏了这一步** ⇒ 客户端重跑时粘性会把它拉回同一个号，
    /// 开关看起来「没生效」（其实换号逻辑从没被执行）。
    sticky_key: Option<String>,
}

impl crate::protocol::usage_tap::StreamErrorSink for EnvelopeErrorSink {
    fn on_error(&self, error: crate::protocol::error_sniffer::SniffedError) {
        let state = self.state.clone();
        let uid = self.uid.clone();
        let model = self.model.clone();
        let region = self.region;
        let sticky_key = self.sticky_key.clone();
        tokio::spawn(async move {
            // ① 冷却 / 熔断 / 模型闸门（既有唯一路径）。
            note_envelope_failure(&state, region, &uid, &model, &error.event).await;
            // ② 粘性解绑：这个号已经失败过，下一轮必须换。
            if let Some(key) = sticky_key.as_deref() {
                state.sticky.write().await.unbind(key);
            }
            // ③ 管理面「最近一次失败」：流中途失败不经过 `relay()` 的唯一失败出口，
            //    不写这里的话账号池卡片能看到冷却、而「最近一次失败」却还停在上一次。
            state
                .note_last_error(format!("账号「{uid}」流内失败：{}", error.message))
                .await;
        });
    }
}

/// 构造流内错误接收方；`uid` 为空（没选到账号）时返回 `None` —— 没有账号就没有可冷却的对象。
pub fn envelope_error_sink(
    state: &GatewayState,
    region: Region,
    uid: &str,
    model: &str,
    // ★ issue #129：首帧后失败同样要解绑粘性（见 `EnvelopeErrorSink::sticky_key`）。
    sticky_key: Option<&str>,
) -> Option<std::sync::Arc<dyn crate::protocol::usage_tap::StreamErrorSink>> {
    if uid.is_empty() {
        return None;
    }
    Some(std::sync::Arc::new(EnvelopeErrorSink {
        state: state.clone(),
        uid: uid.to_string(),
        model: model.to_string(),
        region,
        sticky_key: sticky_key.map(str::to_string),
    }))
}

/// **200 信封错误**的治理副作用（冷却 / 熔断 / 模型闸门）。三条路由共用。
///
/// ## 为什么要有这个函数
///
/// `chat` / `messages` / `responses` 三条路由各自有一份「上游 200 但响应体是错误」的
/// 处理分支。若各写一遍「写冷却 + 计闸门」，迟早出现「某条路由忘了计模型闸门」
/// 这种只在统计上可见的漂移。这里收成一处，路由只负责**错误体形状**。
///
/// `uid` 为空（未选到账号）时什么也不做 —— 与 HTTP 非 2xx 的治理路径一致。
pub async fn note_envelope_failure(
    state: &GatewayState,
    region: Region,
    uid: &str,
    model: &str,
    event: &UpstreamEvent,
) {
    if uid.is_empty() {
        return;
    }
    let now_ms = timeutil::now_ms();
    match event {
        UpstreamEvent::AuthRejected | UpstreamEvent::SessionDead => {
            let _ = crate::risk_controls::pause_account(
                &state.risk_store,
                "workbuddy",
                region.as_str(),
                uid,
                describe_event(event),
                now_ms.max(0) as u64,
            );
            buddy_switch_core::modules::credential_health::record_revocation(
                "workbuddy",
                region.as_str(),
                uid,
                None,
                None,
                "gateway",
                &describe_event(event),
            );
        }
        UpstreamEvent::SoftRate {
            reset_at_ms,
            model_scoped: false,
        } => {
            let _ = crate::risk_controls::record_rate_limit(
                &state.risk_store,
                "workbuddy",
                region.as_str(),
                uid,
                describe_event(event),
                reset_at_ms.and_then(|value| u64::try_from(value).ok()),
                now_ms.max(0) as u64,
            );
        }
        _ => {}
    }
    let mut pool = state.pool.write().await;
    pool.apply_upstream_error(uid, model, event, now_ms);
    if is_model_level(event) {
        pool.note_model_failure(model, uid, now_ms);
    }
}

/// 上游事件 → 对外错误类别（`OpenAI` / `Anthropic` 两个错误体共用）。
///
/// `ModelBlocked` 对外按 `Client`（4xx）返回：模型被封禁属于「调用方看得见的拒绝」，
/// 但**冷却仍按封禁语义写**（6h 起逐次加倍），两者不冲突。
pub fn upstream_kind_of(
    event: &UpstreamEvent,
) -> buddy_switch_core::modules::upstream::UpstreamErrorKind {
    use buddy_switch_core::modules::upstream::UpstreamErrorKind;
    match event {
        UpstreamEvent::HardCredit => UpstreamErrorKind::HardCredit,
        UpstreamEvent::SoftRate { .. } => {
            buddy_switch_core::modules::upstream::UpstreamErrorKind::SoftRate
        }
        UpstreamEvent::SessionDead => UpstreamErrorKind::SessionDead,
        // 401/403 对**客户端**的语义就是「这个账号的凭据不可用了」⇒ 对外仍是 401，
        // 由文案把「换号后仍失败时该去重新登录」讲清楚。
        UpstreamEvent::AuthRejected => UpstreamErrorKind::SessionDead,
        UpstreamEvent::NotFound => UpstreamErrorKind::NotFound,
        UpstreamEvent::Server => buddy_switch_core::modules::upstream::UpstreamErrorKind::Server,
        UpstreamEvent::Timeout => UpstreamErrorKind::Timeout,
        UpstreamEvent::ModelBlocked | UpstreamEvent::Client => {
            buddy_switch_core::modules::upstream::UpstreamErrorKind::Client
        }
    }
}

/// 该事件是否**归因到模型**（而不是某个账号）。
///
/// 只有这两类：模型级 429（`6004`）与模型封禁（`11102`）。
/// 账号级 429 / 402 / 5xx 是「这个号的事」，换个号大概率就好 —— 不该计入模型失败数。
///
/// `pub(crate)`：`chat.rs` 的「200 信封错误」处置也要用同一判据
/// （否则同一类失败在两条路径上对闸门的贡献不同 —— 那正是最难查的漂移）。
pub(crate) fn is_model_level(event: &UpstreamEvent) -> bool {
    matches!(
        event,
        UpstreamEvent::SoftRate {
            model_scoped: true,
            ..
        } | UpstreamEvent::ModelBlocked
    )
}

/// 事件 → 一句可读原因（写进 `attempts[]`，给用户自查用）。
fn describe_event(event: &UpstreamEvent) -> String {
    match event {
        UpstreamEvent::HardCredit => "402 / 余额不足 → 硬冷却至次日 04:00".to_string(),
        UpstreamEvent::SoftRate {
            model_scoped: true, ..
        } => "429 模型级限流（6004）→ 只冷该模型".to_string(),
        UpstreamEvent::SoftRate {
            model_scoped: false,
            ..
        } => "429 账号级限流 → 软冷却".to_string(),
        UpstreamEvent::ModelBlocked => "11102 模型被封禁 → 退避".to_string(),
        UpstreamEvent::NotFound => "404 上游未找到 → 浅冷却 60s".to_string(),
        UpstreamEvent::Server => "5xx 上游异常 → 计入熔断".to_string(),
        UpstreamEvent::Timeout => "请求超时 → 计入熔断并换号（换模型可能更有效）".to_string(),
        UpstreamEvent::SessionDead => "12153 会话失效 → 三振禁用".to_string(),
        // 401/403 是**该账号的凭据**被拒：冷却该账号，但当前请求不换号。
        UpstreamEvent::AuthRejected => {
            "401/403 凭据被拒 → 冷却当前账号（不换号，保活刷新后可自愈）".to_string()
        }
        UpstreamEvent::Client => "4xx 调用方错误（不换号）".to_string(),
    }
}

/// 申请在途额度；占满时**轮询等待**至多 `timeout_ms`，超时才返回 `None`。
///
/// 返回的是**租约**而不是 `bool`（PR #41）：调用方拿到的那个值一旦被 drop 就归还额度，
/// 因此「占到了却忘了还」在类型层面不再可能发生。
///
/// ## 为什么是轮询而不是 `Notify`
///
/// `Pool::acquire` 是 `&mut self` 同步方法，而 `Pool` 被 `RwLock` 包着。
/// 加 `Notify` 要在池里引入等待者队列与唤醒时机（谁 release 谁 notify），
/// 出错的方式比轮询更隐蔽。这里 50ms 一跳、最长 2s（6 次/40 次），
/// 对「本机单用户工具」的量级完全够用；真需要时再换成信号量。
async fn acquire_with_wait(
    state: &GatewayState,
    uid: &str,
    timeout_ms: i64,
) -> Option<InFlightLease> {
    // 每次尝试都重新 clone 一份 Arc：`InFlightLease` 靠它跨 await 存活，不能借 `&state`。
    if let Some(lease) = InFlightLease::acquire(Arc::clone(&state.pool), uid).await {
        return Some(lease);
    }
    if timeout_ms <= 0 {
        return None;
    }
    let deadline = timeutil::now_ms().saturating_add(timeout_ms);
    while timeutil::now_ms() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        if let Some(lease) = InFlightLease::acquire(Arc::clone(&state.pool), uid).await {
            return Some(lease);
        }
    }
    None
}

/// 把 Key 策略的**账号范围**展开成 uid 集合（`None` = 全部账号，不过滤）。
///
/// 分组在这里展开成 uid：池条目不认识「分组」这个概念（`PoolEntryLike` 没有
/// `group()`，为它加一个 trait 方法会波及三条产品线的实现方与全部测试 fake）。
/// 账号库就在手边（`load_accounts_for`），展开一次的成本低于为分组改 trait。
///
/// ★ 展开**只增不删**：`scope_accounts` 里的 uid 即使账号库已删除也保留 ——
///   那是用户显式写进去的，删掉会让「改完策略发现少一个号」无从解释。
#[allow(clippy::empty_line_after_doc_comments)]
fn allowed_uids_for(policy: &crate::apikey::KeyPolicy, region: Region) -> Option<HashSet<String>> {
    // ★ 安全审计 P1-7：判定与展开由 `apikey::scope_allows` **唯一提供**。
    //   这里只负责「从 WB 账号库取 (uid, 分组)」—— 分组字段是自由文本 `groupName`。
    let accounts = account::load_accounts_for(region)
        .into_iter()
        .filter_map(|account| {
            let uid = account::get_str(&account, "uid")?;
            Some((uid, account::get_str(&account, "groupName")))
        });
    crate::apikey::allowed_uids_for_policy(policy, accounts)
}

/// 由请求推导**会话粘性键**；客户端未给会话 id ⇒ `None`（整段跳过粘性）。
///
/// ★ 缺失时必须返回 `None`，**不得**退化成轮主键（`conversation_request_id` 每轮都换
/// ⇒ 绑定永不命中，接线等于没接；详见 [`sticky::sticky_key`] 的文档）。
///
/// 区域与模型都进键：跨区域的账号库本就分家；同一会话切模型时应允许落到各自最合适的账号
/// （否则「模型级限流只封锁该模型」的优势会被粘性抵消）。

///
/// 仅在显式设置 `BUDDY_SWITCH_DIAG_SESSION_ROUTING=1` 时写入运行日志。指纹使用进程随机盐，
/// 只能在本次运行中关联；原始会话键与账号 uid 永不落盘。
///
/// 日志级别为 INFO；开关本身不绕过 `BUDDY_SWITCH_LOG_LEVEL`（缺省 Info）。
/// 诊断契约见 `docs/specs/CACHE-HIT-RATE-PLAN.md`。
#[allow(clippy::empty_line_after_doc_comments)]
struct SessionRouteDiag {
    enabled: bool,
    request_id: String,
    session_fp: Option<String>,
}

impl SessionRouteDiag {
    fn new(is_llm: bool, session_id: Option<&str>) -> Self {
        let enabled = diagnostic_gate(
            is_llm,
            std::env::var("BUDDY_SWITCH_DIAG_SESSION_ROUTING")
                .ok()
                .as_deref(),
        );
        Self {
            enabled,
            request_id: if enabled {
                uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
            } else {
                String::new()
            },
            session_fp: if enabled {
                session_id.map(|value| diagnostic_fingerprint("session", value))
            } else {
                None
            },
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record_selection(
        &self,
        region: Region,
        model: &str,
        strategy: Option<&AccountStrategy>,
        attempt: usize,
        sticky_uid: Option<&str>,
        sticky_reason: Option<&str>,
        previous_uid: Option<&str>,
        previous_reason: Option<&str>,
        selected_uid: Option<&str>,
        selection_reason: &str,
    ) {
        if !self.enabled {
            return;
        }
        let fp = |namespace, value: Option<&str>| {
            value.map(|value| diagnostic_fingerprint(namespace, value))
        };
        buddy_switch_core::modules::runtime_log::log(
            buddy_switch_core::modules::runtime_log::Level::Info,
            "session-routing",
            &format!(
                "[SESSION-ROUTING] req={} region={region:?} model={model} session_fp={} strategy={} attempt={} sticky_uid_fp={} sticky_reason={} previous_uid_fp={} previous_reason={} selected_uid_fp={} selection_reason={selection_reason}",
                self.request_id,
                self.session_fp.as_deref().unwrap_or("none"),
                strategy_label(strategy),
                attempt + 1,
                fp("account", sticky_uid).as_deref().unwrap_or("none"),
                sticky_reason.unwrap_or("no_session_binding"),
                fp("account", previous_uid).as_deref().unwrap_or("none"),
                previous_reason.unwrap_or("none"),
                fp("account", selected_uid).as_deref().unwrap_or("none"),
            ),
        );
    }
}

fn diagnostic_gate(is_llm: bool, raw: Option<&str>) -> bool {
    is_llm && raw.map(|value| value.trim() == "1").unwrap_or(false)
}

fn diagnostic_fingerprint(namespace: &str, value: &str) -> String {
    static PROCESS_SALT: OnceLock<String> = OnceLock::new();
    let salt = PROCESS_SALT.get_or_init(|| uuid::Uuid::new_v4().to_string());
    let digest = Sha256::digest(format!("{salt}:{namespace}:{value}").as_bytes());
    // 128-bit：足够在本次进程内关联，同时避免短 uid 被字典反推。
    digest[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn strategy_label(strategy: Option<&AccountStrategy>) -> &'static str {
    match strategy {
        Some(AccountStrategy::Current) => "current",
        Some(AccountStrategy::Pinned { .. }) => "pinned",
        Some(AccountStrategy::MaxCredits) => "max_credits",
        Some(AccountStrategy::Random) => "random",
        Some(AccountStrategy::Sequential) => "sequential",
        None => "unknown",
    }
}

/// 与选号过滤顺序一致，给绑定账号标出当前不可用的首个原因。
///
/// 前四个过滤条件必须与 `pick_with_preference` 的 `preferred_usable` 完全一致：
/// `tried` → 排除 → 白名单 → 账号条目可用性。验证票会先并入 `tried`，所以这里
/// 传入 `tried` 即可覆盖「别的请求正在验证」这一格。
fn unavailable_reason(
    pool: &Pool,
    uid: &str,
    model: &str,
    now_ms: i64,
    allowed: Option<&HashSet<String>>,
    config: &crate::state::GatewayConfig,
    tried: &HashSet<String>,
) -> &'static str {
    if tried.contains(uid) {
        return "already_tried_or_verify_pending";
    }
    if pool.is_excluded(uid) {
        return "excluded";
    }
    if !allowed.map(|set| set.contains(uid)).unwrap_or(true) {
        return "key_scope";
    }
    let Some(entry) = pool.get(uid) else {
        return "missing_from_pool";
    };
    if !entry.present_in_store() {
        return "credential_missing";
    }
    if !entry.healthy(now_ms) {
        return "account_cooldown_or_disabled";
    }
    if !entry.healthy_for_request(now_ms, model) {
        return "model_cooldown";
    }
    let limit = match entry.realm() {
        Some(RealmTag::Global) if config.pool.max_in_flight_global > 0 => {
            config.pool.max_in_flight_global
        }
        _ => config.pool.max_in_flight,
    };
    if limit > 0 && entry.in_flight_now(now_ms) >= limit {
        return "in_flight_full";
    }
    "usable"
}
fn sticky_key_of(request: &RelayRequest) -> Option<String> {
    sticky_key_for(
        request.region,
        &request.model,
        request.conversation_id.as_deref(),
    )
}

/// [`sticky_key_of`] 的**路由层可用**版本（issue #129）。
///
/// 流中途失败的治理（解绑粘性）发生在 `StreamErrorSink` 里 —— 那是个后台任务，
/// 拿不到 `RelayRequest`。三条路由本来就有 `(region, model, conversation_id)`，
/// 直接用同一份推导即可；**不得**在别处另写一套拼键规则（键一不一致，
/// 解绑就静默失效，表现为「重试还是撞同一个号」）。
pub fn sticky_key_for(
    region: Region,
    model: &str,
    conversation_id: Option<&str>,
) -> Option<String> {
    conversation_id
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| sticky::sticky_key(region.as_str(), model, value))
}

#[allow(clippy::too_many_arguments)]
// 同上：扁平签名与调用点一一对应，更好读。
async fn select_account(
    state: &GatewayState,
    region: Region,
    model: &str,
    realm: RealmTag,
    tried: &HashSet<String>,
    now_ms: i64,
    attempt: usize,
    sticky_uid: Option<&str>,
    allowed: Option<&HashSet<String>>,
    owner: &str,
) -> Option<Value> {
    // 偏好与策略**都来自同一个枚举** `AccountStrategy`，因此这里一次算清：
    // - `Pinned`    ⇒ 加权选号 + 偏好 uid（指定是偏好，不是约束）；
    // - `MaxCredits`⇒ 候选内按积分择优（**粘性不参与**：否则「按积分择优」会被粘性绑架成
    //                 「总落在同一个号上」，用户看到的又是假开关）；
    // - `Random`    ⇒ 候选内均匀抽签（同上，粘性不参与）；
    // - `Sequential`⇒ 粘住当前号、不可用才换（**粘性天然重复，故不参与**：它自己就是
    //                 「会话级粘性」的账号级版本，再叠一层只会让换号多绕一步）；
    // - `Current`   ⇒ 加权选号 + 粘性（粘性是自动择优的子优化）。
    let strategy = state.strategy_for(region).await;
    // `soft` = 这个偏好来自**会话粘性**（优化），不是用户显式「指定账号」（约束的软版本）。
    // 两者判据不同（issue #286 S2）：粘性必须能被「显著更临期」的候选打破 —— 否则
    // 六因子权重（含 `expiry_urgency_weight`）一辈子不参与，临期额度会放到过期。
    let (mode, preferred, soft) = match &strategy {
        AccountStrategy::Pinned { account_id } if !account_id.is_empty() => {
            (PickMode::Weighted, Some(account_id.as_str()), false)
        }
        AccountStrategy::MaxCredits => (PickMode::MaxCredits, None, false),
        AccountStrategy::Random => (PickMode::Random, None, false),
        AccountStrategy::Sequential => (PickMode::Sequential, None, false),
        _ => (PickMode::Weighted, sticky_uid, sticky_uid.is_some()),
    };

    // 账号删除后池条目仍在（`sync_accounts` 增量 upsert），而 `find_account_for`
    // 只查账号库 ⇒ 选中它取不到凭据。**主防线**是池内的 `present_in_store` 标记
    // （`sync_accounts` 维护、`pick` 直接跳过，见 `PoolEntry::present_in_store`）；
    // 这里的逐个验证是**兜底**：同步与取凭据之间仍可能有一条被删掉的号，
    // 无凭据的记入 `skipped` 后重选，绝不让一条脏数据拖死整轮。
    let mut skipped: HashSet<String> = tried.clone();
    {
        let pool = state.pool.read().await;
        for entry in pool.entries() {
            if crate::risk_controls::account_blocked(
                &state.risk_store,
                "workbuddy",
                region.as_str(),
                &entry.uid,
                now_ms.max(0) as u64,
            ) {
                skipped.insert(entry.uid.clone());
            }
        }
    }
    let pool_empty = state.pool.read().await.is_empty();
    if !pool_empty {
        loop {
            let picked_uid = {
                let mut pool = state.pool.write().await;
                let seed = (now_ms as u64)
                    .wrapping_mul(31)
                    .wrapping_add(attempt as u64)
                    .wrapping_add(skipped.len() as u64)
                    .wrapping_add(0x9E37_79B9_7F4A_7C15);
                // 偏好不可用时由 `pick_with_preference` 自行回落到自动择优；
                // 排除项由池自己持有（`sync_exclusions`），无需在这里传。
                //
                // ★ issue #286 S2：粘性走 `pick_account_sticky`（软偏好）—— 另一个可用号
                //   显著更临期时放弃粘性，让六因子权重（含到期紧迫度）真正参与；
                //   显式「指定账号」仍走硬偏好，不被任何权重推翻。
                if soft {
                    pool.pick_account_sticky(
                        now_ms,
                        Some(realm),
                        model,
                        &skipped,
                        mode,
                        seed,
                        preferred,
                        allowed,
                        owner,
                    )
                } else {
                    pool.pick_account(
                        now_ms,
                        Some(realm),
                        model,
                        &skipped,
                        mode,
                        seed,
                        preferred,
                        allowed,
                        owner,
                    )
                }
            };
            let Some(uid) = picked_uid else { break };
            if let Some(account_value) = account::find_account_for(region, &uid) {
                return Some(account_value);
            }
            skipped.insert(uid);
        }
    }

    // ★★ 池里**有账号**但选不出来 ⇒ **不再回落策略**（2026-10-17，本 bug 的第三根因）。
    //
    // 旧行为：回落到 `AccountSelector`（默认 `Current` = 读桌面端认证文件 = 客户端当前登录的号），
    // 而该回落**只判 `tried`**，不看模型级冷却 / 熔断 / 在途 —— 于是把池刚刚判定为
    // 「不可用」的账号又交回来，下一轮再撞同一堵墙，用户看到的是
    // 「明明有别的号可用，请求却一直失败，而且看起来根本没换号」。
    //
    // 现在：池非空就**只信池**，给不出就返回 `None`，由调用方给出带明细的
    // `no_credential`（几个号、几个被排除 / 冷却 / 限流）。
    if !pool_empty {
        return None;
    }

    // 回落：策略模块（**仅当池为空**时才走到这里）。
    //
    // 池为空意味着「账号库里一个带 uid 的账号都没有」（`sync_accounts` 会跳过没有 uid 的记录），
    // 此时才真的可能是「没登录 / 没导入」，也正是回落策略能派上用场的场景。
    let selector = AccountSelector;
    match selector.select(region, &strategy).await {
        Ok(account_value) => {
            let uid = account::get_str(&account_value, "uid").unwrap_or_default();
            // 已排除的账号**绝不能**从这里漏回来（否则「排除」只是个好看的开关）。
            if !uid.is_empty() && state.pool.read().await.is_excluded(&uid) {
                return None;
            }
            if crate::risk_controls::account_blocked(
                &state.risk_store,
                "workbuddy",
                region.as_str(),
                &uid,
                now_ms.max(0) as u64,
            ) {
                return None;
            }
            // 池已试过的账号不再重复选择（否则会立刻二次失败）。
            if !uid.is_empty() && tried.contains(&uid) {
                None
            } else {
                Some(account_value)
            }
        }
        Err(_) => None,
    }
}

/// 池快照 → `no_credential` 的具体原因（**唯一判据**）。
///
/// `total == 0` ⇒ 该区域在账号库里一个号都没有（空库，或库里的账号都没有 `uid` 而被
/// `sync_accounts` 跳过，或池里只剩「账号已删除」的残留条目 —— 它们不计入 `total`，
/// 见 `PoolEntry::present_in_store`）。否则是「有号，但一个都不可用」—— 这两种处境的可行动
/// 指引完全不同（见 [`NoCredentialCause`]）。
///
/// 刻意用 `total` 而不是「`available == 0`」：后者只说「不可用」，前者才能区分
/// 「一个号都没有」与「有号但全不可用」，而正是这个区分决定了文案该不该让人去登录。
fn no_credential_cause_of(summary: &PoolSummary) -> NoCredentialCause {
    if summary.total == 0 {
        NoCredentialCause::StoreEmpty
    } else {
        NoCredentialCause::PoolExhausted {
            total: summary.total,
            disabled: summary.disabled,
            cooling: summary.cooling,
            zero_credits: summary.zero_credits,
            excluded: summary.excluded,
            in_flight_full: summary.in_flight_full,
            model_cooling: summary.model_cooling,
            needs_relogin: summary.needs_relogin,
        }
    }
}

/// 选号失败 → 对外错误（PR #41 新增的一层判定）。
///
/// **全部可用的号都只是「在途占满」**时回 [`GatewayError::PoolBusy`]（503）：
/// 凭据、余额、冷却都没问题，回 401 `no_credential` 会把客户端（和人）引去重新登录 ——
/// 而这件事**只需要等几秒**。
///
/// 其余情形仍归 `no_credential`（401），但计数里必须带上「在途已满」，
/// 否则「N 个号、0 禁用、0 冷却、0 零余额、0 排除」与「0 个可用」自相矛盾。
///
/// ## 与 `excluded` 的关系（本地 main 的第七态，PR 原本没有）
///
/// 被排除的号**不参与** 503 判定：它不是「健康但忙」，而是「用户不让用」。
/// 所以条件是「非排除的号全都健康且都在途满」——
/// `available > 0 && in_flight_full == available && total == available + excluded`，
/// 一旦有禁用/冷却/零余额混进来就退回 401（此时「去账号池看逐号原因」才是有效指引）。
/// `scoped` 是**名单口径**的同一份快照（issue #76；白名单未生效时为 `None`）。
///
/// 有它时**一切判定按它来**：白名单用户看到的数字必须是他**允许用的那几个号**
/// 的状态。用全池口径会告诉他「12 个号都不可用」，把他推去修一堆本来就不许用的
/// 账号 —— 而真正的解是放宽名单或恢复名单里那几个。
fn pool_unavailable_error(
    region: Region,
    summary: &PoolSummary,
    scoped: Option<&PoolSummary>,
) -> GatewayError {
    let effective = scoped.unwrap_or(summary);
    let only_excluded_are_absent = effective.available + effective.excluded == effective.total;
    let all_usable_are_in_flight_full =
        effective.available > 0 && effective.in_flight_full == effective.available;
    if only_excluded_are_absent && all_usable_are_in_flight_full {
        return GatewayError::PoolBusy {
            region,
            total: effective.total,
        };
    }
    let cause = match scoped {
        Some(scoped) => scope_empty_cause(summary.total, scoped),
        None => no_credential_cause_of(summary),
    };
    GatewayError::NoCredential { region, cause }
}

/// 名单口径快照 → [`NoCredentialCause::ScopeEmpty`]（issue #76）。
///
/// `pool_total` 取自**全池**快照，只用来表达「名单覆盖了 12 个中的 2 个」；
/// 其余计数一律名单口径（与 `no_credential_cause_of` 同源，只是换了分母）。
fn scope_empty_cause(pool_total: usize, scoped: &PoolSummary) -> NoCredentialCause {
    NoCredentialCause::ScopeEmpty {
        pool_total,
        allowed: scoped.total,
        disabled: scoped.disabled,
        cooling: scoped.cooling,
        zero_credits: scoped.zero_credits,
        excluded: scoped.excluded,
        in_flight_full: scoped.in_flight_full,
        model_cooling: scoped.model_cooling,
        needs_relogin: scoped.needs_relogin,
    }
}

/// 把 `Region` 映射为池的域标记。
pub fn realm_of(region: Region) -> RealmTag {
    match region {
        Region::Cn => RealmTag::Cn,
        Region::Global => RealmTag::Global,
    }
}

/// 回填实测用量到账本（拿到 `usage` 之后调用）。
///
/// 账本是「免费/便宜的账号优先」的依据，只在拿到真实 token 数时才写入——
/// 宁可不写，也不要写 0 成本样本把好账号误标成免费。
#[allow(clippy::too_many_arguments)]
/// 缓存感知会话亲和（移植 magpie `affinity.go`）：响应带缓存命中时延长该会话的粘性绑定。
///
/// 没有缓存命中 / 没有会话键 / 绑定 uid 不匹配时不动；调用点在拿到 usage 的结束回调里，
/// 失败忽略（粘性是优化，绝不能影响响应返回）。
pub async fn note_sticky_cache_hit(
    state: &crate::state::GatewayState,
    sticky_key: Option<&str>,
    uid: &str,
    cached_tokens: Option<u64>,
) {
    if cached_tokens.unwrap_or(0) == 0 {
        return;
    }
    let Some(key) = sticky_key else {
        return;
    };
    state
        .sticky
        .write()
        .await
        .note_cache_hit(key, uid, buddy_switch_core::modules::config::now_ms());
}

pub async fn record_ledger(
    state: &GatewayState,
    uid: &str,
    model: &str,
    credit: f64,
    prompt: u64,
    completion: u64,
    cached: u64,
    // ★ issue #76：非流式路径的按密钥 token 记账（流式走 `stream_sinks` 的 KeyUsageSink）。
    key: Option<&crate::apikey::KeyActor>,
) {
    let now_ms = timeutil::now_ms();
    let tokens = prompt.saturating_add(completion) as i64;
    if let Some(actor) = key {
        // `record_tokens` 内部已判 `total == 0` 跳过（不写 0 样本）。
        if tokens > 0 {
            actor.record_tokens(tokens as u64, now_ms);
        }
        // C4 · 按价格表把 input / output / cached 三类 token 都折算成美元，计入这把
        // Key 的日 / 月预算账（cached 用上游 `cachedTokens` 口径，不与 input 重复计费）。
        let usd = state.prices.cost_usd(model, prompt, completion, cached);
        if usd > 0.0 {
            state.budget_record_cost(&actor.key_id, usd);
        }
    }
    if uid.is_empty() {
        return;
    }
    state
        .pool
        .write()
        .await
        .record_ledger(uid, model, credit, tokens, now_ms);
}

/// 从上游 usage 拆出 `(prompt, completion, cached)`；缺失按 0。
///
/// `cached` 走 `usage_tap::cached_tokens_from_usage` 的多别名口径；它是 input 的子集，
/// 价格表内部按 `cached.min(input)` 去重，调用方不要把 cached 再加进 prompt。
pub fn usage_split(usage: Option<&Value>) -> (u64, u64, u64) {
    let Some(usage) = usage else {
        return (0, 0, 0);
    };
    let prompt = usage
        .get("prompt_tokens")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .max(0) as u64;
    let completion = usage
        .get("completion_tokens")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .max(0) as u64;
    let cached = crate::protocol::usage_tap::cached_tokens_from_usage(usage).unwrap_or(0);
    (prompt, completion, cached)
}

/// 从聚合后的 usage 字段提取 `(credit, token 总数)`。
pub fn usage_of(usage: Option<&Value>) -> (f64, i64) {
    let Some(usage) = usage else {
        return (0.0, 0);
    };
    let credit = usage.get("credit").and_then(Value::as_f64).unwrap_or(0.0);
    let prompt = usage
        .get("prompt_tokens")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let completion = usage
        .get("completion_tokens")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    (credit, prompt.max(0) + completion.max(0))
}

/// 构造出站改写所需的元信息。
pub fn outbound_meta(uid_hint: &str, conversation_id: Option<&str>) -> OutboundMeta {
    OutboundMeta {
        uid: uid_hint.to_string(),
        conversation_id: conversation_id.map(str::to_string),
    }
}

/// 便捷函数：读降级门并执行出站改写，同时解析本轮会话主键。
#[allow(clippy::too_many_arguments)]
pub async fn prepare_body(
    state: &GatewayState,
    region: Region,
    raw_body: &str,
    uid_hint: &str,
    conversation_id: Option<&str>,
    turn_key: Option<&str>,
    inbound_request_id: Option<&str>,
) -> PreparedBody {
    let now_ms = timeutil::now_ms();
    let degraded = state.degrade_active(now_ms).await;
    let options = state.outbound_options().await;
    let meta = outbound_meta(uid_hint, conversation_id);
    let config = state.config_snapshot().await;

    let prepared = outbound::prepare_outbound_body_report(
        region,
        raw_body,
        &options,
        &meta,
        degraded,
        Some(&config.model_efforts),
    );

    let request_id =
        session_headers::resolve_conversation_request_id(inbound_request_id, None, turn_key);
    PreparedBody {
        body: prepared.body,
        conversation_request_id: request_id,
        sanitized: prepared.sanitized,
    }
}

/// 出站改写结果：请求体 + 会话轮主键 + 脱敏诊断位。
pub struct PreparedBody {
    /// 发往上游的请求体。
    pub body: String,
    /// 会话轮主键（轮内复用）。
    pub conversation_request_id: String,
    /// 本轮是否改写过黑名单指纹（透传给 [`RelayRequest::sanitized`]）。
    pub sanitized: bool,
}

/// 触发降级期（内容拦截时调用）。
pub async fn trip_degrade(state: &GatewayState) -> bool {
    state.trip_degrade(timeutil::now_ms()).await
}

/// 当前是否处于降级期。
pub async fn degrade_gate(state: &GatewayState) -> DegradeGate {
    state.degrade.read().await.clone()
}

/// 判断是否为渠道校验拦截（400 + conversation id missing / channel verification / 渠道校验）。
///
/// 上游对内容审核与渠道校验回同一个 HTTP 400 + code: 11128，但两者处置截然不同：
/// - 内容审核（blocked by security policy 等）：属于提示词风控，走降级重试；
/// - 渠道校验（conversation id missing / 渠道校验）：属于客户端请求头族不齐或渠道未认证，
///   重试换号或降级提示词毫无意义，换多少次都是同一套头，白耗账号配额。
pub fn is_channel_invalid(message: &str) -> bool {
    let lower = message.to_lowercase();
    lower.contains("conversation id missing")
        || lower.contains("channel verification")
        || message.contains("渠道校验")
        || lower.contains("unapproved channel")
}

/// 判断是否为「内容拦截」类失败（用于决定是否启用降级重试）。
pub fn is_content_blocked(status: u16, message: &str) -> bool {
    // 渠道校验先排除：虽同为 11128，但绝不能走降级重试链
    if is_channel_invalid(message) {
        return false;
    }
    if status == 400 && (message.contains("11128") || message.contains("content_blocked")) {
        return true;
    }
    message.contains("content policy") || message.contains("内容审核")
}

/// 决定**是否启用降级重试**（换中性提示词自救一次）的唯一判据。
///
/// 上游对两类失败回**完全相同**的报错（400 + `11-128` + `unapproved channel`）：
///
/// | 成因 | 触发条件 | 换提示词是否有用 |
/// |:--|:--|:--|
/// | 渠道校验 | 请求头族不齐 / 渠道未认证 | 无用，只会白耗一次配额 |
/// | 内容前缀拦截 | system 偏移 0 命中黑名单字面串 | **有用** |
///
/// 两者靠 `message` 分不开（字面一致），所以用网关自己掌握的事实来分：
/// `sanitized` = 本轮出站改写**确实动过**黑名单指纹。动过却仍被判渠道校验
/// ⇒ 成因在请求体而非请求头 ⇒ 降级重试有意义（issue #67 方案 B2）。
///
/// 为什么不把 `11-128` 判定提前（方案 A）：那会让真正的渠道校验也进降级链，
/// 回退 [`is_content_blocked`] 已固化的正确判断，还会把一次误判放大成
/// 「当天所有 passthrough 请求都被换成中性提示词」。
pub fn should_degrade_retry(status: u16, message: &str, sanitized: bool) -> bool {
    is_content_blocked(status, message)
        || (status == 400 && sanitized && is_channel_invalid(message))
}

/// 账号池的用量回报接收方（流式路径专用）。
///
/// 它是在**同步**上下文（`Stream::poll_next`）里被调用的，因此只能用 `try_write`：
/// 拿不到写锁就跳过本次样本。宁可少记一个样本，也**不能阻塞流式响应**。
struct PoolUsageSink {
    pool: std::sync::Arc<tokio::sync::RwLock<crate::pool::Pool>>,
    uid: String,
    model: String,
}

impl crate::protocol::usage_tap::UsageSink for PoolUsageSink {
    fn finish(&self, usage: Option<crate::protocol::usage_tap::UsageReport>) {
        // ★ 与日志类 sink **相反**：只在拿到真实用量时记账本。
        //   写一个 0 成本样本会把账号误标成「免费」，比没有样本更糟。
        let Some(usage) = usage else {
            return;
        };
        let Ok(mut pool) = self.pool.try_write() else {
            return;
        };
        pool.record_ledger(
            &self.uid,
            &self.model,
            usage.credit,
            usage.total_tokens(),
            timeutil::now_ms(),
        );
    }
}

/// 为当前命中账号构造流式用量回报接收方；uid 为空时返回 `None`（无账号可归因）。
///
/// 流式与非流式两条路径**必须**都能回填账本——否则「账本择优」在客户端默认的
/// 流式模式下等于未启用（详见 `protocol::usage_tap` 的模块文档）。
pub fn pool_usage_sink(
    state: &GatewayState,
    uid: &str,
    model: &str,
) -> Option<std::sync::Arc<dyn crate::protocol::usage_tap::UsageSink>> {
    if uid.is_empty() {
        return None;
    }
    Some(std::sync::Arc::new(PoolUsageSink {
        pool: state.pool.clone(),
        uid: uid.to_string(),
        model: model.to_string(),
    }))
}

/// 按密钥的 token 记账 sink（issue #76）。
///
/// 与 [`PoolUsageSink`] 同一性质：**账本类** ⇒ `usage == None` 时**跳过**
/// （写一个 0 会污染「本周期已用」，让配额提前或延后触发，比不记更糟）。
///
/// ★ 只记 token 口径：请求数在 `relay` 入口（进入网关后）就记了 ——
///   两条路径记两件事，互不重叠（账本里两个口径也各自独立，见 `key_usage`）。
struct KeyUsageSink {
    usage: std::sync::Arc<crate::key_usage::KeyUsageStore>,
    key_id: String,
    period: crate::apikey::QuotaPeriod,
}

impl crate::protocol::usage_tap::UsageSink for KeyUsageSink {
    fn finish(&self, report: Option<crate::protocol::usage_tap::UsageReport>) {
        // ★ 账本类 sink：拿不到用量就**跳过**（不写 0 样本）。
        let Some(report) = report else { return };
        let tokens = report.total_tokens();
        if tokens <= 0 {
            return;
        }
        self.usage.record_tokens(
            &self.key_id,
            tokens as u64,
            self.period,
            crate::timeutil::now_ms(),
        );
    }
}

/// 流式路径的 sink 组合：**请求日志**（必写）+ **成本账本**（有真实用量才写）
/// + **按密钥用量**（issue #76；有真实用量才写）。
///
/// ## 为什么日志也走 sink（而不是在路由里就地写）
///
/// 流式响应的 `usage` 只在 SSE 末帧才到达，而日志条目此前在响应返回前就落盘 ⇒
/// token 只能写死 0（2026-10-14 实测本机 200/200 条全 0）。⇒ 日志改挂到**流结束回调**
/// （[`crate::logging::StreamingLogSink`]），与账本共用同一个结束点。
///
/// 三条 WB 路由（`chat` / `messages` / `responses`）的流式分支**必须都走这里** ——
/// 各自拼一份就会出现「修了两条、漏了一条」。
///
/// `meta` 的 token / 耗时字段是**占位**，由 sink 在流结束时覆盖。
#[allow(clippy::too_many_arguments)]
pub(crate) fn stream_sinks(
    state: &GatewayState,
    meta: crate::logging::RequestMeta,
    started: std::time::Instant,
    uid: &str,
    model: &str,
    // ★ issue #76：调用方的 `KeyActor`（`None` = 无 Key 的调用 ⇒ 不记按密钥用量）。
    //   用 actor 而不是具体 Key 类型：统一网关的 Key 是第四套台账，也能带进来。
    key: Option<&crate::apikey::KeyActor>,
    // ★ issue #129：流中途失败信号（日志据此写真实状态码而非恒 200）。
    failure: Option<std::sync::Arc<crate::failover::StreamFailure>>,
    // 流式逐 chunk 累计统计；`None` = 未接入（响应字节 / 事件 / 分块回填 0）。
    stats: Option<&std::sync::Arc<crate::logging::SharedStreamStats>>,
) -> Vec<std::sync::Arc<dyn crate::protocol::usage_tap::UsageSink>> {
    let mut sinks: Vec<std::sync::Arc<dyn crate::protocol::usage_tap::UsageSink>> =
        vec![std::sync::Arc::new(
            crate::logging::StreamingLogSink::new(state.log.clone(), meta, started)
                .with_failure(failure)
                .with_stats(stats.cloned()),
        )];
    if let Some(ledger) = pool_usage_sink(state, uid, model) {
        sinks.push(ledger);
    }
    if let Some(actor) = key {
        sinks.push(std::sync::Arc::new(KeyUsageSink {
            usage: actor.usage.clone(),
            key_id: actor.key_id.clone(),
            period: actor.policy.quota_period,
        }));
    }
    sinks
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// 刷新拿到**新** token ⇒ 值得重试同一账号（这是「401 先刷新再换号」的全部价值）。
    #[test]
    fn refresh_outcome_accepts_a_changed_token() {
        let fresh = json!({ "access_token": "tok-new-abcdef" });
        let detail = refresh_outcome("tok-old-111111", &fresh).expect("换到新 token 应可重试");
        assert!(detail.contains("cdef"), "要回显末四位便于对照：{detail}");
    }

    /// 阳性对照的反面：**同一个 token** 不能算刷新成功。
    ///
    /// 这条是本次改动的核心防线——若把「返回了账号」当成成功，重试会用同一个坏
    /// token 再打一次，等于把一次失败变成两次（Agent2API 的 `refresh_flight`
    /// 就踩过这个坑）。
    #[test]
    fn refresh_outcome_rejects_an_unchanged_token() {
        let fresh = json!({ "access_token": "tok-same" });
        let error = refresh_outcome("tok-same", &fresh).expect_err("同一个 token 不算刷新成功");
        assert!(error.contains("同一个"), "{error}");
    }

    /// 凭据真坏了（`needs_relogin`）要如实上报原因，而不是当成暂时性失败。
    #[test]
    fn refresh_outcome_reports_relogin_required() {
        let fresh = json!({
            "access_token": "tok-new",
            "needs_relogin": true,
            "needs_relogin_reason": "refresh token 已失效",
        });
        let error = refresh_outcome("tok-old", &fresh).expect_err("需要重新登录时不可重试");
        assert_eq!(error, "refresh token 已失效");
    }

    /// 断网 / 5xx 属于暂时性失败：不能据此把账号判死，也不能拿来重试。
    #[test]
    fn refresh_outcome_reports_transient_failure() {
        let fresh = json!({
            "access_token": "tok-old",
            "refresh_transient_error": "刷新失败(code=-1): 网络错误",
        });
        let error = refresh_outcome("tok-old", &fresh).expect_err("暂时性失败不可重试");
        assert!(error.contains("暂时性"), "{error}");
    }

    /// 响应缺 access_token（既不是新值也不是旧值）同样不可重试。
    #[test]
    fn refresh_outcome_rejects_missing_token() {
        let error = refresh_outcome("tok-old", &json!({})).expect_err("缺 token 不可重试");
        assert!(error.contains("缺少"), "{error}");
    }

    #[test]
    fn session_route_diag_is_opt_in_and_llm_only() {
        let disabled = SessionRouteDiag::new(false, Some("conv-1"));
        assert!(!disabled.enabled, "Biz 请求不得启用会话路由诊断");
        assert_eq!(disabled.session_fp, None);
        assert_eq!(disabled.request_id, "");

        // 环境开关只在显式设为 "1" 时生效；这里只测纯门控函数，避免修改进程环境。
        assert!(!diagnostic_gate(false, Some("1")));
        assert!(!diagnostic_gate(true, Some("0")));
        assert!(diagnostic_gate(true, Some("1")));
    }

    #[test]
    fn diagnostic_fingerprint_is_stable_salted_and_does_not_emit_raw_value() {
        let raw = "short-uid";
        let first = diagnostic_fingerprint("account", raw);
        let second = diagnostic_fingerprint("account", raw);
        assert_eq!(first, second, "同一进程内必须可关联");
        assert_eq!(first.len(), 32, "128-bit 指纹应为 32 个十六进制字符");
        assert!(!first.contains(raw), "指纹不得包含原始 uid");
        assert_ne!(
            first,
            diagnostic_fingerprint("session", raw),
            "命名空间必须隔离"
        );
    }

    #[test]
    fn unavailable_reason_checks_tried_before_other_filters() {
        let config = crate::state::GatewayConfig::default();
        let mut pool = Pool::new(crate::pool::PoolConfig::default());
        pool.upsert("u1", Some(RealmTag::Cn), "");
        let mut tried = HashSet::new();
        tried.insert("u1".to_string());
        assert_eq!(
            unavailable_reason(
                &pool,
                "u1",
                "model",
                1_700_000_000_000,
                None,
                &config,
                &tried,
            ),
            "already_tried_or_verify_pending",
            "已试过（含验证票并入 tried）必须优先于健康检查"
        );
    }
    #[test]
    fn realm_mapping_covers_both_regions() {
        assert_eq!(realm_of(Region::Cn), RealmTag::Cn);
        assert_eq!(realm_of(Region::Global), RealmTag::Global);
    }

    /// 降级前的图片检测只认协议里的两个字段名。
    ///
    /// 用字符串匹配而不是解析整份 body（这段在每个候选跳上都要跑一遍），
    /// 所以必须钉住它**不误判** —— 把普通文案里的 "image" 当成图片输入，
    /// 会让纯文本请求被无谓地跳过一跳。
    #[test]
    fn wants_image_matches_only_protocol_fields() {
        assert!(wants_image(
            r#"{"messages":[{"content":[{"type":"image_url","image_url":{"url":"x"}}]}]}"#
        ));
        assert!(wants_image(
            r#"{"input":[{"type":"input_image","image_url":"x"}]}"#
        ));
        assert!(
            !wants_image(r#"{"messages":[{"content":"describe this image"}]}"#),
            "普通文案里的 image 不算图片输入"
        );
        assert!(!wants_image(r#"{"model":"m","messages":[]}"#));
    }

    /// ★ 池快照必须能区分「一个号都没有」与「有号但全不可用」。
    ///
    /// 这两者的可行动指引相反（去登录 / 别去登录），所以判据本身要能被测住。
    /// 阳性对照：把两个分支合并成同一个返回值 ⇒ 本用例必红。
    #[test]
    fn no_credential_cause_splits_empty_store_from_exhausted_pool() {
        assert_eq!(
            no_credential_cause_of(&PoolSummary::default()),
            NoCredentialCause::StoreEmpty,
            "池内该区域 0 条 ⇒ 「账号库为空」这一档"
        );

        let exhausted = PoolSummary {
            total: 5,
            available: 0,
            cooling: 2,
            disabled: 3,
            ..PoolSummary::default()
        };
        assert_eq!(
            no_credential_cause_of(&exhausted),
            NoCredentialCause::PoolExhausted {
                total: 5,
                disabled: 3,
                cooling: 2,
                excluded: 0,
                zero_credits: 0,
                in_flight_full: 0,
                model_cooling: 0,
                needs_relogin: 0,
            },
            "有号但全不可用 ⇒ 必须带上分类计数，不能退化成「未登录」"
        );
    }

    /// 账号全健康、但在途全占 ⇒ **503 `pool_busy`**，而不是 401。
    ///
    /// 阳性对照：去掉 `pool_unavailable_error` 里的 `PoolBusy` 分支 ⇒ 第一条断言必红。
    #[test]
    fn busy_pool_maps_to_503_not_401() {
        // ① 纯在途占满：凭据/余额/冷却全正常。
        let busy = PoolSummary {
            total: 1,
            available: 1,
            in_flight_full: 1,
            ..PoolSummary::default()
        };
        let error = pool_unavailable_error(Region::Global, &busy, None);
        assert_eq!(
            error.status(),
            503,
            "并发占满不是认证问题，回 401 会把客户端引去重新登录"
        );
        assert_eq!(error.type_name(), "pool_busy");
        assert!(
            error.message().contains("在途"),
            "文案必须点名在途额度，否则又变成「三个 0 却说 0 个可用」: {}",
            error.message()
        );

        // ② 混着禁用 ⇒ 仍归 401，但必须把「在途已满」列进计数（否则计数自相矛盾）。
        let mixed = PoolSummary {
            total: 2,
            available: 1,
            disabled: 1,
            in_flight_full: 1,
            ..PoolSummary::default()
        };
        let error = pool_unavailable_error(Region::Cn, &mixed, None);
        assert_eq!(
            error.status(),
            401,
            "有号被禁用时「去账号池看原因」才是有效指引"
        );
        assert!(
            error.message().contains("1 个在途已满"),
            "混合情形也要说出在途，否则计数仍然对不上: {}",
            error.message()
        );

        // ③ 排除 + 在途占满：排除不是「不健康」，剩下的号确实只是忙 ⇒ 仍是 503。
        let excluded_and_busy = PoolSummary {
            total: 2,
            available: 1,
            excluded: 1,
            in_flight_full: 1,
            ..PoolSummary::default()
        };
        assert_eq!(
            pool_unavailable_error(Region::Cn, &excluded_and_busy, None).status(),
            503,
            "排除项不该把「只是忙」降级成「未登录」"
        );

        // ④ 一个号都没有 ⇒ 绝对不能说「占满」，那是两码事。
        assert_eq!(
            pool_unavailable_error(Region::Cn, &PoolSummary::default(), None).status(),
            401,
            "空池必须仍然是 no_credential / StoreEmpty"
        );
    }

    /// issue #76：白名单生效 ⇒ 报**名单口径**的 `ScopeEmpty`，不是全池的 `PoolExhausted`。
    ///
    /// 阳性对照：去掉 `pool_unavailable_error` 里的 `scoped` 分支（退回全池口径）⇒
    /// 第一条断言必红。这条正是「白名单用户被告诉『12 个号都不可用』」的根。
    #[test]
    fn scoped_pool_reports_scope_empty_with_allowlist_counts() {
        // 全池 12 个号：10 个禁用 + 名单允许的那 2 个此刻都在冷却。
        let pool_wide = PoolSummary {
            total: 12,
            disabled: 10,
            cooling: 2,
            ..PoolSummary::default()
        };
        // 名单口径：只有那 2 个，全冷却。
        let scoped = PoolSummary {
            total: 2,
            cooling: 2,
            ..PoolSummary::default()
        };
        let error = pool_unavailable_error(Region::Cn, &pool_wide, Some(&scoped));
        match &error {
            GatewayError::NoCredential { cause, .. } => assert_eq!(
                *cause,
                NoCredentialCause::ScopeEmpty {
                    pool_total: 12,
                    allowed: 2,
                    disabled: 0,
                    cooling: 2,
                    zero_credits: 0,
                    excluded: 0,
                    in_flight_full: 0,
                    model_cooling: 0,
                    needs_relogin: 0,
                },
                "白名单生效时必须报名单口径，不能把全池 12 个号摆给用户"
            ),
            other => panic!("应为 no_credential，实际 {other:?}"),
        }
        // 状态码契约不变：仍是 401（`type_name` 恒 `no_credential`）。
        assert_eq!(error.status(), 401);

        // 名单覆盖 0 个（名单里的 uid 都不在本区域池）⇒ 同样 ScopeEmpty，allowed = 0。
        let error = pool_unavailable_error(Region::Cn, &pool_wide, Some(&PoolSummary::default()));
        assert!(
            matches!(
                error,
                GatewayError::NoCredential {
                    cause: NoCredentialCause::ScopeEmpty { allowed: 0, .. },
                    ..
                }
            ),
            "名单没覆盖本区域时要明说，而不是报「账号库为空」"
        );

        // 名单内全在途满 ⇒ 503 `pool_busy`（判定同样按名单口径，不是全池）。
        let busy_scoped = PoolSummary {
            total: 2,
            available: 2,
            in_flight_full: 2,
            ..PoolSummary::default()
        };
        assert_eq!(
            pool_unavailable_error(Region::Cn, &pool_wide, Some(&busy_scoped)).status(),
            503,
            "名单内只是并发占满 ⇒ 让客户端退避，别去改登录态"
        );
    }

    #[test]
    fn usage_extraction_handles_missing_and_partial_fields() {
        assert_eq!(usage_of(None), (0.0, 0));
        assert_eq!(usage_of(Some(&json!({}))), (0.0, 0));

        let usage = json!({"credit": 1.5, "prompt_tokens": 10, "completion_tokens": 5});
        assert_eq!(usage_of(Some(&usage)), (1.5, 15));

        // 只有 token 没有 credit
        let partial = json!({"prompt_tokens": 7, "completion_tokens": 3});
        assert_eq!(usage_of(Some(&partial)), (0.0, 10));

        // 负数被钳制，避免污染账本
        let negative = json!({"prompt_tokens": -5, "completion_tokens": 2});
        assert_eq!(usage_of(Some(&negative)), (0.0, 2));
    }

    #[test]
    fn usage_split_reads_prompt_completion_cached() {
        // 带 `prompt_tokens_details.cached_tokens`（OpenAI / DeepSeek 口径）。
        let usage = json!({
            "prompt_tokens": 100,
            "completion_tokens": 40,
            "prompt_tokens_details": { "cached_tokens": 64 },
        });
        let (prompt, completion, cached) = usage_split(Some(&usage));
        assert_eq!((prompt, completion, cached), (100, 40, 64));

        // 缺字段 / 空 usage 按 0；cached 是 input 子集，价格表内部去重，不重复计费。
        assert_eq!(usage_split(None), (0, 0, 0));
        assert_eq!(usage_split(Some(&json!({}))), (0, 0, 0));
    }

    #[tokio::test]
    async fn keepalive_emits_ping_on_silence_and_passthroughs_bytes() {
        use futures_util::StreamExt;
        use std::time::Duration;

        // 上游一直沉默：间隔到点后补发一帧注释心跳。
        let silent = futures_util::stream::pending::<Result<axum::body::Bytes, std::io::Error>>();
        let mut alive = keepalive_ping(silent, Duration::from_millis(10));
        let ping = alive.next().await.expect("沉默应补发心跳帧");
        assert_eq!(ping.unwrap().as_ref(), KEEPALIVE_PING_FRAME);

        // 上游有字节：原样透传，不插入心跳。
        let data = axum::body::Bytes::from("data: hello\n\n");
        let upstream =
            futures_util::stream::once(
                async move { Ok::<axum::body::Bytes, std::io::Error>(data) },
            );
        let mut passthrough = keepalive_ping(upstream, Duration::from_secs(30));
        let got = passthrough.next().await.expect("透传字节").unwrap();
        assert_eq!(got.as_ref(), b"data: hello\n\n");
    }

    #[test]
    fn content_blocked_detection_is_narrow() {
        assert!(is_content_blocked(400, "code=11128 blocked"));
        assert!(is_content_blocked(400, "content_blocked"));
        assert!(is_content_blocked(200, "内容审核未通过"));
        assert!(!is_content_blocked(400, "invalid request"));
        assert!(!is_content_blocked(429, "rate limited"));
        assert!(!is_content_blocked(500, "boom"));

        // 渠道校验拦截（同为 11128）不得被判为内容拦截
        assert!(!is_content_blocked(
            400,
            r#"{"code":11128,"msg":"conversation id missing"}"#
        ));
        assert!(!is_content_blocked(
            400,
            r#"{"code":11128,"displayTips":{"en":"This call failed channel verification"}}"#
        ));
        assert!(!is_content_blocked(
            400,
            r#"{"code":11128,"displayTips":{"zh":"这次调用没通过渠道校验，可能不是官方客户端发出的。"}}"#
        ));
        assert!(!is_content_blocked(400, "unapproved channel"));
        assert!(is_channel_invalid("conversation id missing"));
        assert!(is_channel_invalid("这次调用没通过渠道校验"));
    }

    /// issue #67 方案 B2：降级门的**成因判定**。
    ///
    /// 两条边界都必须守住：
    /// - 没改写过指纹的渠道校验 ⇒ **不**降级（既有正确行为，不许回退）；
    /// - 改写过指纹却仍被判渠道校验 ⇒ 成因在请求体 ⇒ **才**降级（本案新增）。
    ///
    /// 可证伪：删掉 `sanitized &&`（等价 issue §4.2 方案 A）⇒ 第 1 条断言红。
    #[test]
    fn degrade_retry_needs_evidence_from_the_body() {
        let channel =
            r#"{"code":11-128,"msg":"Illegal API invocation from an unapproved channel"}"#;
        assert!(
            !should_degrade_retry(400, channel, false),
            "纯渠道校验不得进降级链"
        );
        assert!(
            should_degrade_retry(400, channel, true),
            "改写过指纹却仍被拦 ⇒ 成因在请求体，降级重试才有意义"
        );

        // 非 400 一律不降级（不靠文案漂移兜底）。
        assert!(!should_degrade_retry(429, channel, true));
        assert!(!should_degrade_retry(500, channel, true));

        // 既有内容拦截判定逐条不变。
        assert!(should_degrade_retry(400, "code=11128 blocked", false));
        assert!(should_degrade_retry(200, "内容审核未通过", false));
        assert!(!should_degrade_retry(400, "invalid request", true));
    }

    #[test]
    fn outbound_meta_carries_uid_and_conversation() {
        let meta = outbound_meta("u1", Some("c1"));
        assert_eq!(meta.uid, "u1");
        assert_eq!(meta.conversation_id.as_deref(), Some("c1"));
        assert!(outbound_meta("u1", None).conversation_id.is_none());
    }

    // -----------------------------------------------------------------------
    // 会话粘性（B8 接线）
    // -----------------------------------------------------------------------

    fn relay_request(conversation_id: Option<&str>, model: &str, region: Region) -> RelayRequest {
        RelayRequest {
            openai_shape: false,
            region,
            // 既有测试全部针对 **LLM** 路径 ⇒ 行为必须与加 `kind` 之前**逐字相同**。
            kind: RelayKind::Llm,
            model: model.to_string(),
            prepared_body: String::new(),
            sanitized: false,
            conversation_request_id: "turn-1".to_string(),
            conversation_id: conversation_id.map(str::to_string),
            trace_id: None,
            // ★ issue #76：既有粘性测试都不带 Key ⇒ `None`（不判配额、不记账、不过滤）。
            key_policy: None,
            key_id: None,
            client: None,
        }
    }

    /// ★ **不破坏既有使用**：客户端没给会话 id（或只给空白）⇒ 粘性整段跳过。
    ///
    /// 这条最重要：绝大多数既有调用点不带 `metadata.conversation_id`，
    /// 它们的行为必须与接线前**逐字相同**（不查表、不绑定）。
    #[test]
    fn sticky_key_is_none_without_a_conversation_id() {
        assert_eq!(sticky_key_of(&relay_request(None, "m", Region::Cn)), None);
        assert_eq!(
            sticky_key_of(&relay_request(Some(""), "m", Region::Cn)),
            None,
            "空串不得当作有效会话 id"
        );
        assert_eq!(
            sticky_key_of(&relay_request(Some("   "), "m", Region::Cn)),
            None,
            "纯空白不得当作有效会话 id（前后空白也要 trim）"
        );
    }

    /// 有会话 id ⇒ 键含**区域与模型**。
    ///
    /// 模型必须进键：同一会话切模型时应允许落到各自最合适的账号，
    /// 否则「模型级限流只封锁该模型」的优势会被粘性抵消。
    #[test]
    fn sticky_key_carries_region_and_model() {
        let cn = sticky_key_of(&relay_request(Some("conv-1"), "hy4", Region::Cn)).unwrap();
        assert_eq!(cn, "cn|hy4|conv-1");
        assert_eq!(
            sticky_key_of(&relay_request(Some("conv-1"), "hy4", Region::Global)).unwrap(),
            "global|hy4|conv-1",
            "区域必须进键（CN/Global 账号库本就分家）"
        );
        assert_ne!(
            cn,
            sticky_key_of(&relay_request(Some("conv-1"), "other-model", Region::Cn)).unwrap(),
            "模型必须进键"
        );
        assert_eq!(
            sticky_key_of(&relay_request(Some("  conv-1  "), "hy4", Region::Cn)).unwrap(),
            "cn|hy4|conv-1",
            "会话 id 前后空白要 trim（否则同一会话会派生出两个键）"
        );
    }

    // ⚠️ 这里原本有两个用例守 `sticky_choice`（「粘性绝不导致失败」与「只探询被选中的
    // uid」）。该函数已**删除** —— 偏好判定统一交给 `pool::pick_with_preference`
    // （判据与自动选号同源，不再有第二套）。对应性质现在由 `pool/pick.rs` 的
    // `pick_with_preference` 系列用例与 `pool::tests::pick_account_honours_preferred_uid_and_falls_back`
    // 守住；Trae 侧另有 `trae::pool::preferred_uid_falls_back_when_unusable` 做行为级印证。

    /// ★ issue #297：上游 401/403 的**对外类别**必须是 401 `session_dead`。
    ///
    /// 改造前失败对象直接塞 `classify_upstream_error` 的原始 `kind`
    /// （`AuthRejected` 归在 `Client`）⇒ 对外 400 `client` ⇒ 客户端判为「不可重试」，
    /// 整轮会话直接中断；同一文件「200 但首帧即错误」的分支早就用了映射后的类别，
    /// 两条出口漂移。本用例钉住映射本身，防止再漂回去。
    #[test]
    fn upstream_auth_rejection_maps_to_401_not_400() {
        use crate::pool::UpstreamEvent;
        let error = GatewayError::Upstream {
            kind: upstream_kind_of(&UpstreamEvent::AuthRejected),
            status: 401,
            message: "unauthorized".to_string(),
            attempts: Vec::new(),
        };
        assert_eq!(
            error.status(),
            401,
            "401/403 必须回 401（凭据不可用），不能回 400（不可重试的客户端错误）"
        );
        assert_eq!(error.type_name(), "session_dead");

        // 阳性对照：真正的参数错误仍是 400 —— 别把「不可重试」一起改掉。
        let bad_request = GatewayError::Upstream {
            kind: upstream_kind_of(&UpstreamEvent::Client),
            status: 400,
            message: "bad request".to_string(),
            attempts: Vec::new(),
        };
        assert_eq!(bad_request.status(), 400);
    }

    /// 认证拒绝、封禁、限流和额度不足都必须停止当前请求，不能转交给另一个账号。
    #[test]
    fn terminal_account_outcomes_do_not_rotate_accounts() {
        use crate::pool::UpstreamEvent;
        assert!(!should_rotate(&UpstreamEvent::AuthRejected, 0));
        assert!(!should_rotate(&UpstreamEvent::AuthRejected, 5));
        assert!(!should_rotate(&UpstreamEvent::HardCredit, 0));
        assert!(!should_rotate(
            &UpstreamEvent::SoftRate {
                reset_at_ms: None,
                model_scoped: false
            },
            0
        ));
        // 对照：参数错（400/422）仍然不换号 —— 换号只是把同一份坏参数喂给下一个号。
        assert!(!should_rotate(&UpstreamEvent::Client, 0));
        assert!(
            describe_event(&UpstreamEvent::AuthRejected).contains("不换号"),
            "用户可见说明必须与终态策略一致"
        );
    }
}

/// **首帧窥探**的集成测试：起一个只应答一次的**真 HTTP 服务**，让 `peek_first_frame`
/// 面对真实的 `reqwest::Response`（这个类型没有公开构造入口，只能这么测）。
///
/// 服务端用 `std::net` + 阻塞线程实现：`tokio` 这边只开了 `net` 特性（没开 `io-util`），
/// 为了一个测试去加特性会把依赖面扩大；而「写死一段 HTTP 响应」正是阻塞 IO 最擅长的。
#[cfg(test)]
mod first_frame_tests {
    use super::*;
    use futures_util::StreamExt;

    /// 起一个只应答一次的 HTTP 服务，返回它的 URL。
    fn spawn_upstream(body: &'static str, content_type: &'static str) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1:0");
        let addr = listener.local_addr().expect("local_addr");
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            // 读掉请求头就够（我们只关心响应方向的字节）。
            let mut buf = [0u8; 4096];
            let _ = socket.read(&mut buf);
            let response = format!(
                "HTTP/1.1 200 OK\r\n\
                 Content-Type: {content_type}\r\n\
                 Content-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes());
            let _ = socket.flush();
        });
        format!("http://{addr}/")
    }

    async fn get(url: String) -> reqwest::Response {
        reqwest::Client::new().get(url).send().await.expect("send")
    }

    /// ★ 首帧即错误信封 ⇒ 必须判成失败，且**不**交出 prefix（调用方会丢弃该响应换号）。
    #[tokio::test]
    async fn first_frame_envelope_is_reported_as_error() {
        let url = spawn_upstream(
            "data: {\"code\":6004,\"msg\":\"rate limited\"}\n\n",
            "text/event-stream",
        );
        let response = get(url).await;
        let (_response, prefix, error) = peek_first_frame(response).await;

        let error = error.expect("首帧即错误必须被识别");
        assert_eq!(error.status, 429, "6004 ⇒ 429（模型级限流）");
        assert!(prefix.is_none(), "判定为错误时不得交出 prefix");
    }

    /// ★ 正常首帧 ⇒ 识别为「不是错误」，且 `prefix + 剩余流` 必须**逐字节还原**正文。
    ///
    /// 变异：让 `peek_first_frame` 丢掉 `prefix`（`(response, None, None)`）⇒ 本用例红
    /// —— 那正是「窥探一眼」最容易引入的破坏：客户端少收到一段字节。
    #[tokio::test]
    async fn normal_first_frame_is_preserved_verbatim() {
        const BODY: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n\
                            data: [DONE]\n\n";
        let url = spawn_upstream(BODY, "text/event-stream");
        let response = get(url).await;
        let (response, prefix, error) = peek_first_frame(response).await;
        assert!(error.is_none(), "正常帧不得被判成错误");

        let mut collected: Vec<u8> = Vec::new();
        if let Some(prefix) = prefix {
            collected.extend_from_slice(&prefix);
        }
        let mut stream = Box::pin(prefix_stream(None, response));
        while let Some(chunk) = stream.next().await {
            collected.extend_from_slice(&chunk.expect("chunk"));
        }
        assert_eq!(
            String::from_utf8_lossy(&collected),
            BODY,
            "peek 之后必须逐字节还原（多一个或少一个都是客户端可见的破坏）"
        );
    }

    /// 非流式 JSON 补全（有 `choices`）不得被判成错误 —— 误判会把好账号冷却掉。
    #[tokio::test]
    async fn json_completion_is_not_an_error() {
        const BODY: &str = r#"{"id":"x","choices":[{"index":0,"message":{"content":"ok"}}]}"#;
        let url = spawn_upstream(BODY, "application/json");
        let response = get(url).await;
        let (_response, _prefix, error) = peek_first_frame(response).await;
        assert!(error.is_none(), "有 choices 的 200 必定是成功");
    }

    /// 非流式路径的正文拼接：`body_text_with_prefix` 必须还原完整 JSON，
    /// 否则聚合器会把一条好好的补全解析成空。
    #[tokio::test]
    async fn body_text_with_prefix_reconstructs_the_payload() {
        const BODY: &str = r#"{"id":"y","choices":[{"index":0,"message":{"content":"hello"}}]}"#;
        let url = spawn_upstream(BODY, "application/json");
        let response = get(url).await;
        let (response, prefix, error) = peek_first_frame(response).await;
        assert!(error.is_none());

        let text = body_text_with_prefix(prefix, response).await;
        assert_eq!(text, BODY, "拼回来的正文必须与上游一字不差");
        assert!(text.contains("\"hello\""));
    }
}

/// **C5c 故障注入**：两条真实 socket 断连用例，证明上游中途断流 / 被 kill 时
/// 中继层拿到的是**明确、非空的失败错误**，而不是被吞成 200 或空成功。
///
/// 不新增依赖：`std::net::TcpListener` + 阻塞线程写死响应字节，`reqwest` 走真实
/// 连接（与 [`first_frame_tests`] 同一套范式）。
#[cfg(test)]
mod fault_injection_tests {
    use std::io::{Read, Write};

    /// 故障模式：① 头后断流（头已发、body 缺失）；② accept 后直接关闭（上游 kill）。
    enum BrokenMode {
        HeadersThenDrop,
        AcceptThenClose,
    }

    fn spawn_broken(mode: BrokenMode) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1:0");
        let addr = listener.local_addr().expect("local_addr");
        std::thread::spawn(move || {
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            match mode {
                BrokenMode::AcceptThenClose => {
                    // 握上手后立刻丢弃连接：模拟上游进程被杀 / 连接被重置。
                    drop(socket);
                }
                BrokenMode::HeadersThenDrop => {
                    // 读掉请求头（只关心响应方向），回一个完整 200 头，声明 100 字节
                    // body，随后不发任何 body 就断开 —— 流在中途被掐断。
                    let mut buf = [0u8; 4096];
                    let _ = socket.read(&mut buf);
                    let head = "HTTP/1.1 200 OK\r\n\
                               Content-Type: text/event-stream\r\n\
                               Content-Length: 100\r\n\
                               Connection: close\r\n\r\n";
                    let _ = socket.write_all(head.as_bytes());
                    let _ = socket.flush();
                    drop(socket);
                }
            }
        });
        format!("http://{addr}/")
    }

    /// 发请求并把「发送 / 读 body」任一阶段的失败归成 `Err`，统一取错误文案。
    async fn send_and_read(url: String) -> Result<String, reqwest::Error> {
        let response = reqwest::Client::new().get(url).send().await?;
        response.text().await
    }

    /// ① 完整 200 头之后中途断开、不发 body：必须识别成失败，错误文案非空，
    /// 不能当成一个空的 200 成功响应交给上游聚合。
    #[tokio::test]
    async fn headers_then_dropped_body_is_not_a_swallowed_success() {
        let url = spawn_broken(BrokenMode::HeadersThenDrop);
        let result = send_and_read(url).await;

        // 断流读取失败（UnexpectedEof / IncompleteBody 等）必须作为错误透出，
        // 而不是被当成「读完了」回一个空补全。
        let error = result.expect_err("头后断流必须返回明确错误，不得吞成 200/空成功");
        let message = error.to_string();
        assert!(
            !message.trim().is_empty(),
            "错误信息不能为空（断流原因被吞）"
        );
    }

    /// ② accept 后直接关闭连接（上游 kill / 连接重置）：握手阶段或读 body 阶段失败
    /// 都必须透出非空错误，不能静默成空成功。
    #[tokio::test]
    async fn accepted_then_closed_connection_surfaces_a_clear_error() {
        let url = spawn_broken(BrokenMode::AcceptThenClose);
        let result = send_and_read(url).await;

        // 连接被上游掐断（IncompleteMessage / 连接重置等）必须作为错误透出，
        // 不能静默成空成功。
        let error = result.expect_err("上游 kill 连接必须返回明确错误，不得吞成空成功");
        let message = error.to_string();
        assert!(
            !message.trim().is_empty(),
            "错误信息不能为空（连接重置原因被吞）"
        );
    }

    /// B：跨作用域 Ready 外层日志必须回填真实的响应字节 / SSE 事件 / 分块，不再恒 0。
    ///
    /// tap 只观测不改写：客户端收到的字节必须与原响应逐字节一致；守卫随 body 落盘后
    /// 只写一条外层日志，三项统计取实际快照。
    #[tokio::test]
    async fn attach_ready_log_records_real_body_stats_and_preserves_bytes() {
        use axum::body::Body;
        use axum::response::Response;
        use crate::logging::{RequestLog, RequestMeta};
        use buddy_switch_core::modules::region::Region;

        const BODY: &str = "data: {\"a\":1}\n\ndata: [DONE]\n\n";
        let dir = std::env::temp_dir().join(format!(
            "bs-ready-log-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let log = std::sync::Arc::new(RequestLog::new(dir.join("gateway_logs.json"), 50, false));

        let template = RequestMeta {
            endpoint: "/v1/chat/completions",
            method: "POST",
            region: Region::Cn,
            account: String::new(),
            account_uid: String::new(),
            key_id: None,
            key_scope: None,
            namespace: None,
            source_kind: None,
            model: "demo-model".to_string(),
            status: 200,
            latency_ms: 7,
            total_ms: 7,
            prompt_tokens: 0,
            completion_tokens: 0,
            cached_tokens: None,
            credit: 0.0,
            stream: true,
            error: None,
            attempts: Vec::new(),
            selection_reason: None,
            trace_id: None,
            request_bytes: 10,
            response_bytes: 0,
            sse_events: 0,
            stream_chunks: 0,
            socket_write_bytes: None,
            socket_write_scope: None,
        };

        let response =
            crate::routes::relay::attach_ready_log(Response::new(Body::from(BODY)), log.clone(), template);
        let body = response.into_body();
        let collected = axum::body::to_bytes(body, usize::MAX)
            .await
            .expect("tap 后的 body 必须可读完");
        assert_eq!(&collected[..], BODY.as_bytes(), "tap 不得改写或丢失正文字节");

        let entries = log.list();
        assert_eq!(entries.len(), 1, "守卫只写一条外层日志（幂等，不多不少）");
        let entry = &entries[0];
        assert_eq!(entry["responseBytes"], BODY.len() as u64, "响应字节必须真实");
        assert_eq!(entry["sseEvents"], 2, "两个 data 事件各计 1");
        assert_eq!(entry["streamChunks"], 1, "单帧 body 记 1 个分块");
        assert_eq!(entry["requestBytes"], 10, "请求体字节沿用模板，不被 tap 改写");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B：部分消费后提前 Drop（客户端断开）只回填**已产出**的帧，未拉取的帧不计；
    /// 守卫仍只写一条日志。
    ///
    /// 三帧各自独立成 chunk，只 poll 第一帧就丢弃剩余流：`responseBytes` 只含第一帧字节，
    /// `sseEvents` / `streamChunks` 与已产出部分对齐，后两帧既不计字节也不计事件。
    #[tokio::test]
    async fn attach_ready_log_partial_drop_counts_only_yielded_frames() {
        use axum::body::{Body, Bytes};
        use axum::response::Response;
        use crate::logging::{RequestLog, RequestMeta};
        use buddy_switch_core::modules::region::Region;
        use futures_util::StreamExt;

        const FRAMES: [&str; 3] = [
            "data: {\"a\":1}\n\n",
            "data: {\"b\":2}\n\n",
            "data: [DONE]\n\n",
        ];
        let dir = std::env::temp_dir().join(format!(
            "bs-ready-log-partial-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let log = std::sync::Arc::new(RequestLog::new(dir.join("gateway_logs.json"), 50, false));

        let template = RequestMeta {
            endpoint: "/v1/chat/completions",
            method: "POST",
            region: Region::Cn,
            account: String::new(),
            account_uid: String::new(),
            key_id: None,
            key_scope: None,
            namespace: None,
            source_kind: None,
            model: "demo-model".to_string(),
            status: 200,
            latency_ms: 7,
            total_ms: 7,
            prompt_tokens: 0,
            completion_tokens: 0,
            cached_tokens: None,
            credit: 0.0,
            stream: true,
            error: None,
            attempts: Vec::new(),
            selection_reason: None,
            trace_id: None,
            request_bytes: 10,
            response_bytes: 0,
            sse_events: 0,
            stream_chunks: 0,
            socket_write_bytes: None,
            socket_write_scope: None,
        };

        let inner = futures_util::stream::iter(FRAMES.iter().copied().map(
            |f| Ok::<Bytes, axum::Error>(Bytes::from(f)),
        ));
        let response =
            crate::routes::relay::attach_ready_log(Response::new(Body::from_stream(inner)), log.clone(), template);
        let mut stream = response.into_body().into_data_stream();
        let first = stream.next().await.expect("至少一帧");
        assert!(first.is_ok(), "首帧必须成功产出");
        // 丢弃剩余流（模拟客户端断开）：未 poll 的后两帧不得计入。
        drop(stream);

        let entries = log.list();
        assert_eq!(entries.len(), 1, "提前 Drop 仍只写一条外层日志");
        let entry = &entries[0];
        assert_eq!(
            entry["responseBytes"],
            FRAMES[0].len() as u64,
            "响应字节只计已产出的第一帧"
        );
        assert_eq!(entry["sseEvents"], 1, "第一帧含一个完整 data 事件");
        assert_eq!(entry["streamChunks"], 1, "只产出一个分块");
        assert_eq!(entry["requestBytes"], 10, "请求体字节沿用模板");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B：body 未被 poll 就 Drop（握手阶段断开）：三项 body 统计记 0，仍落一条日志、不丢统计。
    #[tokio::test]
    async fn attach_ready_log_drop_without_poll_records_zero_and_one_entry() {
        use axum::body::Body;
        use axum::response::Response;
        use crate::logging::{RequestLog, RequestMeta};
        use buddy_switch_core::modules::region::Region;

        const BODY: &str = "data: {\"a\":1}\n\ndata: [DONE]\n\n";
        let dir = std::env::temp_dir().join(format!(
            "bs-ready-log-zero-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let log = std::sync::Arc::new(RequestLog::new(dir.join("gateway_logs.json"), 50, false));

        let template = RequestMeta {
            endpoint: "/v1/chat/completions",
            method: "POST",
            region: Region::Cn,
            account: String::new(),
            account_uid: String::new(),
            key_id: None,
            key_scope: None,
            namespace: None,
            source_kind: None,
            model: "demo-model".to_string(),
            status: 200,
            latency_ms: 7,
            total_ms: 7,
            prompt_tokens: 0,
            completion_tokens: 0,
            cached_tokens: None,
            credit: 0.0,
            stream: true,
            error: None,
            attempts: Vec::new(),
            selection_reason: None,
            trace_id: None,
            request_bytes: 10,
            response_bytes: 0,
            sse_events: 0,
            stream_chunks: 0,
            socket_write_bytes: None,
            socket_write_scope: None,
        };

        let response =
            crate::routes::relay::attach_ready_log(Response::new(Body::from(BODY)), log.clone(), template);
        // 未 poll 任何帧直接丢弃 body。
        drop(response.into_body());

        let entries = log.list();
        assert_eq!(entries.len(), 1, "未消费也必须落一条日志");
        let entry = &entries[0];
        assert_eq!(entry["responseBytes"], 0, "未产出任何字节");
        assert_eq!(entry["sseEvents"], 0, "未产出任何事件");
        assert_eq!(entry["streamChunks"], 0, "未产出任何分块");
        assert_eq!(entry["requestBytes"], 10, "请求体字节沿用模板");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
