//! 跨进程排他文件锁（advisory 协作式）。
//!
//! 复用标准库 [`std::fs::File::try_lock`] / [`std::fs::File::unlock`]（Unix `flock(2)` /
//! Windows `LockFileEx`，Rust 1.89+ 稳定），零新外部 crate。锁文件固定为调用方给定的
//! 路径（事务根下 `.config-io.lock`），**Drop 时只 unlock、不删除锁文件**：Windows 下
//! 删除仍被打开的锁文件会失败，且删锁文件会让后来者新建另一个 inode，绕过互斥。
//!
//! 锁是 advisory：只约束同样调用本基座（或兼容 `flock`/`LockFileEx`）的协作进程/线程；
//! 不阻止不协作进程直接读写目标配置文件本身。
//!
//! 生命周期约束：守卫只活在调用函数栈上，不塞进返回对象跨线程传递（与本模块 `ActiveTxn`
//! 非 `Send` 的所有权约定一致）。

use super::error::{codes, ConfigIoError};
use std::fs::File;
use std::fs::TryLockError;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// 默认加锁等待上限（15s），轮询间隔 50ms。
pub const DEFAULT_LOCK_TIMEOUT: Duration = Duration::from_secs(15);
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// 排他文件锁守卫。Drop 自动释放（unlock）；文件句柄关闭时内核兜底释放。
pub struct RootFileLock {
    file: File,
    path: PathBuf,
}

impl RootFileLock {
    /// 打开（不存在则创建）锁文件，轮询获取排他锁直到 `timeout`。
    ///
    /// 打开前会先 `create_dir_all` 锁文件父目录（事务根可能尚未创建）；目录创建失败 /
    /// 打开失败返回 [`codes::IO`]；等待超时返回 [`codes::LOCK_TIMEOUT`]。
    pub fn acquire(lock_path: &Path, timeout: Duration) -> Result<Self, ConfigIoError> {
        if let Some(parent) = lock_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    ConfigIoError::new(codes::IO, format!("创建锁文件目录失败: {e}")).with_path(lock_path)
                })?;
            }
        }
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .open(lock_path)
            .map_err(|e| {
                ConfigIoError::new(codes::IO, format!("打开锁文件失败: {e}")).with_path(lock_path)
            })?;

        let start = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => {
                    return Ok(Self {
                        file,
                        path: lock_path.to_path_buf(),
                    });
                }
                Err(TryLockError::WouldBlock) => {
                    if start.elapsed() >= timeout {
                        return Err(
                            ConfigIoError::new(codes::LOCK_TIMEOUT, "等待配置写排他锁超时")
                                .with_path(lock_path),
                        );
                    }
                    std::thread::sleep(POLL_INTERVAL);
                }
                Err(TryLockError::Error(e)) => {
                    return Err(
                        ConfigIoError::new(codes::IO, format!("加锁失败: {e}")).with_path(lock_path)
                    );
                }
            }
        }
    }

    /// 非阻塞尝试获取排他锁：成功 `Some`，被占用 `None`，IO 错误返回 [`codes::IO`]。
    pub fn try_acquire(lock_path: &Path) -> Result<Option<Self>, ConfigIoError> {
        if let Some(parent) = lock_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    ConfigIoError::new(codes::IO, format!("创建锁文件目录失败: {e}")).with_path(lock_path)
                })?;
            }
        }
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .open(lock_path)
            .map_err(|e| {
                ConfigIoError::new(codes::IO, format!("打开锁文件失败: {e}")).with_path(lock_path)
            })?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self {
                file,
                path: lock_path.to_path_buf(),
            })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => {
                Err(ConfigIoError::new(codes::IO, format!("加锁失败: {e}")).with_path(lock_path))
            }
        }
    }

    /// 锁文件路径。
    pub fn lock_path(&self) -> &Path {
        &self.path
    }
}

impl Drop for RootFileLock {
    fn drop(&mut self) {
        // 显式 unlock；忘记时 File 关闭内核也会释放。
        let _ = self.file.unlock();
    }
}
