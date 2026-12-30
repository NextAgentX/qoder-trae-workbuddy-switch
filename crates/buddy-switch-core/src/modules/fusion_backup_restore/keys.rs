//! `keysHere` 网关 Key 合并（移植自上游 `internal/backup/backup.go` 754–785 行）。
//!
//! 备份的 Key 在前，本机有、备份没见过的 Key（按 id 或 secret 去重）追加在后：
//! 备份持有的同 Key 副本优先。备份没有默认 Key 时，本机默认 Key 仍保持默认
//! （`keepDefault`）；备份自带默认 Key 时，本机旧默认 Key 降级为普通 Key，
//! 其 id 由 `demoted` 返回。

use super::bundle::{Key, SettingsSummary};
use std::collections::HashSet;

/// `keysHere` 的返回值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeysHereOut {
    pub merged: Vec<Key>,
    pub keep_default: bool,
    pub demoted: String,
}

/// 逐行移植上游 `keysHere`。
///
/// - `file`：备份带来的 Key；`here`：本机现有的 Key；
/// - `file_settings`：备份里的设置（可能为 `None`，旧版备份）；
/// - `cur`：本机当前设置（提供本机默认 Key 的 id）。
pub fn keys_here(
    file: &[Key],
    here: &[Key],
    file_settings: Option<&SettingsSummary>,
    cur: &SettingsSummary,
) -> KeysHereOut {
    let mut merged: Vec<Key> = file.to_vec();
    let mut seen: HashSet<String> = HashSet::new();
    let mut file_default = false;

    for k in file {
        seen.insert(k.id.clone());
        if !k.secret.is_empty() {
            seen.insert(k.secret.clone());
        }
        let file_default_id = match file_settings {
            Some(s) => !s.lan_key_id.is_empty() && k.id == s.lan_key_id,
            None => false,
        };
        if k.lan() || file_default_id {
            file_default = true;
        }
    }

    let mut keep_default = false;
    let mut demoted = String::new();

    for k in here {
        if k.secret.is_empty() || seen.contains(&k.id) || seen.contains(&k.secret) {
            continue;
        }
        let is_default = k.lan() || (!cur.lan_key_id.is_empty() && k.id == cur.lan_key_id);
        let mut k = k.clone();
        if is_default {
            if file_default {
                k.lan = Some(false);
                demoted = k.id.clone();
            } else {
                keep_default = true;
            }
        }
        seen.insert(k.id.clone());
        seen.insert(k.secret.clone());
        merged.push(k);
    }

    KeysHereOut {
        merged,
        keep_default,
        demoted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: &str, secret: &str, lan: bool) -> Key {
        Key {
            id: id.to_string(),
            name: None,
            off: None,
            lan: Some(lan),
            secret: secret.to_string(),
            masked: None,
            extra: Default::default(),
        }
    }

    fn settings(lan_id: &str) -> SettingsSummary {
        SettingsSummary {
            lan_key: "cur-secret".to_string(),
            lan_key_id: lan_id.to_string(),
        }
    }

    #[test]
    fn backup_keys_come_first() {
        let file = vec![key("f1", "secret-f", false)];
        let here = vec![key("h1", "secret-h", false)];
        let out = keys_here(&file, &here, None, &settings(""));
        assert_eq!(out.merged.len(), 2);
        assert_eq!(out.merged[0].id, "f1");
        assert_eq!(out.merged[1].id, "h1");
        assert!(!out.keep_default);
        assert_eq!(out.demoted, "");
    }

    #[test]
    fn same_id_backup_wins_local_dropped() {
        let file = vec![key("k", "secret-backup", false)];
        let here = vec![key("k", "secret-local", false)];
        let out = keys_here(&file, &here, None, &settings(""));
        assert_eq!(out.merged.len(), 1);
        assert_eq!(out.merged[0].secret, "secret-backup");
    }

    #[test]
    fn same_secret_dedup_local_dropped() {
        let file = vec![key("f", "same-secret", false)];
        let here = vec![key("h", "same-secret", false)];
        let out = keys_here(&file, &here, None, &settings(""));
        assert_eq!(out.merged.len(), 1);
        assert_eq!(out.merged[0].id, "f");
    }

    #[test]
    fn local_empty_secret_skipped() {
        let file = vec![key("f", "secret-f", false)];
        let here = vec![key("no-secret", "", false)];
        let out = keys_here(&file, &here, None, &settings(""));
        assert_eq!(out.merged.len(), 1);
        assert_eq!(out.merged[0].id, "f");
    }

    #[test]
    fn local_only_secret_key_kept() {
        let file = vec![key("f", "secret-f", false)];
        let here = vec![key("h1", "secret-h1", false), key("h2", "secret-h2", false)];
        let out = keys_here(&file, &here, None, &settings(""));
        assert_eq!(out.merged.len(), 3);
        assert_eq!(out.merged[1].id, "h1");
        assert_eq!(out.merged[2].id, "h2");
    }

    #[test]
    fn backup_no_default_keeps_local_default() {
        let file = vec![key("f", "secret-f", false)];
        let here = vec![key("local-default", "secret-local", true)];
        let cur = settings("local-default");
        let out = keys_here(&file, &here, None, &cur);
        assert!(out.keep_default);
        assert_eq!(out.demoted, "");
        // 本机默认 Key 仍是 LAN
        assert!(out.merged[1].lan.unwrap_or(false));
    }

    #[test]
    fn backup_with_default_demotes_local_default() {
        let file = vec![key("file-default", "secret-f", true)];
        let here = vec![key("local-default", "secret-local", true)];
        let cur = settings("local-default");
        let out = keys_here(&file, &here, None, &cur);
        assert!(!out.keep_default);
        assert_eq!(out.demoted, "local-default");
        let local = &out.merged[1];
        assert!(!local.lan.unwrap_or(true));
    }

    #[test]
    fn file_settings_lan_id_counts_as_file_default() {
        let file = vec![key("file-named", "secret-f", false)];
        let here = vec![key("local-default", "secret-local", false)];
        let cur = settings("local-default");
        let file_settings = SettingsSummary {
            lan_key: "file-secret".to_string(),
            lan_key_id: "file-named".to_string(),
        };
        let out = keys_here(&file, &here, Some(&file_settings), &cur);
        assert_eq!(out.demoted, "local-default");
        assert!(!out.keep_default);
    }

    #[test]
    fn local_non_default_key_not_demoted() {
        let file = vec![key("file-default", "secret-f", true)];
        let here = vec![key("h", "secret-h", false)];
        let cur = settings("local-default");
        let out = keys_here(&file, &here, None, &cur);
        assert_eq!(out.demoted, "");
        assert!(!out.keep_default);
    }
}
