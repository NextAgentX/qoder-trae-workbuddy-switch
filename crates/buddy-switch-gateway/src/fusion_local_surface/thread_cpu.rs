//! 真实逐线程 OS CPU 时间采样器（为 `/v1/magpie/cpu?format=pprof|flamegraph` 提供真实样本桶）。
//!
//! 实现方式（Windows，无新增 crate 依赖，直接 kernel32 FFI）：
//! - 按 `tick_period`（默认 100ms）周期通过 `CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD)`
//!   枚举本进程全部真实线程，并对每个线程调用 `GetThreadTimes` 读取 `(kernel + user)` 累计 CPU
//!   时间（单位 100ns），计算相邻两次采样之间**每条线程的真实 CPU 时间差分**；
//! - 每个非零差分窗口计入该线程的 `active_ticks`（命中采样点数）与 `cpu_100ns_sum`
//!   （累计真实 CPU 时间），最终桶 `sample_count = active_ticks`、`cpu_nanos = cpu_100ns_sum * 100`；
//! - 采样结束后对已存活线程通过 `GetThreadDescription`（动态 `GetProcAddress` 解析，兼容老系统）
//!   读取**操作系统真实线程名**（Rust `thread::Builder::name` 在 Windows 上经 `SetThreadDescription` 写入），
//!   帧名取 `<真实线程名或 thread-<tid>> [tid=<tid>]`。
//!
//! 诚实边界：这是**逐线程级 CPU 归因采样**（真实 OS 线程 CPU 时间差分 + 真实线程名），
//! 不是函数级指令指针调用栈展开（后者需 dbghelp `StackWalk64` / ETW，网关未引入）。

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::pprof_wire::ContextSampleBucket;

/// 一次采样窗口的汇总结果。
#[derive(Debug, Clone)]
pub struct ThreadSampleSummary {
    pub buckets: Vec<ContextSampleBucket>,
    pub total_ticks: u64,
    pub threads_observed: usize,
    pub sampler_backend: &'static str,
}

/// 对当前进程做一段时长的逐线程真实 CPU 采样（阻塞式，调用方应放进 `spawn_blocking`）。
pub fn sample_process_thread_cpu(duration: Duration, tick_period: Duration) -> ThreadSampleSummary {
    #[cfg(windows)]
    {
        imp::sample_windows(duration, tick_period)
    }
    #[cfg(not(windows))]
    {
        let _ = (duration, tick_period);
        ThreadSampleSummary {
            buckets: Vec::new(),
            total_ticks: 0,
            threads_observed: 0,
            sampler_backend: "unsupported-os-no-thread-times",
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::c_void;
    use std::sync::OnceLock;

    const TH32CS_SNAPTHREAD: u32 = 0x0000_0004;
    const THREAD_QUERY_LIMITED_INFORMATION: u32 = 0x0800;
    const THREAD_QUERY_INFORMATION: u32 = 0x0040;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FileTime {
        dw_low: u32,
        dw_high: u32,
    }

    #[repr(C)]
    struct ThreadEntry32 {
        dw_size: u32,
        cnt_usage: u32,
        th32_thread_id: u32,
        th32_owner_process_id: u32,
        tp_base_pri: i32,
        tp_delta_pri: i32,
        dw_flags: u32,
    }

    const _: () = assert!(std::mem::size_of::<ThreadEntry32>() == 28);
    const _: () = assert!(std::mem::size_of::<FileTime>() == 8);

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcessId() -> u32;
        fn GetCurrentThreadId() -> u32;
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> *mut c_void;
        fn Thread32First(h_snapshot: *mut c_void, lp_te: *mut ThreadEntry32) -> i32;
        fn Thread32Next(h_snapshot: *mut c_void, lp_te: *mut ThreadEntry32) -> i32;
        fn OpenThread(dw_desired_access: u32, b_inherit_handle: i32, dw_thread_id: u32) -> *mut c_void;
        fn CloseHandle(h_object: *mut c_void) -> i32;
        fn GetThreadTimes(
            h_thread: *mut c_void,
            lp_creation_time: *mut FileTime,
            lp_exit_time: *mut FileTime,
            lp_kernel_time: *mut FileTime,
            lp_user_time: *mut FileTime,
        ) -> i32;
        fn GetModuleHandleA(lp_module_name: *const u8) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *mut c_void;
        fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
    }

    struct RealHandle(*mut c_void);
    impl Drop for RealHandle {
        fn drop(&mut self) {
            unsafe {
                if !self.0.is_null() && self.0 as isize != -1 {
                    CloseHandle(self.0);
                }
            }
        }
    }

    fn open_thread(tid: u32) -> Option<RealHandle> {
        unsafe {
            let mut h = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, tid);
            if h.is_null() {
                h = OpenThread(THREAD_QUERY_INFORMATION, 0, tid);
            }
            if h.is_null() {
                None
            } else {
                Some(RealHandle(h))
            }
        }
    }

    fn ft_to_100ns(ft: &FileTime) -> u64 {
        ((ft.dw_high as u64) << 32) | (ft.dw_low as u64)
    }

    fn thread_cpu_100ns_from_handle(h: *mut c_void) -> Option<u64> {
        unsafe {
            let mut c = FileTime::default();
            let mut e = FileTime::default();
            let mut k = FileTime::default();
            let mut u = FileTime::default();
            if GetThreadTimes(h, &mut c, &mut e, &mut k, &mut u) != 0 {
                Some(ft_to_100ns(&k).saturating_add(ft_to_100ns(&u)))
            } else {
                None
            }
        }
    }

    fn thread_cpu_100ns_by_tid(tid: u32) -> Option<u64> {
        let h = open_thread(tid)?;
        thread_cpu_100ns_from_handle(h.0)
    }

    /// 快照当前进程所有线程的累计 CPU（100ns）：`tid -> (cpu_100ns, base_pri)`。
    fn snapshot_threads() -> HashMap<u32, (u64, i32)> {
        let mut out = HashMap::new();
        let pid = unsafe { GetCurrentProcessId() };
        unsafe {
            let raw = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if raw.is_null() || raw as isize == -1 {
                return out;
            }
            let snap = RealHandle(raw);
            let mut te = ThreadEntry32 {
                dw_size: std::mem::size_of::<ThreadEntry32>() as u32,
                cnt_usage: 0,
                th32_thread_id: 0,
                th32_owner_process_id: 0,
                tp_base_pri: 0,
                tp_delta_pri: 0,
                dw_flags: 0,
            };
            let mut ok = Thread32First(snap.0, &mut te);
            while ok != 0 {
                if te.th32_owner_process_id == pid && te.th32_thread_id != 0 {
                    if let Some(h) = open_thread(te.th32_thread_id) {
                        if let Some(cpu) = thread_cpu_100ns_from_handle(h.0) {
                            out.insert(te.th32_thread_id, (cpu, te.tp_base_pri));
                        }
                    }
                }
                ok = Thread32Next(snap.0, &mut te);
            }
        }
        out
    }

    fn thread_os_label(tid: u32) -> String {
        type GetThreadDescriptionFn =
            unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> i32;
        static PROC: OnceLock<Option<usize>> = OnceLock::new();

        if let Some(h) = open_thread(tid) {
            let proc_addr: Option<usize> = *PROC
                .get_or_init(|| unsafe {
                    let module = GetModuleHandleA(b"kernel32.dll\0".as_ptr());
                    if module.is_null() {
                        return None;
                    }
                    let p = GetProcAddress(module, b"GetThreadDescription\0".as_ptr());
                    if p.is_null() {
                        None
                    } else {
                        Some(p as usize)
                    }
                });
            if let Some(addr) = proc_addr {
                let f: GetThreadDescriptionFn = unsafe { std::mem::transmute(addr) };
                unsafe {
                    let mut ptr: *mut u16 = std::ptr::null_mut();
                    let hr = f(h.0, &mut ptr);
                    if hr >= 0 && !ptr.is_null() {
                        let mut units = Vec::new();
                        let mut i = 0usize;
                        while i < 256 {
                            let u = *ptr.add(i);
                            if u == 0 {
                                break;
                            }
                            units.push(u);
                            i += 1;
                        }
                        LocalFree(ptr as *mut c_void);
                        let name: String = std::char::decode_utf16(units)
                            .filter_map(Result::ok)
                            .collect();
                        let trimmed = name.trim();
                        if !trimmed.is_empty() {
                            let capped: String = trimmed.chars().take(80).collect();
                            return capped.replace([';', ' ', '\t'], "_");
                        }
                    }
                }
            }
        }
        format!("thread-{tid}")
    }

    pub fn sample_windows(duration: Duration, tick_period: Duration) -> ThreadSampleSummary {
        let tick = if tick_period < Duration::from_millis(20) {
            Duration::from_millis(20)
        } else {
            tick_period
        };
        let sampler_tid = unsafe { GetCurrentThreadId() };
        let sampler_start_100ns = thread_cpu_100ns_by_tid(sampler_tid).unwrap_or(0);
        let start = Instant::now();
        let end = start + duration;

        let mut prev = snapshot_threads();
        let mut seen_threads: HashMap<u32, ()> = prev.keys().map(|k| (*k, ())).collect();
        // tid -> (active_ticks, cpu_100ns_sum)
        let mut agg: HashMap<u32, (u64, u64)> = HashMap::new();
        let mut total_ticks: u64 = 0;
        while Instant::now() < end {
            let cur = snapshot_threads();
            for (tid, &(cur_cpu, _)) in &cur {
                seen_threads.insert(*tid, ());
                if let Some(&(prev_cpu, _)) = prev.get(tid) {
                    if cur_cpu > prev_cpu {
                        let d = cur_cpu - prev_cpu;
                        let entry = agg.entry(*tid).or_insert((0, 0));
                        entry.0 = entry.0.saturating_add(1);
                        entry.1 = entry.1.saturating_add(d);
                    }
                }
            }
            prev = cur;
            total_ticks = total_ticks.saturating_add(1);
            let remain = end.saturating_duration_since(Instant::now());
            if remain.is_zero() {
                break;
            }
            std::thread::sleep(tick.min(remain));
        }

        let sampler_end_100ns = thread_cpu_100ns_by_tid(sampler_tid).unwrap_or(sampler_start_100ns);

        let mut buckets: Vec<ContextSampleBucket> = agg
            .into_iter()
            .filter(|(_, v)| v.0 > 0 && v.1 > 0)
            .map(|(tid, (ticks, sum_100ns))| {
                let label = thread_os_label(tid);
                ContextSampleBucket {
                    stack: vec![format!("{label} [tid={tid}]")],
                    sample_count: ticks,
                    cpu_nanos: sum_100ns.saturating_mul(100),
                    thread_id: Some(tid),
                }
            })
            .collect();
        buckets.sort_by(|a, b| b.cpu_nanos.cmp(&a.cpu_nanos).then(a.thread_id.cmp(&b.thread_id)));

        if buckets.is_empty() {
            // 完全空闲回退：用采样器线程自身的真实窗口 CPU 时间增量做一次聚合样本，绝不编造数值。
            let real_delta_ns = sampler_end_100ns
                .saturating_sub(sampler_start_100ns)
                .saturating_mul(100);
            if real_delta_ns > 0 {
                buckets.push(ContextSampleBucket {
                    stack: vec![format!("sampler-thread-{sampler_tid} (window aggregate)")],
                    sample_count: 1,
                    cpu_nanos: real_delta_ns,
                    thread_id: Some(sampler_tid),
                });
            }
        }

        ThreadSampleSummary {
            buckets,
            total_ticks,
            threads_observed: seen_threads.len(),
            sampler_backend: "win32-getthreadtimes-100ms",
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    #[test]
    fn real_thread_times_sampling_finds_named_busy_threads_and_encodes_valid_pprof_and_flamegraph() {
        let stop = Arc::new(AtomicBool::new(false));
        let mut handles = Vec::new();
        for name in ["wbs-cpuprof-probe-alpha", "wbs-cpuprof-probe-beta"] {
            let flag = stop.clone();
            let h = std::thread::Builder::new()
                .name(name.to_string())
                .spawn(move || {
                    let mut counter: u64 = 0;
                    while !flag.load(Ordering::Relaxed) {
                        counter = counter.wrapping_add(1);
                        std::hint::spin_loop();
                    }
                    assert!(counter > 0);
                })
                .expect("spawn busy probe thread");
            handles.push(h);
        }

        // 让工作线程先进入循环
        std::thread::sleep(Duration::from_millis(80));
        let summary = sample_process_thread_cpu(Duration::from_millis(1800), Duration::from_millis(100));

        stop.store(true, Ordering::Relaxed);
        for h in handles {
            h.join().expect("join probe");
        }

        assert_eq!(summary.sampler_backend, "win32-getthreadtimes-100ms");
        assert!(summary.total_ticks >= 2, "total_ticks={}", summary.total_ticks);
        assert!(summary.buckets.len() >= 2, "应至少命中多个真实线程桶：{summary:?}");
        assert!(
            summary.buckets.iter().all(|b| b.sample_count > 0 && b.cpu_nanos > 0),
            "所有桶 sample_count 与 cpu_nanos 必须为正：{summary:?}"
        );
        assert!(
            summary.buckets.iter().any(|b| b.stack.iter().any(|f| f.contains("wbs-cpuprof-probe-alpha"))),
            "必须命中已知命名忙碌线程 alpha：{summary:?}"
        );
        assert!(
            summary.buckets.iter().any(|b| b.stack.iter().any(|f| f.contains("wbs-cpuprof-probe-beta"))),
            "必须命中已知命名忙碌线程 beta：{summary:?}"
        );
        let alpha_tids: std::collections::HashSet<Option<u32>> = summary.buckets.iter()
            .filter(|b| b.stack.iter().any(|f| f.contains("wbs-cpuprof-probe-alpha")))
            .map(|b| b.thread_id).collect();
        let beta_tids: std::collections::HashSet<Option<u32>> = summary.buckets.iter()
            .filter(|b| b.stack.iter().any(|f| f.contains("wbs-cpuprof-probe-beta")))
            .map(|b| b.thread_id).collect();
        assert!(alpha_tids.is_disjoint(&beta_tids), "alpha 与 beta 必须是各自独立线程桶，不可合并");

        // 编码 → 独立严格 wire 校验器回读
        let gz = crate::fusion_local_surface::pprof_wire::encode_cpu_profile_gz(
            "buddy-switch-test",
            1_700_000_000_000_000_000,
            1_800_000_000,
            100_000_000,
            &summary.buckets,
        )
        .expect("encode_cpu_profile_gz ok");
        let info = crate::fusion_local_surface::pprof_wire::inspect_pprof_gzip(&gz)
            .expect("inspect_pprof_gzip ok");
        let expected_count: i64 = summary.buckets.iter().map(|b| b.sample_count as i64).sum();
        let expected_ns: i64 = summary.buckets.iter().map(|b| b.cpu_nanos as i64).sum();
        assert_eq!(info.sum_count_value, expected_count);
        assert_eq!(info.sum_ns_value, expected_ns);
        assert!(info.thread_labels_present, "真实 thread_id 必须写入 pprof label");
        assert!(info.string_table.iter().any(|s| s.contains("wbs-cpuprof-probe-alpha")));

        // flamegraph collapsed 编码与解析
        let fg = crate::fusion_local_surface::pprof_wire::encode_flamegraph_collapsed(&summary.buckets)
            .expect("encode_flamegraph_collapsed ok");
        let parsed = crate::fusion_local_surface::pprof_wire::parse_flamegraph_collapsed(&fg)
            .expect("parse_flamegraph_collapsed ok");
        assert!(parsed.iter().any(|(s, c)| *c > 0 && s.iter().any(|f| f.contains("wbs-cpuprof-probe-alpha"))));
    }
}
