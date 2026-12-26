//! SOLO SSE → OpenAI SSE 转换。
//!
//! Trae 上游返回的是私有事件流（`event:output` / `event:token_usage` / `event:done` /
//! `event:error`，每行带 `id:N` 前缀），与 OpenAI 的 `data: {...}\n\n` 完全不同，
//! 因此**必须逐事件转换**，不能像 WorkBuddy 网关那样透传。
//!
//! ## 两条硬约束
//!
//! 1. **绝不悬挂连接**：无论上游是正常结束、中途断流、还是报错，都必须补发
//!    `data: [DONE]`。客户端（尤其 VS Code 系插件）会一直等到它为止。
//! 2. **`stream: false` 也要走这里**：上游只支持流式，非流式请求由 [`aggregate`]
//!    在本地把事件流拼成单个 `chat.completion`。

use std::collections::HashMap;
use std::io;

use axum::body::{Body, Bytes};
use futures_util::StreamExt;
use serde_json::{json, Map, Value};
use tokio::sync::mpsc;

/// 缓存观测的**三态**（issue #154 A03 / 决策 D8）。
///
/// 上游在「没命中」与「没观测」两种情况下都可能给 `0`：
/// - `token_usage` 里的 `cached_tokens: 0` 可能只是占位；
/// - 流中断 / 未结算时根本没有可信计数。
///
/// 因此**不把 wire 上的 0 当成「明确未命中」**：`Miss` 只由「拿到结算增量且为 0」
/// 产生（本轮尚未接入结算）。管理面据此显示「未知」，而不是 0%。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CacheState {
    /// 未观测（无缓存字段 / 0 但无结算 / 流中断）。
    #[default]
    Unknown,
    /// 有可信证据且命中量为 0（当前只有结算路径能产生）。
    Miss,
    /// 命中量 > 0。
    Hit,
}

impl CacheState {
    pub fn as_str(self) -> &'static str {
        match self {
            CacheState::Unknown => "unknown",
            CacheState::Miss => "miss",
            CacheState::Hit => "hit",
        }
    }
}

/// 从上游 `token_usage` 事件提取的用量。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TokenUsage {
    pub prompt: u64,
    pub completion: u64,
    pub total: u64,
    pub reasoning: u64,
    /// 命中上游前缀缓存的输入 token（`prompt` 的**子集**；`None` = 上游没报）。
    ///
    /// ★ issue #154：进请求日志的 `cachedTokens`，账本再按账号 / 模型 / 密钥分桶
    /// ⇒ 「命中率掉了」与「换号了」终于能在同一本账里 join。
    pub cached: Option<u64>,
    /// 本次请求**写入**前缀缓存的输入 token（issue #154 A03；`None` = 上游没报）。
    ///
    /// 与 [`TokenUsage::cached`]（读命中）分开：首次请求往往 `cache_creation > 0` 而
    /// `cached = 0`，二者是缓存生命周期的两端，绝不能相加。审计 §A03 记录的真机样本
    /// 里 Trae 直接给 `cache_creation_input_tokens: 0`（占位），因此与 read 同口径：
    /// `0` 经 [`resolve_cache_observation`] 降级为 `None`，不冒充「明确没有写入」。
    pub cache_creation: Option<u64>,
    /// 本次请求消耗的积分（issue #154 B05；`None` = 上游没报）。
    ///
    /// 上游在 `token_usage` 里以 `credit` / `credits` / `extra_credits` 之一给出
    /// （审计 §B05：插件的 `credits_by_source` 就落在这里）。**透传原值**：
    /// 积分不是 token，单位/精度由上游决定，不做换算，也不与 `total_tokens` 互相推导。
    pub credit: Option<f64>,
}

impl TokenUsage {
    /// 从事件 payload 解析；字段缺失按 0 处理，`total` 缺失时用 prompt + completion 补齐。
    pub fn from_value(value: &Value) -> Self {
        let read = |key: &str| value.get(key).and_then(Value::as_u64).unwrap_or(0);
        let prompt = read("prompt_tokens");
        let completion = read("completion_tokens");
        let total = match read("total_tokens") {
            0 => prompt + completion,
            value => value,
        };
        Self {
            prompt,
            completion,
            total,
            reasoning: read("reasoning_tokens"),
            cached: cached_tokens_of(value),
            cache_creation: cache_creation_tokens_of(value),
            // ★ issue #154 B05：积分三种写法都认；`extra_credits` 是签到那边的字段名，
            //   在 `token_usage` 里出现时同样按「本次消耗」理解（审计 §B06 的约定）。
            credit: credit_of(value),
        }
    }

    /// 转成 OpenAI `usage` 对象。
    ///
    /// ★ issue #154：`prompt_tokens_details.cached_tokens` **只在真有命中量时才写**。
    ///
    /// 为什么不是「恒发射、没命中写 0」：这是**对外 wire 形状**，多一个键会让
    /// 严格校验的客户端（把 `usage` 当封闭结构的那种）拒绝整帧。而命中量恰恰是
    /// 「上游报了才有」的信息 —— 没有就整个键不出现，与 `cached` 的
    /// 「0 = 没观测到」在本函数里收敛成同一种表现（缺键）。
    ///
    /// 有命中量时**必须**写：否则 Trae 这条线的客户端（dsh 等）看到的
    /// `prompt_tokens` 含命中、却没有任何命中量可读 ⇒ 表现为「缓存从不命中」，
    /// 与 WB 线（`/v1/messages` 已给 `cache_read_input_tokens`）口径不一致。
    pub fn to_openai(self) -> Value {
        let mut usage = json!({
            "prompt_tokens": self.prompt,
            "completion_tokens": self.completion,
            "total_tokens": self.total,
        });
        if let Some(cached) = self.cached.filter(|cached| *cached > 0) {
            usage["prompt_tokens_details"] = json!({ "cached_tokens": cached });
        }
        // ★ issue #154 A03：缓存**写入**量按 Anthropic 线的名字 `cache_creation_input_tokens`
        // 上报（参考插件就用这个名字）。只在真有写入量时写：与 `cached_tokens` 同一原则，
        // 没观测到就整个键不出现，绝不补 0（0 会被读成「本轮明确没写缓存」）。
        if let Some(creation) = self.cache_creation.filter(|value| *value > 0) {
            usage["cache_creation_input_tokens"] = json!(creation);
        }
        // ★ issue #154 B05：思考 token 是 `completion_tokens` 的子集，OpenAI 把它放在
        //   `completion_tokens_details.reasoning_tokens` —— 客户端（Codex / Claude Code）
        //   据此把「思考」从「正文」里扣掉做成本展示，缺这一格会让思考模型看起来「话多钱少」。
        //   只在真的报了思考量时写，理由同 `cached_tokens`（严格校验的客户端会拒未知键）。
        if self.reasoning > 0 {
            usage["completion_tokens_details"] = json!({ "reasoning_tokens": self.reasoning });
        }
        // ★ issue #154 B05：单请求积分。上游没报就不出现（不补 0：0 会被读成「免费」）。
        if let Some(credit) = self.credit {
            usage["credit"] = json!(credit);
            // `credits` 是同一数值的复数写法：部分客户端只认这个键（审计 §B05 提到
            // 插件同时给 `usage.credit` / `usage.credits`），两个都给，值完全一致。
            usage["credits"] = json!(credit);
        }
        usage
    }

    /// 是否拿到了有效数据（全 0 视为没拿到）。
    pub fn is_meaningful(self) -> bool {
        self.total > 0 || self.prompt > 0 || self.completion > 0
    }

    /// 缓存三态（见 [`CacheState`]）。
    ///
    /// `cached` 只可能是 `None` 或 `> 0`：`0` 在 [`resolve_cache_observation`] 里
    /// 已经被降级成 `None`（D8），所以这里不需要再区分 `Some(0)`。
    pub fn cache_state(self) -> CacheState {
        match self.cached {
            Some(value) if value > 0 => CacheState::Hit,
            _ => CacheState::Unknown,
        }
    }
}

/// 从上游 `usage` 里取缓存命中 token（宽口径：四种写法）。
///
/// | 上游 | 字段 |
/// |:--|:--|
/// | DeepSeek | `prompt_cache_hit_tokens` |
/// | OpenAI | `prompt_tokens_details.cached_tokens` |
/// | Anthropic | `cache_read_input_tokens` |
/// | 裸字段 | `cached_tokens` |
///
/// **上限钳到 `prompt_tokens`**：命中量在语义上是输入的子集，脏数据（上游报大）
/// 会让下游的命中率 > 100%。与 `usage_tap::extract_usage` 同一处置。
fn cached_tokens_of(usage: &Value) -> Option<u64> {
    let read = |key: &str| usage.get(key).and_then(Value::as_u64);
    let hit = read("prompt_cache_hit_tokens")
        .or_else(|| {
            usage
                .get("prompt_tokens_details")
                .and_then(|details| details.get("cached_tokens"))
                .and_then(Value::as_u64)
        })
        .or_else(|| read("cache_read_input_tokens"))
        .or_else(|| read("cached_tokens"))?;
    let prompt = read("prompt_tokens").unwrap_or(0);
    Some(hit.min(prompt))
}

/// 从上游 `usage` 里取缓存**写入** token（issue #154 A03）。
///
/// | 上游 | 字段 |
/// |:--|:--|
/// | Anthropic 线 / 参考插件 | `cache_creation_input_tokens` |
/// | 裸字段（部分网关） | `cache_creation_tokens` |
///
/// 与 [`cached_tokens_of`] 同样钳到 `prompt_tokens`（写入量在语义上也是输入的子集）。
/// **不在这里把 0 降级成 `None`**：原始 `Some(0)` 与 read 侧保持同形，统一由
/// [`resolve_cache_observation`] 在跨帧合并时按「0 可能是占位」处理；单帧 `from_value`
/// 的调用方（测试 / 非流式聚合）看到的是上游原值。
fn cache_creation_tokens_of(usage: &Value) -> Option<u64> {
    let read = |key: &str| usage.get(key).and_then(Value::as_u64);
    let creation = read("cache_creation_input_tokens").or_else(|| read("cache_creation_tokens"))?;
    let prompt = read("prompt_tokens").unwrap_or(0);
    Some(creation.min(prompt))
}

/// 从上游 `usage` 里取单请求积分（issue #154 B05）。
///
/// 三种写法都见过：`credit`、`credits`、`extra_credits`（后者来自签到侧命名）。
/// 数字与数字字符串都认（上游偶尔把积分发成字符串）；
/// **缺字段 / null / 脏值一律 `None`** —— 不用 0 顶替，否则「没报」会被展示成「免费」。
fn credit_of(usage: &Value) -> Option<f64> {
    let number = |value: &Value| match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse::<f64>().ok(),
        _ => None,
    };
    ["credit", "credits", "extra_credits"]
        .iter()
        .find_map(|key| usage.get(*key).and_then(number))
}

/// 把 metadata 的 cache pool 记录转成三态。
///
/// `prompt_cache_pool_record` 缺失 = 老上游未回报（None）；显式 null = 本次明确无池
/// （Some(false)）；对象/数组/非空值 = 已挂池（Some(true)）。真假值 0、false 也按无池，
/// 因为这不是布尔字段，其余标量都不是有效池记录。
fn cache_pool_assigned(metadata: &Map<String, Value>) -> Option<bool> {
    let record = metadata.get("prompt_cache_pool_record")?;
    match record {
        Value::Null => Some(false),
        Value::Object(_) | Value::Array(_) => Some(true),
        _ => Some(false),
    }
}

/// 从上游计数里取可信的缓存命中量（issue #154 A03 / 决策 D8）。
///
/// **wire 上的 `0` 一律不算「明确未命中」**：它可能是占位、也可能这轮根本没观测到。
/// 拿到 0 时保留上一轮的可信值（通常是 `None`），由账本显示「未知」；只有
/// `> 0` 才是可证的命中。`Miss` 留给结算增量（本轮未接入）。
///
/// `cache_pool_assigned` 仍保留在签名里：它说明「本次上游确实挂了池」，是诊断信息
/// （日志里单列），但**不参与**命中/未命中的裁决 —— 挂了池 + 0 依然可能是占位。
fn resolve_cache_observation(
    previous: Option<u64>,
    _cache_pool_assigned: Option<bool>,
    measured: Option<u64>,
) -> Option<u64> {
    match measured {
        Some(0) => previous,
        Some(value) => Some(value),
        None => previous,
    }
}

/// 把一个 usage 事件的可信度与已积累的用量合并。
fn merge_token_usage_with_pool(
    previous: Option<TokenUsage>,
    mut latest: TokenUsage,
    cache_pool_assigned: Option<bool>,
) -> TokenUsage {
    latest.cached = resolve_cache_observation(
        previous.and_then(|usage| usage.cached),
        cache_pool_assigned,
        latest.cached,
    );
    // 写入量与读命中同口径：后到的 0 不得抹掉同轮早先帧已累计的正值。
    latest.cache_creation = resolve_cache_observation(
        previous.and_then(|usage| usage.cache_creation),
        cache_pool_assigned,
        latest.cache_creation,
    );
    latest
}

/// 一个解析完成的 SOLO 事件。
#[derive(Debug, Clone, Default)]
pub struct SoloEvent {
    pub event: String,
    pub response: String,
    pub reasoning: String,
    pub tool_calls: Option<Value>,
    pub usage: Option<TokenUsage>,
    /// Trae metadata 三态：Some(true)=明确有池，Some(false)=明确无池，None=未回报。
    /// 只有明确有池时，token_usage 的缓存 0 才是可信的「未命中」。
    pub cache_pool_assigned: Option<bool>,
    pub finish_reason: String,
    pub error_code: Option<i64>,
    pub error_message: String,
    /// 上游 `extra.plan`（issue #154 D7）：有它才能把 `1005` 判成「**模型**不在套餐内」。
    /// 兼容 `extra.plan` 是字符串或 `{name|plan_name|type}` 对象两种形态。
    pub error_plan: Option<String>,
    /// P2-5：上游是否只发了裸 `data: [DONE]`（无命名 `done` 事件）。
    /// 由 [`SoloParser`] 识别，[`emit`] 据此置 `saw_done` 并补发唯一归一化 `[DONE]`。
    pub(crate) bare_done: bool,
}

/// 增量 SSE 解析器：跨 chunk 保留未完成的行与未结束的事件。
///
/// 缓冲**按字节**保存：网络分片可能把同一个多字节字符切成两半，先转成 `String`
/// 再拼接会得到替换字符（U+FFFD）并污染正文。
#[derive(Debug, Default)]
pub struct SoloParser {
    buffer: Vec<u8>,
    event: String,
    data: String,
}

impl SoloParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// 喂入一段字节，返回本次解析出的完整事件（可能为空）。
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<SoloEvent> {
        self.buffer.extend_from_slice(chunk);
        let mut events = Vec::new();
        // 逐字节找换行，避免把不完整的行当作完整行解析。
        while let Some(index) = self.buffer.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=index).collect();
            let line = String::from_utf8_lossy(&line[..line.len() - 1]);
            if let Some(event) = self.scan_line(line.trim_end_matches('\r')) {
                events.push(event);
            }
        }
        events
    }

    /// 流结束后冲刷：把没有以空行收尾的最后一个事件也解析出来。
    pub fn finish(&mut self) -> Vec<SoloEvent> {
        let mut events = Vec::new();
        if !self.buffer.is_empty() {
            let tail = std::mem::take(&mut self.buffer);
            let tail = String::from_utf8_lossy(&tail).to_string();
            for line in tail.lines() {
                if let Some(event) = self.scan_line(line.trim_end_matches('\r')) {
                    events.push(event);
                }
            }
        }
        if !self.event.is_empty() || !self.data.is_empty() {
            events.push(self.build_event());
        }
        events
    }

    /// 处理一行；返回 `Some` 表示一个事件已收尾（遇到空行）。
    fn scan_line(&mut self, line: &str) -> Option<SoloEvent> {
        if line.is_empty() {
            if self.event.is_empty() && self.data.is_empty() {
                return None;
            }
            return Some(self.build_event());
        }
        // `id:N` / `retry:` 等字段对本网关无意义，忽略即可。
        if let Some(rest) = line.strip_prefix("event:") {
            self.event = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("data:") {
            self.data.push_str(rest);
        }
        None
    }

    fn build_event(&mut self) -> SoloEvent {
        let event = std::mem::take(&mut self.event);
        let data = std::mem::take(&mut self.data);
        let mut parsed = parse_event(&event, &data);
        // P2-5：裸 `data: [DONE]`（允许前后空白）是上游的正常收尾信号。
        // 归一到独立事件名，避免落入正文臂被当成普通文本。
        if data.trim() == "[DONE]" {
            parsed.bare_done = true;
            parsed.event = "bare_done".to_string();
        }
        parsed
    }
}

/// 把一个事件的正文 / 思考字段读出来（issue #154 B05）。
///
/// 审计 §B05 列的四种承载方式全接：`response` / `thought`（`output`、`thought` 事件）、
/// 泛化 `content`、`message`（字符串或 `{content}`）、`delta`（字符串或
/// `{content, reasoning_content}`）。返回 `(正文, 思考)`；都为空表示这条事件不带内容
/// （`metadata` / `timing_cost` 之类）。
fn content_fields(object: &Map<String, Value>) -> (String, String) {
    let mut content = String::new();
    let mut reasoning = String::new();
    let read_str = |value: Option<&Value>| -> String {
        value.and_then(Value::as_str).unwrap_or("").to_string()
    };

    for key in ["response", "content", "message", "delta"] {
        let Some(value) = object.get(key) else {
            continue;
        };
        match value {
            Value::String(text) => {
                if content.is_empty() {
                    content = text.clone();
                }
            }
            Value::Object(inner) => {
                if content.is_empty() {
                    content = read_str(inner.get("content"));
                }
                if reasoning.is_empty() {
                    reasoning = read_str(inner.get("reasoning_content"));
                }
            }
            _ => {}
        }
    }
    (content, reasoning)
}

/// 正文里的 `{"reasoning_content": …}` 对象（issue #154 B05）。
///
/// 部分上游把思考塞进正文当 JSON 文本发。这里只认**整段就是一个可解析对象**的情况：
/// 分片流里的半截 JSON 解析失败 ⇒ 原样当正文，绝不做裁剪（否则会吃掉用户可见内容）。
fn split_inline_reasoning(text: &str) -> Option<(String, String)> {
    let trimmed = text.trim();
    if !trimmed.starts_with('{') {
        return None;
    }
    let value: Value = serde_json::from_str(trimmed).ok()?;
    let object = value.as_object()?;
    let reasoning = object.get("reasoning_content").and_then(Value::as_str)?;
    let content = object
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Some((content, reasoning.to_string()))
}

/// 思考去重闸门（issue #154 B05 / P2-4）。
///
/// 两种上游行为都要吃：
/// 1. **累计重发**：每帧把「到目前为止的全部思考」再发一遍 ⇒ 只发新增后缀；
/// 2. **增量帧完全重复**：与紧邻的上一帧逐字节相同 ⇒ 一个字节都不再发。
///
/// # 为什么不能用 `incoming.starts_with(emitted)` / `emitted.contains(incoming)`
///
/// - 旧实现把 `emitted` 截断成「最近 8KB」，截断后它不再是完整前缀，
///   `starts_with` 恒假 ⇒ 累计帧整段重发（8KB 窗口与完整前缀判据互相打架）；
/// - `contains` 会把「历史上出现过、但本帧是新增量」的短词（如 `world`）误吞。
///
/// 因此维护三个量：
/// - `emitted_len`：逻辑上已下发的**总字节数**（不随窗口截断，累计帧据此定位后缀）；
/// - `tail`：已下发内容最近 [`Self::WINDOW`] 字节（char 边界安全），校验累计重叠段；
/// - `last_frame`：紧邻上一帧原文（按窗口截断），只用于「完全重复增量帧」判定。
///
/// 内存恒定在约 2×WINDOW（`tail` + `last_frame`），不随思考长度线性增长。
#[derive(Debug, Default)]
struct ReasoningGate {
    emitted_len: usize,
    tail: String,
    last_frame: String,
}

impl ReasoningGate {
    const WINDOW: usize = 8 * 1024;

    /// 返回本帧应当下发的**新增**思考；空串表示纯重复。
    fn take(&mut self, incoming: &str) -> String {
        if incoming.is_empty() {
            return String::new();
        }
        // ① 累计重发：incoming 以已发内容为前缀（用保留的 tail 校验重叠段）。
        if self.is_cumulative(incoming) {
            // is_cumulative 已确认 emitted_len 是 incoming 的 char 边界。
            let suffix = incoming[self.emitted_len..].to_string();
            self.remember_cumulative(incoming);
            return suffix;
        }
        // ② 增量帧完全重复：只跳过与「紧邻上一帧」逐字节相等的帧。
        if incoming == self.last_frame {
            return String::new();
        }
        // ③ 新的增量内容（上游重开一段思考 / 历史词再次出现）：照发并追加。
        self.remember_incremental(incoming);
        incoming.to_string()
    }

    /// 判断 `incoming` 是否为「已发累计内容 + 新增后缀」。
    ///
    /// 不依赖完整前缀（窗口外的旧字节已丢弃）：只校验 `incoming` 中结束于
    /// `emitted_len` 的那段重叠字节等于保留的 `tail`。`emitted_len` 必须落在
    /// `incoming` 的 char 边界上，否则保守按增量处理（避免切片 panic / 错切多字节字符）。
    fn is_cumulative(&self, incoming: &str) -> bool {
        if incoming.len() < self.emitted_len {
            return false;
        }
        if !incoming.is_char_boundary(self.emitted_len) {
            return false;
        }
        if self.tail.is_empty() {
            // 首帧（emitted_len == 0）天然是累计起点。
            return self.emitted_len == 0;
        }
        let overlap = self.tail.len().min(self.emitted_len);
        let start = self.emitted_len - overlap;
        incoming
            .get(start..self.emitted_len)
            .is_some_and(|segment| segment == self.tail)
    }

    /// 累计帧：`incoming` 本身就是完整累计文本，直接刷新长度与窗口。
    fn remember_cumulative(&mut self, incoming: &str) {
        self.emitted_len = incoming.len();
        let windowed = window_tail(incoming, Self::WINDOW);
        self.tail = windowed.clone();
        self.last_frame = windowed;
    }

    /// 增量帧：把本帧追加到逻辑流末尾，`emitted_len` 累加，`tail` 滚动截断。
    fn remember_incremental(&mut self, incoming: &str) {
        self.emitted_len = self.emitted_len.saturating_add(incoming.len());
        self.tail.push_str(incoming);
        if self.tail.len() > Self::WINDOW {
            let mut cut = self.tail.len() - Self::WINDOW;
            while cut < self.tail.len() && !self.tail.is_char_boundary(cut) {
                cut += 1;
            }
            self.tail = self.tail[cut..].to_string();
        }
        self.last_frame = window_tail(incoming, Self::WINDOW);
    }
}

/// 取字符串末尾最多 `window` 字节，并把切点回退到 char 边界（不切断 UTF-8 字符）。
fn window_tail(text: &str, window: usize) -> String {
    if text.len() <= window {
        return text.to_string();
    }
    let mut cut = text.len() - window;
    while cut < text.len() && !text.is_char_boundary(cut) {
        cut += 1;
    }
    text[cut..].to_string()
}

/// 把 `(event, data)` 解析为 [`SoloEvent`]。
fn parse_event(event: &str, data: &str) -> SoloEvent {
    let mut parsed = SoloEvent {
        event: event.trim().to_string(),
        ..SoloEvent::default()
    };
    if data.is_empty() {
        return parsed;
    }
    let Ok(raw) = serde_json::from_str::<Value>(data) else {
        return parsed;
    };
    let Some(object) = raw.as_object() else {
        return parsed;
    };

    match parsed.event.as_str() {
        // `llm_utils_chat` 用 `output`；`create_agent_task` 用 `thought`。两者都接，
        // 这样上游换端点时不必改代码。
        // `llm_utils_chat` 用 `output`；`create_agent_task` 用 `thought`；部分上游
        // 干脆**不给事件名**（审计 §B05：无名事件里的文本同样是答案）。
        "output" | "thought" | "content" | "message" | "delta" | "" => {
            let (mut content, mut reasoning) = content_fields(object);
            if content.is_empty() {
                content = object
                    .get("thought")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
            }
            if let Some(text) = object.get("reasoning_content").and_then(Value::as_str) {
                reasoning.push_str(text);
            }
            // 正文里的 `{"reasoning_content": …}`（审计 §B05）。
            if let Some((body, think)) = split_inline_reasoning(&content) {
                content = body;
                reasoning.push_str(&think);
            }
            parsed.response = content;
            parsed.reasoning = reasoning;
            if let Some(calls) = object.get("tool_calls") {
                if !calls.is_null() {
                    parsed.tool_calls = Some(calls.clone());
                }
            }
        }
        "token_usage" => {
            parsed.usage = Some(TokenUsage::from_value(&raw));
        }
        "metadata" => {
            parsed.cache_pool_assigned = cache_pool_assigned(object);
        }
        "done" => {
            // ★ issue #154 A02：上游触顶报 `max_tokens`，OpenAI 客户端只认 `length`。
            parsed.finish_reason = normalize_finish_reason(
                object
                    .get("finish_reason")
                    .and_then(Value::as_str)
                    .unwrap_or("stop"),
            );
        }
        "turn_completion" => {
            parsed.finish_reason = "stop".to_string();
        }
        "error" => {
            parsed.error_code = object.get("code").and_then(Value::as_i64);
            parsed.error_message = object
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("上游返回了未描述的错误")
                .to_string();
            // issue #154 D7：`extra.plan` 是「这条 1005 只限某模型」的唯一证据。
            parsed.error_plan = object
                .get("extra")
                .and_then(|extra| extra.get("plan"))
                .and_then(plan_name_of);
        }
        _ => {}
    }
    parsed
}

/// 上游 `tool_calls` 的**增量累加器**（issue #172）。
///
/// SOLO 的 `tool_calls` 是**逐帧增量**：第一帧给 `id` + `function.name`，后续帧只给
/// `function.arguments`（`id` 与 `name` 缺省或为空串）。改造前每一帧各自转换后
/// **直接输出 / 追加**，同一个调用就落成两条残缺记录 —— 「有名无参」+「无名有参」。
/// 客户端会把两条都判成非法调用（`arguments: ""` 解析失败、`name: ""` 找不到函数），
/// 于是 Trae 线只能当纯对话用，agent 的工具链完全跑不动。
///
/// 槽位号是**对客户端稳定**的 `index`（按首次出现顺序分配），与上游 `index` 解耦：
/// 上游可以不给 `index`，但 OpenAI / Anthropic 的流式分片必须靠 `index` 才能拼回一条。
#[derive(Debug, Default)]
struct ToolCallAccumulator {
    slots: Vec<ToolCallSlot>,
    /// 上游 `index` → 槽位号。
    by_upstream: HashMap<i64, usize>,
    /// 上游 `id` → 槽位号（重放同一帧时不能新开一条调用）。
    by_id: HashMap<String, usize>,
    /// 最近落位的槽位：上游既不给 `index` 也不给 `id` 的帧视为**续写**它。
    last: Option<usize>,
}

#[derive(Debug, Default)]
struct ToolCallSlot {
    id: String,
    name: String,
    arguments: String,
    /// 是否已经向客户端开过帧（流式路径只在首帧发 `id` / `type`）。
    announced: bool,
}

/// 一条上游调用**在本帧新增**的字段（已去重：重复帧不会重复下发）。
#[derive(Debug, Default)]
struct Absorbed {
    slot: usize,
    id: Option<String>,
    name: String,
    arguments: String,
}

impl ToolCallAccumulator {
    fn push_slot(&mut self) -> usize {
        self.slots.push(ToolCallSlot::default());
        self.slots.len() - 1
    }

    /// ★ issue #154 B03：是否有**残缺**调用（缺函数名，或 arguments 不是合法 JSON）。
    ///
    /// 流被截断时上游只发了一半 `arguments` —— 这种调用发给客户端就是「照坏 JSON 执行」，
    /// 比直接报 502 危险得多。
    fn has_incomplete(&self) -> bool {
        self.slots.iter().any(|slot| {
            let name_missing = slot.name.trim().is_empty();
            let args = slot.arguments.trim();
            let args_broken = !args.is_empty() && serde_json::from_str::<Value>(args).is_err();
            name_missing || args_broken
        })
    }

    /// 定位这条上游调用该落在哪个槽位。
    fn slot_of(&mut self, call: &Value) -> usize {
        if let Some(index) = call.get("index").and_then(Value::as_i64) {
            let slot = match self.by_upstream.get(&index) {
                Some(&slot) => slot,
                None => {
                    let slot = self.push_slot();
                    self.by_upstream.insert(index, slot);
                    slot
                }
            };
            self.last = Some(slot);
            return slot;
        }
        /* 没有 `index`：带非空 `id` 的是**新**调用（除非这个 id 已经出现过 ——
        那是整帧重放），否则是在续写上一次的调用（实测上游第二帧只给 `arguments`）。
        这条判据是「不给 index 也不给 id 就无法区分并行调用」的已知边界，比按帧
        新建槽位安全得多。 */
        let id = call.get("id").and_then(Value::as_str).unwrap_or("");
        if !id.is_empty() {
            if let Some(&slot) = self.by_id.get(id) {
                self.last = Some(slot);
                return slot;
            }
        } else if let Some(slot) = self.last {
            return slot;
        }
        let slot = self.push_slot();
        self.last = Some(slot);
        slot
    }

    /// 吸收一帧里的一条上游调用，返回本帧新增的字段。
    fn absorb(&mut self, call: &Value) -> Absorbed {
        let slot = self.slot_of(call);
        // 上游两种键名都出现过（`function_call` 是 SOLO 原生的）。
        let function = call
            .get("function")
            .or_else(|| call.get("function_call"))
            .cloned()
            .unwrap_or(Value::Null);
        let mut absorbed = Absorbed {
            slot,
            ..Absorbed::default()
        };

        let id = call.get("id").and_then(Value::as_str).unwrap_or("");
        if !id.is_empty() && self.slots[slot].id.is_empty() {
            self.slots[slot].id = id.to_string();
            self.by_id.insert(id.to_string(), slot);
            absorbed.id = Some(id.to_string());
        }

        let name = function.get("name").and_then(Value::as_str).unwrap_or("");
        if !name.is_empty() {
            /* 名字可能分帧发（少见）也可能整帧重复发（常见）：只下发**真正新增**
            的那一段，否则客户端会把名字拼成 `get_weatherget_weather`。 */
            let known = self.slots[slot].name.clone();
            if let Some(tail) = name.strip_prefix(known.as_str()) {
                absorbed.name = tail.to_string();
                self.slots[slot].name = name.to_string();
            } else if !known.starts_with(name) {
                absorbed.name = name.to_string();
                self.slots[slot].name.push_str(name);
            }
        }

        if let Some(arguments) = function.get("arguments") {
            // 上游偶尔把参数直接给成对象，统一成字符串再累加（参数必须逐段拼接）。
            let text = match arguments {
                Value::String(text) => text.clone(),
                Value::Null => String::new(),
                other => other.to_string(),
            };
            /* 整帧重放（同 id 同 name 同参数）不能重复拼接 —— 否则参数会变成
            `{}{}`，客户端解析必然失败。逐段增量不会与已累积值完全相等，所以这条
            判据只吃掉重放，不吃正常拼接。 */
            if !text.is_empty() && self.slots[slot].arguments != text {
                self.slots[slot].arguments.push_str(&text);
                absorbed.arguments = text;
            }
        }

        absorbed
    }

    /// 非流式用：把一帧里的调用全部吸收（不关心「本帧新增」，收尾时统一取 [`merged`]）。
    ///
    /// [`merged`]: ToolCallAccumulator::merged
    fn absorb_all(&mut self, value: &Value) {
        if let Some(calls) = value.as_array() {
            for call in calls {
                self.absorb(call);
            }
        }
    }

    /// 是否真的产出过调用（空帧不算）。
    fn has_calls(&self) -> bool {
        self.slots
            .iter()
            .any(|slot| !slot.id.is_empty() || !slot.name.is_empty() || !slot.arguments.is_empty())
    }

    /// 流式：把一帧上游 `tool_calls` 转成 OpenAI `delta.tool_calls` 分片。
    ///
    /// 每个槽位只在**首帧**带 `id` / `type`，之后只带 `function` 里新增的部分 ——
    /// 与 OpenAI 官方的增量形状一致，客户端按 `index` 拼接。
    fn streaming_deltas(&mut self, value: &Value) -> Vec<Value> {
        let Some(calls) = value.as_array() else {
            return Vec::new();
        };
        let mut entries = Vec::with_capacity(calls.len());
        for call in calls {
            let absorbed = self.absorb(call);
            let slot = &mut self.slots[absorbed.slot];
            let has_payload = absorbed.id.is_some()
                || !absorbed.name.is_empty()
                || !absorbed.arguments.is_empty();
            // 纯重复帧不下发空分片（否则客户端会看到一串空 tool_calls 增量）。
            if slot.announced && !has_payload {
                continue;
            }
            let mut entry = Map::new();
            entry.insert("index".into(), json!(absorbed.slot));
            if !slot.announced {
                slot.announced = true;
                entry.insert("type".into(), json!("function"));
                /* `id` 是 Anthropic `tool_use` 块的必要字段：上游首帧通常带，
                缺省时补一个稳定值，不能让客户端拿到空 id（那正是 #172 的第二条残缺记录）。 */
                let id = if slot.id.is_empty() {
                    format!("call_{}", absorbed.slot)
                } else {
                    slot.id.clone()
                };
                entry.insert("id".into(), json!(id));
            } else if let Some(id) = absorbed.id {
                // 晚到的真 id 补发一次；已开的块不会被重命名，但非流式客户端会读到它。
                entry.insert("id".into(), json!(id));
            }
            let mut function = Map::new();
            if !absorbed.name.is_empty() {
                function.insert("name".into(), json!(absorbed.name));
            }
            if !absorbed.arguments.is_empty() {
                function.insert("arguments".into(), json!(absorbed.arguments));
            }
            if !function.is_empty() {
                entry.insert("function".into(), Value::Object(function));
            }
            entries.push(Value::Object(entry));
        }
        entries
    }

    /// 非流式：把累加结果拼成 `message.tool_calls`（每条都是**完整**调用）。
    fn merged(&self) -> Vec<Value> {
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| {
                !slot.id.is_empty() || !slot.name.is_empty() || !slot.arguments.is_empty()
            })
            .map(|(index, slot)| {
                let id = if slot.id.is_empty() {
                    format!("call_{index}")
                } else {
                    slot.id.clone()
                };
                json!({
                    "id": id,
                    "type": "function",
                    "function": { "name": slot.name, "arguments": slot.arguments },
                })
            })
            .collect()
    }
}

/// 上游 `finish_reason` → OpenAI 值（issue #154 A02）。
///
/// 实测上游在触顶时会报 `max_tokens`（部分产品线报 `length`）；OpenAI 客户端只认
/// `length`，其余值会被当成「未知原因」而不做截断处理（例如不提示用户被截断）。
/// 其它原因（`stop` / `tool_calls` / `content_filter`）原样透传。
pub(crate) fn normalize_finish_reason(raw: &str) -> String {
    match raw.trim() {
        "max_tokens" | "max_output_tokens" | "length" => "length".to_string(),
        other => other.to_string(),
    }
}

/// 结束原因合并：**`length` 不能被随后的 `stop` 覆盖**。
///
/// 上游常见 `done`（`finish_reason=max_tokens`）+ `turn_completion`（无原因 ⇒ `stop`）
/// 连发；后者只是收尾确认，若直接覆盖，客户端会把「被截断」看成「正常结束」。
fn merge_finish_reason(current: &str, incoming: &str) -> String {
    if current == "length" && (incoming.is_empty() || incoming == "stop") {
        return "length".to_string();
    }
    if incoming.is_empty() {
        return current.to_string();
    }
    incoming.to_string()
}

/// 工具调用存在时，`finish_reason` 必须是 `tool_calls`。
///
/// 上游 `done` 事件固定报 `stop`，于是客户端拿到 `stop_reason=end_turn` 就把工具结果
/// 丢弃（issue #172 的 Anthropic 侧症状）。`length` / `content_filter` 等其它原因不覆盖。
fn promote_tool_finish(finish: &str, has_calls: bool) -> String {
    if has_calls && (finish.is_empty() || finish == "stop") {
        return "tool_calls".to_string();
    }
    finish.to_string()
}

/// 构造一个 OpenAI `chat.completion.chunk` 的 `data:` 行。
fn chunk_line(
    chat_id: &str,
    model: &str,
    delta: Value,
    finish_reason: &str,
    usage: Option<TokenUsage>,
) -> String {
    let mut choice = Map::new();
    choice.insert("index".into(), json!(0));
    choice.insert("delta".into(), delta);
    if !finish_reason.is_empty() {
        choice.insert("finish_reason".into(), json!(finish_reason));
    }
    let mut chunk = Map::new();
    chunk.insert("id".into(), json!(chat_id));
    chunk.insert("object".into(), json!("chat.completion.chunk"));
    chunk.insert("created".into(), json!(now_secs()));
    chunk.insert("model".into(), json!(model));
    chunk.insert("choices".into(), json!([Value::Object(choice)]));
    if let Some(usage) = usage.filter(|usage| usage.is_meaningful()) {
        chunk.insert("usage".into(), usage.to_openai());
    }
    format!("data: {}\n\n", Value::Object(chunk))
}

/// `data: [DONE]\n\n`。
fn done_line() -> &'static str {
    "data: [DONE]\n\n"
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// 一次流式转换的结果。
#[derive(Debug, Clone, Default)]
pub struct StreamOutcome {
    /// 上游报错时的 `(code, message)`。
    pub error: Option<SoloFailure>,
    /// 实测用量（用于账本与日志）。
    pub usage: TokenUsage,
    /// 是否见过结束标记。
    pub saw_done: bool,
    /// ★ issue #129：**错误帧是否已经发出**。
    ///
    /// 上游显式发 `error` 事件时由 [`emit`] 置位；上游**断流**（`Err`）时没有事件可转，
    /// 由 [`stream_convert`] 收尾时补一条标准错误帧 —— 否则「断流」与「模型正常说完」
    /// 在客户端看来是同一个字节序列（都只有 `[DONE]`），用户只看到半句话。
    pub error_frame_sent: bool,
}

/// 流式转换的跨帧状态（issue #154 B03 / B05）。
///
/// 这些字段必须跨事件存活：工具调用要累加、思考要去重、文本标签要跨分片拼接。
/// 把它们收进一个结构体，是为了让 [`emit`] 不再挂 9 个 `&mut` 参数 —— 那正是
/// 「新增一个状态就要改三处调用点」的起源。
#[derive(Debug, Default)]
struct StreamState {
    pending_usage: Option<TokenUsage>,
    tools: ToolCallAccumulator,
    /// 已解析、**还没下发**的工具增量：等调用完整（或收尾）再发。
    ///
    /// ★ 为什么要压着：`finish_reason=length` 时截断的调用**不能发**（审计 §B03）。
    /// 边收边发就收不回来了，只能等收尾那一刻再决定发不发。
    tool_pending: Vec<Value>,
    reasoning: ReasoningGate,
    text_tools: super::text_tools::TextToolScanner,
    /// P2-6：本请求是否允许扫描正文里的文本工具标签。
    ///
    /// 流开始时按「请求声明了 tools（`tools`/`functions` 非空且 `tool_choice` 非 `none`）
    /// 且模型/环境开关允许」计算；`false` 时正文原样透传，不做标签解析。
    text_tool_scan: bool,
}

impl StreamState {
    /// 最新的调用是否已完整（名字非空 + 参数是合法 JSON）——完整就立刻放行。
    fn last_call_complete(&self) -> bool {
        match self.tools.slots.last() {
            None => true,
            Some(slot) => {
                if slot.name.trim().is_empty() {
                    return false;
                }
                let args = slot.arguments.trim();
                args.is_empty() || serde_json::from_str::<Value>(args).is_ok()
            }
        }
    }
}

/// P2-6：请求体是否声明了可用工具（`tools` / `functions` 非空，且 `tool_choice` 非 `none`）。
///
/// 供调用方（routes 流式入口）在流开始时计算 [`StreamState::text_tool_scan`]：
/// 只有「请求确实带了工具」时，才值得把正文里的文本标签还原成调用。
pub(crate) fn request_declares_tools(body: &Value) -> bool {
    let has_tools = body
        .get("tools")
        .and_then(Value::as_array)
        .is_some_and(|tools| !tools.is_empty())
        || body
            .get("functions")
            .and_then(Value::as_array)
            .is_some_and(|functions| !functions.is_empty());
    if !has_tools {
        return false;
    }
    let Some(choice) = body.get("tool_choice") else {
        return true;
    };
    // 字符串形式："none" 明确不要工具（OpenAI / 多数兼容协议）。
    if let Some(choice) = choice.as_str() {
        return !choice.eq_ignore_ascii_case("none");
    }
    // 对象形式（Anthropic 风格 {"type":"none"}）。
    if let Some(kind) = choice.get("type").and_then(Value::as_str) {
        return !kind.eq_ignore_ascii_case("none");
    }
    true
}

/// P2-6：综合「请求声明工具」与「模型/环境开关」决定是否扫描正文文本标签。
///
/// 两个条件必须同时成立：调用方先按原始请求体算出 [`request_declares_tools`]，
/// 再与模型 / env 门控（[`super::text_tools::text_tool_scan_enabled`]）取 AND。
pub(crate) fn text_tool_scan_with(declares_tools: bool, model: &str) -> bool {
    declares_tools && super::text_tools::text_tool_scan_enabled(model)
}

pub type UpstreamByteStream =
    std::pin::Pin<Box<dyn futures_util::Stream<Item = Result<Bytes, reqwest::Error>> + Send>>;

/// 流式首帧窥探结果（用于在发送 HTTP 200 头前拦截 `4001` / `4023` function 不匹配）。
pub enum PeekedFirstFrame {
    FunctionMismatch(SoloFailure),
    Ready {
        prefix: Vec<Bytes>,
        stream: UpstreamByteStream,
    },
}

/// 在发送响应头前读取首个（或 metadata 后的第一个）SOLO SSE 事件；
/// 若上游因 `function` 白名单拒绝（`4001` / `4023`），截获并交由上层切换下一个候选 `function`。
pub async fn peek_function_mismatch(
    response: reqwest::Response,
    capture: Option<&super::capture::Capture>,
) -> PeekedFirstFrame {
    let mut stream: UpstreamByteStream = Box::pin(response.bytes_stream());
    let mut parser = SoloParser::new();
    let mut prefix: Vec<Bytes> = Vec::new();
    let mut total_bytes = 0usize;
    let mut saw_metadata_only = false;

    loop {
        let wait = if saw_metadata_only {
            std::time::Duration::from_secs(5)
        } else {
            std::time::Duration::from_secs(20)
        };
        let chunk = match tokio::time::timeout(wait, stream.next()).await {
            Ok(Some(Ok(chunk))) => chunk,
            Ok(None) => {
                // Flush trailing frame without final blank line on clean EOF.
                for event in parser.finish() {
                    if event.event == "error" && matches!(event.error_code, Some(4001 | 4023)) {
                        if let Some(capture) = capture {
                            for item in &prefix {
                                capture.append("_upstream_resp.ndjson", item);
                            }
                        }
                        return PeekedFirstFrame::FunctionMismatch(SoloFailure {
                            code: event.error_code.unwrap_or(4001),
                            message: event.error_message,
                            plan: event.error_plan,
                        });
                    }
                    if event.event != "metadata" {
                        break;
                    }
                }
                return PeekedFirstFrame::Ready { prefix, stream };
            }
            _ => return PeekedFirstFrame::Ready { prefix, stream },
        };
        total_bytes = total_bytes.saturating_add(chunk.len());
        prefix.push(chunk.clone());

        let events = parser.feed(&chunk);
        let mut saw_complete_non_meta = false;
        for event in events {
            match event.event.as_str() {
                "metadata" => {
                    saw_metadata_only = true;
                }
                "error" if matches!(event.error_code, Some(4001 | 4023)) => {
                    if let Some(capture) = capture {
                        for item in &prefix {
                            capture.append("_upstream_resp.ndjson", item);
                        }
                    }
                    return PeekedFirstFrame::FunctionMismatch(SoloFailure {
                        code: event.error_code.unwrap_or(4001),
                        message: event.error_message,
                        plan: event.error_plan,
                    });
                }
                _ => {
                    saw_complete_non_meta = true;
                    break;
                }
            }
        }
        if saw_complete_non_meta || prefix.len() >= 4 || total_bytes >= 64 * 1024 {
            return PeekedFirstFrame::Ready { prefix, stream };
        }
    }
}

/// 把上游响应体流式转换为 OpenAI SSE，逐块送入 `sender`。
///
/// **总是**以 `data: [DONE]` 收尾（除非发送端已被对端丢弃），保证客户端不会悬挂。
///
/// `capture` 为抓取旁路句柄（[`super::capture::Capture`]）：`Some` 时上游原始流
/// 逐块追加落盘 `<编号>_upstream_resp.ndjson`，`None` 表示未开启抓取。
pub async fn stream_convert(
    response: reqwest::Response,
    sender: mpsc::Sender<Result<Bytes, io::Error>>,
    chat_id: &str,
    model: &str,
    capture: Option<&super::capture::Capture>,
    // 对外错误策略（issue #154 D5 / D7）：会话过期是否报 401、`1005` 是否按 `extra.plan`
    // 判成模型级。默认全关（保持 429 与整号限额）。
    policy: super::pool::ClientPolicy,
    // ★ P2-6：原始请求体是否声明了可用工具（`routes` 用 [`request_declares_tools`] 算好）。
    // 未声明 ⇒ 正文里的 `<tool_call>` 之类只是文本，不还原成调用。
    declares_tools: bool,
) -> StreamOutcome {
    stream_convert_from_parts(
        Vec::new(),
        Box::pin(response.bytes_stream()),
        sender,
        chat_id,
        model,
        capture,
        policy,
        declares_tools,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
#[allow(clippy::field_reassign_with_default)]
pub async fn stream_convert_from_parts(
    prefix: Vec<Bytes>,
    stream: UpstreamByteStream,
    sender: mpsc::Sender<Result<Bytes, io::Error>>,
    chat_id: &str,
    model: &str,
    capture: Option<&super::capture::Capture>,
    policy: super::pool::ClientPolicy,
    declares_tools: bool,
) -> StreamOutcome {
    let mut parser = SoloParser::new();
    let mut outcome = StreamOutcome::default();
    let mut cache_pool_assigned: Option<bool> = None;
    // ★ issue #172 / #154：跨帧状态（用量、工具累加、思考去重、文本标签扫描）。
    let mut state = StreamState::default();
    // P2-6：两个条件同时成立才扫 —— 请求声明了 tools，且模型/环境开关允许。
    state.text_tool_scan = text_tool_scan_with(declares_tools, model);
    let mut stream = futures_util::stream::iter(prefix.into_iter().map(Ok)).chain(stream);

    while let Some(item) = stream.next().await {
        let chunk = match item {
            Ok(chunk) => chunk,
            Err(error) => {
                /* 上游中途断流：不是「模型说完了」，必须让客户端收到**可重试**的错误。
                ★ issue #129：这里记 **502** 而不是 `0` —— `(code, message)` 的 `code`
                会进 `classify_solo`，`0` 落到 `TraeErrKind::None`（= 不冷却）。
                断流的真实语义是链路故障（5xx / 熔断域），必须从源头就带上 502，
                不能指望下游的 `outward_status` 兜底：那条兜底只在文案也认不出类别时
                生效，一旦断流文案里撞上分类关键词，语义就会被抢走。 */
                if outcome.error.is_none() {
                    outcome.error = Some(SoloFailure {
                        code: 502,
                        message: format!("上游连接中断：{error}"),
                        plan: None,
                    });
                }
                break;
            }
        };
        // 抓取（诊断旁路）：上游原始流逐块追加，**先于解析** —— 解析失败也有据可查。
        if let Some(capture) = capture {
            capture.append("_upstream_resp.ndjson", &chunk);
        }
        for event in parser.feed(&chunk) {
            if let Some(assigned) = event.cache_pool_assigned {
                cache_pool_assigned = Some(assigned);
            }
            if emit(
                &event,
                sender.clone(),
                chat_id,
                model,
                &mut state,
                &mut outcome,
                cache_pool_assigned,
                policy,
            )
            .await
            .is_err()
            {
                // 客户端已断开：停止转换，不再补发任何内容。
                return outcome;
            }
        }
    }

    for event in parser.finish() {
        if let Some(assigned) = event.cache_pool_assigned {
            cache_pool_assigned = Some(assigned);
        }
        if emit(
            &event,
            sender.clone(),
            chat_id,
            model,
            &mut state,
            &mut outcome,
            cache_pool_assigned,
            policy,
        )
        .await
        .is_err()
        {
            return outcome;
        }
    }

    /* ★ issue #154 B03：EOF 却没见过结束标记（`done` / `turn_completion`）——
    上游把流截断在半路，工具调用就是**半截 JSON**。改造前这里直接补 `[DONE]`，
    客户端会当成「说完了」拿坏调用去执行；现在记 502（可重试域），
    由下方统一补错误帧，让客户端重试而不是执行半截调用。 */
    if !outcome.saw_done && outcome.error.is_none() {
        mark_truncated(&mut outcome);
    }

    /* ★ issue #129 §3.3：上游**断流**（`Err`）没有 `error` 事件可转 ⇒ 在这里补一条
    标准错误帧。改造前只补 `[DONE]`，客户端拿到的是「模型说完了」，
    既不报错也不重试 —— 用户只看到半句话；工具调用场景下还会拿半截 JSON 去执行。 */
    if !outcome.error_frame_sent {
        if let Some(failure) = outcome.error.as_ref() {
            let error = super::pool::client_error_of_plan(
                failure.code,
                &failure.message,
                failure.plan.as_deref(),
                policy,
            );
            let mut payload = json!({
                "error": {
                    "message": error.message,
                    "type": error.kind,
                    "code": error.status,
                }
            });
            // issue #154 D5：会话过期带 `relogin_required`，让前端渲染「去重新登录」。
            if super::pool::classify_solo(failure.code, &failure.message).relogin_required() {
                payload["error"]["relogin_required"] = json!(true);
            }
            if sender
                .send(Ok(Bytes::from(format!("data: {payload}\n\n"))))
                .await
                .is_err()
            {
                return outcome;
            }
            outcome.error_frame_sent = true;
        }
    }
    if !outcome.saw_done {
        let _ = sender.send(Ok(Bytes::from(done_line().to_string()))).await;
        outcome.saw_done = true;
    }
    outcome
}

/// EOF 在结束标记之前（issue #154 B03）：记 502，让客户端**重试**而不是执行半截调用。
fn mark_truncated(outcome: &mut StreamOutcome) {
    if !outcome.saw_done && outcome.error.is_none() {
        outcome.error = Some(SoloFailure {
            code: 502,
            message: "上游事件流在结束标记前中断（截断）".to_string(),
            plan: None,
        });
    }
}

/// 非流式：把「半截工具调用」升级成 502（沿用已记录的 502 时不覆盖）。
fn mark_incomplete_tools(error: &mut Option<SoloFailure>, tools: &ToolCallAccumulator) {
    if error.is_none() && tools.has_incomplete() {
        *error = Some(SoloFailure {
            code: 502,
            message: "上游工具调用被截断（arguments 不完整）".to_string(),
            plan: None,
        });
    }
}

/// 把一个事件转成 0..N 个 OpenAI chunk 并发送。返回 `Err` 表示发送端已关闭。
#[allow(clippy::too_many_arguments)]
async fn emit(
    event: &SoloEvent,
    sender: mpsc::Sender<Result<Bytes, io::Error>>,
    chat_id: &str,
    model: &str,
    state: &mut StreamState,
    outcome: &mut StreamOutcome,
    cache_pool_assigned: Option<bool>,
    policy: super::pool::ClientPolicy,
) -> Result<(), ()> {
    match event.event.as_str() {
        "output" | "thought" | "content" | "message" | "delta" | "" => {
            let mut delta = Map::new();
            // P2-6：仅在门控开启、且不是 thought 事件时扫描正文文本标签。
            // thought 事件的文本在 parse_event 里被塞进 response，必须按事件类型排除；
            // reasoning_content 抽出的思考只进 state.reasoning，本就不进 scanner。
            let scan_text_tools =
                state.text_tool_scan && event.event != "thought" && !event.response.is_empty();
            let mut content = String::new();
            if scan_text_tools {
                // ★ issue #154 B03：正文里的文本工具标签先扫描 —— 能还原成调用的就不当正文发。
                let scanned = state.text_tools.feed(&event.response);
                content.push_str(&scanned.text);
                if !scanned.calls.is_empty() {
                    let value = Value::Array(scanned.calls);
                    let deltas = state.tools.streaming_deltas(&value);
                    state.tool_pending.extend(deltas);
                }
            } else if !event.response.is_empty() {
                // 未声明工具 / 模型不允许 / thought 事件：正文原样透传，不做标签解析。
                content.push_str(&event.response);
            }
            if !content.is_empty() {
                delta.insert("content".into(), json!(content));
            }
            // ★ issue #154 B05：思考按内容去重（累计重发只发新增后缀）。
            let reasoning = state.reasoning.take(&event.reasoning);
            if !reasoning.is_empty() {
                delta.insert("reasoning_content".into(), json!(reasoning));
            }
            if let Some(calls) = &event.tool_calls {
                let converted = state.tools.streaming_deltas(calls);
                state.tool_pending.extend(converted);
            }
            // ★ issue #154 B03：调用完整才放行（截断的压到收尾统一丢弃）。
            if state.last_call_complete() && !state.tool_pending.is_empty() {
                let flush = Value::Array(std::mem::take(&mut state.tool_pending));
                delta.insert("tool_calls".into(), flush);
            }
            if delta.is_empty() {
                return Ok(());
            }
            // 正文 chunk 先不带 usage：usage 通常在本事件之后才到。
            let line = chunk_line(
                chat_id,
                model,
                Value::Object(delta),
                "",
                state.pending_usage,
            );
            sender.send(Ok(Bytes::from(line))).await.map_err(|_| ())
        }
        "token_usage" => {
            if let Some(usage) = event.usage {
                let latest =
                    merge_token_usage_with_pool(state.pending_usage, usage, cache_pool_assigned);
                state.pending_usage = Some(latest);
                outcome.usage = latest;
            }
            Ok(())
        }
        "done" | "turn_completion" | "bare_done" => {
            // ★ issue #154 A02：`done` 先到、`turn_completion` 后到时，后者只是收尾确认。
            //   再发一帧会用 `stop` 覆盖 `done` 的 `length`（触顶被客户读成正常结束）。
            // ★ P2-5：`bare_done`（上游只发裸 `data: [DONE]`、全程无命名 done）走同一条
            //   收尾：flush 扣着的半截标签 / 待发调用，补一帧 `finish_reason`（缺省 `stop`），
            //   再发一个归一化 `data: [DONE]`。这样「完整回答 + 裸 DONE」既有正常收尾，
            //   也不会在 EOF 被 `mark_truncated` 追加 502。
            if outcome.saw_done {
                return Ok(());
            }
            let finish = if event.finish_reason.is_empty() {
                "stop"
            } else {
                event.finish_reason.as_str()
            };
            // ★ issue #172：上游固定报 `stop`，有工具调用时必须改口成 `tool_calls`。
            // ★ issue #154 B03：`length` + 调用残缺 ⇒ **丢弃**这些调用（不发坏调用），
            //   并把 `has_calls` 一并按「已丢弃」处理，否则 `finish_reason` 还会指向
            //   一个客户端根本没见过的调用。
            let drop_truncated = drops_truncated_tools(finish, &state.tools);
            if drop_truncated {
                state.tool_pending.clear();
            }
            // 文本标签扫描器可能还扣着半截标签：收尾时原样当正文发出去（不吞内容）。
            let tail = state.text_tools.finish();
            if !tail.text.is_empty() {
                let line = chunk_line(
                    chat_id,
                    model,
                    json!({ "content": tail.text }),
                    "",
                    state.pending_usage,
                );
                sender.send(Ok(Bytes::from(line))).await.map_err(|_| ())?;
            }
            if !state.tool_pending.is_empty() {
                let flush = Value::Array(std::mem::take(&mut state.tool_pending));
                let line = chunk_line(
                    chat_id,
                    model,
                    json!({ "tool_calls": flush }),
                    "",
                    state.pending_usage,
                );
                sender.send(Ok(Bytes::from(line))).await.map_err(|_| ())?;
            }
            let finish = promote_tool_finish(finish, state.tools.has_calls() && !drop_truncated);
            let line = chunk_line(chat_id, model, json!({}), &finish, state.pending_usage);
            sender.send(Ok(Bytes::from(line))).await.map_err(|_| ())?;
            sender
                .send(Ok(Bytes::from(done_line().to_string())))
                .await
                .map_err(|_| ())?;
            outcome.saw_done = true;
            Ok(())
        }
        "error" => {
            let code = event.error_code.unwrap_or(0);
            outcome.error = Some(SoloFailure {
                code,
                message: event.error_message.clone(),
                plan: event.error_plan.clone(),
            });
            /* ★ issue #129：对外形状走 `pool::client_error_of` —— 上游码（1005 / 4008 /
            12153）客户端一个都归不了类，而 `HTTP <status>` 能被它的文本正则命中
            （`429` → `RATE_LIMIT`、`5xx` → `SERVER`，两者都可重试）。
            **上游原文只进日志**，不进对外文案（见 `failover` 模块头）。 */
            let error = super::pool::client_error_of_plan(
                code,
                &event.error_message,
                event.error_plan.as_deref(),
                policy,
            );
            let mut payload = json!({
                "error": {
                    "message": error.message,
                    "type": error.kind,
                    "code": error.status,
                }
            });
            // issue #154 D5：会话过期带标记，前端据此提示「重新登录客户端」。
            if super::pool::classify_solo(code, &event.error_message).relogin_required() {
                payload["error"]["relogin_required"] = json!(true);
            }
            sender
                .send(Ok(Bytes::from(format!("data: {payload}\n\n"))))
                .await
                .map_err(|_| ())?;
            outcome.error_frame_sent = true;
            sender
                .send(Ok(Bytes::from(done_line().to_string())))
                .await
                .map_err(|_| ())?;
            outcome.saw_done = true;
            Ok(())
        }
        // `metadata` / `history` / `timing_cost` 等事件对 OpenAI 客户端无意义，忽略。
        _ => Ok(()),
    }
}
/// 非流式聚合：读完整条事件流，拼成单个 `chat.completion`。
///
/// 返回 `(响应体, 上游错误, 用量)`。上游报错时响应体为 `None`。
///
/// `capture` 同 [`stream_convert`]：`Some` 时上游原始流逐块追加落盘。
/// ★ B03：`finish_reason=length` 时丢弃残缺调用。
///
/// 截断是上游按预算收尾的可解释结束，客户端能自己接上；「流在半路断掉」必须
/// 502（`mark_truncated`）。两者混为一谈会把正常的长输出变成故障。
fn drops_truncated_tools(finish_reason: &str, tools: &ToolCallAccumulator) -> bool {
    finish_reason == "length" && tools.has_incomplete()
}

pub async fn aggregate(
    response: reqwest::Response,
    chat_id: &str,
    model: &str,
    capture: Option<&super::capture::Capture>,
    // ★ P2-6：原始请求体是否声明了可用工具；未声明则不把正文里的文本标签当调用。
    declares_tools: bool,
) -> (Option<Value>, Option<SoloFailure>, TokenUsage) {
    let mut parser = SoloParser::new();
    let mut content = String::new();
    let mut reasoning = String::new();
    let mut finish_reason = "stop".to_string();
    let mut usage = TokenUsage::default();
    let mut cache_pool_assigned: Option<bool> = None;
    let mut error: Option<SoloFailure> = None;
    // ★ issue #172：同一条调用会被拆到多帧 ⇒ 非流式也必须累加后再输出。
    let mut tools = ToolCallAccumulator::default();
    let mut stream = response.bytes_stream();

    let consume = |event: SoloEvent,
                   content: &mut String,
                   reasoning: &mut String,
                   finish_reason: &mut String,
                   usage: &mut TokenUsage,
                   cache_pool_assigned: &mut Option<bool>,
                   error: &mut Option<SoloFailure>,
                   tools: &mut ToolCallAccumulator| {
        match event.event.as_str() {
            "metadata" => {
                if let Some(assigned) = event.cache_pool_assigned {
                    *cache_pool_assigned = Some(assigned);
                }
            }
            "output" | "thought" | "content" | "message" | "delta" | "" => {
                content.push_str(&event.response);
                reasoning.push_str(&event.reasoning);
                if let Some(calls) = &event.tool_calls {
                    tools.absorb_all(calls);
                }
            }
            "token_usage" => {
                if let Some(value) = event.usage {
                    *usage = merge_token_usage_with_pool(Some(*usage), value, *cache_pool_assigned);
                }
            }
            "done" | "turn_completion" => {
                *finish_reason = merge_finish_reason(finish_reason, &event.finish_reason);
            }
            "error" => {
                *error = Some(SoloFailure {
                    code: event.error_code.unwrap_or(0),
                    message: event.error_message,
                    plan: event.error_plan,
                });
            }
            _ => {}
        }
    };

    while let Some(item) = stream.next().await {
        let chunk = match item {
            Ok(chunk) => chunk,
            Err(failure) => {
                if error.is_none() {
                    error = Some(SoloFailure {
                        code: 0,
                        message: format!("上游连接中断：{failure}"),
                        plan: None,
                    });
                }
                break;
            }
        };
        // 抓取（诊断旁路）：与流式路径同一份语义 —— 先落盘，再解析。
        if let Some(capture) = capture {
            capture.append("_upstream_resp.ndjson", &chunk);
        }
        for event in parser.feed(&chunk) {
            consume(
                event,
                &mut content,
                &mut reasoning,
                &mut finish_reason,
                &mut usage,
                &mut cache_pool_assigned,
                &mut error,
                &mut tools,
            );
        }
    }
    for event in parser.finish() {
        consume(
            event,
            &mut content,
            &mut reasoning,
            &mut finish_reason,
            &mut usage,
            &mut cache_pool_assigned,
            &mut error,
            &mut tools,
        );
    }

    // ★ issue #154 B03 / P2-6：正文里的文本工具标签 → 结构化调用（非流式一次性扫描）。
    // 两个条件同时成立才扫：请求声明了 tools（否则标签只是文本），且模型/环境开关允许。
    if text_tool_scan_with(declares_tools, model) {
        let mut scanner = super::text_tools::TextToolScanner::default();
        let scanned = scanner.feed(&content);
        let tail = scanner.finish();
        if !scanned.calls.is_empty() {
            tools.absorb_all(&Value::Array(scanned.calls));
        }
        content = format!("{}{}", scanned.text, tail.text);
    }

    // ★ issue #154 B03：`length` 截断 ⇒ 丢弃残缺调用（截断本身是可解释的结束，
    //   不像「流在半路断掉」那样必须 502 —— 那条在流式路径由 `mark_truncated` 管）。
    let length_truncated = drops_truncated_tools(&finish_reason, &tools);
    if length_truncated {
        tools = ToolCallAccumulator::default();
    } else {
        mark_incomplete_tools(&mut error, &tools);
    }
    if let Some(failure) = error {
        return (None, Some(failure), usage);
    }

    let tool_calls = tools.merged();
    let finish_reason = promote_tool_finish(&finish_reason, !tool_calls.is_empty());

    let mut message = Map::new();
    message.insert("role".into(), json!("assistant"));
    message.insert("content".into(), json!(content));
    if !reasoning.is_empty() {
        message.insert("reasoning_content".into(), json!(reasoning));
    }
    if !tool_calls.is_empty() {
        message.insert("tool_calls".into(), json!(tool_calls));
    }

    let mut response = Map::new();
    response.insert("id".into(), json!(chat_id));
    response.insert("object".into(), json!("chat.completion"));
    response.insert("created".into(), json!(now_secs()));
    response.insert("model".into(), json!(model));
    response.insert(
        "choices".into(),
        json!([{
            "index": 0,
            "message": Value::Object(message),
            "finish_reason": finish_reason,
        }]),
    );
    if usage.is_meaningful() {
        response.insert("usage".into(), usage.to_openai());
    }

    (Some(Value::Object(response)), None, usage)
}

/// `extra.plan` 的三种可接受形态 → 套餐名（issue #154 D7）。
///
/// 只认**明确**的套餐标识：字符串，或对象里的 `name` / `plan_name` / `type`。
/// 数组 / 数字一律当「没有证据」（宁可不升级成模型级，也不误罚）。
fn plan_name_of(plan: &Value) -> Option<String> {
    let name = match plan {
        Value::String(text) => text.clone(),
        Value::Object(map) => ["name", "plan_name", "type"]
            .iter()
            .find_map(|key| map.get(*key).and_then(Value::as_str))
            .unwrap_or("")
            .to_string(),
        _ => String::new(),
    };
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// 流内错误（issue #154 D7）：带上 `extra.plan`，让上层能区分「整号额度用尽」与
/// 「这个模型不在套餐内」。
#[derive(Debug, Clone, PartialEq)]
pub struct SoloFailure {
    pub code: i64,
    pub message: String,
    pub plan: Option<String>,
}

/// 把接收端包装成**字节流**。
///
/// 与 [`body_from_receiver`] 是同一种构造 —— 抽出来是为了让 `/v1/messages` 的
/// Anthropic 转换流能包同一份东西（`AnthropicSseStream` 要的是 `Stream`，
/// 不是 axum 的 `Body`）。两处若各写一份 `unfold`，行为会随重构漂移。
pub fn stream_from_receiver(
    rx: mpsc::Receiver<Result<Bytes, io::Error>>,
) -> impl futures_util::Stream<Item = Result<Bytes, io::Error>> {
    futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    })
}

/// 把接收端包装成 axum 响应体。
pub fn body_from_receiver(rx: mpsc::Receiver<Result<Bytes, io::Error>>) -> Body {
    Body::from_stream(stream_from_receiver(rx))
}

/// OpenAI 形态的错误响应体。
pub fn error_body(code: &str, message: &str) -> Value {
    json!({
        "error": {
            "message": message,
            "type": "api_error",
            "code": code,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser_handles_chunk_split_across_event_boundaries() {
        let mut parser = SoloParser::new();
        let first = parser.feed(b"id:1\nevent:output\ndata:{\"response\":\"he");
        assert!(first.is_empty(), "半截事件不该产出");
        let second = parser.feed(b"llo\"}\n\n");
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].event, "output");
        assert_eq!(second[0].response, "hello");
    }

    #[test]
    fn parser_keeps_multibyte_characters_intact_across_chunks() {
        let mut parser = SoloParser::new();
        let payload = "{\"response\":\"你好\"}";
        let bytes = payload.as_bytes();
        // 在「你」的 UTF-8 中间切开。注意只能切 `bytes`：直接切 `&str` 会 panic
        // （那正是本用例要验证的场景——真实网络分片不会顾及字符边界）。
        let split = payload.find('你').unwrap() + 1;
        let mut head = b"event:output\ndata:".to_vec();
        head.extend_from_slice(&bytes[..split]);
        assert!(parser.feed(&head).is_empty(), "半截事件不该产出");
        let events = parser.feed(&[&bytes[split..], b"\n\n"].concat());
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].response, "你好", "不得出现替换字符");
    }

    #[test]
    fn parser_finish_flushes_an_unterminated_event() {
        let mut parser = SoloParser::new();
        parser.feed(b"event:output\ndata:{\"response\":\"tail\"}");
        let flushed = parser.finish();
        assert_eq!(flushed.len(), 1);
        assert_eq!(flushed[0].response, "tail");
    }

    /// ★ issue #154：命中量必须能被解析出来（Trae 侧四种上游写法都认），
    /// 且脏数据（命中 > prompt）钳到 prompt —— 否则下游命中率会 > 100%。
    #[test]
    fn cached_tokens_are_read_from_all_four_upstream_shapes() {
        // DeepSeek
        assert_eq!(
            TokenUsage::from_value(&json!({
                "prompt_tokens": 100, "completion_tokens": 1, "prompt_cache_hit_tokens": 90
            }))
            .cached,
            Some(90)
        );
        // OpenAI 明细
        assert_eq!(
            TokenUsage::from_value(&json!({
                "prompt_tokens": 100, "completion_tokens": 1,
                "prompt_tokens_details": { "cached_tokens": 70 }
            }))
            .cached,
            Some(70)
        );
        // Anthropic
        assert_eq!(
            TokenUsage::from_value(&json!({
                "prompt_tokens": 100, "completion_tokens": 1, "cache_read_input_tokens": 60
            }))
            .cached,
            Some(60)
        );
        // 裸字段 + 缺字段（= 0 = 上游没报）
        assert_eq!(
            TokenUsage::from_value(&json!({
                "prompt_tokens": 100, "completion_tokens": 1, "cached_tokens": 50
            }))
            .cached,
            Some(50)
        );
        assert_eq!(
            TokenUsage::from_value(&json!({"prompt_tokens": 100, "completion_tokens": 1})).cached,
            None
        );
        // 脏数：命中量报得比 prompt 还大 ⇒ 钳到 prompt
        assert_eq!(
            TokenUsage::from_value(&json!({
                "prompt_tokens": 10, "completion_tokens": 1, "prompt_cache_hit_tokens": 999
            }))
            .cached,
            Some(10)
        );
    }

    #[test]
    fn later_partial_token_usage_does_not_erase_cache_hits() {
        let first = TokenUsage::from_value(&json!({
            "prompt_tokens": 100, "completion_tokens": 10, "prompt_cache_hit_tokens": 90
        }));
        let partial = TokenUsage::from_value(&json!({
            "prompt_tokens": 110, "completion_tokens": 11
        }));
        assert_eq!(
            merge_token_usage_with_pool(Some(first), partial, Some(true)).cached,
            Some(90)
        );

        let explicit_zero = TokenUsage::from_value(&json!({
            "prompt_tokens": 120, "completion_tokens": 12, "prompt_cache_hit_tokens": 0
        }));
        // ★ issue #154 A03 / D8：后到的 0 既不能抹掉已有命中，也不能被当成 miss。
        assert_eq!(
            merge_token_usage_with_pool(Some(first), explicit_zero, Some(true)).cached,
            Some(90),
            "0 不是可证的 miss，不得把上一轮的真实命中改写掉"
        );
    }

    /// Trae can explicitly say that no prompt-cache pool was attached to the
    /// request. In that case a later `cache_read_input_tokens: 0` is not a
    /// measured miss and must not be promoted to an observed zero by the logs
    /// or ledger.
    #[test]
    fn metadata_without_cache_pool_makes_zero_cache_unobserved() {
        let mut parser = SoloParser::new();
        let events = parser.feed(concat!(
            "event:metadata\ndata:{\"prompt_cache_pool_record\":null}\n\n",
            "event:token_usage\ndata:{\"prompt_tokens\":100,\"completion_tokens\":2,\"cache_read_input_tokens\":0}\n\n",
        ).as_bytes());
        assert_eq!(events.len(), 2, "metadata and token_usage must both parse");
        assert_eq!(events[0].cache_pool_assigned, Some(false));
        let cache = resolve_cache_observation(
            None,
            events[0].cache_pool_assigned,
            events[1].usage.expect("usage").cached,
        );
        assert_eq!(
            cache, None,
            "no pool means zero is not a measured hit count"
        );
    }

    /// ★★ 护栏（A03 / 决策 D8）：**挂着池 + 0/0** 也不是可证的 miss。
    ///
    /// 上游的 0 可能是占位（wire 上 `cached_tokens` 恒有键），而「这轮到底有没有命中」
    /// 只有结算增量能证明。判成 miss 会让页面的命中率凭空下降（用 0 冒充实测值）。
    #[test]
    fn metadata_with_cache_pool_keeps_zero_count_as_unobserved() {
        let mut parser = SoloParser::new();
        let events = parser.feed(concat!(
            "event:metadata\ndata:{\"prompt_cache_pool_record\":{\"id\":\"pool-1\"}}\n\n",
            "event:token_usage\ndata:{\"prompt_tokens\":100,\"completion_tokens\":2,\"cache_read_input_tokens\":0}\n\n",
        ).as_bytes());
        assert_eq!(events[0].cache_pool_assigned, Some(true), "池事实仍要保留");
        let usage = merge_token_usage_with_pool(
            None,
            events[1].usage.expect("usage"),
            events[0].cache_pool_assigned,
        );
        assert_eq!(
            usage.cached, None,
            "0 不是实测 miss ⇒ 数值保持未知，页面显示「未知」而不是 0%"
        );
        assert_eq!(usage.cache_state(), CacheState::Unknown);
    }

    /// 命中量 > 0 ⇒ Hit；缺失 ⇒ Unknown（三态口径与日志一致）。
    #[test]
    fn cache_state_is_hit_only_for_positive_counts() {
        let hit = TokenUsage::from_value(&json!({
            "prompt_tokens": 100, "completion_tokens": 1, "cached_tokens": 50
        }));
        assert_eq!(hit.cache_state(), CacheState::Hit);
        let unknown = TokenUsage::from_value(&json!({"prompt_tokens": 100}));
        assert_eq!(unknown.cache_state(), CacheState::Unknown);
        assert_eq!(CacheState::Miss.as_str(), "miss");
    }

    #[test]
    fn parse_event_reads_every_documented_solo_event() {
        let output = parse_event(
            "output",
            r#"{"response":"a","reasoning_content":"r","tool_calls":[{"function_call":{"name":"f"}}]}"#,
        );
        assert_eq!(output.response, "a");
        assert_eq!(output.reasoning, "r");
        assert!(output.tool_calls.is_some());

        let usage = parse_event(
            "token_usage",
            r#"{"prompt_tokens":10,"completion_tokens":2,"total_tokens":12,"reasoning_tokens":1}"#,
        );
        assert_eq!(
            usage.usage,
            Some(TokenUsage {
                prompt: 10,
                completion: 2,
                total: 12,
                reasoning: 1,
                ..Default::default()
            })
        );

        let done = parse_event("done", r#"{"finish_reason":"length"}"#);
        assert_eq!(done.finish_reason, "length");

        let turn = parse_event("turn_completion", "{}");
        assert_eq!(turn.finish_reason, "stop");

        let error = parse_event("error", r#"{"code":1005,"message":"plan limit"}"#);
        assert_eq!(error.error_code, Some(1005));
        assert_eq!(error.error_message, "plan limit");
    }

    #[test]
    fn parse_event_tolerates_malformed_payloads() {
        assert_eq!(parse_event("output", "not json").response, "");
        assert_eq!(parse_event("output", "[1,2]").response, "");
        assert_eq!(parse_event("", "").event, "");
        // thought 事件的正文在 `thought` 字段。
        assert_eq!(parse_event("thought", r#"{"thought":"t"}"#).response, "t");
    }

    #[test]
    fn token_usage_fills_total_and_reports_meaningfulness() {
        let partial = TokenUsage::from_value(&json!({"prompt_tokens": 3, "completion_tokens": 4}));
        assert_eq!(partial.total, 7);
        assert!(partial.is_meaningful());
        assert!(!TokenUsage::default().is_meaningful());

        let openai = TokenUsage {
            prompt: 1,
            completion: 2,
            total: 3,
            reasoning: 0,
            ..Default::default()
        }
        .to_openai();
        assert_eq!(openai["prompt_tokens"], 1);
        assert_eq!(openai["total_tokens"], 3);
        // reasoning_tokens 不是 OpenAI 标准字段，不外发。
        assert!(openai.get("reasoning_tokens").is_none());
        // ★ issue #154：没有命中量时**整个键不出现**（不是写 0）—— 见 `to_openai` 注释。
        assert!(
            openai.get("prompt_tokens_details").is_none(),
            "没命中量时不得写 prompt_tokens_details（对外 wire 形状要最小）"
        );
    }

    /// ★ issue #154：Trae 线的客户端也必须能读到命中量。
    ///
    /// 为什么钉这条：`to_openai()` 是 Trae 对客户端输出 `usage` 的**唯一构造点**
    /// （流式末帧 + 非流式响应各一处）。它原来只有三个键 ⇒ 客户端看到的
    /// `prompt_tokens` 含命中、却没有任何命中量可读，表现为「缓存从不命中」，
    /// 与 WB 线（`/v1/messages` 给 `cache_read_input_tokens`）口径不一致 ——
    /// 这正是 issue #154 里「同一个账号、同一个模型，两个客户端显示不同命中率」的
    /// 另一半原因。
    #[test]
    fn to_openai_carries_cached_tokens_when_observed() {
        let usage = TokenUsage {
            prompt: 1000,
            completion: 20,
            total: 1020,
            reasoning: 0,
            cached: Some(900),
            cache_creation: None,
            credit: None,
        }
        .to_openai();
        assert_eq!(
            usage["prompt_tokens_details"]["cached_tokens"], 900,
            "命中量必须能被客户端读到"
        );
        assert_eq!(usage["prompt_tokens"], 1000, "prompt 仍是原值（含命中）");
    }

    /// ★ issue #154 A03：缓存**写入**量从 `cache_creation_input_tokens` 解析，
    /// 并按同名键透传给客户端（参考插件的上报名字）；`cache_creation_tokens` 裸字段也认。
    #[test]
    fn cache_creation_is_parsed_and_passed_through() {
        let usage = TokenUsage::from_value(&json!({
            "prompt_tokens": 1000,
            "completion_tokens": 10,
            "cache_creation_input_tokens": 320,
            "cache_read_input_tokens": 800,
        }));
        assert_eq!(usage.cache_creation, Some(320));
        assert_eq!(usage.cached, Some(800));

        let openai = usage.to_openai();
        assert_eq!(openai["cache_creation_input_tokens"], 320);
        assert_eq!(
            openai["prompt_tokens_details"]["cached_tokens"], 800,
            "读命中与写量是两个独立字段，不得相加"
        );

        let alias = TokenUsage::from_value(&json!({
            "prompt_tokens": 100,
            "cache_creation_tokens": 40,
        }));
        assert_eq!(alias.cache_creation, Some(40));

        // 脏数据（上游报大）钳到 prompt，避免下游写入率 > 100%。
        let clamped = TokenUsage::from_value(&json!({
            "prompt_tokens": 100,
            "cache_creation_input_tokens": 999,
        }));
        assert_eq!(clamped.cache_creation, Some(100));
    }

    /// ★ issue #154 A03：`0 read + 0 written` 是**未知**而不是「明确没写缓存」。
    /// 单帧解析保留原值（与 read 同形），但跨帧合并时后到的 0 不得抹掉早先帧的正值，
    /// 也不得把 `Some(0)` 当成可证的写入量。
    #[test]
    fn cache_creation_zero_does_not_overwrite_positive_across_frames() {
        let first = TokenUsage::from_value(&json!({
            "prompt_tokens": 1000,
            "cache_creation_input_tokens": 320,
        }));
        assert_eq!(first.cache_creation, Some(320));
        let explicit_zero = TokenUsage::from_value(&json!({
            "prompt_tokens": 1000,
            "cache_creation_input_tokens": 0,
        }));
        let merged = merge_token_usage_with_pool(Some(first), explicit_zero, Some(true));
        assert_eq!(
            merged.cache_creation,
            Some(320),
            "后到的 0 是占位，不得抹掉同轮已累计的写入量"
        );

        // 首轮就是 0：合并后仍为 None（未知），不向客户端发 0 键。
        let only_zero = merge_token_usage_with_pool(
            None,
            TokenUsage::from_value(
                &json!({"prompt_tokens": 100, "cache_creation_input_tokens": 0}),
            ),
            Some(true),
        );
        assert_eq!(only_zero.cache_creation, None);
        assert!(
            only_zero
                .to_openai()
                .get("cache_creation_input_tokens")
                .is_none(),
            "没观测到写入量时整个键不出现（0 会被读成明确未写）"
        );
    }

    /// ★ issue #172：上游把一次调用拆到两帧（先 `name`、后 `arguments`），
    /// 累加后必须只剩**一条完整**调用 —— 改造前会落成「有名无参」+「无名有参」两条。
    #[test]
    fn tool_calls_merge_when_upstream_splits_them_across_frames() {
        let mut tools = ToolCallAccumulator::default();
        let first = tools.streaming_deltas(&json!([
            {"id": "call_00_a", "type": "function", "function_call": {"name": "get_weather"}}
        ]));
        assert_eq!(first.len(), 1, "首帧只有一条增量");
        assert_eq!(first[0]["index"], 0);
        assert_eq!(first[0]["id"], "call_00_a");
        assert_eq!(first[0]["type"], "function");
        assert_eq!(first[0]["function"]["name"], "get_weather");
        assert!(
            first[0]["function"].get("arguments").is_none(),
            "首帧没有参数，不得写空串"
        );

        // 第二帧：没 id、没 name、没 index，只有参数 —— 必须续写到同一个槽位。
        let second = tools.streaming_deltas(&json!([
            {"function_call": {"arguments": "{\"city\": \"北京\"}"}}
        ]));
        assert_eq!(second.len(), 1);
        assert_eq!(second[0]["index"], 0, "同一个调用必须是同一个 index");
        assert_eq!(second[0]["function"]["arguments"], "{\"city\": \"北京\"}");
        assert!(second[0].get("id").is_none(), "id 只在首帧下发");

        let merged = tools.merged();
        assert_eq!(merged.len(), 1, "一次调用只能是一条");
        assert_eq!(merged[0]["id"], "call_00_a");
        assert_eq!(merged[0]["function"]["name"], "get_weather");
        assert_eq!(merged[0]["function"]["arguments"], "{\"city\": \"北京\"}");
        assert!(merged[0].get("index").is_none(), "非流式不带 index");
        // 上游私有字段不外泄（`function_call` 已归一成 `function`）。
        assert!(merged[0].get("function_call").is_none());
    }

    /// 并行调用：上游带 `index` 时必须各归各位，不能因为「参数交替到达」串到一起。
    #[test]
    fn parallel_tool_calls_keep_their_own_slots() {
        let mut tools = ToolCallAccumulator::default();
        tools.streaming_deltas(&json!([
            {"index": 0, "id": "call_a", "function_call": {"name": "get_weather"}},
            {"index": 1, "id": "call_b", "function_call": {"name": "get_time"}},
        ]));
        tools.streaming_deltas(&json!([
            {"index": 1, "function_call": {"arguments": "{\"tz\":\"UTC\"}"}}
        ]));
        let tail = tools.streaming_deltas(&json!([
            {"index": 0, "function_call": {"arguments": "{\"city\":\"上海\"}"}}
        ]));
        assert_eq!(tail[0]["index"], 0);

        let merged = tools.merged();
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0]["function"]["name"], "get_weather");
        assert_eq!(merged[0]["function"]["arguments"], "{\"city\":\"上海\"}");
        assert_eq!(merged[1]["function"]["name"], "get_time");
        assert_eq!(merged[1]["function"]["arguments"], "{\"tz\":\"UTC\"}");
    }

    /// 上游整帧重复发（同 id / 同 name）时不得重复下发，也不得把名字拼两遍。
    #[test]
    fn repeated_tool_call_frames_are_idempotent() {
        let mut tools = ToolCallAccumulator::default();
        let frame = json!([
            {"id": "call_x", "function_call": {"name": "f", "arguments": "{}"}}
        ]);
        assert_eq!(tools.streaming_deltas(&frame).len(), 1);
        assert!(
            tools.streaming_deltas(&frame).is_empty(),
            "纯重复帧不得再下发空分片"
        );
        let merged = tools.merged();
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0]["function"]["name"], "f");
        assert_eq!(merged[0]["function"]["arguments"], "{}");
    }

    /// 缺 `id` 时必须补一个稳定值：Anthropic 的 `tool_use` 块没有 id 就无法回填结果。
    #[test]
    fn tool_call_without_id_gets_a_stable_placeholder() {
        let mut tools = ToolCallAccumulator::default();
        let delta = tools.streaming_deltas(&json!([
            {"function_call": {"name": "f", "arguments": "{}"}}
        ]));
        assert_eq!(delta[0]["id"], "call_0");
        assert_eq!(tools.merged()[0]["id"], "call_0");
    }

    /// ★ issue #172：有工具调用时 `finish_reason` 必须是 `tool_calls`，
    /// 否则 Anthropic 侧映射成 `end_turn`，客户端直接丢弃工具结果。
    #[test]
    fn finish_reason_promotes_to_tool_calls_only_for_stop() {
        assert_eq!(promote_tool_finish("stop", true), "tool_calls");
        assert_eq!(promote_tool_finish("", true), "tool_calls");
        assert_eq!(promote_tool_finish("stop", false), "stop");
        assert_eq!(promote_tool_finish("length", true), "length");
        assert_eq!(
            promote_tool_finish("content_filter", true),
            "content_filter"
        );
    }

    /// ★★ 护栏（A02）：上游触顶报 `max_tokens` ⇒ 对外必须是 `length`；
    /// 且后续 `turn_completion`（`stop`）不得把它覆盖回正常结束。
    #[test]
    fn finish_reason_max_tokens_maps_to_length_and_survives_turn_completion() {
        assert_eq!(normalize_finish_reason("max_tokens"), "length");
        assert_eq!(normalize_finish_reason("max_output_tokens"), "length");
        assert_eq!(normalize_finish_reason("length"), "length");
        assert_eq!(normalize_finish_reason("stop"), "stop");
        assert_eq!(normalize_finish_reason("content_filter"), "content_filter");

        let done = parse_event("done", r#"{"finish_reason":"max_tokens"}"#);
        assert_eq!(done.finish_reason, "length");
        assert_eq!(
            merge_finish_reason(&done.finish_reason, "stop"),
            "length",
            "turn_completion 的 stop 只是收尾确认，不得把截断说成正常结束"
        );
    }

    /// 端到端（流式）：上游两帧 → 客户端分片按 `index` 能拼回一条完整调用，
    /// 且结束帧的 `finish_reason` 是 `tool_calls`（不是上游报的 `stop`）。
    #[tokio::test]
    async fn stream_emits_indexed_tool_call_deltas() {
        let body = concat!(
            "id:1\nevent:output\ndata:{\"tool_calls\":[{\"id\":\"call_00_a\",\"function_call\":{\"name\":\"get_weather\"}}]}\n\n",
            "id:2\nevent:output\ndata:{\"tool_calls\":[{\"function_call\":{\"arguments\":\"{}\"}}]}\n\n",
            "id:3\nevent:done\ndata:{\"finish_reason\":\"stop\"}\n\n",
        );
        let mut parser = SoloParser::new();
        let mut events = parser.feed(body.as_bytes());
        events.extend(parser.finish());

        let (tx, mut rx) = mpsc::channel(16);
        let mut state = StreamState::default();
        let mut outcome = StreamOutcome::default();
        for event in &events {
            emit(
                event,
                tx.clone(),
                "id",
                "m",
                &mut state,
                &mut outcome,
                None,
                crate::trae::pool::ClientPolicy::default(),
            )
            .await
            .unwrap();
        }
        drop(tx);

        let mut joined = String::new();
        while let Some(item) = rx.recv().await {
            joined.push_str(core::str::from_utf8(&item.unwrap()).unwrap());
        }

        let chunks: Vec<Value> = joined
            .lines()
            .filter_map(|line| line.strip_prefix("data: "))
            .filter(|payload| *payload != "[DONE]")
            .map(|payload| serde_json::from_str::<Value>(payload).unwrap())
            .collect();
        assert_eq!(chunks.len(), 3, "两帧工具增量 + 一帧结束");

        let first = &chunks[0]["choices"][0]["delta"]["tool_calls"][0];
        assert_eq!(first["index"], 0);
        assert_eq!(first["id"], "call_00_a");
        assert_eq!(first["function"]["name"], "get_weather");

        let second = &chunks[1]["choices"][0]["delta"]["tool_calls"][0];
        assert_eq!(second["index"], 0, "续写同一调用，index 必须一致");
        assert_eq!(second["function"]["arguments"], "{}");

        assert_eq!(
            chunks[2]["choices"][0]["finish_reason"], "tool_calls",
            "有工具调用时不得再报 stop"
        );
    }

    /// ★★ 护栏（B03）：EOF 在结束标记前 ⇒ 502（让客户端重试），而不是伪造「说完了」。
    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn truncated_stream_is_reported_as_502() {
        let mut outcome = StreamOutcome::default();
        mark_truncated(&mut outcome);
        let failure = outcome.error.clone().expect("必须记错误");
        assert_eq!(failure.code, 502);
        assert!(failure.message.contains("截断"), "{}", failure.message);

        // 已见过结束标记：正常结束，不误报。
        let mut done = StreamOutcome::default();
        done.saw_done = true;
        mark_truncated(&mut done);
        assert!(done.error.is_none());

        // 已有更具体的错误：不覆盖（例如上游 error 事件的 429）。
        let mut errored = StreamOutcome::default();
        errored.error = Some(SoloFailure {
            code: 429,
            message: "plan limit".into(),
            plan: None,
        });
        mark_truncated(&mut errored);
        assert_eq!(errored.error.map(|failure| failure.code), Some(429));
    }

    /// ★★ 护栏（B03）：半截工具调用（arguments 不是合法 JSON）⇒ 502，不能交给客户端执行。
    #[test]
    fn incomplete_tool_call_upgrades_to_502() {
        let mut broken = ToolCallAccumulator::default();
        broken.absorb(&json!({
            "index": 0,
            "id": "call_1",
            "function": {"name": "bash", "arguments": "{\"cmd\":"}
        }));
        let mut error = None;
        mark_incomplete_tools(&mut error, &broken);
        let failure = error.expect("半截调用必须报错");
        assert_eq!(failure.code, 502);
        assert!(failure.message.contains("截断"), "{}", failure.message);

        // 缺函数名同样算残缺（上游可能先发 arguments、name 被截掉）。
        let mut nameless = ToolCallAccumulator::default();
        nameless.absorb(&json!({"index": 0, "id": "c2", "function": {"arguments": "{}"}}));
        let mut error = None;
        mark_incomplete_tools(&mut error, &nameless);
        assert_eq!(error.expect("缺函数名必须报错").code, 502);

        // 完整调用不误报。
        let mut ok = ToolCallAccumulator::default();
        ok.absorb(&json!({
            "index": 0,
            "id": "call_3",
            "function": {"name": "bash", "arguments": "{\"cmd\":\"ls\"}"}
        }));
        let mut error = None;
        mark_incomplete_tools(&mut error, &ok);
        assert!(error.is_none(), "{error:?}");
    }

    #[test]
    fn chunk_line_omits_empty_finish_reason_and_useless_usage() {
        let plain = chunk_line("id", "m", json!({"content": "x"}), "", None);
        assert!(plain.starts_with("data: {"));
        assert!(plain.ends_with("\n\n"));
        let parsed: Value =
            serde_json::from_str(plain.trim_start_matches("data: ").trim()).unwrap();
        assert_eq!(parsed["object"], "chat.completion.chunk");
        assert_eq!(parsed["model"], "m");
        assert!(parsed["choices"][0].get("finish_reason").is_none());
        assert!(parsed.get("usage").is_none());

        // 全 0 的 usage 不应外发（否则客户端会显示 0 token）。
        let with_zero = chunk_line("id", "m", json!({}), "stop", Some(TokenUsage::default()));
        let parsed: Value =
            serde_json::from_str(with_zero.trim_start_matches("data: ").trim()).unwrap();
        assert!(parsed.get("usage").is_none());
        assert_eq!(parsed["choices"][0]["finish_reason"], "stop");

        let with_usage = chunk_line(
            "id",
            "m",
            json!({}),
            "stop",
            Some(TokenUsage {
                prompt: 1,
                completion: 2,
                total: 3,
                reasoning: 0,
                ..Default::default()
            }),
        );
        let parsed: Value =
            serde_json::from_str(with_usage.trim_start_matches("data: ").trim()).unwrap();
        assert_eq!(parsed["usage"]["total_tokens"], 3);
    }

    #[test]
    fn error_body_is_openai_shaped() {
        let body = error_body("no_healthy_account", "无可用账号");
        assert_eq!(body["error"]["type"], "api_error");
        assert_eq!(body["error"]["code"], "no_healthy_account");
        assert_eq!(body["error"]["message"], "无可用账号");
    }

    /// 端到端：喂入一段完整的 SOLO 流，验证 OpenAI chunk 序列。
    #[tokio::test]
    async fn stream_convert_emits_chunks_then_done() {
        let (tx, mut rx) = mpsc::channel(64);
        let mut parser = SoloParser::new();
        let mut outcome = StreamOutcome::default();

        let raw = concat!(
            "id:1\nevent:output\ndata:{\"response\":\"he\"}\n\n",
            "id:2\nevent:output\ndata:{\"response\":\"llo\"}\n\n",
            "id:3\nevent:token_usage\ndata:{\"prompt_tokens\":5,\"completion_tokens\":2,\"total_tokens\":7}\n\n",
            "id:4\nevent:done\ndata:{\"finish_reason\":\"stop\"}\n\n",
        );
        let mut state = StreamState::default();
        for event in parser.feed(raw.as_bytes()) {
            emit(
                &event,
                tx.clone(),
                "chatcmpl-1",
                "glm-5.3",
                &mut state,
                &mut outcome,
                None,
                crate::trae::pool::ClientPolicy::default(),
            )
            .await
            .unwrap();
        }
        drop(tx);

        let mut lines = Vec::new();
        while let Some(item) = rx.recv().await {
            lines.push(String::from_utf8(item.unwrap().to_vec()).unwrap());
        }

        assert_eq!(lines.len(), 4, "两个正文 chunk + 结束 chunk + [DONE]");
        assert!(lines[0].contains("\"content\":\"he\""));
        assert!(lines[1].contains("\"content\":\"llo\""));
        assert!(lines[2].contains("\"finish_reason\":\"stop\""));
        // usage 应挂在最后一个 chunk 上。
        assert!(lines[2].contains("\"total_tokens\":7"));
        assert_eq!(lines[3], "data: [DONE]\n\n");
        assert!(outcome.saw_done);
        assert_eq!(outcome.usage.total, 7);
        assert!(outcome.error.is_none());
    }

    /// 上游在流内报错时，必须先发 error chunk 再发 `[DONE]`，且记录错误类别。
    #[tokio::test]
    async fn stream_convert_forwards_error_then_closes() {
        let (tx, mut rx) = mpsc::channel(64);
        let mut parser = SoloParser::new();
        let mut outcome = StreamOutcome::default();

        let raw = "id:1\nevent:error\ndata:{\"code\":1005,\"message\":\"plan limit\"}\n\n";
        let mut state = StreamState::default();
        for event in parser.feed(raw.as_bytes()) {
            emit(
                &event,
                tx.clone(),
                "chatcmpl-2",
                "m",
                &mut state,
                &mut outcome,
                None,
                crate::trae::pool::ClientPolicy::default(),
            )
            .await
            .unwrap();
        }
        drop(tx);

        let mut lines = Vec::new();
        while let Some(item) = rx.recv().await {
            lines.push(String::from_utf8(item.unwrap().to_vec()).unwrap());
        }
        assert_eq!(lines.len(), 2);
        /* ★ issue #129：对外形状**不再**透出上游码 `1005`。
        `1005` 客户端一个正则都命中不了（归成 `PI_AI_ERROR`，终态），
        而「套餐限额」本质是「这个号现在不行了」⇒ 收敛成可重试的 `429`。
        上游码仍在 `outcome.error` 里（日志/账号池用它）。 */
        assert!(lines[0].contains("\"code\":429"), "{}", lines[0]);
        assert!(lines[0].contains("HTTP 429"), "{}", lines[0]);
        assert!(lines[0].contains("rate_limit_error"), "{}", lines[0]);
        assert_eq!(lines[1], "data: [DONE]\n\n");
        assert_eq!(
            outcome.error.map(|failure| (failure.code, failure.message)),
            Some((1005, "plan limit".to_string())),
            "上游码必须原样留在内部（日志/冷却用它，只有对外文案收敛）"
        );
        assert!(outcome.saw_done);
        assert!(outcome.error_frame_sent);
    }

    /// ★ issue #154 B05：正文事件名四种写法都认：`content` / `message` / `delta`
    /// （字符串或 `{content}` 对象），以及无名事件（event 为空串）。
    #[test]
    fn parse_event_reads_content_message_delta_and_unnamed_events() {
        let content = parse_event("content", r#"{"content":"c"}"#);
        assert_eq!(content.response, "c");

        let message_str = parse_event("message", r#"{"message":"m"}"#);
        assert_eq!(message_str.response, "m");

        let message_obj = parse_event("message", r#"{"message":{"content":"mo"}}"#);
        assert_eq!(message_obj.response, "mo");

        let delta_obj = parse_event(
            "delta",
            r#"{"delta":{"content":"d","reasoning_content":"rd"}}"#,
        );
        assert_eq!(delta_obj.response, "d");
        assert_eq!(delta_obj.reasoning, "rd");

        let unnamed = parse_event("", r#"{"content":"u"}"#);
        assert_eq!(unnamed.response, "u", "无名事件里的正文不能丢");
    }

    /// ★ issue #154 B05：正文里整段是 reasoning_content 对象时，思考拆到 reasoning、
    /// 正文只留 content；同一帧整帧重放时 ReasoningGate 不重复下发。
    #[test]
    fn inline_reasoning_is_extracted_and_replay_is_deduped() {
        let inner = serde_json::json!({
            "reasoning_content": "先想",
            "content": "答案"
        })
        .to_string();
        let data = serde_json::json!({ "response": inner }).to_string();
        let event = parse_event("output", &data);
        assert_eq!(event.response, "答案");
        assert_eq!(event.reasoning, "先想");

        let mut gate = ReasoningGate::default();
        assert_eq!(gate.take("同一段思考"), "同一段思考");
        assert_eq!(gate.take("同一段思考"), "", "整帧重放必须一个字节都不再发");

        // 累计重发（新内容以已发为前缀）在全新闸门上只发新增后缀。
        let mut cumulative = ReasoningGate::default();
        assert_eq!(cumulative.take("同一段思考"), "同一段思考");
        assert_eq!(cumulative.take("同一段思考再补一句"), "再补一句");
    }

    /// ★ issue #154 B05：reasoning_tokens > 0 时写进 completion_tokens_details；
    /// 为 0 时整个 details 键不出现（不补 0）。
    #[test]
    fn to_openai_writes_reasoning_tokens_only_when_positive() {
        let usage = TokenUsage {
            prompt: 10,
            completion: 8,
            total: 18,
            reasoning: 3,
            ..Default::default()
        }
        .to_openai();
        assert_eq!(usage["completion_tokens_details"]["reasoning_tokens"], 3);

        let zero = TokenUsage {
            prompt: 10,
            completion: 5,
            total: 15,
            reasoning: 0,
            ..Default::default()
        }
        .to_openai();
        assert!(zero.get("completion_tokens_details").is_none());
    }

    /// ★ issue #154 B05：credit / credits（含字符串数字、extra_credits）原值透传到
    /// OpenAI usage，两个键同值；上游没报时不补 0。
    #[test]
    fn to_openai_passes_credit_and_credits_through() {
        let usage = TokenUsage::from_value(&json!({
            "prompt_tokens": 1,
            "completion_tokens": 1,
            "credit": 2.5
        }))
        .to_openai();
        assert_eq!(usage["credit"], 2.5);
        assert_eq!(usage["credits"], 2.5);

        let string_credit = TokenUsage::from_value(&json!({
            "prompt_tokens": 1,
            "completion_tokens": 1,
            "credits": "3.25"
        }));
        assert_eq!(string_credit.credit, Some(3.25));
        assert_eq!(string_credit.to_openai()["credits"], 3.25);

        let extra = TokenUsage::from_value(&json!({
            "prompt_tokens": 1,
            "completion_tokens": 1,
            "extra_credits": 1
        }));
        assert_eq!(extra.credit, Some(1.0));

        let absent = TokenUsage::from_value(&json!({"prompt_tokens": 1}));
        assert_eq!(absent.credit, None);
        let openai = absent.to_openai();
        assert!(openai.get("credit").is_none());
        assert!(
            openai.get("credits").is_none(),
            "没报积分不得补 0（0 会被读成免费）"
        );
    }

    #[test]
    fn length_finish_drops_truncated_tool_call_but_stop_keeps_failing() {
        let mut tools = ToolCallAccumulator::default();
        let broken = json!([{
            "id": "call_1",
            "type": "function",
            "function": { "name": "bash", "arguments": "{\"cmd\": " }
        }]);
        tools.absorb_all(&broken);
        assert!(tools.has_incomplete(), "arguments 不是合法 JSON = 残缺调用");
        assert!(drops_truncated_tools("length", &tools));
        assert!(
            !drops_truncated_tools("stop", &tools),
            "stop 时的残缺不是截断，必须走 502 而不是静默丢"
        );
        assert!(!drops_truncated_tools(
            "length",
            &ToolCallAccumulator::default()
        ));
    }

    // ===== P2-4：ReasoningGate 累计帧 / 增量帧去重 =====

    #[test]
    fn reasoning_gate_cumulative_frames_emit_only_new_suffix() {
        let mut gate = ReasoningGate::default();
        assert_eq!(gate.take("A"), "A");
        assert_eq!(gate.take("AB"), "B");
        assert_eq!(gate.take("ABC"), "C");
        // 重复累计帧：再发一次完整 ABC ⇒ 空串，不得整段重发。
        assert_eq!(gate.take("ABC"), "");
    }

    #[test]
    fn reasoning_gate_exact_duplicate_incremental_frame_skipped() {
        let mut gate = ReasoningGate::default();
        assert_eq!(gate.take("x"), "x");
        assert_eq!(gate.take("x"), "", "连续完全相同的增量帧第二帧必须跳过");

        // 经过增量帧后，紧邻上一帧的完全重复仍要跳过（走 last_frame 分支）。
        let mut gate2 = ReasoningGate::default();
        assert_eq!(gate2.take("hello world"), "hello world");
        assert_eq!(gate2.take(" again"), " again");
        assert_eq!(gate2.take(" again"), "", "与上一帧完全相等的增量帧跳过");
    }

    #[test]
    fn reasoning_gate_incremental_not_swallowed_by_history_contains() {
        let mut gate = ReasoningGate::default();
        assert_eq!(gate.take("hello world"), "hello world");
        assert_eq!(gate.take(" again"), " again");
        // "world" 历史上出现过，但与上一帧不同 ⇒ 必须作为新增量下发（不能被 contains 吞）。
        assert_eq!(gate.take("world"), "world");
    }

    #[test]
    fn reasoning_gate_large_cumulative_window_only_sends_suffix() {
        let mut gate = ReasoningGate::default();
        let base = "a".repeat(10_000);
        assert_eq!(gate.take(&base), base);
        let extended = format!("{base}{}", "b".repeat(500));
        let emitted = gate.take(&extended);
        assert_eq!(emitted, "b".repeat(500), "10KB→10.5KB 只发 ~0.5KB 新增后缀");
        assert!(
            gate.tail.len() <= ReasoningGate::WINDOW,
            "tail 不得超过窗口"
        );
        assert!(
            gate.last_frame.len() <= ReasoningGate::WINDOW,
            "last_frame 不得超过窗口"
        );
        // 重复累计帧仍然为空。
        assert_eq!(gate.take(&extended), "");
    }

    #[test]
    fn reasoning_gate_multibyte_char_at_window_boundary_does_not_panic() {
        let mut gate = ReasoningGate::default();
        let base = "思".repeat(4000); // 12000 字节 > 8KB，窗口切点会落在多字节字符中间
        assert_eq!(gate.take(&base), base);
        let extended = format!("{base}{}", "考".repeat(100));
        let emitted = gate.take(&extended);
        assert_eq!(emitted, "考".repeat(100));
        assert!(gate.tail.is_char_boundary(gate.tail.len()));
    }

    // ===== P2-5：裸 data: [DONE] 计入 saw_done =====

    #[test]
    fn parser_detects_bare_done_marker() {
        for raw in ["data: [DONE]\n\n", "data:[DONE]\n\n", "data:  [DONE]  \n\n"] {
            let mut parser = SoloParser::new();
            let events = parser.feed(raw.as_bytes());
            assert_eq!(events.len(), 1, "raw={raw:?}");
            assert!(events[0].bare_done, "raw={raw:?}");
            assert_eq!(events[0].event, "bare_done");
        }
    }

    #[test]
    fn parser_does_not_flag_json_data_as_bare_done() {
        let mut parser = SoloParser::new();
        let events = parser.feed(b"event:output\ndata:{\"response\":\"x\"}\n\n");
        assert_eq!(events.len(), 1);
        assert!(!events[0].bare_done);
        assert_eq!(events[0].response, "x");
    }

    #[tokio::test]
    async fn bare_done_marker_sets_saw_done_and_emits_single_done() {
        let (tx, mut rx) = mpsc::channel(16);
        let mut state = StreamState::default();
        let mut outcome = StreamOutcome::default();
        let events = [
            parse_event("output", r#"{"response":"完整回答"}"#),
            SoloEvent {
                event: "bare_done".to_string(),
                bare_done: true,
                ..Default::default()
            },
        ];
        for event in &events {
            emit(
                event,
                tx.clone(),
                "id",
                "glm-5.3",
                &mut state,
                &mut outcome,
                None,
                crate::trae::pool::ClientPolicy::default(),
            )
            .await
            .unwrap();
        }
        drop(tx);
        let mut lines = Vec::new();
        while let Some(item) = rx.recv().await {
            lines.push(String::from_utf8(item.unwrap().to_vec()).unwrap());
        }
        assert!(outcome.saw_done);
        assert!(outcome.error.is_none());
        let done_count = lines
            .iter()
            .filter(|line| *line == "data: [DONE]\n\n")
            .count();
        assert_eq!(done_count, 1, "裸 [DONE] 收尾对外恰好一个 DONE: {lines:?}");
        assert!(lines.iter().any(|line| line.contains("完整回答")));
        // 裸 [DONE] 走与命名 done 相同的收尾：必须补一帧带 finish_reason 的 chunk，
        // 否则客户端拿不到结束原因（只有 [DONE]）。
        assert!(
            lines
                .iter()
                .any(|line| line.contains(r#""finish_reason":"stop""#)),
            "裸 [DONE] 必须补 finish_reason 收尾帧: {lines:?}"
        );
        // saw_done=true 时 EOF 截断判定不得记 502。
        mark_truncated(&mut outcome);
        assert!(outcome.error.is_none());
    }

    #[tokio::test]
    async fn bare_done_after_named_done_does_not_emit_second_done() {
        let (tx, mut rx) = mpsc::channel(16);
        let mut state = StreamState::default();
        let mut outcome = StreamOutcome::default();
        let named = parse_event("done", r#"{"finish_reason":"stop"}"#);
        let bare = SoloEvent {
            event: "bare_done".to_string(),
            bare_done: true,
            ..Default::default()
        };
        emit(
            &named,
            tx.clone(),
            "id",
            "m",
            &mut state,
            &mut outcome,
            None,
            crate::trae::pool::ClientPolicy::default(),
        )
        .await
        .unwrap();
        emit(
            &bare,
            tx.clone(),
            "id",
            "m",
            &mut state,
            &mut outcome,
            None,
            crate::trae::pool::ClientPolicy::default(),
        )
        .await
        .unwrap();
        drop(tx);
        let mut lines = Vec::new();
        while let Some(item) = rx.recv().await {
            lines.push(String::from_utf8(item.unwrap().to_vec()).unwrap());
        }
        let done_count = lines
            .iter()
            .filter(|line| *line == "data: [DONE]\n\n")
            .count();
        assert_eq!(
            done_count, 1,
            "命名 done 已发过 DONE，裸 [DONE] 不得重复: {lines:?}"
        );
        assert!(outcome.saw_done);
    }

    // ===== P2-6：文本标签扫描门控 =====

    #[test]
    fn request_declares_tools_gate() {
        let tools = json!({"tools":[{"type":"function","function":{"name":"f"}}]});
        assert!(request_declares_tools(&tools));
        let functions = json!({"functions":[{"name":"f"}]});
        assert!(request_declares_tools(&functions));
        let empty_tools = json!({"tools":[]});
        assert!(!request_declares_tools(&empty_tools));
        let none_string = json!({"tools":[{"type":"function"}],"tool_choice":"none"});
        assert!(!request_declares_tools(&none_string));
        let none_object = json!({"tools":[{"type":"function"}],"tool_choice":{"type":"none"}});
        assert!(!request_declares_tools(&none_object));
        let auto = json!({"tools":[{"type":"function"}],"tool_choice":"auto"});
        assert!(request_declares_tools(&auto));
        let no_choice = json!({"tools":[{"type":"function"}]});
        assert!(request_declares_tools(&no_choice));
        let no_tools = json!({"messages":[]});
        assert!(!request_declares_tools(&no_tools));
    }

    #[test]
    fn text_tool_scan_with_combines_model_and_tools() {
        // 未知模型即使声明了 tools 也默认不扫。
        assert!(!text_tool_scan_with(true, "m"));
        // 已知模型 + 声明 tools ⇒ 扫。
        assert!(text_tool_scan_with(true, "glm-5.3"));
        // 已知模型但未声明 tools ⇒ 不扫。
        assert!(!text_tool_scan_with(false, "glm-5.3"));
        // 模型门控单独生效（请求声明了 tools 也要模型认）。
        assert!(text_tool_scan_with(true, "qwen3.8-max"));
        assert!(!text_tool_scan_with(true, "deepseek-v4.1-flash"));
        // 端到端组合：请求体 → 是否声明 → 综合门控。
        let with_tools = json!({"tools":[{}]});
        let without_tools = json!({"messages":[]});
        assert!(text_tool_scan_with(
            request_declares_tools(&with_tools),
            "glm-5.3"
        ));
        assert!(!text_tool_scan_with(
            request_declares_tools(&without_tools),
            "glm-5.3"
        ));
    }

    #[tokio::test]
    #[allow(clippy::field_reassign_with_default)]
    async fn text_tool_scan_disabled_passes_body_verbatim() {
        let (tx, mut rx) = mpsc::channel(16);
        let mut state = StreamState::default();
        state.text_tool_scan = false; // 未声明工具 / 模型不允许
        let mut outcome = StreamOutcome::default();
        let event = parse_event(
            "output",
            r#"{"response":"示例 <tool_call>bash<arg_key>cmd</arg_key><arg_value>ls</arg_value></tool_call>"}"#,
        );
        emit(
            &event,
            tx.clone(),
            "id",
            "m",
            &mut state,
            &mut outcome,
            None,
            crate::trae::pool::ClientPolicy::default(),
        )
        .await
        .unwrap();
        drop(tx);
        let mut joined = String::new();
        while let Some(item) = rx.recv().await {
            joined.push_str(core::str::from_utf8(&item.unwrap()).unwrap());
        }
        assert!(
            joined.contains("<tool_call>"),
            "关闭扫描时标签必须原样透传: {joined}"
        );
        assert!(
            !joined.contains("tool_calls"),
            "不得解析成工具调用 delta: {joined}"
        );
    }

    #[tokio::test]
    #[allow(clippy::field_reassign_with_default)]
    async fn text_tool_scan_enabled_parses_tag_into_tool_calls() {
        let (tx, mut rx) = mpsc::channel(16);
        let mut state = StreamState::default();
        state.text_tool_scan = true;
        let mut outcome = StreamOutcome::default();
        let event = parse_event(
            "output",
            r#"{"response":"调用 <tool_call>bash<arg_key>command</arg_key><arg_value>ls</arg_value></tool_call> 完"}"#,
        );
        emit(
            &event,
            tx.clone(),
            "id",
            "glm-5.3",
            &mut state,
            &mut outcome,
            None,
            crate::trae::pool::ClientPolicy::default(),
        )
        .await
        .unwrap();
        drop(tx);
        let mut joined = String::new();
        while let Some(item) = rx.recv().await {
            joined.push_str(core::str::from_utf8(&item.unwrap()).unwrap());
        }
        assert!(
            joined.contains("\"tool_calls\""),
            "应产出 tool_calls delta: {joined}"
        );
        assert!(joined.contains("bash"));
        assert!(
            !joined.contains("<tool_call>"),
            "标签不应留在正文: {joined}"
        );
    }

    #[tokio::test]
    #[allow(clippy::field_reassign_with_default)]
    async fn thought_event_tags_are_not_scanned() {
        let (tx, mut rx) = mpsc::channel(16);
        let mut state = StreamState::default();
        state.text_tool_scan = true; // 即使门控开启
        let mut outcome = StreamOutcome::default();
        // thought 事件：parse_event 会把 object.thought 塞进 response。
        let event = parse_event(
            "thought",
            r#"{"thought":"思考 <tool_call>bash<arg_key>c</arg_key><arg_value>x</arg_value></tool_call>"}"#,
        );
        assert_eq!(event.event, "thought");
        emit(
            &event,
            tx.clone(),
            "id",
            "glm-5.3",
            &mut state,
            &mut outcome,
            None,
            crate::trae::pool::ClientPolicy::default(),
        )
        .await
        .unwrap();
        drop(tx);
        let mut joined = String::new();
        while let Some(item) = rx.recv().await {
            joined.push_str(core::str::from_utf8(&item.unwrap()).unwrap());
        }
        assert!(
            !joined.contains("tool_calls"),
            "thought 事件里的标签不得转调用: {joined}"
        );
        assert!(
            joined.contains("<tool_call>"),
            "thought 正文应原样透传: {joined}"
        );
    }
}
