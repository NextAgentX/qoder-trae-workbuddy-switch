> 状态：现行（2026-11-13）
> 2026-12-26：网关 relay 鉴权拒绝写回改走与 `record_platform_response` 同源的判定（issue #351），并修正 `recover` 返回的 `recovered` 字段类型 —— 见「请求节奏与账号暂停」。

# 账号与出口处理

本项目保留各平台原有认证、设备身份和会话处理方式。账号切换不会写入 UID 派生的设备身份；WorkBuddy / Trae / Qoder 的账号请求使用各自网关的共享出站客户端。此设计不声称能消除平台侧账号关联，也不提供通过账号轮换或代理切换规避平台限制的保证。

## 账号凭据

WorkBuddy 切换时向官方客户端写入当前账号的认证快照；账号库仍保存在本地账号数据文件中。认证快照的单账号边界用于减少本地凭据暴露，不改变上游身份或设备标识。

## 出站网络

- 同一平台网关的账号使用共享 HTTP 客户端与共同出口。
- WorkBuddy 默认直连；`upstream_via_proxy` 允许在网络确实要求时让共享客户端使用系统代理。该选项不是账号级路由。
- 历史 `~/.buddy-switch/account_egress.json` 可能仍留在本机，但程序不再读取它；不会自动删除用户文件。
- 新增的账号独立代理配置与 `/api/gateway/account-egress` 管理入口已退役。

## 请求节奏与账号暂停

请求风控由用户在任一平台的「网关 → 概览」中显式启用，默认关闭。WorkBuddy、Trae、Qoder 三个平台及其 CN / Global 区域共同读取同一份参数，保存在应用数据目录的 `request_risk_settings.json`。关闭时不执行本软件的速率、并发和最小间隔限制；已持久化的账号暂停与冷却仍作为安全状态阻止该账号被选中，避免把平台已拒绝的账号重新放行。开启后，设置项包括每账号每分钟请求数、账号/平台并发、账号最小请求间隔、暂时性故障尝试预算与限流回退冷却时间。

网关选号前会过滤已有持久暂停/冷却的账号；该账号当前请求仍不会因上游终态错误而换号。后台一个流程若需连续调用同账号，会等待配置的最小间隔；速率、并发、暂停或冷却拒绝仍 fail-closed。额外暂时性重试预算目前只用于 Qoder 模型目录的候选主机回退，并且只在连接前错误、408/425 或 5xx 时生效。

网关 LLM 请求在账号出站前执行准入；WorkBuddy、Trae、Qoder 的认证拒绝与账号级限流结果写入各平台的 `risk_control.json`。暂停与冷却会跨进程重启保留。受保护错误不触发换号重放。只有用户在官方渠道处理后，才应使用人工恢复入口清除对应平台/区域/账号的风险状态：

后台归一化响应落盘（`record_platform_response`，issue #343）时区分 401 与 403：403 Forbidden 按封禁记终态暂停（Paused，人工解除暂停或换代凭据后恢复）；裸 401 Unauthorized 只表示凭据/会话未被接受（可能是 access token 过期、出站签名/请求头不符或边缘网关临时拒绝，账号在官方客户端可能仍可用），记按回退冷却时间到期自动恢复的短冷却（Cooling），不再打成终态暂停；原因里带 `12153` / `Offline user session not found` 等会话作废标记的 401 仍是真·凭据作废，记终态暂停；429 限流保持既有短冷却。

网关 relay 的鉴权拒绝写回与上述判定同源（issue #351）：core 暴露 `response_risk_outcome(status, reason)` 作为唯一判定点，后台归一化路径与网关 `risk_controls::record_auth_rejection` 共用它 ——

- WorkBuddy relay 主链路（HTTP 非 2xx 的 401/403）、200 信封 / 流内错误（`routes::relay::note_envelope_failure`，`chat` / `messages` / `responses` 与 `EnvelopeErrorSink` 共用）、Trae relay 的 `AuthRejected` 与 Qoder relay 的 `AuthDead` 都改用 `record_auth_rejection`：403 终态暂停；带作废标记的 401 / 信封（`SessionDead`）终态暂停；裸 401（无 12153 / `Offline user session not found`，如 APISIX / openresty 边缘 401 HTML）只记短冷却（`fallback_cooldown_secs`），到期自动恢复，不再把健康账号写进终态 `Paused`。
- Qoder 的选号与 `account_blocked` 忽略账号级 `Cooling`：裸 401 的短冷却对其无阻断效果，由 Qoder 池的 `auth_dead`（30 分钟冷却 + 需刷新令牌）接管；403 仍写终态暂停。
- Trae `403 access_rejected [U002]`（`AccessRejected`）与 Qoder `Queued` 不进入该写回，维持不惩罚账号。
- 凭据健康台账（`credential_health::record_revocation`）对 gateway 401/403/12153 的记账口径不变（只记账，不做治理动作）。
- 恢复入口返回值：`recover_account` 返回是否真的清掉了一条持久化状态（`bool`），`POST /api/gateway/risk/recover` 的 `recovered` 字段与 Tauri `recover_gateway_risk_account` / `revive_gateway_account` 的 `recovered` / `risk_recovered` 如实回传该布尔值（此前 `recovered` 是把 `()` 序列化出来的 `null`）。

- WorkBuddy 账号池恢复操作同时清除该 uid 的 CN/Global 风险状态。
- 通用恢复命令：`recover_gateway_risk_account(platform, region, uid)`，返回 `{ ok, recovered, platform, region, uid }`。
- 本地管理 API：`POST /api/gateway/risk/recover`，JSON 字段为 `platform`、`region`、`uid`；响应 `recovered` 为 boolean（是否确实清掉了一条状态）。

除人工恢复入口外，两类「凭据已换代」的证据也会自动清除该 uid 的暂停（issue #259 / #336）：

- WorkBuddy token 刷新成功时调用 `recover_platform_account`。
- 换代的新凭据入库成功时（重新 OAuth 登录、在官方客户端重新登录后「从客户端导入」、粘贴新凭据、切走前回捕客户端登录态，以及回收站显式恢复覆盖）：`access_token` 或 `refresh_token` 与库中不同才算换代，`save_collected_account_for` / `restore_and_overwrite_account_for` 随后清除该 uid 在对应区域的暂停；同一枚已被拒的旧凭据重复导入不清除，避免「清暂停 → 立刻再 401 → 再暂停」来回抖动。`risk_control.json` 不存在（未开启请求风控）时静默跳过，不创建文件。

暂停期间的准入错误以可操作的中文兜底，并带错误码结构尾供界面按当前语言重渲染（issue #336）：中文原文 `该账号已被请求风控暂停（原因：<上游原因>）；请到「网关 → 账号池」点「解除暂停」，或重新登录 / 从客户端导入新凭据后自动恢复`（调用方仍会加「风控准入拦截：」前缀），码为 `risk.account_paused`、参数 `reason`（`crates/buddy-switch-core/src/modules/error_code.rs`）；英文界面由 `src/locales/errors.en.ts` 的模板渲染成英文，中文界面直接用后端原文。网关回给外部 LLM 客户端（OpenAI / Anthropic 错误体）的文案在 `crates/buddy-switch-gateway/src/risk_controls.rs` 的 `admit_request` 剥掉结构尾，只保留上述中文原文，不泄漏控制字符或内部码。

POST 发生超时或连接中断时，上游是否已处理通常无法确定；这类请求不会自动重放。客户端主动发起的新请求仍会经过网关准入和平台自身限制。

## 适用边界

持久化请求准入覆盖三平台 LLM 网关 relay；同时接入 WorkBuddy token 刷新、签到、旅行、积分查询与模型目录请求，Trae 的 JWT 刷新、积分请求与模型目录请求，以及 Qoder 的 token 刷新、签到、额度、套餐、模型目录、活动/领奖和网页额度请求。Qoder 网页 Cookie 的 401/403 仅按网页会话失效处理，不会暂停同一账号的 API token；网页请求的 429 会进入账号冷却。OAuth 登录授权属于用户发起的凭据签发流程，不适用已登录账号的后台准入策略；新接入的自动化请求仍须按接口特性逐项验收。风控设置不承诺账号状态或平台处置结果。
