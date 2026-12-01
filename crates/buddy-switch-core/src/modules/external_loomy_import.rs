//! 从本机 Loomy（讯飞办公助手）桌面客户端**只读**导入登录态。
//!
//! ## 为什么需要它
//!
//! Loomy 没有可复用的网页授权页：它的登录态只存在于桌面客户端写下的
//! `auth-session.json`（`{session, userid, phone, updatedAt}`）。此前用户只能手工
//! 打开这个文件、把 `session` 复制出来、再粘进本仓——一条完全没必要的手工链路。
//!
//! ## 三条验收条件（照参考实现的纪律，缺一条都不做）
//!
//! 1. **永不写入**：文件属于客户端。本模块只读，不刷新、不回写、不删除。
//! 2. **永不打印令牌**：错误信息、日志、返回值里只出现路径与**原因**，
//!    `session` 只在「写进本仓账号库」那一刻出现。
//! 3. **缺失/损坏是正常状态**：返回 `imported:false` + 可读原因 + 看过的路径清单，
//!    而不是报错——用户没装客户端也是一种合法状态。
//!
//! 路径候选照参考实现的实测表（macOS 已验证；Windows 的 Electron `userData`
//! 目录名随产品名变化，所以列了多个候选）。只做 `stat`，不做全盘扫描。
//!
//! @module

use std::path::PathBuf;

use serde_json::{json, Value};

use super::external_credits;

const FILE_NAME: &str = "auth-session.json";

/// 本机可能存在的 Loomy 登录态文件（按优先级）。
pub fn candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let home = dirs::home_dir();
    #[cfg(target_os = "macos")]
    if let Some(home) = &home {
        for product in ["loomy", "Loomy"] {
            paths.push(
                home.join("Library")
                    .join("Application Support")
                    .join(product)
                    .join(FILE_NAME),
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
            paths.push(appdata.join(product).join(FILE_NAME));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|home| home.join(".config")));
        if let Some(config) = config {
            for product in ["loomy", "Loomy"] {
                paths.push(config.join(product).join(FILE_NAME));
            }
        }
    }
    if let Some(home) = &home {
        paths.push(home.join(".loomy").join(FILE_NAME));
    }
    paths
}

#[cfg(target_os = "windows")]
fn windows_app_data(home: &Option<PathBuf>) -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| {
        home.as_ref()
            .map(|home| home.join("AppData").join("Roaming"))
    })
}

/// 从候选路径里找到并导入第一份可用登录态。
///
/// 返回 `{ imported, accountId?, name?, path?, problem?, candidates }`——
/// 「没装客户端」是 `imported:false`，不是错误。
pub fn import() -> Value {
    let candidates = candidates();
    let probed: Vec<String> = candidates
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    for path in &candidates {
        if !path.is_file() {
            continue;
        }
        match import_from_path(path) {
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
                // 文件在但读不懂：如实说明（不含任何凭据片段），继续试下一个候选。
                return json!({
                    "imported": false,
                    "problem": format!("{}：{problem}", path.display()),
                    "path": path.display().to_string(),
                    "candidates": probed,
                });
            }
        }
    }
    json!({
        "imported": false,
        "problem": "没有找到 Loomy 桌面客户端的登录态。请先打开 Loomy 客户端登录一次，或手动粘贴 session。",
        "candidates": probed,
    })
}

struct ParsedSession {
    session: String,
    label: String,
}

/// 解析 `auth-session.json`。只认 `session`（bearer 凭据）；`phone` / `userid`
/// 仅用于给账号起个能认出来的名字。
fn import_from_path(path: &std::path::Path) -> Result<ParsedSession, String> {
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
    fn candidates_are_absolute_and_named_auth_session() {
        for path in candidates() {
            assert!(path.is_absolute(), "候选必须是绝对路径：{}", path.display());
            assert_eq!(
                path.file_name().and_then(|name| name.to_str()),
                Some(FILE_NAME)
            );
        }
    }

    #[test]
    fn import_reports_missing_install_as_a_plain_state() {
        // 走到 `import()` 的「没找到」分支：不 panic、给出可读原因与候选清单。
        let value = import();
        if value.get("imported").and_then(Value::as_bool) != Some(true) {
            assert!(value.get("problem").and_then(Value::as_str).is_some());
            assert!(value
                .get("candidates")
                .and_then(Value::as_array)
                .is_some_and(|list| !list.is_empty()));
        }
    }
}
