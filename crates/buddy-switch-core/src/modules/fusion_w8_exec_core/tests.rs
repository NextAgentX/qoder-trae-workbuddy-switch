//! Wave 8 执行内核测试：CLI 预检 / Relocate 事务 / 深链导入桥。
//!
//! 全部使用隔离临时目录；涉及本机密封落盘的用例通过 `HomeOverrideGuard` 把
//! `BUDDY_SWITCH_HOME` 指向临时目录，不触碰真实 `~/.buddy-switch`。

use base64::engine::Engine as _;
use super::cli_entry::{cli_contract_manifest_json, dispatch_cli, help_asked, run_help_for_args};
use super::deeplink_txn::{
    apply_provider_import_draft, build_provider_import_draft, parse_web_import_fragment,
    resolve_plugin_deeplink_action, ProviderImportDraft,
};
use super::relocate_exec::{
    execute_claude_relocate, execute_with_crash_hook, plan_claude_relocate,
    recover_claude_relocate, undo_claude_relocate, RelocatePlan, RelocateReceipt,
};

use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

fn tmpdir() -> tempfile::TempDir {
    tempfile::tempdir().expect("tempdir")
}

fn v(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| s.to_string()).collect()
}

// ===========================================================================
// CLI 入口
// ===========================================================================

#[cfg(test)]
mod cli_tests {
    use super::*;

    #[test]
    fn help_asked_matrix() {
        // 空参 / 单命令不触发 help。
        assert!(!help_asked(&v(&[])));
        assert!(!help_asked(&v(&["cmd"])));
        // `help` 在下标 0 不是位置 help 词（上游只认 args[1]）。
        assert!(!help_asked(&v(&["help"])));
        // 首个位置参数为 help。
        assert!(help_asked(&v(&["cmd", "help"])));
        // -h / --help 任意位置命中。
        assert!(help_asked(&v(&["cmd", "--help"])));
        assert!(help_asked(&v(&["cmd", "-h"])));
        assert!(help_asked(&v(&["--help"])));
        assert!(help_asked(&v(&["-h"])));
        assert!(help_asked(&v(&["cmd", "x", "--help"])));
        assert!(help_asked(&v(&["cmd", "x", "y", "-h"])));
        // `--` 不终止扫描（上游 help_cli.go 无 `--` 分支）。
        assert!(help_asked(&v(&["cmd", "--", "--help"])));
        assert!(help_asked(&v(&["cmd", "--", "-h"])));
        // 非 help 旗标 / 后续位置 help 不触发。
        assert!(!help_asked(&v(&["cmd", "--verbose"])));
        assert!(!help_asked(&v(&["cmd", "x", "help"])));
        assert!(!help_asked(&v(&["cmd", "--"])));
        assert!(!help_asked(&v(&["--version"])));
        // 代表性子命令路径。
        assert!(help_asked(&v(&["gateway-key", "mask", "--help"])));
        assert!(help_asked(&v(&["provider", "models", "-h"])));
        assert!(help_asked(&v(&["sessions", "search", "--help"])));
    }

    #[test]
    fn dispatch_version_returns_zero() {
        let home = tmpdir();
        for arg in ["--version", "version", "-v"] {
            let mut out = Vec::new();
            let mut err = Vec::new();
            let code = dispatch_cli(&v(&["magpie", arg]), home.path(), &mut out, &mut err);
            assert_eq!(code, 0, "{arg}");
            assert!(String::from_utf8_lossy(&out).contains("workbuddy-switch"));
            assert!(err.is_empty());
        }
    }

    #[test]
    fn dispatch_help_word_prints_root_usage() {
        let home = tmpdir();
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = dispatch_cli(&v(&["magpie", "help"]), home.path(), &mut out, &mut err);
        assert_eq!(code, 0);
        assert!(!out.is_empty());
        assert!(err.is_empty());
    }

    #[test]
    fn dispatch_unknown_command_exit_2() {
        let home = tmpdir();
        for args in [
            v(&["magpie", "serve"]),
            v(&["magpie", "accounts", "add"]),
            v(&["magpie"]),
        ] {
            let mut out = Vec::new();
            let mut err = Vec::new();
            let code = dispatch_cli(&args, home.path(), &mut out, &mut err);
            assert_eq!(code, 2);
            let msg = String::from_utf8_lossy(&err);
            assert!(msg.contains("宿主主程序"), "{msg}");
            assert!(out.is_empty());
        }
    }

    #[test]
    fn dispatch_help_leaves_home_untouched() {
        let home = tmpdir();
        let cases = [
            v(&["magpie", "accounts", "--help"]),
            v(&["magpie", "gateway-key", "issue", "-h"]),
            v(&["magpie", "sessions", "search", "--help"]),
            v(&["magpie", "provider", "models", "--help"]),
        ];
        for args in cases {
            let mut out = Vec::new();
            let mut err = Vec::new();
            let code = dispatch_cli(&args, home.path(), &mut out, &mut err);
            assert_eq!(code, 0);
            assert!(home.path().read_dir().unwrap().next().is_none(), "home 被写入");
        }
    }

    #[test]
    fn dispatch_every_contract_path_help_zero_side_effects() {
        let home = tmpdir();
        let paths = crate::modules::fusion_cli_contract::sandbox::all_command_paths();
        assert!(paths.len() >= 40, "代表性路径不足 40");
        for path in paths {
            let mut args = vec!["magpie".to_string()];
            args.extend(path.iter().cloned());
            args.push("--help".to_string());
            let mut out = Vec::new();
            let mut err = Vec::new();
            let code = dispatch_cli(&args, home.path(), &mut out, &mut err);
            assert_eq!(code, 0, "help 失败: {path:?}");
            assert!(!out.is_empty());
            assert!(home.path().read_dir().unwrap().next().is_none(), "home 被写入: {path:?}");
        }
    }

    #[test]
    fn dispatch_manifest_subcommand_static_and_clean() {
        let home = tmpdir();
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = dispatch_cli(
            &v(&["magpie", "cli-contract-manifest"]),
            home.path(),
            &mut out,
            &mut err,
        );
        assert_eq!(code, 0);
        assert!(err.is_empty());
        assert!(home.path().read_dir().unwrap().next().is_none());
        let manifest: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(manifest["summary"]["commandNodeCount"], json!(121));
        assert_eq!(manifest["summary"]["topLevelFamilyCount"], json!(79));
        assert_eq!(manifest["summary"]["gatewayKeySubcommandCount"], json!(29));
        assert_eq!(manifest["gatewayKey"]["count"], json!(29));
        assert_eq!(manifest["gatewayKey"]["acceptedKeywordCount"], json!(31));
        assert_eq!(manifest["gatewayKey"]["aliases"][0]["canonical"], json!("groups"));
        assert_eq!(manifest["gatewayKey"]["aliases"][0]["alias"], json!("group"));
        assert_eq!(manifest["gatewayKey"]["aliases"][1]["canonical"], json!("redact"));
        assert_eq!(manifest["gatewayKey"]["aliases"][1]["alias"], json!("masking"));
    }

    #[test]
    fn manifest_gateway_key_subgroups_are_source_derived() {
        let manifest = cli_contract_manifest_json();
        let subs = manifest["gatewayKey"]["subcommands"].as_array().unwrap();
        assert_eq!(subs.len(), 29);
        let names: Vec<&str> = subs.iter().filter_map(|s| s["name"].as_str()).collect();
        for expected in [
            "list", "add", "rotate", "remove", "limit", "models", "aliases", "accounts",
            "groups", "key-group", "quotas", "kinds", "concurrency", "sessions", "skydive",
            "tier", "levels", "routing", "redact", "mcp", "access", "admin", "memory",
            "usage", "library", "move", "issue", "issuer", "oidc",
        ] {
            assert!(names.contains(&expected), "缺少 {expected}");
        }
    }

    #[test]
    fn run_help_for_args_falls_back_root_for_unknown() {
        let mut out = Vec::new();
        let code = run_help_for_args(&v(&["no-such-command", "--help"]), &mut out);
        assert_eq!(code, 0);
        assert!(!String::from_utf8_lossy(&out).is_empty());
    }

    #[test]
    fn manifest_commands_array_covers_all_nodes() {
        let manifest = cli_contract_manifest_json();
        let commands = manifest["commands"].as_array().unwrap();
        // 79 顶层族 + 29 gateway-key 子组 = 108 个一级命令节点；
        // summary.commandNodeCount=121 为 golden 全量节点口径（含 gk 二级子命令 12 个），单独核对。
        assert_eq!(commands.len(), 108);
        assert_eq!(manifest["summary"]["commandNodeCount"], json!(121));
        assert_eq!(manifest["summary"]["topLevelFamilyCount"], json!(79));
        assert_eq!(manifest["summary"]["gatewayKeySubcommandCount"], json!(29));
        assert_eq!(manifest["gatewayKey"]["acceptedKeywordCount"], json!(31));
        for entry in commands {
            assert!(entry["args"].is_array());
            assert!(entry["help_args"].is_array());
            assert!(entry["aliases"].is_array());
            assert!(entry.get("category").is_some());
            let help_args: Vec<String> = entry["help_args"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect();
            assert!(help_args.last().unwrap() == "--help");
        }
    }

    #[test]
    fn dispatch_gateway_key_unknown_subcommand_exit_2() {
        let home = tmpdir();
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = dispatch_cli(
            &v(&["magpie", "gateway-key", "no-such-subcommand"]),
            home.path(),
            &mut out,
            &mut err,
        );
        assert_eq!(code, 2);
        assert!(err.is_empty() == false);
        assert!(home.path().read_dir().unwrap().next().is_none());
    }

    #[test]
    fn help_asked_flag_anywhere_and_version_not_help() {
        assert!(help_asked(&v(&["cmd", "x", "-h"])));
        assert!(help_asked(&v(&["--version", "--help"])));
        assert!(!help_asked(&v(&["--version"])));
        assert!(!help_asked(&v(&["version"])));
    }
}

// ===========================================================================
// Relocate 事务
// ===========================================================================

#[cfg(test)]
mod relocate_tests {
    use super::*;
    use crate::modules::fusion_relocate::project_key::claude_project_name;
    use sha2::Digest;

    fn tree_hash(root: &Path) -> (String, usize, u64) {
        let mut hasher = sha2::Sha256::new();
        let mut count = 0usize;
        let mut bytes = 0u64;
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir).unwrap() {
                let entry = entry.unwrap();
                let meta = entry.metadata().unwrap();
                if meta.is_dir() {
                    stack.push(entry.path());
                } else if meta.is_file() {
                    let rel = entry.path().strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                    let b = fs::read(entry.path()).unwrap();
                    hasher.update(rel.as_bytes());
                    hasher.update(b"\0");
                    hasher.update(b.len().to_string().as_bytes());
                    hasher.update(b"\0");
                    hasher.update(&b);
                    count += 1;
                    bytes += b.len() as u64;
                }
            }
        }
        (
            hasher.finalize().iter().map(|b| format!("{b:02x}")).collect(),
            count,
            bytes,
        )
    }

    fn build_source_project(
        projects_root: &Path,
        old_cwd: &str,
        body: &str,
    ) -> Result<PathBuf, String> {
        let slug = claude_project_name(old_cwd).map_err(|e| e.to_string())?;
        let dir = projects_root.join(slug);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let line1 = json!({"type":"user","cwd":old_cwd,"sessionId":"s1","message":{"role":"user","content":body}});
        let line2 = json!({"type":"assistant","cwd":old_cwd,"sessionId":"s1"});
        fs::write(dir.join("session.jsonl"), format!("{line1}\n{line2}\n"))
            .map_err(|e| e.to_string())?;
        let index = json!({
            "originalPath": old_cwd,
            "entries": [{"projectPath": old_cwd, "fullPath": dir.to_string_lossy(), "summary":"keep-me"}]
        });
        let index_bytes = serde_json::to_vec_pretty(&index).map_err(|e| e.to_string())?;
        fs::write(dir.join("sessions-index.json"), index_bytes)
            .map_err(|e| e.to_string())?;
        Ok(dir)
    }

    const OLD_CWD: &str = "/w/projA";
    const NEW_CWD: &str = "/w/projB";
    const BODY: &str = "project at /w/projA/src/main.rs";

    #[test]
    fn plan_populates_fields_and_token() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        let plan = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();
        assert!(!plan.id.is_empty());
        assert_eq!(plan.old_cwd, OLD_CWD);
        assert_eq!(plan.new_cwd, NEW_CWD);
        assert_eq!(plan.file_count, 2);
        assert!(plan.total_bytes > 0);
        assert!(plan.confirm_token.starts_with("w8rl_"));
        assert!(plan.expires_at_ms > 1_000_000);
        assert!(plan.target_dir.contains(&claude_project_name(NEW_CWD).unwrap()));
    }

    #[test]
    fn plan_has_zero_write_side_effect() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        let before = tree_hash(&source);
        let _ = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();
        let after = tree_hash(&source);
        assert_eq!(before, after);
    }

    #[test]
    fn plan_rejects_non_child_directory() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        fs::create_dir_all(&projects).unwrap();
        let outside = root.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        let err = plan_claude_relocate(&outside, &projects, NEW_CWD, 1_000_000, 60_000).unwrap_err();
        assert!(err.contains("projects_root") || err.contains("直接子目录"), "{err}");
    }

    #[test]
    fn plan_rejects_reserved_directory_name() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        let reserved = projects.join(".relocate-backup");
        fs::create_dir_all(&reserved).unwrap();
        let err = plan_claude_relocate(&reserved, &projects, NEW_CWD, 1_000_000, 60_000).unwrap_err();
        assert!(err.contains("保留"), "{err}");
    }

    #[test]
    fn plan_rejects_target_already_nonempty() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        let target = projects.join(claude_project_name(NEW_CWD).unwrap());
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("existing.jsonl"), "{}").unwrap();
        let err = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap_err();
        assert!(err.contains("非空"), "{err}");
    }

    #[test]
    fn plan_slug_matches_upstream_rule() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        let plan = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();
        let expected = claude_project_name(NEW_CWD).unwrap();
        assert!(plan.target_dir.ends_with(&expected));
    }

    #[test]
    fn plan_rejects_empty_new_cwd() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        assert!(plan_claude_relocate(&source, &projects, "  ", 1_000_000, 60_000).is_err());
    }

    #[test]
    fn execute_happy_path_transforms_cwd_and_index() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        let backup = root.path().join("backup");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        let plan = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();
        let receipt = execute_claude_relocate(&plan, &plan.confirm_token, &projects, &backup, 1_000_000).unwrap();

        assert!(!source.exists(), "源目录应已删除");
        let target = PathBuf::from(&plan.target_dir);
        assert!(target.exists());
        // 目标 JSONL 顶层 cwd 全部为 new_cwd。
        for entry in fs::read_dir(&target).unwrap() {
            let p = entry.unwrap().path();
            if p.extension().map(|e| e == "jsonl").unwrap_or(false) {
                let text = fs::read_to_string(&p).unwrap();
                for line in text.lines() {
                    if line.trim().is_empty() { continue; }
                    let row: serde_json::Map<String, Value> = serde_json::from_str(line).unwrap();
                    assert_eq!(row.get("cwd").and_then(|v| v.as_str()), Some(NEW_CWD));
                }
            }
        }
        // 正文里的旧路径字符串不得被改动。
        let jsonl = fs::read_to_string(target.join("session.jsonl")).unwrap();
        assert!(jsonl.contains(BODY));
        // 索引字段更新。
        let index: Value = serde_json::from_slice(&fs::read(target.join("sessions-index.json")).unwrap()).unwrap();
        assert_eq!(index["originalPath"], json!(NEW_CWD));
        assert_eq!(index["entries"][0]["projectPath"], json!(NEW_CWD));
        assert_eq!(index["entries"][0]["fullPath"], json!(target.to_string_lossy()));
        assert_eq!(index["entries"][0]["summary"], json!("keep-me"));
        assert_eq!(receipt.file_count, plan.file_count);
        assert!(!receipt.undone);
    }

    #[test]
    fn execute_rejects_token_mismatch() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        let backup = root.path().join("backup");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        let plan = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();
        let err = execute_claude_relocate(&plan, "w8rl_wrong", &projects, &backup, 1_000_000).unwrap_err();
        assert!(err.contains("token_mismatch"), "{err}");
        assert!(source.exists());
    }

    #[test]
    fn execute_rejects_expired_token() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        let backup = root.path().join("backup");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        let plan = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();
        let err = execute_claude_relocate(&plan, &plan.confirm_token, &projects, &backup, 2_000_000).unwrap_err();
        assert!(err.contains("expired"), "{err}");
        assert!(source.exists());
    }

    #[test]
    fn execute_rejects_toctou_tamper() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        let backup = root.path().join("backup");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        let plan = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();
        // 预览后改动源文件。
        fs::write(source.join("session.jsonl"), "tampered").unwrap();
        let err = execute_claude_relocate(&plan, &plan.confirm_token, &projects, &backup, 1_000_000).unwrap_err();
        assert!(err.contains("plan_changed"), "{err}");
        assert!(source.exists());
    }

    #[test]
    fn execute_aborts_on_malformed_jsonl() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        let backup = root.path().join("backup");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        fs::write(source.join("bad.jsonl"), "{not-json").unwrap();
        let plan = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();
        let err = execute_claude_relocate(&plan, &plan.confirm_token, &projects, &backup, 1_000_000).unwrap_err();
        assert!(err.contains("非法 transcript") || err.contains("JSON"), "{err}");
        assert!(source.exists(), "中止后源目录必须保留");
    }

    #[test]
    fn execute_receipt_and_backup_layout() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        let backup = root.path().join("backup");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        let plan = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();
        let receipt = execute_claude_relocate(&plan, &plan.confirm_token, &projects, &backup, 1_000_000).unwrap();
        assert!(PathBuf::from(&receipt.backup_dir).exists());
        assert!(backup.join(format!("receipt-{}.json", receipt.id)).exists());
        assert_eq!(receipt.files.len(), plan.file_count);
        assert_eq!(receipt.total_bytes, plan.total_bytes);
    }

    #[test]
    fn token_binds_plan_fields() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        let mut plan = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();
        plan.new_cwd = "/w/evil".to_string();
        let backup = root.path().join("backup");
        let err = execute_claude_relocate(&plan, &plan.confirm_token, &projects, &backup, 1_000_000).unwrap_err();
        assert!(err.contains("token_mismatch"), "{err}");
    }

    // ---- 崩溃恢复（4 个真实子进程 exit(137) 阶段）----

    fn crash_recover_common(stage: &str) {
        let root = tmpdir();
        let projects = root.path().join("projects");
        let backup = root.path().join("backup");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        let original_hash = tree_hash(&source);
        let plan = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();

        let config = json!({
            "plan": serde_json::to_value(&plan).unwrap(),
            "projects_root": projects.to_string_lossy(),
            "backup_root": backup.to_string_lossy(),
            "now_ms": 1_000_000,
        });
        let config_path = root.path().join("crash-config.json");
        fs::write(&config_path, serde_json::to_vec(&config).unwrap()).unwrap();

        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
        cmd.args(["w8_crash_child_harness", "--nocapture"]);
        cmd.env("W8_CRASH_CHILD", "1");
        cmd.env("W8_CRASH_STAGE", stage);
        cmd.env("W8_CRASH_CONFIG", &config_path);
        let out = cmd.output().expect("拉起崩溃子进程");
        assert_eq!(
            out.status.code(),
            Some(137),
            "子进程应被 kill -9（137），stdout: {}，stderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );

        let items = recover_claude_relocate(&projects, &backup).unwrap();
        assert_eq!(items.len(), 1, "应有 1 条恢复记录");
        let item = &items[0];
        let expected_status = match stage {
            "after_backup" => "backup_done",
            "after_staging" => "staging_ready",
            "after_target_placed" => "target_placed",
            _ => "source_removed",
        };
        assert_eq!(item.journal_status, expected_status);

        // 不变量：源目录字节完整；目标 / 半成品暂存已清理。
        assert!(source.exists(), "源目录应保留");
        let after_hash = tree_hash(&source);
        assert_eq!(original_hash, after_hash, "源目录字节被破坏");
        let target = PathBuf::from(&plan.target_dir);
        assert!(!target.exists(), "半成品目标应被清理");
        let staging = backup.join(format!("txn-{}", plan.id)).join("staging-target");
        assert!(!staging.exists(), "暂存目录应被清理");
    }

    #[test]
    fn crash_recover_after_backup() {
        crash_recover_common("after_backup");
    }

    #[test]
    fn crash_recover_after_staging() {
        crash_recover_common("after_staging");
    }

    #[test]
    fn crash_recover_after_target_placed() {
        crash_recover_common("after_target_placed");
    }

    #[test]
    fn crash_recover_after_source_removed_restores_bytes() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        let backup = root.path().join("backup");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        let original = tree_hash(&source);
        let plan = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();

        let config = json!({
            "plan": serde_json::to_value(&plan).unwrap(),
            "projects_root": projects.to_string_lossy(),
            "backup_root": backup.to_string_lossy(),
            "now_ms": 1_000_000,
        });
        let config_path = root.path().join("crash-config.json");
        fs::write(&config_path, serde_json::to_vec(&config).unwrap()).unwrap();

        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
        cmd.args(["w8_crash_child_harness", "--nocapture"]);
        cmd.env("W8_CRASH_CHILD", "1");
        cmd.env("W8_CRASH_STAGE", "after_source_removed");
        cmd.env("W8_CRASH_CONFIG", &config_path);
        let out = cmd.output().expect("拉起崩溃子进程");
        assert_eq!(out.status.code(), Some(137), "子进程 stderr: {}", String::from_utf8_lossy(&out.stderr));

        let items = recover_claude_relocate(&projects, &backup).unwrap();
        assert_eq!(items.len(), 1);
        assert!(items[0].source_restored);
        assert!(source.exists());
        assert_eq!(original, tree_hash(&source), "还原后字节须与原始一致");
        assert!(!PathBuf::from(&plan.target_dir).exists());
    }

    #[test]
    fn recovery_then_reexecute_succeeds() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        let backup = root.path().join("backup");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        let plan = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();

        let config = json!({
            "plan": serde_json::to_value(&plan).unwrap(),
            "projects_root": projects.to_string_lossy(),
            "backup_root": backup.to_string_lossy(),
            "now_ms": 1_000_000,
        });
        let config_path = root.path().join("crash-config.json");
        fs::write(&config_path, serde_json::to_vec(&config).unwrap()).unwrap();
        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
        cmd.args(["w8_crash_child_harness", "--nocapture"]);
        cmd.env("W8_CRASH_CHILD", "1");
        cmd.env("W8_CRASH_STAGE", "after_backup");
        cmd.env("W8_CRASH_CONFIG", &config_path);
        let out = cmd.output().expect("拉起崩溃子进程");
        assert_eq!(out.status.code(), Some(137), "子进程 stderr: {}", String::from_utf8_lossy(&out.stderr));

        recover_claude_relocate(&projects, &backup).unwrap();

        // 恢复后重新预览并正常搬迁。
        let plan2 = plan_claude_relocate(&source, &projects, NEW_CWD, 2_000_000, 60_000).unwrap();
        let receipt = execute_claude_relocate(&plan2, &plan2.confirm_token, &projects, &backup, 2_000_000).unwrap();
        assert!(receipt.id == plan2.id);
        assert!(!source.exists());
    }

    #[test]
    fn recover_empty_backup_root_is_noop() {
        let root = tmpdir();
        let none_dir = root.path().join("none");
        let items = recover_claude_relocate(root.path(), &none_dir).unwrap();
        assert!(items.is_empty());
    }

    #[test]
    fn committed_journal_is_skipped_by_recovery() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        let backup = root.path().join("backup");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        let plan = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();
        execute_claude_relocate(&plan, &plan.confirm_token, &projects, &backup, 1_000_000).unwrap();
        let items = recover_claude_relocate(&projects, &backup).unwrap();
        assert!(items.is_empty());
    }

    #[test]
    fn undo_restores_original_bytes_and_target_gone() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        let backup = root.path().join("backup");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        let original = tree_hash(&source);
        let plan = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();
        let receipt = execute_claude_relocate(&plan, &plan.confirm_token, &projects, &backup, 1_000_000).unwrap();
        let receipt_path = backup.join(format!("receipt-{}.json", receipt.id));
        let report = undo_claude_relocate(&receipt_path, &projects, &backup).unwrap();
        assert!(report.source_restored);
        assert!(report.target_removed);
        assert!(source.exists());
        assert_eq!(original, tree_hash(&source));
        assert!(!PathBuf::from(&plan.target_dir).exists());
        // 回执标记 undone。
        let updated: RelocateReceipt = serde_json::from_slice(&fs::read(&receipt_path).unwrap()).unwrap();
        assert!(updated.undone);
    }

    #[test]
    fn undo_refuses_when_source_already_exists() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        let backup = root.path().join("backup");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        let plan = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();
        let receipt = execute_claude_relocate(&plan, &plan.confirm_token, &projects, &backup, 1_000_000).unwrap();
        // 源目录被用户重建 → 撤销拒绝覆盖。
        fs::create_dir_all(&source).unwrap();
        let receipt_path = backup.join(format!("receipt-{}.json", receipt.id));
        let err = undo_claude_relocate(&receipt_path, &projects, &backup).unwrap_err();
        assert!(err.contains("undo_refused"), "{err}");
    }

    #[test]
    fn undo_refuses_when_target_has_new_file() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        let backup = root.path().join("backup");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        let plan = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();
        let receipt = execute_claude_relocate(&plan, &plan.confirm_token, &projects, &backup, 1_000_000).unwrap();
        let target = PathBuf::from(&plan.target_dir);
        fs::write(target.join("user-new-file.txt"), "user").unwrap();
        let receipt_path = backup.join(format!("receipt-{}.json", receipt.id));
        let err = undo_claude_relocate(&receipt_path, &projects, &backup).unwrap_err();
        assert!(err.contains("新增文件"), "{err}");
        assert!(target.exists(), "含新文件的目标目录不得被删除");
    }

    #[test]
    fn plan_rejects_missing_source_dir() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        fs::create_dir_all(&projects).unwrap();
        let missing = projects.join("does-not-exist");
        assert!(plan_claude_relocate(&missing, &projects, NEW_CWD, 1_000_000, 60_000).is_err());
    }

    #[test]
    fn recovery_is_idempotent() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        let backup = root.path().join("backup");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        let plan = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();

        let config = json!({
            "plan": serde_json::to_value(&plan).unwrap(),
            "projects_root": projects.to_string_lossy(),
            "backup_root": backup.to_string_lossy(),
            "now_ms": 1_000_000,
        });
        let config_path = root.path().join("crash-config.json");
        fs::write(&config_path, serde_json::to_vec(&config).unwrap()).unwrap();
        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
        cmd.args(["w8_crash_child_harness", "--nocapture"]);
        cmd.env("W8_CRASH_CHILD", "1");
        cmd.env("W8_CRASH_STAGE", "after_backup");
        cmd.env("W8_CRASH_CONFIG", &config_path);
        let out = cmd.output().expect("拉起崩溃子进程");
        assert_eq!(out.status.code(), Some(137));

        let first = recover_claude_relocate(&projects, &backup).unwrap();
        assert_eq!(first.len(), 1);
        // 第二次恢复必须幂等：不再产生新记录。
        let second = recover_claude_relocate(&projects, &backup).unwrap();
        assert!(second.is_empty());
        assert!(source.exists());
    }

    #[test]
    fn backup_src_preserves_original_bytes() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        let backup = root.path().join("backup");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        let original = fs::read(source.join("session.jsonl")).unwrap();
        let plan = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();
        let receipt = execute_claude_relocate(&plan, &plan.confirm_token, &projects, &backup, 1_000_000).unwrap();
        let backup_src = PathBuf::from(&receipt.backup_dir);
        let backed = fs::read(backup_src.join("session.jsonl")).unwrap();
        assert_eq!(original, backed, "备份必须是原始字节（含旧 cwd 与正文路径串）");
        assert!(String::from_utf8_lossy(&backed).contains(OLD_CWD));
    }

    #[test]
    fn relocate_then_undo_then_relocate_succeeds() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        let backup = root.path().join("backup");
        fs::create_dir_all(&projects).unwrap();
        let source = build_source_project(&projects, OLD_CWD, BODY).unwrap();
        let plan = plan_claude_relocate(&source, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();
        let receipt = execute_claude_relocate(&plan, &plan.confirm_token, &projects, &backup, 1_000_000).unwrap();
        let receipt_path = backup.join(format!("receipt-{}.json", receipt.id));
        undo_claude_relocate(&receipt_path, &projects, &backup).unwrap();

        let plan2 = plan_claude_relocate(&source, &projects, NEW_CWD, 2_000_000, 60_000).unwrap();
        let receipt2 = execute_claude_relocate(&plan2, &plan2.confirm_token, &projects, &backup, 2_000_000).unwrap();
        assert!(!source.exists());
        assert!(PathBuf::from(&receipt2.target_dir).exists());
    }

    #[test]
    fn index_keeps_unknown_fields() {
        let root = tmpdir();
        let projects = root.path().join("projects");
        let backup = root.path().join("backup");
        fs::create_dir_all(&projects).unwrap();
        let slug = claude_project_name(OLD_CWD).unwrap();
        let dir = projects.join(&slug);
        fs::create_dir_all(&dir).unwrap();
        let line = json!({"type":"user","cwd":OLD_CWD,"sessionId":"s1"});
        fs::write(dir.join("session.jsonl"), format!("{line}\n")).unwrap();
        let index = json!({
            "originalPath": OLD_CWD,
            "env": "staging",
            "entries": [{"projectPath": OLD_CWD, "fullPath": dir.to_string_lossy(), "note": "keep-me"}]
        });
        fs::write(dir.join("sessions-index.json"), serde_json::to_vec_pretty(&index).unwrap()).unwrap();

        let plan = plan_claude_relocate(&dir, &projects, NEW_CWD, 1_000_000, 60_000).unwrap();
        execute_claude_relocate(&plan, &plan.confirm_token, &projects, &backup, 1_000_000).unwrap();
        let target = PathBuf::from(&plan.target_dir);
        let out: Value = serde_json::from_slice(&fs::read(target.join("sessions-index.json")).unwrap()).unwrap();
        assert_eq!(out["env"], json!("staging"));
        assert_eq!(out["entries"][0]["note"], json!("keep-me"));
    }

    // ---- 崩溃子进程钩子（正常套件运行时秒过）----

    #[test]
    fn w8_crash_child_harness() {
        if std::env::var("W8_CRASH_CHILD").unwrap_or_default() != "1" {
            return;
        }
        let stage = std::env::var("W8_CRASH_STAGE").unwrap();
        let cfg_path = std::env::var("W8_CRASH_CONFIG").unwrap();
        let cfg: Value = serde_json::from_slice(&fs::read(cfg_path).unwrap()).unwrap();
        let plan: RelocatePlan = serde_json::from_value(cfg["plan"].clone()).unwrap();
        let projects_root = PathBuf::from(cfg["projects_root"].as_str().unwrap());
        let backup_root = PathBuf::from(cfg["backup_root"].as_str().unwrap());
        let now_ms = cfg["now_ms"].as_i64().unwrap();
        let hook = move |s: &str| {
            if s == stage {
                std::process::exit(137);
            }
        };
        let _ = execute_with_crash_hook(
            &plan,
            &plan.confirm_token,
            &projects_root,
            &backup_root,
            now_ms,
            Some(&hook),
        );
    }
}

// ===========================================================================
// 深链导入事务 / fragment 桥
// ===========================================================================

#[cfg(test)]
mod deeplink_tests {
    use super::*;

    fn isolated_home() -> (
        tempfile::TempDir,
        tempfile::TempDir,
        crate::modules::config::HomeOverrideGuard,
    ) {
        let home = tmpdir();
        let store = tmpdir();
        let guard = crate::modules::config::HomeOverrideGuard::set(home.path());
        (home, store, guard)
    }

    #[test]
    fn build_magpie_provider_draft_maps_fields() {
        let draft = build_provider_import_draft(
            "magpie://provider?name=demo&key=sk-abc12345&chat=https://api.example.com/chat&models=claude-opus",
        )
        .unwrap();
        assert_eq!(draft.name, "demo");
        assert_eq!(draft.client, "magpie");
        assert_eq!(draft.base_url, "https://api.example.com/chat");
        assert_eq!(draft.api_key.as_deref(), Some("sk-abc12345"));
        assert_eq!(draft.model.as_deref(), Some("claude-opus"));
    }

    #[test]
    fn build_magpie_preset_fallback_name() {
        let draft = build_provider_import_draft("magpie://provider?preset=deepseek&website=https://d.example.com").unwrap();
        assert_eq!(draft.name, "deepseek");
        assert_eq!(draft.base_url, "https://d.example.com");
        assert!(draft.api_key.is_none());
    }

    #[test]
    fn build_ccswitch_provider_draft_maps_fields() {
        let draft = build_provider_import_draft(
            "ccswitch://v1/import?resource=provider&app=workbuddy&name=cc-demo&homepage=https://cc.example.com&apiKey=sk-cc-key&model=wb-model",
        )
        .unwrap();
        assert_eq!(draft.name, "cc-demo");
        assert_eq!(draft.client, "workbuddy");
        assert_eq!(draft.base_url, "https://cc.example.com");
        assert_eq!(draft.api_key.as_deref(), Some("sk-cc-key"));
        assert_eq!(draft.model.as_deref(), Some("wb-model"));
    }

    #[test]
    fn build_rejects_remote_config_url() {
        let err = build_provider_import_draft(
            "ccswitch://v1/import?resource=provider&app=workbuddy&name=x&configUrl=https://remote.example.com/cfg.json",
        )
        .unwrap_err();
        assert!(err.contains("unsupported_config_url"), "{err}");
    }

    #[test]
    fn build_mcp_draft_marked_kind_mcp() {
        let draft = build_provider_import_draft(
            "ccswitch://v1/import?resource=mcp&apps=workbuddy&config=eyJzZXJ2ZXJzOnt9fQ==",
        )
        .unwrap();
        assert_eq!(draft.client, "mcp");
        assert_eq!(draft.extra["kind"], json!("mcp"));
        assert_eq!(draft.extra["dangerousCommand"], json!(true));
        assert!(draft.api_key.is_none());
    }

    #[test]
    fn redacted_preview_masks_api_key() {
        let draft = ProviderImportDraft {
            name: "n".into(),
            client: "magpie".into(),
            base_url: "https://x".into(),
            api_key: Some("sk-secret-12345".into()),
            model: None,
            extra: json!({ "usageApiKey": "leak" }),
        };
        let preview = draft.redacted_preview_json();
        assert_eq!(preview["api_key"], json!("***"));
        assert_eq!(preview["extra"]["usageApiKey"], json!("***"));
        assert!(!preview.to_string().contains("sk-secret-12345"));
        let no_key = ProviderImportDraft { api_key: None, ..draft };
        assert_eq!(no_key.redacted_preview_json()["api_key"], Value::Null);
    }

    #[test]
    fn audit_plaintext_secret_detection() {
        let draft = ProviderImportDraft {
            name: "n".into(),
            client: "magpie".into(),
            base_url: "https://x".into(),
            api_key: Some("sk-x".into()),
            model: None,
            extra: json!({}),
        };
        assert!(draft.contains_plaintext_secret_json());
        let preview = draft.redacted_preview_json();
        assert!(!preview.to_string().contains("sk-x"));
    }

    #[test]
    fn apply_preview_writes_nothing() {
        let (_home, store, _guard) = isolated_home();
        let draft = build_provider_import_draft("magpie://provider?name=demo&key=sk-1").unwrap();
        let result = apply_provider_import_draft(&draft, store.path(), false, false).unwrap();
        assert_eq!(result["confirmed"], json!(false));
        assert_eq!(result["imported"], json!(false));
        assert!(!store.path().join("fusion-deeplink").exists());
        assert!(result["preview"]["api_key"] == json!("***"));
    }

    #[test]
    fn apply_confirm_writes_sealed_file_and_reads_back() {
        let (_home, store, _guard) = isolated_home();
        let draft = build_provider_import_draft("magpie://provider?name=demo&key=sk-secret-999&chat=https://api.example.com").unwrap();
        let result = apply_provider_import_draft(&draft, store.path(), true, false).unwrap();
        assert_eq!(result["imported"], json!(true));
        assert!(result["path"].as_str().unwrap().ends_with("providers.json.enc"));
        assert!(!result.to_string().contains("sk-secret-999"));
        // 信封内密文：文件内容不得含明文密钥。
        let sealed = fs::read(store.path().join("fusion-deeplink").join("providers.json.enc")).unwrap();
        assert!(!String::from_utf8_lossy(&sealed).contains("sk-secret-999"));
    }

    #[test]
    fn apply_idempotent_upsert_and_overwrite_guard() {
        let (_home, store, _guard) = isolated_home();
        let draft = build_provider_import_draft("magpie://provider?name=demo&key=sk-1&chat=https://a").unwrap();
        apply_provider_import_draft(&draft, store.path(), true, false).unwrap();
        // 同名同 base_url 重复导入：overwrite=false 报错。
        let dup = build_provider_import_draft("magpie://provider?name=demo&key=sk-2&chat=https://a").unwrap();
        assert!(apply_provider_import_draft(&dup, store.path(), true, false).is_err());
        // overwrite=true 更新。
        let updated = apply_provider_import_draft(&dup, store.path(), true, true).unwrap();
        assert_eq!(updated["providerName"], json!("demo"));
    }

    #[test]
    fn apply_read_back_consistency() {
        let (_home, store, _guard) = isolated_home();
        let draft = build_provider_import_draft("ccswitch://v1/import?resource=provider&app=codex&name=rb&homepage=https://rb&apiKey=sk-rb").unwrap();
        apply_provider_import_draft(&draft, store.path(), true, false).unwrap();
        let list: Vec<Value> = crate::modules::crypto_at_rest::open_file_checked(
            &store.path().join("fusion-deeplink").join("providers.json.enc"),
        )
        .unwrap()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["api_key"], json!("sk-rb"));
    }

    #[test]
    fn plugin_action_is_descriptive_only_no_disk_write() {
        let store = tmpdir();
        let action = resolve_plugin_deeplink_action("magpie://plugin?name=@scope/wb-plugin").unwrap();
        assert_eq!(action["action"], json!("open_plugin_detail"));
        assert_eq!(action["name"], json!("@scope/wb-plugin"));
        assert_eq!(action["autoInstall"], json!(false));
        assert!(store.path().read_dir().unwrap().next().is_none());
    }

    #[test]
    fn fragment_full_url_resource_b64() {
        let payload = json!({ "name": "p", "models": ["m1"] });
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).unwrap());
        let out = parse_web_import_fragment(&format!("https://usemagpie.ai/import#resource={b64}")).unwrap();
        assert_eq!(out["ok"], json!(true));
        assert_eq!(out["payload"]["name"], json!("p"));
        assert_eq!(out["requiresExplicitConfirm"], json!(false));
        assert_eq!(out["rawInlineBase64"], json!(b64));
    }

    #[test]
    fn fragment_bare_hash_resource() {
        let payload = json!({ "name": "bare" });
        let b64 = base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(&payload).unwrap());
        let out = parse_web_import_fragment(&format!("#resource={b64}")).unwrap();
        assert_eq!(out["payload"]["name"], json!("bare"));
    }

    #[test]
    fn fragment_data_raw_json() {
        let out = parse_web_import_fragment("#data=%7B%22name%22%3A%20%22raw%22%7D").unwrap();
        assert_eq!(out["payload"]["name"], json!("raw"));
    }

    #[test]
    fn fragment_bad_base64_rejected() {
        assert!(parse_web_import_fragment("#resource=!!!not-base64!!!").is_err());
    }

    #[test]
    fn fragment_non_json_rejected() {
        let b64 = base64::engine::general_purpose::STANDARD.encode("not json");
        assert!(parse_web_import_fragment(&format!("#resource={b64}")).is_err());
    }

    #[test]
    fn fragment_oversized_payload_rejected() {
        let big = json!({ "pad": "x".repeat(300 * 1024) });
        let b64 = base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(&big).unwrap());
        assert!(parse_web_import_fragment(&format!("#resource={b64}")).is_err());
    }

    #[test]
    fn fragment_plaintext_secret_requires_confirm_and_masks() {
        let payload = json!({ "name": "p" });
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).unwrap());
        let out = parse_web_import_fragment(&format!("#resource={b64}&apiKey=sk-leak-12345")).unwrap();
        assert_eq!(out["requiresExplicitConfirm"], json!(true));
        assert_eq!(out["rawInlineBase64"], Value::Null);
        assert!(!out.to_string().contains("sk-leak-12345"));
    }

    #[test]
    fn fragment_mcp_marks_dangerous_command() {
        let payload = json!({ "mcpServers": { "srv": { "command": "npx" } } });
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).unwrap());
        let out = parse_web_import_fragment(&format!("#resource={b64}")).unwrap();
        assert_eq!(out["dangerousCommand"], json!(true));
    }

    #[test]
    fn fragment_remote_url_without_fragment_rejected() {
        assert!(parse_web_import_fragment("https://usemagpie.ai/import?foo=bar").is_err());
    }

    #[test]
    fn fragment_missing_param_rejected() {
        assert!(parse_web_import_fragment("#nothing=here").is_err());
    }

    #[test]
    fn magpie_draft_without_key_preview_null() {
        let draft = build_provider_import_draft("magpie://provider?name=demo&website=https://w.example.com").unwrap();
        assert!(draft.api_key.is_none());
        let preview = draft.redacted_preview_json();
        assert_eq!(preview["api_key"], Value::Null);
        assert_eq!(preview["base_url"], json!("https://w.example.com"));
    }

    #[test]
    fn ccswitch_endpoint_fallback_when_no_homepage() {
        let draft = build_provider_import_draft(
            "ccswitch://v1/import?resource=provider&app=workbuddy&name=cc&endpoint=https://ep.example.com&model=wb-model&apiKey=sk-ep",
        )
        .unwrap();
        assert_eq!(draft.base_url, "https://ep.example.com");
    }

    #[test]
    fn fragment_config_param_base64_accepted() {
        let payload = json!({ "config": true, "name": "cfg" });
        let b64 = base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(&payload).unwrap());
        let out = parse_web_import_fragment(&format!("#config={b64}")).unwrap();
        assert_eq!(out["payload"]["name"], json!("cfg"));
        assert_eq!(out["rawInlineBase64"], json!(b64));
    }

    #[test]
    fn unknown_scheme_rejected() {
        assert!(build_provider_import_draft("notadeeplink://provider?name=x").is_err());
    }
}
