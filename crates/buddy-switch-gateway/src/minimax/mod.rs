//! MiniMax Code **网页版**上游通道（外部网关家族成员 · 独立端口 57899）。
//!
//! 协议依据：`docs/specs/MINIMAX-WEB-PROTOCOL.md`（抓包 + Rust 端到端实测）。
//! 已接入统一网关：命名空间 `minimax`（`default_on = false`，需手动启用并给 Key 授权），
//! `/v1/models` 的模型 id 由统一聚合器加 `minimax/` 前缀。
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
//! ## 凭据与开关
//!
//! - 凭据读**外部账号库**（`external_credit_accounts.json`）里 provider=`minimax` 的账号，
//!   `credential` 是 `{"token","uuid","deviceId","userId"}` JSON blob（见 [`cred`]）。
//!   账号可通过 MiniMax 平台页「网页登录」（应用内窗口 + localStorage 收割）、
//!   「从客户端导入」（checkin-all secrets）或粘贴凭据添加。
//! - 监听地址固定 `127.0.0.1:57899`：账号库里有可用凭据时随宿主启动自动拉起
//!   （server `main.rs` / 网关页手动启停），没有账号则不启动。
//! - 入站鉴权：Bearer 校验 `external_gateway_minimax.key`（`sk-ext-minimax-*`）。
pub mod client;
pub mod cred;
pub mod routes;
pub mod sign;
pub mod translate;

pub use routes::router;
