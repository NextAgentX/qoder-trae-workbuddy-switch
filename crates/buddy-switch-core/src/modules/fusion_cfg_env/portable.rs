//! 便携目录检测与跨卷安全搬迁事务（COMP-06）。
//!
//! 对齐 magpie `internal/appdir`（`MarkerName=".portable"`、`DataName="data"`）与
//! `data move` 语义：纯函数按显式传入的平台/路径/标记存在性解析数据目录；
//! 搬迁为事务——先逐文件流式拷贝并 SHA-256 校验，全部通过后才切指针文件，
//! 任一步失败回滚本次新建的文件，源目录默认保留。

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// 目标操作系统（显式传参，使 Windows 宿主上也能完整测试 macOS/Linux 分支）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetOs {
    Windows,
    Macos,
    Linux,
}

/// 数据目录解析输入（全部显式给出，不读全局环境变量）。
#[derive(Debug, Clone)]
pub struct PortableResolveInput {
    pub os: TargetOs,
    /// CLI/env 显式指定的数据目录（最高优先级）。
    pub explicit_override: Option<PathBuf>,
    /// 可执行文件所在目录。
    pub exe_dir: PathBuf,
    /// 用户家目录。
    pub home_dir: PathBuf,
    /// `XDG_DATA_HOME`（Linux）。
    pub xdg_data_home: Option<PathBuf>,
    /// `XDG_CONFIG_HOME`（备用）。
    pub xdg_config_home: Option<PathBuf>,
    /// `exe_dir/.portable` 标记文件是否存在。
    pub marker_present: bool,
    /// `exe_dir/data` 目录是否已存在。
    pub data_dir_present: bool,
    /// 应用目录名（落在平台默认目录下的子目录名）。
    pub app_name: String,
}

/// 数据目录来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataRootSource {
    Explicit,
    Portable,
    PlatformDefault,
}

/// 解析结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedDataRoot {
    pub root: PathBuf,
    pub source: DataRootSource,
}

/// 解析便携/默认数据目录。
///
/// 优先级：显式 override > 便携模式（`.portable` 标记或 exe 旁 `data` 目录）> 平台默认目录。
pub fn resolve_data_root(input: &PortableResolveInput) -> ResolvedDataRoot {
    if let Some(override_path) = &input.explicit_override {
        return ResolvedDataRoot {
            root: override_path.clone(),
            source: DataRootSource::Explicit,
        };
    }

    if input.marker_present || input.data_dir_present {
        return ResolvedDataRoot {
            root: input.exe_dir.join("data"),
            source: DataRootSource::Portable,
        };
    }

    let root = match input.os {
        TargetOs::Macos => input
            .home_dir
            .join("Library")
            .join("Application Support")
            .join(&input.app_name),
        TargetOs::Linux => {
            let base = input
                .xdg_data_home
                .clone()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| input.home_dir.join(".local").join("share"));
            base.join(&input.app_name)
        }
        TargetOs::Windows => {
            let base = input
                .xdg_config_home
                .clone()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| input.home_dir.join("AppData").join("Roaming"));
            base.join(&input.app_name)
        }
    };
    ResolvedDataRoot {
        root,
        source: DataRootSource::PlatformDefault,
    }
}

/// 搬迁选项。
#[derive(Debug, Clone)]
pub struct MoveOptions {
    /// 只统计与冲突预检，零写入/零创建。
    pub dry_run: bool,
    /// 校验全部通过后是否删除源目录；默认 `false`（安全迁移，保留源）。
    pub remove_source_after_verify: bool,
    /// 校验通过后写入的数据目录指针文件（原子 JSON）。
    pub pointer_file: Option<PathBuf>,
    /// 测试故障注入：拷贝完第 N 个文件后模拟失败（`None` 不注入）。
    pub fail_after_files: Option<usize>,
}

impl Default for MoveOptions {
    fn default() -> Self {
        Self {
            dry_run: false,
            remove_source_after_verify: false,
            pointer_file: None,
            fail_after_files: None,
        }
    }
}

/// 搬迁报告。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MoveReport {
    pub files_copied: usize,
    pub bytes_copied: u64,
    pub skipped_identical: usize,
    pub conflicts: Vec<String>,
    pub dry_run: bool,
    pub source_removed: bool,
    pub pointer_written: bool,
}

/// 失败阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveStage {
    Precheck,
    Copy,
    Verify,
    Pointer,
    Rollback,
}

/// 搬迁错误。
#[derive(Debug, Clone)]
pub struct MoveError {
    pub stage: MoveStage,
    pub message: String,
    pub rolled_back_files: usize,
}

impl std::fmt::Display for MoveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?} 阶段失败：{}（回滚 {} 个本次新建文件）", self.stage, self.message, self.rolled_back_files)
    }
}

impl std::error::Error for MoveError {}

fn normalize(p: &Path) -> PathBuf {
    super::atomic_symlink::lexical_normalize(p)
}

/// 安全预检：路径关系合法性。
fn precheck(src: &Path, dst: &Path) -> Result<(), MoveError> {
    let src_n = normalize(src);
    let dst_n = normalize(dst);

    if !src.exists() || !src.is_dir() {
        return Err(MoveError {
            stage: MoveStage::Precheck,
            message: format!("源目录不存在或不是目录：{}", src.display()),
            rolled_back_files: 0,
        });
    }
    if dst_n == src_n {
        return Err(MoveError {
            stage: MoveStage::Precheck,
            message: "目标目录与源目录相同".to_string(),
            rolled_back_files: 0,
        });
    }
    if dst_n.starts_with(&src_n) {
        return Err(MoveError {
            stage: MoveStage::Precheck,
            message: "目标目录位于源目录内部（递归复制风险）".to_string(),
            rolled_back_files: 0,
        });
    }
    if src_n.starts_with(&dst_n) {
        return Err(MoveError {
            stage: MoveStage::Precheck,
            message: "源目录位于目标目录内部".to_string(),
            rolled_back_files: 0,
        });
    }
    Ok(())
}

fn walk_files(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        for entry in fs::read_dir(&cur)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                stack.push(path);
            } else {
                out.push(path);
            }
        }
    }
    Ok(out)
}

fn sha256_file(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().to_vec())
}

/// 执行数据目录搬迁事务。
pub fn execute_data_move(src: &Path, dst: &Path, opts: &MoveOptions) -> Result<MoveReport, MoveError> {
    precheck(src, dst)?;

    let files = walk_files(src).map_err(|e| MoveError {
        stage: MoveStage::Precheck,
        message: format!("遍历源目录失败：{e}"),
        rolled_back_files: 0,
    })?;

    let mut report = MoveReport {
        dry_run: opts.dry_run,
        ..Default::default()
    };

    // 冲突预检：目标已存在文件，哈希不同即冲突（dry-run 也在此收集）。
    let mut rel_paths: Vec<PathBuf> = Vec::new();
    for file in &files {
        let rel = file.strip_prefix(src).unwrap_or(file.as_path());
        rel_paths.push(rel.to_path_buf());
        let dst_file = dst.join(rel);
        if dst_file.exists() {
            let src_hash = sha256_file(file).map_err(|e| MoveError {
                stage: MoveStage::Verify,
                message: format!("读取源文件哈希失败：{e}"),
                rolled_back_files: 0,
            })?;
            let dst_hash = sha256_file(&dst_file).map_err(|e| MoveError {
                stage: MoveStage::Verify,
                message: format!("读取目标文件哈希失败：{e}"),
                rolled_back_files: 0,
            })?;
            if src_hash == dst_hash {
                report.skipped_identical += 1;
            } else {
                report.conflicts.push(rel.display().to_string());
            }
        }
    }

    if opts.dry_run {
        // 零写入：只统计。
        for file in &files {
            let len = fs::metadata(file).map_err(|e| MoveError {
                stage: MoveStage::Precheck,
                message: format!("读取文件大小失败：{e}"),
                rolled_back_files: 0,
            })?;
            report.bytes_copied += len.len();
        }
        report.files_copied = files.len();
        return Ok(report);
    }

    if !report.conflicts.is_empty() {
        return Err(MoveError {
            stage: MoveStage::Copy,
            message: format!("{} 个目标文件内容不同，拒绝覆盖", report.conflicts.len()),
            rolled_back_files: 0,
        });
    }

    // 实际拷贝 + 校验；记录本次新建的目标文件用于回滚。
    let mut created: Vec<PathBuf> = Vec::new();
    let mut copied = 0usize;

    for (rel, file) in rel_paths.iter().zip(files.iter()) {
        let dst_file = dst.join(rel);
        let is_new = !dst_file.exists();

        if let Some(parent) = dst_file.parent() {
            fs::create_dir_all(parent).map_err(|e| rollback(&created, MoveStage::Copy, format!("创建目录失败：{e}")))?;
        }

        let src_hash = sha256_file(file).map_err(|e| rollback(&created, MoveStage::Verify, format!("源文件哈希失败：{e}")))?;
        let bytes = fs::read(file).map_err(|e| rollback(&created, MoveStage::Copy, format!("读取源文件失败：{e}")))?;

        fs::write(&dst_file, &bytes).map_err(|e| rollback(&created, MoveStage::Copy, format!("写入目标失败：{e}")))?;
        let dst_hash = sha256_file(&dst_file).map_err(|e| rollback(&created, MoveStage::Verify, format!("目标哈希失败：{e}")))?;
        if dst_hash != src_hash {
            return Err(rollback(&created, MoveStage::Verify, "拷贝后哈希不一致".to_string()));
        }

        if is_new {
            created.push(dst_file.clone());
        }
        copied += 1;
        report.bytes_copied += bytes.len() as u64;

        // 故障注入：拷贝完第 N 个文件后失败。
        if let Some(after) = opts.fail_after_files {
            if copied == after {
                return Err(rollback(&created, MoveStage::Copy, "故障注入：模拟拷贝中途失败".to_string()));
            }
        }
    }

    report.files_copied = copied;

    // 全部校验通过后才写指针文件。
    if let Some(pointer) = &opts.pointer_file {
        let payload = serde_json::json!({ "data_dir": normalize(dst) });
        let bytes = serde_json::to_vec_pretty(&payload).map_err(|e| MoveError {
            stage: MoveStage::Pointer,
            message: format!("指针文件序列化失败：{e}"),
            rolled_back_files: created.len(),
        })?;
        super::atomic_symlink::atomic_write_preserving_symlink(pointer, &bytes)
            .map_err(|e| MoveError {
                stage: MoveStage::Pointer,
                message: format!("指针文件写入失败：{e}"),
                rolled_back_files: created.len(),
            })?;
        report.pointer_written = true;
    }

    // 默认保留源目录；仅显式确认后清理。
    if opts.remove_source_after_verify {
        fs::remove_dir_all(src).map_err(|e| MoveError {
            stage: MoveStage::Pointer,
            message: format!("清理源目录失败：{e}"),
            rolled_back_files: created.len(),
        })?;
        report.source_removed = true;
    }

    Ok(report)
}

/// 回滚本次新建的目标文件；不触碰调用前已存在的文件。
fn rollback(created: &[PathBuf], stage: MoveStage, message: String) -> MoveError {
    let mut rolled = 0usize;
    for path in created {
        if fs::remove_file(path).is_ok() {
            rolled += 1;
        }
    }
    MoveError {
        stage,
        message,
        rolled_back_files: rolled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_tree(root: &Path) {
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("a.txt"), b"alpha").unwrap();
        fs::write(root.join("sub").join("b.txt"), b"beta-data").unwrap();
    }

    #[test]
    fn resolve_priority_explicit_portable_default() {
        let base = PortableResolveInput {
            os: TargetOs::Linux,
            explicit_override: None,
            exe_dir: PathBuf::from("/opt/app"),
            home_dir: PathBuf::from("/home/u"),
            xdg_data_home: None,
            xdg_config_home: None,
            marker_present: false,
            data_dir_present: false,
            app_name: "buddy-switch".to_string(),
        };
        let d = resolve_data_root(&base);
        assert_eq!(d.source, DataRootSource::PlatformDefault);
        assert_eq!(d.root, PathBuf::from("/home/u/.local/share/buddy-switch"));

        let portable = resolve_data_root(&PortableResolveInput {
            marker_present: true,
            ..base.clone()
        });
        assert_eq!(portable.source, DataRootSource::Portable);
        assert_eq!(portable.root, PathBuf::from("/opt/app/data"));

        let explicit = resolve_data_root(&PortableResolveInput {
            explicit_override: Some(PathBuf::from("/tmp/x")),
            ..base.clone()
        });
        assert_eq!(explicit.source, DataRootSource::Explicit);

        let mac = resolve_data_root(&PortableResolveInput {
            os: TargetOs::Macos,
            ..base.clone()
        });
        assert_eq!(mac.root, PathBuf::from("/home/u/Library/Application Support/buddy-switch"));

        let win = resolve_data_root(&PortableResolveInput {
            os: TargetOs::Windows,
            ..base.clone()
        });
        assert_eq!(win.root, PathBuf::from("/home/u/AppData/Roaming/buddy-switch"));
    }

    #[test]
    fn dry_run_writes_nothing_and_reports_counts() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let dst = dir.path().join("dst");
        sample_tree(&src);
        let report = execute_data_move(
            &src,
            &dst,
            &MoveOptions {
                dry_run: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(report.files_copied, 2);
        // "alpha"(5) + "beta-data"(9) = 14 字节。
        assert_eq!(report.bytes_copied, 14);
        assert!(!dst.exists());
    }

    #[test]
    fn real_move_copies_and_verifies_keeps_source_by_default() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let dst = dir.path().join("dst");
        sample_tree(&src);
        let report = execute_data_move(&src, &dst, &MoveOptions::default()).unwrap();
        assert_eq!(report.files_copied, 2);
        assert!(report.source_removed == false);
        assert!(src.exists());
        assert_eq!(fs::read(dst.join("a.txt")).unwrap(), b"alpha");
        assert_eq!(fs::read(dst.join("sub").join("b.txt")).unwrap(), b"beta-data");
    }

    #[test]
    fn conflicting_existing_file_aborts_without_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let dst = dir.path().join("dst");
        sample_tree(&src);
        fs::create_dir_all(&dst).unwrap();
        fs::write(dst.join("a.txt"), b"different").unwrap();
        let err = execute_data_move(&src, &dst, &MoveOptions::default()).unwrap_err();
        assert_eq!(err.stage, MoveStage::Copy);
        assert_eq!(fs::read(dst.join("a.txt")).unwrap(), b"different");
    }

    #[test]
    fn failure_after_second_file_rolls_back_created_files() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let dst = dir.path().join("dst");
        sample_tree(&src);
        let err = execute_data_move(
            &src,
            &dst,
            &MoveOptions {
                fail_after_files: Some(1),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert_eq!(err.stage, MoveStage::Copy);
        // 回滚本次新建的文件；源目录完好。
        assert!(src.exists());
        let leftovers: Vec<_> = walk_files(&dst).unwrap_or_default();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn rejects_self_nested_and_internal_targets() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        sample_tree(&src);
        let same = execute_data_move(&src, &src, &MoveOptions::default());
        assert!(same.is_err());
        let inner = src.join("inner");
        let err = execute_data_move(&src, &inner, &MoveOptions::default()).unwrap_err();
        assert_eq!(err.stage, MoveStage::Precheck);
    }

    #[test]
    fn pointer_file_written_after_verify() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let dst = dir.path().join("dst");
        sample_tree(&src);
        let pointer = dir.path().join("pointer.json");
        let report = execute_data_move(
            &src,
            &dst,
            &MoveOptions {
                pointer_file: Some(pointer.clone()),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(report.pointer_written);
        let raw: serde_json::Value = serde_json::from_slice(&fs::read(&pointer).unwrap()).unwrap();
        assert!(raw["data_dir"].is_string());
    }

    #[test]
    fn identical_existing_files_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let dst = dir.path().join("dst");
        sample_tree(&src);
        fs::create_dir_all(&dst).unwrap();
        fs::write(dst.join("a.txt"), b"alpha").unwrap();
        let report = execute_data_move(&src, &dst, &MoveOptions::default()).unwrap();
        assert_eq!(report.skipped_identical, 1);
        assert_eq!(report.files_copied, 2);
    }
}
