//! Wave 2 FP-28 · OTLP 可观测性、多渠道通知治理、外链隐私与离线手册（`fusion_observability`）。
//!
//! 本目录为轨道 F4 独占实现，依据 `docs/specs/DUAL-UPSTREAM-FUSION-ARCH.md`
//! 与固定 SHA 上游源码（magpie `1161d7fa`；cc-switch 本 FP 无缺口条目）落地：
//!
//! - [`otlp`]：OTLP/HTTP 配置解析、信封规范、敏感 header 脱敏、分批、传输 trait
//!   与 mock（MG-25-01）。
//! - [`notify`]：7 渠道通知治理状态机——去重窗口抑制、跨午夜静默时段、令牌桶
//!   限速、重试退避决策（MG-27-01）。
//! - [`outlink`]：危险 scheme 混淆拦截、追踪参数剥离、私网 / 回环 / 变形 IP
//!   识别、隐私中转包装链接校验（MG-26-01 外链隐私侧）。
//! - [`manual`]：离线手册倒排索引、前缀联想、安全片段、`manual://` 悬空链接校验
//!   （MG-26-02）。
//! - [`persist`]：原子写 + 损坏 fail-closed 读取基座（通知台账复用）。
//!
//! 本轮交付**纯 Rust core 逻辑层**：不接线 Tauri command / HTTP 路由 / 前端页面，
//! 不发起真实网络出站；传输与渠道适配器由宿主收口阶段接线。

pub mod err;
pub mod manual;
pub mod notify;
pub mod otlp;
pub mod outlink;
pub mod persist;

pub use err::ObsError;
pub use manual::{
    extract_manual_links, tokenize, validate_slug, BrokenLink, ManualDoc, ManualIndex,
    SearchHit,
};
pub use notify::{
    ChannelKind, DispatchDecision, GovernorState, NotificationEvent, NotifyGovernor,
    QuietHours, RetryConfig, RetryDecision, Severity, TokenBucketConfig,
};
pub use otlp::{
    classify_status, metrics_envelope, negotiate_form, parse_headers, redact_headers,
    resolve_endpoint, retry_delay_secs, sanitize_span, span_envelope, split_batches,
    validate_span, Attribute, AttrValue, ContentType, HistogramPoint, Metric, MockCall,
    MockTransport, OtlpConfig, OtlpSignal, OtlpSpan, OtlpTransport, RetryClass, SpanEvent,
    TransportOutcome,
};
pub use outlink::{
    clean_link, is_internal_host, tracked_params_in, unwrap_wrapped, validate_wrapper,
    wrap_url, LinkOutcome,
};
