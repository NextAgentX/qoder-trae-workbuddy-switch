//! 源目录只读发现 + 导入前自动加密快照（COMP-11 尾款纯内核）。
//!
//! - [`discover_cc_switch_sources`]：对调用方传入的假 home 根集合做只读扫描，识别
//!   `cc-switch.db` / `config.json` / `.claude.json`，提取规范化绝对路径、kind、大小、
//!   SHA-256、mtime；按根优先级与路径去重排序。**绝不默认读取真实用户目录**。
//! - [`create_encrypted_source_snapshot`]：把源文件字节打包成结构化 JSON → 经
//!   `fusion_backup_sec::seal` 真实 AES-256-GCM 信封加密 → 原子写入；信封原始字节中
//!   不含源文件 secret 明文。
//! - [`open_encrypted_source_snapshot`]：解密还原到隔离恢复目录，成员名做路径穿越校验，
//!   逐文件校验 SHA-256 与原件一致。

use crate::modules::fusion_backup_sec;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// 已发现的一个上游源文件。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DiscoveredSource {
    /// 规范化绝对路径。
    pub path: PathBuf,
    /// `sqlite` | `json`。
    pub kind: String,
    /// 文件字节大小。
    pub size: u64,
    /// 内容 SHA-256 hex（小写）。
    pub sha256: String,
    /// mtime（UNIX 毫秒）。
    pub mtime_ms: i64,
    /// 所在根的优先级序号（越小越优先，来自输入 roots 顺序）。
    pub priority: u8,
}

/// 源目录下识别的文件名与 kind。
const SOURCE_FILES: &[(&str, &str)] = &[
    ("cc-switch.db", "sqlite"),
    ("config.json", "json"),
    (".claude.json", "json"),
];

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{:02x}", b)).collect()
}

/// 只读扫描给定 roots，返回去重排序后的源文件清单。
///
/// 全程只读：只做 metadata 与内容哈希读取，不创建 / 修改任何源文件。
pub fn discover_cc_switch_sources(roots: &[PathBuf]) -> Vec<DiscoveredSource> {
    let mut seen: BTreeSet<PathBuf> = BTreeSet::new();
    let mut out: Vec<DiscoveredSource> = Vec::new();

    for (priority, root) in roots.iter().enumerate() {
        let priority = priority.min(u8::MAX as usize) as u8;
        for (name, kind) in SOURCE_FILES {
            let p = root.join(name);
            if !p.is_file() {
                continue;
            }
            let canon = fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
            if !seen.insert(canon.clone()) {
                continue;
            }
            let meta = match fs::metadata(&canon) {
                Ok(m) => m,
                Err(_) => continue,
            };
            let bytes = match fs::read(&canon) {
                Ok(b) => b,
                Err(_) => continue,
            };
            let mtime_ms = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            out.push(DiscoveredSource {
                path: canon,
                kind: (*kind).to_string(),
                size: meta.len(),
                sha256: sha256_hex(&bytes),
                mtime_ms,
                priority,
            });
        }
    }

    out.sort_by(|a, b| {
        a.priority
            .cmp(&b.priority)
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.kind.cmp(&b.kind))
    });
    out
}

/// 快照包内部结构（密封前的明文 JSON）。
#[derive(Debug, Serialize, Deserialize)]
struct SnapshotBundle {
    version: u32,
    files: Vec<BundleMember>,
}

#[derive(Debug, Serialize, Deserialize)]
struct BundleMember {
    /// 归档成员名（已做路径穿越校验）。
    name: String,
    /// 源绝对路径哈希标识（不明文落绝对路径）。
    source_id: String,
    /// 内容 SHA-256 hex。
    sha256: String,
    /// 字节大小。
    size: u64,
    /// base64 内容。
    data: String,
}

/// 加密快照回执。
#[derive(Debug, Clone)]
pub struct SnapshotReceipt {
    pub envelope_path: PathBuf,
    pub file_count: usize,
    pub bytes: u64,
    /// 源路径 → 内容 SHA-256 hex（与快照内成员对应）。
    pub source_sha256: Vec<(PathBuf, String)>,
}

/// 归档成员名：取文件名并通过 [`fusion_backup_sec::check_member_path`] 穿越校验。
fn member_name(src: &Path) -> Result<String, String> {
    let name = src
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "无效源文件名".to_string())?;
    fusion_backup_sec::check_member_path(name).map_err(|e| e.to_string())?;
    Ok(name.to_string())
}

/// 把选定源文件打包并加密为信封，原子写入 `dest_envelope`。
///
/// - 明文 bundle 含成员名、源路径哈希标识、内容哈希与 base64 字节；
/// - 经 `fusion_backup_sec::seal`（PBKDF2-HMAC-SHA256 + AES-256-GCM）密封；
/// - 先写临时文件再 rename，崩溃不留半截信封。
pub fn create_encrypted_source_snapshot(
    source_files: &[PathBuf],
    dest_envelope: &Path,
    password: &str,
) -> Result<SnapshotReceipt, String> {
    if source_files.is_empty() {
        return Err("源文件列表为空".to_string());
    }
    let mut members: Vec<BundleMember> = Vec::new();
    let mut source_sha256: Vec<(PathBuf, String)> = Vec::new();
    let mut total: u64 = 0;

    for src in source_files {
        let bytes = fs::read(src).map_err(|e| format!("读取源文件失败 {src:?}: {e}"))?;
        let sha = sha256_hex(&bytes);
        let name = member_name(src)?;
        let source_id = sha256_hex(src.to_string_lossy().as_bytes());
        source_sha256.push((src.clone(), sha.clone()));
        total += bytes.len() as u64;
        members.push(BundleMember {
            name,
            source_id,
            sha256: sha,
            size: bytes.len() as u64,
            data: B64.encode(&bytes),
        });
    }

    let file_count = members.len();
    let bundle = SnapshotBundle {
        version: 1,
        files: members,
    };
    let plain = serde_json::to_vec(&bundle).map_err(|e| e.to_string())?;
    let envelope = fusion_backup_sec::seal(&plain, password).map_err(|e| e.to_string())?;

    if let Some(parent) = dest_envelope.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("创建信封父目录: {e}"))?;
        }
    }
    let tmp = dest_envelope.with_extension("tmp");
    fs::write(&tmp, &envelope).map_err(|e| format!("写临时信封失败: {e}"))?;
    fs::rename(&tmp, dest_envelope).map_err(|e| format!("原子替换信封失败: {e}"))?;

    Ok(SnapshotReceipt {
        envelope_path: dest_envelope.to_path_buf(),
        file_count,
        bytes: total,
        source_sha256,
    })
}

/// 解密信封并还原到隔离恢复目录，逐文件校验 SHA-256。
///
/// 成员名经穿越校验；还原目录由调用方保证隔离。返回实际写入的还原文件路径列表。
pub fn open_encrypted_source_snapshot(
    envelope: &Path,
    password: &str,
    restore_dir: &Path,
) -> Result<Vec<PathBuf>, String> {
    let envelope_bytes = fs::read(envelope).map_err(|e| format!("读取信封失败: {e}"))?;
    let plain = fusion_backup_sec::open(&envelope_bytes, password).map_err(|e| e.to_string())?;
    let bundle: SnapshotBundle = serde_json::from_slice(&plain).map_err(|e| e.to_string())?;

    fs::create_dir_all(restore_dir).map_err(|e| format!("创建恢复目录: {e}"))?;
    let mut restored: Vec<PathBuf> = Vec::new();

    for member in bundle.files {
        fusion_backup_sec::check_member_path(&member.name).map_err(|e| e.to_string())?;
        let data = B64
            .decode(&member.data)
            .map_err(|e| format!("base64 解码失败: {e}"))?;
        let sha = sha256_hex(&data);
        if sha != member.sha256 {
            return Err(format!(
                "还原内容哈希与快照不一致: {}",
                member.name
            ));
        }
        let out = restore_dir.join(&member.name);
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建还原子目录: {e}"))?;
        }
        fs::write(&out, &data).map_err(|e| format!("写还原文件失败: {e}"))?;
        restored.push(out);
    }

    Ok(restored)
}
