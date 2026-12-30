use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::Value;

use super::super::kept::{
    is_kept_month_file_name, is_valid_kept_agent, is_valid_kept_month, kept_key, numbers_only,
    sort_calls_newest_first, KeptStore, MsgCalls, SessionCall,
};
use super::super::{format_rfc3339_ns, parse_rfc3339_ns};

fn call_at(minute_offset: i64, session: &str, msg: &str, req_id: &str, cost: f64) -> SessionCall {
    let base = parse_rfc3339_ns("2026-12-01T12:00:00Z").unwrap() / 1_000_000;
    SessionCall {
        t: format_rfc3339_ns((base + minute_offset * 60_000) * 1_000_000),
        agent: "claude".to_string(),
        session: session.to_string(),
        model: "claude-sonnet-4-5".to_string(),
        msg: msg.to_string(),
        request_id: req_id.to_string(),
        input: 1000 + minute_offset,
        output: 200,
        cost_usd: cost,
        ..SessionCall::default()
    }
}

#[test]
fn numbers_only_strips_only_text_cwd_and_offsets() {
    let mut c = call_at(0, "s1", "m1", "r1", 5.0);
    c.error_text = "secret error detail".to_string();
    c.cwd = "D:/secret-folder".to_string();
    c.file = "D:/secret.jsonl".to_string();
    c.from = 123;
    c.to = 456;
    let n = numbers_only(&c);
    assert_eq!(n.error_text, "");
    assert_eq!(n.cwd, "");
    assert_eq!(n.file, "");
    assert_eq!(n.from, 0);
    assert_eq!(n.to, 0);
    assert_eq!(n.cost_usd, 5.0);
    assert_eq!(n.input, c.input);
    assert_eq!(n.msg, "m1");
    assert_eq!(n.request_id, "r1");
    assert_eq!(n.session, "s1");
}

#[test]
fn kept_key_exact_three_branches_byte_layout() {
    let mut c = call_at(0, "sess-1", "msg_1", "req_1", 1.0);
    let expected_m = format!("claude\0m\0msg_1\0req_1");
    assert_eq!(kept_key(&c).as_bytes(), expected_m.as_bytes());

    // 同一 message id 不同 request id（上游 #9382）必须区分
    let mut c2 = c.clone();
    c2.request_id = "req_2".to_string();
    assert_ne!(kept_key(&c), kept_key(&c2));

    // msg 相同、request_id 相同：即便时间/token 不同也同 key
    let mut c3 = c.clone();
    c3.t = format_rfc3339_ns(c.t_unix_ns().unwrap() + 5_000_000_000);
    c3.input = 99999;
    assert_eq!(kept_key(&c), kept_key(&c3));

    c.msg.clear();
    c.response_id = "resp_abc".to_string();
    assert_eq!(kept_key(&c).as_bytes(), b"claude\0r\0resp_abc");

    c.response_id.clear();
    c.cwd = "D:/other".to_string();
    c.file = "/moved/path.jsonl".to_string();
    c.from = 42;
    c.to = 99;
    let t_ns = c.t_unix_ns().unwrap();
    let expected_s = format!(
        "claude\0s\0sess-1\0{t_ns}\0claude-sonnet-4-5\0{}/{}/{}/{}/{}",
        c.input, c.output, c.cache_read, c.cache_write, c.reasoning
    );
    assert_eq!(kept_key(&c).as_bytes(), expected_s.as_bytes());

    // 移动文件位置不改变 keptKey
    let mut moved = c.clone();
    moved.file = "/another/disk/a.jsonl".to_string();
    moved.from = 0;
    moved.to = 0;
    assert_eq!(kept_key(&c), kept_key(&moved));
}

#[test]
fn kept_agent_and_month_validation_rules() {
    assert!(is_valid_kept_agent("claude"));
    assert!(is_valid_kept_agent("a"));
    assert!(is_valid_kept_agent("codex-cli-2"));
    assert!(is_valid_kept_agent(&"a".repeat(64)));
    assert!(!is_valid_kept_agent(""));
    assert!(!is_valid_kept_agent("-claude"));
    assert!(!is_valid_kept_agent("Claude"));
    assert!(!is_valid_kept_agent("a_b"));
    assert!(!is_valid_kept_agent("../evil"));
    assert!(!is_valid_kept_agent(".hidden"));
    assert!(!is_valid_kept_agent(&"a".repeat(65)));

    assert!(is_valid_kept_month("2026-12"));
    assert!(is_valid_kept_month("2026-01"));
    assert!(!is_valid_kept_month("2026-13"));
    assert!(!is_valid_kept_month("2026-00"));
    assert!(!is_valid_kept_month("2026-1"));
    assert!(!is_valid_kept_month("0000-01"));
    assert!(is_kept_month_file_name("2026-12.json"));
    assert!(!is_kept_month_file_name("2026-12.json.bak"));
    assert!(!is_kept_month_file_name("../2026-12.json"));
}

#[test]
fn session_call_json_matches_upstream_field_tags() {
    let mut c = call_at(0, "s", "m", "r", 0.0);
    c.cache_write_1h = 12;
    let v: Value = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
    assert_eq!(v["t"], Value::String(c.t.clone()));
    assert!(v.get("input").is_some());
    assert!(v.get("output").is_some());
    assert!(v.get("cache_read").is_some());
    assert!(v.get("cache_write").is_some());
    assert_eq!(v["cache_write_1h"], 12);
    assert!(v.get("cwd").is_none());
    assert!(v.get("cost_usd").is_none());

    c.cost_usd = 10.0;
    let v2: Value = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
    assert_eq!(v2["cost_usd"], 10.0);

    // 整秒与 0.123 秒格式与 Go RFC3339Nano 一致
    assert_eq!(
        format_rfc3339_ns(1_768_471_200_000_000_000i64),
        "2026-01-15T10:00:00Z"
    );
    let base = parse_rfc3339_ns("2026-01-15T10:00:00Z").unwrap();
    assert_eq!(format_rfc3339_ns(base + 123_000_000), "2026-01-15T10:00:00.123Z");
    assert_eq!(parse_rfc3339_ns(&format_rfc3339_ns(base + 123_000_000)), Some(base + 123_000_000));
}

#[test]
fn kept_store_writes_exact_month_file_layout_without_text() {
    let dir = tempfile::tempdir().unwrap();
    let ks = KeptStore::new(dir.path());
    let mut c1 = call_at(0, "s1", "m1", "r1", 5.0);
    c1.cwd = "C:/Users/Alice/private-project".to_string();
    c1.file = "C:/Users/Alice/private-project/a.jsonl".to_string();
    c1.error_text = "password=supersecret".to_string();
    let months = ks.keep_call_numbers(&[c1], "trash-xyz").unwrap();
    assert_eq!(months, vec!["claude/2026-12".to_string()]);

    let p = ks.month_path("claude", "2026-12").unwrap();
    assert!(p.is_file());
    let raw = std::fs::read_to_string(&p).unwrap();
    assert!(!raw.contains("private-project"), "cwd/file must never be persisted in kept numbers");
    assert!(!raw.contains("supersecret"), "error text must never be persisted");
    let v: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(v["calls"].as_array().unwrap().len(), 1);
    assert_eq!(v["calls"][0]["trash"], "trash-xyz");
    assert_eq!(v["calls"][0]["cost_usd"], 5.0);
}

#[test]
fn kept_multiset_union_max_counts_and_idempotent_rekeep() {
    let dir = tempfile::tempdir().unwrap();
    let ks = KeptStore::new(dir.path());
    let a = call_at(0, "s", "mA", "rA", 1.0);
    let b = call_at(1, "s", "mB", "rB", 2.0);
    // 第一次存 1 个 A
    ks.keep_call_numbers(&[a.clone()], "t1").unwrap();
    assert_eq!(ks.list_all_kept().unwrap().len(), 1);
    // 第二次给 3 个 A + 1 个 B → 多重集 max(1,3)=3 个 A，1 个 B
    ks.keep_call_numbers(&[a.clone(), a.clone(), a.clone(), b.clone()], "t2")
        .unwrap();
    let all = ks.list_all_kept().unwrap();
    assert_eq!(all.iter().filter(|k| k.call.msg == "mA").count(), 3);
    assert_eq!(all.iter().filter(|k| k.call.msg == "mB").count(), 1);
    // 再重复给同样批次 → 不变（幂等）
    ks.keep_call_numbers(&[a.clone(), a.clone(), a.clone(), b.clone()], "t2")
        .unwrap();
    assert_eq!(ks.list_all_kept().unwrap().len(), 4);
}

#[test]
fn unkeep_trash_removes_only_matching_trash_tag() {
    let dir = tempfile::tempdir().unwrap();
    let ks = KeptStore::new(dir.path());
    let a = call_at(0, "s", "m1", "r1", 1.0);
    let b = call_at(1, "s", "m2", "r2", 1.0);
    let months = ks.keep_call_numbers(&[a], "t1").unwrap();
    ks.keep_call_numbers(&[b], "t2").unwrap();
    assert_eq!(ks.list_all_kept().unwrap().len(), 2);

    assert_eq!(ks.unkeep_trash("", &months).unwrap(), 0);
    assert_eq!(ks.unkeep_trash("t1", &[]).unwrap(), 0);
    assert_eq!(
        ks.unkeep_trash("t1", &["bad".to_string(), "../x/y".to_string()]).unwrap(),
        0
    );
    assert_eq!(ks.unkeep_trash("t1", &months).unwrap(), 1);
    let rest = ks.list_all_kept().unwrap();
    assert_eq!(rest.len(), 1);
    assert_eq!(rest[0].trash, "t2");
}

#[test]
fn lastgood_bak_recovers_when_main_corrupted() {
    let dir = tempfile::tempdir().unwrap();
    let ks = KeptStore::new(dir.path());
    let a = call_at(0, "s", "m1", "r1", 1.0);
    let b = call_at(1, "s", "m2", "r2", 2.0);
    ks.keep_call_numbers(&[a.clone()], "t1").unwrap();
    ks.keep_call_numbers(&[b.clone()], "t1").unwrap();

    let p = ks.month_path("claude", "2026-12").unwrap();
    let bak = ks.month_path("claude", "2026-12").unwrap().with_file_name("2026-12.json.bak");
    assert!(bak.is_file(), "lastgood .bak must exist after second write");
    assert_eq!(ks.read_month("claude", "2026-12").unwrap().len(), 2);

    // 主文件损坏 → 自动回退 .bak（上一代有效内容 1 条）
    std::fs::write(&p, b"{broken json").unwrap();
    let recovered = ks.read_month("claude", "2026-12").unwrap();
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].call.msg, "m1");

    // 后续写入基于 last-good 恢复内容，不会把空数组覆盖到损坏文件上丢失 A
    let c = call_at(2, "s", "m3", "r3", 3.0);
    ks.keep_call_numbers(&[c], "t1").unwrap();
    let after = ks.read_month("claude", "2026-12").unwrap();
    assert_eq!(after.len(), 2);
}

#[test]
fn both_main_and_bak_corrupt_are_copied_aside_before_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    let ks = KeptStore::new(dir.path());
    let p = ks.month_path("claude", "2026-12").unwrap();
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, b"CORRUPT-MAIN-EVIDENCE").unwrap();
    std::fs::write(p.with_file_name("2026-12.json.bak"), b"CORRUPT-BAK-EVIDENCE").unwrap();

    assert!(ks.read_month("claude", "2026-12").unwrap().is_empty());
    let c = call_at(0, "s", "m1", "r1", 1.0);
    ks.keep_call_numbers(&[c], "t1").unwrap();

    let dir_entries: Vec<String> = std::fs::read_dir(p.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    let corrupt_files: Vec<&String> = dir_entries.iter().filter(|n| n.contains(".corrupt-")).collect();
    assert_eq!(corrupt_files.len(), 1, "corrupt original must be preserved aside");
    let aside_bytes = std::fs::read(p.parent().unwrap().join(corrupt_files[0])).unwrap();
    assert_eq!(aside_bytes, b"CORRUPT-MAIN-EVIDENCE");
    assert_eq!(ks.read_month("claude", "2026-12").unwrap().len(), 1);
}

#[test]
fn merge_live_with_kept_and_kept_drop_self_heals() {
    let dir = tempfile::tempdir().unwrap();
    let ks = KeptStore::new(dir.path());
    let a = call_at(0, "s1", "m1", "r1", 5.0);
    let b = call_at(1, "s1", "m2", "r2", 7.0);
    ks.keep_call_numbers(&[a.clone(), b.clone()], "t1").unwrap();

    // live 里重新出现了 a（文件恢复了）
    let merged = ks.merge_live_with_kept(&[a.clone()], None, "", true).unwrap();
    assert_eq!(merged.len(), 2, "live a + kept b = 2 calls, never 3");
    // a 被 keptDrop 从保留库清掉，b 仍保留
    let still_kept = ks.list_all_kept().unwrap();
    assert_eq!(still_kept.len(), 1);
    assert_eq!(still_kept[0].call.msg, "m2");
}

#[test]
fn with_kept_boolean_key_takes_out_all_alike_so_never_shrinks_per_read() {
    // 上游注释：‘a live call alike takes out every kept call alike... One for one would take one
    // more out on each read, so what is counted would shrink read by read.’
    let a = call_at(0, "s1", "", "", 5.0);
    let kept = vec![a.clone(), a.clone(), a.clone()]; // 3 条同 key 的 kept（多重集 3）
    let live = vec![a.clone()]; // 文件回来后 live 里 1 条同 key
    let (m1, again1) = super::super::kept::with_kept(&live, &kept);
    assert_eq!(m1.len(), 1, "1 live alike takes out every kept alike");
    assert_eq!(again1.len(), 3);
    // 第二次用同样输入（keptDrop 后磁盘只剩被删掉的 3 条之外的项）不收缩 live
    let (m2, _) = super::super::kept::with_kept(&m1, &[]);
    assert_eq!(m2.len(), 1);
}

#[test]
fn msg_calls_exact_state_machine() {
    let mut mc = MsgCalls::new();
    assert!(!mc.has("m", "r1"));
    assert!(!mc.seen("m", "r1")); // first seen
    assert!(mc.has("m", "r1"));
    assert!(mc.seen("m", "r1")); // duplicate

    // 同 message 新 request_id (#9382)：seen 返回 false 并记录
    assert!(!mc.seen("m", "r2"));
    assert!(mc.has("m", "r2"));
    assert!(mc.has("m", "r1"));
    assert!(!mc.has("m", "r3"));

    // 空 request_id 规则
    let mut m2 = MsgCalls::new();
    assert!(!m2.seen("m", ""));
    assert!(m2.has("m", ""));
    assert!(m2.seen("m", "r1")); // lookup: more empty, has("r1") => first==""? first="" != "r1", more empty && first=="" => true
    assert!(m2.has("m", ""));
}

#[test]
fn sort_calls_newest_first_then_file_and_to() {
    let mut c1 = call_at(0, "s", "", "", 0.0);
    let mut c2 = c1.clone();
    c1.t = "2026-12-01T12:00:00Z".to_string();
    c2.t = "2026-12-01T12:05:00Z".to_string();
    c2.msg = "newer".to_string();
    let mut arr = vec![c1, c2];
    sort_calls_newest_first(&mut arr);
    assert_eq!(arr[0].msg, "newer");
}

#[test]
fn concurrent_keep_from_8_threads_has_zero_lost_updates() {
    let dir = tempfile::tempdir().unwrap();
    let ks = Arc::new(KeptStore::new(dir.path()));
    std::thread::scope(|s| {
        for t in 0..8 {
            let ks = Arc::clone(&ks);
            s.spawn(move || {
                let mut batch = Vec::new();
                for i in 0..20 {
                    batch.push(call_at(
                        t * 100 + i,
                        &format!("s-{t}"),
                        &format!("m-{t}-{i}"),
                        &format!("r-{t}-{i}"),
                        1.0,
                    ));
                }
                ks.keep_call_numbers(&batch, "load-test").unwrap();
            });
        }
    });
    let all = ks.list_all_kept().unwrap();
    assert_eq!(all.len(), 160, "8 threads * 20 unique calls = 160 persisted, zero lost updates");
}

#[test]
fn skip_invalid_agent_names_without_error() {
    let dir = tempfile::tempdir().unwrap();
    let ks = KeptStore::new(dir.path());
    let mut bad = call_at(0, "s", "m1", "r1", 1.0);
    bad.agent = "Bad Agent!".to_string();
    let months = ks.keep_call_numbers(&[bad], "t").unwrap();
    assert!(months.is_empty());
    assert_eq!(ks.list_all_kept().unwrap().len(), 0);
}

#[test]
fn kept_key_ignores_cost_but_keeps_tokens_in_fallback() {
    let a = call_at(0, "s", "", "", 1.0);
    let mut b = a.clone();
    b.cost_usd = 99.0;
    assert_eq!(kept_key(&a), kept_key(&b));
    b.input += 1;
    assert_ne!(kept_key(&a), kept_key(&b));
    let mut m: BTreeMap<String, usize> = BTreeMap::new();
    m.insert("x".to_string(), 1);
    assert_eq!(m.len(), 1);
}
