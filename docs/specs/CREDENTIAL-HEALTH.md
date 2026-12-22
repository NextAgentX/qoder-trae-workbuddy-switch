# 凭据健康台账（issue #259）

> 状态：现行（2026-12-15）· WorkBuddy 已接入；Trae / Qoder 待接入
> 2026-12-15：追加池侧硬过滤（`needs_relogin`，issue #297）—— 见「与账号可用性的边界」。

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
| 账号页余额查询（`get_credit_expiry_for`：打开页面 / 自动轮询 / 手动「刷新积分」） | 入口短路，返回 `reason: "automation_paused"` 的未知态；不探测、不换票（issue #332） |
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
- 余额查询另在公开入口 `get_credit_expiry_for` 先短路一次，返回
  `{ ok: false, reason: "automation_paused", error: "已暂停自动任务，余额查询已跳过…" }`；
  前端按 `reason`（不解析文案）把卡片 / 表格显示成「已暂停自动任务 · 余额未知」的
  柔和提示，**不是**红色错误，更不是 0。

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
