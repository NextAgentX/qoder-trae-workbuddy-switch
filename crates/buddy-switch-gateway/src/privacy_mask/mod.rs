//! Magpie 脱敏能力在网关中的完整接入层：`mw-privacy-mask` 内置中间件 + HTTP 兜底层。
//!
//! 能力与 Magpie `plugins/redact` + `internal/masking` + `internal/gwmw` 对齐且默认启用
//! （内置插件清单 `mw-privacy-mask` 为 `enabled=true`，网关启动即安装到中间件链）：
//!
//! 1. **请求脱敏**：JSON 语义遍历，只脱敏正文叶子 / 工具参数 / 命名的秘密字段，保留
//!    protocol 字段与 `signature` / `thinking_signature` / `reasoning_opaque` /
//!    `encrypted_content` 等封存块；未命中时请求字节 0 变化；
//! 2. **响应回填**：非流式整体回填；SSE 逐事件回填并跨 chunk 缓冲被拆开的占位符；
//!    工具参数（含 JSON 字符串编码的 `arguments`）同样回填；
//! 3. **策略**：读取 `v4-policies.json` 的 `privacy.maskOn / maskMode / maskCustom`；
//!    `mask` = 替换占位符，`warn` = 保留原文并记录，`block` = 422 `err.privacy.blocked`；
//!    `maskCustom` 为字面量规则，规则级 `block` 优先于全局模式；
//! 4. **fail-closed**：任何脱敏异常返回 503 `err.privacy.mask_failed`（`onError=reject`）；
//! 5. **不落盘原值**：占位符反向映射仅进程内存；`maskrec` 只写占位符 / kind / 长度 / 首字符提示。

pub mod engine;
mod images;
pub mod local_model;
mod tlds;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use axum::body::{Body, Bytes};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::middleware::{
    self, EventCtx, Hook, Middleware, MiddlewareAuditRecord, MiddlewareAuditStatus,
    MiddlewareInvoke, MiddlewareMeta, MiddlewareOutcome, OnError, RequestCtx, ResponseCtx,
};

pub use engine::{
    clear_values, has_placeholder, mask, preview, reset_allow_kept, reset_clean_memo, restore, scrub,
    secret_kind_for_name, secret_name, set_key_path, tag, value_of, Action, CustomRule, Hit,
    MaskOptions, MaskResult, RestoreWriter,
};

/// 内置中间件 id（与核心插件清单 `mw-privacy-mask` 对齐）。
pub const PRIVACY_MIDDLEWARE_ID: &str = "mw-privacy-mask";

/// 控制面 `v4-policies.json` 的隐私段映射。
#[derive(Debug, Clone)]
pub struct PrivacyConfig {
    pub mask_on: bool,
    pub mode: Action,
    pub custom: Vec<ConfigCustomRule>,
    /// `privacy.maskModel`：启用本地小模型（AstrLink Guard）PII 检测；默认关，
    /// 与 Magpie `RedactModel` 默认一致，开启后自动按固定 sha256 下载权重。
    pub model: bool,
}

#[derive(Debug, Clone)]
pub struct ConfigCustomRule {
    pub label: String,
    pub pattern: String,
    pub block: bool,
}

impl Default for PrivacyConfig {
    fn default() -> Self {
        Self {
            mask_on: true,
            mode: Action::Mask,
            custom: Vec::new(),
            model: false,
        }
    }
}

impl PrivacyConfig {
    /// 从 `v4-policies.json` 读取最新隐私配置（每次调用现读，保存即生效）。
    pub fn load() -> Self {
        let policies = buddy_switch_core::modules::v4_policies::load_v4_policies();
        let privacy = policies.get("privacy");
        let mask_on = privacy
            .and_then(|p| p.get("maskOn"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let mode = privacy
            .and_then(|p| p.get("maskMode"))
            .and_then(Value::as_str)
            .and_then(Action::parse)
            .unwrap_or(Action::Mask);
        let mut custom = Vec::new();
        if let Some(rules) = privacy
            .and_then(|p| p.get("maskCustom"))
            .and_then(Value::as_array)
        {
            for item in rules {
                let label = item
                    .get("label")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let pattern = item
                    .get("pattern")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if pattern.is_empty() {
                    continue;
                }
                let block = item.get("mode").and_then(Value::as_str) == Some("block");
                custom.push(ConfigCustomRule {
                    label,
                    pattern,
                    block,
                });
            }
        }
        let model = privacy
            .and_then(|p| p.get("maskModel"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Self {
            mask_on,
            mode,
            custom,
            model,
        }
    }

    /// 生成引擎选项：默认开启 secrets + personal；自定义规则按控制面“字面量”语义。
    pub fn options(&self) -> MaskOptions {
        let rules = self
            .custom
            .iter()
            .map(|rule| CustomRule {
                kind: rule.label.clone(),
                regex: String::new(),
                literal: Some(rule.pattern.clone()),
                mode: if rule.block {
                    Some(Action::Block)
                } else {
                    None
                },
            })
            .collect();
        MaskOptions {
            secrets: true,
            personal: true,
            rules,
            action: self.mode,
            local_model: self.model,
            ..Default::default()
        }
    }
}

/* ── JSON 语义脱敏 / 回填 ───────────────────────────────────────────── */

/// JSON 脱敏结果（不含原值）。
#[derive(Debug, Clone, Default)]
pub struct JsonMaskReport {
    pub hits: Vec<Hit>,
    pub fields: Vec<String>,
    pub changed: bool,
    pub blocked: bool,
}

impl JsonMaskReport {
    pub fn blocked(&self) -> bool {
        self.blocked || self.hits.iter().any(|h| h.action == "block")
    }
}

fn is_signed_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k == "signature"
        || k == "thinking_signature"
        || k == "reasoning_opaque"
        || k == "encrypted_content"
        || k == "redacted_thinking"
        || k.ends_with("_signature")
        || k.ends_with("_opaque")
        || k.ends_with("_encrypted")
}

fn is_protocol_key(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "model"
            | "id"
            | "type"
            | "role"
            | "object"
            | "created"
            | "created_at"
            | "finish_reason"
            | "stop_reason"
            | "stop_sequence"
            | "index"
            | "tool_call_id"
            | "call_id"
            | "item_id"
            | "event"
            | "stream"
            | "n"
            | "max_tokens"
            | "max_output_tokens"
            | "temperature"
            | "top_p"
            | "top_k"
            | "presence_penalty"
            | "frequency_penalty"
            | "seed"
            | "stop"
            | "encoding_format"
            | "response_format"
            | "reasoning_effort"
            | "service_tier"
            | "tool_choice"
            | "parallel_tool_calls"
            | "truncation"
            | "include"
            | "previous_response_id"
            | "conversation"
            | "prompt_cache_key"
            | "name"
            | "namespace"
            | "version"
            | "schema_version"
    )
}

fn is_stream_text_key(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "content"
            | "text"
            | "arguments"
            | "partial_json"
            | "thinking"
            | "reasoning"
            | "reasoning_content"
            | "output_text"
            | "completion"
            | "delta"
            | "summary_text"
            | "input_text"
            | "result"
    )
}

/// 对字符串叶子执行文本脱敏并记录命中；`arguments` 里若为 JSON 字符串则递归处理。
/// 秘密命名字段（`api_key` / `password` / `Authorization` 等）的字符串值脱敏。
/// 返回 `(changed, blocked)`。
fn mask_secret_string(
    s: &mut String,
    key: &str,
    path: &str,
    opts: &MaskOptions,
    hits: &mut Vec<Hit>,
    fields: &mut Vec<String>,
) -> (bool, bool) {
    if s.is_empty() {
        return (false, false);
    }
    if s.starts_with("{{") && engine::is_valid_placeholder(s) && value_of(s).is_some() {
        return (false, false);
    }
    // 先按通用规则扫描：自定义规则级 block、规则匹配到的更具体 kind 都生效。
    let scan = mask(s, opts);
    if !scan.hits.is_empty() {
        let blocked = scan.blocked();
        for hit in &scan.hits {
            hits.push(hit.clone());
        }
        if blocked || opts.action == Action::Warn || scan.hits.iter().any(|h| h.action == "warn") {
            fields.push(path.to_string());
        }
        if opts.action != Action::Warn && scan.text != *s {
            *s = scan.text;
            return (true, blocked);
        }
        return (false, blocked);
    }
    // 字段名本身表明是秘密：值再短也脱敏。
    let kind = secret_kind_for_name(key);
    let action = opts.action;
    let placeholder = tag(&kind, s);
    hits.push(Hit {
        kind: kind.clone(),
        by: "field".to_string(),
        placeholder,
        action: action.as_str().to_string(),
        head: s.chars().next().map(|c| c.to_string()).unwrap_or_default(),
        len: s.chars().count(),
    });
    match action {
        Action::Mask => {
            *s = engine::placeholder_remember(&kind, s);
            fields.push(path.to_string());
            (true, false)
        }
        Action::Warn => {
            fields.push(path.to_string());
            (false, false)
        }
        Action::Block => {
            fields.push(path.to_string());
            (false, true)
        }
    }
}

fn mask_string_leaf(
    text: &mut String,
    opts: &MaskOptions,
    path: &str,
    hits: &mut Vec<Hit>,
    fields: &mut Vec<String>,
    blocked: &mut bool,
) -> bool {
    if let Some((media, data)) = images::split_data_url(text) {
        let out = images::mask_image_base64(media, data, opts);
        if out.blocked {
            *blocked = true;
        }
        for hit in &out.hits {
            if hit.action == "block" {
                *blocked = true;
            }
            hits.push(hit.clone());
        }
        if out.changed {
            *text = format!("data:{};base64,{}", out.media_type, out.data_base64);
            fields.push(path.to_string());
            return true;
        }
        return false;
    }
    if text.starts_with("{{") && engine::is_valid_placeholder(text) && value_of(text).is_some() {
        return false;
    }
    if path.ends_with(".arguments") || path == "arguments" || path.ends_with("arguments") {
        if let Ok(mut inner) = serde_json::from_str::<Value>(text) {
            let before = inner.clone();
            let sub = mask_json_value(&mut inner, opts, path, hits, fields);
            if inner != before {
                if let Ok(serialized) = serde_json::to_string(&inner) {
                    *text = serialized;
                    return true;
                }
            }
            if sub.blocked {
                *blocked = true;
            }
            return false;
        }
    }
    let result = mask(text, opts);
    if result.hits.is_empty() {
        return false;
    }
    let leaf_blocked = result.blocked();
    if leaf_blocked {
        *blocked = true;
    }
    for hit in &result.hits {
        if hit.action == "block" {
            *blocked = true;
        }
        hits.push(hit.clone());
    }
    if result.text != *text {
        *text = result.text;
        fields.push(path.to_string());
        true
    } else {
        if !leaf_blocked && result.hits.iter().any(|h| h.action == "warn") {
            fields.push(path.to_string());
        }
        false
    }
}

fn mask_json_value(
    value: &mut Value,
    opts: &MaskOptions,
    path: &str,
    hits: &mut Vec<Hit>,
    fields: &mut Vec<String>,
) -> JsonMaskReport {
    let mut report = JsonMaskReport::default();
    let mut changed = false;
    let mut blocked = false;
    match value {
        Value::Object(map) => {
            // Anthropic / OpenAI 风格的图片对象：`{media_type, data}` 或 `{mimeType, data}`。
            let media_key = ["media_type", "mimeType", "mime_type"]
                .into_iter()
                .find(|k| map.get(*k).and_then(Value::as_str).is_some());
            let mut handled_image = false;
            if let (Some(media_key), Some(Value::String(data))) = (media_key, map.get("data")) {
                let media = map
                    .get(media_key)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if media.to_ascii_lowercase().starts_with("image/") && !data.is_empty() {
                    let data = data.clone();
                    handled_image = true;
                    let out = images::mask_image_base64(&media, &data, opts);
                    if out.blocked {
                        blocked = true;
                    }
                    for hit in &out.hits {
                        if hit.action == "block" {
                            blocked = true;
                        }
                        hits.push(hit.clone());
                    }
                    if out.changed {
                        map.insert("data".to_string(), Value::String(out.data_base64.clone()));
                        map.insert(
                            media_key.to_string(),
                            Value::String(out.media_type.clone()),
                        );
                        changed = true;
                        fields.push(path.to_string());
                    }
                }
            }
            if !handled_image {
                let keys: Vec<String> = map.keys().cloned().collect();
                for key in keys {
                    if is_signed_key(&key) || is_protocol_key(&key) {
                        continue;
                    }
                    let child_path = if path.is_empty() {
                        key.clone()
                    } else {
                        format!("{path}.{key}")
                    };
                    if secret_name(&key) {
                        let handled = match map.get_mut(&key) {
                            Some(Value::String(s)) => {
                                let (changed_s, blocked_s) =
                                    mask_secret_string(s, &key, &child_path, opts, hits, fields);
                                blocked |= blocked_s;
                                changed_s
                            }
                            _ => false,
                        };
                        if handled {
                            changed = true;
                            continue;
                        }
                        // 非字符串秘密字段（例如 headers 对象）递归处理内部值。
                        if let Some(child) = map.get_mut(&key) {
                            if !child.is_string() {
                                let sub =
                                    mask_json_value(child, opts, &child_path, hits, fields);
                                changed |= sub.changed;
                                blocked |= sub.blocked;
                            }
                        }
                        continue;
                    }
                    let mut child_opts = opts.clone();
                    child_opts.field_name = Some(key.clone());
                    if let Some(Value::String(s)) = map.get_mut(&key) {
                        if mask_string_leaf(
                            s,
                            &child_opts,
                            &child_path,
                            hits,
                            fields,
                            &mut blocked,
                        ) {
                            changed = true;
                        }
                    } else if let Some(child) = map.get_mut(&key) {
                        let sub = mask_json_value(child, &child_opts, &child_path, hits, fields);
                        changed |= sub.changed;
                        blocked |= sub.blocked;
                    }
                }
            }
        }
        Value::Array(items) => {
            for (idx, item) in items.iter_mut().enumerate() {
                let child_path = format!("{path}[{idx}]");
                if let Value::String(s) = item {
                    if mask_string_leaf(s, opts, &child_path, hits, fields, &mut blocked) {
                        changed = true;
                    }
                } else {
                    let sub = mask_json_value(item, opts, &child_path, hits, fields);
                    changed |= sub.changed;
                    blocked |= sub.blocked;
                }
            }
        }
        Value::String(s) => {
            if mask_string_leaf(s, opts, path, hits, fields, &mut blocked) {
                changed = true;
            }
        }
        Value::Number(num)
            if opts.personal => {
                let text = num.to_string();
                let result = mask(&text, opts);
                if !result.hits.is_empty() {
                    if result.blocked() {
                        blocked = true;
                    }
                    for hit in &result.hits {
                        hits.push(hit.clone());
                    }
                    if result.text != text {
                        *value = Value::String(result.text);
                        changed = true;
                        fields.push(path.to_string());
                    }
                }
            }
        _ => {}
    }
    report.hits = hits.clone();
    report.fields = fields.clone();
    report.changed = changed;
    report.blocked = blocked;
    report
}

/// 对单个 JSON Value 脱敏（原地修改）。
pub fn mask_json_value_in_place(value: &mut Value, opts: &MaskOptions) -> JsonMaskReport {
    let mut hits = Vec::new();
    let mut fields = Vec::new();
    let mut report = mask_json_value(value, opts, "", &mut hits, &mut fields);
    report.hits = hits;
    report.fields = dedup_fields(fields);
    report.blocked = report.blocked || report.hits.iter().any(|h| h.action == "block");
    report
}

/// 对 JSON 文本脱敏；未命中时返回原文（逐字节不变）。
pub fn mask_json_text(body: &str, opts: &MaskOptions) -> Result<(String, JsonMaskReport), String> {
    let mut value: Value = serde_json::from_str(body).map_err(|e| format!("请求体 JSON 解析失败：{e}"))?;
    let report = mask_json_value_in_place(&mut value, opts);
    if report.changed {
        let text = serde_json::to_string(&value).map_err(|e| format!("脱敏后序列化失败：{e}"))?;
        Ok((text, report))
    } else {
        Ok((body.to_string(), report))
    }
}

fn dedup_fields(fields: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for f in fields {
        if seen.insert(f.clone()) {
            out.push(f);
        }
    }
    out
}

fn restore_string_leaf(text: &mut String, path: &str, fields: &mut Vec<String>) -> bool {
    if path.ends_with("arguments") || path == "arguments" {
        if let Ok(mut inner) = serde_json::from_str::<Value>(text) {
            let before = inner.clone();
            restore_json_value(&mut inner, path, fields);
            if inner != before {
                if let Ok(serialized) = serde_json::to_string(&inner) {
                    *text = serialized;
                    return true;
                }
            }
            return false;
        }
    }
    let restored = restore(text);
    if restored != *text {
        *text = restored;
        fields.push(path.to_string());
        true
    } else {
        false
    }
}

fn restore_json_value(value: &mut Value, path: &str, fields: &mut Vec<String>) -> bool {
    let mut changed = false;
    match value {
        Value::Object(map) => {
            let keys: Vec<String> = map.keys().cloned().collect();
            for key in keys {
                if is_signed_key(&key) {
                    continue;
                }
                let child_path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                if let Some(child) = map.get_mut(&key) {
                    match child {
                        Value::String(s) => {
                            if restore_string_leaf(s, &child_path, fields) {
                                changed = true;
                            }
                        }
                        _ => {
                            if restore_json_value(child, &child_path, fields) {
                                changed = true;
                            }
                        }
                    }
                }
            }
        }
        Value::Array(items) => {
            for (idx, item) in items.iter_mut().enumerate() {
                let child_path = format!("{path}[{idx}]");
                match item {
                    Value::String(s) => {
                        if restore_string_leaf(s, &child_path, fields) {
                            changed = true;
                        }
                    }
                    _ => {
                        if restore_json_value(item, &child_path, fields) {
                            changed = true;
                        }
                    }
                }
            }
        }
        Value::String(s) => {
            if restore_string_leaf(s, path, fields) {
                changed = true;
            }
        }
        _ => {}
    }
    changed
}

/// 回填一个 JSON Value 内的占位符（跳过封存块）。
pub fn restore_json_value_in_place(value: &mut Value) -> Vec<String> {
    let mut fields = Vec::new();
    restore_json_value(value, "", &mut fields);
    dedup_fields(fields)
}

/// 回填 JSON 文本；未变化时返回原文。
pub fn restore_json_text(body: &str) -> Result<(String, Vec<String>), String> {
    let mut value: Value = serde_json::from_str(body).map_err(|e| format!("响应 JSON 解析失败：{e}"))?;
    let fields = restore_json_value_in_place(&mut value);
    if fields.is_empty() {
        Ok((body.to_string(), fields))
    } else {
        let text = serde_json::to_string(&value).map_err(|e| format!("回填后序列化失败：{e}"))?;
        Ok((text, fields))
    }
}

/* ── 流式跨事件回填 ─────────────────────────────────────────────────── */

static STREAM_WRITERS: OnceLock<Mutex<HashMap<u64, RestoreWriter>>> = OnceLock::new();

fn stream_writers() -> &'static Mutex<HashMap<u64, RestoreWriter>> {
    STREAM_WRITERS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn restore_event_value(value: &mut Value, stream_id: u64, path: &str, fields: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            let keys: Vec<String> = map.keys().cloned().collect();
            for key in keys {
                if is_signed_key(&key) {
                    continue;
                }
                let child_path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                let text_key = is_stream_text_key(&key);
                if let Some(child) = map.get_mut(&key) {
                    match child {
                        Value::String(s) if text_key => {
                            let out = {
                                let mut writers = stream_writers()
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner());
                                writers.entry(stream_id).or_default().write(s)
                            };
                            if out != *s {
                                *s = out;
                                fields.push(child_path.clone());
                            }
                        }
                        Value::String(s) => {
                            let out = restore(s);
                            if out != *s {
                                *s = out;
                                fields.push(child_path.clone());
                            }
                        }
                        _ => restore_event_value(child, stream_id, &child_path, fields),
                    }
                }
            }
        }
        Value::Array(items) => {
            for (idx, item) in items.iter_mut().enumerate() {
                let child_path = format!("{path}[{idx}]");
                match item {
                    Value::String(s) => {
                        let out = restore(s);
                        if out != *s {
                            *s = out;
                            fields.push(child_path);
                        }
                    }
                    _ => restore_event_value(item, stream_id, &child_path, fields),
                }
            }
        }
        Value::String(s) => {
            let out = restore(s);
            if out != *s {
                *s = out;
                fields.push(path.to_string());
            }
        }
        _ => {}
    }
}

/// 流结束：取出该流缓冲的残余文本并清理 writer。
fn finish_stream_writer(stream_id: u64) -> String {
    let mut writers = stream_writers().lock().unwrap_or_else(|e| e.into_inner());
    match writers.remove(&stream_id) {
        Some(mut writer) => writer.flush(),
        None => String::new(),
    }
}

/* ── maskrec：脱敏记录（不含原值） ──────────────────────────────────── */

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RecValue {
    p: String,
    k: String,
    b: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    h: String,
    l: usize,
    n: usize,
    #[serde(skip_serializing_if = "String::is_empty")]
    a: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RecRecord {
    key: u64,
    t: u64,
    what: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    model: String,
    n: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    values: Vec<RecValue>,
    #[serde(skip_serializing_if = "is_false")]
    blocked: bool,
    #[serde(skip_serializing_if = "is_zero")]
    took: u64,
}

fn is_false(v: &bool) -> bool {
    !*v
}
fn is_zero(v: &u64) -> bool {
    *v == 0
}

/// 写入一条 `maskrec` 记录到 `<store_dir>/masking/YYYY-MM-DD.jsonl`（best-effort）。
/// 只包含占位符、kind、finder、首字符提示、长度与次数——**绝不写原值**。
pub fn record_masking(what: &str, model: &str, hits: &[Hit], blocked: bool, took_us: u64) {
    if hits.is_empty() && !blocked {
        return;
    }
    let mut grouped: BTreeMap<String, RecValue> = BTreeMap::new();
    for hit in hits {
        let entry = grouped.entry(hit.placeholder.clone()).or_insert_with(|| RecValue {
            p: hit.placeholder.clone(),
            k: hit.kind.clone(),
            b: hit.by.clone(),
            h: hit.head.clone(),
            l: hit.len,
            n: 0,
            a: hit.action.clone(),
        });
        entry.n += 1;
        if hit.action == "block" {
            entry.a = "block".to_string();
        }
    }
    let values: Vec<RecValue> = grouped.into_values().collect();
    let n = values.iter().map(|v| v.n).sum();
    let now = engine::now_ms();
    let record = RecRecord {
        key: now as i64 as u64,
        t: now,
        what: what.to_string(),
        model: model.to_string(),
        n,
        values,
        blocked,
        took: took_us,
    };
    let path = buddy_switch_core::modules::config::store_dir()
        .join("masking")
        .join(format!("{}.jsonl", Local::now().format("%Y-%m-%d")));
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(line) = serde_json::to_string(&record) {
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = writeln!(file, "{line}");
        }
    }
}

/* ── 中间件：mw-privacy-mask ────────────────────────────────────────── */

/// 内置隐私遮罩中间件（与 Magpie `plugins/redact` 网关侧同职责）。
pub struct PrivacyMaskMiddleware {
    meta: MiddlewareMeta,
}

impl Default for PrivacyMaskMiddleware {
    fn default() -> Self {
        Self::new()
    }
}

impl PrivacyMaskMiddleware {
    pub fn new() -> Self {
        Self {
            meta: MiddlewareMeta {
                id: PRIVACY_MIDDLEWARE_ID.to_string(),
                order: 10,
                hooks: vec![Hook::OnRequest, Hook::OnEvent, Hook::OnResponse],
                on_error: OnError::Reject,
                // 单条超时（整链 150ms 硬上限仍生效；首次规则编译由 OnceLock 预热）
                timeout_ms: MiddlewareMeta::normalize_timeout_ms(150),
            },
        }
    }
}

fn reject(code: &str, message: impl Into<String>) -> MiddlewareInvoke {
    MiddlewareInvoke {
        outcome: MiddlewareOutcome::Reject {
            code: code.to_string(),
            message: message.into(),
        },
        fields: Vec::new(),
    }
}

impl Middleware for PrivacyMaskMiddleware {
    fn meta(&self) -> &MiddlewareMeta {
        &self.meta
    }

    fn on_request(&self, ctx: &mut RequestCtx) -> MiddlewareInvoke {
        let config = PrivacyConfig::load();
        if !config.mask_on {
            return MiddlewareInvoke::default();
        }
        // P4 `request.unredacted`：供应商显式关闭脱敏时跳过本层请求脱敏（响应回填逻辑保留）。
        if crate::provider_request::model_provider_unredacted(&ctx.model) {
            return MiddlewareInvoke::default();
        }
        let start = Instant::now();
        if ctx.body.is_null() {
            return reject("err.privacy.mask_failed", "请求体无法解析为 JSON，隐私遮罩拒绝放行");
        }
        let mut opts = config.options();
        // 路由标识：协议 + 客户端绑定 + 命名空间 + 模型；allowkept 按它隔离。
        opts.route = format!(
            "{}|{}|{}|{}",
            ctx.protocol,
            ctx.client.as_deref().unwrap_or(""),
            ctx.namespace.as_deref().unwrap_or(""),
            ctx.model
        );
        let report = mask_json_value_in_place(&mut ctx.body, &opts);
        let took_us = start.elapsed().as_micros() as u64;
        record_masking(&ctx.protocol, &ctx.model, &report.hits, report.blocked, took_us);
        if report.blocked {
            let mut out = reject(
                "err.privacy.blocked",
                format!(
                    "请求包含被隐私策略阻止发送的敏感信息（{} 处命中）",
                    report.hits.len()
                ),
            );
            out.fields = report.fields;
            return out;
        }
        MiddlewareInvoke {
            outcome: MiddlewareOutcome::Continue,
            fields: report.fields,
        }
    }

    fn on_event(&self, ctx: &mut EventCtx) -> MiddlewareInvoke {
        // 回填不依赖当前开关：请求发出后被关闭开关，也要把已发出的占位符还原。
        if ctx.event.is_null() {
            return MiddlewareInvoke::default();
        }
        let mut fields = Vec::new();
        let before = ctx.event.clone();
        restore_event_value(&mut ctx.event, ctx.stream_id, "", &mut fields);
        if ctx.event == before {
            fields.clear();
        }
        MiddlewareInvoke {
            outcome: MiddlewareOutcome::Continue,
            fields: dedup_fields(fields),
        }
    }

    fn on_response(&self, ctx: &mut ResponseCtx) -> MiddlewareInvoke {
        // 回填不依赖当前开关：飞行中的请求在开关关闭后仍需还原占位符。
        if ctx.body.is_null() {
            return MiddlewareInvoke::default();
        }
        let fields = restore_json_value_in_place(&mut ctx.body);
        MiddlewareInvoke {
            outcome: MiddlewareOutcome::Continue,
            fields,
        }
    }

    fn on_stream_end(&self, stream_id: u64) -> String {
        finish_stream_writer(stream_id)
    }
}

fn ensure_key_path_configured() {
    static CONFIGURED: OnceLock<()> = OnceLock::new();
    CONFIGURED.get_or_init(|| {
        let path = buddy_switch_core::modules::config::store_dir().join("redact.key");
        set_key_path(Some(path));
    });
}

/// 同步内置隐私遮罩插件（幂等，随配置开关）：
/// - `privacy.maskOn=true`：链为空时把 `mw-privacy-mask` 装入中间件链，使请求 / 响应 /
///   SSE 事件都经过脱敏与回填；
/// - `privacy.maskOn=false`：若链上只有本插件，则恢复空链，保持旧行为字节 0 变化；
/// - 已由插件宿主注入其他链时不覆盖宿主决定。
///
/// 网关启动（各 `router()` 构建）与策略保存 API 都会调用本函数，因此控制面切换后
/// 下一次请求立即生效，无需重启。
pub fn ensure_installed() {
    ensure_key_path_configured();
    let config = PrivacyConfig::load();
    if config.mask_on && config.model && !local_model::installed() {
        // 后台下载/校验 AstrLink Guard 权重（三个文件、固定 sha256），不阻塞路由构建与请求。
        static DOWNLOAD_STARTED: OnceLock<()> = OnceLock::new();
        let _ = DOWNLOAD_STARTED.get_or_init(|| {
            std::thread::spawn(|| {
                if let Err(e) = local_model::ensure_installed() {
                    eprintln!("[privacy_mask] local model install failed: {e}");
                }
            });
        });
    }
    let chain = middleware::current_chain();
    if config.mask_on {
        if chain.is_empty() {
            let items: Vec<Arc<dyn Middleware>> = vec![Arc::new(PrivacyMaskMiddleware::new())];
            middleware::set_chain(Arc::new(middleware::MiddlewareChain::from_items(items)));
        }
    } else if chain.len() == 1 && chain.has_id(PRIVACY_MIDDLEWARE_ID) {
        middleware::set_chain(Arc::new(middleware::MiddlewareChain::empty()));
    }
}

/// 显式重置链为仅含隐私遮罩（测试 / 宿主启动用）。
pub fn reset_to_privacy_chain() {
    ensure_key_path_configured();
    let items: Vec<Arc<dyn Middleware>> = vec![Arc::new(PrivacyMaskMiddleware::new())];
    middleware::set_chain(Arc::new(middleware::MiddlewareChain::from_items(items)));
}

/* ── HTTP 兜底层：覆盖 chat / messages / responses / trae / qoder ───── */

fn error_response(status: StatusCode, code: &str, message: &str) -> Response {
    let kind = if code == "err.privacy.blocked" {
        "permission_error"
    } else {
        "server_error"
    };
    let body = json!({
        "error": {
            "message": message,
            "type": kind,
            "code": code,
        }
    });
    (
        status,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        )],
        body.to_string(),
    )
        .into_response()
}

fn audit_http_request(fields: Vec<String>, ms: u64, status: MiddlewareAuditStatus) {
    let record = MiddlewareAuditRecord {
        id: PRIVACY_MIDDLEWARE_ID.to_string(),
        hook: Hook::OnRequest,
        ms,
        fields,
        status,
    };
    middleware::audit::persist_host_audit(std::slice::from_ref(&record));
}

/// Axum 全局兜底层：在普通网关 / Trae / Qoder 路由入口做请求脱敏，非流式 JSON 响应回填。
///
/// 统一网关已由 `mw-privacy-mask` 中间件链覆盖请求 / 响应 / SSE，不重复套本层。
pub async fn http_privacy_guard(request: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let config = PrivacyConfig::load();
    if !config.mask_on {
        return next.run(request).await;
    }
    let (mut parts, body) = request.into_parts();
    let bytes = match axum::body::to_bytes(body, usize::MAX).await {
        Ok(b) => b,
        Err(_) => {
            return error_response(
                StatusCode::SERVICE_UNAVAILABLE,
                "err.privacy.mask_failed",
                "请求体读取失败，隐私遮罩拒绝放行",
            );
        }
    };
    let method_needs_body = matches!(
        parts.method,
        axum::http::Method::POST | axum::http::Method::PUT | axum::http::Method::PATCH
    );
    let content_type = parts
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let looks_json = content_type.contains("json")
        || bytes
            .iter()
            .copied()
            .find(|b| !b.is_ascii_whitespace())
            .map(|b| b == b'{' || b == b'[')
            .unwrap_or(false);

    let in_protocol = parts
        .headers
        .get("x-buddy-protocol")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let started = Instant::now();

    let mut out_bytes = bytes.clone();
    if method_needs_body && looks_json && !bytes.is_empty() {
        let raw = String::from_utf8_lossy(&bytes);
        match serde_json::from_str::<Value>(&raw) {
            Ok(mut value) => {
                let protocol = if in_protocol.is_empty() {
                    "chat".to_string()
                } else {
                    in_protocol.clone()
                };
                let model = value
                    .get("model")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                // P4 `request.unredacted`：供应商显式关闭脱敏时跳过请求脱敏，原文放行。
                let unredacted = crate::provider_request::model_provider_unredacted(&model);
                if !unredacted {
                let mut opts = config.options();
                opts.route = format!("{protocol}|||{model}");
                let report = mask_json_value_in_place(&mut value, &opts);
                let ms = started.elapsed().as_millis() as u64;
                record_masking(
                    &protocol,
                    &model,
                    &report.hits,
                    report.blocked,
                    started.elapsed().as_micros() as u64,
                );
                if report.blocked {
                    audit_http_request(
                        report.fields,
                        ms,
                        MiddlewareAuditStatus::Rejected {
                            code: "err.privacy.blocked".into(),
                        },
                    );
                    return error_response(
                        StatusCode::UNPROCESSABLE_ENTITY,
                        "err.privacy.blocked",
                        &format!(
                            "请求包含被隐私策略阻止发送的敏感信息（{} 处命中）",
                            report.hits.len()
                        ),
                    );
                }
                audit_http_request(report.fields, ms, MiddlewareAuditStatus::Continue);
                if report.changed {
                    match serde_json::to_string(&value) {
                        Ok(text) => out_bytes = Bytes::from(text),
                        Err(_) => {
                            audit_http_request(
                                Vec::new(),
                                ms,
                                MiddlewareAuditStatus::Error {
                                    kind: "mask_failed".into(),
                                },
                            );
                            return error_response(
                                StatusCode::SERVICE_UNAVAILABLE,
                                "err.privacy.mask_failed",
                                "脱敏后序列化失败，隐私遮罩拒绝放行",
                            );
                        }
                    }
                }
                }
            }
            Err(_) => {
                audit_http_request(
                    Vec::new(),
                    started.elapsed().as_millis() as u64,
                    MiddlewareAuditStatus::Error {
                        kind: "mask_failed".into(),
                    },
                );
                return error_response(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "err.privacy.mask_failed",
                    "请求体不是合法 JSON，隐私遮罩拒绝放行",
                );
            }
        }
    }

    if out_bytes != bytes {
        parts.headers.insert(
            header::CONTENT_LENGTH,
            HeaderValue::from_str(&out_bytes.len().to_string())
                .unwrap_or_else(|_| HeaderValue::from_static("0")),
        );
    }
    let request = axum::http::Request::from_parts(parts, Body::from(out_bytes));
    let response = next.run(request).await;

    // 非流式 JSON 响应回填；SSE 由中间件链 on_event 处理。
    let (mut resp_parts, resp_body) = response.into_parts();
    let resp_type = resp_parts
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if resp_type.contains("text/event-stream") || resp_type.contains("octet-stream") {
        return Response::from_parts(resp_parts, resp_body);
    }
    let resp_bytes = match axum::body::to_bytes(resp_body, usize::MAX).await {
        Ok(b) => b,
        Err(_) => return error_response(
            StatusCode::BAD_GATEWAY,
            "err.privacy.mask_failed",
            "响应体读取失败，无法回填占位符",
        ),
    };
    let looks_json_resp = resp_type.contains("json")
        || resp_bytes
            .iter()
            .copied()
            .find(|b| !b.is_ascii_whitespace())
            .map(|b| b == b'{' || b == b'[')
            .unwrap_or(false);
    if looks_json_resp && !resp_bytes.is_empty() {
        let raw = String::from_utf8_lossy(&resp_bytes);
        if let Ok((restored, fields)) = restore_json_text(&raw) {
            if !fields.is_empty() {
                let changed = Bytes::from(restored);
                resp_parts.headers.remove(header::CONTENT_LENGTH);
                resp_parts.headers.insert(
                    header::CONTENT_LENGTH,
                    HeaderValue::from_str(&changed.len().to_string())
                        .unwrap_or_else(|_| HeaderValue::from_static("0")),
                );
                return Response::from_parts(resp_parts, Body::from(changed));
            }
        }
    }
    Response::from_parts(resp_parts, Body::from(resp_bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_is_stable_and_restorable() {
        clear_values();
        let opts = MaskOptions::mask_mode(Action::Mask);
        let a = mask("key sk-abcdefghijklmnopqrstuvwx and alice@acme.io", &opts);
        let b = mask("again sk-abcdefghijklmnopqrstuvwx", &opts);
        assert_eq!(a.text.matches("{{API_KEY_").count(), 1);
        assert!(b.text.contains("{{API_KEY_"));
        let first = a
            .text
            .split_whitespace()
            .find(|w| w.starts_with("{{API_KEY_"))
            .unwrap();
        assert!(b.text.contains(first));
        assert_eq!(restore(&a.text), "key sk-abcdefghijklmnopqrstuvwx and alice@acme.io");
    }

    #[test]
    fn writer_restores_split_placeholder() {
        clear_values();
        let opts = MaskOptions::mask_mode(Action::Mask);
        let masked = mask("mail bob@acme.org", &opts).text;
        let p = masked.split_whitespace().nth(1).unwrap();
        let split = p.len() / 2;
        let mut w = RestoreWriter::new();
        let mut out = w.write(&p[..split]);
        out.push_str(&w.write(&p[split..]));
        out.push_str(&w.flush());
        assert_eq!(out, "bob@acme.org");
    }

    #[test]
    fn preview_does_not_remember() {
        clear_values();
        let opts = MaskOptions::mask_mode(Action::Mask);
        let shown = preview("mail preview-only@acme.org", &opts);
        assert!(shown.contains("{{EMAIL_"));
        assert_eq!(restore(&shown), shown);
    }

    #[test]
    fn live_ocr_probe() {
        use base64::Engine as _;
        let Ok(path) = std::env::var("OCR_PROBE_IMAGE") else { return };
        let bytes = std::fs::read(path).unwrap();
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        let out = images::mask_image_base64("image/png", &data, &MaskOptions::mask_mode(Action::Mask));
        eprintln!("changed={} hits={:?} unread={:?} type={}", out.changed, out.hits, out.unread, out.media_type);
        assert!(out.changed, "ocr failed: {:?}", out.unread);
        assert!(out.hits.iter().any(|h| h.kind == "API_KEY"));
    }

    #[test]
    fn clean_memo_short_circuits_long_clean_text() {
        reset_clean_memo();
        let opts = MaskOptions::mask_mode(Action::Mask);
        let long = "普通内容，没有任何敏感信息。".repeat(200);
        let first = mask(&long, &opts);
        assert!(first.hits.is_empty());
        assert_eq!(first.text, long);
        let second = mask(&long, &opts);
        assert!(second.hits.is_empty());
        assert_eq!(second.text, long);
    }

    #[test]
    fn image_data_url_is_left_intact_when_unreadable_or_no_text() {
        clear_values();
        let (media, data) = images::tiny_png(24, 24);
        let url = format!("data:{media};base64,{data}");
        let mut value = json!({"messages": [{"role": "user", "content": [{"type": "image_url", "image_url": {"url": url}}]}]});
        let before = value.clone();
        let report = mask_json_value_in_place(&mut value, &MaskOptions::mask_mode(Action::Mask));
        assert!(!report.changed);
        assert_eq!(value, before, "空白图/无 OCR 时图片必须逐字节保持原样");

        // 对象形态
        let obj = json!({"type": "image", "source": {"type": "base64", "media_type": media, "data": data}});
        let mut value2 = json!({"content": [obj]});
        let before2 = value2.clone();
        let r2 = mask_json_value_in_place(&mut value2, &MaskOptions::mask_mode(Action::Mask));
        assert!(!r2.changed);
        assert_eq!(value2, before2);

        // 损坏 base64 不应误伤或崩溃
        let bad = json!({"data": "@@@not-base64@@@", "media_type": "image/png"});
        let mut value3 = bad.clone();
        let r3 = mask_json_value_in_place(&mut value3, &MaskOptions::mask_mode(Action::Mask));
        assert!(!r3.changed);
        assert_eq!(value3, bad);
    }

    #[test]
    fn shape_replaces_secret_with_lookalike_and_restores() {
        clear_values();
        let mut opts = MaskOptions::mask_mode(Action::Mask);
        opts.shape = true;
        let original = "connect sk-proj-Da7aPr3f1xQm9Wt4Ry2Lk8Vn now";
        let first = mask(original, &opts);
        assert_eq!(first.hits.len(), 1, "{first:?}");
        assert!(!first.text.contains("{{"));
        assert!(!first.text.contains("Da7aPr3f1xQm9Wt4Ry2Lk8Vn"));
        let token = first.text.split_whitespace().nth(1).unwrap().to_string();
        assert!(token.starts_with("sk-proj-"), "{token}");
        assert_eq!(token.len(), "sk-proj-Da7aPr3f1xQm9Wt4Ry2Lk8Vn".len());
        assert_eq!(value_of(&token).as_deref(), Some("sk-proj-Da7aPr3f1xQm9Wt4Ry2Lk8Vn"));
        let second = mask(original, &opts);
        assert_eq!(second.text, first.text, "同值同伪形");
        assert_eq!(restore(&first.text), original);
        // 流式跨 chunk 回填伪形 token。
        let mut w = RestoreWriter::new();
        let mut out = w.write(&first.text[..8]);
        out.push_str(&w.write(&first.text[8..]));
        out.push_str(&w.flush());
        assert_eq!(out, original);
    }

    /// 移植 magpie `redact/putback.go` 的评估结论（不是遗漏）：
    /// 本仓脱敏是**确定性**的（同值同占位 / 同伪形），且请求侧会对回传的 assistant /
    /// thinking 文本重新脱敏、`signature` 字段两侧都跳过 ⇒ 响应回填后的真实值在下一轮
    /// 会被换回**同一个**占位符，签名所覆盖的文本逐字一致，无需额外的「还原映射表」。
    #[test]
    fn masked_signed_turn_roundtrips_without_putback_map() {
        clear_values();
        let mut opts = MaskOptions::mask_mode(Action::Mask);
        opts.shape = true;
        let original = json!({
            "messages": [
                {"role": "user", "content": "我的邮箱是 alice@acme.io"},
                {
                    "role": "assistant",
                    "content": [
                        {"type": "thinking", "thinking": "用户邮箱 alice@acme.io", "signature": "SIG-UNCHANGED"},
                        {"type": "text", "text": "已记录 alice@acme.io"}
                    ]
                }
            ]
        });
        // 第一轮：发给上游的请求（脱敏后）。
        let mut first = original.clone();
        mask_json_value_in_place(&mut first, &opts);
        let assistant = &first["messages"][1]["content"];
        let masked_thinking = assistant[0]["thinking"].as_str().unwrap().to_string();
        let masked_text = assistant[1]["text"].as_str().unwrap().to_string();
        let signature = assistant[0]["signature"].as_str().unwrap().to_string();
        assert!(!masked_thinking.contains("alice@acme.io"));
        assert!(!masked_text.contains("alice@acme.io"));
        assert_eq!(signature, "SIG-UNCHANGED", "签名在请求侧跳过脱敏");

        // 厂商响应带占位符 → 回填给客户端（真实值回来，签名原样）。
        let mut response = json!({
            "content": [
                {"type": "thinking", "thinking": masked_thinking, "signature": signature},
                {"type": "text", "text": masked_text}
            ]
        });
        restore_json_value_in_place(&mut response);
        let restored_thinking = response["content"][0]["thinking"].as_str().unwrap();
        let restored_text = response["content"][1]["text"].as_str().unwrap();
        assert!(restored_thinking.contains("alice@acme.io"));
        assert!(restored_text.contains("alice@acme.io"));
        assert_eq!(response["content"][0]["signature"], "SIG-UNCHANGED");

        // 第二轮：客户端把带真实值的 assistant 轮回传 → 再次脱敏必须逐字回到第一轮。
        let mut second = json!({
            "messages": [
                {"role": "user", "content": "我的邮箱是 alice@acme.io"},
                {
                    "role": "assistant",
                    "content": [
                        {"type": "thinking", "thinking": restored_thinking, "signature": signature},
                        {"type": "text", "text": restored_text}
                    ]
                }
            ]
        });
        mask_json_value_in_place(&mut second, &opts);
        assert_eq!(
            second["messages"][1]["content"], first["messages"][1]["content"],
            "确定性重脱敏保证签名覆盖的文本与第一轮逐字一致"
        );
    }

    #[test]
    fn username_and_ip_use_standin_even_without_shape() {
        clear_values();
        let opts = MaskOptions::mask_mode(Action::Mask);
        let mut opts = opts;
        opts.categories.insert("ip".to_string(), true);
        let ip_text = "server 8.8.8.8 ready";
        let masked = mask(ip_text, &opts);
        assert!(masked.text.contains("public-ip-"), "{}", masked.text);
        assert!(!masked.text.contains("8.8.8.8"));
        assert_eq!(restore(&masked.text), ip_text);
        let token = masked
            .text
            .split_whitespace()
            .find(|w| w.starts_with("public-ip-"))
            .unwrap();
        assert_eq!(restore(&format!("{token}.lan")), format!("{token}.lan"));
    }

    #[test]
    fn scrub_memo_matches_direct_scrub_for_long_text() {
        let long = format!("{} key sk-abcdefghijklmnopqrstuvwx end", "x".repeat(300));
        let a = scrub(&long);
        let b = scrub(&long);
        assert_eq!(a, b);
        assert!(a.contains("[REDACTED:API_KEY]"));
        assert!(!a.contains("sk-abcdefghijklmnopqrstuvwx"));
    }

    #[test]
    fn scrub_removes_secret_without_placeholder() {
        let out = scrub("token sk-abcdefghijklmnopqrstuvwx");
        assert!(out.contains("[REDACTED:API_KEY]"));
        assert!(!out.contains("sk-abcdefghijklmnopqrstuvwx"));
        assert!(!out.contains("{{"));
    }

    #[test]
    fn json_masks_arguments_and_restores() {
        clear_values();
        let body = json!({
            "model": "gpt-4o",
            "messages": [{"role": "user", "content": "contact alice@acme.io"}],
            "tools": [{"type": "function", "function": {"name": "run", "arguments": "{\"api_key\":\"sk-abcdefghijklmnopqrstuvwx\"}"}}],
            "signature": "alice@acme.io"
        });
        let mut value = body.clone();
        let report = mask_json_value_in_place(&mut value, &MaskOptions::mask_mode(Action::Mask));
        assert!(report.changed);
        let text = value.to_string();
        assert!(!value["messages"][0]["content"].as_str().unwrap().contains("alice@acme.io"));
        assert!(!text.contains("sk-abcdefghijklmnopqrstuvwx"));
        assert_eq!(value["signature"], "alice@acme.io");
        let fields = restore_json_value_in_place(&mut value);
        assert!(!fields.is_empty());
        assert_eq!(value, body);
    }

    #[test]
    fn warn_keeps_text_and_block_marks() {
        clear_values();
        let warn = mask("mail alice@acme.io", &MaskOptions::mask_mode(Action::Warn));
        assert_eq!(warn.text, "mail alice@acme.io");
        assert!(warn.hits.iter().all(|h| h.action == "warn"));
        let block = mask("mail alice@acme.io", &MaskOptions::mask_mode(Action::Block));
        assert!(block.blocked());
    }

    #[test]
    fn builtin_rules_cover_magpie_core() {
        clear_values();
        let opts = MaskOptions::mask_mode(Action::Mask);
        let cases: &[(&str, &str)] = &[
            ("sk-ant-api03-abcdefghijklmnopqrstuvwx", "API_KEY"),
            ("ghp_abcdefghijklmnopqrstuvwxyz0123456789", "API_KEY"),
            ("AKIAIOSFODNN7EXAMPLE", "API_KEY"),
            ("eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.abcdefghijklmnopqrstuv", "TOKEN"),
            ("-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA\n-----END RSA PRIVATE KEY-----", "PRIVATE_KEY"),
            ("https://user:pass123@example.com/path", "PASSWORD"),
            ("password=SuperSecret123", "SECRET"),
            ("Authorization: Bearer abcdefghijklmnop1234", "TOKEN"),
            ("alice@acme.io", "EMAIL"),
            ("call 13800138000 now", "PHONE"),
            ("11010519491231002X", "ID_CARD"),
            ("4111 1111 1111 1111", "BANK_CARD"),
            ("234-56-7890", "SSN"),
            ("DE89370400440532013000", "IBAN"),
            ("AA:BB:CC:DD:EE:FF", "MAC"),
        ];
        for (input, kind) in cases {
            let out = mask(input, &opts);
            assert!(
                out.hits.iter().any(|h| h.kind == *kind),
                "expected {kind} in {input:?}, got {:?}",
                out.hits.iter().map(|h| &h.kind).collect::<Vec<_>>()
            );
            assert_ne!(out.text, *input, "命中必须被替换：{input:?}");
            assert_eq!(restore(&out.text), *input, "回填必须还原：{input:?}");
        }
    }

    #[test]
    fn gitleaks_aligned_rules_cover_cloud_tools_and_webhooks() {
        clear_values();
        let opts = MaskOptions::mask_mode(Action::Mask);
        let discord_bot = format!("M{}.BBBBBB.{}", "A".repeat(23), "C".repeat(27));
        // 仅用固定的虚构填充生成样本，保留每个规则族的格式和长度。
        let cases: Vec<(String, &str)> = vec![
            (format!("LTAI{}", "TEST00".repeat(3)), "API_KEY"),
            (format!("AKID{}", "TEST".repeat(8)), "API_KEY"),
            (format!("glrt-{}00", "TEST_0".repeat(4)), "API_KEY"),
            (format!("shpat_{}", "face".repeat(8)), "API_KEY"),
            (format!("GOCSPX-{}", "FIXTURE".repeat(4)), "API_KEY"),
            (format!("lin_api_{}", "TEST".repeat(10)), "API_KEY"),
            (format!("figd_{}", "TEST".repeat(10)), "API_KEY"),
            (format!("SK{}", "dead".repeat(8)), "TOKEN"),
            (format!("000000000:AA{}", "TST".repeat(11)), "TOKEN"),
            (discord_bot, "TOKEN"),
            (
                format!(
                    "https://hooks.slack.com/services/TTEST0000/BTEST0000/{}",
                    "TEST".repeat(6)
                ),
                "TOKEN",
            ),
            (
                format!("aws_secret_access_key = {}", "TEST+/00".repeat(5)),
                "SECRET",
            ),
        ];
        for (input, kind) in cases {
            let out = mask(&input, &opts);
            assert!(
                out.hits.iter().any(|hit| hit.kind == *kind),
                "expected {kind} in {input:?}, got {:?}",
                out.hits.iter().map(|hit| &hit.kind).collect::<Vec<_>>()
            );
            assert_ne!(out.text, input, "命中必须被替换：{input:?}");
            assert_eq!(restore(&out.text), input, "回填必须还原：{input:?}");
        }
    }

    #[tokio::test]
    async fn sse_events_restore_split_placeholder_across_events() {
        clear_values();
        let masked = mask("alice@acme.io", &MaskOptions::mask_mode(Action::Mask));
        let p = masked.text;
        let mid = p.len() / 2;
        let first = &p[..mid];
        let second = &p[mid..];
        let chain = Arc::new(middleware::MiddlewareChain::from_items(vec![
            Arc::new(PrivacyMaskMiddleware::new()),
        ]));
        let frames = vec![
            format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"{first}\"}}}}]}}\n\n"),
            format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"{second}\"}}}}]}}\n\n"),
            "data: [DONE]\n\n".to_string(),
        ];
        let upstream = futures_util::stream::iter(
            frames
                .into_iter()
                .map(|f| Ok::<Bytes, std::io::Error>(Bytes::from(f))),
        );
        let wrapped = middleware::sse::wrap_event_stream(chain, "chat", upstream);
        let chunks: Vec<Bytes> = futures_util::StreamExt::collect::<Vec<_>>(wrapped)
            .await
            .into_iter()
            .map(Result::unwrap)
            .collect();
        let text: String = chunks
            .into_iter()
            .map(|c| String::from_utf8_lossy(&c).into_owned())
            .collect();
        assert!(text.contains("alice@acme.io"), "跨事件拆分的占位符必须回填：{text}");
        assert!(!text.contains("{{EMAIL_"), "响应里不应残留占位符：{text}");
    }

    fn write_test_policies(mask_on: bool, mode: &str, custom: Value) {
        let saved = buddy_switch_core::modules::v4_policies::save_v4_policies(&json!({
            "privacy": { "maskOn": mask_on, "maskMode": mode, "maskCustom": custom }
        }))
        .expect("save policies");
        assert_eq!(saved["privacy"]["maskOn"], mask_on);
    }

    #[tokio::test]
    async fn privacy_middleware_masks_request_and_restores_response() {
        clear_values();
        let guard = crate::test_env::HomeEnvGuard::set(std::env::temp_dir().join(format!(
            "buddy-privacy-mw-{}",
            uuid::Uuid::new_v4()
        )));
        write_test_policies(true, "mask", json!([{"label": "Ticket", "pattern": "PROJECT-X", "mode": "mask"}]));

        let mw = PrivacyMaskMiddleware::new();
        let original = json!({
            "model": "gpt-4o",
            "messages": [{"role": "user", "content": "mail alice@acme.io code PROJECT-X key sk-abcdefghijklmnopqrstuvwx"}]
        });
        let mut req = RequestCtx {
            protocol: "chat".into(),
            client: None,
            namespace: None,
            model: "gpt-4o".into(),
            body: original.clone(),
            trace_id: None,
            body_touched: false,
        };
        let invoke = mw.on_request(&mut req);
        assert!(matches!(invoke.outcome, MiddlewareOutcome::Continue));
        let sent = req.body.to_string();
        assert!(!sent.contains("alice@acme.io"));
        assert!(!sent.contains("PROJECT-X"));
        assert!(!sent.contains("sk-abcdefghijklmnopqrstuvwx"));
        assert!(sent.contains("{{EMAIL_"));
        assert!(sent.contains("{{TICKET_"));

        // 模拟上游按原样把脱敏后的文本带回（含被拆开的占位符）
        let mut resp = ResponseCtx {
            protocol: "chat".into(),
            status: 200,
            body: json!({"choices": [{"message": {"role": "assistant", "content": format!("echo: {sent}")}}]}),
        };
        let rinvoke = mw.on_response(&mut resp);
        assert!(matches!(rinvoke.outcome, MiddlewareOutcome::Continue));
        let content = resp.body["choices"][0]["message"]["content"].as_str().unwrap();
        assert!(content.contains("alice@acme.io"), "{content}");
        assert!(content.contains("PROJECT-X"));
        assert!(content.contains("sk-abcdefghijklmnopqrstuvwx"));
        assert!(!content.contains("{{"));
        drop(guard);
    }

    #[tokio::test]
    async fn privacy_middleware_blocks_in_block_mode() {
        clear_values();
        let _guard = crate::test_env::HomeEnvGuard::set(std::env::temp_dir().join(format!(
            "buddy-privacy-block-{}",
            uuid::Uuid::new_v4()
        )));
        write_test_policies(true, "block", json!([]));
        let mw = PrivacyMaskMiddleware::new();
        let mut req = RequestCtx {
            protocol: "chat".into(),
            body: json!({"model": "gpt-4o", "messages": [{"role": "user", "content": "alice@acme.io"}]}),
            ..Default::default()
        };
        let invoke = mw.on_request(&mut req);
        match invoke.outcome {
            MiddlewareOutcome::Reject { code, .. } => assert_eq!(code, "err.privacy.blocked"),
            other => panic!("expected reject, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn privacy_middleware_skips_mask_when_provider_unredacted() {
        clear_values();
        let guard = crate::test_env::HomeEnvGuard::set(std::env::temp_dir().join(format!(
            "buddy-privacy-unredacted-{}",
            uuid::Uuid::new_v4()
        )));
        write_test_policies(true, "mask", json!([]));
        let store = guard.home.join(".buddy-switch");
        std::fs::create_dir_all(&store).ok();
        let records = json!({
            "version": 1,
            "providers": [{ "id": "unredacted-p", "name": "u", "request": { "unredacted": true } }]
        });
        std::fs::write(store.join("providers.json"), serde_json::to_string(&records).unwrap())
            .expect("写隔离 providers.json");
        buddy_switch_core::modules::providers::invalidate_cache();

        let mw = PrivacyMaskMiddleware::new();
        let original = json!({
            "model": "unredacted-p/gpt-4o",
            "messages": [{"role": "user", "content": "mail alice@acme.io"}]
        });
        let mut req = RequestCtx {
            protocol: "chat".into(),
            client: None,
            namespace: None,
            model: "unredacted-p/gpt-4o".into(),
            body: original.clone(),
            trace_id: None,
            body_touched: false,
        };
        let invoke = mw.on_request(&mut req);
        assert!(matches!(invoke.outcome, MiddlewareOutcome::Continue));
        let sent = req.body.to_string();
        assert!(sent.contains("alice@acme.io"), "unredacted 供应商必须保留原文: {sent}");
        assert!(!sent.contains("{{EMAIL_"), "unredacted 不应生成占位符: {sent}");

        // 对照：未标记 unredacted（或无记录）的供应商仍脱敏。
        let mut req2 = RequestCtx {
            model: "other-p/gpt-4o".into(),
            body: original.clone(),
            ..Default::default()
        };
        let invoke2 = mw.on_request(&mut req2);
        assert!(matches!(invoke2.outcome, MiddlewareOutcome::Continue));
        assert!(!req2.body.to_string().contains("alice@acme.io"), "普通供应商仍须脱敏");
        drop(guard);
    }

    #[tokio::test]
    async fn http_privacy_guard_skips_mask_when_provider_unredacted() {
        use axum::routing::post;
        use tower::ServiceExt;
        clear_values();
        let guard = crate::test_env::HomeEnvGuard::set(std::env::temp_dir().join(format!(
            "buddy-privacy-http-unredacted-{}",
            uuid::Uuid::new_v4()
        )));
        write_test_policies(true, "mask", json!([]));
        let store = guard.home.join(".buddy-switch");
        std::fs::create_dir_all(&store).ok();
        let records = json!({
            "version": 1,
            "providers": [{ "id": "unredacted-p", "name": "u", "request": { "unredacted": true } }]
        });
        std::fs::write(store.join("providers.json"), serde_json::to_string(&records).unwrap())
            .expect("写隔离 providers.json");
        buddy_switch_core::modules::providers::invalidate_cache();

        let seen = Arc::new(Mutex::new(String::new()));
        let seen_clone = seen.clone();
        let app = axum::Router::new()
            .route(
                "/v1/chat/completions",
                post(move |axum::Json(body): axum::Json<Value>| {
                    let seen = seen_clone.clone();
                    async move {
                        *seen.lock().unwrap() = body.to_string();
                        axum::Json(body)
                    }
                }),
            )
            .layer(axum::middleware::from_fn(http_privacy_guard));
        let payload = json!({"model": "unredacted-p/gpt-4o", "messages": [{"role": "user", "content": "mail alice@acme.io"}]});
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/v1/chat/completions")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            seen.lock().unwrap().contains("alice@acme.io"),
            "unredacted 供应商的上游必须看到原文"
        );
        drop(guard);
    }

    #[tokio::test]
    async fn http_privacy_guard_masks_upstream_and_restores_client() {
        use axum::routing::post;
        use tower::ServiceExt;
        clear_values();
        let _guard = crate::test_env::HomeEnvGuard::set(std::env::temp_dir().join(format!(
            "buddy-privacy-http-{}",
            uuid::Uuid::new_v4()
        )));
        write_test_policies(true, "mask", json!([]));
        let seen = Arc::new(Mutex::new(String::new()));
        let seen_clone = seen.clone();
        let app = axum::Router::new()
            .route(
                "/v1/chat/completions",
                post(move |axum::Json(body): axum::Json<Value>| {
                    let seen = seen_clone.clone();
                    async move {
                        *seen.lock().unwrap() = body.to_string();
                        axum::Json(body)
                    }
                }),
            )
            .layer(axum::middleware::from_fn(http_privacy_guard));
        let payload = json!({"model": "gpt-4o", "messages": [{"role": "user", "content": "mail alice@acme.io"}]});
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/v1/chat/completions")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(!seen.lock().unwrap().contains("alice@acme.io"), "上游不得看到原文");
        assert!(text.contains("alice@acme.io"), "客户端应收到回填后的原文: {text}");
    }

    #[tokio::test]
    async fn http_privacy_guard_returns_422_for_block_mode() {
        use axum::routing::post;
        use tower::ServiceExt;
        clear_values();
        let _guard = crate::test_env::HomeEnvGuard::set(std::env::temp_dir().join(format!(
            "buddy-privacy-http-block-{}",
            uuid::Uuid::new_v4()
        )));
        write_test_policies(true, "block", json!([]));
        let called = Arc::new(Mutex::new(false));
        let called_clone = called.clone();
        let app = axum::Router::new()
            .route(
                "/v1/chat/completions",
                post(move || {
                    let called = called_clone.clone();
                    async move {
                        *called.lock().unwrap() = true;
                        StatusCode::OK
                    }
                }),
            )
            .layer(axum::middleware::from_fn(http_privacy_guard));
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/v1/chat/completions")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({"messages": [{"content": "alice@acme.io"}]}).to_string()))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("err.privacy.blocked"), "{text}");
        assert!(!*called.lock().unwrap(), "block 模式不得调用上游 handler");
    }

    #[test]
    fn email_needs_a_real_mail_domain_like_magpie() {
        let opts = MaskOptions::mask_mode(Action::Mask);
        for s in [
            "xxx@Agents.md",
            "follow docs@AGENTS.md",
            "x@pytest.fixture",
            "def@pytest.mark.parametrize",
            "cls@dataclasses.dataclass",
            "x@build.io.12",
            "a@b.co.x_y",
            "system@plt",
            "bob@example.org",
            "git@github.com",
        ] {
            let r = mask(&format!("look at {s} now"), &opts);
            assert!(r.hits.is_empty(), "{s} 不应脱敏: {:?}", r.text);
        }
        for s in [
            "rina.k@fastmail.com",
            "dev@startup.io",
            "me@notes.md",
            "ops@corp.example.co.uk",
            "x@company.ai",
            "li.wei@qq.com",
            "admin@build.local",
            "ops@mail.corp",
            "j@Gmail.COM",
            "alice.smith@acme.com.pdf",
        ] {
            let r = mask(&format!("mail {s} today"), &opts);
            assert!(!r.hits.is_empty(), "{s} 应脱敏");
            assert!(!r.text.contains(s), "{s} 原文泄漏: {}", r.text);
        }
    }

    #[test]
    fn allow_kept_keeps_previously_masked_value_masked() {
        clear_values();
        reset_allow_kept();
        let mut opts = MaskOptions::mask_mode(Action::Mask);
        opts.route = "route-a/chat".to_string();
        let text = "secret key sk-abcdefghijklmnopqrstuvwx stays";
        let first = mask(text, &opts);
        assert!(first.text.contains("{{API_KEY_"));
        let mut allowed = opts.clone();
        allowed.allow = vec!["sk-abcdefghijklmnopqrstuvwx".to_string()];
        // 同一路由、同一文本里之前已遮罩：加入 allow 后仍保持遮罩（缓存前缀不变）。
        let again = mask(text, &allowed);
        assert!(again.text.contains("{{API_KEY_"));
        // 换一条路由：allowkept 按路由隔离，同一文本按 allow 放行。
        let mut other_route = allowed.clone();
        other_route.route = "route-b/chat".to_string();
        let other = mask(text, &other_route);
        assert_eq!(other.text, text);
        // 同一路由的新文本按 allow 放行。
        let fresh = mask("another sk-abcdefghijklmnopqrstuvwx", &allowed);
        assert_eq!(fresh.text, "another sk-abcdefghijklmnopqrstuvwx");
        reset_allow_kept();
    }

    #[test]
    fn phone_does_not_mask_order_ids_but_masks_phone_fields() {
        clear_values();
        let opts = MaskOptions::mask_mode(Action::Mask);
        assert!(mask("订单号 13800138000 已发货", &opts).hits.is_empty());
        assert!(!mask("我的手机号是 13800138000", &opts).hits.is_empty());
        assert!(mask("order_id 13800138000", &opts).hits.is_empty());
        let mut phone_doc = json!({"phone": "13800138000"});
        let r = mask_json_value_in_place(&mut phone_doc, &opts);
        assert!(r.changed);
        let mut order_doc = json!({"order_id": "13800138000"});
        let r2 = mask_json_value_in_place(&mut order_doc, &opts);
        assert!(!r2.changed, "{order_doc}");
    }

    #[test]
    fn secret_name_filters_token_counts() {
        assert!(secret_name("api_key"));
        assert!(secret_name("Authorization"));
        assert!(secret_name("db_pass"));
        assert!(!secret_name("max_tokens"));
        assert!(!secret_name("token_count"));
        assert!(!secret_name("public_key"));
    }

    #[test]
    fn custom_literal_rule_and_allowlist() {
        clear_values();
        let opts = MaskOptions {
            secrets: false,
            personal: false,
            action: Action::Mask,
            rules: vec![CustomRule {
                kind: "Ticket".into(),
                literal: Some("PROJECT-X".into()),
                ..Default::default()
            }],
            allow: vec!["deploy*".into()],
            ..Default::default()
        };
        let out = mask("PROJECT-X and deploy-secret", &opts);
        assert!(out.text.contains("{{TICKET_"));
        assert!(!out.text.contains("PROJECT-X"));
    }
}