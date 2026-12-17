//! 中间件链执行器（WP-A）。
//!
//! 执行纪律（spec §3.1）：
//! - 按 `order` 升序；同序按 `id` 字典序（确定性，不依赖注册顺序）。
//! - 单条超时默认 50 ms（1–2000 ms）；整链 150 ms 上限。
//! - 超时 / panic 按中间件 `onError` 处理：`keep` fail-open（保原文 + 错误审计），
//!   `reject` fail-closed（中断并返回拒绝错误）。
//! - 审计记录只含字段路径 / 耗时 / id / 状态，不记正文与值。

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{
    Hook, Middleware, MiddlewareAuditRecord, MiddlewareAuditStatus, OnError,
    RequestCtx, EventCtx, ResponseCtx, CHAIN_TIMEOUT_MS,
};

/// 钩子返回值：最终放行 / 拒绝（带机器码 + 可读文案）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum MiddlewareOutcome {
    /// 放行（默认）。
    #[default]
    Continue,
    Reject { code: String, message: String },
}

/// 一次钩子调用的返回：结果 + 触达 / 改写的字段路径（不记值）。
#[derive(Debug, Clone, Default)]
pub struct MiddlewareInvoke {
    pub outcome: MiddlewareOutcome,
    pub fields: Vec<String>,
}

/// 链执行结果：最终放行 / 拒绝 + 本次调用审计记录（按执行顺序）。
#[derive(Debug, Clone, Default)]
pub struct ChainResult {
    pub outcome: MiddlewareOutcome,
    pub audit: Vec<MiddlewareAuditRecord>,
}

/// 隔离任务内的失败归类（panic；超时由外层 `timeout` 分支处理）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InvokeFailure {
    Panic,
}

/// body 触达检测：仅请求上下文参与 body 改写判定；事件 / 响应上下文不写请求体。
trait BodyWatch {
    /// 标记 body 已被改写。
    fn mark_touched(&mut self);
    /// 与调用前快照相比，body 是否发生变化。
    fn body_changed(&self, before: &Self) -> bool;
}

impl BodyWatch for RequestCtx {
    fn mark_touched(&mut self) {
        self.body_touched = true;
    }
    fn body_changed(&self, before: &Self) -> bool {
        self.body != before.body
    }
}

impl BodyWatch for EventCtx {
    fn mark_touched(&mut self) {}
    fn body_changed(&self, _before: &Self) -> bool {
        false
    }
}

impl BodyWatch for ResponseCtx {
    fn mark_touched(&mut self) {}
    fn body_changed(&self, _before: &Self) -> bool {
        false
    }
}

/// 中间件链：按 `order` 升序（同序按 `id` 字典序）确定性执行。
pub struct MiddlewareChain {
    items: Vec<Arc<dyn Middleware>>,
    chain_timeout_ms: u64,
}

impl Default for MiddlewareChain {
    fn default() -> Self {
        Self::empty()
    }
}

impl MiddlewareChain {
    /// 空链（S0 默认）：任何挂点调用都 no-op，行为与字节 0 变化。
    pub fn empty() -> Self {
        Self {
            items: Vec::new(),
            chain_timeout_ms: CHAIN_TIMEOUT_MS,
        }
    }

    /// 用一组中间件构造链（内部按确定性顺序排序）。
    pub fn from_items(items: Vec<Arc<dyn Middleware>>) -> Self {
        let mut chain = Self::empty();
        chain.items = items;
        chain.sort_items();
        chain
    }

    /// 链内中间件条数。
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// 链是否为空（空链即 no-op）。
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn sort_items(&mut self) {
        self.items.sort_by(|a, b| {
            let ma = a.meta();
            let mb = b.meta();
            ma.order.cmp(&mb.order).then_with(|| ma.id.cmp(&mb.id))
        });
    }

    /// 请求钩子链执行。
    pub async fn run_request(&self, ctx: &mut RequestCtx) -> ChainResult {
        self.run_hook(Hook::OnRequest, ctx, |mw, ctx| mw.on_request(ctx))
            .await
    }

    /// 流式事件钩子链执行。
    pub async fn run_event(&self, ctx: &mut EventCtx) -> ChainResult {
        self.run_hook(Hook::OnEvent, ctx, |mw, ctx| mw.on_event(ctx))
            .await
    }

    /// 响应收尾钩子链执行。
    pub async fn run_response(&self, ctx: &mut ResponseCtx) -> ChainResult {
        self.run_hook(Hook::OnResponse, ctx, |mw, ctx| mw.on_response(ctx))
            .await
    }

    async fn run_hook<Ctx, F>(
        &self,
        hook: Hook,
        ctx: &mut Ctx,
        call: F,
    ) -> ChainResult
    where
        Ctx: Clone + Send + 'static + BodyWatch,
        F: FnOnce(&dyn Middleware, &mut Ctx) -> MiddlewareInvoke + Send + 'static + Clone,
    {
        let mut result = ChainResult::default();
        let chain_start = Instant::now();

        for item in &self.items {
            let meta = item.meta();
            if !meta.declares(hook) {
                continue;
            }

            // 整链 150ms 上限：剩余项不再调用，记 chain_timeout 错误审计。
            if chain_start.elapsed().as_millis() as u64 > self.chain_timeout_ms {
                result.audit.push(MiddlewareAuditRecord {
                    id: meta.id.clone(),
                    hook,
                    ms: 0,
                    fields: Vec::new(),
                    status: MiddlewareAuditStatus::Error {
                        kind: "chain_timeout".into(),
                    },
                });
                if meta.on_error == OnError::Reject {
                    result.outcome = MiddlewareOutcome::Reject {
                        code: "err.plugin.timeout".into(),
                        message: "中间件链超过整链时限".into(),
                    };
                    break;
                }
                continue;
            }

            let start = Instant::now();
            let before = ctx.clone();
            let guarded = tokio::time::timeout(
                Duration::from_millis(meta.timeout_ms),
                Self::invoke_isolated(item.clone(), hook, ctx.clone(), call.clone()),
            )
            .await;
            let ms = start.elapsed().as_millis() as u64;

            match guarded {
                Ok(Ok((invoke, mut owned))) => {
                    // body 被改写才置位 `body_touched`；未触达保持原文，挂点据此逐字节透传。
                    if owned.body_changed(&before) {
                        owned.mark_touched();
                    }
                    *ctx = owned;
                    let status = match &invoke.outcome {
                        MiddlewareOutcome::Continue => MiddlewareAuditStatus::Continue,
                        MiddlewareOutcome::Reject { code, .. } => {
                            MiddlewareAuditStatus::Rejected { code: code.clone() }
                        }
                    };
                    result.audit.push(MiddlewareAuditRecord {
                        id: meta.id.clone(),
                        hook,
                        ms,
                        fields: invoke.fields,
                        status,
                    });
                    match invoke.outcome {
                        MiddlewareOutcome::Continue => {}
                        reject => {
                            result.outcome = reject;
                            break;
                        }
                    }
                }
                Ok(Err(InvokeFailure::Panic)) => {
                    // panic 被隔离在子任务内，不击穿整链；按 onError 处理。
                    result.audit.push(MiddlewareAuditRecord {
                        id: meta.id.clone(),
                        hook,
                        ms,
                        fields: Vec::new(),
                        status: MiddlewareAuditStatus::Error { kind: "panic".into() },
                    });
                    if meta.on_error == OnError::Reject {
                        result.outcome = MiddlewareOutcome::Reject {
                            code: "err.plugin.crashed".into(),
                            message: "中间件执行崩溃".into(),
                        };
                        break;
                    }
                    // keep：fail-open，原文 / 原事件照发，继续后续中间件。
                }
                Err(_elapsed) => {
                    // 单条超时：按 onError 处理。
                    result.audit.push(MiddlewareAuditRecord {
                        id: meta.id.clone(),
                        hook,
                        ms,
                        fields: Vec::new(),
                        status: MiddlewareAuditStatus::Error { kind: "timeout".into() },
                    });
                    if meta.on_error == OnError::Reject {
                        result.outcome = MiddlewareOutcome::Reject {
                            code: "err.plugin.timeout".into(),
                            message: "中间件执行超时".into(),
                        };
                        break;
                    }
                }
            }
        }
        result
    }

    /// 在隔离的 blocking 任务内调用钩子：panic 不击穿整链，超时可被丢弃。
    async fn invoke_isolated<Ctx, F>(
        item: Arc<dyn Middleware>,
        _hook: Hook,
        ctx: Ctx,
        call: F,
    ) -> Result<(MiddlewareInvoke, Ctx), InvokeFailure>
    where
        Ctx: Send + 'static,
        F: FnOnce(&dyn Middleware, &mut Ctx) -> MiddlewareInvoke + Send + 'static,
    {
        let handle = tokio::task::spawn_blocking(move || {
            let mut ctx = ctx;
            let invoke = call(&*item, &mut ctx);
            (invoke, ctx)
        });
        match handle.await {
            Ok(pair) => Ok(pair),
            Err(join_err) if join_err.is_panic() => Err(InvokeFailure::Panic),
            Err(_) => Err(InvokeFailure::Panic),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::middleware::{Hook, MiddlewareMeta, OnError};

    /// 测试动作：放行 / 拒绝 / 睡眠超时 / panic / 改写 body。
    enum TestAction {
        Pass,
        Reject { code: String, message: String },
        Sleep { millis: u64 },
        Panic,
        MutateBody { marker: String },
    }

    struct TestMw {
        meta: MiddlewareMeta,
        action: TestAction,
    }

    impl TestMw {
        fn new(id: &str, order: i32, on_error: OnError, action: TestAction) -> Arc<dyn Middleware> {
            Arc::new(Self {
                meta: MiddlewareMeta {
                    id: id.to_string(),
                    order,
                    hooks: vec![Hook::OnRequest],
                    on_error,
                    timeout_ms: MiddlewareMeta::normalize_timeout_ms(20),
                },
                action,
            })
        }
    }

    impl Middleware for TestMw {
        fn meta(&self) -> &MiddlewareMeta {
            &self.meta
        }

        fn on_request(&self, ctx: &mut RequestCtx) -> MiddlewareInvoke {
            match &self.action {
                TestAction::Pass => MiddlewareInvoke::default(),
                TestAction::Reject { code, message } => MiddlewareInvoke {
                    outcome: MiddlewareOutcome::Reject {
                        code: code.clone(),
                        message: message.clone(),
                    },
                    fields: vec!["model".to_string()],
                },
                TestAction::Sleep { millis } => {
                    std::thread::sleep(Duration::from_millis(*millis));
                    MiddlewareInvoke::default()
                }
                TestAction::Panic => panic!("boom"),
                TestAction::MutateBody { marker } => {
                    ctx.body = serde_json::json!({ "marker": marker });
                    MiddlewareInvoke {
                        outcome: MiddlewareOutcome::Continue,
                        fields: vec!["body.marker".to_string()],
                    }
                }
            }
        }
    }

    fn request_ctx(body: serde_json::Value) -> RequestCtx {
        RequestCtx {
            protocol: "chat".into(),
            client: Some("claude-code".into()),
            namespace: Some("wb-cn".into()),
            model: "glm-5.2".into(),
            body,
            trace_id: Some("trace-1".into()),
            body_touched: false,
        }
    }

    #[tokio::test]
    async fn empty_chain_is_noop() {
        let chain = MiddlewareChain::empty();
        assert!(chain.is_empty());
        let mut ctx = request_ctx(serde_json::json!({"messages": []}));
        let original = ctx.clone();
        let result = chain.run_request(&mut ctx).await;
        assert_eq!(result.outcome, MiddlewareOutcome::Continue);
        assert!(result.audit.is_empty(), "空链不得产生审计记录");
        assert_eq!(ctx, original, "空链不得改动上下文");
    }

    #[tokio::test]
    async fn order_is_deterministic_then_id() {
        // 注册顺序逆序；链内排序必须按 order → id。
        let b = TestMw::new("mw-b", 20, OnError::Keep, TestAction::Pass);
        let a = TestMw::new("mw-a", 10, OnError::Keep, TestAction::Pass);
        let c = TestMw::new("mw-c", 10, OnError::Keep, TestAction::Pass);
        let chain = MiddlewareChain::from_items(vec![b, a, c]);

        let mut ctx = request_ctx(serde_json::Value::Null);
        let result = chain.run_request(&mut ctx).await;
        let ids: Vec<&str> = result.audit.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec!["mw-a", "mw-c", "mw-b"], "同序按 id 字典序");
    }

    #[tokio::test]
    async fn timeout_with_keep_keeps_original() {
        let mw = TestMw::new("mw-slow", 10, OnError::Keep, TestAction::Sleep { millis: 100 });
        let chain = MiddlewareChain::from_items(vec![mw]);
        let mut ctx = request_ctx(serde_json::json!({"messages": ["secret-payload"]}));
        let original = ctx.clone();

        let result = chain.run_request(&mut ctx).await;
        assert_eq!(result.outcome, MiddlewareOutcome::Continue, "keep 失败 fail-open");
        assert_eq!(ctx, original, "超时后原文必须保持不变");
        let record = &result.audit[0];
        assert_eq!(record.status, MiddlewareAuditStatus::Error { kind: "timeout".into() });
        assert!(record.fields.is_empty());
    }

    #[tokio::test]
    async fn timeout_with_reject_breaks_chain() {
        let slow = TestMw::new("mw-slow", 10, OnError::Reject, TestAction::Sleep { millis: 100 });
        let after = TestMw::new("mw-after", 20, OnError::Keep, TestAction::Pass);
        let chain = MiddlewareChain::from_items(vec![slow, after]);
        let mut ctx = request_ctx(serde_json::Value::Null);

        let result = chain.run_request(&mut ctx).await;
        match result.outcome {
            MiddlewareOutcome::Reject { code, .. } => assert_eq!(code, "err.plugin.timeout"),
            other => panic!("应 fail-closed 拒绝，得到 {other:?}"),
        }
        assert_eq!(result.audit.len(), 1, "reject 后后续中间件不得调用");
    }

    #[tokio::test]
    async fn reject_passes_through_and_stops_chain() {
        let reject = TestMw::new(
            "mw-reject",
            10,
            OnError::Keep,
            TestAction::Reject {
                code: "err.privacy.blocked".into(),
                message: "命中敏感词".into(),
            },
        );
        let after = TestMw::new("mw-after", 20, OnError::Keep, TestAction::Pass);
        let chain = MiddlewareChain::from_items(vec![reject, after]);
        let mut ctx = request_ctx(serde_json::Value::Null);

        let result = chain.run_request(&mut ctx).await;
        match result.outcome {
            MiddlewareOutcome::Reject { code, message } => {
                assert_eq!(code, "err.privacy.blocked");
                assert_eq!(message, "命中敏感词");
            }
            other => panic!("Reject 必须透传，得到 {other:?}"),
        }
        assert_eq!(result.audit.len(), 1, "Reject 后链必须停止");
        assert_eq!(
            result.audit[0].status,
            MiddlewareAuditStatus::Rejected { code: "err.privacy.blocked".into() }
        );
        assert_eq!(result.audit[0].fields, vec!["model"]);
    }

    #[tokio::test]
    async fn panic_is_isolated_keep_continues() {
        let panic = TestMw::new("mw-panic", 10, OnError::Keep, TestAction::Panic);
        let after = TestMw::new("mw-after", 20, OnError::Keep, TestAction::Pass);
        let chain = MiddlewareChain::from_items(vec![panic, after]);
        let mut ctx = request_ctx(serde_json::json!({"messages": ["x"]}));
        let original = ctx.clone();

        let result = chain.run_request(&mut ctx).await;
        assert_eq!(result.outcome, MiddlewareOutcome::Continue, "keep panic 不击穿");
        assert_eq!(ctx, original, "panic 后上下文保持原文");
        assert_eq!(result.audit.len(), 2, "panic 后后续中间件仍执行");
        assert_eq!(
            result.audit[0].status,
            MiddlewareAuditStatus::Error { kind: "panic".into() }
        );
        assert_eq!(result.audit[1].status, MiddlewareAuditStatus::Continue);
    }

    #[tokio::test]
    async fn panic_with_reject_breaks_chain() {
        let panic = TestMw::new("mw-panic", 10, OnError::Reject, TestAction::Panic);
        let after = TestMw::new("mw-after", 20, OnError::Keep, TestAction::Pass);
        let chain = MiddlewareChain::from_items(vec![panic, after]);
        let mut ctx = request_ctx(serde_json::Value::Null);

        let result = chain.run_request(&mut ctx).await;
        match result.outcome {
            MiddlewareOutcome::Reject { code, .. } => assert_eq!(code, "err.plugin.crashed"),
            other => panic!("应 fail-closed 拒绝，得到 {other:?}"),
        }
        assert_eq!(result.audit.len(), 1);
    }

    #[tokio::test]
    async fn audit_records_contain_no_body_values() {
        const SECRET: &str = "sk-live-abcdef1234567890-token";
        let mw = TestMw::new(
            "mw-mutate",
            10,
            OnError::Keep,
            TestAction::MutateBody {
                marker: SECRET.to_string(),
            },
        );
        let chain = MiddlewareChain::from_items(vec![mw]);
        let mut ctx = request_ctx(serde_json::json!({"messages": [SECRET]}));

        let result = chain.run_request(&mut ctx).await;
        // 审计序列化文本里敏感串必须 0 命中（只记字段路径，不记值）。
        let audit_text = serde_json::to_string(&result.audit).expect("audit serialize");
        assert!(!audit_text.contains(SECRET), "审计不得记录正文 / 敏感值");
        assert_eq!(result.audit[0].fields, vec!["body.marker"]);
        // 改写发生在上下文内；审计记录本身不含取值。
        assert_eq!(ctx.body, serde_json::json!({"marker": SECRET}));
    }

    #[tokio::test]
    async fn untouched_body_resolves_to_raw_bytes() {
        // 多余空白、乱序键、数字写法与规范化 JSON 不同；未触达必须逐字节透传。
        let raw = r#"{  "messages": [], "model" : "glm-5.2" , "temperature":0.7 }"#;
        let value = serde_json::from_str(raw).expect("夹具 JSON 合法");
        let mut ctx = request_ctx(value);
        let chain = MiddlewareChain::empty();
        chain.run_request(&mut ctx).await;

        assert!(!ctx.body_touched, "空链不得标记触达");
        assert_eq!(
            ctx.resolve_body(raw),
            raw,
            "未触达 body 必须逐字节返回原始 raw，不得解析后重序列化"
        );
    }

    #[tokio::test]
    async fn non_json_raw_passes_through_untouched() {
        let raw = "not-json-payload";
        let mut ctx = request_ctx(serde_json::Value::Null);
        let chain = MiddlewareChain::empty();
        chain.run_request(&mut ctx).await;
        assert_eq!(ctx.resolve_body(raw), raw);
    }

    #[tokio::test]
    async fn unchanged_body_middleware_keeps_raw_passthrough() {
        let pass = TestMw::new("mw-pass", 10, OnError::Keep, TestAction::Pass);
        let chain = MiddlewareChain::from_items(vec![pass]);
        let raw = r#"{"model":"m","messages":[]}"#;
        let value = serde_json::from_str(raw).expect("夹具 JSON 合法");
        let mut ctx = request_ctx(value);
        chain.run_request(&mut ctx).await;

        assert!(!ctx.body_touched, "body 未变不得标记触达");
        assert_eq!(ctx.resolve_body(raw), raw);
    }

    #[tokio::test]
    async fn rewritten_body_is_reserialized_after_touch() {
        let mw = TestMw::new(
            "mw-mutate",
            10,
            OnError::Keep,
            TestAction::MutateBody { marker: "x".into() },
        );
        let chain = MiddlewareChain::from_items(vec![mw]);
        let raw = r#"{"model":"m","messages":[]}"#;
        let value = serde_json::from_str(raw).expect("夹具 JSON 合法");
        let mut ctx = request_ctx(value);
        chain.run_request(&mut ctx).await;

        assert!(ctx.body_touched, "body 被改写后必须置位");
        assert_eq!(ctx.resolve_body(raw), ctx.body.to_string());
    }

    #[tokio::test]
    async fn audit_record_maps_to_core_record() {
        let record = MiddlewareAuditRecord {
            id: "mw-history-trim".into(),
            hook: Hook::OnRequest,
            ms: 3,
            fields: vec!["messages[3].content".into()],
            status: MiddlewareAuditStatus::Continue,
        };
        let core = record.to_core_record();
        assert_eq!(core.id, "mw-history-trim");
        assert_eq!(core.hook, "on_request");
        assert_eq!(core.ms, 3);
        assert_eq!(core.fields, vec!["messages[3].content"]);
    }
}
