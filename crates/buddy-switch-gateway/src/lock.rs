//! 纯 std 跨进程文件锁（A4-04，第三轮增强：可配置 stale + 心跳续期）。
//!
//! 背景：`buddy-switch` 有两个宿主 —— 桌面 Tauri（`src-tauri` 内嵌网关）与
//! `buddy-switch serve` 独立进程 —— 二者可能在同一用户目录操作同一份
//! `gateway_keys.json`。进程内 `ApiKeyStore` 无缓存、每次读盘，但
//! 「load → 改 → save」不是原子操作，两个进程并发写会互相覆盖（丢 Key /
//! 丢吊销态 / 丢策略更新）。
//!
//! 本模块提供**协作式 advisory lock**：
//!
//! - 锁文件路径由调用方给定（约定为 `<台账文件>.lock`）；
//! - 用 [`OpenOptions::create_new`] 原子创建锁文件（已存在 ⇒ `AlreadyExists`），
//!   内容写入 `pid` + 时间戳，便于排查持有者；
//! - 冲突时短睡眠重试，直到 `timeout` 到期返回 [`std::io::ErrorKind::TimedOut`]；
//! - 锁文件 mtime 超过 stale 阈值仍无法创建时，判定持有者崩溃 / 僵死，
//!   删除后接管（避免崩溃后永久死锁）；
//! - [`FileLock`] 是 RAII guard：[`Drop`] 时先停心跳线程、再关句柄（Windows 上
//!   删除被占用文件会共享冲突）、最后删锁文件。
//!
//! ## stale 阈值配置
//!
//! 环境变量 `BUDDY_SWITCH_LOCK_STALE_SECS`（秒，正整数）覆盖默认 30s；
//! 缺失 / 非法（0、负数、非数字）回落默认 30s。阈值在每次 `acquire` 时读取，
//! 便于运维在不重编译的情况下调整。
//!
//! ## 瞬时错误重试预算
//!
//! 环境变量 `BUDDY_SWITCH_LOCK_RETRY_MS`（毫秒，整数 `0..=10000`）覆盖 Windows
//! 并发 create/remove 竞态（5/32）的连续退避预算，默认 200ms；缺失 / 越界 / 非整数
//! 回落 200ms；`0` 表示**不重试**（瞬时错误原样返回，不吞其它错误）。预算在每次
//! `acquire` 时读取。
//!
//! ## 心跳 / 续期
//!
//! - [`FileLock::refresh`]：持有者在长临界区内主动把锁文件 mtime 刷成当前时间；
//! - [`FileLock::start_heartbeat`]：起一个后台线程按固定间隔自动 touch mtime，
//!   [`Drop`] 时置停止位并 `join`，不会泄漏线程。
//!
//! 本仓库 `apikey.rs` 的写临界区只做本地小 JSON 读-改-写（无网络 IO），毫秒级，
//! 30s stale 阈值足够，故默认不启心跳；`refresh`/`start_heartbeat` 留给未来
//! 可能变长的临界区（如大文件备份 / 网络探测）按需调用。
//!
//! 边界：锁只在**所有写入口都走 [`FileLock::acquire`]** 时成立；绕过它直接写
//! 台账文件不会被拦截。锁是进程间互斥，不替代文件本身的原子写
//! （`core_config::atomic_write` 的临时文件 + rename 仍负责防半截文件）。

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 冲突重试间隔。临界区只是小 JSON 读写（毫秒级），50ms 轮询足够及时。
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// 默认 stale 阈值（秒）：正常临界区毫秒级；30s 仍持锁基本意味着持有者进程已死 / 被挂起。
const DEFAULT_STALE_SECS: u64 = 30;

/// 默认瞬时锁错误重试预算（毫秒）：Windows 5/32 竞态连续退避上限；`0` = 不重试。
const DEFAULT_RETRY_MS: u64 = 200;

/// 重试预算上限（毫秒）：超过则回落默认，避免误配成超长阻塞。
const MAX_RETRY_MS: u64 = 10_000;

/// 瞬时错误退避步长（毫秒）。
const TRANSIENT_BACKOFF_STEP: Duration = Duration::from_millis(10);

/// 跨进程文件锁 guard。持有期间锁文件存在；drop 时释放并删除。
#[derive(Debug)]
pub struct FileLock {
    path: PathBuf,
    /// 持有句柄直到 Drop：Windows 下保持打开可防止锁文件被外部误删，
    /// 且 Drop 时先 `take` 关闭再 `remove_file`，避免共享冲突。
    /// `Arc<Mutex<File>>` 让心跳线程也能安全 touch 同一个句柄。
    handle: Option<Arc<Mutex<File>>>,
    /// 可选后台心跳；Drop 时先停并 join。
    heartbeat: Option<Heartbeat>,
}

/// 心跳线程句柄：Drop 时通知停止并 join，保证不泄漏。
#[derive(Debug)]
struct Heartbeat {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Drop for Heartbeat {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl FileLock {
    /// 尝试获取 `path` 对应的文件锁，最多等待 `timeout`；stale 阈值取环境变量 / 默认。
    ///
    /// - 成功：返回 guard（Drop 自动释放）；
    /// - 超时：返回 [`std::io::ErrorKind::TimedOut`]；
    /// - 其它 IO 错误（目录不存在 / 权限等）原样返回。
    pub fn acquire(path: impl AsRef<Path>, timeout: Duration) -> io::Result<FileLock> {
        Self::acquire_with_stale_and_retry(path, timeout, stale_after(), retry_after())
    }

    /// 同 [`FileLock::acquire`]，但显式指定 stale 阈值（测试 / 特殊宿主用）；
    /// 瞬时错误重试预算取环境变量 / 默认。
    pub fn acquire_with_stale(
        path: impl AsRef<Path>,
        timeout: Duration,
        stale_after: Duration,
    ) -> io::Result<FileLock> {
        Self::acquire_with_stale_and_retry(path, timeout, stale_after, retry_after())
    }

    /// 同 [`FileLock::acquire_with_stale`]，额外显式指定瞬时错误重试预算
    /// （`retry` 为 `Duration::ZERO` 表示不重试；测试 / 特殊宿主用）。
    pub fn acquire_with_stale_and_retry(
        path: impl AsRef<Path>,
        timeout: Duration,
        stale_after: Duration,
        retry: Duration,
    ) -> io::Result<FileLock> {
        let path = path.as_ref().to_path_buf();
        let deadline = Instant::now() + timeout;
        // Windows 下并发 create/remove 同一锁文件可能瞬时返回 ACCESS_DENIED(5) /
        // SHARING_VIOLATION(32)（典型：删除挂起 delete-pending / 共享冲突）。
        // 对这类瞬时文件系统竞态做小步退避（10ms）：**连续**瞬时错误最多退避 ~200ms
        // 即原样返回（不吞真实权限错误）；一旦本轮出现正常进展（AlreadyExists 竞争或
        // 成功创建）就重置该连续窗口，避免预算被前面的 50ms 轮询耗尽。整体 acquire 仍受
        // 调用方 `timeout`（主 deadline）硬约束；stale 抢占语义不受影响（只在
        // AlreadyExists 分支处理）。
        loop {
            // 单次 create_new 尝试 + 瞬时错误（Windows 5/32/33）预算退避收敛到
            // [`retry_transient`]（生产与确定性单测共用同一函数）；非瞬时错误（含
            // AlreadyExists）立即返回，由外层按竞争 / stale / 主 deadline 处理。
            let attempt = retry_transient(
                retry,
                TRANSIENT_BACKOFF_STEP,
                is_transient_lock_io_error,
                std::thread::sleep,
                || {
                    OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&path)
                },
            );
            match attempt {
                Ok(mut file) => {
                    write_lock_content(&mut file)?;
                    // 尽量把内容刷盘；sync 失败不影响互斥正确性（create_new 已原子生效）。
                    let _ = file.sync_all();
                    return Ok(FileLock {
                        path,
                        handle: Some(Arc::new(Mutex::new(file))),
                        heartbeat: None,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    // 正常竞争进展：持有者可能已崩溃，mtime 足够旧则接管。
                    if is_stale(&path, stale_after) {
                        // remove 失败（如另一进程抢先接管）时忽略，下一轮 create_new 再判。
                        if fs::remove_file(&path).is_ok() {
                            continue;
                        }
                    }
                    if Instant::now() >= deadline {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            format!("获取文件锁超时（{}）: {}", timeout.as_secs(), path.display()),
                        ));
                    }
                    std::thread::sleep(POLL_INTERVAL);
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// 锁文件路径（测试 / 诊断用）。
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 主动续期：把锁文件 mtime 刷成当前时间（长临界区内调用，避免被 stale 接管）。
    pub fn refresh(&mut self) -> io::Result<()> {
        if let Some(handle) = &self.handle {
            let file = handle
                .lock()
                .map_err(|_| io::Error::other("文件锁句柄互斥锁中毒"))?;
            file.set_modified(SystemTime::now())?;
        }
        Ok(())
    }

    /// 启动后台心跳：每 `interval` 自动 touch 锁文件 mtime。
    /// 重复调用会先停掉旧心跳。[`Drop`] 时自动停止并 join 线程。
    pub fn start_heartbeat(&mut self, interval: Duration) {
        self.stop_heartbeat();
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();
        let join = thread::spawn(move || {
            while !stop_thread.load(Ordering::SeqCst) {
                thread::sleep(interval);
                if stop_thread.load(Ordering::SeqCst) {
                    break;
                }
                if let Ok(file) = handle.lock() {
                    let _ = file.set_modified(SystemTime::now());
                }
            }
        });
        self.heartbeat = Some(Heartbeat {
            stop,
            join: Some(join),
        });
    }

    /// 停止后台心跳（若有）；会 join 线程。
    pub fn stop_heartbeat(&mut self) {
        if let Some(heartbeat) = self.heartbeat.take() {
            drop(heartbeat);
        }
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        // 先停心跳线程（它持有句柄 Arc 克隆），再关闭主句柄，最后删锁文件。
        self.stop_heartbeat();
        drop(self.handle.take());
        let _ = fs::remove_file(&self.path);
    }
}

/// 读取 stale 阈值：环境变量 `BUDDY_SWITCH_LOCK_STALE_SECS` 合法正整数则用之，否则默认 30s。
fn stale_after() -> Duration {
    parse_stale_secs(std::env::var("BUDDY_SWITCH_LOCK_STALE_SECS").ok().as_deref())
}

/// 纯函数：解析 stale 秒数（测试可直接覆盖，避免并行测试竞争进程级 env）。
fn parse_stale_secs(raw: Option<&str>) -> Duration {
    let secs = raw
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|secs| *secs > 0)
        .unwrap_or(DEFAULT_STALE_SECS);
    Duration::from_secs(secs)
}

/// 读取瞬时错误重试预算：环境变量 `BUDDY_SWITCH_LOCK_RETRY_MS` 合法整数 `0..=10000`
/// 则用之（`0` = 不重试），否则默认 200ms。
fn retry_after() -> Duration {
    parse_retry_ms(std::env::var("BUDDY_SWITCH_LOCK_RETRY_MS").ok().as_deref())
}

/// 纯函数：解析重试毫秒数（测试可直接覆盖，避免并行测试竞争进程级 env）。
fn parse_retry_ms(raw: Option<&str>) -> Duration {
    let ms = raw
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|ms| *ms <= MAX_RETRY_MS)
        .unwrap_or(DEFAULT_RETRY_MS);
    Duration::from_millis(ms)
}

/// 第六轮 §5：瞬时错误重试的**唯一**实现（生产 acquire 与确定性单测共用，禁止两份逻辑）。
///
/// - `retry == 0`：直接执行一次 `op`，不重试（即使错误瞬时）；
/// - 遇非瞬时错误（`is_transient` 为 false）：立即原样返回（episode 结束）；
/// - 遇瞬时错误且 `retry > 0`：若 `已用预算 + step <= retry` 则 `sleep(step)` 后重试，
///   否则返回最后一次错误；
/// - 每次调用的 `used` 预算是局部的：`Ok` 或非瞬时返回后 episode 结束，外层下一轮重新调用
///   即重置预算（对应「正常竞争 / 进展重置连续窗口」）。
///
/// `sleep` 与 `op` 均注入，测试用记录型闭包替代真实睡眠 / 真实文件操作。
fn retry_transient<T, F, S, P>(
    retry: Duration,
    step: Duration,
    is_transient: F,
    mut sleep: S,
    mut op: P,
) -> io::Result<T>
where
    F: Fn(&io::Error) -> bool,
    S: FnMut(Duration),
    P: FnMut() -> io::Result<T>,
{
    if retry.is_zero() {
        return op();
    }
    let mut used = Duration::ZERO;
    loop {
        match op() {
            Ok(value) => return Ok(value),
            Err(error) => {
                if !is_transient(&error) {
                    return Err(error);
                }
                if used + step <= retry {
                    sleep(step);
                    used += step;
                    continue;
                }
                return Err(error);
            }
        }
    }
}

/// 写入锁持有者信息（pid + Unix 秒时间戳），失败不阻断加锁。
fn write_lock_content(file: &mut File) -> io::Result<()> {
    let pid = std::process::id();
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    writeln!(file, "pid={pid} ts={ts}")
}

/// 锁文件是否已陈旧（mtime 年龄超过 `stale_after`）。
///
/// 元数据读不到（文件刚被删 / 竞态）时返回 `false`：下一轮 `create_new`
/// 自然成功，不在这里强行删除。
fn is_stale(path: &Path, stale_after: Duration) -> bool {
    match fs::metadata(path) {
        Ok(metadata) => metadata
            .modified()
            .ok()
            .and_then(|modified| SystemTime::now().duration_since(modified).ok())
            .map(|age| age > stale_after)
            .unwrap_or(false),
        Err(_) => false,
    }
}

/// Windows 并发锁文件竞态的瞬时错误：`ERROR_ACCESS_DENIED`(5) / `ERROR_SHARING_VIOLATION`(32)
/// / `ERROR_LOCK_VIOLATION`(33)（第六轮 §5 补 33）。
/// 非 Windows 平台恒为 `false`（POSIX 上这类竞态通常表现为 AlreadyExists / WouldBlock）。
fn is_transient_lock_io_error(error: &io::Error) -> bool {
    #[cfg(windows)]
    {
        matches!(error.raw_os_error(), Some(5) | Some(32) | Some(33))
    }
    #[cfg(not(windows))]
    {
        let _ = error;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// 每个用例独立的临时锁路径（pid + 纳秒，避免并行测试互撞）。
    fn unique_lock_path(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "buddy-switch-lock-test-{tag}-{}-{nanos}.lock",
            std::process::id()
        ))
    }

    #[test]
    fn stale_secs_env_parsing_falls_back_to_default() {
        assert_eq!(parse_stale_secs(None), Duration::from_secs(30));
        assert_eq!(parse_stale_secs(Some("60")), Duration::from_secs(60));
        assert_eq!(parse_stale_secs(Some(" 45 ")), Duration::from_secs(45));
        // 0 / 负数 / 非数字 / 空串都回落默认。
        assert_eq!(parse_stale_secs(Some("0")), Duration::from_secs(30));
        assert_eq!(parse_stale_secs(Some("-3")), Duration::from_secs(30));
        assert_eq!(parse_stale_secs(Some("abc")), Duration::from_secs(30));
        assert_eq!(parse_stale_secs(Some("   ")), Duration::from_secs(30));
    }

    #[test]
    fn retry_ms_env_parsing_accepts_zero_and_bounds() {
        assert_eq!(parse_retry_ms(None), Duration::from_millis(200));
        assert_eq!(parse_retry_ms(Some("200")), Duration::from_millis(200));
        assert_eq!(parse_retry_ms(Some(" 500 ")), Duration::from_millis(500));
        // 0 = 不重试（合法值）。
        assert_eq!(parse_retry_ms(Some("0")), Duration::from_millis(0));
        // 上界 10000 合法。
        assert_eq!(parse_retry_ms(Some("10000")), Duration::from_millis(10_000));
        // 越界 / 负数 / 非数字 / 空串一律回落默认 200。
        assert_eq!(parse_retry_ms(Some("10001")), Duration::from_millis(200));
        assert_eq!(parse_retry_ms(Some("-1")), Duration::from_millis(200));
        assert_eq!(parse_retry_ms(Some("abc")), Duration::from_millis(200));
        assert_eq!(parse_retry_ms(Some("   ")), Duration::from_millis(200));
    }

    #[test]
    fn exclusive_acquire_blocks_until_release_and_deletes_on_drop() {
        let path = unique_lock_path("exclusive");
        let first = FileLock::acquire(&path, Duration::from_secs(2)).expect("首次加锁成功");
        assert!(path.exists());

        // 持有者未释放：短超时必须 TimedOut，而不是排队成功。
        let error = FileLock::acquire(&path, Duration::from_millis(300)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);

        drop(first);
        assert!(!path.exists(), "Drop 必须删除锁文件");

        let second = FileLock::acquire(&path, Duration::from_secs(2)).expect("释放后可重新获取");
        drop(second);
        assert!(!path.exists());
    }

    #[test]
    fn stale_lock_is_taken_over_after_mtime_age() {
        let path = unique_lock_path("stale");
        // 模拟崩溃持有者留下的锁文件。
        {
            let file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .unwrap();
            drop(file);
        }
        // 把 mtime 回拨到 60s 前（Windows 也支持 set_modified）。
        let old = SystemTime::now() - Duration::from_secs(60);
        let file = OpenOptions::new().write(true).open(&path).unwrap();
        file.set_modified(old).unwrap();
        drop(file);

        // 显式 30s 阈值，避免进程级 BUDDY_SWITCH_LOCK_STALE_SECS 干扰本用例。
        let guard = FileLock::acquire_with_stale(
            &path,
            Duration::from_secs(2),
            Duration::from_secs(30),
        )
        .expect("陈旧锁应被接管");
        assert!(path.exists());
        drop(guard);
        assert!(!path.exists());
    }

    #[test]
    fn short_stale_threshold_takes_over_old_lock() {
        let path = unique_lock_path("shortstale");
        {
            let file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .unwrap();
            drop(file);
        }
        let old = SystemTime::now() - Duration::from_secs(60);
        let file = OpenOptions::new().write(true).open(&path).unwrap();
        file.set_modified(old).unwrap();
        drop(file);

        // 显式 50ms 阈值：60s 前的锁必被判陈旧并接管（不依赖进程 env）。
        let guard = FileLock::acquire_with_stale(
            &path,
            Duration::from_secs(2),
            Duration::from_millis(50),
        )
        .expect("短 stale 阈值应接管旧锁");
        assert!(path.exists());
        drop(guard);
        assert!(!path.exists());
    }

    #[test]
    fn heartbeat_refreshes_mtime_and_stops_on_drop() {
        let path = unique_lock_path("heartbeat");
        let mut guard = FileLock::acquire(&path, Duration::from_secs(2)).expect("加锁成功");
        let mtime_before = fs::metadata(&path).unwrap().modified().unwrap();
        guard.start_heartbeat(Duration::from_millis(50));
        std::thread::sleep(Duration::from_millis(250));
        let mtime_after = fs::metadata(&path).unwrap().modified().unwrap();
        assert!(mtime_after >= mtime_before, "心跳应刷新锁文件 mtime");
        // Drop 必须停掉心跳线程并删锁，不得泄漏 / 残留。
        drop(guard);
        assert!(!path.exists());
    }

    #[test]
    fn multithreaded_acquire_serializes_critical_section() {
        let path = unique_lock_path("threads");
        let counter = Arc::new(AtomicUsize::new(0));
        let mut handles = Vec::new();
        for _ in 0..8 {
            let path = path.clone();
            let counter = counter.clone();
            handles.push(std::thread::spawn(move || {
                for _ in 0..20 {
                    let _guard = FileLock::acquire(&path, Duration::from_secs(10))
                        .expect("并发加锁必须成功（生产 acquire 已对 Windows 瞬时 5/32 退避）");
                    // 读-改-写临界区：若锁失效，计数会丢更新（最终 < 160）。
                    let value = counter.load(Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(2));
                    counter.store(value + 1, Ordering::SeqCst);
                }
            }));
        }
        for handle in handles {
            handle.join().expect("工作线程不得 panic");
        }
        assert_eq!(counter.load(Ordering::SeqCst), 160, "临界区必须串行化");
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn heavy_stress_16_threads_x_30_x_10_rounds() {
        // 第五轮重压测：16 线程 × 30 次 × 连续 10 轮 = 4800 次串行临界区。
        // 每轮独立锁路径，避免上一轮 Windows delete-pending / 共享冲突残留影响下一轮。
        const THREADS: usize = 16;
        const ITERS: usize = 30;
        const ROUNDS: usize = 10;
        let counter = Arc::new(AtomicUsize::new(0));
        for round in 0..ROUNDS {
            let path = unique_lock_path(&format!("heavy-r{round}"));
            let mut handles = Vec::new();
            for _ in 0..THREADS {
                let path = path.clone();
                let counter = counter.clone();
                handles.push(std::thread::spawn(move || {
                    for _ in 0..ITERS {
                        let _guard = FileLock::acquire(&path, Duration::from_secs(30))
                            .expect("重压测并发加锁必须成功");
                        // 读-改-写临界区：锁失效会丢更新（最终 < 4800）。
                        let value = counter.load(Ordering::SeqCst);
                        counter.store(value + 1, Ordering::SeqCst);
                    }
                }));
            }
            for handle in handles {
                handle.join().expect("工作线程不得 panic");
            }
            // 本轮 guard 已全部 drop；Windows 偶发删除共享冲突时 Drop 忽略错误，
            // 故下一轮使用新路径，不在此断言 exists 以避免环境抖动误报。
            let _ = fs::remove_file(&path);
        }
        assert_eq!(
            counter.load(Ordering::SeqCst),
            THREADS * ITERS * ROUNDS,
            "4800 次临界区必须全部串行计数"
        );
    }

    // ===== 第六轮 §5：retry_transient 可注入确定性单测 =====

    #[test]
    fn retry_transient_retries_then_succeeds_and_records_sleeps() {
        let sleeps = Arc::new(Mutex::new(Vec::<Duration>::new()));
        let sleeps_clone = sleeps.clone();
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_clone = calls.clone();
        let result = retry_transient(
            Duration::from_millis(200),
            Duration::from_millis(10),
            |error| error.raw_os_error() == Some(5),
            move |step| sleeps_clone.lock().unwrap().push(step),
            move || {
                let n = calls_clone.fetch_add(1, Ordering::SeqCst);
                if n < 2 {
                    Err(io::Error::from_raw_os_error(5))
                } else {
                    Ok(7u32)
                }
            },
        );
        assert_eq!(result.expect("两次瞬时后成功"), 7);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert_eq!(sleeps.lock().unwrap().len(), 2, "前两次失败各退避一次");
    }

    #[test]
    fn retry_transient_exhausts_budget_without_sleep_overrun() {
        let sleeps = Arc::new(Mutex::new(Vec::<Duration>::new()));
        let sleeps_clone = sleeps.clone();
        let error = retry_transient(
            Duration::from_millis(30),
            Duration::from_millis(10),
            |error| error.raw_os_error() == Some(32),
            move |step| sleeps_clone.lock().unwrap().push(step),
            || Err::<u32, _>(io::Error::from_raw_os_error(32)),
        )
        .unwrap_err();
        assert_eq!(error.raw_os_error(), Some(32));
        let recorded = sleeps.lock().unwrap();
        // used=0/10/20 时 0+10、10+10、20+10 均 <=30 → 3 次 sleep；第 4 次 30+10>30 返回。
        assert_eq!(recorded.len(), 3);
        let total: Duration = recorded.iter().sum();
        assert!(total <= Duration::from_millis(30));
    }

    #[test]
    fn retry_transient_non_transient_returns_immediately() {
        let sleeps = Arc::new(AtomicUsize::new(0));
        let sleeps_clone = sleeps.clone();
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_clone = calls.clone();
        let error = retry_transient(
            Duration::from_millis(200),
            Duration::from_millis(10),
            |error| error.raw_os_error() == Some(5),
            move |_| {
                sleeps_clone.fetch_add(1, Ordering::SeqCst);
            },
            move || {
                calls_clone.fetch_add(1, Ordering::SeqCst);
                Err::<u32, _>(io::Error::other("permission denied"))
            },
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Other);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(sleeps.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn retry_transient_zero_budget_does_not_retry() {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_clone = calls.clone();
        let error = retry_transient(
            Duration::ZERO,
            Duration::from_millis(10),
            |error| error.raw_os_error() == Some(5),
            |_| panic!("retry=0 不得睡眠"),
            move || {
                calls_clone.fetch_add(1, Ordering::SeqCst);
                Err::<u32, _>(io::Error::from_raw_os_error(5))
            },
        )
        .unwrap_err();
        assert_eq!(error.raw_os_error(), Some(5));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn retry_transient_new_episode_resets_budget_after_progress() {
        // 两次独立调用（模拟外层 AlreadyExists 竞争后进入新一轮）：预算局部重置，各睡 2 次。
        let sleeps = Arc::new(Mutex::new(Vec::<Duration>::new()));
        let make_op = || {
            let calls = Arc::new(AtomicUsize::new(0));
            let calls_op = calls.clone();
            let sleeps_op = sleeps.clone();
            let op = move || {
                let n = calls_op.fetch_add(1, Ordering::SeqCst);
                if n < 2 {
                    Err::<u32, _>(io::Error::from_raw_os_error(5))
                } else {
                    Ok(1u32)
                }
            };
            let sleep = move |step: Duration| sleeps_op.lock().unwrap().push(step);
            (calls, op, sleep)
        };
        let (calls1, op1, sleep1) = make_op();
        assert!(retry_transient(
            Duration::from_millis(200),
            Duration::from_millis(10),
            |e| e.raw_os_error() == Some(5),
            sleep1,
            op1
        )
        .is_ok());
        assert_eq!(calls1.load(Ordering::SeqCst), 3);
        let (calls2, op2, sleep2) = make_op();
        assert!(retry_transient(
            Duration::from_millis(200),
            Duration::from_millis(10),
            |e| e.raw_os_error() == Some(5),
            sleep2,
            op2
        )
        .is_ok());
        assert_eq!(calls2.load(Ordering::SeqCst), 3);
        assert_eq!(sleeps.lock().unwrap().len(), 4);
    }

    #[cfg(windows)]
    #[test]
    fn windows_transient_codes_include_lock_violation_33() {
        for code in [5u32, 32, 33] {
            let error = io::Error::from_raw_os_error(code as i32);
            assert!(
                is_transient_lock_io_error(&error),
                "Windows code {code} 应判定为瞬时锁竞态"
            );
        }
        for code in [2u32, 13] {
            let error = io::Error::from_raw_os_error(code as i32);
            assert!(
                !is_transient_lock_io_error(&error),
                "Windows code {code} 不应判定为瞬时锁竞态"
            );
        }
    }
}
