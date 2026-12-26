# 会话页 · magpie 功能分析与移植评估（2026-12）

> 状态：分析稿 · 待拍板（2026-12-25）
> 问题：本仓「会话」页要加截图里 magpie 的这些能力 —— 每会话用量（`2.4M · $17.36 · 缓存 74M`，明细 `输入 2.1M · 输出 323K · 缓存 74M`）、「继续」、「换 Agent 继续 ∨」，以及页顶「记录网关对话」开关（默认关：网关会话只显示用量；开启后对话内容只存本机，最多 7 天 / 256 MiB）。**先分析 magpie 怎么实现，再定本仓怎么落**；本文只做分析与差距评估，不含实施。
> 参照源码（本机）：`D:\_02_Hermes\AgentX\reference\magpie-main`
> - 后端：`internal/sessions/{sessions,carry,carry_convert,gateway,gateway_delete,raft,access}.go`、`internal/usage/gateway_sessions.go`、`internal/gateway/conversations.go`、`internal/gui/{sessions,sessions_manage}.go`、`internal/settings/settings.go`
> - 前端：`internal/gui/assets/plugins/sessions/client.js`、`internal/gui/assets/plugins/usage/page.js`、`internal/gui/assets/i18n.js`
> - 文档：`site/public/docs/zh/usage.html`（「每个会话花了多少」）、`privacy.html`（「记录网关对话」）
> 本仓对照：`src/v4/features/agent-sessions/manager/{SessionManagerPage,SessionItem}.tsx`、`crates/buddy-switch-core/src/modules/agent_sessions.rs`、`crates/buddy-switch-gateway/src/{logging,session_headers}.rs`、`crates/buddy-switch-core/src/modules/usage_stats*.rs`

## 0. 结论（先看这里）

截图红框里的三个东西不是同一层能力：**用量是数据**，**继续是已有行为的整理**，**换 Agent 继续是一次跨 Agent 的文件写入**；页顶的「记录网关对话」则是整页「经网关看到的会话」的开关前提。

| magpie 能力（截图） | 本质 | 本仓现状 | 判断 |
|:--|:--|:--|:--|
| 每会话用量：总 token / 费用 / 缓存 + 输入 · 输出 · 缓存明细（2.4M / $17.36 / 缓存 74M） | 读**会话文件自带的 usage**（Claude Code / Codex 等都会记）+ 网关用量按 `agent\|id` 归因；按有效价表折 USD；默认总 token 不含缓存，缓存单列 | `AgentSessionMeta` 只有 `model` / `messageCount` / `sizeBytes` 等，**没有任何 token / 费用字段**；用量页（cc 移植）是另一本账、按 message id 存，不按会话聚合 | **可先做**：从会话文件解析 usage，不依赖网关改动 |
| 「继续」 | 每个 Agent 一条官方恢复命令；有终端配置→在会话 cwd 新开终端执行，否则复制命令并提示「已复制」；只读（网关）会话不给 | 已有 `resumeCommand`（12 个 provider）+ `resumeAgentSessionInTerminal`，但 UI 是两个图标（▶ 终端 / 复制），没有统一的「继续」 | **小改**：一主一次两个入口，文案与会话 cwd 一致 |
| 「换 Agent 继续 ∨」 | 把当前会话转成另一个 Agent 的会话：原生接力（`omp --fork <file>`）或格式转换落盘（`internal/sessions/carry_convert.go`），再用目标 Agent 的恢复命令继续 | **完全没有**（无 carry / 转换模块，只有读） | **大**：需要写目标 Agent 的会话目录；建议后置、先限白名单 |
| 「记录网关对话」开关（7 天 / 256 MiB） | 网关请求**正文**默认不落盘；opt-in 后按会话把「输入 / 输出 / 工具调用与结果」写本机 `gateway-conversations/`，按 7 天与 256 MiB 清理，关闭 + 清除须确认 | 网关请求日志 `RequestMeta` 没有 session 字段，不存正文；无开关 | **分两期**：先把 session id 记进请求日志（只记 id，不记正文），正文录制属隐私决策 |
| 「经网关看到」的只读会话 | 只由网关用量台账 `agent\|id` 归并出的会话投影（有 id 才列）；与本机同键时本机为准；可删（只隐藏行 + 录下的正文进回收站，用量账本不动） | 无 | 依赖上一行的一期（session id 入账） |
| 回收站（删除会话可恢复） | 删除 = 移入 `trash/sessions/<agent>/<ts-hash>/` + manifest；可恢复 / 彻底删 / 清空；1 分钟内有活动的会话拒绝删 | 会话删除是 `fs::remove_file` **硬删**（Claude 连 `<stem>/` 附属目录一起清） | 中等；安全边界已有 `resolve_within_roots` |
| 读会话需同意 | 新装默认不读任何 Agent 的会话文件，会话页 / 设置里逐个允许（`Reads` 门） | 直接扫描 14 个 provider 目录 | 与本仓定位不同，**待拍板**是否引入 |

**建议的落地顺序（详见 §5）**：P1 每会话用量（纯读）→ P2 「继续」统一入口 + 回收站 → P3 网关按会话归因（session id 入日志）+「经网关看到」只读行 → P4 记录网关对话（隐私决策）→ P5 换 Agent 继续。

---

## 1. magpie 会话页的整体模型

**两类会话、一个合并键**（`internal/sessions/sessions.go` `Session` 结构、`internal/sessions/raft.go` `GatewayKeys`）：

1. **本机会话**：读各 Agent 自己的会话存储（每个 Agent 一个解析器），行里有标题、时间、模型、消息数、磁盘大小、用量三元组、恢复命令；`read_only` 的（如索引-only）不能续跑。
2. **网关会话**（`Gateway: true`，`external.go` / `usage/gateway_sessions.go`）：只从网关用量台账按 `(agent, session id)` 归并出来，**没有本机文件**，只有用量没有正文（除非开了正文录制）。
3. **合并规则**：`GatewayKeys(s)` 给出 `agent|id` 及别名（Raft→Pi、App 别名、副本 id、子代理 request id、ZCode 去 `sess_` 前缀）。同一键两边都有 → **本机为准，网关记录不再单独成行**，避免重复计。

**会话行的数据形状**（`Session`）：`Tokens{Input, Output, CacheRead, CacheWrite, CacheWrite1h}`、`Cost`（USD）、`Unpriced`（花了 token 但没价的模型数）、`Models[]`（每个模型各自的 Tokens/Cost/Priced）、`Whole`（把独立子会话也汇总进来）、`Resume`（恢复命令字符串）、`Carry[]`（可直接接力的目标与命令）。

**用量从哪来**（`usage.html`「每个会话花了多少」）：
- ① 会话文件里 Agent 自己记的 usage（比如 Claude Code / Codex 的 JSONL 每条消息带 usage）—— 允许读取该 Agent 后，**不经网关**的请求也计入；
- ② 网关台账按 `agent|id` 归因到的请求（`internal/usage` `Via` / `Vias` 按会话键索引）；
- 费用 = 各模型分项 token × **有效价表**（用户覆盖价优先于内置价）。没价的模型不计入费用并用 `↑` 标「部分模型没有价格」；
- **总 token 默认 = 输入 + 输出（不含缓存）**，缓存读写单列；全局有「含缓存 / 不含缓存」开关（`usageWithCache`）。截图的 `2.4M = 2.1M + 323K`、`缓存 74M` 单列，就是这个口径。

**权限门**（`internal/sessions/access.go`）：`Reads(agent)` 是唯一闸门 —— 新装默认**不读任何** Agent 的会话文件，用户在会话页同意或设置里允许后才读；缓存、单条读取也按它过滤。老用户（已有会话缓存）保持全读。

---

## 2. 截图红框：每会话用量

| 项 | magpie 做法（源码） |
|:--|:--|
| 行内展示 | `sessSpent(s)` 渲染：**总 token**（`usageTokens(u)` = 输入 + 输出；开了含缓存才加缓存读写）、**费用**（`fmtCost` 的 `$` 值，无价时提示）、**缓存**。截图是中文版：`2.4M  $17.36  缓存 74M`，下行明细 `输入 2.1M · 输出 323K · 缓存 74M`（i18n 键 `{a} cache` → 「缓存 {a}」） |
| 计算位置 | **后端一次算好**：解析会话文件时累计到 `Tokens` / `Models` / `Cost` / `Unpriced`；网关台账 `Vias` 再叠加；列表直接带出（前端不二次算）。前端公式：`tokensOf = input + output`、`cacheOf = cache_read + cache_write`、`usageTokens = tokensOf + (含缓存 ? cacheOf : 0)`（`assets/app.js` L16262、`plugins/usage/page.js` L1075–1076） |
| 效率 | 会话列表有缓存（`list_kept.go`、`cache_binary.go`）与追加写文件的尾部增量读取（`tail.go`）；大列表虚拟滚动。用量字段随行返回，不用逐行请求 |
| 费用口径 | 会话文件里的 usage 也按标价折算（不是用户实付）；价表可用户覆盖；缺价模型数量单列（`Unpriced`） |
| 子会话 | `Whole`：把会成为独立会话的子代理（如 Codex thread）汇总进来，`Tokens/Cost/Models` 本身保持「本会话自己」 |

**对本仓的意义**：workbuddy-switch 已有全部 14 个 provider 的扫描 / 解析器（`agent_sessions.rs` `providers()`），但 `scan_file` 出的 meta 里**没有 token / cost / cache**；同时本仓已有两套价表（核心 `pricing.rs`、用量页 `usage_stats_pricing.rs` + `usage_stats_model.rs` 的 `UsageStore`），可以用现成价表算 USD。**缺口不是算法，是「从会话文件里解析 usage 并带入 meta」**。

---

## 3. 截图红框：「继续」与「换 Agent 继续」

### 3.1 「继续」（resume）

- 每个会话有 `Resume`：`sessions.ResumeCommand(agent, id, cwd)`，由各 Agent 解析器给出（`claude --resume <id>`、`codex resume <id>`、`opencode -s <id>`…）。
- 前端 `sessResume(s)`：**填了终端**（`settings.sessionTerminal`）→ 新开终端、cd 到会话工作目录、以你的 shell 跑恢复命令（cwd 没留下时不会在错误目录里打开）；**没填终端**（自动）→ 复制命令到剪贴板，并提示已复制，不声称已在终端继续。
- 网关只读会话（`Gateway: true` / `ReadOnly`）没有 `Resume`，不给「继续」；提示条写明原因「在这台电脑上没有 Codex 文件，所以无法在这里继续」。
- 本仓现状：`agent_sessions.rs` `resume_command()` 已覆盖 claude / codex / gemini / opencode / kimi / codebuddy / copilot / pi / omp / grokbuild / mcode（+ agy CLI 槽位 `agy --conversation=<id>`），`zcode / dsh` 无稳定 CLI 契约返回 `None`；前端 `SessionItem` hover 时显示 ▶（仅当配置了 `launchTerminal`）与复制图标。**只差把两个入口收成一个「继续」按钮 + 次级菜单**，且 session 行高 56px 固定（虚拟列表），加用量与按钮要先调行高与列宽。

### 3.2 「换 Agent 继续」（carry）

`internal/sessions/carry.go` `Carries(s)` + `carry_convert.go` `convertsTo`：

1. **原生接力**（不改文件）：`pi` / `raft` / `cindy` 会话，若本机有 `omp` → `omp --fork <会话文件>`（`inFolder(cwd, ...)`）。
2. **格式转换**：`convertsTo` 表给出每个源 Agent 可转的目标（只列**本机已安装**的目标，`agentThere` 30s 缓存）：

| 源 | 可转目标（按展示顺序） |
|:--|:--|
| claude | codex / opencode / grok / pi / omp |
| codex | claude / opencode / grok / pi / omp |
| opencode | claude / codex / grok / pi / omp |
| grok | claude / codex / opencode / pi / omp |
| pi | claude / codex / opencode / grok（+ omp 原生接力） |
| omp | claude / codex / opencode / grok / pi |
| raft / cindy | claude / codex / opencode / grok / pi |
| qoder / qoder-cn | claude / codex / opencode / grok / pi / omp（只读源） |

3. **转换规则**（`carry_convert.go` 文件头）：用户 / 助手文本原样；shell 调用与结果映射成目标 Agent 的 shell 工具调用；其它工具调用 / 结果折成文本；用户发的图片尽量保留；**丢弃 reasoning / thinking**；不复制系统提示 / 摘要行；目标用自己的模型；`<synthetic>` 助手行不算用量；写进**目标 Agent 自己的会话存储**（因此也会出现在目标 Agent 的历史里）。
4. **幂等**：同源字节 → 同一目标会话（目标还在就返回同一个）。
5. **接口**：`POST /api/sessions/carry {agent,id,to,open}` → `sessions.CarryOver(s, to)` → 得到目标 `agent/id/command`；`open=true` 仅桌面且已配终端才允许，否则把命令给前端复制。
6. **错误边界**：未安装的目标不列出；不能转换 / 目标会话写失败要回滚半成品（见 `CarryOver` 失败路径）。

**对本仓的意义**：本仓 `agent_sessions_messages` 已经能把各 provider 归一成统一消息模型（`AgentSessionMessage`：role / content / blocks），做「转换成目标格式」的原料是齐的；缺的是**每个目标的写入器**与磁盘安全边界（写到 `~/.claude/projects/...` 这类目录是本仓最敏感的操作之一）。建议 P5 才做，且先只开 claude / codex / opencode 这几个格式明确的目标。

---

## 4. 页顶：「记录网关对话」与「经网关看到」的会话

### 4.1 闸门：`GatewayConversations`（默认关）

`internal/settings/settings.go`：
- `GatewayConversations bool`：**本机** opt-in 同意，只有 `SetGatewayConversations` 能改，别的保存不覆盖它；
- `GatewayKeepDays` / `GatewayKeepMB`：保留期与磁盘上限，`0` = 默认（**7 天 / 256 MiB**），`-1` = 不限；最大值 36500 天 / 1 TiB；这两个也是本机设置（不随同步走）。
- 开启前 UI 弹确认（写明：本机会保存输入、回复、工具结果）；关闭时可选「停止并清除已保存的对话」。
- **撤回收割**：`GatewayRecordingGeneration()` 录制代际号 —— 请求开始时记下代际，落盘前再校验（`SaveGatewayTurnGeneration`），所以「关闭清除 → 再打开」不能让 in-flight 的旧请求把数据写回来。

### 4.2 录什么、存哪、怎么清

- 录制在客户端面向的路径上包一层（`internal/gateway/conversations.go` `recordConversation`）：**在重试 / 协议转换之外**，所以重试不会变成重复的助手回复。
- 只录**客户端自己报了会话 id** 的请求（`sessionOf(r.Header)`：`X-Claude-Code-Session-Id` / `x-session-id` 等，取不到就不录 —— 不编造会话）；响应头回 `SessionHeader`。
- 内容：`conversationTurn(proto, input, output)` 解析成 `Part[]`（文本 / 工具调用 / 工具结果 / 图片），图片变 `[image]`（`leanImages` 先去 base64），单边正文上限 `8 MiB`（超了标记 `cut`），工具参数过 `redact.ScrubJSON` 脱敏。存 `GatewayTurn{Agent, Session, Time, Status, ...}`。
- 存储：`storeDir/gateway-conversations/<日期桶>/<sha256([agent,id])>/turns.jsonl`，0600 追加写。
- 清理：常驻小时任务 `PruneGatewayConversations(now)`：按 `GatewayKeepDays` 过期、按 `GatewayKeepMB` 从旧到新裁；关闭并清除时整目录清空；删掉（进回收站）的网关对话也按同一保留期过期。

### 4.3 「经网关看到」的只读会话（`Gateway: true`）

- 来源：`internal/usage/gateway_sessions.go` —— 从网关用量台账按「客户端报的 agent + session id」投影出会话；**没有 id 的请求不归到会话**；有 token 或有过响应才成行；标题取录到的首条用户输入，没有就是「未命名会话」。
- 只读：没有本机文件 → 不能「继续」/「换 Agent 继续」；可读正文（开了录制且在保留期内）。
- 删除语义（`sessions/gateway_delete.go`）：写 `gateway-sessions-hidden.json`（`{agent,id,last}`）按「不晚于 last 的请求」隐藏该行；录下的正文移到 `trash/sessions/gateway/`；**用量账本不动**（用量页总额不变）；之后同一 id 再有新请求会重新列出来；1 分钟内还有请求的视为仍在进行，拒绝删除（`ErrActive`）。
- 删除本机会话时，`hideGateway(keys, at)` 同时把它的网关投影隐藏；回收站恢复时再 `unhideGateway`，避免「本机文件删了，网关行顶上来」。

### 4.4 本仓现状（差距）

- `crates/buddy-switch-gateway/src/logging.rs` `RequestMeta`：`endpoint/region/account/model/status/…/promptTokens/completionTokens/cachedTokens/credit/keyId/traceId` —— **没有会话标识**；`to_value()` 是固定键集合。
- `session_headers.rs` 已有从 header / body 提取**粘性会话键**的能力（`x-claude-code-session-id`、`x-session-id`、body `session_id` 等），用于选号粘性；**但没有写进日志**。
- 无正文录制、无网关会话投影、无隐藏清单。
- 也就是说：截图这一块的**数据前提在本仓还不存在** —— 不是补一个开关，而是要先在网关的用量 / 请求日志里**按请求记下 `(sessionAgent, sessionId)`**（只记 id，不记正文，不进任何导出）。

---

## 5. 建议分期与待拍板

| 期 | 内容 | 依据 / 依赖 | 工作量感 |
|:--|:--|:--|:--|
| **P1** | 会话行用量：解析各 provider 会话文件的 usage（input/output/cacheRead/cacheWrite）→ `AgentSessionMeta` 带 `tokens` / `cost` / `cached` / `unpriced`；用现有价表（`usage_stats_pricing`）折 USD；行内 `2.4M · $17.36 · 缓存 74M` + 明细；总 token 口径「不含缓存」默认 | 纯读，不动网关；`agent_sessions.rs` 各 `scan_file` + `pricing` | 中（14 个 provider 里先做有 usage 字段的：claude / codex / gemini / pi / omp / opencode…） |
| **P2** | 「继续」统一入口（有终端→开终端，否则复制命令并提示）；会话删除改**回收站**（移入 `trash/sessions/` + manifest，恢复 / 彻底删 / 清空；活跃会话拒绝删） | 复用 `resume_command` / `resumeAgentSessionInTerminal` / `resolve_within_roots` | 小–中 |
| **P3** | 网关请求记 `(agent, sessionId)`（仅 id）→ 用量账本按会话归并 → 会话页出现「经网关看到」只读行（同键本机优先；可删除=隐藏）；行内用量合并两边 | `logging.rs` `RequestMeta` 增字段 + `session_headers.rs` 抽取复用 + 新 `gateway_sessions` 聚合 | 中 |
| **P4** | 「记录网关对话」：opt-in 开关 + 确认 + 保留期 / 上限（默认 7 天 / 256 MiB）+ 录制 + 清理 + 清除；读正文 | 隐私决策；本仓加密 / 备份边界（录制不进导出 / 备份） | 中–大 |
| **P5** | 「换 Agent 继续」：统一消息 → 目标格式写入器 + 已安装探测 + 转换落盘 + 恢复命令；先限 claude / codex / opencode 等白名单 | 需先定「写别的 Agent 会话目录」的授权与回滚 | 大 |

**待拍板（拍完再出实施计划）**：

1. **本轮范围**：只做红框（P1 用量 + P2「继续」+ P5 换 Agent），还是连页顶「记录网关对话」与回收站一起？
2. **用量口径**：每会话用量只算本机会话文件，还是同时把「经网关的请求」按会话合并（需 P3）？价表用哪本（`usage_stats_pricing` 覆盖价 vs 核心 `pricing.rs`）？
3. **换 Agent 继续**：首期允许写到哪些 Agent 的会话目录？（只开 1–2 个目标更稳）
4. **记录网关对话**：做不做？保留期 / 上限是否沿用 7 天 / 256 MiB？是否沿用「默认关 + 开启前确认 + 只存本机、不进备份导出」？
5. **同意门**：是否引入「新装默认不读任何 Agent 会话文件，先允许再读」（本仓目前直接读 14 个 provider）？
6. **回收站**：会话删除是否改为可恢复（含清空 / 彻底删除的二次确认）？

---

## 6. 附：关键 magpie 文件速查

| 主题 | 文件 |
|:--|:--|
| 会话模型 / Tokens / Cost / Resume / Carry | `internal/sessions/sessions.go`（`Session`、`Tokens`、`Model`）、`carry.go`（`Carries`、`CarryOver`） |
| 转换矩阵与转换规则 | `internal/sessions/carry_convert.go`（`convertsTo`、转换说明头注释） |
| 网关会话合并键 | `internal/sessions/raft.go`（`GatewayKeys`、`requestIDs`） |
| 网关对话录制 / 保留 / 清除 | `internal/gateway/conversations.go`、`internal/sessions/gateway.go`（`SetGatewayRecording`、`PruneGatewayConversations`）、`internal/settings/settings.go`（`GatewayConversations` / `GatewayKeepDays` / `GatewayKeepMB`） |
| 网关会话投影 | `internal/usage/gateway_sessions.go` |
| 网关会话删除 / 隐藏 / 回收站 | `internal/sessions/gateway_delete.go` |
| 读取同意门 | `internal/sessions/access.go` |
| 会话页接口与终端续跑 | `internal/gui/sessions.go`（`GET /api/sessions/overview`、`POST /api/sessions/terminal`、`POST /api/sessions/carry`、`POST /api/sessions/recording`）、`internal/gui/sessions_manage.go`（`GET /api/sessions/manage`、`POST /api/sessions/delete|restore|purge`） |
| 前端行渲染与用量 | `internal/gui/assets/plugins/sessions/client.js`（`sessResume`、`carryOver`）、`internal/gui/assets/plugins/usage/page.js`（`sessSpent`、`usageTokens`、`sessCost`） |
| 对外说明 | `site/public/docs/zh/usage.html`（每个会话花了多少）、`privacy.html`（记录网关对话） |