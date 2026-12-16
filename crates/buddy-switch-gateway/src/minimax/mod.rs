//! MiniMax Code **网页版**上游通道（feat/minimax-web 个人分支 · 最小可用版）。
//!
//! 协议依据：`checkin-all/docs/minimax-web-llm-protocol-2026-12-16.md`（抓包 + Rust 端到端实测）。
//! 与 `qoder` / `trae` 产品线的关系：本模块是**独立最小通道**，暂不接入
//! `GatewayProduct` / 统一网关 / Key 金库 / 账号池 —— 先在个人分支验证协议链路，
//! 可行后再议产品化（池化、failover、credits、UI）。
//!
//! ## 链路（会话型，不是裸 chat completions）
//!
//! - 建会话：`POST https://agent.minimax.cn/minimax-cloud/api/v1/agent/{AGENT_ID}/session`
//! - 发消息：`POST https://agent-stream.minimax.cn/minimax-cloud/api/v1/session/{sid}/message`
//!   → SSE（`type:6` 内容增量 / `type:2` 完整消息含 usage）
//!
//! 云端 harness 注入 system prompt 与工具定义，对话历史在服务端 session 里 ⇒
//! 入站 OpenAI 消息数组在本版**摊平成一段 content**，每请求新建一个 session
//! （无粘性会话；v1 再议按会话哈希粘住）。
//!
//! ## 凭据与开关（最小版约定）
//!
//! - 凭据读 checkin-all 的 secrets（`~/.local/share/checkin-all/secrets.json` 的
//!   `checkin.manual.minimaxWeb`，可用 `CHECKIN_ALL_HOME` 重定向）——**不重复存第二份**。
//! - 宿主默认关闭；`MINIMAX_GATEWAY_PORT` 设了才起监听（默认 `127.0.0.1:57899`）。
//! - 入站鉴权：`MINIMAX_GATEWAY_KEY` 设了则校验 Bearer，否则只靠回环绑定。
pub mod client;
pub mod cred;
pub mod routes;
pub mod sign;
pub mod translate;

pub use routes::router;
