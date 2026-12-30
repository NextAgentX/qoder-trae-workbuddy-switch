//! 双上游融合 COMP-26 网关 HTTP 端面（主 Agent 集成模块）：
//! 把 core `fusion_diag_prof`（Wave 3 G3）的诊断、CPU/内存统计头、重启回复与路由追踪能力
//! 挂到真实 axum 路由，并严格对齐上游 Magpie 固定 SHA `1161d7fa` 的常量、守卫顺序、状态码与文案。
//!
//! 挂载上游原生路由（与本仓 `lib.rs` 既有路由及门户/账本/兼容路由零冲突，已逐一核对）：
//! - `GET  /v1/magpie/doctor`      → `doctorHeader: X-Magpie-Doctor: 1` + `profileRefused` 三件套守卫 + `refuseHeld` + 真实运行时检查项
//! - `GET  /v1/magpie/cpu`         → `seconds` 夹取（5..=120 默认 30，非整数或越界精确 400 文案）、`cpuRecording` CAS 409 文案、
//!                                   真实 OS 进程 CPU 采样（Windows `GetProcessTimes`），响应头 `X-Magpie-CPU-Stats`
//! - `GET  /v1/magpie/heap`        → `profileRefused("heap profile", "magpie heap")` + `X-Magpie-Heap-Stats` 头（Rust 无 Go 堆读数处诚实 `null`）
//! - `GET  /v1/magpie/goroutines`  → `profileRefused("goroutine dump", "magpie goroutines")` + `X-Magpie-Goroutine-Stats` 头
//! - `GET  /v1/magpie/trace`       → `local` 守卫（非本机 403 `"magpie's routing is told to this computer alone"`）+ `refuseHeld` + G3 有界环形追踪分页
//! - `POST /v1/magpie/restart`     → `restartRefused` 三件套精确原文守卫、4096 字节 `LimitReader` 截断、忽略坏 JSON（同上游 `Decode` 忽略错误）、
//!                                   默认返回上游无 restarter 时的精确 `{"state":"unsupported","version":...}`，**绝不默认杀进程**
//!
//! 诚实边界（绝不伪造）：
//! 1. Rust 进程没有 Go `pprof` protobuf / gzip 字节流与 `runtime.MemStats`：本模块**不写**伪造的 `magpie-cpu.pb.gz` /
//!    `magpie-heap.pb.gz` 二进制体；响应 `Content-Type` 如实为 JSON，CPU/Heap/Goroutine 元数据放在上游同名
//!    `X-Magpie-*-Stats` 响应头里，并在 body 中显式说明 pprof/Go 运行时不适用字段。
//! 2. `restart` 默认不退出当前进程（避免普通本地请求杀死宿主进程）；仅当宿主显式注入 `restart_handler` 时才进入
//!    业务自定义回复状态，且回复中的 `version` 始终按上游 `reply.Version = Version` 覆写为本程序版本。
//! 3. 位于 `browser_guard` / `body_limit_envelope` 之外（与门户、账本端面同级）：因为上游要求诊断浏览器来源拒绝
//!    返回精确 `profileRefused` 文案，且诊断读取的是本机状态而非 LLM 提示词，不能被 `http_privacy_guard` 改写。

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, Router};
use buddy_switch_core::modules::fusion_diag_prof::{
    cpu_stats_header, diagnose_profile_allowed, diff, from_browser, goroutine_stats_header,
    heap_stats_header, is_local, is_loopback_host, now_ms, CheckSpec, CpuStats, DoctorAggregator,
    DoctorContext, Finding, GoroutineStats, HeapStats, ProcessSampler, ProcessSnapshot, RestartReply,
    RestartRequest, TraceQuery, TraceRecord, TraceStore, DOCTOR_HEADER, DOCTOR_HEADER_VALUE,
    GOROUTINE_STATS_HEADER, HEAP_STATS_HEADER, STATE_OK, STATE_PROBLEM, STATE_UNKNOWN, CPU_STATS_HEADER,
};
use buddy_switch_core::modules::fusion_ledger_honesty::{
    refuse_held_reply, write_error_reply, HttpReply,
};
use serde_json::{json, Value};

use crate::state::GatewayState;

/// 上游 `usage_api.go` 的 `heldRefused` 原文（doctor / trace 的 `refuseHeld` 共用）。
pub const HELD_REFUSED: &str = "this gateway key is held to a budget, models or accounts, so it is told nothing of this magpie's accounts: GET /v1/magpie/limit tells it its own limit";

/// 上游 `cpu.go` 常量。
pub const CPU_SECONDS_DEFAULT: u64 = 30;
pub const CPU_MIN_SECONDS: i64 = 5;
pub const CPU_MAX_SECONDS: i64 = 120;

pub const CPU_BUSY_MSG: &str = "magpie is recording a CPU profile already: wait for that one to finish, then run magpie cpu again";

// ---------------------------------------------------------------------------
// 通用 JSON / HttpReply 转换助手（同 crate 内 fusion_native_api 复用）
// ---------------------------------------------------------------------------

pub(crate) fn http_reply_to_response(r: HttpReply) -> Response {
    let status = StatusCode::from_u16(r.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (
        status,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        r.to_json_string(),
    )
        .into_response()
}

pub(crate) fn json_response_with_headers(
    status: StatusCode,
    body: &Value,
    extra_headers: &[(String, String)],
) -> Response {
    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))
        .header(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    for (k, v) in extra_headers {
        if let Ok(hv) = HeaderValue::from_str(v) {
            if let Ok(hn) = axum::http::HeaderName::from_bytes(k.as_bytes()) {
                builder = builder.header(hn, hv);
            }
        }
    }
    builder
        .body(axum::body::Body::from(body.to_string()))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// 非 GET/HEAD/OPTIONS 请求的跨站来源拒绝（CSRF）：`Sec-Fetch-Site: cross-site` 或非同源 `Origin` → 403。
pub(crate) fn cross_site_rejection(method: &Method, headers: &HeaderMap) -> Option<Response> {
    if *method == Method::GET || *method == Method::HEAD || *method == Method::OPTIONS {
        return None;
    }
    let fetch_site = headers
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_ascii_lowercase());
    if fetch_site.as_deref() == Some("cross-site") {
        return Some(http_reply_to_response(write_error_reply(
            403,
            "cross-site browser requests are refused on this endpoint",
            None,
            None,
        )));
    }
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if !origin.eq_ignore_ascii_case("null") {
            if let Ok(uri) = origin.parse::<axum::http::Uri>() {
                if let (Some(ohost), Some(hhost)) = (
                    uri.authority().map(|a| a.as_str().to_ascii_lowercase()),
                    headers.get(header::HOST).and_then(|v| v.to_str().ok()).map(|h| h.to_ascii_lowercase()),
                ) {
                    if ohost != hhost {
                        return Some(http_reply_to_response(write_error_reply(
                            403,
                            "cross-origin browser requests are refused on this endpoint",
                            None,
                            None,
                        )));
                    }
                }
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// 系统进程 CPU 采样器（Windows 真实 GetProcessTimes；其它平台 StdProcessSampler 诚实 None）
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod win_process_cpu {
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetProcessTimes(
            process: *mut c_void,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
    }

    fn ticks_to_ms(ft: FileTime) -> u64 {
        let ticks = ((ft.high as u64) << 32) | (ft.low as u64);
        (ticks * 100) / 1_000_000 // FILETIME 单位 100ns → ms
    }

    pub fn read_cpu_ms() -> Option<(u64, u64)> {
        let mut creation = FileTime::default();
        let mut exit = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user = FileTime::default();
        // 安全性：`GetCurrentProcess()` 返回伪句柄，无需 CloseHandle；四个指针均指向有效栈变量且非空。
        let ok = unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        };
        if ok == 0 {
            None
        } else {
            Some((ticks_to_ms(user), ticks_to_ms(kernel)))
        }
    }

    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[link(name = "psapi")]
    extern "system" {
        fn GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }

    pub fn read_rss_bytes() -> Option<u64> {
        let mut pmc = ProcessMemoryCounters {
            cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
            page_fault_count: 0,
            peak_working_set_size: 0,
            working_set_size: 0,
            quota_peak_paged_pool_usage: 0,
            quota_paged_pool_usage: 0,
            quota_peak_non_paged_pool_usage: 0,
            quota_non_paged_pool_usage: 0,
            pagefile_usage: 0,
            peak_pagefile_usage: 0,
        };
        // 安全性：传入栈上已按 C 布局初始化的 PMC 结构体与精确 cb 字节长度，伪句柄无需关闭。
        let ok = unsafe {
            GetProcessMemoryInfo(
                GetCurrentProcess(),
                &mut pmc,
                std::mem::size_of::<ProcessMemoryCounters>() as u32,
            )
        };
        if ok == 0 {
            None
        } else {
            Some(pmc.working_set_size as u64)
        }
    }
}

pub struct OsProcessSampler;

impl ProcessSampler for OsProcessSampler {
    fn sample(&self) -> ProcessSnapshot {
        let pid = std::process::id();
        let captured_at_ms = now_ms();
        #[cfg(windows)]
        {
            let rss = win_process_cpu::read_rss_bytes();
            if let Some((u, k)) = win_process_cpu::read_cpu_ms() {
                return ProcessSnapshot {
                    pid,
                    captured_at_ms,
                    cpu_user_ms: Some(u),
                    cpu_kernel_ms: Some(k),
                    cpu_total_ms: u.checked_add(k),
                    rss_bytes: rss,
                    heap_alloc_bytes: None,
                    thread_count: None,
                    handle_count: None,
                    known: true,
                };
            }
        }
        let mut snap = ProcessSnapshot::unavailable(pid, captured_at_ms);
        #[cfg(windows)]
        {
            snap.rss_bytes = win_process_cpu::read_rss_bytes();
        }
        snap
    }
}

// ---------------------------------------------------------------------------
// 运行时状态（进程级共享 TraceStore / cpuRecording 旗标；不绑定具体 GatewayState）
// ---------------------------------------------------------------------------

pub type RestartHook = dyn Fn(&RestartRequest) -> RestartReply + Send + Sync;

pub struct DiagRuntime {
    pub trace: Arc<Mutex<TraceStore>>,
    pub cpu_recording: Arc<AtomicBool>,
    pub sampler: Arc<dyn ProcessSampler>,
    pub restart_handler: Option<Arc<RestartHook>>,
    pub trace_wait_ms: u64,
}

impl DiagRuntime {
    pub fn new_isolated(trace_capacity: usize, sampler: Arc<dyn ProcessSampler>) -> Self {
        Self {
            trace: Arc::new(Mutex::new(TraceStore::new(trace_capacity, b"diag-api-trace-key"))),
            cpu_recording: Arc::new(AtomicBool::new(false)),
            sampler,
            restart_handler: None,
            trace_wait_ms: 25_000,
        }
    }

    /// 向共享 TraceStore 写入一条路由追踪记录（`session` 在 core `insert` 中自动做键控哈希脱敏）。
    pub fn record_trace(&self, mut record: TraceRecord) -> i64 {
        if record.time_ms == 0 {
            record.time_ms = now_ms();
        }
        let mut guard = self.trace.lock().unwrap_or_else(|e| e.into_inner());
        guard.insert(record)
    }
}

pub fn shared_diag_runtime() -> Arc<DiagRuntime> {
    static SHARED: OnceLock<Arc<DiagRuntime>> = OnceLock::new();
    SHARED
        .get_or_init(|| {
            Arc::new(DiagRuntime::new_isolated(
                2048,
                Arc::new(OsProcessSampler),
            ))
        })
        .clone()
}

#[derive(Clone)]
struct DiagApiState {
    gateway: GatewayState,
    runtime: Arc<DiagRuntime>,
}

/// 生产入口：使用进程级共享诊断运行时，返回已绑定状态的 `Router<()>`。
pub fn diag_router(gateway: GatewayState) -> Router {
    diag_router_with(gateway, shared_diag_runtime())
}

pub fn diag_router_with(gateway: GatewayState, runtime: Arc<DiagRuntime>) -> Router {
    let st = DiagApiState { gateway, runtime };
    Router::new()
        .route("/v1/magpie/doctor", get(doctor_handler))
        .route("/v1/magpie/cpu", get(cpu_handler))
        .route("/v1/magpie/heap", get(heap_handler))
        .route("/v1/magpie/goroutines", get(goroutines_handler))
        .route("/v1/magpie/trace", get(trace_handler))
        .route("/v1/magpie/restart", post(restart_handler))
        .with_state(st)
}

// ---------------------------------------------------------------------------
// 请求辅助
// ---------------------------------------------------------------------------

fn effective_peer(req: &Request) -> Option<SocketAddr> {
    req.extensions()
        .get::<axum::extract::ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0)
        .or_else(crate::socket_stats::current_peer_addr)
}

fn caller_context(peer: Option<SocketAddr>, headers: &HeaderMap) -> CallerContextForDiag {
    let h = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).map(|s| s.to_string());
    let via_proxy = ["forwarded", "x-forwarded-for", "x-real-ip", "cf-connecting-ip"]
        .iter()
        .any(|k| h(k).map(|v| !v.trim().is_empty()).unwrap_or(false));
    CallerContextForDiag {
        inner: buddy_switch_core::modules::fusion_diag_prof::CallerContext {
            remote_addr: peer.map(|p| p.ip()),
            via_proxy,
            host: h("host").unwrap_or_default(),
            origin: h("origin"),
            sec_fetch_site: h("sec-fetch-site"),
            sec_fetch_mode: h("sec-fetch-mode"),
            user_agent: h("user-agent"),
        },
    }
}

struct CallerContextForDiag {
    inner: buddy_switch_core::modules::fusion_diag_prof::CallerContext,
}

fn url_decode_minimal(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push(hi * 16 + lo);
                i += 3;
                continue;
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub(crate) fn query_pairs(raw: &str) -> Vec<(String, String)> {
    if raw.is_empty() {
        return Vec::new();
    }
    raw.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| match p.split_once('=') {
            Some((k, v)) => (url_decode_minimal(k), url_decode_minimal(v)),
            None => (url_decode_minimal(p), String::new()),
        })
        .collect()
}

pub(crate) fn query_get(raw: &str, key: &str) -> String {
    query_pairs(raw)
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
        .unwrap_or_default()
}

/// 上游 `queryYes`（`accounts_list.go`）：trim + 小写后为 `"1" | "true" | "yes"`。
fn query_yes(raw: &str) -> bool {
    matches!(raw.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes")
}

fn program_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "buddy-switch".to_string())
}

fn uptime_secs_of(gateway: &GatewayState) -> u64 {
    ((now_ms() - gateway.started_at).max(0)) as u64 / 1000
}

/// 受限 Key 身份判定（返回 `is_held`）；非本机无 Key 返回 None（调用方按各自的 local 守卫处理）。
fn held_key_flag(gateway: &GatewayState, peer: Option<SocketAddr>, headers: &HeaderMap) -> bool {
    crate::fusion_ledger_api::caller_from_parts(gateway, peer, headers)
        .map(|c| c.is_held())
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// 1. GET /v1/magpie/doctor
// ---------------------------------------------------------------------------

async fn doctor_handler(State(st): State<DiagApiState>, req: Request) -> Response {
    let headers = req.headers().clone();
    let query = req.uri().query().unwrap_or("").to_string();
    let peer = effective_peer(&req);
    let cc = caller_context(peer, &headers).inner;

    // 上游顺序：doctorHeader 先设置 → profileRefused 403 → refuseHeld 403 → 200
    if let Err(why) = diagnose_profile_allowed(&cc, "check of its setup", "magpie doctor") {
        return json_response_with_headers(
            StatusCode::FORBIDDEN,
            &json!({"error": {"message": why, "type": "invalid_request_error"}}),
            &[(DOCTOR_HEADER.to_string(), DOCTOR_HEADER_VALUE.to_string()), ("X-Buddy-Switch-Doctor".to_string(), DOCTOR_HEADER_VALUE.to_string())],
        );
    }
    if held_key_flag(&st.gateway, peer, &headers) {
        let mut r = http_reply_to_response(refuse_held_reply(HELD_REFUSED));
        r.headers_mut().insert(
            axum::http::HeaderName::from_static("x-magpie-doctor"),
            HeaderValue::from_static(DOCTOR_HEADER_VALUE),
        );
        r.headers_mut().insert(
            axum::http::HeaderName::from_static("x-buddy-switch-doctor"),
            HeaderValue::from_static(DOCTOR_HEADER_VALUE),
        );
        return r;
    }

    let named = query_yes(&query_get(&query, "accounts"));
    let mut checks = Vec::new();

    // 检查 1：网关自身配置与最近一次上游错误（真实读 state，不伪造恒 ok）
    {
        let gw = st.gateway.clone();
        checks.push(CheckSpec::new("gateway", move |_ctx| {
            let last_err = gw.last_error.try_read().ok().and_then(|g| g.clone());
            let cfg_info = gw.config.try_read().ok().map(|c| {
                format!("{}:{} enabled={} max_body_mb={}", c.bind_addr, c.port, c.enabled, c.max_body_mb)
            });
            let mut f = match last_err {
                Some(e) => {
                    let mut f = Finding::new("gateway", STATE_PROBLEM);
                    f.why = Some(format!("last upstream error: {e}"));
                    f
                }
                None => {
                    let mut f = Finding::new("gateway", STATE_OK);
                    f.why = Some("no upstream error recorded in this process".to_string());
                    f
                }
            };
            if let Some(info) = cfg_info {
                let w = f.why.take().unwrap_or_default();
                f.why = Some(format!("{w}; config {info}"));
            }
            vec![f]
        }));
    }

    // 检查 2：账号池可用性（真实 Pool::summary）
    {
        let gw = st.gateway.clone();
        checks.push(CheckSpec::new("accounts", move |_ctx| {
            match gw.pool.try_read() {
                Ok(pool) => {
                    let s = pool.summary(now_ms(), None);
                    let mut f = if s.total == 0 {
                        let mut f = Finding::new("accounts", STATE_UNKNOWN);
                        f.why = Some("pool has 0 accounts configured".to_string());
                        f
                    } else if s.available == 0 {
                        let mut f = Finding::new("accounts", STATE_PROBLEM);
                        f.why = Some(format!(
                            "0 of {} pool accounts available (cooling={}, disabled={}, needs_relogin={}, zero_credits={})",
                            s.total, s.cooling, s.disabled, s.needs_relogin, s.zero_credits
                        ));
                        f
                    } else {
                        let mut f = Finding::new("accounts", STATE_OK);
                        f.why = Some(format!("{} of {} pool accounts available", s.available, s.total));
                        f
                    };
                    f.about = Some("pool".to_string());
                    vec![f]
                }
                Err(_) => {
                    let mut f = Finding::new("accounts", STATE_UNKNOWN);
                    f.why = Some("account pool lock busy; could not sample".to_string());
                    vec![f]
                }
            }
        }));
    }

    // 检查 3：网关 Key 台账可读与数量（真实 keys.list()）
    {
        let gw = st.gateway.clone();
        checks.push(CheckSpec::new("usage", move |_ctx| {
            let n = gw.keys.list().len();
            let mut f = Finding::new(
                "usage",
                if n > 0 { STATE_OK } else { STATE_UNKNOWN },
            );
            f.about = Some("gateway_keys".to_string());
            f.why = Some(format!("{n} gateway API keys present in key store"));
            vec![f]
        }));
    }

    let aggregator = DoctorAggregator::new(std::process::id(), "buddy-switch");
    let report = aggregator.run(checks, &DoctorContext { named, notes: Vec::new() });
    let body = json!({
        "object": "list",
        "data": report.data,
        "pid": std::process::id(),
        "serves": "buddy-switch",
    });
    json_response_with_headers(
        StatusCode::OK,
        &body,
        &[
            (DOCTOR_HEADER.to_string(), DOCTOR_HEADER_VALUE.to_string()),
            ("X-Buddy-Switch-Doctor".to_string(), DOCTOR_HEADER_VALUE.to_string()),
        ],
    )
}

// ---------------------------------------------------------------------------
// 2. GET /v1/magpie/cpu
// ---------------------------------------------------------------------------

struct ResetFlagGuard(Arc<AtomicBool>);
impl Drop for ResetFlagGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

async fn cpu_handler(State(st): State<DiagApiState>, req: Request) -> Response {
    let headers = req.headers().clone();
    let query = req.uri().query().unwrap_or("").to_string();
    let peer = effective_peer(&req);
    let cc = caller_context(peer, &headers).inner;

    if let Err(why) = diagnose_profile_allowed(&cc, "CPU profile", "magpie cpu") {
        return json_response_with_headers(
            StatusCode::FORBIDDEN,
            &json!({"error": {"message": why, "type": "invalid_request_error"}}),
            &[],
        );
    }

    let raw_secs = query_get(&query, "seconds");
    let secs: u64 = if raw_secs.is_empty() {
        CPU_SECONDS_DEFAULT
    } else {
        let ok_val = raw_secs.parse::<i64>().ok().filter(|n| {
            *n >= CPU_MIN_SECONDS && *n <= CPU_MAX_SECONDS
        });
        match ok_val {
            Some(n) => n as u64,
            None => {
                let quoted = serde_json::to_string(&raw_secs).unwrap_or_else(|_| format!("\"{raw_secs}\""));
                return json_response_with_headers(
                    StatusCode::BAD_REQUEST,
                    &json!({"error": {
                        "message": format!("seconds is a whole number from {CPU_MIN_SECONDS} to {CPU_MAX_SECONDS}, not {quoted}"),
                        "type": "invalid_request_error"
                    }}),
                    &[],
                );
            }
        }
    };

    if st
        .runtime.cpu_recording
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return json_response_with_headers(
            StatusCode::CONFLICT,
            &json!({"error": {"message": CPU_BUSY_MSG, "type": "invalid_request_error"}}),
            &[],
        );
    }
    let _flag_guard = ResetFlagGuard(st.runtime.cpu_recording.clone());

    let fmt = query_get(&query, "format").to_ascii_lowercase();
    let wants_profile = fmt == "pprof" || fmt == "flamegraph" || fmt == "collapsed";
    let before = st.runtime_sampler().sample();
    let started = Instant::now();
    let start_wall_ms = chrono::Utc::now().timestamp_millis();
    // wants_profile 时并行做真实逐线程 OS CPU 差分采样（100ms 周期，spawn_blocking 不阻塞 async worker）；
    // 非 profile 请求保持原有纯 sleep 计时路径与返回形状完全不变。
    let thread_sample = if wants_profile {
        tokio::task::spawn_blocking(move || {
            crate::fusion_local_surface::thread_cpu::sample_process_thread_cpu(
                Duration::from_secs(secs),
                Duration::from_millis(100),
            )
        })
        .await
        .ok()
    } else {
        tokio::time::sleep(Duration::from_secs(secs)).await;
        None
    };
    let after = st.runtime_sampler().sample();
    let took_s = started.elapsed().as_secs_f64();
    let num_cpus = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(1);
    let d = diff(&before, &after, num_cpus).ok();
    let seconds_rounded = (took_s * 1000.0).round() / 1000.0;
    let uptime_secs = uptime_secs_of(&st.gateway);

    let stats = CpuStats::from_diff(
        std::process::id() as i32,
        program_name(),
        env!("CARGO_PKG_VERSION"),
        false,
        uptime_secs,
        seconds_rounded,
        d.as_ref(),
        0, // Rust 进程无 Go goroutine；诚实记 0
        num_cpus as i32,
        num_cpus as i32,
    );
    let header_pair = match cpu_stats_header(&stats) {
        Ok(hp) => hp,
        Err(e) => {
            return json_response_with_headers(
                StatusCode::INTERNAL_SERVER_ERROR,
                &json!({"error": {"message": format!("cpu stats header encode failed: {e}"), "type": "server_error"}}),
                &[],
            );
        }
    };

    // COMP-26 ③ 与上游 `cpu.go` 格式协商对齐：`?format=pprof` 返回真实 gzip protobuf profile，
    // `?format=flamegraph`（或 collapsed）返回 folded stack 文本；两者均带有效 JSON `X-Magpie-CPU-Stats` 头。
    // 样本桶来自 `thread_cpu::sample_process_thread_cpu` 的 100ms 真实逐线程 GetThreadTimes 差分与
    // 真实 GetThreadDescription 线程名（逐线程级归因，非函数级指令指针栈展开）。
    // 不带 format（默认 JSON 摘要）保持原有返回，兼容既有调用方。
    if wants_profile {
        let Some(sample) = thread_sample else {
            return json_response_with_headers(
                StatusCode::INTERNAL_SERVER_ERROR,
                &json!({"error":{"message":"CPU thread sampling worker failed","type":"server_error"}}),
                &[],
            );
        };
        if sample.buckets.is_empty() {
            return json_response_with_headers(
                StatusCode::INTERNAL_SERVER_ERROR,
                &json!({"error":{"message":"CPU thread sampling produced zero non-empty buckets on this host","type":"server_error"}}),
                &[],
            );
        }
        let buckets = sample.buckets;
        let duration_nanos = (started.elapsed().as_nanos().min(i64::MAX as u128)) as i64;
        let time_nanos = start_wall_ms.saturating_mul(1_000_000);
        let pname_owned: String = program_name().to_string();
        if fmt == "pprof" {
            return match crate::fusion_local_surface::pprof_wire::encode_cpu_profile_gz(
                pname_owned.as_str(),
                time_nanos,
                duration_nanos,
                100_000_000,
                &buckets,
            ) {
                Ok(gz) => axum::response::Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "application/octet-stream")
                    .header(CPU_STATS_HEADER, header_pair.1.as_str())
                    .header("x-magpie-profile-format", "pprof")
                    .body(axum::body::Body::from(gz))
                    .unwrap_or_else(|_| {
                        json_response_with_headers(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            &json!({"error":{"message":"build pprof response failed","type":"server_error"}}),
                            &[],
                        )
                    }),
                Err(e) => json_response_with_headers(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &json!({"error":{"message": e, "type":"server_error"}}),
                    &[],
                ),
            };
        } else {
            return match crate::fusion_local_surface::pprof_wire::encode_flamegraph_collapsed(&buckets) {
                Ok(collapsed) => axum::response::Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
                    .header(CPU_STATS_HEADER, header_pair.1.as_str())
                    .header("x-magpie-profile-format", "flamegraph")
                    .body(axum::body::Body::from(collapsed))
                    .unwrap_or_else(|_| {
                        json_response_with_headers(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            &json!({"error":{"message":"build flamegraph response failed","type":"server_error"}}),
                            &[],
                        )
                    }),
                Err(e) => json_response_with_headers(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &json!({"error":{"message": e, "type":"server_error"}}),
                    &[],
                ),
            };
        }
    }

    let body = json!({
        "object": "cpu_stats",
        "stats": stats,
        "profile": Value::Null,
        "note": "Rust process: X-Magpie-CPU-Stats carries real process CPU stats; Go pprof protobuf body is not fabricated (null).",
    });
    json_response_with_headers(
        StatusCode::OK,
        &body,
        &[(CPU_STATS_HEADER.to_string(), header_pair.1)],
    )
}

impl DiagApiState {
    fn runtime_sampler(&self) -> &dyn ProcessSampler {
        self.runtime.sampler.as_ref()
    }
}

// ---------------------------------------------------------------------------
// 3. GET /v1/magpie/heap 与 4. GET /v1/magpie/goroutines
// ---------------------------------------------------------------------------

async fn heap_handler(State(st): State<DiagApiState>, req: Request) -> Response {
    let headers = req.headers().clone();
    let peer = effective_peer(&req);
    let cc = caller_context(peer, &headers).inner;
    if let Err(why) = diagnose_profile_allowed(&cc, "heap profile", "magpie heap") {
        return json_response_with_headers(
            StatusCode::FORBIDDEN,
            &json!({"error": {"message": why, "type": "invalid_request_error"}}),
            &[],
        );
    }

    let stats = HeapStats {
        pid: std::process::id() as i32,
        program: program_name(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        window: false,
        uptime: buddy_switch_core::modules::fusion_diag_prof::stats_header::uptime_from_secs(
            uptime_secs_of(&st.gateway),
        ),
        heap_alloc: None,
        heap_inuse: None,
        heap_idle: None,
        heap_released: None,
        heap_sys: None,
        stack_sys: None,
        sys: None,
        prof_table: None,
        live_heap: None,
        num_gc: None,
        goroutines: 0,
    };
    let hp = match heap_stats_header(&stats) {
        Ok(hp) => hp,
        Err(e) => {
            return json_response_with_headers(
                StatusCode::INTERNAL_SERVER_ERROR,
                &json!({"error": {"message": format!("heap stats header encode failed: {e}"), "type": "server_error"}}),
                &[],
            );
        }
    };
    let real_rss = st.runtime.sampler.sample().rss_bytes;
    let body = json!({
        "object": "heap_stats",
        "stats": stats,
        "rss_bytes": real_rss,
        "profile": Value::Null,
        "note": "Real OS working-set RSS is reported in rss_bytes; Rust process has no Go runtime.MemStats/pprof heap profile so Go-only fields are null, never fabricated 0.",
    });
    json_response_with_headers(
        StatusCode::OK,
        &body,
        &[(HEAP_STATS_HEADER.to_string(), hp.1)],
    )
}

async fn goroutines_handler(State(st): State<DiagApiState>, req: Request) -> Response {
    let headers = req.headers().clone();
    let peer = effective_peer(&req);
    let cc = caller_context(peer, &headers).inner;
    if let Err(why) = diagnose_profile_allowed(&cc, "goroutine dump", "magpie goroutines") {
        return json_response_with_headers(
            StatusCode::FORBIDDEN,
            &json!({"error": {"message": why, "type": "invalid_request_error"}}),
            &[],
        );
    }

    let stats = GoroutineStats {
        pid: std::process::id() as i32,
        program: program_name(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        window: false,
        uptime: buddy_switch_core::modules::fusion_diag_prof::stats_header::uptime_from_secs(
            uptime_secs_of(&st.gateway),
        ),
        goroutines: 0,
    };
    let hp = match goroutine_stats_header(&stats) {
        Ok(hp) => hp,
        Err(e) => {
            return json_response_with_headers(
                StatusCode::INTERNAL_SERVER_ERROR,
                &json!({"error": {"message": format!("goroutine stats header encode failed: {e}"), "type": "server_error"}}),
                &[],
            );
        }
    };
    let body = json!({
        "object": "goroutines",
        "stats": stats,
        "dump": Value::Null,
        "note": "Rust process runs 0 Go goroutines; Go pprof goroutine text dump is not fabricated (null).",
    });
    json_response_with_headers(
        StatusCode::OK,
        &body,
        &[(GOROUTINE_STATS_HEADER.to_string(), hp.1)],
    )
}

// ---------------------------------------------------------------------------
// 5. GET /v1/magpie/trace
// ---------------------------------------------------------------------------

fn trace_json(r: &TraceRecord) -> Value {
    serde_json::to_value(r).unwrap_or(Value::Null)
}

async fn trace_handler(State(st): State<DiagApiState>, req: Request) -> Response {
    let headers = req.headers().clone();
    let query = req.uri().query().unwrap_or("").to_string();
    let peer = effective_peer(&req);
    let cc = caller_context(peer, &headers).inner;

    if !is_local(&cc) {
        return json_response_with_headers(
            StatusCode::FORBIDDEN,
            &json!({"error": {"message": "magpie's routing is told to this computer alone", "type": "invalid_request_error"}}),
            &[],
        );
    }
    if held_key_flag(&st.gateway, peer, &headers) {
        return http_reply_to_response(refuse_held_reply(HELD_REFUSED));
    }

    let after = query_get(&query, "after").parse::<i64>().unwrap_or(0);
    let limit_raw = query_get(&query, "limit").parse::<usize>().unwrap_or(100);
    let limit = limit_raw.clamp(1, 1000);
    let route = {
        let v = query_get(&query, "route");
        if v.is_empty() { None } else { Some(v) }
    };
    let status = query_get(&query, "status").parse::<i32>().ok();
    let error_only = matches!(query_get(&query, "error_only").as_str(), "1" | "true");
    let want_wait = !query_get(&query, "wait").is_empty();

    let deadline = Instant::now() + Duration::from_millis(st.runtime.trace_wait_ms.min(25_000));
    loop {
        let (records, next_cursor, total_matched) = {
            let guard = st.runtime.trace.lock().unwrap_or_else(|e| e.into_inner());
            let page = guard.query(&TraceQuery {
                trace_id: None,
                route: route.clone(),
                status,
                error_only,
                from_ms: None,
                to_ms: None,
                limit,
                cursor: if after > 0 { Some(after as u64) } else { None },
            });
            (page.records, page.next_cursor, page.total_matched)
        };
        if !records.is_empty() || !want_wait || Instant::now() >= deadline {
            let now_rfc = buddy_switch_core::modules::fusion_ledger_honesty::format_rfc3339_ns(
                now_ms().saturating_mul(1_000_000),
            );
            let seq_max = records.iter().map(|r| r.id).max().unwrap_or(0);
            return json_response_with_headers(
                StatusCode::OK,
                &json!({
                    "object": "trace",
                    "now": now_rfc,
                    "pid": std::process::id(),
                    "serves": "buddy-switch",
                    "seq": seq_max,
                    "records": records.iter().map(trace_json).collect::<Vec<_>>(),
                    "next_cursor": next_cursor,
                    "total_matched": total_matched,
                    "after": after,
                }),
                &[],
            );
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

// ---------------------------------------------------------------------------
// 6. POST /v1/magpie/restart
// ---------------------------------------------------------------------------

/// 上游 `restartRefused`（`restart.go`）逐字三件套拒绝文案。
fn restart_refused(c: &buddy_switch_core::modules::fusion_diag_prof::CallerContext) -> Option<String> {
    if !is_local(c) {
        return Some("magpie restarts to update only when a program on this computer asks, over loopback: run magpie update there".to_string());
    }
    if from_browser(c) {
        return Some("magpie doesn't restart when a web page asks: run magpie update in a terminal".to_string());
    }
    if !is_loopback_host(&c.host) {
        return Some(format!(
            "magpie restarts to update only on a call to localhost or a loopback address, not {}: run magpie update",
            c.host
        ));
    }
    None
}

async fn restart_handler(State(st): State<DiagApiState>, req: Request) -> Response {
    let headers = req.headers().clone();
    let peer = effective_peer(&req);
    let cc = caller_context(peer, &headers).inner;

    if let Some(why) = restart_refused(&cc) {
        return json_response_with_headers(
            StatusCode::FORBIDDEN,
            &json!({"error": {"message": why, "type": "invalid_request_error"}}),
            &[],
        );
    }
    if let Some(r) = cross_site_rejection(req.method(), &headers) {
        return r;
    }

    // 上游 io.LimitReader(r.Body, 4096) + json.NewDecoder(...).Decode(&in)（忽略错误）
    let raw = match axum::body::to_bytes(req.into_body(), 4 << 20).await {
        Ok(b) => b,
        Err(_) => axum::body::Bytes::new(),
    };
    let prefix = &raw[..raw.len().min(4096)];
    let decoded: RestartRequest = serde_json::from_slice(prefix).unwrap_or_default();

    let mut reply = match &st.runtime.restart_handler {
        Some(hook) => hook(&decoded),
        None => RestartReply {
            state: "unsupported".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            handover: None,
            using: None,
            forced: None,
            drain: None,
        },
    };
    // 上游固定覆写 `reply.Version = Version`
    reply.version = env!("CARGO_PKG_VERSION").to_string();
    json_response_with_headers(StatusCode::OK, &serde_json::to_value(&reply).unwrap_or(Value::Null), &[])
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use buddy_switch_core::modules::region::Region;
    use tower::ServiceExt;

    use crate::apikey::ScopeMode;
    use crate::state::GatewayConfig;
    use crate::test_env::HomeEnvGuard;

    fn iso(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("wbs-diag-api-{tag}-{}", uuid::Uuid::new_v4().simple()))
    }

    fn loopback_peer() -> Option<SocketAddr> {
        Some("127.0.0.1:52345".parse().unwrap())
    }

    struct Resp {
        status: StatusCode,
        headers: axum::http::HeaderMap,
        body: Value,
    }

    async fn call(
        app: &axum::Router,
        method: Method,
        uri: &str,
        peer: Option<SocketAddr>,
        bearer: Option<&str>,
        raw_body: Option<Vec<u8>>,
        extra: &[(&str, &str)],
    ) -> Resp {
        let mut b = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "127.0.0.1:57891")
            .header("user-agent", "magpie-cli-test/1.0");
        if let Some(k) = bearer {
            b = b.header(header::AUTHORIZATION, format!("Bearer {k}"));
        }
        let mut req = b.body(match raw_body {
            Some(v) => Body::from(v),
            None => Body::empty(),
        }).unwrap();
        for (k, v) in extra {
            req.headers_mut().insert(axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(), HeaderValue::from_str(v).unwrap());
        }
        if let Some(p) = peer {
            req.extensions_mut().insert(axum::extract::ConnectInfo(p));
        }
        let resp = app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let headers = resp.headers().clone();
        let raw = axum::body::to_bytes(resp.into_body(), 32 * 1024 * 1024).await.unwrap().to_vec();
        let body = serde_json::from_slice(&raw).unwrap_or_else(|_| json!({"_raw": String::from_utf8_lossy(&raw).into_owned()}));
        Resp { status, headers, body }
    }

    fn setup_isolated(tag: &str) -> (HomeEnvGuard, GatewayState, Arc<DiagRuntime>, axum::Router) {
        let guard = HomeEnvGuard::set(iso(tag));
        let state = GatewayState::new(GatewayConfig::default());
        let runtime = Arc::new(DiagRuntime::new_isolated(128, Arc::new(OsProcessSampler)));
        let app = diag_router_with(state.clone(), runtime.clone());
        (guard, state, runtime, app)
    }

    #[test]
    fn diag_router_builds_without_panic() {
        let dir = iso("router-only");
        let _g = HomeEnvGuard::set(dir);
        let state = GatewayState::new(GatewayConfig::default());
        let _r = diag_router_with(state, Arc::new(DiagRuntime::new_isolated(16, Arc::new(OsProcessSampler))));
    }

    #[tokio::test]
    async fn doctor_real_checks_header_and_guard_403_matrix() {
        let (_g, state, _rt, app) = setup_isolated("doctor");
        let r = call(&app, Method::GET, "/v1/magpie/doctor?accounts=yes", loopback_peer(), None, None, &[]).await;
        assert_eq!(r.status, StatusCode::OK, "body={}", r.body);
        assert_eq!(r.headers.get(DOCTOR_HEADER).unwrap(), DOCTOR_HEADER_VALUE);
        assert_eq!(r.headers.get(header::CACHE_CONTROL).unwrap(), "no-store");
        assert_eq!(r.body["object"], "list");
        assert_eq!(r.body["pid"], std::process::id());
        assert_eq!(r.body["serves"], "buddy-switch");
        let data = r.body["data"].as_array().unwrap();
        assert_eq!(data.len(), 3, "gateway/accounts/usage three real checks returned: {data:?}");
        assert!(data.iter().any(|f| f["check"] == "gateway"));
        assert!(data.iter().all(|f| ["ok", "problem", "unknown"].contains(&f["state"].as_str().unwrap())));

        // 浏览器 Origin → 403 上游 profileRefused 文案，仍带 doctorHeader
        let r_b = call(&app, Method::GET, "/v1/magpie/doctor", loopback_peer(), None, None, &[("origin", "https://evil.example")]).await;
        assert_eq!(r_b.status, StatusCode::FORBIDDEN);
        assert!(r_b.body["error"]["message"].as_str().unwrap().contains("check of its setup"));
        assert!(r_b.body["error"]["message"].as_str().unwrap().contains("web page"));
        assert_eq!(r_b.headers.get(DOCTOR_HEADER).unwrap(), DOCTOR_HEADER_VALUE);

        // 非回环 Host → 403 含 Host 值
        let r_h = call(&app, Method::GET, "/v1/magpie/doctor", loopback_peer(), None, None, &[("host", "10.42.0.7:57891")]).await;
        assert_eq!(r_h.status, StatusCode::FORBIDDEN);
        assert!(r_h.body["error"]["message"].as_str().unwrap().contains("10.42.0.7:57891"));

        // 非回环 peer → 403 over loopback
        let lan: Option<SocketAddr> = Some("192.168.1.50:1111".parse().unwrap());
        let r_l = call(&app, Method::GET, "/v1/magpie/doctor", lan, None, None, &[]).await;
        assert_eq!(r_l.status, StatusCode::FORBIDDEN);
        assert!(r_l.body["error"]["message"].as_str().unwrap().contains("over loopback"));

        // 带代理转发头 X-Forwarded-For → via_proxy=true → 拒绝
        let r_p = call(&app, Method::GET, "/v1/magpie/doctor", loopback_peer(), None, None, &[("x-forwarded-for", "1.2.3.4")]).await;
        assert_eq!(r_p.status, StatusCode::FORBIDDEN);

        // 受限 Key → 403 gateway_key_held + heldRefused 文案（即使来自本机）
        let (rec, plain) = state.keys.create("held-diag".to_string(), Region::Cn);
        let mut pol = rec.policy();
        pol.scope_mode = ScopeMode::Selected;
        pol.scope_accounts = vec!["acct1".to_string()];
        state.keys.update_policy(&rec.id, pol).unwrap();
        let r_held = call(&app, Method::GET, "/v1/magpie/doctor", loopback_peer(), Some(&plain), None, &[]).await;
        assert_eq!(r_held.status, StatusCode::FORBIDDEN);
        assert_eq!(r_held.body["error"]["code"], "gateway_key_held");
        assert!(r_held.body["error"]["message"].as_str().unwrap().contains("GET /v1/magpie/limit"));
    }

    #[tokio::test]
    async fn doctor_surfaces_real_last_upstream_error_as_problem() {
        let (_g, state, _rt, app) = setup_isolated("doctor-err");
        *state.last_error.write().await = Some("upstream 429 insufficient quota".to_string());
        let r = call(&app, Method::GET, "/v1/magpie/doctor", loopback_peer(), None, None, &[]).await;
        assert_eq!(r.status, StatusCode::OK);
        let gw_f = r.body["data"].as_array().unwrap().iter().find(|f| f["check"] == "gateway").unwrap();
        assert_eq!(gw_f["state"], "problem");
        assert!(gw_f["why"].as_str().unwrap().contains("upstream 429 insufficient quota"));
    }

    #[tokio::test]
    async fn cpu_seconds_validation_400_and_busy_409_exact_messages() {
        let (_g, _state, rt, app) = setup_isolated("cpu-params");
        for bad in ["4", "121", "0", "-5", "abc", "5.5", "%205"] {
            let r = call(&app, Method::GET, &format!("/v1/magpie/cpu?seconds={bad}"), loopback_peer(), None, None, &[]).await;
            assert_eq!(r.status, StatusCode::BAD_REQUEST, "seconds={bad} body={}", r.body);
            assert!(r.body["error"]["message"].as_str().unwrap().contains("seconds is a whole number from 5 to 120, not"));
        }

        // 模拟已在录制：CAS 失败 → 409 精确上游文案，且不等待
        rt.cpu_recording.store(true, Ordering::SeqCst);
        let r409 = call(&app, Method::GET, "/v1/magpie/cpu?seconds=5", loopback_peer(), None, None, &[]).await;
        assert_eq!(r409.status, StatusCode::CONFLICT);
        assert_eq!(r409.body["error"]["message"].as_str().unwrap(), CPU_BUSY_MSG);
        // 录制中时不重置别人的 flag
        assert!(rt.cpu_recording.load(Ordering::SeqCst));
        rt.cpu_recording.store(false, Ordering::SeqCst);
    }

    #[tokio::test]
    async fn cpu_real_5s_measurement_header_and_honest_non_pprof_body() {
        let (_g, _state, rt, app) = setup_isolated("cpu-real");
        // 后台起一个 5 秒内周期性忙转的任务，让进程 CPU 增量可观测 > 0（在 Windows GetProcessTimes 下）
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let worker = std::thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                let mut x: u64 = 0;
                for i in 0..200_000u64 {
                    x = x.wrapping_add(i * 3);
                }
                std::hint::black_box(x);
                std::thread::sleep(Duration::from_millis(5));
            }
        });

        let r = call(&app, Method::GET, "/v1/magpie/cpu?seconds=5", loopback_peer(), None, None, &[]).await;
        stop.store(true, Ordering::Relaxed);
        worker.join().unwrap();

        assert_eq!(r.status, StatusCode::OK, "body={}", r.body);
        assert_eq!(rt.cpu_recording.load(Ordering::SeqCst), false, "flag reset after recording completes");
        let h = r.headers.get(CPU_STATS_HEADER).expect("X-Magpie-CPU-Stats header set").to_str().unwrap().to_string();
        let hv: Value = serde_json::from_str(&h).unwrap();
        assert_eq!(hv["pid"], std::process::id());
        assert!((hv["seconds"].as_f64().unwrap() - 5.0).abs() < 0.6, "recorded seconds≈5: {hv}");
        assert_eq!(r.body["object"], "cpu_stats");
        assert!(r.body["profile"].is_null(), "never fabricate pprof bytes");
        assert_eq!(r.headers.get(header::CONTENT_TYPE).unwrap(), "application/json");
        #[cfg(windows)]
        {
            assert_eq!(hv["cpuKnown"], true, "Windows GetProcessTimes yields real CPUKnown=true");
        }
    }

    #[tokio::test]
    async fn heap_and_goroutines_headers_honest_fields_and_guards() {
        let (_g, _s, _rt, app) = setup_isolated("heap-gor");
        let h = call(&app, Method::GET, "/v1/magpie/heap", loopback_peer(), None, None, &[]).await;
        assert_eq!(h.status, StatusCode::OK);
        assert!(h.headers.get(HEAP_STATS_HEADER).is_some());
        assert_eq!(h.body["stats"]["heapAlloc"], Value::Null, "unreadable Go heap fields are null not fake 0");
        assert!(h.body["profile"].is_null());

        let g = call(&app, Method::GET, "/v1/magpie/goroutines", loopback_peer(), None, None, &[]).await;
        assert_eq!(g.status, StatusCode::OK);
        assert!(g.headers.get(GOROUTINE_STATS_HEADER).is_some());
        assert_eq!(g.body["stats"]["goroutines"], 0);

        let hb = call(&app, Method::GET, "/v1/magpie/heap", loopback_peer(), None, None, &[("sec-fetch-site", "cross-site")]).await;
        assert_eq!(hb.status, StatusCode::FORBIDDEN);
        assert!(hb.body["error"]["message"].as_str().unwrap().contains("magpie heap"));

        let gb = call(&app, Method::GET, "/v1/magpie/goroutines", loopback_peer(), None, None, &[("origin", "http://localhost")]).await;
        assert_eq!(gb.status, StatusCode::FORBIDDEN);
        assert!(gb.body["error"]["message"].as_str().unwrap().contains("goroutine dump"));
    }

    #[tokio::test]
    async fn trace_local_guard_held_guard_and_real_records_cursor_pagination() {
        let (_g, state, rt, app) = setup_isolated("trace");
        // 远端非本机 → 403 精确文案
        let lan: Option<SocketAddr> = Some("192.168.1.9:4000".parse().unwrap());
        let r0 = call(&app, Method::GET, "/v1/magpie/trace", lan, None, None, &[]).await;
        assert_eq!(r0.status, StatusCode::FORBIDDEN);
        assert!(r0.body["error"]["message"].as_str().unwrap().contains("told to this computer alone"));

        // 写入 5 条记录（含密钥样 session，验证落存储已哈希脱敏）
        for i in 0..5 {
            rt.record_trace(TraceRecord {
                id: 0,
                trace_id: format!("tr-{i}"),
                time_ms: 0,
                agent: "claude".to_string(),
                session: "sk-secret-session-token-123456".to_string(),
                model: "model-a".to_string(),
                provider: "p1".to_string(),
                route: "native-route-test".to_string(),
                status: Some(if i == 3 { 502 } else { 200 }),
                error: String::new(),
                ms: 12,
                done: true,
            });
        }
        {
            let g = rt.trace.lock().unwrap();
            let p = g.query(&TraceQuery { trace_id: None, route: None, status: None, error_only: false, from_ms: None, to_ms: None, limit: 50, cursor: None });
            assert!(p.records.iter().all(|r| !r.session.contains("sk-secret-session-token")), "session redacted in store");
        }

        let page1 = call(&app, Method::GET, "/v1/magpie/trace?route=native-route-test&limit=2", loopback_peer(), None, None, &[]).await;
        assert_eq!(page1.status, StatusCode::OK);
        assert_eq!(page1.body["object"], "trace");
        assert_eq!(page1.body["total_matched"], 5);
        let rows1 = page1.body["records"].as_array().unwrap();
        assert_eq!(rows1.len(), 2);
        assert_eq!(rows1[0]["route"], "native-route-test");
        let cursor1 = page1.body["next_cursor"].as_u64().unwrap();

        let page2 = call(&app, Method::GET, &format!("/v1/magpie/trace?route=native-route-test&limit=2&after={cursor1}"), loopback_peer(), None, None, &[]).await;
        assert_eq!(page2.status, StatusCode::OK);
        let rows2 = page2.body["records"].as_array().unwrap();
        assert_eq!(rows2.len(), 2);
        let ids1: Vec<i64> = rows1.iter().map(|r| r["id"].as_i64().unwrap()).collect();
        let ids2: Vec<i64> = rows2.iter().map(|r| r["id"].as_i64().unwrap()).collect();
        assert!(ids1.iter().all(|i| !ids2.contains(i)), "pages do not overlap");

        // 受限 Key → 403 heldRefused
        let (rec, plain) = state.keys.create("held-tr".to_string(), Region::Cn);
        let mut pol = rec.policy();
        pol.budget_usd_daily = Some(1.0);
        state.keys.update_policy(&rec.id, pol).unwrap();
        let rh = call(&app, Method::GET, "/v1/magpie/trace", loopback_peer(), Some(&plain), None, &[]).await;
        assert_eq!(rh.status, StatusCode::FORBIDDEN);
        assert_eq!(rh.body["error"]["code"], "gateway_key_held");
    }

    #[tokio::test]
    async fn restart_default_unsupported_exact_shape_limitreader_and_custom_hook() {
        let (_g, _state, rt, app) = setup_isolated("restart");
        // 默认无 restarter → 200 {"state":"unsupported","version":...}（omitempty 字段不出现）
        let r = call(&app, Method::POST, "/v1/magpie/restart", loopback_peer(), None, Some(b"{\"version\":\"9.9.9\"}".to_vec()), &[("content-type", "application/json")]).await;
        assert_eq!(r.status, StatusCode::OK, "body={}", r.body);
        assert_eq!(r.body["state"], "unsupported");
        assert_eq!(r.body["version"], env!("CARGO_PKG_VERSION"));
        assert!(r.body.get("handover").is_none() && r.body.get("using").is_none() && r.body.get("drain").is_none());

        // 坏 JSON 忽略错误仍 200 unsupported
        let bad = call(&app, Method::POST, "/v1/magpie/restart", loopback_peer(), None, Some(b"not-json{{".to_vec()), &[]).await;
        assert_eq!(bad.status, StatusCode::OK);
        assert_eq!(bad.body["state"], "unsupported");

        // restartRefused 精确文案：非本机 / 浏览器 / 非回环 Host
        let lan: Option<SocketAddr> = Some("10.1.1.8:5000".parse().unwrap());
        let rr = call(&app, Method::POST, "/v1/magpie/restart", lan, None, None, &[]).await;
        assert_eq!(rr.status, StatusCode::FORBIDDEN);
        assert_eq!(rr.body["error"]["message"].as_str().unwrap(), "magpie restarts to update only when a program on this computer asks, over loopback: run magpie update there");
        let rb = call(&app, Method::POST, "/v1/magpie/restart", loopback_peer(), None, None, &[("origin", "https://a.example")]).await;
        assert_eq!(rb.status, StatusCode::FORBIDDEN);
        assert_eq!(rb.body["error"]["message"].as_str().unwrap(), "magpie doesn't restart when a web page asks: run magpie update in a terminal");
        let rh = call(&app, Method::POST, "/v1/magpie/restart", loopback_peer(), None, None, &[("host", "magpie.lan:3425")]).await;
        assert_eq!(rh.status, StatusCode::FORBIDDEN);
        assert_eq!(rh.body["error"]["message"].as_str().unwrap(), "magpie restarts to update only on a call to localhost or a loopback address, not magpie.lan:3425: run magpie update");

        // 显式注入 restart_hook：可返回 restarting，version 被强制覆写为本程序版本（对齐上游 reply.Version = Version）
        let runtime_custom = Arc::new(DiagRuntime {
            trace: rt.trace.clone(),
            cpu_recording: rt.cpu_recording.clone(),
            sampler: Arc::new(OsProcessSampler),
            restart_handler: Some(Arc::new(|req: &RestartRequest| RestartReply {
                state: if req.force { "restarting".to_string() } else { "waiting".to_string() },
                version: "spoofed-version-should-be-overwritten".to_string(),
                handover: Some(true),
                using: None,
                forced: Some(req.force),
                drain: None,
            })),
            trace_wait_ms: 1000,
        });
        let custom_app = diag_router_with(_state.clone(), runtime_custom);
        let rc = call(&custom_app, Method::POST, "/v1/magpie/restart", loopback_peer(), None, Some(b"{\"version\":\"v2\",\"force\":true}".to_vec()), &[]).await;
        assert_eq!(rc.status, StatusCode::OK);
        assert_eq!(rc.body["state"], "restarting");
        assert_eq!(rc.body["forced"], true);
        assert_eq!(rc.body["version"], env!("CARGO_PKG_VERSION"));
    }

    #[tokio::test]
    async fn production_main_router_mounts_diag_and_real_concurrency_gate() {
        let _g = HomeEnvGuard::set(iso("prod-mount-diag"));
        let state = GatewayState::new(GatewayConfig::default());
        let app = crate::router(state);

        let d = call(&app, Method::GET, "/v1/magpie/doctor", loopback_peer(), None, None, &[]).await;
        assert_eq!(d.status, StatusCode::OK, "production /v1/magpie/doctor mounted: {}", d.body);
        assert_eq!(d.headers.get(DOCTOR_HEADER).unwrap(), "1");

        let r = call(&app, Method::POST, "/v1/magpie/restart", loopback_peer(), None, None, &[]).await;
        assert_eq!(r.status, StatusCode::OK);
        assert_eq!(r.body["state"], "unsupported");

        let t = call(&app, Method::GET, "/v1/magpie/trace", loopback_peer(), None, None, &[]).await;
        assert_eq!(t.status, StatusCode::OK);
        assert_eq!(t.body["object"], "trace");

        // COMP-17 生产 router 注入真实 ConcurrencyGate 后 /v1/magpie/concurrency 返回 200（不再是未注入 503）
        let c = call(&app, Method::GET, "/v1/magpie/concurrency", loopback_peer(), None, None, &[]).await;
        assert_eq!(c.status, StatusCode::OK, "production concurrency gate returns real 200: {}", c.body);
        assert_eq!(c.body["object"], "concurrency");
    }

    #[tokio::test]
    async fn doctor_dual_marker_headers_and_heap_real_rss_bytes() {
        let (_g, _state, _rt, app) = setup_isolated("rss-dual");
        let d = call(&app, Method::GET, "/v1/magpie/doctor", loopback_peer(), None, None, &[]).await;
        assert_eq!(d.status, StatusCode::OK);
        assert_eq!(d.headers.get("x-magpie-doctor").unwrap(), "1");
        assert_eq!(d.headers.get("x-buddy-switch-doctor").unwrap(), "1", "card acceptance requires X-Buddy-Switch-Doctor compat header");

        let d403 = call(&app, Method::GET, "/v1/magpie/doctor", loopback_peer(), None, None, &[("origin", "https://web.example")]).await;
        assert_eq!(d403.status, StatusCode::FORBIDDEN);
        assert_eq!(d403.headers.get("x-buddy-switch-doctor").unwrap(), "1");

        let h = call(&app, Method::GET, "/v1/magpie/heap", loopback_peer(), None, None, &[]).await;
        assert_eq!(h.status, StatusCode::OK);
        assert!(h.body["stats"]["heapAlloc"].is_null(), "Go heapAlloc stays null not fake");
        #[cfg(windows)]
        {
            let rss = h.body["rss_bytes"].as_u64().expect("rss_bytes u64 from GetProcessMemoryInfo");
            assert!(rss > 1_000_000, "real process working-set RSS should be > 1 MiB, got {rss}");
        }
    }
}

