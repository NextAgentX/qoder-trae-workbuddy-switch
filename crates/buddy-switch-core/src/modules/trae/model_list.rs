//! Trae 客户端**模型清单**（issue #4）：读客户端 `state.vscdb` 里**上游下发**的清单。
//!
//! ## 为什么读客户端缓存，而不是自己请求上游
//!
//! Trae 的模型清单由**服务端下发**：客户端 `ModelService` 通过 native RPC
//! （`method = "model_list_by_function"`）拉取，再落盘到 `state.vscdb` 的
//! `<uid><分隔符>AI.agent.model.model_list_map`。上游**没有**「外部凭 token 就能列模型」
//! 的简单 HTTP 端点 —— 那条路要复刻 native 的 `wrapRequestWithCredential`
//! （service 名 / method 名 / 凭据包装 / 可能的签名），成本与不确定性都高一个量级。
//!
//! 因此本模块复用客户端**已经完成**的刷新结果：
//!
//! - 零网络、零鉴权、零逆向；
//! - 新鲜度 = 客户端最后一次刷新（启动 / 权益变化 / 清单卡片上的「重试」）。
//!
//! ## 键名形状：**不解析分隔符**
//!
//! 键是 `<uid><分隔符>AI.agent.model.model_list_map`，而分隔符**按产品线不同**
//! （本机实测：Trae Work = `:`、TraeCode CN = `_`）。本模块一律用
//! `LIKE '%<后缀>'` 匹配、**不硬编码分隔符** —— 这样未实测的国际版变体同样成立，
//! 也不会因为猜错分隔符而**静默**读不到（读不到会被误判成「客户端没拉过清单」）。
//!
//! ## 目录与 uid **同源**
//!
//! 目录走 [`icube::login_state_dir_for`]、uid 走 [`profile::client_login_uid_for`]，
//! 二者都落在「客户端此刻真正在用的那个 userData 目录」上。读不到登录态目录时再按
//! 活跃度补试其余候选目录（**只读**，不建目录）。
//!
//! ## 逐字段容错
//!
//! 上游字段会随版本增删，且**任何脏值都可能让前端整棵树卸载**（本仓踩过：展示字段
//! 未归一时 React 白屏）。故本模块不用 `#[derive(Deserialize)]` 严格解析，而是一个
//! 字段一个字段地取，取不到就回落成 `null` / 空串 / `false`。

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use super::variant::TraeVariant;
use crate::modules::config::now_ms;

/// 客户端 storage 里模型清单的键后缀（客户端 `ModelService` 的 storage key 常量）。
pub const MODEL_LIST_KEY_SUFFIX: &str = "AI.agent.model.model_list_map";

/// 读库时的等待窗口（客户端可能正在写同一个库，见 [`read_key_from_db`]）。
const BUSY_TIMEOUT_MS: u64 = 1_000;

/// 读到了客户端缓存。
pub const SOURCE_CLIENT_CACHE: &str = "client-cache";
/// 没读到（未启动过 / 未登录 / 还没拉过清单）。
pub const SOURCE_MISSING: &str = "missing";

/// 单个模型条目。
///
/// 只保留界面需要、且能**逐字段容错**的字段；`name` 之外的字段一律有回落值。
///
/// 序列化成 camelCase —— 与 Trae 分区既有的前端类型（`TraeEnvStatus` 等）同风格，
/// 前端不需要为这一处单独做字段名转换。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientModel {
    /// 模型标识（上游 `name`，如 `deepseek-v4.1-flash`）。空名条目会被丢弃。
    pub name: String,
    /// 展示名（上游 `display_name`）；取不到时回落 `name`。
    pub display_name: String,
    /// `reasoning_model` / `chat_model` …；取不到为 `""`。
    pub model_type: String,
    pub multimodal: bool,
    pub is_default: bool,
    /// 是否 TRAE 官方内置（`is_preset`）。
    pub is_preset: bool,
    pub is_new: bool,
    pub is_beta: bool,
    /// 是否**第三方 / 自定义路由**条目（上游 `provider` 非空，或 `custom_model_id` 有值）。
    ///
    /// 网关发给上游的是 `config_name` / `model_name` 这套字段，对这类条目**无效**：
    /// 本机实测 `openrouter//stealth/ox-alpha`（`provider = "openrouter"`，
    /// `custom_model_id = "2445846658"`）在 `solo_work_lite` 下被上游
    /// `4001 param is invalid` 拒（见 `buddy-switch-gateway` 的 `probe_work_list_names`）。
    ///
    /// ⇒ 网关侧 [`buddy_switch_gateway::trae::payload`] 的对外清单会**过滤掉**它们；
    /// 界面按「在不在对外清单里」逐个打「网关不提供」标记，两处口径一致。
    pub is_bypass: bool,
    /// 默认上下文窗口（`context_window_size.default`），取不到为 `None`。
    pub context_window: Option<i64>,
    /// 上限上下文窗口（`context_window_size.max`），取不到为 `None`。
    ///
    /// 上游给 Max Mode 声明的上限（如 `1000000`）；实测客户端缓存里**常为 `null`**，
    /// 因此消费方（Trae 网关的 `/v1/models`）必须有兜底，不能只依赖本字段。
    pub context_window_max: Option<i64>,
    /// 单次回复上限（`prompt_max_tokens`），取不到为 `None`。
    ///
    /// ⚠️ 名字容易误读：它**不是**「输入提示词上限」，而是上游给该条目声明的
    /// 回复/预算上限（实测 chat_v3 deepseek = 936000，solo_work_lite = 168000）。
    pub prompt_max_tokens: Option<i64>,
    /// 请求体 `max_tokens` 应取的值（上游 `max_tokens`，如 chat_v3 的 `64000`）。
    ///
    /// ★ issue #154 A02：插件客户端调该模型时会带 `max_tokens`，本仓此前**从不解析、
    /// 也不注入** ⇒ 全部落服务端默认。`None` = 该条目没声明（此时不注入，别猜）。
    pub max_tokens: Option<i64>,
    /// 积分倍率（`features.consumption_rate.data.rate`，如 `0.2` = 基准价的 0.2 倍）。
    ///
    /// ★ issue #65：上游一直下发这个字段，此前解析时被丢弃 ⇒ 界面查「这个模型多少积分」
    /// 只能回客户端看。`None` = 该条目没下发（实测 `assistant` 分组整组都没有）。
    pub credits_rate: Option<f64>,
    /// Active time-window or membership discount from the web billing catalog.
    /// Values are copied from the upstream activity data; `None` means no
    /// discount was declared and must remain distinct from a measured `0`.
    #[serde(default)]
    pub discount_rate: Option<f64>,
    /// Original rate before an active discount; `None` when no discount exists.
    #[serde(default)]
    pub discount_before_rate: Option<f64>,
    /// Human-facing discount percentage supplied by upstream (for example 50).
    #[serde(default)]
    pub discount_percent: Option<f64>,
    /// Upstream activity time windows, kept verbatim for the model table.
    #[serde(default)]
    pub discount_time_windows: Vec<String>,
    #[serde(default)]
    pub discount_time_zone: Option<String>,
    /// Active limited-free campaign. A campaign with rate 0 is a real measured
    /// value and therefore differs from the absence of billing metadata.
    #[serde(default)]
    pub free_campaign: bool,
    #[serde(default)]
    pub free_activity_id: Option<String>,
    /// 支持的思考档位（`reasoning_effort_config.options`，保序照抄上游词表）。
    ///
    /// ★ 空数组有**两种成因**，界面文案必须区分（见 `efforts_supported`）：
    /// - `support_thinking == false`：该模型确实不支持选档；
    /// - 整个 `reasoning_effort_config` 缺失：这条程序位**没下发**档位信息。
    ///
    /// 混为一谈会让 TraeWork 侧（实测 `solo_work_lite` 22 条里只有 1 条带档位）看着像
    /// 「全都不支持思考」，而真相是「这个程序位的清单里没这项能力」。
    pub efforts: Vec<String>,
    /// 默认档位（`reasoning_effort_config.default_level`）；取不到为 `None`。
    pub default_effort: Option<String>,
    /// 上游对「思考档位」的声明状态（见 [`ThinkingSupport`]）。
    ///
    /// ★ 必须与 `efforts` 分开放：`efforts` 为空有**两种**成因（明确不支持 / 根本没下发），
    /// 混为一谈会让 TraeWork 侧（实测 `solo_work_lite` 22 条只有 1 条带档位）看着像
    /// 「全都不支持思考」，而真相是「这条程序位的清单里没这项能力」。
    pub thinking: ThinkingSupport,
    /// 上游的 `config_source`（issue #154 C04，**仅证据采集**）。
    ///
    /// 审计与插件 README 声称 `config_source = 2` 表示「企业 seat 内置模型」，
    /// 但本仓**没有企业账号、也没有真实样本**验证过这个取值语义。
    /// 因此这里只把它**原样解析出来**（`None` = 上游没下发 / 不是数字），
    /// 不做任何过滤决策 —— 判定逻辑等真机证据齐备后再接线（见
    /// `docs/history/trae-plugin-audit-2026-12-07.md` §C04）。
    #[serde(default)]
    pub config_source: Option<i64>,
    /// `context_window_tokens.dev/max` 两档（★ issue #154 B01）。
    ///
    /// chat_v3 等 IDE 条目用的是**对象形态** `context_window_tokens: {dev, max}`
    /// （实测 116k/1M），而 solo 系列用 `context_window_size.default/max`。
    /// 本字段原样留存对象两档；与 [`ClientModel::context_window`] 的取舍见
    /// [`ClientModel::effective_context_window`]。
    #[serde(default)]
    pub context_window_tokens: Option<ContextWindowTokens>,
    /// 上游条目状态（`status`，如 `false` = 不可用）。**只解析、不参与过滤**（本轮不接线）。
    #[serde(default)]
    pub status: Option<bool>,
    /// 上游用途（`usage`，如 `chat_completion`）。**只解析、不参与过滤**。
    #[serde(default)]
    pub usage: Option<String>,
    /// 是否用户自建模型槽（上游 `is_custom_model`）；缺失为 `false`（布尔缺省即 false，
    /// 不是「未知」——「未知」只用于 Option 数值/字符串）。
    #[serde(default)]
    pub is_custom_model: bool,
    /// 第三方/自定义路由提供方（上游 `provider`，如 `openrouter`）；缺失为 `None`。
    /// [`ClientModel::is_bypass`] 已据 `provider` 非空派生，本字段保留原值供展示/后续过滤。
    #[serde(default)]
    pub provider: Option<String>,
    /// 套餐标识原始配置（上游 `display_contact_config`），**原样留存**。
    ///
    /// 套餐 `identity_list` 位于 `access.data.identity_list`（审计 §B01）。本仓无企业账号
    /// 样本、真实取值（Free 0/Pro 1/…）未验证，故只解析不启用；套餐过滤见纯函数
    /// [`filter_by_plan`]（当前**无调用点**，`plan_filter` 开关保持默认关）。
    #[serde(default)]
    pub display_contact_config: Option<Value>,
    /// 上游 `is_invisible_to_user`（`true` = 对用户隐藏 / 不对外提供）。
    #[serde(default)]
    pub is_invisible: bool,
    /// 上游 `config_switch` 显式关闭（`false` / `0` / `"off"` / `"disabled"` / `{"enable":false}`）。
    #[serde(default)]
    pub config_switch_off: bool,
}

/// `context_window_tokens` 的 `dev` / `max` 两档（chat_v3 等 IDE 条目形态）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextWindowTokens {
    /// `__dev` 通道实际可用窗口（保守口径，见网关 `trae::catalog` 的 C05 收口）。
    pub dev: Option<i64>,
    /// Max Mode 声明上限（可能不存在）。
    pub max: Option<i64>,
}

impl ClientModel {
    /// 生效的默认上下文窗口（`dev` 档）。
    ///
    /// ★ issue #154 B01「两者都读到时的取舍规则」：
    /// 1. 优先 `context_window_tokens.dev` —— chat_v3 等新 IDE 形态（审计 §B01 明确
    ///    chat_v3 用 `context_window_tokens` 而非 `context_window_size`）；
    /// 2. 否则回落到 [`ClientModel::context_window`]（`context_window_size.default`，
    ///    兼容 solo 系列）；
    /// 3. 两者都没有 ⇒ `None`（**不许用 0 代替「未知」**）。
    pub fn effective_context_window(&self) -> Option<i64> {
        self.context_window_tokens
            .as_ref()
            .and_then(|tokens| tokens.dev)
            .or(self.context_window)
    }

    /// 生效的上限窗口（`max` 档）：优先 `context_window_tokens.max`，
    /// 否则 [`ClientModel::context_window_max`]（`context_window_size.max`）。
    pub fn effective_context_window_max(&self) -> Option<i64> {
        self.context_window_tokens
            .as_ref()
            .and_then(|tokens| tokens.max)
            .or(self.context_window_max)
    }

    /// 是否企业 seat 内置模型（上游 `config_source == 2`，插件声明、**未在真实企业 seat 验证**）。
    ///
    /// ★ issue #154 C04：本轮**只挂标记**，不据此过滤、也不做企业 console 直连 / 4245 回退
    /// （后者需真机账号抓包，见 `docs/history/trae-plugin-audit-2026-12-07.md` §C04）。
    /// `config_source = 3`（个人自定义槽）同样不在此标记，本轮也不按它过滤。
    pub fn is_enterprise_builtin(&self) -> bool {
        self.config_source == Some(2)
    }

    /// 该条目是否允许暴露到 OpenAI 兼容网关（`/v1/models` 及 UI 可用表）。
    ///
    /// 缺省字段按 fail-open 保留；**明确下线 / 非对话 / 自定义槽位**一律剔除：
    /// - `is_invisible == true`（`is_invisible_to_user`）
    /// - `status == Some(false)`（上游明确下线）
    /// - `config_switch_off == true`（上游配置开关关闭）
    /// - `usage` 非空且不等于 `"chat_completion"`（非对话模型）
    /// - `is_bypass` / `is_custom_model` / `config_source == Some(3)`（自定义 / 第三方路由槽位）
    pub fn is_gateway_servable(&self) -> bool {
        if self.is_invisible || self.config_switch_off || self.is_bypass || self.is_custom_model {
            return false;
        }
        if self.status == Some(false) {
            return false;
        }
        if self.config_source == Some(3) {
            return false;
        }
        if let Some(usage) = self
            .usage
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !usage.eq_ignore_ascii_case("chat_completion") {
                return false;
            }
        }
        true
    }
}

/// 判断上游 `config_switch` 是否**显式关闭**（缺失 / null / 未知形态按 fail-open 返回 `false`）。
pub(crate) fn config_switch_disabled(value: Option<&Value>) -> bool {
    let Some(value) = value else {
        return false;
    };
    match value {
        Value::Null => false,
        Value::Bool(enabled) => !enabled,
        Value::Number(num) => num.as_i64() == Some(0) || num.as_f64() == Some(0.0),
        Value::String(text) => matches!(
            text.trim().to_ascii_lowercase().as_str(),
            "false" | "0" | "off" | "disabled"
        ),
        Value::Object(map) => {
            map.get("enable")
                .or_else(|| map.get("enabled"))
                .and_then(Value::as_bool)
                == Some(false)
        }
        _ => false,
    }
}

/// 过滤分组内的不可服务条目，并丢弃清空后的空分组。
pub(crate) fn filter_servable_groups(groups: Vec<ClientModelGroup>) -> Vec<ClientModelGroup> {
    groups
        .into_iter()
        .filter_map(|mut group| {
            group.models.retain(ClientModel::is_gateway_servable);
            (!group.models.is_empty()).then_some(group)
        })
        .collect()
}

/// 按变体的对话 `function` 优先级链解析**可由网关对外服务的模型**（保序去重）。
///
/// 同名模型若在多个对话分组出现，优先命中优先级最高的分组（保留其上下文窗口、档位、倍率）。
pub fn servable_models_of<'a>(
    groups: &'a [ClientModelGroup],
    variant: TraeVariant,
) -> Vec<(&'static str, &'a ClientModel)> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for &function in variant.chat_functions() {
        for group in groups
            .iter()
            .filter(|group| group.function.eq_ignore_ascii_case(function))
        {
            for model in &group.models {
                if model.is_gateway_servable() && seen.insert(model.name.as_str()) {
                    out.push((function, model));
                }
            }
        }
    }
    out
}

/// 查某模型在哪些对话 `function` 分组可用（按变体优先级排序，用于出站路由与 4001/4023 回退）。
pub fn candidate_functions_for_model(
    groups: &[ClientModelGroup],
    variant: TraeVariant,
    model: &str,
) -> Vec<&'static str> {
    let trimmed = model.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut exact = Vec::new();
    let mut ci = Vec::new();
    for &function in variant.chat_functions() {
        let has_exact = groups
            .iter()
            .filter(|g| g.function.eq_ignore_ascii_case(function))
            .flat_map(|g| g.models.iter())
            .any(|m| m.is_gateway_servable() && m.name == trimmed);
        if has_exact {
            exact.push(function);
            continue;
        }
        let has_ci = groups
            .iter()
            .filter(|g| g.function.eq_ignore_ascii_case(function))
            .flat_map(|g| g.models.iter())
            .any(|m| m.is_gateway_servable() && m.name.eq_ignore_ascii_case(trimmed));
        if has_ci {
            ci.push(function);
        }
    }
    if !exact.is_empty() {
        exact
    } else {
        ci
    }
}

fn servable_names_of(groups: &[ClientModelGroup], variant: TraeVariant) -> Vec<String> {
    servable_models_of(groups, variant)
        .into_iter()
        .map(|(_, model)| model.name.clone())
        .collect()
}

/// 思考档位的声明状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ThinkingSupport {
    /// 上游声明支持，可选档位见 `efforts`（实测全非空）。
    Supported,
    /// 上游明确不支持（`support_thinking: false` 且没有 options）。
    Unsupported,
    /// 客户端清单里**没有**这项字段 —— 不是「不支持」，是「不知道」，界面必须显示未下发。
    Unknown,
}

/// 一个 function 分组（`solo_work_lite` / `solo_coder` / `builder` …）。
///
/// 分组名**按产品线不同**（Trae Work 与 TraeCode 的取值集合完全不同），
/// 故本模块原样透出、不做映射 —— 由调用方决定展示哪几组。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientModelGroup {
    pub function: String,
    pub models: Vec<ClientModel>,
}

/// 读取结果（界面直接消费，**不抛错**：读不到是正常状态）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientModelList {
    /// 变体标识（[`TraeVariant::as_str`]）。
    pub variant: String,
    /// 变体展示名（[`TraeVariant::display_name`]）。
    pub variant_label: String,
    /// [`SOURCE_CLIENT_CACHE`] 或 [`SOURCE_MISSING`]。
    pub source: String,
    /// 本次读取时间（毫秒时间戳）。
    pub read_at: i64,
    /// 读到的 `state.vscdb` 所在 userData 目录。
    pub data_dir: Option<String>,
    /// 命中的缓存键里的 uid（`<uid><分隔符>…` 的前缀）。
    pub uid: Option<String>,
    pub groups: Vec<ClientModelGroup>,
    /// Pre-disabled servable model IDs derived via `servable_models_of(groups, variant)`.
    #[serde(default)]
    pub servable_names: Vec<String>,
    /// 读不到时说明原因；正常时也可能带「检测到多份缓存」这类提示。
    pub note: Option<String>,
}

impl ClientModelList {
    /// 读不到时的统一出口（`source = missing`）。
    fn missing(variant: TraeVariant, data_dir: Option<PathBuf>, note: impl Into<String>) -> Self {
        Self {
            variant: variant.as_str().to_string(),
            variant_label: variant.display_name().to_string(),
            source: SOURCE_MISSING.to_string(),
            read_at: now_ms(),
            data_dir: data_dir.map(|dir| dir.to_string_lossy().to_string()),
            uid: None,
            groups: Vec::new(),
            servable_names: Vec::new(),
            note: Some(note.into()),
        }
    }

    /// 直连上游的来源出口（issue #173）：`source = upstream`。
    ///
    /// ★ P2-3：**保留上游真实 function 分组**（由
    /// [`super::model_list_upstream::parse_detail_groups`] 解析），不再把全部 function
    /// 拍平后硬塞一个 `chat_v3` 组。本变体主程序位分组按 [`TraeVariant::function`]
    /// 归一命名（TraeWork→`solo_work_lite`、TraeMerged→`chat_v3`），其余 function
    /// 原样保留；分组之间不合并，避免跨 function 泄漏（网关只取主 function 那一组）。
    fn from_upstream(
        variant: TraeVariant,
        groups: Vec<ClientModelGroup>,
        read_at: i64,
        note: String,
    ) -> Self {
        let groups = normalize_upstream_groups(variant, groups);
        let servable_names = servable_names_of(&groups, variant);
        Self {
            variant: variant.as_str().to_string(),
            variant_label: variant.display_name().to_string(),
            source: super::model_list_upstream::SOURCE_UPSTREAM.to_string(),
            read_at,
            data_dir: None,
            uid: None,
            groups,
            servable_names,
            note: Some(note),
        }
    }
}

/// 直连上游分组按变体归一：本变体主程序位分组统一用 [`TraeVariant::function`] 命名，
/// 其余 function 原样保留（不改名、不合并、不跨组泄漏）。
///
/// 上游批量接口回显请求的 function 名，正常情况下主组名已与权威常量一致；这里只对
/// 大小写漂移做归一（`eq_ignore_ascii_case` 命中即改写为权威字面量）。**绝不凭空造组**：
/// 主组缺失时保持缺失，由网关出口 fail-closed 回落静态兜底，而不是像旧实现那样编一个
/// `chat_v3` 组、把其它 function 的模型全装进去（那正是 P2-3 的跨组泄漏）。
fn normalize_upstream_groups(
    variant: TraeVariant,
    groups: Vec<ClientModelGroup>,
) -> Vec<ClientModelGroup> {
    let primary = variant.function();
    groups
        .into_iter()
        .map(|mut group| {
            if group.function.eq_ignore_ascii_case(primary) {
                group.function = primary.to_string();
            }
            group
        })
        .collect()
}

/// 按套餐标识过滤模型（★ issue #154 B01，**只写函数 + 单测，不接线到任何调用点**）。
///
/// ## 保守语义（读不到不误杀）
/// - `plan_identity = None`（读不到套餐，例如本仓无企业账号样本）⇒ **原样返回全部**；
/// - `plan_identity = Some([])`（读到空套餐，视为无有效标识）⇒ 同样原样返回，避免误杀；
/// - `Some(ids)`：仅当模型 `display_contact_config.access.data.identity_list`
///   （兼容顶层 `identity_list`）里**至少有一个套餐标识命中 `ids`** 时保留。
///   - 模型**完全没有**可解析的 `identity_list`（缺失 / 空 / 脏）⇒ **保留**（fail-open）：
///     本仓无企业账号样本、该 schema 未真机验证，把「没声明套餐」的模型直接删掉属于误杀；
///     等真机样本确认 `identity_list` 到底是「白名单」还是「可访问集合」后再收紧。
///
/// ## 为什么当前不接线
///
/// 真实套餐取值来自 `ide_user_ent_usage`（审计 §B01：Free 0 / Pro 1 / Pro+ 2 / Ultra 3 /
/// Trial 4 / Lite 5 / Express 100），本仓**没有企业账号样本**验证字段位置与取值。
/// 因此 `TraeGatewayConfig.plan_filter` 开关保持默认 `false`、保持未启用；本函数仅作为
/// 可单测的纯逻辑就位，接线必须等真机证据齐备。
pub fn filter_by_plan(models: Vec<ClientModel>, plan_identity: Option<&[i64]>) -> Vec<ClientModel> {
    let Some(plan) = plan_identity else {
        return models;
    };
    if plan.is_empty() {
        return models;
    }
    models
        .into_iter()
        .filter(|model| model_allowed_by_plan(model, plan))
        .collect()
}

/// 单条模型是否允许进入给定套餐；无套餐声明时保守保留（见 [`filter_by_plan`] 文档）。
fn model_allowed_by_plan(model: &ClientModel, plan: &[i64]) -> bool {
    let identities = plan_identities_of(model);
    if identities.is_empty() {
        return true;
    }
    identities.iter().any(|id| plan.contains(id))
}

/// 从 `display_contact_config` 抽取套餐标识（i64）。
///
/// 主路径 `access.data.identity_list`（审计 §B01）；兼容顶层 `identity_list`。
/// 列表元素可能是数字，也可能是 `{"identity":2}` / `{"id":2}` / `{"plan_identity":2}`
/// 这类对象（真实形状未验证，故对常见键名都容忍）。
fn plan_identities_of(model: &ClientModel) -> Vec<i64> {
    let Some(config) = &model.display_contact_config else {
        return Vec::new();
    };
    let mut lists: Vec<&[Value]> = Vec::new();
    if let Some(list) = config
        .pointer("/access/data/identity_list")
        .and_then(Value::as_array)
    {
        lists.push(list.as_slice());
    }
    if let Some(list) = config.get("identity_list").and_then(Value::as_array) {
        lists.push(list.as_slice());
    }
    let mut out = Vec::new();
    for list in lists {
        for item in list {
            if let Some(number) = as_i64(item) {
                out.push(number);
            } else if let Some(object) = item.as_object() {
                for key in ["identity", "id", "plan_identity", "plan_id"] {
                    if let Some(number) = object.get(key).and_then(as_i64) {
                        out.push(number);
                        break;
                    }
                }
            }
        }
    }
    out
}

/// 该变体「客户端此刻在用的」userData 目录候选（去重，**只读、不建目录**）。
///
/// 顺序：先「装着登录态的那个目录」（与 uid 同源），再按活跃度补上其余存在候选。
/// 后者是兜底：登录态信封读不出来（例如客户端换了账号体系）时，清单本身可能还在。
fn candidate_dirs(variant: TraeVariant) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(dir) = super::icube::login_state_dir_for(variant) {
        dirs.push(dir);
    }
    for dir in super::platform::data_dirs_by_activity_for(variant) {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// `state.vscdb` 在该 userData 目录下的候选相对路径（按优先级）。
fn state_db_candidates(root: &Path) -> [PathBuf; 2] {
    [
        root.join("User").join("globalStorage").join("state.vscdb"),
        root.join("globalStorage").join("state.vscdb"),
    ]
}

/// 读取该变体的客户端模型清单（**永不失败**，读不到时 `source = missing`）。
///
/// ## 三档来源（优先级即顺序）
///
/// 1. **直连上游缓存**（issue #173，`source = upstream`）：新鲜期内优先 —— 它是用户
///    **显式点过刷新**才有的，比客户端缓存更新；
/// 2. **客户端 `state.vscdb`**（`source = client-cache`）：随客户端启动/刷新更新；
/// 3. **过期的直连缓存**：前两者都没有时的兜底（headless 部署的常见形态），
///    文案里必须写明「抓取于何时」，否则用户会以为是当天的。
pub fn read_client_model_list(variant: TraeVariant) -> ClientModelList {
    let now = now_ms();
    if let Some(groups) = super::model_list_upstream::fresh_groups(variant, now) {
        let mut note = super::model_list_upstream::billing_warning(variant)
            .map(|warning| format!("能力清单来自直连上游；{warning}"))
            .unwrap_or_else(|| "清单来自直连上游（不是客户端缓存）".to_string());
        // ★ issue #154 B02：空列表沿用旧缓存时，refresh 写入的 stale 说明必须在 note 可见。
        if let Some(fetch_note) = super::model_list_upstream::fetch_warning(variant) {
            note = format!("{note}；{fetch_note}");
        }
        return ClientModelList::from_upstream(variant, groups, now, note);
    }
    let dirs = candidate_dirs(variant);
    if dirs.is_empty() {
        // headless 部署的典型形态：没有客户端目录，但用户点过一次「从上游拉取」。
        if let Some(list) = stale_upstream_models(variant, now) {
            return list;
        }
        return ClientModelList::missing(
            variant,
            None,
            format!(
                "未找到【{}】的客户端数据目录：请先启动一次该客户端",
                variant.display_name()
            ),
        );
    }

    // uid 只用于**在多份缓存之间选对那一份**；拿不到不影响读取（见下方 note）。
    let prefer_uid = super::profile::client_login_uid_for(variant);

    let mut last_dir: Option<PathBuf> = None;
    // 单个目录读失败（库损坏 / 权限 / 锁）**不该立刻放弃** —— 别的候选目录可能有能用的库。
    let mut last_error: Option<(PathBuf, String)> = None;
    for dir in &dirs {
        if !state_db_candidates(dir)
            .into_iter()
            .any(|path| path.is_file())
        {
            continue;
        }
        last_dir = Some(dir.clone());
        match read_dir_model_list(dir, variant, prefer_uid.as_deref()) {
            Ok(Some(list)) => return list,
            // 该目录没有清单（键不存在 / 解析不出分组）⇒ 继续试下一个候选。
            Ok(None) => continue,
            Err(error) => {
                last_error = Some((dir.clone(), error));
                continue;
            }
        }
    }

    // 全试完了：有「真的读失败」就报它，否则报「还没缓存」—— 后者是可操作的那条。
    // ★ issue #173：两条出口都先看一眼**过期的**直连缓存 —— 比「什么都没有」有用，
    //   但文案必须写明抓取时间（把陈旧数据说成当天的是谎报）。
    if let Some(list) = stale_upstream_models(variant, now) {
        return list;
    }
    if let Some((dir, error)) = last_error {
        return ClientModelList::missing(
            variant,
            Some(dir),
            format!("读取客户端模型清单失败：{error}"),
        );
    }
    ClientModelList::missing(
        variant,
        last_dir,
        format!(
            "【{}】客户端还没有模型清单缓存：启动一次客户端并登录后即可读取",
            variant.display_name()
        ),
    )
}

/// 过期的直连缓存 → 清单（带「抓取于 N 小时前」的说明）；没有缓存 ⇒ `None`。
fn stale_upstream_models(variant: TraeVariant, now: i64) -> Option<ClientModelList> {
    let (fetched_at, groups) = super::model_list_upstream::stale_groups(variant)?;
    let hours = now.saturating_sub(fetched_at) / 3_600_000;
    let age = if hours <= 0 {
        "不到 1 小时前".to_string()
    } else {
        format!("约 {hours} 小时前")
    };
    let mut note = format!("客户端缓存不可用，展示的是 {age}从上游直连抓取的清单");
    // ★ issue #154 B02：过期兜底路径同样要让「本次沿用旧缓存」可见。
    if let Some(fetch_note) = super::model_list_upstream::fetch_warning(variant) {
        note = format!("{note}；{fetch_note}");
    }
    Some(ClientModelList::from_upstream(variant, groups, now, note))
}

/// 从**指定** userData 目录读清单。
///
/// `Ok(None)` 表示「这个目录里没有可用清单」（没库 / 没键 / 键解析不出分组）——
/// 与 `Err` 的区别是前者属于正常状态（继续试下一个候选目录），后者是真故障。
///
/// 单独抽出来是为了让单测能直接喂一个临时目录，**不必改进程环境变量**
/// （那正是本仓最容易写出假绿的地方，见 `test_support` 的模块文档）。
fn read_dir_model_list(
    dir: &Path,
    variant: TraeVariant,
    prefer_uid: Option<&str>,
) -> Result<Option<ClientModelList>, String> {
    let Some(db) = state_db_candidates(dir)
        .into_iter()
        .find(|path| path.is_file())
    else {
        return Ok(None);
    };
    let Some(hit) = read_key_from_db(&db, variant, prefer_uid)? else {
        return Ok(None);
    };
    let merged = merge_parsed_groups(&hit.values);
    let groups = filter_servable_groups(merged);
    if groups.is_empty() {
        return Ok(None);
    }
    let servable_names = servable_names_of(&groups, variant);

    let note = if hit.key_count > 1 {
        Some(format!(
            "客户端里存有 {} 份模型清单缓存，展示的是 uid={} 那一份",
            hit.key_count,
            hit.uid.as_deref().unwrap_or("未知")
        ))
    } else {
        None
    };

    Ok(Some(ClientModelList {
        variant: variant.as_str().to_string(),
        variant_label: variant.display_name().to_string(),
        source: SOURCE_CLIENT_CACHE.to_string(),
        read_at: now_ms(),
        data_dir: Some(dir.to_string_lossy().to_string()),
        uid: hit.uid,
        groups,
        servable_names,
        note,
    }))
}

/// 合并同一 uid 下多份键值（主组键排最前）里的 function 分组，按 function 名去重合并。
fn merge_parsed_groups(values: &[String]) -> Vec<ClientModelGroup> {
    let mut merged: Vec<ClientModelGroup> = Vec::new();
    for raw in values {
        for group in parse_groups(raw) {
            if let Some(existing) = merged
                .iter_mut()
                .find(|g| g.function.eq_ignore_ascii_case(&group.function))
            {
                for model in group.models {
                    if !existing.models.iter().any(|m| m.name == model.name) {
                        existing.models.push(model);
                    }
                }
            } else {
                merged.push(group);
            }
        }
    }
    merged
}

/// 一次命中的结果。
struct KeyHit {
    /// 键名里的 uid 前缀（解析不出为 `None`）。
    uid: Option<String>,
    /// 命中的键总数（> 1 表示客户端里存了多份缓存）。
    key_count: usize,
    /// 同 uid 下的键内容（主 function 命中键排第一，其余同 uid 键随后合并）。
    values: Vec<String>,
}

/// 从 `state.vscdb` 读模型清单键。
///
/// 多条命中时先按 `prefer_uid` 圈定**同一个账号**的缓存，再在其中优先「内容里含本程序位
/// `function` 分组」的那条，其次该账号的第一条 —— **绝不跨 uid 选键**。
///
/// ## ★ 为什么绝不跨 uid（issue #154 A01 / 决策「选键不串号」）
///
/// 跨账号选键会把**别的账号的清单**当成本账号可用模型：不同账号的 `function` 白名单、
/// 套餐、模型集合都可能不同，出口列出的名字在本账号下会 `4001`；更糟的是请求归属
/// 与缓存口径会错位（账本按 uid 分桶，读的是别人的清单）。
/// 因此 `prefer_uid` 给了就一定只在同 uid 内选：同 uid 没有目标分组 ⇒ 回退**同 uid 第一条**，
/// 由出口（`servable_entries`）fail-closed 成静态兜底并告警；同 uid 一条清单都没有 ⇒
/// 返回 `None`（宁可读不到，也不借别人的）。
///
/// `prefer_uid` 为 `None`（拿不到登录 uid）时才退化为「任意键」—— 此时没有可判定的归属，
/// 只能按内容匹配，否则整条读取路径会静默失效。
///
/// ## 为什么用 `substr` 而不是 `LIKE`
///
/// 键后缀是 `AI.agent.model.model_list_map` —— 里面的 `_` 在 **`LIKE` 里是通配符**
/// （匹配任意单字符），于是 `LIKE '%AI.agent.model.model_list_map'` 也会命中
/// `AI.agent.model.modelXlistYmap` 这类键，进而由 [`uid_from_key`] 解析出**错误的 uid**。
/// `substr(key, -length(?1)) = ?1` 是**字面**比较，没有模式语义 —— 这才是「以该后缀结尾」。
///
/// ## ★ 为什么同 uid 内「分组匹配」优先（issue #154 A01）
///
/// 同一个用户可能同时存有 TraeWork（键分隔符 `:`）与 TraeCode（`_`）**两份清单**，
/// 两份的 `function` 分组不同（`solo_work_lite` vs `chat_v3`）。原来的顺序是
/// 「`prefer_uid` 命中哪条算哪条，否则第一条」，而 `prefer_uid` 只解析 uid、**不看内容**：
/// 本机实测 5 个键里冒号 SOLO 键的 rowid 在前，于是 `TraeMerged` 会读到
/// `solo_work_lite` 那份清单 ⇒ 目标分组缺失 ⇒ 网关出口回落到**全并集**
/// （修复前 35 条，其中 18 条在 `chat_v3` 下 `4001` 调不动）。
///
/// 选键只看**内容有没有目标分组**，不看分隔符：分隔符按产品线分家是既成事实，
/// 硬编码任一个都会让另一半静默读不到（见模块头）。
///
/// 同 uid 内一份都不含目标分组时回退该 uid 第一条（仍要能读）—— 客户端版本变动 /
/// 上游改名时，「读不到」比「读到别的分组」更没有用；出口侧（`servable_entries`）
/// 负责 fail-closed。
fn read_key_from_db(
    db: &Path,
    variant: TraeVariant,
    prefer_uid: Option<&str>,
) -> Result<Option<KeyHit>, String> {
    let conn =
        rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|error| format!("打开 state.vscdb 失败: {error}"))?;

    // 客户端**可能正在写**这个库（它自己的模型列表刷新），此时读会撞上写锁并立刻
    // 返回 `SQLITE_BUSY`。给一个等待窗口，别把「正好撞上」当成「读不到」。
    conn.busy_timeout(std::time::Duration::from_millis(BUSY_TIMEOUT_MS))
        .map_err(|error| format!("设置 busy_timeout 失败: {error}"))?;

    let mut statement = conn
        .prepare("SELECT key, value FROM ItemTable WHERE substr(key, -length(?1)) = ?1")
        .map_err(|error| format!("查询模型清单失败: {error}"))?;
    let rows = statement
        .query_map([MODEL_LIST_KEY_SUFFIX], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|error| format!("查询模型清单失败: {error}"))?;

    let mut hits: Vec<(String, String)> = Vec::new();
    for row in rows {
        match row {
            Ok(pair) => hits.push(pair),
            // 单行读失败（例如 value 不是 TEXT）不致命：跳过即可，别让一条脏行毁掉整次读取。
            Err(_) => continue,
        }
    }
    if hits.is_empty() {
        return Ok(None);
    }

    let key_count = hits.len();
    let function = variant.function();
    // ① 先按 uid 圈定候选：**绝不跨账号选键**（见函数文档）。
    let scoped: Vec<&(String, String)> = match prefer_uid {
        Some(uid) => hits
            .iter()
            .filter(|(key, _)| key_belongs_to_uid(key, uid))
            .collect(),
        None => hits.iter().collect(),
    };
    if scoped.is_empty() {
        // 指定 uid 在库里没有清单（还没登录过 / 刚换号）：宁可「读不到」，
        // 也不拿别的账号的清单冒充 —— 出口会走静态兜底并告警。
        return Ok(None);
    }
    // ② 同 uid 内优先「内容里含本程序位 function 分组」的键（顺序即 rowid 顺序）。
    let candidates: Vec<&(String, String)> = scoped
        .iter()
        .copied()
        .filter(|(_, value)| {
            parse_groups(value)
                .iter()
                .any(|group| group.function == function)
        })
        .collect();
    let Some((winning_key, winning_value)) = candidates
        .first()
        .copied()
        .or_else(|| scoped.first().copied())
    else {
        return Ok(None);
    };
    let winning_uid = uid_from_key(winning_key);
    let mut values = vec![winning_value.clone()];
    // 同 uid 下可能同时存有 `_`（IDE）与 `:`（SOLO）两份键，仅在同 uid 内合并，绝不跨 uid。
    if let Some(ref uid) = winning_uid {
        for (other_key, other_value) in &scoped {
            if other_key != winning_key && key_belongs_to_uid(other_key, uid) {
                values.push(other_value.clone());
            }
        }
    }

    Ok(Some(KeyHit {
        uid: winning_uid,
        key_count,
        values,
    }))
}

/// 该键是否属于指定 uid。
///
/// 必须是 `<uid>` **加上一个分隔符**才算命中 —— 只用 `starts_with(uid)` 会让
/// uid `123` 命中 `1234:…`，在多份缓存之间**静默选错**。
fn key_belongs_to_uid(key: &str, uid: &str) -> bool {
    key.strip_prefix(uid)
        .is_some_and(|rest| rest.starts_with(':') || rest.starts_with('_'))
}

/// 从 `<uid><分隔符>AI.agent.model.model_list_map` 里取 uid 前缀。
///
/// 分隔符本身不固定（`:` / `_`），故**按后缀反推**：截掉后缀再剥掉尾部一个分隔符字符。
fn uid_from_key(key: &str) -> Option<String> {
    let prefix = key.strip_suffix(MODEL_LIST_KEY_SUFFIX)?;
    let trimmed = prefix
        .strip_suffix(':')
        .or_else(|| prefix.strip_suffix('_'))
        .unwrap_or(prefix);
    let trimmed = trimmed.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// 把 `{ function: [model, …] }` 解析成分组列表。
///
/// 分组按 function 名字典序输出（`serde_json::Map` 的默认序），**不猜上游顺序** ——
/// 展示顺序由调用方决定。空分组与空名条目一律丢弃。
fn parse_groups(raw: &str) -> Vec<ClientModelGroup> {
    let Ok(value) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    let Some(map) = value.as_object() else {
        return Vec::new();
    };

    let mut groups = Vec::new();
    for (function, models) in map {
        let Some(list) = models.as_array() else {
            continue;
        };
        let models: Vec<ClientModel> = list.iter().filter_map(parse_model).collect();
        if models.is_empty() {
            continue;
        }
        groups.push(ClientModelGroup {
            function: function.clone(),
            models,
        });
    }
    groups
}

/// 解析单个模型条目；`name` 为空时返回 `None`（丢弃）。
fn parse_model(value: &Value) -> Option<ClientModel> {
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())?
        .to_string();
    let display_name = value
        .get("display_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| name.clone());

    let (efforts, default_effort, thinking) = parse_thinking(value.get("reasoning_effort_config"));

    // ★ issue #154 B01：chat_v3 用对象形态 `context_window_tokens.{dev,max}`；
    //   与 solo 系列的 `context_window_size` 并存，二者取舍见 `effective_context_window`。
    let context_window_tokens = parse_context_window_tokens(value.get("context_window_tokens"));
    let provider = optional_string_field(value, "provider");

    Some(ClientModel {
        name,
        display_name,
        model_type: string_field(value, "model_type"),
        multimodal: bool_field(value, "multimodal"),
        is_default: bool_field(value, "is_default"),
        is_preset: bool_field(value, "is_preset"),
        is_new: bool_field(value, "is_new"),
        is_beta: bool_field(value, "is_beta"),
        is_bypass: !string_field(value, "provider").is_empty()
            || value
                .get("custom_model_id")
                .and_then(Value::as_str)
                .is_some_and(|id| !id.trim().is_empty()),
        context_window: value
            .get("context_window_size")
            .and_then(|size| size.get("default"))
            .and_then(as_i64),
        context_window_max: value
            .get("context_window_size")
            .and_then(|size| size.get("max"))
            .and_then(as_i64),
        // ★ issue #154 B01：对象形态两档原样留存（chat_v3）；不覆盖上面的
        //   `context_window`（solo 系列 `context_window_size.default` 读法保留）。
        context_window_tokens,
        prompt_max_tokens: value.get("prompt_max_tokens").and_then(as_i64),
        // ★ issue #154 A02：上游随清单下发 `max_tokens`（chat_v3 deepseek = 64000，
        //   solo_work_lite = 32000）；此前被丢弃 ⇒ 网关只能发死值或不发。
        max_tokens: value.get("max_tokens").and_then(as_i64),
        // ★ issue #65：这两项一直随清单下发，此前被丢弃 ⇒ 界面只能显示名字与窗口。
        //   实测（2026-10-21 Trae CN `state.vscdb`）：
        //   `features.consumption_rate.data.rate` = 0.06～1.83；`assistant` 分组整组没有。
        credits_rate: value
            .get("features")
            .and_then(|features| features.get("consumption_rate"))
            .and_then(|rate| rate.get("data"))
            .and_then(|data| data.get("rate"))
            .and_then(as_f64),
        discount_rate: None,
        discount_before_rate: None,
        discount_percent: None,
        discount_time_windows: Vec::new(),
        discount_time_zone: None,
        free_campaign: false,
        free_activity_id: None,
        efforts,
        default_effort,
        thinking,
        // ★ issue #154 C04：只采集证据，不参与过滤（语义未验证）。
        config_source: value.get("config_source").and_then(as_i64),
        // ★ issue #154 B01：以下字段只解析、不启用过滤（套餐过滤见 `filter_by_plan`，未接线）。
        status: value.get("status").and_then(Value::as_bool),
        usage: optional_string_field(value, "usage"),
        is_custom_model: bool_field(value, "is_custom_model"),
        provider,
        // ★ issue #154 B01/C04：除原始 `display_contact_config` 外，兼容本机实测的
        //   `features.access.data.identity_list` 套餐路径（见 [`parse_contact_config`]）。
        display_contact_config: parse_contact_config(value),
        is_invisible: bool_field(value, "is_invisible_to_user"),
        config_switch_off: config_switch_disabled(value.get("config_switch")),
    })
}

/// 归一化套餐 / 企业访问配置（issue #154 B01 / C04）。
///
/// 真实客户端缓存（2026-12-07 本机 Trae CN / TRAE SOLO CN 只读实测）里，套餐身份列表挂在
/// `features.access.data.identity_list`（int 数组，全量条目都有），而审计写的
/// `display_contact_config.access.data.identity_list` 在本机**全部为空**；后者在插件
/// README / 其他客户端版本可能存在。两条路径都要兼容：
///
/// - 原始 `display_contact_config` 对象的**全部键原样保留**（管理面诊断仍看原文）；
/// - 当 `features.access.data.identity_list` 非空、而原始配置里没有可解析的
///   `access.data.identity_list` 时，把它并入 `access.data.identity_list`，供
///   [`plan_identities_of`] 统一抽取（display 路径优先、features 补集、去重保序）；
/// - 两者都没有 ⇒ `None`（不造空壳，保持「未下发」与「空数组」的区别）。
fn parse_contact_config(value: &Value) -> Option<Value> {
    let feature_ids: Vec<i64> = value
        .pointer("/features/access/data/identity_list")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(as_i64)
        .collect();
    if feature_ids.is_empty() {
        return value.get("display_contact_config").cloned();
    }

    let mut config = match value.get("display_contact_config") {
        Some(existing @ Value::Object(_)) => existing.clone(),
        _ => serde_json::Map::new().into(),
    };

    // 合并既有 display 路径与 features 路径的身份标识，去重保序。
    let mut merged: Vec<i64> = Vec::new();
    if let Some(existing) = config
        .pointer("/access/data/identity_list")
        .and_then(Value::as_array)
    {
        for item in existing {
            if let Some(id) = as_i64(item) {
                if !merged.contains(&id) {
                    merged.push(id);
                }
            }
        }
    }
    for id in feature_ids {
        if !merged.contains(&id) {
            merged.push(id);
        }
    }

    let Some(object) = config.as_object_mut() else {
        return Some(config);
    };
    let access = object
        .entry("access")
        .or_insert_with(|| serde_json::json!({}));
    if let Some(access_obj) = access.as_object_mut() {
        let data = access_obj
            .entry("data")
            .or_insert_with(|| serde_json::json!({}));
        if let Some(data_obj) = data.as_object_mut() {
            data_obj.insert(
                "identity_list".to_string(),
                Value::Array(merged.into_iter().map(Value::from).collect()),
            );
        }
    }
    Some(config)
}

/// 解析企业自定义超参（上游 `enterprise_custom_hyper_params`，issue #154 C04）。
///
/// 该字段仅在直连 `batch_get_detail_param` 响应里出现（本仓无企业 seat 样本、语义未验证），
/// 这里只做**原样取值**（不解析内部结构、不发起出站请求），供后续企业链路接线。
pub fn enterprise_custom_hyper_params(value: &Value) -> Option<&Value> {
    value.get("enterprise_custom_hyper_params")
}

/// 解析企业模型明细列表（上游 `model_detail_list`，issue #154 C04）。
///
/// 原样返回数组元素；缺失 / 非数组 ⇒ 空 `Vec`（不造壳）。
pub fn model_detail_list(value: &Value) -> Vec<Value> {
    value
        .get("model_detail_list")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// 解析 `context_window_tokens`：兼容对象 `{dev,max}` 与裸数字/数字字符串（旧夹具形态）。
///
/// 对象两档都缺失时返回 `None`（不要造一个全 `None` 的壳）；裸值按 `dev` 处理
/// （历史上上游曾直接给整数窗口）。
pub fn parse_context_window_tokens(value: Option<&Value>) -> Option<ContextWindowTokens> {
    let value = value?;
    match value {
        Value::Object(_) => {
            let dev = value.get("dev").and_then(as_i64);
            let max = value.get("max").and_then(as_i64);
            if dev.is_none() && max.is_none() {
                None
            } else {
                Some(ContextWindowTokens { dev, max })
            }
        }
        Value::Number(_) | Value::String(_) => as_i64(value).map(|dev| ContextWindowTokens {
            dev: Some(dev),
            max: None,
        }),
        _ => None,
    }
}

/// 取可选字符串字段；缺失 / 非字符串 / 纯空白 ⇒ `None`（区别于「空串」）。
fn optional_string_field(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

/// Parse the billing section of the web-format Trae model catalog.
///
/// The IDE `batch_get_detail_param` response does not contain these fields.
/// Keeping the parser a pure function lets the live refresher merge the second
/// upstream response without letting tests depend on network or credentials.
pub fn parse_billing_features(features: Option<&Value>) -> Option<ClientModel> {
    let features = features?;
    let consumption = features.get("consumption_rate")?.get("data");
    let base = consumption
        .and_then(|data| data.get("rate"))
        .and_then(as_f64);
    let discount = features
        .get("activity_discount")
        .or_else(|| features.get("activityDiscount"));
    let discount_rate = discount
        .and_then(|data| data.get("consumption_rate"))
        .and_then(as_f64)
        .or_else(|| {
            discount
                .and_then(|data| data.get("discount_rate"))
                .and_then(as_f64)
        });
    let free = features
        .get("activity_free")
        .or_else(|| features.get("activityFree"));
    let free_campaign = free
        .and_then(|data| data.get("enable"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let free_rate = free.and_then(|data| data.get("rate")).and_then(as_f64);
    let display_rate = if free_campaign && free_rate == Some(0.0) {
        Some(0.0)
    } else {
        discount_rate.or(base)
    };
    return Some(ClientModel {
        name: String::new(),
        display_name: String::new(),
        model_type: String::new(),
        multimodal: false,
        is_default: false,
        is_preset: false,
        is_new: false,
        is_beta: false,
        is_bypass: false,
        context_window: None,
        context_window_max: None,
        prompt_max_tokens: None,
        max_tokens: None,
        credits_rate: display_rate,
        discount_rate,
        discount_before_rate: discount
            .and_then(|data| data.get("before_consumption_rate"))
            .and_then(as_f64),
        discount_percent: discount
            .and_then(|data| data.get("discount"))
            .and_then(as_f64)
            .or_else(|| {
                discount
                    .and_then(|data| data.get("discount"))
                    .and_then(Value::as_str)
                    .and_then(|text| text.trim_end_matches('%').trim().parse::<f64>().ok())
                    .filter(|value| value.is_finite())
            })
            .or_else(|| {
                discount
                    .and_then(|data| data.get("discount_percent"))
                    .and_then(as_f64)
            }),
        discount_time_windows: discount
            .and_then(|data| data.get("time_windows"))
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        discount_time_zone: discount
            .and_then(|data| data.get("time_zone"))
            .and_then(Value::as_str)
            .map(str::to_string),
        free_campaign,
        free_activity_id: free
            .and_then(|data| data.get("activity_id"))
            .and_then(Value::as_str)
            .map(str::to_string),
        efforts: Vec::new(),
        default_effort: None,
        thinking: ThinkingSupport::Unknown,
        config_source: None,
        // ★ issue #154 B01：网页计费条目不含这些 IDE 清单字段，一律回落「未知」默认。
        context_window_tokens: None,
        status: None,
        usage: None,
        is_custom_model: false,
        provider: None,
        display_contact_config: None,
        is_invisible: false,
        config_switch_off: false,
    });
}
/// 解析 `reasoning_effort_config` → `(可选档位, 默认档, 声明状态)`。
///
/// 三种实测形态（2026-10-21）：
/// - `{"support_thinking": true, "options": ["light","high"], "default_level": "high"}`
/// - `{"support_thinking": false}` —— 明确不支持
/// - 整个字段缺失 —— **未下发**（不等于不支持，见 [`ThinkingSupport`]）
fn parse_thinking(raw: Option<&Value>) -> (Vec<String>, Option<String>, ThinkingSupport) {
    let Some(object) = raw.and_then(Value::as_object) else {
        return (Vec::new(), None, ThinkingSupport::Unknown);
    };
    let efforts: Vec<String> = object
        .get("options")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|effort| !effort.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    // 默认档必须在可选集里（上游若给出集外值，展示它就是误导）。
    let default_effort = object
        .get("default_level")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|effort| !effort.is_empty())
        .map(str::to_string)
        .filter(|effort| efforts.iter().any(|item| item == effort));
    let thinking = if !efforts.is_empty() {
        ThinkingSupport::Supported
    } else if object.get("support_thinking").and_then(Value::as_bool) == Some(false) {
        ThinkingSupport::Unsupported
    } else {
        // 声明了「支持」却没给选项 ⇒ 等于没下发，别编档位。
        ThinkingSupport::Unknown
    };
    (efforts, default_effort, thinking)
}

/// 取字符串字段；类型不对或缺失一律回落空串（**绝不让脏值传到展示层**）。
fn string_field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string()
}

/// 取布尔字段；非布尔一律 `false`。
fn bool_field(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// 取整数字段；接受数字与「数字字符串」，其余为 `None`。
fn as_i64(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// 取浮点字段；接受数字与「数字字符串」（上游个别地方把数字塞进字符串），其余为 `None`。
///
/// ★ 用 `as_f64` 而不是 `as_i64`：`consumption_rate` 是 `0.06` / `1.83` 这类小数，
/// 走整数解析会**静默变 None**（`as_i64` 只认整数），于是整列全是「—」。
fn as_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64().filter(|rate| rate.is_finite()),
        Value::String(text) => text
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|rate| rate.is_finite()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 造一个临时 userData 目录，内含只带 `ItemTable` 的最小 `state.vscdb`。
    ///
    /// 刻意**不改进程环境变量**：直接喂目录给 [`read_dir_model_list`]，
    /// 因此这些用例可以并行跑，也不会与别的用例抢 `env_lock`。
    fn temp_user_data(entries: &[(&str, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "buddy-switch-model-list-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let db = root.join("User").join("globalStorage").join("state.vscdb");
        std::fs::create_dir_all(db.parent().unwrap()).expect("建 globalStorage");
        let conn = rusqlite::Connection::open(&db).expect("建库");
        conn.execute(
            "CREATE TABLE ItemTable (key TEXT PRIMARY KEY, value TEXT)",
            [],
        )
        .expect("建表");
        for (key, value) in entries {
            conn.execute(
                "INSERT INTO ItemTable (key, value) VALUES (?1, ?2)",
                rusqlite::params![key, value],
            )
            .expect("写键");
        }
        root
    }

    fn cleanup(root: &Path) {
        let _ = std::fs::remove_dir_all(root);
    }

    /// ★ 护栏：键名分隔符**按产品线分家**（Trae Work `:` / TraeCode `_`），两者都要认。
    ///
    /// 这条是「不硬编码分隔符」的落地断言：写死任一个都会让另一半产品线**静默**读不到。
    #[test]
    fn uid_from_key_accepts_both_product_line_separators() {
        assert_eq!(
            uid_from_key("3604620555324748:AI.agent.model.model_list_map").as_deref(),
            Some("3604620555324748"),
            "Trae Work 用冒号分隔"
        );
        assert_eq!(
            uid_from_key("3604620555324748_AI.agent.model.model_list_map").as_deref(),
            Some("3604620555324748"),
            "TraeCode 用下划线分隔"
        );
        // 只有后缀、没有 uid ⇒ 无 uid（而不是把整个键当 uid）。
        assert_eq!(uid_from_key(MODEL_LIST_KEY_SUFFIX), None);
        // 不是本键 ⇒ 不认。
        assert_eq!(uid_from_key("3604:AI.agent.model.other"), None);
    }

    /// ★ 护栏：uid 匹配必须**带上分隔符**，否则 `123` 会命中 `1234:…`。
    #[test]
    fn key_belongs_to_uid_requires_a_separator_boundary() {
        let key = "1234:AI.agent.model.model_list_map";
        assert!(key_belongs_to_uid(key, "1234"));
        assert!(!key_belongs_to_uid(key, "123"), "前缀相同但不是同一个 uid");
        assert!(
            !key_belongs_to_uid(key, "1234:AI"),
            "uid 之后必须紧跟分隔符"
        );
    }

    /// 端到端：两种键名形状都能从真库读出来。
    #[test]
    fn reads_entries_for_both_key_shapes() {
        let payload = r#"{"solo_work_lite":[{"name":"deepseek-v4.1-flash","display_name":"DeepSeek-V4.1-Flash","is_default":true,"multimodal":true,"is_preset":true,"context_window_size":{"max":null,"default":256000}}]}"#;

        for separator in [':', '_'] {
            let key = format!("7000000000000001{separator}{MODEL_LIST_KEY_SUFFIX}");
            let root = temp_user_data(&[(key.as_str(), payload)]);
            let list = read_dir_model_list(&root, TraeVariant::TraeWork, None)
                .expect("读库不该失败")
                .expect("应当读到清单");

            assert_eq!(list.source, SOURCE_CLIENT_CACHE);
            assert_eq!(list.variant, "trae_work");
            assert_eq!(list.uid.as_deref(), Some("7000000000000001"));
            assert_eq!(list.groups.len(), 1);
            assert_eq!(list.groups[0].function, "solo_work_lite");
            let model = &list.groups[0].models[0];
            assert_eq!(model.name, "deepseek-v4.1-flash");
            assert_eq!(model.display_name, "DeepSeek-V4.1-Flash");
            assert_eq!(model.context_window, Some(256000));
            assert!(model.is_default);
            assert!(model.is_preset);

            cleanup(&root);
        }
    }

    /// ★ 护栏：键匹配必须是**字面后缀**，不能被 `_` 的通配符语义骗到。
    ///
    /// 历史实现是 `LIKE '%<后缀>'`，而后缀里的 `_`（`model_list_map`）在 LIKE 里是
    /// **通配符** ⇒ `AI.agent.model.modelXlistYmap` 也会被命中，再由 [`uid_from_key`]
    /// 解析出一个**错误的 uid**。改用 `substr(key, -length(?1)) = ?1` 后不再有模式语义。
    #[test]
    fn key_matching_is_literal_not_pattern() {
        let payload = r#"{"g":[{"name":"real"}]}"#;
        let decoy = r#"{"g":[{"name":"decoy"}]}"#;
        let real_key = format!("u1:{MODEL_LIST_KEY_SUFFIX}");
        // 只把后缀里的两个 `_` 换成别的字符 —— 对 LIKE 而言与真键「等价」。
        let decoy_key = "u2:AI.agent.model.modelXlistYmap";
        let root = temp_user_data(&[(real_key.as_str(), payload), (decoy_key, decoy)]);

        let list = read_dir_model_list(&root, TraeVariant::TraeWork, None)
            .expect("读库不该失败")
            .expect("应当读到清单");
        assert_eq!(
            list.groups[0].models[0].name, "real",
            "只应命中字面后缀的那个键"
        );
        assert_eq!(list.uid.as_deref(), Some("u1"));
        // ★ 真正有鉴别力的断言：**命中条数**。
        // 只断言「第一条是真键」是假护栏 —— LIKE 会把 decoy 一并算进来，
        // 而 decoy 恰好排在后面，第一条仍是真的（变异验证时实测到过这一点）。
        assert!(
            list.note.is_none(),
            "只应命中一个字面后缀的键；LIKE 会把 decoy 也算进来，于是 note 提示「存有 2 份缓存」"
        );

        cleanup(&root);
    }

    /// 多份缓存（切过账号）时按 `prefer_uid` 精确选，并带出条数提示。
    #[test]
    fn prefer_uid_selects_the_matching_cache() {
        let payload_a = r#"{"solo_work_lite":[{"name":"model-a"}]}"#;
        let payload_b = r#"{"solo_work_lite":[{"name":"model-b"}]}"#;
        let key_a = format!("7000000000000001:{MODEL_LIST_KEY_SUFFIX}");
        let key_b = format!("7000000000000002:{MODEL_LIST_KEY_SUFFIX}");
        let root = temp_user_data(&[(key_a.as_str(), payload_a), (key_b.as_str(), payload_b)]);

        let list = read_dir_model_list(&root, TraeVariant::TraeWork, Some("7000000000000002"))
            .expect("读库不该失败")
            .expect("应当读到清单");
        assert_eq!(list.groups[0].models[0].name, "model-b");
        assert_eq!(list.uid.as_deref(), Some("7000000000000002"));
        assert!(
            list.note.is_some(),
            "多份缓存必须给出提示，不能装作只有一份"
        );

        cleanup(&root);
    }

    /// ★ 护栏（issue #154 A01）：同一个用户的 TraeWork / TraeCode 两份缓存并存时，
    /// 选键必须按**内容里的 function 分组**，而不是 rowid 先后。
    ///
    /// 修复前：冒号 `solo_work_lite` 键（rowid 在前）会被 `TraeMerged` 选中 ⇒ 目标分组
    /// `chat_v3` 缺失 ⇒ 网关出口回落全并集 ⇒ 18 条模型「列了却 4001」。
    #[test]
    fn select_key_prefers_the_cache_holding_the_variant_function() {
        let work = r#"{"solo_work_lite":[{"name":"work-model"}]}"#;
        let code = r#"{"chat_v3":[{"name":"code-model"}]}"#;
        let work_key = format!("9000000000000001:{MODEL_LIST_KEY_SUFFIX}");
        let code_key = format!("9000000000000002_{MODEL_LIST_KEY_SUFFIX}");

        // ① 冒号 SOLO 键 rowid 在前：TraeMerged 仍必须选到 chat_v3 那份。
        let root = temp_user_data(&[(work_key.as_str(), work), (code_key.as_str(), code)]);
        let list = read_dir_model_list(&root, TraeVariant::TraeMerged, None)
            .expect("读库不该失败")
            .expect("应当读到清单");
        assert_eq!(list.groups[0].function, "chat_v3");
        assert_eq!(list.groups[0].models[0].name, "code-model");
        cleanup(&root);

        // ② 反过来插入（下划线在前）：TraeWork 仍必须选到 solo_work_lite 那份。
        let root = temp_user_data(&[(code_key.as_str(), code), (work_key.as_str(), work)]);
        let list = read_dir_model_list(&root, TraeVariant::TraeWork, None)
            .expect("读库不该失败")
            .expect("应当读到清单");
        assert_eq!(list.groups[0].function, "solo_work_lite");
        assert_eq!(list.groups[0].models[0].name, "work-model");
        cleanup(&root);
    }

    /// ★ `prefer_uid` 仍要在**含目标分组**的候选里生效：不能为了选 function 而串号。
    #[test]
    fn select_key_applies_prefer_uid_within_function_candidates() {
        let code_a = r#"{"chat_v3":[{"name":"model-a"}]}"#;
        let code_b = r#"{"chat_v3":[{"name":"model-b"}]}"#;
        let key_a = format!("9100000000000001_{MODEL_LIST_KEY_SUFFIX}");
        let key_b = format!("9100000000000002_{MODEL_LIST_KEY_SUFFIX}");
        let root = temp_user_data(&[(key_a.as_str(), code_a), (key_b.as_str(), code_b)]);
        let list = read_dir_model_list(&root, TraeVariant::TraeMerged, Some("9100000000000002"))
            .expect("读库不该失败")
            .expect("应当读到清单");
        assert_eq!(list.groups[0].models[0].name, "model-b");
        assert_eq!(list.uid.as_deref(), Some("9100000000000002"));
        cleanup(&root);
    }

    /// ★★ 护栏（issue #154 A01 / 决策「选键不串号」）：**绝不跨 uid** 选键。
    ///
    /// 构造「别人的 uid 有 `chat_v3`、当前 uid 只有 `solo_work_lite`」的局面：
    /// - 当前 uid 内没有目标分组 ⇒ 只能回退**同 uid** 第一条（`solo_work_lite`），
    ///   之后由出口 fail-closed 走静态兜底；
    /// - 绝不能因为「别人那份内容更匹配」就跨过去读别人的清单。
    ///
    /// 反例（改坏会红）：先按 function 全局筛候选、再找 `prefer_uid` ⇒ 会选中别的 uid。
    #[test]
    fn select_key_never_crosses_uid_even_when_other_uid_matches_function() {
        let other_code = r#"{"chat_v3":[{"name":"other-uid-model"}]}"#;
        let mine_work = r#"{"solo_work_lite":[{"name":"my-model"}]}"#;
        // 别人的键 rowid 在前，且内容正好是 TraeMerged 要的 chat_v3。
        let other_key = format!("9200000000000002_{MODEL_LIST_KEY_SUFFIX}");
        let my_key = format!("9200000000000001:{MODEL_LIST_KEY_SUFFIX}");
        let root = temp_user_data(&[
            (other_key.as_str(), other_code),
            (my_key.as_str(), mine_work),
        ]);

        let list = read_dir_model_list(&root, TraeVariant::TraeMerged, Some("9200000000000001"))
            .expect("读库不该失败")
            .expect("同 uid 有清单就必须读到它");
        assert_eq!(
            list.uid.as_deref(),
            Some("9200000000000001"),
            "必须仍属于当前 uid，不能读到别人的缓存"
        );
        assert_eq!(
            list.groups[0].function, "solo_work_lite",
            "同 uid 内没有目标分组时回退该 uid 的第一条（再由出口 fail-closed）"
        );
        assert_eq!(list.groups[0].models[0].name, "my-model");
        cleanup(&root);

        // 当前 uid 在库里一条清单都没有 ⇒ `None`（宁可读不到，也不借别人的）。
        let root = temp_user_data(&[(other_key.as_str(), other_code)]);
        assert!(
            read_dir_model_list(&root, TraeVariant::TraeMerged, Some("9200000000000001"))
                .expect("读库不该失败")
                .is_none(),
            "不得跨 uid 回退到别人的清单"
        );
        cleanup(&root);
    }

    /// 「读不到」是**正常状态**（`Ok(None)`），不是错误 —— 上层据此继续试别的候选目录。
    #[test]
    fn absent_key_or_db_yields_none_not_error() {
        // 库在、但没有本键。
        let root = temp_user_data(&[("aha.account", "{}")]);
        assert!(read_dir_model_list(&root, TraeVariant::TraeWork, None)
            .expect("不该报错")
            .is_none());
        cleanup(&root);

        // 库都不在。
        let empty = std::env::temp_dir().join(format!(
            "buddy-switch-model-list-empty-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&empty).expect("建临时目录");
        assert!(read_dir_model_list(&empty, TraeVariant::TraeWork, None)
            .expect("不该报错")
            .is_none());
        cleanup(&empty);
    }

    /// 键在、但内容解析不出分组 ⇒ 同样算「没有清单」（宁可显示空态，也不显示半截脏数据）。
    #[test]
    fn unparsable_value_yields_none() {
        let key = format!("7000000000000001:{MODEL_LIST_KEY_SUFFIX}");
        for raw in ["not json", "[]", "{}", r#"{"solo_work_lite":[]}"#] {
            let root = temp_user_data(&[(key.as_str(), raw)]);
            assert!(
                read_dir_model_list(&root, TraeVariant::TraeWork, None)
                    .expect("不该报错")
                    .is_none(),
                "内容 {raw:?} 应当被视为「没有清单」"
            );
            cleanup(&root);
        }
    }

    /// ★★ 护栏：**第三方 / 自定义路由**条目必须被标出来（`provider` 非空或 `custom_model_id` 有值）。
    ///
    /// 网关发给上游的是 `config_name` / `model_name` 这套字段，对这类条目**无效** ——
    /// 实测 `openrouter//stealth/ox-alpha`（`provider = "openrouter"`）在 `solo_work_lite`
    /// 下被上游 `4001` 拒。漏标 ⇒ 它会进对外清单，成为又一个「看得见、调不动」。
    #[test]
    fn parse_model_marks_third_party_routes_as_bypass() {
        let raw = r#"{
            "g": [
                {"name":"openrouter//stealth/ox-alpha","provider":"openrouter","custom_model_id":"2445846658"},
                {"name":"custom-with-id","provider":"","custom_model_id":" 42 "},
                {"name":"blank-provider","provider":"   ","custom_model_id":null},
                {"name":"normal","provider":"","custom_model_id":null}
            ]
        }"#;
        let groups = parse_groups(raw);
        let models = &groups[0].models;
        assert!(models[0].is_bypass, "provider 非空 ⇒ bypass");
        assert!(
            models[1].is_bypass,
            "custom_model_id 非空（含空白）⇒ bypass"
        );
        assert!(!models[2].is_bypass, "provider 全空白 ⇒ 不是 bypass");
        assert!(!models[3].is_bypass, "两者都空 ⇒ 正常条目");
    }

    /// ★ issue #154 A02：`max_tokens` 必须解析（此前被丢弃 ⇒ 网关只能发死值）。
    #[test]
    fn parse_model_reads_max_tokens() {
        let raw = r#"{"chat_v3":[
            {"name":"deepseek-v4.1-pro","max_tokens":64000,"prompt_max_tokens":936000},
            {"name":"no-budget"},
            {"name":"string-budget","max_tokens":"32000"}
        ]}"#;
        let groups = parse_groups(raw);
        let models = &groups[0].models;
        assert_eq!(models[0].max_tokens, Some(64_000));
        assert_eq!(models[0].prompt_max_tokens, Some(936_000));
        assert_eq!(models[1].max_tokens, None, "未声明 ⇒ None（不是 0）");
        assert_eq!(models[2].max_tokens, Some(32_000), "数字字符串同样认");
    }

    /// ★ issue #154 C04：`config_source` 只做**证据采集**（原样解析、不参与过滤）。
    ///
    /// 审计称 `2` = 企业 seat 内置模型，但本仓无企业账号、无样本验证 ⇒ 解析出来即可，
    /// 任何「按 config_source 过滤」的判定必须等真机证据（见审计 §C04）。
    #[test]
    fn parse_model_reads_config_source_as_evidence_only() {
        let raw = r#"{"chat_v3":[
            {"name":"enterprise-builtin","config_source":2},
            {"name":"string-source","config_source":"2"},
            {"name":"no-source"},
            {"name":"bad-source","config_source":"enterprise"}
        ]}"#;
        let groups = parse_groups(raw);
        let models = &groups[0].models;
        assert_eq!(models[0].config_source, Some(2));
        assert_eq!(models[1].config_source, Some(2), "数字字符串同样认");
        assert_eq!(models[2].config_source, None, "未下发 ⇒ None（不是 0）");
        assert_eq!(models[3].config_source, None, "脏值 ⇒ None");
        // 关键：解析出来**不影响**是否被当第三方路由过滤（本轮不接线语义）。
        assert!(!models[0].is_bypass);
    }

    /// ★ 护栏：脏值一律归一，**绝不让非字符串传到展示层**（本仓踩过 React 白屏）。
    #[test]
    fn parse_groups_normalizes_dirty_entries() {
        let raw = r#"{
            "solo_work_lite": [
                {"name":"good","display_name":123,"is_default":"yes","is_beta":null,
                 "context_window_size":{"default":"1024"},"prompt_max_tokens":"2048"},
                {"name":"   "},
                {"display_name":"no-name"}
            ],
            "broken": "not-an-array",
            "empty": []
        }"#;
        let groups = parse_groups(raw);
        assert_eq!(groups.len(), 1, "只有 solo_work_lite 有有效条目");

        let model = &groups[0].models[0];
        assert_eq!(model.name, "good");
        assert_eq!(
            model.display_name, "good",
            "非字符串 display_name 必须回落 name"
        );
        assert!(!model.is_default, "非布尔 is_default 必须回落 false");
        assert!(!model.is_beta);
        assert_eq!(model.model_type, "", "缺失的字符串字段回落空串");
        assert_eq!(model.context_window, Some(1024), "数字字符串要能解析");
        assert_eq!(model.prompt_max_tokens, Some(2048));

        assert!(parse_groups("not json").is_empty());
        assert!(parse_groups("[1,2,3]").is_empty(), "顶层不是对象 ⇒ 空结果");
    }

    /// ★ issue #65：思考档位 + 积分倍率必须从客户端清单里读出来。
    ///
    /// 三种「档位」形态要能区分（`supported` / `unsupported` / `unknown`）——
    /// 把 `unknown` 混成 `unsupported` 会让 TraeWork 侧（实测 22 条只有 1 条带档位）
    /// 看着像「全都不支持思考」，而真相是这条程序位没下发。
    ///
    /// 变异：`parse_thinking` 的缺失分支返回 `Unsupported` ⇒ 第一条断言红；
    /// 用 `as_i64` 读 `rate` ⇒ `0.2` 变 `None` ⇒ 第二条红。
    #[test]
    fn parse_model_reads_thinking_and_consumption_rate() {
        let raw = r#"{
            "solo_agent": [
                {"name":"with-thinking","reasoning_effort_config":
                    {"support_thinking":true,"options":["light","high"],"default_level":"high"},
                 "features":{"consumption_rate":{"enable":true,"data":{"rate":0.2}}}},
                {"name":"no-thinking","reasoning_effort_config":{"support_thinking":false},
                 "features":{"consumption_rate":{"enable":true,"data":{"rate":0.06}}}},
                {"name":"no-config","features":{"consumption_rate":{"enable":true,"data":{"rate":"0.83"}}}},
                {"name":"no-features"}
            ]
        }"#;
        let groups = parse_groups(raw);
        let models = &groups[0].models;

        assert_eq!(models[0].efforts, vec!["light", "high"]);
        assert_eq!(models[0].default_effort.as_deref(), Some("high"));
        assert_eq!(models[0].thinking, ThinkingSupport::Supported);
        assert_eq!(models[0].credits_rate, Some(0.2));

        assert!(models[1].efforts.is_empty());
        assert!(models[1].default_effort.is_none());
        assert_eq!(
            models[1].thinking,
            ThinkingSupport::Unsupported,
            "support_thinking:false ⇒ 明确不支持"
        );
        assert_eq!(models[1].credits_rate, Some(0.06));

        assert_eq!(
            models[2].thinking,
            ThinkingSupport::Unknown,
            "整块缺失 ⇒ 未下发（不是「不支持」）"
        );
        assert_eq!(models[2].credits_rate, Some(0.83), "数字字符串倍率也要认");

        assert_eq!(models[3].thinking, ThinkingSupport::Unknown);
        assert_eq!(models[3].credits_rate, None, "没下发就是 None，不编");
    }

    /// 默认档不在可选集里 ⇒ 丢弃（否则界面会显示一个传了就被降级的档位）。
    #[test]
    fn parse_model_drops_default_level_outside_options() {
        let raw = r#"{"g":[{"name":"m","reasoning_effort_config":
            {"support_thinking":true,"options":["low"],"default_level":"max"}}]}"#;
        let groups = parse_groups(raw);
        assert!(groups[0].models[0].default_effort.is_none());
    }

    /// 测试辅助：把多分组 JSON 拍平成模型列表。
    fn models_from_raw(raw: &str) -> Vec<ClientModel> {
        parse_groups(raw)
            .into_iter()
            .flat_map(|group| group.models)
            .collect()
    }

    /// ★ issue #154 B01：`context_window_tokens` 对象两档（chat_v3 形态）必须解析；
    /// 裸数字（旧夹具）与全 null 对象也要容错。
    #[test]
    fn parse_model_reads_context_window_tokens_object() {
        let raw = r#"{"chat_v3":[
            {"name":"deepseek","context_window_tokens":{"dev":116000,"max":1000000}},
            {"name":"legacy-int","context_window_tokens":200000},
            {"name":"empty-obj","context_window_tokens":{"dev":null,"max":null}}
        ]}"#;
        let models = models_from_raw(raw);
        assert_eq!(
            models[0].context_window_tokens.as_ref().unwrap().dev,
            Some(116_000)
        );
        assert_eq!(
            models[0].context_window_tokens.as_ref().unwrap().max,
            Some(1_000_000)
        );
        assert_eq!(
            models[1].context_window_tokens.as_ref().unwrap().dev,
            Some(200_000)
        );
        assert!(
            models[2].context_window_tokens.is_none(),
            "两档都缺 ⇒ None，不造空壳"
        );
    }

    /// ★ issue #154 B01：`context_window_size`（solo）与 `context_window_tokens`（chat_v3）
    /// 两者都读到时的取舍：`tokens.dev/max` 优先，缺失回落 `context_window(_max)`，
    /// 都没有则 `None`（不许用 0 代替未知）。
    #[test]
    fn effective_context_window_prefers_tokens_over_size() {
        let both = models_from_raw(
            r#"{"g":[{"name":"m",
            "context_window_size":{"default":256000,"max":512000},
            "context_window_tokens":{"dev":116000,"max":1000000}}]}"#,
        );
        let model = &both[0];
        assert_eq!(
            model.context_window,
            Some(256_000),
            "原始 size 读法保留（兼容 solo）"
        );
        assert_eq!(
            model.effective_context_window(),
            Some(116_000),
            "tokens.dev 优先"
        );
        assert_eq!(
            model.effective_context_window_max(),
            Some(1_000_000),
            "tokens.max 优先"
        );

        let solo = models_from_raw(
            r#"{"g":[{"name":"s","context_window_size":{"default":168000,"max":null}}]}"#,
        );
        assert_eq!(solo[0].effective_context_window(), Some(168_000));
        assert_eq!(solo[0].effective_context_window_max(), None);

        let none = models_from_raw(r#"{"g":[{"name":"n"}]}"#);
        assert_eq!(none[0].effective_context_window(), None);
        assert_eq!(none[0].effective_context_window_max(), None);
    }

    /// ★ issue #154 B01：`status / usage / is_custom_model / provider / display_contact_config`
    /// 全部解析；缺失一律 `None`/`false`。
    #[test]
    fn parse_model_reads_b01_status_usage_custom_provider_contact() {
        let raw = r#"{"chat_v3":[{
            "name":"ent","status":false,"usage":"chat_completion",
            "is_custom_model":true,"provider":"openrouter",
            "display_contact_config":{"access":{"data":{"identity_list":[2,3]}}}
        }]}"#;
        let model = &models_from_raw(raw)[0];
        assert_eq!(model.status, Some(false));
        assert_eq!(model.usage.as_deref(), Some("chat_completion"));
        assert!(model.is_custom_model);
        assert_eq!(model.provider.as_deref(), Some("openrouter"));
        assert_eq!(plan_identities_of(model), vec![2, 3]);

        let missing = &models_from_raw(r#"{"g":[{"name":"x"}]}"#)[0];
        assert_eq!(missing.status, None);
        assert_eq!(missing.usage, None);
        assert!(!missing.is_custom_model);
        assert_eq!(missing.provider, None);
        assert!(missing.display_contact_config.is_none());
    }

    /// ★ issue #154 B01：读不到套餐（`None`）或空切片 ⇒ 原样返回全部，绝不误杀。
    #[test]
    fn filter_by_plan_none_and_empty_return_all() {
        let models = models_from_raw(
            r#"{"g":[
                {"name":"a","display_contact_config":{"access":{"data":{"identity_list":[2]}}}},
                {"name":"b"}
            ]}"#,
        );
        assert_eq!(filter_by_plan(models.clone(), None).len(), 2);
        assert_eq!(filter_by_plan(models, Some(&[])).len(), 2);
    }

    /// ★ issue #154 B01：有套餐时按 `identity_list` 过滤；命中保留、无声明 fail-open 保留、
    /// 明确不匹配的剔除。
    #[test]
    fn filter_by_plan_some_keeps_matching_and_unmarked_drops_nonmatching() {
        let models = models_from_raw(
            r#"{"g":[
            {"name":"pro","display_contact_config":{"access":{"data":{"identity_list":[2]}}}},
            {"name":"ultra","display_contact_config":{"access":{"data":{"identity_list":[3]}}}},
            {"name":"free","display_contact_config":{"access":{"data":{"identity_list":[0]}}}},
            {"name":"unmarked"}
        ]}"#,
        );
        let kept = filter_by_plan(models, Some(&[2]));
        let names: Vec<&str> = kept.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["pro", "unmarked"],
            "命中套餐保留；无 identity_list 的未声明条目 fail-open；不匹配的 [3]/[0] 剔除"
        );
    }

    /// `identity_list` 元素为对象（`{"identity":5}`）或放在顶层时也要能抽取。
    #[test]
    fn filter_by_plan_parses_object_identity_and_top_level_list() {
        let models = models_from_raw(
            r#"{"g":[
            {"name":"obj","display_contact_config":{"access":{"data":{"identity_list":[{"identity":5}]}}}},
            {"name":"toplevel","display_contact_config":{"identity_list":[100]}}
        ]}"#,
        );
        let lite = filter_by_plan(models.clone(), Some(&[5]));
        assert_eq!(
            lite.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
            vec!["obj"]
        );
        let express = filter_by_plan(models, Some(&[100]));
        assert_eq!(
            express.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
            vec!["toplevel"]
        );
    }

    /// 脏 `identity_list`（字符串/未知对象键）解析不出标识 ⇒ 保守保留，不误杀。
    #[test]
    fn filter_by_plan_malformed_identity_list_fails_open() {
        let models = models_from_raw(
            r#"{"g":[{"name":"dirty","display_contact_config":
                {"access":{"data":{"identity_list":["x",{"foo":1}]}}}}]}"#,
        );
        let kept = filter_by_plan(models, Some(&[2]));
        assert_eq!(kept.len(), 1, "解析不出任何套餐标识 ⇒ 保守保留");
    }

    /// ★ issue #154 C04：`config_source=2` 只挂「企业内置」标记，**不参与过滤**；
    /// 1/3/缺失都不是企业内置。
    #[test]
    fn enterprise_builtin_flag_only_for_config_source_2() {
        let models = models_from_raw(
            r#"{"g":[
                {"name":"ent","config_source":2},
                {"name":"personal","config_source":3},
                {"name":"builtin","config_source":1},
                {"name":"missing"}
            ]}"#,
        );
        assert!(models[0].is_enterprise_builtin());
        assert!(!models[1].is_enterprise_builtin());
        assert!(!models[2].is_enterprise_builtin());
        assert!(!models[3].is_enterprise_builtin());

        // 只挂 flag：套餐过滤不得因 config_source 剔除企业内置模型（无 identity 声明 ⇒ fail-open）。
        let kept = filter_by_plan(models, Some(&[0]));
        assert_eq!(kept.len(), 4, "config_source=2 只挂标记，不参与套餐过滤");
    }

    /// ★ issue #154 B01/C04：本机真实形态 `features.access.data.identity_list` 必须被解析，
    /// 并能喂给 `filter_by_plan`（审计写的 display_contact_config 路径在本机为空）。
    #[test]
    fn parse_model_reads_features_access_identity_list() {
        let models = models_from_raw(
            r#"{"g":[{
                "name":"real",
                "features":{"access":{"data":{"identity_list":[0,5,1,2,3,100]}}}
            }]}"#,
        );
        let model = &models[0];
        assert_eq!(plan_identities_of(model), vec![0, 5, 1, 2, 3, 100]);
        assert!(
            model.display_contact_config.is_some(),
            "归一化后统一落到 display_contact_config 供抽取/诊断"
        );

        let kept_free = filter_by_plan(models.clone(), Some(&[0]));
        assert_eq!(kept_free.len(), 1, "Free(0) 命中该模型的 identity_list");
        let kept_other = filter_by_plan(models, Some(&[999]));
        assert_eq!(
            kept_other.len(),
            0,
            "有明确 identity_list 且与账号套餐无交集 ⇒ 剔除（不是 fail-open）"
        );
    }

    /// display 路径与 features 路径同时存在时：display 优先、features 补集、去重保序，
    /// 且原始 `display_contact_config` 的其它键原样保留。
    #[test]
    fn parse_contact_config_merges_display_and_features_identity_lists() {
        let models = models_from_raw(
            r#"{"g":[{
                "name":"both",
                "display_contact_config":{"access":{"data":{"identity_list":[2]}},"keep":true},
                "features":{"access":{"data":{"identity_list":[3,2]}}}
            }]}"#,
        );
        let model = &models[0];
        assert_eq!(plan_identities_of(model), vec![2, 3]);
        let dcc = model.display_contact_config.as_ref().unwrap();
        assert_eq!(dcc["keep"], true, "原始 display_contact_config 其它键保留");
    }

    /// ★ issue #154 C04 schema：企业字段原样解析（不校验内部结构、不发起请求）。
    #[test]
    fn enterprise_schema_extractors_preserve_raw_fields() {
        let value = serde_json::json!({
            "enterprise_custom_hyper_params": {"foo": 1},
            "model_detail_list": [{"model_name": "m", "max_tokens": 1000}]
        });
        assert_eq!(enterprise_custom_hyper_params(&value).unwrap()["foo"], 1);
        assert_eq!(model_detail_list(&value).len(), 1);

        let empty = serde_json::json!({});
        assert!(enterprise_custom_hyper_params(&empty).is_none());
        assert!(model_detail_list(&empty).is_empty());
    }

    /// 三个 function 视图的上游夹具：同名/异名模型分属不同组，用于钉死「跨组不泄漏」。
    fn upstream_multi_function_fixture() -> Value {
        serde_json::json!({
            "function_configs": [
                {"function": "chat_v3", "config_info_list": [
                    {"config_name": "chat-model", "context_window_tokens": {"dev": 116000}}
                ]},
                {"function": "solo_work_lite", "config_info_list": [
                    {"config_name": "work-model", "context_window_tokens": {"dev": 168000}}
                ]},
                {"function": "builder", "config_info_list": [
                    {"config_name": "builder-model", "context_window_tokens": {"dev": 128000}}
                ]}
            ]
        })
    }

    fn group_model_names(list: &ClientModelList, function: &str) -> Vec<String> {
        list.groups
            .iter()
            .find(|group| group.function == function)
            .unwrap_or_else(|| panic!("缺少分组 {function}"))
            .models
            .iter()
            .map(|model| model.name.clone())
            .collect()
    }

    /// ★ P2-3：直连出口必须保留上游真实 function 分组，且各组模型互不串组
    /// （旧实现把全部 function 拍平塞进一个硬编码 `chat_v3` 组，TraeWork 找不到
    /// `solo_work_lite`，chat_v3 组里还混进 work/builder 模型）。
    #[test]
    fn from_upstream_preserves_groups_and_never_leaks_across_functions() {
        let raw = upstream_multi_function_fixture();
        let groups = super::super::model_list_upstream::parse_detail_groups(&raw);
        assert_eq!(groups.len(), 3, "夹具应解析出 3 个 function 组");

        // TraeWork：主程序位 = solo_work_lite。
        let work = ClientModelList::from_upstream(
            TraeVariant::TraeWork,
            groups.clone(),
            0,
            "test".to_string(),
        );
        assert_eq!(
            work.source,
            super::super::model_list_upstream::SOURCE_UPSTREAM
        );
        assert_eq!(
            work.groups
                .iter()
                .map(|g| g.function.as_str())
                .collect::<Vec<_>>(),
            vec!["chat_v3", "solo_work_lite", "builder"],
            "分组顺序与上游一致，其余 function 原样保留"
        );
        assert_eq!(
            group_model_names(&work, "solo_work_lite"),
            vec!["work-model"]
        );
        assert_eq!(group_model_names(&work, "chat_v3"), vec!["chat-model"]);
        assert_eq!(group_model_names(&work, "builder"), vec!["builder-model"]);
        // 跨组不泄漏：solo_work_lite 组不得混入 chat_v3/builder 的模型，反之亦然。
        assert!(
            !group_model_names(&work, "solo_work_lite").contains(&"chat-model".to_string()),
            "solo_work_lite 组不得泄漏 chat_v3 模型"
        );
        assert!(
            !group_model_names(&work, "chat_v3").contains(&"work-model".to_string()),
            "chat_v3 组不得泄漏 solo_work_lite 模型"
        );
        assert!(
            work.groups
                .iter()
                .any(|g| g.function == "solo_work_lite" && g.models.len() == 1),
            "TraeWork 必须有独立的 solo_work_lite 组，而不是只有一个 chat_v3 组"
        );

        // TraeMerged：主程序位 = chat_v3；solo_work_lite 等其它组仍原样保留。
        let merged =
            ClientModelList::from_upstream(TraeVariant::TraeMerged, groups, 0, "test".to_string());
        assert_eq!(group_model_names(&merged, "chat_v3"), vec!["chat-model"]);
        assert_eq!(
            group_model_names(&merged, "solo_work_lite"),
            vec!["work-model"]
        );
        assert_eq!(group_model_names(&merged, "builder"), vec!["builder-model"]);
        assert!(
            merged.groups.iter().any(|g| g.function == "solo_work_lite"),
            "非主 function 组（solo_work_lite）必须原样保留，不得被改名/吞并"
        );
    }

    /// ★ P2-3：变体主程序位分组按 [`TraeVariant::function`] 归一到权威字面量
    /// （TraeWork→solo_work_lite、TraeMerged→chat_v3），大小写漂移也能纠正；
    /// 非主组不被改名。
    #[test]
    fn from_upstream_maps_variant_primary_group_to_canonical_function() {
        let work_raw = serde_json::json!({
            "function_configs": [
                {"function": "SOLO_WORK_LITE", "config_info_list": [
                    {"config_name": "work-model"}
                ]},
                {"function": "builder", "config_info_list": [
                    {"config_name": "builder-model"}
                ]}
            ]
        });
        let work_groups = super::super::model_list_upstream::parse_detail_groups(&work_raw);
        let work = ClientModelList::from_upstream(
            TraeVariant::TraeWork,
            work_groups,
            0,
            "test".to_string(),
        );
        assert!(
            work.groups.iter().any(|g| g.function == "solo_work_lite"),
            "TraeWork 主组必须归一为 solo_work_lite"
        );
        assert!(
            work.groups.iter().any(|g| g.function == "builder"),
            "非主组 builder 原样保留（不做大小写归一）"
        );

        let merged_raw = serde_json::json!({
            "function_configs": [
                {"function": "CHAT_V3", "config_info_list": [
                    {"config_name": "chat-model"}
                ]}
            ]
        });
        let merged_groups = super::super::model_list_upstream::parse_detail_groups(&merged_raw);
        let merged = ClientModelList::from_upstream(
            TraeVariant::TraeMerged,
            merged_groups,
            0,
            "test".to_string(),
        );
        assert!(
            merged.groups.iter().any(|g| g.function == "chat_v3"),
            "TraeMerged 主组必须归一为 chat_v3"
        );
    }

    #[test]
    fn is_gateway_servable_filters_offline_nonchat_and_custom_slots() {
        let raw = r#"{"chat_v3":[
            {"name":"ok-explicit","status":true,"usage":"chat_completion","config_switch":true,"config_source":1},
            {"name":"ok-omitted"},
            {"name":"off-status","status":false,"usage":"chat_completion"},
            {"name":"invisible","is_invisible_to_user":true,"usage":"chat_completion"},
            {"name":"switch-bool","config_switch":false},
            {"name":"switch-num","config_switch":0},
            {"name":"switch-str","config_switch":"off"},
            {"name":"switch-obj","config_switch":{"enable":false}},
            {"name":"non-chat","usage":"embedding"},
            {"name":"custom-flag","is_custom_model":true},
            {"name":"provider-bypass","provider":"openrouter"},
            {"name":"custom-slot","config_source":3}
        ]}"#;
        let parsed = parse_groups(raw);
        let servable: Vec<&str> = parsed[0]
            .models
            .iter()
            .filter(|m| m.is_gateway_servable())
            .map(|m| m.name.as_str())
            .collect();
        assert_eq!(servable, vec!["ok-explicit", "ok-omitted"]);

        let key = format!("7100000000000001_{MODEL_LIST_KEY_SUFFIX}");
        let root = temp_user_data(&[(key.as_str(), raw)]);
        let loaded = read_dir_model_list(&root, TraeVariant::TraeMerged, Some("7100000000000001"))
            .expect("读库不该失败")
            .expect("应当读到清单");
        let names: Vec<&str> = loaded.groups[0]
            .models
            .iter()
            .map(|m| m.name.as_str())
            .collect();
        assert_eq!(names, vec!["ok-explicit", "ok-omitted"]);
        assert_eq!(loaded.servable_names, vec!["ok-explicit", "ok-omitted"]);
        cleanup(&root);
    }

    #[test]
    fn same_uid_merges_sibling_keys_without_crossing_uid() {
        let solo_val = r#"{"solo_work_lite":[{"name":"solo-only"}]}"#;
        let ide_val = r#"{"chat_v3":[{"name":"chat-only"}]}"#;
        let other_val = r#"{"builder_v3":[{"name":"other-uid-model"}]}"#;
        let my_solo_key = format!("8100000000000001:{MODEL_LIST_KEY_SUFFIX}");
        let my_ide_key = format!("8100000000000001_{MODEL_LIST_KEY_SUFFIX}");
        let other_key = format!("8100000000000002_{MODEL_LIST_KEY_SUFFIX}");
        let root = temp_user_data(&[
            (my_solo_key.as_str(), solo_val),
            (my_ide_key.as_str(), ide_val),
            (other_key.as_str(), other_val),
        ]);

        let list = read_dir_model_list(&root, TraeVariant::TraeMerged, Some("8100000000000001"))
            .expect("读库不该失败")
            .expect("应当读到清单");
        assert_eq!(list.uid.as_deref(), Some("8100000000000001"));
        assert!(list.groups.iter().any(|g| g.function == "chat_v3"));
        assert!(list.groups.iter().any(|g| g.function == "solo_work_lite"));
        assert!(!list.groups.iter().any(|g| g.function == "builder_v3"));
        assert!(list.servable_names.contains(&"chat-only".to_string()));
        assert!(list.servable_names.contains(&"solo-only".to_string()));
        assert!(!list.servable_names.contains(&"other-uid-model".to_string()));
        cleanup(&root);
    }
}
