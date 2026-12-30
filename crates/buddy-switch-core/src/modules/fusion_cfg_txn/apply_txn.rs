//! 多文件安全落盘事务执行器（COMP-03 尾款 ①）。
//!
//! 把 G1 `build_targets` 产出的 [`FileFragment`] 列表作为一个两阶段事务落盘：
//!
//! 1. **预检阶段**：逐目标解析根目录逃逸、读取既有字节快照、对既有文档与合并后文档做
//!    `precheck_document` 形状校验；任一目标失败即返回错误，**磁盘 0 改动**。
//! 2. **提交阶段**：逐个经 `atomic_write_preserving_symlink` 原子写；任一文件写入失败，
//!    **逆序回滚**已落盘文件（原本存在的写回快照字节，原本不存在的删除）。
//!
//! `dry_run` 只做预检与计划计算，不落盘。`fail_inject_path` 仅用于测试故障注入：在命中
//! 的目标上模拟写入 IO 错误，验证回滚语义。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::modules::fusion_cfg_env::atomic_symlink::{
    atomic_write_preserving_symlink, lexical_normalize,
};
use crate::modules::fusion_cfg_env::dotenv::DotEnvDocument;
use crate::modules::fusion_cfg_env::precheck::{precheck_document, DocKind, ShapeIssue};
use crate::modules::fusion_cli_dialects::model::DocFormat;
use crate::modules::fusion_cli_dialects::ports;
use crate::modules::fusion_cli_dialects::{
    build_targets, DialectError, DialectFile, FileFragment, FragmentBody, FileRole,
    WireProvider,
};

/// 事务执行错误。携带已回滚文件数与回滚是否全部成功；错误消息不含密钥原文。
#[derive(Debug, Clone)]
pub struct TxnError {
    /// 稳定类别码。
    pub code: &'static str,
    /// 人类可读描述（脱敏）。
    pub message: String,
    /// 回滚阶段已恢复的文件数。
    pub rolled_back: usize,
    /// 回滚是否全部成功（`false` 表示有文件回滚本身也失败）。
    pub rollback_all_ok: bool,
}

impl TxnError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            rolled_back: 0,
            rollback_all_ok: true,
        }
    }
}

impl std::fmt::Display for TxnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}]: {}", self.code, self.message)
    }
}

impl std::error::Error for TxnError {}

impl From<DialectError> for TxnError {
    fn from(e: DialectError) -> Self {
        Self::new("txn_dialect", e.message)
    }
}

impl From<io::Error> for TxnError {
    fn from(e: io::Error) -> Self {
        Self::new("txn_io", e.to_string())
    }
}

impl From<ShapeIssue> for TxnError {
    fn from(e: ShapeIssue) -> Self {
        Self::new("txn_precheck", e.message)
    }
}

impl From<DotEnvErrorShim> for TxnError {
    fn from(e: DotEnvErrorShim) -> Self {
        Self::new("txn_env", e.0)
    }
}

/// 仅用于把 `DotEnvDocument` 的错误文本转成事务错误（避免在非 test 顶层引入额外依赖类型）。
#[derive(Debug, Clone)]
pub(crate) struct DotEnvErrorShim(pub String);

/// 单个待写目标的计划 / 回执条目。
#[derive(Debug, Clone)]
pub struct TxnFilePlan {
    /// 相对根目录的路径段拼接后的相对路径。
    pub relative_path: String,
    /// 文件角色（`main` / `extra` / `read_only`）。
    pub role: &'static str,
    /// 动作：`create` / `update` / `skip`。
    pub action: &'static str,
    /// 事务前字节长度（不存在为 0）。
    pub old_len: usize,
    /// 合并后字节长度（跳过为 0）。
    pub new_len: usize,
    /// 是否被跳过（只读边界 / 启动式 Skip）。
    pub skipped: bool,
}

/// 事务回执。
#[derive(Debug, Clone, Default)]
pub struct TxnReport {
    /// 全部目标条目。
    pub files: Vec<TxnFilePlan>,
    /// 跳过目标数。
    pub skipped: usize,
    /// 新建文件数。
    pub created: usize,
    /// 更新既有文件数。
    pub updated: usize,
    /// 实际落盘字节数（dry_run 为 0）。
    pub bytes_written: u64,
}

/// 预检阶段准备好的待提交文件。
struct PreparedFile {
    target: PathBuf,
    relative_path: String,
    role: &'static str,
    existed: bool,
    old_bytes: Option<Vec<u8>>,
    new_bytes: Vec<u8>,
    old_len: usize,
}

fn doc_kind(file: &DialectFile) -> DocKind {
    match file.format {
        DocFormat::Json => DocKind::Json,
        DocFormat::Toml => DocKind::Toml,
        DocFormat::Yaml => DocKind::Yaml,
        DocFormat::DotEnv => DocKind::DotEnv,
    }
}

fn role_name(file: &DialectFile) -> &'static str {
    match file.role {
        FileRole::Main => "main",
        FileRole::Extra => "extra",
        FileRole::ReadOnly => "read_only",
    }
}

/// 数组条目身份键：优先 `provider:id` 复合键，其次 `name` / `id` / `slug`。
fn arr_identity(item: &Value) -> Option<String> {
    let provider = item.get("provider").and_then(Value::as_str);
    let id = item.get("id").and_then(Value::as_str);
    if let (Some(p), Some(i)) = (provider, id) {
        return Some(format!("{p}:{i}"));
    }
    item.get("name")
        .and_then(Value::as_str)
        .or(id)
        .or_else(|| item.get("slug").and_then(Value::as_str))
        .map(str::to_string)
}

/// 计算单个片段合并后的目标字节（不触碰磁盘既有文件以外的任何位置）。
fn merge_bytes(fragment: &FileFragment, existing: Option<&[u8]>) -> Result<Vec<u8>, TxnError> {
    match &fragment.body {
        FragmentBody::Skip => Ok(Vec::new()),
        FragmentBody::Json(managed) => merge_json(fragment, existing, managed),
        FragmentBody::Yaml(managed) => merge_yaml(fragment, existing, managed),
        FragmentBody::Toml(text) => merge_toml(existing, text),
        FragmentBody::Env(lines) => merge_env(existing, lines),
    }
}

fn merge_json(
    fragment: &FileFragment,
    existing: Option<&[u8]>,
    managed: &Value,
) -> Result<Vec<u8>, TxnError> {
    let mut doc = ports::parse_json_or_empty(existing)?;
    let block = fragment.file.managed_block;

    match fragment.write_policy {
        crate::modules::fusion_cli_dialects::WritePolicy::AdditiveRootMerge => {
            doc = ports::merge_json_root(&doc, managed);
        }
        crate::modules::fusion_cli_dialects::WritePolicy::AdditiveManagedBlock => {
            ports::merge_json_block_object(&mut doc, block, managed.clone())?;
        }
        crate::modules::fusion_cli_dialects::WritePolicy::AccumulateObject => {
            let managed_obj = managed
                .as_object()
                .ok_or_else(|| TxnError::new("txn_shape", "累加对象片段必须是 JSON 对象"))?;
            if doc.get(block).is_none() {
                doc[block] = Value::Object(Default::default());
            }
            let target = doc
                .get_mut(block)
                .and_then(|v| v.as_object_mut())
                .ok_or_else(|| TxnError::new("txn_shape", "既有托管块不是对象，拒绝覆盖"))?;
            for (k, v) in managed_obj {
                target.insert(k.clone(), v.clone());
            }
        }
        crate::modules::fusion_cli_dialects::WritePolicy::AccumulateArray => {
            // Copilot 形态：managed 同时含 `providers` / `models` 两个数组，各自原位累加。
            let mut handled = false;
            for key in ["providers", "models"] {
                if let Some(arr) = managed.get(key).and_then(Value::as_array) {
                    ports::upsert_json_array(&mut doc, key, arr, arr_identity)?;
                    handled = true;
                }
            }
            if !handled {
                let arr = managed
                    .as_array()
                    .ok_or_else(|| TxnError::new("txn_shape", "累加数组片段必须是数组"))?;
                ports::upsert_json_array(&mut doc, block, arr, arr_identity)?;
            }
        }
        _ => return Err(TxnError::new("txn_shape", "未支持的 JSON 写入语义")),
    }

    Ok(ports::render_json(&doc)?.into_bytes())
}

fn merge_yaml(
    fragment: &FileFragment,
    existing: Option<&[u8]>,
    managed: &serde_yaml::Value,
) -> Result<Vec<u8>, TxnError> {
    let mut doc = ports::parse_yaml_or_empty(existing)?;
    let block = fragment.file.managed_block;
    match fragment.write_policy {
        crate::modules::fusion_cli_dialects::WritePolicy::AdditiveRootMerge => {
            doc = ports::merge_yaml_root(&doc, managed);
        }
        crate::modules::fusion_cli_dialects::WritePolicy::AccumulateObject
        | crate::modules::fusion_cli_dialects::WritePolicy::AdditiveManagedBlock => {
            ports::merge_yaml_block_object(&mut doc, block, managed.clone())?;
        }
        _ => return Err(TxnError::new("txn_shape", "未支持的 YAML 写入语义")),
    }
    Ok(ports::render_yaml(&doc)?.into_bytes())
}

fn merge_toml(existing: Option<&[u8]>, managed: &str) -> Result<Vec<u8>, TxnError> {
    let mut doc = ports::parse_toml_or_empty(existing)?;
    let managed_doc: toml_edit::DocumentMut = managed
        .parse()
        .map_err(|e: toml_edit::TomlError| TxnError::new("txn_shape", e.to_string()))?;
    for (key, item) in managed_doc.iter() {
        doc.insert(key, item.clone());
    }
    Ok(ports::render_toml(&doc)?.into_bytes())
}

fn merge_env(existing: Option<&[u8]>, managed: &str) -> Result<Vec<u8>, TxnError> {
    let old = existing.unwrap_or(b"");
    let mut doc = DotEnvDocument::parse(old).map_err(|e| DotEnvErrorShim(e.message))?;
    for line in managed.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim().to_string();
        let value = v.trim_matches('"').trim().to_string();
        if !key.is_empty() {
            doc.set(&key, &value).map_err(|e| DotEnvErrorShim(e.message))?;
        }
    }
    Ok(doc.render())
}

fn resolve_target(root_dir: &Path, rel: &[&'static str]) -> Result<PathBuf, TxnError> {
    let joined = root_dir.join(PathBuf::from_iter(rel.iter().copied()));
    let root_norm = lexical_normalize(root_dir);
    let target_norm = lexical_normalize(&joined);
    if !target_norm.starts_with(&root_norm) {
        return Err(TxnError::new(
            "txn_escape",
            "目标路径逃逸出允许的根目录",
        ));
    }
    Ok(target_norm)
}

/// 执行片段落盘事务。
///
/// - `root_dir`：沙箱 / 客户端配置根目录；所有片段路径都解析到该目录之内。
/// - `fragments`：G1 `build_targets` 产出的片段列表。
/// - `dry_run`：`true` 时只做预检并返回计划，**不落盘**。
/// - `fail_inject_path`：测试故障注入；命中的目标在提交阶段返回 IO 错误以验证回滚。
pub fn apply_fragments_transaction(
    root_dir: &Path,
    fragments: Vec<FileFragment>,
    dry_run: bool,
    fail_inject_path: Option<&Path>,
) -> Result<TxnReport, TxnError> {
    let mut prepared: Vec<PreparedFile> = Vec::new();
    let mut plans: Vec<TxnFilePlan> = Vec::new();
    let mut skipped = 0usize;

    // ---- 阶段 1：预检 + 快照（零磁盘写入）----
    for fragment in &fragments {
        let role = role_name(&fragment.file);
        let is_skip = matches!(fragment.body, FragmentBody::Skip)
            || fragment.file.role == FileRole::ReadOnly;

        if is_skip {
            skipped += 1;
            plans.push(TxnFilePlan {
                relative_path: fragment.file.rel.join("/"),
                role,
                action: "skip",
                old_len: 0,
                new_len: 0,
                skipped: true,
            });
            continue;
        }

        let target = resolve_target(root_dir, fragment.file.rel)?;
        let existing = match fs::metadata(&target) {
            Ok(meta) if meta.is_file() => Some(fs::read(&target)?),
            Ok(_) => return Err(TxnError::new("txn_shape", "目标路径已被非文件占用")),
            Err(_) => None,
        };

        // 既有文档 fail-closed 预检：损坏即拒绝覆盖原文件。
        if let Some(bytes) = &existing {
            if !bytes.iter().all(u8::is_ascii_whitespace) {
                precheck_document(doc_kind(&fragment.file), bytes)?;
            }
        }

        let new_bytes = merge_bytes(fragment, existing.as_deref())?;

        // 合并后文档形状预检。
        precheck_document(doc_kind(&fragment.file), &new_bytes)?;

        let old_len = existing.as_ref().map(Vec::len).unwrap_or(0);
        prepared.push(PreparedFile {
            target,
            relative_path: fragment.file.rel.join("/"),
            role,
            existed: existing.is_some(),
            old_bytes: existing,
            new_bytes,
            old_len,
        });
    }

    if dry_run {
        let mut created = 0usize;
        let mut updated = 0usize;
        for p in &prepared {
            let action = if p.existed { "update" } else { "create" };
            if p.existed {
                updated += 1;
            } else {
                created += 1;
            }
            plans.push(TxnFilePlan {
                relative_path: p.relative_path.clone(),
                role: p.role,
                action,
                old_len: p.old_len,
                new_len: p.new_bytes.len(),
                skipped: false,
            });
        }
        return Ok(TxnReport {
            files: plans,
            skipped,
            created,
            updated,
            bytes_written: 0,
        });
    }

    // ---- 阶段 2：提交（失败逆序回滚）----
    let mut written: Vec<(PathBuf, Option<Vec<u8>>)> = Vec::new();
    let mut bytes_written: u64 = 0;
    let mut commit_error: Option<TxnError> = None;

    for p in &prepared {
        let inject = match fail_inject_path {
            Some(bad) => bad == p.target,
            None => false,
        };
        let write_result = if inject {
            Err(io::Error::new(io::ErrorKind::Other, "injected write failure"))
        } else {
            atomic_write_preserving_symlink(&p.target, &p.new_bytes)
        };

        match write_result {
            Ok(_) => {
                written.push((p.target.clone(), p.old_bytes.clone()));
                bytes_written += p.new_bytes.len() as u64;
            }
            Err(e) => {
                commit_error = Some(TxnError::new("txn_commit", e.to_string()));
                break;
            }
        }
    }

    // 逆序回滚已落盘文件。
    let mut rolled_back = 0usize;
    let mut rollback_all_ok = true;
    if let Some(mut err) = commit_error {
        for (path, old) in written.iter().rev() {
            let rollback = match old {
                Some(bytes) => atomic_write_preserving_symlink(path, bytes).map(|_| ()),
                None => fs::remove_file(path),
            };
            match rollback {
                Ok(_) => rolled_back += 1,
                Err(_) => rollback_all_ok = false,
            }
        }
        err.rolled_back = rolled_back;
        err.rollback_all_ok = rollback_all_ok;
        return Err(err);
    }

    let mut created = 0usize;
    let mut updated = 0usize;
    for p in &prepared {
        let action = if p.existed { "update" } else { "create" };
        if p.existed {
            updated += 1;
        } else {
            created += 1;
        }
        plans.push(TxnFilePlan {
            relative_path: p.relative_path.clone(),
            role: p.role,
            action,
            old_len: p.old_len,
            new_len: p.new_bytes.len(),
            skipped: false,
        });
    }

    Ok(TxnReport {
        files: plans,
        skipped,
        created,
        updated,
        bytes_written,
    })
}

/// 仅供预览入口使用：返回片段托管片段的序列化长度（不读磁盘）。
pub(crate) fn managed_bytes_len(fragment: &FileFragment) -> usize {
    match &fragment.body {
        FragmentBody::Skip => 0,
        FragmentBody::Json(v) => serde_json::to_vec(v).map(|b| b.len()).unwrap_or(0),
        FragmentBody::Yaml(v) => serde_yaml::to_string(v).map(|s| s.len()).unwrap_or(0),
        FragmentBody::Toml(s) | FragmentBody::Env(s) => s.len(),
    }
}

/// 纯预览入口：不落盘、不读既有文件，返回某客户端的目标片段计划。
///
/// 供 Tauri / server 包装层在写入前做「将要改哪些文件」的干跑展示。
/// - `client_id`：G1 方言标识（`claude` / `codex` / ...）。
/// - `provider_json`：[`WireProvider`] 的 JSON 字符串。
/// - `sandbox_relative`：预留，当前不参与计算（预览不触碰磁盘）。
pub fn apply_config_preview(
    client_id: Option<String>,
    provider_json: Option<String>,
    _sandbox_relative: Option<String>,
) -> Result<Value, String> {
    let client_id = client_id.ok_or_else(|| "缺少 client_id".to_string())?;
    let provider_raw = provider_json.ok_or_else(|| "缺少 provider_json".to_string())?;
    let provider: WireProvider =
        serde_json::from_str(&provider_raw).map_err(|e| format!("provider JSON 解析失败: {e}"))?;

    let fragments = build_targets(&client_id, &provider).map_err(|e| e.message)?;

    let mut targets = Vec::with_capacity(fragments.len());
    let mut skipped = 0usize;
    for fragment in &fragments {
        let is_skip = matches!(fragment.body, FragmentBody::Skip)
            || fragment.file.role == FileRole::ReadOnly;
        if is_skip {
            skipped += 1;
        }
        targets.push(serde_json::json!({
            "path": fragment.file.rel.join("/"),
            "role": role_name(&fragment.file),
            "action": if is_skip { "skip" } else { "write" },
            "bytesLen": managed_bytes_len(fragment),
            "skipped": is_skip,
        }));
    }

    Ok(serde_json::json!({
        "clientId": client_id,
        "targets": targets,
        "targetCount": targets.len(),
        "skippedCount": skipped,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::fusion_cli_dialects::WritePolicy;
    use serde_json::json;
    use tempfile::TempDir;

    fn root_fragment(rel: &'static [&'static str], body: Value, role: FileRole) -> FileFragment {
        FileFragment {
            file: DialectFile {
                rel,
                format: DocFormat::Json,
                managed_block: "__root__",
                role,
            },
            body: FragmentBody::Json(body),
            write_policy: WritePolicy::AdditiveRootMerge,
        }
    }

    #[test]
    fn dry_run_does_not_write_disk() {
        let tmp = TempDir::new().unwrap();
        let frag = root_fragment(&["dry.json"], json!({ "k": "v" }), FileRole::Main);
        let report = apply_fragments_transaction(tmp.path(), vec![frag], true, None).unwrap();
        assert_eq!(report.created, 1);
        assert_eq!(report.bytes_written, 0);
        assert!(!tmp.path().join("dry.json").exists());
    }

    #[test]
    fn fresh_create_writes_managed_bytes() {
        let tmp = TempDir::new().unwrap();
        let frag = root_fragment(&["fresh.json"], json!({ "managed": "v" }), FileRole::Main);
        let report = apply_fragments_transaction(tmp.path(), vec![frag], false, None).unwrap();
        assert_eq!(report.created, 1);
        assert!(report.bytes_written > 0);
        let raw = fs::read_to_string(tmp.path().join("fresh.json")).unwrap();
        assert!(raw.contains("managed"));
    }

    #[test]
    fn existing_outside_keys_are_retained() {
        let tmp = TempDir::new().unwrap();
        let target = tmp.path().join("keep.json");
        fs::write(&target, r#"{"keep_me":"yes"}"#).unwrap();
        let frag = root_fragment(&["keep.json"], json!({ "new": 1 }), FileRole::Main);
        let report = apply_fragments_transaction(tmp.path(), vec![frag], false, None).unwrap();
        assert_eq!(report.updated, 1);
        let raw = fs::read_to_string(&target).unwrap();
        let doc: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(doc["keep_me"], json!("yes"));
        assert_eq!(doc["new"], json!(1));
    }

    #[test]
    fn corrupt_existing_is_fail_closed_zero_change() {
        let tmp = TempDir::new().unwrap();
        let target = tmp.path().join("corrupt.json");
        fs::write(&target, "{not valid json").unwrap();
        let frag = root_fragment(&["corrupt.json"], json!({ "k": "v" }), FileRole::Main);
        let err = apply_fragments_transaction(tmp.path(), vec![frag], false, None).unwrap_err();
        assert_eq!(err.code, "txn_precheck");
        let raw = fs::read_to_string(&target).unwrap();
        assert_eq!(raw, "{not valid json");
    }

    #[test]
    fn injected_failure_rolls_back_written_files() {
        let tmp = TempDir::new().unwrap();
        let a = tmp.path().join("a.json");
        let b = tmp.path().join("b.json");
        fs::write(&a, r#"{"orig":"a"}"#).unwrap();
        fs::write(&b, r#"{"orig":"b"}"#).unwrap();

        let frags = vec![
            root_fragment(&["a.json"], json!({ "managed": "a" }), FileRole::Main),
            root_fragment(&["b.json"], json!({ "managed": "b" }), FileRole::Main),
        ];
        let err = apply_fragments_transaction(tmp.path(), frags, false, Some(&b)).unwrap_err();
        assert_eq!(err.rolled_back, 1);
        assert!(err.rollback_all_ok);
        assert_eq!(fs::read_to_string(&a).unwrap(), r#"{"orig":"a"}"#);
        assert_eq!(fs::read_to_string(&b).unwrap(), r#"{"orig":"b"}"#);
    }

    #[test]
    fn read_only_fragment_is_skipped() {
        let tmp = TempDir::new().unwrap();
        let frag = root_fragment(&["secret.json"], json!({ "k": "v" }), FileRole::ReadOnly);
        let report = apply_fragments_transaction(tmp.path(), vec![frag], false, None).unwrap();
        assert_eq!(report.skipped, 1);
        assert!(!tmp.path().join("secret.json").exists());
    }

    #[test]
    fn yaml_block_merge_retains_existing_keys() {
        let tmp = TempDir::new().unwrap();
        let target = tmp.path().join("providers.yml");
        fs::write(&target, "existing: keep\n").unwrap();
        let managed = serde_yaml::to_value(json!({ "new": "x" })).unwrap();
        let frag = FileFragment {
            file: DialectFile {
                rel: &["providers.yml"],
                format: DocFormat::Yaml,
                managed_block: "custom_provider",
                role: FileRole::Main,
            },
            body: FragmentBody::Yaml(managed),
            write_policy: WritePolicy::AdditiveManagedBlock,
        };
        let report = apply_fragments_transaction(tmp.path(), vec![frag], false, None).unwrap();
        assert_eq!(report.updated, 1);
        let raw = fs::read_to_string(&target).unwrap();
        let doc: serde_yaml::Value = serde_yaml::from_str(&raw).unwrap();
        assert_eq!(doc["existing"], serde_yaml::to_value("keep").unwrap());
        assert_eq!(doc["custom_provider"]["new"], serde_yaml::to_value("x").unwrap());
    }

    #[test]
    fn toml_merge_preserves_other_tables() {
        let tmp = TempDir::new().unwrap();
        let target = tmp.path().join("config.toml");
        fs::write(&target, "[other]\na = 1\n").unwrap();
        let frag = FileFragment {
            file: DialectFile {
                rel: &["config.toml"],
                format: DocFormat::Toml,
                managed_block: "__root__",
                role: FileRole::Main,
            },
            body: FragmentBody::Toml(
                "[model_providers.sample]\nbase_url = \"https://example.invalid/v1\"\n".to_string(),
            ),
            write_policy: WritePolicy::AdditiveRootMerge,
        };
        let report = apply_fragments_transaction(tmp.path(), vec![frag], false, None).unwrap();
        assert_eq!(report.updated, 1);
        let raw = fs::read_to_string(&target).unwrap();
        assert!(raw.contains("[other]"));
        assert!(raw.contains("model_providers"));
    }

    #[test]
    fn preview_lists_targets_without_writing() {
        let provider_json = r#"{
            "id": "sample-claude",
            "displayName": "Sample",
            "baseUrl": "https://example.invalid/v1",
            "apiKey": "sk-test-placeholder",
            "models": [{"id": "sample-model", "name": "Sample Model"}],
            "wireApi": "openai"
        }"#
        .to_string();
        let out = apply_config_preview(Some("claude".to_string()), Some(provider_json), None).unwrap();
        assert_eq!(out["clientId"], json!("claude"));
        assert!(out["targetCount"].as_u64().unwrap() > 0);
        assert!(out["targets"].is_array());
    }
}
