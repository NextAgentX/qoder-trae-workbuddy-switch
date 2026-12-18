//! OpenAI 请求体 → Trae `llm_utils_chat` 请求体改写。
//!
//! 上游不是 OpenAI 兼容端点，它要求一组**固定字段**（`config_name` / `model_name` /
//! `function` / `workspace_id` …）。本模块负责把标准 OpenAI 请求「翻译」过去，
//! 并顺手修掉几个上游不接受、但 OpenAI 客户端普遍会发的形态。
//!
//! ## 三处必须改写的形态
//!
//! 1. `content` 只接受**数组**形态（`[{"type":"text","text":…}]`），字符串会被拒。
//! 2. `tools[].function.parameters` 只接受 **JSON 字符串**，不接受对象。
//! 3. `assistant.tool_calls[].function` 要改成 `function_call`（历史消息回传时）。
//!
//! ## 关于 `stream`
//!
//! 上游**只**支持流式。`stream: false` 的客户端请求由本网关在本地聚合
//! （见 [`super::sse::aggregate`]），而不是把 `stream` 关掉发给上游。

use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

use buddy_switch_core::modules::product::scope_of_trae_region;
use buddy_switch_core::modules::trae::model_list::{
    candidate_functions_for_model, filter_by_plan, servable_models_of, ClientModelList,
};
use buddy_switch_core::modules::trae::variant::TraeVariant;

use super::{function_for, ide_version, ide_version_code, TRAE_APP_ID, TRAE_DEFAULT_MODEL};

/// 模型名映射：`模型名 → (config_name, model_name)`。
///
/// ## 规则（2026-09-30 上游实测，issue #4）
///
/// - `config_name` = 客户端清单里的模型 `name`。本机实测 TraeWork 的 `solo_work_lite`
///   分组 **16/16 条** `config_name == name`（客户端 `state.vscdb` 的
///   `AI.agent.model.model_list_map` 里两个字段并存，可直接对照）。
/// - `model_name` = 该名字 **+ `__dev`**。实测 `glm-5.3-flash__dev` / `qwen3.8-flash__dev`
///   均通过；**去掉后缀直接 `code 4023 model is unknown`**。
///
/// ## 为什么默认是**派生**而不是回落默认模型
///
/// 改造前未知模型一律回落成 `DeepSeek-V4-Flash` —— 于是「传错名字也拿到 DeepSeek 的
/// 回答」，是本仓最难发现的一类错（既不报错、也不是用户要的模型）。派生之后：
/// 客户端清单里真实存在的模型**不必改代码就能用**；拼错的名字会收到上游明确的
/// `4023 / 4001`，而不是一个看起来正常的答案。
///
/// ## 这张表为什么还留着
///
/// 只留「名字与客户端清单不一致」的**历史别名 / 大小写归一**：老调用方仍在传
/// `deepseek-v4-flash`（客户端里早已改叫 `deepseek-v4.1-flash`），
/// `seed-code-pro-0430` 也是客户端早期用过的名字。删掉它们等于断老调用方。
/// **新增模型不需要改这里** —— 这正是本次要摆脱的维护方式。
pub fn model_config(model: &str) -> (String, String) {
    let name = model.trim();
    // 空名（配置里 `defaultModel` 被清空这类退化输入）用兜底默认模型派生，
    // 同样**不**回落成某个碰巧写死的模型。
    let name = if name.is_empty() {
        TRAE_DEFAULT_MODEL
    } else {
        name
    };

    let known = match name.to_lowercase().as_str() {
        "deepseek-v4-flash" => Some(("DeepSeek-V4-Flash", "deepseek_v4_flash__dev")),
        "deepseek-v4-flash-official" => Some((
            "DeepSeek-V4-Flash-Official",
            "DeepSeek-V4-Flash-Official__dev",
        )),
        "deepseek-v4-pro" => Some(("DeepSeek-V4-Pro", "deepseek_v4_pro__dev")),
        "glm-5.2" => Some(("glm-5.2", "glm-5.2__dev")),
        "glm-5.3" => Some(("glm-5.3", "glm-5.3__dev")),
        "doubao-seed-2.1-pro" | "seed-code-pro-0430" => {
            Some(("Doubao-Seed-2.1-Pro", "Doubao-Seed-2.1-Pro__dev"))
        }
        "doubao-seed-2.1-turbo" => Some(("Doubao-Seed-2.1-Turbo", "Doubao-Seed-2.1-Turbo__dev")),
        "kimi-k2.7-code" => Some(("kimi-k2.7-code", "kimi-k2.7-code__dev")),
        "minimax-m3" => Some(("minimax-m3", "minimax-m3__dev")),
        _ => None,
    };

    match known {
        Some((config_name, model_name)) => (config_name.to_string(), model_name.to_string()),
        None => (name.to_string(), format!("{name}__dev")),
    }
}

/// 网关对外暴露的模型清单（**静态兜底**，`/v1/models` 读不到客户端清单时才用）。
///
/// ## 内容口径（2026-09-30 逐条实测修正，不再是拍脑袋的常量）
///
/// 这份兜底清单**必须与实时路径（客户端 `solo_work_lite` 分组）口径一致**，
/// 否则客户端读不到时会对外宣传一批**调不动**的名字 —— 那正是 issue #4
/// 「看得见、调不动」的另一半。现在的构成：
///
/// 1. **客户端 `solo_work_lite` 分组的内容**（15 条）：即实时路径会返回的那批，
///    减去一条**实测被上游拒绝**的第三方路由条目（见下面清单里的说明）。
/// 2. **历史对外名**（6 条：`deepseek-v4-flash` / `deepseek-v4-pro` / `glm-5-turbo` /
///    `glm-5` / `sagitta` / `aquila`）：不在客户端清单里，但**逐个实测上游仍然接受**
///    （见 `routes.rs::tests::probe_traecode_model_names` 的 X1–X3、W1），
///    删掉等于断老调用方；`deepseek-v4-flash` 还是默认模型。
/// 3. **已剔除**：`doubao-seed-2.0-code`（属于 `solo_coder`，在 `solo_work_lite` 下
///    实测 `4001`）。
///
/// ⚠️ 改这里的名字**要同时看 [`model_config`]** —— 只有「与客户端清单不一致」的名字
/// 才需要在那张表里登记（例如 `deepseek-v4-flash` → `DeepSeek-V4-Flash`）；
/// 其余名字按**派生规则**发给上游（`config_name = 名字`、`model_name = 名字 + "__dev"`），
/// 正确与否**只能靠实测上游认哪个名字**，不能照抄客户端清单的显示名。
///
pub const MODEL_NAMES: &[&str] = &[
    // ---- 客户端 TraeWork 的 `solo_work_lite` 分组（16 条，逐条实测）----
    // 顺序与客户端清单一致（保序），内容按 `probe_work_list_names` 的实测结果取舍：
    // 13 条明确被上游接受、2 条推理模型首 token 慢（45s 内未回 metadata，但**没有**回
    // `event:error` —— 被拒的一律在首块就回错误），**1 条被明确拒绝**（见下）。
    "Doubao-Seed-Evolving",
    "Doubao-Seed-2.1-Pro",
    "Doubao-Seed-2.1-Turbo",
    "step-5-preview",
    "glm-5.3",
    "glm-5.2",
    "deepseek-v4.1-flash",
    "DeepSeek-V4-Flash-Official",
    "DeepSeek-V4-Pro-Official",
    "kimi-k3",
    "kimi-k2.7-code",
    "kimi-k2.6",
    "minimax-m3",
    "qwen3.8-max",
    "qwen-3.7-plus",
    // ⚠️ 客户端那份里还有第 16 条 `openrouter//stealth/ox-alpha`（`provider = "openrouter"`）
    // —— **实测被上游 `4001 param is invalid` 拒**，故**不列入**对外清单
    // （`servable_entries` 也按同一条规则把这类第三方路由条目过滤掉，两处口径一致）。
    // ---- 历史对外名：不在客户端清单里，但**实测上游仍然接受**，删掉会断老调用方 ----
    // `deepseek-v4-flash` 同时是 `TRAE_DEFAULT_MODEL`（默认模型），必须在清单里。
    "deepseek-v4-flash",
    "deepseek-v4-pro",
    "glm-5-turbo",
    "glm-5",
    "sagitta",
    "aquila",
];
/// 静态兜底清单的上下文窗口（客户端清单里取不到时沿用，保持既有形状不变）。
const DEFAULT_CONTEXT_LENGTH: i64 = 131_072;
/// Max 请求缺少回复预算时的兜底 `max_tokens`（issue #310：常见条目值 64000）。
const DEFAULT_MAX_MODE_REPLY_TOKENS: i64 = 64_000;

/// Max Mode 的窗口口径**不在代码里写死**，而是来自官方模型目录
/// （[`crate::trae::catalog`] 的 `context_window_tokens.{dev,max}`）。
///
/// ## 为什么不写常量表（issue #53 三版）
///
/// 各模型的上限并不相同：实测 `glm-5.3` 是 200k→1M，`mimo-v2.6-pro` 是 200k→981504，
/// `Doubao-Seed-2.1-Turbo` 上限与默认相同（256k）。任何「统一 1M」的假设都会虚报窗口。
///
/// ## ★ P1-1：请求侧判定用 **raw**，与 `/v1/models` 可见窗口解耦
///
/// 本函数只服务**请求侧** `is_max_mode` 判定（以及灰度 `max_mode_wire` 的
/// `prompt_max_tokens` 计算），因此走 [`crate::trae::catalog::context_raw_for`]：
/// 只要目录里真实的 `max > dev` 就认为该模型具备 Max Mode 通道，**不看 `widened`**
/// （生产 [`crate::trae::catalog::parse`] 恒置 `widened=false`，但 `max>dev` 是上游
/// 明确声明的 Max 上限，足以驱动请求侧注入）。
///
/// `/v1/models` 的对外可见窗口**不经过这里**：[`models_response_from`] 继续用收口的
/// [`crate::trae::catalog::context_for`]，`widened=false` 时只声明 `dev`，绝不把 raw
/// `max`（可能 1M）漏给客户端。两条口径不得混用。
///
/// 目录拉不到 ⇒ `None`（调用方不注入、不切 `__max`），**不猜数字**。
///
/// 该模型的 Max Mode 口径 `(dev, max)`；不支持 / 目录缺失 ⇒ `None`。
fn max_mode_window_for_function(
    variant: Option<TraeVariant>,
    function: &str,
    model: &str,
) -> Option<(i64, i64)> {
    let variant = variant?;
    // 请求侧唯一允许突破保守口径的地方：取目录原始 (dev, max)，不被 widened 收口。
    let (dev, max) = crate::trae::catalog::context_raw_for_function(variant, function, model)?;
    let dev = dev?;
    let max = max?;
    (max > dev).then_some((dev, max))
}

/// Max 请求侧的 `model_name`：把派生结果的 `__dev` 换成 `__max`。
///
/// 复用 [`model_config`] 的别名 / 大小写归一，只在后缀上做一次替换 ——
/// 这样历史别名（`deepseek-v4-flash` → `deepseek_v4_flash__dev`）也能正确得到
/// `deepseek_v4_flash__max`，而不是拼成 `deepseek-v4-flash__max`。
///
/// ⚠️ 与 `/v1/models` 的**影子条目无关**：清单里仍只有一条记录（issue #53 二版）。
fn max_model_name(model: &str) -> String {
    let (_, dev) = model_config(model);
    match dev.strip_suffix("__dev") {
        Some(base) => format!("{base}__max"),
        None => format!("{dev}__max"),
    }
}

/// 一条 `/v1/models` 条目。
///
/// `max_mode` 是**说明字段**（OpenAI 兼容客户端会忽略未知字段）：
/// `true` = 该模型支持 Max Mode（`context_length` 已按它自己的上限声明）。
///
/// ★ 图片能力（issue #101）：Trae 的客户端清单**只有** name / 上下文窗口，没有任何
/// 多模态字段 ⇒ `upstream = None`，能下发的只有用户在「模型」页手动指定的覆盖。
/// `scope = None`（静态兜底清单，没有变体上下文）时**不写任何能力字段** ——
/// 静态清单里的模型本来就只是「名字可能过时」的兜底，不该顺带断言能力。
fn model_entry(
    id: &str,
    context_length: i64,
    max_mode: bool,
    default_window: Option<i64>,
    max_window: Option<i64>,
    scope: Option<buddy_switch_core::modules::product::Scope>,
) -> Value {
    let mut value = json!({
        "id": id,
        "object": "model",
        "created": 1_753_600_000,
        "owned_by": "trae",
        // ★ 与 WB / Qoder 出口同一口径：对客户端声明的是**安全窗口**，
        //   不是目录里的满值（理由见 `routes::models::CLIENT_SAFE_CONTEXT_WINDOW`）。
        //   客户端拿满值算压缩阈值，会在越界之后才动手 ⇒ 上游 400 死锁。
        "context_length": crate::routes::models::client_safe_window_i64(context_length),
        // 两档原值：管理面据此**本地即时**切换显示，不必等重新取数（同样收窄）。
        "context_length_default": default_window
            .map(crate::routes::models::client_safe_window_i64),
        "context_length_max": max_window.map(crate::routes::models::client_safe_window_i64),
        "max_mode": max_mode,
    });
    if let (Some(scope), Some(object)) = (scope, value.as_object_mut()) {
        crate::model_capability::apply(object, scope, id, None);
    }
    value
}

/// 空清单响应体（上游未同步且本地无客户端缓存时返回空表，不再输出过时静态表）。
pub fn empty_models_response() -> Value {
    json!({ "object": "list", "data": [] })
}

/// `/v1/models` 的响应体（**静态兜底清单**，仅留作单测与兼容导出；真实出口不再使用）。
pub fn models_response() -> Value {
    models_response_from(
        MODEL_NAMES
            .iter()
            .map(|name| (*name, None, None))
            .collect::<Vec<_>>(),
        None,
        None,
        true,
    )
}

/// 静态兜底清单 + **禁用过滤**（仅兼容保留，不再作为 `/v1/models` 未加载兜底）。
pub fn models_response_filtered(
    disabled: &BTreeSet<String>,
    variant: Option<TraeVariant>,
    max_mode: bool,
) -> Value {
    models_response_from(
        MODEL_NAMES
            .iter()
            .map(|name| (*name, None, None))
            .collect::<Vec<_>>(),
        Some(disabled),
        variant,
        max_mode,
    )
}

/// `/v1/models` 的响应体 —— 按可对话 `function` 优先级链暴露真实可服务模型；
/// 拿不到任何可用模型时返回空列表 `data: []`（不再吐出过时静态表）。
pub fn models_response_for(
    variant: TraeVariant,
    disabled: &BTreeSet<String>,
    max_mode: bool,
) -> Value {
    let mut list = buddy_switch_core::modules::trae::model_list::read_client_model_list(variant);
    if list.groups.is_empty() {
        return empty_models_response();
    }

    let (plan_filter_enabled, plan_identity) = plan_filter_settings();
    apply_plan_filter(
        &mut list,
        variant,
        plan_filter_enabled,
        plan_identity.as_deref(),
    );

    let entries = servable_entries(&list, variant);
    if entries.is_empty() {
        eprintln!(
            "[trae-gateway] 模型清单没有可服务的对话分组或可用条目（variant={}，source={}，present={:?}）：返回空清单",
            variant.as_str(),
            list.source,
            list.groups
                .iter()
                .map(|group| group.function.as_str())
                .collect::<Vec<_>>()
        );
        return empty_models_response();
    }

    let mut response =
        models_response_from_functions(entries, Some(disabled), Some(variant), max_mode);
    // ★ issue #154 C02：档位宣传与注入同源开关；关闭时不写 `reasoning_effort` 档位对象。
    let advertise_efforts = crate::trae::effort::injection_enabled();
    annotate_response_entries_for_variant(&mut response, &list, Some(variant), advertise_efforts);
    response
}

/// 把套餐过滤应用到 `/v1/models` 出口的所有可对话 `function` 分组（issue #154 B01）。
fn apply_plan_filter(
    list: &mut ClientModelList,
    variant: TraeVariant,
    plan_filter_enabled: bool,
    plan_identity: Option<&[i64]>,
) {
    if !plan_filter_enabled {
        return;
    }
    let chat_fns = variant.chat_functions();
    for group in &mut list.groups {
        if chat_fns
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(&group.function))
        {
            let models = std::mem::take(&mut group.models);
            group.models = filter_by_plan(models, plan_identity);
        }
    }
}

/// 读取套餐过滤开关与账号套餐标识（issue #154 B01）。
///
/// `plan_filter` 默认关；关闭时不读取套餐身份。开启后，账号套餐标识本应来自
/// `ide_user_ent_usage` 权益接口 —— 该响应结构尚未经真实企业账号探针确认
/// （见 `docs/history/trae-plugin-audit-2026-12-07.md` §B01），在来源接通前返回 `None`，
/// 由 [`filter_by_plan`] 对 `None` fail-open（不剔除任何模型），绝不把「读不到权益」
/// 当成 Free 套餐误杀。这里不写死任何未验证 host、也不发起网络请求。
fn plan_filter_settings() -> (bool, Option<Vec<i64>>) {
    let state = <crate::trae::TraeGateway as crate::GatewayProduct>::shared_state();
    let enabled = state
        .config
        .try_read()
        .map(|config| config.plan_filter)
        .unwrap_or(false);
    if !enabled {
        return (false, None);
    }
    // TODO(issue #154 B01): 接通 ide_user_ent_usage 权益快照（探针实测字段后），
    // 当前账号套餐身份来源未验证，按 fail-open 传 None。
    (true, None)
}

/// 给 `/v1/models` 响应的每个条目补客户端清单里的附加字段（issue #127 / #154 C02/C04）。
///
/// - `reasoning_effort` 档位宣传受 `advertise_efforts` 控制（与注入同源，关闭不宣传）；
/// - `credits_rate` 从精确来源模型透传（管理面据此读倍率，不做推断）；
/// - `enterprise_builtin`：`config_source == 2` 时只挂标记（C04），**不做过滤 / 直连**。
#[cfg(test)]
fn annotate_response_entries(
    response: &mut Value,
    list: &ClientModelList,
    advertise_efforts: bool,
) {
    annotate_response_entries_for_variant(response, list, None, advertise_efforts);
}

fn annotate_response_entries_for_variant(
    response: &mut Value,
    list: &ClientModelList,
    variant: Option<TraeVariant>,
    advertise_efforts: bool,
) {
    let Some(data) = response.get_mut("data").and_then(Value::as_array_mut) else {
        return;
    };
    let prioritized = variant.map(|v| servable_models_of(&list.groups, v));
    for entry in data.iter_mut() {
        let Some(id) = entry.get("id").and_then(Value::as_str).map(str::to_string) else {
            continue;
        };
        crate::trae::effort::annotate_model_entry(entry, &id, list, advertise_efforts);
        let source = prioritized
            .as_ref()
            .and_then(|models| {
                models
                    .iter()
                    .find(|(_, model)| model.name == id)
                    .map(|(_, model)| *model)
            })
            .or_else(|| {
                list.groups
                    .iter()
                    .flat_map(|group| group.models.iter())
                    .find(|model| model.name == id)
            });
        if let Some(rate) = source.and_then(|model| model.credits_rate) {
            if let Some(record) = entry.as_object_mut() {
                record.insert("credits_rate".to_string(), serde_json::json!(rate));
            }
        }
        // ★ issue #154 C04：config_source=2 只挂企业内置 flag，不过滤、不直连。
        if source.is_some_and(|model| model.is_enterprise_builtin()) {
            if let Some(record) = entry.as_object_mut() {
                record.insert("enterprise_builtin".to_string(), Value::Bool(true));
            }
        }
    }
}

/// 按变体可对话 `function` 优先级链解析**可由网关对外服务的条目**，返回
/// `(模型名, 命中 function, 默认窗口, 上限窗口)`。
fn servable_entries(
    list: &ClientModelList,
    variant: TraeVariant,
) -> Vec<(&str, &'static str, Option<i64>, Option<i64>)> {
    servable_models_of(&list.groups, variant)
        .into_iter()
        .map(|(function, model)| {
            (
                model.name.as_str(),
                function,
                model.effective_context_window(),
                model.effective_context_window_max(),
            )
        })
        .collect()
}

fn models_response_from(
    entries: Vec<(&str, Option<i64>, Option<i64>)>,
    disabled: Option<&BTreeSet<String>>,
    variant: Option<TraeVariant>,
    max_mode: bool,
) -> Value {
    let default_fn = variant.map(TraeVariant::function).unwrap_or("");
    let mapped = entries
        .into_iter()
        .map(|(name, def, max)| (name, default_fn, def, max))
        .collect();
    models_response_from_functions(mapped, disabled, variant, max_mode)
}

fn models_response_from_functions(
    entries: Vec<(&str, &'static str, Option<i64>, Option<i64>)>,
    disabled: Option<&BTreeSet<String>>,
    variant: Option<TraeVariant>,
    max_mode: bool,
) -> Value {
    let allowed =
        |name: &str| disabled.is_none_or(|set| !crate::disabled_models::is_disabled_in(set, name));
    // 图片能力按**变体所属作用域**取（同区域两条程序位共用一份偏好，与禁用同一口径）。
    let scope = variant.map(|variant| scope_of_trae_region(variant.region()));
    let mut data: Vec<Value> = Vec::with_capacity(entries.len());
    for (name, function, default_window, entry_max_window) in entries {
        if !allowed(name) {
            continue;
        }
        // ★ issue #310：Max Mode 开启时，/v1/models 必须声明上游目录里的真实 max 档。
        //   此前这里用 gated 访问器，而生产 parse 恒置 widened=false ⇒ max 被压回 dev，
        //   客户端与模型页看到的上下文永远停在最低档，Max Mode 开关形同虚设。
        //   请求侧本来就按 raw 判定 is_max_mode，两侧现在口径一致。
        let catalog = variant.and_then(|variant| {
            crate::trae::catalog::context_raw_for_function(variant, function, name)
        });
        let dev = catalog
            .and_then(|(dev, _)| dev)
            .or(default_window)
            .unwrap_or(DEFAULT_CONTEXT_LENGTH);
        let max = catalog
            .and_then(|(_, max)| max)
            .or(entry_max_window)
            .filter(|max| *max > dev);
        // 开关开着才声明 max 并标 max_mode；关掉就按 dev（实际通道窗口）声明。
        let context_length = if max_mode { max.unwrap_or(dev) } else { dev };
        let max_mode_flag = max_mode && max.is_some();
        data.push(model_entry(
            name,
            context_length,
            max_mode_flag,
            Some(dev),
            max,
            scope,
        ));
    }
    json!({ "object": "list", "data": data })
}

/// 生成一个 UUID 形态的随机串（上游要求 `conversation_id` 等字段形如 UUID）。
fn uuid_like() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// 从 OpenAI 请求体提取「对话稳定标识原文」。
///
/// ## 优先级
///
/// 1. `prompt_cache_key` —— 客户端自带的提示词缓存键，同对话内天然稳定；
/// 2. `metadata.session_id` —— 部分客户端把自身会话号放在元数据里；
/// 3. **内容指纹**：`system` 提示 + 首条 `user` 消息一起拼串。
///    OpenAI 协议下多轮对话的历史在 `messages` 头部只增不改，
///    所以同一对话的多次请求哈希原文完全一致 —— 这就是「对话复用」的根基；
/// 4. `user` —— 客户端传入的终端用户标识，**只能垫底**。
///
/// ## 为什么 `user` 排在内容指纹之后（而不是之前）
///
/// `user` 在 OpenAI 协议里的语义是「稳定的终端用户标识」，很多客户端会填一个
/// **固定的安装 ID**（Cline / Continue 这类都是）。一旦让它优先，该客户端的
/// **全部对话会塌缩成同一个会话号** —— 跨对话同号比「每请求随机」更糟，
/// 也正是本设计要避免的特征。账号维度已由 `uid` 混入哈希承担，
/// `user` 只在完全取不到内容指纹（无消息 / 空消息）时兜底。
///
/// 返回 `None` 表示连指纹都拼不出，调用方退回随机 UUID。
fn conversation_identity_source(object: &Map<String, Value>) -> Option<String> {
    // 1-2：客户端自带标识，加类型前缀防止不同来源的值意外撞车。
    if let Some(value) = object
        .get("session_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Some(format!("session:{value}"));
    }
    if let Some(value) = object
        .get("conversation_id")
        .or_else(|| {
            object
                .get("metadata")
                .and_then(|metadata| metadata.get("conversation_id"))
                .or_else(|| {
                    object
                        .get("metadata")
                        .and_then(|metadata| metadata.get("conversationId"))
                })
        })
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Some(format!("conversation:{value}"));
    }
    for (prefix, field) in [
        ("cache_key:", "prompt_cache_key"),
        ("metadata:", "metadata"),
    ] {
        let raw = match field {
            // metadata 是对象，取其 session_id 子字段。
            "metadata" => object
                .get(field)
                .and_then(|metadata| metadata.get("session_id"))
                .and_then(Value::as_str),
            _ => object.get(field).and_then(Value::as_str),
        };
        if let Some(value) = raw.map(str::trim).filter(|value| !value.is_empty()) {
            return Some(format!("{prefix}{value}"));
        }
    }

    // 3：内容指纹。
    if let Some(fingerprint) = content_fingerprint(object) {
        return Some(fingerprint);
    }

    // 4：兜底 —— 固定安装 ID 类的 `user`。
    object
        .get("user")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| format!("user:{value}"))
}

/// 为没有显式会话标识的 Chat Completions 请求生成稳定、不可逆的选号身份。
/// 与上游会话 ID 使用相同的身份来源，避免同一对话因账号轮换而缓存冷启动。
pub(crate) fn conversation_sticky_identity(object: &Value) -> Option<String> {
    let source = conversation_identity_source(object.as_object()?)?;
    Some(stable_conversation_id(&source, "sticky:"))
}

/// Preserve a client session identity in the upstream Chat payload. Trae derives
/// provider session/project IDs from `session_id`, so header-only sessions must be
/// copied here before its body adapter generates those IDs.
pub(crate) fn set_session_id(body: &mut Value, identity: Option<&str>) {
    if let (Some(identity), Some(object)) = (identity, body.as_object_mut()) {
        let identity = identity.trim();
        if !identity.is_empty() {
            object.insert("session_id".into(), Value::String(identity.to_string()));
        }
    }
}

/// 内容指纹：首条 user 消息和它之前的 system/developer 指令。
///
/// 只取首轮指令和首条 user，而不是整段历史：多轮对话追加历史后仍稳定，
/// 同时不必扫描越来越长的历史数组。
///
/// 分段数组等复杂 `content` 整体序列化 —— 同客户端同请求形态下序列化结果稳定。
/// 返回 `None` 表示两段都取不到（无消息 / 空消息），交给调用方兜底。
fn content_fingerprint(object: &Map<String, Value>) -> Option<String> {
    let messages = object.get("messages")?.as_array()?;
    let mut instruction_texts: Vec<(String, String)> = Vec::new();
    let mut user_text: Option<String> = None;
    for message in messages {
        let (Some(role), Some(content)) = (
            message.get("role").and_then(Value::as_str),
            message.get("content"),
        ) else {
            continue;
        };
        let text = match content {
            Value::String(text) => Some(text.clone()),
            Value::Null => None,
            other => serde_json::to_string(other).ok(),
        };
        match (role, text) {
            ("system" | "developer", Some(text)) if user_text.is_none() => {
                instruction_texts.push((role.to_string(), text))
            }
            ("user", Some(text)) if user_text.is_none() => user_text = Some(text),
            _ => {}
        }
        if user_text.is_some() {
            break; // 首条 user 与前置项目指令已经足以区分会话。
        }
    }
    let mut parts = Vec::new();
    for (role, text) in instruction_texts {
        parts.push(format!("{role}:{}:{text}", text.len()));
    }
    if let Some(text) = user_text {
        parts.push(format!("user:{}:{text}", text.len()));
    }
    (!parts.is_empty()).then(|| parts.join("|"))
}

/// 由标识原文派生**稳定**的 UUID 形态会话号：SHA256 摘要前 16 字节 → UUID v4 位形。
///
/// `salt` 区分字段用途（`conv:` / `sess:` / `proj:` 各一把盐）：同一对话派生出
/// 三个互不相同、又各自稳定的 ID。手工置版本位 / 变体位，保证上游看到的
/// 仍是标准 v4 UUID 形态（上游只认这种形状）。
fn stable_conversation_id(source: &str, salt: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(salt.as_bytes());
    hasher.update(b"|");
    hasher.update(source.as_bytes());
    let digest = hasher.finalize();
    let mut bytes: [u8; 16] = digest[..16].try_into().expect("摘要必有 16 字节");
    bytes[6] = (bytes[6] & 0x0f) | 0x40; // 版本位 → v4
    bytes[8] = (bytes[8] & 0x3f) | 0x80; // 变体位 → RFC 4122
    uuid::Uuid::from_bytes(bytes).to_string()
}

/// 从 OpenAI 请求体读取模型名；缺失或空白时用 `default_model`。
pub fn model_of(body: &Value, default_model: &str) -> String {
    body.get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(default_model)
        .to_string()
}

/// 客户端是否要求流式响应。
pub fn wants_stream(body: &Value) -> bool {
    body.get("stream").and_then(Value::as_bool).unwrap_or(false)
}

/// 一条请求应注入的**条目级预算**（issue #154 A02）。
///
/// 三个字段全部来自客户端清单里「本程序位 `function` 分组下、同名条目」：
/// `max_tokens`（回复上限）、`prompt_max_tokens`（预算上限）、
/// `context_window_max`（Max 声明窗口）。
///
/// 取不到 / 条目不存在 ⇒ [`entry_budget_for`] 返回 `None`，调用方**显式降级**
/// 到历史值 `168000` —— 绝不把「没读到」当成「上游没有预算」而发 `null`。
#[derive(Debug, Clone, PartialEq)]
pub struct TraeEntryBudget {
    /// 该条目所属的 `function`（诊断用；应与 `function_for(variant)` 相同）。
    pub function: &'static str,
    /// 上游 `config_name`（由模型名派生，与 [`model_config`] 同源）。
    pub config_name: String,
    /// 上游 `model_name`（`…__dev` / `…__max`）。
    pub model_name: String,
    /// 该条目的回复上限（`max_tokens`）；`None` = 未声明，不注入。
    pub max_tokens: Option<i64>,
    /// 该条目的预算上限（`prompt_max_tokens`）；`None` = 未声明，回落 168000。
    pub prompt_max_tokens: Option<i64>,
    /// 该条目声明的上限上下文窗口（`context_window_max`），供 Max 语义使用。
    pub max_window: Option<i64>,
    /// 清单来源（`client-cache` / `upstream` / `missing`），只用于诊断。
    pub source: String,
}

/// 按 `variant + model` 从客户端清单取条目预算；读不到返回 `None`。
///
/// ⚠️ **同步**读 SQLite（`state.vscdb`）。异步上下文里必须放到 `spawn_blocking`，
/// 否则会卡住 tokio worker（本仓既有 `read_client_model_list` 也是同步的）。
///
/// ## 为什么只认「本程序位的那一组」
///
/// 同名模型在不同 `function` 下预算不同（实测 chat_v3 deepseek 为
/// `64000 / 936000`，solo_work_lite 为 `32000 / 168000`）—— 跨组取数会让
/// 「按条目发」变成「按另一条产品线的口径发」，比不发更危险。
/// 解析某个模型在当前变体下的候选对话 `function` 列表（按优先级去重）。
///
/// 清单为空或未命中时仍附带 `function_for(variant)` 作为历史别名/自定义调用兜底。
pub fn candidate_functions_for(variant: TraeVariant, model: &str) -> Vec<String> {
    let trimmed = model.trim();
    let list = buddy_switch_core::modules::trae::model_list::read_client_model_list(variant);
    let mut out: Vec<String> = candidate_functions_for_model(&list.groups, variant, trimmed)
        .into_iter()
        .map(str::to_string)
        .collect();
    let default_fn = function_for(variant);
    if !out
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(default_fn))
    {
        out.push(default_fn.to_string());
    }
    out
}

/// 按 `variant + model`（自动选择优先级最高的可用 `function`）从客户端清单取条目预算。
pub fn entry_budget_for(variant: TraeVariant, model: &str) -> Option<TraeEntryBudget> {
    let model = model.trim();
    if model.is_empty() {
        return None;
    }
    let list = buddy_switch_core::modules::trae::model_list::read_client_model_list(variant);
    let primary_fn = candidate_functions_for_model(&list.groups, variant, model)
        .into_iter()
        .next()
        .unwrap_or_else(|| function_for(variant));
    entry_budget_in_list(&list, variant, model, primary_fn)
}

/// 按显式指定 `function` 从客户端清单取条目预算。
pub fn entry_budget_for_function(
    variant: TraeVariant,
    model: &str,
    function: &str,
) -> Option<TraeEntryBudget> {
    let model = model.trim();
    if model.is_empty() {
        return None;
    }
    let list = buddy_switch_core::modules::trae::model_list::read_client_model_list(variant);
    entry_budget_in_list(&list, variant, model, function)
}

fn entry_budget_in_list(
    list: &ClientModelList,
    variant: TraeVariant,
    model: &str,
    function: &str,
) -> Option<TraeEntryBudget> {
    let canonical_fn = variant
        .chat_functions()
        .iter()
        .copied()
        .find(|candidate| candidate.eq_ignore_ascii_case(function))
        .unwrap_or_else(|| function_for(variant));
    let entry = list
        .groups
        .iter()
        .find(|group| group.function.eq_ignore_ascii_case(function))?
        .models
        .iter()
        .find(|candidate| candidate.name == model)?;
    let (config_name, model_name) = model_config(model);
    Some(TraeEntryBudget {
        function: canonical_fn,
        config_name,
        model_name,
        max_tokens: entry.max_tokens,
        prompt_max_tokens: entry.prompt_max_tokens,
        max_window: entry.context_window_max,
        source: list.source.clone(),
    })
}

/// 取请求体里的模型名（原始字节版本；解析失败回落 `default_model`）。
///
/// 路由层需要在 `prepare_*` 之前拿到模型名去查预算，但它手上只有 `&[u8]`。
pub fn requested_model(body: &[u8], default_model: &str) -> String {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|value| {
            value
                .get("model")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|model| !model.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| default_model.to_string())
}

/// 一次改写的可选策略（默认 = 历史行为）。
#[derive(Debug, Clone, Copy, Default)]
pub struct PrepareOptions {
    /// Max Mode 总开关（目录里 `max > dev` 的模型才真正生效）。
    pub max_mode: bool,
    /// 条目预算注入（灰度，见 [`prepare_llm_chat_body_with_options`]）。
    pub budget_inject: bool,
    /// Max Mode 的**请求侧改写**（issue #154 A02）：`model_name` 切 `__max`
    /// 并注入 `user_message_context`。独立开关，默认关（上游形态未验证）。
    pub max_mode_wire: bool,
}

/// 改写为 `llm_utils_chat` 请求体。
///
/// `variant` 决定 `function`（**按程序位分家**，见 [`super::function_for`]）——
/// 上游按 `function` 做白名单，写死一个会让另一条产品线的模型全部
/// `4001 param is invalid`（issue #4 的实测现场）。
///
/// `src` 不是合法 JSON 对象时原样返回（交给上游报错，而不是在这里吞掉）。
pub fn prepare_llm_chat_body(
    src: &[u8],
    variant: TraeVariant,
    default_model: &str,
    uid: &str,
    device_id: &str,
    machine_id: &str,
    max_mode: bool,
) -> Vec<u8> {
    prepare_llm_chat_body_with_options(
        src,
        variant,
        default_model,
        uid,
        device_id,
        machine_id,
        PrepareOptions {
            max_mode,
            budget_inject: false,
            max_mode_wire: false,
        },
        None,
    )
}

/// 同上，但可注入**条目级预算**与 Max 请求侧改写（issue #154 A02）。
///
/// 两个开关都关闭时与 [`prepare_llm_chat_body`] 逐字等价：
/// `prompt_max_tokens` 固定 168000、不注入 `max_tokens`、`model_name` 用 `__dev`。
///
/// ## 预算注入规则（仅在 `budget_inject` 时生效）
///
/// - `prompt_max_tokens`：条目值；条目未声明 ⇒ 回落 168000（历史值）。
/// - `max_tokens`：条目值；客户端入站也给了就**取较小者**（短请求不该被放大）；
///   条目未声明且入站也没有 ⇒ 不发（别猜）。
///
/// ## Max 请求侧（`max_mode_wire` + 目录判定为 Max）
///
/// `model_name` 切 `__max`，并注入
/// `user_message_context.model_info.prompt_max_tokens = 窗口上限 - 回复预算`。
/// 与 `/v1/models` 的 **`<id>-max` 影子条目无关**（issue #53 二版明确不恢复）。
///
/// ⚠️ `936000 / 64000`、`__max`、`user_message_context` 三项都只在数据库 / 插件
/// 文档里可证，**未经真机验证**（历史真机只验证过 168000；1M 被 4001 拒）。
/// 因此各自由灰度开关控制，默认关。
#[allow(clippy::too_many_arguments)]
pub fn prepare_llm_chat_body_with_options(
    src: &[u8],
    variant: TraeVariant,
    default_model: &str,
    uid: &str,
    device_id: &str,
    machine_id: &str,
    options: PrepareOptions,
    budget: Option<&TraeEntryBudget>,
) -> Vec<u8> {
    prepare_llm_chat_body_for_function(
        src,
        variant,
        default_model,
        uid,
        device_id,
        machine_id,
        options,
        budget,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn prepare_llm_chat_body_for_function(
    src: &[u8],
    variant: TraeVariant,
    default_model: &str,
    uid: &str,
    device_id: &str,
    machine_id: &str,
    options: PrepareOptions,
    budget: Option<&TraeEntryBudget>,
    function_override: Option<&str>,
) -> Vec<u8> {
    let max_mode = options.max_mode;
    let budget_enabled = options.budget_inject;
    let effective_function = function_override
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| function_for(variant));
    let mut body: Value = match serde_json::from_slice(src) {
        Ok(value) => value,
        Err(_) => return src.to_vec(),
    };
    let Some(object) = body.as_object_mut() else {
        return src.to_vec();
    };

    let tools_suppressed = normalize_tool_choice(object);
    normalize_messages(object, tools_suppressed);
    let identity_source = conversation_identity_source(object);
    normalize_tools(object);

    let model = object
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(default_model)
        .to_string();
    let max_mode = max_mode
        && max_mode_window_for_function(Some(variant), effective_function, &model).is_some();
    let max_mode_wire = max_mode && options.max_mode_wire;
    let (config_name, mut model_name) = model_config(&model);

    // 固定字段：覆盖客户端可能传来的同名值（上游只认这一套）。
    object.insert("config_name".into(), json!(config_name));
    object.insert("model_name".into(), json!(model_name.clone()));
    // 上游只支持流式；`stream:false` 由本网关本地聚合。
    object.insert("stream".into(), json!(true));
    object.insert("function".into(), json!(effective_function));
    // 会话三 ID：按「对话内容 + 账号」稳定派生（对话复用），取不到指纹才随机。
    // 同一对话的多次请求（含多轮追加历史）派生出相同的 ID，
    // 上游侧得以做路由亲和与提示词缓存；不同对话互不串号。
    // `uid` 必须混入哈希：两个账号发起内容相同的对话时，若只按内容派生
    // 会得到完全相同的 ID —— 跨账号同会话号是典型的风控特征。
    // 实测上游对任意 UUID 形态的值都接受（随机 v4 也一直通过）。
    let derive_id = |salt: &str| {
        identity_source
            .as_deref()
            .map(|source| stable_conversation_id(&format!("{source}|uid:{uid}"), salt))
            .unwrap_or_else(uuid_like)
    };
    object.insert("conversation_id".into(), json!(derive_id("conv:")));
    object.insert("user_id".into(), json!(uid));
    object.insert("session_id".into(), json!(derive_id("sess:")));
    object.insert("device_id".into(), json!(device_id));
    object.insert("machine_id".into(), json!(machine_id));
    object.insert("project_id".into(), json!(derive_id("proj:")));
    object.insert("workspace_id".into(), json!("e04cdd"));
    /* ★ issue #154 A02：预算按**条目**发（灰度开关，默认关）。
    历史口径：`prompt_max_tokens` 固定 168000 —— 实测（参考实现 2026-09-26 真机）
    `is_max_mode:true` + 168000 → 200；省略该字段 → `4001`（上游必填）；
    填 1M → `4001`（上游拒绝 1M 值）；且 168000 **不钳制**实际上下文。

    但客户端清单里每个条目都自带 `max_tokens` / `prompt_max_tokens`
    （实测 chat_v3 deepseek = 64000 / 936000，solo_work_lite = 32000 / 168000）——
    那才是该模型该用的值。开关关闭 / 没读到条目时**逐字保持 168000**，
    避免用未验证的数字替换已真机验证过的值。 */
    if budget_enabled {
        if let Some(budget) = budget {
            // 入站 `max_tokens` 与条目值取较小者：客户端要更短就随它，不放大。
            let inbound = object
                .get("max_tokens")
                .and_then(Value::as_i64)
                .filter(|value| *value > 0);
            match (inbound, budget.max_tokens) {
                (Some(inbound), Some(entry)) => {
                    object.insert("max_tokens".into(), json!(inbound.min(entry)));
                }
                (Some(inbound), None) => {
                    object.insert("max_tokens".into(), json!(inbound));
                }
                (None, Some(entry)) => {
                    object.insert("max_tokens".into(), json!(entry));
                }
                // 两边都没有 ⇒ 不发，别猜。
                (None, None) => {}
            }
        }
    }
    let prompt_max_tokens = budget
        .filter(|_| budget_enabled)
        .and_then(|budget| budget.prompt_max_tokens)
        .unwrap_or(168_000);
    object.insert("prompt_max_tokens".into(), json!(prompt_max_tokens));

    /* ★ issue #154 A02：Max 请求侧（独立开关）。
    `__max` 与 `user_message_context` 必须**成对**出现：拿不到「窗口 − 回复预算」
    就保留 `__dev`（半套改写比不改更危险，上游形态未验证）。
    窗口优先取条目 `context_window_max`，其次官方目录的 `max`；
    两者都没有、或根本没有回复预算 ⇒ 不切换、不注入。 */
    if max_mode_wire {
        let window = budget.and_then(|budget| budget.max_window).or_else(|| {
            max_mode_window_for_function(Some(variant), effective_function, &model)
                .map(|(_, max)| max)
        });
        // ★ issue #310：没有入站 `max_tokens`、也没读条目预算时（budget_inject 默认关），
        //   仍给 Max 请求一个可计算的回复预算，否则永远退回 `__dev`，Max Mode 不生效。
        let reply_fallback = budget
            .and_then(|budget| budget.max_tokens)
            .filter(|value| *value > 0)
            .unwrap_or(DEFAULT_MAX_MODE_REPLY_TOKENS);
        let inbound_reply = object.get("max_tokens").and_then(Value::as_i64);
        let reply = inbound_reply
            .filter(|value| *value > 0)
            .unwrap_or(reply_fallback);
        match window {
            Some(window) => {
                if inbound_reply.is_none() {
                    object.insert("max_tokens".into(), json!(reply));
                }
                model_name = max_model_name(&model);
                object.insert("model_name".into(), json!(model_name.clone()));
                object.insert(
                    "user_message_context".into(),
                    json!({
                        "model_info": {
                            "model_name": model_name,
                            "prompt_max_tokens": (window - reply).max(0),
                        }
                    }),
                );
            }
            None => eprintln!(
                "[trae-gateway] max_mode_wire 已开启但缺少窗口（model={model}）：\
                 保留 __dev，不注入 user_message_context"
            ),
        }
    }
    object.insert("mode".into(), json!("FunctionCall"));
    object.insert("ide_version".into(), json!(ide_version()));
    object.insert("ide_version_code".into(), json!(ide_version_code()));
    object.insert("app_id".into(), json!(TRAE_APP_ID));
    object.insert("package_type".into(), json!("stable_cn"));
    if max_mode {
        object.insert("is_max_mode".into(), json!(true));
    }

    // ★ issue #310：Max 请求侧由默认开启的 max_mode_wire 真正切到 __max + user_message_context；
    //   思考档位注入默认开启（effort::injection_enabled，env=0 可关）。
    crate::trae::effort::inject_effort_level(object, variant, &model);

    serde_json::to_vec(&body).unwrap_or_else(|_| src.to_vec())
}

/// 空工具结果的占位文本（插件实测：空 `content` 会被上游 `4027` 拒，补一句即可）。
const EMPTY_TOOL_RESULT: &str = "(no output)";

/// 工具结果里的图片被搬到下一轮 user 后，原位留下的说明文本。
const TOOL_IMAGE_FOLLOWS: &str = "(the result's image follows)";

/// 消息数组归一化（issue #154 B03 第一批）。
///
/// 做五件事（顺序有依赖）：
/// 1. `content` 字符串 → 数组；assistant 的 `tool_calls` → `function_call`，丢无名调用；
/// 2. `tool_choice: none` 时把历史 call / result **转成文本**（上游不收没有 `tools` 的
///    tool 角色消息，summary 请求会 `4027`）；
/// 3. **孤儿工具结果**（找不到对应 call）随 call 一起丢弃 —— 留下就是 `11148`；
/// 4. 空工具结果补 [`EMPTY_TOOL_RESULT`]；
/// 5. 工具结果里的**图片**搬到下一轮 user（原位留 [`TOOL_IMAGE_FOLLOWS`]）——
///    上游只接受 user 消息里的图片，留在 tool 结果里会 `4027` 或直接丢图。
fn normalize_messages(object: &mut Map<String, Value>, tools_suppressed: bool) {
    let Some(messages) = object.get_mut("messages").and_then(Value::as_array_mut) else {
        return;
    };
    // ① 逐条规范化 + 收集「仍然活着」的 call id（无名调用被丢弃，其 id 不进集合）。
    let mut live_calls: std::collections::HashSet<String> = std::collections::HashSet::new();
    for message in messages.iter_mut() {
        let Some(message) = message.as_object_mut() else {
            continue;
        };

        if message.get("role").and_then(Value::as_str) == Some("assistant") {
            if let Some(calls) = message.get_mut("tool_calls").and_then(Value::as_array_mut) {
                let mut kept: Vec<Value> = Vec::with_capacity(calls.len());
                for call in calls.iter_mut() {
                    let Some(call) = call.as_object_mut() else {
                        continue;
                    };
                    if let Some(function) = call.remove("function") {
                        // ★ #276：调用侧工具名**逐字保留**原大小写，不做任何归一小写 ——
                        //    上游把模型回传的名字原样带回客户端，客户端按声明时的大小写校验
                        //    （`Skill` / `ToolSearch` / `Read`），改小写就报
                        //    `Tool's name X is not available in given tool list`。
                        call.insert("function_call".into(), function);
                    }
                    // 没有函数名的 tool_call 是上游会拒绝的脏数据，直接丢弃。
                    let named = call
                        .get("function_call")
                        .and_then(|function| function.get("name"))
                        .and_then(Value::as_str)
                        .map(|name| !name.trim().is_empty())
                        .unwrap_or(false);
                    if !named {
                        continue;
                    }
                    if let Some(id) = call
                        .get("id")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|id| !id.is_empty())
                    {
                        live_calls.insert(id.to_string());
                    }
                    kept.push(Value::Object(call.clone()));
                }
                if kept.is_empty() {
                    message.remove("tool_calls");
                } else {
                    *calls = kept;
                }
            }
        }

        // `content` 字符串 → 数组形态。
        if let Some(text) = message.get("content").and_then(Value::as_str) {
            message.insert("content".into(), json!([{ "type": "text", "text": text }]));
        }
    }

    // ② `tool_choice: none`：历史 call / result 全部转文本（必须在丢弃孤儿之前 ——
    //    转完就不存在 tool 角色，孤儿判定自然不适用）。
    if tools_suppressed {
        rewrite_tool_history_as_text(messages);
        // ★ issue #154 B03 第二批：none 路径已无 tool 角色与 tool_calls，
        //    相邻同角色消息（例如多条被转成 user 文本的 tool 结果）同样可以合并。
        merge_adjacent_same_role_messages(messages);
        return;
    }

    // ③④⑤ 过滤孤儿、补空结果、搬图片。
    let mut out: Vec<Value> = Vec::with_capacity(messages.len());
    let mut pending_images: Vec<Value> = Vec::new();
    for message in std::mem::take(messages) {
        let is_tool = message.get("role").and_then(Value::as_str) == Some("tool");
        if !is_tool && !pending_images.is_empty() {
            out.push(json!({ "role": "user", "content": pending_images }));
            pending_images = Vec::new();
        }

        if is_tool {
            // ★ #276：tool 结果消息自带的 `name` 同样**逐字保留**（不要归一小写）。
            let call_id = message
                .get("tool_call_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            // 没带 `tool_call_id` 的结果无从判定归属，保守保留（宁可上游报，也不误删）。
            let orphan = !call_id.is_empty() && !live_calls.contains(call_id);
            if orphan {
                // 没有对应 call 的结果是 `11148` 的直接来源：连结果一起丢。
                continue;
            }
            out.push(normalize_tool_result(message, &mut pending_images));
        } else {
            out.push(message);
        }
    }
    if !pending_images.is_empty() {
        out.push(json!({ "role": "user", "content": pending_images }));
    }
    // ★ issue #154 B03 第二批：先把并行 tool 结果收紧到对应 assistant 之后，
    //    再合并相邻同角色消息（顺序不能反：重排会把被 tool 批次隔开的 user 凑到一起）。
    reorder_parallel_tool_results(&mut out);
    merge_adjacent_same_role_messages(&mut out);
    *messages = out;
}

/// 相邻同角色消息合并（issue #154 B03 第二批）。
///
/// 为什么只合并「两条都不带 `tool_calls`、且都不是 `tool` 角色」的消息：
/// - 带 `tool_calls` 的 assistant 与后续 `role:"tool"` 结果是 call/result 配对，
///   合并会把多个 call 与结果搅进一条消息，上游序列校验（`11148`）直接判死；
/// - `role:"tool"` 消息本身就是结果，参与合并会破坏 `tool_call_id` 配对。
/// 合并方式：content 块数组按顺序拼接；保留首条消息的其余字段（如 `name`）。
fn merge_adjacent_same_role_messages(messages: &mut Vec<Value>) {
    if messages.len() < 2 {
        return;
    }
    let mut merged: Vec<Value> = Vec::with_capacity(messages.len());
    for message in std::mem::take(messages) {
        // 只有「可合并形态」的消息才参与：对象、非 tool 角色、无非空 tool_calls。
        let mergeable = |value: &Value| -> bool {
            let Some(object) = value.as_object() else {
                return false;
            };
            let role = object.get("role").and_then(Value::as_str);
            role.is_some_and(|role| role != "tool")
                && object
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .is_none_or(|calls| calls.is_empty())
        };
        if mergeable(&message) {
            if let Some(previous) = merged.last_mut() {
                if mergeable(previous)
                    && previous.get("role").and_then(Value::as_str)
                        == message.get("role").and_then(Value::as_str)
                {
                    if let (Some(previous_blocks), Some(next_blocks)) =
                        (content_blocks(previous), content_blocks(&message))
                    {
                        if let Some(previous_object) = previous.as_object_mut() {
                            let mut blocks = previous_blocks;
                            blocks.extend(next_blocks);
                            previous_object.insert("content".into(), Value::Array(blocks));
                            continue;
                        }
                    }
                }
            }
        }
        merged.push(message);
    }
    *messages = merged;
}

/// 取消息 content 的块数组：字符串归一为单块、`null`/缺失视为空；
/// 其它未知形态返回 `None`（不合并，避免把无法无损拼接的内容丢掉）。
fn content_blocks(message: &Value) -> Option<Vec<Value>> {
    match message.get("content") {
        None | Some(Value::Null) => Some(Vec::new()),
        Some(Value::Array(blocks)) => Some(blocks.clone()),
        Some(Value::String(text)) => Some(vec![json!({ "type": "text", "text": text })]),
        Some(_) => None,
    }
}

/// 并行 tool 结果收紧（issue #154 B03 第二批）。
///
/// assistant 一次发出 N 个 `tool_calls` 时，对应的 `role:"tool"` 结果必须**紧接在
/// 该 assistant 之后、按 call 顺序连续排列**；客户端若把别的消息插在中间，把这些
/// 消息挪到整批结果之后。缺失的 result **不补造**（孤儿丢弃是上一轮已做的逻辑，
/// 见 [`normalize_messages`] ③）。
fn reorder_parallel_tool_results(messages: &mut Vec<Value>) {
    let mut index = 0usize;
    while index < messages.len() {
        let Some(call_ids) = assistant_call_ids(&messages[index]) else {
            index += 1;
            continue;
        };
        let id_set: std::collections::HashSet<&str> = call_ids.iter().map(String::as_str).collect();
        // 收集属于本批 call 的 tool 结果（可能散落在后续任意位置），摘下并记录顺序。
        let mut found: Vec<(String, Value)> = Vec::new();
        let mut cursor = index + 1;
        while cursor < messages.len() {
            let is_tool = messages[cursor].get("role").and_then(Value::as_str) == Some("tool");
            if is_tool {
                // 先取 owned String，避免 `messages.remove` 时仍借用 messages[cursor]。
                let call_id = messages[cursor]
                    .get("tool_call_id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                    .map(str::to_string);
                if let Some(call_id) = call_id {
                    if id_set.contains(call_id.as_str()) {
                        let message = messages.remove(cursor);
                        found.push((call_id, message));
                        // 删除后后续元素前移，cursor 不递增。
                        continue;
                    }
                }
            }
            cursor += 1;
        }
        if !found.is_empty() {
            let mut by_id: std::collections::HashMap<String, Value> = found.into_iter().collect();
            // 按 assistant.tool_calls 的声明顺序排回；缺失的 id 自然缺席，不补造。
            let ordered: Vec<Value> = call_ids.iter().filter_map(|id| by_id.remove(id)).collect();
            for (offset, message) in ordered.into_iter().enumerate() {
                messages.insert(index + 1 + offset, message);
            }
        }
        // 跳过 assistant 本身；紧随其后的 tool 消息不是 assistant，下一轮自动跳过。
        index += 1;
    }
}

/// 取一条 assistant 消息里非空 `tool_calls` 的 call id（按声明顺序）；
/// 非 assistant / 无 tool_calls / 全无名时返回 `None`。
fn assistant_call_ids(message: &Value) -> Option<Vec<String>> {
    let object = message.as_object()?;
    if object.get("role").and_then(Value::as_str) != Some("assistant") {
        return None;
    }
    let calls = object.get("tool_calls").and_then(Value::as_array)?;
    if calls.is_empty() {
        return None;
    }
    let ids = calls
        .iter()
        .filter_map(|call| call.get("id").and_then(Value::as_str).map(str::trim))
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .collect::<Vec<_>>();
    (!ids.is_empty()).then_some(ids)
}

/// `tool_choice: none` 的历史改写：assistant call → 文本；tool 结果 → user 文本。
fn rewrite_tool_history_as_text(messages: &mut [Value]) {
    for message in messages.iter_mut() {
        let Some(message) = message.as_object_mut() else {
            continue;
        };
        match message.get("role").and_then(Value::as_str) {
            Some("assistant") => {
                let Some(calls) = message.remove("tool_calls") else {
                    continue;
                };
                let mut text = String::new();
                if let Some(list) = calls.as_array() {
                    for call in list {
                        let function = call.get("function_call").or_else(|| call.get("function"));
                        let name = function
                            .and_then(|f| f.get("name"))
                            .and_then(Value::as_str)
                            .unwrap_or("unknown");
                        let args = function
                            .and_then(|f| f.get("arguments"))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        text.push_str(&format!("[tool_call] {name}({args})\n"));
                    }
                }
                if !text.is_empty() {
                    push_text_block(message, text.trim_end());
                }
            }
            Some("tool") => {
                message.insert("role".into(), json!("user"));
                message.remove("tool_call_id");
                let text = content_text_of(message);
                let text = if text.is_empty() {
                    EMPTY_TOOL_RESULT.to_string()
                } else {
                    text
                };
                message.insert(
                    "content".into(),
                    json!([{ "type": "text", "text": format!("[tool_result] {text}") }]),
                );
            }
            _ => {}
        }
    }
}

/// 取一条消息的纯文本内容（数组里所有非空 `text` 拼接）。
fn content_text_of(message: &Map<String, Value>) -> String {
    match message.get("content") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter_map(|block| block.get("text").and_then(Value::as_str))
            .filter(|text| !text.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// 给消息追加一段文本 block（已有 `content` 数组或字符串都归一成数组）。
fn push_text_block(message: &mut Map<String, Value>, text: &str) {
    let mut blocks = match message.remove("content") {
        Some(Value::Array(blocks)) => blocks,
        Some(Value::String(text)) if !text.is_empty() => {
            vec![json!({ "type": "text", "text": text })]
        }
        _ => Vec::new(),
    };
    blocks.push(json!({ "type": "text", "text": text }));
    message.insert("content".into(), Value::Array(blocks));
}

/// 工具结果归一：图片搬到 `pending_images`、空结果补占位文本。
fn normalize_tool_result(mut message: Value, pending_images: &mut Vec<Value>) -> Value {
    let Some(object) = message.as_object_mut() else {
        return message;
    };
    let blocks = match object.remove("content") {
        Some(Value::Array(blocks)) => blocks,
        Some(Value::String(text)) => vec![json!({ "type": "text", "text": text })],
        _ => Vec::new(),
    };

    let mut kept: Vec<Value> = Vec::new();
    let mut has_text = false;
    let mut moved_image = false;
    for block in blocks {
        let kind = block.get("type").and_then(Value::as_str).unwrap_or("");
        if matches!(kind, "image" | "image_url" | "input_image") {
            pending_images.push(block);
            moved_image = true;
            continue;
        }
        if block
            .get("text")
            .and_then(Value::as_str)
            .is_some_and(|text| !text.trim().is_empty())
        {
            has_text = true;
            kept.push(block);
        } else if block.get("text").is_some() {
            // 空文本块直接丢，避免「空白 + 占位」并存让上游按空白处理。
            continue;
        } else {
            kept.push(block);
        }
    }
    if !has_text {
        kept.push(json!({ "type": "text", "text": EMPTY_TOOL_RESULT }));
    }
    if moved_image {
        kept.push(json!({ "type": "text", "text": TOOL_IMAGE_FOLLOWS }));
    }
    object.insert("content".into(), Value::Array(kept));
    message
}

/// `tool_choice` 归一化：上游只认 `auto` / `required` / 具体函数名 / 缺省。
///
/// 返回 `true` 表示本请求**禁用了工具**（`none`）—— 调用方据此把历史 call / result
/// 转成文本（见 [`normalize_messages`]），否则上游会因「没有 tools 却有 tool 角色」`4027`。
fn normalize_tool_choice(object: &mut Map<String, Value>) -> bool {
    let Some(choice) = object.remove("tool_choice") else {
        return false;
    };
    let suppress = |object: &mut Map<String, Value>| {
        object.remove("tools");
        object.remove("functions");
    };
    match choice {
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.eq_ignore_ascii_case("none") {
                suppress(object);
                true
            } else {
                // ★ #276：只有 `auto` / `required` 这类**关键字**才 casefold；
                //    其余一律视为具体函数名，大小写必须原样保留，否则客户端匹配不到。
                let normalized = if trimmed.eq_ignore_ascii_case("auto") {
                    "auto"
                } else if trimmed.eq_ignore_ascii_case("required") {
                    "required"
                } else {
                    trimmed
                };
                object.insert("tool_choice".into(), Value::String(normalized.to_string()));
                false
            }
        }
        Value::Object(map) => {
            let kind = map
                .get("type")
                .and_then(Value::as_str)
                .map(str::to_lowercase)
                .unwrap_or_default();
            match kind.as_str() {
                "none" => {
                    suppress(object);
                    true
                }
                "auto" | "required" => {
                    object.insert("tool_choice".into(), Value::String(kind));
                    false
                }
                "function" => {
                    let name = map
                        .get("function")
                        .and_then(|function| function.get("name"))
                        .and_then(Value::as_str)
                        .or_else(|| map.get("name").and_then(Value::as_str))
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .unwrap_or("auto");
                    // ★ #276：指到具体函数时大小写原样保留（缺名才回落关键字 auto）。
                    object.insert("tool_choice".into(), Value::String(name.to_string()));
                    false
                }
                _ => false,
            }
        }
        _ => false,
    }
}

/// `tools` 归一化：函数名**逐字保留**；`parameters` 经 Kimi 兼容重写后 → JSON 字符串；
/// 无函数名的条目丢弃。
fn normalize_tools(object: &mut Map<String, Value>) {
    let Some(raw) = object.get_mut("tools") else {
        return;
    };
    let Some(list) = raw.as_array_mut() else {
        return;
    };
    if list.is_empty() {
        object.remove("tools");
        return;
    }
    let mut kept = Vec::with_capacity(list.len());
    for item in list.iter_mut() {
        let Some(tool) = item.as_object_mut() else {
            continue;
        };
        let Some(function) = tool.get_mut("function").and_then(Value::as_object_mut) else {
            continue;
        };
        // ★ #276：工具定义侧名称**逐字保留**（顺序、大小写都不动）—— 客户端按原始
        //    大小写校验模型回传的调用名，改小写会让 `Skill` / `ToolSearch` 全部失效。
        // ★ issue #154 B03 第二批：Kimi 只接受改写后的 JSON Schema（本地 $ref 内联、
        //    单支 anyOf/oneOf 塌陷、enum 补 type、丢 $schema）；重写幂等且保语义。
        if let Some(parameters) = function.get_mut("parameters") {
            let warnings = rewrite_parameters_for_kimi(parameters);
            for warning in warnings {
                // 不把标记塞进发给上游的 schema；只在网关日志留可读原因，避免静默吞掉。
                eprintln!("[trae-gateway] tools[].function.parameters 存在无法安全重写的结构，保留原样：{warning}");
            }
        }
        kept.push(item.clone());
    }
    if kept.is_empty() {
        object.remove("tools");
    } else {
        *raw = Value::Array(kept);
    }
}

/// Kimi 对 `parameters` JSON Schema 的兼容重写（issue #154 B03 第二批）。
///
/// 处理四件事（全部幂等、不改变语义）：
/// 1. 本地 `$ref`（`#/$defs/X`、`#/definitions/X`）内联；嵌套引用递归展开，
///    遇到环（active 栈里已存在的 ref）停止内联并**保留原 `$ref`**；
/// 2. `anyOf`/`oneOf` 只有一支时塌陷成该支（多支属复杂结构，保留并告警）；
/// 3. `enum` 缺 `type` 时按首个枚举值的 JSON 类型补 `type`；
/// 4. 丢掉根节点的 `$schema` 元键。
///
/// 入参可以是对象或 JSON 字符串（客户端两种形态都有）；字符串解析失败 / 非对象时
/// 原样返回。返回的 `Vec<String>` 是「无法安全处理」的可读原因，调用方写日志，
/// 不静默吞掉，也不把内部标记塞进发给上游的 schema。
fn rewrite_parameters_for_kimi(parameters: &mut Value) -> Vec<String> {
    let mut schema = match parameters {
        Value::Object(_) => parameters.clone(),
        Value::String(text) => match serde_json::from_str::<Value>(text) {
            Ok(parsed) if parsed.is_object() => parsed,
            _ => return Vec::new(),
        },
        _ => return Vec::new(),
    };

    // `$schema` 只在根节点有意义；Kimi 对该元键可能直接拒绝。
    if let Some(root) = schema.as_object_mut() {
        root.remove("$schema");
    }

    let mut warnings = Vec::new();
    let mut active_refs = Vec::new();
    let root = schema.clone();
    rewrite_schema_node(&mut schema, &root, &mut active_refs, &mut warnings);

    let Ok(text) = serde_json::to_string(&schema) else {
        // 理论上不会失败（schema 本身来自 JSON）；失败时保守保留原 parameters。
        return Vec::new();
    };
    *parameters = Value::String(text);
    warnings
}

/// 递归重写一个 JSON Schema 节点；`root` 是整份 parameters（本地 `$ref` 的解析根），
/// `active_refs` 记录当前正在内联的 ref 链用于环检测。
fn rewrite_schema_node(
    node: &mut Value,
    root: &Value,
    active_refs: &mut Vec<String>,
    warnings: &mut Vec<String>,
) {
    let Some(object) = node.as_object_mut() else {
        return;
    };

    // ① 本地 $ref 内联。
    if let Some(reference) = object
        .get("$ref")
        .and_then(Value::as_str)
        .map(str::to_string)
    {
        if let Some(target) = resolve_local_schema_ref(root, &reference) {
            if active_refs.contains(&reference) {
                // 环：停止内联，保留原 $ref（语义不丢；Kimi 若仍拒由上游报错，不静默改写）。
                warnings.push(format!("检测到循环 $ref {reference}，保留原引用不内联"));
            } else {
                active_refs.push(reference.clone());
                let mut inlined = target;
                rewrite_schema_node(&mut inlined, root, active_refs, warnings);
                active_refs.pop();
                // 合并 $ref 同级键（draft 2020-12 允许 sibling 覆盖），避免丢掉描述等约束。
                if let Some(inlined_object) = inlined.as_object_mut() {
                    for (key, value) in object.iter() {
                        if key != "$ref" {
                            inlined_object.insert(key.clone(), value.clone());
                        }
                    }
                }
                *node = inlined;
                return;
            }
        } else {
            // 外部引用 / 本地路径缺失：不支持内联，保留原样并留可读原因。
            warnings.push(format!(
                "$ref {reference} 无法在本地 schema 中解析，保留原样"
            ));
        }
    }

    // ② 单支 anyOf / oneOf 塌陷；多支是复杂结构，保留并告警（不猜测语义）。
    for keyword in ["anyOf", "oneOf"] {
        let single_branch = object
            .get(keyword)
            .and_then(Value::as_array)
            .filter(|branches| branches.len() == 1)
            .map(|branches| branches[0].clone());
        if let Some(branch) = single_branch {
            if branch.is_object() {
                let mut merged = branch;
                if let Some(merged_object) = merged.as_object_mut() {
                    for (key, value) in object.iter() {
                        if key != keyword {
                            merged_object.insert(key.clone(), value.clone());
                        }
                    }
                }
                rewrite_schema_node(&mut merged, root, active_refs, warnings);
                *node = merged;
                return;
            }
            warnings.push(format!(
                "{keyword} 唯一分支不是对象，无法安全塌陷，保留原样"
            ));
        } else if let Some(branches) = object.get(keyword).and_then(Value::as_array) {
            if branches.len() > 1 {
                warnings.push(format!(
                    "{keyword} 含 {} 个分支，属复杂结构，保留原样不塌陷",
                    branches.len()
                ));
            }
        }
    }

    // ③ enum 缺 type：按首个枚举值的 JSON 类型补 type（已有 type 时不覆盖）。
    if let Some(enum_values) = object.get("enum").and_then(Value::as_array) {
        if !enum_values.is_empty() && object.get("type").is_none() {
            if let Some(kind) = json_type_name(&enum_values[0]) {
                object.insert("type".into(), Value::String(kind.to_string()));
            }
        }
    }

    // ④ 递归子节点（properties / items / $defs / additionalProperties / 多支 anyOf 内的分支…）。
    for (_, child) in object.iter_mut() {
        rewrite_schema_node(child, root, active_refs, warnings);
    }
}

/// 解析本地片段引用（`#`、`#/`、`#/$defs/X`、`#/definitions/X`）；外部引用返回 `None`。
fn resolve_local_schema_ref(root: &Value, reference: &str) -> Option<Value> {
    if reference == "#" || reference == "#/" {
        return Some(root.clone());
    }
    let path = reference.strip_prefix("#/")?;
    let mut current = root;
    for segment in path.split('/') {
        // JSON Pointer 转义：`~1` → `/`、`~0` → `~`（顺序不能反）。
        let segment = segment.replace("~1", "/").replace("~0", "~");
        current = current.get(&segment)?;
    }
    Some(current.clone())
}

/// serde_json 值 → JSON Schema 类型名（用于 enum 补 type）。
fn json_type_name(value: &Value) -> Option<&'static str> {
    match value {
        Value::Null => Some("null"),
        Value::Bool(_) => Some("boolean"),
        Value::Number(number) => Some(if number.is_i64() || number.is_u64() {
            "integer"
        } else {
            "number"
        }),
        Value::String(_) => Some("string"),
        Value::Array(_) => Some("array"),
        Value::Object(_) => Some("object"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trae::catalog;
    // 两个 `function` 常量只被断言用到（lib 侧经 `function_for` 取），
    // 故**只在测试模块导入** —— 放顶层会得到 `unused_imports` 警告。
    use crate::trae::{TRAE_FUNCTION_CHAT_V3, TRAE_FUNCTION_SOLO_WORK};
    use buddy_switch_core::modules::trae::model_list::{ClientModel, ClientModelGroup};

    fn prepared(body: Value) -> Value {
        let bytes = serde_json::to_vec(&body).unwrap();
        let out = prepare_llm_chat_body(
            &bytes,
            TraeVariant::TraeWork,
            "deepseek-v4-flash",
            "u1",
            "dev1",
            "mach1",
            true,
        );
        serde_json::from_slice(&out).expect("output must stay valid JSON")
    }

    /// 对话复用护栏：同一对话（system + 首条 user 不变，仅追加历史）
    /// 的多次请求必须派生出**相同**的三个会话 ID；不同对话互不相同；
    /// 三个 ID 彼此也不同（盐前缀隔离）。
    #[test]
    fn conversation_ids_are_stable_per_conversation() {
        let first_turn = json!({
            "model": "glm-5.3-flash",
            "messages": [
                {"role": "system", "content": "你是助手"},
                {"role": "user", "content": "第一轮提问"}
            ]
        });
        // 模拟多轮对话：历史头部不动，末尾追加 assistant 与新 user。
        let second_turn = {
            let mut body = first_turn.clone();
            body["messages"]
                .as_array_mut()
                .unwrap()
                .push(json!({"role": "assistant", "content": "第一轮回答"}));
            body["messages"]
                .as_array_mut()
                .unwrap()
                .push(json!({"role": "user", "content": "第二轮提问"}));
            body
        };
        let first = prepared(first_turn);
        let second = prepared(second_turn);
        for field in ["conversation_id", "session_id", "project_id"] {
            let a = first[field].as_str().unwrap();
            let b = second[field].as_str().unwrap();
            assert_eq!(a, b, "{field} 同一对话多轮必须复用同值");
            assert!(
                a.len() == 36 && a.chars().filter(|c| *c == '-').count() == 4,
                "{field} 必须保持 UUID 形态：{a}"
            );
        }
        // 三个 ID 互不相同（不同盐派生）。
        assert_ne!(first["conversation_id"], first["session_id"]);
        assert_ne!(first["session_id"], first["project_id"]);
        // 不同对话（不同首条 user）不得串号。
        let other = prepared(json!({
            "messages": [
                {"role": "system", "content": "你是助手"},
                {"role": "user", "content": "另一段对话"}
            ]
        }));
        for field in ["conversation_id", "session_id", "project_id"] {
            assert_ne!(first[field], other[field], "{field} 不同对话必须不同");
        }
    }

    #[test]
    fn provider_session_identity_is_carried_into_upstream_payload() {
        let mut body = json!({"messages": [{"role": "user", "content": "hello"}]});
        set_session_id(&mut body, Some("header-session-1"));
        assert_eq!(body["session_id"], "header-session-1");

        set_session_id(&mut body, Some("header-session-2"));
        assert_eq!(
            body["session_id"], "header-session-2",
            "the resolved client identity is authoritative"
        );
        set_session_id(&mut body, Some("  "));
        assert_eq!(body["session_id"], "header-session-2");
    }

    #[test]
    fn conversation_ids_distinguish_developer_instructions() {
        let project = |instructions: &str| {
            prepared(json!({
                "messages": [
                    {"role": "developer", "content": instructions},
                    {"role": "user", "content": "Fix the failing test"}
                ]
            }))
        };
        let a = project("Project A: use Rust");
        let b = project("Project B: use TypeScript");
        for field in ["conversation_id", "session_id", "project_id"] {
            assert_ne!(
                a[field], b[field],
                "{field} must separate projects with different developer instructions"
            );
        }
    }

    #[test]
    fn conversation_ids_remain_stable_when_history_trimming_drops_old_user_turns() {
        let initial = prepared(json!({
            "messages": [
                {"role": "system", "content": "Project instructions"},
                {"role": "user", "content": "The first request"}
            ]
        }));
        let long_follow_up = "large follow up ".repeat(20_000);
        let later = prepared(json!({
            "messages": [
                {"role": "system", "content": "Project instructions"},
                {"role": "user", "content": "The first request"},
                {"role": "assistant", "content": "First response"},
                {"role": "user", "content": long_follow_up}
            ]
        }));

        for field in ["conversation_id", "session_id", "project_id"] {
            assert_eq!(
                initial[field], later[field],
                "trimming older turns must not change the conversation {field}"
            );
        }
    }

    /// 客户端自带标识优先于内容指纹：`prompt_cache_key` 存在时以其为准，
    /// 即使消息内容完全不同也复用同一套 ID。
    #[test]
    fn client_cache_key_wins_over_content_fingerprint() {
        let plain = prepared(json!({
            "prompt_cache_key": "dialog-42",
            "messages": [{"role": "user", "content": "甲"}]
        }));
        let padded = prepared(json!({
            "prompt_cache_key": " dialog-42 ",
            "messages": [{"role": "user", "content": "乙"}]
        }));
        for field in ["conversation_id", "session_id", "project_id"] {
            assert_eq!(
                plain[field], padded[field],
                "{field} 相同 cache_key（含空白差异）必须同值"
            );
        }
    }

    /// ★★ 护栏：**固定 `user` 不得压过内容指纹**。
    ///
    /// 反例（改坏会红）：把 `user` 排到指纹之前 ⇒ 填固定安装 ID 的客户端
    /// （Cline / Continue 这类）**所有对话塌缩成同一个会话号**，
    /// 比「每请求随机」更糟：跨对话同号正是本设计要避免的风控特征。
    #[test]
    fn fixed_user_field_does_not_collapse_distinct_conversations() {
        let conversation = |first_user: &str| {
            prepared(json!({
                "user": "install-id-of-this-machine",
                "messages": [{"role": "user", "content": first_user}]
            }))
        };
        let a = conversation("第一段对话");
        let b = conversation("第二段对话");
        for field in ["conversation_id", "session_id", "project_id"] {
            assert_ne!(
                a[field], b[field],
                "{field} 固定 user + 不同对话内容必须派生不同 ID"
            );
        }
        // 同一段对话 + 同一 user ⇒ 仍然稳定（不是把 user 一删了事）。
        let again = conversation("第一段对话");
        assert_eq!(a["conversation_id"], again["conversation_id"]);
    }

    /// 无任何标识且无消息指纹（空 messages）时退回随机 UUID ——
    /// 每请求不同，但仍是合法 v4 形态（上游只认 UUID）。
    #[test]
    fn empty_messages_fall_back_to_random_uuid() {
        let first = prepared(json!({"messages": []}));
        let second = prepared(json!({"messages": []}));
        for field in ["conversation_id", "session_id", "project_id"] {
            let value = first[field].as_str().unwrap();
            assert_ne!(first[field], second[field], "{field} 无指纹时应每请求随机");
            assert!(value.len() == 36, "{field} 随机兜底也须 UUID 形态：{value}");
        }
    }

    /// 跨账号隔离护栏：**相同对话内容 + 不同账号**必须派生出不同 ID。
    ///
    /// 反例（改坏会红）：派生只混对话内容不混 `uid` ⇒ 两个账号发同一段
    /// 「你好」会得到完全相同的 session_id —— 跨账号同会话号是典型的
    /// 风控特征，且号池切换账号时同一 ID 被反复提交。
    #[test]
    fn same_conversation_different_uid_must_differ() {
        let bytes = serde_json::to_vec(&json!({
            "messages": [
                {"role": "system", "content": "你是助手"},
                {"role": "user", "content": "你好"}
            ]
        }))
        .unwrap();
        let prepare_for = |uid: &str| {
            serde_json::from_slice::<Value>(&prepare_llm_chat_body(
                &bytes,
                TraeVariant::TraeWork,
                "deepseek-v4-flash",
                uid,
                "dev1",
                "mach1",
                true,
            ))
            .unwrap()
        };
        let account_a = prepare_for("1958692729393946");
        let account_b = prepare_for("2958692729393947");
        for field in ["conversation_id", "session_id", "project_id"] {
            assert_ne!(
                account_a[field], account_b[field],
                "{field} 相同对话不同账号必须不同"
            );
        }
    }

    #[test]
    fn model_config_is_case_insensitive_and_falls_back() {
        // 表里登记的：大小写归一 + 历史别名，行为与改造前**逐字一致**。
        assert_eq!(
            model_config("DeepSeek-V4-Flash"),
            (
                "DeepSeek-V4-Flash".to_string(),
                "deepseek_v4_flash__dev".to_string()
            )
        );
        assert_eq!(
            model_config("  GLM-5.3 "),
            ("glm-5.3".to_string(), "glm-5.3__dev".to_string())
        );
        assert_eq!(
            model_config("seed-code-pro-0430"),
            (
                "Doubao-Seed-2.1-Pro".to_string(),
                "Doubao-Seed-2.1-Pro__dev".to_string()
            )
        );
    }

    /// ★ 护栏：**表里没有的模型名按规则派生**，而不是静默回落成 DeepSeek。
    ///
    /// 反例（改坏会红）：把 `_ =>` 写回 `("DeepSeek-V4-Flash", "deepseek_v4_flash__dev")`
    /// ⇒ 客户端清单里真实存在的 `glm-5.3-flash` 会被当成 DeepSeek 发出去，
    /// 用户拿到的是**另一个模型的回答**且没有任何报错。
    ///
    /// 规则来自上游实测（见 `model_config` 的文档）：`config_name = 模型名`、
    /// `model_name = 模型名 + "__dev"`。
    #[test]
    fn unknown_model_is_derived_not_silently_swapped() {
        assert_eq!(
            model_config("glm-5.3-flash"),
            (
                "glm-5.3-flash".to_string(),
                "glm-5.3-flash__dev".to_string()
            )
        );
        assert_eq!(
            model_config("  qwen3.8-flash  "),
            (
                "qwen3.8-flash".to_string(),
                "qwen3.8-flash__dev".to_string()
            ),
            "派生必须用 trim 之后的名字"
        );
        assert_eq!(
            model_config("step-5-preview"),
            (
                "step-5-preview".to_string(),
                "step-5-preview__dev".to_string()
            )
        );
        // 退化输入（配置里 `defaultModel` 被清空）：退回**内置默认模型**再正常解析，
        // 与「未指定模型」的既有语义一致（`prepare_llm_chat_body` 也走这条）。
        assert_eq!(
            model_config(""),
            model_config(TRAE_DEFAULT_MODEL),
            "空名应等同于内置默认模型"
        );
        // ★ 反向断言：**非空**的未知模型名一律不得被换成那个「碰巧写死的」模型。
        for name in ["glm-5.3-flash", "no-such-model", "qwen3.8-flash"] {
            assert_ne!(
                model_config(name).0,
                "DeepSeek-V4-Flash",
                "未知模型不许被换成 DeepSeek：{name}"
            );
            assert_eq!(
                model_config(name).1,
                format!("{name}__dev"),
                "派生规则：model_name = 名字 + __dev"
            );
        }
    }

    #[test]
    fn string_content_is_converted_to_text_array() {
        let out = prepared(json!({
            "model": "glm-5.3",
            "messages": [{"role": "user", "content": "你好"}],
        }));
        assert_eq!(
            out["messages"][0]["content"],
            json!([{"type": "text", "text": "你好"}])
        );
    }

    #[test]
    fn assistant_tool_calls_become_function_call_and_unnamed_are_dropped() {
        let out = prepared(json!({
            "model": "glm-5.3",
            "messages": [{
                "role": "assistant",
                "content": "",
                "tool_calls": [
                    {"id": "1", "function": {"name": "read_file", "arguments": "{}"}},
                    {"id": "2", "function": {"name": "  ", "arguments": "{}"}}
                ],
            }],
        }));
        let calls = out["messages"][0]["tool_calls"].as_array().unwrap();
        assert_eq!(calls.len(), 1, "无名 tool_call 必须被丢弃");
        assert_eq!(calls[0]["function_call"]["name"], "read_file");
        assert!(calls[0].get("function").is_none(), "不得同时保留 function");
    }

    #[test]
    fn tool_parameters_object_is_stringified() {
        let out = prepared(json!({
            "model": "glm-5.3",
            "messages": [],
            "tools": [{
                "type": "function",
                "function": {"name": "f", "parameters": {"type": "object", "properties": {}}}
            }],
        }));
        let parameters = &out["tools"][0]["function"]["parameters"];
        assert!(parameters.is_string(), "parameters 必须是 JSON 字符串");
        let parsed: Value = serde_json::from_str(parameters.as_str().unwrap()).unwrap();
        assert_eq!(parsed["type"], "object");
    }

    // -----------------------------------------------------------------------
    // 工具链兼容（issue #154 B03 第一批）
    // -----------------------------------------------------------------------

    /// 一条 `assistant(call_1)` + 若干 tool 结果的最小历史。
    fn tool_history(results: Value) -> Value {
        json!({
            "model": "glm-5.3",
            "messages": [
                {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": {"name": "bash", "arguments": "{\"cmd\":\"ls\"}"}
                    }]
                },
                results
            ]
        })
    }

    /// ★★ 护栏（B03）：空 tool result 必须补 `(no output)`（上游对空内容回 `4027`）。
    #[test]
    fn empty_tool_result_gets_no_output_placeholder() {
        let out = prepared(tool_history(
            json!({"role": "tool", "tool_call_id": "call_1", "content": ""}),
        ));
        assert_eq!(out["messages"][1]["content"][0]["text"], "(no output)");

        // 只含空文本块 / 缺 content 同样算空。
        let out = prepared(tool_history(
            json!({"role": "tool", "tool_call_id": "call_1", "content": [{"type": "text", "text": "  "}]}),
        ));
        assert_eq!(out["messages"][1]["content"][0]["text"], "(no output)");
    }

    /// ★★ 护栏（B03）：孤儿 tool result 必须随 call 一起丢（留下就是 `11148`）。
    #[test]
    fn orphan_tool_result_is_dropped_with_its_call() {
        let out = prepared(json!({
            "model": "glm-5.3",
            "messages": [
                {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [{"id": "call_1", "function": {"name": "bash", "arguments": "{}"}}]
                },
                {"role": "tool", "tool_call_id": "call_1", "content": "ok"},
                // 这个 id 没有对应的 call（例如被上面的无名过滤丢掉 / 客户端截断）
                {"role": "tool", "tool_call_id": "call_ghost", "content": "ghost"}
            ]
        }));
        let messages = out["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 2, "孤儿结果不应留在请求里：{messages:?}");
        assert_eq!(messages[1]["tool_call_id"], "call_1");
    }

    /// ★★ 护栏（B03）：工具结果里的图片搬到下一轮 user，原位留说明文本。
    #[test]
    fn tool_result_image_moves_into_a_following_user_message() {
        let out = prepared(tool_history(json!({
            "role": "tool",
            "tool_call_id": "call_1",
            "content": [
                {"type": "text", "text": "截了一张图"},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAA"}}
            ]
        })));
        let messages = out["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 3, "必须多出一条 user 承载图片");
        let tool_blocks = messages[1]["content"].as_array().unwrap();
        assert_eq!(tool_blocks[0]["text"], "截了一张图");
        assert_eq!(tool_blocks[1]["text"], "(the result's image follows)");
        assert!(
            !tool_blocks.iter().any(|block| block["type"] == "image_url"),
            "图片不得留在 tool 结果里"
        );
        assert_eq!(messages[2]["role"], "user");
        assert_eq!(messages[2]["content"][0]["type"], "image_url");
    }

    /// ★★ 护栏（B03）：`tool_choice: none` 时历史 call / result 转成文本，
    /// 不能留下 tool 角色（summary 请求会 `4027`）。
    #[test]
    fn tool_choice_none_rewrites_history_into_text() {
        let out = prepared(json!({
            "model": "glm-5.3",
            "tool_choice": "none",
            "tools": [{"type": "function", "function": {"name": "bash"}}],
            "messages": [
                {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [{"id": "call_1", "function": {"name": "bash", "arguments": "{}"}}]
                },
                {"role": "tool", "tool_call_id": "call_1", "content": "done"}
            ]
        }));
        let messages = out["messages"].as_array().unwrap();
        assert!(out.get("tools").is_none());
        assert!(out.get("tool_choice").is_none());
        assert!(
            messages[0].get("tool_calls").is_none(),
            "历史调用必须转文本，不得留在 tool_calls 里"
        );
        let assistant_text = messages[0]["content"][0]["text"].as_str().unwrap();
        assert!(
            assistant_text.contains("[tool_call] bash"),
            "{assistant_text}"
        );
        assert_eq!(messages[1]["role"], "user", "tool 结果必须改成 user 文本");
        assert!(messages[1]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("[tool_result] done"));
        assert!(messages[1].get("tool_call_id").is_none());
    }

    #[test]
    fn tool_choice_none_suppresses_tools() {
        let out = prepared(json!({
            "model": "glm-5.3",
            "messages": [],
            "tool_choice": "none",
            "tools": [{"type": "function", "function": {"name": "f"}}],
        }));
        assert!(out.get("tools").is_none());
        assert!(out.get("tool_choice").is_none());
    }

    #[test]
    fn tool_choice_function_maps_to_a_plain_name() {
        let out = prepared(json!({
            "model": "glm-5.3",
            "messages": [],
            "tool_choice": {"type": "function", "function": {"name": "read_file"}},
        }));
        assert_eq!(out["tool_choice"], "read_file");
    }

    // -----------------------------------------------------------------------
    // 工具链兼容（issue #154 B03 第二批）：同角色合并 / 并行结果连续 /
    // 工具名大小写归一 / Kimi schema 重写
    // -----------------------------------------------------------------------

    /// ★★ 护栏（B03）：相邻同角色消息必须合并成一条，content 块按顺序拼接。
    /// 不合并时上游会连续收到两条 user（部分模型直接拒绝）。
    #[test]
    fn adjacent_same_role_messages_merge_content_in_order() {
        let out = prepared(json!({
            "model": "glm-5.3",
            "messages": [
                {"role": "user", "content": "第一段"},
                {"role": "user", "content": "第二段"}
            ]
        }));
        let messages = out["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 1, "两条相邻 user 必须合并：{messages:?}");
        let blocks = messages[0]["content"].as_array().unwrap();
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0]["text"], "第一段");
        assert_eq!(blocks[1]["text"], "第二段");
    }

    /// ★★ 护栏（B03）：带 `tool_calls` 的 assistant 与 `role:"tool"` 消息
    /// 绝不参与合并（合并会打乱 call/result 配对，触发 11148）；
    /// 只有两条都不带 tool_calls、且都不是 tool 角色时才合并。
    #[test]
    fn merge_keeps_tool_calls_assistant_and_tool_messages_separate() {
        let out = prepared(json!({
            "model": "glm-5.3",
            "messages": [
                {"role": "user", "content": "跑工具"},
                {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [{"id": "c1", "function": {"name": "bash", "arguments": "{}"}}]
                },
                {"role": "tool", "tool_call_id": "c1", "content": "ok"},
                {"role": "assistant", "content": "补充一"},
                {"role": "assistant", "content": "补充二"}
            ]
        }));
        let messages = out["messages"].as_array().unwrap();
        // user / assistant(call) / tool / assistant(合并后) = 4 条。
        assert_eq!(messages.len(), 4, "工具配对消息不得被合并：{messages:?}");
        assert_eq!(messages[1]["role"], "assistant");
        assert!(messages[1].get("tool_calls").is_some(), "call 必须保留");
        assert_eq!(messages[2]["role"], "tool");
        assert_eq!(messages[2]["tool_call_id"], "c1");
        assert_eq!(messages[3]["role"], "assistant");
        let texts: Vec<&str> = messages[3]["content"]
            .as_array()
            .unwrap()
            .iter()
            .map(|block| block["text"].as_str().unwrap())
            .collect();
        assert_eq!(
            texts,
            vec!["补充一", "补充二"],
            "无 call 的相邻 assistant 应合并"
        );
    }

    /// 不同角色即使相邻也不得合并（system 与 user 是两条语义）。
    #[test]
    fn merge_keeps_different_roles_separate() {
        let out = prepared(json!({
            "model": "glm-5.3",
            "messages": [
                {"role": "system", "content": "你是助手"},
                {"role": "user", "content": "你好"}
            ]
        }));
        assert_eq!(out["messages"].as_array().unwrap().len(), 2);
    }

    /// `tool_choice: none` 路径：tool 结果被转成 user 文本后，相邻 user 也要合并。
    #[test]
    fn tool_choice_none_merges_converted_tool_results_into_one_user() {
        let out = prepared(json!({
            "model": "glm-5.3",
            "tool_choice": "none",
            "tools": [{"type": "function", "function": {"name": "bash"}}],
            "messages": [
                {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [{"id": "c1", "function": {"name": "bash", "arguments": "{}"}}]
                },
                {"role": "tool", "tool_call_id": "c1", "content": "结果一"},
                {"role": "tool", "tool_call_id": "c1", "content": "结果二"}
            ]
        }));
        let messages = out["messages"].as_array().unwrap();
        assert_eq!(
            messages.len(),
            2,
            "assistant 文本 + 合并后的 user：{messages:?}"
        );
        assert_eq!(messages[0]["role"], "assistant");
        assert_eq!(messages[1]["role"], "user");
        // 合并是 content 块拼接：两条 tool 结果各成一个文本块，需拼起来断言。
        let text = messages[1]["content"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("结果一") && text.contains("结果二"), "{text}");
    }

    /// ★★ 护栏（B03）：并行 N 个 call 的 N 条 tool 结果必须紧接 assistant、
    /// 按 call 顺序连续排列；插在中间的别的消息被挪到整批结果之后。
    #[test]
    fn parallel_tool_results_group_right_after_assistant_in_call_order() {
        let out = prepared(json!({
            "model": "glm-5.3",
            "messages": [
                {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [
                        {"id": "c1", "function": {"name": "bash", "arguments": "{}"}},
                        {"id": "c2", "function": {"name": "read", "arguments": "{}"}}
                    ]
                },
                {"role": "user", "content": "客户端插话"},
                {"role": "tool", "tool_call_id": "c2", "content": "第二个结果"},
                {"role": "tool", "tool_call_id": "c1", "content": "第一个结果"}
            ]
        }));
        let messages = out["messages"].as_array().unwrap();
        let roles: Vec<&str> = messages
            .iter()
            .map(|m| m["role"].as_str().unwrap())
            .collect();
        assert_eq!(
            roles,
            vec!["assistant", "tool", "tool", "user"],
            "{roles:?}"
        );
        assert_eq!(messages[1]["tool_call_id"], "c1", "必须按 call 声明顺序");
        assert_eq!(messages[2]["tool_call_id"], "c2");
        assert_eq!(messages[3]["role"], "user", "插话被挪到批次之后");
    }

    /// 缺失的 tool result 不补造：只有 c1 有结果时不得凭空生成 c2。
    #[test]
    fn parallel_tool_results_missing_result_is_not_fabricated() {
        let out = prepared(json!({
            "model": "glm-5.3",
            "messages": [
                {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [
                        {"id": "c1", "function": {"name": "bash", "arguments": "{}"}},
                        {"id": "c2", "function": {"name": "read", "arguments": "{}"}}
                    ]
                },
                {"role": "tool", "tool_call_id": "c1", "content": "ok"}
            ]
        }));
        let messages = out["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 2, "不得补造 c2 结果：{messages:?}");
        assert_eq!(messages[1]["tool_call_id"], "c1");
    }

    /// 本来就连续且有序的并行批次不得被重排改坏。
    #[test]
    fn parallel_tool_results_already_contiguous_are_unchanged() {
        let out = prepared(json!({
            "model": "glm-5.3",
            "messages": [
                {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [
                        {"id": "c1", "function": {"name": "bash", "arguments": "{}"}},
                        {"id": "c2", "function": {"name": "read", "arguments": "{}"}}
                    ]
                },
                {"role": "tool", "tool_call_id": "c1", "content": "a"},
                {"role": "tool", "tool_call_id": "c2", "content": "b"}
            ]
        }));
        let messages = out["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[1]["tool_call_id"], "c1");
        assert_eq!(messages[2]["tool_call_id"], "c2");
    }

    /// 结果散落在后一条 assistant 之后时，也要被拉回所属批次（其它消息整体后移）。
    #[test]
    fn parallel_tool_results_pulled_from_after_later_assistant() {
        let out = prepared(json!({
            "model": "glm-5.3",
            "messages": [
                {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [
                        {"id": "c1", "function": {"name": "bash", "arguments": "{}"}},
                        {"id": "c2", "function": {"name": "read", "arguments": "{}"}}
                    ]
                },
                {"role": "tool", "tool_call_id": "c1", "content": "a"},
                {"role": "assistant", "content": "中间的纯文本回复"},
                {"role": "tool", "tool_call_id": "c2", "content": "b"}
            ]
        }));
        let messages = out["messages"].as_array().unwrap();
        let roles: Vec<&str> = messages
            .iter()
            .map(|m| m["role"].as_str().unwrap())
            .collect();
        assert_eq!(
            roles,
            vec!["assistant", "tool", "tool", "assistant"],
            "{roles:?}"
        );
        assert_eq!(messages[1]["tool_call_id"], "c1");
        assert_eq!(messages[2]["tool_call_id"], "c2");
    }

    /// ★★ 护栏（#276）：定义侧 `Skill` / `ToolSearch` / `Read` / `TodoWrite`、历史调用、
    /// tool 结果 `name`、`tool_choice` 指具体函数 —— 四处的工具名必须**逐字保留大小写**。
    ///
    /// 客户端按原始大小写校验上游回传的 `tool_calls[].name`；网关一旦改成小写，
    /// 客户端就报 `Tool's name X is not available in given tool list`，模型反复重试
    /// 后被打成 429（#276 现场）。**不得**用「统一小写」换兼容。
    #[test]
    fn tool_names_preserve_case_across_definition_call_result_and_choice() {
        let out = prepared(json!({
            "model": "glm-5.3",
            "tools": [
                {"type": "function", "function": {"name": "Skill", "parameters": {"type": "object"}}},
                {"type": "function", "function": {"name": "ToolSearch", "parameters": {"type": "object"}}},
                {"type": "function", "function": {"name": "Read", "parameters": {"type": "object"}}},
                {"type": "function", "function": {"name": "TodoWrite", "parameters": {"type": "object"}}}
            ],
            "tool_choice": {"type": "function", "function": {"name": "Read"}},
            "messages": [
                {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [
                        {"id": "c1", "function": {"name": "Skill", "arguments": "{}"}}
                    ]
                },
                {"role": "tool", "tool_call_id": "c1", "name": "Skill", "content": "ok"}
            ]
        }));
        let names: Vec<&str> = out["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["function"]["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["Skill", "ToolSearch", "Read", "TodoWrite"]);
        assert_eq!(out["tool_choice"], "Read");
        assert_eq!(
            out["messages"][0]["tool_calls"][0]["function_call"]["name"],
            "Skill"
        );
        assert_eq!(out["messages"][1]["name"], "Skill");
    }

    /// 归一不得改变用户可见工具名列表的顺序，也不得改变大小写（#276）。
    #[test]
    fn tool_name_normalization_preserves_declaration_order() {
        let out = prepared(json!({
            "model": "glm-5.3",
            "tools": [
                {"type": "function", "function": {"name": "Read"}},
                {"type": "function", "function": {"name": "Bash"}},
                {"type": "function", "function": {"name": "Write"}}
            ],
            "messages": []
        }));
        let names: Vec<&str> = out["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["function"]["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["Read", "Bash", "Write"]);
    }

    /// 字符串形态的 `tool_choice`：关键字（auto/required/none）大小写不敏感、归一成小写；
    /// 直接指函数名时**保留原大小写**（#276）。
    #[test]
    fn tool_choice_string_keeps_function_name_case_but_normalizes_keywords() {
        let out = prepared(json!({
            "model": "glm-5.3",
            "tool_choice": "Read",
            "messages": []
        }));
        assert_eq!(out["tool_choice"], "Read");

        let out = prepared(json!({
            "model": "glm-5.3",
            "tool_choice": "AUTO",
            "messages": []
        }));
        assert_eq!(out["tool_choice"], "auto");

        let out = prepared(json!({
            "model": "glm-5.3",
            "tool_choice": "Required",
            "messages": []
        }));
        assert_eq!(out["tool_choice"], "required");
    }

    /// ★★ 护栏（B03）：Kimi schema 本地 `$ref` 必须内联，根 `$schema` 元键丢弃。
    #[test]
    fn kimi_schema_inlines_local_refs_and_drops_schema_meta() {
        let mut parameters = json!({
            "$schema": "http://json-schema.org/draft-07/schema#",
            "type": "object",
            "$defs": {"X": {"type": "string"}},
            "properties": {"x": {"$ref": "#/$defs/X"}}
        });
        let warnings = rewrite_parameters_for_kimi(&mut parameters);
        assert!(warnings.is_empty(), "正常内联不应产生告警：{warnings:?}");
        let schema: Value = serde_json::from_str(parameters.as_str().unwrap()).unwrap();
        assert!(schema.get("$schema").is_none(), "$schema 必须丢弃");
        assert_eq!(
            schema["properties"]["x"]["type"], "string",
            "$ref 必须被内联"
        );
    }

    /// `#/definitions/X` 旧式本地引用同样内联。
    #[test]
    fn kimi_schema_inlines_definitions_style_refs() {
        let mut parameters = json!({
            "type": "object",
            "definitions": {"X": {"type": "integer"}},
            "properties": {"x": {"$ref": "#/definitions/X"}}
        });
        rewrite_parameters_for_kimi(&mut parameters);
        let schema: Value = serde_json::from_str(parameters.as_str().unwrap()).unwrap();
        assert_eq!(schema["properties"]["x"]["type"], "integer");
    }

    /// 嵌套引用一层套一层可递归展开；遇到环停止内联并保留原 `$ref`，且有可读告警。
    #[test]
    fn kimi_schema_nested_refs_inline_and_cycle_is_kept_with_warning() {
        let mut parameters = json!({
            "type": "object",
            "$defs": {
                "A": {"$ref": "#/$defs/B"},
                "B": {"$ref": "#/$defs/A"}
            },
            "properties": {"a": {"$ref": "#/$defs/A"}}
        });
        let warnings = rewrite_parameters_for_kimi(&mut parameters);
        assert!(
            warnings.iter().any(|w| w.contains("循环")),
            "环必须留下可读告警：{warnings:?}"
        );
        let text = parameters.as_str().unwrap();
        assert!(
            text.contains("$ref"),
            "环上的原 $ref 必须保留，不得静默吞掉"
        );
        // 能正常返回即证明没有无限递归 / 栈溢出。
        let schema: Value = serde_json::from_str(text).unwrap();
        assert!(schema["properties"]["a"].get("$ref").is_some());
    }

    /// 单支 `anyOf` / `oneOf` 塌陷成该支；同级描述等键保留。
    #[test]
    fn kimi_schema_collapses_single_branch_anyof_and_oneof() {
        let mut any_of = json!({
            "description": "d",
            "anyOf": [{"type": "string"}]
        });
        rewrite_parameters_for_kimi(&mut any_of);
        let schema: Value = serde_json::from_str(any_of.as_str().unwrap()).unwrap();
        assert_eq!(schema["type"], "string");
        assert_eq!(schema["description"], "d", "同级约束不得丢失");
        assert!(schema.get("anyOf").is_none());

        let mut one_of = json!({"oneOf": [{"type": "integer"}]});
        rewrite_parameters_for_kimi(&mut one_of);
        let schema: Value = serde_json::from_str(one_of.as_str().unwrap()).unwrap();
        assert_eq!(schema["type"], "integer");
    }

    /// `enum` 缺 `type` 时按首个枚举值的 JSON 类型补；已有 `type` 不覆盖。
    #[test]
    fn kimi_schema_infers_enum_type_from_first_value() {
        let cases = [
            (json!({"enum": ["a", "b"]}), "string"),
            (json!({"enum": [1, 2]}), "integer"),
            (json!({"enum": [1.5, 2.5]}), "number"),
            (json!({"enum": [true, false]}), "boolean"),
            (json!({"enum": [null]}), "null"),
        ];
        for (mut schema, expected) in cases {
            rewrite_parameters_for_kimi(&mut schema);
            let parsed: Value = serde_json::from_str(schema.as_str().unwrap()).unwrap();
            assert_eq!(parsed["type"], expected, "enum={schema}");
        }
        // 已有 type 时不得覆盖。
        let mut typed = json!({"type": "number", "enum": [1, 2]});
        rewrite_parameters_for_kimi(&mut typed);
        let parsed: Value = serde_json::from_str(typed.as_str().unwrap()).unwrap();
        assert_eq!(parsed["type"], "number");
    }

    /// 重写必须幂等：对已重写结果再跑一遍，输出逐字不变。
    #[test]
    fn kimi_schema_rewrite_is_idempotent() {
        let original = json!({
            "$schema": "http://json-schema.org/draft-07/schema#",
            "type": "object",
            "$defs": {"X": {"type": "string", "enum": ["a"]}},
            "properties": {
                "x": {"$ref": "#/$defs/X"},
                "y": {"anyOf": [{"type": "integer"}]},
                "z": {"enum": [true]}
            }
        });
        let mut first = original.clone();
        rewrite_parameters_for_kimi(&mut first);
        let once = first.as_str().unwrap().to_string();

        let mut second = Value::String(once.clone());
        rewrite_parameters_for_kimi(&mut second);
        let twice = second.as_str().unwrap().to_string();
        assert_eq!(once, twice, "第二次重写结果必须与第一次一致");
    }

    /// 多支 `anyOf` 属复杂结构：保持原样并给出告警，不猜测塌陷。
    #[test]
    fn kimi_schema_keeps_complex_anyof_and_reports_warning() {
        let mut parameters = json!({"anyOf": [{"type": "string"}, {"type": "null"}]});
        let warnings = rewrite_parameters_for_kimi(&mut parameters);
        assert!(warnings.iter().any(|w| w.contains("anyOf")));
        let schema: Value = serde_json::from_str(parameters.as_str().unwrap()).unwrap();
        assert_eq!(
            schema["anyOf"].as_array().unwrap().len(),
            2,
            "多支 anyOf 不得塌陷"
        );
    }

    /// parameters 本身是 JSON 字符串时也要能解析并重写。
    #[test]
    fn kimi_schema_handles_string_parameters() {
        let mut parameters = Value::String(
            serde_json::to_string(&json!({
                "type": "object",
                "$defs": {"X": {"type": "string"}},
                "properties": {"x": {"$ref": "#/$defs/X"}}
            }))
            .unwrap(),
        );
        rewrite_parameters_for_kimi(&mut parameters);
        let schema: Value = serde_json::from_str(parameters.as_str().unwrap()).unwrap();
        assert_eq!(schema["properties"]["x"]["type"], "string");
    }

    /// 端到端：经 `prepare_llm_chat_body` 后，tools.parameters 是重写后的 JSON 字符串。
    #[test]
    fn kimi_schema_rewrite_runs_through_prepare() {
        let out = prepared(json!({
            "model": "glm-5.3",
            "tools": [{
                "type": "function",
                "function": {
                    "name": "Read",
                    "parameters": {
                        "type": "object",
                        "$defs": {"X": {"type": "string"}},
                        "properties": {"x": {"$ref": "#/$defs/X"}}
                    }
                }
            }],
            "messages": []
        }));
        let parameters = out["tools"][0]["function"]["parameters"]
            .as_str()
            .expect("parameters 必须是 JSON 字符串");
        let schema: Value = serde_json::from_str(parameters).unwrap();
        assert_eq!(schema["properties"]["x"]["type"], "string");
        assert_eq!(out["tools"][0]["function"]["name"], "Read");
    }

    #[test]
    fn required_fields_are_always_injected_and_stream_is_forced() {
        let out = prepared(json!({
            "model": "glm-5.3",
            "messages": [],
            "stream": false,
            "max_tokens": 1,
        }));
        // 上游只支持流式：客户端说 false，这里仍必须发 true。
        assert_eq!(out["stream"], true);
        assert_eq!(out["function"], function_for(TraeVariant::TraeWork));
        assert_eq!(out["app_id"], TRAE_APP_ID);
        // ★ issue #154 C03：断言「发出去的」取值（带环境变量覆盖），而不是常量默认值。
        assert_eq!(out["ide_version"], ide_version());
        assert_eq!(out["ide_version_code"], ide_version_code());
        assert_eq!(out["workspace_id"], "e04cdd");
        assert_eq!(out["mode"], "FunctionCall");
        assert_eq!(out["user_id"], "u1");
        assert_eq!(out["device_id"], "dev1");
        assert_eq!(out["machine_id"], "mach1");
        assert_eq!(out["config_name"], "glm-5.3");
        assert_eq!(out["model_name"], "glm-5.3__dev");
        // 生成型字段必须存在且形如 UUID。
        for key in ["conversation_id", "session_id", "project_id"] {
            let value = out[key].as_str().expect(key);
            assert!(uuid::Uuid::parse_str(value).is_ok(), "{key}={value}");
        }
    }

    #[test]
    fn missing_model_uses_the_default() {
        let out = prepared(json!({"messages": []}));
        assert_eq!(out["config_name"], "DeepSeek-V4-Flash");
        assert_eq!(out["model_name"], "deepseek_v4_flash__dev");
    }

    #[test]
    fn invalid_json_is_passed_through_untouched() {
        let raw = b"not json at all";
        assert_eq!(
            prepare_llm_chat_body(raw, TraeVariant::TraeWork, "m", "u", "d", "m", true),
            raw.to_vec()
        );
        // 合法 JSON 但不是对象，同样原样返回。
        let array = b"[1,2,3]";
        assert_eq!(
            prepare_llm_chat_body(array, TraeVariant::TraeWork, "m", "u", "d", "m", true),
            array.to_vec()
        );
    }

    #[test]
    fn model_and_stream_readers_are_defensive() {
        assert_eq!(model_of(&json!({"model": "x"}), "d"), "x");
        assert_eq!(model_of(&json!({"model": "  "}), "d"), "d");
        assert_eq!(model_of(&json!({}), "d"), "d");
        assert!(!wants_stream(&json!({})));
        assert!(wants_stream(&json!({"stream": true})));
    }

    /// ★ issue #101：静态兜底清单**不得**顺带断言图片能力。
    ///
    /// 静态清单没有变体上下文（`scope = None`），而且它连模型名都可能是过时的 ——
    /// 在这种清单上写 `supports_images` 等于凭空造一个事实。
    #[test]
    fn static_fallback_does_not_declare_image_capability() {
        let response = models_response();
        let first = &response["data"][0];
        assert!(
            first.get("supports_images").is_none(),
            "静态兜底清单不得声明图片能力：{first}"
        );
        assert!(first.get("architecture").is_none());
    }

    /// ★★ 护栏：静态兜底清单**内容**必须与「实测可调」一致（issue #4 后续报障的正题）。
    ///
    /// 反例（改坏会红）：
    /// - 把 `openrouter//stealth/ox-alpha` 加回去 ⇒ 它在 `solo_work_lite` 下**实测被
    ///   上游 `4001` 拒**，客户端读不到时就会对外宣传一个调不动的模型；
    /// - 把 `doubao-seed-2.0-code` 加回去 ⇒ 它属于 `solo_coder`，在 `solo_work_lite`
    ///   下同样 `4001`（它就是改造前「27 条里 11 条调不动」的一员）；
    /// - 把默认模型从清单里删掉 ⇒ 卡片会显示一个「默认 X」但 X 不在清单里。
    #[test]
    fn static_fallback_list_matches_measured_servable_names() {
        // 实测被上游拒绝的条目**不得**出现在对外清单里。
        assert!(
            !MODEL_NAMES.contains(&"openrouter//stealth/ox-alpha"),
            "第三方路由条目实测 4001，不得宣传"
        );
        assert!(
            !MODEL_NAMES.contains(&"doubao-seed-2.0-code"),
            "属于 solo_coder，在 solo_work_lite 下实测 4001"
        );

        // 默认模型必须在清单里（否则「默认 X」指向一个列不出来的名字）。
        assert!(
            MODEL_NAMES.contains(&TRAE_DEFAULT_MODEL),
            "默认模型 {TRAE_DEFAULT_MODEL} 必须在兜底清单里"
        );

        // 客户端 `solo_work_lite` 那批（实测接受）必须在清单里。
        for name in [
            "Doubao-Seed-Evolving",
            "step-5-preview",
            "deepseek-v4.1-flash",
            "qwen3.8-max",
            "DeepSeek-V4-Flash-Official",
        ] {
            assert!(MODEL_NAMES.contains(&name), "实测可调的 {name} 不该被删掉");
        }

        // 每个名字都必须能解析出非空的 config_name / model_name（派生规则生效）。
        for name in MODEL_NAMES {
            let (config_name, model_name) = model_config(name);
            assert!(
                !config_name.is_empty() && !model_name.is_empty(),
                "{name} 解析为空"
            );
            assert!(
                model_name.ends_with("__dev"),
                "{name} 的 model_name 应为 __dev 形态"
            );
        }
    }

    #[test]
    fn models_response_lists_every_name_as_openai_objects() {
        let response = models_response();
        let data = response["data"].as_array().unwrap();
        // 一个模型一条记录（Max Mode 是策略，不再产生影子条目）。
        assert_eq!(data.len(), MODEL_NAMES.len());
        assert_eq!(data[0]["object"], "model");
        assert_eq!(response["object"], "list");
        for name in MODEL_NAMES {
            assert!(
                data.iter().any(|row| row["id"] == *name),
                "基础条目 {name} 不该被变体挤掉"
            );
        }
    }

    /// 客户端清单里的**真实**上下文窗口优先；取不到时回落既有常量（形状不退化）。
    #[test]
    fn models_response_from_uses_real_context_window_and_falls_back() {
        let response = models_response_from(
            vec![("a", Some(256_000), None), ("b", None, None)],
            None,
            None,
            true,
        );
        let data = response["data"].as_array().unwrap();

        assert_eq!(data[0]["id"], "a");
        assert_eq!(data[0]["context_length"], 256_000);
        assert_eq!(data[1]["id"], "b");
        assert_eq!(
            data[1]["context_length"], DEFAULT_CONTEXT_LENGTH,
            "取不到窗口必须回落成数值，不能是 null —— 老客户端会直接读这个字段"
        );
    }

    // -----------------------------------------------------------------------
    // Max Mode（issue #53 三版：逐模型读官方目录，不写死 1M）
    // -----------------------------------------------------------------------

    /// ★★ 护栏：每个模型的窗口**按它自己的目录值**声明，上限不是统一的 1M。
    ///
    /// 反例（改坏会红）：把 `max` 当成常量 1M ⇒ `mimo-v2.6-pro`（981504）与
    /// `Doubao-Seed-2.1-Turbo`（无更高上限）都会被虚报。
    #[test]
    fn catalog_decides_per_model_window_and_max_mode_flag() {
        catalog::install_for_test(
            TraeVariant::TraeWork,
            vec![
                ("glm-5.3", Some(200_000), Some(1_000_000)),
                ("mimo-v2.6-pro", Some(200_000), Some(981_504)),
                ("Doubao-Seed-2.1-Turbo", Some(256_000), Some(256_000)),
            ],
        );
        let body = models_response_from(
            vec![
                ("glm-5.3", Some(200_000), None),
                ("mimo-v2.6-pro", Some(200_000), None),
                ("Doubao-Seed-2.1-Turbo", Some(256_000), None),
                ("kimi-k2.6", Some(200_000), None),
            ],
            None,
            Some(TraeVariant::TraeWork),
            true,
        );
        let data = body["data"].as_array().unwrap();
        // 1M 与 981k 两档都落到客户端安全档 900k（理由见 `CLIENT_SAFE_CONTEXT_WINDOW`）；
        // 低于安全档的模型（256k / 200k）原样透出 —— 那两条才是「目录说多少就是多少」的证据。
        assert_eq!(
            data[0]["context_length"], 900_000,
            "glm-5.3 的 1M 压到安全档"
        );
        assert_eq!(data[0]["max_mode"], true);
        assert_eq!(
            data[1]["context_length"], 900_000,
            "981_504 也高于安全档 ⇒ 同样收窄"
        );
        assert_eq!(data[1]["max_mode"], true);
        assert_eq!(
            data[2]["context_length"], 256_000,
            "上限与默认相同的模型只声明 256k"
        );
        assert_eq!(data[2]["max_mode"], false);
        assert_eq!(
            data[3]["context_length"], 200_000,
            "目录里没有的模型回落到客户端清单给的窗口，不猜"
        );
        assert_eq!(data[3]["max_mode"], false);
    }

    /// ★★ 护栏：Max Mode **关掉**时按 `dev` 声明、且不注入 —— 开关必须两端一致。
    ///
    /// 反例（改坏会红）：只改清单不改注入（或反之）⇒ 用户「关了开关，请求里还在发
    /// is_max_mode」，或者「声明 200k、实际仍按 1M 花额度」。
    #[test]
    fn max_mode_switch_off_declares_dev_and_skips_injection() {
        catalog::install_for_test(
            TraeVariant::GlobalTraeCode,
            vec![("glm-5.3", Some(200_000), Some(1_000_000))],
        );
        let entries = vec![("glm-5.3", Some(200_000), None)];

        let off = models_response_from(
            entries.clone(),
            None,
            Some(TraeVariant::GlobalTraeCode),
            false,
        );
        assert_eq!(off["data"][0]["context_length"], 200_000, "关闭时声明 dev");
        assert_eq!(off["data"][0]["max_mode"], false);

        let on = models_response_from(entries, None, Some(TraeVariant::GlobalTraeCode), true);
        assert_eq!(
            on["data"][0]["context_length"], 900_000,
            "开启时声明 max（1M 收窄到客户端安全档）"
        );
        assert_eq!(on["data"][0]["max_mode"], true);

        let prepare = |max_mode: bool| -> Value {
            let converted = prepare_llm_chat_body(
                br#"{"model":"glm-5.3","messages":[{"role":"user","content":"hi"}]}"#,
                TraeVariant::GlobalTraeCode,
                "default",
                "uid",
                "device",
                "machine",
                max_mode,
            );
            serde_json::from_slice(&converted).expect("合法 JSON")
        };
        assert!(prepare(true).get("is_max_mode").is_some(), "开启时必须注入");
        assert!(
            prepare(false).get("is_max_mode").is_none(),
            "关闭时不得注入 is_max_mode"
        );
    }

    /// 禁用过滤：被禁用的模型整条消失。
    #[test]
    fn disabled_models_are_filtered_out() {
        let mut disabled = BTreeSet::new();
        disabled.insert("glm-5.3".to_string());
        let body = models_response_from(
            vec![("glm-5.3", None, None), ("kimi-k3", None, None)],
            Some(&disabled),
            None,
            true,
        );
        let ids: Vec<&str> = body["data"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| row["id"].as_str())
            .collect();
        assert_eq!(ids, vec!["kimi-k3"]);
    }

    /// ★★ 护栏：请求侧只对「目录里 `max > dev`」的模型注入 `is_max_mode`。
    ///
    /// 反例（改坏会红）：给所有模型都注入 ⇒ 上游对不支持 Max Mode 的模型报 4001，
    /// 用户「什么都没改却用不了了」。
    #[test]
    fn prepare_body_injects_max_mode_only_when_catalog_says_so() {
        catalog::install_for_test(
            TraeVariant::Global,
            vec![
                ("glm-5.3", Some(200_000), Some(1_000_000)),
                ("Doubao-Seed-2.1-Turbo", Some(256_000), Some(256_000)),
            ],
        );
        let prepare = |src: &[u8]| -> Value {
            let converted = prepare_llm_chat_body(
                src,
                TraeVariant::Global,
                "default",
                "uid",
                "device",
                "machine",
                true,
            );
            serde_json::from_slice(&converted).expect("合法 JSON")
        };

        // max > dev：注入，且模型名不被改写。
        let body = prepare(br#"{"model":"glm-5.3","messages":[{"role":"user","content":"hi"}]}"#);
        assert_eq!(body["is_max_mode"], true);
        assert_eq!(body["model"], "glm-5.3");
        assert_eq!(body["config_name"], "glm-5.3");
        assert_eq!(body["model_name"], "glm-5.3__dev");
        assert_eq!(
            body["prompt_max_tokens"], 168_000,
            "Max Mode 也固定 168000 —— 上游拒绝 1M 值"
        );

        // max == dev（上限没有更高）：不注入。
        let body = prepare(
            br#"{"model":"Doubao-Seed-2.1-Turbo","messages":[{"role":"user","content":"hi"}]}"#,
        );
        assert!(
            body.get("is_max_mode").is_none(),
            "上限与默认相同的模型不得注入 Max Mode"
        );

        // 目录里没有的模型：不注入。
        let body = prepare(br#"{"model":"kimi-k2.6","messages":[{"role":"user","content":"hi"}]}"#);
        assert!(body.get("is_max_mode").is_none());
    }

    /// ★★ P1-1 回归：**生产 `catalog::parse` 路径**构造「raw `max>dev` 但 `widened=false`」
    /// 组合（`install_for_test` 会按 `max>dev` 自动置 `widened=true`，构造不出该组合）。
    ///
    /// 钉住两条口径解耦：
    /// 1. **请求侧**用 raw：总开关开、`max_mode_wire` 关时，deepseek 请求体仍注入
    ///    `is_max_mode=true`，但模型名保持 `__dev`、不注入 `user_message_context`；
    /// 2. **`/v1/models` 侧**保持保守：gated `context_for` 在 `widened=false` 时只给 `dev`，
    ///    `context_length == dev`、`max_mode == false`、`context_length_max` 不得抬成 1M；
    /// 3. `max_mode_wire` 打开时才切 `__max`，`prompt_max_tokens = raw max − 回复预算`。
    #[test]
    fn production_parse_widened_false_drives_request_raw_but_models_stays_gated() {
        // 上游目录 JSON：deepseek 条目 dev < max；生产 parse 恒置 widened=false。
        const FIXTURE: &str = r#"{
          "function_configs": [{
            "function": "chat_v3",
            "config_info_list": [{
              "config_name": "deepseek-v4.1-flash",
              "context_window_tokens": { "dev": 120000, "max": 1000000 }
            }]
          }]
        }"#;
        let catalog = catalog::parse(FIXTURE).expect("生产 parse 必须可解析");
        assert_eq!(catalog.entries.len(), 1);
        assert!(
            !catalog.entries[0].widened,
            "生产 parse 不得自行置 widened（无真机 WIDENED 证据）"
        );
        catalog::install_parsed_for_test(TraeVariant::TraeMerged, &catalog);

        let raw_request =
            br#"{"model":"deepseek-v4.1-flash","messages":[{"role":"user","content":"hi"}]}"#;

        // ① 请求侧：总开关开、wire 关 ⇒ 注入 is_max_mode，但不切 __max / 不注入上下文。
        let wire_off = prepare_with_options(
            raw_request,
            PrepareOptions {
                max_mode: true,
                budget_inject: false,
                max_mode_wire: false,
            },
            None,
        );
        assert_eq!(wire_off["is_max_mode"], true, "raw max>dev 即应注入");
        assert_eq!(wire_off["model_name"], "deepseek-v4.1-flash__dev");
        assert!(
            wire_off.get("user_message_context").is_none(),
            "wire 关闭时不得注入 user_message_context"
        );
        assert_eq!(
            wire_off["prompt_max_tokens"], 168_000,
            "预算注入关 ⇒ 历史兜底值"
        );

        // ② /v1/models（issue #310）：Max Mode 开启时按 raw 目录声明 max 档，
        //    不再因生产 parse 的 widened=false 被压回 dev。
        let models = models_response_from(
            vec![("deepseek-v4.1-flash", Some(120_000), None)],
            None,
            Some(TraeVariant::TraeMerged),
            true,
        );
        let row = models["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == "deepseek-v4.1-flash")
            .expect("该模型应在清单中");
        assert_eq!(
            row["context_length"], 900_000,
            "Max Mode 开启时声明 raw max（1M 收窄到客户端安全档 900k）"
        );
        assert_eq!(row["max_mode"], true, "raw max>dev 时清单必须标 max_mode");
        assert_eq!(
            row["context_length_max"], 900_000,
            "context_length_max 与声明窗口同口径"
        );
        assert_ne!(row["context_length"], 1_000_000);

        // ③ wire 开：__max 后缀 + raw max − 回复预算（入站 max_tokens=64000）。
        let wire_on = prepare_with_options(
            br#"{"model":"deepseek-v4.1-flash","max_tokens":64000,"messages":[]}"#,
            PrepareOptions {
                max_mode: true,
                budget_inject: false,
                max_mode_wire: true,
            },
            None,
        );
        assert_eq!(wire_on["model_name"], "deepseek-v4.1-flash__max");
        assert_eq!(wire_on["is_max_mode"], true);
        assert_eq!(
            wire_on["user_message_context"]["model_info"]["prompt_max_tokens"],
            1_000_000 - 64_000,
            "wire 打开时用 raw max 算 prompt_max_tokens"
        );

        // ③b wire 开但客户端没传 max_tokens、也没条目预算：用兜底回复预算也切 __max，
        //    不再退回 __dev（issue #310）。
        let wire_fallback = prepare_with_options(
            raw_request,
            PrepareOptions {
                max_mode: true,
                budget_inject: false,
                max_mode_wire: true,
            },
            None,
        );
        assert_eq!(wire_fallback["model_name"], "deepseek-v4.1-flash__max");
        assert_eq!(wire_fallback["max_tokens"], 64_000);
        assert_eq!(
            wire_fallback["user_message_context"]["model_info"]["prompt_max_tokens"],
            1_000_000 - 64_000
        );

        // ④ 目录缺失的模型仍不猜：请求侧不注入，清单侧回落到条目窗口。
        let unknown = prepare_with_options(
            br#"{"model":"kimi-k2.6","messages":[]}"#,
            PrepareOptions {
                max_mode: true,
                budget_inject: false,
                max_mode_wire: false,
            },
            None,
        );
        assert!(unknown.get("is_max_mode").is_none());
        let fallback = models_response_from(
            vec![("kimi-k2.6", Some(200_000), None)],
            None,
            Some(TraeVariant::TraeMerged),
            true,
        );
        let fallback_row = &fallback["data"][0];
        assert_eq!(fallback_row["context_length"], 200_000);
        assert_eq!(fallback_row["max_mode"], false);

        // ⑤ 客户端清单条目自带 `context_window_max = 1M`、官方目录没有该模型时，
        //    Max Mode 开启仍按该条目上限声明（收窄到安全档 900k）。
        let with_client_max = models_response_from(
            vec![("kimi-k2.6", Some(200_000), Some(1_000_000))],
            None,
            Some(TraeVariant::TraeMerged),
            true,
        );
        let client_max_row = &with_client_max["data"][0];
        assert_eq!(
            client_max_row["context_length"], 900_000,
            "目录缺失时回落到客户端清单的上限档"
        );
        assert_eq!(client_max_row["max_mode"], true);
        assert_eq!(
            client_max_row["context_length_max"], 900_000,
            "上限档与声明窗口同口径：{}",
            client_max_row["context_length_max"]
        );

        // 关闭 Max Mode 时同一份数据只声明 dev。
        let off = models_response_from(
            vec![("kimi-k2.6", Some(200_000), Some(1_000_000))],
            None,
            Some(TraeVariant::TraeMerged),
            false,
        );
        assert_eq!(off["data"][0]["context_length"], 200_000);
        assert_eq!(off["data"][0]["max_mode"], false);
    }

    // -----------------------------------------------------------------------
    // 条目预算（issue #154 A02：按客户端清单里该模型的条目发，而不是死值）
    // -----------------------------------------------------------------------

    fn budget(max: Option<i64>, prompt: Option<i64>) -> TraeEntryBudget {
        TraeEntryBudget {
            function: TRAE_FUNCTION_CHAT_V3,
            config_name: "deepseek-v4.1-pro".into(),
            model_name: "deepseek-v4.1-pro__dev".into(),
            max_tokens: max,
            prompt_max_tokens: prompt,
            max_window: Some(1_000_000),
            source: "client-cache".into(),
        }
    }

    fn prepare_with(raw: &[u8], enabled: bool, budget: Option<&TraeEntryBudget>) -> Value {
        prepare_with_options(
            raw,
            PrepareOptions {
                max_mode: false,
                budget_inject: enabled,
                max_mode_wire: false,
            },
            budget,
        )
    }

    fn prepare_with_options(
        raw: &[u8],
        options: PrepareOptions,
        budget: Option<&TraeEntryBudget>,
    ) -> Value {
        serde_json::from_slice(&prepare_llm_chat_body_with_options(
            raw,
            TraeVariant::TraeMerged,
            "default",
            "uid",
            "device",
            "machine",
            options,
            budget,
        ))
        .expect("合法 JSON")
    }

    /// ★★ 护栏（A02）：开关打开 + 有条目 ⇒ 按条目发 `max_tokens / prompt_max_tokens`。
    ///
    /// 反例（改坏会红）：继续发死值 168000 且不带 max_tokens ⇒ 与客户端口径不一致。
    #[test]
    fn prepare_body_uses_entry_budget_when_enabled() {
        let body = prepare_with(
            br#"{"model":"deepseek-v4.1-pro","messages":[]}"#,
            true,
            Some(&budget(Some(64_000), Some(936_000))),
        );
        assert_eq!(body["max_tokens"], 64_000);
        assert_eq!(body["prompt_max_tokens"], 936_000);
        // 预算只影响数值，function 仍按程序位派生。
        assert_eq!(body["function"], "chat_v3");
        assert_eq!(body["model_name"], "deepseek-v4.1-pro__dev");
    }

    /// ★ 开关关 / 没读到条目 ⇒ 逐字保持历史 168000，且不凭空发 `max_tokens`。
    #[test]
    fn prepare_body_falls_back_to_168000_without_entry_budget() {
        let raw = br#"{"model":"deepseek-v4.1-pro","messages":[]}"#;
        // ① 开关关（灰度默认）：即使传了条目也不得生效。
        let off = prepare_with(raw, false, Some(&budget(Some(64_000), Some(936_000))));
        assert_eq!(off["prompt_max_tokens"], 168_000);
        assert!(
            off.get("max_tokens").is_none(),
            "开关关闭时不得注入 max_tokens"
        );
        // ② 开关开但读不到条目（直连清单 / 静态兜底）：同样回落 168000。
        let missing = prepare_with(raw, true, None);
        assert_eq!(missing["prompt_max_tokens"], 168_000);
        assert!(
            missing.get("max_tokens").is_none(),
            "无条目时不得凭空发 max_tokens"
        );
    }

    /// ★ 条目未声明 `prompt_max_tokens` ⇒ 该项回落 168000；`max_tokens` 仍按条目。
    #[test]
    fn prepare_body_keeps_168000_when_entry_lacks_prompt_budget() {
        let body = prepare_with(
            br#"{"model":"deepseek-v4.1-pro","messages":[]}"#,
            true,
            Some(&budget(Some(32_000), None)),
        );
        assert_eq!(body["max_tokens"], 32_000);
        assert_eq!(body["prompt_max_tokens"], 168_000);
    }

    /// ★ 入站 `max_tokens` 与条目值取**较小者**：短请求不被放大，大请求按条目封顶。
    #[test]
    fn prepare_body_clamps_inbound_max_tokens_to_entry() {
        let smaller = prepare_with(
            br#"{"model":"deepseek-v4.1-pro","max_tokens":4096,"messages":[]}"#,
            true,
            Some(&budget(Some(64_000), Some(936_000))),
        );
        assert_eq!(smaller["max_tokens"], 4_096);

        let larger = prepare_with(
            br#"{"model":"deepseek-v4.1-pro","max_tokens":999999,"messages":[]}"#,
            true,
            Some(&budget(Some(64_000), Some(936_000))),
        );
        assert_eq!(larger["max_tokens"], 64_000);
    }

    /// ★★ 护栏（A02 / 决策 D3）：Max 请求侧改写是**独立开关**，且只对目录
    /// 「`max > dev`」的模型生效；清单侧不产生 `-max` 影子条目。
    #[test]
    fn prepare_body_rewrites_max_wire_only_when_switched_on() {
        catalog::install_for_test(
            TraeVariant::TraeMerged,
            vec![("deepseek-v4.1-pro", Some(116_000), Some(1_000_000))],
        );
        let raw = br#"{"model":"deepseek-v4.1-pro","messages":[]}"#;
        let b = budget(Some(64_000), Some(936_000));
        let options = |wire: bool| PrepareOptions {
            max_mode: true,
            budget_inject: true,
            max_mode_wire: wire,
        };

        // 关：维持 `__dev`，不补 user_message_context。
        let off = prepare_with_options(raw, options(false), Some(&b));
        assert_eq!(off["model_name"], "deepseek-v4.1-pro__dev");
        assert!(off.get("user_message_context").is_none());

        // 开：`__max` + `window - max_tokens`。
        let on = prepare_with_options(raw, options(true), Some(&b));
        assert_eq!(on["model_name"], "deepseek-v4.1-pro__max");
        assert_eq!(on["is_max_mode"], true);
        assert_eq!(
            on["user_message_context"]["model_info"]["prompt_max_tokens"], 936_000,
            "1_000_000 − 64_000"
        );

        // 缺回复预算（预算注入关、入站也没给 max_tokens）：用兜底回复预算仍能切 __max
        // （issue #310），不再退回 __dev。
        let fallback = prepare_with_options(
            raw,
            PrepareOptions {
                max_mode: true,
                budget_inject: false,
                max_mode_wire: true,
            },
            None,
        );
        assert_eq!(fallback["model_name"], "deepseek-v4.1-pro__max");
        assert_eq!(fallback["max_tokens"], 64_000);
        assert_eq!(
            fallback["user_message_context"]["model_info"]["prompt_max_tokens"],
            1_000_000 - 64_000
        );

        // 目录不支持 Max（无 max 档）⇒ 即使开关全开也不改写。
        let plain = prepare_with_options(
            br#"{"model":"kimi-k2.6","messages":[]}"#,
            options(true),
            None,
        );
        assert_eq!(plain["model_name"], "kimi-k2.6__dev");
        assert!(plain.get("user_message_context").is_none());
    }

    /// 历史别名也要正确得到 `__max`（复用 `model_config` 的归一）。
    #[test]
    fn max_model_name_reuses_alias_mapping() {
        assert_eq!(
            max_model_name("deepseek-v4.1-pro"),
            "deepseek-v4.1-pro__max"
        );
        assert_eq!(
            max_model_name("deepseek-v4-flash"),
            "deepseek_v4_flash__max",
            "别名派生出的下划线形态必须原样保留"
        );
    }

    /// 取请求体模型名：解析失败 / 缺键都回落默认值（路由层查预算用）。
    #[test]
    fn requested_model_reads_body_and_falls_back() {
        assert_eq!(requested_model(br#"{"model":" glm-5.3 "}"#, "d"), "glm-5.3");
        assert_eq!(requested_model(br#"{"messages":[]}"#, "d"), "d");
        assert_eq!(requested_model(b"not json", "d"), "d");
    }

    /// ★★ 护栏：`function` **按程序位分家，不按区域**（issue #4 的核心修复）。
    ///
    /// 反例（改坏会红）：写死一个常量 ⇒ TraeCode 的模型全部 `4001 param is invalid`
    /// （上游按 function 做白名单，2026-09-30 实测）。
    #[test]
    fn function_is_per_program_not_per_region() {
        // TraeWork 家族（国内 + 国际）用 chat 分组 `solo_work_lite`。
        assert_eq!(function_for(TraeVariant::TraeWork), TRAE_FUNCTION_SOLO_WORK);
        assert_eq!(function_for(TraeVariant::Global), TRAE_FUNCTION_SOLO_WORK);
        // TraeCode 家族用 `chat_v3`（实测能调 glm-5.3-flash）。
        assert_eq!(function_for(TraeVariant::Trae), TRAE_FUNCTION_CHAT_V3);
        assert_eq!(
            function_for(TraeVariant::GlobalTraeCode),
            TRAE_FUNCTION_CHAT_V3
        );
        // ★ 两个家族必须**不同** —— 否则「分家」等于没分。
        assert_ne!(
            function_for(TraeVariant::TraeWork),
            function_for(TraeVariant::Trae)
        );
        // 同一区域内的两条程序位也必须不同（判据是程序，不是区域）。
        assert_ne!(
            function_for(TraeVariant::TraeWork),
            function_for(TraeVariant::Trae),
            "国内版两条程序位的 function 不能相同"
        );
    }

    /// ★ 端到端（构造层）：TraeCode 变体发出的请求体里 `function` 必须是 `chat_v3`。
    ///
    /// 上面那条只钉住映射函数；这条钉住**真的写进了 body**（防止有人改了常量却漏接线）。
    #[test]
    fn trae_code_body_carries_chat_v3() {
        let bytes = serde_json::to_vec(&json!({
            "model": "glm-5.3-flash",
            "messages": [{"role": "user", "content": "ping"}],
        }))
        .unwrap();

        let out: Value = serde_json::from_slice(&prepare_llm_chat_body(
            &bytes,
            TraeVariant::Trae,
            "glm-5.3-flash",
            "u1",
            "dev1",
            "mach1",
            true,
        ))
        .unwrap();

        assert_eq!(out["function"], TRAE_FUNCTION_CHAT_V3);
        // 客户端清单里没有 `config_name` 字段 ⇒ 只能派生，派生结果必须原样是模型名。
        assert_eq!(out["config_name"], "glm-5.3-flash");
        assert_eq!(out["model_name"], "glm-5.3-flash__dev");
    }

    /// ★★ 护栏：`/v1/models` **只列本 function 分组里的模型**。
    ///
    /// 反例（改坏会红）：改回「全分组并集」⇒ 本机实测 TraeWork 会列出
    /// 27 条，其中 11 条（`solo_coder` 等分组）**宣传了但 4001 调不动** ——
    /// 正是 issue #4 那句「看得见、调不动」，只是换了一批模型。
    #[test]
    fn servable_entries_lists_chat_chain_and_filters_unavailable() {
        let list = |groups: Vec<ClientModelGroup>| ClientModelList {
            variant: "trae_work".into(),
            variant_label: "TraeWork CN".into(),
            source: "client-cache".into(),
            read_at: 0,
            data_dir: None,
            uid: None,
            groups,
            servable_names: Vec::new(),
            note: None,
        };
        let group = |function: &str, names: &[&str]| ClientModelGroup {
            function: function.into(),
            models: names.iter().map(|name| client_model(name, None)).collect(),
        };

        // TraeWork: walks chat priority chain (solo_work_lite -> solo_agent -> solo_coder ...).
        let work = list(vec![
            group("solo_work_lite", &["glm-5.3", "deepseek-v4.1-flash"]),
            group("solo_coder", &["Doubao-Seed-Code"]),
            group("code_reviewer", &["code-review-judge"]),
        ]);
        assert_eq!(
            servable_entries(&work, TraeVariant::TraeWork)
                .iter()
                .map(|(name, func, ..)| (*name, *func))
                .collect::<Vec<_>>(),
            vec![
                ("glm-5.3", "solo_work_lite"),
                ("deepseek-v4.1-flash", "solo_work_lite"),
                ("Doubao-Seed-Code", "solo_coder"),
            ]
        );

        // TraeCode: chat_v3 takes priority over solo_agent; non-chat groups stay excluded.
        let code = list(vec![
            group("solo_agent", &["agent-only", "glm-5.3-flash"]),
            group("chat_v3", &["glm-5.3-flash", "qwen3.8-flash"]),
            group("refactor", &["refactor_scoper"]),
            group("code_reviewer", &["code-review-judge"]),
        ]);
        assert_eq!(
            servable_entries(&code, TraeVariant::Trae)
                .iter()
                .map(|(name, func, ..)| (*name, *func))
                .collect::<Vec<_>>(),
            vec![
                ("glm-5.3-flash", "chat_v3"),
                ("qwen3.8-flash", "chat_v3"),
                ("agent-only", "solo_agent"),
            ]
        );

        // Only non-chat / unrecognized groups => returns empty (never leaks non-chat models).
        let non_chat_only = list(vec![
            group("refactor", &["refactor_scoper"]),
            group("code_reviewer", &["code-review-judge"]),
        ]);
        assert!(servable_entries(&non_chat_only, TraeVariant::TraeWork).is_empty());

        // Filters offline / invisible / config_switch off / non-chat usage / custom / bypass.
        let mut offline = client_model("offline-model", None);
        offline.status = Some(false);
        let mut switch_off = client_model("switch-off", None);
        switch_off.config_switch_off = true;
        let mut custom = client_model("custom-model", None);
        custom.is_custom_model = true;
        let mut embedding = client_model("embed-model", None);
        embedding.usage = Some("embedding".to_string());
        let filtered = list(vec![ClientModelGroup {
            function: "solo_work_lite".into(),
            models: vec![
                client_model("glm-5.3", None),
                client_model_with("openrouter//stealth/ox-alpha", None, true),
                offline,
                switch_off,
                custom,
                embedding,
            ],
        }]);
        assert_eq!(
            servable_entries(&filtered, TraeVariant::TraeWork)
                .iter()
                .map(|(name, ..)| *name)
                .collect::<Vec<_>>(),
            vec!["glm-5.3"],
        );

        // Deduplicates within same group while preserving order.
        let dup = list(vec![group("chat_v3", &["a", "b", "a"])]);
        assert_eq!(
            servable_entries(&dup, TraeVariant::Trae)
                .iter()
                .map(|(name, ..)| *name)
                .collect::<Vec<_>>(),
            vec!["a", "b"]
        );
    }

    #[test]
    fn empty_models_response_has_empty_data_without_stale_static_fallback() {
        let empty = empty_models_response();
        assert_eq!(empty["object"], "list");
        let data = empty["data"].as_array().unwrap();
        assert!(data.is_empty());
        assert!(empty.to_string().contains("[]"));

        // Verify non-chat-only list produces zero servable entries (no static fallback leak).
        let non_chat_list = ClientModelList {
            variant: "trae_merged".into(),
            variant_label: "Trae CN".into(),
            source: "client-cache".into(),
            read_at: 0,
            data_dir: None,
            uid: None,
            groups: vec![ClientModelGroup {
                function: "refactor".into(),
                models: vec![client_model("internal-refactor", None)],
            }],
            servable_names: Vec::new(),
            note: None,
        };
        assert!(servable_entries(&non_chat_list, TraeVariant::TraeMerged).is_empty());
    }

    fn client_model(name: &str, context_window: Option<i64>) -> ClientModel {
        client_model_with(name, context_window, false)
    }

    /// 同上，但可指定 `is_bypass`（第三方路由条目）。
    fn client_model_with(name: &str, context_window: Option<i64>, is_bypass: bool) -> ClientModel {
        ClientModel {
            name: name.to_string(),
            display_name: name.to_string(),
            model_type: String::new(),
            multimodal: false,
            is_default: false,
            is_preset: true,
            is_new: false,
            is_beta: false,
            is_bypass,
            context_window,
            context_window_max: None,
            prompt_max_tokens: None,
            max_tokens: None,
            // issue #65 的能力字段：网关对外清单暂不声明它们（管理面直接读客户端清单），
            // 这里只需给夹具一个合法值。
            credits_rate: None,
            discount_rate: None,
            discount_before_rate: None,
            discount_percent: None,
            discount_time_windows: Vec::new(),
            discount_time_zone: None,
            free_campaign: false,
            free_activity_id: None,

            efforts: Vec::new(),
            default_effort: None,
            thinking: buddy_switch_core::modules::trae::model_list::ThinkingSupport::Unknown,
            // issue #154 C04：证据字段，夹具默认「上游未下发」。
            config_source: None,
            // issue #154 B01/B02：core `ClientModel` 新增的上下文/状态/展示字段，
            // 测试夹具统一给默认值（生产代码不依赖它们）。
            context_window_tokens: None,
            status: None,
            usage: None,
            is_custom_model: false,
            provider: None,
            display_contact_config: None,
            is_invisible: false,
            config_switch_off: false,
        }
    }

    /// 构造单分组客户端清单（B01 出口过滤测试用）。
    fn plan_test_list(function: &str, models: Vec<ClientModel>) -> ClientModelList {
        ClientModelList {
            variant: "trae_work".into(),
            variant_label: "TraeWork CN".into(),
            source: "client-cache".into(),
            read_at: 0,
            data_dir: None,
            uid: None,
            groups: vec![ClientModelGroup {
                function: function.into(),
                models,
            }],
            servable_names: Vec::new(),
            note: None,
        }
    }

    /// 带套餐身份声明的模型夹具（走 `display_contact_config.access.data.identity_list`）。
    fn model_with_identity(name: &str, identities: &[i64]) -> ClientModel {
        let mut model = client_model(name, None);
        model.display_contact_config = Some(serde_json::json!({
            "access": { "data": { "identity_list": identities } }
        }));
        model
    }

    /// ★ issue #154 B01：`plan_filter` 默认关时，出口过滤函数必须原样返回（逐字一致）。
    #[test]
    fn apply_plan_filter_disabled_leaves_list_untouched() {
        let mut list = plan_test_list(
            "solo_work_lite",
            vec![
                model_with_identity("pro", &[2]),
                model_with_identity("ultra", &[3]),
            ],
        );
        apply_plan_filter(&mut list, TraeVariant::TraeWork, false, Some(&[0]));
        assert_eq!(list.groups[0].models.len(), 2, "开关关闭时不得过滤任何模型");
    }

    /// ★ issue #154 B01：开启且有套餐身份时，命中保留、无声明 fail-open 保留、不匹配剔除。
    #[test]
    fn apply_plan_filter_enabled_filters_target_group_by_identity() {
        let mut list = plan_test_list(
            "solo_work_lite",
            vec![
                model_with_identity("pro", &[2]),
                model_with_identity("ultra", &[3]),
                client_model("unmarked", None),
            ],
        );
        apply_plan_filter(&mut list, TraeVariant::TraeWork, true, Some(&[2]));
        let names: Vec<&str> = list.groups[0]
            .models
            .iter()
            .map(|model| model.name.as_str())
            .collect();
        assert_eq!(names, vec!["pro", "unmarked"]);
    }

    /// ★ issue #154 B01：权益身份读不到（`None`）时 fail-open，绝不把读取失败当 Free 误杀。
    #[test]
    fn apply_plan_filter_enabled_none_identity_fails_open() {
        let mut list = plan_test_list(
            "solo_work_lite",
            vec![
                model_with_identity("pro", &[2]),
                model_with_identity("ultra", &[3]),
            ],
        );
        apply_plan_filter(&mut list, TraeVariant::TraeWork, true, None);
        assert_eq!(list.groups[0].models.len(), 2, "身份来源未接通时全部保留");
    }

    /// ★ issue #154 B01：过滤所有可对话 `function` 分组，非对话组（`refactor`）原样不动。
    #[test]
    fn apply_plan_filter_only_target_function_group() {
        let mut list = ClientModelList {
            variant: "trae_work".into(),
            variant_label: "TraeWork CN".into(),
            source: "client-cache".into(),
            read_at: 0,
            data_dir: None,
            uid: None,
            groups: vec![
                ClientModelGroup {
                    function: "solo_work_lite".into(),
                    models: vec![model_with_identity("work-pro", &[2])],
                },
                ClientModelGroup {
                    function: "refactor".into(),
                    models: vec![model_with_identity("refactor-ultra", &[3])],
                },
            ],
            servable_names: Vec::new(),
            note: None,
        };
        apply_plan_filter(&mut list, TraeVariant::TraeWork, true, Some(&[2]));
        assert_eq!(list.groups[0].models.len(), 1, "目标对话组按套餐过滤");
        assert_eq!(list.groups[1].models.len(), 1, "非对话组不被触碰");
    }

    /// ★ issue #154 C02/C04：出口标注在开关关闭时不宣传档位；`config_source=2` 只挂 flag。
    #[test]
    fn annotate_response_entries_gate_effort_and_attach_enterprise_flag() {
        let mut effort_model = client_model("effort-model", None);
        effort_model.efforts = vec!["light".to_string(), "high".to_string()];
        effort_model.default_effort = Some("high".to_string());
        effort_model.thinking =
            buddy_switch_core::modules::trae::model_list::ThinkingSupport::Supported;
        let mut enterprise_model = client_model("ent-model", None);
        enterprise_model.config_source = Some(2);

        let list = plan_test_list("chat_v3", vec![effort_model, enterprise_model]);

        // 开关关闭：不写 reasoning_effort 档位对象；thinking 保留；企业 flag 照挂。
        let mut off = serde_json::json!({
            "data": [{"id": "effort-model"}, {"id": "ent-model"}]
        });
        annotate_response_entries(&mut off, &list, false);
        assert!(
            off["data"][0].get("reasoning_effort").is_none(),
            "关闭时 /v1/models 不得宣传档位"
        );
        assert_eq!(off["data"][0]["thinking"], "supported");
        assert_eq!(
            off["data"][1]["enterprise_builtin"], true,
            "config_source=2 只挂 flag"
        );

        // 开关开启：档位对象照常透出。
        let mut on = serde_json::json!({ "data": [{"id": "effort-model"}] });
        annotate_response_entries(&mut on, &list, true);
        assert_eq!(
            on["data"][0]["reasoning_effort"]["options"],
            serde_json::json!(["light", "high"])
        );
        assert_eq!(on["data"][0]["reasoning_effort"]["default"], "high");
    }
}
