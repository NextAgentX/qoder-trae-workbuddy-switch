//! 双上游移植融合 · 轨道 A：密钥权限矩阵自助端面与子 Key 防提权模块。
//!
//! 对应方案 `docs/specs/DUAL-UPSTREAM-FUSION-ARCH.md`：
//! - FP-09 / COMP-18：`/me`、`/v1/magpie/me`、`/join`、`/v1/magpie/join`、`/v1/magpie/keys`
//!   自助端面与 TTL 子 Key 签发防提权（含父子审计链）；
//! - FP-09 / COMP-19：`GET /api/hello`（默认诚实 `buddy-switch` + Magpie 兼容开关）与
//!   `magpie-<id>` Key/UA 前缀归因及 WSL/Nested 客户端去重；
//! - FP-09 / COMP-20（核心 Web 登录壳）：`web_shell` 子模块实现 `MAGPIE_WEB_KEY` / runKey 校验、
//!   `?k=` → HttpOnly Cookie + 303 去 URL key、改 key 旧 cookie 失效、`/_magpie/sign-in`、
//!   lazycat 可选适配与 `MAGPIE_WEB_URL` / `MAGPIE_PUBLIC_URL` 反代子路径逻辑；
//! - LAN 密码入网关的 PBKDF2-HMAC-SHA256 口令哈希与失败锁定限流（`join_limit`）。

pub mod attribution;
pub mod audit;
pub mod child_keys;
pub mod join_limit;
pub mod policy_guard;
pub mod routes;
pub mod web_shell;
