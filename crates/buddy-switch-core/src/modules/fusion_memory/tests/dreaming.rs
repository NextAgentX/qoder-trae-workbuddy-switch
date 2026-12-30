use super::super::dreaming::*;
use super::super::model::*;
use super::fixture_record;
use chrono::Utc;

struct StubSynth;

impl DistillSynthesizer for StubSynth {
    fn draft_merge(&self, _members: &[MemoryRecord]) -> Option<MergeDraft> {
        Some(MergeDraft {
            text: "合并后的统一正文".to_string(),
            kind: KIND_FACT.to_string(),
        })
    }
}

#[test]
fn cluster_groups_lexically_similar() {
    let records = vec![
        fixture_record("m_d1", "团队使用 Rust 编写后端服务", KIND_FACT, SCOPE_GLOBAL),
        fixture_record("m_d2", "团队用 Rust 编写后端服务", KIND_FACT, SCOPE_GLOBAL),
        fixture_record("m_d3", "早餐偏好燕麦奶拿铁", KIND_PREFERENCE, SCOPE_GLOBAL),
    ];
    let groups = cluster(&records);
    let pair: Vec<_> = groups.iter().filter(|g| g.len() == 2).collect();
    assert_eq!(pair.len(), 1);
    let mut ids: Vec<&str> = pair[0].iter().map(|&i| records[i].id.as_str()).collect();
    ids.sort();
    assert_eq!(ids, vec!["m_d1", "m_d2"]);
}

#[test]
fn negation_conflict_detected_and_excluded() {
    let records = vec![
        fixture_record("m_d4", "项目不允许使用外部 SDK", KIND_RULE, SCOPE_GLOBAL),
        fixture_record("m_d5", "项目允许使用外部 SDK", KIND_RULE, SCOPE_GLOBAL),
    ];
    let conflicts = detect_conflicts(&records);
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].kind, ConflictKind::Negation);

    let plan = build_plan(&records, None, Utc::now());
    assert!(plan.conflicts.len() == 1);
    assert!(plan.merges.is_empty());
}

#[test]
fn numeric_contradiction_detected() {
    let records = vec![
        fixture_record("m_d6", "每日额度上限 100 次调用", KIND_FACT, SCOPE_GLOBAL),
        fixture_record("m_d7", "每日额度上限 200 次调用", KIND_FACT, SCOPE_GLOBAL),
    ];
    let conflicts = detect_conflicts(&records);
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].kind, ConflictKind::ContradictoryFact);
}

#[test]
fn build_plan_extractive_merge_and_unreviewed_stale() {
    let old = Utc::now() - chrono::Duration::days(40);
    let mut stale = fixture_record("m_d8", "很久之前蒸馏的候选记忆内容", KIND_FACT, SCOPE_GLOBAL);
    stale.status = Some(STATUS_CANDIDATE.to_string());
    stale.updated = old;
    let records = vec![
        fixture_record("m_d9", "团队使用 Rust 编写后端服务", KIND_FACT, SCOPE_GLOBAL),
        fixture_record("m_d10", "团队用 Rust 编写后端服务", KIND_FACT, SCOPE_GLOBAL),
        stale,
    ];
    let plan = build_plan(&records, None, Utc::now());
    assert_eq!(plan.merges.len(), 1);
    assert_eq!(plan.merges[0].ids, vec!["m_d9", "m_d10"]);
    assert_eq!(plan.stale.len(), 1);
    assert_eq!(plan.stale[0].id, "m_d8");
    assert!(plan.before.is_some());
}

#[test]
fn synthesizer_injection_draft_used() {
    let records = vec![
        fixture_record("m_d11", "团队使用 Rust 编写后端服务", KIND_FACT, SCOPE_GLOBAL),
        fixture_record("m_d12", "团队用 Rust 编写后端服务", KIND_FACT, SCOPE_GLOBAL),
    ];
    let plan = build_plan(&records, Some(&StubSynth), Utc::now());
    assert_eq!(plan.merges[0].text, "合并后的统一正文");
}

#[test]
fn apply_merge_supersedes_members_and_records_change() {
    let mut records = vec![
        fixture_record("m_d13", "团队使用 Rust 编写后端服务", KIND_FACT, SCOPE_GLOBAL),
        fixture_record("m_d14", "团队用 Rust 编写后端服务", KIND_FACT, SCOPE_GLOBAL),
    ];
    let plan = build_plan(&records, Some(&StubSynth), Utc::now());
    let (changes, conflicts) = apply_distill_plan(&mut records, &plan, Utc::now());
    assert!(conflicts.is_empty());
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].action, CHANGE_MERGE);
    assert!(changes[0].new);
    let into = changes[0].into.as_ref().unwrap();
    let merged = records.iter().find(|m| &m.id == into).expect("合并记录应存在");
    assert_eq!(merged.text, "合并后的统一正文");
    for id in ["m_d13", "m_d14"] {
        let m = records.iter().find(|m| m.id == id).unwrap();
        assert_eq!(m.status.as_deref(), Some(STATUS_SUPERSEDED));
        assert_eq!(m.superseded_by.as_deref(), Some(into.as_str()));
    }
}

#[test]
fn apply_plan_is_idempotent_on_replay() {
    let mut records = vec![
        fixture_record("m_d15", "团队使用 Rust 编写后端服务", KIND_FACT, SCOPE_GLOBAL),
        fixture_record("m_d16", "团队用 Rust 编写后端服务", KIND_FACT, SCOPE_GLOBAL),
    ];
    let plan = build_plan(&records, Some(&StubSynth), Utc::now());
    let (first, _) = apply_distill_plan(&mut records, &plan, Utc::now());
    assert_eq!(first.len(), 1);
    let (second, _) = apply_distill_plan(&mut records, &plan, Utc::now());
    assert!(second.is_empty());
}

#[test]
fn undo_restores_members_and_removes_new_record() {
    let mut records = vec![
        fixture_record("m_d17", "团队使用 Rust 编写后端服务", KIND_FACT, SCOPE_GLOBAL),
        fixture_record("m_d18", "团队用 Rust 编写后端服务", KIND_FACT, SCOPE_GLOBAL),
    ];
    let plan = build_plan(&records, Some(&StubSynth), Utc::now());
    let (changes, _) = apply_distill_plan(&mut records, &plan, Utc::now());
    let restored = undo_plan(&mut records, &changes);
    assert_eq!(restored, 2);
    for id in ["m_d17", "m_d18"] {
        let m = records.iter().find(|m| m.id == id).unwrap();
        assert_eq!(m.status.as_deref(), Some(STATUS_ACTIVE));
        assert!(m.superseded_by.is_none());
    }
    assert!(changes.iter().all(|c| records.iter().all(|m| Some(&m.id) != c.into.as_ref())));
}

#[test]
fn fixed_member_protected_from_supersede() {
    let mut fixed = fixture_record("m_d19", "团队使用 Rust 编写后端服务", KIND_FACT, SCOPE_GLOBAL);
    fixed.origin = Some(ORIGIN_USER.to_string());
    let other = fixture_record("m_d20", "团队用 Rust 编写后端服务", KIND_FACT, SCOPE_GLOBAL);
    let mut records = vec![fixed.clone(), other];
    let plan = build_plan(&records, Some(&StubSynth), Utc::now());
    let (changes, _) = apply_distill_plan(&mut records, &plan, Utc::now());
    assert_eq!(changes.len(), 1);
    let kept = records.iter().find(|m| m.id == "m_d19").unwrap();
    assert_eq!(kept.status.as_deref(), Some(STATUS_ACTIVE));
    assert!(kept.superseded_by.is_none());
}

#[test]
fn prune_archives_then_removes_by_retention() {
    let old = Utc::now() - chrono::Duration::days(40);
    let mut candidate = fixture_record("m_d21", "过期候选", KIND_FACT, SCOPE_GLOBAL);
    candidate.status = Some(STATUS_CANDIDATE.to_string());
    candidate.updated = old;
    let mut archived = fixture_record("m_d22", "已归档已久", KIND_FACT, SCOPE_GLOBAL);
    archived.status = Some(STATUS_ARCHIVED.to_string());
    archived.updated = old;
    let mut fixed = fixture_record("m_d23", "用户手写保护", KIND_FACT, SCOPE_GLOBAL);
    fixed.origin = Some(ORIGIN_USER.to_string());
    fixed.updated = old;
    let mut recent = fixture_record("m_d24", "新近候选", KIND_FACT, SCOPE_GLOBAL);
    recent.status = Some(STATUS_CANDIDATE.to_string());

    let mut records = vec![candidate, archived, fixed, recent];
    let stats = prune(&mut records, Utc::now());
    assert_eq!(stats.archived, 1);
    assert_eq!(stats.removed, 1);
    assert!(records.iter().any(|m| m.id == "m_d23"));
    assert!(records.iter().any(|m| m.id == "m_d24"));
    assert!(records.iter().all(|m| m.id != "m_d22"));
}

#[test]
fn import_export_json_array_roundtrip() {
    let records = vec![
        fixture_record("m_d25", "第一条记忆", KIND_FACT, SCOPE_GLOBAL),
        fixture_record("m_d26", "第二条记忆", KIND_PREFERENCE, "project:acme"),
    ];
    let json = export_json(&records).expect("导出 JSON");
    let back = parse_import(&json).expect("解析 JSON");
    assert_eq!(back.len(), 2);
    assert_eq!(back[0].id, records[0].id);
}

#[test]
fn import_jsonl_and_markdown_and_corrupt() {
    let records = vec![fixture_record("m_d27", "JSONL 行记忆", KIND_FACT, SCOPE_GLOBAL)];
    let jsonl = export_jsonl(&records).expect("导出 JSONL");
    let back = parse_import(&jsonl).expect("解析 JSONL");
    assert_eq!(back.len(), 1);

    let md = "---\nkind: fact\nscope: project:acme\ntags: ops, deploy\n---\nMarkdown 正文内容";
    let back = parse_import(md).expect("解析 Markdown");
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].scope, "project:acme");
    let mut tags: Vec<&str> = back[0].tags.as_deref().unwrap_or(&[]).iter().map(String::as_str).collect();
    tags.sort();
    assert_eq!(tags, vec!["deploy", "ops"]);

    let bad_input = "{".repeat(3) + "not json";
    let bad = parse_import(&bad_input);
    assert!(bad.is_err());
}

#[test]
fn claudemem_mapping_and_stable_id() {
    assert_eq!(claudemem_kind("bugfix"), KIND_EPISODE);
    assert_eq!(claudemem_kind("gotcha"), KIND_FACT);
    assert_eq!(claudemem_kind("unknown-mode"), KIND_FACT);

    let id1 = claudemem_id("observation\x00acme\x001700000000000", "正文");
    let id2 = claudemem_id("observation\x00acme\x001700000000000", "正文");
    assert_eq!(id1, id2);
    assert!(id1.starts_with("m_cm"));

    let text = claudemem_observation_text(
        "标题",
        "叙述正文",
        &["事实一".to_string(), "事实二".to_string()],
        "副标题",
        "回退",
    );
    assert!(text.contains("标题"));
    assert!(text.contains("叙述正文"));
}
