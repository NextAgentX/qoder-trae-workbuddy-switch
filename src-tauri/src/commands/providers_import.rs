//! P6 · 供应商导入（cc-switch / Claude Code / Codex / Alma / 剪贴板 / 导入链接）的 Tauri 命令。
//!
//! 与 server 侧 `api::providers_import` 以及前端 `src/lib/api/providers-import.ts` 共用同一 core 函数：
//! 预览只读 / 脱敏 / 单源失败降级；导入只落用户勾选候选到既有 Provider 台账（id 冲突跳过并报告），
//! 绝不写授权账号 / 凭据存储，也不修改任何来源文件。
//!
//! 读本地配置 / 只读 SQLite 属磁盘 IO，按命令线程约定走 `spawn_blocking`，不阻塞 Tauri 主线程。
//! 命令在 `lib.rs` 的 `generate_handler![...]` 登记 invoke 项。

use super::*;

/// 预览指定来源的可导入供应商；`text` 仅对 `clipboard` / `link` 来源生效（前端粘贴文本注入）。
#[tauri::command(rename_all = "camelCase")]
pub async fn providers_import_preview(
    source: String,
    text: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::providers_import::preview(&source, text.as_deref())
    })
    .await
    .map_err(|error| format!("供应商导入预览任务执行失败：{error}"))?
}

/// 把勾选候选导入既有 Provider 台账；`candidateIds` 为预览候选 id 白名单，`text` 同上。
#[tauri::command(rename_all = "camelCase")]
pub async fn providers_import_apply(
    source: String,
    candidate_ids: Option<Vec<String>>,
    text: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::providers_import::apply(
            &source,
            text.as_deref(),
            candidate_ids.as_deref(),
        )
    })
    .await
    .map_err(|error| format!("供应商导入应用任务执行失败：{error}"))?
}