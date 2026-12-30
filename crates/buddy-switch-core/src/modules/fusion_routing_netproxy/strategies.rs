//! MG-06-01 · 13 个非 Smart 策略的真实执行语义（移植上游 magpie `internal/routes/`）。
//!
//! 上游固定 SHA `1161d7fa77716470b9113980abd2404f0cfa0b2b`：
//! - 策略名常量：`internal/provider/routing.go:27-79`（`order`/`rotate`/`usage`/`pace`/
//!   `weight`/`free`/`fast`/`cheap`/`drain`/`pace-drain`/`expiring`/`free-cheap`/`fit`）。
//! - 策略实现：`internal/routes/strategies.go`（Ordered/Rotate/LeastUsed/Pace/Weighted/
//!   FreeFirst/FreeExpiring/FreeCheapest/Cheapest/SmallFirst）、`internal/routes/round.go`
//!   （NGINX 平滑加权 SWRR）、`internal/routes/fastest.go`（Fastest）。
//! - 阈值常量：`strategies.go:19-26`（`LowShare=90`、`lapsingMin=0.1`）、
//!   `internal/provider/codex_switch.go:185`（`SpentShare=98`）、
//!   `fastest.go:62-71`（`RefTokens=200`、`ProbeEvery=5`、`alike=1.1`）。
//!
//! 本层只做**纯选择**：给定候选集与上下文，返回候选下标；跨请求状态（轮询游标、
//! SWRR 当前权重、探测轮次、drain 粘席位）保存在 [`StrategySelector`] 内。
//! 未知策略名返回 [`StrategyError::UnknownStrategy`]，绝不默认瞎挑。

use std::collections::BTreeMap;
use std::str::FromStr;

/// 用量占比下界：达到即归入「宽裕」之外的低水位档（上游 `LowShare=90`，strategies.go:19）。
pub const LOW_SHARE: f64 = 90.0;
/// 用量占比：达到即视为「几乎用尽」档（上游 `SpentShare=98`，codex_switch.go:185）。
pub const SPENT_SHARE: f64 = 98.0;
/// `order`/`drain`/`pace-drain` 下判为用尽的占比（上游 `SpentShareOf` 对这三个返回 100）。
pub const SPENT_SHARE_ORDERED: f64 = 100.0;
/// 临期作废积分达到该值才在 usage 策略里优先越过其它宽裕席位（上游 `lapsingMin=0.1`，strategies.go:26）。
pub const USAGE_LAPSING_MIN: f64 = 0.1;
/// Fastest 评估短回复所用参考输出 token 数（上游 `RefTokens=200`，fastest.go:62）。
pub const REF_TOKENS: i64 = 200;
/// Fastest 每多少轮给一次未测量席位探测轮次（上游 `ProbeEvery=5`，fastest.go:67）。
pub const PROBE_EVERY: i32 = 5;
/// Fastest / Pace 同档带宽：最快者的 `alike` 倍以内视为同档（上游 `alike=1.1`，fastest.go:71）。
pub const ALIKE_RATIO: f64 = 1.1;
/// 价格视为相等的容差（上游 `sameCost`：1e-6 或 1e-6×max(a,b)，strategies.go:824-830）。
pub const SAME_COST_EPSILON: f64 = 1e-6;
/// 未知账号按整周余量计入 pace（上游 `FreshPace = 100/(7*24)`，routing.go:1106）。
pub const FRESH_PACE: f64 = 100.0 / (7.0 * 24.0);

/// 策略选择错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StrategyError {
    /// 未识别的策略名（非 13 个内置规范名 / 别名）。
    UnknownStrategy(String),
    /// 输入候选 / 上下文非法。
    InvalidInput(String),
}

impl std::fmt::Display for StrategyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StrategyError::UnknownStrategy(s) => write!(f, "未知策略: {s}"),
            StrategyError::InvalidInput(s) => write!(f, "策略输入非法: {s}"),
        }
    }
}

impl std::error::Error for StrategyError {}

/// 一个待选席位（上游 `routes.Seat` 的精简投影）。
///
/// 字段覆盖上游真实策略算法用到的维度；`meta` 留作额外扩展键值。JSON 反序列化时
/// 上游未填的额外维度走 `#[serde(default)]`，保持预览入口宽松。
#[derive(Debug, Clone, serde::Deserialize)]
pub struct StrategyCandidate {
    /// 席位稳定标识（对应上游 `Seat.Key`），SWRR / drain 粘席位按它记状态。
    pub id: String,
    /// 权重（上游 `Seat.Weight`；0/缺省按 1 计，平滑加权内部再按十分位换算）。
    #[serde(default)]
    pub weight: u32,
    /// 优先级（预留；上游内置策略不使用，仅作显式排序维度）。
    #[serde(default)]
    pub priority: i32,
    /// 在途请求数（预留观测维度）。
    #[serde(default)]
    pub active_requests: u64,
    /// 已用额度占比 0–100（上游 `Seat.Used`）。
    #[serde(default)]
    pub used_units: f64,
    /// 钱包余额余量（上游 `Seat.Left`）。
    #[serde(default)]
    pub remaining_ratio: f64,
    /// 窗口续期时刻（unix 毫秒，上游 `Seat.Soon` 取最早续期）。
    #[serde(default)]
    pub reset_unix: Option<i64>,
    /// 首 token 时延 ms（上游 `Seat.TTFT`）。
    #[serde(default)]
    pub latency_ms: Option<f64>,
    /// 单价（上游 `Seat.Cost`）。
    #[serde(default)]
    pub cost_per_unit: f64,
    /// 是否整体可用（调用方综合 resting/spent/健康态给出；`false` 直接不参选）。
    #[serde(default = "default_true")]
    pub healthy: bool,
    /// 临期作废积分占比（上游 `Seat.Lapsing`）。
    #[serde(default)]
    pub lapsing: f64,
    /// 积分临期时刻（unix 毫秒，上游 `Seat.Lapse`）。
    #[serde(default)]
    pub lapse_unix: Option<i64>,
    /// 该模型在此席位免费（上游 `Seat.Free`）。
    #[serde(default)]
    pub free: bool,
    /// 套餐本身为免费套餐（上游 `Seat.FreePlan`）。
    #[serde(default)]
    pub free_plan: bool,
    /// 输出速度 tokens/s（上游 `Seat.TPS`）。
    #[serde(default)]
    pub tps: f64,
    /// 本次上传增量耗时 ms（上游 `Seat.Upload`）。
    #[serde(default)]
    pub upload_ms: f64,
    /// 缓存读取单价（上游 `Seat.CacheCost`）。
    #[serde(default)]
    pub cache_cost: f64,
    /// 单价是否已知（上游 `Seat.Priced`）。
    #[serde(default)]
    pub priced: bool,
    /// 上下文窗口（上游 `Seat.Window`，0 表示未知）。
    #[serde(default)]
    pub window: i32,
    /// 近期已发送量（衰减后，上游 `Seat.Tokens`）。
    #[serde(default)]
    pub tokens: f64,
    /// 因故障休息中（上游 `Seat.Resting`）。
    #[serde(default)]
    pub resting: bool,
    /// 因额度 / 积分耗尽休息（上游 `Seat.Spent`）。
    #[serde(default)]
    pub spent: bool,
    /// 学习型账号：应答中才告知余量（上游 `Seat.Learns`）。
    #[serde(default)]
    pub learns: bool,
    /// 耗尽后仍可用积分（上游 `Seat.Credits`）。
    #[serde(default)]
    pub credits: bool,
    /// 用户设定优先花积分（上游 `Seat.First`）。
    #[serde(default)]
    pub first: bool,
    /// 试用积分席位（上游 `Seat.Trial`）。
    #[serde(default)]
    pub trial: bool,
    /// 供应商设定优先使用（上游 `Seat.Lead`）。
    #[serde(default)]
    pub lead: bool,
    /// 仅周预算低水位（上游 `Seat.WeekLow`）。
    #[serde(default)]
    pub week_low: bool,
    /// 钱包归属（供应商/单位，上游 `Seat.LeftIn`）。
    #[serde(default)]
    pub left_in: String,
    /// 每小时剩余配额（上游 `Seat.Pace`；0 按 [`FRESH_PACE`] 计）。
    #[serde(default)]
    pub pace: f64,
    /// 应答无时延可测（上游 `Seat.Untimed`）。
    #[serde(default)]
    pub untimed: bool,
    /// 扩展键值。
    #[serde(default)]
    pub meta: BTreeMap<String, String>,
}

/// 策略选择上下文。
#[derive(Debug, Clone, Default)]
pub struct StrategyContext {
    /// 当前时刻（unix 毫秒）。
    pub now_unix_ms: i64,
    /// 窗口长度（unix 毫秒，预留）。
    pub window_unix_ms: Option<i64>,
    /// 策略名（调用方回传，便于日志 / 调试）。
    pub strategy_name: Option<String>,
    /// 策略参数（预留旋钮，如带宽比例等）。
    pub params: BTreeMap<String, f64>,
}

/// 内置策略枚举（13 个非 Smart 变体，与上游 `routes.Builtin` 一一对应）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrategyKind {
    Order,
    Rotate,
    Usage,
    Pace,
    Weight,
    Free,
    Fast,
    Cheap,
    Drain,
    PaceDrain,
    Expiring,
    FreeCheap,
    Fit,
}

impl StrategyKind {
    /// 上游规范名（`provider/routing.go:27-79`）。
    pub const fn as_str(&self) -> &'static str {
        match self {
            StrategyKind::Order => "order",
            StrategyKind::Rotate => "rotate",
            StrategyKind::Usage => "usage",
            StrategyKind::Pace => "pace",
            StrategyKind::Weight => "weight",
            StrategyKind::Free => "free",
            StrategyKind::Fast => "fast",
            StrategyKind::Cheap => "cheap",
            StrategyKind::Drain => "drain",
            StrategyKind::PaceDrain => "pace-drain",
            StrategyKind::Expiring => "expiring",
            StrategyKind::FreeCheap => "free-cheap",
            StrategyKind::Fit => "fit",
        }
    }

    /// 全部 13 个规范名（顺序与上游 `Builtin` 注册表一致）。
    pub const ALL: [StrategyKind; 13] = [
        StrategyKind::Order,
        StrategyKind::Rotate,
        StrategyKind::Usage,
        StrategyKind::Pace,
        StrategyKind::Weight,
        StrategyKind::Free,
        StrategyKind::Fast,
        StrategyKind::Cheap,
        StrategyKind::Drain,
        StrategyKind::PaceDrain,
        StrategyKind::Expiring,
        StrategyKind::FreeCheap,
        StrategyKind::Fit,
    ];

    /// 解析规范名或别名；未知返回 [`StrategyError::UnknownStrategy`]。
    pub fn parse(name: &str) -> Result<StrategyKind, StrategyError> {
        let n = name.trim().to_ascii_lowercase();
        let by_alias: &[(&str, StrategyKind)] = &[
            ("round-robin", StrategyKind::Rotate),
            ("rr", StrategyKind::Rotate),
            ("least-used", StrategyKind::Usage),
            ("lru", StrategyKind::Usage),
            ("weighted", StrategyKind::Weight),
            ("fastest", StrategyKind::Fast),
            ("latency", StrategyKind::Fast),
            ("cheapest", StrategyKind::Cheap),
            ("pacedrain", StrategyKind::PaceDrain),
            ("free-first", StrategyKind::Free),
            ("free-expiring", StrategyKind::Expiring),
            ("freecheap", StrategyKind::FreeCheap),
            ("small-first", StrategyKind::Fit),
        ];
        for (alias, kind) in by_alias {
            if *alias == n {
                return Ok(*kind);
            }
        }
        for kind in StrategyKind::ALL {
            if kind.as_str() == n {
                return Ok(kind);
            }
        }
        Err(StrategyError::UnknownStrategy(name.trim().to_string()))
    }
}

impl FromStr for StrategyKind {
    type Err = StrategyError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        StrategyKind::parse(s)
    }
}

/// 跨请求选择状态（对应上游各路由的进程内表：`turns` / `rounds` / `probes` / `drains`）。
#[derive(Debug, Clone, Default)]
pub struct StrategySelector {
    upstream: UpstreamPoolState,
    rotate_cursor: usize,
    swr: BTreeMap<String, f64>,
    probe_n: i32,
    probe_turns: i32,
    drain_key: Option<String>,
    pacedrain_key: Option<String>,
}

impl StrategySelector {
    pub fn new() -> Self {
        Self::default()
    }

    /// 选出下一个可用席位下标；空候选 / 全部不可用返回 `Ok(None)`，未知策略返回错误。
    pub fn pick(
        &mut self,
        strategy: &str,
        candidates: &[StrategyCandidate],
        ctx: &StrategyContext,
    ) -> Result<Option<usize>, StrategyError> {
        let kind = StrategyKind::parse(strategy)?;
        Ok(self.order_kind(kind, candidates, ctx).into_iter().next())
    }

    /// 给出完整排列（候选下标），不可用席位仍按上游顺序保留在末尾；选择器状态随调用推进。
    pub fn order(
        &mut self,
        strategy: &str,
        candidates: &[StrategyCandidate],
        ctx: &StrategyContext,
    ) -> Result<Vec<usize>, StrategyError> {
        let kind = StrategyKind::parse(strategy)?;
        Ok(self.order_kind(kind, candidates, ctx))
    }

    fn order_kind(&mut self, kind: StrategyKind, candidates: &[StrategyCandidate], _ctx: &StrategyContext) -> Vec<usize> {
        if candidates.is_empty() {
            return Vec::new();
        }
        let eligible: Vec<usize> = candidates
            .iter()
            .enumerate()
            .filter(|(_, c)| is_eligible(c))
            .map(|(i, _)| i)
            .collect();
        if eligible.is_empty() {
            return Vec::new();
        }
        match kind {
            StrategyKind::Order => self.order_order(candidates, &eligible),
            StrategyKind::Rotate => self.order_rotate(candidates, &eligible),
            StrategyKind::Usage => self.order_usage(candidates, &eligible),
            StrategyKind::Pace => self.order_pace(candidates, &eligible),
            StrategyKind::Weight => self.order_weight(candidates, &eligible),
            StrategyKind::Free => self.order_free_first(candidates, &eligible),
            StrategyKind::Fast => self.order_fast(candidates, &eligible),
            StrategyKind::Cheap => self.order_cheap(candidates, &eligible),
            StrategyKind::Drain => self.order_drain(candidates, &eligible),
            StrategyKind::PaceDrain => self.order_pace_drain(candidates, &eligible),
            StrategyKind::Expiring => self.order_expiring(candidates, &eligible, true),
            StrategyKind::FreeCheap => self.order_free_cheap(candidates, &eligible),
            StrategyKind::Fit => self.order_fit(candidates, &eligible),
        }
    }
}

fn is_eligible(c: &StrategyCandidate) -> bool {
    c.healthy && !c.resting && !c.spent
}

/// 档位：0 宽裕 / 1 低水位 / 2 几乎用尽（上游 `seatTier`，strategies.go:55-66）。
fn seat_tier(c: &StrategyCandidate) -> i32 {
    if c.first {
        return 0;
    }
    if c.trial && c.used_units >= SPENT_SHARE {
        return 0;
    }
    let t = tier_of(c.used_units);
    if t == 1 && !c.week_low {
        return 0;
    }
    t
}

fn tier_of(used: f64) -> i32 {
    if used >= SPENT_SHARE {
        2
    } else if used >= LOW_SHARE {
        1
    } else {
        0
    }
}

/// 耗尽后先行档位（上游 `spentFirst`，strategies.go:252-265）：0 优先花积分/First，1 未满 100%，2 耗尽走积分，3 耗尽无余额。
fn spent_first_rank(c: &StrategyCandidate) -> i32 {
    if c.first || (c.used_units < SPENT_SHARE && c.credits) {
        0
    } else if c.used_units < SPENT_SHARE {
        1
    } else if c.credits {
        2
    } else {
        3
    }
}

fn shared(c: &StrategyCandidate) -> bool {
    c.used_units > 0.0 || c.reset_unix.is_some()
}

fn default_true() -> bool {
    true
}

fn same_cost(a: f64, b: f64) -> bool {
    let d = (a - b).abs();
    d <= SAME_COST_EPSILON || d <= SAME_COST_EPSILON * a.max(b)
}

/// 最早丢失时刻（上游 `Expires`，strategies.go:738-743）：续期与积分临期取更早；缺失排在已知之后。
fn expires_ms(c: &StrategyCandidate) -> Option<i64> {
    match (c.reset_unix, c.lapse_unix) {
        (Some(r), Some(l)) => Some(l.min(r)),
        (Some(r), None) => Some(r),
        (None, Some(l)) => Some(l),
        (None, None) => None,
    }
}

// ── order ──────────────────────────────────────────────────────────────────

impl StrategySelector {
    fn order_order(&self, candidates: &[StrategyCandidate], eligible: &[usize]) -> Vec<usize> {
        let mut out = Vec::with_capacity(candidates.len());
        for i in eligible {
            out.push(*i);
        }
        // 不可用席位按原顺序附后（上游 `Ordered` 返回身份排列，网关自行后置休息席位）。
        for i in 0..candidates.len() {
            if !eligible.contains(&i) {
                out.push(i);
            }
        }
        out
    }

    // ── rotate ─────────────────────────────────────────────────────────────

    fn order_rotate(&mut self, _candidates: &[StrategyCandidate], eligible: &[usize]) -> Vec<usize> {
        let n = eligible.len();
        let start = self.rotate_cursor % n;
        let mut out: Vec<usize> = Vec::with_capacity(n);
        for k in 0..n {
            out.push(eligible[(start + k) % n]);
        }
        self.rotate_cursor = start + 1;
        out
    }

    // ── usage（LeastUsed）──────────────────────────────────────────────────

    fn order_usage(&self, candidates: &[StrategyCandidate], eligible: &[usize]) -> Vec<usize> {
        let mut idx: Vec<usize> = eligible.to_vec();
        idx.sort_by(|&a, &b| {
            let sa = &candidates[a];
            let sb = &candidates[b];
            let pa = usage_place(sa);
            let pb = usage_place(sb);
            if pa != pb {
                return pa.cmp(&pb);
            }
            let ta = seat_tier(sa);
            let tb = seat_tier(sb);
            if ta == 2 && tb == 2 {
                let ra = spent_first_rank(sa);
                let rb = spent_first_rank(sb);
                if ra != rb {
                    return ra.cmp(&rb);
                }
            }
            let urgent_a = seat_tier(sa) == 0 && sa.lapsing >= USAGE_LAPSING_MIN;
            let urgent_b = seat_tier(sb) == 0 && sb.lapsing >= USAGE_LAPSING_MIN;
            if urgent_a != urgent_b {
                return urgent_b.cmp(&urgent_a);
            }
            if urgent_a && sa.lapse_unix != sb.lapse_unix {
                return match (sa.lapse_unix, sb.lapse_unix) {
                    (Some(x), Some(y)) => x.cmp(&y),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                };
            }
            if sa.used_units != sb.used_units {
                return sa.used_units.partial_cmp(&sb.used_units).unwrap_or(std::cmp::Ordering::Equal);
            }
            if sa.left_in == sb.left_in && (!sa.left_in.is_empty() || sa.remaining_ratio != sb.remaining_ratio) {
                let la = sa.remaining_ratio;
                let lb = sb.remaining_ratio;
                if la != lb {
                    return lb.partial_cmp(&la).unwrap_or(std::cmp::Ordering::Equal);
                }
            }
            sa.tokens.partial_cmp(&sb.tokens).unwrap_or(std::cmp::Ordering::Equal)
        });
        idx
    }
}

fn usage_place(c: &StrategyCandidate) -> i32 {
    let t = seat_tier(c);
    if c.learns {
        0
    } else if t == 0 && shared(c) {
        1
    } else if t == 0 {
        2
    } else {
        t + 2
    }
}

// ── pace ────────────────────────────────────────────────────────────────────

impl StrategySelector {
    fn order_pace(&self, candidates: &[StrategyCandidate], eligible: &[usize]) -> Vec<usize> {
        // 带宽分组：仅对宽裕且非学习型席位，按 pace 降序，0.9 倍以外另开一档。
        let mut paced: Vec<usize> = eligible
            .iter()
            .copied()
            .filter(|&i| seat_tier(&candidates[i]) == 0 && !candidates[i].learns)
            .collect();
        paced.sort_by(|&a, &b| pace_of(&candidates[b]).partial_cmp(&pace_of(&candidates[a])).unwrap_or(std::cmp::Ordering::Equal));
        let mut band: BTreeMap<usize, i32> = BTreeMap::new();
        let mut top: f64 = 0.0;
        for (k, &i) in paced.iter().enumerate() {
            let p = pace_of(&candidates[i]);
            let prev = band.get(&paced[k.saturating_sub(1)]).copied().unwrap_or(0);
            if k == 0 || p < 0.9 * top {
                top = p;
                band.insert(i, if k > 0 { prev + 1 } else { 0 });
            } else {
                band.insert(i, prev);
            }
        }
        let mut idx: Vec<usize> = eligible.to_vec();
        idx.sort_by(|&a, &b| {
            let sa = &candidates[a];
            let sb = &candidates[b];
            let ta = seat_tier(sa);
            let tb = seat_tier(sb);
            if ta != tb {
                return ta.cmp(&tb);
            }
            if ta == 2 {
                let ra = spent_first_rank(sa);
                let rb = spent_first_rank(sb);
                if ra != rb {
                    return ra.cmp(&rb);
                }
            }
            if ta > 0 {
                return sa.used_units.partial_cmp(&sb.used_units).unwrap_or(std::cmp::Ordering::Equal);
            }
            if sa.learns != sb.learns {
                return sb.learns.cmp(&sa.learns);
            }
            let ba = band.get(&a).copied().unwrap_or(0);
            let bb = band.get(&b).copied().unwrap_or(0);
            if ba != bb {
                return ba.cmp(&bb);
            }
            if sa.left_in == sb.left_in && !sa.left_in.is_empty() {
                let la = sa.remaining_ratio;
                let lb = sb.remaining_ratio;
                if la != lb {
                    return lb.partial_cmp(&la).unwrap_or(std::cmp::Ordering::Equal);
                }
            }
            sa.tokens.partial_cmp(&sb.tokens).unwrap_or(std::cmp::Ordering::Equal)
        });
        idx
    }
}

fn pace_of(c: &StrategyCandidate) -> f64 {
    if c.pace > 0.0 { c.pace } else { FRESH_PACE }
}

// ── weight（NGINX SWRR）─────────────────────────────────────────────────────

impl StrategySelector {
    fn order_weight(&mut self, candidates: &[StrategyCandidate], eligible: &[usize]) -> Vec<usize> {
        // 上游 Round：每轮对每个在席席位 cur += weight，选当前权重最大者，再 -= total。
        let total: f64 = eligible.iter().map(|&i| eff_weight(&candidates[i])).sum();
        let mut best: Option<usize> = None;
        let mut best_cur: f64 = f64::MIN;
        for &i in eligible {
            let cur = self.swr.entry(candidates[i].id.clone()).or_insert(0.0);
            *cur += eff_weight(&candidates[i]);
            if *cur > best_cur {
                best_cur = *cur;
                best = Some(i);
            }
        }
        if let Some(best_i) = best {
            if let Some(cur) = self.swr.get_mut(&candidates[best_i].id) {
                *cur -= total;
            }
        }
        let mut out: Vec<usize> = Vec::with_capacity(candidates.len());
        if let Some(best_i) = best {
            out.push(best_i);
            for &i in eligible {
                if i != best_i {
                    out.push(i);
                }
            }
        } else {
            out.extend_from_slice(eligible);
        }
        for i in 0..candidates.len() {
            if !eligible.contains(&i) {
                out.push(i);
            }
        }
        out
    }
}

/// 上游 `tenths`：权重按十分位计，缺省/非正按 10（strategies.go:595-600）。
fn eff_weight(c: &StrategyCandidate) -> f64 {
    let w = c.weight as f64;
    if w <= 0.0 {
        10.0
    } else {
        (w * 10.0).round().max(1.0)
    }
}

// ── free（FreeFirst）────────────────────────────────────────────────────────

impl StrategySelector {
    fn order_free_first(&self, candidates: &[StrategyCandidate], eligible: &[usize]) -> Vec<usize> {
        let mut free: Vec<usize> = Vec::new();
        let mut paid: Vec<usize> = Vec::new();
        for &i in eligible {
            if candidates[i].free {
                free.push(i);
            } else {
                paid.push(i);
            }
        }
        let mut out = free;
        out.extend(paid);
        for i in 0..candidates.len() {
            if !eligible.contains(&i) {
                out.push(i);
            }
        }
        out
    }
}

// ── fast（Fastest）─────────────────────────────────────────────────────────

impl StrategySelector {
    fn order_fast(&mut self, candidates: &[StrategyCandidate], eligible: &[usize]) -> Vec<usize> {
        let mut fast: Vec<usize> = Vec::new();
        let mut unmeasured: Vec<usize> = Vec::new();
        let mut resting: Vec<usize> = Vec::new();
        let mut spent: Vec<usize> = Vec::new();
        for &i in eligible {
            let c = &candidates[i];
            if c.resting {
                resting.push(i);
            } else if seat_tier(c) == 2 {
                spent.push(i);
            } else if c.latency_ms.unwrap_or(0.0) > 0.0 {
                fast.push(i);
            } else {
                unmeasured.push(i);
            }
        }
        // 中位 TPS（上游 fastest.go:159-169）。
        let mut paces: Vec<f64> = fast.iter().map(|&i| candidates[i].tps).filter(|&t| t > 0.0).collect();
        paces.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mid_tps = paces.get(paces.len() / 2).copied().unwrap_or(0.0);
        let est: BTreeMap<usize, f64> = fast
            .iter()
            .map(|&i| {
                let c = &candidates[i];
                let ttft = c.latency_ms.unwrap_or(0.0) + c.upload_ms;
                (i, estimate(ttft, c.tps, mid_tps))
            })
            .collect();
        fast.sort_by(|&a, &b| est[&a].partial_cmp(&est[&b]).unwrap_or(std::cmp::Ordering::Equal));
        // 带宽分组（1.1 倍以内同档）。
        let mut band: BTreeMap<usize, i32> = BTreeMap::new();
        let mut top: f64 = 0.0;
        for (k, &i) in fast.iter().enumerate() {
            let e = est[&i];
            let prev = band.get(&fast[k.saturating_sub(1)]).copied().unwrap_or(0);
            if k == 0 {
                top = e;
                band.insert(i, 0);
            } else if e > ALIKE_RATIO * top {
                top = e;
                band.insert(i, prev + 1);
            } else {
                band.insert(i, prev);
            }
        }
        fast.sort_by(|&a, &b| {
            let ba = band.get(&a).copied().unwrap_or(0);
            let bb = band.get(&b).copied().unwrap_or(0);
            if ba != bb { ba.cmp(&bb) } else { a.cmp(&b) }
        });

        // 探测轮次：每 PROBE_EVERY 轮把一个未测量席位提到最前，轮次在未测量席位间轮转。
        let mut awake: Vec<usize> = fast;
        awake.extend(unmeasured.iter().copied());
        let probe_turns: Vec<usize> = unmeasured.iter().copied().filter(|&i| !candidates[i].untimed).collect();
        if !probe_turns.is_empty() {
            self.probe_n += 1;
            if self.probe_n >= PROBE_EVERY {
                let k = probe_turns[self.probe_turns as usize % probe_turns.len()];
                self.probe_n = 0;
                self.probe_turns += 1;
                awake.retain(|&i| i != k);
                awake.insert(0, k);
            }
        }
        let mut out = awake;
        out.extend(resting);
        out.extend(spent);
        for i in 0..candidates.len() {
            if !eligible.contains(&i) {
                out.push(i);
            }
        }
        out
    }
}

/// 上游 `Estimate`：ttft + RefTokens*1000/tps；tps 缺失按中位，中位也缺则只算 ttft（fastest.go:214-222）。
fn estimate(ttft: f64, tps: f64, mid: f64) -> f64 {
    let t = if tps <= 0.0 { mid } else { tps };
    if t <= 0.0 { ttft } else { ttft + (REF_TOKENS as f64) * 1000.0 / t }
}

// ── cheap（Cheapest）────────────────────────────────────────────────────────

impl StrategySelector {
    fn order_cheap(&self, candidates: &[StrategyCandidate], eligible: &[usize]) -> Vec<usize> {
        let mut idx: Vec<usize> = eligible.to_vec();
        idx.sort_by(|&a, &b| {
            let sa = &candidates[a];
            let sb = &candidates[b];
            if sa.priced != sb.priced {
                return if sa.priced { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
            }
            if !sa.priced {
                return std::cmp::Ordering::Equal;
            }
            if !same_cost(sa.cost_per_unit, sb.cost_per_unit) {
                return sa.cost_per_unit.partial_cmp(&sb.cost_per_unit).unwrap_or(std::cmp::Ordering::Equal);
            }
            sa.cache_cost.partial_cmp(&sb.cache_cost).unwrap_or(std::cmp::Ordering::Equal)
        });
        for i in 0..candidates.len() {
            if !eligible.contains(&i) {
                idx.push(i);
            }
        }
        idx
    }
}

// ── drain / pace-drain ─────────────────────────────────────────────────────

impl StrategySelector {
    fn order_drain(&mut self, candidates: &[StrategyCandidate], eligible: &[usize]) -> Vec<usize> {
        let at = self.sticky_pick(candidates, eligible, self.drain_key.as_deref(), SPENT_SHARE_ORDERED);
        self.drain_key = candidates[at].id.clone().into();
        let mut out = vec![at];
        for &i in eligible {
            if i != at {
                out.push(i);
            }
        }
        for i in 0..candidates.len() {
            if !eligible.contains(&i) {
                out.push(i);
            }
        }
        out
    }

    fn order_pace_drain(&mut self, candidates: &[StrategyCandidate], eligible: &[usize]) -> Vec<usize> {
        let paced = self.order_pace(candidates, eligible);
        let paced_eligible: Vec<usize> = paced.iter().copied().filter(|&i| eligible.contains(&i)).collect();
        let at = self.sticky_pick(candidates, &paced_eligible, self.pacedrain_key.as_deref(), SPENT_SHARE_ORDERED);
        self.pacedrain_key = candidates[at].id.clone().into();
        let mut out = vec![at];
        for &i in paced_eligible.iter() {
            if i != at {
                out.push(i);
            }
        }
        for i in 0..candidates.len() {
            if !eligible.contains(&i) {
                out.push(i);
            }
        }
        out
    }

    /// 上游 Drain 粘席位：当前粘席位仍在席且未用尽则保留；否则沿排列取下一个可用席位。
    fn sticky_pick(
        &self,
        candidates: &[StrategyCandidate],
        eligible: &[usize],
        sticky_key: Option<&str>,
        spent_share: f64,
    ) -> usize {
        if let Some(key) = sticky_key {
            if let Some(pos) = eligible.iter().position(|&i| candidates[i].id == key) {
                if !is_spent(&candidates[eligible[pos]], spent_share) {
                    return eligible[pos];
                }
            }
        }
        eligible[0]
    }
}

fn is_spent(c: &StrategyCandidate, spent_share: f64) -> bool {
    c.spent || (!c.first && !c.trial && c.used_units >= spent_share)
}

// ── expiring / free-cheap ────────────────────────────────────────────────────

impl StrategySelector {
    /// 免费席位按最早丢失时刻排序；付费席位按 Smart 口径（档位 / 用量）；耗尽席位置后。
    fn order_expiring(&self, candidates: &[StrategyCandidate], eligible: &[usize], paid_smart: bool) -> Vec<usize> {
        let mut free: Vec<usize> = Vec::new();
        let mut paid: Vec<usize> = Vec::new();
        let mut spent: Vec<usize> = Vec::new();
        for &i in eligible {
            let c = &candidates[i];
            if c.spent || seat_tier(c) == 2 {
                spent.push(i);
            } else if c.free || c.free_plan {
                free.push(i);
            } else {
                paid.push(i);
            }
        }
        free.sort_by(|&a, &b| match (expires_ms(&candidates[a]), expires_ms(&candidates[b])) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.cmp(&b),
        });
        if paid_smart {
            paid.sort_by(|&a, &b| {
                let sa = &candidates[a];
                let sb = &candidates[b];
                let ta = seat_tier(sa);
                let tb = seat_tier(sb);
                if ta != tb { return ta.cmp(&tb); }
                sa.used_units.partial_cmp(&sb.used_units).unwrap_or(std::cmp::Ordering::Equal)
            });
        }
        let mut out = free;
        out.extend(paid);
        out.extend(spent);
        for i in 0..candidates.len() {
            if !eligible.contains(&i) {
                out.push(i);
            }
        }
        out
    }

    fn order_free_cheap(&self, candidates: &[StrategyCandidate], eligible: &[usize]) -> Vec<usize> {
        let mut free: Vec<usize> = Vec::new();
        let mut paid: Vec<usize> = Vec::new();
        let mut spent: Vec<usize> = Vec::new();
        for &i in eligible {
            let c = &candidates[i];
            if c.spent || seat_tier(c) == 2 {
                spent.push(i);
            } else if c.free || c.free_plan {
                free.push(i);
            } else {
                paid.push(i);
            }
        }
        free.sort_by(|&a, &b| match (expires_ms(&candidates[a]), expires_ms(&candidates[b])) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.cmp(&b),
        });
        paid.sort_by(|&a, &b| {
            let sa = &candidates[a];
            let sb = &candidates[b];
            if sa.priced != sb.priced {
                return if sa.priced { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
            }
            if sa.priced && !same_cost(sa.cost_per_unit, sb.cost_per_unit) {
                return sa.cost_per_unit.partial_cmp(&sb.cost_per_unit).unwrap_or(std::cmp::Ordering::Equal);
            }
            match (expires_ms(sa), expires_ms(sb)) {
                (Some(x), Some(y)) => x.cmp(&y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => a.cmp(&b),
            }
        });
        let mut out = free;
        out.extend(paid);
        out.extend(spent);
        for i in 0..candidates.len() {
            if !eligible.contains(&i) {
                out.push(i);
            }
        }
        out
    }
}

// ── fit（SmallFirst）───────────────────────────────────────────────────────

impl StrategySelector {
    fn order_fit(&self, candidates: &[StrategyCandidate], eligible: &[usize]) -> Vec<usize> {
        fn group_of(c: &StrategyCandidate) -> i32 {
            if seat_tier(c) == 2 { 2 } else if c.lead { 0 } else { 1 }
        }
        let mut idx: Vec<usize> = eligible.to_vec();
        idx.sort_by(|&a, &b| {
            let sa = &candidates[a];
            let sb = &candidates[b];
            let ga = group_of(sa);
            let gb = group_of(sb);
            if ga != gb {
                return ga.cmp(&gb);
            }
            let wa = sa.window;
            let wb = sb.window;
            if wa == wb {
                return std::cmp::Ordering::Equal;
            }
            if wa == 0 && wb != 0 {
                return std::cmp::Ordering::Greater;
            }
            if wa != 0 && wb == 0 {
                return std::cmp::Ordering::Less;
            }
            wa.cmp(&wb)
        });
        for i in 0..candidates.len() {
            if !eligible.contains(&i) {
                idx.push(i);
            }
        }
        idx
    }
}


// ════════════════════════════════════════════════════════════════════════════
// 上游全池策略排列（对应 magpie `internal/routes` `Strategy.Order` + `routes.Apply`）。
//
// 上游 `routes.go` 包注释与 `strategies.go` 契约：策略只在**全池**上给出排列（休息/用尽席位
// 仍在排列中，除非策略自身按上游规则后置，如 Fastest / FreeExpiring 的 spent 组），可用性
// 过滤、休息与故障转移由网关层后置。本方法逐行对齐上游 `strategies.go` / `fastest.go` /
// `round.go`（SHA 1161d7fa）算法语义，供与上游 Go 向量逐首选严格对拍使用；仓内原有
// `pick()`/`order()` 的「可用性优先」语义保持不变。
// ════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Default)]
struct UpstreamPoolState {
    /// 上游 `turns`：Rotate 累计请求计数（按全池长度取模）。
    turns: usize,
    /// 上游 `rounds.m[pool].cur`：SWRR 当前权重（整数十分位，纯整数运算零浮点漂移）。
    swr: BTreeMap<String, i64>,
    /// 上游 `probes`：Fastest 探测累计与轮次。
    probe_n: i32,
    probe_turns: i64,
    /// 上游 `drains.m[pool].key`：Drain 与 PaceDrain 共享的粘席位键。
    drain_key: String,
}

fn up_cmp_f64(a: f64, b: f64) -> std::cmp::Ordering {
    a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
}

fn up_hour(ms: i64) -> i64 {
    ms.div_euclid(3_600_000)
}

/// 模拟 Go `time.Time` 比较（参数已是整点桶或 None=零值）：相等→Equal，任一零值→非零在前，否则升序。
fn up_cmp_go_time(x: Option<i64>, y: Option<i64>) -> std::cmp::Ordering {
    if x == y {
        std::cmp::Ordering::Equal
    } else if x.is_none() || y.is_none() {
        if y.is_none() { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater }
    } else {
        x.cmp(&y)
    }
}

fn up_known(c: &StrategyCandidate) -> bool {
    c.meta.get("known").map(|s| s == "true").unwrap_or(true)
}

/// 上游 `tier(s.Used)`（strategies.go:32-40）：原始用量占比档。
fn up_tier(used: f64) -> i32 {
    if used >= SPENT_SHARE {
        2
    } else if used >= LOW_SHARE {
        1
    } else {
        0
    }
}

/// 上游 `seatTier(s)`（strategies.go:55-66）：逐行对齐 `t != 1 || !WeekLow` 条件。
fn up_seat_tier(c: &StrategyCandidate) -> i32 {
    if c.first {
        return 0;
    }
    if c.trial && up_known(c) && c.used_units >= SPENT_SHARE {
        return 0;
    }
    let t = up_tier(c.used_units);
    if t != 1 || !c.week_low {
        t
    } else {
        0
    }
}

/// 上游 `spentFirst(a,b)`（strategies.go:252-265）：注意此处阈值是字面 100 而非 SpentShare(98)。
fn up_spent_first(a: &StrategyCandidate, b: &StrategyCandidate) -> std::cmp::Ordering {
    fn rank(c: &StrategyCandidate) -> i32 {
        if c.first || (c.used_units < 100.0 && c.credits) {
            0
        } else if c.used_units < 100.0 {
            1
        } else if c.credits {
            2
        } else {
            3
        }
    }
    rank(a).cmp(&rank(b))
}

/// 上游 `spentBefore`（strategies.go:236-241）：spentFirst 再 Used 升序。
fn up_spent_before(a: &StrategyCandidate, b: &StrategyCandidate) -> std::cmp::Ordering {
    let c = up_spent_first(a, b);
    if c != std::cmp::Ordering::Equal {
        c
    } else {
        up_cmp_f64(a.used_units, b.used_units)
    }
}

/// 上游 `urgent`（strategies.go:29）：`tier(Used)==0 && Lapsing >= 0.1`（用原始 tier）。
fn up_urgent(c: &StrategyCandidate) -> bool {
    up_tier(c.used_units) == 0 && c.lapsing >= USAGE_LAPSING_MIN
}

/// 上游 `Expires`（strategies.go:738-743）：min(Lost, Lapse)，Lost 用 reset_unix。
fn up_expires_ms(c: &StrategyCandidate) -> Option<i64> {
    match (c.reset_unix, c.lapse_unix) {
        (None, l) => l,
        (Some(lost), Some(p)) if p < lost => Some(p),
        (Some(lost), _) => Some(lost),
    }
}

/// 上游 `soonerLost`（strategies.go:722-733）：Expires 截断到整点后比较，同整点返回 Equal（保原顺序）。
fn up_sooner_lost(a: &StrategyCandidate, b: &StrategyCandidate) -> std::cmp::Ordering {
    let x = up_expires_ms(a).map(up_hour);
    let y = up_expires_ms(b).map(up_hour);
    up_cmp_go_time(x, y)
}

/// 上游 `byLeft`（strategies.go:79-117）：仅当至少一席 `left_in` 非空时激活。
/// `before_fewer_tokens=true` 时先按 tokens 升序排 told（对应 `byLeft(seats, fewerTokens)`），否则不重排 told。
fn up_by_left(seats: &[StrategyCandidate], before_fewer_tokens: bool) -> Option<Vec<usize>> {
    let mut told: Vec<usize> = (0..seats.len()).filter(|&i| !seats[i].left_in.is_empty()).collect();
    if told.is_empty() {
        return None;
    }
    if before_fewer_tokens {
        told.sort_by(|&i, &j| up_cmp_f64(seats[i].tokens, seats[j].tokens));
    }
    let n = seats.len();
    let mut place = vec![n; n];
    let mut kinds: Vec<String> = Vec::new();
    let mut places: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (p, &i) in told.iter().enumerate() {
        let in_k = seats[i].left_in.clone();
        if !places.contains_key(&in_k) {
            kinds.push(in_k.clone());
        }
        places.entry(in_k).or_default().push(p);
    }
    for in_k in &kinds {
        let ps = &places[in_k];
        let mut ids: Vec<usize> = ps.iter().map(|&p| told[p]).collect();
        ids.sort_by(|&a, &b| up_cmp_f64(seats[b].remaining_ratio, seats[a].remaining_ratio));
        for (k, &p) in ps.iter().enumerate() {
            place[ids[k]] = p;
        }
    }
    Some(place)
}

fn up_left_cmp(left: &Option<Vec<usize>>, i: usize, j: usize) -> Option<std::cmp::Ordering> {
    left.as_ref().map(|p| p[i].cmp(&p[j]))
}

/// 上游 `leadFirst`（strategies.go:219-232）：Lead 且 seatTier<2 的提到前面，各自保相对顺序。
fn up_lead_first(seats: &[StrategyCandidate], order: Vec<usize>) -> Vec<usize> {
    let mut lead = Vec::new();
    let mut rest = Vec::new();
    for i in order {
        if seats[i].lead && up_seat_tier(&seats[i]) < 2 {
            lead.push(i);
        } else {
            rest.push(i);
        }
    }
    if lead.is_empty() {
        return rest;
    }
    lead.extend(rest);
    lead
}

/// 上游 `Smart.Order`（strategies.go:160-212）：作为 FreeExpiring 付费侧与 SmallFirst 的内层排序。
fn up_smart_order(seats: &[StrategyCandidate]) -> Vec<usize> {
    let left = up_by_left(seats, false);
    let mut fine: Vec<usize> = Vec::new();
    let mut low: Vec<usize> = Vec::new();
    let mut spent: Vec<usize> = Vec::new();
    for i in 0..seats.len() {
        match up_seat_tier(&seats[i]) {
            2 => spent.push(i),
            1 => low.push(i),
            _ => fine.push(i),
        }
    }
    // Soon[min(Unreached, len(Soon)):] 切片（Unreached 默认 0）
    let soon_after_unreached = |c: &StrategyCandidate| -> Vec<i64> {
        let un = c.meta.get("unreached").and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
        match c.reset_unix {
            Some(t) if un < 1 => vec![t],
            _ => Vec::new(),
        }
    };
    let soon_map: Vec<Vec<i64>> = seats.iter().map(soon_after_unreached).collect();

    fine.sort_by(|&a, &b| {
        let sa = &seats[a];
        let sb = &seats[b];
        if sa.learns != sb.learns {
            return if sa.learns { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
        }
        let ri = &soon_map[a];
        let rj = &soon_map[b];
        let maxk = ri.len().max(rj.len());
        for k in 0..maxk {
            let x = ri.get(k).map(|&t| up_hour(t));
            let y = rj.get(k).map(|&t| up_hour(t));
            let c = up_cmp_go_time(x, y);
            if c != std::cmp::Ordering::Equal {
                return c;
            }
        }
        let xl = sa.lapse_unix.map(up_hour);
        let yl = sb.lapse_unix.map(up_hour);
        if xl == yl {
            if let Some(c) = up_left_cmp(&left, a, b) {
                return c;
            }
            std::cmp::Ordering::Equal
        } else {
            up_cmp_go_time(xl, yl)
        }
    });
    low.sort_by(|&a, &b| up_cmp_f64(seats[a].used_units, seats[b].used_units));
    spent.sort_by(|&a, &b| up_spent_before(&seats[a], &seats[b]));
    let mut all = fine;
    all.extend(low);
    all.extend(spent);
    up_lead_first(seats, all)
}

fn up_order_identity(n: usize) -> Vec<usize> {
    (0..n).collect()
}

fn up_order_rotate(state: &mut UpstreamPoolState, n: usize) -> Vec<usize> {
    if n == 0 {
        return Vec::new();
    }
    let start = state.turns % n;
    state.turns += 1;
    (start..n).chain(0..start).collect()
}

/// 上游 Drain / PaceDrain 的 spent 判定：SpentShareOf = 100，且需 Known、非 First/Trial（strategies.go:315/360）。
fn up_drain_spent(c: &StrategyCandidate) -> bool {
    c.spent || (!c.first && !c.trial && up_known(c) && c.used_units >= 100.0)
}

fn up_order_drain(state: &mut UpstreamPoolState, seats: &[StrategyCandidate]) -> Vec<usize> {
    let n = seats.len();
    let found = seats.iter().position(|s| !s.id.is_empty() && s.id == state.drain_key);
    let at: usize = match found {
        None => seats.iter().position(|s| !up_drain_spent(s)).unwrap_or(0).max(0),
        Some(mut a) => {
            if up_drain_spent(&seats[a]) {
                for k in 1..n {
                    let i = (a + k) % n;
                    if !up_drain_spent(&seats[i]) {
                        a = i;
                        break;
                    }
                }
            }
            a
        }
    };
    state.drain_key = seats[at].id.clone();
    (at..n).chain(0..at).collect()
}

fn up_order_usage(seats: &[StrategyCandidate]) -> Vec<usize> {
    let left = up_by_left(seats, true);
    let shared = |s: &StrategyCandidate| -> bool {
        if !up_known(s) {
            return false;
        }
        if s.used_units > 0.0 {
            return true;
        }
        s.reset_unix.is_some()
    };
    let place = |s: &StrategyCandidate| -> i32 {
        let mut t = up_tier(s.used_units);
        if s.trial && up_known(s) && t == 2 {
            t = 0;
        }
        if s.learns {
            0
        } else if t == 0 && shared(s) {
            1
        } else if t == 0 {
            2
        } else {
            t + 2
        }
    };
    let mut idx: Vec<usize> = (0..seats.len()).collect();
    idx.sort_by(|&a, &b| {
        let sa = &seats[a];
        let sb = &seats[b];
        let pa = place(sa);
        let pb = place(sb);
        if pa != pb {
            return pa.cmp(&pb);
        }
        let ta = up_tier(sa.used_units);
        let tb = up_tier(sb.used_units);
        if ta == 2 && tb == 2 {
            let c = up_spent_first(sa, sb);
            if c != std::cmp::Ordering::Equal {
                return c;
            }
        }
        let ua = up_urgent(sa);
        let ub = up_urgent(sb);
        if ua != ub {
            return if ua { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
        } else if ua {
            let la = sa.lapse_unix.map(up_hour);
            let lb = sb.lapse_unix.map(up_hour);
            if la != lb {
                // Go sa.Lapse.Before(sb.Lapse)：非截断时间比较
                let ma = sa.lapse_unix.unwrap_or(i64::MIN);
                let mb = sb.lapse_unix.unwrap_or(i64::MIN);
                return ma.cmp(&mb);
            }
        }
        if sa.used_units != sb.used_units {
            return up_cmp_f64(sa.used_units, sb.used_units);
        }
        if let Some(c) = up_left_cmp(&left, a, b) {
            if c != std::cmp::Ordering::Equal {
                return c;
            }
        }
        up_cmp_f64(sa.tokens, sb.tokens)
    });
    idx
}

fn up_order_pace(seats: &[StrategyCandidate]) -> Vec<usize> {
    let n = seats.len();
    let mut by_pace: Vec<usize> = (0..n).filter(|&i| up_seat_tier(&seats[i]) == 0 && !seats[i].learns).collect();
    by_pace.sort_by(|&a, &b| up_cmp_f64(seats[b].pace, seats[a].pace));
    let mut band = vec![0i32; n];
    let mut top: f64 = 0.0;
    for (k, &i) in by_pace.iter().enumerate() {
        let p = seats[i].pace;
        if k == 0 || p < 0.9 * top {
            top = p;
            if k > 0 {
                band[i] = band[by_pace[k - 1]] + 1;
            }
        } else {
            band[i] = band[by_pace[k - 1]];
        }
    }
    let left = up_by_left(seats, true);
    let mut idx: Vec<usize> = (0..n).collect();
    // 严格等价于 Go L558-577 的 if / else if 链（含复合条件不满足后落入下一 else if 的行为）。
    idx.sort_by(|&a, &b| {
        let sa = &seats[a];
        let sb = &seats[b];
        let ta = up_seat_tier(sa);
        let tb = up_seat_tier(sb);
        if ta != tb {
            return ta.cmp(&tb);
        }
        if ta == 2 {
            let c = up_spent_first(sa, sb);
            if c != std::cmp::Ordering::Equal {
                return c;
            }
        }
        if ta > 0 {
            if sa.used_units != sb.used_units {
                return up_cmp_f64(sa.used_units, sb.used_units);
            }
            return up_cmp_f64(sa.tokens, sb.tokens);
        }
        if sa.learns != sb.learns {
            return if sa.learns { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
        }
        if band[a] != band[b] {
            return band[a].cmp(&band[b]);
        }
        if let Some(c) = up_left_cmp(&left, a, b) {
            if c != std::cmp::Ordering::Equal {
                return c;
            }
        }
        up_cmp_f64(sa.tokens, sb.tokens)
    });
    idx
}

fn up_order_pace_drain(state: &mut UpstreamPoolState, seats: &[StrategyCandidate]) -> Vec<usize> {
    let n = seats.len();
    if n == 0 {
        return Vec::new();
    }
    let paced = up_order_pace(seats);
    let mut at: isize = seats
        .iter()
        .position(|s| !s.id.is_empty() && s.id == state.drain_key)
        .map(|p| p as isize)
        .unwrap_or(-1);
    if at < 0 || up_drain_spent(&seats[at as usize]) || seats[at as usize].resting {
        let mut pick: Option<usize> = None;
        for mode in 0..3u8 {
            for &i in &paced {
                let s = &seats[i];
                let ok = match mode {
                    0 => !s.learns && !s.resting,
                    1 => !s.resting,
                    _ => true,
                };
                if !up_drain_spent(s) && ok {
                    pick = Some(i);
                    break;
                }
            }
            if pick.is_some() {
                break;
            }
        }
        if let Some(p) = pick {
            at = p as isize;
        } else if at < 0 {
            at = paced[0] as isize;
        }
    }
    let at_u = at as usize;
    state.drain_key = seats[at_u].id.clone();
    let mut out: Vec<usize> = Vec::with_capacity(n);
    for &i in &paced {
        if i != at_u && seats[i].learns && !up_drain_spent(&seats[i]) && !seats[i].resting && !seats[at_u].learns {
            out.push(i);
        }
    }
    out.push(at_u);
    for &i in &paced {
        if i != at_u && !out.contains(&i) {
            out.push(i);
        }
    }
    out
}

/// 上游 `tenths`（strategies.go:595-600）：w<=0→10，否则 max(round(w*10),1)。
/// 供向量夹具与 `order_pool_permutation` 共用同一权重十分位换算口径。
pub fn weight_tenths_of(w: f64) -> i64 {
    if w <= 0.0 {
        10
    } else {
        ((w * 10.0).round() as i64).max(1)
    }
}

fn up_weight_tenths(c: &StrategyCandidate) -> i64 {
    if let Some(s) = c.meta.get("weight_tenths") {
        if let Ok(v) = s.parse::<i64>() {
            return v.max(1);
        }
    }
    if c.weight == 0 {
        10
    } else {
        (c.weight as i64).max(1)
    }
}

fn up_order_weight(state: &mut UpstreamPoolState, seats: &[StrategyCandidate]) -> Vec<usize> {
    let n = seats.len();
    // round.go:50-59：清理已不在席的键
    state.swr.retain(|k, _| seats.iter().any(|s| &s.id == k));
    let mut best: Option<usize> = None;
    let mut total: i64 = 0;
    for i in 0..n {
        if seats[i].resting {
            continue;
        }
        let w = up_weight_tenths(&seats[i]);
        let cur = state.swr.entry(seats[i].id.clone()).or_insert(0);
        *cur += w;
        total += w;
        let cur_i = *cur;
        let better = match best {
            None => true,
            Some(b) => cur_i > *state.swr.get(&seats[b].id).unwrap_or(&0),
        };
        if better {
            best = Some(i);
        }
    }
    match best {
        None => up_order_identity(n), // Round 返回 -1 → First(-1, n) 返回 identity
        Some(b) => {
            if let Some(cur) = state.swr.get_mut(&seats[b].id) {
                *cur -= total;
            }
            if b == 0 {
                up_order_identity(n) // First(0, n) 返回 identity
            } else {
                std::iter::once(b).chain(0..b).chain(b + 1..n).collect()
            }
        }
    }
}

fn up_order_free_first(seats: &[StrategyCandidate]) -> Vec<usize> {
    let mut free = Vec::new();
    let mut paid = Vec::new();
    for (i, s) in seats.iter().enumerate() {
        if s.free {
            free.push(i);
        } else {
            paid.push(i);
        }
    }
    free.extend(paid);
    free
}

fn up_fast_probe_turns(seats: &[StrategyCandidate], fast_len: usize, unmeasured: &[usize]) -> Vec<usize> {
    let filtered: Vec<usize> = unmeasured.iter().copied().filter(|&i| !seats[i].untimed).collect();
    if fast_len > 0 {
        filtered
    } else if filtered.len() > 1 {
        filtered[1..].to_vec()
    } else {
        Vec::new()
    }
}

fn up_order_fast(state: &mut UpstreamPoolState, seats: &[StrategyCandidate]) -> Vec<usize> {
    let mut fast: Vec<usize> = Vec::new();
    let mut unmeasured: Vec<usize> = Vec::new();
    let mut resting: Vec<usize> = Vec::new();
    let mut spent: Vec<usize> = Vec::new();
    for (i, s) in seats.iter().enumerate() {
        if s.resting {
            resting.push(i);
        } else if up_seat_tier(s) == 2 {
            spent.push(i);
        } else if s.latency_ms.unwrap_or(0.0) > 0.0 {
            fast.push(i);
        } else {
            unmeasured.push(i);
        }
    }
    let mut paces: Vec<f64> = fast.iter().map(|&i| seats[i].tps).filter(|&t| t > 0.0).collect();
    paces.sort_by(|a, b| up_cmp_f64(*a, *b));
    let mid = if paces.is_empty() { 0.0 } else { paces[paces.len() / 2] };
    let est_map: BTreeMap<usize, f64> = fast
        .iter()
        .map(|&i| {
            let c = &seats[i];
            let ttft = c.latency_ms.unwrap_or(0.0) + c.upload_ms;
            (i, estimate(ttft, c.tps, mid))
        })
        .collect();
    fast.sort_by(|&a, &b| up_cmp_f64(est_map[&a], est_map[&b]));
    let mut band: BTreeMap<usize, i32> = BTreeMap::new();
    let mut top: f64 = 0.0;
    for (k, &i) in fast.iter().enumerate() {
        let e = est_map[&i];
        if k == 0 {
            top = e;
            band.insert(i, 0);
        } else {
            let prev = *band.get(&fast[k - 1]).unwrap_or(&0);
            if e > ALIKE_RATIO * top {
                band.insert(i, prev + 1);
                top = e;
            } else {
                band.insert(i, prev);
            }
        }
    }
    fast.sort_by(|&a, &b| {
        let ba = band.get(&a).copied().unwrap_or(0);
        let bb = band.get(&b).copied().unwrap_or(0);
        if ba != bb {
            ba.cmp(&bb)
        } else {
            a.cmp(&b)
        }
    });
    let mut awake = fast.clone();
    awake.extend(unmeasured.iter().copied());
    let turns = up_fast_probe_turns(seats, fast.len(), &unmeasured);
    if !turns.is_empty() {
        state.probe_n += 1;
        if state.probe_n >= PROBE_EVERY {
            let k = turns[(state.probe_turns.max(0) as usize) % turns.len()];
            state.probe_n = 0;
            state.probe_turns += 1;
            let mut next = vec![k];
            next.extend(awake.iter().copied().filter(|&i| i != k));
            awake = next;
        }
    }
    awake.extend(resting);
    awake.extend(spent);
    awake
}

fn up_cheaper(a: &StrategyCandidate, b: &StrategyCandidate) -> std::cmp::Ordering {
    if a.priced != b.priced {
        return if a.priced { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
    }
    if !a.priced {
        return std::cmp::Ordering::Equal;
    }
    if !same_cost(a.cost_per_unit, b.cost_per_unit) {
        return up_cmp_f64(a.cost_per_unit, b.cost_per_unit);
    }
    if !same_cost(a.cache_cost, b.cache_cost) {
        return up_cmp_f64(a.cache_cost, b.cache_cost);
    }
    std::cmp::Ordering::Equal
}

fn up_order_cheap(seats: &[StrategyCandidate]) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..seats.len()).collect();
    idx.sort_by(|&a, &b| up_cheaper(&seats[a], &seats[b]));
    idx
}

fn up_order_free_ahead(seats: &[StrategyCandidate], cheap_paid: bool) -> Vec<usize> {
    let mut free: Vec<usize> = Vec::new();
    let mut pay: Vec<usize> = Vec::new();
    let mut spent: Vec<usize> = Vec::new();
    for (i, s) in seats.iter().enumerate() {
        if s.spent || up_seat_tier(s) == 2 {
            spent.push(i);
        } else if s.free || s.free_plan {
            free.push(i);
        } else {
            pay.push(i);
        }
    }
    free.sort_by(|&a, &b| up_sooner_lost(&seats[a], &seats[b]));
    if pay.len() > 1 {
        let sub: Vec<StrategyCandidate> = pay.iter().map(|&i| seats[i].clone()).collect();
        let sub_order = if cheap_paid {
            let mut idx: Vec<usize> = (0..sub.len()).collect();
            idx.sort_by(|&a, &b| {
                let c = up_cheaper(&sub[a], &sub[b]);
                if c != std::cmp::Ordering::Equal {
                    c
                } else {
                    up_sooner_lost(&sub[a], &sub[b])
                }
            });
            idx
        } else {
            up_smart_order(&sub)
        };
        pay = sub_order.into_iter().map(|k| pay[k]).collect();
    }
    spent.sort_by(|&a, &b| up_spent_before(&seats[a], &seats[b]));
    free.extend(pay);
    free.extend(spent);
    free
}

fn up_order_fit(seats: &[StrategyCandidate]) -> Vec<usize> {
    let mut idx = up_smart_order(seats);
    idx.sort_by(|&a, &b| {
        let sa = &seats[a];
        let sb = &seats[b];
        let ga = if up_seat_tier(sa) == 2 { 2 } else if sa.lead { 0 } else { 1 };
        let gb = if up_seat_tier(sb) == 2 { 2 } else if sb.lead { 0 } else { 1 };
        if ga != gb {
            return ga.cmp(&gb);
        }
        let wa = sa.window;
        let wb = sb.window;
        if wa == wb {
            return std::cmp::Ordering::Equal;
        }
        if wa == 0 || wb == 0 {
            return if wb == 0 { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
        }
        wa.cmp(&wb)
    });
    idx
}

impl StrategySelector {
    /// 上游 `routes.Apply(s, pool, seats)` 等价全池排列：策略仅在全池上给出顺序，不预过滤休息/用尽席位
    /// （排序自身规则除外，如 Fastest/FreeAhead 按上游后置规则）。状态保存在本选择器实例内。
    pub fn order_pool_permutation(
        &mut self,
        strategy: &str,
        candidates: &[StrategyCandidate],
        _ctx: &StrategyContext,
    ) -> Result<Vec<usize>, StrategyError> {
        let kind = StrategyKind::parse(strategy)?;
        let n = candidates.len();
        if n == 0 {
            return Ok(Vec::new());
        }
        let raw = match kind {
            StrategyKind::Order => up_order_identity(n),
            StrategyKind::Rotate => up_order_rotate(&mut self.upstream, n),
            StrategyKind::Usage => up_order_usage(candidates),
            StrategyKind::Pace => up_order_pace(candidates),
            StrategyKind::Weight => up_order_weight(&mut self.upstream, candidates),
            StrategyKind::Free => up_order_free_first(candidates),
            StrategyKind::Fast => up_order_fast(&mut self.upstream, candidates),
            StrategyKind::Cheap => up_order_cheap(candidates),
            StrategyKind::Drain => up_order_drain(&mut self.upstream, candidates),
            StrategyKind::PaceDrain => up_order_pace_drain(&mut self.upstream, candidates),
            StrategyKind::Expiring => up_order_free_ahead(candidates, false),
            StrategyKind::FreeCheap => up_order_free_ahead(candidates, true),
            StrategyKind::Fit => up_order_fit(candidates),
        };
        // routes.Apply 合法性校验（L231-243）：必须为 0..n 的合法排列，否则 fail-open 回身份排列。
        let mut seen = vec![false; n];
        let mut ok = raw.len() == n;
        if ok {
            for &i in &raw {
                if i >= n || seen[i] {
                    ok = false;
                    break;
                }
                seen[i] = true;
            }
        }
        if ok { Ok(raw) } else { Ok(up_order_identity(n)) }
    }
}

#[cfg(test)]
mod upstream_pool_tests {
    use super::*;

    fn uc(id: &str) -> StrategyCandidate {
        StrategyCandidate {
            id: id.to_string(), weight: 1, priority: 0, active_requests: 0, used_units: 0.0,
            remaining_ratio: 0.0, reset_unix: Some(1_767_100_000_000), latency_ms: None,
            cost_per_unit: 0.0, healthy: true, lapsing: 0.0, lapse_unix: Some(1_767_050_000_000),
            free: false, free_plan: false, tps: 0.0, upload_ms: 0.0, cache_cost: 0.0, priced: false,
            window: 64000, tokens: 0.0, resting: false, spent: false, learns: false, credits: false,
            first: false, trial: false, lead: false, week_low: false, left_in: String::new(),
            pace: 0.5, untimed: false, meta: BTreeMap::new(),
        }
    }

    #[test]
    fn pool_permutation_order_keeps_spent_first_like_upstream_identity() {
        let mut pool = vec![uc("a"), uc("b"), uc("c")];
        pool[0].spent = true;
        pool[1].resting = true;
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        // 上游 Ordered 是恒等排列，spent/resting 不移出也不后置
        assert_eq!(sel.order_pool_permutation("order", &pool, &ctx).unwrap(), vec![0, 1, 2]);
        // pick 保持本仓可用性契约：跳过 spent 和 resting
        assert_eq!(sel.pick("order", &pool, &ctx).unwrap(), Some(2));
    }

    #[test]
    fn pool_permutation_rotate_is_modulo_full_pool() {
        let mut pool = vec![uc("a"), uc("b"), uc("c"), uc("d")];
        pool[0].spent = true;
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        let firsts: Vec<usize> = (0..5)
            .map(|_| sel.order_pool_permutation("rotate", &pool, &ctx).unwrap()[0])
            .collect();
        assert_eq!(firsts, vec![0, 1, 2, 3, 0]);
    }

    #[test]
    fn pool_permutation_validity_and_drain_sticky_semantics() {
        let mut pool = vec![uc("a"), uc("b"), uc("c")];
        pool[2].used_units = 99.5; // >=98 但 <100：Drain 不算耗尽，usage 算 tier 2
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        for name in ["order","rotate","usage","pace","weight","free","fast","cheap","drain","pace-drain","expiring","free-cheap","fit"] {
            let o = sel.order_pool_permutation(name, &pool, &ctx).unwrap();
            assert_eq!(o.len(), 3);
            let mut s = o.clone();
            s.sort();
            assert_eq!(s, vec![0, 1, 2], "{name} 必须是全池合法排列");
        }
        // drain: 99.5 未达 100，Drain 判耗尽阈值为 100，故初始粘 a (index 0)
        assert_eq!(sel.order_pool_permutation("drain", &pool, &ctx).unwrap()[0], 0);
        pool[0].spent = true;
        assert_eq!(sel.order_pool_permutation("drain", &pool, &ctx).unwrap()[0], 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(id: &str, weight: u32, used: f64) -> StrategyCandidate {
        StrategyCandidate {
            id: id.to_string(),
            weight,
            priority: 0,
            active_requests: 0,
            used_units: used,
            remaining_ratio: 0.0,
            reset_unix: None,
            latency_ms: None,
            cost_per_unit: 0.0,
            healthy: true,
            lapsing: 0.0,
            lapse_unix: None,
            free: false,
            free_plan: false,
            tps: 0.0,
            upload_ms: 0.0,
            cache_cost: 0.0,
            priced: false,
            window: 0,
            tokens: 0.0,
            resting: false,
            spent: false,
            learns: false,
            credits: false,
            first: false,
            trial: false,
            lead: false,
            week_low: false,
            left_in: String::new(),
            pace: 0.0,
            untimed: false,
            meta: BTreeMap::new(),
        }
    }

    #[test]
    fn constants_match_upstream() {
        assert_eq!(USAGE_LAPSING_MIN, 0.1);
        assert_eq!(LOW_SHARE, 90.0);
        assert_eq!(SPENT_SHARE, 98.0);
        assert_eq!(REF_TOKENS, 200);
        assert_eq!(PROBE_EVERY, 5);
        assert_eq!(ALIKE_RATIO, 1.1);
        assert!((FRESH_PACE - 100.0 / (7.0 * 24.0)).abs() < 1e-9);
    }

    #[test]
    fn all_thirteen_names_parse_and_roundtrip() {
        assert_eq!(StrategyKind::ALL.len(), 13);
        for kind in StrategyKind::ALL {
            let parsed = StrategyKind::parse(kind.as_str()).expect("规范名可解析");
            assert_eq!(parsed, kind);
        }
        assert!(StrategyKind::parse("smart").is_err());
        assert!(StrategyKind::parse("not-a-strategy").is_err());
    }

    #[test]
    fn empty_candidates_and_all_unhealthy_return_none() {
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        assert!(sel.pick("order", &[], &ctx).expect("策略可解析").is_none());
        let bad = vec![cand("a", 1, 0.0), cand("b", 1, 0.0)];
        let mut bad: Vec<StrategyCandidate> = bad;
        bad[0].healthy = false;
        bad[1].resting = true;
        assert!(sel.pick("rotate", &bad, &ctx).expect("策略可解析").is_none());
    }

    #[test]
    fn order_picks_first_eligible_in_list_order() {
        let c = vec![cand("a", 1, 0.0), cand("b", 1, 0.0), cand("c", 1, 0.0)];
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        for _ in 0..3 {
            assert_eq!(sel.pick("order", &c, &ctx).unwrap(), Some(0));
        }
    }

    #[test]
    fn rotate_wraps_and_skips_unhealthy() {
        let mut c = vec![cand("a", 1, 0.0), cand("b", 1, 0.0), cand("c", 1, 0.0)];
        c[1].healthy = false;
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        let seq: Vec<Option<usize>> = (0..6).map(|_| sel.pick("rotate", &c, &ctx).unwrap()).collect();
        // 仅 a、c 在席，轮询应 a,c,a,c,a,c。
        assert_eq!(seq, vec![Some(0), Some(2), Some(0), Some(2), Some(0), Some(2)]);
    }

    #[test]
    fn rotate_three_members_wraps_ten_rounds() {
        let c = vec![cand("a", 1, 0.0), cand("b", 1, 0.0), cand("c", 1, 0.0)];
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        let seq: Vec<Option<usize>> = (0..10).map(|_| sel.pick("rotate", &c, &ctx).unwrap()).collect();
        assert_eq!(
            seq,
            vec![Some(0), Some(1), Some(2), Some(0), Some(1), Some(2), Some(0), Some(1), Some(2), Some(0)]
        );
    }

    #[test]
    fn weight_three_to_one_sequence_matches_upstream() {
        let c = vec![cand("a", 3, 0.0), cand("b", 1, 0.0)];
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        let seq: Vec<usize> = (0..8)
            .map(|_| sel.pick("weight", &c, &ctx).unwrap().expect("在席"))
            .collect();
        assert_eq!(seq, vec![0, 0, 1, 0, 0, 0, 1, 0]);
    }

    #[test]
    fn weight_five_to_one_to_one_full_period() {
        let c = vec![cand("a", 5, 0.0), cand("b", 1, 0.0), cand("c", 1, 0.0)];
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        let seq: Vec<usize> = (0..7)
            .map(|_| sel.pick("weight", &c, &ctx).unwrap().expect("在席"))
            .collect();
        // 标准 SWRR 权重 5:1:1 前 7 次：A,A,B,A,C,A,A。
        assert_eq!(seq, vec![0, 0, 1, 0, 2, 0, 0]);
    }

    #[test]
    fn weight_member_resting_returns_when_back() {
        let mut c = vec![cand("a", 3, 0.0), cand("b", 1, 0.0)];
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        // b 休息中：只剩 a，每次都选 a。
        c[1].resting = true;
        for _ in 0..3 {
            assert_eq!(sel.pick("weight", &c, &ctx).unwrap(), Some(0));
        }
        // b 恢复：平滑加权重新参与，序列回到 3:1。
        c[1].resting = false;
        let seq: Vec<usize> = (0..8)
            .map(|_| sel.pick("weight", &c, &ctx).unwrap().expect("在席"))
            .collect();
        assert_eq!(seq, vec![0, 0, 1, 0, 0, 0, 1, 0]);
    }

    #[test]
    fn usage_picks_least_used_first() {
        let c = vec![cand("a", 1, 80.0), cand("b", 1, 10.0), cand("c", 1, 50.0)];
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        assert_eq!(sel.pick("usage", &c, &ctx).unwrap(), Some(1));
    }

    #[test]
    fn usage_urgent_lapsing_ahead_of_low_share() {
        // a 宽裕但临期积分 >=0.1；b 低水位；usage 中 a 应排在 b 前。
        let mut a = cand("a", 1, 20.0);
        a.lapsing = 0.5;
        let b = cand("b", 1, 92.0);
        let c = vec![a, b];
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        assert_eq!(sel.pick("usage", &c, &ctx).unwrap(), Some(0));
    }

    #[test]
    fn pace_picks_highest_left_per_hour() {
        let mut a = cand("a", 1, 20.0);
        a.pace = 1.2;
        let mut b = cand("b", 1, 20.0);
        b.pace = 0.4;
        let c = vec![a, b];
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        assert_eq!(sel.pick("pace", &c, &ctx).unwrap(), Some(0));
    }

    #[test]
    fn free_first_prefers_free_seat() {
        let mut paid = cand("paid", 1, 20.0);
        paid.free = false;
        let mut free = cand("free", 1, 20.0);
        free.free = true;
        let c = vec![paid, free];
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        assert_eq!(sel.pick("free", &c, &ctx).unwrap(), Some(1));
    }

    #[test]
    fn fast_prefers_lowest_estimate() {
        let mut a = cand("a", 1, 0.0);
        a.latency_ms = Some(300.0);
        a.tps = 40.0;
        let mut b = cand("b", 1, 0.0);
        b.latency_ms = Some(120.0);
        b.tps = 20.0;
        let c = vec![a, b];
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        // a 估算 300 + 200*1000/40 = 5300；b 估算 120 + 200*1000/20 = 10120 → a 更快。
        assert_eq!(sel.pick("fast", &c, &ctx).unwrap(), Some(0));
    }

    #[test]
    fn cheap_prefers_lowest_price_then_cache() {
        let mut a = cand("a", 1, 0.0);
        a.priced = true;
        a.cost_per_unit = 2.0;
        let mut b = cand("b", 1, 0.0);
        b.priced = true;
        b.cost_per_unit = 1.0;
        let c = vec![a, b];
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        assert_eq!(sel.pick("cheap", &c, &ctx).unwrap(), Some(1));
    }

    #[test]
    fn drain_stays_on_seat_until_spent() {
        let mut c = vec![cand("a", 1, 10.0), cand("b", 1, 10.0)];
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        assert_eq!(sel.pick("drain", &c, &ctx).unwrap(), Some(0));
        // 未耗尽：粘住 a。
        assert_eq!(sel.pick("drain", &c, &ctx).unwrap(), Some(0));
        // a 耗尽：转到 b。
        c[0].spent = true;
        assert_eq!(sel.pick("drain", &c, &ctx).unwrap(), Some(1));
    }

    #[test]
    fn pace_drain_picks_pace_winner_then_sticks() {
        let mut a = cand("a", 1, 20.0);
        a.pace = 0.3;
        let mut b = cand("b", 1, 20.0);
        b.pace = 1.5;
        let c = vec![a, b];
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        assert_eq!(sel.pick("pace-drain", &c, &ctx).unwrap(), Some(1));
        assert_eq!(sel.pick("pace-drain", &c, &ctx).unwrap(), Some(1));
    }

    #[test]
    fn expiring_prefers_free_seat_soonest_lost() {
        let mut free_a = cand("fa", 1, 20.0);
        free_a.free = true;
        free_a.reset_unix = Some(1_000);
        let mut free_b = cand("fb", 1, 20.0);
        free_b.free = true;
        free_b.reset_unix = Some(5_000);
        let paid = cand("paid", 1, 20.0);
        let c = vec![paid, free_b, free_a];
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        assert_eq!(sel.pick("expiring", &c, &ctx).unwrap(), Some(2));
    }

    #[test]
    fn free_cheap_free_then_cheapest_paid() {
        let mut free = cand("free", 1, 20.0);
        free.free = true;
        let mut paid_a = cand("pa", 1, 20.0);
        paid_a.priced = true;
        paid_a.cost_per_unit = 3.0;
        let mut paid_b = cand("pb", 1, 20.0);
        paid_b.priced = true;
        paid_b.cost_per_unit = 1.0;
        let c = vec![paid_a, paid_b, free];
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        // 免费席位先；付费里最便宜是 pb。
        assert_eq!(sel.pick("free-cheap", &c, &ctx).unwrap(), Some(2));
        let _ = sel.order_expiring(&c, &[0, 1], false);
    }

    #[test]
    fn fit_prefers_smallest_window_in_group() {
        let mut a = cand("a", 1, 20.0);
        a.window = 200_000;
        let mut b = cand("b", 1, 20.0);
        b.window = 64_000;
        let c = vec![a, b];
        let mut sel = StrategySelector::new();
        let ctx = StrategyContext::default();
        assert_eq!(sel.pick("fit", &c, &ctx).unwrap(), Some(1));
    }

    #[test]
    fn distinct_strategies_differ_on_same_pool() {
        // 同一候选集下，不同策略首选项必须能区分开（防止策略写错成同一个函数）。
        let mut a = cand("a", 3, 10.0);
        a.free = true;
        a.latency_ms = Some(500.0);
        a.tps = 10.0;
        a.cost_per_unit = 5.0;
        a.priced = true;
        let mut b = cand("b", 1, 40.0);
        b.latency_ms = Some(100.0);
        b.tps = 50.0;
        b.cost_per_unit = 1.0;
        b.priced = true;
        b.window = 32_000;
        let mut c = cand("c", 1, 80.0);
        c.pace = 1.0;
        let pool = vec![a, b, c];
        let ctx = StrategyContext::default();
        let picks: Vec<(&str, Option<usize>)> = [
            "order", "rotate", "usage", "pace", "weight", "free", "fast", "cheap",
            "drain", "pace-drain", "expiring", "free-cheap", "fit",
        ]
        .iter()
        .map(|s| (*s, StrategySelector::new().pick(s, &pool, &ctx).unwrap()))
        .collect();
        // free / expiring / free-cheap 都应优先免费席位 a。
        assert_eq!(picks.iter().find(|(s, _)| *s == "free").unwrap().1, Some(0));
        assert_eq!(picks.iter().find(|(s, _)| *s == "expiring").unwrap().1, Some(0));
        // cheap 选最便宜 b；fit 选窗口最小 b。
        assert_eq!(picks.iter().find(|(s, _)| *s == "cheap").unwrap().1, Some(1));
        assert_eq!(picks.iter().find(|(s, _)| *s == "fit").unwrap().1, Some(1));
        // fast 选估算更低的 b。
        assert_eq!(picks.iter().find(|(s, _)| *s == "fast").unwrap().1, Some(1));
    }
}
