//! codebuddy 域命令（A4-07a 从 src-tauri/src/commands.rs 机械拆出；函数体逻辑未改）。
//! 对外仍通过 `commands::<fn>` 访问：由 `commands/mod.rs` 的 `pub use codebuddy::*;` 重导出。

use super::*;

/// GET /api/codebuddy-cli/status —— CodeBuddy CLI helper 轮换状态（不含 token）。
///
/// **表驱动**：本体是 `programs::status("codebuddy_cli")`（见 core `modules/programs.rs`）。
/// 命令只负责「宿主异步 + 错误包装」，不再硬编码具体模块函数 —— 新增程序位无需改本文件。
///
/// async + spawn_blocking：状态检测可能执行 ps / helper 定位等子进程，
/// 避免在账号页挂载刷新时阻塞主线程造成页面卡顿。
#[tauri::command]
pub async fn get_codebuddy_cli_status() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| programs::status("codebuddy_cli"))
        .await
        .map_err(|error| format!("查询 CodeBuddy CLI 状态失败: {error}"))?
}

/// POST /api/codebuddy-cli/install-helper —— 显式安装/升级 CLI helper。
///
/// **表驱动**：`programs::install_helper("codebuddy_cli")`。
#[tauri::command]
pub async fn install_codebuddy_cli_helper() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| programs::install_helper("codebuddy_cli"))
        .await
        .map_err(|e| e.to_string())?
}

/// POST /api/codebuddy-cli/enable-gateway —— 把 CLI 切到**本机网关**模式（issue #109 §PR-2）。
///
/// 三件事必须**一起**做，缺一件都会留下「两条通道混用」：
/// ① 建一把 CLI 专用网关 Key；
/// ② 写 settings（并**清掉**上游 token 与 `apiKeyHelper`）；
/// ③ 关掉自动轮换 —— 否则每轮都会把网关 Key 覆盖成上游 token。
///
/// 写失败时把刚建的 Key **吊销**，不留一把没人用的凭据。
#[tauri::command(rename_all = "camelCase")]
pub async fn codebuddy_cli_enable_gateway(region: Option<String>, model: Option<String>) -> Value {
    let region = parse_region(region.as_deref());
    let state = gateway::shared_state();
    // 端口取**当前生效**的配置，不写死 57891（用户可改端口）。
    let port = state.config_snapshot().await.port;
    let base_url = format!("http://127.0.0.1:{port}");
    let (record, plaintext) = state
        .keys
        .create("CodeBuddy CLI（网关）".to_string(), region);
    match codebuddy_cli::enable_gateway_mode(&base_url, &plaintext, model.as_deref()) {
        Ok(detail) => {
            let rotate_disabled = rotate::disable_auto_rotate().is_ok();
            json!({
                "ok": true,
                "baseUrl": base_url,
                "keyPrefix": record.prefix,
                "key": record.masked(),
                "rotateDisabled": rotate_disabled,
                "detail": detail,
                "message": "已切到本机网关模式：重启终端与 CodeBuddy CLI 后生效（env 不支持热重载）",
            })
        }
        Err(error) => {
            let _ = state.keys.revoke(&record.id);
            json!({ "ok": false, "error": crate::error_envelope::ensure_coded("codebuddy", error) })
        }
    }
}

/// POST /api/codebuddy-cli/disable-gateway —— 从「走本机网关」切回**直连上游**（issue #109）。
///
/// 两步，顺序不可颠倒：
/// ① 先清掉 settings 里的三个网关键（`BASE_URL` / `API_KEY` / `MODEL`）——
///    不清的话第 ② 步会被 PR #114 的护栏拦住（那正是它的职责）；
/// ② 再按当前账号重建直连凭据（`install_helper`）。
///
/// **不自动重开自动轮换**：切到网关时是**强制**关掉它的（轮换每轮会覆盖网关 Key），
/// 但自动开启一个后台任务比自动关闭更危险 —— 用户可能本来就因为别的原因关着。
/// 返回 `rotateDisabled` 让界面提示一句，由用户决定。
#[tauri::command]
pub async fn codebuddy_cli_disable_gateway() -> Value {
    let cleared = match codebuddy_cli::disable_gateway_mode() {
        Ok(value) => value,
        Err(error) => return json!({ "ok": false, "error": crate::error_envelope::ensure_coded("codebuddy", error) }),
    };
    /* `models.json` 里仍有网关地址 ⇒ 本工具没写过那个文件，**停下并让用户处理**，
    否则下一步 install_helper 又会被护栏拦住，报错更难懂。 */
    if let Some(warning) = cleared.get("warning").and_then(Value::as_str) {
        return json!({ "ok": false, "error": warning, "detail": cleared });
    }

    let restored =
        tauri::async_runtime::spawn_blocking(|| programs::install_helper("codebuddy_cli"))
            .await
            .map_err(|error| error.to_string())
            .and_then(|result| result);

    let rotate_enabled = config::load_auto_rotate_config()
        .get("enabled")
        .and_then(Value::as_bool)
        == Some(true);
    match restored {
        Ok(_) => json!({
            "ok": true,
            "changed": cleared.get("changed").cloned().unwrap_or(json!(false)),
            "restored": true,
            "rotateDisabled": !rotate_enabled,
            "message": if rotate_enabled {
                "已切回直连上游：网关配置已清理，直连凭据已重建；重启终端与 CLI 后生效"
            } else {
                "已切回直连上游：网关配置已清理，直连凭据已重建。\u{26a0} 自动轮换仍是关闭的 —— 需要的话在「签到与积分」里开启"
            },
        }),
        Err(error) => json!({
            "ok": false,
            /* 网关配置**已经清掉了**，但凭据没重建 —— 必须说清，否则用户看到「失败」会以为一切没变。 */
            "error": crate::error_envelope::ensure_coded("codebuddy", format!("网关配置已清理，但重建直连凭据失败：{error}")),
            "changed": true,
            "restored": false,
            "detail": cleared,
        }),
    }
}

/// POST /api/codebuddy-cli/switch —— 只切换 CodeBuddy CLI，不重启 WorkBuddy。
///
/// **表驱动**：`programs::switch("codebuddy_cli", …)`（CLI 不重启客户端 ⇒ `restart` 传 `None`）。
///
/// async + spawn_blocking：切换会用登录 shell 定位 node 并执行 apiKeyHelper
/// 校验账号（子进程无超时），同步 command 会阻塞主线程造成 UI 卡顿。
#[tauri::command(rename_all = "camelCase")]
pub async fn switch_codebuddy_cli_account(account_id: String) -> Result<Value, String> {
    if account_id.trim().is_empty() {
        return Err(crate::error_envelope::legacy_err("codebuddy.command_error", "缺少 accountId".to_string()));
    }
    tauri::async_runtime::spawn_blocking(move || {
        programs::switch("codebuddy_cli", &account_id, None)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// GET /api/codebuddy-cn-ide/status —— CodeBuddy IDE 安装/运行/当前账号。
///
/// **表驱动**：`programs::status("codebuddy_cn_ide")`。
///
/// async + spawn_blocking：状态检测会跑 ps / mdfind 等子进程（mdfind 可能
/// 耗时数秒），账号页每次挂载都会刷新，若在主线程执行会造成页面卡顿。
#[tauri::command]
pub async fn get_codebuddy_cn_ide_status() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| programs::status("codebuddy_cn_ide"))
        .await
        .map_err(|error| format!("查询 CodeBuddy IDE 状态失败: {error}"))?
}

/// POST /api/codebuddy-cn-ide/switch —— 注入凭证并可选重启 CodeBuddy CN IDE。
///
/// **表驱动**：`programs::switch("codebuddy_cn_ide", …)`（IDE 切换默认重启 ⇒ `restart` 缺省即 `true`，
/// 由 adapter 归一，见 core `programs.rs`）。
///
/// async + spawn_blocking：切换会关闭并重启 CodeBuddy CN，可能阻塞数十秒，
/// 与 WorkBuddy 切换同理，若在同步 command（主线程）执行会卡死整个 UI。
#[tauri::command(rename_all = "camelCase")]
pub async fn switch_codebuddy_cn_ide_account(
    account_id: String,
    restart: Option<bool>,
    copy_sessions: Option<Value>,
    sync_selections: Option<Value>,
    region: Option<String>,
) -> Result<Value, String> {
    if account_id.trim().is_empty() {
        return Err(crate::error_envelope::legacy_err("codebuddy.command_error", "缺少 accountId".to_string()));
    }
    tauri::async_runtime::spawn_blocking(move || {
        switch::switch_linked_extension(
            "codebuddyIde",
            parse_region(region.as_deref()),
            &account_id,
            restart,
            copy_sessions,
            sync_selections.as_ref(),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

/// POST /api/codebuddy-cn-ide/detect —— 读取本机 CN IDE 当前登录并尝试匹配账号库。
///
/// **表驱动**：`programs::detect("codebuddy_cn_ide")`。
///
/// async + spawn_blocking：会通过 Keychain/secret 读取子进程，避免阻塞主线程。
#[tauri::command]
pub async fn detect_codebuddy_cn_ide_account() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| programs::detect("codebuddy_cn_ide"))
        .await
        .map_err(|e| e.to_string())?
}

/// GET /api/jetbrains-codebuddy-plugin/status —— JetBrains IDE 内 CodeBuddy 插件状态。
///
/// **表驱动**：`programs::status("jetbrains_codebuddy_plugin")`。
#[tauri::command]
pub async fn get_jetbrains_codebuddy_plugin_status() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| programs::status("jetbrains_codebuddy_plugin"))
        .await
        .map_err(|error| format!("查询 JetBrains CodeBuddy 插件状态失败: {error}"))?
}

/// POST /api/jetbrains-codebuddy-plugin/switch —— 写入 secret-storage.xml 并可选重启 IDE。
///
/// **表驱动**：`programs::switch("jetbrains_codebuddy_plugin", …)`（默认重启，由 adapter 归一）。
#[tauri::command(rename_all = "camelCase")]
pub async fn switch_jetbrains_codebuddy_plugin_account(
    account_id: String,
    restart: Option<bool>,
) -> Result<Value, String> {
    if account_id.trim().is_empty() {
        return Err(crate::error_envelope::legacy_err("codebuddy.command_error", "缺少 accountId".to_string()));
    }
    tauri::async_runtime::spawn_blocking(move || {
        programs::switch("jetbrains_codebuddy_plugin", &account_id, restart)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// POST /api/jetbrains-codebuddy-plugin/detect —— 读取本机 JetBrains 插件当前登录并尝试匹配账号库。
///
/// **表驱动**：`programs::detect("jetbrains_codebuddy_plugin")`。
#[tauri::command]
pub async fn detect_jetbrains_codebuddy_plugin_account() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| programs::detect("jetbrains_codebuddy_plugin"))
        .await
        .map_err(|e| e.to_string())?
}

/// POST /api/codebuddy-ide/memory/merge —— 把源账号的 CodeBuddy IDE 长期记忆合并给目标账号
/// （issue #86，**加法**：逐行去重，不覆盖目标已有内容）。
///
/// ## 为什么可能返回「拒绝合并」
///
/// IDE 的记忆文件结构**未取证**（本机没有样本）。模块按「认清形态才写」处理：
/// 纯 markdown 走逐行合并；JSON 信封只替换识别到的正文键；**认不出就拒绝**，
/// 并在报错里列出实际键名。拒绝比写坏安全 —— 那份文件是用户的长期记忆。
///
/// `async` + `spawn_blocking`：要读写用户主目录里的文件，不能跑在 IPC 线程上。
#[tauri::command(rename_all = "camelCase")]
pub async fn migrate_codebuddy_ide_memory(
    source_uid: String,
    target_uid: String,
) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    tauri::async_runtime::spawn_blocking(move || {
        codebuddy_memory::merge_memery(&source_uid, &target_uid)
            .and_then(|report| serde_json::to_value(report).map_err(|e| e.to_string()))
    })
    .await
    .map_err(|error| format!("合并 CodeBuddy IDE 记忆失败: {error}"))?
}

/// GET 等价：插件目录（内置 + 外部扫描），逐条带运行期裁决与启停 / 排序状态。
#[tauri::command(rename_all = "camelCase")]
pub fn list_plugins() -> Result<Value, String> {
    let catalog = plugins::build_catalog(&config::store_dir());
    serde_json::to_value(&catalog).map_err(|error| format!("序列化插件目录失败：{error}"))
}

/// POST 等价：受控写 —— 显式启用 / 停用某个插件。
///
/// 外部插件必须在此显式启用才进入加载裁决；停用覆写优先于清单出厂 `enabled`。
#[tauri::command(rename_all = "camelCase")]
pub fn set_plugin_enabled(id: String, enabled: bool) -> Result<Value, String> {
    let mut runtime = plugins::PluginRuntime::open(&config::store_dir());
    runtime.set_enabled(&id, enabled)?;
    serde_json::to_value(runtime.state()).map_err(|error| format!("序列化插件状态失败：{error}"))
}

/// POST 等价：受控写 —— 设置插件排序；未知 id 由 core 归一化丢弃。
#[tauri::command(rename_all = "camelCase")]
pub fn set_plugin_order(ids: Vec<String>) -> Result<Value, String> {
    let manifests = plugins::bundled_plugin_manifests();
    let (external, _) = plugins::scan_external_manifests(&config::store_dir());
    let known: Vec<&str> = manifests
        .iter()
        .map(|m| m.id.as_str())
        .chain(external.iter().map(|m| m.id.as_str()))
        .collect();
    let mut runtime = plugins::PluginRuntime::open(&config::store_dir());
    runtime.set_order(ids, &known)?;
    serde_json::to_value(runtime.state()).map_err(|error| format!("序列化插件状态失败：{error}"))
}
