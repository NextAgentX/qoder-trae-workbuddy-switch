//! 第三方积分账号的**导出 / 导入**（备份文件）与**登录页 URL** 规格。
//!
//! ## 为什么需要这一份
//!
//! 三个外部平台（豆包 / Loomy / 小浣熊）的凭据都只存在本机
//! `~/.buddy-switch/external_credit_accounts.json`。此前只有「添加」与「删除」，
//! 没有「导出」也没有「导入」——换机、重装、想把凭据挪到另一台机器，全靠手工
//! 复制粘贴（对豆包来说是一整段几十 KB 的 Cookie，对小浣熊来说是一枚 JWT）。
//!
//! ## 文件形状（与三个主平台**故意不同**）
//!
//! 主平台（WorkBuddy / Trae / Qoder）的导出文件是**裸 JSON 数组**（`[...]`），
//! 因为它们要和各家参考实现的既有备份文件互相导入。
//! 外部平台没有这类外部契约 ⇒ 用**带信封的 JSON 对象**：
//!
//! ```jsonc
//! {
//!   "kind": "buddy-switch-external-accounts",
//!   "formatVersion": 1,
//!   "appVersion": "…",
//!   "exportedAt": "…",
//!   "accounts": [
//!     { "provider": "doubao", "name": "…", "credential": "…", "refreshCredential": "…" }
//!   ]
//! }
//! ```
//!
//! 带 `kind` 的原因是**防误导入**：主平台的导出文件是裸数组，本文件是对象；
//! 两者形状不同 ⇒ 互相导入时立刻能被形状校验挡住，而不是「导进去一堆看不懂的条目」。
//!
//! ## ★ 凭据红线
//!
//! 导出文件**含凭据**（与主平台的 `accounts_export` 同语义：那也是「给自己 / 换机」
//! 的产物，不是「给他人」）。但：
//!
//! - 导入侧**只**接受 `kind` 匹配、且 `provider` 在白名单内的记录；
//! - 导入**不覆盖**同 provider + 同凭据的既有账号（避免重复条目）；
//! - 预览接口（[`preview_import`]）**不回显凭据**，只给名称与「是否带凭据」。
//!
//! @module

use serde_json::{json, Value};

use super::external_credits::{self, Account};

/// 备份文件类型标识；导入前先校验（防误导入任意 JSON）。
pub const BACKUP_KIND: &str = "buddy-switch-external-accounts";

/// 当前文件契约版本（**唯一兼容依据**，单调递增）。
pub const SUPPORTED_FORMAT_VERSION: u32 = 1;

/// 支持的 provider 白名单（**fail-closed**：不在表里的一律拒绝导入）。
///
/// 与 `external_credits::provider_label` 同源，但这里**自带一份**——
/// 因为导入侧必须在**读文件**这一步就挡住未知 provider，而不是等到写库时才报错
/// （那时可能已经改了一半）。
const SUPPORTED_PROVIDERS: [&str; 4] = ["doubao", "loomy", "raccoon", "minimax"];

/// 导出账号（可选：全部 / 指定 provider / 指定账号 id）。
///
/// 返回 `accounts` 数组，每项含**凭据**（这是「给自己 / 换机」的文件）。
///
/// `account_ids` 为空 ⇒ 导出该 provider（或全部平台）的**所有**账号；
/// 非空 ⇒ 只导出这些 id —— 前端的勾选列表按 id 传，不能靠「名字」去筛
/// （两个账号可能同名）。
pub fn export_accounts(provider: Option<&str>, account_ids: &[String]) -> Result<Value, String> {
    if let Some(provider) = provider {
        if !SUPPORTED_PROVIDERS.contains(&provider) {
            return Err("暂不支持该积分来源".into());
        }
    }
    let accounts = external_credits::export_records(provider, account_ids)?;
    Ok(json!({
        "kind": BACKUP_KIND,
        "formatVersion": SUPPORTED_FORMAT_VERSION,
        "appVersion": crate::modules::update::APP_VERSION,
        "exportedAt": chrono::Utc::now().to_rfc3339(),
        "accounts": accounts,
    }))
}

/// 导出账号到指定路径（桌面端保存对话框产物），返回写入路径与条数。
///
/// ## 为什么要有这条「写路径」入口
///
/// 导出文件**含凭据**。若由前端拿 JSON 再落盘，凭据就会**经过渲染层**
/// （可能被日志、错误上报、DevTools 看到）。这里让**后端直接写文件**，
/// 凭据从读库到落盘**全程不出 Rust 侧**。
pub fn export_accounts_to_path(
    provider: Option<&str>,
    account_ids: &[String],
    path: &str,
) -> Result<Value, String> {
    let backup = export_accounts(provider, account_ids)?;
    let text = serde_json::to_string_pretty(&backup)
        .map_err(|error| format!("序列化备份失败：{error}"))?;
    if let Some(parent) = std::path::Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|error| format!("创建目录失败：{error}"))?;
        }
    }
    std::fs::write(path, text).map_err(|error| format!("写入备份文件失败：{error}"))?;
    let count = backup
        .get("accounts")
        .and_then(Value::as_array)
        .map(|list| list.len())
        .unwrap_or(0);
    Ok(json!({ "path": path, "count": count }))
}

/// 解析导入文件文本：必须是带 `kind` 的对象，且 `accounts` 是数组。
///
/// 失败时给出**可定位**的错误文案（不是合法的 JSON / 不是对象 / kind 不对 /
/// 格式版本不认识 / accounts 不是数组）。
pub fn parse_backup(text: &str) -> Result<Vec<Value>, String> {
    if text.trim().is_empty() {
        return Err("文件内容为空".into());
    }
    let parsed: Value =
        serde_json::from_str(text).map_err(|error| format!("文件不是合法的 JSON：{error}"))?;
    let Some(object) = parsed.as_object() else {
        return Err("文件内容应为 JSON 对象（第三方积分账号备份）".into());
    };
    match object.get("kind").and_then(Value::as_str) {
        Some(BACKUP_KIND) => {}
        Some(other) => {
            return Err(format!(
                "这不是第三方积分账号备份文件（kind={other}）。本仓三个主平台的账号备份是另一种形状，请用对应的导入入口。"
            ))
        }
        None => return Err("文件缺少 kind 标识，无法确认是第三方积分账号备份".into()),
    }
    let version = object
        .get("formatVersion")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if version != SUPPORTED_FORMAT_VERSION as i64 {
        return Err(format!(
            "备份文件版本不受支持（{version}，本仓支持 {SUPPORTED_FORMAT_VERSION}）"
        ));
    }
    let Some(accounts) = object.get("accounts") else {
        return Err("备份文件缺少 accounts 字段".into());
    };
    let Some(list) = accounts.as_array() else {
        return Err("备份文件的 accounts 必须是数组".into());
    };
    for (index, item) in list.iter().enumerate() {
        if !item.is_object() {
            return Err(format!("备份文件第 {} 项不是对象", index + 1));
        }
    }
    Ok(list.clone())
}

/// 生成导入文件的脱敏预览（**不含凭据**）。
///
/// 前端用它渲染「这份文件里有哪几个账号、分别属于哪个平台」的清单，
/// 勾选后再真正导入。
pub fn preview_import(text: &str) -> Result<Value, String> {
    let list = parse_backup(text)?;
    let items: Vec<Value> = list
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let provider = item
                .get("provider")
                .and_then(Value::as_str)
                .unwrap_or_default();
            json!({
                "index": index,
                "provider": provider,
                // provider 未知时**如实**标记，不静默丢掉（丢弃会让用户以为
                // 「文件里没有这个账号」）。
                "supported": SUPPORTED_PROVIDERS.contains(&provider),
                "name": item.get("name").and_then(Value::as_str),
                "hasCredential": item
                    .get("credential")
                    .and_then(Value::as_str)
                    .map(|value| !value.trim().is_empty())
                    .unwrap_or(false),
                "hasRefreshCredential": item
                    .get("refreshCredential")
                    .and_then(Value::as_str)
                    .map(|value| !value.trim().is_empty())
                    .unwrap_or(false),
            })
        })
        .collect();
    Ok(json!({ "accounts": items, "total": list.len() }))
}

/// 导入结果计数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImportResult {
    /// 成功合入账号库的数量。
    pub imported: usize,
    /// 跳过的数量（provider 不支持 / 缺凭据 / 与既有账号重复）。
    pub skipped: usize,
    /// 其中覆盖了同 provider + 同凭据的既有账号的数量。
    pub overwritten: usize,
}

/// 导入选中的记录（按文件内索引）。
///
/// `indices` 为空 ⇒ **全部导入**（前端默认全选）。
///
/// ## 幂等判据
///
/// 同一 provider + 同一凭据 ⇒ 视为**同一条账号**：命中既有记录就**更新它的名称**
/// （不新增、不重复）。这不是「按 id 去重」——导入文件里的 id 是**导出时的本地 id**，
/// 换机后毫无意义，凭据才是真正的身份。
pub fn import_accounts(text: &str, indices: &[usize]) -> Result<Value, String> {
    let list = parse_backup(text)?;
    let selected: Vec<(usize, &Value)> = if indices.is_empty() {
        list.iter().enumerate().collect()
    } else {
        let mut picked = Vec::new();
        for index in indices {
            if let Some(item) = list.get(*index) {
                picked.push((*index, item));
            }
        }
        picked
    };
    let mut result = ImportResult::default();
    for (index, item) in selected {
        let provider = item
            .get("provider")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if !SUPPORTED_PROVIDERS.contains(&provider.as_str()) {
            result.skipped += 1;
            continue;
        }
        let credential = item
            .get("credential")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let refresh = item
            .get("refreshCredential")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if credential.trim().is_empty() && refresh.trim().is_empty() {
            result.skipped += 1;
            continue;
        }
        let name = item.get("name").and_then(Value::as_str).unwrap_or_default();
        match external_credits::upsert_account(&provider, name, credential, refresh) {
            Ok(true) => result.imported += 1,
            Ok(false) => result.overwritten += 1,
            Err(_) => result.skipped += 1,
        }
        let _ = index;
    }
    Ok(json!({
        "imported": result.imported,
        "skipped": result.skipped,
        "overwritten": result.overwritten,
    }))
}

/// 导出用的账号记录（**含凭据**）。
///
/// 单独放在本模块而不是 `external_credits`，是为了让「导出」这一条路径
/// 在**同一个文件里**自证形状（`provider` / `name` / `credential` / `refreshCredential`），
/// 避免「导出用 A 的形状、导入用 B 的形状」这种漂移。
pub(crate) fn export_record(account: &Account) -> Value {
    json!({
        "provider": account.provider,
        "name": account.name,
        "credential": account.credential,
        "refreshCredential": account.refresh_credential,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn backup_text(accounts: &str) -> String {
        format!(
            r#"{{"kind":"{BACKUP_KIND}","formatVersion":{SUPPORTED_FORMAT_VERSION},"accounts":{accounts}}}"#
        )
    }

    #[test]
    fn rejects_documents_that_are_not_our_backup() {
        // 裸数组（主平台的形状）必须被挡住。
        assert!(parse_backup("[]").is_err());
        assert!(parse_backup(r#"[{"provider":"doubao"}]"#).is_err());
        // kind 不对。
        let wrong = r#"{"kind":"buddy-switch-backup","formatVersion":1,"accounts":[]}"#;
        assert!(parse_backup(wrong).is_err());
        // 版本不对。
        let future =
            r#"{"kind":"buddy-switch-external-accounts","formatVersion":99,"accounts":[]}"#;
        assert!(parse_backup(future).is_err());
        // 缺 kind。
        assert!(parse_backup(r#"{"accounts":[]}"#).is_err());
        // accounts 不是数组。
        assert!(parse_backup(
            r#"{"kind":"buddy-switch-external-accounts","formatVersion":1,"accounts":{}}"#
        )
        .is_err());
    }

    #[test]
    fn accepts_a_well_formed_backup() {
        let text = backup_text(
            r#"[{"provider":"doubao","name":"a","credential":"c"},{"provider":"loomy","credential":"s"}]"#,
        );
        let list = parse_backup(&text).expect("合法备份必须能解析");
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn preview_never_echoes_credentials() {
        let text = backup_text(
            r#"[{"provider":"doubao","name":"账号A","credential":"SECRET-COOKIE-VALUE"}]"#,
        );
        let preview = preview_import(&text).expect("预览必须能生成");
        let rendered = preview.to_string();
        assert!(
            !rendered.contains("SECRET-COOKIE-VALUE"),
            "预览泄露了凭据：{rendered}"
        );
        let first = &preview["accounts"][0];
        assert_eq!(first["index"], 0);
        assert_eq!(first["provider"], "doubao");
        assert_eq!(first["hasCredential"], true);
        assert_eq!(first["supported"], true);
    }

    #[test]
    fn preview_marks_unsupported_providers_instead_of_dropping_them() {
        let text = backup_text(r#"[{"provider":"unknown-platform","credential":"x"}]"#);
        let preview = preview_import(&text).expect("预览必须能生成");
        assert_eq!(preview["total"], 1);
        assert_eq!(preview["accounts"][0]["supported"], false);
    }

    #[test]
    fn import_skips_unsupported_providers_and_credential_less_records() {
        let text = backup_text(
            r#"[{"provider":"unknown-platform","credential":"x"},{"provider":"doubao","name":"n"}]"#,
        );
        let result = import_accounts(&text, &[]).expect("导入必须返回计数");
        assert_eq!(result["skipped"], 2);
        assert_eq!(result["imported"], 0);
    }

    /// ★ 往返：导出 → 导入 ⇒ 凭据与平台**逐字**还原。
    ///
    /// 这是整条备份链路的核心不变式：「导出再导回来，账号还在、还能用」。
    /// 形状漂移（键名改了 / provider 丢了 / 凭据被裁剪）都会让它变红。
    #[test]
    fn export_import_round_trip_preserves_provider_and_credential() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-external-backup-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&home).expect("create isolated home");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);

        // ① 先写一条豆包账号。
        external_credits::add_account("doubao", "我的豆包", "sessionid=abc; ttwid=def", None)
            .expect("写账号必须成功");

        // ② 导出。
        let backup = export_accounts(None, &[]).expect("导出必须成功");
        assert_eq!(backup["kind"], BACKUP_KIND);
        let accounts = backup["accounts"].as_array().expect("accounts 必须是数组");
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0]["provider"], "doubao");
        assert_eq!(accounts[0]["name"], "我的豆包");
        assert_eq!(accounts[0]["credential"], "sessionid=abc; ttwid=def");

        // ③ 删掉本地账号（模拟「换机后导入」）。
        let listed = external_credits::list_accounts().expect("列出账号");
        let id = listed["accounts"][0]["id"]
            .as_str()
            .expect("账号必须有 id")
            .to_string();
        external_credits::remove_account(&id).expect("删除必须成功");

        // ④ 导入回来 ⇒ 凭据逐字还原。
        // ⚠️ 校验**必须**走 `export_accounts`：`list_accounts` 是**刻意不含凭据**的
        // 视图（那是给界面看的），拿它断言凭据只会得到 `Null` —— 一个假失败。
        let text = serde_json::to_string(&backup).expect("序列化");
        let result = import_accounts(&text, &[]).expect("导入必须成功");
        assert_eq!(result["imported"], 1);
        assert_eq!(result["skipped"], 0);
        let after = export_accounts(None, &[]).expect("再次导出必须成功");
        let restored = &after["accounts"][0];
        assert_eq!(restored["provider"], "doubao");
        assert_eq!(restored["name"], "我的豆包");
        assert_eq!(restored["credential"], "sessionid=abc; ttwid=def");
        // 账号数仍是 1（导入没有留下重复条目）。
        assert_eq!(after["accounts"].as_array().map(|list| list.len()), Some(1));
    }

    /// 幂等：同一份凭据导入两次 ⇒ **不会**产生两条账号。
    ///
    /// 判据是「同 provider + 同凭据」⇒ 第二次是**更新**（`overwritten`），
    /// 不是新增。这条一旦破了，用户反复导入同一份备份就会刷出一堆重复账号。
    #[test]
    fn importing_the_same_credential_twice_does_not_duplicate_it() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-external-dedup-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&home).expect("create isolated home");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);

        let text = backup_text(r#"[{"provider":"doubao","name":"A","credential":"same-cookie"}]"#);
        let first = import_accounts(&text, &[]).expect("第一次导入必须成功");
        assert_eq!(first["imported"], 1);
        let second = import_accounts(&text, &[]).expect("第二次导入必须成功");
        assert_eq!(second["imported"], 0, "第二次应当是更新而非新增");
        assert_eq!(second["overwritten"], 1);

        let listed = external_credits::list_accounts().expect("列出账号");
        assert_eq!(
            listed["accounts"].as_array().map(|list| list.len()),
            Some(1),
            "同一份凭据导入两次后必须只有一条账号"
        );
    }

    /// MiniMax 也在备份白名单内：导出 → 删除 → 导入 ⇒ 四元组凭据逐字还原。
    #[test]
    fn minimax_account_survives_backup_round_trip() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-external-backup-minimax-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&home).expect("create isolated home");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);

        let credential =
            r#"{"token":"jwt","uuid":"u1","deviceId":"12345678","userId":"123456789"}"#;
        external_credits::add_account("minimax", "MiniMax", credential, None).expect("写账号");

        let backup = export_accounts(Some("minimax"), &[]).expect("按平台导出 MiniMax 必须成功");
        let accounts = backup["accounts"].as_array().expect("accounts 必须是数组");
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0]["provider"], "minimax");

        let text = serde_json::to_string(&backup).expect("序列化");
        let preview = preview_import(&text).expect("预览必须能生成");
        assert_eq!(preview["accounts"][0]["supported"], true);

        let id = external_credits::list_accounts().expect("列出账号")["accounts"][0]["id"]
            .as_str()
            .expect("账号必须有 id")
            .to_string();
        external_credits::remove_account(&id).expect("删除必须成功");
        let result = import_accounts(&text, &[]).expect("导入必须成功");
        assert_eq!(result["imported"], 1);
        assert_eq!(result["skipped"], 0);

        let after = export_accounts(Some("minimax"), &[]).expect("再次导出");
        let restored = &after["accounts"][0];
        assert_eq!(restored["provider"], "minimax");
        // blob 走 serde_json 归一化（键序按字母排），按 JSON 语义比较四元组逐字相等。
        let expected: Value = serde_json::from_str(credential).expect("expected blob");
        let actual: Value =
            serde_json::from_str(restored["credential"].as_str().expect("凭据字符串"))
                .expect("restored blob");
        assert_eq!(actual, expected);
    }
}
