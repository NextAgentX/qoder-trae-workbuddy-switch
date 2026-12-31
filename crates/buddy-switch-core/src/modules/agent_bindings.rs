//! Agent 绑定（magpie agent binding）：把供应商的 baseUrl / key / model
//! 写入本机 Agent 客户端的配置托管块（目标清单见 [`agent_wiring::TARGETS`]）。
//!
//! # 首版范围与边界
//!
//! - 台账：`store_dir()/agent_bindings.json`（原子写；缺失按空台账；损坏兜底不 panic）。
//! - `list`：targets 由 [`agent_wiring`] 的目标规格得出；bindings 读台账并补
//!   `providerName`（查 `providers::list`，查不到回退 providerId）与实时 `status`
//!   （实时 verify 失败时降级为台账已存状态）。
//! - `apply`：校验 agentId / providerId，用供应商的 `baseUrl/apiKey/models` 与传入 model
//!   构造 [`agent_wiring::WiringDesired`]，复用 [`agent_wiring::apply`] 写托管块
//!   （备份 / 回读校验 / 失败回滚 / 客户端运行守卫都在那边），成功后 upsert 台账。
//! - `unbind`：复用 [`agent_wiring::restore`] 还原客户端配置，再删台账记录；
//!   「本来就没接入 / 没有台账记录」均按幂等成功处理。
//! - `verify`：对指定 agentId 或全部已绑定目标调 [`agent_wiring::verify`]，
//!   映射为 `applied / drift / missing / error`。
//!
//! # 与 magpie 参考实现的取舍
//!
//! magpie 的 `applied.json` 记录「上次写入的字段快照」并做六类漂移细分
//! （unwired / outside / replaced / bypassed / unreachable / proxied），还含
//! stash 备份、模型目录注入、native agent 等。本仓首版不移植这套细分：
//! 托管块写入、备份、回读指纹漂移检测已由 [`agent_wiring`] 覆盖；台账只记录
//! 「绑定意图」（供应商 / 模型 / 时间 / 状态），漂移口径以 `agent_wiring::verify`
//! 的 wired / drifted / not-wired / parse-failed 为准。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::modules::{agent_wiring, config, gateway_namespace, providers, state_store};

/// 台账文件名（位于 [`config::store_dir`]）。
const LEDGER_FILE: &str = "agent_bindings.json";
/// 台账结构版本；未来字段演进时用于迁移判断。
const LEDGER_VERSION: u32 = 1;

// ---------------------------------------------------------------------------
// 台账数据结构（磁盘与前端契约均使用 camelCase，保持稳定）
// ---------------------------------------------------------------------------

/// 一条 Agent 绑定台账记录。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BindingRecord {
    pub agent_id: String,
    pub provider_id: String,
    pub provider_name: String,
    pub model: String,
    /// 写入时间，Unix 毫秒。
    pub applied_at: i64,
    /// 台账状态：`applied`（写入成功）；后续 list 会用实时 verify 结果覆盖展示。
    pub status: String,
    /// §13.2 绑定来源：`api`（providers.json 供应商，缺省）| `platform`（订阅账号命名空间）。
    #[serde(default)]
    pub kind: Option<String>,
    /// platform 命名空间 id（如 `wb-cn`）；API Key 绑定为 None。
    #[serde(default)]
    pub namespace: Option<String>,
    /// 写入 Agent 的完整模型 id（platform 为 `wb-cn/<model>`）。
    #[serde(default)]
    pub model_id: Option<String>,
    /// platform 绑定使用的统一网关专用 Key id（解绑时前端可据此吊销）。
    #[serde(default)]
    pub key_id: Option<String>,
    /// platform 绑定写入的统一网关 base URL（含 `/v1`）。
    #[serde(default)]
    pub gateway_base_url: Option<String>,
    /// 绑定来源标记：`manual`（用户在 UI 显式添加 / 编辑保存，apply 恒写此值）|
    /// `auto`（旧自动默认 / 迁移标记，可被幂等清理）。
    ///
    /// 用 `Option` 而非带默认值的 `String`：旧台账记录没有该字段时反序列化为 `None`，
    /// 清理函数据此区分「无标记的历史记录」（fail-safe 保留，仅命中旧 demo 种子指纹才清）
    /// 与显式 `manual` / `auto`。`list` 出参对 `None` 统一回退为 `"manual"`。
    #[serde(default)]
    pub origin: Option<String>,
}

/// 台账文件根结构。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Ledger {
    version: u32,
    bindings: Vec<BindingRecord>,
}

// ---------------------------------------------------------------------------
// 台账读写（纯函数式 `_at` 变体便于单测注入临时目录；公开入口走真实 store_dir）
// ---------------------------------------------------------------------------

fn ledger_path() -> PathBuf {
    config::store_dir().join(LEDGER_FILE)
}

// 写入口不能把损坏或不可读的台账当成「无绑定」。
pub(super) fn has_binding(agent_id: &str) -> Result<bool, String> {
    let text = match std::fs::read_to_string(ledger_path()) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(format!("读取绑定台账失败：{error}")),
    };
    let ledger: Ledger = serde_json::from_str(&text).map_err(|_| "绑定台账损坏，请核对备份")?;
    Ok(ledger.bindings.iter().any(|record| record.agent_id == agent_id))
}

/// 读取指定路径的台账。文件缺失 / 读取失败 / JSON 损坏都返回空台账，绝不 panic。
fn load_ledger_at(path: &Path) -> Ledger {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ledger::default(),
        Err(error) => {
            eprintln!("[agent_bindings] 台账读取失败，按空台账处理：{error}");
            return Ledger::default();
        }
    };
    if text.trim().is_empty() {
        return Ledger::default();
    }
    match serde_json::from_str::<Ledger>(&text) {
        Ok(mut ledger) => {
            if ledger.version == 0 {
                ledger.version = LEDGER_VERSION;
            }
            ledger
        }
        Err(error) => {
            // 损坏兜底：不 panic、不覆盖原文件（下次成功写入时才会原子替换）。
            eprintln!("[agent_bindings] 台账 JSON 解析失败，按空台账处理：{error}");
            Ledger::default()
        }
    }
}

/// 原子写台账（临时文件 + rename，复用 config 的私有文件权限纪律）。
fn save_ledger_at(path: &Path, ledger: &Ledger) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("创建台账目录失败：{error}"))?;
    }
    let text = serde_json::to_string_pretty(ledger)
        .map_err(|error| format!("序列化台账失败：{error}"))?;
    config::atomic_write(path, &text).map_err(|error| format!("写入台账失败：{error}"))
}

/// 按 agentId upsert 一条记录（同 agentId 覆盖），落盘后返回写入的记录。
fn upsert_record_at(path: &Path, record: BindingRecord) -> Result<BindingRecord, String> {
    let mut ledger = load_ledger_at(path);
    if let Some(slot) = ledger
        .bindings
        .iter_mut()
        .find(|item| item.agent_id == record.agent_id)
    {
        *slot = record.clone();
    } else {
        ledger.bindings.push(record.clone());
    }
    save_ledger_at(path, &ledger)?;
    Ok(record)
}

/// 删除指定 agentId 的台账记录；返回是否真的删除了一条。记录不存在不算错误。
fn remove_record_at(path: &Path, agent_id: &str) -> Result<bool, String> {
    let mut ledger = load_ledger_at(path);
    let before = ledger.bindings.len();
    ledger.bindings.retain(|item| item.agent_id != agent_id);
    let removed = ledger.bindings.len() < before;
    if removed {
        save_ledger_at(path, &ledger)?;
    }
    Ok(removed)
}

// ---------------------------------------------------------------------------
// 旧自动默认数据迁移 / 清理（幂等；绝不误删用户显式绑定）
// ---------------------------------------------------------------------------

/// 历史 demo 种子指纹（D5 之前 `src/lib/demo/providers-store.ts` 的
/// `demoAgentBindingsPayload().bindings` 四条 seeded 绑定）。
///
/// 真实 core 台账历史上**没有**自动写绑定的路径（缺文件即空台账，apply 仅由显式命令触发）；
/// 这些指纹仅用于识别「demo 种子曾被写入本机台账」这一理论上的旧自动默认来源。
/// 清理必须同时满足：无 `origin` 显式标记（旧台账）且三元组与指纹逐字一致。
const LEGACY_AUTO_SEED_FINGERPRINTS: &[(&str, &str, &str)] = &[
    ("claude-code", "prov_demo_anthropic", "claude-sonnet-4-5"),
    ("codex", "prov_demo_openai", "gpt-5"),
    ("opencode", "prov_demo_deepseek", "deepseek-chat"),
    ("dsh", "prov_demo_siliconflow", "deepseek-ai/DeepSeek-V3.2"),
];

/// 判定一条台账记录是否为「可确认的旧自动默认条目」。
///
/// 规则（fail-safe：证据不足一律保留）：
/// 1. `origin == "auto"`：来源标记本身即权威证据（apply 显式保存恒写 `manual`），清理；
/// 2. `origin == "manual"`：用户显式绑定，永不清理；
/// 3. `origin == None`（旧台账无该字段）：仅当 `(agentId, providerId, model)` 与历史
///    demo 种子指纹逐字一致时才清理；近似命中（同 agent/provider 但模型不同等）保留；
/// 4. 其它未知 `origin` 值：前向兼容，保留并交由未来版本处理。
fn is_confirmed_auto_default(record: &BindingRecord) -> bool {
    match record.origin.as_deref() {
        Some("auto") => true,
        Some("manual") => false,
        None => LEGACY_AUTO_SEED_FINGERPRINTS.iter().any(|(agent_id, provider_id, model)| {
            record.agent_id == *agent_id
                && record.provider_id == *provider_id
                && record.model == *model
        }),
        Some(_) => false,
    }
}

/// 对已加载台账执行一次幂等清理：移除确认的旧自动默认条目；有删除时原子落盘。
/// 返回被移除的记录（供调用方日志 / 单测断言）。无删除时不写盘，保证重复调用幂等。
fn cleanup_ledger_at(
    path: &Path,
    ledger: &mut Ledger,
) -> Result<Vec<BindingRecord>, String> {
    let removed: Vec<BindingRecord> = ledger
        .bindings
        .iter()
        .filter(|record| is_confirmed_auto_default(record))
        .cloned()
        .collect();
    if removed.is_empty() {
        return Ok(Vec::new());
    }
    ledger
        .bindings
        .retain(|record| !is_confirmed_auto_default(record));
    save_ledger_at(path, ledger)?;
    Ok(removed)
}

/// 公开迁移入口：读真实台账 → 幂等清理 → 落盘。`list` 每次加载时也会内联执行一次。
pub fn cleanup_legacy_auto_bindings() -> Result<Vec<BindingRecord>, String> {
    let _guard = agent_wiring::WRITE_LOCK.lock().map_err(|_| "接入写锁不可用")?;
    let path = ledger_path();
    let mut ledger = load_ledger_at(&path);
    cleanup_ledger_at(&path, &mut ledger)
}

// ---------------------------------------------------------------------------
// 纯逻辑：URL 归一化 / 供应商查找 / 状态映射
// ---------------------------------------------------------------------------

/// 去掉 query / fragment 与尾部 `/`（保留 scheme 与主机）。
fn trim_base_url(raw: &str) -> Result<String, String> {
    let without_tail = raw
        .trim()
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim_end_matches('/');
    if without_tail.is_empty() {
        return Err("供应商 baseUrl 为空".to_string());
    }
    // 至少要像 `scheme://host`；只有 `/` 的裸值直接拒绝。
    let Some(authority) = without_tail.split("://").nth(1) else {
        return Err("供应商 baseUrl 非法：缺少主机名".to_string());
    };
    if authority.is_empty() {
        return Err("供应商 baseUrl 非法：缺少主机名".to_string());
    }
    Ok(without_tail.to_string())
}

/// `scheme://authority` 之后没有任何路径段。
fn has_no_path(url: &str) -> bool {
    url.split("://")
        .nth(1)
        .map(|rest| !rest.contains('/'))
        .unwrap_or(false)
}

/// 仅当 URL 末尾恰为 `/v1`（不区分大小写）时剥掉该版本段。
fn strip_trailing_v1(url: &str) -> String {
    if url.to_ascii_lowercase().ends_with("/v1") {
        url[..url.len() - 3].trim_end_matches('/').to_string()
    } else {
        url.to_string()
    }
}

/// 未知 / 不支持的 agentId：错误信息动态枚举当前全部受支持目标 id。
fn unsupported_agent_error(agent_id: &str) -> String {
    let allowed: Vec<&str> = agent_wiring::TARGETS.iter().map(|s| s.id).collect();
    format!("不支持的 Agent：{agent_id}（可选：{}）", allowed.join(" / "))
}

/// 按供应商 `apiFormat` 把 baseUrl 归一化为 [`agent_wiring::WiringDesired`] 口径。
///
/// 返回 `(base_url, root_url)`：
/// - **`anthropic`**：供应商填的是 Anthropic 原生基址（如 `https://api.anthropic.com`
///   或 `https://open.bigmodel.cn/api/anthropic`）。`root_url` 直接给 `ANTHROPIC_BASE_URL`
///   （Anthropic SDK 自己拼 `/v1/messages`，不追加 `/v1`；填了 `/v1` 则先剥掉）。
///   `base_url` 仍按 OpenAI SDK 契约含版本段：原样带 `/v1` 保留，否则补 `/v1`。
/// - **`openai-chat` / `openai-responses` / 其它**：供应商填的是 OpenAI 兼容 baseURL
///   （`/v1`、`/v4`、`/compatible-mode/v1` 等版本路径已由供应商决定）。`base_url` 原样保留，
///   **不再盲目追加 `/v1`**（避免 `/api/paas/v4/v1` 这类拼错）；只有裸主机（没有任何路径段）
///   才补 `/v1`。`root_url` 仅在末尾恰为 `/v1` 时剥掉，供 Anthropic 系客户端使用。
pub fn normalize_base_url_for(raw: &str, api_format: &str) -> Result<(String, String), String> {
    let trimmed = trim_base_url(raw)?;
    let format = api_format.trim().to_ascii_lowercase();
    if format == "anthropic" {
        let root = strip_trailing_v1(&trimmed).trim_end_matches('/').to_string();
        if root.is_empty() {
            return Err("供应商 baseUrl 非法：缺少主机名".to_string());
        }
        let already_v1 = trimmed.to_ascii_lowercase().ends_with("/v1");
        let base = if already_v1 {
            trimmed
        } else {
            format!("{root}/v1")
        };
        return Ok((base, root));
    }
    let base = if has_no_path(&trimmed) {
        format!("{trimmed}/v1")
    } else {
        trimmed
    };
    let root = strip_trailing_v1(&base).trim_end_matches('/').to_string();
    if root.is_empty() {
        return Err("供应商 baseUrl 非法：缺少主机名".to_string());
    }
    Ok((base, root))
}

/// 首版兼容入口：等价于 `openai-chat` 口径的 [`normalize_base_url_for`]。
pub fn normalize_base_url(raw: &str) -> Result<(String, String), String> {
    normalize_base_url_for(raw, "openai-chat")
}

/// 读取供应商列表（core 内部直调 `providers::list`）。
/// 合并 API Key 供应商 `providers` 与 §13.2 平台只读投影 `platformProviders`，
/// 使台账展示的 providerName 对两种来源都能解析。
/// 供应商模块异常时由调用方决定传播还是降级。
fn fetch_providers() -> Result<Vec<Value>, String> {
    match providers::list_with_secrets(json!({})) {
        Ok(value) => {
            let mut out = Vec::new();
            for key in ["providers", "platformProviders"] {
                if let Some(arr) = value.get(key).and_then(Value::as_array) {
                    out.extend(arr.iter().cloned());
                }
            }
            Ok(out)
        }
        Err(error) => Err(format!("读取供应商列表失败：{error}")),
    }
}

fn find_provider<'a>(providers: &'a [Value], provider_id: &str) -> Option<&'a Value> {
    providers
        .iter()
        .find(|provider| provider.get("id").and_then(Value::as_str) == Some(provider_id))
}

/// 解析 `payload.models` 单元素为 [`agent_wiring::WiringModel`]：
/// - 裸字符串 → 仅 id（name 回退 id）的模型；
/// - 对象 → 提取 `id` 并保留 `name/contextWindow/maxTokens/input/reasoningEfforts`，
///   camelCase 与 snake_case 键均兼容（`contextWindow`/`context_window`、
///   `reasoningEfforts`/`reasoning_efforts`）；
/// - 空 id / 其它类型 → `None`（在册校验与写入统一按 id 过滤，绝不 panic）。
fn parse_payload_model(item: &Value) -> Option<agent_wiring::WiringModel> {
    match item {
        Value::String(raw) => {
            let id = raw.trim();
            if id.is_empty() {
                return None;
            }
            Some(agent_wiring::WiringModel {
                id: id.to_string(),
                name: id.to_string(),
                ..Default::default()
            })
        }
        Value::Object(_) => {
            let id = item
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())?;
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| id.to_string());
            let context_window = item
                .get("contextWindow")
                .or_else(|| item.get("context_window"))
                .and_then(Value::as_u64);
            let max_tokens = item
                .get("maxTokens")
                .or_else(|| item.get("max_tokens"))
                .and_then(Value::as_u64);
            let input = item
                .get("input")
                .and_then(Value::as_array)
                .map(|array| {
                    array
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            // 档位值原样保留（对象映射 / false / 字符串数组等），由 dsh 渲染端决定写法。
            let reasoning_efforts = item
                .get("reasoningEfforts")
                .or_else(|| item.get("reasoning_efforts"))
                .cloned();
            Some(agent_wiring::WiringModel {
                id: id.to_string(),
                name,
                context_window,
                max_tokens,
                input,
                reasoning_efforts,
            })
        }
        _ => None,
    }
}

/// 解析 `payload.models` 数组：去空 id、按 id 去重保序（重复条目取首个，避免 dsh 写重复键）。
fn parse_payload_models(payload: &Value) -> Vec<agent_wiring::WiringModel> {
    let Some(array) = payload.get("models").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for item in array {
        let Some(model) = parse_payload_model(item) else {
            continue;
        };
        if seen.insert(model.id.clone()) {
            out.push(model);
        }
    }
    out
}

/// platform 路径：把 payload 模型 id 归一为写入网关的完整 id（`<ns>/<bare>`），
/// 与 `model_input` 的剥前缀 / `compose` 口径一致；其它命名空间前缀原样保留。
fn platform_full_model_id(namespace: &str, raw: &str) -> String {
    let split = gateway_namespace::split(raw);
    if split
        .spec
        .as_ref()
        .is_some_and(|matched| matched.id == namespace)
    {
        gateway_namespace::compose(namespace, split.bare)
    } else if raw.contains('/') {
        raw.to_string()
    } else {
        gateway_namespace::compose(namespace, raw)
    }
}

/// 台账展示用供应商名：供应商仍在则取最新 name，否则回退台账名 / providerId。
fn provider_display_name(providers: &[Value], provider_id: &str, stored_name: &str) -> String {
    if let Some(provider) = find_provider(providers, provider_id) {
        if let Some(name) = provider.get("name").and_then(Value::as_str) {
            if !name.trim().is_empty() {
                return name.trim().to_string();
            }
        }
    }
    if !stored_name.trim().is_empty() {
        stored_name.trim().to_string()
    } else {
        provider_id.to_string()
    }
}

/// `agent_wiring::verify` 的状态 → 绑定台账 / 前端统一状态口径。
///
/// - `wired` → `applied`（托管块在位且指纹一致）
/// - `drifted` → `drift`（托管块与写入指纹不一致）
/// - `not-wired` → `missing`（台账有记录但托管块缺失 / 未受管）
/// - `parse-failed` / 未知 → `error`
fn map_verify_status(wiring_status: &str) -> &'static str {
    match wiring_status {
        "wired" => "applied",
        "drifted" => "drift",
        "not-wired" => "missing",
        "parse-failed" => "error",
        _ => "error",
    }
}

/// 校验失败或另一入口写入时，不再沿用旧台账的成功状态。
fn verify_binding(agent_id: &str) -> Result<Value, String> {
    let report = agent_wiring::verify(agent_id, None)?;
    if report["status"] == "wired" && report["binding"] != true {
        return Err("缺少对应的绑定基线，请核对接入记录和备份".into());
    }
    Ok(report)
}

fn live_binding_status(agent_id: &str) -> String {
    match verify_binding(agent_id) {
        Ok(report) => {
            let raw = report.get("status").and_then(Value::as_str).unwrap_or("error");
            map_verify_status(raw).to_string()
        }
        Err(_) => "error".into(),
    }
}

/// 由 agent_wiring 目标规格构造前端 target 列表。
/// `installed` 以客户端配置文件是否存在且为文件为准（首版不探测客户端二进制）。
fn build_targets() -> Vec<Value> {
    let mut targets = Vec::with_capacity(agent_wiring::TARGETS.len());
    for spec in agent_wiring::TARGETS {
        let config_path = agent_wiring::config_path_for(spec.id).ok();
        let installed = config_path.as_ref().map(|path| path.is_file()).unwrap_or(false);
        targets.push(json!({
            "agentId": spec.id,
            "label": spec.name,
            "installed": installed,
            "configPath": config_path
                .as_ref()
                .map(|path| path.to_string_lossy().to_string())
                .unwrap_or_default(),
            "supportsModel": true,
        }));
    }
    targets
}

fn required_str(payload: &Value, key: &str) -> Result<String, String> {
    payload
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("缺少参数：{key}"))
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

/// 把 verify 报告的 driftEntries（`{key,current,desired,state}`）压成中文明细。
fn drift_detail(report: &Value) -> Option<String> {
    let entries = report
        .get("driftEntries")
        .and_then(Value::as_array)
        .map(|array| {
            array
                .iter()
                .filter_map(|entry| {
                    let key = entry.get("key").and_then(Value::as_str)?;
                    let state = entry
                        .get("state")
                        .and_then(Value::as_str)
                        .unwrap_or("changed");
                    Some(format!("{key}({state})"))
                })
                .collect::<Vec<_>>()
                .join("；")
        })
        .unwrap_or_default();
    if entries.is_empty() {
        None
    } else {
        Some(format!("漂移字段：{entries}"))
    }
}

// ---------------------------------------------------------------------------
// 宿主入口（入参 / 出参均为 serde_json::Value，返回 Result<Value, String>）
// ---------------------------------------------------------------------------

/// `agent_bindings_list`：targets + 台账 bindings（补供应商名与实时状态）。
///
/// 每次 list 先对台账执行一次幂等的旧自动默认清理（见 [`cleanup_ledger_at`]），
/// 清理结果落盘；清理失败不阻塞列表展示（仅 eprintln，沿用损坏兜底口径）。
pub fn list(_payload: Value) -> Result<Value, String> {
    let _guard = agent_wiring::WRITE_LOCK.lock().map_err(|_| "接入写锁不可用")?;
    let path = ledger_path();
    let mut ledger = load_ledger_at(&path);
    if let Ok(removed) = cleanup_ledger_at(&path, &mut ledger) {
        if !removed.is_empty() {
            eprintln!(
                "[agent_bindings] 已清理 {} 条旧自动默认绑定记录（origin=auto / 旧 demo 种子指纹）",
                removed.len()
            );
        }
    }
    // 供应商模块异常（如并行开发中骨架未就绪）不阻塞 targets / 台账展示。
    let providers = fetch_providers().unwrap_or_default();

    let mut bindings = Vec::with_capacity(ledger.bindings.len());
    for record in &ledger.bindings {
        let provider_name =
            provider_display_name(&providers, &record.provider_id, &record.provider_name);
        let status = live_binding_status(&record.agent_id);
        bindings.push(json!({
            "agentId": record.agent_id,
            "providerId": record.provider_id,
            "providerName": provider_name,
            "model": record.model,
            "appliedAt": record.applied_at,
            "status": status,
            "kind": record.kind.clone().unwrap_or_else(|| "api".to_string()),
            "namespace": record.namespace,
            "modelId": record.model_id,
            "keyId": record.key_id,
            "gatewayBaseUrl": record.gateway_base_url,
            // 旧台账无 origin 字段时按显式 manual 回退展示（清理判定在内部 Option 上完成）。
            "origin": record.origin.clone().unwrap_or_else(|| "manual".to_string()),
        }));
    }

    Ok(json!({
        "targets": build_targets(),
        "bindings": bindings,
    }))
}

/// 绑定流程的可注入依赖（生产走真实实现；单测注入假账号计数 / 假 wiring 写入，避免碰真实 home）。
// 各字段都是 trait 对象闭包，函数签名链式嵌套较深；这里局部放行 type_complexity，
// 拆成 type 别名或结构体装箱只会增加间接层，不改变可注入语义。
#[allow(clippy::type_complexity)]
struct BindingDeps {
    account_count: Box<dyn Fn(&gateway_namespace::NamespaceSpec) -> usize>,
    namespace_enabled: Box<dyn Fn(&str) -> bool>,
    ensure_namespace_enabled: Box<dyn Fn(&str) -> Result<(), String>>,
    gateway_endpoint: Box<dyn Fn() -> (String, String)>,
    wiring_apply: Box<dyn Fn(&str, &agent_wiring::WiringDesired) -> Result<Value, String>>,
    wiring_restore: Box<dyn Fn(&str) -> Result<Value, String>>,
    /// 供应商列表读取（生产走 [`fetch_providers`]；测试注入假供应商，避免碰真实配置）。
    fetch_providers: Box<dyn Fn() -> Result<Vec<Value>, String>>,
}

impl Default for BindingDeps {
    fn default() -> Self {
        Self {
            account_count: Box::new(gateway_namespace::account_count),
            namespace_enabled: Box::new(unified_namespace_enabled),
            ensure_namespace_enabled: Box::new(ensure_unified_namespace_enabled),
            gateway_endpoint: Box::new(unified_gateway_endpoint),
            wiring_apply: Box::new(|agent_id, desired| agent_wiring::apply_locked(agent_id, desired, None, true)),
            wiring_restore: Box::new(|agent_id| agent_wiring::restore_locked(agent_id, None, true)),
            fetch_providers: Box::new(fetch_providers),
        }
    }
}

/// `agent_bindings_apply`：校验 → 构造 WiringDesired → agent_wiring::apply → 台账 upsert。
pub fn apply(payload: Value) -> Result<Value, String> {
    let _guard = agent_wiring::WRITE_LOCK.lock().map_err(|_| "接入写锁不可用")?;
    apply_inner(payload, &ledger_path(), &BindingDeps::default())
}

/// 可注入台账路径与依赖的 apply 实现（测试用）。
fn apply_inner(payload: Value, ledger_path: &Path, deps: &BindingDeps) -> Result<Value, String> {
    let agent_id = required_str(&payload, "agentId")?;
    let provider_id = required_str(&payload, "providerId")?;
    let model_input = payload
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();

    // 1. agentId 必须是受支持的接入目标之一。
    if agent_wiring::spec_by_id(&agent_id).is_err() {
        return Err(unsupported_agent_error(&agent_id));
    }

    // 2. §13.2 平台订阅账号命名空间（wb-cn / trae-cn / …）：走统一网关转发，
    //    不读 providers.json 的 API Key 供应商，单独走平台绑定流程。
    if let Some(spec) = gateway_namespace::parse(&provider_id) {
        return apply_platform_binding(&payload, spec, &agent_id, ledger_path, deps);
    }

    // 3. 供应商必须存在（providers::list 契约：{ providers: [...] }）。
    let providers = (deps.fetch_providers)()?;
    let provider = find_provider(&providers, &provider_id).ok_or_else(|| {
        format!("供应商不存在或已被删除：{provider_id}，请先在「供应商」页添加")
    })?;
    let provider_name = provider
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(&provider_id)
        .to_string();
    let base_url_raw = provider
        .get("baseUrl")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let api_key = provider
        .get("apiKey")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let provider_models: Vec<String> = provider
        .get("models")
        .and_then(Value::as_array)
        .map(|array| {
            array
                .iter()
                .filter_map(|item| item.as_str().map(str::trim))
                .filter(|model| !model.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    // 3. 模型：传入值优先；为空回退供应商第一个模型；仍为空则明确报错。
    let model = if !model_input.is_empty() {
        model_input
    } else {
        provider_models
            .first()
            .cloned()
            .ok_or_else(|| "该供应商没有可用模型，请先刷新模型列表或手动输入模型名".to_string())?
    };

    // 4. baseUrl 归一化：按供应商 apiFormat 细分（anthropic / openai-chat / openai-responses）。
    let api_format = provider
        .get("apiFormat")
        .and_then(Value::as_str)
        .unwrap_or("openai-chat")
        .trim()
        .to_ascii_lowercase();
    let (base_url, root_url) = normalize_base_url_for(&base_url_raw, &api_format)?;
    // Codex 托管块的 wire_api：Responses API 供应商写 responses，其余写 chat。
    let wire_api = if api_format == "openai-responses" {
        "responses"
    } else {
        "chat"
    };

    // 5. 写入客户端配置托管块（复用 agent_wiring：备份 / 回读 / 回滚 / 运行守卫）。
    //    payload.models 的对象条目（可带 reasoningEfforts 等目录字段）按 id 关联到
    //    供应商在册模型；不在册的 payload 条目被过滤、不新增模型；纯字符串载荷行为不变。
    let payload_models = parse_payload_models(&payload);
    let payload_by_id: std::collections::HashMap<&str, &agent_wiring::WiringModel> =
        payload_models.iter().map(|model| (model.id.as_str(), model)).collect();
    let wiring_models: Vec<agent_wiring::WiringModel> = provider_models
        .iter()
        .map(|m| {
            let mut model = agent_wiring::WiringModel {
                id: m.clone(),
                name: m.clone(),
                context_window: None,
                max_tokens: None,
                input: Vec::new(),
                reasoning_efforts: None,
            };
            if let Some(extra) = payload_by_id.get(m.as_str()) {
                if !extra.name.is_empty() && extra.name != m.as_str() {
                    model.name = extra.name.clone();
                }
                model.context_window = extra.context_window;
                model.max_tokens = extra.max_tokens;
                if !extra.input.is_empty() {
                    model.input = extra.input.clone();
                }
                model.reasoning_efforts = extra.reasoning_efforts.clone();
            }
            model
        })
        .collect();
    let desired = agent_wiring::WiringDesired {
        base_url,
        root_url,
        key: api_key,
        model: model.clone(),
        wire_api: wire_api.to_string(),
        models: wiring_models,
    };
    (deps.wiring_apply)(&agent_id, &desired)
        .map_err(|error| format!("写入 Agent 配置失败：{error}"))?;

    // 6. 台账 upsert 并落盘。
    let record = BindingRecord {
        agent_id: agent_id.clone(),
        provider_id: provider_id.clone(),
        provider_name: provider_name.clone(),
        model: model.clone(),
        applied_at: now_millis(),
        status: "applied".to_string(),
        kind: Some("api".to_string()),
        namespace: None,
        model_id: None,
        key_id: None,
        gateway_base_url: None,
        // apply 只由用户显式「保存」触发：来源恒为 manual，旧 auto 清理不会误删。
        origin: Some("manual".to_string()),
    };
    let saved = upsert_record_at(ledger_path, record)?;

    Ok(json!({
        "ok": true,
        "message": format!("已将 {provider_name} / {model} 绑定到 {agent_id}"),
        "binding": {
            "agentId": saved.agent_id,
            "providerId": saved.provider_id,
            "providerName": saved.provider_name,
            "model": saved.model,
            "appliedAt": saved.applied_at,
            "status": saved.status,
        },
    }))
}

/// §13.2 平台订阅账号绑定：校验账号可用性 → 自动启用命名空间 → 构造指向统一网关的
/// WiringDesired（model = `ns/<model>`，Key 由前端创建专用 Key 后随 payload 传入）→
/// 写 Agent 托管块 → upsert 台账（kind=platform）。
#[allow(clippy::too_many_arguments)]
fn apply_platform_binding(
    payload: &Value,
    spec: &gateway_namespace::NamespaceSpec,
    agent_id: &str,
    ledger_path: &Path,
    deps: &BindingDeps,
) -> Result<Value, String> {
    let namespace = spec.id;
    // 归一化模型名：前端目录是裸名（`ns/<bare>` 已在宿主层去前缀），但用户可能手输
    // 带 `ns/` 前缀的完整 id；这里剥掉**当前命名空间**前缀，避免 compose 拼出双前缀。
    // 其它命名空间前缀保留原样，交由下方在册校验拒绝（目录为裸名）。
    let model_input = {
        let raw = payload
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let split = gateway_namespace::split(&raw);
        if split
            .spec
            .as_ref()
            .is_some_and(|matched| matched.id == namespace)
        {
            split.bare.to_string()
        } else {
            raw
        }
    };

    // 1. 账号可用性：account_count == 0 → provider_platform_unavailable（规格 §13.2 文案）。
    let account_count = (deps.account_count)(spec);
    if account_count == 0 {
        return Err(providers::coded_error(
            providers::CODE_PLATFORM_UNAVAILABLE,
            "该平台暂无可用账号，请先到账号页登录",
        ));
    }

    // 2. 模型非空；若调用方带了实时模型目录（payload.models），做在册校验。
    if model_input.is_empty() {
        return Err(providers::coded_error(
            "agent_binding_model_not_in_provider",
            "请选择要绑定的平台模型",
        ));
    }
    // payload.models 支持字符串或对象（对象取 id）；在册校验仍按 id 精确匹配。
    let payload_models = parse_payload_models(payload);
    if !payload_models.is_empty() {
        let listed: Vec<String> = payload_models.iter().map(|model| model.id.clone()).collect();
        if !listed.iter().any(|model| model == &model_input) {
            return Err(providers::coded_error(
                "agent_binding_model_not_in_provider",
                format!("模型 {model_input} 不在该平台当前可用模型目录中"),
            ));
        }
    }

    // 3. 命名空间未启用则自动追加到 gateway_unified.json（规格 §13.2）。
    if !(deps.namespace_enabled)(namespace) {
        (deps.ensure_namespace_enabled)(namespace)?;
    }

    // 4. 网关端点：payload.gatewayBaseUrl 优先（前端从统一网关配置取），否则读本机配置。
    let (base_url, root_url) = match payload
        .get("gatewayBaseUrl")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(raw) => normalize_base_url_for(raw, "openai-chat")?,
        None => (deps.gateway_endpoint)(),
    };

    // 5. 专用 Key：统一网关强制 Bearer 鉴权；前端先 create_unified_api_key
    //    （namespaces=[ns]、client=agentId、models=[model]）拿到明文后随 payload.apiKey 传入。
    //    core 不持有 Key 明文存储（统一 Key 台账只存 sha256）。
    let api_key = payload
        .get("apiKey")
        .or_else(|| payload.get("key"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if api_key.is_empty() {
        return Err(providers::coded_error(
            "agent_binding_key_required",
            "平台订阅账号绑定需要统一网关专用 Key（请先在「统一网关 → 密钥」创建并授权该命名空间）",
        ));
    }
    let key_id = payload
        .get("keyId")
        .and_then(Value::as_str)
        .map(str::to_string);

    // 6. wiring model 统一为 `ns/<model>`（relay 按命名空间前缀路由到对应账号池）。
    let model_id = gateway_namespace::compose(namespace, &model_input);
    // payload.models（字符串或对象）填充多模型清单：对象携带的 reasoningEfforts 等
    // 字段原样保留，id 统一补命名空间前缀；缺省（无 models）保持空 Vec，由 dsh 回退单 model。
    let wiring_models: Vec<agent_wiring::WiringModel> = payload_models
        .iter()
        .map(|model| {
            let mut wired = model.clone();
            wired.id = platform_full_model_id(namespace, &model.id);
            wired.name = wired.id.clone();
            wired
        })
        .collect();
    let desired = agent_wiring::WiringDesired {
        base_url: base_url.clone(),
        root_url,
        key: api_key,
        model: model_id.clone(),
        wire_api: "chat".to_string(),
        models: wiring_models,
    };
    (deps.wiring_apply)(agent_id, &desired)
        .map_err(|error| format!("写入 Agent 配置失败：{error}"))?;

    // 7. 台账 upsert。
    let provider_name = providers::platform_display_name(namespace);
    let record = BindingRecord {
        agent_id: agent_id.to_string(),
        provider_id: namespace.to_string(),
        provider_name: provider_name.clone(),
        model: model_id.clone(),
        applied_at: now_millis(),
        status: "applied".to_string(),
        kind: Some("platform".to_string()),
        namespace: Some(namespace.to_string()),
        model_id: Some(model_id.clone()),
        key_id: key_id.clone(),
        gateway_base_url: Some(base_url.clone()),
        // 平台绑定同样只由用户显式保存触发：来源恒为 manual。
        origin: Some("manual".to_string()),
    };
    let saved = upsert_record_at(ledger_path, record)?;

    Ok(json!({
        "ok": true,
        "message": format!("已将 {provider_name} / {model_id} 绑定到 {agent_id}"),
        "binding": {
            "agentId": saved.agent_id,
            "providerId": saved.provider_id,
            "providerName": saved.provider_name,
            "model": saved.model,
            "appliedAt": saved.applied_at,
            "status": saved.status,
            "kind": "platform",
            "namespace": saved.namespace,
            "modelId": saved.model_id,
            "keyId": saved.key_id,
            "gatewayBaseUrl": saved.gateway_base_url,
        },
    }))
}

// ---------------------------------------------------------------------------
// 统一网关配置（gateway_unified.json）只读 / 自动启用 helper
// ---------------------------------------------------------------------------

fn unified_gateway_config_path() -> PathBuf {
    config::store_dir().join("gateway_unified.json")
}

fn load_unified_gateway_config() -> Value {
    state_store::load_json_or_default::<Value>(unified_gateway_config_path())
}

/// 统一网关本机端点 `(base_url 含 /v1, root_url 不含 /v1)`；缺失回落 127.0.0.1:57892。
fn unified_gateway_endpoint() -> (String, String) {
    let cfg = load_unified_gateway_config();
    let bind = cfg
        .get("bind_addr")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("127.0.0.1");
    let port = cfg
        .get("port")
        .and_then(Value::as_u64)
        .filter(|port| (1..=65535).contains(port))
        .unwrap_or(57892);
    let root = format!("http://{bind}:{port}");
    (format!("{root}/v1"), root)
}

/// 命名空间是否已在统一网关配置 `namespaces` 中启用。
fn unified_namespace_enabled(id: &str) -> bool {
    let cfg = load_unified_gateway_config();
    cfg.get("namespaces")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .any(|ns| ns == id)
        })
        .unwrap_or(false)
}

/// 自动把命名空间追加进 `gateway_unified.json` 的 `namespaces`（保留其它字段，原子写）。
fn ensure_unified_namespace_enabled(id: &str) -> Result<(), String> {
    let path = unified_gateway_config_path();
    let mut cfg = load_unified_gateway_config();
    let exists = cfg
        .get("namespaces")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).any(|ns| ns == id))
        .unwrap_or(false);
    if !exists {
        match cfg.get_mut("namespaces") {
            Some(Value::Array(items)) => items.push(Value::String(id.to_string())),
            _ => {
                cfg["namespaces"] = json!([id]);
            }
        }
        let text = serde_json::to_string_pretty(&cfg)
            .map_err(|error| format!("序列化统一网关配置失败：{error}"))?;
        config::atomic_write(&path, &text)
            .map_err(|error| format!("写入统一网关配置失败：{error}"))?;
    }
    Ok(())
}

/// `agent_bindings_unbind`：还原客户端配置 + 删台账记录（幂等）。
pub fn unbind(payload: Value) -> Result<Value, String> {
    let _guard = agent_wiring::WRITE_LOCK.lock().map_err(|_| "接入写锁不可用")?;
    unbind_inner(payload, &ledger_path(), &BindingDeps::default())
}

/// 可注入台账路径与依赖的 unbind 实现（测试用）。
fn unbind_inner(payload: Value, ledger_path: &Path, deps: &BindingDeps) -> Result<Value, String> {
    let agent_id = required_str(&payload, "agentId")?;
    if agent_wiring::spec_by_id(&agent_id).is_err() {
        return Err(unsupported_agent_error(&agent_id));
    }

    let ledger = load_ledger_at(ledger_path);
    let record = ledger.bindings.iter().find(|record| record.agent_id == agent_id)
        .ok_or("没有对应的 Agent 绑定记录，已保留客户端配置")?;
    let restore_message = match (deps.wiring_restore)(&agent_id) {
        Ok(report) if report["restored"] == true => report
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| "已还原 Agent 配置".to_string()),
        Ok(_) => return Err("未确认配置还原成功，已保留绑定记录".into()),
        Err(error) => {
            // 解析失败 / 写入失败等：保留台账，避免丢失漂移追踪，交给用户处理后重试。
            return Err(format!("解除绑定失败，Agent 配置未还原：{error}"));
        }
    };

    // 解绑前取出 platform 专用 Key id，供前端决定是否吊销（core 不直接删 Key 台账）。
    let key_id = record.key_id.clone();

    let removed = remove_record_at(ledger_path, &agent_id)?;
    let message = if removed {
        format!("已解除 {agent_id} 的绑定并还原配置：{restore_message}")
    } else {
        format!("{agent_id} 没有绑定记录；{restore_message}")
    };
    Ok(json!({ "ok": true, "message": message, "keyId": key_id }))
}

/// `agent_bindings_verify`：校验指定 agentId，或全部已绑定目标。
///
/// `ok` 口径：所有结果均为 `applied`（agent_wiring wired）才为 `true`；
/// `drift / missing / error` 均为 `false`。未指定 agentId 且没有台账绑定时
/// `results` 为空，`ok = true`（没有需要校验的对象）。
pub fn verify(payload: Value) -> Result<Value, String> {
    let explicit_agent = payload
        .get("agentId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);

    let ledger = load_ledger_at(&ledger_path());
    let targets: Vec<String> = match explicit_agent {
        Some(agent_id) => {
            if agent_wiring::spec_by_id(&agent_id).is_err() {
                return Err(unsupported_agent_error(&agent_id));
            }
            vec![agent_id]
        }
        None => ledger
            .bindings
            .iter()
            .map(|record| record.agent_id.clone())
            .collect(),
    };

    let mut results = Vec::with_capacity(targets.len());
    let mut all_applied = true;
    for agent_id in targets {
        let (status, detail) = match verify_binding(&agent_id) {
            Ok(report) => {
                let raw = report
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("error");
                let mapped = map_verify_status(raw).to_string();
                let detail = match raw {
                    "wired" => Some("托管块存在且回读指纹一致".to_string()),
                    "drifted" => {
                        drift_detail(&report).or_else(|| Some("配置与写入时不一致".to_string()))
                    }
                    "not-wired" => Some("未检测到托管块，可能已被手动移除或还原".to_string()),
                    "parse-failed" => Some("Agent 配置文件解析失败，请检查文件格式".to_string()),
                    _ => Some(format!("校验状态：{raw}")),
                };
                (mapped, detail)
            }
            Err(error) => ("error".to_string(), Some(format!("校验执行失败：{error}"))),
        };
        if status != "applied" {
            all_applied = false;
        }
        let mut item = serde_json::Map::new();
        item.insert("agentId".to_string(), Value::String(agent_id));
        item.insert("status".to_string(), Value::String(status));
        if let Some(detail) = detail {
            item.insert("detail".to_string(), Value::String(detail));
        }
        results.push(Value::Object(item));
    }

    Ok(json!({ "ok": all_applied, "results": results }))
}

// ---------------------------------------------------------------------------
// 单测：台账 upsert / 删除序列化、baseUrl 归一化、非法 agentId 拒绝、
// provider lookup、状态映射等；台账用临时目录，不碰真实 home。
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "buddy-agent-bindings-test-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_record(agent_id: &str, model: &str) -> BindingRecord {
        BindingRecord {
            agent_id: agent_id.to_string(),
            provider_id: "p1".to_string(),
            provider_name: "DeepSeek".to_string(),
            model: model.to_string(),
            applied_at: 1_700_000_000_000,
            status: "applied".to_string(),
            kind: Some("api".to_string()),
            namespace: None,
            model_id: None,
            key_id: None,
            gateway_base_url: None,
            origin: Some("manual".to_string()),
        }
    }

    /// 构造一条旧台账记录（无 origin 字段，模拟 D5 之前落盘的数据）。
    fn legacy_record(agent_id: &str, provider_id: &str, model: &str) -> BindingRecord {
        BindingRecord {
            agent_id: agent_id.to_string(),
            provider_id: provider_id.to_string(),
            provider_name: provider_id.to_string(),
            model: model.to_string(),
            applied_at: 1_700_000_000_000,
            status: "applied".to_string(),
            kind: Some("api".to_string()),
            namespace: None,
            model_id: None,
            key_id: None,
            gateway_base_url: None,
            origin: None,
        }
    }

    /// 测试用依赖：默认全部走假实现，避免碰真实 home / 真实 agent 配置。
    fn test_deps() -> BindingDeps {
        BindingDeps {
            account_count: Box::new(|_| 2),
            namespace_enabled: Box::new(|_| true),
            ensure_namespace_enabled: Box::new(|_| Ok(())),
            gateway_endpoint: Box::new(|| ("http://127.0.0.1:57892/v1".to_string(), "http://127.0.0.1:57892".to_string())),
            wiring_apply: Box::new(|_, _| Ok(json!({ "ok": true }))),
            wiring_restore: Box::new(|_| Ok(json!({ "restored": true, "message": "restored" }))),
            fetch_providers: Box::new(|| Ok(Vec::new())),
        }
    }

    #[test]
    fn normalize_base_url_variants() {
        let (base, root) = normalize_base_url("https://api.deepseek.com/v1").unwrap();
        assert_eq!(base, "https://api.deepseek.com/v1");
        assert_eq!(root, "https://api.deepseek.com");

        let (base, root) = normalize_base_url("https://api.deepseek.com/v1/").unwrap();
        assert_eq!(base, "https://api.deepseek.com/v1");
        assert_eq!(root, "https://api.deepseek.com");

        let (base, root) = normalize_base_url("https://api.deepseek.com").unwrap();
        assert_eq!(base, "https://api.deepseek.com/v1");
        assert_eq!(root, "https://api.deepseek.com");

        let (base, root) = normalize_base_url("http://127.0.0.1:11434/v1").unwrap();
        assert_eq!(base, "http://127.0.0.1:11434/v1");
        assert_eq!(root, "http://127.0.0.1:11434");

        assert!(normalize_base_url("   ").is_err());
        assert!(normalize_base_url("https://").is_err());
    }

    #[test]
    fn normalize_base_url_respects_api_format() {
        // openai-chat：已带版本路径（不只是 /v1）原样保留，不重复拼 /v1。
        let (base, root) = normalize_base_url_for("https://open.bigmodel.cn/api/paas/v4", "openai-chat").unwrap();
        assert_eq!(base, "https://open.bigmodel.cn/api/paas/v4");
        assert_eq!(root, "https://open.bigmodel.cn/api/paas/v4");
        let (base, root) =
            normalize_base_url_for("https://dashscope.aliyuncs.com/compatible-mode/v1", "openai-chat").unwrap();
        assert_eq!(base, "https://dashscope.aliyuncs.com/compatible-mode/v1");
        assert_eq!(root, "https://dashscope.aliyuncs.com/compatible-mode");
        // openai-chat 裸主机补 /v1。
        let (base, root) = normalize_base_url_for("https://api.deepseek.com/", "openai-chat").unwrap();
        assert_eq!(base, "https://api.deepseek.com/v1");
        assert_eq!(root, "https://api.deepseek.com");

        // openai-responses：与 openai-chat 同口径（含 /v1 保留，裸主机补 /v1）。
        let (base, root) = normalize_base_url_for("https://api.openai.com/v1", "openai-responses").unwrap();
        assert_eq!(base, "https://api.openai.com/v1");
        assert_eq!(root, "https://api.openai.com");
        let (base, _) = normalize_base_url_for("https://api.openai.com", "openai-responses").unwrap();
        assert_eq!(base, "https://api.openai.com/v1");

        // anthropic：不补 /v1，root 直接给 ANTHROPIC_BASE_URL。
        let (base, root) = normalize_base_url_for("https://api.anthropic.com", "anthropic").unwrap();
        assert_eq!(root, "https://api.anthropic.com");
        assert_eq!(base, "https://api.anthropic.com/v1");
        let (base, root) =
            normalize_base_url_for("https://open.bigmodel.cn/api/anthropic/", "anthropic").unwrap();
        assert_eq!(root, "https://open.bigmodel.cn/api/anthropic");
        assert_eq!(base, "https://open.bigmodel.cn/api/anthropic/v1");
        // anthropic 厂商若填了带 /v1 的地址：root 剥掉 /v1，base 保留原样。
        let (base, root) = normalize_base_url_for("https://api.anthropic.com/v1", "anthropic").unwrap();
        assert_eq!(root, "https://api.anthropic.com");
        assert_eq!(base, "https://api.anthropic.com/v1");
        // URL 带 query 时去除 query。
        let (base, _) = normalize_base_url_for("https://api.deepseek.com/v1?foo=1", "openai-chat").unwrap();
        assert_eq!(base, "https://api.deepseek.com/v1");
    }

    #[test]
    fn ledger_upsert_replace_and_remove() {
        let path = temp_dir("upsert").join(LEDGER_FILE);

        upsert_record_at(&path, sample_record("claude-code", "deepseek-chat")).unwrap();
        let ledger = load_ledger_at(&path);
        assert_eq!(ledger.bindings.len(), 1);
        assert_eq!(ledger.bindings[0].agent_id, "claude-code");
        assert_eq!(ledger.bindings[0].provider_name, "DeepSeek");

        // 同 agentId 再次 upsert 是覆盖而不是追加。
        let mut updated = sample_record("claude-code", "deepseek-reasoner");
        updated.applied_at = 1_700_000_001_000;
        upsert_record_at(&path, updated).unwrap();
        let ledger = load_ledger_at(&path);
        assert_eq!(ledger.bindings.len(), 1);
        assert_eq!(ledger.bindings[0].model, "deepseek-reasoner");
        assert_eq!(ledger.bindings[0].applied_at, 1_700_000_001_000);

        // 第二个 agent 追加。
        upsert_record_at(&path, sample_record("codex", "gpt-4o")).unwrap();
        assert_eq!(load_ledger_at(&path).bindings.len(), 2);

        // 删除存在的记录返回 true；重复删除 / 不存在返回 false 且不报错。
        assert!(remove_record_at(&path, "claude-code").unwrap());
        assert!(!remove_record_at(&path, "claude-code").unwrap());
        let ledger = load_ledger_at(&path);
        assert_eq!(ledger.bindings.len(), 1);
        assert_eq!(ledger.bindings[0].agent_id, "codex");
    }

    #[test]
    fn ledger_missing_and_corrupt_fallback() {
        let dir = temp_dir("corrupt");
        let path = dir.join(LEDGER_FILE);

        // 文件缺失：空台账。
        assert!(load_ledger_at(&path).bindings.is_empty());

        // 损坏 JSON：不 panic，按空台账处理。
        fs::write(&path, "{ this is not json").unwrap();
        let ledger = load_ledger_at(&path);
        assert!(ledger.bindings.is_empty());

        // 空文件同样兜底。
        fs::write(&path, "   ").unwrap();
        assert!(load_ledger_at(&path).bindings.is_empty());
    }

    #[test]
    fn ledger_serialization_uses_camel_case() {
        let value = serde_json::to_value(sample_record("codex", "m")).unwrap();
        assert_eq!(value["agentId"], "codex");
        assert_eq!(value["providerId"], "p1");
        assert_eq!(value["providerName"], "DeepSeek");
        assert_eq!(value["appliedAt"], 1_700_000_000_000_i64);
        assert_eq!(value["status"], "applied");
        assert_eq!(value["origin"], "manual");
    }

    // ---- 旧自动默认数据迁移 / 清理（D5） ----------------------------------

    #[test]
    fn cleanup_removes_marked_auto_keeps_manual_and_unknown_origin() {
        let dir = temp_dir("cleanup-marker");
        let path = dir.join(LEDGER_FILE);
        let mut ledger = Ledger::default();
        let mut auto = sample_record("a1", "m");
        auto.origin = Some("auto".to_string());
        let manual = sample_record("a2", "m");
        let mut unknown = sample_record("a3", "m");
        unknown.origin = Some("future".to_string());
        ledger.bindings = vec![auto, manual, unknown];
        save_ledger_at(&path, &ledger).unwrap();

        let mut loaded = load_ledger_at(&path);
        let removed = cleanup_ledger_at(&path, &mut loaded).unwrap();
        assert_eq!(removed.len(), 1, "origin=auto 必须被清理");
        assert_eq!(removed[0].agent_id, "a1");

        let after = load_ledger_at(&path);
        assert_eq!(after.bindings.len(), 2);
        assert!(after.bindings.iter().any(|r| r.agent_id == "a2"), "manual 必须保留");
        assert!(after.bindings.iter().any(|r| r.agent_id == "a3"), "未知 origin fail-safe 保留");
    }

    #[test]
    fn cleanup_removes_legacy_demo_seed_fingerprint_without_origin() {
        let dir = temp_dir("cleanup-legacy");
        let path = dir.join(LEDGER_FILE);
        let ledger = Ledger {
            bindings: vec![
                legacy_record("claude-code", "prov_demo_anthropic", "claude-sonnet-4-5"),
                legacy_record("codex", "prov_demo_openai", "gpt-5"),
                legacy_record("opencode", "prov_demo_deepseek", "deepseek-chat"),
                legacy_record("dsh", "prov_demo_siliconflow", "deepseek-ai/DeepSeek-V3.2"),
            ],
            ..Ledger::default()
        };
        save_ledger_at(&path, &ledger).unwrap();

        let mut loaded = load_ledger_at(&path);
        let removed = cleanup_ledger_at(&path, &mut loaded).unwrap();
        assert_eq!(removed.len(), 4, "四条旧 demo 种子指纹应全部识别");
        assert!(load_ledger_at(&path).bindings.is_empty());
    }

    #[test]
    fn cleanup_keeps_near_miss_legacy_and_explicit_manual_fingerprint() {
        let dir = temp_dir("cleanup-keep");
        let path = dir.join(LEDGER_FILE);
        let mut ledger = Ledger::default();
        // 同 agent/provider 但模型不同：证据不足，保留。
        ledger.bindings.push(legacy_record(
            "claude-code",
            "prov_demo_anthropic",
            "claude-opus-4-6",
        ));
        // 完全命中指纹但显式 manual：用户显式绑定，绝不误删。
        let mut explicit = legacy_record("codex", "prov_demo_openai", "gpt-5");
        explicit.origin = Some("manual".to_string());
        ledger.bindings.push(explicit);
        // 无 origin 且非指纹的普通旧记录：fail-safe 保留。
        ledger.bindings.push(legacy_record("kimi", "p1", "kimi-model"));
        save_ledger_at(&path, &ledger).unwrap();

        let mut loaded = load_ledger_at(&path);
        let removed = cleanup_ledger_at(&path, &mut loaded).unwrap();
        assert!(removed.is_empty(), "近似命中 / 显式 manual / 普通旧记录都不得清理");
        assert_eq!(load_ledger_at(&path).bindings.len(), 3);
    }

    #[test]
    fn cleanup_is_idempotent_and_does_not_rewrite_when_nothing_removed() {
        let dir = temp_dir("cleanup-idem");
        let path = dir.join(LEDGER_FILE);
        let mut ledger = Ledger::default();
        let mut auto = sample_record("a1", "m");
        auto.origin = Some("auto".to_string());
        ledger.bindings = vec![auto, sample_record("a2", "m")];
        save_ledger_at(&path, &ledger).unwrap();

        let mut first = load_ledger_at(&path);
        let removed = cleanup_ledger_at(&path, &mut first).unwrap();
        assert_eq!(removed.len(), 1);
        let text_after_first = fs::read_to_string(&path).unwrap();

        // 第二次清理：无删除、不写盘，内容逐字不变。
        let mut second = load_ledger_at(&path);
        let removed_again = cleanup_ledger_at(&path, &mut second).unwrap();
        assert!(removed_again.is_empty());
        let text_after_second = fs::read_to_string(&path).unwrap();
        assert_eq!(text_after_first, text_after_second);
        assert_eq!(load_ledger_at(&path).bindings.len(), 1);
    }

    #[test]
    fn apply_writes_manual_origin() {
        let dir = temp_dir("apply-origin");
        let path = dir.join(LEDGER_FILE);
        let deps = BindingDeps {
            fetch_providers: Box::new(|| {
                Ok(vec![json!({
                    "id": "p1",
                    "name": "DeepSeek",
                    "baseUrl": "https://api.deepseek.com/v1",
                    "apiKey": "sk-test",
                    "apiFormat": "openai-chat",
                    "models": ["m1"],
                })])
            }),
            ..test_deps()
        };

        apply_inner(
            json!({ "agentId": "claude-code", "providerId": "p1", "model": "m1" }),
            &path,
            &deps,
        )
        .expect("显式保存应成功");

        let ledger = load_ledger_at(&path);
        assert_eq!(ledger.bindings.len(), 1);
        assert_eq!(
            ledger.bindings[0].origin.as_deref(),
            Some("manual"),
            "apply 显式保存必须写 manual"
        );
    }

    #[test]
    fn reject_unknown_agent_id() {
        let error = apply(json!({ "agentId": "not-a-real-agent", "providerId": "p1", "model": "m" }))
            .expect_err("未知 agentId 必须报错");
        assert!(error.contains("不支持的 Agent"), "实际错误：{error}");
    }

    #[test]
    fn apply_missing_provider_errors_before_any_write() {
        // providers::list 在测试环境（无供应商配置）返回空列表；
        // 即使并行 agent 实现后，这个不存在的 id 也必然查不到。
        let error = apply(json!({
            "agentId": "claude-code",
            "providerId": "provider-does-not-exist",
            "model": "m"
        }))
        .expect_err("不存在的 provider 必须报错");
        assert!(error.contains("供应商不存在"), "实际错误：{error}");
    }

    #[test]
    fn unbind_rejects_unknown_agent_id() {
        let error = unbind(json!({ "agentId": "nope" })).expect_err("未知 agentId 必须报错");
        assert!(error.contains("不支持的 Agent"));
    }

    #[test]
    fn provider_lookup_and_name_fallback() {
        let providers = vec![json!({ "id": "p1", "name": "DeepSeek" })];
        assert_eq!(find_provider(&providers, "p1").unwrap()["name"], "DeepSeek");
        assert!(find_provider(&providers, "missing").is_none());

        assert_eq!(provider_display_name(&providers, "p1", "旧名"), "DeepSeek");
        // 供应商已删除：回退台账名，再回退 providerId。
        assert_eq!(provider_display_name(&providers, "p2", "旧供应商"), "旧供应商");
        assert_eq!(provider_display_name(&providers, "p3", ""), "p3");
    }

    #[test]
    fn map_verify_status_covers_vocabulary() {
        assert_eq!(map_verify_status("wired"), "applied");
        assert_eq!(map_verify_status("drifted"), "drift");
        assert_eq!(map_verify_status("not-wired"), "missing");
        assert_eq!(map_verify_status("parse-failed"), "error");
        assert_eq!(map_verify_status("unknown-future-status"), "error");
    }

    #[test]
    fn verify_rejects_unknown_agent_id() {
        let error = verify(json!({ "agentId": "nope" })).expect_err("未知 agentId 必须报错");
        assert!(error.contains("不支持的 Agent"));
    }

    // ---- §13.2 平台订阅账号绑定 -------------------------------------------

    #[test]
    fn platform_apply_unavailable_returns_code_before_wiring() {
        let dir = temp_dir("platform-unavailable");
        let path = dir.join(LEDGER_FILE);
        let wired = std::rc::Rc::new(std::cell::Cell::new(false));
        let wired_in = wired.clone();
        let deps = BindingDeps {
            account_count: Box::new(|_| 0),
            wiring_apply: Box::new(move |_, _| {
                wired_in.set(true);
                Ok(json!({}))
            }),
            ..test_deps()
        };

        let error = apply_inner(
            json!({
                "agentId": "claude-code",
                "providerId": "wb-cn",
                "model": "deepseek-x",
                "apiKey": "sk-uni-test",
            }),
            &path,
            &deps,
        )
        .expect_err("零账号平台必须报 provider_platform_unavailable");
        let (code, message) = providers::split_coded_error(&error).expect("应带稳定码前缀");
        assert_eq!(code, providers::CODE_PLATFORM_UNAVAILABLE);
        assert!(message.contains("该平台暂无可用账号"), "实际文案：{message}");
        assert!(!wired.get(), "可用性校验失败时不得写 agent 配置");
        assert!(load_ledger_at(&path).bindings.is_empty(), "失败不得写台账");
    }

    #[test]
    fn platform_apply_success_writes_wiring_and_ledger() {
        let dir = temp_dir("platform-success");
        let path = dir.join(LEDGER_FILE);
        let captured = std::rc::Rc::new(std::cell::RefCell::new(None::<agent_wiring::WiringDesired>));
        let captured_in = captured.clone();
        let deps = BindingDeps {
            wiring_apply: Box::new(move |agent_id, desired| {
                assert_eq!(agent_id, "claude-code");
                *captured_in.borrow_mut() = Some(desired.clone());
                Ok(json!({ "ok": true }))
            }),
            ..test_deps()
        };

        let result = apply_inner(
            json!({
                "agentId": "claude-code",
                "providerId": "wb-cn",
                "model": "deepseek-x",
                "apiKey": "sk-uni-test",
                "keyId": "key-1",
                "gatewayBaseUrl": "http://127.0.0.1:57892/v1",
                "models": ["deepseek-x", "other-model"],
            }),
            &path,
            &deps,
        )
        .expect("可用平台 + 合法模型应绑定成功");

        // wiring 期望：model 带命名空间前缀，base_url 指向统一网关，Key 透传。
        let desired = captured.borrow().clone().expect("wiring_apply 应被调用");
        assert_eq!(desired.model, "wb-cn/deepseek-x");
        assert_eq!(desired.base_url, "http://127.0.0.1:57892/v1");
        assert_eq!(desired.root_url, "http://127.0.0.1:57892");
        assert_eq!(desired.key, "sk-uni-test");
        assert_eq!(desired.wire_api, "chat");

        // 字符串 models 也填充进 WiringDesired（id 补命名空间前缀），不再是空 Vec。
        assert_eq!(desired.models.len(), 2);
        assert_eq!(desired.models[0].id, "wb-cn/deepseek-x");
        assert_eq!(desired.models[1].id, "wb-cn/other-model");
        assert!(desired.models[0].reasoning_efforts.is_none());

        // 台账落盘且带 platform 元数据。
        let ledger = load_ledger_at(&path);
        assert_eq!(ledger.bindings.len(), 1);
        let record = &ledger.bindings[0];
        assert_eq!(record.kind.as_deref(), Some("platform"));
        assert_eq!(record.namespace.as_deref(), Some("wb-cn"));
        assert_eq!(record.model, "wb-cn/deepseek-x");
        assert_eq!(record.model_id.as_deref(), Some("wb-cn/deepseek-x"));
        assert_eq!(record.key_id.as_deref(), Some("key-1"));
        assert_eq!(record.gateway_base_url.as_deref(), Some("http://127.0.0.1:57892/v1"));
        assert_eq!(record.origin.as_deref(), Some("manual"), "平台绑定显式保存也必须写 manual");

        // 返回体带 platform 字段。
        assert_eq!(result["binding"]["kind"], "platform");
        assert_eq!(result["binding"]["modelId"], "wb-cn/deepseek-x");
        assert_eq!(result["binding"]["keyId"], "key-1");
    }

    #[test]
    fn platform_apply_rejects_model_not_in_catalog() {
        let dir = temp_dir("platform-model");
        let path = dir.join(LEDGER_FILE);
        let deps = test_deps();
        let error = apply_inner(
            json!({
                "agentId": "codex",
                "providerId": "trae-cn",
                "model": "ghost-model",
                "apiKey": "sk-uni-test",
                "models": ["real-a", "real-b"],
            }),
            &path,
            &deps,
        )
        .expect_err("不在实时目录里的模型必须被拒");
        let (code, _) = providers::split_coded_error(&error).expect("应带码");
        assert_eq!(code, "agent_binding_model_not_in_provider");
    }

    #[test]
    fn provider_apply_merges_payload_object_reasoning_efforts() {
        let dir = temp_dir("provider-reasoning");
        let path = dir.join(LEDGER_FILE);
        let captured = std::rc::Rc::new(std::cell::RefCell::new(None::<agent_wiring::WiringDesired>));
        let captured_in = captured.clone();
        let deps = BindingDeps {
            fetch_providers: Box::new(|| {
                Ok(vec![json!({
                    "id": "p1",
                    "name": "DeepSeek",
                    "baseUrl": "https://api.deepseek.com/v1",
                    "apiKey": "sk-test",
                    "apiFormat": "openai-chat",
                    "models": ["m1", "m2"],
                })])
            }),
            wiring_apply: Box::new(move |agent_id, desired| {
                assert_eq!(agent_id, "claude-code");
                *captured_in.borrow_mut() = Some(desired.clone());
                Ok(json!({ "ok": true }))
            }),
            ..test_deps()
        };

        apply_inner(
            json!({
                "agentId": "claude-code",
                "providerId": "p1",
                "model": "m1",
                "models": [
                    { "id": "m1", "reasoningEfforts": { "low": "low" }, "contextWindow": 128000 },
                    "m2",
                    { "id": "ghost", "reasoningEfforts": { "high": "high" } }
                ]
            }),
            &path,
            &deps,
        )
        .expect("在册供应商 + 合法模型应绑定成功");

        let desired = captured.borrow().clone().expect("wiring_apply 应被调用");
        // 供应商在册模型为骨干：ghost 不在册被过滤，顺序保持 provider 目录顺序。
        assert_eq!(desired.models.len(), 2);
        assert_eq!(desired.models[0].id, "m1");
        assert_eq!(
            desired.models[0].reasoning_efforts,
            Some(json!({ "low": "low" }))
        );
        assert_eq!(desired.models[0].context_window, Some(128000));
        assert_eq!(desired.models[1].id, "m2");
        assert!(desired.models[1].reasoning_efforts.is_none());
        // 台账落盘。
        assert_eq!(load_ledger_at(&path).bindings.len(), 1);
    }

    #[test]
    fn provider_apply_string_models_remain_id_only() {
        let dir = temp_dir("provider-strings");
        let path = dir.join(LEDGER_FILE);
        let captured = std::rc::Rc::new(std::cell::RefCell::new(None::<agent_wiring::WiringDesired>));
        let captured_in = captured.clone();
        let deps = BindingDeps {
            fetch_providers: Box::new(|| {
                Ok(vec![json!({
                    "id": "p1",
                    "name": "DeepSeek",
                    "baseUrl": "https://api.deepseek.com/v1",
                    "apiKey": "sk-test",
                    "apiFormat": "openai-chat",
                    "models": ["m1", "m2"],
                })])
            }),
            wiring_apply: Box::new(move |_, desired| {
                *captured_in.borrow_mut() = Some(desired.clone());
                Ok(json!({ "ok": true }))
            }),
            ..test_deps()
        };

        apply_inner(
            json!({
                "agentId": "claude-code",
                "providerId": "p1",
                "model": "m1",
                "models": ["m1", "m2"]
            }),
            &path,
            &deps,
        )
        .expect("纯字符串 models 行为不变");

        let desired = captured.borrow().clone().unwrap();
        assert_eq!(desired.models.len(), 2);
        assert!(desired
            .models
            .iter()
            .all(|model| model.reasoning_efforts.is_none()));
        assert_eq!(desired.models[0].name, "m1");
    }

    #[test]
    fn platform_apply_object_models_fill_wiring_with_efforts() {
        let dir = temp_dir("platform-object-models");
        let path = dir.join(LEDGER_FILE);
        let captured = std::rc::Rc::new(std::cell::RefCell::new(None::<agent_wiring::WiringDesired>));
        let captured_in = captured.clone();
        let deps = BindingDeps {
            wiring_apply: Box::new(move |agent_id, desired| {
                assert_eq!(agent_id, "claude-code");
                *captured_in.borrow_mut() = Some(desired.clone());
                Ok(json!({ "ok": true }))
            }),
            ..test_deps()
        };

        let result = apply_inner(
            json!({
                "agentId": "claude-code",
                "providerId": "wb-cn",
                "model": "deepseek-x",
                "apiKey": "sk-uni-test",
                "keyId": "key-1",
                "gatewayBaseUrl": "http://127.0.0.1:57892/v1",
                "models": [
                    { "id": "deepseek-x", "reasoningEfforts": { "high": "high" }, "contextWindow": 128000 },
                    "other-model",
                    { "id": "" }
                ]
            }),
            &path,
            &deps,
        )
        .expect("对象 models + 合法在册模型应绑定成功");

        let desired = captured.borrow().clone().expect("wiring_apply 应被调用");
        // 空 id 对象被过滤；其余 id 补命名空间前缀，档位 / 窗口原样保留。
        assert_eq!(desired.models.len(), 2);
        assert_eq!(desired.models[0].id, "wb-cn/deepseek-x");
        assert_eq!(
            desired.models[0].reasoning_efforts,
            Some(json!({ "high": "high" }))
        );
        assert_eq!(desired.models[0].context_window, Some(128000));
        assert_eq!(desired.models[1].id, "wb-cn/other-model");
        assert!(desired.models[1].reasoning_efforts.is_none());
        assert_eq!(desired.model, "wb-cn/deepseek-x");
        assert_eq!(result["binding"]["kind"], "platform");
    }

    #[test]
    fn platform_apply_rejects_object_model_not_in_catalog() {
        let dir = temp_dir("platform-object-bad");
        let path = dir.join(LEDGER_FILE);
        let deps = test_deps();
        let error = apply_inner(
            json!({
                "agentId": "codex",
                "providerId": "trae-cn",
                "model": "ghost-model",
                "apiKey": "sk-uni-test",
                "models": [
                    { "id": "real-a", "reasoningEfforts": { "low": "low" } },
                    "real-b"
                ]
            }),
            &path,
            &deps,
        )
        .expect_err("对象目录里没有所选模型必须被拒");
        let (code, _) = providers::split_coded_error(&error).expect("应带码");
        assert_eq!(code, "agent_binding_model_not_in_provider");
    }

    #[test]
    fn platform_apply_requires_dedicated_key() {
        let dir = temp_dir("platform-nokey");
        let path = dir.join(LEDGER_FILE);
        let deps = test_deps();
        let error = apply_inner(
            json!({ "agentId": "codex", "providerId": "qoder-cn", "model": "m" }),
            &path,
            &deps,
        )
        .expect_err("缺少统一网关 Key 必须报错");
        let (code, _) = providers::split_coded_error(&error).expect("应带码");
        assert_eq!(code, "agent_binding_key_required");
    }

    #[test]
    fn unbind_without_confirmed_restore_keeps_ledger_and_key() {
        let path = temp_dir("unconfirmed").join(LEDGER_FILE);
        let mut record = sample_record("claude-code", "m");
        record.key_id = Some("synthetic-key-id".into());
        upsert_record_at(&path, record).unwrap();
        let mut deps = test_deps();
        for response in [Err("agent.wiring.not_wired".to_string()), Ok(json!({"restored": false}))] {
            deps.wiring_restore = Box::new(move |_| response.clone());
            assert!(unbind_inner(json!({"agentId":"claude-code"}), &path, &deps).is_err());
            assert_eq!(load_ledger_at(&path).bindings[0].key_id.as_deref(), Some("synthetic-key-id"));
        }
    }

    #[test]
    fn unbind_platform_returns_key_id_for_revoke() {
        let dir = temp_dir("platform-unbind");
        let path = dir.join(LEDGER_FILE);
        let mut record = sample_record("claude-code", "wb-cn/m");
        record.kind = Some("platform".to_string());
        record.namespace = Some("wb-cn".to_string());
        record.key_id = Some("key-9".to_string());
        upsert_record_at(&path, record).unwrap();

        let deps = test_deps();
        let result = unbind_inner(json!({ "agentId": "claude-code" }), &path, &deps)
            .expect("解绑应成功");
        assert_eq!(result["keyId"], "key-9");
        assert!(load_ledger_at(&path).bindings.is_empty());
    }
}
