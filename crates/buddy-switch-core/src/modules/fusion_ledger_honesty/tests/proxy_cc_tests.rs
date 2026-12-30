use sha2::{Digest, Sha256};

use super::super::store::{ProxyLogInput, UsageSemantic};
use super::super::{sha256_hex, CallerIdentity, LedgerError, LedgerStore};

fn log_with(request_id: &str, input: u32, output: u32) -> ProxyLogInput {
    ProxyLogInput {
        request_id: request_id.to_string(),
        semantic: UsageSemantic {
            app_type: "claude".to_string(),
            provider_id: "prov-a".to_string(),
            model: "claude-sonnet-4-5".to_string(),
            input_token_semantics: 1,
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: 0,
            cache_creation_tokens: 0,
            status_code: 200,
        },
        cost_usd: 0.01 * input as f64 / 10.0,
        ..ProxyLogInput::default()
    }
}

#[test]
fn usage_semantic_sha256_matches_9_tuple_json() {
    let sem = UsageSemantic {
        app_type: "claude".to_string(),
        provider_id: "prov-a".to_string(),
        model: "m".to_string(),
        input_token_semantics: 1,
        input_tokens: 10,
        output_tokens: 5,
        cache_read_tokens: 2,
        cache_creation_tokens: 0,
        status_code: 200,
    };
    let expected_bytes = serde_json::to_vec(&("claude", "prov-a", "m", 1i64, 10u32, 5u32, 2u32, 0u32, 200u16)).unwrap();
    assert_eq!(sem.sha256(), sha256_hex(&expected_bytes));
    assert_eq!(sem.sha256().len(), 64);
    let direct = format!("{:x}", Sha256::digest(&expected_bytes));
    assert_eq!(sem.sha256(), direct);
}

#[test]
fn same_request_id_identical_semantic_dedups_zero_extra_rows() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let l1 = log_with("req-dup", 10, 5);

    let o1 = store.record_proxy_request(&l1, 1_796_000_000_000).unwrap();
    assert!(o1.inserted);
    assert!(!o1.collision);
    assert_eq!(o1.request_id, "req-dup");

    let o2 = store.record_proxy_request(&l1, 1_796_000_001_000).unwrap();
    assert!(o2.deduped);
    assert!(!o2.inserted);

    assert_eq!(
        store.with_conn(|c| Ok(c.query_row("SELECT COUNT(*) FROM proxy_request_logs", [], |r| r.get::<_, i64>(0))?)).unwrap(),
        1
    );
    assert_eq!(store.ledger_row_count().unwrap(), 1);
}

#[test]
fn collision_fallback_preserves_both_distinct_calls_with_same_request_id() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();

    let l1 = log_with("shared-id", 10, 5);
    let o1 = store.record_proxy_request(&l1, 1_796_000_000_000).unwrap();
    assert_eq!(o1.request_id, "shared-id");

    // 同 request_id 不同 tokens（如两个不同供应商各自分配了同名 id）→ :collision:<sha256>
    let l2 = log_with("shared-id", 20, 5);
    let o2 = store.record_proxy_request(&l2, 1_796_000_100_000).unwrap();
    assert!(o2.collision);
    assert!(o2.inserted);
    assert!(o2.request_id.starts_with("shared-id:collision:"));
    assert_eq!(o2.request_id, format!("shared-id:collision:{}", l2.semantic.sha256()));

    // 重复的第二次语义再来 → 走 fallback 去重，不插第 3 行
    let o2_again = store.record_proxy_request(&l2, 1_796_000_200_000).unwrap();
    assert!(o2_again.deduped);
    assert_eq!(o2_again.request_id, o2.request_id);

    // 第三个不同语义同 request_id → 自己的 collision 哈希键，三笔都保留，一分钱不少算
    let l3 = log_with("shared-id", 30, 8);
    let o3 = store.record_proxy_request(&l3, 1_796_000_300_000).unwrap();
    assert!(o3.collision);
    assert!(o3.request_id != o2.request_id && o3.request_id != o1.request_id);

    assert_eq!(
        store.with_conn(|c| Ok(c.query_row("SELECT COUNT(*) FROM proxy_request_logs", [], |r| r.get::<_, i64>(0))?)).unwrap(),
        3
    );
    let (cnt, input_sum): (i64, i64) = store.with_conn(|c| {
        Ok(c.query_row(
            "SELECT COUNT(*), COALESCE(SUM(input),0) FROM request_ledger WHERE origin='gateway'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }).unwrap();
    assert_eq!(cnt, 3);
    assert_eq!(input_sum, 10 + 20 + 30, "CC-PRX-43 collision fallback never drops token counts");

    // 失败请求记录状态码（status_code=502）不被去重吞掉
    let mut err_log = log_with("req-err", 0, 0);
    err_log.semantic.status_code = 502;
    store.record_proxy_request(&err_log, 1_796_000_400_000).unwrap();
    let status: i64 = store.with_conn(|c| {
        Ok(c.query_row("SELECT status FROM request_ledger WHERE request_id='req-err'", [], |r| r.get::<_, i64>(0))?)
    }).unwrap();
    assert_eq!(status, 502);
}

#[test]
fn session_log_placeholder_is_replaced_by_real_proxy_row() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();

    // 先写入一条 session_log 来源的同 request_id 占位行
    let mut seed = log_with("sess-p", 100, 50);
    seed.data_source = "session_log".to_string();
    store.with_conn(|c| {
        c.execute(
            "INSERT INTO proxy_request_logs (request_id, data_source, app_type, provider_id, model,
                input_token_semantics, input_tokens, output_tokens, cache_read_tokens,
                cache_creation_tokens, status_code) VALUES (?1, 'session_log', 'claude', 'old', 'm',
                1, 100, 50, 0, 0, 200)",
            rusqlite::params![seed.request_id],
        )?;
        Ok(())
    }).unwrap();

    let real = log_with("sess-p", 120, 60);
    let out = store.record_proxy_request(&real, 1_796_000_000_000).unwrap();
    assert!(out.replaced_session);
    assert!(out.inserted);
    assert!(!out.collision);
    assert_eq!(out.request_id, "sess-p");

    let ds: String = store.with_conn(|c| {
        Ok(c.query_row("SELECT data_source FROM proxy_request_logs WHERE request_id='sess-p'", [], |r| r.get::<_, String>(0))?)
    }).unwrap();
    assert_eq!(ds, "proxy");
}

#[test]
fn agy_streaming_nonbillable_enriches_without_overwriting_real_counters() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    store.with_conn(|c| {
        c.execute(
            "INSERT INTO proxy_request_logs (request_id, data_source, app_type, provider_id, model,
                input_token_semantics, input_tokens, output_tokens, cache_read_tokens,
                cache_creation_tokens, status_code) VALUES ('agy:s:1', 'agy_session', 'agy', 'g0', 'm',
                1, 500, 200, 0, 0, 200)",
            [],
        )?;
        Ok(())
    }).unwrap();

    let mut cb = log_with("agy:s:1", 0, 0);
    cb.semantic.app_type = "agy".to_string();
    cb.is_streaming = true;
    cb.latency_ms = 3456;
    cb.first_token_ms = Some(120);
    let out = store.record_proxy_request(&cb, 1_796_000_000_000).unwrap();
    assert!(out.enriched);
    assert!(!out.inserted);

    let (in_tok, out_tok, lat): (i64, i64, i64) = store.with_conn(|c| {
        Ok(c.query_row(
            "SELECT input_tokens, output_tokens, latency_ms FROM proxy_request_logs WHERE request_id='agy:s:1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?)
    }).unwrap();
    assert_eq!((in_tok, out_tok), (500, 200), "real counters never overwritten by zeros");
    assert_eq!(lat, 3456);
}

#[test]
fn collision_fallback_sha256_key_collision_refuses_write() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let l1 = log_with("same", 10, 5);
    store.record_proxy_request(&l1, 1_796_000_000_000).unwrap();

    // 人为在 fallback 键位置插入一个不同 semantic 且 data_source 不同的行，模拟极端冲突 → 必须报错拒写
    let l2 = log_with("same", 20, 5);
    let fallback = format!("same:collision:{}", l2.semantic.sha256());
    store.with_conn(|c| {
        c.execute(
            "INSERT INTO proxy_request_logs (request_id, data_source, app_type, provider_id, model,
                input_token_semantics, input_tokens, output_tokens, cache_read_tokens,
                cache_creation_tokens, status_code) VALUES (?1, 'other_source', 'x', 'y', 'z', 1, 1, 1, 0, 0, 200)",
            rusqlite::params![fallback],
        )?;
        Ok(())
    }).unwrap();

    let err = store.record_proxy_request(&l2, 1_796_000_100_000).unwrap_err();
    assert!(matches!(err, LedgerError::CollisionConflict(_)));
    assert_eq!(
        store.with_conn(|c| Ok(c.query_row("SELECT COUNT(*) FROM proxy_request_logs", [], |r| r.get::<_, i64>(0))?)).unwrap(),
        2,
        "neither l1 nor conflicting row was overwritten"
    );
}

#[test]
fn empty_proxy_request_id_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let mut l = log_with("", 1, 1);
    l.request_id = "".to_string();
    assert!(matches!(
        store.record_proxy_request(&l, 0),
        Err(LedgerError::InvalidArgument(_))
    ));
}

#[test]
fn proxy_rows_appear_in_requests_api_and_dedup_against_session_file() {
    let dir = tempfile::tempdir().unwrap();
    let store = LedgerStore::open_in_memory(dir.path()).unwrap();
    let now_ms = 1_767_000_000_000i64; // 2026-01-15T10:00:00Z 附近
    let l = log_with("req-from-proxy", 1000, 500);
    store.record_proxy_request(&l, now_ms).unwrap();

    // 会话文件随后又扫描到同一个 request_id → 不再重复入账（上游：网关服务的会话行删除其 log 来源行）
    let c = super::super::kept::SessionCall {
        t: super::super::format_rfc3339_ns(now_ms * 1_000_000),
        agent: "claude".to_string(),
        session: "s-proxy".to_string(),
        model: "claude-sonnet-4-5".to_string(),
        request_id: "req-from-proxy".to_string(),
        input: 1000,
        output: 500,
        cost_usd: 0.02,
        ..super::super::kept::SessionCall::default()
    };
    store.record_session_scan("s-proxy.jsonl", &[c], now_ms).unwrap();

    let page = store.get_requests("period=all", now_ms, &CallerIdentity::local());
    assert_eq!(page.status, 200);
    assert_eq!(page.body["total"], 1, "gateway-served request is never double counted via session file");
    assert_eq!(page.body["through"]["calls"], 1);
}
