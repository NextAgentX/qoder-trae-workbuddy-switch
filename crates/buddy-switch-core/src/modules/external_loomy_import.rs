//! 从本机 Loomy（讯飞办公助手）桌面客户端**只读**导入登录态。
//!
//! ## 两代客户端的登录态位置
//!
//! - **旧版（v1）**：`auth-session.json`（`{session, userid, phone, updatedAt}`）。
//! - **现行 v2（`loomy-desktop-v2` 2.x）**：不再写 `auth-session.json`。模型服务
//!   登录态缓存在 `<userData>/Cache/official-models/session.enc`，是 Electron
//!   `safeStorage` 加密的 JSON（`v10` 布局，macOS 钥匙串服务 `Loomy Safe Storage`）：
//!   `{version, account:{userId, serviceUrl}, value:{userId, session, baseUrl, expiresAt}}`。
//!   解密出的 `session` 与客户端 `loomy-release.json` 的 `modelBaseUrl`
//!   （`https://loomyad.xunfei.cn/api/v1`）配套，正是本仓网关使用的凭据族。
//!
//! ## 三条验收条件（照参考实现的纪律，缺一条都不做）
//!
//! 1. **永不写入**：文件属于客户端。本模块只读，不刷新、不回写、不删除。
//! 2. **永不打印令牌**：错误信息、日志、返回值里只出现路径与**原因**，
//!    `session` 只在「写进本仓账号库」那一刻出现。
//! 3. **缺失/损坏是正常状态**：返回 `imported:false` + 可读原因 + 看过的路径清单，
//!    而不是报错——用户没装客户端也是一种合法状态。
//!
//! 路径候选：`~/.loomy`（v2 实测 userData）与各平台 Electron 默认 userData 目录；
//! v1 的 `auth-session.json` 与 v2 的加密缓存都会探测。只做 `stat`，不做全盘扫描。
//!
//! @module

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::{external_credits, vscode_cn_inject};

const LEGACY_FILE_NAME: &str = "auth-session.json";
/// v2 的凭据缓存。macOS 实测目录名是 `Cache`；Linux 文件系统大小写敏感，两个都探。
const V2_SESSION_RELATIVE: [&str; 2] = [
    "Cache/official-models/session.enc",
    "cache/official-models/session.enc",
];
const V2_PROFILE_RELATIVE: [&str; 2] = ["Cache/auth/profile.json", "cache/auth/profile.json"];
/// v2 客户端 `loomy-release.json` 的 `modelBaseUrl` 主机；凭据只对这一族服务有效。
const LOOMY_MODEL_HOST: &str = "loomyad.xunfei.cn";

/// 本机可能存在的 Loomy 数据目录（按优先级）。
pub fn data_roots() -> Vec<PathBuf> {
    let home = dirs::home_dir();
    let mut roots = Vec::new();
    if let Some(home) = &home {
        roots.push(home.join(".loomy"));
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = &home {
        for product in ["loomy", "Loomy"] {
            roots.push(
                home.join("Library")
                    .join("Application Support")
                    .join(product),
            );
        }
    }
    #[cfg(target_os = "windows")]
    if let Some(appdata) = windows_app_data(&home) {
        for product in [
            "loomy",
            "Loomy",
            "iFlytek\\loomy",
            "iFlytek\\Loomy",
            "讯飞办公助手",
            "iflytek-loomy",
        ] {
            roots.push(appdata.join(product));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|home| home.join(".config")));
        if let Some(config) = config {
            for product in ["loomy", "Loomy"] {
                roots.push(config.join(product));
            }
        }
    }
    roots
}

#[cfg(target_os = "windows")]
fn windows_app_data(home: &Option<PathBuf>) -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| {
        home.as_ref()
            .map(|home| home.join("AppData").join("Roaming"))
    })
}

/// 一个可探测的登录态来源。
#[derive(Debug)]
enum Source {
    /// v2：Electron `safeStorage` 加密的凭据缓存。
    V2 { root: PathBuf, file: PathBuf },
    /// v1：明文 `auth-session.json`。
    Legacy { file: PathBuf },
}

impl Source {
    fn path(&self) -> &Path {
        match self {
            Source::V2 { file, .. } | Source::Legacy { file } => file,
        }
    }
}

fn sources() -> Vec<Source> {
    let roots = data_roots();
    let mut sources = Vec::new();
    // v2 优先：装了现行客户端时它才是新鲜的那份登录态。
    for root in &roots {
        for relative in V2_SESSION_RELATIVE {
            sources.push(Source::V2 {
                root: root.clone(),
                file: root.join(relative),
            });
        }
    }
    for root in &roots {
        sources.push(Source::Legacy {
            file: root.join(LEGACY_FILE_NAME),
        });
    }
    sources
}

/// 所有探测过的文件路径（用于「没找到」时如实告诉用户看过了哪些位置）。
pub fn candidates() -> Vec<PathBuf> {
    sources()
        .iter()
        .map(|source| source.path().to_path_buf())
        .collect()
}

/// 从候选来源里找到并导入第一份可用登录态。
///
/// 返回 `{ imported, accountId?, name?, path?, problem?, candidates }`——
/// 「没装客户端」是 `imported:false`，不是错误。
pub fn import() -> Value {
    import_sources(&sources())
}

fn import_sources(sources: &[Source]) -> Value {
    let probed: Vec<String> = sources
        .iter()
        .map(|source| source.path().display().to_string())
        .collect();
    let mut first_problem: Option<String> = None;
    for source in sources {
        let path = source.path();
        if !path.is_file() {
            continue;
        }
        let parsed = match source {
            Source::V2 { root, file } => import_from_v2(file, root),
            Source::Legacy { file } => import_from_legacy(file),
        };
        match parsed {
            Ok(parsed) => {
                return match external_credits::add_account(
                    "loomy",
                    &parsed.label,
                    &parsed.session,
                    None,
                ) {
                    Ok(value) => json!({
                        "imported": true,
                        "accountId": value.get("id").cloned().unwrap_or(Value::Null),
                        "name": parsed.label,
                        "path": path.display().to_string(),
                    }),
                    Err(problem) => json!({
                        "imported": false,
                        "problem": format!("找到登录态但写入账号库失败：{problem}"),
                        "path": path.display().to_string(),
                        "candidates": probed,
                    }),
                };
            }
            Err(problem) => {
                // 来源在但读不懂：记住第一个原因，继续试下一个来源（v2 坏了还有 v1）。
                if first_problem.is_none() {
                    first_problem = Some(format!("{}：{problem}", path.display()));
                }
            }
        }
    }
    match first_problem {
        Some(problem) => json!({
            "imported": false,
            "problem": problem,
            "candidates": probed,
        }),
        None => json!({
            "imported": false,
            "problem": "没有找到 Loomy 桌面客户端的登录态。请先打开 Loomy 客户端登录一次，或手动粘贴 session。",
            "candidates": probed,
        }),
    }
}

struct ParsedSession {
    session: String,
    label: String,
}

/// v2：解密 `session.enc` 并取出 `loomyad` 模型服务凭据。
fn import_from_v2(file: &Path, root: &Path) -> Result<ParsedSession, String> {
    let bytes = std::fs::read(file).map_err(|error| format!("读取失败（{error}）"))?;
    let plaintext = vscode_cn_inject::decrypt_electron_safe_storage(
        &bytes,
        root,
        "Loomy 桌面客户端",
        "Loomy Safe Storage",
        &["loomy", "Loomy"],
    )
    .map_err(|error| format!("解密失败：{error}"))?;
    let text = String::from_utf8(plaintext).map_err(|_| "解密结果不是 UTF-8".to_string())?;
    let profile = read_profile(root);
    parse_official_model_credential(
        &text,
        profile.as_deref(),
        chrono::Utc::now().timestamp_millis(),
    )
}

/// v2 的账号档案（`profile.json`）只用于给账号起名：里面的掩码手机号不是凭据。
fn read_profile(root: &Path) -> Option<String> {
    for relative in V2_PROFILE_RELATIVE {
        if let Ok(text) = std::fs::read_to_string(root.join(relative)) {
            return Some(text);
        }
    }
    None
}

/// 解析 v2 的 `session.enc` 明文（`{version, account, value}`）。
///
/// 只认 `value.session`（bearer 凭据）；`account.userId` 与 `value.userId` 必须一致，
/// `value.baseUrl` 必须是本仓使用的 Loomy 模型服务地址，`value.expiresAt` 必须未过期。
fn parse_official_model_credential(
    text: &str,
    profile_text: Option<&str>,
    now_ms: i64,
) -> Result<ParsedSession, String> {
    let record: Value =
        serde_json::from_str(text).map_err(|_| "解密结果不是合法的 JSON".to_string())?;
    match record.get("version").and_then(Value::as_u64) {
        Some(2) => {}
        Some(other) => return Err(format!("客户端登录态缓存版本为 {other}，本应用尚未适配")),
        None => return Err("客户端登录态缓存缺少 version 字段".to_string()),
    }
    let account_user_id = text_field(record.pointer("/account/userId"));
    let credential = record.get("value").ok_or("登录态缓存缺少 value 字段")?;
    let value_user_id = text_field(credential.get("userId"));
    if let (Some(account_user_id), Some(value_user_id)) = (account_user_id, value_user_id) {
        if account_user_id != value_user_id {
            return Err("登录态缓存里的账号信息不一致，请先在客户端重新登录一次".to_string());
        }
    }
    let user_id = value_user_id
        .or(account_user_id)
        .ok_or("登录态缺少 userId 字段")?;
    let session = text_field(credential.get("session"))
        .filter(|session| session.len() <= 16384 && !session.chars().any(char::is_control))
        .ok_or("登录态缺少可用的 session 字段")?;
    let base_url = credential
        .get("baseUrl")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !is_loomy_model_base(base_url) {
        return Err(format!(
            "登录态里的模型服务地址不是生产地址（{LOOMY_MODEL_HOST}），客户端版本可能已变化"
        ));
    }
    let expires_at = credential
        .get("expiresAt")
        .and_then(Value::as_i64)
        .ok_or("登录态缺少 expiresAt 字段")?;
    if expires_at <= now_ms + 30_000 {
        return Err(
            "Loomy 登录态已过期，请先打开 Loomy 客户端（会自动续期登录态）后重试".to_string(),
        );
    }
    Ok(ParsedSession {
        session: session.to_string(),
        label: label_for(user_id, profile_text),
    })
}

fn text_field(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

fn is_loomy_model_base(base_url: &str) -> bool {
    let Some(rest) = base_url.strip_prefix("https://") else {
        return false;
    };
    rest.split(['/', '?', '#'])
        .next()
        .is_some_and(|host| host.eq_ignore_ascii_case(LOOMY_MODEL_HOST))
}

/// 账号名优先用客户端档案里**同一账号**的掩码手机号，否则退回 userId。
fn label_for(user_id: &str, profile_text: Option<&str>) -> String {
    let profile: Option<Value> = profile_text.and_then(|text| serde_json::from_str(text).ok());
    let masked_phone = profile
        .as_ref()
        .and_then(|value| value.pointer("/identity/maskedPhone"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|phone| !phone.is_empty());
    let profile_user_id = profile
        .as_ref()
        .and_then(|value| value.pointer("/account/userId"))
        .and_then(Value::as_str)
        .map(str::trim);
    match masked_phone {
        Some(phone) if profile_user_id == Some(user_id) => format!("Loomy {phone}"),
        _ => format!("Loomy {user_id}"),
    }
}

/// v1：解析明文 `auth-session.json`。只认 `session`（bearer 凭据）；
/// `phone` / `userid` 仅用于给账号起个能认出来的名字。
fn import_from_legacy(path: &Path) -> Result<ParsedSession, String> {
    let text = std::fs::read_to_string(path).map_err(|error| format!("读取失败（{error}）"))?;
    parse_session_document(&text)
}

fn parse_session_document(text: &str) -> Result<ParsedSession, String> {
    let value: Value = serde_json::from_str(text).map_err(|_| "不是合法的 JSON".to_string())?;
    let session = value
        .get("session")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|session| !session.is_empty())
        .ok_or("缺少 session 字段")?;
    let phone = value
        .get("phone")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|phone| !phone.is_empty());
    let user_id = value
        .get("userid")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty());
    let label = match (phone, user_id) {
        (Some(phone), _) => format!("Loomy {phone}"),
        (None, Some(id)) => format!("Loomy {id}"),
        (None, None) => "Loomy 账号".to_string(),
    };
    Ok(ParsedSession {
        session: session.to_string(),
        label,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v2_record(session: &str, base_url: &str, expires_at: i64) -> String {
        json!({
            "version": 2,
            "account": { "userId": "u-1", "serviceUrl": "https://loomy.xunfei.cn" },
            "checkedAt": 1_700_000_000_000_i64,
            "value": {
                "userId": "u-1",
                "session": session,
                "baseUrl": base_url,
                "expiresAt": expires_at,
                "deviceId": "d-1"
            }
        })
        .to_string()
    }

    #[test]
    fn parses_v2_cached_credential() {
        let record = v2_record("session-1", "https://loomyad.xunfei.cn/api/v1", 100_000);
        let parsed = parse_official_model_credential(&record, None, 1_000).unwrap();
        assert_eq!(parsed.session, "session-1");
        assert_eq!(parsed.label, "Loomy u-1");
    }

    #[test]
    fn v2_label_prefers_the_matching_profile_phone() {
        let record = v2_record("session-1", "https://loomyad.xunfei.cn/api/v1", 100_000);
        let profile = r#"{"account":{"userId":"u-1"},"identity":{"maskedPhone":"138****0000"}}"#;
        let parsed = parse_official_model_credential(&record, Some(profile), 1_000).unwrap();
        assert_eq!(parsed.label, "Loomy 138****0000");
        // 档案属于另一个账号时不能用它的号码起名。
        let other = r#"{"account":{"userId":"u-2"},"identity":{"maskedPhone":"139****1111"}}"#;
        let parsed = parse_official_model_credential(&record, Some(other), 1_000).unwrap();
        assert_eq!(parsed.label, "Loomy u-1");
    }

    #[test]
    fn v2_rejects_unusable_credentials() {
        let now = 1_000;
        for (record, expected) in [
            (
                v2_record("s", "https://loomyad.xunfei.cn/api/v1", 1_000),
                "过期",
            ),
            (v2_record("s", "https://evil.example/api/v1", 2_000), "地址"),
            (
                v2_record("s", "http://loomyad.xunfei.cn/api/v1", 2_000),
                "地址",
            ),
            (
                v2_record("", "https://loomyad.xunfei.cn/api/v1", 2_000),
                "session",
            ),
            (
                v2_record("s", "https://loomyad.xunfei.cn/api/v1", 2_000)
                    .replace("\"version\":2", "\"version\":3"),
                "版本",
            ),
        ] {
            let error = match parse_official_model_credential(&record, None, now) {
                Ok(_) => panic!("应拒绝但解析成功"),
                Err(error) => error,
            };
            assert!(
                error.contains(expected),
                "错误应提到「{expected}」：{error}"
            );
        }
    }

    #[test]
    fn v2_rejects_mismatched_account_ids() {
        let record = json!({
            "version": 2,
            "account": { "userId": "u-1" },
            "value": {
                "userId": "u-2",
                "session": "s",
                "baseUrl": "https://loomyad.xunfei.cn/api/v1",
                "expiresAt": 9_999
            }
        })
        .to_string();
        assert!(parse_official_model_credential(&record, None, 1_000).is_err());
    }

    #[test]
    fn parses_minimal_document() {
        let parsed = parse_session_document(r#"{"session":"s-1"}"#).unwrap();
        assert_eq!(parsed.session, "s-1");
        assert_eq!(parsed.label, "Loomy 账号");
    }

    #[test]
    fn prefers_phone_then_user_id_for_the_label() {
        assert_eq!(
            parse_session_document(r#"{"session":"s","phone":"13800000000","userid":"u-1"}"#)
                .unwrap()
                .label,
            "Loomy 13800000000"
        );
        assert_eq!(
            parse_session_document(r#"{"session":"s","userid":"u-1"}"#)
                .unwrap()
                .label,
            "Loomy u-1"
        );
    }

    #[test]
    fn rejects_documents_without_a_usable_session() {
        for text in [
            r#"{"userid":"u-1"}"#,
            r#"{"session":""}"#,
            r#"{"session":"   "}"#,
            r#"{"session":123}"#,
            "not json",
            "[]",
        ] {
            assert!(parse_session_document(text).is_err(), "应拒绝：{text}");
        }
    }

    #[test]
    fn candidates_are_absolute_and_known_files() {
        for path in candidates() {
            assert!(path.is_absolute(), "候选必须是绝对路径：{}", path.display());
            let name = path.file_name().and_then(|name| name.to_str());
            assert!(
                matches!(name, Some(LEGACY_FILE_NAME) | Some("session.enc")),
                "未知候选文件名：{}",
                path.display()
            );
        }
    }

    #[test]
    fn import_reports_missing_install_as_a_plain_state() {
        // 走到「没找到」分支：不 panic、给出可读原因与候选清单，且不触碰真实数据目录。
        let root = std::env::temp_dir().join("buddy-switch-loomy-import-missing");
        let sources = vec![
            Source::V2 {
                root: root.clone(),
                file: root.join(V2_SESSION_RELATIVE[0]),
            },
            Source::Legacy {
                file: root.join(LEGACY_FILE_NAME),
            },
        ];
        let value = import_sources(&sources);
        assert_eq!(value.get("imported").and_then(Value::as_bool), Some(false));
        assert!(value.get("problem").and_then(Value::as_str).is_some());
        assert_eq!(
            value
                .get("candidates")
                .and_then(Value::as_array)
                .map(Vec::len),
            Some(2)
        );
    }

    #[test]
    #[ignore = "读取本机真实 Loomy v2 缓存（会触发钥匙串授权），仅真机验证时运行"]
    fn decrypts_the_real_loomy_cache_on_this_machine() {
        let source = sources()
            .into_iter()
            .find(|source| matches!(source, Source::V2 { file, .. } if file.is_file()));
        let Some(Source::V2 { root, file }) = source else {
            panic!("本机没有 v2 登录态缓存");
        };
        let parsed = import_from_v2(&file, &root).unwrap();
        assert!(!parsed.session.is_empty());
        assert!(parsed.label.starts_with("Loomy "));
    }
}
