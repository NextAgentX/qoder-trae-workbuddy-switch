//! `cfg(test)` 测试挂载点：让 Qoder 适配层在本机离线打到 **本地 mock**。
//!
//! ## 为什么需要
//!
//! `oauth::login_poll_for`（设备令牌轮询 + `userinfo`）与 `api::{quota_usage, user_plan}`
//! 原先写死 `region::realm_spec(region).openapi_base`，`switch::program_running` 写死
//! 真实进程探测 —— 三者都不接受注入，导致授权中心 `qoder` adapter 只能在线验证。
//! 本模块给这三处加**最小可覆盖钩子**，仅在 `cfg(test)` 构建存在：
//!
//! - [`override_openapi_base`]：RAII 覆盖 openapi 基址（指向 `http://127.0.0.1:<port>`），
//!   drop 时清空；[`openapi_base_for`] 是读取侧（**短持槽锁、克隆后立刻释放**，
//!   调用期间不长持任何锁 ⇒ 不会与持 guard 的测试互等）。
//! - [`override_program_running`]：RAII 覆盖进程守卫探测结果（`false` = 未运行），
//!   让 `switch_native` 的写回分支不依赖本机是否真装了 Qoder。
//! - [`override_desktop_codec`]：RAII 覆盖桌面槽的 Electron safeStorage 编解码
//!   （`switch::switch_account_for_with` 的写回分支与 `profile::read_desktop_credential`
//!   的读回分支共用同一覆盖），让桌面槽的**公开入口成功写回**可以离线闭环 ——
//!   生产实现走 DPAPI（Windows）/ Keychain（macOS），测试里用明文替身即可。
//! - [`override_native_identity`]：RAII 覆盖 `native::cached_identity` 的返回值
//!   （`(force=false 的首次返回, force=true 的强刷返回)`），让 campaign 的
//!   「身份被拒 ⇒ 强刷换身份重试」分支不依赖真实 `runtime-info` 组件即可离线验证。
//!
//! 生产构建**不编译**本模块：`qoder::openapi_base` 直接查区域常量表，
//! `switch::program_running` 直接调真实进程探测，桌面写回直接调真实 DPAPI/Keychain，语义一字未改。
//!
//! ## 锁纪律（调用方必须遵守）
//!
//! 四个覆盖槽（[`OPENAPI_SLOT`] / [`PROBE_SLOT`] / [`DESKTOP_CODEC_SLOT`] /
//! [`NATIVE_IDENTITY_SLOT`]）都是**进程级全局状态**，而 lib 单元测试全在同一进程里并行跑。
//! 本模块的内部 `SERIAL` 锁只能保证**覆盖窗口之间**互斥，不能阻止别的测试在窗口内读到覆盖值。
//! 因此：
//!
//! - **凡调用 [`override_openapi_base`] / [`override_program_running`] /
//!   [`override_desktop_codec`] / [`override_native_identity`] 的测试，必须先持有
//!   `crate::modules::auth_center::adapters::env_test_lock()`**（授权中心各 adapter
//!   的隔离环境如 `adapters::qoder::tests::IsolatedEnv` 已持有），把整个「设覆盖 → 断言 →
//!   drop guard」都在同一把锁里串行执行；
//! - 覆盖窗口尽量短（guard 只包住真正需要打本地 mock 的调用），不要跨长耗时步骤持有；
//! - 读取侧 [`openapi_base_for`] / [`program_running_override`] / [`desktop_codec_override`] /
//!   [`native_identity_override`] 用**独立槽锁**且只在 `clone` / `copy` 期间持有，绝不在
//!   `await` 或网络请求期间持锁 —— 因此持 guard 的测试与读取侧不会互等死锁。
//!
//! `std::sync::Mutex` 无法在测试里可靠探测「当前线程是否已持有 `env_test_lock()`」
//! （`try_lock` 只能分清「空闲」与「被占」，分不清持锁者是不是自己），所以这里**不**
//! 提供运行时断言工具，靠上述纪律 + 测试代码里 `IsolatedEnv` 的构造顺序保证。

use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::modules::qoder::native::NativeIdentity;
use crate::modules::qoder::region::{self, QoderRegion};

static OPENAPI_SLOT: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static OPENAPI_SERIAL: OnceLock<Mutex<()>> = OnceLock::new();
static PROBE_SLOT: OnceLock<Mutex<Option<bool>>> = OnceLock::new();
static PROBE_SERIAL: OnceLock<Mutex<()>> = OnceLock::new();

fn openapi_slot() -> &'static Mutex<Option<String>> {
    OPENAPI_SLOT.get_or_init(|| Mutex::new(None))
}

fn probe_slot() -> &'static Mutex<Option<bool>> {
    PROBE_SLOT.get_or_init(|| Mutex::new(None))
}

fn take_serial(serial: &'static OnceLock<Mutex<()>>) -> MutexGuard<'static, ()> {
    serial
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// openapi 基址覆盖 guard（RAII）：持有期间串行化本进程全部覆盖窗口，drop 时清空覆盖。
pub(crate) struct OpenapiBaseGuard {
    _serial: MutexGuard<'static, ()>,
}

impl Drop for OpenapiBaseGuard {
    fn drop(&mut self) {
        *openapi_slot()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    }
}

/// 把 openapi 基址指向 `base`（如 `http://127.0.0.1:1234`），直到 guard 被 drop。
pub(crate) fn override_openapi_base(base: &str) -> OpenapiBaseGuard {
    let serial = take_serial(&OPENAPI_SERIAL);
    *openapi_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) =
        Some(base.trim_end_matches('/').to_string());
    OpenapiBaseGuard { _serial: serial }
}

/// 当前生效的 openapi 基址：有覆盖用覆盖，否则回落区域常量表。
///
/// 槽锁只包住一次 clone：读取侧绝不会在 await / 网络期间持锁。
pub(crate) fn openapi_base_for(region: QoderRegion) -> String {
    let current = openapi_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    match current {
        Some(base) => base,
        None => region::realm_spec(region).openapi_base.to_string(),
    }
}

/// 进程守卫探测结果覆盖 guard（RAII）：drop 时清空覆盖（还原真实探测）。
pub(crate) struct ProgramProbeGuard {
    _serial: MutexGuard<'static, ()>,
}

impl Drop for ProgramProbeGuard {
    fn drop(&mut self) {
        *probe_slot()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    }
}

/// 覆盖 `switch::program_running` 的探测结果，直到 guard 被 drop。
pub(crate) fn override_program_running(running: bool) -> ProgramProbeGuard {
    let serial = take_serial(&PROBE_SERIAL);
    *probe_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(running);
    ProgramProbeGuard { _serial: serial }
}

/// 读取进程守卫探测覆盖（`None` ⇒ 走真实探测）。
pub(crate) fn program_running_override() -> Option<bool> {
    *probe_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 桌面槽 Electron safeStorage 编解码替身签名（与
/// `vscode_cn_inject::{encrypt,decrypt}_electron_safe_storage` 的成功返回一致）。
pub(crate) type DesktopCodecFn = fn(&[u8]) -> Result<Vec<u8>, String>;

static DESKTOP_CODEC_SLOT: OnceLock<Mutex<Option<(DesktopCodecFn, DesktopCodecFn)>>> = OnceLock::new();
static DESKTOP_CODEC_SERIAL: OnceLock<Mutex<()>> = OnceLock::new();

fn desktop_codec_slot() -> &'static Mutex<Option<(DesktopCodecFn, DesktopCodecFn)>> {
    DESKTOP_CODEC_SLOT.get_or_init(|| Mutex::new(None))
}

/// 桌面槽编解码覆盖 guard（RAII）：持有期间串行化全部覆盖窗口，drop 时清空覆盖。
pub(crate) struct DesktopCodecGuard {
    _serial: MutexGuard<'static, ()>,
}

impl Drop for DesktopCodecGuard {
    fn drop(&mut self) {
        *desktop_codec_slot()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    }
}

/// 用替身 `(encode, decode)` 覆盖桌面槽编解码，直到 guard 被 drop。
///
/// 覆盖同时作用于写回（`switch::switch_account_for_with` 的 Desktop 分支）与读回
/// （`profile::read_desktop_credential`），因此写回后用 `current_uid_for(.., KIND_DESKTOP)`
/// 也能读到替身写出的明文。仅 `cfg(test)`：生产走真实 DPAPI / Keychain。
pub(crate) fn override_desktop_codec(
    encode: DesktopCodecFn,
    decode: DesktopCodecFn,
) -> DesktopCodecGuard {
    let serial = take_serial(&DESKTOP_CODEC_SERIAL);
    *desktop_codec_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((encode, decode));
    DesktopCodecGuard { _serial: serial }
}

/// 读取桌面槽编解码覆盖（`None` ⇒ 走真实 DPAPI / Keychain）。
pub(crate) fn desktop_codec_override() -> Option<(DesktopCodecFn, DesktopCodecFn)> {
    *desktop_codec_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 原生身份覆盖值：`(initial, refresh)` = `cached_identity(force=false)` 的返回 与
/// `cached_identity(force=true)`（服务端拒绝后强刷）的返回。
type NativeIdentitySlot = (Option<NativeIdentity>, Option<NativeIdentity>);

static NATIVE_IDENTITY_SLOT: OnceLock<Mutex<Option<NativeIdentitySlot>>> = OnceLock::new();
static NATIVE_IDENTITY_SERIAL: OnceLock<Mutex<()>> = OnceLock::new();

fn native_identity_slot() -> &'static Mutex<Option<NativeIdentitySlot>> {
    NATIVE_IDENTITY_SLOT.get_or_init(|| Mutex::new(None))
}

/// 原生身份覆盖 guard（RAII）：持有期间串行化全部覆盖窗口，drop 时清空覆盖。
pub(crate) struct NativeIdentityGuard {
    _serial: MutexGuard<'static, ()>,
}

impl Drop for NativeIdentityGuard {
    fn drop(&mut self) {
        *native_identity_slot()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    }
}

/// 覆盖 `native::cached_identity` 的返回值，直到 guard 被 drop。
///
/// `initial` 是 `force=false` 的返回（首次取身份），`refresh` 是 `force=true` 的返回
/// （服务端拒绝当前身份后强刷）。传 `None` 表示「强刷也没有新身份」。
pub(crate) fn override_native_identity(
    initial: Option<NativeIdentity>,
    refresh: Option<NativeIdentity>,
) -> NativeIdentityGuard {
    let serial = take_serial(&NATIVE_IDENTITY_SERIAL);
    *native_identity_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((initial, refresh));
    NativeIdentityGuard { _serial: serial }
}

/// 读取原生身份覆盖（`None` ⇒ 走真实 `runtime-info` 组件）。
pub(crate) fn native_identity_override() -> Option<NativeIdentitySlot> {
    native_identity_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}