//! 纯计划 / 预检：[`plan_config_write`] 不写任何目标文件，也不创建事务 journal。

use crate::modules::fusion_cfg_env::atomic_symlink::{
    lexical_normalize, resolve_symlink_target,
};
use crate::modules::fusion_cfg_env::precheck::{precheck_document, DocKind};
use crate::modules::fusion_config_io::error::{codes, ConfigIoError};
use crate::modules::fusion_config_io::options::{infer_doc_kind, ConfigIoOptions, WriteItem};
use crate::modules::fusion_txn_recovery::util::sha256_hex;
use serde::Serialize;
use std::path::PathBuf;

/// 单个目标的计划 / 结果报告（序列化友好，**不含内容原文字节**）。
#[derive(Debug, Clone, Serialize)]
pub struct PlannedTarget {
    /// 调用方原始请求路径。
    pub requested_path: PathBuf,
    /// 软链解析后的真实落点。
    pub resolved_target: PathBuf,
    /// 写前目标是否存在。
    pub before_existed: bool,
    /// 写前目标字节 SHA-256 hex（存在时）。
    pub before_sha256: Option<String>,
    /// 新内容字节 SHA-256 hex。
    pub after_sha256: String,
    /// 新内容字节长度。
    pub bytes_len: usize,
    /// 计划动作：`create` / `overwrite` / `noop` / `dry_run`。
    pub action: String,
    /// 参与预检的文档类型（小写名）；跳过预检为 `None`。
    pub precheck_kind: Option<String>,
    /// 预检是否通过；跳过预检为 `None`。
    pub precheck_passed: Option<bool>,
    /// 是否携带了用户显式 CAS 期望哈希。
    pub expected_cas: bool,
}

/// 一次写计划 / 提交的整体结果报告。
#[derive(Debug, Clone, Serialize)]
pub struct ConfigWriteOutcome {
    /// 逐目标计划 / 结果。
    pub targets: Vec<PlannedTarget>,
    /// 事务是否已提交落盘。
    pub committed: bool,
    /// 本次写前恢复是否清理了上次崩溃残留（回滚或清理已完成事务）。
    pub recovered_before_write: bool,
    /// 写前恢复逆序回滚的事务数。
    pub recovered_rolled_back: usize,
    /// 写前恢复清理的已提交事务数。
    pub recovered_committed_cleaned: usize,
    /// 写前恢复隔离的坏 manifest 数。
    pub recovered_corrupt_quarantined: usize,
    /// 本次涉及的新内容总字节数。
    pub total_bytes: usize,
}

impl ConfigWriteOutcome {
    /// 构造一个未提交的空计划报告。
    fn empty() -> Self {
        Self {
            targets: Vec::new(),
            committed: false,
            recovered_before_write: false,
            recovered_rolled_back: 0,
            recovered_committed_cleaned: 0,
            recovered_corrupt_quarantined: 0,
            total_bytes: 0,
        }
    }
}

fn kind_name(kind: DocKind) -> &'static str {
    match kind {
        DocKind::Toml => "toml",
        DocKind::Yaml => "yaml",
        DocKind::Json => "json",
        DocKind::DotEnv => "dotenv",
    }
}

fn sha_eq(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// 内容是否全部为 ASCII 空白。
fn all_whitespace(bytes: &[u8]) -> bool {
    bytes.iter().all(|b| b.is_ascii_whitespace())
}

/// 严格 `.env` 预检：拒绝非法 UTF-8、非法键名、值未闭合的引号。
///
/// 报错消息只给结构问题描述，**不回显条目值片段**，避免密钥进入日志 / 错误串。
/// 返回 `(行号, 消息)`；行号为物理行号（1 起），无法定位时为 `None`。
fn strict_check_dotenv(bytes: &[u8]) -> Result<(), (Option<usize>, String)> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| (None, "环境变量文件不是合法 UTF-8".to_string()))?;
    for (line_idx, line) in text.lines().enumerate() {
        let line_no = Some(line_idx + 1);
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let body = trimmed.strip_prefix("export ").unwrap_or(trimmed);
        let Some((key, value)) = body.split_once('=') else {
            return Err((line_no, "环境变量条目缺少 '=' 分隔符".to_string()));
        };
        let key = key.trim();
        let valid_key = !key.is_empty()
            && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !valid_key {
            return Err((line_no, "环境变量条目键名不合法".to_string()));
        }
        let value = value.trim_start();
        let Some(open) = value
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\'' | '`'))
        else {
            continue;
        };
        let mut closed = false;
        let mut chars = value.chars().skip(1);
        while let Some(ch) = chars.next() {
            match ch {
                '\\' => {
                    chars.next();
                }
                c if c == open => {
                    closed = true;
                    break;
                }
                _ => {}
            }
        }
        if !closed {
            return Err((line_no, "环境变量条目引号未闭合".to_string()));
        }
    }
    Ok(())
}

/// 纯计划：解析软链落点、读取写前状态、CAS 比对、形状预检，计算计划动作。
///
/// 本函数**不创建 / 修改任何目标文件，也不创建事务 journal 目录**。
pub fn plan_config_write(
    files: &[WriteItem],
    options: &ConfigIoOptions,
) -> Result<ConfigWriteOutcome, ConfigIoError> {
    let mut outcome = ConfigWriteOutcome::empty();
    for item in files {
        let planned = plan_one(item, options)?;
        outcome.total_bytes += planned.bytes_len;
        outcome.targets.push(planned);
    }
    Ok(outcome)
}

fn plan_one(item: &WriteItem, options: &ConfigIoOptions) -> Result<PlannedTarget, ConfigIoError> {
    let requested = &item.path;
    if requested.as_os_str().is_empty() {
        return Err(ConfigIoError::new(codes::INVALID_ARG, "目标路径为空"));
    }

    // 1) 软链落点解析。
    let resolved = if options.preserve_symlink {
        resolve_symlink_target(requested, options.max_symlink_hops).map_err(|e| {
            ConfigIoError::new(codes::SYMLINK_ESCAPE, format!("软链解析失败: {e}")).with_path(requested)
        })?
    } else {
        lexical_normalize(requested)
    };

    // 2) 读取写前状态。
    let current = match std::fs::read(requested) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            return Err(ConfigIoError::new(codes::IO, format!("读取目标失败: {e}"))
                .with_path(requested))
        }
    };
    let before_existed = current.is_some();
    let before_sha256 = current.as_ref().map(|b| sha256_hex(b));

    if !before_existed && options.fail_if_missing {
        return Err(ConfigIoError::new(codes::INVALID_ARG, "目标缺失且 fail_if_missing 为 true")
            .with_path(requested));
    }

    // 3) CAS 前置哈希比对（忽略大小写）。
    let expected_cas = item.expected_before_sha256.is_some();
    if let Some(expected) = &item.expected_before_sha256 {
        match &before_sha256 {
            None if expected == "missing" => {}
            None => {
                return Err(ConfigIoError::new(
                    codes::CAS_MISMATCH,
                    "目标缺失但携带了 CAS 期望哈希",
                )
                .with_path(requested));
            }
            Some(actual) => {
                if !sha_eq(expected, actual) {
                    return Err(ConfigIoError::new(
                        codes::CAS_MISMATCH,
                        "CAS 前置哈希与当前文件不符",
                    )
                    .with_path(requested));
                }
            }
        }
    }

    // 4) 预检文档类型。
    let kind = options.precheck_kind.or_else(|| {
        if options.auto_precheck {
            infer_doc_kind(requested)
        } else {
            None
        }
    });

    // 5) NUL 字节检查（文本配置）。
    if kind.is_some() && item.content.contains(&0u8) {
        return Err(ConfigIoError::new(
            codes::NUL_BYTE,
            "文本配置内容包含 NUL 字节",
        )
        .with_path(requested));
    }

    // 6) 形状预检（空白内容跳过）。
    //
    // `.env` 沿用 cc-switch 严格兼容模式：未闭合引号 / 非法键名直接在预检阶段拒绝；
    // 宽容解析只保留给 fusion_cfg_env 默认方言的其它外部调用方，本写入口不放行坏 `.env`。
    let mut precheck_passed: Option<bool> = None;
    if let Some(kind) = kind {
        if all_whitespace(&item.content) {
            precheck_passed = Some(true);
        } else if kind == DocKind::DotEnv {
            strict_check_dotenv(&item.content).map_err(|(line, message)| {
                ConfigIoError::new(codes::PRECHECK_FAILED, format!("预检失败: {message}"))
                    .with_path(requested)
                    .with_line(line)
            })?;
            precheck_passed = Some(true);
        } else {
            let summary = precheck_document(kind, &item.content).map_err(|issue| {
                ConfigIoError::new(
                    codes::PRECHECK_FAILED,
                    format!("预检失败: {}", issue.message),
                )
                .with_path(requested)
                .with_line(issue.line)
            })?;
            if summary.multi_document {
                return Err(ConfigIoError::new(
                    codes::PRECHECK_FAILED,
                    "YAML 多文档配置暂不支持单文档写入",
                )
                .with_path(requested));
            }
            precheck_passed = Some(true);
        }
    }

    // 7) 计划动作。
    let after_sha256 = sha256_hex(&item.content);
    let action: &str = match &current {
        None => "create",
        Some(existing) if existing == &item.content => "noop",
        Some(_) => "overwrite",
    };

    Ok(PlannedTarget {
        requested_path: requested.clone(),
        resolved_target: resolved,
        before_existed,
        before_sha256,
        after_sha256,
        bytes_len: item.content.len(),
        action: action.to_string(),
        precheck_kind: kind.map(|k| kind_name(k).to_string()),
        precheck_passed,
        expected_cas,
    })
}
