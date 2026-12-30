//! 存储抽象 trait 与内存 Mock 远端。
//!
//! trait 隔离真实后端（HTTP / SDK）与内核逻辑；`InMemoryRemoteStore` 在内存中
//! 真实执行版本检查：条件不符返回 `PreconditionFailed`（对齐上游 412/409 绝不盲覆盖，
//! 见 dav.go 行 681-682、s3.go 行 291-292、azblob.go 行 437-439、github.go 行 771-772）。
//! 测试不发任何外网请求。

use std::collections::BTreeMap;

use super::digest::sha256_hex;
use super::types::{PutCondition, RemoteError, VersionTag};

/// 远端对象：字节 + 版本令牌 + 摘要 / 长度（供写入后完整性复核）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteObject {
    pub key: String,
    pub bytes: Vec<u8>,
    pub version: VersionTag,
    pub digest: String,
    pub size: u64,
}

/// 远端存储抽象：读、条件写、条件删、列举。
pub trait RemoteStore {
    /// 读取对象；不存在返回 `Ok(None)`。
    fn get(&self, key: &str) -> Result<Option<RemoteObject>, RemoteError>;

    /// 条件写入；成功返回新版本令牌。
    fn put_conditional(
        &mut self,
        key: &str,
        bytes: &[u8],
        cond: PutCondition,
    ) -> Result<VersionTag, RemoteError>;

    /// 条件删除；不存在视为成功（幂等）。
    fn delete_conditional(&mut self, key: &str, cond: PutCondition) -> Result<(), RemoteError>;

    /// 列举前缀下全部对象。
    fn list(&self, prefix: &str) -> Result<Vec<RemoteObject>, RemoteError>;
}

/// 把 HTTP 状态码映射为内核错误语义（404 → NotFound；409/412 → PreconditionFailed）。
pub fn status_to_error(status: u16) -> RemoteError {
    match status {
        404 => RemoteError::NotFound,
        409 | 412 => RemoteError::PreconditionFailed,
        other => RemoteError::Other(format!("HTTP {other}")),
    }
}

#[derive(Debug, Clone)]
struct MemObject {
    bytes: Vec<u8>,
    version: String,
}

/// 内存 Mock 远端：版本号随每次成功写递增，条件写真实校验。
#[derive(Debug, Clone)]
pub struct InMemoryRemoteStore {
    objects: BTreeMap<String, MemObject>,
    counter: u64,
    /// 被武装为“半截写”的键：写入时只保留前 `half_len` 字节（模拟断流截断）。
    half_put: BTreeMap<String, usize>,
    /// 最近一次成功写入的键（供测试断言）。
    last_put: Option<String>,
    /// 被条件拒绝的写入次数（供测试断言）。
    refused: u32,
    /// 故障注入：下一次条件写直接返回 PreconditionFailed（模拟并发 412）。
    force_next_precondition: bool,
}

impl Default for InMemoryRemoteStore {
    fn default() -> Self {
        Self::new()
    }
}

impl InMemoryRemoteStore {
    pub fn new() -> Self {
        Self {
            objects: BTreeMap::new(),
            counter: 0,
            half_put: BTreeMap::new(),
            last_put: None,
            refused: 0,
            force_next_precondition: false,
        }
    }

    /// 故障注入：下一次条件写返回 412（模拟读取后被并发设备更新）。
    pub fn arm_next_precondition(&mut self) {
        self.force_next_precondition = true;
    }

    /// 武装半截写：该键下一次 PUT 只保留前 `keep` 字节（模拟上传中途断流）。
    pub fn arm_half_put(&mut self, key: &str, keep: usize) {
        self.half_put.insert(key.to_string(), keep);
    }

    /// 解除半截写武装。
    pub fn disarm_half_put(&mut self, key: &str) {
        self.half_put.remove(key);
    }

    pub fn refused_count(&self) -> u32 {
        self.refused
    }

    pub fn last_put(&self) -> Option<&str> {
        self.last_put.as_deref()
    }

    fn check(&self, key: &str, cond: &PutCondition) -> Result<Option<&MemObject>, RemoteError> {
        let existing = self.objects.get(key);
        match cond {
            PutCondition::CreateOnly => {
                if existing.is_some() {
                    return Err(RemoteError::PreconditionFailed);
                }
                Ok(None)
            }
            PutCondition::IfVersionMatch(v) => match existing {
                None => Err(RemoteError::NotFound),
                Some(o) if &o.version != v => Err(RemoteError::PreconditionFailed),
                Some(o) => Ok(Some(o)),
            },
            PutCondition::Unconditional => Ok(existing),
        }
    }
}

impl RemoteStore for InMemoryRemoteStore {
    fn get(&self, key: &str) -> Result<Option<RemoteObject>, RemoteError> {
        Ok(self.objects.get(key).map(|o| RemoteObject {
            key: key.to_string(),
            bytes: o.bytes.clone(),
            version: VersionTag::new(o.version.clone()),
            digest: sha256_hex(&o.bytes),
            size: o.bytes.len() as u64,
        }))
    }

    fn put_conditional(
        &mut self,
        key: &str,
        bytes: &[u8],
        cond: PutCondition,
    ) -> Result<VersionTag, RemoteError> {
        if self.force_next_precondition {
            self.force_next_precondition = false;
            self.refused += 1;
            return Err(RemoteError::PreconditionFailed);
        }
        self.check(key, &cond)?;
        let stored: Vec<u8> = match self.half_put.get(key) {
            Some(&keep) => bytes[..keep.min(bytes.len())].to_vec(),
            None => bytes.to_vec(),
        };
        self.counter += 1;
        let version = format!("\"{}\"", self.counter);
        self.objects.insert(
            key.to_string(),
            MemObject {
                bytes: stored,
                version: version.clone(),
            },
        );
        self.half_put.remove(key);
        self.last_put = Some(key.to_string());
        Ok(VersionTag::new(version))
    }

    fn delete_conditional(&mut self, key: &str, cond: PutCondition) -> Result<(), RemoteError> {
        match self.check(key, &cond)? {
            Some(_) => {
                self.objects.remove(key);
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn list(&self, prefix: &str) -> Result<Vec<RemoteObject>, RemoteError> {
        Ok(self
            .objects
            .iter()
            .filter(|(k, _)| k.starts_with(prefix))
            .map(|(k, o)| RemoteObject {
                key: k.clone(),
                bytes: o.bytes.clone(),
                version: VersionTag::new(o.version.clone()),
                digest: sha256_hex(&o.bytes),
                size: o.bytes.len() as u64,
            })
            .collect())
    }
}

/// 记录一次被拒的条件写（供引擎 / 测试统计）。
impl InMemoryRemoteStore {
    pub fn note_refused(&mut self) {
        self.refused += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_only_rejects_existing() {
        let mut store = InMemoryRemoteStore::new();
        store
            .put_conditional("a", b"one", PutCondition::CreateOnly)
            .unwrap();
        let err = store
            .put_conditional("a", b"two", PutCondition::CreateOnly)
            .unwrap_err();
        assert_eq!(err, RemoteError::PreconditionFailed);
    }

    #[test]
    fn if_version_match_rejects_stale_tag() {
        let mut store = InMemoryRemoteStore::new();
        let v = store
            .put_conditional("a", b"one", PutCondition::CreateOnly)
            .unwrap();
        // 同标签可以写成功
        store
            .put_conditional("a", b"two", PutCondition::IfVersionMatch(v.tag.clone()))
            .unwrap();
        let v2 = store
            .put_conditional("a", b"two", PutCondition::Unconditional)
            .unwrap();
        // 旧标签再写 → 412
        let stale = store
            .put_conditional("a", b"three", PutCondition::IfVersionMatch(v.tag))
            .unwrap_err();
        assert_eq!(stale, RemoteError::PreconditionFailed);
        // 新标签可以写
        let ok = store
            .put_conditional("a", b"four", PutCondition::IfVersionMatch(v2.tag.clone()))
            .unwrap();
        assert_ne!(ok.tag, v2.tag);
    }

    #[test]
    fn if_version_match_missing_is_not_found() {
        let mut store = InMemoryRemoteStore::new();
        let err = store
            .put_conditional("nope", b"x", PutCondition::IfVersionMatch("\"1\"".into()))
            .unwrap_err();
        assert_eq!(err, RemoteError::NotFound);
    }

    #[test]
    fn unconditional_overwrites() {
        let mut store = InMemoryRemoteStore::new();
        store
            .put_conditional("a", b"one", PutCondition::CreateOnly)
            .unwrap();
        store
            .put_conditional("a", b"two", PutCondition::Unconditional)
            .unwrap();
        let got = store.get("a").unwrap().unwrap();
        assert_eq!(got.bytes, b"two");
    }

    #[test]
    fn delete_conditional_enforces_version() {
        let mut store = InMemoryRemoteStore::new();
        let v = store
            .put_conditional("a", b"one", PutCondition::CreateOnly)
            .unwrap();
        let err = store
            .delete_conditional("a", PutCondition::IfVersionMatch("\"99\"".into()))
            .unwrap_err();
        assert_eq!(err, RemoteError::PreconditionFailed);
        store
            .delete_conditional("a", PutCondition::IfVersionMatch(v.tag))
            .unwrap();
        assert!(store.get("a").unwrap().is_none());
    }

    #[test]
    fn list_prefix_filters() {
        let mut store = InMemoryRemoteStore::new();
        store
            .put_conditional("magpie/a", b"1", PutCondition::CreateOnly)
            .unwrap();
        store
            .put_conditional("magpie/b", b"2", PutCondition::CreateOnly)
            .unwrap();
        store
            .put_conditional("other/c", b"3", PutCondition::CreateOnly)
            .unwrap();
        let all = store.list("magpie/").unwrap();
        assert_eq!(all.len(), 2);
    }

    #[test]
    fn half_put_stores_partial_bytes() {
        let mut store = InMemoryRemoteStore::new();
        store.arm_half_put("a", 3);
        store
            .put_conditional("a", b"0123456789", PutCondition::CreateOnly)
            .unwrap();
        let got = store.get("a").unwrap().unwrap();
        assert_eq!(got.bytes, b"012");
        assert_eq!(got.size, 3);
    }

    #[test]
    fn status_mapping() {
        assert_eq!(status_to_error(404), RemoteError::NotFound);
        assert_eq!(status_to_error(409), RemoteError::PreconditionFailed);
        assert_eq!(status_to_error(412), RemoteError::PreconditionFailed);
        assert!(matches!(status_to_error(500), RemoteError::Other(_)));
    }

    #[test]
    fn get_reports_digest_and_size() {
        let mut store = InMemoryRemoteStore::new();
        let body = b"hello remote";
        store
            .put_conditional("k", body, PutCondition::CreateOnly)
            .unwrap();
        let o = store.get("k").unwrap().unwrap();
        assert_eq!(o.size, body.len() as u64);
        assert_eq!(o.digest, sha256_hex(body));
    }

    #[test]
    fn delete_missing_object_is_idempotent() {
        let mut store = InMemoryRemoteStore::new();
        assert!(store
            .delete_conditional("ghost", PutCondition::Unconditional)
            .is_ok());
    }

    #[test]
    fn force_next_precondition_fires_once_and_counts() {
        let mut store = InMemoryRemoteStore::new();
        store.arm_next_precondition();
        let err = store
            .put_conditional("a", b"x", PutCondition::CreateOnly)
            .unwrap_err();
        assert_eq!(err, RemoteError::PreconditionFailed);
        assert_eq!(store.refused_count(), 1);
        // 武装只生效一次：第二次写不再被拒
        store
            .put_conditional("a", b"x", PutCondition::CreateOnly)
            .unwrap();
        assert_eq!(store.refused_count(), 1);
    }

    #[test]
    fn create_only_delete_on_existing_is_rejected() {
        let mut store = InMemoryRemoteStore::new();
        store
            .put_conditional("a", b"one", PutCondition::CreateOnly)
            .unwrap();
        let err = store
            .delete_conditional("a", PutCondition::CreateOnly)
            .unwrap_err();
        assert_eq!(err, RemoteError::PreconditionFailed);
    }
}
