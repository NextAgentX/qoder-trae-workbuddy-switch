//! 从本机**豆包桌面客户端**只读导入登录态（Cookie）。
//!
//! ## 为什么需要它
//!
//! 豆包的登录态是 **passport cookie jar**（`sessionid` / `sid_guard` / `ttwid` …），
//! 存在客户端的 Chromium profile 里。此前用户只能打开开发者工具、找到请求、
//! 复制整段 `Cookie` 头、再粘回来 —— 一条完全没必要的手工链路。
//!
//! ## ★ 客户端运行时 cookie 库会被**独占锁定**
//!
//! 豆包客户端跑着的时候，cookie 库（SQLite）被它独占。直接打开会拿到
//! `SQLITE_BUSY` / `database is locked`。所以本模块**先复制到临时文件再读**
//! （只读复制，不碰原库）—— 这也是浏览器工具读 cookie 的标准做法。
//!
//! ## ★ 解密：Chromium `v10` + DPAPI
//!
//! 实测豆包客户端的 cookie 值是标准 Chromium 布局：
//!
//! ```text
//! [前缀 3B "v10"][nonce 12B][AES-256-GCM 密文+tag]
//! ```
//!
//! 密钥来自同一 profile 根目录的 `Local State` → `os_crypt.encrypted_key`
//! （`DPAPI` 前缀 + DPAPI 密文）⇒ 解出 32B 密钥。
//!
//! ⇒ 本仓 `vscode_cn_inject::decrypt_electron_safe_storage` **已经**把
//! DPAPI / Keychain / secret-tool 三条平台分支与 `v10` 布局收敛成一份实现，
//! 这里**直接复用**，不写第二份（写了必然漂移）。
//!
//! ## 三条验收条件（照本仓既有纪律，缺一条都不做）
//!
//! 1. **永不写入**：cookie 库属于客户端。本模块只读、不刷新、不回写、不删除。
//! 2. **永不打印 cookie 值**：错误信息与返回值里只出现**路径**与**原因**；
//!    cookie 值只在「写进本仓账号库」那一刻出现。
//! 3. **缺失/损坏是正常状态**：返回 `imported:false` + 可读原因 + 已探测的路径清单，
//!    而不是报错 —— 用户没装客户端也是一种合法状态。
//!
//! ## 收割哪些 cookie
//!
//! 见 [`super::external_login::Provider::cookie_keep`]：身份 cookie
//! （`sessionid` …）+ 设备指纹 cookie（`ttwid` / `msToken` / `s_v_web_id`）。
//! 设备类 cookie 缺了会被豆包风控拒（社区实测），所以**一起收割**。
//!
//! @module

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::external_credits;
use super::external_login::Provider;
use super::vscode_cn_inject;

/// 豆包客户端的 cookie 库相对 profile 根目录的位置。
///
/// Chromium 113+ 把 cookie 库挪到了 `Default/Network/Cookies`；
/// 更早的版本在 `Default/Cookies`。两个都试。
const COOKIE_DB_RELATIVE: [&str; 2] = ["Default/Network/Cookies", "Default/Cookies"];

/// 本机可能存在的豆包 profile 根目录（按优先级）。
///
/// ⚠️ 只做 `stat` / `read_dir`，不做全盘扫描。
pub fn profile_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let home = dirs::home_dir();
    #[cfg(target_os = "macos")]
    if let Some(home) = &home {
        let app_support = home.join("Library").join("Application Support");
        // 当前 macOS 客户端（实测 2.40.x）直接把 Chromium profile 根目录当作
        // `~/Library/Application Support/Doubao`，cookie 库在 `Default/Cookies`；
        // 不再套一层 `User Data`。两种布局都保留，由 `find_cookie_db` 按 mtime 选。
        roots.push(app_support.join("Doubao"));
        roots.push(app_support.join("Doubao").join("User Data"));
        roots.push(app_support.join("Doubao Desktop"));
        roots.push(app_support.join("Doubao Desktop").join("User Data"));
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            roots.push(local.join("Doubao").join("User Data"));
            roots.push(local.join("Doubao").join("User Data 2"));
        }
        if let Some(roaming) = std::env::var_os("APPDATA").map(PathBuf::from) {
            roots.push(roaming.join("Doubao").join("User Data"));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|home| home.join(".config")));
        if let Some(config) = config {
            roots.push(config.join("Doubao").join("User Data"));
        }
    }
    if let Some(home) = &home {
        roots.push(home.join(".doubao").join("User Data"));
    }
    roots
}

/// 找到**最近写入**的 cookie 库（返回 profile 根目录与库文件路径）。
///
/// ## 为什么要比 mtime，而不是「第一个存在的」
///
/// 豆包客户端可能留下多份 profile（`User Data` / `User Data 2` / Roaming 下的旧目录）。
/// 「第一个存在的」很可能是一份**早已不用的旧库** —— 里面还躺着上一个账号的
/// `sessionid`，导入后表现为「登录的是 A，工具里却是 B」（issue #273）。
/// cookie 库的 mtime 直接反映「最近一次登录/续期写在哪份库」，是这里唯一可靠的判据。
fn find_cookie_db() -> Option<(PathBuf, PathBuf)> {
    let mut best: Option<(std::time::SystemTime, PathBuf, PathBuf)> = None;
    for root in profile_roots() {
        for relative in COOKIE_DB_RELATIVE {
            let db = root.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR));
            if !db.is_file() {
                continue;
            }
            let modified = std::fs::metadata(&db)
                .and_then(|meta| meta.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            if best
                .as_ref()
                .is_none_or(|(current, _, _)| modified > *current)
            {
                best = Some((modified, root.clone(), db));
            }
        }
    }
    best.map(|(_, root, db)| (root, db))
}

/// 从本机豆包客户端导入登录态（**不验证余额**的兼容入口）。
///
/// 生产路径请用 [`import_verified`]：它会在落库前真打一次余额端点，
/// 把「读到旧会话 / 别的账号」挡在库外（issue #273）。
///
/// 返回 `{ imported, accountId?, name?, problem?, candidates }`。
/// 「没装客户端」是 `imported:false`，**不是**错误。
pub fn import() -> Value {
    let candidates = candidates();
    let Some((root, db)) = find_cookie_db() else {
        return missing_install(candidates);
    };
    match read_cookies(&root, &db) {
        // 同步入口不 await 上游：先用占位名入库，之后刷新会回填真实用户名
        // （见 `external_credits::refresh_provider`）。
        Ok(cookie_header) => store_import(
            &db,
            &cookie_header,
            external_credits::DOUBAO_LOCAL_PLACEHOLDER,
            None,
            None,
        ),
        Err(problem) => read_failure(&db, problem, candidates),
    }
}

/// 从本机豆包客户端导入登录态，并**先验证**这枚凭据真能读出余额。
///
/// ## 为什么必须验证（issue #273）
///
/// cookie 库里会同时存在**已过期**、**别的 host/path 下**、**上一个账号**的
/// `sessionid`。仅按「同名的第一条」拼出来的 Cookie 头，可能指向一个已经失效
/// 或根本不是当前登录的会话。落库前打一次余额端点：
///
/// - 读得出 ⇒ 入库（返回 `remaining`，UI 立刻有数）；
/// - 明确被判「登录态失效」⇒ **不入库**，给出可操作的原因；
/// - 网络 / 上游临时故障 ⇒ 仍然入库，但带 `warning` —— 不能因为断网把用户挡在门外。
pub async fn import_verified() -> Value {
    let candidates = candidates();
    let Some((root, db)) = find_cookie_db() else {
        return missing_install(candidates);
    };
    let cookie_header = match read_cookies(&root, &db) {
        Ok(cookie_header) => cookie_header,
        Err(problem) => return read_failure(&db, problem, candidates),
    };
    match external_credits::probe_doubao_credential(&cookie_header).await {
        Ok(remaining) => {
            let name = doubao_display_name(&cookie_header).await;
            store_import(&db, &cookie_header, &name, Some(remaining), None)
        }
        Err(error) if external_credits::is_credential_rejected(&error) => json!({
            "imported": false,
            "problem": "从本机客户端读到的登录态已失效（cookie 库里可能残留着上一个账号或已过期的会话）。\
                        请先在豆包客户端里确认登录的是要用的账号（必要时退出重登），再点一次「从客户端导入」；\
                        也可以改用「网页登录授权」。",
            "path": db.display().to_string(),
            "candidates": candidates,
        }),
        Err(error) => {
            let name = doubao_display_name(&cookie_header).await;
            store_import(
                &db,
                &cookie_header,
                &name,
                None,
                Some(format!("已导入，但暂时无法验证余额：{error}")),
            )
        }
    }
}

/// 落库用的显示名：优先上游用户名，读不到回落旧占位名（导入不能因为取不到名字失败）。
async fn doubao_display_name(cookie_header: &str) -> String {
    external_credits::fetch_doubao_username(cookie_header)
        .await
        .unwrap_or_else(|| external_credits::DOUBAO_LOCAL_PLACEHOLDER.to_string())
}

fn candidates() -> Vec<String> {
    profile_roots()
        .iter()
        .map(|path| path.display().to_string())
        .collect()
}

fn missing_install(candidates: Vec<String>) -> Value {
    json!({
        "imported": false,
        "problem": "没有找到豆包桌面客户端的登录态。请先打开豆包客户端登录一次，或改用「网页登录授权」。",
        "candidates": candidates,
    })
}

fn read_failure(db: &Path, problem: String, candidates: Vec<String>) -> Value {
    json!({
        "imported": false,
        "problem": format!("{}：{problem}", db.display()),
        "path": db.display().to_string(),
        "candidates": candidates,
    })
}

/// 写入账号库并组装返回值。同名凭据走 upsert（重复导入不会多出一条）。
fn store_import(
    db: &Path,
    cookie_header: &str,
    name: &str,
    remaining: Option<f64>,
    warning: Option<String>,
) -> Value {
    match external_credits::upsert_account_entry("doubao", name, cookie_header, "") {
        Ok((id, created)) => json!({
            "imported": true,
            "accountId": id,
            "name": name,
            "created": created,
            "remaining": remaining,
            "warning": warning,
            "path": db.display().to_string(),
        }),
        Err(problem) => json!({
            "imported": false,
            "problem": format!("找到登录态但写入账号库失败：{problem}"),
            "path": db.display().to_string(),
        }),
    }
}

/// 读 cookie 库并拼成 `Cookie` 头。
///
/// ★ 返回的串**只在这里出现一次**，一路直达账号库；不落日志、不进错误文案。
fn read_cookies(root: &Path, db: &Path) -> Result<String, String> {
    // 客户端运行时库被独占锁 ⇒ 先复制到临时文件再读（只读复制，不碰原库）。
    let copy = copy_to_temp(db)?;
    let result = read_cookies_from_copy(root, &copy);
    // 清理临时副本（失败无所谓：它只在本机临时目录里，且内容是加密态 cookie 值）。
    let _ = std::fs::remove_file(&copy);
    result
}

/// 把 cookie 库复制到临时文件。
fn copy_to_temp(db: &Path) -> Result<PathBuf, String> {
    let name = format!(
        "buddy-switch-doubao-cookies-{}.sqlite",
        uuid::Uuid::new_v4().simple()
    );
    let target = std::env::temp_dir().join(name);
    std::fs::copy(db, &target)
        .map_err(|error| format!("复制 cookie 库失败（客户端可能正在运行）：{error}"))?;
    Ok(target)
}

/// 从 cookie 库的**副本**里读出需要的 cookie。
///
/// ## 排序 / 过滤为什么是正确性的一部分（issue #273）
///
/// 同一个 cookie 名会在库里出现**多行**：不同 host（`.doubao.com` 与
/// `www.doubao.com`）、不同 path、上一个账号遗留的行、以及已过期的行。原先的
/// `SELECT … FROM cookies` 没有 `ORDER BY`，`seen` 取到的是**任意一行** ——
/// 很可能正是那条过期/别人的 `sessionid`，导入后表现为「账号不对」。
///
/// 现在按「最近访问时间」降序（浏览器也是把最近用的那份当作当前会话），
/// 并在 SQL 层剔掉已过期的行（`expires_utc` 为 0 表示会话 cookie）。
fn read_cookies_from_copy(root: &Path, copy: &Path) -> Result<String, String> {
    let connection = rusqlite::Connection::open_with_flags(
        copy,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| format!("打开 cookie 库失败：{error}"))?;
    let keep = Provider::Doubao.cookie_keep();
    let domain = Provider::Doubao.cookie_domain();
    // Chromium 的 expires_utc 是「1601-01-01 起的微秒」。0 = 会话 cookie（不过期）。
    let now_micros = (chrono::Utc::now().timestamp_millis() + 11_644_473_600_000) * 1000;
    const ORDERED: &str = "SELECT host_key, name, value, encrypted_value FROM cookies \
                           WHERE expires_utc = 0 OR expires_utc > ?1 \
                           ORDER BY last_access_utc DESC, creation_utc DESC, length(host_key) DESC";
    const PLAIN: &str = "SELECT host_key, name, value, encrypted_value FROM cookies";
    // 老版本 Chromium / 非标准库可能没有这些列：退回无排序查询，至少还能读。
    let (mut statement, ordered) = match connection.prepare(ORDERED) {
        Ok(statement) => (statement, true),
        Err(_) => (
            connection
                .prepare(PLAIN)
                .map_err(|error| format!("读取 cookie 表失败：{error}"))?,
            false,
        ),
    };
    let mut rows = if ordered {
        statement
            .query([now_micros])
            .map_err(|error| format!("查询 cookie 失败：{error}"))?
    } else {
        statement
            .query([])
            .map_err(|error| format!("查询 cookie 失败：{error}"))?
    };
    let mut pairs: Vec<String> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    while let Some(row) = rows
        .next()
        .map_err(|error| format!("遍历 cookie 失败：{error}"))?
    {
        let host: String = row.get(0).unwrap_or_default();
        let name: String = row.get(1).unwrap_or_default();
        // 只收目标域（`.doubao.com` / `www.doubao.com` / `.bytedance.com` 里的
        // `msToken`）。`.bytedance.com` 是**设备指纹域**，不是登录域，但 `msToken`
        // 就住在那里 —— 按「域后缀 = doubao.com 或 bytedance.com」收。
        let host_bare = host.trim_start_matches('.').to_ascii_lowercase();
        let host_ok = host_bare.ends_with(domain) || host_bare.ends_with("bytedance.com");
        if !host_ok || !keep.contains(&name.as_str()) {
            continue;
        }
        if seen.contains(&name) {
            // 同名多 host/path：SQL 已按 last_access_utc 降序 ⇒ 这里保留的是
            // **最近真正用过**的那一条（旧实现取到的是任意一行，可能已过期）。
            continue;
        }
        // 明文值优先（旧版 Chromium 不加密）；否则解密。
        let value: String = row.get(2).unwrap_or_default();
        let value = if !value.is_empty() {
            value
        } else {
            let encrypted: Vec<u8> = row.get(3).unwrap_or_default();
            if encrypted.is_empty() {
                continue;
            }
            decrypt_cookie_value(root, &encrypted, &host)?
        };
        if value.is_empty() {
            continue;
        }
        seen.push(name.clone());
        pairs.push(format!("{name}={value}"));
    }
    if pairs.is_empty() {
        return Err("cookie 库里没有豆包登录态（客户端可能还没登录）".into());
    }
    Ok(pairs.join("; "))
}

/// 解密一条 cookie 值（Chromium `v10` 布局）。
///
/// 复用本仓已有的通用实现（DPAPI / Keychain / secret-tool 三条平台分支
/// 都在那一处收敛，见 `vscode_cn_inject` 的模块头）。
fn decrypt_cookie_value(root: &Path, encrypted: &[u8], host_key: &str) -> Result<String, String> {
    let plaintext = vscode_cn_inject::decrypt_electron_safe_storage(
        encrypted,
        root,
        "豆包桌面客户端",
        "Doubao Safe Storage",
        &["doubao", "Doubao"],
    )
    .map_err(|error| format!("解密 cookie 值失败：{error}"))?;
    strip_domain_prefix(&plaintext, host_key)
}

/// 剥掉 Chromium「域绑定 cookie」的 32 字节前缀。
///
/// ## 为什么需要这一步
///
/// Chrome 130 起，cookie 的明文**不是**原值，而是
///
/// ```text
/// [SHA-256(host_key) 的前 32 字节][真正的 cookie 值]
/// ```
///
/// 不剥掉它，拿到的是一段 32 字节二进制前缀 + 值 —— 发给上游会被判为
/// 无效凭据（表现为「登录态已失效」），而**错误文案完全指不到真��**。
///
/// ## 判据必须**可证伪**
///
/// 前缀是 `sha256(host_key)` 的**前 32 字节**。所以判据是：
/// 前 32 字节**等于** `sha256(host_key)` 的前 32 字节 ⇒ 剥掉；
/// **不等于** ⇒ 说明这不是域绑定布局（更老的 Chromium），**原样返回**。
///
/// ⚠️ 绝不能「无条件剥前 32 字节」—— 那样老布局的 cookie 会被砍掉开头，
/// 变成一个看着像随机串的坏凭据。
fn strip_domain_prefix(plaintext: &[u8], host_key: &str) -> Result<String, String> {
    const PREFIX_LEN: usize = 32;
    if plaintext.len() <= PREFIX_LEN {
        return String::from_utf8(plaintext.to_vec()).map_err(|_| "解密结果不是合法 UTF-8".into());
    }
    let expected = domain_hash_prefix(host_key);
    if plaintext[..PREFIX_LEN] == expected[..PREFIX_LEN] {
        return String::from_utf8(plaintext[PREFIX_LEN..].to_vec())
            .map_err(|_| "解密结果不是合法 UTF-8".into());
    }
    // 前缀不匹配：可能是**老版** Chromium（明文就是原值），也可能是域绑定布局
    // 但 host_key 对不上。前者能解成 UTF-8 ⇒ 原样返回；
    // 后者解不出来 ⇒ **如实说「对不上」**，而不是笼统报「不是合法 UTF-8」
    // （那个文案会把人引向「数据损坏」，而真因是「host 对不上」）。
    match String::from_utf8(plaintext.to_vec()) {
        Ok(value) => Ok(value),
        Err(_) => Err(format!(
            "cookie 值的域绑定前缀与域名 {host_key} 不匹配，无法确定 cookie 值（客户端版本与预期不同）"
        )),
    }
}

/// `sha256(host_key)` 的前 32 字节。
fn domain_hash_prefix(host_key: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(host_key.as_bytes());
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest[..32]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_are_absolute() {
        for path in profile_roots() {
            assert!(path.is_absolute(), "候选必须是绝对路径：{}", path.display());
        }
    }

    #[test]
    fn import_reports_missing_install_as_a_plain_state() {
        // 只校验「没找到客户端」这一种返回形状：**不调 `import()`** ——
        // 本机装了客户端时它会真的把登录态写进用户账号库（还会把显示名写回占位名），
        // 测试不该有这种副作用。
        let value = missing_install(candidates());
        assert_eq!(value.get("imported").and_then(Value::as_bool), Some(false));
        assert!(value.get("problem").and_then(Value::as_str).is_some());
        assert!(value
            .get("candidates")
            .and_then(Value::as_array)
            .is_some_and(|list| !list.is_empty()));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_profile_roots_include_direct_application_support_dir() {
        // 实测豆包桌面客户端 2.40.x 的 profile 根就是 `Application Support/Doubao`，
        // 不套 `User Data`；漏掉它会让「从客户端导入」误报没有安装客户端。
        let home = dirs::home_dir().expect("home dir");
        let app_support = home.join("Library").join("Application Support");
        let roots = profile_roots();
        assert!(roots.contains(&app_support.join("Doubao")));
        assert!(roots.contains(&app_support.join("Doubao").join("User Data")));
        assert!(roots.contains(&app_support.join("Doubao Desktop")));
    }

    #[test]
    fn the_cookie_db_candidates_cover_both_chromium_layouts() {
        // 新版在 `Default/Network/Cookies`，旧版在 `Default/Cookies` —— 两个都要试。
        assert!(COOKIE_DB_RELATIVE.contains(&"Default/Network/Cookies"));
        assert!(COOKIE_DB_RELATIVE.contains(&"Default/Cookies"));
    }

    #[test]
    fn domain_bound_cookies_are_stripped_by_their_sha256_prefix() {
        // Chrome 130+：明文 = [sha256(host_key) 前 32B][值]。
        let host = ".doubao.com";
        let mut plaintext = domain_hash_prefix(host).to_vec();
        plaintext.extend_from_slice(b"7493d48093ab91dc1fee79de");
        assert_eq!(
            strip_domain_prefix(&plaintext, host).unwrap(),
            "7493d48093ab91dc1fee79de"
        );
    }

    #[test]
    fn older_plaintext_cookies_are_left_untouched() {
        // 前缀**不匹配** ⇒ 不剥（老版 Chromium 的 cookie 明文就是原值）。
        let plain = b"a-plain-old-style-cookie-value";
        assert_eq!(
            strip_domain_prefix(plain, ".doubao.com").unwrap(),
            "a-plain-old-style-cookie-value"
        );
    }

    #[test]
    fn a_mismatched_host_is_reported_as_such_not_as_corruption() {
        // 用**别的** host 的前缀 ⇒ 既不能剥（前缀对不上），解出来也不是 UTF-8。
        // 这时报错必须指向「域名对不上」，而不是笼统的「数据不是 UTF-8」。
        let mut plaintext = domain_hash_prefix(".doubao.com").to_vec();
        plaintext.extend_from_slice(b"value");
        let error = strip_domain_prefix(&plaintext, ".bytedance.com")
            .expect_err("域名对不上时必须报错而不是猜一个值");
        assert!(
            error.contains(".bytedance.com"),
            "错误文案要点名域名：{error}"
        );
    }
}
