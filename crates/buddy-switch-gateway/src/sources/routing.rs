//! 多 Key 池 / 上游账号池共用的**路由策略**（对齐 magpie `internal/provider/routing.go`）。
//!
//! 支持：`order` 顺序、`rotate` 轮询、`usage` 最久未用/最少使用、`pace` 按额度重置节奏、
//! `weight` 权重轮转、`fast` 最近响应最快、`drain` 用尽再换、`pace-drain` 按 pace 选中后粘住、
//! `cheap` 最便宜（同一供应商/来源价格一致时退化为顺序）。`free` / `expiring` /
//! `free-cheap` / `fit` 为组级策略，在单个供应商/账号池内无区分维度，按 `order` 兜底。
//!
//! 未配置（`None` / 空 / `smart`）时调用方沿用原有默认选号逻辑，保持旧配置向后兼容。

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};

use buddy_switch_core::modules::routing_registry;

/// 支持的路由策略（`smart` / 空 = 沿用默认）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoutingStrategy {
    Order,
    Rotate,
    Usage,
    Pace,
    Weight,
    Fast,
    Cheapest,
    Drain,
    PaceDrain,
    FreeFirst,
    FreeExpiring,
    FreeCheapest,
    SmallFirst,
}

/// 可配置内置策略名（文档 / 校验共用）。
///
/// 内置规范名 / 别名 / 保留名 / 自定义策略注册表统一由 core `routing_registry` 持有，
/// 这里保留既有公开常量与函数签名做委托，避免选号 / 管理面调用点改动。
pub use routing_registry::SUPPORTED_BASE_STRATEGIES as SUPPORTED_ROUTINGS;
pub use routing_registry::RESERVED_NAMES as RESERVED_CUSTOM_NAMES;

/// 校验自定义策略名：`[a-z0-9][a-z0-9-]{0,31}`，且不得占用内置 / 保留名。
///
/// 口径与 core `providers.rs` / 前端正则一致；委托 core 共享注册表。
pub fn validate_custom_name(name: &str) -> Result<(), String> {
    routing_registry::validate_custom_name(name)
}

/// 注册一个自定义策略：把 `name` 映射到一个内置基础策略 `base`（别名归一为规范名）。
pub fn register_custom_strategy(name: &str, base: &str) -> Result<(), String> {
    routing_registry::register_custom_strategy(name, base)
}

/// 批量同步配置文件中的自定义策略映射（加载 / 保存后调用）。
///
/// 非法名或基础策略非内置的条目直接忽略，不污染注册表。
pub fn sync_custom_strategies(map: &BTreeMap<String, String>) {
    routing_registry::sync_custom_strategies(map);
}

/// 列出已注册自定义策略（`(name, base)`，按名字排序）。
pub fn list_custom_strategies() -> Vec<(String, String)> {
    routing_registry::list_custom_strategies()
}

/// 移除一条自定义策略；存在并移除返回 `true`。引用检查属于配置层（state / config）。
pub fn remove_custom_strategy(name: &str) -> bool {
    routing_registry::remove_custom_strategy(name)
}

/// 清空自定义策略注册表（测试隔离 / 配置变更）。
pub fn clear_custom_registry() {
    routing_registry::clear_custom_registry();
}

/// 解析自定义策略名到内置基础策略名；未注册返回 `None`。
pub fn resolve_custom_base(name: &str) -> Option<String> {
    routing_registry::resolve_custom_base(name)
}

impl RoutingStrategy {
    /// 解析配置值；空 / `smart` / `default` / 未知值返回 `None`（调用方用默认策略）。
    ///
    /// 已注册的自定义策略名映射到其基础内置策略；未注册的名字仍回落默认，不报错。
    pub fn parse(raw: Option<&str>) -> Option<Self> {
        let value = raw?.trim().to_ascii_lowercase();
        let builtin = match value.as_str() {
            "order" => Some(Self::Order),
            "rotate" | "round-robin" | "rr" => Some(Self::Rotate),
            "usage" | "least-used" | "lru" => Some(Self::Usage),
            "pace" => Some(Self::Pace),
            "weight" | "weighted" => Some(Self::Weight),
            "fast" | "fastest" | "latency" => Some(Self::Fast),
            "cheap" | "cheapest" => Some(Self::Cheapest),
            "drain" => Some(Self::Drain),
            "pace-drain" | "pacedrain" => Some(Self::PaceDrain),
            "free" | "free-first" => Some(Self::FreeFirst),
            "expiring" | "free-expiring" => Some(Self::FreeExpiring),
            "free-cheap" | "freecheap" => Some(Self::FreeCheapest),
            "fit" | "small-first" => Some(Self::SmallFirst),
            _ => None,
        };
        if builtin.is_some() {
            return builtin;
        }
        // 自定义策略：解析注册表中的基础策略名；未注册 / 基础策略非法 → 回落默认（None）。
        let base = resolve_custom_base(&value)?;
        Self::parse(Some(&base))
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Order => "order",
            Self::Rotate => "rotate",
            Self::Usage => "usage",
            Self::Pace => "pace",
            Self::Weight => "weight",
            Self::Fast => "fast",
            Self::Cheapest => "cheap",
            Self::Drain => "drain",
            Self::PaceDrain => "pace-drain",
            Self::FreeFirst => "free",
            Self::FreeExpiring => "expiring",
            Self::FreeCheapest => "free-cheap",
            Self::SmallFirst => "fit",
        }
    }
}

/// 单个候选的路由评分输入。
#[derive(Debug, Clone)]
pub struct RankItem {
    pub id: String,
    pub weight: u32,
    /// 额度节奏分：每单位时间剩余额度比例（越高越优先）。
    pub pace: f64,
    /// 已使用次数（`usage` 策略越低越优先）。
    pub used: u64,
    /// 最近成功响应耗时（毫秒 EWMA；`fast` 策略越低越优先）。
    pub latency_ms: Option<f64>,
    /// 在原始配置 / 账号列表中的顺序（并列时稳定）。
    pub index: usize,
}

#[derive(Default)]
struct RuntimeState {
    drain: HashMap<String, String>,
    uses: HashMap<String, u64>,
    latency: HashMap<String, f64>,
}

static ROUTING_STATE: OnceLock<Mutex<RuntimeState>> = OnceLock::new();

fn state() -> &'static Mutex<RuntimeState> {
    ROUTING_STATE.get_or_init(|| Mutex::new(RuntimeState::default()))
}

fn member_key(namespace: &str, id: &str) -> String {
    format!("{namespace}|{id}")
}

/// 记录一次候选被选中 / 尝试，供 `usage` 策略排序。
pub fn record_use(namespace: &str, id: &str) {
    if let Ok(mut guard) = state().lock() {
        *guard.uses.entry(member_key(namespace, id)).or_insert(0) += 1;
    }
}

/// 某候选的累计使用次数（未使用 = 0）。
pub fn usage(namespace: &str, id: &str) -> u64 {
    state()
        .lock()
        .ok()
        .and_then(|guard| guard.uses.get(&member_key(namespace, id)).copied())
        .unwrap_or(0)
}

/// 记录一次成功响应的耗时（毫秒），以 EWMA（α=0.3）平滑供 `fast` 策略排序。
pub fn record_latency(namespace: &str, id: &str, elapsed_ms: i64) {
    let sample = elapsed_ms.max(0) as f64;
    if let Ok(mut guard) = state().lock() {
        let entry = guard.latency.entry(member_key(namespace, id)).or_insert(sample);
        *entry = *entry * 0.7 + sample * 0.3;
    }
}

/// 某候选的最近成功耗时（毫秒）；无样本为 `None`。
pub fn latency_ms(namespace: &str, id: &str) -> Option<f64> {
    state()
        .lock()
        .ok()
        .and_then(|guard| guard.latency.get(&member_key(namespace, id)).copied())
}

/// `drain` / `pace-drain` 当前粘住的候选。
pub fn drain_current(namespace: &str) -> Option<String> {
    state().lock().ok().and_then(|guard| guard.drain.get(namespace).cloned())
}

/// 设置当前粘住的候选。
pub fn set_drain(namespace: &str, id: &str) {
    if let Ok(mut guard) = state().lock() {
        guard.drain.insert(namespace.to_string(), id.to_string());
    }
}

/// 被粘住的候选失败 / 不可用时解除粘住，让下一次重新选择。
pub fn forget_drain(namespace: &str, id: &str) {
    if let Ok(mut guard) = state().lock() {
        if guard.drain.get(namespace).is_some_and(|current| current == id) {
            guard.drain.remove(namespace);
        }
    }
}

/// 清空运行态（测试 / 配置变更）。
pub fn clear_runtime_state() {
    if let Ok(mut guard) = state().lock() {
        guard.drain.clear();
        guard.uses.clear();
        guard.latency.clear();
    }
}

/// 额度节奏分（对齐 magpie `Allowance.Pace` 的核心口径）：
/// 剩余比例 × 100 / 距下次重置的小时数（下限 1 小时）；未知重置时间按一周 168h；
/// 重置时间已到（续期）按已用 0、1 小时窗口计；无额度窗口的成员按
/// 「整周未用」的 FreshPace = 100 / 168。
pub fn pace_score(
    quota_limit: Option<f64>,
    quota_used: Option<f64>,
    quota_reset_at: Option<i64>,
    now_ms: i64,
) -> f64 {
    const WEEK_HOURS: f64 = 7.0 * 24.0;
    match quota_limit.filter(|limit| *limit > 0.0) {
        Some(limit) => {
            let renewed = quota_reset_at.is_some_and(|reset| reset <= now_ms);
            let used = if renewed { 0.0 } else { quota_used.unwrap_or(0.0) };
            let left = ((limit - used) / limit).clamp(0.0, 1.0);
            let hours = match quota_reset_at {
                Some(reset) if reset > now_ms => (reset - now_ms) as f64 / 3_600_000.0,
                // 已到 / 已过续期点：视为刚进入新窗口，按最小 1 小时窗口给出满额 pace。
                Some(_) => 1.0,
                None => WEEK_HOURS,
            }
            .max(1.0);
            left * 100.0 / hours
        }
        None => 100.0 / WEEK_HOURS,
    }
}

/// 纯排序：按策略把候选排成有序 id 列表。调用方负责先过滤停用 / 冷却 / 过期 / 额度耗尽。
pub fn order_items(strategy: RoutingStrategy, namespace: &str, items: Vec<RankItem>, now_ms: i64) -> Vec<String> {
    if items.is_empty() {
        return Vec::new();
    }
    let mut items = items;
    items.sort_by_key(|item| item.index);
    match strategy {
        RoutingStrategy::Order
        | RoutingStrategy::Cheapest
        | RoutingStrategy::FreeFirst
        | RoutingStrategy::FreeExpiring
        | RoutingStrategy::FreeCheapest
        | RoutingStrategy::SmallFirst => items.into_iter().map(|item| item.id).collect(),
        RoutingStrategy::Rotate => {
            let len = items.len();
            let offset = ((now_ms / 1000).rem_euclid(len as i64)) as usize;
            items
                .into_iter()
                .cycle()
                .skip(offset)
                .take(len)
                .map(|item| item.id)
                .collect()
        }
        RoutingStrategy::Usage => {
            items.sort_by(|a, b| a.used.cmp(&b.used).then_with(|| a.index.cmp(&b.index)));
            items.into_iter().map(|item| item.id).collect()
        }
        RoutingStrategy::Pace => {
            items.sort_by(|a, b| {
                b.pace
                    .partial_cmp(&a.pace)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.index.cmp(&b.index))
            });
            items.into_iter().map(|item| item.id).collect()
        }
        RoutingStrategy::Weight => weighted_rotation(items, now_ms),
        RoutingStrategy::Fast => {
            items.sort_by(|a, b| {
                let a_lat = a.latency_ms.unwrap_or(f64::INFINITY);
                let b_lat = b.latency_ms.unwrap_or(f64::INFINITY);
                a_lat
                    .partial_cmp(&b_lat)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.index.cmp(&b.index))
            });
            items.into_iter().map(|item| item.id).collect()
        }
        RoutingStrategy::Drain => {
            let current = drain_current(namespace);
            let mut ids: Vec<String> = items.iter().map(|item| item.id.clone()).collect();
            if let Some(current) = current {
                if let Some(pos) = ids.iter().position(|id| id == &current) {
                    ids.remove(pos);
                    ids.insert(0, current);
                    return ids;
                }
            }
            if let Some(first) = ids.first().cloned() {
                set_drain(namespace, &first);
            }
            ids
        }
        RoutingStrategy::PaceDrain => {
            let current = drain_current(namespace);
            let mut ids: Vec<String> = items.iter().map(|item| item.id.clone()).collect();
            if let Some(current) = current {
                if let Some(pos) = ids.iter().position(|id| id == &current) {
                    ids.remove(pos);
                    ids.insert(0, current);
                    return ids;
                }
            }
            items.sort_by(|a, b| {
                b.pace
                    .partial_cmp(&a.pace)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.index.cmp(&b.index))
            });
            let ids: Vec<String> = items.into_iter().map(|item| item.id).collect();
            if let Some(first) = ids.first().cloned() {
                set_drain(namespace, &first);
            }
            ids
        }
    }
}

/// 权重平滑轮转：按权重展开后以秒级时间片取起点，去重保序（重 key 获得更多首选）。
fn weighted_rotation(items: Vec<RankItem>, now_ms: i64) -> Vec<String> {
    let mut weighted: Vec<String> = Vec::new();
    for item in &items {
        for _ in 0..item.weight.clamp(1, 100) {
            weighted.push(item.id.clone());
        }
    }
    let len = weighted.len();
    if len == 0 {
        return Vec::new();
    }
    let offset = ((now_ms / 1000).rem_euclid(len as i64)) as usize;
    let mut ordered: Vec<String> = Vec::with_capacity(items.len());
    for step in 0..len {
        let id = &weighted[(offset + step) % len];
        if !ordered.contains(id) {
            ordered.push(id.clone());
        }
    }
    // 权重为 0 / 被展开遗漏的候选按原顺序补尾，保证不丢候选。
    for item in items {
        if !ordered.contains(&item.id) {
            ordered.push(item.id);
        }
    }
    ordered
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, index: usize) -> RankItem {
        RankItem { id: id.to_string(), weight: 1, pace: 1.0, used: 0, latency_ms: None, index }
    }

    #[test]
    fn parse_strategy_aliases_and_unknown_defaults_none() {
        assert_eq!(RoutingStrategy::parse(Some("order")), Some(RoutingStrategy::Order));
        assert_eq!(RoutingStrategy::parse(Some(" ROUND-robin ")), Some(RoutingStrategy::Rotate));
        assert_eq!(RoutingStrategy::parse(Some("cheapest")), Some(RoutingStrategy::Cheapest));
        assert_eq!(RoutingStrategy::parse(Some("pace-drain")), Some(RoutingStrategy::PaceDrain));
        assert_eq!(RoutingStrategy::parse(Some("smart")), None);
        assert_eq!(RoutingStrategy::parse(Some("")), None);
        assert_eq!(RoutingStrategy::parse(Some("unknown")), None);
    }

    #[test]
    fn custom_strategy_maps_to_base_strategy_and_isolated_by_clear() {
        clear_custom_registry();
        assert!(resolve_custom_base("pool-a").is_none());

        register_custom_strategy("pool-a", "weight").expect("注册自定义策略");
        assert_eq!(resolve_custom_base("pool-a").as_deref(), Some("weight"));
        // 自定义名解析到基础策略 Weight。
        assert_eq!(RoutingStrategy::parse(Some("pool-a")), Some(RoutingStrategy::Weight));
        // 未注册的名字回落默认，不报错。
        assert_eq!(RoutingStrategy::parse(Some("not-registered")), None);

        // 非法基础策略 / 保留名拒绝注册。
        assert!(register_custom_strategy("smart", "weight").is_err());
        assert!(register_custom_strategy("pool-b", "not-builtin").is_err());

        clear_custom_registry();
        assert_eq!(RoutingStrategy::parse(Some("pool-a")), None);
    }

    #[test]
    fn custom_name_validation_rejects_invalid_and_reserved() {
        assert!(validate_custom_name("fast-pool-a").is_ok());
        assert!(validate_custom_name("-bad").is_err());
        assert!(validate_custom_name("UPPER").is_err());
        assert!(validate_custom_name("").is_err());
        assert!(validate_custom_name("smart").is_err());
        assert!(validate_custom_name("order").is_err());
        assert!(validate_custom_name("a".repeat(33).as_str()).is_err());
        clear_custom_registry();
    }

    #[test]
    fn sync_custom_strategies_keeps_only_valid_entries() {
        clear_custom_registry();
        let mut map = BTreeMap::new();
        map.insert("pool-a".to_string(), "weight".to_string());
        map.insert("bad_name".to_string(), "fast".to_string());
        map.insert("pool-c".to_string(), "not-builtin".to_string());
        sync_custom_strategies(&map);
        let listed = list_custom_strategies();
        assert_eq!(listed, vec![("pool-a".to_string(), "weight".to_string())]);
        clear_custom_registry();
    }

    #[test]
    fn order_rotate_usage_fast_and_weight_are_deterministic() {
        let ns = "test:strategies";
        let mut items = vec![item("a", 0), item("b", 1), item("c", 2)];
        items[0].used = 5;
        items[1].used = 1;
        items[2].used = 3;
        items[0].latency_ms = Some(300.0);
        items[1].latency_ms = Some(100.0);
        assert_eq!(order_items(RoutingStrategy::Order, ns, items.clone(), 0), vec!["a", "b", "c"]);
        assert_eq!(order_items(RoutingStrategy::Usage, ns, items.clone(), 0), vec!["b", "c", "a"]);
        assert_eq!(order_items(RoutingStrategy::Fast, ns, items.clone(), 0), vec!["b", "a", "c"]);
        // now = 1000ms -> 1s -> offset 1
        assert_eq!(order_items(RoutingStrategy::Rotate, ns, items.clone(), 1_000), vec!["b", "c", "a"]);
        let mut weighted = vec![item("heavy", 0), item("light", 1)];
        weighted[0].weight = 3;
        let mut heavy_first = 0;
        for second in 0..4 {
            if order_items(RoutingStrategy::Weight, ns, weighted.clone(), second * 1000).first().map(String::as_str)
                == Some("heavy")
            {
                heavy_first += 1;
            }
        }
        assert_eq!(heavy_first, 3);
    }

    #[test]
    fn drain_sticks_until_forgotten_and_pace_ranks_remaining() {
        clear_runtime_state();
        let ns = "test:drain";
        let items = vec![item("a", 0), item("b", 1)];
        let first = order_items(RoutingStrategy::Drain, ns, items.clone(), 0);
        assert_eq!(first, vec!["a", "b"]);
        assert_eq!(drain_current(ns).as_deref(), Some("a"));
        // 即便列表顺序变化，仍粘住 a。
        let reordered = vec![item("b", 0), item("a", 1)];
        assert_eq!(order_items(RoutingStrategy::Drain, ns, reordered, 0), vec!["a", "b"]);
        forget_drain(ns, "a");
        assert_eq!(order_items(RoutingStrategy::Drain, ns, items, 0).first().map(String::as_str), Some("a"));

        let now = 1_000_000;
        let mut paced = vec![item("high", 0), item("low", 1)];
        paced[0].pace = pace_score(Some(100.0), Some(0.0), Some(now + 3_600_000), now); // 100/h
        paced[1].pace = pace_score(Some(100.0), Some(90.0), Some(now + 3_600_000), now); // 10/h
        assert_eq!(order_items(RoutingStrategy::Pace, "test:pace", paced, now), vec!["high", "low"]);
        clear_runtime_state();
    }

    #[test]
    fn pace_score_handles_renewal_unknown_window_and_no_quota() {
        let now = 10_000_000;
        // 1h 后重置、剩余 50% => 50/h
        assert!((pace_score(Some(100.0), Some(50.0), Some(now + 3_600_000), now) - 50.0).abs() < 1e-6);
        // 已到重置时间 => 已用按 0，按 1h 窗口 = 100/h
        assert!((pace_score(Some(100.0), Some(90.0), Some(now - 1), now) - 100.0).abs() < 1e-6);
        // 无额度窗口 => FreshPace = 100/168
        assert!((pace_score(None, None, None, now) - 100.0 / 168.0).abs() < 1e-6);
    }
}
