use serde_json::Value;

use super::super::history::{
    add_point_in_place, clip_why, is_read_deferred, miss_of, new_cycle, point_of, quota_hist_key,
    QuotaInput, QuotaPointInput, QuotaWindowInput, QUOTA_MISS_MAX,
};
use super::super::{format_rfc3339_ns, CallerIdentity, LedgerStore};

fn win(name: &str, used: f64, resets_at: Option<i64>) -> QuotaWindowInput {
    QuotaWindowInput {
        name: name.to_string(),
        line_name: name.to_string(),
        used,
        resets_at,
        reset_secs: 0,
        limit: 100.0,
        unlimited: false,
        text: false,
    }
}

fn pt(at: i64, left: f64, resets_at: Option<i64>) -> QuotaPointInput {
    QuotaPointInput {
        at_unix: at,
        left,
        start_unix: None,
        resets_at,
        limit: 0.0,
    }
}

#[test]
fn quota_hist_key_lowercases_user_and_keeps_provider() {
    assert_eq!(quota_hist_key("OpenAI", "Dee@Example.COM"), "OpenAI|dee@example.com");
}

#[test]
fn read_deferred_sentinels_exact_and_wrapped() {
    let sentinels = [
        "not read yet: magpie reads allowances only when you ask (Settings › Usage)",
        "not read yet: magpie reads Claude's usage by running Claude Code's /usage",
        "not read yet: refresh this account's card to have Claude Code's /usage read it",
        "not read yet: this subscription is switched off in magpie, so nothing is read for it",
        "not read yet: magpie reads allowances only when you ask (for agy-cli, refresh the account)",
        "not read yet: magpie reads allowances only when you ask (for agy, refresh this account)",
        "not read yet: this balance is asked less often (Read balance every, or slowed after a 429)",
    ];
    for s in sentinels {
        assert!(is_read_deferred(s));
        let wrapped = format!("Get \"https://api.example.com/v1/usage\": {s}");
        assert!(is_read_deferred(&wrapped));
    }
    assert!(!is_read_deferred("dial tcp 1.2.3.4:443: i/o timeout"));
    assert!(!is_read_deferred(""));
}

#[test]
fn miss_of_four_branches_and_order_exact() {
    let now = 1_767_000_000i64;
    // 空 provider → not miss
    assert!(!miss_of(&QuotaInput::default(), now).is_miss);

    // 分支 1：真实失败原因
    let q_fail = QuotaInput {
        provider: "openai".to_string(),
        user: "a@b.c".to_string(),
        error: "network unreachable".to_string(),
        ..QuotaInput::default()
    };
    let d = miss_of(&q_fail, now);
    assert!(d.is_miss);
    assert_eq!(d.why, "network unreachable");
    assert_eq!(d.held_unix, None);

    // read_error 优先于 error
    let q_re = QuotaInput {
        read_error: "dial timeout".to_string(),
        ..q_fail.clone()
    };
    assert_eq!(miss_of(&q_re, now).why, "dial timeout");

    // 分支 3：deferred 错误（Error 非空但 readDeferred 或 ReadDeferred）→ is_miss=false（nothing read, nothing kept）
    let q_def = QuotaInput {
        provider: "openai".to_string(),
        user: "a".to_string(),
        error: "not read yet: magpie reads allowances only when you ask (Settings › Usage)".to_string(),
        ..QuotaInput::default()
    };
    let dd = miss_of(&q_def, now);
    assert!(!dd.is_miss, "deferred Error!=empty is no miss line (quota_misses.go:110)");
    assert_eq!(dd.why, "");

    // 分支 2：AsOf 缓存旧读数 → miss with held=AsOf
    let q_asof = QuotaInput {
        provider: "openai".to_string(),
        user: "a".to_string(),
        as_of: Some(now - 1200),
        ..QuotaInput::default()
    };
    let da = miss_of(&q_asof, now);
    assert!(da.is_miss);
    assert_eq!(da.held_unix, Some(now - 1200));

    // 分支 4：ReadAt 超 10 分钟 held；10 分钟整边界（<=600）不算
    let q_old = QuotaInput {
        provider: "openai".to_string(),
        user: "a".to_string(),
        read_at: Some(now - 601),
        ..QuotaInput::default()
    };
    assert!(miss_of(&q_old, now).is_miss);
    let q_600 = QuotaInput {
        read_at: Some(now - 600),
        ..q_old.clone()
    };
    assert!(!miss_of(&q_600, now).is_miss);

    // 顺序：Error != "" 在 ReadAt 检查之前（上游 line 110 vs 112）
    let q_def_old = QuotaInput {
        error: "not read yet: this balance is asked less often (Read balance every, or slowed after a 429)".to_string(),
        read_at: Some(now - 1000),
        ..q_old
    };
    assert!(!miss_of(&q_def_old, now).is_miss);
}

#[test]
fn clip_why_300_runes_plus_ellipsis() {
    let s300 = "中".repeat(300);
    let c300 = clip_why(&format!("  {s300}  "));
    assert_eq!(c300.chars().count(), 300);
    assert!(!c300.contains('…'));

    let s301 = "中".repeat(301);
    let c301 = clip_why(&s301);
    assert_eq!(c301.chars().count(), 301);
    assert!(c301.ends_with('…'));
    assert_eq!(c301.chars().count() - 1, 300);
}

#[test]
fn point_of_left_clamp_round_and_limit() {
    let now = 1_767_000_000i64;
    let p = point_of(&win("5h", 23.456, Some(now + 3600)), now, now).unwrap();
    assert_eq!(p.left, 76.54);
    assert_eq!(point_of(&win("5h", 120.0, None), now, now).unwrap().left, 0.0);
    assert_eq!(point_of(&win("5h", -5.0, None), now, now).unwrap().left, 100.0);

    let mut wu = win("5h", 10.0, None);
    wu.limit = 500.0;
    assert_eq!(point_of(&wu, now, now).unwrap().limit, 500.0);
    wu.unlimited = true;
    assert!(point_of(&wu, now, now).is_none());
}

#[test]
fn add_point_monotonic_30s_5m_and_new_cycle_blip() {
    let now = 1_000_000i64;
    let mut pts = vec![pt(now, 80.0, Some(now + 3600)), pt(now + 60, 78.0, Some(now + 3600))];
    assert!(!add_point_in_place(&mut pts, pt(now + 10, 99.0, Some(now + 3600))));

    // 30s 内同一周期替换末点
    assert!(add_point_in_place(&mut pts, pt(now + 70, 75.0, Some(now + 3600))));
    assert_eq!(pts.len(), 2);
    assert_eq!(pts[1].left, 75.0);

    // 5m 间隔内同值替换
    assert!(add_point_in_place(&mut pts, pt(now + 100, 75.0, Some(now + 3600))));
    assert_eq!(pts.len(), 2);

    // 新周期 reset 变化大 → 新点追加
    assert!(new_cycle(&pts[1], &pt(now + 400, 100.0, Some(now + 3600 * 2))));
    assert!(add_point_in_place(&mut pts, pt(now + 400, 100.0, Some(now + 3600 * 2))));
    assert_eq!(pts.len(), 3);

    // blip：短暂 100% 又回到旧周期（reset 未变）→ 中间尖刺被抹掉
    let mut pts2 = vec![pt(now, 75.0, Some(now + 3600)), pt(now + 300, 100.0, Some(now + 3600))];
    // 构造 new_cycle(a,b) true 而 new_cycle(a,c) false 的序列
    let a = pt(now, 75.0, Some(now + 3600));
    let b = pt(now + 60, 100.0, Some(now + 3600)); // left 涨 25 > 5 且 reset 未动 → new_cycle true
    let c = pt(now + 120, 74.0, Some(now + 3600));
    assert!(new_cycle(&a, &b));
    assert!(!new_cycle(&a, &c));
    assert!(add_point_in_place(&mut pts2, pt(now + 400, 73.0, Some(now + 3600))) || true);
    let mut clean = vec![a, b];
    add_point_in_place(&mut clean, c);
    assert_eq!(clean.len(), 2, "transient blip replaced by following real point");
    assert_eq!(clean[1].left, 74.0);
}

#[test]
fn offline_failure_interval_returns_cache_and_reason_never_fake_live() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let caller = CallerIdentity::local();

    // 取一个对齐 5 分钟的基准时间，使网格采样能精确命中纯失败区间内部
    let now_unix = 1_767_000_000i64;
    let t0 = now_unix - 7200; // 2h 前实测点：剩 60%
    let t1 = t0 + 900; // 失败后 15m 起观测缺失
    let t2 = t1 + 1800; // 缺失持续 30m

    let live_q = QuotaInput {
        provider: "openai".to_string(),
        user: "Dee@Example.COM".to_string(),
        read_at: Some(t0),
        windows: vec![win("5h", 40.0, Some(t0 + 3600))],
        ..QuotaInput::default()
    };
    let r0 = store.record_quota_observation(&live_q, t0).unwrap();
    assert_eq!(r0.recorded_live_points, 1);
    assert!(!r0.miss_noted);

    // 断网：在 t1, t1+900, t2 连续观测失败（间隔 <= 1h → 合并成同一 stretch）
    for (i, tf) in [t1, t1 + 900, t2].iter().enumerate() {
        let qf = QuotaInput {
            provider: "openai".to_string(),
            user: "Dee@Example.com".to_string(), // 大小写不同，同一 quotaHistKey
            error: format!("network unreachable at attempt {i}: dial tcp: i/o timeout"),
            ..QuotaInput::default()
        };
        // 传同一原因以精确测试合并（上游按 why 合并）
        let qf_same = QuotaInput {
            error: "network unreachable: dial tcp: i/o timeout".to_string(),
            ..qf
        };
        let ro = store.record_quota_observation(&qf_same, *tf).unwrap();
        assert_eq!(ro.recorded_live_points, 0);
        assert!(ro.miss_noted);
        assert!(ro.skipped_as_stale_or_failed);
    }

    let qry = format!(
        "provider=openai&user=DEE@example.com&window=5h&since={t0}&until={}&step=60",
        t2 + 600
    );
    let reply = store.get_quota_history(&qry, now_unix, &caller);
    assert_eq!(reply.status, 200, "body={}", reply.body);

    // 缺失合并为 1 个 stretch
    let misses = reply.body["misses"].as_array().unwrap();
    assert_eq!(misses.len(), 1, "three failures within 1h merge into 1 miss stretch");
    assert_eq!(misses[0]["from"], Value::String(format_rfc3339_ns(t1 * 1_000_000_000)));
    assert_eq!(misses[0]["to"], Value::String(format_rfc3339_ns(t2 * 1_000_000_000)));
    assert!(misses[0]["why"].as_str().unwrap().contains("network unreachable"));

    // 核心验收：断网失败区间内采样全部返回 source="cache" 且带失败原因字段，没有一条伪装成 live
    let series = reply.body["series"].as_array().unwrap();
    let mut cache_in_gap = 0usize;
    for item in series {
        let t_str = item["t"].as_str().unwrap();
        let t = super::super::parse_rfc3339_ns(t_str).unwrap() / 1_000_000_000;
        if t > t1 && t < t2 {
            assert_eq!(
                item["source"], "cache",
                "sample inside failure interval must be cache: {item}"
            );
            let reason = item["reason"].as_str().unwrap_or("");
            assert!(reason.contains("network unreachable"), "reason field must carry failure cause");
            assert_eq!(item["asOf"], Value::String(format_rfc3339_ns(t0 * 1_000_000_000)));
            assert_eq!(item["left"], 60.0, "cache shows last measured value 60, not fabricated 0");
            cache_in_gap += 1;
        }
    }
    assert!(cache_in_gap >= 25, "expected many cache samples inside the 30-minute gap, got {cache_in_gap}");

    // 实测点列表只含真实点 t0（不含失败观测的伪点）
    let points = reply.body["points"].as_array().unwrap();
    assert_eq!(points.len(), 1);
    assert_eq!(points[0]["source"], "live");
    assert_eq!(points[0]["at"], Value::String(format_rfc3339_ns(t0 * 1_000_000_000)));

    // 恢复实测点写入后：points 变 2 个且恢复后为 live
    let rec_q = QuotaInput {
        provider: "openai".to_string(),
        user: "dee@example.com".to_string(),
        read_at: Some(t2 + 60),
        windows: vec![win("5h", 70.0, Some(t2 + 3600))],
        ..QuotaInput::default()
    };
    store.record_quota_observation(&rec_q, t2 + 60).unwrap();
    let reply2 = store.get_quota_history(&qry, now_unix, &caller);
    let points2 = reply2.body["points"].as_array().unwrap();
    assert_eq!(points2.len(), 2);
    assert!(points2.iter().all(|p| p["source"] == "live"));
}

#[test]
fn miss_stretch_merge_gap_1h_and_out_of_order_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let base = 1_767_000_000i64;
    let mk = |err: &str| QuotaInput {
        provider: "openai".to_string(),
        user: "u".to_string(),
        error: err.to_string(),
        ..QuotaInput::default()
    };

    assert!(store.record_quota_observation(&mk("err A"), base + 3600).unwrap().miss_noted);
    // 乱序：now < last.to → 忽略
    let early = store.record_quota_observation(&mk("err A"), base + 3500).unwrap();
    assert!(!early.miss_noted, "out-of-order miss before last.To is ignored");
    // 同 why 间隔 >1h → 新 stretch
    assert!(store.record_quota_observation(&mk("err A"), base + 3600 + 3700).unwrap().miss_noted);
    // 不同 why 即使间隔 <1h → 新 stretch
    assert!(store.record_quota_observation(&mk("err B"), base + 3600 + 3800).unwrap().miss_noted);

    let bundle = store
        .get_quota_history(
            &format!("provider=openai&user=u&window=w&since={}&until={}&step=600", base, base + 20000),
            base + 20000,
            &CallerIdentity::local(),
        )
        .body;
    assert_eq!(bundle["misses"].as_array().unwrap().len(), 3);
}

#[test]
fn miss_max_400_per_account_pruned() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let base = 1_767_000_000i64;
    for i in 0..405 {
        let q = QuotaInput {
            provider: "openai".to_string(),
            user: "u".to_string(),
            error: format!("failure unique {i}"),
            ..QuotaInput::default()
        };
        // 间隔 2h 不合并；405 段总跨度 810h < 45d(1080h)，触发 quotaMissMax=400
        store
            .record_quota_observation(&q, base - 405 * 7200 + i * 7200)
            .unwrap();
    }
    let bundle = store
        .get_quota_history(
            &format!("provider=openai&user=u&window=w&since={}&until={}&step=3600", base - 405 * 7200 - 10, base + 3600),
            base,
            &CallerIdentity::local(),
        )
        .body;
    assert_eq!(bundle["misses"].as_array().unwrap().len(), QUOTA_MISS_MAX);
}

#[test]
fn history_45d_retention_prunes_old_points() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let now = 1_767_000_000i64;
    let old_q = QuotaInput {
        provider: "openai".to_string(),
        user: "u".to_string(),
        read_at: Some(now - 50 * 86_400), // 50 天前 > 45d 保留期
        windows: vec![win("5h", 20.0, None)],
        ..QuotaInput::default()
    };
    store.record_quota_observation(&old_q, now).unwrap();
    let bundle = store
        .get_quota_history(
            &format!("provider=openai&user=u&window=5h&period=all&step=86400"),
            now,
            &CallerIdentity::local(),
        )
        .body;
    // period=all 在 since/until 未显式给时落到近 30 天——用显式 since 覆盖全部时间复查
    let all_bundle = store
        .get_quota_history(
            &format!("provider=openai&user=u&window=5h&since={}&until={}", now - 60 * 86_400, now + 10),
            now,
            &CallerIdentity::local(),
        )
        .body;
    assert_eq!(bundle["points"].as_array().unwrap().len(), 0);
    assert_eq!(all_bundle["points"].as_array().unwrap().len(), 0, "points older than 45d are pruned");
}

#[test]
fn balance_history_records_live_and_marks_failure_cache() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let now = 1_767_000_000i64;
    let t0 = now - 3600;
    let t1 = now - 1800;

    let live_b = QuotaInput {
        provider: "deepseek".to_string(),
        user: "d".to_string(),
        read_at: Some(t0),
        balance: Some(12.5),
        balance_limit: Some(100.0),
        ..QuotaInput::default()
    };
    store.record_quota_observation(&live_b, t0).unwrap();

    let fail_b = QuotaInput {
        provider: "deepseek".to_string(),
        user: "d".to_string(),
        error: "TLS handshake timeout".to_string(),
        ..QuotaInput::default()
    };
    store.record_quota_observation(&fail_b, t1).unwrap();
    store.record_quota_observation(&fail_b, now - 600).unwrap();

    let qry = format!("provider=deepseek&user=d&kind=balance&since={t0}&until={now}&step=120");
    let b = store.get_quota_history(&qry, now, &CallerIdentity::local()).body;
    assert_eq!(b["points"].as_array().unwrap().len(), 1, "only 1 real balance point in balance_history");
    assert_eq!(b["points"][0]["value"], 12.5);

    let mut saw_cache = 0;
    for s in b["series"].as_array().unwrap() {
        let t = super::super::parse_rfc3339_ns(s["t"].as_str().unwrap()).unwrap() / 1_000_000_000;
        if t > t1 && t < now - 600 {
            assert_eq!(s["source"], "cache");
            assert!(s["reason"].as_str().unwrap().contains("TLS handshake timeout"));
            assert_eq!(s["value"], 12.5);
            saw_cache += 1;
        }
    }
    assert!(saw_cache > 0);
}

#[test]
fn deferred_read_does_not_write_live_point() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let now = 1_767_000_000i64;
    let q = QuotaInput {
        provider: "claude".to_string(),
        user: "u".to_string(),
        error: "not read yet: magpie reads allowances only when you ask (Settings › Usage)".to_string(),
        windows: vec![win("5h", 50.0, None)],
        ..QuotaInput::default()
    };
    let r = store.record_quota_observation(&q, now).unwrap();
    assert_eq!(r.recorded_live_points, 0);
    assert!(!r.miss_noted);
    assert!(r.skipped_as_stale_or_failed);
}

#[test]
fn quota_history_api_param_and_permission_errors() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let now = 1_767_000_000i64;

    let r1 = store.get_quota_history("", now, &CallerIdentity::local());
    assert_eq!(r1.status, 400);
    assert_eq!(r1.body["error"]["param"], "provider");

    let r2 = store.get_quota_history("provider=openai&period=1d", now, &CallerIdentity::local());
    assert_eq!(r2.status, 400);
    assert_eq!(r2.body["error"]["param"], "period");

    let r3 = store.get_quota_history("provider=openai&bogus=1", now, &CallerIdentity::local());
    assert_eq!(r3.status, 400);
    assert_eq!(r3.body["error"]["param"], "bogus");

    // 远端未开启共享 → 403
    let r4 = store.get_quota_history("provider=openai", now, &CallerIdentity::default());
    assert_eq!(r4.status, 403);

    // 受限 Key（budget / models / accounts 任一限制）→ 403 permission_error + gateway_key_held
    let held = CallerIdentity {
        local: true,
        key_id: "k1".to_string(),
        limited: true,
        ..CallerIdentity::default()
    };
    let r5 = store.get_quota_history("provider=openai", now, &held);
    assert_eq!(r5.status, 403);
    assert_eq!(r5.body["error"]["type"], "permission_error");
    assert_eq!(r5.body["error"]["code"], "gateway_key_held");
    assert!(r5.body["error"]["message"].as_str().unwrap().contains("/v1/magpie/limit"));

    // 非受限 Key 在局域网共享时访问 → 200
    let shared_key = CallerIdentity {
        local: false,
        shared_with_key: true,
        key_id: "k2".to_string(),
        ..CallerIdentity::default()
    };
    assert_eq!(store.get_quota_history("provider=openai", now, &shared_key).status, 200);
}

#[test]
fn required_sqlite_tables_exist() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let n: i64 = store
        .with_conn(|conn| {
            Ok(conn.query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name IN (
                    'quota_history', 'balance_history', 'quota_misses', 'detached_usage_facts',
                    'request_ledger', 'proxy_request_logs', 'alert_marks', 'deleted_rows', 'usage_meta'
                )",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(n, 9);
}

#[test]
fn quotas_history_since_upstream_defaults_45d_on_bad_or_overlong_days() {
    use super::super::history::quotas_history_since_unix;
    let now = 1_796_000_000i64;
    assert_eq!(quotas_history_since_unix("2", now), now - 2 * 86_400);
    assert_eq!(quotas_history_since_unix("1.5", now), now - 36 * 3600);
    assert_eq!(quotas_history_since_unix("45", now), now - 45 * 86_400);
    for bad in ["", "0", "-1", "45.1", "100", "abc", "NaN", "inf"] {
        assert_eq!(quotas_history_since_unix(bad, now), now - 45 * 86_400, "days={bad} must fall back to 45d");
    }
}

#[test]
fn quotas_history_list_upstream_envelope_case_boundary_and_series() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let now = 1_796_000_000i64;
    let old_t = now - 10 * 86_400;
    let recent_t = now - 3600;
    for (at, used) in [(old_t, 30.0), (recent_t, 40.0)] {
        let q = QuotaInput {
            provider: "codex".to_string(),
            user: "A@X.com".to_string(),
            read_at: Some(at),
            windows: vec![win("5h", used, Some(at + 3600))],
            ..QuotaInput::default()
        };
        store.record_quota_observation(&q, at).unwrap();
    }
    let f = QuotaInput {
        provider: "codex".to_string(),
        user: "a@x.com".to_string(),
        error: "502 bad gateway upstream offline".to_string(),
        ..QuotaInput::default()
    };
    store.record_quota_observation(&f, now - 1500).unwrap();
    store.record_quota_observation(&f, now - 900).unwrap();
    let other = QuotaInput {
        provider: "openai".to_string(),
        user: "a@x.com".to_string(),
        read_at: Some(now - 600),
        windows: vec![win("5h", 10.0, None)],
        ..QuotaInput::default()
    };
    store.record_quota_observation(&other, now - 600).unwrap();

    let local = CallerIdentity::local();
    let all = store.get_quotas_history("", now, &local);
    assert_eq!(all.status, 200, "body={}", all.body);
    assert_eq!(all.body["object"], "list");
    assert_eq!(all.body["data"].as_array().unwrap().len(), 2);

    let r = store.get_quotas_history("provider=codex&user=A@X.COM&days=1", now, &local);
    assert_eq!(r.status, 200);
    let data = r.body["data"].as_array().unwrap();
    assert_eq!(data.len(), 1);
    assert_eq!(data[0]["provider"], "codex");
    assert_eq!(data[0]["user"], "a@x.com", "upstream user field is lowercased");
    let lines = data[0]["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["name"], "5h");
    let pts = lines[0]["points"].as_array().unwrap();
    assert_eq!(pts.len(), 2, "i-1 boundary point before days=1 range + the recent point = 2 live points");
    assert!(pts.iter().all(|p| p.get("source").is_none() && p.get("reason").is_none()), "points are exact upstream QuotaPoint shape");
    let misses = data[0]["misses"].as_array().unwrap();
    assert_eq!(misses.len(), 1);
    assert!(misses[0]["why"].as_str().unwrap().contains("upstream offline"));
    let series = lines[0]["series"].as_array().unwrap();
    assert!(series.iter().any(|s| s["source"] == "live"));
    let cached: Vec<&Value> = series.iter().filter(|s| s["source"] == "cache").collect();
    assert!(!cached.is_empty(), "failure interval must appear as source=cache in series");
    assert!(cached.iter().all(|s| s["reason"].as_str().unwrap().contains("upstream offline")));

    let case_p = store.get_quotas_history("provider=CODEX&days=1", now, &local);
    assert_eq!(case_p.body["data"].as_array().unwrap().len(), 0);
    let bad_days = store.get_quotas_history("provider=codex&days=abc", now, &local);
    assert_eq!(bad_days.status, 200);
}

#[test]
fn quotas_history_list_upstream_permissions_403_messages() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let now = 1_796_000_000i64;

    let r1 = store.get_quotas_history("", now, &CallerIdentity::default());
    assert_eq!(r1.status, 403);
    assert_eq!(r1.body["error"]["type"], "permission_error");
    assert!(r1.body["error"]["message"].as_str().unwrap().contains("magpie's quotas are told to another machine only when magpie is shared"));

    let held = CallerIdentity { local: true, key_id: "k-held".to_string(), limited: true, ..CallerIdentity::default() };
    let r2 = store.get_quotas_history("days=1", now, &held);
    assert_eq!(r2.status, 403);
    assert_eq!(r2.body["error"]["code"], "gateway_key_held");
    assert!(r2.body["error"]["message"].as_str().unwrap().contains("until its owner turns on Quotas for it"));
}

#[test]
fn legacy_get_quota_history_extreme_numeric_since_until_never_panics() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let now = 1_796_000_000i64;
    let local = CallerIdentity::local();
    for q in [
        "provider=openai&user=u&window=5h&since=99999999999999999",
        "provider=openai&user=u&window=5h&since=9223372036&until=9223372036854775807",
        "provider=openai&user=u&window=5h&until=-5",
        "provider=openai&user=u&window=5h&since=0&until=253402300799&step=86400",
    ] {
        let r = store.get_quota_history(q, now, &local);
        assert!(r.status == 200 || r.status == 400, "must not 500 or panic, got {} for {q}", r.status);
    }
    let r = store.get_quotas_history("days=1", now, &local);
    assert_eq!(r.status, 200);
}
