//! B3 会话页偏好设置（对齐 cc-switch `preferredTerminal`）。
//!
//! 目前仅持久化首选终端 `preferredTerminal`：
//! - `""`（默认）= 自动：Windows 上按 wt → powershell → cmd 顺序探测；
//! - `"wt"` / `"powershell"` / `"cmd"` = 优先使用指定终端，缺失时回退自动探测。
//!
//! 持久化文件：`store_dir()/agent_sessions_settings.json`（原子写 tmp + rename）。
//! 本模块纯函数 + 可注入 `base` 目录，便于单测；宿主命令层只做 payload 透传。

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// 允许的首选终端取值；空串表示自动。
pub(crate) const PREFERRED_TERMINALS: [&str; 4] = ["", "wt", "powershell", "cmd"];

const SETTINGS_FILE_NAME: &str = "agent_sessions_settings.json";

#[derive(Serialize, Deserialize, Default)]
struct SettingsFile {
    #[serde(default)]
    preferred_terminal: String,
}

fn settings_path(base: &Path) -> PathBuf {
    base.join(SETTINGS_FILE_NAME)
}

/// 校验并归一化首选终端；非法值返回 `None`（调用方据此回 `saved:false`）。
pub(crate) fn normalize_preferred_terminal(raw: &str) -> Option<String> {
    let candidate = raw.trim().to_lowercase();
    if PREFERRED_TERMINALS.contains(&candidate.as_str()) {
        Some(candidate)
    } else {
        None
    }
}

/// 从指定目录读取已保存的首选终端（文件缺失 / 损坏 / 非法均回退 `""`）。
pub(crate) fn read_preferred_in(base: &Path) -> String {
    fs::read_to_string(settings_path(base))
        .ok()
        .and_then(|raw| serde_json::from_str::<SettingsFile>(&raw).ok())
        .and_then(|file| normalize_preferred_terminal(&file.preferred_terminal))
        .unwrap_or_default()
}

/// `agent_sessions_settings_get` 核心：`{}` → `{ preferredTerminal }`。
pub(crate) fn settings_get_in(base: &Path) -> Value {
    json!({ "preferredTerminal": read_preferred_in(base) })
}

/// `agent_sessions_settings_save` 核心：`{ settings: { preferredTerminal } }`
/// → `{ saved: true, preferredTerminal }`；非法值 → `{ saved: false, error }`（不写盘）。
/// 兼容直接在顶层携带 `preferredTerminal` 的调用形态。
pub(crate) fn settings_save_in(base: &Path, payload: &Value) -> Value {
    let settings = payload.get("settings").unwrap_or(payload);
    let raw = settings
        .get("preferredTerminal")
        .and_then(Value::as_str)
        .unwrap_or("");
    let Some(normalized) = normalize_preferred_terminal(raw) else {
        return json!({
            "saved": false,
            "error": format!(
                "preferredTerminal 仅支持 \"\", \"wt\", \"powershell\", \"cmd\"，收到：{raw}"
            ),
        });
    };

    let path = settings_path(base);
    if let Some(parent) = path.parent() {
        if let Err(err) = fs::create_dir_all(parent) {
            return json!({ "saved": false, "error": format!("创建设置目录失败：{err}") });
        }
    }
    let file = SettingsFile {
        preferred_terminal: normalized.clone(),
    };
    let raw_json = match serde_json::to_string_pretty(&file) {
        Ok(raw) => raw,
        Err(err) => return json!({ "saved": false, "error": format!("序列化设置失败：{err}") }),
    };
    let tmp = path.with_extension("json.tmp");
    if let Err(err) = fs::write(&tmp, raw_json) {
        let _ = fs::remove_file(&tmp);
        return json!({ "saved": false, "error": format!("写入设置临时文件失败：{err}") });
    }
    if let Err(err) = fs::rename(&tmp, &path) {
        let _ = fs::remove_file(&tmp);
        return json!({ "saved": false, "error": format!("替换设置文件失败：{err}") });
    }
    json!({ "saved": true, "preferredTerminal": normalized })
}

/// 续跑终端选择：payload 显式 `preferredTerminal` 合法时优先；否则读已保存设置；再否则自动。
pub(crate) fn resolve_preferred_terminal(payload: &Value, base: &Path) -> String {
    if let Some(raw) = payload.get("preferredTerminal").and_then(Value::as_str) {
        if let Some(normalized) = normalize_preferred_terminal(raw) {
            return normalized;
        }
    }
    read_preferred_in(base)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn get_defaults_to_empty_when_no_file() {
        let dir = tempdir().unwrap();
        let value = settings_get_in(dir.path());
        assert_eq!(value["preferredTerminal"], Value::String(String::new()));
    }

    #[test]
    fn save_then_get_roundtrip_and_normalizes_case() {
        let dir = tempdir().unwrap();
        let saved = settings_save_in(
            dir.path(),
            &json!({ "settings": { "preferredTerminal": "WT" } }),
        );
        assert_eq!(saved["saved"], true);
        assert_eq!(saved["preferredTerminal"], "wt");
        let got = settings_get_in(dir.path());
        assert_eq!(got["preferredTerminal"], "wt");
        // 落盘文件确实存在且为合法 JSON。
        let on_disk = fs::read_to_string(settings_path(dir.path())).unwrap();
        assert!(on_disk.contains("\"preferred_terminal\": \"wt\""));
    }

    #[test]
    fn save_empty_means_auto_and_overwrites() {
        let dir = tempdir().unwrap();
        settings_save_in(dir.path(), &json!({ "settings": { "preferredTerminal": "cmd" } }));
        let saved = settings_save_in(
            dir.path(),
            &json!({ "settings": { "preferredTerminal": "" } }),
        );
        assert_eq!(saved["saved"], true);
        assert_eq!(settings_get_in(dir.path())["preferredTerminal"], "");
    }

    #[test]
    fn save_rejects_unknown_terminal_without_writing() {
        let dir = tempdir().unwrap();
        let saved = settings_save_in(
            dir.path(),
            &json!({ "settings": { "preferredTerminal": "wezterm" } }),
        );
        assert_eq!(saved["saved"], false);
        assert!(saved["error"].as_str().unwrap().contains("wezterm"));
        assert!(!settings_path(dir.path()).exists());
    }

    #[test]
    fn resolve_prefers_payload_then_saved_then_auto() {
        let dir = tempdir().unwrap();
        // 无文件、无 payload → 自动。
        assert_eq!(resolve_preferred_terminal(&json!({}), dir.path()), "");
        // payload 显式值优先于已保存设置。
        settings_save_in(dir.path(), &json!({ "settings": { "preferredTerminal": "cmd" } }));
        assert_eq!(
            resolve_preferred_terminal(&json!({ "preferredTerminal": "wt" }), dir.path()),
            "wt"
        );
        // payload 非法值被忽略，回退已保存设置。
        assert_eq!(
            resolve_preferred_terminal(&json!({ "preferredTerminal": "bogus" }), dir.path()),
            "cmd"
        );
        // 无 payload 时读保存值。
        assert_eq!(resolve_preferred_terminal(&json!({}), dir.path()), "cmd");
    }
}
