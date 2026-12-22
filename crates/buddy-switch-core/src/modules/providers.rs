//! §C 供应商（magpie Provider）台账与统一网关「供应商」tab 后端。
//!
//! 宿主契约（前端封装 `src/lib/api/providers.ts`，命令名/`{ payload }` 包装不可改）：
//! - `list(payload)`   → `{ providers: GatewayProvider[], presets: GatewayProviderPreset[] }`
//! - `save(payload)`   → 保存后的完整 `GatewayProvider`（payload 为 `{ provider }`）
//! - `delete(payload)` → `{ ok }`（payload 为 `{ id }`）
//! - `test(payload)`   → `{ ok, status?, latencyMs, message, models? }`（payload 为 provider 字段平铺）
//! - `models(payload)`  → `{ ok, models, message? }`
//!
//! 台账文件：`config::store_dir()/providers.json`（原子写；缺失返回空；损坏由
//! `state_store::load_json_or_default` 兜底为空并 eprintln，不 panic）。
//!
//! 注意：`list` 返回的 provider **包含明文 apiKey**（§D Agent 绑定在
//! `crate::modules::providers::list(json!({}))` 里直接读取 `apiKey` 字段），
//! 前端展示时自行掩码；这里不做脱敏。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::modules::config;
use crate::modules::gateway_namespace;
use crate::modules::state_store;

#[path = "providers_presets.rs"]
mod presets;
#[path = "providers_http.rs"]
mod http;

/// 台账记录（camelCase 序列化，与前端 `GatewayProvider` 字段契约一致，不得改名）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ProviderRecord {
    id: String,
    name: String,
    base_url: String,
    api_key: String,
    api_format: String,
    models: Vec<String>,
    preset_id: Option<String>,
    enabled: bool,
    notes: Option<String>,
    created_at: Option<i64>,
    updated_at: Option<i64>,
    /// 最近一次连通性测试时间（RFC3339 UTC 秒精度字符串，如 `2026-12-20T08:00:00Z`；从未测试为 None）。
    last_tested_at: Option<String>,
    /// 最近一次测试结果："ok" / "failed"（从未测试为 None）。
    last_test_status: Option<String>,
    /// A2 §13.5 独立端口（opt-in，默认关）：`None`=关；`Some(1024..=65535)` 为该 provider
    /// 专属本地监听端口（只回环、统一 Key 鉴权、裸模型名、共用同一 relay/配额）。
    /// 运行时起停 / 冲突 bind 由宿主（B2）的 DedicatedPortManager 负责，core 只存字段 + 校验。
    #[serde(default)]
    dedicated_port: Option<u16>,
    /// O5 显式模型列表 URL（camelCase `modelsUrl`）：`None`=按 baseUrl 自动推导候选；
    /// `Some(url)`=拉取 / 测试模型时只使用该地址（对齐 cc-switch modelsUrlOverride）。
    #[serde(default)]
    models_url: Option<String>,
    /// O6 自定义 Logo（camelCase `logoDataUrl`）：仅接受 `data:image/png;base64,` 内联 PNG，
    /// 保存时做前缀 / 大小 / magic bytes / IHDR 尺寸校验；`None`=使用确定性品牌瓦片。
    #[serde(default)]
    logo_data_url: Option<String>,
}

impl Default for ProviderRecord {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            base_url: String::new(),
            api_key: String::new(),
            api_format: "openai-chat".to_string(),
            models: Vec::new(),
            preset_id: None,
            enabled: true,
            notes: None,
            created_at: None,
            updated_at: None,
            last_tested_at: None,
            last_test_status: None,
            dedicated_port: None,
            models_url: None,
            logo_data_url: None,
        }
    }
}

/// 台账文件外层结构（`version` 便于将来迁移）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct ProvidersFile {
    version: u32,
    providers: Vec<ProviderRecord>,
}

/// 同进程内 save/delete 的读-改-写串行化（用户低频操作，简单互斥即可）。
static STORE_LOCK: Mutex<()> = Mutex::new(());

// ---------------------------------------------------------------------------
// §13.2 平台订阅账号只读投影（kind = "platform"）
// ---------------------------------------------------------------------------

/// 稳定错误码：对 platform 只读投影执行编辑 / 删除。
pub const CODE_PROVIDER_READONLY: &str = "provider_readonly";
/// 稳定错误码：平台命名空间无可用账号（或未启用），无法绑定。
pub const CODE_PLATFORM_UNAVAILABLE: &str = "provider_platform_unavailable";

/// 把 core 错误字符串里的 `[code]` 前缀拆成 `(code, message)`。
///
/// core 宿主入口统一用 `[code] 中文文案` 传递稳定码（Tauri 原样透传给前端；
/// server handler 据此写 HTTP 信封的精确 `code`）。无前缀 / 码形非法时返回 `None`。
pub fn split_coded_error(error: &str) -> Option<(&str, &str)> {
    let trimmed = error.trim_start();
    let rest = trimmed.strip_prefix('[')?;
    let (code, tail) = rest.split_once(']')?;
    let valid = !code.is_empty()
        && code
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !valid {
        return None;
    }
    Some((code, tail.trim_start()))
}

/// 构造带稳定码前缀的错误字符串。
pub fn coded_error(code: &str, message: impl Into<String>) -> String {
    format!("[{code}] {}", message.into())
}

/// 平台命名空间的中文展示名（core 不接 i18n 文案键，这里给稳定中文兜底；
/// 前端 providers 页另有自己的 SCOPES 文案，二者仅用于台账 / 错误回显）。
pub(crate) fn platform_display_name(id: &str) -> String {
    let label = match id {
        "wb-cn" => "WorkBuddy 国内版",
        "wb-global" => "WorkBuddy 国际版",
        "trae-cn" => "Trae 国内版",
        "trae-global" => "Trae 国际版",
        "qoder-cn" => "Qoder 国内版",
        "qoder-global" => "Qoder 国际版",
        "doubao" => "豆包",
        other => other,
    };
    label.to_string()
}

/// 读取统一网关配置（`gateway_unified.json`）；缺失 / 损坏按空对象处理。
fn load_unified_config() -> Value {
    let path = config::store_dir().join("gateway_unified.json");
    state_store::load_json_or_default::<Value>(path)
}

/// 统一网关本机端点 `(base_url 含 /v1, root_url 不含 /v1)`。
/// 配置缺失时回落 `http://127.0.0.1:57892`（与前端默认端口一致）。
fn unified_endpoint_from_config(cfg: &Value) -> (String, String) {
    let bind = cfg
        .get("bind_addr")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("127.0.0.1");
    let port = cfg
        .get("port")
        .and_then(Value::as_u64)
        .filter(|p| (1..=65535).contains(p))
        .unwrap_or(57892);
    let root = format!("http://{bind}:{port}");
    (format!("{root}/v1"), root)
}

/// 命名空间是否在统一网关配置里启用（`namespaces` 数组精确包含 id）。
fn unified_namespace_enabled(cfg: &Value, id: &str) -> bool {
    cfg.get("namespaces")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .any(|ns| ns == id)
        })
        .unwrap_or(false)
}

/// 单个平台命名空间 → 只读 ProviderView 投影（纯函数，便于单测）。
///
/// 字段契约与前端 `ProviderPlatformProjection`
/// （`src/v4/features/providers/providers-impact.ts`）及规格 §13.2 对齐：
/// `kind:"platform"`、`readOnly:true`、`source:"platform-projection"`、
/// 账号计数 / 启用态 / 网关端点；`models` 由宿主层
/// `buddy_switch_gateway::unified::platform_projection::enrich_platform_projection` 富化。
pub fn platform_projection_json(
    spec: &gateway_namespace::NamespaceSpec,
    account_count: usize,
    enabled: bool,
    base_url: &str,
) -> Value {
    let product = spec.product.as_str();
    let region = match spec.id {
        "wb-cn" | "trae-cn" | "qoder-cn" => "cn",
        "wb-global" | "trae-global" | "qoder-global" => "global",
        _ => "external",
    };
    json!({
        "id": spec.id,
        "name": platform_display_name(spec.id),
        "kind": "platform",
        "readOnly": true,
        "source": "platform-projection",
        "platform": product,
        "platformKey": product,
        "namespace": spec.id,
        "region": region,
        "enabled": enabled,
        "accountCount": account_count,
        "usableAccountCount": account_count,
        "models": [],
        "baseUrl": base_url,
    })
}

/// 合成全部平台命名空间的只读投影（真实账号计数 + 统一网关启用态 / 端点）。
pub fn build_platform_projections() -> Vec<Value> {
    let cfg = load_unified_config();
    let (base_url, _root) = unified_endpoint_from_config(&cfg);
    gateway_namespace::all_specs()
        .iter()
        .map(|spec| {
            let count = gateway_namespace::account_count(spec);
            let enabled = unified_namespace_enabled(&cfg, spec.id);
            platform_projection_json(spec, count, enabled, &base_url)
        })
        .collect()
}

/// 若 id 命中平台命名空间，返回只读错误（save/delete/test/models 共用）。
fn ensure_not_platform(id: &str) -> Result<(), String> {
    if gateway_namespace::parse(id).is_some() {
        return Err(coded_error(
            CODE_PROVIDER_READONLY,
            format!("平台订阅账号「{id}」为只读投影，不能编辑或删除；账号管理请前往「账号池」"),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 宿主入口（签名固定为 `Result<Value, String>`，被 Tauri command 与 server handler 同步调用）
// ---------------------------------------------------------------------------

/// 列出全部供应商（含明文 apiKey）+ 内置预设。
pub fn list(_payload: Value) -> Result<Value, String> {
    let records = load_records_at(&providers_file_path());
    let providers: Vec<Value> = records
        .iter()
        .map(|r| serde_json::to_value(r).unwrap_or(Value::Null))
        .collect();
    let preset_values: Vec<Value> = presets::all()
        .iter()
        .map(|p| serde_json::to_value(p).unwrap_or(Value::Null))
        .collect();
    // §13.2：平台订阅账号池以只读投影进同一列表（不落 providers.json）。
    let platform_providers = build_platform_projections();
    Ok(json!({
        "providers": providers,
        "presets": preset_values,
        "platformProviders": platform_providers,
    }))
}

/// 按 id upsert 一个供应商；返回保存后的完整记录。
pub fn save(payload: Value) -> Result<Value, String> {
    // 宿主包装为 `{ provider }`；同时容忍直接传 provider 对象（webui 直连形态）。
    let incoming = payload.get("provider").unwrap_or(&payload);
    let id = incoming.get("id").and_then(Value::as_str).unwrap_or("");
    // §13.2：platform 投影只读，禁止编辑（返回稳定码 provider_readonly）。
    ensure_not_platform(id)?;
    let record = upsert_record(&providers_file_path(), incoming)?;
    serde_json::to_value(&record).map_err(|e| format!("序列化供应商失败：{e}"))
}

/// 按 id 删除；不存在也返回 `{ ok: false }`，不报错崩溃。
pub fn delete(payload: Value) -> Result<Value, String> {
    let id = field_str(&payload, "id").unwrap_or_default();
    if id.is_empty() {
        return Ok(json!({ "ok": false }));
    }
    // §13.2：platform 投影只读，禁止删除（返回稳定码 provider_readonly）。
    ensure_not_platform(&id)?;
    let removed = delete_record_at(&providers_file_path(), &id)?;
    Ok(json!({ "ok": removed }))
}

// ---------------------------------------------------------------------------
// A2 §13.5 独立端口校验（纯函数；core 不持有网关运行时端口，主网关/平台端口由宿主传入）
// ---------------------------------------------------------------------------

/// 独立端口合法区间：仅 1024–65535；`None`（null/缺省）表示关闭，始终合法。
pub fn validate_dedicated_port(port: Option<u16>) -> Result<(), String> {
    match port {
        None => Ok(()),
        Some(port) if (1024..=65535).contains(&port) => Ok(()),
        Some(port) => Err(coded_error(
            "provider_port_invalid",
            format!("独立端口 {port} 非法：仅允许 1024–65535（传 null 表示关闭）"),
        )),
    }
}

/// 端口冲突检测（纯函数，入参用 `Value` 以便宿主直接复用 `list_providers` 的返回）：
/// 1. 与其它 provider 的 `dedicatedPort` 冲突（`exclude_id` 为当前保存记录，排除自身）；
/// 2. 与宿主传入的外部网关端口冲突（统一网关 57892 / 平台网关 57891/57894/57895 等）。
///   返回可读冲突原因；无冲突返回 `None`。
pub fn dedicated_port_conflict(
    port: u16,
    exclude_id: Option<&str>,
    records: &[Value],
    external_ports: &[u16],
) -> Option<String> {
    for record in records {
        let id = record.get("id").and_then(Value::as_str);
        if exclude_id.is_some() && id == exclude_id {
            continue;
        }
        let occupied = record
            .get("dedicatedPort")
            .and_then(Value::as_u64)
            .map(|value| value as u16);
        if occupied == Some(port) {
            let name = record
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("未命名供应商");
            return Some(coded_error(
                "provider_port_conflict",
                format!("端口 {port} 已被供应商「{name}」的独立端口占用"),
            ));
        }
    }
    if external_ports.contains(&port) {
        return Some(coded_error(
            "provider_port_conflict",
            format!("端口 {port} 与主网关 / 平台网关的监听端口冲突"),
        ));
    }
    None
}

/// 解析保存载荷里的 `dedicatedPort`：null/缺省 → `None`（关闭）；
/// 数字 → 校验区间后返回 `Some(u16)`；布尔/字符串/越界 → Err。
fn parse_dedicated_port(value: Option<&Value>) -> Result<Option<u16>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let raw = value
        .as_u64()
        .or_else(|| value.as_f64().map(|f| f as u64))
        .ok_or_else(|| {
            coded_error(
                "provider_port_invalid",
                "独立端口必须是 1024–65535 的整数或 null",
            )
        })?;
    let port = u16::try_from(raw).map_err(|_| {
        coded_error(
            "provider_port_invalid",
            format!("独立端口 {raw} 超出 16 位范围（最大 65535）"),
        )
    })?;
    validate_dedicated_port(Some(port))?;
    Ok(Some(port))
}

/// 连通性测试：探测 `GET {baseUrl}/v1/models`（按 apiFormat 带鉴权头）。
///
/// 测试完成后**最佳努力**把 `lastTestedAt` / `lastTestStatus` 写回台账对应记录
/// （仅当 payload 带 id 且记录已存在）；落盘失败、无 id、记录不存在都静默降级，
/// 绝不改变测试结果本身（测试是只读探测，持久化是附加观测）。
pub fn test(payload: Value) -> Result<Value, String> {
    let id = field_str(&payload, "id")
        .or_else(|| payload.get("provider").and_then(|p| field_str(p, "id")))
        .unwrap_or_default();
    // §13.2：platform 投影无独立 baseUrl/Key，禁止走供应商连通性探测。
    ensure_not_platform(&id)?;
    let (base_url, api_format, api_key, models_url) = resolve_probe_target(&payload);
    let outcome = http::probe(&base_url, &api_format, &api_key, models_url.as_deref());
    if !id.is_empty() {
        // 与 backup.rs / crypto_at_rest.rs 的冻结时间同口径：RFC3339 UTC 秒精度。
        let tested_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        record_test_result_at(&providers_file_path(), &id, outcome.ok, tested_at);
    }
    Ok(json!({
        "ok": outcome.ok,
        "status": outcome.status,
        "latencyMs": outcome.latency_ms,
        "message": outcome.message,
        "models": outcome.models,
    }))
}

/// 抓取模型列表：解析 `data[].id` / `models[]` 等形态。
pub fn models(payload: Value) -> Result<Value, String> {
    let id = field_str(&payload, "id")
        .or_else(|| payload.get("provider").and_then(|p| field_str(p, "id")))
        .unwrap_or_default();
    // §13.2：platform 模型由统一网关模型目录提供，禁止走供应商抓取。
    ensure_not_platform(&id)?;
    let (base_url, api_format, api_key, models_url) = resolve_probe_target(&payload);
    let outcome = http::fetch_models(&base_url, &api_format, &api_key, models_url.as_deref());
    Ok(json!({
        "ok": outcome.ok,
        "models": outcome.models,
        "message": outcome.message,
    }))
}

/// O1 多端点并发速度测试（只读探测，不落盘）。
///
/// 入参（payload 平铺）：`urls: string[]`（优先）或 `url` / `baseUrl: string`；
/// 可选 `timeoutSecs: number`（2–30，默认 8）。返回 `{ ok:true, results: [...] }`。
pub fn speedtest(payload: Value) -> Result<Value, String> {
    let mut urls: Vec<String> = Vec::new();
    if let Some(arr) = payload.get("urls").and_then(Value::as_array) {
        for item in arr {
            if let Some(s) = item.as_str() {
                urls.push(s.to_string());
            }
        }
    }
    if urls.is_empty() {
        if let Some(single) = field_str(&payload, "url").or_else(|| field_str(&payload, "baseUrl")) {
            urls.push(single);
        }
    }
    let timeout_secs = payload.get("timeoutSecs").and_then(Value::as_u64);
    let results = http::speedtest_endpoints(urls, timeout_secs);
    Ok(json!({ "ok": true, "results": results }))
}

/// O2 纯可达性流检查（只读探测，不发模型请求、不带鉴权，不落盘）。
///
/// 入参：`baseUrl` / `url` 显式地址；或 `id`（从台账补全 baseUrl，platform 只读投影拒绝）。
/// 返回序列化的 [`http::ReachabilityResult`]（camelCase）。
pub fn stream_check(payload: Value) -> Result<Value, String> {
    let id = field_str(&payload, "id").unwrap_or_default();
    if !id.is_empty() {
        ensure_not_platform(&id)?;
    }
    let base_url = field_str(&payload, "baseUrl")
        .or_else(|| field_str(&payload, "url"))
        .or_else(|| {
            if id.is_empty() {
                None
            } else {
                load_records_at(&providers_file_path())
                    .into_iter()
                    .find(|r| r.id == id)
                    .map(|r| r.base_url)
            }
        })
        .unwrap_or_default();
    if base_url.trim().is_empty() {
        return Ok(json!({
            "status": "failed",
            "success": false,
            "message": "缺少 Base URL，无法进行连通探活",
            "responseTimeMs": null,
            "httpStatus": null,
            "errorKind": "invalid",
            "retryCount": 0,
        }));
    }
    let timeout_secs = payload.get("timeoutSecs").and_then(Value::as_u64);
    let result = http::reachability_check(&base_url, timeout_secs);
    serde_json::to_value(result).map_err(|e| format!("序列化探活结果失败：{e}"))
}

// ---------------------------------------------------------------------------
// 台账读写
// ---------------------------------------------------------------------------

fn providers_file_path() -> PathBuf {
    config::store_dir().join("providers.json")
}

fn load_records_at(path: &Path) -> Vec<ProviderRecord> {
    // 文件缺失 → Default（空）；损坏 → eprintln 后返回 Default（空），不 panic。
    let file: ProvidersFile = state_store::load_json_or_default(path);
    file.providers
}

fn save_records_at(path: &Path, records: &[ProviderRecord]) -> Result<(), String> {
    let file = ProvidersFile { version: 1, providers: records.to_vec() };
    state_store::write_json_atomic(path, &file).map_err(|e| format!("写入 providers.json 失败：{e}"))
}

/// 删除指定 id；返回是否真的删除了记录。
fn delete_record_at(path: &Path, id: &str) -> Result<bool, String> {
    let _lock = STORE_LOCK.lock().map_err(|e| format!("台账锁中毒：{e}"))?;
    let mut records = load_records_at(path);
    let before = records.len();
    records.retain(|r| r.id != id);
    let removed = records.len() < before;
    if removed {
        save_records_at(path, &records)?;
    }
    Ok(removed)
}

/// 把一次测试结果合并进记录（纯函数，便于单测）。`tested_at` 为 RFC3339 UTC 字符串。
fn merge_test_result(record: &mut ProviderRecord, ok: bool, tested_at: String) {
    record.last_tested_at = Some(tested_at);
    record.last_test_status = Some(if ok { "ok".to_string() } else { "failed".to_string() });
}

/// 把测试结果写回台账（仅更新**已存在**记录；无 id / 记录不存在 / 写盘失败均静默返回，
/// 调用方（`test`）不把持久化失败当成测试失败）。
fn record_test_result_at(path: &Path, id: &str, ok: bool, tested_at: String) {
    if id.is_empty() {
        return;
    }
    let Ok(_lock) = STORE_LOCK.lock() else {
        return;
    };
    let mut records = load_records_at(path);
    let Some(idx) = records.iter().position(|r| r.id == id) else {
        return;
    };
    merge_test_result(&mut records[idx], ok, tested_at);
    // 写盘失败静默降级：测试结果已通过返回体给前端，落盘只是附加观测。
    let _ = save_records_at(path, &records);
}

/// 解析 test/models 的有效目标：payload 字段优先；带 id 且密钥/地址缺失时从台账补全。
/// 返回 `(base_url, api_format, api_key, models_url)`；`models_url` 为 O5 显式覆写（可空）。
fn resolve_probe_target(payload: &Value) -> (String, String, String, Option<String>) {
    let id = field_str(payload, "id").unwrap_or_default();
    let stored = if !id.is_empty() {
        load_records_at(&providers_file_path()).into_iter().find(|r| r.id == id)
    } else {
        None
    };
    let base_url = field_str(payload, "baseUrl")
        .or_else(|| stored.as_ref().map(|r| r.base_url.clone()))
        .unwrap_or_default();
    let api_format = field_str(payload, "apiFormat")
        .or_else(|| stored.as_ref().map(|r| r.api_format.clone()))
        .unwrap_or_else(|| "openai-chat".to_string());
    let api_key = field_str(payload, "apiKey")
        .or_else(|| stored.as_ref().map(|r| r.api_key.clone()))
        .unwrap_or_default();
    let models_url = field_str(payload, "modelsUrl")
        .or_else(|| stored.as_ref().and_then(|r| r.models_url.clone()));
    (base_url, api_format, api_key, models_url)
}

// ---------------------------------------------------------------------------
// upsert 与字段归一化 / 校验
// ---------------------------------------------------------------------------

/// 按 id upsert（`incoming` 为 provider 对象，而非 `{ provider }` 包装）。
fn upsert_record(path: &Path, incoming: &Value) -> Result<ProviderRecord, String> {
    let _lock = STORE_LOCK.lock().map_err(|e| format!("台账锁中毒：{e}"))?;
    let mut records = load_records_at(path);

    let provided_id = field_str(incoming, "id").unwrap_or_default();
    let id = if provided_id.is_empty() {
        let suffix = &uuid::Uuid::new_v4().simple().to_string()[..12];
        format!("prov_{suffix}")
    } else {
        provided_id
    };

    let existing_idx = records.iter().position(|r| r.id == id);
    let mut merged = match existing_idx {
        Some(idx) => records[idx].clone(),
        None => ProviderRecord { id: id.clone(), ..ProviderRecord::default() },
    };
    merged.id = id.clone();

    // name：非空才覆盖（toggle 等部分更新不带 name，保留旧值）。
    if let Some(name) = field_str(incoming, "name") {
        merged.name = name;
    }
    // baseUrl：非空时归一化（去尾斜杠 / 误贴端点后缀）。
    if let Some(base_url) = field_str(incoming, "baseUrl") {
        merged.base_url = http::normalize_base_url(&base_url);
    }
    // apiFormat：归一到三种契约值。
    if let Some(api_format) = field_str(incoming, "apiFormat") {
        merged.api_format = normalize_api_format(&api_format);
    }
    // apiKey：非空覆盖；空串/缺省保留旧 key（编辑时前端不必回传密钥）。
    if let Some(api_key) = field_str(incoming, "apiKey") {
        merged.api_key = api_key;
    }
    // models：字段存在即整体替换（兼容数组与换行/逗号分隔字符串）。
    if let Some(models_value) = incoming.get("models") {
        merged.models = normalize_models_value(models_value);
    }
    // enabled：显式布尔才覆盖；新建缺省 true。
    if let Some(enabled) = incoming.get("enabled").and_then(Value::as_bool) {
        merged.enabled = enabled;
    } else if existing_idx.is_none() {
        merged.enabled = true;
    }
    // notes：字段存在即覆盖；空白 → None。
    if let Some(notes) = incoming.get("notes") {
        merged.notes = notes
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
    }
    // presetId：字段存在即覆盖；空白 → None。
    if let Some(preset_id) = incoming.get("presetId") {
        merged.preset_id = preset_id
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
    }
    // A2 dedicatedPort：字段存在即覆盖（null 显式关闭）；缺省保留旧值（toggle 部分更新不带它）。
    // `get` 对显式 null 返回 Some(Null)，可区分「字段存在但为 null」与「缺省」。
    if incoming.get("dedicatedPort").is_some() {
        merged.dedicated_port = parse_dedicated_port(incoming.get("dedicatedPort"))?;
    }
    // O5 modelsUrl：字段存在即覆盖（null/空白 → None 清除）；非空走与 Base URL 同口径校验。
    if incoming.get("modelsUrl").is_some() {
        let raw = incoming.get("modelsUrl").and_then(Value::as_str).unwrap_or("");
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            merged.models_url = None;
        } else {
            merged.models_url = Some(http::validate_probe_url(trimmed).map_err(|e| {
                coded_error("provider_models_url_invalid", format!("模型列表 URL 非法：{e}"))
            })?);
        }
    }
    // O6 logoDataUrl：字段存在即覆盖（null/空白 → None 清除）；仅接受合法内联 PNG data URI。
    if incoming.get("logoDataUrl").is_some() {
        let raw = incoming.get("logoDataUrl").and_then(Value::as_str).unwrap_or("");
        merged.logo_data_url = validate_logo_data_url(raw)?;
    }

    // 合并后校验（支持只传 {id, enabled} 的启停更新）。
    if merged.name.trim().is_empty() {
        return Err("供应商名称不能为空".to_string());
    }
    if merged.name.chars().count() > 40 {
        return Err("供应商名称不能超过 40 个字符".to_string());
    }
    if merged.base_url.trim().is_empty() {
        return Err("Base URL 不能为空".to_string());
    }
    validate_base_url(&merged.base_url)?;
    if merged.api_format.is_empty() {
        merged.api_format = "openai-chat".to_string();
    }
    // A2：同台账内 dedicated_port 冲突（排除自身）。主网关 / 平台网关端口由宿主 B2 调
    // `dedicated_port_conflict(port, id, records, external_ports)` 预检（core 不持网关运行时配置）。
    if let Some(port) = merged.dedicated_port {
        let record_values: Vec<Value> = records
            .iter()
            .map(|record| serde_json::to_value(record).unwrap_or(Value::Null))
            .collect();
        if let Some(conflict) =
            dedicated_port_conflict(port, Some(&merged.id), &record_values, &[])
        {
            return Err(conflict);
        }
    }

    let now = now_ms();
    if let Some(idx) = existing_idx {
        if merged.created_at.is_none() {
            merged.created_at = Some(now);
        }
        merged.updated_at = Some(now);
        records[idx] = merged.clone();
    } else {
        merged.created_at = Some(now);
        merged.updated_at = Some(now);
        records.push(merged.clone());
    }

    save_records_at(path, &records)?;
    Ok(merged)
}

fn normalize_api_format(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "anthropic" => "anthropic".to_string(),
        "openai-responses" | "responses" => "openai-responses".to_string(),
        _ => "openai-chat".to_string(),
    }
}

/// 兼容 `models: string[]` 与 `models: "a,b\nc"` 两种入参，归一化为去空/去重数组。
fn normalize_models_value(value: &Value) -> Vec<String> {
    let mut raw: Vec<String> = Vec::new();
    if let Some(arr) = value.as_array() {
        for item in arr {
            if let Some(s) = item.as_str() {
                raw.push(s.to_string());
            } else if let Some(id) = item.get("id").and_then(Value::as_str) {
                raw.push(id.to_string());
            }
        }
    } else if let Some(s) = value.as_str() {
        raw.extend(s.split([',', '，', '\n', ';', '；']).map(str::to_string));
    }
    normalize_models(raw)
}

fn normalize_models(raw: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for item in raw {
        let trimmed = item.trim();
        if trimmed.is_empty() || trimmed.len() > 200 {
            continue;
        }
        if seen.insert(trimmed.to_string()) {
            out.push(trimmed.to_string());
        }
    }
    out.truncate(500);
    out
}

/// 轻量 URL 校验：必须 http(s)、禁止内嵌凭据、http 仅限本机回环（防 SSRF/明文外发）。
fn validate_base_url(url: &str) -> Result<(), String> {
    let lower = url.to_ascii_lowercase();
    let scheme = if lower.starts_with("https://") {
        "https"
    } else if lower.starts_with("http://") {
        "http"
    } else {
        return Err("Base URL 必须以 http:// 或 https:// 开头".to_string());
    };
    let rest = &url[scheme.len() + 3..];
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() {
        return Err("Base URL 缺少主机名".to_string());
    }
    if authority.contains('@') {
        return Err("Base URL 不能包含用户名/密码（user:pass@），请直接在 API Key 字段填写密钥".to_string());
    }
    if scheme == "http" {
        let host = if let Some(rest) = authority.strip_prefix('[') {
            rest.split(']').next().unwrap_or("")
        } else {
            authority.split(':').next().unwrap_or("")
        };
        let loopback = host == "localhost" || host == "::1" || host.starts_with("127.");
        if !loopback {
            return Err("非本机地址必须使用 https://（http 仅允许 127.0.0.1 / localhost）".to_string());
        }
    }
    if url.chars().count() > 512 {
        return Err("Base URL 过长（≤512 字符）".to_string());
    }
    Ok(())
}

/// O6 自定义 Logo data URI 前缀（与前端 `providers-logo-upload.ts` 一致）。
const LOGO_DATA_PREFIX: &str = "data:image/png;base64,";
/// 整个 data URI 字符串上限（前端输出 96×96 PNG，最坏 base64 约 50KB，留余量）。
const LOGO_MAX_STRING_LEN: usize = 64 * 1024;
/// base64 解码后字节上限（防止超大图撑爆 providers.json）。
const LOGO_MAX_DECODED_LEN: usize = 64 * 1024;
/// PNG 宽高上限（前端只输出 96×96，留余量到 256）。
const LOGO_MAX_DIMENSION: u32 = 256;
/// PNG 8 字节签名。
const PNG_SIGNATURE: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];

/// 校验并归一化自定义 Logo（O6）。
///
/// 对齐 cc-switch `services/provider/icon.rs::validate_icon` 的安全口径，但我方不引入
/// `png` crate（Cargo.toml 不在允许修改域），改用「前缀 + 大小上限 + base64 解码 +
/// PNG magic bytes + IHDR 宽高字段」轻量校验：
/// - 空串 / null → `Ok(None)`（清除自定义 Logo，回退品牌瓦片）；
/// - 非 `data:image/png;base64,` 前缀（含 SVG / 任意文件路径 / http URL）→ 拒绝；
/// - 字符串 / 解码字节超上限、base64 非法、magic 不符、IHDR 宽高为 0 或超 256 → 拒绝。
///
/// 文件名由前端 canvas 生成 data URI，服务端不接受任意路径，故无路径穿越面。
fn validate_logo_data_url(raw: &str) -> Result<Option<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let invalid = || coded_error("provider_logo_invalid", "自定义 Logo 无效：仅支持 ≤64KB 的 PNG 图片（data:image/png;base64）");
    if !trimmed.starts_with(LOGO_DATA_PREFIX) {
        return Err(invalid());
    }
    if trimmed.len() > LOGO_MAX_STRING_LEN {
        return Err(coded_error("provider_logo_invalid", "自定义 Logo 过大（data URI 上限 64KB）"));
    }
    let encoded = &trimmed[LOGO_DATA_PREFIX.len()..];
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| invalid())?;
    if bytes.len() > LOGO_MAX_DECODED_LEN {
        return Err(coded_error("provider_logo_invalid", "自定义 Logo 解码后过大（上限 64KB）"));
    }
    if bytes.len() < 24 || bytes[..8] != PNG_SIGNATURE {
        return Err(invalid());
    }
    // IHDR 块：签名后 4 字节长度 + 4 字节 "IHDR"，随后是大端 u32 宽 / 高。
    if &bytes[12..16] != b"IHDR" {
        return Err(invalid());
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    if width == 0 || height == 0 || width > LOGO_MAX_DIMENSION || height > LOGO_MAX_DIMENSION {
        return Err(coded_error(
            "provider_logo_invalid",
            "自定义 Logo 尺寸非法：宽高需在 1–256px 之间",
        ));
    }
    Ok(Some(trimmed.to_string()))
}

fn field_str(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

// ---------------------------------------------------------------------------
// 单元测试（全部使用 tempfile 隔离台账，不发真实网络请求）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    #[test]
    fn upsert_creates_record_with_generated_id_and_normalized_models() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        let incoming = json!({
            "name": "测试供应商",
            "baseUrl": "https://api.example.com/v1/",
            "apiKey": "sk-secret",
            "apiFormat": "openai-chat",
            "models": ["gpt-4o", " gpt-4o ", "", "gpt-4o-mini"],
            "notes": " 备注 "
        });
        let saved = upsert_record(&path, &incoming).unwrap();
        assert!(saved.id.starts_with("prov_"), "新 id 应以 prov_ 开头：{}", saved.id);
        assert_eq!(saved.name, "测试供应商");
        assert_eq!(saved.base_url, "https://api.example.com/v1");
        assert_eq!(saved.api_key, "sk-secret");
        assert_eq!(saved.models, vec!["gpt-4o", "gpt-4o-mini"]);
        assert_eq!(saved.notes.as_deref(), Some("备注"));
        assert!(saved.created_at.is_some() && saved.updated_at.is_some());
        assert!(saved.enabled);

        // 落盘后可重新读出，且 list 形态含明文 apiKey（§D 依赖）。
        let reloaded = load_records_at(&path);
        assert_eq!(reloaded.len(), 1);
        assert_eq!(reloaded[0].api_key, "sk-secret");
        let value = serde_json::to_value(&reloaded[0]).unwrap();
        assert_eq!(value["apiKey"].as_str(), Some("sk-secret"));
        assert_eq!(value["baseUrl"].as_str(), Some("https://api.example.com/v1"));
        assert_eq!(value["apiFormat"].as_str(), Some("openai-chat"));
    }

    #[test]
    fn upsert_preserves_created_at_and_api_key_when_blank() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        let first = json!({"id": "p1", "name": "旧名", "baseUrl": "https://api.example.com/v1", "apiKey": "sk-old"});
        let saved1 = upsert_record(&path, &first).unwrap();
        let created = saved1.created_at.unwrap();

        // 模拟编辑保存：不传 apiKey（留空表示不修改），只改名称。
        let second = json!({"id": "p1", "name": "新名", "baseUrl": "https://api.example.com/v1", "apiKey": ""});
        let saved2 = upsert_record(&path, &second).unwrap();
        assert_eq!(saved2.api_key, "sk-old", "空 apiKey 应保留旧密钥");
        assert_eq!(saved2.created_at, Some(created), "createdAt 不应被覆盖");
        assert!(saved2.updated_at.unwrap() >= created);
        assert_eq!(saved2.name, "新名");
    }

    #[test]
    fn upsert_replaces_api_key_when_provided() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        upsert_record(&path, &json!({"id": "p1", "name": "n", "baseUrl": "https://api.example.com/v1", "apiKey": "sk-old"})).unwrap();
        let saved = upsert_record(&path, &json!({"id": "p1", "name": "n", "baseUrl": "https://api.example.com/v1", "apiKey": "sk-new"})).unwrap();
        assert_eq!(saved.api_key, "sk-new");
    }

    #[test]
    fn upsert_supports_partial_toggle_without_name_and_url() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        upsert_record(&path, &json!({"id": "p1", "name": "n", "baseUrl": "https://api.example.com/v1", "enabled": true})).unwrap();
        // Toggle 只回传 {id, enabled}
        let saved = upsert_record(&path, &json!({"id": "p1", "enabled": false})).unwrap();
        assert!(!saved.enabled);
        assert_eq!(saved.name, "n", "部分更新不应清空 name");
        assert_eq!(saved.base_url, "https://api.example.com/v1");
    }

    #[test]
    fn upsert_rejects_empty_name_and_base_url() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        assert!(upsert_record(&path, &json!({"name": "", "baseUrl": "https://api.example.com/v1"})).is_err());
        assert!(upsert_record(&path, &json!({"name": "n", "baseUrl": "   "})).is_err());
        // 新记录缺 name/baseUrl 时不应落盘
        assert!(load_records_at(&path).is_empty());
    }

    #[test]
    fn upsert_rejects_bad_urls() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        assert!(upsert_record(&path, &json!({"name": "n", "baseUrl": "ftp://x/v1"})).is_err());
        assert!(upsert_record(&path, &json!({"name": "n", "baseUrl": "https://user:pass@api.x.com/v1"})).is_err());
        // 非本机 http 被拒；本机回环 http 允许
        assert!(upsert_record(&path, &json!({"name": "n", "baseUrl": "http://192.168.1.10:11434/v1"})).is_err());
        assert!(upsert_record(&path, &json!({"name": "local", "baseUrl": "http://127.0.0.1:11434/v1"})).is_ok());
        assert!(upsert_record(&path, &json!({"name": "local2", "baseUrl": "http://localhost:1234/v1"})).is_ok());
    }

    #[test]
    fn delete_existing_and_missing_never_errors() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        upsert_record(&path, &json!({"id": "p1", "name": "n", "baseUrl": "https://api.example.com/v1"})).unwrap();
        assert!(delete_record_at(&path, "p1").unwrap());
        assert!(!delete_record_at(&path, "p1").unwrap(), "重复删除应返回 false 而非报错");
        assert!(load_records_at(&path).is_empty());
    }

    #[test]
    fn normalize_models_dedup_and_split_text() {
        assert_eq!(
            normalize_models_value(&json!("a, b，c\n d;e；a")),
            vec!["a", "b", "c", "d", "e"]
        );
        assert_eq!(normalize_models_value(&json!(["x", " x ", "", "y"])), vec!["x", "y"]);
        assert!(normalize_models_value(&json!(123)).is_empty());
    }

    #[test]
    fn normalize_api_format_maps_aliases() {
        assert_eq!(normalize_api_format("ANTHROPIC"), "anthropic");
        assert_eq!(normalize_api_format("responses"), "openai-responses");
        assert_eq!(normalize_api_format("openai-chat"), "openai-chat");
        assert_eq!(normalize_api_format("weird"), "openai-chat");
    }

    #[test]
    fn presets_are_available_from_list_shape() {
        let value = serde_json::to_value(presets::all()).unwrap();
        let arr = value.as_array().unwrap();
        assert!(arr.len() >= 20);
        assert_eq!(arr[0]["id"].as_str().unwrap(), "anthropic");
        assert!(arr[0]["baseUrl"].as_str().unwrap().starts_with("https://"));
    }

    #[test]
    fn merge_test_result_records_ok_then_failed() {
        let mut record = ProviderRecord::default();
        assert_eq!(record.last_tested_at, None);
        assert_eq!(record.last_test_status, None);

        merge_test_result(&mut record, true, "2026-12-20T00:00:00Z".to_string());
        assert_eq!(record.last_tested_at.as_deref(), Some("2026-12-20T00:00:00Z"));
        assert_eq!(record.last_test_status.as_deref(), Some("ok"));

        // 失败也必须落时间戳与 failed 状态（覆盖最近一次结果）。
        merge_test_result(&mut record, false, "2026-12-20T00:01:00Z".to_string());
        assert_eq!(record.last_tested_at.as_deref(), Some("2026-12-20T00:01:00Z"));
        assert_eq!(record.last_test_status.as_deref(), Some("failed"));
    }

    #[test]
    fn test_result_persists_to_existing_record_and_skips_missing() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        upsert_record(
            &path,
            &json!({"id": "p1", "name": "n", "baseUrl": "https://api.example.com/v1"}),
        )
        .unwrap();

        record_test_result_at(&path, "p1", true, "2026-12-20T00:00:00Z".to_string());
        let records = load_records_at(&path);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].last_tested_at.as_deref(), Some("2026-12-20T00:00:00Z"));
        assert_eq!(records[0].last_test_status.as_deref(), Some("ok"));

        // 不存在的 id 不创建记录、不报错（草稿态测试不落盘）。
        record_test_result_at(&path, "missing", false, "2026-12-20T00:01:00Z".to_string());
        assert_eq!(load_records_at(&path).len(), 1);

        // list 序列化带出 camelCase 字段，供前端直接消费。
        let value = serde_json::to_value(&load_records_at(&path)[0]).unwrap();
        assert_eq!(value["lastTestedAt"].as_str(), Some("2026-12-20T00:00:00Z"));
        assert_eq!(value["lastTestStatus"].as_str(), Some("ok"));
    }

    #[test]
    fn dedicated_port_validation_and_conflict() {
        assert!(validate_dedicated_port(None).is_ok());
        assert!(validate_dedicated_port(Some(1024)).is_ok());
        assert!(validate_dedicated_port(Some(65535)).is_ok());
        assert!(validate_dedicated_port(Some(1023)).is_err());
        assert!(validate_dedicated_port(Some(0)).is_err());

        let records = vec![json!({ "id": "a", "name": "甲", "dedicatedPort": 5800 })];

        // 与其它 provider 冲突。
        assert!(dedicated_port_conflict(5800, Some("b"), &records, &[]).is_some());
        // 排除自身（编辑同一记录不判冲突）。
        assert!(dedicated_port_conflict(5800, Some("a"), &records, &[]).is_none());
        // 与外部主网关端口冲突。
        assert!(dedicated_port_conflict(57892, Some("b"), &records, &[57892]).is_some());
        // 空闲端口无冲突。
        assert!(dedicated_port_conflict(5801, Some("b"), &records, &[57892]).is_none());

        // 稳定错误码：前端 mapDedicatedPortSaveError 依赖 provider_port_* 前缀
        // （Tauri 字符串原样透传；server 经 map_provider_coded_error 写 HTTP 信封 code）。
        let invalid = validate_dedicated_port(Some(1023)).unwrap_err();
        let (code, _) = split_coded_error(&invalid).expect("端口非法错误应带 [provider_port_invalid] 前缀");
        assert_eq!(code, "provider_port_invalid");
        let conflict = dedicated_port_conflict(5800, Some("b"), &records, &[]).unwrap();
        let (code, _) = split_coded_error(&conflict).expect("端口冲突错误应带 [provider_port_conflict] 前缀");
        assert_eq!(code, "provider_port_conflict");
    }

    #[test]
    fn dedicated_port_parse_and_upsert_roundtrip() {
        assert_eq!(parse_dedicated_port(Some(&json!(null))).unwrap(), None);
        assert_eq!(parse_dedicated_port(Some(&json!(5801))).unwrap(), Some(5801));
        assert!(parse_dedicated_port(Some(&json!(80))).is_err());
        assert!(parse_dedicated_port(Some(&json!("5801"))).is_err());

        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        upsert_record(
            &path,
            &json!({"id":"p1","name":"n","baseUrl":"https://api.example.com/v1","dedicatedPort":5801}),
        )
        .unwrap();
        let saved = load_records_at(&path);
        assert_eq!(saved[0].dedicated_port, Some(5801));
        let value = serde_json::to_value(&saved[0]).unwrap();
        assert_eq!(value["dedicatedPort"], 5801);

        // 第二个 provider 占用同端口 → 保存被拒。
        let err = upsert_record(
            &path,
            &json!({"id":"p2","name":"n2","baseUrl":"https://api.example.com/v1","dedicatedPort":5801}),
        );
        assert!(err.is_err());

        // 显式 null 关闭。
        let updated = upsert_record(
            &path,
            &json!({"id":"p1","dedicatedPort":null}),
        )
        .unwrap();
        assert_eq!(updated.dedicated_port, None);
    }

    // ---- §13.2 平台订阅账号只读投影 ---------------------------------------

    #[test]
    fn platform_projection_has_readonly_contract() {
        let spec = gateway_namespace::parse("wb-cn").expect("wb-cn 命名空间在册");
        let value = platform_projection_json(spec, 3, true, "http://127.0.0.1:57892/v1");
        assert_eq!(value["id"], "wb-cn");
        assert_eq!(value["kind"], "platform");
        assert_eq!(value["readOnly"], true);
        assert_eq!(value["source"], "platform-projection");
        assert_eq!(value["platform"], "workbuddy");
        assert_eq!(value["platformKey"], "workbuddy");
        assert_eq!(value["region"], "cn");
        assert_eq!(value["enabled"], true);
        assert_eq!(value["accountCount"], 3);
        assert_eq!(value["usableAccountCount"], 3);
        assert_eq!(value["baseUrl"], "http://127.0.0.1:57892/v1");
        // models 由宿主层富化，core 投影先给空数组（契约字段必须存在）。
        assert!(value["models"].is_array());
    }

    #[test]
    fn split_coded_error_parses_prefix() {
        let (code, message) =
            split_coded_error("[provider_readonly] 平台为只读投影").expect("应拆出码");
        assert_eq!(code, "provider_readonly");
        assert_eq!(message, "平台为只读投影");

        assert!(split_coded_error("普通中文错误").is_none());
        assert!(split_coded_error("[bad code!] 非法码形").is_none());
        assert!(split_coded_error("").is_none());
    }

    #[test]
    fn save_and_delete_reject_platform_id_with_readonly_code() {
        // save：platform id 在写盘前被拒，错误带稳定码。
        let save_err = save(json!({
            "provider": { "id": "wb-cn", "name": "篡改", "baseUrl": "https://x" }
        }))
        .expect_err("platform 投影禁止编辑");
        let (code, _) = split_coded_error(&save_err).expect("save 错误应带码前缀");
        assert_eq!(code, CODE_PROVIDER_READONLY);

        // delete：同样拒绝。
        let delete_err = delete(json!({ "id": "trae-global" }))
            .expect_err("platform 投影禁止删除");
        let (code, _) = split_coded_error(&delete_err).expect("delete 错误应带码前缀");
        assert_eq!(code, CODE_PROVIDER_READONLY);

        // test / models 也不允许对 platform 走供应商探测。
        assert!(test(json!({ "id": "doubao" })).is_err());
        assert!(models(json!({ "id": "qoder-cn" })).is_err());
    }

    #[test]
    fn list_includes_platform_providers() {
        let value = list(json!({})).expect("list 不应失败");
        let platforms = value["platformProviders"]
            .as_array()
            .expect("list 必须返回 platformProviders 数组");
        let expected = gateway_namespace::all_specs().len();
        assert_eq!(platforms.len(), expected, "七个命名空间都应投影");
        for item in platforms {
            assert_eq!(item["kind"], "platform");
            assert_eq!(item["readOnly"], true);
            assert!(item["id"].as_str().is_some_and(|id| gateway_namespace::parse(id).is_some()));
            assert!(item["accountCount"].is_u64());
            assert!(item["models"].is_array());
        }
        // 既有字段不被破坏。
        assert!(value["providers"].is_array());
        assert!(value["presets"].is_array());
    }

    // ---- O5 modelsUrl 显式覆写 -------------------------------------------

    #[test]
    fn models_url_upsert_roundtrip_invalid_rejected_and_clear() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        let saved = upsert_record(
            &path,
            &json!({"id":"p1","name":"n","baseUrl":"https://api.x.com/v1","modelsUrl":"https://custom.example.com/models"}),
        )
        .unwrap();
        assert_eq!(saved.models_url.as_deref(), Some("https://custom.example.com/models"));
        let value = serde_json::to_value(&saved).unwrap();
        assert_eq!(value["modelsUrl"].as_str(), Some("https://custom.example.com/models"));

        // 非法 scheme / 内嵌凭据被拒。
        assert!(upsert_record(
            &path,
            &json!({"id":"p1","name":"n","baseUrl":"https://api.x.com/v1","modelsUrl":"ftp://x"})
        )
        .is_err());
        assert!(upsert_record(
            &path,
            &json!({"id":"p1","name":"n","baseUrl":"https://api.x.com/v1","modelsUrl":"https://u:p@x.com/m"})
        )
        .is_err());

        // 显式 null 清除（部分更新只带 id + modelsUrl）。
        let cleared = upsert_record(&path, &json!({"id":"p1","modelsUrl":null})).unwrap();
        assert_eq!(cleared.models_url, None);
    }

    // ---- O6 logoDataUrl 校验与落盘 ---------------------------------------

    const PNG_1X1: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

    #[test]
    fn logo_data_url_validation_accepts_png_rejects_others() {
        let valid = format!("data:image/png;base64,{PNG_1X1}");
        assert_eq!(validate_logo_data_url(&valid).unwrap().as_deref(), Some(valid.as_str()));
        // 空串清除。
        assert_eq!(validate_logo_data_url("").unwrap(), None);
        assert_eq!(validate_logo_data_url("   ").unwrap(), None);
        // SVG / 非 data URI / 非法 base64 / 错误 magic 均拒绝。
        assert!(validate_logo_data_url("data:image/svg+xml;base64,PHN2Zz4=").is_err());
        assert!(validate_logo_data_url("data:image/png;base64,!!!not-base64").is_err());
        assert!(validate_logo_data_url("https://example.com/a.png").is_err());
        assert!(validate_logo_data_url("data:image/png;base64,AAAA").is_err());

        // 伪造 IHDR 宽 300（超 256 上限）：magic + IHDR 类型 + 宽高字段。
        let mut fake = Vec::new();
        fake.extend_from_slice(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]);
        fake.extend_from_slice(&13u32.to_be_bytes());
        fake.extend_from_slice(b"IHDR");
        fake.extend_from_slice(&300u32.to_be_bytes());
        fake.extend_from_slice(&1u32.to_be_bytes());
        let encoded = base64::engine::general_purpose::STANDARD.encode(&fake);
        assert!(validate_logo_data_url(&format!("data:image/png;base64,{encoded}")).is_err());
    }

    #[test]
    fn logo_data_url_upsert_roundtrip_and_clear() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("providers.json");
        let valid = format!("data:image/png;base64,{PNG_1X1}");
        let saved = upsert_record(
            &path,
            &json!({"id":"p1","name":"n","baseUrl":"https://api.x.com/v1","logoDataUrl":valid}),
        )
        .unwrap();
        assert_eq!(saved.logo_data_url.as_deref(), Some(valid.as_str()));
        let value = serde_json::to_value(&saved).unwrap();
        assert_eq!(value["logoDataUrl"].as_str(), Some(valid.as_str()));

        // 非法 logo 保存被拒（不覆盖旧值）。
        assert!(upsert_record(
            &path,
            &json!({"id":"p1","logoDataUrl":"data:image/svg+xml;base64,PHN2Zz4="})
        )
        .is_err());
        // 显式 null 清除。
        let cleared = upsert_record(&path, &json!({"id":"p1","logoDataUrl":null})).unwrap();
        assert_eq!(cleared.logo_data_url, None);
    }

    // ---- O1 speedtest / O2 stream_check 宿主入口 -------------------------

    #[test]
    fn speedtest_host_entry_reports_invalid_urls_without_network() {
        let value = speedtest(json!({"urls": ["not-a-url", ""]})).unwrap();
        assert_eq!(value["ok"], true);
        let results = value["results"].as_array().expect("results 数组");
        assert_eq!(results.len(), 2);
        assert!(results[0]["error"].as_str().unwrap_or("").contains("URL"));
        assert_eq!(results[1]["error"].as_str(), Some("URL 不能为空"));
    }

    #[test]
    fn stream_check_without_target_returns_failed_structured() {
        let value = stream_check(json!({})).unwrap();
        assert_eq!(value["success"], false);
        assert_eq!(value["errorKind"], "invalid");
        assert!(value["message"].as_str().unwrap_or("").contains("Base URL"));
        // platform 只读投影禁止探活。
        assert!(stream_check(json!({"id": "wb-cn"})).is_err());
    }
}
