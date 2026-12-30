//! 根包含安全策略：写请求落点必须位于至少一个允许根目录之内（fail-closed）。
//!
//! 预检在任何事务写盘之前整体执行：发现任一文件越界即整体拒绝（0 文件被修改、不产生
//! 半成品 journal）。落点解析与事务写盘使用同一套软链 / 词法归一化逻辑，防止软链跳出根。

use super::error::{codes, ConfigIoError};
use super::options::{ConfigIoOptions, WriteItem};
use super::plan::ConfigWriteOutcome;
use super::txn_write::run_committed_write;
use crate::modules::fusion_cfg_env::atomic_symlink::{
    ensure_within_root, lexical_normalize, resolve_symlink_target,
};
use std::path::{Path, PathBuf};

/// 允许写盘根目录集合。空集合 fail-closed，拒绝一切写入。
#[derive(Debug, Clone, Default)]
pub struct WriteRootPolicy {
    pub allowed_roots: Vec<PathBuf>,
}

impl WriteRootPolicy {
    /// 用给定根目录集合构造策略（元素会在预检时逐一根包含校验）。
    pub fn new(allowed_roots: Vec<PathBuf>) -> Self {
        Self { allowed_roots }
    }
}

/// 把单个请求路径解析到与事务写盘同一套真实落点（软链逐级解析或词法归一化）。
fn resolve_landing(
    item: &WriteItem,
    options: &ConfigIoOptions,
) -> Result<PathBuf, ConfigIoError> {
    let resolved = if options.preserve_symlink {
        resolve_symlink_target(&item.path, options.max_symlink_hops)
            .map_err(|e| {
                ConfigIoError::new(codes::SYMLINK_ESCAPE, format!("软链解析失败: {e}"))
                    .with_path(&item.path)
            })?
    } else {
        lexical_normalize(&item.path)
    };
    Ok(resolved)
}

/// 校验每个落点是否位于至少一个允许根之内；空 `allowed_roots` 直接拒绝（fail-closed）。
///
/// 不执行任何写盘动作；落点解析失败（软链成环 / 超限）同样拒绝。
pub fn validate_write_roots(
    files: &[WriteItem],
    allowed_roots: &[PathBuf],
) -> Result<(), ConfigIoError> {
    let options = ConfigIoOptions::default();
    validate_write_roots_with(files, allowed_roots, &options)
}

/// 内部预检：按给定解析选项校验落点。
fn validate_write_roots_with(
    files: &[WriteItem],
    allowed_roots: &[PathBuf],
    options: &ConfigIoOptions,
) -> Result<(), ConfigIoError> {
    if allowed_roots.is_empty() {
        return Err(ConfigIoError::new(
            codes::ROOT_ESCAPE,
            "允许根目录列表为空（fail-closed）",
        ));
    }
    for item in files {
        let landing = resolve_landing(item, options)?;
        let mut inside = false;
        for root in allowed_roots {
            match ensure_within_root(root, &landing) {
                Ok(_) => {
                    inside = true;
                    break;
                }
                Err(_) => continue,
            }
        }
        if !inside {
            return Err(ConfigIoError::new(
                codes::ROOT_ESCAPE,
                "落点逃逸出允许根目录",
            )
            .with_path(&item.path));
        }
    }
    Ok(())
}

/// 带根包含策略的事务写盘入口：预检通过后复用标准事务写盘流程。
///
/// - 先 [`validate_write_roots_with`] 整体预检；任一文件越界则整体拒绝，0 文件被修改、
///   不产生半成品 journal；
/// - 预检通过后行为与 [`super::write_config_transactional`] 一致（含跨进程排他锁、
///   崩溃残留恢复、CAS / 预检 / 提交后哈希校验）。
pub fn write_config_transactional_in_roots(
    txn_root: &Path,
    files: &[WriteItem],
    options: &ConfigIoOptions,
    policy: &WriteRootPolicy,
) -> Result<ConfigWriteOutcome, ConfigIoError> {
    validate_write_roots_with(files, &policy.allowed_roots, options)?;
    run_committed_write(txn_root, files, options)
}
