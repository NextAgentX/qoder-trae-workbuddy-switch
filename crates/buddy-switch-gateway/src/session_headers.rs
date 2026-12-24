//! 会话头族（对照参考实现 `internal/upstream/headers.go` 的 `injectConversationHeaders`）。
//!
//! 为什么需要这一族头：上游按 `X-Conversation-Request-ID` 作为**对话轮聚合主键**。
//! 若每跳都新生成，同一轮对话在后台会被拆成一串碎片（issue #35 的症状）。因此
//! 约束是：**同一轮请求内（含换号重试、路径回退、提示词降级）必须复用同一个
//! `conversation_request_id`**，跨轮才换新。
//!
//! 头族构成：
//! | 头 | 取值 |
//! |---|---|
//! | `X-Conversation-ID` | 客户端会话 id；空则**不发** |
//! | `X-Conversation-Request-ID` | 轮主键（必有，轮内稳定） |
//! | `X-Conversation-Message-ID` / `X-Request-ID` | 单次请求 id（每条独立） |
//! | `X-Root-Request-ID` | = 轮主键 |
//! | `X-Trace-ID` | 调用方 trace 或轮主键 |
//! | `X-B3-TraceId` | 合法 trace id 或轮主键（非法时回落单次请求 id） |
//! | `X-B3-SpanId` | 单次请求 id 前 16 位 |
//! | `X-B3-Sampled` | `1` |

use std::collections::HashMap;

use axum::http::HeaderMap;
use buddy_switch_core::modules::region::Region;
use serde_json::Value;
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// 单次请求 id：32 位十六进制（16 字节随机）。
pub fn new_hex_id() -> String {
    Uuid::new_v4().simple().to_string()
}

/// CN 单次请求 / 轮次 id：无连字符 UUIDv7（32 位十六进制）。
///
/// 前 48 位编码当前毫秒时间戳，第 13 位为版本 7，第 17 位为 RFC 4122 variant；
/// 对齐 WorkBuddy 5.13.2 客户端样本中 `X-Request-ID` 与
/// `X-Conversation-Request-ID` 的形态。
pub fn new_hex_id_v7() -> String {
    let now_ms = crate::timeutil::now_ms() as u64;
    let mut bytes = *Uuid::new_v4().as_bytes();
    bytes[..6].copy_from_slice(&now_ms.to_be_bytes()[2..]);
    bytes[6] = (bytes[6] & 0x0f) | 0x70;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes).simple().to_string()
}

/// CN 在入站缺失时补一轮的稳定 id（UUIDv7）与独立随机 trace id（32 位十六进制）；
/// 非 CN 原样返回调用方的入站值。由路由在一次用户请求开始时调用，供初始请求与
/// 提示词降级重试共用，保证轮内复用。
pub fn resolve_turn_ids_for_region(
    region: Region,
    inbound_request_id: Option<String>,
    trace_id: Option<String>,
) -> (Option<String>, Option<String>) {
    if region == Region::Cn {
        (
            inbound_request_id.or_else(|| Some(new_hex_id_v7())),
            trace_id.or_else(|| Some(new_hex_id())),
        )
    } else {
        (inbound_request_id, trace_id)
    }
}

/// B3 trace id 合法性：长度 16 或 32，且全为十六进制字符。
pub fn valid_trace_id(candidate: &str) -> bool {
    let length = candidate.len();
    (length == 16 || length == 32) && candidate.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// 由会话键派生**进程内稳定**的轮主键：`sha256("<salt>|<key>")` 前 16 字节。
pub fn request_id_for_session(salt: &str, key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(salt.as_bytes());
    hasher.update(b"|");
    hasher.update(key.as_bytes());
    let digest = hasher.finalize();
    digest
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// 取「最后一条 user 消息」的文本作为轮键；无 user 消息或无文本内容时返回 `None`。
///
/// 用于客户端未提供任何会话键时，仍让**同一轮对话**（最后一条用户输入相同）复用主键。
pub fn turn_key(body: &Value) -> Option<String> {
    let messages = body.get("messages")?.as_array()?;
    let last_user = messages
        .iter()
        .rev()
        .find(|message| message.get("role").and_then(Value::as_str) == Some("user"))?;
    let content = last_user.get("content")?;
    let text = match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| part.get("text").and_then(Value::as_str))
            .collect::<Vec<&str>>()
            .join(""),
        _ => return None,
    };
    if text.is_empty() {
        return None;
    }
    Some(text)
}

/// 解析本轮 `conversation_request_id`。
///
/// 优先级（对照参考实现）：
/// 1. 入站 `X-Conversation-Request-ID`（客户端显式指定，直接透传）；
/// 2. 会话键派生的稳定 id（同一会话跨轮稳定）；
/// 3. 轮键（最后一条 user 文本）派生的稳定 id；
/// 4. 全新随机 id（无任何线索时的兜底）。
pub fn resolve_conversation_request_id(
    inbound: Option<&str>,
    session_key: Option<&str>,
    turn_key: Option<&str>,
) -> String {
    if let Some(value) = inbound.map(str::trim).filter(|value| !value.is_empty()) {
        return value.to_string();
    }
    if let Some(key) = session_key.map(str::trim).filter(|value| !value.is_empty()) {
        return request_id_for_session("session", key);
    }
    if let Some(key) = turn_key.map(str::trim).filter(|value| !value.is_empty()) {
        return request_id_for_session("turn", key);
    }
    new_hex_id()
}

/// 从请求体读取**客户端会话 id**（`metadata.conversation_id` / `metadata.conversationId`）。
///
/// ## 为什么放在共用层
///
/// 这是 OpenAI 请求体上的一处**非标准扩展**，但与产品线无关 —— WorkBuddy 与 Trae
/// 两条网关面对的客户端（Cursor / Cline / Continue / Cherry Studio…）写法完全一样。
/// 会话粘性依赖它区分「同一会话的不同轮次」，两处若各读一份，迟早漂移成
/// 「一条线认得 `conversationId`、另一条不认」，而症状只是**粘性静默失效**。
///
/// ★ 缺失时返回 `None`，调用方必须**整段跳过**粘性 —— 不要退化成轮级标识，
/// 那会制造一个永不命中的键（详见 [`crate::sticky::sticky_key`] 的文档）。
pub fn conversation_id_of(body: &Value) -> Option<String> {
    body.get("metadata")
        .and_then(Value::as_object)
        .and_then(|metadata| {
            metadata
                .get("conversation_id")
                .or_else(|| metadata.get("conversationId"))
        })
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// 为缺少显式会话 ID 的 Chat Completions 请求生成内容指纹。
///
/// 取首条 user 消息和首轮前的 system/developer 指令；只返回 SHA-256 摘要，避免
/// 把提示词正文作为选号表键。固定 user/install ID 不参与，否则同一客户端的不同
/// 会话会被错误地绑定到同一账号。
pub fn chat_content_identity(body: &Value) -> Option<String> {
    let messages = body.get("messages")?.as_array()?;
    let mut instructions = Vec::new();
    let mut first_user = None;
    for message in messages {
        let (Some(role), Some(content)) = (
            message.get("role").and_then(Value::as_str),
            message.get("content"),
        ) else {
            continue;
        };
        if content.is_null() {
            continue;
        }
        match role {
            "system" | "developer" if first_user.is_none() => instructions.push((role, content)),
            "user" if first_user.is_none() => first_user = Some(content),
            _ => {}
        }
        if first_user.is_some() {
            break;
        }
    }
    if instructions.is_empty() && first_user.is_none() {
        return None;
    }

    let mut hasher = Sha256::new();
    hasher.update(b"chat-content-session-v2|");
    for (role, content) in instructions
        .into_iter()
        .chain(first_user.map(|content| ("user", content)))
    {
        let encoded = serde_json::to_vec(content).ok()?;
        hasher.update(role.as_bytes());
        hasher.update((encoded.len() as u64).to_be_bytes());
        hasher.update(encoded);
    }
    Some(
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    )
}

/// 会话标识优先使用客户端 ID/请求头；无 ID 时对转换后的 Chat 消息生成内容指纹。
/// `body` 保留原协议，`chat_body` 是上游实际使用的消息形态（Messages/Responses 需要转换）。
pub fn session_key_or_content_identity(
    body: &Value,
    headers: &HeaderMap,
    chat_body: &Value,
) -> Option<String> {
    session_key_of(body, headers).or_else(|| chat_content_identity(chat_body))
}

/// 入站会话标识头的候选顺序（issue #150）。
///
/// - `x-claude-code-session-id`：Claude Code 自带的每会话 id；
/// - `x-session-id`：透明代理（billion-context 等）在出站请求上盖的稳定每会话 id；
/// - `x-conversation-id`：本网关自己对外约定过的透传头。
///
/// ★ 只认**会话级**标识。`metadata.user_id` 之类是用户维度，拿它做粘性键会把
/// 一个人的所有会话粘到同一个账号上（等于关掉负载均衡），因此**刻意不读**。
const SESSION_ID_HEADERS: [&str; 3] = [
    "x-claude-code-session-id",
    "x-session-id",
    "x-conversation-id",
];

/// 读取**会话粘性键**（body 优先，头做回退）。
///
/// ## 为什么需要回退（issue #150）
///
/// `conversation_id_of` 只认 `metadata.conversation_id` —— 那是 Cursor / Cline /
/// Continue / Cherry Studio 这类**直写 body** 的客户端的非标准扩展。Claude Code
/// 把会话 id 放在 `x-claude-code-session-id` 头里，Codex（Responses wire）放在
/// body 顶层 `session_id`。不认它们 ⇒ 没有粘性键 ⇒ 每请求在短名单里加权抽签
/// ⇒ 各厂商账号各有独立 prefix cache，跨轮命中≈0，成本接近翻倍。
///
/// 优先级：body `metadata.conversation_id` → body `session_id`（顶层或 metadata）
/// → 入站会话头（[`SESSION_ID_HEADERS`]）。body 优先是为了不改直写客户端的既有行为。
pub fn session_key_of(body: &Value, headers: &HeaderMap) -> Option<String> {
    if let Some(id) = conversation_id_of(body) {
        return Some(id);
    }
    if let Some(id) = body_session_id_of(body) {
        return Some(id);
    }
    SESSION_ID_HEADERS
        .iter()
        .find_map(|name| header_text(headers, name))
}

/// 读取单个请求头文本（去空白，空值视为未提供）。
fn header_text(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// 从请求体读取 Responses wire / Codex 的会话 id（顶层 `session_id`，或 `metadata` 内两种拼法）。
fn body_session_id_of(body: &Value) -> Option<String> {
    let top = body.get("session_id").and_then(Value::as_str);
    let meta = body
        .get("metadata")
        .and_then(Value::as_object)
        .and_then(|metadata| {
            metadata
                .get("session_id")
                .or_else(|| metadata.get("sessionId"))
        })
        .and_then(Value::as_str);
    top.or(meta)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// 会话标识的来源与值，用于 Responses transcript 的会话级隔离。
///
/// 来源也纳入身份，避免两个不同 Agent 恰好使用相同的原始 ID 时共用状态。
pub fn response_session_identity(body: &Value, headers: &HeaderMap) -> Option<String> {
    if let Some(id) = conversation_id_of(body)
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
    {
        return Some(format!("metadata.conversation_id:{id}"));
    }
    if let Some(id) = body_session_id_of(body) {
        return Some(format!("body.session_id:{id}"));
    }
    for name in SESSION_ID_HEADERS {
        if let Some(id) = header_text(headers, name) {
            return Some(format!("header.{name}:{id}"));
        }
    }
    for (name, value) in [
        ("body.conversation_id", body.get("conversation_id")),
        ("body.prompt_cache_key", body.get("prompt_cache_key")),
    ] {
        if let Some(id) = value
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
            return Some(format!("{name}:{id}"));
        }
    }
    None
}

/// 解析本轮 `conversation_id`（恒非空）。
///
/// 上游渠道校验（400 + code: 11128）要求 `X-Conversation-ID`、
/// `X-Conversation-Request-ID` 与 `X-Conversation-Message-ID` 三件套齐全；
/// 缺任一头即被判定为「非官方客户端」（`displayTips: 这次调用没通过渠道校验...`）。
///
/// 优先级（透传优先，不改变原值）：
/// 1. 客户端显式提供的非空 `conversation_id`；
/// 2. `session_key` 存在时调用 `request_id_for_session("conversation", session_key)` 派生跨轮稳定的 32 字符 hex ID（利于上游 prompt cache 与会话聚合）；
/// 3. `new_hex_id()` 随机生成 32 字符十六进制 ID。
pub fn resolve_conversation_id(
    inbound_conversation_id: Option<&str>,
    session_key: Option<&str>,
) -> String {
    if let Some(id) = inbound_conversation_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return id.to_string();
    }
    if let Some(key) = session_key.map(str::trim).filter(|s| !s.is_empty()) {
        return request_id_for_session("conversation", key);
    }
    new_hex_id()
}

/// 一轮请求的会话上下文。轮内**所有**重试必须复用同一实例。
#[derive(Debug, Clone)]
pub struct ConversationContext {
    /// 客户端会话 id（恒非空：出站必带 X-Conversation-ID）。
    pub conversation_id: String,
    /// 轮主键。
    pub conversation_request_id: String,
    /// 调用方 trace id（可为空）。
    pub trace_id: Option<String>,
}

impl ConversationContext {
    /// 新建一轮上下文（内部生成轮主键与会话主键）。
    pub fn new(
        conversation_id: Option<String>,
        inbound_request_id: Option<&str>,
        session_key: Option<&str>,
        turn_key: Option<&str>,
        trace_id: Option<String>,
    ) -> Self {
        Self {
            conversation_id: resolve_conversation_id(conversation_id.as_deref(), session_key),
            conversation_request_id: resolve_conversation_request_id(
                inbound_request_id,
                session_key,
                turn_key,
            ),
            trace_id: trace_id.filter(|value| !value.is_empty()),
        }
    }
}

/// 构造会话头族。`message_id` 由调用方传入，便于同一次请求内多处复用同一 id。
pub fn conversation_headers(
    context: &ConversationContext,
    message_id: &str,
) -> HashMap<String, String> {
    let mut headers = HashMap::new();

    // 渠道校验三件套之首：X-Conversation-ID 恒发，绝不留空
    headers.insert(
        "X-Conversation-ID".to_string(),
        context.conversation_id.clone(),
    );
    headers.insert(
        "X-Conversation-Request-ID".to_string(),
        context.conversation_request_id.clone(),
    );
    headers.insert(
        "X-Conversation-Message-ID".to_string(),
        message_id.to_string(),
    );
    headers.insert("X-Request-ID".to_string(), message_id.to_string());
    headers.insert(
        "X-Root-Request-ID".to_string(),
        context.conversation_request_id.clone(),
    );
    headers.insert(
        "X-Trace-ID".to_string(),
        context
            .trace_id
            .clone()
            .unwrap_or_else(|| context.conversation_request_id.clone()),
    );

    // B3：trace id 合法时与 X-Trace-ID 保持一致；否则轮主键合法用轮主键，
    // 都不合法时回落单次请求 id，避免发上游无法解析的值。
    let b3_trace = context
        .trace_id
        .as_deref()
        .filter(|value| valid_trace_id(value))
        .map(str::to_string)
        .unwrap_or_else(|| {
            if valid_trace_id(&context.conversation_request_id) {
                context.conversation_request_id.clone()
            } else {
                message_id.to_string()
            }
        });
    headers.insert("X-B3-TraceId".to_string(), b3_trace);
    headers.insert(
        "X-B3-SpanId".to_string(),
        message_id.chars().take(16).collect(),
    );
    headers.insert("X-B3-Sampled".to_string(), "1".to_string());

    headers
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// 会话 id 提取的**两种拼法**都必须认（客户端写法不一）；空串、非字符串、
    /// 缺失都视为「无会话 id」。
    ///
    /// 这条用例从 `routes/relay.rs` 迁来 —— 提取函数现在归本模块，两套网关共用同一份，
    /// 因此它的行为是**两条产品线共同**的契约。
    #[test]
    fn conversation_id_reads_both_spellings() {
        assert_eq!(
            conversation_id_of(&json!({"metadata": {"conversation_id": "a"}})),
            Some("a".to_string())
        );
        assert_eq!(
            conversation_id_of(&json!({"metadata": {"conversationId": "b"}})),
            Some("b".to_string())
        );
        assert_eq!(
            conversation_id_of(&json!({"metadata": {"conversation_id": ""}})),
            None,
            "空串视为无会话 id"
        );
        assert_eq!(conversation_id_of(&json!({})), None, "缺 metadata");
        assert_eq!(
            conversation_id_of(&json!({"metadata": {"conversation_id": 123}})),
            None,
            "非字符串视为无会话 id"
        );
        assert_eq!(
            conversation_id_of(&json!({"conversation_id": "x"})),
            None,
            "只认 metadata 内的键，不认顶层同名字段"
        );
    }

    #[test]
    fn chat_content_identity_distinguishes_project_developer_instructions() {
        let request = |instructions: &str| {
            json!({
                "messages": [
                    {"role": "developer", "content": instructions},
                    {"role": "user", "content": "Fix the failing test"}
                ]
            })
        };

        assert_ne!(
            chat_content_identity(&request("Project A: use Rust")),
            chat_content_identity(&request("Project B: use TypeScript")),
            "developer instructions can carry project identity and must separate sessions"
        );
    }

    #[test]
    fn session_key_falls_back_to_converted_chat_content_after_headers() {
        let source =
            json!({"system": "Project A", "messages": [{"role": "user", "content": "Fix it"}]});
        let converted = json!({"messages": [
            {"role": "system", "content": "Project A"},
            {"role": "user", "content": "Fix it"}
        ]});
        let headers = HeaderMap::new();
        assert_eq!(
            session_key_or_content_identity(&source, &headers, &converted),
            chat_content_identity(&converted),
            "converted Anthropic/Responses messages provide the content fallback"
        );

        let mut headers = HeaderMap::new();
        headers.insert(
            "x-claude-code-session-id",
            "stable-session".parse().unwrap(),
        );
        assert_eq!(
            session_key_or_content_identity(&source, &headers, &converted).as_deref(),
            Some("stable-session"),
            "an explicit client session header wins over content-derived identity"
        );
    }

    #[test]
    fn session_key_falls_back_to_inbound_headers() {
        // ★ issue #150：Claude Code 只发头、不发 body metadata ⇒ 必须有粘性键，
        //   否则每请求抽签、上游 prefix cache 全废。
        let mut headers = HeaderMap::new();
        headers.insert("x-claude-code-session-id", "cc-session".parse().unwrap());
        assert_eq!(
            session_key_of(&json!({"model": "gpt-5"}), &headers).as_deref(),
            Some("cc-session")
        );

        // 代理盖的通用头（billion-context 等）
        let mut headers = HeaderMap::new();
        headers.insert("x-session-id", "proxy-session".parse().unwrap());
        assert_eq!(
            session_key_of(&json!({}), &headers).as_deref(),
            Some("proxy-session")
        );

        // 空白头值视为未提供（否则会生成一个永不命中的粘性键）
        let mut headers = HeaderMap::new();
        headers.insert("x-session-id", "   ".parse().unwrap());
        assert_eq!(session_key_of(&json!({}), &headers), None);
    }

    #[test]
    fn session_key_reads_responses_wire_session_id() {
        // Codex（Responses wire）把会话 id 放 body 顶层
        assert_eq!(
            session_key_of(&json!({"session_id": "codex-1"}), &HeaderMap::new()).as_deref(),
            Some("codex-1")
        );
        // 也接受 metadata 内的两种拼法
        assert_eq!(
            session_key_of(
                &json!({"metadata": {"session_id": "meta-1"}}),
                &HeaderMap::new()
            )
            .as_deref(),
            Some("meta-1")
        );
    }

    #[test]
    fn response_session_identity_keeps_source_namespaces_and_supported_fallbacks() {
        let mut headers = HeaderMap::new();
        headers.insert("x-claude-code-session-id", "same-id".parse().unwrap());
        assert_eq!(
            response_session_identity(&json!({}), &headers).as_deref(),
            Some("header.x-claude-code-session-id:same-id")
        );
        assert_eq!(
            response_session_identity(&json!({"session_id": "same-id"}), &headers).as_deref(),
            Some("body.session_id:same-id"),
            "body session identity takes precedence over headers"
        );
        assert_eq!(
            response_session_identity(
                &json!({"prompt_cache_key": "cache-session"}),
                &HeaderMap::new()
            )
            .as_deref(),
            Some("body.prompt_cache_key:cache-session")
        );
        assert_eq!(
            response_session_identity(&json!({"prompt_cache_key": "  "}), &HeaderMap::new()),
            None
        );
        assert_eq!(
            response_session_identity(
                &json!({"metadata": {"conversation_id": "  "}}),
                &HeaderMap::new()
            ),
            None
        );
    }

    #[test]
    fn session_key_prefers_body_over_headers() {
        // 直写 body 的客户端行为不变：头里的值不得覆盖 body 的会话 id
        let mut headers = HeaderMap::new();
        headers.insert("x-claude-code-session-id", "from-header".parse().unwrap());
        assert_eq!(
            session_key_of(
                &json!({"metadata": {"conversation_id": "from-body"}}),
                &headers
            )
            .as_deref(),
            Some("from-body")
        );
        // body 的 session_id 也优先于头
        assert_eq!(
            session_key_of(&json!({"session_id": "body-session"}), &headers).as_deref(),
            Some("body-session")
        );
    }

    #[test]
    fn new_hex_id_is_32_hex_and_unique() {
        let first = new_hex_id();
        let second = new_hex_id();
        assert_eq!(first.len(), 32);
        assert!(first.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_ne!(first, second, "两次生成必须不同");
    }

    #[test]
    fn new_hex_id_v7_has_expected_layout() {
        let before = crate::timeutil::now_ms();
        let id = new_hex_id_v7();
        let after = crate::timeutil::now_ms();
        assert_eq!(id.len(), 32);
        assert!(id.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_eq!(&id[12..13], "7", "版本位必须是 7");
        assert!(
            matches!(id.as_bytes()[16], b'8'..=b'9' | b'a'..=b'b'),
            "variant 位必须落在 8 至 b"
        );
        let ts = i64::from_str_radix(&id[..12], 16).expect("UUIDv7 前 48 位必须是十六进制时间戳");
        assert!(before <= ts && ts <= after, "前 48 位应编码当前毫秒时间戳");
    }

    #[test]
    fn cn_turn_ids_fill_uuid_v7_and_random_trace_only_for_cn() {
        let (request_id, trace_id) = resolve_turn_ids_for_region(Region::Cn, None, None);
        let request_id = request_id.expect("CN 应补轮次 id");
        let trace_id = trace_id.expect("CN 应补 trace id");
        assert_eq!(request_id.len(), 32);
        assert_eq!(&request_id[12..13], "7");
        assert_eq!(trace_id.len(), 32);
        assert!(trace_id.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_ne!(request_id, trace_id);

        let kept = resolve_turn_ids_for_region(
            Region::Global,
            Some("req-global".to_string()),
            Some("trace-global".to_string()),
        );
        assert_eq!(kept.0.as_deref(), Some("req-global"));
        assert_eq!(kept.1.as_deref(), Some("trace-global"));
    }

    #[test]
    fn b3_trace_follows_valid_trace_id() {
        let trace = "0123456789abcdef0123456789abcdef";
        let context = ConversationContext::new(
            None,
            Some("cn-turn-id"),
            None,
            None,
            Some(trace.to_string()),
        );
        let headers = conversation_headers(&context, "deadbeefdeadbeef");
        assert_eq!(headers["X-Trace-ID"], trace);
        assert_eq!(headers["X-B3-TraceId"], trace);
        assert_eq!(headers["X-Root-Request-ID"], "cn-turn-id");
    }

    #[test]
    fn valid_trace_id_enforces_length_and_charset() {
        assert!(valid_trace_id("0123456789abcdef"));
        assert!(valid_trace_id("0123456789abcdef0123456789abcdef"));
        assert!(!valid_trace_id("0123456789abcde"), "15 位非法");
        assert!(!valid_trace_id("0123456789abcdef0"), "17 位非法");
        assert!(!valid_trace_id("0123456789abcdeg"), "非十六进制字符非法");
        assert!(!valid_trace_id(""));
    }

    #[test]
    fn inbound_request_id_wins_over_everything() {
        let resolved =
            resolve_conversation_request_id(Some("inbound-id"), Some("sess"), Some("turn"));
        assert_eq!(resolved, "inbound-id", "入站值必须直接透传");
        // 空白入站值视为未提供
        assert_ne!(
            resolve_conversation_request_id(Some("   "), None, None),
            "   "
        );
    }

    #[test]
    fn session_key_beats_turn_key_and_is_stable() {
        let from_session = resolve_conversation_request_id(None, Some("sess"), Some("turn"));
        assert_eq!(from_session, request_id_for_session("session", "sess"));
        assert_eq!(
            from_session,
            resolve_conversation_request_id(None, Some("sess"), None),
            "会话键派生必须稳定"
        );
        assert_ne!(
            from_session,
            resolve_conversation_request_id(None, None, Some("turn"))
        );
    }

    #[test]
    fn falls_back_to_random_when_no_hint() {
        let first = resolve_conversation_request_id(None, None, None);
        let second = resolve_conversation_request_id(None, None, None);
        assert_eq!(first.len(), 32);
        assert_ne!(first, second, "无线索时必须随机而非恒定");
    }

    #[test]
    fn turn_key_reads_last_user_message() {
        let body = json!({"messages": [
            {"role": "user", "content": "first"},
            {"role": "assistant", "content": "reply"},
            {"role": "user", "content": "second"}
        ]});
        assert_eq!(turn_key(&body).as_deref(), Some("second"));
    }

    #[test]
    fn turn_key_handles_multimodal_and_missing_cases() {
        let multimodal = json!({"messages": [{"role": "user", "content": [
            {"type": "text", "text": "a"}, {"type": "image_url", "image_url": {"url": "x"}}, {"type": "text", "text": "b"}
        ]}]});
        assert_eq!(turn_key(&multimodal).as_deref(), Some("ab"));

        assert_eq!(turn_key(&json!({"messages": []})), None);
        assert_eq!(
            turn_key(&json!({"messages": [{"role": "assistant", "content": "x"}]})),
            None
        );
        assert_eq!(
            turn_key(&json!({"messages": [{"role": "user", "content": ""}]})),
            None
        );
        assert_eq!(turn_key(&json!({})), None);
    }

    #[test]
    fn conversation_headers_include_full_family() {
        let context = ConversationContext::new(
            Some("conv-1".to_string()),
            None,
            Some("sess-key"),
            None,
            Some("trace-1".to_string()),
        );
        let headers = conversation_headers(&context, "msg-1");
        assert_eq!(headers["X-Conversation-ID"], "conv-1");
        assert_eq!(
            headers["X-Conversation-Request-ID"],
            context.conversation_request_id
        );
        assert_eq!(headers["X-Conversation-Message-ID"], "msg-1");
        assert_eq!(headers["X-Request-ID"], "msg-1");
        assert_eq!(
            headers["X-Root-Request-ID"],
            context.conversation_request_id
        );
        assert_eq!(headers["X-Trace-ID"], "trace-1");
        assert_eq!(
            headers["X-B3-TraceId"], context.conversation_request_id,
            "会话键派生的 32 位 hex 本身即合法 trace id"
        );
        assert_eq!(headers["X-B3-SpanId"], "msg-1");
        assert_eq!(headers["X-B3-Sampled"], "1");
    }

    #[test]
    fn b3_trace_falls_back_when_request_id_is_not_a_valid_trace_id() {
        // 客户端透传一个非十六进制、非 16/32 位的 id → B3 必须回落 message id，
        // 否则会把上游无法解析的值发出去。
        let context = ConversationContext::new(None, Some("req-abc-123"), None, None, None);
        assert_eq!(context.conversation_request_id, "req-abc-123");
        let headers = conversation_headers(&context, "deadbeefdeadbeef");
        assert_eq!(headers["X-B3-TraceId"], "deadbeefdeadbeef");
        assert_eq!(
            headers["X-Conversation-Request-ID"], "req-abc-123",
            "回退只影响 B3，轮主键仍用客户端原值"
        );
    }

    #[test]
    fn conversation_id_falls_back_when_absent() {
        let context = ConversationContext::new(None, None, None, None, None);
        let headers = conversation_headers(&context, "msg-1");
        assert_eq!(
            headers["X-Conversation-ID"], context.conversation_id,
            "渠道校验要求 X-Conversation-ID 恒非空"
        );
        assert_eq!(context.conversation_id.len(), 32, "兜底现造 32 位 hex");
        assert!(valid_trace_id(&context.conversation_id));
        // 轮主键为随机 32 hex → 恰好是合法 trace id，故 B3 采用轮主键
        assert_eq!(headers["X-B3-TraceId"], context.conversation_request_id);
    }

    #[test]
    fn resolve_conversation_id_priority_matches_design() {
        // 1. 显式透传优先
        let direct = resolve_conversation_id(Some("custom-conv-id"), Some("session-key"));
        assert_eq!(direct, "custom-conv-id");

        // 2. 缺失但有 session_key 时稳定派生
        let from_session = resolve_conversation_id(None, Some("my-session-key"));
        assert_eq!(from_session.len(), 32);
        assert_eq!(
            from_session,
            resolve_conversation_id(None, Some("my-session-key")),
            "同 session_key 必须生成相同的稳定 ID"
        );
        assert_ne!(
            from_session,
            resolve_conversation_id(None, Some("other-session-key")),
            "不同 session_key 应生成不同 ID"
        );

        // 3. 均无时全新随机
        let random1 = resolve_conversation_id(None, None);
        let random2 = resolve_conversation_id(None, None);
        assert_eq!(random1.len(), 32);
        assert_ne!(random1, random2);
    }

    #[test]
    fn trace_id_falls_back_to_request_id() {
        let context = ConversationContext::new(None, None, Some("k"), None, None);
        let headers = conversation_headers(&context, "m");
        assert_eq!(headers["X-Trace-ID"], context.conversation_request_id);
    }

    #[test]
    fn span_id_is_truncated_to_16_chars() {
        let headers = conversation_headers(
            &ConversationContext::new(None, None, None, None, None),
            "0123456789abcdef0123456789abcdef",
        );
        assert_eq!(headers["X-B3-SpanId"], "0123456789abcdef");
    }

    #[test]
    fn same_turn_reuses_request_id_across_retries() {
        // 轮内复用：同一 ConversationContext 生成的头族，轮主键恒定不变
        let context = ConversationContext::new(None, None, Some("sess"), None, None);
        let first = conversation_headers(&context, "msg-a");
        let second = conversation_headers(&context, "msg-b");
        assert_eq!(
            first["X-Conversation-Request-ID"], second["X-Conversation-Request-ID"],
            "换号重试必须复用同一轮主键"
        );
        assert_ne!(
            first["X-Request-ID"], second["X-Request-ID"],
            "单次请求 id 必须各自独立"
        );
    }
}
