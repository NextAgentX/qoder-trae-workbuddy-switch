//! Trae **官方模型目录**：每个模型真实的上下文口径（`dev` / `max`）。
//!
//! ## 为什么需要它（issue #53 三版）
//!
//! 客户端 `state.vscdb` 里那份清单只有 `context_window_size.default`，`max` **恒为 null**
//! （2026-10-19 实测 19 个模型全空）⇒ 想告诉客户端「这个模型在 Max Mode 下能装多少」
//! 没有数据源，只能靠手写常量表 —— 而各模型的上限并不相同（实测 `mimo-v2.6-pro` 是
//! 981504、`glm-5.3` 是 1000000、`Doubao-Seed-2.1-Turbo` 根本没有更高的上限）。
//!
//! 客户端自己选择模型时走的是 `batch_get_detail_param` 配置接口，返回里每个模型都带
//! `context_window_tokens: { dev, max }`：
//! - `dev`：`__dev` 通道**实际可用**的窗口（网关卡用的就是这条通道）；
//! - `max`：Max Mode 下的上限（可能不存在）。
//!
//! 本模块重放该接口（与参考实现同一套 header / body），把结果落成一份**紧凑缓存**
//! （只留 id / dev / max），供 `/v1/models` 与出站注入使用。
//!
//! ## 缓存与失败
//!
//! - TTL 24h；`ensure_fresh()` 过期才联网，失败**静默沿用旧缓存**（网关不因目录拉不到而拒服务）。
//! - 拉不到 ⇒ 调用方回落到客户端清单的 `default`（宁缺毋滥，不虚报窗口）。
//! - 缓存文件 `~/.buddy-switch/trae/model_catalog.<variant>.json`。

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use buddy_switch_core::modules::trae::{
    account, device, model_list_upstream::TRAE_DETAIL_FUNCTIONS, paths, variant::TraeVariant,
};

use super::TRAE_APP_ID;

/// 上游目录接口（客户端模型选择器用的那一支）。
pub const CATALOG_ENDPOINT: &str =
    "https://api5-normal.mchost.guru/api/ide/v1/batch_get_detail_param";

/// 目录缓存有效期默认值：24 小时（**改造前原值，保持不变**）。
///
/// ★ issue #154 B02：插件是 5 分钟，但本仓从未真机对照过官方目录新鲜度，
/// 故**不顺手改默认**；需要调整走环境变量 [`ENV_CATALOG_TTL_MS`]。
pub const CATALOG_TTL_MS: i64 = 24 * 60 * 60 * 1000;

/// 目录缓存 TTL 环境变量（毫秒）。`0`/空/非法/负数 ⇒ 回落 [`CATALOG_TTL_MS`]。
pub const ENV_CATALOG_TTL_MS: &str = "BUDDY_SWITCH_TRAE_CATALOG_TTL_MS";

/// 解析 TTL 环境变量：空 / 空白 / 非正整数 / 非法 ⇒ 回落 `default`。
fn parse_ttl_ms(raw: Option<&str>, default: i64) -> i64 {
    let Some(text) = raw.map(str::trim).filter(|text| !text.is_empty()) else {
        return default;
    };
    match text.parse::<i64>() {
        Ok(value) if value > 0 => value,
        _ => default,
    }
}

/// 本次生效的目录缓存 TTL（可被 [`ENV_CATALOG_TTL_MS`] 覆盖，默认 24h）。
fn catalog_ttl_ms() -> i64 {
    parse_ttl_ms(
        std::env::var(ENV_CATALOG_TTL_MS).ok().as_deref(),
        CATALOG_TTL_MS,
    )
}

/// 一次请求最多试几个账号（与参考实现一致）。
const MAX_ACCOUNTS: usize = 3;

/// 单个模型在**某个 function 视图**下的上下文口径（★ issue #154 C05：按 function 收口）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogEntry {
    /// 所属 function 视图（`chat_v3` / `solo_work_lite` …）。
    ///
    /// 旧磁盘缓存（改造前只有 `id/dev/max`）反序列化时缺省为空串，会落进 `""` 桶、
    /// 不会被任何 function 查询命中，下次同步自动重建 —— 不报错、不串号。
    #[serde(default)]
    pub function: String,
    /// 上游 `config_name`（= 客户端清单里的模型名）。
    pub id: String,
    /// `context_window_tokens.dev`：`__dev` 通道实际窗口。
    pub dev: Option<i64>,
    /// `context_window_tokens.max`：Max Mode 上限（可能不存在）。
    pub max: Option<i64>,
    /// 是否有「可放宽到 `max`」的**实测证据**（审计 §C05 称 WIDENED）。
    ///
    /// 生产解析（[`parse`]）恒为 `false`：本仓没有真机 WIDENED 样本，`max > dev` 只是
    /// 上游声明的 Max 上限，不等于「该模型在 `__dev` 通道能服务超过 dev」。证据不足时
    /// 保守用 `dev`；测试构造（[`install_for_test`]）可显式置 `true` 验证查询/透出逻辑。
    #[serde(default)]
    pub widened: bool,
}

/// 一个程序位的目录快照。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelCatalog {
    pub fetched_at: i64,
    pub entries: Vec<CatalogEntry>,
}

/// 进程内缓存：variant region key → （function 小写 → （模型名小写 → 口径））。
///
/// ★ issue #154 C05：同一模型名在不同 function 下的 `dev/max` **分开存**，
/// 不再跨 function 取最大值合并（旧实现把 chat_v3 deepseek 的 116k 被 solo_agent 的
/// 200k 覆盖，导致客户端按 200k 压缩、实际 116k 就 400）。
type CatalogMap = HashMap<String, HashMap<String, CatalogWindow>>;

/// 单个模型在某 function 下的内存口径。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CatalogWindow {
    dev: Option<i64>,
    max: Option<i64>,
    widened: bool,
}

/// 按 function 查询的返回值（数据层新 API；是否透出到 `/v1/models` 由 `payload.rs` 决定）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextWindow {
    /// 命中的 function 视图（回显查询入参的 trim 形式）。
    pub function: String,
    pub dev: Option<i64>,
    pub max: Option<i64>,
    /// 是否有 WIDENED 证据；`false` 时消费方应保守只用 `dev`。
    pub widened: bool,
}

static MEMORY: OnceLock<Mutex<HashMap<String, Arc<CatalogMap>>>> = OnceLock::new();

fn memory() -> &'static Mutex<HashMap<String, Arc<CatalogMap>>> {
    MEMORY.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 正在同步的 variant（单飞：多个入口同时发现过期时只发一次请求）。
static SYNCING: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn syncing() -> &'static Mutex<HashSet<String>> {
    SYNCING.get_or_init(|| Mutex::new(HashSet::new()))
}

/// 缓存与内存的键：**区域**（同一区域的两个程序位共用同一份目录 ——
/// 目录请求本身与程序位无关，按 variant 分会白拉两次）。
fn key(variant: TraeVariant) -> String {
    variant.region().as_str().to_string()
}

fn cache_file(variant: TraeVariant) -> std::path::PathBuf {
    paths::trae_dir().join(format!("model_catalog.{}.json", key(variant)))
}

/// 读磁盘缓存（不判断 TTL；解析失败当作没有）。
fn load_file(variant: TraeVariant) -> Option<ModelCatalog> {
    let text = std::fs::read_to_string(cache_file(variant)).ok()?;
    serde_json::from_str(&text).ok()
}

/// 把一份目录装进进程内缓存（同步函数，供 `context_for` 热路径用）。
///
/// ★ issue #154 C05：按 `function → model` 两层建图，同名模型在不同 function 下互不覆盖。
fn install(variant: TraeVariant, catalog: &ModelCatalog) {
    let mut map: CatalogMap = HashMap::new();
    for entry in &catalog.entries {
        map.entry(entry.function.to_lowercase())
            .or_default()
            .insert(
                entry.id.to_lowercase(),
                CatalogWindow {
                    dev: entry.dev,
                    max: entry.max,
                    widened: entry.widened,
                },
            );
    }
    let map: Arc<CatalogMap> = Arc::new(map);
    if let Ok(mut guard) = memory().lock() {
        guard.insert(key(variant), map);
    }
}

/// 已经装过（或尝试装过）的 variant —— 避免每次请求都去读文件。
static LOADED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn loaded() -> &'static Mutex<HashSet<String>> {
    LOADED.get_or_init(|| Mutex::new(HashSet::new()))
}

/// 首次调用时从磁盘装载（只装一次；测试可用 [`install_for_test`] 直接覆盖）。
fn ensure_loaded(variant: TraeVariant) {
    let key = key(variant);
    let first = loaded()
        .lock()
        .map(|mut set| set.insert(key.clone()))
        .unwrap_or(false);
    if first {
        if let Some(catalog) = load_file(variant) {
            install(variant, &catalog);
        }
    }
}

/// 按 **function 维度**查某个模型的上下文口径（★ issue #154 C05 新数据层 API）。
///
/// 同一模型名在不同 function 下分别存储、互不污染；目录尚未同步 / 该 function 下无此模型
/// ⇒ `None`（调用方回落客户端清单窗口或兜底常量，不猜数字）。
pub fn context_for_function(
    variant: TraeVariant,
    function: &str,
    model: &str,
) -> Option<ContextWindow> {
    ensure_loaded(variant);
    let guard = memory().lock().ok()?;
    let map = guard.get(&key(variant))?;
    let bucket = map.get(&function.trim().to_lowercase())?;
    let window = bucket.get(&model.trim().to_lowercase())?;
    Some(ContextWindow {
        function: function.trim().to_string(),
        dev: window.dev,
        max: window.max,
        widened: window.widened,
    })
}

/// 某个模型的 `(dev, max)`（**同步**，供出站注入与清单构造使用）。
///
/// ## ★ issue #154 C05：旧签名的保守兼容包装
///
/// `payload.rs`（不在本轮可改范围）仍以 `context_for(variant, model)` 两参调用并解构
/// `(dev, max)`。这里按变体的**主 function**（[`TraeVariant::function`]：TraeWork→
/// `solo_work_lite`、TraeCode 家族→`chat_v3`）收口查询，**不再跨 function 合并**。
///
/// 「用 dev 还是 max」按证据（审计 §C05 的 WIDENED 口径）：
/// - 只有 `widened = true`（明确有实测可放宽证据）才把 `max` 作为第二档透出；
/// - 否则第二档**回落到 `dev`**，使消费方 `max > dev` 判定不成立 ⇒ 不注入 Max、
///   不放大窗口。本仓无 WIDENED 真机样本，生产 [`parse`] 恒为 `false`，故默认保守用 dev。
///
/// 目录尚未同步 ⇒ `None`（调用方回落默认窗口）。
pub fn context_for(variant: TraeVariant, model: &str) -> Option<(Option<i64>, Option<i64>)> {
    let window = context_for_function(variant, variant.function(), model)?;
    let effective_max = if window.widened {
        window.max
    } else {
        window.dev
    };
    Some((window.dev, effective_max))
}

/// 按 function 查收口后的 `(dev, max)`（与 [`context_for`] 同口径，但不限于主 function）。
pub fn context_for_function_gated(
    variant: TraeVariant,
    function: &str,
    model: &str,
) -> Option<(Option<i64>, Option<i64>)> {
    let window = context_for_function(variant, function, model)?;
    let effective_max = if window.widened {
        window.max
    } else {
        window.dev
    };
    Some((window.dev, effective_max))
}

/// 按 function 查**原始** `(dev, max)`（不看 `widened`，仅用于请求侧 `is_max_mode` 判定）。
pub fn context_raw_for_function(
    variant: TraeVariant,
    function: &str,
    model: &str,
) -> Option<(Option<i64>, Option<i64>)> {
    let window = context_for_function(variant, function, model)?;
    Some((window.dev, window.max))
}

/// 某个模型的**原始** `(dev, max)`（**不收口**，完全不看 `widened`）。
///
/// ## ★ P1-1：raw 与 gated 的边界（务必先读）
///
/// 这是目录数据层**唯一**允许突破保守口径的访问器：它直接返回上游声明的
/// `window.dev` / `window.max`，**不**因 `widened = false` 把 `max` 回落成 `dev`。
///
/// **唯一允许使用 raw 的地方是请求侧 `is_max_mode` 判定**
/// （[`crate::trae::payload::max_mode_window`]）：上游目录明确声明 `max > dev`，
/// 即说明该模型具备 Max Mode 通道，请求体据此注入 `is_max_mode`；灰度开关
/// `max_mode_wire` 打开时再切 `__max` / 算 `prompt_max_tokens`。
///
/// **`/v1/models` 可见窗口必须继续走收口的 [`context_for`]**：生产 [`parse`] 恒置
/// `widened = false`（本仓没有真机 WIDENED 证据），此时只向客户端声明 `dev`，
/// 绝不能把 raw `max`（可能是 1M）漏给客户端 —— 否则客户端按 1M 压缩、实际
/// `__dev` 通道在 dev 处就越界，上游直接 400。
///
/// 目录尚未同步 / 该变体主 function 下无此模型 ⇒ `None`（调用方回落默认窗口，不猜数字）。
pub fn context_raw_for(variant: TraeVariant, model: &str) -> Option<(Option<i64>, Option<i64>)> {
    let window = context_for_function(variant, variant.function(), model)?;
    Some((window.dev, window.max))
}

/// 目录是否「够新」（没有文件 / 解析失败 / 过期都算旧）。
pub fn is_fresh(variant: TraeVariant) -> bool {
    load_file(variant)
        .map(|catalog| {
            buddy_switch_core::modules::config::now_ms() - catalog.fetched_at < catalog_ttl_ms()
        })
        .unwrap_or(false)
}

/// 从 `model_list_upstream` 的直连缓存提取 `(function, id, dev, max)` 安装到目录缓存，
/// 避免向 `batch_get_detail_param` 重复打一次网络请求。
pub fn sync_from_upstream_cache(variant: TraeVariant) -> bool {
    let now = buddy_switch_core::modules::config::now_ms();
    let groups = buddy_switch_core::modules::trae::model_list_upstream::fresh_groups(variant, now)
        .or_else(|| {
            buddy_switch_core::modules::trae::model_list_upstream::stale_groups(variant)
                .map(|(_, groups)| groups)
        });
    let Some(groups) = groups else {
        return false;
    };
    let mut entries = Vec::new();
    for group in groups {
        for model in group.models {
            let dev = model.effective_context_window();
            let max = model.effective_context_window_max();
            if dev.is_none() && max.is_none() {
                continue;
            }
            entries.push(CatalogEntry {
                function: group.function.clone(),
                id: model.name,
                dev,
                max,
                widened: false,
            });
        }
    }
    if entries.is_empty() {
        return false;
    }
    let catalog = ModelCatalog {
        fetched_at: now,
        entries,
    };
    if let Some(parent) = cache_file(variant).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(&catalog) {
        let _ = buddy_switch_core::modules::config::atomic_write(&cache_file(variant), &json);
    }
    install(variant, &catalog);
    if let Ok(mut set) = loaded().lock() {
        set.insert(key(variant));
    }
    true
}

/// 过期才同步；失败**静默**（保留旧缓存）。优先复用 `model_list_upstream` 直连缓存/同步，避免重复请求。
pub async fn ensure_fresh(variant: TraeVariant) {
    if is_fresh(variant) {
        return;
    }
    if sync_from_upstream_cache(variant) && is_fresh(variant) {
        return;
    }
    let key = key(variant);
    {
        let Ok(mut set) = syncing().lock() else {
            return;
        };
        if !set.insert(key.clone()) {
            return; // 已有请求在飞
        }
    }
    if buddy_switch_core::modules::trae::model_list_upstream::is_supported(variant) {
        buddy_switch_core::modules::trae::model_list_upstream::ensure_fresh(variant).await;
        if sync_from_upstream_cache(variant) {
            if let Ok(mut set) = syncing().lock() {
                set.remove(&key);
            }
            return;
        }
    }
    let _ = sync(variant).await;
    if let Ok(mut set) = syncing().lock() {
        set.remove(&key);
    }
}

/// 强制同步一次（不判断 TTL）。成功 ⇒ 落盘 + 刷新内存。
pub async fn sync(variant: TraeVariant) -> Result<ModelCatalog, String> {
    let text = request_catalog(variant).await?;
    let catalog = parse(&text)?;
    if catalog.entries.is_empty() {
        return Err("官方目录没有返回任何模型".to_string());
    }
    if let Some(parent) = cache_file(variant).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(&catalog) {
        let _ = buddy_switch_core::modules::config::atomic_write(&cache_file(variant), &json);
    }
    install(variant, &catalog);
    Ok(catalog)
}

/// 发一次目录请求（带一个可用账号；失败换下一个）。
async fn request_catalog(variant: TraeVariant) -> Result<String, String> {
    let candidates: Vec<(String, String, String)> = account::entries_for_region(variant.region())
        .into_iter()
        .filter(|(_, raw)| !raw.jwt.trim().is_empty())
        .take(MAX_ACCOUNTS)
        .map(|(uid, raw)| {
            let jwt = raw
                .jwt
                .trim()
                .strip_prefix("Cloud-IDE-JWT ")
                .unwrap_or(raw.jwt.trim())
                .to_string();
            let device = device::derive(&uid);
            let machine = device::rand_hex_salted(64, "mach", Some(&uid));
            (jwt, device.device_id, machine)
        })
        .collect();
    if candidates.is_empty() {
        return Err("没有可用账号（缺少 JWT）".to_string());
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|error| error.to_string())?;
    let body = json!({
        // ★ issue #154 B02：从 7 个扩到审计全集 14 个（与 core 直连清单共用单点常量，
        //   顺序即定义顺序，单测钉住）；覆盖 solo_work_lite / solo_coder / solo_agent_lite /
        //   solo_design* 等此前缺失的 SOLO 视图。
        "functions": TRAE_DETAIL_FUNCTIONS,
        "agent_type": "solo_agent",
        "current_config_info": { "config_name": "", "is_custom_model": false },
        "mode_type": 0,
        "access_type": 0,
        "ab_force_vids": "",
        "ab_autotest_advanced_mode": 0,
        "show_custom_model": true,
    });

    let mut last = String::new();
    for (jwt, device_id, machine_id) in candidates {
        let req_ver = buddy_switch_core::modules::trae::versions::list_ide_version();
        let req_code = buddy_switch_core::modules::trae::versions::list_ide_version_code();
        let response = client
            .post(CATALOG_ENDPOINT)
            .header("Content-Type", "application/json")
            .header("Request-Traffic-Type", "prod")
            .header("User-Agent", "TraeClient/TTNet")
            .header("x-app-id", TRAE_APP_ID)
            .header("x-app-version", "default")
            .header("x-app-version-code", &req_code)
            .header("x-bridge-transport", "aha")
            .header("x-device-brand", "CREFG-XX")
            .header("x-device-cpu", "Intel")
            .header("x-device-id", &device_id)
            .header("x-device-type", "windows")
            .header("x-ide-token", &jwt)
            .header("x-ide-version", &req_ver)
            .header("x-ide-version-code", &req_code)
            .header("x-ide-version-type", "stable")
            .header("x-lgw-req-sdk-type", "3")
            .header("x-machine-id", &machine_id)
            .header("x-os-version", "Windows 11 Home China")
            .header("package-type", "stable_cn")
            .header("x-lscbd-aid", "787976")
            .header("x-lscbd-platform", "windows")
            .header("app-version", &req_ver)
            .header("x-ss-dp", "787976")
            .json(&body)
            .send()
            .await;

        match response {
            Ok(response) if response.status().is_success() => match response.text().await {
                Ok(text) => return Ok(text),
                Err(error) => last = format!("读取响应失败: {error}"),
            },
            Ok(response) => {
                let status = response.status().as_u16();
                let text = response.text().await.unwrap_or_default();
                last = format!(
                    "HTTP {status}: {}",
                    text.chars().take(120).collect::<String>()
                );
            }
            Err(error) => last = format!("请求失败: {error}"),
        }
    }
    Err(last)
}

/// 解析 `batch_get_detail_param` 响应。
///
/// ## ★ issue #154 C05：按 function 维度存，**不跨 function 合并**
///
/// 同一模型会在多个 `function` 视图里重复出现且数值可能不同（`chat_v3` 的 `dev` 是
/// 116k、`solo_agent` 是 200k）。旧实现按模型名跨 function 取最大值，把 chat_v3 deepseek
/// 报成 200k（实际 116k）⇒ 客户端按错窗口压缩。现在以 `(function, model)` 为键分别留存，
/// 同一 function 内同名重复才防御性取较大值。
///
/// `widened` 在生产解析中恒为 `false`：本仓没有真机 WIDENED 样本，`max > dev` 只是上游
/// 声明的 Max 上限，不等于 `__dev` 通道可放宽（审计 §C05）。保守用 `dev`，证据齐备后再在
/// 解析层置位。
///
/// 只保留 `function / id / dev / max / widened`：这份缓存要长期落盘，不复制展示名与倍率。
pub fn parse(text: &str) -> Result<ModelCatalog, String> {
    let root: Value = serde_json::from_str(text).map_err(|error| format!("解析失败: {error}"))?;
    let configs = root
        .get("function_configs")
        .and_then(Value::as_array)
        .ok_or_else(|| "响应缺少 function_configs".to_string())?;

    let mut merged: HashMap<(String, String), CatalogEntry> = HashMap::new();
    for config in configs {
        let function = config
            .get("function")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or("unknown")
            .to_string();
        let Some(items) = config.get("config_info_list").and_then(Value::as_array) else {
            continue;
        };
        for item in items {
            let id = item
                .get("config_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            // 自定义 / 内部条目不进对外清单；与它们同名的概率也极低。
            if id.is_empty() || id.starts_with("custom_") || id.contains(' ') {
                continue;
            }
            let ctx = item.get("context_window_tokens");
            let dev = ctx.and_then(|c| c.get("dev")).and_then(as_i64);
            let max = ctx.and_then(|c| c.get("max")).and_then(as_i64);
            if dev.is_none() && max.is_none() {
                continue;
            }
            let dedup_key = (function.to_lowercase(), id.to_lowercase());
            let entry = merged.entry(dedup_key).or_insert_with(|| CatalogEntry {
                function: function.clone(),
                id: id.to_string(),
                dev: None,
                max: None,
                widened: false,
            });
            // 仅同一 function 内的重复条目取较大值；绝不跨 function 合并。
            entry.dev = pick_larger(entry.dev, dev);
            entry.max = pick_larger(entry.max, max);
        }
    }

    let mut entries: Vec<CatalogEntry> = merged.into_values().collect();
    entries.sort_by(|a, b| a.function.cmp(&b.function).then_with(|| a.id.cmp(&b.id)));
    Ok(ModelCatalog {
        fetched_at: buddy_switch_core::modules::config::now_ms(),
        entries,
    })
}

fn as_i64(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|f| f as i64)),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn pick_larger(current: Option<i64>, next: Option<i64>) -> Option<i64> {
    match (current, next) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, b) => b,
    }
}

/// 测试用：把一份目录直接装进进程内缓存（不联网、不落盘）。
///
/// 签名保持 `(id, dev, max)` 三参不变（`payload.rs` 单测在用）。条目装进该变体的
/// **主 function 桶**（[`TraeVariant::function`]），使旧两参 [`context_for`] 能命中；
/// 测试显式给出 `max > dev` 即视为「有证据的放宽」⇒ `widened = true`（生产 [`parse`]
/// 不走这里，仍保守为 `false`）。
#[cfg(test)]
pub(crate) fn install_for_test(
    variant: TraeVariant,
    entries: Vec<(&str, Option<i64>, Option<i64>)>,
) {
    let function = variant.function().to_string();
    let catalog = ModelCatalog {
        fetched_at: buddy_switch_core::modules::config::now_ms(),
        entries: entries
            .into_iter()
            .map(|(id, dev, max)| CatalogEntry {
                function: function.clone(),
                id: id.to_string(),
                dev,
                max,
                widened: matches!((dev, max), (Some(d), Some(m)) if m > d),
            })
            .collect(),
    };
    install(variant, &catalog);
    // 标记「已加载」，否则 `context_for` 首次调用会去读磁盘把测试数据覆盖掉。
    if let Ok(mut set) = loaded().lock() {
        set.insert(key(variant));
    }
}

/// 测试用：把**生产 [`parse`] 产出的目录**原样装进进程内缓存（不联网、不落盘）。
///
/// 与 [`install_for_test`] 的区别：本辅助**不重算 `widened`**，完整保留 [`parse`]
/// 置的 `false`，用于复现「raw `max > dev` 但无 WIDENED 证据」的生产组合
/// （`install_for_test` 会按 `max > dev` 自动置 `widened = true`，构造不出该组合）。
#[cfg(test)]
pub(crate) fn install_parsed_for_test(variant: TraeVariant, catalog: &ModelCatalog) {
    install(variant, catalog);
    if let Ok(mut set) = loaded().lock() {
        set.insert(key(variant));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = r#"{
      "function_configs": [
        { "function": "chat_v3", "config_info_list": [
          { "config_name": "glm-5.3", "context_window_tokens": { "dev": 116000, "max": 1000000 } },
          { "config_name": "kimi-k2.7-code", "context_window_tokens": { "dev": 200000 } },
          { "config_name": "custom_model_1M", "context_window_tokens": { "dev": 1000000 } },
          { "config_name": "summary", "context_window_tokens": { "dev": 256000 } }
        ]},
        { "function": "solo_agent", "config_info_list": [
          { "config_name": "glm-5.3", "context_window_tokens": { "dev": 200000, "max": 1000000 } },
          { "config_name": "mimo-v2.6-pro", "context_window_tokens": { "dev": 200000, "max": 981504 } },
          { "config_name": "Doubao-Seed-2.1-Turbo", "context_window_tokens": { "dev": 256000, "max": 256000 } }
        ]}
      ]
    }"#;

    /// 内存全局态按 region 共享；本模块内的查询测试用这把锁串行，避免互相覆盖。
    /// （验收命令 `cargo test ... trae::catalog` 只跑本模块；全量 `--lib` 时 payload 测试
    /// 也按既有 install-then-query 约定工作。）
    static MEMORY_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// 取测试锁；若前一个用例在持锁时 panic 导致锁中毒，恢复其内部数据继续跑，
    /// 避免一个用例 panic 级联成后续全部 PoisonError（仅测试代码）。
    fn test_memory_lock() -> std::sync::MutexGuard<'static, ()> {
        MEMORY_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// ★ issue #154 C05：同一模型在不同 function 下**分别留存**，不再跨 function 取最大。
    #[test]
    fn parse_keeps_context_per_function_without_cross_pollution() {
        let catalog = parse(FIXTURE).expect("fixture 必须可解析");
        let glm: Vec<&CatalogEntry> = catalog
            .entries
            .iter()
            .filter(|entry| entry.id == "glm-5.3")
            .collect();
        assert_eq!(glm.len(), 2, "chat_v3 与 solo_agent 各一条，不得合并");
        let chat = glm
            .iter()
            .find(|entry| entry.function == "chat_v3")
            .unwrap();
        let solo = glm
            .iter()
            .find(|entry| entry.function == "solo_agent")
            .unwrap();
        assert_eq!(chat.dev, Some(116_000));
        assert_eq!(chat.max, Some(1_000_000));
        assert_eq!(solo.dev, Some(200_000));
        assert_eq!(solo.max, Some(1_000_000));

        // 上限不是统一 1M：MiMo 981504、Doubao 与 dev 相同。
        let mimo = catalog
            .entries
            .iter()
            .find(|e| e.id == "mimo-v2.6-pro")
            .unwrap();
        assert_eq!(mimo.max, Some(981_504));
        let doubao = catalog
            .entries
            .iter()
            .find(|e| e.id == "Doubao-Seed-2.1-Turbo")
            .unwrap();
        assert_eq!(doubao.max, Some(256_000));

        // 没有 max 的模型只有 dev；自定义条目被剔除；内部小视图按所属 function 入册。
        let kimi = catalog
            .entries
            .iter()
            .find(|e| e.id == "kimi-k2.7-code")
            .unwrap();
        assert_eq!(kimi.max, None);
        assert!(!catalog.entries.iter().any(|e| e.id == "custom_model_1m"));
        let summary = catalog.entries.iter().find(|e| e.id == "summary").unwrap();
        assert_eq!(summary.function, "chat_v3");
        assert_eq!(summary.dev, Some(256_000));

        // 生产解析一律不置 widened（无真机 WIDENED 证据，保守用 dev）。
        assert!(catalog.entries.iter().all(|e| !e.widened));
    }

    /// 数字字符串也要认（上游偶有 `"1000000"` 这种形态）。
    #[test]
    fn parse_accepts_numeric_strings() {
        let text = r#"{"function_configs":[{"config_info_list":[
            {"config_name":"x","context_window_tokens":{"dev":"200000","max":"1000000"}}
        ]}]}"#;
        let catalog = parse(text).expect("合法 JSON");
        assert_eq!(catalog.entries[0].dev, Some(200_000));
        assert_eq!(catalog.entries[0].max, Some(1_000_000));
    }

    /// 缺 `function_configs` ⇒ 明确报错（不静默产出空目录）。
    #[test]
    fn parse_rejects_unexpected_shape() {
        assert!(parse(r#"{"ok":true}"#).is_err());
        assert!(parse("not json").is_err());
    }

    /// 测试辅助：直接往内存装某个 function 桶（绕过 `install_for_test` 的变体主 function 约束）。
    fn install_function_entries(
        variant: TraeVariant,
        function: &str,
        entries: Vec<(&str, Option<i64>, Option<i64>, bool)>,
    ) {
        let catalog = ModelCatalog {
            fetched_at: 0,
            entries: entries
                .into_iter()
                .map(|(id, dev, max, widened)| CatalogEntry {
                    function: function.to_string(),
                    id: id.to_string(),
                    dev,
                    max,
                    widened,
                })
                .collect(),
        };
        install(variant, &catalog);
        if let Ok(mut set) = loaded().lock() {
            set.insert(key(variant));
        }
    }

    /// 测试辅助：**一次**安装多个 function 桶（模拟生产 `sync` 的全量快照）。
    ///
    /// 注意：生产 [`install`] 是按 region **整图替换**（`guard.insert(key, map)`），
    /// 若分多次调用 `install_function_entries`，后一次会把前一次的 function 桶抹掉。
    /// 要在同一 region 下同时保留多个 function，必须像这样在**同一个 catalog** 里一次装入。
    fn install_multi_function(
        variant: TraeVariant,
        entries: Vec<(&str, &str, Option<i64>, Option<i64>, bool)>,
    ) {
        let catalog = ModelCatalog {
            fetched_at: 0,
            entries: entries
                .into_iter()
                .map(|(function, id, dev, max, widened)| CatalogEntry {
                    function: function.to_string(),
                    id: id.to_string(),
                    dev,
                    max,
                    widened,
                })
                .collect(),
        };
        install(variant, &catalog);
        if let Ok(mut set) = loaded().lock() {
            set.insert(key(variant));
        }
    }
    /// ★ issue #154 C05：`context_for_function` 按 function 隔离；大小写/空白归一；
    /// 不存在的 function 不跨桶兜底。
    #[test]
    fn context_for_function_isolates_functions() {
        let _guard = test_memory_lock();
        let variant = TraeVariant::Trae; // 主 function = chat_v3
                                         // 两个 function 必须在同一次 install 里装入：生产 `install` 按 region 整图替换，
                                         // 分两次装会让后一次抹掉前一次的桶。
        install_multi_function(
            variant,
            vec![
                ("chat_v3", "glm", Some(116_000), Some(1_000_000), false),
                ("solo_agent", "glm", Some(200_000), Some(1_000_000), false),
            ],
        );

        let chat = context_for_function(variant, "chat_v3", "glm").expect("chat_v3 命中");
        assert_eq!(chat.dev, Some(116_000));
        let solo = context_for_function(variant, "solo_agent", "glm").expect("solo_agent 命中");
        assert_eq!(solo.dev, Some(200_000));

        // 归一化：function/model 大小写与首尾空白不影响命中。
        assert!(context_for_function(variant, " CHAT_V3 ", " GLM ").is_some());
        // 不存在的 function ⇒ None（不跨 function 兜底）。
        assert!(context_for_function(variant, "solo_work_lite", "glm").is_none());
    }

    /// ★ issue #154 C05：旧两参 `context_for` 走变体主 function；非 WIDENED 时第二档
    /// 保守回落 `dev`，不把 `max` 放大给 payload；有 WIDENED 证据才给 `max`。
    #[test]
    fn context_for_legacy_wrapper_conservative_until_widened() {
        let _guard = test_memory_lock();
        let variant = TraeVariant::Trae; // 主 function = chat_v3

        // 生产形态：max>dev 但 widened=false（无证据）⇒ 两档都给 dev，payload 的 max>dev 不成立。
        install_function_entries(
            variant,
            "chat_v3",
            vec![("glm", Some(116_000), Some(1_000_000), false)],
        );
        assert_eq!(
            context_for(variant, "glm"),
            Some((Some(116_000), Some(116_000)))
        );

        // 有 WIDENED 证据 ⇒ 第二档才给 max。
        install_function_entries(
            variant,
            "chat_v3",
            vec![("glm", Some(116_000), Some(1_000_000), true)],
        );
        assert_eq!(
            context_for(variant, "glm"),
            Some((Some(116_000), Some(1_000_000)))
        );
    }

    /// ★ P1-1：`context_raw_for` 不收口 —— 生产形态（`max>dev` 但 `widened=false`）
    /// 下仍返回真实 `(dev, max)`；而 gated 的 [`context_for`] 第二档回落 `dev`。
    /// 两者的边界正是「请求侧判定用 raw、`/v1/models` 可见窗口用 gated」。
    #[test]
    fn context_raw_for_returns_real_max_even_without_widened_evidence() {
        let _guard = test_memory_lock();
        let variant = TraeVariant::Trae; // 主 function = chat_v3

        // 生产 parse 形态：max>dev 但 widened=false（无真机 WIDENED 证据）。
        install_function_entries(
            variant,
            "chat_v3",
            vec![("deepseek", Some(120_000), Some(1_000_000), false)],
        );

        // raw：真实两档都透出，不看 widened。
        assert_eq!(
            context_raw_for(variant, "deepseek"),
            Some((Some(120_000), Some(1_000_000)))
        );
        // gated：第二档保守回落 dev（/v1/models 不得把 1M 漏给客户端）。
        assert_eq!(
            context_for(variant, "deepseek"),
            Some((Some(120_000), Some(120_000)))
        );

        // 目录缺失 ⇒ 两者都 None，不猜数字。
        assert_eq!(context_raw_for(variant, "missing-model"), None);
        assert_eq!(context_for(variant, "missing-model"), None);
    }

    /// ★ issue #154 C05：旧两参 `context_for` 只查变体主 function，不跨 function 借窗口。
    #[test]
    fn context_for_legacy_does_not_borrow_other_function() {
        let _guard = test_memory_lock();
        let variant = TraeVariant::Trae; // 主 function = chat_v3
                                         // 只装 solo_agent 桶（chat_v3 缺失）⇒ 即使同名模型在 solo_agent 有 200k，也返回 None。
        install_function_entries(
            variant,
            "solo_agent",
            vec![("glm", Some(200_000), Some(1_000_000), true)],
        );
        assert!(context_for(variant, "glm").is_none());
    }

    /// ★ issue #154 B02：catalog 请求的 function 全集钉死 14 个、顺序稳定、无重复。
    #[test]
    fn functions_list_has_14_pinned() {
        assert_eq!(TRAE_DETAIL_FUNCTIONS.len(), 14);
        let expected = [
            "builder",
            "builder_v3",
            "chat_v3",
            "code_reviewer",
            "code_review_summary",
            "refactor",
            "solo_agent",
            "solo_work_lite",
            "solo_coder",
            "solo_agent_lite",
            "solo_work_remote",
            "solo_design_lite",
            "solo_design_remote",
            "agent",
        ];
        assert_eq!(TRAE_DETAIL_FUNCTIONS, expected);
        let mut seen = std::collections::BTreeSet::new();
        for function in TRAE_DETAIL_FUNCTIONS {
            assert!(seen.insert(*function), "function 重复：{function}");
        }
    }

    /// ★ issue #154 B02：catalog TTL 环境变量解析，0/空/非法回落 24h 默认；合法值采用。
    #[test]
    fn ttl_parser_falls_back_to_default() {
        for bad in [
            None,
            Some(""),
            Some("  "),
            Some("0"),
            Some("-1"),
            Some("nope"),
        ] {
            assert_eq!(parse_ttl_ms(bad, CATALOG_TTL_MS), CATALOG_TTL_MS);
        }
        assert_eq!(parse_ttl_ms(Some("60000"), CATALOG_TTL_MS), 60_000);
    }

    #[test]
    fn sync_from_upstream_cache_populates_per_function_windows() {
        let _guard = test_memory_lock();
        let home = std::env::temp_dir().join(format!(
            "trae-catalog-sync-{}-{}",
            std::process::id(),
            buddy_switch_core::modules::config::now_ms()
        ));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".buddy-switch").join("trae")).unwrap();
        let previous = std::env::var_os("BUDDY_SWITCH_HOME");
        std::env::set_var("BUDDY_SWITCH_HOME", &home);
        let variant = TraeVariant::TraeMerged;
        let _ = buddy_switch_core::modules::trae::model_list_upstream::write_cache(
            variant,
            &serde_json::json!({
                "function_configs": [
                    {
                        "function": "chat_v3",
                        "config_info_list": [
                            {"config_name": "glm-5.3", "context_window_tokens": {"dev": 116000, "max": 1000000}}
                        ]
                    },
                    {
                        "function": "solo_agent",
                        "config_info_list": [
                            {"config_name": "new-agent-model", "context_window_tokens": {"dev": 200000, "max": 500000}}
                        ]
                    }
                ]
            }),
        );

        assert!(sync_from_upstream_cache(variant));
        let chat = context_for_function(variant, "chat_v3", "glm-5.3").expect("chat_v3 window");
        assert_eq!(chat.dev, Some(116_000));
        let agent =
            context_for_function(variant, "solo_agent", "new-agent-model").expect("solo_agent");
        assert_eq!(agent.dev, Some(200_000));
        assert_eq!(agent.max, Some(500_000));

        match previous {
            Some(v) => std::env::set_var("BUDDY_SWITCH_HOME", v),
            None => std::env::remove_var("BUDDY_SWITCH_HOME"),
        }
        let _ = std::fs::remove_dir_all(&home);
    }
}
