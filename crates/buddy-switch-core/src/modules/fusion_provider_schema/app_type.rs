//! AppType 枚举（20 个应用，与 cc-switch 固定快照 `c4c6674d` 的 `enum AppType` 逐一对齐）。
//!
//! 上游锚点：`src-tauri/src/app_config.rs:328 enum AppType`、`:380 AppType::spec`、
//! `:599 AppType::ALL`、`:659 FromStr`（别名表）。本模块不挂 serde：输出统一走
//! [`AppType::as_str`]，解析走 [`AppType::from_str`]（唯一别名表）。

use serde::{Deserialize, Serialize};

use super::error::SchemaError;

/// 应用类型。20 个变体，顺序与上游 `AppType::ALL` 一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AppType {
    Claude,
    ClaudeDesktop,
    Codex,
    Gemini,
    GrokBuild,
    OpenCode,
    OpenClaw,
    Hermes,
    Pi,
    Mcode,
    Kimi,
    Dsh,
    Agy,
    Omp,
    Copilot,
    WorkBuddy,
    Codebuddy,
    ZCode,
    Qoder,
    StepCode,
}

/// 一个应用支持哪些功能（投影上游 `AppSpec`，供 Schema 元数据与宿主接线参考）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSpecMeta {
    /// 序列化、命令参数和前端用的应用 ID。
    pub id: &'static str,
    /// 累加式：供应商并存在一个 live 文件里，可以各自启用。
    pub additive: bool,
    /// 有完整的本地路由和故障转移（`proxy_config` 行）。
    pub local_proxy: bool,
    /// 有设备级的直连 / 路由模式（`live-state.json`）。
    pub route_mode: bool,
    /// 支持 Stack 模式。
    pub stack: bool,
    /// 支持桌面端安装探测与优雅重启。
    pub desktop_app: bool,
    /// 改写客户端配置后要提示重启才能生效。
    pub restart_to_apply: bool,
}

impl AppType {
    /// 全部 20 个应用，按上游默认顺序。
    pub const ALL: [AppType; 20] = [
        AppType::Claude,
        AppType::ClaudeDesktop,
        AppType::Codex,
        AppType::Gemini,
        AppType::GrokBuild,
        AppType::OpenCode,
        AppType::OpenClaw,
        AppType::Hermes,
        AppType::Pi,
        AppType::Mcode,
        AppType::Kimi,
        AppType::Dsh,
        AppType::Agy,
        AppType::Omp,
        AppType::Copilot,
        AppType::WorkBuddy,
        AppType::Codebuddy,
        AppType::ZCode,
        AppType::Qoder,
        AppType::StepCode,
    ];

    /// 功能表（与上游 `AppType::spec` 同构；新增应用必须在这里写全每一项）。
    pub const fn spec(&self) -> AppSpecMeta {
        match self {
            AppType::Claude => AppSpecMeta {
                id: "claude",
                additive: false,
                local_proxy: true,
                route_mode: true,
                stack: true,
                desktop_app: false,
                restart_to_apply: false,
            },
            AppType::ClaudeDesktop => AppSpecMeta {
                id: "claude-desktop",
                additive: false,
                local_proxy: false,
                route_mode: true,
                stack: true,
                desktop_app: true,
                restart_to_apply: true,
            },
            AppType::Codex => AppSpecMeta {
                id: "codex",
                additive: false,
                local_proxy: true,
                route_mode: true,
                stack: true,
                desktop_app: true,
                restart_to_apply: true,
            },
            AppType::Gemini => AppSpecMeta {
                id: "gemini",
                additive: false,
                local_proxy: true,
                route_mode: true,
                stack: false,
                desktop_app: false,
                restart_to_apply: true,
            },
            AppType::GrokBuild => AppSpecMeta {
                id: "grokbuild",
                additive: false,
                local_proxy: true,
                route_mode: true,
                stack: false,
                desktop_app: false,
                restart_to_apply: true,
            },
            AppType::OpenCode => AppSpecMeta {
                id: "opencode",
                additive: true,
                local_proxy: false,
                route_mode: false,
                stack: false,
                desktop_app: false,
                restart_to_apply: false,
            },
            AppType::OpenClaw => AppSpecMeta {
                id: "openclaw",
                additive: true,
                local_proxy: false,
                route_mode: false,
                stack: false,
                desktop_app: false,
                restart_to_apply: false,
            },
            AppType::Hermes => AppSpecMeta {
                id: "hermes",
                additive: true,
                local_proxy: false,
                route_mode: false,
                stack: false,
                desktop_app: false,
                restart_to_apply: false,
            },
            AppType::Pi => AppSpecMeta {
                id: "pi",
                additive: true,
                local_proxy: false,
                route_mode: false,
                stack: false,
                desktop_app: false,
                restart_to_apply: false,
            },
            AppType::Mcode => AppSpecMeta {
                id: "mcode",
                additive: true,
                local_proxy: false,
                route_mode: false,
                stack: false,
                desktop_app: false,
                restart_to_apply: false,
            },
            AppType::Kimi => AppSpecMeta {
                id: "kimi",
                additive: true,
                local_proxy: false,
                route_mode: false,
                stack: false,
                desktop_app: false,
                restart_to_apply: false,
            },
            AppType::Dsh => AppSpecMeta {
                id: "dsh",
                additive: true,
                local_proxy: false,
                route_mode: false,
                stack: false,
                desktop_app: false,
                restart_to_apply: false,
            },
            AppType::Agy => AppSpecMeta {
                id: "agy",
                additive: false,
                local_proxy: true,
                route_mode: true,
                stack: true,
                desktop_app: true,
                restart_to_apply: true,
            },
            AppType::Omp => AppSpecMeta {
                id: "omp",
                additive: true,
                local_proxy: false,
                route_mode: false,
                stack: false,
                desktop_app: false,
                restart_to_apply: false,
            },
            AppType::Copilot => AppSpecMeta {
                id: "copilot",
                additive: true,
                local_proxy: false,
                route_mode: false,
                stack: false,
                desktop_app: false,
                restart_to_apply: false,
            },
            AppType::WorkBuddy => AppSpecMeta {
                id: "workbuddy",
                additive: true,
                local_proxy: false,
                route_mode: false,
                stack: false,
                desktop_app: false,
                restart_to_apply: false,
            },
            AppType::Codebuddy => AppSpecMeta {
                id: "codebuddy",
                additive: true,
                local_proxy: false,
                route_mode: false,
                stack: false,
                desktop_app: false,
                restart_to_apply: false,
            },
            AppType::ZCode => AppSpecMeta {
                id: "zcode",
                additive: true,
                local_proxy: false,
                route_mode: false,
                stack: false,
                desktop_app: false,
                restart_to_apply: false,
            },
            AppType::Qoder => AppSpecMeta {
                id: "qoder",
                additive: true,
                local_proxy: false,
                route_mode: false,
                stack: false,
                desktop_app: false,
                restart_to_apply: false,
            },
            AppType::StepCode => AppSpecMeta {
                id: "stepcode",
                additive: true,
                local_proxy: false,
                route_mode: false,
                stack: false,
                desktop_app: false,
                restart_to_apply: false,
            },
        }
    }

    /// 应用 ID（序列化 / 命令参数 / 前端路由统一用它）。
    pub fn as_str(&self) -> &'static str {
        self.spec().id
    }

    /// 应用全称（产品名，不翻译）。与上游 `AppType::display_name` 对齐。
    pub fn display_name(&self) -> &'static str {
        match self {
            AppType::Claude => "Claude Code",
            AppType::ClaudeDesktop => "Claude Desktop",
            AppType::Codex => "Codex",
            AppType::Gemini => "Gemini CLI",
            AppType::GrokBuild => "Grok Build",
            AppType::OpenCode => "OpenCode",
            AppType::OpenClaw => "OpenClaw",
            AppType::Hermes => "Hermes",
            AppType::Pi => "Pi",
            AppType::Mcode => "MiniMax Code",
            AppType::Kimi => "Kimi Code",
            AppType::Dsh => "DeepSeek Harness",
            AppType::WorkBuddy => "WorkBuddy",
            AppType::Agy => "Antigravity",
            AppType::Omp => "Oh My Pi",
            AppType::Copilot => "Copilot CLI",
            AppType::Codebuddy => "CodeBuddy CLI",
            AppType::ZCode => "ZCode",
            AppType::Qoder => "Qoder CLI",
            AppType::StepCode => "Step Code",
        }
    }

    /// 遍历全部 20 个应用。
    pub fn iter_all() -> impl Iterator<Item = AppType> {
        Self::ALL.into_iter()
    }

    /// 按标识解析（含上游别名表）。大小写不敏感，先 trim 再小写。
    pub fn from_str(s: &str) -> Result<AppType, SchemaError> {
        let normalized = s.trim().to_lowercase();
        match normalized.as_str() {
            "claude" => Ok(AppType::Claude),
            "claude-desktop" | "claude_desktop" | "claudedesktop" => Ok(AppType::ClaudeDesktop),
            "codex" => Ok(AppType::Codex),
            "gemini" => Ok(AppType::Gemini),
            "grokbuild" | "grok-build" | "grok_build" | "grok" => Ok(AppType::GrokBuild),
            "opencode" => Ok(AppType::OpenCode),
            "openclaw" => Ok(AppType::OpenClaw),
            "hermes" => Ok(AppType::Hermes),
            "pi" => Ok(AppType::Pi),
            "mcode" => Ok(AppType::Mcode),
            "kimi" | "kimi-code" => Ok(AppType::Kimi),
            "dsh" | "deepseek-harness" => Ok(AppType::Dsh),
            "agy" | "antigravity" | "antigravity-cli" => Ok(AppType::Agy),
            "omp" | "oh-my-pi" | "oh_my_pi" | "ohmypi" => Ok(AppType::Omp),
            "copilot" | "copilot-cli" | "github-copilot" | "github-copilot-cli" => {
                Ok(AppType::Copilot)
            }
            "workbuddy" | "work-buddy" | "work_buddy" => Ok(AppType::WorkBuddy),
            "codebuddy" | "codebuddy-code" | "codebuddy_code" => Ok(AppType::Codebuddy),
            "zcode" | "z-code" | "z_code" => Ok(AppType::ZCode),
            "qoder" | "qoder-cli" | "qodercli" => Ok(AppType::Qoder),
            "stepcode" | "step-code" | "step_code" => Ok(AppType::StepCode),
            other => Err(SchemaError::UnknownAppType(other.to_string())),
        }
    }
}

impl std::fmt::Display for AppType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for AppType {
    type Err = SchemaError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        AppType::from_str(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_app_types_count_is_20() {
        assert_eq!(AppType::ALL.len(), 20);
        assert_eq!(AppType::iter_all().count(), 20);
    }

    #[test]
    fn all_ids_roundtrip_through_from_str() {
        for app in AppType::iter_all() {
            let parsed = AppType::from_str(app.as_str()).expect("ID 应可回解析");
            assert_eq!(parsed, app);
        }
    }

    #[test]
    fn display_names_are_unique() {
        let names: Vec<&str> = AppType::iter_all().map(|a| a.display_name()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), names.len());
    }

    #[test]
    fn parses_claude_desktop_aliases() {
        for alias in ["claude-desktop", "claude_desktop", "claudedesktop"] {
            assert_eq!(AppType::from_str(alias).unwrap(), AppType::ClaudeDesktop);
        }
    }

    #[test]
    fn parses_grokbuild_aliases() {
        for alias in ["grokbuild", "grok-build", "grok_build", "grok"] {
            assert_eq!(AppType::from_str(alias).unwrap(), AppType::GrokBuild);
        }
    }

    #[test]
    fn parses_copilot_and_omp_aliases() {
        for alias in ["copilot", "copilot-cli", "github-copilot", "github-copilot-cli"] {
            assert_eq!(AppType::from_str(alias).unwrap(), AppType::Copilot);
        }
        for alias in ["omp", "oh-my-pi", "oh_my_pi", "ohmypi"] {
            assert_eq!(AppType::from_str(alias).unwrap(), AppType::Omp);
        }
    }

    #[test]
    fn parse_unknown_returns_error() {
        assert!(AppType::from_str("not-an-app").is_err());
        assert!(AppType::from_str("").is_err());
    }

    #[test]
    fn spec_id_matches_as_str() {
        for app in AppType::iter_all() {
            assert_eq!(app.spec().id, app.as_str());
        }
    }
}
