//! COMP-04 导入链接通道 Added 三态只读预览 Tauri 命令包装（参数 camelCase，spawn_blocking 执行）。

use serde_json::Value;

#[tauri::command]
pub async fn fusion_nonfile_link_verify_preview(
    probe_mode: Option<String>,
    gateway_base_url: Option<String>,
    api_key: Option<String>,
    probe_db_path: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        super::fusion_nonfile_link_logic::run_fusion_nonfile_link_verify_preview(
            probe_mode,
            gateway_base_url,
            api_key,
            probe_db_path,
        )
    })
    .await
    .map_err(|e| format!("fusion_nonfile_link_verify_preview join failed: {e}"))?
}
