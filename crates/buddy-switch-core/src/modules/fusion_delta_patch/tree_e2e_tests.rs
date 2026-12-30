//! Wave 7 P3：Tree 差分 CI 生成 / 客户端升级基线 / 整包回退解包 E2E 测试。
//!
//! 覆盖：CI `generate_release_tree_deltas` 条目语义 / 自回放闭环 / 缺配对与非法 zip 拒绝；
//! 客户端 Tree 模式 `tree_of_dir` 基线选补丁、补丁护栏防混串、整包回退安全解包目录、
//! Zip-Slip / 绝对路径 / 符号链接 / 元数据条目拒绝、平台检查 fail-closed 不留半成品。

use super::ci::generate_release_tree_deltas;
use super::codec;
use super::manifest::{file_name, Manifest, Patch, MANIFEST_NAME};
use super::tree;
use super::updater::{
    DeltaUpgradeInput, DeltaUpdater, MockFetcher, ReleaseAsset, ReleaseInfo,
};
use super::verify::{HmacSha256Verifier, PlatformSignatureCheck, Sha256Sums};
use std::io::Write;
use std::path::{Path, PathBuf};

const ASSET: &str = "MyApp.app.zip";
const APP_NAME: &str = "MyApp.app";
const KEY: &[u8] = b"test-hmac-key";

// ---------------------------------------------------------------------------
// 测试夹具 helpers
// ---------------------------------------------------------------------------

fn pseudo(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed;
    let mut v = Vec::with_capacity(len);
    for i in 0..len {
        s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        if (i / 1024) % 3 == 0 {
            v.push(b'a' + (i % 26) as u8);
        } else {
            v.push(((s >> 32) & 0xFF) as u8);
        }
    }
    v
}

fn hmac_sign(key: &[u8], msg: &[u8]) -> Vec<u8> {
    use hmac::{Hmac, Mac};
    type H = Hmac<sha2::Sha256>;
    let mut m = H::new_from_slice(key).unwrap();
    m.update(msg);
    m.finalize().into_bytes().to_vec()
}

fn write_file<P: AsRef<Path>>(p: P, b: &[u8]) {
    std::fs::write(p.as_ref(), b).unwrap();
}

/// 用 `zip::ZipWriter` 动态生成顶层 `<app_name>/...` 的 `.app.zip` 字节。
fn app_zip(app_name: &str, files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = Vec::new();
    {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let options = zip::write::FileOptions::<()>::default();
        for (rel, content) in files {
            writer
                .start_file(format!("{app_name}/{rel}"), options)
                .unwrap();
            writer.write_all(content).unwrap();
        }
        writer.finish().unwrap();
    }
    buf
}

fn render_sums(entries: &[(&str, &[u8])]) -> String {
    let e: Vec<(String, String)> = entries
        .iter()
        .map(|(n, b)| ((*n).to_string(), codec::sha256_hex(b)))
        .collect();
    Sha256Sums::render(&e)
}

/// 注入后通过的平台检查器：要求 app 目录下存在 `Contents/Info.plist`（或根级 `Info.plist`）。
struct MarkerCheck;

impl PlatformSignatureCheck for MarkerCheck {
    fn check_app(&self, app_dir: &Path) -> Result<(), String> {
        if app_dir.join("Contents/Info.plist").exists() || app_dir.join("Info.plist").exists() {
            Ok(())
        } else {
            Err("missing Info.plist marker".into())
        }
    }
}

/// 一律拒绝的平台检查器（fail-closed 夹具）。
struct DenyCheck;

impl PlatformSignatureCheck for DenyCheck {
    fn check_app(&self, _app_dir: &Path) -> Result<(), String> {
        Err("check denied".into())
    }
}

/// 首次平台检查拒绝、之后放行的检查器：用于验证补丁阶段 `check_app` 失败后
/// 清理半成品并回退整包（整包阶段再次调用时按 Info.plist 标记判定）。
struct FirstRejectCheck {
    calls: std::sync::Mutex<u8>,
}

impl PlatformSignatureCheck for FirstRejectCheck {
    fn check_app(&self, app_dir: &Path) -> Result<(), String> {
        let mut n = self.calls.lock().unwrap();
        *n += 1;
        if *n == 1 {
            return Err("first check rejected".into());
        }
        if app_dir.join("Contents/Info.plist").exists() || app_dir.join("Info.plist").exists() {
            Ok(())
        } else {
            Err("missing Info.plist".into())
        }
    }
}

struct TreeFixture {
    _dir: tempfile::TempDir,
    app_dir: PathBuf,
    base_tree: Vec<u8>,
    target_tree: Vec<u8>,
    whole_zip: Vec<u8>,
    patch: Vec<u8>,
    patch_file: String,
    sums: String,
    sig: Vec<u8>,
    mock: MockFetcher,
    release: ReleaseInfo,
}

impl TreeFixture {
    fn new() -> Self {
        Self::new_with_zip(None)
    }

    /// `whole_zip_override`：替换整包资产字节（用于恶意 zip / 非标准 zip 回退场景）。
    fn new_with_zip(whole_zip_override: Option<Vec<u8>>) -> Self {
        let dir = tempfile::tempdir().unwrap();

        // 旧 app 目录（Tree 基线来源）。
        let app_dir = dir.path().join(APP_NAME);
        std::fs::create_dir_all(app_dir.join("Contents/MacOS")).unwrap();
        std::fs::create_dir_all(app_dir.join("Contents/Resources")).unwrap();
        write_file(app_dir.join("Contents/Info.plist"), b"<?xml prev");
        let prev_exe = pseudo(4096, 1);
        write_file(app_dir.join("Contents/MacOS/MyApp"), &prev_exe);
        write_file(app_dir.join("Contents/Resources/icon.bin"), &pseudo(256, 2));
        let base_tree = tree::tree_of_dir(&app_dir).unwrap();

        // 目标 app 目录。
        let target_dir = dir.path().join("target.app");
        std::fs::create_dir_all(target_dir.join("Contents/MacOS")).unwrap();
        std::fs::create_dir_all(target_dir.join("Contents/Resources")).unwrap();
        let target_plist = b"<?xml target".to_vec();
        let target_exe = {
            let mut b = prev_exe.clone();
            b[..256].copy_from_slice(&pseudo(256, 11));
            b
        };
        let target_icon = pseudo(256, 3);
        let target_extra = pseudo(128, 4);
        write_file(target_dir.join("Contents/Info.plist"), &target_plist);
        write_file(target_dir.join("Contents/MacOS/MyApp"), &target_exe);
        write_file(target_dir.join("Contents/Resources/icon.bin"), &target_icon);
        write_file(target_dir.join("Contents/Resources/extra.dat"), &target_extra);
        let target_tree = tree::tree_of_dir(&target_dir).unwrap();

        let whole_zip = match whole_zip_override {
            Some(z) => z,
            None => app_zip(
                APP_NAME,
                &[
                    ("Contents/Info.plist", target_plist.as_slice()),
                    ("Contents/MacOS/MyApp", target_exe.as_slice()),
                    ("Contents/Resources/icon.bin", target_icon.as_slice()),
                    ("Contents/Resources/extra.dat", target_extra.as_slice()),
                ],
            ),
        };

        let patch = codec::create_patch_from(&base_tree, &target_tree).unwrap();
        let patch_file = file_name(ASSET, "1.0");

        let manifest = Manifest {
            version: "2.0".into(),
            patches: vec![Patch {
                asset: ASSET.into(),
                from: "1.0".into(),
                file: patch_file.clone(),
                base: codec::sha256_hex(&base_tree),
                target: codec::sha256_hex(&target_tree),
                size: patch.len() as i64,
                tree: true,
            }],
        };
        let manifest_json = serde_json::to_vec(&manifest).unwrap();
        let sums = render_sums(&[
            (ASSET, &whole_zip),
            (MANIFEST_NAME, &manifest_json),
            (&patch_file, &patch),
        ]);
        let sig = hmac_sign(KEY, format!("magpie release 2.0\n{sums}").as_bytes());

        let mut mock = MockFetcher::new();
        mock.put(ASSET, whole_zip.clone());
        mock.put(MANIFEST_NAME, manifest_json.clone());
        mock.put(&patch_file, patch.clone());

        let release = ReleaseInfo {
            version: "2.0".into(),
            official_base_url: "https://updates.example.com".into(),
            assets: vec![
                ReleaseAsset {
                    name: ASSET.into(),
                    sha256: codec::sha256_hex(&whole_zip),
                    size: whole_zip.len() as u64,
                },
                ReleaseAsset {
                    name: MANIFEST_NAME.into(),
                    sha256: codec::sha256_hex(&manifest_json),
                    size: manifest_json.len() as u64,
                },
                ReleaseAsset {
                    name: patch_file.clone(),
                    sha256: codec::sha256_hex(&patch),
                    size: patch.len() as u64,
                },
            ],
        };

        Self {
            _dir: dir,
            app_dir,
            base_tree,
            target_tree,
            whole_zip,
            patch,
            patch_file,
            sums,
            sig,
            mock,
            release,
        }
    }

    fn make_input(&self, out_path: PathBuf, base_bytes: Option<Vec<u8>>) -> DeltaUpgradeInput {
        DeltaUpgradeInput {
            current_exe: None,
            base_bytes,
            release: self.release.clone(),
            asset: ASSET.into(),
            sums_bytes: self.sums.clone().into_bytes(),
            signature_bytes: self.sig.clone(),
            out_path,
            tree_mode: true,
            app_dir: Some(self.app_dir.clone()),
        }
    }

    fn build_updater(mock: MockFetcher, check: Option<Box<dyn PlatformSignatureCheck>>) -> DeltaUpdater {
        let verifier = HmacSha256Verifier::new(KEY.to_vec()).unwrap();
        DeltaUpdater::new(
            vec!["updates.example.com".into()],
            Box::new(mock),
            Some(Box::new(verifier)),
            check,
            codec::DEFAULT_MAX_OUTPUT_BYTES,
        )
    }
}

fn assert_dir_matches_target(out: &Path, target_tree: &[u8]) {
    let got = tree::tree_of_dir(out).unwrap();
    assert_eq!(
        codec::sha256_hex(&got),
        codec::sha256_hex(target_tree),
        "out tree does not match target tree"
    );
}

// ---------------------------------------------------------------------------
// CI：generate_release_tree_deltas
// ---------------------------------------------------------------------------

#[test]
fn ci_tree_deltas_produces_tree_patches_and_sums() {
    let prev_zip = app_zip(
        APP_NAME,
        &[
            ("Contents/Info.plist", b"prev".as_slice()),
            ("Contents/MacOS/MyApp", &pseudo(4096, 1)),
        ],
    );
    let new_zip = app_zip(
        APP_NAME,
        &[
            ("Contents/Info.plist", b"target".as_slice()),
            ("Contents/MacOS/MyApp", &pseudo(4097, 2)),
        ],
    );
    let out = generate_release_tree_deltas(
        "1.0",
        &[("MyApp.app.zip".into(), prev_zip)],
        "2.0",
        &[("MyApp.app.zip".into(), new_zip)],
    )
    .unwrap();

    let m: Manifest = serde_json::from_slice(&out.manifest_json).unwrap();
    assert_eq!(m.version, "2.0");
    assert_eq!(m.patches.len(), 1);
    let p = &m.patches[0];
    assert!(p.tree, "manifest entry must be tree=true");
    assert!(!p.base.is_empty() && !p.target.is_empty());
    assert!(p.size > 0);
    assert_eq!(p.asset, "MyApp.app.zip");
    assert_eq!(p.file, "MyApp.app.zip.from-1.0.zst");
    assert!(out.sums_text.contains("MyApp.app.zip"));
    assert!(out.sums_text.contains("DELTAS.json"));
    assert!(out.sums_text.contains(&p.file));
    assert!(out.provenance.len() == 1);
    assert!(out.provenance[0].replay_ok);
    assert!(out.provenance[0].generator.contains("/tree"));
}

fn run_ci_pair(prev: &[(&str, &[u8])], new: &[(&str, &[u8])]) {
    let pz = app_zip(APP_NAME, prev);
    let nz = app_zip(APP_NAME, new);
    let out = generate_release_tree_deltas(
        "1.0",
        &[("x.app.zip".into(), pz)],
        "2.0",
        &[("x.app.zip".into(), nz)],
    )
    .unwrap();
    assert_eq!(out.patches.len(), 1);
    assert_eq!(out.provenance.len(), 1);
}

#[test]
fn ci_tree_deltas_replays_added_removed_modified_and_large() {
    // 修改嵌套文件。
    run_ci_pair(&[("a.txt", &pseudo(1024, 1))], &[("a.txt", &pseudo(1024, 2))]);
    // 新增文件。
    run_ci_pair(
        &[("a.txt", &pseudo(1024, 1))],
        &[("a.txt", &pseudo(1024, 1)), ("b.txt", &pseudo(512, 3))],
    );
    // 删除文件。
    run_ci_pair(
        &[("a.txt", &pseudo(1024, 1)), ("b.txt", &pseudo(512, 3))],
        &[("a.txt", &pseudo(1024, 1))],
    );
    // 大文件局部修改。
    let large_prev = pseudo(64 * 1024, 5);
    let mut large_new = large_prev.clone();
    large_new[..512].copy_from_slice(&pseudo(512, 6));
    run_ci_pair(&[("a.bin", &large_prev)], &[("a.bin", &large_new)]);
}

#[test]
fn ci_tree_deltas_rejects_missing_prev_asset() {
    let nz = app_zip(APP_NAME, &[("a.txt", b"x".as_slice())]);
    assert!(generate_release_tree_deltas("1.0", &[], "2.0", &[("x.app.zip".into(), nz)]).is_err());
}

#[test]
fn ci_tree_deltas_rejects_missing_new_asset() {
    let pz = app_zip(APP_NAME, &[("a.txt", b"x".as_slice())]);
    assert!(generate_release_tree_deltas("1.0", &[("x.app.zip".into(), pz)], "2.0", &[]).is_err());
}

#[test]
fn ci_tree_deltas_rejects_non_zip_bytes() {
    let bad = b"this is not a zip archive".to_vec();
    assert!(generate_release_tree_deltas(
        "1.0",
        &[("x.app.zip".into(), bad.clone())],
        "2.0",
        &[("x.app.zip".into(), bad)]
    )
    .is_err());
}

#[test]
fn ci_tree_patch_is_smaller_than_target_tree_overlapping() {
    let base = pseudo(64 * 1024, 1);
    let mut target = base.clone();
    target[..1024].copy_from_slice(&pseudo(1024, 7));
    let pz = app_zip(APP_NAME, &[("a.bin", &base)]);
    let nz = app_zip(APP_NAME, &[("a.bin", &target)]);
    let td = tempfile::tempdir().unwrap();
    let zp = td.path().join("x.zip");
    write_file(&zp, &nz);
    let target_tree = tree::tree_of_zip(&zp).unwrap();

    let out = generate_release_tree_deltas(
        "1.0",
        &[("x.app.zip".into(), pz)],
        "2.0",
        &[("x.app.zip".into(), nz)],
    )
    .unwrap();
    // 高度重叠数据：补丁体积应小于目标 Tree 的一半。
    assert!(
        out.patches[0].1.len() < target_tree.len() / 2,
        "patch {} bytes vs target tree {} bytes",
        out.patches[0].1.len(),
        target_tree.len()
    );
}

// ---------------------------------------------------------------------------
// 客户端：Tree 模式差分成功路径
// ---------------------------------------------------------------------------

#[test]
fn tree_upgrade_patch_uses_app_dir_tree_baseline() {
    let fx = TreeFixture::new();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join(APP_NAME);
    let updater = TreeFixture::build_updater(fx.mock.clone(), Some(Box::new(MarkerCheck)));
    let report = updater.upgrade_with_delta(fx.make_input(out.clone(), None));
    assert!(report.upgraded, "report: {report:?}");
    assert!(report.used_patch);
    assert!(out.is_dir());
    assert_dir_matches_target(&out, &fx.target_tree);
}

// ---------------------------------------------------------------------------
// 客户端：整包回退（Tree 模式解 zip 为目录）
// ---------------------------------------------------------------------------

#[test]
fn tree_fallback_whole_unzips_to_directory() {
    let mut fx = TreeFixture::new();
    fx.mock.body.remove(&fx.patch_file); // 补丁 404 → 回退整包
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join(APP_NAME);
    let updater = TreeFixture::build_updater(fx.mock.clone(), Some(Box::new(MarkerCheck)));
    let report = updater.upgrade_with_delta(fx.make_input(out.clone(), None));
    assert!(report.upgraded, "report: {report:?}");
    assert!(!report.used_patch);
    assert!(out.is_dir(), "out_path must be a directory, not a raw zip file");
    assert_dir_matches_target(&out, &fx.target_tree);
}

#[test]
fn tree_fallback_replaces_existing_plain_file_out_path() {
    let mut fx = TreeFixture::new();
    fx.mock.body.remove(&fx.patch_file);
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join(APP_NAME);
    write_file(&out, b"stale old file");
    let updater = TreeFixture::build_updater(fx.mock.clone(), Some(Box::new(MarkerCheck)));
    let report = updater.upgrade_with_delta(fx.make_input(out.clone(), None));
    assert!(report.upgraded, "report: {report:?}");
    assert!(out.is_dir());
    assert_dir_matches_target(&out, &fx.target_tree);
}

#[test]
fn tree_baseline_tampered_falls_back_whole() {
    let fx = TreeFixture::new();
    let plist = fx.app_dir.join("Contents/Info.plist");
    let mut b = std::fs::read(&plist).unwrap();
    b[0] ^= 0xFF;
    write_file(&plist, &b);
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join(APP_NAME);
    let updater = TreeFixture::build_updater(fx.mock.clone(), Some(Box::new(MarkerCheck)));
    let report = updater.upgrade_with_delta(fx.make_input(out.clone(), None));
    assert!(report.upgraded, "report: {report:?}");
    assert!(!report.used_patch);
    assert!(out.is_dir());
    assert_dir_matches_target(&out, &fx.target_tree);
}

#[test]
fn tree_patch_tampered_hash_falls_back_whole() {
    let mut fx = TreeFixture::new();
    let mut bad = fx.patch.clone();
    let half = bad.len() / 2;
    bad[half] ^= 0xFF;
    fx.mock.body.insert(fx.patch_file.clone(), bad);
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join(APP_NAME);
    let updater = TreeFixture::build_updater(fx.mock.clone(), Some(Box::new(MarkerCheck)));
    let report = updater.upgrade_with_delta(fx.make_input(out.clone(), None));
    assert!(report.upgraded, "report: {report:?}");
    assert!(!report.used_patch);
    assert!(out.is_dir());
    assert_dir_matches_target(&out, &fx.target_tree);
}

#[test]
fn tree_patch_target_mismatch_falls_back_whole() {
    let mut fx = TreeFixture::new();
    let other: Vec<u8> = (0..2048).map(|i| (i & 0xff) as u8).collect();
    let td = tempfile::tempdir().unwrap();
    write_file(td.path().join("o.txt"), &other);
    let other_tree = tree::tree_of_dir(td.path()).unwrap();
    let wrong_patch = codec::create_patch_from(&fx.base_tree, &other_tree).unwrap();
    fx.mock.body.insert(fx.patch_file.clone(), wrong_patch);
    let out_dir = tempfile::tempdir().unwrap();
    let out = out_dir.path().join(APP_NAME);
    let updater = TreeFixture::build_updater(fx.mock.clone(), Some(Box::new(MarkerCheck)));
    let report = updater.upgrade_with_delta(fx.make_input(out.clone(), None));
    assert!(report.upgraded, "report: {report:?}");
    assert!(!report.used_patch);
    assert!(out.is_dir());
    assert_dir_matches_target(&out, &fx.target_tree);
}

#[test]
fn tree_whole_platform_check_rejection_leaves_no_product() {
    let mut fx = TreeFixture::new();
    fx.mock.body.remove(&fx.patch_file); // 强制走整包回退
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join(APP_NAME);
    let updater = TreeFixture::build_updater(fx.mock.clone(), Some(Box::new(DenyCheck)));
    let report = updater.upgrade_with_delta(fx.make_input(out.clone(), None));
    assert!(!report.upgraded, "report: {report:?}");
    assert!(!report.used_patch);
    assert!(!out.exists(), "fail-closed: no staged product may remain");
}

#[test]
fn tree_patch_platform_check_rejection_falls_back_to_whole() {
    let fx = TreeFixture::new();
    let check = FirstRejectCheck {
        calls: std::sync::Mutex::new(0),
    };
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join(APP_NAME);
    let updater = TreeFixture::build_updater(fx.mock.clone(), Some(Box::new(check)));
    let report = updater.upgrade_with_delta(fx.make_input(out.clone(), None));
    assert!(report.upgraded, "report: {report:?}");
    assert!(!report.used_patch, "patch stage rejected; must fall back to whole");
    assert!(out.is_dir());
    assert_dir_matches_target(&out, &fx.target_tree);
}

// ---------------------------------------------------------------------------
// 客户端：恶意 zip 防护（Zip-Slip / 绝对路径 / 盘符 / 反斜杠 / 符号链接 / 元数据）
// ---------------------------------------------------------------------------

fn malicious_fixture(entries: &[(&str, &[u8])]) -> TreeFixture {
    let mut buf = Vec::new();
    {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let options = zip::write::FileOptions::<()>::default();
        for (name, content) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(content).unwrap();
        }
        writer.finish().unwrap();
    }
    let mut fx = TreeFixture::new_with_zip(Some(buf));
    // 剔除补丁，强制走整包回退路径，使恶意 zip 被解包校验拦截。
    fx.mock.body.remove(&fx.patch_file);
    fx
}

#[test]
fn tree_fallback_zip_slip_member_is_refused() {
    let fx = malicious_fixture(&[
        ("../evil.txt", b"evil".as_slice()),
        ("MyApp.app/Contents/Info.plist", b"<?xml".as_slice()),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join(APP_NAME);
    let updater = TreeFixture::build_updater(fx.mock.clone(), Some(Box::new(MarkerCheck)));
    let report = updater.upgrade_with_delta(fx.make_input(out.clone(), None));
    assert!(!report.upgraded);
    assert!(!dir.path().join("evil.txt").exists(), "Zip-Slip 逃逸文件零写出");
    assert!(!out.exists());
}

#[test]
fn tree_fallback_zip_absolute_path_member_is_refused() {
    let fx = malicious_fixture(&[
        ("/evil.txt", b"evil".as_slice()),
        ("MyApp.app/Contents/Info.plist", b"<?xml".as_slice()),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join(APP_NAME);
    let updater = TreeFixture::build_updater(fx.mock.clone(), Some(Box::new(MarkerCheck)));
    let report = updater.upgrade_with_delta(fx.make_input(out.clone(), None));
    assert!(!report.upgraded);
    assert!(!out.exists());
}

#[test]
fn tree_fallback_zip_backslash_traversal_member_is_refused() {
    let fx = malicious_fixture(&[
        ("MyApp.app\\..\\evil.txt", b"evil".as_slice()),
        ("MyApp.app/Contents/Info.plist", b"<?xml".as_slice()),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join(APP_NAME);
    let updater = TreeFixture::build_updater(fx.mock.clone(), Some(Box::new(MarkerCheck)));
    let report = updater.upgrade_with_delta(fx.make_input(out.clone(), None));
    assert!(!report.upgraded);
    assert!(!out.exists());
}

/// 构造含 Unix symlink 条目的 zip：`zip` writer 的 `unix_permissions` 会把 mode 掩码到
/// 0o777（写不进 S_IFLNK 类型位），因此写完后手工篡改中央目录，把 link 条目的 host OS
/// 标为 Unix、外部属性置为 `0o120777 << 16`，模拟真实打包工具产出的 symlink 条目。
fn make_zip_with_symlink_entry() -> Vec<u8> {
    let mut buf = Vec::new();
    {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let opts = zip::write::FileOptions::<()>::default();
        writer
            .start_file("MyApp.app/Contents/Info.plist", opts)
            .unwrap();
        writer.write_all(b"<?xml").unwrap();
        writer.start_file("MyApp.app/Contents/link", opts).unwrap();
        writer.write_all(b"../evil").unwrap();
        writer.finish().unwrap();
    }
    let mut data = buf;
    let eocd = data
        .windows(4)
        .rposition(|w| w == [0x50, 0x4b, 0x05, 0x06])
        .expect("EOCD not found");
    let cd_offset = u32::from_le_bytes([data[eocd + 16], data[eocd + 17], data[eocd + 18], data[eocd + 19]]) as usize;
    let mut p = cd_offset;
    while p + 46 <= data.len() && data[p..p + 4] == [0x50, 0x4b, 0x01, 0x02] {
        let name_len = u16::from_le_bytes([data[p + 28], data[p + 29]]) as usize;
        let extra_len = u16::from_le_bytes([data[p + 30], data[p + 31]]) as usize;
        let comment_len = u16::from_le_bytes([data[p + 32], data[p + 33]]) as usize;
        let name = &data[p + 46..p + 46 + name_len];
        if name == b"MyApp.app/Contents/link" {
            // version made by 为 u16 小端：+4 低字节 = 规范版本 2.0(20)，
            // +5 高字节 = host OS，Unix = 3。
            data[p + 4] = 20;
            data[p + 5] = 3;
            // 外部属性：Unix symlink 模式 0o120777 左移 16 位。
            let mode = 0o120777u32 << 16;
            data[p + 38..p + 42].copy_from_slice(&mode.to_le_bytes());
        }
        p += 46 + name_len + extra_len + comment_len;
    }
    data
}

#[test]
fn tree_fallback_zip_symlink_member_is_refused() {
    let mut fx = TreeFixture::new_with_zip(Some(make_zip_with_symlink_entry()));
    fx.mock.body.remove(&fx.patch_file);
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join(APP_NAME);
    let updater = TreeFixture::build_updater(fx.mock.clone(), Some(Box::new(MarkerCheck)));
    let report = updater.upgrade_with_delta(fx.make_input(out.clone(), None));
    assert!(!report.upgraded);
    assert!(!out.exists());
}

#[test]
fn tree_fallback_zip_macos_metadata_member_is_refused() {
    let fx = malicious_fixture(&[
        ("__MACOSX/._MyApp.app", b"metadata".as_slice()),
        ("MyApp.app/Contents/Info.plist", b"<?xml".as_slice()),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join(APP_NAME);
    let updater = TreeFixture::build_updater(fx.mock.clone(), Some(Box::new(MarkerCheck)));
    let report = updater.upgrade_with_delta(fx.make_input(out.clone(), None));
    assert!(!report.upgraded);
    assert!(!out.exists());
}

// ---------------------------------------------------------------------------
// 客户端：混合清单隔离（binary / tree 补丁不可混选）
// ---------------------------------------------------------------------------

struct MixedFixture {
    _dir: tempfile::TempDir,
    app_dir: PathBuf,
    binary_base: Vec<u8>,
    binary_target: Vec<u8>,
    binary_patch_file: String,
    tree_patch_file: String,
    sums: String,
    sig: Vec<u8>,
    mock: MockFetcher,
    release: ReleaseInfo,
}

impl MixedFixture {
    fn new() -> Self {
        let fx = TreeFixture::new();

        let binary_base = pseudo(4096, 20);
        let binary_target = {
            let mut b = binary_base.clone();
            b[..128].copy_from_slice(&pseudo(128, 21));
            b
        };
        let binary_patch = codec::create_patch_from(&binary_base, &binary_target).unwrap();
        let binary_patch_file = file_name("app.bin", "1.0");
        let tree_patch_file = fx.patch_file.clone();

        let manifest = Manifest {
            version: "2.0".into(),
            patches: vec![
                Patch {
                    asset: "app.bin".into(),
                    from: "1.0".into(),
                    file: binary_patch_file.clone(),
                    base: codec::sha256_hex(&binary_base),
                    target: codec::sha256_hex(&binary_target),
                    size: binary_patch.len() as i64,
                    tree: false,
                },
                Patch {
                    asset: ASSET.into(),
                    from: "1.0".into(),
                    file: tree_patch_file.clone(),
                    base: codec::sha256_hex(&fx.base_tree),
                    target: codec::sha256_hex(&fx.target_tree),
                    size: fx.patch.len() as i64,
                    tree: true,
                },
            ],
        };
        let manifest_json = serde_json::to_vec(&manifest).unwrap();
        let sums = render_sums(&[
            ("app.bin", &binary_target),
            (ASSET, &fx.whole_zip),
            (MANIFEST_NAME, &manifest_json),
            (&binary_patch_file, &binary_patch),
            (&tree_patch_file, &fx.patch),
        ]);
        let sig = hmac_sign(KEY, format!("magpie release 2.0\n{sums}").as_bytes());

        let mut mock = MockFetcher::new();
        mock.put("app.bin", binary_target.clone());
        mock.put(ASSET, fx.whole_zip.clone());
        mock.put(MANIFEST_NAME, manifest_json.clone());
        mock.put(&binary_patch_file, binary_patch.clone());
        mock.put(&tree_patch_file, fx.patch.clone());

        let release = ReleaseInfo {
            version: "2.0".into(),
            official_base_url: "https://updates.example.com".into(),
            assets: vec![
                ReleaseAsset {
                    name: "app.bin".into(),
                    sha256: codec::sha256_hex(&binary_target),
                    size: binary_target.len() as u64,
                },
                ReleaseAsset {
                    name: ASSET.into(),
                    sha256: codec::sha256_hex(&fx.whole_zip),
                    size: fx.whole_zip.len() as u64,
                },
                ReleaseAsset {
                    name: MANIFEST_NAME.into(),
                    sha256: codec::sha256_hex(&manifest_json),
                    size: manifest_json.len() as u64,
                },
                ReleaseAsset {
                    name: binary_patch_file.clone(),
                    sha256: codec::sha256_hex(&binary_patch),
                    size: binary_patch.len() as u64,
                },
                ReleaseAsset {
                    name: tree_patch_file.clone(),
                    sha256: codec::sha256_hex(&fx.patch),
                    size: fx.patch.len() as u64,
                },
            ],
        };

        Self {
            _dir: fx._dir,
            app_dir: fx.app_dir,
            binary_base,
            binary_target,
            binary_patch_file,
            tree_patch_file,
            sums,
            sig,
            mock,
            release,
        }
    }

    fn binary_input(&self, out_path: PathBuf) -> DeltaUpgradeInput {
        DeltaUpgradeInput {
            current_exe: None,
            base_bytes: Some(self.binary_base.clone()),
            release: self.release.clone(),
            asset: "app.bin".into(),
            sums_bytes: self.sums.clone().into_bytes(),
            signature_bytes: self.sig.clone(),
            out_path,
            tree_mode: false,
            app_dir: None,
        }
    }

    fn tree_input(&self, out_path: PathBuf) -> DeltaUpgradeInput {
        DeltaUpgradeInput {
            current_exe: None,
            base_bytes: None,
            release: self.release.clone(),
            asset: ASSET.into(),
            sums_bytes: self.sums.clone().into_bytes(),
            signature_bytes: self.sig.clone(),
            out_path,
            tree_mode: true,
            app_dir: Some(self.app_dir.clone()),
        }
    }
}

#[test]
fn mixed_manifest_binary_mode_picks_binary_patch_not_tree() {
    let fx = MixedFixture::new();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("app.bin");
    let updater = DeltaUpdater::new(
        vec!["updates.example.com".into()],
        Box::new(fx.mock.clone()),
        Some(Box::new(HmacSha256Verifier::new(KEY.to_vec()).unwrap())),
        Some(Box::new(MarkerCheck)),
        codec::DEFAULT_MAX_OUTPUT_BYTES,
    );
    let report = updater.upgrade_with_delta(fx.binary_input(out.clone()));
    assert!(report.upgraded, "report: {report:?}");
    assert!(report.used_patch);
    assert_eq!(std::fs::read(&out).unwrap(), fx.binary_target);
    let requested = fx.mock.requested_urls();
    assert!(
        !requested.iter().any(|u| u.contains(&fx.tree_patch_file)),
        "binary 模式不得请求 Tree 补丁"
    );
}

#[test]
fn mixed_manifest_tree_mode_picks_tree_patch_not_binary() {
    let fx = MixedFixture::new();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join(APP_NAME);
    let updater = DeltaUpdater::new(
        vec!["updates.example.com".into()],
        Box::new(fx.mock.clone()),
        Some(Box::new(HmacSha256Verifier::new(KEY.to_vec()).unwrap())),
        Some(Box::new(MarkerCheck)),
        codec::DEFAULT_MAX_OUTPUT_BYTES,
    );
    let report = updater.upgrade_with_delta(fx.tree_input(out.clone()));
    assert!(report.upgraded, "report: {report:?}");
    assert!(report.used_patch);
    assert!(out.is_dir());
    let requested = fx.mock.requested_urls();
    assert!(
        !requested.iter().any(|u| u.contains(&fx.binary_patch_file)),
        "Tree 模式不得请求 binary 补丁"
    );
}

#[test]
fn select_guard_rejects_type_mismatch_on_same_asset() {
    // 同一资产 "shared" 同时挂 binary 条目（base=Hbin）与 tree 条目（base=Htree）；
    // Tree 模式基线用 binary 字节 → find 命中 binary 条目 → 护栏拒绝 → 回退整包。
    let fx = TreeFixture::new();
    let binary_base = pseudo(4096, 20);
    let binary_patch = codec::create_patch_from(&binary_base, &pseudo(4096, 21)).unwrap();
    let shared = "shared.app.zip";
    let binary_file = file_name(shared, "1.0");
    let tree_file = fx.patch_file.clone();

    let manifest = Manifest {
        version: "2.0".into(),
        patches: vec![
            Patch {
                asset: shared.into(),
                from: "1.0".into(),
                file: binary_file.clone(),
                base: codec::sha256_hex(&binary_base),
                target: codec::sha256_hex(&pseudo(4096, 21)),
                size: binary_patch.len() as i64,
                tree: false,
            },
            Patch {
                asset: shared.into(),
                from: "1.0".into(),
                file: tree_file.clone(),
                base: codec::sha256_hex(&fx.base_tree),
                target: codec::sha256_hex(&fx.target_tree),
                size: fx.patch.len() as i64,
                tree: true,
            },
        ],
    };
    let manifest_json = serde_json::to_vec(&manifest).unwrap();
    let sums = render_sums(&[
        (shared, &fx.whole_zip),
        (MANIFEST_NAME, &manifest_json),
        (&binary_file, &binary_patch),
        (&tree_file, &fx.patch),
    ]);
    let sig = hmac_sign(KEY, format!("magpie release 2.0\n{sums}").as_bytes());

    let mut mock = MockFetcher::new();
    mock.put(shared, fx.whole_zip.clone());
    mock.put(MANIFEST_NAME, manifest_json.clone());
    mock.put(&binary_file, binary_patch);
    mock.put(&tree_file, fx.patch);

    let release = ReleaseInfo {
        version: "2.0".into(),
        official_base_url: "https://updates.example.com".into(),
        assets: vec![
            ReleaseAsset {
                name: shared.into(),
                sha256: codec::sha256_hex(&fx.whole_zip),
                size: fx.whole_zip.len() as u64,
            },
            ReleaseAsset {
                name: MANIFEST_NAME.into(),
                sha256: codec::sha256_hex(&manifest_json),
                size: manifest_json.len() as u64,
            },
        ],
    };

    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join(APP_NAME);
    let updater = DeltaUpdater::new(
        vec!["updates.example.com".into()],
        Box::new(mock),
        Some(Box::new(HmacSha256Verifier::new(KEY.to_vec()).unwrap())),
        Some(Box::new(MarkerCheck)),
        codec::DEFAULT_MAX_OUTPUT_BYTES,
    );
    let input = DeltaUpgradeInput {
        current_exe: None,
        base_bytes: Some(binary_base),
        release,
        asset: shared.into(),
        sums_bytes: sums.into_bytes(),
        signature_bytes: sig,
        out_path: out.clone(),
        tree_mode: true,
        app_dir: None,
    };
    let report = updater.upgrade_with_delta(input);
    assert!(report.upgraded, "report: {report:?}");
    assert!(!report.used_patch, "类型护栏必须拒绝混串补丁并回退整包");
    assert!(out.is_dir());
}
