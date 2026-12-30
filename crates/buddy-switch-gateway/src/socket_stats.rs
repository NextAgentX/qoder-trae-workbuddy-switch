//! 连接层 socket 写字字节计数（R8）。
//!
//! 背景：R7 曾定论「handler / body 包装层拿不到 socket 写成功回执」。本模块在**不替换整套
//! server** 的前提下，于自建 accept loop 里把 `TcpStream` 包一层 [`CountingIo`]，在
//! `AsyncWrite` 每次**实际写入成功**后把字节累加到 [`ConnectionByteStats`]，并通过
//! [`tokio::task_local`] 把当前连接的统计句柄绑定到连接任务 future —— 这样 handler /
//! `ReadyLogGuard` 不需要新增 extractor 或改签名，就能在响应构造 / 回填时读到当前连接。
//!
//! ## 归因边界
//!
//! - **HTTP/1**：响应按顺序到达，[`ConnectionByteStats`] 维护一个单响应槽；响应构造时
//!   [`register_response`] 注册，响应期间成功写入的 wire bytes（响应头 + body 分块帧）
//!   同时累加进该槽；`finish_response` 取槽快照，scope 记为 [`SCOPE_RESPONSE`]。keep-alive
//!   多条响应各自注册 / 回收自己的槽。
//! - **HTTP/2**：多流共享一条连接，连接级字节无法拆到单响应。`CountingIo` 嗅探客户端首包
//!   的 HTTP/2 preface 后标记 h2，清空响应槽；`finish_response` 只回连接累计写字节，scope 记为
//!   [`SCOPE_CONNECTION`]。
//! - **无连接上下文**（现有 `oneshot` 测试、不经自建监听入口的直接调用）：task_local 为空，
//!   读取得到 `None`，日志新字段留空，既有 `responseBytes`（body yield 口径）行为与字段保持兼容。
//!
//! 注意：本模块计数的是**成功写入内核 socket 缓冲区**的字节（AsyncWrite 返回 Ok(n)），
//! 不等同于对端已收齐；TLS 终止在更外层，本模块只看到明文 TCP 流。

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpListener;

/// 按响应归因（HTTP/1 顺序响应）。
pub(crate) const SCOPE_RESPONSE: &str = "response";
/// 按连接归因（HTTP/2 多流共享连接，无法拆到单响应）。
pub(crate) const SCOPE_CONNECTION: &str = "connection";

const PROTO_HTTP1: u8 = 0;
const PROTO_HTTP2: u8 = 1;

/// HTTP/2 客户端连接前置序（RFC 9113 §3.4）；h2c prior-knowledge 客户端首包即此串。
const HTTP2_PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

/// 根据已累积的首包前缀判定协议。返回 `(is_http2, decided)`：
/// - `decided=false` 表示前缀太短，还需继续累积；
/// - `decided=true` 时 `is_http2` 给出结论。
fn sniff_prefix(prefix: &[u8]) -> (bool, bool) {
    match prefix.len() {
        len if len >= HTTP2_PREFACE.len() => (
            &prefix[..HTTP2_PREFACE.len()] == HTTP2_PREFACE,
            true,
        ),
        len => {
            let common = HTTP2_PREFACE.len().min(len);
            let matches = prefix[..common] == HTTP2_PREFACE[..common];
            (matches, !matches)
        }
    }
}

/// 单条响应的写字字节槽（HTTP/1 顺序响应下连接上只挂一个槽）。
struct ResponseSlot {
    bytes: AtomicU64,
}

/// 一条待落日志条目：守卫在 body Drop 时只能拿到已 yield 的 body 统计，socket 写字节
/// 要等连接层把响应真正写完。这里先把日志模板挂到连接统计上，待连接收尾时回填 socket 字节后落盘。
pub(crate) struct PendingEntry {
    pub(crate) log: Arc<crate::logging::RequestLog>,
    pub(crate) meta: crate::logging::RequestMeta,
}

/// 一条连接的 socket 写字字节累计与归因槽。
pub(crate) struct ConnectionByteStats {
    /// 本连接累计成功写入 socket 的 wire bytes（含响应头 / 分块帧 / trailers）。
    written: AtomicU64,
    /// 协议标记：[`PROTO_HTTP1`] / [`PROTO_HTTP2`]。
    protocol: AtomicU8,
    /// 响应槽队列（HTTP/1 顺序响应：每响应一个槽，按注册顺序出队）；HTTP/2 下恒为空。
    slot: std::sync::Mutex<std::collections::VecDeque<Arc<ResponseSlot>>>,
    /// 延迟到连接收尾再落盘的日志条目（见 [`PendingEntry`]）。
    pending: std::sync::Mutex<Vec<PendingEntry>>,
}

impl Default for ConnectionByteStats {
    fn default() -> Self {
        Self::new()
    }
}

impl ConnectionByteStats {
    pub(crate) fn new() -> Self {
        Self {
            written: AtomicU64::new(0),
            protocol: AtomicU8::new(PROTO_HTTP1),
            slot: std::sync::Mutex::new(std::collections::VecDeque::new()),
            pending: std::sync::Mutex::new(Vec::new()),
        }
    }

    /// 累计一次成功写入；HTTP/1 且挂着响应槽时同时累加到当前（队尾）响应槽。
    fn add_write(&self, n: u64) {
        self.written.fetch_add(n, Ordering::Relaxed);
        if let Ok(guard) = self.slot.lock() {
            if let Some(slot) = guard.back() {
                slot.bytes.fetch_add(n, Ordering::Relaxed);
            }
        }
    }

    /// 注册一个新响应槽（响应构造时调用，HTTP/1），入队尾。
    pub(crate) fn register_response(self: &Arc<Self>) {
        let slot = Arc::new(ResponseSlot {
            bytes: AtomicU64::new(0),
        });
        if let Ok(mut guard) = self.slot.lock() {
            guard.push_back(slot);
        }
    }

    /// 标记为 HTTP/2：清空响应槽，此后只按连接累计。
    fn mark_http2(&self) {
        self.protocol.store(PROTO_HTTP2, Ordering::Relaxed);
        if let Ok(mut guard) = self.slot.lock() {
            guard.clear();
        }
    }

    /// 回填当前响应的 socket 字节快照（出队头槽）。
    ///
    /// 返回 `(socket_write_bytes, scope)`：
    /// - HTTP/1 取队头响应槽快照；无槽（该响应未挂守卫）时 `None`；
    /// - HTTP/2 取连接累计写字节，scope 为 [`SCOPE_CONNECTION`]。
    pub(crate) fn finish_response(self: &Arc<Self>) -> (Option<u64>, Option<&'static str>) {
        let taken = self.slot.lock().ok().and_then(|mut guard| guard.pop_front());
        if self.protocol.load(Ordering::Relaxed) == PROTO_HTTP2 {
            (
                Some(self.written.load(Ordering::Relaxed)),
                Some(SCOPE_CONNECTION),
            )
        } else {
            match taken {
                Some(slot) => (
                    Some(slot.bytes.load(Ordering::Relaxed)),
                    Some(SCOPE_RESPONSE),
                ),
                None => (None, None),
            }
        }
    }

    /// 连接累计成功写字节（供测试 / 观测）。
    #[allow(dead_code)]
    pub(crate) fn connection_written(&self) -> u64 {
        self.written.load(Ordering::Relaxed)
    }

    /// 当前协议是否为 HTTP/2（供测试 / 观测）。
    #[allow(dead_code)]
    fn is_http2(&self) -> bool {
        self.protocol.load(Ordering::Relaxed) == PROTO_HTTP2
    }

    /// 挂入一条待落日志条目（body Drop 时尚未拿到最终 socket 字节）。
    pub(crate) fn push_pending(&self, entry: PendingEntry) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.push(entry);
        }
    }

    /// 连接收尾时取出全部待落条目。
    pub(crate) fn drain_pending(&self) -> Vec<PendingEntry> {
        self.pending.lock().map(|mut p| p.drain(..).collect()).unwrap_or_default()
    }
}

tokio::task_local! {
    /// 当前连接任务内可读到的连接统计句柄；accept loop 在每个连接 future 上 scope 绑定。
    static CURRENT_CONN: Arc<ConnectionByteStats>;
    /// 当前连接对端地址（来自 accept 的真实 RemoteAddr，不读任何转发头）。
    /// 来源 IP 白名单（移植 magpie allow.go）据此判定，避免信任可伪造的 X-Forwarded-For。
    static CURRENT_PEER: std::net::SocketAddr;
}

/// 取当前连接任务内的 [`ConnectionByteStats`]；无连接上下文（oneshot 测试 / 直接调用）返回 `None`。
pub(crate) fn current_connection() -> Option<Arc<ConnectionByteStats>> {
    CURRENT_CONN.try_with(|v| v.clone()).ok()
}

/// 当前连接的对端地址；oneshot 测试 / 进程内直连没有连接上下文时返回 `None`。
pub(crate) fn current_peer_addr() -> Option<std::net::SocketAddr> {
    CURRENT_PEER.try_with(|addr| *addr).ok()
}

/// 包装 `TcpStream` 的计数 IO：写成功后累计字节，读首包嗅探 HTTP/2 preface。
pub(crate) struct CountingIo<S> {
    inner: S,
    stats: Arc<ConnectionByteStats>,
    /// 是否已完成协议判定（preface 累积到可判定为止）。
    preface_checked: AtomicBool,
    /// 首包累积前缀（TCP 分片时 preface 可能分多次 read 到达）。
    prefix: std::sync::Mutex<Vec<u8>>,
}

impl<S> CountingIo<S> {
    pub(crate) fn new(inner: S, stats: Arc<ConnectionByteStats>) -> Self {
        Self {
            inner,
            stats,
            preface_checked: AtomicBool::new(false),
            prefix: std::sync::Mutex::new(Vec::new()),
        }
    }
}

impl<S> AsyncRead for CountingIo<S>
where
    S: AsyncRead + Unpin,
{
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let res = Pin::new(&mut this.inner).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = res {
            let n = buf.filled().len();
            if n > 0 && !this.preface_checked.load(Ordering::Relaxed) {
                if let Ok(mut p) = this.prefix.lock() {
                    p.extend_from_slice(buf.filled());
                }
                let prefix = this.prefix.lock().map(|p| p.clone()).unwrap_or_default();
                let (is_h2, decided) = sniff_prefix(&prefix);
                if decided {
                    this.preface_checked.store(true, Ordering::Relaxed);
                    if is_h2 {
                        this.stats.mark_http2();
                    }
                }
            }
        }
        res
    }
}

impl<S> AsyncWrite for CountingIo<S>
where
    S: AsyncWrite + Unpin,
{
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let res = Pin::new(&mut this.inner).poll_write(cx, buf);
        if let Poll::Ready(Ok(n)) = &res {
            this.stats.add_write(*n as u64);
        }
        res
    }

    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let res = Pin::new(&mut this.inner).poll_write_vectored(cx, bufs);
        if let Poll::Ready(Ok(n)) = &res {
            this.stats.add_write(*n as u64);
        }
        res
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }
}

/// 自建 accept loop：与 axum 0.7.9 内部同款 hyper 自动连接构建器（`TokioExecutor` +
/// `TowerToHyperService` + `with_upgrades`），区别仅在于 IO 换成 [`CountingIo`] 并把
/// 连接统计挂进 task_local。
///
/// 关停语义与既有 `axum::serve(...).with_graceful_shutdown(...)` 对齐：收到 `shutdown` 后
/// 停止 accept；已在服务的连接任务继续直到自身结束（不强制掐断）。
pub(crate) async fn serve_router<F>(listener: TcpListener, app: axum::Router, shutdown: F)
where
    F: Future<Output = ()> + Send + 'static,
{
    tokio::pin!(shutdown);
    loop {
        tokio::select! {
            biased;
            _ = &mut shutdown => break,
            accepted = listener.accept() => match accepted {
                Ok((stream, peer_addr)) => {
                    let service = app.clone();
                    tokio::spawn(async move {
                        let stats = Arc::new(ConnectionByteStats::new());
                        let counting = CountingIo::new(stream, stats.clone());
                        let io = hyper_util::rt::TokioIo::new(counting);
                        let hyper_service = hyper_util::service::TowerToHyperService::new(service);
                        let builder = hyper_util::server::conn::auto::Builder::new(
                            hyper_util::rt::TokioExecutor::new(),
                        );
                        let conn = builder.serve_connection_with_upgrades(io, hyper_service);
                        let _ = CURRENT_PEER
                            .scope(peer_addr, async {
                                let _ = CURRENT_CONN.scope(stats.clone(), conn).await;
                            })
                            .await;
                        // 连接收尾：响应此刻已全部成功写入 socket，回填各待落条目的
                        // socket 字节后再落盘（不在 body Drop 的时刻抢跑快照）。
                        for pending in stats.drain_pending() {
                            let (bytes, scope) = stats.finish_response();
                            pending.log.record(
                                crate::logging::RequestMeta {
                                    socket_write_bytes: bytes,
                                    socket_write_scope: scope,
                                    ..pending.meta
                                }
                                .to_value(),
                            );
                        }
                    });
                }
                Err(_) => continue,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http1_slot_accumulates_writes_and_finishes_response_scope() {
        let stats = Arc::new(ConnectionByteStats::new());
        stats.register_response();
        stats.add_write(10);
        stats.add_write(7);
        let (bytes, scope) = stats.finish_response();
        assert_eq!(bytes, Some(17));
        assert_eq!(scope, Some(SCOPE_RESPONSE));
    }

    #[test]
    fn http1_keepalive_second_response_registers_fresh_slot() {
        let stats = Arc::new(ConnectionByteStats::new());
        stats.register_response();
        stats.add_write(10);
        let (b1, s1) = stats.finish_response();
        assert_eq!((b1, s1), (Some(10), Some(SCOPE_RESPONSE)));

        // 第二条响应重新注册槽，只累计自己的字节。
        stats.register_response();
        stats.add_write(5);
        let (b2, s2) = stats.finish_response();
        assert_eq!((b2, s2), (Some(5), Some(SCOPE_RESPONSE)));
        // 连接累计 = 两次之和。
        assert_eq!(stats.connection_written(), 15);
    }

    #[test]
    fn no_slot_http1_yields_none() {
        let stats = Arc::new(ConnectionByteStats::new());
        let (bytes, scope) = stats.finish_response();
        assert_eq!(bytes, None);
        assert_eq!(scope, None);
    }

    #[test]
    fn sniff_prefix_detects_http2_preface_and_http1() {
        // 完整 h2 preface：判定为 h2。
        assert_eq!(sniff_prefix(HTTP2_PREFACE), (true, true));
        // 分片前缀：前几字节仍属 h2 前缀，尚未判定。
        assert_eq!(sniff_prefix(&HTTP2_PREFACE[..5]), (true, false));
        // HTTP/1 首行：立即判定为 h1。
        assert_eq!(
            sniff_prefix(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n"),
            (false, true)
        );
    }

    #[test]
    fn mark_http2_clears_slot_and_uses_connection_scope() {
        let stats = Arc::new(ConnectionByteStats::new());
        stats.register_response();
        stats.mark_http2();
        assert!(stats.is_http2());
        stats.add_write(9);
        let (bytes, scope) = stats.finish_response();
        assert_eq!(bytes, Some(9));
        assert_eq!(scope, Some(SCOPE_CONNECTION));
    }
}

#[cfg(test)]
mod e2e {
    use super::*;
    use crate::logging::{RequestLog, RequestMeta};
    use crate::routes::relay;
    use axum::body::Body;
    use axum::response::Response;
    use buddy_switch_core::modules::region::Region;
    use serde_json::Value;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn e2e_template(model: &str) -> RequestMeta {
        RequestMeta {
            endpoint: "/v1/chat/completions",
            method: "POST",
            region: Region::Cn,
            account: String::new(),
            account_uid: String::new(),
            key_id: None,
            key_scope: None,
            namespace: None,
            source_kind: None,
            model: model.to_string(),
            status: 200,
            latency_ms: 0,
            total_ms: 0,
            prompt_tokens: 0,
            completion_tokens: 0,
            cached_tokens: None,
            credit: 0.0,
            stream: false,
            error: None,
            attempts: Vec::new(),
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

    fn isolated_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bs-socket-e2e-{}-{}-{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("创建隔离临时目录");
        dir
    }

    /// 有界等待至少 N 条日志条目（不靠固定 sleep，避免与 hyper flush 时序耦合）。
    async fn wait_entries(log: &Arc<RequestLog>, n: usize) -> Vec<Value> {
        for _ in 0..100 {
            let entries = log.list();
            if entries.len() >= n {
                return entries;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        log.list()
    }

    /// 读取一条完整 HTTP/1 响应（Content-Length 或 chunked 编码），保留原始 wire 字节用于计数。
    async fn read_response(stream: &mut tokio::net::TcpStream) -> std::io::Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut buf = [0u8; 1];
        // 头部：逐字节读到 \r\n\r\n。
        loop {
            let n = stream.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            out.push(buf[0]);
            if out.len() >= 4 && &out[out.len() - 4..] == b"\r\n\r\n" {
                break;
            }
        }
        let head_text = String::from_utf8_lossy(&out[..]);
        let lower = head_text.to_ascii_lowercase();
        let chunked = lower.contains("transfer-encoding: chunked");
        let content_length = head_text
            .lines()
            .find_map(|line| {
                let line = line.to_ascii_lowercase();
                line.strip_prefix("content-length:")
                    .and_then(|v| v.trim().parse::<usize>().ok())
            });

        if chunked {
            loop {
                // 读取一个 chunk 的大小行（十六进制）。
                let mut line = Vec::new();
                loop {
                    let n = stream.read(&mut buf).await?;
                    if n == 0 {
                        break;
                    }
                    out.push(buf[0]);
                    line.push(buf[0]);
                    if line.ends_with(b"\r\n") {
                        break;
                    }
                }
                let size_text = String::from_utf8_lossy(&line)
                    .trim_matches(|c| c == '\r' || c == '\n' || c == ' ')
                    .to_string();
                let size = usize::from_str_radix(&size_text, 16).unwrap_or(0);
                if size == 0 {
                    // 收尾：读取一条 trailer 空行（可选 trailer 头之后的空 CRLF）。
                    let mut trailer = Vec::new();
                    loop {
                        let n = stream.read(&mut buf).await?;
                        if n == 0 {
                            break;
                        }
                        out.push(buf[0]);
                        trailer.push(buf[0]);
                        if trailer.ends_with(b"\r\n") {
                            break;
                        }
                    }
                    break;
                }
                let mut data = vec![0u8; size];
                stream.read_exact(&mut data).await?;
                out.extend_from_slice(&data);
                let mut crlf = [0u8; 2];
                stream.read_exact(&mut crlf).await?;
                out.extend_from_slice(&crlf);
            }
        } else if let Some(clen) = content_length {
            let mut body = vec![0u8; clen];
            if clen > 0 {
                stream.read_exact(&mut body).await?;
            }
            out.extend_from_slice(&body);
        }
        Ok(out)
    }

    /// 真实 socket HTTP/1：核对连接层 socket 写字字节按响应归因，且严格等于客户端收到的 wire 字节。
    #[tokio::test]
    async fn http1_real_socket_records_response_scoped_bytes() {
        let dir = isolated_dir("single");
        let log = Arc::new(RequestLog::new(dir.join("gateway_logs.json"), 50, false));
        let body: Vec<u8> = vec![b'x'; 128];

        let app = axum::Router::new().route(
            "/ready",
            axum::routing::get({
                let log = log.clone();
                let tmpl = e2e_template("demo");
                let body = body.clone();
                move || {
                    let log = log.clone();
                    let tmpl = tmpl.clone();
                    let body = body.clone();
                    async move {
                        let resp = Response::new(Body::from(body));
                        relay::attach_ready_log(resp, log, tmpl)
                    }
                }
            }),
        );

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("绑定回环端口");
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            let _ = serve_router(listener, app, async move { let _ = rx.await; }).await;
        });

        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .expect("连接本地服务");
        stream
            .write_all(b"GET /ready HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .expect("发送 HTTP/1 请求");

        let received = read_response(&mut stream).await.expect("读取完整响应");
        let mut tail = Vec::new();
        let _ = stream.read_to_end(&mut tail).await;

        let entries = wait_entries(&log, 1).await;
        assert_eq!(entries.len(), 1, "单请求应恰好落一条日志: {entries:?}");
        let entry = &entries[0];

        let socket = entry["socketWriteBytes"]
            .as_u64()
            .expect("有连接上下文时必须落 socketWriteBytes");
        assert_eq!(
            entry["socketWriteScope"], "response",
            "HTTP/1 必须按 response 归因"
        );
        assert!(
            socket >= body.len() as u64,
            "socket 写字节至少覆盖响应 body（{}），实际 {socket}",
            body.len()
        );
        assert_eq!(
            socket,
            received.len() as u64,
            "socket 写字节应严格等于客户端收到的 wire 字节（{}）",
            received.len()
        );

        let _ = tx.send(());
        let _ = server.await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// HTTP/1 keep-alive 两条请求：两条日志各自按 response 归因，字节分别对应各自 wire 响应。
    #[tokio::test]
    async fn http1_keepalive_two_responses_are_attributed_separately() {
        let dir = isolated_dir("keepalive");
        let log = Arc::new(RequestLog::new(dir.join("gateway_logs.json"), 50, false));
        let body_a: Vec<u8> = vec![b'a'; 32];
        let body_b: Vec<u8> = vec![b'b'; 64];

        let app = axum::Router::new()
            .route(
                "/a",
                axum::routing::get({
                    let log = log.clone();
                    let tmpl = e2e_template("demo");
                    let body = body_a.clone();
                    move || {
                        let log = log.clone();
                        let tmpl = tmpl.clone();
                        let body = body.clone();
                        async move {
                            let resp = Response::new(Body::from(body));
                            relay::attach_ready_log(resp, log, tmpl)
                        }
                    }
                }),
            )
            .route(
                "/b",
                axum::routing::get({
                    let log = log.clone();
                    let tmpl = e2e_template("demo");
                    let body = body_b.clone();
                    move || {
                        let log = log.clone();
                        let tmpl = tmpl.clone();
                        let body = body.clone();
                        async move {
                            let resp = Response::new(Body::from(body));
                            relay::attach_ready_log(resp, log, tmpl)
                        }
                    }
                }),
            );

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("绑定回环端口");
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            let _ = serve_router(listener, app, async move { let _ = rx.await; }).await;
        });

        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .expect("连接本地服务");

        stream
            .write_all(b"GET /a HTTP/1.1\r\nHost: localhost\r\nConnection: keep-alive\r\n\r\n")
            .await
            .expect("发送请求 A");
        let resp_a = read_response(&mut stream).await.expect("读取响应 A");

        stream
            .write_all(b"GET /b HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .expect("发送请求 B");
        let resp_b = read_response(&mut stream).await.expect("读取响应 B");
        let mut tail = Vec::new();
        let _ = stream.read_to_end(&mut tail).await;

        let entries = wait_entries(&log, 2).await;
        assert_eq!(entries.len(), 2, "keep-alive 两请求应落两条日志: {entries:?}");

        let sockets: Vec<u64> = entries
            .iter()
            .map(|e| {
                assert_eq!(e["socketWriteScope"], "response", "HTTP/1 scope 必须为 response");
                e["socketWriteBytes"].as_u64().expect("落 socketWriteBytes")
            })
            .collect();
        assert!(sockets[0] > 0 && sockets[1] > 0, "两条响应字节都应 >0: {sockets:?}");
        assert_eq!(
            sockets[0],
            resp_a.len() as u64,
            "第一条响应 socket 字节应等于响应 A wire 字节（{}）",
            resp_a.len()
        );
        assert_eq!(
            sockets[1],
            resp_b.len() as u64,
            "第二条响应 socket 字节应等于响应 B wire 字节（{}）",
            resp_b.len()
        );

        let _ = tx.send(());
        let _ = server.await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
