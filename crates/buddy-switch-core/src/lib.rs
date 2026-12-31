//! buddy-switch 核心逻辑库（纯 Rust，不依赖 Tauri）。
//!
//! 可被三种宿主复用：
//! - 桌面 App（`src-tauri`）：通过 Tauri commands 调用
//! - HTTP server（`buddy-switch-server`）：axum 路由直接调用
//! - CLI：终端命令直接调用

pub mod modules;

// Windows 的 dirs 通过 Known Folders 取路径，不保证采纳子进程的 HOME/APPDATA。
// 单测统一替换这四个路径入口（新增 dirs API 必须显式补齐），不改变生产或集成库。
#[cfg(test)]
extern crate self as dirs;
#[cfg(test)]
pub(crate) use modules::config::fixture_dirs::{config_dir, data_dir, data_local_dir, home_dir};
