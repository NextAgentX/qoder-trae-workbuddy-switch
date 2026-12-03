//! 账号导出/导入：解析导入文件、按 uid 去重合并、计数。
//!
//! 纯逻辑（`parse_accounts_json` / `merge_import_records` / `select_export_records`）
//! 不依赖文件系统，便于无 UI 环境单测；`export_accounts` / `import_accounts`
//! 负责读写账号库（CN `~/.buddy-switch/accounts.json` / Global `accounts.global.json`）。
//!
//! **region 化**：导出/导入按 region 作用域（`*_for(region, …)`）；旧 CN 签名保留为
//! 薄包装，内部转调 `Region::Cn`，保证 P0-1「CN 行为零变化」。

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::modules::account;
use crate::modules::region::Region;

/// 导入结果计数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImportResult {
    /// 成功合入账号库的数量（含覆盖与新增）。
    pub imported: usize,
    /// 未导入的数量（缺 access_token / 索引越界）。
    pub skipped: usize,
    /// 其中覆盖了同 uid 本地账号的数量。
    pub overwritten: usize,
}

/// 解析导出/导入文件文本：必须是 JSON 数组，且每项为 JSON 对象。
///
/// 失败时返回带位置的明确错误文案（非法 JSON / 非数组 / 元素不是对象）。
pub fn parse_accounts_json(text: &str) -> Result<Vec<Value>, String> {
    if text.trim().is_empty() {
        return Err("文件内容为空".to_string());
    }
    let parsed: Value =
        serde_json::from_str(text).map_err(|e| format!("文件不是合法的 JSON：{e}"))?;
    let array = parsed
        .as_array()
        .ok_or_else(|| "文件内容应为 JSON 数组（账号列表）".to_string())?;
    for (index, item) in array.iter().enumerate() {
        if !item.is_object() {
            return Err(format!("文件第 {} 项不是合法的账号对象", index + 1));
        }
    }
    Ok(array.clone())
}

/// 生成导入文件的脱敏预览（含文件内索引，不含 token）。
pub fn preview_accounts(text: &str) -> Result<Value, String> {
    let array = parse_accounts_json(text)?;
    let items: Vec<Value> = array
        .iter()
        .enumerate()
        .map(|(index, item)| {
            json!({
                "index": index,
                // 展示字段归一：导入文件来自外部，`nickname` 可能是对象（issue #2）。
                // 契约见 `ImportPreviewAccount`（`string | null`）。
                "uid": account::display_str(item, "uid"),
                "nickname": account::display_str(item, "nickname"),
                "email": account::display_str(item, "email"),
                "hasToken": account::get_str(item, "access_token").is_some(),
            })
        })
        .collect();
    Ok(json!({ "accounts": items, "total": array.len() }))
}

/// 冲突策略：命中同 uid 时怎么办（§1.4 / D16）。
///
/// - `KeepLocal`：保留本地（**默认**，幂等的成立条件）；
/// - `Overwrite`：用导入记录覆盖本地（账号级导入的现状语义）；
/// - `KeepBoth`：不覆盖，把导入记录作为**新记录追加**（唯一「增行」策略）；
/// - `Ask`：由 UI 逐条决定（本期 UI 裁剪，§7 #5；若后端真收到它，按**保留本地**处理）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ConflictPolicy {
    /// 保留本地（默认，D16）。
    KeepLocal,
    /// 覆盖本地。
    Overwrite,
    /// 保留两者（追加为新记录）。
    KeepBoth,
    /// 逐条询问（本期后端枚举保留、UI 裁剪）。
    Ask,
}

impl ConflictPolicy {
    /// 从命令层字符串解析（**fail-closed**）：空 ⇒ 默认 `KeepLocal`（D16 的安全默认），
    /// 未知拼写 ⇒ `Err`（**绝不**回落到某个策略 —— 回落会让「覆盖」被静默当成「保留本地」，
    /// 或反过来，用户以为覆盖了其实没覆盖）。
    pub fn parse(raw: &str) -> Result<ConflictPolicy, String> {
        match raw.trim() {
            "" => Ok(ConflictPolicy::KeepLocal),
            "keepLocal" | "KeepLocal" => Ok(ConflictPolicy::KeepLocal),
            "overwrite" | "Overwrite" => Ok(ConflictPolicy::Overwrite),
            "keepBoth" | "KeepBoth" => Ok(ConflictPolicy::KeepBoth),
            "ask" | "Ask" => Ok(ConflictPolicy::Ask),
            other => Err(format!(
                "未知的冲突策略「{other}」：合法取值为 keepLocal / overwrite / keepBoth。"
            )),
        }
    }

    /// 稳定标识（与 [`ConflictPolicy::parse`] 往返一致）。
    pub fn as_str(self) -> &'static str {
        match self {
            ConflictPolicy::KeepLocal => "keepLocal",
            ConflictPolicy::Overwrite => "overwrite",
            ConflictPolicy::KeepBoth => "keepBoth",
            ConflictPolicy::Ask => "ask",
        }
    }
}

/// token 策略：导入记录**缺 token** 时怎么办（§1.4）。
///
/// - `Require`：缺 `access_token` 即跳过（**账号级**导入的现状语义）；
/// - `Allow`：无 token 也合入（**全局备份**用 —— 不含凭据的备份全是无 token 记录，
///   `Require` 会让一条都导不进，「需重新登录」场景整条失效）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenPolicy {
    /// 缺 token 即跳过。
    Require,
    /// 无 token 也合入。
    Allow,
}

/// 单条导入记录的合并动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeOutcome {
    /// 追加为新账号。
    Appended,
    /// 覆盖同 uid 的本地账号（保留导入记录原样）。
    Overwritten,
    /// 命中同 uid 但保留本地（未覆盖、未追加）。
    KeptLocal,
    /// 命中同 uid 但保留两者（追加为新记录）。
    KeptBoth,
    /// 缺少 access_token（`TokenPolicy::Require`）或按策略不计入，跳过。
    Skipped,
}

/// ★ **唯一合并出口**：账号级导入与全局备份**共用**（禁止新写一份）。
///
/// 按 uid 去重（账号的稳定身份）：命中同 uid 时依 [`ConflictPolicy`] 处理。
/// token 策略由 [`TokenPolicy`] 决定（账号级 `Require`、全局 `Allow`）。
///
/// - **账号级**（[`merge_import_records`]）调 `(Overwrite, Require)` ⇒ 与改造前逐字节一致；
/// - **全局备份**（`backup_sections`）调 `(policy, Allow)`。
pub fn merge_import_record(
    accounts: &mut Vec<Value>,
    item: &Value,
    conflict: ConflictPolicy,
    tokens: TokenPolicy,
) -> MergeOutcome {
    if matches!(tokens, TokenPolicy::Require) && account::get_str(item, "access_token").is_none() {
        return MergeOutcome::Skipped;
    }

    let matched_index = account::get_str(item, "uid").and_then(|uid| {
        accounts
            .iter()
            .position(|a| account::get_str(a, "uid").as_deref() == Some(uid.as_str()))
    });

    match matched_index {
        Some(index) => match conflict {
            // `Ask` 在后端不可达（UI 逐条裁决）；真收到即按**保留本地**这一安全默认处理。
            ConflictPolicy::KeepLocal | ConflictPolicy::Ask => MergeOutcome::KeptLocal,
            ConflictPolicy::KeepBoth => {
                let mut appended = item.clone();
                // 赋新 id 避免与本地记录 id 撞车（id 是删除 / 列表 key / 导出选择的依据）。
                let incoming_id = account::get_str(&appended, "id");
                let collides = incoming_id
                    .as_deref()
                    .map(|id| {
                        accounts
                            .iter()
                            .any(|a| account::get_str(a, "id").as_deref() == Some(id))
                    })
                    .unwrap_or(true);
                if collides {
                    appended["id"] = json!(uuid::Uuid::new_v4().to_string());
                }
                accounts.push(appended);
                MergeOutcome::KeptBoth
            }
            ConflictPolicy::Overwrite => {
                let mut replaced = item.clone();
                // 导入记录缺 id 时保留本地 id：账号库不允许出现无 id 记录
                //（删除按 id、列表 key、导出选择都依赖 id）。
                if account::get_str(&replaced, "id").is_none() {
                    if let Some(id) = accounts[index].get("id").cloned() {
                        replaced["id"] = id;
                    }
                }
                accounts[index] = replaced;
                MergeOutcome::Overwritten
            }
        },
        None => {
            accounts.push(item.clone());
            MergeOutcome::Appended
        }
    }
}

/// 纯函数：解析文件文本并按选中索引把记录合并进账号列表，返回计数。
///
/// 不做文件读写，便于单测。索引越界视为跳过。
pub fn merge_import_records(
    accounts: &mut Vec<Value>,
    text: &str,
    indexes: &[usize],
) -> Result<ImportResult, String> {
    let array = parse_accounts_json(text)?;
    Ok(merge_import_array(accounts, &array, indexes))
}

fn merge_import_array(
    accounts: &mut Vec<Value>,
    array: &[Value],
    indexes: &[usize],
) -> ImportResult {
    let mut result = ImportResult::default();
    for &index in indexes {
        match array.get(index) {
            None => result.skipped += 1,
            // ★ 账号级导入：`(Overwrite, Require)` ⇒ 与改造前逐字节一致（P0-1 不破）。
            Some(item) => match merge_import_record(
                accounts,
                item,
                ConflictPolicy::Overwrite,
                TokenPolicy::Require,
            ) {
                MergeOutcome::Appended => result.imported += 1,
                MergeOutcome::Overwritten => {
                    result.imported += 1;
                    result.overwritten += 1;
                }
                // 账号级走 `Overwrite`，后两者不可达；防御性计入跳过。
                MergeOutcome::KeptLocal | MergeOutcome::KeptBoth | MergeOutcome::Skipped => {
                    result.skipped += 1
                }
            },
        }
    }
    result
}

/// 导入（CN）：读账号库 → 合并 → 写回，返回计数。
pub fn import_accounts(text: &str, indexes: &[usize]) -> Result<ImportResult, String> {
    import_accounts_for(Region::Cn, text, indexes)
}

/// 按 region 导入：读该 region 账号库 → 合并 → 写回，返回计数。
pub fn import_accounts_for(
    region: Region,
    text: &str,
    indexes: &[usize],
) -> Result<ImportResult, String> {
    let array = parse_accounts_json(text)?;
    account::mutate_accounts_for(region, |accounts| {
        Ok(merge_import_array(accounts, &array, indexes))
    })
    .map_err(|e| format!("保存账号库失败：{e}"))
}

/// 纯函数：从账号列表中挑出 id 命中的完整记录（含 token）。
pub fn select_export_records(accounts: &[Value], ids: &[String]) -> Result<Vec<Value>, String> {
    let ids: Vec<&str> = ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if ids.is_empty() {
        return Err("请先选择要导出的账号".to_string());
    }
    let mut exported: Vec<Value> = Vec::new();
    for id in ids {
        if let Some(acc) = accounts
            .iter()
            .find(|a| a.get("id").and_then(|v| v.as_str()) == Some(id))
        {
            exported.push(acc.clone());
        }
    }
    if exported.is_empty() {
        return Err("未找到要导出的账号".to_string());
    }
    Ok(exported)
}

/// 导出（CN）：按账号 id 列表返回完整记录（含 token）。
pub fn export_accounts(ids: &[String]) -> Result<Vec<Value>, String> {
    export_accounts_for(Region::Cn, ids)
}

/// 按 region 导出：按账号 id 列表返回完整记录（含 token）。
pub fn export_accounts_for(region: Region, ids: &[String]) -> Result<Vec<Value>, String> {
    select_export_records(&account::load_accounts_for(region), ids)
}

/// 导出文件名白名单：只允许 `buddy-switch-accounts-YYYY-MM-DD.json` 这类由前端生成的文件名。
fn validate_export_file_name(file_name: &str) -> Result<(), String> {
    let name = file_name.trim();
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || !name.ends_with(".json")
    {
        return Err("导出文件名不合法".to_string());
    }
    Ok(())
}

/// 校验导出目标路径：必须是绝对路径且以 `.json` 结尾（保存对话框产物）。
fn validate_export_path(path: &str) -> Result<(), String> {
    let p = Path::new(path.trim());
    if !p.is_absolute() {
        return Err("导出路径必须是绝对路径".to_string());
    }
    if !p
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("json"))
        .unwrap_or(false)
    {
        return Err("导出文件名必须以 .json 结尾".to_string());
    }
    Ok(())
}

/// 纯函数：把记录数组写入指定目录下的 JSON 文件，返回完整路径。
pub fn write_records_to_file(
    dir: &Path,
    records: &[Value],
    file_name: &str,
) -> Result<String, String> {
    validate_export_file_name(file_name)?;
    let content = serde_json::to_string_pretty(records).map_err(|e| e.to_string())?;
    let path = dir.join(file_name);
    crate::modules::config::atomic_write(&path, &content)
        .map_err(|e| format!("写入导出文件失败：{e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

/// 导出（CN）：按账号 id 列表把完整记录写入用户选择的路径（保存对话框产物），返回该路径。
pub fn export_accounts_to_path(ids: &[String], path: &str) -> Result<String, String> {
    export_accounts_to_path_for(Region::Cn, ids, path)
}

/// 按 region 导出：按账号 id 列表把完整记录写入用户选择的路径，返回该路径。
pub fn export_accounts_to_path_for(
    region: Region,
    ids: &[String],
    path: &str,
) -> Result<String, String> {
    validate_export_path(path)?;
    let records = select_export_records(&account::load_accounts_for(region), ids)?;
    let path_buf = PathBuf::from(path.trim());
    let content = serde_json::to_string_pretty(&records).map_err(|e| e.to_string())?;
    crate::modules::config::atomic_write(&path_buf, &content)
        .map_err(|e| format!("写入导出文件失败：{e}"))?;
    Ok(path_buf.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(
        id: &str,
        uid: Option<&str>,
        nickname: &str,
        email: Option<&str>,
        token: bool,
    ) -> Value {
        json!({
            "id": id,
            "uid": uid,
            "nickname": nickname,
            "email": email,
            "access_token": if token { format!("token-{id}") } else { String::new() },
            "createdAt": 1,
        })
    }

    #[test]
    fn parse_rejects_empty_invalid_and_non_array() {
        assert!(parse_accounts_json("").is_err());
        assert!(parse_accounts_json("not json").is_err());
        assert!(parse_accounts_json(r#"{ "a": 1 }"#).is_err());
    }

    #[test]
    fn parse_rejects_non_object_element() {
        let err = parse_accounts_json(r#"[{ "uid": "u1" }, 42]"#).unwrap_err();
        assert!(err.contains("第 2 项"), "错误应带位置：{err}");
    }

    #[test]
    fn parse_accepts_object_array() {
        let parsed = parse_accounts_json(r#"[{ "uid": "u1" }, {}]"#).unwrap();
        assert_eq!(parsed.len(), 2);
    }

    /// 回归护栏（issue #2）：导入预览的展示字段同样只能是「字符串或 null」。
    ///
    /// 预览内容来自**外部文件**（用户可能从别的工具导出），`nickname` 完全可能是对象；
    /// 而 `ImportPreviewAccount` 声明为 `string | null`，弹框把它当 **React 子节点**渲染
    /// ⇒ 脏值会让 React 卸载整棵树 ⇒ 白屏。
    ///
    /// 两段式：第一段钉形状不变量，第二段是**阳性对照** —— 没有它，「无脑全置 null」
    /// 的偷懒实现也能让第一段全绿（数字昵称是合法数据，必须保留成文本）。
    #[test]
    fn preview_never_leaks_non_string_display_fields() {
        let dirty = r#"[{"uid":{"nested":true},"nickname":{"zh":"小明"},
            "email":["a@b.c"],"access_token":"tok"}]"#;
        let preview = preview_accounts(dirty).expect("解析应成功");
        for key in ["uid", "nickname", "email"] {
            let value = &preview["accounts"][0][key];
            assert!(
                value.is_null() || value.is_string(),
                "preview.accounts[0].{key} 必须是字符串或 null，实际透出了 {value}：{preview}"
            );
        }

        let clean = r#"[{"uid":"u-1","nickname":12345,"email":"x@y.z","access_token":"tok"}]"#;
        let preview = preview_accounts(clean).expect("解析应成功");
        assert_eq!(preview["accounts"][0]["uid"], json!("u-1"), "{preview}");
        assert_eq!(
            preview["accounts"][0]["nickname"],
            json!("12345"),
            "数字昵称必须归一成字符串、而不是被丢掉：{preview}"
        );
        assert_eq!(preview["accounts"][0]["email"], json!("x@y.z"), "{preview}");
    }

    #[test]
    fn merge_overwrites_same_uid_preserving_imported_record() {
        let mut accounts = vec![record("local", Some("u1"), "旧名称", None, true)];
        let text = r#"[{ "id": "imported", "uid": "u1", "nickname": "新名称", "access_token": "tok-new" }]"#;
        let result = merge_import_records(&mut accounts, text, &[0]).unwrap();
        assert_eq!(result.imported, 1);
        assert_eq!(result.overwritten, 1);
        assert_eq!(result.skipped, 0);
        assert_eq!(accounts.len(), 1, "同 uid 应覆盖而不是新增");
        assert_eq!(accounts[0]["id"], "imported", "覆盖保留导入记录原样");
        assert_eq!(accounts[0]["nickname"], "新名称");
        assert_eq!(accounts[0]["access_token"], "tok-new");
    }

    #[test]
    fn merge_preserves_local_id_when_imported_record_has_none() {
        let mut accounts = vec![record("local-id", Some("u1"), "旧名称", None, true)];
        let text = r#"[{ "uid": "u1", "nickname": "新名称", "access_token": "tok" }]"#;
        let result = merge_import_records(&mut accounts, text, &[0]).unwrap();
        assert_eq!(result.imported, 1);
        assert_eq!(result.overwritten, 1);
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0]["id"], "local-id", "导入记录缺 id 时保留本地 id");
        assert_eq!(accounts[0]["nickname"], "新名称");
        assert_eq!(accounts[0]["access_token"], "tok");
    }

    #[test]
    fn merge_appends_when_uid_missing_or_unmatched() {
        let mut accounts = vec![record("local", Some("u1"), "甲", None, true)];
        let text = r#"[
            { "id": "n1", "nickname": "无uid", "access_token": "t1" },
            { "id": "n2", "uid": "u-other", "nickname": "uid不匹配", "access_token": "t2" }
        ]"#;
        let result = merge_import_records(&mut accounts, text, &[0, 1]).unwrap();
        assert_eq!(result.imported, 2);
        assert_eq!(result.overwritten, 0);
        assert_eq!(accounts.len(), 3);
    }

    #[test]
    fn merge_skips_missing_token() {
        let mut accounts: Vec<Value> = vec![];
        let text = r#"[{ "id": "no-token", "uid": "u9", "nickname": "缺token" }]"#;
        let result = merge_import_records(&mut accounts, text, &[0]).unwrap();
        assert_eq!(result.imported, 0);
        assert_eq!(result.skipped, 1);
        assert!(accounts.is_empty(), "缺 token 的记录不得进入账号库");
    }

    #[test]
    fn merge_counts_out_of_range_index_as_skipped() {
        let mut accounts: Vec<Value> = vec![];
        let result =
            merge_import_records(&mut accounts, r#"[{ "access_token": "t" }]"#, &[5]).unwrap();
        assert_eq!(result.imported, 0);
        assert_eq!(result.skipped, 1);
    }

    #[test]
    fn merge_deduplicates_within_file() {
        let mut accounts: Vec<Value> = vec![];
        let text = r#"[
            { "id": "f1", "uid": "u9", "access_token": "t1" },
            { "id": "f2", "uid": "u9", "access_token": "t2" }
        ]"#;
        let result = merge_import_records(&mut accounts, text, &[0, 1]).unwrap();
        assert_eq!(result.imported, 2);
        assert_eq!(result.overwritten, 1);
        assert_eq!(accounts.len(), 1, "文件内重复 uid 也不得产生重复账号");
        assert_eq!(accounts[0]["id"], "f2");
    }

    #[test]
    fn export_requires_selection() {
        let accounts = vec![record("a1", Some("u1"), "甲", None, true)];
        assert!(select_export_records(&accounts, &[]).is_err());
        assert!(select_export_records(&accounts, &["missing".to_string()]).is_err());
    }

    #[test]
    fn region_scoped_export_requires_selection() {
        // 空选择在加载账号库前即被拒绝；两版行为一致，且不触碰写路径。
        assert!(export_accounts_for(Region::Global, &[]).is_err());
        assert!(export_accounts_for(Region::Cn, &[]).is_err());
        assert!(export_accounts_to_path_for(Region::Global, &[], "/tmp/out.json").is_err());
    }

    #[test]
    fn export_returns_full_records_with_tokens() {
        let accounts = vec![
            record("a1", Some("u1"), "甲", Some("a@b.c"), true),
            record("a2", Some("u2"), "乙", None, true),
        ];
        let exported =
            select_export_records(&accounts, &["a1".to_string(), "missing".to_string()]).unwrap();
        assert_eq!(exported.len(), 1);
        assert_eq!(exported[0]["id"], "a1");
        assert_eq!(exported[0]["access_token"], "token-a1");
    }

    #[test]
    fn exported_records_roundtrip_import() {
        let accounts = vec![json!({
            "id": "a1",
            "uid": "u1",
            "nickname": "甲",
            "email": "a@b.c",
            "access_token": "tok-1",
            "refresh_token": "ref-1",
            "auth_raw": { "k": "v" },
            "createdAt": 1,
        })];
        let exported = select_export_records(&accounts, &["a1".to_string()]).unwrap();
        let text = serde_json::to_string(&exported).unwrap();
        let mut target: Vec<Value> = vec![];
        let result = merge_import_records(&mut target, &text, &[0]).unwrap();
        assert_eq!(result.imported, 1);
        assert_eq!(target.len(), 1);
        assert_eq!(
            target[0]["access_token"], "tok-1",
            "round-trip 保留 access_token"
        );
        assert_eq!(target[0]["refresh_token"], "ref-1");
        assert_eq!(target[0]["auth_raw"]["k"], "v");
    }

    #[test]
    fn preview_exposes_only_desensitized_fields() {
        let text = r#"[{
            "id": "a1",
            "uid": "u1",
            "nickname": "小明",
            "email": "x@y.z",
            "access_token": "SECRET"
        }]"#;
        let preview = preview_accounts(text).unwrap();
        assert_eq!(preview["total"], 1);
        assert_eq!(preview["accounts"][0]["index"], 0);
        assert_eq!(preview["accounts"][0]["uid"], "u1");
        assert_eq!(preview["accounts"][0]["nickname"], "小明");
        assert_eq!(preview["accounts"][0]["email"], "x@y.z");
        assert_eq!(preview["accounts"][0]["hasToken"], true);
        assert!(
            preview["accounts"][0].get("access_token").is_none(),
            "预览不得泄露 token"
        );
    }

    #[test]
    fn export_file_name_rejects_traversal_and_non_json() {
        assert!(validate_export_file_name("../../etc/passwd.json").is_err());
        assert!(validate_export_file_name("a/b.json").is_err());
        assert!(validate_export_file_name("a\\b.json").is_err());
        assert!(validate_export_file_name("out.txt").is_err());
        assert!(validate_export_file_name("").is_err());
        assert!(validate_export_file_name("buddy-switch-accounts-2026-08-21.json").is_ok());
    }

    #[test]
    fn export_path_validation() {
        // 用当前平台的绝对路径构造用例（Windows 上 `/tmp/...` 并非绝对路径）。
        let dir = std::env::temp_dir();
        assert!(
            validate_export_path("relative/out.json").is_err(),
            "必须绝对路径"
        );
        assert!(
            validate_export_path(&dir.join("out.txt").to_string_lossy()).is_err(),
            "必须 .json"
        );
        assert!(
            validate_export_path(&dir.join("out.JSON").to_string_lossy()).is_ok(),
            "扩展名不区分大小写"
        );
        assert!(validate_export_path(&dir.join("out.json").to_string_lossy()).is_ok());
    }

    #[test]
    fn export_accounts_to_file_writes_json_with_tokens() {
        let dir = std::env::temp_dir();
        let file_name = format!(
            "buddy-switch-accounts-test-{}.json",
            uuid::Uuid::new_v4().simple()
        );
        let records = vec![record("a1", Some("u1"), "甲", None, true)];
        let path = write_records_to_file(&dir, &records, &file_name).unwrap();
        let written: Vec<Value> =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(written.len(), 1);
        assert_eq!(written[0]["access_token"], "token-a1", "导出文件保留 token");
    }

    #[test]
    fn write_records_to_file_rejects_bad_name() {
        let dir = std::env::temp_dir();
        let records = vec![record("a1", Some("u1"), "甲", None, true)];
        assert!(write_records_to_file(&dir, &records, "../escape.json").is_err());
        assert!(write_records_to_file(&dir, &records, "no-ext").is_err());
    }

    // ── 泛化后的合并语义（P7 T01）：策略参数 ──────────────────────────────────

    /// `TokenPolicy::Allow`：**无 token 的记录也能合入**（全局备份的关键）。
    ///
    /// 可证伪：若全局备份误用 `Require`（账号级语义），不含凭据的备份会一条都导不进，
    /// 「需重新登录」场景整条失效。
    #[test]
    fn merge_allow_policy_imports_records_without_token() {
        let mut accounts: Vec<Value> = vec![];
        let item = json!({ "id": "a1", "uid": "u1", "nickname": "无凭据" });
        let outcome = merge_import_record(
            &mut accounts,
            &item,
            ConflictPolicy::KeepLocal,
            TokenPolicy::Allow,
        );
        assert_eq!(outcome, MergeOutcome::Appended);
        assert_eq!(accounts.len(), 1, "无 token 记录在 Allow 下必须合入");
    }

    /// `ConflictPolicy::KeepLocal`（默认）：命中 uid ⇒ 保留本地（不覆盖、不增行）。
    #[test]
    fn merge_keep_local_preserves_local_record() {
        let mut accounts = vec![record("local", Some("u1"), "本地", None, true)];
        let item =
            json!({ "id": "imported", "uid": "u1", "nickname": "导入", "access_token": "t" });
        let outcome = merge_import_record(
            &mut accounts,
            &item,
            ConflictPolicy::KeepLocal,
            TokenPolicy::Allow,
        );
        assert_eq!(outcome, MergeOutcome::KeptLocal);
        assert_eq!(accounts.len(), 1, "保留本地不得增行（幂等的核心）");
        assert_eq!(accounts[0]["id"], "local");
        assert_eq!(accounts[0]["nickname"], "本地");
    }

    /// `ConflictPolicy::KeepBoth`：命中 uid ⇒ 追加为新记录（唯一增行策略），并赋新 id。
    #[test]
    fn merge_keep_both_appends_with_fresh_id() {
        let mut accounts = vec![record("local", Some("u1"), "本地", None, true)];
        let item =
            json!({ "id": "imported", "uid": "u1", "nickname": "导入", "access_token": "t" });
        let outcome = merge_import_record(
            &mut accounts,
            &item,
            ConflictPolicy::KeepBoth,
            TokenPolicy::Allow,
        );
        assert_eq!(outcome, MergeOutcome::KeptBoth);
        assert_eq!(accounts.len(), 2, "KeepBoth 必须增行");
        // 追加记录的 id 不得与本地 id 撞车。
        assert_ne!(accounts[1]["id"], json!("local"));
        assert_eq!(accounts[0]["id"], json!("local"), "本地记录不动");
    }

    /// `Ask` 在后端不可达（UI 逐条裁决）⇒ 按**保留本地**这一安全默认处理。
    #[test]
    fn merge_ask_falls_back_to_keep_local() {
        let mut accounts = vec![record("local", Some("u1"), "本地", None, true)];
        let item =
            json!({ "id": "imported", "uid": "u1", "nickname": "导入", "access_token": "t" });
        let outcome = merge_import_record(
            &mut accounts,
            &item,
            ConflictPolicy::Ask,
            TokenPolicy::Allow,
        );
        assert_eq!(outcome, MergeOutcome::KeptLocal);
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0]["nickname"], "本地");
    }

    /// 命令层字符串解析 **fail-closed**：空 ⇒ 默认保留本地（D16）；未知拼写 ⇒ `Err`。
    ///
    /// 可证伪：若把 `parse` 改成「未知即回落 `KeepLocal`」，末条 `is_err()` 断言即红 ——
    /// 那正是「用户选了覆盖、实际按保留本地处理」的静默错误形态。
    #[test]
    fn conflict_policy_parse_is_fail_closed() {
        assert_eq!(ConflictPolicy::parse(""), Ok(ConflictPolicy::KeepLocal));
        assert_eq!(ConflictPolicy::parse("  "), Ok(ConflictPolicy::KeepLocal));
        assert!(
            ConflictPolicy::parse("keapLocal").is_err(),
            "拼错必须拒绝，不得回落"
        );
        assert!(ConflictPolicy::parse("覆盖").is_err(), "非契约取值必须拒绝");
        for policy in [
            ConflictPolicy::KeepLocal,
            ConflictPolicy::Overwrite,
            ConflictPolicy::KeepBoth,
            ConflictPolicy::Ask,
        ] {
            assert_eq!(
                ConflictPolicy::parse(policy.as_str()),
                Ok(policy),
                "往返不一致"
            );
        }
    }
}
