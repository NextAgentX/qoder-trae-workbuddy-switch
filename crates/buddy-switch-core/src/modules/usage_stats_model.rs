//! 使用量统计 —— 内部数据模型、JSON 快照存储与通用工具。
//!
//! 本模块是 `usage_stats` 功能 tab 的私有实现层（由主文件
//! `usage_stats.rs` 以 `#[path]` 挂入，不单独注册到 `modules/mod.rs`）。
//!
//! ## 持久化布局（`store_dir()/usage_stats/`）
//!
//! - `records.json`：全量请求级用量快照 `{ version, lastSync, records[] }`。
//!   同步时全量重扫本机 Agent 会话日志，按 `requestId` 与快照合并去重后整体原子写回；
//!   文件缺失 / 损坏时回落空快照（`state_store::load_json_or_default` 会显式告警），
//!   下一次 sync 重新导入，不会 panic。
//! - `pricing.json`：用户在定价抽屉里保存的覆盖价 `{ entries[] }`，按 `modelId` upsert，
//!   读取时与内置默认价表合并（见 [`super::usage_stats_pricing`]）。
//!
//! 金额在内部以 `f64` 参与计算，**出参一律格式化为 6 位小数字符串**
//! （[`money6`]），避免浮点噪音泄漏到前端；前端只负责展示格式化。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::modules::state_store;

/// 一条请求级用量记录（对应前端 `RequestLog`，落盘字段为 camelCase）。
///
/// 成本四项在磁盘快照里存 `f64`；经 `logs` 出口时再转成字符串。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UsageRecord {
    pub request_id: String,
    pub provider_id: String,
    pub provider_name: String,
    pub app_type: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pricing_model: Option<String>,
    pub input_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fresh_input_tokens: Option<u64>,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_creation_tokens: u64,
    #[serde(default)]
    pub input_cost_usd: f64,
    #[serde(default)]
    pub output_cost_usd: f64,
    #[serde(default)]
    pub cache_read_cost_usd: f64,
    #[serde(default)]
    pub cache_creation_cost_usd: f64,
    pub total_cost_usd: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u64>,
    pub status_code: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    pub created_at: i64,
    #[serde(default)]
    pub data_source: String,
}

/// `records.json` 快照根结构。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecordsSnapshot {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub last_sync: Option<i64>,
    #[serde(default)]
    pub records: Vec<UsageRecord>,
}

/// 一条模型定价（对应前端 `ModelPricing`，金额为字符串）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PricingEntry {
    pub model_id: String,
    pub display_name: String,
    pub input_cost_per_million: String,
    pub output_cost_per_million: String,
    pub cache_read_cost_per_million: String,
    pub cache_creation_cost_per_million: String,
}

/// 在线价同步（models.dev）元信息：写在 `pricing.json` 根的 `meta` 段。
///
/// 网络失败时**不覆盖**既有 `meta.lastSyncAt`；失败原因记 `lastError`，下次成功清空。
/// `auto_sync_enabled` 缺省（None）按启用处理，与 cc-switch 配置默认 `auto_sync_enabled: true`
/// 一致；显式 `false` 时启动/后台同步跳过，手动「立即同步」以 `force` 绕过新鲜度判断。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PricingSyncMeta {
    #[serde(default)]
    pub last_sync_at: Option<i64>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub auto_sync_enabled: Option<bool>,
}

/// `pricing.json` 根结构（用户覆盖价 + 在线价同步元信息）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PricingFile {
    #[serde(default)]
    pub entries: Vec<PricingEntry>,
    #[serde(default)]
    pub meta: Option<PricingSyncMeta>,
}

/// 用量统计模块的存储句柄：`base/usage_stats/`。
///
/// 生产侧用 [`UsageStore::default_store`]（`config::store_dir()`）；
/// 单测用 [`UsageStore::new`] 指向临时目录，避免污染真实 `~/.buddy-switch`。
#[derive(Debug, Clone)]
pub(crate) struct UsageStore {
    dir: PathBuf,
}

impl UsageStore {
    pub fn new(base: &Path) -> Self {
        Self {
            dir: base.join("usage_stats"),
        }
    }

    /// 生产存储：`~/.buddy-switch/usage_stats/`。
    pub fn default_store() -> Self {
        Self::new(&crate::modules::config::store_dir())
    }

    /// 存储目录（单测构造坏快照时使用；生产路径由内部方法使用）。
    #[allow(dead_code)]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn records_path(&self) -> PathBuf {
        self.dir.join("records.json")
    }

    fn pricing_path(&self) -> PathBuf {
        self.dir.join("pricing.json")
    }

    /// 读取请求快照；文件缺失 / 损坏时回落空快照（state_store 会 eprintln 告警）。
    pub fn load_records(&self) -> RecordsSnapshot {
        state_store::load_json_or_default(self.records_path())
    }

    /// 原子写回请求快照（自动建目录）。
    pub fn save_records(&self, snapshot: &RecordsSnapshot) -> Result<(), String> {
        // ensure_parent_dir 按「文件路径的父目录」建目录，故传 records.json 而非目录本身，
        // 否则 `usage_stats/` 子目录不会被创建（Windows 写文件报 os error 3）。
        state_store::ensure_parent_dir(self.records_path())
            .map_err(|e| format!("创建用量统计目录失败：{e}"))?;
        state_store::write_json_atomic(self.records_path(), snapshot)
            .map_err(|e| format!("写入用量快照失败：{e}"))
    }

    /// 读取用户保存的定价覆盖；缺失 / 损坏时为空。
    pub fn load_pricing_overrides(&self) -> PricingFile {
        state_store::load_json_or_default(self.pricing_path())
    }

    /// 原子写回定价覆盖文件。
    pub fn save_pricing(&self, file: &PricingFile) -> Result<(), String> {
        state_store::ensure_parent_dir(self.pricing_path())
            .map_err(|e| format!("创建用量统计目录失败：{e}"))?;
        state_store::write_json_atomic(self.pricing_path(), file)
            .map_err(|e| format!("写入定价文件失败：{e}"))
    }
}

/// 金额固定 6 位小数（USD），非有限值按 0 处理，负数钳为 0。
pub(crate) fn money6(value: f64) -> String {
    let v = if value.is_finite() && value > 0.0 { value } else { 0.0 };
    format!("{v:.6}")
}

/// 解析定价字符串为 f64；非法 / 缺失按 0 处理（定价表由用户可编辑，不能因一条坏值整体失败）。
pub(crate) fn parse_price(value: &str) -> f64 {
    value.trim().parse::<f64>().unwrap_or(0.0).max(0.0)
}

/// 当前 UTC 毫秒时间戳。
pub(crate) fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// 毫秒时间戳 → 本地时区 `YYYY-MM-DD`（日桶分组用）。
pub(crate) fn ms_to_date_string(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|dt| dt.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| "1970-01-01".to_string())
}

/// 把会话日志里的时间戳（RFC3339 / 常见宽松格式 / 纯日期）解析为 UTC 毫秒。
///
/// Claude 日志偶发 `2026-04-05T12:0:00Z` 这种单位数时分（非严格 RFC3339），
/// 因此除 `parse_from_rfc3339` 外再兜底几种 `NaiveDateTime` 格式。
pub(crate) fn parse_iso_to_ms(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s) {
        return Some(dt.timestamp_millis());
    }
    // 去掉结尾 Z 后按 naive 格式解析（Z 表示 UTC，naive 按 UTC 解释即可）。
    let stripped = s.strip_suffix('Z').unwrap_or(s);
    const FORMATS: [&str; 4] = [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
    ];
    for fmt in FORMATS {
        if let Ok(nd) = chrono::NaiveDateTime::parse_from_str(stripped, fmt) {
            return Some(
                chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(nd, chrono::Utc)
                    .timestamp_millis(),
            );
        }
    }
    if let Ok(date) = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        let nd = date.and_hms_opt(0, 0, 0)?;
        return Some(
            chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(nd, chrono::Utc)
                .timestamp_millis(),
        );
    }
    None
}

/// 从 JSON 对象里按候选键名取 `i64`（兼容前端 camelCase 与历史 snake_case）。
pub(crate) fn opt_i64_any(value: &serde_json::Value, keys: &[&str]) -> Option<i64> {
    keys.iter().find_map(|key| {
        value
            .get(*key)
            .and_then(|v| v.as_i64())
            .or_else(|| value.get(*key).and_then(|v| v.as_f64()).map(|f| f as i64))
    })
}

/// 从 JSON 对象里按候选键名取非空字符串。
pub(crate) fn opt_str_any<'a>(value: &'a serde_json::Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|key| value.get(*key).and_then(|v| v.as_str()))
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money6_fixed_six_decimals_and_clamps_negative() {
        assert_eq!(money6(1.2), "1.200000");
        assert_eq!(money6(0.0000001), "0.000000");
        assert_eq!(money6(-3.0), "0.000000");
        assert_eq!(money6(f64::NAN), "0.000000");
    }

    #[test]
    fn parse_price_fallback_zero() {
        assert_eq!(parse_price("3.5"), 3.5);
        assert_eq!(parse_price(" 0.25 "), 0.25);
        assert_eq!(parse_price("abc"), 0.0);
        assert_eq!(parse_price("-1"), 0.0);
    }

    #[test]
    fn iso_parse_handles_strict_and_lenient() {
        assert_eq!(
            parse_iso_to_ms("2026-04-05T12:00:00Z"),
            Some(chrono::DateTime::parse_from_rfc3339("2026-04-05T12:00:00Z")
                .unwrap()
                .timestamp_millis())
        );
        // 单位数时分（非严格 RFC3339）也能解析。
        assert!(parse_iso_to_ms("2026-04-05T12:0:00Z").is_some());
        assert!(parse_iso_to_ms("2026-04-05").is_some());
        assert_eq!(parse_iso_to_ms("not-a-date"), None);
        assert_eq!(parse_iso_to_ms(""), None);
    }

    #[test]
    fn date_string_is_local_day() {
        // 仅断言格式与可解析，不依赖测试机时区的具体偏移。
        let ms = chrono::Utc::now().timestamp_millis();
        let d = ms_to_date_string(ms);
        assert_eq!(d.len(), 10);
        assert!(d.contains('-'));
    }

    #[test]
    fn store_round_trip_in_temp_dir() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = UsageStore::new(dir.path());
        assert!(store.load_records().records.is_empty());
        let snap = RecordsSnapshot {
            version: 1,
            last_sync: Some(123),
            records: vec![UsageRecord {
                request_id: "r1".into(),
                provider_id: "p".into(),
                provider_name: "P".into(),
                app_type: "claude-code".into(),
                model: "m".into(),
                request_model: None,
                pricing_model: None,
                input_tokens: 1,
                fresh_input_tokens: None,
                output_tokens: 2,
                cache_read_tokens: 0,
                cache_creation_tokens: 0,
                input_cost_usd: 0.0,
                output_cost_usd: 0.0,
                cache_read_cost_usd: 0.0,
                cache_creation_cost_usd: 0.0,
                total_cost_usd: 0.0,
                latency_ms: None,
                status_code: 200,
                error_message: None,
                created_at: 1,
                data_source: "test".into(),
            }],
        };
        store.save_records(&snap).expect("写快照");
        let loaded = store.load_records();
        assert_eq!(loaded.records.len(), 1);
        assert_eq!(loaded.records[0].request_id, "r1");
        assert_eq!(loaded.last_sync, Some(123));
    }

    #[test]
    fn corrupt_snapshot_falls_back_to_empty() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = UsageStore::new(dir.path());
        std::fs::create_dir_all(store.dir()).unwrap();
        std::fs::write(store.records_path(), b"{broken json").unwrap();
        let loaded = store.load_records();
        assert!(loaded.records.is_empty());
    }
}
