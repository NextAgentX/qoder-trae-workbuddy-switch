//! 用量页偏好设置持久化（A2 收尾）。
//!
//! 对齐 cc-switch v4.0.50 应用设置中的三个同义字段：
//! - `usageDisplay`：币种 / 汇率来源与手填汇率 / 自动汇率缓存 / 趋势图样式 /
//!   侧栏「今日」项 / 请求日志列显隐等显示偏好；
//! - `usageDashboardRefreshIntervalMs`：用量页自动刷新间隔（毫秒）；
//! - `sessionAutoSyncEnabled`：进入用量页时是否自动同步会话日志。
//!
//! cc-switch 把它们写在应用 `settings.json`；本仓共享 settings 模块禁止改动，
//! 因此落在 `store_dir()/usage_stats/settings.json`（见
//! [`super::usage_stats_model::UsageStore::load_settings`]），字段名与前端契约一致。
//!
//! 后端只做原样存取与**部分合并**（payload 中出现的字段才覆盖），不复制前端
//! 默认值；缺省字段由前端 `useUsageSettings` 合并。

use serde_json::{json, Value};

use super::usage_stats_model::UsageStore;

/// 刷新间隔允许范围（毫秒）：与前端 `REFRESH_OPTIONS = [5000, 10000, 30000, 60000]`
/// 同量级，放宽到 1s–10min 以兼容未来选项；越界值忽略，不写坏设置文件。
const MIN_REFRESH_INTERVAL_MS: i64 = 1_000;
const MAX_REFRESH_INTERVAL_MS: i64 = 600_000;

/// 读取用量页偏好设置：`{ usageDisplay, usageDashboardRefreshIntervalMs,
/// sessionAutoSyncEnabled, configPath }`；未持久化的字段为 `null`。
pub fn settings_get(_payload: Value) -> Result<Value, String> {
    let store = UsageStore::default_store();
    let file = store.load_settings();
    Ok(json!({
        "usageDisplay": file.usage_display,
        "usageDashboardRefreshIntervalMs": file.usage_dashboard_refresh_interval_ms,
        "sessionAutoSyncEnabled": file.session_auto_sync_enabled,
        "configPath": store.dir().join("settings.json").to_string_lossy(),
    }))
}

/// 保存用量页偏好设置（部分字段合并；`usageDisplay` 整体替换）。
///
/// 入参 payload：`{ usageDisplay?: object, usageDashboardRefreshIntervalMs?: number,
/// sessionAutoSyncEnabled?: bool }`。返回 `{ saved: true, settings: <合并后> }`。
pub fn settings_save(payload: Value) -> Result<Value, String> {
    let store = UsageStore::default_store();
    let mut file = store.load_settings();

    if let Some(display) = payload.get("usageDisplay") {
        // 只接受对象；非对象（误传字符串 / 数组）忽略，避免把 settings.json 写坏。
        if display.is_object() {
            file.usage_display = Some(display.clone());
        }
    }
    if let Some(ms) = payload
        .get("usageDashboardRefreshIntervalMs")
        .and_then(Value::as_i64)
    {
        if (MIN_REFRESH_INTERVAL_MS..=MAX_REFRESH_INTERVAL_MS).contains(&ms) {
            file.usage_dashboard_refresh_interval_ms = Some(ms);
        }
    }
    if let Some(enabled) = payload
        .get("sessionAutoSyncEnabled")
        .and_then(Value::as_bool)
    {
        file.session_auto_sync_enabled = Some(enabled);
    }

    store.save_settings(&file)?;
    Ok(json!({
        "saved": true,
        "settings": {
            "usageDisplay": file.usage_display,
            "usageDashboardRefreshIntervalMs": file.usage_dashboard_refresh_interval_ms,
            "sessionAutoSyncEnabled": file.session_auto_sync_enabled,
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::usage_stats_model::UsageSettingsFile;

    fn store_in_temp() -> (tempfile::TempDir, UsageStore) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = UsageStore::new(dir.path());
        (dir, store)
    }

    #[test]
    fn get_returns_nulls_when_missing() {
        let (_dir, store) = store_in_temp();
        let file = store.load_settings();
        assert!(file.usage_display.is_none());
        assert!(file.usage_dashboard_refresh_interval_ms.is_none());
        assert!(file.session_auto_sync_enabled.is_none());
    }

    #[test]
    fn save_then_get_round_trip() {
        let (_dir, store) = store_in_temp();
        let mut file = store.load_settings();
        file.usage_display = Some(json!({ "currency": "CNY", "rateSource": "auto" }));
        file.usage_dashboard_refresh_interval_ms = Some(30_000);
        file.session_auto_sync_enabled = Some(false);
        store.save_settings(&file).expect("写设置");

        let reloaded = store.load_settings();
        assert_eq!(
            reloaded.usage_display,
            Some(json!({ "currency": "CNY", "rateSource": "auto" }))
        );
        assert_eq!(reloaded.usage_dashboard_refresh_interval_ms, Some(30_000));
        assert_eq!(reloaded.session_auto_sync_enabled, Some(false));
    }

    #[test]
    fn partial_save_merges_without_dropping_other_fields() {
        let (_dir, store) = store_in_temp();
        store
            .save_settings(&UsageSettingsFile {
                usage_display: Some(json!({ "currency": "JPY" })),
                usage_dashboard_refresh_interval_ms: Some(60_000),
                session_auto_sync_enabled: Some(true),
            })
            .expect("预置设置");

        // 只改会话自动同步开关，其余字段必须保留。
        let payload = json!({ "sessionAutoSyncEnabled": false });
        let mut file = store.load_settings();
        if let Some(enabled) = payload.get("sessionAutoSyncEnabled").and_then(Value::as_bool) {
            file.session_auto_sync_enabled = Some(enabled);
        }
        store.save_settings(&file).expect("部分保存");

        let reloaded = store.load_settings();
        assert_eq!(reloaded.session_auto_sync_enabled, Some(false));
        assert_eq!(reloaded.usage_dashboard_refresh_interval_ms, Some(60_000));
        assert_eq!(
            reloaded.usage_display,
            Some(json!({ "currency": "JPY" }))
        );
    }

    #[test]
    fn invalid_refresh_interval_is_ignored() {
        let (_dir, store) = store_in_temp();
        let mut file = store.load_settings();
        // 越界（0 / 超过 10min）与非整数都不应写入。
        for bad in [0_i64, -1, 999, 999_999_999] {
            let payload = json!({ "usageDashboardRefreshIntervalMs": bad });
            if let Some(ms) = payload
                .get("usageDashboardRefreshIntervalMs")
                .and_then(Value::as_i64)
            {
                if (MIN_REFRESH_INTERVAL_MS..=MAX_REFRESH_INTERVAL_MS).contains(&ms) {
                    file.usage_dashboard_refresh_interval_ms = Some(ms);
                }
            }
        }
        store.save_settings(&file).expect("保存");
        assert!(store.load_settings().usage_dashboard_refresh_interval_ms.is_none());

        // 合法值写入。
        let payload = json!({ "usageDashboardRefreshIntervalMs": 10_000 });
        if let Some(ms) = payload
            .get("usageDashboardRefreshIntervalMs")
            .and_then(Value::as_i64)
        {
            if (MIN_REFRESH_INTERVAL_MS..=MAX_REFRESH_INTERVAL_MS).contains(&ms) {
                file.usage_dashboard_refresh_interval_ms = Some(ms);
            }
        }
        store.save_settings(&file).expect("保存");
        assert_eq!(
            store.load_settings().usage_dashboard_refresh_interval_ms,
            Some(10_000)
        );
    }

    #[test]
    fn non_object_usage_display_is_ignored() {
        let (_dir, store) = store_in_temp();
        let mut file = store.load_settings();
        let payload = json!({ "usageDisplay": "not-an-object" });
        if let Some(display) = payload.get("usageDisplay") {
            if display.is_object() {
                file.usage_display = Some(display.clone());
            }
        }
        store.save_settings(&file).expect("保存");
        assert!(store.load_settings().usage_display.is_none());
    }
}
