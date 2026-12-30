use super::super::model::*;
use super::super::store::MemoryStore;
use super::fixture_record;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

fn temp_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fusion-mem-test-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).expect("临时目录");
    dir
}

#[test]
fn save_load_roundtrip() {
    let dir = temp_dir();
    let path = dir.join("memories.jsonl");
    let store = MemoryStore::open(&path).expect("打开空库");
    let rec = fixture_record("m_s1", "第一条持久化记忆", KIND_FACT, SCOPE_GLOBAL);
    store.upsert(rec.clone()).expect("写入");

    let reopened = MemoryStore::open(&path).expect("重开");
    let loaded = reopened.records().expect("读取");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].id, rec.id);
    assert_eq!(loaded[0].text, rec.text);
}

#[test]
fn corrupt_file_fails_closed_and_backed_up() {
    let dir = temp_dir();
    let path = dir.join("memories.jsonl");
    fs::write(&path, "{not-json-line}\n{another-broken}\n").expect("写入损坏文件");
    let result = MemoryStore::open(&path);
    assert!(matches!(result, Err(MemoryError::Corrupt { .. })));

    let backups: Vec<_> = fs::read_dir(&dir)
        .expect("目录可读")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name())
        .filter(|n| n.to_string_lossy().contains(".corrupt-"))
        .collect();
    assert_eq!(backups.len(), 1);
    // 原件未被清空
    let raw = fs::read_to_string(&path).expect("原件保留");
    assert!(raw.contains("another-broken"));
}

#[test]
fn upsert_dedupes_by_scope_and_norm_text() {
    let dir = temp_dir();
    let store = MemoryStore::open(dir.join("mem.jsonl")).expect("打开");
    let first = fixture_record("m_s2", "Rust 后端服务", KIND_FACT, SCOPE_GLOBAL);
    let second = fixture_record("m_s3", "rust 后端服务.", KIND_FACT, SCOPE_GLOBAL);
    let (_, added1) = store.upsert(first.clone()).expect("首条");
    let (merged, added2) = store.upsert(second).expect("重复正文");
    assert!(added1);
    assert!(!added2);
    assert_eq!(store.len().expect("计数"), 1);
    assert_eq!(merged.id, first.id);
}

#[test]
fn concurrent_writes_do_not_lose_records() {
    let dir = temp_dir();
    let store = Arc::new(MemoryStore::open(dir.join("mem.jsonl")).expect("打开"));
    let mut handles = Vec::new();
    for i in 0..16 {
        let store = store.clone();
        handles.push(std::thread::spawn(move || {
            let rec = fixture_record(&format!("m_s{i}"), &format!("并发记忆 {i}"), KIND_FACT, SCOPE_GLOBAL);
            store.upsert(rec).expect("并发写入");
        }));
    }
    for h in handles {
        h.join().expect("线程完成");
    }
    assert_eq!(store.len().expect("计数"), 16);
}

#[test]
fn import_skips_existing_records() {
    let dir = temp_dir();
    let store = MemoryStore::open(dir.join("mem.jsonl")).expect("打开");
    let existing = fixture_record("m_s4", "已存在记忆", KIND_FACT, SCOPE_GLOBAL);
    store.upsert(existing.clone()).expect("写入");
    let incoming = vec![
        existing.clone(),
        fixture_record("m_s5", "新导入记忆", KIND_FACT, SCOPE_GLOBAL),
    ];
    let added = store.import_records(&incoming).expect("导入");
    assert_eq!(added, 1);
    assert_eq!(store.len().expect("计数"), 2);
}

#[test]
fn missing_file_opens_empty() {
    let dir = temp_dir();
    let store = MemoryStore::open(dir.join("nope.jsonl")).expect("缺失文件视为空库");
    assert!(store.is_empty().expect("空库判定"));
}

#[test]
fn invalid_record_rejected_on_upsert() {
    let dir = temp_dir();
    let store = MemoryStore::open(dir.join("mem.jsonl")).expect("打开");
    let mut bad = fixture_record("m_s6", "正文", KIND_FACT, SCOPE_GLOBAL);
    bad.text = "   ".to_string();
    assert!(store.upsert(bad).is_err());
    assert!(store.is_empty().expect("空库判定"));
}
