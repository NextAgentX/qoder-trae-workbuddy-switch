//! 纯 Rust 同步语义模拟器（跨平台，Windows 也能跑）。
//!
//! 用内存目录树模型复刻上游 `skills_pull.sh` 的全部判定分支；`sum` 用 SHA-256 摘要
//! 替代 POSIX `cksum`（仅用于纯逻辑状态验证；真实 `cksum` 一致性由 `#[cfg(unix)]`
//! 真 shell 端到端测试在 vm 上验证）。

use std::collections::BTreeMap;

use sha2::Digest as _;

use super::util::sha256_hex;

/// `.magpie-pulled` 标记：`from=<base>` / `sum=<sum>`。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PullMark {
    pub from: String,
    pub sum: String,
}

/// 内存中的一个技能目录。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SimSkill {
    pub files: BTreeMap<String, Vec<u8>>,
    pub mark: Option<PullMark>,
    /// 目标是 symlink（脚本分支 1）。
    pub symlink: bool,
}

impl SimSkill {
    pub fn new(files: BTreeMap<String, Vec<u8>>) -> Self {
        SimSkill {
            files,
            mark: None,
            symlink: false,
        }
    }
}

/// 与上游 `sum()` 等价的确定性摘要：排除 `.magpie-pulled`，按文件名排序后逐条哈希内容。
///
/// 上游：`(cd "$1" && find . -type f ! -name .magpie-pulled -exec cksum {} + | LC_ALL=C sort | cksum)`。
pub fn sim_sum(files: &BTreeMap<String, Vec<u8>>) -> String {
    let mut hasher = sha2::Sha256::new();
    for (name, content) in files {
        if name == ".magpie-pulled" {
            continue;
        }
        hasher.update(name.as_bytes());
        hasher.update(b"\0");
        hasher.update(&(content.len() as u64).to_le_bytes());
        hasher.update(b"\0");
        hasher.update(content);
        hasher.update(b"\n");
    }
    sha256_hex(&hasher.finalize())
}

/// 计划动作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// 拉取 / 覆盖写入。
    Pull,
    /// 远端已删除且与拉取时一致 → 删除。
    Remove,
    /// 保护分支保留。
    Keep,
    /// 内容未变，跳过（脚本静默 continue）。
    Skip,
}

/// 单条同步计划。
#[derive(Clone, Debug)]
pub struct PlanAction {
    pub skill: String,
    pub action: Action,
    pub reason: String,
}

/// `grep -qxF "$1" list`：整行精确、固定字符串匹配。
pub fn listed_contains<S: AsRef<str>>(list: &[S], name: &str) -> bool {
    list.iter().any(|l| l.as_ref() == name)
}

/// 目录选择（对齐脚本 19–27 行）：
/// `MAGPIE_SKILLS_DIRS` 非空 → 冒号分隔列表（空条目跳过）；否则 `$HOME/.agents/skills`，
/// 若 `CLAUDE_CONFIG_DIR`（默认 `$HOME/.claude`）目录存在则追加 `$claude/skills`。
pub fn resolve_dirs(
    magpie_dirs: Option<&str>,
    home: &str,
    claude_config_dir: Option<&str>,
    claude_dir_exists: bool,
) -> Vec<String> {
    if let Some(dirs) = magpie_dirs {
        if !dirs.is_empty() {
            return dirs
                .split(':')
                .filter(|d| !d.is_empty())
                .map(|d| d.to_string())
                .collect();
        }
    }
    let mut out = vec![format!("{home}/.agents/skills")];
    if claude_dir_exists {
        let claude = claude_config_dir
            .map(|c| c.to_string())
            .unwrap_or_else(|| format!("{home}/.claude"));
        out.push(format!("{claude}/skills"));
    }
    out
}

/// 跑一次干跑同步计划（不写磁盘），分支顺序与脚本 70–123 行一致。
pub fn plan_sync<S: AsRef<str>>(
    before: &BTreeMap<String, SimSkill>,
    incoming: &BTreeMap<String, SimSkill>,
    listed: &[S],
    base: &str,
) -> Vec<PlanAction> {
    let mut actions: Vec<PlanAction> = Vec::new();

    // 拉取 / 更新阶段（脚本 70–107 行）
    for (name, new_skill) in incoming {
        let new_sum = sim_sum(&new_skill.files);
        let Some(old) = before.get(name) else {
            actions.push(PlanAction {
                skill: name.clone(),
                action: Action::Pull,
                reason: "new from magpie's Library".to_string(),
            });
            continue;
        };
        if old.symlink {
            actions.push(PlanAction {
                skill: name.clone(),
                action: Action::Keep,
                reason: "a link, not magpie's".to_string(),
            });
            continue;
        }
        let Some(mark) = &old.mark else {
            actions.push(PlanAction {
                skill: name.clone(),
                action: Action::Keep,
                reason: "yours, not pulled from magpie".to_string(),
            });
            continue;
        };
        if mark.from != base {
            actions.push(PlanAction {
                skill: name.clone(),
                action: Action::Keep,
                reason: format!("pulled from {}", mark.from),
            });
            continue;
        }
        if sim_sum(&old.files) != mark.sum {
            actions.push(PlanAction {
                skill: name.clone(),
                action: Action::Keep,
                reason: "changed here since it was pulled".to_string(),
            });
            continue;
        }
        if new_sum == mark.sum {
            actions.push(PlanAction {
                skill: name.clone(),
                action: Action::Skip,
                reason: "already up to date".to_string(),
            });
            continue;
        }
        actions.push(PlanAction {
            skill: name.clone(),
            action: Action::Pull,
            reason: "updated from magpie's Library".to_string(),
        });
    }

    // 清理远端消失技能阶段（脚本 108–123 行）
    for (name, old) in before {
        if old.symlink {
            continue;
        }
        let Some(mark) = &old.mark else { continue };
        if listed_contains(listed, name) || mark.from != base {
            continue;
        }
        if sim_sum(&old.files) != mark.sum {
            actions.push(PlanAction {
                skill: name.clone(),
                action: Action::Keep,
                reason: "gone from magpie's Library, but changed here".to_string(),
            });
            continue;
        }
        actions.push(PlanAction {
            skill: name.clone(),
            action: Action::Remove,
            reason: "gone from magpie's Library".to_string(),
        });
    }

    actions
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(pairs: &[(&str, &str)]) -> BTreeMap<String, Vec<u8>> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), v.as_bytes().to_vec()))
            .collect()
    }

    fn pulled(name_files: &[(&str, &str)], base: &str) -> SimSkill {
        let f = files(name_files);
        let sum = sim_sum(&f);
        SimSkill {
            files: f,
            mark: Some(PullMark {
                from: base.to_string(),
                sum,
            }),
            symlink: false,
        }
    }

    #[test]
    fn hand_placed_c_kept_everywhere() {
        let base = "http://127.0.0.1:8080";
        let mut before: BTreeMap<String, SimSkill> = BTreeMap::new();
        before.insert(
            "C".to_string(),
            SimSkill::new(files(&[("SKILL.md", "mine\n")])),
        );
        let incoming: BTreeMap<String, SimSkill> = BTreeMap::new();
        let actions = plan_sync(&before, &incoming, &[] as &[&str], base);
        // C 无 mark，清理阶段直接跳过；无任何动作
        assert!(actions.is_empty());

        // 第一次拉：A、B 进来，C 仍保留
        let mut incoming2: BTreeMap<String, SimSkill> = BTreeMap::new();
        incoming2.insert(
            "A".to_string(),
            SimSkill::new(files(&[("SKILL.md", "a1\n")])),
        );
        incoming2.insert(
            "B".to_string(),
            SimSkill::new(files(&[("SKILL.md", "b1\n")])),
        );
        let actions2 = plan_sync(&before, &incoming2, &["A", "B", "C"], base);
        let c = actions2.iter().find(|a| a.skill == "C");
        assert!(c.is_none());
        assert!(actions2.iter().any(|a| a.skill == "A" && a.action == Action::Pull));
        assert!(actions2.iter().any(|a| a.skill == "B" && a.action == Action::Pull));
    }

    #[test]
    fn canonical_flow_pull_ab_then_remove_b_keep_c() {
        let base = "http://127.0.0.1:8080";
        let mut before: BTreeMap<String, SimSkill> = BTreeMap::new();
        before.insert("A".to_string(), pulled(&[("SKILL.md", "a1\n")], base));
        before.insert("B".to_string(), pulled(&[("SKILL.md", "b1\n")], base));
        before.insert(
            "C".to_string(),
            SimSkill::new(files(&[("SKILL.md", "mine\n")])),
        );

        // 第二次：远端只剩 D（B、A 消失）
        let mut incoming: BTreeMap<String, SimSkill> = BTreeMap::new();
        incoming.insert(
            "D".to_string(),
            SimSkill::new(files(&[("SKILL.md", "d1\n")])),
        );
        let actions = plan_sync(&before, &incoming, &["D"], base);

        let b = actions.iter().find(|a| a.skill == "B").unwrap();
        assert_eq!(b.action, Action::Remove);
        assert_eq!(b.reason, "gone from magpie's Library");
        let c = actions.iter().find(|a| a.skill == "C");
        assert!(c.is_none());
        let d = actions.iter().find(|a| a.skill == "D").unwrap();
        assert_eq!(d.action, Action::Pull);
        // A 本地改过，sum 与 mark 不一致 → 保留
        let mut a = before.get("A").unwrap().clone();
        a.files.insert("SKILL.md".to_string(), b"local edit\n".to_vec());
        before.insert("A".to_string(), a);
        let actions2 = plan_sync(&before, &incoming, &["D"], base);
        let a2 = actions2.iter().find(|x| x.skill == "A").unwrap();
        assert_eq!(a2.action, Action::Keep);
        assert_eq!(a2.reason, "gone from magpie's Library, but changed here");
    }

    #[test]
    fn oversize_listed_skill_not_removed() {
        let base = "http://127.0.0.1:8080";
        let mut before: BTreeMap<String, SimSkill> = BTreeMap::new();
        before.insert("Big".to_string(), pulled(&[("SKILL.md", "big\n")], base));
        let incoming: BTreeMap<String, SimSkill> = BTreeMap::new();
        // Big 仍在清单（超限未进包）
        let actions = plan_sync(&before, &incoming, &["Big"], base);
        assert!(actions.is_empty());
    }

    #[test]
    fn modified_local_skill_kept_on_update_and_remove() {
        let base = "http://127.0.0.1:8080";
        let mut before: BTreeMap<String, SimSkill> = BTreeMap::new();
        let mut a = pulled(&[("SKILL.md", "a1\n")], base);
        a.files.insert("SKILL.md".to_string(), b"changed\n".to_vec());
        before.insert("A".to_string(), a);

        // 远端更新了 A → 本地改过不覆盖
        let mut incoming: BTreeMap<String, SimSkill> = BTreeMap::new();
        incoming.insert(
            "A".to_string(),
            SimSkill::new(files(&[("SKILL.md", "a2\n")])),
        );
        let actions = plan_sync(&before, &incoming, &["A"], base);
        let aact = actions.iter().find(|x| x.skill == "A").unwrap();
        assert_eq!(aact.action, Action::Keep);
        assert_eq!(aact.reason, "changed here since it was pulled");

        // 远端删除 A → 本地改过保留
        let actions2 = plan_sync(&before, &BTreeMap::new(), &[] as &[&str], base);
        let a2 = actions2.iter().find(|x| x.skill == "A").unwrap();
        assert_eq!(a2.action, Action::Keep);
        assert_eq!(a2.reason, "gone from magpie's Library, but changed here");
    }

    #[test]
    fn symlink_and_other_base_and_unchanged() {
        let base = "http://127.0.0.1:8080";
        let mut before: BTreeMap<String, SimSkill> = BTreeMap::new();
        before.insert(
            "L".to_string(),
            SimSkill {
                files: BTreeMap::new(),
                mark: None,
                symlink: true,
            },
        );
        before.insert(
            "O".to_string(),
            SimSkill {
                files: files(&[("SKILL.md", "other\n")]),
                mark: Some(PullMark {
                    from: "http://nas.local:3425".to_string(),
                    sum: "x".to_string(),
                }),
                symlink: false,
            },
        );
        before.insert("S".to_string(), pulled(&[("SKILL.md", "s1\n")], base));

        let mut incoming: BTreeMap<String, SimSkill> = BTreeMap::new();
        incoming.insert(
            "L".to_string(),
            SimSkill::new(files(&[("SKILL.md", "l\n")])),
        );
        incoming.insert(
            "O".to_string(),
            SimSkill::new(files(&[("SKILL.md", "o\n")])),
        );
        incoming.insert(
            "S".to_string(),
            SimSkill::new(files(&[("SKILL.md", "s1\n")])),
        );
        let actions = plan_sync(&before, &incoming, &["L", "O", "S"], base);
        let l = actions.iter().find(|a| a.skill == "L").unwrap();
        assert_eq!(l.reason, "a link, not magpie's");
        let o = actions.iter().find(|a| a.skill == "O").unwrap();
        assert_eq!(o.reason, "pulled from http://nas.local:3425");
        let s = actions.iter().find(|a| a.skill == "S").unwrap();
        assert_eq!(s.action, Action::Skip);
    }

    #[test]
    fn resolve_dirs_custom_and_default_and_empty_entries() {
        let d = resolve_dirs(Some("/a::/b:"), "/home/u", None, false);
        assert_eq!(d, vec!["/a", "/b"]);
        let d2 = resolve_dirs(None, "/home/u", None, false);
        assert_eq!(d2, vec!["/home/u/.agents/skills"]);
        let d3 = resolve_dirs(None, "/home/u", Some("/opt/claude"), true);
        assert_eq!(d3, vec!["/home/u/.agents/skills", "/opt/claude/skills"]);
        let d4 = resolve_dirs(None, "/home/u", None, true);
        assert_eq!(d4, vec!["/home/u/.agents/skills", "/home/u/.claude/skills"]);
    }

    #[test]
    fn listed_contains_exact_line() {
        let list = vec!["deploy".to_string(), "release-notes".to_string()];
        assert!(listed_contains(&list, "deploy"));
        assert!(!listed_contains(&list, "de"));
        assert!(!listed_contains(&list, "deploy "));
    }

    #[test]
    fn sum_excludes_pulled_mark() {
        let mut f = files(&[("SKILL.md", "a\n")]);
        f.insert(".magpie-pulled".to_string(), b"from=x\nsum=y\n".to_vec());
        let sum_with = sim_sum(&f);
        f.remove(".magpie-pulled");
        let sum_without = sim_sum(&f);
        assert_eq!(sum_with, sum_without);
    }

    #[test]
    fn pull_new_skill_is_pull_action() {
        let base = "http://host";
        let before: BTreeMap<String, SimSkill> = BTreeMap::new();
        let mut incoming: BTreeMap<String, SimSkill> = BTreeMap::new();
        incoming.insert("A".to_string(), SimSkill::new(files(&[("SKILL.md", "a\n")])));
        let actions = plan_sync(&before, &incoming, &["A"], base);
        let a = actions.iter().find(|x| x.skill == "A").unwrap();
        assert_eq!(a.action, Action::Pull);
        assert_eq!(a.reason, "new from magpie's Library");
    }

    #[test]
    fn pull_updated_when_mark_sum_matches_but_incoming_differs() {
        let base = "http://host";
        let mut before: BTreeMap<String, SimSkill> = BTreeMap::new();
        before.insert("A".to_string(), pulled(&[("SKILL.md", "a1\n")], base));
        let mut incoming: BTreeMap<String, SimSkill> = BTreeMap::new();
        incoming.insert("A".to_string(), SimSkill::new(files(&[("SKILL.md", "a2\n")])));
        let actions = plan_sync(&before, &incoming, &["A"], base);
        let a = actions.iter().find(|x| x.skill == "A").unwrap();
        assert_eq!(a.action, Action::Pull);
        assert_eq!(a.reason, "updated from magpie's Library");
    }

    #[test]
    fn hand_placed_kept_on_second_pull() {
        let base = "http://host";
        let mut before: BTreeMap<String, SimSkill> = BTreeMap::new();
        before.insert("C".to_string(), SimSkill::new(files(&[("SKILL.md", "mine\n")])));
        let mut incoming: BTreeMap<String, SimSkill> = BTreeMap::new();
        incoming.insert("A".to_string(), SimSkill::new(files(&[("SKILL.md", "a\n")])));
        let actions = plan_sync(&before, &incoming, &["A", "C"], base);
        assert!(actions.iter().all(|x| x.skill != "C"));
        assert!(actions.iter().any(|x| x.skill == "A" && x.action == Action::Pull));
    }

    #[test]
    fn other_base_skill_not_removed_and_kept_on_pull() {
        let base = "http://host";
        let mut before: BTreeMap<String, SimSkill> = BTreeMap::new();
        before.insert(
            "O".to_string(),
            SimSkill {
                files: files(&[("SKILL.md", "other\n")]),
                mark: Some(PullMark {
                    from: "http://nas".to_string(),
                    sum: "z".to_string(),
                }),
                symlink: false,
            },
        );
        let incoming: BTreeMap<String, SimSkill> = BTreeMap::new();
        let actions = plan_sync(&before, &incoming, &[] as &[&str], base);
        // 别的来源：清理阶段跳过，无动作
        assert!(actions.is_empty());
    }

    #[test]
    fn remote_gone_unchanged_is_removed() {
        let base = "http://host";
        let mut before: BTreeMap<String, SimSkill> = BTreeMap::new();
        before.insert("A".to_string(), pulled(&[("SKILL.md", "a1\n")], base));
        let incoming: BTreeMap<String, SimSkill> = BTreeMap::new();
        let actions = plan_sync(&before, &incoming, &[] as &[&str], base);
        let a = actions.iter().find(|x| x.skill == "A").unwrap();
        assert_eq!(a.action, Action::Remove);
        assert_eq!(a.reason, "gone from magpie's Library");
    }

    #[test]
    fn remote_gone_changed_kept_with_reason() {
        let base = "http://host";
        let mut before: BTreeMap<String, SimSkill> = BTreeMap::new();
        let mut a = pulled(&[("SKILL.md", "a1\n")], base);
        a.files.insert("SKILL.md".to_string(), b"local\n".to_vec());
        before.insert("A".to_string(), a);
        let incoming: BTreeMap<String, SimSkill> = BTreeMap::new();
        let actions = plan_sync(&before, &incoming, &[] as &[&str], base);
        let a = actions.iter().find(|x| x.skill == "A").unwrap();
        assert_eq!(a.action, Action::Keep);
        assert_eq!(a.reason, "gone from magpie's Library, but changed here");
    }

    #[test]
    fn incoming_collision_with_hand_placed_kept() {
        let base = "http://host";
        let mut before: BTreeMap<String, SimSkill> = BTreeMap::new();
        before.insert("A".to_string(), SimSkill::new(files(&[("SKILL.md", "mine\n")])));
        let mut incoming: BTreeMap<String, SimSkill> = BTreeMap::new();
        incoming.insert("A".to_string(), SimSkill::new(files(&[("SKILL.md", "theirs\n")])));
        let actions = plan_sync(&before, &incoming, &["A"], base);
        let a = actions.iter().find(|x| x.skill == "A").unwrap();
        assert_eq!(a.action, Action::Keep);
        assert_eq!(a.reason, "yours, not pulled from magpie");
    }

    #[test]
    fn mixed_actions_in_one_plan() {
        let base = "http://host";
        let mut before: BTreeMap<String, SimSkill> = BTreeMap::new();
        before.insert("Gone".to_string(), pulled(&[("SKILL.md", "g\n")], base));
        before.insert("Kept".to_string(), SimSkill::new(files(&[("SKILL.md", "mine\n")])));
        before.insert("Changed".to_string(), {
            let mut s = pulled(&[("SKILL.md", "c\n")], base);
            s.files.insert("SKILL.md".to_string(), b"edit\n".to_vec());
            s
        });
        let mut incoming: BTreeMap<String, SimSkill> = BTreeMap::new();
        incoming.insert("New".to_string(), SimSkill::new(files(&[("SKILL.md", "n\n")])));
        let actions = plan_sync(&before, &incoming, &["New"], base);
        assert!(actions.iter().any(|x| x.skill == "Gone" && x.action == Action::Remove));
        assert!(actions.iter().any(|x| x.skill == "New" && x.action == Action::Pull));
        // 手放技能无 mark：拉取与清理阶段都不动，不出现在计划里
        assert!(actions.iter().all(|x| x.skill != "Kept"));
        let changed = actions.iter().find(|x| x.skill == "Changed").unwrap();
        assert_eq!(changed.action, Action::Keep);
        assert_eq!(changed.reason, "gone from magpie's Library, but changed here");
    }

    #[test]
    fn empty_before_tree_pulls_everything() {
        let base = "http://host";
        let before: BTreeMap<String, SimSkill> = BTreeMap::new();
        let mut incoming: BTreeMap<String, SimSkill> = BTreeMap::new();
        incoming.insert("A".to_string(), SimSkill::new(files(&[("SKILL.md", "a\n")])));
        incoming.insert("B".to_string(), SimSkill::new(files(&[("SKILL.md", "b\n")])));
        let actions = plan_sync(&before, &incoming, &["A", "B"], base);
        assert_eq!(actions.len(), 2);
        assert!(actions.iter().all(|x| x.action == Action::Pull));
    }

    #[test]
    fn other_base_not_removed_even_if_not_listed() {
        let base = "http://host";
        let mut before: BTreeMap<String, SimSkill> = BTreeMap::new();
        before.insert(
            "O".to_string(),
            SimSkill {
                files: files(&[("SKILL.md", "o\n")]),
                mark: Some(PullMark {
                    from: "http://other".to_string(),
                    sum: sim_sum(&files(&[("SKILL.md", "o\n")])),
                }),
                symlink: false,
            },
        );
        let actions = plan_sync(&before, &BTreeMap::new(), &[] as &[&str], base);
        assert!(actions.is_empty());
    }

    #[test]
    fn symlink_kept_in_pull_pass() {
        let base = "http://host";
        let mut before: BTreeMap<String, SimSkill> = BTreeMap::new();
        before.insert(
            "L".to_string(),
            SimSkill {
                files: BTreeMap::new(),
                mark: None,
                symlink: true,
            },
        );
        let mut incoming: BTreeMap<String, SimSkill> = BTreeMap::new();
        incoming.insert("L".to_string(), SimSkill::new(files(&[("SKILL.md", "l\n")])));
        let actions = plan_sync(&before, &incoming, &["L"], base);
        let l = actions.iter().find(|x| x.skill == "L").unwrap();
        assert_eq!(l.action, Action::Keep);
        assert_eq!(l.reason, "a link, not magpie's");
    }

    #[test]
    fn sim_sum_deterministic_and_content_sensitive() {
        let f1 = files(&[("SKILL.md", "a\n")]);
        let f2 = files(&[("SKILL.md", "a\n")]);
        assert_eq!(sim_sum(&f1), sim_sum(&f2));
        let mut f3 = files(&[("SKILL.md", "b\n")]);
        assert_ne!(sim_sum(&f1), sim_sum(&f3));
        f3.insert("extra".to_string(), b"x".to_vec());
        assert_ne!(sim_sum(&f1), sim_sum(&f3));
    }

    #[test]
    fn resolve_dirs_empty_string_falls_back() {
        let d = resolve_dirs(Some(""), "/home/u", None, false);
        assert_eq!(d, vec!["/home/u/.agents/skills"]);
    }

    #[test]
    fn listed_contains_prefix_and_suffix_not_match() {
        let list = vec!["release-notes".to_string()];
        assert!(!listed_contains(&list, "release"));
        assert!(!listed_contains(&list, "notes"));
        assert!(!listed_contains(&list, "release-notes "));
    }

    #[test]
    fn plan_preserves_branch_order_for_keep_reasons() {
        let base = "http://host";
        let mut before: BTreeMap<String, SimSkill> = BTreeMap::new();
        // symlink 优先于无 mark 判断
        before.insert(
            "L".to_string(),
            SimSkill {
                files: BTreeMap::new(),
                mark: None,
                symlink: true,
            },
        );
        let mut incoming: BTreeMap<String, SimSkill> = BTreeMap::new();
        incoming.insert("L".to_string(), SimSkill::new(files(&[("SKILL.md", "l\n")])));
        let actions = plan_sync(&before, &incoming, &["L"], base);
        assert_eq!(actions[0].reason, "a link, not magpie's");
    }

    #[test]
    fn mark_from_other_base_reason_names_source() {
        let base = "http://host";
        let mut before: BTreeMap<String, SimSkill> = BTreeMap::new();
        before.insert(
            "O".to_string(),
            SimSkill {
                files: files(&[("SKILL.md", "o\n")]),
                mark: Some(PullMark {
                    from: "http://nas.local:3425".to_string(),
                    sum: "s".to_string(),
                }),
                symlink: false,
            },
        );
        let mut incoming: BTreeMap<String, SimSkill> = BTreeMap::new();
        incoming.insert("O".to_string(), SimSkill::new(files(&[("SKILL.md", "o2\n")])));
        let actions = plan_sync(&before, &incoming, &["O"], base);
        let o = actions.iter().find(|x| x.skill == "O").unwrap();
        assert_eq!(o.reason, "pulled from http://nas.local:3425");
    }

    #[test]
    fn unchanged_skill_is_skip_not_pull() {
        let base = "http://host";
        let before: BTreeMap<String, SimSkill> =
            BTreeMap::from([("A".to_string(), pulled(&[("SKILL.md", "a1\n")], base))]);
        let incoming: BTreeMap<String, SimSkill> =
            BTreeMap::from([("A".to_string(), SimSkill::new(files(&[("SKILL.md", "a1\n")])))]);
        let actions = plan_sync(&before, &incoming, &["A"], base);
        let a = actions.iter().find(|x| x.skill == "A").unwrap();
        assert_eq!(a.action, Action::Skip);
    }
}
