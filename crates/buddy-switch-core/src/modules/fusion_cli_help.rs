//! CLI help 判定与命令树清册（COMP-27）。
//!
//! 严格移植 magpie 固定 SHA `1161d7fa` `internal/cli/help_cli.go` 的 `helpAsked` 语义：
//! - 跳过程序名（`args[0]`），在 `args[1..]` 中任意位置出现 `-h` 或 `--help` 即命中；
//! - 否则第二个参数（`args[1]`）等于 `help` 子命令即命中；
//! - 与上游一致：`helpAsked` 本身**不**识别 `--` 终止符（`--` 之后的 `-h` 仍按上游判定）。
//!
//! 命令树清册用于未知命令/野 flag 的提示与帮助文本分组；完整帮助页渲染在后续波次。

/// 一次 help 请求的来源。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelpRequest {
    /// 任意位置出现 `-h` / `--help`。
    Flag { flag: String },
    /// `help` 子命令。
    Subcommand,
}

/// 移植上游 `helpAsked`：判定是否应拦截命令、只展示帮助。
///
/// `args` 为完整 argv（含程序名）；与上游一致，空 argv、只有程序名均不命中。
pub fn help_asked(args: &[String]) -> Option<HelpRequest> {
    if args.len() > 1 {
        for a in &args[1..] {
            if a == "-h" || a == "--help" {
                return Some(HelpRequest::Flag { flag: a.clone() });
            }
        }
    }
    if args.len() > 1 && args[1] == "help" {
        return Some(HelpRequest::Subcommand);
    }
    None
}

/// 一条命令的静态清册。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandInfo {
    pub name: &'static str,
    pub summary: &'static str,
    pub subcommands: &'static [CommandInfo],
}

/// `gateway-key` 二级子命令（对齐上游 gateway-key 命令组）。
const GATEWAY_KEY_SUBS: &[CommandInfo] = &[
    CommandInfo { name: "limit", summary: "查看/设置额度限制", subcommands: &[] },
    CommandInfo { name: "models", summary: "查看/绑定可用模型", subcommands: &[] },
    CommandInfo { name: "accounts", summary: "查看/绑定关联账号", subcommands: &[] },
    CommandInfo { name: "groups", summary: "查看/管理路由组", subcommands: &[] },
    CommandInfo { name: "quotas", summary: "查看配额", subcommands: &[] },
    CommandInfo { name: "kinds", summary: "查看密钥类型", subcommands: &[] },
    CommandInfo { name: "levels", summary: "查看权限等级", subcommands: &[] },
    CommandInfo { name: "concurrency", summary: "查看/设置并发限制", subcommands: &[] },
    CommandInfo { name: "sessions", summary: "查看在线会话", subcommands: &[] },
    CommandInfo { name: "skydive", summary: "Skydive 视图", subcommands: &[] },
    CommandInfo { name: "mcp", summary: "MCP 相关操作", subcommands: &[] },
    CommandInfo { name: "key-group", summary: "密钥分组", subcommands: &[] },
    CommandInfo { name: "access", summary: "访问范围管理", subcommands: &[] },
];

/// 顶层命令清册（固定命令；动态 `<agent>` 名见 [`KNOWN_AGENT_ALIASES`]）。
pub const COMMAND_REGISTRY: &[CommandInfo] = &[
    CommandInfo { name: "tray", summary: "仅在菜单栏启动", subcommands: &[] },
    CommandInfo { name: "panel", summary: "打开/关闭菜单栏快捷面板", subcommands: &[] },
    CommandInfo { name: "autostart", summary: "登录自启动开关", subcommands: &[] },
    CommandInfo { name: "tui", summary: "终端界面", subcommands: &[] },
    CommandInfo { name: "web", summary: "浏览器界面", subcommands: &[] },
    CommandInfo { name: "ls", summary: "列出已检测到的代理及设置", subcommands: &[] },
    CommandInfo { name: "save", summary: "把当前设置存为快照", subcommands: &[] },
    CommandInfo { name: "use", summary: "应用快照", subcommands: &[] },
    CommandInfo { name: "profiles", summary: "列出快照", subcommands: &[] },
    CommandInfo { name: "rename", summary: "重命名快照", subcommands: &[] },
    CommandInfo { name: "rm", summary: "删除快照", subcommands: &[] },
    CommandInfo { name: "backup", summary: "导出备份", subcommands: &[] },
    CommandInfo { name: "restore", summary: "导入备份", subcommands: &[] },
    CommandInfo { name: "uninstall", summary: "断开所有代理并移除服务", subcommands: &[] },
    CommandInfo { name: "data", summary: "数据目录位置与搬迁", subcommands: &[] },
    CommandInfo { name: "webdav", summary: "WebDAV 同步", subcommands: &[] },
    CommandInfo { name: "s3", summary: "S3 兼容存储同步", subcommands: &[] },
    CommandInfo { name: "github", summary: "加密 GitHub 仓库同步", subcommands: &[] },
    CommandInfo { name: "azure", summary: "Azure Blob 同步", subcommands: &[] },
    CommandInfo { name: "drive", summary: "Google Drive 同步", subcommands: &[] },
    CommandInfo { name: "library", summary: "写入各代理的指令/MCP/技能", subcommands: &[] },
    CommandInfo { name: "artifacts", summary: "已发布页面管理", subcommands: &[] },
    CommandInfo { name: "providers", summary: "列出供应商", subcommands: &[] },
    CommandInfo { name: "presets", summary: "已知厂商预设", subcommands: &[] },
    CommandInfo { name: "provider", summary: "供应商增删改查", subcommands: &[] },
    CommandInfo { name: "import", summary: "从导入链接添加供应商", subcommands: &[] },
    CommandInfo { name: "models", summary: "可选模型列表", subcommands: &[] },
    CommandInfo { name: "model", summary: "单个模型属性", subcommands: &[] },
    CommandInfo { name: "visible", summary: "代理可见模型范围", subcommands: &[] },
    CommandInfo { name: "search", summary: "Web 搜索后端配置", subcommands: &[] },
    CommandInfo { name: "groups", summary: "路由组列表", subcommands: &[] },
    CommandInfo { name: "group", summary: "单个路由组", subcommands: &[] },
    CommandInfo { name: "accounts", summary: "订阅账号管理", subcommands: &[] },
    CommandInfo { name: "account", summary: "订阅账号管理（别名）", subcommands: &[] },
    CommandInfo { name: "claude-code", summary: "Claude Code 安装/移除", subcommands: &[] },
    CommandInfo { name: "plugin", summary: "插件订阅管理", subcommands: &[] },
    CommandInfo { name: "serve", summary: "单独运行网关", subcommands: &[] },
    CommandInfo { name: "daemon", summary: "服务化安装/启停", subcommands: &[] },
    CommandInfo { name: "healthcheck", summary: "健康检查", subcommands: &[] },
    CommandInfo { name: "heap", summary: "运行中实例的堆快照", subcommands: &[] },
    CommandInfo { name: "mtls", summary: "CA 与客户端证书", subcommands: &[] },
    CommandInfo { name: "lan", summary: "局域网共享设置", subcommands: &[] },
    CommandInfo { name: "https", summary: "HTTPS 证书设置", subcommands: &[] },
    CommandInfo { name: "cpu", summary: "运行中实例的 CPU 快照", subcommands: &[] },
    CommandInfo { name: "goroutines", summary: "运行中实例的协程快照", subcommands: &[] },
    CommandInfo { name: "doctor", summary: "自检诊断（不改文件）", subcommands: &[] },
    CommandInfo { name: "log", summary: "日志位置与末尾行", subcommands: &[] },
    CommandInfo { name: "logs", summary: "日志位置与末尾行（别名）", subcommands: &[] },
    CommandInfo { name: "mcp", summary: "MCP 子服务", subcommands: &[] },
    CommandInfo { name: "fast-tools", summary: "Antigravity fast-tools 插件", subcommands: &[] },
    CommandInfo { name: "statusline", summary: "状态栏", subcommands: &[] },
    CommandInfo { name: "tools", summary: "工具列表", subcommands: &[] },
    CommandInfo { name: "tool", summary: "单个工具", subcommands: &[] },
    CommandInfo { name: "gateway-key", summary: "网关密钥管理", subcommands: GATEWAY_KEY_SUBS },
    CommandInfo { name: "version", summary: "打印版本", subcommands: &[] },
    CommandInfo { name: "help", summary: "显示帮助", subcommands: &[] },
    CommandInfo { name: "licenses", summary: "开源许可声明", subcommands: &[] },
];

/// 动态代理别名（`<agent>` 位置），对齐上游识别的客户端。
pub const KNOWN_AGENT_ALIASES: &[&str] = &[
    "claude-code",
    "claude",
    "codex",
    "pi",
    "opencode",
    "copilot",
    "kimi",
    "grok",
    "antigravity",
    "agy-cli",
    "menu",
    "settings",
];

/// 判定首段是否为已知命令（顶层清册或动态代理别名）。
pub fn known_command(first: &str) -> bool {
    COMMAND_REGISTRY.iter().any(|c| c.name == first) || KNOWN_AGENT_ALIASES.contains(&first)
}

/// 判定一条参数路径是否落在命令树内（含 `gateway-key <sub>` 二级）。
pub fn known_command_path(args: &[&str]) -> bool {
    let Some(first) = args.first() else { return false };
    let Some(top) = COMMAND_REGISTRY.iter().find(|c| c.name == *first) else {
        return KNOWN_AGENT_ALIASES.contains(first);
    };
    if top.subcommands.is_empty() {
        return true;
    }
    match args.get(1) {
        Some(sub) => top.subcommands.iter().any(|s| s.name == *sub),
        None => true,
    }
}

/// 判断一个参数是否形如 flag（`-` 开头且非单独 `-`）。
fn is_flag(a: &str) -> bool {
    a.len() > 1 && a.starts_with('-')
}

/// 移植上游 `strayFlag`：返回第一个未登记的野 flag；`--` 终止符之后不再检查。
///
/// `args` 为完整 argv；程序名以 `-` 开头、或命令位置是词法参数时不判定。
pub fn stray_flag(args: &[String], known_flags: &[&str]) -> Option<String> {
    if args.len() < 2 || args[0].starts_with('-') {
        return None;
    }
    for a in &args[1..] {
        if a == "--" {
            return None;
        }
        if !is_flag(a) {
            continue;
        }
        let name = a.split('=').next().unwrap_or(a);
        if !known_flags.contains(&name) {
            return Some(a.clone());
        }
    }
    None
}

/// 最小主帮助文本（完整各命令帮助页在后续波次补齐）。
pub fn main_usage() -> &'static str {
    "buddy-switch — 统一选择各代理模型\n\n  buddy-switch [command] [options]\n  buddy-switch help <command>\n  用 `--help` 或 `-h` 查看具体命令参数。\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn empty_and_program_only_do_not_help() {
        assert_eq!(help_asked(&[]), None);
        assert_eq!(help_asked(&v(&["magpie"])), None);
    }

    #[test]
    fn h_flag_anywhere_hits() {
        let cases = [
            v(&["magpie", "claude", "-h"]),
            v(&["magpie", "-h", "claude"]),
            v(&["magpie", "--help"]),
        ];
        for args in cases {
            match help_asked(&args) {
                Some(HelpRequest::Flag { .. }) => {}
                other => panic!("expected Flag, got {other:?}"),
            }
        }
    }

    #[test]
    fn help_subcommand_hits() {
        match help_asked(&v(&["magpie", "help", "provider"])) {
            Some(HelpRequest::Subcommand) => {}
            other => panic!("expected Subcommand, got {other:?}"),
        }
    }

    #[test]
    fn plain_command_does_not_help() {
        assert_eq!(help_asked(&v(&["magpie", "claude", "deepseek-chat"])), None);
        assert_eq!(help_asked(&v(&["magpie", "accounts"])), None);
    }

    #[test]
    fn help_itself_is_not_a_flag_value() {
        // 位置参数 "help" 只在 args[1] 作为子命令时命中；作为参数值不命中。
        assert_eq!(help_asked(&v(&["magpie", "group", "help"])), None);
    }

    #[test]
    fn flag_with_value_is_still_flag() {
        match help_asked(&v(&["magpie", "web", "--addr=127.0.0.1:9", "-h"])) {
            Some(HelpRequest::Flag { flag }) => assert_eq!(flag, "-h"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn known_command_tree_and_gateway_key_subs() {
        assert!(known_command("provider"));
        assert!(known_command("claude-code"));
        assert!(known_command_path(&["gateway-key", "models"]));
        assert!(known_command_path(&["gateway-key", "limit"]));
        assert!(!known_command_path(&["gateway-key", "bogus"]));
        assert!(!known_command("definitely-not-a-command"));
    }

    #[test]
    fn gateway_key_registers_all_subcommands() {
        let top = COMMAND_REGISTRY
            .iter()
            .find(|c| c.name == "gateway-key")
            .unwrap();
        assert_eq!(top.subcommands.len(), 13);
    }

    #[test]
    fn stray_flag_unknown_vs_known_and_terminator() {
        let known = &["--addr", "--lan", "--no-open"];
        assert_eq!(
            stray_flag(&v(&["magpie", "web", "--bogus"]), known),
            Some("--bogus".to_string())
        );
        assert_eq!(stray_flag(&v(&["magpie", "web", "--lan"]), known), None);
        // `--` 之后的野 flag 不再判定。
        assert_eq!(
            stray_flag(&v(&["magpie", "web", "--", "--bogus"]), known),
            None
        );
    }

    #[test]
    fn main_usage_non_empty() {
        assert!(!main_usage().is_empty());
    }
}
