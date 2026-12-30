use serde_json::{json, Value};

use super::super::ingest::{
    parse_ingest_records, INGEST_MAX_BODY, INGEST_MAX_RECORDS,
};
use super::super::{format_rfc3339_ns, parse_rfc3339_ns, CallerIdentity, LedgerStore};

const NOW_MS: i64 = 1_796_126_400_000; // 2026-12-01T12:00:00Z（精确 unix ms）
const T_OK: &str = "2026-12-01T10:00:00Z";

fn base_rec(rid: &str) -> Value {
    json!({
        "t": T_OK,
        "agent": "cursor",
        "provider": "openai",
        "model": "gpt-5",
        "status": 200,
        "rid": rid,
        "in": 100,
        "out": 50,
        "cost": 0.0123
    })
}

fn post(store: &LedgerStore, val: &Value, caller: &CallerIdentity) -> super::super::HttpReply {
    store.post_usage_ingest(
        serde_json::to_string(val).unwrap().as_bytes(),
        "application/json",
        NOW_MS,
        caller,
    )
}

#[test]
fn single_and_array_report_accept_and_list_with_source_reported() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let local = CallerIdentity::local();

    let r = post(&store, &base_rec("rid-1"), &local);
    assert_eq!(r.status, 200, "body={}", r.body);
    assert_eq!(r.body["accepted"], 1);
    assert_eq!(r.body["skipped"], 0);
    assert_eq!(r.body["records"][0]["index"], 0);
    assert_eq!(r.body["records"][0]["rid"], "rid-1");
    assert_eq!(r.body["records"][0]["status"], "accepted");

    let r2 = post(&store, &json!([base_rec("rid-2"), base_rec("rid-3")]), &local);
    assert_eq!(r2.status, 200);
    assert_eq!(r2.body["accepted"], 2);
    assert_eq!(r2.body["records"].as_array().unwrap().len(), 2);

    let page = store.get_requests("via=reported&period=all", NOW_MS, &local);
    assert_eq!(page.status, 200);
    assert_eq!(page.body["total"], 3);
    assert_eq!(page.body["reported"]["calls"], 3);
    for row in page.body["rows"].as_array().unwrap() {
        assert_eq!(row["origin"], "reported");
        assert_eq!(row["source"], "reported");
        assert!(row.get("callerKeyId").is_none(), "reported rows never attach a caller gateway key");
        assert_eq!(row["original_ids"]["request_id"].as_str().unwrap().len() > 0, true);
    }
}

#[test]
fn rid_dedup_across_posts_batches_and_after_process_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger.sqlite");
    {
        let store = LedgerStore::open(&db).unwrap();
        let r = post(&store, &json!([base_rec("dup"), base_rec("dup"), base_rec("new1")]), &CallerIdentity::local());
        assert_eq!(r.status, 200);
        assert_eq!(r.body["accepted"], 2);
        assert_eq!(r.body["skipped"], 1);
        assert_eq!(r.body["records"][0]["status"], "accepted");
        assert_eq!(r.body["records"][1]["status"], "skipped");
        assert_eq!(r.body["records"][2]["status"], "accepted");
    }
    // 进程重启后（全新 SQLite 连接）rid 仍然被识别跳过
    let store2 = LedgerStore::open(&db).unwrap();
    let r2 = post(&store2, &json!([base_rec("dup"), base_rec("new2")]), &CallerIdentity::local());
    assert_eq!(r2.body["accepted"], 1);
    assert_eq!(r2.body["skipped"], 1);
    assert_eq!(r2.body["records"][0]["status"], "skipped");
    assert_eq!(r2.body["records"][1]["status"], "accepted");
    assert_eq!(store2.ledger_row_count().unwrap(), 3);
}

#[test]
fn whole_batch_atomic_rejection_writes_nothing_even_if_earlier_items_valid() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let mut bad = base_rec("bad-rid");
    bad["not_a_field"] = json!(1);
    let batch = json!([base_rec("ok-1"), base_rec("ok-2"), bad]);
    let r = post(&store, &batch, &CallerIdentity::local());
    assert_eq!(r.status, 400);
    assert_eq!(r.body["error"]["index"], 2);
    assert_eq!(r.body["error"]["param"], "not_a_field");
    assert_eq!(r.body["error"]["type"], "invalid_request_error");
    assert!(r.body["error"].get("code").is_none(), "ingestFault envelope has no code field");
    assert!(r.body["error"]["message"].as_str().unwrap().starts_with("record 2: not_a_field: "));
    assert_eq!(store.ledger_row_count().unwrap(), 0, "one bad record must write nothing, not even indices 0 and 1");
}

#[test]
fn unknown_fields_reported_in_sorted_order_deterministically() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let mut v = base_rec("r");
    v["zzz_extra"] = json!(1);
    v["aaa_extra"] = json!(2);
    let r = post(&store, &v, &CallerIdentity::local());
    assert_eq!(r.status, 400);
    assert_eq!(r.body["error"]["param"], "aaa_extra");
}

#[test]
fn required_fields_and_field_type_checks() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let local = CallerIdentity::local();

    for field in ["rid", "agent", "provider", "model", "status", "t"] {
        let mut v = base_rec("r-ok");
        v.as_object_mut().unwrap().remove(field);
        let r = post(&store, &v, &local);
        assert_eq!(r.status, 400, "missing {field} must fail");
        assert_eq!(r.body["error"]["param"], field);
    }
    // null required fields also fail
    let mut v_null = base_rec("r");
    v_null["status"] = Value::Null;
    assert_eq!(post(&store, &v_null, &local).body["error"]["param"], "status");

    // rid 空串或纯空白 → required
    let mut v_blank = base_rec("   ");
    assert_eq!(post(&store, &v_blank, &local).body["error"]["param"], "rid");
    v_blank["rid"] = json!(123);
    assert!(post(&store, &v_blank, &local).body["error"]["message"].as_str().unwrap().contains("must be a string"));
}

#[test]
fn body_level_errors_omit_index_and_reject_empty_and_oversize_batches() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let local = CallerIdentity::local();

    for raw in ["", "123", "\"hello\"", "not json", "[1,2"] {
        let r = store.post_usage_ingest(raw.as_bytes(), "application/json", NOW_MS, &local);
        assert_eq!(r.status, 400, "raw={raw} must be 400");
        assert_eq!(r.body["error"]["param"], "body");
        assert!(r.body["error"].get("index").is_none(), "body-level fault omits index");
    }

    let r_empty_arr = store.post_usage_ingest(b"[]", "application/json", NOW_MS, &local);
    assert_eq!(r_empty_arr.status, 400);
    assert_eq!(r_empty_arr.body["error"]["param"], "body");
    assert!(r_empty_arr.body["error"].get("index").is_none());

    let r_nonobj = store.post_usage_ingest(b"[null]", "application/json", NOW_MS, &local);
    assert_eq!(r_nonobj.status, 400);
    assert_eq!(r_nonobj.body["error"]["param"], "record");
    assert_eq!(r_nonobj.body["error"]["index"], 0);

    // 超过 5000 条：构造 5001 个对象（校验阶段在逐字段解析前拦截数量，不进 DB）
    let arr: Vec<Value> = (0..(INGEST_MAX_RECORDS + 1)).map(|i| base_rec(&format!("r{i}"))).collect();
    let bytes = serde_json::to_vec(&Value::Array(arr)).unwrap();
    let r_many = store.post_usage_ingest(&bytes, "application/json", NOW_MS, &local);
    assert_eq!(r_many.status, 400);
    assert_eq!(r_many.body["error"]["param"], "body");
    assert!(r_many.body["error"]["message"].as_str().unwrap().contains("send at most 5000 a post"));
    assert_eq!(store.ledger_row_count().unwrap(), 0);

    // 恰好 5000 条边界解析成功（parse_ingest_records 纯校验测试，不写 5000 行以免测试慢）
    let exact: Vec<Value> = (0..INGEST_MAX_RECORDS).map(|i| base_rec(&format!("e{i}"))).collect();
    let now_s = NOW_MS / 1000;
    let parsed = parse_ingest_records(&serde_json::to_vec(&Value::Array(exact)).unwrap(), now_s);
    assert_eq!(parsed.unwrap().len(), INGEST_MAX_RECORDS);
}

#[test]
fn text_length_256_runes_and_control_chars_and_err_truncation_4096_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let local = CallerIdentity::local();

    let ok256 = base_rec(&"字".repeat(256));
    assert_eq!(post(&store, &ok256, &local).status, 200);

    let bad257 = base_rec(&"字".repeat(257));
    let r257 = post(&store, &bad257, &local);
    assert_eq!(r257.status, 400);
    assert_eq!(r257.body["error"]["param"], "rid");
    assert!(r257.body["error"]["message"].as_str().unwrap().contains("longer than 256 characters"));

    let mut v_ctrl = base_rec("ctrl");
    v_ctrl["model"] = json!("gpt\n5");
    let rc = post(&store, &v_ctrl, &local);
    assert_eq!(rc.status, 400);
    assert_eq!(rc.body["error"]["param"], "model");
    assert!(rc.body["error"]["message"].as_str().unwrap().contains("has a control character"));

    // DEL 0x7f 也算控制字符
    let mut v_del = base_rec("del");
    v_del["agent"] = json!("a\u{7f}b");
    assert_eq!(post(&store, &v_del, &local).body["error"]["param"], "agent");

    // err 字段豁免 rune 上限与控制字符，超过 4096 字节按 UTF-8 边界截断
    let mut v_err = base_rec("long-err");
    v_err["err"] = json!("\u{7f}".to_string() + &"中".repeat(2000));
    assert_eq!(post(&store, &v_err, &local).status, 200);
    let rows = store.get_requests("via=reported", NOW_MS, &local).body;
    let err_json = serde_json::to_string(&rows["rows"][0]).unwrap();
    assert!(err_json.len() < 10_000);
    // 直接检查存储字段字节长度 <= 4096
    let stored_err: String = store.with_conn(|c| {
        Ok(c.query_row("SELECT err FROM request_ledger LIMIT 1", [], |r| r.get(0))?)
    }).unwrap();
    assert!(stored_err.len() <= 4096);
}

#[test]
fn numeric_whole_bounds_cache_and_timing_cross_rules() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let local = CallerIdentity::local();

    // 字符串数字拒绝为 must be a number
    let mut s = base_rec("num-str");
    s["in"] = json!("100");
    assert!(post(&store, &s, &local).body["error"]["message"].as_str().unwrap().contains("must be a number"));

    // 小数/指数浮点 → must be a whole number
    let mut f = base_rec("num-float");
    f["out"] = json!(1.5);
    assert!(post(&store, &f, &local).body["error"]["message"].as_str().unwrap().contains("must be a whole number"));

    // 负数 → must not be negative
    let mut n = base_rec("num-neg");
    n["cache_read"] = json!(-1);
    assert!(post(&store, &n, &local).body["error"]["message"].as_str().unwrap().contains("must not be negative"));

    // token 上限 100_000_000
    let mut big = base_rec("num-big");
    big["in"] = json!(100_000_001);
    assert_eq!(post(&store, &big, &local).body["error"]["param"], "in");
    big["in"] = json!(100_000_000);
    assert_eq!(post(&store, &big, &local).status, 200);

    // cache_write_1h 不能超过 cache_write
    let mut cw = base_rec("cw");
    cw["cache_write"] = json!(10);
    cw["cache_write_1h"] = json!(11);
    assert_eq!(post(&store, &cw, &local).body["error"]["param"], "cache_write_1h");
    cw["cache_write_1h"] = json!(10);
    assert_eq!(post(&store, &cw, &local).status, 200);

    // first_text_ms 边界：<= ms 且 >= ttft_ms（当 ttft_ms > 0 且 first_text_ms > 0）
    let mut ft = base_rec("ft");
    ft["ms"] = json!(1000);
    ft["ttft_ms"] = json!(400);
    ft["first_text_ms"] = json!(1001);
    assert_eq!(post(&store, &ft, &local).body["error"]["param"], "first_text_ms");
    ft["first_text_ms"] = json!(399);
    assert!(post(&store, &ft, &local).body["error"]["message"].as_str().unwrap().contains("before ttft_ms"));
    ft["first_text_ms"] = json!(400);
    assert_eq!(post(&store, &ft, &local).status, 200);

    // ttft_ms == 0 时不触发 before ttft 检查（上游 rec.TTFT > 0 条件）
    let mut ft0 = base_rec("ft0");
    ft0["ms"] = json!(1000);
    ft0["ttft_ms"] = json!(0);
    ft0["first_text_ms"] = json!(5);
    assert_eq!(post(&store, &ft0, &local).status, 200);

    // flow_ms <= ms*10/8+1 整数边界：ms=800 → 800*10/8+1 = 1001
    let mut fl = base_rec("fl");
    fl["ms"] = json!(800);
    fl["flow_ms"] = json!(1001);
    assert_eq!(post(&store, &fl, &local).status, 200, "flow_ms == ms*10/8+1 must be allowed");
    fl["flow_ms"] = json!(1002);
    assert_eq!(post(&store, &fl, &local).body["error"]["param"], "flow_ms");

    // ms 上限 1 天 86_400_000
    let mut ms_over = base_rec("ms-over");
    ms_over["ms"] = json!(86_400_001);
    assert_eq!(post(&store, &ms_over, &local).body["error"]["param"], "ms");
}

#[test]
fn status_100_599_and_cost_0_10000_exact_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let local = CallerIdentity::local();

    let mut s100 = base_rec("st100");
    s100["status"] = json!(100);
    assert_eq!(post(&store, &s100, &local).status, 200);

    let mut s599 = base_rec("st599");
    s599["status"] = json!(599);
    assert_eq!(post(&store, &s599, &local).status, 200);

    let mut s99 = base_rec("st99");
    s99["status"] = json!(99);
    assert_eq!(post(&store, &s99, &local).body["error"]["param"], "status");

    let mut s600 = base_rec("st600");
    s600["status"] = json!(600);
    assert_eq!(post(&store, &s600, &local).body["error"]["param"], "status");

    let mut cmax = base_rec("cmax");
    cmax["cost"] = json!(10_000.0);
    assert_eq!(post(&store, &cmax, &local).status, 200);
    cmax["cost"] = json!(10_000.01);
    assert_eq!(post(&store, &cmax, &local).body["error"]["param"], "cost");
    cmax["cost"] = json!(-0.01);
    assert_eq!(post(&store, &cmax, &local).body["error"]["param"], "cost");
    cmax["cost"] = json!("1.2");
    assert!(post(&store, &cmax, &local).body["error"]["message"].as_str().unwrap().contains("must be a number of USD"));

    // 未传 cost：标为未定价（priced=false，cost=0），不编造价格；usage API 的 unpriced 计数正确反映
    let mut nocost = base_rec("no-cost");
    nocost.as_object_mut().unwrap().remove("cost");
    assert_eq!(post(&store, &nocost, &local).status, 200);
    let rows = store.get_requests("via=reported", NOW_MS, &local).body;
    assert_eq!(rows["unpriced"], 1);
}

#[test]
fn t_time_bounds_earliest_2000_and_future_1h_exact() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let now_ms = NOW_MS; // 12:00Z
    let now_ns = now_ms * 1_000_000;

    let mut ok_earliest = base_rec("t-2000");
    ok_earliest["t"] = json!("2000-01-01T00:00:00Z");
    assert_eq!(post_at(&store, &ok_earliest, now_ms).status, 200);

    let mut before_2000 = base_rec("t-1999");
    before_2000["t"] = json!("1999-12-31T23:59:59Z");
    assert_eq!(post_at(&store, &before_2000, now_ms).body["error"]["param"], "t");
    assert!(post_at(&store, &before_2000, now_ms).body["error"]["message"].as_str().unwrap().contains("2000-01-01"));

    // 恰好超前 1h：上游 `when.After(now.Add(ingestFuture))` 严格 >，恰好 1h 允许
    let exact_1h = format_rfc3339_ns(now_ns + 3_600 * 1_000_000_000);
    let mut fut_eq = base_rec("t-fut-eq");
    fut_eq["t"] = json!(exact_1h);
    assert_eq!(post_at(&store, &fut_eq, now_ms).status, 200);

    let over_1h = format_rfc3339_ns(now_ns + 3_601 * 1_000_000_000);
    let mut fut_over = base_rec("t-fut-over");
    fut_over["t"] = json!(over_1h);
    assert!(post_at(&store, &fut_over, now_ms).body["error"]["message"].as_str().unwrap().contains("is in the future"));

    let mut tnum = base_rec("t-num");
    tnum["t"] = json!(12345);
    assert!(post_at(&store, &tnum, now_ms).body["error"]["message"].as_str().unwrap().contains("as a string"));

    // 带时区偏移的合法 RFC3339 被解析成 UTC 纳秒（等价时间）
    assert!(parse_rfc3339_ns("2026-12-01T18:00:00+08:00").unwrap() > 0);
}

fn post_at(store: &LedgerStore, val: &Value, now_ms: i64) -> super::super::HttpReply {
    store.post_usage_ingest(
        serde_json::to_string(val).unwrap().as_bytes(),
        "application/json",
        now_ms,
        &CallerIdentity::local(),
    )
}

#[test]
fn permission_content_type_415_and_body_32mib_413_checks() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let bytes = serde_json::to_vec(&base_rec("perm")).unwrap();

    // 远端未共享 → 403 permission_error
    let remote = CallerIdentity::default();
    let r1 = store.post_usage_ingest(&bytes, "application/json", NOW_MS, &remote);
    assert_eq!(r1.status, 403);
    assert_eq!(r1.body["error"]["type"], "permission_error");

    // 浏览器来源无网关 Key → 403 拒绝写入
    let browser_no_key = CallerIdentity {
        local: true,
        from_browser: true,
        ..CallerIdentity::default()
    };
    let r2 = store.post_usage_ingest(&bytes, "application/json", NOW_MS, &browser_no_key);
    assert_eq!(r2.status, 403);
    assert!(r2.body["error"]["message"].as_str().unwrap().contains("a browser page may report usage only"));

    // 浏览器来源但有有效网关 Key（非受限）→ 放行
    let browser_with_key = CallerIdentity {
        local: true,
        from_browser: true,
        key_id: "gk-1".to_string(),
        ..CallerIdentity::default()
    };
    assert_eq!(store.post_usage_ingest(&bytes, "application/json", NOW_MS, &browser_with_key).status, 200);

    // 受限 Key 上报 → 403（上游 heldKey(who) 拒写：预算/模型/账户受限的 Key 不能写全局用量）
    let held = CallerIdentity {
        local: true,
        key_id: "gk-held".to_string(),
        limited: true,
        ..CallerIdentity::default()
    };
    let r3 = store.post_usage_ingest(&bytes, "application/json", NOW_MS, &held);
    assert_eq!(r3.status, 403);
    assert!(r3.body["error"]["message"].as_str().unwrap().contains("may not report usage"));

    // Content-Type 非 JSON → 415（放在权限之后，合法 Key 触发）
    let local = CallerIdentity::local();
    for ct in ["text/plain", "", "application/json; badparam", "text/json"] {
        let r = store.post_usage_ingest(&bytes, ct, NOW_MS, &local);
        assert_eq!(r.status, 415, "content-type {ct} must give 415");
    }
    assert_eq!(
        store.post_usage_ingest(&bytes, "application/json; charset=utf-8", NOW_MS, &local).status,
        200
    );

    // >32 MiB → 413 request_too_large（在 JSON 解析前拦截）
    let big_buf = vec![b'x'; INGEST_MAX_BODY + 1];
    let r413 = store.post_usage_ingest(&big_buf, "application/json", NOW_MS, &local);
    assert_eq!(r413.status, 413);
    assert_eq!(r413.body["error"]["type"], "request_too_large");
    assert!(r413.body["error"]["message"].as_str().unwrap().contains("33554432 bytes"));
}
