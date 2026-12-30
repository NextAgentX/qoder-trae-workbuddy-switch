use chrono::Utc;

use super::super::model::*;
use super::fixture_record;

#[test]
fn record_serde_roundtrip_camel_case() {
    let mut rec = fixture_record("m_t1", "用户偏好用深色主题", KIND_PREFERENCE, SCOPE_GLOBAL);
    rec.prior_at = Some(Utc::now());
    let v = serde_json::to_value(&rec).expect("序列化");
    assert_eq!(v["supersededBy"], serde_json::Value::Null);
    assert!(v.get("priorAt").is_some());
    let back: MemoryRecord = serde_json::from_value(v).expect("反序列化");
    assert_eq!(back.id, rec.id);
    assert_eq!(back.text, rec.text);
    assert_eq!(back.prior_at, rec.prior_at);
}

#[test]
fn empty_text_rejected() {
    let mut rec = fixture_record("m_t2", "真实正文", KIND_FACT, SCOPE_GLOBAL);
    rec.text = "   ".to_string();
    assert!(matches!(rec.validate(), Err(MemoryError::InvalidText)));
}

#[test]
fn overlong_text_rejected() {
    let mut rec = fixture_record("m_t3", "x", KIND_FACT, SCOPE_GLOBAL);
    rec.text = "中".repeat(MAX_TEXT + 1);
    assert!(matches!(rec.validate(), Err(MemoryError::TooLong { .. })));
}

#[test]
fn invalid_kind_rejected() {
    let rec = super::raw_record("m_t4", "正文", "bogus", SCOPE_GLOBAL);
    assert!(matches!(rec.validate(), Err(MemoryError::InvalidKind(_))));
}

#[test]
fn scope_validation() {
    assert!(valid_scope(SCOPE_GLOBAL));
    assert!(valid_scope("project:acme/web"));
    assert!(valid_scope("agent:agent-12"));
    assert!(!valid_scope("project:"));
    assert!(!valid_scope("agent:"));
    assert!(!valid_scope("bogus"));
    assert!(!valid_scope("project:a\nb"));

    let rec = super::raw_record("m_t5", "正文", KIND_FACT, "project:");
    assert!(matches!(rec.validate(), Err(MemoryError::InvalidScope(_))));
}

#[test]
fn invalid_status_rejected() {
    let mut rec = fixture_record("m_t6", "正文", KIND_FACT, SCOPE_GLOBAL);
    rec.status = Some("unknown".to_string());
    assert!(matches!(rec.validate(), Err(MemoryError::InvalidStatus(_))));
}

#[test]
fn invalid_origin_rejected() {
    let mut rec = fixture_record("m_t7", "正文", KIND_FACT, SCOPE_GLOBAL);
    rec.origin = Some("ghost".to_string());
    assert!(matches!(rec.validate(), Err(MemoryError::InvalidOrigin(_))));
}

#[test]
fn importance_and_confidence_range() {
    let mut rec = fixture_record("m_t8", "正文", KIND_FACT, SCOPE_GLOBAL);
    rec.importance = Some(1.5);
    assert!(matches!(rec.validate(), Err(MemoryError::InvalidImportance(_))));
    rec.importance = Some(0.4);
    rec.confidence = Some(-0.1);
    assert!(matches!(rec.validate(), Err(MemoryError::InvalidConfidence(_))));
}

#[test]
fn embedding_must_be_finite_and_capped() {
    let mut rec = fixture_record("m_t9", "正文", KIND_FACT, SCOPE_GLOBAL);
    rec.embedding = Some(vec![f32::NAN]);
    assert!(matches!(rec.validate(), Err(MemoryError::InvalidEmbedding { .. })));

    let mut rec = fixture_record("m_t10", "正文", KIND_FACT, SCOPE_GLOBAL);
    rec.embedding = Some(vec![0.5; MAX_EMBED_DIM + 1]);
    assert!(matches!(rec.validate(), Err(MemoryError::InvalidEmbedding { .. })));

    let mut rec = fixture_record("m_t11", "正文", KIND_FACT, SCOPE_GLOBAL);
    rec.embedding = Some(vec![0.1, 0.2]);
    assert!(rec.validate().is_ok());
}

#[test]
fn clean_tags_normalizes() {
    let raw = [
        " #Web ",
        "WEB",
        " 前端 架构 ",
        "toolong-tag-that-exceeds-the-limited-length-for-sure-0123456789",
        "",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect::<Vec<_>>();
    let tags = clean_tags(&raw);
    assert_eq!(tags, vec!["web", "前端-架构"]);
}

#[test]
fn norm_folds_case_spaces_punctuation() {
    assert_eq!(norm("  Hello,  World! "), "hello, world");
    assert_eq!(norm("你好。"), "你好");
}

#[test]
fn content_hash_stable_and_distinct() {
    let h1 = content_hash_of("Hello World");
    let h2 = content_hash_of("hello world.");
    assert_eq!(h1, h2);
    let h3 = content_hash_of("其它正文");
    assert_ne!(h1, h3);
    assert_eq!(h1.len(), 64);
}

#[test]
fn fixed_and_live_flags() {
    let mut rec = fixture_record("m_t12", "正文", KIND_FACT, SCOPE_GLOBAL);
    assert!(!rec.is_fixed());
    rec.origin = Some(ORIGIN_USER.to_string());
    assert!(rec.is_fixed());

    let mut rec = fixture_record("m_t13", "正文", KIND_FACT, SCOPE_GLOBAL);
    rec.pinned = Some(true);
    assert!(rec.is_fixed());

    assert!(fixture_record("m_t14", "正文", KIND_FACT, SCOPE_GLOBAL).is_live());
    rec.status = Some(STATUS_ARCHIVED.to_string());
    assert!(!rec.is_live());
}

#[test]
fn finalize_fills_defaults() {
    let now = Utc::now();
    let rec = MemoryRecord {
        id: new_id(),
        text: "正文".to_string(),
        kind: KIND_FACT.to_string(),
        scope: SCOPE_GLOBAL.to_string(),
        tags: None,
        why: None,
        origin: None,
        status: None,
        superseded_by: None,
        pinned: None,
        sources: None,
        created: now,
        updated: now,
        edited: None,
        used: None,
        uses: None,
        reinforced: None,
        prior: None,
        prior_at: None,
        skill: None,
        embedding: None,
        importance: None,
        confidence: None,
        content_hash: None,
    };
    let rec = rec.finalize().expect("应通过校验");
    assert_eq!(rec.status.as_deref(), Some(STATUS_ACTIVE));
    assert_eq!(rec.origin.as_deref(), Some(ORIGIN_INFERRED));
    assert!(rec.content_hash.is_some());
}

#[test]
fn filter_matches_scopes_kinds_tags_status() {
    let rec = fixture_record("m_t15", "正文", KIND_RULE, "project:acme");
    let tags = vec!["ops".to_string()];
    let mut rec = rec;
    rec.tags = Some(clean_tags(&tags));

    let filter = MemoryFilter {
        scopes: vec!["project:acme".to_string()],
        kinds: vec![KIND_RULE.to_string()],
        tags: vec!["ops".to_string()],
        status: Some(STATUS_ACTIVE.to_string()),
        origins: vec![],
    };
    assert!(filter.matches(&rec));

    let wrong_scope = MemoryFilter {
        scopes: vec!["project:other".to_string()],
        ..Default::default()
    };
    assert!(!wrong_scope.matches(&rec));

    let missing_tag = MemoryFilter {
        tags: vec!["missing".to_string()],
        ..Default::default()
    };
    assert!(!missing_tag.matches(&rec));
}
