# 四个功能 tab 移植简报（2026-12-19）

> 状态：实施中 · 主 agent 预接宿主壳 + 4 个并行子任务各自的边界与验收。

## 总目标

把参考项目的四个能力移植进本仓 v4 前端（`src/v4`），**各自作为一个独立的功能 tab**：

| # | 功能 | 来源 | 挂点（已就位） | 负责功能目录 |
|---|---|---|---|---|
| A | 使用量（用量统计仪表盘） | cc-switch | 额度页 ›「用量总览」tab | `src/v4/features/usage/` |
| B | 会话（本地 Agent 会话管理） | cc-switch | 会话页 ›「Agent 会话」tab | `src/v4/features/agent-sessions/` |
| C | 供应商（Provider 台账） | magpie | 网关页（统一网关）›「供应商」tab | `src/v4/features/providers/` |
| D | Agent 绑定模型 | magpie | 网关页（统一网关）›「Agent 绑定」tab | `src/v4/features/agent-binding/` |

## 宿主壳已经接好（**不要改**这些共享文件）

主 agent 已把整条链路接好并通过 `check:api` / `tsc` / `cargo check -p buddy-switch-core --lib`：

```
前端组件（tab 占位文件）
  └─ @/lib/api 的 <feature>.ts  → call("<cmd>", { payload: … })
       ├─ webui：client.ts ROUTES → crates/buddy-switch-server/src/api.rs 的 POST 路由
       │           → async fn api_<cmd>(Json(body)) 取 body["payload"]
       │           → buddy_switch_core::modules::<module>::<fn>(payload)
       └─ 桌面：src-tauri/src/commands.rs 的 <cmd>(payload)（lib.rs 已登记）
                   → 同一个 buddy_switch_core::modules::<module>::<fn>(payload)
```

每个功能对应 3 个已有文件（**命令名 / 路由 / 顶层 `{ payload }` 包装不可改**，函数体与 TS 类型可细化）：

| 功能 | 前端 API（自有） | core 模块（自有） | tab 组件（自有） |
|---|---|---|---|
| A 使用量 | `src/lib/api/usage-stats.ts` | `crates/buddy-switch-core/src/modules/usage_stats.rs` | `src/v4/features/usage/UsageStatsTab.tsx` |
| B 会话 | `src/lib/api/agent-sessions.ts` | `…/modules/agent_sessions.rs` | `src/v4/features/agent-sessions/AgentSessionsTab.tsx` |
| C 供应商 | `src/lib/api/providers.ts` | `…/modules/providers.rs` | `src/v4/features/providers/ProvidersTab.tsx` |
| D Agent 绑定 | `src/lib/api/agent-bindings.ts` | `…/modules/agent_bindings.rs` | `src/v4/features/agent-binding/AgentBindingTab.tsx` |

### 改动边界（重要）

- **只能改你自己的自有文件**（上表三类 + 同一 feature 目录下的新文件；core 模块可在同目录新增 `<module>_xxx.rs` 并用 `#[path = "…"] mod xxx;` 挂进主文件）。
- 以下共享文件**不要动**（需要改就写进最终报告，主 agent 统一处理）：
  `src/v4/pages/*`、`src/v4/store.ts`、`src/v4/ui.tsx`、`src/lib/api.ts`、`src/lib/api/client.ts`、
  `crates/buddy-switch-server/src/api.rs`、`src-tauri/src/commands.rs`、`src-tauri/src/lib.rs`、
  `crates/buddy-switch-core/src/modules/mod.rs`、其他 featue 的目录。
- D（绑定）可以增改 `crates/buddy-switch-core/src/modules/agent_wiring.rs`（仅 D 使用）。
- **不要动 git**（不 commit / checkout / stash / reset / branch）；工作树里可能有其他会话的改动，保持原样。
- **不要跑**全量 `cargo build` / `npm run build`（太重）；不要改 `prototype/`、既有 docs、`package.json`、`Cargo.toml`（不加新依赖）。
- 另有 3 个 agent 同时在同一目录写各自的功能文件：**只写自己的文件**，不删他人文件。

## 通用验收

1. `cd D:\_03_WorkBuddy\workbuddy-switch; npx tsc --noEmit` 通过（strict + noUnusedLocals/Parameters）。
2. `npx vitest run src/v4/features/<feature>` 通过（为纯逻辑补 vitest 单测：聚合/解析/格式化等）。
3. `cargo check -p buddy-switch-core --lib` 通过；`cargo test -p buddy-switch-core <module>` 自己的 Rust 单测通过。
   - 已知本机环境限制：`cargo test` 可能因 dev-dependency 的 `openssl-sys`（bundled sqlcipher）缺少 perl 模块而构建失败（试过 `$env:PATH = "D:\Program Files\Git\usr\bin;" + $env:PATH; $env:PERL5LIB = "D:\tmp\perllib_tabs"` 仍不行）。**不要在这上面耗时间**：若 `cargo test` 卡在 openssl-sys 构建，改为保证 `cargo check -p buddy-switch-core --lib` 通过（`cargo check -p buddy-switch-core --lib --tests` 若同样受阻就跳过），在报告里注明即可。Rust 单测仍要写在 `#[cfg(test)] mod tests` 里（有环境时能跑）。
4. `node scripts/check-hooks-order.cjs` 与 `node scripts/check-store-selectors.cjs` 不因你变红；`node scripts/check-api-contract.cjs` 仍通过。
5. UI 只用 v4 现有组件（`src/v4/ui.tsx` 的 `Icon / Chip / PageHead / SectionCard / SegTabs / V4Drawer / EmptyState / Toggle / KV / PlatformChip`）与现有 CSS 类（`card / card-head / card-sub / tbl / tbl-wrap / toolbar / btn / btn sm / btn primary / chip / kv / grid cols-2 / empty / notice / tiny / pre / sim-tile / stack / toolbar` 等），不加 CSS 文件，必要时内联 `style`；根节点带 `data-role="<feature>-tab"`。
6. 真实数据全部走 `@/lib/api` 的封装函数（不要写死假数据当真实结果）；空数据 / 加载中 / 错误态都要有。
7. 遵守 hooks 顺序（所有 hook 在任何条件 return 之前）；尽量不用 v4 store（tab 内部状态用 `useState`）。
8. 不使用 `any`；中文界面文案、`toast` 用 `sonner`（项目已有）。

## 最终报告（给主 agent）

- 新增 / 改动文件清单；跑了哪些命令与结果；未完成 / 已知局限；需要主 agent 处理的事项；从参考源码里取舍了什么。

---

## A. 使用量（cc-switch Usage Dashboard）→ 额度页「用量总览」tab

**挂点**：`src/v4/features/usage/UsageStatsTab.tsx` 导出 `export function UsageStatsTab()`（已挂在 `QuotaPage` 的 `quotaTab === "overview"`）。

**自有文件**：`src/v4/features/usage/**`、`src/lib/api/usage-stats.ts`、`crates/buddy-switch-core/src/modules/usage_stats.rs`（+ `usage_stats_*.rs`）。

**参考资料**
- 设计 spec：`docs/specs/PROTOTYPE-USAGE-STATS-V9-2026-12.md`（数据口径 / 界面 / §10 实现纪要 / 验收项）
- 视觉原型：`docs/prototype/iteration-2026-12-v9.html`、`docs/prototype/iteration-2026-12-v10.html`（用量总览部分）
- cc-switch 源码：
  - 后端 `D:\_02_Hermes\AgentX\reference\cc-switch-main\src-tauri\src\services\usage_stats.rs`、`services\session_usage.rs`、`services\session_usage_*.rs`（逐 Agent 扫描本地会话日志）、`src-tauri\src\database\dao\usage_rollup.rs`
  - 前端 `…\cc-switch-main\src\components\usage\*`、`src\types\usage.ts`

**宿主契约（已写好在 `src/lib/api/usage-stats.ts`，命令名不可改）**
- `getUsageStatsOverview(query: UsageStatsQuery)` → `usage_stats_overview` → `usage_stats::overview(payload)`
  - payload：`{ startDate?, endDate?, appType?, providerName?, model? }`（毫秒时间戳）
  - 返回 `UsageStatsOverview`：`{ summary: UsageSummary, daily: DailyStats[], providers: ProviderStats[], models: ModelStats[], appTypes: string[], firstDate: string | null, lastSync: number | null }`
- `getUsageStatsLogs({ filters?, page?, pageSize? })` → `usage_stats_logs` → `usage_stats::logs` → `PaginatedLogs { data, total, page, pageSize }`
- `syncUsageStats()` → `usage_stats_sync` → `usage_stats::sync` → `SessionSyncResult { imported, skipped, filesScanned, suspectedDuplicates, deferredFiles, errors }`
- `getUsageStatsPricing()` → `usage_stats_pricing` → `usage_stats::pricing` → `ModelPricing[]`
- `saveUsageStatsPricing(entries)` → `usage_stats_save_pricing` → `usage_stats::save_pricing` → `{ updated }`

**首版范围（把「代码功能」移植到可用）**
- 后端（`usage_stats.rs`）：
  - 扫描本机 Agent 会话日志并解析出请求级用量记录。第一批至少覆盖 **Claude Code**（`~/.claude/projects/**/*.jsonl`，assistant 消息里的 `message.usage`：input_tokens / output_tokens / cache_read_input_tokens / cache_creation_input_tokens、`message.model`、时间戳）与 **Codex**（`~/.codex/sessions/**/*.jsonl` 的 token_count 事件 / usage 字段，参考 `session_usage_codex.rs`）；其余 Agent 的量价与扫描器按 cc-switch 的 `session_usage_*.rs` 逐步加（能加几个加几个，至少这两个）。
  - 持久化：推荐 `store_dir()/usage_stats/` 下的 JSON 快照/缓存（参考 `config::store_dir`、`config::atomic_write`、`state_store` 的原子写与损坏兜底），**不要**引入新依赖；路径/文件解析要容错（坏行跳过，不整体失败）。
  - 聚合：按 `startDate/endDate`、`appType`、`providerName`、`model` 过滤；产出 summary（请求数、总成本、各类 tokens、成功率、真实 tokens、缓存命中率）、daily 趋势、按 provider 统计、按 model 统计、`appTypes`、`firstDate`、`lastSync`。成本按模型定价（内置常见模型默认价 + 可编辑定价表）。
  - 定价：默认内置若干常见模型定价；`save_pricing` upsert 到 `store_dir()/usage_stats/pricing.json` 并返回 `{ updated }`。
  - 空数据时 `summary` 返回零值结构（数字 0 / 字符串 `"0"`），`appTypes: []`，`daily/providers/models: []`。
- 前端（`UsageStatsTab`）：
  - 时间范围（今日 / 近 7 天 / 近 14 天 / 近 30 天 / 全部）+ 筛选（Agent=appType、供应商、模型，选项来自 overview 返回）。
  - KPI 卡：请求数、总成本、真实 tokens（含缓存拆分）、成功率、缓存命中率。
  - 日趋势图（SVG 柱图即可，可参考 `QuotaPage.tsx` 的 `CreditBars`）。
  - 供应商统计表、模型统计表、请求日志表（分页 + 过滤；点击行展开或抽屉看明细）。
  - 定价管理（抽屉/区块：列出、编辑、保存 → `saveUsageStatsPricing`）。
  - 「同步会话日志」按钮：`syncUsageStats()` → 重新拉 overview 并 toast 结果。
  - 加载中 / 空态 / 错误提示齐全。

---

## B. 会话（cc-switch Session Manager）→ 会话页「Agent 会话」tab

**挂点**：`src/v4/features/agent-sessions/AgentSessionsTab.tsx` 导出 `export function AgentSessionsTab()`（已挂在会话页新增 SegTabs「平台会话 / Agent 会话」的 agents tab；`store.sessionSource === "agents"` 时渲染）。

**自有文件**：`src/v4/features/agent-sessions/**`、`src/lib/api/agent-sessions.ts`、`crates/buddy-switch-core/src/modules/agent_sessions.rs`（+ `agent_sessions_*.rs`）。

**参考资料**
- cc-switch 源码：
  - 后端 `…\cc-switch-main\src-tauri\src\session_manager\model.rs`、`mod.rs`、`providers\claude.rs`、`providers\codex.rs`（消息/块结构参考同目录其他 provider）
  - 前端 `…\cc-switch-main\src\components\sessions\SessionManagerPage.tsx`、`SessionItem.tsx`、`reader\SessionReader.tsx` 等
  - 类型 `…\cc-switch-main\src\types.ts`（`SessionMeta` / `SessionMessage` / blocks，646 行起）
- 本仓可参考：`crates/buddy-switch-core/src/modules/session.rs`、`session_resume` 相关、`src/lib/session-resume.ts`。

**宿主契约（已写好在 `src/lib/api/agent-sessions.ts`，命令名不可改）**
- `listAgentSessions()` → `agent_sessions_list` → `agent_sessions::list` → `{ sessions: AgentSessionMeta[], providers?: { providerId, label?, count? }[] }`
  - `AgentSessionMeta`：`{ providerId, sessionId, title?, summary?, projectDir?, createdAt?, lastActiveAt?, sourcePath?, resumeCommand?, messageCount? }`
- `getAgentSessionMessages(providerId, sourcePath)` → `agent_sessions_messages` → `agent_sessions::messages` → `{ messages: AgentSessionMessage[], meta? }`
  - `AgentSessionMessage`：`{ role, content?, ts?, id?, turnId?, blocks?, meta? }`
- `deleteAgentSession({ providerId, sessionId, sourcePath })` → `agent_sessions_delete` → `agent_sessions::delete` → `{ success, error? }`

**首版范围**
- 后端（`agent_sessions.rs`）：
  - 扫描本机本地 Agent 会话。第一批至少：**Claude Code**（`~/.claude/projects/<proj>/<sessionId>.jsonl`）、**Codex**（`~/.codex/sessions/**/*.jsonl`，文件名含日期+uuid）。其余（opencode / gemini / dsh …）量力加，保持 provider 注册表易扩展。
  - 产出 SessionMeta：providerId、sessionId、title（首条用户消息截断 / summary）、projectDir、createdAt、lastActiveAt（毫秒）、sourcePath、messageCount、resumeCommand（如 `claude --resume <id>`、`codex resume <id>`）；按 `lastActiveAt` 倒序。
  - 读取指定会话消息：解析 user / assistant / tool 调用与结果（简化 blocks 即可），容错坏行；返回 `{ messages, meta? }`。
  - 删除会话文件（成功后返回 `{ success: true }`；失败返回 `{ success: false, error }`，不 panic；注意只允许删除扫描根目录下的文件——拒绝越界路径）。
- 前端（`AgentSessionsTab`）：
  - 左侧会话列表：搜索（标题 / 项目 / 路径 / sessionId）、provider 过滤 chip、数量统计、刷新按钮、选中态；按 provider 分组的简要或扁平列表。
  - 右侧阅读区：头部（标题、项目、时间、provider、复制续跑命令按钮）；消息列表（user / assistant 文本；tool_call / tool_result 可折叠展开；meta 的 token/模型信息可选）；删除按钮带二次确认。
  - 空态（未扫描到本地会话）、加载中、错误提示。

---

## C. 供应商（magpie Provider）→ 网关页（统一网关）「供应商」tab

**挂点**：`src/v4/features/providers/ProvidersTab.tsx` 导出 `export function ProvidersTab()`（已挂在 `GatewayPage` 统一网关 sub `u-prov`）。

**自有文件**：`src/v4/features/providers/**`、`src/lib/api/providers.ts`、`crates/buddy-switch-core/src/modules/providers.rs`（+ `providers_*.rs`）。

**参考资料**
- 设计 spec：`docs/specs/PROVIDER-AND-AGENT-BINDING.md`（重点读 Provider / 数据模型 / API 约定 / 实施计划）
- magpie 源码：`D:\_02_Hermes\AgentX\reference\magpie-main\internal\provider\provider.go`、`presets.go`、`provider_order.go`；界面在 `internal/gui`（搜 provider 相关）

**宿主契约（已写好在 `src/lib/api/providers.ts`，命令名不可改）**
- `listGatewayProviders()` → `gateway_providers_list` → `providers::list` → `{ providers: GatewayProvider[], presets: GatewayProviderPreset[] }`
- `saveGatewayProvider(provider)` → `gateway_providers_save` → `providers::save`（payload `{ provider }`）→ 保存后的 `GatewayProvider`
- `deleteGatewayProvider(id)` → `gateway_providers_delete` → `providers::delete`（payload `{ id }`）→ `{ ok }`
- `testGatewayProvider(provider)` → `gateway_providers_test` → `providers::test`（payload 为 provider 字段平铺）→ `{ ok, status?, latencyMs, message, models? }`
- `fetchGatewayProviderModels(provider)` → `gateway_providers_models` → `providers::models` → `{ ok, models, message? }`
- **`GatewayProvider` 字段契约（与 D 共用，不得改名）**：`id, name, baseUrl, apiKey, apiFormat ("anthropic" | "openai-chat" | "openai-responses"), models: string[], presetId?, enabled, notes?, createdAt?, updatedAt?`

**首版范围**
- 后端（`providers.rs`）：
  - 台账：`store_dir()/providers.json`（原子写；参考 `config::atomic_write` / `state_store`）。
  - `list`：返回 providers + 内置预设。预设从 magpie `presets.go` 整理为 `{ id, name, baseUrl, apiFormat, defaultModels?, category? }`；数量多可优先主流 + 国内常见（可用脚本从 go 源提取，或手工挑 20–40 个）。
  - `save`：按 id upsert（无 id 生成 `prov_…`）；`apiKey` 为空且已有记录时保留旧 key；写 `createdAt/updatedAt`。
  - `delete`：按 id 删除，返回 `{ ok }`。
  - `test`：用 reqwest 对 `{baseUrl}` 发轻量探测（例如 `GET {baseUrl}/v1/models`，按 apiFormat 带 `Authorization: Bearer <key>` 或 `x-api-key: <key>`；超时 5–8s）。返回 `{ ok, status?, latencyMs, message, models? }`（core 已有 reqwest）。
  - `models`：抓 `GET {baseUrl}/v1/models` 解析 `data[].id`（兼容 `{models:[...]}`）；失败返回 `{ ok: false, models: [], message }`；baseUrl 归一化（去尾 `/`）。
- 前端（`ProvidersTab`）：
  - 头部：「新增供应商」按钮（打开 `V4Drawer`：可选预设快速填充 / 自定义）、刷新。
  - 列表（表格或卡片）：名称、baseUrl、apiFormat、模型数、启用状态（Toggle → `saveGatewayProvider` 改 enabled）、操作：测试（展示结果）、抓模型、编辑、删除（二次确认）。
  - 抽屉表单：name、baseUrl、apiKey（password）、apiFormat（下拉）、models（换行/逗号分隔）、notes；保存 → `saveGatewayProvider` → 刷新列表 + toast。
  - 空态 / 加载中 / 错误提示。

---

## D. Agent 绑定模型（magpie agent binding）→ 网关页（统一网关）「Agent 绑定」tab

**挂点**：`src/v4/features/agent-binding/AgentBindingTab.tsx` 导出 `export function AgentBindingTab()`（已挂在 `GatewayPage` 统一网关 sub `u-agents`）。

**自有文件**：`src/v4/features/agent-binding/**`、`src/lib/api/agent-bindings.ts`、`crates/buddy-switch-core/src/modules/agent_bindings.rs`（+ `agent_bindings_*.rs`）；可增改 `crates/buddy-switch-core/src/modules/agent_wiring.rs`（仅你使用）。

**参考资料**
- 设计 spec：`docs/specs/PROVIDER-AND-AGENT-BINDING.md`（Agent 绑定部分 / 数据模型 / API 约定）
- magpie 源码：`…\magpie-main\internal\agent\agent.go`、`agents.go`、`applied.go`
- 本仓现成底层：`crates/buddy-switch-core/src/modules/agent_wiring.rs`
  - `list_targets(None)` → `{ targets: [verify 报告…] }`（4 个 target：claude-code / codex / opencode / dsh）
  - `plan(target_id, &WiringDesired, base)` / `apply(...)` / `verify(target_id, base)` / `restore(target_id, base)`
  - `WiringDesired { base_url（含 /v1）, root_url（去 /v1）, key, model }`
  - 已处理：托管块写入、备份、回读校验、失败回滚、客户端运行守卫、漂移检测。直接复用，**不要重写写文件逻辑**。

**宿主契约（已写好在 `src/lib/api/agent-bindings.ts`，命令名不可改）**
- `listAgentBindings()` → `agent_bindings_list` → `agent_bindings::list` → `{ targets: AgentBindingTarget[], bindings: AgentBinding[] }`
  - target：`{ agentId, label, installed?, configPath?, supportsModel? }`
  - binding：`{ agentId, providerId, providerName?, model, appliedAt?, status? }`
- `applyAgentBinding({ agentId, providerId, model })` → `agent_bindings_apply` → `agent_bindings::apply` → `{ ok, message?, binding? }`
- `unbindAgentBinding(agentId)` → `agent_bindings_unbind` → `agent_bindings::unbind` → `{ ok, message? }`
- `verifyAgentBindings(agentId?)` → `agent_bindings_verify` → `agent_bindings::verify` → `{ ok, results: { agentId, status, detail? }[] }`

**跨模块依赖**：读取供应商用 `crate::modules::providers::list(serde_json::json!({}))` → `{ providers: [...], presets: [...] }`，每项含 `id, name, baseUrl, apiKey, apiFormat, models, enabled`（由 C 并行实现，契约即 `GatewayProvider`）。

**首版范围**
- 后端（`agent_bindings.rs`）：
  - 台账：`store_dir()/agent_bindings.json`（原子写）。
  - `list`：targets 由 `spec_by_id` / `list_targets` 得出（agentId、label/name、configPath、installed 可由文件是否存在判断）；bindings 读台账并附带 `providerName`、status。
  - `apply`：校验 agentId 合法；按 providerId 从 `providers::list` 取 provider（不存在 → Err）；用 provider 的 `baseUrl/apiKey/apiFormat/model` 构造 `WiringDesired`（含 `/v1` 归一化：`base_url` 与 `root_url` 按 `agent_wiring` 口径拆分）→ `agent_wiring::apply(agentId, &desired, None)`；成功后 upsert 台账 `{ agentId, providerId, providerName, model, appliedAt, status: "applied" }` 并落盘；返回 `{ ok: true, binding }`。
  - `unbind`：`agent_wiring::restore(agentId, None)`，删台账记录，返回 `{ ok, message? }`。
  - `verify`：对给定或全部绑定调 `agent_wiring::verify`（或 plan 比较）得出 status（applied / drift / missing / error）→ `{ ok, results }`。
  - 客户端未安装 / 配置文件不存在时优雅返回清晰 message，不 panic。
- 前端（`AgentBindingTab`）：
  - 顶部说明条。
  - 每个 target 一行/卡片：agent 名称、installed chip、configPath、当前绑定（provider 名称 + model 或「未绑定」）、状态 chip（已绑定 / 漂移 / 未绑定）、操作：绑定/更换（打开 `V4Drawer`：供应商下拉来自 `listGatewayProviders()`、模型下拉来自 `provider.models` 可手输、确认 → `applyAgentBinding` → 刷新）、解除绑定（二次确认 → `unbindAgentBinding`）、校验（`verifyAgentBindings` 显示结果）。
  - 加载中 / 空态 / 错误提示。