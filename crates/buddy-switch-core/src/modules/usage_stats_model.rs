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

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::modules::state_store;

/// `records.json` 记录口径版本。
///
/// v2：Codex `token_usage_record` 与 `token_count` 配对去重（同一次请求只记一条）、
/// `output_tokens` 不再叠加 reasoning、`requestId` 改为 `线程:ordinal`（跨 rollout 文件
/// 去重）、记录 `cost_multiplier`（优先档 2 倍费率）。低于当前版本的快照整体作废，
/// 由下一次 sync 全量重扫重建（旧快照里双计 / 口径错误的记录不再保留）。
/// v3：输入 token 语义（`input_token_semantics`，对齐 cc-switch：0 旧口径 / 1 缓存包含 /
/// 2 新鲜输入）、Codex 模型名去网关前缀、Codex 速率档重置与长上下文/极速档计费。
/// 聚合层按语义还原「新鲜输入」后再算真实 Tokens 与缓存命中率（旧口径把 Codex 的
/// 缓存包含输入直接相加，真实 Tokens 虚高、命中率被压半）。
/// v4：DeepSeek 峰谷计价（`pricing_tier` + 供应商台账峰谷时段，对齐 cc-switch
/// `peak_pricing.rs`），并改用流式 zstd 读取超大 Codex 压缩 rollout（补回 7 个被 128MB
/// 解压上限拒收的文件）。
pub(crate) const RECORDS_VERSION: u32 = 4;

fn default_cost_multiplier() -> f64 {
    1.0
}

fn is_unit_multiplier(value: &f64) -> bool {
    (*value - 1.0).abs() < f64::EPSILON
}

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
    /// 输入 token 语义（对齐 cc-switch `input_token_semantics`）：
    /// `None`/`Some(0)` 旧口径（缓存包含型 app 的 input 含缓存读）、`Some(1)` 含缓存读+写、
    /// `Some(2)` 已是新鲜输入。聚合层据此还原新鲜输入。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_token_semantics: Option<u8>,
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
    /// 计费倍率：Codex 优先档（`service_tier=priority`）按 2 倍费率计费，对齐 cc-switch
    /// `pricing_tier=fast` 的 `cost_multiplier=2`；普通档与其它 Agent 为 1.0。
    #[serde(default = "default_cost_multiplier", skip_serializing_if = "is_unit_multiplier")]
    pub cost_multiplier: f64,
    /// 峰谷档位（对齐 cc-switch `proxy_request_logs.pricing_tier`）：`"peak"` / `"off_peak"`；
    /// 不分峰谷的模型或未配置分峰谷供应商时为 `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pricing_tier: Option<String>,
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

/// 会话日志扫描缓存（`usage_stats/scan_cache.json`）。
///
/// 逐分钟全量重扫本机会话日志（Codex 单个 rollout 可达数百 MB）会把整个界面拖卡：
/// 每个文件记下上次成功解析时的指纹（`mtime_ms:size`），`sync` 时指纹一致即跳过
/// 读盘与 JSON 解析。`version` 是解析规则版本，口径变化时 +1 使旧缓存整体作废、
/// 强制重扫一轮；`last_sync` 每轮同步都会刷新，供界面「最近同步」展示（即使本轮
/// 没有新记录、不重写 records.json）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScanCacheFile {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub last_sync: Option<i64>,
    #[serde(default)]
    pub files: HashMap<String, ScanCacheEntry>,
}

/// 单个会话日志文件的扫描缓存条目。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScanCacheEntry {
    /// 文件指纹 `mtime_ms:size`（OpenCode 库附带 `-wal` 文件指纹）。
    pub fingerprint: String,
    /// 上次解析出的记录条数：缓存命中时据此还原 `skipped` 统计。
    #[serde(default)]
    pub records: u64,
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
    /// 是否包含 models.dev 公共常用模型（对齐 cc-switch includeCommonModels）。
    #[serde(default)]
    pub include_common_models: Option<bool>,
    /// 用户在 ModelsDevPickerDialog 中显式选中的模型 key 列表。
    #[serde(default)]
    pub selected_model_keys: Option<Vec<String>>,
    /// 用户显式排除的公共常用模型 key 列表。
    #[serde(default)]
    pub excluded_common_model_keys: Option<Vec<String>>,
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

/// 用量页偏好设置（A2 对齐 cc-switch 应用设置中的同义字段）。
///
/// cc-switch 把 `usageDisplay`、`usageDashboardRefreshIntervalMs`、
/// `sessionAutoSyncEnabled` 存在应用设置 `settings.json`；本仓不改动共享
/// settings 模块，而是落在 `store_dir()/usage_stats/settings.json`，字段同义：
/// - `usageDisplay`：币种 / 汇率 / 趋势图 / 侧栏今日 / 请求日志列等显示偏好（整体 JSON）；
/// - `usageDashboardRefreshIntervalMs`：用量页自动刷新间隔（毫秒）；
/// - `sessionAutoSyncEnabled`：进入用量页时是否自动同步会话日志。
///
/// 缺省（`None`）由前端合并默认值；后端只做原样存取与部分合并，不复制前端字段默认。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UsageSettingsFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_display: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_dashboard_refresh_interval_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_auto_sync_enabled: Option<bool>,
}

/// 记录快照文件的缓存指纹：路径作为缓存 key（跨测试 / 多 store 隔离），
/// `mtime_ms + len` 判定文件是否变化；文件缺失记 `exists=false`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileFingerprint {
    exists: bool,
    len: u64,
    mtime_ms: i64,
}

fn path_fingerprint(path: &Path) -> FileFingerprint {
    match std::fs::metadata(path) {
        Ok(meta) => {
            let mtime_ms = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            FileFingerprint {
                exists: true,
                len: meta.len(),
                mtime_ms,
            }
        }
        Err(_) => FileFingerprint {
            exists: false,
            len: 0,
            mtime_ms: 0,
        },
    }
}

struct RecordsEntry {
    fingerprint: FileFingerprint,
    snapshot: Arc<RecordsSnapshot>,
}

/// 进程内快照缓存：按 records.json 路径隔离。
///
/// 记录文件未变化时不重复读盘 / 反序列化（50 MB 级快照）；任何写路径
/// （`save_records`）在落盘后显式失效本条目与派生结果缓存。
static RECORDS_CACHE: OnceLock<Mutex<HashMap<PathBuf, RecordsEntry>>> = OnceLock::new();

fn records_cache() -> &'static Mutex<HashMap<PathBuf, RecordsEntry>> {
    RECORDS_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 失效指定路径的记录快照缓存条目（写路径落盘后调用）。
fn invalidate_records_cache(path: &Path) {
    records_cache()
        .lock()
        .expect("用量记录缓存锁被中毒")
        .remove(path);
}

/// 派生结果（overview / logs）有界缓存条目。
#[derive(Clone)]
struct DerivedEntry {
    key: String,
    value: Value,
}

/// 派生缓存容量：不同过滤条件 / 分页各占一条，FIFO 淘汰，避免内存随查询增长。
const DERIVED_CACHE_CAPACITY: usize = 16;

static OVERVIEW_CACHE: OnceLock<Mutex<Vec<DerivedEntry>>> = OnceLock::new();
static LOGS_CACHE: OnceLock<Mutex<Vec<DerivedEntry>>> = OnceLock::new();

fn derived_cache(kind: DerivedKind) -> &'static Mutex<Vec<DerivedEntry>> {
    match kind {
        DerivedKind::Overview => OVERVIEW_CACHE.get_or_init(|| Mutex::new(Vec::new())),
        DerivedKind::Logs => LOGS_CACHE.get_or_init(|| Mutex::new(Vec::new())),
    }
}

/// 派生缓存类别（与 records 缓存一起失效）。
#[derive(Clone, Copy)]
pub(crate) enum DerivedKind {
    Overview,
    Logs,
}

fn derived_get(kind: DerivedKind, key: &str) -> Option<Value> {
    let guard = derived_cache(kind)
        .lock()
        .expect("用量派生缓存锁被中毒");
    guard.iter().find(|e| e.key == key).map(|e| e.value.clone())
}

fn derived_put(kind: DerivedKind, key: String, value: Value) {
    let mut guard = derived_cache(kind)
        .lock()
        .expect("用量派生缓存锁被中毒");
    guard.retain(|e| e.key != key);
    guard.push(DerivedEntry { key, value });
    if guard.len() > DERIVED_CACHE_CAPACITY {
        let overflow = guard.len() - DERIVED_CACHE_CAPACITY;
        guard.drain(0..overflow);
    }
}

/// 递归规范化 JSON：对象 key 按字典序排序（数组保序），用于派生缓存 key 归一化。
fn canonicalize(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map
                .iter()
                .map(|(k, v)| (k.clone(), canonicalize(v)))
                .collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            let mut out = serde_json::Map::new();
            for (k, v) in entries {
                out.insert(k, v);
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonicalize).collect()),
        other => other.clone(),
    }
}

/// 规范化后的缓存 key：同一过滤条件即便键序不同也生成同一字符串。
pub(crate) fn canonical_cache_key(payload: &Value) -> String {
    serde_json::to_string(&canonicalize(payload)).unwrap_or_default()
}

/// 测试钩子：某类别派生缓存当前条目数（仅用于断言键序归一化，不影响对外 API）。
#[cfg(test)]
pub(crate) fn derived_cache_len(kind: DerivedKind) -> usize {
    derived_cache(kind)
        .lock()
        .expect("用量派生缓存锁被中毒")
        .len()
}

/// 派生缓存读取（按类别 + 复合 key 命中）。
pub(crate) fn derived_cache_get(kind: DerivedKind, key: &str) -> Option<Value> {
    derived_get(kind, key)
}

/// 派生缓存写入（有界 FIFO 淘汰）。
pub(crate) fn derived_cache_put(kind: DerivedKind, key: String, value: Value) {
    derived_put(kind, key, value)
}

/// 清空所有派生结果缓存（记录快照写入 / 定价重算后调用）。
fn invalidate_derived_caches() {
    if let Some(cache) = OVERVIEW_CACHE.get() {
        cache.lock().expect("用量派生缓存锁被中毒").clear();
    }
    if let Some(cache) = LOGS_CACHE.get() {
        cache.lock().expect("用量派生缓存锁被中毒").clear();
    }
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

    /// records.json 当前指纹的字符串键，供派生结果缓存把「数据快照版本」纳入 key。
    pub(crate) fn records_fingerprint_key(&self) -> String {
        let fp = path_fingerprint(&self.records_path());
        format!("{}|{}|{}", fp.exists, fp.len, fp.mtime_ms)
    }

    fn scan_cache_path(&self) -> PathBuf {
        self.dir.join("scan_cache.json")
    }

    /// 读取会话日志扫描缓存；缺失 / 损坏时回落空缓存（下轮同步全量扫一遍后重建）。
    pub fn load_scan_cache(&self) -> ScanCacheFile {
        state_store::load_json_or_default(self.scan_cache_path())
    }

    /// 原子写回扫描缓存（小文件，每轮同步都会刷新 `lastSync`）。
    pub fn save_scan_cache(&self, cache: &ScanCacheFile) -> Result<(), String> {
        state_store::ensure_parent_dir(self.scan_cache_path())
            .map_err(|e| format!("创建用量统计目录失败：{e}"))?;
        state_store::write_json_atomic(self.scan_cache_path(), cache)
            .map_err(|e| format!("写入扫描缓存失败：{e}"))
    }

    /// 最近一次成功同步的时间标记（scan_cache.json）；老数据缺该文件时为 None。
    pub fn last_sync_marker(&self) -> Option<i64> {
        self.load_scan_cache().last_sync
    }

    fn pricing_path(&self) -> PathBuf {
        self.dir.join("pricing.json")
    }

    /// 读取请求快照（进程内缓存命中时不重复读盘 / 解析）。
    ///
    /// 返回 `Arc` 共享快照：读路径（overview / logs / forecast / quality / detail）
    /// 不再逐条深拷贝 50 MB 记录；需要改写快照的写路径用 [`UsageStore::load_records`]。
    pub fn load_records_arc(&self) -> Arc<RecordsSnapshot> {
        let path = self.records_path();
        let fingerprint = path_fingerprint(&path);
        if let Some(entry) = records_cache()
            .lock()
            .expect("用量记录缓存锁被中毒")
            .get(&path)
        {
            if entry.fingerprint == fingerprint {
                return entry.snapshot.clone();
            }
        }

        let snapshot: RecordsSnapshot = state_store::load_json_or_default(&path);
        let entry = RecordsEntry {
            fingerprint,
            snapshot: Arc::new(snapshot),
        };
        records_cache()
            .lock()
            .expect("用量记录缓存锁被中毒")
            .insert(path.clone(), entry);
        records_cache()
            .lock()
            .expect("用量记录缓存锁被中毒")
            .get(&path)
            .expect("刚写入的缓存条目")
            .snapshot
            .clone()
    }

    /// 读取请求快照的拥有副本（供改写后落盘的写路径使用；热读路径用
    /// [`UsageStore::load_records_arc`] 避免深拷贝）。
    ///
    /// 文件缺失 / 损坏时回落空快照（state_store 会 eprintln 告警）。
    pub fn load_records(&self) -> RecordsSnapshot {
        (*self.load_records_arc()).clone()
    }

    /// 原子写回请求快照（自动建目录）；落盘后失效记录缓存与派生结果缓存。
    pub fn save_records(&self, snapshot: &RecordsSnapshot) -> Result<(), String> {
        // ensure_parent_dir 按「文件路径的父目录」建目录，故传 records.json 而非目录本身，
        // 否则 `usage_stats/` 子目录不会被创建（Windows 写文件报 os error 3）。
        state_store::ensure_parent_dir(self.records_path())
            .map_err(|e| format!("创建用量统计目录失败：{e}"))?;
        state_store::write_json_atomic(self.records_path(), snapshot)
            .map_err(|e| format!("写入用量快照失败：{e}"))?;
        invalidate_records_cache(&self.records_path());
        invalidate_derived_caches();
        Ok(())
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

    fn settings_path(&self) -> PathBuf {
        self.dir.join("settings.json")
    }

    /// 读取用量页偏好设置；文件缺失 / 损坏时回落默认空设置（state_store 会告警）。
    pub fn load_settings(&self) -> UsageSettingsFile {
        state_store::load_json_or_default(self.settings_path())
    }

    /// 原子写回用量页偏好设置（自动建目录）。
    pub fn save_settings(&self, file: &UsageSettingsFile) -> Result<(), String> {
        state_store::ensure_parent_dir(self.settings_path())
            .map_err(|e| format!("创建用量统计目录失败：{e}"))?;
        state_store::write_json_atomic(self.settings_path(), file)
            .map_err(|e| format!("写入用量设置失败：{e}"))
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
                input_token_semantics: None,
                output_tokens: 2,
                cache_read_tokens: 0,
                cache_creation_tokens: 0,
                input_cost_usd: 0.0,
                output_cost_usd: 0.0,
                cache_read_cost_usd: 0.0,
                cache_creation_cost_usd: 0.0,
                cost_multiplier: 1.0,
                pricing_tier: None,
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

    fn test_record(request_id: &str) -> UsageRecord {
        UsageRecord {
            request_id: request_id.into(),
            provider_id: "p".into(),
            provider_name: "P".into(),
            app_type: "claude-code".into(),
            model: "m".into(),
            request_model: None,
            pricing_model: None,
            input_tokens: 1,
            fresh_input_tokens: None,
            input_token_semantics: None,
            output_tokens: 2,
            cache_read_tokens: 0,
            cache_creation_tokens: 0,
            input_cost_usd: 0.0,
            output_cost_usd: 0.0,
            cache_read_cost_usd: 0.0,
            cache_creation_cost_usd: 0.0,
            cost_multiplier: 1.0,
            pricing_tier: None,
            total_cost_usd: 0.0,
            latency_ms: None,
            status_code: 200,
            error_message: None,
            created_at: 1,
            data_source: "test".into(),
        }
    }

    #[test]
    fn records_cache_returns_shared_arc_and_refreshes_after_external_write() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = UsageStore::new(dir.path());
        store
            .save_records(&RecordsSnapshot {
                version: 1,
                last_sync: Some(1),
                records: vec![test_record("r1")],
            })
            .expect("写快照");

        let first = store.load_records_arc();
        let second = store.load_records_arc();
        // 命中进程内缓存：两次 Arc 指向同一份快照，热读路径无深拷贝。
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(first.records.len(), 1);

        // 外部旁路改写文件（损坏 / 其它进程写入）：指纹变化，缓存必须失效重读。
        std::fs::write(store.records_path(), b"{broken").unwrap();
        let third = store.load_records_arc();
        assert!(third.records.is_empty());
    }

    #[test]
    fn records_cache_isolated_by_store_path() {
        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();
        let store_a = UsageStore::new(dir_a.path());
        let store_b = UsageStore::new(dir_b.path());
        store_a
            .save_records(&RecordsSnapshot {
                version: 1,
                last_sync: None,
                records: vec![test_record("a")],
            })
            .unwrap();
        store_b
            .save_records(&RecordsSnapshot {
                version: 1,
                last_sync: None,
                records: vec![test_record("b")],
            })
            .unwrap();
        // 缓存 key 含路径：两个临时目录的快照互不污染。
        assert_eq!(store_a.load_records_arc().records[0].request_id, "a");
        assert_eq!(store_b.load_records_arc().records[0].request_id, "b");
    }
}
