//! P1 模块自测：计划 / 预检 / CAS / dry-run / 事务写盘 / 崩溃回滚 / 软链 Junction / 兼容包装 /
//! JSON 干跑预览。全部为真实行为断言；临时目录为自写 RAII `TempDir`，不依赖 `tempfile` crate。

use super::*;
use crate::modules::fusion_cfg_env::precheck::DocKind;
use crate::modules::fusion_config_io::options::infer_doc_kind;
use crate::modules::fusion_txn_recovery::txn::{
    begin_txn, commit_txn, FaultInjection, TxOp,
};
use crate::modules::fusion_txn_recovery::util::{sha256_file, sha256_hex};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use serde_json::json;

// ---------------------------------------------------------------------------
// RAII 临时目录（自写，基于 std::env::temp_dir，PID + 纳秒 + 原子计数器防碰撞）
// ---------------------------------------------------------------------------

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> io::Result<Self> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "w7p1-{}-{}-{}-{}",
            tag,
            std::process::id(),
            nanos,
            n
        ));
        fs::create_dir_all(&path)?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn write_item(path: &Path, content: &str) -> WriteItem {
    WriteItem::text(path.to_path_buf(), content)
}

// ---------------------------------------------------------------------------
// A. 计划 / 预检
// ---------------------------------------------------------------------------

#[test]
fn a01_toml_valid_passes_plan() {
    let tmp = TempDir::new("toml-ok").unwrap();
    let p = tmp.path().join("config.toml");
    let item = write_item(&p, "[model]\nname = \"x\"\n");
    let outcome = plan_config_write(&[item], &ConfigIoOptions::default()).unwrap();
    assert_eq!(outcome.targets.len(), 1);
    let t = &outcome.targets[0];
    assert_eq!(t.action, "create");
    assert_eq!(t.precheck_kind, Some("toml".to_string()));
    assert_eq!(t.precheck_passed, Some(true));
    assert!(!p.exists(), "计划阶段不得写盘");
}

#[test]
fn a02_toml_broken_rejected_precheck_failed() {
    let tmp = TempDir::new("toml-bad").unwrap();
    let p = tmp.path().join("config.toml");
    let item = write_item(&p, "name = = \"x\"\n");
    let err = plan_config_write(&[item], &ConfigIoOptions::default()).unwrap_err();
    assert_eq!(err.code, "precheck_failed");
    assert!(err.path.as_ref().unwrap().ends_with("config.toml"));
}

#[test]
fn a03_json_valid_passes_plan() {
    let tmp = TempDir::new("json-ok").unwrap();
    let p = tmp.path().join("config.json");
    let item = write_item(&p, r#"{"a":1,"b":[1,2]}"#);
    let outcome = plan_config_write(&[item], &ConfigIoOptions::default()).unwrap();
    assert_eq!(outcome.targets[0].precheck_kind, Some("json".to_string()));
    assert_eq!(outcome.targets[0].precheck_passed, Some(true));
}

#[test]
fn a04_json_trailing_garbage_rejected() {
    let tmp = TempDir::new("json-tail").unwrap();
    let p = tmp.path().join("config.json");
    let item = write_item(&p, r#"{"a":1} garbage"#);
    let err = plan_config_write(&[item], &ConfigIoOptions::default()).unwrap_err();
    assert_eq!(err.code, "precheck_failed");
}

#[test]
fn a05_json_broken_rejected() {
    let tmp = TempDir::new("json-bad").unwrap();
    let p = tmp.path().join("config.json");
    let item = write_item(&p, r#"{"a":}"#);
    let err = plan_config_write(&[item], &ConfigIoOptions::default()).unwrap_err();
    assert_eq!(err.code, "precheck_failed");
}

#[test]
fn a06_yaml_valid_passes_plan() {
    let tmp = TempDir::new("yaml-ok").unwrap();
    let p = tmp.path().join("config.yaml");
    let item = write_item(&p, "a: 1\nb: 2\n");
    let outcome = plan_config_write(&[item], &ConfigIoOptions::default()).unwrap();
    assert_eq!(outcome.targets[0].precheck_kind, Some("yaml".to_string()));
    assert_eq!(outcome.targets[0].precheck_passed, Some(true));
}

#[test]
fn a07_yaml_multi_document_rejected() {
    let tmp = TempDir::new("yaml-multi").unwrap();
    let p = tmp.path().join("config.yaml");
    let item = write_item(&p, "a: 1\n---\nb: 2\n");
    let err = plan_config_write(&[item], &ConfigIoOptions::default()).unwrap_err();
    assert_eq!(err.code, "precheck_failed");
}

#[test]
fn a08_yaml_broken_rejected() {
    let tmp = TempDir::new("yaml-bad").unwrap();
    let p = tmp.path().join("config.yml");
    let item = write_item(&p, "a: [1,\n");
    let err = plan_config_write(&[item], &ConfigIoOptions::default()).unwrap_err();
    assert_eq!(err.code, "precheck_failed");
}

#[test]
fn a09_dotenv_valid_passes_plan() {
    let tmp = TempDir::new("env-ok").unwrap();
    let p = tmp.path().join(".env");
    let item = write_item(&p, "A=1\n# comment\nB=two\n");
    let outcome = plan_config_write(&[item], &ConfigIoOptions::default()).unwrap();
    assert_eq!(outcome.targets[0].precheck_kind, Some("dotenv".to_string()));
    assert_eq!(outcome.targets[0].precheck_passed, Some(true));
}

#[test]
fn a10_dotenv_broken_rejected() {
    let tmp = TempDir::new("env-bad").unwrap();
    let p = tmp.path().join(".env");
    let item = write_item(&p, "B=\"unclosed\n");
    let err = plan_config_write(&[item], &ConfigIoOptions::default()).unwrap_err();
    assert_eq!(err.code, "precheck_failed");
}

#[test]
fn a11_infer_doc_kind_by_extension() {
    assert_eq!(infer_doc_kind(Path::new("x.toml")), Some(DocKind::Toml));
    assert_eq!(infer_doc_kind(Path::new("x.json")), Some(DocKind::Json));
    assert_eq!(infer_doc_kind(Path::new("x.yaml")), Some(DocKind::Yaml));
    assert_eq!(infer_doc_kind(Path::new("x.yml")), Some(DocKind::Yaml));
    assert_eq!(infer_doc_kind(Path::new(".env")), Some(DocKind::DotEnv));
    assert_eq!(infer_doc_kind(Path::new("settings.env")), Some(DocKind::DotEnv));
    assert_eq!(infer_doc_kind(Path::new("x.bin")), None);
}

#[test]
fn a12_unknown_extension_skips_precheck() {
    let tmp = TempDir::new("bin-precheck").unwrap();
    let p = tmp.path().join("payload.bin");
    let mut content = vec![0u8, 1, 2, 3, 255];
    content.push(b'\n');
    let item = WriteItem::bytes(p.to_path_buf(), content);
    let outcome = plan_config_write(&[item], &ConfigIoOptions::default()).unwrap();
    assert_eq!(outcome.targets[0].precheck_kind, None);
    assert_eq!(outcome.targets[0].precheck_passed, None);
}

#[test]
fn a13_nul_byte_in_text_doc_rejected() {
    let tmp = TempDir::new("nul").unwrap();
    let p = tmp.path().join("config.json");
    let item = WriteItem::bytes(p.to_path_buf(), vec![b'{', 0, b'}']);
    let err = plan_config_write(&[item], &ConfigIoOptions::default()).unwrap_err();
    assert_eq!(err.code, "nul_byte");
}

#[test]
fn a14_error_debug_and_json_omit_secret() {
    let tmp = TempDir::new("secret").unwrap();
    let p = tmp.path().join(".env");
    let secret = "sk-secret-value-123456";
    let item = write_item(&p, &format!("API_KEY=\"{secret}"));
    let err = plan_config_write(&[item], &ConfigIoOptions::default()).unwrap_err();
    let debug = format!("{:?}", err);
    let json = serde_json::to_string(&err).unwrap();
    assert!(!debug.contains(secret), "Debug 泄露密钥: {debug}");
    assert!(!json.contains(secret), "JSON 泄露密钥: {json}");
}

#[test]
fn a15_empty_whitespace_content_skips_precheck() {
    let tmp = TempDir::new("blank").unwrap();
    let p = tmp.path().join("config.toml");
    let item = write_item(&p, "   \n  \t ");
    let outcome = plan_config_write(&[item], &ConfigIoOptions::default()).unwrap();
    assert_eq!(outcome.targets[0].precheck_passed, Some(true));
    assert_eq!(outcome.targets[0].action, "create");
}

#[test]
fn a16_explicit_precheck_kind_overrides_extension() {
    let tmp = TempDir::new("override").unwrap();
    let p = tmp.path().join("weird.bin");
    // 显式指定 TOML：内容应按 TOML 解析。
    let mut opts = ConfigIoOptions::default();
    opts.precheck_kind = Some(DocKind::Toml);
    let item = write_item(&p, "name = = 1\n");
    let err = plan_config_write(&[item], &opts).unwrap_err();
    assert_eq!(err.code, "precheck_failed");
}

// ---------------------------------------------------------------------------
// B. CAS 与 dry-run
// ---------------------------------------------------------------------------

#[test]
fn b01_cas_correct_hash_passes() {
    let tmp = TempDir::new("cas-ok").unwrap();
    let p = tmp.path().join("config.json");
    fs::write(&p, r#"{"v":1}"#).unwrap();
    let sha = sha256_file(&p).unwrap();
    let item = WriteItem {
        path: p.to_path_buf(),
        content: r#"{"v":2}"#.as_bytes().to_vec(),
        expected_before_sha256: Some(sha),
    };
    let outcome = plan_config_write(&[item], &ConfigIoOptions::default()).unwrap();
    assert_eq!(outcome.targets[0].action, "overwrite");
    assert!(outcome.targets[0].expected_cas);
}

#[test]
fn b02_cas_wrong_hash_rejected_file_unchanged() {
    let tmp = TempDir::new("cas-bad").unwrap();
    let p = tmp.path().join("config.json");
    fs::write(&p, r#"{"v":1}"#).unwrap();
    let before = fs::read(&p).unwrap();
    let item = WriteItem {
        path: p.to_path_buf(),
        content: r#"{"v":2}"#.as_bytes().to_vec(),
        expected_before_sha256: Some("deadbeef".to_string()),
    };
    let err = plan_config_write(&[item], &ConfigIoOptions::default()).unwrap_err();
    assert_eq!(err.code, "cas_mismatch");
    assert_eq!(fs::read(&p).unwrap(), before);
}

#[test]
fn b03_cas_missing_target_rejected() {
    let tmp = TempDir::new("cas-miss").unwrap();
    let p = tmp.path().join("absent.json");
    let item = WriteItem {
        path: p.to_path_buf(),
        content: b"x".to_vec(),
        expected_before_sha256: Some("deadbeef".to_string()),
    };
    let err = plan_config_write(&[item], &ConfigIoOptions::default()).unwrap_err();
    assert_eq!(err.code, "cas_mismatch");
}

#[test]
fn b04_cas_hash_case_insensitive() {
    let tmp = TempDir::new("cas-case").unwrap();
    let p = tmp.path().join("config.json");
    fs::write(&p, "hello").unwrap();
    let sha = sha256_file(&p).unwrap();
    let upper = sha.to_uppercase();
    let item = WriteItem {
        path: p.to_path_buf(),
        content: r#"{"v":2}"#.as_bytes().to_vec(),
        expected_before_sha256: Some(upper),
    };
    let outcome = plan_config_write(&[item], &ConfigIoOptions::default()).unwrap();
    assert_eq!(outcome.targets[0].action, "overwrite");
}

#[test]
fn b05_dry_run_leaves_bytes_and_listing_unchanged() {
    let tmp = TempDir::new("dry-run").unwrap();
    let root = tmp.path().join("txn");
    let p = tmp.path().join("config.json");
    fs::write(&p, r#"{"v":1}"#).unwrap();
    let before = fs::read(&p).unwrap();
    let before_listing: Vec<_> = fs::read_dir(tmp.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    let mut opts = ConfigIoOptions::default();
    opts.dry_run = true;
    let item = write_item(&p, r#"{"v":2}"#);
    let outcome = write_config_transactional(&root, &[item], &opts).unwrap();
    assert!(!outcome.committed);
    assert_eq!(fs::read(&p).unwrap(), before);
    let after_listing: Vec<_> = fs::read_dir(tmp.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(after_listing, before_listing);
}

#[test]
fn b06_dry_run_does_not_create_txn_root() {
    let tmp = TempDir::new("dry-no-root").unwrap();
    let root = tmp.path().join("journal");
    let p = tmp.path().join("config.toml");
    let mut opts = ConfigIoOptions::default();
    opts.dry_run = true;
    let item = write_item(&p, "a = 1\n");
    write_config_transactional(&root, &[item], &opts).unwrap();
    assert!(!root.exists(), "dry-run 不得创建事务根目录");
}

// ---------------------------------------------------------------------------
// C. 事务写盘
// ---------------------------------------------------------------------------

#[test]
fn c01_create_new_file() {
    let tmp = TempDir::new("txn-create").unwrap();
    let root = tmp.path().join("txn");
    let p = tmp.path().join("fresh/new.bin");
    let item = WriteItem::bytes(p.to_path_buf(), b"hello".to_vec());
    let outcome = write_config_transactional(&root, &[item], &ConfigIoOptions::default()).unwrap();
    assert!(outcome.committed);
    assert_eq!(fs::read(&p).unwrap(), b"hello");
}

#[test]
fn c02_overwrite_existing_file() {
    let tmp = TempDir::new("txn-over").unwrap();
    let root = tmp.path().join("txn");
    let p = tmp.path().join("config.json");
    fs::write(&p, r#"{"v":1}"#).unwrap();
    let item = write_item(&p, r#"{"v":2}"#);
    let outcome = write_config_transactional(&root, &[item], &ConfigIoOptions::default()).unwrap();
    assert!(outcome.committed);
    assert_eq!(fs::read(&p).unwrap(), r#"{"v":2}"#.as_bytes());
}

#[test]
fn c03_multi_file_overwrite_different_dirs_bytes_correct() {
    let tmp = TempDir::new("txn-multi").unwrap();
    let root = tmp.path().join("txn");
    let a = tmp.path().join("sub/a.json");
    let b = tmp.path().join("other/b.toml");
    let c = tmp.path().join("deep/c.env");
    for p in [&a, &b, &c] {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
    }
    fs::write(&a, "{\"old\":1}").unwrap();
    fs::write(&b, "x = 1\n").unwrap();
    fs::write(&c, "OLD=1\n").unwrap();
    let items = vec![
        write_item(&a, "{\"new\":1}"),
        write_item(&b, "y = 2\n"),
        write_item(&c, "NEW=2\n"),
    ];
    let outcome = write_config_transactional(&root, &items, &ConfigIoOptions::default()).unwrap();
    assert!(outcome.committed);
    assert_eq!(outcome.targets.len(), 3);
    assert_eq!(fs::read(&a).unwrap(), b"{\"new\":1}");
    assert_eq!(fs::read(&b).unwrap(), b"y = 2\n");
    assert_eq!(fs::read(&c).unwrap(), b"NEW=2\n");
}

#[test]
fn c04_noop_file_action_not_rewritten() {
    let tmp = TempDir::new("txn-noop").unwrap();
    let root = tmp.path().join("txn");
    let p = tmp.path().join("config.json");
    fs::write(&p, r#"{"v":1}"#).unwrap();
    let before = fs::read(&p).unwrap();
    let item = write_item(&p, r#"{"v":1}"#);
    let outcome = write_config_transactional(&root, &[item], &ConfigIoOptions::default()).unwrap();
    assert!(!outcome.committed, "全部 noop 不应落盘");
    assert_eq!(outcome.targets[0].action, "noop");
    assert_eq!(fs::read(&p).unwrap(), before);
}

#[test]
fn c05_non_utf8_bytes_written_roundtrip() {
    let tmp = TempDir::new("txn-bin").unwrap();
    let root = tmp.path().join("txn");
    let p = tmp.path().join("blob.bin");
    let mut payload = Vec::with_capacity(512);
    for i in 0..512 {
        payload.push((i % 251) as u8);
    }
    let item = WriteItem::bytes(p.to_path_buf(), payload.clone());
    write_config_transactional(&root, &[item], &ConfigIoOptions::default()).unwrap();
    assert_eq!(fs::read(&p).unwrap(), payload);
}

#[test]
fn c06_after_sha256_matches_content() {
    let tmp = TempDir::new("txn-sha").unwrap();
    let root = tmp.path().join("txn");
    let p = tmp.path().join("config.json");
    let content = r#"{"k":"value"}"#;
    let item = write_item(&p, content);
    let outcome = write_config_transactional(&root, &[item], &ConfigIoOptions::default()).unwrap();
    assert_eq!(outcome.targets[0].after_sha256, sha256_hex(content.as_bytes()));
    assert_eq!(outcome.targets[0].bytes_len, content.len());
}

#[test]
fn c07_missing_parent_dir_created_on_write() {
    let tmp = TempDir::new("txn-mkdir").unwrap();
    let root = tmp.path().join("txn");
    let p = tmp.path().join("a/b/c/config.toml");
    let item = write_item(&p, "k = \"v\"\n");
    let outcome = write_config_transactional(&root, &[item], &ConfigIoOptions::default()).unwrap();
    assert!(outcome.committed);
    assert!(p.exists());
}

#[test]
fn c08_two_items_both_reported() {
    let tmp = TempDir::new("txn-two").unwrap();
    let root = tmp.path().join("txn");
    let a = tmp.path().join("a.json");
    let b = tmp.path().join("b.json");
    let items = vec![write_item(&a, "{}"), write_item(&b, "[]")];
    let outcome = write_config_transactional(&root, &items, &ConfigIoOptions::default()).unwrap();
    assert_eq!(outcome.targets.len(), 2);
    assert_eq!(outcome.total_bytes, 2 + 2);
}

// ---------------------------------------------------------------------------
// D. 崩溃与回滚
// ---------------------------------------------------------------------------

fn crash_layout(work: &Path) -> (Vec<PathBuf>, Vec<String>, Vec<WriteItem>) {
    let root = work.join("root");
    let layout = vec![
        (root.join("a.txt"), "alpha v1".as_bytes().to_vec()),
        (root.join("sub/b.txt"), "beta v1".as_bytes().to_vec()),
        (root.join("d.txt"), "delta v1".as_bytes().to_vec()),
        (root.join("e.txt"), "epsilon v1".as_bytes().to_vec()),
    ];
    let mut targets = Vec::new();
    let mut before = Vec::new();
    for (p, c) in &layout {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, c).unwrap();
        before.push(sha256_file(p).unwrap());
        targets.push(p.clone());
    }
    let items: Vec<WriteItem> = targets
        .iter()
        .enumerate()
        .map(|(i, p)| WriteItem::bytes(p.to_path_buf(), format!("crash-new v{i}").into_bytes()))
        .collect();
    (targets, before, items)
}

#[test]
fn d01_in_process_failure_at_op1_restores_all_then_retry_succeeds() {
    let tmp = TempDir::new("rb-1").unwrap();
    let root = tmp.path().join("txn");
    let (targets, before, items) = crash_layout(tmp.path());
    let ops: Vec<TxOp> = items
        .iter()
        .map(|it| TxOp {
            target: it.path.clone(),
            content: it.content.clone(),
            expected_before_sha256: None,
        })
        .collect();
    let txn = begin_txn(&root, ops, "rb-inject-1").unwrap();
    let fault = FaultInjection {
        fail_before_op_index: Some(1),
        simulate_hard_crash: false,
    };
    let err = commit_txn(txn, Some(fault)).unwrap_err();
    assert!(err.message.contains("注入故障"));
    for (i, p) in targets.iter().enumerate() {
        assert_eq!(sha256_file(p).unwrap(), before[i], "op {i} 未回滚");
    }
    // 写前恢复 + 再写一遍应成功。
    let outcome = write_config_transactional(&root, &items, &ConfigIoOptions::default()).unwrap();
    assert!(outcome.committed);
    for (i, p) in targets.iter().enumerate() {
        assert_eq!(fs::read(p).unwrap(), format!("crash-new v{i}").as_bytes());
    }
}

#[test]
fn d02_in_process_failure_at_op0_restores_all() {
    let tmp = TempDir::new("rb-0").unwrap();
    let root = tmp.path().join("txn");
    let (targets, before, items) = crash_layout(tmp.path());
    let ops: Vec<TxOp> = items
        .iter()
        .map(|it| TxOp {
            target: it.path.clone(),
            content: it.content.clone(),
            expected_before_sha256: None,
        })
        .collect();
    let txn = begin_txn(&root, ops, "rb-inject-0").unwrap();
    let fault = FaultInjection {
        fail_before_op_index: Some(0),
        simulate_hard_crash: false,
    };
    let _ = commit_txn(txn, Some(fault)).unwrap_err();
    for (i, p) in targets.iter().enumerate() {
        assert_eq!(sha256_file(p).unwrap(), before[i], "op {i} 未回滚");
    }
}

/// 子进程硬杀：环境变量指示 child 进入事务并在指定点 `exit(137)`。
fn run_hard_kill_child(filter: &str, at: usize, work: &Path) -> std::process::Output {
    let exe = std::env::current_exe().expect("current_exe");
    std::process::Command::new(exe)
        .arg(filter)
        .arg("--nocapture")
        .env("WBSP1_CRASH_CHILD", "1")
        .env("WBSP1_TMP", work)
        .env("WBSP1_CRASH_AT", at.to_string())
        .output()
        .expect("启动硬杀子进程")
}

#[test]
fn d03_hard_kill_child_at_op0_recovers_and_restores() {
    if std::env::var_os("WBSP1_CRASH_CHILD").is_some() {
        let work = PathBuf::from(std::env::var("WBSP1_TMP").expect("WBSP1_TMP"));
        let at = std::env::var("WBSP1_CRASH_AT")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let (_targets, _before, items) = crash_layout(&work);
        let ops: Vec<TxOp> = items
            .iter()
            .map(|it| TxOp {
                target: it.path.clone(),
                content: it.content.clone(),
                expected_before_sha256: None,
            })
            .collect();
        let txn = begin_txn(&work.join("txn"), ops, "child-p1").unwrap();
        let fault = FaultInjection {
            fail_before_op_index: Some(at),
            simulate_hard_crash: true,
        };
        let _ = commit_txn(txn, Some(fault));
        return;
    }

    let tmp = TempDir::new("hk-0").unwrap();
    let work = tmp.path().to_path_buf();
    let (targets, before, _) = crash_layout(&work);
    let out = run_hard_kill_child("d03_hard_kill_child_at_op0_recovers_and_restores", 0, &work);
    assert!(!out.status.success(), "子进程应被硬杀");
    assert_eq!(
        out.status.code(),
        Some(137),
        "子进程应以 exit(137) 退出，stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let report = recover_on_startup(&work.join("txn")).unwrap();
    assert_eq!(report["rolledBack"].as_u64().unwrap(), 1);
    for (i, p) in targets.iter().enumerate() {
        assert_eq!(sha256_file(p).unwrap(), before[i], "op {i} 未恢复");
    }
    let second = recover_on_startup(&work.join("txn")).unwrap();
    assert_eq!(second["rolledBack"].as_u64().unwrap(), 0, "第二次恢复必须幂等");
}

#[test]
fn d04_hard_kill_child_mid_recovers_restores_idempotent() {
    if std::env::var_os("WBSP1_CRASH_CHILD").is_some() {
        let work = PathBuf::from(std::env::var("WBSP1_TMP").expect("WBSP1_TMP"));
        let at = std::env::var("WBSP1_CRASH_AT")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(2);
        let (_targets, _before, items) = crash_layout(&work);
        let ops: Vec<TxOp> = items
            .iter()
            .map(|it| TxOp {
                target: it.path.clone(),
                content: it.content.clone(),
                expected_before_sha256: None,
            })
            .collect();
        let txn = begin_txn(&work.join("txn"), ops, "child-p1-mid").unwrap();
        let fault = FaultInjection {
            fail_before_op_index: Some(at),
            simulate_hard_crash: true,
        };
        let _ = commit_txn(txn, Some(fault));
        return;
    }

    let tmp = TempDir::new("hk-mid").unwrap();
    let work = tmp.path().to_path_buf();
    let (targets, before, _) = crash_layout(&work);
    let out = run_hard_kill_child("d04_hard_kill_child_mid_recovers_restores_idempotent", 2, &work);
    assert_eq!(out.status.code(), Some(137));
    let report = recover_on_startup(&work.join("txn")).unwrap();
    assert!(report["rolledBack"].as_u64().unwrap() >= 1);
    for (i, p) in targets.iter().enumerate() {
        assert_eq!(sha256_file(p).unwrap(), before[i], "op {i} 未恢复");
    }
    let second = recover_on_startup(&work.join("txn")).unwrap();
    assert_eq!(second["rolledBack"].as_u64().unwrap(), 0);
}

#[test]
fn d05_corrupt_manifest_quarantined_target_kept() {
    let tmp = TempDir::new("corrupt").unwrap();
    let root = tmp.path().join("txn");
    let keep = tmp.path().join("keep.txt");
    fs::write(&keep, b"safe").unwrap();
    let txn_dir = root.join("broken");
    fs::create_dir_all(&txn_dir).unwrap();
    fs::write(txn_dir.join("manifest.json"), "{ not json").unwrap();
    let report = recover_on_startup(&root).unwrap();
    assert_eq!(report["corruptQuarantined"].as_u64().unwrap(), 1);
    assert!(txn_dir.join("manifest.corrupt").exists());
    assert_eq!(fs::read(&keep).unwrap(), b"safe");
}

#[test]
fn d06_concurrent_cas_only_one_wins() {
    let tmp = TempDir::new("cas-conc").unwrap();
    let root = tmp.path().join("txn");
    let p = tmp.path().join("shared.json");
    fs::write(&p, r#"{"v":0}"#).unwrap();
    let base_sha = sha256_file(&p).unwrap();
    let winners = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut handles = Vec::new();
    for i in 0..4 {
        let p = p.clone();
        let root = root.clone();
        let sha = base_sha.clone();
        let winners = winners.clone();
        handles.push(std::thread::spawn(move || -> Result<(), String> {
            let item = WriteItem {
                path: p,
                content: format!(r#"{{"v":{i}}}"#).into_bytes(),
                expected_before_sha256: Some(sha),
            };
            let opts = ConfigIoOptions::default();
            match write_config_transactional(&root, &[item], &opts) {
                Ok(outcome) if outcome.committed => {
                    winners.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    Ok(())
                }
                Ok(_) => Err("not committed".to_string()),
                Err(e) => Err(e.code),
            }
        }));
    }
    let mut errs = Vec::new();
    for h in handles {
        errs.push(h.join().unwrap());
    }
    assert_eq!(winners.load(std::sync::atomic::Ordering::SeqCst), 1);
    let final_bytes = fs::read(&p).unwrap();
    assert!(final_bytes.starts_with(b"{\"v\":"));
    assert!(serde_json::from_slice::<serde_json::Value>(&final_bytes).is_ok());
    assert_eq!(errs.iter().filter(|r| r.is_err()).count(), 3);
}

// ---------------------------------------------------------------------------
// E. 软链 / Junction
// ---------------------------------------------------------------------------

#[test]
#[cfg(unix)]
fn e01_unix_symlink_preserved_after_txn_write() {
    use std::os::unix::fs::symlink;
    let tmp = TempDir::new("unix-link").unwrap();
    let root = tmp.path().join("txn");
    let target = tmp.path().join("real.json");
    let link = tmp.path().join("link.json");
    fs::write(&target, b"first").unwrap();
    symlink(&target, &link).unwrap();

    let item = WriteItem::bytes(link.to_path_buf(), b"second".to_vec());
    let outcome = write_config_transactional(&root, &[item], &ConfigIoOptions::default()).unwrap();
    assert!(outcome.committed);
    assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    assert_eq!(fs::read(&target).unwrap(), b"second");
    assert_eq!(outcome.targets[0].resolved_target, target);
}

#[test]
#[cfg(windows)]
fn e02_windows_junction_dir_write_correct() {
    let tmp = TempDir::new("junction").unwrap();
    let real_dir = tmp.path().join("real");
    let link_dir = tmp.path().join("link");
    fs::create_dir_all(&real_dir).unwrap();
    std::process::Command::new("cmd")
        .args([
            "/C",
            "mklink",
            "/J",
            link_dir.to_string_lossy().as_ref(),
            real_dir.to_string_lossy().as_ref(),
        ])
        .output()
        .expect("创建 Junction");
    assert!(link_dir.exists());

    let root = tmp.path().join("txn");
    let via_link = link_dir.join("config.json");
    let item = write_item(&via_link, r#"{"junction":true}"#);
    let outcome = write_config_transactional(&root, &[item], &ConfigIoOptions::default()).unwrap();
    assert!(outcome.committed);
    assert_eq!(fs::read(&via_link).unwrap(), r#"{"junction":true}"#.as_bytes());
    assert_eq!(fs::read(real_dir.join("config.json")).unwrap(), r#"{"junction":true}"#.as_bytes());

    // 清理：先删 Junction（rmdir 不穿透删除目标目录），再删真实目录。
    std::process::Command::new("cmd")
        .args(["/C", "rmdir", link_dir.to_string_lossy().as_ref()])
        .output()
        .ok();
    assert!(!link_dir.exists());
}

#[test]
fn e03_plain_path_resolves_to_lexical_normalized() {
    let tmp = TempDir::new("plain-path").unwrap();
    let p = tmp.path().join("a/b/../c/./config.json");
    let item = write_item(&p, "{}");
    let outcome = plan_config_write(&[item], &ConfigIoOptions::default()).unwrap();
    let resolved = &outcome.targets[0].resolved_target;
    assert!(!resolved.components().any(|c| matches!(c, std::path::Component::CurDir)));
    assert!(!resolved.components().any(|c| matches!(c, std::path::Component::ParentDir)));
}

#[test]
fn e04_write_text_preserving_symlink_matches_plain_write() {
    let tmp = TempDir::new("compat-text").unwrap();
    let plain = tmp.path().join("plain.json");
    let preserved = tmp.path().join("preserved.json");
    let content = r#"{"ok":true}"#;
    crate::modules::config::atomic_write_bytes(&plain, content.as_bytes()).unwrap();
    write_text_preserving_symlink(&preserved, content).unwrap();
    assert_eq!(fs::read(&plain).unwrap(), fs::read(&preserved).unwrap());
    assert_eq!(sha256_file(&plain).unwrap(), sha256_file(&preserved).unwrap());
}

// ---------------------------------------------------------------------------
// F. 兼容包装与启动恢复
// ---------------------------------------------------------------------------

#[test]
fn f01_compat_non_txn_matches_config_atomic_bytes() {
    let tmp = TempDir::new("compat-non-txn").unwrap();
    let a = tmp.path().join("a.bin");
    let b = tmp.path().join("b.bin");
    let payload: Vec<u8> = (0..64).map(|i| (i * 7 % 251) as u8).collect();
    write_bytes_with_config_atomic(&a, &payload, false, &tmp.path().join("txn")).unwrap();
    crate::modules::config::atomic_write_bytes(&b, &payload).unwrap();
    assert_eq!(fs::read(&a).unwrap(), payload);
    assert_eq!(fs::read(&a).unwrap(), fs::read(&b).unwrap());
}

#[test]
fn f02_compat_non_txn_write_correct() {
    let tmp = TempDir::new("compat-write").unwrap();
    let p = tmp.path().join("settings.env");
    write_bytes_with_config_atomic(&p, b"K=v\n", false, &tmp.path().join("txn")).unwrap();
    assert_eq!(fs::read(&p).unwrap(), b"K=v\n");
}

#[test]
fn f03_compat_txn_path_write_correct() {
    let tmp = TempDir::new("compat-txn").unwrap();
    let root = tmp.path().join("txn");
    let p = tmp.path().join("settings.json");
    write_bytes_with_config_atomic(&p, b"{}", true, &root).unwrap();
    assert_eq!(fs::read(&p).unwrap(), b"{}");
}

#[test]
fn f04_recover_missing_root_empty_report() {
    let tmp = TempDir::new("recover-miss").unwrap();
    let report = recover_on_startup(&tmp.path().join("no-such-root")).unwrap();
    assert_eq!(report["rolledBack"].as_u64().unwrap(), 0);
    assert_eq!(report["committedCleaned"].as_u64().unwrap(), 0);
    assert_eq!(report["corruptQuarantined"].as_u64().unwrap(), 0);
}

#[test]
fn f05_recover_committed_txn_cleaned_report_fields() {
    let tmp = TempDir::new("recover-ok").unwrap();
    let root = tmp.path().join("txn");
    let p = tmp.path().join("m.txt");
    fs::write(&p, b"v1").unwrap();
    let ops = vec![TxOp {
        target: p.clone(),
        content: b"v2".to_vec(),
        expected_before_sha256: None,
    }];
    let txn = begin_txn(&root, ops, "gc1").unwrap();
    commit_txn(txn, None).unwrap();
    let report = recover_on_startup(&root).unwrap();
    assert_eq!(report["committedCleaned"].as_u64().unwrap(), 1);
    assert_eq!(fs::read(&p).unwrap(), b"v2");
    let second = recover_on_startup(&root).unwrap();
    assert_eq!(second["committedCleaned"].as_u64().unwrap(), 0);
}

// ---------------------------------------------------------------------------
// G. JSON 干跑预览
// ---------------------------------------------------------------------------

#[test]
fn g01_preview_valid_returns_targets_no_disk_change() {
    let tmp = TempDir::new("preview-ok").unwrap();
    let p = tmp.path().join("config.json");
    fs::write(&p, r#"{"v":1}"#).unwrap();
    let before = fs::read(&p).unwrap();
    let input = serde_json::to_string(&json!([{
        "path": p,
        "content": r#"{"v":2}"#
    }]))
    .unwrap();
    let v = config_io_transaction_preview(input).unwrap();
    assert!(v["ok"].as_bool().unwrap());
    assert_eq!(v["targets"].as_array().unwrap().len(), 1);
    assert_eq!(fs::read(&p).unwrap(), before);
}

#[test]
fn g02_preview_empty_list_err() {
    let err = config_io_transaction_preview("[]".to_string()).unwrap_err();
    assert!(err.contains("为空"));
}

#[test]
fn g03_preview_invalid_json_err() {
    let err = config_io_transaction_preview("{ not json".to_string()).unwrap_err();
    assert!(err.contains("JSON"));
}

#[test]
fn g04_preview_secret_not_in_output() {
    let tmp = TempDir::new("preview-secret").unwrap();
    let p = tmp.path().join(".env");
    let secret = "sk-secret-xyz-99999";
    let input = serde_json::to_string(&json!([{
        "path": p,
        "content": format!("API_KEY=\"{secret}")
    }]))
    .unwrap();
    let v = config_io_transaction_preview(input).unwrap();
    let out = serde_json::to_string(&v).unwrap();
    assert!(!out.contains(secret));
}

#[test]
fn g05_preview_empty_path_err() {
    let err = config_io_transaction_preview(r#"[{"path": "", "content": "x"}]"#.to_string())
        .unwrap_err();
    assert!(err.contains("path"));
}

#[test]
fn g06_preview_precheck_failure_ok_false() {
    let tmp = TempDir::new("preview-bad").unwrap();
    let p = tmp.path().join("config.json");
    let input = serde_json::to_string(&json!([{
        "path": p,
        "content": "{"
    }]))
    .unwrap();
    let v = config_io_transaction_preview(input).unwrap();
    assert!(!v["ok"].as_bool().unwrap());
    assert_eq!(v["error"]["code"].as_str().unwrap(), "precheck_failed");
}

#[test]
fn g07_preview_non_array_err() {
    let err = config_io_transaction_preview(r#"{"path": "x"}"#.to_string()).unwrap_err();
    assert!(err.contains("数组"));
}

// ---------------------------------------------------------------------------
// H. 其它边界
// ---------------------------------------------------------------------------

#[test]
fn h01_fail_if_missing_rejects_new() {
    let tmp = TempDir::new("fail-miss").unwrap();
    let p = tmp.path().join("absent.toml");
    let mut opts = ConfigIoOptions::default();
    opts.fail_if_missing = true;
    let item = write_item(&p, "k = 1\n");
    let err = plan_config_write(&[item], &opts).unwrap_err();
    assert_eq!(err.code, "invalid_arg");
}

#[test]
fn h02_recovered_before_write_flag_after_prepared_crash() {
    let tmp = TempDir::new("flag-recover").unwrap();
    let root = tmp.path().join("txn");
    let p = tmp.path().join("p.txt");
    fs::write(&p, b"persisted").unwrap();
    let before = sha256_file(&p).unwrap();
    let ops = vec![TxOp {
        target: p.clone(),
        content: b"new".to_vec(),
        expected_before_sha256: None,
    }];
    let txn = begin_txn(&root, ops, "leftover").unwrap();
    // 丢弃 ActiveTxn 模拟 prepared 阶段崩溃（残留事务目录）。
    drop(txn);
    let item = WriteItem::bytes(p.to_path_buf(), b"new".to_vec());
    let outcome = write_config_transactional(&root, &[item], &ConfigIoOptions::default()).unwrap();
    assert!(outcome.recovered_before_write);
    assert_eq!(outcome.recovered_rolled_back, 1);
    assert_eq!(sha256_file(&p).unwrap() != before, true);
}
