//! CLI 真实入口执行内核（COMP-27 / MG-22-01 接入层）。
//!
//! 本文件是未来宿主轻量 CLI 二进制 `fn main()` 的第一行调用入口：
//!
//! ```no_run
//! fn main() {
//!     let args: Vec<String> = std::env::args().collect();
//!     let code = buddy_switch_core::modules::fusion_w8_exec_core::cli_entry::dispatch_cli(
//!         &args,
//!         &std::path::PathBuf::from("."),
//!         &mut std::io::stdout(),
//!         &mut std::io::stderr(),
//!     );
//!     std::process::exit(code);
//! }
//! ```
//!
//! 安全契约（对齐上游 `internal/cli/main.go` 的预检顺序）：help / version /
//! 契约清单在读取 `home_dir` 下任何文件、打开数据库、绑定端口之前完成；其余
//! 子命令本内核不接管业务实现，只返回退出码 2 与一句清晰提示，绝不意外启动
//! 监听端口或后台进程。

use std::io::Write;
use std::path::Path;

use serde_json::{json, Value};

use crate::modules::fusion_cli_contract::help::{help_asked as contract_help_asked, render_help};

/// 静态版本字符串（编译期取 crate 版本，无运行时副作用）。
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 退出码：业务命令未接管（安全关闭）。
pub const EXIT_UNHANDLED: i32 = 2;

/// 对齐上游 `helpAsked`：`-h`/`--help` 出现在任意位置，或 `help` 作为首个位置参数。
///
/// `args` 为去掉 `argv[0]` 之后的命令行（与上游 `run(os.Args[1:])` 一致）。
/// 规则逐字移植自上游 `internal/cli/help_cli.go:18`：扫描不会在 `--` 处停止。
pub fn help_asked(args: &[String]) -> bool {
    contract_help_asked(args)
}

/// 根据命令路径渲染帮助文本到 `out`，返回上游退出语义：0 成功；2 帮助渲染失败。
///
/// `args` 为去掉 `argv[0]` 之后的命令行。未知子命令带 `--help` 时回退顶层帮助
/// （对齐上游 `helpFor` 的 root usage 回落）。
pub fn run_help_for_args(args: &[String], out: &mut dyn Write) -> i32 {
    match render_help(args) {
        Ok(text) => {
            let _ = writeln!(out, "{text}");
            0
        }
        Err(e) => {
            let _ = writeln!(out, "无法渲染帮助：{e}");
            EXIT_UNHANDLED
        }
    }
}

/// 构造静态契约清单 JSON：全部命令节点（args 路径数组、末尾追加 `--help` 的
/// help_args 数组、别名、类别）与 `gateway-key` 29 子组清单及 2 个别名说明。
///
/// 纯静态表，不读取 `home_dir`、不触达网络 / 存储。
pub fn cli_contract_manifest_json() -> Value {
    let c = crate::modules::fusion_cli_contract::contract::contract();
    let mut commands: Vec<Value> = Vec::new();

    for node in c.top_level_nodes() {
        let args: Vec<String> = vec![node.name.clone()];
        let help_args: Vec<String> = args.iter().cloned().chain(["--help".to_string()]).collect();
        commands.push(json!({
            "args": args,
            "help_args": help_args,
            "aliases": node.aliases,
            "category": "top_level",
        }));
    }

    let mut gk_subs: Vec<Value> = Vec::new();
    for gk in c.gateway_key().subcommands.iter() {
        let args: Vec<String> = vec!["gateway-key".to_string(), gk.name.clone()];
        let help_args: Vec<String> = args.iter().cloned().chain(["--help".to_string()]).collect();
        commands.push(json!({
            "args": args,
            "help_args": help_args,
            "aliases": gk.aliases,
            "category": "gateway_key",
        }));
        gk_subs.push(json!({
            "name": gk.name,
            "aliases": gk.aliases,
            "subcommands": gk.subcommands,
        }));
    }

    json!({
        "schemaVersion": 1,
        "app": "workbuddy-switch",
        "summary": {
            "commandNodeCount": c.golden().summary.command_node_count,
            "topLevelFamilyCount": c.golden().summary.top_level_family_count,
            "gatewayKeySubcommandCount": c.golden().summary.gateway_key_subcommand_count,
        },
        "commands": commands,
        "gatewayKey": {
            "count": c.gateway_key().count,
            "acceptedKeywordCount": c.gateway_key().accepted_keyword_count,
            "aliases": [
                { "canonical": "groups", "alias": "group" },
                { "canonical": "redact", "alias": "masking" },
            ],
            "subcommands": gk_subs,
        },
    })
}

/// CLI 分派入口（供真实 `.exe` 的 `fn main()` 第一行调用）。
///
/// `args` 为完整 `std::env::args().collect()`（含 `argv[0]`）。
///
/// 预检顺序（在读取 home 下任何文件之前）：
/// 1. `help_asked` 命中 → 渲染帮助写 `out`，返回 0；
/// 2. `--version` / `-v` / `version` → 输出静态版本串，返回 0（无副作用）；
/// 3. `help` → 输出顶层帮助，返回 0；
/// 4. `cli-contract-manifest` → 输出静态契约表 JSON，返回 0（不触碰 `home_dir`）；
/// 5. 其余子命令（含空参、未来的 `serve`）：本内核不接管业务实现，向 `err` 输出
///    清晰提示并返回退出码 2（安全关闭，绝不启动监听端口或后台进程）。
pub fn dispatch_cli(
    args: &[String],
    _home_dir: &Path,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let rest: &[String] = args.get(1..).unwrap_or(&[]);

    // 第一条语句：help 预检（上游 #1457 / #7146 同类防护：help 不得被当成值）。
    if contract_help_asked(rest) {
        return run_help_for_args(rest, out);
    }

    match rest.first().map(|s| s.as_str()) {
        Some("-v") | Some("--version") | Some("version") => {
            let _ = writeln!(out, "workbuddy-switch {APP_VERSION}");
            0
        }
        Some("help") => {
            let _ = write!(
                out,
                "{}",
                crate::modules::fusion_cli_contract::contract::contract().root_usage()
            );
            0
        }
        Some("cli-contract-manifest") => {
            let manifest = cli_contract_manifest_json();
            let _ = writeln!(out, "{}", serde_json::to_string_pretty(&manifest).unwrap_or_default());
            0
        }
        Some(other) => {
            let _ = writeln!(
                err,
                "请使用宿主主程序执行该子命令（CLI 入口已完成帮助与无副作用预检）：{other}"
            );
            EXIT_UNHANDLED
        }
        None => {
            let _ = writeln!(
                err,
                "请使用宿主主程序执行该子命令（CLI 入口已完成帮助与无副作用预检）"
            );
            EXIT_UNHANDLED
        }
    }
}
