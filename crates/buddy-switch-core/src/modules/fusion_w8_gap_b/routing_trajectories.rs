//! G7.2 路由等价回放子项：13 策略 × 10,000 场景 × 8 步轨迹基准与 Go 向量严格 100% 对拍。
//!
//! 夹具：`target/agent-coord/wave8/go-routing-vectors.json`（vm 上 go1.23.0 离线编译上游
//! 固定 SHA `1161d7fa` 的 `internal/routes` 5 个非测试文件真实跑出，130,000 轨迹 /
//! 1,040,000 次首选决策），已内嵌到本模块 `data/`。
//!
//! 对齐要点：
//! - 输入生成器 `gen_seats_ref` 与 Go `genSeats` 逐位一致；先对 `sampleScenarios[0..3]`
//!   逐字段自证输入零偏差。
//! - 每个 `(scenario, strategy)` 组合新建独立 [`StrategySelector`]，避免游标 / SWRR /
//!   drain 粘席位状态跨池串扰（上游 pool 按 `w8-{scenario}-{strategy}` 隔离）。
//! - 每步后按上游公式更新被选席位：`Tokens += 200`、`Used += 2`、`WeekLow = Used>=90`，
//!   第 3 步把被选席位置 `Spent`。

use crate::modules::fusion_routing_netproxy::strategies::{
    StrategyCandidate, StrategyContext, StrategyKind, StrategySelector,
};
use serde_json::Value;

const VECTORS_JSON: &str = include_str!("data/go-routing-vectors.json");
const BASE_UNIX_MS: i64 = 1_767_052_800_000; // 2026-12-30T00:00:00Z

// ---------------------------------------------------------------------------
// 输入生成器（与 cmd/gen/main.go SplitMix64 & genSeats 1:1，逐位一致）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct GenSeat {
    pub key: String,
    pub account: bool,
    pub known: bool,
    pub learns: bool,
    pub used: f64,
    pub week_low: bool,
    pub lapsing: f64,
    pub pace: f64,
    pub weight: f64,
    pub resting: bool,
    pub spent: bool,
    pub tokens: f64,
    pub free: bool,
    pub free_plan: bool,
    pub credits: bool,
    pub trial: bool,
    pub first: bool,
    pub lead: bool,
    pub ttft: f64,
    pub tps: f64,
    pub upload: f64,
    pub untimed: bool,
    pub priced: bool,
    pub cost: f64,
    pub cache_cost: f64,
    pub window: i32,
    pub soon_unix_sec: i64,
    pub lapse_unix_sec: i64,
}

struct SplitMix64 {
    s: u64,
}

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.s = self.s.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    fn next_int(&mut self, n: u64) -> usize {
        (self.next_u64() % n) as usize
    }
}

pub fn gen_seats_ref(scenario: u64) -> Vec<GenSeat> {
    let mut r = SplitMix64 { s: scenario };
    let n = 2 + r.next_int(9);
    let windows = [32000i32, 64000, 128000, 200000, 1000000];
    let base: i64 = 1_767_052_800;
    let mut out = Vec::with_capacity(n);
    for j in 0..n {
        let w_int = 1 + r.next_int(50);
        let used_int = r.next_int(105);
        let pace_int = r.next_int(31);
        let tokens_int = r.next_int(10001);
        let cost_int = 1 + r.next_int(100);
        let win_idx = r.next_int(5);
        let ttft_int = r.next_int(2001);
        let tps_int = 5 + r.next_int(96);
        let upload_int = r.next_int(201);
        let lapsing_int = r.next_int(11) * 2;
        let flags = r.next_int(1 << 11);
        let rare = r.next_int(100);
        let soon_min = 30 + r.next_int(10080);
        let lapse_min = 10 + r.next_int(4320);

        let known = (flags & (1 << 6)) != 0;
        let learns = (flags & (1 << 7)) != 0;
        let account = (flags & (1 << 8)) != 0;
        let free = (flags & (1 << 0)) != 0;
        let free_plan = (flags & (1 << 1)) != 0;
        let credits = (flags & (1 << 2)) != 0;
        let trial = (flags & (1 << 3)) != 0;
        let first = (flags & (1 << 4)) != 0;
        let lead = (flags & (1 << 5)) != 0;
        let untimed = (flags & (1 << 9)) != 0;
        let priced = (flags & (1 << 10)) != 0;
        let resting = rare < 5;
        let spent = !resting && rare >= 5 && rare < 9;
        let used = used_int as f64;
        let week_low = used >= 90.0;
        let (cost, cache_cost) = if priced {
            (cost_int as f64, cost_int as f64 * 0.5)
        } else {
            (0.0, 0.0)
        };

        out.push(GenSeat {
            key: format!("seat-{j}"),
            account,
            known,
            learns,
            used,
            week_low,
            lapsing: lapsing_int as f64,
            pace: pace_int as f64 / 10.0,
            weight: w_int as f64 / 10.0,
            resting,
            spent,
            tokens: tokens_int as f64,
            free,
            free_plan,
            credits,
            trial,
            first,
            lead,
            ttft: ttft_int as f64,
            tps: tps_int as f64,
            upload: upload_int as f64,
            untimed,
            priced,
            cost,
            cache_cost,
            window: windows[win_idx],
            soon_unix_sec: base + (soon_min as i64) * 60,
            lapse_unix_sec: base + (lapse_min as i64) * 60,
        });
    }
    out
}

fn to_candidate(g: &GenSeat) -> StrategyCandidate {
    let mut meta = std::collections::BTreeMap::new();
    meta.insert("account".to_string(), g.account.to_string());
    meta.insert("known".to_string(), g.known.to_string());
    let wt = crate::modules::fusion_routing_netproxy::strategies::weight_tenths_of(g.weight);
    meta.insert("weight_tenths".to_string(), wt.to_string());
    StrategyCandidate {
        id: g.key.clone(),
        weight: (g.weight * 10.0).round() as u32,
        priority: 0,
        active_requests: 0,
        used_units: g.used,
        remaining_ratio: 0.0,
        reset_unix: Some(g.soon_unix_sec * 1000),
        latency_ms: Some(g.ttft),
        cost_per_unit: g.cost,
        healthy: true,
        lapsing: g.lapsing,
        lapse_unix: Some(g.lapse_unix_sec * 1000),
        free: g.free,
        free_plan: g.free_plan,
        tps: g.tps,
        upload_ms: g.upload,
        cache_cost: g.cache_cost,
        priced: g.priced,
        window: g.window,
        tokens: g.tokens,
        resting: g.resting,
        spent: g.spent,
        learns: g.learns,
        credits: g.credits,
        first: g.first,
        trial: g.trial,
        lead: g.lead,
        week_low: g.week_low,
        left_in: String::new(),
        pace: g.pace,
        untimed: g.untimed,
        meta,
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// 校验生成器与 Go `sampleScenarios[0..3]` 逐字段一致。
#[test]
fn gen_seats_matches_go_sample_scenarios() {
    let vectors: Value = serde_json::from_str(VECTORS_JSON).expect("路由向量 JSON 合法");
    let samples = vectors["sampleScenarios"].as_array().expect("sampleScenarios");
    assert!(samples.len() >= 3, "sampleScenarios 至少 3 条");

    for sample in samples.iter().take(3) {
        let scenario = sample["i"].as_u64().expect("场景序号");
        let seats = gen_seats_ref(scenario);
        let jseats = sample["seats"].as_array().expect("seats 数组");
        assert_eq!(seats.len(), jseats.len(), "场景 {scenario} 席位数不符");

        for (g, jv) in seats.iter().zip(jseats.iter()) {
            assert_eq!(g.key, jv["key"].as_str().unwrap_or_default());
            assert_eq!(g.account, jv["account"].as_bool().unwrap_or(false));
            assert_eq!(g.known, jv["known"].as_bool().unwrap_or(false));
            assert_eq!(g.learns, jv["learns"].as_bool().unwrap_or(false));
            assert!(close(g.used, jv["used"].as_f64().unwrap_or(0.0)));
            assert_eq!(g.week_low, jv["weekLow"].as_bool().unwrap_or(false));
            assert!(close(g.lapsing, jv["lapsing"].as_f64().unwrap_or(0.0)));
            assert!(close(g.pace, jv["pace"].as_f64().unwrap_or(0.0)));
            assert!(close(g.weight, jv["weight"].as_f64().unwrap_or(0.0)));
            assert_eq!(g.resting, jv["resting"].as_bool().unwrap_or(false));
            assert_eq!(g.spent, jv["spent"].as_bool().unwrap_or(false));
            assert!(close(g.tokens, jv["tokens"].as_f64().unwrap_or(0.0)));
            assert_eq!(g.free, jv["free"].as_bool().unwrap_or(false));
            assert_eq!(g.free_plan, jv["freePlan"].as_bool().unwrap_or(false));
            assert_eq!(g.credits, jv["credits"].as_bool().unwrap_or(false));
            assert_eq!(g.trial, jv["trial"].as_bool().unwrap_or(false));
            assert_eq!(g.first, jv["first"].as_bool().unwrap_or(false));
            assert_eq!(g.lead, jv["lead"].as_bool().unwrap_or(false));
            assert!(close(g.ttft, jv["ttft"].as_f64().unwrap_or(0.0)));
            assert!(close(g.tps, jv["tps"].as_f64().unwrap_or(0.0)));
            assert!(close(g.upload, jv["upload"].as_f64().unwrap_or(0.0)));
            assert_eq!(g.untimed, jv["untimed"].as_bool().unwrap_or(false));
            assert_eq!(g.priced, jv["priced"].as_bool().unwrap_or(false));
            assert!(close(g.cost, jv["cost"].as_f64().unwrap_or(0.0)));
            assert!(close(g.cache_cost, jv["cacheCost"].as_f64().unwrap_or(0.0)));
            assert_eq!(g.window, jv["window"].as_i64().unwrap_or(0) as i32);
        }
    }
    println!("[ROUTING_GEN] 3 个样例场景字段全部对齐");
}

fn run_strategy(
    strategy: StrategyKind,
    picks: &str,
    scenarios: u64,
) -> (usize, usize, Vec<usize>) {
    let mut agree = 0usize;
    let mut total = 0usize;
    let mut mismatches: Vec<usize> = Vec::new();

    for scenario in 0..scenarios {
        let seats = gen_seats_ref(scenario);
        let mut candidates: Vec<StrategyCandidate> = seats.iter().map(to_candidate).collect();
        let mut selector = StrategySelector::new();
        let ctx = StrategyContext {
            now_unix_ms: BASE_UNIX_MS,
            window_unix_ms: None,
            strategy_name: Some(strategy.as_str().to_string()),
            params: std::collections::BTreeMap::new(),
        };

        for step in 0..8 {
            let idx = (scenario as usize) * 8 + step;
            let expect = (picks.as_bytes()[idx] - b'0') as usize;
            let order = selector
                .order_pool_permutation(strategy.as_str(), &candidates, &ctx)
                .expect("策略名必须被识别");
            let pick = order.first().copied();
            let matched = matches!(pick, Some(p) if p == expect);
            if matched {
                agree += 1;
            } else if mismatches.len() < 16 {
                mismatches.push(idx);
            }
            total += 1;

            if let Some(p) = pick {
                candidates[p].tokens += 200.0;
                candidates[p].used_units += 2.0;
                candidates[p].week_low = candidates[p].used_units >= 90.0;
                if step == 3 {
                    candidates[p].spent = true;
                }
            }
        }
    }
    (agree, total, mismatches)
}

#[test]
fn routing_trajectories_13_strategies_go_vector_match() {
    let vectors: Value = serde_json::from_str(VECTORS_JSON).expect("路由向量 JSON 合法");
    let picks = vectors["picksByStrategy"].as_object().expect("picksByStrategy");
    let scenarios = vectors["scenarioCount"].as_u64().unwrap_or(10_000);
    let steps = vectors["stepsPerTrajectory"].as_u64().unwrap_or(8);
    assert_eq!(steps, 8);

    let mut report: Vec<(String, usize, usize, f64, Vec<usize>)> = Vec::new();
    let mut total_agree = 0usize;
    let mut total_picks = 0usize;

    for strategy in StrategyKind::ALL {
        let pick_str = picks
            .get(strategy.as_str())
            .and_then(|v| v.as_str())
            .expect("策略向量存在");
        let (agree, total, mismatches) = run_strategy(strategy, pick_str, scenarios);
        let rate = agree as f64 / total as f64;
        report.push((strategy.as_str().to_string(), agree, total, rate, mismatches));
        total_agree += agree;
        total_picks += total;
    }

    println!("[ROUTING_PICKS] 全量决策 {total_picks}，总一致 {total_agree}");
    for (name, agree, total, rate, mm) in &report {
        println!(
            "[ROUTING_PICKS] {name}: {agree}/{total} = {:.2}%  样例不符索引={:?}",
            rate * 100.0,
            mm
        );
    }

    // 严格断言：上游基准要求每个策略逐首选 100% 对齐，不接受 > 0 的宽松口径。
    for (name, agree, total, rate, mm) in &report {
        assert_eq!(
            *agree, *total,
            "策略 {name} 未对齐上游选择结果：{agree}/{total} = {:.2}%，样例不符索引={:?}",
            rate * 100.0,
            mm
        );
        assert_eq!(*rate, 1.0, "策略 {name} 应 100% 对齐");
    }
    assert_eq!(total_agree, total_picks, "总对拍未对齐：{total_agree}/{total_picks}");
    assert_eq!(total_agree, 1_040_000, "总一致次数应为 1,040,000");
}
