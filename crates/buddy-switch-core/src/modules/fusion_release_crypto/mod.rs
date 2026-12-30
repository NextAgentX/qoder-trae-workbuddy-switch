//! 上游发布签名校验与纯 Rust RFC 8032 Ed25519 实现（Wave 5 基础实现轨道 F）。
//!
//! 背景：Wave 4 H1 `fusion_delta_patch` 因 core 无 `ed25519-dalek` 仅提供了 HMAC-SHA256 与 P-256
//! 验签器，而上游 Magpie 官方发布签名使用 `ed25519`（`internal/update/signed.go`）。
//! 本模块零新增 Cargo 依赖（只用 `sha2` 的 `Sha512`、`base64`、`serde`/`serde_json`），
//! 在纯 Rust 中实现与 Go `crypto/ed25519` 完全一致的 Ed25519 验签/签名，并 1:1 移植
//! 上游 `internal/update/signed.go` 的 `Signed`/`Release::verify` 语义。
//!
//! 上游依据（只读固定 SHA `1161d7fa77716470b9113980abd2404f0cfa0b2b`）：
//! - `internal/update/signed.go`
//! - `internal/update/update.go`（`Newer` semver 比较、`Release`/`Asset` JSON tag）

pub mod ed25519;
pub mod signed;

pub mod delta_adapter;
