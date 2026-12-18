//! 外部平台（豆包 / Loomy / 小浣熊）的**应用内登录窗** + Cookie 收割。
//!
//! ## 为什么需要它
//!
//! 三个外部平台的登录都要**用户在一个网页里完成身份验证**：
//!
//! - 豆包：网页版登录 → 拿到 passport cookie（**没有第三方 OAuth**）；
//! - 小浣熊：官方 `/authorize` 页 → 授权码回投本机；
//! - Loomy：短信验证码（凭据不经过浏览器）。
//!
//! 前两者都适合放进**内置浏览器**（本仓已有的 `auth_webview` 思路）：
//! 用户不用跳出应用，登录完窗口自动收割凭据。
//!
//! ## 与 `auth_webview` 的分工（**别合并**）
//!
//! | 模块 | 用途 | 关窗时 | 凭据从哪来 |
//! |:---|:---|:---|:---|
//! | `auth_webview` | 完成 OAuth 授权 | 直接销毁 | 后端轮询取回 |
//! | 本模块（`external_login_webview`） | 采集**网页会话 Cookie** | **必须先收割再销毁** | 窗口的 cookie store |
//!
//! 合并会让「关窗要不要等收割」这个条件渗进授权路径，把简单的事弄成时序问题。
//!
//! ## ★★ 三条硬约束（都踩过坑，别省）
//!
//! 1. ★★ **收割必须是 async command + 独立线程**。`Webview::cookies()` 在 Windows 上
//!    于**同步 command 或事件处理器**里会死锁（Tauri 文档 Known issues / wry#583）。
//!    本模块把 `cookies_for_url()` 放进 `spawn_blocking`，不要「顺手」改成同步调用。
//! 2. ★★ **Cookie 明文不出这个模块**。它等价于完整身份凭据：只拼成 `Cookie:` 头
//!    交给 core 的写库函数，返回值里只有**名称与条数**，不落日志、不进错误消息。
//! 3. ★ **只对桌面宿主成立**。Docker / npm CLI / 裸二进制没有 Tauri、没有 `Webview`
//!    ⇒ 对应命令在 `buddy-switch-server` 侧返回结构化「仅桌面端可用」。
//!
//! ## ★ 为什么按「每次登录一个窗口」而不是「每个平台一个窗口」
//!
//! cookie store 是**进程级共享**的：同一个窗口里登第二个账号，会直接顶掉第一个
//! （用户看到的现象是「我明明登录了 B，进去却是 A」）。
//! 授权窗承载的语义正是「要登哪个账号还没定」，所以它**不能**按平台分家，
//! 只能按「这一次登录」分家：每次开窗新建窗口 + 独立数据目录
//! （Windows `data_directory`；其它平台 `incognito`）。
//!
//! @module

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde_json::{json, Value};
use tauri::{
    AppHandle, Manager, Runtime, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

use buddy_switch_core::modules::external_login::Provider;

/// 登录窗 label 前缀（完整形态 `external-login-{provider}-{序号}`）。
pub const LOGIN_LABEL_PREFIX: &str = "external-login";

/// 窗口序号：保证同一平台连续登录两次拿到两个**不同**的 label。
static SEQ: AtomicU64 = AtomicU64::new(1);

/// 登录窗尺寸：豆包 / 小浣熊的登录页都是桌面版布局，1024×780 不会挤。
const WINDOW_WIDTH: f64 = 1024.0;
const WINDOW_HEIGHT: f64 = 780.0;

/// 收割到的 Cookie（**只在内存里**，不进日志、不进返回值）。
struct Harvested {
    provider: Provider,
    header: String,
    names: Vec<String>,
}

/// 收割暂存槽：按 label 存（窗口关了也要能取到）。
///
/// ★ 为什么要暂存：关窗事件里拿得到窗口句柄，但**收割是异步的**（见硬约束 1）。
/// 收割完成后窗口可能已经被销毁，所以先把结果放这里，等前端的「收割」命令来认领。
static HARVESTED: Mutex<Vec<Harvested>> = Mutex::new(Vec::new());

/// 记下一份收割结果（按 provider 覆盖同名的最新一份）。
fn stage(provider: Provider, header: String, names: Vec<String>) {
    let mut guard = HARVESTED.lock().unwrap_or_else(|error| error.into_inner());
    guard.retain(|item| item.provider != provider);
    guard.push(Harvested {
        provider,
        header,
        names,
    });
}

/// 取走一份收割结果（**取走即清** —— 凭据只被认领一次）。
fn take(provider: Provider) -> Option<(String, Vec<String>)> {
    let mut guard = HARVESTED.lock().unwrap_or_else(|error| error.into_inner());
    let index = guard.iter().position(|item| item.provider == provider)?;
    let item = guard.remove(index);
    Some((item.header, item.names))
}

/// 某账号登录窗的 label（每次登录一个新窗口）。
fn login_label(provider: Provider) -> String {
    format!(
        "{LOGIN_LABEL_PREFIX}-{}-{}",
        provider.as_str(),
        SEQ.fetch_add(1, Ordering::SeqCst)
    )
}

/// 登录窗数据目录的保留期：超过即清（与 `auth_webview` 同口径）。
///
/// 每次登录都是一个独立 WebView2 环境（≈10MB/次），不清会无限膨胀；而
/// 「关窗即删」在 Windows 上大概率失败（子进程还持有句柄），按时间清理更可靠。
#[cfg(target_os = "windows")]
const PROFILE_TTL: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 60 * 60);

/// 清理过期的登录窗数据目录（每次开窗顺手跑一次，IO 很轻）。
#[cfg(target_os = "windows")]
fn prune_profiles(root: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let stale = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .map(|modified| {
                modified
                    .elapsed()
                    .map(|age| age > PROFILE_TTL)
                    .unwrap_or(false)
            })
            .unwrap_or(false);
        if stale {
            // 失败无所谓：下一次开窗还会来清。
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

/// 打开某个平台的**应用内登录窗**。
///
/// 返回 `{ opened, url, label }` —— 调用方必须保存 `label`，
/// 并在登录出结果（或用户取消）时用它调 [`close`]。
///
/// ⚠️ 本模块只提供实现；`#[tauri::command]` 的薄包装在 `commands.rs`
/// （`scripts/check-api-contract.cjs` 只认 `commands::<name>` 形态的登记）。
pub fn open<R: Runtime>(app: &AppHandle<R>, provider_raw: &str) -> Result<Value, String> {
    let provider = Provider::parse(provider_raw).ok_or("暂不支持该积分来源")?;
    let url = provider
        .login_url()
        .ok_or_else(|| format!("{} 的登录流程不需要打开网页", provider.label()))?;
    let parsed: Url = url
        .parse()
        .map_err(|error| format!("登录页地址非法: {error}"))?;
    let label = login_label(provider);

    let mut builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(parsed.clone()))
        .title(format!("登录{}（应用内浏览器）", provider.label()))
        .inner_size(WINDOW_WIDTH, WINDOW_HEIGHT)
        .min_inner_size(720.0, 560.0)
        .center();

    #[cfg(target_os = "windows")]
    {
        // 每个窗口一份 WebView2 user data folder（cookie store 完全分家）。
        // 拿不到目录就只能退回共享 profile —— 那正是「多账号互相覆盖」的旧症状。
        match app.path().app_data_dir() {
            Ok(dir) => {
                let profiles = dir.join("external-login-profiles");
                prune_profiles(&profiles);
                let profile = profiles.join(&label);
                if let Err(error) = std::fs::create_dir_all(&profile) {
                    buddy_switch_core::modules::runtime_log::warn(
                        "external-login",
                        format!("建 profile 目录失败，多账号隔离将失效: {error}"),
                    );
                } else {
                    builder = builder.data_directory(profile);
                }
            }
            Err(error) => buddy_switch_core::modules::runtime_log::warn(
                "external-login",
                format!("取 appDataDir 失败，多账号隔离将失效: {error}"),
            ),
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        // `data_directory` 只在 Windows 生效；其它平台用 incognito 拿每窗口一份的
        // nonPersistent / ephemeral 数据存储（wry 语义）。
        builder = builder.incognito(true);
    }

    let window = builder
        .build()
        .map_err(|error| format!("打开{}登录窗失败: {error}", provider.label()))?;
    // ★ 关窗前兜底收割：用户登录完**直接关窗**是最自然的操作，
    //   窗口一销毁就再没有能调用 `cookies_for_url` 的句柄，那份会话就白登录了。
    install_close_harvest(&window, provider);
    let _ = window.show();
    let _ = window.set_focus();
    Ok(json!({
        "opened": true,
        "url": parsed.to_string(),
        "label": label,
        "provider": provider.as_str(),
    }))
}

/// 关闭某个登录窗（按 [`open`] 返回的 `label`；幂等）。
///
/// 只接受本模块建的 label（`external-login-{provider}-{序号}`）。
pub fn close<R: Runtime>(app: &AppHandle<R>, label: &str) -> Result<Value, String> {
    if !is_own_label(label) {
        return Err("拒绝关闭非登录窗".to_string());
    }
    let closed = match app.get_webview_window(label) {
        Some(window) => {
            let _ = window.destroy();
            true
        }
        None => false,
    };
    Ok(json!({ "closed": closed, "label": label }))
}

/// `close` 的安全边界：只接受本模块生成的 label。
fn is_own_label(label: &str) -> bool {
    let Some(rest) = label.strip_prefix(&format!("{LOGIN_LABEL_PREFIX}-")) else {
        return false;
    };
    if rest.is_empty() || label.len() > 96 {
        return false;
    }
    if !label
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return false;
    }
    match rest.rsplit_once('-') {
        Some((slug, seq)) => {
            !slug.is_empty() && !seq.is_empty() && seq.chars().all(|ch| ch.is_ascii_digit())
        }
        None => false,
    }
}

/// 收割某个平台当前登录窗里的 Cookie（并落进账号库）。
///
/// 前端在「用户说登录完了」时调它：收割 → 写库 → 返回账号 id。
///
/// ★ 只对**桌面宿主**成立（没有 `Webview` 就没法收割）。
pub async fn harvest_and_store<R: Runtime>(
    app: &AppHandle<R>,
    provider_raw: &str,
) -> Result<Value, String> {
    let provider = Provider::parse(provider_raw).ok_or("暂不支持该积分来源")?;
    // MiniMax：凭据在 localStorage（cookie 收割拿不到），走 **eval 注入 → title 桥接**
    // 的专用路径（见 [`harvest_minimax`]）。
    if provider == Provider::Minimax {
        return harvest_minimax(app).await;
    }
    let label = current_window_label(app, provider);
    let header = match label {
        Some(label) => match harvest_window(app, &label, provider).await {
            Some((header, names)) => {
                stage(provider, header.clone(), names);
                header
            }
            None => match take(provider) {
                Some((header, _)) => header,
                None => {
                    return Err(format!(
                        "{}：没有读到登录态。请在刚打开的登录窗口里完成登录后再点一次。",
                        provider.label()
                    ))
                }
            },
        },
        None => match take(provider) {
            Some((header, _)) => header,
            None => {
                return Err(format!(
                    "{}：登录窗已关闭且没有收割到登录态。请重新发起一次登录。",
                    provider.label()
                ))
            }
        },
    };
    if header.trim().is_empty() {
        return Err(format!("{}：没有读到登录态。", provider.label()));
    }
    /* ★ issue #273：落库前先验一次余额。
    豆包登录页在「还没真正登录完」时也会下发匿名 cookie；不验证就入库，
    用户会得到一条永远读不出余额的账号。只在**凭据被拒**时拦截；
    网络故障仍然入库（不能因为断网把用户挡在门外）。 */
    if provider == Provider::Doubao {
        match buddy_switch_core::modules::external_credits::probe_doubao_credential(&header).await {
            Ok(_) => {}
            Err(error)
                if buddy_switch_core::modules::external_credits::is_credential_rejected(&error) =>
            {
                return Err(format!(
                    "{}：读到了登录态，但它读不出余额（可能还没真正登录完成）。请确认页面已进入登录状态后再点「我已登录」。",
                    provider.label()
                ))
            }
            Err(_) => {}
        }
    }
    // 凭据只在这一刻进入 core 的写库路径；返回值里只有账号 id。
    // ★ 同名凭据走 upsert：同一账号重复登录不会在列表里堆出多条「（网页登录）」。
    // 显示名：豆包优先用上游用户名（读不到回落旧占位名），其它平台沿用「（网页登录）」。
    let display_name = if provider == Provider::Doubao {
        buddy_switch_core::modules::external_credits::fetch_doubao_username(&header)
            .await
            .unwrap_or_else(|| {
                buddy_switch_core::modules::external_credits::DOUBAO_WEB_PLACEHOLDER.to_string()
            })
    } else {
        format!("{}（网页登录）", provider.label())
    };
    let (account_id, created) = buddy_switch_core::modules::external_credits::upsert_account_entry(
        provider.as_str(),
        &display_name,
        &header,
        "",
    )?;
    Ok(json!({
        "accountId": account_id,
        "created": created,
        "provider": provider.as_str(),
        "name": display_name,
    }))
}

/// MiniMax 收割：向登录窗注入 JS 读 localStorage + `_token` cookie。
/// ## 为什么是 eval + hash 桥
///
/// 凭据四件套里三件在 localStorage（`UNIQUE_USER_ID` / `user_detail_agent`），
/// 一件在 cookie（`_token`）。cookie 那件 Rust 侧就能读，但 localStorage
/// **只有页面 JS 能读**。Tauri v2 的 `eval` 是 fire-and-forget，拿不到返回值，
/// 远程域又要开 dangerous IPC 才能回传 —— 都不为这一个场景值当。
/// 回传通道用 **hash 桥**：注入的 JS 把结果写进 `location.hash`
/// （带 `mmcreds=` 前缀），Rust 侧轮询 `webview.url()` 读 fragment。
/// ~~`document.title`~~ 在 GTK 上走不通：tao 自管窗口标题，
/// WebKit 的 document-title 变更信号没人接，`title()` 永远是旧值（v1 踩坑）。
/// ## 交互形态（与豆包一致）
///
/// 「用户说登录完了」⇒ 前端点「我已登录」⇒ 这里注入 + 轮询。
/// 页面还没登录完时 localStorage 缺字段 ⇒ 返回明确错误让用户稍后再点。
async fn harvest_minimax<R: Runtime>(app: &AppHandle<R>) -> Result<Value, String> {
    let label = current_window_label(app, Provider::Minimax)
        .ok_or("MiniMax 登录窗已关闭。请重新发起一次登录。")?;
    let window = app
        .get_webview_window(&label)
        .ok_or("MiniMax 登录窗已关闭。请重新发起一次登录。")?;

    const MARK: &str = "mmcreds=";
    let js = format!(
        r#"(() => {{ try {{
        const token = (document.cookie.match(/(?:^|;\s*)_token=([^;]+)/) || [])[1] || '';
        // 2026-12-17 真机校准：数字 user_id 在 realuserID 之外的字段名里不住 ——
        // 实际是 user_detail_agent.realUserID（长数字）；userID 反而是别的 id。
        // device_id 每浏览器实例一个，活源是 sessionStorage.tab_device_id（缺失就现造一个
        // 8 位数字 —— 上游不严格绑定 token↔device_id，checkin-all 的旧值也能用）。
        let deviceId = '';
        try {{ deviceId = sessionStorage.getItem('tab_device_id') || ''; }} catch (_) {{}}
        if (!/^\d{{6,}}$/.test(deviceId)) deviceId = String(10000000 + Math.floor(Math.random() * 89999999));
        const detail = JSON.parse(localStorage.getItem('user_detail_agent') || '{{}}');
        location.hash = '{MARK}' + encodeURIComponent(JSON.stringify({{
          token,
          uuid: localStorage.getItem('UNIQUE_USER_ID') || '',
          userId: String(detail.realUserID || ''),
          deviceId,
        }}));
      }} catch (e) {{ location.hash = '{MARK}' + encodeURIComponent(JSON.stringify({{error: String(e)}})); }} }})()"#,
        MARK = MARK,
    );
    window
        .eval(&js)
        .map_err(|error| format!("注入收割脚本失败: {error}"))?;

    // 轮询 url()：hash 改写不触发导航/重载（SPA 路由走 path，不消费 hash），
    // 而 `webview.url()` 在 Linux 上必然反映当前 URL —— title 则不会
    // （GTK 侧 tao 自管窗口标题，document.title 信号没人接，轮询它只会超时）。
    let mut payload: Option<String> = None;
    for _ in 0..100 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        if let Ok(url) = window.url() {
            if let Some(fragment) = url.fragment() {
                if let Some(rest) = fragment.strip_prefix(MARK) {
                    payload = Some(rest.to_string());
                    break;
                }
            }
        }
    }
    // 无论成败都清掉 hash（别把收割数据留在地址里）。
    let _ = window.eval("history.replaceState(null, '', location.pathname + location.search);");
    let payload =
        payload.ok_or("读取收割结果超时。请确认登录窗口还开着，再点一次「我已登录」。")?;
    // `url::Url::fragment()` 返回的是**百分号编码**串（JS 侧用 encodeURIComponent），
    // 先解码再交给 serde_json（否则死在 column 1 的 `%7B` 上）。
    let payload = urlencoding::decode(&payload)
        .map_err(|error| format!("收割结果解码失败: {error}"))?
        .into_owned();
    let value: Value =
        serde_json::from_str(&payload).map_err(|error| format!("收割结果解析失败: {error}"))?;
    if let Some(error) = value["error"].as_str() {
        return Err(format!("收割脚本执行失败: {error}"));
    }
    // 2026-12-17 真机校准后的字段：JS 侧已取对（realUserID → userId，tab_device_id → deviceId）。
    let get = |key: &str| value[key].as_str().unwrap_or_default().trim().to_string();
    let fields = [
        ("token", get("token")),
        ("uuid", get("uuid")),
        ("deviceId", get("deviceId")),
        ("userId", get("userId")),
    ];
    let missing: Vec<&str> = fields
        .iter()
        .filter(|(_, v)| v.is_empty())
        .map(|(k, _)| *k)
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "页面登录态还不完整（缺 {}）。请确认已在登录窗里完成登录后再点「我已登录」。",
            missing.join(" / ")
        ));
    }
    // userId 必须是纯数字（`user_detail_agent.realUserID`）；别名 id 入不了上游。
    if !fields[3].1.chars().all(|ch| ch.is_ascii_digit()) {
        return Err(
            "页面登录态里的 userId 不是纯数字（可能还没登录完成），请确认后再点「我已登录」。"
                .to_string(),
        );
    }
    let blob = json!({
        "token": fields[0].1,
        "uuid": fields[1].1,
        "deviceId": fields[2].1,
        "userId": fields[3].1,
    })
    .to_string();

    // 与豆包同语义：upsert 入账库；返回值只有账号 id 与名称，凭据不出模块。
    let (account_id, created) = buddy_switch_core::modules::external_credits::upsert_account_entry(
        "minimax",
        "MiniMax Code（网页登录）",
        &blob,
        "",
    )?;
    Ok(json!({
        "accountId": account_id,
        "created": created,
        "provider": "minimax",
        "name": "MiniMax Code（网页登录）",
    }))
}

/// 找当前该平台的登录窗 label（**最新**的那一个）。
fn current_window_label<R: Runtime>(app: &AppHandle<R>, provider: Provider) -> Option<String> {
    let prefix = format!("{LOGIN_LABEL_PREFIX}-{}-", provider.as_str());
    app.webview_windows()
        .keys()
        .filter_map(|label| {
            label
                .strip_prefix(&prefix)
                .filter(|seq| !seq.is_empty() && seq.chars().all(|ch| ch.is_ascii_digit()))
                .map(|_| label.clone())
        })
        .max_by_key(|label| {
            label
                .rsplit_once('-')
                .and_then(|(_, seq)| seq.parse::<u64>().ok())
                .unwrap_or(0)
        })
}

/// 从窗口收割 Cookie（**异步 + 独立线程**；见文件头第 1 条硬约束）。
async fn harvest_window<R: Runtime>(
    app: &AppHandle<R>,
    label: &str,
    provider: Provider,
) -> Option<(String, Vec<String>)> {
    let window = app.get_webview_window(label)?;
    harvest_window_handle(&window, provider).await
}

/// 从**窗口句柄**收割 Cookie。
///
/// 关窗钩子拿得到的是窗口句柄（不是 `AppHandle`），所以底层实现按句柄走，
/// 两条路径共用它 —— 免得「关窗那条路少收了一个 cookie」这种漂移。
async fn harvest_window_handle<R: Runtime>(
    window: &WebviewWindow<R>,
    provider: Provider,
) -> Option<(String, Vec<String>)> {
    let window = window.clone();
    let pair = tauri::async_runtime::spawn_blocking(move || cookie_header_for(&window, provider))
        .await
        .ok()?
        .ok()?;
    if pair.0.trim().is_empty() {
        return None;
    }
    Some(pair)
}

/// 把该平台的会话 Cookie 拼成 `Cookie:` 头。
///
/// 只保留域名属于该平台的条目：cookie store 是**进程级共享**的，
/// 若不筛，会把别的站点的 cookie 一起发出去（既无意义，也是不必要的凭据外泄面）。
fn cookie_header_for<R: Runtime>(
    window: &WebviewWindow<R>,
    provider: Provider,
) -> Result<(String, Vec<String>), String> {
    let target: Url = provider
        .login_url()
        .ok_or("该平台的登录流程不需要采集 Cookie")?
        .parse()
        .map_err(|error| format!("登录页地址非法: {error}"))?;
    let cookies = window
        .cookies_for_url(target)
        .map_err(|error| format!("读取网页会话 Cookie 失败: {error}"))?;

    let domain = provider.cookie_domain();
    let keep = provider.cookie_keep();
    let mut pairs: Vec<String> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for cookie in cookies {
        let cookie_domain = cookie.domain().unwrap_or_default();
        // `domain` 可能带前导点（`.doubao.com`）；用后缀匹配覆盖两种形态。
        if cookie_domain.is_empty() || !cookie_domain.trim_start_matches('.').ends_with(domain) {
            continue;
        }
        let name = cookie.name().to_string();
        // 平台专属的必需 cookie 是**白名单**；白名单之外的**不收**
        // （cookie store 里可能有大量无关 cookie，全收等于扩大凭据面）。
        if !keep.contains(&name.as_str()) {
            continue;
        }
        if names.contains(&name) {
            continue; // 同名多 path 只取第一条，避免头部重复
        }
        names.push(name.clone());
        pairs.push(format!("{name}={}", cookie.value()));
    }
    Ok((pairs.join("; "), names))
}

/// 给登录窗装「关窗前先收割」的钩子。
///
/// ★ 为什么必须拦：用户登录完**直接关窗**是最自然的操作。窗口一销毁，
/// 本进程就再没有任何能调用 `cookies_for_url` 的句柄，那份会话就白登录了。
///
/// ★ 为什么是 `prevent_close` + 异步再关：`cookies()` 在**事件处理器里同步调用会在
/// Windows 上死锁**（wry#583）。所以先拦住，起任务收割，再用 `destroy()` 关 ——
/// `destroy()` 不触发 `CloseRequested`，不会自己把自己拦住。
fn install_close_harvest<R: Runtime>(window: &WebviewWindow<R>, provider: Provider) {
    let handle = window.clone();
    window.on_window_event(move |event| {
        let WindowEvent::CloseRequested { api, .. } = event else {
            return;
        };
        api.prevent_close();
        let handle = handle.clone();
        tauri::async_runtime::spawn(async move {
            if let Some((header, names)) = harvest_window_handle(&handle, provider).await {
                stage(provider, header, names);
            }
            let _ = handle.destroy();
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_unique_per_open_and_keyed_to_the_provider() {
        let a = login_label(Provider::Doubao);
        let b = login_label(Provider::Doubao);
        assert_ne!(a, b, "同一平台连续登录两次必须拿到两个窗口");
        assert!(a.starts_with("external-login-doubao-"), "label 形状: {a}");
        assert_ne!(
            login_label(Provider::Doubao),
            login_label(Provider::Loomy),
            "不同平台不得共用窗口"
        );
    }

    /// `close` 的安全边界：不能让渲染层用一个任意 label 销毁主窗口。
    #[test]
    fn close_guard_rejects_foreign_labels() {
        assert!(is_own_label("external-login-doubao-3"));
        assert!(!is_own_label("main"));
        assert!(!is_own_label("external-login-../evil"));
        assert!(!is_own_label("external-login-a/b"));
        assert!(!is_own_label("external-login-"));
        assert!(!is_own_label(&format!(
            "external-login-{}",
            "x".repeat(200)
        )));
    }
}
