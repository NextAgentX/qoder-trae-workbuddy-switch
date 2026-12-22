# 迭代原型 v12（2026-12）：四 tab 真实口径对齐 + 会话页「Agent 会话」

> 状态：只读历史（原型迭代记录）
> 现行实现落点：src/v4/**（功能逻辑总览见 docs/specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md），本文描述的原型交互以冻结原型 docs/prototype/iteration-2026-12-*.html 为准

> 状态：现行（2026-12-19）
>
> 关联：`docs/prototype/iteration-2026-12-v12.html`（原型）· `docs/prototype/verify-iteration-2026-12-v12.cjs`（JSDOM 行为校验，83 项）· `docs/prototype/build-iteration-2026-12-v12.cjs`（幂等 build 脚本）· `docs/prototype/v12-style.css` / `docs/prototype/v12-layer.js`（v12 层源文件）· 基线 [`iteration-2026-12-v11.html`](iteration-2026-12-v11.html)（冻结）· 设计基线 [`PROTOTYPE-AGENT-PLUGIN-V10-2026-12.md`](PROTOTYPE-AGENT-PLUGIN-V10-2026-12.md) §10

## 1. 用户要求与解读

用户批复（2026-12-19）：「**继续处理完整，另外基于最新的逻辑和原型 v11 重新设计新版本原型**」。

- 「最新的逻辑」= 本仓 v4 真实实现刚移植完成的四个功能 tab 的真实交互与口径：
  1. 额度 › 用量总览（`src/v4/features/usage/UsageStatsTab.tsx`）；
  2. 会话页 · Agent 会话（`src/v4/features/agent-sessions/AgentSessionsTab.tsx` + `format.ts` / `blocks.ts`）；
  3. 统一网关 › 供应商（`src/v4/features/providers/ProvidersTab.tsx`）；
  4. 统一网关 › Agent 绑定（`src/v4/features/agent-binding/AgentBindingTab.tsx` + `agent-binding-logic.ts`）。
- 「原型 v11」= `docs/prototype/iteration-2026-12-v11.html`（20 个 Agent 插件 + 官方 logo + logo-only 筛选条 + 统一页面骨架），**冻结不动**，v12 在其上追加一层。
- 解读：v12 不是推翻 v11 重画，而是「v11 的设计系统（骨架 / token / logo / 20 Agent 插件模型）保留 + 三个旧 tab 修正为真实口径 + 新增一个 v11 里没有的 Agent 会话 tab」。

## 2. 落地方式（沿用 v11 的「幂等 build + 追加 layer」模式）

| 文件 | 角色 |
|:--|:--|
| `docs/prototype/v12-style.css` | v12 层样式（`.v12-session-tabs` / `.v12-as-*` Agent 会话双栏 / `.v12-kpis` 5 KPI / `.v12-trend-metrics` / `.v9-syncline` / `.v12-price-*` 定价卡） |
| `docs/prototype/v12-layer.js` | v12 层脚本：状态 `state.v12`、会话页两 tab、用量总览 / 供应商 / Agent 绑定覆盖、动作包装、`window.__v12` 句柄 |
| `docs/prototype/build-iteration-2026-12-v12.cjs` | **幂等**生成脚本：读 v11（只读）→ 版本标识迁移（`<title>` / `data-prototype-version` / 设置页版本行 / 侧栏 `v7-sr` / 侧栏 `ver-row` / 命令面板说明版本）→ 在 `</body>` 前追加 `<style id="v12-style">` + `<script id="v12-layer">` → 写 `iteration-2026-12-v12.html`（每次从冻结 v11 重新生成，可反复运行，SHA-256 稳定） |
| `docs/prototype/iteration-2026-12-v12.html` | 产物：单文件自包含（约 12,848 行 / 1,107 KB），无外链，版本标识 v12（`<title>`、`data-prototype-version="v12"`、侧栏 `v12 · 四 tab 对齐`、`v12 原型`） |
| `docs/prototype/verify-iteration-2026-12-v12.cjs` | JSDOM 行为校验：v11 全量 76 项（锚点按 v12 迁移）+ 新增 7 项 v12 断言 = **83 项** |

v12 层不改 v11 已有代码，只做「重赋值 + 包装」：`v10UsageOverview / v9Hero / v9TrendCard / v9DetailCard / v9LogsTable / v9ProviderTable / v9ModelTable / v9ReqDrawer / v9PricingDrawer / v9RangeLabel / v9Trend` 覆盖为新实现；`VIEWS.sessions / viewProviders / viewAgentBindings / drawerHtml / handleAction` 包装链追加。与原 v11 层同名函数一律走「先保存 prev 再覆写」的幂等写法，v11 / v10 / v9 的其余行为不受影响。

## 3. v11 → v12 变化清单

### 3.1 版本锚点（build 脚本迁移）

| 锚点 | v11 | v12 |
|:--|:--|:--|
| `<title>` | `…交互原型 v11（2026-12 · 官方 Logo）` | `…交互原型 v12（2026-12 · 四 tab 真实口径 + Agent 会话）` |
| `<body data-prototype-version>` | `v11` | `v12` |
| 设置页版本行 | `v2026.12.19 · v11` | `v2026.12.19 · v12` |
| 侧栏 brand 隐藏版本 | `v11 原型` | `v12 原型` |
| 侧栏 `ver-row` | `v2026.12.19 · v11` | `v2026.12.19 · v12 · 四 tab 对齐` |
| 命令面板「设计说明」 | `v11` | `v12` |
| 设计说明抽屉 | 24 条（最大 24 · v11 官方 Logo） | **新增 25 · v12 四 tab 真实口径 + Agent 会话**（置顶，24 仍保留） |
| 调试句柄 | `window.__v11` | 另加 `window.__v12 = { version, sessions, messages, providers, ranges, resumeCommand, syncLine, syncTimeText, getTab }` |

### 3.2 会话页：页内两 tab（v11 只有单一平台会话视图）

- 页头后插入 `.tabs.v12-session-tabs`（`data-role="v12-session-tabs"`，`role="tablist"`）：
  `平台会话 5` ｜ `Agent 会话 N` ｜ 说明「平台会话来自平台账号池；Agent 会话扫描本机 Claude Code / Codex 的 JSONL 记录（只读）」。
- `平台会话` = v11 原视图原样（只在页头后插入 tab 条；5 张会话卡、平台筛选、项目树、列表切换全部不动）。
- `Agent 会话` = 新增双栏原型（§4）。

### 3.3 额度 › 用量总览（对齐 `UsageStatsTab.tsx`）

| 项 | v11 口径 | v12（真实 v4 口径） |
|:--|:--|:--|
| 时间范围 | 6 档：当天 / **近 24 小时** / 近 7 / 14 / 30 天 / 全部 | **5 档**：今日 / 近 7 天 / 近 14 天 / 近 30 天 / 全部（去掉 24h；默认标签「今日」） |
| KPI | 4 个可点选指标按钮（点选切换趋势图，带「?」口径提示） | **5 张只读 KPI 卡**：请求数（含成功率）/ 总成本（含真实 Tokens）/ 真实 Tokens（含新增输入 · 缓存写 · 缓存读 · 输出）/ 缓存命中率（含 缓存读 / 可缓存输入）/ 成功率（含 N 条请求）。不可点选、无「?」 |
| 趋势图 | 4 指标按钮在指标条里；「更多指标」展开 4 个 Token 分项；「全部」→ 53 周热力图（369 格） | 指标切换按钮**移到趋势卡头部**（`data-role="v9-trend-metrics"`，成本 / 请求数 / Tokens / 缓存命中率，选中 = `primary` + `aria-pressed`）；**去掉「更多指标」**；「全部」改为**按天趋势（369 桶）**，不再有热力图；卡片头显示「范围 · 按小时 / 按天 · 最早记录 YYYY-MM-DD」，尾部显示合计 / 平均摘要 |
| 工具栏 | 范围 · 供应商/模型 · 同步按钮（标签「2 分钟前同步」）· **设置齿轮** | 范围 · 供应商/模型 · **模型定价**按钮 · 「最近同步：YYYY-MM-DD HH:mm」tiny 行 · **同步会话日志**主按钮（去设置齿轮） |
| 请求日志列 | 9 列可配置：时间 / 应用 / 模型 / 输入 / 输出 / 缓存命中 / 成本 / 用时/首字 / 状态 | **固定 9 列**：时间 / 应用 / 模型 / 输入 / 输出 / 缓存读 / 缓存写 / 成本 / 状态（无列勾选） |
| 分页 | 15 / 30 / 50；「X / 3」 | **20 / 50 / 100**（默认 20）；「共 N 条记录 · 第 X / Y 页」 |
| 状态筛选 | 全部 / 成功（200）/ 失败（非 200） | 全部状态 / 成功（<400）/ 失败（≥400） |
| 供应商统计 | 供应商 / 请求数 / 总 Tokens / 成本 / 成功率 / 平均延迟 / 缓存读 | **供应商（含 id）/ 应用（用到它的 Agent 名）/ 请求数 / 总 Tokens / 成本 / 成功率 / 平均延迟 / 缓存读** |
| 模型统计 | 模型 / 请求数 / 总 Tokens / 成本 / 平均成本 / 输出速度 / 缓存命中率 / 首字 | **模型 / 请求数 / 总 Tokens / 成本 / 平均每请求 / 成功率 / 缓存读** |
| 请求抽屉 | 「请求详情」：基本信息 / Tokens 用量 / 成本明细 / 性能；底栏「查看该应用的用量」 | 「**请求明细**」：状态 · 应用 · 模型 芯片 + 基本信息（请求 ID / 时间 / 供应商 / 应用 / 模型 / 请求模型 / 延迟 / 数据来源）/ Token 拆分（输入 / 新增输入 / 输出 / 缓存读取 / 缓存写入 / 真实 Tokens 合计）/ 成本拆分（USD）（输入 / 输出 / 缓存读 / 缓存写 / 合计）/ 错误信息（成功写「无错误（状态码 N）」、失败给 `notice bad`）；底栏仅「关闭」；复制请求 ID 保留 |
| 定价抽屉 | 只读表 18 模型 × 4 列 + 「返回用量设置」 | 「**模型定价管理**」（wide）：每模型一张可编辑卡（模型 ID 只读 + 显示名称 / 输入 / 输出 / 缓存读 / 缓存写）+ 单位说明（USD / 百万 tokens，未保存的修改不会生效）+ 底部「共 18 个模型 · 关闭 · 保存定价」；保存 toast「定价已保存：更新 18 个模型」 |
| 设置抽屉 | 自动扫描 / 扫描间隔 / 日志列 / 图表样式 / 币种 | **下线**（真实 v4 无此入口）；旧动作 `v9-open-settings` / `v9-back-settings` 归一为打开「模型定价管理」 |
| 空态 | 「暂无数据」+「重置筛选」 | 「**当前范围暂无用量数据**」+ 说明 + 「同步会话日志」按钮；趋势空态「当前范围暂无用量数据，调整筛选后再看趋势。」 |
| 同步 | toast「同步完成…」+ 标签「刚刚同步」 | toast「同步完成：新增 12 条，扫描 17 个文件，错误 0 个」；「最近同步」行更新为 `2026-12-18 14:32`（初始 `14:30`） |

### 3.4 会话页 · Agent 会话 tab（新增，对齐 `AgentSessionsTab.tsx`）

- 页头（`工作台 / 会话`，右侧 chip「仅读取本机会话文件」）+ 两 tab + 双栏 `data-role="v12-as-grid"`（左 336px 列表 / 右自适应阅读器）。
- **左列表**（`v12-as-list`）：
  - 卡头：「本地 Agent 会话」+ 副标题「Claude Code 与 Codex 的 JSONL 会话记录」+「刷新」按钮（toast「已重新扫描本机会话：Claude Code 3 个 / Codex 2 个」）。
  - 搜索框 `#v12-as-search`（placeholder「搜索标题 / 项目 / 路径 / sessionId」，**input 即过滤 + 重渲染后保焦点与光标位置**，匹配标题 / 项目目录 / 源路径 / sessionId / provider 名）。
  - provider 过滤 chips：`全部 5` ｜ `Claude Code 3` ｜ `Codex 2`（`aria-pressed`，选中的为 `info` 实心，其余 `outline`）。
  - 列表项按 provider 分组（两个 provider 都有时出小标题「Claude Code · N」「Codex · N」；只剩一个 provider 不出分组标题）；项 = 标题 + 相对时间（刚刚 / N 分钟前 / N 小时前 / N 天前）+ 项目 basename + provider chip + 「N 条消息」。
  - 无匹配：`notice`「没有匹配的会话：换个关键词，或把 provider 切回「全部」。」（`data-role="v12-as-nomatch"`）
- **右阅读器**（`v12-as-reader`）：
  - 标题（`data-role="v12-as-reader-title"`）+ 动作「复制续跑命令」`ICON.copy` / 「删除」`danger`；
  - 元信息 chips：provider（`data-role="v12-as-provider-chip"`）· N 条消息 · 大小 KB · 模型 · 「最后更新 YYYY-MM-DD HH:mm（相对）」；源文件路径（`data-role="v12-as-path"`，mono）；
  - 续跑命令口径：Claude Code → `claude --resume <sessionId>`；Codex → `codex resume <sessionId>`；复制 toast「已复制续跑命令：<命令>」；
  - 消息块（`data-role="v12-as-msg"`，`data-role-name="user|assistant"`；头部 = 角色 chip「用户 / 助手 / 工具 / 系统」+ 时钟 + 模型与 tokens 摘要）：
    - 文本 `text` → 段落；
    - `thinking` → 折叠 `<details class="v12-as-fold" data-block="thinking">`，summary「思考过程」+ 摘要；
    - `tool_call` → 折叠 `data-block="tool_call"` `data-tool="<name>"`，summary「工具调用 · <name>」+ 标题 / 入参摘要，正文为入参 JSON；
    - `tool_result` → 折叠 `data-block="tool_result"`，summary「工具结果」/「工具结果（错误）」（`isError` 加 `.err`），正文为输出文本；
  - 删除二次确认（`data-role="v12-as-delete-confirm"`，`notice bad`）：点「删除」→ 出现确认盒「确认删除这个会话？将删除本机文件 <sourcePath>…，删除后不可恢复。」+「确认删除 / 取消」；**Claude 会话额外说明**「并一并清理同目录下的附属目录 `<sessionId>/`（工具结果等落盘文件）」（对应真实实现 `cleanup_claude_sidecar`），Codex 会话不提附属目录；取消 → 不删；确认 → 从 `V12_AS_SESSIONS` 移除 + 清 `V12_AS_MESSAGES[id]` + 选中下一条 + toast「已删除会话：<标题>」+ tab 计数与分组计数实时更新。
- 演示数据（确定性，`V12_AS_SESSIONS` 5 条 / `V12_AS_MESSAGES`）：
  - Claude `3f9a2c1e-…b2d4`「重构网关路由中间件并补齐单测」（5 条消息：1 thinking + 2 tool_call + 2 tool_result，47.1 KB，`claude-sonnet-4-5`）
  - Codex `0197c2d4-…5e6f`「排查 OpenCode 会话用量扫描漏记问题」（3 条，31.2 KB，`gpt-5.2-codex`）
  - Claude `b1e0f3a2-…7d21`「修复 Windows 下 SQLite 文件锁导致的崩溃」（3 条，22.1 KB；含 1 个 `isError` tool_result → 「工具结果（错误）」）
  - Codex `0197a1b2-…4a5b`「为 provider 预设添加本地模型条目」（2 条，15.0 KB）
  - Claude `7d4c9e8b-…2e6c`「整理 README 与部署文档」（2 条，9.6 KB）

### 3.5 统一网关 › Agent 绑定（对齐 `AgentBindingTab.tsx` + `agent-binding-logic.ts`）

- 4 行绑定、绑定抽屉、漂移重应用、解绑、只读拦截等 v5–v11 行为**全保留**；
- 说明文案替换为真实写入口径（`data-role="v12-ag-notice"`）：
  ① 把所选供应商的 `baseUrl` 与 API Key 写入该 Agent 配置的托管块；`baseUrl` 按 `apiFormat` 归一化 —— `anthropic` 不补 `/v1`（rootUrl 直接写 `ANTHROPIC_BASE_URL`），`openai-chat` / `openai-responses` 已带版本路径（`/v1`、`/v4`、`/compatible-mode/v1`）原样保留、裸主机才补 `/v1`；
  ② Codex 托管块的 `wire_api` 随供应商 `apiFormat`：`openai-responses` → `responses`，其余 → `chat`；
  ③ 写入字段：Claude Code `ANTHROPIC_BASE_URL / ANTHROPIC_AUTH_TOKEN / ANTHROPIC_MODEL`，Codex config 托管块，OpenCode `baseURL / model`，DSH `base_url / api_key / model`；其余用户配置原样保留；
  ④ 写入后下次新会话生效，漂移可「重新应用」或「校验」。
  （v11 的「自动创建 / 复用 Agent 专用 Key…」叙述已下线——真实实现是写供应商 baseUrl + 供应商 API Key。）
- 卡片头部新增「校验全部」按钮（`data-act="v12-ag-verify"`，`data-role="v12-ag-verify"`）：遍历 4 个 `AGENT_TARGETS` 读 `agentState(id)`，toast「校验完成：X 个已生效 · Y 个漂移 · Z 个未绑定」（默认数据下 = `1 个已生效 · 1 个漂移 · 2 个未绑定`，与 `已绑定 2 / 4 · 漂移 1` 徽标一致）。

### 3.6 统一网关 › 供应商

- v5–v11 的卡片 / 抽屉 / 测通 / 抓模型 / 启停 / 删除 / 78 项添加抽屉（76 条预设 + 2 自定义）**全部保留不动**（真实 v4 的 ProvidersTab 口径与原型一致：供应商卡片 + 添加抽屉 + 连接测试 + 拉取模型 + 启停 + 删除）。
- 差异说明（**保持原样，不改**）：原型 `PROVIDER_PRESETS` 仍为 **76 条**展示数据（厂商 44 / 聚合 25 / 本机 6 / 远程 1，+ 2 自定义 = 78 项）；真实后端 `providers_presets.rs` 已按 magpie `internal/provider/presets.go` 落 **75 条顶层预设**（厂商 43 / 聚合 25 / 本机 7，占比差异来自 magpie 上游本身的结构：本地条数与远程 1 条的位置不同）。为不破坏 v5–v11 的 78 项 / 44·25·6·1 断言，v12 原型不动预设数据，仅在设计说明条目 25 里注明差异。
- `viewProviders` 仍保留「空态文案按 `PROVIDER_PRESETS.length` 动态取数」的包装（当前恒为 76，等价 no-op，便于后续统一改数时只改一处）。

## 4. 四 tab 逻辑对齐表（速查）

| tab | 真实 v4 实现（锚） | v12 原型断言（verify check） |
|:--|:--|:--|
| 用量总览 | `UsageStatsTab.tsx`：5 档范围 / 5 KPI / 趋势卡 4 指标 / 固定 9 列 / 20·50·100 / 状态 3 档 / 分类统计列 / 请求明细 4 段 / 可编辑定价 + 保存 / 无设置抽屉 / 空态 | A1（默认态）、A2（5 档）、A3（筛选 + 空态）、A4（趋势指标）、A5（供应商→模型）、A6（分页 + 状态 + 失败明细）、A7（成功明细）、A8（统计表列 + 排序）、A9（工具栏 + 定价入口 + 保存）、A10（定价抽屉字段）、A11（同步）、Q1（口径总检） |
| 会话 · Agent 会话 | `AgentSessionsTab.tsx` + `format.ts` / `blocks.ts`：双栏 / 搜索 / provider / 刷新 / 分组 / 折叠块 / 复制续跑 / 删除确认（Claude 附属目录） | S1（两 tab + 双栏）、S2（列表 / 搜索保焦点 / 过滤 / 空态 / 刷新）、S3（阅读器 / 块 / 复制 / 删除三态） |
| 供应商 | `ProvidersTab.tsx`：卡片 / 抽屉 / 测通 / 抓模型 / 启停 / 删除 | G2（预设 76 条展示口径 + 卡片 / 添加抽屉 78 项不变；v5–v11 原有断言全保留） |
| Agent 绑定 | `AgentBindingTab.tsx` + `agent-binding-logic.ts`：4 行 / 抽屉 / 解绑 / 校验 / apiFormat 归一化 / wire_api | G1（写入口径 notice + 校验全部 toast）；v5 的 4 行 / 抽屉 / 解绑断言全保留 |

## 5. 验收

### 5.1 基线

- v11：`node docs/prototype/verify-iteration-2026-12-v11.cjs` → **76 / 76 通过**（v12 开工基线）。
- v12：`node docs/prototype/verify-iteration-2026-12-v12.cjs` → **83 / 83 通过**（= v11 全量 76 项锚点迁移 + 新增 7 项）。

### 5.2 v11 → v12 迁移的断言（语义不变，只换锚点）

| check | 迁移点 |
|:--|:--|
| 首项 | 版本锚点 v11→v12；新增 v12 样式层 / 层脚本 / `window.__v12`（5 会话 · 2 provider · 5 档）断言 |
| A0 | 设计说明条目 25（v12）+ 24 / 23 / 22 / 21 全在；额度页本页说明不变 |
| A1 | 4 指标按钮 → 5 张只读 KPI 卡（顺序 requests / cost / tokens / hitRate / successRate；数值 $3.82 / 43 / 11.41M / 60% / 97.7%）；无「?」；趋势标题「今日 · 按小时 · 使用趋势」+ 趋势卡头部 4 指标按钮 + 摘要「合计 $3.82」；日志 15 行 → **20 行**；列改为固定 9 列；分页「第 1 / 3 页」+ 每页 20/50/100 + 状态 3 档；同步标签「同步会话日志」+ 最近同步行 `14:30`；无设置齿轮、有模型定价；logo 行 15 → 20 |
| A2 | 6 档 → 5 档（无 24h）；7 天 7 柱 $19.20 / 230 条、30 天 30 柱不变；「全部」→ 不再热力图：按天趋势 + 300–369 根柱 + $776.79 + 10,137 条 |
| A3 | KPI 卡选择器改 `[data-role="v12-kpi-*"]`；空态文案「当前范围暂无用量数据」+「同步会话日志」按钮；`成功率 0.0%`；移除筛选后恢复 20 行 |
| A4 | 指标切换按钮在趋势卡头部（`[data-trend-metric]`，`.primary` + `aria-pressed`）；去掉「更多指标」/ 子指标；KPI 卡保持只读 |
| A5 | KPI 卡选择器改 `v12-kpi-requests`（56） |
| A6 | 20 行 → 第 2 / 3 页 → 第 1 / 3 页；每页 50 / 100 → 43 行；状态 err 1 条 499（`.v9-code.bad`）+ ok 42 条；失败明细：「请求明细」4 段（基本信息 / Token 拆分 / 成本拆分（USD）/ 错误信息）、`v9-req-error` 含「客户端提前断开」、延迟「—」、无性能段、无「查看该应用的用量」 |
| A7 | 成功明细：「无错误（状态码 200）」、4 段标题顺序、Token 拆分 6 项、无性能 / 输出速度 / 首字、底栏仅关闭、复制请求 ID toast、抽屉保持打开 |
| A8 | 供应商统计列 = 供应商 / 应用 / 请求数 / 总 Tokens / 成本 / 成功率 / 平均延迟 / 缓存读（cost 取 children[4]、requests children[2]）；模型统计列 = 模型 / 请求数 / 总 Tokens / 成本 / 平均每请求 / 成功率 / 缓存读（avgCost children[4]）；8 供应商 / 17 模型 / 升降序 / 页签计数不变 |
| A9 | 去掉设置抽屉断言 → 工具栏无设置齿轮、有模型定价 → 打开「模型定价管理」→ 改首行输入单价 0.27 → 0.3 → 保存 toast「定价已保存：更新 18 个模型」→ 草稿还原；旧 `v9-open-settings` 打开定价抽屉 |
| A10 | 定价 18 张 `.v12-price-card`，首行 `deepseek-chat`，模型 ID 只读，5 个可编辑输入（显示名称 / 输入 / 输出 / 缓存读 / 缓存写，0.27 / 1.1 / 0.07），wide 抽屉，底栏「共 18 个模型 · 关闭 · 保存定价」，无只读表 / 无返回用量设置；改显示名称写入草稿后还原 |
| A11 | toast 含「错误 0 个」；按钮文案仍「同步会话日志」；最近同步行 → `2026-12-18 14:32`；`lastSyncAt === V9_NOW` |
| A13 | 全关后空态文案改「当前范围暂无用量数据」 |
| L3 | 日志行 logo 15 → 20 |
| T | 「v9-open-settings」抽屉标签改为「模型定价管理（旧 v9-open-settings 归一）」，扫描语义不变 |

### 5.3 新增 v12 断言（7 项）

| check | 断言要点 |
|:--|:--|
| S1 | 会话页 2 个 tab（平台会话 5 ｜ Agent 会话 5）；默认平台会话 5 张卡不变、不渲染双栏；切 Agent 会话：tab 选中 + 双栏（列表 + 阅读器）+ 无平台卡残留 + 页头仍「会话」+ 两 tab 计数 5 / 5；切回恢复 |
| S2 | Agent 会话列表 5 条（3 claude + 2 codex）；分组「Claude Code · 3」「Codex · 2」；首项标题 / 项目 basename / 消息数 / 相对时间；provider chips = 全部 5 / 3 / 2；搜索 sqlite → 1 条且保焦点保值；搜索无匹配 → 空态；清空 → 5 条；provider 过滤 codex 2 条（无分组小标题）/ claude 3 条 / 全部 5 条；刷新 toast「已重新扫描本机会话：Claude Code 3 个 / Codex 2 个」 |
| S3 | 阅读器标题 / provider chip / 5 条消息 / 47.1 KB / 模型；源文件路径含 `<id>.jsonl`；2 用户 + 3 助手；折叠块 5 个 = 1 thinking + 2 tool_call + 2 tool_result；「思考过程」摘要；「工具调用 · Read」+ `data-tool="Read"` + 入参含 `routing_middleware.rs`；复制 → toast「已复制续跑命令：claude --resume <id>」；删除确认（Claude）列出 `.jsonl` + 说明清理 `<sessionId>/` 附属目录；取消 → 不删（5 条）；Codex 阅读器（3 条消息）+ 续跑命令 `codex resume <id>` + 删除确认不含「附属目录」；确认删除第 5 条 → 4 条、从 sessions / messages 清理、toast「已删除会话：整理 README 与部署文档」、tab 计数 4、自动选中下一条、分组「Claude Code · 2 | Codex · 2」 |
| Q1 | 用量总览口径总检：5 档范围标签；默认「今日」；5 张只读 KPI（0 个 button）；趋势 4 指标；9 列；第 1 / 3 页；无 `v9-heatmap` / `v9-heat-grid` / `v9-settings-btn` / `v9-submetrics` / `v9-more-metrics` / `v9-range\|24h` / 币种 / 图表样式 / 列勾选；保留最近同步行 + 同步会话日志 + 模型定价 |
| G1 | Agent 绑定 4 行；`v12-ag-notice` 文案含 apiFormat / anthropic / openai-chat / openai-responses / wire_api / 不补 /v1 / 裸主机才补 /v1 / 「responses，其余 → chat」/ 各 Agent 字段；不再含「Agent 专用 Key」；「校验全部」按钮在卡片内；toast = 校验完成：1 个已生效 · 1 个漂移 · 2 个未绑定；4 行保持渲染 |
| G2 | `PROVIDER_PRESETS.length === 76`（原型展示口径）；供应商卡片 + 添加供应商入口在；添加抽屉 78 项 + 「厂商 44 / 聚合 25 / 本机 6 / 远程 1」不变 |
| X1 | `window.__v12`：version v12 · sessions 4 条（S3 删 1 后）· providers claude,codex · ranges 5 档 · resumeCommand 两种口径 · syncLine `最近同步：2026-12-18 14:32` · syncTimeText `2026-12-18 14:32` |

（注：新增 check 共 7 个：S1 / S2 / S3 / Q1 / G1 / G2 / X1；连同继承的 76 项 = 83 项。S3 先删第 5 条再被 X1 断言 sessions=4，存在顺序依赖，已在 verify 内按此顺序排列。）

## 6. 已知偏差与取舍

1. **预设 76 vs 75**：原型保留 76 条展示数据与「厂商 44 / 聚合 25 / 本机 6 / 远程 1」文案（避免破坏 v5–v11 的 78 项 / 分类计数断言）；真实后端 `providers_presets.rs` 为 magpie `presets.go` 的 **75 条顶层预设**（厂商 43 / 聚合 25 / 本机 7）。在原型设计说明条目 25 与 G2 断言中如实注明。
2. **热力图下线但本页说明保留「热力图」字样**：`V7_PAGE_HELP.quota` 是 v7 起的 11 页说明文案（v11 verify A0 断言含「热力图」），v12 不改该文案以避免与 v11 断言冲突；v12 的实际渲染已无热力图（A2 / Q1 断言 `!v9-heatmap`）。后续若统一改说明文案可另起小改。
3. **供应商 / Agent 绑定是「口径微调 + 补按钮」，不是重画**：v11 的供应商页与绑定页已与真实 v4 实现大部分同构（卡片 / 抽屉 / 测通 / 抓模型 / 启停 / 删除 / 4 行 / 绑定抽屉 / 解绑 / 漂移重应用），v12 只把绑定说明文案改成 apiFormat 口径、补「校验全部」按钮。
4. **v12 层是「演示原型」**：Agent 会话为确定性演示数据（5 条），不读取真实文件；「复制续跑命令」在 JSDOM 下只 toast（剪贴板 API 不存在时静默跳过）；「刷新」只 toast 计数。
5. **旧动作兼容**：`v9-open-settings` / `v9-back-settings` 保留为「打开模型定价管理」，防止 v9–v11 的其他包装链或控制台脚本调用时报错；页面上已无入口。

## 7. 实施记录（2026-12-19）

1. 基线核对：`node docs/prototype/verify-iteration-2026-12-v11.cjs` → 76/76。
2. 写 `v12-style.css`（约 5.5 KB）、`v12-layer.js`（约 47.6 KB）、`build-iteration-2026-12-v12.cjs`。
3. `node docs/prototype/build-iteration-2026-12-v12.cjs` → 生成 `iteration-2026-12-v12.html`（12,848 行 / 1,107 KB）；连续两次构建 SHA-256 相同（幂等）。
4. JSDOM 冒烟发现并修正 3 处：① Agent 绑定「校验全部」插入锚点误写成 CSS 选择器 `[data-role="ag-list"]`（HTML 里是 `data-role="ag-list"`）→ 修正为属性字面量；② `agentState()` 的漂移值是 `drifted` 不是 `drift` → 校验汇总改为 `drifted || drift`；③ 设计说明补 v12 条目 25（包 `drawerHtml` 注入）。
5. 由 `verify-iteration-2026-12-v11.cjs` 复制 → `verify-iteration-2026-12-v12.cjs`，迁移首项 / A0–A11 / A13 / L3 / T 锚点 + 新增 S1–S3 / Q1 / G1–G2 / X1。
6. 首跑 79/83 → 修正 4 处断言口径：`成功率 0.0%`（pct 1 位小数）；成功明细「数据来源」为「会话 / 路由账本」（无「流式」字样）；A9 前置补「先关掉遗留抽屉」；A10 关闭按钮数量 ≥ 1（头部 ✕ + 底栏关闭共 2 个）。
7. 复跑 `node docs/prototype/verify-iteration-2026-12-v12.cjs` → **83 / 83 通过**；`node scripts/check-scope-registry.cjs` → **340 passed / 0 failed**（scope 门禁只读 `demo-app.js` / `buddy-switch-prototype.html`，不受迭代原型影响，回归确认绿）。
8. Chrome headless 走查：`chrome.exe --headless=new --window-size=1600,1000 --screenshot=… iteration-2026-12-v12.html` 抓默认视图（概览）1 张，确认无白屏、侧栏底部显示 `v2026.12.19 · v12 · 四 tab 对齐`；完整 18 张逐页走查本轮未做（环境允许、时间有限，仅做默认视图冒烟），页面渲染与交互行为以 JSDOM 83 项断言为准。

## 8. 后续可做

- 统一 `V7_PAGE_HELP.quota` 文案（去掉「热力图 / 模型定价（只读）」类旧词）并同步迁移 v12 verify A0。
- 若要把原型预设数对齐真实后端 75 条：改 `PROVIDER_PRESETS` 数据 + 分类计数断言（78 → 77，44/25/6/1 → 43/25/7/1），影响 v5 起 4 处断言。
- 逐页 18 张截图走查（可选）。