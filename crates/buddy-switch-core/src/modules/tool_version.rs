//! 本机 CLI 工具版本探测 + 安装 / 升级指引 —— 移植自 cc-switch `commands/tool_version.rs`。
//!
//! ## 边界
//!
//! 只做**探测**（执行 `<tool> --version` 读取首行）并给出安装 / 升级命令文本，
//! **不代跑安装、不下载二进制、不改系统 PATH**（红线：需要用户自己执行的操作不静默代劳）。
//!
//! 探测结果用于体检卡与设置页：告诉用户哪些 Agent CLI 已装、版本多少、未装时怎么装。
//! 单个工具缺失 / 超时 / 输出异常只影响它自己，不影响其它工具。

use serde::{Deserialize, Serialize};
use std::time::Duration;

/// 一个受探测的工具。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ToolProbe {
    /// 稳定 id（如 `claude`）。
    pub id: String,
    /// 执行的命令名。
    pub command: String,
    /// 是否检测到可执行文件。
    pub installed: bool,
    /// `--version` 首行（已截断）；未检测到为 `None`。
    pub version: Option<String>,
    /// 安装 / 升级指引（纯文本命令，由用户自行执行）。
    pub install_guide: String,
}

struct ToolSpec {
    id: &'static str,
    command: &'static str,
    install_guide: &'static str,
}

/// 探测清单（与仓内已接入的 Agent CLI 对应；顺序即展示顺序）。
const TOOLS: &[ToolSpec] = &[
    ToolSpec {
        id: "claude",
        command: "claude",
        install_guide: "npm install -g @anthropic-ai/claude-code",
    },
    ToolSpec {
        id: "codex",
        command: "codex",
        install_guide: "npm install -g @openai/codex",
    },
    ToolSpec {
        id: "gemini",
        command: "gemini",
        install_guide: "npm install -g @google/gemini-cli",
    },
    ToolSpec {
        id: "opencode",
        command: "opencode",
        install_guide: "npm install -g opencode-ai",
    },
    ToolSpec {
        id: "kimi",
        command: "kimi",
        install_guide: "pip install -U kimi-cli",
    },
    ToolSpec {
        id: "codebuddy",
        command: "codebuddy",
        install_guide: "npm install -g @tencent-ai/codebuddy-code",
    },
    ToolSpec {
        id: "copilot",
        command: "copilot",
        install_guide: "npm install -g @github/copilot",
    },
];

/// 探测全部已知 CLI（每个最多等 2s；不做网络请求）。
pub fn probe_known_tools() -> Vec<ToolProbe> {
    TOOLS
        .iter()
        .map(|spec| {
            let version = detect_version(spec.command);
            ToolProbe {
                id: spec.id.to_string(),
                command: spec.command.to_string(),
                installed: version.is_some(),
                version,
                install_guide: spec.install_guide.to_string(),
            }
        })
        .collect()
}

/// 执行 `<command> --version` 并返回首行（裁剪到 80 字符）；找不到 / 失败返回 `None`。
pub fn detect_version(command: &str) -> Option<String> {
    let process = version_command(command);
    let output = wait_with_timeout(process, Duration::from_secs(2))?;
    if !output.status.success() && output.stdout.is_empty() {
        // 命令不存在时 Windows cmd 会往 stderr 打「不是内部或外部命令」并返回非 0；
        // 这种 stderr 不是版本号。只有返回成功时才允许读取 stderr（有些 CLI 把版本打到 stderr）。
        return None;
    }
    let text = if !output.stdout.is_empty() {
        String::from_utf8_lossy(&output.stdout)
    } else {
        String::from_utf8_lossy(&output.stderr)
    };
    first_version_line(&text)
}

/// 从 `--version` 输出里取第一行非空文本并截断。
pub fn first_version_line(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    let truncated: String = line.chars().take(80).collect();
    Some(truncated)
}

fn version_command(command: &str) -> std::process::Command {
    let mut cmd = if cfg!(windows) {
        let mut cmd = std::process::Command::new("cmd");
        cmd.args(["/C", &format!("{command} --version")]);
        cmd
    } else {
        let mut cmd = std::process::Command::new(command);
        cmd.arg("--version");
        cmd
    };
    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW：避免每次体检弹出控制台窗口。
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

/// 等待子进程结束，超时则 kill 并返回 `None`。
///
/// 标准库没有 `wait_timeout`：用 `try_wait` 轮询（10ms 间隔），最多等 `timeout`。
fn wait_with_timeout(
    mut process: std::process::Command,
    timeout: Duration,
) -> Option<std::process::Output> {
    // 用 spawn + 轮询；超时 kill。
    let child = process.spawn().ok()?;
    let mut child = child;
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_status)) => {
                // 已退出：`wait_with_output` 会立即返回并回收管道内容。
                return child.wait_with_output().ok();
            }
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_version_line_trims_and_truncates() {
        assert_eq!(
            first_version_line("\n  claude 2.1.0 (Claude Code)\nother\n"),
            Some("claude 2.1.0 (Claude Code)".to_string())
        );
        assert_eq!(first_version_line("   \n\n"), None);
        let long = "v".repeat(200);
        assert_eq!(first_version_line(&long).unwrap().chars().count(), 80);
    }

    #[test]
    fn probe_missing_command_reports_not_installed_without_panic() {
        let missing = "definitely-not-a-real-tool-xyz-12345";
        assert_eq!(detect_version(missing), None);
    }

    #[test]
    fn tool_specs_have_unique_ids_and_guides() {
        let mut ids: Vec<&str> = TOOLS.iter().map(|spec| spec.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), TOOLS.len(), "工具 id 不得重复");
        assert!(TOOLS.iter().all(|spec| !spec.install_guide.trim().is_empty()));
    }
}
