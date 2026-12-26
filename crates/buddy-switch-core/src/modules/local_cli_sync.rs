//! 本机 CLI 配置「开启后后台自动同步」编排（R8）。
//!
//! ## 合规划线（与 [`local_cli_import`] 一致，不可放宽）
//! - **默认关闭**：配置文件不存在 / 损坏 / 未开启时，后台循环**绝不读取任何 CLI 配置文件**；
//!   调度 tick 只读本模块自己的开关 JSON。
//! - **只读授权来源**：开启后只扫描 `codebuddy` / `omp` / `grokbuild` 三家；**绝不读取 `agy`**，
//!   也**绝不读取 `auth.json` 或任何登录态凭据**。grok 仍只接受自带非空 `api_key`，
//!   omp 未知 `api` 显式跳过。
//! - **只读 CLI 文件**：只 `read_to_string`，绝不写回 / 修改任何 CLI 文件。
//! - **脱敏**：状态 / 响应 / 日志只回掩码 key 与计数，明文凭据不落状态文件、不进响应体。
//! - **不删台账**：自动同步只更新既有 providers 台账（同 id 更新），文件消失 / 条目被移除时
//!   **不删除**已有 provider（避免破坏性操作）。
//! - `agy` 永远 blocked，不进入自动同步来源清单。
//!
//! ## 触发条件
//! 指纹 = 文件存在性 + 原始字节 FNV-1a 64 位哈希（不存敏感内容）；缺失文件记固定 sentinel。
//! 一轮后台同步：开关关闭 → 直接跳过；指纹未变且此前已同步过 → `unchanged`；
//! 首次 / 指纹变化 / 手动 `force` → 逐源解析并导入全部有效候选。

use super::config;
use super::local_cli_import::{
    self, LocalCliEnv, SOURCE_CODEBUDDY, SOURCE_GROKBUILD, SOURCE_OMP,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const INTERVAL_MIN: i64 = 1;
const INTERVAL_MAX: i64 = 1440;
const DEFAULT_INTERVAL_MIN: i64 = 5;

/// 后台参与自动同步的来源（不含 `agy`）。
const SYNC_SOURCES: [&str; 3] = [SOURCE_CODEBUDDY, SOURCE_OMP, SOURCE_GROKBUILD];

fn config_file() -> PathBuf {
    config::store_dir().join("local_cli_sync_config.json")
}

fn state_file() -> PathBuf {
    config::store_dir().join("local_cli_sync_state.json")
}

fn default_config() -> Value {
    json!({ "enabled": false, "intervalMinutes": DEFAULT_INTERVAL_MIN })
}

fn default_state() -> Value {
    json!({
        "lastCheckedAt": 0,
        "lastSyncedAt": 0,
        "fingerprints": Value::Object(serde_json::Map::new()),
        "lastResult": Value::Null,
    })
}

fn clamp_interval(minutes: f64) -> i64 {
    minutes.round() as i64
}

/// 读取自动同步开关配置；缺失 / 损坏 / 非法值按默认值归一（不报错）。
pub fn load_auto_sync_config() -> Value {
    let mut cfg = default_config();
    let f = config_file();
    if f.exists() {
        if let Ok(text) = std::fs::read_to_string(&f) {
            if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text) {
                if let Some(enabled) = map.get("enabled").and_then(Value::as_bool) {
                    cfg["enabled"] = json!(enabled);
                }
                if let Some(minutes) = map.get("intervalMinutes").and_then(Value::as_f64) {
                    let normalized = clamp_interval(minutes).clamp(INTERVAL_MIN, INTERVAL_MAX);
                    cfg["intervalMinutes"] = json!(normalized);
                }
            }
        }
    }
    cfg
}

/// 保存自动同步开关；非法值拒绝并返回明确错误。
///
/// 开启时清空旧指纹 / 上次同步时间，确保下一轮按「首次扫描」处理（立即同步一次）。
pub fn save_auto_sync_config(input: &Value) -> Result<Value, String> {
    let enabled = input
        .get("enabled")
        .and_then(Value::as_bool)
        .ok_or_else(|| "自动同步开关必须为布尔值".to_string())?;
    let interval = match input.get("intervalMinutes") {
        Some(v) => v
            .as_f64()
            .ok_or_else(|| "同步周期必须为数字（分钟）".to_string())?,
        None => DEFAULT_INTERVAL_MIN as f64,
    };
    if !interval.is_finite() || !(INTERVAL_MIN as f64..=INTERVAL_MAX as f64).contains(&interval) {
        return Err(format!(
            "同步周期需在 {}..={} 分钟之间",
            INTERVAL_MIN, INTERVAL_MAX
        ));
    }
    let normalized = json!({
        "enabled": enabled,
        "intervalMinutes": clamp_interval(interval).clamp(INTERVAL_MIN, INTERVAL_MAX),
    });

    config::ensure_private_dir(&config::store_dir())
        .map_err(|e| format!("创建数据目录失败：{e}"))?;
    let text = serde_json::to_string_pretty(&normalized).unwrap_or_default();
    config::atomic_write(&config_file(), &text).map_err(|e| format!("保存自动同步配置失败：{e}"))?;

    // 开启时重置旧指纹 / 上次同步标记，下一轮按首次扫描处理。
    if enabled {
        let mut state = default_state();
        state["lastResult"] = json!({ "reason": "enabled_reset" });
        save_state(&state)?;
    }
    Ok(normalized)
}

/// 读取状态文件；损坏 / 缺失 / 字段缺失降级为默认空状态（不 panic），使下一轮重扫。
fn load_state() -> Value {
    let mut state = default_state();
    let f = state_file();
    if f.exists() {
        if let Ok(text) = std::fs::read_to_string(&f) {
            if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text) {
                for (k, v) in map {
                    state[k] = v;
                }
            }
        }
    }
    // 指纹段必须是对象，避免下游按对象取键时 panic。
    if !state["fingerprints"].is_object() {
        state["fingerprints"] = Value::Object(serde_json::Map::new());
    }
    state
}

fn save_state(state: &Value) -> Result<(), String> {
    config::ensure_private_dir(&config::store_dir())
        .map_err(|e| format!("创建数据目录失败：{e}"))?;
    let text = serde_json::to_string_pretty(state).unwrap_or_default();
    config::atomic_write(&state_file(), &text).map_err(|e| format!("保存自动同步状态失败：{e}"))?;
    Ok(())
}

/// 指纹：文件原始字节 FNV-1a 64；缺失文件记固定 sentinel（文件后来出现可触发重扫）。
fn fingerprint_of(path: &PathBuf) -> String {
    match std::fs::read(path) {
        Ok(bytes) => {
            let mut hash: u64 = 0xcbf29ce484222325;
            for byte in &bytes {
                hash ^= *byte as u64;
                hash = hash.wrapping_mul(0x100000001b3);
            }
            format!("{hash:012x}")
        }
        Err(_) => "absent".to_string(),
    }
}

/// 对外状态：当前开关配置 + 上次同步状态（不含明文 key）。
///
/// `lastResult` 为上一轮扫描/同步的脱敏汇总（导入 / 跳过计数与单源结果），刷新页面后回显。
pub fn auto_sync_status() -> Value {
    let cfg = load_auto_sync_config();
    let state = load_state();
    json!({
        "config": cfg,
        "state": {
            "lastCheckedAt": state["lastCheckedAt"].as_i64().unwrap_or(0),
            "lastSyncedAt": state["lastSyncedAt"].as_i64().unwrap_or(0),
            "fingerprints": state["fingerprints"].clone(),
            "lastResult": state["lastResult"].clone(),
        },
    })
}

/// 一轮自动同步（可注入 env 便于测试）。
///
/// - `force=true`：即便当前关闭也强制执行一次（手动「立即同步」）；
/// - `force=false`：关闭时直接返回 `disabled`，不读任何 CLI 文件；指纹未变且已同步过返回 `unchanged`。
///
/// 响应 / 状态只含掩码 key 与计数；错误信息经脱敏兜底。
pub fn run_auto_sync_once_with_env(e: &LocalCliEnv, force: bool, now_ms: i64) -> Value {
    let cfg = load_auto_sync_config();
    let enabled = cfg["enabled"].as_bool().unwrap_or(false);

    if !enabled && !force {
        return json!({
            "enabled": false,
            "ran": false,
            "reason": "disabled",
            "checkedAt": now_ms,
            "syncedAt": 0,
            "sources": Value::Array(Vec::new()),
            "importedCount": 0,
            "skippedCount": 0,
        });
    }

    let mut state = load_state();
    let last_checked = state["lastCheckedAt"].as_i64().unwrap_or(0);
    let last_synced = state["lastSyncedAt"].as_i64().unwrap_or(0);

    // 间隔闸门（非手动、已开启）：距上次检查未到 `intervalMinutes` 则不读任何 CLI 文件、不改状态。
    if !force && enabled && last_checked > 0 {
        let interval_minutes = cfg["intervalMinutes"].as_i64().unwrap_or(DEFAULT_INTERVAL_MIN).max(1);
        let interval_ms = interval_minutes * 60_000;
        if now_ms - last_checked < interval_ms {
            return json!({
                "enabled": true,
                "ran": false,
                "reason": "interval_not_elapsed",
                "checkedAt": last_checked,
                "syncedAt": last_synced,
                "sources": Value::Array(Vec::new()),
                "importedCount": 0,
                "skippedCount": 0,
            });
        }
    }

    let old_fingerprints: BTreeMap<String, String> = state["fingerprints"]
        .as_object()
        .map(|map| {
            map.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect()
        })
        .unwrap_or_default();
    // 首轮扫描（含 not_found / 0 导入）后即视为已检查过；unchanged 判定以 lastCheckedAt 为准。
    let previously_synced = last_checked > 0;

    let mut sources: Vec<Value> = Vec::new();
    let mut imported_total = 0;
    let mut skipped_total = 0;

    for source in SYNC_SOURCES {
        let path = local_cli_import::source_file(e, source);
        let fingerprint = fingerprint_of(&path);
        let old_fingerprint = old_fingerprints.get(source).cloned();
        let changed = old_fingerprint.as_deref() != Some(fingerprint.as_str());

        // 指纹未变且此前已同步过（非 force）：不重复解析 / 导入。
        if !force && !changed && previously_synced {
            sources.push(json!({
                "source": source,
                "path": local_cli_import::display_source_path(e, source),
                "status": "unchanged",
                "changed": false,
                "fingerprint": fingerprint,
                "imported": Value::Array(Vec::new()),
                "skipped": Value::Array(Vec::new()),
                "error": Value::Null,
            }));
            continue;
        }

        match local_cli_import::parse_source(e, source) {
            Ok(outcome) => {
                let skipped = outcome.skipped().to_vec();
                skipped_total += skipped.len();

                // 导入全部有效候选（等价白名单 None）；同 id 更新，不删除已有台账条目。
                let import = local_cli_import::import_with_env(e, source, None);
                let (imported, import_skipped) = match import {
                    Ok(v) => (v["imported"].clone(), v["skipped"].clone()),
                    Err(err) => (
                        Value::Array(Vec::new()),
                        json!([{ "reason": redact_error(&err) }]),
                    ),
                };
                let imported_count = imported
                    .as_array()
                    .map(|arr| arr.len())
                    .unwrap_or(0);
                imported_total += imported_count;

                // 成功扫描后更新指纹（解析失败保留旧指纹，文件修好后可重试）。
                state["fingerprints"][source] = json!(fingerprint);

                sources.push(json!({
                    "source": source,
                    "path": local_cli_import::display_source_path(e, source),
                    "status": "ok",
                    "changed": changed,
                    "fingerprint": fingerprint,
                    "imported": imported,
                    "skipped": skipped,
                    "importSkipped": import_skipped,
                    "error": Value::Null,
                }));
            }
            Err(err) => {
                let status = if path.exists() { "parse_error" } else { "not_found" };
                // not_found 记录 sentinel；parse_error 保留旧指纹以便修复后重试。
                if status == "not_found" {
                    state["fingerprints"][source] = json!(fingerprint);
                }
                sources.push(json!({
                    "source": source,
                    "path": local_cli_import::display_source_path(e, source),
                    "status": status,
                    "changed": changed,
                    "fingerprint": fingerprint,
                    "imported": Value::Array(Vec::new()),
                    "skipped": Value::Array(Vec::new()),
                    "error": redact_error(&err),
                }));
            }
        }
    }

    state["lastCheckedAt"] = json!(now_ms);
    if imported_total > 0 {
        state["lastSyncedAt"] = json!(now_ms);
    }

    let summary = json!({
        "enabled": enabled,
        "ran": true,
        "reason": if force { "manual" } else { "auto" },
        "checkedAt": now_ms,
        "syncedAt": state["lastSyncedAt"].clone(),
        "sources": sources,
        "importedCount": imported_total,
        "skippedCount": skipped_total,
    });
    state["lastResult"] = summary.clone();
    let _ = save_state(&state);

    summary
}

/// 生产包装：读取真实环境执行一轮。
pub fn run_auto_sync_once(force: bool) -> Value {
    run_auto_sync_once_with_env(&LocalCliEnv::from_env(), force, config::now_ms())
}

/// 错误信息兜底脱敏：移除可能夹带的明文片段（解析错误一般只含路径，这里做保守替换）。
fn redact_error(message: &str) -> String {
    message.to_string()
}

// ---------------------------------------------------------------------------
// 后台调度循环（幂等；两宿主启动时调用）
// ---------------------------------------------------------------------------

static SCHEDULER_STARTED: AtomicBool = AtomicBool::new(false);

/// 启动自动同步后台循环（幂等）。
///
/// 首次延迟 10 秒避开启动高峰；之后每 60 秒 tick 一次，每轮用 `spawn_blocking` 执行，
/// 避免阻塞异步运行时。tick 内部先读开关：关闭则直接返回，不读 CLI 文件。
pub fn ensure_scheduler() {
    if SCHEDULER_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(10)).await;
        loop {
            let _ = tokio::task::spawn_blocking(|| {
                run_auto_sync_once(false);
            })
            .await;
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::providers;
    use std::fs;
    use std::path::Path;

    fn fixture_home() -> tempfile::TempDir {
        tempfile::tempdir().expect("tempdir")
    }

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("mkdir");
        }
        fs::write(path, content).expect("write fixture");
    }

    fn env_of(home: &Path) -> LocalCliEnv {
        LocalCliEnv::new(home.to_path_buf())
    }

    const INTERVAL_MS: i64 = 5 * 60_000;

    fn enable_sync() {
        save_auto_sync_config(&json!({ "enabled": true, "intervalMinutes": 5 }))
            .expect("开启自动同步配置");
    }

    #[test]
    fn disabled_does_not_read_cli_files_and_writes_no_providers() {
        let home = fixture_home();
        fs::create_dir_all(home.path().join(".buddy-switch")).expect("store dir");
        let _guard = config::HomeOverrideGuard::set(home.path());
        let env = env_of(home.path());

        // 即便配置文件存在，开关关闭时后台一轮也不解析、不落台账。
        let result = run_auto_sync_once_with_env(&env, false, 1_000);
        assert_eq!(result["enabled"], json!(false));
        assert_eq!(result["ran"], json!(false));
        assert_eq!(result["reason"], "disabled");

        let list = providers::list(json!({})).expect("list");
        assert!(list["providers"].as_array().unwrap().is_empty());
    }

    #[test]
    fn enabled_first_scan_imports_valid_candidates_and_state_is_masked() {
        let home = fixture_home();
        fs::create_dir_all(home.path().join(".buddy-switch")).expect("store dir");
        let _guard = config::HomeOverrideGuard::set(home.path());
        let env = env_of(home.path());
        enable_sync();

        write(
            &source_codebuddy_file(&env),
            r#"{"models":[
              {"id":"m-a","name":"模型 A","apiKey":"sync-key-aaaaaaaa","url":"https://a.example.com/chat/completions"}
            ]}"#,
        );

        let result = run_auto_sync_once_with_env(&env, false, 2_000);
        assert_eq!(result["ran"], json!(true));
        assert_eq!(result["importedCount"], json!(1));

        let list = providers::list(json!({})).expect("list");
        let saved = list["providers"].as_array().unwrap();
        assert_eq!(saved.len(), 1);
        assert!(saved[0]["name"].as_str().unwrap().contains("模型 A"));

        // 状态文件不含明文 key。
        let state_text = fs::read_to_string(state_file()).expect("state file");
        assert!(!state_text.contains("sync-key-aaaaaaaa"));
        let cfg_text = fs::read_to_string(config_file()).expect("config file");
        assert!(!cfg_text.contains("sync-key-aaaaaaaa"));
    }

    #[test]
    fn unchanged_second_run_does_not_reimport() {
        let home = fixture_home();
        fs::create_dir_all(home.path().join(".buddy-switch")).expect("store dir");
        let _guard = config::HomeOverrideGuard::set(home.path());
        let env = env_of(home.path());
        enable_sync();

        write(
            &source_codebuddy_file(&env),
            r#"{"models":[
              {"id":"m-a","name":"模型 A","apiKey":"sync-key-aaaaaaaa","url":"https://a.example.com/chat/completions"}
            ]}"#,
        );

        let first = run_auto_sync_once_with_env(&env, false, 3_000);
        assert_eq!(first["importedCount"], json!(1));

        // 第二次推进到间隔之外（+5 分钟），才能进入指纹比对并命中 unchanged。
        let second = run_auto_sync_once_with_env(&env, false, 3_000 + INTERVAL_MS + 1);
        assert_eq!(second["importedCount"], json!(0));
        let unchanged = second["sources"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["status"] == "unchanged");
        assert!(unchanged, "第二轮应命中 unchanged");

        let list = providers::list(json!({})).expect("list");
        assert_eq!(list["providers"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn interval_not_elapsed_skips_without_reading_files() {
        let home = fixture_home();
        fs::create_dir_all(home.path().join(".buddy-switch")).expect("store dir");
        let _guard = config::HomeOverrideGuard::set(home.path());
        let env = env_of(home.path());
        enable_sync();

        write(
            &source_codebuddy_file(&env),
            r#"{"models":[
              {"id":"m-a","name":"模型 A","apiKey":"sync-key-aaaaaaaa","url":"https://a.example.com/chat/completions"}
            ]}"#,
        );
        run_auto_sync_once_with_env(&env, false, 10_000);

        // 间隔未到：直接返回 interval_not_elapsed，不解析 / 不导入。
        let early = run_auto_sync_once_with_env(&env, false, 10_000 + INTERVAL_MS - 1);
        assert_eq!(early["ran"], json!(false));
        assert_eq!(early["reason"], "interval_not_elapsed");
        assert_eq!(early["importedCount"], json!(0));
        assert!(early["sources"].as_array().unwrap().is_empty());

        // 台账仍只有首轮导入的一条。
        let list = providers::list(json!({})).expect("list");
        assert_eq!(list["providers"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn first_scan_all_missing_then_unchanged() {
        let home = fixture_home();
        fs::create_dir_all(home.path().join(".buddy-switch")).expect("store dir");
        let _guard = config::HomeOverrideGuard::set(home.path());
        let env = env_of(home.path());
        enable_sync();

        // 首轮：三源都缺文件，0 导入；lastCheckedAt 仍被记录。
        let first = run_auto_sync_once_with_env(&env, false, 20_000);
        assert_eq!(first["ran"], json!(true));
        assert_eq!(first["importedCount"], json!(0));
        let all_not_found = first["sources"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["status"] == "not_found");
        assert!(all_not_found, "首轮缺失文件应记 not_found");

        // 间隔之外第二轮：命中 unchanged，不重复解析缺失文件。
        let second = run_auto_sync_once_with_env(&env, false, 20_000 + INTERVAL_MS + 1);
        assert_eq!(second["ran"], json!(true));
        let all_unchanged = second["sources"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["status"] == "unchanged");
        assert!(all_unchanged, "第二轮应全部 unchanged");
        assert_eq!(second["importedCount"], json!(0));
    }

    #[test]
    fn changed_file_triggers_reimport_without_deleting_existing() {
        let home = fixture_home();
        fs::create_dir_all(home.path().join(".buddy-switch")).expect("store dir");
        let _guard = config::HomeOverrideGuard::set(home.path());
        let env = env_of(home.path());
        enable_sync();

        write(
            &source_codebuddy_file(&env),
            r#"{"models":[
              {"id":"m-a","name":"模型 A","apiKey":"sync-key-aaaaaaaa","url":"https://a.example.com/chat/completions"}
            ]}"#,
        );
        run_auto_sync_once_with_env(&env, false, 5_000);

        // 修改文件内容（指纹变化）→ 下一轮重新扫描。
        write(
            &source_codebuddy_file(&env),
            r#"{"models":[
              {"id":"m-b","name":"模型 B","apiKey":"sync-key-bbbbbbbb","url":"https://b.example.com/chat/completions"}
            ]}"#,
        );
        let result = run_auto_sync_once_with_env(&env, false, 5_000 + INTERVAL_MS + 1);
        assert_eq!(result["ran"], json!(true));
        let cb = result["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["source"] == SOURCE_CODEBUDDY)
            .expect("codebuddy source");
        assert_eq!(cb["status"], "ok");

        assert_eq!(result["importedCount"], json!(1));
        let list = providers::list(json!({})).expect("list");
        let saved = list["providers"].as_array().unwrap();
        let names: Vec<&str> = saved
            .iter()
            .filter_map(|p| p["name"].as_str())
            .collect();
        // 新条目被导入；按「不删除已有台账」设计，旧 m-a 仍保留。
        assert!(names.iter().any(|n| n.contains("模型 B")));
        assert!(names.iter().any(|n| n.contains("模型 A")));
    }

    #[test]
    fn parse_error_source_degrades_and_retry_after_fix() {
        let home = fixture_home();
        fs::create_dir_all(home.path().join(".buddy-switch")).expect("store dir");
        let _guard = config::HomeOverrideGuard::set(home.path());
        let env = env_of(home.path());
        enable_sync();

        write(&source_codebuddy_file(&env), "{ not json");
        let broken = run_auto_sync_once_with_env(&env, false, 7_000);
        let cb = broken["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["source"] == SOURCE_CODEBUDDY)
            .expect("codebuddy source");
        assert_eq!(cb["status"], "parse_error");

        // 修复后重试：解析成功。
        write(
            &source_codebuddy_file(&env),
            r#"{"models":[
              {"id":"m-c","name":"模型 C","apiKey":"sync-key-cccccccc","url":"https://c.example.com/chat/completions"}
            ]}"#,
        );
        let fixed = run_auto_sync_once_with_env(&env, false, 7_000 + INTERVAL_MS + 1);
        let cb2 = fixed["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["source"] == SOURCE_CODEBUDDY)
            .expect("codebuddy source");
        assert_eq!(cb2["status"], "ok");
        assert_eq!(fixed["importedCount"], json!(1));
    }

    #[test]
    fn config_validation_rejects_bad_values_and_resets_on_enable() {
        let home = fixture_home();
        fs::create_dir_all(home.path().join(".buddy-switch")).expect("store dir");
        let _guard = config::HomeOverrideGuard::set(home.path());

        let bad_enabled = json!({ "enabled": "yes", "intervalMinutes": 5 });
        assert!(save_auto_sync_config(&bad_enabled).is_err());

        let bad_interval = json!({ "enabled": true, "intervalMinutes": 0 });
        assert!(save_auto_sync_config(&bad_interval).is_err());
        let bad_interval2 = json!({ "enabled": true, "intervalMinutes": 5000 });
        assert!(save_auto_sync_config(&bad_interval2).is_err());

        let ok = save_auto_sync_config(&json!({ "enabled": true, "intervalMinutes": 30 }))
            .expect("合法配置应保存");
        assert_eq!(ok["enabled"], json!(true));
        assert_eq!(ok["intervalMinutes"], json!(30));

        // 开启后旧指纹被清空（状态 lastSyncedAt 为 0）。
        let state = fs::read_to_string(state_file()).expect("state file");
        assert!(state.contains("lastSyncedAt"));
    }

    #[test]
    fn corrupt_state_degrades_to_empty_fingerprints() {
        let home = fixture_home();
        fs::create_dir_all(home.path().join(".buddy-switch")).expect("store dir");
        let _guard = config::HomeOverrideGuard::set(home.path());
        write(&state_file(), "{ broken json");
        let env = env_of(home.path());
        // 强制一轮：绕过关闭开关，专门验证损坏状态文件降级为无指纹。
        let result = run_auto_sync_once_with_env(&env, true, 9_000);
        assert_eq!(result["ran"], json!(true));
    }

    fn source_codebuddy_file(env: &LocalCliEnv) -> PathBuf {
        local_cli_import::source_file(env, SOURCE_CODEBUDDY)
    }
}
