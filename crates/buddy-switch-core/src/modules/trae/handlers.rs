//! Trae 操作层：**每条逻辑操作的唯一实现**，供两条通道共用。
//!
//! ## 为什么要有这一层
//!
//! 本仓库同一个功能有两条入口：`crates/buddy-switch-server/src/api.rs`（HTTP/webui）
//! 与 `src-tauri/src/commands.rs`（Tauri invoke）。历史教训是：`copy_sessions` 在
//! Tauri 侧原样透传报告、HTTP 侧却把报告又包了一层 `"copied"`，响应退化成
//! `{copied:{copied:[…]}}` —— **编译与单测都不会报，只有真实调用才暴露**。
//!
//! 根因不是「某一边写错了」，而是「同一个逻辑被写了两遍」。因此这里的纪律是：
//!
//! - 任何**带聚合、过滤、默认值、错误文案**的操作，实现只写在本模块；
//! - `api.rs` 与 `commands.rs` 只做「解析参数 → 调本模块 → 转 HTTP/Tauri 响应」，
//!   不得自行拼装返回对象。
//!
//! 纯转发（例如 `platform::env_status()` 已返回完整线上形态）不必包一层，
//! 直接调用即可——多包一层反而增加漂移点。

use serde_json::{json, Value};

use crate::modules::client_settings::variant_for_program;
use crate::modules::config::RunFlagGuard;
use crate::modules::trae::account::{self, Scope};
use crate::modules::trae::checkin::{self, CheckinOptions};
use crate::modules::trae::credits;
use crate::modules::trae::paths;
use crate::modules::trae::platform;
use crate::modules::trae::profile::{self, SwitchOptions};
use crate::modules::trae::region::{TraeProgram, TraeRegion};
use crate::modules::trae::settings;
use crate::modules::trae::store;
use crate::modules::trae::token_stats::TraeTokenScope;
use crate::modules::trae::variant::{self, TraeVariant};

/// 账号页需要的全部数据：账号视图 + 分组视图 + 概览计数（默认变体，兼容壳）。
pub fn accounts_overview() -> Value {
    accounts_overview_for(TraeVariant::default())
}

/// 账号页需要的全部数据（按变体分家）：账号视图 + 分组视图 + 概览计数。
///
/// 合并成一次返回而不是两次调用：前端账号页需要「分组带成员数」与「账号带 groupId」
/// 同时到位，分两次请求会出现「账号已挂到新分组但分组计数还是旧的」的闪动。
///
/// **整条链路用同一个 `variant`**：账号、分组、冷却三处都按变体分家，
/// 混用会让「冷却中 N 个」这个计数来自另一条产品线。
pub fn accounts_overview_for(variant: TraeVariant) -> Value {
    let accounts = account::list_account_views_for(variant);
    let groups = account::list_group_views_for(variant);
    let cooldowns = credits::load_cooldowns_for(variant);
    let now = chrono::Local::now().timestamp();
    let cooling = cooldowns
        .cooldowns
        .values()
        .filter(|entry| entry.until > now && !entry.error_type.is_empty())
        .count();
    let ungrouped = accounts
        .iter()
        .filter(|view| view.get("groupId").map(Value::is_null).unwrap_or(true))
        .count();
    json!({
        "accounts": accounts,
        "groups": groups,
        "total": accounts.len(),
        "cooling": cooling,
        "ungrouped": ungrouped,
    })
}

/// 签到状态：最近一次摘要 + 冷却明细 + 今日是否已有结果（默认变体，兼容壳）。
pub fn checkin_status() -> Value {
    checkin_status_for(TraeVariant::default())
}

/// 签到状态（按变体分家）：最近一次摘要 + 冷却明细 + 今日是否已有结果。
pub fn checkin_status_for(variant: TraeVariant) -> Value {
    let summary = credits::load_summary_for(variant);
    let cooldowns = credits::load_cooldowns_for(variant);
    let now = chrono::Local::now().timestamp();
    let today = store::today();
    let is_today = summary
        .time
        .as_ref()
        .map(|time| time.starts_with(&today))
        .unwrap_or(false);

    let cooldown_entries: Vec<Value> = cooldowns
        .cooldowns
        .iter()
        .filter(|(_, entry)| entry.until > now && !entry.error_type.is_empty())
        .map(|(uid, entry)| {
            json!({
                "userId": uid,
                "type": entry.error_type,
                "until": entry.until,
                "reason": entry.reason,
                "permanent": entry.until >= 9_999_999_999,
            })
        })
        .collect();

    json!({
        "summary": summary,
        "summaryIsToday": is_today,
        "cooldowns": cooldown_entries,
        "cooldownCount": cooldown_entries.len(),
        "logFile": paths::checkin_log_file_for(variant).to_string_lossy(),
    })
}

/// 积分总览：剩余积分、到期时间、签到明细、每日趋势、今日新增（默认变体，兼容壳）。
pub fn credits_overview() -> Value {
    credits_overview_for(TraeVariant::default())
}

/// 积分总览（按变体分家）：剩余积分、到期时间、签到明细、每日趋势、今日新增。
pub fn credits_overview_for(variant: TraeVariant) -> Value {
    let remaining = credits::load_remaining_for(variant);
    let history = credits::load_history_for(variant);
    let daily = credits::load_daily_for(variant);
    let today = store::today();

    // 每个账号只保留「最新日期、同日期取较大值」的一条，作为当前余额展示。
    let mut latest: std::collections::HashMap<String, &credits::CreditRecord> =
        std::collections::HashMap::new();
    for record in &history.records {
        match latest.get(&record.user_id) {
            None => {
                latest.insert(record.user_id.clone(), record);
            }
            Some(current) => {
                if record.date > current.date
                    || (record.date == current.date && record.credits > current.credits)
                {
                    latest.insert(record.user_id.clone(), record);
                }
            }
        }
    }
    let balances: Vec<Value> = latest
        .values()
        .map(|record| {
            json!({
                "userId": record.user_id,
                "credits": record.credits,
                "date": record.date,
            })
        })
        .collect();

    let today_earned: i64 = history
        .records
        .iter()
        .filter(|record| record.date == today)
        .map(|record| record.delta)
        .sum();

    json!({
        "remaining": remaining.credits,
        "expireTimes": remaining.expire_times,
        // 逐包明细（账号卡进度条的数据源）：`{ "<uid>": [CreditPackage…] }`。
        // 缺失 / 旧缓存 → `{}`（`RemainingCreditsFile.packages` 的 `#[serde(default)]`）。
        "packages": remaining.packages,
        "updatedAt": remaining.updated_at,
        "balances": balances,
        "records": history.records.iter().map(|record| json!({
            "date": record.date,
            "userId": record.user_id,
            "credits": record.credits,
            "delta": record.delta,
        })).collect::<Vec<_>>(),
        "daily": daily.snapshots.iter().map(|snapshot| json!({
            "date": snapshot.date,
            "total": snapshot.total,
            "earned": snapshot.earned,
            "consumed": snapshot.consumed,
            "hourly": snapshot.hourly.iter().map(|(hour, bucket)| json!({
                "hour": hour,
                "earned": bucket.earned,
                "consumed": bucket.consumed,
            })).collect::<Vec<_>>(),
            "hourlyFromHour": snapshot.hourly_from_hour,
            "hourlyPartial": snapshot.hourly_partial,
        })).collect::<Vec<_>>(),
        "todayEarned": today_earned,
        "historyDays": crate::modules::trae::TRAE_HISTORY_KEEP_DAYS,
        // 「官方积分消耗按模型」在 Trae 侧**无数据源**：积分只来自签到快照，
        // 不存在「产生这些积分的请求用量」这一口径。形状与文案由 `unsupported_note`
        // 单点构造（与 Token 统计页同源），页面只渲染置灰卡，不造假图表。
        "unsupported": [unsupported_note(
            "official_credit_by_model",
            "官方积分消耗按模型",
            "Trae 积分只来自签到快照，不存在「产生这些积分的请求用量」这一口径的数据源。",
        )],
    })
}

/// 新增账号（手动粘贴 JWT；默认变体，兼容壳）。
pub fn add_account(name: &str, jwt_value: &str, group_id: Option<&str>) -> Result<Value, String> {
    add_account_for(TraeVariant::default(), name, jwt_value, group_id)
}

/// 新增账号（按变体分家）。
pub fn add_account_for(
    variant: TraeVariant,
    name: &str,
    jwt_value: &str,
    group_id: Option<&str>,
) -> Result<Value, String> {
    let uid = account::add_manual_for(
        variant,
        name,
        jwt_value,
        group_id.map(|value| value.to_string()),
    )?;
    Ok(json!({ "userId": uid, "accounts": account::list_account_views_for(variant) }))
}

/// 更新账号（改名 / 换 JWT；默认变体，兼容壳）。
pub fn update_account(
    user_id: &str,
    name: Option<&str>,
    jwt_value: Option<&str>,
) -> Result<Value, String> {
    update_account_for(TraeVariant::default(), user_id, name, jwt_value)
}

/// 更新账号（按变体分家）。
pub fn update_account_for(
    variant: TraeVariant,
    user_id: &str,
    name: Option<&str>,
    jwt_value: Option<&str>,
) -> Result<Value, String> {
    account::update_for(
        variant,
        user_id,
        name.map(|value| value.to_string()),
        jwt_value.map(|value| value.to_string()),
    )?;
    Ok(json!({ "accounts": account::list_account_views_for(variant) }))
}

/// 设置账号备注（字段级更新；按变体分家）。
///
/// 与 [`update_account_for`] 分开：那条的 `name` 是「空串＝不动」，
/// 而备注必须支持「清空」——两种语义挤在一个参数位上迟早静默错一边。
/// 语义细节见 [`account::set_remark_for`]。
pub fn set_remark_for(
    variant: TraeVariant,
    user_id: &str,
    remark: Option<&str>,
) -> Result<Value, String> {
    account::set_remark_for(variant, user_id, remark)?;
    // 与增删改同形：回全量账号视图，省掉前端再拉一次列表。
    Ok(json!({ "accounts": account::list_account_views_for(variant) }))
}

/// 删除账号（默认变体，兼容壳）。
pub fn delete_account(user_id: &str, delete_profile: bool) -> Result<Value, String> {
    delete_account_for(TraeVariant::default(), user_id, delete_profile)
}

/// 删除账号（按变体分家）。
pub fn delete_account_for(
    variant: TraeVariant,
    user_id: &str,
    delete_profile: bool,
) -> Result<Value, String> {
    account::delete_for(variant, user_id, delete_profile)?;
    Ok(json!({
        "deleted": user_id,
        "profileDeleted": delete_profile,
        "accounts": account::list_account_views_for(variant),
    }))
}

/// 从客户端登录态导入当前账号（对齐 WorkBuddy 的「导入本机账号」）。
///
/// 旧签名是无参封装（固定用 [`TraeVariant::default`]），既有调用点零改动。
/// 新增 [`import_local_account_for`] 以便按产品线变体指定要读哪条线的 userData。
pub fn import_local_account() -> Result<Value, String> {
    import_local_account_for(TraeVariant::default())
}

/// 按**产品线变体**从客户端登录态导入当前账号。
pub fn import_local_account_for(variant: TraeVariant) -> Result<Value, String> {
    let record = account::import_local_for(variant)?;
    let user_id = account::resolve_user_id(&record);
    Ok(json!({
        "userId": user_id,
        "name": record.name,
        "accounts": account::list_account_views_for(variant),
    }))
}

/// 导出账号：按 userId 列表回传完整记录（含 JWT）。
pub fn export_accounts(user_ids: &[String]) -> Result<Value, String> {
    export_accounts_for(TraeVariant::default(), user_ids)
}

/// 导出账号（按变体分家）：按 userId 列表回传完整记录（含 JWT）。
pub fn export_accounts_for(variant: TraeVariant, user_ids: &[String]) -> Result<Value, String> {
    let records = crate::modules::trae::export_import::export_accounts_for(variant, user_ids)?;
    Ok(json!({ "accounts": records }))
}

/// 导出账号到指定路径（桌面端保存对话框产物），返回写入路径。
pub fn export_accounts_to_path(user_ids: &[String], path: &str) -> Result<Value, String> {
    export_accounts_to_path_for(TraeVariant::default(), user_ids, path)
}

/// 导出账号到指定路径（按变体分家）。
pub fn export_accounts_to_path_for(
    variant: TraeVariant,
    user_ids: &[String],
    path: &str,
) -> Result<Value, String> {
    let written =
        crate::modules::trae::export_import::export_accounts_to_path_for(variant, user_ids, path)?;
    Ok(json!({ "path": written, "count": user_ids.len() }))
}

/// 解析导入文件并回传脱敏预览（与变体无关：只解析文本，不落库）。
pub fn preview_import_file(text: &str) -> Result<Value, String> {
    crate::modules::trae::export_import::preview_accounts(text)
}

/// 按选中索引导入账号，返回计数与最新账号视图（默认变体，兼容壳）。
pub fn import_accounts(text: &str, indexes: &[usize]) -> Result<Value, String> {
    import_accounts_for(TraeVariant::default(), text, indexes)
}

/// 按选中索引导入账号（按变体分家），返回计数与最新账号视图。
pub fn import_accounts_for(
    variant: TraeVariant,
    text: &str,
    indexes: &[usize],
) -> Result<Value, String> {
    let result = crate::modules::trae::export_import::import_accounts_for(variant, text, indexes)?;
    Ok(json!({
        "imported": result.imported,
        "skipped": result.skipped,
        "protected": result.protected,
        "overwritten": result.overwritten,
        "accounts": account::list_account_views_for(variant),
    }))
}

/// 分组操作的分发（创建 / 更新 / 删除 / 移动；默认变体，兼容壳）。
pub fn group_op(action: &str, params: &Value) -> Result<Value, String> {
    group_op_for(TraeVariant::default(), action, params)
}

/// 分组操作的分发（按变体分家；创建 / 更新 / 删除 / 移动）。
///
/// 四个动作共用一次分发而不是四条独立函数：它们共享同一套入参解析与
/// 「操作后回传最新分组视图」的返回契约，分开写会重复四遍返回拼装。
///
/// **分组按变体分家**：`group_create` 的「同名分组已存在」判定只在变体内生效，
/// 两条产品线可以有同名分组而互不冲突。
pub fn group_op_for(variant: TraeVariant, action: &str, params: &Value) -> Result<Value, String> {
    let str_param = |key: &str| params.get(key).and_then(Value::as_str);
    match action {
        "create" => {
            let name = str_param("name").unwrap_or("");
            let color = str_param("color").unwrap_or("#8b5cf6");
            let id = account::group_create_for(variant, name, color)?;
            Ok(json!({ "id": id, "groups": account::list_group_views_for(variant) }))
        }
        "update" => {
            let id = str_param("id").ok_or("缺少分组 id")?;
            account::group_update_for(
                variant,
                id,
                str_param("name").map(str::to_string),
                str_param("color").map(str::to_string),
                params
                    .get("order")
                    .and_then(Value::as_i64)
                    .map(|v| v as i32),
            )?;
            Ok(json!({ "groups": account::list_group_views_for(variant) }))
        }
        "delete" => {
            let id = str_param("id").ok_or("缺少分组 id")?;
            account::group_delete_for(variant, id)?;
            Ok(json!({ "groups": account::list_group_views_for(variant) }))
        }
        "move" => {
            let user_id = str_param("userId").ok_or("缺少 userId")?;
            let group_id = str_param("groupId").map(str::to_string);
            account::move_to_group_for(variant, user_id, group_id)?;
            Ok(json!({ "accounts": account::list_account_views_for(variant) }))
        }
        other => Err(format!("未知的分组操作: {other}")),
    }
}

/// 从请求参数里解析产品线变体（两条通道共用的唯一入口）。
///
/// 规则见 [`parse_variant_id`]（区域标识优先）。缺省 / 非法一律回落默认变体：
/// `variant` 是本轮新加的**可选**参数，老前端的请求里根本没有这个键，
/// 若把它做成必填或对未知值报错，用户升级后会立刻看到一片「参数非法」的红字，
/// 而真正的问题只是「客户端还没跟上」。
///
/// **默认变体沿用旧文件名**（存续层已如此设计），所以「回落默认」对老用户而言
/// 语义就是「行为和升级前一模一样」——这是安全的失败方向。
pub fn parse_variant_param(params: &Value) -> TraeVariant {
    parse_variant_id(params.get("variant").and_then(Value::as_str))
}

/// 解析**前端传入的变体标识**（wire 层唯一入口：`api.rs` 与 `commands.rs` 都走这里）。
///
/// ## ★ 区域标识必须落到本区域的**合并版**（曾经落到退役的 TraeWork，真实缺陷）
///
/// 前端只有一个轴：**区域**（`useTraeVariant` 只会产出 `cn` / `global`）。
/// issue #28 收敛后每区域只剩一个程序位（合并版 `Trae` / `Trae CN`），
/// 因此区域标识的正确落点由 [`variant_for_program`] 决定。
///
/// 改造前这里直接把字符串交给 [`TraeVariant::parse`]，而它把 `global` 认成
/// **国际版 TraeWork**（`packageType = SOLO_I18N`，授权页产品线 `auth_from=solo`）：
/// 授权 URL 因此带 `auth_from=solo&client_id=en1oxy7wnw8j9n&hide_saas_login=true`，
/// 浏览器打开的是 **TraeWork 的授权页**。国际版 TraeWork 在部分地区被直接拦下
/// （页面原文 `TraeWork is currently not available in your region`），
/// 而用户要授权的**国际版 Trae**（`Trae.exe`，`TRAE_I18N` ⇒ `auth_from=trae`
/// + `client_id=ono9krqynydwx5`）本来是可用的 —— 症状就是「授权页说产品不可用」。
///
/// 同一处还会顺带读错**设备身份来源**：`TraeWork` 的 userData 是 `TRAE SOLO`，
/// `global` 登录会拿另一代客户端（甚至另一代客户端残留目录）的设备凭证去签名。
///
/// ## 只认区域标识，**不**放宽到 `TraeRegion::parse` 的全部别名
///
/// `TraeRegion::parse` 同时也认 `trae_work` / `trae_cn` / `trae` 这类**程序位**历史值
/// （一律回 CN）。若拿它做前置判定，显式传 `trae_work` 的老调用点会被静默改指合并版
/// —— 快照目录从 `profiles` 漂到 `profiles_trae_merged`。因此这里只列前端真会产出的
/// 区域词（与 `useTraeVariant` 的取值逐字一致），其余仍交给 [`TraeVariant::parse`]。
pub fn parse_variant_id(raw: Option<&str>) -> TraeVariant {
    match raw
        .map(|value| value.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("cn") | Some("china") | Some("domestic") => {
            variant_for_program(TraeRegion::Cn, TraeProgram::Trae)
        }
        Some("global") | Some("intl") | Some("international") | Some("sg") => {
            variant_for_program(TraeRegion::Global, TraeProgram::Trae)
        }
        other => other.and_then(TraeVariant::parse).unwrap_or_default(),
    }
}

/// 签到网络失败重试次数的上限。
///
/// 无论来自请求参数还是设置，都必须夹到这个值：前端传 `1e9` 会造成事实上的死循环。
const MAX_CHECKIN_RETRY: u32 = 5;

/// 解析签到选项（两条通道共用的入参契约）。
///
/// `scope` 支持 `all` / `group:<id>` / `selected`；`selected` 时读 `userIds`。
/// `variant` 支持 `trae_work` / `trae_cn`，缺省 / 无法识别一律回落
/// [`TraeVariant::default`]（见 [`parse_variant_param`]）。
///
/// ## 三个签到参数都要回落设置（它们曾经全是假控件）
///
/// 设置页「签到期」暴露了三个控件，值都落在 `settings` 里：
/// `checkinSkipChecked` / `checkinSkipExpired` / `retry`。
/// 但本函数原先只读**当次请求**的同名参数（缺省硬编码 `true` / `true` / `1`），
/// **从不读设置** —— 于是这三个控件存了谁都不读的值：用户怎么切都没有任何效果。
///
/// 现在的优先级是：**请求参数 > 用户设置 > 内置默认**。
/// 这样既让设置真正生效（用户切了就该变），又保留了「单次调用可覆盖」的能力
/// （例如卡片上的单账号签到要显式跳过某些检查）。
///
/// 回落读取设置文件（一次小 JSON 读），因此带 HOME 覆盖的测试需自行隔离目录。
pub fn parse_checkin_options(params: &Value) -> Result<CheckinOptions, String> {
    let scope_raw = params.get("scope").and_then(Value::as_str).unwrap_or("all");
    let scope = Scope::parse(scope_raw)?;
    let user_ids = params
        .get("userIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect::<Vec<_>>()
        });

    // 只在真的需要回落时才读设置：三个参数都显式给了就完全不碰磁盘。
    let needs_settings = ["skipCheckedIn", "skipExpired", "retry"]
        .iter()
        .any(|key| params.get(*key).is_none());
    let settings = needs_settings.then(settings::load);

    Ok(CheckinOptions {
        variant: parse_variant_param(params),
        scope,
        user_ids,
        skip_checked_in: params
            .get("skipCheckedIn")
            .and_then(Value::as_bool)
            .unwrap_or_else(|| settings.as_ref().is_none_or(|s| s.checkin_skip_checked)),
        skip_expired: params
            .get("skipExpired")
            .and_then(Value::as_bool)
            .unwrap_or_else(|| settings.as_ref().is_none_or(|s| s.checkin_skip_expired)),
        retry: params
            .get("retry")
            .and_then(Value::as_u64)
            .map(|value| value as u32)
            // 设置里的 retry 是 i32：负数与超上限都要夹住，不能让脏设置把循环放大。
            .or_else(|| {
                settings
                    .as_ref()
                    .map(|s| u32::try_from(s.retry).unwrap_or(0))
            })
            .unwrap_or(1)
            .min(MAX_CHECKIN_RETRY),
    })
}

/// 刷新剩余积分：给了 `userId` 就刷单个，否则刷全部（默认变体，兼容壳）。
pub async fn refresh_credits(user_id: Option<&str>) -> Result<Value, String> {
    refresh_credits_for(TraeVariant::default(), user_id).await
}

/// 刷新剩余积分（按变体分家）：给了 `userId` 就刷单个，否则刷**该变体**全部。
pub async fn refresh_credits_for(
    variant: TraeVariant,
    user_id: Option<&str>,
) -> Result<Value, String> {
    match user_id.filter(|id| !id.is_empty()) {
        Some(user_id) => {
            let credits_value = credits::refresh_remaining_for_variant(variant, user_id).await?;
            Ok(json!({
                "scope": "single",
                "userId": user_id,
                "credits": credits_value,
                "refreshed": 1,
            }))
        }
        None => {
            let refreshed = credits::refresh_all_remaining_for(variant).await;
            Ok(json!({ "scope": "all", "refreshed": refreshed }))
        }
    }
}

/// 刷新某账号 JWT（默认变体，兼容壳）。
pub async fn refresh_jwt(user_id: &str) -> Result<Value, String> {
    refresh_jwt_for(TraeVariant::default(), user_id).await
}

/// 刷新某账号 JWT（按变体分家）。
pub async fn refresh_jwt_for(variant: TraeVariant, user_id: &str) -> Result<Value, String> {
    let jwt_value = account::refresh_jwt_for(variant, user_id).await?;
    let info = crate::modules::trae::jwt::parse(&jwt_value);
    Ok(json!({
        "userId": user_id,
        "jwt": jwt_value,
        // ★ issue #181：同 `account::account_view` —— 出口统一毫秒，内部仍是秒。
        "jwtExpTimestamp": info.exp_timestamp.map(|seconds| seconds * 1000),
        "jwtExpHours": info.exp_hours,
        "accounts": account::list_account_views_for(variant),
    }))
}

/// 一键「延长本机可用期」（issue #274）。
///
/// 只改写本机 cloudide 信封的有效期元数据（`tokenReleaseAt`），不动凭据本身；
/// 硬天花板仍是 JWT 的 `exp`。语义与边界见
/// [`profile::extend_local_availability_for`]。
pub fn extend_local_availability_for(variant: TraeVariant, user_id: &str) -> Result<Value, String> {
    profile::extend_local_availability_for(variant, user_id)
}

/// 自动续期一轮的运行标志：同一时刻只允许一轮。
///
/// 为什么要它：续期是**换 token** 的操作，而 `refresh_jwt_for` 会用**最新的** refresh_token
/// 落盘（上游可能轮换）。两轮重叠 ⇒ 第二轮可能拿着已被轮换掉的旧 token 去 exchange ⇒
/// 白失败一次、还可能把失败写进冷却。启动补跑与排程循环在时间上确实可能撞上。
static JWT_REFRESH_RUNNING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// 自动续期一轮：把**即将到期**的 Trae 账号 JWT 用 `refresh_token` 换新。
///
/// ## 为什么需要这个函数（本轮修复的缺陷）
///
/// `refresh_jwt_for` 此前**只有手动入口**（账号卡片菜单的「刷新 JWT」）——
/// 卡片上那枚「自动刷新 JWT」标记、以及添加账号对话框里「网页登录的账号可以自动续期」
/// 这句承诺，**生产上没有任何代码去兑现**：账号只会停在原地，直到某次调用突然 401。
/// 用户能观察到的就是「不会自动刷新，只能手动点」。
///
/// ## 口径（三条都别改）
///
/// - **遍历全部变体**（[`variant::all_specs`]，6 条 = 区域 × 程序位）：账号库**按变体分家**，
///   只遍历国内两条会漏掉国际版与 TraeCode 的账号 —— 它们一样会过期，而漏掉的症状是
///   「某些账号永远续不上」。
/// - **只处理需要续期的账号**（[`account::needs_jwt_refresh`]，与卡片标记**同源**）：
///   每次启动补跑都对全部账号发 exchange 是白打上游（多数账号离到期还有好几天）。
/// - **逐账号失败不中断**：某个账号的 refresh_token 被吊销，不该让其余账号陪葬。
pub async fn run_jwt_refresh_cycle() -> Value {
    run_jwt_refresh_cycle_filtered(None).await
}

/// 带账号过滤的 JWT 续期周期（issue #308：按账号独立抖动时只处理到点账号）。
pub async fn run_jwt_refresh_cycle_filtered(
    only: Option<&std::collections::HashSet<String>>,
) -> Value {
    let Some(_guard) = RunFlagGuard::try_acquire(&JWT_REFRESH_RUNNING) else {
        return json!({ "skipped": "already_running" });
    };

    let mut variants: Vec<Value> = Vec::new();
    for spec in variant::all_specs() {
        let target = spec.variant;
        let accounts = account::load_accounts_for(target);
        // ★ 冷却表：终态失效（`SessionDead`）的账号**不再重试**。
        //
        // 这张表就是「失败要可见 + 失败要止损」的唯一落点：
        // - 写入在 `refresh_jwt_for` 判定 `terminal` 时（见那里的注释）；
        // - 读取在这里 —— 否则每轮排程都会对一枚已死的 refresh_token 再打
        //   3 个变体请求，日志被同一条错误刷屏，还多消耗一次风控配额。
        //
        // `matches_credential` 是**自证**条件：重新登录 / 重新导入会换掉 JWT，
        // 其 `exp` 随之变化 ⇒ 旧判定自动失效、账号自动回到可重试状态。
        // 不需要任何「清除冷却」的额外调用点。
        let cooldowns: crate::modules::trae::credits::CooldownsFile =
            store::read_json(&paths::cooldowns_file_for(target));
        // ★ issue #344：判定「客户端此刻活跃账号」必须只认信封，不走导入侧的明文日志兜底。
        //   `extract_local_jwt_for` → `local_login_from_dir` 在信封不可用时会回落 `logs/`
        //   里跨账号留存的 token；客户端切号后，上一账号的旧 token 可能仍躺在日志里。据此
        //   把旧账号误判为活跃，要么跳过本该做的续期，要么反过来对客户端活会话提交旧
        //   refresh_token（撞 reuse detection 把活会话一起判死）。这里改用与展示侧同源、
        //   信封专属的 `client_login_uid_for`（解不出即 `None`，不猜）。
        let active_client_user = crate::modules::trae::profile::client_login_uid_for(target);
        let mut results: Vec<Value> = Vec::new();
        let (mut refreshed, mut skipped, mut failed) = (0usize, 0usize, 0usize);

        for raw in &accounts.accounts {
            let user_id = account::resolve_user_id(raw);
            // uid 定不出来的记录**跳过**而不是报错：`refresh_jwt_for` 按 uid 定位账号，
            // 没有 uid 就连写回都无从下手（这类脏记录由账号页自己提示重新登录）。
            if user_id.is_empty() {
                skipped += 1;
                continue;
            }
            if let Some(only) = only {
                if !only.contains(&user_id) {
                    continue;
                }
            }
            if active_client_user.as_deref() == Some(user_id.as_str()) {
                skipped += 1;
                results.push(json!({ "userId": user_id, "result": "active_client" }));
                continue;
            }
            // ★ issue #314：先看账号槽位快照是否已被客户端轮换出更新代次。
            //   有就回写账号库；若更新后不再需要续期，直接跳过本轮 ExchangeToken。
            let current = match account::reconcile_from_snapshot_for(target, &user_id) {
                Ok(Some(updated)) => {
                    if !account::needs_jwt_refresh(&updated) {
                        skipped += 1;
                        results.push(json!({ "userId": user_id, "result": "reconciled" }));
                        continue;
                    }
                    updated
                }
                Ok(None) => raw.clone(),
                Err(error) => {
                    store::append_log(
                        &paths::checkin_log_file_for(target),
                        &format!(
                            "快照凭据回写账号库失败: user={user_id} 原因={}",
                            truncate_for_log(&error, 400)
                        ),
                    );
                    raw.clone()
                }
            };
            // 终态失效（refresh_token 已死）⇒ 跳过并如实报出原因。
            // 这不是「什么都不做」：卡片上会有明确的「需重新登录」，用户知道该动手了。
            //
            // 两种终态都要止损：`SessionDead`（会话被作废）与 `RefreshDead`
            // （续期凭据被作废，issue #270）。后者尤其重要 —— 它的 JWT 可能还有几天
            // 寿命，不拦着就会每轮拿一枚已死的 refresh_token 去撞上游。
            let credential_exp = crate::modules::trae::jwt::parse(&current.jwt).exp_timestamp;
            if let Some(entry) = cooldowns.cooldowns.get(&user_id) {
                let terminal = matches!(
                    entry.error_type.as_str(),
                    "SessionDead" | crate::modules::trae::credits::REFRESH_DEAD
                );
                if terminal && entry.matches_credential(credential_exp) {
                    skipped += 1;
                    results.push(json!({
                        "userId": user_id,
                        "result": "needs_relogin",
                        "error": entry.reason,
                    }));
                    continue;
                }
            }
            if !account::needs_jwt_refresh(&current) {
                skipped += 1;
                continue;
            }
            match account::refresh_jwt_for(target, &user_id).await {
                Ok(_) => {
                    refreshed += 1;
                    results.push(json!({ "userId": user_id, "result": "refreshed" }));
                }
                Err(error) => {
                    failed += 1;
                    // ★ **失败必须落日志**（2026-10-22 修复）：本循环此前把失败只塞进
                    //   返回值，而返回值在排程路径上被 `let _ =` 丢掉，`refresh_jwt_for`
                    //   又只在成功时写日志 ⇒ 「自动续期连续失败 14 天」在日志里零痕迹，
                    //   用户只能看到卡片上「凭据已过期」。失败与成功同等重要，都要留痕。
                    //   文案截断：全变体错误串可达上千字符，日志行不该被一条错误撑爆。
                    store::append_log(
                        &paths::checkin_log_file_for(target),
                        &format!(
                            "JWT 自动续期失败: user={user_id} 原因={}",
                            truncate_for_log(&error, 400)
                        ),
                    );
                    results.push(json!({ "userId": user_id, "result": "failed", "error": error }));
                }
            }
        }

        variants.push(json!({
            "variant": target.as_str(),
            "region": target.region().as_str(),
            "total": accounts.accounts.len(),
            "refreshed": refreshed,
            "skipped": skipped,
            "failed": failed,
            "results": results,
        }));
    }

    json!({ "variants": variants })
}

/// 截断长文本用于日志行（与 `credits::truncate` 同款；本模块只此一处需要）。
fn truncate_for_log(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

/// 清除冷却：给了 `userId` 就清单个，否则全清（默认变体，兼容壳）。
pub fn clear_cooldown(user_id: Option<&str>) -> Result<Value, String> {
    clear_cooldown_for(TraeVariant::default(), user_id)
}

/// 清除冷却（按变体分家）：给了 `userId` 就清单个，否则清**该变体**全部。
pub fn clear_cooldown_for(variant: TraeVariant, user_id: Option<&str>) -> Result<Value, String> {
    match user_id.filter(|id| !id.is_empty()) {
        Some(user_id) => {
            credits::clear_cooldown_for(variant, user_id)?;
            Ok(json!({ "scope": "single", "userId": user_id }))
        }
        None => {
            let cleared = credits::clear_all_cooldowns_for(variant)?;
            Ok(json!({ "scope": "all", "cleared": cleared }))
        }
    }
}

/// 保存当前登录态到指定账号槽位（默认变体，兼容壳）。
pub fn save_login(user_id: &str) -> Result<Value, String> {
    save_login_for(TraeVariant::default(), user_id)
}

/// 保存当前登录态到指定账号槽位（按变体分家）。
pub fn save_login_for(variant: TraeVariant, user_id: &str) -> Result<Value, String> {
    let files = profile::save_current_login_for(variant, user_id)?;
    Ok(json!({ "userId": user_id, "fileCount": files }))
}

/// 备份当前登录态到指定账号槽位（等价于 [`save_login`]，语义更贴近前端的「备份」按钮）。
pub fn backup_profile(user_id: &str) -> Result<Value, String> {
    backup_profile_for(TraeVariant::default(), user_id)
}

/// 备份当前登录态到指定账号槽位（按变体分家）。
///
/// 与 [`save_login_for`] 走**同一条守卫**（[`profile::ensure_save_target_matches_client`]）：
/// 这个入口虽然不写 `currentAccount`，但它同样把「客户端此刻的登录态」贴到
/// `profiles/<user_id>/` 下 —— 少了守卫，快照污染与 `save_login` 完全一样。
pub fn backup_profile_for(variant: TraeVariant, user_id: &str) -> Result<Value, String> {
    profile::ensure_save_target_matches_client(variant, user_id)?;
    let files = profile::backup_to_slot_for(variant, user_id)?;
    Ok(json!({ "slot": user_id, "fileCount": files }))
}

/// 用指定槽位的快照覆盖客户端登录态（不关闭/不启动客户端）。
///
/// 与 [`switch_account`] 的区别：本操作**不做**「先保存当前」的兜底，
/// 因此只应在客户端已关闭时使用；界面上它是「高级操作」，默认入口一律走切换。
pub fn restore_profile(user_id: &str) -> Result<Value, String> {
    restore_profile_for(TraeVariant::default(), user_id)
}

/// 用指定槽位的快照覆盖客户端登录态（按变体分家）。
pub fn restore_profile_for(variant: TraeVariant, user_id: &str) -> Result<Value, String> {
    let files = profile::restore_from_slot_for(variant, user_id)?;
    Ok(json!({ "slot": user_id, "fileCount": files }))
}

/// 删除登录态快照（默认变体，兼容壳）。
pub fn delete_profile(slot: &str) -> Result<Value, String> {
    delete_profile_for(TraeVariant::default(), slot)
}

/// 删除登录态快照（按变体分家）。
pub fn delete_profile_for(variant: TraeVariant, slot: &str) -> Result<Value, String> {
    profile::delete_slot_for(variant, slot)?;
    Ok(json!({ "slot": slot }))
}

/// 解析切换选项（两条通道共用的入参契约）。
pub fn parse_switch_options(params: &Value) -> Result<SwitchOptions, String> {
    let user_id = params
        .get("userId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if user_id.is_empty() {
        return Err("缺少 userId".into());
    }
    Ok(SwitchOptions {
        user_id,
        launch: params
            .get("launch")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        proxy_port: params
            .get("proxyPort")
            .and_then(Value::as_u64)
            .map(|port| port as u16),
        reset_device: params
            .get("resetDevice")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        // 变体与其他 handler 走同一个解析器：老请求没有这个键时回落默认变体，
        // 而默认变体沿用旧路径，故老调用点行为完全不变。
        variant: parse_variant_param(params),
    })
}

/// 重置 Trae 客户端设备标识（6 层；默认变体，兼容壳）。
pub fn reset_device() -> Result<Value, String> {
    reset_device_for(TraeVariant::default())
}

/// 重置 Trae 客户端设备标识（6 层；按变体分家）。
///
/// ★ P2-7：设备被重置 ⇒ 当日签到**终态**必须一起清。9074「设备被拒」写下的当日终态
/// 会让 `checkin::cached_terminal_outcome` 把该账号一整天短路，不清就等于「重置了也
/// 重试不了」。清的是本变体全部 uid 的终态（界面重置本来就是变体级、没有 uid 维度），
/// best-effort：写盘失败不影响设备标识已经改完的事实。
pub fn reset_device_for(variant: TraeVariant) -> Result<Value, String> {
    // 清终态放在**重置动作之前**且不看重置成败：用户点「重置设备」表达的意图就是
    // 「让这台设备重新试一次」，客户端文件被占用导致个别层 skip 时更该允许重试
    // （真被拒就再写一次终态，代价为零）。
    let cleared = checkin::clear_all_terminals_for(variant);
    let mut value = platform::reset_device_identity_for(variant)?;
    if let Some(object) = value.as_object_mut() {
        object.insert("checkinTerminalsCleared".to_string(), json!(cleared));
    }
    Ok(value)
}

// ---------------------------------------------------------------------------
// 旧「产品线」账号库 → 区域账号库的一次性合并
// ---------------------------------------------------------------------------

/// 把旧产品线的账号库（`.trae_cn` 后缀）并入**国内版**区域账号库，
/// 并把客户端合并（issue #20）遗留的登录态快照搬进合并版槽位。
///
/// **幂等**：没有旧库 / 已经并完 / 没有可搬的快照时返回 `changed: false`，且不产生任何写入
/// （见 [`super::region_migrate::merge_legacy_cn_into_region`] 与
/// [`super::snapshot_migrate::carry_merged_snapshots`]）。因此前端在页面加载时无脑调一次是安全的。
///
/// 为什么由**前端触发**而不是启动阶段自动跑：合并会改写用户的账号库。让用户在
/// 能看到结果的地方触发、并在合并后收到一条明确提示，比在启动阶段静默改数据
/// 更符合本工具「改写用户数据前先备份、并让用户知道」的既有约定
/// —— 备份路径会随报告一起回传。
///
/// ⚠️ **快照搬运是尽力而为的**：它的失败只落在报告的 `snapshots.errors` 里，
/// **不让整条命令失败** —— 账号库此刻已经并完并落盘了，此时报「失败」会让用户
/// 以为什么都没发生（而那正是最需要他看到报告的时候）。
pub fn merge_legacy_regions() -> Result<Value, String> {
    let report = super::region_migrate::merge_legacy_cn_into_region()?;
    let snapshots = super::snapshot_migrate::carry_merged_snapshots();
    let mut value = report.to_json();
    if let Some(object) = value.as_object_mut() {
        object.insert("snapshots".to_string(), snapshots.to_json());
    }
    Ok(value)
}

// ---------------------------------------------------------------------------
// OAuth 登录（浏览器授权 + 本地回调监听）
// ---------------------------------------------------------------------------

/// 发起 OAuth 登录：开本地回调监听并回传授权 URL。
///
/// `variant` 必须由调用方从请求参数解析后传入（见 [`parse_variant_param`]），
/// 它同时决定三件事：
/// 1. 授权 URL 里的设备身份（身份 A，`oauth_device.<变体>.json`，变体级持久稳定）；
/// 2. 会话归属——兑换成功后账号落进哪条产品线的账号库；
/// 3. 轮询回包里的 `variant` / `variantLabel`，前端据此决定刷哪个列表。
///
/// 返回 `{ loginId, verificationUri, expiresIn, port, variant, variantLabel,
/// deviceCredential }`。
/// **本函数不打开浏览器**：那是调用方（Tauri / 前端）的职责——
/// core 层不该知道「怎么在用户的系统上打开一个 URL」（三平台各一套，且要处理
/// 无 GUI 的 webui 场景）。
pub async fn oauth_login_start_for(variant: TraeVariant) -> Result<Value, String> {
    crate::modules::trae::oauth::login_start_for(variant).await
}

/// 轮询 OAuth 登录结果。
///
/// 形状与 WorkBuddy 侧 `oauth_status` 对齐：
/// `{ done, account?, accounts?, error?, port?, variant }`。
/// **不返回 Err**：与 [`crate::modules::trae::oauth::login_poll`] 同因——
/// 轮询是高频调用，「还没好」不该表达成异常。
///
/// 成功后顺带把最新账号视图附上：前端拿到 `done: true` 就要立刻刷列表，
/// 让它再发一次请求既慢又多一处不一致窗口。
///
/// 账号视图必须取自**该会话所属变体**：`login_poll` 会回传 `variant`，用它而不是
/// 默认变体——否则「Trae CN 登录成功却把 Trae Work 的账号列表刷出来」，
/// 用户会以为账号丢了（实际是读错了库）。
pub fn oauth_login_status(login_id: &str) -> Value {
    let mut value = crate::modules::trae::oauth::login_poll(login_id);
    if value.get("account").is_some() {
        let variant = value
            .get("variant")
            .and_then(Value::as_str)
            .and_then(TraeVariant::parse)
            .unwrap_or_default();
        if let Some(object) = value.as_object_mut() {
            object.insert(
                "accounts".into(),
                Value::Array(account::list_account_views_for(variant)),
            );
        }
    }
    value
}

/// 取消 OAuth 登录（用户关掉了对话框），释放监听端口。
/// 手工提交回调链接（远程部署，issue #62）。
///
/// 与监听回调走**同一套**解析 / CSRF / 兑换 / 落库（见
/// [`crate::modules::trae::oauth::submit_callback`]），差别只是「回调从哪来」。
/// 返回账号视图；失败直接把可读原因抛给调用方（前端要展示它，不能吞成 `{done:false}`）。
pub async fn oauth_login_submit_callback(login_id: &str, url: &str) -> Result<Value, String> {
    crate::modules::trae::oauth::submit_callback(login_id, url).await
}

pub fn oauth_login_cancel(login_id: &str) -> Value {
    let cancelled = crate::modules::trae::oauth::login_cancel(login_id);
    json!({ "cancelled": cancelled })
}

/// 保存 Trae 设置（局部更新）。
pub fn save_settings(patch: Value) -> Result<Value, String> {
    let updated = settings::patch(patch)?;
    serde_json::to_value(updated).map_err(|e| e.to_string())
}

/// Token 统计（聚合本机 Trae 网关请求日志）。
///
/// `days` 为统计窗口天数；`None` / `<= 0` 表示全部历史。
/// `scope` 为**变体范围**筛选维度（见 [`TraeTokenScope`]），缺省 `All`。
/// 解析细节与三条边界见 [`crate::modules::trae::token_stats`]。
pub fn token_statistics(days: Option<i64>, scope: TraeTokenScope) -> Value {
    crate::modules::trae::token_stats::get_statistics(days, scope)
}

/// 「平台做不到」的统一说明形状（`{capability,label,supportedOn,reason}`）——**唯一来源**。
///
/// ## 为什么必须单点构造
///
/// 与 [`crate::modules::trae::platform::Unsupported`] 同构，但那个结构的字段是
/// `&'static str`、且表达的是「平台能力矩阵」；Token 统计这类**载荷内**的置灰卡需要
/// 运行期拼装的文案。两条来源若各拼一遍 JSON，字段名迟早漂移（`supportedOn` vs
/// `supported_on`），前端 `CapabilityBadge` 就会静默拿不到值。
///
/// `supportedOn` 恒为 `—`：这些维度**在任何平台都不存在**（不是「换个系统就行」），
/// 用破折号而非留空，前端据此渲染「平台不支持」而不是「加载中」。
///
/// `MEMORY.md §八`：**绝不用「成功」冒充**——做不到的维度不带 `ok:true`，只带本形状。
pub fn unsupported_note(capability: &str, label: &str, reason: &str) -> Value {
    json!({
        "capability": capability,
        "label": label,
        "supportedOn": "—",
        "reason": reason,
    })
}

/// 打开 Trae 客户端的数据目录（宿主命令 `open_trae_data_dir` 的唯一实现）。
///
/// ## 平台归属
///
/// **非 Windows → 结构化 `Unsupported`**（而非「假成功」或裸 `Err`）：Trae 的
/// userData 定位与「在文件管理器中打开」这套实现按 Windows 语义固化
/// （`%APPDATA%\<产品名>` + `explorer`），其他平台未对齐，故如实声明做不到。
/// 这与 [`crate::modules::trae::platform::capabilities`] 的 `machine_guid_reset` 同策。
///
/// ## 取哪个目录
///
/// 走 [`resolve_open_dir`]（内部是 [`crate::modules::trae::platform::select_data_dir_for`]，
/// **读 / 展示侧**语义）：
/// 「该产品线最近被用过的那个 userData 目录」。找不到（该变体一个候选目录都不存在）时
/// 返回**指向该变体**的错误，提示用户先启动一次对应客户端，而不是含糊的「未检测到」。
///
/// ⚠️ **测试不得调用本函数**：Windows 分支会真 `spawn explorer`，本机两个 TraeWork
/// userData（`TRAE SOLO CN` / `TRAE SOLO`）都存在 ⇒ 每跑一次测试就在用户桌面弹一个
/// 文件管理器窗口。要测定位与错误文案请用 [`resolve_open_dir`]（纯函数、零副作用）。
pub fn open_data_dir(variant: TraeVariant) -> Result<Value, String> {
    if !cfg!(windows) {
        return Ok(crate::modules::trae::platform::Unsupported::new(
            "open_data_dir",
            "打开 Trae 数据目录",
            "Windows",
            "Trae userData 目录定位与文件管理器打开按 Windows 语义实现，当前平台未提供等价方式。",
        )
        .to_json());
    }

    let dir = resolve_open_dir(variant)?;

    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(&dir)
            .spawn()
            .map_err(|error| format!("打开目录失败: {error}"))?;
    }

    Ok(json!({
        "ok": true,
        "path": dir.to_string_lossy(),
        "variant": variant.as_str(),
    }))
}

/// 定位「打开数据目录」要用的目录 —— **纯函数、零副作用**。
///
/// ## 为什么单独拆出来（2026-10-21 用户报障）
///
/// `open_data_dir` 的 Windows 分支会 `spawn explorer`，那是**真实副作用**：
/// 本机 `%APPDATA%` 下 `TRAE SOLO` / `TRAE SOLO CN` 两个 userData 都真实存在
/// （TraeWork 的候选表就含这两个名字），于是**每跑一次 `cargo test` 都会在用户
/// 桌面上弹出一个「TRAE SOLO - 文件资源管理器」窗口**，看起来像「这个目录总是
/// 莫名其妙被打开」。
///
/// 拆出本函数后，测试只调它（定位 + 错误文案），不触发 `explorer`；
/// `open_data_dir` 仍是唯一「定位 + 打开」的实现，行为不变。
pub fn resolve_open_dir(variant: TraeVariant) -> Result<std::path::PathBuf, String> {
    platform::select_data_dir_for(variant).ok_or_else(|| {
        format!(
            "未找到「{}」的 Trae 数据目录：请先启动一次该客户端，再打开目录。",
            variant.display_name()
        )
    })
}

/// 启动**指定变体**的 Trae 客户端。
///
/// ## 为什么要有这个独立入口（2026-09-24 用户报障：Trae 模块无法登录授权）
///
/// OAuth 网页登录的 `device_id` **必须**与客户端 `storage.json` 里的 icube 设备凭证
/// 同源（见 [`crate::modules::trae::icube::device_identity_for`] 的红线说明）。
/// 而该凭证是客户端**首次启动时**写入的 —— 用户从未启动过客户端时，登录必然以
/// `dataDirMissing` 失败，错误文案只能让他自己去开始菜单里找客户端。
/// 这里把「探测 → 启动」收成一个动作，让用户**一键**跨过这道前置条件。
///
/// 与切换流程里「第 7 步启动客户端」的区别：那里是切换的收尾动作、且带代理注入
/// （`SwitchOptions::proxy_port`），这里是**登录前置动作**，不带任何代理参数。
///
/// ⚠️ 「启动成功」**不等于**「设备凭证已就绪」：客户端从启动到写出凭证有间隔。
/// 因此调用方在启动后应让用户**自己再点一次登录**（或提示稍等重试），
/// 不要在这里 sleep 假装就绪 —— 那是把不可控的时序当成确定事件。
pub fn launch_client_for(variant: TraeVariant) -> Result<Value, String> {
    let probe = crate::modules::trae::platform::detect_install_for(variant);
    if !probe.installed {
        return Err(format!(
            "未检测到【{}】的客户端，无法启动；\
             请在「设置」里指定客户端路径，或手动启动一次该客户端。",
            variant.display_name()
        ));
    }
    let Some(exe) = probe.exe else {
        return Err(format!(
            "已检测到【{}】的安装，但定位不到可执行文件；\
             请在「设置」里指定客户端路径后重试。",
            variant.display_name()
        ));
    };
    crate::modules::trae::platform::launch_client_for(variant, &exe, None)?;
    Ok(json!({
        "ok": true,
        "variant": variant.as_str(),
        "path": exe.to_string_lossy(),
    }))
}

/// 运行日志（系统日志页的「运行日志」标签页）。
///
/// 只做转发：过滤 / 排序 / 截断 / 边界都在 [`crate::modules::trae::logs`]，
/// 两条通道因此不可能给出不同结果。
///
/// 变体从 `params.variant` 读取（与签到的处理一致：入参整体是一个 params 对象，
/// 不再单独加顶层参数，避免两条通道的契约分叉）。
pub fn logs(params: &Value) -> Value {
    let variant = parse_variant_param(params);
    crate::modules::trae::logs::query_logs_for(variant, params)
}

/// 签到并返回线上形态报告（HTTP 通道用；Tauri 通道改用 [`checkin::run_checkin`]
/// 并传入事件回调，以便逐条推送进度）。
pub async fn run_checkin_report(options: CheckinOptions) -> Value {
    let report = checkin::run_checkin(options, |_| {}).await;
    checkin::report_json(&report)
}

/// **定时任务**入口（排程器专用）：全部区域各签一轮，返回逐区域结果。
///
/// ## 为什么它在 handlers 而不是 checkin
///
/// 签到选项的解析链「**请求参数 > 用户设置 > 内置默认**」由 [`parse_checkin_options`]
/// 单点承担。排程路径没有请求参数，但**仍然必须读用户设置** —— 直接拿
/// `CheckinOptions::default()`（`retry = 1`）会让设置页的「网络失败重试次数」与两个
/// 「跳过…」开关对自动签到**完全无效**，正是本仓库已踩过三次的「假控件」。
/// 因此这里复用同一个解析函数（只给 `variant` / `scope`，三个策略键缺席即回落设置），
/// 而不是在业务模块里另写一套回落。
///
/// ## 为什么无区域参数、且要遍历区域
///
/// 排程器在后台跑，没有「当前选中的区域」这个概念（区域是**页面**维度，见
/// `useTraeVariant`）。签哪个区域若取决于某个页面状态，就会出现「用户当时停在哪个页面
/// 就签哪套账号」这种不可预测的行为。两个区域的账号库互不相通，故各签一轮，各自独立成败。
///
/// ## 只签到、不刷积分（与 WorkBuddy 的定时签到一致）
///
/// 页面上的「签到并刷新积分」是两步，但第二步只为让用户当场看到新数字；签到本身已经把
/// **本次拿到的积分**写进账本。定时任务再拉一遍余额，只会成倍放大上游调用量。
pub async fn run_scheduled_checkin() -> Value {
    run_scheduled_checkin_filtered(None).await
}

/// 带账号过滤的 Trae 定时签到（issue #308：按账号独立抖动时只执行到点账号）。
pub async fn run_scheduled_checkin_filtered(
    only: Option<&std::collections::HashSet<String>>,
) -> Value {
    let mut regions = Vec::new();
    for region in TraeRegion::all() {
        // 区域标识必须走**同一个**解析器（[`parse_variant_id`]）：直接交给
        // `TraeVariant::parse` 会落到退役的 `TraeWork` / `Global`，
        // 与账号页（区域 ⇒ 合并版）就不是同一条产品线了。
        let variant = parse_variant_id(Some(region.as_str()));
        let options = match parse_checkin_options(&json!({
            "variant": variant.as_str(),
            "scope": "all",
        })) {
            Ok(options) => options,
            // 解析失败在事实上不可能（`scope: "all"` 是常量），但真发生时必须**如实记下**
            // 而不是静默跳过整个区域 —— 否则「自动签到没动静」会变得无从排查。
            Err(error) => {
                regions.push(json!({ "region": region.as_str(), "error": error }));
                continue;
            }
        };
        let report = checkin::run_checkin_filtered(options, only, |_| {}).await;
        regions.push(json!({
            "region": region.as_str(),
            "variant": variant.as_str(),
            "report": checkin::report_json(&report),
        }));
    }
    json!({ "regions": regions })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ★★ 回归护栏：**区域标识**必须解析到本区域的**合并版**客户端。
    ///
    /// 2026-10-20 用户报障「国际版授权打开的是 TraeWork 的授权页，页面说该地区不可用」：
    /// 根因就是这里把 `global` 交给了 `TraeVariant::parse`，它返回国际版 TraeWork
    /// （`SOLO_I18N`）⇒ 授权 URL 走 `auth_from=solo`。区域标识的唯一正确落点是
    /// 该区域**唯一**的程序位（issue #28），由 [`variant_for_program`] 决定。
    #[test]
    fn region_ids_resolve_to_the_regions_merged_client() {
        assert_eq!(parse_variant_id(Some("cn")), TraeVariant::TraeMerged);
        assert_eq!(
            parse_variant_id(Some("global")),
            TraeVariant::GlobalTraeMerged
        );
        // 大小写 / 空白容忍（前端会 `trim().toLowerCase()`，但手写参数不一定）。
        assert_eq!(
            parse_variant_id(Some(" GLOBAL ")),
            TraeVariant::GlobalTraeMerged
        );
        assert_eq!(
            parse_variant_id(Some("Intl")),
            TraeVariant::GlobalTraeMerged
        );
        // 区域必须跟着走 —— 账号库按区域分家，解析错区域 = 账号凭空消失。
        assert_eq!(
            parse_variant_id(Some("global")).region(),
            TraeRegion::Global
        );
        assert_eq!(parse_variant_id(Some("cn")).region(), TraeRegion::Cn);
    }

    /// 显式的**程序位**历史值**不许**被区域映射顺手改掉：它们的落盘槽位不同
    /// （`profiles` vs `profiles_trae_merged`），改了指就会把快照写进另一代客户端目录。
    #[test]
    fn legacy_program_ids_keep_their_own_variant() {
        assert_eq!(parse_variant_id(Some("trae_work")), TraeVariant::TraeWork);
        assert_eq!(parse_variant_id(Some("trae_cn")), TraeVariant::Trae);
        assert_eq!(
            parse_variant_id(Some("global_trae_code")),
            TraeVariant::GlobalTraeCode
        );
        assert_eq!(
            parse_variant_id(Some("global_trae_merged")),
            TraeVariant::GlobalTraeMerged
        );
        // 未知 / 空 / 缺省 ⇒ 默认变体（宽容回落，不 panic）。
        assert_eq!(parse_variant_id(Some("trae_bogus")), TraeVariant::default());
        assert_eq!(parse_variant_id(Some("")), TraeVariant::default());
        assert_eq!(parse_variant_id(None), TraeVariant::default());
    }

    /// `parse_variant_param` 只是 [`parse_variant_id`] 的取值壳（从 JSON 里拿 `variant`）。
    #[test]
    fn parse_variant_param_reads_the_variant_key() {
        assert_eq!(
            parse_variant_param(&json!({ "variant": "global" })),
            TraeVariant::GlobalTraeMerged
        );
        assert_eq!(parse_variant_param(&json!({})), TraeVariant::default());
    }

    #[test]
    fn accounts_overview_has_stable_shape() {
        let value = accounts_overview();
        for key in ["accounts", "groups", "total", "cooling", "ungrouped"] {
            assert!(value.get(key).is_some(), "缺少字段 {key}");
        }
        assert!(value.get("accounts").unwrap().is_array());
        assert!(value.get("groups").unwrap().is_array());
        // 计数类字段必须是数字，不是字符串
        assert!(value.get("total").unwrap().is_u64());
        assert!(value.get("cooling").unwrap().is_u64());
    }

    #[test]
    fn checkin_status_shape_is_camel_case() {
        let value = checkin_status();
        for key in [
            "summary",
            "summaryIsToday",
            "cooldowns",
            "cooldownCount",
            "logFile",
        ] {
            assert!(value.get(key).is_some(), "缺少字段 {key}");
        }
        assert!(value.get("summary_is_today").is_none());
    }

    #[test]
    fn credits_overview_is_camel_case_and_numeric() {
        let value = credits_overview();
        for key in [
            "remaining",
            "expireTimes",
            "updatedAt",
            "balances",
            "records",
            "daily",
            "todayEarned",
            "historyDays",
        ] {
            assert!(value.get(key).is_some(), "缺少字段 {key}");
        }
        assert!(value.get("expire_times").is_none());
        assert!(value.get("todayEarned").unwrap().is_i64());
    }

    #[test]
    fn parse_checkin_options_defaults_match_module_defaults() {
        // 未显式传 `skipCheckedIn` 时会读设置文件，因此必须隔离 HOME：
        // 否则本用例的结果取决于跑测试的机器上那份真实设置，会随用户操作而红。
        // 走 `HomeOverrideGuard`（内部已持 env 锁并在 drop 时还原），不要手动加锁。
        let dir = std::env::temp_dir().join(format!("trae-parse-checkin-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let _guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        let options = parse_checkin_options(&json!({})).unwrap();
        assert_eq!(options.scope, Scope::All);
        // 隔离目录里没有设置文件 → 落 `TraeSettings` 的默认值，与模块默认一致。
        assert_eq!(
            options.skip_checked_in,
            settings::TraeSettings::default().checkin_skip_checked
        );
        assert!(options.skip_expired);
        // 默认 retry 与 CheckinOptions::default 必须一致，否则两条通道行为不同
        assert_eq!(options.retry, CheckinOptions::default().retry);
    }

    /// 设置页的三个签到控件必须真的生效。
    ///
    /// 这是回归护栏 —— 修之前 `parse_checkin_options` 对这三个值全部硬编码
    /// （`true` / `true` / `1`），从不读设置，用户在设置页怎么改都没有效果。
    #[test]
    fn checkin_settings_actually_reach_checkin_options() {
        let dir = std::env::temp_dir().join(format!("trae-parse-skip-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let _guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        // 默认（设置文件不存在）三个值都走内置默认。
        let defaults = parse_checkin_options(&json!({})).unwrap();
        assert!(defaults.skip_checked_in);
        assert!(defaults.skip_expired);
        assert_eq!(defaults.retry, 1);

        // 三个都改掉 → 必须全部传进签到选项。
        settings::patch(json!({
            "checkinSkipChecked": false,
            "checkinSkipExpired": false,
            "retry": 3
        }))
        .expect("写入设置不应失败");
        let patched = parse_checkin_options(&json!({})).unwrap();
        assert!(
            !patched.skip_checked_in,
            "checkinSkipChecked 没有传到签到选项，控件是假的"
        );
        assert!(
            !patched.skip_expired,
            "checkinSkipExpired 没有传到签到选项，控件是假的"
        );
        assert_eq!(patched.retry, 3, "retry 没有传到签到选项，控件是假的");

        // 改回来 → 必须跟着恢复（证明确实是读设置，而不是「一旦为 false 就卡住」）。
        settings::patch(json!({
            "checkinSkipChecked": true,
            "checkinSkipExpired": true,
            "retry": 1
        }))
        .expect("写入设置不应失败");
        let restored = parse_checkin_options(&json!({})).unwrap();
        assert!(restored.skip_checked_in);
        assert!(restored.skip_expired);
        assert_eq!(restored.retry, 1);

        // 请求参数优先于设置（单次调用可覆盖）。
        settings::patch(json!({
            "checkinSkipChecked": true,
            "checkinSkipExpired": true,
            "retry": 1
        }))
        .expect("写入设置不应失败");
        let overridden = parse_checkin_options(&json!({
            "skipCheckedIn": false,
            "skipExpired": false,
            "retry": 4
        }))
        .unwrap();
        assert!(!overridden.skip_checked_in, "请求参数应优先于设置");
        assert!(!overridden.skip_expired, "请求参数应优先于设置");
        assert_eq!(overridden.retry, 4, "请求参数应优先于设置");
    }

    /// 设置里的脏 `retry`（负数 / 超大）必须被夹住，不能把重试循环放大。
    #[test]
    fn checkin_retry_from_settings_is_clamped() {
        let dir = std::env::temp_dir().join(format!("trae-parse-retry-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let _guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        settings::patch(json!({ "retry": -5 })).expect("写入设置不应失败");
        assert_eq!(
            parse_checkin_options(&json!({})).unwrap().retry,
            0,
            "负重试次数应归零，而不是当成无符号大数"
        );

        settings::patch(json!({ "retry": 9999 })).expect("写入设置不应失败");
        assert_eq!(
            parse_checkin_options(&json!({})).unwrap().retry,
            MAX_CHECKIN_RETRY,
            "超上限的重试次数必须被夹到 MAX_CHECKIN_RETRY"
        );
    }

    #[test]
    fn parse_checkin_options_reads_selected_scope() {
        let options = parse_checkin_options(&json!({
            "scope": "selected",
            "userIds": ["a", "b", 3],
            "skipCheckedIn": false,
            "retry": 99
        }))
        .unwrap();
        // `scope` 只承载「范围类型」；具体勾选的账号在 `user_ids` 里，
        // 由 `account::resolve_user_ids` 合并（Selected 支持两处来源）。
        assert_eq!(options.scope, Scope::Selected(Vec::new()));
        assert_eq!(options.user_ids, Some(vec!["a".into(), "b".into()]));
        // 非字符串项必须被丢弃，而不是变成 "3"
        assert!(!options
            .user_ids
            .as_ref()
            .unwrap()
            .contains(&"3".to_string()));
        assert!(!options.skip_checked_in);
        // retry 必须被夹到上限，避免前端传入 1e9 造成无限重试
        assert_eq!(options.retry, 5);
    }

    #[test]
    fn parse_checkin_options_rejects_unknown_scope() {
        assert!(parse_checkin_options(&json!({ "scope": "grup:x" })).is_err());
    }

    /// 定时签到必须**覆盖两个区域**，且每段的形状可辨认（区域 + 实际用的变体 + 报告）。
    ///
    /// 可证伪性：
    /// - 只签一个区域（漏掉国际版）→ 第一条断言红；
    /// - 不回报 `variant` → 第二条断言红（排查「签的是哪条库」时这是唯一的线索）；
    /// - 把区域的 `report` 拼成裸对象（丢掉 `totalOk` 等字段）→ 第三条断言红。
    ///
    /// 本用例在**空账号库**下跑（`TempEnv` 隔离了 home）⇒ `run_checkin` 计划出 0 个账号、
    /// 不发任何网络请求，因此它只验形状与遍历，不验签到语义（那是 `checkin` 模块的测试）。
    #[tokio::test]
    async fn scheduled_checkin_covers_both_regions_with_identifiable_shape() {
        let _env = crate::modules::trae::test_support::TempEnv::with_device_fixture();

        let value = run_scheduled_checkin().await;
        let regions = value
            .get("regions")
            .and_then(Value::as_array)
            .expect("必须回报 regions 数组");

        let labels: Vec<&str> = regions
            .iter()
            .filter_map(|item| item.get("region").and_then(Value::as_str))
            .collect();
        assert_eq!(labels, vec!["cn", "global"], "必须两个区域各签一轮");

        for item in regions {
            assert!(
                item.get("variant").and_then(Value::as_str).is_some(),
                "每段都要回报实际使用的变体: {item}"
            );
            let report = item.get("report").expect("每段都要有 report");
            for key in ["total", "totalOk", "already", "failed", "results"] {
                assert!(report.get(key).is_some(), "report 缺少字段 {key}: {report}");
            }
            // 空库 ⇒ 一个账号都没处理，也不能因此报错。
            assert_eq!(report.get("total").and_then(Value::as_u64), Some(0));
        }
    }

    /// 造一个 `hours` 小时后到期的 Trae JWT。
    fn jwt_expiring_in_hours(uid: &str, hours: i64) -> String {
        use base64::Engine as _;
        let payload = json!({
            "data": { "id": uid },
            "exp": chrono::Utc::now().timestamp() + hours * 3600,
        });
        let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(serde_json::to_vec(&payload).unwrap());
        format!("Cloud-IDE-JWT header.{encoded}.signature")
    }

    /// 自动续期必须覆盖**全部 6 条变体**（区域 × 程序位），且每段形状可辨认。
    ///
    /// 可证伪性（**本轮缺陷的护栏**）：
    /// - 只遍历国内两条（写成 `TraeVariant::all()`）⇒ 变体清单断言红
    ///   —— 国际版与 TraeCode 的账号会**永远续不上**；
    /// - 不回报 `variant` ⇒ 第二条断言红（排查「哪条库没续」时这是唯一线索）；
    /// - 把结果拼成裸对象（丢掉 `refreshed` / `skipped` / `failed`）⇒ 第三条红。
    ///
    /// 本用例在**空账号库**下跑（`TempEnv` 隔离了 home）⇒ 一个账号都不处理、
    /// 不发任何网络请求，因此它只验形状与遍历口径，不验续期语义
    /// （窗口判据在 `account::tests::needs_jwt_refresh_is_the_single_predicate_*`）。
    #[tokio::test]
    async fn jwt_refresh_cycle_covers_every_variant_with_identifiable_shape() {
        let _env = crate::modules::trae::test_support::TempEnv::with_device_fixture();

        let value = run_jwt_refresh_cycle().await;
        let variants = value
            .get("variants")
            .and_then(Value::as_array)
            .expect("必须回报 variants 数组");

        // 字面量钉死：顺序 = `all_specs()` 的顺序（收敛后 = 两个区域各一个合并版）。
        // ★ issue #28：退役的四条变体不再被周期任务遍历 —— 它们没有对应客户端，
        //   遍历它们等于对着一个已卸载的目录反复重试。
        let labels: Vec<&str> = variants
            .iter()
            .filter_map(|item| item.get("variant").and_then(Value::as_str))
            .collect();
        assert_eq!(
            labels,
            vec!["trae_merged", "global_trae_merged"],
            "续期必须覆盖全部可选变体（漏掉国际版会让那些账号永远续不上）"
        );
        let regions: Vec<&str> = variants
            .iter()
            .filter_map(|item| item.get("region").and_then(Value::as_str))
            .collect();
        assert_eq!(regions, vec!["cn", "global"]);

        for item in variants {
            for key in ["total", "refreshed", "skipped", "failed", "results"] {
                assert!(item.get(key).is_some(), "每段都要有 {key}: {item}");
            }
            // 空库 ⇒ 一个账号都没处理，也不能因此报错。
            assert_eq!(item.get("total").and_then(Value::as_u64), Some(0));
            assert_eq!(item.get("refreshed").and_then(Value::as_u64), Some(0));
            assert_eq!(item.get("failed").and_then(Value::as_u64), Some(0));
        }
    }

    /// ★ 自动续期**只碰需要续期的账号** —— 不需要的一律不发请求。
    ///
    /// 为什么这条非有不可：「每轮把全部账号都 exchange 一遍」在功能上看不出问题
    /// （JWT 确实变新了），代价却是**白打上游 + 可能触发风控**，而且每轮都要
    /// 走一次签名与写盘。判据只能靠「跳过的条数」观察。
    ///
    /// 可证伪性：删掉 `account::needs_jwt_refresh` 这道闸门 ⇒ 该账号会被交给
    /// `refresh_jwt_for`，而它**没有 refresh_token** ⇒ 返回错误 ⇒ `failed` 变 1 ⇒ 红。
    /// （刻意选「没有 refresh_token」的账号：它在发网络请求**之前**就返回错误，
    /// 因此这条护栏不需要网络、也不会挂。）
    #[tokio::test]
    async fn jwt_refresh_cycle_skips_accounts_that_do_not_need_renewal() {
        let _env = crate::modules::trae::test_support::TempEnv::with_device_fixture();

        account::save_accounts_for(
            TraeVariant::TraeMerged,
            &account::AccountsFile {
                accounts: vec![account::RawAccount {
                    name: "far-from-expiry".into(),
                    user_id: Some("uid-far".into()),
                    // 100h 后到期 ⇒ 不在 24h 告警窗口内。
                    jwt: jwt_expiring_in_hours("uid-far", 100),
                    refresh_token: None,
                    added_at: None,
                    updated_at: None,
                    remark: None,
                }],
                ..Default::default()
            },
        )
        .expect("写入账号库不应失败");

        let value = run_jwt_refresh_cycle().await;
        let segment = value
            .get("variants")
            .and_then(Value::as_array)
            .and_then(|items| {
                items
                    .iter()
                    .find(|item| item.get("variant").and_then(Value::as_str) == Some("trae_merged"))
            })
            .expect("必须有 trae_merged 段");

        assert_eq!(segment.get("total").and_then(Value::as_u64), Some(1));
        assert_eq!(
            segment.get("skipped").and_then(Value::as_u64),
            Some(1),
            "不需要续期的账号必须计入 skipped"
        );
        assert_eq!(segment.get("refreshed").and_then(Value::as_u64), Some(0));
        assert_eq!(
            segment.get("failed").and_then(Value::as_u64),
            Some(0),
            "不该对不需要续期的账号发请求（闸门被删掉时这里会变成 1）"
        );
    }

    #[test]
    fn parse_switch_options_requires_user_id() {
        assert!(parse_switch_options(&json!({})).is_err());
        assert!(parse_switch_options(&json!({ "userId": "   " })).is_err());
        let options = parse_switch_options(&json!({ "userId": "u1" })).unwrap();
        assert_eq!(options.user_id, "u1");
        // 默认要启动客户端：切换后不启动等于让用户手动再点一次
        assert!(options.launch);
        assert!(!options.reset_device);
        assert_eq!(options.proxy_port, None);
    }

    #[test]
    fn parse_switch_options_reads_proxy_port_and_flags() {
        let options = parse_switch_options(&json!({
            "userId": "u1",
            "launch": false,
            "proxyPort": 8899,
            "resetDevice": true
        }))
        .unwrap();
        assert!(!options.launch);
        assert_eq!(options.proxy_port, Some(8899));
        assert!(options.reset_device);
    }

    #[test]
    fn group_op_rejects_unknown_action() {
        assert!(group_op("nope", &json!({})).is_err());
        assert!(group_op("create", &json!({})).is_err(), "空名分组应被拒绝");
        assert!(group_op("update", &json!({})).is_err(), "缺少 id");
        assert!(group_op("delete", &json!({})).is_err(), "缺少 id");
        assert!(group_op("move", &json!({})).is_err(), "缺少 userId");
    }

    #[test]
    fn clear_cooldown_single_vs_all_scope_is_explicit() {
        // 返回必须带上 scope，前端才能区分「清了一个」与「清了全部」。
        let single = clear_cooldown(Some("u1")).unwrap();
        assert_eq!(single.get("scope").unwrap().as_str(), Some("single"));
        let all = clear_cooldown(None).unwrap();
        assert_eq!(all.get("scope").unwrap().as_str(), Some("all"));
        // 空字符串等同未提供
        let all2 = clear_cooldown(Some("")).unwrap();
        assert_eq!(all2.get("scope").unwrap().as_str(), Some("all"));
    }

    /// `unsupported_note` 是「平台做不到」的唯一形状来源：字段名必须逐字钉死，
    /// 否则前端 `CapabilityBadge` 会静默拿不到 `supportedOn`/`reason`。
    #[test]
    fn unsupported_note_has_the_pinned_four_field_shape() {
        let value = unsupported_note("cache_metrics", "缓存命中率", "上游不回传 cache 字段");
        let object = value.as_object().expect("必须是对象");
        let keys: std::collections::BTreeSet<&str> = object.keys().map(String::as_str).collect();
        let expected: std::collections::BTreeSet<&str> =
            ["capability", "label", "supportedOn", "reason"]
                .into_iter()
                .collect();
        assert_eq!(keys, expected, "字段名 / 数量漂移");
        assert_eq!(value["capability"], "cache_metrics");
        assert_eq!(value["label"], "缓存命中率");
        // 这些维度在任何平台都不存在 → supportedOn 恒为破折号（前端据此渲染「平台不支持」）。
        assert_eq!(value["supportedOn"], "—");
        assert_eq!(value["reason"], "上游不回传 cache 字段");
        // 绝不用「成功」冒充（MEMORY.md §八）。
        assert!(value.get("ok").is_none());
    }

    /// Token 统计必须透出新聚合键；scope 缺省应为「全部」。
    #[test]
    fn token_statistics_exposes_new_aggregation_keys() {
        let dir = std::env::temp_dir().join(format!("trae-token-handlers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let _guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        let value = token_statistics(None, TraeTokenScope::default());
        assert_eq!(TraeTokenScope::default(), TraeTokenScope::All);
        for key in ["variantCounts", "modelDaily", "unsupported"] {
            assert!(value.get(key).is_some(), "缺少字段 {key}");
        }
        assert!(value.get("variantCounts").unwrap().is_object());
        assert!(value
            .get("variantCounts")
            .unwrap()
            .get("unlabeled")
            .is_some());
        assert!(value.get("modelDaily").unwrap().is_array());
        assert!(value.get("unsupported").unwrap().is_array());
    }

    /// `open_data_dir` 在非 Windows 上必须返回**结构化 Unsupported**（四个字段），
    /// 而不是裸错误或假成功。
    ///
    /// ## ★ Windows 分支只测定位，绝不真打开（2026-10-21 用户报障）
    ///
    /// `open_data_dir` 的 Windows 分支会 `spawn explorer`。本机 `%APPDATA%` 下
    /// `TRAE SOLO` / `TRAE SOLO CN` 两个 userData 都真实存在（TraeWork 候选表就是
    /// 这两个名字，按活跃度取首项 ⇒ 落到 `TRAE SOLO`），于是**旧用例每跑一次
    /// `cargo test` 就在用户桌面弹一个「TRAE SOLO - 文件资源管理器」窗口** ——
    /// 被当成「这个目录莫名其妙自己打开」。因此 Windows 分支改为只调纯函数
    /// [`resolve_open_dir`]，不触发任何进程。
    ///
    /// ## 为什么隔离 home 造不出「没有 Trae」
    ///
    /// `HomeOverrideGuard` 改的是 `BUDDY_SWITCH_HOME`，**管不到** `data_dir_base()`
    /// （它读 `APPDATA`）⇒ 本机永远能定位到真实目录。所以 Windows 分支只能二选一
    /// 断言（Ok ⇒ 是已存在目录 / Err ⇒ 文案点名变体），不能假定走哪一支。
    #[test]
    fn open_data_dir_is_structured_unsupported_off_windows() {
        // ★ Windows 上**不许**调 `open_data_dir`：它真的会 `spawn explorer`。本机
        //   `%APPDATA%` 下 `TRAE SOLO` 与 `TRAE SOLO CN` 两个 userData 都存在
        //   （TraeWork 候选表正是这两个名字）⇒ 旧用例每跑一次 `cargo test` 就在用户
        //   桌面弹一个「TRAE SOLO - 文件资源管理器」窗口。这里只测**纯函数**
        //   `resolve_open_dir`：Ok ⇒ 必须是已存在目录；Err ⇒ 文案可读且点名变体。
        if cfg!(windows) {
            match resolve_open_dir(TraeVariant::TraeWork) {
                Ok(dir) => assert!(
                    dir.is_dir(),
                    "定位结果必须是已存在的目录（select_data_dir_for 只返回存在的候选）: {}",
                    dir.display()
                ),
                Err(error) => {
                    assert!(
                        error.contains("未找到"),
                        "Err 必须说明是「没找到数据目录」，实际: {error}"
                    );
                    assert!(
                        error.contains(TraeVariant::TraeWork.display_name()),
                        "Err 必须点名变体，实际: {error}"
                    );
                }
            }
            return;
        }

        let value = open_data_dir(TraeVariant::TraeWork).expect("非 Windows 走 Unsupported 分支");
        assert_eq!(value["capability"], "open_data_dir");
        assert_eq!(value["supportedOn"], "Windows");
        assert!(value.get("reason").is_some());
        assert!(value.get("ok").is_none(), "非 Windows 不得返回假成功");
    }
}
