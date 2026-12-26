//! 路由决策台账接线（方向 C2）。
//!
//! 把一次网关选号的**候选快照**（uid / 权重 / 是否排除 / 排除原因）与最终选中账号落进
//! core 模块 [`buddy_switch_core::modules::route_decision`] 的环形 JSONL。判定口径与
//! `relay::unavailable_reason` / 选号谓词保持同源，避免台账与实际选号说两套话。
//!
//! 本模块只做纯数据组装与落盘；不接触凭据，候选里也只带 uid / 权重 / 原因等元数据。

use std::collections::HashSet;

use buddy_switch_core::modules::route_decision::{
    self, DecisionCandidate, MiddlewareRecord, ModelFallback, RouteDecision, RouteDecisionLog,
};

use crate::pool::pick::weight_of_model;
use crate::pool::{PickPolicy, Pool, PoolEntryLike, RealmTag};

/// 一次选号要落盘的决策元数据（不含账号凭据）。
pub struct SelectionRecord {
    /// 链路追踪 id（缺省由调用方给空串；台账不据此反推身份）。
    pub trace_id: String,
    /// 决策时刻（毫秒，unix 时间戳）。
    pub ts: i64,
    /// 请求模型名（剥离 region 前缀后的裸名）。
    pub model: String,
    /// 选号策略名（`weighted` / `max_credits` / `random` / `sequential` / `pinned`）。
    pub policy: String,
    /// 是否命中会话粘性绑定。
    pub sticky: bool,
    /// 最终选中账号 uid；选不出号为 `None`。
    pub chosen: Option<String>,
    /// 是否触发过故障自动切换（failover）。
    pub failover: bool,
    /// 接入客户端绑定（统一网关 Key 的 `client`）；无绑定为 `None`。
    pub client: Option<String>,
    /// D3：模型主备回落记录；未回落为 `None`。
    pub model_fallback: Option<ModelFallback>,
    /// WP-A：本次请求中间件链审计记录（只记字段路径，不记值）；空链为空数组。
    pub middleware: Vec<MiddlewareRecord>,
}

/// 把池快照拼成候选快照：权重、是否排除、机器可读排除原因。
///
/// 排除判据与 `relay::unavailable_reason` 一致；realm 过滤在此单独成码。
#[allow(clippy::too_many_arguments)]
pub fn build_candidates(
    pool: &Pool,
    model: &str,
    now_ms: i64,
    realm: Option<RealmTag>,
    tried: &HashSet<String>,
    allowed: Option<&HashSet<String>>,
    max_in_flight: i64,
    max_in_flight_global: i64,
    policy: &PickPolicy,
) -> Vec<DecisionCandidate> {
    let entries: Vec<&crate::pool::PoolEntry> = pool.entries().collect();
    let max_credits = entries
        .iter()
        .map(|entry| entry.credits().max(0))
        .max()
        .unwrap_or(0);

    entries
        .into_iter()
        .map(|entry| {
            let uid = entry.uid().to_string();
            let weight = weight_of_model(entry, max_credits, now_ms, policy, model);

            let excluded_reason = candidate_reason(
                pool,
                entry,
                model,
                now_ms,
                realm,
                tried,
                allowed,
                max_in_flight,
                max_in_flight_global,
            );

            DecisionCandidate {
                uid,
                weight,
                excluded: excluded_reason.is_some(),
                reason: excluded_reason.map(str::to_string),
            }
        })
        .collect()
}

/// 返回首个不可用原因（机器可读码）；可用返回 `None`。
#[allow(clippy::too_many_arguments)]
fn candidate_reason(
    pool: &Pool,
    entry: &crate::pool::PoolEntry,
    model: &str,
    now_ms: i64,
    realm: Option<RealmTag>,
    tried: &HashSet<String>,
    allowed: Option<&HashSet<String>>,
    max_in_flight: i64,
    max_in_flight_global: i64,
) -> Option<&'static str> {
    if tried.contains(entry.uid()) {
        return Some(route_decision::reason::EXCLUDED);
    }
    if pool.is_excluded(entry.uid()) {
        return Some(route_decision::reason::EXCLUDED);
    }
    if !allowed.map(|set| set.contains(entry.uid())).unwrap_or(true) {
        return Some(route_decision::reason::ALLOWLIST_EXCLUDED);
    }
    if entry.realm().is_some() && realm.is_some() && entry.realm() != realm {
        return Some(route_decision::reason::REALM_MISMATCH);
    }
    if !entry.present_in_store() {
        return Some(route_decision::reason::NOT_IN_STORE);
    }
    if entry.needs_relogin() {
        return Some(route_decision::reason::NEEDS_RELOGIN);
    }
    if !entry.account_healthy(now_ms) {
        return Some(route_decision::reason::UNHEALTHY);
    }
    if !entry.healthy_for_request(now_ms, model) {
        return Some(route_decision::reason::COOLING);
    }
    let limit = match entry.realm() {
        Some(RealmTag::Global) if max_in_flight_global > 0 => max_in_flight_global,
        _ => max_in_flight,
    };
    if limit > 0 && entry.in_flight_now(now_ms) >= limit {
        return Some(route_decision::reason::IN_FLIGHT_FULL);
    }
    None
}

/// 组装决策记录并落盘到 `<home>/<scope>/route_decisions.jsonl`。
///
/// `keep` 为环形保留条数（`<= 0` 回落默认 200）；写失败只返回 `Err`，不写半截文件。
pub fn record_selection(
    log: &RouteDecisionLog,
    record: SelectionRecord,
    candidates: Vec<DecisionCandidate>,
) -> Result<(), String> {
    let decision = RouteDecision {
        trace_id: record.trace_id,
        ts: record.ts,
        model: record.model,
        policy: record.policy,
        sticky: record.sticky,
        chosen: record.chosen,
        candidates,
        failover: record.failover,
        client: record.client,
        model_fallback: record.model_fallback,
        // S0 新增可选字段（group / rules / middleware / stickyReason / privacyMasked /
        // failoverEvents）：接线由后续工作流（WS-3 / WP-A / WP-B）填充，这里默认空值。
        group: None,
        rules: Vec::new(),
        middleware: record.middleware,
        sticky_reason: None,
        privacy_masked: None,
        failover_events: Vec::new(),
    };
    log.append(decision)
}

/// 构造某作用域的台账（环形保留条数由调用方解析后传入）。
pub fn open_log(home: &std::path::Path, scope: &str, keep: usize) -> RouteDecisionLog {
    let path = route_decision::decision_file(home, scope);
    RouteDecisionLog::new(path, keep)
}

/// 读取最近 `n` 条决策记录（供前端 / 接口读取归因）。
///
/// `scope` 非空时只读该作用域的台账；为空时枚举 `<home>/*/route_decisions.jsonl`
/// 合并各作用域最近记录（前端请求日志不按作用域分家，归因视图也要跨域看最近选择）。
#[allow(clippy::unnecessary_sort_by)]
pub fn read_recent(home: &std::path::Path, scope: &str, n: usize) -> Vec<RouteDecision> {
    let mut records: Vec<RouteDecision> = Vec::new();
    let mut push_file = |path: &std::path::Path| {
        records.extend(
            RouteDecisionLog::new(path.to_path_buf(), route_decision::DEFAULT_ROUTE_LOG_KEEP)
                .read_last(n),
        );
    };

    if !scope.is_empty() {
        push_file(&route_decision::decision_file(home, scope));
    } else if let Ok(entries) = std::fs::read_dir(home) {
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let candidate = dir.join("route_decisions.jsonl");
            if candidate.is_file() {
                push_file(&candidate);
            }
        }
    }

    records.sort_by(|a, b| b.ts.cmp(&a.ts));
    records.truncate(n);
    records
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pool::{PoolConfig, RealmTag};
    use crate::timeutil;

    #[test]
    fn records_selection_with_candidates_to_jsonl() {
        let mut pool = Pool::new(PoolConfig::default());
        pool.upsert("ok", Some(RealmTag::Cn), "alpha");
        pool.upsert("cooling", Some(RealmTag::Cn), "beta");
        pool.set_credits("ok", 1000, 1000);
        pool.set_credits("cooling", 500, 500);

        let now = timeutil::now_ms();
        let allowed: Option<&HashSet<String>> = None;
        let tried = HashSet::new();
        let candidates = build_candidates(
            &pool,
            "m1",
            now,
            Some(RealmTag::Cn),
            &tried,
            allowed,
            10,
            10,
            &pool.decision_policy(),
        );
        assert_eq!(candidates.len(), 2);
        let chosen = candidates
            .iter()
            .find(|c| c.uid == "ok")
            .expect("ok 候选在列");
        assert!(!chosen.excluded);
        assert!(chosen.weight > 0.0);

        let home =
            std::env::temp_dir().join(format!("route-recording-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let log = open_log(&home, "workbuddy", 200);
        let record = SelectionRecord {
            trace_id: "t-1".into(),
            ts: now,
            model: "m1".into(),
            policy: "weighted".into(),
            sticky: false,
            chosen: Some("ok".into()),
            failover: false,
            client: None,
            model_fallback: None,
            middleware: Vec::new(),
        };
        record_selection(&log, record, candidates).expect("台账写入");

        let rows = read_recent(&home, "workbuddy", 10);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.chosen.as_deref(), Some("ok"));
        assert_eq!(row.candidates.len(), 2);
        assert!(row.candidates.iter().any(|c| c.uid == "cooling"));
        assert_eq!(row.trace_id, "t-1");
        // 空 scope = 跨作用域合并最近记录：同一文件也应被枚举到。
        let all = read_recent(&home, "", 10);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].chosen.as_deref(), Some("ok"));
        let _ = std::fs::remove_dir_all(&home);
    }

    /// ★ R3-3：绑定了 `client` 的 Key，其决策台账记录必须带 client 且能读回；
    /// 旧台账（缺 `client` 字段）按 `None` 兼容读入，不报错。
    #[test]
    fn bound_client_is_recorded_and_read_back_compatibly() {
        let now = timeutil::now_ms();
        let home =
            std::env::temp_dir().join(format!("route-recording-client-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let log = open_log(&home, "unified", 200);

        let record = SelectionRecord {
            trace_id: "t-client".into(),
            ts: now,
            model: "m1".into(),
            policy: "weighted".into(),
            sticky: false,
            chosen: Some("uid-1".into()),
            failover: false,
            client: Some("claude-code".into()),
            model_fallback: None,
            middleware: Vec::new(),
        };
        record_selection(&log, record, Vec::new()).expect("台账写入");

        let rows = read_recent(&home, "unified", 10);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].client.as_deref(), Some("claude-code"));

        // 旧数据：序列化的行里没有 `client` 字段 ⇒ 反序列化回落 `None`。
        let old_line = serde_json::json!({
            "traceId": "t-old",
            "ts": now,
            "model": "m1",
            "policy": "weighted",
            "sticky": false,
            "chosen": "uid-0",
            "candidates": [],
            "failover": false,
        })
        .to_string();
        let old: RouteDecision = serde_json::from_str(&old_line).expect("旧台账应兼容读入");
        assert!(old.client.is_none());

        let _ = std::fs::remove_dir_all(&home);
    }
}
