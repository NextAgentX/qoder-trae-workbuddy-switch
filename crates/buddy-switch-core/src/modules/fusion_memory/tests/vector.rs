use super::super::model::*;
use super::super::vector::*;
use super::super::lexical::tokenize;
use super::fixture_record;
use chrono::Utc;

/// 确定性本地向量替身：词项哈希到固定维度（不调用任何外部模型）。
struct HashProvider;

impl EmbeddingProvider for HashProvider {
    fn embed(&self, text: &str) -> Option<Vec<f32>> {
        let mut v = vec![0.0_f32; 8];
        for t in tokenize(text) {
            let h: u32 = t.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
            v[(h as usize) % 8] += 1.0;
        }
        Some(v)
    }
}

fn attach_embeddings(records: &mut [MemoryRecord]) {
    for m in records.iter_mut() {
        m.embedding = HashProvider.embed(&m.text);
    }
}

#[test]
fn cosine_basic_cases() {
    let a = vec![1.0, 0.0, 0.0];
    let b = vec![1.0, 0.0, 0.0];
    assert!((cosine(&a, &b) - 1.0).abs() < 1e-6);

    let ortho = vec![0.0, 1.0];
    let other = vec![1.0, 0.0];
    assert_eq!(cosine(&ortho, &other), 0.0);

    assert_eq!(cosine(&[], &[1.0]), 0.0);
    assert_eq!(cosine(&[1.0], &[1.0, 2.0]), 0.0);
    assert_eq!(cosine(&[0.0, 0.0], &[1.0, 1.0]), 0.0);
}

#[test]
fn rrf_fuse_combines_two_rankings() {
    let rankings = vec![
        vec!["a".to_string(), "b".to_string()],
        vec!["b".to_string(), "c".to_string()],
    ];
    let fused = rrf_fuse(&rankings, &[1.0, 1.0], RRF_K);
    let a = fused["a"];
    let b = fused["b"];
    assert!(b > a); // b 在两个榜单都出现
}

#[test]
fn lexical_fallback_without_provider() {
    let records = vec![
        fixture_record("m_v1", "后端服务使用 Rust 编写", KIND_FACT, SCOPE_GLOBAL),
        fixture_record("m_v2", "偏好燕麦奶拿铁", KIND_PREFERENCE, SCOPE_GLOBAL),
    ];
    let engine = SearchEngine::new(None, Utc::now());
    let hits = engine.search(&records, &MemoryFilter::default(), &SearchQuery {
        text: "Rust 后端".to_string(),
        limit: 10,
        min_score: None,
    });
    assert_eq!(hits[0].record.id, "m_v1");
    assert!(hits[0].vector_score == 0.0);
}

#[test]
fn hybrid_search_ranks_relevant_first() {
    let mut records = vec![
        fixture_record("m_v3", "Rust 后端服务内存安全与类型系统", KIND_FACT, SCOPE_GLOBAL),
        fixture_record("m_v4", "早晨燕麦奶拿铁偏好", KIND_PREFERENCE, SCOPE_GLOBAL),
        fixture_record("m_v5", "Rust 强类型与内存安全的工程实践", KIND_FACT, SCOPE_GLOBAL),
    ];
    attach_embeddings(&mut records);
    let engine = SearchEngine::new(Some(Box::new(HashProvider)), Utc::now());
    let hits = engine.search(&records, &MemoryFilter::default(), &SearchQuery {
        text: "Rust 内存安全".to_string(),
        limit: 10,
        min_score: None,
    });
    assert_eq!(hits[0].record.id, "m_v3");
    assert!(hits[0].vector_score > 0.0);
}

#[test]
fn pinned_and_scope_boosts_applied() {
    let mut pinned = fixture_record("m_v6", "普通正文内容", KIND_FACT, SCOPE_GLOBAL);
    pinned.pinned = Some(true);
    let scoped = fixture_record("m_v7", "另一篇正文内容", KIND_FACT, "project:acme");
    let engine = SearchEngine::new(None, Utc::now());
    let hits = engine.search(
        &[pinned.clone(), scoped.clone()],
        &MemoryFilter::default(),
        &SearchQuery {
            text: "正文".to_string(),
            limit: 10,
            min_score: None,
        },
    );
    assert_eq!(hits[0].record.id, "m_v6");
}

#[test]
fn ties_broken_stably_by_id() {
    let mut a = fixture_record("m_v8", "相同正文", KIND_FACT, SCOPE_GLOBAL);
    let mut b = fixture_record("m_v9", "相同正文", KIND_FACT, SCOPE_GLOBAL);
    // 相同更新时间，避免时间衰减差异
    let t = Utc::now();
    a.updated = t;
    b.updated = t;
    let engine = SearchEngine::new(None, t);
    let hits = engine.search(&[b.clone(), a.clone()], &MemoryFilter::default(), &SearchQuery {
        text: "相同正文".to_string(),
        limit: 10,
        min_score: None,
    });
    assert_eq!(hits[0].record.id, "m_v8");
    assert_eq!(hits[1].record.id, "m_v9");
}

#[test]
fn threshold_and_top_k_cutoff() {
    let records: Vec<_> = (0..5)
        .map(|i| {
            fixture_record(
                &format!("m_v{i}"),
                &format!("正文编号 {i}"),
                KIND_FACT,
                SCOPE_GLOBAL,
            )
        })
        .collect();
    let engine = SearchEngine::new(None, Utc::now());
    let hits = engine.search(&records, &MemoryFilter::default(), &SearchQuery {
        text: "正文".to_string(),
        limit: 2,
        min_score: None,
    });
    assert_eq!(hits.len(), 2);

    let strict = engine.search(&records, &MemoryFilter::default(), &SearchQuery {
        text: "正文".to_string(),
        limit: 10,
        min_score: Some(100.0),
    });
    assert!(strict.is_empty());
}

#[test]
fn dedup_candidates_groups_near_dups_and_keeps_pinned() {
    let mut records = vec![
        fixture_record("m_v10", "团队使用 Rust 编写后端服务", KIND_FACT, SCOPE_GLOBAL),
        fixture_record("m_v11", "团队用 Rust 编写后端服务", KIND_FACT, SCOPE_GLOBAL),
        fixture_record("m_v12", "完全不相关的早餐安排", KIND_PREFERENCE, SCOPE_GLOBAL),
    ];
    records[1].pinned = Some(true);
    let groups = dedup_candidates(&records, 0.5, 0.75);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].ids.len(), 2);
    assert_eq!(groups[0].kept, "m_v11");
    assert!(groups[0].merged_tags.is_empty());
}

#[test]
fn empty_query_lists_by_pinned_then_kind_then_recency() {
    let a = fixture_record("m_v13", "甲", KIND_FACT, SCOPE_GLOBAL);
    let mut b = fixture_record("m_v14", "乙", KIND_PREFERENCE, SCOPE_GLOBAL);
    b.pinned = Some(true);
    let engine = SearchEngine::new(None, Utc::now());
    let hits = engine.search(&[a.clone(), b.clone()], &MemoryFilter::default(), &SearchQuery::default());
    assert_eq!(hits[0].record.id, "m_v14");
}
