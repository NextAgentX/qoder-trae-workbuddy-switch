//! 双上游移植融合 · 轨道 B：配置保真尾款、环境变量兼容、便携迁移、Mode/Stack 状态机。
//!
//! 本目录为轨道 B 独占实现，依据 `docs/specs/DUAL-UPSTREAM-FUSION-ARCH.md` 附录 G
//! 与固定 SHA 上游源码（cc-switch `c4c6674d`、magpie `1161d7fa`）落地：
//!
//! - [`dotenv`]：`.env` 解析/保真回读（COMP-01 子项 1）。
//! - [`retry`]：瞬时 IO/锁占用错误白名单与指数退避（COMP-01 子项 2）。
//! - [`precheck`]：写前整文件形状预检（COMP-01 子项 4）。
//! - [`managed_block`]：托管块拼接，块外字节逐字节保留（COMP-01 子项 5）。
//! - [`atomic_symlink`]：符号链接落点解析与不破坏软链的原子写（COMP-01 子项 3）。
//! - [`env_compat`]：上游环境变量优先级解析、遥测硬禁、OTEL 透传过滤（COMP-05）。
//! - [`env_table_generated`]：由事实库机械生成的 99 个 `MAGPIE_*` 与 CC 别名表（COMP-05）。
//! - [`portable`]：便携目录检测与跨卷安全搬迁事务（COMP-06）。
//! - [`mode_state`]：设备级 Mode/Stack 持久状态机与 CAS 存储（COMP-02 核心）。

pub mod atomic_symlink;
pub mod dotenv;
pub mod env_compat;
pub mod env_table_generated;
pub mod managed_block;
pub mod mode_state;
pub mod portable;
pub mod precheck;
pub mod retry;
