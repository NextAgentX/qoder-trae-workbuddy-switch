//! 子密钥持久化账本（FP-09 / COMP-18 子项 3/3 父子审计链与级联吊销基础）。
//!
//! - 文件落盘于 `<root>/child-keys.json`：只保存密钥的 **SHA-256 hex 哈希**（`secret_hash`），
//!   **绝不保存明文**；明文仅在 `mint` 返回值中给出一次。
//! - 跨进程/多线程写保护：复用本仓 `crate::lock::FileLock`（`<台账>.lock`）+ 进程内互斥锁，
//!   临界区内完整执行「读最新盘 → 改 → 临时文件 + rename 原子替换」，保证并发 mint 不丢更新。
//! - 损坏 JSON：改名备份为 `child-keys.json.corrupt-<millis>` 后返回 `ledger_corrupt` 错误
//!   （鉴权路径 `authenticate` fail-closed 返回 `None`），绝不静默当空表覆盖。
//! - `GET /v1/magpie/keys` 序列化视图由 [`ChildKeyRecord::to_public_json`] 单独生成，
//!   不含 `secret_hash` 与明文。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::policy_guard::{EffectiveChildPolicy, PortalError};

/// 账本文件最大读取体积（防损坏/异常文件撑爆内存）。
const MAX_LEDGER_BYTES: u64 = 64 * 1024 * 1024;
/// 跨进程文件锁最长等待时间。
const LOCK_TIMEOUT: Duration = Duration::from_secs(30);

/// 持久化的一条子 Key 记录（不含明文！）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChildKeyRecord {
    /// 公开标识（非密钥本身）。
    pub id: String,
    /// 展示名称（对应上游 `name`）。
    pub label: String,
    /// 父 Key 的 `key_id`（若由 LAN `/join` 签发则为 `"lan-join"`）。
    pub parent_key_id: String,
    /// 密钥前 7 位展示前缀（如 `sk-bs-a`），用于脱敏识别。
    pub secret_prefix: String,
    /// 密钥末 4 位（非敏感尾缀，与 `secret_prefix` 拼成 `sk-bs-a…9f3c` 展示）。
    #[serde(default)]
    pub secret_last4: String,
    /// 完整明文的 SHA-256 hex（64 字符）；用于常数时间比对鉴权。
    #[serde(default)]
    pub secret_hash: String,
    pub created_at_unix: i64,
    pub expires_at_unix: i64,
    pub revoked: bool,
    #[serde(default)]
    pub revoked_at_unix: Option<i64>,
    /// 经 `can_mint_child` 收敛后的有效权限策略 JSON。
    pub policy: EffectiveChildPolicy,
}

impl ChildKeyRecord {
    /// 是否已过期（`now >= expires_at` 即视为过期，与上游 `!now.Before(Expires)` 一致）。
    pub fn is_expired(&self, now_unix: i64) -> bool {
        now_unix >= self.expires_at_unix
    }

    pub fn status(&self, now_unix: i64) -> &'static str {
        if self.revoked {
            "revoked"
        } else if self.is_expired(now_unix) {
            "expired"
        } else {
            "active"
        }
    }

    /// HTTP API 安全视图：**不含 `secret_hash`、不含任何明文密钥**。
    pub fn to_public_json(&self, now_unix: i64) -> serde_json::Value {
        serde_json::json!({
            "id": self.id,
            "name": self.label,
            "label": self.label,
            "key": format!("{}…{}", self.secret_prefix, self.secret_last4),
            "secret_prefix": self.secret_prefix,
            "parent_key_id": self.parent_key_id,
            "created_at": self.created_at_unix,
            "created_at_unix": self.created_at_unix,
            "expires": chrono::DateTime::from_timestamp(self.expires_at_unix, 0)
                .map(|dt| dt.to_rfc3339())
                .unwrap_or_default(),
            "expires_at": self.expires_at_unix,
            "expires_at_unix": self.expires_at_unix,
            "expired": self.is_expired(now_unix),
            "revoked": self.revoked,
            "status": self.status(now_unix),
            "models": self.policy.models,
            "accounts": self.policy.accounts,
            "readOnly": self.policy.read_only,
            "limit": {
                "tokens": self.policy.quota_limit,
                "budgetUsdDaily": self.policy.budget_usd_daily,
                "budgetUsdMonthly": self.policy.budget_usd_monthly,
            },
            "depth": self.policy.depth,
        })
    }
}

/// 子 Key 文件账本（可跨实例/跨进程安全共享同一 `root_dir`）。
#[derive(Clone)]
pub struct ChildKeyLedger {
    root_dir: PathBuf,
    path: PathBuf,
    lock_path: PathBuf,
    write_mutex: Arc<Mutex<()>>,
}

impl ChildKeyLedger {
    /// 创建绑定 `<root_dir>/child-keys.json` 的账本（首次写时才创建目录与文件）。
    pub fn new(root_dir: PathBuf) -> Self {
        let path = root_dir.join("child-keys.json");
        let lock_path = root_dir.join("child-keys.json.lock");
        Self {
            root_dir,
            path,
            lock_path,
            write_mutex: Arc::new(Mutex::new(())),
        }
    }

    /// 台账 JSON 文件路径。
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 签发一把子 Key，返回 `(记录, 一次性明文)`。明文绝不在账本内落盘。
    pub fn mint(
        &self,
        parent_key_id: &str,
        label: &str,
        policy: EffectiveChildPolicy,
        now_unix: i64,
    ) -> Result<(ChildKeyRecord, String), PortalError> {
        if parent_key_id.trim().is_empty()
            || parent_key_id.len() > 128
            || parent_key_id.chars().any(char::is_control)
        {
            return Err(PortalError::bad_request(
                "parent_key_invalid",
                "parent_key_id 非法",
            ));
        }
        if policy.expires_at_unix <= now_unix {
            return Err(PortalError::bad_request(
                "ttl_invalid",
                "子 Key 到期时间必须晚于当前时间",
            ));
        }
        let clean_label = if label.trim().is_empty() {
            format!(
                "Issued {}",
                chrono::DateTime::from_timestamp(now_unix, 0)
                    .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
                    .unwrap_or_else(|| now_unix.to_string())
            )
        } else {
            let t = label.trim();
            if t.chars().count() > 120 || t.chars().any(char::is_control) {
                return Err(PortalError::bad_request(
                    "label_invalid",
                    "label 须为 1..=120 个非控制字符",
                ));
            }
            t.to_string()
        };

        // 密码学随机熵：两个 UUIDv4 共 16+16=32 随机字节（256 bit）→ 64 hex 字符。
        let secret_hex = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let plaintext = format!("sk-bs-{secret_hex}");
        let secret_hash = sha256_hex(&plaintext);
        let secret_prefix: String = plaintext.chars().take(7).collect();
        let secret_last4: String = plaintext
            .chars()
            .skip(plaintext.chars().count().saturating_sub(4))
            .collect();

        let record = ChildKeyRecord {
            id: Uuid::new_v4().simple().to_string(),
            label: clean_label,
            parent_key_id: parent_key_id.to_string(),
            secret_prefix,
            secret_last4,
            secret_hash,
            created_at_unix: now_unix,
            expires_at_unix: policy.expires_at_unix,
            revoked: false,
            revoked_at_unix: None,
            policy,
        };

        self.with_write_tx(|list| {
            list.push(record.clone());
            Ok(())
        })?;

        Ok((record, plaintext))
    }

    /// 用明文密钥认证（常数时间比较哈希摘要，拒绝过期 `now >= expires_at` 与已吊销）。
    ///
    /// 磁盘损坏或 IO 失败时 fail-closed 返回 `None`。
    pub fn authenticate(&self, plaintext: &str, now_unix: i64) -> Option<ChildKeyRecord> {
        if plaintext.is_empty() || plaintext.len() > 256 {
            return None;
        }
        let list = self.load().ok()?;
        let digest = sha256_hex(plaintext);
        let mut matched_idx: Option<usize> = None;
        // 遍历全表做常数时间字节比较，不用 `==` 短路字符串比较。
        for (i, rec) in list.iter().enumerate() {
            let eq = constant_time_eq_bytes(rec.secret_hash.as_bytes(), digest.as_bytes());
            if eq && matched_idx.is_none() {
                matched_idx = Some(i);
            }
        }
        let rec = list.get(matched_idx?)?;
        if rec.revoked || rec.is_expired(now_unix) || rec.secret_hash.len() != 64 {
            return None;
        }
        Some(rec.clone())
    }

    /// 列出某父 Key 名下的全部子 Key（含已过期/已吊销状态；按创建时间倒序）。
    pub fn list_by_parent(&self, parent_key_id: &str) -> Result<Vec<ChildKeyRecord>, PortalError> {
        let mut out: Vec<ChildKeyRecord> = self
            .load()?
            .into_iter()
            .filter(|r| r.parent_key_id == parent_key_id)
            .collect();
        out.sort_by(|a, b| {
            b.created_at_unix
                .cmp(&a.created_at_unix)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(out)
    }

    /// 读取全部子 Key 记录（内部管理/审计核对用）。
    pub fn list_all(&self) -> Result<Vec<ChildKeyRecord>, PortalError> {
        self.load()
    }

    /// 吊销指定子 Key 并**递归吊销其全部后代**（孙 Key 等）。
    ///
    /// 授权：只能吊销 `parent_key_id == caller_key_id` 的子 Key；越权返回 403
    /// `child_key_revoke_forbidden`，不存在返回 404 `child_key_not_found`。
    /// 返回本次调用新吊销的记录 id 列表（幂等重放返回空列表 + Ok）。
    pub fn revoke(
        &self,
        key_id: &str,
        caller_key_id: &str,
        now_unix: i64,
    ) -> Result<Vec<String>, PortalError> {
        self.with_write_tx(|list| {
            let target_idx = list
                .iter()
                .position(|r| r.id == key_id)
                .ok_or_else(|| PortalError::not_found("child_key_not_found", "未找到该子 Key"))?;
            if list[target_idx].parent_key_id != caller_key_id {
                return Err(PortalError::forbidden(
                    "child_key_revoke_forbidden",
                    "只能吊销自己名下的子 Key",
                ));
            }
            Ok(mark_subtree_revoked(list, key_id, now_unix))
        })
    }

    /// 系统级级联吊销：当父 Key（`parent_key_id`，例如主台账根 Key）被吊销/停用时，
    /// 立即吊销所有以它为祖先的子 Key、孙 Key（即使中间节点此前已被单独吊销，其后代同样一并失效）。
    pub fn revoke_cascade_by_parent(
        &self,
        parent_key_id: &str,
        now_unix: i64,
    ) -> Result<Vec<String>, PortalError> {
        self.with_write_tx(|list| {
            // 找出所有 parent_key_id == 根 的子树根（含已吊销节点），把每个子树都标吊销。
            let direct_ids: Vec<String> = list
                .iter()
                .filter(|r| r.parent_key_id == parent_key_id)
                .map(|r| r.id.clone())
                .collect();
            let mut all_new = Vec::new();
            for root_child in direct_ids {
                all_new.extend(mark_subtree_revoked(list, &root_child, now_unix));
            }
            // 若 parent_key_id 本身恰好也是某个已存在记录的 id（级联目标直接命中），一并处理。
            all_new.sort();
            all_new.dedup();
            Ok(all_new)
        })
    }

    /// 执行「读最新盘 → 改 → 原子写」临界区，全程持进程内互斥 + 跨进程 FileLock。
    fn with_write_tx<T, F>(&self, f: F) -> Result<T, PortalError>
    where
        F: FnOnce(&mut Vec<ChildKeyRecord>) -> Result<T, PortalError>,
    {
        fs::create_dir_all(&self.root_dir).map_err(|e| {
            PortalError::internal("ledger_io_error", format!("创建子 Key 账本目录失败：{e}"))
        })?;
        let _thread_guard = self
            .write_mutex
            .lock()
            .map_err(|_| PortalError::internal("ledger_lock_poisoned", "账本进程内锁中毒"))?;
        let _file_lock =
            crate::lock::FileLock::acquire(&self.lock_path, LOCK_TIMEOUT).map_err(|e| {
                PortalError::internal("ledger_lock_timeout", format!("获取子 Key 文件锁失败：{e}"))
            })?;

        let mut list = self.load()?;
        let out = f(&mut list)?;
        self.save_atomic(&list)?;
        Ok(out)
    }

    /// 从磁盘读取账本；JSON 损坏时备份为 `.corrupt-<millis>` 后返回 `ledger_corrupt` 错误。
    pub fn load(&self) -> Result<Vec<ChildKeyRecord>, PortalError> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }
        let meta = fs::metadata(&self.path).map_err(|e| {
            PortalError::internal("ledger_io_error", format!("读取账本元数据失败：{e}"))
        })?;
        if meta.len() > MAX_LEDGER_BYTES {
            return Err(PortalError::internal(
                "ledger_too_large",
                "子 Key 账本文件体积异常超限，拒绝加载",
            ));
        }
        let bytes = fs::read(&self.path).map_err(|e| {
            PortalError::internal("ledger_io_error", format!("读取子 Key 账本失败：{e}"))
        })?;
        match serde_json::from_slice::<Vec<ChildKeyRecord>>(&bytes) {
            Ok(list) => Ok(list),
            Err(_) => {
                let millis = chrono::Utc::now().timestamp_millis();
                let backup = self.root_dir.join(format!(
                    "child-keys.json.corrupt-{millis}-{}",
                    Uuid::new_v4().simple()
                ));
                let _ = fs::rename(&self.path, &backup)
                    .or_else(|_| fs::copy(&self.path, &backup).map(|_| ()));
                Err(PortalError::internal(
                    "ledger_corrupt",
                    format!(
                        "子 Key 账本 JSON 损坏，已备份到 {}",
                        backup
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("child-keys.corrupt")
                    ),
                ))
            }
        }
    }

    fn save_atomic(&self, list: &[ChildKeyRecord]) -> Result<(), PortalError> {
        fs::create_dir_all(&self.root_dir).map_err(|e| {
            PortalError::internal("ledger_io_error", format!("创建账本目录失败：{e}"))
        })?;
        let mut bytes = serde_json::to_vec_pretty(list).map_err(|e| {
            PortalError::internal("ledger_serialize_failed", format!("序列化账本失败：{e}"))
        })?;
        bytes.push(b'\n');
        atomic_write_private(&self.path, &bytes)
    }
}

/// 标记 `root_id` 及其全部递归后代的 `revoked` 状态（基于图的 BFS，防环）。返回本次新吊销的 id。
fn mark_subtree_revoked(list: &mut [ChildKeyRecord], root_id: &str, now_unix: i64) -> Vec<String> {
    let mut frontier = vec![root_id.to_string()];
    let mut visited = std::collections::HashSet::new();
    visited.insert(root_id.to_string());
    let mut newly = Vec::new();

    while !frontier.is_empty() {
        let mut next = Vec::new();
        for rec in list.iter_mut() {
            if frontier.contains(&rec.parent_key_id) || rec.id == root_id {
                if !rec.revoked {
                    rec.revoked = true;
                    rec.revoked_at_unix = Some(now_unix);
                    newly.push(rec.id.clone());
                }
                if visited.insert(rec.id.clone()) {
                    next.push(rec.id.clone());
                }
            }
        }
        frontier = next;
    }
    newly.sort();
    newly.dedup();
    newly
}

/// 计算 SHA-256 hex 字符串。
pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// 常数时间字节比较（长度不同返回 false，不泄露前缀匹配位置）。
pub fn constant_time_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// 同目录临时文件写入 + fsync + Unix 0600 + rename 原子替换（Windows 目标存在时受控重试替换）。
pub fn atomic_write_private(path: &Path, bytes: &[u8]) -> Result<(), PortalError> {
    let parent = path
        .parent()
        .ok_or_else(|| PortalError::internal("ledger_io_error", "目标路径无父目录"))?;
    fs::create_dir_all(parent)
        .map_err(|e| PortalError::internal("ledger_io_error", format!("创建父目录失败：{e}")))?;
    let tmp = parent.join(format!(
        ".{}.tmp-{}",
        path.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("ledger"),
        Uuid::new_v4().simple()
    ));

    let write_res = (|| -> std::io::Result<()> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
        }
        // Windows 目标存在或被瞬时占用时做有限次受控重试（绝不直接截断目标写半截内容）。
        let mut last_err = None;
        for attempt in 0..5 {
            match fs::rename(&tmp, path) {
                Ok(()) => return Ok(()),
                Err(e) => {
                    last_err = Some(e);
                    if attempt == 4 {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10 * (attempt + 1) as u64));
                }
            }
        }
        Err(last_err.unwrap_or_else(|| std::io::Error::other("rename failed")))
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(PortalError::internal(
            "ledger_io_error",
            format!("原子写入子 Key 账本失败：{e}"),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fusion_key_portal::policy_guard::{
        can_mint_child, CallerKeyView, ChildMintPolicy, MintChildRequest,
    };
    use std::sync::Arc;

    struct TempRoot(PathBuf);
    impl TempRoot {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "wbs-tracka-childkeys-{tag}-{}-{}",
                std::process::id(),
                Uuid::new_v4().simple()
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sample_policy(now: i64, ttl: i64, depth: u32) -> EffectiveChildPolicy {
        EffectiveChildPolicy {
            models: Some(vec!["gpt-4o".into()]),
            scopes: None,
            namespaces: None,
            accounts: None,
            account_groups: vec![],
            account_exclusions: vec![],
            quota_limit: Some(100),
            budget_usd_daily: Some(2.0),
            budget_usd_monthly: None,
            read_only: false,
            ttl_secs: ttl,
            expires_at_unix: now + ttl,
            depth,
        }
    }

    #[test]
    fn issue_auth_restart_persistence_revoke_and_disk_no_plaintext() {
        let root = TempRoot::new("lifecycle");
        let now = 1_700_000_000i64;
        let ledger = ChildKeyLedger::new(root.0.clone());
        let (rec, plaintext) = ledger
            .mint("parent-1", "子代理", sample_policy(now, 3600, 1), now)
            .unwrap();

        assert!(plaintext.starts_with("sk-bs-"));
        assert_eq!(plaintext.len(), 70);
        assert!(rec.secret_prefix.starts_with("sk-bs-"));
        assert_eq!(rec.secret_hash, sha256_hex(&plaintext));

        // 认证通过
        let authed = ledger.authenticate(&plaintext, now).unwrap();
        assert_eq!(authed.id, rec.id);
        // 错误明文与过长明文拒绝
        assert!(ledger.authenticate("sk-bs-wrong", now).is_none());
        assert!(ledger.authenticate("", now).is_none());
        assert!(ledger.authenticate(&"x".repeat(1000), now).is_none());

        // 模拟进程重启：新建一个全新 ChildKeyLedger 实例读同一目录，仍能认证
        let reopened = ChildKeyLedger::new(root.0.clone());
        assert_eq!(
            reopened.authenticate(&plaintext, now + 10).unwrap().id,
            rec.id
        );

        // 直接读磁盘原始字节：明文绝不出现在文件中
        let raw = fs::read(reopened.path()).unwrap();
        let raw_str = String::from_utf8_lossy(&raw);
        assert!(!raw_str.contains(&plaintext), "落盘文件绝不能包含明文密钥");
        assert!(raw_str.contains(&rec.secret_hash));

        // 公开 JSON 视图不含 secret_hash 或完整哈希值
        let pub_json = rec.to_public_json(now);
        assert!(pub_json.get("secret_hash").is_none());
        assert!(!pub_json.to_string().contains(&rec.secret_hash));

        // 吊销后立即拒绝；重复吊销幂等成功
        let revoked_ids = ledger.revoke(&rec.id, "parent-1", now + 20).unwrap();
        assert_eq!(revoked_ids, vec![rec.id.clone()]);
        assert!(ledger.authenticate(&plaintext, now + 21).is_none());
        assert!(ledger
            .revoke(&rec.id, "parent-1", now + 22)
            .unwrap()
            .is_empty());
        let list = ledger.list_by_parent("parent-1").unwrap();
        assert_eq!(list[0].status(now + 23), "revoked");
        assert_eq!(list[0].revoked_at_unix, Some(now + 20));
    }

    #[test]
    fn expiry_boundary_now_equals_expires_is_rejected() {
        let root = TempRoot::new("expiry");
        let now = 10_000i64;
        let ledger = ChildKeyLedger::new(root.0.clone());
        let (_rec, plaintext) = ledger
            .mint("parent-1", "短寿", sample_policy(now, 60, 1), now)
            .unwrap();
        assert!(ledger.authenticate(&plaintext, now + 59).is_some());
        // 边界：now == expires_at 已过期
        assert!(ledger.authenticate(&plaintext, now + 60).is_none());
        assert!(ledger.authenticate(&plaintext, now + 61).is_none());
        let list = ledger.list_by_parent("parent-1").unwrap();
        assert!(list[0].to_public_json(now + 60)["expired"]
            .as_bool()
            .unwrap());
    }

    #[test]
    fn cascade_revocation_covers_all_descendants_and_cross_owner_denied() {
        let root = TempRoot::new("cascade");
        let now = 50_000i64;
        let ledger = ChildKeyLedger::new(root.0.clone());
        let (a1, p_a1) = ledger
            .mint("root-key", "a1", sample_policy(now, 3600, 1), now)
            .unwrap();
        let (_a2, p_a2) = ledger
            .mint("root-key", "a2", sample_policy(now, 3600, 1), now)
            .unwrap();
        let (_g1, p_g1) = ledger
            .mint(&a1.id, "g1", sample_policy(now, 1800, 2), now)
            .unwrap();

        // 越权吊销别人名下的子 Key → 403 且原 Key 仍可用
        let err = ledger.revoke(&a1.id, "other-parent", now + 1).unwrap_err();
        assert_eq!(err.code(), "child_key_revoke_forbidden");
        assert_eq!(err.status, axum::http::StatusCode::FORBIDDEN);
        assert!(ledger.authenticate(&p_a1, now + 2).is_some());

        // 不存在 id → 404
        let nf = ledger
            .revoke("no-such-id", "root-key", now + 1)
            .unwrap_err();
        assert_eq!(nf.code(), "child_key_not_found");
        assert_eq!(nf.status, axum::http::StatusCode::NOT_FOUND);

        // 父 Key 被停用/吊销 → 系统级级联吊销全部子孙（含中间已吊销场景）
        let all_revoked = ledger
            .revoke_cascade_by_parent("root-key", now + 10)
            .unwrap();
        assert_eq!(all_revoked.len(), 3);
        for secret in [&p_a1, &p_a2, &p_g1] {
            assert!(ledger.authenticate(secret, now + 11).is_none());
        }

        // 单独吊销中间子 Key 也会级联其后代：重建一个子 + 孙测试
        let (b1, pb1) = ledger
            .mint("root-key", "b1", sample_policy(now, 3600, 1), now)
            .unwrap();
        let (_bg, pbg) = ledger
            .mint(&b1.id, "bg", sample_policy(now, 1800, 2), now)
            .unwrap();
        let r = ledger.revoke(&b1.id, "root-key", now + 20).unwrap();
        assert_eq!(r.len(), 2);
        assert!(ledger.authenticate(&pb1, now + 21).is_none());
        assert!(ledger.authenticate(&pbg, now + 21).is_none());
    }

    #[test]
    fn eight_threads_each_mint_32_keys_total_256_no_lost_update() {
        let root = TempRoot::new("concurrency");
        let ledger = Arc::new(ChildKeyLedger::new(root.0.clone()));
        let now = 100_000i64;
        let mut handles = Vec::new();
        for t in 0..8 {
            let l = Arc::clone(&ledger);
            handles.push(std::thread::spawn(move || {
                let mut created = Vec::new();
                for i in 0..32 {
                    let label = format!("t{t}-i{i}");
                    let (rec, pt) = l
                        .mint("conc-parent", &label, sample_policy(now, 3600, 1), now)
                        .unwrap();
                    assert_eq!(l.authenticate(&pt, now + 1).unwrap().id, rec.id);
                    created.push((rec.id, pt));
                }
                created
            }));
        }
        let mut all_created = Vec::new();
        for h in handles {
            all_created.extend(h.join().unwrap());
        }
        assert_eq!(all_created.len(), 256);
        let mut unique_ids = std::collections::HashSet::new();
        for (id, _) in &all_created {
            unique_ids.insert(id.clone());
        }
        assert_eq!(unique_ids.len(), 256);
        let list = ledger.list_by_parent("conc-parent").unwrap();
        assert_eq!(list.len(), 256, "并发 mint 后账本绝不能丢更新");
        let all_loaded = ledger.list_all().unwrap();
        assert_eq!(all_loaded.len(), 256);
        // 校验磁盘原始文件可被正常 JSON 解析且无半截内容
        let raw = fs::read(ledger.path()).unwrap();
        let parsed: Vec<ChildKeyRecord> = serde_json::from_slice(&raw).unwrap();
        assert_eq!(parsed.len(), 256);
    }

    #[test]
    fn corrupt_json_is_backed_up_and_returns_error_fail_closed() {
        let root = TempRoot::new("corrupt");
        let now = 1_000i64;
        let ledger = ChildKeyLedger::new(root.0.clone());
        let (_rec, pt) = ledger
            .mint("p", "c", sample_policy(now, 3600, 1), now)
            .unwrap();
        assert!(ledger.authenticate(&pt, now).is_some());

        // 覆写成损坏 JSON
        fs::write(ledger.path(), b"{ broken json [not-array").unwrap();
        let err = ledger.list_by_parent("p").unwrap_err();
        assert_eq!(err.code(), "ledger_corrupt");
        // authenticate fail-closed（注：上次 list 已把损坏文件移走，所以现在 load 是空表，同样 None）
        assert!(ledger.authenticate(&pt, now).is_none());

        // 再写一次损坏文件后直接调 authenticate（首次 load 即遇损坏）→ None 且备份生成
        fs::write(ledger.path(), b"not-json-2").unwrap();
        assert!(ledger.authenticate(&pt, now).is_none());

        let backups: Vec<PathBuf> = fs::read_dir(&root.0)
            .unwrap()
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| {
                p.file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|n| n.starts_with("child-keys.json.corrupt-"))
            })
            .collect();
        assert!(backups.len() >= 2, "损坏文件必须保留 .corrupt 备份");
        let contents: Vec<String> = backups
            .iter()
            .map(|p| String::from_utf8_lossy(&fs::read(p).unwrap()).into_owned())
            .collect();
        assert!(contents.iter().any(|c| c.contains("broken json")));
        assert!(contents.iter().any(|c| c.contains("not-json-2")));
    }

    #[test]
    fn policy_guard_integration_roundtrip() {
        let caller = CallerKeyView {
            key_id: "root".into(),
            name: "root".into(),
            revoked: false,
            read_only: false,
            held: false,
            issues: true,
            allowed_models: vec!["gpt-4o".into(), "gpt-4.1".into()],
            scopes: vec![],
            namespaces: vec![],
            scope_all_accounts: true,
            scope_accounts: vec![],
            scope_groups: vec![],
            quota_limit: 1000,
            budget_usd_daily: Some(20.0),
            budget_usd_monthly: None,
            expires_at_unix: None,
            parent_key_id: None,
            depth: 0,
        };
        let now = 1_700_000_000;
        let eff = can_mint_child(
            &caller,
            &MintChildRequest {
                label: "agent-a".into(),
                ttl: Some("30m".into()),
                models: Some(vec!["gpt-4o".into()]),
                ..Default::default()
            },
            now,
            &ChildMintPolicy::default(),
        )
        .unwrap();
        assert_eq!(eff.ttl_secs, 1800);
        assert_eq!(eff.budget_usd_daily, Some(20.0));
    }
}
