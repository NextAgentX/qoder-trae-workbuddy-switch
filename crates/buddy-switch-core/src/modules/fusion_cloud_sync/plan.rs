//! 三路（base / local / remote）比对与同步计划生成。
//!
//! 比对规则移植自上游 Magpie：
//! - `internal/davsync/join.go` `differs`（行 251-256）：条目相对基线是否变化；
//!   单侧变化取该侧，双侧变化按内容 / 时间裁决，冲突方保留副本。
//! - `internal/davsync/plan.go` `diffItems`（行 420-437）：新增 / 变更 / 删除三类。
//! - `internal/davsync/davsync.go` 行 10-13：双侧都改时保留较新者，被替换者存副本。
//! - 删改互撞：本内核按任务书红线实现为**冲突保留修改侧**，绝不静默删除改动内容。

use std::collections::BTreeMap;

use super::types::{FileEntry, PlanAction, PlanItem, PutCondition};

/// 一侧条目归一化状态：无记录 / 存活（带摘要）/ 删除墓碑。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Side {
    Absent,
    Alive(String),
    Tombstone,
}

fn side_of(e: Option<&FileEntry>) -> Side {
    match e {
        None => Side::Absent,
        Some(e) if e.deleted => Side::Tombstone,
        Some(e) => Side::Alive(e.digest.clone()),
    }
}

/// 三方比对：给定基线、本地、远端三张条目表，生成逐条目计划（按键排序，确定性）。
pub fn plan(
    base: &BTreeMap<String, FileEntry>,
    local: &BTreeMap<String, FileEntry>,
    remote: &BTreeMap<String, FileEntry>,
) -> Vec<PlanItem> {
    let mut keys: Vec<&String> = base
        .keys()
        .chain(local.keys())
        .chain(remote.keys())
        .collect();
    keys.sort();
    keys.dedup();

    let mut out = Vec::with_capacity(keys.len());
    for key in keys {
        let b = base.get(key);
        let l = local.get(key);
        let r = remote.get(key);
        let item = plan_one(key, b, l, r);
        out.push(item);
    }
    out
}

fn plan_one(key: &str, b: Option<&FileEntry>, l: Option<&FileEntry>, r: Option<&FileEntry>) -> PlanItem {
    let bs = side_of(b);
    let ls = side_of(l);
    let rs = side_of(r);

    let action = match (&ls, &rs) {
        // ---- 两侧都存活 ----
        (Side::Alive(ld), Side::Alive(rd)) => match &bs {
            Side::Absent | Side::Tombstone => {
                if ld == rd {
                    PlanAction::Keep
                } else {
                    PlanAction::ConflictPreserveBoth
                }
            }
            Side::Alive(bd) => {
                if ld == rd {
                    PlanAction::Keep
                } else if ld == bd {
                    PlanAction::PullRemote
                } else if rd == bd {
                    PlanAction::PushLocal
                } else {
                    PlanAction::ConflictPreserveBoth
                }
            }
        },

        // ---- 本地存活，远端无记录 ----
        (Side::Alive(_), Side::Absent) => match &bs {
            Side::Alive(bd) => {
                let ld = digest(l);
                if ld == Some(bd.as_str()) {
                    PlanAction::DeleteLocal
                } else {
                    PlanAction::ConflictDeleteModify
                }
            }
            Side::Absent | Side::Tombstone => PlanAction::PushLocal,
        },

        // ---- 本地存活，远端墓碑 ----
        (Side::Alive(_), Side::Tombstone) => match &bs {
            Side::Alive(bd) => {
                let ld = digest(l);
                if ld == Some(bd.as_str()) {
                    PlanAction::DeleteLocal
                } else {
                    PlanAction::ConflictDeleteModify
                }
            }
            Side::Absent | Side::Tombstone => PlanAction::PushLocal,
        },

        // ---- 远端存活，本地无记录：本地侧删除传播到远端 ----
        (Side::Absent, Side::Alive(_)) => match &bs {
            Side::Alive(bd) => {
                let rd = digest(r);
                if rd == Some(bd.as_str()) {
                    PlanAction::DeleteRemote
                } else {
                    PlanAction::ConflictDeleteModify
                }
            }
            Side::Absent | Side::Tombstone => PlanAction::PullRemote,
        },

        // ---- 远端存活，本地墓碑：本地删除传播到远端 ----
        (Side::Tombstone, Side::Alive(_)) => match &bs {
            Side::Alive(bd) => {
                let rd = digest(r);
                if rd == Some(bd.as_str()) {
                    PlanAction::DeleteRemote
                } else {
                    PlanAction::ConflictDeleteModify
                }
            }
            Side::Absent | Side::Tombstone => PlanAction::PullRemote,
        },

        // ---- 本地无记录，远端墓碑：删除已在远端，本地补齐墓碑 ----
        (Side::Absent, Side::Tombstone) => match &bs {
            Side::Alive(_) => PlanAction::DeleteLocal,
            Side::Absent | Side::Tombstone => PlanAction::Keep,
        },

        // ---- 本地墓碑，远端无记录：本地删除传播到远端 ----
        (Side::Tombstone, Side::Absent) => match &bs {
            Side::Alive(_) => PlanAction::DeleteRemote,
            Side::Absent | Side::Tombstone => PlanAction::Keep,
        },

        // ---- 双侧墓碑：删除收敛，传播剩余一侧 ----
        (Side::Tombstone, Side::Tombstone) => match &bs {
            Side::Alive(_) => PlanAction::DeleteRemote,
            Side::Absent | Side::Tombstone => PlanAction::Keep,
        },

        // ---- 双侧都无记录 ----
        (Side::Absent, Side::Absent) => match &bs {
            Side::Alive(_) => PlanAction::DeleteRemote,
            Side::Absent | Side::Tombstone => PlanAction::Keep,
        },
    };

    let note = note_for(&action, key);
    let mut item = PlanItem::new(key.to_string(), action, note);
    item.local = l.cloned();
    item.remote = r.cloned();
    item
}

fn digest(e: Option<&FileEntry>) -> Option<&str> {
    e.filter(|x| !x.deleted).map(|x| x.digest.as_str())
}

fn note_for(action: &PlanAction, key: &str) -> String {
    match action {
        PlanAction::Keep => format!("{key}: unchanged on both sides"),
        PlanAction::PushLocal => format!("{key}: local-only change pushes to remote"),
        PlanAction::PullRemote => format!("{key}: remote-only change pulls to local"),
        PlanAction::DeleteRemote => format!("{key}: local deletion propagates to remote"),
        PlanAction::DeleteLocal => format!("{key}: remote deletion propagates to local"),
        PlanAction::ConflictPreserveBoth => {
            format!("{key}: both sides changed since baseline; keep both copies, parked")
        }
        PlanAction::ConflictDeleteModify => {
            format!("{key}: deletion conflicts with a modification; modified side kept, tombstone parked")
        }
    }
}

/// 计划中某动作的条目键集合（便于测试与编排统计）。
pub fn keys_with<'a>(plan: &'a [PlanItem], action: &PlanAction) -> Vec<&'a str> {
    plan.iter()
        .filter(|p| &p.action == action)
        .map(|p| p.key.as_str())
        .collect()
}

/// 由读回的远端版本令牌推导条件写：基线 / 无版本 → `CreateOnly`；有版本 →
/// `IfVersionMatch`。对齐上游 S3/WebDAV 写路径：无 etag 用 `If-None-Match: *`，
/// 有 etag 用 `If-Match`（s3.go 行 274-279）。
pub fn condition_for(remote_version: Option<&str>) -> PutCondition {
    match remote_version {
        Some(v) if !v.is_empty() => PutCondition::IfVersionMatch(v.to_string()),
        _ => PutCondition::CreateOnly,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::types::FileEntry;

    fn alive(key: &str, digest: &str) -> FileEntry {
        FileEntry::new(key, digest, digest.len() as u64, "dev", 1)
    }
    fn tomb(key: &str) -> FileEntry {
        FileEntry::tombstone(key, "dev", 1)
    }
    fn map(entries: Vec<FileEntry>) -> BTreeMap<String, FileEntry> {
        entries.into_iter().map(|e| (e.key.clone(), e)).collect()
    }

    #[test]
    fn local_only_new_pushes() {
        let base = map(vec![]);
        let local = map(vec![alive("a.json", "d1")]);
        let remote = map(vec![]);
        let p = plan(&base, &local, &remote);
        assert_eq!(keys_with(&p, &PlanAction::PushLocal), vec!["a.json"]);
    }

    #[test]
    fn remote_only_new_pulls() {
        let base = map(vec![]);
        let local = map(vec![]);
        let remote = map(vec![alive("b.json", "d2")]);
        let p = plan(&base, &local, &remote);
        assert_eq!(keys_with(&p, &PlanAction::PullRemote), vec!["b.json"]);
    }

    #[test]
    fn same_digest_kept() {
        let base = map(vec![alive("a.json", "d1")]);
        let local = map(vec![alive("a.json", "d1")]);
        let remote = map(vec![alive("a.json", "d1")]);
        let p = plan(&base, &local, &remote);
        assert_eq!(keys_with(&p, &PlanAction::Keep), vec!["a.json"]);
    }

    #[test]
    fn local_changed_pushes_remote_unchanged() {
        let base = map(vec![alive("a.json", "d1")]);
        let local = map(vec![alive("a.json", "d2")]);
        let remote = map(vec![alive("a.json", "d1")]);
        let p = plan(&base, &local, &remote);
        assert_eq!(keys_with(&p, &PlanAction::PushLocal), vec!["a.json"]);
    }

    #[test]
    fn remote_changed_pulls_local_unchanged() {
        let base = map(vec![alive("a.json", "d1")]);
        let local = map(vec![alive("a.json", "d1")]);
        let remote = map(vec![alive("a.json", "d3")]);
        let p = plan(&base, &local, &remote);
        assert_eq!(keys_with(&p, &PlanAction::PullRemote), vec!["a.json"]);
    }

    #[test]
    fn both_changed_different_conflict_preserve_both() {
        let base = map(vec![alive("a.json", "d1")]);
        let local = map(vec![alive("a.json", "d2")]);
        let remote = map(vec![alive("a.json", "d3")]);
        let p = plan(&base, &local, &remote);
        assert_eq!(
            keys_with(&p, &PlanAction::ConflictPreserveBoth),
            vec!["a.json"]
        );
    }

    #[test]
    fn both_changed_same_digest_converge_keep() {
        let base = map(vec![alive("a.json", "d1")]);
        let local = map(vec![alive("a.json", "d4")]);
        let remote = map(vec![alive("a.json", "d4")]);
        let p = plan(&base, &local, &remote);
        assert_eq!(keys_with(&p, &PlanAction::Keep), vec!["a.json"]);
    }

    #[test]
    fn both_added_same_content_keep() {
        let base = map(vec![]);
        let local = map(vec![alive("a.json", "d9")]);
        let remote = map(vec![alive("a.json", "d9")]);
        let p = plan(&base, &local, &remote);
        assert_eq!(keys_with(&p, &PlanAction::Keep), vec!["a.json"]);
    }

    #[test]
    fn both_added_different_conflict() {
        let base = map(vec![]);
        let local = map(vec![alive("a.json", "d9")]);
        let remote = map(vec![alive("a.json", "d10")]);
        let p = plan(&base, &local, &remote);
        assert_eq!(
            keys_with(&p, &PlanAction::ConflictPreserveBoth),
            vec!["a.json"]
        );
    }

    #[test]
    fn local_deletion_propagates_to_remote() {
        let base = map(vec![alive("a.json", "d1")]);
        let local = map(vec![tomb("a.json")]);
        let remote = map(vec![alive("a.json", "d1")]);
        let p = plan(&base, &local, &remote);
        assert_eq!(keys_with(&p, &PlanAction::DeleteRemote), vec!["a.json"]);
    }

    #[test]
    fn remote_deletion_propagates_to_local() {
        let base = map(vec![alive("a.json", "d1")]);
        let local = map(vec![alive("a.json", "d1")]);
        let remote = map(vec![tomb("a.json")]);
        let p = plan(&base, &local, &remote);
        assert_eq!(keys_with(&p, &PlanAction::DeleteLocal), vec!["a.json"]);
    }

    #[test]
    fn both_deleted_converge_delete_remote() {
        let base = map(vec![alive("a.json", "d1")]);
        let local = map(vec![tomb("a.json")]);
        let remote = map(vec![tomb("a.json")]);
        let p = plan(&base, &local, &remote);
        assert_eq!(keys_with(&p, &PlanAction::DeleteRemote), vec!["a.json"]);
    }

    #[test]
    fn delete_vs_modify_local_modified_remote_deleted() {
        let base = map(vec![alive("a.json", "d1")]);
        let local = map(vec![alive("a.json", "d2")]);
        let remote = map(vec![tomb("a.json")]);
        let p = plan(&base, &local, &remote);
        assert_eq!(
            keys_with(&p, &PlanAction::ConflictDeleteModify),
            vec!["a.json"]
        );
    }

    #[test]
    fn delete_vs_modify_remote_modified_local_deleted() {
        let base = map(vec![alive("a.json", "d1")]);
        let local = map(vec![tomb("a.json")]);
        let remote = map(vec![alive("a.json", "d3")]);
        let p = plan(&base, &local, &remote);
        assert_eq!(
            keys_with(&p, &PlanAction::ConflictDeleteModify),
            vec!["a.json"]
        );
    }

    #[test]
    fn delete_unchanged_side_against_remote_tombstone_still_propagates() {
        let base = map(vec![alive("a.json", "d1")]);
        let local = map(vec![]);
        let remote = map(vec![tomb("a.json")]);
        let p = plan(&base, &local, &remote);
        assert_eq!(keys_with(&p, &PlanAction::DeleteLocal), vec!["a.json"]);
    }

    #[test]
    fn first_sync_local_nonempty_remote_empty_pushes_everything() {
        let base = map(vec![]);
        let local = map(vec![alive("a.json", "d1"), alive("b.json", "d2")]);
        let remote = map(vec![]);
        let p = plan(&base, &local, &remote);
        assert_eq!(
            keys_with(&p, &PlanAction::PushLocal),
            vec!["a.json", "b.json"]
        );
    }

    #[test]
    fn first_sync_local_empty_remote_nonempty_pulls_everything() {
        let base = map(vec![]);
        let local = map(vec![]);
        let remote = map(vec![alive("c.json", "d7")]);
        let p = plan(&base, &local, &remote);
        assert_eq!(keys_with(&p, &PlanAction::PullRemote), vec!["c.json"]);
    }

    #[test]
    fn plan_is_sorted_by_key() {
        let base = map(vec![]);
        let local = map(vec![alive("z.json", "1"), alive("a.json", "2")]);
        let remote = map(vec![alive("m.json", "3")]);
        let p = plan(&base, &local, &remote);
        let keys: Vec<&str> = p.iter().map(|i| i.key.as_str()).collect();
        assert_eq!(keys, vec!["a.json", "m.json", "z.json"]);
    }

    #[test]
    fn condition_for_maps_version_and_create_only() {
        assert!(matches!(
            condition_for(None),
            PutCondition::CreateOnly
        ));
        assert!(matches!(
            condition_for(Some("")),
            PutCondition::CreateOnly
        ));
        assert_eq!(
            condition_for(Some("etag-7")),
            PutCondition::IfVersionMatch("etag-7".to_string())
        );
    }

    #[test]
    fn tombstone_re_add_after_base_tombstone_pushes() {
        let base = map(vec![tomb("a.json")]);
        let local = map(vec![alive("a.json", "d2")]);
        let remote = map(vec![]);
        let p = plan(&base, &local, &remote);
        assert_eq!(keys_with(&p, &PlanAction::PushLocal), vec!["a.json"]);
    }

    #[test]
    fn absent_local_remote_tombstone_empty_base_kept() {
        let base = map(vec![]);
        let local = map(vec![]);
        let remote = map(vec![tomb("a.json")]);
        let p = plan(&base, &local, &remote);
        assert_eq!(keys_with(&p, &PlanAction::Keep), vec!["a.json"]);
    }

    #[test]
    fn local_tombstone_remote_absent_base_alive_delete_remote() {
        let base = map(vec![alive("a.json", "d1")]);
        let local = map(vec![tomb("a.json")]);
        let remote = map(vec![]);
        let p = plan(&base, &local, &remote);
        assert_eq!(keys_with(&p, &PlanAction::DeleteRemote), vec!["a.json"]);
    }

    #[test]
    fn both_absent_base_alive_cleanup_deletes_remote() {
        let base = map(vec![alive("a.json", "d1")]);
        let local = map(vec![]);
        let remote = map(vec![]);
        let p = plan(&base, &local, &remote);
        assert_eq!(keys_with(&p, &PlanAction::DeleteRemote), vec!["a.json"]);
    }

    #[test]
    fn local_alive_remote_tombstone_empty_base_pushes() {
        let base = map(vec![]);
        let local = map(vec![alive("a.json", "d2")]);
        let remote = map(vec![tomb("a.json")]);
        let p = plan(&base, &local, &remote);
        assert_eq!(keys_with(&p, &PlanAction::PushLocal), vec!["a.json"]);
    }

    #[test]
    fn plan_item_carries_local_and_remote_snapshots() {
        let base = map(vec![]);
        let local = map(vec![alive("a.json", "d1")]);
        let remote = map(vec![alive("b.json", "d2")]);
        let p = plan(&base, &local, &remote);
        let local_item = p.iter().find(|i| i.key == "a.json").unwrap();
        assert_eq!(local_item.local.as_ref().unwrap().digest, "d1");
        assert!(local_item.remote.is_none());
        let remote_item = p.iter().find(|i| i.key == "b.json").unwrap();
        assert!(remote_item.local.is_none());
        assert_eq!(remote_item.remote.as_ref().unwrap().digest, "d2");
    }
}
