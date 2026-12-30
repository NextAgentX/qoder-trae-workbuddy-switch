//! 诊断/剖析统计响应头构造器（Rust 等价上游 Magpie `internal/gateway/cpu.go` /
//! `heap.go` / `goroutines.go` 的 `CPUStats` / `HeapStats` / `GoroutineStats`
//! 与 `X-Magpie-*` 统计头）。
//!
//! 上游对齐（只读固定 SHA `1161d7fa`）：
//! - 头名：`X-Magpie-CPU-Stats`（`CPUStatsHeader`）、`X-Magpie-Heap-Stats`
//!   （`HeapStatsHeader`）、`X-Magpie-Goroutine-Stats`（`GoroutineStatsHeader`）；
//! - JSON 字段名逐一对齐：`cpuKnown / cpuTotal / numCPU / gomaxprocs`、
//!   `heapAlloc / heapInuse / heapIdle / heapReleased / heapSys / stackSys /
//!   sys / profTable / liveHeap / numGC`；
//! - 读不到的内存/线程数以 `None`（JSON `null`）诚实标注，不伪造 0。
//!
//! 本模块不绑定 HTTP server：构造器返回 `(头名, 头值 JSON 字符串)` 二元组，
//! 宿主层自行 `Header.Set`。

use serde::{Deserialize, Serialize};

use super::proc_sampler::SampleDiff;

/// `GET /v1/magpie/cpu` 统计头名（上游 `CPUStatsHeader`）。
pub const CPU_STATS_HEADER: &str = "X-Magpie-CPU-Stats";
/// `GET /v1/magpie/heap` 统计头名（上游 `HeapStatsHeader`）。
pub const HEAP_STATS_HEADER: &str = "X-Magpie-Heap-Stats";
/// `GET /v1/magpie/goroutines` 统计头名（上游 `GoroutineStatsHeader`）。
pub const GOROUTINE_STATS_HEADER: &str = "X-Magpie-Goroutine-Stats";

/// 序列化为 JSON 时的错误（只可能来自 `serde_json`）。
#[derive(Debug)]
pub struct HeaderError(pub serde_json::Error);

impl std::fmt::Display for HeaderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for HeaderError {}

/// CPU 剖析窗口统计（对齐上游 `CPUStats`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CpuStats {
    pub pid: i32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub program: String,
    pub version: String,
    /// 应用窗口或 magpie web 在服务本网关。
    pub window: bool,
    /// 进程已运行时长（Go duration 字符串，如 `12m3s`）。
    pub uptime: String,
    /// 本次剖析记录时长（秒）。
    pub seconds: f64,
    #[serde(rename = "cpuKnown")]
    pub cpu_known: bool,
    /// 窗口内使用的 CPU 秒数。
    pub cpu: f64,
    /// 进程启动以来累计 CPU 秒数。
    #[serde(rename = "cpuTotal")]
    pub cpu_total: f64,
    pub goroutines: i32,
    #[serde(rename = "numCPU")]
    pub num_cpu: i32,
    #[serde(rename = "gomaxprocs")]
    pub gomaxprocs: i32,
}

impl CpuStats {
    /// 由采样差值构造。`diff` 为 `None` 时 `cpuKnown: false`，CPU 字段记 0。
    pub fn from_diff(
        pid: i32,
        program: impl Into<String>,
        version: impl Into<String>,
        window: bool,
        uptime_secs: u64,
        seconds: f64,
        diff: Option<&SampleDiff>,
        goroutines: i32,
        num_cpu: i32,
        gomaxprocs: i32,
    ) -> Self {
        let (cpu_known, cpu, cpu_total) = match diff {
            Some(d) => (
                d.cpu_delta_ms.is_some(),
                d.cpu_delta_ms.map(|v| v as f64 / 1000.0).unwrap_or(0.0),
                d.cpu_total_delta_ms.map(|v| v as f64 / 1000.0).unwrap_or(0.0),
            ),
            None => (false, 0.0, 0.0),
        };
        Self {
            pid,
            program: program.into(),
            version: version.into(),
            window,
            uptime: uptime_from_secs(uptime_secs),
            seconds,
            cpu_known,
            cpu,
            cpu_total,
            goroutines,
            num_cpu,
            gomaxprocs,
        }
    }
}

/// 堆/内存统计（对齐上游 `HeapStats`）。读不到的字段为 `None`。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct HeapStats {
    pub pid: i32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub program: String,
    pub version: String,
    pub window: bool,
    pub uptime: String,
    #[serde(rename = "heapAlloc")]
    pub heap_alloc: Option<u64>,
    #[serde(rename = "heapInuse")]
    pub heap_inuse: Option<u64>,
    #[serde(rename = "heapIdle")]
    pub heap_idle: Option<u64>,
    #[serde(rename = "heapReleased")]
    pub heap_released: Option<u64>,
    #[serde(rename = "heapSys")]
    pub heap_sys: Option<u64>,
    #[serde(rename = "stackSys")]
    pub stack_sys: Option<u64>,
    pub sys: Option<u64>,
    /// 堆 profile 采样保留的栈表字节数（上游 `BuckHashSys`）。
    #[serde(rename = "profTable")]
    pub prof_table: Option<u64>,
    /// GC 后仍可达的堆字节数（上游 `LiveHeap`）。
    #[serde(rename = "liveHeap")]
    pub live_heap: Option<u64>,
    #[serde(rename = "numGC")]
    pub num_gc: Option<u32>,
    pub goroutines: i32,
}

/// goroutine 等价任务计数统计（对齐上游 `GoroutineStats`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GoroutineStats {
    pub pid: i32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub program: String,
    pub version: String,
    pub window: bool,
    pub uptime: String,
    pub goroutines: i32,
}

/// 把秒数格式化成 Go `time.Duration.String()` 风格的时长串。
pub fn uptime_from_secs(total_secs: u64) -> String {
    let hours = total_secs / 3600;
    let minutes = (total_secs % 3600) / 60;
    let seconds = total_secs % 60;
    if hours > 0 {
        format!("{hours}h{minutes}m{seconds}s")
    } else if minutes > 0 {
        format!("{minutes}m{seconds}s")
    } else {
        format!("{seconds}s")
    }
}

fn encode<T: Serialize>(stats: &T) -> Result<(String, String), HeaderError> {
    let value = serde_json::to_vec(stats).map_err(HeaderError)?;
    Ok((String::new(), String::from_utf8_lossy(&value).into_owned()))
}

/// 构造 CPU 统计头：`(X-Magpie-CPU-Stats, JSON)`。
pub fn cpu_stats_header(stats: &CpuStats) -> Result<(String, String), HeaderError> {
    let (_, value) = encode(stats)?;
    Ok((CPU_STATS_HEADER.to_string(), value))
}

/// 构造堆统计头：`(X-Magpie-Heap-Stats, JSON)`。
pub fn heap_stats_header(stats: &HeapStats) -> Result<(String, String), HeaderError> {
    let (_, value) = encode(stats)?;
    Ok((HEAP_STATS_HEADER.to_string(), value))
}

/// 构造 goroutine 统计头：`(X-Magpie-Goroutine-Stats, JSON)`。
pub fn goroutine_stats_header(stats: &GoroutineStats) -> Result<(String, String), HeaderError> {
    let (_, value) = encode(stats)?;
    Ok((GOROUTINE_STATS_HEADER.to_string(), value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_stats_json_field_names_match_upstream() {
        let s = CpuStats::from_diff(
            1234,
            "buddy-switch",
            "2026.12.1",
            false,
            3723,
            30.0,
            Some(&SampleDiff {
                interval_ms: 30000,
                reset: false,
                cpu_user_delta_ms: Some(9000),
                cpu_kernel_delta_ms: Some(1000),
                cpu_total_delta_ms: Some(10000),
                cpu_delta_ms: Some(10000),
                rss_delta_bytes: None,
                cpu_used_ratio: Some(0.333),
            }),
            16,
            8,
            8,
        );
        let v: serde_json::Value = serde_json::to_value(&s).unwrap();
        assert_eq!(v["cpuKnown"], true);
        assert_eq!(v["cpuTotal"], 10.0);
        assert_eq!(v["cpu"], 10.0);
        assert_eq!(v["numCPU"], 8);
        assert_eq!(v["gomaxprocs"], 8);
        assert_eq!(v["uptime"], "1h2m3s");
        assert_eq!(v["goroutines"], 16);
    }

    #[test]
    fn cpu_stats_without_diff_marks_unknown() {
        let s = CpuStats::from_diff(1, "", "v", false, 0, 1.0, None, 0, 4, 4);
        let v: serde_json::Value = serde_json::to_value(&s).unwrap();
        assert_eq!(v["cpuKnown"], false);
        assert_eq!(v["cpu"], 0.0);
        assert!(v.get("program").is_none());
    }

    #[test]
    fn heap_stats_json_field_names_match_upstream() {
        let h = HeapStats {
            pid: 1,
            program: "buddy-switch".to_string(),
            version: "v".to_string(),
            window: false,
            uptime: "3s".to_string(),
            heap_alloc: Some(1_000_000),
            heap_inuse: Some(900_000),
            heap_idle: Some(100_000),
            heap_released: Some(40_000),
            heap_sys: Some(2_000_000),
            stack_sys: Some(32_000),
            sys: Some(2_100_000),
            prof_table: Some(12_000),
            live_heap: Some(800_000),
            num_gc: Some(12),
            goroutines: 16,
        };
        let v: serde_json::Value = serde_json::to_value(&h).unwrap();
        assert_eq!(v["heapAlloc"], 1000000);
        assert_eq!(v["heapInuse"], 900000);
        assert_eq!(v["heapIdle"], 100000);
        assert_eq!(v["heapReleased"], 40000);
        assert_eq!(v["heapSys"], 2000000);
        assert_eq!(v["stackSys"], 32000);
        assert_eq!(v["profTable"], 12000);
        assert_eq!(v["liveHeap"], 800000);
        assert_eq!(v["numGC"], 12);
    }

    #[test]
    fn heap_stats_unavailable_fields_serialize_null() {
        let h = HeapStats::default();
        let v: serde_json::Value = serde_json::to_value(&h).unwrap();
        assert!(v["heapAlloc"].is_null());
        assert!(v["sys"].is_null());
        assert!(v["numGC"].is_null());
    }

    #[test]
    fn goroutine_stats_json_shape() {
        let g = GoroutineStats {
            pid: 2,
            program: String::new(),
            version: "v".to_string(),
            window: true,
            uptime: "1m0s".to_string(),
            goroutines: 32,
        };
        let v: serde_json::Value = serde_json::to_value(&g).unwrap();
        assert_eq!(v["goroutines"], 32);
        assert_eq!(v["uptime"], "1m0s");
        assert!(v.get("program").is_none());
    }

    #[test]
    fn header_names_match_upstream_constants() {
        assert_eq!(CPU_STATS_HEADER, "X-Magpie-CPU-Stats");
        assert_eq!(HEAP_STATS_HEADER, "X-Magpie-Heap-Stats");
        assert_eq!(GOROUTINE_STATS_HEADER, "X-Magpie-Goroutine-Stats");
    }

    #[test]
    fn cpu_header_builder_returns_name_and_json() {
        let s = CpuStats::from_diff(1, "p", "v", false, 5, 1.0, None, 0, 2, 2);
        let (name, value) = cpu_stats_header(&s).unwrap();
        assert_eq!(name, CPU_STATS_HEADER);
        let parsed: serde_json::Value = serde_json::from_str(&value).unwrap();
        assert_eq!(parsed["pid"], 1);
    }

    #[test]
    fn heap_and_goroutine_header_builders() {
        let h = HeapStats::default();
        let (n1, _) = heap_stats_header(&h).unwrap();
        assert_eq!(n1, HEAP_STATS_HEADER);
        let g = GoroutineStats {
            pid: 3,
            program: String::new(),
            version: "v".into(),
            window: false,
            uptime: "0s".into(),
            goroutines: 4,
        };
        let (n2, _) = goroutine_stats_header(&g).unwrap();
        assert_eq!(n2, GOROUTINE_STATS_HEADER);
    }

    #[test]
    fn uptime_formatter_hours_minutes_seconds() {
        assert_eq!(uptime_from_secs(0), "0s");
        assert_eq!(uptime_from_secs(45), "45s");
        assert_eq!(uptime_from_secs(83), "1m23s");
        assert_eq!(uptime_from_secs(3723), "1h2m3s");
    }
}
