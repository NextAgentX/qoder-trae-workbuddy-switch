//! 进程采样与差值引擎（Rust 等价上游 Magpie `internal/gateway/cpu.go` /
//! `heap.go` / `goroutines.go` 的进程指标采集，以及 `cpu_unix.go` /
//! `cpu_windows.go` 的 `processCPU` 用户/内核态 CPU 时间读数）。
//!
//! 上游对齐（只读固定 SHA `1161d7fa`）：
//! - CPU：`processCPU()` 返回进程自启动以来的用户+内核态时长（Windows
//!   `GetProcessTimes`，100ns tick）；`CPUStats.cpu` 为采样窗口内差值，
//!   `cpuTotal` 为累计值；两次采样间隔由调用方保证，间隔为 0 时不做除法；
//! - 内存：`HeapStats` 读 Go runtime `MemStats`（HeapAlloc / HeapInuse /
//!   HeapIdle / HeapReleased / HeapSys / StackSys / Sys / LiveHeap / NumGC），
//!   RSS 归因来自 `internal/ramuse`；
//! - 本 Rust 等价模型：无法用纯 std 读到的字段以 `None` 诚实标注
//!   （`known: false`），**不伪造 0**；宿主可注入 [`ProcessSampler`] 接
//!   Windows `GetProcessTimes` / 进程内存工作集等真实读数。
//!
//! 差值引擎：两次采样差值；间隔 ≤ 0 拒绝除零；PID 变化或计数器回绕
//! 自动重置基线并标 `reset: true`；滑动窗口给均值/峰值。

use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};

/// 自 UNIX 纪元起的当前毫秒数。
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 一次进程快照。读不到的指标为 `None`（不可用），不伪造 0。
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ProcessSnapshot {
    pub pid: u32,
    pub captured_at_ms: i64,
    /// 用户态 CPU 累计毫秒。
    pub cpu_user_ms: Option<u64>,
    /// 内核态 CPU 累计毫秒。
    pub cpu_kernel_ms: Option<u64>,
    /// CPU 累计总毫秒（用户+内核，平台直接给出时填充）。
    pub cpu_total_ms: Option<u64>,
    /// 驻留集字节数（RSS）。
    pub rss_bytes: Option<u64>,
    /// 堆分配字节数（等价 Go `HeapAlloc`）。
    pub heap_alloc_bytes: Option<u64>,
    /// 线程数（等价 Go `runtime.NumGoroutine` 的 tokio 任务/OS 线程计数位）。
    pub thread_count: Option<u32>,
    /// 句柄/打开描述符计数。
    pub handle_count: Option<u32>,
    /// 平台是否真的给出了 CPU 读数（上游 `CPUKnown` / `known && known2`）。
    pub known: bool,
}

impl ProcessSnapshot {
    /// 构造一个全字段不可用、仅 PID 与时间已知的快照（fail-closed 诚实默认）。
    pub fn unavailable(pid: u32, captured_at_ms: i64) -> Self {
        Self {
            pid,
            captured_at_ms,
            cpu_user_ms: None,
            cpu_kernel_ms: None,
            cpu_total_ms: None,
            rss_bytes: None,
            heap_alloc_bytes: None,
            thread_count: None,
            handle_count: None,
            known: false,
        }
    }
}

/// 采样器注入点：宿主层可接真实进程 API；测试用序列回放 mock。
pub trait ProcessSampler: Send + Sync {
    fn sample(&self) -> ProcessSnapshot;
}

/// 纯 std 默认采样器：仅 PID 与时间可用，其余指标诚实标注不可用。
pub struct StdProcessSampler;

impl ProcessSampler for StdProcessSampler {
    fn sample(&self) -> ProcessSnapshot {
        ProcessSnapshot::unavailable(std::process::id(), now_ms())
    }
}

/// 差值错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffError {
    /// 采样间隔为 0 或负值，拒绝除零。
    IntervalNonPositive { interval_ms: i64 },
}

impl std::fmt::Display for DiffError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiffError::IntervalNonPositive { interval_ms } => {
                write!(f, "sample interval {interval_ms} ms is not positive; refuse to divide")
            }
        }
    }
}

impl std::error::Error for DiffError {}

/// 两次采样的差值结果。
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SampleDiff {
    pub interval_ms: i64,
    /// PID 变化或某计数器回绕导致基线重置。
    pub reset: bool,
    pub cpu_user_delta_ms: Option<u64>,
    pub cpu_kernel_delta_ms: Option<u64>,
    pub cpu_total_delta_ms: Option<u64>,
    pub cpu_delta_ms: Option<u64>,
    pub rss_delta_bytes: Option<i64>,
    /// 占一个核的利用率（CPU 毫秒差值 / 间隔毫秒）；不可用时为 `None`。
    pub cpu_used_ratio: Option<f64>,
}

fn counter_delta(prev: Option<u64>, now: Option<u64>, reset: &mut bool) -> Option<u64> {
    match (prev, now) {
        (Some(p), Some(n)) => {
            if n < p {
                // 计数器回绕或进程重启：该字段基线重置。
                *reset = true;
                None
            } else {
                Some(n - p)
            }
        }
        _ => None,
    }
}

/// 计算两次采样差值。`num_cpus` 预留（按单核利用率口径，不除以核数）。
pub fn diff(
    prev: &ProcessSnapshot,
    now: &ProcessSnapshot,
    num_cpus: u32,
) -> Result<SampleDiff, DiffError> {
    let interval_ms = now.captured_at_ms - prev.captured_at_ms;
    if interval_ms <= 0 {
        return Err(DiffError::IntervalNonPositive { interval_ms });
    }

    let mut reset = prev.pid != now.pid;

    let cpu_user_delta_ms = counter_delta(prev.cpu_user_ms, now.cpu_user_ms, &mut reset);
    let cpu_kernel_delta_ms = counter_delta(prev.cpu_kernel_ms, now.cpu_kernel_ms, &mut reset);
    let cpu_total_delta_ms = counter_delta(prev.cpu_total_ms, now.cpu_total_ms, &mut reset);

    let cpu_delta_ms = match (cpu_user_delta_ms, cpu_kernel_delta_ms) {
        (Some(u), Some(k)) => Some(u + k),
        (Some(u), None) => Some(u),
        (None, Some(k)) => Some(k),
        _ => cpu_total_delta_ms,
    };

    let rss_delta_bytes = match (prev.rss_bytes, now.rss_bytes) {
        (Some(p), Some(n)) => Some(n as i64 - p as i64),
        _ => None,
    };

    let cpu_used_ratio = cpu_delta_ms.map(|d| {
        let ratio = d as f64 / interval_ms as f64;
        // 理论上不应超过核数；掐到 [0, num_cpus] 防毛刺。
        ratio.clamp(0.0, num_cpus.max(1) as f64)
    });

    Ok(SampleDiff {
        interval_ms,
        reset,
        cpu_user_delta_ms,
        cpu_kernel_delta_ms,
        cpu_total_delta_ms,
        cpu_delta_ms,
        rss_delta_bytes,
        cpu_used_ratio,
    })
}

/// 滑动窗口：保留最近 `capacity` 个采样值，给均值/峰值/最新值。
pub struct RollingWindow {
    capacity: usize,
    values: VecDeque<f64>,
    peak: f64,
}

impl RollingWindow {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            values: VecDeque::with_capacity(capacity.max(1)),
            peak: f64::NAN,
        }
    }

    /// 追加一个样本；超出容量淘汰最旧值。
    pub fn push(&mut self, value: f64) {
        if self.values.len() >= self.capacity {
            self.values.pop_front();
        }
        self.values.push_back(value);
        self.peak = self
            .values
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn latest(&self) -> Option<f64> {
        self.values.back().copied()
    }

    /// 窗口均值；空窗口为 `None`。
    pub fn mean(&self) -> Option<f64> {
        if self.values.is_empty() {
            return None;
        }
        let sum: f64 = self.values.iter().sum();
        Some(sum / self.values.len() as f64)
    }

    /// 窗口峰值；空窗口为 `None`。
    pub fn peak(&self) -> Option<f64> {
        if self.values.is_empty() {
            return None;
        }
        Some(self.peak)
    }

    pub fn clear(&mut self) {
        self.values.clear();
        self.peak = f64::NAN;
    }
}

/// 测试用序列回放采样器：按预设快照依次返回，耗尽后重复最后一条。
pub struct SequenceSampler {
    snapshots: Vec<ProcessSnapshot>,
    cursor: AtomicUsize,
}

impl SequenceSampler {
    pub fn new(snapshots: Vec<ProcessSnapshot>) -> Self {
        Self {
            snapshots,
            cursor: AtomicUsize::new(0),
        }
    }
}

impl ProcessSampler for SequenceSampler {
    fn sample(&self) -> ProcessSnapshot {
        let idx = self.cursor.fetch_add(1, Ordering::Relaxed);
        self.snapshots
            .get(idx)
            .cloned()
            .unwrap_or_else(|| self.snapshots.last().cloned().unwrap())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(pid: u32, at_ms: i64, cpu_total: Option<u64>, rss: Option<u64>) -> ProcessSnapshot {
        ProcessSnapshot {
            pid,
            captured_at_ms: at_ms,
            cpu_user_ms: None,
            cpu_kernel_ms: None,
            cpu_total_ms: cpu_total,
            rss_bytes: rss,
            heap_alloc_bytes: None,
            thread_count: None,
            handle_count: None,
            known: cpu_total.is_some(),
        }
    }

    #[test]
    fn unavailable_snapshot_has_no_fake_zero() {
        let s = ProcessSnapshot::unavailable(7, 1000);
        assert_eq!(s.pid, 7);
        assert!(!s.known);
        assert!(s.cpu_total_ms.is_none());
        assert!(s.rss_bytes.is_none());
    }

    #[test]
    fn diff_normal_cpu_and_rss_delta() {
        let prev = snap(7, 1000, Some(10000), Some(4000000));
        let now = snap(7, 4000, Some(13000), Some(4200000));
        let d = diff(&prev, &now, 8).unwrap();
        assert_eq!(d.interval_ms, 3000);
        assert!(!d.reset);
        assert_eq!(d.cpu_total_delta_ms, Some(3000));
        assert_eq!(d.rss_delta_bytes, Some(200000));
        assert_eq!(d.cpu_used_ratio, Some(1.0));
    }

    #[test]
    fn diff_interval_zero_is_rejected() {
        let prev = snap(7, 1000, Some(1000), None);
        let now = snap(7, 1000, Some(2000), None);
        let err = diff(&prev, &now, 8).unwrap_err();
        assert!(matches!(err, DiffError::IntervalNonPositive { interval_ms: 0 }));
    }

    #[test]
    fn diff_negative_interval_is_rejected() {
        let prev = snap(7, 5000, Some(1000), None);
        let now = snap(7, 2000, Some(2000), None);
        assert!(matches!(
            diff(&prev, &now, 8).unwrap_err(),
            DiffError::IntervalNonPositive { .. }
        ));
    }

    #[test]
    fn diff_pid_change_marks_reset_and_drops_delta() {
        let prev = snap(7, 1000, Some(10000), None);
        let now = snap(9, 4000, Some(500), None);
        let d = diff(&prev, &now, 8).unwrap();
        assert!(d.reset);
        assert_eq!(d.cpu_total_delta_ms, None);
    }

    #[test]
    fn diff_counter_rewind_marks_reset() {
        let prev = snap(7, 1000, Some(9000), None);
        let now = snap(7, 4000, Some(7000), None);
        let d = diff(&prev, &now, 8).unwrap();
        assert!(d.reset);
        assert_eq!(d.cpu_total_delta_ms, None);
    }

    #[test]
    fn diff_missing_field_stays_none() {
        let prev = snap(7, 1000, None, Some(100));
        let now = snap(7, 4000, Some(2000), Some(120));
        let d = diff(&prev, &now, 8).unwrap();
        assert!(d.cpu_total_delta_ms.is_none());
        assert_eq!(d.rss_delta_bytes, Some(20));
    }

    #[test]
    fn window_mean_peak_and_eviction() {
        let mut w = RollingWindow::new(3);
        assert!(w.mean().is_none());
        w.push(1.0);
        w.push(3.0);
        w.push(5.0);
        assert_eq!(w.mean(), Some(3.0));
        assert_eq!(w.peak(), Some(5.0));
        w.push(2.0); // 淘汰 1.0，窗口为 3.0 / 5.0 / 2.0
        assert_eq!(w.len(), 3);
        assert!((w.mean().unwrap() - 10.0 / 3.0).abs() < 1e-9);
        assert_eq!(w.peak(), Some(5.0));
        assert_eq!(w.latest(), Some(2.0));
    }

    #[test]
    fn window_clear_resets() {
        let mut w = RollingWindow::new(2);
        w.push(4.0);
        w.clear();
        assert!(w.is_empty());
        assert!(w.mean().is_none());
        assert!(w.peak().is_none());
    }

    #[test]
    fn sequence_sampler_replays_then_repeats_last() {
        let s = SequenceSampler::new(vec![
            snap(7, 1, Some(100), None),
            snap(7, 2, Some(160), None),
        ]);
        let a = s.sample();
        let b = s.sample();
        let c = s.sample();
        assert_eq!(a.cpu_total_ms, Some(100));
        assert_eq!(b.cpu_total_ms, Some(160));
        assert_eq!(c.cpu_total_ms, Some(160));
    }

    #[test]
    fn std_sampler_reports_honest_unavailable() {
        let s = StdProcessSampler.sample();
        assert!(!s.known);
        assert!(s.cpu_total_ms.is_none());
        assert!(s.thread_count.is_none());
    }

    #[test]
    fn ratio_clamped_to_core_count() {
        let prev = snap(7, 0, Some(0), None);
        let now = snap(7, 1000, Some(5000), None);
        let d = diff(&prev, &now, 2).unwrap();
        assert_eq!(d.cpu_used_ratio, Some(2.0));
    }
}
