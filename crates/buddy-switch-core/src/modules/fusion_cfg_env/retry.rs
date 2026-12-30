//! 瞬时 IO/锁占用错误白名单与指数退避（COMP-01 子项 2）。
//!
//! 白名单口径对齐上游 cc-switch 配置层写入重试：Windows 共享冲突/锁占用/文件忙，
//! Unix `EAGAIN`/`EWOULDBLOCK`/`EBUSY`/`ETIMEDOUT`；明确拒绝未找到、权限拒绝
//! （非锁占用情形）、数据非法、内存不足等不可重试错误。

use std::io::ErrorKind;

/// Windows 系统错误码（`winerror.h`），非 std::io::ErrorKind 能覆盖的部分。
/// - `ERROR_SHARING_VIOLATION` 32：另一进程以不兼容方式打开文件。
/// - `ERROR_LOCK_VIOLATION` 33：锁请求冲突。
/// - `ERROR_BUSY` 170：设备或资源忙。
const WINDOWS_SHARING_VIOLATION: i32 = 32;
const WINDOWS_LOCK_VIOLATION: i32 = 33;
const WINDOWS_BUSY: i32 = 170;

/// Unix 系统错误码（`errno.h`）。
#[cfg(unix)]
const EAGAIN: i32 = 11;
#[cfg(unix)]
const EBUSY: i32 = 16;
#[cfg(unix)]
const ETIMEDOUT: i32 = 110;

/// 判断一个 IO 错误是否属于可瞬时重试的占用/锁冲突。
///
/// `raw_os_error` 为上游 `io::Error::raw_os_error()` 给出的系统错误码；
/// 跨平台时按当前平台常量比对，未知平台一律按不可重试处理。
pub fn is_transient_io_error(kind: ErrorKind, raw_os_error: Option<i32>) -> bool {
    let windows_transient = matches!(
        raw_os_error,
        Some(WINDOWS_SHARING_VIOLATION) | Some(WINDOWS_LOCK_VIOLATION) | Some(WINDOWS_BUSY)
    );
    #[cfg(unix)]
    let unix_transient = matches!(raw_os_error, Some(EAGAIN) | Some(EBUSY) | Some(ETIMEDOUT));
    #[cfg(not(unix))]
    let unix_transient = false;

    match kind {
        ErrorKind::AlreadyExists | ErrorKind::PermissionDenied => {
            // 仅当底层是 Windows 占用/锁冲突时才算瞬时；普通只读拒绝、权限不足不重试。
            windows_transient
        }
        ErrorKind::ResourceBusy | ErrorKind::WouldBlock => true,
        ErrorKind::Interrupted => true,
        _ => windows_transient || unix_transient,
    }
}

/// 指数退避重试结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetryOutcome<T, E> {
    /// 最终成功（含第一次即成功）。
    Success(T),
    /// 重试用尽后返回最后一次错误。
    Failed(E),
}

/// 带指数退避的重试执行器。
///
/// - `max_attempts`：最大尝试次数；`0` 或 `1` 都不重试（`0` 直接不执行 `op`，
///   便于边界测试；`1` 只执行一次）。
/// - `base_delay_ms`：首次退避基准毫秒；第 n 次退避为 `base * 2^(n-1)`。
/// - `sleeper`：注入的等待闭包，便于测试断言精确退避序列而不真实 sleep。
/// - `retryable`：判定某次错误是否可重试。
///
/// 退避序列（毫秒）由 `sleeper` 收到的参数体现，函数本身不依赖时钟。
pub fn retry_with_backoff<T, E>(
    max_attempts: u32,
    base_delay_ms: u64,
    mut sleeper: impl FnMut(u64),
    mut op: impl FnMut(u32) -> Result<T, E>,
    retryable: impl Fn(&E) -> bool,
) -> RetryOutcome<T, E> {
    if max_attempts == 0 {
        // 边界：未配置任何尝试，不调用操作；此处无错误可返回，调用方按需包装。
        // 为保留类型语义，使用占位：调用方传 0 时应先做参数校验，这里返回失败由 caller 判断。
        panic!("retry_with_backoff: max_attempts 必须 >= 1");
    }

    let mut attempts = 0u32;
    let mut last_error: Option<E> = None;

    while attempts < max_attempts {
        attempts += 1;
        match op(attempts) {
            Ok(value) => return RetryOutcome::Success(value),
            Err(error) => {
                let retryable = retryable(&error);
                last_error = Some(error);
                if !retryable || attempts == max_attempts {
                    break;
                }
                let delay = base_delay_ms
                    .saturating_mul(1u64 << (attempts - 1).min(63));
                sleeper(delay);
            }
        }
    }

    match last_error {
        Some(e) => RetryOutcome::Failed(e),
        None => unreachable!("至少执行过一次操作"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Error;

    #[test]
    fn transient_whitelist_by_kind_and_os_code() {
        assert!(is_transient_io_error(ErrorKind::ResourceBusy, None));
        assert!(is_transient_io_error(ErrorKind::WouldBlock, None));
        assert!(is_transient_io_error(ErrorKind::Interrupted, None));
        assert!(is_transient_io_error(
            ErrorKind::PermissionDenied,
            Some(WINDOWS_SHARING_VIOLATION)
        ));
        assert!(is_transient_io_error(
            ErrorKind::PermissionDenied,
            Some(WINDOWS_LOCK_VIOLATION)
        ));
        assert!(is_transient_io_error(
            ErrorKind::AlreadyExists,
            Some(WINDOWS_BUSY)
        ));
    }

    #[test]
    fn non_transient_errors_rejected() {
        assert!(!is_transient_io_error(ErrorKind::NotFound, None));
        assert!(!is_transient_io_error(ErrorKind::NotFound, Some(2)));
        assert!(!is_transient_io_error(
            ErrorKind::PermissionDenied,
            None
        ));
        assert!(!is_transient_io_error(ErrorKind::InvalidData, None));
        assert!(!is_transient_io_error(ErrorKind::OutOfMemory, None));
    }

    #[cfg(unix)]
    #[test]
    fn unix_errno_whitelist() {
        assert!(is_transient_io_error(ErrorKind::Other, Some(EAGAIN)));
        assert!(is_transient_io_error(ErrorKind::Other, Some(EBUSY)));
        assert!(is_transient_io_error(ErrorKind::Other, Some(ETIMEDOUT)));
        assert!(!is_transient_io_error(ErrorKind::Other, Some(13)));
    }

    #[test]
    fn backoff_sequence_is_exponential_and_no_real_sleep() {
        let mut delays: Vec<u64> = Vec::new();
        let mut calls = 0u32;
        let result = retry_with_backoff::<(), &str>(
            4,
            10,
            |d| delays.push(d),
            |_attempt| {
                calls += 1;
                Err("busy")
            },
            |e: &&str| *e == "busy",
        );
        assert!(matches!(result, RetryOutcome::Failed("busy")));
        assert_eq!(calls, 4);
        assert_eq!(delays, vec![10, 20, 40]);
    }

    #[test]
    fn success_on_second_attempt_no_sleep_after_success() {
        let mut delays: Vec<u64> = Vec::new();
        let mut attempts = Vec::new();
        let result = retry_with_backoff::<u32, &str>(
            3,
            5,
            |d| delays.push(d),
            |n| {
                attempts.push(n);
                if n == 2 {
                    Ok(n)
                } else {
                    Err("busy")
                }
            },
            |e: &&str| *e == "busy",
        );
        assert_eq!(result, RetryOutcome::Success(2));
        assert_eq!(attempts, vec![1, 2]);
        assert_eq!(delays, vec![5]);
    }

    #[test]
    fn non_retryable_error_stops_immediately() {
        let mut delays: Vec<u64> = Vec::new();
        let result = retry_with_backoff::<(), &str>(
            5,
            10,
            |d| delays.push(d),
            |_| Err("fatal"),
            |e: &&str| *e == "busy",
        );
        assert!(matches!(result, RetryOutcome::Failed("fatal")));
        assert!(delays.is_empty());
    }

    #[test]
    #[should_panic(expected = "max_attempts 必须 >= 1")]
    fn zero_attempts_is_invalid() {
        let _ = retry_with_backoff::<(), ()>(0, 1, |_| {}, |_| Ok(()), |_| true);
    }

    #[test]
    fn io_error_kind_from_raw_code() {
        let e = Error::from_raw_os_error(WINDOWS_SHARING_VIOLATION);
        assert!(is_transient_io_error(e.kind(), e.raw_os_error()));
    }
}
