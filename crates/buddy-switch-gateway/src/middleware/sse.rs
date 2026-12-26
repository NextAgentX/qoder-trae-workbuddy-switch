//! 流式 `on_event` 挂点的字节流包装器（WP-A / M-5）。
//!
//! ## 空链 / 未声明钩子：零开销透传
//!
//! 链为空，或没有任何中间件声明 [`Hook::OnEvent`] 时，[`wrap_event_stream`] 直接返回
//! 上游流的恒等包装：**不逐 chunk 做 JSON 解析**、不构造 `EventCtx`、无额外等待，字节
//! 与改造前完全一致（DoD1：关闭时旧行为对拍字节不变）。
//!
//! ## 有钩子：真实 SSE 帧解析
//!
//! 有 `on_event` 中间件时，按 SSE 规范跨 chunk 缓冲并解析完整帧：
//! - 空行（`\n\n` / `\r\n\r\n`）分隔事件；`event:` / 多行 `data:` / `:` 注释行分别处理；
//! - `data` 解析为 JSON 放入 [`EventCtx.event`]；**非 JSON data 安全透传**，不把原文本破坏；
//! - `event_index` 按 SSE 事件递增（不是按 chunk）；
//! - 中间件改写 event 后序列化回 SSE 帧继续流；`Reject` fail-closed：中断上游，向客户端
//!   发一条 `event: error` 错误帧，之后不再转发任何上游事件。
//!
//! 审计（`invoke / timeout / crash / deny`）在流结束（或中断）时批量落盘，见 [`audit`]。

use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use axum::body::Bytes;
use futures_util::{Stream, StreamExt};
use serde_json::{json, Value};

use super::audit::persist_host_audit;
use super::{EventCtx, Hook, MiddlewareAuditRecord, MiddlewareChain, MiddlewareOutcome};

/// 进程内流 id 分配器（仅用于有状态中间件关联同一条 SSE 流的事件）。
static NEXT_STREAM_ID: AtomicU64 = AtomicU64::new(1);

/// 流被提前 drop（客户端断开）时清理有状态中间件的缓冲。
struct StreamEndGuard {
    chain: Arc<MiddlewareChain>,
    stream_id: u64,
}

impl Drop for StreamEndGuard {
    fn drop(&mut self) {
        let _ = self.chain.finish_stream(self.stream_id);
    }
}

/// 一条解析完成的 SSE 帧。
struct SseFrame {
    /// `event:` 名（缺省为 `None`）。
    event: Option<String>,
    /// 拼接后的 `data:` 文本（多行 data 以 `\n` 连接）。
    data: String,
    /// 原始帧文本（含末尾空行）；未改写时逐字节回写，保证非 JSON / 注释帧不被破坏。
    raw: String,
}

/// 在缓冲里定位空行分隔符，返回 `(帧头长度, 分隔符长度)`。
fn find_blank_line(buf: &str) -> Option<(usize, usize)> {
    let bytes = buf.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            let cr = i > 0 && bytes[i - 1] == b'\r';
            if cr && i + 3 < bytes.len() && bytes[i + 1] == b'\r' && bytes[i + 2] == b'\n' {
                return Some((i - 1, 4));
            }
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                return Some((i, 2));
            }
        }
        i += 1;
    }
    None
}

/// 从缓冲解析完整帧；不完整的尾部留在缓冲里等下一块。
fn parse_frames(buffer: &mut String) -> Vec<SseFrame> {
    let mut frames = Vec::new();
    while let Some((head_len, term_len)) = find_blank_line(buffer) {
        let head = buffer[..head_len].to_string();
        let raw = buffer[..head_len + term_len].to_string();
        buffer.drain(..head_len + term_len);

        let mut event: Option<String> = None;
        let mut data_lines: Vec<String> = Vec::new();
        for line in head.lines() {
            let line = line.trim_end_matches('\r');
            if let Some(rest) = line.strip_prefix("event:") {
                event = Some(rest.trim().to_string());
            } else if let Some(rest) = line.strip_prefix("data:") {
                data_lines.push(rest.trim_start().to_string());
            }
            // `:` 注释行 / `id:` 等其它字段不参与事件体。
        }
        frames.push(SseFrame {
            event,
            data: data_lines.join("\n"),
            raw,
        });
    }
    frames
}

/// 把改写后的事件 JSON 序列化回 SSE 帧。
fn serialize_frame(event: &Option<String>, data: &str) -> String {
    let mut out = String::new();
    if let Some(ev) = event {
        out.push_str(&format!("event: {ev}\n"));
    }
    out.push_str(&format!("data: {data}\n\n"));
    out
}

/// 按机器码选错误信封类型（与 HTTP 错误映射同一套口径）。
fn reject_kind(code: &str) -> &'static str {
    match code {
        c if c.starts_with("err.privacy.") => "permission_error",
        c if c.starts_with("err.plugin.") => "server_error",
        _ => "invalid_request_error",
    }
}

/// 把 `on_event` 中间件挂到上游字节流上。
///
/// - 空链 / 无 `on_event` 声明：恒等透传，字节零变化；
/// - 有钩子：逐帧解析、改写 / 拒绝；`Reject` 中断流并发错误帧。
pub fn wrap_event_stream<S, E>(
    chain: Arc<MiddlewareChain>,
    protocol: &str,
    upstream: S,
) -> Pin<Box<dyn Stream<Item = Result<Bytes, E>> + Send>>
where
    S: Stream<Item = Result<Bytes, E>> + Send + 'static,
    E: std::error::Error + Send + 'static,
{
    // 空链或未声明事件钩子：直接恒等包装，不做任何 JSON 解析。
    if !chain.declares(Hook::OnEvent) {
        return Box::pin(upstream);
    }

    let protocol = protocol.to_string();
    let stream_id = NEXT_STREAM_ID.fetch_add(1, Ordering::Relaxed);
    Box::pin(async_stream::stream! {
        let mut buffer = String::new();
        let mut upstream = Box::pin(upstream);
        let mut index: u64 = 0;
        let mut event_audit: Vec<MiddlewareAuditRecord> = Vec::new();
        let _cleanup = StreamEndGuard {
            chain: chain.clone(),
            stream_id,
        };

        while let Some(item) = upstream.next().await {
            match item {
                Err(error) => {
                    persist_host_audit(&event_audit);
                    yield Err(error);
                    return;
                }
                Ok(chunk) => {
                    buffer.push_str(&String::from_utf8_lossy(&chunk));
                    for frame in parse_frames(&mut buffer) {
                        let parsed: Option<Value> = serde_json::from_str(&frame.data).ok();
                        let event_value = parsed.clone().unwrap_or(Value::Null);
                        let mut ctx = EventCtx {
                            stream_id,
                            protocol: protocol.clone(),
                            index,
                            event: event_value,
                        };
                        index += 1;

                        let result = chain.run_event(&mut ctx).await;
                        // 仅记录有实际动作的事件（改写 / 拒绝 / 错误），避免关闭态每帧写审计。
                        event_audit.extend(result.audit.into_iter().filter(|record| {
                            !matches!(record.status, super::MiddlewareAuditStatus::Continue)
                                || !record.fields.is_empty()
                        }));

                        match result.outcome {
                            MiddlewareOutcome::Reject { code, message } => {
                                // fail-closed：不再转发后续上游事件，只发一条错误帧。
                                let payload = json!({
                                    "error": {
                                        "message": message,
                                        "type": reject_kind(&code),
                                        "code": code,
                                    }
                                });
                                let error_frame =
                                    format!("event: error\ndata: {}\n\n", payload);
                                persist_host_audit(&event_audit);
                                yield Ok(Bytes::from(error_frame));
                                return;
                            }
                            MiddlewareOutcome::Continue => {
                                let rewritten = match parsed.as_ref() {
                                    Some(before) => ctx.event != Value::Null && &ctx.event != before,
                                    // 非 JSON data：原样透传，不把原文本破坏。
                                    None => false,
                                };
                                if rewritten {
                                    let frame = serialize_frame(&frame.event, &ctx.event.to_string());
                                    yield Ok(Bytes::from(frame));
                                } else {
                                    yield Ok(Bytes::from(frame.raw));
                                }
                            }
                        }
                    }
                }
            }
        }

        // 尾部未以空行结束的帧：原样 flush，不补全、不改写。
        if !buffer.trim().is_empty() {
            yield Ok(Bytes::from(buffer.clone()));
            buffer.clear();
        }
        // 有状态中间件（如占位符回填）的跨事件缓冲尾部：flush 后结束流。
        let tail = chain.finish_stream(stream_id);
        if !tail.is_empty() {
            yield Ok(Bytes::from(tail));
        }
        persist_host_audit(&event_audit);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::middleware::{Hook, Middleware, MiddlewareMeta, OnError};
    use futures_util::stream;

    /// 测试动作：放行不改写 / 改写事件模型 / 拒绝。
    enum Action {
        Pass,
        Rewrite { field: String, value: Value },
        Reject { code: String, message: String },
    }

    struct TestEventMw {
        meta: MiddlewareMeta,
        action: Action,
    }

    impl TestEventMw {
        #[allow(clippy::new_ret_no_self)]
        fn new(id: &str, action: Action) -> Arc<dyn Middleware> {
            Arc::new(Self {
                meta: MiddlewareMeta {
                    id: id.to_string(),
                    order: 10,
                    hooks: vec![Hook::OnEvent],
                    on_error: OnError::Keep,
                    timeout_ms: MiddlewareMeta::normalize_timeout_ms(20),
                },
                action,
            })
        }
    }

    impl Middleware for TestEventMw {
        fn meta(&self) -> &MiddlewareMeta {
            &self.meta
        }

        fn on_event(&self, ctx: &mut EventCtx) -> crate::middleware::MiddlewareInvoke {
            match &self.action {
                Action::Pass => crate::middleware::MiddlewareInvoke::default(),
                Action::Rewrite { field, value } => {
                    if let Some(obj) = ctx.event.as_object_mut() {
                        obj.insert(field.clone(), value.clone());
                    }
                    crate::middleware::MiddlewareInvoke {
                        outcome: MiddlewareOutcome::Continue,
                        fields: vec![field.clone()],
                    }
                }
                Action::Reject { code, message } => crate::middleware::MiddlewareInvoke {
                    outcome: MiddlewareOutcome::Reject {
                        code: code.clone(),
                        message: message.clone(),
                    },
                    fields: Vec::new(),
                },
            }
        }
    }

    async fn collect(
        chain: Arc<MiddlewareChain>,
        frames: Vec<&str>,
    ) -> Vec<Result<Bytes, std::io::Error>> {
        let owned: Vec<String> = frames.into_iter().map(str::to_string).collect();
        let upstream = stream::iter(owned.into_iter().map(|f| {
            Ok::<Bytes, std::io::Error>(Bytes::from(f))
        }));
        let wrapped = wrap_event_stream(chain, "chat", upstream);
        wrapped.collect().await
    }

    #[tokio::test]
    async fn empty_stream_passes_bytes_identically_without_json_parse() {
        let chain = Arc::new(MiddlewareChain::empty());
        let frames = vec![
            "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n",
            ": comment line\n\n",
            "data: not-json-plain-text\n\n",
            "data: [DONE]\n\n",
        ];
        let out = collect(chain, frames.clone()).await;
        let got: Vec<Bytes> = out.into_iter().map(Result::unwrap).collect();
        let want: Vec<Bytes> = frames.into_iter().map(Bytes::from).collect();
        assert_eq!(got, want, "空链必须逐字节透传");
    }

    #[tokio::test]
    async fn real_event_is_visible_and_rewritten() {
        let mw = TestEventMw::new(
            "mw-tag",
            Action::Rewrite {
                field: "tag".into(),
                value: Value::String("masked".into()),
            },
        );
        let chain = Arc::new(MiddlewareChain::from_items(vec![mw]));
        let frames = vec![
            "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n",
            "data: {\"usage\":{\"total_tokens\":42}}\n\n",
        ];
        let out = collect(chain, frames).await;
        let text: String = out
            .into_iter()
            .map(|b| String::from_utf8_lossy(b.as_ref().unwrap()).into_owned())
            .collect();
        assert!(text.contains("\"tag\":\"masked\""), "改写必须回写进事件帧: {text}");
        assert!(text.contains("\"total_tokens\":42"));
    }

    #[tokio::test]
    async fn reject_interrupts_stream_and_sends_error_frame() {
        let mw = TestEventMw::new(
            "mw-block",
            Action::Reject {
                code: "err.privacy.blocked".into(),
                message: "命中敏感词".into(),
            },
        );
        let chain = Arc::new(MiddlewareChain::from_items(vec![mw]));
        let frames = vec![
            "data: {\"choices\":[{\"delta\":{\"content\":\"first\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"second\"}}]}\n\n",
            "data: [DONE]\n\n",
        ];
        let out = collect(chain, frames).await;
        let texts: Vec<String> = out
            .into_iter()
            .map(|b| String::from_utf8_lossy(b.as_ref().unwrap()).into_owned())
            .collect();
        assert_eq!(texts.len(), 1, "Reject 后不得再转发上游事件");
        assert!(texts[0].contains("event: error"));
        assert!(texts[0].contains("err.privacy.blocked"));
        assert!(!texts[0].contains("second"), "后续事件被阻断");
    }

    #[tokio::test]
    async fn frames_split_across_chunks_are_reassembled() {
        let mw = TestEventMw::new(
            "mw-tag",
            Action::Rewrite {
                field: "tag".into(),
                value: Value::String("x".into()),
            },
        );
        let chain = Arc::new(MiddlewareChain::from_items(vec![mw]));
        // 帧被拆到三个 chunk：头部 / data 中段 / 尾部空行。
        let chunk1 = "event: mes";
        let chunk2 = "sage_delta\ndata: {\"content\":\"hi\"}";
        let chunk3 = "\n\n";
        let upstream = stream::iter(vec![
            Ok::<Bytes, std::io::Error>(Bytes::from(chunk1)),
            Ok::<Bytes, std::io::Error>(Bytes::from(chunk2)),
            Ok::<Bytes, std::io::Error>(Bytes::from(chunk3)),
        ]);
        let wrapped = wrap_event_stream(chain, "messages", upstream);
        let out: Vec<Bytes> = wrapped
            .collect::<Vec<Result<Bytes, std::io::Error>>>()
            .await
            .into_iter()
            .map(Result::unwrap)
            .collect();
        assert_eq!(out.len(), 1, "跨 chunk 的完整帧必须拼成一条事件");
        let text = String::from_utf8_lossy(&out[0]).into_owned();
        assert!(text.starts_with("event: message_delta\n"));
        assert!(text.contains("\"tag\":\"x\""));
    }

    #[tokio::test]
    async fn non_json_data_is_passed_through_untouched() {
        let mw = TestEventMw::new("mw-pass", Action::Pass);
        let chain = Arc::new(MiddlewareChain::from_items(vec![mw]));
        let frames = vec!["data: plain-text-not-json\n\n"];
        let out = collect(chain, frames).await;
        let text = String::from_utf8_lossy(out[0].as_ref().unwrap()).into_owned();
        assert_eq!(text, "data: plain-text-not-json\n\n");
    }
}
