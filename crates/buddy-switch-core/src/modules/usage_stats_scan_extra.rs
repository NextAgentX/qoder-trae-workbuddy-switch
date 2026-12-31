//! 使用量统计 —— DeepSeek Harness（DSH）与 Antigravity（agy）会话日志扫描。
//!
//! 移植自 cc-switch `services/session_usage_dsh.rs` 与 `services/session_usage_agy.rs`
//! 的**纯文件发现 + 解析**部分：返回单个文件内全部可计费请求记录，SQLite 入库、游标、
//! 长期去重账本与原生对话库（`conversations/<id>.db`）恢复由上层处理。
//!
//! ## DSH
//! - 落盘：`~/.dsh/sessions/<项目>/<会话>/session.<版本>.jsonl(.zstd)`。
//! - 用量挂在 `assistant/message`（`data.usage.{inputTokens,outputTokens,cacheReadTokens,
//!   cacheWriteTokens}`）和 `compaction/summary`（压缩请求，模型/路由写在 `data`）。
//! - `inputTokens` 是**不含缓存**的新鲜输入（三桶互不重叠），按 fresh-input 语义入库；
//!   耗时用 `step/start` 到 `assistant/message` 的时间差估算（合理区间才记）。
//! - 去重 id：`dsh:<message id>` / `dsh:compaction:<compactionId>`；无 message id 时
//!   退化为整行内容的 SHA-256，分叉会话跨文件重复由上层按 requestId 去重。
//!
//! ## Antigravity（agy）
//! - 落盘：各 brain 根下 `<会话 id>/.system_generated/logs/transcript_full.jsonl`
//!   （CLI / Desktop / IDE / ACP、Orca 槽位、第三方 Key 私有 profile、T3 Code 实例）。
//! - 同一 `step_index` 以最新一行为准；只取 `PLANNER_RESPONSE` + `DONE` 且四项 token
//!   不全为 0 的行，按 step 顺序继承最近一次 `USER_INPUT` 里的 `Model Selection` 切换。
//! - agy 记的是显示名，按 `model_id_of` 转成定价表可匹配的 ID；Orchestrator worker
//!   别名无原生模型信息时回退 `gemini-4-hydrogen`，并剥掉 `@effort-<档位>` 变体标记。
//! - 输入同样是新鲜输入（不含缓存）；本地 `build_record` 对 `agy` 按缓存包含口径扣桶，
//!   因此传入 `fresh + cache_read + cache_creation`，计费输入还原为 fresh 后再把
//!   `input_tokens` 改回 fresh，避免输入价重复扣缓存或归零。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::usage_stats_model::{PricingEntry, UsageRecord};
use super::usage_stats_pricing::find_price;
use super::usage_stats_scan::{build_record, read_transcript_text};

const DSH_PROVIDER_ID: &str = "dsh-sessions";
const DSH_PROVIDER_NAME: &str = "DeepSeek Harness 会话日志";
const DSH_DATA_SOURCE: &str = "dsh_session";

const AGY_PROVIDER_ID: &str = "agy-sessions";
const AGY_PROVIDER_NAME: &str = "Antigravity 会话日志";
const AGY_DATA_SOURCE: &str = "agy_session";

/// 估算耗时合理区间（毫秒）：超出视为没有有效计时。
const MIN_PLAUSIBLE_LATENCY_MS: i64 = 100;
const MAX_PLAUSIBLE_LATENCY_MS: i64 = 60 * 60 * 1000;

/// 输入 token 语义：新鲜输入（对齐 cc-switch `INPUT_TOKEN_SEMANTICS_FRESH`）。
const INPUT_TOKEN_SEMANTICS_FRESH: u8 = 2;

// ---------------------------------------------------------------------------
// DeepSeek Harness（DSH）
// ---------------------------------------------------------------------------

/// 收集 DSH 会话日志：`~/.dsh/sessions/<项目>/<会话>/session.<版本>.jsonl(.zstd)`。
pub(crate) fn collect_dsh_files(home: &Path) -> Vec<PathBuf> {
    let root = home.join(".dsh").join("sessions");
    let mut files = Vec::new();
    let Ok(projects) = fs::read_dir(&root) else {
        return files;
    };
    for project in projects.flatten() {
        let Ok(sessions) = fs::read_dir(project.path()) else {
            continue;
        };
        for session in sessions.flatten() {
            let session_dir = session.path();
            if !session_dir.is_dir() {
                continue;
            }
            let Ok(entries) = fs::read_dir(&session_dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if is_dsh_session_log(&path) {
                    files.push(path);
                }
            }
        }
    }
    files.sort();
    files
}

/// 只认 DSH 会话日志：`session.<版本>.jsonl` 或 `session.<版本>.jsonl.zstd`。
fn is_dsh_session_log(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let Some(name) = path.file_name().and_then(OsStr::to_str) else {
        return false;
    };
    name.starts_with("session.") && (name.ends_with(".jsonl") || name.ends_with(".jsonl.zstd"))
}

/// 解析单份 DSH 会话日志，按文件内顺序返回所有可计费请求。
pub(crate) fn parse_dsh_file(
    path: &Path,
    entries: &[PricingEntry],
    policies: &Value,
) -> Result<Vec<UsageRecord>, String> {
    let text = read_transcript_text(path).map_err(|e| format!("读取失败：{e}"))?;
    let mut context = DshContext::default();
    let mut records = Vec::new();
    // 逐行解析：空行 / 坏行跳过，不整体失败。
    for line in text.split('\n') {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        match value.get("type").and_then(Value::as_str) {
            Some("step/start") => {
                let key = dsh_step_key(&value);
                if let Some(time) = value.get("time").and_then(Value::as_i64) {
                    context.step_starts.insert(key, time);
                }
            }
            // `request/header` 只带思考强度；本地 UsageRecord 没有 reasoning_effort 字段，
            // 解析口径无需感知它。
            Some("assistant/message") => {
                if let Some(record) = dsh_assistant_record(&value, &context, entries, policies) {
                    records.push(record);
                    context.step_starts.remove(&dsh_step_key(&value));
                }
            }
            Some("compaction/summary") => {
                if let Some(record) = dsh_compaction_record(&value, entries, policies) {
                    records.push(record);
                }
            }
            _ => {}
        }
    }
    Ok(records)
}

#[derive(Default)]
struct DshContext {
    /// (turn, step) → `step/start` 时间，用来估算本次请求耗时。
    step_starts: HashMap<(u64, u64), i64>,
}

fn dsh_step_key(value: &Value) -> (u64, u64) {
    let data = value.get("data");
    (
        data.and_then(|d| d.get("turn"))
            .and_then(Value::as_u64)
            .unwrap_or(u64::MAX),
        data.and_then(|d| d.get("step"))
            .and_then(Value::as_u64)
            .unwrap_or(u64::MAX),
    )
}

fn dsh_assistant_record(
    value: &Value,
    context: &DshContext,
    entries: &[PricingEntry],
    policies: &Value,
) -> Option<UsageRecord> {
    let data = value.get("data")?;
    let tokens = dsh_usage_tokens(data)?;
    let created_at = value.get("time").and_then(Value::as_i64)?;
    let message = data.get("message");
    let message_id = message
        .and_then(|m| m.get("id"))
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        // 没有 message id 时退化为整行内容的指纹，同样能保证不重复入库。
        .unwrap_or_else(|| format!("{:x}", Sha256::digest(value.to_string().as_bytes())));
    let model = message
        .and_then(|m| m.pointer("/source/model"))
        .and_then(Value::as_str)
        .filter(|model| !model.is_empty())
        .unwrap_or("unknown")
        .to_string();
    let latency_ms = context
        .step_starts
        .get(&dsh_step_key(value))
        .and_then(|start| dsh_estimated_latency_ms(*start, created_at));
    Some(dsh_record(
        format!("dsh:{message_id}"),
        model,
        tokens,
        latency_ms,
        created_at,
        entries,
        policies,
    ))
}

/// 一次压缩（`/compact` 或自动压缩）的摘要请求；`compactionId` 为空（最早 v0 日志）
/// 或没有用量时不入库。
fn dsh_compaction_record(
    value: &Value,
    entries: &[PricingEntry],
    policies: &Value,
) -> Option<UsageRecord> {
    let data = value.get("data")?;
    let tokens = dsh_usage_tokens(data)?;
    let text = |key: &str| {
        data.get(key)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
    };
    let compaction_id = text("compactionId")?;
    let model = text("model").unwrap_or("unknown").to_string();
    let created_at = value.get("time").and_then(Value::as_i64)?;
    Some(dsh_record(
        format!("dsh:compaction:{compaction_id}"),
        model,
        tokens,
        None,
        created_at,
        entries,
        policies,
    ))
}

#[allow(clippy::too_many_arguments)]
fn dsh_record(
    request_id: String,
    model: String,
    tokens: [u64; 4],
    latency_ms: Option<i64>,
    created_at: i64,
    entries: &[PricingEntry],
    policies: &Value,
) -> UsageRecord {
    let [input, output, cache_read, cache_write] = tokens;
    // DSH 的模型 id 可能带 `<路由>:<模型>` 前缀（如 `wb-global:deepseek-v4.1-flash`）：
    // 原样查得到定价时不动；查不到就按冒号后的裸模型名计价并记到 pricing_model，
    // `model` 仍保留 DSH 真实写入的 id。
    let pricing_model = resolve_dsh_pricing_model(entries, &model);
    let priced_as = pricing_model.as_deref().unwrap_or(&model);
    let mut record = build_record(
        request_id,
        DSH_PROVIDER_ID,
        DSH_PROVIDER_NAME,
        "dsh",
        priced_as.to_string(),
        input,
        output,
        cache_read,
        cache_write,
        Some(input),
        200,
        None,
        created_at,
        DSH_DATA_SOURCE,
        entries,
        policies,
    );
    record.model = model.clone();
    record.request_model = Some(model);
    if let Some(pricing_model) = pricing_model {
        record.pricing_model = Some(pricing_model);
    }
    record.fresh_input_tokens = Some(input);
    record.input_token_semantics = Some(INPUT_TOKEN_SEMANTICS_FRESH);
    if let Some(latency_ms) = latency_ms {
        record.latency_ms = Some(latency_ms as u64);
    }
    record
}

/// 读事件 `data.usage` 的四项 token；缺失或全为 0 返回 `None`（不入库）。
fn dsh_usage_tokens(data: &Value) -> Option<[u64; 4]> {
    let usage = data.get("usage")?;
    let tokens = [
        dsh_token_count(usage.get("inputTokens")),
        dsh_token_count(usage.get("outputTokens")),
        dsh_token_count(usage.get("cacheReadTokens")),
        dsh_token_count(usage.get("cacheWriteTokens")),
    ];
    tokens.iter().any(|t| *t != 0).then_some(tokens)
}

fn dsh_token_count(value: Option<&Value>) -> u64 {
    value
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .min(u64::from(u32::MAX))
}

fn dsh_estimated_latency_ms(start_ms: i64, end_ms: i64) -> Option<i64> {
    let latency = end_ms.checked_sub(start_ms)?;
    (MIN_PLAUSIBLE_LATENCY_MS..=MAX_PLAUSIBLE_LATENCY_MS)
        .contains(&latency)
        .then_some(latency)
}

fn resolve_dsh_pricing_model(entries: &[PricingEntry], model: &str) -> Option<String> {
    if find_price(entries, model).is_some() {
        return None;
    }
    let (_, stripped) = model.split_once(':')?;
    (!stripped.is_empty()).then(|| stripped.to_string())
}

// ---------------------------------------------------------------------------
// Antigravity（agy）
// ---------------------------------------------------------------------------

/// 收集所有 Antigravity 转录（`transcript_full.jsonl`）；同一会话 id 多个根都有时
/// 首个根胜出（Orca 槽位优先，其次 CLI / Desktop / IDE / ACP、Key 私有目录、T3 Code）。
pub(crate) fn collect_agy_files(home: &Path) -> Vec<PathBuf> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut files = Vec::new();
    for root in agy_brain_roots(home) {
        let canonical_root = root.canonicalize().ok();
        for (id, path) in agy_transcript_files_in_root(&root, canonical_root.as_deref()) {
            if seen.insert(id) {
                files.push(path);
            }
        }
    }
    files
}

fn agy_brain_roots(home: &Path) -> Vec<PathBuf> {
    fn push_unique(roots: &mut Vec<PathBuf>, candidate: PathBuf) {
        if !roots.contains(&candidate) {
            roots.push(candidate);
        }
    }

    let mut roots = Vec::new();
    // Orca 会话槽位：恢复会话时旧会话会被搬进槽位，原位置可能还在，槽位必须赢。
    let app_data = dirs::config_dir().unwrap_or_else(|| match std::env::consts::OS {
        "macos" => home.join("Library").join("Application Support"),
        "windows" => home.join("AppData").join("Roaming"),
        _ => home.join(".config"),
    });
    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut slot_roots = vec![
        app_data.join("orca").join("agy-sessions"),
        home.join(".gemini").join("sessions"),
    ];
    #[cfg(target_os = "linux")]
    slot_roots.push(home.join(".orca").join("agy-sessions"));
    for slot_root in slot_roots {
        for slot in agy_sorted_subdirs(&slot_root) {
            if agy_is_orca_slot(&slot) {
                push_unique(&mut roots, slot.join("brain"));
            }
        }
    }
    // CLI / Desktop / IDE / ACP 四个 brain 根。
    let gemini_root = home.join(".gemini");
    for slot in [
        "antigravity-cli",
        "antigravity",
        "antigravity-ide",
        "antigravity-acp",
    ] {
        push_unique(&mut roots, gemini_root.join(slot).join("brain"));
    }
    // 第三方 Key 私有 profile：`~/.cc-switch/agy/<供应商>/antigravity-cli/brain`。
    for profile in agy_sorted_subdirs(&home.join(".cc-switch").join("agy")) {
        push_unique(&mut roots, profile.join("antigravity-cli").join("brain"));
    }
    // T3 Code 实例槽位：`<t3>/{userdata,dev}/providers/antigravity/<实例>/antigravity-acp/brain`。
    let mut t3_homes = Vec::new();
    if let Some(env_home) = std::env::var_os("T3CODE_HOME").filter(|v| !v.is_empty()) {
        t3_homes.push(PathBuf::from(env_home));
    }
    t3_homes.push(home.join(".t3"));
    for t3_home in t3_homes {
        for state in ["userdata", "dev"] {
            let instances = t3_home.join(state).join("providers").join("antigravity");
            for instance in agy_sorted_subdirs(&instances) {
                push_unique(&mut roots, instance.join("antigravity-acp").join("brain"));
            }
        }
    }
    roots
}

fn agy_sorted_subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .map(|entry| entry.path())
        .collect();
    dirs.sort();
    dirs
}

/// Orca 槽位目录名：会话 id SHA-256 前 32 位十六进制。
fn agy_is_orca_slot(dir: &Path) -> bool {
    dir.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.len() == 32 && name.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn agy_valid_session_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn agy_transcript_files_in_root(
    root: &Path,
    canonical_root: Option<&Path>,
) -> Vec<(String, PathBuf)> {
    let mut entries: Vec<PathBuf> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    entries
        .into_iter()
        .filter_map(|dir| {
            let id = dir
                .file_name()?
                .to_str()
                .filter(|id| agy_valid_session_id(id))?
                .to_string();
            let path = dir
                .join(".system_generated")
                .join("logs")
                .join("transcript_full.jsonl");
            let valid = path.is_file()
                && path
                    .canonicalize()
                    .ok()
                    .zip(canonical_root)
                    .is_some_and(|(path, root)| path.starts_with(root));
            valid.then_some((id, path))
        })
        .collect()
}

/// 从转录路径反推会话 id：`<root>/<id>/.system_generated/logs/transcript_full.jsonl`。
fn agy_session_id_from_path(path: &Path) -> String {
    let mut current = path.parent();
    while let Some(dir) = current {
        if dir.file_name().and_then(OsStr::to_str) == Some(".system_generated") {
            return dir
                .parent()
                .and_then(|parent| parent.file_name())
                .and_then(OsStr::to_str)
                .unwrap_or("")
                .to_string();
        }
        current = dir.parent();
    }
    path.parent()
        .and_then(|parent| parent.file_name())
        .and_then(OsStr::to_str)
        .unwrap_or("")
        .to_string()
}

/// 解析单份 Antigravity 转录，返回其中全部可计费响应。
pub(crate) fn parse_agy_file(
    path: &Path,
    entries: &[PricingEntry],
    policies: &Value,
) -> Result<Vec<UsageRecord>, String> {
    let text = read_transcript_text(path).map_err(|e| format!("读取失败：{e}"))?;
    let session_id = agy_session_id_from_path(path);

    // 同一 step_index 以最新一行为准（cc-switch `spanned_records` 的覆盖语义）。
    let mut by_step: BTreeMap<u64, Value> = BTreeMap::new();
    for line in text.split('\n') {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let Some(step) = value.get("step_index").and_then(Value::as_u64) {
            by_step.insert(step, value);
        }
    }
    let ordered: Vec<&Value> = by_step.values().collect();

    // step_index 顺序决定模型归属：先按顺序扫切换事件，再给每个响应打上当时的模型。
    let mut current_model: Option<String> = None;
    let mut model_by_step: HashMap<u64, String> = HashMap::new();
    for row in &ordered {
        let Some(step) = row.get("step_index").and_then(Value::as_u64) else {
            continue;
        };
        match row.get("type").and_then(Value::as_str) {
            Some("USER_INPUT") => {
                if let Some(model) = row
                    .get("content")
                    .and_then(Value::as_str)
                    .and_then(agy_model_from_settings_change)
                {
                    current_model = Some(model);
                }
            }
            Some("PLANNER_RESPONSE") => {
                if let Some(model) = &current_model {
                    model_by_step.entry(step).or_insert_with(|| model.clone());
                }
            }
            _ => {}
        }
    }

    let mut records = Vec::new();
    for row in &ordered {
        if !agy_is_response(row) {
            continue;
        }
        let Some(step) = row.get("step_index").and_then(Value::as_u64) else {
            continue;
        };
        let tokens = agy_row_tokens(row);
        if tokens.iter().all(|tokens| *tokens == 0) {
            continue;
        }
        let [input, output, cache_read, cache_write] = tokens;

        // `model` 存 ID（对得上定价和其它应用的统计），`request_model` 留显示名。
        let display = agy_known_model(row)
            .map(str::to_string)
            .or_else(|| model_by_step.get(&step).cloned())
            .unwrap_or_else(|| "unknown".to_string());
        // 原生对话库不在纯文件解析范围：Orchestrator / worker 没有原生模型时按参考回退。
        let actual = if is_agy_orchestrator(&display) {
            display.clone()
        } else if is_agy_orchestrator_worker(&display) {
            "gemini-4-hydrogen".to_string()
        } else {
            display.clone()
        };
        let mut model = agy_model_id_of(&actual);
        // 聚合模式的模型 id `ccs-<key>--<模型>`：只取上游模型名（provider 由上层统一归并）。
        if let Some(rest) = model.strip_prefix("ccs-") {
            if let Some((key, upstream)) = rest.split_once("--") {
                if !key.is_empty() && !upstream.is_empty() {
                    model = upstream.to_string();
                }
            }
        }
        // 路由下选的推理强度变体 `gemini-3.5-flash@effort-high`（旧版 `@high`）：
        // `model` 去掉标记，和定价表对得上。
        if let Some((base, _)) = split_agy_effort_marker(&model) {
            model = base.to_string();
        }

        let created_at = agy_timestamp_ms(row).unwrap_or(0);
        let request_id = format!("agy:{session_id}:{step}");
        // agy 的 input 是不含缓存的新鲜输入；build_record 对 `agy` 按缓存包含口径
        // 扣减缓存桶，故把缓存桶加回传入，使计费输入恰好还原为 fresh。
        let billing_input = input.saturating_add(cache_read).saturating_add(cache_write);
        let mut record = build_record(
            request_id,
            AGY_PROVIDER_ID,
            AGY_PROVIDER_NAME,
            "agy",
            model,
            billing_input,
            output,
            cache_read,
            cache_write,
            Some(input),
            200,
            None,
            created_at,
            AGY_DATA_SOURCE,
            entries,
            policies,
        );
        record.request_model = Some(display);
        record.input_tokens = input;
        record.fresh_input_tokens = Some(input);
        record.input_token_semantics = Some(INPUT_TOKEN_SEMANTICS_FRESH);
        records.push(record);
    }
    Ok(records)
}

fn agy_is_response(row: &Value) -> bool {
    row.get("type").and_then(Value::as_str) == Some("PLANNER_RESPONSE")
        && row.get("status").and_then(Value::as_str) == Some("DONE")
}

/// 一行响应的四项 token（输入、输出、缓存读、缓存写）；缺失按 0。
fn agy_row_tokens(row: &Value) -> [u64; 4] {
    [
        "input_tokens",
        "output_tokens",
        "cache_read_tokens",
        "cache_write_tokens",
    ]
    .map(|name| {
        row.get(name)
            .and_then(Value::as_u64)
            .filter(|value| *value <= i64::MAX as u64)
            .unwrap_or(0)
    })
}

/// agy 记下的显示名（`Gemini 3.8 Flash (High)`）转成定价/统计用 ID
/// （`gemini-3.8-flash-high`）；已经是 ID 的原样返回。
fn agy_model_id_of(display: &str) -> String {
    if !display.contains(' ') {
        return display.to_string();
    }
    display
        .to_ascii_lowercase()
        .replace(" (", "-")
        .replace(['(', ')'], "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
}

/// 多模型模式名不是单次响应实际模型的证据；显示名与原生别名映射到同一 planner。
fn agy_orchestrator_mode(model: &str) -> Option<&'static str> {
    match agy_model_id_of(model.trim()).to_ascii_lowercase().as_str() {
        "orchestrator-carbon" | "gemini-pro-orchestrator" => Some("carbon"),
        "orchestrator-argon"
        | "gemini-pro-orchestrator-argon"
        | "gemini-pro-orchestrator-g1-pro" => Some("argon"),
        "orchestrator-neon" | "gemini-pro-orchestrator-neon" => Some("neon"),
        _ => None,
    }
}

fn is_agy_orchestrator(model: &str) -> bool {
    agy_orchestrator_mode(model).is_some()
}

/// Orchestrator worker 的逐步别名（`gemini-flash-worker-agy`）。
fn is_agy_orchestrator_worker(model: &str) -> bool {
    agy_model_id_of(model.trim()).eq_ignore_ascii_case("gemini-flash-worker-agy")
}

/// 逐条响应通常没有模型字段，按 step 顺序继承最近一次切换。
fn agy_known_model(row: &Value) -> Option<&str> {
    row.get("model")
        .and_then(Value::as_str)
        .filter(|model| !model.trim().is_empty() && !model.eq_ignore_ascii_case("unknown"))
}

const AGY_EFFORT_LEVELS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
const AGY_EFFORT_MARKER: &str = "@effort-";

/// 拆开变体模型 ID：`deepseek-v4@effort-high` → (`deepseek-v4`, `high`)；
/// 旧版 `deepseek-v4@high` 也认，非档位的 `@` 段（如日期）原样保留。
fn split_agy_effort_marker(model: &str) -> Option<(&str, &'static str)> {
    let (base, level) = model
        .rsplit_once(AGY_EFFORT_MARKER)
        .or_else(|| model.rsplit_once('@'))?;
    let level = AGY_EFFORT_LEVELS
        .into_iter()
        .find(|known| *known == level)?;
    (!base.is_empty()).then_some((base, level))
}

/// agy 把模型切换写进会话正文：`changed setting \`Model Selection\` from X to Y`。
/// 只读顶层 `<USER_SETTINGS_CHANGE>` 块，跳过提问和附加信息中引用的事件。
fn agy_model_from_settings_change(content: &str) -> Option<String> {
    if !content.contains("Model Selection") {
        return None;
    }
    let mut rest = content.trim_start();
    // 旧版导出没有标签，切换事件直接出现在行首。
    if !rest.starts_with('<') {
        return agy_model_change_line(rest.lines().next()?);
    }
    let mut model = None;
    while let Some((tag, body)) = rest.strip_prefix('<').and_then(|s| s.split_once('>')) {
        let Some((body, tail)) = body.split_once(&format!("</{tag}>")) else {
            break;
        };
        if tag == "USER_SETTINGS_CHANGE" {
            model = body.lines().rev().find_map(agy_model_change_line).or(model);
        }
        rest = tail.trim_start();
    }
    model
}

fn agy_model_change_line(line: &str) -> Option<String> {
    let line = line.trim();
    let change = line
        .strip_prefix("The user ")
        .unwrap_or(line)
        .strip_prefix("changed setting `Model Selection` from ")?;
    let (_, tail) = change.split_once(" to ")?;
    // 模型名里本身有点（Gemini 3.8），只把「句号 + 空格」当成句子结束。
    let model = tail.split(". ").next()?.trim().trim_end_matches('.').trim();
    (!model.is_empty() && !model.eq_ignore_ascii_case("none")).then(|| model.to_owned())
}

/// 转录 `created_at` 解析为毫秒：整数按秒/毫秒（>1e12 视为毫秒），字符串按 RFC3339。
fn agy_timestamp_ms(value: &Value) -> Option<i64> {
    let created = value.get("created_at")?;
    if let Some(n) = created.as_i64() {
        return Some(if n > 1_000_000_000_000 { n } else { n * 1000 });
    }
    if let Some(n) = created.as_f64() {
        let n = n as i64;
        return Some(if n > 1_000_000_000_000 { n } else { n * 1000 });
    }
    let raw = created.as_str()?;
    chrono::DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|dt| dt.timestamp_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_home(name: &str) -> PathBuf {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-usage-extra-{name}-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_file(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    fn sample_entries() -> Vec<PricingEntry> {
        vec![
            PricingEntry {
                model_id: "deepseek-flash".into(),
                display_name: "DeepSeek Flash".into(),
                input_cost_per_million: "1.0".into(),
                output_cost_per_million: "2.0".into(),
                cache_read_cost_per_million: "0.5".into(),
                cache_creation_cost_per_million: "0.25".into(),
            },
            PricingEntry {
                model_id: "deepseek-v4.1-flash".into(),
                display_name: "DeepSeek V4.1 Flash".into(),
                input_cost_per_million: "1.0".into(),
                output_cost_per_million: "2.0".into(),
                cache_read_cost_per_million: "0.5".into(),
                cache_creation_cost_per_million: "0.25".into(),
            },
            PricingEntry {
                model_id: "gemini-2.5-flash".into(),
                display_name: "Gemini 2.5 Flash".into(),
                input_cost_per_million: "1.0".into(),
                output_cost_per_million: "2.0".into(),
                cache_read_cost_per_million: "0.5".into(),
                cache_creation_cost_per_million: "0.25".into(),
            },
        ]
    }

    #[test]
    fn dsh_assistant_message_parses_usage_and_model_resolution() {
        let home = temp_home("dsh");
        let file = home
            .join(".dsh")
            .join("sessions")
            .join("--proj--")
            .join("session-test")
            .join("session.v4.jsonl");
        let time = 1_700_000_003_000i64;
        let events = [
            r#"{"type":"session","version":4,"id":"session-test","createdAt":1792746632526}"#
                .to_string(),
            format!(
                r#"{{"type":"step/start","seq":1,"time":{},"data":{{"turn":1,"step":1}}}}"#,
                time - 3_000
            ),
            format!(
                r#"{{"type":"assistant/message","seq":2,"time":{time},"data":{{"turn":1,"step":1,"message":{{"role":"assistant","id":"m1","source":{{"kind":"model","provider":"deepseek-account","model":"deepseek-flash"}},"content":[{{"type":"text","text":"ok"}}]}},"usage":{{"inputTokens":100,"outputTokens":50,"cacheReadTokens":900,"cacheWriteTokens":7,"totalTokens":1057}},"stream":[{{"type":"chunk","time":{},"chunk":{{"type":"block-start","index":0}}}}]}}}}"#,
                time - 2_800
            ),
            format!(
                r#"{{"type":"compaction/summary","seq":5,"time":{},"data":{{"compactionId":"c1","provider":"my-relay","model":"deepseek-flash","usage":{{"inputTokens":30,"outputTokens":400,"cacheReadTokens":4000,"cacheWriteTokens":0}}}}}}"#,
                time + 20_000
            ),
            // 用量全 0 / 缺 compactionId：都不入库。
            format!(
                r#"{{"type":"compaction/summary","seq":6,"time":{},"data":{{"compactionId":"c2","model":"deepseek-flash","usage":{{"inputTokens":0,"outputTokens":0}}}}}}"#,
                time + 30_000
            ),
            format!(
                r#"{{"type":"compaction/summary","seq":7,"time":{},"data":{{"compactionId":"","model":"deepseek-flash","usage":{{"inputTokens":1,"outputTokens":1}}}}}}"#,
                time + 40_000
            ),
            // 第二段对话：带路由前缀的模型按冒号后的裸模型名计价。
            format!(
                r#"{{"type":"step/start","seq":8,"time":{},"data":{{"turn":1,"step":2}}}}"#,
                time + 50_000
            ),
            format!(
                r#"{{"type":"assistant/message","seq":9,"time":{},"data":{{"turn":1,"step":2,"message":{{"role":"assistant","id":"m2","source":{{"kind":"model","provider":"gateway","model":"wb-global:deepseek-v4.1-flash"}}}},"usage":{{"inputTokens":1000000,"outputTokens":0,"cacheReadTokens":0,"cacheWriteTokens":0}}}}}}"#,
                time + 52_500
            ),
        ];
        write_file(&file, &(events.join("\n") + "\n"));
        assert_eq!(collect_dsh_files(&home), vec![file.clone()]);

        let entries = sample_entries();
        let records = parse_dsh_file(&file, &entries, &Value::Null).unwrap();
        assert_eq!(records.len(), 3);

        let r = &records[0];
        assert_eq!(r.request_id, "dsh:m1");
        assert_eq!(r.provider_id, "dsh-sessions");
        assert_eq!(r.provider_name, "DeepSeek Harness 会话日志");
        assert_eq!(r.app_type, "dsh");
        assert_eq!(r.model, "deepseek-flash");
        assert_eq!(r.request_model.as_deref(), Some("deepseek-flash"));
        assert_eq!(r.input_tokens, 100);
        assert_eq!(r.fresh_input_tokens, Some(100));
        assert_eq!(r.input_token_semantics, Some(2));
        assert_eq!(r.output_tokens, 50);
        assert_eq!(r.cache_read_tokens, 900);
        assert_eq!(r.cache_creation_tokens, 7);
        assert_eq!(r.latency_ms, Some(3_000));
        assert_eq!(r.created_at, time);
        assert_eq!(r.status_code, 200);
        assert_eq!(r.data_source, "dsh_session");
        // 100*1 + 50*2 + 900*0.5 + 7*0.25 = 651.75 / 1e6
        assert!((r.total_cost_usd - 0.000_651_75).abs() < 1e-12);

        let compaction = &records[1];
        assert_eq!(compaction.request_id, "dsh:compaction:c1");
        assert_eq!(compaction.model, "deepseek-flash");
        assert_eq!(compaction.input_tokens, 30);
        assert_eq!(compaction.output_tokens, 400);
        assert_eq!(compaction.cache_read_tokens, 4_000);
        assert_eq!(compaction.created_at, time + 20_000);
        assert_eq!(compaction.latency_ms, None);

        let prefixed = &records[2];
        assert_eq!(prefixed.request_id, "dsh:m2");
        // `model` 保留 DSH 真实写入的 id，计价按去前缀后的裸模型名。
        assert_eq!(prefixed.model, "wb-global:deepseek-v4.1-flash");
        assert_eq!(
            prefixed.request_model.as_deref(),
            Some("wb-global:deepseek-v4.1-flash")
        );
        assert_eq!(
            prefixed.pricing_model.as_deref(),
            Some("deepseek-v4.1-flash")
        );
        assert!((prefixed.input_cost_usd - 1.0).abs() < 1e-12);
        assert_eq!(prefixed.latency_ms, Some(2_500));

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn agy_planner_response_resolves_model_and_bills_fresh_input() {
        let home = temp_home("agy");
        let session = "7275ec1c-a2d1-4ff7-b582-ce14eb0d2498";
        let file = home
            .join(".gemini")
            .join("antigravity")
            .join("brain")
            .join(session)
            .join(".system_generated")
            .join("logs")
            .join("transcript_full.jsonl");
        let rows = [
            // 用户切换模型：后续没有 model 字段的响应继承显示名。
            r#"{"step_index":0,"type":"USER_INPUT","status":"DONE","content":"<USER_REQUEST>\nhi\n</USER_REQUEST>\n<USER_SETTINGS_CHANGE>\nThe user changed setting `Model Selection` from None to Gemini 3.8 Flash (High). No need to comment on this change.\n</USER_SETTINGS_CHANGE>"}"#.to_string(),
            r#"{"step_index":1,"type":"PLANNER_RESPONSE","status":"DONE","model":"Gemini 2.5 Flash","input_tokens":100,"output_tokens":10,"cache_read_tokens":1000,"cache_write_tokens":20,"created_at":"2026-12-17T04:07:17Z"}"#.to_string(),
            r#"{"step_index":2,"type":"PLANNER_RESPONSE","status":"DONE","input_tokens":50,"output_tokens":5,"created_at":"2026-12-17T04:07:23Z"}"#.to_string(),
            // 非 DONE / 全 0 用量 / 同 step 旧行：都不计入（step 3 以最后一条覆盖）。
            r#"{"step_index":3,"type":"PLANNER_RESPONSE","status":"DONE","model":"old-model","input_tokens":1,"output_tokens":1}"#.to_string(),
            r#"{"step_index":3,"type":"PLANNER_RESPONSE","status":"DONE","model":"gemini-flash-worker-agy","input_tokens":7,"output_tokens":3,"cache_read_tokens":0,"created_at":1797496000}"#.to_string(),
            r#"{"step_index":4,"type":"PLANNER_RESPONSE","status":"RUNNING","model":"Gemini 2.5 Flash","input_tokens":9,"output_tokens":9}"#.to_string(),
            r#"{"step_index":5,"type":"PLANNER_RESPONSE","status":"DONE","model":"Gemini 2.5 Flash","input_tokens":0,"output_tokens":0}"#.to_string(),
        ];
        write_file(&file, &(rows.join("\n") + "\n"));
        assert_eq!(collect_agy_files(&home), vec![file.clone()]);

        let entries = sample_entries();
        let records = parse_agy_file(&file, &entries, &Value::Null).unwrap();
        assert_eq!(records.len(), 3);

        // step 1：显示名转 ID；计费输入是 fresh=100，不能把缓存读/写扣光或算进输入价。
        let r = &records[0];
        assert_eq!(r.request_id, format!("agy:{session}:1"));
        assert_eq!(r.provider_id, "agy-sessions");
        assert_eq!(r.provider_name, "Antigravity 会话日志");
        assert_eq!(r.app_type, "agy");
        assert_eq!(r.model, "gemini-2.5-flash");
        assert_eq!(r.request_model.as_deref(), Some("Gemini 2.5 Flash"));
        assert_eq!(r.input_tokens, 100);
        assert_eq!(r.fresh_input_tokens, Some(100));
        assert_eq!(r.input_token_semantics, Some(2));
        assert_eq!(r.output_tokens, 10);
        assert_eq!(r.cache_read_tokens, 1000);
        assert_eq!(r.cache_creation_tokens, 20);
        assert_eq!(r.created_at, 1_797_480_437_000);
        assert_eq!(r.data_source, "agy_session");
        // 100*1 + 10*2 + 1000*0.5 + 20*0.25 = 625 / 1e6
        assert!((r.total_cost_usd - 0.000_625).abs() < 1e-12);
        assert!((r.input_cost_usd - 0.0001).abs() < 1e-12);

        // step 2：继承 Model Selection 的显示名，转成定价/统计用 ID。
        let inherited = &records[1];
        assert_eq!(inherited.model, "gemini-3.8-flash-high");
        assert_eq!(
            inherited.request_model.as_deref(),
            Some("Gemini 3.8 Flash (High)")
        );
        assert_eq!(inherited.input_tokens, 50);

        // step 3：同 step 最新一条胜出；worker 别名无原生模型时回退 gemini-4-hydrogen。
        let worker = &records[2];
        assert_eq!(worker.request_id, format!("agy:{session}:3"));
        assert_eq!(worker.model, "gemini-4-hydrogen");
        assert_eq!(
            worker.request_model.as_deref(),
            Some("gemini-flash-worker-agy")
        );
        assert_eq!(worker.input_tokens, 7);
        assert_eq!(worker.output_tokens, 3);
        assert_eq!(worker.created_at, 1_797_496_000_000);

        let _ = fs::remove_dir_all(&home);
    }
}
