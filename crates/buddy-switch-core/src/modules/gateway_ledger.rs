//! Trae / Qoder 的**网关逐日账本**（WB `token_daily` 的网关部分在这两个平台上的等价物）。
//!
//! ## 为什么需要它（issue #63 的账本视图缺这两个平台）
//!
//! 账本视图要回答「这段窗口里，**网关**这本账每天多少」。WorkBuddy 的答案来自
//! [`crate::modules::token_daily`]（后台周期把 `gateway_logs.json` 增量累加到 90 天落库）。
//! Trae / Qoder 原先只有**环形日志本身**（保留 `log_keep` 条，缺省 200）——
//! 那是一个「最近几百次请求」的窗口，滚过去就没了：
//!
//! - 30 天窗口里它只能覆盖今天最近的一段，**其余日子既不是 0 也不可得**；
//! - 重启后日志仍在，但一旦窗口滚过某天，那天的量就**永远补不回来**。
//!
//! 所以这里做的不是「再读一遍日志」，而是**落库**：每轮只把 `ts > 水位线` 的新条目
//! 累加进当日桶（与 `token_daily::gateway_round` 同一套增量语义），保留 90 天。
//!
//! ## 三条硬约束（与 `token_daily` 同源，改这里之前先读）
//!
//! 1. **只读上游**：绝不改网关写路径、绝不改日志文件。
//! 2. **只增不减**：桶是累加的，不是「当前窗口快照」—— 环形裁剪滚掉一条已记账的请求时，
//!    数字不许倒退（`token_daily` 2026-10-15 的实测事故：CN 桶 10.3M → 3.6M → 18.7M）。
//! 3. **各维度合计 = 总量**：密钥 / 模型 / 账号 / 端点由**同一次扫描、同一水位线**产出，
//!    任何一边多算一条，页面上「按模型合计 = 网关总量」这条自洽约束当场破掉。
//!
//! ## 与 WB 的**刻意差异**
//!
//! | 维度 | WB `token_daily` | 本模块 |
//! |:--|:--|:--|
//! | 作用域轴 | `Region`（cn / global） | `LedgerScope`（cn / global / **unlabeled**） |
//! | 客户端桶 | 有（扫 jsonl） | **没有**：Trae 无可解析的客户端落盘，Qoder 的客户端用量另有 `qoder::usage` |
//! | 归属判定 | 行内 `region` | Trae 看 `variant`、Qoder 看 `region`（见 [`scope_of`]） |
//! | credit 字段 | `credit` | `credit` 或 `credits`（Qoder 网关写的是后者） |
//!
//! `unlabeled` 是**旧日志**的归属（Trae 早于 `variant` 字段、Qoder 早于 `region` 字段）——
//! 单列一档而不是丢掉或塞进 cn：丢掉会让「全部」小于两边之和，塞进 cn 会把国际流量
//! 记到国内账上。两条都是**伪造**。

use chrono::{Duration as ChronoDuration, Local, NaiveDate, TimeZone, Timelike};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::modules::config::{atomic_write, now_ms};
use crate::modules::qoder::paths as qoder_paths;
/* ★ 「按密钥」维度的桶键判据**只留一份**（`token_daily::key_bucket_of`）：三种
「没有 Key」的区分（键不存在 / 值为 null / 带上归属的 id）必须在两条账本上逐字相同，
否则同一个请求在 WB 与 Trae 的排行里会落进不同的桶，用户看到两套口径。 */
use crate::modules::token_daily::key_bucket_of;
use crate::modules::trae::paths as trae_paths;
use crate::modules::trae::variant::TraeVariant;

/// 落盘保留天数（与 `token_daily::TOKEN_DAILY_RETENTION_DAYS` 同值：同一张账本视图要能选 90 天）。
pub const LEDGER_RETENTION_DAYS: i64 = 90;
/// 条数安全网（保留窗内仍可能出现病态 / 未来的日期，超出即丢最旧）。
pub const LEDGER_MAX_DAYS: usize = 400;
/// 存储 schema 版本。
///
/// v2（2026-10-28）：`DayRecord` 新增 `keys` 维度 + `keysPartial`（用量页「按密钥看用量」
/// 的正确数据源）。旧文件缺这两个字段 ⇒ `serde(default)` 读成空，由 `record` 的
/// **播种轮**（`seed_keys`）把当天已有用量整窗补一次，其余日期由前端披露「无该维度」。
///
/// v4（2026-12-07，issue #154 A03）：`DimBucket` 新增 `cache_creation`（缓存写入 token）、
/// `cache_unknown`（缓存观测为未知的请求数）、`cache_observed_input`（**观测分母**：
/// 可判定缓存样本的输入 token 合计）。`credit` 已在 v3 工作树中落桶。旧文件缺列 ⇒
/// `serde(default)` 读成 0；历史日在 `dim_groups` 输出时按 `cache_observed` 回退到
/// `input`，保持升级前的命中率分母口径。
pub const LEDGER_VERSION: u32 = 4;

/// 缺省日志保留条数（与两条网关 `log_keep` 的缺省值一致）。
const DEFAULT_LOG_KEEP: usize = 200;

/// 账本里的 `model` 为空时的哨兵（前端翻成「未标注模型」，**不丢量**）。
pub const UNKNOWN_MODEL: &str = "__unknown__";

static LEDGER_WRITE_LOCK: Mutex<()> = Mutex::new(());

// ---------------------------------------------------------------------------
// 产品与作用域
// ---------------------------------------------------------------------------

/// 有网关账本的产品。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LedgerProduct {
    Trae,
    Qoder,
}

impl LedgerProduct {
    /// 稳定标识（日志 / 诊断用）。
    pub fn as_str(self) -> &'static str {
        match self {
            LedgerProduct::Trae => "trae",
            LedgerProduct::Qoder => "qoder",
        }
    }

    /// 该产品的网关请求日志文件。
    ///
    /// ⚠️ 两份日志**格式不同但都解析得动**：Trae 是 JSON 数组；Qoder 的文件名带
    /// `.jsonl`、内容其实也是 JSON 数组（`RequestLog::save` 写的是 `to_string_pretty`）。
    /// [`load_log_entries`] 两种都认，未来真改成逐行也不会静默读空。
    fn log_file(self) -> PathBuf {
        match self {
            LedgerProduct::Trae => trae_paths::api_gateway_log_file(),
            LedgerProduct::Qoder => qoder_paths::logs_dir().join("gateway_requests.jsonl"),
        }
    }

    /// 网关配置文件（只用来读 `log_keep`，判断「今日是否可能已被裁」）。
    fn config_file(self) -> PathBuf {
        match self {
            LedgerProduct::Trae => trae_paths::api_gateway_file(),
            LedgerProduct::Qoder => qoder_paths::gateway_config_file(),
        }
    }

    /// 账本文件：`{product}/gateway_ledger[.{scope}].json`。
    ///
    /// 按 scope 分文件（与 WB 按 region 分文件同形）：一个 scope 一个写者，
    /// 落盘只在**自己那份**上做，三档之间不会互相覆盖。
    fn ledger_file(self, scope: LedgerScope) -> PathBuf {
        let dir = match self {
            LedgerProduct::Trae => trae_paths::trae_dir(),
            LedgerProduct::Qoder => qoder_paths::qoder_dir(),
        };
        let name = format!("gateway_ledger.{}.json", scope.as_str());
        dir.join(name)
    }

    /// 该产品**全部**落盘 scope（后台任务按它逐档记录）。
    fn scopes(self) -> &'static [LedgerScope] {
        match self {
            // Trae 的旧日志没有 `variant` 键（早于该字段）⇒ 必须保留 unlabeled 一档。
            LedgerProduct::Trae => &[LedgerScope::Cn, LedgerScope::Global, LedgerScope::Unlabeled],
            // Qoder 的 `region` 是**后加**的（`record_request` 从引入就写，但更早的
            // 落盘日志可能没有）⇒ 同样保留 unlabeled，否则那批请求整段消失。
            LedgerProduct::Qoder => &[LedgerScope::Cn, LedgerScope::Global, LedgerScope::Unlabeled],
        }
    }
}

/// 账本作用域（持久化轴：一档一份文件）。
///
/// 与 `TraeTokenScope` / `QoderRegion` **刻意分开**：那两个是「实体」（区域），
/// 这里是「账本的落盘分区」，多了 `Unlabeled`。合并会让「区域」这个既有概念
/// 多出一个不存在的取值。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LedgerScope {
    Cn,
    Global,
    /// 旧日志：行内没有归属字段。**单列一档**，不并入任何区域（见模块头）。
    Unlabeled,
}

impl LedgerScope {
    pub fn as_str(self) -> &'static str {
        match self {
            LedgerScope::Cn => "cn",
            LedgerScope::Global => "global",
            LedgerScope::Unlabeled => "unlabeled",
        }
    }

    /// 解析查询范围：`cn` / `global` / `unlabeled` / `all`（其余一律 `all`）。
    ///
    /// 返回**有序列表**（`all` = 三档），供 [`usage_dim`] 在内存里合并 ——
    /// 合并放在后端而不是前端，是因为 Trae 的 `all` 有三档（WB 只有两档，
    /// 前端 `mergeDims` 因此够用），三档递归合并在渲染层写容易漏一档。
    fn parse_query(raw: &str) -> Vec<LedgerScope> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "cn" => vec![LedgerScope::Cn],
            "global" | "intl" | "international" => vec![LedgerScope::Global],
            "unlabeled" | "none" | "unknown" => vec![LedgerScope::Unlabeled],
            _ => vec![LedgerScope::Cn, LedgerScope::Global, LedgerScope::Unlabeled],
        }
    }
}

// ---------------------------------------------------------------------------
// 存储形状
// ---------------------------------------------------------------------------

/// 一个维度桶（模型 / 账号 / 端点共用）。三条维度都由同一次扫描产出。
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct DimBucket {
    #[serde(default)]
    input: u64,
    #[serde(default)]
    output: u64,
    /// 命中上游前缀缓存的输入 token（`input` 的子集）。`cache_observed` 独立保存
    /// 「有明确 0」与「全部未观测」的区别；老账本缺列时按未观测读入。
    /// ★ issue #154：账本级命中率的唯一来源（环形日志只覆盖几分钟）。
    #[serde(default)]
    cached: u64,
    #[serde(default)]
    cache_observed: bool,
    #[serde(default)]
    requests: u64,
    #[serde(default)]
    failed: u64,
    #[serde(default)]
    credit: f64,
    /// 缓存**写入** token 合计（`cache_creation_input_tokens`，输入侧子集；v4）。
    #[serde(default)]
    cache_creation: u64,
    /// 缓存观测为「未知」的请求数（无 cache 字段 / 0 占位 / 结算失败；v4）。
    ///
    /// 与 `cache_observed` 互补：`requests - cache_unknown` 才是可判定缓存状态的请求数。
    #[serde(default)]
    cache_unknown: u64,
    /// **观测分母**：可判定缓存样本（hit/miss）请求的输入 token 合计（v4）。
    ///
    /// 命中率 = `cached / cache_observed_input`；未观测请求的输入**不进分母**，
    /// 避免把「上游没报」算成「0% 命中」。老账本缺列时为 0，输出层回退 `input`。
    #[serde(default)]
    cache_observed_input: u64,
}

impl DimBucket {
    fn total(&self) -> u64 {
        self.input.saturating_add(self.output)
    }

    /// `Add` 语义：逐字段相加（水位线之后的新条目）。
    fn add(&mut self, other: &DimBucket) {
        self.input = self.input.saturating_add(other.input);
        self.output = self.output.saturating_add(other.output);
        self.cached = self.cached.saturating_add(other.cached);
        self.cache_observed |= other.cache_observed;
        self.requests = self.requests.saturating_add(other.requests);
        self.failed = self.failed.saturating_add(other.failed);
        self.credit += other.credit;
        self.cache_creation = self.cache_creation.saturating_add(other.cache_creation);
        self.cache_unknown = self.cache_unknown.saturating_add(other.cache_unknown);
        self.cache_observed_input = self
            .cache_observed_input
            .saturating_add(other.cache_observed_input);
    }

    /// `Correct` 语义：逐字段取大（两个读数都只是当日的**子集**，相加会双计）。
    fn merge_max(&mut self, other: &DimBucket) {
        self.input = self.input.max(other.input);
        self.output = self.output.max(other.output);
        self.cached = self.cached.max(other.cached);
        self.cache_observed |= other.cache_observed;
        self.requests = self.requests.max(other.requests);
        self.failed = self.failed.max(other.failed);
        if other.credit > self.credit {
            self.credit = other.credit;
        }
        self.cache_creation = self.cache_creation.max(other.cache_creation);
        self.cache_unknown = self.cache_unknown.max(other.cache_unknown);
        self.cache_observed_input = self.cache_observed_input.max(other.cache_observed_input);
    }
}

/// 某本地日的账本记录。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DayRecord {
    /// 增量水位线（毫秒）：只有 `ts > watermark` 的条目才累加。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    watermark_ms: Option<i64>,
    /// Hourly watermark is separate so hourly buckets can be seeded from a legacy day's
    /// retained raw log without double-counting the already persisted daily totals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hourly_watermark_ms: Option<i64>,
    /// Local-hour buckets are retained only to render the current day at hourly granularity.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    hourly: BTreeMap<u8, DimBucket>,
    /// Earliest hour with reliable observations; earlier hours must not be shown as zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hourly_from_hour: Option<u8>,
    /// Some previously counted requests may be absent from the hourly breakdown.
    #[serde(default)]
    hourly_partial: bool,
    /// 当日日志「可能已被裁」（条数到上限且最旧存活条目就在今天）⇒ 当日总量是**下界**。
    #[serde(default)]
    truncated: bool,
    /// 当日全量（三条维度的合计必须等于它 —— 单测守住）。
    #[serde(default)]
    total: DimBucket,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    models: BTreeMap<String, DimBucket>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    accounts: BTreeMap<String, DimBucket>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    endpoints: BTreeMap<String, DimBucket>,
    /// 按**调用方密钥**的维度（键见 `token_daily::key_bucket_of`）。
    ///
    /// 与另外三个维度同轮同水位线产出 ⇒ 合计同样等于 `total`。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    keys: BTreeMap<String, DimBucket>,
    /// 该日的**密钥**维度是升级播种出来的（v1 账本没有这一维）⇒ 只是**下界**。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    keys_partial: bool,
}

/// 落盘存储：`{ version, days: { "YYYY-MM-DD": DayRecord } }`。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Store {
    #[serde(default = "default_version")]
    version: u32,
    #[serde(default)]
    days: BTreeMap<String, DayRecord>,
}

fn default_version() -> u32 {
    LEDGER_VERSION
}

fn empty_store() -> Store {
    Store {
        version: LEDGER_VERSION,
        days: BTreeMap::new(),
    }
}

// ---------------------------------------------------------------------------
// 时间
// ---------------------------------------------------------------------------

fn local_date_string(ts: i64) -> Option<String> {
    Local
        .timestamp_millis_opt(ts)
        .single()
        .map(|dt| dt.format("%Y-%m-%d").to_string())
}

fn local_hour(ts: i64) -> Option<u8> {
    Local
        .timestamp_millis_opt(ts)
        .single()
        .map(|dt| dt.hour() as u8)
}

fn prune_store(store: &mut Store, at_ms: i64) {
    let Some(today) = Local
        .timestamp_millis_opt(at_ms)
        .single()
        .map(|dt| dt.date_naive())
    else {
        return;
    };
    let cutoff = today - ChronoDuration::days(LEDGER_RETENTION_DAYS - 1);
    store.days.retain(|day, _| {
        NaiveDate::parse_from_str(day, "%Y-%m-%d")
            .map(|date| date >= cutoff)
            .unwrap_or(false)
    });
    while store.days.len() > LEDGER_MAX_DAYS {
        let Some(oldest) = store.days.keys().next().cloned() else {
            break;
        };
        store.days.remove(&oldest);
    }
}

// ---------------------------------------------------------------------------
// 存储读写
// ---------------------------------------------------------------------------

fn load_store(product: LedgerProduct, scope: LedgerScope) -> Store {
    match std::fs::read_to_string(product.ledger_file(scope)) {
        Ok(text) => serde_json::from_str::<Store>(&text).unwrap_or_else(|_| empty_store()),
        Err(_) => empty_store(),
    }
}

fn save_store(product: LedgerProduct, scope: LedgerScope, store: &Store) {
    let path = product.ledger_file(scope);
    let content = serde_json::to_string_pretty(store).unwrap_or_default();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = atomic_write(&path, &content);
}

// ---------------------------------------------------------------------------
// 日志读取（只读上游）
// ---------------------------------------------------------------------------

/// 读网关日志条目。
///
/// 两种格式都认（见 [`LedgerProduct::log_file`]）：先当 JSON 数组解析，失败再按行
/// 解析（`jsonl`）。**解析不出就返回空**——宁可这一轮不记，也不许把坏文件当成
/// 「今天的用量是 0」写进账本。
fn load_log_entries(path: &Path) -> Vec<Value> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    if let Ok(Value::Array(entries)) = serde_json::from_str::<Value>(&text) {
        return entries;
    }
    text.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        .collect()
}

/// 日志保留条数（读各平台网关配置的 `log_keep` / `logKeep`，缺省 200）。
fn log_keep(product: LedgerProduct) -> usize {
    if let Ok(text) = std::fs::read_to_string(product.config_file()) {
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            let keep = value
                .get("log_keep")
                .and_then(Value::as_u64)
                .or_else(|| value.get("logKeep").and_then(Value::as_u64));
            if let Some(keep) = keep {
                return (keep as usize).max(1);
            }
        }
    }
    DEFAULT_LOG_KEEP
}

/// 一条日志的账本视图。
#[derive(Clone, Debug)]
struct Row {
    ts: i64,
    day: String,
    scope: LedgerScope,
    account: String,
    model: String,
    endpoint: String,
    /// 调用方密钥的维度桶键（`token_daily::key_bucket_of` 的判据）。
    key: String,
    status: u16,
    input: u64,
    output: u64,
    /// 命中上游前缀缓存的输入 token（`input` 的子集）。`None` 表示证据不足，
    /// **不是**明确 0；`Some(0)` 才是可计入命中率的实测 miss。
    cached: Option<u64>,
    /// 缓存写入 token（`cacheCreationTokens`；`None` = 上游没报）。
    cache_creation: Option<u64>,
    /// 本笔是否有可判定的缓存观测（`cacheState` 为 hit/miss，或日志带 `cachedTokens`）。
    /// `false` = 未知（无字段 / 0 占位 / 结算失败），计入 `cache_unknown`。
    cache_observed: bool,
    credit: f64,
}

fn number_u64(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_i64().and_then(|n| u64::try_from(n).ok()))
        .or_else(|| {
            value
                .as_f64()
                .filter(|n| n.is_finite() && *n >= 0.0)
                .map(|n| n as u64)
        })
}

/// 行的归属作用域。
///
/// - **Trae**：看 `variant`（后端 `record_request` 写的下划线形态）⇒ 经
///   [`TraeVariant::region`] 落到区域；缺失 / 不认识 ⇒ `Unlabeled`。
///   这里用 `TraeVariant::parse` 是**读日志**（写日志的那一侧就是 `as_str()`），
///   不是解析前端传参 —— 后者的纪律（只认 `Scope`/`variant_for_program`）不适用于本处。
/// - **Qoder**：看 `region`（`record_request` 写的 `region.as_str()`）；缺失 ⇒ `Unlabeled`。
fn scope_of(product: LedgerProduct, value: &Value) -> LedgerScope {
    match product {
        LedgerProduct::Trae => value
            .get("variant")
            .and_then(Value::as_str)
            .and_then(TraeVariant::parse)
            .map(|variant| match variant.region() {
                crate::modules::trae::region::TraeRegion::Cn => LedgerScope::Cn,
                crate::modules::trae::region::TraeRegion::Global => LedgerScope::Global,
            })
            .unwrap_or(LedgerScope::Unlabeled),
        LedgerProduct::Qoder => match value
            .get("region")
            .and_then(Value::as_str)
            .map(|region| region.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("cn") => LedgerScope::Cn,
            Some("global") | Some("intl") | Some("international") => LedgerScope::Global,
            _ => LedgerScope::Unlabeled,
        },
    }
}

/// 行的积分：`credit`（WB 口径）与 `credits`（Qoder 网关口径）都认。
///
/// 两个键**都缺** ⇒ `0.0`（= 不知道，不是免费）。Trae 的网关日志目前不记 credit
/// ⇒ 那张账本只有 token 维度，积分视图不会拿它冒充「网关积分消耗」。
fn row_credit(value: &Value) -> f64 {
    ["credit", "credits"]
        .iter()
        .find_map(|key| value.get(*key).and_then(Value::as_f64))
        .filter(|credit| credit.is_finite() && *credit >= 0.0)
        .unwrap_or(0.0)
}

fn parse_rows(product: LedgerProduct, entries: &[Value]) -> Vec<Row> {
    entries
        .iter()
        .filter_map(|value| {
            let ts = value.get("ts").and_then(Value::as_i64)?;
            let day = local_date_string(ts)?;
            let text = |key: &str| {
                value
                    .get(key)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or_default()
                    .to_string()
            };
            // 账号归属：新日志有 `accountUid`（精确）；旧日志只有 `account`。
            // Trae / Qoder 的 `account` **本来就是 uid**（见两侧 `record_request`），
            // 因此这里不需要 WB 那套「展示名 → uid」回解。
            let account = {
                let uid = text("accountUid");
                if uid.is_empty() {
                    text("account")
                } else {
                    uid
                }
            };
            let model = {
                let model = text("model");
                if model.is_empty() {
                    UNKNOWN_MODEL.to_string()
                } else {
                    model
                }
            };
            Some(Row {
                ts,
                day,
                scope: scope_of(product, value),
                account,
                model,
                endpoint: text("endpoint"),
                key: key_bucket_of(value),
                status: value
                    .get("status")
                    .and_then(Value::as_u64)
                    .and_then(|status| u16::try_from(status).ok())
                    .unwrap_or(0),
                input: value.get("promptTokens").and_then(number_u64).unwrap_or(0),
                output: value
                    .get("completionTokens")
                    .and_then(number_u64)
                    .unwrap_or(0),
                // ★ issue #154：原值（`promptTokens` 的子集），不做减法 —— 减法只在
                //   Anthropic 出口的协议换算里做。缺字段 / 老条目 = 0 = 没观测到。
                cached: value.get("cachedTokens").and_then(number_u64),
                // ★ A03：缓存写入量（新日志键 `cacheCreationTokens`；老条目缺列 = None）。
                cache_creation: value.get("cacheCreationTokens").and_then(number_u64),
                // ★ A03：可判定观测 = 新日志的 hit/miss 三态，或老日志带 `cachedTokens`
                //   （含显式 0）。`unknown` / 缺字段 ⇒ false，计入 `cache_unknown`。
                cache_observed: matches!(
                    value.get("cacheState").and_then(Value::as_str),
                    Some("hit") | Some("miss")
                ) || value.get("cachedTokens").and_then(number_u64).is_some()
                    || value
                        .get("cacheCreationTokens")
                        .and_then(number_u64)
                        .is_some(),
                credit: row_credit(value),
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// 一轮聚合（水位线增量）
// ---------------------------------------------------------------------------

/// 一轮写入意图。
///
/// - `Add`：水位线存在 ⇒ 只加 `ts > watermark` 的新条目；
/// - `Correct`：水位线缺失（新的一天 / 首次记录）⇒ 整窗**取大**播种。
///
/// 为什么不直接整窗覆盖：日志是 FIFO 环形裁剪的，整窗覆盖会让「今天早些时候
/// 被裁掉的那几条」凭空消失，当日数字可**倒退**（`token_daily` 2026-10-15 实测）。
#[derive(Clone, Copy, Debug)]
enum Write {
    Add,
    Correct,
}

struct Round {
    write: Write,
    total: DimBucket,
    models: BTreeMap<String, DimBucket>,
    accounts: BTreeMap<String, DimBucket>,
    endpoints: BTreeMap<String, DimBucket>,
    /// 密钥维度（键见 `token_daily::key_bucket_of`）。
    keys: BTreeMap<String, DimBucket>,
    hourly: BTreeMap<u8, DimBucket>,
    next_watermark: Option<i64>,
    next_hourly_watermark: Option<i64>,
}

/// 只保留「本 scope + 本日 + `ts > since`」的行，并按 `key_of` 分桶。
fn bucket_rows(
    rows: &[Row],
    scope: LedgerScope,
    day: &str,
    since: Option<i64>,
    key_of: impl Fn(&Row) -> String,
) -> BTreeMap<String, DimBucket> {
    let mut out: BTreeMap<String, DimBucket> = BTreeMap::new();
    for row in rows {
        if row.scope != scope || row.day != day {
            continue;
        }
        if since.is_some_and(|watermark| row.ts <= watermark) {
            continue;
        }
        let bucket = out.entry(key_of(row)).or_default();
        bucket.input = bucket.input.saturating_add(row.input);
        bucket.output = bucket.output.saturating_add(row.output);
        if row.cache_observed {
            // 观测分母只累计可判定缓存样本的输入 token；未观测请求不进分母。
            bucket.cache_observed_input = bucket.cache_observed_input.saturating_add(row.input);
            if let Some(cached) = row.cached {
                bucket.cached = bucket.cached.saturating_add(cached);
            }
            if let Some(creation) = row.cache_creation {
                bucket.cache_creation = bucket.cache_creation.saturating_add(creation);
            }
            bucket.cache_observed = true;
        } else {
            // 未知请求单独计数：命中率分母（前端）= requests - cache_unknown 的口径来源。
            bucket.cache_unknown = bucket.cache_unknown.saturating_add(1);
        }
        bucket.requests = bucket.requests.saturating_add(1);
        if row.status >= 400 {
            bucket.failed = bucket.failed.saturating_add(1);
        }
        bucket.credit += row.credit;
    }
    out
}

fn bucket_hour_rows(
    rows: &[Row],
    scope: LedgerScope,
    day: &str,
    since: Option<i64>,
) -> BTreeMap<u8, DimBucket> {
    let mut out: BTreeMap<u8, DimBucket> = BTreeMap::new();
    for row in rows {
        if row.scope != scope
            || row.day != day
            || since.is_some_and(|watermark| row.ts <= watermark)
        {
            continue;
        }
        let Some(hour) = local_hour(row.ts) else {
            continue;
        };
        let bucket = out.entry(hour).or_default();
        bucket.input = bucket.input.saturating_add(row.input);
        bucket.output = bucket.output.saturating_add(row.output);
        if row.cache_observed {
            // 观测分母只累计可判定缓存样本的输入 token；未观测请求不进分母。
            bucket.cache_observed_input = bucket.cache_observed_input.saturating_add(row.input);
            if let Some(cached) = row.cached {
                bucket.cached = bucket.cached.saturating_add(cached);
            }
            if let Some(creation) = row.cache_creation {
                bucket.cache_creation = bucket.cache_creation.saturating_add(creation);
            }
            bucket.cache_observed = true;
        } else {
            // 未知请求单独计数：命中率分母（前端）= requests - cache_unknown 的口径来源。
            bucket.cache_unknown = bucket.cache_unknown.saturating_add(1);
        }
        bucket.requests = bucket.requests.saturating_add(1);
        if row.status >= 400 {
            bucket.failed = bucket.failed.saturating_add(1);
        }
        bucket.credit += row.credit;
    }
    out
}

fn round(
    rows: &[Row],
    scope: LedgerScope,
    day: &str,
    watermark: Option<i64>,
    hourly_watermark: Option<i64>,
) -> Round {
    let write = match watermark {
        Some(_) => Write::Add,
        None => Write::Correct,
    };
    let since = watermark;
    let total = bucket_rows(rows, scope, day, since, |_| String::new())
        .remove("")
        .unwrap_or_default();
    let max_ts = rows
        .iter()
        .filter(|row| row.scope == scope && row.day == day)
        .map(|row| row.ts)
        .max();
    Round {
        write,
        total,
        models: bucket_rows(rows, scope, day, since, |row| row.model.clone()),
        accounts: bucket_rows(rows, scope, day, since, |row| row.account.clone()),
        endpoints: bucket_rows(rows, scope, day, since, |row| row.endpoint.clone()),
        keys: bucket_rows(rows, scope, day, since, |row| row.key.clone()),
        hourly: bucket_hour_rows(rows, scope, day, hourly_watermark),
        next_watermark: match (watermark, max_ts) {
            (Some(current), Some(max)) => Some(current.max(max)),
            (Some(current), None) => Some(current),
            (None, max) => max,
        },
        next_hourly_watermark: match (hourly_watermark, max_ts) {
            (Some(current), Some(max)) => Some(current.max(max)),
            (Some(current), None) => Some(current),
            (None, max) => max,
        },
    }
}

fn apply(
    target: &mut BTreeMap<String, DimBucket>,
    source: BTreeMap<String, DimBucket>,
    write: &Write,
) {
    for (key, bucket) in source {
        let entry = target.entry(key).or_default();
        match write {
            Write::Add => entry.add(&bucket),
            Write::Correct => entry.merge_max(&bucket),
        }
    }
}

/// 「今日可能已被裁」判据：条数到上限 **且** 最旧存活条目就落在今天。
///
/// 只看条数会误报（窗口被昨天的流量顶满、今天的条目全在时，今日总量是精确的）。
/// 判据与 `token_daily::gateway_log_truncated_today` 同源；**不按 scope 分**：
/// 裁剪是全局 FIFO，被丢的条目属于哪一档无从得知 ⇒ 三档一起标（保守方向）。
fn truncated_today(entries_len: usize, keep: usize, oldest_day: Option<&str>, day: &str) -> bool {
    entries_len >= keep.max(1) && oldest_day == Some(day)
}

/// 把日志增量记进账本，返回该 scope 的今日摘要。
///
/// `scope` 只决定**写哪份文件**；不属于它的行不会进这份账。
pub fn record(product: LedgerProduct, scope: LedgerScope) -> Value {
    let at = now_ms();
    let day = local_date_string(at).unwrap_or_default();
    let entries = load_log_entries(&product.log_file());
    let oldest_day = entries
        .iter()
        .filter_map(|value| value.get("ts").and_then(Value::as_i64))
        .min()
        .and_then(local_date_string);
    let truncated = truncated_today(
        entries.len(),
        log_keep(product),
        oldest_day.as_deref(),
        &day,
    );
    let rows = parse_rows(product, &entries);

    let _guard = LEDGER_WRITE_LOCK.lock().unwrap();
    let mut store = load_store(product, scope);
    store.version = LEDGER_VERSION;
    {
        let prior_watermark = store.days.get(&day).and_then(|record| record.watermark_ms);
        let prior_hourly_watermark = store
            .days
            .get(&day)
            .and_then(|record| record.hourly_watermark_ms);
        let completed = round(&rows, scope, &day, prior_watermark, prior_hourly_watermark);
        let record = store.days.entry(day.clone()).or_default();
        /* ★ 密钥维度是后加的：老账本当天已经有量（`total.requests > 0`）而密钥桶是空的
        ⇒ 必须**整窗播种**（取大）并标 `keys_partial`。走增量会让当天此前的请求全部
        漏记，UI 上看着像「这把 Key 只用了这么点」—— 那正是本次要修的读数。 */
        let seed_keys = record.keys.is_empty() && record.total.requests > 0;
        if seed_keys {
            record.keys_partial = true;
        }
        record.watermark_ms = completed.next_watermark.or(prior_watermark);
        record.hourly_watermark_ms = completed.next_hourly_watermark.or(prior_hourly_watermark);
        record.truncated = truncated;
        match completed.write {
            Write::Add => record.total.add(&completed.total),
            Write::Correct => record.total.merge_max(&completed.total),
        }
        apply(&mut record.models, completed.models, &completed.write);
        apply(&mut record.accounts, completed.accounts, &completed.write);
        apply(&mut record.endpoints, completed.endpoints, &completed.write);
        apply(
            &mut record.keys,
            completed.keys,
            if seed_keys {
                &Write::Correct
            } else {
                &completed.write
            },
        );
        for (hour, bucket) in completed.hourly {
            let entry = record.hourly.entry(hour).or_default();
            match prior_hourly_watermark {
                Some(_) => entry.add(&bucket),
                None => entry.merge_max(&bucket),
            }
        }
        if record.hourly_from_hour.is_none() {
            record.hourly_from_hour = rows
                .iter()
                .filter(|row| row.scope == scope && row.day == day)
                .filter_map(|row| local_hour(row.ts))
                .min()
                .or_else(|| local_hour(at));
        }
        let hourly_requests: u64 = record.hourly.values().map(|bucket| bucket.requests).sum();
        if truncated || hourly_requests < record.total.requests {
            record.hourly_partial = true;
        }
    }
    prune_store(&mut store, at);
    save_store(product, scope, &store);
    let today = store.days.get(&day).cloned().unwrap_or_default();
    json!({
        "date": day,
        "scope": scope.as_str(),
        "truncated": today.truncated,
        "total": today.total.total(),
        "requests": today.total.requests,
        "credit": round3(today.total.credit),
        // ★ A03：今日缓存写入 / 未知请求 / 观测分母（与 dim_groups 同口径）。
        "cacheCreation": today.total.cache_creation,
        "cacheUnknown": today.total.cache_unknown,
        "cacheObservedInput": today.total.cache_observed_input,
        "hourlyFromHour": today.hourly_from_hour,
        "hourlyPartial": today.hourly_partial,
    })
}

/// 落库历史 → 账本视图（**只读**：不记录、不写盘）。
///
/// 返回体与 WB 的 `token_daily::gateway_usage_dim` **逐字段同形**（`days[].keys /
/// models / accounts / endpoints` 的每项都含 `total/requests/failed/credit`），
/// 前端因此复用同一个 `GatewayUsageDim` 类型与同一套拆分函数。
///
/// `scope` 为 `all` 时在**后端内存里**合并三档：Trae 有三档（cn / global / unlabeled），
/// 前端逐档取三次再递归合并容易漏一档 —— 合并口径只留一份。
pub fn usage_dim(product: LedgerProduct, scope: &str) -> Value {
    /// 跨档合并的中间形状（四个维度 + 两个披露标记）。
    ///
    /// 用结构体而不是元组：维度从 3 涨到 4 时，元组的下标（`slot.2` / `slot.3`）
    /// 已经读不出语义，而漏改一处不会编译失败 —— 只会让两个维度互换。
    #[derive(Default)]
    struct MergeDay {
        models: BTreeMap<String, DimBucket>,
        accounts: BTreeMap<String, DimBucket>,
        endpoints: BTreeMap<String, DimBucket>,
        keys: BTreeMap<String, DimBucket>,
        truncated: bool,
        keys_partial: bool,
        hourly: BTreeMap<u8, DimBucket>,
        hourly_from_hour: Option<u8>,
        hourly_partial: bool,
    }
    let scopes = LedgerScope::parse_query(scope);
    let expected_hourly_scopes = scopes.len();
    let today = local_date_string(now_ms()).unwrap_or_default();
    let mut hourly_observed_scopes = 0usize;
    let mut days: BTreeMap<String, MergeDay> = BTreeMap::new();
    for scope in scopes {
        let store = load_store(product, scope);
        for (day, record) in store.days {
            if day == today && record.hourly_from_hour.is_some() {
                hourly_observed_scopes += 1;
            }
            let slot = days.entry(day).or_default();
            // 跨档是**相加**（同一天的不同 scope 互不重叠，是不同批请求），
            // 不是取大 —— 取大会让「全部」小于两档之和。
            for (key, bucket) in record.models {
                slot.models.entry(key).or_default().add(&bucket);
            }
            for (key, bucket) in record.accounts {
                slot.accounts.entry(key).or_default().add(&bucket);
            }
            for (key, bucket) in record.endpoints {
                slot.endpoints.entry(key).or_default().add(&bucket);
            }
            for (key, bucket) in record.keys {
                slot.keys.entry(key).or_default().add(&bucket);
            }
            slot.truncated = slot.truncated || record.truncated;
            // 「至少有一档是从中间开始记的」⇒ 那天就是下界（披露取**或**）。
            slot.keys_partial = slot.keys_partial || record.keys_partial;
            for (hour, bucket) in record.hourly {
                slot.hourly.entry(hour).or_default().add(&bucket);
            }
            slot.hourly_from_hour = match (slot.hourly_from_hour, record.hourly_from_hour) {
                (Some(left), Some(right)) => Some(left.max(right)),
                (Some(left), None) | (None, Some(left)) => Some(left),
                (None, None) => None,
            };
            slot.hourly_partial = slot.hourly_partial || record.hourly_partial;
        }
    }
    let today_hourly = days.get(&today);
    let daily_hours: Vec<Value> = today_hourly
        .map(|slot| {
            slot.hourly
                .iter()
                .map(|(hour, bucket)| {
                    json!({
                        "key": format!("{today}-{hour:02}"),
                        "input": bucket.input,
                        "output": bucket.output,
                        "total": bucket.total(),
                        "requests": bucket.requests,
                        "credit": round3(bucket.credit),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let hourly_from_hour = today_hourly
        .filter(|_| hourly_observed_scopes == expected_hourly_scopes)
        .and_then(|slot| slot.hourly_from_hour);
    let hourly_partial = today_hourly.is_some_and(|slot| slot.hourly_partial)
        || hourly_observed_scopes != expected_hourly_scopes;
    let days: Vec<Value> = days
        .iter()
        .map(|(day, slot)| {
            json!({
                "key": day,
                "truncated": slot.truncated,
                // 与本模块的落盘同步生成 ⇒ 模型/账号/端点不存在「升级播种不完整」，
                // 但字段保留：前端 `GatewayUsageDim` 的形状要求它存在。
                "partial": false,
                // ★ 与 `partial` **分开**：密钥维度是后加的，老日子只能给下界。
                "keysPartial": slot.keys_partial,
                "keys": dim_groups(&slot.keys, "key"),
                "models": dim_groups(&slot.models, "model"),
                "accounts": dim_groups(&slot.accounts, "account"),
                "endpoints": dim_groups(&slot.endpoints, "endpoint"),
            })
        })
        .collect();
    json!({
        "date": local_date_string(now_ms()).unwrap_or_default(),
        "scope": scope,
        "retentionDays": LEDGER_RETENTION_DAYS,
        "days": days,
        "dailyHours": daily_hours,
        "hourlyFromHour": hourly_from_hour,
        "hourlyPartial": hourly_partial,
    })
}

/// `BTreeMap<String, DimBucket>` → 数组（按总量降序）。空键保留为空串（前端渲染「未记录」）。
fn dim_groups(map: &BTreeMap<String, DimBucket>, key_name: &str) -> Vec<Value> {
    let mut values: Vec<(u64, Value)> = map
        .iter()
        .map(|(key, bucket)| {
            let total = bucket.total();
            // ★ A03 观测分母：v4 新桶严格只含可判定样本的输入；v3 历史桶缺列（0）但
            // `cache_observed=true` 时回退整桶 input，保持升级前前端旧口径。
            let cache_observed_input = if bucket.cache_observed_input > 0 {
                bucket.cache_observed_input
            } else if bucket.cache_observed {
                bucket.input
            } else {
                0
            };
            (
                total,
                json!({
                    key_name: key,
                    "input": bucket.input,
                    "output": bucket.output,
                    "total": total,
                    /* ★ issue #154：命中上游前缀缓存的输入 token（`input` 的子集）。
                    `null` = 这天没观测到命中（老账本无此列 / 上游没报），**不是 0 命中**
                    —— 与 `token_daily::dim_groups` 逐字同形，前端一套判据即可。 */
                    "cached": bucket.cache_observed.then_some(bucket.cached),
                    "cacheObserved": bucket.cache_observed,
                    // ★ A03：缓存写入量 / 未知请求数 / 命中率观测分母（v4）。
                    "cacheCreation": bucket.cache_creation,
                    "cacheUnknown": bucket.cache_unknown,
                    "cacheObservedInput": cache_observed_input,
                    "requests": bucket.requests,
                    "failed": bucket.failed,
                    "credit": round3(bucket.credit),
                }),
            )
        })
        .collect();
    values.sort_by_key(|(total, _)| std::cmp::Reverse(*total));
    values.into_iter().map(|(_, value)| value).collect()
}

/// 浮点保留三位（与 `token_daily::dim_groups` 同口径：避免 `0.30000000000000004`）。
fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// 后台任务调用：把该产品的**全部** scope 各记一轮。
///
/// 覆盖全部档是必须的：日志是单文件、行内带归属，只记当前作用域会让另外两档的
/// 历史永远空着（切区域后账本整段是空的）。
pub fn record_all(product: LedgerProduct) {
    for scope in product.scopes() {
        let _ = record(product, *scope);
    }
}

/// 该产品落盘 scope 的稳定标识（诊断 / 测试用）。
pub fn scopes_of(product: LedgerProduct) -> Vec<&'static str> {
    product
        .scopes()
        .iter()
        .map(|scope| scope.as_str())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Datelike;

    fn at_today(hour: u32) -> i64 {
        let today = Local::now().date_naive();
        Local
            .with_ymd_and_hms(
                today.year() as i32,
                today.month() as u32,
                today.day() as u32,
                hour,
                0,
                0,
            )
            .single()
            .expect("valid local time")
            .timestamp_millis()
    }

    #[test]
    fn scope_of_maps_variant_to_region_and_keeps_unlabeled() {
        assert_eq!(
            scope_of(LedgerProduct::Trae, &json!({ "variant": "trae_merged" })),
            LedgerScope::Cn,
            "国内合并版落国内"
        );
        assert_eq!(
            scope_of(
                LedgerProduct::Trae,
                &json!({ "variant": "global_trae_merged" })
            ),
            LedgerScope::Global
        );
        assert_eq!(
            scope_of(LedgerProduct::Trae, &json!({})),
            LedgerScope::Unlabeled,
            "旧日志没有 variant ⇒ 未标注（不许塞进 cn）"
        );
        assert_eq!(
            scope_of(LedgerProduct::Qoder, &json!({ "region": "global" })),
            LedgerScope::Global
        );
        assert_eq!(
            scope_of(LedgerProduct::Qoder, &json!({ "region": "cn" })),
            LedgerScope::Cn
        );
        assert_eq!(
            scope_of(LedgerProduct::Qoder, &json!({})),
            LedgerScope::Unlabeled
        );
    }

    #[test]
    fn query_scope_parsing_covers_all_tiers() {
        assert_eq!(LedgerScope::parse_query("cn"), vec![LedgerScope::Cn]);
        assert_eq!(
            LedgerScope::parse_query("all"),
            vec![LedgerScope::Cn, LedgerScope::Global, LedgerScope::Unlabeled]
        );
        // 未知值 = 全部：账本视图默认「全部」，不能因为拼错就悄悄只看一档。
        assert_eq!(LedgerScope::parse_query("nonsense").len(), 3);
    }

    /// 四条维度的合计必须等于总量（页面上「按模型 = 按账号 = 网关总量」的自洽前提）。
    #[test]
    fn dims_sum_to_the_same_total() {
        let rows = vec![
            Row {
                ts: at_today(9),
                day: local_date_string(at_today(9)).unwrap(),
                scope: LedgerScope::Cn,
                account: "u1".into(),
                model: "m1".into(),
                endpoint: "/v1/chat/completions".into(),
                key: "trae:k1".into(),
                status: 200,
                input: 10,
                output: 2,
                cached: Some(9),
                cache_creation: None,
                cache_observed: true,
                credit: 0.5,
            },
            Row {
                ts: at_today(10),
                day: local_date_string(at_today(10)).unwrap(),
                scope: LedgerScope::Cn,
                account: "u2".into(),
                model: "m2".into(),
                endpoint: "/v1/responses".into(),
                key: "trae:k1".into(),
                status: 502,
                input: 7,
                output: 1,
                cached: Some(0),
                cache_creation: None,
                cache_observed: true,
                credit: 0.0,
            },
        ];
        let day = local_date_string(at_today(9)).unwrap();
        let completed = round(&rows, LedgerScope::Cn, &day, None, None);
        assert_eq!(
            completed.total,
            DimBucket {
                input: 17,
                output: 3,
                cached: 9,
                cache_observed: true,
                requests: 2,
                failed: 1,
                credit: 0.5,
                // 两行都可判定观测 ⇒ 观测分母 = 10 + 7 = 17；无写入量、无未知请求。
                cache_creation: 0,
                cache_unknown: 0,
                cache_observed_input: 17,
            }
        );
        let sum = |map: &BTreeMap<String, DimBucket>| {
            map.values().fold(DimBucket::default(), |mut acc, bucket| {
                acc.add(bucket);
                acc
            })
        };
        assert_eq!(sum(&completed.models), completed.total);
        assert_eq!(sum(&completed.accounts), completed.total);
        assert_eq!(sum(&completed.endpoints), completed.total);
        assert_eq!(
            sum(&completed.keys),
            completed.total,
            "密钥维度也必须与总量自洽（否则「按密钥看用量」的合计对不上网关）"
        );
        assert_eq!(
            completed.keys.len(),
            1,
            "同一个 keyId 落一个桶（两行都是 trae:k1）"
        );
    }

    /// 水位线语义：同一批行第二次进来不该再加一遍（跨轮双计是账本最严重的错）。
    #[test]
    fn watermark_prevents_double_counting() {
        let ts = at_today(9);
        let day = local_date_string(ts).unwrap();
        let rows: Vec<Row> = vec![Row {
            ts,
            day: day.clone(),
            scope: LedgerScope::Cn,
            account: "u1".into(),
            model: "m1".into(),
            endpoint: "/v1/chat/completions".into(),
            key: "trae:k1".into(),
            status: 200,
            input: 10,
            output: 2,
            cached: Some(0),
            cache_creation: None,
            cache_observed: true,
            credit: 0.0,
        }];
        let first = round(&rows, LedgerScope::Cn, &day, None, None);
        assert_eq!(first.total.total(), 12);
        // 第二轮：水位线 = 上一轮最大 ts ⇒ 同一条不再计入。
        let second = round(
            &rows,
            LedgerScope::Cn,
            &day,
            first.next_watermark,
            first.next_hourly_watermark,
        );
        assert_eq!(second.total.total(), 0, "已记账的条目不许重复加");
    }

    /// 环形裁剪：窗口滚过去之后，已记的量不能倒退（`Correct` 只对缺失水位线的首次记录使用）。
    #[test]
    fn rolling_window_never_shrinks_the_day() {
        let ts_early = at_today(8);
        let ts_late = at_today(9);
        let day = local_date_string(ts_early).unwrap();
        let row = |ts: i64, input: u64| Row {
            ts,
            day: day.clone(),
            scope: LedgerScope::Cn,
            account: "u1".into(),
            model: "m1".into(),
            endpoint: "/e".into(),
            key: "trae:k1".into(),
            status: 200,
            input,
            output: 0,
            cached: Some(0),
            cache_creation: None,
            cache_observed: true,
            credit: 0.0,
        };
        let first = round(&[row(ts_early, 100)], LedgerScope::Cn, &day, None, None);
        let mut record = DayRecord::default();
        record.total.merge_max(&first.total);
        record.watermark_ms = first.next_watermark;
        // 窗口滚掉第一条，只剩后到的一条。
        let second = round(
            &[row(ts_late, 5)],
            LedgerScope::Cn,
            &day,
            record.watermark_ms,
            record.hourly_watermark_ms,
        );
        record.total.add(&second.total);
        record.watermark_ms = second.next_watermark;
        assert_eq!(record.total.total(), 105, "已记的 100 不许因裁剪消失");
    }

    #[test]
    fn truncated_flag_needs_full_window_and_today_as_oldest() {
        assert!(!truncated_today(199, 200, Some("2026-10-28"), "2026-10-28"));
        assert!(truncated_today(200, 200, Some("2026-10-28"), "2026-10-28"));
        // 窗口被昨天顶满、今天的条目全在 ⇒ 今日总量精确，不该标记。
        assert!(!truncated_today(200, 200, Some("2026-10-27"), "2026-10-28"));
    }

    #[test]
    fn credit_reads_both_key_spellings() {
        assert_eq!(row_credit(&json!({ "credit": 1.5 })), 1.5);
        assert_eq!(row_credit(&json!({ "credits": 0.25 })), 0.25);
        assert_eq!(row_credit(&json!({})), 0.0);
        assert_eq!(
            row_credit(&json!({ "credits": -1.0 })),
            0.0,
            "负数视为不知道"
        );
    }

    #[test]
    fn records_all_three_scopes_for_trae() {
        assert_eq!(scopes_of(LedgerProduct::Trae).len(), 3);
        assert!(scopes_of(LedgerProduct::Trae).contains(&"unlabeled"));
    }

    /// `dim_groups` 的形状：按总量降序，且带齐前端 `GatewayUsageDim` 需要的每个键。
    ///
    /// 落盘往返（`record` → `usage_dim`）留给集成测试
    /// `tests/gateway_ledger.rs` —— 它会改进程级 `BUDDY_SWITCH_HOME`，
    /// 放进单元测试会与并行运行的其他用例互相污染。
    /// 上游「未观测到缓存」的桶输出 null；但只要同一桶里有过明确的 0，
    /// 就仍须返回可测得的 0。
    #[test]
    fn cache_observation_stays_null_until_an_explicit_zero_exists() {
        let mut map: BTreeMap<String, DimBucket> = BTreeMap::new();
        map.insert(
            "unknown".into(),
            DimBucket {
                input: 100,
                ..Default::default()
            },
        );
        let rows = dim_groups(&map, "model");
        assert_eq!(rows[0]["cached"], Value::Null);

        map.insert(
            "measured-zero".into(),
            DimBucket {
                input: 100,
                cached: 0,
                cache_observed: true,
                ..Default::default()
            },
        );
        let rows = dim_groups(&map, "model");
        assert_eq!(rows[0]["cached"], 0);
        assert_eq!(rows[1]["cached"], Value::Null);
    }

    #[test]
    fn dim_groups_sorts_by_total_and_keeps_every_key() {
        let mut map: BTreeMap<String, DimBucket> = BTreeMap::new();
        map.insert(
            "small".into(),
            DimBucket {
                input: 10,
                output: 5,
                cached: 4,
                cache_observed: true,
                requests: 2,
                failed: 1,
                credit: 0.125,
                cache_creation: 0,
                cache_unknown: 0,
                cache_observed_input: 10,
            },
        );
        map.insert(
            "big".into(),
            DimBucket {
                input: 100,
                output: 50,
                cached: 0,
                cache_observed: true,
                requests: 7,
                failed: 0,
                credit: 0.0,
                cache_creation: 0,
                cache_unknown: 0,
                cache_observed_input: 100,
            },
        );
        let rows = dim_groups(&map, "model");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["model"], "big", "按总量降序");
        assert_eq!(rows[0]["total"], 150);
        assert_eq!(rows[0]["requests"], 7);
        assert_eq!(rows[1]["failed"], 1);
        // 浮点必须收敛到三位（否则前端会显示 0.12500000000000003 这类值）。
        assert_eq!(rows[1]["credit"], 0.125);
    }

    // ---- A03 账本 v4：cache_creation / cache_unknown / 观测分母 ----

    #[test]
    fn ledger_version_is_v4() {
        assert_eq!(LEDGER_VERSION, 4, "A03 起账本 schema 升到 v4");
    }

    #[test]
    fn v4_bucket_separates_observed_denominator_from_unknown_requests() {
        let day = local_date_string(at_today(10)).unwrap();
        let rows = vec![
            Row {
                ts: at_today(9),
                day: day.clone(),
                scope: LedgerScope::Cn,
                account: "u".into(),
                model: "m".into(),
                endpoint: "/e".into(),
                key: "k".into(),
                status: 200,
                input: 100,
                output: 10,
                cached: Some(40),
                cache_creation: Some(12),
                cache_observed: true,
                credit: 0.0,
            },
            Row {
                ts: at_today(10),
                day: day.clone(),
                scope: LedgerScope::Cn,
                account: "u".into(),
                model: "m".into(),
                endpoint: "/e".into(),
                key: "k".into(),
                status: 200,
                input: 50,
                output: 5,
                cached: Some(0),
                cache_creation: None,
                cache_observed: true,
                credit: 0.0,
            },
            Row {
                ts: at_today(11),
                day: day.clone(),
                scope: LedgerScope::Cn,
                account: "u".into(),
                model: "m".into(),
                endpoint: "/e".into(),
                key: "k".into(),
                status: 200,
                input: 30,
                output: 3,
                cached: None,
                cache_creation: None,
                cache_observed: false,
                credit: 0.0,
            },
        ];
        let buckets = bucket_rows(&rows, LedgerScope::Cn, &day, None, |_| "m".to_string());
        let bucket = buckets.get("m").expect("模型桶");
        assert_eq!(bucket.requests, 3);
        assert_eq!(bucket.input, 180);
        assert_eq!(bucket.cached, 40);
        assert_eq!(bucket.cache_creation, 12);
        assert_eq!(bucket.cache_unknown, 1, "第三笔未知观测单独计数");
        assert_eq!(
            bucket.cache_observed_input, 150,
            "观测分母只含 hit(100)+miss(50)，未知的 30 不进分母"
        );
        assert!(bucket.cache_observed);
    }

    #[test]
    fn v4_dim_groups_emit_creation_unknown_and_denominator_with_legacy_fallback() {
        let mut map: BTreeMap<String, DimBucket> = BTreeMap::new();
        map.insert(
            "new".into(),
            DimBucket {
                input: 200,
                output: 20,
                cached: 80,
                cache_observed: true,
                requests: 4,
                failed: 0,
                credit: 0.0,
                cache_creation: 16,
                cache_unknown: 1,
                cache_observed_input: 160,
            },
        );
        // v3 历史桶：有观测标记但没有观测分母列（0）⇒ 回退整桶 input。
        map.insert(
            "legacy".into(),
            DimBucket {
                input: 90,
                output: 9,
                cached: 10,
                cache_observed: true,
                requests: 2,
                failed: 0,
                credit: 0.0,
                ..Default::default()
            },
        );
        // 完全未观测桶：分母 0；cache_unknown 由聚合器对未观测请求显式累加，
        // 这里按聚合产物构造（dim_groups 只序列化该计数，不从 requests 反推）。
        map.insert(
            "unknown".into(),
            DimBucket {
                input: 30,
                output: 3,
                cache_observed: false,
                requests: 1,
                cache_unknown: 1,
                ..Default::default()
            },
        );
        let rows = dim_groups(&map, "model");
        let find = |key: &str| rows.iter().find(|value| value["model"] == key).expect(key);
        let new = find("new");
        assert_eq!(new["cacheCreation"], 16);
        assert_eq!(new["cacheUnknown"], 1);
        assert_eq!(new["cacheObservedInput"], 160);
        let legacy = find("legacy");
        assert_eq!(legacy["cacheObservedInput"], 90, "历史桶回退整桶 input");
        assert_eq!(legacy["cacheCreation"], 0);
        let unknown = find("unknown");
        assert_eq!(unknown["cacheObservedInput"], 0);
        assert_eq!(unknown["cacheUnknown"], 1);
    }

    #[test]
    fn parse_rows_reads_cache_creation_and_unknown_state() {
        let entries = vec![
            json!({"ts": at_today(9), "variant": "trae_cn", "model": "m", "promptTokens": 100,
                   "cachedTokens": 40, "cacheState": "hit", "cacheCreationTokens": 12}),
            json!({"ts": at_today(10), "variant": "trae_cn", "model": "m", "promptTokens": 50,
                   "cacheState": "miss"}),
            json!({"ts": at_today(11), "variant": "trae_cn", "model": "m", "promptTokens": 30,
                   "cacheState": "unknown"}),
        ];
        let rows = parse_rows(LedgerProduct::Trae, &entries);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].cache_creation, Some(12));
        assert!(rows[0].cache_observed);
        assert!(rows[1].cache_observed, "显式 miss 也是可判定观测");
        assert!(!rows[2].cache_observed, "unknown 状态 = 未观测");
    }
}
