//! 跨平台进程资源读取封装。
//!
//! Windows 下通过裸 FFI 读取当前测试/宿主进程的内核句柄数、GDI 对象数与
//! User 对象数（kernel32 `GetProcessHandleCount`、user32 `GetGuiResources`）；
//! 非 Windows 平台返回 [`None`]，由调用方按「平台不可测量」如实标注。
//!
//! 上游事故对照：Magpie `internal/gui/screens_windows.go` 中每次 `WM_DISPLAYCHANGE`
//! 都经 `w32.GetAllScreens` 新建一个 Win32 回调，Go 运行时不释放，超过约 2000 个
//! 后抛 "too many callback functions"，应用与网关一起死亡（Discord 1111_13879）。
//! 本模块只做只读资源快照，不注册任何回调。

/// `GetGuiResources` 标志：GDI 对象数。
pub const GR_GDIOBJECTS: u32 = 0;
/// `GetGuiResources` 标志：User 对象数。
pub const GR_USEROBJECTS: u32 = 1;

#[cfg(windows)]
mod ffi {
    use core::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        pub fn GetCurrentProcess() -> *mut c_void;
        pub fn GetProcessHandleCount(hProcess: *mut c_void, lpdwHandleCount: *mut u32) -> i32;
    }

    #[link(name = "user32")]
    extern "system" {
        pub fn GetGuiResources(hProcess: *mut c_void, uiFlags: u32) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        pub fn CreateSolidBrush(color: u32) -> isize;
        pub fn DeleteObject(handle: isize) -> i32;
    }
}

/// 创建一个纯色画刷（GDI 对象）；返回 0 表示创建失败。
#[cfg(windows)]
pub fn brush_create(color: u32) -> isize {
    // SAFETY: 纯 gdi32 调用，COLORREF 为 u32。
    unsafe { ffi::CreateSolidBrush(color) }
}

/// 删除 GDI 画刷对象；返回 true 表示成功。
#[cfg(windows)]
pub fn brush_delete(handle: isize) -> bool {
    if handle == 0 {
        return false;
    }
    // SAFETY: 句柄来自 [`brush_create`]。
    unsafe { ffi::DeleteObject(handle) != 0 }
}

/// 非 Windows 平台：无画刷概念，返回 0。
#[cfg(not(windows))]
pub fn brush_create(_color: u32) -> isize {
    0
}

/// 非 Windows 平台：无画刷概念，恒返回 false。
#[cfg(not(windows))]
pub fn brush_delete(_handle: isize) -> bool {
    false
}

/// 当前进程内核句柄数；平台不可测量或调用失败时返回 [`None`]。
#[cfg(windows)]
pub fn process_handle_count() -> Option<u32> {
    // SAFETY: `GetCurrentProcess` 返回伪句柄（永远有效）；`out` 指向栈上 u32。
    unsafe {
        let process = ffi::GetCurrentProcess();
        let mut count: u32 = 0;
        if ffi::GetProcessHandleCount(process, &mut count) == 0 {
            return None;
        }
        Some(count)
    }
}

/// 当前进程 GDI 对象数；平台不可测量或调用失败时返回 [`None`]。
#[cfg(windows)]
pub fn gdi_objects() -> Option<u32> {
    // SAFETY: 伪句柄有效；`GR_GDIOBJECTS = 0`。
    unsafe {
        let process = ffi::GetCurrentProcess();
        let v = ffi::GetGuiResources(process, GR_GDIOBJECTS);
        if v <= 0 {
            None
        } else {
            Some(v as u32)
        }
    }
}

/// 当前进程 User 对象数；平台不可测量或调用失败时返回 [`None`]。
#[cfg(windows)]
pub fn user_objects() -> Option<u32> {
    // SAFETY: 伪句柄有效；`GR_USEROBJECTS = 1`。
    unsafe {
        let process = ffi::GetCurrentProcess();
        let v = ffi::GetGuiResources(process, GR_USEROBJECTS);
        if v <= 0 {
            None
        } else {
            Some(v as u32)
        }
    }
}

/// 当前进程内核句柄数（非 Windows 平台恒为 [`None`]）。
#[cfg(not(windows))]
pub fn process_handle_count() -> Option<u32> {
    None
}

/// 当前进程 GDI 对象数（非 Windows 平台恒为 [`None`]）。
#[cfg(not(windows))]
pub fn gdi_objects() -> Option<u32> {
    None
}

/// 当前进程 User 对象数（非 Windows 平台恒为 [`None`]）。
#[cfg(not(windows))]
pub fn user_objects() -> Option<u32> {
    None
}
