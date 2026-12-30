//! 跨层 JSON 干跑入口 [`config_io_transaction_preview`]：只跑纯计划，绝不写盘、绝不建 `txn_root`。

use crate::modules::fusion_config_io::options::{ConfigIoOptions, WriteItem};
use crate::modules::fusion_config_io::plan::plan_config_write;
use serde_json::json;
use std::path::PathBuf;

/// 输入 JSON 为对象数组：`[{"path": "...", "content": "...", "expectedBeforeSha256": "..."}]`。
///
/// - `path` 必填且非空；`content` 缺省为空字符串；`expectedBeforeSha256` 可选。
/// - 只执行 [`plan_config_write`]（干跑语义）：解析软链落点、CAS 前置比对、形状预检；
///   **不写任何目标文件，也不创建事务 journal 目录**。
/// - 结构非法（非数组、缺字段、空路径、JSON 无法解析）返回 `Err`，不 panic；
///   计划 / 预检失败返回 `ok: false` 的 JSON，错误信息不回显内容原文。
pub fn config_io_transaction_preview(files_json: String) -> Result<serde_json::Value, String> {
    let value: serde_json::Value =
        serde_json::from_str(&files_json).map_err(|e| format!("JSON 解析失败: {e}"))?;
    let arr = value
        .as_array()
        .ok_or_else(|| "输入必须是文件对象数组".to_string())?;
    if arr.is_empty() {
        return Err("文件列表为空".to_string());
    }

    let mut items: Vec<WriteItem> = Vec::with_capacity(arr.len());
    for (idx, entry) in arr.iter().enumerate() {
        let path = entry
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("第 {} 项缺少字符串 path 字段", idx))?;
        if path.is_empty() {
            return Err(format!("第 {} 项 path 为空", idx));
        }
        let content = entry
            .get("content")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let expected = entry
            .get("expectedBeforeSha256")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        items.push(WriteItem {
            path: PathBuf::from(path),
            content: content.as_bytes().to_vec(),
            expected_before_sha256: expected,
        });
    }

    let mut options = ConfigIoOptions::default();
    options.dry_run = true;

    match plan_config_write(&items, &options) {
        Ok(outcome) => {
            let passed = outcome
                .targets
                .iter()
                .filter(|t| t.precheck_passed == Some(true))
                .count();
            let skipped = outcome
                .targets
                .iter()
                .filter(|t| t.precheck_passed.is_none())
                .count();
            Ok(json!({
                "ok": true,
                "targets": outcome.targets,
                "precheckSummary": {
                    "total": outcome.targets.len(),
                    "passed": passed,
                    "skipped": skipped,
                },
            }))
        }
        Err(e) => Ok(json!({
            "ok": false,
            "error": {
                "code": e.code,
                "message": e.message,
                "line": e.line,
                "path": e.path,
            },
            "targets": [],
        })),
    }
}
