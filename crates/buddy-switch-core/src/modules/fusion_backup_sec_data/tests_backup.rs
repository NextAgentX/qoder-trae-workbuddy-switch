//! COMP-25 加密备份信封测试（上游固定 SHA 语义对拍；离线，无网络）。

use super::*;

#[test]
fn seal_open_roundtrip_plaintext() {
    let plaintext = r#"{"providers":[],"settings":{"theme":"dark"},"note":"备份往返 🔑"}"#.as_bytes();
    let sealed = seal(plaintext, "correct horse battery").expect("密封");
    assert!(is_backup_envelope(&sealed));
    let opened = open(&sealed, "correct horse battery").expect("打开");
    assert_eq!(opened, plaintext);
}

#[test]
fn wrong_password_fails_and_returns_no_plaintext() {
    let sealed = seal(b"secret-payload", "right-password").expect("密封");
    let result = open(&sealed, "wrong-password");
    assert!(matches!(result, Err(BackupError::WrongPassword)));
    assert!(result.is_err());
}

#[test]
fn tampered_tag_byte_is_rejected() {
    let plaintext = b"tamper-me-please";
    let mut sealed = seal(plaintext, "password").expect("密封");
    let last = sealed.len() - 1;
    sealed[last] ^= 0xff;
    assert!(open(&sealed, "password").is_err());
}

#[test]
fn empty_or_whitespace_password_rejected_on_seal() {
    assert!(matches!(seal(b"x", ""), Err(BackupError::EmptyPassword)));
    assert!(matches!(seal(b"x", "   "), Err(BackupError::EmptyPassword)));
}

#[test]
fn envelope_json_carries_upstream_fields() {
    let sealed = seal(b"{}", "pw-123456").expect("密封");
    let env: Envelope = serde_json::from_slice(&sealed).expect("信封 JSON 可读");
    assert_eq!(env.format, FORMAT);
    assert_eq!(env.kdf, KDF);
    assert_eq!(env.iterations, DEFAULT_ITERATIONS);
    assert_eq!(env.salt.len(), SALT_LEN);
    assert_eq!(env.nonce.len(), NONCE_LEN);
    assert!(!env.data.is_empty());
}

#[test]
fn iterations_below_range_rejected() {
    let sealed = seal(b"x", "pw").expect("密封");
    let mut env: Envelope = serde_json::from_slice(&sealed).expect("解析");
    env.iterations = 10_000;
    let bytes = serde_json::to_vec(&env).expect("重编码");
    assert!(matches!(open(&bytes, "pw"), Err(BackupError::WeakKdfParams(_))));
}

#[test]
fn iterations_above_range_rejected() {
    let sealed = seal(b"x", "pw").expect("密封");
    let mut env: Envelope = serde_json::from_slice(&sealed).expect("解析");
    env.iterations = 20_000_000;
    let bytes = serde_json::to_vec(&env).expect("重编码");
    assert!(matches!(open(&bytes, "pw"), Err(BackupError::WeakKdfParams(_))));
}

#[test]
fn short_nonce_rejected() {
    let sealed = seal(b"x", "pw").expect("密封");
    let mut env: Envelope = serde_json::from_slice(&sealed).expect("解析");
    env.nonce = vec![0u8; 8];
    let bytes = serde_json::to_vec(&env).expect("重编码");
    assert!(matches!(open(&bytes, "pw"), Err(BackupError::WeakKdfParams(_))));
}

#[test]
fn short_salt_rejected() {
    let sealed = seal(b"x", "pw").expect("密封");
    let mut env: Envelope = serde_json::from_slice(&sealed).expect("解析");
    env.salt = vec![0u8; 8];
    let bytes = serde_json::to_vec(&env).expect("重编码");
    assert!(matches!(open(&bytes, "pw"), Err(BackupError::WeakKdfParams(_))));
}

#[test]
fn format_mismatch_is_not_backup() {
    let sealed = seal(b"x", "pw").expect("密封");
    let mut env: Envelope = serde_json::from_slice(&sealed).expect("解析");
    env.format = "other-backup".to_string();
    let bytes = serde_json::to_vec(&env).expect("重编码");
    assert!(matches!(open(&bytes, "pw"), Err(BackupError::NotBackup)));
    assert!(!is_backup_envelope(&bytes));
}

#[test]
fn unsupported_version_rejected() {
    let sealed = seal(b"x", "pw").expect("密封");
    let mut env: Envelope = serde_json::from_slice(&sealed).expect("解析");
    env.version = 9;
    let bytes = serde_json::to_vec(&env).expect("重编码");
    assert!(matches!(
        open(&bytes, "pw"),
        Err(BackupError::UnsupportedEnvelope(_))
    ));
}

#[test]
fn unsupported_kdf_rejected() {
    let sealed = seal(b"x", "pw").expect("密封");
    let mut env: Envelope = serde_json::from_slice(&sealed).expect("解析");
    env.kdf = "argon2".to_string();
    let bytes = serde_json::to_vec(&env).expect("重编码");
    assert!(matches!(
        open(&bytes, "pw"),
        Err(BackupError::UnsupportedEnvelope(_))
    ));
}

#[test]
fn malformed_json_rejected() {
    assert!(matches!(
        open(b"{not-json", "pw"),
        Err(BackupError::MalformedEnvelope)
    ));
    assert!(matches!(
        open(&[0u8; 16], "pw"),
        Err(BackupError::MalformedEnvelope)
    ));
}

#[test]
fn bom_is_tolerated_on_open() {
    let plaintext = b"with-bom";
    let sealed = seal(plaintext, "pw-bom").expect("密封");
    let mut with_bom = Vec::with_capacity(sealed.len() + 3);
    with_bom.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    with_bom.extend_from_slice(&sealed);
    let opened = open(&with_bom, "pw-bom").expect("BOM 容忍");
    assert_eq!(opened, plaintext);
}

#[test]
fn aad_binds_envelope_version_field() {
    let sealed = seal(b"aad-binding", "pw-aad").expect("密封");
    let mut env: Envelope = serde_json::from_slice(&sealed).expect("解析");
    env.version = 2; // AAD 含版本号；改动后 GCM 必须失败
    let bytes = serde_json::to_vec(&env).expect("重编码");
    assert!(open(&bytes, "pw-aad").is_err());
}

#[test]
fn derived_key_cache_is_deterministic_and_salt_sensitive() {
    let salt_a = [1u8; SALT_LEN];
    let salt_b = [2u8; SALT_LEN];
    let k1 = derive_cached("pw", DEFAULT_ITERATIONS, &salt_a);
    let k1_again = derive_cached("pw", DEFAULT_ITERATIONS, &salt_a);
    let k2 = derive_cached("pw", DEFAULT_ITERATIONS, &salt_b);
    assert_eq!(k1, k1_again);
    assert_ne!(k1, k2);
}

#[test]
fn clear_key_cache_does_not_break_roundtrip() {
    let plaintext = b"cache-clear";
    let sealed = seal(plaintext, "pw-cache").expect("密封");
    clear_key_cache();
    let opened = open(&sealed, "pw-cache").expect("清缓存后仍可打开");
    assert_eq!(opened, plaintext);
}

#[test]
fn member_path_traversal_rejected() {
    for bad in [
        "../etc/passwd",
        "../../secret",
        "/abs/path",
        "C:\\windows\\system32",
        "dir\\..\\evil",
        "a/../../b",
    ] {
        assert!(
            matches!(check_member_path(bad), Err(BackupError::PathTraversal(_))),
            "应拒绝 {bad}"
        );
    }
}

#[test]
fn member_safe_paths_accepted() {
    for good in ["SKILL.md", "skills/a/README.md", "hooks/post.sh", "plugins/x/manifest.json"] {
        assert!(check_member_path(good).is_ok(), "应放行 {good}");
    }
}

#[test]
fn empty_member_path_rejected() {
    assert!(matches!(
        check_member_path(""),
        Err(BackupError::PathTraversal(_))
    ));
}

#[test]
fn distinct_seals_use_fresh_salt_and_nonce() {
    let a = seal(b"same", "pw-fresh").expect("密封 A");
    let b = seal(b"same", "pw-fresh").expect("密封 B");
    let ea: Envelope = serde_json::from_slice(&a).expect("解析 A");
    let eb: Envelope = serde_json::from_slice(&b).expect("解析 B");
    assert_ne!(ea.salt, eb.salt);
    assert_ne!(ea.nonce, eb.nonce);
}

#[test]
fn constants_match_upstream() {
    assert_eq!(DEFAULT_ITERATIONS, 600_000);
    assert_eq!(MIN_ITERATIONS, 100_000);
    assert_eq!(MAX_ITERATIONS, 10_000_000);
    assert_eq!(NONCE_LEN, 12);
    assert_eq!(MAX_ENVELOPE_VERSION, 3);
}
