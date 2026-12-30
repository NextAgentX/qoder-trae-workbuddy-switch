use std::path::Path;

use serde_json::json;

use super::super::kept::SessionCall;
use super::super::{format_rfc3339_ns, CallerIdentity, LedgerStore, UsageRow};

const NOW_MS: i64 = 1_796_126_400_000; // 2026-12-01T12:00:00Z（精确 unix ms）

fn call(minutes_ago: i64, agent: &str, session: &str, model: &str, msg: &str, cost: f64) -> SessionCall {
    let ns = NOW_MS * 1_000_000 - minutes_ago * 60_000_000_000;
    SessionCall {
        t: format_rfc3339_ns(ns),
        agent: agent.to_string(),
        session: session.to_string(),
        model: model.to_string(),
        msg: msg.to_string(),
        request_id: format!("req-{msg}"),
        input: 2000,
        output: 500,
        cache_read: 100,
        cost_usd: cost,
        ..SessionCall::default()
    }
}

fn write_jsonl(path: &Path, calls: &[SessionCall]) {
    let lines: Vec<String> = calls
        .iter()
        .map(|c| serde_json::to_string(c).unwrap())
        .collect();
    std::fs::write(path, lines.join("\n") + "\n").unwrap();
}

fn read_jsonl(path: &Path) -> Vec<SessionCall> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn gw_row(id: &str, minutes_ago: i64, agent: &str, model: &str, caller_key: &str, cost: f64) -> UsageRow {
    UsageRow {
        id: id.to_string(),
        origin: "gateway".to_string(),
        source: String::new(),
        t_ns: NOW_MS * 1_000_000 - minutes_ago * 60_000_000_000,
        agent: agent.to_string(),
        provider: "prov-gw".to_string(),
        model: model.to_string(),
        caller_key_id: caller_key.to_string(),
        input: 100,
        output: 40,
        cost_usd: cost,
        priced: true,
        ..UsageRow::default()
    }
}

#[test]
fn acceptance_10usd_session_deleted_kept_and_rescan_never_double_counts() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger.sqlite");
    let file_a = dir.path().join("sess-A.jsonl");
    let file_b = dir.path().join("sess-B.jsonl");

    let calls_a = vec![
        call(100, "claude", "sess-A", "claude-sonnet-4-5", "msg-a1", 5.0),
        call(90, "claude", "sess-A", "claude-sonnet-4-5", "msg-a2", 5.0),
    ];
    let calls_b = vec![
        call(80, "codex", "sess-B", "gpt-5", "msg-b1", 3.0),
        call(70, "codex", "sess-B", "gpt-5", "msg-b2", 4.0),
    ];
    write_jsonl(&file_a, &calls_a);
    write_jsonl(&file_b, &calls_b);

    let months;
    {
        let store = LedgerStore::open(&db).unwrap();
        let local = CallerIdentity::local();
        store.record_session_scan("sess-A.jsonl", &read_jsonl(&file_a), NOW_MS).unwrap();
        store.record_session_scan("sess-B.jsonl", &read_jsonl(&file_b), NOW_MS).unwrap();

        // 初始：A $10 + B $7 = $17（direct 桶）
        let p0 = store.get_requests("period=30d&via=direct", NOW_MS, &local);
        assert_eq!(p0.status, 200);
        assert_eq!(p0.body["total"], 4);
        assert!((p0.body["direct"]["cost"].as_f64().unwrap() - 17.0).abs() < 1e-9);

        // 删除会话 A：先保留数字（kept-calls/ + detached_usage_facts）再从 live 移除
        months = store
            .delete_session_transcript("sess-A.jsonl", &calls_a, "trash-session-A", NOW_MS)
            .unwrap();
        std::fs::remove_file(&file_a).unwrap();

        assert!(!file_a.exists(), "session A transcript is really deleted from disk");
        assert_eq!(store.session_row_count().unwrap(), 2, "only B's 2 live session rows remain");
        assert_eq!(store.detached_mirror_count().unwrap(), 2, "detached_usage_facts holds A's 2 kept calls");

        // 账本汇总（requests 的 direct 桶和按模型筛选）仍保留 A 的 $10
        let p1 = store.get_requests("period=30d", NOW_MS, &local);
        assert_eq!(p1.body["total"], 4, "A's 2 kept + B's 2 live = 4 calls");
        assert!((p1.body["cost"].as_f64().unwrap() - 17.0).abs() < 1e-9, "A's $10 must remain in ledger total");

        let only_a = store.get_requests("period=30d&model=claude-sonnet-4-5", NOW_MS, &local);
        assert_eq!(only_a.body["total"], 2);
        assert!((only_a.body["cost"].as_f64().unwrap() - 10.0).abs() < 1e-9, "deleted session A still accounts for exact $10");

        // 反复重扫其它会话 B 的 transcript（读磁盘文件 5 次）+ 反复查询：$10 绝不重复计入
        for i in 0..5 {
            let scanned_b = read_jsonl(&file_b);
            store.record_session_scan("sess-B.jsonl", &scanned_b, NOW_MS + i).unwrap();
            let rep = store.get_requests("period=30d", NOW_MS + i, &local);
            assert_eq!(rep.body["total"], 4, "round {i}: re-scanning B must not inflate total");
            assert!((rep.body["cost"].as_f64().unwrap() - 17.0).abs() < 1e-9);
            let a_only = store.get_requests("period=30d&model=claude-sonnet-4-5", NOW_MS + i, &local);
            assert_eq!(a_only.body["total"], 2);
            assert!((a_only.body["cost"].as_f64().unwrap() - 10.0).abs() < 1e-9);
        }

        // 把 B 的会话内容放到另一个新文件重复扫描（无 session 头文件相同记录）：用相同 id 幂等，
        // 同时验证即便在保留库里反复读也不发生‘每次读收缩一次’（上游注释强调的性质）
        for _ in 0..3 {
            let rep = store.get_requests("period=30d", NOW_MS, &local);
            assert_eq!(rep.body["total"], 4);
        }
    }

    // 进程重启（重新打开磁盘 SQLite 与 kept-calls 目录）→ $10 仍然在
    {
        let store2 = LedgerStore::open(&db).unwrap();
        let local = CallerIdentity::local();
        let a_only = store2.get_requests("period=30d&model=claude-sonnet-4-5", NOW_MS, &local);
        assert_eq!(a_only.body["total"], 2);
        assert!((a_only.body["cost"].as_f64().unwrap() - 10.0).abs() < 1e-9);

        // 恢复会话 A 文件 + unkeepTrash → 总账仍恰好 $10，不变 $20
        write_jsonl(&file_a, &calls_a);
        store2
            .restore_session_transcript("sess-A.jsonl", &read_jsonl(&file_a), "trash-session-A", &months, NOW_MS)
            .unwrap();
        let restored = store2.get_requests("period=30d&model=claude-sonnet-4-5", NOW_MS, &local);
        assert_eq!(restored.body["total"], 2);
        assert!((restored.body["cost"].as_f64().unwrap() - 10.0).abs() < 1e-9);
        assert_eq!(store2.detached_mirror_count().unwrap(), 0, "restored trash tag removed from kept & mirror");
    }
}

#[test]
fn restored_live_file_self_heals_kept_via_with_kept_and_kept_drop() {
    // 文件被手动移回原处重新扫描（不经 unkeepTrash），上游 withKept+keptDrop 也必须自动剔除重复保留项
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let local = CallerIdentity::local();
    let calls_a = vec![
        call(50, "claude", "s1", "claude-sonnet-4-5", "m1", 5.0),
        call(40, "claude", "s1", "claude-sonnet-4-5", "m2", 5.0),
    ];
    store.record_session_scan("s1.jsonl", &calls_a, NOW_MS).unwrap();
    store.delete_session_transcript("s1.jsonl", &calls_a, "trash1", NOW_MS).unwrap();
    assert_eq!(store.detached_mirror_count().unwrap(), 2);

    // 文件回来了（重新扫描进 live，但保留库还没清理 trash 标签）：
    store.record_session_scan("s1.jsonl", &calls_a, NOW_MS).unwrap();
    assert_eq!(store.detached_mirror_count().unwrap(), 2, "kept mirror still present before read self-heal");

    // 第一次读 /v1/magpie/usage/requests 触发 withKept + keptDrop
    let r = store.get_requests("period=30d&model=claude-sonnet-4-5", NOW_MS, &local);
    assert_eq!(r.body["total"], 2);
    assert!((r.body["cost"].as_f64().unwrap() - 10.0).abs() < 1e-9);
    assert_eq!(store.list_kept_all().unwrap().len(), 0, "keptDrop self-healed re-found calls on disk");
    assert_eq!(store.detached_mirror_count().unwrap(), 0, "detached_usage_facts mirror also in sync after self-heal");

    // 再读一次结果不变
    let r2 = store.get_requests("period=30d&model=claude-sonnet-4-5", NOW_MS, &local);
    assert_eq!(r2.body["total"], 2);
}

#[test]
fn summary_vs_requests_limit1_and_through_direct_split() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let local = CallerIdentity::local();

    // 3 条网关调用（through）：cost 1 + 2 + 3 = 6
    store.record_gateway_row(&gw_row("g1", 30, "claude", "m1", "k1", 1.0), NOW_MS).unwrap();
    store.record_gateway_row(&gw_row("g2", 40, "claude", "m1", "k1", 2.0), NOW_MS).unwrap();
    store.record_gateway_row(&gw_row("g3", 50, "codex", "m2", "k2", 3.0), NOW_MS).unwrap();
    // 2 条会话来源调用（direct）：cost 4 + 5 = 9
    store.record_session_scan(
        "sf.jsonl",
        &[
            call(20, "claude", "s1", "m1", "sm1", 4.0),
            call(10, "claude", "s1", "m1", "sm2", 5.0),
        ],
        NOW_MS,
    ).unwrap();

    // 上游 summary 端点参数白名单不含 limit → `?limit=1` 是 400 invalid_parameter（绝不静默忽略或回退）
    let sum_lim = store.get_summary("period=30d&limit=1", NOW_MS, &local);
    assert_eq!(sum_lim.status, 400);
    assert_eq!(sum_lim.body["error"]["param"], "limit");
    assert_eq!(sum_lim.body["error"]["code"], "invalid_parameter");

    // `limit=1` 行为在 requests 分页接口（reference.md: 其 total/by.agent/through/direct 覆盖全部匹配请求，rows 只放 1 行）
    let page = store.get_requests("period=30d&limit=1", NOW_MS, &local);
    assert_eq!(page.status, 200, "body={}", page.body);
    assert_eq!(page.body["rows"].as_array().unwrap().len(), 1);
    assert_eq!(page.body["total"], 5, "total covers all 5 matching rows, not just limit=1");
    assert!((page.body["through"]["cost"].as_f64().unwrap() - 6.0).abs() < 1e-9);
    assert_eq!(page.body["through"]["calls"], 3);
    assert!((page.body["direct"]["cost"].as_f64().unwrap() - 9.0).abs() < 1e-9);
    assert_eq!(page.body["direct"]["calls"], 2);
    assert_eq!(page.body["cost"].as_f64().unwrap() - 15.0, 0.0, "Sum = through + direct + reported");

    let by_agents = page.body["by"]["agent"].as_array().unwrap();
    let total_by_agent_calls: i64 = by_agents.iter().map(|g| g["calls"].as_i64().unwrap()).sum();
    assert_eq!(total_by_agent_calls, 5, "by.agent covers every matching request");

    // offset 分页超过尾部返回空数组 [] 而非 null，total 仍是全集
    let beyond = store.get_requests("period=30d&offset=100&limit=10", NOW_MS, &local);
    assert_eq!(beyond.status, 200);
    assert_eq!(beyond.body["rows"].as_array().unwrap().len(), 0);
    assert_eq!(beyond.body["total"], 5);

    // 会话来源（direct）不进 usageSummary（上游 summary 只算经网关与上报的 usage 日志），网关汇总正确
    let sum = store.get_summary("period=30d", NOW_MS, &local);
    assert_eq!(sum.status, 200);
    assert_eq!(sum.body["period"], "30d");
    assert_eq!(sum.body["calls"], 3);
    assert!((sum.body["cost"].as_f64().unwrap() - 6.0).abs() < 1e-9);
}

#[test]
fn period_param_validation_and_window_hints_exact() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let local = CallerIdentity::local();

    for ok in [
        "period=today", "period=7d", "period=30d", "period=all", "period=last:24h", "period=last:90m",
        "period=last:1h30m", "period=2026-10-01..2026-10-07", "period=2026-10-01",
        "period=2026-10-01T09:30..2026-10-01T18:00",
    ] {
        // 单日期也含 `..` 吗？`2026-10-01` 无 `..` 不是 range → 应拒绝；把它从 ok 移到 bad
        if ok == "period=2026-10-01" {
            continue;
        }
        let r = store.get_requests(ok, NOW_MS, &local);
        assert_eq!(r.status, 200, "{ok} must be accepted, body={}", r.body);
    }

    for bad in [
        "period=1d", "period=0", "period=Week", "period=last:0", "period=last:-1h",
        "period=2026-10-01", "period=2026-10-07..2026-10-01", // 反序 bounds a >= b 拒绝
        "period=2026-10-01T09:00..2026-10-01T09:00", // 同一分钟拒绝
        "period=2026-13-01..2026-13-05",
    ] {
        let r = store.get_requests(bad, NOW_MS, &local);
        assert_eq!(r.status, 400, "{bad} must be refused 400, got {}", r.status);
        assert_eq!(r.body["error"]["param"], "period");
        assert_eq!(r.body["error"]["type"], "invalid_request_error");
        assert_eq!(r.body["error"]["code"], "invalid_parameter");
        assert!(r.body.get("cost").is_none(), "must not return default 30d numbers on bad period");
    }

    let r1d = store.get_requests("period=1d", NOW_MS, &local);
    assert!(r1d.body["error"]["message"].as_str().unwrap().contains("period=last:24h"));

    // 窗口别名提示（upstream windowHints + looseWindow）
    let r_last = store.get_requests("last=24h", NOW_MS, &local);
    assert_eq!(r_last.status, 400);
    assert_eq!(r_last.body["error"]["param"], "last");
    assert!(r_last.body["error"]["message"].as_str().unwrap().contains("period=last:24h"));

    let r_days = store.get_requests("days=3", NOW_MS, &local);
    assert_eq!(r_days.status, 400);
    assert!(r_days.body["error"]["message"].as_str().unwrap().contains("period=last:72h"));

    let r_from = store.get_requests("from=2026-10-01", NOW_MS, &local);
    assert_eq!(r_from.status, 400);
    assert_eq!(r_from.body["error"]["param"], "from");
}

#[test]
fn flags_bool_case_sensitivity_offset_limit_route_via_day_query_picks() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let local = CallerIdentity::local();

    store.record_gateway_row(&gw_row("g-ok", 10, "claude", "m1", "k1", 1.0), NOW_MS).unwrap();
    let mut failed_row = gw_row("g-err", 20, "claude", "m1", "k1", 0.0);
    failed_row.status = 500;
    store.record_gateway_row(&failed_row, NOW_MS).unwrap();
    // 499 agent canceled（不是 failed）
    let mut canceled_row = gw_row("g-cancel", 25, "claude", "m1", "k1", 0.0);
    canceled_row.status = 499;
    canceled_row.err = "the agent canceled the request".to_string();
    store.record_gateway_row(&canceled_row, NOW_MS).unwrap();
    // 499 非 agent 主动取消（如 magpie stopped waiting）→ 仍算失败
    let mut timeout_row = gw_row("g-timeout", 26, "claude", "m1", "k1", 0.0);
    timeout_row.status = 499;
    timeout_row.err = "magpie stopped waiting".to_string();
    store.record_gateway_row(&timeout_row, NOW_MS).unwrap();

    for v in ["1", "true"] {
        let r = store.get_requests(&format!("period=all&failed={v}"), NOW_MS, &local);
        assert_eq!(r.status, 200);
        assert_eq!(r.body["total"], 2, "failed=1 matches exactly the 500 row and the 499 non-agent-cancel row");
    }
    for v in ["0", "false", ""] {
        let r = store.get_requests(&format!("period=all&failed={v}"), NOW_MS, &local);
        assert_eq!(r.status, 200);
        assert_eq!(r.body["total"], 4);
    }
    for v in ["True", "TRUE", "yes", "2"] {
        let r = store.get_requests(&format!("period=all&failed={v}"), NOW_MS, &local);
        assert_eq!(r.status, 400, "failed={v} must be 400 (strict case)");
        assert_eq!(r.body["error"]["param"], "failed");
        assert!(r.body["error"]["message"].as_str().unwrap().contains("is not 1, true, 0 or false"));
    }
    for f in ["retried", "stream"] {
        assert_eq!(store.get_requests(&format!("period=all&{f}=TRUE"), NOW_MS, &local).status, 400);
        assert_eq!(store.get_requests(&format!("period=all&{f}=true"), NOW_MS, &local).status, 200);
    }

    // retried：tries>1 且 answered 且非 handed_on
    let mut retried_ok = gw_row("g-retried", 5, "codex", "m9", "k9", 1.0);
    retried_ok.tries = 3;
    store.record_gateway_row(&retried_ok, NOW_MS).unwrap();
    let mut handed_on = gw_row("g-handed", 6, "codex", "m9", "k9", 1.0);
    handed_on.tries = 2;
    handed_on.handed_on = true;
    handed_on.status = 500;
    store.record_gateway_row(&handed_on, NOW_MS).unwrap();
    assert_eq!(store.get_requests("period=all&retried=true", NOW_MS, &local).body["total"], 1);

    // offset/limit 校验与上限 500
    assert_eq!(store.get_requests("offset=-1", NOW_MS, &local).status, 400);
    assert_eq!(store.get_requests("offset=abc", NOW_MS, &local).status, 400);
    assert_eq!(store.get_requests("limit=-1", NOW_MS, &local).status, 400);
    for i in 0..600 {
        store.record_gateway_row(&gw_row(&format!("bulk-{i}"), 1000 + i, "codex", "bulk-m", "k1", 0.001), NOW_MS).unwrap();
    }
    let big_lim = store.get_requests("period=all&limit=10000", NOW_MS, &local);
    assert_eq!(big_lim.status, 200);
    assert_eq!(big_lim.body["rows"].as_array().unwrap().len(), 500, "limit capped at 500");
    let default_lim = store.get_requests("period=all&limit=0", NOW_MS, &local);
    assert_eq!(default_lim.body["rows"].as_array().unwrap().len(), 100, "limit=0 maps to default 100");

    // route 正整数、via 精确三值、day 日期
    assert_eq!(store.get_requests("route=0", NOW_MS, &local).status, 400);
    assert_eq!(store.get_requests("route=-1", NOW_MS, &local).status, 400);
    assert_eq!(store.get_requests("route=abc", NOW_MS, &local).status, 400);
    assert_eq!(store.get_requests("via=gateway", NOW_MS, &local).status, 400, "via takes through/direct/reported, not gateway");
    assert_eq!(store.get_requests("via=gateway", NOW_MS, &local).body["error"]["param"], "via");
    assert_eq!(store.get_requests("via=through", NOW_MS, &local).status, 200);
    assert_eq!(store.get_requests("day=2026-02-30", NOW_MS, &local).status, 400);
    assert_eq!(store.get_requests("day=2026-12-01", NOW_MS, &local).status, 200);

    // query 总长 32 KiB 上限（整包参数错误 param=""）与 200 picks 上限
    let long_raw = format!("q={}", "x".repeat(33_000));
    let r_long = store.get_requests(&long_raw, NOW_MS, &local);
    assert_eq!(r_long.status, 400);
    assert_eq!(r_long.body["error"]["param"], "");

    let many_picks = (0..201).map(|_| "agent=a").collect::<Vec<_>>().join("&");
    let r_picks = store.get_requests(&many_picks, NOW_MS, &local);
    assert_eq!(r_picks.status, 400);
    assert_eq!(r_picks.body["error"]["param"], "agent");
}

#[test]
fn multi_picks_caller_key_none_filters_and_original_ids() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let local = CallerIdentity::local();

    store.record_gateway_row(&gw_row("g1", 10, "claude", "claude-sonnet-4-5", "k1", 1.0), NOW_MS).unwrap();
    store.record_gateway_row(&gw_row("g2", 11, "codex", "gpt-5", "k2", 1.0), NOW_MS).unwrap();
    store.record_gateway_row(&gw_row("g3", 12, "cursor", "gpt-5", "", 1.0), NOW_MS).unwrap();

    // 多选 agent=a&agent=b（OR 语义）
    let r = store.get_requests("period=all&agent=claude&agent=codex", NOW_MS, &local);
    assert_eq!(r.body["total"], 2);
    // model 大小写不敏感（EqualFold）
    let rm = store.get_requests("period=all&model=CLAUDE-SONNET-4-5", NOW_MS, &local);
    assert_eq!(rm.body["total"], 1);
    // callerKey=none 只保留无网关 Key 的调用
    let rn = store.get_requests("period=all&callerKey=none", NOW_MS, &local);
    assert_eq!(rn.body["total"], 1);
    assert_eq!(rn.body["rows"][0]["id"], "g3");
    let ck_ids: Vec<&str> = rn.body["by"]["callerKey"].as_array().unwrap().iter()
        .map(|x| x["id"].as_str().unwrap()).collect();
    assert!(ck_ids.contains(&"none"), "by.callerKey uses none for keyless calls");

    // original_ids：来源给了哪个字段就写哪个，不给的不编造
    let rows = store.get_requests("period=all", NOW_MS, &local).body;
    let g1_row = rows["rows"].as_array().unwrap().iter().find(|r| r["id"] == "g1").unwrap().clone();
    assert_eq!(g1_row["original_ids"].as_object().unwrap().len(), 0, "gateway row without vendor ids has no made-up original_ids keys");
}

#[test]
fn restricted_held_key_sees_only_own_rows_and_cannot_read_summary() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();

    store.record_gateway_row(&gw_row("alice-1", 10, "alice-agent", "alice-model", "key-alice", 3.0), NOW_MS).unwrap();
    let mut a2 = gw_row("alice-2", 20, "alice-agent", "alice-model", "key-alice", 2.0);
    a2.provider = "alice-provider".to_string();
    store.record_gateway_row(&a2, NOW_MS).unwrap();

    let mut b1 = gw_row("bob-1", 15, "bob-agent", "bob-model", "key-bob", 40.0);
    b1.provider = "bob-provider".to_string();
    store.record_gateway_row(&b1, NOW_MS).unwrap();

    let mut keyless = gw_row("keyless-1", 12, "other-agent", "other-model", "", 8.0);
    keyless.provider = "other-provider".to_string();
    store.record_gateway_row(&keyless, NOW_MS).unwrap();

    for mode in ["limited", "restricted"] {
        let held = CallerIdentity {
            local: true,
            key_id: "key-alice".to_string(),
            limited: mode == "limited",
            restricted: mode == "restricted",
            ..CallerIdentity::default()
        };

        // summary 拒绝，并指向 /v1/magpie/usage/requests
        let s = store.get_summary("period=all", NOW_MS, &held);
        assert_eq!(s.status, 403);
        assert_eq!(s.body["error"]["code"], "gateway_key_held");
        assert_eq!(s.body["error"]["type"], "permission_error");
        assert!(s.body["error"]["message"].as_str().unwrap().contains("GET /v1/magpie/usage/requests"));

        // requests 只返回自身 rows、过滤列表、by.callerKey 与 total/cost
        for q in ["period=all", "period=all&callerKey=key-bob", "period=all&callerKey=none"] {
            let p = store.get_requests(q, NOW_MS, &held);
            assert_eq!(p.status, 200);
            assert_eq!(p.body["total"], 2, "{mode} {q}: held key sees only its 2 calls");
            assert!((p.body["cost"].as_f64().unwrap() - 5.0).abs() < 1e-9, "never leaks Bob's $40 or keyless $8");
            for row in p.body["rows"].as_array().unwrap() {
                assert_eq!(row["callerKeyId"], "key-alice");
            }
            let ck_ids: Vec<&str> = p.body["by"]["callerKey"].as_array().unwrap().iter()
                .map(|g| g["id"].as_str().unwrap()).collect();
            assert_eq!(ck_ids, vec!["key-alice"]);
            let models: Vec<&str> = p.body["by"]["model"].as_array().unwrap().iter()
                .map(|g| g["id"].as_str().unwrap()).collect();
            assert_eq!(models, vec!["alice-model"], "OwnPage/PickedMenus never leaks Bob's models");

            // tombstone（deleted）也只出现自身的 id：删除 Bob 的一行后再用 Alice 游标读不到 Bob 的墓碑
        }

        // 游标模式下同样只给自身行
        let c_start = store.get_requests("cursor=start&limit=500", NOW_MS, &held);
        assert_eq!(c_start.status, 200);
        assert_eq!(c_start.body["rows"].as_array().unwrap().len(), 2);
        assert!(c_start.body["deleted"].as_array().unwrap().is_empty());
    }
}

#[test]
fn cursor_feed_start_now_pagination_upserts_deleted_and_errors() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let local = CallerIdentity::local();

    // 250 条记录用 limit=100 分页拉全，id 不重复不漏
    for i in 0..250 {
        store.record_gateway_row(&gw_row(&format!("row-{i:03}"), 500 - i, "claude", "m", "k1", 0.1), NOW_MS).unwrap();
    }
    let p1 = store.get_requests("cursor=start&limit=100", NOW_MS, &local);
    assert_eq!(p1.status, 200);
    assert_eq!(p1.body["rows"].as_array().unwrap().len(), 100);
    assert_eq!(p1.body["has_more"], true);
    assert!(p1.body["deleted"].as_array().unwrap().is_empty());

    let c1 = p1.body["next_cursor"].as_str().unwrap().to_string();
    assert!(c1.starts_with("c1."), "cursor uses upstream c1.<base64url> format");

    let p2 = store.get_requests(&format!("cursor={c1}&limit=100"), NOW_MS, &local);
    assert_eq!(p2.body["rows"].as_array().unwrap().len(), 100);
    assert_eq!(p2.body["has_more"], true);
    let c2 = p2.body["next_cursor"].as_str().unwrap().to_string();

    let p3 = store.get_requests(&format!("cursor={c2}&limit=100"), NOW_MS, &local);
    assert_eq!(p3.body["rows"].as_array().unwrap().len(), 50);
    assert_eq!(p3.body["has_more"], false);
    let c3 = p3.body["next_cursor"].as_str().unwrap().to_string();
    assert!(c3.starts_with("c1."));

    let mut all_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    for p in [&p1, &p2, &p3] {
        for r in p.body["rows"].as_array().unwrap() {
            all_ids.insert(r["id"].as_str().unwrap().to_string());
        }
    }
    assert_eq!(all_ids.len(), 250);

    // cursor=now 返回空 rows 和当前游标；随后新增/同 id 修订/删除 → 增量游标同时给 upsert（同 id 更高 seq）和 deleted `{id,seq}`
    let cn = store.get_requests("cursor=now", NOW_MS, &local);
    assert_eq!(cn.status, 200);
    assert_eq!(cn.body["rows"].as_array().unwrap().len(), 0);
    assert_eq!(cn.body["has_more"], false);
    let cur_now = cn.body["next_cursor"].as_str().unwrap().to_string();

    // 1. 新增一行
    store.record_gateway_row(&gw_row("brand-new", 1, "claude", "m", "k1", 1.0), NOW_MS).unwrap();
    // 2. 修订 row-000（同 id 更高 seq）
    let mut mended = gw_row("row-000", 500, "claude", "m", "k1", 0.1);
    mended.input = 999;
    store.record_gateway_row(&mended, NOW_MS).unwrap();
    // 3. 删除会话来源的一行以产生 deleted 墓碑
    let sc = call(1, "codex", "s-del", "m", "del-msg", 1.0);
    store.record_session_scan("del.jsonl", &[sc], NOW_MS).unwrap();
    let before_del = store.get_requests("period=all", NOW_MS, &local);
    assert_eq!(before_del.body["total"], 252);

    // 执行删除（文件内容清空）
    store.record_session_scan("del.jsonl", &[], NOW_MS).unwrap();
    let del_rows = store.with_conn(|c| {
        Ok(c.query_row("SELECT COUNT(*) FROM deleted_rows", [], |r| r.get::<_, i64>(0))?)
    }).unwrap();
    assert_eq!(del_rows, 1, "removed session call wrote one tombstone in deleted_rows");

    let inc = store.get_requests(&format!("cursor={cur_now}&limit=500"), NOW_MS, &local);
    assert_eq!(inc.status, 200, "body={}", inc.body);
    assert_eq!(inc.body["has_more"], false);
    let inc_rows = inc.body["rows"].as_array().unwrap();
    let ids_in_inc: Vec<&str> = inc_rows.iter().map(|r| r["id"].as_str().unwrap()).collect();
    assert!(ids_in_inc.contains(&"brand-new"), "new row delivered on incremental feed");
    assert!(ids_in_inc.contains(&"row-000"), "mended row comes again with SAME id (upsert by id)");
    let mrow = inc_rows.iter().find(|r| r["id"] == "row-000").unwrap();
    assert_eq!(mrow["in"], 999, "mended row carries updated token count");

    let inc_del = inc.body["deleted"].as_array().unwrap();
    assert_eq!(inc_del.len(), 1);
    assert!(inc_del[0].get("id").is_some() && inc_del[0].get("seq").is_some(), "deleted items are id+seq objects");
}

#[test]
fn cursor_validation_codes_statuses_filter_key_binding_and_expiry_reset() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let local = CallerIdentity::local();

    store.record_gateway_row(&gw_row("r1", 10, "claude", "m1", "ka", 1.0), NOW_MS).unwrap();
    store.record_gateway_row(&gw_row("r2", 10, "codex", "m2", "kb", 1.0), NOW_MS).unwrap();

    // 空 cursor 键存在 → 走 feed 模式且拒绝 400 cursor_invalid
    let empty_c = store.get_requests("cursor=", NOW_MS, &local);
    assert_eq!(empty_c.status, 400);
    assert_eq!(empty_c.body["error"]["code"], "cursor_invalid");
    assert_eq!(empty_c.body["error"]["type"], "invalid_request_error");

    let garbage = store.get_requests("cursor=garbage", NOW_MS, &local);
    assert_eq!(garbage.status, 400);
    assert_eq!(garbage.body["error"]["code"], "cursor_invalid");

    // 正常游标换 filter → 400 cursor_filter_changed
    let page = store.get_requests("cursor=start&agent=claude", NOW_MS, &local);
    let cur = page.body["next_cursor"].as_str().unwrap().to_string();
    let changed_filter = store.get_requests(&format!("cursor={cur}&agent=codex"), NOW_MS, &local);
    assert_eq!(changed_filter.status, 400);
    assert_eq!(changed_filter.body["error"]["code"], "cursor_filter_changed");

    // period 改变不影响游标（reference.md：period and day have no say in it）→ 不返回 cursor_filter_changed
    let p_with_30d = store.get_requests(&format!("cursor={cur}&agent=claude&period=all"), NOW_MS, &local);
    assert_eq!(p_with_30d.status, 200, "period must not change feed cursor fingerprint: {}", p_with_30d.body);

    // 伪造超前 seq 游标 → 400 cursor_invalid（seq > feed.seq）
    let raw_dec = base64::Engine::decode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        cur.strip_prefix("c1.").unwrap(),
    ).unwrap();
    let parts: Vec<&str> = std::str::from_utf8(&raw_dec).unwrap().split('.').collect();
    let ahead_payload = format!("{}.999999999.{}", parts[0], parts[2]);
    let ahead_cur = format!("c1.{}", base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, ahead_payload.as_bytes()));
    let ahead = store.get_requests(&format!("cursor={ahead_cur}&agent=claude"), NOW_MS, &local);
    assert_eq!(ahead.status, 400);
    assert_eq!(ahead.body["error"]["code"], "cursor_invalid");

    // 不同 Key 的受限游标不能跨 Key 复用（游标指纹绑定 key）→ 400 cursor_filter_changed
    let held_a = CallerIdentity { local: true, key_id: "ka".to_string(), limited: true, ..CallerIdentity::default() };
    let held_b = CallerIdentity { local: true, key_id: "kb".to_string(), limited: true, ..CallerIdentity::default() };
    let cur_a = store.get_requests("cursor=start", NOW_MS, &held_a).body["next_cursor"].as_str().unwrap().to_string();
    let cross_key = store.get_requests(&format!("cursor={cur_a}"), NOW_MS, &held_b);
    assert_eq!(cross_key.status, 400);
    assert_eq!(cross_key.body["error"]["code"], "cursor_filter_changed");

    // feed journal 重置（usage-feed.jsonl 丢失）→ 旧 epoch 游标返回 410 cursor_reset
    store.reset_feed_journal().unwrap();
    let after_reset = store.get_requests(&format!("cursor={cur}&agent=claude"), NOW_MS, &local);
    assert_eq!(after_reset.status, 410);
    assert_eq!(after_reset.body["error"]["code"], "cursor_reset");

    // 墓碑超过 30 天清理推进 floor → 早于 floor 的旧游标返回 410 cursor_expired
    let sc = call(1, "claude", "s-exp", "m1", "m-exp", 1.0);
    store.record_session_scan("exp.jsonl", std::slice::from_ref(&sc), NOW_MS).unwrap();
    // 在重置后的 feed 上取一个新游标（seq 较小）
    let cur_before_del = store.get_requests("cursor=now", NOW_MS, &local).body["next_cursor"].as_str().unwrap().to_string();
    store.record_session_scan("exp.jsonl", &[], NOW_MS).unwrap(); // 产生墓碑
    // 模拟 31 天过去执行墓碑清理：墓碑被清除，floor 推进
    let pruned = store.prune_tombstones(NOW_MS / 1000 + 31 * 86_400).unwrap();
    assert_eq!(pruned, 1);
    let expired = store.get_requests(&format!("cursor={cur_before_del}"), NOW_MS, &local);
    assert_eq!(expired.status, 410, "body={}", expired.body);
    assert_eq!(expired.body["error"]["code"], "cursor_expired");
}

#[test]
fn cursor_survives_sqlite_reopen_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger.sqlite");
    let local = CallerIdentity::local();
    let cursor;
    {
        let s1 = LedgerStore::open(&db).unwrap();
        s1.record_gateway_row(&gw_row("r-before", 10, "claude", "m", "k1", 1.0), NOW_MS).unwrap();
        cursor = s1.get_requests("cursor=now", NOW_MS, &local).body["next_cursor"].as_str().unwrap().to_string();
    }
    // 重启后（同磁盘数据库，epoch 与 seq 持久保留）游标继续有效
    let s2 = LedgerStore::open(&db).unwrap();
    s2.record_gateway_row(&gw_row("r-after", 5, "claude", "m", "k1", 1.0), NOW_MS).unwrap();
    let page = s2.get_requests(&format!("cursor={cursor}"), NOW_MS, &local);
    assert_eq!(page.status, 200, "cursor from before restart still resumes: {}", page.body);
    assert_eq!(page.body["rows"].as_array().unwrap().len(), 1);
    assert_eq!(page.body["rows"][0]["id"], "r-after");
}

#[test]
fn held_key_deleted_tombstones_only_own_key_ids() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    // Alice 和 Bob 各有一个会话文件，之后都删除（产生墓碑）
    let sa = vec![call(5, "claude", "sa", "m1", "ma1", 1.0)];
    let mut sb = vec![call(5, "claude", "sb", "m2", "mb1", 1.0)];
    sb[0].request_id = "req-b-1".to_string();
    store.record_session_scan("sa.jsonl", &sa, NOW_MS).unwrap();
    store.record_session_scan("sb.jsonl", &sb, NOW_MS).unwrap();

    // 给两个会话行加上 caller_key 归属（直接用 SQL 更新 caller_key_id）
    store.with_conn(|c| {
        c.execute("UPDATE request_ledger SET caller_key_id='ka' WHERE session_file='sa.jsonl'", [])?;
        c.execute("UPDATE request_ledger SET caller_key_id='kb' WHERE session_file='sb.jsonl'", [])?;
        Ok(())
    }).unwrap();
    // 从 live 删除时 tombstone_row 复制 caller_key_id
    store.record_session_scan("sa.jsonl", &[], NOW_MS).unwrap();
    store.record_session_scan("sb.jsonl", &[], NOW_MS).unwrap();

    let held_a = CallerIdentity { local: true, key_id: "ka".to_string(), restricted: true, ..CallerIdentity::default() };
    let page_a = store.get_requests("cursor=start", NOW_MS, &held_a);
    assert!(page_a.body["deleted"].as_array().unwrap().is_empty(), "cursor=start has no deleted ids");

    // cursor=now 之后新产生 Bob 的墓碑 → Alice 增量读不到 Bob 的 deleted id
    let cur_a = store.get_requests("cursor=now", NOW_MS, &held_a).body["next_cursor"].as_str().unwrap().to_string();
    let sa2 = vec![call(6, "claude", "sa2", "m1", "ma2", 1.0)];
    let sb2 = vec![call(6, "claude", "sb2", "m2", "mb2", 1.0)];
    store.record_session_scan("sa2.jsonl", &sa2, NOW_MS).unwrap();
    store.record_session_scan("sb2.jsonl", &sb2, NOW_MS).unwrap();
    store.with_conn(|c| {
        c.execute("UPDATE request_ledger SET caller_key_id='ka' WHERE session_file='sa2.jsonl'", [])?;
        c.execute("UPDATE request_ledger SET caller_key_id='kb' WHERE session_file='sb2.jsonl'", [])?;
        Ok(())
    }).unwrap();
    store.record_session_scan("sa2.jsonl", &[], NOW_MS).unwrap();
    store.record_session_scan("sb2.jsonl", &[], NOW_MS).unwrap();

    let inc = store.get_requests(&format!("cursor={cur_a}"), NOW_MS, &held_a);
    assert_eq!(inc.status, 200);
    let del_arr = inc.body["deleted"].as_array().unwrap();
    assert_eq!(del_arr.len(), 1, "held key only gets tombstones of its own calls, got {}", inc.body);
}

#[test]
fn non_local_shared_key_permissions_on_usage_routes() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    store.record_gateway_row(&gw_row("g", 5, "claude", "m", "k", 1.0), NOW_MS).unwrap();

    let unshared = CallerIdentity { local: false, shared_with_key: false, key_id: "k".to_string(), ..CallerIdentity::default() };
    assert_eq!(store.get_summary("period=all", NOW_MS, &unshared).status, 403);
    assert_eq!(store.get_requests("period=all", NOW_MS, &unshared).status, 403);

    let shared_nonheld = CallerIdentity { local: false, shared_with_key: true, key_id: "k".to_string(), ..CallerIdentity::default() };
    assert_eq!(store.get_summary("period=all", NOW_MS, &shared_nonheld).status, 200);
    assert_eq!(store.get_requests("period=all", NOW_MS, &shared_nonheld).status, 200);

    // reported 上报的 403 与 summary/requests 的权限检查互不误伤：reported 不占网关 Key 预算配额
    let body = json!([{
        "t": "2026-12-01T10:00:00Z",
        "agent": "ext", "provider": "p", "model": "m", "status": 200, "rid": "quota-free-1", "cost": 3.0
    }]).to_string();
    let local = CallerIdentity::local();
    assert_eq!(store.post_usage_ingest(body.as_bytes(), "application/json", NOW_MS, &local).status, 200);

    // reported 的 cost 计入 sum/reported，但 caller_key_id 为空所以 callerKey=k 不包含它
    let by_key = store.get_requests("period=all&callerKey=k", NOW_MS, &local);
    assert_eq!(by_key.body["total"], 1, "reported rows spend from no gateway key budget, excluded from callerKey=k");
    let none_key = store.get_requests("period=all&callerKey=none", NOW_MS, &local);
    assert_eq!(none_key.body["total"], 1);
}
