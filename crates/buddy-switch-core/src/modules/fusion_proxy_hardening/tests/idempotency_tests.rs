//! 幂等扣费台账测试：首次扣费、同体重放不二次扣费、异体 409、并发 16 线程只扣 1 次、
//! 跨重启持久化、过期重算、键提取与指纹。

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use super::super::idempotency::*;

fn charge(n: Arc<AtomicUsize>) -> impl FnOnce() -> ChargeOutcome {
    move || {
        n.fetch_add(1, Ordering::SeqCst);
        ChargeOutcome {
            amount: 3,
            result_json: r#"{"model":"gpt-4o","usage":{"input":10,"output":5}}"#.to_string(),
            status: 200,
        }
    }
}

#[test]
fn first_call_bills_and_persists() {
    let ledger = IdempotencyLedger::open_in_memory().unwrap();
    let n = Arc::new(AtomicUsize::new(0));
    let out = ledger
        .execute(Some("key-1"), "POST", "/v1/chat", "body-a", 1_000, 3600, charge(n.clone()))
        .unwrap();
    match out {
        IdemOutcome::First(rec) => {
            assert_eq!(rec.amount, 3);
            assert_eq!(rec.status, 200);
            assert_eq!(rec.expires_at, 1_000 + 3600);
        }
        other => panic!("expected First, got {other:?}"),
    }
    assert_eq!(n.load(Ordering::SeqCst), 1);
    assert_eq!(ledger.record_count().unwrap(), 1);
}

#[test]
fn replay_same_body_does_not_charge_again() {
    let ledger = IdempotencyLedger::open_in_memory().unwrap();
    let n = Arc::new(AtomicUsize::new(0));
    let _ = ledger
        .execute(Some("k"), "POST", "/v1/chat", "body-a", 1_000, 3600, charge(n.clone()))
        .unwrap();
    let out = ledger
        .execute(Some("k"), "POST", "/v1/chat", "body-a", 1_100, 3600, charge(n.clone()))
        .unwrap();
    assert!(matches!(out, IdemOutcome::Replay(_)));
    assert_eq!(n.load(Ordering::SeqCst), 1);
    assert_eq!(ledger.record_count().unwrap(), 1);
}

#[test]
fn conflict_on_different_body() {
    let ledger = IdempotencyLedger::open_in_memory().unwrap();
    let n = Arc::new(AtomicUsize::new(0));
    let _ = ledger
        .execute(Some("k"), "POST", "/v1/chat", "body-a", 1_000, 3600, charge(n.clone()))
        .unwrap();
    let out = ledger
        .execute(Some("k"), "POST", "/v1/chat", "body-b", 1_100, 3600, charge(n.clone()))
        .unwrap();
    match out {
        IdemOutcome::Conflict(existing) => assert_eq!(existing.result_json.contains("gpt-4o"), true),
        other => panic!("expected Conflict, got {other:?}"),
    }
    assert_eq!(n.load(Ordering::SeqCst), 1);
}

#[test]
fn conflict_on_different_method_or_path() {
    let ledger = IdempotencyLedger::open_in_memory().unwrap();
    let n = Arc::new(AtomicUsize::new(0));
    let _ = ledger
        .execute(Some("k"), "POST", "/v1/chat", "body-a", 1_000, 3600, charge(n.clone()))
        .unwrap();
    let out = ledger
        .execute(Some("k"), "GET", "/v1/chat", "body-a", 1_100, 3600, charge(n.clone()))
        .unwrap();
    assert!(matches!(out, IdemOutcome::Conflict(_)));
    let out = ledger
        .execute(Some("k"), "POST", "/v1/models", "body-a", 1_100, 3600, charge(n.clone()))
        .unwrap();
    assert!(matches!(out, IdemOutcome::Conflict(_)));
    assert_eq!(n.load(Ordering::SeqCst), 1);
}

#[test]
fn missing_key_billed_directly_without_persist() {
    let ledger = IdempotencyLedger::open_in_memory().unwrap();
    let n = Arc::new(AtomicUsize::new(0));
    let out = ledger
        .execute(None, "POST", "/v1/chat", "body-a", 1_000, 3600, charge(n.clone()))
        .unwrap();
    match out {
        IdemOutcome::NoKeyBilled { amount, status, .. } => {
            assert_eq!(amount, 3);
            assert_eq!(status, 200);
        }
        other => panic!("expected NoKeyBilled, got {other:?}"),
    }
    assert_eq!(n.load(Ordering::SeqCst), 1);
    assert_eq!(ledger.record_count().unwrap(), 0);

    let out = ledger
        .execute(Some("  "), "POST", "/v1/chat", "body-a", 1_000, 3600, charge(n.clone()))
        .unwrap();
    assert!(matches!(out, IdemOutcome::NoKeyBilled { .. }));
    assert_eq!(ledger.record_count().unwrap(), 0);
}

#[test]
fn expired_record_is_re_billed() {
    let ledger = IdempotencyLedger::open_in_memory().unwrap();
    let n = Arc::new(AtomicUsize::new(0));
    let _ = ledger
        .execute(Some("k"), "POST", "/v1/chat", "body-a", 1_000, 100, charge(n.clone()))
        .unwrap();
    // now 2_000 > expires_at 1_100：视为新请求。
    let out = ledger
        .execute(Some("k"), "POST", "/v1/chat", "body-a", 2_000, 100, charge(n.clone()))
        .unwrap();
    assert!(matches!(out, IdemOutcome::First(_)));
    assert_eq!(n.load(Ordering::SeqCst), 2);
}

#[test]
fn sixteen_threads_same_key_charge_once() {
    let ledger = Arc::new(IdempotencyLedger::open_in_memory().unwrap());
    let n = Arc::new(AtomicUsize::new(0));
    let mut handles = Vec::new();
    for _ in 0..16 {
        let ledger = ledger.clone();
        let n = n.clone();
        handles.push(std::thread::spawn(move || {
            ledger
                .execute(Some("concurrent-k"), "POST", "/v1/chat", "body-x", 1_000, 3600, charge(n.clone()))
                .unwrap()
        }));
    }
    let mut first = 0;
    let mut replay = 0;
    for h in handles {
        match h.join().unwrap() {
            IdemOutcome::First(_) => first += 1,
            IdemOutcome::Replay(_) => replay += 1,
            other => panic!("unexpected outcome {other:?}"),
        }
    }
    assert_eq!(first, 1, "exactly one first execution");
    assert_eq!(replay, 15, "fifteen replays");
    assert_eq!(n.load(Ordering::SeqCst), 1, "charged exactly once");
    assert_eq!(ledger.record_count().unwrap(), 1);
}

#[test]
fn survives_restart_from_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("idem.sqlite");
    {
        let ledger = IdempotencyLedger::open(Some(path.to_str().unwrap())).unwrap();
        let n = Arc::new(AtomicUsize::new(0));
        let out = ledger
            .execute(Some("persist-k"), "POST", "/v1/chat", "body-a", 1_000, 3600, charge(n.clone()))
            .unwrap();
        assert!(matches!(out, IdemOutcome::First(_)));
        assert_eq!(n.load(Ordering::SeqCst), 1);
    }
    // 重新打开台账（模拟重启）。
    let ledger = IdempotencyLedger::open(Some(path.to_str().unwrap())).unwrap();
    let n = Arc::new(AtomicUsize::new(0));
    let out = ledger
        .execute(Some("persist-k"), "POST", "/v1/chat", "body-a", 1_200, 3600, charge(n.clone()))
        .unwrap();
    assert!(matches!(out, IdemOutcome::Replay(_)), "replay after restart");
    assert_eq!(n.load(Ordering::SeqCst), 0, "no second charge after restart");
    assert_eq!(ledger.record_count().unwrap(), 1);
}

#[test]
fn idempotency_key_header_extraction_priority() {
    let headers = [
        ("X-Idempotency-Key", "from-x"),
        ("Idempotency-Key", "from-standard"),
    ];
    assert_eq!(extract_idempotency_key(&headers).as_deref(), Some("from-standard"));

    let headers = [("x-idempotency-key", "from-x")];
    assert_eq!(extract_idempotency_key(&headers).as_deref(), Some("from-x"));

    let headers = [("Idempotency-Key", "  ")];
    assert_eq!(extract_idempotency_key(&headers), None);
}

#[test]
fn fingerprint_is_stable_and_body_sensitive() {
    let a = payload_fingerprint("POST", "/v1/chat", "body-a");
    let a2 = payload_fingerprint("POST", "/v1/chat", "body-a");
    let b = payload_fingerprint("POST", "/v1/chat", "body-b");
    assert_eq!(a, a2);
    assert_ne!(a, b);
    assert_eq!(a.len(), 64);
}

#[test]
fn prune_expired_removes_old_records() {
    let ledger = IdempotencyLedger::open_in_memory().unwrap();
    let n = Arc::new(AtomicUsize::new(0));
    let _ = ledger
        .execute(Some("old"), "POST", "/v1/chat", "a", 1_000, 100, charge(n.clone()))
        .unwrap();
    let _ = ledger
        .execute(Some("fresh"), "POST", "/v1/chat", "a", 1_000, 3600, charge(n.clone()))
        .unwrap();
    assert_eq!(ledger.record_count().unwrap(), 2);
    let removed = ledger.prune_expired(2_000).unwrap();
    assert_eq!(removed, 1);
    assert_eq!(ledger.record_count().unwrap(), 1);
    assert!(ledger.get("old").unwrap().is_none());
    assert!(ledger.get("fresh").unwrap().is_some());
}

#[test]
fn summarize_result_json_shape() {
    let v = summarize_result("gpt-4o", 12, 8, 3);
    assert_eq!(v["model"], "gpt-4o");
    assert_eq!(v["usage"]["input"], 12);
    assert_eq!(v["usage"]["output"], 8);
    assert_eq!(v["amount"], 3);
}
