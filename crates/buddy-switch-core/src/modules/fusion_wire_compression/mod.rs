//! COMP-13 编解码、裸 deflate 回退与出站压缩拒绝回退状态机（Wave 6 轨道 A）。
//!
//! 本模块自包含：只依赖标准库与白名单 crate（`serde`/`serde_json`/`sha2`/`base64`/
//! `flate2`/`brotli`/`ruzstd`），不引用其它 `fusion_*` 兄弟模块。合入主仓后只需在
//! `buddy-switch-core/src/modules/mod.rs` 加一行 `pub mod fusion_wire_compression;` 即可编译。
//!
//! 上游一手锚点（固定 SHA `c4c6674d53fcbe511d9880bd089f2ee062ab169a`，GitHub farion1231/cc-switch）：
//! - `src-tauri/src/proxy/content_encoding.rs`：编码链识别、别名（`x-gzip`/`zst`）、
//!   有界解压、deflate zlib→raw 回退（含 `TooLarge` 也回退）、堆叠编码逆序剥离。
//! - `src-tauri/src/proxy/forwarder/request_compression.rs`：出站 zstd 压缩白名单、
//!   64 KiB 最小体、415/400 拒绝检测、明文会话记忆表（容量 1024，写满整体清空）。
//!
//! 子模块：
//! - [`coding`]：编码识别、别名归一、编码链解析；
//! - [`decode`]：有界解压、膨胀比熔断、deflate 双模式回退、统计量；
//! - [`headers`]：解压后 / 出站压缩后的实体头改写纯函数；
//! - [`outbound`]：白名单、zstd 压缩、拒绝检测、明文会话记忆表与决策状态机；
//! - [`preview`]：跨层干跑预览纯函数（不回显明文）。

pub mod coding;
pub mod decode;
pub mod headers;
pub mod outbound;
pub mod preview;

pub use preview::{decode_body_preview, outbound_compression_decision_preview};
