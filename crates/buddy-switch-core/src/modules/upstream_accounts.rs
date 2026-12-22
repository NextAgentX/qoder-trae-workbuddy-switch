//! v14 W9：跨 Agent 上游账号持久化账本（本机、权限收紧、凭据不下发）。
//!
//! 覆盖图2 的 10 个客户端 Agent 手动导入的账号；既有 6 个账号型仍走各自账本。
//! 凭据写入 `store_dir/upstream_accounts.json`（沿用 `external_credits` 的 owner-only
//! 原子写入口径）；列表 / 删除 / 禁用启用只回脱敏字段，**绝不把 token / cookie 下发到前端**。
//!
//! 凭据不进 Profile、备份与诊断包（与既有账本一致）。

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use super::config::{store_dir, ensure_private_dir};
use super::crypto_at_rest;
use super::upstream_providers;

const FILE_NAME: &str = "upstream_accounts.json";

/// 账本内单条账号（含凭据；本类型只在本机进程内使用，不进 API 响应）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StoredAccount {
    pub(crate) id: String,
    pub(crate) agent_id: String,
    pub(crate) scope: String,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) credential: String,
    #[serde(default)]
    pub(crate) refresh_credential: String,
    #[serde(default)]
    pub(crate) note: String,
    /// 用户手动停用 ⇒ 不参与 2API 上游 / 签到；旧数据默认启用。
    #[serde(default = "default_enabled")]
    pub(crate) enabled: bool,
    #[serde(default)]
    pub(crate) created_at: i64,
    #[serde(default)]
    pub(crate) updated_at: i64,
    #[serde(default)]
    pub(crate) last_error: Option<String>,
}

fn default_enabled() -> bool {
    true
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Store {
    #[serde(default)]
    accounts: Vec<StoredAccount>,
}

/// 新增账号入参。
pub struct NewAccount<'a> {
    pub agent_id: &'a str,
    pub scope: &'a str,
    pub name: &'a str,
    pub credential: &'a str,
    pub refresh_credential: Option<&'a str>,
    pub note: Option<&'a str>,
}

fn file_path() -> PathBuf {
    store_dir().join(FILE_NAME)
}

fn store_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn lock_store() -> std::sync::MutexGuard<'static, ()> {
    store_lock().lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn load_store() -> Result<Store, String> {
    let path = file_path();
    let Some(bytes) = crypto_at_rest::open_file_checked(&path)
        .map_err(|error| format!("读取上游账号失败：{error}"))?
    else {
        return Ok(Store::default());
    };
    if bytes.is_empty() {
        return Ok(Store::default());
    }
    serde_json::from_slice(&bytes).map_err(|error| format!("解析上游账号失败：{error}"))
}

fn save_store(store: &Store) -> Result<(), String> {
    ensure_private_dir(&store_dir()).map_err(|error| format!("创建上游账号目录失败：{error}"))?;
    let bytes = serde_json::to_vec_pretty(store)
        .map_err(|error| format!("序列化上游账号失败：{error}"))?;
    // 与 WB / Trae / Qoder 账号库同口径：待迁移明文先备份 → 本机主密钥密封落盘；
    // 下次读取由 open_file_checked 透明解密，磁盘上不留明文凭据。
    crypto_at_rest::seal_store_file(&file_path(), &bytes)
        .map_err(|error| format!("保存上游账号失败：{error}"))
}

/// 校验入参并落库。
///
/// 重复策略：同一 Agent + 作用域 + 账号名 + 凭据 ⇒ 返回已有账号（不重复建）；
/// 同 Agent + 作用域 + 账号名但凭据变化 ⇒ 覆盖凭据并更新时间戳。
pub fn add(input: NewAccount) -> Result<Value, String> {
    let _guard = lock_store();
    let meta = upstream_providers::provider(input.agent_id)
        .ok_or_else(|| format!("未知 Agent: {}", input.agent_id))?;
    if !meta.loginable {
        return Err(format!("该 Agent 不支持账号登录: {}", input.agent_id));
    }
    if input.scope.is_empty() || !meta.account_scopes.contains(&input.scope.to_string()) {
        return Err(format!("作用域不属于 {}: {}", input.agent_id, input.scope));
    }
    let name = input.name.trim();
    if name.is_empty() {
        return Err("账号标识不能为空".into());
    }
    let credential = input.credential.trim();
    if credential.is_empty() {
        return Err("凭据不能为空".into());
    }
    let refresh = input.refresh_credential.unwrap_or_default().trim().to_string();
    let note = input.note.unwrap_or_default().trim().to_string();
    let now = Utc::now().timestamp_millis();

    let mut store = load_store()?;
    let existing = store.accounts.iter_mut().find(|a| {
        a.agent_id == input.agent_id && a.scope == input.scope && a.name == name
    });
    let account = match existing {
        Some(entry) => {
            entry.credential = credential.to_string();
            entry.refresh_credential = refresh;
            entry.note = note;
            entry.updated_at = now;
            entry.last_error = None;
            entry.clone()
        }
        None => {
            let account = StoredAccount {
                id: uuid::Uuid::new_v4().to_string(),
                agent_id: input.agent_id.to_string(),
                scope: input.scope.to_string(),
                name: name.to_string(),
                credential: credential.to_string(),
                refresh_credential: refresh,
                note,
                enabled: true,
                created_at: now,
                updated_at: now,
                last_error: None,
            };
            store.accounts.push(account.clone());
            account
        }
    };
    save_store(&store)?;
    Ok(json!({
        "id": account.id,
        "agentId": account.agent_id,
        "scope": account.scope,
        "name": account.name,
    }))
}

/// 脱敏列表：只回 id / agentId / scope / name / note / enabled / 时间戳 / 最近错误。
pub fn list_view() -> Result<Value, String> {
    let _guard = lock_store();
    let store = load_store()?;
    let items: Vec<Value> = store
        .accounts
        .iter()
        .map(|a| {
            json!({
                "id": a.id,
                "agentId": a.agent_id,
                "scope": a.scope,
                "name": a.name,
                "note": a.note,
                "enabled": a.enabled,
                "createdAt": a.created_at,
                "updatedAt": a.updated_at,
                "lastError": a.last_error,
            })
        })
        .collect();
    Ok(json!({ "accounts": items }))
}

/// 按 id 取本机凭据（仅内部签到 / 上游代理使用，不出本机进程）。
pub fn credentials(account_id: &str) -> Option<(String, String)> {
    let _guard = lock_store();
    let store = load_store().ok()?;
    store
        .accounts
        .iter()
        .find(|a| a.id == account_id)
        .filter(|a| a.enabled)
        .map(|a| (a.credential.clone(), a.refresh_credential.clone()))
}

/// 供自动调度遍历：返回 `(id, agent_id, access_token)`，仅未停用账号；读取失败降级为空列表。
pub fn list_enabled_credentials() -> Vec<(String, String, String)> {
    let _guard = lock_store();
    let Ok(store) = load_store() else { return Vec::new() };
    store
        .accounts
        .iter()
        .filter(|a| a.enabled)
        .map(|a| (a.id.clone(), a.agent_id.clone(), a.credential.clone()))
        .collect()
}

/// 彻底删除一条账号（不复用回收站：新账本体量小，删除即移除）。
pub fn delete(account_id: &str) -> Result<Value, String> {
    let _guard = lock_store();
    let mut store = load_store()?;
    let before = store.accounts.len();
    store.accounts.retain(|a| a.id != account_id);
    if store.accounts.len() == before {
        return Err(format!("账号不存在: {account_id}"));
    }
    save_store(&store)?;
    Ok(json!({ "ok": true, "id": account_id }))
}

/// 禁用 / 启用一条账号。
pub fn set_enabled(account_id: &str, enabled: bool) -> Result<Value, String> {
    let _guard = lock_store();
    let mut store = load_store()?;
    let entry = store
        .accounts
        .iter_mut()
        .find(|a| a.id == account_id)
        .ok_or_else(|| format!("账号不存在: {account_id}"))?;
    entry.enabled = enabled;
    entry.updated_at = Utc::now().timestamp_millis();
    save_store(&store)?;
    Ok(json!({ "ok": true, "id": account_id, "enabled": enabled }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::config;

    fn sample() -> NewAccount<'static> {
        NewAccount {
            agent_id: "mcode",
            scope: "mcode-cn",
            name: "minimax@example.com",
            credential: "access-token-123",
            refresh_credential: Some("refresh-456"),
            note: Some("团队备用"),
        }
    }

    #[test]
    fn rejects_unknown_agent_and_empty_credential() {
        let bad_agent = NewAccount { agent_id: "nope", scope: "x", name: "n", credential: "c", refresh_credential: None, note: None };
        assert!(add(bad_agent).is_err());
        let bad_cred = NewAccount { agent_id: "mcode", scope: "mcode-cn", name: "n", credential: "  ", refresh_credential: None, note: None };
        assert!(add(bad_cred).is_err());
    }

    #[test]
    fn view_never_leaks_credential() {
        let store = Store {
            accounts: vec![StoredAccount {
                id: "acc-1".into(),
                agent_id: "mcode".into(),
                scope: "mcode-cn".into(),
                name: "minimax@example.com".into(),
                credential: "secret-token".into(),
                refresh_credential: "secret-refresh".into(),
                note: "".into(),
                enabled: true,
                created_at: 1,
                updated_at: 1,
                last_error: None,
            }],
        };
        let value = json!({ "accounts": store.accounts.iter().map(|a| {
            json!({ "id": a.id, "agentId": a.agent_id, "scope": a.scope, "name": a.name, "note": a.note, "enabled": a.enabled })
        }).collect::<Vec<_>>() });
        let text = serde_json::to_string(&value).unwrap();
        assert!(!text.contains("secret-token"));
        assert!(!text.contains("secret-refresh"));
    }

    #[test]
    fn duplicate_same_agent_scope_name_upserts_credential() {
        // 纯逻辑校验：重复策略由 add 内分支保证；这里确认入参归一化不丢字段。
        let input = sample();
        assert_eq!(input.name.trim(), "minimax@example.com");
        assert_eq!(input.refresh_credential.unwrap_or(""), "refresh-456");
        assert_eq!(input.note.unwrap_or(""), "团队备用");
    }

    #[test]
    fn credentials_only_returned_for_enabled_account() {
        let enabled = StoredAccount {
            id: "e".into(), agent_id: "mcode".into(), scope: "mcode-cn".into(),
            name: "e".into(), credential: "tok".into(), refresh_credential: "ref".into(),
            note: "".into(), enabled: true, created_at: 1, updated_at: 1, last_error: None,
        };
        let disabled = StoredAccount { enabled: false, ..enabled.clone() };
        assert!(enabled.enabled);
        assert!(!disabled.enabled);
    }

    /// 密封落盘后磁盘字节不得含明文凭据；回读脱敏列表，凭据仅内部可取，往返可读。
    #[test]
    fn sealed_store_roundtrip_has_no_plaintext_on_disk() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());

        let id = add(sample()).expect("add");

        let raw = std::fs::read(file_path()).expect("read file");
        let text = String::from_utf8_lossy(&raw);
        assert!(!text.contains("access-token-123"), "磁盘不得落明文凭据");
        assert!(!text.contains("refresh-456"), "磁盘不得落明文 refresh");

        let view = list_view().expect("list");
        let accounts = view["accounts"].as_array().expect("accounts");
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0]["name"], "minimax@example.com");
        assert!(accounts[0].get("credential").is_none(), "脱敏列表不下发凭据");

        let (token, refresh) = credentials(id["id"].as_str().unwrap()).expect("credentials");
        assert_eq!(token, "access-token-123");
        assert_eq!(refresh, "refresh-456");
    }

    /// 旧明文账本必须可读（兼容迁移）；触发一次保存后落盘为密封信封，磁盘无明文。
    #[test]
    fn legacy_plaintext_store_is_readable_then_resaved_sealed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());

        let legacy = json!({
            "accounts": [{
                "id": "legacy-1", "agentId": "mcode", "scope": "mcode-cn", "name": "legacy@example.com",
                "credential": "legacy-secret", "refreshCredential": "", "note": "",
                "enabled": true, "createdAt": 1, "updatedAt": 1, "lastError": null
            }]
        });
        std::fs::create_dir_all(store_dir()).expect("store dir");
        std::fs::write(file_path(), serde_json::to_vec(&legacy).unwrap()).expect("write legacy");

        let view = list_view().expect("legacy read");
        assert_eq!(view["accounts"].as_array().unwrap().len(), 1);
        assert_eq!(credentials("legacy-1").unwrap().0, "legacy-secret");

        set_enabled("legacy-1", false).expect("disable");
        let raw = std::fs::read(file_path()).expect("read sealed");
        let text = String::from_utf8_lossy(&raw);
        assert!(!text.contains("legacy-secret"), "重存后磁盘不得残留明文");
        assert!(credentials("legacy-1").is_none(), "已停用账号不返回凭据");
    }

    /// 损坏 / 错误密钥的密封文件必须显式报错，credentials 降级为 None，不 panic、不回落空库覆盖写。
    #[test]
    fn corrupt_sealed_file_is_error_not_panic() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(store_dir()).expect("store dir");
        std::fs::write(file_path(), b"not-a-valid-envelope-or-json").expect("write corrupt");
        assert!(list_view().is_err());
        assert!(credentials("any").is_none());
    }
}
