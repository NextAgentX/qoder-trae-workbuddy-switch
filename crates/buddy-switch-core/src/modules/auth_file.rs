//! 官方认证文件 `workbuddy-desktop.info` 的路径与读写（四段 JSON）。
//!
//! 对照 server.py `auth_file_path` / `workbuddy_app_path` / `read_auth_file` /
//! `import_from_auth_file`。切换写入（build_account_obj / build_auth_obj /
//! write_account_to_auth_file）在阶段 2 随 switch.rs 落地。
//!
//! **region 化**：新增 `*_for(region, …)` 变体；旧 CN 签名保留为薄包装，内部转调
//! `Region::Cn`，保证 P0-1「CN 行为零变化」。安全红线 F：读取后若凭据域与目标
//! region 不符，必须拒绝使用并返回结构化 [`RegionMismatch`]，且不发起任何上游请求。

use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

use crate::modules::account::{get_str, is_envelope, secret_value};
use crate::modules::config::{atomic_write, backup_dir, now_ms, utc_iso};
use crate::modules::region::{region_of, region_spec, Region};

pub use crate::modules::region::RegionMismatch;

/// CN 认证文件路径（等价于候选列表第 0 项）。
pub fn auth_file_path() -> PathBuf {
    auth_file_path_for(Region::Cn)
}

/// region 认证文件主路径：历来是候选列表第 0 项，而第 0 项自 5.13.0 起由
/// [`resolve_auth_file_path_for`] 判定（新路径或旧路径，见其判定顺序）。
pub fn auth_file_path_for(region: Region) -> PathBuf {
    auth_candidates_for(region)
        .into_iter()
        .next()
        .unwrap_or_else(|| {
            crate::modules::config::home_dir().join(region_spec(region).auth_filename)
        })
}

/// region 认证文件探测候选（第 0 项 = [`resolve_auth_file_path_for`] 的判定结果）。
///
/// 判定结果落在**新路径**时，列表只有它一项 —— 客户端 5.13.0+ 已把旧目录改成
/// 「仅作迁移源」，再回退旧文件等于把客户端早已废弃的凭据读回来（典型的
/// 「已登出账号复活」）。落在旧路径时保留原有的跨平台回退项，行为与改造前一致。
pub fn auth_candidates_for(region: Region) -> Vec<PathBuf> {
    let resolved = resolve_auth_file_path_for(region);
    let mut out = vec![resolved.clone()];
    if resolved != relocated_auth_file_path_for(region) {
        for path in legacy_auth_candidates_for(region) {
            if !out.contains(&path) {
                out.push(path);
            }
        }
    }
    out
}

/// 客户端从该版本起把认证根目录迁到 `<配置根>/auth`。
///
/// 5.12.3 及以下的 `getAuthSavePath()` 拼的是
/// `join(sharedDataPath, "auth", "<id>.info")`，而 `sharedDataPath` 在
/// `CodeBuddyExtension` 下；5.13.0 起改为
/// `join(WORKBUDDY_CONFIG_DIR || ~/.workbuddy, "auth", "<id>.info")`，旧目录在
/// 客户端代码里被更名为 legacy，只作**一次性**迁移源（完成后写 `.migrated`）。
pub const AUTH_RELOCATED_SINCE: (u32, u32, u32) = (5, 13, 0);

/// 客户端配置根：`WORKBUDDY_CONFIG_DIR`（非空即用）优先，否则 `~/.workbuddy`（CN）
/// / `~/.workbuddy-ai`（Global）。对齐客户端 `getWorkbuddyRuntimeConfigDir()`。
///
/// ## 证据与已知边界（2026-12-14 核对本机 5.11.3 安装包的 `resources/app.asar`）
///
/// - 客户端确有该函数，且优先级与本函数逐字一致：
///   `process.env.WORKBUDDY_CONFIG_DIR?.trim() || configDir || join(homedir(), ".workbuddy")`。
///   CN 包里目录名硬编码为 `.workbuddy`；Global 包对应 `.workbuddy-ai`
///   （本仓 [`crate::modules::session::session_data_dir`] 亦按此区分，来自真机观察）。
/// - ⚠️ 客户端还有**另一个** `resolveWorkbuddyConfigDir()`：家目录名后会拼
///   `WORKBUDDY_INSTANCE_NUMBER`（`~/.workbuddy-<n>`）。5.11.3 的认证落点走
///   `sharedDataPath/auth/<id>.info`，与该函数无关；若 5.13 把认证挂到带实例后缀的根上，
///   这里**不会**命中。多实例（`WORKBUDDY_INSTANCE_NUMBER`）场景需另开一条判定，
///   现无真机证据，不臆造。
/// - 5.13 的迁移状态机（`.migrated` / `already-migrated`）在 5.11.3 里**不存在**，
///   只能在 5.13 真机上验证；本模块的 ②、④ 是对该行为的建模。
pub fn config_root_for(region: Region) -> PathBuf {
    if let Ok(dir) = std::env::var("WORKBUDDY_CONFIG_DIR") {
        let dir = dir.trim();
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    let name = match region {
        Region::Cn => ".workbuddy",
        Region::Global => ".workbuddy-ai",
    };
    crate::modules::config::home_dir().join(name)
}

/// 5.13.0 起的认证文件路径：`<配置根>/auth/<filename>`。
pub fn relocated_auth_file_path_for(region: Region) -> PathBuf {
    config_root_for(region)
        .join("auth")
        .join(region_spec(region).auth_filename)
}

/// 客户端迁移完成标记 `<认证文件>.migrated`（对齐 `getAuthMigrationMarkerPath()`）。
fn migration_marker_path(auth_path: &Path) -> PathBuf {
    let mut os = auth_path.as_os_str().to_os_string();
    os.push(".migrated");
    PathBuf::from(os)
}

/// 旧路径（5.12.3 及以下）的完整候选序列，顺序与改造前逐项一致。
pub fn legacy_auth_candidates_for(region: Region) -> Vec<PathBuf> {
    let home = crate::modules::config::home_dir();
    let filename = region_spec(region).auth_filename;

    #[cfg(target_os = "macos")]
    {
        vec![home.join(format!(
            "Library/Application Support/CodeBuddyExtension/Data/Public/auth/{filename}"
        ))]
    }
    #[cfg(target_os = "windows")]
    {
        vec![
            home.join(format!(
                "AppData/Local/CodeBuddyExtension/Data/Public/auth/{filename}"
            )),
            home.join(format!(
                "AppData/Roaming/CodeBuddyExtension/Data/Public/auth/{filename}"
            )),
        ]
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        vec![
            home.join(format!(
                ".local/share/CodeBuddyExtension/Data/Public/auth/{filename}"
            )),
            home.join(format!(
                ".config/CodeBuddyExtension/Data/Public/auth/{filename}"
            )),
        ]
    }
}

/// 版本号是否 ≥ `want`（只比前三段；解析失败按「不满足」处理）。
fn version_at_least(version: &str, want: (u32, u32, u32)) -> bool {
    let mut parts = version.trim().split('.');
    let (Some(major), Some(minor), Some(patch)) = (
        parts.next().and_then(|s| s.parse::<u32>().ok()),
        parts.next().and_then(|s| s.parse::<u32>().ok()),
        parts.next().and_then(|s| s.parse::<u32>().ok()),
    ) else {
        return false;
    };
    (major, minor, patch) >= want
}

/// 已安装客户端是否 ≥ [`AUTH_RELOCATED_SINCE`]；版本不可知返回 `None`。
///
/// 版本来源按可靠性依次尝试（都只在「新旧路径都没有」时才会被问到）：
/// 1. `<配置根>/last-launch.json` 的 `version`（客户端每次启动写入）
/// 2. `<配置根>/startup-seed-version.json` 的 `appVersion`
/// 3. [`crate::modules::identity::installed_app_version`]（当前仅 macOS 有实现）
fn client_supports_relocated_auth(region: Region) -> Option<bool> {
    let root = config_root_for(region);
    for file in ["last-launch.json", "startup-seed-version.json"] {
        let Ok(text) = std::fs::read_to_string(root.join(file)) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let version = value
            .get("version")
            .or_else(|| value.get("appVersion"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty());
        if let Some(version) = version {
            return Some(version_at_least(version, AUTH_RELOCATED_SINCE));
        }
    }
    crate::modules::identity::installed_app_version(region)
        .map(|(version, _bundle)| version_at_least(&version, AUTH_RELOCATED_SINCE))
}

/// 判定当前应使用的认证文件路径（**唯一判定点**，写入/读取/回捕/导入都取它）。
///
/// 判定顺序（①②③ 是文件系统探测，④ 才是版本兜底）：
///
/// 1. 新路径 `.info` 存在 ⇒ 新路径。这是 5.13.0+ 的正常态；新旧并存时也走这里，
///    因为客户端已迁走，旧文件只是残留。对齐客户端 `hasAuthFileState()`，
///    `<file>.logged-out`（用户在新路径上登出过）同样算「新路径已就位」。
/// 2. 新路径 `.migrated` 存在 ⇒ 新路径。客户端 `resolveSettledState()` 见到标记即
///    返回 `already-migrated`，**旧路径此后永不再被读取**。
/// 3. 旧**主**路径 `.info` 存在 ⇒ 旧路径（≤ 5.12.3 的正常态，行为不变）。
///    这里只认主路径：Roaming / `.config` 等回退项只用于**读取**兼容，5.12.3 客户端
///    并不从它们读取，写到那里等于「切换显示成功但不生效」。
/// 4. 两边都没有 ⇒ 按版本号决定默认落点；版本不可知时回退旧路径。
///
/// ## 已知边界：降级
///
/// 用户从 5.13.x 降回 5.12.3 时，新路径 `.info` 仍在 ⇒ ① 命中、写入落新路径，而
/// 旧客户端只读旧路径。这是「迁移不可逆」的客户端行为，本项目不主动回写旧路径
/// （回写会让两条路径的凭据分叉）；遇到降级场景需用户先重新登录一次，让 5.12.3
/// 在旧主路径上重建认证文件。
pub fn resolve_auth_file_path_for(region: Region) -> PathBuf {
    let relocated = relocated_auth_file_path_for(region);
    let legacy = legacy_auth_candidates_for(region);
    let legacy_primary = legacy.first().cloned().unwrap_or_else(|| relocated.clone());

    // ① 新路径文件已在（含新旧并存、含客户端登出标记）→ 新路径
    if relocated.exists() || logout_marker_path(&relocated).exists() {
        return relocated;
    }
    // ② 迁移标记在 → 新路径（旧路径已被客户端废弃）
    if migration_marker_path(&relocated).exists() {
        return relocated;
    }
    // ③ 旧主路径文件在 → 旧路径
    if legacy_primary.exists() {
        return legacy_primary;
    }
    // ④ 两边都没有 → 版本兜底
    match client_supports_relocated_auth(region) {
        Some(true) => relocated,
        _ => legacy_primary,
    }
}

/// WorkBuddy 应用路径（CN）。
pub fn workbuddy_app_path() -> PathBuf {
    workbuddy_app_path_for(Region::Cn)
}

/// 按 region 解析 WorkBuddy 应用路径。
///
/// macOS 走 app bundle 动态探测（`WorkBuddy.app` / `WorkBuddy AI.app`）；
/// Windows 走 exe 动态探测（CN `WorkBuddy.exe`、Global `WorkBuddyAI.exe`，后者
/// 安装目录/可执行文件为**无空格**实测形态）；其余平台返回默认路径。
pub fn workbuddy_app_path_for(region: Region) -> PathBuf {
    #[cfg(target_os = "macos")]
    return crate::modules::process::macos_workbuddy_app_path_for(region);

    #[cfg(target_os = "windows")]
    {
        // 探测顺序：运行进程 Path → 缓存 → 注册表 → 环境变量/盘符扫描。
        // 都找不到时返回 LOCALAPPDATA 默认路径，供启动失败文案写出尝试路径。
        if let Some(exe) = crate::modules::process::windows_workbuddy_exe_path_for(region) {
            return exe;
        }
        let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
        // 国际版实测安装目录/可执行文件为无空格 `WorkBuddyAI`，此处默认路径对齐
        // 现实（该分支仅在动态探测全部落空时用于文案与 `.exists()` 兜底）。
        let (folder, exe) = match region {
            Region::Cn => ("WorkBuddy", "WorkBuddy.exe"),
            Region::Global => ("WorkBuddyAI", "WorkBuddyAI.exe"),
        };
        std::path::Path::new(&local)
            .join("Programs")
            .join(folder)
            .join(exe)
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = region;
        PathBuf::from("/usr/bin/workbuddy")
    }
}

/// at-rest 取钥探针专用客户端路径（issue #289）。
///
/// 与 [`workbuddy_app_path_for`]（启动/诊断语义）分开：探针要起的是带 Electron
/// 运行时的主程序（5.13.1 起在 `versions\<ver>\WorkBuddy-app.exe`），不是安装根目录
/// 启动器；两张候选表分离后，启动语义不受影响。
pub fn workbuddy_probe_app_path_for(region: Region) -> PathBuf {
    #[cfg(target_os = "macos")]
    return crate::modules::process::macos_workbuddy_app_path_for(region);

    #[cfg(target_os = "windows")]
    {
        // 探测顺序：运行进程 Path → 缓存 → 注册表 → 安装根目录 → versions 目录扫描。
        if let Some(exe) = crate::modules::process::windows_workbuddy_probe_exe_path_for(region) {
            return exe;
        }
        let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
        let (folder, launcher, versioned_app) = match region {
            Region::Cn => ("WorkBuddy", "WorkBuddy.exe", "WorkBuddy-app.exe"),
            Region::Global => ("WorkBuddyAI", "WorkBuddyAI.exe", "WorkBuddyAI.exe"),
        };
        // 兜底优先版本化主程序；其不存在时回落启动器路径（供 `.exists()` 与文案使用）。
        let versioned = std::path::Path::new(&local)
            .join("Programs")
            .join(folder)
            .join("versions")
            .join(versioned_app);
        if versioned.exists() {
            return versioned;
        }
        std::path::Path::new(&local)
            .join("Programs")
            .join(folder)
            .join(launcher)
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = region;
        PathBuf::from("/usr/bin/workbuddy")
    }
}

/// 读取认证文件 JSON；不存在或解析失败返回 None。
pub fn read_auth_file() -> Option<Value> {
    read_auth_file_for(Region::Cn)
}

/// 按 region 读取认证文件 JSON。
///
/// 逐个候选探测：仅「文件不存在」才回退到下一候选；文件存在但不可解析视为该
/// 位置权威（返回 None），避免旧版残留文件静默盖过损坏的新文件。
pub fn read_auth_file_for(region: Region) -> Option<Value> {
    for path in auth_candidates_for(region) {
        match std::fs::read_to_string(&path) {
            Ok(text) => return serde_json::from_str(&text).ok(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return None,
        }
    }
    None
}

/// 从认证文档提取凭据域（顶层 `domain` 或 `auth.domain`）。
pub fn credential_domain(root: &Value) -> Option<String> {
    get_str(root, "domain").or_else(|| root.get("auth").and_then(|auth| get_str(auth, "domain")))
}

/// 校验凭据域与目标 region 一致；不一致返回结构化 [`RegionMismatch`]。
///
/// 安全红线 F 的核心：**只做判定，不发起任何上游请求**。
pub fn ensure_region_matches(region: Region, root: &Value) -> Result<(), RegionMismatch> {
    let domain = credential_domain(root).unwrap_or_default();
    let actual = region_of(&domain);
    if actual == region {
        Ok(())
    } else {
        Err(RegionMismatch::new(domain, actual, region))
    }
}

/// 读取并校验 region：不匹配即拒绝（返回 Err，且调用方不得发起上游请求）。
pub fn read_auth_file_checked_for(region: Region) -> Result<Option<Value>, RegionMismatch> {
    match read_auth_file_for(region) {
        Some(root) => {
            ensure_region_matches(region, &root)?;
            Ok(Some(root))
        }
        None => Ok(None),
    }
}

/// 切换前备份当前认证文件，返回备份路径。对照 server.py `backup_auth_file`。
pub fn backup_auth_file() -> Option<PathBuf> {
    backup_auth_file_for(Region::Cn)
}

/// 按 region 备份当前认证文件。
pub fn backup_auth_file_for(region: Region) -> Option<PathBuf> {
    let path = auth_file_path_for(region);
    if !path.exists() {
        return None;
    }
    let dir = backup_dir();
    std::fs::create_dir_all(&dir).ok()?;
    let ts = utc_iso();
    let filename = region_spec(region).auth_filename;
    let stem = filename.strip_suffix(".info").unwrap_or(filename);
    let dest = dir.join(format!("{stem}.{ts}.info"));
    std::fs::copy(&path, &dest).ok()?;
    Some(dest)
}

/// 从账号库记录构造官方 account 字段。对照 server.py `build_account_obj`。
pub fn build_account_obj(acc: &Value) -> Value {
    let mut obj: Map<String, Value> = match acc.get("profile_raw") {
        Some(Value::Object(m)) => m.clone(),
        _ => Map::new(),
    };
    obj.insert(
        "uid".to_string(),
        acc.get("uid").cloned().unwrap_or_else(|| json!("")),
    );
    obj.insert(
        "nickname".to_string(),
        acc.get("nickname").cloned().unwrap_or_else(|| json!("")),
    );
    setdefault(&mut obj, "type", json!("personal"));
    setdefault(&mut obj, "accountType", json!(""));
    setdefault(&mut obj, "idp", json!(""));
    setdefault(&mut obj, "oneidAccountId", json!(""));
    setdefault(&mut obj, "areaInfoComplete", json!(false));
    setdefault(&mut obj, "isCurrentOneIdEnterprise", json!(false));
    setdefault(&mut obj, "isCurrentOneIdPersonal", json!(false));
    setdefault(&mut obj, "isFirstLogin", json!(false));
    setdefault(&mut obj, "isCreator", json!(false));
    setdefault(&mut obj, "isAdmin", json!(false));
    setdefault(&mut obj, "uin", json!(""));
    setdefault(&mut obj, "phoneNumber", json!(""));
    setdefault(&mut obj, "lastLogin", json!(true));
    setdefault(&mut obj, "pluginEnabled", json!(true));
    setdefault(
        &mut obj,
        "deployStatus",
        json!({"statusCode": 0, "statusMsg": "", "detailMsg": ""}),
    );
    setdefault(
        &mut obj,
        "sso",
        json!({"domain": "", "domainModifiedTimes": 0}),
    );
    Value::Object(obj)
}

/// 从账号库记录构造官方 auth 字段。对照 server.py `build_auth_obj`。
pub fn build_auth_obj(acc: &Value) -> Value {
    let mut obj: Map<String, Value> = Map::new();
    let raw = acc.get("auth_raw");
    if let Some(Value::Object(m)) = raw {
        let inner = match m.get("auth") {
            Some(Value::Object(im)) => im.clone(),
            _ => m.clone(),
        };
        obj.extend(inner);
    }
    let token_type = acc
        .get("token_type")
        .and_then(|v| v.as_str())
        .unwrap_or("Bearer")
        .to_string();
    let expires_at = acc.get("expiresAt").and_then(|v| v.as_i64());
    let now = now_ms();

    // token 可能是明文字符串，也可能是 WorkBuddy 5.6 的加密信封：信封必须**原样写回**，
    // 由客户端用同一 keyblob 自行解密。降级成空串会静默毁掉客户端登录态。
    obj.insert(
        "accessToken".to_string(),
        secret_value(acc, "access_token").unwrap_or_else(|| json!("")),
    );
    obj.insert(
        "refreshToken".to_string(),
        secret_value(acc, "refresh_token").unwrap_or_else(|| json!("")),
    );
    obj.insert("tokenType".to_string(), token_type.into());
    obj.insert(
        "domain".to_string(),
        get_str(acc, "domain").unwrap_or_default().into(),
    );
    obj.insert("lastRefreshTime".to_string(), json!(now));
    setdefault(
        &mut obj,
        "scope",
        json!("openid profile offline_access email"),
    );

    if let Some(expires_at) = expires_at {
        obj.insert("expiresAt".to_string(), json!(expires_at));
        obj.insert(
            "expiresIn".to_string(),
            json!(((expires_at - now) / 1000).max(0)),
        );
        // refresh 到期时间：账号库字段（轮换后最新）> auth_raw 顶层 > 内层 auth 既有值 >
        // 回落 access 到期。★ issue #335：旧实现只看 `raw.refreshExpiresAt` —— 对「从
        // 客户端导入」的账号，`auth_raw` 是四段根对象、字段在内层 `auth` 里，取不到就
        // 退回 expires_at；且 `obj` 已含旧值就从不覆盖 ⇒ 轮换回写后客户端看到的仍是
        // 旧刷新到期，`refreshExpiresIn` 还被写成 access 生命周期。
        let refresh_exp = acc
            .get("refreshExpiresAt")
            .and_then(Value::as_i64)
            .or_else(|| {
                raw.and_then(|r| r.get("refreshExpiresAt"))
                    .and_then(Value::as_i64)
            })
            .or_else(|| obj.get("refreshExpiresAt").and_then(Value::as_i64))
            .unwrap_or(expires_at);
        obj.insert("refreshExpiresAt".to_string(), json!(refresh_exp));
        obj.insert(
            "refreshExpiresIn".to_string(),
            json!(((refresh_exp - now) / 1000).max(0)),
        );
    } else {
        setdefault(&mut obj, "expiresIn", json!(0));
        setdefault(&mut obj, "refreshExpiresIn", json!(0));
    }
    setdefault(&mut obj, "notBeforePolicy", json!(0));
    setdefault(&mut obj, "sessionState", json!(""));
    Value::Object(obj)
}

/// 把账号写入官方认证文件（原子写 + 写后校验）。对照 server.py `write_account_to_auth_file`。
pub fn write_account_to_auth_file(acc: &Value) -> Result<(), String> {
    write_account_to_auth_file_for(Region::Cn, acc)
}

/// 按 region 把账号写入官方认证文件（含凭据域校验，安全红线 F）。
pub fn write_account_to_auth_file_for(region: Region, acc: &Value) -> Result<(), String> {
    // 安全红线 F：写入前校验凭据域归属，不匹配即拒绝（不写文件、不发上游请求）。
    let domain = get_str(acc, "domain").unwrap_or_default();
    let actual_region = region_of(&domain);
    if actual_region != region {
        return Err(RegionMismatch::new(domain, actual_region, region).message());
    }

    let path = auth_file_path_for(region);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    // ★ 风控隔离：官方客户端文件是**当前账号的单账号快照**，不是账号库镜像。
    //
    // 旧实现把历史 `allAccounts` 合并后写回，导致官方客户端同时看到多个账号，
    // 形成直接的账号关联面。全部账号仍由 `~/.buddy-switch/accounts*.json` 保管；
    // 这里只把目标账号交给客户端。读取 `existing` 仍保留，用于后续兼容性校验/诊断，
    // 但绝不把其中其它账号透传。
    let _existing = read_auth_file_for(region).unwrap_or_else(|| json!({}));
    let account_obj = build_account_obj(acc);
    let auth_obj = build_auth_obj(acc);
    let all: Vec<Value> = vec![account_obj.clone()];

    let session = json!({
        "account": &account_obj,
        "auth": &auth_obj,
        "accounts": &all,
        "allAccounts": &all,
    });
    let content = serde_json::to_string_pretty(&session).map_err(|e| e.to_string())?;
    if let Err(e) = atomic_write(&path, &content) {
        eprintln!("[auth] atomic_write FAILED: {e}");
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            return Err(super::error_code::AppError::new(
                super::error_code::ErrorCode::PermissionDenied,
                "无权限写入认证文件：请打开 系统设置→隐私与安全性→App 管理，允许本 App 控制 WorkBuddy 的数据（或为其开启『完全磁盘访问』后重试）",
            )
            .to_wire());
        }
        return Err(e.to_string());
    }

    // 写后校验
    let written: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    // ★ 按**值**比较，不能 `as_str()`。
    //
    // token 可能是明文，也可能是 WorkBuddy 5.6 的加密信封对象。用 `as_str()` 时信封
    // 被折成 `""`，而期望值那边 `get_str` 也只认字符串 ⇒ 同样折成 `""` ⇒ 两侧都空
    // ⇒ 校验**恒真**，等于给「token 已经被写坏」盖章放行（假阳性比没有校验更坏）。
    let written_token = written
        .get("auth")
        .and_then(|a| a.get("accessToken"))
        .cloned()
        .unwrap_or(Value::Null);
    let expect_token = acc.get("access_token").cloned().unwrap_or(Value::Null);
    if written_token != expect_token {
        return Err("认证文件写后校验失败，未写入目标账号".to_string());
    }
    retire_logout_marker(&path);
    Ok(())
}

fn logout_marker_path(auth_path: &std::path::Path) -> PathBuf {
    let mut os = auth_path.as_os_str().to_os_string();
    os.push(".logged-out");
    PathBuf::from(os)
}

fn retire_logout_marker(auth_path: &std::path::Path) {
    let marker_path = logout_marker_path(auth_path);
    if let Err(e) = std::fs::remove_file(&marker_path) {
        if e.kind() != std::io::ErrorKind::NotFound {
            eprintln!(
                "[auth] 清理客户端登出标记失败（不阻塞切换） {}: {e}",
                marker_path.display()
            );
        }
    }
}

fn setdefault(map: &mut Map<String, Value>, key: &str, value: Value) {
    if !map.contains_key(key) {
        map.insert(key.to_string(), value);
    }
}

/// 从当前 WorkBuddy 登录态导入账号。对照 server.py `import_from_auth_file`。
pub fn import_from_auth_file() -> Option<Value> {
    import_from_auth_file_for(Region::Cn)
}

/// 按 region 从当前登录态导入账号。
///
/// ★ **导入是解锁信封凭据的唯一收口**（`account::import_local_for` 与网关的
/// `account_strategy` 都走这里）：客户端 5.6 把 `accessToken` / `refreshToken` /
/// `nickname` 存成 at-rest 信封，不解开的话签到 / 积分 / Token 统计全都用不了。
///
/// 解锁**尽力而为**：本机没装客户端、客户端换了加密实现、取钥超时……都只打日志并
/// **保留信封**（退回改动前的行为），绝不让「导入」这个动作整体失败 —— 信封账号
/// 至少还能用于切换。
pub fn import_from_auth_file_for(region: Region) -> Option<Value> {
    let account = imported_account_from_root(read_auth_file_for(region)?)?;
    if !crate::modules::at_rest::is_unlockable(&account) {
        return Some(account);
    }
    match crate::modules::at_rest::unlock_account_for(region, &account) {
        Ok(Some(unlocked)) => Some(unlocked),
        // `None` = 读认证文件与解锁之间字段变了（并发切换），用原值即可。
        Ok(None) => Some(account),
        Err(error) => {
            eprintln!(
                "[at-rest] 信封凭据未解锁（{}）：{error}；保留信封，账号仍可用于切换",
                error.code()
            );
            Some(account)
        }
    }
}

/// 从**文本**导入账号（粘贴凭据，issue #62）。
///
/// 与 [`import_from_auth_file_for`] 共用**同一条解析与解锁链**，差别只在数据源：
/// 那边读本机认证文件，这边吃用户粘进来的 JSON。服务器 / 容器里没有客户端目录，
/// 让用户把 `auth/workbuddy-desktop-ai.info` 的内容贴过来是最省事的入库方式。
///
/// 解锁口径与文件导入**逐字一致**：解不开就保留信封（账号仍可用于切换 / 网关），
/// 绝不因为「本机拿不到密钥」把整个导入判失败。
pub fn import_account_from_text_for(region: Region, text: &str) -> Result<Value, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("凭据内容为空".to_string());
    }
    let root: Value = serde_json::from_str(trimmed)
        .map_err(|error| format!("不是合法的认证文件 JSON：{error}"))?;
    let account = imported_account_from_root(root)
        .ok_or("没有找到可用的凭据（accessToken / refreshToken）")?;
    if !crate::modules::at_rest::is_unlockable(&account) {
        return Ok(account);
    }
    match crate::modules::at_rest::unlock_account_for(region, &account) {
        Ok(Some(unlocked)) => Ok(unlocked),
        // `None` = 读取与解锁之间字段变了（并发切换），用原值即可。
        Ok(None) => Ok(account),
        Err(error) => {
            eprintln!(
                "[at-rest] 粘贴的凭据未解锁（{}）：{error}；保留信封，账号仍可用于切换",
                error.code()
            );
            Ok(account)
        }
    }
}

/// 字段取值：**明文优先**（`get_str`：trim + 空串视为缺失，保持历史回落链），
/// 明文取不到时接受 WorkBuddy 5.6 的**加密信封**并原样返回。
///
/// 为什么不直接用 `account::secret_value` 替掉 `get_str`：`secret_value` 不 trim、
/// 也不把空串当缺失 ⇒ 会让「`nickname: ""` 且 `name: "X"`」这类历史数据**停在空昵称上**，
/// 把一条本来会继续往下回落的链子截断。这里保持「明文行为逐字不变、只新增信封这一档」。
fn plain_text_or_envelope(v: &Value, key: &str) -> Option<Value> {
    if let Some(text) = get_str(v, key) {
        return Some(Value::String(text));
    }
    if is_envelope(v, key) {
        return v.get(key).cloned();
    }
    None
}

fn imported_account_from_root(root: Value) -> Option<Value> {
    let account_obj = root
        .get("account")
        .filter(|v| v.is_object())
        .cloned()
        .unwrap_or_else(|| json!({}));
    let auth_obj = root
        .get("auth")
        .filter(|v| v.is_object())
        .cloned()
        .unwrap_or_else(|| json!({}));

    let uid = get_str(&root, "uid").or_else(|| get_str(&account_obj, "uid"));
    let uid = uid.or_else(|| get_str(&account_obj, "id"));
    // WorkBuddy 5.6 起 `nickname` / `accessToken` / `refreshToken` 可能是
    // `{"$wbEncrypted":1,"envelope":"…"}` 加密信封：这里必须**原样保留**，不能强转字符串 ——
    // 否则 `accessToken` 取不到 ⇒ `access_token.is_none()` ⇒ 导入**恒失败**；
    // 即便绕过这一步，切换写回时也会把信封覆盖成空串（毁掉客户端登录态）。
    let nickname = plain_text_or_envelope(&root, "nickname")
        .or_else(|| plain_text_or_envelope(&root, "name"))
        .or_else(|| plain_text_or_envelope(&account_obj, "nickname"))
        .or_else(|| plain_text_or_envelope(&account_obj, "label"));
    let email = get_str(&root, "email")
        .or_else(|| get_str(&account_obj, "email"))
        .or_else(|| get_str(&auth_obj, "email"));
    let access_token = plain_text_or_envelope(&auth_obj, "accessToken")
        .or_else(|| plain_text_or_envelope(&auth_obj, "access_token"))
        .or_else(|| plain_text_or_envelope(&root, "accessToken"))
        .or_else(|| plain_text_or_envelope(&root, "access_token"));
    let refresh_token = plain_text_or_envelope(&auth_obj, "refreshToken")
        .or_else(|| plain_text_or_envelope(&auth_obj, "refresh_token"))
        .or_else(|| plain_text_or_envelope(&root, "refreshToken"))
        .or_else(|| plain_text_or_envelope(&root, "refresh_token"));
    let token_type = get_str(&auth_obj, "tokenType")
        .or_else(|| get_str(&auth_obj, "token_type"))
        .unwrap_or_else(|| "Bearer".to_string());
    let domain = get_str(&root, "domain").or_else(|| get_str(&auth_obj, "domain"));
    let expires_at = parse_ts(root.get("expiresAt").or_else(|| auth_obj.get("expiresAt")));
    let refresh_expires_at = parse_ts(
        root.get("refreshExpiresAt")
            .or_else(|| auth_obj.get("refreshExpiresAt")),
    );

    access_token.as_ref()?;

    Some(json!({
        "id": uuid::Uuid::new_v4().to_string(),
        "uid": uid,
        "nickname": nickname,
        "email": email,
        "enterpriseName": get_str(&root, "enterpriseName")
            .or_else(|| get_str(&root, "enterprise_name"))
            .or_else(|| get_str(&account_obj, "enterpriseName"))
            .or_else(|| get_str(&account_obj, "enterprise_name")),
        "enterpriseId": get_str(&root, "enterpriseId")
            .or_else(|| get_str(&root, "enterprise_id"))
            .or_else(|| get_str(&account_obj, "enterpriseId"))
            .or_else(|| get_str(&account_obj, "enterprise_id")),
        "access_token": access_token,
        "refresh_token": refresh_token,
        "token_type": token_type,
        "domain": domain,
        "expiresAt": expires_at,
        "refreshExpiresAt": refresh_expires_at,
        "auth_raw": root,
        "profile_raw": account_obj,
        "createdAt": now_ms(),
        // ★ issue #335：导入/新登录拿到的这一代凭据视为「刚取得的新代」，受
        //   `refresh::recently_refreshed` 的最小自动刷新间隔保护，避免下一轮保活
        //   （keepalive_days 默认 0 = 无条件刷新）立刻把它再轮换一次、把同族客户端
        //   手里的旧代顶成「已作废」而触发整族吊销。
        "refreshedAt": now_ms(),
        "credentialUpdatedAt": now_ms(),
        "credentialSource": "client-import",
    }))
}

/// 字符串时间戳转 i64（数字原样保留，不做秒/毫秒换算）。
/// 对照 server.py `import_from_auth_file` 的 str→int 逻辑。
fn parse_ts(v: Option<&Value>) -> Option<i64> {
    match v {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Some(Value::String(s)) => s.trim().parse::<f64>().ok().map(|f| f as i64),
        _ => None,
    }
}

/// 持有者层：写回失败时清掉当前认证文件并留下客户端登出标记。
///
/// 认证文件不存在时只补登出标记，保证客户端不会回退读取旧目录里的残留凭据。
pub(crate) fn mark_logged_out_for_holders(region: Region) -> Result<(), String> {
    let path = resolve_auth_file_path_for(region);
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!("清理认证文件失败 {}: {error}", path.display()));
        }
    }
    let marker = logout_marker_path(&path);
    if let Some(parent) = marker.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    crate::modules::config::atomic_write(
        &marker,
        &format!(
            "{}
",
            now_ms()
        ),
    )
    .map(|_| ())
    .map_err(|error| format!("写入登出标记失败 {}: {error}", marker.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// 粘贴凭据（issue #62）：空内容 / 非 JSON 必须给**可读原因**，
    /// 不能返回一个「没有凭据」的模糊错误（用户会以为是自己的凭据坏了）。
    #[test]
    fn paste_credential_rejects_empty_and_invalid_json() {
        let empty = import_account_from_text_for(Region::Cn, "   ").unwrap_err();
        assert!(empty.contains("为空"), "空内容的提示应点明是空的: {empty}");

        let invalid = import_account_from_text_for(Region::Cn, "{not-json").unwrap_err();
        assert!(
            invalid.contains("JSON"),
            "非 JSON 必须说清是格式问题: {invalid}"
        );
    }

    /// 粘贴凭据：结构对但没有凭据字段 ⇒ 明确说「没有可用凭据」。
    #[test]
    fn paste_credential_reports_missing_tokens() {
        let error = import_account_from_text_for(Region::Cn, r#"{"uid":"u1"}"#).unwrap_err();
        assert!(
            error.contains("accessToken") || error.contains("refreshToken"),
            "应指出缺哪个字段: {error}"
        );
    }

    /// 粘贴凭据与文件导入共用解析链：最小可用的 auth 结构应能解析出账号。
    ///
    /// 断言的是**同一条链**（`imported_account_from_root`）：字段名与嵌套形态与
    /// 客户端 auth 文件一致（`auth.accessToken` + `account.uid`）。
    #[test]
    fn paste_credential_parses_minimal_auth_payload() {
        let text = r#"{
            "uid": "u-paste-1",
            "auth": { "accessToken": "at-123", "refreshToken": "rt-456" }
        }"#;
        let account = import_account_from_text_for(Region::Cn, text).expect("应能解析出账号");
        // ⚠️ `id` 是**本仓生成的 UUID**（与客户端 uid 不是一回事），
        // 断言要落在真正搬运的字段上：uid 与两个 token。
        assert_eq!(
            account.get("uid").and_then(Value::as_str),
            Some("u-paste-1"),
            "uid 应原样保留: {account}"
        );
        assert_eq!(
            account.get("access_token").and_then(Value::as_str),
            Some("at-123"),
            "access_token 应取自 auth.accessToken: {account}"
        );
        assert_eq!(
            account.get("refresh_token").and_then(Value::as_str),
            Some("rt-456"),
            "refresh_token 应取自 auth.refreshToken: {account}"
        );
    }

    /// 认证路径用例的隔离环境：home 与 `WORKBUDDY_CONFIG_DIR` 都指向临时目录。
    ///
    /// ## 为什么必须隔离
    ///
    /// `resolve_auth_file_path_for` 的 ①②③ 都是**真实文件系统探测**。开发机上
    /// `~/.workbuddy/auth` 往往已经存在（5.13.1 迁完就有 `.migrated`），不隔离的话
    /// 「只有旧文件 ⇒ 旧路径」这类断言会与 CI 得出相反结论。`_home` 持有的
    /// `HomeOverrideGuard` 同时提供 `env_lock`，保证改环境变量期间没有别的用例并发。
    ///
    /// ## 为什么默认钉 5.12.3
    ///
    /// ④ 的最后一级兜底是 [`crate::modules::identity::installed_app_version`]，在
    /// macOS 上读的是 `/Applications` 里真实安装的客户端。开发机装着 5.13 时，
    /// 「两边都没有 ⇒ 旧路径」会被它翻成新路径。默认写入 5.12.3 的 `last-launch.json`
    /// 让这类用例不依赖宿主机装了什么；需要 5.13 或 startup-seed 的用例自行覆盖。
    struct AuthPathFixture {
        _home: crate::modules::config::HomeOverrideGuard,
        home: PathBuf,
        config_dir: PathBuf,
        previous_config_dir: Option<std::ffi::OsString>,
    }

    impl AuthPathFixture {
        fn new(tag: &str) -> Self {
            let home = std::env::temp_dir().join(format!(
                "buddy-switch-auth-{tag}-{}",
                uuid::Uuid::new_v4().simple()
            ));
            std::fs::create_dir_all(&home).expect("create isolated home");
            let guard = crate::modules::config::HomeOverrideGuard::set(&home);
            let previous_config_dir = std::env::var_os("WORKBUDDY_CONFIG_DIR");
            let config_dir = home.join("wb-config");
            std::env::set_var("WORKBUDDY_CONFIG_DIR", &config_dir);
            let fx = Self {
                _home: guard,
                home,
                config_dir,
                previous_config_dir,
            };
            fx.write_version_file(
                "last-launch.json",
                r#"{"version":"5.12.3","build":"fixture"}"#,
            );
            fx
        }

        /// 5.13.0 起客户端读写的路径（由本 fixture 的配置根推导）。
        fn relocated(&self, region: Region) -> PathBuf {
            self.config_dir
                .join("auth")
                .join(region_spec(region).auth_filename)
        }

        /// 5.12.3 及以下的旧路径（候选第 0 项）。
        fn legacy(&self, region: Region) -> PathBuf {
            legacy_auth_candidates_for(region)
                .into_iter()
                .next()
                .expect("legacy candidates must not be empty")
        }

        fn write(&self, path: &Path, body: &str) {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("create parent dir");
            }
            std::fs::write(path, body).expect("write fixture file");
        }

        fn write_version_file(&self, file: &str, body: &str) {
            self.write(&self.config_dir.join(file), body);
        }

        fn remove_version_file(&self, file: &str) {
            match std::fs::remove_file(self.config_dir.join(file)) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => panic!("remove {file}: {error}"),
            }
        }
    }

    impl Drop for AuthPathFixture {
        fn drop(&mut self) {
            match self.previous_config_dir.take() {
                Some(value) => std::env::set_var("WORKBUDDY_CONFIG_DIR", value),
                None => std::env::remove_var("WORKBUDDY_CONFIG_DIR"),
            }
            let _ = std::fs::remove_dir_all(&self.home);
        }
    }

    /// 旧路径的形态必须与改造前一致（macOS / Windows / Linux 三套）。
    #[test]
    fn legacy_auth_path_is_expected_location() {
        let fx = AuthPathFixture::new("legacy");
        let p = fx.legacy(Region::Cn);
        let s = p.to_string_lossy();
        assert!(
            s.contains("CodeBuddyExtension"),
            "旧路径应包含 CodeBuddyExtension: {s}"
        );
        assert!(
            s.ends_with("workbuddy-desktop.info"),
            "文件名应为 workbuddy-desktop.info: {s}"
        );
        // 没有 5.13 目录、没有 `.migrated`、没有版本文件 ⇒ 仍然写旧路径（行为不变）。
        assert_eq!(auth_file_path_for(Region::Cn), p);
    }

    /// 5.13.0+ 的正常态：新路径 `.info` 存在 ⇒ 新路径；新旧并存时也走新。
    #[test]
    fn resolve_prefers_relocated_when_both_exist() {
        let fx = AuthPathFixture::new("both");
        let legacy = fx.legacy(Region::Cn);
        let relocated = fx.relocated(Region::Cn);
        fx.write(&legacy, r#"{"auth":{"accessToken":"old"}}"#);
        fx.write(&relocated, r#"{"auth":{"accessToken":"new"}}"#);

        assert_eq!(
            resolve_auth_file_path_for(Region::Cn),
            relocated,
            "新旧并存必须用新路径（旧文件只是迁移残留）"
        );
        assert_eq!(
            auth_candidates_for(Region::Cn),
            vec![relocated.clone()],
            "新路径权威时不得回退旧文件"
        );
        assert_eq!(
            auth_file_path_for(Region::Cn),
            relocated,
            "写入侧必须落到新路径"
        );
    }

    /// `.migrated` 存在 ⇒ 旧路径永久废弃，即使旧文件还在。
    #[test]
    fn resolve_honours_migration_marker_over_legacy_file() {
        let fx = AuthPathFixture::new("marker");
        let legacy = fx.legacy(Region::Cn);
        let relocated = fx.relocated(Region::Cn);
        fx.write(&legacy, r#"{"auth":{"accessToken":"old"}}"#);
        fx.write(
            &migration_marker_path(&relocated),
            r#"{"version":1,"result":"copied"}"#,
        );

        assert_eq!(resolve_auth_file_path_for(Region::Cn), relocated);
        // ★ 这条钉住「已登出账号复活」：客户端见到 `.migrated` 就不再读旧文件，
        // 我们再回退旧文件等于把废弃凭据读回来。
        assert_eq!(auth_candidates_for(Region::Cn), vec![relocated]);
    }

    /// 只有旧文件、无标记、无版本信息 ⇒ 旧路径（≤ 5.12.3 用户行为不变）。
    #[test]
    fn resolve_keeps_legacy_for_old_clients() {
        let fx = AuthPathFixture::new("oldclient");
        let legacy = fx.legacy(Region::Cn);
        fx.write(&legacy, r#"{"auth":{"accessToken":"old"}}"#);

        assert_eq!(resolve_auth_file_path_for(Region::Cn), legacy);
        // macOS 只有 1 个旧候选、Windows 2 个、Linux 2 个 —— 断言与平台表本身比较，
        // 不能写死 `> 1`（CI 的 macos job 会跑 core lib 测试）。
        assert_eq!(
            auth_candidates_for(Region::Cn),
            legacy_auth_candidates_for(Region::Cn),
            "旧路径命中时候选序列应与改造前逐项一致（含平台回退项）"
        );
    }

    /// ③ 只认旧**主**路径：只有 Roaming / `.config` 这类回退项残留时，不能被当成
    /// 写入落点 —— 5.12.3 客户端不从那里读取，写进去就是「显示成功但不生效」。
    #[test]
    fn resolve_ignores_legacy_fallback_candidates_for_write() {
        let fx = AuthPathFixture::new("legacy-fallback");
        let legacy = legacy_auth_candidates_for(Region::Cn);
        let Some(fallback) = legacy.get(1) else {
            // macOS 没有回退项，这条断言不适用。
            return;
        };
        fx.write(fallback, r#"{"auth":{"accessToken":"fallback"}}"#);

        let primary = legacy.first().cloned().expect("primary");
        assert_eq!(
            resolve_auth_file_path_for(Region::Cn),
            primary,
            "回退项残留不得改变写入落点（应走 ④ 版本兜底回主路径）"
        );
        assert!(
            auth_candidates_for(Region::Cn).contains(fallback),
            "回退项仍应保留在读取候选里"
        );
    }

    /// 客户端 `hasAuthFileState()` 把 `.info.logged-out` 也算「认证文件已就位」：
    /// 用户在新路径登出后，旧文件仍在也不能回退，否则会读回已登出的凭据。
    #[test]
    fn resolve_treats_relocated_logout_marker_as_present() {
        let fx = AuthPathFixture::new("relocated-logged-out");
        let legacy = fx.legacy(Region::Cn);
        let relocated = fx.relocated(Region::Cn);
        fx.write(&legacy, r#"{"auth":{"accessToken":"old"}}"#);
        fx.write(&logout_marker_path(&relocated), "");

        assert_eq!(resolve_auth_file_path_for(Region::Cn), relocated);
        assert_eq!(auth_candidates_for(Region::Cn), vec![relocated]);
    }

    /// 两边都没有 ⇒ 版本兜底：5.13.x 用新路径，5.12.x 用旧路径。
    #[test]
    fn resolve_falls_back_to_version_bootstrap() {
        let fx = AuthPathFixture::new("bootstrap");
        fx.write_version_file("last-launch.json", r#"{"version":"5.12.3","build":"abc"}"#);
        assert_eq!(
            resolve_auth_file_path_for(Region::Cn),
            fx.legacy(Region::Cn),
            "5.12.3 只认旧路径"
        );

        fx.write_version_file("last-launch.json", r#"{"version":"5.13.1","build":"abc"}"#);
        assert_eq!(
            resolve_auth_file_path_for(Region::Cn),
            fx.relocated(Region::Cn),
            "5.13.1 应落到新路径"
        );
    }

    /// `last-launch.json` 缺字段时退到 `startup-seed-version.json` 的 `appVersion`。
    #[test]
    fn resolve_uses_startup_seed_version_when_last_launch_missing() {
        let fx = AuthPathFixture::new("seed");
        fx.remove_version_file("last-launch.json");
        fx.write_version_file("startup-seed-version.json", r#"{"appVersion":"5.13.0"}"#);
        assert_eq!(
            resolve_auth_file_path_for(Region::Cn),
            fx.relocated(Region::Cn)
        );
    }

    /// 版本比较的边界：5.13.0 是迁移起点，5.12.x 一律不算。
    #[test]
    fn version_gate_recognises_5_13_0_boundary() {
        assert!(version_at_least("5.13.0", AUTH_RELOCATED_SINCE));
        assert!(version_at_least("5.13.1", AUTH_RELOCATED_SINCE));
        assert!(version_at_least("5.14.0", AUTH_RELOCATED_SINCE));
        assert!(version_at_least("6.0.0", AUTH_RELOCATED_SINCE));
        assert!(!version_at_least("5.12.3", AUTH_RELOCATED_SINCE));
        assert!(!version_at_least("5.9.3", AUTH_RELOCATED_SINCE));
        assert!(!version_at_least("", AUTH_RELOCATED_SINCE));
        assert!(!version_at_least("5.13", AUTH_RELOCATED_SINCE));
    }

    /// 三个取值入口必须给出同一个路径。
    ///
    /// ## 为什么必须持 `env_lock()`
    ///
    /// 断言的两侧各自**独立**读取进程级 `BUDDY_SWITCH_HOME`（`auth_file_path`、
    /// `auth_file_path_for`、`auth_candidates_for` 都是无参/重读型路径函数）。
    /// lib 单测在同一进程里并行跑，若有别的用例（`HomeOverrideGuard` 系列）
    /// 在这几次读取之间换掉该变量，就会出现「左侧真实 home、右侧临时 home」
    /// 的**假失败**（2026-09-24 实测踩到：新增用例改 home 后本用例开始红）。
    /// 修法是让本用例与所有改 home 的用例互斥，而不是给断言加容错。
    #[test]
    fn cn_auth_file_path_is_first_candidate() {
        let _lock = crate::modules::config::env_lock();
        assert_eq!(auth_file_path(), auth_file_path_for(Region::Cn));
        assert_eq!(
            auth_file_path_for(Region::Cn),
            auth_candidates_for(Region::Cn)[0]
        );
    }

    #[test]
    fn global_auth_path_uses_ai_filename() {
        // 隔离环境（两边都没有 5.13 目录/标记/版本文件）⇒ 两个 region 都走旧路径，
        // 目录相同、文件名不同。真实 home 上 CN 可能已迁到 `~/.workbuddy`，
        // 直接读会让这条断言与「迁没迁过」耦合。
        let fx = AuthPathFixture::new("global");
        let p = auth_file_path_for(Region::Global);
        assert!(
            p.to_string_lossy().ends_with("workbuddy-desktop-ai.info"),
            "国际版文件名应为 workbuddy-desktop-ai.info: {p:?}"
        );
        assert_eq!(
            auth_file_path_for(Region::Cn).parent(),
            p.parent(),
            "旧路径下两 region 同目录"
        );
        // 两个 region 共用同一个配置根，只有文件名不同。
        assert_eq!(
            fx.relocated(Region::Cn).parent(),
            fx.relocated(Region::Global).parent()
        );
    }

    #[test]
    fn ensure_region_matches_rejects_cross_region_credential() {
        let global_root = json!({"auth": {"domain": "www.workbuddy.ai"}});
        let err =
            ensure_region_matches(Region::Cn, &global_root).expect_err("国际版凭据不得用于 CN");
        assert_eq!(err.actual_domain, "www.workbuddy.ai");
        assert_eq!(err.actual_region, Region::Global);
        assert_eq!(err.expected_region, Region::Cn);
        assert_eq!(err.env_var, "WORKBUDDY_AUTH_FILE");
        assert_eq!(err.expected_file, "workbuddy-desktop.info");

        let cn_root = json!({"domain": "www.codebuddy.cn"});
        assert!(ensure_region_matches(Region::Cn, &cn_root).is_ok());
        assert!(ensure_region_matches(Region::Global, &cn_root).is_err());
    }

    #[test]
    fn import_from_auth_file_extracts_fields() {
        let root = json!({
            "account": {"uid": "u-1", "nickname": "小明", "email": "a@b.c"},
            "auth": {
                "accessToken": "AT-1",
                "refreshToken": "RT-1",
                "tokenType": "Bearer",
                "domain": "www.codebuddy.cn",
                "expiresAt": "1791912333558",
            },
            "domain": "www.codebuddy.cn",
        });
        // import_from_auth_file 从真实认证文件读取，此处直接测 parse_ts 与字段提取逻辑
        assert_eq!(parse_ts(root["auth"].get("expiresAt")), Some(1791912333558));
        assert_eq!(parse_ts(root["auth"].get("refreshToken")), None);
        assert_eq!(parse_ts(Some(&json!("1786728333"))), Some(1786728333));
    }

    #[test]
    fn import_without_email_does_not_synthesize_one() {
        let account = imported_account_from_root(json!({
            "account": {"uid": "u-1", "nickname": "同名用户"},
            "auth": {"accessToken": "test-token"}
        }))
        .expect("auth payload should import");

        assert_eq!(account["uid"], "u-1");
        assert_eq!(account["nickname"], "同名用户");
        assert!(account["email"].is_null());
    }

    // ── 加密信封（WorkBuddy 5.6）：导入与写回都必须**原样保留**凭据 ──────────

    /// ★ 信封 token 必须能被导入，否则「导入本机账号」在 5.6+ **恒失败**。
    ///
    /// 可证伪：把 `plain_text_or_envelope` 换回 `get_str`，本用例即红
    /// —— `access_token` 取不到 ⇒ `access_token.is_none()` ⇒ 函数返回 `None`。
    #[test]
    fn import_preserves_encrypted_envelope_credentials() {
        let envelope = json!({"$wbEncrypted": 1, "envelope": "eyJzdWl0ZSI6MSw="});
        let account = imported_account_from_root(json!({
            "account": {"uid": "u-1", "nickname": envelope.clone()},
            "auth": {
                "accessToken": envelope.clone(),
                "refreshToken": envelope.clone(),
                "tokenType": "Bearer",
                "domain": "www.codebuddy.cn",
            },
        }))
        .expect("信封凭据也必须能导入（否则 5.6+ 用户永远导不进账号）");

        assert_eq!(account["uid"], "u-1");
        // 凭据原样保留：我方解不开没关系，客户端用同一 keyblob 自己会解；丢掉才是错的。
        assert_eq!(account["access_token"], envelope);
        assert_eq!(account["refresh_token"], envelope);
        // 展示名同样原样保留（切换写回时由客户端解密，覆盖成空串等于把名字丢了）。
        assert_eq!(account["nickname"], envelope);
    }

    /// 对照：明文路径的历史回落链**逐字不变**。
    ///
    /// `root.nickname` 是空串时必须继续往下落到 `account.nickname`。
    /// 若把 `get_str` 整体换成不 trim、也不把空串当缺失的 `account::secret_value`，
    /// 这里会**停在一个空昵称上**（本次刻意不照抄参考实现的原因），故用本用例钉住。
    #[test]
    fn import_keeps_plaintext_fallback_chain_for_blank_nickname() {
        let account = imported_account_from_root(json!({
            "account": {"uid": "u-1", "nickname": "  小明  "},
            "auth": {"accessToken": "plain-token", "domain": "www.codebuddy.cn"},
            "nickname": "",
        }))
        .expect("plaintext payload should import");

        // 空串视为缺失 ⇒ 落到 `account.nickname`；明文仍走 trim。
        assert_eq!(account["nickname"], "小明");
        assert_eq!(account["access_token"], "plain-token");
    }

    /// ★ issue #335：导入拿到的这一代凭据必须带 `refreshedAt`。
    ///
    /// 缺这个字段时 `refresh::recently_refreshed` 判 false，默认 keepalive_days=0
    /// 的无条件保活会把刚登录/刚导入的账号立刻再轮换一次 —— 同族客户端手里的旧代
    /// 随即作废并被整族吊销（刚登录就 401）。
    #[test]
    fn imported_account_stamps_refreshed_at() {
        let account = imported_account_from_root(json!({
            "account": {"uid": "u-1"},
            "auth": {
                "accessToken": "at",
                "refreshToken": "rt",
                "expiresAt": 1_800_000_000_000_i64,
            },
        }))
        .expect("payload should import");
        let refreshed = account
            .get("refreshedAt")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        assert!(
            refreshed > 0,
            "导入的新代必须带 refreshedAt，避免保活立即把它再轮换一次"
        );
    }

    /// ★ issue #335：轮换后回写客户端认证文件时，`refreshExpiresAt` 必须取账号库的
    /// 最新值（覆盖 `auth_raw` 里轮换前的旧值），`refreshExpiresIn` 按 refresh 生命周期算。
    ///
    /// 从客户端导入的账号 `auth_raw` 是四段根对象（`refreshExpiresAt` 在内层 `auth`），
    /// 旧实现取 `raw.refreshExpiresAt` 恒为 None ⇒ 退回 access 到期，且 `obj` 已含旧值
    /// 就永不更新 —— 客户端读到的是过期/错算的 refresh 生命周期。
    #[test]
    fn build_auth_obj_prefers_account_refresh_expiry_over_stale_auth_raw() {
        let now = now_ms();
        let fresh_exp = now + 20 * 24 * 3600 * 1000;
        let fresh_rt_exp = now + 40 * 24 * 3600 * 1000;
        let auth = build_auth_obj(&json!({
            "uid": "u-1",
            "access_token": "AT",
            "refresh_token": "RT",
            "expiresAt": fresh_exp,
            "refreshExpiresAt": fresh_rt_exp,
            "auth_raw": {
                "account": {"uid": "u-1"},
                "auth": {
                    "accessToken": "OLD-AT",
                    "refreshToken": "OLD-RT",
                    "expiresAt": now - 1000,
                    "refreshExpiresAt": now - 2000,
                },
            },
        }));
        assert_eq!(auth["expiresAt"].as_i64(), Some(fresh_exp));
        assert_eq!(
            auth["refreshExpiresAt"].as_i64(),
            Some(fresh_rt_exp),
            "轮换后的 refreshExpiresAt 必须覆盖 auth_raw 里的旧值"
        );
        let refresh_in = auth["refreshExpiresIn"].as_i64().unwrap_or(0);
        assert!(
            refresh_in > 39 * 24 * 3600,
            "refreshExpiresIn 应按 refresh 到期算，而不是 access 生命周期: {refresh_in}"
        );
    }

    /// ★ 切换写回：信封 token 必须**原样写回**，绝不能被抹成空串。
    ///
    /// 可证伪：把 `build_auth_obj` 换回 `get_str(..).unwrap_or_default()`，
    /// 前两条断言即红（写回的是 `""`，等于静默毁掉客户端登录态）。
    #[test]
    fn build_auth_obj_preserves_envelope_token_instead_of_blanking_it() {
        let envelope = json!({"$wbEncrypted": 1, "envelope": "blob"});
        let auth = build_auth_obj(&json!({
            "uid": "u-1",
            "access_token": envelope.clone(),
            "refresh_token": envelope.clone(),
            "token_type": "Bearer",
        }));
        assert_eq!(auth["accessToken"], envelope);
        assert_eq!(auth["refreshToken"], envelope);

        // 阳性对照：明文仍按明文写。
        let auth = build_auth_obj(&json!({"access_token": "AT", "refresh_token": "RT"}));
        assert_eq!(auth["accessToken"], "AT");
        assert_eq!(auth["refreshToken"], "RT");

        // 两者都没有 ⇒ 空串（历史行为；客户端会自行 refresh 重新加密）。
        let auth = build_auth_obj(&json!({"uid": "u-1"}));
        assert_eq!(auth["accessToken"], "");
    }

    /// ★ 端到端：把信封账号切进认证文件后，读回来**仍是信封**（不是空串）。
    ///
    /// 同时钉住「写后校验」那一处的**同源**问题：用 `as_str()` 比较时，写入侧与
    /// 期望侧的信封都会被折成 `""` ⇒ 两侧都空 ⇒ 校验**恒真** ⇒ 给「token 已被写坏」
    /// 盖章放行。这里直接断言文件里的值与账号里的值是**同一个 JSON 值**。
    #[test]
    fn write_back_keeps_envelope_token_in_auth_file() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-envelope-writeback-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("create dir");
        let guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        let envelope = json!({"$wbEncrypted": 1, "envelope": "blob"});
        let acc = json!({
            "id": "a-1",
            "uid": "u-1",
            "nickname": "小明",
            "domain": "www.codebuddy.cn",
            "access_token": envelope.clone(),
            "refresh_token": envelope.clone(),
        });

        write_account_to_auth_file_for(Region::Cn, &acc).expect("信封 token 也必须能写入");
        let written = read_auth_file_for(Region::Cn).expect("写回后必须能读回");
        assert_eq!(written["auth"]["accessToken"], envelope);
        assert_eq!(written["auth"]["refreshToken"], envelope);
        assert_eq!(written["auth"]["accessToken"], acc["access_token"]);

        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// ★ 风控隔离：切换账号时，官方认证文件里**只能出现当前账号**。
    ///
    /// 旧实现会把 `allAccounts` / `accounts` 原样保留并追加目标账号，于是官方客户端
    /// 同时看到多个账号 —— 这是最直接的账号关联面。账号库仍由本应用保管全部账号，
    /// 但交给官方客户端的那份文件必须是「单账号快照」。
    ///
    /// 可证伪：把写入侧改回合并旧 `allAccounts`，本用例第一条断言立即变红。
    #[test]
    fn write_back_exposes_only_the_current_account() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-auth-isolation-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("create dir");
        let guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        let old = json!({
            "uid": "u-old",
            "nickname": "旧账号",
            "domain": "www.codebuddy.cn",
        });
        let seed = json!({
            "account": old.clone(),
            "auth": {
                "accessToken": "old-at",
                "refreshToken": "old-rt",
                "domain": "www.codebuddy.cn",
            },
            "accounts": [old.clone()],
            "allAccounts": [old],
        });
        let path = auth_file_path_for(Region::Cn);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("create auth dir");
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&seed).expect("serialize seed"),
        )
        .expect("seed auth file");

        let target = json!({
            "id": "a-target",
            "uid": "u-target",
            "nickname": "目标账号",
            "domain": "www.codebuddy.cn",
            "access_token": "target-at",
            "refresh_token": "target-rt",
        });
        write_account_to_auth_file_for(Region::Cn, &target).expect("写入目标账号");

        let written = read_auth_file_for(Region::Cn).expect("写回后必须能读回");
        for key in ["accounts", "allAccounts"] {
            let list = written[key].as_array().expect("账号列表必须是数组");
            assert_eq!(list.len(), 1, "{key} 必须只含当前账号");
            assert_eq!(list[0]["uid"], "u-target", "{key} 必须指向目标账号");
            assert!(
                list.iter().all(|account| account["uid"] != "u-old"),
                "{key} 不得泄漏旧账号"
            );
        }
        assert_eq!(written["account"]["uid"], "u-target");

        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// ★ 真机用例（**默认忽略**，需本机装有客户端且当前登录态是信封）：
    /// 「从本机导入」必须**直接产出明文凭据**，而不是把信封原样存进账号库。
    ///
    /// ```bash
    /// cargo test -p buddy-switch-core --lib -- --ignored import_unlocks_envelope_credentials
    /// ```
    ///
    /// 这是用户看得见的那条链路的收口：导入之后签到 / 积分 / Token 统计应当立刻可用。
    /// 可证伪：把 `import_from_auth_file_for` 里的解锁那几行去掉 ⇒ `access_token`
    /// 变回对象，`as_str()` 为 `None`，第一条断言直接红。
    #[test]
    #[ignore = "需本机安装 WorkBuddy 客户端"]
    fn import_unlocks_envelope_credentials() {
        // ⚠️ 认证文件路径也是 `home_dir()` 派生的（见 `auth_candidates_for`）⇒
        // 隔离 home 之后就读不到真实文件了。所以先取真实内容，再把它**按生产路径**
        // 落到临时 home 里 —— 既确定，又不依赖用户当前登录态，也不写用户的文件。
        let raw_text = auth_candidates_for(Region::Cn)
            .into_iter()
            .find_map(|p| std::fs::read_to_string(p).ok())
            .expect("应能读到本机认证文件");
        let raw: Value = serde_json::from_str(&raw_text).expect("认证文件应是 JSON");
        if !crate::modules::account::is_envelope(&raw["auth"], "accessToken") {
            panic!("本机当前登录态不是信封，无法验证这条链路");
        }

        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-import-unlock-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("create dir");
        let guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        let seeded = auth_candidates_for(Region::Cn)
            .into_iter()
            .next()
            .expect("至少有一个候选路径");
        std::fs::create_dir_all(seeded.parent().expect("parent")).expect("create auth dir");
        std::fs::write(&seeded, &raw_text).expect("seed auth file");
        // 临时 home 里没有 exe 缓存 ⇒ 显式种进去（走注册表/盘符扫描是另一条链路）。
        let exe = crate::modules::at_rest::client_executable_for(Region::Cn);
        crate::modules::config::save_workbuddy_exe_cache_for(Region::Cn, &exe).expect("cache exe");

        // ★ 走**用户点的那条入口**（`import_local_for` = 导入 + 落盘），
        // 而不是只测中间函数：这样连「存进账号库的那份也是明文」一起钉住。
        crate::modules::account::import_local_for(Region::Cn).expect("导入应成功");

        let saved = crate::modules::account::load_accounts_for(Region::Cn);
        let saved = saved.first().expect("导入后账号库应有一条");
        let token = saved["access_token"]
            .as_str()
            .expect("导入后 access_token 应是明文字符串，而不是信封对象");
        assert!(
            token.starts_with("eyJ"),
            "应是 JWT：{}",
            &token[..token.len().min(16)]
        );
        assert!(
            saved["refresh_token"]
                .as_str()
                .is_some_and(|v| v.starts_with("eyJ")),
            "refresh_token 也应解锁：{}",
            saved["refresh_token"]
        );
        assert!(
            saved["nickname"].as_str().is_some_and(|n| !n.is_empty()),
            "nickname 也应解锁：{}",
            saved["nickname"]
        );

        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// ★ 回归 #264：写入认证文件成功后，自动清理客户端留下的 `.logged-out` 标记。
    #[test]
    fn write_back_retires_logout_marker() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-logout-marker-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("create dir");
        let guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        let path = auth_file_path_for(Region::Cn);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("create auth dir");
        let marker = logout_marker_path(&path);
        std::fs::write(&marker, "00000000-0000-0000-0000-000000000000").expect("seed marker");
        assert!(marker.exists(), "前置登出标记应存在");

        let acc = json!({
            "id": "a-1",
            "uid": "u-1",
            "nickname": "小明",
            "domain": "www.codebuddy.cn",
            "access_token": "target-at",
            "refresh_token": "target-rt",
        });
        write_account_to_auth_file_for(Region::Cn, &acc).expect("写入认证文件应成功");
        assert!(!marker.exists(), "写回认证文件后必须清理 .logged-out 标记");

        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// ★ 回归 #264：`.logged-out` 清理失败（例如遇到目录或权限问题）不得阻塞写入成功。
    #[test]
    fn write_back_ignores_logout_marker_removal_error() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-logout-marker-err-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("create dir");
        let guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        let path = auth_file_path_for(Region::Cn);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("create auth dir");
        // 将标记路径建为目录，使 remove_file 在各平台均返回非 NotFound 错误。
        let marker = logout_marker_path(&path);
        std::fs::create_dir_all(&marker).expect("seed dir as marker");

        let acc = json!({
            "id": "a-1",
            "uid": "u-1",
            "nickname": "小明",
            "domain": "www.codebuddy.cn",
            "access_token": "target-at",
            "refresh_token": "target-rt",
        });
        write_account_to_auth_file_for(Region::Cn, &acc)
            .expect("标记清理失败时不得阻塞认证文件写入");
        assert!(read_auth_file_for(Region::Cn).is_some());

        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
