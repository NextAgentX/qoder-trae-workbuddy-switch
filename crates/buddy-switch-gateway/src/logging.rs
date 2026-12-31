//! 请求日志（**默认只记元数据**，可配置正文开关，保留 N 条；P1-1 / Q5）。
//!
//! ## 写入时机：流式请求**推迟到流结束**
//!
//! 非流式请求在 handler 里就地写日志（响应体已读全，用量已知）。
//! **流式请求不一样**：`usage` 只在 SSE 末帧才到达，而日志条目要在响应返回前写
//! —— 此前只能把 `promptTokens` / `completionTokens` **写死 0**（2026-10-14 实测本机
//! 200/200 条全为 0）。⇒ 改用 [`StreamingLogSink`]：日志挂在 `UsageTap` 的结束回调上，
//! 流结束时才落盘，此时用量已知。
//!
//! ## ⚠️ 两个耗时字段**语义不同，不得合并**（2026-10-15 收紧）
//!
//! [`StreamingLogSink`] 的第一版顺手把 `latencyMs` 也改成了「流结束时的总耗时」，
//! 结果日志页的耗时列凭空放大 **10~100 倍**（实测 p50 从数百 ms 变成 8.7 s、
//! p90 变成 204 s）—— 用户合理地读成了「网关变慢了」。**一个字段名不能承载两种
//! 语义**：那次改动本身没有引入任何真实延迟（`RequestLog::record` 实测 p50 ≈ 2 ms，
//! 且落盘只是从「请求开始前」挪到「流结束后」）。
//!
//! ⇒ 现在固定为：
//! - [`RequestMeta::latency_ms`]（`latencyMs`）= **上游首字节延迟**（TTFB），
//!   由 handler 在拿到响应头时就地填 —— 与本次改造**之前逐字同语义**，历史可比；
//! - [`RequestMeta::total_ms`]（`totalMs`）= **整次请求总耗时**，
//!   流式由 sink 在流结束时补齐（那是新增信息，不覆盖任何旧字段）。

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use chrono::{Local, TimeZone};
use serde_json::{json, Value};

use buddy_switch_core::modules::config as core_config;
use buddy_switch_core::modules::region::Region;
use buddy_switch_core::modules::usage_stats::events as usage_events;

use crate::protocol::usage_tap::{UsageReport, UsageSink};

/// 失败日志优先保留上游原因；未触达上游时使用本地错误文案。
/// 先脱敏再按 Unicode 字符截断到 4096 字符（含省略号），不接收请求正文或认证头。
pub(crate) fn request_failure_detail(
    upstream_message: &str,
    error: &crate::error::GatewayError,
) -> String {
    let message = if upstream_message.trim().is_empty() {
        error.message()
    } else {
        upstream_message.to_string()
    };
    let redacted = buddy_switch_core::modules::runtime_log::redact(&message);
    let mut chars = redacted.chars();
    let mut detail: String = chars.by_ref().take(4096).collect();
    if chars.next().is_some() {
        detail.pop();
        detail.push('…');
    }
    detail
}

/// 跨 chunk 的 SSE 事件计数缓冲解析器（按 **SSE 事件边界**计数，对齐 WHATWG 事件流）。
///
/// - 事件由**空行**（LF / CRLF）结束；一个事件可包含多行 `data:`，合并视为 **1 个事件**；
/// - 只有至少含一行 `data:` 的事件才计数；纯 `event` / `id` / `retry` 事件不计数；
/// - 注释行（`:` 开头，含 `: heartbeat` / keep-alive）忽略，且不结束当前事件；
/// - 兼容 LF / CRLF；一行被 TCP 拆到多个 chunk 时先拼回完整行再解析；
/// - 流结束 / 中断时 flush 未以空行收尾的尾事件（有 data 才 +1），`finish()` 幂等。
#[derive(Default)]
pub(crate) struct SseEventCounter {
    buffer: String,
    /// 当前尚未结束的事件是否已出现过 `data:` 字段。
    has_data: bool,
    events: u64,
}

impl SseEventCounter {
    /// 喂入一个 chunk（可在任意字节边界切开；非 UTF-8 字节按 lossy 替换，不影响行解析）。
    pub(crate) fn push(&mut self, chunk: &[u8]) {
        self.buffer.push_str(&String::from_utf8_lossy(chunk));
        while let Some(line_end) = self.buffer.find('\n') {
            let line: String = self.buffer.drain(..=line_end).collect();
            self.consume_line(line);
        }
    }

    /// 解析一条完整行（已去掉行尾换行；LF / CRLF 的 `\r` 在此剥离）。
    fn consume_line(&mut self, raw: String) {
        let without_nl = raw.strip_suffix('\n').unwrap_or(&raw);
        let line = without_nl.strip_suffix('\r').unwrap_or(without_nl);
        // SSE 规范：行首恰好一个空格 / 制表符去掉（续行 / 前导空白）。
        let line = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')).unwrap_or(line);
        // 空行：结束当前事件；有 data 才计数。
        if line.is_empty() {
            if self.has_data {
                self.events = self.events.saturating_add(1);
            }
            self.has_data = false;
            return;
        }
        // 注释行（`: ...`，允许前导空白）：忽略，不结束事件。
        if line.starts_with(':') {
            return;
        }
        // 字段名 = 第一个 ':' 之前的部分；无冒号时整行即字段名。仅关心 `data` 字段。
        let field = line.split(':').next().unwrap_or(line);
        if field == "data" {
            self.has_data = true;
        }
    }

    /// 流结束：flush 未以空行收尾的尾事件（有 data 才 +1），返回累计事件条数。
    /// 复位标志保证重复调用幂等（不会把同一残事件计两次）。
    ///
    /// 尾事件有两种形态：最后一条已喂入但尚未遇到换行的残行（留在 `buffer`），或最后一个
    /// 已解析事件尚未被空行闭合（`has_data` 仍为 true）。两者任一携带 data 才计 1。
    pub(crate) fn finish(&mut self) -> u64 {
        let tail = std::mem::take(&mut self.buffer);
        let tail_has_data = !tail.is_empty() && line_declares_data(&tail);
        if self.has_data || tail_has_data {
            self.events = self.events.saturating_add(1);
        }
        self.has_data = false;
        self.events
    }
}

/// 判断一条原始（未去换行）SSE 行是否声明了 `data` 字段（供 `finish` 检查残行）。
fn line_declares_data(raw: &str) -> bool {
    let line = raw
        .strip_suffix('\n')
        .map(|v| v.strip_suffix('\r').unwrap_or(v))
        .unwrap_or(raw);
    let line = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')).unwrap_or(line);
    let field = line.split(':').next().unwrap_or(line);
    field == "data"
}

/// 流式响应逐 chunk 的累计统计（响应字节 / SSE 事件 / chunk 数），跨流包装层与日志 sink 共享。
///
/// 流包装器在每个 chunk 上 [`SharedStreamStats::push_chunk`]；日志 sink 在流结束（含中途失败 /
/// 被丢弃）时 [`SharedStreamStats::snapshot`] 取值回填。
#[derive(Default)]
pub(crate) struct SharedStreamStats {
    response_bytes: AtomicU64,
    stream_chunks: AtomicU64,
    counter: Mutex<SseEventCounter>,
}

impl SharedStreamStats {
    /// 喂入一个响应 chunk：累计字节数、chunk 数，并把内容送进 SSE 行缓冲解析器。
    pub(crate) fn push_chunk(&self, chunk: &[u8]) {
        self.response_bytes
            .fetch_add(chunk.len() as u64, Ordering::Relaxed);
        self.stream_chunks.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut counter) = self.counter.lock() {
            counter.push(chunk);
        }
    }

    /// 流结束（含失败 / 丢弃）：flush 尾部残行，返回 `(response_bytes, sse_events, stream_chunks)`。
    pub(crate) fn snapshot(&self) -> (u64, u64, u64) {
        let events = self
            .counter
            .lock()
            .map(|mut counter| counter.finish())
            .unwrap_or(0);
        (
            self.response_bytes.load(Ordering::Relaxed),
            events,
            self.stream_chunks.load(Ordering::Relaxed),
        )
    }
}

/// 一次请求的元数据（不含 prompt/response 正文）。
#[derive(Debug, Clone)]
pub struct RequestMeta {
    pub endpoint: &'static str,
    pub method: &'static str,
    pub region: Region,
    /// 命中账号的**展示名**（可能重名 / 为空；仅供人读，不作身份）。
    pub account: String,
    /// 命中账号的 **uid**（写入时的**精确身份**，供 `token_daily` 精确 join）。
    pub account_uid: String,
    /// ★ 调用方的 API Key id（issue #76；`None` = 无 Key 的调用 / 老日志条目）。
    ///
    /// 这是「出了问题能定位是谁用掉的」的**唯一凭据** —— issue #76 的原始动机就是
    /// 「key 全是万能的，不知道谁用的」。同时是「按密钥看用量」的 join 键。
    pub key_id: Option<String>,
    /// ★ 这个 `key_id` 属于**哪套台账**（`"wb"` / `"trae"` / `"qoder"` / `"unified"`）。
    ///
    /// 统一网关把请求转发给产品线中继时，日志里记的是**网关那把 Key 的 id** ——
    /// 与产品线自己的 Key id 混在同一个字段。没有这个标签，产品线的「按密钥看用量」
    /// 会把网关的 Key 当成一把「已删除的本地 Key」（显示成短 id），用户永远对不上。
    pub key_scope: Option<&'static str>,
    /// ★ 统一入口来源观测字段：来源命名空间 / 来源类型（platform/external/upstream/provider）。
    /// 老日志条目没有这两个键，前端按缺省兼容。
    pub namespace: Option<String>,
    pub source_kind: Option<&'static str>,
    pub model: String,
    pub status: u16,
    /// **上游首字节延迟**（请求进入 → 上游响应头到达）。
    ///
    /// ⚠️ 这是 **TTFB，不是总耗时** —— 总耗时另见 [`Self::total_ms`]。两者混用会让
    /// 日志页的耗时列在流式场景下凭空放大（见模块头）。
    pub latency_ms: i64,
    /// **整次请求总耗时**（请求进入 → 流结束 / 响应体读完）。
    ///
    /// 流式路径由 [`StreamingLogSink`] 在流结束时补齐（`template` 里传 0 占位）；
    /// 非流式与失败路径就地填。
    pub total_ms: i64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    /// ★ issue #154：**命中上游前缀缓存的输入 token**（`usage` 里那几家的不同字段，
    /// 由 [`crate::protocol::usage_tap::extract_usage`] 归一）。
    ///
    /// 为什么进日志：命中率与**选号**强相关（缓存按账号分家），而此前日志只有
    /// promptTokens / completionTokens ⇒ 「命中率掉了」与「换号了」这两件事在日志里
    /// **无法 join**，只能靠客户端界面上的一个百分比去猜。
    /// `None` = 上游未返回缓存字段；`Some(0)` = 上游明确报告未命中。
    pub cached_tokens: Option<u64>,
    /// **上游上报的积分消耗**（`usage.credit`，与客户端 jsonl 的 `usage.credit` 同单位）。
    ///
    /// 为什么进日志：用量页的「积分」视图要按**来源**拆消耗（客户端 / 网关），
    /// 而 `token_daily` 的网关桶只有 token 没有 credit ⇒ 不落这一项，积分只能靠
    /// token 折算，那是估算不是账单。issue #63。
    ///
    /// `0.0` = 上游没带 credit（不是「免费」，是「不知道」）—— 与 token 写 0 同一诚实口径。
    pub credit: f64,
    pub stream: bool,
    /// 请求失败摘要：发流前的 HTTP / 本地失败，以及流中途被判定失败
    /// （`None` = 正常结束 / 老条目）。
    ///
    /// 为什么必须有：流式日志的 `status` 在模板里是硬编码的 `200`（上游响应头到达时
    /// 写日志那一刻还不可能知道后面会断流）。没有这个字段，一次「流中途账号故障」
    /// 在日志页会显示成**成功的 200 请求** —— 用户那边看起来一切正常，
    /// 网关的日志与统计却什么也看不见（故障被隐藏了，排查时无从下手）。
    ///
    /// 发流前失败优先保留上游原因；未触达上游时回退到本地错误文案，
    /// 经 [`request_failure_detail`] 脱敏并限长，不附加请求正文或认证头。
    /// 流中失败沿用 `crate::failover` 的内部摘要，保留上游真实原因，
    /// 便于与对外收敛的可重试文案区分。
    pub error: Option<String>,
    /// ★ 本轮的**换号链**：每次都记「试了谁、什么结果、为什么」。
    ///
    /// 为什么进日志：一次请求经历 A→B→C 三次换号后，此前日志只剩最后一条，
    /// 中间过程全丢 —— 用户报「总走同一个号」时只能猜。`attempts` 与错误信封里的
    /// 同名数组同源（`relay.rs` 的 `attempts`），但**成功请求也记**（信封只在失败时有）。
    ///
    /// 空数组 = 零换号（一次成功）。老日志条目没有这个键。
    pub attempts: Vec<Value>,
    /// ★ 选号**原因**：为什么选中这个号（`kept_session_account` / `initial_selection` …）。
    ///
    /// 仅在 `BUDDY_SWITCH_DIAG_SESSION_ROUTING=1` 时非空（见 `relay.rs` 的
    /// `SessionRouteDiag`）—— 默认关闭，避免给每条日志加字段。
    /// `None` = 未启用诊断 / 老条目。
    pub selection_reason: Option<String>,
    /// ★ 调用方 trace id（`x-trace-id` 头透传；`None` = 无头部 / 老条目）。
    ///
    /// 与路由决策台账（`route_decisions.jsonl`）按 `traceId` 对齐用：台账记的是选号
    /// 归因（为什么是这个号 / 排除了谁），日志行按这个键把决策附回来。
    pub trace_id: Option<String>,
    /// 请求体字节数（未读到 / 失败路径记 0；老条目缺键按 0 兼容）。
    pub request_bytes: u64,
    /// 响应体字节数（流式累计；未读到 / 失败路径记 0）。
    pub response_bytes: u64,
    /// SSE 事件条数（`data:` 帧计数；非流式记 0）。
    pub sse_events: u64,
    /// 流式分块数（收到的 chunk 条数；非流式记 0）。
    pub stream_chunks: u64,
    /// ★ 连接层**实际写入 socket 成功**的 wire bytes（响应头 + body 帧；R8）。
    ///
    /// 与 [`Self::response_bytes`]（body yield 口径）不同：这个数来自连接层 `AsyncWrite`
    /// 返回成功后的计数。`None` = 无连接上下文（`oneshot` 测试 / 不经自建监听入口的直接调用），
    /// 老条目缺键按兼容处理。
    pub socket_write_bytes: Option<u64>,
    /// ★ [`Self::socket_write_bytes`] 的归因边界：
    /// `"response"` = HTTP/1 按响应归因；`"connection"` = HTTP/2 按连接归因。
    /// `None` = 无连接上下文。
    pub socket_write_scope: Option<&'static str>,
}

impl RequestMeta {
    /// 序列化为日志条目。
    pub fn to_value(&self) -> Value {
        let mut value = json!({
            "ts": core_config::now_ms(),
            "endpoint": self.endpoint,
            "method": self.method,
            "region": self.region,
            "account": self.account,
            "accountUid": self.account_uid,
            "model": self.model,
            "status": self.status,
            "latencyMs": self.latency_ms,
            "totalMs": self.total_ms,
            "promptTokens": self.prompt_tokens,
            "completionTokens": self.completion_tokens,
            "cachedTokens": self.cached_tokens,
            "credit": self.credit,
            "stream": self.stream,
            // ★ issue #76：调用方的 Key id。**无 Key 时写 `null`**（不是省略这个键）——
            //   键集合固定，前端只需判 `keyId == null`；省略会让「有没有 key 维度」
            //   变成「键存不存在」+「值是不是空」两套判断。
            //   老日志条目（升级前写入）确实没有这个键 ⇒ 前端两种都要容忍。
            "keyId": self.key_id,
            // ★ 归属台账（`null` = 老条目 / 无 Key）。与 `keyId` **同生同空**。
            "keyScope": self.key_scope,
            "namespace": self.namespace,
            "sourceKind": self.source_kind,
            // 发流前 / 流中失败摘要（`null` = 正常结束 / 老条目）。
            //   与 `keyId` 同一纪律：**键固定存在、无值写 `null`**。
            "error": self.error,
            // ★ 换号链（空数组 = 零换号）。成功请求也有，这是它与错误信封的区别。
            "attempts": self.attempts,
            // ★ 选号原因（`null` = 未启用诊断 / 老条目）。
            "selectionReason": self.selection_reason,
            // ★ 调用方 trace id（`null` = 无头部 / 老条目）；与决策台账按 traceId 对齐。
            "traceId": self.trace_id,
            // ★ 字节级统计（老条目缺键按 0 兼容）。
            "requestBytes": self.request_bytes,
            "responseBytes": self.response_bytes,
            "sseEvents": self.sse_events,
            "streamChunks": self.stream_chunks,
        });
        // ★ R8 连接层 socket 写字字节：仅在有连接上下文时落键；老口径 responseBytes 不变。
        if let Some(bytes) = self.socket_write_bytes {
            value["socketWriteBytes"] = json!(bytes);
        }
        if let Some(scope) = self.socket_write_scope {
            value["socketWriteScope"] = json!(scope);
        }
        value
    }
}

/// 流式请求的**延迟日志写入器**（见模块头「写入时机」）。
///
/// ## 为什么需要它（2026-10-14 实测驱动）
///
/// 流式路径此前在**流开始前**就把日志写了，那时 `usage` 还没到达 ⇒
/// `promptTokens` / `completionTokens` **只能写死 0**。而出站管线强制上游流式、
/// 客户端（WorkBuddy 桌面 / CLI）默认也流式 ⇒ **实际流量 100% 命中该分支**：
/// 请求日志的 Token 列与「今日 Token」的网关列**恒为 0**（本机 200/200 条全 0）。
///
/// ## 语义
///
/// - **拿不到用量也要写**（填 0）：这次请求**发生过**（状态码 / 账号 / 模型 / 耗时
///   都是事实），不该因为拿不到用量就从日志里消失。
/// - `prompt_tokens` / `completion_tokens` / **`total_ms`** 由本 sink 在流结束时补齐；
///   **`latency_ms` 原样取自 `template`**（handler 在拿到上游响应头时已填实）
///   —— 本 sink **不碰**它，见模块头「两个耗时字段语义不同」。
pub struct StreamingLogSink {
    log: Arc<RequestLog>,
    /// 除 token 与**总**耗时外的全部字段（流开始时即已确定，含 `latency_ms`）。
    template: RequestMeta,
    started: Instant,
    /// ★ issue #129：流中途失败信号（`None` = 未接入 ⇒ 状态码恒取模板里的 200）。
    ///
    /// 必须在 `finish` 里读：`UsageTap` 在**上报之前**已把失败写进这个槽，
    /// 所以「流中途断流」的日志能写真实状态码，而不是硬编码的 200。
    failure: Option<Arc<crate::failover::StreamFailure>>,
    /// 流式逐 chunk 累计统计（响应字节 / SSE 事件 / chunk 数）；`None` = 旧路由未接入。
    stats: Option<Arc<SharedStreamStats>>,
}

impl StreamingLogSink {
    /// `template` 的 `prompt_tokens` / `completion_tokens` / `total_ms` 会被覆盖
    /// （传 0 占位即可）；**`latency_ms` 必须填实**（上游响应头到达时的耗时）。
    pub fn new(log: Arc<RequestLog>, template: RequestMeta, started: Instant) -> Self {
        Self {
            log,
            template,
            started,
            failure: None,
            stats: None,
        }
    }

    /// ★ issue #129：接入失败信号 —— 流中途被判失败时把 `status` 改成真实状态码
    /// 并附错误摘要，而不是把这次请求记成「200 成功」。
    pub fn with_failure(mut self, failure: Option<Arc<crate::failover::StreamFailure>>) -> Self {
        self.failure = failure;
        self
    }

    /// 接入流式逐 chunk 统计累计器；流结束时据此回填响应字节 / SSE 事件 / chunk 数。
    pub(crate) fn with_stats(mut self, stats: Option<Arc<SharedStreamStats>>) -> Self {
        self.stats = stats;
        self
    }
}

impl UsageSink for StreamingLogSink {
    fn finish(&self, usage: Option<UsageReport>) {
        // 与 `PoolUsageSink` 相反：**没有用量也要落日志**（用量填 0）。
        let (prompt_tokens, completion_tokens, cached_tokens, credit) = match usage {
            Some(usage) => (
                u64::try_from(usage.prompt_tokens).unwrap_or(0),
                u64::try_from(usage.completion_tokens).unwrap_or(0),
                usage
                    .cached_tokens
                    .and_then(|tokens| u64::try_from(tokens).ok()),
                usage.credit,
            ),
            None => (0, 0, None, 0.0),
        };
        // ★ issue #129：流中途失败 ⇒ 日志写**真实**状态码 + 摘要。
        //   不这么做的话，一次「账号在流中途挂掉」在日志页会显示成成功的 200 请求
        //   —— 对外静默的代价绝不能是「对内也静默」。
        let failure = self.failure.as_ref().and_then(|signal| signal.peek());
        let (status, error) = match &failure {
            Some(failure) => (failure.status, Some(failure.detail.clone())),
            None => (self.template.status, None),
        };
        // ★ 流式逐 chunk 统计：流结束（含中途失败 / 被丢弃）时回填已累计的字节 / 事件 / 分块。
        let (response_bytes, sse_events, stream_chunks) = self
            .stats
            .as_ref()
            .map(|stats| {
                let (response_bytes, sse_events, stream_chunks) = stats.snapshot();
                (response_bytes, sse_events, stream_chunks)
            })
            .unwrap_or((
                self.template.response_bytes,
                self.template.sse_events,
                self.template.stream_chunks,
            ));
        self.log.record(
            RequestMeta {
                prompt_tokens,
                completion_tokens,
                cached_tokens,
                credit,
                status,
                error,
                // ★ 只补总耗时；`latency_ms` 保留 `template` 里的 TTFB —— 覆盖它正是
                //   2026-10-15 那次「日志数字放大 10~100 倍」的事故来源。
                total_ms: self.started.elapsed().as_millis() as i64,
                response_bytes,
                sse_events,
                stream_chunks,
                ..self.template.clone()
            }
            .to_value(),
        );
    }
}

/// C4：给一条日志条目附加**会话标识**（`sessionId`）。
///
/// 只在隐私开关（`log_session_id`）开启时由调用方传入；空值 / 非对象条目不写键
/// （老条目形状不变）。不记录正文 —— 会话标识只用于「按 session 聚合」。
pub fn attach_session_id(entry: &mut Value, session_id: Option<&str>) {
    let Some(id) = session_id.map(str::trim).filter(|id| !id.is_empty()) else {
        return;
    };
    if let Some(object) = entry.as_object_mut() {
        object.insert("sessionId".to_string(), json!(id));
    }
}

/// 请求日志：内存 + 落盘，保留最近 N 条。
pub struct RequestLog {
    path: PathBuf,
    keep: Mutex<usize>,
    log_bodies: AtomicBool,
    entries: Mutex<Vec<Value>>,
    /// ★ **用量流水目录**（`gateway_usage/`）：每条日志额外追加一行到
    /// `gateway_usage/<本地日>.jsonl`，**不参与环形裁剪**。
    ///
    /// 为什么需要：`entries` 只留 `log_keep`（缺省 200）条，而 `token_daily`
    /// 的「今日网关桶」曾直接在这份滚动窗口上做增量 ⇒ 单轮窗口内写入超过 200 条
    /// 的请求**永久丢失**（用户报「用量比 cc-switch 少很多」的根因之一）。
    /// 流水是 append-only 的当日全量事实表，窗口怎么滚都不影响它。
    ///
    /// `None` = 未启用（Trae / Qoder 的子网关有自己的账本，不需要再写一份）。
    usage_dir: Mutex<Option<PathBuf>>,
}

/// 毫秒时间戳 → **本地日**（`YYYY-MM-DD`，流水文件名的分片键）。
///
/// 与 `token_daily::local_date_string` 必须同口径（本地时区）：两边一旦不一致，
/// 跨零点的请求会落到「今天的桶但昨天的文件」里，表现为每天都少一截。
fn usage_day(ts_ms: i64) -> Option<String> {
    Local
        .timestamp_millis_opt(ts_ms)
        .single()
        .map(|at| at.format("%Y-%m-%d").to_string())
}

impl RequestLog {
    /// 新建日志（读取既有落盘条目）。
    pub fn new(path: PathBuf, keep: usize, log_bodies: bool) -> Self {
        let entries = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str::<Vec<Value>>(&text).unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        Self {
            path,
            keep: Mutex::new(keep.max(1)),
            log_bodies: AtomicBool::new(log_bodies),
            entries: Mutex::new(entries),
            usage_dir: Mutex::new(None),
        }
    }

    /// 启用**用量流水**（append-only，按本地日分文件）。
    ///
    /// 只由**主网关**调用：流水是 `token_daily` 的「今日网关桶」事实源，取代原先
    /// 「每 2 分钟拿 200 条滚动窗口做增量」的读法（那种读法在高峰时会丢量）。
    pub fn enable_usage_stream(&self, dir: PathBuf) {
        *self.usage_dir.lock().unwrap() = Some(dir);
    }

    /// 是否记录正文。
    pub fn log_bodies(&self) -> bool {
        self.log_bodies.load(Ordering::SeqCst)
    }

    /// 更新保留条数并裁剪。
    pub fn set_keep(&self, keep: usize) {
        *self.keep.lock().unwrap() = keep.max(1);
        self.trim_and_save();
    }

    /// 更新正文开关。
    pub fn set_log_bodies(&self, enabled: bool) {
        self.log_bodies.store(enabled, Ordering::SeqCst);
    }

    /// 追加一条日志（元数据），并裁剪到保留上限。
    pub fn record(&self, entry: Value) {
        /* 先写流水、再入环形缓冲：流水是统计事实源，早一步落盘就早一步
        可被 `token_daily` 读到；两者之间没有锁嵌套（`usage_dir` 与 `entries` 独立）。 */
        // P5 Observer 插件 / TTFT 时延账本：所有日志落盘入口统一广播（best-effort）。
        let _ = crate::observability::emit_from_log_entry(&entry);
        self.append_usage(&entry);
        {
            let mut entries = self.entries.lock().unwrap();
            entries.push(entry);
        }
        self.trim_and_save();
    }

    /// 向当日用量流水追加一行（**只挑统计必需字段**）。
    ///
    /// ## 为什么单独一份文件，而不是「把 `log_keep` 调大」
    ///
    /// 调大只是把丢失概率推后：日志是**滚动窗口**，统计侧永远无法证明「今天没丢」。
    /// 流水按本地日分文件、只增不删（保留期由 `token_daily` 统一清理 90 天），
    /// 让「今日网关桶」可以**整日重算**而不是增量猜。
    ///
    /// ## 为什么只挑字段
    ///
    /// `error` 可能带上游原文（含账号名/内部码），统计不需要它；行宽也直接影响
    /// 90 天保留的磁盘占用。
    ///
    /// ## 失败处置
    ///
    /// 全程**尽力而为**：目录建不出来 / 磁盘满 / 行序列化失败都直接返回。
    /// 记日志不是业务路径，绝不能因为写流水失败而影响请求本身（与 `save` 同取向）。
    fn append_usage(&self, entry: &Value) {
        let Some(dir) = self.usage_dir.lock().unwrap().clone() else {
            return;
        };
        let Some(ts) = entry.get("ts").and_then(Value::as_i64) else {
            return;
        };
        let Some(day) = usage_day(ts) else {
            return;
        };
        let text_of = |key: &str| entry.get(key).cloned().unwrap_or(Value::Null);
        let line = json!({
            "ts": ts,
            "region": text_of("region"),
            "account": text_of("account"),
            "accountUid": text_of("accountUid"),
            "model": text_of("model"),
            "status": text_of("status"),
            "endpoint": text_of("endpoint"),
            "promptTokens": text_of("promptTokens"),
            "completionTokens": text_of("completionTokens"),
            "cachedTokens": text_of("cachedTokens"),
            "credit": text_of("credit"),
            "keyId": text_of("keyId"),
            "keyScope": text_of("keyScope"),
        });
        let Ok(mut text) = serde_json::to_string(&line) else {
            return;
        };
        text.push('\n');
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let path = dir.join(format!("{day}.jsonl"));
        let appended = if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            // 单行一次 `write_all`：O_APPEND 下多进程（桌面端 / server 宿主）也是原子的，
            // 读侧最多看到半行 —— 由 `token_daily` 的逐行容错兜住。
            file.write_all(text.as_bytes()).is_ok()
        } else {
            false
        };
        // 网关请求落流水后通知用量中枢：前端质量账本 / 订阅 ROI / 用量面板经
        // usage-log-recorded 事件自动刷新（事件为边沿触发，错过由轮询兜底）。
        if appended {
            usage_events::notify_records_changed();
        }
    }

    /// 返回最近 N 条（按时间升序）。
    pub fn list(&self) -> Vec<Value> {
        self.entries.lock().unwrap().clone()
    }

    /// 清空日志（内存 + 落盘）。
    pub fn clear(&self) {
        self.entries.lock().unwrap().clear();
        self.save(&[]);
    }

    fn trim_and_save(&self) {
        let keep = *self.keep.lock().unwrap();
        let snapshot = {
            let mut entries = self.entries.lock().unwrap();
            if entries.len() > keep {
                let drop_count = entries.len() - keep;
                entries.drain(..drop_count);
            }
            entries.clone()
        };
        self.save(&snapshot);
    }

    fn save(&self, entries: &[Value]) {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let content = serde_json::to_string_pretty(entries).unwrap_or_else(|_| "[]".to_string());
        let _ = core_config::atomic_write(&self.path, &content);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 四宿主共享观测的护栏：`RequestLog::record` 必须把每条日志广播给全局 Observer。
    ///
    /// 可证伪：删掉 `record` 里的 `emit_from_log_entry` 调用 ⇒ 本用例立刻变红。
    /// 用运行期源码 + 截掉测试段，避免 `include_str!` 把本用例自己算进去。
    #[test]
    fn request_log_record_emits_to_shared_observability() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/logging.rs");
        let source = std::fs::read_to_string(path).expect("读 logging.rs");
        let runtime = source
            .split("#[cfg(test)]")
            .next()
            .expect("文件必有一段非测试部分");
        assert!(
            runtime.contains("crate::observability::emit_from_log_entry(&entry)"),
            "RequestLog::record 必须广播到共享观测；否则四宿主的延迟 / 字节账本会缺数据"
        );
    }

    #[test]
    fn request_failure_detail_bounds_unicode_and_local_errors_to_4096_chars() {
        let error = crate::error::GatewayError::Internal("local fallback".into());
        let short = "400/11128 渠道校验失败";
        assert_eq!(request_failure_detail(short, &error), short);
        assert_eq!(
            request_failure_detail(&"界".repeat(4096), &error),
            "界".repeat(4096)
        );

        let detail = request_failure_detail(&"界".repeat(5000), &error);
        assert_eq!(detail.chars().count(), 4096);
        assert_eq!(detail, format!("{}…", "界".repeat(4095)));

        let local = crate::error::GatewayError::Internal("界".repeat(5000));
        assert_eq!(request_failure_detail("", &local), detail);

        // JWT 跨过截断边界：必须先脱敏，否则截短后不再符合 JWT 的识别条件。
        let jwt = format!(
            "eyJ{}.{}.{}",
            "A".repeat(40),
            "B".repeat(40),
            "C".repeat(40)
        );
        let source = format!("{}{jwt}", "x".repeat(4080));
        assert_eq!(
            request_failure_detail(&source, &error),
            format!("{}<redacted>", "x".repeat(4080))
        );
    }

    #[test]
    fn request_failure_detail_redacts_credentials_and_preserves_upstream_reason() {
        let error = crate::error::GatewayError::Internal("local fallback".into());
        let detail = request_failure_detail(
            "code=11128 unapproved channel; Authorization: Bearer fake-access; refresh_token=fake-refresh",
            &error,
        );
        assert!(detail.contains("code=11128 unapproved channel"));
        assert!(!detail.contains("local fallback"));
        assert!(!detail.contains("fake-access"));
        assert!(!detail.contains("fake-refresh"));
        assert!(detail.contains("<redacted>"));

        let local = crate::error::GatewayError::Internal("local failure api_key=fake-local".into());
        assert_eq!(
            request_failure_detail(" \n ", &local),
            "local failure api_key=<redacted>"
        );
    }

    /// 日志条目必须携带写入时的**精确 uid**（`accountUid`），且 `account`（展示名）语义不变；
    /// 两个**耗时字段必须各自独立**（2026-10-15：合并它们是「数字放大」事故的根因）。
    #[test]
    fn request_meta_carries_account_uid_alongside_display_name() {
        let meta = RequestMeta {
            endpoint: "/v1/chat/completions",
            method: "POST",
            region: Region::Cn,
            account: "重名展示名".to_string(),
            account_uid: "uid-b".to_string(),
            key_id: None,
            key_scope: None,
            namespace: None,
            source_kind: None,
            model: "hy4".to_string(),
            status: 200,
            latency_ms: 12,
            total_ms: 3456,
            prompt_tokens: 10,
            completion_tokens: 2,
            cached_tokens: None,
            credit: 0.0,
            stream: false,
            // ★ issue #129：流中途失败摘要（`None` = 正常结束 / 老条目）。
            error: None,
            // ★ 换号链（空 = 零换号）；成功请求也记。
            attempts: Vec::new(),
            // ★ 选号原因（诊断开启时才会被填）。
            selection_reason: None,
            trace_id: None,
            request_bytes: 0,
            response_bytes: 0,
            sse_events: 0,
            stream_chunks: 0,
            socket_write_bytes: None,
            socket_write_scope: None,
        };

        let value = meta.to_value();
        assert_eq!(value["accountUid"], "uid-b", "必须写入选中账号的精确 uid");
        assert_eq!(
            value["account"], "重名展示名",
            "account 仍是展示名，语义不变"
        );
        assert_eq!(value["latencyMs"], 12, "latencyMs = 首字节延迟（TTFB）");
        assert_eq!(value["totalMs"], 3456, "totalMs = 总耗时");
    }

    /// §5.5：`namespace` / `sourceKind` 观测字段原样序列化；未设置时为 null（老条目缺键由前端兼容）。
    #[test]
    fn request_meta_serializes_namespace_and_source_kind_observability_fields() {
        let mut template = streaming_template();
        let value = template.to_value();
        assert!(value["namespace"].is_null());
        assert!(value["sourceKind"].is_null());
        template.namespace = Some("my-provider".to_string());
        template.source_kind = Some("provider");
        let value = template.to_value();
        assert_eq!(value["namespace"], "my-provider");
        assert_eq!(value["sourceKind"], "provider");
    }

    /// §A：字节级统计（请求 / 响应字节、SSE 事件数、流式分块数）以 camelCase 落日志；
    /// 默认模板缺省为 0（老条目兼容）。
    #[test]
    fn request_meta_serializes_byte_stats() {
        let mut template = streaming_template();
        let value = template.to_value();
        assert_eq!(value["requestBytes"], 0);
        assert_eq!(value["responseBytes"], 0);
        assert_eq!(value["sseEvents"], 0);
        assert_eq!(value["streamChunks"], 0);

        template.request_bytes = 1024;
        template.response_bytes = 2048;
        template.sse_events = 6;
        template.stream_chunks = 11;
        let value = template.to_value();
        assert_eq!(value["requestBytes"], 1024);
        assert_eq!(value["responseBytes"], 2048);
        assert_eq!(value["sseEvents"], 6);
        assert_eq!(value["streamChunks"], 11);
    }

    /// C4：会话标识由调用方在隐私开关开启时附加；空值不写键（老条目形状不变）。
    #[test]
    fn attach_session_id_writes_trimmed_value_and_skips_blanks() {
        let mut entry = serde_json::json!({"endpoint": "/v1/chat/completions"});
        attach_session_id(&mut entry, Some("  sess-123  "));
        assert_eq!(entry["sessionId"], "sess-123");

        let mut untouched = serde_json::json!({"endpoint": "/v1/chat/completions"});
        attach_session_id(&mut untouched, None);
        attach_session_id(&mut untouched, Some("   "));
        assert!(untouched.get("sessionId").is_none());

        // 非对象条目同样不 panic、不写键。
        let mut array = serde_json::json!([]);
        attach_session_id(&mut array, Some("sess-1"));
        assert_eq!(array, serde_json::json!([]));
    }

    #[test]
    fn sse_counter_counts_by_event_boundary_across_chunks() {
        // ① 两个完整事件拆到多个 chunk（含被切开的换行）：各计 1 次。
        let mut counter = SseEventCounter::default();
        for chunk in [
            "data: {\"a\":1}",
            "\n",
            "\n",
            "data: {\"b\":2}",
            "\n\n",
        ] {
            counter.push(chunk.as_bytes());
        }
        assert_eq!(counter.finish(), 2, "空行边界结束的两个事件各计 1");

        // ② 同一事件内多行 `data:` 合并为 1 个事件。
        let mut counter = SseEventCounter::default();
        counter.push(b"data: line-1\ndata: line-2\n\n");
        assert_eq!(counter.finish(), 1, "多行 data 属于同一事件");

        // ③ 纯 event/id/retry 无 data：不计数。
        let mut counter = SseEventCounter::default();
        counter.push(b"event: foo\nid: 42\nretry: 100\n\n");
        assert_eq!(counter.finish(), 0, "不含 data 的事件不得计数");

        // ④ 注释 / 心跳行忽略，且不结束当前事件。
        let mut counter = SseEventCounter::default();
        counter.push(b": heartbeat\n: keepalive\n\n");
        assert_eq!(counter.finish(), 0, "纯注释事件不计");

        // ⑤ 注释夹在事件之间：注释不打断事件分组。
        let mut counter = SseEventCounter::default();
        counter.push(b"data: first\n\n: note\ndata: second\n\n");
        assert_eq!(counter.finish(), 2);

        // ⑥ CRLF 换行兼容，且 `\r\n` 被切到两个 chunk 之间。
        let mut counter = SseEventCounter::default();
        counter.push(b"data: {\"a\":1}\r");
        counter.push(b"\n");
        assert_eq!(counter.finish(), 1);

        // ⑦ 尾部未以空行结束的事件：finish flush 时计数。
        let mut counter = SseEventCounter::default();
        counter.push(b"data: {\"a\":1}\n\ndata: [DONE]");
        assert_eq!(counter.finish(), 2, "尾部残事件不得被丢掉");

        // ⑧ 行内出现的 `data:` 子串只是字段值，不额外计数。
        let mut counter = SseEventCounter::default();
        counter.push(b"data: {\"note\":\"data: nested\"}\n\n");
        assert_eq!(counter.finish(), 1);

        // ⑨ finish 幂等：重复调用不把残事件计两次。
        let mut counter = SseEventCounter::default();
        counter.push(b"data: x\n\ndata: y");
        assert_eq!(counter.finish(), 2);
        assert_eq!(counter.finish(), 2, "二次 finish 不得重复计数");
    }

    /// 流中途失败 / 被丢弃时回填：只喂了部分 chunk，已累计的字节 / 事件 / 分块不得丢。
    #[test]
    fn shared_stream_stats_snapshot_keeps_accumulated_values_on_partial_stream() {
        let stats = SharedStreamStats::default();
        let first = b"data: {\"a\":1}\n";
        let second = b"data: {\"b\":2}"; // 尾部未换行、也未空行收尾（流被中断）
        stats.push_chunk(first);
        stats.push_chunk(second);
        let (response_bytes, sse_events, stream_chunks) = stats.snapshot();
        assert_eq!(stream_chunks, 2);
        assert_eq!(response_bytes, first.len() as u64 + second.len() as u64);
        // 两行 data 之间没有空行，按事件边界属于同一未收尾事件，flush 计 1。
        assert_eq!(sse_events, 1, "失败回填：尾部残事件按边界 flush 计数");
    }

    /// 空流（上游错误 / 无 chunk）快照必须全 0，不产生脏数据。
    #[test]
    fn shared_stream_stats_empty_snapshot_is_zero() {
        let stats = SharedStreamStats::default();
        assert_eq!(stats.snapshot(), (0, 0, 0));
    }

    /// 日志条目的**键集合钉死** —— 防止字段被悄悄增删（前端按名读，`token_daily` 也读）。
    #[test]
    fn log_entry_key_set_is_pinned() {
        let value = streaming_template().to_value();
        let keys: std::collections::BTreeSet<&str> = value
            .as_object()
            .expect("日志条目是对象")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            std::collections::BTreeSet::from([
                "ts",
                "endpoint",
                "method",
                "region",
                "account",
                "accountUid",
                "model",
                "status",
                "latencyMs",
                "totalMs",
                "promptTokens",
                "completionTokens",
                // ★ issue #154：缓存命中数（与选号 join 用）。
                "cachedTokens",
                "credit",
                "stream",
                // ★ issue #76：调用方 Key id 与**归属台账**（`null` = 无 Key / 老条目）。
                "keyId",
                "keyScope",
                // §5.5：统一逐请求日志的来源观测字段（namespace / sourceKind）。
                "namespace",
                "sourceKind",
                // ★ issue #129：流中途失败摘要。
                "error",
                // ★ 换号链（空数组 = 零换号）与选号原因（`null` = 未开诊断）。
                //   加这两个键的动因：成功请求的「试了谁 / 为什么是它」此前完全不可见。
                "attempts",
                "selectionReason",
                // ★ 调用方 trace id（与决策台账按 traceId 对齐）。
                "traceId",
                "requestBytes",
                "responseBytes",
                "sseEvents",
                "streamChunks",
            ]),
            "键集合变了就要同步前端 GatewayLogEntry 与 token_daily 的读法"
        );
    }

    /// `attempts` / `selectionReason` 的**空态形状**：成功且零换号时必须是
    /// `[]` 与 `null`，不是「键不存在」——前端据此区分「零换号」与「老条目」。
    #[test]
    fn attempts_and_selection_reason_serialize_with_stable_shape() {
        let value = streaming_template().to_value();
        assert_eq!(
            value["attempts"],
            json!([]),
            "零换号要写空数组（不是省略键）"
        );
        assert!(
            value["selectionReason"].is_null(),
            "未开诊断时写 null（与「老条目缺键」区分）"
        );
    }

    /// 有一环换号时，`attempts` 要原样透出四个字段（与错误信封同源）。
    #[test]
    fn attempts_carry_the_chain_verbatim() {
        let mut template = streaming_template();
        template.attempts = vec![json!({
            "account": "二号",
            "uid": "uid-2",
            "status": 401,
            "reason": "401 后已刷新凭证，重试同一账号：令牌已更新（…cdef）"
        })];
        let value = template.to_value();
        assert_eq!(value["attempts"][0]["uid"], "uid-2");
        assert_eq!(value["attempts"][0]["status"], 401);
        assert!(
            value["attempts"][0]["reason"]
                .as_str()
                .unwrap()
                .contains("刷新"),
            "刷新留痕必须进日志"
        );
    }

    /// 造一个「流式请求」的日志模板。
    ///
    /// `latency_ms` 刻意填 **37**（一个不可能由 `elapsed()` 真实产生的哨兵值）：
    /// sink **必须原样保留**它 —— 这是「TTFB 不被总耗时覆盖」的直接证据。
    /// `total_ms` 与 token 字段是占位，由 sink 在流结束时补齐。
    fn streaming_template() -> RequestMeta {
        RequestMeta {
            endpoint: "/v1/chat/completions",
            method: "POST",
            region: Region::Cn,
            account: "一号".to_string(),
            account_uid: "uid-1".to_string(),
            key_id: None,
            key_scope: None,
            namespace: None,
            source_kind: None,
            model: "hy4".to_string(),
            status: 200,
            latency_ms: 37,
            total_ms: 0,
            prompt_tokens: 0,
            completion_tokens: 0,
            cached_tokens: None,
            credit: 0.0,
            stream: true,
            // ★ issue #129：流中途失败摘要（`None` = 正常结束 / 老条目）。
            error: None,
            // ★ 换号链（空 = 零换号）；成功请求也记。
            attempts: Vec::new(),
            // ★ 选号原因（诊断开启时才会被填）。
            selection_reason: None,
            trace_id: None,
            request_bytes: 0,
            response_bytes: 0,
            sse_events: 0,
            stream_chunks: 0,
            socket_write_bytes: None,
            socket_write_scope: None,
        }
    }

    /// 独立临时日志文件（各测各的路径，避免并跑互相踩）。
    fn temp_log(tag: &str) -> (Arc<RequestLog>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("bs-log-sink-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("创建隔离目录");
        let path = dir.join("gateway_logs.json");
        let _ = std::fs::remove_file(&path);
        (Arc::new(RequestLog::new(path, 50, false)), dir)
    }

    /// ★★ 流式路径的日志必须在**流结束时**带上**真实** token。
    ///
    /// 缺陷现场（2026-10-14）：流式分支把 token 写死 0，本机 200/200 条日志全 0，
    /// 请求日志的 Token 列与「今日 Token」的网关列因此永远是 0。
    ///
    /// 可证伪：把 `StreamingLogSink::finish` 的 `Some(usage)` 分支去掉（一律写 0）
    /// ⇒ 本用例在 `promptTokens` 上变红。
    #[tokio::test]
    async fn streaming_log_sink_writes_real_tokens_at_stream_end() {
        use crate::protocol::usage_tap::UsageTap;
        use futures_util::StreamExt;

        let (log, dir) = temp_log("tokens");
        let sink: Arc<dyn UsageSink> = Arc::new(StreamingLogSink::new(
            log.clone(),
            streaming_template(),
            Instant::now(),
        ));
        let frames = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n",
            "data: {\"choices\":[],\"usage\":{\"credit\":1.5,\"prompt_tokens\":10,\"completion_tokens\":5}}\n\n",
            "data: [DONE]\n\n",
        );
        let stream = futures_util::stream::iter(vec![Ok::<_, std::io::Error>(
            axum::body::Bytes::from_static(frames.as_bytes()),
        )]);
        let _ = UsageTap::new(stream, vec![sink]).collect::<Vec<_>>().await;

        let entries = log.list();
        assert_eq!(entries.len(), 1, "流结束应恰好写一条日志（幂等，不多不少）");
        assert_eq!(
            entries[0]["promptTokens"], 10,
            "流式路径必须写**真实** prompt token —— 写死 0 正是本次修的缺陷"
        );
        assert_eq!(entries[0]["completionTokens"], 5);
        assert_eq!(
            entries[0]["credit"], 1.5,
            "流式路径必须写**上游上报的** credit —— 积分视图按来源拆消耗就靠它"
        );
        assert_eq!(entries[0]["accountUid"], "uid-1", "静态字段不得丢");
        assert_eq!(entries[0]["stream"], true);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// ★★ **TTFB 与总耗时必须各归各的字段**（2026-10-15 事故的回归护栏）。
    ///
    /// 事故：`StreamingLogSink` 第一版在流结束时把 `latencyMs` 覆盖成「总耗时」⇒
    /// 日志页的耗时列凭空放大 **10~100 倍**（实测 p50 8.7 s、p90 204 s），
    /// 用户合理地读成「网关变慢了」。**那次改动没有引入任何真实延迟** ——
    /// 纯粹是字段语义被偷换。
    ///
    /// 本用例用哨兵值 **37** 钉死：sink 只能**新增** `totalMs`，不得改动 `latencyMs`。
    ///
    /// 可证伪：把 `finish` 改回 `latency_ms: self.started.elapsed()…`（即覆盖 template
    /// 里的 TTFB）⇒ `latencyMs != 37` ⇒ 本用例变红。
    #[tokio::test]
    async fn streaming_log_sink_keeps_ttfb_and_adds_total_separately() {
        use crate::protocol::usage_tap::UsageTap;
        use futures_util::StreamExt;

        let (log, dir) = temp_log("ttfb");
        // `started` 刻意早于「现在」一点点，好让 totalMs 有真实的非零值。
        let started = Instant::now();
        let sink: Arc<dyn UsageSink> = Arc::new(StreamingLogSink::new(
            log.clone(),
            streaming_template(),
            started,
        ));
        let stream = futures_util::stream::iter(vec![Ok::<_, std::io::Error>(
            axum::body::Bytes::from_static(
                "data: {\"choices\":[],\"usage\":{\"credit\":1.0,\"prompt_tokens\":3,\"completion_tokens\":4}}\n\n"
                    .as_bytes(),
            ),
        )]);
        let _ = UsageTap::new(stream, vec![sink]).collect::<Vec<_>>().await;

        let entries = log.list();
        assert_eq!(entries.len(), 1, "应恰好写一条日志");
        assert_eq!(
            entries[0]["latencyMs"], 37,
            "latencyMs 必须**原样保留** handler 填入的 TTFB —— sink 覆盖它正是「数字放大」\
             事故的根因（日志页的耗时列会从数百 ms 跳到数百 s）"
        );
        assert!(
            entries[0]["totalMs"]
                .as_i64()
                .is_some_and(|value| value >= 0),
            "totalMs 必须由 sink 在流结束时补齐，实际：{}",
            entries[0]["totalMs"]
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// ★ 流被**掐断**（客户端读到一半断开 / 响应体从未被消费）时也必须留下一条日志。
    ///
    /// 这是「日志推迟到流结束」这个改动的**安全网**：少了它，被掐断的请求会从日志里
    /// 彻底消失（比原来「写一条 token=0」更糟 —— 连「发生过」都看不到）。
    ///
    /// 可证伪：删掉 `impl Drop for UsageTap` ⇒ 本用例变红（`entries` 为空）。
    #[tokio::test]
    async fn streaming_log_sink_still_writes_when_the_stream_is_dropped_early() {
        use crate::protocol::usage_tap::UsageTap;

        let (log, dir) = temp_log("dropped");
        let sink: Arc<dyn UsageSink> = Arc::new(StreamingLogSink::new(
            log.clone(),
            streaming_template(),
            Instant::now(),
        ));
        {
            // 空流且从未被 poll ⇒ 只能靠 Drop 兜底。
            let _tap = UsageTap::new(
                futures_util::stream::iter(Vec::<Result<axum::body::Bytes, std::io::Error>>::new()),
                vec![sink],
            );
        }

        let entries = log.list();
        assert_eq!(entries.len(), 1, "被丢弃的流也必须留下一条日志");
        assert_eq!(
            entries[0]["promptTokens"], 0,
            "用量未知 ⇒ 记 0（而不是丢日志）"
        );
        assert_eq!(entries[0]["accountUid"], "uid-1");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// ★ 用量流水：每条请求一行、**不受 `log_keep` 裁剪**、字段够 `token_daily` 直接复用。
    ///
    /// 可证伪：把 `RequestLog::record` 里的 `append_usage` 调用去掉 ⇒ 文件不存在，断言红。
    #[test]
    fn usage_stream_appends_one_line_per_request_beyond_the_ring_cap() {
        let (log, dir) = temp_log("usage-stream");
        let usage_dir = dir.join("gateway_usage");
        let _ = std::fs::remove_dir_all(&usage_dir); // 重复跑时不留残留
        log.enable_usage_stream(usage_dir.clone());

        // keep = 50（见 `temp_log`）⇒ 环形日志裁到 50，流水必须是 60。
        for _ in 0..60 {
            log.record(streaming_template().to_value());
        }
        assert_eq!(log.list().len(), 50, "环形日志按 log_keep 裁剪");

        let day = usage_day(core_config::now_ms()).expect("本地日");
        let text = std::fs::read_to_string(usage_dir.join(format!("{day}.jsonl")))
            .expect("流水文件应存在");
        let lines: Vec<&str> = text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect();
        assert_eq!(lines.len(), 60, "流水不受 log_keep 影响：{lines:?}");

        let first: Value = serde_json::from_str(lines[0]).expect("每行是完整 JSON");
        for key in [
            "ts",
            "region",
            "account",
            "accountUid",
            "model",
            "status",
            "endpoint",
            "promptTokens",
            "completionTokens",
            "cachedTokens",
            "credit",
            "keyId",
            "keyScope",
        ] {
            assert!(first.get(key).is_some(), "流水缺少字段 {key}：{first}");
        }
        assert_eq!(first["model"], "hy4");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 流水是**opt-in**：未启用时不得凭空多写一份（Trae / Qoder 子网关不需要）。
    #[test]
    fn usage_stream_stays_off_until_enabled() {
        let (log, dir) = temp_log("usage-off");
        log.record(streaming_template().to_value());
        assert!(
            !dir.join("gateway_usage").exists(),
            "未启用流水时不得创建 gateway_usage 目录"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
