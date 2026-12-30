//! `buddy-switch` 轻量命令行入口二进制（COMP-27 / MG-22-01 真实可执行入口）。
//!
//! 预检顺序严格对齐上游 `internal/cli/main.go` 与 `fusion_w8_exec_core::cli_entry`：
//! 1. 第一条业务语句前先做 help 预检（`-h`/`--help` 任意位置、`help` 位置词），
//!    命中即输出帮助并以 0 退出，绝不读取配置、打开数据库或绑定端口；
//! 2. `--version` / `version` / `cli-contract-manifest` 输出静态信息（0 退出）；
//! 3. `--json`（非 help）：按 `fusion_cli_contract` 解析/契约表输出结构化 JSON 契约
//!    预览（`sideEffectFreePreview: true`），不写盘、不触网；非法子命令返回非零退出码；
//! 4. 其余尚未接入宿主业务主程序的命令：fail-closed 返回退出码 `2` 并在 stderr
//!    明确提示，绝不假装执行成功、绝不产生文件或后台守护进程副作用。

use std::io::{self, Write};
use std::path::PathBuf;

use buddy_switch_core::modules::fusion_cli_contract::contract::contract;
use buddy_switch_core::modules::fusion_cli_contract::{
    parse_command, render_help, JsonContract, JsonField,
};
use buddy_switch_core::modules::fusion_w8_exec_core::cli_entry::dispatch_cli;

/// `JsonField` 只派生了 Deserialize，这里按公开字段递归构造 JSON Value（不修改 core 类型）。
fn json_field_to_value(f: &JsonField) -> serde_json::Value {
    let nested = f
        .nested
        .as_ref()
        .map(|list| list.iter().map(json_field_to_value).collect::<Vec<_>>());
    serde_json::json!({
        "name": f.name,
        "goType": f.go_type,
        "omitempty": f.omitempty,
        "nested": nested,
    })
}

fn json_contract_to_value(c: &JsonContract) -> serde_json::Value {
    let fields: Vec<serde_json::Value> = c.fields.iter().map(json_field_to_value).collect();
    serde_json::json!({
        "kind": c.kind,
        "note": c.note,
        "fields": fields,
    })
}

fn home_dir_from_env() -> PathBuf {
    std::env::var_os("BUDDY_SWITCH_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(std::env::temp_dir)
}

fn emit_json_line(out: &mut dyn Write, value: &serde_json::Value) -> i32 {
    let _ = writeln!(out, "{value}");
    0
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rest: &[String] = args.get(1..).unwrap_or(&[]);
    let home = home_dir_from_env();

    // 1) 最前置 help 预检：`-h` / `--help` / 上游 `helpAsked` 语义或顶层 `help` 词。
    let help_word_hit = rest.first().map(String::as_str) == Some("help");
    if help_word_hit
        || rest.iter().any(|a| a == "--help" || a == "-h")
    {
        let mut stdout = io::stdout().lock();
        let mut stderr = io::stderr().lock();
        // 顶层 `help` 或带 --help 的调用统一走 cli_entry::dispatch_cli 保证真实入口链路被测到。
        if !help_word_hit || rest.len() == 1 {
            std::process::exit(dispatch_cli(&args, &home, &mut stdout, &mut stderr));
        }
        // `help <cmd> ...`：剥离开头 `help` 词后按 render_help 渲染目标命令帮助。
        let target: Vec<String> = rest[1..].to_vec();
        match render_help(&target) {
            Ok(text) => {
                let _ = writeln!(stdout, "{text}");
                std::process::exit(0);
            }
            Err(_) => {
                std::process::exit(dispatch_cli(&args, &home, &mut stdout, &mut stderr));
            }
        }
    }

    // 2) `--json` 结构化输出契约（只读、纯内存、零副作用）。
    if rest.iter().any(|a| a == "--json") {
        let mut stdout = io::stdout().lock();
        let mut stderr = io::stderr().lock();

        // 过滤掉 --json 后的位置参数
        let words: Vec<String> = rest.iter().filter(|a| a.as_str() != "--json").cloned().collect();
        if words.first().map(String::as_str) == Some("gateway-key") {
            // 提取子命令词（第一个非 flag 参数）
            let sub_token = words.iter().skip(1).find(|w| !w.starts_with('-')).cloned();
            if let Some(tok) = sub_token {
                let canonical = match tok.as_str() {
                    "group" => "groups",
                    "masking" => "redact",
                    other => other,
                };
                if let Some(sub) = contract()
                    .gateway_key()
                    .subcommands
                    .iter()
                    .find(|s| s.name == canonical)
                {
                    let v = serde_json::json!({
                        "ok": true,
                        "schemaVersion": 1,
                        "command": ["gateway-key", sub.name.clone()],
                        "invokedAs": tok,
                        "isAlias": tok != sub.name,
                        "jsonContract": json_contract_to_value(&sub.json),
                        "sideEffectFreePreview": true,
                    });
                    let _ = emit_json_line(&mut stdout, &v);
                    std::process::exit(0);
                }
            }
            let _ = writeln!(
                stderr,
                "{}",
                serde_json::json!({"ok": false, "error": "unknown gateway-key subcommand for --json"})
            );
            std::process::exit(2);
        }

        // 非 gateway-key 命令：用上游契约解析器校验参数合法性后回传规范化命令结构。
        match parse_command(&words) {
            Ok(inv) => {
                let flag_names: Vec<String> = inv.flags.iter().map(|f| format!("{:?}", f)).collect();
                let v = serde_json::json!({
                    "ok": true,
                    "schemaVersion": 1,
                    "command": inv.path,
                    "parsedFlags": flag_names,
                    "positional": inv.positional,
                    "sideEffectFreePreview": true,
                });
                std::process::exit(emit_json_line(&mut stdout, &v));
            }
            Err(e) => {
                let _ = writeln!(
                    stderr,
                    "{}",
                    serde_json::json!({"ok": false, "error": format!("{e:?}")})
                );
                std::process::exit(2);
            }
        }
    }

    // 3) version / manifest / 未接管命令统一委托给 Wave 8 入口内核。
    let code = {
        let mut stdout = io::stdout().lock();
        let mut stderr = io::stderr().lock();
        dispatch_cli(&args, &home, &mut stdout, &mut stderr)
    };
    let _ = io::stdout().flush();
    let _ = io::stderr().flush();
    std::process::exit(code);
}
