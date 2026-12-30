//! COMP-30 桌面壳事故防御契约 + 品牌图标生成器（Wave 4 轨道 H2）。
//!
//! # 职责
//!
//! - [`display_shell`]：显示回调注册表（幂等单槽位）、无边框最大化实时工作区矩形、
//!   进程句柄 / GDI / User 对象泄漏基线核对；
//! - [`hook_lifecycle`]：退出序列显式注销 `WH_CBT` 等钩子的状态机（单项失败不阻断、
//!   二次退出幂等、上下文 Arc 释放核对）；
//! - [`power_mode`]：电池 / 前台 Power Throttling 契约状态机（不动子进程优先级）；
//! - [`clipboard_linux`]：Linux `PRIMARY` → `CLIPBOARD` 顺序、回读校验 501 语义与
//!   三级复制回退链；
//! - [`brand_icons`]：本仓原创几何品牌图标 PNG / ICO 编码器（不使用上游吉祥物素材）；
//! - [`audit`]：跨模块自检汇总与图标预览报告入口，供 MainAgent 跨层接线。
//!
//! # 边界
//!
//! 本模块不接 Tauri command、不接 server `/api`、不接前端；真机 Windows 任务栏托盘
//! 交互、真机 Linux X11/Wayland 粘贴板行为属外部环境，由装配层在真机验证。Omarchy
//! 主题色 / 字体读取由 MainAgent 在网关侧独立实现，不在本模块。

pub mod audit;
pub mod brand_icons;
pub mod clipboard_linux;
pub mod display_shell;
pub mod hook_lifecycle;
pub mod native;
pub mod power_mode;

pub use audit::{generate_brand_icons_report, run_desktop_shell_audit};
