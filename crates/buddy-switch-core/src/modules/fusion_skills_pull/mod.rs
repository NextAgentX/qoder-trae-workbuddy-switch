//! Wave 6 轨道 C：远程技能 `skills.tar.gz` / `.magpie-skills` / `pull.sh` 防误删同步内核。
//!
//! 移植上游 Magpie 固定 SHA `1161d7fa77716470b9113980abd2404f0cfa0b2b` 的
//! `internal/gateway/skills_pull.go`、`skills_pull.sh`、`skills_pull_test.go` 语义：
//!
//! - [`archive`]：手写 USTAR 打包/解析 + `flate2` gzip，技能名/路径过滤、总量预算、
//!   `.magpie-skills` 全量清单（含超限未进包技能）。
//! - [`template`]：上游 `skills_pull.sh` 模板内嵌、`@BASE@` 渲染、base URL 校验。
//! - [`sim`]：跨平台纯 Rust 同步语义模拟器（五大保护分支全复刻）。
//! - [`shell_e2e`]：`#[cfg(unix)]` 真 shell 端到端测试（仅 Linux/macOS 编译执行）。
//!
//! 依赖白名单：`serde`/`serde_json`/`sha2`/`base64`/`flate2`；未使用 `tar`/`hex`/
//! `tempfile`/`regex`/`reqwest` 等规则禁项。

pub mod archive;
pub mod sim;
pub mod template;
pub mod util;

#[cfg(unix)]
#[cfg(test)]
mod shell_e2e;

use std::collections::BTreeMap;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use serde_json::Value;

pub use archive::{
    build_archive, group_entries, parse_archive, gunzip, skill_name_allowed, tar_file_ok,
    ArchiveError, BuiltArchive, SkillInput, TarEntry, SKILLS_ARCHIVE_MAX, SKILLS_ARCHIVE_PATH,
    SKILLS_LEFT_HEADER, SKILLS_LIST_FILE, SKILLS_PULL_PATH,
};
pub use sim::{listed_contains, plan_sync, resolve_dirs, sim_sum, Action, PlanAction, PullMark, SimSkill};
pub use template::{render_pull_script, render_pull_script_raw, skills_base_ok, PULL_SCRIPT};

// ---------------------------------------------------------------------------
// 跨层预览纯函数
// ---------------------------------------------------------------------------

/// 归档构建预览：输入技能 JSON 数组，返回归档字节（base64）、清单、超限名单与双 SHA-256。
///
/// 输入 JSON：
/// ```json
/// [{"name": "deploy", "files": {"SKILL.md": "..."}, "exec": ["scripts/ship.sh"], "missing": false}]
/// ```
pub fn skills_archive_preview(
    skills_json: String,
    max_total_bytes: Option<u64>,
) -> serde_json::Value {
    let parsed: Value = match serde_json::from_str(&skills_json) {
        Ok(v) => v,
        Err(e) => return serde_json::json!({ "error": e.to_string() }),
    };
    let Some(arr) = parsed.as_array() else {
        return serde_json::json!({ "error": "skills_json must be a JSON array" });
    };

    let mut inputs: Vec<SkillInput> = Vec::new();
    for item in arr {
        let name = item.get("name").and_then(|n| n.as_str()).unwrap_or_default();
        let files: BTreeMap<String, Vec<u8>> = item
            .get("files")
            .and_then(|f| f.as_object())
            .map(|o| {
                o.iter()
                    .map(|(k, v)| {
                        (
                            k.clone(),
                            v.as_str().unwrap_or_default().as_bytes().to_vec(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let exec: Vec<String> = item
            .get("exec")
            .and_then(|e| e.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let missing = item
            .get("missing")
            .and_then(|m| m.as_bool())
            .unwrap_or(false);
        inputs.push(SkillInput {
            name: name.to_string(),
            files,
            exec,
            missing,
        });
    }

    match build_archive(&inputs, max_total_bytes) {
        Ok(built) => serde_json::json!({
            "archive_bytes": B64.encode(&built.archive_bytes),
            "skills_list": built.skills_list,
            "left_out": built.left_out,
            "list_sha256": built.list_sha256,
            "archive_sha256": built.archive_sha256,
            "max_total_bytes": max_total_bytes.unwrap_or(SKILLS_ARCHIVE_MAX),
        }),
        Err(e) => serde_json::json!({ "error": e.to_string() }),
    }
}

fn parse_sim_skill(v: &Value) -> SimSkill {
    let files: BTreeMap<String, Vec<u8>> = v
        .get("files")
        .and_then(|f| f.as_object())
        .map(|o| {
            o.iter()
                .map(|(k, val)| {
                    (
                        k.clone(),
                        val.as_str().unwrap_or_default().as_bytes().to_vec(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let mark = v
        .get("mark")
        .and_then(|m| m.as_object())
        .map(|m| PullMark {
            from: m
                .get("from")
                .and_then(|x| x.as_str())
                .unwrap_or_default()
                .to_string(),
            sum: m
                .get("sum")
                .and_then(|x| x.as_str())
                .unwrap_or_default()
                .to_string(),
        });
    let symlink = v
        .get("symlink")
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    SimSkill {
        files,
        mark,
        symlink,
    }
}

/// 同步计划预览：用纯 Rust 模拟器算出 `would_pull / would_remove / would_keep / would_skip`，
/// 不写磁盘。
///
/// `before_tree_json`：`{ "<dir>": { "<skill>": {"files": {...}, "mark": {"from","sum"}|null, "symlink": bool} } }`；
/// `incoming_archive_b64`：归档 `.tar.gz` 的 base64。
pub fn pull_sync_plan_preview(
    before_tree_json: String,
    incoming_archive_b64: String,
    base: String,
    dir: String,
) -> serde_json::Value {
    let decoded = match B64.decode(incoming_archive_b64.as_bytes()) {
        Ok(d) => d,
        Err(e) => return serde_json::json!({ "error": e.to_string() }),
    };
    let entries = match parse_archive(&decoded) {
        Ok(e) => e,
        Err(e) => return serde_json::json!({ "error": e.to_string() }),
    };
    let (incoming_map, listed) = group_entries(&entries);
    let incoming: BTreeMap<String, SimSkill> = incoming_map
        .into_iter()
        .map(|(name, files)| (name, SimSkill::new(files)))
        .collect();

    let before: Value = match serde_json::from_str(&before_tree_json) {
        Ok(v) => v,
        Err(e) => return serde_json::json!({ "error": e.to_string() }),
    };
    let before_dir: BTreeMap<String, SimSkill> = before
        .get(&dir)
        .and_then(|d| d.as_object())
        .map(|o| {
            o.iter()
                .map(|(name, v)| (name.clone(), parse_sim_skill(v)))
                .collect()
        })
        .unwrap_or_default();

    let actions = plan_sync(&before_dir, &incoming, &listed, &base);

    let mut pull = Vec::new();
    let mut remove = Vec::new();
    let mut keep = Vec::new();
    let mut skip = Vec::new();
    for a in actions {
        let item = serde_json::json!({ "skill": a.skill, "reason": a.reason });
        match a.action {
            Action::Pull => pull.push(item),
            Action::Remove => remove.push(item),
            Action::Keep => keep.push(item),
            Action::Skip => skip.push(item),
        }
    }
    serde_json::json!({
        "dir": dir,
        "base": base,
        "listed": listed,
        "would_pull": pull,
        "would_remove": remove,
        "would_keep": keep,
        "would_skip": skip,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_preview_roundtrip() {
        let json = r#"[
            {"name": "deploy", "files": {"SKILL.md": "a1\n"}, "exec": []},
            {"name": "release-notes", "files": {"SKILL.md": "Notes.\n"}, "exec": []}
        ]"#;
        let v = skills_archive_preview(json.to_string(), None);
        assert!(v.get("error").is_none(), "{v}");
        assert_eq!(v["skills_list"], serde_json::json!(["deploy", "release-notes"]));
        assert!(v["archive_sha256"].as_str().unwrap().len() == 64);
        assert!(v["list_sha256"].as_str().unwrap().len() == 64);
        let bytes = B64.decode(v["archive_bytes"].as_str().unwrap()).unwrap();
        assert!(parse_archive(&bytes).is_ok());
    }

    #[test]
    fn plan_preview_canonical_flow() {
        // 先建归档：A、B
        let archive_preview = skills_archive_preview(
            r#"[
                {"name": "A", "files": {"SKILL.md": "a1\n"}},
                {"name": "B", "files": {"SKILL.md": "b1\n"}}
            ]"#
            .to_string(),
            None,
        );
        let b64 = archive_preview["archive_bytes"].as_str().unwrap().to_string();

        let before = serde_json::json!({
            "d": {
                "A": {"files": {"SKILL.md": "a1\n"}, "mark": {"from": "http://host", "sum": "x"}},
                "C": {"files": {"SKILL.md": "mine\n"}, "mark": null}
            }
        })
        .to_string();
        let v = pull_sync_plan_preview(before, b64, "http://host".to_string(), "d".to_string());
        assert!(v.get("error").is_none(), "{v}");
        // C 无 mark，不在任何动作里
        assert!(v["would_keep"].as_array().unwrap().iter().all(|x| x["skill"] != "C"));
        // A mark.sum 是假的 x，本地 sum 不等 → 保留
        assert!(v["would_keep"].as_array().unwrap().iter().any(|x| x["skill"] == "A"));
        assert!(v["would_pull"].as_array().unwrap().iter().any(|x| x["skill"] == "B"));
    }

    #[test]
    fn preview_rejects_bad_json() {
        let v = skills_archive_preview("not json".to_string(), None);
        assert!(v.get("error").is_some());
    }
}
