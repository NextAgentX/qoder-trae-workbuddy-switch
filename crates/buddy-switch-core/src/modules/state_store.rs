//! 状态写入基座（架构审计主题 3 · WS-8 最小可用切片）。
//!
//! ## 定位
//!
//! core 自有状态此前散落在 40+ 个 JSON 文件里，各模块各自手搓
//! `fs::write` / `atomic_write` / 进程内 `Mutex`，普遍缺 **fsync** 与
//! **跨进程锁**。本模块提供统一的「单文件 JSON 状态」读写原语：
//!
//! - [`write_bytes_atomic`] / [`write_json_atomic`]：临时文件 + `flush` +
//!   `sync_all` + `rename` 的原子写；Unix 下临时文件以 `0600` 创建（与
//!   [`super::config::atomic_write`] 的历史权限行为一致），rename 后 best-effort
//!   fsync 父目录；Windows 兼容（`rename` 覆盖已存在文件，目录 fsync 无标准库接口，
//!   依赖 NTFS 元数据语义 + 临时文件已 `sync_all`）。
//! - [`load_json`]：**fail-closed** 读取——文件不存在返回 [`StateError::Io`]
//!   （`ErrorKind::NotFound`），内容损坏返回 [`StateError::Corrupt`]，绝不静默吞坏数据。
//! - [`load_json_or_default`]：兼容历史「损坏即回落默认」模块的显式入口——
//!   文件缺失视为首次运行（静默默认）；**文件存在但读取/解析失败时 `eprintln!`
//!   显式告警**后回落 `T::default()`。新代码应优先用 [`load_json`] 并自行决定策略。
//! - [`FileLock`]：可选的**跨进程排他文件锁**，基于标准库
//!   [`std::fs::File::lock`] / [`try_lock`] / [`unlock`]（Rust 1.89+ 稳定，
//!   本机工具链 1.100 已验证编译与 Windows 同进程句柄竞争语义）；锁机制本身零新依赖，
//!   Unix 侧仅为 `O_NOFOLLOW` 常量声明已在依赖树中的 `libc`（WS-17）。
//!   锁文件固定为 `<状态文件>.lock` 且**常驻不删除**（见 [`FileLock`] 文档）。
//!   Unix 下锁文件以 `0600` 创建，已存在的过宽锁文件在已打开句柄上 `fchmod` 收敛
//!   （fail-closed，WS-14/WS-17），并以 `O_NOFOLLOW` 拒绝符号链接跟随（WS-17）。
//! - [`update_json`]：「加锁读取 → 修改 → 原子写回」的读-改-写入口，内部同时持有
//!   进程内按路径互斥锁（保证同进程多线程不丢更新）与跨进程文件锁（协作进程间互斥）。
//! - [`append_json_line`]：JSONL 追加行（`create + append` + `sync_all`），
//!   供投递日志等追加型状态使用。
//!
//! ## 边界（本切片**不做**的事）
//!
//! - **不迁 SQLite**：审计明确「不做全量迁 SQLite 七表」；SQLite 目前仅只读第三方库。
//! - **不做跨文件事务 coordinator**：多文件原子提交是主题 3 的后半段，另立任务。
//! - **不替代敏感文件的权限策略**：`accounts.json` 等凭据文件仍走
//!   [`super::config::write_private_file`]（`0600` + 显式 chmod）；本基座的 `0600`
//!   只是与既有 `config::atomic_write` 对齐的默认值，不覆盖加密/备份域的专门逻辑。
//! - **锁是 advisory（协作式）**：只在同样调用本基座（或兼容 `flock`/`LockFileEx`）
//!   的进程/线程间互斥，**不阻止不协作的进程直接读写状态文件本身**；强制访问控制
//!   依赖状态文件自身的 `0600` 权限与目录 ACL，而非本锁。
//! - [`super::config::atomic_write`] 本切片**保持不动**（`config.rs` 不在 WS-8 名下）；
//!   后续批次可让其委托本基座，或让存量模块逐批迁移到本模块。
//!
//! ## 错误类型
//!
//! 基座自身返回 [`StateError`]（含 IO / 损坏 / 序列化 / 锁四类）；仓内公共 API 多为
//! `Result<T, String>`，迁移模块在边界用 `map_err(|e| format!("…：{e}"))` 转换。
//! 对返回 `std::io::Result` 的旧 API（如 `app_prefs::save_app_prefs`），
//! 提供了 [`From<StateError> for std::io::Error`] 以便 `?` 直接传播。

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde::de::DeserializeOwned;
use serde::Serialize;

/// 状态读写基座的统一错误类型。
#[derive(Debug)]
pub enum StateError {
    /// 文件 IO 失败（打开 / 读写 / `sync_all` / `rename` / 锁文件操作）。
    Io(io::Error),
    /// 文件存在但内容不是合法 JSON（[`load_json`] fail-closed 时）。
    Corrupt {
        /// 出问题的状态文件路径。
        path: PathBuf,
        ///  serde_json 解析错误。
        source: serde_json::Error,
    },
    /// 写入前 JSON 序列化失败。
    Serialize {
        /// 目标状态文件路径。
        path: PathBuf,
        /// serde_json 序列化错误。
        source: serde_json::Error,
    },
    /// 阻塞式文件锁获取失败（非阻塞 `try_lock` 忙时返回 `Ok(None)`，不走此变体）。
    Lock(io::Error),
}

impl StateError {
    /// 是否为「文件不存在」（首次运行的正常情形）。
    pub fn is_not_found(&self) -> bool {
        matches!(self, StateError::Io(error) if error.kind() == io::ErrorKind::NotFound)
    }
}

impl std::fmt::Display for StateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StateError::Io(error) => write!(f, "状态文件 IO 失败：{error}"),
            StateError::Corrupt { path, source } => {
                write!(f, "状态文件损坏（{}）：{source}", path.display())
            }
            StateError::Serialize { path, source } => {
                write!(f, "状态文件序列化失败（{}）：{source}", path.display())
            }
            StateError::Lock(error) => write!(f, "状态文件锁获取失败：{error}"),
        }
    }
}

impl std::error::Error for StateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            StateError::Io(error) | StateError::Lock(error) => Some(error),
            StateError::Corrupt { source, .. } | StateError::Serialize { source, .. } => {
                Some(source)
            }
        }
    }
}

impl From<io::Error> for StateError {
    fn from(error: io::Error) -> Self {
        StateError::Io(error)
    }
}

/// 让返回 `std::io::Result<T>` 的旧公共 API 可以直接 `?` 传播基座错误。
impl From<StateError> for io::Error {
    fn from(error: StateError) -> Self {
        io::Error::other(error.to_string())
    }
}

// ---------------------------------------------------------------------------
// 读取
// ---------------------------------------------------------------------------

/// 读取并反序列化 JSON 状态文件（**fail-closed**）。
///
/// - 文件不存在：返回 [`StateError::Io`]（`ErrorKind::NotFound`，可用
///   [`StateError::is_not_found`] 判定）；
/// - 文件存在但 JSON 非法：返回 [`StateError::Corrupt`]，**不**返回默认值、不静默吞坏数据；
/// - 其他 IO 错误（权限 / 磁盘等）：返回 [`StateError::Io`]。
pub fn load_json<T: DeserializeOwned>(path: impl AsRef<Path>) -> Result<T, StateError> {
    let path = path.as_ref();
    let bytes = std::fs::read(path).map_err(StateError::Io)?;
    match serde_json::from_slice::<T>(&bytes) {
        Ok(value) => Ok(value),
        Err(source) => {
            // 上次好副本回退（移植 magpie lastgood）：主文件损坏 / 全 0 / 空时尝试 `.bak`，
            // `.bak` 能解析就返回并登记恢复提示；否则保持 fail-closed 的 Corrupt 错误。
            let bak = super::lastgood::bak_path(path);
            if let Ok(backup) = std::fs::read(&bak) {
                let parses = super::lastgood::is_valid_nonempty(&backup, |candidate| {
                    serde_json::from_slice::<T>(candidate).is_ok()
                });
                if parses {
                    if let Ok(value) = serde_json::from_slice::<T>(&backup) {
                        super::lastgood::note_recovery(path, &super::lastgood::describe_bad(&bytes));
                        return Ok(value);
                    }
                }
            }
            Err(StateError::Corrupt {
                path: path.to_path_buf(),
                source,
            })
        }
    }
}

/// 读取 JSON 状态文件；缺失或损坏时回落 [`Default`]（**兼容历史 fail-open 模块**）。
///
/// 语义显式化：
/// - 文件不存在（首次运行）：静默返回 `T::default()`；
/// - 文件存在但读取失败 / JSON 损坏：`eprintln!` 打印告警（含路径与原因）后返回
///   `T::default()`——**返回值与历史「unwrap_or_default」行为一致**，但不再静默；
/// - 解析成功：返回反序列化值（serde 的 `#[serde(default)]` 仍负责字段级缺省）。
///
/// 新写的状态模块若希望「损坏即报错、不覆盖用户数据」，请改用 [`load_json`]。
pub fn load_json_or_default<T>(path: impl AsRef<Path>) -> T
where
    T: DeserializeOwned + Default,
{
    let path = path.as_ref();
    match load_json(path) {
        Ok(value) => value,
        Err(StateError::Io(error)) if error.kind() == io::ErrorKind::NotFound => T::default(),
        Err(error) => {
            eprintln!(
                "[state_store] 读取状态文件失败，回落默认值：{}：{error}",
                path.display()
            );
            T::default()
        }
    }
}

// ---------------------------------------------------------------------------
// 原子写
// ---------------------------------------------------------------------------

/// 确保状态文件的父目录存在（`create_dir_all`）。
///
/// 基座的低层写函数（[`write_bytes_atomic`] / [`write_json_atomic`]）**不**自动建目录，
/// 以保持与 [`super::config::atomic_write`] 一致的「调用方负责目录」纪律；
/// 读-改-写入口 [`update_json`] 内部会调用本函数。
pub fn ensure_parent_dir(path: impl AsRef<Path>) -> Result<(), StateError> {
    if let Some(parent) = path.as_ref().parent() {
        std::fs::create_dir_all(parent).map_err(StateError::Io)?;
    }
    Ok(())
}

/// 原子写入原始字节：同目录唯一临时文件 → `write_all` + `flush` + `sync_all`
/// → `rename` 覆盖目标；任一步失败都清理临时文件。
///
/// 与 [`super::config::atomic_write_bytes`] 的差异：
/// 1. 临时文件写完后 `sync_all`（数据落盘），rename 后 best-effort fsync 父目录
///    （目录项落盘，Unix only）；
/// 2. 错误类型为 [`StateError`]，并在文档中明确 Windows 兼容行为。
///
/// 权限：Unix 下临时文件以 `0600` 创建并显式 `set_permissions(0600)`，
/// 与 `config::atomic_write` 历史产物一致（避免状态文件随 umask 变成 `0644`）；
/// Windows 依赖 `%USERPROFILE%` 目录 ACL，不做额外处理。
pub fn write_bytes_atomic(path: impl AsRef<Path>, content: &[u8]) -> Result<(), StateError> {
    let path = path.as_ref();
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    let tmp = path.with_file_name(format!("{file_name}.tmp-{}", uuid::Uuid::new_v4().simple()));

    if let Err(error) = write_tmp_file(&tmp, content) {
        let _ = std::fs::remove_file(&tmp);
        return Err(error);
    }
    if let Err(error) = super::config::rename_with_retry(&tmp, path) {
        // rename 失败必须清掉临时文件，避免目标目录残留 `*.tmp-<uuid>` 垃圾
        // （目标被一个目录占住等场景；与 config.rs 既有纪律一致）。
        let _ = std::fs::remove_file(&tmp);
        return Err(StateError::Io(error));
    }
    fsync_parent_dir(path);
    Ok(())
}

/// 原子写入 JSON（**pretty 格式、无尾随换行**，与存量模块
/// `serde_json::to_string_pretty` + `config::atomic_write` 的磁盘产物逐字节一致）。
///
/// 需要紧凑 JSON 时，自行 `serde_json::to_vec` 后调用 [`write_bytes_atomic`]。
pub fn write_json_atomic<T: Serialize>(
    path: impl AsRef<Path>,
    value: &T,
) -> Result<(), StateError> {
    let path = path.as_ref();
    let bytes = serde_json::to_vec_pretty(value).map_err(|source| StateError::Serialize {
        path: path.to_path_buf(),
        source,
    })?;
    // 写前保留上一份有效副本到 `.bak`（损坏文件另存 `.bad-*`，不动既有 `.bak`）。
    // 旧文件存在但读不出来时停止写入，避免在没留下副本前覆盖用户数据。
    super::lastgood::keep_before_write(path, |candidate| {
        serde_json::from_slice::<serde_json::Value>(candidate).is_ok()
    })
    .map_err(StateError::Io)?;
    write_bytes_atomic(path, &bytes)
}

/// 写临时文件：Unix 下 `0600` 创建，写完 flush + sync_all。
fn write_tmp_file(path: &Path, content: &[u8]) -> Result<(), StateError> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(StateError::Io)?;
    file.write_all(content).map_err(StateError::Io)?;
    file.flush().map_err(StateError::Io)?;
    file.sync_all().map_err(StateError::Io)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        // 目标若已存在且是历史 0644，仅靠创建参数改不了模式，rename 前在 tmp 上纠一次。
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// rename 成功后 best-effort fsync 父目录（Unix），保证目录项变更落盘。
///
/// 失败不致命：某些挂载点（NFS / 只读卷 / 特殊文件系统）不支持目录 fsync，
/// 此时文件内容已 `sync_all`，崩溃窗口仅剩目录项元数据。
fn fsync_parent_dir(path: &Path) {
    #[cfg(unix)]
    {
        if let Some(parent) = path.parent() {
            if let Ok(dir) = File::open(parent) {
                let _ = dir.sync_all();
            }
        }
    }
    // Windows 标准库没有稳定的目录 fsync 接口；NTFS 上 rename 为元数据操作，
    // 且临时文件已 sync_all，此处不做额外动作。
    #[cfg(not(unix))]
    let _ = path;
}

// ---------------------------------------------------------------------------
// 跨进程文件锁
// ---------------------------------------------------------------------------

/// 跨进程排他文件锁（**advisory 协作式锁**）。
///
/// - 基于标准库 [`std::fs::File::lock`]（Unix `flock(2)` / Windows `LockFileEx`），
///   锁机制本身零新依赖（Rust 1.89+ 稳定，本机 1.100 已验证）；Unix 侧仅为
///   `O_NOFOLLOW` 常量额外声明已在依赖树中的 `libc`（WS-17）。
/// - 锁文件固定为 `<状态文件>.lock`（如 `notify.json` → `notify.json.lock`），
///   **Drop 时只 `unlock`、不删除锁文件**：Windows 下删除仍被打开的锁文件会失败，
///   且「删锁文件」会让后来者新建另一个 inode，从而绕过互斥。常驻空锁文件是标准做法。
/// - **advisory 边界**：本锁只约束**同样调用本基座（或兼容 `flock`/`LockFileEx`）
///   获取锁的协作进程/线程**；它**不阻止不协作的进程直接读写状态文件本身**
///   （绕过锁直接 `open`/`write` 状态 JSON 不会被拦截）。需要强制访问控制时应依赖
///   状态文件自身的 `0600` 权限与目录 ACL，而非本锁。
/// - Unix 安全加固（WS-17）：
///   - 打开锁文件时带 `O_NOFOLLOW`：锁路径最后一级若是符号链接，`open(2)` 直接以
///     `ELOOP` 失败，本基座返回 [`StateError::Io`] 明确报错，**不跟随符号链接**，
///     避免打开/`chmod` 作用到状态目录之外的目标；
///   - 新建锁文件以 `0600` 创建；已存在的过宽锁文件（如历史 `0644`）在**已打开的
///     文件句柄**上 `fchmod` 收敛为 `0600`（不做路径二次解析），且收敛失败
///     **fail-closed** 返回错误（详见 [`open_lock_file`] 文档）。
/// - Windows 分支不做额外权限/符号链接处理，保持既有 ACL 与 `LockFileEx` 行为不变。
///
/// 阻塞式用 [`FileLock::lock`]；非阻塞尝试用 [`FileLock::try_lock`]（忙时返回 `None`）。
pub struct FileLock {
    _file: File,
    lock_path: PathBuf,
}

impl FileLock {
    /// 阻塞式获取排他锁；锁文件父目录不存在时自动创建。
    pub fn lock(path: impl AsRef<Path>) -> Result<Self, StateError> {
        let lock_path = lock_path_for(path.as_ref());
        if let Some(parent) = lock_path.parent() {
            std::fs::create_dir_all(parent).map_err(StateError::Io)?;
        }
        let file = open_lock_file(&lock_path)?;
        file.lock().map_err(StateError::Lock)?;
        Ok(Self {
            _file: file,
            lock_path,
        })
    }

    /// 非阻塞尝试获取排他锁：成功返回 `Some(guard)`，锁被占用返回 `None`。
    pub fn try_lock(path: impl AsRef<Path>) -> Result<Option<Self>, StateError> {
        let lock_path = lock_path_for(path.as_ref());
        if let Some(parent) = lock_path.parent() {
            std::fs::create_dir_all(parent).map_err(StateError::Io)?;
        }
        let file = open_lock_file(&lock_path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self {
                _file: file,
                lock_path,
            })),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(error)) => Err(StateError::Lock(error)),
        }
    }

    /// 锁文件路径（`<状态文件>.lock`）。
    pub fn lock_path(&self) -> &Path {
        &self.lock_path
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        // 显式 unlock；即使忘记，File 关闭时内核也会释放。
        let _ = self._file.unlock();
    }
}

/// 打开（不存在则创建）常驻锁文件，并完成 Unix 侧安全加固（WS-14 / WS-17）。
///
/// ## 符号链接防护（Unix，WS-17）
///
/// 打开时通过 [`std::os::unix::fs::OpenOptionsExt::custom_flags`] 追加
/// `libc::O_NOFOLLOW`：若锁路径最后一级是符号链接，`open(2)` 以 `ELOOP` 失败，
/// 本函数把它转成带明确中文说明的 [`StateError::Io`]（**拒绝加锁**），
/// 不会跟随链接去打开或 `chmod` 状态目录之外的目标文件。Windows 分支不设置该标志，
/// 行为与历史一致（依赖目录 ACL 与 `LockFileEx`）。
///
/// ## 权限收敛（Unix，WS-14 + WS-17）
///
/// - 新建时通过 [`std::os::unix::fs::OpenOptionsExt::mode`] 以 `0600` 创建，
///   不受进程 umask 放宽（与 `credential_health.rs` 历史手搓锁显式 `mode(0o600)` 对齐）；
/// - 已存在文件的模式不会被 `mode` 改写，故打开后在**已打开的 [`File`] 句柄**上调用
///   [`File::set_permissions`]（Unix 底层为 `fchmod(2)`）收敛到 `0600`：不再对路径做
///   第二次解析，因此不存在「打开后、chmod 前路径被替换成 symlink」的 TOCTOU 跟随窗口；
/// - **失败策略：fail-closed**。`fchmod` 失败时直接返回 [`StateError::Io`]，不继续加锁。
///   理由：能以 `O_RDWR` 成功打开锁文件，说明当前进程对该文件已有写权限；只读挂载会在
///   `open` 阶段就以 `EROFS` 失败（旧实现同样在 `open` 失败，不存在可用性回退）。残留的
///   `fchmod` 失败窗口（如文件属主为他人且模式过宽、特殊文件系统不支持 chmod）下，静默
///   保留过宽模式等于让 WS-14 要修的「历史 0644 锁长期残留」问题继续存在；fail-closed
///   让调用方显式感知并处理，优于给出「已收紧」的假象。
/// - **特殊文件系统取舍（WS-20）**：存在可 `O_RDWR` 成功打开、却不支持 `fchmod`
///   （[`File::set_permissions`]）的文件系统（部分网络 / 特殊挂载）。此时同样按
///   fail-closed 经 [`lock_permission_error`] 返回 [`StateError::Io`]（保留原始
///   `ErrorKind`，消息含锁路径与「收敛权限 / 0600」上下文），调用方必须显式处理该错误
///   并跳过写入，而不是带着无法保证 `0600` 的锁继续加锁；若真实环境因此不可用，
///   需改回显式 best-effort 并补测试固化，而非静默放宽。
///
/// ## advisory 边界
///
/// 本函数只负责打开/加固锁文件；随后的 `flock`/`LockFileEx` 是 **advisory** 锁，
/// 只约束协作进程，不阻止不协作进程直接读写状态文件（详见 [`FileLock`] 文档）。
fn open_lock_file(lock_path: &Path) -> Result<File, StateError> {
    let mut options = OpenOptions::new();
    options.create(true).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
        // O_NOFOLLOW：锁路径末级为 symlink 时 open 直接 ELOOP，拒绝跟随（WS-17）。
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let file = options.open(lock_path).map_err(|error| {
        #[cfg(unix)]
        if error.raw_os_error() == Some(libc::ELOOP) {
            return StateError::Io(io::Error::new(
                io::ErrorKind::Other,
                format!(
                    "锁文件路径是符号链接，拒绝跟随（O_NOFOLLOW/ELOOP）：{}",
                    lock_path.display()
                ),
            ));
        }
        StateError::Io(error)
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        // 在已打开的 fd 上 fchmod，避免路径二次解析与 symlink 跟随（WS-17）；
        // 失败 fail-closed：不带着无法保证 0600 的锁继续加锁。
        file.set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(|error| lock_permission_error(lock_path, error))?;
    }
    Ok(file)
}

/// 把锁文件 `fchmod`（[`File::set_permissions`]）失败映射为 fail-closed 的
/// [`StateError::Io`]（WS-20 抽出，便于用合成 [`std::io::Error`] 单测，不依赖真实文件系统）。
///
/// 语义与原内联实现完全一致：保留原始 [`io::ErrorKind`]，错误消息含锁文件路径与
/// 「收敛锁文件权限为 0600」上下文；调用方拿到错误后应跳过写入并显式处理。
#[cfg(unix)]
fn lock_permission_error(lock_path: &Path, error: io::Error) -> StateError {
    StateError::Io(io::Error::new(
        error.kind(),
        format!(
            "收敛锁文件权限为 0600 失败（{}）：{error}",
            lock_path.display()
        ),
    ))
}

fn lock_path_for(path: &Path) -> PathBuf {
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    path.with_file_name(format!("{file_name}.lock"))
}

/// 判断文件名是否为常驻锁文件（`<状态文件>.lock`）。
///
/// 扫描 store 根目录的入口（缓存清理、备份快照、诊断打包、导出等）应显式跳过
/// 这类文件：它们是 advisory 锁的占位文件（通常为空），**不是状态数据**——
/// 既不应被打包进备份 / 诊断产物，也不应被当成 JSON 状态读取，更不应被缓存清理
/// 按前缀误删（例如 `official_usage_cache.json.lock` 会命中 `official_usage_cache*`
/// 前缀白名单）。
///
/// 注意：store 根下历史模块（如 `account.rs` / `credential_health.rs`）的手搓锁
/// 同样使用 `.lock` 后缀，因此这里按后缀统一识别，不局限于本基座创建的锁。
pub fn is_state_lock_file(file_name: &str) -> bool {
    file_name.ends_with(".lock")
}

// ---------------------------------------------------------------------------
// 读-改-写更新入口（进程内 + 跨进程双层互斥）
// ---------------------------------------------------------------------------

/// 进程内按路径互斥表：保证**同进程多线程**对同一状态文件的更新串行化
/// （跨进程由 [`FileLock`] 负责；两层都保留是因为 Windows 同进程锁语义虽已验证，
/// 但进程内 `Mutex` 不依赖 OS 锁行为，测试与未来平台差异都更稳）。
static PROCESS_LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();

fn process_lock_for(path: &Path) -> Arc<Mutex<()>> {
    let table = PROCESS_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = table.lock().expect("state_store 进程内锁表中毒");
    guard
        .entry(path.to_path_buf())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

/// 加锁读取 → 修改 → 原子写回的读-改-写入口。
///
/// 流程：
/// 1. 获取进程内按路径互斥锁（同进程线程串行）；
/// 2. 获取跨进程文件锁（协作进程互斥，阻塞式）；
/// 3. [`load_json`] 读取当前值：文件不存在时用 `default`；**损坏 / 其他 IO 错误
///    fail-closed 直接返回 `Err`，绝不覆盖损坏文件**；
/// 4. 调用 `mutate(&mut value)` 修改；
/// 5. [`write_json_atomic`] 原子写回，返回最终值。
///
/// 注意：调用方应始终传入**同一种路径形式**（生产侧均为 `store_dir().join(...)`
/// 绝对路径），进程内锁表以路径字符串为键。
pub fn update_json<T, F>(path: impl AsRef<Path>, default: T, mutate: F) -> Result<T, StateError>
where
    T: Serialize + DeserializeOwned,
    F: FnOnce(&mut T),
{
    let path = path.as_ref().to_path_buf();
    let process_lock = process_lock_for(&path);
    let _process_guard = process_lock.lock().expect("state_store 路径锁中毒");
    let _file_lock = FileLock::lock(&path)?;

    let mut value = match load_json::<T>(&path) {
        Ok(value) => value,
        Err(StateError::Io(error)) if error.kind() == io::ErrorKind::NotFound => default,
        Err(error) => return Err(error),
    };
    mutate(&mut value);
    ensure_parent_dir(&path)?;
    write_json_atomic(&path, &value)?;
    Ok(value)
}

// ---------------------------------------------------------------------------
// JSONL 追加
// ---------------------------------------------------------------------------

/// 向 JSONL 文件追加一行（紧凑 JSON + `\n`），`create + append` 打开并 `sync_all`。
///
/// 追加型日志（如 `notify_log.jsonl`）使用；轮转 / 截断由调用方负责
/// （追加写本身不做大小判断）。
pub fn append_json_line<T: Serialize>(path: impl AsRef<Path>, value: &T) -> Result<(), StateError> {
    let path = path.as_ref();
    let line = serde_json::to_vec(value).map_err(|source| StateError::Serialize {
        path: path.to_path_buf(),
        source,
    })?;
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(StateError::Io)?;
    file.write_all(&line).map_err(StateError::Io)?;
    file.write_all(b"\n").map_err(StateError::Io)?;
    file.flush().map_err(StateError::Io)?;
    file.sync_all().map_err(StateError::Io)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 单测（纯临时目录，不依赖真实用户目录）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};
    use std::thread;

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    struct Counter {
        n: u64,
        tag: String,
    }

    impl Default for Counter {
        fn default() -> Self {
            Self {
                n: 0,
                tag: "default".to_string(),
            }
        }
    }

    #[test]
    fn json_round_trip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("state.json");
        let value = Counter {
            n: 42,
            tag: "hello".to_string(),
        };
        write_json_atomic(&path, &value).expect("写");
        let loaded: Counter = load_json(&path).expect("读");
        assert_eq!(loaded, value);
    }

    #[test]
    fn load_missing_is_fail_closed_not_found() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("absent.json");
        let error = load_json::<Counter>(&path).expect_err("缺失必须报错");
        assert!(error.is_not_found(), "应为 NotFound，实际：{error}");
    }

    #[test]
    fn load_corrupt_is_fail_closed_and_default_helper_falls_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("broken.json");
        std::fs::write(&path, "{not valid json").expect("写坏文件");

        let error = load_json::<Counter>(&path).expect_err("损坏必须 fail-closed");
        assert!(matches!(error, StateError::Corrupt { .. }), "实际：{error}");

        // 兼容入口：损坏 → 默认值（不 panic），且不改变文件内容（不自动覆盖）。
        let fallback: Counter = load_json_or_default(&path);
        assert_eq!(fallback, Counter::default());
        assert!(std::fs::read_to_string(&path)
            .unwrap()
            .contains("not valid json"));
    }

    #[test]
    fn load_empty_file_is_corrupt_and_default_helper_falls_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("empty.json");
        std::fs::write(&path, "").expect("写空文件");

        // 空文件不是合法 JSON：fail-closed 入口报 Corrupt（而非当成默认值静默成功）。
        let error = load_json::<Counter>(&path).expect_err("空文件必须报错");
        assert!(matches!(error, StateError::Corrupt { .. }), "实际：{error}");

        // 兼容入口回落默认，且不覆盖空文件。
        let fallback: Counter = load_json_or_default(&path);
        assert_eq!(fallback, Counter::default());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
    }

    #[test]
    fn load_or_default_missing_returns_default() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("absent.json");
        let value: Counter = load_json_or_default(&path);
        assert_eq!(value, Counter::default());
    }

    #[test]
    fn write_bytes_preserves_exact_content_and_leaves_no_tmp() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("state.bin");
        let payload = b"hello state store\n\x00\x01binary";
        write_bytes_atomic(&path, payload).expect("写");
        assert_eq!(std::fs::read(&path).unwrap(), payload);

        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .filter(|name| name.contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "残留临时文件：{leftovers:?}");
    }

    #[test]
    fn write_to_directory_path_fails_and_cleans_tmp() {
        let dir = tempfile::tempdir().expect("tempdir");
        // 目标是一个已存在的目录：rename 覆盖目录必然失败（Windows/Linux 均如此）。
        let target = dir.path().join("a_dir");
        std::fs::create_dir(&target).expect("建目录");

        let error = write_bytes_atomic(&target, b"x").expect_err("rename 到目录必须失败");
        assert!(matches!(error, StateError::Io(_)), "实际：{error}");

        let entries: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(
            entries,
            vec!["a_dir".to_string()],
            "失败后只应剩目标目录：{entries:?}"
        );
    }

    #[test]
    fn update_json_threads_do_not_lose_updates() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("counter.json");
        let threads = 8;
        let per_thread = 50;

        let handles: Vec<_> = (0..threads)
            .map(|_| {
                let path = path.clone();
                thread::spawn(move || {
                    for _ in 0..per_thread {
                        update_json(&path, Counter::default(), |counter| counter.n += 1)
                            .expect("并发更新");
                    }
                })
            })
            .collect();
        for handle in handles {
            handle.join().expect("线程 panic");
        }

        let final_value: Counter = load_json(&path).expect("最终值");
        assert_eq!(final_value.n, threads * per_thread);
    }

    #[test]
    fn update_json_missing_uses_default_and_corrupt_fails_closed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("counter.json");

        let value = update_json(&path, Counter::default(), |counter| {
            counter.tag = "updated".to_string();
        })
        .expect("缺失时以 default 起步");
        assert_eq!(value.n, 0);
        assert_eq!(value.tag, "updated");

        std::fs::write(&path, "{broken").unwrap();
        let error = update_json(&path, Counter::default(), |counter| counter.n += 1)
            .expect_err("损坏文件必须 fail-closed，不得覆盖");
        assert!(matches!(error, StateError::Corrupt { .. }));
        // 损坏内容未被覆盖。
        assert!(std::fs::read_to_string(&path).unwrap().contains("broken"));
    }

    #[test]
    fn file_lock_contention_release_and_reacquire() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("state.json");

        let first = FileLock::lock(&path).expect("第一把阻塞锁");
        // 持锁期间，同进程另一 handle 的非阻塞尝试必须忙（Windows 已实测 WouldBlock，
        // Unix flock 同进程独立 fd 同样冲突）。
        assert!(
            FileLock::try_lock(&path).unwrap().is_none(),
            "持锁期间 try_lock 应为 None"
        );
        drop(first);

        // 释放后阻塞锁可重新获取。
        let second = FileLock::lock(&path).expect("释放后应能重新加锁");
        drop(second);

        // 锁文件常驻（设计如此），路径为 <state>.lock。
        let lock_path = dir.path().join("state.json.lock");
        assert!(lock_path.exists(), "锁文件应常驻：{}", lock_path.display());
    }

    #[cfg(unix)]
    #[test]
    fn file_lock_new_lock_file_has_0600_mode() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().expect("tempdir");
        let state_path = dir.path().join("state.json");
        let lock = FileLock::lock(&state_path).expect("获取锁");
        let lock_path = lock.lock_path().to_path_buf();
        drop(lock);

        // 只比对低 9 位权限位，屏蔽 st_mode 中的文件类型位（S_IFREG 等）。
        let mode = std::fs::metadata(&lock_path)
            .expect("锁文件应存在")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "新建锁文件权限应为 0600，实际 {mode:o}");
    }

    #[cfg(unix)]
    #[test]
    fn file_lock_existing_over_permissive_lock_is_converged_to_0600() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().expect("tempdir");
        let state_path = dir.path().join("state.json");
        let lock_path = dir.path().join("state.json.lock");

        // 模拟 Wave 4 之前遗留的过宽锁文件（如历史 umask 下创建的 0644）。
        std::fs::File::create(&lock_path).expect("创建旧锁文件");
        std::fs::set_permissions(&lock_path, std::fs::Permissions::from_mode(0o644))
            .expect("预置 0644");
        let before = std::fs::metadata(&lock_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(before, 0o644, "测试前置：旧锁文件应为 0644");

        let lock = FileLock::lock(&state_path).expect("加锁并收敛权限");
        drop(lock);

        let after = std::fs::metadata(&lock_path)
            .expect("锁文件应常驻")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            after, 0o600,
            "已存在的过宽锁文件应收敛到 0600，实际 {after:o}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn file_lock_rejects_symlink_lock_path_and_never_touches_target() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().expect("tempdir");
        let state_path = dir.path().join("state.json");
        let lock_path = dir.path().join("state.json.lock");

        // 攻击者在状态目录放置 symlink，指向另一个普通文件（模拟被指向目录外目标）。
        let target = dir.path().join("elsewhere-target.json");
        std::fs::write(&target, b"do-not-chmod-or-rewrite").expect("写目标文件");
        std::os::unix::fs::symlink(&target, &lock_path).expect("创建符号链接锁路径");

        let target_mode_before = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        let target_bytes_before = std::fs::read(&target).unwrap();

        // 阻塞式加锁必须被拒绝（ELOOP → StateError::Io，错误信息明确说明 symlink）。
        // 不用 expect_err：FileLock 未实现 Debug，Ok 分支类型不满足 expect_err 约束。
        let error = match FileLock::lock(&state_path) {
            Ok(_) => panic!("symlink 锁文件必须拒绝"),
            Err(error) => error,
        };
        assert!(
            matches!(error, StateError::Io(_)),
            "symlink 拒绝应走锁文件 IO 错误语义，实际：{error}"
        );
        let message = error.to_string();
        assert!(
            message.contains("符号链接")
                || message.contains("O_NOFOLLOW")
                || message.contains("ELOOP"),
            "错误信息应说明 symlink/O_NOFOLLOW，实际：{message}"
        );

        // 非阻塞尝试同样必须报错，而不是返回 Ok(None)（忙）或 Ok(Some)（加锁成功）。
        let try_error = match FileLock::try_lock(&state_path) {
            Ok(_) => panic!("try_lock 也必须拒绝 symlink"),
            Err(error) => error,
        };
        assert!(matches!(try_error, StateError::Io(_)), "实际：{try_error}");

        // 目标文件既没有被 chmod，也没有被改写。
        let target_mode_after = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(
            target_mode_after, target_mode_before,
            "symlink 目标不得被 chmod"
        );
        assert_eq!(
            std::fs::read(&target).unwrap(),
            target_bytes_before,
            "symlink 目标不得被改写"
        );

        // 锁路径本身仍是 symlink（没有被替换成普通锁文件）。
        assert!(
            std::fs::symlink_metadata(&lock_path)
                .unwrap()
                .file_type()
                .is_symlink(),
            "拒绝后锁路径应保持为 symlink"
        );
    }

    #[cfg(unix)]
    #[test]
    fn lock_permission_error_maps_eperm_to_io_with_path_and_context() {
        // 纯路径字符串 + 合成 OS 错误，不触碰真实文件系统 / 用户目录。
        let lock_path = Path::new("ws20-synthetic-state.lock");
        let synthetic = io::Error::from_raw_os_error(libc::EPERM);

        let error = lock_permission_error(lock_path, synthetic);
        let io_error = match error {
            StateError::Io(io_error) => io_error,
            other => panic!("权限映射必须返回 StateError::Io，实际：{other}"),
        };

        // EPERM 在 Unix 上稳定映射为 PermissionDenied。
        assert_eq!(io_error.kind(), io::ErrorKind::PermissionDenied);
        let message = io_error.to_string();
        assert!(
            message.contains("ws20-synthetic-state.lock"),
            "错误信息应含锁文件路径，实际：{message}"
        );
        assert!(
            message.contains("权限") && message.contains("0600"),
            "错误信息应含权限失败上下文（权限/0600），实际：{message}"
        );
    }

    #[test]
    fn append_json_line_round_trip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("log.jsonl");
        append_json_line(
            &path,
            &Counter {
                n: 1,
                tag: "a".into(),
            },
        )
        .unwrap();
        append_json_line(
            &path,
            &Counter {
                n: 2,
                tag: "b".into(),
            },
        )
        .unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<Counter> = text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].n, 1);
        assert_eq!(lines[1].tag, "b");
    }

    #[test]
    fn is_state_lock_file_matches_lock_suffix_only() {
        // 基座与历史手搓锁都落在 `<state>.lock` 后缀上。
        assert!(is_state_lock_file("app_prefs.json.lock"));
        assert!(is_state_lock_file("notify.json.lock"));
        assert!(is_state_lock_file("accounts.json.lock"));
        assert!(is_state_lock_file("credential_health.json.lock"));
        // 普通状态文件 / 无后缀文件不得误判。
        assert!(!is_state_lock_file("app_prefs.json"));
        assert!(!is_state_lock_file("official_usage_cache.json"));
        assert!(!is_state_lock_file("lock"));
        assert!(!is_state_lock_file(""));
    }
}
