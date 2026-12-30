use super::super::lexical::Bm25Index;
use super::super::model::*;
use super::fixture_record;

fn en_rec(id: &str, text: &str) -> MemoryRecord {
    fixture_record(id, text, KIND_FACT, SCOPE_GLOBAL)
}

#[test]
fn bm25_ranks_relevant_above_irrelevant() {
    let records = vec![
        en_rec("m_l1", "The team uses Rust for backend services and CLI tools"),
        en_rec("m_l2", "Preferred coffee order: oat milk latte in the morning"),
        en_rec("m_l3", "Rust is chosen for its memory safety and strong type system"),
    ];
    let index = Bm25Index::build(&records);
    let scores = index.score_query("Rust memory safety backend");
    let mut order: Vec<(usize, f64)> = scores
        .clone()
        .into_iter()
        .enumerate()
        .collect();
    order.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let ids: Vec<usize> = order.iter().map(|(i, _)| *i).collect();
    // 两条 Rust 相关记录排在咖啡记录之前
    assert_eq!(ids[2], 1);
    assert!(ids.contains(&0));
    assert!(ids.contains(&2));
    assert!(scores[0] > scores[1]);
    assert!(scores[2] > scores[1]);
}

#[test]
fn chinese_query_hits_chinese_record() {
    let records = vec![
        fixture_record("m_l4", "后端服务使用 Rust 编写，强调内存安全", KIND_FACT, SCOPE_GLOBAL),
        fixture_record("m_l5", "偏好早晨喝燕麦奶拿铁", KIND_PREFERENCE, SCOPE_GLOBAL),
    ];
    let index = Bm25Index::build(&records);
    let scores = index.score_query("Rust 内存安全 后端");
    assert!(scores[0] > scores[1]);
}

#[test]
fn rare_term_outranks_common_term() {
    let records = vec![
        en_rec("m_l6", "The deployment pipeline builds containers on every commit"),
        en_rec("m_l7", "The meeting notes cover the quarterly roadmap"),
    ];
    let index = Bm25Index::build(&records);
    let rare = index.score_doc(&["deployment".to_string()], 0);
    let common = index.score_doc(&["the".to_string()], 0);
    assert!(rare > common);
}

#[test]
fn repeated_query_term_is_deduped_in_bm25() {
    let records = vec![en_rec("m_l8", "cache cache cache invalidation strategy")];
    let index = Bm25Index::build(&records);
    let once = index.score_doc(&["cache".to_string()], 0);
    let twice = index.score_doc(&["cache".to_string(), "cache".to_string()], 0);
    assert!(once > 0.0);
    // 标准 BM25 不重复计查询词项，重复出现不改变分数
    assert_eq!(once, twice);
}

#[test]
fn empty_query_scores_zero() {
    let records = vec![en_rec("m_l9", "some text here")];
    let index = Bm25Index::build(&records);
    assert!(index.score_query("").iter().all(|s| *s == 0.0));
}

#[test]
fn avgdl_zero_guard_single_short_doc() {
    let records = vec![en_rec("m_l10", "hi")];
    let index = Bm25Index::build(&records);
    let scores = index.score_query("hi");
    assert!(scores[0] > 0.0);
}

#[test]
fn index_len_and_empty() {
    let empty = Bm25Index::build(&[]);
    assert!(empty.is_empty());
    let records = vec![en_rec("m_l11", "non empty")];
    assert_eq!(Bm25Index::build(&records).len(), 1);
}
