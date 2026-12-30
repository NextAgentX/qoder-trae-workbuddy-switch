//! 行规范化哈希与自写 hex 编码（白名单禁用 `hex` crate）。

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// 把行值映射按键名稳定排序后序列化为规范字符串（BTreeMap 天然有序）。
pub fn canonical_row(row: &BTreeMap<String, Value>) -> String {
    let ordered: BTreeMap<&String, &Value> = row.iter().collect();
    serde_json::to_string(&ordered).unwrap_or_default()
}

/// 计算整行 SHA-256，返回 64 位小写 hex。
pub fn row_hash(row: &BTreeMap<String, Value>) -> String {
    let mut hasher = Sha256::new();
    hasher.update(canonical_row(row).as_bytes());
    to_hex(&hasher.finalize())
}

/// 字节数组转小写 hex（替代 `hex` crate）。
pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

/// 取前 `len` 字节的 hex（用于脱敏短指纹）。
pub fn to_hex_short(bytes: &[u8], len: usize) -> String {
    let end = len.min(bytes.len());
    to_hex(&bytes[..end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn row(a: &[(&str, Value)]) -> BTreeMap<String, Value> {
        a.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
    }

    #[test]
    fn row_hash_is_deterministic_and_order_independent() {
        let r1 = row(&[("b", Value::from(2)), ("a", Value::from(1))]);
        let r2 = row(&[("a", Value::from(1)), ("b", Value::from(2))]);
        assert_eq!(row_hash(&r1), row_hash(&r2));
    }

    #[test]
    fn row_hash_changes_with_value() {
        let r1 = row(&[("a", Value::from(1))]);
        let r2 = row(&[("a", Value::from(2))]);
        assert_ne!(row_hash(&r1), row_hash(&r2));
    }

    #[test]
    fn hash_is_64_lower_hex() {
        let h = row_hash(&row(&[("x", Value::String("v".to_string()))]));
        assert_eq!(h.len(), 64);
        assert!(h.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)));
    }

    #[test]
    fn pk_key_is_stable() {
        let r = row(&[("id", Value::from("p1")), ("app_type", Value::from("claude"))]);
        assert_eq!(pk_key(&["id", "app_type"], &r), r#"["p1","claude"]"#);
        assert_eq!(pk_key(&["id", "app_type"], &r), pk_key(&["id", "app_type"], &r));
    }

    #[test]
    fn short_hex_is_12_chars() {
        let bytes = [0u8; 32];
        assert_eq!(to_hex_short(&bytes, 6).len(), 12);
    }
}

/// 按表主键列从行值构造稳定主键键（规范 JSON 数组，列顺序与 DDL 一致）。
pub fn pk_key(primary_key: &[&str], row: &BTreeMap<String, Value>) -> String {
    let parts: Vec<Value> = primary_key
        .iter()
        .map(|k| row.get(*k).cloned().unwrap_or(Value::Null))
        .collect();
    serde_json::to_string(&parts).unwrap_or_default()
}
