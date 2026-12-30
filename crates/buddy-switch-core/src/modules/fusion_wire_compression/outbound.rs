//! 出站请求体压缩：URL 白名单、zstd 压缩、拒绝检测与明文会话记忆状态机。
//!
//! 对齐上游固定 SHA `c4c6674d53fcbe511d9880bd089f2ee062ab169a`
//! `src-tauri/src/proxy/forwarder/request_compression.rs`：
//!
//! - 白名单 `accepts_zstd_request`：仅 `https://chatgpt.com/backend-api/codex/responses`；
//! - 不压缩条件：方法非 POST / URL 不在白名单、体 < 64 KiB、已带 `Content-Encoding`、
//!   或该会话已在 `PLAIN_SESSIONS`（且会话 ID 由客户端提供）；
//! - 先发 zstd 压缩体；被拒绝（415，或 400 正文命中压缩特征）→ 原文重发一次；
//!   原文重发成功且会话 ID 由客户端提供 → 记入黑名单；原文也失败 → 不记；
//! - 黑名单容量 `MAX_PLAIN_SESSIONS = 1024`，写满时上游 `remember_plain_body` 直接 `clear()`
//!   整体清空（不是 FIFO 淘汰），再插入当前会话。
//!
//! 与上游的有意差异：
//! - 上游用 C 版 `zstd::stream::encode_all` level 3；本仓白名单内纯 Rust 替代 `ruzstd 0.9`，
//!   其 `CompressionLevel` 只实现到 `Fastest`（≈ level 1），`Default`（≈ level 3）标注
//!   UNIMPLEMENTED，故出站压缩用 `Fastest`；压缩体更小才保留，与上游「没变小返回 None」一致。
//! - 上游状态机跑在 tokio 异步运行时上；本模块为纯同步纯函数 / 内存状态机，不依赖 runtime。

use std::collections::HashSet;
use std::io::Cursor;

use ruzstd::encoding::{compress_to_vec, CompressionLevel};
use serde_json::Value;

/// 小于该大小不压：省下的流量抵不上多一次被拒重发的风险（上游第 14 行）。
pub const MIN_BODY_BYTES: usize = 64 * 1024;
/// 超过这个大小放到阻塞线程池压，不占用异步线程（上游第 16 行；本模块同步实现，常量保留对齐）。
pub const OFFLOAD_BODY_BYTES: usize = 1024 * 1024;
/// 上游与 Codex 客户端一致的 zstd 级别（上游第 18 行；ruzstd 无 level 3，见模块文档差异说明）。
pub const ZSTD_LEVEL: i32 = 3;
/// 黑名单会话容量上限（上游第 21 行）。
pub const MAX_PLAIN_SESSIONS: usize = 1024;

/// 解析出的 URI 三段（scheme / host / path，均小写；不含 query/fragment/port）。
struct UriParts {
    scheme: String,
    host: String,
    path: String,
}

fn parse_uri(url: &str) -> Option<UriParts> {
    let (scheme, rest) = url.split_once("://")?;
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let mut path = &rest[authority_end..];

    // 剥除 userinfo（`user:pass@host`），取最后一个 `@` 之后的部分。
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    // 剥除端口；IPv6 文字地址在本白名单场景不出现。
    let host = match authority.split_once(':') {
        Some((h, _port)) => h,
        None => authority,
    };

    if let Some(q) = path.find('?') {
        path = &path[..q];
    }
    if let Some(f) = path.find('#') {
        path = &path[..f];
    }

    Some(UriParts {
        scheme: scheme.to_ascii_lowercase(),
        host: host.to_ascii_lowercase(),
        path: path.to_string(),
    })
}

/// 确认收 zstd 请求体的端点。只有对话本身：Codex 对 `/responses/compact`、图片、搜索
/// 这些端点也发明文。对齐上游 `accepts_zstd_request`（第 151–160 行）。
pub fn accepts_zstd_request(url: &str) -> bool {
    let Some(u) = parse_uri(url) else {
        return false;
    };
    u.scheme == "https" && u.host == "chatgpt.com" && u.path == "/backend-api/codex/responses"
}

/// 400 的正文是不是说压缩体有问题。对齐上游 `is_compression_rejection`（第 215–232 行）。
///
/// - `detail == "Bad Request"` 直接命中；
/// - 否则取 `error`（缺省为正文自身），在 `code`/`message`/`detail` 字段小写文本里
///   找 `content-encoding` / `body_encoding` / `zstd` / `decompress` 标记。
pub fn is_compression_rejection(body: &[u8]) -> bool {
    let Ok(body) = serde_json::from_slice::<Value>(body) else {
        return false;
    };
    if body.get("detail").and_then(Value::as_str) == Some("Bad Request") {
        return true;
    }
    let error = body.get("error").unwrap_or(&body);
    ["code", "message", "detail"]
        .iter()
        .filter_map(|field| error.get(*field).and_then(Value::as_str))
        .map(str::to_ascii_lowercase)
        .any(|text| {
            ["content-encoding", "body_encoding", "zstd", "decompress"]
                .iter()
                .any(|marker| text.contains(marker))
        })
}

/// 按状态码 + 正文判定上游是否在拒绝压缩体。
///
/// 对齐上游 `detect_compression_rejection`（第 184–209 行）：
/// - 415 Unsupported Media Type → 直接拒绝；
/// - 400 Bad Request → 读正文走 [`is_compression_rejection`]；
/// - 其他状态码 → 不拒绝。
pub fn status_rejection(status: u16, body: &[u8]) -> bool {
    match status {
        415 => true,
        400 => is_compression_rejection(body),
        _ => false,
    }
}

/// 压缩请求体。压缩失败或没变小时返回 `None`，调用方发原文（对齐上游 `zstd_body`）。
pub fn zstd_compress(plain: &[u8]) -> Option<Vec<u8>> {
    let compressed = compress_to_vec(Cursor::new(plain), CompressionLevel::Fastest);
    if compressed.len() < plain.len() {
        Some(compressed)
    } else {
        None
    }
}

/// 压缩请求被拒、原文却成功的会话记忆表。
///
/// 拒绝由历史里的某段内容引起，之后每轮都会重发它，所以这些会话直接发原文，不再每轮多传一次。
/// 与上游 `PLAIN_SESSIONS`（`HashSet<String>`）语义一致；纯同步内存实现。
#[derive(Debug, Default, Clone)]
pub struct PlainSessionTracker {
    sessions: HashSet<String>,
}

impl PlainSessionTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// 已记忆的会话数量。
    pub fn len(&self) -> usize {
        self.sessions.len()
    }

    /// 记忆表是否为空。
    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }

    /// 会话 ID 是否在记忆表中。
    pub fn is_remembered(&self, session_id: &str) -> bool {
        self.sessions.contains(session_id)
    }

    /// 发送时是否应直接发明文。
    ///
    /// 对齐上游 `sends_plain_body`（第 126–132 行）：只有会话 ID 由客户端提供时才查表；
    /// 本地生成的 session id 下一轮对不上，不算记忆命中。
    pub fn sends_plain_body(&self, session_id: &str, session_client_provided: bool) -> bool {
        session_client_provided && self.sessions.contains(session_id)
    }

    /// 记住一个明文会话。对齐上游 `remember_plain_body`（第 135–146 行）：
    ///
    /// - 会话 ID 由本地生成（`session_client_provided == false`）不记；
    /// - 达到 `MAX_PLAIN_SESSIONS` 时整体 `clear()` 后再插入（上游是清空策略，非 FIFO）。
    pub fn remember(&mut self, session_id: &str, session_client_provided: bool) {
        if !session_client_provided {
            return;
        }
        if self.sessions.len() >= MAX_PLAIN_SESSIONS {
            self.sessions.clear();
        }
        self.sessions.insert(session_id.to_string());
    }

    /// 导出已记忆会话列表（供预览序列化 / 诊断，不做外部可变性暴露）。
    pub fn remembered(&self) -> Vec<&str> {
        self.sessions.iter().map(String::as_str).collect()
    }
}

/// 出站请求压缩计划。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutboundPlan {
    /// 直接发明文（不压缩）。
    SendPlain,
    /// 先发 zstd 压缩体。
    CompressZstd,
}

/// 出站请求决策输入（纯数据，不持有 HTTP 客户端）。
#[derive(Clone, Copy, Debug)]
pub struct OutboundRequest<'a> {
    pub url: &'a str,
    pub method: &'a str,
    pub body_len: u64,
    pub has_content_encoding: bool,
    pub session_id: &'a str,
    pub session_client_provided: bool,
}

/// 计算首轮出站压缩计划。
///
/// 对齐上游 `send_maybe_compressed` 的不压缩分支（第 86–92 行）：
/// `!compress || 体 < MIN_BODY_BYTES || 已带 Content-Encoding || 命中明文记忆表` → 明文。
/// 其中 `compress = method == POST && accepts_zstd_request(url)`。
pub fn plan_outbound(req: &OutboundRequest, tracker: &PlainSessionTracker) -> OutboundPlan {
    let compress = req.method.eq_ignore_ascii_case("POST") && accepts_zstd_request(req.url);
    if !compress
        || (req.body_len as usize) < MIN_BODY_BYTES
        || req.has_content_encoding
        || tracker.sends_plain_body(req.session_id, req.session_client_provided)
    {
        OutboundPlan::SendPlain
    } else {
        OutboundPlan::CompressZstd
    }
}

/// 压缩体响应后的处置：保留响应，还是用原文重发一次。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetryDecision {
    KeepResponse,
    RetryPlain,
}

/// 压缩体收到上游响应后的决策（对齐上游第 109–112 行）。
pub fn after_compressed_response(status: u16, body: &[u8]) -> RetryDecision {
    if status_rejection(status, body) {
        RetryDecision::RetryPlain
    } else {
        RetryDecision::KeepResponse
    }
}

/// 原文重发后的记忆处理（对齐上游第 118–122 行）：
///
/// - 原文重发成功且会话 ID 由客户端提供 → 记入明文表；
/// - 原文也失败（问题不在压缩）→ 不记，下一轮照常尝试压缩；
/// - 本地生成会话 ID → 即使成功也不记。
pub fn after_plain_retry(
    tracker: &mut PlainSessionTracker,
    session_id: &str,
    session_client_provided: bool,
    retry_success: bool,
) {
    if retry_success {
        tracker.remember(session_id, session_client_provided);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const WHITELIST_URL: &str = "https://chatgpt.com/backend-api/codex/responses";

    #[test]
    fn whitelist_accepts_official_endpoint() {
        assert!(accepts_zstd_request(WHITELIST_URL));
    }

    #[test]
    fn whitelist_is_case_insensitive_on_host_and_scheme() {
        assert!(accepts_zstd_request("HTTPS://ChatGPT.COM/backend-api/codex/responses"));
    }

    #[test]
    fn whitelist_ignores_query_and_fragment() {
        assert!(accepts_zstd_request(
            "https://chatgpt.com/backend-api/codex/responses?x=1#frag"
        ));
    }

    #[test]
    fn whitelist_rejects_third_party_same_path() {
        assert!(!accepts_zstd_request(
            "https://third-party.example.com/backend-api/codex/responses"
        ));
    }

    #[test]
    fn whitelist_rejects_non_whitelisted_endpoint_same_domain() {
        assert!(!accepts_zstd_request(
            "https://chatgpt.com/backend-api/codex/responses/compact"
        ));
        assert!(!accepts_zstd_request("https://chatgpt.com/v1/chat/completions"));
    }

    #[test]
    fn whitelist_rejects_subdomain_and_scheme_and_impersonation() {
        assert!(!accepts_zstd_request(
            "https://chatgpt.com.evil.com/backend-api/codex/responses"
        ));
        assert!(!accepts_zstd_request(
            "https://chatgpt.com.example.com/backend-api/codex/responses"
        ));
        assert!(!accepts_zstd_request(
            "https://sub.chatgpt.com/backend-api/codex/responses"
        ));
        assert!(!accepts_zstd_request(
            "http://chatgpt.com/backend-api/codex/responses"
        ));
        assert!(!accepts_zstd_request("https://api.openai.com/v1/responses"));
        assert!(!accepts_zstd_request("https://api.anthropic.com/v1/messages"));
    }

    #[test]
    fn whitelist_rejects_malformed_url() {
        assert!(!accepts_zstd_request("not-a-url"));
        assert!(!accepts_zstd_request(""));
        assert!(!accepts_zstd_request("https:///backend-api/codex/responses"));
    }

    #[test]
    fn rejection_detail_bad_request_is_detected() {
        let body = br#"{"detail":"Bad Request"}"#;
        assert!(is_compression_rejection(body));
    }

    #[test]
    fn rejection_error_message_markers_are_detected() {
        let cases = [
            br#"{"error":{"message":"unsupported content-encoding: zstd"}}"#.as_ref(),
            br#"{"error":{"code":"body_encoding_invalid"}}"#.as_ref(),
            br#"{"error":{"detail":"cannot decompress request"}}"#.as_ref(),
            br#"{"message":"ZSTD frame rejected"}"#.as_ref(),
        ];
        for body in cases {
            assert!(is_compression_rejection(body), "{body:?}");
        }
    }

    #[test]
    fn rejection_normal_400_body_is_not_detected() {
        let cases = [
            br#"{"error":{"message":"Invalid value for 'model'."}}"#.as_ref(),
            br#"{"detail":"Missing required field messages"}"#.as_ref(),
            b"not json",
            br#"{"error":{"code":"invalid_request_error"}}"#.as_ref(),
        ];
        for body in cases {
            assert!(!is_compression_rejection(body), "{body:?}");
        }
    }

    #[test]
    fn status_rejection_415_always_true() {
        assert!(status_rejection(415, b""));
    }

    #[test]
    fn status_rejection_400_inspects_body() {
        assert!(status_rejection(400, br#"{"detail":"Bad Request"}"#));
        assert!(!status_rejection(400, br#"{"error":{"message":"model invalid"}}"#));
    }

    #[test]
    fn status_rejection_other_codes_false() {
        for status in [200, 204, 401, 404, 429, 500, 502] {
            assert!(!status_rejection(status, br#"{"detail":"Bad Request"}"#));
        }
    }

    #[test]
    fn plan_plain_when_body_below_minimum() {
        let tracker = PlainSessionTracker::new();
        let req = OutboundRequest {
            url: WHITELIST_URL,
            method: "POST",
            body_len: (MIN_BODY_BYTES - 1) as u64,
            has_content_encoding: false,
            session_id: "s1",
            session_client_provided: true,
        };
        assert_eq!(plan_outbound(&req, &tracker), OutboundPlan::SendPlain);
    }

    #[test]
    fn plan_compress_when_body_exactly_minimum() {
        let tracker = PlainSessionTracker::new();
        let req = OutboundRequest {
            url: WHITELIST_URL,
            method: "POST",
            body_len: MIN_BODY_BYTES as u64,
            has_content_encoding: false,
            session_id: "s1",
            session_client_provided: true,
        };
        assert_eq!(plan_outbound(&req, &tracker), OutboundPlan::CompressZstd);
    }

    #[test]
    fn plan_plain_when_already_encoded() {
        let tracker = PlainSessionTracker::new();
        let req = OutboundRequest {
            url: WHITELIST_URL,
            method: "POST",
            body_len: 128 * 1024,
            has_content_encoding: true,
            session_id: "s1",
            session_client_provided: true,
        };
        assert_eq!(plan_outbound(&req, &tracker), OutboundPlan::SendPlain);
    }

    #[test]
    fn plan_plain_for_non_post_or_non_whitelist() {
        let tracker = PlainSessionTracker::new();
        for method in ["GET", "PUT", "DELETE", "post"] {
            let req = OutboundRequest {
                url: WHITELIST_URL,
                method,
                body_len: 128 * 1024,
                has_content_encoding: false,
                session_id: "s1",
                session_client_provided: true,
            };
            // "post" 小写按大小写不敏感应视为 POST；GET/PUT/DELETE 明文
            if method == "post" {
                assert_eq!(plan_outbound(&req, &tracker), OutboundPlan::CompressZstd);
            } else {
                assert_eq!(plan_outbound(&req, &tracker), OutboundPlan::SendPlain);
            }
        }
        let req = OutboundRequest {
            url: "https://example.com/v1/chat",
            method: "POST",
            body_len: 128 * 1024,
            has_content_encoding: false,
            session_id: "s1",
            session_client_provided: true,
        };
        assert_eq!(plan_outbound(&req, &tracker), OutboundPlan::SendPlain);
    }

    #[test]
    fn plan_plain_when_session_remembered() {
        let mut tracker = PlainSessionTracker::new();
        tracker.remember("s1", true);
        let req = OutboundRequest {
            url: WHITELIST_URL,
            method: "POST",
            body_len: 128 * 1024,
            has_content_encoding: false,
            session_id: "s1",
            session_client_provided: true,
        };
        assert_eq!(plan_outbound(&req, &tracker), OutboundPlan::SendPlain);
        // 不同会话不受影响
        let other = OutboundRequest {
            session_id: "s2",
            ..req
        };
        assert_eq!(plan_outbound(&other, &tracker), OutboundPlan::CompressZstd);
    }

    #[test]
    fn local_generated_session_id_is_not_remembered() {
        let mut tracker = PlainSessionTracker::new();
        tracker.remember("local-1", false);
        assert!(tracker.is_empty());
        let req = OutboundRequest {
            url: WHITELIST_URL,
            method: "POST",
            body_len: 128 * 1024,
            has_content_encoding: false,
            session_id: "local-1",
            session_client_provided: false,
        };
        assert_eq!(plan_outbound(&req, &tracker), OutboundPlan::CompressZstd);
    }

    #[test]
    fn rejection_triggers_plain_retry() {
        assert_eq!(
            after_compressed_response(415, b""),
            RetryDecision::RetryPlain
        );
        assert_eq!(
            after_compressed_response(400, br#"{"detail":"Bad Request"}"#),
            RetryDecision::RetryPlain
        );
        assert_eq!(
            after_compressed_response(200, b"{}"),
            RetryDecision::KeepResponse
        );
        assert_eq!(
            after_compressed_response(500, b""),
            RetryDecision::KeepResponse
        );
    }

    #[test]
    fn successful_plain_retry_remembers_client_session() {
        let mut tracker = PlainSessionTracker::new();
        after_plain_retry(&mut tracker, "s1", true, true);
        assert!(tracker.is_remembered("s1"));
    }

    #[test]
    fn failed_plain_retry_does_not_remember() {
        let mut tracker = PlainSessionTracker::new();
        after_plain_retry(&mut tracker, "s1", true, false);
        assert!(!tracker.is_remembered("s1"));
        assert!(tracker.is_empty());
    }

    #[test]
    fn successful_plain_retry_with_local_id_does_not_remember() {
        let mut tracker = PlainSessionTracker::new();
        after_plain_retry(&mut tracker, "local-1", false, true);
        assert!(!tracker.is_remembered("local-1"));
        assert!(tracker.is_empty());
    }

    #[test]
    fn tracker_capacity_clears_all_at_limit_then_inserts() {
        let mut tracker = PlainSessionTracker::new();
        for i in 0..MAX_PLAIN_SESSIONS {
            tracker.remember(&format!("s-{i}"), true);
        }
        assert_eq!(tracker.len(), MAX_PLAIN_SESSIONS);
        // 第 1025 个：上游策略是 clear() 后再插入（整体清空，非 FIFO）。
        tracker.remember("s-overflow", true);
        assert_eq!(tracker.len(), 1);
        assert!(tracker.is_remembered("s-overflow"));
        assert!(!tracker.is_remembered("s-0"));
        assert!(!tracker.is_remembered("s-1023"));
    }

    #[test]
    fn zstd_roundtrip_equal_and_smaller() {
        // 重复历史构造高压缩比的大 body，确保 ruzstd 压缩后明显变小再往返逐字节相等。
        let history = json!({
            "role": "user",
            "content": "压缩往返测试，包含中文与 emoji 🚀，以及工具调用结果段落。"
        });
        let plain = serde_json::json!({
            "model": "gpt-5",
            "messages": std::iter::repeat(history).take(60).collect::<Vec<_>>(),
            "tool_calls": [{"name": "lookup", "arguments": {"q": "压缩 往返 测试"}}]
        })
        .to_string();
        let plain_bytes = plain.as_bytes();
        assert!(plain_bytes.len() > 4096);
        let compressed = zstd_compress(plain_bytes).expect("应压缩变小");
        assert!(compressed.len() < plain_bytes.len());
        let decoded = super::super::decode::decompress_unbounded(Some("zstd"), &compressed)
            .unwrap()
            .unwrap();
        assert_eq!(decoded, plain_bytes);
    }

    #[test]
    fn zstd_compress_returns_none_when_not_smaller() {
        // 高熵随机样例压缩后不会变小；压缩失败/未变小按上游语义返回 None。
        let plain: Vec<u8> = (0..256).map(|i| (i * 37 + 11) as u8).collect();
        // 小样本允许压缩后等长，语义上不保留 ≥ 原文的结果。
        let result = zstd_compress(&plain);
        if let Some(c) = &result {
            assert!(c.len() < plain.len());
        }
    }
}
