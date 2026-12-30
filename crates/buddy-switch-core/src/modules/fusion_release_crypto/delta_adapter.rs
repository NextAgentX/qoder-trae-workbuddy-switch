//! 将 `fusion_release_crypto::ed25519` 适配进 `fusion_delta_patch`（H1）的
//! `ManifestSignatureVerifier` trait，补齐 H1 此前只有 HMAC-SHA256 与 P-256 而缺上游官方
//! Ed25519 验签器的缺口（不修改 H1 任何源码文件）。

use base64::Engine as _;

use super::ed25519;
use crate::modules::fusion_delta_patch::verify::ManifestSignatureVerifier;

/// 基于纯 Rust Ed25519 的 H1 清单签名验签器（公钥 32 字节原始公钥）。
#[derive(Clone, Debug)]
pub struct Ed25519ManifestVerifier {
    public_key: [u8; 32],
}

impl Ed25519ManifestVerifier {
    /// 从原始 32 字节公钥构造。
    pub fn from_raw(public_key: &[u8]) -> Result<Self, String> {
        if public_key.len() != 32 {
            return Err(format!("ed25519 public key must be 32 bytes, got {}", public_key.len()));
        }
        let mut pk = [0u8; 32];
        pk.copy_from_slice(public_key);
        Ok(Self { public_key: pk })
    }

    /// 从 base64 编码公钥构造（与上游 `signed.go` 的 base64 公钥格式一致）。
    pub fn from_base64(public_key_b64: &str) -> Result<Self, String> {
        let raw = base64::engine::general_purpose::STANDARD
            .decode(public_key_b64.trim().as_bytes())
            .map_err(|e| format!("ed25519 public key base64 invalid: {e}"))?;
        Self::from_raw(&raw)
    }

    /// 从 64 位 hex 编码公钥构造。
    pub fn from_hex(public_key_hex: &str) -> Result<Self, String> {
        let s = public_key_hex.trim();
        if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("ed25519 public key hex must be 64 hex chars".into());
        }
        let mut pk = [0u8; 32];
        for i in 0..32 {
            pk[i] = u8::from_str_radix(&s[2 * i..2 * i + 2], 16)
                .map_err(|e| format!("hex parse failed: {e}"))?;
        }
        Ok(Self { public_key: pk })
    }

    /// 返回公钥原始 32 字节。
    pub fn public_key_bytes(&self) -> [u8; 32] {
        self.public_key
    }
}

impl ManifestSignatureVerifier for Ed25519ManifestVerifier {
    /// `message` 为 `"magpie release <version>\n" + sums` 原始字节，`signature` 为原始 64 字节签名。
    fn verify(&self, message: &[u8], signature: &[u8]) -> Result<(), String> {
        if signature.len() != 64 {
            return Err(format!("ed25519 signature must be 64 bytes, got {}", signature.len()));
        }
        if ed25519::verify(&self.public_key, message, signature) {
            Ok(())
        } else {
            Err("ed25519 signature does not match".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::modules::fusion_delta_patch::codec;
    use crate::modules::fusion_delta_patch::updater::{
        DeltaUpgradeInput, DeltaUpdater, MockFetcher, ReleaseAsset, ReleaseInfo,
    };
    use crate::modules::fusion_release_crypto::signed::{sign_release_message, verify_release, Release, Signed, VerifyOptions};
    use std::collections::BTreeMap;

    static CTR: AtomicU64 = AtomicU64::new(1);

    struct LocalTempDir(PathBuf);

    impl LocalTempDir {
        fn new(tag: &str) -> Self {
            let n = CTR.fetch_add(1, Ordering::Relaxed);
            let p = std::env::temp_dir().join(format!(
                "wbs-f-ed25519-delta-{}-{}-{}",
                std::process::id(),
                tag,
                n
            ));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn path(&self) -> &std::path::Path { &self.0 }
    }

    impl Drop for LocalTempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn seed(tag: u8) -> [u8; 32] {
        let mut s = [0u8; 32];
        s[0] = tag;
        s[1] = 0x77;
        s[31] = 0xEE;
        s
    }

    fn pk_b64(seed: &[u8; 32]) -> String {
        base64::engine::general_purpose::STANDARD.encode(ed25519::public_key_from_seed(seed))
    }

    fn sha256_hex(b: &[u8]) -> String {
        let d = Sha256::digest(b);
        let mut s = String::with_capacity(64);
        for x in d {
            s.push_str(&format!("{:02x}", x));
        }
        s
    }

    struct DeltaFixture {
        _dir: LocalTempDir,
        out: PathBuf,
        base: Vec<u8>,
        target: Vec<u8>,
        sums: String,
        sig_raw: Vec<u8>,
        rel_info: ReleaseInfo,
        pk_b64_str: String,
    }

    fn make_fixture() -> DeltaFixture {
        let sd = seed(42);
        let pk_b = pk_b64(&sd);
        let base: Vec<u8> = (0..8192).map(|i| ((i * 7 + 3) & 0xff) as u8).collect();
        let target: Vec<u8> = (0..8192).map(|i| ((i * 13 + 11) & 0xff) as u8).collect();
        let target_sha = sha256_hex(&target);
        let sums = format!("{target_sha}  app.bin\n");
        let sig_b64 = sign_release_message(&sd, "0.1.4000", &sums);
        let sig_raw = base64::engine::general_purpose::STANDARD.decode(sig_b64).unwrap();

        let mut mock = MockFetcher::new();
        mock.put("app.bin", target.clone());

        let rel_info = ReleaseInfo {
            version: "0.1.4000".into(),
            official_base_url: "https://updates.example.com/magpie/v0.1.4000".into(),
            assets: vec![ReleaseAsset { name: "app.bin".into(), sha256: target_sha, size: target.len() as u64 }],
        };
        let _ = mock;
        let dir = LocalTempDir::new("fixture");
        let out = dir.path().join("app-upgraded.bin");
        DeltaFixture {
            _dir: dir,
            out,
            base,
            target,
            sums,
            sig_raw,
            rel_info,
            pk_b64_str: pk_b,
        }
    }

    fn run_updater(fx: &DeltaFixture, verifier: Ed25519ManifestVerifier, override_sums: Option<String>, override_sig: Option<Vec<u8>>, override_ver: Option<String>) -> crate::modules::fusion_delta_patch::updater::UpgradeReport {
        let mut mock = MockFetcher::new();
        mock.put("app.bin", fx.target.clone());
        let mut rel = fx.rel_info.clone();
        if let Some(v) = override_ver { rel.version = v; }
        let updater = DeltaUpdater::new(
            vec!["updates.example.com".into()],
            Box::new(mock),
            Some(Box::new(verifier)),
            None,
            codec::DEFAULT_MAX_OUTPUT_BYTES,
        );
        let input = DeltaUpgradeInput {
            current_exe: None,
            base_bytes: Some(fx.base.clone()),
            release: rel,
            asset: "app.bin".into(),
            sums_bytes: override_sums.unwrap_or_else(|| fx.sums.clone()).into_bytes(),
            signature_bytes: override_sig.unwrap_or_else(|| fx.sig_raw.clone()),
            out_path: fx.out.clone(),
            tree_mode: false,
            app_dir: None,
        };
        updater.upgrade_with_delta(input)
    }

    #[test]
    fn constructor_formats_and_invalid_lengths() {
        let pk = ed25519::public_key_from_seed(&seed(1));
        let a = Ed25519ManifestVerifier::from_raw(&pk).unwrap();
        let b = Ed25519ManifestVerifier::from_base64(&base64::engine::general_purpose::STANDARD.encode(pk)).unwrap();
        let hx: String = pk.iter().map(|b| format!("{:02x}", b)).collect();
        let c = Ed25519ManifestVerifier::from_hex(&hx).unwrap();
        assert_eq!(a.public_key_bytes(), b.public_key_bytes());
        assert_eq!(a.public_key_bytes(), c.public_key_bytes());
        assert!(Ed25519ManifestVerifier::from_raw(&pk[..31]).is_err());
        assert!(Ed25519ManifestVerifier::from_base64("not base64!!").is_err());
        assert!(Ed25519ManifestVerifier::from_hex("abcd").is_err());
    }

    #[test]
    fn trait_verify_accepts_valid_and_rejects_tamper_and_wrong_length() {
        let sd = seed(2);
        let pk = ed25519::public_key_from_seed(&sd);
        let v = Ed25519ManifestVerifier::from_raw(&pk).unwrap();
        let msg = b"magpie release 0.1.4000\n0123456789abcdef";
        let sig = ed25519::sign(&sd, msg);
        assert!(v.verify(msg, &sig).is_ok());
        let mut bad = sig;
        bad[10] ^= 1;
        assert!(v.verify(msg, &bad).is_err());
        assert!(v.verify(b"other", &sig).is_err());
        assert!(v.verify(msg, &sig[..63]).is_err());
        assert!(v.verify(msg, &[]).is_err());
    }

    #[test]
    fn delta_updater_full_flow_accepts_ed25519_signed_release_and_writes_target() {
        let fx = make_fixture();
        let v = Ed25519ManifestVerifier::from_base64(&fx.pk_b64_str).unwrap();
        let report = run_updater(&fx, v, None, None, None);
        assert!(report.upgraded, "Ed25519 验签通过应完成升级：steps={:?}", report.steps);
        assert!(!report.used_patch, "未提供补丁清单时应回退整包完成升级");
        assert!(report.steps.iter().any(|s| s.stage == "signature" && s.outcome == "ok"), "steps={:?}", report.steps);
        assert_eq!(std::fs::read(&fx.out).unwrap(), fx.target);
    }

    #[test]
    fn delta_updater_refuses_forged_signature_without_writing_output() {
        let fx = make_fixture();
        let v = Ed25519ManifestVerifier::from_base64(&fx.pk_b64_str).unwrap();
        let mut bad_sig = fx.sig_raw.clone();
        bad_sig[0] ^= 0x80;
        let report = run_updater(&fx, v, None, Some(bad_sig), None);
        assert!(!report.upgraded);
        assert!(report.steps.iter().any(|s| s.stage == "signature" && s.outcome == "refused"));
        assert!(!fx.out.exists(), "验签失败不得写出任何输出文件");
    }

    #[test]
    fn delta_updater_refuses_tampered_sums_or_version_without_writing_output() {
        let fx = make_fixture();
        let v1 = Ed25519ManifestVerifier::from_base64(&fx.pk_b64_str).unwrap();
        let other_hash = format!("{}  app.bin\n", sha256_hex(b"different"));
        let r1 = run_updater(&fx, v1, Some(other_hash), None, None);
        assert!(!r1.upgraded);
        assert!(!fx.out.exists());

        let v2 = Ed25519ManifestVerifier::from_base64(&fx.pk_b64_str).unwrap();
        let r2 = run_updater(&fx, v2, None, None, Some("0.1.4001".into()));
        assert!(!r2.upgraded, "版本号改变导致消息改变，签名必须失效");
        assert!(!fx.out.exists());
    }

    #[test]
    fn delta_updater_refuses_signature_by_unrelated_key() {
        let fx = make_fixture();
        let attacker_pk = pk_b64(&seed(99));
        let v = Ed25519ManifestVerifier::from_base64(&attacker_pk).unwrap();
        let report = run_updater(&fx, v, None, None, None);
        assert!(!report.upgraded);
        assert!(report.steps.iter().any(|s| s.stage == "signature" && s.outcome == "refused"));
        assert!(!fx.out.exists());
    }

    #[test]
    fn signed_go_release_verify_and_delta_updater_share_same_signing_key_and_message() {
        // 上游 `signed.go` 的 `Release` 签名与 H1 `SHA256SUMS` 签名共用同一套消息构造（"magpie release <v>\n" + sums）
        let sd = seed(77);
        let asset_name = "magpie-darwin-arm64";
        let asset_bytes = b"fake binary payload for ed25519 cross-format test";
        let h = sha256_hex(asset_bytes);
        let sums = format!("{h}  {asset_name}\n");
        let sig_b64 = sign_release_message(&sd, "0.1.4000", &sums);

        let mut rel = Release {
            version: "0.1.4000".into(),
            assets: BTreeMap::from([(asset_name.to_string(), super::super::signed::Asset {
                url: "https://updates.example.com/a".into(),
                size: asset_bytes.len() as i64,
                sha256: String::new(),
                ..super::super::signed::Asset::default()
            })]),
            signed: Some(Signed { sums: sums.clone(), sig: sig_b64 }),
            ..Release::default()
        };
        verify_release(
            &mut rel,
            &VerifyOptions { signing_key_base64: pk_b64(&sd), custom_update_feed: false },
        )
        .expect("signed.go 语义 verify 应通过");

        // 同一签名 base64 解出的 64 字节同样通过 H1 ManifestSignatureVerifier 接口
        let v = Ed25519ManifestVerifier::from_base64(&pk_b64(&sd)).unwrap();
        let sig_raw = base64::engine::general_purpose::STANDARD.decode(&rel.signed.as_ref().unwrap().sig).unwrap();
        let msg = format!("magpie release {}\n{}", rel.version, rel.signed.as_ref().unwrap().sums);
        assert!(v.verify(msg.as_bytes(), &sig_raw).is_ok());
    }
}