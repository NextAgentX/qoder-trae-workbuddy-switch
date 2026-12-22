//! server 通道「导出到路径」的纵深防御（A4-01）。
//!
//! ## 背景
//!
//! `POST /api/accounts/export-to-path`（及同族 legacy 路由）会把**明文凭据 JSON**
//! 写到调用方给定的绝对路径。core 层 [`buddy_switch_core::modules::export_import::validate_export_path`]
//! 只校验「绝对路径 + `.json` 后缀」，无法阻止 `C:\Windows\...`、`~/.ssh/...` 或
//! 符号链接替换等越界写入。本模块在 **server handler 层**补一道独立防线，**不改 core 校验语义**。
//!
//! ## 与桌面端的边界（重要）
//!
//! 桌面 App 的「保存到文件」走 **Tauri invoke + 系统保存对话框**（`src-tauri/src/commands.rs`
//! 的 `accounts_export_to_path` 等），**不经过本 server handler**，因此用户在保存对话框里
//! 选择任意目录的合法用法**不受本模块限制**。本模块只约束 HTTP server 通道（默认仅回环，
//! 非回环部署另受 `api_guard` 的 Bearer/X-Admin-Token 保护，见 `api_guard::guard`）。
//!
//! ## 规则（`resolve_export_path`）
//!
//! 1. 路径必须是绝对路径、文件名以 `.json` 结尾（大小写不敏感）；
//! 2. 目标本身若是**符号链接**或**已存在目录**，拒绝（防链接替换 / 目录写入）；
//! 3. 写前 `canonicalize` 目标**父目录**（解析全部符号链接），真实父目录必须位于
//!    允许根白名单内：用户主目录下的 `Downloads` / `Documents` / `Desktop`
//!    （Windows 取 `USERPROFILE`，类 Unix 取 `HOME`；不存在的目录跳过）；
//! 4. 显式设置环境变量 [`ALLOW_ANY_PATH_ENV`]=`1` 时**放宽根目录白名单**
//!    （高级用户 / 自动化测试逃生舱）；`.json` 后缀与符号链接 / 目录形态校验仍保留；
//! 5. 错误返回稳定错误码（见 [`CODE_OUTSIDE_ROOTS`] / [`CODE_BAD_TARGET`]），
//!    由 `crate::error_envelope::json_err_code` 包进既有 JSON 信封（追加 `code` 字段）。
//!
//! 本模块只做**纯决策 + 少量文件系统元数据检查**，不写文件；实际写入仍由 core 完成。

use std::path::{Path, PathBuf};

/// 高级用户 / 测试逃生舱：`=1` 时放宽允许根目录白名单（其余形态校验保留）。
pub const ALLOW_ANY_PATH_ENV: &str = "BUDDY_SWITCH_EXPORT_ALLOW_ANY_PATH";

/// 稳定错误码：目标父目录不在允许根白名单内（403）。
pub const CODE_OUTSIDE_ROOTS: &str = "export.path_outside_roots";

/// 稳定错误码：路径形态非法（空 / 非绝对 / 非 .json / 符号链接 / 目录 / 父目录缺失，400）。
pub const CODE_BAD_TARGET: &str = "export.bad_target";

/// 错误三元组：(HTTP 状态码, 稳定错误码, 用户可读消息)。
pub type ExportPathError = (u16, &'static str, String);

fn bad_target(message: impl Into<String>) -> ExportPathError {
    (400, CODE_BAD_TARGET, message.into())
}

fn outside_roots(message: impl Into<String>) -> ExportPathError {
    (403, CODE_OUTSIDE_ROOTS, message.into())
}

/// 取用户主目录：Windows 用 `USERPROFILE`，类 Unix 用 `HOME`；
/// 主变量缺失时跨平台回退另一个（容忍 Git-bash 注入 `HOME` 等环境）。
fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
    }
}

/// 允许的导出根目录：主目录下 `Downloads` / `Documents` / `Desktop`；
/// 仅保留**真实存在**的目录，并返回 canonicalize 后的绝对路径（供前缀比较）。
pub fn allowed_export_roots() -> Vec<PathBuf> {
    let Some(home) = home_dir() else {
        return Vec::new();
    };
    const SUBDIRS: [&str; 3] = ["Downloads", "Documents", "Desktop"];
    SUBDIRS
        .iter()
        .map(|sub| home.join(sub))
        .filter(|dir| dir.is_dir())
        .map(|dir| dir.canonicalize().unwrap_or(dir))
        .collect()
}

/// 路径前缀包含判断。Windows 上 canonicalize 结果带 `\\?\` 前缀且盘符大小写可能不一致，
/// 故额外做大小写不敏感比较；类 Unix 直接用 `Path::starts_with`。
fn path_within(child: &Path, root: &Path) -> bool {
    if child == root {
        return true;
    }
    #[cfg(windows)]
    {
        let normalize = |p: &Path| {
            p.to_string_lossy()
                .replace('/', "\\")
                .trim_end_matches('\\')
                .to_ascii_lowercase()
        };
        let child = normalize(child);
        let root = normalize(root);
        child == root || child.starts_with(&format!("{root}\\"))
    }
    #[cfg(not(windows))]
    {
        child.starts_with(root)
    }
}

/// 读取 [`ALLOW_ANY_PATH_ENV`]：仅精确值 `1`（trim 后）视为显式放宽。
fn allow_any_from_env() -> bool {
    std::env::var(ALLOW_ANY_PATH_ENV)
        .map(|value| value.trim() == "1")
        .unwrap_or(false)
}

/// 校验 server 通道的导出目标路径。
///
/// 成功返回**调用方给定的绝对路径**（trim 后，不做 canonicalize 改写，避免 `\\?\`
/// 前缀污染回显与 core 写入）；失败返回 [`ExportPathError`]。
///
/// 纯函数内核见 [`resolve_export_path_inner`]（`allow_any` 显式入参，便于单测）；
/// 本函数从环境变量读取逃生舱开关。
pub fn resolve_export_path(raw: &str, allowed_roots: &[PathBuf]) -> Result<PathBuf, ExportPathError> {
    resolve_export_path_inner(raw, allowed_roots, allow_any_from_env())
}

/// 纯决策内核：`allow_any=true` 时跳过根目录白名单（其余校验保留）。
pub fn resolve_export_path_inner(
    raw: &str,
    allowed_roots: &[PathBuf],
    allow_any: bool,
) -> Result<PathBuf, ExportPathError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(bad_target("导出路径不能为空"));
    }
    let target = Path::new(trimmed);

    if !target.is_absolute() {
        return Err(bad_target("导出路径必须是绝对路径"));
    }

    let suffix_ok = target
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
    if !suffix_ok {
        return Err(bad_target("导出文件名必须以 .json 结尾"));
    }

    // 目标本身的形态：符号链接一律拒绝（防链接替换到白名单外）；已存在目录拒绝。
    match std::fs::symlink_metadata(target) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(bad_target("目标文件是符号链接，拒绝写入"));
            }
            if meta.is_dir() {
                return Err(bad_target("目标路径是已存在的目录，拒绝写入"));
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            // 目标尚不存在：正常的「新建文件」场景，继续父目录校验。
        }
        Err(error) => {
            return Err(bad_target(format!("无法检查目标路径：{error}")));
        }
    }

    if !allow_any {
        let parent = target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or_else(|| bad_target("导出路径缺少父目录"))?;
        // canonicalize 父目录：解析 `..` 与父级符号链接，拿到真实落点再比白名单。
        let real_parent = parent.canonicalize().map_err(|error| {
            bad_target(format!("目标父目录不存在或无法解析：{error}"))
        })?;
        let roots: Vec<PathBuf> = allowed_roots
            .iter()
            .filter_map(|root| root.canonicalize().ok())
            .collect();
        let inside = roots.iter().any(|root| path_within(&real_parent, root));
        if !inside {
            return Err(outside_roots(format!(
                "导出目录不在允许的根目录（Downloads/Documents/Desktop）内；\
                 如确需写入其它位置，请设置 {ALLOW_ANY_PATH_ENV}=1 后重试，\
                 或使用桌面端保存对话框选择任意目录。"
            )));
        }
    }

    Ok(target.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// 测试用临时根目录（每个用例独立子目录，避免并行互踩）。
    fn temp_root(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-export-guard-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("创建临时根目录");
        dir
    }

    fn make_roots(root: &Path) -> Vec<PathBuf> {
        let downloads = root.join("Downloads");
        std::fs::create_dir_all(&downloads).unwrap();
        vec![downloads.canonicalize().unwrap()]
    }

    #[test]
    fn allows_json_inside_allowed_root() {
        let root = temp_root("ok");
        let roots = make_roots(&root);
        let target = root.join("Downloads").join("accounts.json");
        let resolved = resolve_export_path_inner(
            target.to_str().unwrap(),
            &roots,
            false,
        )
        .expect("允许根内的 .json 新文件应通过");
        assert_eq!(resolved, target);
    }

    #[test]
    fn rejects_relative_path() {
        let root = temp_root("rel");
        let roots = make_roots(&root);
        let err = resolve_export_path_inner("Downloads/accounts.json", &roots, false).unwrap_err();
        assert_eq!(err.0, 400);
        assert_eq!(err.1, CODE_BAD_TARGET);
        assert!(err.2.contains("绝对路径"), "{}", err.2);
    }

    #[test]
    fn rejects_non_json_suffix() {
        let root = temp_root("ext");
        let roots = make_roots(&root);
        let target = root.join("Downloads").join("accounts.txt");
        let err = resolve_export_path_inner(target.to_str().unwrap(), &roots, false).unwrap_err();
        assert_eq!(err.1, CODE_BAD_TARGET);
        assert!(err.2.contains(".json"), "{}", err.2);
    }

    #[test]
    fn rejects_traversal_escape_via_dotdot() {
        let root = temp_root("dotdot");
        let roots = make_roots(&root);
        // Downloads/../../escape.json 的真实父目录是临时根的上级，不在白名单内。
        let target = root
            .join("Downloads")
            .join("..")
            .join("..")
            .join("escape.json");
        let err = resolve_export_path_inner(target.to_str().unwrap(), &roots, false).unwrap_err();
        assert_eq!(err.0, 403, "越界逃逸应 403: {err:?}");
        assert_eq!(err.1, CODE_OUTSIDE_ROOTS);
    }

    #[test]
    fn rejects_absolute_path_outside_roots() {
        let root = temp_root("outside");
        let roots = make_roots(&root);
        let outside = std::env::temp_dir().join(format!(
            "buddy-switch-export-guard-outside-{}-{}.json",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let err = resolve_export_path_inner(outside.to_str().unwrap(), &roots, false).unwrap_err();
        assert_eq!(err.0, 403);
        assert_eq!(err.1, CODE_OUTSIDE_ROOTS);
    }

    #[test]
    fn rejects_existing_directory_with_json_suffix() {
        let root = temp_root("dir");
        let roots = make_roots(&root);
        let dir_target = root.join("Downloads").join("adir.json");
        std::fs::create_dir_all(&dir_target).unwrap();
        let err = resolve_export_path_inner(dir_target.to_str().unwrap(), &roots, false).unwrap_err();
        assert_eq!(err.1, CODE_BAD_TARGET);
        assert!(err.2.contains("目录"), "{}", err.2);
    }

    #[test]
    fn rejects_symlink_target_when_supported() {
        let root = temp_root("symlink");
        let roots = make_roots(&root);
        let real_file = root.join("Downloads").join("real.json");
        std::fs::write(&real_file, b"{}").unwrap();
        let link = root.join("Downloads").join("link.json");
        #[cfg(unix)]
        let symlink_ok = std::os::unix::fs::symlink(&real_file, &link).is_ok();
        #[cfg(windows)]
        let symlink_ok = std::os::windows::fs::symlink_file(&real_file, &link).is_ok();
        #[cfg(not(any(unix, windows)))]
        let symlink_ok = false;

        if !symlink_ok {
            // 无权限 / 不支持创建符号链接的环境（如未开开发者模式的 Windows）跳过本用例。
            eprintln!("跳过符号链接用例：当前环境无法创建符号链接");
            return;
        }
        let err = resolve_export_path_inner(link.to_str().unwrap(), &roots, false).unwrap_err();
        assert_eq!(err.1, CODE_BAD_TARGET);
        assert!(err.2.contains("符号链接"), "{}", err.2);
    }

    #[test]
    fn allow_any_relaxes_root_whitelist_but_keeps_suffix_check() {
        let root = temp_root("any");
        let roots = make_roots(&root);
        let outside = std::env::temp_dir().join(format!(
            "buddy-switch-export-guard-any-{}-{}.json",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        // allow_any=true：白名单放宽，临时目录也允许。
        assert!(resolve_export_path_inner(outside.to_str().unwrap(), &roots, true).is_ok());
        // 但 .json 后缀形态校验仍在。
        let bad_ext = std::env::temp_dir().join("not-json.txt");
        let err = resolve_export_path_inner(bad_ext.to_str().unwrap(), &roots, true).unwrap_err();
        assert_eq!(err.1, CODE_BAD_TARGET);
    }

    /// 环境变量逃生舱接线（串行化，避免与其它用例的 env 读写并行互踩）。
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn env_allow_any_is_read_by_public_entrypoint() {
        let _guard = ENV_LOCK.lock().unwrap();
        let root = temp_root("env");
        let roots = make_roots(&root);
        let outside = std::env::temp_dir().join(format!(
            "buddy-switch-export-guard-env-{}-{}.json",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let raw = outside.to_str().unwrap().to_string();

        // 未设置：越界被拒。
        std::env::remove_var(ALLOW_ANY_PATH_ENV);
        assert!(resolve_export_path(&raw, &roots).is_err());

        // 显式 =1：放行。
        std::env::set_var(ALLOW_ANY_PATH_ENV, "1");
        assert!(resolve_export_path(&raw, &roots).is_ok());

        // 其它值（如 "true"）不视为显式放宽。
        std::env::set_var(ALLOW_ANY_PATH_ENV, "true");
        assert!(resolve_export_path(&raw, &roots).is_err());

        std::env::remove_var(ALLOW_ANY_PATH_ENV);
    }
}
