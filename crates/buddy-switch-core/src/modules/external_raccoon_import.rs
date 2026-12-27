//! 从本机商汤小浣熊桌面客户端**只读**导入登录态。
//!
//! ## 登录态位置（协议事实，来自对 `@raccoon/office-desktop` app.asar 的实测）
//!
//! 小浣熊桌面客户端（Electron，`@raccoon/office-desktop`）把登录态同步给内置的
//! box-agent 运行时，落盘为**明文 JSON**：
//!
//! - `BOX_AGENT_CONFIG_DIR` 环境变量指定的目录，默认
//!   `resolveBoxAgentHome(homedir())/config/auth.json`；
//! - 客户端在 Windows 上把 home 定为 `%USERPROFILE%\.office-raccoon`
//!   （agent 目录即其下的 `agent/config/auth.json`）；
//! - 键名兼容 `access_token` / `token` / `auth_token`，另有 `refresh_token`、
//!   `office_identity`、`office_org_name`、`office_org_role`
//!   （与客户端 `boxAgentAuthFile.js` 的 `AUTH_FILE_KEYS` 一致）。
//!
//! 实测（2026-12-27，个人版 IAM 登录）：IAM 型 access token（`iss` 以 `/iam` 结尾）
//! 客户端**不落** `refresh_token`——续期靠客户端自身，本工具只负责读当前这一枚。
//!
//! ## 三条验收条件（与 Loomy 导入同纪律，缺一条都不做）
//!
//! 1. **永不写入**：文件属于客户端。本模块只读，不刷新、不回写、不删除。
//! 2. **永不打印令牌**：错误信息、日志、返回值里只出现路径与**原因**，
//!    token 只在「写进本仓账号库」那一刻出现。
//! 3. **缺失/损坏是正常状态**：返回 `imported:false` + 可读原因 + 看过的路径清单，
//!    而不是报错——用户没装客户端或未登录也是一种合法状态。
//!
//! ## 验证纪律（对齐豆包 issue #273）
//!
//! 落库前用 [`external_credits::probe_raccoon_credential`] 真打一次余额端点：
//! - 读得出 ⇒ 入库并带回 `remaining`；
//! - 明确被判「登录态已失效」⇒ **不入库**，给出可操作的原因；
//! - 网络 / 上游临时故障 ⇒ 仍然入库，但带 `warning`（不能因为断网挡用户）。
//!
//! 去重：`upsert_account_entry` 按**凭据相等** upsert——客户端切换账号会重写
//! auth.json，再点一次导入即得新账号，天然支持多账号池。
//!
//! @module

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::{external_credits, external_raccoon_login};

/// auth.json 里的 token 键名候选（与客户端 `AUTH_FILE_KEYS` 的读取兼容一致）。
const TOKEN_KEYS: [&str; 3] = ["access_token", "token", "auth_token"];

/// 本机可能存在的 auth.json 路径（按优先级）。只做 `stat`，不做全盘扫描。
pub fn candidates() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    // 1. 显式环境变量（客户端 `clientProfileEnvironment` 会同时设这两个）。
    if let Some(dir) = std::env::var_os("BOX_AGENT_CONFIG_DIR") {
        roots.push(PathBuf::from(dir));
    }
    if let Some(home) = std::env::var_os("BOX_AGENT_HOME") {
        roots.push(PathBuf::from(home).join("config"));
    }
    // 2. box-agent 默认 home。
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join(".box-agent").join("config"));
        // 3. 小浣熊客户端自己的 profile 根（Windows 实测 `.office-raccoon`；
        //    其它平台为 `office-raccoon`，agent 目录在其下）。
        #[cfg(target_os = "windows")]
        roots.push(home.join(".office-raccoon").join("agent").join("config"));
        #[cfg(not(target_os = "windows"))]
        roots.push(home.join(".office-raccoon").join("agent").join("config"));
        #[cfg(not(target_os = "windows"))]
        roots.push(home.join("office-raccoon").join("agent").join("config"));
    }
    let mut seen = std::collections::HashSet::new();
    roots
        .into_iter()
        .map(|root| root.join("auth.json"))
        .filter(|path| seen.insert(path.clone()))
        .collect()
}

/// 从候选来源里找到并导入第一份可用登录态。
///
/// 返回 `{ imported, accountId?, name?, path?, problem?, candidates, remaining?, warning? }`——
/// 「没装客户端 / 未登录」是 `imported:false`，不是错误。
pub async fn import_verified() -> Value {
    let candidates = candidates();
    let probed: Vec<String> = candidates
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    let mut first_problem: Option<String> = None;
    for path in &candidates {
        if !path.is_file() {
            continue;
        }
        let parsed = match read_auth_file(path) {
            Ok(parsed) => parsed,
            Err(problem) => {
                // 文件在但读不懂：记住第一个原因，继续试下一个候选。
                if first_problem.is_none() {
                    first_problem = Some(format!("{}：{problem}", path.display()));
                }
                continue;
            }
        };
        return store_import(path, &parsed, probed.clone()).await;
    }
    match first_problem {
        Some(problem) => json!({
            "imported": false,
            "problem": problem,
            "candidates": probed,
        }),
        None => json!({
            "imported": false,
            "problem": "没有找到小浣熊桌面客户端的登录态。请先打开商汤小浣熊客户端登录一次，或改用「网页登录授权」。",
            "candidates": probed,
        }),
    }
}

/// 解析后的登录态（token + 展示名材料）。
struct ParsedAuth {
    access: String,
    refresh: Option<String>,
    subject: Option<String>,
}

/// 读并校验 auth.json。校验门与网页登录换码一致（[`external_raccoon_login`]）：
/// IAM 型令牌必须 `iss/sub/exp` 合法；非 IAM 型必须带 refresh_token（否则是无法
/// 续期的半对凭据，拒收）。
fn read_auth_file(path: &Path) -> Result<ParsedAuth, String> {
    let text = std::fs::read_to_string(path).map_err(|error| format!("读取失败（{error}）"))?;
    parse_auth_content(&text)
}

/// 解析 auth.json 的内容（与 [`read_auth_file`] 共用；测试直接吃字符串）。
fn parse_auth_content(text: &str) -> Result<ParsedAuth, String> {
    let record: Value =
        serde_json::from_str(&text).map_err(|_| "auth.json 不是合法的 JSON".to_string())?;
    let access = TOKEN_KEYS
        .iter()
        .find_map(|key| text_field(record.get(*key)))
        .ok_or("auth.json 缺少可用的 access_token 字段")?
        .to_string();
    if access.len() > 16384 || access.chars().any(char::is_control) {
        return Err("auth.json 里的令牌形态异常".to_string());
    }
    let refresh = text_field(record.get("refresh_token")).map(str::to_string);
    let is_iam = external_raccoon_login::jwt_claims(&access)
        .and_then(|claims| {
            claims
                .get("iss")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .is_some_and(|issuer| {
            let bare = issuer
                .trim_start_matches("https://")
                .trim_start_matches("http://");
            bare.ends_with("/iam")
        });
    if is_iam {
        if !external_raccoon_login::iam_token_is_valid(&access) {
            return Err(
                "客户端登录态已过期或不属于有效 IAM 账号，请在小浣熊客户端里重新登录后重试"
                    .to_string(),
            );
        }
    } else if refresh.is_none() {
        return Err(
            "客户端登录态缺少 refresh_token（非 IAM 型凭据无法续期），请重新登录".to_string(),
        );
    }
    let subject = external_raccoon_login::jwt_subject(&access);
    Ok(ParsedAuth {
        access,
        refresh,
        subject,
    })
}

fn text_field(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

/// 展示名：优先 JWT `sub`（`pu-...` 用户 ID，客户端切账号后名字随之更新），
/// 读不到回落固定名。
fn label_for(parsed: &ParsedAuth) -> String {
    match &parsed.subject {
        Some(subject) => format!("小浣熊 {subject}"),
        None => "小浣熊（本机客户端）".to_string(),
    }
}

/// 落库前真打一次余额端点（见模块头「验证纪律」）。
async fn store_import(path: &Path, parsed: &ParsedAuth, probed: Vec<String>) -> Value {
    let placeholder = label_for(parsed);
    match external_credits::probe_raccoon_credential(&parsed.access).await {
        Ok(remaining) => {
            let name = external_credits::fetch_raccoon_account_name(&parsed.access)
                .await
                .unwrap_or(placeholder);
            store(parsed, &name, path, Some(remaining), None)
        }
        Err(error) if external_credits::is_credential_rejected(&error) => json!({
            "imported": false,
            "problem": "从小浣熊客户端读到的登录态已失效。请在客户端里确认登录的是要用的账号（必要时退出重登），再点一次「从客户端导入」。",
            "path": path.display().to_string(),
            "candidates": probed,
        }),
        Err(error) => store(
            parsed,
            &placeholder,
            path,
            None,
            Some(format!("已导入，但暂时无法验证余额：{error}")),
        ),
    }
}

/// 写入账号库并组装返回值（同凭据 upsert，重复导入不会多出一条）。
fn store(
    parsed: &ParsedAuth,
    name: &str,
    path: &Path,
    remaining: Option<f64>,
    warning: Option<String>,
) -> Value {
    match external_credits::upsert_raccoon_import_entry(
        name,
        &parsed.access,
        parsed.refresh.as_deref().unwrap_or_default(),
    ) {
        Ok((id, created, stored_name)) => json!({
            "imported": true,
            "accountId": id,
            "name": stored_name,
            "created": created,
            "remaining": remaining,
            "warning": warning,
            "path": path.display().to_string(),
        }),
        Err(problem) => json!({
            "imported": false,
            "problem": format!("找到登录态但写入账号库失败：{problem}"),
            "path": path.display().to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unsigned_jwt(claims: Value) -> String {
        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        use base64::Engine as _;
        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"none","typ":"JWT"}"#);
        let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
        format!("{header}.{payload}.sig")
    }

    fn iam_token(expiry: i64, subject: &str) -> String {
        unsigned_jwt(json!({
            "iss": "xiaohuanxiong.com/iam",
            "sub": subject,
            "exp": expiry,
            "iat": expiry - 3600,
        }))
    }

    #[test]
    fn parses_iam_auth_file_without_refresh() {
        let now = chrono::Utc::now().timestamp();
        let token = iam_token(now + 3600, "pu-01a2b535-test");
        let parsed = read_auth_file_content(
            &json!({
                "access_token": token,
                "office_identity": "personal",
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(parsed.access, token);
        assert_eq!(parsed.refresh, None);
        assert_eq!(parsed.subject.as_deref(), Some("pu-01a2b535-test"));
        assert_eq!(label_for(&parsed), "小浣熊 pu-01a2b535-test");
    }

    #[test]
    fn profile_failure_still_stores_with_temporary_name() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-raccoon-import-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&home).expect("create isolated home");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);
        let parsed = ParsedAuth {
            access: iam_token(chrono::Utc::now().timestamp() + 3600, "pu-offline"),
            refresh: None,
            subject: Some("pu-offline".into()),
        };
        let result = store(
            &parsed,
            &label_for(&parsed),
            Path::new("auth.json"),
            None,
            Some("暂时无法验证余额".into()),
        );
        assert_eq!(result["imported"], true);
        assert_eq!(result["name"], "小浣熊 pu-offline");
        assert_eq!(result["warning"], "暂时无法验证余额");
    }

    #[test]
    fn token_key_aliases_are_accepted() {
        let now = chrono::Utc::now().timestamp();
        let token = iam_token(now + 3600, "pu-1");
        for key in TOKEN_KEYS {
            let parsed = read_auth_file_content(&json!({ key: token }).to_string()).unwrap();
            assert_eq!(parsed.access, token);
        }
    }

    #[test]
    fn expired_iam_token_is_rejected() {
        let now = chrono::Utc::now().timestamp();
        let error = match read_auth_file_content(
            &json!({
                "access_token": iam_token(now - 10, "pu-1"),
            })
            .to_string(),
        ) {
            Ok(_) => panic!("过期 IAM 令牌应被拒绝"),
            Err(error) => error,
        };
        assert!(error.contains("过期"), "错误应提到「过期」：{error}");
    }

    #[test]
    fn non_iam_token_without_refresh_is_rejected() {
        let token = unsigned_jwt(json!({ "sub": "u-1", "exp": 9_999_999_999_i64 }));
        let error = match read_auth_file_content(&json!({ "access_token": token }).to_string()) {
            Ok(_) => panic!("无 refresh 的非 IAM 令牌应被拒绝"),
            Err(error) => error,
        };
        assert!(
            error.contains("refresh_token"),
            "错误应提到「refresh_token」：{error}"
        );
    }

    #[test]
    fn missing_token_or_bad_json_is_rejected() {
        for text in ["not json", "[]", "{}", r#"{"access_token":"  "}"#] {
            assert!(read_auth_file_content(text).is_err(), "应拒绝：{text}");
        }
    }

    #[test]
    fn candidates_are_absolute_auth_json_paths() {
        for path in candidates() {
            assert!(path.is_absolute(), "候选必须是绝对路径：{}", path.display());
            assert_eq!(path.file_name().and_then(|n| n.to_str()), Some("auth.json"));
        }
    }

    /// 测试入口：与生产路径同一解析函数。
    fn read_auth_file_content(text: &str) -> Result<ParsedAuth, String> {
        parse_auth_content(text)
    }
}
