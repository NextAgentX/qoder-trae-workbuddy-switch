//! COMP-26 · 本机诊断与 Rust 等价性能剖析核心（doctor 聚合、CPU/Heap 等价采集
//! 与统计头、restart 一次性交接、trace 查询）。
//!
//! 上游对齐（只读固定 SHA `1161d7fa` / `c4c6674d`）：
//! - Magpie `internal/gateway/doctor.go`（`DoctorPath` / `X-Magpie-Doctor` /
//!   `Finding` 状态机 ok/problem/unknown）；
//! - Magpie `internal/gateway/cpu.go` / `heap.go` / `goroutines.go`（`X-Magpie-*`
//!   统计头与 `CPUStats` / `HeapStats` / `GoroutineStats` 字段名）；
//! - Magpie `internal/gateway/restart.go`（`RestartReply` 状态机）与
//!   `internal/handoff/handoff.go`（`handover.json` 指针契约、2 分钟新鲜度）；
//! - Magpie `internal/gateway/trace.go`（路由追踪记录与 `after` 游标续翻）。
//!
//! 边界诚实声明：本模块只交付 core 纯逻辑 + 可注入采样器 trait；
//! **未在 gateway `lib.rs` 挂载 HTTP 端点，未接真实 re-exec 系统调用**。

pub mod access;
pub mod doctor;
pub mod handoff;
pub mod proc_sampler;
pub mod stats_header;
pub mod trace_store;

pub use access::{
    diagnose_profile_allowed, from_browser, is_local, is_loopback_host, restart_allowed,
    CallerContext,
};
pub use doctor::{
    better_state, state_of_can, worst_state, CheckSpec, DoctorAggregator, DoctorContext,
    DoctorReport, DOCTOR_HEADER, DOCTOR_HEADER_VALUE, Finding, FindingAccount, ReportSummary,
    STATE_OK, STATE_PROBLEM, STATE_UNKNOWN,
};
pub use handoff::{
    generate_key, HandoffError, HandoffStore, HandoffTicket, RestartReply, RestartRequest,
    STATE_CURRENT, STATE_RESTARTING, STATE_UNSUPPORTED, STATE_WAITING,
};
pub use proc_sampler::{
    diff, now_ms, ProcessSnapshot, ProcessSampler, RollingWindow, SampleDiff, SequenceSampler,
    StdProcessSampler, DiffError,
};
pub use stats_header::{
    cpu_stats_header, goroutine_stats_header, heap_stats_header, CpuStats, GoroutineStats,
    HeapStats, CPU_STATS_HEADER, GOROUTINE_STATS_HEADER, HEAP_STATS_HEADER,
};
pub use trace_store::{hash_tag, TracePage, TraceQuery, TraceRecord, TraceStore};
