//! COMP-31 二进制差分更新（`DELTAS.json` + zstd `--patch-from` 客户端校验回退 +
//! CI 补丁生成回放签名）。
//!
//! 上游锚点（只读基准，固定 SHA 见 `target/agent-coord/wave4/COMMON-RULES-W4.md`）：
//! - `internal/update/delta/delta.go`：`Manifest` / `Patch` / `FileName` / `Find` /
//!   `MaxWindow` / `Apply` / `TreeOf` / `TreeOfZip` / `Unpack`；
//! - `internal/update/patch.go`：`patchFor` / `patchTo` / `patchedBinary` / `patchedApp`；
//! - `build/delta/main.go`：CI 差分生成、发布前自解码回放、`SHA256SUMS` 纳入规则。
//!
//! 子模块划分：
//! - [`codec`]：RFC 8878 zstd 原始字典差分帧编解码 + 解压炸弹预算；
//! - [`manifest`]：`DELTAS.json` 清单与条目（serde 键名对齐上游）；
//! - [`tree`]：macOS app Tree 打包 / 解包 / 路径逃逸拒绝；
//! - [`verify`]：`SHA256SUMS` 解析、验签器 trait、平台签名检查抽象；
//! - [`updater`]：客户端升级编排、失败安全回退整包、跨层纯内存入口；
//! - [`ci`]：CI 差分发布物生成、自回放校验、来源接力守卫。

pub mod ci;
pub mod codec;
pub mod manifest;
pub mod tree;
pub mod updater;
pub mod verify;

mod error;

#[cfg(test)]
mod tree_e2e_tests;

pub use error::DeltaError;
