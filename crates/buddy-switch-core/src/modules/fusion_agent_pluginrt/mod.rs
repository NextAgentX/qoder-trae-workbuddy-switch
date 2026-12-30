//! # fusion_agent_pluginrt (W5-D)
//!
//! MG-10-01 客户端能力描述符矩阵 + Magpie `pluginrt` 插件运行时内核契约 + 15 个内置插件清单。
//!
//! 三个内聚子模块：
//! - [`agent_matrix`]：从上游 Magpie `internal/agent/` 源码静态抽取的客户端描述符 golden。
//! - [`pluginrt`]：配置 schema 校验、生命周期状态机、服务/扩展点注册表、回调 panic 隔离、
//!   架构边界纯函数校验。
//! - [`builtin_plugins`]：15 个内置插件的名称、顺序、依赖/声明 golden 与端到端注册/卸载测试。
//!
//! 边界：本层是生命周期 / 服务 / 扩展点 / 配置契约内核；Bun/moejs 外部 JS 沙箱子进程、
//! 宿主既有 `agent_wiring` 分派、plugins.yml 文件持久化均未在本层实现（见各子模块与 HANDOFF.md）。

pub mod agent_matrix;
pub mod builtin_plugins;
pub mod pluginrt;
