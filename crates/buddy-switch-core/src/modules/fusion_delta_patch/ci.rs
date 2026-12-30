//! CI 差分发布物生成与自回放校验（上游 `build/delta/main.go`）。
//!
//! 对每个同名资产生成 zstd `--patch-from` 差分帧 + `DELTAS.json` + 覆盖整包 /
//! 清单 / 补丁的 `SHA256SUMS`；发布前在干净基线上逐条回放，哈希与目标整包 100%
//! 相等才产出。另含「差分更新得来的实例不向外接力分发原 zip」来源守卫。

use super::codec;
use super::error::DeltaError;
use super::manifest::{file_name, Manifest, Patch};
use super::tree;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

/// 补丁产物的来源记录（provenance）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ProvenanceRecord {
    pub asset: String,
    pub from_version: String,
    pub base_sha256: String,
    pub target_sha256: String,
    pub generator: String,
    pub replay_ok: bool,
}

/// CI 生成的全部差分发布物。
#[derive(Debug, Clone, serde::Serialize)]
pub struct CiDeltaOutput {
    /// `DELTAS.json` 紧凑 JSON 字节。
    pub manifest_json: Vec<u8>,
    /// `(补丁文件名, 补丁字节)` 列表。
    pub patches: Vec<(String, Vec<u8>)>,
    /// 覆盖整包 + 清单 + 补丁的 `SHA256SUMS` 文本。
    pub sums_text: String,
    /// 每条补丁的来源 / 回放记录。
    pub provenance: Vec<ProvenanceRecord>,
}

const GENERATOR_ID: &str = "buddy-switch-core/fusion_delta_patch";

/// 差分生成器主入口。
///
/// `prev_assets` / `new_assets` 为 `(资产名, 字节)` 列表；两侧同名资产一一配对，
/// 缺一侧直接返回 `Err`。每个补丁在干净基线副本上回放并断言 SHA-256 相等，
/// 任一不相等不产出任何发布物。
pub fn generate_release_deltas(
    prev_version: &str,
    prev_assets: &[(String, Vec<u8>)],
    new_version: &str,
    new_assets: &[(String, Vec<u8>)],
) -> Result<CiDeltaOutput, DeltaError> {
    let prev_map: std::collections::HashMap<&str, &[u8]> = prev_assets
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let new_map: std::collections::HashMap<&str, &[u8]> = new_assets
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();

    let mut patches: Vec<(String, Vec<u8>)> = Vec::new();
    let mut manifest_patches: Vec<Patch> = Vec::new();
    let mut provenance: Vec<ProvenanceRecord> = Vec::new();

    for (name, new_bytes) in new_assets {
        let Some(prev_bytes) = prev_map.get(name.as_str()) else {
            return Err(DeltaError::malformed(format!(
                "previous release has no asset {name}"
            )));
        };
        let base_sha256 = codec::sha256_hex(prev_bytes);
        let target_sha256 = codec::sha256_hex(new_bytes);
        let patch_bytes = codec::create_patch_from(prev_bytes, new_bytes).map_err(DeltaError::codec)?;

        // 发布前自解码回环：干净基线副本回放，哈希必须与目标整包一致。
        let replay = codec::apply_patch(prev_bytes, &patch_bytes, codec::DEFAULT_MAX_OUTPUT_BYTES)
            .map_err(DeltaError::codec)?;
        let replay_sha = codec::sha256_hex(&replay);
        if replay_sha != target_sha256 {
            return Err(DeltaError::verify(format!(
                "patch {name} replay SHA-256 {replay_sha} != target {target_sha256}"
            )));
        }

        let file = file_name(name, prev_version);
        patches.push((file.clone(), patch_bytes.clone()));
        manifest_patches.push(Patch {
            asset: name.clone(),
            from: prev_version.to_string(),
            file,
            base: base_sha256.clone(),
            target: target_sha256.clone(),
            size: patch_bytes.len() as i64,
            tree: false,
        });
        provenance.push(ProvenanceRecord {
            asset: name.clone(),
            from_version: prev_version.to_string(),
            base_sha256,
            target_sha256,
            generator: GENERATOR_ID.to_string(),
            replay_ok: true,
        });
    }
    for name in prev_map.keys() {
        if !new_map.contains_key(*name) {
            return Err(DeltaError::malformed(format!(
                "new release has no previous asset {name}"
            )));
        }
    }

    let manifest = Manifest {
        version: new_version.to_string(),
        patches: manifest_patches,
    };
    let manifest_json = serde_json::to_vec(&manifest)?;

    // SHA256SUMS：整包 + 清单 + 全部补丁。
    let mut entries: Vec<(String, String)> = Vec::new();
    for (name, bytes) in new_assets {
        Sha256SumEntry::push(&mut entries, name.clone(), bytes);
    }
    Sha256SumEntry::push(&mut entries, "DELTAS.json".into(), &manifest_json);
    for (file, bytes) in &patches {
        Sha256SumEntry::push(&mut entries, file.clone(), bytes);
    }
    let sums_text = super::verify::Sha256Sums::render(&entries);

    Ok(CiDeltaOutput {
        manifest_json,
        patches,
        sums_text,
        provenance,
    })
}

/// 为一组同名 macOS `.app.zip` 资产生成 Tree 差分补丁（对齐上游 `build/delta/main.go`
/// `patch` 对 `.zip` 资产的 `p.Tree = true` 分支）。
///
/// 契约：
/// - `prev_zip_assets` / `new_zip_assets` 为 `(资产名, 整包 zip 字节)`；两侧资产名一一对应，
///   缺一侧返回 `Err`。`Patch.asset` 保留上游发布资产名（如 `magpie-darwin-arm64.zip`）；
///   补丁文件名 `file = file_name(asset, prev_version)`，与二进制补丁同一命名规则，
///   保证同一清单内 binary 条目与 tree 条目互不混淆。
/// - 每个补丁的 `base` / `target` 为各自 zip 解析出的 **Tree 流字节**的 SHA-256（不是
///   zip 字节哈希，对齐上游 `p.Base, p.Target = sum(old), sum(nw)`，其中 old/new 为 Tree 流）。
/// - 发布前强制干净基线自回放：补丁在干净基线副本上解码得到 Tree 流 → 解到全新临时目录 →
///   重算 `tree_of_dir` 哈希必须等于 `target`，且解出文件相对路径与字节逐字节等于目标 Tree
///   解包内容；任一不匹配返回 `Err`，不产出任何清单 / 补丁 / sums。
pub fn generate_release_tree_deltas(
    prev_version: &str,
    prev_zip_assets: &[(String, Vec<u8>)],
    new_version: &str,
    new_zip_assets: &[(String, Vec<u8>)],
) -> Result<CiDeltaOutput, DeltaError> {
    let prev_map: std::collections::HashMap<&str, &[u8]> = prev_zip_assets
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let new_map: std::collections::HashMap<&str, &[u8]> = new_zip_assets
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    for (name, _) in new_zip_assets {
        if !prev_map.contains_key(name.as_str()) {
            return Err(DeltaError::malformed(format!(
                "previous release has no zip asset {name}"
            )));
        }
    }
    for name in prev_map.keys() {
        if !new_map.contains_key(*name) {
            return Err(DeltaError::malformed(format!(
                "new release has no zip asset {name}"
            )));
        }
    }

    let scratch = ScratchDir::new("ci-tree")?;
    let mut patches: Vec<(String, Vec<u8>)> = Vec::new();
    let mut manifest_patches: Vec<Patch> = Vec::new();
    let mut provenance: Vec<ProvenanceRecord> = Vec::new();

    for (name, new_bytes) in new_zip_assets {
        let prev_bytes = prev_map[name.as_str()];

        let prev_zip = scratch.path().join(format!("{name}.prev.zip"));
        let new_zip = scratch.path().join(format!("{name}.new.zip"));
        std::fs::write(&prev_zip, prev_bytes).map_err(DeltaError::from)?;
        std::fs::write(&new_zip, new_bytes).map_err(DeltaError::from)?;

        let prev_tree = tree::tree_of_zip(&prev_zip)?;
        let new_tree = tree::tree_of_zip(&new_zip)?;
        let base_sha256 = codec::sha256_hex(&prev_tree);
        let target_sha256 = codec::sha256_hex(&new_tree);
        let patch_bytes =
            codec::create_patch_from(&prev_tree, &new_tree).map_err(DeltaError::codec)?;

        // 自回放：干净基线解码得到 Tree 流，目标哈希必须匹配。
        let replayed_tree = codec::apply_patch_checked(
            &prev_tree,
            &patch_bytes,
            &target_sha256,
            codec::DEFAULT_MAX_OUTPUT_BYTES,
        )?;

        // 干净目录解包回环：重算目录 Tree 哈希与 target 一致，文件逐字节等于目标解包内容。
        let replay_dir = scratch.path().join(format!("{name}.replay"));
        let target_dir = scratch.path().join(format!("{name}.target"));
        tree::unpack_tree(std::io::Cursor::new(&replayed_tree), &replay_dir)?;
        tree::unpack_tree(std::io::Cursor::new(&new_tree), &target_dir)?;
        let replay_tree = tree::tree_of_dir(&replay_dir)?;
        let replay_tree_sha = codec::sha256_hex(&replay_tree);
        if replay_tree_sha != target_sha256 {
            return Err(DeltaError::verify(format!(
                "tree patch {name} replay dir tree SHA-256 {replay_tree_sha} != target {target_sha256}"
            )));
        }
        compare_dir_bytes(&replay_dir, &target_dir)?;

        let file = file_name(name, prev_version);
        patches.push((file.clone(), patch_bytes.clone()));
        manifest_patches.push(Patch {
            asset: name.clone(),
            from: prev_version.to_string(),
            file,
            base: base_sha256.clone(),
            target: target_sha256.clone(),
            size: patch_bytes.len() as i64,
            tree: true,
        });
        provenance.push(ProvenanceRecord {
            asset: name.clone(),
            from_version: prev_version.to_string(),
            base_sha256,
            target_sha256,
            generator: "buddy-switch-core/fusion_delta_patch/tree".to_string(),
            replay_ok: true,
        });
    }

    let manifest = Manifest {
        version: new_version.to_string(),
        patches: manifest_patches,
    };
    let manifest_json = serde_json::to_vec(&manifest)?;

    // SHA256SUMS：整包 zip + 清单 + 全部补丁（格式与二进制发布一致，`Sha256Sums::parse` 可解析）。
    let mut entries: Vec<(String, String)> = Vec::new();
    for (name, bytes) in new_zip_assets {
        Sha256SumEntry::push(&mut entries, name.clone(), bytes);
    }
    Sha256SumEntry::push(&mut entries, "DELTAS.json".into(), &manifest_json);
    for (file, bytes) in &patches {
        Sha256SumEntry::push(&mut entries, file.clone(), bytes);
    }
    let sums_text = super::verify::Sha256Sums::render(&entries);

    Ok(CiDeltaOutput {
        manifest_json,
        patches,
        sums_text,
        provenance,
    })
}

/// CI 临时工作目录（RAII Drop 清理；非测试代码不依赖 dev-only tempfile crate）。
struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(tag: &str) -> Result<Self, DeltaError> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| DeltaError::Io(e.to_string()))?
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "wbs-delta-tree-{}-{}-{}-{}",
            std::process::id(),
            tag,
            nanos,
            n
        ));
        std::fs::create_dir_all(&dir).map_err(DeltaError::from)?;
        Ok(Self(dir))
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 递归收集目录下全部普通文件的相对路径 + 字节。
fn walk_files(dir: &std::path::Path) -> Result<Vec<(PathBuf, Vec<u8>)>, DeltaError> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        for entry in std::fs::read_dir(&cur).map_err(DeltaError::from)? {
            let entry = entry.map_err(DeltaError::from)?;
            let meta = entry.metadata().map_err(DeltaError::from)?;
            let path = entry.path();
            if meta.is_dir() {
                stack.push(path);
                continue;
            }
            if !meta.is_file() {
                return Err(DeltaError::malformed(format!(
                    "{} is neither a file nor a directory",
                    path.display()
                )));
            }
            let rel = path.strip_prefix(dir).map_err(|e| DeltaError::malformed(e.to_string()))?;
            let mut content = Vec::new();
            let mut file = std::fs::File::open(&path).map_err(DeltaError::from)?;
            file.read_to_end(&mut content).map_err(DeltaError::from)?;
            out.push((rel.to_path_buf(), content));
        }
    }
    Ok(out)
}

/// 逐字节比对两个目录：相对路径集合与每个文件内容必须一致。
fn compare_dir_bytes(left: &std::path::Path, right: &std::path::Path) -> Result<(), DeltaError> {
    let mut left_files = walk_files(left)?;
    let mut right_files = walk_files(right)?;
    left_files.sort();
    right_files.sort();
    if left_files.len() != right_files.len() {
        return Err(DeltaError::verify(format!(
            "replay file count {} != target {}",
            left_files.len(),
            right_files.len()
        )));
    }
    for ((lp, lb), (rp, rb)) in left_files.iter().zip(right_files.iter()) {
        if lp != rp || lb != rb {
            return Err(DeltaError::verify(format!(
                "replay file differs from target: {lp:?}"
            )));
        }
    }
    Ok(())
}

struct Sha256SumEntry;

impl Sha256SumEntry {
    fn push(entries: &mut Vec<(String, String)>, name: String, bytes: &[u8]) {
        entries.push((name, codec::sha256_hex(bytes)));
    }
}

/// 实例更新来源（决定能否向外接力分发原 zip）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateOrigin {
    /// 来自官方整包下载。
    OfficialZip,
    /// 由差分补丁升级而来。
    DeltaPatched,
    /// 本地干净安装（非更新）。
    LocalCleanInstall,
}

/// 差分更新得来的实例不向外接力分发原 zip；官方整包 / 本地干净安装可以。
///
/// 说明：上游 Magpie 源码中未检索到同名 relay/seed 规则符号；本守卫是按本卡片
/// 任务描述实现的策略约束（差分产物只在本机生效，不作为再次分发的整包源）。
pub fn can_relay_zip(origin: UpdateOrigin) -> bool {
    match origin {
        UpdateOrigin::OfficialZip | UpdateOrigin::LocalCleanInstall => true,
        UpdateOrigin::DeltaPatched => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pseudo_bytes(len: usize, seed: u64) -> Vec<u8> {
        let mut s = seed;
        let mut v = Vec::with_capacity(len);
        for i in 0..len {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            if (i / 512) % 5 == 0 {
                v.push(b'a' + (i % 26) as u8);
            } else {
                v.push(((s >> 32) & 0xFF) as u8);
            }
        }
        v
    }

    #[test]
    fn relay_policy_blocks_delta_patched_only() {
        assert!(!can_relay_zip(UpdateOrigin::DeltaPatched));
        assert!(can_relay_zip(UpdateOrigin::OfficialZip));
        assert!(can_relay_zip(UpdateOrigin::LocalCleanInstall));
    }

    #[test]
    fn generate_deltas_replays_every_patch_to_target_hash() {
        let prev: Vec<(String, Vec<u8>)> = vec![
            ("app-linux.bin".into(), pseudo_bytes(64 * 1024, 1)),
            ("app-windows.exe".into(), pseudo_bytes(64 * 1024, 2)),
            ("cli-linux".into(), pseudo_bytes(32 * 1024, 3)),
            ("cli-windows.exe".into(), pseudo_bytes(32 * 1024, 4)),
        ];
        let mut new: Vec<(String, Vec<u8>)> = Vec::new();
        for (i, (name, bytes)) in prev.iter().enumerate() {
            let mut b = bytes.clone();
            b[..256].copy_from_slice(&pseudo_bytes(256, 100 + i as u64));
            b.extend_from_slice(&b"NEW SECTION FOR DELTA ROUNDTRIP\n".repeat(8));
            new.push((name.clone(), b));
        }
        let out = generate_release_deltas("1.0", &prev, "2.0", &new).unwrap();
        assert_eq!(out.patches.len(), 4);
        assert_eq!(out.provenance.len(), 4);
        assert!(out.provenance.iter().all(|p| p.replay_ok));

        let manifest: Manifest = serde_json::from_slice(&out.manifest_json).unwrap();
        assert_eq!(manifest.version, "2.0");
        for p in &manifest.patches {
            assert!(p.size > 0);
            assert_eq!(p.from, "1.0");
        }
        // 清单与补丁都进了 SHA256SUMS。
        assert!(out.sums_text.contains("DELTAS.json"));
        for (file, _) in &out.patches {
            assert!(out.sums_text.contains(file));
        }
    }

    #[test]
    fn generate_deltas_rejects_missing_asset() {
        let prev = vec![("a.bin".into(), pseudo_bytes(1024, 1))];
        let new = vec![("b.bin".into(), pseudo_bytes(1024, 2))];
        assert!(generate_release_deltas("1.0", &prev, "2.0", &new).is_err());
    }
}
