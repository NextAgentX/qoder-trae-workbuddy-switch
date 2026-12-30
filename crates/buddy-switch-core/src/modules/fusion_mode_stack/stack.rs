//! Stack 模式叠加引擎。
//!
//! 忠实移植上游 `src-tauri/src/mode/stack.rs`：Stack 多成员优先级顺序、模型白名单/禁用与映射、
//! Claude/Codex/AGY/Desktop 模型列表生成（published 过滤、`agy_unpublished_reason`、
//! `claude_tier_defaults`、`role_target`/`claude_role_candidate`、`allocate_key`、
//! `encode`/`decode` round-trip 与损坏输入拒绝）。
//!
//! 上游的 `Database`/`DeviceStore` 依赖在本内核里收敛为 [`ProviderRegistry`] trait，
//! 状态读取由调用方传入 [`super::state::LiveState`]。

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use super::model::{
    env_string, has_one_m_marker, is_custom_icon, slug, strip_one_m_suffix_for_upstream,
    AppType, Provider, ONE_M_MARKER,
};
use super::state::{Mode, StackRoleBindings, StackRoleTarget, StackState};

/// 供应商注册表抽象：按应用与 id 取一行供应商配置。
pub trait ProviderRegistry: Send + Sync {
    fn get(&self, app: AppType, id: &str) -> Option<Provider>;
}

const CLAUDE_PREFIX: &str = "ccs-claude-";
const CLAUDE_SEPARATOR: &str = "--";
const CODEX_PREFIX: &str = "ccs-";
const CODEX_SEPARATOR: char = '/';
const DESKTOP_PREFIX: &str = "claude-fable-ccs-";
const AGY_PREFIX: &str = "ccs-";
const AGY_SEPARATOR: &str = "--";
const DESKTOP_CODE_DIGITS: usize = 6;

/// Claude Code 的 Stack 模型 id：`ccs-claude-<key>--<model>`。
/// Codex 的 Stack 模型 id：`ccs-<key>/<model>`。
/// Antigravity 的 Stack 模型 id：`ccs-<key>--<model>`。
/// Claude Desktop 的 Stack 模型 id：`claude-fable-ccs-<6 位数字>`。

/// 给 `provider` 一个 key：登记过就用原来的（移除后重新加入，旧会话里的 id 继续有效），
/// 没有就按图标、名称生成一个新的写进登记簿。
///
/// 新 key 和登记簿里所有的 key 去重，不只是当前成员：已移除、已删除的供应商的 key 也
/// 占着位置，旧 id 才不会被发给新来的这家。对应上游 `allocate_key`。
pub fn allocate_key(stack: &mut StackState, provider: &Provider) -> String {
    if let Some(key) = stack.key_of(&provider.id) {
        return key.to_string();
    }
    // 自定义图标是一长串 base64，拿来生成 key 没有意义，只用内置图标名
    let icon = provider
        .icon
        .as_deref()
        .filter(|icon| !is_custom_icon(icon));
    let base = [icon, Some(provider.name.as_str())]
        .into_iter()
        .flatten()
        .map(slug)
        .find(|candidate| !candidate.is_empty())
        .unwrap_or_else(|| {
            let id: String = slug(&provider.id)
                .chars()
                .filter(|c| *c != '-')
                .take(6)
                .collect();
            format!("p{id}")
        });
    let mut key = base.clone();
    let mut suffix = 2;
    while stack.keys.contains_key(&key) {
        key = format!("{base}-{suffix}");
        suffix += 1;
    }
    stack.keys.insert(key.clone(), provider.id.clone());
    key
}

/// Stack 模型 id。Claude 的上游是 1M 窗口时末尾带 `[1m]`，Claude Code 才按 1M 计算；
/// Claude Desktop 的 1M 写在模型条目里，id 不带标记。对应上游 `encode`。
pub fn encode(app: AppType, key: &str, model: &str, one_m: bool) -> String {
    match app {
        AppType::Codex => format!("{CODEX_PREFIX}{key}{CODEX_SEPARATOR}{model}"),
        AppType::ClaudeDesktop => format!("{DESKTOP_PREFIX}{}", desktop_code(key, model)),
        AppType::Agy => format!("{AGY_PREFIX}{key}{AGY_SEPARATOR}{model}"),
        _ => {
            let marker = if one_m { ONE_M_MARKER } else { "" };
            format!("{CLAUDE_PREFIX}{key}{CLAUDE_SEPARATOR}{model}{marker}")
        }
    }
}

/// Claude Desktop Stack 模型 id 里的数字：key 和上游模型名的 FNV-1a 散列取 6 位。
/// 不用标准库的散列：它不保证跨版本稳定，客户端会一直带着选中过的 id。
fn desktop_code(key: &str, model: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key.bytes().chain([0]).chain(model.bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!(
        "{:0width$}",
        hash % 10u64.pow(DESKTOP_CODE_DIGITS as u32),
        width = DESKTOP_CODE_DIGITS
    )
}

/// 解码的结果。对应上游 `Decoded`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decoded<'a> {
    /// 不带保留前缀：普通模型名，照旧走代理路由。
    Plain,
    /// 带保留前缀，但切不出 key 和模型。
    Malformed,
    /// 带保留前缀。`model` 可以含 `/` 和 `--`。
    Stack {
        key: &'a str,
        model: &'a str,
        /// Claude id 末尾带着 1M 标记。
        one_m: bool,
    },
    /// Claude Desktop 的 Stack id：只有数字，key 和模型要按名单反查。
    Code(&'a str),
}

/// 按客户端的格式解码模型 id。对应上游 `decode`。
pub fn decode<'a>(app: AppType, id: &'a str) -> Decoded<'a> {
    let (rest, separator, one_m) = match app {
        AppType::Claude => {
            let Some(rest) = id.strip_prefix(CLAUDE_PREFIX) else {
                return Decoded::Plain;
            };
            let stripped = strip_one_m_suffix_for_upstream(rest);
            (stripped, CLAUDE_SEPARATOR, stripped.len() != rest.len())
        }
        AppType::Codex => {
            let Some(rest) = id.strip_prefix(CODEX_PREFIX) else {
                return Decoded::Plain;
            };
            if !rest.contains(CODEX_SEPARATOR) {
                return Decoded::Plain;
            }
            (rest, "/", false)
        }
        AppType::Agy => {
            let Some(rest) = id.strip_prefix(AGY_PREFIX) else {
                return Decoded::Plain;
            };
            if !rest.contains(AGY_SEPARATOR) {
                return Decoded::Plain;
            }
            (rest, AGY_SEPARATOR, false)
        }
        AppType::ClaudeDesktop => {
            let Some(rest) = id.strip_prefix(DESKTOP_PREFIX) else {
                return Decoded::Plain;
            };
            let code = strip_one_m_suffix_for_upstream(rest);
            return if code.len() == DESKTOP_CODE_DIGITS
                && code.bytes().all(|b| b.is_ascii_digit())
            {
                Decoded::Code(code)
            } else {
                Decoded::Malformed
            };
        }
        _ => return Decoded::Plain,
    };
    match rest.split_once(separator) {
        Some((key, model)) if !key.is_empty() && !model.is_empty() => Decoded::Stack {
            key,
            model,
            one_m,
        },
        _ => Decoded::Malformed,
    }
}

/// Claude Stack 供应商发布给客户端的一个模型。对应上游 `StackModel`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackModel {
    /// 发布给客户端的 id（带保留前缀）。
    pub id: String,
    /// 发往上游的模型名：行里配置的原值（可能带 `[1M]`）。
    pub upstream: String,
    /// 模型自己的显示名（行里配的，没有是模型名），不带供应商名。
    pub name: String,
    /// 选择器里显示的名字：`<显示名>（<供应商名>）`。
    pub display_name: String,
    /// 选择器里的说明。
    pub description: String,
    /// 上游是 1M 窗口（id 带 `[1m]`）。
    pub one_m: bool,
    /// 非 1M 模型的窗口：行里的 `CLAUDE_CODE_MAX_CONTEXT_TOKENS`，没有是 200K。
    pub window: u64,
}

/// 行里要发布的一个模型（还没加前缀）。
struct Found {
    /// 去掉 1M 标记的模型名。
    model: String,
    /// 发往上游的原值（1M 模型带标记）。
    upstream: String,
    name: Option<String>,
    one_m: bool,
}

/// 按去掉 1M 标记后的名字去重地加入 `found`。同一个模型有一处带 1M 标记就按 1M。
fn push_found(found: &mut Vec<Found>, upstream: &str, name: Option<String>) {
    let model = strip_one_m_suffix_for_upstream(upstream).trim().to_string();
    if model.is_empty() {
        return;
    }
    let one_m = has_one_m_marker(upstream);
    match found.iter_mut().find(|entry| entry.model == model) {
        Some(entry) => {
            if one_m && !entry.one_m {
                entry.upstream = upstream.to_string();
                entry.one_m = true;
            }
            if entry.name.is_none() {
                entry.name = name;
            }
        }
        None => found.push(Found {
            model,
            upstream: upstream.to_string(),
            name,
            one_m,
        }),
    }
}

/// Stack 模型列表（`meta.stackModels`）里的模型。
fn listed_models(list: &[super::model::StackModelEntry]) -> Vec<Found> {
    let mut found = Vec::new();
    for entry in list {
        let raw = entry.model.trim();
        let model = strip_one_m_suffix_for_upstream(raw).trim();
        let upstream = if entry.one_m || has_one_m_marker(raw) {
            format!("{model}{ONE_M_MARKER}")
        } else {
            model.to_string()
        };
        let name = entry
            .display_name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string);
        push_found(&mut found, &upstream, name);
    }
    found
}

/// 模型映射里的模型：`ANTHROPIC_MODEL` 和各档 `ANTHROPIC_DEFAULT_*_MODEL`。
fn mapped_models(env: &Map<String, Value>) -> Vec<Found> {
    const ROLES: [(&str, Option<&str>); 5] = [
        ("ANTHROPIC_MODEL", None),
        (
            "ANTHROPIC_DEFAULT_OPUS_MODEL",
            Some("ANTHROPIC_DEFAULT_OPUS_MODEL_NAME"),
        ),
        (
            "ANTHROPIC_DEFAULT_SONNET_MODEL",
            Some("ANTHROPIC_DEFAULT_SONNET_MODEL_NAME"),
        ),
        (
            "ANTHROPIC_DEFAULT_HAIKU_MODEL",
            Some("ANTHROPIC_DEFAULT_HAIKU_MODEL_NAME"),
        ),
        (
            "ANTHROPIC_DEFAULT_FABLE_MODEL",
            Some("ANTHROPIC_DEFAULT_FABLE_MODEL_NAME"),
        ),
    ];
    let mut found = Vec::new();
    for (model_key, name_key) in ROLES {
        let Some(upstream) = env_string(env, model_key) else {
            continue;
        };
        let name = name_key.and_then(|name_key| env_string(env, name_key).map(str::to_string));
        push_found(&mut found, upstream, name);
    }
    found
}

/// 给找到的模型加上前缀、显示名和窗口。
fn stack_models(key: &str, provider: &Provider, found: Vec<Found>) -> Vec<StackModel> {
    let window = provider
        .env()
        .and_then(|env| env.get("CLAUDE_CODE_MAX_CONTEXT_TOKENS"))
        .and_then(|value| match value {
            Value::Number(number) => number.as_u64(),
            Value::String(text) => text.trim().parse().ok(),
            _ => None,
        })
        .filter(|window| *window > 0)
        .unwrap_or(super::model::CLAUDE_DEFAULT_WINDOW);
    found
        .into_iter()
        .map(|found| {
            let name = found.name.unwrap_or_else(|| found.model.clone());
            let shown_window = if found.one_m { 1_000_000 } else { window };
            StackModel {
                id: encode(AppType::Claude, key, &found.model, found.one_m),
                display_name: display_name(&name, &provider.name),
                name,
                description: provider_model_description(&provider.name, &found.model, shown_window),
                upstream: found.upstream,
                one_m: found.one_m,
                window,
            }
        })
        .collect()
}

/// Claude 行发布的模型：配了 Stack 模型列表就是列表，清空了就什么都不发布；
/// 没配时是模型映射。对应上游 `claude_models`。
pub fn claude_models(key: &str, provider: &Provider) -> Vec<StackModel> {
    let listed = provider
        .meta
        .as_ref()
        .and_then(|meta| meta.stack_models.as_deref());
    let found = match listed {
        Some(list) => listed_models(list),
        None => provider
            .env()
            .map(mapped_models)
            .unwrap_or_default(),
    };
    stack_models(key, provider, found)
}

/// Codex 行发布的模型 id：行里的模型目录，没有配置目录时只有行的 `model`。
/// 对应上游 `codex_model_ids`。
pub fn codex_model_ids(key: &str, provider: &Provider) -> Vec<String> {
    let config = provider
        .settings_config
        .get("config")
        .and_then(Value::as_str)
        .unwrap_or("");
    codex_published_models(&provider.settings_config, config)
        .into_iter()
        .map(|model| encode(AppType::Codex, key, &model, false))
        .collect()
}

/// Codex 目录里的模型名（按目录顺序，去重）；目录为空时取顶层 `model`。
fn codex_published_models(settings: &Value, config_text: &str) -> Vec<String> {
    let mut specs: Vec<String> = settings
        .get("modelCatalog")
        .and_then(|catalog| catalog.get("models"))
        .and_then(|models| models.as_array())
        .into_iter()
        .flatten()
        .filter_map(|model_config| {
            let value = model_config
                .get("model")
                .or_else(|| model_config.get("modelId"))
                .and_then(|value| value.as_str());
            value
                .map(str::trim)
                .filter(|model| !model.is_empty())
                .map(str::to_string)
        })
        .collect();
    let mut seen = std::collections::HashSet::new();
    specs.retain(|model| seen.insert(model.clone()));
    if let Some(model) = codex_top_level_model(config_text) {
        if specs.is_empty() {
            specs.push(model);
        }
    }
    specs
}

/// 从 `config.toml` 文本里取顶层 `model`（白名单内不引入 toml crate，做最小扫描）。
fn codex_top_level_model(config_text: &str) -> Option<String> {
    for line in config_text.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("model") else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim();
        let value = rest
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .or_else(|| rest.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')));
        if let Some(value) = value {
            let value = value.trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

/// Antigravity 成员为什么不发布模型（给前端灰显用）。对应上游 `agy_unpublished`。
pub mod agy_unpublished {
    /// 只能直连的卡：没有 Key、用了自定义 CA 证书。
    pub const CANNOT_ROUTE: &str = "cannotRoute";
    /// 协议和默认那家不同：agy 一个网关只讲一种协议，代理不转格式。
    pub const WIRE_PROTOCOL: &str = "wireProtocol";
    /// 没在模型里列出模型：成员的模型要写进选择器，列表只能由 CC Switch 给。
    pub const NO_MODELS: &str = "noModels";
}

/// 行里配的网关协议（没配是 genai）。对应上游 `row_wire_protocol`。
pub fn row_wire_protocol(settings: &Value) -> &'static str {
    let options = settings.get("gateway").and_then(Value::as_object);
    match options.and_then(|o| o.get("wireProtocol")).and_then(Value::as_str) {
        Some("openai") => "openai",
        _ => "genai",
    }
}

/// 这张卡能不能经代理路由：非官方、没配自定义 CA、带可用 Key。
/// 对应上游 `agy_direct::can_route` 的判定语义。
pub fn agy_can_route(provider: &Provider) -> bool {
    let official = provider.category.as_deref() == Some("official");
    if official {
        return false;
    }
    let gateway = provider
        .settings_config
        .get("gateway")
        .and_then(Value::as_object);
    if gateway.and_then(|g| g.get("caCertPath")).is_some() {
        return false;
    }
    let env = provider.settings_config.get("env").and_then(Value::as_object);
    let has_key = env.and_then(|e| e.get("GEMINI_API_KEY"))
        .or_else(|| env.and_then(|e| e.get("GOOGLE_GEMINI_API_KEY")))
        .and_then(Value::as_str)
        .map(str::trim)
        .is_some_and(|v| !v.is_empty());
    has_key
}

/// Antigravity 这家作为成员发布不了模型的原因。`route_protocol` 是默认那家的协议，
/// 不在代理模式时为 `None`，不按协议比。对应上游 `agy_unpublished_reason`。
pub fn agy_unpublished_reason(
    provider: &Provider,
    route_protocol: Option<&str>,
) -> Option<&'static str> {
    if !agy_can_route(provider) {
        return Some(agy_unpublished::CANNOT_ROUTE);
    }
    let protocol = row_wire_protocol(&provider.settings_config);
    if route_protocol.is_some_and(|route| route != protocol) {
        return Some(agy_unpublished::WIRE_PROTOCOL);
    }
    if agy_model_entries(provider).is_empty() {
        return Some(agy_unpublished::NO_MODELS);
    }
    None
}

/// 这家路由时的模型表条目（含推理强度变体）。
fn agy_model_entries(provider: &Provider) -> Vec<Value> {
    let gateway = provider
        .settings_config
        .get("gateway")
        .and_then(Value::as_object);
    let Some(models) = gateway.and_then(|g| g.get("models")).and_then(Value::as_array) else {
        return Vec::new();
    };
    let options = gateway.and_then(|g| g.get("modelOptions")).and_then(Value::as_object);
    let mut entries = Vec::new();
    for raw in models {
        let (id, own): (String, Option<&Value>) = match raw {
            Value::String(id) => (id.clone(), options.and_then(|o| o.get(id))),
            Value::Object(_) => {
                let id = raw
                    .get("modelId")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                (id, Some(raw))
            }
            _ => continue,
        };
        if id.is_empty() {
            continue;
        }
        let mut entry = Map::new();
        entry.insert("modelId".into(), json!(id));
        if let Some(name) = own.and_then(|o| o.get("displayName")).and_then(Value::as_str) {
            entry.insert("displayName".into(), json!(name));
        }
        if let Some(max) = own.and_then(|o| o.get("maxTokens")).and_then(Value::as_u64) {
            if max > 0 {
                entry.insert("maxTokens".into(), json!(max));
            }
        }
        // 推理强度变体：`@effort-<档位>` 叠在模型 id 最后。
        let variants = own
            .and_then(|o| o.get("effortVariants"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if variants.is_empty() {
            entries.push(Value::Object(entry));
            continue;
        }
        let base_name = entry
            .get("displayName")
            .and_then(Value::as_str)
            .unwrap_or(&id)
            .to_string();
        for level in variants {
            let Some(level) = level.as_str() else { continue };
            let mut variant = entry.clone();
            variant.insert("modelId".into(), json!(format!("{id}@effort-{level}")));
            let (stem, _) = split_effort_label(&base_name);
            variant.insert(
                "displayName".into(),
                json!(format!("{stem} ({})", effort_label(level))),
            );
            entries.push(Value::Object(variant));
        }
    }
    entries
}

fn effort_label(level: &str) -> &'static str {
    match level {
        "low" => "Low",
        "medium" => "Medium",
        "high" => "High",
        "xhigh" => "XHigh",
        _ => "Max",
    }
}

/// 拆开显示名末尾的档位：`Gemini 4 Argon (Medium)` → (`Gemini 4 Argon`, ` (Medium)`)。
/// 对应上游 `split_effort_label`。
pub fn split_effort_label(name: &str) -> (&str, &str) {
    let Some(open) = name.strip_suffix(')').and_then(|rest| rest.rfind(" (")) else {
        return (name, "");
    };
    let label = &name[open + 2..name.len() - 1];
    let known = ["Low", "Medium", "High", "XHigh", "Max"]
        .into_iter()
        .any(|level| level.eq_ignore_ascii_case(label));
    if known && open > 0 {
        name.split_at(open)
    } else {
        (name, "")
    }
}

/// Antigravity 成员发布的模型条目，id 换成带前缀的，显示名是 `<显示名>（<供应商名>）`。
/// 发布不了的（[`agy_unpublished_reason`]）没有。对应上游 `agy_models`。
pub fn agy_models(key: &str, provider: &Provider, route_protocol: Option<&str>) -> Vec<Value> {
    if agy_unpublished_reason(provider, route_protocol).is_some() {
        return Vec::new();
    }
    agy_model_entries(provider)
        .into_iter()
        .filter_map(|entry| {
            let mut entry = entry.as_object()?.clone();
            let model = entry.get("modelId")?.as_str()?.to_string();
            let name = entry
                .get("displayName")
                .and_then(Value::as_str)
                .unwrap_or(&model)
                .to_string();
            entry.insert(
                "modelId".into(),
                Value::String(encode(AppType::Agy, key, &model, false)),
            );
            // 档位留在最后（`<模型>（<供应商>） (High)`）。
            let (stem, effort) = split_effort_label(&name);
            entry.insert(
                "displayName".into(),
                Value::String(format!("{}{effort}", display_name(stem, &provider.name))),
            );
            Some(Value::Object(entry))
        })
        .collect()
}

/// Antigravity 的这些成员发布给客户端的模型条目，按名单顺序。默认那家不发布。
/// 对应上游 `agy_published`。
pub fn agy_published(members: &[Member], route_protocol: Option<&str>) -> Vec<Value> {
    members
        .iter()
        .filter(|member| !member.route)
        .flat_map(|member| agy_models(&member.key, &member.provider, route_protocol))
        .collect()
}

/// Claude Desktop Stack 供应商发布的一个模型。对应上游 `DesktopStackModel`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopStackModel {
    /// 发布给 Desktop 的 id（`claude-fable-ccs-<数字>`）。
    pub id: String,
    /// 发往上游的模型名：行里映射表的目标模型。
    pub upstream: String,
    /// 选择器里显示的名字（`labelOverride`）：`<供应商名> / <模型显示名>`。
    pub label: String,
    /// 供应商名（模型说明里用）。
    pub provider_name: String,
    /// 映射表里这个模型标了 1M。
    pub supports_1m: bool,
}

/// Claude Desktop 行发布的模型：映射表的目标模型，按模型名去重（任何一条标了 1M 就按 1M）。
/// 对应上游 `desktop_models`。
pub fn desktop_models(key: &str, provider: &Provider) -> Vec<DesktopStackModel> {
    let Some(routes) = provider
        .meta
        .as_ref()
        .map(|meta| &meta.desktop_routes)
    else {
        return Vec::new();
    };
    let mut models: Vec<DesktopStackModel> = Vec::new();
    for route in routes {
        if let Some(existing) = models
            .iter_mut()
            .find(|model| model.upstream == route.model)
        {
            existing.supports_1m |= route.supports_1m.unwrap_or(false);
            continue;
        }
        let name = route
            .label_override
            .clone()
            .unwrap_or_else(|| route.model.clone());
        models.push(DesktopStackModel {
            id: encode(AppType::ClaudeDesktop, key, &route.model, false),
            label: format!("{} / {name}", provider.name),
            provider_name: provider.name.clone(),
            upstream: route.model.clone(),
            supports_1m: route.supports_1m.unwrap_or(false),
        });
    }
    models
}

/// Claude Desktop 的这些成员发布给客户端的模型，按名单顺序。路由那家不发布。
/// 两个模型撞了同一个数字时后一个不发布：id 是散列出来的，换数字就不稳定了。
/// 对应上游 `desktop_published`。
pub fn desktop_published(members: &[Member]) -> Vec<DesktopStackModel> {
    let mut seen = std::collections::HashSet::new();
    let mut published = Vec::new();
    for member in members.iter().filter(|member| !member.route) {
        for model in desktop_models(&member.key, &member.provider) {
            if !seen.insert(model.id.clone()) {
                continue;
            }
            published.push(model);
        }
    }
    published
}

/// 选择器里 Stack 模型的显示名：`<模型显示名>（<供应商名>）`。对应上游 `display_name`。
pub fn display_name(model: &str, provider_name: &str) -> String {
    format!("{model}（{provider_name}）")
}

/// 窗口的简写：整百万写 `1M`，其余按千写 `256K`，不足一千照原样。
fn window_label(window: u64) -> Option<String> {
    match window {
        0 => None,
        w if w % 1_000_000 == 0 => Some(format!("{}M", w / 1_000_000)),
        w if w >= 1_000 => Some(format!("{}K", (w + 500) / 1_000)),
        w => Some(w.to_string()),
    }
}

/// Codex Stack 模型的说明：`<上游模型名> · <窗口>`。对应上游 `model_description`。
pub fn model_description(model: &str, window: u64) -> String {
    match window_label(window) {
        Some(window) => format!("{model} · {window}"),
        None => model.to_string(),
    }
}

/// Claude Code、Claude Desktop 里模型的说明：`<供应商名> · <上游模型名> · <窗口>`。
/// 对应上游 `provider_model_description`。
pub fn provider_model_description(provider_name: &str, model: &str, window: u64) -> String {
    let description = model_description(model, window);
    match provider_name.trim() {
        "" => description,
        name => format!("{name} · {description}"),
    }
}

/// 一家 Stack 供应商发布给客户端的模型 id。
fn model_ids_of(
    app: AppType,
    key: &str,
    provider: &Provider,
    route: bool,
    route_protocol: Option<&str>,
) -> Vec<String> {
    match app {
        AppType::Claude => claude_models(key, provider)
            .into_iter()
            .map(|model| model.id)
            .collect(),
        AppType::Codex if !route => codex_model_ids(key, provider),
        AppType::ClaudeDesktop if !route => desktop_models(key, provider)
            .into_iter()
            .map(|model| model.id)
            .collect(),
        AppType::Agy if !route => agy_models(key, provider, route_protocol)
            .into_iter()
            .filter_map(|entry| entry.get("modelId")?.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    }
}

/// 名单里的一家。对应上游 `Member`。
#[derive(Debug, Clone)]
pub struct Member {
    pub provider: Provider,
    pub key: String,
    /// 这家是路由那家（默认）。
    pub route: bool,
    /// 发布给客户端的模型 id。
    pub model_ids: Vec<String>,
    /// Antigravity：这家作为成员发布不了模型的原因，默认那家不算。
    pub unpublished: Option<&'static str>,
}

/// Antigravity 默认那家（代理路由）的协议：成员只发布同协议的。别的应用、不在代理模式、
/// 读不出这家时为 `None`（不按协议比）。对应上游 `route_protocol`。
pub fn route_protocol(registry: &dyn ProviderRegistry, app: AppType, route: Option<&str>) -> Option<&'static str> {
    if app != AppType::Agy {
        return None;
    }
    let Some(route) = route else { return None };
    registry
        .get(app, route)
        .map(|provider| row_wire_protocol(&provider.settings_config))
}

/// 名单里还在库里的成员，按加入顺序。对应上游 `members`。
pub fn members(
    registry: &dyn ProviderRegistry,
    app: AppType,
    stack: &StackState,
    route: Option<&str>,
) -> Vec<Member> {
    let mut members = Vec::with_capacity(stack.members.len());
    let protocol = route_protocol(registry, app, route);
    for id in &stack.members {
        let Some(key) = stack.key_of(id) else {
            continue;
        };
        let Some(provider) = registry.get(app, id) else {
            continue;
        };
        let route = route == Some(id.as_str());
        let model_ids = model_ids_of(app, key, &provider, route, protocol);
        let unpublished = match app {
            AppType::Agy if !route => agy_unpublished_reason(&provider, protocol),
            _ => None,
        };
        members.push(Member {
            key: key.to_string(),
            provider,
            route,
            model_ids,
            unpublished,
        });
    }
    members
}

/// 这个成员发布 Stack 模型。Codex 路由那家不发布，Claude 路由那家照常发布；名单都保留。
/// 对应上游 `is_published`。
pub fn is_published(member: &Member) -> bool {
    member.route || !member.model_ids.is_empty()
}

/// 发布 Stack 模型的成员（按名单顺序）。Stack 模式关着时没有：名单留着。
/// 对应上游 `published_members`。
pub fn published_members(
    registry: &dyn ProviderRegistry,
    app: AppType,
    stack: &StackState,
    route: Option<&str>,
) -> Vec<Member> {
    if !stack.enabled || stack.members.is_empty() {
        return Vec::new();
    }
    let mut members = members(registry, app, stack, route);
    members.retain(is_published);
    members
}

/// Claude 的这些成员发布给客户端的模型，按名单顺序。对应上游 `claude_published`。
pub fn claude_published(members: &[Member]) -> Vec<StackModel> {
    members
        .iter()
        .flat_map(|member| claude_models(&member.key, &member.provider))
        .collect()
}

/// Claude Desktop 的这些成员发布给客户端的模型，按名单顺序。
pub fn desktop_published_now(members: &[Member]) -> Vec<DesktopStackModel> {
    desktop_published(members)
}

/// Claude Code 四档。对应上游 `Tier`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    Haiku,
    Sonnet,
    Opus,
    Fable,
}

impl Tier {
    pub const ENV_ORDER: [Tier; 4] = [Tier::Haiku, Tier::Sonnet, Tier::Opus, Tier::Fable];

    pub fn model_key(self) -> &'static str {
        match self {
            Tier::Haiku => "ANTHROPIC_DEFAULT_HAIKU_MODEL",
            Tier::Sonnet => "ANTHROPIC_DEFAULT_SONNET_MODEL",
            Tier::Opus => "ANTHROPIC_DEFAULT_OPUS_MODEL",
            Tier::Fable => "ANTHROPIC_DEFAULT_FABLE_MODEL",
        }
    }

    pub fn name_key(self) -> &'static str {
        match self {
            Tier::Haiku => "ANTHROPIC_DEFAULT_HAIKU_MODEL_NAME",
            Tier::Sonnet => "ANTHROPIC_DEFAULT_SONNET_MODEL_NAME",
            Tier::Opus => "ANTHROPIC_DEFAULT_OPUS_MODEL_NAME",
            Tier::Fable => "ANTHROPIC_DEFAULT_FABLE_MODEL_NAME",
        }
    }

    pub fn alias(self) -> &'static str {
        match self {
            Tier::Haiku => "haiku",
            Tier::Sonnet => "sonnet",
            Tier::Opus => "opus",
            Tier::Fable => "fable",
        }
    }
}

/// 未绑定的 Claude Code 档位用默认那家（路由）的哪个模型。对应上游 `claude_tier_defaults`。
pub fn claude_tier_defaults(members: &[Member]) -> BTreeMap<&'static str, StackModel> {
    let Some(route) = members.iter().find(|member| member.route) else {
        return BTreeMap::new();
    };
    let listed = claude_models(&route.key, &route.provider);
    let Some(first) = listed.first() else {
        return BTreeMap::new();
    };
    let env = route.provider.env();
    let mapped = |key: &str| env.and_then(|env| env_string(env, key));
    fn bare(model: &str) -> &str {
        strip_one_m_suffix_for_upstream(model).trim()
    }
    let own = |tier: Tier| match tier {
        Tier::Haiku => mapped(tier.model_key()).or_else(|| mapped("ANTHROPIC_SMALL_FAST_MODEL")),
        _ => mapped(tier.model_key()),
    };
    let main = mapped("ANTHROPIC_MODEL").map(bare);
    let opus = own(Tier::Opus).map(bare);
    let filled = [Tier::Haiku, Tier::Sonnet]
        .into_iter()
        .all(|tier| own(tier).map(bare) == opus);
    Tier::ENV_ORDER
        .into_iter()
        .map(|tier| {
            let model = own(tier)
                .filter(|_| tier != Tier::Opus)
                .filter(|model| {
                    let model = Some(bare(model));
                    model != main && !(filled && model == opus)
                })
                .and_then(|upstream| {
                    listed
                        .iter()
                        .find(|model| bare(&model.upstream) == bare(upstream))
                        .cloned()
                        .or_else(|| {
                            let mut found = Vec::new();
                            let name = mapped(tier.name_key()).map(str::to_string);
                            push_found(&mut found, upstream, name);
                            stack_models(&route.key, &route.provider, found).pop()
                        })
                });
            (tier.alias(), model.unwrap_or_else(|| first.clone()))
        })
        .collect()
}

pub const CLAUDE_ROLES: [&str; 4] = ["haiku", "sonnet", "opus", "fable"];

/// 按档位名取绑定目标。对应上游 `role_target`。
pub fn role_target<'a>(bindings: &'a StackRoleBindings, role: &str) -> Option<&'a StackRoleTarget> {
    match role {
        "haiku" => bindings.haiku.as_ref(),
        "sonnet" => bindings.sonnet.as_ref(),
        "opus" => bindings.opus.as_ref(),
        "fable" => bindings.fable.as_ref(),
        _ => None,
    }
}

/// 按成员身份和模型 ID 匹配；不能靠模型名猜测另一家的目标。`[1m]` 标记不参与比较。
/// 对应上游 `claude_role_candidate`。
pub fn claude_role_candidate(members: &[Member], target: &StackRoleTarget) -> Option<StackModel> {
    let member = members
        .iter()
        .find(|member| member.provider.id == target.provider_id)?;
    claude_models(&member.key, &member.provider)
        .into_iter()
        .find(|model| {
            strip_one_m_suffix_for_upstream(&model.id)
                == strip_one_m_suffix_for_upstream(&target.model_id)
        })
}

/// 给界面看的绑定：还有效的换成现在发布的 id，失效的保留原值。
pub fn claude_current_bindings(
    members: &[Member],
    bindings: &StackRoleBindings,
) -> StackRoleBindings {
    let current = |target: &Option<StackRoleTarget>| {
        target.as_ref().map(|target| StackRoleTarget {
            provider_id: target.provider_id.clone(),
            model_id: claude_role_candidate(members, target)
                .map_or_else(|| target.model_id.clone(), |model| model.id),
        })
    };
    StackRoleBindings {
        haiku: current(&bindings.haiku),
        sonnet: current(&bindings.sonnet),
        opus: current(&bindings.opus),
        fable: current(&bindings.fable),
    }
}

/// 解析请求里的模型 id 时为什么解不出来。对应上游 `StackMiss`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StackMiss {
    /// 这个应用不在 Stack 模式（路由模式下名单留着，但不发布、也不转发）。
    StackOff,
    /// key 没登记，或 id 切不出 key 和模型。
    Unknown,
    /// 这家已经从 Stack 名单移除。
    Removed,
    /// 这家已经从 CC Switch 删除。
    Deleted,
    /// Antigravity：仍在名单里，但这家现在只能直连。
    CannotRoute,
    /// Antigravity：这家的协议和默认那家不同。
    WireProtocol,
}

impl StackMiss {
    /// 返回给客户端的错误文案。对应上游 `StackMiss::message`。
    pub fn message(&self, app: AppType, model: &str) -> String {
        match self {
            Self::StackOff if app == AppType::Codex => format!(
                "聚合的模型 {model} 只能在聚合模式下使用，当前没有开启聚合模式，请在模型列表里重新选择。如果重新选择并发送消息后仍报这个错，请在这个会话里运行 /compact，再完全退出并重启 Codex (Aggregated model {model} only works in Stack mode, which is off; pick a model from the model list again. If this error persists after you pick one and send a message, run /compact in this session, then fully quit and restart Codex)"
            ),
            Self::StackOff => format!(
                "聚合的模型 {model} 只能在聚合模式下使用，当前没有开启聚合模式，请在模型列表里重新选择 (Aggregated model {model} only works in Stack mode, which is off; pick a model from the model list again)"
            ),
            Self::Unknown => format!(
                "聚合的模型 {model} 在 CC Switch 里不存在，请在模型列表里重新选择 (Aggregated model {model} is unknown to CC Switch; pick a model from the model list again)"
            ),
            Self::Removed => format!(
                "聚合的模型 {model} 已从 CC Switch 移除，请在模型列表里重新选择 (Aggregated model {model} was removed from CC Switch; pick a model from the model list again)"
            ),
            Self::Deleted => format!(
                "聚合的模型 {model} 对应的供应商已删除，请在模型列表里重新选择 (The provider of aggregated model {model} was deleted; pick a model from the model list again)"
            ),
            Self::CannotRoute => format!(
                "聚合的模型 {model} 对应的供应商现在只能直连，请在模型列表里重新选择 (The provider of aggregated model {model} now requires a direct connection. Pick another model from the list.)"
            ),
            Self::WireProtocol => format!(
                "聚合的模型 {model} 所在供应商的协议和默认供应商不同，现在不可用，请在模型列表里重新选择 (The provider of aggregated model {model} speaks a different protocol from the default provider; pick a model from the model list again)"
            ),
        }
    }
}

/// 选中 Stack 模型的请求要发往的那一家。对应上游 `StackTarget`。
#[derive(Debug, Clone)]
pub struct StackTarget {
    pub provider: Provider,
    /// 发往上游的模型名。
    pub upstream_model: String,
    /// 客户端发来的带前缀 id（只用于日志展示）。
    pub original_model: String,
}

#[derive(Debug, Clone)]
pub enum Resolved {
    /// 普通模型名，照旧走代理路由。
    Plain,
    Hit(Box<StackTarget>),
    /// 带保留前缀但解不出来：报错，不回落到默认路由。
    Miss(StackMiss),
}

/// 这个应用在 Stack 模式（代理模式且 Stack 模式开着）。
pub fn in_stack_mode(state: &super::state::LiveState, app: &str) -> bool {
    state
        .apps
        .get(app)
        .is_some_and(|entry| entry.mode == Some(Mode::Proxy) && entry.stack.enabled)
}

/// 解析请求里的模型 id。不带保留前缀时不读任何状态。对应上游 `resolve`。
pub fn resolve(
    registry: &dyn ProviderRegistry,
    state: &super::state::LiveState,
    app: AppType,
    model: &str,
) -> Resolved {
    let (key, model_part, one_m) = match decode(app, model) {
        Decoded::Plain => return Resolved::Plain,
        Decoded::Malformed => return Resolved::Miss(StackMiss::Unknown),
        Decoded::Code(code) => return resolve_desktop(registry, state, app, model, code),
        Decoded::Stack { key, model, one_m } => (key, model, one_m),
    };
    if !in_stack_mode(state, app.as_str()) {
        return Resolved::Miss(StackMiss::StackOff);
    }
    let stack = state
        .apps
        .get(app.as_str())
        .map(|entry| entry.stack.clone())
        .unwrap_or_default();
    let Some(provider_id) = stack.keys.get(key) else {
        return Resolved::Miss(StackMiss::Unknown);
    };
    let Some(provider) = registry.get(app, provider_id) else {
        return Resolved::Miss(StackMiss::Deleted);
    };
    if !stack.is_member(provider_id) {
        return Resolved::Miss(StackMiss::Removed);
    }
    if app == AppType::Agy {
        if !agy_can_route(&provider) {
            return Resolved::Miss(StackMiss::CannotRoute);
        }
        let route = state
            .apps
            .get(app.as_str())
            .and_then(|entry| entry.proxy_route.clone());
        let protocol = row_wire_protocol(&provider.settings_config);
        if route_protocol(registry, app, route.as_deref()).is_some_and(|route| route != protocol) {
            return Resolved::Miss(StackMiss::WireProtocol);
        }
    }
    let upstream_model = match app {
        AppType::Claude => claude_models(key, &provider)
            .into_iter()
            .find(|published| {
                strip_one_m_suffix_for_upstream(&published.upstream).trim() == model_part
            })
            .map(|published| published.upstream),
        _ => None,
    }
    .unwrap_or_else(|| {
        if one_m {
            format!("{model_part}{ONE_M_MARKER}")
        } else {
            model_part.to_string()
        }
    });
    Resolved::Hit(Box::new(StackTarget {
        provider,
        upstream_model,
        original_model: model.to_string(),
    }))
}

/// Claude Desktop 的数字 id：先按名单顺序在发布出去的成员里找，再找路由那家；找不到再看
/// 登记簿里已移除的那些，区分「已移除」和「不存在」。对应上游 `resolve_desktop`。
fn resolve_desktop(
    registry: &dyn ProviderRegistry,
    state: &super::state::LiveState,
    app: AppType,
    model: &str,
    code: &str,
) -> Resolved {
    if !in_stack_mode(state, app.as_str()) {
        return Resolved::Miss(StackMiss::StackOff);
    }
    let stack = state
        .apps
        .get(app.as_str())
        .map(|entry| entry.stack.clone())
        .unwrap_or_default();
    let route = state
        .apps
        .get(app.as_str())
        .and_then(|entry| entry.proxy_route.clone());
    let id = format!("{DESKTOP_PREFIX}{code}");
    let members = members(registry, app, &stack, route.as_deref());
    let published = members.iter().filter(|member| !member.route);
    let route_members = members.iter().filter(|member| member.route);
    for member in published.chain(route_members) {
        if let Some(found) = desktop_models(&member.key, &member.provider)
            .into_iter()
            .find(|published| published.id == id)
        {
            return Resolved::Hit(Box::new(StackTarget {
                provider: member.provider.clone(),
                upstream_model: found.upstream,
                original_model: model.to_string(),
            }));
        }
    }
    for (key, provider_id) in &stack.keys {
        let Some(Ok(provider)) = registry.get(app, provider_id).map(Ok::<Provider, ()>) else {
            continue;
        };
        let hit = desktop_models(key, &provider)
            .iter()
            .any(|published| published.id == id);
        if hit && !stack.is_member(provider_id) {
            return Resolved::Miss(StackMiss::Removed);
        }
    }
    Resolved::Miss(StackMiss::Unknown)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::model::{
        AppType, CLAUDE_DEFAULT_WINDOW, DesktopModelRoute, Provider, ProviderMeta,
    };
    use super::super::state::{LiveState, Mode, StackRoleBindings, StackRoleTarget, StackState};
    use serde_json::{json, Value};
    use std::collections::HashMap;

    fn provider(id: &str, name: &str, icon: Option<&str>, env: Value) -> Provider {
        Provider {
            id: id.into(),
            name: name.into(),
            icon: icon.map(str::to_string),
            category: None,
            settings_config: json!({ "env": env }),
            meta: None,
        }
    }

    fn listed_provider(id: &str, name: &str, env: Value, models: Value) -> Provider {
        let mut provider = Provider::new(id, name, json!({ "env": env }));
        provider.meta = Some(ProviderMeta {
            stack_models: serde_json::from_value(models).ok(),
            desktop_routes: Vec::new(),
        });
        provider
    }

    #[test]
    fn keys_come_from_the_icon_then_the_name() {
        let mut stack = StackState::default();
        let kimi = provider("a", "Kimi For Coding", Some("kimi"), json!({}));
        let named = provider("b", "My Relay 2.0!", None, json!({}));
        let chinese = provider("c1b2c3d4-e5f6", "智谱", None, json!({}));
        let blank_icon = provider("d", "DeepSeek", Some("  "), json!({}));
        let custom_icon = provider(
            "e",
            "Acme",
            Some("data:image/png;base64,iVBORw0KGgo="),
            json!({}),
        );
        assert_eq!(allocate_key(&mut stack, &kimi), "kimi");
        assert_eq!(allocate_key(&mut stack, &named), "my-relay-2-0");
        assert_eq!(allocate_key(&mut stack, &chinese), "pc1b2c3");
        assert_eq!(allocate_key(&mut stack, &blank_icon), "deepseek");
        assert_eq!(allocate_key(&mut stack, &custom_icon), "acme");
    }

    #[test]
    fn a_key_stays_with_its_provider_forever() {
        let mut stack = StackState::default();
        let a = provider("a", "Kimi", Some("kimi"), json!({}));
        let b = provider("b", "Kimi Coding Plan", Some("kimi"), json!({}));
        assert_eq!(allocate_key(&mut stack, &a), "kimi");
        stack.members.push("a".to_string());
        stack.members.clear();
        assert_eq!(allocate_key(&mut stack, &b), "kimi-2");
        assert_eq!(allocate_key(&mut stack, &a), "kimi");
        assert_eq!(stack.keys.len(), 2);
    }

    #[test]
    fn claude_ids_round_trip() {
        let claude = AppType::Claude;
        for (model, one_m) in [
            ("kimi-k3", false),
            ("glm-5.2", true),
            ("vendor/model", false),
            ("model--with--dashes", true),
        ] {
            let id = encode(claude, "kimi", model, one_m);
            assert_eq!(
                decode(claude, &id),
                Decoded::Stack { key: "kimi", model, one_m },
                "{id}"
            );
        }
        assert_eq!(
            decode(claude, "ccs-claude-k--m[1m]"),
            Decoded::Stack { key: "k", model: "m", one_m: true }
        );
    }

    #[test]
    fn codex_ids_round_trip() {
        let codex = AppType::Codex;
        let id = encode(codex, "deepseek", "deepseek/deepseek-v4-pro", false);
        assert_eq!(id, "ccs-deepseek/deepseek/deepseek-v4-pro");
        assert_eq!(
            decode(codex, &id),
            Decoded::Stack { key: "deepseek", model: "deepseek/deepseek-v4-pro", one_m: false }
        );
    }

    #[test]
    fn agy_ids_round_trip_and_keep_effort_marker() {
        let agy = AppType::Agy;
        let id = encode(agy, "rc", "gemini-3.5-flash@effort-high", false);
        assert_eq!(id, "ccs-rc--gemini-3.5-flash@effort-high");
        assert_eq!(
            decode(agy, &id),
            Decoded::Stack { key: "rc", model: "gemini-3.5-flash@effort-high", one_m: false }
        );
    }

    #[test]
    fn plain_ids_and_other_apps_are_not_decoded() {
        let (claude, codex) = (AppType::Claude, AppType::Codex);
        assert_eq!(decode(claude, "claude-sonnet-5"), Decoded::Plain);
        assert_eq!(decode(claude, "kimi-k3"), Decoded::Plain);
        assert_eq!(decode(codex, "deepseek/deepseek-v4-pro"), Decoded::Plain);
        assert_eq!(decode(codex, "ccs-without-separator"), Decoded::Plain);
        assert_eq!(decode(AppType::ClaudeDesktop, "ccs-claude-k--m"), Decoded::Plain);
        assert_eq!(decode(AppType::GrokBuild, "ccs-k/m"), Decoded::Plain);
        for plain in ["gemini-3.5-flash", "ccs-rc/gemini", "ccs-plain", "gemini--x"] {
            assert_eq!(decode(AppType::Agy, plain), Decoded::Plain, "{plain}");
        }
    }

    #[test]
    fn reserved_ids_that_do_not_split_are_malformed() {
        let (claude, codex) = (AppType::Claude, AppType::Codex);
        assert_eq!(decode(claude, "ccs-claude-kimi"), Decoded::Malformed);
        assert_eq!(decode(claude, "ccs-claude---m"), Decoded::Malformed);
        assert_eq!(decode(claude, "ccs-claude-k--"), Decoded::Malformed);
        assert_eq!(decode(codex, "ccs-/m"), Decoded::Malformed);
        assert_eq!(decode(codex, "ccs-k/"), Decoded::Malformed);
        assert_eq!(decode(AppType::Agy, "ccs---m"), Decoded::Malformed);
    }

    #[test]
    fn desktop_encode_is_six_digit_code_and_stable() {
        let id = encode(AppType::ClaudeDesktop, "kimi", "kimi-k3", true);
        assert_eq!(id, encode(AppType::ClaudeDesktop, "kimi", "kimi-k3", false));
        assert_ne!(id, encode(AppType::ClaudeDesktop, "kimi", "kimi-k3-turbo", false));
        assert_ne!(id, encode(AppType::ClaudeDesktop, "kimi-2", "kimi-k3", false));
        assert_eq!(id, "claude-fable-ccs-473908");
        for key in ["kimi", "zhipu", "deepseek", "seed"] {
            for model in ["kimi-k3", "glm-5.2", "deepseek-v4-pro"] {
                let id = encode(AppType::ClaudeDesktop, key, model, false);
                let digits = id.strip_prefix("claude-fable-ccs-").unwrap();
                assert_eq!(digits.len(), 6, "{id}");
                assert!(digits.bytes().all(|b| b.is_ascii_digit()), "{id}");
                assert_eq!(decode(AppType::ClaudeDesktop, &id), Decoded::Code(digits));
            }
        }
    }

    #[test]
    fn desktop_decode_takes_1m_row_and_rejects_non_six_digits() {
        let app = AppType::ClaudeDesktop;
        assert_eq!(decode(app, "claude-fable-ccs-012345[1m]"), Decoded::Code("012345"));
        assert_eq!(decode(app, "claude-fable-ccs-1234"), Decoded::Malformed);
        assert_eq!(decode(app, "claude-fable-ccs-12345678"), Decoded::Malformed);
        assert_eq!(decode(app, "claude-fable-ccs-12345a"), Decoded::Malformed);
        assert_eq!(decode(app, "claude-sonnet-5"), Decoded::Plain);
        assert_eq!(decode(app, "claude-fable-5"), Decoded::Plain);
        assert_eq!(decode(AppType::Claude, "claude-fable-ccs-123456"), Decoded::Plain);
    }

    #[test]
    fn claude_rows_publish_each_model_once() {
        let row = provider(
            "p",
            "Zhipu",
            None,
            json!({
                "ANTHROPIC_MODEL": "glm-5.2",
                "ANTHROPIC_DEFAULT_OPUS_MODEL": "glm-5.2[1M]",
                "ANTHROPIC_DEFAULT_OPUS_MODEL_NAME": "GLM 5.2",
                "ANTHROPIC_DEFAULT_SONNET_MODEL": "glm-5.2",
                "ANTHROPIC_DEFAULT_HAIKU_MODEL": "glm-4.7-air",
                "CLAUDE_CODE_MAX_CONTEXT_TOKENS": "128000"
            }),
        );
        let models = claude_models("zhipu", &row);
        assert_eq!(
            models,
            vec![
                StackModel {
                    id: "ccs-claude-zhipu--glm-5.2[1m]".to_string(),
                    upstream: "glm-5.2[1M]".to_string(),
                    name: "GLM 5.2".to_string(),
                    display_name: "GLM 5.2（Zhipu）".to_string(),
                    description: "Zhipu · glm-5.2 · 1M".to_string(),
                    one_m: true,
                    window: 128_000,
                },
                StackModel {
                    id: "ccs-claude-zhipu--glm-4.7-air".to_string(),
                    upstream: "glm-4.7-air".to_string(),
                    name: "glm-4.7-air".to_string(),
                    display_name: "glm-4.7-air（Zhipu）".to_string(),
                    description: "Zhipu · glm-4.7-air · 128K".to_string(),
                    one_m: false,
                    window: 128_000,
                },
            ]
        );
        let bare = provider("q", "Bare", None, json!({ "ANTHROPIC_AUTH_TOKEN": "sk" }));
        assert!(claude_models("bare", &bare).is_empty());
        let default_window = provider("r", "R", None, json!({ "ANTHROPIC_MODEL": "m" }));
        assert_eq!(
            claude_models("r", &default_window)[0].window,
            CLAUDE_DEFAULT_WINDOW
        );
    }

    #[test]
    fn description_names_upstream_model_and_window() {
        assert_eq!(model_description("kimi-k3", 256_000), "kimi-k3 · 256K");
        assert_eq!(model_description("kimi-k3", 262_144), "kimi-k3 · 262K");
        assert_eq!(model_description("glm-5.2", 1_000_000), "glm-5.2 · 1M");
        assert_eq!(model_description("glm-5.2", 1_050_000), "glm-5.2 · 1050K");
        assert_eq!(model_description("m", 0), "m");
        assert_eq!(
            provider_model_description("Kimi", "kimi-k3", 256_000),
            "Kimi · kimi-k3 · 256K"
        );
        assert_eq!(provider_model_description(" ", "m", 0), "m");
    }

    #[test]
    fn emptied_list_publishes_nothing_and_unset_follows_mapping() {
        let mapped_env = json!({ "ANTHROPIC_MODEL": "kimi-k3" });
        let emptied = listed_provider("p", "Kimi", mapped_env.clone(), json!([]));
        assert!(claude_models("kimi", &emptied).is_empty());
        let unset = listed_provider("p", "Kimi", mapped_env, Value::Null);
        assert_eq!(unset.meta.as_ref().unwrap().stack_models, None);
        let ids: Vec<String> = claude_models("kimi", &unset)
            .into_iter()
            .map(|model| model.id)
            .collect();
        assert_eq!(ids, vec!["ccs-claude-kimi--kimi-k3"]);
    }

    #[test]
    fn stack_model_list_replaces_the_mapping() {
        let row = listed_provider(
            "p",
            "Kimi",
            json!({
                "ANTHROPIC_MODEL": "kimi-k3",
                "ANTHROPIC_DEFAULT_HAIKU_MODEL": "kimi-k3-turbo",
                "CLAUDE_CODE_MAX_CONTEXT_TOKENS": "256000"
            }),
            json!([
                { "model": " kimi-k3 ", "displayName": "Kimi K3" },
                { "model": "kimi-k3-thinking", "displayName": " ", "oneM": true },
                { "model": "  " },
                { "model": "kimi-k3[1m]", "displayName": "ignored" }
            ]),
        );
        let summary: Vec<(String, String, String, bool, u64)> = claude_models("kimi", &row)
            .into_iter()
            .map(|model| {
                (model.id, model.upstream, model.display_name, model.one_m, model.window)
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                (
                    "ccs-claude-kimi--kimi-k3[1m]".to_string(),
                    "kimi-k3[1m]".to_string(),
                    "Kimi K3（Kimi）".to_string(),
                    true,
                    256_000,
                ),
                (
                    "ccs-claude-kimi--kimi-k3-thinking[1m]".to_string(),
                    "kimi-k3-thinking[1m]".to_string(),
                    "kimi-k3-thinking（Kimi）".to_string(),
                    true,
                    256_000,
                ),
            ]
        );
    }

    #[test]
    fn codex_model_ids_use_catalog_and_dedupe() {
        let mut settings = json!({
            "config": "model = \"deepseek-v4-flash\"\n",
            "modelCatalog": { "models": [
                { "model": "deepseek-v4-pro" },
                { "model": "deepseek-v4-pro" },
                { "model": "deepseek-v4-mini" }
            ]}
        });
        let provider = Provider::new("ds", "DeepSeek", settings.clone());
        let ids = codex_model_ids("deepseek", &provider);
        assert_eq!(
            ids,
            vec![
                "ccs-deepseek/deepseek-v4-pro",
                "ccs-deepseek/deepseek-v4-mini"
            ]
        );
        // 没有目录时回落到顶层 model。
        settings = json!({ "config": "model = \"gpt-fallback\"\n" });
        let fallback = Provider::new("fb", "Fallback", settings);
        assert_eq!(codex_model_ids("fb", &fallback), vec!["ccs-fb/gpt-fallback"]);
    }

    #[test]
    fn codex_top_level_model_parses_quoted_and_bare() {
        assert_eq!(codex_top_level_model("model = \"gpt-4o\""), Some("gpt-4o".to_string()));
        assert_eq!(codex_top_level_model("model = 'gpt-4o'"), Some("gpt-4o".to_string()));
        assert_eq!(codex_top_level_model("other = 1"), None);
        assert_eq!(codex_top_level_model("model = \"\""), None);
    }

    #[test]
    fn row_wire_protocol_defaults_to_genai() {
        assert_eq!(row_wire_protocol(&json!({})), "genai");
        assert_eq!(row_wire_protocol(&json!({ "gateway": { "wireProtocol": "openai" } })), "openai");
        assert_eq!(row_wire_protocol(&json!({ "gateway": {} })), "genai");
    }

    #[test]
    fn agy_can_route_rejects_official_ca_and_keyless() {
        let mut ok = Provider::new("ok", "Ok", json!({
            "env": { "GEMINI_API_KEY": "fixture" },
            "gateway": { "wireProtocol": "genai", "models": ["m"] }
        }));
        assert!(agy_can_route(&ok));
        ok.category = Some("official".to_string());
        assert!(!agy_can_route(&ok));

        let ca = Provider::new("ca", "CA", json!({
            "env": { "GEMINI_API_KEY": "fixture" },
            "gateway": { "caCertPath": "/fixture/ca.pem" }
        }));
        assert!(!agy_can_route(&ca));
        let no_key = Provider::new("nk", "NoKey", json!({ "env": {}, "gateway": {} }));
        assert!(!agy_can_route(&no_key));
    }

    #[test]
    fn agy_unpublished_reason_classifies_cases() {
        let route = provider("route", "Route", None, json!({ "env": {} }));
        let _ = &route;
        let genai = Provider::new("rc", "RC", json!({
            "env": { "GEMINI_API_KEY": "k" },
            "gateway": { "wireProtocol": "genai", "models": ["gemini-3.5-flash"] }
        }));
        assert_eq!(
            agy_unpublished_reason(&genai, Some("genai")),
            None
        );
        let openai = Provider::new("ds", "DS", json!({
            "env": { "GEMINI_API_KEY": "k" },
            "gateway": { "wireProtocol": "openai", "models": ["deepseek-flash"] }
        }));
        assert_eq!(
            agy_unpublished_reason(&openai, Some("genai")),
            Some(agy_unpublished::WIRE_PROTOCOL)
        );
        let bare = Provider::new("bare", "Bare", json!({
            "env": { "GEMINI_API_KEY": "k" },
            "gateway": { "wireProtocol": "genai", "models": [] }
        }));
        assert_eq!(
            agy_unpublished_reason(&bare, Some("genai")),
            Some(agy_unpublished::NO_MODELS)
        );
        let keyless = Provider::new("k", "K", json!({
            "env": {}, "gateway": { "models": ["m"] }
        }));
        assert_eq!(
            agy_unpublished_reason(&keyless, None),
            Some(agy_unpublished::CANNOT_ROUTE)
        );
    }

    #[test]
    fn agy_models_encode_prefix_and_effort_variant() {
        let mut options = serde_json::Map::new();
        options.insert(
            "gemini-3.5-flash".to_string(),
            json!({ "displayName": "gemini-3.5-flash name", "maxTokens": 128000, "effortVariants": ["high"] }),
        );
        let provider = Provider::new("rc", "RC", json!({
            "env": { "GEMINI_API_KEY": "k" },
            "gateway": { "wireProtocol": "genai", "models": ["gemini-3.5-flash"], "modelOptions": options }
        }));
        let entries = agy_models("rc", &provider, Some("genai"));
        let ids: Vec<&str> = entries.iter().filter_map(|e| e["modelId"].as_str()).collect();
        assert_eq!(ids, vec!["ccs-rc--gemini-3.5-flash@effort-high"]);
        assert_eq!(entries[0]["displayName"], "gemini-3.5-flash name（RC） (High)");
        assert_eq!(entries[0]["maxTokens"], json!(128000));
    }

    #[test]
    fn desktop_models_dedupe_and_label_with_provider_name() {
        let mut meta = ProviderMeta::default();
        meta.desktop_routes = vec![
            DesktopModelRoute { model: "kimi-k3".into(), label_override: Some("Kimi K3".into()), supports_1m: Some(true) },
            DesktopModelRoute { model: "kimi-k3".into(), label_override: None, supports_1m: None },
            DesktopModelRoute { model: "kimi-k3-turbo".into(), label_override: None, supports_1m: Some(false) },
        ];
        let provider = Provider {
            id: "kimi".into(),
            name: "Kimi".into(),
            icon: None,
            category: None,
            settings_config: json!({ "env": {} }),
            meta: Some(meta),
        };
        let models = desktop_models("kimi", &provider);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].upstream, "kimi-k3");
        assert!(models[0].supports_1m);
        assert_eq!(models[0].label, "Kimi / Kimi K3");
        assert_eq!(models[1].label, "Kimi / kimi-k3-turbo");
    }

    #[test]
    fn split_effort_label_strips_known_suffix() {
        assert_eq!(split_effort_label("Gemini 4 Argon (Medium)"), ("Gemini 4 Argon", " (Medium)"));
        assert_eq!(split_effort_label("Model (High)"), ("Model", " (High)"));
        assert_eq!(split_effort_label("Model (XHigh)"), ("Model", " (XHigh)"));
        assert_eq!(split_effort_label("Model (Max)"), ("Model", " (Max)"));
        assert_eq!(split_effort_label("Model (Custom)"), ("Model (Custom)", ""));
        assert_eq!(split_effort_label("Model"), ("Model", ""));
    }

    #[test]
    fn role_target_maps_each_tier() {
        let mut bindings = StackRoleBindings::default();
        let target = StackRoleTarget { provider_id: "p".into(), model_id: "m".into() };
        bindings.haiku = Some(target.clone());
        bindings.opus = Some(target.clone());
        assert_eq!(role_target(&bindings, "haiku"), Some(&target));
        assert_eq!(role_target(&bindings, "opus"), Some(&target));
        assert_eq!(role_target(&bindings, "sonnet"), None);
        assert_eq!(role_target(&bindings, "fable"), None);
        assert_eq!(role_target(&bindings, "nope"), None);
    }

    #[test]
    fn claude_role_candidate_matches_bare_model_without_1m() {
        let provider = provider("p", "P", None, json!({ "ANTHROPIC_MODEL": "glm-5.2[1M]" }));
        let member = Member {
            provider: provider.clone(),
            key: "p".into(),
            route: false,
            model_ids: Vec::new(),
            unpublished: None,
        };
        let target = StackRoleTarget {
            provider_id: "p".into(),
            model_id: "ccs-claude-p--glm-5.2[1m]".into(),
        };
        let found = claude_role_candidate(&[member], &target).unwrap();
        assert_eq!(found.upstream, "glm-5.2[1M]");
    }

    #[test]
    fn display_name_combines_model_and_provider() {
        assert_eq!(display_name("kimi-k3", "Kimi"), "kimi-k3（Kimi）");
        assert_eq!(display_name("m", ""), "m（）");
    }

    #[test]
    fn in_stack_mode_requires_proxy_and_enabled_stack() {
        let mut state = LiveState::default();
        assert!(!in_stack_mode(&state, "claude"));
        state.apps.insert(
            "claude".into(),
            super::super::state::AppLiveState {
                mode: Some(Mode::Proxy),
                stack: StackState { enabled: true, ..Default::default() },
                ..Default::default()
            },
        );
        assert!(in_stack_mode(&state, "claude"));
        state.apps.get_mut("claude").unwrap().stack.enabled = false;
        assert!(!in_stack_mode(&state, "claude"));
        state.apps.get_mut("claude").unwrap().mode = Some(Mode::Direct);
        assert!(!in_stack_mode(&state, "claude"));
    }

    #[test]
    fn route_protocol_is_only_agy() {
        struct Registry;
        impl ProviderRegistry for Registry {
            fn get(&self, _app: AppType, _id: &str) -> Option<Provider> { None }
        }
        assert_eq!(route_protocol(&Registry, AppType::Claude, Some("a")), None);
        assert_eq!(route_protocol(&Registry, AppType::Agy, None), None);
    }

    #[test]
    fn member_is_published_by_route_or_model_ids() {
        let route = Member {
            provider: provider("r", "R", None, json!({})),
            key: "r".into(),
            route: true,
            model_ids: Vec::new(),
            unpublished: None,
        };
        let member = Member {
            provider: provider("m", "M", None, json!({})),
            key: "m".into(),
            route: false,
            model_ids: vec!["ccs-m/model".into()],
            unpublished: None,
        };
        let empty_member = Member {
            provider: provider("e", "E", None, json!({})),
            key: "e".into(),
            route: false,
            model_ids: Vec::new(),
            unpublished: None,
        };
        assert!(is_published(&route));
        assert!(is_published(&member));
        assert!(!is_published(&empty_member));
    }

    #[test]
    fn resolve_plain_does_not_touch_state() {
        struct Registry;
        impl ProviderRegistry for Registry {
            fn get(&self, _app: AppType, _id: &str) -> Option<Provider> { None }
        }
        let state = LiveState::default();
        for (app, model) in [
            (AppType::Claude, "claude-sonnet-5"),
            (AppType::Claude, "kimi-k3"),
            (AppType::Codex, "deepseek/deepseek-v4-pro"),
            (AppType::ClaudeDesktop, "ccs-claude-kimi--kimi-k3"),
        ] {
            assert!(matches!(resolve(&Registry, &state, app, model), Resolved::Plain), "{model}");
        }
    }

    #[test]
    fn resolve_malformed_is_unknown() {
        struct Registry;
        impl ProviderRegistry for Registry {
            fn get(&self, _app: AppType, _id: &str) -> Option<Provider> { None }
        }
        let state = LiveState::default();
        let resolved = resolve(&Registry, &state, AppType::Claude, "ccs-claude-kimi");
        assert!(matches!(resolved, Resolved::Miss(StackMiss::Unknown)));
    }

    #[test]
    fn tier_aliases_and_model_keys_are_stable() {
        assert_eq!(Tier::Haiku.alias(), "haiku");
        assert_eq!(Tier::Sonnet.model_key(), "ANTHROPIC_DEFAULT_SONNET_MODEL");
        assert_eq!(Tier::Opus.name_key(), "ANTHROPIC_DEFAULT_OPUS_MODEL_NAME");
        assert_eq!(Tier::Fable.alias(), "fable");
        assert_eq!(CLAUDE_ROLES, ["haiku", "sonnet", "opus", "fable"]);
    }

    #[test]
    fn stack_members_keep_member_order() {
        struct Registry(HashMap<String, Provider>);
        impl ProviderRegistry for Registry {
            fn get(&self, _app: AppType, id: &str) -> Option<Provider> { self.0.get(id).cloned() }
        }
        let mut map = HashMap::new();
        map.insert("a".into(), provider("a", "A", Some("a"), json!({})));
        map.insert("b".into(), provider("b", "B", Some("b"), json!({})));
        let mut stack = StackState::default();
        stack.enabled = true;
        stack.members = vec!["b".into(), "a".into()];
        stack.keys.insert("b".into(), "b".into());
        stack.keys.insert("a".into(), "a".into());
        let members = members(&Registry(map), AppType::Claude, &stack, Some("b"));
        let ids: Vec<&str> = members.iter().map(|m| m.provider.id.as_str()).collect();
        assert_eq!(ids, vec!["b", "a"]);
        assert!(members[0].route);
        assert!(!members[1].route);
    }

    #[test]
    fn unpublished_members_are_filtered_from_published() {
        struct Registry(HashMap<String, Provider>);
        impl ProviderRegistry for Registry {
            fn get(&self, _app: AppType, id: &str) -> Option<Provider> { self.0.get(id).cloned() }
        }
        let mut map = HashMap::new();
        map.insert("a".into(), provider("a", "A", None, json!({ "ANTHROPIC_MODEL": "m" })));
        let mut stack = StackState::default();
        stack.enabled = true;
        stack.members = vec!["a".into()];
        stack.keys.insert("a".into(), "a".into());
        let published = published_members(&Registry(map.clone()), AppType::Claude, &stack, None);
        assert_eq!(published.len(), 1);
        let off = StackState::default();
        assert!(published_members(&Registry(map), AppType::Claude, &off, None).is_empty());
    }

    #[test]
    fn claude_models_empty_env_publishes_nothing() {
        let p = Provider::new("x", "X", json!({ "env": {} }));
        assert!(claude_models("x", &p).is_empty());
    }

    #[test]
    fn codex_model_ids_handle_catalog_object_entries() {
        let p = Provider::new("ds", "DS", json!({
            "modelCatalog": { "models": [
                { "modelId": "deepseek-v4-pro" },
                { "modelId": "deepseek-v4-pro" },
                { "modelId": "deepseek-v4-mini" }
            ]}
        }));
        assert_eq!(
            codex_model_ids("ds", &p),
            vec!["ccs-ds/deepseek-v4-pro", "ccs-ds/deepseek-v4-mini"]
        );
    }

    #[test]
    fn agy_published_skips_the_route_member() {
        let route_provider = Provider::new("packy", "Packy", json!({
            "env": { "GEMINI_API_KEY": "k" },
            "gateway": { "wireProtocol": "genai", "models": ["gemini-4-argon"] }
        }));
        let member_provider = Provider::new("rc", "RC", json!({
            "env": { "GEMINI_API_KEY": "k" },
            "gateway": { "wireProtocol": "genai", "models": ["gemini-3.5-flash"] }
        }));
        let members = vec![
            Member { provider: route_provider, key: "packy".into(), route: true, model_ids: vec![], unpublished: None },
            Member { provider: member_provider, key: "rc".into(), route: false, model_ids: vec![], unpublished: None },
        ];
        let published = agy_published(&members, Some("genai"));
        let ids: Vec<&str> = published.iter().filter_map(|e| e["modelId"].as_str()).collect();
        assert_eq!(ids, vec!["ccs-rc--gemini-3.5-flash"]);
    }

    #[test]
    fn provider_model_description_trims_blank_provider_name() {
        assert_eq!(provider_model_description("", "m", 0), "m");
        assert_eq!(provider_model_description("  ", "m", 256_000), "m · 256K");
    }

    #[test]
    fn role_target_returns_none_for_unbound_role() {
        let bindings = StackRoleBindings::default();
        assert_eq!(role_target(&bindings, "opus"), None);
    }

    #[test]
    fn desktop_published_dedupes_and_marks_1m() {
        let mut meta = ProviderMeta::default();
        meta.desktop_routes = vec![
            DesktopModelRoute { model: "k3".into(), label_override: None, supports_1m: Some(true) },
            DesktopModelRoute { model: "k3".into(), label_override: None, supports_1m: None },
        ];
        let provider = Provider {
            id: "k".into(),
            name: "K".into(),
            icon: None,
            category: None,
            settings_config: json!({}),
            meta: Some(meta),
        };
        let members = vec![Member {
            provider,
            key: "k".into(),
            route: false,
            model_ids: vec![],
            unpublished: None,
        }];
        let published = desktop_published(&members);
        assert_eq!(published.len(), 1);
        assert!(published[0].supports_1m);
    }
}
