//! 双上游移植融合 Wave 3 · G4 轨道：COMP-14 CC-PRX 代理安全/幂等尾款 + COMP-15
//! `validate_native_request` 原生直通 SSRF 请求校验纯函数。
//!
//! 独占目录：`crates/buddy-switch-core/src/modules/fusion_proxy_hardening/`（父级
//! `pub mod fusion_proxy_hardening;` 已由主 Agent 在 `modules/mod.rs` 预注册，本模块不
//! 修改父 `mod.rs`、`lib.rs`、`Cargo.toml/Cargo.lock`、docs/scripts/src-tauri/gateway 或
//! 其他 fusion 模块）。
//!
//! 上游只读基准：
//! - Magpie `1161d7fa77716470b9113980abd2404f0cfa0b2b`：
//!   - `internal/gateway/native.go`（native 方法白名单、`nativeTarget` 路径钉住、
//!     `nativeDropped` 头剥离、`nativeQuery` 剥网关 key）
//!   - `internal/gateway/image_fetch_guard.go`（公网才下载、显式 `fetchPrivate` 放行、
//!     5 跳重定向逐跳重检、DNS 全部地址过守卫防 rebinding）
//!   - `internal/netguard/netguard.go`（`Public(a)` 地址分类规则）
//!   - `internal/gateway/admin.go`（管理端点无 Key 401、无 Admin 403、本地 Key 远端 403、
//!     浏览器来源 403）
//! - cc-switch `c4c6674d53fcbe511d9880bd089f2ee062ab169a`：
//!   - `src-tauri/src/proxy/upstream_guard.rs`（自转发守卫、错误信息保密）
//!   - `src-tauri/src/proxy/http_client.rs`（回环别名识别）
//!   - `src-tauri/src/proxy/handlers.rs:71`（`MAX_REQUEST_BODY_BYTES = 200 MiB`）
//!
//! 边界诚实说明：
//! - `CC-PRX-43` 的 `request_id` 语义去重与 `<id>:collision:<sha256>` 碰撞回退已由
//!   `fusion_ledger_honesty` 实现并测绿；本模块只覆盖 Idempotency-Key 头维度的请求级
//!   幂等扣费/结果重放，不重复实现撞键入库。
//! - `validate_native_request` 纯函数已实现，**尚未**挂进 `/v1/magpie/native/*path`
//!   网关转发路由；`/v1/live` WebRTC 不在本轨道。接线由主 Agent 后续统一完成。

pub mod body_limits;
pub mod caller_access;
pub mod idempotency;
pub mod ip;
pub mod native;
pub mod self_guard;
pub mod url_target;

#[cfg(test)]
mod tests;

// ---- 公共 API 再导出 ----

pub use body_limits::{
    body_limit_envelope, body_limit_for, check_body_size, BodyLimitError,
    MAX_REQUEST_BODY_BYTES, NARROW_ENDPOINT_BODY_BYTES,
};
pub use caller_access::{decide_access, AccessDecision, CallerAccess};
pub use idempotency::{
    extract_idempotency_key, payload_fingerprint, summarize_result, ChargeOutcome, IdemError,
    IdemOutcome, IdemRecord, IdempotencyLedger, IDEMPOTENCY_TTL_SECS,
};
pub use ip::{classify, is_public, parse_host_literal, AddressClass, ParsedIp};
pub use native::{
    is_dropped_native_header, strip_gateway_key, validate_native_request, NativeRequest,
    NATIVE_METHODS, ValidatedNative,
};
pub use self_guard::reject_self_forwarding;
pub use url_target::{
    parse_url, validate_redirect_chain, validate_target, CidrV4, DnsResolver, GuardError,
    GuardErrorKind, GuardPolicy, ParsedUrl, ResolveError, StaticResolver, ValidatedTarget,
    ALLOWED_SCHEMES, MAX_REDIRECTS,
};
