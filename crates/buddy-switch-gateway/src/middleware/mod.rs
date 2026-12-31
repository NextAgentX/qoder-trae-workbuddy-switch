//! 网关中间件管线（WP-A，S0 底座）。
//!
//! S0 只交付：trait 契约、链执行器（[`chain`]）、空链 no-op、失败隔离与审计记录形状；
//! 8 条内置中间件的实际改写逻辑在 S1–S2 落地（见 spec §3.1）。
//!
//! ## 红线（§1.3 / §5.3）
//!
//! - **链默认空**：未注册任何中间件时，请求 / 响应字节 0 变化；既有网关测试全部保持通过。
//! - **审计不含正文**：记录只含字段路径 / 耗时 / id / 结果，绝不记正文与值。
//! - **超时与失败语义**：单条默认 50 ms（可配 1–2000 ms），整链 150 ms 上限；
//!   超时 / panic 按中间件声明的 `onError` 处理：
//!   - `keep` = fail-open：保持原文（事件照发），写错误审计；
//!   - `reject` = fail-closed：中断并返回拒绝错误（隐私遮罩专用）。
//!
//! ## 与插件宿主的衔接（WS-S0-CORE）
//!
//! 本模块只持有「热路径 trait + 链执行器」；注册表 / 选项 schema / 审计事件落盘 /
//! 快照热更新由核心侧 `plugin_host/middleware.rs` 承担。宿主通过
//! [`chain::MiddlewareChain`] 构造链，经 [`current_chain`] / [`set_chain`] 注入网关；
//! 飞行请求结束后旧快照释放（spec §2.5 热更新）。
//!
//! S0 不引入新依赖：trait 钩子为同步签名，链执行器在隔离任务内调用；
//! real 改写（S1）如需异步 IO，再扩 trait 形状（当前不引 `async-trait`）。

pub mod audit;
pub mod chain;
pub mod sse;

use std::sync::{Arc, OnceLock, RwLock};

use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

pub use chain::{ChainResult, MiddlewareChain, MiddlewareInvoke, MiddlewareOutcome};

/// 钩子种类（清单 v2 `hooks` 字段的网关侧镜像）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hook {
    /// 请求进入（鉴权 + 命名空间解析之后、选号之前）。
    OnRequest,
    /// 流式单事件（O(1) 轻操作；不得缓冲整段）。
    OnEvent,
    /// 响应收尾（非流式整体 / 流式结束之后）。
    OnResponse,
    /// 每次上游尝试（来源 + 模型 + 第几次尝试）。
    OnProvider,
    /// 每次账号尝试（`account_ref` 为 HMAC 假名，不含明文 uid）。
    OnAccount,
}

/// 失败语义：`keep` = fail-open，`reject` = fail-closed。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnError {
    Keep,
    Reject,
}

/// 拒绝机器码 → (HTTP 状态码, 错误信封类型)。
///
/// 映射口径（spec §3.1/§3.2）：
/// - `err.privacy.blocked` → 422 `permission_error`
/// - `err.privacy.mask_failed` → 503 `server_error`
/// - `err.plugin.timeout` / `err.plugin.crashed` → 503 `server_error`
/// - 其余兜底 400 `invalid_request_error`
pub fn reject_status(code: &str) -> (StatusCode, &'static str) {
    match code {
        "err.privacy.blocked" => (StatusCode::UNPROCESSABLE_ENTITY, "permission_error"),
        "err.privacy.mask_failed" => (StatusCode::SERVICE_UNAVAILABLE, "server_error"),
        "err.plugin.timeout" | "err.plugin.crashed" => {
            (StatusCode::SERVICE_UNAVAILABLE, "server_error")
        }
        _ => (StatusCode::BAD_REQUEST, "invalid_request_error"),
    }
}

/// 超时下限（ms，spec §2.4 `timeoutMs`：1–2000）。
pub const MIN_TIMEOUT_MS: u64 = 1;
/// 超时上限（ms）。
pub const MAX_TIMEOUT_MS: u64 = 2000;
/// 单条默认超时（ms）。
pub const DEFAULT_TIMEOUT_MS: u64 = 50;
/// 整链超时上限（ms，spec §3.1 / §3.5）。
pub const CHAIN_TIMEOUT_MS: u64 = 150;

/// 中间件元数据（清单 v2 中间件必填项的网关侧镜像；S0 由注册表 / 测试构造）。
#[derive(Debug, Clone)]
pub struct MiddlewareMeta {
    /// 中间件 id（kebab-case，与外部插件同命名空间）。
    pub id: String,
    /// 链路顺序；同序按 [`MiddlewareMeta::id`] 字典序（确定性）。
    pub order: i32,
    /// 声明的钩子；链执行器只调用声明过的钩子。
    pub hooks: Vec<Hook>,
    /// 失败语义（超时 / panic / 钩子异常按此处理）。
    pub on_error: OnError,
    /// 单条超时（ms，规范化到 1–2000）。
    pub timeout_ms: u64,
}

impl MiddlewareMeta {
    /// 规范化超时：clamp 到 1–2000；`0` / 非法值回落默认 50 ms。
    ///
    /// 红线：`0` 视为未配置而非「永不超时」——manifest 层（核心侧注册表）应拒绝
    /// 越界 `timeoutMs`；本函数是网关侧的最后一道安全钳，不把 0 放成无界等待。
    pub fn normalize_timeout_ms(raw: u64) -> u64 {
        match raw {
            0 => DEFAULT_TIMEOUT_MS,
            t if t < MIN_TIMEOUT_MS => MIN_TIMEOUT_MS,
            t if t > MAX_TIMEOUT_MS => MAX_TIMEOUT_MS,
            t => t,
        }
    }

    /// 该中间件是否声明了指定钩子。
    pub fn declares(&self, hook: Hook) -> bool {
        self.hooks.contains(&hook)
    }
}

/// 请求上下文：协议 / 客户端 / 命名空间 / 模型 / 请求体 JSON。
///
/// S0 只承载元数据与 body 句柄；改写语义由 S1 内置中间件实现。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RequestCtx {
    /// 入站协议：`chat` / `messages` / `responses`。
    pub protocol: String,
    /// 接入客户端绑定（统一网关 Key 的 `client`）；无绑定为 `None`。
    pub client: Option<String>,
    /// 命名空间 id（解析后的目标段）。
    pub namespace: Option<String>,
    /// 请求模型名（裸名）。
    pub model: String,
    /// 请求体（JSON Value；S0 不解析语义，改写由 S1 落地）。
    pub body: serde_json::Value,
    /// 本次链路追踪 id（仅元数据，不据此反推身份）。
    pub trace_id: Option<String>,
    /// 链执行器在发现 body 被中间件改写后置位；默认 `false`（未触达）。
    ///
    /// 挂点据此决定向下游透传：未触达必须原样返回原始字节，不得解析后重序列化
    /// （§5.3 DoD1「关闭时旧行为对拍字节不变」）。
    pub body_touched: bool,
}

impl RequestCtx {
    /// 决定向下游传递的请求体：
    /// - 未触达 body（`body_touched == false`）：**逐字节**返回原始 `raw`，不做 JSON 往返；
    /// - 中间件确实改写 body 后：序列化改写后的 JSON（S1 接缝）。
    pub fn resolve_body(&self, raw: &str) -> String {
        if self.body_touched {
            self.body.to_string()
        } else {
            raw.to_string()
        }
    }
}

/// 流式事件上下文：单条事件 O(1) 轻操作；不缓冲整段。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EventCtx {
    /// 所属流式响应 id（同一 SSE 流内稳定；供跨事件有状态回填使用）。
    pub stream_id: u64,
    /// 入站协议：`chat` / `messages` / `responses`。
    pub protocol: String,
    /// 事件序号（便于审计定位；不含正文）。
    pub index: u64,
    /// 单条事件 JSON。
    pub event: serde_json::Value,
}

/// 响应收尾上下文。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResponseCtx {
    /// 入站协议：`chat` / `messages` / `responses`。
    pub protocol: String,
    /// 响应状态码（HTTP 状态）。
    pub status: u16,
    /// 响应体（JSON Value；S0 不读响应体，遮罩回填在 S1 挂点生效）。
    pub body: serde_json::Value,
}

/// 审计结果状态：放行 / 拒绝(机器码) / 错误(kind)。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MiddlewareAuditStatus {
    Continue,
    Rejected { code: String },
    Error { kind: String },
}

/// 一条可审计记录：只含 id / 钩子 / 耗时 / 字段路径 / 状态；**绝不记正文与值**。
///
/// 形状对应 spec §3.1 `route_decisions.middleware: [{id, hook, ms, fields}]`；
/// `fields` 为字段路径（如 `messages[3].content`），不含任何取值。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MiddlewareAuditRecord {
    pub id: String,
    pub hook: Hook,
    /// 本次调用耗时（毫秒）。
    pub ms: u64,
    /// 触达 / 改写的字段路径（不记值）。
    pub fields: Vec<String>,
    pub status: MiddlewareAuditStatus,
}

impl MiddlewareAuditRecord {
    /// 映射到决策台账的 `MiddlewareRecord`（WP-A 审计落台账形状）。
    ///
    /// 映射规则：`id` / `hook` / `ms` / `fields` 原样携带；`status` 属于链内审计状态，
    /// 不落决策台账（拒绝 / 错误事件由独立审计事件通道承载，见 spec §3.5）。
    pub fn to_core_record(
        &self,
    ) -> buddy_switch_core::modules::route_decision::MiddlewareRecord {
        buddy_switch_core::modules::route_decision::MiddlewareRecord {
            id: self.id.clone(),
            hook: match self.hook {
                Hook::OnRequest => "on_request",
                Hook::OnEvent => "on_event",
                Hook::OnResponse => "on_response",
                Hook::OnProvider => "on_provider",
                Hook::OnAccount => "on_account",
            }
            .to_string(),
            ms: self.ms,
            fields: self.fields.clone(),
        }
    }
}

/// 响应收尾钩子上下文：默认沿用 [`ResponseCtx`]（S0 无独立字段）。
pub type ResponseHookCtx = ResponseCtx;

/// `onProvider` 上下文：每次上游尝试（来源 + 模型 + 第几次尝试 + 入站路径，**不含正文**）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProviderCtx {
    /// 来源 / 供应商 id。
    pub provider_id: String,
    /// 请求模型（用户侧模型名）。
    pub model: String,
    /// 本次尝试序号（从 0 开始）。
    pub attempt: u32,
    /// 入站端点路径（审计只记路径，不记正文）。
    pub path: String,
}

/// `onAccount` 上下文：每次账号尝试；`account_ref` 是 HMAC 假名（不出现明文 uid）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AccountCtx {
    /// 来源 / 供应商 id。
    pub provider_id: String,
    /// 请求模型（用户侧模型名）。
    pub model: String,
    /// 本次尝试序号（从 0 开始）。
    pub attempt: u32,
    /// 账号假名（[`account_ref`]）。
    pub account_ref: String,
    /// 入站端点路径（审计只记路径，不记正文）。
    pub path: String,
}

/// 账号 uid / key_ref → HMAC-SHA256 假名（`acct_<hex 前 32 位>`）。
///
/// 用途：`onAccount` 与审计只出假名，避免把明文 uid / Key 标识交给插件。
/// 密钥是**进程级随机值**（不落盘）：同一进程内稳定、可关联；重启后不可反推，
/// 换来的是假名不会成为可跨安装追踪的稳定标识。需要跨重启稳定假名时再接主密钥。
pub fn account_ref(uid: &str) -> String {
    let digest = hmac_sha256(pseudonym_secret(), uid.as_bytes());
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("acct_{}", &hex[..32])
}

/// 进程级 HMAC 密钥（随机；`OnceLock` 首次使用时生成）。
fn pseudonym_secret() -> &'static [u8; 32] {
    static SECRET: OnceLock<[u8; 32]> = OnceLock::new();
    SECRET.get_or_init(|| {
        let first = uuid::Uuid::new_v4().into_bytes();
        let second = uuid::Uuid::new_v4().into_bytes();
        let mut secret = [0u8; 32];
        secret[..16].copy_from_slice(&first);
        secret[16..].copy_from_slice(&second);
        secret
    })
}

/// 标准 HMAC-SHA256（`sha2` 已在依赖内，不新引 `hmac` crate）。
fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    const BLOCK: usize = 64;
    let mut normalized = [0u8; BLOCK];
    if key.len() > BLOCK {
        let digest = Sha256::digest(key);
        normalized[..32].copy_from_slice(&digest);
    } else {
        normalized[..key.len()].copy_from_slice(key);
    }
    let mut inner_pad = [0x36u8; BLOCK];
    let mut outer_pad = [0x5cu8; BLOCK];
    for index in 0..BLOCK {
        inner_pad[index] ^= normalized[index];
        outer_pad[index] ^= normalized[index];
    }
    let mut inner = Sha256::new();
    inner.update(inner_pad);
    inner.update(message);
    let inner_digest = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(outer_pad);
    outer.update(inner_digest);
    let digest = outer.finalize();
    let mut output = [0u8; 32];
    output.copy_from_slice(&digest);
    output
}

/// 中间件 trait（WP-A 扩展点契约）。
///
/// S0 内置 8 条中间件尚未落地；本 trait 先冻结：
/// - 五个钩子按 [`Hook`] 声明；链执行器只调用声明过的钩子。
/// - 钩子为同步签名：S0 不存在跨 `.await` 的内部状态；real 改写（S1）如需异步 IO，
///   再扩 trait 形状（当前 crate 不引 `async-trait`，保持零新增依赖）。
pub trait Middleware: Send + Sync + 'static {
    /// 元数据（id / 顺序 / 钩子 / 失败语义 / 超时）。
    fn meta(&self) -> &MiddlewareMeta;

    /// 请求钩子：默认放行、不触达字段。
    fn on_request(&self, _ctx: &mut RequestCtx) -> MiddlewareInvoke {
        MiddlewareInvoke::default()
    }

    /// 流式事件钩子：默认放行、不触达字段。
    fn on_event(&self, _ctx: &mut EventCtx) -> MiddlewareInvoke {
        MiddlewareInvoke::default()
    }

    /// 响应收尾钩子：默认放行、不触达字段。
    fn on_response(&self, _ctx: &mut ResponseCtx) -> MiddlewareInvoke {
        MiddlewareInvoke::default()
    }

    /// 每次上游尝试前的钩子：默认放行。
    fn on_provider(&self, _ctx: &mut ProviderCtx) -> MiddlewareInvoke {
        MiddlewareInvoke::default()
    }

    /// 每次账号尝试前的钩子：默认放行。
    fn on_account(&self, _ctx: &mut AccountCtx) -> MiddlewareInvoke {
        MiddlewareInvoke::default()
    }

    /// SSE 流结束钩子：返回尚未写完、需要原样 flush 的尾部（默认无）。
    fn on_stream_end(&self, _stream_id: u64) -> String {
        String::new()
    }
}

/// 进程内当前链快照（S0 默认空链；`None` 即空链）。
///
/// 宿主（PluginHost 热更新）经 [`set_chain`] 原子替换；飞行请求持有的旧快照在结束后释放。
static CURRENT_CHAIN: RwLock<Option<Arc<MiddlewareChain>>> = RwLock::new(None);

/// 取当前链快照（克隆 `Arc`，廉价；未注入时返回共享空链）。
///
/// 锁中毒策略：中毒说明上一次写快照时 panic 发生在持锁区间内。这里**不静默回落空链**
/// （那会让隐私类 fail-closed 中间件被绕过），而是从中毒守卫里取回最后一次注入的链
/// 快照；只有从未注入过快照时才返回空链。
pub fn current_chain() -> Arc<MiddlewareChain> {
    let guard = CURRENT_CHAIN
        .read()
        .unwrap_or_else(|poison| poison.into_inner());
    guard
        .clone()
        .unwrap_or_else(|| Arc::new(MiddlewareChain::empty()))
}

/// 热更新：原子替换当前链快照（旧快照在飞行请求结束后释放）。
pub fn set_chain(chain: Arc<MiddlewareChain>) {
    if let Ok(mut guard) = CURRENT_CHAIN.write() {
        *guard = Some(chain);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_meta_timeout_is_normalized() {
        assert_eq!(MiddlewareMeta::normalize_timeout_ms(0), DEFAULT_TIMEOUT_MS);
        assert_eq!(MiddlewareMeta::normalize_timeout_ms(1), 1);
        assert_eq!(MiddlewareMeta::normalize_timeout_ms(2000), 2000);
        assert_eq!(MiddlewareMeta::normalize_timeout_ms(2001), MAX_TIMEOUT_MS);
        assert_eq!(MiddlewareMeta::normalize_timeout_ms(50), 50);
    }

    #[test]
    fn reject_code_maps_to_status_and_envelope_kind() {
        use axum::http::StatusCode;
        assert_eq!(
            reject_status("err.privacy.blocked"),
            (StatusCode::UNPROCESSABLE_ENTITY, "permission_error")
        );
        assert_eq!(
            reject_status("err.privacy.mask_failed"),
            (StatusCode::SERVICE_UNAVAILABLE, "server_error")
        );
        assert_eq!(
            reject_status("err.plugin.timeout"),
            (StatusCode::SERVICE_UNAVAILABLE, "server_error")
        );
        assert_eq!(
            reject_status("err.plugin.crashed"),
            (StatusCode::SERVICE_UNAVAILABLE, "server_error")
        );
        assert_eq!(
            reject_status("err.other.unknown"),
            (StatusCode::BAD_REQUEST, "invalid_request_error")
        );
    }

    #[test]
    fn account_ref_is_stable_hmac_pseudonym() {
        let first = account_ref("uid-123");
        let second = account_ref("uid-123");
        assert_eq!(first, second, "同一进程内同一输入必须稳定");
        assert!(first.starts_with("acct_"));
        assert_eq!(first.len(), "acct_".len() + 32);
        assert_ne!(first, account_ref("uid-456"));
        assert!(!first.contains("uid-123"), "假名不得包含明文: {first}");
    }

    #[test]
    fn default_middleware_hooks_pass_through() {
        /// 测试用最小中间件：默认 trait 实现，不声明钩子外的行为。
        struct Noop {
            meta: MiddlewareMeta,
        }

        impl Middleware for Noop {
            fn meta(&self) -> &MiddlewareMeta {
                &self.meta
            }
        }

        let mw = Noop {
            meta: MiddlewareMeta {
                id: "mw-noop".to_string(),
                order: 10,
                hooks: vec![Hook::OnRequest],
                on_error: OnError::Keep,
                timeout_ms: DEFAULT_TIMEOUT_MS,
            },
        };
        let mut req = RequestCtx::default();
        let invoke = mw.on_request(&mut req);
        assert_eq!(invoke.outcome, MiddlewareOutcome::Continue);
        assert!(invoke.fields.is_empty());
    }
}
