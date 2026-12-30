//! LAN 密码入网关（`/v1/magpie/join`）：常数时间口令哈希 + 失败限流锁定（COMP-18 / COMP-20 周边安全）。
//!
//! - 自实现 HMAC-SHA256（RFC 2104，`sha2` 提供 SHA-256 压缩函数）与 PBKDF2-HMAC-SHA256
//!   （RFC 2898，经 RFC 标准测试向量与 Python `hashlib.pbkdf2_hmac` 向量校验）；
//!   说明：gateway crate 未直接声明 `hmac`/`pbkdf2` 依赖且任务禁止改 `Cargo.toml`，
//!   因此用 `sha2` 直接构造，密码学校验向量见测试模块。
//! - 口令盐值 16 随机字节（UUIDv4 OS CSPRNG），生产默认迭代 `DEFAULT_JOIN_ITERATIONS = 100_000`
//!   （最少 1_000 防误配弱 KDF），验证结果用 32 字节常数时间比较；
//! - 长口令 DoS 防护：超过 `MAX_JOIN_PASSWORD_BYTES = 1024`（上游 `access/join.go` 上限）直接返回 false，
//!   不做 PBKDF2 迭代；空口令直接 false。
//! - 限流锁定：
//!   - 单 IP 在窗口 `per_ip_window_secs`（默认 5min）内失败 `per_ip_max_failures`（默认 5）次 →
//!     锁定 `per_ip_lock_secs`（默认 15min），连续再锁指数退避至 `per_ip_lock_max_secs`（默认 2h）；
//!     **锁定期间即使口令正确也在 `begin_attempt` 阶段直接拒绝（429）**，`record_success` 也不解锁；
//!   - 成功验证清零该 IP 失败计数；
//!   - 全局每分钟尝试数 ≤ `global_max_attempts`（默认 30）次，超限返回 429 `join_rate_limited`；
//!   - 所有时间判断读取注入的 `Arc<dyn Fn() -> i64 + Send + Sync>` 时钟闭包，测试可虚拟推进时钟；
//!   - IP 键统一归一化（剥离端口、规范 IPv6 表示），防止换源端口绕过限流。

use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::str::FromStr;
use std::sync::{Arc, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::child_keys::constant_time_eq_bytes;
use super::policy_guard::PortalError;

pub const MIN_JOIN_PASSWORD_CHARS: usize = 8;
/// 上游 `access/join.go`：口令超过 1024 字节一律判错（DoS 防护）。
pub const MAX_JOIN_PASSWORD_BYTES: usize = 1024;
pub const DEFAULT_JOIN_ITERATIONS: u32 = 100_000;
pub const MIN_JOIN_ITERATIONS: u32 = 1_000;
pub const MAX_JOIN_ITERATIONS: u32 = 10_000_000;
pub const JOIN_SALT_BYTES: usize = 16;
const SHA256_BLOCK_BYTES: usize = 64;
const SHA256_OUT_BYTES: usize = 32;

/// 纯 Rust 构造 HMAC-SHA256（RFC 2104，块长 64 字节，输出 32 字节）。
pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut key_block = [0u8; SHA256_BLOCK_BYTES];
    if key.len() > SHA256_BLOCK_BYTES {
        let digest = Sha256::digest(key);
        key_block[..SHA256_OUT_BYTES].copy_from_slice(&digest);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; SHA256_BLOCK_BYTES];
    let mut opad = [0x5cu8; SHA256_BLOCK_BYTES];
    for i in 0..SHA256_BLOCK_BYTES {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(&ipad);
    inner.update(data);
    let inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(&opad);
    outer.update(inner_digest);
    let out = outer.finalize();

    let mut result = [0u8; 32];
    result.copy_from_slice(&out);
    result
}

/// PBKDF2-HMAC-SHA256（RFC 2898）。`out` 支持任意长度（非 32 倍数时截取末块前若干字节）。
pub fn pbkdf2_hmac_sha256(
    password: &[u8],
    salt: &[u8],
    iterations: u32,
    out: &mut [u8],
) -> Result<(), PortalError> {
    if iterations == 0 || out.is_empty() || out.len() > 4096 {
        return Err(PortalError::bad_request(
            "pbkdf2_invalid_params",
            "PBKDF2 参数非法（iterations 须 >=1，输出长度 1..=4096）",
        ));
    }
    let nblocks = out.len().div_ceil(SHA256_OUT_BYTES);
    let mut written = 0usize;
    for block_idx in 1..=(nblocks as u32) {
        let mut salt_block = Vec::with_capacity(salt.len() + 4);
        salt_block.extend_from_slice(salt);
        salt_block.extend_from_slice(&block_idx.to_be_bytes());
        let mut u = hmac_sha256(password, &salt_block);
        let mut t = u;
        for _ in 1..iterations {
            u = hmac_sha256(password, &u);
            for j in 0..SHA256_OUT_BYTES {
                t[j] ^= u[j];
            }
        }
        let take = (out.len() - written).min(SHA256_OUT_BYTES);
        out[written..written + take].copy_from_slice(&t[..take]);
        written += take;
    }
    Ok(())
}

/// 口令哈希配置结构（可序列化存配置；只含盐、迭代次数与哈希，不含口令本身）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinPasswordVerifier {
    pub salt_hex: String,
    pub iterations: u32,
    pub hash_hex: String,
}

impl JoinPasswordVerifier {
    /// 创建口令校验器：口令 ≥ `MIN_JOIN_PASSWORD_CHARS`（按 Unicode 字符数，对齐上游 rune 计数）且
    /// ≤ `MAX_JOIN_PASSWORD_BYTES`；迭代次数限制在 `[MIN_JOIN_ITERATIONS, MAX_JOIN_ITERATIONS]`。
    pub fn new(password: &str, iterations: u32) -> Result<Self, PortalError> {
        validate_join_password_strength(password)?;
        if iterations < MIN_JOIN_ITERATIONS || iterations > MAX_JOIN_ITERATIONS {
            return Err(PortalError::bad_request(
                "join_iterations_invalid",
                format!("PBKDF2 迭代次数须在 {MIN_JOIN_ITERATIONS}..={MAX_JOIN_ITERATIONS} 之间"),
            ));
        }
        // 16 随机字节（UUIDv4 提供 16 字节 CSPRNG 随机量）。
        let salt: [u8; 16] = *Uuid::new_v4().as_bytes();
        let mut hash = [0u8; SHA256_OUT_BYTES];
        pbkdf2_hmac_sha256(password.as_bytes(), &salt, iterations, &mut hash)?;
        Ok(Self {
            salt_hex: to_hex(&salt),
            iterations,
            hash_hex: to_hex(&hash),
        })
    }

    /// 使用 `DEFAULT_JOIN_ITERATIONS`（100_000）构造。
    pub fn with_default_iterations(password: &str) -> Result<Self, PortalError> {
        Self::new(password, DEFAULT_JOIN_ITERATIONS)
    }

    /// 常数时间校验口令：超长（>1024 字节）或空口令立即返回 false（不执行 PBKDF2 防 DoS）；
    /// 存储字段损坏或哈希长度不符也安全返回 false。
    pub fn verify(&self, password: &str) -> bool {
        if password.is_empty() || password.len() > MAX_JOIN_PASSWORD_BYTES {
            return false;
        }
        if self.iterations == 0 || self.iterations > MAX_JOIN_ITERATIONS {
            return false;
        }
        let Some(salt) = from_hex(&self.salt_hex) else {
            return false;
        };
        let Some(expected) = from_hex(&self.hash_hex) else {
            return false;
        };
        if salt.is_empty() || salt.len() > 64 || expected.len() != SHA256_OUT_BYTES {
            return false;
        }
        let mut computed = [0u8; SHA256_OUT_BYTES];
        if pbkdf2_hmac_sha256(password.as_bytes(), &salt, self.iterations, &mut computed).is_err() {
            return false;
        }
        constant_time_eq_bytes(&computed, &expected)
    }
}

fn validate_join_password_strength(password: &str) -> Result<(), PortalError> {
    if password.chars().count() < MIN_JOIN_PASSWORD_CHARS {
        return Err(PortalError::bad_request(
            "join_password_weak",
            format!("join 口令至少需要 {MIN_JOIN_PASSWORD_CHARS} 个字符"),
        ));
    }
    if password.len() > MAX_JOIN_PASSWORD_BYTES {
        return Err(PortalError::bad_request(
            "join_password_too_long",
            format!("join 口令不能超过 {MAX_JOIN_PASSWORD_BYTES} 字节"),
        ));
    }
    Ok(())
}

pub(crate) fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

pub(crate) fn from_hex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    let bytes = s.as_bytes();
    let val = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(s.len() / 2);
    let mut i = 0;
    while i < bytes.len() {
        out.push((val(bytes[i])? << 4) | val(bytes[i + 1])?);
        i += 2;
    }
    Some(out)
}

/// 限流参数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RateLimitConfig {
    pub per_ip_max_failures: u32,
    pub per_ip_window_secs: i64,
    pub per_ip_lock_secs: i64,
    pub per_ip_lock_max_secs: i64,
    pub global_max_attempts: u32,
    pub global_window_secs: i64,
}

impl Default for RateLimitConfig {
    fn default() -> Self {
        Self {
            per_ip_max_failures: 5,
            per_ip_window_secs: 300,    // 5 分钟窗口
            per_ip_lock_secs: 900,      // 锁 15 分钟
            per_ip_lock_max_secs: 7200, // 指数退避封顶 2 小时
            global_max_attempts: 30,    // 全局每分钟 ≤ 30 次尝试
            global_window_secs: 60,
        }
    }
}

/// 限流判定结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RateDecision {
    Allowed,
    Rejected {
        code: &'static str,
        retry_after_secs: i64,
    },
}

impl RateDecision {
    pub fn is_allowed(&self) -> bool {
        matches!(self, Self::Allowed)
    }

    pub fn retry_after_secs(&self) -> Option<i64> {
        match self {
            Self::Allowed => None,
            Self::Rejected {
                retry_after_secs, ..
            } => Some(*retry_after_secs),
        }
    }

    pub fn code(&self) -> Option<&'static str> {
        match self {
            Self::Allowed => None,
            Self::Rejected { code, .. } => Some(*code),
        }
    }
}

#[derive(Debug, Default, Clone)]
struct IpEntry {
    fail_timestamps: VecDeque<i64>,
    locked_until: i64,
    consecutive_locks: u32,
}

#[derive(Debug, Default)]
struct RateState {
    per_ip: HashMap<String, IpEntry>,
    global_attempts: VecDeque<i64>,
}

/// 可注入时钟的失败限流器。
pub struct RateLimiter {
    config: RateLimitConfig,
    clock: Arc<dyn Fn() -> i64 + Send + Sync>,
    state: Mutex<RateState>,
}

impl RateLimiter {
    pub fn new(config: RateLimitConfig, clock: Arc<dyn Fn() -> i64 + Send + Sync>) -> Self {
        Self {
            config,
            clock,
            state: Mutex::new(RateState::default()),
        }
    }

    pub fn with_system_clock(config: RateLimitConfig) -> Self {
        Self::new(config, Arc::new(|| chrono::Utc::now().timestamp()))
    }

    pub fn config(&self) -> &RateLimitConfig {
        &self.config
    }

    fn lock_state(&self) -> MutexGuard<'_, RateState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// 每次尝试进入口令验证**之前**调用：
    /// 1. 若该 IP 仍处于锁定期 → 直接 `Rejected { code: "join_locked", retry_after_secs }`（口令对错无关）；
    /// 2. 检查全局滑动窗口尝试次数是否已达上限 → 达上限返回 `join_rate_limited`（不记账新尝试）；
    /// 3. 否则把本次尝试记入全局窗口并返回 `Allowed`。
    pub fn begin_attempt(&self, ip: &str) -> RateDecision {
        let now = (self.clock)();
        let key = normalize_ip(ip);
        let mut st = self.lock_state();
        self.gc(&mut st, now);

        if let Some(entry) = st.per_ip.get(&key) {
            if entry.locked_until > now {
                return RateDecision::Rejected {
                    code: "join_locked",
                    retry_after_secs: (entry.locked_until - now).max(1),
                };
            }
        }

        let window = self.config.global_window_secs.max(1);
        while st
            .global_attempts
            .front()
            .is_some_and(|t| *t <= now - window)
        {
            st.global_attempts.pop_front();
        }
        let max_global = self.config.global_max_attempts.max(1) as usize;
        if st.global_attempts.len() >= max_global {
            let retry = st
                .global_attempts
                .front()
                .map(|oldest| (oldest + window - now).max(1))
                .unwrap_or(1);
            return RateDecision::Rejected {
                code: "join_rate_limited",
                retry_after_secs: retry,
            };
        }
        st.global_attempts.push_back(now);
        RateDecision::Allowed
    }

    /// 记录一次口令失败：累计窗口内失败次数，达到阈值后进入（指数退避）锁定状态。
    pub fn record_failure(&self, ip: &str) -> RateDecision {
        let now = (self.clock)();
        let key = normalize_ip(ip);
        let mut st = self.lock_state();
        let window = self.config.per_ip_window_secs.max(1);
        let entry = st.per_ip.entry(key).or_default();
        while entry
            .fail_timestamps
            .front()
            .is_some_and(|t| *t <= now - window)
        {
            entry.fail_timestamps.pop_front();
        }
        entry.fail_timestamps.push_back(now);

        let threshold = self.config.per_ip_max_failures.max(1) as usize;
        if entry.fail_timestamps.len() >= threshold {
            entry.consecutive_locks = entry.consecutive_locks.saturating_add(1);
            let base = self.config.per_ip_lock_secs.max(1);
            let cap = self.config.per_ip_lock_max_secs.max(base);
            let shift = entry.consecutive_locks.saturating_sub(1).min(8);
            let lock_secs = base.saturating_mul(1i64 << shift).min(cap);
            entry.locked_until = now.saturating_add(lock_secs);
            entry.fail_timestamps.clear();
            return RateDecision::Rejected {
                code: "join_locked",
                retry_after_secs: lock_secs,
            };
        }
        RateDecision::Allowed
    }

    /// 口令验证成功后清零该 IP 连续失败计数与退避级数（**不改变**未到期锁定截止时间）。
    pub fn record_success(&self, ip: &str) {
        let key = normalize_ip(ip);
        let mut st = self.lock_state();
        if let Some(entry) = st.per_ip.get_mut(&key) {
            entry.fail_timestamps.clear();
            entry.consecutive_locks = 0;
        }
    }

    /// 查询指定 IP 当前剩余锁定秒数（未锁定为 `None`）。
    pub fn remaining_lock_secs(&self, ip: &str) -> Option<i64> {
        let now = (self.clock)();
        let key = normalize_ip(ip);
        let st = self.lock_state();
        st.per_ip
            .get(&key)
            .map(|e| e.locked_until - now)
            .filter(|rem| *rem > 0)
    }

    /// 清理过期未锁定的 IP 记录，防止伪造大量 IP 耗尽内存（最多保留 4096 个活跃条目）。
    fn gc(&self, st: &mut RateState, now: i64) {
        if st.per_ip.len() <= 4096 {
            return;
        }
        let window = self.config.per_ip_window_secs.max(1);
        st.per_ip.retain(|_, e| {
            e.locked_until > now || e.fail_timestamps.back().is_some_and(|t| *t > now - window)
        });
    }
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self::with_system_clock(RateLimitConfig::default())
    }
}

/// 归一化来源 IP（剥离 `:port`、规范化 IPv6 压缩与 IPv4-mapped 表示），避免换端口绕过计数。
pub fn normalize_ip(raw: &str) -> String {
    let s = raw.trim();
    if s.is_empty() {
        return "unknown".to_string();
    }
    if let Ok(addr) = SocketAddr::from_str(s) {
        return ip_to_canonical_string(addr.ip());
    }
    if let Ok(ip) = IpAddr::from_str(s) {
        return ip_to_canonical_string(ip);
    }
    if let Some(rest) = s.strip_prefix('[') {
        if let Some((host, _)) = rest.split_once(']') {
            if let Ok(ip) = IpAddr::from_str(host) {
                return ip_to_canonical_string(ip);
            }
        }
    }
    s.to_lowercase()
}

fn ip_to_canonical_string(ip: IpAddr) -> String {
    match ip {
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                v4.to_string()
            } else {
                v6.to_string()
            }
        }
        IpAddr::V4(v4) => v4.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicI64, Ordering};

    #[test]
    fn hmac_sha256_rfc4231_vectors() {
        // RFC 4231 Test Case 1
        let out1 = hmac_sha256(&[0x0b; 20], b"Hi There");
        assert_eq!(
            to_hex(&out1),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        // RFC 4231 Test Case 2（key="Jefe"）
        let out2 = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(
            to_hex(&out2),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        // RFC 4231 Test Case 3
        let out3 = hmac_sha256(&[0xaa; 20], &[0xdd; 50]);
        assert_eq!(
            to_hex(&out3),
            "773ea91e36800e46854db8ebd09181a72959098b3ef8c122d9635514ced565fe"
        );
        // RFC 4231 Test Case 6（key 131 字节 > 块长 64，走先哈希 key 分支）
        let out6 = hmac_sha256(
            &[0xaa; 131],
            b"Test Using Larger Than Block-Size Key - Hash Key First",
        );
        assert_eq!(
            to_hex(&out6),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
        // RFC 4231 Test Case 7（key 131 字节与官方 152 字节长 data 均超块长）
        let out7 = hmac_sha256(
            &[0xaa; 131],
            b"This is a test using a larger than block-size key and a larger than block-size data. The key needs to be hashed before being used by the HMAC algorithm.",
        );
        assert_eq!(
            to_hex(&out7),
            "9b09ffa71b942fcb27635fbcd5b0e944bfdc63644f0713938a7f51535c3a35e2"
        );
    }

    #[test]
    fn pbkdf2_hmac_sha256_standard_vectors_and_partial_block() {
        let mut out32 = [0u8; 32];
        pbkdf2_hmac_sha256(b"password", b"salt", 1, &mut out32).unwrap();
        assert_eq!(
            to_hex(&out32),
            "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
        );

        pbkdf2_hmac_sha256(b"password", b"salt", 2, &mut out32).unwrap();
        assert_eq!(
            to_hex(&out32),
            "ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43"
        );

        pbkdf2_hmac_sha256(b"password", b"salt", 4096, &mut out32).unwrap();
        assert_eq!(
            to_hex(&out32),
            "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a"
        );

        // 非 32 整数倍 dkLen=40（验证第二块只截取前 8 字节的拼接逻辑）
        let mut out40 = [0u8; 40];
        pbkdf2_hmac_sha256(
            b"passwordPASSWORDpassword",
            b"saltSALTsaltSALTsaltSALTsaltSALTsalt",
            4096,
            &mut out40,
        )
        .unwrap();
        assert_eq!(
            to_hex(&out40),
            "348c89dbcbd32b2f32d814b8116e84cf2b17347ebc1800181c4e2a1fb8dd53e1c635518c7dac47e9"
        );

        // dkLen=20（单块部分截取，经 Python hashlib.pbkdf2_hmac 计算对照）
        let mut out20 = [0u8; 20];
        pbkdf2_hmac_sha256(b"password", b"salt", 1, &mut out20).unwrap();
        assert_eq!(to_hex(&out20), "120fb6cffcf8b32c43e7225256c4f837a86548c9");

        assert!(pbkdf2_hmac_sha256(b"pw", b"salt", 0, &mut out32).is_err());
        assert!(pbkdf2_hmac_sha256(b"pw", b"salt", 1, &mut []).is_err());
    }

    #[test]
    fn verifier_strength_limits_constant_time_and_dos_guard() {
        assert_eq!(DEFAULT_JOIN_ITERATIONS, 100_000);
        assert_eq!(MIN_JOIN_PASSWORD_CHARS, 8);
        assert_eq!(MAX_JOIN_PASSWORD_BYTES, 1024);

        assert!(JoinPasswordVerifier::new("1234567", 1000).is_err()); // 7 字符过短
        assert!(JoinPasswordVerifier::new("密码中文八字符长测试", 1000).is_ok()); // 8 个中文字符（24 字节）合法
        assert!(JoinPasswordVerifier::new(&"a".repeat(1025), 1000).is_err()); // 超 1024 字节
        assert!(JoinPasswordVerifier::new("good-password", 999).is_err()); // 迭代过低
        assert!(JoinPasswordVerifier::new("good-password", 10_000_001).is_err());

        let v1 = JoinPasswordVerifier::new("correct-horse-battery", 1000).unwrap();
        let v2 = JoinPasswordVerifier::new("correct-horse-battery", 1000).unwrap();
        assert_ne!(v1.salt_hex, v2.salt_hex);
        assert_ne!(v1.hash_hex, v2.hash_hex);
        assert_eq!(v1.salt_hex.len(), 32); // 16 字节盐 hex
        assert_eq!(v1.hash_hex.len(), 64);
        assert!(v1.verify("correct-horse-battery"));
        assert!(v2.verify("correct-horse-battery"));
        assert!(!v1.verify("correct-horse-batterz"));
        assert!(!v1.verify(""));
        assert!(!v1.verify(&"x".repeat(1025))); // 超长直接 false，不做 PBKDF2
        assert!(!v1.verify(&"x".repeat(100_000)));

        // 损坏的配置安全返回 false
        let bad_hex = JoinPasswordVerifier {
            salt_hex: "zz".into(),
            iterations: 1000,
            hash_hex: "00".repeat(32),
        };
        assert!(!bad_hex.verify("correct-horse-battery"));
        let bad_len = JoinPasswordVerifier {
            salt_hex: v1.salt_hex.clone(),
            iterations: 1000,
            hash_hex: "ab".into(),
        };
        assert!(!bad_len.verify("correct-horse-battery"));

        // 序列化往返仍可用
        let ser = serde_json::to_string(&v1).unwrap();
        let de: JoinPasswordVerifier = serde_json::from_str(&ser).unwrap();
        assert!(de.verify("correct-horse-battery"));
        assert!(!ser.contains("correct-horse-battery"));
    }

    fn test_limiter() -> (RateLimiter, Arc<AtomicI64>) {
        let clock = Arc::new(AtomicI64::new(1_000_000));
        let clock_clone = Arc::clone(&clock);
        let limiter = RateLimiter::new(
            RateLimitConfig::default(),
            Arc::new(move || clock_clone.load(Ordering::SeqCst)),
        );
        (limiter, clock)
    }

    #[test]
    fn lock_after_five_failures_correct_password_also_blocked_until_unlock() {
        let (limiter, clock) = test_limiter();
        let ip = "203.0.113.10:44444";
        for attempt in 1..=5 {
            assert!(limiter.begin_attempt(ip).is_allowed());
            if attempt < 5 {
                assert!(limiter.record_failure(ip).is_allowed());
            } else {
                let decision = limiter.record_failure(ip);
                assert_eq!(decision.code(), Some("join_locked"));
                assert_eq!(decision.retry_after_secs(), Some(900)); // 15 分钟
            }
        }
        assert_eq!(limiter.remaining_lock_secs("203.0.113.10"), Some(900));

        // 锁定期间即使口令正确（外部验口令通过后调 record_success）也照样 429 锁定
        assert_eq!(
            limiter.begin_attempt("203.0.113.10:55555"),
            RateDecision::Rejected {
                code: "join_locked",
                retry_after_secs: 900
            }
        );
        limiter.record_success(ip);
        assert!(
            limiter.remaining_lock_secs(ip).is_some(),
            "锁定期间 record_success 不得解锁"
        );

        // 虚拟时钟推进到解锁前 1 秒仍锁
        clock.fetch_add(899, Ordering::SeqCst);
        let still_locked = limiter.begin_attempt(ip);
        assert!(!still_locked.is_allowed());
        assert_eq!(still_locked.retry_after_secs(), Some(1));

        // 推进到解锁时刻后可重试
        clock.fetch_add(1, Ordering::SeqCst);
        assert!(limiter.begin_attempt(ip).is_allowed());
        limiter.record_success("203.0.113.10"); // 成功清零失败计数
        assert_eq!(limiter.remaining_lock_secs(ip), None);
    }

    #[test]
    fn exponential_backoff_and_cap_two_hours_and_success_resets() {
        let (limiter, clock) = test_limiter();
        let ip = "198.51.100.7";
        // 连续触发多次锁定，验证 15m → 30m → 1h → 2h → 2h（封顶）
        let expected_locks = [900, 1800, 3600, 7200, 7200];
        for expected in expected_locks {
            for i in 0..5 {
                assert!(limiter.begin_attempt(ip).is_allowed());
                let r = limiter.record_failure(ip);
                if i < 4 {
                    assert!(r.is_allowed());
                } else {
                    assert_eq!(r.retry_after_secs(), Some(expected));
                }
            }
            clock.fetch_add(expected, Ordering::SeqCst);
            assert!(limiter.begin_attempt(ip).is_allowed());
        }

        // 成功验证清零失败计数：3 次失败后成功，再错 4 次也不锁定
        let (limiter2, _) = test_limiter();
        for _ in 0..3 {
            limiter2.begin_attempt("192.0.2.50");
            limiter2.record_failure("192.0.2.50");
        }
        limiter2.begin_attempt("192.0.2.50");
        limiter2.record_success("192.0.2.50");
        for i in 0..4 {
            limiter2.begin_attempt("192.0.2.50");
            assert!(
                limiter2.record_failure("192.0.2.50").is_allowed(),
                "第 {i} 次失败不应锁"
            );
        }
        assert_eq!(limiter2.remaining_lock_secs("192.0.2.50"), None);
    }

    #[test]
    fn global_rate_limit_thirty_per_minute_and_per_ip_isolation() {
        let (limiter, clock) = test_limiter();
        // 30 个不同 IP 各尝试 1 次：前 30 次允许，第 31 次被全局限流
        for i in 0..30 {
            assert!(limiter.begin_attempt(&format!("10.0.0.{i}")).is_allowed());
        }
        let rejected = limiter.begin_attempt("10.0.0.250");
        assert_eq!(rejected.code(), Some("join_rate_limited"));
        assert_eq!(rejected.retry_after_secs(), Some(60));
        // 推进 61 秒后窗口清空
        clock.fetch_add(61, Ordering::SeqCst);
        assert!(limiter.begin_attempt("10.0.0.251").is_allowed());

        // 其它 IP 的单 IP 失败不会锁掉无辜 IP
        for _ in 0..5 {
            limiter.begin_attempt("10.0.0.1");
            limiter.record_failure("10.0.0.1");
        }
        assert!(limiter.remaining_lock_secs("10.0.0.1").is_some());
        assert!(limiter.remaining_lock_secs("10.0.0.2").is_none());
    }

    #[test]
    fn ip_normalization_ignores_source_port_and_normalizes_ipv6() {
        assert_eq!(normalize_ip("1.2.3.4:1111"), normalize_ip("1.2.3.4:2222"));
        assert_eq!(normalize_ip("1.2.3.4"), "1.2.3.4");
        assert_eq!(normalize_ip(" [::1]:8080 "), "::1");
        assert_eq!(normalize_ip("0:0:0:0:0:0:0:1"), "::1");
        assert_eq!(normalize_ip("::ffff:192.0.2.1"), "192.0.2.1");
        assert_eq!(normalize_ip("   "), "unknown");

        // 不同源端口共享同一失败桶
        let (limiter, _) = test_limiter();
        for i in 0..5 {
            assert!(limiter
                .begin_attempt(&format!("192.0.2.9:{}", 1000 + i))
                .is_allowed());
            limiter.record_failure(&format!("192.0.2.9:{}", 2000 + i));
        }
        assert!(limiter.remaining_lock_secs("192.0.2.9").is_some());
    }
}
