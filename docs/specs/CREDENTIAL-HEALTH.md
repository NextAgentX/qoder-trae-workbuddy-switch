# 凭据健康台账（issue #259）

> 状态：现行（2026-12-23）· WorkBuddy 已接入（含网页登录态托管，issue #340）；Trae / Qoder 待接入
> 2026-12-15：追加池侧硬过滤（`needs_relogin`，issue #297）—— 见「与账号可用性的边界」。
> 2026-12-23：追加以 codebuddy.cn 网页登录态静默换票（issue #340）—— 见「WorkBuddy 网页登录态托管与静默重登」。
> 2026-12-24：暂停号余额查询改为只读放开（issue #346）—— 凭据可用时照常展示，不可用才回落软未知。

## 它解决什么

2026-12-04 的 WorkBuddy 批量吊销事故里，6 个账号在同一天失效。当时能拿到的只有两行线索：
刷新失败时的 `eprintln!`（含 refresh-token 指纹）与网关日志里的 401。**没有任何一处把
「最后一次刷新成功」与「下一次被吊销」放在同一条时间线上**，于是排查只能手工 grep、
逐个对时间。

本模块把两类事件写进 `~/.buddy-switch/credential_health.json`：

| 事件 | 触发点 | 记录内容 |
|:--|:--|:--|
| `refreshOk` | `refresh_account_token_for` 成功 | 刷新时刻、刷新前 / 后的 refresh-token 指纹 |
| `revoked` | 刷新被上游拒绝（非暂时性失败） | 时刻、错误码、rt 指纹、距上次刷新的间隔、来源 `refresh` |
| `revoked` | 网关看到 401 / 403 / 12153 | 时刻、来源 `gateway`、错误描述（**无 rt 指纹**，网关不读凭据库） |

## 归因口径（只有三条）

| 条件 | `verdict` | 含义 |
|:--|:--|:--|
| 被吊销指纹 == 最近一次刷新**换来**的指纹 | `externalRevocation` | 刚换来的令牌被外部作废（上游风控 / 多设备竞争） |
| 被吊销指纹 == 最近一次刷新**用掉**的指纹 | `reuseSuspected` | 本进程拿旧令牌反复刷 |
| 指纹缺失或对不上 | `unknown` | 不能据此归因；**不等于「没问题」** |

「刷新后 N 小时内被吊销」是核心信号：`revokedWithin1h / 6h / 24h` 只统计
`msSinceRefresh <= N` 的吊销事件。事故当时 6 个账号的间隔都远小于 24h，
所以聚合结果会直接指向**外部吊销**，而不是本机复用。

## 数据与保留

- 文件：`~/.buddy-switch/credential_health.json`（桌面端与 webui 服务端共用）。
- 每账号保留最近 **64** 条事件，最多 **256** 个账号，事件保留 **90** 天。
- 跨进程写入走 `credential_health.json.lock` 文件锁；JSON 损坏时**拒绝覆盖**
  （记一条运行日志后跳过），避免一次解析失败把历史清空。
- 只存 SHA-256 前 8 位十六进制指纹，不存令牌本身。

## 与账号可用性的边界

台账**只记账，不做治理动作**。账号是否暂停、是否重登仍由 `risk_control` 与账号库决定。
唯一的联动是反向的：`refresh_account_token_for` 成功后调用
`risk_control::recover_platform_account` 清掉该账号的持久化暂停 —— 刷新成功是
「凭据已恢复」的最强证据，否则用户重登后仍会被旧暂停挡在网关选号之外。

### 池侧硬过滤（issue #297，2026-12-15）

账号库落的 `needs_relogin`（refresh token 被吊销 / 12153）过去**没有进池**：池只同步
`uid / realm / nickname`，于是凭据已死的号在 60 秒浅冷却到期后又变回「可路由」，
选它必再撞一次 401（对外还被导出成 400 `client`，客户端判为不可重试）。现在：

| 环节 | 行为 | 落点 |
|:--|:--|:--|
| 同步 | 读账号 JSON 的 `needs_relogin` 写进池条目，**变化才标脏**（随池文件持久化） | `Pool::sync_accounts`、`PersistedEntry` |
| 选号 | 失效号不进候选 —— 加权 / 抽签 / 积分择优 / 顺序 / 偏好 / 粘性用**同一个判据** | `pick::entry_usable`（经 `PoolEntryLike::needs_relogin`） |
| 全冷却兜底 | 也不拿它做半开探针：被吊销的 token 不会「等一会儿」自愈 | `pick::pick_earliest_expiry` |
| 摘要 | 单列一态 `needs_relogin`（与 `disabled` 分开）；不变量：`available + cooling + disabled + needs_relogin + expired + zero_credits + excluded == total` | `PoolSummary` |
| 状态列表 / 池卡 | `status: "needs_relogin"` + `needsRelogin: true`，原因（如 12153）照常显示 | `Pool::status_list`、`account-pool-card.tsx` |
| 对外错误 | 池耗尽文案点名「N 个凭据已失效（需重新登录）」；上游 401/403 对外 401 `session_dead` | `error.rs`、`routes/relay.rs` |

重新登录后账号库清旗标，**下一次同步即恢复可用**，不需要「复活」这个动作。
`disabled` 仍是网关侧终态（三振 / 人工），两者互斥且处置不同，不能合并显示。

## 账号级「暂停自动任务」

同一 issue 的第二项：账号库新增 `automationPausedAt`（epoch 毫秒）与
`automationPausedReason`。它只影响**后台**轮次：

| 动作 | 是否受影响 |
|:--|:--|
| 自动签到（`run_checkin_cycle_for`） | 跳过 |
| 保活（`run_keepalive_cycle_for`） | 跳过 |
| 网关后台余额轮询（`CoreCreditFetcher`） | 跳过 |
| 账号页余额查询（`get_credit_expiry_for`：打开页面 / 自动轮询 / 手动「刷新积分」） | 凭据可用（明文、未过期、非信封）时走现有只读链路展示余额 / 到期积分；凭据缺失 / 过期 / 信封不可解 / 查询失败回落 `reason: "automation_paused"` 软未知；不换票、不吊销、不落 `needs_relogin`（issue #346，原 #332） |
| 官方用量统计 / 活跃上报 / 夜猫子 / 旅行等自动链路 | 不换票（沿用现有 access token；过期就等上游 401，绝不再提交 refresh token） |
| 手动刷新 Token / 手动签到 | **不受影响**（`RefreshTrigger::Manual`） |
| 网关路由（含 401 兜底刷新） | **不受影响**（`RefreshTrigger::Manual`） |

### 自动 / 手动的收敛（issue #332）

#259 只在三个**入口**各判了一次 `automation_paused`，刷新原语本身不知道调用方是谁 ——
账号页余额查询（`ensureCredits` / `useCreditAutoRefresh`）会经 `ensure_fresh_token_for`
（惰性换票）与 `refresh_account_token_for`（401 兜底）把暂停账号的旧代 refresh token
重新提交上游，撞 `12153` reuse detection 后把客户端里的活会话一起判死。

现在 `refresh::refresh_account_token_for` / `ensure_fresh_token_for` 的 `trigger:
RefreshTrigger` 是**编译期必填**参数（`Automatic` / `Manual`），每个调用点必须表态：

- `Automatic`：拿到刷新闸门、**重读账号库之后**再看 `automation_paused` —— 暂停账号
  直接原样返回：不提交 refresh token、不落盘、不记凭据台账、不做客户端回捕。
  重读之后再判，是为了挡住「调用方读快照之后用户才点暂停」的竞态。
- `Manual`：手动刷新 Token、手动签到、网关路由 401 兜底（按上表不受 pause 约束）。
- 余额查询（issue #346）：暂停号不再入口无条件短路。凭据可用（明文、未过期、非信封）时
  继续走现有只读查询链路；链路内的刷新调用都是 `Automatic`，对暂停号在刷新原语内部自动
  no-op。凭据缺失 / 过期 / 信封不可解 / 查询失败时，回落
  `{ ok: false, reason: "automation_paused" }` 软未知；暂停号这条路径不调
  `mark_session_revoked`、不写账号库、不落 `needs_relogin`、不记凭据台账。前端按
  `reason`（不解析文案）把卡片 / 表格显示成「已暂停自动任务 · 余额未知」的柔和提示，
  **不是**红色错误，更不是 0。

⚠️ 暂停期间不保活，refresh-token 可能因闲置被上游作废 —— 界面文案必须如实说明，
不能让用户以为「暂停后随时回来都还能用」。

## 接口

| 端 | 命令 / 路由 | 说明 |
|:--|:--|:--|
| 桌面 | `set_account_automation` | 只改两个字段，成功返回脱敏 meta |
| 桌面 | `credential_health_summary` | 近 N 天聚合（只读） |
| webui | `POST /api/account/automation` | 同桌面命令 |
| webui | `GET /api/credential-health?region=cn&days=7` | 同桌面命令 |

前端入口：

- 账号卡片 / 表格「更多」菜单 →「暂停自动任务 / 恢复自动任务」；
- 设置 → 日志 →「凭据健康」卡片（近 7 / 30 天、按账号的刷新 / 吊销 / 24h 内计数与归因）。

## WorkBuddy 网页登录态托管与静默重登（issue #340）

**适用范围**：仅 WorkBuddy 国内版（`codebuddy.cn`）；国际版明确返回 `unsupported`，不写文件。
本机没有自动抓取浏览器 Cookie，由用户在账号详情 →「网页登录态」手动粘贴 **Cookie + User-Agent**
完成绑定（issue 允许「至少让用户能手动绑定 / 更新」；内置 WebView / 本地浏览器自动捕获未实现）。

### 存储与脱敏

- 路径：`{store_dir}/web_sessions/{region}-{sanitized_account_id}.bin`，文件头魔数 `BSWS1`。
- 加密：Windows 用 DPAPI `CryptProtectData / CryptUnprotectData`；其他平台用 AES-256-GCM，
  密钥为同目录权限 `0600` 的 `.web_session.key`（32 字节）。账号库与导出包不包含 cookie / UA。
- 摘要结构 `WebSessionSummary` 只包含 `supported / bound / state / daysLeft / savedAt /
  sessionExpiresAt / ssoExpiresAt / lastCheckedAt / lastCheckStatus / lastError /
  lastSuccessAt / lastRecoveryAt / lastRecoveryOk / hasSessionCookie / hasPreAuthCookie`，
  **绝不返回 cookie / UA / token**。`account_meta_for` 统一在 `webSession` 字段内联该摘要。
- 审计：账号记录内保留最近 24 条，同时写 `runtime_log`（scope `web_session`），只记录
  `action / step / ok / status / requestId / detail`，不含 cookie 或 token。

### Cookie 解析与有效期

- 接受 `Cookie:` 请求头字符串、JSON cookie 数组、Playwright `{cookies:[...]}` 或
  `{name:value}` 对象；只保留 `codebuddy.cn` 域，拒绝控制字符，必须至少含
  `session / session_2 / _pre_auth_session / KEYCLOAK_SESSION` 之一。
- 同名 cookie 按 name 合并覆盖；`Max-Age=0` 删除。`session / session_2` 从
  `<cipher>|<10 位 unix 秒>|<sig>` 提取过期时刻或采用 Set-Cookie 的 `expires_at`；
  `_pre_auth_session` 无显式过期时按 `saved_at + 8h` 估算。
- 状态：`unsupported / unbound / valid / expiring（24h 内）/ expired / error（网络或协议失败）`。

### 体检与静默重登

- 校验：`GET https://www.codebuddy.cn/console/account`，禁止自动跟随重定向，只在
  `codebuddy.cn` 域内手动跟随最多 8 跳并合并 Set-Cookie；JSON `code == 0 || 200` 且能取到
  `uid`（`data.uid` / `data.account.uid` / `data.user.uid`）视为有效；401/403、认证码
  401/403/12153、登录文案或 HTML 登录页判为 `expired`；网络错误与 5xx 记为 `error`，
  不直接判死。返回登录页时错误文案提示「网页登录态已失效或 User-Agent 与登录时不一致」。
- 静默重登按 `account_id` 单飞；跨账号的 `/console/auth/login` 流程再经全局互斥并保持至少 2 秒间隔，
  失败后按账号指数退避（15s → 30s → … 上限 5 分钟，重新绑定或成功后清零）。自动入口（含 `refresh_account_token_for` 的 12153/401/403 恢复分支，
  不论刷新 trigger 类型）始终遵守 `automation_paused`；只有用户在弹窗里显式点击「用网页登录态恢复」
  （`recover_account`，`manual=true`）才允许对暂停账号执行。先拒绝已过期的服务端会话，不重试 12153；随后按以下顺序执行，**不调用**
  `/v2/plugin/auth/token/refresh`，不提交旧 refresh token：
  1. `POST {base}/v2/plugin/auth/state?platform=workbuddy`（带 Cookie / UA / X-Domain /
     Origin / Referer）；
  2. `GET https://www.codebuddy.cn/console/auth/login?platform=workbuddy&state=...&domain=www.codebuddy.cn`；
  3. `GET {base}/v2/plugin/auth/token?state=...`（`X-No-Authorization: true`，pending 码
     11217/100001/100002/100003 或「登录中」类文案时最多重试 6 次、间隔 300ms）；
  4. `GET {base}/v2/plugin/login/account?state=...`（Bearer 新 access token），校验账号 uid、
     记录 uid、profile uid 三方一致后回写账号并移除 `needs_relogin`。
- 自动恢复接线：`refresh_account_token_for` 在非暂时性失败且错误码为 `12153 / 401 / 403`，
  且该账号已绑定网页登录态时，调用 `silent_relogin`；成功则清除吊销退避、记录刷新成功、
  解除风控暂停并同步客户端凭据。失败时保留 `needs_relogin` 并追加原因。
- 低频体检：桌面与 Web 宿主启动后调用 `ensure_health_scheduler()`，首次延迟 60 秒，之后每 6 小时
  对支持的区域执行一次体检；已处于 `needs_relogin` 且自动链路被短路时，用户可在弹窗里手动
  「用网页登录态恢复」。

### 接口与入口

| 端 | 命令 / 路由 | 说明 |
|:--|:--|:--|
| 桌面 | `get_web_session_status / bind_web_session / check_web_session / recover_web_session / clear_web_session` | 均按 `account_id` 定位，摘要脱敏 |
| webui | `GET /api/accounts/web-session`、`POST /api/accounts/web-session/{bind,check,recover,clear}` | body 用 `region / accountId / cookie / userAgent` |

前端：账号卡片展示已绑定状态徽章（有效 / X 天后过期 / 已过期）；详情抽屉凭据页签提供
「网页登录态」入口，弹窗内支持粘贴 Cookie 与 UA 绑定、体检、恢复与解除。

## 刻意不做

- **不做主动探活**：对每个账号周期性发上游请求会把「排查工具」变成新的风险源；
  吊销发现仍依赖既有的刷新与网关请求。若后续要加，必须先定一个**只读且低配额**的端点，
  并默认关闭。
- **不覆盖 Trae / Qoder**：两边的刷新链尚未接入；界面只显示 WorkBuddy，不把缺失显示成 0。
- **不当审计库**：90 天滚动、每账号 64 条，够排查一次事故即可。

## 验收

- `cargo test -p buddy-switch-core credential_health`：5 条（外部吊销 / 复用 / 指纹缺失 /
  窗口聚合 / 损坏文件不覆盖）。
- `npx tsc --noEmit`、`npm run check:api`、`npm run test:unit` 全绿。
- 手工：暂停一个账号后，定时签到与保活的返回里出现 `status: "paused"`；
  刷新成功后，若该账号曾被网关暂停，`risk_control.json` 中的暂停项被移除。
