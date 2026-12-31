//! 授权中心 P1 共用的本机落盘 / 进程探测 / 系统钥匙串 / 终端启动小工具。
//!
//! 纪律：这里只放**与具体服务无关**的薄封装；服务专属路径、格式与端点均在
//! `adapters/<service>.rs` 内。所有可注入点（进程探测、终端启动）都在 `mod.rs`
//! 以函数参数形式提供，测试不依赖真机状态。

use std::path::Path;

/// 写文件（需要时创建父目录）。Unix 上尽力设为 `0600`（凭据快照最小权限）。
pub fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("buddy-switch-tmp");
    #[cfg(test)]
    if !crate::modules::config::fixture_allows(path) || !crate::modules::config::fixture_allows(&tmp) {
        return Err("测试写入路径超出夹具目录".into());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败 {}: {e}", parent.display()))?;
    }
    // 先写同目录临时文件再改名，避免半截文件落进原生槽。
    std::fs::write(&tmp, bytes).map_err(|e| format!("写入失败 {}: {e}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("替换失败 {}: {e}", path.display())
    })
}

/// 读 JSON 文件：不存在 → `Ok(None)`；存在但解析失败 → `Err`。
pub fn read_json(path: &Path) -> Result<Option<serde_json::Value>, String> {
    #[cfg(test)]
    if !crate::modules::config::fixture_allows(path) {
        return Err("测试读取路径超出夹具目录".into());
    }
    match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok(None),
        Ok(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| format!("解析失败 {}: {e}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("读取失败 {}: {error}", path.display())),
    }
}

/// 环境变量（trim 后非空才认）。
pub fn env_nonempty(key: &str) -> Option<String> {
    // 原生适配器的专属目录优先于 HOME。注入夹具时不继承宿主的 DSH、
    // Kimi、Claude、CodeBuddy 目录或 WSL 状态；生产路径选择保持原样。
    #[cfg(test)]
    if crate::modules::config::fixture_home().is_some() {
        return None;
    }
    std::env::var(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// 终端启动描述（由 adapter 构造，`mod.rs` 负责真正启动；测试注入假启动器）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalLaunch {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub display: String,
}

/// 启动终端（生产路径）。Windows：`cmd /C start` 新开一个窗口执行 `program`，
/// 让用户在交互式终端里完成 CLI 登录；成功 = 已成功创建子进程。
pub fn launch_terminal(launch: &TerminalLaunch) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NEW_CONSOLE：新开控制台窗口，不劫持当前进程的标准流。
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        let mut cmd = std::process::Command::new(&launch.program);
        cmd.args(&launch.args);
        for (key, value) in &launch.env {
            cmd.env(key, value);
        }
        cmd.creation_flags(CREATE_NEW_CONSOLE);
        cmd.spawn()
            .map_err(|e| format!("启动终端失败（{}）: {e}", launch.program))?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let mut cmd = std::process::Command::new(&launch.program);
        cmd.args(&launch.args);
        for (key, value) in &launch.env {
            cmd.env(key, value);
        }
        cmd.spawn()
            .map_err(|e| format!("启动终端失败（{}）: {e}", launch.program))?;
        Ok(())
    }
}

// ─────────────────────────── 系统钥匙串（Windows Credential Manager） ───────────────────────────

/// `ERROR_NOT_FOUND`（winerror.h 1168）：CredReadW / CredDeleteW 找不到目标条目。
#[cfg(windows)]
const ERROR_NOT_FOUND: i32 = 1168;

/// 读 Windows 凭据管理器的通用凭据。`Ok(None)` = 没有该条目（`ERROR_NOT_FOUND`）；
/// 其余失败（拒绝访问等）如实返回 `Err`。
#[cfg(windows)]
pub fn wincred_read(target: &str) -> Result<Option<Vec<u8>>, String> {
    #[cfg(test)]
    assert!(target.starts_with("buddy-switch:test:"), "单测只允许独立的测试槽位");
    let name: Vec<u16> = target.encode_utf16().chain([0u16]).collect();
    let mut cred: *mut CredentialW = core::ptr::null_mut();
    let ok = unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred) };
    if ok == 0 {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_NOT_FOUND) {
            return Ok(None);
        }
        return Err(format!("读取 Windows 凭据管理器失败（{target}）: {error}"));
    }
    let result = unsafe {
        if cred.is_null() {
            Ok(None)
        } else {
            let size = (*cred).blob_size as usize;
            let mut out = vec![0u8; size];
            if size > 0 && !(*cred).blob.is_null() {
                core::ptr::copy_nonoverlapping((*cred).blob, out.as_mut_ptr(), size);
            }
            Ok(Some(out))
        }
    };
    unsafe { CredFree(cred as *mut core::ffi::c_void) };
    result
}

/// 删除通用凭据（幂等：条目不存在也算成功）。
#[cfg(windows)]
pub fn wincred_delete(target: &str) -> Result<(), String> {
    #[cfg(test)]
    assert!(target.starts_with("buddy-switch:test:"), "单测只允许独立的测试槽位");
    let name: Vec<u16> = target.encode_utf16().chain([0u16]).collect();
    let ok = unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) };
    if ok != 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    if error.raw_os_error() == Some(ERROR_NOT_FOUND) {
        return Ok(());
    }
    Err(format!("删除 Windows 凭据管理器条目失败（{target}）: {error}"))
}

/// 写通用凭据（`CRED_PERSIST_LOCAL_MACHINE`）。`CredWriteW` 内部复制 blob。
#[cfg(windows)]
pub fn wincred_write(target: &str, secret: &[u8]) -> Result<(), String> {
    #[cfg(test)]
    assert!(target.starts_with("buddy-switch:test:"), "单测只允许独立的测试槽位");
    let mut name: Vec<u16> = target.encode_utf16().chain([0u16]).collect();
    let mut blob = secret.to_vec();
    let mut credential = CredentialW {
        flags: 0,
        credential_type: CRED_TYPE_GENERIC,
        target_name: name.as_mut_ptr(),
        comment: core::ptr::null_mut(),
        last_written: FileTime { low: 0, high: 0 },
        blob_size: blob.len() as u32,
        blob: blob.as_mut_ptr(),
        persist: CRED_PERSIST_LOCAL_MACHINE,
        attribute_count: 0,
        attributes: core::ptr::null_mut(),
        target_alias: core::ptr::null_mut(),
    };
    let ok = unsafe { CredWriteW(&mut credential, 0) };
    if ok == 0 {
        return Err(format!("写入 Windows 凭据管理器失败（{target}）"));
    }
    Ok(())
}

#[cfg(windows)]
const CRED_TYPE_GENERIC: u32 = 1;
#[cfg(windows)]
const CRED_PERSIST_LOCAL_MACHINE: u32 = 2;

#[cfg(windows)]
#[repr(C)]
struct FileTime {
    low: u32,
    high: u32,
}

/// `CREDENTIALW`（wincred.h）；字段顺序与 `crypto_at_rest::wincred` 保持同款 ABI。
#[cfg(windows)]
#[repr(C)]
struct CredentialW {
    flags: u32,
    credential_type: u32,
    target_name: *mut u16,
    comment: *mut u16,
    last_written: FileTime,
    blob_size: u32,
    blob: *mut u8,
    persist: u32,
    attribute_count: u32,
    attributes: *mut core::ffi::c_void,
    target_alias: *mut u16,
}

#[cfg(windows)]
#[link(name = "advapi32")]
extern "system" {
    fn CredReadW(
        target: *const u16,
        credential_type: u32,
        flags: u32,
        credential: *mut *mut CredentialW,
    ) -> i32;
    fn CredWriteW(credential: *mut CredentialW, flags: u32) -> i32;
    fn CredDeleteW(target_name: *const u16, credential_type: u32, flags: u32) -> i32;
    fn CredFree(buffer: *mut core::ffi::c_void);
}

/// 非 Windows：钥匙串适配器明确报告「仅 Windows 可用」。
#[cfg(not(windows))]
pub fn wincred_read(_target: &str) -> Result<Option<Vec<u8>>, String> {
    Err("系统钥匙串读写仅在 Windows 桌面可用".to_string())
}

#[cfg(not(windows))]
pub fn wincred_write(_target: &str, _secret: &[u8]) -> Result<(), String> {
    Err("系统钥匙串读写仅在 Windows 桌面可用".to_string())
}

#[cfg(not(windows))]
pub fn wincred_delete(_target: &str) -> Result<(), String> {
    Err("系统钥匙串读写仅在 Windows 桌面可用".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_file_creates_parents_and_replaces_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a").join("b").join("slot.json");
        write_file(&path, b"{\"v\":1}").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"v\":1}");
        write_file(&path, b"{\"v\":2}").unwrap();
        assert_eq!(read_json(&path).unwrap().unwrap()["v"], 2);
        assert!(read_json(&dir.path().join("missing.json")).unwrap().is_none());
    }

    /// 真机 Windows 凭据管理器往返：唯一 target（**不碰任何真实服务槽位**）写 → 读 →
    /// 覆盖 → 删 → 读空 → 重复删除幂等。非 Windows 由 `#[cfg(windows)]` 排除。
    #[cfg(windows)]
    #[test]
    #[ignore = "真实 WinCred 往返，仅在一次性 Windows 测试用户中显式执行"]
    fn wincred_roundtrip_with_unique_target() {
        let target = format!("buddy-switch:test:{}", uuid::Uuid::new_v4());
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = wincred_delete(&self.0);
            }
        }
        let _cleanup = Cleanup(target.clone());

        assert!(
            wincred_read(&target).expect("读不存在的条目应为 Ok(None)").is_none(),
            "唯一测试 target 不应预先存在"
        );
        let first = br#"{"token":{"access_token":"at-1"}}"#;
        wincred_write(&target, first).expect("写入凭据");
        assert_eq!(
            wincred_read(&target).expect("读取").as_deref(),
            Some(&first[..]),
            "写入后读回字节必须一致"
        );
        let second = "第二轮-覆盖-中文".as_bytes();
        wincred_write(&target, second).expect("覆盖写");
        assert_eq!(
            wincred_read(&target).expect("读取覆盖值").as_deref(),
            Some(second)
        );
        wincred_delete(&target).expect("删除");
        assert!(wincred_read(&target).expect("删除后读取").is_none());
        wincred_delete(&target).expect("重复删除幂等");
    }
}
