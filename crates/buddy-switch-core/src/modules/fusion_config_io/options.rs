//! 写请求与选项类型。

use crate::modules::fusion_cfg_env::precheck::DocKind;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// 单文件写请求。
///
/// `content` 为目标新内容的原始字节；`expected_before_sha256` 为可选 CAS 前置哈希（小写或
/// 大写 hex 均可，比对时忽略大小写）。结构序列化时**不参与**对外报告——报告只携带哈希与
/// 长度，绝不回显 `content` 原文字节。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WriteItem {
    /// 目标路径（可能是软链路径，内部会解析到真实落点）。
    pub path: PathBuf,
    /// 新内容原始字节。
    pub content: Vec<u8>,
    /// 可选 CAS：目标当前字节 SHA-256 hex。
    pub expected_before_sha256: Option<String>,
}

impl WriteItem {
    /// 文本便捷构造。
    pub fn text(path: impl Into<PathBuf>, content: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            content: content.into().into_bytes(),
            expected_before_sha256: None,
        }
    }

    /// 字节便捷构造。
    pub fn bytes(path: impl Into<PathBuf>, content: impl Into<Vec<u8>>) -> Self {
        Self {
            path: path.into(),
            content: content.into(),
            expected_before_sha256: None,
        }
    }
}

/// 配置写盘选项（安全默认值）。
#[derive(Debug, Clone)]
pub struct ConfigIoOptions {
    /// 显式指定预检文档类型；`None` 时按扩展名自动识别（受 [`Self::auto_precheck`] 控制）。
    pub precheck_kind: Option<DocKind>,
    /// 是否按扩展名自动启用预检；默认 `true`。
    pub auto_precheck: bool,
    /// 是否保留软链：`true` 时写入前逐级解析软链到真实落点，事务 rename 替换真实目标；
    /// `false` 时只做词法归一化，不解析软链。默认 `true`。
    pub preserve_symlink: bool,
    /// 软链最大解析跳数（与 Linux `MAXSYMLINKS` 对齐）。默认 40。
    pub max_symlink_hops: usize,
    /// 干跑：只跑计划 / 预检，绝不写盘、绝不创建事务 journal。默认 `false`。
    pub dry_run: bool,
    /// 目标缺失即拒绝（而非视为新建）。默认 `false`。
    pub fail_if_missing: bool,
}

impl Default for ConfigIoOptions {
    fn default() -> Self {
        Self {
            precheck_kind: None,
            auto_precheck: true,
            preserve_symlink: true,
            max_symlink_hops: 40,
            dry_run: false,
            fail_if_missing: false,
        }
    }
}

/// 按目标路径扩展名推断文档类型；未知扩展名返回 `None`（跳过预检）。
///
/// 映射规则：
/// - `.toml` → [`DocKind::Toml`]
/// - `.json` → [`DocKind::Json`]
/// - `.yaml` / `.yml` → [`DocKind::Yaml`]
/// - `.env`，或文件名含 `env`（如 `.env.prod`、`settings.env`）→ [`DocKind::DotEnv`]
pub fn infer_doc_kind(path: &std::path::Path) -> Option<DocKind> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "toml" => Some(DocKind::Toml),
        "json" => Some(DocKind::Json),
        "yaml" | "yml" => Some(DocKind::Yaml),
        "env" => Some(DocKind::DotEnv),
        _ => {
            if name.starts_with(".env") || name.contains("env") {
                Some(DocKind::DotEnv)
            } else {
                None
            }
        }
    }
}
