//! `app_type` 之外的脱敏内核：MCP `env` 逐项脱敏、SecretSink 引用 URI、provider 行 secret 抽离。
//!
//! 规则：
//! - 敏感键名（不区分大小写含 `key/token/secret/password/passwd/credential/auth`）→
//!   不可逆 SHA-256 短指纹，相同明文每次摘要一致；
//! - 报告/预览/落库 JSON 序列化后不出现任何 secret 原文；
//! - 真实 OS keyring / 静态加密库由宿主注入 `SecretSink` 实现，本模块只证明「明文零落 JSON」。

use super::hash::to_hex_short;
use hmac::{Hmac, Mac};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

type HmacSha256 = Hmac<Sha256>;

/// 判断键名是否敏感（规则与 spec 一致：小写后包含任一敏感词）。
pub fn is_sensitive_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    [
        "key",
        "token",
        "secret",
        "password",
        "passwd",
        "credential",
        "auth",
    ]
    .iter()
    .any(|s| k.contains(s))
}

/// 脱敏摘要：`<redacted:sha256:12hex>`（6 字节 → 12 hex），确定性、不可逆。
pub fn redact_secret(secret: &str) -> String {
    let digest = Sha256::digest(secret.as_bytes());
    format!("<redacted:sha256:{}>", to_hex_short(&digest, 6))
}

/// 保守的高熵字符串判断：长度足够且同时含小写、大写、数字，视为疑似 secret。
fn looks_like_secret_string(v: &str) -> bool {
    if v.len() < 32 {
        return false;
    }
    let has_lower = v.chars().any(|c| c.is_ascii_lowercase());
    let has_upper = v.chars().any(|c| c.is_ascii_uppercase());
    let has_digit = v.chars().any(|c| c.is_ascii_digit());
    has_lower && has_upper && has_digit
}

/// 递归脱敏一个 JSON 值。
fn redact_value(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                if is_sensitive_key(k) {
                    out.insert(k.clone(), Value::String(redact_secret(&serde_json::to_string(v).unwrap_or_default())));
                } else {
                    out.insert(k.clone(), redact_value(v));
                }
            }
            Value::Object(out)
        }
        Value::String(s) => {
            if looks_like_secret_string(s) {
                Value::String(redact_secret(s))
            } else {
                Value::String(s.clone())
            }
        }
        other => other.clone(),
    }
}

/// 解析 MCP 服务器 `env`/配置 JSON 字符串并逐项脱敏，返回脱敏后的 JSON 值。
///
/// 输入可以是 `{"env": {...}}`、直接的 env 对象，或内嵌配置 JSON 字符串；
/// 解析失败时返回 `<redacted:unparseable>` 字符串，绝不回显原文。
pub fn redact_mcp_env_json(raw_json: &str) -> Value {
    let parsed: Value = match serde_json::from_str(raw_json) {
        Ok(v) => v,
    Err(_) => return Value::String("<redacted:unparseable>".to_string()),
    };
    redact_value(&parsed)
}

/// 哪些顶层字段承载嵌入式 JSON（脱敏时先解析再走递归脱敏）。
const EMBEDDED_JSON_FIELDS: &[&str] = &["server_config", "settings_config", "env", "settings"];

/// 生成整条 MCP/provider 行的报告副本：嵌套 JSON 字符串一并解析脱敏，
/// 报告 JSON 内不出现 secret 原文。
pub fn redact_row_for_report(row: &BTreeMap<String, Value>) -> Value {
    let mut out: BTreeMap<String, Value> = BTreeMap::new();
    for (k, v) in row {
        if let Value::String(s) = v {
            if EMBEDDED_JSON_FIELDS.contains(&k.as_str()) {
                if let Ok(parsed) = serde_json::from_str::<Value>(s) {
                    out.insert(k.clone(), redact_value(&parsed));
                    continue;
                }
            }
        }
        out.insert(k.clone(), v.clone());
    }
    redact_value(&Value::Object({
        let mut m = serde_json::Map::new();
        for (k, v) in &out {
            m.insert(k.clone(), v.clone());
        }
        m
    }))
}

/// Secret 落库抽象：把明文秘密存进宿主安全存储，返回引用 URI。
pub trait SecretSink {
    /// 存入秘密，返回可落库的引用字符串（如 `encrypted://...` / `keyring://...`）。
    fn put_secret(&mut self, reference_key: &str, secret: &str) -> Result<String, String>;
}

/// 内存模拟加密库（测试替身）：nonce + XOR-SHA256 流密码 + HMAC-SHA256 标签。
///
/// 注意：这是 vm 测试用替身，不提供真实密码学强度；主仓接线应换成真实
/// `crypto_at_rest` 或 OS keyring。blob 中不含明文，仅存密文与校验标签。
#[derive(Debug, Default, Clone)]
pub struct MockEncryptedSecretStore {
    blobs: BTreeMap<String, SecretBlob>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct SecretBlob {
    cipher: Vec<u8>,
    tag: String,
}

impl MockEncryptedSecretStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn stream(key: &[u8], counter: u64) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(key);
        hasher.update(counter.to_le_bytes());
        let digest = hasher.finalize();
        let mut out = [0u8; 32];
        out.copy_from_slice(&digest[..32]);
        out
    }

    fn seal(key: &[u8], plain: &str) -> SecretBlob {
        let mut cipher = plain.as_bytes().to_vec();
        let mut counter = 0u64;
        for chunk in cipher.chunks_mut(32) {
            let stream = Self::stream(key, counter);
            for (c, s) in chunk.iter_mut().zip(stream.iter()) {
                *c ^= *s;
            }
            counter += 1;
        }
        let mut mac = HmacSha256::new_from_slice(key).expect("hmac key");
        mac.update(&cipher);
        let tag = to_hex_short(&mac.finalize().into_bytes(), 8);
        SecretBlob { cipher, tag }
    }

    fn open(&self, reference_key: &str) -> Option<String> {
        let blob = self.blobs.get(reference_key)?;
        let key = reference_key.as_bytes();
        let mut mac = HmacSha256::new_from_slice(key).expect("hmac key");
        mac.update(&blob.cipher);
        let expected = to_hex_short(&mac.finalize().into_bytes(), 8);
        if expected != blob.tag {
            return None;
        }
        let mut plain = blob.cipher.clone();
        let mut counter = 0u64;
        for chunk in plain.chunks_mut(32) {
            let stream = Self::stream(key, counter);
            for (p, s) in chunk.iter_mut().zip(stream.iter()) {
                *p ^= *s;
            }
            counter += 1;
        }
        String::from_utf8(plain).ok()
    }

    /// 测试辅助：按引用键取回明文（经 HMAC 校验通过才返回）。
    pub fn peek_plaintext(&self, reference_key: &str) -> Option<String> {
        self.open(reference_key)
    }

    /// 测试辅助：密文存储中是否包含任一给定明文（逐 blob 解码比对）。
    pub fn contains_plaintext(&self, secret: &str) -> bool {
        self.blobs
            .keys()
            .filter_map(|k| self.open(k))
            .any(|p| p == secret)
    }
}

impl SecretSink for MockEncryptedSecretStore {
    fn put_secret(&mut self, reference_key: &str, secret: &str) -> Result<String, String> {
        let blob = Self::seal(reference_key.as_bytes(), secret);
        self.blobs.insert(reference_key.to_string(), blob);
        Ok(format!("encrypted://mock-secret/{reference_key}"))
    }
}

/// provider 行里需要抽离的秘密字段名（按上游 settings_config 常见键名）。
const SECRET_FIELDS: &[&str] = &[
    "apiKey",
    "api_key",
    "key",
    "token",
    "refreshToken",
    "refresh_token",
    "accessToken",
    "access_token",
    "clientSecret",
    "client_secret",
    "oauthToken",
    "oauth_token",
    "secret",
];

fn provider_id(row: &BTreeMap<String, Value>) -> &str {
    row.get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("_")
}

/// 计算某字段在引用 URI 中使用的引用键（确定性，与秘密内容无关）。
fn reference_key(row_id: &str, field: &str) -> String {
    format!("providers.{row_id}.{field}")
}

fn reference_uri(reference_key: &str) -> String {
    format!("encrypted://mock-secret/{reference_key}")
}

/// 纯函数：把 provider 行的秘密字段替换为 would-be 引用 URI，得到「引用视图」。
///
/// 不触碰 SecretSink；用于迁移两侧 hash 比较时统一口径（明文 vs 明文、
/// 引用 vs 引用）。返回新的行映射。
pub fn normalized_reference_view(row: &BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    let mut out = row.clone();
    let Some(config_val) = row.get("settings_config").cloned() else {
        return out;
    };
    let config_str = match config_val {
        Value::String(s) => s,
        other => serde_json::to_string(&other).unwrap_or_default(),
    };
    let mut config: serde_json::Map<String, Value> =
        serde_json::from_str(&config_str).unwrap_or_else(|_| serde_json::Map::new());
    for field in SECRET_FIELDS {
        if config.contains_key(*field) {
            let uri = reference_uri(&reference_key(provider_id(row), field));
            config.insert((*field).to_string(), Value::String(uri));
        }
    }
    let new_config = serde_json::to_string(&Value::Object(config)).unwrap_or_default();
    out.insert("settings_config".to_string(), Value::String(new_config));
    out
}

/// 从 provider 行的 `settings_config` JSON 中抽离秘密到 `sink`，目标行只留引用 URI。
///
/// 返回 `(target_row, extracted_plaintexts)`：`extracted_plaintexts` 仅用于测试断言，
/// 绝不可进入报告或落库 JSON。
pub fn extract_provider_secrets(
    mut row: BTreeMap<String, Value>,
    sink: &mut dyn SecretSink,
) -> Result<(BTreeMap<String, Value>, Vec<String>), String> {
    let mut extracted: Vec<String> = Vec::new();
    let Some(config_val) = row.get("settings_config").cloned() else {
        return Ok((row, extracted));
    };
    let config_str = match config_val {
        Value::String(s) => s,
        other => serde_json::to_string(&other).map_err(|e| e.to_string())?,
    };
    let mut config: serde_json::Map<String, Value> =
        serde_json::from_str(&config_str).unwrap_or_else(|_| serde_json::Map::new());

    for field in SECRET_FIELDS {
        let Some(value) = config.get(*field).cloned() else { continue };
        let plain = match value {
            Value::String(s) if !s.is_empty() => s,
            Value::Null => continue,
            other => serde_json::to_string(&other).map_err(|e| e.to_string())?,
        };
        if plain.is_empty() {
            continue;
        }
        let rkey = reference_key(provider_id(&row), field);
        let reference = sink.put_secret(&rkey, &plain)?;
        config.insert((*field).to_string(), Value::String(reference));
        extracted.push(plain);
    }

    let new_config = serde_json::to_string(&Value::Object(config)).map_err(|e| e.to_string())?;
    row.insert("settings_config".to_string(), Value::String(new_config));
    Ok((row, extracted))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensitive_key_detection_case_insensitive() {
        assert!(is_sensitive_key("API_KEY"));
        assert!(is_sensitive_key("refresh_token"));
        assert!(is_sensitive_key("ClientSecret"));
        assert!(is_sensitive_key("authHeader"));
        assert!(!is_sensitive_key("NODE_ENV"));
        assert!(!is_sensitive_key("model"));
    }

    #[test]
    fn redaction_is_deterministic() {
        let a = redact_secret("sk-abcdef123456ABCDEF");
        let b = redact_secret("sk-abcdef123456ABCDEF");
        assert_eq!(a, b);
        assert_ne!(a, redact_secret("sk-other-secret-value-9999"));
        assert!(!a.contains("sk-abcdef123456ABCDEF"));
    }

    #[test]
    fn env_redaction_keeps_plain_vars_redacts_secrets() {
        let raw = r#"{"env":{"NODE_ENV":"production","PATH":"/usr/bin","API_KEY":"sk-live-9f8e7d6c5b4a3210FEDCBA","refreshToken":"tok-abc123XYZ"}} "#;
        let v = redact_mcp_env_json(raw);
        let obj = v.as_object().unwrap();
        let env = obj.get("env").unwrap().as_object().unwrap();
        assert_eq!(env.get("NODE_ENV").unwrap().as_str(), Some("production"));
        assert_eq!(env.get("PATH").unwrap().as_str(), Some("/usr/bin"));
        assert!(env.get("API_KEY").unwrap().as_str().unwrap().starts_with("<redacted:sha256:"));
        assert!(env.get("refreshToken").unwrap().as_str().unwrap().starts_with("<redacted:sha256:"));
        let dumped = serde_json::to_string(&v).unwrap();
        assert!(!dumped.contains("sk-live-9f8e7d6c5b4a3210FEDCBA"));
        assert!(!dumped.contains("tok-abc123XYZ"));
    }

    #[test]
    fn report_row_drops_embedded_json_secrets() {
        let mut row: BTreeMap<String, Value> = BTreeMap::new();
        row.insert("id".to_string(), Value::String("p1".to_string()));
        row.insert(
            "settings_config".to_string(),
            Value::String(r#"{"apiKey":"sk-embedded-secret-ABCDEF1234567890","model":"gpt-x"}"#.to_string()),
        );
        let report = redact_row_for_report(&row);
        let dumped = serde_json::to_string(&report).unwrap();
        assert!(!dumped.contains("sk-embedded-secret-ABCDEF1234567890"));
        assert!(dumped.contains("gpt-x"));
    }

    #[test]
    fn mock_store_roundtrip_and_no_plaintext_in_blob() {
        let mut store = MockEncryptedSecretStore::new();
        let ref_uri = store.put_secret("providers.p1.apiKey", "sk-topsecret-ABCDEF1234567890").unwrap();
        assert!(ref_uri.starts_with("encrypted://mock-secret/"));
        assert_eq!(store.peek_plaintext("providers.p1.apiKey").as_deref(), Some("sk-topsecret-ABCDEF1234567890"));
        assert!(!store.contains_plaintext("sk-topsecret-ABCDEF1234567890-other"));
        // 密文 blob 序列化后不含明文。
        let blob_json = serde_json::to_string(store.blobs.values().next().unwrap()).unwrap();
        assert!(!blob_json.contains("sk-topsecret"));
    }

    #[test]
    fn provider_extraction_leaves_only_reference_in_row() {
        let mut row: BTreeMap<String, Value> = BTreeMap::new();
        row.insert("id".to_string(), Value::String("p1".to_string()));
        row.insert("name".to_string(), Value::String("P".to_string()));
        row.insert(
            "settings_config".to_string(),
            Value::String(r#"{"apiKey":"sk-real-KEY-ABCDEF123456","model":"sonnet","refreshToken":"rt-REAL-ABCDEF1234567890"}"#.to_string()),
        );
        let mut sink = MockEncryptedSecretStore::new();
        let (target, extracted) = extract_provider_secrets(row, &mut sink).unwrap();
        assert_eq!(extracted.len(), 2);
        let dumped = serde_json::to_string(&target).unwrap();
        assert!(!dumped.contains("sk-real-KEY-ABCDEF123456"));
        assert!(!dumped.contains("rt-REAL-ABCDEF1234567890"));
        assert!(dumped.contains("encrypted://mock-secret/"));
        assert!(dumped.contains("sonnet"));
    }

    #[test]
    fn nested_object_secrets_are_redacted_recursively() {
        let raw = r#"{"outer":{"nested":{"clientSecret":"sk-nested-ABCDEF1234567890"},"safe":"ok"}}"#;
        let v = redact_mcp_env_json(raw);
        let dumped = serde_json::to_string(&v).unwrap();
        assert!(!dumped.contains("sk-nested-ABCDEF1234567890"));
        assert!(dumped.contains("ok"));
        assert!(dumped.contains("<redacted:sha256:"));
    }

    #[test]
    fn high_entropy_plain_string_is_redacted() {
        let raw = r#"{"note":"ABCDefgh1234567890XYZAbcdefghijKLMnop"}"#;
        let v = redact_mcp_env_json(raw);
        let dumped = serde_json::to_string(&v).unwrap();
        assert!(dumped.contains("<redacted:sha256:"));
        assert!(!dumped.contains("ABCDefgh1234567890XYZAbcdefghij"));
    }

    #[test]
    fn unparseable_json_marker_contains_no_echo() {
        let v = redact_mcp_env_json("{not json");
        assert_eq!(v, Value::String("<redacted:unparseable>".to_string()));
    }

    #[test]
    fn tampered_secret_blob_does_not_open() {
        let mut store = MockEncryptedSecretStore::new();
        store.put_secret("k", "plain-secret-ABCDEF1234567890").unwrap();
        let blob = store.blobs.get_mut("k").unwrap();
        blob.cipher[0] ^= 0xFF;
        assert!(store.peek_plaintext("k").is_none());
    }

    #[test]
    fn redact_row_for_report_drops_all_sensitive_keys() {
        let mut row: BTreeMap<String, Value> = BTreeMap::new();
        row.insert("id".into(), Value::String("p9".into()));
        row.insert("env".into(), Value::String(r#"{"PASSWORD":"p-wrd-ABCDEF1234567890","region":"us-east"}"#.to_string()));
        let report = redact_row_for_report(&row);
        let dumped = serde_json::to_string(&report).unwrap();
        assert!(!dumped.contains("p-wrd-ABCDEF1234567890"));
        assert!(dumped.contains("us-east"));
    }
}
