//! 进程控制：检测、关闭、启动 WorkBuddy。
//!
//! 对照 server.py `is_workbuddy_running` / `_wait_process_gone` /
//! `close_workbuddy` / `launch_workbuddy`。
//!
//! **region 化**：新增 `*_for(region, …)` 变体，与国内版（CN）完全隔离
//! （含 App 路径缓存分文件）。旧 CN 签名保留为薄包装，内部转调 `Region::Cn`，
//! 保证 P0-1「CN 行为零变化」。
//!
//! **两类基名必须区分**（历史缺陷根因）：
//! - **产品名**（有空格，如 `WorkBuddy AI`）：注册表 `DisplayName`、macOS
//!   `.app` bundle 名、UA 产品 token —— 见 [`region_app_stems`]。
//! - **映像名 / 可执行文件名 / 安装目录名**（国际版**无空格**，实测
//!   `D:\Program Files\WorkBuddyAI\WorkBuddyAI.exe`）—— 见 [`region_image_stems`]。
//!
//! 曾把「产品名」当成「映像名」去匹配，导致国际版明明已安装/运行却被判
//! `installed=false` / `running=false`。

// Windows 映像名/路径辅助在非 Windows 上只供单测使用。
#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use crate::modules::region::Region;

// macOS 的 app 路径解析收敛在本模块内（`macos_workbuddy_app_path_*`），不再回引 auth_file。
#[cfg(not(target_os = "macos"))]
use crate::modules::auth_file;
#[cfg(any(target_os = "windows", target_os = "macos"))]
use crate::modules::config;

// ---------------------------------------------------------------------------
// region 描述（进程/应用基名）
// ---------------------------------------------------------------------------

/// region 的**产品/应用名**基名（不含扩展名，**有空格**形态）。
///
/// 仅用于「产品名」语义的场合：注册表 Uninstall `DisplayName` 匹配、macOS
/// `.app` bundle 名、UA 产品 token 等——实测均为有空格形态（Global
/// `WorkBuddy AI`）。**不要**把它当作进程映像名或可执行文件名使用：国际版
/// 进程映像 / 安装目录 / 可执行文件实测是**无空格**的 `WorkBuddyAI`
/// （见 [`region_image_stems`]），混淆二者正是历史缺陷的成因。
///
/// - CN：`WorkBuddy` / `CodeBuddy`（既有行为，原值不变）。
/// - Global：`WorkBuddy AI` / `CodeBuddy AI`。
pub fn region_app_stems(region: Region) -> &'static [&'static str] {
    match region {
        Region::Cn => &["WorkBuddy", "CodeBuddy"],
        Region::Global => &["WorkBuddy AI", "CodeBuddy AI"],
    }
}

/// region 的**进程映像名 / 可执行文件名 / 安装目录名**基名（不含扩展名）。
///
/// 与 [`region_app_stems`]（产品名）严格区分：国内版两者同形；国际版实测
/// 映像 / 安装目录 / 可执行文件为**无空格**的 `WorkBuddyAI` / `CodeBuddyAI`
/// （`D:\Program Files\WorkBuddyAI\WorkBuddyAI.exe`，而产物名是 `WorkBuddy AI`）。
/// 同时保留有空格旧形态作为**超集**兼容，不改变「精确匹配、禁止子串」的语义。
///
/// - CN：`WorkBuddy` / `WorkBuddy-app` / `CodeBuddy`。`WorkBuddy-app` 是
///   5.13.1 起版本化安装布局（`versions\<ver>\WorkBuddy-app.exe`）的真实映像名：
///   漏了它，`tasklist` 一条也匹配不到 ⇒ 关闭被当成「本来就没在跑」返回成功。
/// - Global：`WorkBuddyAI` / `CodeBuddyAI` / `WorkBuddy AI` / `CodeBuddy AI`。
///
/// **仍然是精确匹配**：新增名字必须写进这张表，不能改成前缀/子串匹配 —— 后者会让
/// `workbuddy-switch.exe` 这类同族第三方工具被误杀（见
/// [`is_workbuddy_image_name_for`] 的护栏单测）。
pub(crate) fn region_image_stems(region: Region) -> &'static [&'static str] {
    match region {
        Region::Cn => &["WorkBuddy", "WorkBuddy-app", "CodeBuddy"],
        Region::Global => &["WorkBuddyAI", "CodeBuddyAI", "WorkBuddy AI", "CodeBuddy AI"],
    }
}

/// 该 region **可作为启动目标**的映像名（安装根目录里的启动器）。
///
/// 与 [`region_image_stems`] 的差别只在 CN 的 `WorkBuddy-app`：它是 5.13.1
/// 版本化目录（`versions\<ver>\WorkBuddy-app.exe`）里的主程序，**不是启动器**。
/// 进程识别/关闭必须认它（issue #289），但启动仍应交给安装根目录的启动器 ——
/// 启动器负责更新检查与单实例拉起，直接启动版本化 exe 会绕过这套流程。
pub(crate) fn region_launch_stems(region: Region) -> &'static [&'static str] {
    match region {
        Region::Cn => &["WorkBuddy", "CodeBuddy"],
        Region::Global => &["WorkBuddyAI", "CodeBuddyAI", "WorkBuddy AI", "CodeBuddy AI"],
    }
}

/// region 的 **at-rest 取钥探针**可执行文件名基名（不含扩展名）。
///
/// 与 [`region_launch_stems`] 严格区分用途：探针要起的是**带 Electron 运行时的主程序**
/// （5.13.1 起在 `versions\<ver>\WorkBuddy-app.exe`，at-rest 标记
/// `electron_browser_workbuddy_storage` 就在它里面）；启动目标必须是安装根目录的启动器。
/// 两张表不能共用：启动器选错只是拉起方式问题，探针选错则拿不到 `atRestSecretKey`，
/// 回捕报 probe-failed（issue #289）。
///
/// CN 含 `WorkBuddy-app`（版本化主程序）；Global 无版本化改名，与映像表一致。
pub(crate) fn region_probe_stems(region: Region) -> &'static [&'static str] {
    match region {
        Region::Cn => &["WorkBuddy", "WorkBuddy-app", "CodeBuddy"],
        Region::Global => region_image_stems(region),
    }
}

// ---------------------------------------------------------------------------
// 子进程执行基础设施
// ---------------------------------------------------------------------------

/// 创建子进程命令。Windows 上加 CREATE_NO_WINDOW，避免每次执行 tasklist/powershell
/// 等控制台命令时闪出 cmd 黑窗口（GUI 应用卡顿/跳动的主因）。
pub(crate) fn cmd_builder(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

/// 运行命令并等待退出，超时则 kill 并返回 None（对应 Python `subprocess.run(timeout=...)`）。
///
/// 注意：stdout/stderr 必须与等待并发读取——先等退出再读会在输出超过
/// 64KB 管道缓冲时死锁（`ps -axo` 全量输出在进程多的机器上很容易超过），
/// 子进程写满阻塞永不退出，最终被超时 kill 并返回 None。
pub(crate) fn run_cmd_timeout(program: &str, args: &[&str], timeout_secs: u64) -> Option<Output> {
    run_cmd_timeout_full(program, args, None, None, timeout_secs)
}

/// [`run_cmd_timeout`] 的**完整形态**：额外支持从 stdin 灌入固定字节、并指定工作目录。
///
/// ## 为什么需要它（而不是让调用方自己 `Command::new`）
///
/// 「超时 + 并发读取 stdout/stderr」这套编排在本仓只有这一份实现，而它踩过的坑
/// （先 wait 后 read ⇒ 管道写满死锁）**每重写一遍都会再踩一次**。Qoder 的原生风控桥
/// （`modules/qoder/native.rs`）需要 stdin（`{"account": …}`）与 cwd（组件按自身目录找
/// 依赖），所以这里把两件事做成**参数**，而不是让调用方复制一份读线程编排。
///
/// `stdin_bytes = None` ⇒ 不给子进程 stdin（与 [`run_cmd_timeout`] 等价）。
pub(crate) fn run_cmd_timeout_full(
    program: impl AsRef<std::ffi::OsStr>,
    args: &[&str],
    stdin_bytes: Option<&[u8]>,
    cwd: Option<&Path>,
    timeout_secs: u64,
) -> Option<Output> {
    use std::io::Write;

    let mut command = cmd_builder(program);
    command
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if stdin_bytes.is_some() {
        command.stdin(Stdio::piped());
    }
    if let Some(dir) = cwd {
        command.current_dir(dir);
    }
    let mut child = command.spawn().ok()?;

    // stdin 必须**立刻写完并关闭**：组件读到 EOF 才会开始干活，不关就会等到超时。
    if let Some(bytes) = stdin_bytes {
        if let Some(mut sink) = child.stdin.take() {
            let _ = sink.write_all(bytes);
            // sink 在此 drop ⇒ 关闭管道。
        }
    }

    let mut stdout = child.stdout.take()?;
    let mut stderr = child.stderr.take()?;

    let out_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf);
        buf
    });

    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    let mut status = None;
    while status.is_none() {
        match child.try_wait() {
            Ok(Some(s)) => status = Some(s),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    // 管道随进程退出关闭，读线程随即结束。
                    return None;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => return None,
        }
    }
    let out = out_reader.join().unwrap_or_default();
    let err = err_reader.join().unwrap_or_default();
    Some(Output {
        status: status.unwrap(),
        stdout: out,
        stderr: err,
    })
}

// ---------------------------------------------------------------------------
// 映像名辅助（平台无关，纯函数）
// ---------------------------------------------------------------------------

fn image_stem(name: &str) -> &str {
    let name = name.trim();
    if name.len() < 4 {
        return name;
    }
    // ⚠️ 不能用 `&name[name.len() - 4..]` 直接切片：`.exe` 是 4 个 ASCII 字节，但名下
    //    可能有多字节字符且**不以 `.exe` 结尾**（CJK 进程名、无扩展名的映像）⇒ 切在
    //    半个字符上会 panic（实测 `"记事"`：`start byte index 2 is not a char boundary`）。
    //    进程快照会遍历**全机**进程，这条路径不能再假设「名字总是 ASCII + .exe」。
    //    `get` 在非字符边界返回 `None` ⇒ 原样返回；`suffix` 取到时边界必然合法。
    match name.get(name.len() - 4..) {
        Some(suffix) if suffix.eq_ignore_ascii_case(".exe") => name[..name.len() - 4].trim(),
        _ => name,
    }
}

/// Windows 路径可能含 `\`；在非 Windows 上 `Path::file_name` 不会按 `\` 切分。
fn image_name_from_path_str(s: &str) -> &str {
    s.rsplit(['\\', '/']).next().unwrap_or(s).trim()
}

/// 本工具自身的映像名（忽略 .exe、大小写）。
///
/// 只认**本项目自己**的映像名。每个调用点都把它用作**排除条件**
/// （「这不是 WorkBuddy 目标，别碰」），方向偏向「不碰」而不是「误杀」。
///
/// **不要在这里列举别的工具的名字**（曾经列过几个同族名字，已删）：所有调用点的
/// **最终判据**都是精确匹配 —— [`is_workbuddy_image_name_for`] 要求与区域映像名表
/// （`WorkBuddy` / `CodeBuddy` / `WorkBuddyAI` / `CodeBuddy AI` …）**逐字相等**，
/// `codebuddy_cn_ide::is_codebuddy_cn_windows_exe` 同样要求 stem 恰为 `CodeBuddy CN`
/// （或位于 `CodeBuddy CN\` 目录下的 `CodeBuddy.exe`）。⇒ 任何第三方工具都命中不了
/// 这两个判据，逐一列举既无必要，也会让本项目与其它项目产生**文字上的耦合**。
/// 对应的护栏见单测 `workbuddy_image_name_is_exact_not_substring`。
pub(crate) fn is_self_image_name(name: &str) -> bool {
    let stem = image_stem(image_name_from_path_str(name));
    stem.eq_ignore_ascii_case("buddy-switch") || stem.eq_ignore_ascii_case("BuddySwitch")
}

/// 精确匹配该 region 的 WorkBuddy / CodeBuddy **映像**（禁止子串命中
/// workbuddy-switch）。国际版同时覆盖无空格映像名（`WorkBuddyAI`）与有空格
/// 旧形态（`WorkBuddy AI`）。
pub(crate) fn is_workbuddy_image_name_for(region: Region, name: &str) -> bool {
    let stem = image_stem(image_name_from_path_str(name));
    region_image_stems(region)
        .iter()
        .any(|stem_name| stem.eq_ignore_ascii_case(stem_name))
}

/// CN 精确匹配 WorkBuddy / CodeBuddy 映像（旧签名，仅供单测使用）。
#[cfg(test)]
fn is_workbuddy_image_name(name: &str) -> bool {
    is_workbuddy_image_name_for(Region::Cn, name)
}

pub(crate) fn is_crashpad_helper_name(name: &str) -> bool {
    image_name_from_path_str(name)
        .to_ascii_lowercase()
        .contains("crashpad_handler")
}

/// 解析卸载项 DisplayIcon：去掉引号和可选的 `,0` 图标索引。
pub(crate) fn parse_windows_display_icon(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let path = if let Some(rest) = s.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            rest[..end].trim()
        } else {
            rest.trim().trim_matches('"').trim()
        }
    } else {
        s.trim_matches('"').trim()
    };
    let path = if let Some((p, idx)) = path.rsplit_once(',') {
        if idx.trim().parse::<i32>().is_ok() {
            p.trim().trim_matches('"').trim()
        } else {
            path
        }
    } else {
        path
    };
    if path.is_empty() {
        None
    } else {
        Some(path.to_string())
    }
}

/// 安装目录名候选（region 化）：国内版保持既有四类；国际版额外覆盖实测的
/// 无空格目录名 `WorkBuddyAI` / `CodeBuddyAI`（真实安装位置）。
fn install_dir_names(region: Region) -> &'static [&'static str] {
    match region {
        Region::Cn => &["WorkBuddy", "CodeBuddy", "WorkBuddy AI", "CodeBuddy AI"],
        Region::Global => &[
            "WorkBuddy",
            "CodeBuddy",
            "WorkBuddy AI",
            "CodeBuddy AI",
            "WorkBuddyAI",
            "CodeBuddyAI",
        ],
    }
}

/// 安装根目录（不含 exe 文件名）清单，供静态候选拼接与版本化目录在线扫描复用。
fn install_root_dirs(
    region: Region,
    local_appdata: Option<&str>,
    program_files: Option<&str>,
    program_files_x86: Option<&str>,
    username: Option<&str>,
    drives: &[char],
) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let install_dirs = install_dir_names(region);
    let mut push_root = |parts: &[&str]| {
        let root = PathBuf::from(parts.join("\\"));
        if !roots.iter().any(|e| e == &root) {
            roots.push(root);
        }
    };

    if let Some(local) = local_appdata.map(str::trim).filter(|s| !s.is_empty()) {
        for &dir in install_dirs {
            push_root(&[local, "Programs", dir]);
        }
    }
    if let Some(pf) = program_files.map(str::trim).filter(|s| !s.is_empty()) {
        for &dir in install_dirs {
            push_root(&[pf, dir]);
        }
    }
    if let Some(pf86) = program_files_x86.map(str::trim).filter(|s| !s.is_empty()) {
        for &dir in install_dirs {
            push_root(&[pf86, dir]);
        }
    }

    let user = username.map(str::trim).filter(|s| !s.is_empty());
    for drive in drives {
        let letter = drive.to_ascii_uppercase();
        if !letter.is_ascii_alphabetic() {
            continue;
        }
        let root = format!("{letter}:");
        if let Some(user) = user {
            for &dir in install_dirs {
                push_root(&[&root, "Users", user, "AppData", "Local", "Programs", dir]);
            }
        }
        for &dir in install_dirs {
            push_root(&[&root, "Program Files", dir]);
        }
    }
    roots
}

/// region 化的环境变量默认目录 + 盘符扫描候选（不访问文件系统，便于非 Windows 单测）。
///
/// `stems` 决定每个安装目录下拼接哪些 exe 映像名；启动目标语义与探针语义各传各的表
/// （见 [`region_launch_stems`] / [`region_probe_stems`]）。
fn windows_fallback_exe_candidates_with_stems(
    region: Region,
    stems: &[&str],
    local_appdata: Option<&str>,
    program_files: Option<&str>,
    program_files_x86: Option<&str>,
    username: Option<&str>,
    drives: &[char],
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut push = |p: PathBuf| {
        if !out.iter().any(|e| e == &p) {
            out.push(p);
        }
    };
    for root in install_root_dirs(
        region,
        local_appdata,
        program_files,
        program_files_x86,
        username,
        drives,
    ) {
        for stem in stems {
            let mut joined = root.as_os_str().to_os_string();
            joined.push("\\");
            joined.push(stem);
            joined.push(".exe");
            push(PathBuf::from(joined));
        }
    }
    out
}

/// 启动目标语义：只拼根目录启动器映像（不含版本化主程序，理由见
/// [`region_launch_stems`]）。
fn windows_fallback_exe_candidates_for(
    region: Region,
    local_appdata: Option<&str>,
    program_files: Option<&str>,
    program_files_x86: Option<&str>,
    username: Option<&str>,
    drives: &[char],
) -> Vec<PathBuf> {
    windows_fallback_exe_candidates_with_stems(
        region,
        region_launch_stems(region),
        local_appdata,
        program_files,
        program_files_x86,
        username,
        drives,
    )
}

/// CN 环境变量默认目录 + 盘符扫描候选（旧签名，仅供单测使用）。
#[cfg(test)]
fn windows_fallback_exe_candidates(
    local_appdata: Option<&str>,
    program_files: Option<&str>,
    program_files_x86: Option<&str>,
    username: Option<&str>,
    drives: &[char],
) -> Vec<PathBuf> {
    windows_fallback_exe_candidates_for(
        Region::Cn,
        local_appdata,
        program_files,
        program_files_x86,
        username,
        drives,
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowsProcessRow {
    pub(crate) pid: u32,
    pub(crate) name: String,
    pub(crate) exe_path: Option<PathBuf>,
}

/// Windows 进程快照里的 PID → 线程数。
///
/// 这是识别“0 线程内核残留”的唯一事实源。`tasklist` 仍可能列出这类 EPROCESS，
/// 但它没有任何可执行线程，既不能写库，也无法被 `taskkill` 清除。
/// 快照失败必须返回 `None`，由调用方继续 fail-closed，不能降级为空表。
#[cfg(target_os = "windows")]
fn windows_process_snapshot() -> Option<Vec<WindowsSnapshotEntry>> {
    use windows::Win32::Foundation::{CloseHandle, ERROR_NO_MORE_FILES, WIN32_ERROR};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut entries = Vec::new();
    let mut next = unsafe { Process32FirstW(snapshot, &mut entry) };
    let complete = loop {
        match next {
            Ok(()) => {
                // `cntThreads` 是系统快照对线程数的直接观测；0 会在下方过滤。
                entries.push(WindowsSnapshotEntry {
                    pid: entry.th32ProcessID,
                    image: {
                        let raw: Vec<u16> = entry.szExeFile.to_vec();
                        let end = raw.iter().position(|unit| *unit == 0).unwrap_or(raw.len());
                        String::from_utf16_lossy(&raw[..end])
                    },
                    threads: entry.cntThreads,
                });
            }
            Err(error) if WIN32_ERROR::from_error(&error) == Some(ERROR_NO_MORE_FILES) => {
                break true
            }
            Err(_) => break false,
        }
        next = unsafe { Process32NextW(snapshot, &mut entry) };
    };
    unsafe {
        let _ = CloseHandle(snapshot);
    }
    complete.then_some(entries)
}

/// 快照里的一个进程：PID、映像名与线程数。
#[cfg(target_os = "windows")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowsSnapshotEntry {
    pub(crate) pid: u32,
    pub(crate) image: String,
    pub(crate) threads: u32,
}

#[cfg(target_os = "windows")]
fn windows_thread_counts() -> Option<std::collections::HashMap<u32, u32>> {
    Some(
        windows_process_snapshot()?
            .into_iter()
            .map(|entry| (entry.pid, entry.threads))
            .collect(),
    )
}

#[cfg(target_os = "windows")]
fn row_has_live_threads(
    row: &WindowsProcessRow,
    thread_counts: Option<&std::collections::HashMap<u32, u32>>,
) -> bool {
    // 只有明确观测到 0 线程才判死。快照失败、PID 缺失或读取失败都必须
    // fail-closed，避免一次枚举抖动绕过写前守卫。
    thread_counts
        .and_then(|counts| counts.get(&row.pid))
        .copied()
        .map(|threads| threads > 0)
        .unwrap_or(true)
}

#[cfg(target_os = "windows")]
fn filter_windows_rows_with_live_threads(
    rows: &[WindowsProcessRow],
    thread_counts: Option<&std::collections::HashMap<u32, u32>>,
) -> Vec<WindowsProcessRow> {
    rows.iter()
        .filter(|row| row_has_live_threads(row, thread_counts))
        .cloned()
        .collect()
}

#[cfg(target_os = "windows")]
fn close_residual_error(pids: &[u32]) -> String {
    let list = pids
        .iter()
        .map(|pid| pid.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "进程仍在退出中（残留 PID: {list}）。若客户端窗口已全部关闭，这可能是系统驱动暂未回收的 0 线程内核残留，请等待片刻后重试；无需重复手动结束进程。"
    )
}

#[cfg(target_os = "windows")]
fn windows_rows_with_thread_counts(rows: Vec<WindowsProcessRow>) -> Vec<WindowsProcessRow> {
    let counts = windows_thread_counts();
    filter_windows_rows_with_live_threads(&rows, counts.as_ref())
}

/// 按映像名集合判断是否至少存在一个**具有活动线程**的进程。
///
/// Trae 的探测走 `tasklist /NH` 文本匹配，拿不到线程数；这里直接用 ToolHelp
/// 快照（自带映像名与线程数）补足判据，**不再**为每个候选名起 `tasklist`
/// 子进程。快照失败时返回 `None`，调用方必须按 fail-closed 保留原文本匹配结果。
#[cfg(target_os = "windows")]
pub(crate) fn windows_has_live_image(images: &[&str]) -> Option<bool> {
    let entries = windows_process_snapshot()?;
    Some(entries.iter().any(|entry| {
        entry.threads > 0
            && images
                .iter()
                .any(|image| entry.image.eq_ignore_ascii_case(image))
    }))
}

fn parse_simple_csv_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for c in line.chars() {
        match c {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                out.push(std::mem::take(&mut cur));
            }
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

pub(crate) fn parse_tasklist_csv(stdout: &str) -> Vec<WindowsProcessRow> {
    stdout
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with("INFO:") {
                return None;
            }
            let cols = parse_simple_csv_line(line);
            let name = cols.first()?.trim().to_string();
            if name.is_empty() {
                return None;
            }
            let pid = cols.get(1)?.trim().parse::<u32>().ok()?;
            Some(WindowsProcessRow {
                pid,
                name,
                exe_path: None,
            })
        })
        .collect()
}

pub(crate) fn parse_windows_process_rows(stdout: &str) -> Vec<WindowsProcessRow> {
    stdout
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() {
                return None;
            }
            let mut parts = line.splitn(3, '|');
            let pid = parts.next()?.trim().parse::<u32>().ok()?;
            let name = parts.next().unwrap_or("").trim().to_string();
            let path_s = parts.next().unwrap_or("").trim();
            let exe_path = if path_s.is_empty() {
                None
            } else {
                Some(PathBuf::from(path_s))
            };
            Some(WindowsProcessRow {
                pid,
                name,
                exe_path,
            })
        })
        .collect()
}

fn keep_windows_workbuddy_row_for(region: Region, row: &WindowsProcessRow) -> bool {
    let path_s = row
        .exe_path
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let file_name = image_name_from_path_str(&path_s);
    if is_self_image_name(&row.name) || is_self_image_name(file_name) {
        return false;
    }
    if is_crashpad_helper_name(&row.name) || is_crashpad_helper_name(file_name) {
        return false;
    }
    is_workbuddy_image_name_for(region, &row.name) || is_workbuddy_image_name_for(region, file_name)
}

fn filter_windows_workbuddy_rows_for(
    region: Region,
    rows: &[WindowsProcessRow],
) -> Vec<WindowsProcessRow> {
    let mut out = Vec::new();
    for row in rows {
        if !keep_windows_workbuddy_row_for(region, row) {
            continue;
        }
        if out.iter().any(|r: &WindowsProcessRow| r.pid == row.pid) {
            continue;
        }
        out.push(row.clone());
    }
    out
}

/// CN 过滤（旧签名，仅供单测使用）。
#[cfg(test)]
fn filter_windows_workbuddy_rows(rows: &[WindowsProcessRow]) -> Vec<WindowsProcessRow> {
    filter_windows_workbuddy_rows_for(Region::Cn, rows)
}

fn parse_windows_registry_path_lines_for(region: Region, stdout: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let Some(parsed) = parse_windows_display_icon(line) else {
            continue;
        };
        let name = image_name_from_path_str(&parsed);
        if is_self_image_name(name) {
            continue;
        }
        if !name.is_empty() && !is_workbuddy_image_name_for(region, name) {
            continue;
        }
        let pb = PathBuf::from(parsed);
        if !out.iter().any(|e| e == &pb) {
            out.push(pb);
        }
    }
    out
}

/// CN 注册表行解析（旧签名，仅供单测使用）。
#[cfg(test)]
fn parse_windows_registry_path_lines(stdout: &str) -> Vec<PathBuf> {
    parse_windows_registry_path_lines_for(Region::Cn, stdout)
}

/// 路径最后一段基名（忽略 .exe）是否命中给定映像名表。
///
/// 必须用 [`image_name_from_path_str`] 同时按 `\` 与 `/` 切分：`Path::file_name()`
/// 在非 Windows 主机上不把 `\` 当分隔符，否则 Windows 路径的单测会在 Linux/macOS 上误红。
fn exe_file_name_matches(stems: &[&str], path: &Path) -> bool {
    let owned = image_name_from_path_str(&path.to_string_lossy()).to_string();
    let stem = image_stem(&owned);
    stems.iter().any(|name| stem.eq_ignore_ascii_case(name))
}

/// 路径最后一段必须是该 region 的**启动器**映像名（忽略 .exe）。
///
/// 用 [`region_launch_stems`] 而非映像表：`WorkBuddy-app.exe` 能被识别、能关闭，
/// 但不作为启动目标（见该函数的说明）。
fn is_workbuddy_exe_file_name_for(region: Region, path: &Path) -> bool {
    exe_file_name_matches(region_launch_stems(region), path)
}

/// 探针 exe 文件名判定（at-rest 语义）：接受版本化主程序 `WorkBuddy-app.exe`，
/// 与启动器表分开（见 [`region_probe_stems`]）。
fn is_probe_exe_file_name_for(region: Region, path: &Path) -> bool {
    exe_file_name_matches(region_probe_stems(region), path)
}

/// CN exe 文件名判定（旧签名，仅供单测使用）。
#[cfg(test)]
fn is_workbuddy_exe_file_name(path: &Path) -> bool {
    is_workbuddy_exe_file_name_for(Region::Cn, path)
}

#[cfg(target_os = "windows")]
fn is_existing_workbuddy_exe_for(region: Region, path: &Path) -> bool {
    path.is_file() && is_workbuddy_exe_file_name_for(region, path)
}

#[cfg(target_os = "windows")]
fn is_existing_probe_exe_for(region: Region, path: &Path) -> bool {
    path.is_file() && is_probe_exe_file_name_for(region, path)
}

/// 记住已存在的 exe；缓存已是同一路径则不重复写。
#[cfg(target_os = "windows")]
fn persist_workbuddy_exe_for(region: Region, path: &Path) {
    if !is_existing_workbuddy_exe_for(region, path) {
        return;
    }
    if config::load_workbuddy_exe_cache_for(region).as_deref() == Some(path) {
        return;
    }
    let _ = config::save_workbuddy_exe_cache_for(region, path);
}

/// Windows：执行 PowerShell 并取 stdout。
#[cfg(target_os = "windows")]
pub(crate) fn ps_output(script: &str, timeout_secs: u64) -> Option<String> {
    let out = run_cmd_timeout(
        "powershell",
        &["-NoProfile", "-NonInteractive", "-Command", script],
        timeout_secs,
    )?;
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Windows：命令行包含指定标记（大小写不敏感）的 `node.exe` 进程是否在运行。
///
/// 某些客户端（如 CodeBuddy CLI）在 Windows 上只是 `.cmd` 垫片，真实进程是
/// `node.exe <包路径>`；仅按映像名查 `codebuddy.exe` 永远查不到。
///
/// 返回 `None` 表示查询失败；调用方必须按 fail-closed 视作「在运行」处理。
#[cfg(target_os = "windows")]
pub(crate) fn windows_node_command_line_contains(
    marker: &str,
    timeout_secs: u64,
) -> Option<bool> {
    let marker = marker.trim();
    if marker.is_empty() {
        return None;
    }
    let escaped = marker.replace('\'', "''");
    let script = format!(
        "$ErrorActionPreference='Stop'; $hit = Get-CimInstance Win32_Process -Filter \"Name='node.exe'\" | Where-Object {{ $_.CommandLine -and $_.CommandLine.IndexOf('{escaped}', [System.StringComparison]::OrdinalIgnoreCase) -ge 0 }} | Select-Object -First 1; if ($hit) {{ '1' }} else {{ '0' }}"
    );
    let out = ps_output(&script, timeout_secs)?;
    match out.trim() {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn windows_tasklist_image_rows(image: &str) -> Vec<WindowsProcessRow> {
    windows_image_live_rows(image).unwrap_or_default()
}

/// 按映像名匹配并按线程数排除内核残留的候选；`None` 只表示 tasklist 查询失败。
#[cfg(target_os = "windows")]
fn windows_image_live_rows(image: &str) -> Option<Vec<WindowsProcessRow>> {
    let filter = format!("IMAGENAME eq {image}");
    let out = run_cmd_timeout("tasklist", &["/FI", &filter, "/FO", "CSV", "/NH"], 5)?;
    let rows = parse_tasklist_csv(&String::from_utf8_lossy(&out.stdout));
    Some(windows_rows_with_thread_counts(rows))
}

/// 收集该 region 的 WorkBuddy PID（排除本工具、自身 PID 与 crashpad）。
///
/// 数据源见 [`windows_workbuddy_process_rows_checked_for`]：线程快照优先，
/// 失败才逐名 tasklist；映像名以 [`region_image_stems`] 为准（含 5.13.1 的
/// `WorkBuddy-app.exe`）。
///
/// **仅供「显示/轮询判活」使用**：查询失败会降级为空表（= 未运行）。会先关闭进程
/// 再写认证文件的路径必须调用 `checked_for`，见 [`close_workbuddy_windows_for`]。
#[cfg(target_os = "windows")]
fn windows_workbuddy_process_rows_for(region: Region) -> Vec<WindowsProcessRow> {
    windows_workbuddy_process_rows_checked_for(region).unwrap_or_default()
}

/// 收集 WorkBuddy 进程行；**无法给出可信全量**时返回 `None`。
///
/// ## 为什么快照优先（2026-12-14，issue #289）
///
/// 旧实现按 [`region_image_stems`] 逐个跑 `tasklist /FI "IMAGENAME eq X.exe"`：
/// 客户端一旦改名（5.13.1 的 `WorkBuddy-app.exe`），逐名查询必然一条不中，
/// 关闭随后「成功」返回而进程原地不动。Toolhelp 快照一次枚举全部进程 + 线程数，
/// 按映像名过滤，不再依赖「预先猜对每个文件名」，也不再多起 N 个子进程。
///
/// `None` 表示「快照失败，且 tasklist 没能把每个映像名都查成功」——部分成功同样
/// 不可信：漏查的那个名字下可能正好藏着要关的进程。调用方（关闭/判活/写前守卫）
/// 必须按各自的 fail-closed 语义处理，不能当成「没有进程」。
#[cfg(target_os = "windows")]
fn windows_workbuddy_process_rows_checked_for(region: Region) -> Option<Vec<WindowsProcessRow>> {
    if let Some(entries) = windows_process_snapshot() {
        return Some(windows_rows_from_snapshot_for(region, entries));
    }

    let self_pid = std::process::id();
    let mut rows = Vec::new();
    let mut all_queried = true;
    for stem in region_image_stems(region) {
        match windows_image_live_rows(&format!("{stem}.exe")) {
            Some(live) => rows.extend(live),
            None => all_queried = false,
        }
    }
    all_queried.then(|| {
        filter_windows_workbuddy_rows_for(region, &rows)
            .into_iter()
            .filter(|r| r.pid != self_pid)
            .collect()
    })
}

/// 从 Toolhelp 快照筛出该 region 的 WorkBuddy 进程行（**纯函数**，便于单测钉住判定）。
///
/// 保留条件：不是自身 PID、线程数 > 0（排除内核残留 EPROCESS）、映像名精确命中
/// [`region_image_stems`]。`exe_path` 留空 —— 快照不提供路径，需要路径的调用点
/// （启动路径探测）另有自己的枚举。
#[cfg(target_os = "windows")]
fn windows_rows_from_snapshot_for(
    region: Region,
    entries: Vec<WindowsSnapshotEntry>,
) -> Vec<WindowsProcessRow> {
    let self_pid = std::process::id();
    entries
        .into_iter()
        .filter(|entry| {
            entry.pid != self_pid
                && entry.threads > 0
                && is_workbuddy_image_name_for(region, &entry.image)
        })
        .map(|entry| WindowsProcessRow {
            pid: entry.pid,
            name: entry.image,
            exe_path: None,
        })
        .collect()
}

/// 将 CIM/PowerShell 产出的进程行再按线程数过滤一次。
/// CIM 能拿到可执行路径，但不保证与 tasklist 相同地暴露内核残留；关闭与
/// 判活入口必须共用同一判据，不能因为来源不同而让 0 线程幽灵漏过去。
#[cfg(target_os = "windows")]
pub(crate) fn windows_live_process_rows(rows: Vec<WindowsProcessRow>) -> Vec<WindowsProcessRow> {
    windows_rows_with_thread_counts(rows)
}

/// Windows：**一次**全量枚举当前所有 PID。
///
/// 为什么是全量而不是按 PID 过滤：`tasklist` 是**子进程**，每次调用 100~200 ms。
/// 按 PID 过滤要 N 次调用（N = 待观察 PID 数），全量只要 1 次 —— 而 `wait_windows_pids_gone`
/// 每 500 ms 就轮一轮，N×轮数 个子进程会**直接叠加到「切换客户端要等多久」上**。
///
/// 失败返回 `None`（**不是**空集）：调用方据此判定「查询失败」，不得把失败当成「进程已退出」。
#[cfg(target_os = "windows")]
fn windows_running_pids() -> Option<std::collections::HashSet<u32>> {
    let out = run_cmd_timeout("tasklist", &["/FO", "CSV", "/NH"], 5)?;
    let rows = parse_tasklist_csv(&String::from_utf8_lossy(&out.stdout));
    let thread_counts = windows_thread_counts();
    Some(
        rows.iter()
            .filter(|row| row_has_live_threads(row, thread_counts.as_ref()))
            .map(|row| row.pid)
            .collect(),
    )
}

/// 从「当前存活 PID 集合」里筛出仍存活的待观察 PID。
///
/// `running = None` 表示**枚举失败** ⇒ 保守地返回全部（视为仍在运行）。
/// 这条语义是本模块最容易改错的一处：把 `None` 当成「空集」会让一次 `tasklist` 抖动
/// 直接变成「客户端已退出」的误判，随后就会去动它正在写的数据库 / 认证文件。
/// 单独抽成纯函数就是为了让这条语义有**确定性**的测试（不依赖真实子进程）。
#[cfg(target_os = "windows")]
fn alive_pids_from(pids: &[u32], running: Option<&std::collections::HashSet<u32>>) -> Vec<u32> {
    match running {
        Some(set) => pids
            .iter()
            .copied()
            .filter(|pid| set.contains(pid))
            .collect(),
        None => pids.to_vec(),
    }
}

/// 阻塞等待给定 PID 全部退出，返回**超时后仍存活**的 PID（空 = 全部已退出）。
///
/// 语义要点（改这里之前先读）：
/// - **查询失败视为「仍在运行」** —— 宁可多等一个超时，也不能因为一次 `tasklist` 抖动
///   就误判客户端已退出（见 [`alive_pids_from`]）。
/// - 每轮只起**一个**子进程（见 [`windows_running_pids`]），不是每个 PID 一个。
#[cfg(target_os = "windows")]
pub(crate) fn wait_windows_pids_gone(pids: &[u32], timeout: Duration) -> Vec<u32> {
    if pids.is_empty() {
        return Vec::new();
    }
    let deadline = Instant::now() + timeout;
    loop {
        let running = windows_running_pids();
        let alive = alive_pids_from(pids, running.as_ref());
        if alive.is_empty() || Instant::now() >= deadline {
            return alive;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Wait using the native ToolHelp snapshot instead of spawning `tasklist` every
/// poll. Missing PIDs are only considered gone after a complete snapshot; a
/// failed snapshot stays fail-closed just like `wait_windows_pids_gone`.
#[cfg(target_os = "windows")]
pub(crate) fn wait_windows_pids_gone_native(pids: &[u32], timeout: Duration) -> Vec<u32> {
    if pids.is_empty() {
        return Vec::new();
    }
    let deadline = Instant::now() + timeout;
    loop {
        let snapshot = windows_process_snapshot();
        let alive = match snapshot {
            Some(entries) => {
                let live: std::collections::HashSet<u32> = entries
                    .into_iter()
                    .filter(|entry| entry.threads > 0)
                    .map(|entry| entry.pid)
                    .collect();
                pids.iter()
                    .copied()
                    .filter(|pid| live.contains(pid))
                    .collect()
            }
            None => pids.to_vec(),
        };
        if alive.is_empty() || Instant::now() >= deadline {
            return alive;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn existing_windows_drives() -> Vec<char> {
    ('A'..='Z')
        .filter(|c| Path::new(&format!(r"{c}:\")).exists())
        .collect()
}

/// 运行中进程探测脚本模板（`__PROCESS_NAMES__` 替换为该 region 的映像名列表）。
#[cfg(target_os = "windows")]
const WINDOWS_PROCESS_SCRIPT: &str = "Get-Process -Name __PROCESS_NAMES__ -ErrorAction SilentlyContinue | \
     ForEach-Object { $p = ''; try { $p = $_.Path } catch {}; '{0}|{1}|{2}' -f $_.Id, $_.ProcessName, $p }";

#[cfg(target_os = "windows")]
fn windows_running_workbuddy_exe_for(region: Region) -> Option<PathBuf> {
    // 只找**启动器**：进程可能跑在 `versions\<ver>\WorkBuddy-app.exe` 上，但启动
    // 目标仍是根目录启动器（见 [`region_launch_stems`]）。
    let names = region_launch_stems(region)
        .iter()
        .map(|stem| format!("'{stem}'"))
        .collect::<Vec<_>>()
        .join(",");
    let script = WINDOWS_PROCESS_SCRIPT.replace("__PROCESS_NAMES__", &names);
    let stdout = ps_output(&script, 5)?;
    for row in filter_windows_workbuddy_rows_for(region, &parse_windows_process_rows(&stdout)) {
        if let Some(p) = row.exe_path {
            if is_existing_workbuddy_exe_for(region, &p) {
                return Some(p);
            }
        }
    }
    None
}

/// 探针专用：运行中进程 Path（含版本化主程序 `WorkBuddy-app.exe`）。
///
/// 运行进程的 Path 是 5.13.x 定位 Electron 主程序最可靠的来源：Electron 主进程
/// 就跑在 `versions\<ver>\WorkBuddy-app.exe` 上（issue #289）。优先返回版本化主程序，
/// 其次回落同 region 其它映像。
#[cfg(target_os = "windows")]
fn windows_running_probe_exe_for(region: Region) -> Option<PathBuf> {
    let names = region_image_stems(region)
        .iter()
        .map(|stem| format!("'{stem}'"))
        .collect::<Vec<_>>()
        .join(",");
    let script = WINDOWS_PROCESS_SCRIPT.replace("__PROCESS_NAMES__", &names);
    let stdout = ps_output(&script, 5)?;
    let rows = filter_windows_workbuddy_rows_for(region, &parse_windows_process_rows(&stdout));
    let app_row = rows.iter().find(|row| {
        row.exe_path.as_ref().is_some_and(|p| {
            image_stem(&image_name_from_path_str(&p.to_string_lossy()))
                .eq_ignore_ascii_case("WorkBuddy-app")
        })
    });
    let chosen = app_row.or_else(|| rows.iter().find(|row| row.exe_path.is_some()));
    if let Some(row) = chosen {
        if let Some(p) = &row.exe_path {
            if is_existing_probe_exe_for(region, p) {
                return Some(p.clone());
            }
        }
    }
    None
}

/// 注册表探测脚本模板（`__APP_EXE_NAMES__` / `__PRODUCT_REGEX__` 按 region 替换）。
#[cfg(target_os = "windows")]
const WINDOWS_REGISTRY_SCRIPT: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
$out = @()
$appNames = @(__APP_EXE_NAMES__)
$appHives = @(
  'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths',
  'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths',
  'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths'
)
foreach ($hive in $appHives) {
  foreach ($n in $appNames) {
    $key = Join-Path $hive $n
    $props = Get-ItemProperty -LiteralPath $key
    if ($props) {
      $def = $props.'(default)'
      if ($def) { $out += [string]$def }
      if ($props.Path) { $out += [string](Join-Path $props.Path $n) }
    }
  }
}
$unHives = @(
  'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall',
  'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall',
  'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall'
)
foreach ($hive in $unHives) {
  Get-ChildItem -LiteralPath $hive | ForEach-Object {
    $dn = $_.GetValue('DisplayName')
    if (-not $dn) { return }
    $dnl = [string]$dn
    # 排除本工具自己的卸载项。其它工具的名字**不在这里列举** —— 下方 Rust 侧
    # 按「精确等于区域映像名」收口，任何第三方工具都进不来（见 is_self_image_name）。
    if ($dnl -match 'buddy-switch|BuddySwitch') { return }
    if ($dnl -notmatch '__PRODUCT_REGEX__') { return }
    $icon = $_.GetValue('DisplayIcon')
    if ($icon) { $out += [string]$icon }
    $loc = $_.GetValue('InstallLocation')
    if ($loc) {
      foreach ($n in $appNames) { $out += [string](Join-Path $loc $n) }
    }
  }
}
$out | ForEach-Object { $_ }
"#;

#[cfg(target_os = "windows")]
fn windows_registry_exe_candidates_with_stems(region: Region, stems: &[&str]) -> Vec<PathBuf> {
    // App Paths 键名 / InstallLocation 拼接用给定映像表：启动目标传启动器表，
    // 探针传探针表（含版本化主程序 `WorkBuddy-app.exe`，issue #289）。
    let exe_names = stems
        .iter()
        .map(|stem| format!("'{stem}.exe'"))
        .collect::<Vec<_>>()
        .join(",");
    // Uninstall `DisplayName` 用**产品名**（有空格），故仍取自 region_app_stems。
    let product_regex = region_app_stems(region).join("|");
    let script = WINDOWS_REGISTRY_SCRIPT
        .replace("__APP_EXE_NAMES__", &exe_names)
        .replace("__PRODUCT_REGEX__", &product_regex);
    let Some(stdout) = ps_output(&script, 8) else {
        return Vec::new();
    };
    parse_windows_registry_path_lines_for(region, &stdout)
}

#[cfg(target_os = "windows")]
fn windows_registry_exe_candidates_for(region: Region) -> Vec<PathBuf> {
    windows_registry_exe_candidates_with_stems(region, region_launch_stems(region))
}

/// Windows：按 region 动态查找 WorkBuddy 可执行文件路径。
///
/// 顺序：运行中进程 Path → 上次成功路径缓存 → 注册表 App Paths / Uninstall
/// （含 WOW6432Node、DisplayIcon）→ LOCALAPPDATA/Program Files 与各盘符常见目录。
/// 命中且文件存在则写入该 region 的缓存；缓存指向丢失文件则丢弃。
#[cfg(target_os = "windows")]
pub fn windows_workbuddy_exe_path_for(region: Region) -> Option<PathBuf> {
    if let Some(p) = windows_running_workbuddy_exe_for(region) {
        persist_workbuddy_exe_for(region, &p);
        return Some(p);
    }

    if let Some(cached) = config::load_workbuddy_exe_cache_for(region) {
        if is_existing_workbuddy_exe_for(region, &cached) {
            return Some(cached);
        }
        config::clear_workbuddy_exe_cache_for(region);
    }

    for p in windows_registry_exe_candidates_for(region) {
        if is_existing_workbuddy_exe_for(region, &p) {
            persist_workbuddy_exe_for(region, &p);
            return Some(p);
        }
    }

    let local = std::env::var("LOCALAPPDATA").ok();
    let pf = std::env::var("PROGRAMFILES").ok();
    let pf86 = std::env::var("PROGRAMFILES(X86)").ok();
    let user = std::env::var("USERNAME").ok();
    let drives = existing_windows_drives();
    let candidates = windows_fallback_exe_candidates_for(
        region,
        local.as_deref(),
        pf.as_deref(),
        pf86.as_deref(),
        user.as_deref(),
        &drives,
    );
    for p in candidates {
        if is_existing_workbuddy_exe_for(region, &p) {
            persist_workbuddy_exe_for(region, &p);
            return Some(p);
        }
    }
    None
}

/// 在线扫描各安装根目录下 `versions\<ver>\WorkBuddy-app.exe` 版本化主程序。
///
/// 版本号目录名无法离线拼出，故只在解析侧读目录；读不到/目录不存在时返回空。
fn glob_versions_app_exes(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in roots {
        let Ok(versions) = std::fs::read_dir(root.join("versions")) else {
            continue;
        };
        for entry in versions.flatten() {
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if !is_dir {
                continue;
            }
            let candidate = entry.path().join("WorkBuddy-app.exe");
            if candidate.is_file() && !out.iter().any(|e| e == &candidate) {
                out.push(candidate);
            }
        }
    }
    out
}

/// Windows：at-rest 取钥探针专用 exe 动态查找（与启动目标表分离，issue #289）。
///
/// 顺序：运行中进程 Path（含版本化主程序）→ 上次成功路径缓存（按探针表校验）→
/// 注册表 App Paths / Uninstall → 常见安装根目录 → 在线扫描 `versions\*\WorkBuddy-app.exe`。
/// 启动器表 [`region_launch_stems`] 的启动语义不受影响。
#[cfg(target_os = "windows")]
pub fn windows_workbuddy_probe_exe_path_for(region: Region) -> Option<PathBuf> {
    if let Some(p) = windows_running_probe_exe_for(region) {
        persist_workbuddy_exe_for(region, &p);
        return Some(p);
    }

    if let Some(cached) = config::load_workbuddy_exe_cache_for(region) {
        if is_existing_probe_exe_for(region, &cached) {
            return Some(cached);
        }
        config::clear_workbuddy_exe_cache_for(region);
    }

    for p in windows_registry_exe_candidates_with_stems(region, region_probe_stems(region)) {
        if is_existing_probe_exe_for(region, &p) {
            persist_workbuddy_exe_for(region, &p);
            return Some(p);
        }
    }

    let local = std::env::var("LOCALAPPDATA").ok();
    let pf = std::env::var("PROGRAMFILES").ok();
    let pf86 = std::env::var("PROGRAMFILES(X86)").ok();
    let user = std::env::var("USERNAME").ok();
    let drives = existing_windows_drives();

    let static_candidates = windows_fallback_exe_candidates_with_stems(
        region,
        region_probe_stems(region),
        local.as_deref(),
        pf.as_deref(),
        pf86.as_deref(),
        user.as_deref(),
        &drives,
    );
    for p in static_candidates {
        if is_existing_probe_exe_for(region, &p) {
            persist_workbuddy_exe_for(region, &p);
            return Some(p);
        }
    }

    let roots = install_root_dirs(
        region,
        local.as_deref(),
        pf.as_deref(),
        pf86.as_deref(),
        user.as_deref(),
        &drives,
    );
    for p in glob_versions_app_exes(&roots) {
        if is_existing_probe_exe_for(region, &p) {
            persist_workbuddy_exe_for(region, &p);
            return Some(p);
        }
    }
    None
}

/// CN：动态查找 WorkBuddy 可执行文件路径（旧签名，行为不变）。
#[cfg(target_os = "windows")]
pub fn windows_workbuddy_exe_path() -> Option<PathBuf> {
    windows_workbuddy_exe_path_for(Region::Cn)
}

// ---------------------------------------------------------------------------
// macOS：进程枚举 / 关闭 / 启动 / app 路径动态探测
//
// 本地不变量（对齐 Windows 进程契约的自我约束，注释只描述本地规则）：
// - 一律用 `ps -axo pid=,args=` 全量输出，在 Rust 内做**大小写敏感**子串匹配；
//   不直接裸用 pgrep/pkill 字符串（pgrep -f 是大小写不敏感子串匹配，会把命令行
//   里恰好引用路径的无关进程一并命中，实测不可靠）。
// - 排除自身 pid 与 args 含 `buddy-switch` / `BuddySwitch` 的 PID（自排除；
//   前者按子串匹配，已覆盖所有以它结尾的同族名字，无需逐一列举）。
// - 「主进程（GUI）」= argv 含 `<app>/Contents/MacOS/`，仅用于 footer「运行中」
//   语义与启动成功校验；「包内任意进程」= argv 含 `<app>`（含 Contents/MacOS 与
//   Contents/Resources 下的守护子进程），用于 close 的最终清杀与 launch 前的保险
//   清杀（释放目标应用持有的 single-instance launcher 位）。
// - 包内清杀只按 PID 枚举后 `kill -9 <pid>...` 批量，不按名称子串匹配。
// ---------------------------------------------------------------------------

/// 优雅退出用的目标 bundle id（实测正确 id；曾用/错误 id 不是它）。
#[cfg(target_os = "macos")]
fn macos_quit_bundle_id(region: Region) -> &'static str {
    match region {
        Region::Cn => "com.tencent.workbuddy.mac",
        Region::Global => "com.tencent.workbuddy.ai.mac",
    }
}

/// 主进程层字面量回退（路径探测失败时使用）。
#[cfg(target_os = "macos")]
fn macos_main_literal_suffixes(region: Region) -> &'static [&'static str] {
    match region {
        Region::Cn => &[
            "WorkBuddy.app/Contents/MacOS",
            "CodeBuddy.app/Contents/MacOS",
        ],
        Region::Global => &[
            "WorkBuddy AI.app/Contents/MacOS",
            "CodeBuddy AI.app/Contents/MacOS",
        ],
    }
}

/// 包内层字面量回退（含全小写变体，防用户把 .app 目录改名为小写）。
#[cfg(target_os = "macos")]
fn macos_bundle_literal_names(region: Region) -> &'static [&'static str] {
    match region {
        Region::Cn => &[
            "WorkBuddy.app",
            "CodeBuddy.app",
            "workbuddy.app",
            "codebuddy.app",
        ],
        Region::Global => &[
            "WorkBuddy AI.app",
            "CodeBuddy AI.app",
            "workbuddy ai.app",
            "codebuddy ai.app",
        ],
    }
}

/// 解析单行 `ps -axo pid=,args=` 输出为 (pid, args)。
/// ps 输出 pid 列无表头、可能带前导空格，args 保留原始大小写。
#[cfg(target_os = "macos")]
pub(crate) fn parse_ps_row(line: &str) -> Option<(u32, String)> {
    let line = line.trim_start();
    if line.is_empty() {
        return None;
    }
    let split = line.find(|c: char| c.is_whitespace())?;
    let (pid_s, rest) = line.split_at(split);
    let pid = pid_s.trim().parse::<u32>().ok()?;
    let args = rest.trim();
    if args.is_empty() {
        return None;
    }
    Some((pid, args.to_string()))
}

/// args 是否命中任一大小写敏感子串模式。
#[cfg(target_os = "macos")]
fn ps_row_matches_any(args: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|p| args.contains(p.as_str()))
}

/// 从 `ps -axo pid=,args=` 全量输出中收集命中模式的 (pid, args)。
/// 过滤：排除自身 pid；排除 args 含 `buddy-switch` / `BuddySwitch` 的 PID
/// （`buddy-switch` 按子串匹配，已覆盖所有以它结尾的同族名字，无需逐一列举）。
/// 结果按 pid 去重。残留误杀面仅剩「用户进程的 args 主动引用目标 .app 路径」
/// 这一刻意场景（对齐 Windows 契约记录的残余风险）。
#[cfg(target_os = "macos")]
pub(crate) fn filter_ps_rows(
    stdout: &str,
    patterns: &[String],
    self_pid: u32,
) -> Vec<(u32, String)> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for line in stdout.lines() {
        let Some((pid, args)) = parse_ps_row(line) else {
            continue;
        };
        if pid == self_pid {
            continue;
        }
        if args.contains("buddy-switch") || args.contains("BuddySwitch") {
            continue;
        }
        if !ps_row_matches_any(&args, patterns) {
            continue;
        }
        if seen.insert(pid) {
            out.push((pid, args));
        }
    }
    out
}

/// 主进程层匹配模式：解析到 app 路径时用 `<app>/Contents/MacOS`；
/// 探测失败回退该 region 字面量（含 CodeBuddy 变体）。纯函数。
#[cfg(target_os = "macos")]
fn macos_main_patterns_for(region: Region, resolved_app: Option<&Path>) -> Vec<String> {
    match resolved_app {
        Some(app) => vec![format!("{}/Contents/MacOS", app.display())],
        None => macos_main_literal_suffixes(region)
            .iter()
            .map(|s| s.to_string())
            .collect(),
    }
}

/// CN 主进程层匹配模式（旧签名，仅供单测使用）。
#[cfg(target_os = "macos")]
#[cfg(test)]
fn macos_main_patterns(resolved_app: Option<&Path>) -> Vec<String> {
    macos_main_patterns_for(Region::Cn, resolved_app)
}

/// 包内层匹配模式：解析到 app 路径时用其完整路径；探测失败回退该 region 字面量
/// （WorkBuddy/CodeBuddy 及全小写变体）。纯函数。
#[cfg(target_os = "macos")]
fn macos_bundle_patterns_for(region: Region, resolved_app: Option<&Path>) -> Vec<String> {
    match resolved_app {
        Some(app) => vec![app.display().to_string()],
        None => macos_bundle_literal_names(region)
            .iter()
            .map(|s| s.to_string())
            .collect(),
    }
}

/// CN 包内层匹配模式（旧签名，仅供单测使用）。
#[cfg(target_os = "macos")]
#[cfg(test)]
fn macos_bundle_patterns(resolved_app: Option<&Path>) -> Vec<String> {
    macos_bundle_patterns_for(Region::Cn, resolved_app)
}

#[cfg(target_os = "macos")]
fn ps_all_rows() -> String {
    match run_cmd_timeout("ps", &["-axo", "pid=,args="], 5) {
        Some(out) => String::from_utf8_lossy(&out.stdout).into_owned(),
        None => String::new(),
    }
}

/// 按模式枚举命中进程（含自排除），去重后返回 (pid, args)。
#[cfg(target_os = "macos")]
pub(crate) fn macos_rows_by_patterns(patterns: &[String]) -> Vec<(u32, String)> {
    filter_ps_rows(&ps_all_rows(), patterns, std::process::id())
}

/// 按模式枚举命中 PID（含自排除）。
#[cfg(target_os = "macos")]
pub(crate) fn macos_pids_by_patterns(patterns: &[String]) -> Vec<u32> {
    macos_rows_by_patterns(patterns)
        .into_iter()
        .map(|(pid, _)| pid)
        .collect()
}

/// 从主进程 argv 提取 `.app` bundle 路径。
/// argv 形如 `<dir>/<Name>.app/Contents/MacOS/<binary>`，取首个 `.app/Contents/MacOS`
/// 出现位置、截到 `.app` 结尾。shell 调用层保持薄，不做复杂解析。
#[cfg(target_os = "macos")]
pub(crate) fn extract_app_bundle_from_args(args: &str) -> Option<PathBuf> {
    let idx = args.find(".app/Contents/MacOS")?;
    let path = &args[..idx + 4]; // 含 `.app`
    if path.is_empty() {
        None
    } else {
        Some(PathBuf::from(path))
    }
}

/// macOS app bundle 谓词：目录存在且含 Contents/Info.plist。
#[cfg(target_os = "macos")]
pub(crate) fn is_app_bundle(path: &Path) -> bool {
    path.is_dir() && path.join("Contents").join("Info.plist").is_file()
}

/// `.app` 内可执行体的真实路径（macOS）。
///
/// 名称取自 `Info.plist` 的 `CFBundleExecutable`。该键与包名**不同**：实测两个
/// WorkBuddy bundle 的可执行体均为 `Electron`，按包名拼接得到的路径不存在。
/// 此错误不表现为子进程启动失败，而是被 [`crate::modules::at_rest::fetch_build_key`]
/// 首行的 `exe.exists()` 判为 `ClientMissing`。
///
/// plist 不可读时返回 `None`，由调用方决定回落。
#[cfg(target_os = "macos")]
pub(crate) fn bundle_executable(app: &Path) -> Option<PathBuf> {
    let plist = app.join("Contents").join("Info.plist");
    let name = crate::modules::identity::read_bundle_executable(&plist)?;
    let exe = app.join("Contents").join("MacOS").join(&name);
    // plist 属外部输入。含路径分隔符或 `.` / `..` 的名称会拼出 `Contents/MacOS`
    // 之外的路径；`starts_with` 是词法比较，对 `MacOS/../../x` 仍判真，不可用作护栏。
    let safe = !name.contains('/') && !name.contains('\\') && name != "." && name != "..";
    safe.then_some(exe)
}

/// 该 region 的 app bundle 名（含 CodeBuddy 变体）。
#[cfg(target_os = "macos")]
fn macos_app_bundle_names(region: Region) -> &'static [&'static str] {
    match region {
        Region::Cn => &["WorkBuddy.app", "CodeBuddy.app"],
        Region::Global => &["WorkBuddy AI.app", "CodeBuddy AI.app"],
    }
}

/// 常见安装位置候选：/Applications、~/Applications × 该 region 的 bundle 名。
/// 纯函数（不访问文件系统），供探测与单测复用。
#[cfg(target_os = "macos")]
fn app_bundle_candidates_for(region: Region, home: &Path) -> Vec<PathBuf> {
    let home_apps = home.join("Applications");
    let bases = [Path::new("/Applications"), home_apps.as_path()];
    let mut out = Vec::new();
    for base in bases {
        for &name in macos_app_bundle_names(region) {
            let p = base.join(name);
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

/// CN 常见安装位置候选（旧签名，仅供单测使用）。
#[cfg(target_os = "macos")]
#[cfg(test)]
fn app_bundle_candidates(home: &Path) -> Vec<PathBuf> {
    app_bundle_candidates_for(Region::Cn, home)
}

/// 命中即写该 region 缓存；已是同一路径则不重复写（mac 判 app bundle 目录）。
#[cfg(target_os = "macos")]
fn persist_macos_app_cache_for(region: Region, path: &Path) {
    if !is_app_bundle(path) {
        return;
    }
    if config::load_workbuddy_exe_cache_for(region).as_deref() == Some(path) {
        return;
    }
    let _ = config::save_workbuddy_exe_cache_for(region, path);
}

/// 运行中主进程路径探测：扫主进程层字面量命中行，提取 `.app` 并校验为 bundle。
#[cfg(target_os = "macos")]
fn macos_running_app_path_for(region: Region) -> Option<PathBuf> {
    let patterns = macos_main_patterns_for(region, None);
    for (_pid, args) in macos_rows_by_patterns(&patterns) {
        if let Some(p) = extract_app_bundle_from_args(&args) {
            if is_app_bundle(&p) {
                return Some(p);
            }
        }
    }
    None
}

/// mdfind 按 bundle id 探测应用路径（Spotlight 不可用/未命中则静默跳过）。
#[cfg(target_os = "macos")]
fn macos_mdfind_app_path_for(region: Region) -> Option<PathBuf> {
    let bundle_id = macos_quit_bundle_id(region);
    let query = format!("kMDItemCFBundleIdentifier == '{bundle_id}'c");
    let out = run_cmd_timeout("mdfind", &[query.as_str()], 5)?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    stdout
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(PathBuf::from)
}

/// macOS app 路径动态探测（对齐 Windows 契约风格）。
///
/// 顺序：运行中主进程 → 缓存（mac 判 app bundle 目录）→ 常见位置
/// （/Applications、~/Applications × 该 region bundle 名）→ mdfind bundle id。
/// 命中即写缓存；缓存指向已不存在的 bundle 则丢弃并继续。
/// 全部失败返回 None，由调用方决定默认路径 / 字面量回退。
#[cfg(target_os = "macos")]
fn macos_workbuddy_app_path_resolved_for(region: Region) -> Option<PathBuf> {
    if let Some(p) = macos_running_app_path_for(region) {
        persist_macos_app_cache_for(region, &p);
        return Some(p);
    }
    if let Some(cached) = config::load_workbuddy_exe_cache_for(region) {
        if is_app_bundle(&cached) {
            return Some(cached);
        }
        config::clear_workbuddy_exe_cache_for(region);
    }
    let home = config::home_dir();
    for p in app_bundle_candidates_for(region, &home) {
        if is_app_bundle(&p) {
            persist_macos_app_cache_for(region, &p);
            return Some(p);
        }
    }
    if let Some(p) = macos_mdfind_app_path_for(region) {
        if is_app_bundle(&p) {
            persist_macos_app_cache_for(region, &p);
            return Some(p);
        }
    }
    None
}

/// macOS：解析该 region 的 WorkBuddy app 路径；全部失败回退该 region 默认路径
/// （CN `/Applications/WorkBuddy.app`，Global `/Applications/WorkBuddy AI.app`）。
#[cfg(target_os = "macos")]
pub fn macos_workbuddy_app_path_for(region: Region) -> PathBuf {
    let default_name = match region {
        Region::Cn => "WorkBuddy.app",
        Region::Global => "WorkBuddy AI.app",
    };
    macos_workbuddy_app_path_resolved_for(region)
        .unwrap_or_else(|| PathBuf::from("/Applications").join(default_name))
}

/// macOS：解析 CN WorkBuddy app 路径（旧签名，行为不变）。
#[cfg(target_os = "macos")]
pub fn macos_workbuddy_app_path() -> PathBuf {
    macos_workbuddy_app_path_for(Region::Cn)
}

/// `kill -9` 按 PID 批量强杀；不按字符串匹配。失败仅打日志。
#[cfg(target_os = "macos")]
pub(crate) fn kill_macos_pids(pids: &[u32]) {
    if pids.is_empty() {
        return;
    }
    let owned: Vec<String> = std::iter::once("-9".to_string())
        .chain(pids.iter().map(|pid| pid.to_string()))
        .collect();
    let args: Vec<&str> = owned.iter().map(|s| s.as_str()).collect();
    match run_cmd_timeout("kill", &args, 10) {
        Some(out) if !out.status.success() => {
            eprintln!(
                "[process] kill -9 failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        None => eprintln!("[process] kill -9 timed out"),
        _ => {}
    }
}

/// 轮询等待「按模式命中」的进程集合为空；超时返回仍存活的 pid。
#[cfg(target_os = "macos")]
pub(crate) fn wait_macos_patterns_empty(patterns: &[String], timeout: Duration) -> Vec<u32> {
    if patterns.is_empty() {
        return Vec::new();
    }
    let deadline = Instant::now() + timeout;
    loop {
        let alive = macos_pids_by_patterns(patterns);
        if alive.is_empty() || Instant::now() >= deadline {
            return alive;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// 轮询等待「主进程层」消失；超时返回是否已消失。语义同 `wait_process_gone`，
/// 但使用显式主进程模式，避免每轮重新解析 app 路径。
#[cfg(target_os = "macos")]
pub(crate) fn wait_macos_main_gone(main_patterns: &[String], timeout: Duration) -> bool {
    wait_macos_patterns_empty(main_patterns, timeout).is_empty()
}

/// 关闭 WorkBuddy（macOS）：
/// 1) 用正确 bundle id 发 osascript 优雅退出（失败不阻塞）；
/// 2) 给主进程一段优雅窗口（≤8s）消失；
/// 3) 清杀「包内任意进程」残留（含 Contents/Resources 下守护子进程），释放
///    single-instance launcher 位；
/// 4) 轮询包内集合为空；仍残留则报错（含手动 kill 提示）。
///
/// 注意：**不**以「主进程不在」做早退 —— 仅守护子进程存活的场景必须执行清杀。
#[cfg(target_os = "macos")]
fn close_workbuddy_macos_for(region: Region, timeout_secs: i64) -> Result<(), String> {
    let started = Instant::now();
    let timeout = Duration::from_secs(timeout_secs.max(1) as u64);
    let resolved = macos_workbuddy_app_path_resolved_for(region);
    let main_patterns = macos_main_patterns_for(region, resolved.as_deref());
    let bundle_patterns = macos_bundle_patterns_for(region, resolved.as_deref());
    let remaining = || {
        timeout
            .saturating_sub(started.elapsed())
            .max(Duration::from_millis(100))
    };

    // 1) 优雅退出
    let quit_script = format!("quit app id \"{}\"", macos_quit_bundle_id(region));
    let quit = run_cmd_timeout("osascript", &["-e", quit_script.as_str()], 10);
    match quit {
        Some(out) if !out.status.success() => {
            eprintln!(
                "[close] osascript quit failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        None => eprintln!("[close] osascript quit timed out"),
        _ => {}
    }

    // 2) 优雅窗口等待主进程消失
    let graceful = Duration::from_secs(8).min(remaining());
    let main_graceful = wait_macos_main_gone(&main_patterns, graceful);
    if !main_graceful {
        eprintln!("[close] graceful quit not effective, forcing bundle kill…");
    }

    // 3) 清杀包内残留（主进程 + 守护子进程）
    let bundle_pids = macos_pids_by_patterns(&bundle_patterns);
    if !bundle_pids.is_empty() {
        eprintln!("[close] killing {} bundle process(es)…", bundle_pids.len());
        kill_macos_pids(&bundle_pids);
    }

    // 4) 等包内集合为空（剩余预算）
    let leftover = wait_macos_patterns_empty(&bundle_patterns, remaining());
    if leftover.is_empty() {
        return Ok(());
    }
    let pids: Vec<String> = leftover.iter().map(|pid| pid.to_string()).collect();
    Err(format!(
        "WorkBuddy 进程无法完全关闭（残留进程: {}）。请手动执行: kill -9 {}",
        pids.join(", "),
        pids.join(" ")
    ))
}

/// 启动存活校验：500ms 轮询，总上限 ~30s。
/// - 主进程从未出现 → 超时 Err；
/// - 出现后持续存活 ≥10s → Ok；
/// - 出现过但随后消失（目标应用单例锁秒退特征 ~2s）→ 立即 Err。
///
/// progress 可选：出现/确认阶段推送心跳，避免"正在启动…"长时间静默被误判卡死。
/// electron_node_env：启动前从本进程环境里清掉的 `ELECTRON_RUN_AS_NODE` 原值
/// （见 `launch_workbuddy_macos_for`）。仅用于把原因带进秒退错误详情。
#[cfg(target_os = "macos")]
fn validate_macos_startup_for(
    region: Region,
    app: &Path,
    progress: Option<&dyn Fn(&str)>,
    electron_node_env: Option<&str>,
) -> Result<(), String> {
    let say = |msg: &str| {
        if let Some(p) = progress {
            p(msg);
        }
    };
    let main_patterns = macos_main_patterns_for(region, Some(app));
    let deadline = Instant::now() + Duration::from_secs(30);
    let sustain = Duration::from_secs(10);
    let beat_every = Duration::from_secs(2);
    let mut seen_at: Option<Instant> = None;
    let mut last_beat: Option<Instant> = None;
    while Instant::now() < deadline {
        let now = Instant::now();
        let alive = !macos_pids_by_patterns(&main_patterns).is_empty();
        if alive {
            match seen_at {
                None => {
                    seen_at = Some(now);
                    say("WorkBuddy 窗口已出现，正在确认稳定运行…");
                }
                Some(start) => {
                    if now.duration_since(start) >= sustain {
                        say("WorkBuddy 已确认运行。");
                        return Ok(());
                    }
                    // 心跳：出现后每 ~2s 推一次（首拍从 ~2s 起，不推 0s），
                    // 进度平滑又不至于每 500ms 刷屏
                    let since_seen = now.duration_since(start);
                    let due = since_seen >= beat_every
                        && last_beat
                            .map(|b| now.duration_since(b) >= beat_every)
                            .unwrap_or(true);
                    if due {
                        last_beat = Some(now);
                        say(&format!("已稳定运行 {}s / 10s…", since_seen.as_secs()));
                    }
                }
            }
        } else if seen_at.is_some() {
            // 2026-12-21：原逻辑只等 .ips crash report（node 模式秒退无 crash 日志）。
            // `ELECTRON_RUN_AS_NODE` 已在 `open` 之前清掉（见 `launch_workbuddy_macos_for`），
            // 这里把**启动前**捕获到的原值拼进错误详情，区分「变量残留致秒退」与「真单例锁」。
            // 注意不能在这里再读 `env::var`：变量此时已被清掉，读出来永远是 None
            // （W.177 真机实测时本会话 shell 正好带这个残留）。
            let (env_tip, env_hint) = match electron_node_env {
                Some(value) => (
                    format!("（启动前检测到残留 `ELECTRON_RUN_AS_NODE={value}`，已自动清除）"),
                    "若仍失败，请在终端 `unset ELECTRON_RUN_AS_NODE` 后重试，",
                ),
                None => (String::new(), ""),
            };
            return Err(format!(
                "WorkBuddy 启动后立即退出{env_tip}。{env_hint}\
                 否则疑似残留单例锁，请手动打开一次 WorkBuddy 后重试。"
            ));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err(format!(
        "WorkBuddy 启动超时，未能确认运行（路径: {}）。请手动打开排查。",
        app.display()
    ))
}

/// 启动 WorkBuddy（macOS）：路径存在性检查 → 保险清杀包内残留 → open -n -a
/// → 轮询确认主进程出现且持续存活（覆盖单例锁导致秒退的场景）。
///
/// progress 可选：清杀/启动/存活确认阶段推送心跳（见 `validate_macos_startup_for`）。
#[cfg(target_os = "macos")]
fn launch_workbuddy_macos_for(
    region: Region,
    progress: Option<&dyn Fn(&str)>,
) -> Result<(), String> {
    let say = |msg: &str| {
        if let Some(p) = progress {
            p(msg);
        }
    };
    let app = macos_workbuddy_app_path_for(region);
    if !is_app_bundle(&app) {
        return Err(format!(
            "未找到 WorkBuddy 应用（尝试路径: {}）。请先手动打开一次 WorkBuddy 后重试。",
            app.display()
        ));
    }

    // 保险清杀：包内残留（如持锁守护）非空则 kill -9 全部并等到空（5s）。
    let bundle_patterns = macos_bundle_patterns_for(region, Some(&app));
    let bundle_pids = macos_pids_by_patterns(&bundle_patterns);
    if !bundle_pids.is_empty() {
        say("正在清理残留进程…");
        kill_macos_pids(&bundle_pids);
        let _ = wait_macos_patterns_empty(&bundle_patterns, Duration::from_secs(5));
    }

    // 2026-12-21：事前防御。`ELECTRON_RUN_AS_NODE=1` 会让 Electron 以 Node 模式
    // 启动即退（exit=0、无 crash），与包内残留的单例锁症状完全一致，导致 validator
    // 误报（W.177 真机实测时本会话 shell 正好带这个残留）。
    // 先记下原值再清：清完再读 `env::var` 只会得到 None，错误详情就拼不出这个值了。
    let electron_node_env = std::env::var("ELECTRON_RUN_AS_NODE").ok();
    if electron_node_env.is_some() {
        std::env::remove_var("ELECTRON_RUN_AS_NODE");
    }

    // open -n -a <app>：同步执行并检查退出码
    say("正在启动 WorkBuddy…");
    let app_lossy = app.to_string_lossy();
    let open = run_cmd_timeout("open", &["-n", "-a", app_lossy.as_ref()], 10);
    match open {
        Some(out) if out.status.success() => {}
        Some(out) => {
            let reason = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let reason = if reason.is_empty() {
                format!("open 退出码 {}", out.status.code().unwrap_or(-1))
            } else {
                reason
            };
            return Err(format!(
                "启动 WorkBuddy 失败: {reason}（路径: {}）",
                app.display()
            ));
        }
        None => {
            return Err(format!(
                "启动 WorkBuddy 失败: open 超时（路径: {}）",
                app.display()
            ));
        }
    }

    validate_macos_startup_for(region, &app, progress, electron_node_env.as_deref())
}

// ---------------------------------------------------------------------------
// 对外 API（region 化 + 旧 CN 薄包装）
// ---------------------------------------------------------------------------

/// WorkBuddy 是否在运行（CN）。
pub fn is_workbuddy_running() -> bool {
    is_workbuddy_running_for(Region::Cn)
}

/// 按 region 判断 WorkBuddy 是否在运行。
pub fn is_workbuddy_running_for(region: Region) -> bool {
    #[cfg(target_os = "macos")]
    {
        // footer 语义 = GUI 主进程在运行：仅包内守护子进程存活不算运行中。
        // 使用解析出的主进程模式，解析失败回退字面量。
        let resolved = macos_workbuddy_app_path_resolved_for(region);
        let patterns = macos_main_patterns_for(region, resolved.as_deref());
        !macos_pids_by_patterns(&patterns).is_empty()
    }
    #[cfg(target_os = "windows")]
    {
        !windows_workbuddy_process_rows_for(region).is_empty()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = region;
        match cmd_builder("pgrep").args(["-f", "workbuddy"]).output() {
            Ok(out) => out.status.success() && !out.stdout.is_empty(),
            Err(_) => false,
        }
    }
}

/// Check before a session write. The linked-session batch invokes this for each
/// selected pair, so use the same native process snapshot as the thread-count guard.
///
/// 与 [`close_workbuddy_for`] 共用 [`windows_workbuddy_process_rows_checked_for`]：
/// 「守卫说在跑、关闭说没在跑」这种自相矛盾，正是 5.13.1 改名后切号失效的一半原因。
pub(crate) fn is_workbuddy_running_for_session_write(region: Region) -> bool {
    #[cfg(target_os = "windows")]
    {
        windows_workbuddy_process_rows_checked_for(region).is_none_or(|rows| !rows.is_empty())
    }
    #[cfg(not(target_os = "windows"))]
    {
        is_workbuddy_running_for(region)
    }
}

/// 通用「某个**映像名**的客户端进程是否在运行」。
///
/// ## 用途
///
/// **非 WorkBuddy** 客户端的**写前进程守卫**（Claude Code / CodeBuddy CLI 的
/// `settings.json`，见 `client_settings` 的 `SlotKind::HomeFile`）。这些客户端不像
/// WorkBuddy / Trae 那样「退出时把内存态整体写回」，但用户完全可能在另一个终端里
/// 正在改同一个文件 —— 守卫的价值不变。
///
/// ## ★ 语义：**查询失败视为「在运行」**
///
/// 与 [`alive_pids_from`] 同一条纪律：守卫在无法确认进程已经退出时拒绝写入，
/// 避免修改客户端可能还在写的文件。界面展示用 [`probe_image_running`] 的探测结果。
///
/// `image` 是**完整映像名**（如 `claude.exe`）；Windows 上映像名大小写不敏感。
/// 空映像名 ⇒ 判不出来 ⇒ 保守返回 `true`（守卫拒绝写入）。
pub fn is_image_running(image: &str) -> bool {
    probe_image_running(image).unwrap_or(true)
}

/// 按映像名探测进程。已确认存在或不存在时返回 `Some`，无法确认时返回 `None`。
pub(super) fn probe_image_running(image: &str) -> Option<bool> {
    let image = image.trim();
    if image.is_empty() {
        return None;
    }
    #[cfg(target_os = "windows")]
    {
        windows_image_live_rows(image).map(|rows| windows_rows_match_image(&rows, image))
    }
    #[cfg(not(target_os = "windows"))]
    {
        // macOS / Linux：`pgrep -x` 按**完整进程名**匹配（那里不带 `.exe`）。
        let stem = image.strip_suffix(".exe").unwrap_or(image);
        let output = cmd_builder("pgrep").args(["-x", stem]).output().ok()?;
        match output.status.code() {
            Some(0) => Some(true),
            Some(1) => Some(false),
            _ => None,
        }
    }
}

/// tasklist 行里有没有映像名匹配的（**纯函数**，单测据此钉住大小写不敏感 + 精确匹配）。
#[cfg(target_os = "windows")]
fn windows_rows_match_image(rows: &[WindowsProcessRow], image: &str) -> bool {
    rows.iter().any(|row| row.name.eq_ignore_ascii_case(image))
}

/// 按**映像名**关闭某个客户端（写前守卫的「关闭并继续」路径）。
///
/// ## 与 [`is_image_running`] 同一口径
///
/// `image` 是**完整映像名**（`Qoder CN.exe`），Windows 上大小写不敏感、精确匹配；
/// 判据必须是同一个，否则会出现「守卫说在跑、关闭说没在跑」这种自相矛盾的组合。
///
/// ## 顺序（不可调换）
///
/// ① `taskkill /PID … /T`（**不带 `/F`**，等同正常退出，让客户端自己收尾）→
/// ② 等待至多 `timeout_secs` 预算内的一半（≤8s）→ ③ 仍存活则 `/F` 强杀 →
/// ④ 再等剩余预算 → ⑤ 仍存活 ⇒ `Err`（附残余 PID，用户可手动结束）。
///
/// ## 为什么必须「先关掉、确认消失、再去写」
///
/// 这类 Electron 客户端退出时会把内存里的登录态整体写回磁盘。若在它退出前就写完凭据，
/// 它随后那次回写会**覆盖**我们的写入 —— 表现为「切换成功但客户端还是旧账号」。
///
/// 映像名不存在 ⇒ 直接 `Ok(())`（本来就没在跑），调用方不必先判一次。
pub fn close_image(image: &str, timeout_secs: u64) -> Result<(), String> {
    let image = image.trim();
    if image.is_empty() {
        // 空映像名判不出来 ⇒ 拒绝关闭（关错进程比关不掉更坏）。
        return Err("映像名为空 —— 无法确定要关闭哪个客户端。".to_string());
    }
    // ★ 关客户端的**审计日志**（issue #197）。
    //
    // 现场：BuddySwitch 常驻时 WorkBuddy 客户端整树消失，用户看到「闪退 / 打不开」，
    // 而日志里没有任何「我们要关它」的痕迹 ⇒ 只能靠 WMI 事后拼时间线。
    //
    // 这条改动**不改变任何行为**，只保证「每一次关闭客户端都有据可查」：关谁、给多久预算。
    crate::modules::runtime_log::info(
        "process",
        &format!("关闭客户端进程映像：{image}（优雅退出预算 {timeout_secs}s）"),
    );

    #[cfg(target_os = "windows")]
    {
        let pids: Vec<u32> = windows_image_live_rows(image)
            .unwrap_or_default()
            .iter()
            .map(|row| row.pid)
            .collect();
        if pids.is_empty() {
            return Ok(());
        }
        for pid in &pids {
            let pid_s = pid.to_string();
            let _ = run_cmd_timeout("taskkill", &["/PID", &pid_s, "/T"], 10);
        }
        let started = Instant::now();
        let timeout = Duration::from_secs(timeout_secs.max(1));
        let graceful = Duration::from_secs(8).min(timeout);
        let remaining = wait_windows_pids_gone(&pids, graceful);
        if remaining.is_empty() {
            return Ok(());
        }
        for pid in &remaining {
            let pid_s = pid.to_string();
            let _ = run_cmd_timeout("taskkill", &["/PID", &pid_s, "/T", "/F"], 10);
        }
        let rest = timeout
            .saturating_sub(started.elapsed())
            .max(Duration::from_secs(1));
        let leftover = wait_windows_pids_gone(&remaining, rest);
        if leftover.is_empty() {
            return Ok(());
        }
        Err(close_residual_error(&leftover))
    }

    #[cfg(not(target_os = "windows"))]
    {
        // macOS / Linux：`pkill -x` 按**完整进程名**匹配（那里不带 `.exe`），与
        // `pgrep -x` 同一口径。
        let stem = image.strip_suffix(".exe").unwrap_or(image);
        let _ = run_cmd_timeout("pkill", &["-TERM", "-x", stem], 10);
        let deadline = Instant::now() + Duration::from_secs(timeout_secs.max(1));
        while Instant::now() < deadline {
            if !is_image_running(image) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        let _ = run_cmd_timeout("pkill", &["-KILL", "-x", stem], 10);
        // 复查交给调用方（`is_image_running` 的 fail-closed 语义在那里统一收口）。
        std::thread::sleep(Duration::from_millis(200));
        if is_image_running(image) {
            Err("进程无法关闭".to_string())
        } else {
            Ok(())
        }
    }
}

/// 轮询等待 WorkBuddy 进程全部退出，返回是否已退出（CN）。对照 `_wait_process_gone`。
pub fn wait_process_gone(timeout_secs: f64) -> bool {
    wait_process_gone_for(Region::Cn, timeout_secs)
}

/// 按 region 轮询等待 WorkBuddy 进程全部退出，返回是否已退出。
pub fn wait_process_gone_for(region: Region, timeout_secs: f64) -> bool {
    let deadline = Instant::now() + Duration::from_secs_f64(timeout_secs);
    while Instant::now() < deadline {
        if !is_workbuddy_running_for(region) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    !is_workbuddy_running_for(region)
}

/// 关闭 WorkBuddy（CN）：优雅退出 → 超时后强杀 → 确认进程消失。对照 `close_workbuddy`。
pub fn close_workbuddy(timeout_secs: i64) -> Result<(), String> {
    close_workbuddy_for(Region::Cn, timeout_secs)
}

/// 按 region 关闭 WorkBuddy。
pub fn close_workbuddy_for(region: Region, timeout_secs: i64) -> Result<(), String> {
    close_workbuddy_for_with_reason(region, timeout_secs, "direct-call")
}

/// 带调用来源审计地关闭 WorkBuddy，便于区分主动切换与意外关闭（issue #197）。
pub(crate) fn close_workbuddy_for_with_reason(
    region: Region,
    timeout_secs: i64,
    source: &'static str,
) -> Result<(), String> {
    crate::modules::runtime_log::info(
        "process",
        format!(
            "WorkBuddy 关闭请求：source={source} region={} timeout={timeout_secs}s",
            region.as_str()
        ),
    );

    #[cfg(target_os = "windows")]
    let result = close_workbuddy_windows_for(region, timeout_secs);
    #[cfg(target_os = "macos")]
    let result = close_workbuddy_macos_for(region, timeout_secs);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let result = {
        if !is_workbuddy_running_for(region) {
            Ok(())
        } else {
            let _ = run_cmd_timeout("pkill", &["-15", "-f", "workbuddy"], 10);
            if wait_process_gone_for(region, (timeout_secs.min(5)) as f64) {
                Ok(())
            } else {
                let _ = run_cmd_timeout("pkill", &["-9", "-f", "workbuddy"], 10);
                if wait_process_gone_for(region, timeout_secs as f64) {
                    Ok(())
                } else {
                    Err("WorkBuddy 进程无法关闭，请手动结束 workbuddy 进程".to_string())
                }
            }
        }
    };

    crate::modules::runtime_log::info(
        "process",
        format!(
            "WorkBuddy 关闭结果：source={source} region={} result={}",
            region.as_str(),
            if result.is_ok() { "ok" } else { "error" }
        ),
    );
    result
}

/// 先对目标 PID `taskkill /PID /T`（无 /F），超时再 `/F`；按 PID 等待，不按名称子串。
///
/// **fail-closed**：进程枚举不可信时直接返回错误，不写「关闭成功」——调用方随后
/// 会覆盖认证文件，把「进程没关掉」当成「已关闭」正是 5.13.1 切号失效的一半。
#[cfg(target_os = "windows")]
fn close_workbuddy_windows_for(region: Region, timeout_secs: i64) -> Result<(), String> {
    let rows = windows_workbuddy_process_rows_checked_for(region).ok_or_else(|| {
        "无法枚举 WorkBuddy 进程（线程快照与 tasklist 均失败），为避免在客户端仍运行时覆盖登录态，已中止本次切换"
            .to_string()
    })?;
    if rows.is_empty() {
        return Ok(());
    }
    let pids: Vec<u32> = rows.iter().map(|r| r.pid).collect();
    for pid in &pids {
        let pid_s = pid.to_string();
        let _ = run_cmd_timeout("taskkill", &["/PID", &pid_s, "/T"], 10);
    }

    let started = Instant::now();
    let timeout = Duration::from_secs(timeout_secs.max(1) as u64);
    let graceful_budget = Duration::from_secs(8).min(timeout);
    let remaining = wait_windows_pids_gone(&pids, graceful_budget);
    if remaining.is_empty() {
        return Ok(());
    }

    for pid in &remaining {
        let pid_s = pid.to_string();
        let _ = run_cmd_timeout("taskkill", &["/PID", &pid_s, "/T", "/F"], 10);
    }
    let rest = timeout
        .saturating_sub(started.elapsed())
        .max(Duration::from_secs(1));
    let leftover = wait_windows_pids_gone(&remaining, rest);
    if leftover.is_empty() {
        return Ok(());
    }
    Err(close_residual_error(&leftover))
}

/// 启动 WorkBuddy（CN）。失败返回可读错误。对照 `launch_workbuddy`。
pub fn launch_workbuddy(progress: Option<&dyn Fn(&str)>) -> Result<(), String> {
    launch_workbuddy_for(Region::Cn, progress)
}

/// 按 region 启动 WorkBuddy。失败返回可读错误。
///
/// progress 可选：macOS 启动与存活确认阶段推送心跳（避免界面长时间静默）；
/// Windows/Linux 分支忽略该参数。
pub fn launch_workbuddy_for(region: Region, progress: Option<&dyn Fn(&str)>) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        launch_workbuddy_macos_for(region, progress)
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = progress;
        let app = auth_file::workbuddy_app_path_for(region);
        #[cfg(target_os = "windows")]
        {
            let exe = if app
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
            {
                app.clone()
            } else {
                // 目录形态兜底：用该 region 的首个**映像名**（CN `WorkBuddy.exe`、
                // Global `WorkBuddyAI.exe`），与 `windows_workbuddy_exe_path_for` 一致。
                let stem = region_image_stems(region)[0];
                app.join(format!("{stem}.exe"))
            };
            if !exe.exists() {
                return Err(format!(
                    "未找到 WorkBuddy 程序（尝试路径: {}）。请在 Windows 上打开 WorkBuddy 后重试。",
                    exe.display()
                ));
            }
            persist_workbuddy_exe_for(region, &exe);
            cmd_builder(&exe)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("启动 WorkBuddy 失败: {e}（路径: {}）", exe.display()))?;
            Ok(())
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = cmd_builder(&app)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------
// 悬浮窗「点击条目 → 聚焦来源客户端」（P9 ✅ #1）
// ---------------------------------------------------------------------------

/// 把来源客户端窗口带到前台（**OS 级 bring-to-front**，best-effort）。
///
/// ## 语义（P9 ✅ #1）
///
/// 悬浮窗是**只读**的：点击某行**只**把来源客户端带到前台 ——
/// **不切账号、不导航主窗口、不删改任何数据**。它只「把你带到那儿」。
///
/// ## 未运行 ⇒ 可理解的错误（**不静默失败**）
///
/// 客户端没在跑就没有可聚焦的窗口。这里返回**一整句可读的错误**（含产品名），
/// 由调用方渲染成明确反馈 —— 绝不「点了没反应」。
pub fn focus_workbuddy_for(region: Region) -> Result<(), String> {
    if !is_workbuddy_running_for(region) {
        return Err(format!(
            "{} 客户端未运行，请先启动客户端后再试",
            region_app_stems(region)[0]
        ));
    }
    #[cfg(target_os = "windows")]
    {
        focus_workbuddy_windows_for(region)
    }
    #[cfg(target_os = "macos")]
    {
        focus_workbuddy_macos_for(region)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        focus_workbuddy_linux_for(region)
    }
}

/// Windows：用 PowerShell 的 `WScript.Shell.AppActivate(pid)` 把主窗口带到前台。
///
/// ## 为什么走 PowerShell 而不是 `windows` crate
///
/// 项目现有的 `windows` 依赖只开了 `Win32_Foundation` / `Win32_Security_Cryptography`
/// 两个 feature；聚焦窗口需要 `Win32_UI_WindowsAndMessaging` + `Win32_System_Threading`
/// —— 为一次用户触发的动作引入一批 `unsafe` FFI 并不划算。`AppActivate` 是 OS 级的
/// bring-to-front，语义一致。
#[cfg(target_os = "windows")]
fn focus_workbuddy_windows_for(region: Region) -> Result<(), String> {
    // 用**映像名**（[`region_image_stems`]，非产品名）匹配进程：国际版映像无空格
    // （`WorkBuddyAI`），拿产品名（`WorkBuddy AI`）会匹配不到。
    let names = region_image_stems(region)
        .iter()
        .map(|stem| format!("'{stem}'"))
        .collect::<Vec<_>>()
        .join(",");
    let script = format!(
        "$p = Get-Process -Name {names} -ErrorAction SilentlyContinue | \
         Where-Object {{ $_.MainWindowHandle -ne 0 }} | Select-Object -First 1; \
         if (-not $p) {{ exit 3 }}; \
         if (-not (New-Object -ComObject WScript.Shell).AppActivate($p.Id)) {{ exit 4 }}; \
         exit 0"
    );
    let status = cmd_builder("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .status()
        .map_err(|error| format!("唤起客户端失败: {error}"))?;
    match status.code() {
        Some(0) => Ok(()),
        Some(3) => Err("客户端没有可聚焦的窗口（可能还在启动，或最小化到了托盘）".to_string()),
        Some(4) => Err("无法把客户端窗口带到前台，请手动切换".to_string()),
        _ => Err("唤起客户端失败，请手动切换".to_string()),
    }
}

/// macOS：`open -a <app>` 会**激活已运行实例**（不会新开一个）。
#[cfg(target_os = "macos")]
fn focus_workbuddy_macos_for(region: Region) -> Result<(), String> {
    let app = macos_workbuddy_app_path_for(region);
    let status = cmd_builder("open")
        .arg("-a")
        .arg(&app)
        .status()
        .map_err(|error| format!("唤起客户端失败: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("无法把客户端窗口带到前台，请手动切换".to_string())
    }
}

/// Linux：`wmctrl -a <名称>`（best-effort；未安装 wmctrl ⇒ 可理解错误）。
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn focus_workbuddy_linux_for(region: Region) -> Result<(), String> {
    let title = region_app_stems(region)[0];
    let status = cmd_builder("wmctrl")
        .args(["-a", title])
        .status()
        .map_err(|_| "未安装 wmctrl，无法聚焦客户端窗口".to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("未找到客户端窗口，请手动切换".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 测试用**假 pid 基址**：必须远大于真实 pid 上限（macOS 默认 `kern.maxproc` 下
    /// 的 pid 上限是 99999）。
    ///
    /// ## 为什么不能写死 5001 这类小数字（2026-11-03 CI 实测）
    ///
    /// `macos_ps_filter_*` 两条用例把「自身 pid」与一组写死的假 pid 拼进同一份 `ps`
    /// 输出，再断言「除自身外都保留」。**刚开机的 macOS runner 上，测试进程自己的 pid
    /// 就可能落在 5001** —— 于是那行假数据被「排除自身」规则剔掉，断言变成
    /// `left: [5004]` / `right: [5001, 5004]`，main 随机变红。
    ///
    /// ⇒ 假 pid 一律从本常量派生（90 万级，真实进程不可能占用）。
    const FAKE_PID_BASE: u32 = 900_000;

    /// ★ 假 pid 必须与**本进程真实 pid** 拉开距离（2026-11-03 main 变红的根因）。
    ///
    /// 这条在**所有平台**都跑：它挡的是「测试数据撞上运行环境」这一类错误 ——
    /// macOS 那两条用例本身是 `cfg(macos)`，在 Windows 上编译不到，只有这条能兜住。
    #[test]
    fn fake_pids_never_collide_with_the_real_one() {
        let self_pid = std::process::id();
        assert!(
            FAKE_PID_BASE > 99_999,
            "假 pid 基址必须高于 macOS 的 pid 上限（99999）"
        );
        for offset in 0..32 {
            assert_ne!(
                FAKE_PID_BASE + offset,
                self_pid,
                "假 pid 撞上真实 pid ⇒ 该行会被「排除自身」规则剔掉，macOS 用例随机变红"
            );
        }
    }

    #[test]
    fn region_app_stems_differ_by_region() {
        assert_eq!(region_app_stems(Region::Cn), &["WorkBuddy", "CodeBuddy"]);
        assert_eq!(
            region_app_stems(Region::Global),
            &["WorkBuddy AI", "CodeBuddy AI"]
        );
    }

    #[test]
    fn global_image_names_match_only_ai_variants() {
        assert!(is_workbuddy_image_name_for(
            Region::Global,
            "WorkBuddy AI.exe"
        ));
        assert!(is_workbuddy_image_name_for(Region::Global, "CodeBuddy AI"));
        assert!(is_workbuddy_image_name_for(
            Region::Global,
            "WORKBUDDY AI.EXE"
        ));
        // 国内版映像不得被国际版匹配（反之亦然），避免跨版本误杀。
        assert!(!is_workbuddy_image_name_for(
            Region::Global,
            "WorkBuddy.exe"
        ));
        assert!(!is_workbuddy_image_name_for(Region::Cn, "WorkBuddy AI.exe"));
        assert!(!is_workbuddy_image_name_for(
            Region::Global,
            "workbuddy-switch.exe"
        ));
    }

    #[test]
    fn self_image_names_are_detected() {
        assert!(is_self_image_name("buddy-switch"));
        assert!(is_self_image_name("buddy-switch.exe"));
        assert!(is_self_image_name("BUDDY-SWITCH.EXE"));
        assert!(is_self_image_name("BuddySwitch"));
        assert!(is_self_image_name(r"C:\apps\buddy-switch.exe"));
        assert!(!is_self_image_name("WorkBuddy.exe"));
        assert!(!is_self_image_name("WorkBuddy"));
        assert!(!is_self_image_name("CodeBuddy.exe"));
        // ★ 别的同名族工具**不是**「自己」：它们由**精确判据**排除，
        // 而不是靠这张自排除名单。这条钉住「本函数只认本项目自己的名字」，
        // 防止有人再把别的工具名塞回来（那会让两个项目在文字上耦合）。
        assert!(!is_self_image_name("some-other-switch"));
        assert!(!is_self_image_name("some-other-switch.exe"));
    }

    #[test]
    fn workbuddy_image_name_is_exact_not_substring() {
        assert!(is_workbuddy_image_name("WorkBuddy.exe"));
        assert!(is_workbuddy_image_name("workbuddy"));
        assert!(is_workbuddy_image_name("CodeBuddy.exe"));
        assert!(is_workbuddy_image_name("CODEBUDDY"));
        // 5.13.1 起版本化布局的主进程（issue #289）：必须命中，否则关闭假成功。
        assert!(is_workbuddy_image_name("WorkBuddy-app.exe"));
        assert!(is_workbuddy_image_name("workbuddy-app"));
        assert!(!is_workbuddy_image_name("workbuddy-switch.exe"));
        assert!(!is_workbuddy_image_name("buddy-switch"));
        assert!(!is_workbuddy_image_name("WorkBuddy Helper.exe"));
        assert!(!is_workbuddy_image_name("MyWorkBuddy.exe"));
        // 仍然禁止前缀/子串匹配：`WorkBuddy-app-old` 这类多段名不命中，
        // 免得把「恰好以产品名开头」的第三方工具一并关掉。
        assert!(!is_workbuddy_image_name("WorkBuddy-app-old.exe"));
        assert!(!is_workbuddy_image_name("WorkBuddy-appx.exe"));
        assert!(is_workbuddy_exe_file_name(Path::new("WorkBuddy.exe")));
        assert!(is_workbuddy_exe_file_name(Path::new(
            r"D:\Users\Zhou\AppData\Local\Programs\WorkBuddy\WorkBuddy.exe"
        )));
        // 5.13.1 的 `WorkBuddy-app.exe` 是版本化目录里的主程序，不是启动器：
        // 进程识别要认（上一组断言），启动目标不认（否则会绕过根启动器的更新/单实例）。
        assert!(!is_workbuddy_exe_file_name(Path::new(
            r"D:\Program Files (x86)\WorkBuddy\versions\5.13.1\WorkBuddy-app.exe"
        )));
        assert!(!is_workbuddy_exe_file_name(Path::new("WorkBuddy-app.exe")));
        assert!(!is_workbuddy_exe_file_name(Path::new(
            "workbuddy-switch.exe"
        )));
        assert!(!is_workbuddy_exe_file_name(Path::new("Uninstall.exe")));
    }

    /// 映像名可能含多字节字符（CJK 进程名、无扩展名的映像）：`image_stem` 只认
    /// **字符边界**上的 `.exe` 后缀，遇到切不开的名字必须原样返回，不能 panic。
    ///
    /// 这条钉住的是「快照遍历全机进程」带来的新暴露面：名字不再只来自我们主动查询的
    /// 那几个 `WorkBuddy*.exe`。旧实现 `&name[name.len() - 4..]` 在 `"记事"` 上直接
    /// panic（`start byte index 2 is not a char boundary`）。
    #[test]
    fn image_stem_tolerates_multibyte_names() {
        assert_eq!(image_stem("WorkBuddy-app.exe"), "WorkBuddy-app");
        assert_eq!(image_stem(" 微信.exe "), "微信");
        assert_eq!(image_stem("记事"), "记事");
        assert_eq!(image_stem("微信输入法"), "微信输入法");
        assert_eq!(image_stem("abc"), "abc");
        assert_eq!(image_stem(""), "");
        assert_eq!(image_stem(".exe"), "");
        // 非 ASCII 名不得被误判成客户端映像。
        assert!(!is_workbuddy_image_name("微信输入法"));
        assert!(!is_workbuddy_image_name("记事"));
    }

    /// 启动器表与映像表只在 CN 的 `WorkBuddy-app` 上分叉。
    #[test]
    fn launch_stems_exclude_versioned_app() {
        let cn = region_launch_stems(Region::Cn);
        assert!(cn.contains(&"WorkBuddy"));
        assert!(cn.contains(&"CodeBuddy"));
        assert!(
            !cn.contains(&"WorkBuddy-app"),
            "版本化主程序不得作为启动目标: {cn:?}"
        );
        assert_eq!(
            region_launch_stems(Region::Global),
            region_image_stems(Region::Global),
            "Global 没有版本化改名，两张表应一致"
        );
    }

    /// 探针表必须携带版本化主程序 `WorkBuddy-app`，且与启动器表分离（issue #289）。
    #[test]
    fn probe_stems_carry_versioned_app_on_cn() {
        let cn = region_probe_stems(Region::Cn);
        assert!(cn.contains(&"WorkBuddy"));
        assert!(cn.contains(&"WorkBuddy-app"));
        assert!(cn.contains(&"CodeBuddy"));
        // 启动器表仍不含版本化主程序，启动语义不变。
        assert!(
            !region_launch_stems(Region::Cn).contains(&"WorkBuddy-app"),
            "启动器表不应因探针表而纳入版本化主程序"
        );
        assert_eq!(
            region_probe_stems(Region::Global),
            region_image_stems(Region::Global),
            "Global 探针表与映像表一致"
        );
    }

    /// 探针文件名判定接受版本化主程序；启动器判定仍拒绝它（启动语义不变）。
    #[test]
    fn probe_exe_name_matches_versioned_app() {
        let versioned = std::path::Path::new(
            r"D:\Program Files (x86)\WorkBuddy\versions\5.13.1\WorkBuddy-app.exe",
        );
        let launcher = std::path::Path::new(r"D:\Program Files (x86)\WorkBuddy\WorkBuddy.exe");
        let foreign = std::path::Path::new(r"D:\apps\workbuddy-switch.exe");

        assert!(is_probe_exe_file_name_for(Region::Cn, versioned));
        assert!(is_probe_exe_file_name_for(Region::Cn, launcher));
        assert!(!is_probe_exe_file_name_for(Region::Cn, foreign));

        assert!(!is_workbuddy_exe_file_name_for(Region::Cn, versioned));
        assert!(is_workbuddy_exe_file_name_for(Region::Cn, launcher));
    }

    /// 探针静态候选在安装根目录下列出 `WorkBuddy-app.exe`；启动器候选不含它。
    #[test]
    fn probe_fallback_candidates_list_app_exe_at_root() {
        let probe = windows_fallback_exe_candidates_with_stems(
            Region::Cn,
            region_probe_stems(Region::Cn),
            Some(r"C:\Users\Zhou\AppData\Local"),
            None,
            None,
            Some("Zhou"),
            &['D'],
        );
        let want_app = r"D:\Users\Zhou\AppData\Local\Programs\WorkBuddy\WorkBuddy-app.exe";
        assert!(probe.iter().any(|p| p.to_string_lossy() == want_app));

        let launcher = windows_fallback_exe_candidates_for(
            Region::Cn,
            Some(r"C:\Users\Zhou\AppData\Local"),
            None,
            None,
            Some("Zhou"),
            &['D'],
        );
        assert!(
            !launcher.iter().any(|p| p
                .to_string_lossy()
                .ends_with(r"WorkBuddy\WorkBuddy-app.exe")),
            "启动器候选不得含版本化主程序: {launcher:?}"
        );
    }

    /// 在线扫描 `versions\<ver>\WorkBuddy-app.exe`：版本目录里的主程序应收进来，
    /// 同目录下的启动器 exe 不收录。
    #[test]
    fn glob_versions_app_exes_finds_versioned_app() {
        let tmp =
            std::env::temp_dir().join(format!("buddy-switch-probe-glob-{}", std::process::id()));
        let v513 = tmp.join("versions").join("5.13.1");
        std::fs::create_dir_all(&v513).expect("create version dir");
        std::fs::write(v513.join("WorkBuddy-app.exe"), b"").expect("seed app exe");
        let old = tmp.join("versions").join("5.12.0");
        std::fs::create_dir_all(&old).expect("create old version dir");
        std::fs::write(old.join("WorkBuddy.exe"), b"").expect("seed launcher");

        let found = glob_versions_app_exes(&[tmp.clone()]);
        assert!(found.iter().any(|p| p == &v513.join("WorkBuddy-app.exe")));
        assert!(!found.iter().any(|p| p == &old.join("WorkBuddy.exe")));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// 快照行筛选：只保留「精确映像名 + 线程数 > 0 + 非自身」的进程。
    ///
    /// 这条钉住 issue #289 的两个失败模式：`WorkBuddy-app.exe` 必须被收进来
    /// （旧实现逐名 tasklist 查不到），0 线程内核残留必须被剔掉（关不掉也不算在跑）。
    #[cfg(target_os = "windows")]
    #[test]
    fn snapshot_rows_keep_only_live_region_images() {
        let self_pid = std::process::id();
        let entries = vec![
            WindowsSnapshotEntry {
                pid: FAKE_PID_BASE + 1,
                image: "WorkBuddy-app.exe".to_string(),
                threads: 42,
            },
            WindowsSnapshotEntry {
                pid: FAKE_PID_BASE + 2,
                image: "WorkBuddy.exe".to_string(),
                threads: 3,
            },
            // 0 线程内核残留：tasklist 会列出来，但关不掉，不能算「在运行」。
            WindowsSnapshotEntry {
                pid: FAKE_PID_BASE + 3,
                image: "WorkBuddy-app.exe".to_string(),
                threads: 0,
            },
            // 同族第三方工具与相似名：都不得命中。
            WindowsSnapshotEntry {
                pid: FAKE_PID_BASE + 4,
                image: "workbuddy-switch.exe".to_string(),
                threads: 5,
            },
            WindowsSnapshotEntry {
                pid: FAKE_PID_BASE + 5,
                image: "WorkBuddy Helper.exe".to_string(),
                threads: 5,
            },
            // 自身进程：即使名字命中也要排除。
            WindowsSnapshotEntry {
                pid: self_pid,
                image: "WorkBuddy.exe".to_string(),
                threads: 8,
            },
        ];

        let rows = windows_rows_from_snapshot_for(Region::Cn, entries);
        let pids: Vec<u32> = rows.iter().map(|r| r.pid).collect();
        assert_eq!(
            pids,
            vec![FAKE_PID_BASE + 1, FAKE_PID_BASE + 2],
            "只保留存活的 CN 客户端进程: {rows:?}"
        );
        assert!(
            rows.iter().all(|r| r.exe_path.is_none()),
            "快照不提供 exe 路径"
        );

        // 国内版映像名不得被国际版收进来（跨版本误杀会关掉用户另一个客户端）。
        let global_rows = windows_rows_from_snapshot_for(
            Region::Global,
            vec![WindowsSnapshotEntry {
                pid: FAKE_PID_BASE + 6,
                image: "WorkBuddy-app.exe".to_string(),
                threads: 7,
            }],
        );
        assert!(global_rows.is_empty(), "Global 不应命中 WorkBuddy-app");
    }

    #[test]
    fn parse_display_icon_strips_quotes_and_index() {
        assert_eq!(
            parse_windows_display_icon(
                r#""D:\Users\Zhou\AppData\Local\Programs\WorkBuddy\WorkBuddy.exe,0""#
            ),
            Some(r"D:\Users\Zhou\AppData\Local\Programs\WorkBuddy\WorkBuddy.exe".to_string())
        );
        assert_eq!(
            parse_windows_display_icon(
                r#""D:\Users\Zhou\AppData\Local\Programs\WorkBuddy\WorkBuddy.exe",0"#
            ),
            Some(r"D:\Users\Zhou\AppData\Local\Programs\WorkBuddy\WorkBuddy.exe".to_string())
        );
        assert_eq!(
            parse_windows_display_icon(r"C:\Program Files\WorkBuddy\WorkBuddy.exe"),
            Some(r"C:\Program Files\WorkBuddy\WorkBuddy.exe".to_string())
        );
        assert_eq!(parse_windows_display_icon("  "), None);
    }

    #[test]
    fn fallback_candidates_include_d_drive_for_zhou() {
        let cands = windows_fallback_exe_candidates(
            Some(r"C:\Users\Zhou\AppData\Local"),
            Some(r"C:\Program Files"),
            Some(r"C:\Program Files (x86)"),
            Some("Zhou"),
            &['C', 'D'],
        );
        let want = r"D:\Users\Zhou\AppData\Local\Programs\WorkBuddy\WorkBuddy.exe";
        assert!(
            cands.iter().any(|p| p.to_string_lossy() == want),
            "missing {want} in {cands:?}"
        );
        let d_pf = r"D:\Program Files\WorkBuddy\WorkBuddy.exe";
        assert!(
            cands.iter().any(|p| p.to_string_lossy() == d_pf),
            "missing {d_pf} in {cands:?}"
        );
        let local_default = r"C:\Users\Zhou\AppData\Local\Programs\WorkBuddy\WorkBuddy.exe";
        assert!(
            cands.iter().any(|p| p.to_string_lossy() == local_default),
            "missing {local_default} in {cands:?}"
        );
    }

    #[test]
    fn global_fallback_candidates_use_ai_folder_and_exe() {
        let cands = windows_fallback_exe_candidates_for(
            Region::Global,
            Some(r"C:\Users\Zhou\AppData\Local"),
            None,
            None,
            Some("Zhou"),
            &['D'],
        );
        let want = r"D:\Users\Zhou\AppData\Local\Programs\WorkBuddy AI\WorkBuddy AI.exe";
        assert!(
            cands.iter().any(|p| p.to_string_lossy() == want),
            "missing {want} in {cands:?}"
        );
        // 国内版映像不得出现在国际版候选里。
        assert!(
            !cands
                .iter()
                .any(|p| p.to_string_lossy().ends_with(r"WorkBuddy\WorkBuddy.exe")),
            "CN exe leaked into global candidates: {cands:?}"
        );
    }

    #[test]
    fn process_rows_drop_self_and_crashpad() {
        let stdout = "\
1001|workbuddy-switch|C:\\apps\\workbuddy-switch.exe
1002|buddy-switch|
1003|WorkBuddy|D:\\Users\\Zhou\\AppData\\Local\\Programs\\WorkBuddy\\WorkBuddy.exe
1004|crashpad_handler|C:\\x\\crashpad_handler.exe
1005|CodeBuddy|
1006|WorkBuddy Helper|
";
        let kept = filter_windows_workbuddy_rows(&parse_windows_process_rows(stdout));
        let pids: Vec<u32> = kept.iter().map(|r| r.pid).collect();
        assert_eq!(pids, vec![1003, 1005]);
    }

    #[test]
    fn global_process_rows_keep_only_ai_images() {
        let stdout = "\
2001|workbuddy-switch|C:\\apps\\workbuddy-switch.exe
2002|WorkBuddy AI|D:\\Users\\Zhou\\AppData\\Local\\Programs\\WorkBuddy AI\\WorkBuddy AI.exe
2003|WorkBuddy|D:\\Users\\Zhou\\AppData\\Local\\Programs\\WorkBuddy\\WorkBuddy.exe
2004|crashpad_handler|C:\\x\\crashpad_handler.exe
2005|CodeBuddy AI|
";
        let kept =
            filter_windows_workbuddy_rows_for(Region::Global, &parse_windows_process_rows(stdout));
        let pids: Vec<u32> = kept.iter().map(|r| r.pid).collect();
        assert_eq!(pids, vec![2002, 2005]);
    }

    #[test]
    fn only_switcher_process_is_not_workbuddy_running() {
        let stdout = "4400|workbuddy-switch.exe|C:\\Users\\Zhou\\AppData\\Local\\Programs\\buddy-switch\\workbuddy-switch.exe\n";
        let kept = filter_windows_workbuddy_rows(&parse_windows_process_rows(stdout));
        assert!(kept.is_empty());

        let csv = "\
\"workbuddy-switch.exe\",\"4400\",\"Console\",\"1\",\"10,000 K\"
\"buddy-switch.exe\",\"4401\",\"Console\",\"1\",\"8,000 K\"
";
        let kept = filter_windows_workbuddy_rows(&parse_tasklist_csv(csv));
        assert!(kept.is_empty());
    }

    /// 0 线程 EPROCESS 不是可执行进程：判活与关闭都必须忽略它。
    #[cfg(target_os = "windows")]
    #[test]
    fn zero_thread_rows_are_not_live() {
        use std::collections::HashMap;

        let rows = vec![
            WindowsProcessRow {
                pid: 1101,
                name: "WorkBuddy.exe".to_string(),
                exe_path: None,
            },
            WindowsProcessRow {
                pid: 1102,
                name: "WorkBuddy.exe".to_string(),
                exe_path: None,
            },
        ];
        let counts = HashMap::from([(1101_u32, 4_u32), (1102_u32, 0_u32)]);

        let live = filter_windows_rows_with_live_threads(&rows, Some(&counts));
        assert_eq!(
            live.iter().map(|row| row.pid).collect::<Vec<_>>(),
            vec![1101]
        );
    }

    /// PID 级判据：仅明确 0 线程判死；未知计数继续 fail-closed。
    ///
    /// 断言落在生产代码真正使用的 [`row_has_live_threads`] 上 —— 早先这里断言的是一个
    /// 只在测试里出现的辅助函数，它在生产路径上没有调用点，CI 的 `-D warnings`
    /// 会把它判成死码（真实教训：本地 `cargo check` 不开 `-D warnings` 时看不出来）。
    #[cfg(target_os = "windows")]
    #[test]
    fn zero_thread_pid_is_not_alive_while_unknown_counts_fail_closed() {
        use std::collections::HashMap;

        let counts = HashMap::from([(2201_u32, 2_u32), (2202_u32, 0_u32), (2203_u32, 7_u32)]);
        let row = |pid: u32| WindowsProcessRow {
            pid,
            name: "WorkBuddy.exe".to_string(),
            exe_path: None,
        };

        assert!(row_has_live_threads(&row(2201), Some(&counts)));
        assert!(!row_has_live_threads(&row(2202), Some(&counts)));
        assert!(row_has_live_threads(&row(2203), Some(&counts)));

        // 快照不可用 ⇒ 一律按「在运行」处理（fail-closed）。
        assert!(row_has_live_threads(&row(2202), None));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn close_residual_hint_does_not_claim_manual_kill_is_required() {
        let msg = close_residual_error(&[4242]);
        assert!(msg.contains("4242"));
        assert!(msg.contains("内核残留"));
        assert!(!msg.contains("请手动结束"));
    }

    /// 真实快照路径：0 线程残留进程按映像名查询时**不得**被判为「在运行」，
    /// 而有活动线程的进程**必须**被判为在运行（防空洞）。
    #[cfg(target_os = "windows")]
    #[test]
    fn snapshot_marks_zero_thread_process_as_not_live() {
        let Some(entries) = windows_process_snapshot() else {
            // 快照不可用 ⇒ 交给调用方 fail-closed，本用例无断言。
            return;
        };
        for entry in entries.iter().filter(|entry| entry.threads == 0) {
            if entry.image.is_empty() {
                continue;
            }
            let live = windows_has_live_image(&[entry.image.as_str()]).expect("快照可用");
            assert!(!live, "0 线程残留 {} 不应被判为在运行", entry.image);
        }

        // 非空洞护栏：当前测试进程**有活动线程**，必须被判为在运行 ——
        // 否则上面的断言可能因探针恒返回 false 而空跑。
        let own_pid = std::process::id();
        let own_image = entries
            .iter()
            .find(|entry| entry.pid == own_pid)
            .map(|entry| entry.image.clone())
            .expect("快照应包含当前进程");
        assert!(!own_image.is_empty());
        assert!(
            windows_has_live_image(&[own_image.as_str()]).expect("快照可用"),
            "有活动线程的进程 {} 必须被判为在运行",
            own_image
        );
    }

    #[test]
    fn tasklist_csv_keeps_exact_workbuddy_image() {
        let csv = "\
\"WorkBuddy.exe\",\"1234\",\"Console\",\"1\",\"50,123 K\"
\"workbuddy-switch.exe\",\"4400\",\"Console\",\"1\",\"10,000 K\"
INFO: No tasks are running which match the specified criteria.
";
        let kept = filter_windows_workbuddy_rows(&parse_tasklist_csv(csv));
        assert_eq!(kept.iter().map(|r| r.pid).collect::<Vec<_>>(), vec![1234]);
    }

    /// ★ 通用映像名匹配（[`is_image_running`] 的纯逻辑部分）：
    /// **大小写不敏感 + 精确匹配**，且**不**把 `claude-code.exe` 认成 `claude.exe`。
    ///
    /// 可证伪性：把 `eq_ignore_ascii_case` 换成 `contains` ⇒ 第三条断言变红
    /// （`claude-helper.exe` 会被当成 `claude.exe` 在运行 —— 守卫会永远拒绝写入）。
    #[cfg(target_os = "windows")]
    #[test]
    fn image_matching_is_case_insensitive_and_exact() {
        let csv = "\
\"CLAUDE.EXE\",\"1234\",\"Console\",\"1\",\"50,123 K\"
\"claude-code.exe\",\"1235\",\"Console\",\"1\",\"40,000 K\"
INFO: No tasks are running which match the specified criteria.
";
        let rows = parse_tasklist_csv(csv);
        assert!(
            windows_rows_match_image(&rows, "claude.exe"),
            "映像名大小写不敏感"
        );
        assert!(windows_rows_match_image(&rows, "CLAUDE.EXE"));
        assert!(
            !windows_rows_match_image(&rows, "claude"),
            "不带扩展名不得匹配（精确匹配，不是前缀）"
        );
        assert!(
            !windows_rows_match_image(&rows, "claude-code"),
            "不得把别的映像名当成目标（`contains` 实现会在这里变红）"
        );
        assert!(!windows_rows_match_image(&rows, "codex.exe"));
        assert!(
            !windows_rows_match_image(&[], "claude.exe"),
            "空表 = 没在跑"
        );
    }

    /// ★ 空映像名 ⇒ 判不出来 ⇒ 保守视为「在运行」（守卫据此**拒绝写入**）。
    ///
    /// 可证伪性：把 `is_image_running` 开头的空串分支删掉 ⇒ 变红
    /// （空映像名会走到 `tasklist` 分支并返回「没在跑」，于是一个配置写错的槽位
    /// 会**绕过进程守卫**）。
    #[test]
    fn blank_image_name_is_treated_as_running() {
        assert_eq!(probe_image_running(""), None);
        assert!(is_image_running(""));
        assert!(is_image_running("   "));
    }

    /// ★ 空映像名 ⇒ **拒绝关闭**（不是「什么都没关就报成功」）。
    ///
    /// 可证伪性：把 `close_image` 开头的空串分支删掉 ⇒ 变红。这条与
    /// [`blank_image_name_is_treated_as_running`] 是同一枚硬币的两面：
    /// 判不出在不在跑时，守卫**不写**，关闭**不动手**。
    ///
    /// ⚠️ 本用例**不**碰真实进程：`close_image` 只在映像名非空时才去 `tasklist` /
    /// `pkill`，空串在这里就直接返回，不会误杀开发机上正在跑的客户端。
    #[test]
    fn blank_image_name_cannot_be_closed() {
        assert!(close_image("", 1).is_err());
        assert!(close_image("   ", 1).is_err());
    }

    /// P0-1 的语义护栏：**枚举失败不得被当成「进程已退出」**。    ///
    /// 修前这条逻辑散在 `wait_windows_pids_gone` 的 `is_windows_pid_running` 里
    /// （`None => true`），无法单独测；抽成纯函数后可以把三条分支都钉死。
    #[cfg(target_os = "windows")]
    #[test]
    fn alive_pids_treats_enumeration_failure_as_still_running() {
        use std::collections::HashSet;

        let pids = [111u32, 222, 333];

        // 枚举失败 ⇒ **全部**视为仍在运行（宁可多等一个超时，也不能误判退出后去动客户端的数据）
        assert_eq!(alive_pids_from(&pids, None), vec![111, 222, 333]);

        // 部分存活 ⇒ 只返回交集，且**保持入参顺序**（调用方按此顺序报错/重试）
        let running: HashSet<u32> = [333u32, 111].into_iter().collect();
        assert_eq!(alive_pids_from(&pids, Some(&running)), vec![111, 333]);

        // 全部退出 ⇒ 空集（调用方据此结束等待）
        let none_running: HashSet<u32> = HashSet::new();
        assert!(alive_pids_from(&pids, Some(&none_running)).is_empty());

        // 空入参恒空（不得因为 `None` 分支把空集放大成非空）
        assert!(alive_pids_from(&[], None).is_empty());
    }

    /// 全量 `tasklist` 输出与按映像名过滤的输出**列位一致**，`parse_tasklist_csv` 都能吃。
    ///
    /// 这是 P0-1 改动的关键前提：把「每个 PID 一次过滤调用」换成「每轮一次全量调用」，
    /// 依赖的就是两者 CSV 布局相同（`"name","pid",...`）。
    #[cfg(target_os = "windows")]
    #[test]
    fn full_tasklist_csv_uses_the_same_columns_as_filtered_output() {
        let full = "\
\"System Idle Process\",\"0\",\"Services\",\"0\",\"8 K\"
\"WorkBuddy.exe\",\"1234\",\"Console\",\"1\",\"50,123 K\"
\"explorer.exe\",\"5678\",\"Console\",\"1\",\"90,000 K\"
";
        let rows = parse_tasklist_csv(full);
        assert_eq!(
            rows.iter()
                .map(|r| (r.pid, r.name.as_str()))
                .collect::<Vec<_>>(),
            vec![
                (0, "System Idle Process"),
                (1234, "WorkBuddy.exe"),
                (5678, "explorer.exe")
            ],
            "全量输出必须按 `\"name\",\"pid\"` 两列解析"
        );
    }

    #[test]
    fn registry_lines_parse_display_icon_and_skip_self() {
        let stdout = r#"
"D:\Users\Zhou\AppData\Local\Programs\WorkBuddy\WorkBuddy.exe,0"
C:\Users\Zhou\AppData\Local\Programs\workbuddy-switch\workbuddy-switch.exe
D:\Program Files\WorkBuddy\Uninstall.exe
D:\Users\Zhou\AppData\Local\Programs\WorkBuddy\WorkBuddy.exe
"#;
        let paths = parse_windows_registry_path_lines(stdout);
        let s: Vec<String> = paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            s,
            vec![r"D:\Users\Zhou\AppData\Local\Programs\WorkBuddy\WorkBuddy.exe".to_string(),]
        );
    }

    #[test]
    fn global_registry_lines_keep_only_ai_exe() {
        let stdout = r#"
"D:\Users\Zhou\AppData\Local\Programs\WorkBuddy AI\WorkBuddy AI.exe,0"
D:\Users\Zhou\AppData\Local\Programs\WorkBuddy\WorkBuddy.exe
C:\Users\Zhou\AppData\Local\Programs\workbuddy-switch\workbuddy-switch.exe
"#;
        let paths = parse_windows_registry_path_lines_for(Region::Global, stdout);
        let s: Vec<String> = paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            s,
            vec![r"D:\Users\Zhou\AppData\Local\Programs\WorkBuddy AI\WorkBuddy AI.exe".to_string(),]
        );
    }

    // ------------------------------------------------------------------
    // E6/E7：国际版「无空格映像名」识别（夹具为本机真值）
    // ------------------------------------------------------------------

    #[test]
    fn global_image_name_accepts_spaceless_image_stem() {
        // 本机真值：国际版进程映像 / 可执行文件为无空格 `WorkBuddyAI`
        // （产品名才是有空格的 `WorkBuddy AI`）。
        assert!(is_workbuddy_image_name_for(Region::Global, "WorkBuddyAI"));
        assert!(is_workbuddy_image_name_for(
            Region::Global,
            "WorkBuddyAI.exe"
        ));
        assert!(is_workbuddy_image_name_for(
            Region::Global,
            "WORKBUDDYAI.EXE"
        ));
        assert!(is_workbuddy_image_name_for(
            Region::Global,
            "CodeBuddyAI.exe"
        ));
        assert!(is_workbuddy_image_name_for(
            Region::Global,
            r"D:\Program Files\WorkBuddyAI\WorkBuddyAI.exe"
        ));
        // 原有有空格产品名形态必须继续命中（保留旧形态）。
        assert!(is_workbuddy_image_name_for(
            Region::Global,
            "WorkBuddy AI.exe"
        ));
    }

    #[test]
    fn global_image_name_excludes_cn_image() {
        // 防回归关键：国际版绝不把国内版映像 `WorkBuddy` 判为己方（避免两版串味）。
        assert!(!is_workbuddy_image_name_for(Region::Global, "WorkBuddy"));
        assert!(!is_workbuddy_image_name_for(
            Region::Global,
            "WorkBuddy.exe"
        ));
        assert!(!is_workbuddy_image_name_for(Region::Global, "CodeBuddy"));
    }

    #[test]
    fn cn_image_name_excludes_global_image() {
        // 防回归：国内版绝不把国际版无空格 / 有空格映像判为己方。
        assert!(!is_workbuddy_image_name_for(Region::Cn, "WorkBuddyAI"));
        assert!(!is_workbuddy_image_name_for(Region::Cn, "WorkBuddyAI.exe"));
        assert!(!is_workbuddy_image_name_for(Region::Cn, "WorkBuddy AI.exe"));
    }

    #[test]
    fn global_process_rows_match_spaceless_image() {
        let stdout = "\
3001|WorkBuddyAI|D:\\Program Files\\WorkBuddyAI\\WorkBuddyAI.exe
3002|WorkBuddy|D:\\Program Files\\WorkBuddy\\WorkBuddy.exe
3003|CodeBuddyAI|
3004|WorkBuddy AI|C:\\x\\WorkBuddy AI.exe
";
        let kept =
            filter_windows_workbuddy_rows_for(Region::Global, &parse_windows_process_rows(stdout));
        // 3002（CN 映像）必须被剔除；无空格与有空格 AI 形态都保留。
        assert_eq!(
            kept.iter().map(|r| r.pid).collect::<Vec<_>>(),
            vec![3001, 3003, 3004]
        );
    }

    #[test]
    fn global_registry_lines_keep_spaceless_ai_exe() {
        // 复现历史缺陷：注册表 DisplayIcon 指向 `...\WorkBuddyAI\WorkBuddyAI.exe`
        // 时，旧实现因只认有空格产品名而丢弃。真机 InstallLocation 为空、只有
        // DisplayIcon 可用，故这里必须保留。
        let stdout = "\
\"D:\\Program Files\\WorkBuddyAI\\WorkBuddyAI.exe,0\"
D:\\Program Files\\WorkBuddy\\WorkBuddy.exe
C:\\Users\\X\\Programs\\workbuddy-switch\\workbuddy-switch.exe
";
        let paths = parse_windows_registry_path_lines_for(Region::Global, stdout);
        assert_eq!(
            paths,
            vec![PathBuf::from(
                r"D:\Program Files\WorkBuddyAI\WorkBuddyAI.exe"
            )]
        );
    }

    #[test]
    fn global_fallback_candidates_cover_real_spaceless_install() {
        // 本机真值：安装在 `D:\Program Files\WorkBuddyAI\WorkBuddyAI.exe`。
        let cands = windows_fallback_exe_candidates_for(
            Region::Global,
            Some(r"C:\Users\JackeyYe\AppData\Local"),
            Some(r"D:\Program Files"),
            None,
            Some("JackeyYe"),
            &['C', 'D'],
        );
        let real = r"D:\Program Files\WorkBuddyAI\WorkBuddyAI.exe";
        assert!(
            cands.iter().any(|p| p.to_string_lossy() == real),
            "missing {real} in {cands:?}"
        );
        // 旧的有空格形态保留（不破坏既有布局 / 既有测试意图）。
        let legacy = r"D:\Program Files\WorkBuddy AI\WorkBuddy AI.exe";
        assert!(
            cands.iter().any(|p| p.to_string_lossy() == legacy),
            "missing {legacy} in {cands:?}"
        );
        // 国内版映像不得泄漏进国际版候选。
        assert!(
            !cands
                .iter()
                .any(|p| p.to_string_lossy().ends_with(r"WorkBuddy\WorkBuddy.exe")),
            "CN exe leaked into global candidates: {cands:?}"
        );
    }

    #[test]
    fn region_image_stems_are_supersets_of_product_stems() {
        // CN 映像表比产品表**多**一条 `WorkBuddy-app`（5.13.1 版本化安装布局的真实
        // 映像名，见 issue #289）；产品表保持原样，故这里是超集而非相等。
        let cn = region_image_stems(Region::Cn);
        for product in region_app_stems(Region::Cn) {
            assert!(cn.contains(product), "image stems must cover {product}");
        }
        assert!(
            cn.contains(&"WorkBuddy-app"),
            "5.13.1 的 WorkBuddy-app.exe 必须在映像表里: {cn:?}"
        );
        // Global 映像表覆盖无空格 + 有空格两类形态。
        let global = region_image_stems(Region::Global);
        for want in ["WorkBuddyAI", "CodeBuddyAI", "WorkBuddy AI", "CodeBuddy AI"] {
            assert!(global.contains(&want), "missing {want} in {global:?}");
        }
        for product in region_app_stems(Region::Global) {
            assert!(global.contains(product), "image stems must cover {product}");
        }
        // 国内版新增的映像名不得漏到国际版。
        assert!(
            !global.contains(&"WorkBuddy-app"),
            "WorkBuddy-app 是 CN 专属: {global:?}"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_parse_ps_row_extracts_pid_and_args() {
        assert_eq!(
            parse_ps_row("  1234 /Applications/WorkBuddy.app/Contents/MacOS/WorkBuddy --foo"),
            Some((
                1234,
                "/Applications/WorkBuddy.app/Contents/MacOS/WorkBuddy --foo".to_string()
            ))
        );
        assert_eq!(
            parse_ps_row("4321  /usr/bin/swiftc"),
            Some((4321, "/usr/bin/swiftc".to_string()))
        );
        assert_eq!(parse_ps_row(""), None);
        assert_eq!(parse_ps_row("   "), None);
        assert_eq!(parse_ps_row("1235"), None); // 无 args
        assert_eq!(parse_ps_row("not-a-pid /x"), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_pattern_fallback_selection() {
        // 主进程层：解析到路径 → 只用该路径的 Contents/MacOS；失败 → 字面量变体
        assert_eq!(
            macos_main_patterns(None),
            vec![
                "WorkBuddy.app/Contents/MacOS".to_string(),
                "CodeBuddy.app/Contents/MacOS".to_string()
            ]
        );
        assert_eq!(
            macos_main_patterns(Some(Path::new("/Applications/WorkBuddy.app"))),
            vec!["/Applications/WorkBuddy.app/Contents/MacOS".to_string()]
        );

        // 包内层：解析到路径 → 只用完整路径；失败 → 字面量 + 全小写变体
        assert_eq!(
            macos_bundle_patterns(None),
            vec![
                "WorkBuddy.app".to_string(),
                "CodeBuddy.app".to_string(),
                "workbuddy.app".to_string(),
                "codebuddy.app".to_string()
            ]
        );
        assert_eq!(
            macos_bundle_patterns(Some(Path::new("/Applications/CodeBuddy.app"))),
            vec!["/Applications/CodeBuddy.app".to_string()]
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_global_patterns_use_ai_bundle_names() {
        assert_eq!(
            macos_main_patterns_for(Region::Global, None),
            vec![
                "WorkBuddy AI.app/Contents/MacOS".to_string(),
                "CodeBuddy AI.app/Contents/MacOS".to_string()
            ]
        );
        assert_eq!(
            macos_bundle_patterns_for(Region::Global, None),
            vec![
                "WorkBuddy AI.app".to_string(),
                "CodeBuddy AI.app".to_string(),
                "workbuddy ai.app".to_string(),
                "codebuddy ai.app".to_string()
            ]
        );
        assert_eq!(
            macos_workbuddy_app_path_for(Region::Global),
            PathBuf::from("/Applications/WorkBuddy AI.app")
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_ps_filter_matches_case_sensitively_and_excludes_self() {
        let self_pid = std::process::id();
        // 假 pid 一律从 [`FAKE_PID_BASE`] 派生（写死小数字会撞上 runner 自己的 pid）。
        // +1 正常大写目录（应保留）；+2 小写目录（`pgrep -f` 不敏感会误命中，这里必须不命中）；
        // +3 全大写引用（旧实现大小写不敏感的典型反例）；+4 CodeBuddy（应保留）；
        // +5 args 含 buddy-switch（非自身 pid 也按自排除规则剔除）。
        let (kept_a, lower, shouty, kept_b, selfish) = (
            FAKE_PID_BASE + 1,
            FAKE_PID_BASE + 2,
            FAKE_PID_BASE + 3,
            FAKE_PID_BASE + 4,
            FAKE_PID_BASE + 5,
        );
        let stdout = format!(
            "{self_pid} /Applications/workbuddy-switch.app/Contents/MacOS/buddy-switch\n\
             {kept_a} /Applications/WorkBuddy.app/Contents/MacOS/WorkBuddy --foo\n\
             {lower} /Applications/workbuddy.app/Contents/MacOS/WorkBuddy\n\
             {shouty} /bin/zsh -c 'echo WORKBUDDY.APP/CONTENTS/MACOS mention'\n\
             {kept_b} /Applications/CodeBuddy.app/Contents/MacOS/CodeBuddy\n\
             {selfish} /opt/tool/buddy-switch/helper run\n"
        );
        let patterns = macos_main_patterns(None);
        let kept = filter_ps_rows(&stdout, &patterns, self_pid);
        let pids: Vec<u32> = kept.iter().map(|(pid, _)| *pid).collect();
        assert_eq!(pids, vec![kept_a, kept_b]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_bundle_filter_keeps_bundle_daemons_and_drops_self() {
        let self_pid = std::process::id();
        // 包内任意进程：主进程 + Contents/Resources 下守护 + 引用 bundle 的自家进程。
        // +12 用小写目录名（对应字面量全小写变体）。+14 是无关 .app，不误杀。
        // 假 pid 一律从 [`FAKE_PID_BASE`] 派生（同 `macos_ps_filter_*` 的理由）。
        let (main_proc, lower, daemon, other) = (
            FAKE_PID_BASE + 11,
            FAKE_PID_BASE + 12,
            FAKE_PID_BASE + 13,
            FAKE_PID_BASE + 14,
        );
        let stdout = format!(
            "{self_pid} /Applications/workbuddy-switch.app/Contents/MacOS/workbuddy-switch\n\
             {main_proc} /Applications/WorkBuddy.app/Contents/Resources/app.asar.unpacked/cli/vendor/sandbox/5.5.5/sandbox-center --config x\n\
             {lower} /Applications/workbuddy.app/Contents/Resources/.../sandbox-center\n\
             {daemon} node ~/.workbuddy/binaries/cliguard-daemon --app_bundle /Applications/WorkBuddy.app\n\
             {other} /Applications/SomeOther.app/Contents/MacOS/SomeOther\n"
        );
        let patterns = macos_bundle_patterns(None);
        let kept = filter_ps_rows(&stdout, &patterns, self_pid);
        let pids: Vec<u32> = kept.iter().map(|(pid, _)| *pid).collect();
        assert_eq!(pids, vec![main_proc, lower, daemon]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_extract_app_bundle_from_args() {
        assert_eq!(
            extract_app_bundle_from_args(
                "/Applications/WorkBuddy.app/Contents/MacOS/WorkBuddy --foo"
            ),
            Some(PathBuf::from("/Applications/WorkBuddy.app"))
        );
        assert_eq!(
            extract_app_bundle_from_args("/Applications/CodeBuddy.app/Contents/MacOS/CodeBuddy"),
            Some(PathBuf::from("/Applications/CodeBuddy.app"))
        );
        assert_eq!(extract_app_bundle_from_args("/usr/bin/ssh host"), None);
        assert_eq!(extract_app_bundle_from_args(""), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_app_bundle_candidates_order() {
        let cands = app_bundle_candidates(Path::new("/Users/tester"));
        let s: Vec<String> = cands
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            s,
            vec![
                "/Applications/WorkBuddy.app".to_string(),
                "/Applications/CodeBuddy.app".to_string(),
                "/Users/tester/Applications/WorkBuddy.app".to_string(),
                "/Users/tester/Applications/CodeBuddy.app".to_string(),
            ]
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_global_app_bundle_candidates_order() {
        let cands = app_bundle_candidates_for(Region::Global, Path::new("/Users/tester"));
        let s: Vec<String> = cands
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            s,
            vec![
                "/Applications/WorkBuddy AI.app".to_string(),
                "/Applications/CodeBuddy AI.app".to_string(),
                "/Users/tester/Applications/WorkBuddy AI.app".to_string(),
                "/Users/tester/Applications/CodeBuddy AI.app".to_string(),
            ]
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_is_app_bundle_requires_dir_with_info_plist() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-app-bundle-test-{}",
            uuid::Uuid::new_v4()
        ));
        let app = dir.join("WorkBuddy.app");
        std::fs::create_dir_all(app.join("Contents")).unwrap();
        std::fs::write(app.join("Contents").join("Info.plist"), "<plist/>").unwrap();
        assert!(is_app_bundle(&app));

        let contents = app.join("Contents");
        assert!(!is_app_bundle(&contents)); // Contents 不是 bundle 根

        let plain = dir.join("plain-dir");
        std::fs::create_dir_all(&plain).unwrap();
        assert!(!is_app_bundle(&plain)); // 无 Info.plist

        assert!(!is_app_bundle(&dir.join("missing.app"))); // 不存在
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 回归：可执行体名取自 plist，与包名无关（两个 WorkBuddy bundle 均为 `Electron`）。
    ///
    /// 可证伪：`bundle_executable` 改为按包名拼接时，第一条断言得到 `WorkBuddy AI`，
    /// 与期望的 `Electron` 不符。
    #[cfg(target_os = "macos")]
    #[test]
    fn bundle_executable_comes_from_the_plist_not_the_bundle_name() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-bundle-exe-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let app = dir.join("WorkBuddy AI.app");
        std::fs::create_dir_all(app.join("Contents").join("MacOS")).unwrap();
        std::fs::write(
            app.join("Contents").join("Info.plist"),
            "<plist><dict><key>CFBundleExecutable</key><string>Electron</string></dict></plist>",
        )
        .unwrap();

        assert_eq!(
            bundle_executable(&app),
            Some(app.join("Contents").join("MacOS").join("Electron"))
        );

        // 无 plist 或键缺失时返回 None，不猜测名称。
        std::fs::remove_file(app.join("Contents").join("Info.plist")).unwrap();
        assert_eq!(bundle_executable(&app), None);

        std::fs::remove_dir_all(dir).unwrap();
    }

    /// plist 中的名称含路径分隔符时，不得拼出 `Contents/MacOS` 之外的路径。
    #[cfg(target_os = "macos")]
    #[test]
    fn bundle_executable_rejects_names_that_escape_contents_macos() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-bundle-escape-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let app = dir.join("WorkBuddy AI.app");
        std::fs::create_dir_all(app.join("Contents").join("MacOS")).unwrap();
        std::fs::write(
            app.join("Contents").join("Info.plist"),
            "<plist><dict><key>CFBundleExecutable</key><string>../../../bin/sh</string></dict></plist>",
        )
        .unwrap();

        assert_eq!(bundle_executable(&app), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
