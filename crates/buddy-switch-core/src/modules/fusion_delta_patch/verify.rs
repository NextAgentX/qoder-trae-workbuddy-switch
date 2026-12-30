//! 签名 / 哈希校验（fail-closed）：先验 `SHA256SUMS` 签名与清单 / 补丁字节哈希，
//! 再允许进入补丁应用；任何一步失败都回退整包，绝不执行半补丁。
//!
//! 上游锚点：`internal/update/signed.go`（ed25519 验签 + 清单哈希表）、
//! `internal/update/patch.go`（manifest 与 patch 字节同样先过签名清单检查）。
//! 上游签名为 ed25519；本模块按本仓可用密码学依赖提供 HMAC-SHA256 与 P-256
//! ECDSA 两种可注入验签器，接口形态一致。

use base64::Engine as _;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::path::Path;

use super::error::DeltaError;

/// 解析后的 `SHA256SUMS`：`(文件名, 小写 hex SHA-256)`。
#[derive(Debug, Clone, Default)]
pub struct Sha256Sums {
    entries: Vec<(String, String)>,
}

impl Sha256Sums {
    /// 解析 `SHA256SUMS` 文本。每行 `<64 hex sha256>  <filename>`；文件名可带
    /// `*` 前缀（上游 `signed.go` 的 `TrimPrefix("*")`）。非法行跳过前先校验哈希形态。
    pub fn parse(text: &str) -> Result<Self, DeltaError> {
        let mut entries = Vec::new();
        for line in text.lines() {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() != 2 {
                continue;
            }
            let hash = fields[0].to_ascii_lowercase();
            if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                continue;
            }
            let name = fields[1].strip_prefix('*').unwrap_or(fields[1]).to_string();
            entries.push((name, hash));
        }
        Ok(Self { entries })
    }

    /// 按文件名查签名清单里的小写 hex SHA-256。
    pub fn lookup(&self, name: &str) -> Option<&str> {
        self.entries.iter().find(|(n, _)| n == name).map(|(_, h)| h.as_str())
    }

    /// 条目数量（诊断用）。
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 清单是否为空。
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 渲染 `SHA256SUMS` 文本：`<hash>  <filename>\n`（与上游 `*` 前缀风格一致，
    /// 渲染侧不加 `*`，解析侧兼容两种）。
    pub fn render(entries: &[(String, String)]) -> String {
        let mut out = String::new();
        for (name, hash) in entries {
            out.push_str(&format!("{hash}  {name}\n"));
        }
        out
    }

    /// 计算某字节的 SHA-256 并追加进条目表（CI 侧用）。
    pub fn push_entry(entries: &mut Vec<(String, String)>, name: String, bytes: &[u8]) {
        let hash = super::codec::sha256_hex(bytes);
        entries.push((name, hash));
    }
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// 验签器 trait：对完整签名消息（版本前缀 + `SHA256SUMS` 字节）做密码学验签。
pub trait ManifestSignatureVerifier: Send + Sync {
    /// 验签通过返回 `Ok(())`；失败返回 `Err(原因)`。
    fn verify(&self, message: &[u8], signature: &[u8]) -> Result<(), String>;
}

/// HMAC-SHA256 验签器（对称密钥；测试 / 自托管更新源可用）。
pub struct HmacSha256Verifier {
    key: Vec<u8>,
}

impl HmacSha256Verifier {
    /// 用原始密钥字节构造；密钥不落盘、不进日志。
    pub fn new(key: Vec<u8>) -> Result<Self, String> {
        if key.is_empty() {
            return Err("HMAC key must not be empty".into());
        }
        Ok(Self { key })
    }
}

impl ManifestSignatureVerifier for HmacSha256Verifier {
    fn verify(&self, message: &[u8], signature: &[u8]) -> Result<(), String> {
        type HmacSha256 = Hmac<Sha256>;
        let mut mac = HmacSha256::new_from_slice(&self.key)
            .map_err(|e| format!("HMAC key invalid: {e}"))?;
        mac.update(message);
        let tag = mac.finalize().into_bytes();
        if !ct_eq(tag.as_slice(), signature) {
            return Err("HMAC signature does not match".into());
        }
        Ok(())
    }
}

/// P-256 ECDSA 验签器（公钥可为 SEC1 PEM / SPKI PEM / 65 字节未压缩点 DER）。
pub struct P256EcdsaVerifier {
    verifying_key: p256::ecdsa::VerifyingKey,
}

impl P256EcdsaVerifier {
    /// 解析公钥：PEM（SEC1 / SPKI）、65 字节未压缩点或 SPKI DER。
    pub fn new(public_key: &[u8]) -> Result<Self, String> {
        let text = String::from_utf8_lossy(public_key);
        let vk = if text.trim_start().starts_with("-----") {
            let body: String = text
                .lines()
                .filter(|l| !l.starts_with("-----"))
                .collect();
            let der = base64::engine::general_purpose::STANDARD
                .decode(body.trim())
                .map_err(|e| format!("P-256 public key base64 invalid: {e}"))?;
            Self::decode_key(&der)?
        } else {
            Self::decode_key(public_key)?
        };
        Ok(Self { verifying_key: vk })
    }

    fn decode_key(der: &[u8]) -> Result<p256::ecdsa::VerifyingKey, String> {
        if der.len() == 65 && der[0] == 0x04 {
            p256::ecdsa::VerifyingKey::from_sec1_bytes(der)
                .map_err(|e| format!("P-256 public key point invalid: {e}"))
        } else {
            p256::pkcs8::DecodePublicKey::from_public_key_der(der)
                .map_err(|e| format!("P-256 public key SPKI invalid: {e}"))
        }
    }
}

impl ManifestSignatureVerifier for P256EcdsaVerifier {
    fn verify(&self, message: &[u8], signature: &[u8]) -> Result<(), String> {
        use p256::ecdsa::signature::Verifier as _;
        let sig = if signature.len() == 64 {
            p256::ecdsa::Signature::from_bytes(signature.into())
                .map_err(|e| format!("P-256 signature raw invalid: {e}"))?
        } else {
            p256::ecdsa::Signature::from_der(signature)
                .map_err(|e| format!("P-256 signature DER invalid: {e}"))?
        };
        self.verifying_key
            .verify(message, &sig)
            .map_err(|e| format!("P-256 signature does not match: {e}"))
    }
}

/// 平台级产物签名检查（macOS codesign / 团队校验）抽象。
///
/// 真机 `codesign --verify --deep --strict` 是外部平台命令；Windows / Linux 二进制
/// 不需要。只有 Tree 补丁（macOS app）需要在解包后注入通过本 trait 的实现。
pub trait PlatformSignatureCheck: Send + Sync {
    /// 校验已解包的 app 目录；通过 `Ok(())`，失败 `Err(原因)`。
    fn check_app(&self, app_dir: &Path) -> Result<(), String>;
}

/// 默认拒绝实现：未注入平台检查器时，Tree 补丁一律拒绝并回退整包（fail-closed）。
pub struct DenyByDefaultPlatformCheck;

impl PlatformSignatureCheck for DenyByDefaultPlatformCheck {
    fn check_app(&self, _app_dir: &Path) -> Result<(), String> {
        Err("platform code-signature check not injected; refusing Tree patch".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_parse_lookup_and_render_round_trip() {
        let h1 = "a".repeat(64);
        let h2 = "b".repeat(64);
        let text = format!("{h1}  app.bin\n{h2}  *patch.zst\n");
        let sums = Sha256Sums::parse(&text).unwrap();
        assert_eq!(sums.len(), 2);
        assert_eq!(sums.lookup("app.bin"), Some(h1.as_str()));
        assert_eq!(sums.lookup("patch.zst"), Some(h2.as_str()));
        let entries: Vec<(String, String)> = sums.entries.clone();
        let rendered = Sha256Sums::render(&entries);
        assert!(rendered.contains(format!("{h1}  app.bin").as_str()));
    }

    #[test]
    fn hmac_verifier_accepts_valid_and_rejects_tampered() {
        use hmac::Mac;
        type HmacSha256 = Hmac<Sha256>;
        let key = b"test-secret-key";
        let message = b"magpie release 2.0\n<sums>";
        let mut mac = HmacSha256::new_from_slice(key).unwrap();
        mac.update(message);
        let tag = mac.finalize().into_bytes();

        let verifier = HmacSha256Verifier::new(key.to_vec()).unwrap();
        assert!(verifier.verify(message, tag.as_slice()).is_ok());

        let mut bad = tag.as_slice().to_vec();
        bad[0] ^= 0xFF;
        assert!(verifier.verify(message, &bad).is_err());
        assert!(HmacSha256Verifier::new(Vec::new()).is_err());
    }

    #[test]
    fn p256_verifier_round_trip_sign_and_reject_wrong_message() {
        use p256::ecdsa::signature::Signer;
        let mut rng = rand_core::OsRng;
        let signing = p256::ecdsa::SigningKey::random(&mut rng);
        let verifying = signing.verifying_key();
        let public = verifying.to_encoded_point(false);
        let verifier = P256EcdsaVerifier::new(public.as_bytes()).unwrap();

        let message = b"magpie release 2.0\n<sums>";
        let signature: p256::ecdsa::Signature = signing.sign(message);
        let raw = signature.to_bytes();
        assert!(verifier.verify(message, raw.as_slice()).is_ok());
        assert!(verifier.verify(b"other message", raw.as_slice()).is_err());
    }
}
