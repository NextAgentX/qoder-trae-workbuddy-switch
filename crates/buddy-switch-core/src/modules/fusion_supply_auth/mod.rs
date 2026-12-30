//! 双上游移植融合 · Wave 1 轨道 C 模块（COMP-08 / COMP-10 / COMP-11 核心）。
//!
//! 本目录为轨道 C 独占实现目录，对外公开以下子模块：
//!
//! - [`presets`]：COMP-08 20 个上游主预设数组编译期 golden 内嵌、SHA-256 对拍、按 App /
//!   名称检索、上游预设 → 供应商草稿转换。
//! - [`preset_family`]：COMP-08 预设家族（厂商 / 套餐 / 地区）注册表与分组展开语义。
//! - [`balance_expr`]：COMP-10 余额 `balance_path` 表达式 DSL 安全求值器（路径、四则、
//!   极值聚合、`;` 分段、`@` 重置时间）。
//! - [`balance_providers`]：COMP-10 各厂商余额响应方言解析器与单位换算。
//! - [`crypto_envelope`]：COMP-11 迁移前加密快照的 PBKDF2-HMAC-SHA256 + AES-256-GCM
//!   信封（含派生密钥 LRU 缓存）。
//! - [`cc_mig`]：COMP-11 C-MIG 存量迁移子系统：只读源快照、17 表登记、幂等台账、
//!   事务 / dry-run、迁移前加密快照闭环。
//!
//! 设计依据：`docs/specs/DUAL-UPSTREAM-FUSION-ARCH.md`；上游固定 SHA
//! `c4c6674d53fcbe511d9880bd089f2ee062ab169a`（cc-switch）、`1161d7fa77716470b9113980abd2404f0cfa0b2b`（magpie）。

pub mod balance_expr;
pub mod balance_providers;
pub mod cc_mig;
pub mod crypto_envelope;
pub mod preset_family;
pub mod presets;
