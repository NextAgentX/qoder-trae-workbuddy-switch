//! 定时任务的**运行时**调度：派发、按点循环、启动补跑。
//!
//! 与 [`super::schedule`] 的分工：`schedule` 只管配置与「下一次几点触发」这类**纯函数**
//! （可在无 tokio 运行时的单测里验证）；本模块管**真的去跑**。
//!
//! ⚠️ 历史缺陷（本模块存在的原因）：排程循环此前**只写在 `buddy-switch-server` 二进制里**，
//! 而桌面端（`src-tauri`）的 `spawn_background_loops` 是四个**写死周期**的循环（签到 30 分钟 /
//! 旅行 30 分钟 / 领取 15 分钟 / 保活每天一次）。于是设置页「定时任务排程」的 13 个控件
//! （六类开关 + 六份小时表 + 活跃上报次数）在桌面端**全部空转**——最典型的是「活跃地图」
//! 从未执行，用户在官网对照连登热力图发现始终没点亮。
//!
//! 现在桌面端与服务端**共用这一份**实现：两端只负责 `spawn`，排程语义只有一份，不会漂移。

use serde_json::{json, Value};
use std::collections::HashSet;
use std::time::Duration;

/// Trae 分区（第二条产品线）的定时签到。**与上面的 `checkin` 是两套**：
/// 前者签 WorkBuddy 的账号库，它签 Trae 的区域账号库，两者数据、端点、凭据全不相通。
///
/// 刻意走 `trae::handlers` 而不是 `trae::checkin`：签到选项的解析链
/// 「请求参数 > 用户设置 > 内置默认」在 handlers 里单点承担，绕过去就会让设置页的
/// 「重试次数 / 跳过已签 / 跳过过期」对自动签到失效（本仓库已踩过三次的假控件）。
use super::trae::handlers as trae_handlers;
use super::{
    activity, cat, checkin, config, qoder, refresh,
    region::Region,
    schedule::{self, ScheduleConfig, ScheduleTask},
    travel,
};

/// 任务被禁用（`hours` 为空）时重查配置的间隔：1 分钟。
///
/// 禁用态不能退出循环（否则用户后来打开开关就再也不会生效），只需低频重查。
const DISABLED_RECHECK_MS: u64 = 60_000;

/// 单次 `sleep` 的上限：**1 分钟分片**。
///
/// 排程点可能远在十几小时后，但「待办时刻」会由**另一条路径**写入（启动补跑里的
/// Qoder 签到会写 `pendingRetryMs`）。一口气睡到排程点就会把它错过——那正是
/// 「09:00 白跑、10:05 该补跑却没跑」的成因。分片后最迟 1 分钟必重算一次。
const MAX_SLEEP_MS: u64 = 60_000;

/// 某类任务在当前进程里的「待办时刻」（epoch 毫秒）。
///
/// 目前只有 Qoder 签到需要它：上游每日实例在 10:00（UTC+8）切换，排程若在本日
/// 10:00 之前跑，签到的必然是上一个实例（`already`）。`qoder::checkin` 会把
/// 「新实例出来后再跑一轮」的时刻写进台账，本循环据此提前唤醒。
fn pending_retry_at(task: ScheduleTask) -> Option<i64> {
    match task {
        ScheduleTask::QoderCheckin => qoder::region::QoderRegion::all()
            .into_iter()
            .filter_map(qoder::checkin::pending_retry_ms)
            .min(),
        _ => None,
    }
}

/// 清掉待办（已到点执行 / 任务被关闭）。
fn clear_pending_retry(task: ScheduleTask) {
    if task == ScheduleTask::QoderCheckin {
        for region in qoder::region::QoderRegion::all() {
            qoder::checkin::clear_pending_retry(region);
        }
    }
}

/// 哪些任务在**进程启动时补跑一轮**。
///
/// 只补「今天该做但还没做」的几类：签到核验（WorkBuddy 与 Trae 各一）、Trae JWT 续期、
/// 旅行派出+领取、保活。活跃上报 / 夜猫子不在其中——它们是「每天至多一次」的
/// 积分动作，交给排程小时表即可，启动就跑会让「我明明设了 10 点」的语义失效。
///
/// Trae 签到**在其中**：排程定在 9 点、而用户 10 点才开这个应用是常态，
/// 不补跑就会变成「打开时已过点，今天整天不签」——那等于「自动签到」对多数人不生效。
/// 它有自己的开关且**默认关闭**（见 `schedule::default_schedule`），
/// 因此补跑不会让任何人被突如其来的外部请求影响。
///
/// Trae JWT 续期**也在其中**（2026-10-14 新增）：它是「凭据到期前必须有人换」的动作，
/// 而到期时刻由**上游签发时决定**、与我们的小时表无关 —— 应用恰好没开在那两个整点是
/// 常态，不补跑就等于「续期看运气」。它只对**真的快到期**的账号发请求
/// （`account::needs_jwt_refresh`），没有到期账号时这一轮只是读一遍账号库。
const STARTUP_TASKS: [ScheduleTask; 7] = [
    ScheduleTask::Checkin,
    ScheduleTask::TraeCheckin,
    ScheduleTask::TraeJwtRefresh,
    ScheduleTask::Travel,
    ScheduleTask::Keepalive,
    // Qoder 两条与 Trae 两条**同判据**：签到默认关（opt-in）、保活默认开。
    ScheduleTask::QoderCheckin,
    ScheduleTask::QoderKeepalive,
];

/// 启动补跑的任务清单（**纯函数**）：受各自排程开关约束，关掉的任务一次都不跑。
///
/// 为什么必须显式按开关过滤：桌面端此前的启动补跑是**无条件**的，于是「关闭某类任务」
/// 的开关在桌面端形同虚设（关了照样跑）。抽成纯函数后可用单测钉住这一点。
pub fn startup_tasks(cfg: &ScheduleConfig) -> Vec<ScheduleTask> {
    STARTUP_TASKS
        .into_iter()
        .filter(|task| task.enabled(cfg))
        .collect()
}

/// 派发一类定时任务并返回它的执行结果。
///
/// 返回值供「立即执行」这类手动入口展示：各业务模块自身的返回原样内嵌，便于定位到具体
/// region / 账号（例如活跃上报会带回每个账号的 `reported` 与 `streakDays`）。
///
/// region 隔离在此收敛：签到（CN / Global 均支持，issue #311）与活跃上报、保活按 region
/// 各自执行；旅行 / 夜猫子只有 CN 有对应上游。
pub async fn run_scheduled_task(task: ScheduleTask) -> Value {
    run_scheduled_task_filtered(task, None).await
}

/// 只执行 `only` 里的账号（`None` = 全量）。issue #308：按账号独立抖动时，
/// 排程循环到点只派发「此刻已到点」的账号，其余账号等自己的时刻。
pub async fn run_scheduled_task_filtered(
    task: ScheduleTask,
    only: Option<&HashSet<String>>,
) -> Value {
    match task {
        ScheduleTask::Checkin => {
            let mut regions = Vec::new();
            for region in Region::all() {
                regions.push(
                    checkin::run_checkin_cycle_for_filtered(
                        region,
                        checkin::CheckinCycleMode::PeriodicRecovery,
                        only,
                    )
                    .await,
                );
            }
            json!({ "task": task.as_str(), "regions": regions })
        }
        // 一趟派出 + 一趟领奖闭环。
        ScheduleTask::Travel => {
            let dispatched = travel::run_travel_cycle_filtered(only).await;
            let claimed = travel::run_travel_claim_cycle_filtered(only).await;
            json!({ "task": task.as_str(), "dispatched": dispatched, "claimed": claimed })
        }
        ScheduleTask::Activity => {
            let mut regions = Vec::new();
            for region in Region::all() {
                regions.push(activity::run_activity_cycle_for_filtered(region, only).await);
            }
            json!({ "task": task.as_str(), "regions": regions })
        }
        ScheduleTask::Keepalive => {
            let mut regions = Vec::new();
            for region in Region::all() {
                regions.push(refresh::run_keepalive_cycle_for_filtered(region, only).await);
            }
            json!({ "task": task.as_str(), "regions": regions })
        }
        ScheduleTask::Cat => {
            json!({ "task": task.as_str(), "result": cat::run_cat_cycle_for_filtered(Region::Cn, only).await })
        }
        // Trae 的账号体系与 WorkBuddy **没有 region 交集**（`Region` 只有 CN/Global，
        // 而 Trae 的区域是它自己那本账号库的轴），因此这里不套 `Region::all()` 循环：
        // 遍历哪个区域由 `trae::handlers::run_scheduled_checkin` 自己决定（两本库各签一轮）。
        ScheduleTask::TraeCheckin => {
            json!({ "task": task.as_str(), "result": trae_handlers::run_scheduled_checkin_filtered(only).await })
        }
        // 同上：Trae 的账号库按**变体**分家（不是 `Region`），遍历哪几条由
        // `run_jwt_refresh_cycle` 自己决定（`all_specs()` 全 6 条，含国际版与 TraeCode）。
        ScheduleTask::TraeJwtRefresh => {
            json!({ "task": task.as_str(), "result": trae_handlers::run_jwt_refresh_cycle_filtered(only).await })
        }
        // Qoder 的账号库同样按它**自己的区域轴**分家（`QoderRegion`，不是 `Region`）——
        // 两者恰好都是 cn/global，但语义不同（`Region` 是 WorkBuddy 的轴）。
        // 显式遍历 `QoderRegion::all()` 而不是复用 `Region::all()`：一旦哪天真加了
        // 第三个区域，这里不会静默少签一个。
        ScheduleTask::QoderCheckin => {
            let mut regions = Vec::new();
            for region in qoder::region::QoderRegion::all() {
                regions.push(qoder::checkin::run_cycle_for_filtered(region, only).await);
            }
            json!({ "task": task.as_str(), "regions": regions })
        }
        ScheduleTask::QoderKeepalive => {
            let mut regions = Vec::new();
            for region in qoder::region::QoderRegion::all() {
                regions.push(qoder::refresh::run_keepalive_cycle_for_filtered(region, only).await);
            }
            json!({ "task": task.as_str(), "regions": regions })
        }
    }
}

/// 收集某类定时任务作用域内的稳定账号 id（issue #308）。
///
/// 返回 `None` 表示**回退任务级调度**：作用域内没有账号，或存在缺稳定 id 的脏记录
/// （宁可沿用旧的全量唤醒，也不能漏掉一个无法识别的账号）。
fn task_account_ids(task: ScheduleTask) -> Option<Vec<String>> {
    fn push_unique(ids: &mut Vec<String>, id: String) {
        if !id.is_empty() && !ids.contains(&id) {
            ids.push(id);
        }
    }
    fn finish(ids: Vec<String>) -> Option<Vec<String>> {
        (!ids.is_empty()).then_some(ids)
    }
    let mut ids: Vec<String> = Vec::new();
    match task {
        ScheduleTask::Checkin | ScheduleTask::Activity | ScheduleTask::Keepalive => {
            for region in Region::all() {
                for acc in super::account::load_accounts_for(region) {
                    let id = super::account::schedule_account_id(&acc)?;
                    push_unique(&mut ids, id);
                }
            }
        }
        ScheduleTask::Travel | ScheduleTask::Cat => {
            for acc in super::account::load_accounts() {
                let id = super::account::schedule_account_id(&acc)?;
                push_unique(&mut ids, id);
            }
        }
        ScheduleTask::TraeCheckin | ScheduleTask::TraeJwtRefresh => {
            for spec in super::trae::variant::all_specs() {
                for raw in super::trae::account::load_accounts_for(spec.variant).accounts {
                    let id = super::trae::account::resolve_user_id(&raw);
                    if id.trim().is_empty() {
                        return None;
                    }
                    push_unique(&mut ids, id);
                }
            }
        }
        ScheduleTask::QoderCheckin | ScheduleTask::QoderKeepalive => {
            for region in qoder::region::QoderRegion::all() {
                for acc in qoder::account::load_accounts_for(region).accounts {
                    let id = acc.uid.trim().to_string();
                    if id.is_empty() {
                        return None;
                    }
                    push_unique(&mut ids, id);
                }
            }
        }
    }
    finish(ids)
}

/// 本机标识（进程内只取一次），参与抖动盐，使同一账号在多台设备上不再算出同一时刻。
///
/// 取系统自带、重启不变的标识：Windows 用 `COMPUTERNAME`，Linux 用 `/etc/machine-id`，
/// macOS 用 `kern.uuid`，都取不到时回退 `hostname` 命令。全部失败时返回空串，
/// 退化为旧的跨设备一致行为。
fn device_salt() -> &'static str {
    use std::sync::OnceLock;
    static DEVICE: OnceLock<String> = OnceLock::new();
    DEVICE.get_or_init(|| {
        #[cfg(windows)]
        {
            if let Ok(name) = std::env::var("COMPUTERNAME") {
                let name = name.trim();
                if !name.is_empty() {
                    return name.to_string();
                }
            }
        }
        #[cfg(target_os = "linux")]
        {
            if let Ok(id) = std::fs::read_to_string("/etc/machine-id") {
                let id = id.trim();
                if !id.is_empty() {
                    return id.to_string();
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            if let Ok(out) = std::process::Command::new("/usr/sbin/sysctl")
                .args(["-n", "kern.uuid"])
                .output()
            {
                if out.status.success() {
                    let id = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if !id.is_empty() {
                        return id;
                    }
                }
            }
        }
        if let Ok(out) = std::process::Command::new("hostname").output() {
            if out.status.success() {
                let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !name.is_empty() {
                    return name;
                }
            }
        }
        String::new()
    })
}

/// 单账号的抖动盐：`任务|账号 id`，设备标识非空时追加 `|设备标识`。
///
/// 设备标识为空时保持旧格式，避免取不到设备标识的环境行为漂移。
fn account_jitter_salt(task: ScheduleTask, account_id: &str, device: &str) -> String {
    if device.is_empty() {
        format!("{}|{}", task.as_str(), account_id)
    } else {
        format!("{}|{}|{}", task.as_str(), account_id, device)
    }
}

/// 给一组账号算最近唤醒时刻，并返回**该时刻到点**的全部账号 id（issue #308）。
///
/// salt = `"{task}|{account_id}[|{device}]"`：同一任务下每个账号各自独立偏移；同一账号同一天
/// 结果恒定；`jitter == 0` 时偏移恒为 0。`at` 恒严格大于 `now_ms`（由
/// [`schedule::next_fire_with_jitter`] 保证）。
fn next_fire_for_accounts(
    task: ScheduleTask,
    times: &[schedule::TimeOfDay],
    jitter: u32,
    account_ids: &[String],
    device: &str,
    now_ms: i64,
) -> Option<(i64, Vec<String>)> {
    let mut chosen: Option<(i64, Vec<String>)> = None;
    for id in account_ids {
        let salt = account_jitter_salt(task, id, device);
        let at = schedule::next_fire_with_jitter(times, jitter, &salt, now_ms)?;
        match &mut chosen {
            None => chosen = Some((at, vec![id.clone()])),
            Some((best, due)) => {
                if at < *best {
                    *best = at;
                    *due = vec![id.clone()];
                } else if at == *best {
                    due.push(id.clone());
                }
            }
        }
    }
    chosen
}

/// 某一类任务的排程循环：**永不返回**，由调用方 `spawn` 到后台。
///
/// 每轮**重新读取配置**并重算自己的 `next_fire`，因此运行期间改动时点表或开关、
/// **下一轮即生效**，无需重启应用。任务被禁用（`times` 为空）时不派发，只按 1 分钟重查。
///
/// 唤醒时刻取 `min(下一个排程点, 待办时刻)`：待办时刻由签到模块在**发现「只是重复签
/// 上一个实例」**时写入（见 `qoder::checkin::retry_after_ms`），用于等上游 10:00 刷新后
/// 补跑一轮。睡眠按 [`MAX_SLEEP_MS`] 分片，保证「另一条路径刚写进去的待办」不会被长睡吞掉。
pub async fn schedule_loop(task: ScheduleTask) {
    loop {
        let cfg = schedule::load_schedule_config();
        let now = config::now_ms();
        let times = task.times(&cfg);
        let jitter = task.jitter(&cfg);
        // issue #308：抖动按**账号**独立计算（salt = `任务|账号稳定 id|设备标识`），同一任务的
        // 多个账号不再共用同一偏移、不会在同一分钟连发；设备标识让同一账号在多台设备上
        // 也各自独立。`jitter == 0` 时偏移恒为 0，直接用任务级 `next_fire`（与旧实现
        // 逐毫秒等价）；作用域为空或存在缺稳定 id 的脏记录时也回退任务级调度，避免漏跑。
        let account_plan = if jitter > 0 {
            task_account_ids(task).and_then(|ids| {
                next_fire_for_accounts(task, times, jitter, &ids, device_salt(), now)
            })
        } else {
            None
        };
        let (at, due_accounts) = match account_plan {
            Some((at, due)) => (Some(at), Some(due)),
            None => (
                schedule::next_fire_with_jitter(times, jitter, task.as_str(), now),
                None,
            ),
        };
        // 任务被禁用：1 分钟后重查配置，并**清掉待办** —— 否则关掉开关后仍会在
        // 待办时刻跑一次，那个开关就成了假控件。
        let Some(at) = at else {
            clear_pending_retry(task);
            tokio::time::sleep(Duration::from_millis(DISABLED_RECHECK_MS)).await;
            continue;
        };
        let pending = pending_retry_at(task);
        let wake = pending.map_or(at, |deferred| deferred.min(at));
        let wait_ms = ((wake - now).max(0) as u64).min(MAX_SLEEP_MS);
        tokio::time::sleep(Duration::from_millis(wait_ms)).await;
        // 分片醒来未必到点（也可能是配置刚被改）⇒ 回到循环开头重算。
        if config::now_ms() < wake {
            continue;
        }
        // 待办到点：先消费掉再执行，执行失败也不会变成每小时重试的滚雪球。
        // 待办是区域级补跑（Qoder 10:00 新实例），此时按全量执行。
        if pending == Some(wake) {
            clear_pending_retry(task);
            let _ = run_scheduled_task(task).await;
            continue;
        }
        match due_accounts {
            Some(due) => {
                let only: HashSet<String> = due.into_iter().collect();
                let _ = run_scheduled_task_filtered(task, Some(&only)).await;
            }
            None => {
                let _ = run_scheduled_task(task).await;
            }
        }
    }
}

/// 启动补跑：进程刚起来时先跑一轮「今天该做但还没做」的事，
/// 避免「排程定在 10 点、但应用 11 点才打开」导致当天整天不跑。
///
/// 每类是否补跑**受它自己的排程开关约束**：关掉的任务一次都不跑。
pub async fn run_startup_maintenance() {
    if let Err(error) = config::compact_checkin_logs() {
        eprintln!("[签到] 历史日志整理失败: {error}");
    }
    // 回收站清扫：**复用本入口**（`TaskKind::StartupMaintenance`），不新增调度器。
    //
    // 回收站条目带 30 天 `expires_at`，另有 200 条上限；两者都需要一个「低频、每进程至少跑一次」
    // 的时机来落地。启动补跑正好满足：它天然在进程起来时执行一次，且不依赖任何排程开关
    // （软删除的过期清理不该被用户的「签到/旅行」开关影响）。
    //
    // WorkBuddy 与 Trae 是**两套互不相通**的账号库与回收站，各自清扫，互不吞噬计数。
    let wb_swept = super::account::sweep_all_trash();
    let trae_swept = super::trae::account::sweep_all_trash();
    if wb_swept + trae_swept > 0 {
        eprintln!("[回收站] 启动清扫过期条目: WorkBuddy {wb_swept} / Trae {trae_swept}");
    }
    // ★ issue #270：历史「续期凭据已死」冷却记录的**一次性类型迁移**。
    //
    // 必须在这里、且在下面的 `startup_tasks` 之前：卡片、签到计划、刷新循环读的都是
    // 这张冷却表，迁移若晚于它们，这一轮仍会按旧类型（`SessionDead`）把账号当「会话
    // 已死」处理，或者被积分探测成功直接清掉（「假绿」）。
    //
    // 幂等：只改类型仍为 `SessionDead` 且原因文案是续期终态的记录，第二遍返回 0。
    let migrated = super::trae::credits::migrate_legacy_refresh_dead_cooldowns();
    if migrated > 0 {
        eprintln!("[Trae] 冷却记录类型迁移（SessionDead → RefreshDead）: {migrated} 条");
    }
    let cfg = schedule::load_schedule_config();
    for task in startup_tasks(&cfg) {
        let _ = run_scheduled_task(task).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 启动补跑必须**逐类**受自己的排程开关约束。
    ///
    /// 可证伪性：若把 `startup_tasks` 的开关过滤去掉（回到「无条件补跑」的旧行为），
    /// 第三条断言（全关 → 空）会红；若改成「任一开关关闭就全部不补跑」，
    /// 「关 travel 不影响另外两类」与「关 keepalive 不能带走 Trae 签到」两条会红。
    #[test]
    fn startup_tasks_are_gated_per_task_by_its_own_switch() {
        let cfg = schedule::default_schedule();
        // ⚠️ 三条签到（WorkBuddy / Trae / Qoder）**默认全部关闭**（issue #398 统一为
        // opt-in：它们会对用户没授权过的外部服务发请求），因此默认状态下都不在补跑清单里。
        // 这条同时钉住了「默认不替用户做他没授权的事」。
        // ⚠️ 反之 Trae JWT 续期与 Qoder 保活**默认开启**（`refresh_token` 的唯一用途就是
        // 续期，是用户走网页登录时明确交出来的）⇒ 它们必须在默认清单里，否则「自动续期」
        // 又只剩小时表那两次机会（应用没开就整天不续）。
        assert_eq!(
            startup_tasks(&cfg),
            vec![
                ScheduleTask::TraeJwtRefresh,
                ScheduleTask::Travel,
                ScheduleTask::Keepalive,
                ScheduleTask::QoderKeepalive,
            ],
            "默认状态下（三条签到默认关闭、两条保活/续期默认开启）启动补跑应恰好是这四类"
        );

        // 打开 WorkBuddy 签到后它必须进入补跑清单（#398 起 WorkBuddy 签到也默认关）。
        let mut with_checkin = cfg.clone();
        with_checkin.checkin_enabled = true;
        assert_eq!(
            startup_tasks(&with_checkin),
            vec![
                ScheduleTask::Checkin,
                ScheduleTask::TraeJwtRefresh,
                ScheduleTask::Travel,
                ScheduleTask::Keepalive,
                ScheduleTask::QoderKeepalive,
            ],
            "WorkBuddy 签到开启后必须进入启动补跑"
        );

        // 打开 Trae 签到后它**必须**进入补跑清单，否则「排程定在 9 点、10 点才开应用」
        // 会让这个开关一整天都不生效。
        let mut with_trae = cfg.clone();
        with_trae.trae_checkin_enabled = true;
        assert_eq!(
            startup_tasks(&with_trae),
            vec![
                ScheduleTask::TraeCheckin,
                ScheduleTask::TraeJwtRefresh,
                ScheduleTask::Travel,
                ScheduleTask::Keepalive,
                ScheduleTask::QoderKeepalive,
            ],
            "Trae 签到开启后必须进入启动补跑"
        );

        // Qoder 签到同判据：默认不在清单里，打开后必须在。
        let mut with_qoder = cfg.clone();
        with_qoder.qoder_checkin_enabled = true;
        assert_eq!(
            startup_tasks(&with_qoder),
            vec![
                ScheduleTask::TraeJwtRefresh,
                ScheduleTask::Travel,
                ScheduleTask::Keepalive,
                ScheduleTask::QoderCheckin,
                ScheduleTask::QoderKeepalive,
            ],
            "Qoder 签到开启后必须进入启动补跑"
        );

        // 关掉 JWT 续期 ⇒ 它**必须**从补跑清单消失（否则开关形同虚设）。
        let mut no_jwt = cfg.clone();
        no_jwt.trae_jwt_refresh_enabled = false;
        assert_eq!(
            startup_tasks(&no_jwt),
            vec![
                ScheduleTask::Travel,
                ScheduleTask::Keepalive,
                ScheduleTask::QoderKeepalive,
            ],
            "关掉 Trae JWT 续期后它不得再补跑（逐类 gating）"
        );

        let mut all_off = cfg.clone();
        all_off.checkin_enabled = false;
        all_off.travel_enabled = false;
        all_off.keepalive_enabled = false;
        all_off.trae_jwt_refresh_enabled = false;
        all_off.qoder_keepalive_enabled = false;
        assert!(
            startup_tasks(&all_off).is_empty(),
            "全关时启动补跑必须为空（否则开关形同虚设）"
        );

        let mut travel_off = cfg.clone();
        travel_off.travel_enabled = false;
        assert_eq!(
            startup_tasks(&travel_off),
            vec![
                ScheduleTask::TraeJwtRefresh,
                ScheduleTask::Keepalive,
                ScheduleTask::QoderKeepalive,
            ],
            "gating 必须是逐类的：关 travel 不影响另外几类"
        );

        // 逐类 gating 的第二个探针：一条线关闭时**不能**把另一条线一起带走。
        let mut trae_on_keepalive_off = cfg.clone();
        trae_on_keepalive_off.trae_checkin_enabled = true;
        trae_on_keepalive_off.keepalive_enabled = false;
        assert_eq!(
            startup_tasks(&trae_on_keepalive_off),
            vec![
                ScheduleTask::TraeCheckin,
                ScheduleTask::TraeJwtRefresh,
                ScheduleTask::Travel,
                ScheduleTask::QoderKeepalive,
            ],
            "关 keepalive 不能带走 Trae 签到 / Trae JWT 续期"
        );

        // 活跃上报 / 夜猫子**不在**启动补跑里（交给排程小时表）。
        let only_others = schedule::ScheduleConfig {
            checkin_enabled: false,
            travel_enabled: false,
            keepalive_enabled: false,
            trae_jwt_refresh_enabled: false,
            qoder_keepalive_enabled: false,
            ..cfg.clone()
        };
        assert!(startup_tasks(&only_others).is_empty());
    }

    /// 启动补跑的集合必须**恰好**是这七类；新增进来必须有意为之。
    ///
    /// Trae 签到是 2026-09-22 有意加进来的第四类，Trae JWT 续期是 2026-10-14 有意加进来的
    /// 第五类，Qoder 签到 / 保活是 2026-10-19 有意加进来的第六、七类（理由见
    /// [`STARTUP_TASKS`] 的文档），都不是顺手带上的 ——
    /// 这条断言的作用就是让下次有人想加第八类时被迫说明理由。
    #[test]
    fn startup_task_set_is_exactly_the_intended_families() {
        let labels: Vec<&str> = STARTUP_TASKS.iter().map(|t| t.as_str()).collect();
        assert_eq!(
            labels,
            vec![
                "checkin",
                "trae_checkin",
                "trae_jwt_refresh",
                "travel",
                "keepalive",
                "qoder_checkin",
                "qoder_keepalive"
            ]
        );
    }

    fn sample_times() -> Vec<schedule::TimeOfDay> {
        vec![
            schedule::TimeOfDay::from_hm(9, 0).unwrap(),
            schedule::TimeOfDay::from_hm(15, 30).unwrap(),
        ]
    }

    fn local_midnight_ms() -> i64 {
        use chrono::TimeZone;
        let today = chrono::Local::now().date_naive();
        chrono::Local
            .from_local_datetime(&today.and_hms_opt(0, 0, 0).unwrap())
            .single()
            .expect("本地午夜应唯一")
            .timestamp_millis()
    }

    /// issue #308 验收 §4.4：
    /// - 同任务同日不同账号的触发时刻互不相同（不再同分钟连发）；
    /// - 同一账号重复计算恒定；
    /// - 偏移都落在 `[-jitter, +jitter]` 分钟内且 `at > now`；
    /// - `jitter == 0` 时与旧实现逐毫秒一致；
    /// - 取最小唤醒只带出**该时刻到点**的账号集合。
    #[test]
    fn per_account_jitter_gives_each_account_its_own_stable_offset() {
        let now = local_midnight_ms();
        let times = sample_times();
        let jitter = 30u32;
        let base = schedule::next_fire(&times, now).expect("存在今天 09:00 的触发点");
        let ids: Vec<String> = ["acct-a", "acct-b", "acct-c", "acct-d", "acct-e", "acct-f"]
            .iter()
            .map(|id| id.to_string())
            .collect();

        let mut fires = Vec::new();
        for id in &ids {
            let salt = format!("{}|{}", ScheduleTask::Checkin.as_str(), id);
            let first = schedule::next_fire_with_jitter(&times, jitter, &salt, now).unwrap();
            let second = schedule::next_fire_with_jitter(&times, jitter, &salt, now).unwrap();
            assert_eq!(first, second, "同一账号同一天的结果必须恒定");
            assert!(first > now, "at 必须严格大于 now");
            let offset_ms = first - base;
            assert!(
                (-(i64::from(jitter) * 60_000)..=(i64::from(jitter) * 60_000)).contains(&offset_ms),
                "偏移 {offset_ms} 毫秒超出 ±{jitter} 分钟"
            );
            fires.push(first);
        }
        let unique: HashSet<i64> = fires.iter().copied().collect();
        assert!(
            unique.len() > 1,
            "不同账号必须拿到不同的偏移（实际所有账号都落在同一时刻：{fires:?}）"
        );

        let (earliest, due) =
            next_fire_for_accounts(ScheduleTask::Checkin, &times, jitter, &ids, "", now)
                .expect("至少有一个账号的触发时刻");
        assert_eq!(earliest, *fires.iter().min().unwrap());
        for (id, at) in ids.iter().zip(fires.iter()) {
            assert_eq!(
                due.contains(id),
                *at == earliest,
                "到点集合只能包含触发时刻等于最小唤醒的账号（{id}）"
            );
        }
    }

    #[test]
    fn zero_jitter_keeps_legacy_task_level_fire_time() {
        let now = local_midnight_ms();
        let times = sample_times();
        let ids = vec!["acct-a".to_string(), "acct-b".to_string()];
        let legacy =
            schedule::next_fire_with_jitter(&times, 0, ScheduleTask::Checkin.as_str(), now)
                .unwrap();
        assert_eq!(legacy, schedule::next_fire(&times, now).unwrap());
        let (at, due) =
            next_fire_for_accounts(ScheduleTask::Checkin, &times, 0, &ids, "", now).unwrap();
        assert_eq!(at, legacy, "jitter=0 必须与旧任务级行为逐毫秒等价");
        // jitter=0 时所有账号偏移都是 0，会落在同一时刻；排程循环此时不会走账号过滤。
        assert_eq!(due.len(), ids.len());
    }

    /// 同一账号在不同设备上应得到不同偏移；同设备重复计算恒定。
    #[test]
    fn device_salt_separates_same_account_across_devices() {
        let now = crate::modules::cst::cst_ms(2026, 10, 17, 0, 0);
        let times = sample_times();
        let ids = vec!["acct-a".to_string()];
        let jitter = 30u32;
        let fire = |device: &str| {
            next_fire_for_accounts(ScheduleTask::Checkin, &times, jitter, &ids, device, now)
                .unwrap()
                .0
        };
        let a = fire("device-a");
        let b = fire("device-b");
        assert_eq!(a, fire("device-a"), "同一设备重复计算必须恒定");
        assert_ne!(a, b, "同一账号在不同设备上应得到不同偏移");
    }

    #[test]
    fn schedule_account_id_prefers_id_then_uid_and_ignores_display_name() {
        let with_id = json!({"id": "acc-1", "uid": "u-1", "email": "a@example.com"});
        assert_eq!(
            super::super::account::schedule_account_id(&with_id).as_deref(),
            Some("acc-1")
        );
        let uid_only = json!({"uid": "u-2", "email": "b@example.com"});
        assert_eq!(
            super::super::account::schedule_account_id(&uid_only).as_deref(),
            Some("u-2")
        );
        let display_only = json!({"email": "c@example.com", "name": "C"});
        assert_eq!(
            super::super::account::schedule_account_id(&display_only),
            None
        );
        let only: HashSet<String> = ["acc-1".to_string()].into_iter().collect();
        assert!(super::super::account::included_in_schedule_filter(
            &with_id,
            Some(&only)
        ));
        assert!(!super::super::account::included_in_schedule_filter(
            &uid_only,
            Some(&only)
        ));
        assert!(super::super::account::included_in_schedule_filter(
            &uid_only, None
        ));
    }
}
