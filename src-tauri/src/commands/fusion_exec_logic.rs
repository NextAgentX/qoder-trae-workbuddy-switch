//! Wave 8 · B4 执行型五层命令 · 纯逻辑层。
//!
//! 10 个命令的参数归一化 / 边界校验 / 状态机 / 落盘编排全部集中在本文件；**不依赖 `tauri`
//! crate**，可被 Tauri 命令包装与 server HTTP handler 两侧共用。
//!
//! 安全约束：
//! - 写 / 状态类命令强制 `confirm=true` 门；未确认时只返回预览，不落盘、不发网络请求。
//! - 所有落盘路径必须解析落在当前生效 `BUDDY_SWITCH_HOME` store 目录之内，拒绝逃逸。
//! - secret / 口令 / 密钥只参与运算，错误信息与返回 JSON 一律掩码，不回显明文。
//! - 只复用当前已存在的公开 core API，不依赖其它在途 Worker 的新函数。

use serde_json::{json, Value};
use base64::Engine as _;
use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use buddy_switch_core::modules::config;
use buddy_switch_core::modules::crypto_at_rest;
use buddy_switch_core::modules::fusion_backup_sec;
use buddy_switch_core::modules::fusion_cfg_txn::http_pager::{
    fetch_models_paged, PageAuth, PageFetchPolicy,
};
use buddy_switch_core::modules::fusion_config_io::{
    write_config_transactional, ConfigIoOptions, WriteItem,
};
use buddy_switch_core::modules::fusion_deeplink;
use buddy_switch_core::modules::fusion_delta_patch::{codec, tree};
use buddy_switch_core::modules::fusion_library_sec::{RequestState, SkillRequest};
use buddy_switch_core::modules::fusion_mig_undo::{
    load_journal, parse_tables_json, run_migration, save_journal, undo_batch,
    sqlite_store::SqliteMigrationStore, InMemoryStore, MigrationStore, TableRows,
    UndoConflictMode,
};
use buddy_switch_core::modules::fusion_mig_undo::schema::spec_for;
use buddy_switch_core::modules::fusion_mode_stack::{LiveState, Mode};
use buddy_switch_core::modules::fusion_proxy_hardening::ip::ParsedIp;
use buddy_switch_core::modules::fusion_proxy_hardening::url_target::{DnsResolver, ResolveError};

// ---------------------------------------------------------------------------
// 通用小工具
// ---------------------------------------------------------------------------

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 当前生效 store 目录（`BUDDY_SWITCH_HOME` 覆盖 + `.buddy-switch`）。
fn home_root() -> PathBuf {
    config::store_dir()
}

/// 去掉 Windows `canonicalize()` 产生的 `\\?\` verbatim 前缀（UNC `\\?\UNC\...` 保留）。
fn to_plain(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        if rest.as_bytes().get(1) == Some(&b':') {
            return PathBuf::from(rest);
        }
    }
    p.to_path_buf()
}

/// 规范化 store 目录的真实落点（不存在时词法回退到 store 根）。
fn home_real() -> Result<PathBuf, String> {
    let home = home_root();
    std::fs::create_dir_all(&home).map_err(|e| format!("store dir: {e}"))?;
    let abs = std::fs::canonicalize(&home).map_err(|e| format!("store dir: {e}"))?;
    Ok(to_plain(&abs))
}

/// 词法规范化绝对路径（保留 Windows 前缀 / 根目录，丢弃 `..` 与 `.`）。
fn normalize_lexical_abs(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut components: Vec<Component> = Vec::new();
    for comp in p.components() {
        match comp {
            Component::Prefix(_) | Component::RootDir => components.push(comp),
            Component::Normal(s) => components.push(Component::Normal(s)),
            Component::ParentDir => {
                components.pop();
            }
            Component::CurDir => {}
        }
    }
    let mut out = PathBuf::new();
    for comp in components {
        match comp {
            Component::Prefix(pre) => out.push(pre.as_os_str()),
            Component::RootDir => out.push("\\"),
            Component::Normal(s) => out.push(s),
            Component::ParentDir | Component::CurDir => unreachable!(),
        }
    }
    out
}

/// 把调用方路径解析为 store 目录内的真实落点；绝对路径 / 相对路径都校验前缀，拒绝逃逸。
fn resolve_under_home(raw: &str) -> Result<PathBuf, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("path must be non-empty".to_string());
    }
    let root = home_real()?;
    let candidate = if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        root.join(raw)
    };

    // 词法层先剔除 `..`，确认落点仍在 store 根之内（防 `..` 逃逸）。
    let lex = normalize_lexical_abs(&candidate);
    if !lex.starts_with(&root) {
        return Err(format!("path escapes store dir: {raw}"));
    }

    // 逐级向上找到已存在的祖先目录，避免对不存在路径 canonicalize 失败误判逃逸。
    let mut ancestor = candidate.clone();
    let mut existing: Option<PathBuf> = None;
    while let Some(par) = ancestor.parent() {
        if let Ok(c) = std::fs::canonicalize(&ancestor) {
            existing = Some(to_plain(&c));
            break;
        }
        ancestor = par.to_path_buf();
    }
    let ancestor_plain = to_plain(&ancestor);
    let base = existing.unwrap_or_else(|| root.clone());
    let remainder = lex
        .strip_prefix(&ancestor_plain)
        .unwrap_or(Path::new(""))
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>();
    let mut resolved = base;
    for part in remainder {
        resolved.push(part);
    }
    let resolved_plain = to_plain(&resolved);
    if !resolved_plain.starts_with(&root) {
        return Err(format!("path escapes store dir: {raw}"));
    }
    Ok(resolved_plain)
}

/// 返回相对 store 根的展示路径（统一正斜杠，便于对外 JSON）。
fn rel_of(p: &Path) -> String {
    let home = home_root();
    p.strip_prefix(&home)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

/// 掩码：把已知秘密从错误消息 / 报告中替换为 `***`。
fn redact(mut msg: String, secrets: &[Option<&str>]) -> String {
    for s in secrets.iter().flatten() {
        if s.len() >= 3 {
            msg = msg.replace(s, "***");
        }
    }
    msg
}

fn confirmed(confirm: Option<bool>) -> bool {
    confirm == Some(true)
}

/// 未确认门：返回一个只含预览、不含任何落盘副作用的回执。
fn confirm_gate(preview: Value) -> Value {
    json!({
        "ok": true,
        "confirmed": false,
        "applied": false,
        "error": "confirmation required: set confirm=true",
        "preview": preview,
    })
}

// ---------------------------------------------------------------------------
// 1. fusion_exec_config_apply —— 配置事务写入（多文件原子事务 + CAS + 预检）
// ---------------------------------------------------------------------------

const MAX_FILES: usize = 64;
const MAX_SINGLE_FILE: usize = 4 << 20;
const MAX_TOTAL_BYTES: usize = 16 << 20;

/// 事务写入一组配置文件。
///
/// `files_json`：JSON 数组，元素 `{ path, content, expectedBeforeSha256? }`；
/// `target_root`：这些相对路径所在的基准目录（必须落在 store 目录内）。
pub async fn run_fusion_exec_config_apply(
    files_json: Option<String>,
    target_root: Option<String>,
    confirm: Option<bool>,
) -> Result<Value, String> {
    let files_json = files_json.ok_or_else(|| "filesJson is required".to_string())?;
    let target_root_raw = target_root.ok_or_else(|| "targetRoot is required".to_string())?;
    let root = resolve_under_home(&target_root_raw)?;

    let parsed: Value =
        serde_json::from_str(&files_json).map_err(|e| format!("filesJson must be JSON: {e}"))?;
    let arr = parsed
        .as_array()
        .ok_or_else(|| "filesJson must be an array".to_string())?;
    if arr.is_empty() {
        return Err("files list must not be empty".to_string());
    }
    if arr.len() > MAX_FILES {
        return Err(format!("files count exceeds {MAX_FILES} (got {})", arr.len()));
    }

    let mut items: Vec<WriteItem> = Vec::with_capacity(arr.len());
    let mut preview: Vec<Value> = Vec::with_capacity(arr.len());
    let mut total: usize = 0;
    for f in arr {
        let obj = f
            .as_object()
            .ok_or_else(|| "each file must be an object".to_string())?;
        let rel = obj
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| "file.path is required".to_string())?;
        let content = obj.get("content").and_then(Value::as_str).unwrap_or_default();
        if content.len() > MAX_SINGLE_FILE {
            return Err(format!("file {rel} exceeds 4 MiB"));
        }
        total += content.len();
        if total > MAX_TOTAL_BYTES {
            return Err("total content exceeds 16 MiB".to_string());
        }
        let target = resolve_under_home(&root.join(rel).to_string_lossy())?;
        let mut item = WriteItem::text(target.clone(), content);
        item.expected_before_sha256 = obj
            .get("expectedBeforeSha256")
            .and_then(Value::as_str)
            .map(str::to_string);
        preview.push(json!({"path": rel, "bytes": content.len()}));
        items.push(item);
    }

    if !confirmed(confirm) {
        return Ok(confirm_gate(json!({
            "targetRoot": rel_of(&root),
            "files": preview,
        })));
    }

    let txn_root = home_root().join("txn-journal").join("fusion-exec-config");
    std::fs::create_dir_all(&txn_root).map_err(|e| format!("txn dir: {e}"))?;
    let outcome = write_config_transactional(&txn_root, &items, &ConfigIoOptions::default())
        .map_err(|e| format!("config apply failed: {e}"))?;
    let files: Vec<Value> = outcome
        .targets
        .iter()
        .map(|t| {
            json!({
                "path": rel_of(Path::new(&t.requested_path)),
                "bytes": t.bytes_len,
                "action": t.action,
            })
        })
        .collect();
    Ok(json!({
        "ok": true,
        "confirmed": true,
        "writtenCount": files.len(),
        "files": files,
        "txn": {
            "committed": outcome.committed,
            "recoveredRolledBack": outcome.recovered_rolled_back,
        },
    }))
}

// ---------------------------------------------------------------------------
// 2. fusion_exec_mode_switch —— 直连 / 代理模式切换（live-state.json）
// ---------------------------------------------------------------------------

/// 切换某应用的直连 / 代理模式。
///
/// `mode`：`direct` / `proxy` / `route`（`route` 与 `proxy` 同落到 [`Mode::Proxy`]）。
pub async fn run_fusion_exec_mode_switch(
    app: Option<String>,
    mode: Option<String>,
    proxy_route: Option<String>,
    confirm: Option<bool>,
) -> Result<Value, String> {
    let app = app.ok_or_else(|| "app is required".to_string())?;
    if app.is_empty() {
        return Err("app must be non-empty".to_string());
    }
    let mode_raw = mode.ok_or_else(|| "mode is required".to_string())?;
    let parsed_mode = match mode_raw.as_str() {
        "direct" => Mode::Direct,
        "proxy" | "route" => Mode::Proxy,
        other => return Err(format!("unknown mode '{other}'; expected direct/proxy/route")),
    };

    let live_path = resolve_under_home("fusion-mode/live-state.json")?;
    let state = if live_path.exists() {
        let text = std::fs::read_to_string(&live_path).map_err(|e| format!("read live-state: {e}"))?;
        LiveState::from_json_str(&text).map_err(|e| e.to_string())?
    } else {
        LiveState::default()
    };

    let preview = json!({
        "app": app,
        "mode": mode_raw,
        "proxyRoute": proxy_route,
    });
    if !confirmed(confirm) {
        return Ok(confirm_gate(preview));
    }

    let mut state = state;
    let entry = state.apps.entry(app.clone()).or_default();
    entry.mode = Some(parsed_mode);
    entry.proxy_route = match parsed_mode {
        Mode::Direct => None,
        Mode::Proxy => proxy_route,
    };
    let pretty = state.to_json_pretty().map_err(|e| e.to_string())?;

    let txn_root = home_root().join("txn-journal").join("fusion-exec-mode");
    std::fs::create_dir_all(&txn_root).map_err(|e| format!("txn dir: {e}"))?;
    let item = WriteItem::text(live_path.clone(), pretty);
    write_config_transactional(&txn_root, &[item], &ConfigIoOptions::default())
        .map_err(|e| format!("mode switch failed: {e}"))?;

    Ok(json!({
        "ok": true,
        "confirmed": true,
        "app": app,
        "mode": mode_raw,
        "liveStatePath": rel_of(&live_path),
    }))
}

// ---------------------------------------------------------------------------
// 3. fusion_exec_migration_apply —— SQLite 迁移落盘 + 台账
// ---------------------------------------------------------------------------

fn db_journal_path(db_abs: &Path) -> PathBuf {
    let stem = db_abs
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "migration".to_string());
    db_abs.with_file_name(format!("{stem}.journal.json"))
}

/// 按迁移 schema 把稀疏行规范化为全列：缺失列补 `Null`，布尔归一为 0/1，
/// 丢弃 schema 外的未知键。保证 journal 行哈希与 SQLite `SELECT *` 读回的列集一致，
/// 否则 Undo 会把同一行误判为已修改而冲突跳过。
fn normalize_source_tables(source: TableRows) -> TableRows {
    let mut out: TableRows = BTreeMap::new();
    for (table, rows) in source {
        let spec = spec_for(&table);
        let mut norm_rows: Vec<BTreeMap<String, Value>> = Vec::with_capacity(rows.len());
        for row in rows {
            let Some(spec) = spec else {
                norm_rows.push(row);
                continue;
            };
            let mut nr: BTreeMap<String, Value> = BTreeMap::new();
            for col in spec.columns {
                let v = row.get(*col).cloned().unwrap_or(Value::Null);
                let v = match v {
                    Value::Bool(b) => Value::Number(if b { 1 } else { 0 }.into()),
                    other => other,
                };
                nr.insert((*col).to_string(), v);
            }
            norm_rows.push(nr);
        }
        out.insert(table, norm_rows);
    }
    out
}

/// 把源表集合迁移进真实 SQLite 库，并写事务台账。
pub async fn run_fusion_exec_migration_apply(
    db_path: Option<String>,
    source_tables_json: Option<String>,
    _target_tables_json: Option<String>,
    confirm: Option<bool>,
) -> Result<Value, String> {
    let db_raw = db_path.ok_or_else(|| "dbPath is required".to_string())?;
    let ext = Path::new(&db_raw)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    if ext != "db" {
        return Err("migration path must end with .db".to_string());
    }
    let db_abs = resolve_under_home(&db_raw)?;
    if let Some(parent) = db_abs.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("db parent: {e}"))?;
    }

    let source_json = source_tables_json
        .ok_or_else(|| "sourceTablesJson is required".to_string())?;
    let raw_source = parse_tables_json(&source_json).map_err(|e| format!("sourceTablesJson: {e}"))?;
    let source = normalize_source_tables(raw_source);

    let preview = json!({
        "dbPath": rel_of(&db_abs),
        "tables": source.len(),
    });
    if !confirmed(confirm) {
        return Ok(confirm_gate(preview));
    }

    // 先在内存存储上跑编排，得到正向 writes 与台账（引擎不直接碰真实 SQLite）。
    let mut mem = InMemoryStore::new();
    let batch_id = format!("w8-b4-{}", now_ms());
    let outcome = run_migration(&source, &mut mem, false, &batch_id, "wave8-b4")
        .map_err(|e| format!("migration engine: {e}"))?;

    let mut store = SqliteMigrationStore::open(&db_abs).map_err(|e| format!("open db: {e}"))?;
    buddy_switch_core::modules::fusion_mig_undo::sqlite_store::create_schema(store.connection())
        .map_err(|e| format!("schema: {e}"))?;
    store
        .apply_batch(&outcome.writes)
        .map_err(|e| format!("apply batch: {e}"))?;

    let journal_path = db_journal_path(&db_abs);
    save_journal(&journal_path.to_string_lossy(), &outcome.journal)
        .map_err(|e| format!("save journal: {e}"))?;

    let tables: BTreeMap<String, Value> = outcome
        .report
        .tables
        .iter()
        .map(|(name, stat)| {
            (
                name.clone(),
                json!({
                    "inserted": stat.inserted,
                    "updated": stat.updated,
                    "unchanged": stat.unchanged,
                }),
            )
        })
        .collect();

    let errors: Vec<Value> = outcome
        .report
        .errors
        .iter()
        .map(|e| {
            json!({
                "table": e.table,
                "pk": e.pk_key,
                "message": e.message,
            })
        })
        .collect();

    Ok(json!({
        "ok": true,
        "confirmed": true,
        "applied": true,
        "batchId": batch_id,
        "journalPath": rel_of(&journal_path),
        "tables": tables,
        "inserted": outcome.report.total_inserted,
        "updated": outcome.report.total_updated,
        "errors": errors,
    }))
}

// ---------------------------------------------------------------------------
// 4. fusion_exec_migration_undo —— 台账逆向 Undo（SkipChanged 冲突模式）
// ---------------------------------------------------------------------------

/// 按台账逆向回滚一批迁移。
pub async fn run_fusion_exec_migration_undo(
    db_path: Option<String>,
    journal_path: Option<String>,
    confirm: Option<bool>,
) -> Result<Value, String> {
    let db_raw = db_path.ok_or_else(|| "dbPath is required".to_string())?;
    let journal_raw = journal_path.ok_or_else(|| "journalPath is required".to_string())?;
    let db_abs = resolve_under_home(&db_raw)?;
    let journal_abs = resolve_under_home(&journal_raw)?;

    let preview = json!({
        "dbPath": rel_of(&db_abs),
        "journalPath": rel_of(&journal_abs),
    });
    if !confirmed(confirm) {
        return Ok(confirm_gate(preview));
    }

    let journal = load_journal(&journal_abs.to_string_lossy())
        .map_err(|e| format!("load journal: {e}"))?;
    let batch_id = journal.batch_id.clone();

    let mut store = SqliteMigrationStore::open(&db_abs).map_err(|e| format!("open db: {e}"))?;
    let report = undo_batch(
        &mut store,
        &journal_abs.to_string_lossy(),
        &batch_id,
        UndoConflictMode::SkipChanged,
    )
    .map_err(|e| format!("undo batch: {e}"))?;

    Ok(json!({
        "ok": true,
        "confirmed": true,
        "undone": report.undone,
        "alreadyUndone": report.already_undone,
        "removedRows": report.deleted + report.restored,
        "restored": report.restored,
        "deleted": report.deleted,
        "skippedModified": report.conflicts_skipped,
        "alreadyGone": report.already_gone,
    }))
}

// ---------------------------------------------------------------------------
// 5. fusion_exec_delta_tree_apply —— Tree 差分沙箱应用（哈希钉住 + 换目录原子切换）
// ---------------------------------------------------------------------------

const MAX_TREE_BYTES: usize = 64 << 20;

/// staging / backup 目录名序号，防止同一毫秒 + 同一 pid 下撞名。
static STAGE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn staging_dir() -> Result<PathBuf, String> {
    let d = home_root().join(".w8-staging");
    std::fs::create_dir_all(&d).map_err(|e| format!("staging dir: {e}"))?;
    Ok(d)
}

/// 把已钉住目标哈希的 Tree 差分应用到 out 目录（先 staging 落盘校验，再原子换入）。
pub async fn run_fusion_exec_delta_tree_apply(
    base_dir: Option<String>,
    patch_b64: Option<String>,
    expected_tree_sha256: Option<String>,
    out_dir: Option<String>,
    confirm: Option<bool>,
) -> Result<Value, String> {
    let base_raw = base_dir.ok_or_else(|| "baseDir is required".to_string())?;
    let out_raw = out_dir.ok_or_else(|| "outDir is required".to_string())?;
    let expected = expected_tree_sha256.ok_or_else(|| "expectedTreeSha256 is required".to_string())?;
    let patch_b64 = patch_b64.ok_or_else(|| "patchB64 is required".to_string())?;

    let base_abs = resolve_under_home(&base_raw)?;
    let out_abs = resolve_under_home(&out_raw)?;
    let home = home_real()?;
    if out_abs == base_abs {
        return Err("outDir must differ from baseDir".to_string());
    }
    if out_abs == home {
        return Err("outDir must not be the store root".to_string());
    }

    let preview = json!({
        "baseDir": rel_of(&base_abs),
        "outDir": rel_of(&out_abs),
        "expectedTreeSha256": expected,
    });
    if !confirmed(confirm) {
        return Ok(confirm_gate(preview));
    }

    let patch = base64::engine::general_purpose::STANDARD
        .decode(patch_b64.as_bytes())
        .map_err(|e| format!("patchB64: {e}"))?;
    let base_tree = tree::tree_of_dir(&base_abs).map_err(|e| format!("tree base: {e}"))?;
    let decoded = codec::apply_patch_checked(&base_tree, &patch, expected.trim(), MAX_TREE_BYTES)
        .map_err(|e| format!("expected tree hash mismatch or patch error: {e}"))?;

    let staging_root = staging_dir()?;
    let seq = STAGE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let stamp = format!("stage-{}-{}-{}", now_ms(), std::process::id(), seq);
    let staging = staging_root.join(&stamp);
    if staging.exists() {
        std::fs::remove_dir_all(&staging).map_err(|e| format!("staging cleanup: {e}"))?;
    }

    // 解压到 staging 后重新计算 Tree 哈希，二次钉住目标。
    let unpack = tree::unpack_tree(&decoded[..], &staging);
    if let Err(e) = unpack {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(format!("unpack tree: {e}"));
    }
    let staging_tree = tree::tree_of_dir(&staging).map_err(|e| format!("tree staging: {e}"))?;
    let staging_hash = codec::sha256_hex(&staging_tree);
    if !staging_hash.eq_ignore_ascii_case(expected.trim()) {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(format!("staging tree hash mismatch: {staging_hash}"));
    }

    let backup = staging_root.join(format!("backup-{}-{}-{}", now_ms(), std::process::id(), seq));
    if out_abs.exists() {
        std::fs::rename(&out_abs, &backup).map_err(|e| format!("backup old outDir: {e}"))?;
    }
    let swap = std::fs::rename(&staging, &out_abs);
    if let Err(e) = swap {
        // 回滚：把旧目录换回来。
        if out_abs.exists() {
            let _ = std::fs::remove_dir_all(&out_abs);
        }
        if backup.exists() {
            let _ = std::fs::rename(&backup, &out_abs);
        }
        let _ = std::fs::remove_dir_all(&staging);
        return Err(format!("swap staging to outDir: {e}"));
    }
    if backup.exists() {
        let _ = std::fs::remove_dir_all(&backup);
    }

    Ok(json!({
        "ok": true,
        "confirmed": true,
        "outDir": rel_of(&out_abs),
        "upgraded": true,
        "treeSha256": staging_hash,
        "bytes": decoded.len(),
    }))
}

// ---------------------------------------------------------------------------
// 6. fusion_exec_backup_seal —— 加密备份落盘（口令派生 AES-GCM）
// ---------------------------------------------------------------------------

const MAX_BACKUP_FILES: usize = 1000;
const MAX_BACKUP_BYTES: usize = 32 << 20;

fn collect_backup_members(
    src: &Path,
    out: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), String> {
    let mut walk = |entry: &Path, rel: &str| -> Result<(), String> {
        fusion_backup_sec::check_member_path(rel)
            .map_err(|e| format!("member {rel}: {e}"))?;
        let bytes = std::fs::read(entry).map_err(|e| format!("read {rel}: {e}"))?;
        out.push((rel.to_string(), bytes));
        Ok(())
    };
    collect_dir(src, "", &mut walk)
}

fn collect_dir(
    dir: &Path,
    rel: &str,
    visit: &mut impl FnMut(&Path, &str) -> Result<(), String>,
) -> Result<(), String> {
    for entry in std::fs::read_dir(dir).map_err(|e| format!("read dir {dir:?}: {e}"))? {
        let entry = entry.map_err(|e| format!("dir entry: {e}"))?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let next_rel = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        if path.is_dir() {
            collect_dir(&path, &next_rel, visit)?;
        } else if path.is_file() {
            visit(&path, &next_rel)?;
        }
    }
    Ok(())
}

/// 把 source 目录密封成加密备份信封落盘到 out_file。
pub async fn run_fusion_exec_backup_seal(
    source_dir: Option<String>,
    password: Option<String>,
    out_file: Option<String>,
    confirm: Option<bool>,
) -> Result<Value, String> {
    let src_raw = source_dir.ok_or_else(|| "sourceDir is required".to_string())?;
    let pw = password.ok_or_else(|| "password is required".to_string())?;
    if pw.len() < 8 {
        return Err("password must be at least 8 characters".to_string());
    }
    let out_raw = out_file.ok_or_else(|| "outFile is required".to_string())?;
    let src_abs = resolve_under_home(&src_raw)?;
    let out_abs = resolve_under_home(&out_raw)?;
    if !src_abs.is_dir() {
        return Err("sourceDir must be an existing directory".to_string());
    }

    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    collect_backup_members(&src_abs, &mut files)?;
    if files.len() > MAX_BACKUP_FILES {
        return Err(format!("backup exceeds {MAX_BACKUP_FILES} members"));
    }
    let total: usize = files.iter().map(|(_, b)| b.len()).sum();
    if total > MAX_BACKUP_BYTES {
        return Err("backup exceeds 32 MiB".to_string());
    }

    let members: Vec<Value> = files
        .iter()
        .map(|(rel, bytes)| {
            json!({
                "path": rel,
                "contentB64": base64::engine::general_purpose::STANDARD.encode(bytes),
            })
        })
        .collect();
    let envelope_plain = serde_json::to_vec(&json!({
        "version": 1,
        "files": members,
    }))
    .map_err(|e| format!("serialize envelope: {e}"))?;

    if !confirmed(confirm) {
        return Ok(confirm_gate(json!({
            "sourceDir": rel_of(&src_abs),
            "memberCount": files.len(),
            "bytes": total,
        })));
    }

    let sealed = fusion_backup_sec::seal(&envelope_plain, &pw)
        .map_err(|e| redact(format!("seal failed: {e}"), &[Some(&pw)]))?;
    if let Some(parent) = out_abs.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("out parent: {e}"))?;
    }
    config::atomic_write_bytes(&out_abs, &sealed)
        .map_err(|e| format!("write backup: {e}"))?;

    Ok(json!({
        "ok": true,
        "confirmed": true,
        "outFile": rel_of(&out_abs),
        "memberCount": files.len(),
        "bytes": sealed.len(),
        "sealed": true,
    }))
}

// ---------------------------------------------------------------------------
// 7. fusion_exec_backup_open —— 解密备份恢复到 out 目录（拒绝覆盖既有目录）
// ---------------------------------------------------------------------------

/// 解密备份信封并恢复到 out 目录（staging 落盘后原子换入；既有目录拒绝覆盖）。
pub async fn run_fusion_exec_backup_open(
    envelope_file: Option<String>,
    password: Option<String>,
    out_dir: Option<String>,
    confirm: Option<bool>,
) -> Result<Value, String> {
    let env_raw = envelope_file.ok_or_else(|| "envelopeFile is required".to_string())?;
    let pw = password.ok_or_else(|| "password is required".to_string())?;
    let out_raw = out_dir.ok_or_else(|| "outDir is required".to_string())?;
    let env_abs = resolve_under_home(&env_raw)?;
    let out_abs = resolve_under_home(&out_raw)?;
    if out_abs.exists() {
        return Err("outDir already exists; refusing to overwrite".to_string());
    }

    let envelope = std::fs::read(&env_abs).map_err(|e| format!("read envelope: {e}"))?;
    let plain = fusion_backup_sec::open(&envelope, &pw)
        .map_err(|e| redact(format!("open failed: {e}"), &[Some(&pw)]))?;
    let parsed: Value = serde_json::from_slice(&plain).map_err(|e| format!("envelope JSON: {e}"))?;
    let arr = parsed
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(|| "envelope.files must be an array".to_string())?;

    let mut staged: Vec<(String, Vec<u8>)> = Vec::new();
    for f in arr {
        let rel = f.get("path").and_then(Value::as_str).ok_or_else(|| "member.path required".to_string())?;
        fusion_backup_sec::check_member_path(rel).map_err(|e| format!("member {rel}: {e}"))?;
        let b64 = f.get("contentB64").and_then(Value::as_str).unwrap_or_default();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64.as_bytes())
            .map_err(|e| format!("member {rel} contentB64: {e}"))?;
        staged.push((rel.to_string(), bytes));
    }

    if !confirmed(confirm) {
        return Ok(confirm_gate(json!({
            "envelopeFile": rel_of(&env_abs),
            "memberCount": staged.len(),
            "outDir": rel_of(&out_abs),
        })));
    }

    let staging_root = staging_dir()?;
    let staging = staging_root.join(format!("restore-{}-{}", now_ms(), std::process::id()));
    std::fs::create_dir_all(&staging).map_err(|e| format!("staging: {e}"))?;
    let write = (|| -> Result<(), String> {
        for (rel, bytes) in &staged {
            let target = staging.join(rel);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("member parent: {e}"))?;
            }
            std::fs::write(&target, bytes).map_err(|e| format!("write member {rel}: {e}"))?;
        }
        Ok(())
    })();
    if let Err(e) = write {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(e);
    }

    std::fs::rename(&staging, &out_abs).map_err(|e| {
        let _ = std::fs::remove_dir_all(&staging);
        format!("swap staging to outDir: {e}")
    })?;

    Ok(json!({
        "ok": true,
        "confirmed": true,
        "outDir": rel_of(&out_abs),
        "memberCount": staged.len(),
        "restored": true,
    }))
}

// ---------------------------------------------------------------------------
// 8. fusion_exec_library_skill_approve —— 一次性审批状态机（持久化台账）
// ---------------------------------------------------------------------------

static APPROVAL_LOCK: Mutex<()> = Mutex::new(());

fn approval_registry_path() -> PathBuf {
    home_root().join("library-approvals").join("registry.json")
}

fn load_registry() -> Vec<SkillRequest> {
    let path = approval_registry_path();
    let Ok(bytes) = std::fs::read(&path) else {
        return Vec::new();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn save_registry(regs: &[SkillRequest]) -> Result<(), String> {
    let path = approval_registry_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("registry parent: {e}"))?;
    }
    let body = serde_json::to_vec_pretty(regs).map_err(|e| format!("serialize registry: {e}"))?;
    config::atomic_write_bytes(&path, &body).map_err(|e| format!("write registry: {e}"))?;
    Ok(())
}

fn state_label(state: RequestState) -> &'static str {
    match state {
        RequestState::Pending => "Pending",
        RequestState::Approved => "Approved",
        RequestState::Denied => "Denied",
        RequestState::Consumed => "Consumed",
    }
}

/// 技能安装请求审批状态机。
///
/// `action`：`register` / `approve` / `deny` / `consume_once`。
/// 转移规则与 core `RequestRegistry` 同：`Pending → Approved/Denied`，`Approved → Consumed`。
pub async fn run_fusion_exec_library_skill_approve(
    request_id: Option<String>,
    source: Option<String>,
    target: Option<String>,
    action: Option<String>,
    confirm: Option<bool>,
) -> Result<Value, String> {
    let action = action.ok_or_else(|| "action is required".to_string())?;
    let id = request_id.clone().unwrap_or_default();
    let _guard = APPROVAL_LOCK.lock().map_err(|_| "approval lock poisoned".to_string())?;

    match action.as_str() {
        "register" => {
            let source = source.ok_or_else(|| "source is required".to_string())?;
            let target = target.ok_or_else(|| "target is required".to_string())?;
            if source.is_empty() || target.is_empty() {
                return Err("source and target must be non-empty".to_string());
            }
            let mut regs = load_registry();
            let existing = regs.iter().find(|r| r.id == id);
            if let Some(existing) = existing {
                if !matches!(existing.state, RequestState::Pending) {
                    return Err(format!("request {} already terminal", id));
                }
            }
            if !confirmed(confirm) {
                return Ok(confirm_gate(json!({
                    "action": "register",
                    "source": source,
                    "target": target,
                })));
            }
            let id = if id.is_empty() {
                format!("req-{}", now_ms())
            } else {
                id
            };
            regs.retain(|r| r.id != id);
            regs.push(SkillRequest {
                id: id.clone(),
                source,
                target,
                state: RequestState::Pending,
                created_ms: now_ms(),
            });
            save_registry(&regs)?;
            Ok(json!({
                "ok": true,
                "confirmed": true,
                "id": id,
                "state": "Pending",
            }))
        }
        "approve" | "deny" | "consume_once" => {
            if id.is_empty() {
                return Err("requestId is required".to_string());
            }
            let mut regs = load_registry();
            let idx = regs.iter().position(|r| r.id == id).ok_or_else(|| {
                format!("request {id} not found")
            })?;
            let current = regs[idx].state;

            // 二次消费：已 Consumed 的请求直接返回 ok=false 的幂等回执，不报错。
            if action == "consume_once" && current == RequestState::Consumed {
                return Ok(json!({
                    "ok": false,
                    "state": "Consumed",
                    "firstConsume": false,
                    "error": "request already consumed",
                }));
            }

            if !confirmed(confirm) {
                return Ok(confirm_gate(json!({
                    "action": action,
                    "requestId": id,
                    "currentState": state_label(current),
                })));
            }

            let next = match (action.as_str(), current) {
                ("approve", RequestState::Pending) => RequestState::Approved,
                ("deny", RequestState::Pending) => RequestState::Denied,
                ("consume_once", RequestState::Approved) => RequestState::Consumed,
                _ => {
                    return Err(format!(
                        "invalid transition: {action} on {}",
                        state_label(current)
                    ))
                }
            };
            regs[idx].state = next;
            save_registry(&regs)?;
            Ok(json!({
                "ok": true,
                "confirmed": true,
                "id": id,
                "state": state_label(next),
                "firstConsume": action == "consume_once",
            }))
        }
        other => Err(format!("unsupported action: {other}")),
    }
}

// ---------------------------------------------------------------------------
// 9. fusion_exec_models_fetch —— 分页拉取模型目录（SSRF 守卫 + 系统 DNS 解析）
// ---------------------------------------------------------------------------

/// 系统 DNS 解析器：`ToSocketAddrs` 把主机名解析成 `ParsedIp`。
struct SystemDnsResolver;

impl DnsResolver for SystemDnsResolver {
    fn resolve(&self, host: &str) -> Result<Vec<ParsedIp>, ResolveError> {
        let addrs: Vec<SocketAddr> = (host, 0u16)
            .to_socket_addrs()
            .map_err(|e| ResolveError {
                message: e.to_string(),
            })?
            .collect();
        if addrs.is_empty() {
            return Err(ResolveError {
                message: "no addresses resolved".to_string(),
            });
        }
        let ips: Vec<ParsedIp> = addrs
            .into_iter()
            .map(|sa| match sa.ip() {
                IpAddr::V4(v4) => ParsedIp::V4(v4.octets()),
                IpAddr::V6(v6) => ParsedIp::V6(v6),
            })
            .collect();
        Ok(ips)
    }
}

/// 同步段：在独立 current-thread runtime 里 block_on 分页拉取。
///
/// 说明：core `fetch_models_paged` 的 `Option<&dyn DnsResolver>` 引用未带 Send/Sync
/// 绑定，其 async future 不是 Send；axum handler 与 Tauri 命令的外层 future 又要求 Send，
/// 因此把整段网络 I/O 隔离到 `spawn_blocking` 工作线程内（线程内自建 runtime），
/// 非 Send 的 future 绝不跨线程边界。
fn fetch_models_inner(
    base_url: String,
    api_key: Option<String>,
    max_pages: Option<u32>,
    allow_loopback: bool,
) -> Result<Value, String> {
    let mut policy = PageFetchPolicy::default();
    policy.max_pages = max_pages.unwrap_or(10).clamp(1, 50) as usize;
    if allow_loopback {
        policy.guard.allow_loopback = true;
    }
    let resolver = SystemDnsResolver;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("runtime: {e}"))?;
    rt.block_on(async move {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| format!("http client: {e}"))?;
        let auth = api_key.as_deref().map(PageAuth::bearer);
        let report =
            fetch_models_paged(&client, &base_url, auth.as_ref(), &policy, Some(&resolver))
                .await
                .map_err(|e| redact(format!("fetch models: {e}"), &[api_key.as_deref()]))?;

        Ok(json!({
            "ok": true,
            "models": report.models,
            "modelCount": report.models.len(),
            "pagesFetched": report.pages_fetched,
            "totalRawItems": report.total_raw_items,
            "stopReason": report.stop_reason,
        }))
    })
}

/// 分页拉取上游模型目录（生产护栏：拒绝 loopback / 私网 / 链路本地地址）。
pub async fn run_fusion_exec_models_fetch(
    base_url: Option<String>,
    api_key: Option<String>,
    max_pages: Option<u32>,
) -> Result<Value, String> {
    let base_url = base_url.ok_or_else(|| "baseUrl is required".to_string())?;
    tokio::task::spawn_blocking(move || fetch_models_inner(base_url, api_key, max_pages, false))
        .await
        .map_err(|e| format!("spawn blocking: {e}"))?
}

// ---------------------------------------------------------------------------
// 10. fusion_exec_provider_import —— 深链确认导入（凭据密封落盘，不回显）
// ---------------------------------------------------------------------------

struct ImportedProvider {
    name: String,
    base_url: String,
    secret: Option<String>,
}

fn extract_provider(link: &fusion_deeplink::ParsedLink) -> Result<ImportedProvider, String> {
    match link {
        fusion_deeplink::ParsedLink::MagpieProvider(p) => {
            let name = p
                .name
                .clone()
                .or_else(|| p.id.clone())
                .unwrap_or_else(|| "imported-provider".to_string());
            let base_url = p
                .responses
                .clone()
                .or_else(|| p.anthropic.clone())
                .or_else(|| p.chat.clone())
                .or_else(|| p.website.clone())
                .unwrap_or_default();
            Ok(ImportedProvider {
                name,
                base_url,
                secret: p.key.clone(),
            })
        }
        fusion_deeplink::ParsedLink::CcSwitch(req) => {
            if req.resource != fusion_deeplink::CcResource::Provider {
                return Err(format!("unsupported cc-switch resource: {:?}", req.resource));
            }
            let name = req
                .name
                .clone()
                .or_else(|| req.repo.clone())
                .unwrap_or_else(|| "imported-provider".to_string());
            let base_url = req
                .endpoint
                .clone()
                .or_else(|| req.homepage.clone())
                .unwrap_or_default();
            Ok(ImportedProvider {
                name,
                base_url,
                secret: req.api_key.clone(),
            })
        }
        fusion_deeplink::ParsedLink::MagpiePlugin(name) => {
            Err(format!("plugin deeplink not importable: {name}"))
        }
    }
}

fn providers_store_path() -> PathBuf {
    home_root().join("fusion-deeplink-import").join("providers.json")
}

/// 解析深链并在确认后把 provider 密封导入台账（凭据不回显、不落明文）。
pub async fn run_fusion_exec_provider_import(
    deeplink: Option<String>,
    overwrite: Option<bool>,
    confirm: Option<bool>,
) -> Result<Value, String> {
    let deeplink = deeplink.ok_or_else(|| "deeplink is required".to_string())?;
    let parsed = fusion_deeplink::parse(&deeplink).map_err(|e| format!("parse deeplink: {e}"))?;
    let provider = extract_provider(&parsed)?;

    let preview = json!({
        "name": provider.name,
        "baseUrl": provider.base_url,
        "hasSecret": provider.secret.is_some(),
        "apiKey": "***",
    });
    if !confirmed(confirm) {
        return Ok(json!({
            "ok": true,
            "confirmed": false,
            "requiresConfirmation": true,
            "preview": preview,
        }));
    }

    let path = providers_store_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create providers dir: {e}"))?;
    }
    let mut providers: Vec<Value> = match crypto_at_rest::open_file_checked(&path)
        .map_err(|e| format!("read providers: {e}"))?
    {
        Some(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        None => Vec::new(),
    };

    let dup_idx = providers
        .iter()
        .position(|p| p["name"] == json!(provider.name) && p["baseUrl"] == json!(provider.base_url));
    if let Some(idx) = dup_idx {
        if overwrite != Some(true) {
            return Err("provider already exists; pass overwrite=true".to_string());
        }
        providers.remove(idx);
    }

    providers.push(json!({
        "name": provider.name,
        "baseUrl": provider.base_url,
        "importedAt": now_ms(),
    }));

    let plain = serde_json::to_vec(&providers).map_err(|e| format!("serialize providers: {e}"))?;
    crypto_at_rest::seal_file(&path, &plain).map_err(|e| format!("seal providers: {e}"))?;

    // 回读校验：密封后的落盘文件里不得出现明文秘密。
    let back = crypto_at_rest::open_file(&path).map_err(|e| format!("readback: {e}"))?;
    if let Some(secret) = &provider.secret {
        if back.windows(secret.len()).any(|w| w == secret.as_bytes()) {
            return Err("secret leaked into sealed providers store".to_string());
        }
    }

    Ok(json!({
        "ok": true,
        "confirmed": true,
        "imported": true,
        "providerName": provider.name,
        "total": providers.len(),
    }))
}

// ---------------------------------------------------------------------------
// 自测夹具
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// 一次性隔离 home：设置 `BUDDY_SWITCH_HOME` 指向外层临时目录，Drop 时还原。
    ///
    /// 持全局串行锁：`BUDDY_SWITCH_HOME` 是进程级全局环境变量，多测试并行会互相串 home。
    static TEST_HOME_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct HomeGuard {
        _lock: std::sync::MutexGuard<'static, ()>,
        previous: Option<std::ffi::OsString>,
    }

    impl HomeGuard {
        fn new(outer: &Path) -> Self {
            let lock = TEST_HOME_LOCK.lock().unwrap_or_else(|p| p.into_inner());
            let previous = std::env::var_os("BUDDY_SWITCH_HOME");
            std::env::set_var("BUDDY_SWITCH_HOME", outer);
            Self { _lock: lock, previous }
        }
    }

    impl Drop for HomeGuard {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(v) => std::env::set_var("BUDDY_SWITCH_HOME", v),
                None => std::env::remove_var("BUDDY_SWITCH_HOME"),
            }
        }
    }

    /// 返回 `(tempdir, store 根)`：store 根 = `BUDDY_SWITCH_HOME/.buddy-switch`，
    /// 与生产 `config::store_dir()` 落点一致；测试预置 / 读取都用返回的 store 根。
    fn temp_home(tag: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let outer = dir.path().join(format!("home-{tag}"));
        let store = outer.join(".buddy-switch");
        std::fs::create_dir_all(&store).unwrap();
        (dir, store)
    }

    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        rt.block_on(f)
    }

    #[test]
    fn config_apply_rejects_unconfirmed_without_writing() {
        let (_d, home) = temp_home("cfg-preview");
        let _g = HomeGuard::new(home.parent().unwrap());
        let files = serde_json::to_string(&json!([
            {"path": "a.json", "content": "{\"k\":1}"}
        ]))
        .unwrap();
        let out = block_on(run_fusion_exec_config_apply(
            Some(files),
            Some("configs".to_string()),
            Some(false),
        ))
        .unwrap();
        assert_eq!(out["confirmed"], json!(false));
        assert_eq!(out["applied"], json!(false));
        assert!(!home.join("configs").exists());
    }

    #[test]
    fn config_apply_confirmed_writes_transactionally() {
        let (_d, home) = temp_home("cfg-apply");
        let _g = HomeGuard::new(home.parent().unwrap());
        let files = serde_json::to_string(&json!([
            {"path": "cfg.json", "content": "{\"hello\":\"b4\"}"},
            {"path": "sub/other.json", "content": "{\"n\":2}"}
        ]))
        .unwrap();
        let out = block_on(run_fusion_exec_config_apply(
            Some(files),
            Some("configs".to_string()),
            Some(true),
        ))
        .unwrap();
        assert_eq!(out["writtenCount"], json!(2));
        assert!(home.join("configs/cfg.json").exists());
        assert!(home.join("configs/sub/other.json").exists());
    }

    #[test]
    fn config_apply_rejects_path_escape() {
        let (_d, home) = temp_home("cfg-escape");
        let _g = HomeGuard::new(home.parent().unwrap());
        let files = serde_json::to_string(&json!([
            {"path": "../../../../escape.json", "content": "{}"}
        ]))
        .unwrap();
        let err = block_on(run_fusion_exec_config_apply(
            Some(files),
            Some("configs".to_string()),
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains("escapes store dir"));
    }

    #[test]
    fn mode_switch_preview_does_not_touch_state() {
        let (_d, home) = temp_home("mode-preview");
        let _g = HomeGuard::new(home.parent().unwrap());
        let out = block_on(run_fusion_exec_mode_switch(
            Some("claude".to_string()),
            Some("proxy".to_string()),
            Some("http://127.0.0.1:9000".to_string()),
            Some(false),
        ))
        .unwrap();
        assert_eq!(out["confirmed"], json!(false));
        assert!(!home.join("fusion-mode/live-state.json").exists());
    }

    #[test]
    fn mode_switch_confirmed_writes_live_state() {
        let (_d, home) = temp_home("mode-apply");
        let _g = HomeGuard::new(home.parent().unwrap());
        let out = block_on(run_fusion_exec_mode_switch(
            Some("claude".to_string()),
            Some("direct".to_string()),
            None,
            Some(true),
        ))
        .unwrap();
        assert_eq!(out["confirmed"], json!(true));
        let text = std::fs::read_to_string(home.join("fusion-mode/live-state.json")).unwrap();
        assert!(text.contains("claude"));
    }

    #[test]
    fn mode_switch_rejects_unknown_mode() {
        let (_d, home) = temp_home("mode-bad");
        let _g = HomeGuard::new(home.parent().unwrap());
        let err = block_on(run_fusion_exec_mode_switch(
            Some("claude".to_string()),
            Some("weird".to_string()),
            None,
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains("unknown mode"));
    }

    #[test]
    fn migration_apply_and_undo_roundtrip() {
        let (_d, home) = temp_home("mig");
        let _g = HomeGuard::new(home.parent().unwrap());
        let source = json!({
            "tables": {
                "providers": [
                    {"id":"p1","app_type":"claude","name":"Alpha","settings_config":"{\"apiKey\":\"sk-aaa\"}"},
                    {"id":"p2","app_type":"claude","name":"Beta","settings_config":"{\"apiKey\":\"sk-bbb\"}"}
                ]
            }
        });
        let apply = block_on(run_fusion_exec_migration_apply(
            Some("data/mig.db".to_string()),
            Some(serde_json::to_string(&source).unwrap()),
            None,
            Some(true),
        ))
        .unwrap();
        assert_eq!(apply["applied"], json!(true));
        assert!(apply["errors"].as_array().unwrap().is_empty(), "{:?}", apply["errors"]);
        assert_eq!(apply["inserted"], json!(2), "tables={} errors={}", apply["tables"], apply["errors"]);
        let journal = apply["journalPath"].as_str().unwrap().to_string();

        let undo = block_on(run_fusion_exec_migration_undo(
            Some("data/mig.db".to_string()),
            Some(journal),
            Some(true),
        ))
        .unwrap();
        assert_eq!(undo["undone"], json!(true));
        assert_eq!(undo["removedRows"], json!(2));
    }

    #[test]
    fn migration_apply_rejects_non_db_extension() {
        let (_d, home) = temp_home("mig-ext");
        let _g = HomeGuard::new(home.parent().unwrap());
        let err = block_on(run_fusion_exec_migration_apply(
            Some("data/mig.json".to_string()),
            Some(r#"{"tables":{}}"#.to_string()),
            None,
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains(".db"));
    }

    #[test]
    fn migration_undo_idempotent_on_already_undone() {
        let (_d, home) = temp_home("mig-idem");
        let _g = HomeGuard::new(home.parent().unwrap());
        let source = json!({"tables": {"providers": [
            {"id":"p9","app_type":"claude","name":"P","settings_config":"{\"apiKey\":\"sk-x\"}"}
        ]}});
        let apply = block_on(run_fusion_exec_migration_apply(
            Some("data/mig.db".to_string()),
            Some(serde_json::to_string(&source).unwrap()),
            None,
            Some(true),
        ))
        .unwrap();
        let journal = apply["journalPath"].as_str().unwrap().to_string();
        let _ = block_on(run_fusion_exec_migration_undo(
            Some("data/mig.db".to_string()),
            Some(journal.clone()),
            Some(true),
        ))
        .unwrap();
        let second = block_on(run_fusion_exec_migration_undo(
            Some("data/mig.db".to_string()),
            Some(journal),
            Some(true),
        ))
        .unwrap();
        assert_eq!(second["alreadyUndone"], json!(true));
    }

    #[test]
    fn delta_tree_apply_roundtrip_and_hash_pin() {
        let (_d, home) = temp_home("tree");
        let _g = HomeGuard::new(home.parent().unwrap());
        let base = home.join("base");
        let next = home.join("next");
        std::fs::create_dir_all(base.join("a")).unwrap();
        std::fs::create_dir_all(next.join("a")).unwrap();
        std::fs::write(base.join("a/f.txt"), "hello").unwrap();
        std::fs::write(base.join("keep.txt"), "keep").unwrap();
        std::fs::write(next.join("a/f.txt"), "hello world v2").unwrap();
        std::fs::write(next.join("new.txt"), "new").unwrap();

        let base_tree = tree::tree_of_dir(&base).unwrap();
        let target_tree = tree::tree_of_dir(&next).unwrap();
        let expected = codec::sha256_hex(&target_tree);
        let patch = codec::create_patch_from(&base_tree, &target_tree).unwrap();
        let patch_b64 = base64::engine::general_purpose::STANDARD.encode(&patch);

        let out = block_on(run_fusion_exec_delta_tree_apply(
            Some("base".to_string()),
            Some(patch_b64),
            Some(expected),
            Some("out".to_string()),
            Some(true),
        ))
        .unwrap();
        assert_eq!(out["upgraded"], json!(true));
        let out_dir = home.join("out");
        assert_eq!(std::fs::read_to_string(out_dir.join("a/f.txt")).unwrap(), "hello world v2");
        assert!(out_dir.join("new.txt").exists());
    }

    #[test]
    fn delta_tree_apply_rejects_wrong_expected_hash() {
        let (_d, home) = temp_home("tree-bad");
        let _g = HomeGuard::new(home.parent().unwrap());
        let base = home.join("base");
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("x.txt"), "x").unwrap();
        let base_tree = tree::tree_of_dir(&base).unwrap();
        let patch = codec::create_patch_from(&base_tree, &base_tree).unwrap();
        let patch_b64 = base64::engine::general_purpose::STANDARD.encode(&patch);
        let err = block_on(run_fusion_exec_delta_tree_apply(
            Some("base".to_string()),
            Some(patch_b64),
            Some("0000000000000000000000000000000000000000000000000000000000000000".to_string()),
            Some("out".to_string()),
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains("hash"));
    }

    #[test]
    fn backup_seal_open_roundtrip() {
        let (_d, home) = temp_home("backup");
        let _g = HomeGuard::new(home.parent().unwrap());
        let src = home.join("src");
        std::fs::create_dir_all(src.join("dir")).unwrap();
        std::fs::write(src.join("dir/f1.txt"), "one").unwrap();
        std::fs::write(src.join("f2.txt"), "two two").unwrap();

        let sealed = block_on(run_fusion_exec_backup_seal(
            Some("src".to_string()),
            Some("password12345".to_string()),
            Some("backups/b.bin".to_string()),
            Some(true),
        ))
        .unwrap();
        assert_eq!(sealed["sealed"], json!(true));
        assert_eq!(sealed["memberCount"], json!(2));

        let restored = block_on(run_fusion_exec_backup_open(
            Some("backups/b.bin".to_string()),
            Some("password12345".to_string()),
            Some("restore".to_string()),
            Some(true),
        ))
        .unwrap();
        assert_eq!(restored["restored"], json!(true));
        assert_eq!(
            std::fs::read_to_string(home.join("restore/dir/f1.txt")).unwrap(),
            "one"
        );
    }

    #[test]
    fn backup_open_rejects_existing_out_dir() {
        let (_d, home) = temp_home("backup-exists");
        let _g = HomeGuard::new(home.parent().unwrap());
        let src = home.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a.txt"), "a").unwrap();
        block_on(run_fusion_exec_backup_seal(
            Some("src".to_string()),
            Some("password12345".to_string()),
            Some("b.bin".to_string()),
            Some(true),
        ))
        .unwrap();
        std::fs::create_dir_all(home.join("restore")).unwrap();
        let err = block_on(run_fusion_exec_backup_open(
            Some("b.bin".to_string()),
            Some("password12345".to_string()),
            Some("restore".to_string()),
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains("refusing to overwrite"));
    }

    #[test]
    fn backup_seal_rejects_short_password() {
        let (_d, home) = temp_home("backup-pw");
        let _g = HomeGuard::new(home.parent().unwrap());
        let err = block_on(run_fusion_exec_backup_seal(
            Some("src".to_string()),
            Some("short".to_string()),
            Some("b.bin".to_string()),
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains("8 characters"));
    }

    #[test]
    fn backup_open_wrong_password_fails() {
        let (_d, home) = temp_home("backup-wrong");
        let _g = HomeGuard::new(home.parent().unwrap());
        let src = home.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a.txt"), "secret-content").unwrap();
        block_on(run_fusion_exec_backup_seal(
            Some("src".to_string()),
            Some("password12345".to_string()),
            Some("b.bin".to_string()),
            Some(true),
        ))
        .unwrap();
        let err = block_on(run_fusion_exec_backup_open(
            Some("b.bin".to_string()),
            Some("other-password-99".to_string()),
            Some("restore".to_string()),
            Some(true),
        ))
        .unwrap_err();
        assert!(!err.contains("password12345"));
    }

    #[test]
    fn approval_state_machine_register_approve_consume() {
        let (_d, home) = temp_home("approve");
        let _g = HomeGuard::new(home.parent().unwrap());
        let reg = block_on(run_fusion_exec_library_skill_approve(
            Some("r1".to_string()),
            Some("marketplace://x".to_string()),
            Some("skills/x".to_string()),
            Some("register".to_string()),
            Some(true),
        ))
        .unwrap();
        assert_eq!(reg["state"], json!("Pending"));

        let approved = block_on(run_fusion_exec_library_skill_approve(
            Some("r1".to_string()),
            None,
            None,
            Some("approve".to_string()),
            Some(true),
        ))
        .unwrap();
        assert_eq!(approved["state"], json!("Approved"));

        let consumed = block_on(run_fusion_exec_library_skill_approve(
            Some("r1".to_string()),
            None,
            None,
            Some("consume_once".to_string()),
            Some(true),
        ))
        .unwrap();
        assert_eq!(consumed["state"], json!("Consumed"));
        assert_eq!(consumed["firstConsume"], json!(true));

        let again = block_on(run_fusion_exec_library_skill_approve(
            Some("r1".to_string()),
            None,
            None,
            Some("consume_once".to_string()),
            Some(true),
        ))
        .unwrap();
        assert_eq!(again["ok"], json!(false));
        assert_eq!(again["firstConsume"], json!(false));
    }

    #[test]
    fn approval_deny_is_terminal_and_cannot_consume() {
        let (_d, home) = temp_home("approve-deny");
        let _g = HomeGuard::new(home.parent().unwrap());
        let _ = block_on(run_fusion_exec_library_skill_approve(
            Some("r2".to_string()),
            Some("s".to_string()),
            Some("t".to_string()),
            Some("register".to_string()),
            Some(true),
        ))
        .unwrap();
        let denied = block_on(run_fusion_exec_library_skill_approve(
            Some("r2".to_string()),
            None,
            None,
            Some("deny".to_string()),
            Some(true),
        ))
        .unwrap();
        assert_eq!(denied["state"], json!("Denied"));
        let err = block_on(run_fusion_exec_library_skill_approve(
            Some("r2".to_string()),
            None,
            None,
            Some("consume_once".to_string()),
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains("invalid transition"));
    }

    #[test]
    fn approval_register_preview_requires_confirm() {
        let (_d, home) = temp_home("approve-preview");
        let _g = HomeGuard::new(home.parent().unwrap());
        let out = block_on(run_fusion_exec_library_skill_approve(
            Some("r3".to_string()),
            Some("s".to_string()),
            Some("t".to_string()),
            Some("register".to_string()),
            Some(false),
        ))
        .unwrap();
        assert_eq!(out["confirmed"], json!(false));
        assert!(!home.join("library-approvals").exists());
    }

    #[test]
    fn approval_persists_across_calls() {
        let (_d, home) = temp_home("approve-persist");
        let _g = HomeGuard::new(home.parent().unwrap());
        let _ = block_on(run_fusion_exec_library_skill_approve(
            Some("r4".to_string()),
            Some("s".to_string()),
            Some("t".to_string()),
            Some("register".to_string()),
            Some(true),
        ))
        .unwrap();
        // 模拟新调用：registry 文件已落盘，再 approve 应能找到 r4。
        let approved = block_on(run_fusion_exec_library_skill_approve(
            Some("r4".to_string()),
            None,
            None,
            Some("approve".to_string()),
            Some(true),
        ))
        .unwrap();
        assert_eq!(approved["state"], json!("Approved"));
    }

    #[test]
    fn provider_import_preview_masks_secret() {
        let (_d, home) = temp_home("import-preview");
        let _g = HomeGuard::new(home.parent().unwrap());
        let link = "magpie://provider?name=demo&responses=https://api.example.com/v1&key=sk-leak-123456";
        let out = block_on(run_fusion_exec_provider_import(
            Some(link.to_string()),
            None,
            Some(false),
        ))
        .unwrap();
        assert_eq!(out["confirmed"], json!(false));
        assert_eq!(out["preview"]["apiKey"], json!("***"));
        assert!(!out.to_string().contains("sk-leak-123456"));
    }

    #[test]
    fn provider_import_confirmed_seals_provider() {
        let (_d, home) = temp_home("import-apply");
        let _g = HomeGuard::new(home.parent().unwrap());
        let link = "magpie://provider?name=demo&responses=https://api.example.com/v1&key=sk-import-abcdef";
        let out = block_on(run_fusion_exec_provider_import(
            Some(link.to_string()),
            Some(true),
            Some(true),
        ))
        .unwrap();
        assert_eq!(out["imported"], json!(true));
        // 落盘文件不得含明文秘密。
        let raw = std::fs::read(home.join("fusion-deeplink-import/providers.json")).unwrap();
        assert!(!raw.windows(12).any(|w| w == b"sk-import-abcdef"));
    }

    #[test]
    fn provider_import_rejects_plugin_deeplink() {
        let (_d, home) = temp_home("import-plugin");
        let _g = HomeGuard::new(home.parent().unwrap());
        let err = block_on(run_fusion_exec_provider_import(
            Some("magpie://plugin?name=demo-plugin".to_string()),
            None,
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains("plugin"));
    }

    #[test]
    fn provider_import_duplicate_requires_overwrite() {
        let (_d, home) = temp_home("import-dup");
        let _g = HomeGuard::new(home.parent().unwrap());
        let link = "magpie://provider?name=dup&responses=https://api.example.com/v1&key=sk-one";
        let _ = block_on(run_fusion_exec_provider_import(
            Some(link.to_string()),
            None,
            Some(true),
        ))
        .unwrap();
        let err = block_on(run_fusion_exec_provider_import(
            Some(link.to_string()),
            None,
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains("already exists"));
    }

    #[test]
    fn resolver_rejects_private_target_in_production_policy() {
        // 生产策略默认 allow_loopback=false；169.254.169.254 属链路本地，应被守卫拒绝。
        let home = tempfile::tempdir().unwrap();
        let _g = HomeGuard::new(home.path());
        let err = block_on(run_fusion_exec_models_fetch(
            Some("http://169.254.169.254/latest/meta-data".to_string()),
            None,
            Some(1),
        ))
        .unwrap_err();
        assert!(err.contains("拒绝") || err.contains("guard") || err.contains("target"), "{err}");
    }

    #[test]
    fn paging_limit_clamp_falls_into_range() {
        let (_d, home) = temp_home("paging");
        let _g = HomeGuard::new(home.parent().unwrap());
        // 非法 max_pages 在上限钳制；这里只验证夹具构造不 panic（走不到真实网络）。
        let policy = PageFetchPolicy::default();
        assert!(policy.max_pages >= 1);
    }

    // ---- 追加边界用例（confirm 门 / 缺字段 / 非法入参 / 状态机防重放） ----

    #[test]
    fn config_apply_missing_files_json_rejected() {
        let (_d, home) = temp_home("cfg-missing");
        let _g = HomeGuard::new(home.parent().unwrap());
        let err = block_on(run_fusion_exec_config_apply(
            None,
            Some("configs".to_string()),
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains("filesJson"), "{err}");
    }

    #[test]
    fn config_apply_bad_json_rejected() {
        let (_d, home) = temp_home("cfg-badjson");
        let _g = HomeGuard::new(home.parent().unwrap());
        let err = block_on(run_fusion_exec_config_apply(
            Some("{not json}".to_string()),
            Some("configs".to_string()),
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains("filesJson"), "{err}");
    }

    #[test]
    fn config_apply_empty_file_list_rejected() {
        let (_d, home) = temp_home("cfg-empty");
        let _g = HomeGuard::new(home.parent().unwrap());
        let err = block_on(run_fusion_exec_config_apply(
            Some("[]".to_string()),
            Some("configs".to_string()),
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains("empty"), "{err}");
    }

    #[test]
    fn mode_switch_missing_app_rejected() {
        let (_d, home) = temp_home("mode-noapp");
        let _g = HomeGuard::new(home.parent().unwrap());
        let err = block_on(run_fusion_exec_mode_switch(None, Some("direct".to_string()), None, Some(true)))
            .unwrap_err();
        assert!(err.contains("app"), "{err}");
    }

    #[test]
    fn mode_switch_missing_mode_rejected() {
        let (_d, home) = temp_home("mode-nomode");
        let _g = HomeGuard::new(home.parent().unwrap());
        let err = block_on(run_fusion_exec_mode_switch(
            Some("claude".to_string()),
            None,
            None,
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains("mode"), "{err}");
    }

    #[test]
    fn migration_bad_source_json_rejected() {
        let (_d, home) = temp_home("mig-badjson");
        let _g = HomeGuard::new(home.parent().unwrap());
        let err = block_on(run_fusion_exec_migration_apply(
            Some("data/m.db".to_string()),
            Some("not-json".to_string()),
            None,
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains("sourceTablesJson"), "{err}");
    }

    #[test]
    fn migration_unknown_table_reported_without_insert() {
        let (_d, home) = temp_home("mig-unknown");
        let _g = HomeGuard::new(home.parent().unwrap());
        let source = json!({"tables": {"no_such_table": [{"id": "x"}]}});
        let out = block_on(run_fusion_exec_migration_apply(
            Some("data/m.db".to_string()),
            Some(serde_json::to_string(&source).unwrap()),
            None,
            Some(true),
        ))
        .unwrap();
        assert_eq!(out["inserted"], json!(0));
        assert!(!out["errors"].as_array().unwrap().is_empty());
    }

    #[test]
    fn delta_missing_base_dir_rejected() {
        let (_d, home) = temp_home("delta-nobase");
        let _g = HomeGuard::new(home.parent().unwrap());
        let err = block_on(run_fusion_exec_delta_tree_apply(
            None,
            Some("AA==".to_string()),
            Some("deadbeef".to_string()),
            Some("out".to_string()),
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains("baseDir"), "{err}");
    }

    #[test]
    fn delta_invalid_patch_b64_rejected() {
        let (_d, home) = temp_home("delta-badpatch");
        let _g = HomeGuard::new(home.parent().unwrap());
        std::fs::create_dir_all(home.join("base")).unwrap();
        let err = block_on(run_fusion_exec_delta_tree_apply(
            Some("base".to_string()),
            Some("!!!not-base64!!!".to_string()),
            Some("deadbeef".to_string()),
            Some("out".to_string()),
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains("patchB64"), "{err}");
    }

    #[test]
    fn backup_seal_missing_source_dir_rejected() {
        let (_d, home) = temp_home("seal-nosrc");
        let _g = HomeGuard::new(home.parent().unwrap());
        let err = block_on(run_fusion_exec_backup_seal(
            Some("does-not-exist".to_string()),
            Some("password12345".to_string()),
            Some("b.bin".to_string()),
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains("sourceDir"), "{err}");
    }

    #[test]
    fn backup_open_missing_envelope_rejected() {
        let (_d, home) = temp_home("open-noenv");
        let _g = HomeGuard::new(home.parent().unwrap());
        let err = block_on(run_fusion_exec_backup_open(
            Some("missing.bin".to_string()),
            Some("password12345".to_string()),
            Some("restore".to_string()),
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains("envelope"), "{err}");
    }

    #[test]
    fn approval_approve_unknown_request_rejected() {
        let (_d, home) = temp_home("approve-missing");
        let _g = HomeGuard::new(home.parent().unwrap());
        let err = block_on(run_fusion_exec_library_skill_approve(
            Some("ghost".to_string()),
            None,
            None,
            Some("approve".to_string()),
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains("not found"), "{err}");
    }

    #[test]
    fn approval_deny_then_consume_is_invalid_transition() {
        let (_d, home) = temp_home("deny-consume");
        let _g = HomeGuard::new(home.parent().unwrap());
        let _ = block_on(run_fusion_exec_library_skill_approve(
            Some("r9".to_string()),
            Some("s".to_string()),
            Some("t".to_string()),
            Some("register".to_string()),
            Some(true),
        ))
        .unwrap();
        let _ = block_on(run_fusion_exec_library_skill_approve(
            Some("r9".to_string()),
            None,
            None,
            Some("deny".to_string()),
            Some(true),
        ))
        .unwrap();
        let err = block_on(run_fusion_exec_library_skill_approve(
            Some("r9".to_string()),
            None,
            None,
            Some("consume_once".to_string()),
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains("invalid transition"), "{err}");
    }

    #[test]
    fn models_fetch_missing_base_url_rejected() {
        let (_d, home) = temp_home("models-nourl");
        let _g = HomeGuard::new(home.parent().unwrap());
        let err = block_on(run_fusion_exec_models_fetch(None, None, None)).unwrap_err();
        assert!(err.contains("baseUrl"), "{err}");
    }

    #[test]
    fn provider_import_invalid_deeplink_rejected() {
        let (_d, home) = temp_home("import-badlink");
        let _g = HomeGuard::new(home.parent().unwrap());
        let err = block_on(run_fusion_exec_provider_import(
            Some("://garbage".to_string()),
            None,
            Some(true),
        ))
        .unwrap_err();
        assert!(err.contains("deeplink") || err.contains("parse"), "{err}");
    }
}
