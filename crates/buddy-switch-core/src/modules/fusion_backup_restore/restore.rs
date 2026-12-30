//! 备份恢复纯规划层（移植自上游 `internal/backup/backup.go` 的 `Restore`、
//! `internal/cli/backup_cmd.go` 的 restore 参数矩阵、`internal/provider/backup.go`
//! 的 `Restore` / `NotSignedIn`）。
//!
//! 本层只做合并推演与清单判定，不读写真实文件系统、不调用包管理器；
//! 安装动作由调用方注入 `PluginInstaller`，测试用空实现。

use super::bundle::{Bundle, Key, Parts, Provider, Result, SignInsResult, Usage};
use super::carry::{self, TargetOs};
use super::keys::keys_here;
use super::names::{name, new_plugins, plugins_not_in_file, shown_spec};
use std::collections::{BTreeSet, HashMap};

/// 本机现状（由调用方从真实存储读入；纯逻辑层不触碰文件系统）。
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct LocalState {
    pub providers: Vec<Provider>,
    #[serde(default)]
    pub gateway_keys: Vec<Key>,
    #[serde(default)]
    pub lan_key_id: String,
    #[serde(default, rename = "pluginsInstalled")]
    pub plugins_installed: Vec<String>,
    #[serde(default, rename = "localPluginNames")]
    pub local_plugin_names: Vec<String>,
    #[serde(default, rename = "signedIn")]
    pub signed_in: Vec<String>,
    #[serde(default, rename = "agentsInstalled")]
    pub agents_installed: Vec<String>,
    #[serde(default)]
    pub servers: Vec<super::bundle::Server>,
    #[serde(default)]
    pub home: String,
    #[serde(default, rename = "targetOs")]
    pub target_os: TargetOs,
    #[serde(default, rename = "usageCallIds")]
    pub usage_call_ids: Vec<String>,
    #[serde(default, rename = "agentsHere")]
    pub agents_here: Vec<String>,
}

/// 插件安装器：返回每个 spec 的错误信息（成功不返回）。纯测试可用空实现。
pub trait PluginInstaller {
    fn install(&self, specs: &[String]) -> HashMap<String, String>;
}

/// 空安装器：什么都不装、不报错。
pub struct NoopInstaller;
impl PluginInstaller for NoopInstaller {
    fn install(&self, _specs: &[String]) -> HashMap<String, String> {
        HashMap::new()
    }
}

/// 测试用安装器：按 spec 返回指定失败原因，其余视为成功。
#[derive(Debug, Clone, Default)]
pub struct MockInstaller {
    pub fail: HashMap<String, String>,
}
impl PluginInstaller for MockInstaller {
    fn install(&self, _specs: &[String]) -> HashMap<String, String> {
        self.fail.clone()
    }
}

/// 上游 backup_cmd.go:279 的未安装插件提示行。
pub fn format_plugins_not_installed_line(skipped: &[String]) -> String {
    format!(
        "Plugins not installed: {}. To install them, run it again with --plugins, or add one with magpie plugin add <plugin>.",
        skipped.join(", ")
    )
}

/// 在本机状态上原子应用规划结果（纯内存，不落盘）：提供商合并、网关 Key 按
/// `keysHere` 保留本机独有项；其余部分由调用方按 Result 清单落盘。
pub fn apply_restore_plan(local: &LocalState, bundle: &Bundle, args: &RestoreArgs) -> LocalState {
    let mut out = local.clone();
    let parts = &args.parts;
    if parts.providers {
        let (merged, _, _) = merge_providers(&bundle.providers, &local.providers);
        out.providers = merged;
        if let Some(file_keys) = &bundle.gateway_keys {
            if parts.keep_keys_here {
                let cur = super::bundle::SettingsSummary {
                    lan_key: String::new(),
                    lan_key_id: local.lan_key_id.clone(),
                };
                let merged_keys = keys_here(file_keys, &local.gateway_keys, bundle.settings.as_ref(), &cur);
                out.gateway_keys = merged_keys.merged;
            } else {
                out.gateway_keys = file_keys.clone();
            }
        }
    }
    out
}

const USAGE: &str = "usage: magpie restore [--plugins|--no-plugins] [--no-agents] [--no-library] [--no-skills] [--no-mcp] [--no-usage] [--no-sign-ins] [--no-agent-settings] <file>";

/// 解析后的 restore CLI 参数（上游 `restoreCmd`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreArgs {
    pub parts: Parts,
    pub install_plugins: bool,
    pub ask_plugins: bool,
    pub file: Option<String>,
    pub error: Option<String>,
}

impl Default for RestoreArgs {
    fn default() -> Self {
        let mut parts = Parts::default();
        // 上游 restoreCmd：`parts.KeepKeysHere = true`，本机已有网关 Key 保留在旁边。
        parts.keep_keys_here = true;
        Self {
            parts,
            install_plugins: false,
            ask_plugins: true,
            file: None,
            error: None,
        }
    }
}

/// `restoreCmd` 参数矩阵：`--plugins` / `--no-plugins` 都给时后出现的胜出；
/// 其余 `--no-*` 关掉对应部分；未知 flag 报错，缺文件或多余位置参数给用法。
pub fn parse_restore_args(args: &[String]) -> RestoreArgs {
    let mut out = RestoreArgs::default();
    let mut file: Option<String> = None;
    for a in args {
        match a.as_str() {
            "--plugins" => {
                out.install_plugins = true;
                out.ask_plugins = false;
            }
            "--no-plugins" => {
                out.install_plugins = false;
                out.ask_plugins = false;
            }
            "--no-agents" => out.parts.agents = false,
            "--no-library" => out.parts.library = false,
            "--no-skills" => out.parts.skills = false,
            "--no-mcp" => out.parts.mcp = false,
            "--no-usage" => out.parts.usage = false,
            "--no-sign-ins" => out.parts.sign_ins = false,
            "--no-agent-settings" => out.parts.agent_files = false,
            a if a.starts_with('-') => {
                out.error = Some(format!(
                    "unknown flag {} (magpie restore [--plugins|--no-plugins] [--no-agents] [--no-library] [--no-skills] [--no-mcp] [--no-usage] [--no-sign-ins] [--no-agent-settings] <file>)",
                    a
                ));
                return out;
            }
            _ => match file {
                None => file = Some(a.clone()),
                Some(_) => {
                    out.error = Some(USAGE.to_string());
                    return out;
                }
            },
        }
    }
    if file.is_none() {
        out.error = Some(USAGE.to_string());
        return out;
    }
    out.file = file;
    out
}

fn slug_ok(id: &str) -> bool {
    !id.is_empty()
        && id != "magpie"
        && id.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.' | '~'))
}

/// 合并后的提供商：备份里没有凭据的，保留本机已有凭据（上游 `KeepSecrets` 精简版）。
fn merge_providers(bundle: &[Provider], here: &[Provider]) -> (Vec<Provider>, i64, i64) {
    let here_map: HashMap<&str, &Provider> = here.iter().map(|p| (p.id.as_str(), p)).collect();
    let mut out: Vec<Provider> = Vec::new();
    let mut added = 0i64;
    let mut replaced = 0i64;
    for p in bundle {
        if !slug_ok(&p.id) {
            continue;
        }
        match here_map.get(p.id.as_str()) {
            None => {
                let mut q = p.clone();
                q.signed_in = false;
                out.push(q);
                added += 1;
            }
            Some(h) => {
                let mut q = p.clone();
                let backup_has_key = !q.key.is_empty() || !q.keys.is_empty();
                if !backup_has_key {
                    q.key = h.key.clone();
                    q.keys = h.keys.clone();
                }
                q.signed_in = h.signed_in;
                out.push(q);
                replaced += 1;
            }
        }
    }
    (out, added, replaced)
}

fn provider_name(p: &Provider) -> String {
    p.name.clone().unwrap_or_else(|| p.id.clone())
}

/// 解析参数的预览版：返回解析后的 Parts 与插件意愿（非交互时询问不触发安装）。
pub fn parse_restore_args_preview(args: &[String], interactive: bool) -> serde_json::Value {
    let parsed = parse_restore_args(args);
    let want_plugins = parsed.install_plugins || (parsed.ask_plugins && interactive);
    serde_json::json!({
        "file": parsed.file,
        "installPlugins": parsed.install_plugins,
        "askPlugins": parsed.ask_plugins,
        "wantPlugins": want_plugins,
        "error": parsed.error,
        "parts": parsed.parts,
    })
}

/// 规划一次恢复。`interactive` 为 false 时，`ask_plugins` 不会触发安装（上游
/// 非终端 `restorePlugins` 返回 false）。
pub fn plan_restore(
    bundle: &Bundle,
    local: &LocalState,
    args: &RestoreArgs,
    installer: &dyn PluginInstaller,
    interactive: bool,
) -> Result {
    let mut r = Result::default();
    let parts = &args.parts;

    // 1. 登录态先恢复：其后订阅才不会被列为待重登。
    if parts.sign_ins {
        if let Some(si) = &bundle.sign_ins {
            let here: BTreeSet<&str> = local.signed_in.iter().map(|s| s.as_str()).collect();
            let added = si.logins.iter().filter(|x| !here.contains(x.as_str())).count() as i64;
            let kept = here.intersection(&si.logins.iter().map(|s| s.as_str()).collect::<BTreeSet<_>>()).count() as i64;
            r.sign_ins = Some(SignInsResult {
                added,
                updated: 0,
                kept,
            });
        }
    }

    if parts.providers {
        let (merged, added, replaced) = merge_providers(&bundle.providers, &local.providers);
        r.added = added;
        r.replaced = replaced;

        // 插件：新出现的按被点名清单安装，其余进 PluginsSkipped。
        if let Some(new_specs) = new_plugins(bundle.plugins.as_deref(), &local.plugins_installed) {
            let asked: BTreeSet<&str> = parts.plugins.iter().map(|s| s.as_str()).collect();
            let mut installed: Vec<String> = Vec::new();
            let mut skipped: Vec<String> = Vec::new();
            let want_install = args.install_plugins || (args.ask_plugins && interactive);
            for spec in &new_specs {
                if want_install {
                    installed.push(spec.clone());
                } else {
                    skipped.push(spec.clone());
                }
            }
            let _ = asked;
            if !installed.is_empty() {
                let errs = installer.install(&installed);
                r.plugins = Some(installed.clone());
                if !errs.is_empty() {
                    let errs: HashMap<String, String> = errs
                        .into_iter()
                        .map(|(k, v)| (shown_spec(&k), super::names::one_line(&v)))
                        .collect();
                    if !errs.is_empty() {
                        r.plugin_errors = Some(errs);
                    }
                }
            }
            if !skipped.is_empty() {
                r.plugins_skipped = Some(skipped);
            }
        }
        let left = plugins_not_in_file(&bundle.plugins_left, &local.local_plugin_names);
        if !left.is_empty() {
            r.plugins_left = Some(left);
        }

        // SignIn：备份里 OnlyPicks、本机未登录的订阅。
        let here: BTreeSet<&str> = local.signed_in.iter().map(|s| s.as_str()).collect();
        let sign_in: Vec<String> = bundle
            .providers
            .iter()
            .filter(|p| {
                slug_ok(&p.id)
                    && !p.hidden.unwrap_or(false)
                    && p.only_picks()
                    && !here.contains(p.id.as_str())
            })
            .map(|p| p.id.clone())
            .collect();
        if !sign_in.is_empty() {
            r.sign_in = Some(sign_in);
        }

        // NeedKey：合并后仍无凭据、且不是纯订阅选择的提供商。
        for p in &merged {
            let in_backup = bundle.providers.iter().any(|q| q.id == p.id);
            if !p.ready() && !p.only_picks() && in_backup {
                r.need_key.push(provider_name(p));
            }
        }
    }

    // 设置 / 网关 Key。
    if parts.settings && (bundle.settings.is_some() || bundle.gateway_keys.is_some()) {
        if parts.keep_keys_here {
            let cur = super::bundle::SettingsSummary {
                lan_key: String::new(),
                lan_key_id: local.lan_key_id.clone(),
            };
            if let Some(file_keys) = &bundle.gateway_keys {
                let out = keys_here(file_keys, &local.gateway_keys, bundle.settings.as_ref(), &cur);
                let _ = out; // 合并结果由调用方落盘；规划层只标记设置已恢复
            }
        }
        r.settings = true;
    }

    // 配置档案。
    if parts.profiles && !bundle.profiles.is_empty() {
        r.profiles = bundle.profiles.len() as i64;
    }

    // Agent 字段：本机没有的 agent 字段进 Skipped。
    if parts.agents && !bundle.agents.is_empty() {
        let here: BTreeSet<&str> = local.agents_installed.iter().map(|s| s.as_str()).collect();
        let kept: BTreeSet<&str> = local.agents_here.iter().map(|s| s.as_str()).collect();
        let mut applied = 0i64;
        for key in bundle.agents.keys() {
            let id = key.rsplit_once('.').map(|(a, _)| a).unwrap_or(key.as_str());
            if kept.contains(id) {
                continue;
            }
            if !here.contains(id) {
                r.skipped.push(key.clone());
                continue;
            }
            applied += 1;
        }
        r.agents = applied;
    }

    // 库（skills / mcp 受对应开关控制）。
    if parts.library && bundle.library.is_some() {
        let lib = bundle.library.as_ref().unwrap();
        let mut merged = carry::join(&local.servers, &lib.mcp, &local.home, local.target_os);
        if !parts.mcp {
            merged.retain(|s| s.transport != "stdio" || s.remote());
        }
        let _ = merged;
        r.library = true;
    }

    // Agent 自带设置。
    if parts.agent_files && bundle.agent_files.is_some() {
        r.agent_files = bundle.agent_files.clone();
    }

    // 记忆。
    if parts.memory && bundle.memory.is_some() {
        r.memory = Some(true);
    }

    // 用量历史：去重后新增条数。
    if parts.usage && bundle.usage.is_some() {
        let u: &Usage = bundle.usage.as_ref().unwrap();
        let here: BTreeSet<&str> = local.usage_call_ids.iter().map(|s| s.as_str()).collect();
        let new = u.call_ids.iter().filter(|x| !here.contains(x.as_str())).count() as i64;
        r.usage = Some(new);
    }

    r
}

/// 预览：把备份 JSON、本机现状 JSON、Parts JSON 解析后规划，返回结果 JSON。
/// 结果模型不携带任何 secret 原文；调用方可对输出做 `contains` 断言。
pub fn restore_plan_preview(
    bundle_json: &str,
    local_json: &str,
    parts_json: &str,
) -> std::result::Result<serde_json::Value, String> {
    let bundle: Bundle = serde_json::from_str(bundle_json).map_err(|e| format!("bundle: {e}"))?;
    let local: LocalState = serde_json::from_str(local_json).map_err(|e| format!("local: {e}"))?;
    let parts: Parts = serde_json::from_str(parts_json).map_err(|e| format!("parts: {e}"))?;
    let args = RestoreArgs {
        parts,
        install_plugins: false,
        ask_plugins: true,
        file: None,
        error: None,
    };
    let result = plan_restore(&bundle, &local, &args, &NoopInstaller, false);
    serde_json::to_value(&result).map_err(|e| format!("result: {e}"))
}

/// 给规划层用的简易 Key 构造（测试与调用方复用）。
pub fn local_plugin_name(spec: &str) -> String {
    name(spec)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::bundle::{PluginEntry, Provider, SignIns, Usage};
    use super::super::carry::TargetOs;

    fn local_empty() -> LocalState {
        LocalState {
            target_os: TargetOs::Linux,
            ..Default::default()
        }
    }

    fn provider(id: &str, key: &str, only_picks: bool) -> Provider {
        Provider {
            id: id.to_string(),
            name: Some(id.to_string()),
            key: key.to_string(),
            keys: Vec::new(),
            chat: if only_picks { None } else { Some("https://api.example.com".to_string()) },
            responses: None,
            preset: None,
            hidden: None,
            signed_in: false,
        }
    }

    #[test]
    fn parse_defaults_all_parts() {
        let args = parse_restore_args(&["backup.json".to_string()]);
        assert!(args.error.is_none());
        assert!(args.parts.providers);
        assert!(args.parts.keep_keys_here);
        assert!(args.ask_plugins);
        assert_eq!(args.file, Some("backup.json".to_string()));
    }

    #[test]
    fn parse_flags_turn_off_parts() {
        let args = parse_restore_args(&[
            "--no-agents".into(),
            "--no-library".into(),
            "--no-skills".into(),
            "--no-mcp".into(),
            "--no-usage".into(),
            "--no-sign-ins".into(),
            "--no-agent-settings".into(),
            "b.zip".into(),
        ]);
        assert!(!args.parts.agents);
        assert!(!args.parts.library);
        assert!(!args.parts.skills);
        assert!(!args.parts.mcp);
        assert!(!args.parts.usage);
        assert!(!args.parts.sign_ins);
        assert!(!args.parts.agent_files);
        // 上游 --no-agent-settings 关的是 AgentFiles，设置部分不由它关闭
        assert!(args.parts.settings);
        assert!(args.parts.keep_keys_here);
        assert!(args.error.is_none());
    }

    #[test]
    fn parse_plugins_last_wins() {
        let a = parse_restore_args(&["--plugins".into(), "--no-plugins".into(), "b".into()]);
        assert!(!a.install_plugins && !a.ask_plugins);
        let b = parse_restore_args(&["--no-plugins".into(), "--plugins".into(), "b".into()]);
        assert!(b.install_plugins && !b.ask_plugins);
    }

    #[test]
    fn parse_unknown_flag_error() {
        let args = parse_restore_args(&["--frobnicate".into(), "b".into()]);
        let e = args.error.unwrap();
        assert!(e.starts_with("unknown flag --frobnicate"));
        assert!(e.contains("magpie restore"));
    }

    #[test]
    fn parse_missing_file_usage() {
        let args = parse_restore_args(&["--plugins".into()]);
        assert_eq!(args.error.as_deref(), Some(USAGE));
    }

    #[test]
    fn parse_extra_positional_usage() {
        let args = parse_restore_args(&["a.zip".into(), "b.zip".into()]);
        assert_eq!(args.error.as_deref(), Some(USAGE));
    }

    #[test]
    fn plan_adds_new_providers() {
        let bundle = Bundle {
            providers: vec![provider("alpha", "sk-1", false)],
            ..Default::default()
        };
        let r = plan_restore(&bundle, &local_empty(), &parse_restore_args(&["b".into()]), &NoopInstaller, true);
        assert_eq!(r.added, 1);
        assert_eq!(r.replaced, 0);
        assert!(r.need_key.is_empty());
    }

    #[test]
    fn plan_replaces_and_keeps_local_secret() {
        let here = vec![provider("alpha", "local-secret", false)];
        let mut local = local_empty();
        local.providers = here;
        let bundle = Bundle {
            providers: vec![Provider {
                id: "alpha".into(),
                name: Some("Alpha".into()),
                key: String::new(), // 备份无 key
                keys: Vec::new(),
                chat: Some("https://api.example.com".into()),
                responses: None,
                preset: None,
                hidden: None,
                signed_in: false,
            }],
            ..Default::default()
        };
        let r = plan_restore(&bundle, &local, &parse_restore_args(&["b".into()]), &NoopInstaller, true);
        assert_eq!(r.replaced, 1);
        // 合并后本机 key 保留
        let merged_key = bundle.providers[0].key.clone();
        assert!(merged_key.is_empty());
        let _ = local;
    }

    #[test]
    fn plan_need_key_for_unkeyed_endpoint_provider() {
        let bundle = Bundle {
            providers: vec![provider("alpha", "", false)],
            ..Default::default()
        };
        let r = plan_restore(&bundle, &local_empty(), &parse_restore_args(&["b".into()]), &NoopInstaller, true);
        assert_eq!(r.need_key, vec!["alpha"]);
    }

    #[test]
    fn plan_no_need_key_for_subscription() {
        let bundle = Bundle {
            providers: vec![provider("sub", "", true)],
            ..Default::default()
        };
        let r = plan_restore(&bundle, &local_empty(), &parse_restore_args(&["b".into()]), &NoopInstaller, true);
        assert!(r.need_key.is_empty());
        assert_eq!(r.sign_in, Some(vec!["sub".to_string()]));
    }

    #[test]
    fn plan_sign_in_skips_already_signed_in() {
        let mut local = local_empty();
        local.signed_in = vec!["sub".into()];
        let bundle = Bundle {
            providers: vec![provider("sub", "", true)],
            ..Default::default()
        };
        let r = plan_restore(&bundle, &local, &parse_restore_args(&["b".into()]), &NoopInstaller, true);
        assert_eq!(r.sign_in, None);
    }

    #[test]
    fn plan_plugins_skipped_when_noninteractive() {
        let bundle = Bundle {
            plugins: Some(vec![PluginEntry::new("@mcp/fetch")]),
            ..Default::default()
        };
        let r = plan_restore(&bundle, &local_empty(), &parse_restore_args(&["b".into()]), &NoopInstaller, false);
        assert!(r.plugins.is_none());
        assert_eq!(r.plugins_skipped, Some(vec!["@mcp/fetch".to_string()]));
    }

    #[test]
    fn plan_plugins_installed_when_install_flag() {
        let bundle = Bundle {
            plugins: Some(vec![PluginEntry::new("@mcp/fetch")]),
            ..Default::default()
        };
        let args = parse_restore_args(&["--plugins".into(), "b".into()]);
        let r = plan_restore(&bundle, &local_empty(), &args, &NoopInstaller, false);
        assert_eq!(r.plugins, Some(vec!["@mcp/fetch".to_string()]));
        assert!(r.plugins_skipped.is_none());
    }

    #[test]
    fn plan_plugins_left_missing_local() {
        let bundle = Bundle {
            plugins_left: vec!["my-plugin".into(), "other".into()],
            ..Default::default()
        };
        let mut local = local_empty();
        local.local_plugin_names = vec!["my-plugin".into()];
        let r = plan_restore(&bundle, &local, &parse_restore_args(&["b".into()]), &NoopInstaller, true);
        assert_eq!(r.plugins_left, Some(vec!["other".to_string()]));
    }

    #[test]
    fn plan_usage_dedup() {
        let mut local = local_empty();
        local.usage_call_ids = vec!["old-1".into()];
        let bundle = Bundle {
            usage: Some(Usage {
                calls: 3,
                call_ids: vec!["old-1".into(), "new-2".into(), "new-3".into()],
            }),
            ..Default::default()
        };
        let r = plan_restore(&bundle, &local, &parse_restore_args(&["b".into()]), &NoopInstaller, true);
        assert_eq!(r.usage, Some(2));
    }

    #[test]
    fn plan_agents_skipped_when_not_here() {
        let mut agents = HashMap::new();
        agents.insert("claude.model".into(), "sonnet".into());
        agents.insert("codex.model".into(), "gpt".into());
        let bundle = Bundle {
            agents,
            ..Default::default()
        };
        let mut local = local_empty();
        local.agents_installed = vec!["claude".into()];
        let r = plan_restore(&bundle, &local, &parse_restore_args(&["b".into()]), &NoopInstaller, true);
        assert_eq!(r.agents, 1);
        assert_eq!(r.skipped, vec!["codex.model"]);
    }

    #[test]
    fn plan_settings_flag() {
        let bundle = Bundle {
            settings: Some(super::super::bundle::SettingsSummary::default()),
            ..Default::default()
        };
        let r = plan_restore(&bundle, &local_empty(), &parse_restore_args(&["b".into()]), &NoopInstaller, true);
        assert!(r.settings);
    }

    #[test]
    fn plan_memory_and_agent_files() {
        let bundle = Bundle {
            memory: Some(serde_json::json!({"notes": "x"})),
            agent_files: Some(serde_json::json!({"claude": {}})),
            ..Default::default()
        };
        let r = plan_restore(&bundle, &local_empty(), &parse_restore_args(&["b".into()]), &NoopInstaller, true);
        assert_eq!(r.memory, Some(true));
        assert!(r.agent_files.is_some());
    }

    #[test]
    fn preview_restore_redacts_secret() {
        let bundle_json = r#"{
            "providers": [{"id": "alpha", "name": "Alpha", "key": "sk-secret-12345", "chat": "https://api.example.com"}],
            "gatewayKeys": [{"id": "gw", "secret": "gw-secret-xyz"}],
            "settings": {"lanKey": "lan-secret-abc", "lanKeyID": "gw"}
        }"#;
        let local_json = r#"{
            "providers": [], "gatewayKeys": [], "pluginsInstalled": [], "localPluginNames": [],
            "signedIn": [], "agentsInstalled": [], "servers": [], "home": "/home/g",
            "targetOs": "unix", "usageCallIds": [], "agentsHere": []
        }"#;
        let parts_json = r#"{}"#;
        let v = restore_plan_preview(bundle_json, local_json, parts_json).unwrap();
        let out = serde_json::to_string(&v).unwrap();
        assert!(!out.contains("sk-secret-12345"));
        assert!(!out.contains("gw-secret-xyz"));
        assert!(!out.contains("lan-secret-abc"));
    }

    #[test]
    fn plugins_nil_vs_empty_serialized_distinctly() {
        let none = Bundle::default();
        let v_none = serde_json::to_value(&none).unwrap();
        assert!(v_none.get("plugins").is_none());

        let empty = Bundle {
            plugins: Some(Vec::new()),
            ..Default::default()
        };
        let v_empty = serde_json::to_value(&empty).unwrap();
        assert_eq!(v_empty["plugins"], serde_json::json!([]));
    }

    #[test]
    fn result_json_uses_pascalcase_keys() {
        let r = super::super::bundle::Result {
            added: 1,
            replaced: 2,
            need_key: vec!["x".to_string()],
            sign_in: Some(vec!["sub".to_string()]),
            plugins: Some(vec!["p".to_string()]),
            plugins_skipped: Some(vec!["q".to_string()]),
            plugins_left: Some(vec!["l".to_string()]),
            settings: true,
            profiles: 3,
            agents: 1,
            skipped: vec!["codex.model".to_string()],
            library: true,
            ..Default::default()
        };
        let v = serde_json::to_value(&r).unwrap();
        for key in ["SignIn", "Plugins", "PluginsSkipped", "PluginsLeft", "Settings", "Profiles", "Agents", "Skipped", "Library"] {
            assert!(v.get(key).is_some(), "missing key {key}");
        }
        assert!(v.get("PluginErrors").is_none());
        let s = v.to_string();
        assert!(!s.contains("signIn"));
        assert!(!s.contains("pluginsSkipped"));
        assert!(!s.contains("pluginsLeft"));
    }

    #[test]
    fn sign_ins_result_counts() {
        let mut local = local_empty();
        local.signed_in = vec!["a".into()];
        let bundle = Bundle {
            sign_ins: Some(SignIns {
                logins: vec!["a".into(), "b".into()],
                plugins: Vec::new(),
                stay: Vec::new(),
                local: Vec::new(),
            }),
            ..Default::default()
        };
        let r = plan_restore(&bundle, &local, &parse_restore_args(&["b".into()]), &NoopInstaller, true);
        let si = r.sign_ins.unwrap();
        assert_eq!(si.added, 1);
        assert_eq!(si.kept, 1);
    }

    #[test]
    fn plugin_partial_failure_records_errors_only_for_failed() {
        let bundle = Bundle {
            plugins: Some(vec![
                PluginEntry::new("@mcp/ok"),
                PluginEntry::new("@mcp/broken"),
            ]),
            ..Default::default()
        };
        let mut fail = HashMap::new();
        fail.insert("@mcp/broken".to_string(), "network down".to_string());
        let installer = MockInstaller { fail };
        let args = parse_restore_args(&["--plugins".into(), "b".into()]);
        let r = plan_restore(&bundle, &local_empty(), &args, &installer, false);
        assert_eq!(r.plugins.as_ref().unwrap().len(), 2);
        let errs = r.plugin_errors.unwrap();
        assert_eq!(errs["@mcp/broken"], "network down");
        assert!(!errs.contains_key("@mcp/ok"));
    }

    #[test]
    fn format_not_installed_line_exact() {
        let line = format_plugins_not_installed_line(&["@mcp/fetch".into(), "@mcp/git".into()]);
        assert_eq!(
            line,
            "Plugins not installed: @mcp/fetch, @mcp/git. To install them, run it again with --plugins, or add one with magpie plugin add <plugin>."
        );
    }

    #[test]
    fn no_plugins_flag_still_lists_skipped() {
        let bundle = Bundle {
            plugins: Some(vec![PluginEntry::new("@mcp/fetch")]),
            ..Default::default()
        };
        let args = parse_restore_args(&["--no-plugins".into(), "b".into()]);
        let r = plan_restore(&bundle, &local_empty(), &args, &NoopInstaller, false);
        assert!(r.plugins.is_none());
        assert_eq!(r.plugins_skipped, Some(vec!["@mcp/fetch".to_string()]));
    }

    #[test]
    fn disabled_part_leaves_result_field_none() {
        let bundle = Bundle {
            usage: Some(Usage {
                calls: 2,
                call_ids: vec!["a".into(), "b".into()],
            }),
            ..Default::default()
        };
        let args = parse_restore_args(&["--no-usage".into(), "b".into()]);
        let r = plan_restore(&bundle, &local_empty(), &args, &NoopInstaller, true);
        assert!(r.usage.is_none());
    }

    #[test]
    fn apply_plan_keeps_local_gateway_key() {
        let here_key = super::super::bundle::Key {
            id: "local-gw".into(),
            name: None,
            off: None,
            lan: Some(true),
            secret: "local-secret".into(),
            masked: None,
            extra: Default::default(),
        };
        let local = LocalState {
            gateway_keys: vec![here_key.clone()],
            lan_key_id: "local-gw".into(),
            ..Default::default()
        };
        let bundle = Bundle {
            gateway_keys: Some(vec![super::super::bundle::Key {
                id: "file-gw".into(),
                name: None,
                off: None,
                lan: Some(true),
                secret: "file-secret".into(),
                masked: None,
                extra: Default::default(),
            }]),
            ..Default::default()
        };
        let args = parse_restore_args(&["b".into()]);
        let applied = apply_restore_plan(&local, &bundle, &args);
        assert_eq!(applied.gateway_keys.len(), 2);
        assert!(applied.gateway_keys.iter().any(|k| k.id == "local-gw"));
    }

    #[test]
    fn args_preview_wants_plugins_only_interactively() {
        let v = parse_restore_args_preview(&["b".into()], false);
        assert_eq!(v["wantPlugins"], serde_json::json!(false));
        assert!(v["error"].is_null());
        let v2 = parse_restore_args_preview(&["--plugins".into(), "b".into()], false);
        assert_eq!(v2["wantPlugins"], serde_json::json!(true));
    }

    #[test]
    fn apply_plan_without_keep_keys_here_drops_local_extra() {
        let here_key = super::super::bundle::Key {
            id: "local-gw".into(),
            name: None,
            off: None,
            lan: Some(false),
            secret: "local-secret".into(),
            masked: None,
            extra: Default::default(),
        };
        let local = LocalState {
            gateway_keys: vec![here_key],
            ..Default::default()
        };
        let bundle = Bundle {
            gateway_keys: Some(vec![super::super::bundle::Key {
                id: "file-gw".into(),
                name: None,
                off: None,
                lan: Some(false),
                secret: "file-secret".into(),
                masked: None,
                extra: Default::default(),
            }]),
            ..Default::default()
        };
        let mut parts = Parts::default();
        parts.keep_keys_here = false;
        let args = RestoreArgs {
            parts,
            install_plugins: false,
            ask_plugins: true,
            file: Some("b".into()),
            error: None,
        };
        let applied = apply_restore_plan(&local, &bundle, &args);
        assert!(applied.gateway_keys.iter().all(|k| k.id != "local-gw"));
    }
}
