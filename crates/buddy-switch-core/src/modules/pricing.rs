//! 美元成本核算与 Key 预算 / 并发闸（方向 C4）。
//!
//! ## 口径
//!
//! - 价格表内置一份保守默认值（`input_per_mtok` / `output_per_mtok` /
//!   `cached_per_mtok`，单位：美元 / 百万 token），不联网比价；用户可在自己的
//!   配置里覆写，未收录的模型**不臆造价格**（成本按 0 计，避免假账）。
//! - 双账本：`$` 成本与既有积分 / token 账本并行，互不污染。
//! - 预算判定：日预算、月预算、并发上限三条闸；超限返回 [`BudgetReason`]，
//!   对外错误码 `err.key.budget_exceeded`（见 `error_code::ErrorCode::KeyBudgetExceeded`）。
//!
//! ## 红线
//!
//! 本模块只做纯判定与成本估算，不读凭据、不写诊断文本；任何出站文本仍走
//! `backup::{CREDENTIAL_KEYS, contains_credential_key}` 剥除口径。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 远端价格目录默认来源标识。
pub const MODELS_DEV_SOURCE: &str = "models.dev";
/// 远端价格目录默认地址（models.dev 公开 API）。
pub const MODELS_DEV_URL: &str = "https://models.dev/api.json";

/// 单模型价格条目（美元 / 百万 token）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceEntry {
    /// 模型名（命名空间内裸名）。
    pub model: String,
    /// 输入价（美元 / 百万 token）。
    pub input_per_mtok: f64,
    /// 输出价（美元 / 百万 token）。
    pub output_per_mtok: f64,
    /// 命中前缀缓存的输入价（美元 / 百万 token）；无缓存价时与输入价同值。
    #[serde(default)]
    pub cached_per_mtok: f64,
    /// 是否免费 / 零倍率。
    #[serde(default)]
    pub free: bool,
    /// 上下文窗口（token）；未知为 `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u32>,
    /// 价格来源标注（如 `builtin` / `user`），目录变更可视。
    #[serde(default)]
    pub source: String,
}

impl PriceEntry {
    /// 单次调用成本（美元）。
    pub fn cost_usd(&self, input: u64, output: u64, cached: u64) -> f64 {
        if self.free {
            return 0.0;
        }
        let cached = cached.min(input);
        let uncached = input.saturating_sub(cached);
        let per_m = |tokens: u64, price: f64| (tokens as f64) * price / 1_000_000.0;
        per_m(uncached, self.input_per_mtok)
            + per_m(cached, self.cached_per_mtok)
            + per_m(output, self.output_per_mtok)
    }
}

/// 内置默认价格表（保守值；未收录模型成本按 0 计，不臆造）。
pub fn builtin_price_table() -> Vec<PriceEntry> {
    vec![
        PriceEntry {
            model: "glm-5.2".to_string(),
            input_per_mtok: 0.0,
            output_per_mtok: 0.0,
            cached_per_mtok: 0.0,
            free: true,
            context_window: Some(128_000),
            source: "builtin".to_string(),
        },
        PriceEntry {
            model: "deepseek-v4-pro".to_string(),
            input_per_mtok: 0.0,
            output_per_mtok: 0.0,
            cached_per_mtok: 0.0,
            free: true,
            context_window: Some(128_000),
            source: "builtin".to_string(),
        },
    ]
}

/// 价格表：内置 + 用户覆写（同名用户条目优先）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PriceTable {
    #[serde(default)]
    entries: Vec<PriceEntry>,
}

impl Default for PriceTable {
    fn default() -> Self {
        Self {
            entries: builtin_price_table(),
        }
    }
}

impl PriceTable {
    /// 用给定条目构造（用户覆写表；同名条目覆盖内置）。
    pub fn new(entries: Vec<PriceEntry>) -> Self {
        let mut table = Self::default();
        for entry in entries {
            if let Some(existing) = table.entries.iter_mut().find(|e| e.model == entry.model) {
                *existing = entry;
            } else {
                table.entries.push(entry);
            }
        }
        table
    }

    /// 全部条目（只读）。
    pub fn entries(&self) -> &[PriceEntry] {
        &self.entries
    }

    /// 查价格；未收录返回 `None`（调用方按 0 成本处理，不臆造价格）。
    pub fn price(&self, model: &str) -> Option<&PriceEntry> {
        self.entries.iter().find(|e| e.model == model)
    }

    /// 估算单次调用成本（美元）；未收录模型返回 0.0。
    pub fn cost_usd(&self, model: &str, input: u64, output: u64, cached: u64) -> f64 {
        self.price(model)
            .map(|entry| entry.cost_usd(input, output, cached))
            .unwrap_or(0.0)
    }
}

/// 定价目录汇总（对外只暴露计数与同步信息，不回传数千条目录明细）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceCatalogSummary {
    pub count: usize,
    pub source: String,
    pub synced_at: String,
}

/// 远端同步的模型价格目录（只读参考层，独立于用户覆写的 `price_table.json`）。
///
/// 合并优先级：`price_table.json`（内置默认 + 用户覆写）> 远端目录 > 未收录按 0。
/// 远端目录只补充未收录模型，不覆盖用户/内置已声明的条目；条目按 `model` 排序，
/// 便于二分查找且落盘稳定。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceCatalog {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub synced_at: String,
    #[serde(default)]
    pub entries: Vec<PriceEntry>,
}

impl PriceCatalog {
    pub fn new(
        source: impl Into<String>,
        synced_at: impl Into<String>,
        mut entries: Vec<PriceEntry>,
    ) -> Self {
        entries.sort_by(|a, b| a.model.cmp(&b.model));
        entries.dedup_by(|a, b| a.model == b.model);
        Self {
            version: 1,
            source: source.into(),
            synced_at: synced_at.into(),
            entries,
        }
    }

    pub fn summary(&self) -> PriceCatalogSummary {
        PriceCatalogSummary {
            count: self.entries.len(),
            source: self.source.clone(),
            synced_at: self.synced_at.clone(),
        }
    }

    pub fn price(&self, model: &str) -> Option<&PriceEntry> {
        self.entries
            .binary_search_by(|entry| entry.model.as_str().cmp(model))
            .ok()
            .map(|index| &self.entries[index])
    }
}

/// 解析 models.dev `api.json`，转换为 USD / 百万 token 价格条目。
///
/// 口径：
/// - 只收有正向计价（input/output 不同时为 0）且数值合法的模型；免费模型不写入，
///   避免用 0 价覆盖本地已声明的条目；
/// - `cache_read` 缺失或非法时回落为 input 单价（与本地价格表约定一致）；
/// - 同一模型出现在多个供应商时：优先模型所属厂商的官方 provider（如 claude → anthropic），
///   其次任何官方 provider，最后才按最低 input / output / provider id 取一条。
pub fn parse_models_dev_prices(text: &str) -> Result<Vec<PriceEntry>, String> {
    let root: serde_json::Value = serde_json::from_str(text)
        .map_err(|error| format!("models.dev 响应不是合法 JSON：{error}"))?;
    let providers = root
        .as_object()
        .ok_or_else(|| "models.dev 响应格式错误：顶层不是对象".to_string())?;

    let mut chosen: HashMap<String, (String, PriceEntry)> = HashMap::new();
    for (provider_id, provider) in providers {
        let Some(models) = provider.get("models").and_then(serde_json::Value::as_object) else {
            continue;
        };
        for (key, model) in models {
            let model_id = model
                .get("id")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| key.trim());
            if model_id.is_empty() {
                continue;
            }
            let Some(cost) = model.get("cost").and_then(serde_json::Value::as_object) else {
                continue;
            };
            let input = cost
                .get("input")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0);
            let output = cost
                .get("output")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0);
            if !input.is_finite()
                || !output.is_finite()
                || input < 0.0
                || output < 0.0
                || (input == 0.0 && output == 0.0)
            {
                continue;
            }
            let cached = cost
                .get("cache_read")
                .and_then(serde_json::Value::as_f64)
                .filter(|value| value.is_finite() && *value >= 0.0)
                .unwrap_or(input);
            let context_window = model
                .get("limit")
                .and_then(|limit| limit.get("context"))
                .and_then(serde_json::Value::as_u64)
                .filter(|value| *value > 0)
                .map(|value| value.min(u32::MAX as u64) as u32);
            let entry = PriceEntry {
                model: model_id.to_string(),
                input_per_mtok: input,
                output_per_mtok: output,
                cached_per_mtok: cached,
                free: false,
                context_window,
                source: MODELS_DEV_SOURCE.to_string(),
            };
            let replace = match chosen.get(model_id) {
                None => true,
                Some((existing_provider, existing)) => prefer_models_dev_candidate(
                    model_id,
                    provider_id,
                    &entry,
                    existing_provider,
                    existing,
                ),
            };
            if replace {
                chosen.insert(model_id.to_string(), (provider_id.clone(), entry));
            }
        }
    }
    let mut entries: Vec<PriceEntry> = chosen.into_values().map(|(_, entry)| entry).collect();
    entries.sort_by(|a, b| a.model.cmp(&b.model));
    Ok(entries)
}

fn preferred_providers_for(model_id: &str) -> &'static [&'static str] {
    let lower = model_id.to_ascii_lowercase();
    let tail = lower.rsplit('/').next().unwrap_or(lower.as_str());
    if tail.starts_with("claude") {
        &["anthropic"]
    } else if tail.starts_with("gpt")
        || tail.starts_with("chatgpt")
        || tail.starts_with("o1")
        || tail.starts_with("o3")
        || tail.starts_with("o4")
        || tail.starts_with("codex")
    {
        &["openai"]
    } else if tail.starts_with("gemini") || tail.starts_with("gemma") {
        &["google", "google-vertex", "google-ai-studio"]
    } else if tail.starts_with("deepseek") {
        &["deepseek"]
    } else if tail.starts_with("glm") || tail.starts_with("chatglm") {
        &["zhipuai", "zai"]
    } else if tail.starts_with("qwen") || tail.starts_with("qwq") {
        &["alibaba", "dashscope"]
    } else if tail.starts_with("kimi") || tail.starts_with("moonshot") {
        &["moonshotai", "moonshot"]
    } else if tail.starts_with("grok") {
        &["xai"]
    } else if tail.starts_with("mistral")
        || tail.starts_with("mixtral")
        || tail.starts_with("codestral")
    {
        &["mistral"]
    } else if tail.starts_with("command") {
        &["cohere"]
    } else {
        &[]
    }
}

fn is_official_provider(provider_id: &str) -> bool {
    matches!(
        provider_id,
        "anthropic"
            | "openai"
            | "google"
            | "google-vertex"
            | "google-ai-studio"
            | "deepseek"
            | "zhipuai"
            | "zai"
            | "moonshotai"
            | "moonshot"
            | "alibaba"
            | "dashscope"
            | "xai"
            | "mistral"
            | "cohere"
            | "meta"
            | "amazon-bedrock"
            | "azure"
            | "azure-cognitive-services"
    )
}

fn models_dev_provider_rank(model_id: &str, provider_id: &str) -> u8 {
    if preferred_providers_for(model_id).contains(&provider_id) {
        0
    } else if is_official_provider(provider_id) {
        1
    } else {
        2
    }
}

fn prefer_models_dev_candidate(
    model_id: &str,
    new_provider: &str,
    new_entry: &PriceEntry,
    old_provider: &str,
    old_entry: &PriceEntry,
) -> bool {
    let new_rank = models_dev_provider_rank(model_id, new_provider);
    let old_rank = models_dev_provider_rank(model_id, old_provider);
    if new_rank != old_rank {
        return new_rank < old_rank;
    }
    if new_entry.input_per_mtok != old_entry.input_per_mtok {
        return new_entry.input_per_mtok < old_entry.input_per_mtok;
    }
    if new_entry.output_per_mtok != old_entry.output_per_mtok {
        return new_entry.output_per_mtok < old_entry.output_per_mtok;
    }
    new_provider < old_provider
}

/// 预算 / 并发闸的超限原因（机器可读，对外映射 `err.key.budget_exceeded`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BudgetReason {
    /// 超出日美元预算。
    DailyBudget,
    /// 超出月美元预算。
    MonthlyBudget,
    /// 超出并发上限。
    Concurrency,
    /// 超出多窗口 / 账号窗口预算（P5 Limit/More）。
    WindowBudget,
}

impl BudgetReason {
    /// 协议标识（跨版本稳定）。
    pub fn as_str(self) -> &'static str {
        match self {
            BudgetReason::DailyBudget => "daily_budget",
            BudgetReason::MonthlyBudget => "monthly_budget",
            BudgetReason::Concurrency => "concurrency",
            BudgetReason::WindowBudget => "window_budget",
        }
    }

    /// 从协议标识还原；未知返回 `None`。
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "daily_budget" => Some(BudgetReason::DailyBudget),
            "monthly_budget" => Some(BudgetReason::MonthlyBudget),
            "concurrency" => Some(BudgetReason::Concurrency),
            "window_budget" => Some(BudgetReason::WindowBudget),
            _ => None,
        }
    }
}

/// P5 多窗口预算：窗口 / 指标 / 可选账号维度（magpie Limit/More 对齐）。
///
/// `Days` / `Hours` 是「每 N 天 / 每 N 小时」的定长周期，周期锚定 Unix epoch
/// （UTC 对齐，不需要额外存 `since`）；具体 N 在 [`BudgetWindowLimit::days`] /
/// [`BudgetWindowLimit::hours`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetWindowKind {
    Day,
    Week,
    Month,
    Days,
    Hours,
    Total,
}

impl BudgetWindowKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
            Self::Days => "days",
            Self::Hours => "hours",
            Self::Total => "total",
        }
    }

    /// 从协议标识还原；未知返回 `None`。
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "day" => Some(Self::Day),
            "week" => Some(Self::Week),
            "month" => Some(Self::Month),
            "days" => Some(Self::Days),
            "hours" => Some(Self::Hours),
            "total" => Some(Self::Total),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetMetric {
    Usd,
    Tokens,
    Requests,
    CacheReads,
}

impl BudgetMetric {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Usd => "usd",
            Self::Tokens => "tokens",
            Self::Requests => "requests",
            Self::CacheReads => "cache_reads",
        }
    }
}

/// 单条窗口预算限额。`account: Some(uid)` 时是账号窗口（按账号独立累计）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BudgetWindowLimit {
    pub window: BudgetWindowKind,
    pub metric: BudgetMetric,
    /// 限额值（USD / token 数 / 请求数 / cache-read token 数），必须 > 0。
    pub amount: f64,
    /// 可选账号维度（上游账号 / 供应商 Key id）；`None` = 全局窗口。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// `window == Days` 时的周期天数（1–[`MAX_CYCLE_DAYS`]）；其它窗口必须缺省。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<u32>,
    /// `window == Hours` 时的周期小时数（1–[`MAX_CYCLE_HOURS`]）；其它窗口必须缺省。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hours: Option<u32>,
    /// 模型限定（空 = 全部模型；元素支持尾部 `*` 通配，如 `wb-cn/*`）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
}

/// 每把 Key 最多几条窗口预算（产品上限，前后端共用口径）。
pub const MAX_BUDGET_WINDOWS: usize = 3;
/// 「每 N 天」周期上限（十年）。
pub const MAX_CYCLE_DAYS: u32 = 3650;
/// 「每 N 小时」周期上限（一年；更长的用 N 天）。
pub const MAX_CYCLE_HOURS: u32 = 8760;

impl BudgetWindowLimit {
    /// 窗口自身是否自洽：限额 > 0、周期字段与窗口类型匹配且在范围内。
    pub fn validate(&self) -> Result<(), String> {
        if !self.amount.is_finite() || self.amount <= 0.0 {
            return Err(format!(
                "预算窗口 `{}`/`{}` 的限额必须大于 0",
                self.window.as_str(),
                self.metric.as_str()
            ));
        }
        if let Some(account) = &self.account {
            if account.trim().is_empty() {
                return Err("账号窗口预算的账号标识不能为空".to_string());
            }
        }
        for model in &self.models {
            if model.trim().is_empty() {
                return Err("窗口预算的模型限定不能是空字符串".to_string());
            }
        }
        match self.window {
            BudgetWindowKind::Days => {
                let days = self.days.ok_or_else(|| {
                    "`days` 窗口必须给出 1–3650 的天数（days 字段）".to_string()
                })?;
                if !(1..=MAX_CYCLE_DAYS).contains(&days) {
                    return Err(format!(
                        "`days` 窗口的天数必须在 1–{MAX_CYCLE_DAYS}，收到 {days}"
                    ));
                }
                if self.hours.is_some() {
                    return Err("`days` 窗口不能同时设置 hours".to_string());
                }
            }
            BudgetWindowKind::Hours => {
                let hours = self.hours.ok_or_else(|| {
                    "`hours` 窗口必须给出 1–8760 的小时数（hours 字段）".to_string()
                })?;
                if !(1..=MAX_CYCLE_HOURS).contains(&hours) {
                    return Err(format!(
                        "`hours` 窗口的小时数必须在 1–{MAX_CYCLE_HOURS}，收到 {hours}"
                    ));
                }
                if self.days.is_some() {
                    return Err("`hours` 窗口不能同时设置 days".to_string());
                }
            }
            _ => {
                if self.days.is_some() || self.hours.is_some() {
                    return Err(format!(
                        "`{}` 窗口不接受 days/hours 周期字段",
                        self.window.as_str()
                    ));
                }
            }
        }
        Ok(())
    }

    /// 定长周期毫秒数（仅 `Days` / `Hours`；其它窗口返回 `None`）。
    pub fn cycle_ms(&self) -> Option<i64> {
        match self.window {
            BudgetWindowKind::Days => self
                .days
                .filter(|days| *days >= 1)
                .map(|days| days as i64 * 86_400_000),
            BudgetWindowKind::Hours => self
                .hours
                .filter(|hours| *hours >= 1)
                .map(|hours| hours as i64 * 3_600_000),
            _ => None,
        }
    }

    /// 窗口 + 指标 + 账号 + 周期 + 模型限定是否完全相同（创建 / 更新时查重）。
    pub fn same_window(&self, other: &Self) -> bool {
        self.window == other.window
            && self.metric == other.metric
            && self.account == other.account
            && self.days == other.days
            && self.hours == other.hours
            && self.model_scope() == other.model_scope()
    }

    /// 这笔模型用量是否计入本窗口（空 `models` = 全部模型；元素支持尾部 `*` 通配）。
    pub fn model_matches(&self, model: &str) -> bool {
        if self.models.is_empty() {
            return true;
        }
        self.models.iter().any(|pattern| {
            let pattern = pattern.trim();
            match pattern.strip_suffix('*') {
                Some(prefix) => model.starts_with(prefix),
                None => model == pattern,
            }
        })
    }

    /// 模型限定的稳定作用域串：空 = `*`；非空按去重排序后 `|` 连接（与书写顺序无关）。
    pub fn model_scope(&self) -> String {
        if self.models.is_empty() {
            return "*".to_string();
        }
        let mut models: Vec<&str> = self
            .models
            .iter()
            .map(|model| model.trim())
            .filter(|model| !model.is_empty())
            .collect();
        models.sort_unstable();
        models.dedup();
        models.join("|")
    }
}

/// 单条窗口预算的实时水位与已用百分比。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BudgetWindowUsage {
    pub window: BudgetWindowKind,
    pub metric: BudgetMetric,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    pub limit: f64,
    pub used: f64,
    pub remaining: f64,
    /// 已用百分比（0–100+；超限可 > 100）。
    pub used_pct: f64,
}

/// Key 预算策略：三条闸均可单独关闭（`None` = 不限）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[derive(Default)]
pub struct BudgetPolicy {
    /// 日美元预算（`None` = 不限）。
    #[serde(default)]
    pub daily_usd: Option<f64>,
    /// 月美元预算（`None` = 不限）。
    #[serde(default)]
    pub monthly_usd: Option<f64>,
    /// 并发上限（`None` = 不限）。
    #[serde(default)]
    pub max_concurrency: Option<u32>,
    /// P5 多窗口 / 账号窗口预算（空 = 未配置）。
    #[serde(default)]
    pub windows: Vec<BudgetWindowLimit>,
}


/// 某把 Key 的预算 / 并发运行水位。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BudgetTracker {
    /// 本周期已花美元（日账）。
    #[serde(default)]
    pub spent_daily_usd: f64,
    /// 本周期已花美元（月账）。
    #[serde(default)]
    pub spent_monthly_usd: f64,
    /// 当前在途请求数。
    #[serde(default)]
    pub in_flight: u32,
}

/// 预算判定结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetVerdict {
    /// 通过，可放行。
    Ok,
    /// 被某条闸拦下。
    Exceeded(BudgetReason),
}

impl BudgetTracker {
    /// 按策略判定当前是否可放行（不改动水位）。
    pub fn check(&self, policy: &BudgetPolicy) -> BudgetVerdict {
        if let Some(limit) = policy.max_concurrency {
            if self.in_flight >= limit {
                return BudgetVerdict::Exceeded(BudgetReason::Concurrency);
            }
        }
        if let Some(limit) = policy.daily_usd {
            if self.spent_daily_usd >= limit {
                return BudgetVerdict::Exceeded(BudgetReason::DailyBudget);
            }
        }
        if let Some(limit) = policy.monthly_usd {
            if self.spent_monthly_usd >= limit {
                return BudgetVerdict::Exceeded(BudgetReason::MonthlyBudget);
            }
        }
        BudgetVerdict::Ok
    }

    /// 记录一笔成本（日账 + 月账同时累加）。
    pub fn record_cost(&mut self, usd: f64) {
        let usd = usd.max(0.0);
        self.spent_daily_usd += usd;
        self.spent_monthly_usd += usd;
    }

    /// 周期切换：日账 / 月账按调用方传入的新水位归零（懒判定，不用定时器）。
    pub fn reset_period(&mut self, monthly: bool) {
        self.spent_daily_usd = 0.0;
        if monthly {
            self.spent_monthly_usd = 0.0;
        }
    }

    /// 在途 +1（放行后调用）。
    pub fn acquire(&mut self) {
        self.in_flight = self.in_flight.saturating_add(1);
    }

    /// 在途 -1（请求结束调用）。
    pub fn release(&mut self) {
        self.in_flight = self.in_flight.saturating_sub(1);
    }

    /// 剩余日预算（美元；不限为 `None`）。
    pub fn remaining_daily(&self, policy: &BudgetPolicy) -> Option<f64> {
        policy
            .daily_usd
            .map(|limit| (limit - self.spent_daily_usd).max(0.0))
    }

    /// 剩余月预算（美元；不限为 `None`）。
    pub fn remaining_monthly(&self, policy: &BudgetPolicy) -> Option<f64> {
        policy
            .monthly_usd
            .map(|limit| (limit - self.spent_monthly_usd).max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// B1：`days` / `hours` 窗口的 serde 形状、周期毫秒与自洽校验。
    #[test]
    fn budget_window_cycle_serde_and_validation() {
        let days: BudgetWindowLimit = serde_json::from_str(
            r#"{"window":"days","metric":"usd","amount":5,"days":10,"account":"acc-a"}"#,
        )
        .expect("days 窗口");
        assert_eq!(days.cycle_ms(), Some(10 * 86_400_000));
        assert!(days.validate().is_ok());
        let wire = serde_json::to_value(&days).expect("serialize");
        assert_eq!(wire["window"], json!("days"));
        assert_eq!(wire["days"], json!(10));

        let hours: BudgetWindowLimit = serde_json::from_str(
            r#"{"window":"hours","metric":"tokens","amount":1000,"hours":5}"#,
        )
        .expect("hours 窗口");
        assert_eq!(hours.cycle_ms(), Some(5 * 3_600_000));
        assert!(hours.validate().is_ok());

        // 周期字段缺失 / 越界 / 与窗口类型不匹配 ⇒ 拒绝。
        let missing: BudgetWindowLimit =
            serde_json::from_str(r#"{"window":"days","metric":"usd","amount":5}"#).unwrap();
        assert!(missing.validate().is_err());
        let overflow: BudgetWindowLimit =
            serde_json::from_str(r#"{"window":"hours","metric":"usd","amount":5,"hours":9000}"#)
                .unwrap();
        assert!(overflow.validate().is_err());
        let mixed: BudgetWindowLimit = serde_json::from_str(
            r#"{"window":"days","metric":"usd","amount":5,"days":2,"hours":3}"#,
        )
        .unwrap();
        assert!(mixed.validate().is_err());
        let calendar_with_cycle: BudgetWindowLimit =
            serde_json::from_str(r#"{"window":"day","metric":"usd","amount":5,"days":2}"#).unwrap();
        assert!(calendar_with_cycle.validate().is_err());

        // 旧记录（无 days/hours 字段）照样反序列化。
        let legacy: BudgetWindowLimit =
            serde_json::from_str(r#"{"window":"day","metric":"usd","amount":2}"#).unwrap();
        assert!(legacy.validate().is_ok());
        assert_eq!(legacy.cycle_ms(), None);

        // 协议标识双向稳定。
        assert_eq!(BudgetWindowKind::parse("days"), Some(BudgetWindowKind::Days));
        assert_eq!(BudgetWindowKind::parse("hours"), Some(BudgetWindowKind::Hours));
        assert_eq!(BudgetWindowKind::Days.as_str(), "days");
        assert_eq!(BudgetWindowKind::Hours.as_str(), "hours");

        // 查重口径：窗口 + 指标 + 账号 + 周期 + 模型限定完全相同。
        let twin = days.clone();
        assert!(days.same_window(&twin));
        let mut different = days.clone();
        different.days = Some(20);
        assert!(!days.same_window(&different));

        // 模型限定：精确 / 尾部通配 / scope 与书写顺序无关 / 空串拒绝。
        let mut scoped = days.clone();
        scoped.models = vec!["wb-cn/deepseek-chat".into(), "trae-*".into()];
        assert!(scoped.validate().is_ok());
        assert!(scoped.model_matches("wb-cn/deepseek-chat"));
        assert!(scoped.model_matches("trae-cn/gpt-5"));
        assert!(!scoped.model_matches("qoder/other"));
        assert_eq!(scoped.model_scope(), "trae-*|wb-cn/deepseek-chat");
        let mut reordered = scoped.clone();
        reordered.models.reverse();
        assert!(scoped.same_window(&reordered), "模型限定的书写顺序不影响查重");
        let mut empty_model = days.clone();
        empty_model.models = vec!["   ".into()];
        assert!(empty_model.validate().is_err());
    }

    #[test]
    fn cost_uses_input_output_cached_prices() {
        let entry = PriceEntry {
            model: "m".to_string(),
            input_per_mtok: 2.0,
            output_per_mtok: 8.0,
            cached_per_mtok: 0.5,
            free: false,
            context_window: None,
            source: "builtin".to_string(),
        };
        // 1000 输入（其中 200 命中缓存）+ 500 输出。
        let usd = entry.cost_usd(1000, 500, 200);
        let expected =
            800.0 * 2.0 / 1_000_000.0 + 200.0 * 0.5 / 1_000_000.0 + 500.0 * 8.0 / 1_000_000.0;
        assert!((usd - expected).abs() < 1e-12);
    }

    #[test]
    fn free_entry_costs_zero() {
        let entry = PriceEntry {
            model: "f".to_string(),
            input_per_mtok: 9.0,
            output_per_mtok: 9.0,
            cached_per_mtok: 9.0,
            free: true,
            context_window: None,
            source: "builtin".to_string(),
        };
        assert_eq!(entry.cost_usd(10_000_000, 10_000_000, 10_000_000), 0.0);
    }

    #[test]
    fn unknown_model_costs_zero_not_fabricated() {
        let table = PriceTable::default();
        assert!(table.price("does-not-exist").is_none());
        assert_eq!(table.cost_usd("does-not-exist", 1000, 1000, 0), 0.0);
    }

    #[test]
    fn user_entry_overrides_builtin_same_model() {
        let table = PriceTable::new(vec![PriceEntry {
            model: "glm-5.2".to_string(),
            input_per_mtok: 1.5,
            output_per_mtok: 6.0,
            cached_per_mtok: 0.3,
            free: false,
            context_window: Some(256_000),
            source: "user".to_string(),
        }]);
        let entry = table.price("glm-5.2").unwrap();
        assert_eq!(entry.source, "user");
        assert!(!entry.free);
    }

    #[test]
    fn within_budget_passes() {
        let policy = BudgetPolicy {
            windows: Vec::new(),
            daily_usd: Some(10.0),
            monthly_usd: Some(200.0),
            max_concurrency: Some(4),
        };
        let mut tracker = BudgetTracker {
            spent_daily_usd: 3.0,
            spent_monthly_usd: 40.0,
            in_flight: 2,
        };
        assert_eq!(tracker.check(&policy), BudgetVerdict::Ok);
        assert_eq!(tracker.remaining_daily(&policy), Some(7.0));
        assert_eq!(tracker.remaining_monthly(&policy), Some(160.0));
        tracker.record_cost(1.0);
        assert_eq!(tracker.spent_daily_usd, 4.0);
        assert_eq!(tracker.spent_monthly_usd, 41.0);
    }

    #[test]
    fn daily_budget_exceeded_is_detected() {
        let policy = BudgetPolicy {
            windows: Vec::new(),
            daily_usd: Some(5.0),
            monthly_usd: None,
            max_concurrency: None,
        };
        let tracker = BudgetTracker {
            spent_daily_usd: 5.0,
            spent_monthly_usd: 1.0,
            in_flight: 0,
        };
        assert_eq!(
            tracker.check(&policy),
            BudgetVerdict::Exceeded(BudgetReason::DailyBudget)
        );
    }

    #[test]
    fn monthly_budget_exceeded_is_detected() {
        let policy = BudgetPolicy {
            windows: Vec::new(),
            daily_usd: None,
            monthly_usd: Some(100.0),
            max_concurrency: None,
        };
        let tracker = BudgetTracker {
            spent_daily_usd: 99.0,
            spent_monthly_usd: 100.0,
            in_flight: 0,
        };
        assert_eq!(
            tracker.check(&policy),
            BudgetVerdict::Exceeded(BudgetReason::MonthlyBudget)
        );
    }

    #[test]
    fn concurrency_limit_exceeded_is_detected() {
        let policy = BudgetPolicy {
            windows: Vec::new(),
            daily_usd: None,
            monthly_usd: None,
            max_concurrency: Some(3),
        };
        let tracker = BudgetTracker {
            spent_daily_usd: 0.0,
            spent_monthly_usd: 0.0,
            in_flight: 3,
        };
        assert_eq!(
            tracker.check(&policy),
            BudgetVerdict::Exceeded(BudgetReason::Concurrency)
        );
    }

    #[test]
    fn unlimited_policy_never_blocks() {
        let policy = BudgetPolicy::default();
        let tracker = BudgetTracker {
            spent_daily_usd: f64::MAX,
            spent_monthly_usd: f64::MAX,
            in_flight: u32::MAX,
        };
        assert_eq!(tracker.check(&policy), BudgetVerdict::Ok);
        assert!(tracker.remaining_daily(&policy).is_none());
        assert!(tracker.remaining_monthly(&policy).is_none());
    }

    #[test]
    fn acquire_release_track_in_flight() {
        let mut tracker = BudgetTracker::default();
        tracker.acquire();
        tracker.acquire();
        assert_eq!(tracker.in_flight, 2);
        tracker.release();
        assert_eq!(tracker.in_flight, 1);
        tracker.release();
        tracker.release();
        assert_eq!(tracker.in_flight, 0, "release 不允许降到负数");
    }

    #[test]
    fn budget_reason_round_trips() {
        for reason in [
            BudgetReason::DailyBudget,
            BudgetReason::MonthlyBudget,
            BudgetReason::Concurrency,
        ] {
            assert_eq!(BudgetReason::parse(reason.as_str()), Some(reason));
        }
        assert!(BudgetReason::parse("nope").is_none());
    }

    #[test]
    fn models_dev_parser_prefers_vendor_official_provider() {
        let text = r#"{
          "anthropic": {
            "models": {
              "claude-sonnet-4-5": {
                "id": "claude-sonnet-4-5",
                "cost": { "input": 3.0, "output": 15.0, "cache_read": 0.3 },
                "limit": { "context": 200000 }
              }
            }
          },
          "reseller": {
            "models": {
              "claude-sonnet-4-5": {
                "id": "claude-sonnet-4-5",
                "cost": { "input": 0.9, "output": 4.5, "cache_read": 0.1 }
              }
            }
          }
        }"#;
        let entries = parse_models_dev_prices(text).expect("合法目录应解析成功");
        assert_eq!(entries.len(), 1, "同模型应去重");
        let entry = &entries[0];
        assert_eq!(entry.model, "claude-sonnet-4-5");
        assert_eq!(entry.input_per_mtok, 3.0, "应优先厂商官方 provider");
        assert_eq!(entry.output_per_mtok, 15.0);
        assert_eq!(entry.cached_per_mtok, 0.3);
        assert_eq!(entry.context_window, Some(200_000));
        assert_eq!(entry.source, MODELS_DEV_SOURCE);
        assert!(!entry.free);
    }

    #[test]
    fn models_dev_parser_offset_missing_cache_and_non_vendor_providers() {
        let text = r#"{
          "b-provider": {
            "models": {
              "zz-model": { "id": "zz-model", "cost": { "input": 0.5, "output": 2.0 } }
            }
          },
          "a-provider": {
            "models": {
              "zz-model": { "id": "zz-model", "cost": { "input": 0.5, "output": 2.0 } }
            }
          }
        }"#;
        let entries = parse_models_dev_prices(text).expect("合法目录应解析成功");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].cached_per_mtok, 0.5, "缺 cache_read 时回落 input");
        assert_eq!(entries[0].context_window, None);
    }

    #[test]
    fn models_dev_parser_skips_zero_negative_and_invalid_and_sorts() {
        let text = r#"{
          "openai": {
            "models": {
              "zz-free": { "id": "zz-free", "cost": { "input": 0, "output": 0 } },
              "zz-neg": { "id": "zz-neg", "cost": { "input": -1, "output": 2 } },
              "zz-paid": { "id": "zz-paid", "cost": { "input": 1.25, "output": 10, "cache_read": 0.125 } },
              "aa-paid": { "id": "aa-paid", "cost": { "input": 0.1, "output": 0.2 } }
            }
          }
        }"#;
        let entries = parse_models_dev_prices(text).expect("合法目录应解析成功");
        let models: Vec<&str> = entries.iter().map(|entry| entry.model.as_str()).collect();
        assert_eq!(models, vec!["aa-paid", "zz-paid"], "免费/非法条目跳过且按模型名排序");
        assert!(parse_models_dev_prices("[1,2]").is_err());
        assert!(parse_models_dev_prices("not-json").is_err());
    }

    #[test]
    fn price_catalog_uses_binary_lookup_and_summary() {
        let catalog = PriceCatalog::new(
            MODELS_DEV_SOURCE,
            "2026-12-17T00:00:00Z",
            vec![
                PriceEntry {
                    model: "b-model".to_string(),
                    input_per_mtok: 2.0,
                    output_per_mtok: 8.0,
                    cached_per_mtok: 0.5,
                    free: false,
                    context_window: Some(128_000),
                    source: MODELS_DEV_SOURCE.to_string(),
                },
                PriceEntry {
                    model: "a-model".to_string(),
                    input_per_mtok: 1.0,
                    output_per_mtok: 4.0,
                    cached_per_mtok: 1.0,
                    free: false,
                    context_window: None,
                    source: MODELS_DEV_SOURCE.to_string(),
                },
            ],
        );
        let summary = catalog.summary();
        assert_eq!(summary.count, 2);
        assert_eq!(summary.source, MODELS_DEV_SOURCE);
        assert_eq!(summary.synced_at, "2026-12-17T00:00:00Z");
        assert_eq!(catalog.price("b-model").unwrap().input_per_mtok, 2.0);
        assert!(catalog.price("missing").is_none());
        assert_eq!(catalog.entries[0].model, "a-model", "构造时按模型名排序");
    }
}
