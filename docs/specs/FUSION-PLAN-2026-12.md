# FUSION-PLAN-2026-12 · 四方融合方案（main × cc-switch × magpie × next_version）

> 状态：**已拍板 · 实施完成（无挂起项）**（2026-12-27）· Q1–Q8 已按推荐全部采纳；P0 能力锚点门禁、P1 单壳（旧页 44 → 0，`src/App.css` 与空 `src/pages` 已删除、冻结基线空表）、P2 数据层收敛、P3 主体（`HostRuntime<P>` 泛型收敛完成）、P4 Wave A/B/C（含 C3 S2/S3）、P5 门禁、P6 包体与 CSS 令牌收敛均已落地。参考项目二次分析见 [`CC-SWITCH-MAGPIE-ROUND2-2026-12.md`](CC-SWITCH-MAGPIE-ROUND2-2026-12.md)。
> 关联：[`CC-SWITCH-CENTER-PORT-2026-12.md`](CC-SWITCH-CENTER-PORT-2026-12.md) · [`AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md`](AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md) · [`SESSIONS-MAGPIE-ANALYSIS-2026-12.md`](SESSIONS-MAGPIE-ANALYSIS-2026-12.md) · [`REFACTOR-AUDIT-2026-12.md`](REFACTOR-AUDIT-2026-12.md) · [`NEXT-DIRECTIONS-2026-12.md`](NEXT-DIRECTIONS-2026-12.md) · [`DECISIONS.md`](DECISIONS.md)

---

## 0. 结论先行

### 0.1 五条判断

1. **main 不需要"合并"，需要"对账"。**
   实测 `git merge-base main next_version` = `6021addf`，恰好是 **main 的 HEAD**（`chore(release): 准备 v2026.12.161257 发布`）。
   ⇒ next_version 是 main 的严格后代，main 的每一个 commit、每一次修复都已在祖先链上。
   真正风险不是"合并丢代码"，而是 **重写把行为悄悄改掉**（`+582,041 / −58,857`）。因此"保持 main 做得好的功能"要落成**回归锚点清单 + 脚本门禁**，不是 merge。

2. **cc-switch 值得拿的是"工程机制"，不是那 65 万行功能。**
   它已有 19 个客户端的配置控制面、353 条 `#[tauri::command]`、119 个代理文件。我们的功能面已经不比它窄，但它有三样我们没有的**正确性机制**：
   ① 能力表单表 + 前后端黄金对拍；② 保序补丁器 + 多文件事务提交（pending 前滚）；③ 契约测试三件套（AST 扫描死命令、knip、locale/readme parity）。
   ⇒ 只吸收这三类，**不吸收**它的横向复制式应用适配与巨型单文件。

3. **magpie 的"语义"已大半在本仓，剩余缺口比初版判断更窄。**
   已具备：`pool/pick.rs`（四因子 + 成本分层 + Top-N + 防惊群）、`provider_policy.rs::failure_rest_until_ms`（配额重置优先的冷却）、`middleware/mod.rs`（on_request/on_event/on_response）、`key_budget.rs`（预算水位）、`pool/exclusions.rs`（排除）、`routing_registry`（内置/自定义策略）、`usage_stats::forecast`（额度 pace 预测）、`route_recording.rs`（决策台账）、`sources/throttle.rs`（MaxRPM）。
   真空缺：**多窗口限额（N 天/N 小时/账号/UsedPct/成本/模型限定）**、**onProvider/onAccount 钩子 + HMAC 假名**、**上游 400 拒绝学习（sentShapes）**、**熔断器**、**OTLP 导出（可选）**。
   ⇒ 只补这些；其余"看起来像缺口"的已在本仓，必须先核对再决定。

4. **本分支最大的痛点不是缺功能，而是"同一件事有三份实现"。**
   旧壳 + v4 壳 + demo 壳；四个网关监听 + 四套 State；`src/stores` + `useAccountsData` + `v4/store` 三套状态；两份 dest 表（11 vs 13）与两套同名 CSS 令牌。
   ⇒ 继续加功能前，先做**结构收敛**；否则每加一个能力要改 2–3 处，改漏一处就是"新旧行为不一致"。

5. **路线是"先收敛、再补能力、最后提速"，不做大爆炸重写。**
   P0 对账冻结 → P1 单壳 → P2 单数据层 → P3 单网关内核 → P4 能力补齐（三波）→ P5 门禁与文档 → P6 继续优化。
   P1/P2/P3 的文件域互不重叠，可并行；P4 依赖前三者；P5 随每阶段滚动。

### 0.2 一张路线图

```
P0 对账冻结 ──┬─→ P1 单壳 ─────┐
              ├─→ P2 单数据层 ──┼─→ P4 能力补齐 ─→ P5 门禁/文档 ─→ P6 继续优化
              └─→ P3 单网关内核 ┘        （A 数据正确性 / B 网关语义 / C 产品能力）
```

### 0.3 本文不做什么

- 不重写网关协议层（现有 `protocol/` 已覆盖 OpenAI / Responses / Anthropic，全互转是负资产）。
- 不把 cc-switch 的 19 应用适配层搬进来（我们只需要 20 个 Agent 的"接入/会话/插件"三类能力）。
- 不引入 magpie 的 JSON 文件真源 + 多进程文件锁、JSONL 账本、进程内 JS 中间件。
- 不新开 `auth_center` / `/api/auth-center/*` 平行体系（沿用 AUTH 文档"五同"结论）。

---

## 1. 事实基线

### 1.1 分支关系（实测）

| 项 | 值 | 证据 |
|:--|:--|:--|
| merge-base(main, next_version) | `6021addf` = main HEAD | `git merge-base main next_version` |
| main 领先本分支 | 0 | `git rev-list --left-right --count main...next_version` → `0 222` |
| 本分支领先 main | 222 commits | 同上 |
| 差异规模 | 1,315 文件 / +582,041 / −58,857 | `git diff --shortstat main...next_version` |
| main 有而本分支没有的文件 | 4 个 | 见下 |

4 个"只在 main"的文件全部是**重构为同名目录**，不是能力丢失：

| main 文件 | 本分支替代 |
|:--|:--|
| `crates/buddy-switch-core/src/modules/session.rs` | `modules/session/`（含 `workbench.rs` 等） |
| `crates/buddy-switch-core/src/modules/linked_workbuddy.rs` | `modules/linked_workbuddy/`（`copy/preview/recovery/sync_plan`） |
| `crates/buddy-switch-server/src/api.rs` | `src/api/`（22 个域模块） |
| `src-tauri/src/commands.rs` | `src/commands/`（20 个域模块） |

**结论**：不存在需要 cherry-pick 的 main 提交；需要的是**行为回归对账**（见 §3.1 与 §6 P0）。

### 1.2 规模（实测，含内联测试）

| 范围 | 文件 | 行数 |
|:--|--:|--:|
| `src`（ts/tsx/css） | 1,051 | 241,119 |
| ├ `src/v4` | 493 | 105,982（占 44%） |
| ├ `src/pages`（旧） | 44 | 23,704 |
| ├ `src/components` | 196 | 47,874 |
| └ `src/lib` | 247 | 44,167 |
| `crates/*/src` | 386 | 378,397 |
| ├ core | 241 | 248,245 |
| ├ gateway | 112 | 111,892 |
| ├ server | 32 | 18,040 |
| └ vault | 1 | 220 |
| `src-tauri/src` | 34 | 17,577 |

契约面实测（`node scripts/check-api-contract.cjs`）：
`routes=509，call=509，server=479，invoke=528，demoRead=172，demoSimulatedWrite=53，demoBypass=1，demoCase=226，单Value参数=119，参数化=40，别名=20，桌面专属豁免=17`。

### 1.3 已有移植成果（不要再造一遍）

| 能力 | 落点 | 状态 |
|:--|:--|:--|
| 选号算法（四因子 + 成本分层 + Top-N + 防惊群） | `crates/buddy-switch-gateway/src/pool/pick.rs` | 已有（注释自述移植自参考实现 `internal/pool/pick.go`） |
| 失败冷却（配额重置优先） | `crates/buddy-switch-gateway/src/provider_policy.rs:138` `failure_rest_until_ms` | 已有 |
| 中间件链（超时 / fail-open / 审计） | `crates/buddy-switch-gateway/src/middleware/chain.rs` | 已有（trait 见 `middleware/mod.rs:231`） |
| 密钥预算水位 | `crates/buddy-switch-gateway/src/key_budget.rs` | 已有 |
| 预算窗口 | `crates/buddy-switch-core/src/modules/pricing.rs:415` `BudgetWindowKind{Day,Week,Month,Total}` | 部分 |
| 密钥配额 | `crates/buddy-switch-gateway/src/apikey.rs:71` `QuotaPeriod{None,Daily,Weekly,Monthly}` | 部分 |
| 原子写 + 0600 | `crates/buddy-switch-core/src/modules/config.rs:1039` `atomic_write` / `write_private_file` | 已有 |
| Agent 接入（写 live 配置 + 备份 + 逐文件回滚） | `crates/buddy-switch-core/src/modules/agent_wiring.rs:1859` `apply` | 已有（缺跨文件事务） |
| 会话搜索索引 | `crates/buddy-switch-core/src/modules/agent_sessions_search_index.rs` | 已有 |
| MCP / Skills / 插件三页签 | `crates/buddy-switch-core/src/modules/mcp_center.rs` / `agent_skill.rs` / `agent_plugin.rs` | 已有（见 `CC-SWITCH-CENTER-PORT-2026-12.md`） |
| 偏好层 | `crates/buddy-switch-core/src/modules/app_prefs.rs` | 已有（P13 的"偏好层缺失"结论已过期） |
| 路由策略注册表（内置/保留/自定义） | `crates/buddy-switch-core/src/modules/routing_registry.rs` + `src-tauri/src/commands/routing.rs` | 已有 |
| 额度预测 / pace | `core/modules/usage_stats.rs::forecast` + `get_quota_forecast` | 已有 |
| 价格目录同步（models.dev） | `sync_price_catalog` / `usage_stats_sync_models_dev` | 已有 |
| 账号显式排除 | `crates/buddy-switch-gateway/src/pool/exclusions.rs` | 已有（跨平台一份） |
| MaxRPM 滚动窗口 | `crates/buddy-switch-gateway/src/sources/throttle.rs`（`max_rpm` 62 处命中） | 已有 |
| 路由决策台账 | `crates/buddy-switch-gateway/src/route_recording.rs` + `route_decisions_recent` | 已有 |
| 四宿主共享观测 | `RequestLog::record` → `observability::emit_from_log_entry`；全局 `OBSERVERS` / `store_dir/latency_ledger.jsonl` | 已有（P3 不再重复注入） |
| 会话续跑 | `agent_sessions_resume_terminal` | 已有（UI 对齐待补） |
| 请求明细 / 质量账本 | `usage_stats_request_detail` / `get_quality_ledger` | 已有（注释自述对齐 cc-switch） |
| DNS rebinding 防护 | 网关/core 内 `dns rebinding` 15 处命中 | 已有 |
| 网关健壮性（body 上限/超时四段/keepalive） | `crates/buddy-switch-gateway/src/robustness.rs` | 已有 |
| 网关宿主泛化（trait + 泛型宿主） | `crates/buddy-switch-gateway/src/lib.rs:412` `GatewayProduct` + `:453` `GatewayHost<P>` | 已有（四宿主同形 Runtime 未收敛） |

### 1.4 两个参考项目的真实体量

| 项目 | 规模 | 定位 | 对本次融合的价值 |
|:--|:--|:--|:--|
| `reference/cc-switch-main` | 前端 607 ts/191,605 行；Rust 514/461,479；353 个 `#[tauri::command]`（`lib.rs` 2,748 行）；19 客户端；测试 402 文件 | AI CLI 的**配置控制面** | 正确性机制：能力表对拍、事务写、契约测试 |
| `reference/magpie-main` | `internal/` 145 包；11,337 Go 文件/2,348,202 行（测试 8,030/1,341,983） | 本地 AI **网关调度器** | 调度 / 限额 / 钩子语义；代码组织不可照搬 |
| 本仓 | 见 §1.2 | 多平台 AI 账号池 + 本地统一网关 | 已有 v4 壳、四网关、510 路由 / 527 invoke 命令面、认证中心 |

---

## 2. 三方能力矩阵

> 口径：✅ 已有且可用 · 🟡 部分/需对齐 · ❌ 缺 · ⛔ 明确不采纳。
> "本仓"列以 next_version 代码为准；"参考"列只记值得看的实现。

| 能力维度 | main | 本仓现状 | cc-switch | magpie | 融合结论 |
|:--|:--:|:--:|:--:|:--:|:--|
| 多客户端能力表（一份事实） | 🟡 | 🟡 三张表：`agent_wiring::TARGETS`、`agent_sessions::ProviderSpec`、`providers_presets` | ✅ `AppSpec` + 黄金 JSON 对拍 | ✅ provider 结构 | **吸收 cc-switch**：扩成一张 `ClientSpec` + 黄金对拍 |
| 配置写入 | ✅ | ✅ 原子写 + 逐文件备份/回滚 | ✅ 保序补丁器 + 多文件事务 + pending 前滚 | 🟡 原子写 + lastgood | **补**：补丁器 + 跨文件事务；原子写已有不复刻 |
| 账号 / 凭据 | ✅ | ✅ 多平台账号池、回收站、导入、签到 | ✅ 多应用账号 + 订阅额度 | ✅ 多账号 + OAuth | 保持本仓；只借"凭据台账"字段口径 |
| 供应商 / 路由 | ✅ | ✅ providers + 路由注册表 + 上游权重 | ✅ 统一 Provider 模型 | ✅ fallback/routing 组 | 保持本仓；补 Strategy 的"代价声明"思想（不搬代码） |
| 网关协议 | ✅ | ✅ OpenAI / Responses / Anthropic（`protocol/`） | ✅ 四协议互转（12 万行） | ✅ 四协议互转 | ⛔ 不做全互转；只补错误归一与拒绝学习 |
| 调度 / 冷却 | ✅ | ✅ `pool/pick.rs` + `failure_rest_until_ms` | ✅ 熔断 + failover 去重 | ✅ Seat/Strategy + 冷却表 | **已具备**；只做"缺口核对"，不重写 |
| 密钥限额 | ✅ | 🟡 day/week/month/total + token/request | ✅ 四类 token + 成本 + 峰谷价 | ✅ 多窗口 + cost + UsedPct + 每 key 多条 | **补**：N 天/N 小时/账号/UsedPct/成本/多条 |
| 会话 | ✅ | ✅ 扫描/阅读/FTS 索引/删除；❌ 每会话用量、继续、换 Agent、网关对话 | ✅ 18 来源 + 虚拟列表 + turns 折叠 | ✅ 会话与网关对话 | **补** sessions 5 项（见 §6 P4-C） |
| 用量 / 额度 | ✅ | ✅ 网关账本 + 客户端账本 + 额度缓存 | ✅ 三源合并 + 峰谷价 | ✅ 配额窗口 + pace | 保持本仓；pace/Allowance 作为 P4-B |
| 扩展（MCP/Skills/插件） | ✅ | ✅ 17 客户端 MCP/Skills + 7 客户端插件 | ✅ 同源参考 | 🟡 插件运行时 | 保持本仓（已完成移植） |
| 命令面 / 契约 | ✅ | ✅ 510 路由/527 invoke/227 demo case，`check:api` 已守名字 | ✅ AST 扫死命令 + 黄金文件 | 🟡 显式中间件链 | **扩展**：死命令 / 死 wrapper 方向已落地 |
| UI 壳 | ✅ | ❌ 双壳 + 两份 dest 表 | 🟡 单壳但 2040 行巨型 App | 🟡 TUI/Web/GUI 多形态 | **收敛**：v4 唯一产品面 |
| 工程门禁 | ✅ | 🟡 8 个 workflow；`check:parity` / `check:freeze` 已落地，docs/dead-code 待补 | ✅ 前端 3 project + nextest + clippy | ✅ vet + race 分片 | **补**：docs、dead-code 两道 |
| 文档事实源 | ✅ | ❌ 至少 4 篇状态行/数字过期 | 🟡 文档较少 | ✅ LESSONS + code-standards | **补**：状态行 + 计数回写门禁 |

---

## 3. 痛点清单（按影响排序）

### P1 · 双壳双导航长期并存（最高）

- **现状**：`src/App.tsx:59-98` 仍有 23 条旧页面/旧入口 lazy import（全文件 24 条，另 1 条是 `V4App`）；`:1243` 挂 `/v4/*`；`:305` 根路由重定向到 `/v4/overview`。旧路由 `/s/:scope/:dest`、`/aggregate`、`/trae/*`、`/api-service` 等仍全量可达。
- **证据**：`dist/assets` 同时产出 `index-*.js`（1,549 KB）与 `V4App-*.js`（1,790 KB），另有 19 个旧页面 chunk（`dist/assets` 共 129 个文件）。
- **另一处**：两份目的地表——`src/lib/platforms/registry.ts:262` 的 `DESTINATIONS`（11 项，含 `usage`）与 `src/v4/route-registry.tsx:67` 的 `ROUTES`（13 项，含 `quota/providers/agent-binding`）。
- **影响**：任何导航/权限/深链改动都要改两处；包体白扛 26 个 chunk；新同学无法判断哪套是产品面。
- **根因**：v4 是"新增壳"，不是"替换壳"；没有下线旧壳的验收标准。

### P2 · 同一功能多份实现（次高）

| 功能 | 旧实现 | 新实现 | 倍数 |
|:--|:--|:--|:--|
| 账号页 | `src/pages/AccountsPage.tsx` 3,084 行 | `src/v4/pages/AccountsPage.tsx` + `features/accounts/*`（47 文件 / 11,754 行） | ≈4× |
| 网关页 | `src/pages/ApiServicePage.tsx` 724 + `components/gateway/unified-gateway-view.tsx` 2,362 | `src/v4/pages/GatewayPage.tsx` + `features/gateway/*`（44 文件 / 7,786 行） | ≈2.5× |
| 会话页 | `src/pages/SessionsPage.tsx` 802 | `features/agent-sessions/*`（129 文件 / 28,215 行） | ≈35× |
| demo | `src/lib/demo/*`（37 文件 / 7,005 行）逐命令模拟 | 真实 API 层 | 第三套 |

- **影响**：同一 bug 要修 2–3 处；"新旧行为不一致"是长期噪声源；review 成本翻倍。
- **根因**：旧页面没有"功能对账后删除"的清单，demo 层是运行时分支而不是构建期替换。

### P3 · 四套网关并行，生命周期与账本各自为政

- **现状**：`gateway.rs:32`（WB 57891）、`unified_gateway.rs:43`（统一 57892）、`trae_gateway.rs:35`（Trae 57894）、`qoder_gateway.rs:36`（Qoder 57895）各持一个 `GatewayHost<T>`；四份 State、四份 Key 库、四套启动/停止/状态。
- **约束**：`unified_gateway.rs:12-16` 明确记录"axum 同路径 merge 会 panic"，所以**不能合并 router**；但泛型层已经存在（`GatewayProduct` + `GatewayHost<P>`），缺的是四宿主注册表（已补）；共享观测已由 `RequestLog::record → observability` 全局广播具备，不是重写宿主。
- **影响**：新增一个可观测能力要接四处；端口冲突/重启/错误状态四套；管理页要分别投影。
- **根因**：把"不能合并路由"误当成"不能共享内核与生命周期"。

### P4 · 命令面三通道 + 语义靠手写

- **现状**：`routes=509 / invoke=528 / demoCase=226`，`check:api` 已守住"名字存在"，但**语义**（参数形状、错误码、webui 降级行为）仍靠手写 wrapper 与文档约定。
- **证据**：`scripts/check-api-contract.cjs` 已覆盖 12 条规则，但桌面专属豁免 17 条、webui 早退分支散落在 `src/lib/api/*.ts`。
- **影响**：桌面能用、WebUI 静默降级；反向的"注册了没人用"没有门禁。

### P5 · 状态层没有单一真源

- **现状**：`src/stores/{accounts,gateway,sessions,resources,backup}.ts`（7 文件 / 1,517 行）+ `src/v4/useAccountsData.ts`（569 行，内部再调 `useAccountsStore`）+ `src/v4/store.ts`（476 行，zustand persist）+ 40 余个散落 JSON 状态文件。
- **证据**：`src/v4/V4App.tsx:25` 与 `:29` 同时 import 两套账号数据源。
- **影响**：同页两个数字、刷新不同步；乐观更新与缓存失效逻辑重复。

### P6 · 文档与实现双向漂移（已修，2026-12-27）

| 文档 | 过期点 | 当前事实（2026-12-27） |
|:--|:--|:--|
| `AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md:3` | 状态行仍写 P5/P6 未做 | 已加校正行：§15.16 已落地 P5/P6 |
| `P13-REFERENCE-PARITY.md:107` | "CI 测试门禁完全没有" | 已改为 8 个 workflow |
| `REVIEW-CCSWITCH-BRIDGE.md` §0 | 锚定 2814 行 / sha `20c2b39e` | 已加锚点校正：旧版 2814 行，当前文件不可按该锚点复核 |
| `REFACTOR-AUDIT-2026-12.md:9` | 341 route / 242 命令 | 已改为 480 route / 510 call / 527 invoke |

- **影响**：状态行是排期输入，过期比缺失更危险。

### P7 · 参考项目移植半途

- **cc-switch 缺**：能力表单表对拍、保序补丁器、跨文件事务、死命令门禁。
- **magpie 缺**：多窗口限额、onProvider/onAccount 钩子、拒绝学习、Allowance/pace。
- **已具备但常被误判为缺**：选号、冷却、中间件链、预算水位、原子写、会话索引（见 §1.3）。

### P8 · 包体与 CSS 令牌双轨

- **现状**：`src/index.css`（883 行 / 36.9 KB，Tailwind v4 + shadcn `:root`）与 `src/v4/v4.css`（752 行 / 68.2 KB，在 `#v4-app` 上重定义同名令牌）+ `v4-extra.css`（448 行 / 33.9 KB），v4 系列合计约 4,500 行。
- **证据**：`index.css:27` `--primary: oklch(0.215 0.003 270)` vs `v4.css:11` `--primary: oklch(0.93 0.002 270)`——同名不同值。
- **影响**：主题切换、对比度修复、组件复用都要做两遍。

---

## 4. 目标架构

### 4.1 五层一表

```
┌──────────────────────────────────────────────────────────────────┐
│ L1 产品面（唯一壳）  src/v4：V4App + route-registry               │
│    旧深链 → LegacyRedirect 表（永久保留，不 404）                  │
├──────────────────────────────────────────────────────────────────┤
│ L2 数据层（唯一真源） src/stores/* + src/lib/api/*                │
│    v4 hooks 只做选择器；demo 走构建期 alias，不进生产包            │
├──────────────────────────────────────────────────────────────────┤
│ L3 命令面（一张注册表）                                           │
│    Tauri invoke ↔ HTTP route ↔ TS 类型 ↔ demo case                │
│    `check:api` 双向校验（名字 + 参数 + 死命令）                    │
├──────────────────────────────────────────────────────────────────┤
│ L4 业务内核 crates/buddy-switch-core                               │
│    ClientSpec 能力表 · staged write · live patch · 事务提交         │
│    账号/凭据/额度/会话/插件中心/偏好                                │
├──────────────────────────────────────────────────────────────────┤
│ L5 网关内核 crates/buddy-switch-gateway                            │
│    GatewayRuntime：4 端口 × 1 内核（独立 Router，共享服务）         │
│    pick / cooldown / middleware / observability / ledger           │
└──────────────────────────────────────────────────────────────────┘
```

### 4.2 六条"单一事实源"

1. **导航**：只有 `src/v4/route-registry.tsx`。`src/lib/platforms/registry.ts::DESTINATIONS` 降级为 legacy alias，不再新增条目。
2. **数据**：只有 `src/stores/*`。`useAccountsData` 变为纯选择器；`v4/store.ts` 只留 UI 偏好。
3. **IPC**：只有 `src/lib/api/*`。页面/组件禁止裸 `invoke`（`check:api` 已扫描 `src/v4`、`src/pages`、`src/components`）。
4. **客户端能力**：只有一张 `ClientSpec` 表（由它派生 wiring / sessions / mcp / plugins / agent-binding 五类消费方）。
5. **网关运行时**：只有一个 `GatewayRuntime`，四个 `HostSpec` 注册进去；状态、账本、冷却、中间件配置共享。
6. **文档状态**：每篇 spec 首段状态行 + 关键计数由脚本回写/校验；`docs/README.md` 表格是唯一索引。

### 4.3 依赖方向（不得反向）

```
src/v4  →  src/lib/api  →  (Tauri invoke | HTTP)  →  src-tauri/commands | server/api
                                                          ↓
                                          crates/buddy-switch-gateway
                                                          ↓
                                          crates/buddy-switch-core
```

- `core` 不依赖 Tauri / axum 宿主。
- `gateway` 不依赖 Tauri；宿主只注入状态与监听。
- 前端不得直接读 `~/.buddy-switch/*` 文件；一律经命令/路由。

---

## 5. 移植清单

### 5.1 直接吸收（低风险，先做）

| # | 机制 | 来源 | 落点 | 为什么值得 |
|:--:|:--|:--|:--|:--|
| A1 | **能力表单表 + 黄金对拍** | cc-switch `AppSpec` + `tests/config/appSpecs.json` | 已落地：`TARGETS` 扩 `clientId` / `additive` / 现算 `caps`（会话 / MCP 由各自注册表派生）；Rust 黄金 `tests/golden/agent_targets.json` + 前端 `WIRING_TARGETS` 黄金 vitest 对拍；`verify` 统一补全能力字段 | 后端消费方只改一处；前端镜像由黄金对拍强制同步，能力漂移在 CI 变红 |
| A2 | **死命令 / 死 wrapper 门禁** | cc-switch `registeredCommands.test.ts` | 已落地：`check-api-contract.cjs` 修复注释假阳性（invoke 529→527）+ 反向断言每条注册命令有前端引用（当前 0 死命令） | 防"注册了没人用"与"wrapper 调不到" |
| A3 | **错误本地化 + 形状等价** | cc-switch `error.rs::Localized` | 已落地：`error-code.ts` 同时解析 `text␟code␟params` 与 `[code] msg`；补 12 个 legacy 精确码英文模板；4 条跨通道等价测试 | 前端错误提示不再靠字符串匹配 |
| A4 | **临时文件冲突重试 / fsync 选项** | cc-switch `commit_staged` | 已落地：`atomic_write_bytes_with_fsync` / `atomic_write_with_fsync`；账号库密封写与主密钥写接入 `fsync=true`；uuid 临时名已避免冲突 | 断电/崩溃场景更稳；改动极小 |

### 5.2 改造吸收（中风险，按波次）

| # | 机制 | 来源 | 落点 | 改造点 |
|:--:|:--|:--|:--|:--|
| B1 | **保序补丁器** | cc-switch `live/patch/{json,toml,dotenv}.rs` | 新增 `core/src/modules/live_patch.rs` | 已落地：`patch_json_object_block`（JSON）与 `patch_jsonc_object_block`（JSONC，扫描跳过注释、块外注释逐字保留）只替换顶层托管块区间；块外键顺序/空白/注释与 `>2^53` 整数保真；TOML/ENV/YAML 走标记块、块外文本逐字不动（既有 `marked_block_preserves_user_content` 覆盖）；解析失败**绝不从空文档重写** |
| B2 | **跨文件事务** | cc-switch `mode/operation.rs` | 新增 `core/src/modules/txn_write.rs` | 已落地：`commit` 预检 hash + 原字节备份 → fsync 意图 / 暂存 → rename 前 hash 复核（3 次）→ 失败回滚；`recover` 前滚 / 回滚 pending；已接 `agent_wiring::apply` 与启动恢复；墓碑键已完整落地（含代理/账号代理清空） |
| B3 | **多窗口限额** | magpie `access/limit.go` | 扩 `pricing.rs::BudgetWindowKind` + `apikey.rs::QuotaPeriod` | 已落地：`BudgetWindowKind` 增 `days`/`hours`（`BudgetWindowLimit.days` / `hours` 给 N，周期锚定 epoch），复用既有 `account` / `UsedPct` / `usd`（成本）；`models` 模型限定（精确 / 尾部 `*` 通配）；每 key 最多 3 条 + 查重校验；网关记账按策略窗口与模型筛选落桶；v4 密钥编辑器可增删改窗口 |
| B4 | **onProvider / onAccount 钩子** | magpie `gateway-middleware.md` | 扩 `middleware/mod.rs` trait + `routes/*` 调用点 | 已落地：`Hook` 增 `OnProvider` / `OnAccount`，trait 增 `on_provider` / `on_account`，链执行器增 `run_provider` / `run_account`（沿用单条 / 整链超时与 `onError` fail-open / panic 隔离）；`ProviderCtx` / `AccountCtx` 只带来源 / 模型 / 尝试序号 / 入站路径，`account_ref` 为 HMAC-SHA256 假名（`acct_` + 32 hex，进程级随机密钥）；调用点：供应商来源每次 Key 尝试一次（`sources/provider.rs`），上游平台每次账号尝试一次（`sources/upstream.rs` 固定账号 / 轮换 / 单账号三条路径）；`Reject` 按 `reject_status` 中断请求 |
| B5 | **拒绝学习（sentShapes）** | magpie `anthropic_shapes.go` | 新增 `gateway/src/outbound/reject_learning.rs` | 已落地：400 文案解析（`Unrecognized request argument` / `Unsupported parameter|field` / `Unexpected field` / `Unknown name "x"` / `Invalid parameter` / `"x" is not allowed`）→ 只收录请求体真实存在的**顶层**字段（保护 `model/messages/input/contents/stream/tools/system`）→ 剥离后同 Key 重试一次 → 进程内记忆（键 = host + 模型族，模型族去掉末尾日期/`vN` 段；上限 256 条，不落盘） |
| B6 | **会话增量指纹缓存** | cc-switch `session_manager/cache.rs` | 扩 `agent_sessions_search_index.rs` | 指纹 = `(mtime, len)`；目录指纹并入一级子项；LRU 上限按序列化长度估算 |
| B7 | **订阅额度四态 + pace** | cc-switch + magpie | 扩 `providers_quota.rs` | 已落地：`derive_quota_state` 由「凭据存在性 + 最近一次真实探测结果 / 24h 新鲜度」推导 `valid / expired / refresh_pending / not_found`（本仓无 OAuth 刷新令牌：`expired` = 上游 401/403 拒绝凭据，`refresh_pending` = 未探测 / 观测过期 / 可重试失败，`not_found` = 无可用凭据）；`compute_pace` 按本地自然月线性外推（日速度 / 预计月底 / 撞线日，`available=false` 时不估算）；`providers_budget_status` / `providers_usage_probe` 响应追加 `quotaState` / `pace`；`ProviderQuotaPanel` 展示四态徽标与「按当前速度提前撞线」，无数据显示 `—` |
| B8 | **熔断器 + failover 去重** | cc-switch `circuit_breaker.rs` / `failover_switch.rs` | `gateway/src/circuit_breaker.rs` + `unified/routes.rs::effective_targets` | 已落地：4 次失败打开 / 半开 2 次成功关闭 / 60s 冷却（配置默认关闭）；候选链按「来源 + 模型」去重，Open 来源跳过，全部 Open 时 fail-open；键为 `SourceSpec.id`（等价 `app:provider`，本仓无 route_revision 维度） |
| B9 | **账号组权限 + 429 回队尾** | magpie `accounts.go` / `Sink` | `apikey.rs` + `pool/entry.rs` | 已落地：`scope_allows` / `allowed_uids_for_policy` 支持 `@group` 文本条目（展开为分组，精确匹配）与 `!account` 排除（优先于显式 uid / 分组）；缺失组 fail-closed（空集合，绝不回落全量）；429 回队尾沿用既有链路（统一入口 `retryable_status(429)` 继续降级链 / `failover.sink` 链尾；Key 池 429 → 冷却 + 换下一把，耗尽直接 429 而非死等）；超并发为公平信号量 FIFO，排队超时不再记 Key / 模型失败 |
| B10 | **浏览器来源守卫 + 隐私规则对齐** | cc-switch `browser_guard.rs` / `privacy_filter/` | `gateway/src/browser_guard.rs` + `privacy_mask/` | 已落地：守卫为四网关最外层中间件（`Origin` / `Referer` / `Sec-Fetch-*` 一律拒绝；`Host` 非回环拒绝，显式 `allow_non_loopback` 跳过）；隐私规则补齐 gitleaks 高频规则族（阿里云 `LTAI` / 腾讯云 `AKID` / GitLab runner / Shopify / Google OAuth `GOCSPX-` / Linear / Postman / Figma / Notion / Replicate / Perplexity / Mailgun / Twilio / Telegram / Discord Bot / Slack 与 Discord Webhook / AWS Secret 上下文），熵检测类通用规则**刻意不引入**（只按显式前缀 + 上下文匹配，避免误伤随机串） |
| B11 | **峰谷价 + 额度 reservation** | magpie `limit.go` | `pricing.rs` + `key_budget.rs` | 已落地：峰谷价与计费倍数（`pricing.rateWindows` × `priceRate` / `keyPriceRates` / `endpointPriceRates` / `topUpRate×keyRateFactors` / `catalog.priceOverrides`）此前已在 `provider_policy::price_multiplier_with` + `sources/provider.rs::effective_price_rate` 生效；本次补「在途请求预留」最小版：`BudgetStore` 内存态 `reserved_usd` + `ProviderKeyReservation`（RAII，`settle` / `Drop` 释放），`keys.caps.*` / `quota.keySpendCaps` 前检按 `spent + reserved` 判定；估算 = prompt（字符数÷4）× output（请求体声明的最大输出 token），未知 / 免费模型不预留 |
| B12 | **前端优点三件套** | cc-switch | `src/v4/*` | 窄订阅 store（P2）、`preloadOnIdle`（P6）、i18n 按需语言包 + 后端校正（P6） |

**P4 进展（2026-12-27）**：
- A1 完成（能力表 + 黄金对拍）：`AgentTargetSpec` 扩 `clientId` / `additive`；`caps`（会话 / MCP）由 `agent_sessions::provider_ids()` 与 `mcp_center::McpApp::SUPPORTED` **现算**，不在表里手写；黄金 `agent_targets.json` 含能力字段；`verify` 统一补全 `clientId` / `additive` / `caps`；前端 `WIRING_TARGETS` 同步三字段，新增 `agent-wiring-golden.test.ts` 3 条对拍（顺序 / 全字段 / clientId 唯一），v4 配置面板展示「合并式写入 / 会话 / MCP」；`agent_wiring` 40 passed。
- 死命令门禁（§5.1 A2）：`check-api-contract` 先剥 Rust 注释再解析 `generate_handler`，修掉 `models_dev_sync` / `stream_probe` 两条注释假阳性（invoke 529→527）；新增反向死命令断言，当前 0 条死命令，`check:api` 通过。
- fsync（§5.1 A4）：`atomic_write_bytes_with_fsync` / `atomic_write_with_fsync` 落地；账号库密封写（`crypto_at_rest::seal_file`）与主密钥写接入 `fsync=true`；`atomic_write_with_fsync_writes_and_leaves_no_temp` 1 passed，`crypto_at_rest` 28 passed。
- 错误本地化（§5.1 A3）：`error-code.ts` 在结构化尾之外兼容 Tauri `[code] msg`，补 `export.*` / `backup.*` / `provider.*` / `policy.*` / `risk.*` 12 个精确码英文模板；新增 `error-code.test.ts` 4 条（wire 与 legacy 解码等价、未知码保留原串、畸形前缀、strip）；`src/lib` 647 passed。
- 保序补丁器（§5.2 B1）完成：`live_patch` 提供 `patch_json_object_block`（JSON）与 `patch_jsonc_object_block`（扫描跳过 `//` 与 `/* */`，块外注释逐字保留，校验器由调用方注入）；`render_json_file` 的 JSON / JSONC 分支接入（空文件建新对象；缺失键追加到最后一个成员之后；补丁后自检，非法直接 `Err` 不写盘）；`live_patch` 9 passed（JSONC 注释保真、尾随注释追加、`>2^53` 整数、校验失败透传），`agent_wiring` 40 passed（含 opencode JSONC 注释/其它 provider 保留的端到端用例）。
- 跨文件事务（§5.2 B2 / Wave A A3）主体落地：新增 `txn_write.rs` —— `commit` 预检当前 hash + 原字节备份 → fsync 写意图 / 暂存 → rename 前 hash 复核（最多 3 次，冲突放弃不覆盖）→ 任一失败逆序回滚；`recover` 按意图前滚（暂存缺失则整体回滚）；`agent_wiring::apply` 改走事务提交，`list_targets` 与 `src-tauri` setup 启动时调用 `recover_pending`；`txn_write` 5 passed（全量提交、第 2 文件失败回滚、hash 冲突放弃、崩溃前滚、暂存缺失回滚），`agent_wiring` 40 passed。
- 墓碑键（§5.2 B2 / Wave A A3 + Q10）落地：`providers.rs` 删除改为「墓碑」—— 先把主 Key / 多 Key 池 / 协议槽 Key / 客户端私钥 / 自定义头 / 代理全部清空，再写 `tombstonedAt` + `purgeAfter`（24h）；墓碑对列表 / 运行时 / 带密通道完全不可见，`list` / `list_with_secrets` 读取时物理清理到期墓碑；同 id 重新保存即复活且不产生重复记录。记录本身即日志 ⇒ 崩溃后重新读台账就续删，无需独立恢复步骤。测试：`delete_writes_tombstone_with_blank_secrets_then_purges_after_ttl`、`saving_same_id_revives_tombstone`；`providers` 95 passed，core 全量 3,132 passed。
- 软链解析（§5.5 A5）：`config.rs::atomic_write_bytes_with_fsync` 写前跟随符号链接（最多 8 跳、相对链接按链接所在目录解析），dotfiles 场景写穿到最终文件而不是把链接替换成普通文件；新增 `atomic_write_follows_symlink_target`（`cfg(unix)`）。
- 多窗口限额（§5.2 B3 / Wave B B1）后端 + UI 完成：`pricing.rs` 的 `BudgetWindowKind` 增 `days`/`hours`（`BudgetWindowLimit.days` / `hours` 给 N，周期锚定 UTC epoch），`validate` / `cycle_ms` / `same_window` / `model_matches` / `model_scope` + `MAX_BUDGET_WINDOWS=3`；`key_budget.rs` 周期桶 `d{N}:{bucket}` / `h{N}:{bucket}`，模型限定窗口按 `models`（精确 / 尾部 `*`）只累计匹配模型，旧无模型键保持 4 段格式不迁移；`record_usage_scoped_with_windows` 由统一入口带 `actor.budget_windows` + 模型名调用；`update_client_binding_ext` 支持 `budgetWindows: Some` 整体替换（`None` 保持不动），Tauri / webui 两条通道同步；v4 密钥编辑器新增「窗口预算」增删改（≤3、days/hours、模型限定、前端同口径校验）。测试：`pricing` 16 passed、`key_budget` 15 passed（周期落桶/边界/模型筛选）、`GatewayKeysSection` 3 passed、`tsc` 绿。
- 熔断器 + failover 去重（§5.2 B8 / Wave B B5）落地：新增 `gateway/src/circuit_breaker.rs`（Closed → 4 次失败打开 → 60s 冷却 → HalfOpen → 2 次成功关闭；仅内存）；`UnifiedGatewayConfig.circuit_breaker` 默认 `enabled=false`；`unified/routes.rs` 抽出 `effective_targets`：候选链按「来源 id + 模型」去重、跳过 Open 来源、全部 Open 时 fail-open；每次出站后按 2xx / 可重试状态喂状态机。测试：`circuit_breaker` 4 passed（开/半开/关闭、半开失败重开、关闭态恒放行、成功清零）、`breaker_dedupes_chain_and_filters_open_sources` 1 passed、gateway 全量 1500 passed。
- 浏览器来源守卫（§5.2 B10 / Wave B B7）落地：新增 `gateway/src/browser_guard.rs` —— 纯判定 `check(headers, allow_non_loopback)` + `host_is_loopback`，拒绝 `Origin` / `Referer` / `Sec-Fetch-*` 网页来源与空/非回环 `Host`（缺 Host 视作 HTTP/1.0 直连放行；显式 `allow_non_loopback` 跳过 Host 校验）；WB / Trae / Qoder / 统一网关四个 router 以最外层中间件接入（先于读体）。测试：`browser_guard` 4 passed（回环名、浏览器头、非回环 Host、CLI 请求）、gateway 全量 1504 passed。
- 订阅额度四态 + pace（§5.2 B7 / Wave B B4）落地：`providers_quota.rs` 新增 `derive_quota_state`（凭据存在性 + 最近一次真实探测结果 / 24h 新鲜度 → `valid / expired / refresh_pending / not_found`；本仓无 OAuth 刷新令牌，`expired` = 上游 401/403 拒绝凭据，`refresh_pending` = 未探测 / 观测过期 / 可重试失败）与 `compute_pace`（本地自然月线性外推：日速度 / 预计月底 / 撞线日，`available=false` 不估算）；`providers_budget_status` / `providers_usage_probe` 响应追加 `quotaState` / `pace`；`ProviderQuotaPanel` 展示四态徽标与「按当前速度提前撞线」行（无数据显示 `—`），demo 夹具同步。测试：`quota_state_derives_four_states_from_credential_and_observations` / `pace_projects_early_exhaustion_and_reports_no_data_as_dash` / `budget_status_includes_quota_state_and_pace_from_ledger`，`providers_quota` 24 passed、`ProviderQuotaPanel` 13 passed、`tsc` 绿。
- 峰谷价 + 在途预留（§5.2 B11 / Wave B B8）落地：峰谷价与计费倍数链（`pricing.rateWindows` × `priceRate` / `keyPriceRates` / `endpointPriceRates` / `topUpRate×keyRateFactors` / `catalog.priceOverrides`）此前已在 `provider_policy::price_multiplier_with` + `sources/provider.rs::effective_price_rate` 生效；本次补「在途请求预留」最小版：`key_budget.rs` 新增内存态 `reserved_usd` 与 `ProviderKeyReservation`（RAII：`settle` / `Drop` 释放）、`reserve_provider_key_cost` / `provider_key_spent_with_reserved`，`provider_key_within_caps` 与 `quota.keySpendCaps` 前检按 `spent + reserved` 判定；`sources/mod.rs::estimate_provider_request_cost_usd`（prompt ≈ 字符数 ÷ 4、output = 请求体声明的最大输出 token；未知 / 免费模型估算 0 ⇒ 不预留）；非流式记账后 `settle`，流式随流持有（正常结束 / 客户端中断都释放）。测试：`provider_key_reservation_blocks_concurrent_oversell_and_releases`、`estimate_request_tokens_uses_body_chars_and_declared_max_output`，`key_budget` 16 passed、`sources` 124 passed、gateway 全量 1506 passed。
- 账号组权限 + 429 回队尾 + FIFO（§5.2 B9 / Wave B B6）落地：`apikey.rs::scope_allows` / `allowed_uids_for_policy` 支持 `@group` 文本条目（按分组名精确展开，与结构化 `scopeGroups` 同义）与 `!account` 排除（优先于显式 uid / 分组展开）；缺失组 fail-closed（空集合，绝不回落为全量）；`All` 模式忽略 `@` / `!`。429 回队尾沿用既有链路：统一入口 `retryable_status(429)` 继续降级链、`failover.sink` 已把兜底来源追加链尾、Key 池 429 冷却后换下一把（候选耗尽直接 429，不死等）。超并发为公平信号量 FIFO；本次修正「排队超时被记成失败」：供应商来源 / 账号闸与 Key 级闸的排队超时不再 `record_failure` / `note_key_failure`（本地闸不是上游失败，不冷却）。测试：`scope_supports_group_expansion_and_account_exclusion`，`apikey` 79 passed、gateway 全量 1507 passed。
- 网关钩子 onProvider / onAccount + HMAC 假名（§5.2 B4 / Wave B B2）落地：`middleware` 的 `Hook` 增 `OnProvider` / `OnAccount`，`Middleware` trait 增 `on_provider` / `on_account`，链执行器增 `run_provider` / `run_account`（复用单条 / 整链超时、panic 隔离与 `onError` fail-open）；新增 `ProviderCtx` / `AccountCtx`（只带来源 / 模型 / 尝试序号 / 入站路径，不含正文），`middleware::account_ref` 用 HMAC-SHA256（`sha2` 现成依赖，标准 ipad/opad 构造）生成 `acct_<32hex>` 假名；调用点：供应商来源每次 Key 尝试一次（`sources/provider.rs`），上游平台每次账号尝试一次（`sources/upstream.rs` 固定账号 / 轮换 / 单账号三条路径）；`Reject` 按 `reject_status` 中断请求。测试：`attempt_hooks_fire_once_per_attempt_with_hmac_account_ref` / `attempt_hooks_reject_stops_before_account_hook` / `account_ref_is_stable_hmac_pseudonym`，gateway 全量 1510 passed。诚实边界：假名密钥进程级随机（重启后不可关联，换取 uid 永不入审计）；OTLP 导出按 §0.1「可选」未做，Observer 分层沿用既有 `observability.rs`。
- 拒绝学习 sentShapes（§5.2 B5 / Wave B B3）落地：新增 `gateway/src/outbound/reject_learning.rs` —— 从 400 文案解析被拒绝字段（覆盖 `Unrecognized request argument supplied:` / `Unsupported parameter|field` / `Unexpected field` / `Unknown name "x"` / `Invalid parameter` / `"x" is not allowed`），只收录请求体里真实存在的**顶层**字段并保护请求骨架（`model/messages/input/contents/stream/tools/system`）；`sources/provider.rs` 出站前按记忆剥离，400 时剥离后**同 Key 重试一次**（`passErrors` 透传模式不重试），学到后写入进程内记忆（键 = host + 模型族；模型族去掉末尾日期 / `vN` 段；上限 256 条，不落盘）。测试：`parses_common_unsupported_field_messages` / `model_family_strips_trailing_versions_and_dates` / `learns_once_and_strips_only_known_top_level_fields` / `learn_ignores_fields_not_present_or_protected` / `memory_is_bounded` / `b3_reject_learning_strips_unsupported_field_and_retries_same_key`（两次请求：首次带字段 400 → 重试已剥离；同 host+模型族的下一次请求出站前直接不带字段），gateway 全量 1516 passed。
- 隐私规则对齐（§5.2 B10 / Wave B B7）：`privacy_mask/engine.rs` 规则表补齐 gitleaks 高频规则族 —— 阿里云 `LTAI`、腾讯云 `AKID`、GitLab runner（`glrt-` / `gldt-` / `glptt-`）、Shopify（`shpat_` 等）、Google OAuth client secret（`GOCSPX-`）、Linear（`lin_api_`）、Postman（`PMAK-`）、Figma（`figd_`）、Notion（`ntn_`）、Replicate（`r8_`）、Perplexity（`pplx-`）、Mailgun（`key-`+32 hex）、Twilio（`SK`+32 hex）、Telegram Bot、Discord Bot、Slack / Discord Webhook URL、AWS Secret Access Key 上下文形态；熵检测类通用规则刻意不引入（只按显式前缀 + 上下文匹配，避免误伤随机串）。测试：`gitleaks_aligned_rules_cover_cloud_tools_and_webhooks`（12 组样例逐条断言命中 kind + 掩码 + 回填还原），`privacy_mask` 29 passed。
- 收尾（2026-12-27，全部落地、无挂起项）：
  - **旧壳 / CSS 清理收尾**：删除无引用 Tauri 模板残留 `src/App.css` 与空目录 `src/pages`，`scripts/parity/legacy-pages.json` 清空为空基线（仍保留门禁防回流）；`check-legacy-freeze` / `check-dead-code` 通过。
  - **墓碑键**：已按 B2 / Q10 完整落地（清密钥 + 代理/账号代理 / 自定义头，写 `tombstonedAt` + `purgeAfter`，列表与带密通道过滤、TTL 物理清理、同 id 复活），不再依赖「providers 切换语义」；本轮补清 `keys[*].proxy` / `transport.proxy` / `account_pool.account_proxies`。
  - **C3 S2/S3**：S2 目标 Agent 选择 + 新会话打开（core 命令注册表 + 黄金文件对拍 + Tauri `mode/cwd` 回传 + 前端目标区与打开按钮）；S3 逐 Agent 核对无公开导入接口，能力表为空、UI 只说明不放假控件（详见 [`AGENT-SWITCH-DESIGN-2026-12.md`](AGENT-SWITCH-DESIGN-2026-12.md)）。

> ⚠️ **2026-12-30 勘误（D69 / DP-6）**：上文「各 Agent 无公开导入接口、能力表为空」已被上游 Magpie 固定 SHA `1161d7fa` 源码证伪：上游存在 `opencode session import --standalone` 官方 CLI 导入与 6 个客户端原生转录写入器。按 D69 正式拍板，本仓会话交接采用三级 Carry（L1 摘要 + L2 原生写入 + L3 官方 CLI 导入），开启前强制预览目标路径、备份与用户确认（见 `DECISIONS.md` D69）。

  - **P3 HostRuntime 收敛**：新增泛型 `HostRuntime<P: GatewayProduct>`（`gateway_registry.rs`）与内部 `HostOps`，四个网关模块改 type alias，`apply_all` / `snapshots` 统一遍历，命令层 `State<'_, XxxGatewayRuntime>` 零改动。
  - **审查修复**：固定窗口 + 模型限定落桶、`host_is_loopback` 前缀绕过、墓碑清代理、`txn_write` 失败清理与软链写穿、额度状态拒绝串味与 pace 撞线边界、拒绝学习 camelCase 字段、`scope_allows` 精确匹配、深链 `platform` 透传（含 quota 筛选）。
  - **参考项目二轮吸收**：Codex `.jsonl.zst/.zstd` 压缩转录读取（列表 / 详情 / 用量）；Windows 原子替换 rename 瞬时占用重试；待办与不采纳清单见 [`CC-SWITCH-MAGPIE-ROUND2-2026-12.md`](CC-SWITCH-MAGPIE-ROUND2-2026-12.md)。
- 其余条目均已落地。

### 5.3 只借鉴思想，不搬代码

| 思想 | 来源 | 我们怎么做 |
|:--|:--|:--|
| 策略只输出"顺序"，不碰 IO | magpie `Strategy` | 在 `pool/pick.rs` 外包一层 `PickStrategy` 纯函数；不做 `Seat` 全字段快照 |
| 非法顺序 fail-open | magpie `Apply` | 策略返回空/越界时回落到现有四因子顺序 |
| 切换 vs 累加二元语义 | cc-switch `AppSpec.additive` | `ClientSpec` 增 `additive: bool`，驱动"覆盖式 / 合并式"写入与 UI 文案 |
| 契约测试测 CI 本身 | cc-switch `ciWorkflow.test.ts` | 只借用"CI 配置可被断言"这一点，写一条最小检查 |

### 5.4 明确不采纳（附理由）

| 不采纳 | 理由 |
|:--|:--|
| 四协议全互转（OpenAI ↔ Anthropic ↔ Gemini ↔ Responses） | 现有三向已覆盖真实客户端；全互转是 12 万行维护负担 |
| 19 客户端横向复制适配 | 我们只需 20 个 Agent 的三类能力（接入/会话/插件），用一张表 + 适配器 |
| 巨型单文件（9247 行 provider、7942 行 handlers） | 与本仓"拆域模块"方向相反 |
| 手写前后端类型镜像 | 先用黄金对拍；`ts-rs` 留到 P6 评估 |
| JSON 文件真源 + 多进程文件锁 | Tauri 单进程 + IPC，用内存状态 + 单一写者 |
| JSONL 账本 + 自研二进制索引 | 本仓已有 SQLite/region 化账本，查询更简单 |
| 进程内 JS 中间件 | Rust 侧无等价低成本方案；保留静态钩子/声明式配置 |
| cc-switch 的 2040 行 App 巨型状态机 | 用 route-registry 单表 + 按页拆 hook |

### 5.5 参考项目优点全量吸收清单

> 口径：**能兼容的优点全部纳入**；✅ 已具备（不再重复造）· 🟡 部分/需对齐 · ❌ 缺。
> 本表是"尽可能集成优点"的总账，§5.1/§5.2 是其中需要新写代码的子集。

#### A · 配置写入与客户端适配（cc-switch）

| # | 优点 | 本仓现状 | 决策 | 阶段 |
|:--:|:--|:--:|:--|:--|
| A1 | 能力表单表 + 黄金对拍 | ✅ | 吸收 | P4-A1 |
| A2 | 原子写 + 0600 | ✅ | 已具备 | — |
| A3 | 保序补丁器（解析失败绝不从空文档重写） | ✅ | 吸收 | P4-A2 |
| A4 | 跨文件事务 + pending 前滚 | ✅ | 吸收 | P4-A3 |
| A5 | 事务强化：hash 冲突重试 / 首写字节备份 / 软链解析 / bigint 安全 | ✅（hash 重试 3 次、首写字节备份、bigint、软链写穿已落地） | 吸收 | P4-A3 |
| A6 | 墓碑键（删除键先写空值、TTL 后真删、崩溃续删） | ✅ | 吸收 | P4-A3 |
| A7 | `additive` 切换/累加二元语义 | ✅ | 吸收 | P4-A1 |
| A8 | `AppType` 无 serde + `FromStr` 别名表 | 🟡 | 借鉴 | P4-A1 |
| A9 | 双语 `Localized` 错误 + "AppError 与 String 等价"断言 | ❌ | 吸收 | P4-A4 |
| A10 | 结构化错误 `{code, context, suggestion}` | 🟡 | 改造 | P4-A4 |

#### B · 前端体验（cc-switch）

| # | 优点 | 本仓现状 | 决策 | 阶段 |
|:--:|:--|:--:|:--|:--|
| B1 | 路由级懒加载 | ✅ | 已具备 | — |
| B2 | 空闲预取 `preloadOnIdle` | ✅ | 吸收 | P6 |
| B3 | 窄订阅 store（编辑态不触发整页重渲染） | ❌ | 吸收 | P2 |
| B4 | i18n 按需语言包 + 后端设置校正 | ✅ | 已改造 | P6（按需语言包已落地；后端校正已落地） |
| B5 | 独立托盘 WebView 与主窗共享命令 | ✅ | 已具备 | — |
| B6 | 统一命令面板（cmdk） | ✅ | 已具备 | — |
| B7 | 拖拽排序（`@dnd-kit`）/ CodeMirror 配置编辑 | ❌ | 按需吸收 | P6 |
| B8 | 订阅额度四态 + pace（提前撞线预测） | ✅ | 改造 | P4-B4 |
| B9 | 用量三源合并 + 成本/缓存/首 token | 🟡 | 改造 | P4-C1 |

#### C · 网关与调度（cc-switch + magpie）

| # | 优点 | 本仓现状 | 决策 | 阶段 |
|:--:|:--|:--:|:--|:--|
| C1 | 选号四因子 + 成本分层 + Top-N + 防惊群 | ✅ | 已具备 | — |
| C2 | 策略只输出顺序 + `Exact/ByUse` 代价声明 + fail-open | 🟡 | 改造 | P4-B1 |
| C3 | 失败分级冷却（余额/配额/429/其他） | ✅ | 已具备 | — |
| C4 | 多窗口限额（N 天/N 小时/账号/UsedPct/成本/模型限定） | ✅ | 吸收 | P4-B1 |
| C5 | 账号组 `@group` / 排除 `!account` / 缺失组 fail-closed | ✅ | 改造 | P4-B6 |
| C6 | 429 回队尾 `Sink` | ✅ | 改造 | P4-B6 |
| C7 | MaxRPM 滚动窗口 | ✅ | 已具备 | — |
| C8 | 超并发无界 FIFO 等待且不计失败 | ✅ | 核对后补 | P4-B6 |
| C9 | 会话亲和（提示缓存粘性） | ✅ | 已具备 | — |
| C10 | 熔断器（4 次打开 / 2 次半开关闭 / 60s） | ✅ | 吸收 | P4-B5 |
| C11 | failover 去重（`app:provider:route_revision`） | 🟡 | 改造 | P4-B5 |
| C12 | onProvider / onAccount 钩子 + HMAC 假名 | ✅ | 吸收 | P4-B2 |
| C13 | onUsage / Observer 分层 + OTLP 导出 | 🟡 | 改造 | P4-B2 |
| C14 | 拒绝学习（sentShapes） | ✅ | 吸收 | P4-B3 |
| C15 | 路由 trace / 决策台账 | ✅ | 已具备 | — |
| C16 | 浏览器来源守卫（DNS rebinding / web origin） | ✅ | 改造 | P4-B7 |
| C17 | 请求体上限 / 超时四段 / SSE keepalive | ✅ | 已具备 | — |
| C18 | 隐私脱敏（gitleaks 规则集） | ✅ | 改造 | P4-B7 |
| C19 | 模型价格自动同步（models.dev） | ✅ | 已具备 | — |
| C20 | 峰谷价 / 计费倍数 / 额度 reservation | ✅ | 改造 | P4-B8 |

#### D · 会话与用量（cc-switch + magpie）

| # | 优点 | 本仓现状 | 决策 | 阶段 |
|:--:|:--|:--:|:--|:--|
| D1 | 会话增量指纹缓存（`mtime+len`） | ✅ | 吸收 | P4-C1 |
| D2 | FTS5 正文搜索 + rowid 区间重建 | 🟡 | 改造 | P4-C1 |
| D3 | turns 纯函数折叠 + 虚拟列表 | 🟡 | 改造 | P4-C1 |
| D4 | 删除安全边界 / 不可删来源提示 | ✅ | 已具备 | — |
| D5 | 每会话 token / 成本 / 缓存 | ✅ | 吸收 | P4-C1 |
| D6 | 继续会话（同 Agent） | 🟡 | 改造 | P4-C2 |
| D7 | 换 Agent 继续 | ❌ | 先设计 | P4-C3 |
| D8 | 网关对话记录（按 session 聚合） | ❌ | 吸收 | P4-C4 |
| D9 | 三源用量（代理/会话回算/订阅额度） | 🟡 | 改造 | P4-C1 |

#### E · 工程质量与治理（cc-switch + magpie）

| # | 优点 | 本仓现状 | 决策 | 阶段 |
|:--:|:--|:--:|:--|:--|
| E1 | 死命令 / 死 wrapper 门禁 | ❌ | 吸收 | P0/P5 |
| E2 | 黄金文件对拍 | ❌ | 吸收 | P4-A1 |
| E3 | locale parity / readme parity | ❌ | 吸收 | P5 |
| E4 | knip 死代码检测 | ❌ | 吸收 | P5 |
| E5 | CI 测 CI 配置本身 | ❌ | 借鉴 | P5 |
| E6 | nextest + race 分片 | 🟡 | 借鉴 | P5 |
| E7 | LESSONS 复盘机制 | ❌ | 吸收 | P5 |
| E8 | 代码规范文档（失败读取=未知、修到所有兄弟分支） | 🟡 | 吸收 | P5 |

> 统计：56 项中 ✅ 已具备 12 项、🟡 部分 23 项、❌ 缺 21 项。
> ❌ 的分布：P4 13 项、P5 5 项（含 P0 的 E1）、P6 2 项、P2 1 项；无一项属于"必须照搬其代码"，均按本仓结构重写。

---

## 6. 实施阶段

> 规模档位：S（≤1 个工作日量级）/ M（数个工作日）/ L（一到两周量级）。不写具体工期。

### P0 · 对账与冻结（S）

**目标**：把"保持 main 做得好的功能"变成可执行门禁，并冻结旧壳。

1. **能力回归清单**（30–40 条），每条四元组：`id | 用户可见行为 | 锚点（命令名/文件/导出） | 验证方式`。
   起步清单（全部已在 main 上发布过）：
   - 账号：从客户端导入（WB / Trae / Qoder / 豆包）、WebUI 导入走余额校验、macOS 豆包登录态识别、账号回收站、批量刷新、失效登录态不覆盖账号库
   - 额度：外部额度（EXTERNAL-CREDITS）、徽章"此后 20 小时内"口径、豆包上游用户名、Qoder 未计费回答提示
   - 网关：账号池默认顺序（限流才换）、选号认"凭据已失效"、粘性可被更显著临期打破、统一网关命名空间可见性、密钥授权原地修改
   - 更新：升级说明态支持卡、收款码支持卡、`DonateQrGrid`
   - 平台：托盘/窗口状态、`npm/platform` 打包、Linux WebUI 兜底
   - CI：reopen issue workflow、mac-arm64 交叉编译
2. **新增 `scripts/check-main-parity.cjs`**：读取 `scripts/parity/capabilities.json`，逐条断言锚点存在（命令名在 `lib.rs`/`api/` 注册表、文件存在、导出存在）。缺失即非零退出。
3. **冻结旧壳（门禁化，不逐个改注释）**：新增 `scripts/check-legacy-freeze.cjs` + `scripts/parity/legacy-pages.json` —— `src/pages` 只允许删除、不允许新增；`src/pages` 之外的 `@/pages/` 引用只允许 4 个已知文件。新增功能只进 `src/v4`。
4. **拍板 Q1–Q8**（见 §9，已全部采纳）。

**P0 完成记录（2026-12-27）**：
- `scripts/parity/capabilities.json`：30 条能力锚点；
- `scripts/check-main-parity.cjs`：30/30 通过，已挂 `npm run check:parity` 并进入 `build` 链；
- `scripts/check-legacy-freeze.cjs` + `scripts/parity/legacy-pages.json`：基线 44 文件、外部引用 4 个，已挂 `npm run check:freeze` 并进入 `build` 链；
- Q1–Q8 已拍板（§9）。

**验收**：`node scripts/check-main-parity.cjs` 绿；`node scripts/check-legacy-freeze.cjs` 绿；`npm run check:api` 绿；清单入本文附录 A。
**回滚**：纯新增脚本与注释，无运行时改动。

### P1 · 单壳（M）

**目标**：v4 成为唯一产品面；旧路由永久重定向；旧页面按批次删除。

> 交互层展开（逐页交互、深链协议、10 条任务流、S1–S6 切片）见 [`PROTOTYPE-FUSION-INTERACTION-2026-12.md`](PROTOTYPE-FUSION-INTERACTION-2026-12.md)。

1. **先补 v4 深链协议（P1 前置，小改）**：
   现状：v4 的平台筛选与页面分区只存在 `useV4Store`（`v4Tabs[dest] = "p:<product>:<section>"`、`platformFilter`），URL 不带状态；旧 `/trae/*` 直接跳 `/v4/accounts` 会落到"上次选中的平台"，不一定还是 Trae。
   目标：`/v4/:dest?platform=<all|workbuddy|trae|qoder|external>&tab=<gen:x|p:product:section>` 首次挂载时写入 store；额度页 `?tab=quota|usage|cost` 写 `quotaTab`。URL 只做一次性输入，之后仍以 store 为准。
2. **LegacyRedirect 映射表**（`src/App.tsx`，永久保留）：

| 旧路径 | 新路径 | 说明 |
|:--|:--|:--|
| `/` | `/v4/overview` | 已有 |
| `/s/:scope/:dest` | `/v4/:dest?platform=<platformOf(scope)>` | `usage`→`quota`；scope 前缀映射到 platform key |
| `/aggregate` | `/v4/accounts?platform=all` | Q2：并入账号页"全部平台" |
| `/overview` | `/v4/overview` | — |
| `/token-stats` | `/v4/quota?tab=usage` | 旧 UsagePage 的 token 四视图 → v4 用量 tab |
| `/credit-stats` | `/v4/quota?tab=quota` | 旧积分视图 → v4 额度 tab |
| `/api-service` | `/v4/gateway` | — |
| `/config` / `/plugins` / `/trust` / `/settings` | `/v4/<同名 dest>` | 已存在 `LegacyScopeRedirect` 的继续沿用 |
| `/trae` | `/v4/accounts?platform=trae` | — |
| `/trae/accounts` | `/v4/accounts?platform=trae` | — |
| `/trae/token-stats` | `/v4/quota?platform=trae&tab=usage` | — |
| `/trae/credits` | `/v4/quota?platform=trae&tab=quota` | — |
| `/trae/api-service` | `/v4/gateway?platform=trae` | — |
| `/trae/settings` | `/v4/settings?platform=trae` | — |
| `/trae/config` / `/trae/plugins` / `/trae/trust` | `/v4/<dest>?platform=trae` | — |
| `*` | `/v4/overview` | 已有 |

3. **两份 dest 表合一**：`route-registry.tsx` 为唯一源；`registry.ts::DESTINATIONS` 改为从 `ROUTES` 派生，或直接标 `@deprecated` 并只服务重定向。
4. **旧页面删除三批**（每批先填能力 diff，见下表）：
   - 批次 1（无独有能力，先删）：`QoderPendingPage`、`PlatformDestinationPage`、`IrPlaceholderPage`、`TraeSessionsPage`（结构化空态）
   - 批次 2（需先做能力 diff）：`UsagePage`、`SettingsPage`、`TraeSettingsPage`、`OverviewPage`、`ExternalProviderPage`
   - 批次 3（最后，全部被 v4 超集覆盖）：`AccountsPage`、`AggregateAccountsPage`、`SessionsPage`、`ApiServicePage`、`Trae*Page`、`Qoder*Page`
5. **删除旧 Layout / 侧栏 / 旧 CSS 入口**：只保留 `?window=companion` 与 `V4Companion`。

**P1 页面能力 diff 表（删除前必须逐行确认）**：

| 旧页面 | 主要能力 | v4 对应 | 删除前提 | 批次 |
|:--|:--|:--|:--|:--:|
| `QoderPendingPage` | 结构化"未接入"空态 | v4 平台分区空态 | 无独有能力 | 1 |
| `PlatformDestinationPage` / `IrPlaceholderPage` | 占位空态 | v4 各真实页 | 无独有能力 | 1 |
| `TraeSessionsPage` | "暂不支持会话"说明 | v4 会话页平台筛选 | 文案/空态等价 | 1 |
| `UsagePage` | trend / models / sessions / keys / credits 五视图 | `QuotaPage` 3 tab（quota/usage/cost）+ 质量子页签 | keys/credits 子视图在 v4 有落点 | 2 |
| `SettingsPage` | 通用设置 + 更新 + 备份 | `RealSettingsPage` | 更新/备份/关于三组行齐全 | 2 |
| `OverviewPage` | 概览 KPI / 签到 / 风险 | `OverviewPage` | KPI 与风险卡口径一致 | 2 |
| `ExternalProviderPage` | 外部平台六页 | v4 平台 tabs（doubao/loomy/raccoon） | 三分区与六页能力对齐 | 2 |
| `AccountsPage` | 账号列表/导入/回收站/批量操作 | v4 `AccountsPage` + `features/accounts` | v4 为超集；逐项核对聚合/回收站/导入 | 3 |
| `AggregateAccountsPage` | 跨平台聚合 | v4 账号页 `platform=all` | 聚合筛选与批量操作保留 | 3 |
| `SessionsPage` | 会话副本/关联/同步 | v4 `features/agent-sessions` | v4 为超集 | 3 |
| `ApiServicePage` | 网关配置/密钥/日志 | v4 `GatewayPage` + `features/gateway` | 四网关入口与日志筛选齐全 | 3 |
| `Trae*Page` / `Qoder*Page` | 平台账号/用量/网关/设置 | v4 平台 tabs | 逐页能力对齐 | 3 |

> 规则：每一行必须填"已覆盖"或"明确放弃 + 理由"；未填的行不得删除对应页面。删除后同步更新 `scripts/parity/legacy-pages.json`（缺失不算失败，但不再允许新增）。

**验收**：`vite build` 后 `dist/assets` 不再出现 19 个旧页面 chunk；所有旧深链 200/重定向且不 404；`npm run build` 全绿；`check:pages-base`/`check:primary`/`check:freeze` 绿。
**回滚**：每批一个 commit；删除前打 tag；旧路由重定向永久保留，回滚只需恢复页面文件。

**P1 进展（2026-12-27）**：
- 已落地 S1 深链解析：[`src/v4/deep-link.ts`](../../src/v4/deep-link.ts) + [`src/v4/__tests__/deep-link.test.ts`](../../src/v4/__tests__/deep-link.test.ts)（14 条）；`V4App` 挂载时一次性写入 store，同一 URL 只应用一次。
- 已修复 ConfigCenter 读取 `v4Tabs.config`：命令面板 / 概览 / 扩展页的跨页定位不再停在 MCP 页。
- 范围说明：`agent` 本轮只接账号页（store 有 `accountAgent`）；额度 / 会话的 Agent 筛选仍是页面内 state，待 S3/S4 上提后再接。
- 已落地 LegacyRedirect：`src/v4/legacy-route.ts` + 7 条单测；`/s/:scope/:dest`、`/trae/*`、`/aggregate`、`/overview`、`/credit-stats`、`/token-stats`、`/api-service`、`/settings` 全部重定向到 v4；`LEGACY_SHELL_ENABLED=false` 保留旧元素一个版本用于回滚。
- 已清理 orphan drawer `impact`（`V4Drawers` case + `store` 类型），`check:primary` 从 1 ERROR 恢复到 0 ERROR / 0 orphan。
- 旧壳三批删除（2026-12-27 用户指示「继续处理直至没有剩余项」，Q1 的发布观察期提前结束）：`src/pages/**` 44 → **0**；旧壳 Layout / 顶栏 / 作用域选择器 / 命令面板 / 应用菜单 / 聚合与用量旧组件等约 120 个文件删除；`App.tsx` 现只保留 `/v4/*`、根路径与旧深链 `Navigate`、全局 Tooltip / Toast / 风险确认 / 打赏 / 只读拦截器 / 语言校正。`DESTINATIONS` / `NAV_GROUPS` / `BOTTOM_DESTINATIONS` 标 `@deprecated`（仅服务未删的旧 helper 与兼容测试；产品路由唯一真源是 `src/v4/route-registry.tsx`）。`check:legacy-freeze`：基线 44 / 当前 0 / 外部引用 0；`check:dead-code`：863 文件 / 孤儿 3（基线）/ 新增 0。构建产物 141 → **36** 个 JS，首屏 1,705.4 → **1,413.8 KB**，`index` 1,256.11 → **808.11 kB**（旧页面 chunk 全部消失）。
- 待做：无（旧壳删除完成；`DESTINATIONS` 等仅因未删的旧测试保留，测试清理时可一并删除）。
- 验证：`npx vitest run src/v4` 167 文件 / 1,489 项全过；全量 `npm run test:unit` 243 文件 / 2,375 项通过（2 skipped）；`npx tsc --noEmit`、`check:api`、`check:scope`、`check:pages-base`、`check:primary`、`check:parity`、`check:freeze`、`npm run build:fast` 全绿。

### P2 · 单数据层（M）

**目标**：一套 store、一套 IPC、demo 不进生产包。

**P2 数据归属表（迁移前先定 owner）**：

| 数据域 | 当前来源 | 目标 owner | 消费者 | 迁移动作 |
|:--|:--|:--|:--|:--|
| 账号 / 状态 / 积分 | `stores/accounts.ts`（主）+ `useAggregateAccounts` + `useAgentAccounts` + `listUpstreamAccounts` | `stores/accounts.ts`（主）+ `stores/resources.ts`（只读快照） | 账号页 / 概览 / 额度 / 侧栏 | `useAccountsData` 去掉 API 调用，只做 join 与投影 |
| 网关配置 / 状态 / Key / 策略 | `stores/gateway.ts` | 同左 | 网关页 / 密钥 / 路由 | 保持 |
| 会话副本 | `stores/sessions.ts` | 同左 | 会话页 | 保持 |
| Trae / Qoder / 外部只读快照 | `stores/resources.ts` | 同左 | 平台分区 | 保持 |
| 备份选择 / 预览 | `stores/backup.ts` | 同左 | 设置 / 备份 | 保持 |
| UI 偏好 / 页签 / 插件开关 / 规则 | `v4/store.ts` + `store/seed.ts` | `v4/store.ts` 拆 slice：`ui` / `tabs` / `plugins` / `rules` | 全站 | seed 只留初始值；持久化只留 `ui` / `tabs` / `plugins` |
| demo 数据 | `src/lib/demo/*` | 无（构建期别名） | 截图 / demo | 不进生产包 |

**四条纪律**：
1. API 调用只允许出现在 `src/lib/api/*` 与 `src/stores/*`；`useAccountsData` 只做投影，不再直接 `api.*`。
2. 同一文件禁止同时 import `useAccountsStore` 与 `useV4Accounts`（扩 `check-store-selectors`）。
3. `v4/store.ts` 持久化白名单：`ui` / `tabs` / `plugins`；`rules` 等业务数据不落 localStorage。
4. demo 只经 `VITE_DEMO_MODE=1` 的 alias 进入 demo build；生产包不得出现 `src/lib/demo/*`。

**验收**：生产包无 demo chunk；`npm run dev:demo` 与截图流程可用；`npm run test:unit` 绿；`check:store-selectors` 绿。
**回滚**：alias 是构建期开关，回滚只需改 `vite.config.ts`；store 投影层可短期并存。

**P2 进展（2026-12-27）**：
- 移除 `V4App` 的双数据源：`useV4Accounts` 增 `version` 投影，V4App 不再直接 import `useAccountsStore`。
- `check-store-selectors` 新增规则：同一文件禁止同时 import `useAccountsStore` 与 `useV4Accounts`（`useAccountsData.ts` 为唯一投影层，豁免）；当前通过。
- 验证：`npx tsc --noEmit` 通过；`npx vitest run src/v4` 167 文件 / 1,489 项全过；`npm run check:store-selectors` 通过。
- demo 构建期隔离：`vite.config.ts` 在非 demo / 非测试构建里把 `@/lib/screenshot-demo` 与 `@/lib/demo/accounts-auth` alias 到同形替身（`screenshot-demo.prod.ts` / `accounts-auth.prod.ts`），`src/lib/demo/**` 不进生产包；新增 `scripts/check-demo-isolation.cjs`（扫 `dist/assets/*.js` 的 demo 哨兵 `sk-ext-demo`）并接入 `npm run build` 末尾。验证：生产 `vite build` 后 116 个 JS 无哨兵；`VITE_DEMO_MODE=1` 构建仍有 1 个哨兵文件（demo 站保留真实实现）；`npx tsc --noEmit` 绿、demo 相关 3 个测试文件 275 passed。
- 账号页额外只读数据源迁入 `src/stores/account-sources.ts`：Qoder 积分 / 外部平台账号 / 上游账本账号 + 2API 实况由 store 取数（失败口径：Qoder 单作用域空表、外部单家空列表、上游列表失败空快照），`useAccountsData` 不再直接调 `api.*`（只剩 `isDemoMode()` 环境判定），只做 join 与投影；缓存仍在 `stores/resources` 的通用快照层。验证：`npx tsc --noEmit` 绿；账号与 v4 页面相关 43 文件 / 324 tests 全过。
- `v4/store` slice 拆分：新增 `store/types.ts`（共享类型）与 `store/slices/{ui,tabs,plugins,rules}.ts`，`store.ts` 只做组合、persist 迁移与平台常量，并 re-export 既有类型/单表保持导入路径不变。persist `version` 升至 2，白名单只留 `ui` / `tabs` / `plugins`；旧快照里的业务数据（rules / middleware / 遮罩 / 审计 / accountOverrides 等）迁移时丢弃 —— 真实页面走 core `v4-policies.json`，演示数据只活在内存态（不落 localStorage 形成第二真源）。验证：`store-persist.test.ts` 3 例按新语义重写；`npm run build` 全绿（含 `check:store-selectors`、`test:unit`、`check:demo-isolation`、`check:first-load`）。
- 待做：无（账号投影与 store slice 均已拆分；后续新增状态按 slice 归位）。

### P3 · 单网关内核（L）

**目标**：四个监听共享一个注册表与一套服务；**不合并 Router / State / Key 库**。

**现状（不要重复造）**：`crates/buddy-switch-gateway/src/lib.rs:412` 已有 `GatewayProduct` trait（`OWNED_PATHS` / `shared_state` / `is_enabled` / `router` / `spawn_listener`），`:453` 已有泛型 `GatewayHost<P>`（`start/stop/is_running/addr/take_handle/set_handle`）。四个宿主的差异只在 **Tauri 侧四个同形 Runtime 结构**与 `lib.rs` 四段 `spawn + apply()`。

1. 新增 `src-tauri/src/gateway_registry.rs`，先做**无状态注册表**（不移动四个 Runtime，命令层零改动）：
   ```rust
   pub struct HostSnapshot { pub namespace: &'static str, pub running: bool, pub addr: Option<String> }
   pub struct HostApplyResult { pub log_tag: &'static str, pub result: Result<Option<String>, String> }
   pub async fn apply_all(app: &AppHandle) -> Vec<HostApplyResult>;
   pub fn snapshots(app: &AppHandle) -> Vec<HostSnapshot>;
   ```
2. `src-tauri/src/lib.rs` 的四段 `spawn + apply()` 改为一段 `gateway_registry::apply_all(&handle)`；四个 Runtime 仍由 `app.manage` 单独托管，单宿主失败只记该 host 的 error，不阻断其它宿主（沿用现有"互不牵连"语义）。
3. **后续收敛（M2 之后）**：再把四个 Runtime 收进 `HostRuntime` enum / `app.manage(GatewayRegistry)`，并新增 `gateway_runtime_status` 命令；届时再改命令层的 `State<...>` 取用与契约测试。
4. **共享服务（已具备，无需再注入）**：日志 `RequestLog::record` 统一 `emit_from_log_entry`；`observability.rs` 的 `OBSERVERS` / `latency_ledger.jsonl` / `byte_ledger` 都是进程级全局；四个宿主共用 `RequestLog`，因此天然共享观测。P3 只读同一份快照，不再新增 `Arc` 注入。
5. 管理面聚合：`gateway_runtime_status` 返回 `Vec<HostSnapshot>`；前端 `features/gateway/unified-runtime` 只读这一份；旧的四个 `*_gateway_status` 命令保留一个版本作为兼容别名。
6. **明确不做**：不 merge 四个 router；不合并四份 Key 库（Q4）；不重写 `GatewayProduct`。

**验收**：
- 四端口同时启动/停止；单宿主端口冲突时其余三宿主仍可用；
- `snapshots` 四行形状一致（namespace/running/addr；`enabled` 在后续管理面命令补齐）；
- 一次真实请求在统一账本可查；
- 守卫测试与 `cargo check -p buddy-switch-rust` 绿。

**回滚**：`GatewayRegistry` 先组合旧 Runtime（不替换）；`lib.rs` 保留四段旧调用一个版本，开关切回。

**P3 进展（2026-12-27）**：
- 新增 `src-tauri/src/gateway_registry.rs`：`apply_all` 按 wb → trae → qoder → unified 顺序应用；单宿主失败只记该宿主，不阻断其他；`snapshots` 返回四宿主 running / addr，启动后写一条 `gateway-registry` 摘要日志。
- `lib.rs` setup 的四段 `spawn + apply()` 收敛为一段注册表调用；四个 Runtime 仍单独 `manage`，命令层零改动。
- 守卫测试 `every_gateway_is_started_from_setup` 改为断言 setup 调用 `apply_all`、注册表覆盖四宿主且各调用一次 `.apply()`；`cargo check -p buddy-switch-rust` 27.68s 通过，该测试 1 passed。
- 已落地管理面聚合：Tauri `gateway_runtime_status` + server `GET /api/gateway/runtime-status` 同形返回 `{ hosts: [{ namespace, running, addr }] }`；前端 `GatewayRuntimeCard` 在网关概览显示「四宿主 Registry」；demo 夹具同步。
- 验证：`check:api` routes=510 / call=510 / server=480 / invoke=527 / demoCase=227；`cargo check -p buddy-switch-rust -p buddy-switch-server` 24.77s 通过；`npm run build:fast` 8.18s 通过。
- 共享观测审计（2026-12-27）：**已具备，无需 Arc 注入** —— `RequestLog::record`（`logging.rs:524`）统一 `emit_from_log_entry`；`latency_ledger_path()` 为全局 `store_dir/latency_ledger.jsonl`；`OBSERVERS` / `PER_NAME_COUNTERS` 是进程级全局注册表；四宿主共用 `RequestLog`，天然共享观测。
- 守卫测试 `logging::tests::request_log_record_emits_to_shared_observability`：1 passed，锁住「record 必须广播」这一共享观测前提。
- 待做：`HostRuntime` enum / `app.manage` 收敛（**可选清理**，不影响验收）；KPI 跨宿主聚合直接读同一份全局账本。

### P4 · 能力补齐（L，三波）

#### Wave A · 数据正确性（依赖 P2/P3）

| 任务 | 落点 | 验收 |
|:--|:--|:--|
| A1 `ClientSpec` 表 + 黄金对拍 + `additive` 语义（已落地） | `core/modules/agent_wiring.rs`（扩展现有 `TARGETS`）、`tests/golden/agent_targets.json`、`src/lib/__tests__/agent-wiring-golden.test.ts` | 新增一个 Agent 后端只改一处；前端镜像由对拍测试强制同步 |
| A2 保序补丁器 + fsync/软链/bigint | `core/modules/live_patch.rs`（已落地）；`config.rs::atomic_write_bytes` 的 fsync / 软链跟随已接 | 解析失败不改文件 ✅；JSON 顶层块 9 条单测（含 JSONC 注释保真、bigint、自检拒绝）✅；TOML/ENV/YAML 块外保真由 `marked_block_preserves_user_content` 覆盖 ✅；软链解析 ✅（最多 8 跳、相对链接按链接所在目录解析，`atomic_write_follows_symlink_target`） |
| A3 跨文件事务 + 墓碑键（已落地） | `core/modules/txn_write.rs`（已接 `agent_wiring::apply` 与启动恢复）；墓碑键落在 providers 删除语义层 | 第 2 个文件失败 → 第 1 个回滚 ✅；崩溃 → 启动前滚 ✅；hash 冲突 3 次后放弃 ✅；墓碑：删除先清空全部密钥（主 Key / 多 Key 池 / 协议槽 / 客户端私钥 / 自定义头 / 代理）→ 记录 `tombstonedAt + purgeAfter` → 24h 内对外不可见、到期或下次读取物理删除；同 id 重新保存即复活 ✅ |
| A4 错误本地化 + 结构化错误 | `src-tauri/src/error_envelope.rs` + `crates/buddy-switch-core/src/error.rs` | 双语 key；`{code, context, suggestion}`；AppError 与 String 等价断言 |
| A5 死命令门禁 | `scripts/check-api-contract.cjs` | 反方向差集为空 |

#### Wave B · 网关语义（依赖 P3）

| 任务 | 落点 | 验收 |
|:--|:--|:--|
| B1 多窗口限额 + 策略纯顺序 | `pricing.rs` + `apikey.rs` + `pool/pick.rs` 外挂 `PickStrategy` | Days/Hours/Account/UsedPct/Cost 各 1 条；每 key 3 条 limit 生效；非法顺序 fail-open |
| B2 onProvider/onAccount + onUsage/Observer（钩子已落地） | `middleware/mod.rs` + `sources/{provider,upstream}.rs` + `observability.rs` | 钩子各调用一次 ✅；超时 / panic fail-open ✅；审计不含正文 ✅；`account.ref` 为 HMAC 假名 ✅；Observer 分层已具备（OTLP 导出按 §0.1 可选，未做） |
| B3 拒绝学习（已落地） | `gateway/src/outbound/reject_learning.rs` | 400 一次后同进程不再发该字段 ✅（剥离 → 同 Key 重试一次 → host + 模型族记忆）；不落盘 ✅ |
| B4 订阅额度四态 + pace UI（已落地） | `core/modules/providers_quota.rs` + `usage_stats::forecast` | 四态展示 ✅；"按当前速度提前撞线"提示 ✅；无数据显示 `—` ✅ |
| B5 熔断器 + failover 去重 | 新增 `gateway/src/circuit_breaker.rs`；扩 `failover.rs` | 4/2/60s 默认；半开恢复；去重键生效 |
| B6 账号组权限 + 429 回队尾 + FIFO（已落地） | `apikey.rs` + `pool/entry.rs` + `sources/throttle.rs` | `@group`/`!account` 生效 ✅；缺失组 fail-closed ✅；429 回队尾 ✅（`retryable_status(429)` 继续降级链 / `failover.sink` 链尾，Key 池换号不死等）；超并发 FIFO 不计失败 ✅（排队超时不记 Key / 模型失败） |
| B7 浏览器来源守卫 + 隐私规则（已落地） | `gateway/src/browser_guard.rs` + 四网关 router 最外层；`privacy_mask/engine.rs` 规则表 | web origin / DNS rebinding 拒绝 ✅；gitleaks 高频规则族对齐 ✅（熵检测类通用规则刻意不引入） |
| B8 峰谷价 + reservation（已落地） | `pricing.rs` + `key_budget.rs` | 峰谷价与计费倍数生效 ✅（既有 `rateWindows` / 倍率链）；在途请求预留不超卖 ✅（`spent + reserved` 前检，RAII 释放） |

#### Wave C · 产品能力（依赖 P1）

| 任务 | 落点 | 验收 |
|:--|:--|:--|
| C1 每会话用量 + 增量指纹 + turns 折叠（已落地） | `agent_sessions.rs` meta + `agent_sessions_search_index.rs` + `features/agent-sessions/manager` | 列表与详情显示 token/费用/缓存（详情 ✅：token + 缓存 + 消息自带 costUsd；列表 ✅：Claude 扫描时聚合 `message.usage` 输出 meta `usage`，其余 provider 无自然聚合源暂缺、前端不显示而非造 0）；指纹命中不重扫 ✅（既有 `list_fingerprint`）；长会话折叠不卡 ✅ |
| C2 继续会话（同 Agent） | `agent_sessions_resume_terminal` + 会话详情 | 复用已有命令；生成可执行命令/深链；失败有可读原因 |
| C3 换 Agent 继续（S1 已落地） | [`AGENT-SWITCH-DESIGN-2026-12.md`](AGENT-SWITCH-DESIGN-2026-12.md)：不直转厂商私有格式，归一化转录导出 + 新会话引导（S1 纯前端 / S2 打开目标 Agent / S3 可选导入） | S1 ✅：会话阅读器 ⋯ 菜单「换 Agent 继续」→ 预览（轮数 / 消息 / 工具 / 图片 / 估算 token + 丢失项）→ 复制引导 prompt / 保存 `.md`；纯前端、只读源会话、无网络请求。S2/S3 按设计分期（需逐 Agent 验证公开启动 / 导入能力，默认不注入目标会话库） |
| C4 记录网关对话（已落地） | `gateway/src/logging.rs` 增会话标识；会话详情只读展示 | 后端 ✅：`UnifiedGatewayConfig.log_session_id`（默认 false）+ 统一入口 External / Upstream / Provider 日志附加 `sessionId`（`attach_session_id`，来源为会话头 / body 字段，不记正文）；前端详情 ✅：会话阅读页「网关对话」只读区块按 `sessionId` 过滤（最多 8 条 + 「还有 N 条」、无匹配整块隐藏、不展示正文）；前端开关 ✅：网关概览「会话标识日志 · log_session_id」真实读写（默认关，开/关均有审计与说明，不记正文） |
| C5 偏好层接 UI（已落地） | `app_prefs.rs` + 设置页 | 设置页真实读写 `app_prefs`（`RealSettingsPage`：`close_to_tray` / `auth_in_app` / `watch_agent_sessions`）；关掉入口 ≠ 不可达（URL 直达仍可用）✅ |
| C6 会话删除边界补齐（已落地） | `agent_sessions.rs` + `features/agent-sessions/*` | 不可删来源给出「到该工具里删」原因（`canDeleteSession` / `deleteBlockedReason`，含 SQLite 共享源）✅；后端删除前对 `sourcePath` 做安全校验（canonicalize、只允许 `.jsonl`、拒绝越界）✅ |

**Wave C 进展（2026-12-27）**：
- C1 详情用量落地：删除 `cc-reader/shims/usage-query.ts` 空桩，新增 `usage-summary.ts` 纯函数 —— 从读者已解析消息的 `meta.tokens` 聚合输入 / 输出 / 缓存写入 / 缓存读取（`realTotalTokens` = 四者之和，Anthropic 口径 input 不含缓存）；费用只在消息自带 `costUsd` 时求和，否则返回 `null`（**不按价表估算**）；无任何 usage 时返回 `null` 让汇总行隐藏（不造 0）。`SessionReader` 用 `useMemo` 计算并通过 toolbar 的 `usage` prop 传入。测试：`usage-summary.test.ts` 4 条（聚合 / 费用可选 / 空数据 / 非有限与负数忽略）。
- C1 列表 token（Claude 已落地）：`agent_sessions_claude.rs` 的列表扫描本就流式读完全文件，在 `ClaudeMeta` 增 `usage_*` 累计（兼容 `input_tokens` / `inputTokens` / `prompt_tokens` 等命名，取 `message.usage` 或顶层 `usage`），仅在真实见到 usage 时输出 meta `usage{inputTokens,outputTokens,cacheReadTokens,cacheWriteTokens,totalTokens}`（无 usage 不写键）。前端 `AgentSessionMeta.usage` 可选，会话列表行在消息条数后显示 `formatTokenCount(total) tok`（`data-role="agent-session-tokens"`，title 带输入/输出/缓存读写明细；`<1K` 原样、`K/M` 一位小数、缺失显示 `—`）。诚实边界：只覆盖 Claude（其余 provider 的列表解析不读消息用量，强行补需重扫整文件，暂不做）。测试：`scan_aggregates_message_usage_for_list`（两行 usage 合计 110/22/30/5、total 167；无 usage 会话不输出键）、`format.test.ts` 新增 `formatTokenCount` 用例。
- C2 继续会话：既有 `agent_sessions_resume_terminal` + 会话详情「在终端中续跑」+ 非桌面环境复制 `resumeCommand` 兜底，已满足验收（本轮未改）。
- C5 偏好层接 UI：`RealSettingsPage` 已真实读写 `app_prefs`（`close_to_tray` / `auth_in_app` / `watch_agent_sessions`），本轮核对通过。
- C6 删除边界：`canDeleteSession` + `deleteBlockedReason`（前端）+ 后端 `sourcePath` 安全校验（canonicalize / `.jsonl` / 越界拒绝）已具备，本轮核对通过。
- C3 设计稿：新增 [`AGENT-SWITCH-DESIGN-2026-12.md`](AGENT-SWITCH-DESIGN-2026-12.md)（待拍板）—— 明确不做厂商私有格式直转，采用「归一化转录导出 + 新会话引导」；含映射表、合规边界、S1/S2/S3 分期与风险，建议先做纯前端的 S1。
- C3 S1 落地（2026-12-27）：新增 `cc-reader/agent-switch.ts`（纯函数：`collectAgentSwitchStats` / `agentSwitchLosses` / `buildAgentSwitchPrompt`）与 `AgentSwitchDialog.tsx`（预览统计 + 丢失项 + 引导 prompt 预览 / 复制 / 保存 `.md`）；`SessionReaderHeader` ⋯ 菜单新增「换 Agent 继续…」，`SessionReader` 负责复制与 `sessionsApi.exportMarkdown` 保存。只读源会话、不改文件、不发网络请求；引导 prompt 复用 `transcriptToMarkdown`（思考默认不导出、工具保留摘要、图片只留文件名）。测试：`agent-switch.test.ts` 3 条（统计递归 / 引导结构 / 降级项随内容生成）。S2/S3 按设计稿分期，不在 S1 范围。
- C4 后端 + 详情落地：`UnifiedGatewayConfig` 新增 `log_session_id`（默认 false，键集契约同步）；统一入口 `dispatch_one` 仅在开关开启时用 `session_headers::session_key_of` 解析会话标识，经 `SourceLogContext.session_id` 传给 `logging::attach_session_id` 写入 `sessionId`（空值不写键、不记正文）。覆盖 External / Upstream / Provider 三条分支；WB / Trae / Qoder 子网关不在本次范围。前端新增 `GatewayConversationSection`（会话阅读页）：按 `sessionId` 精确过滤统一网关日志，展示时间 / 模型 / HTTP 状态 / token / 延时（最多 8 条 + 「还有 N 条」），无匹配或接口失败整块隐藏，不展示正文。前端开关：网关概览「会话标识日志 · log_session_id」经 `save_unified_gateway_config` 真实读写（默认关；开启后日志只多记标识，不记正文）。测试：`attach_session_id_writes_trimmed_value_and_skips_blanks`、`unified_config_serializes_with_snake_case_keys`、`gateway-conversation.test.tsx` 3 条（过滤 + 汇总 / 无匹配隐藏 / 折叠），gateway 全量 1518 passed。

#### 关键任务卡（高风险 7 项）

| 任务 | 产出 | 数据 / 契约 | 测试 | 依赖 | 回滚 |
|:--|:--|:--|:--|:--|:--|
| A1 ClientSpec（已落地） | `AgentTargetSpec` 扩字段 + `tests/golden/agent_targets.json` + 前端 `WIRING_TARGETS` 镜像 | 字段：`id/clientId/additive/format/pathRel/managedBlock/processImage/extraFiles + caps（会话/MCP 现算）`；`kind` 暂不引入（当前无消费方，等 sessions/mcp 统一时再定） | Rust 生成 golden + `agent-wiring-golden.test.ts` 对拍；新增目标由对拍强制两端同步 | 无 | 纯扩字段，旧消费方按缺失字段兼容 |
| A3 txn_write + 墓碑（已落地） | `txn_write.rs` + pending 意图 + 启动恢复；`providers.rs` 墓碑删除 | `{version, opId, files:[{path,tmp,beforeHash,afterHash}], target}`；`commit` 幂等（同内容重复提交不破坏）；墓碑 `tombstonedAt/purgeAfter` 存进记录本身 | 第 2 文件失败回滚 ✅；崩溃后前滚 ✅；hash 冲突 3 次放弃 ✅；墓碑密钥清空 + 24h 后物理删除 + 同 id 复活 ✅ | A2 | 已接 `agent_wiring::apply`；providers 删除走墓碑 |
| B1 多窗口限额 | `limits[]` + 窗口计算 + 密钥编辑 UI | `{period:{kind,days?,hours?,shiftMinutes?}, metric:tokens\|cost\|cacheReads\|requests, value, models?}`；每 key ≤3 条 | 各窗口边界；老字段只读；默认不限额 | 无 | 旧字段保留，新字段可选 |
| B2 网关钩子 | `AttemptCtx` / `AccountCtx` + 调用点 + HMAC | 每上游尝试 / 每账号各一次；超时 fail-open；审计不含正文；`account.ref` 为 HMAC | 钩子次数；超时/panic fail-open；审计字段白名单 | P3 | 默认空链，配置开启 |
| B5 熔断器（已落地） | `circuit_breaker.rs` + `effective_targets` 去重 | 4 次打开 / 半开 2 次成功 / 60s；键 `SourceSpec.id`；仅内存；配置默认关闭，全部 Open fail-open | 状态迁移；半开恢复；去重与跳过 | P3 | 默认关闭 |
| C1 会话用量 | meta `usage{input,output,cacheRead,costUsd}` + 指纹缓存 + turns 折叠 | 无数据显示 `—` 不造 0；指纹 `(mtime,len)` | 各来源 usage 解析；指纹命中不重扫；长会话滚动 | P1 | 字段可选，前端按缺失处理 |
| C4 网关对话记录 | `RequestMeta.sessionId` + 会话详情只读 tab + 隐私开关 | 默认关；开启后按 session 聚合；不存正文 | 开关生效；按 session 聚合；脱敏命中 | C1 | 默认关 |

### P5 · 门禁与文档（S，随阶段滚动）

1. `check:parity`（P0 的能力锚点）
2. `check:docs`（已落地 `scripts/check-docs.cjs`）：
   - `docs/README.md` 中的相对 `.md` 链接必须存在；
   - `docs/specs/` 下被索引的文档，开头 60 行内必须有「状态」（`DECISIONS` / `VOCABULARY` 豁免）；
   - 关键计数（routes/invoke）以 `check:api` 输出为准，文档不写死过时数字。
3. `check:dead-code`：已落地自研模块级孤儿检查（`scripts/check-dead-code.cjs`，只报告 `src/v4` 与 `src/components/ui` 之外的源文件；存量 3 个孤儿冻结在 `BASELINE`，新增即判红）；导出级死代码分析留待 knip 评估。
4. **修正 4 处已知漂移（已修，2026-12-27）**：AUTH 状态行、P13 CI/偏好层结论、REVIEW 锚点、REFACTOR 命令面计数。
5. CI 三 job：`rust`（check/test/clippy）、`web`（tsc/vitest/build/check:*）、`docs`（`scripts/check-docs.cjs`；已落地，零依赖，纳入 `pr-summary`）。

**验收**：CI 全绿；`docs/README.md` 无死链；4 处漂移已修。

**P5 进展（2026-12-27）**：
- 新增 `scripts/check-docs.cjs` + `npm run check:docs`：README 127 条相对链接全部存在；79 篇被索引 specs 有状态行（`DECISIONS` / `VOCABULARY` 豁免）。
- 已修 4 处漂移：AUTH 状态行（P5/P6 已落地）、P13 CI / 偏好层结论、REVIEW 锚点（旧版 2814 行，当前文件不可复核）、REFACTOR 命令面计数（480 route / 510 call / 527 invoke）。
- CI docs job 落地：`pr-check.yml` 新增独立 `docs` job（`node scripts/check-docs.cjs`，零依赖、秒级），并纳入 `pr-summary` 的 `needs` / 判定循环 / 失败摘要；frontend job 的 `npm run build` 继续覆盖 `check:api/parity/freeze/...` 与 `test:unit`。
- `check:dead-code` 落地：新增 `scripts/check-dead-code.cjs`（解析 `from` / `import()` / `vi.mock` / `require`，相对路径与 `@/` 别名解析成真实文件；测试 / `.d.ts` / 入口 / 构建期 alias 目标豁免），只报告 `src/v4` 与 `src/components/ui` 之外的孤儿；存量 3 个（`ext-sessions` / `stacked-bar-visuals` / `usage-gateway`）冻结在 `BASELINE` 并注明原因。已接入 `npm run build`；自测：临时新增孤儿文件 ⇒ exit 1，删除后 ⇒ exit 0（1041 文件 / 孤儿 3 / 新增 0）。
- clippy 预算回收：消除 9 个「组+规则」超预算桶（`pricing` 范围判断、`providers_quota` 测试类型别名、`upstream` let_and_return、`live_patch` 断言、`providers_import` len_zero、`auth_center` 的 type_complexity / filter_map / question_mark / lazy_evaluations / map_identity），`npm run check:clippy-budget` 从红转绿（当前 27 条 / 基线 275）；core 3,129 passed、gateway 1,518 passed。
- 待做：导出级死代码分析（knip / AST）留待评估；`check:dead-code` 的模块级孤儿检查与 CI docs job 均已接线。

### P6 · 继续优化（M，滚动）

| 方向 | 具体动作 | 指标 |
|:--|:--|:--|
| 包体 | recharts 按需、v4 CSS 令牌收敛到 `:root` 覆写、删旧 chunk | 首屏 JS 下降；CSS 去重 |
| 性能 | 会话列表虚拟化（已有 `@tanstack/react-virtual`）、搜索索引增量、网关热路径零分配 | 冷启动 / 长会话滚动 |

**P6 进展（2026-12-27）**：
- v4 页面按路由分包：`route-registry.tsx` 用 `lazyPage()`（React.lazy + 普通函数组件包装，`PAGES[dest]` 类型与单测断言不变）把 13 个顶层页面各自成 chunk；V4App 首包 **1,840.81 kB → 381.06 kB（gzip 600.93 → 173.27 kB）**，页面 chunk 18–140 kB 按需加载，V4App 既有 Suspense 承接 fallback。生产构建只剩 `index` 一个 >500 kB chunk（旧壳 + 共享依赖，属 P1/P6 后续）。
- i18n 按需语言包：`i18n.ts` 去掉静态 `import { en }`，改为 `preloadLocale()` 动态加载英文词典（中文保持静态默认包）；`main.tsx` 首次 render 前 `await preloadLocale()`（中文零等待），运行期 `setLocale("en")` 先切 locale、加载完成后再用快照版本号触发一次重渲染。生产构建 index **1,588.06 kB → 1,255.93 kB（gzip 477.84 → 391.38 kB）**，英文词典独立为 `en-*.js` 332.55 kB 按需 chunk。测试：`i18n-lazy-en.test.ts`（未加载回落中文 / 预加载后英文生效 / setLocale 自动加载 / `applyBackendLocale` 校正）。后端设置校正见下一条。
- `preloadOnIdle`：`route-registry` 导出 `PAGE_LOADERS` / `preloadRoute`（页面 chunk 加载器）；V4App 首屏后空闲（`requestIdleCallback`，无则 1.5s 定时）预取 `accounts` / `gateway` 两个最常去页面，失败静默、不影响按需加载。测试：`route-registry.test.ts` 新增「PAGE_LOADERS 覆盖全部 dest + 未知 dest 不抛」。
- recharts 按需核对 + 门禁：构建产物里 recharts 只出现在页面 / 图表 lazy chunk（`palette-*.js` 379.3 KB、`AreaChart-*` / `model-donut-*` / `TokenStatsPage-*`），首屏 `index-*` / `V4App-*` 不含；新增 `scripts/check-first-load.cjs`（扫首屏 chunk 的 `recharts` / `CartesianGrid` 标记，命中即判红；打印首屏 JS 总量 1,705.3 KB）并接入 `npm run build`。
- i18n 后端设置校正（B4）：`app_prefs` 新增 `language`（`"" | "zh" | "en"`，默认 `""` = 未设置，老用户升级后语言零变化）；后端 `normalize_app_prefs` 按字符串白名单归一化（白名单外 / 非字符串回落 `""`）。前端 `i18n.ts` 新增 `applyBackendLocale(language)`：只有显式 `zh` / `en` 才校正（经 `setLocale` 同时写回 localStorage），空串 / 非法值不动当前语言；`App.tsx` 根组件挂载后读 `getAppPrefs()` 做二次校正（首屏仍先按 localStorage 同步渲染）。设置页语言行从硬编码「简体中文」改为真实切换（`RealSettingsPage`：切换即 `setLocale` + 写 `app_prefs.language`，后端写失败不撤销界面切换并提示；demo 设置页同口径切换本地语言）。测试：`language_真值表`（7 格）、`applyBackendLocale` 用例（空串 / 非法值不动、zh/en 校正、幂等）、`settings-language-row.test.tsx` 2 条（点 English 写 `language=en` 且其它已知键透传 / 点简体中文切回并带 `aria-pressed`）。
- v4 CSS 令牌收敛（P6 / P8 已落地）：令牌从 `#v4-app` 作用域块上移到 `:root`（浅色）/ `.dark`（深色），`index.css` 的 shadcn 同名令牌被 v4 值覆盖，Radix Portal 到 `body` 的弹层也拿到同一套令牌；`V4App` 的主题类切换改为 `useLayoutEffect`（首帧不闪）。旧壳删除后不存在第二套主题，`.black` 仅作为 `index.css` 的历史令牌保留、无产品入口。
- 验证（2026-12-27 旧壳删除后）：`npm run build` 全链绿（232 文件 / 2,247 单测通过、2 skipped；`check:scope` 177 passed / 163 skipped（旧壳断言）/ 0 failed）；`check-demo-isolation` 36 个 JS 无 demo 哨兵；`check-first-load` 首屏 6 个 JS 共 1,413.8 KB、无 recharts。
- v4 CSS 令牌现状核对：深色同名令牌 `index.css` `.dark` 与 `v4.css` `#v4-app` 已同值（背景 / 卡面 / 主色 / 边框 / 语义色 / 侧栏 / 圆角 / 阴影），但 `index.css` 缺少 v4 的 `--info`；浅色令牌存在刻意微差（v4 为对比度调优压暗了 `--destructive` / `--warning`）。~~因此「删掉 `#v4-app` 作用域块、只留 `:root` 一套」必须与旧壳一并处理~~ → **2026-12-27 已随旧壳删除完成**（见上一条）。
| 可观测 | 路由决策 trace 面板（复用 `route_recording.rs`）、四宿主统一 KPI | 每次选号可解释 |
| 产品 | 插件平台 v2、Agent 绑定扩展、远程只读、会话 C3/C4 | 按 NEXT-DIRECTIONS S0–S4 |
| 类型 | 评估 `ts-rs`/`specta` 生成 TS 类型，替代手写镜像 | 类型漂移 bug 归零 |

---

## 7. 风险、回滚与并行纪律

### 7.1 主要风险

| 风险 | 触发点 | 缓解 |
|:--|:--|:--|
| 删旧页面删掉独有能力 | P1 批次删除 | 每批先做"能力 diff 清单"；旧路由永久重定向；删除前 tag |
| 数据层合并破坏乐观更新 | P2 | 先加选择器适配层，页面不动；一轮回归后再删旧 hook |
| 网关运行时重构导致端口/凭据异常 | P3 | 适配器模式包旧宿主；四端口 e2e；端口冲突测试 |
| 事务写引入新崩溃点 | P4-A3 | pending 文件 + 前滚 + 首写备份；先只接 `agent_wiring`，再扩 providers |
| 多窗口限额改变既有配额语义 | P4-B1 | 默认不限额；老台账 `serde(default)` 零迁移；UI 明示窗口 |
| 文档门禁误伤历史文档 | P5 | `docs/history/**` 豁免；只校验 `docs/specs/**` 首段 |

### 7.2 并行工作流（文件域不重叠）

| 工作流 | 独占文件域 | 不可碰 |
|:--|:--|:--|
| WS-A 单壳 | `src/App.tsx`、`src/pages/**`、`src/v4/V4App.tsx`、`src/v4/route-registry.tsx` | `src/stores/**`、`src/lib/api/**` |
| WS-B 数据层 | `src/stores/**`、`src/v4/useAccountsData.ts`、`src/v4/store.ts`、`src/lib/demo/**`、`vite.config.ts` | `src/pages/**`、`crates/**` |
| WS-C 网关内核 | `crates/buddy-switch-gateway/**`、`src-tauri/src/*gateway*.rs`、`src-tauri/src/commands/gateway.rs` | `crates/buddy-switch-core/**` |
| WS-D 核心能力 | `crates/buddy-switch-core/src/modules/{agent_wiring,live_patch,txn_write,config,pricing,app_prefs}.rs` | `crates/buddy-switch-gateway/**` |
| WS-E 会话 | `crates/buddy-switch-core/src/modules/agent_sessions*`、`src/v4/features/agent-sessions/**` | 其余 |
| WS-F 治理 | `scripts/**`、`docs/**`、`.github/workflows/**` | 业务代码 |

**共享写入点**（同一时刻只能一个 owner）：`crates/buddy-switch-core/src/modules/mod.rs`、`src-tauri/src/lib.rs`（命令注册）、`src/lib/api/index.ts`（barrel）、`package.json` scripts、`vite.config.ts`。

### 7.3 并行提交纪律

本仓经常有多个会话共用同一 checkout（见 `AGENTS.md`）：

- 不 `git add -A`，不 `git checkout -- <file>`；
- 共享 index 混有他人暂存时，用独立 index + `git commit-tree`；
- 删除/改名文件必须单 owner，避免 rename 型冲突；
- 每阶段一个 commit，提交前用 `git diff-tree` 自证差异清单。

### 7.4 回滚点

| 阶段 | 回滚方式 |
|:--|:--|
| P0 | 纯脚本/注释，`git revert` 即可 |
| P1 | 每批一个 commit + tag；重定向表保留 |
| P2 | `vite.config.ts` 开关回退；store 适配层可短期并存 |
| P3 | `GatewayRuntime` 适配器保留旧生命周期，开关切回 |
| P4 | 每个能力独立开关/默认关闭；数据迁移只增不减 |
| P5 | 门禁可降级为 warn（但不得长期） |

### 7.5 里程碑与发布节奏

| 里程碑 | 内容 | 退出条件 | 发布方式 |
|:--|:--|:--|:--|
| M0（已完成） | P0 对账 + 冻结门禁 | `check:parity` 30/30、`check:freeze` 绿 | 随下一次常规发布 |
| M1 | P1 单壳 + P2 单数据层 + P3 网关注册表 | 旧 chunk 归零、demo 不进生产包、四宿主状态统一 | 单独一个 minor 版本；旧壳重定向保留 |
| M2 | P4 Wave A + B | 事务/补丁/多窗口/钩子/熔断/拒绝学习全绿 | 可拆两次 patch |
| M3 | P4 Wave C + P5 | 会话 5 项 + 门禁/文档 | minor |
| M4 | P6 | 包体/性能/观测/产品方向 | 滚动 |

**灰度开关**：
- P1：页面删除按批次 tag；旧路由重定向永久保留，不需要开关。
- P2：`VITE_DEMO_MODE` 构建期开关；store 投影层可短期并存。
- P3：`GatewayRegistry` 由 `gateway.registry.enabled` 配置位控制（默认开，异常可切回四段旧调用）。
- P4：每个能力独立配置位，默认关闭或"不限额/空链/不记录"，验证后再开。

**每阶段发布前必须回答**：① 30 条能力锚点是否仍全绿？② 新增能力是否有默认关闭路径？③ 回滚是否需要数据迁移？

### 7.6 安全、兼容与范围红线

**安全与隐私**：
1. 网关只监听回环；非回环必须显式开关（保持现有语义）。
2. 事务/补丁写入不得把凭据写进日志或 pending 文件；pending 只存路径与 hash。
3. 钩子审计只记字段路径 / 耗时 / 状态，不记正文与值；`account.ref` 用 HMAC 假名。
4. 网关对话记录默认关；开启后只存元数据与会话 id，不存正文。
5. demo 构建不得进入生产包；截图数据不得含真实 token。
6. OTLP 默认关；开启时只导出计数与时延，不导出 prompt。

**兼容**：
1. 所有新增持久化结构带 `schemaVersion`，读取端向后兼容；缺失字段用默认值，不报错。
2. 老字段只读不删：旧 `QuotaPeriod` 三档保留，新 `limits[]` 并存。
3. 命令名 / 路由名发布后不改；废弃走别名保留一个版本。
4. 旧深链永久重定向，不 404。

**范围红线（每阶段不做）**：
- P1 不换路由库、不改 v4 信息架构。
- P2 不改 API 契约、不改后端存储格式。
- P3 不合并 Router / State / Key 库。
- P4 不做四协议全互转、不做进程内 JS 中间件、不引 `ts-rs`。

---

## 8. 验收总表

### 8.1 命令

> cargo 长任务必须"脱离进程"启动（见 `docs/guides/DEVELOPMENT.md` 与会话约定），避免终端复用杀进程。

```powershell
# Rust
cargo check --workspace --all-targets
cargo test -p buddy-switch-core
cargo test -p buddy-switch-gateway
cargo clippy --workspace --all-targets -- -D warnings   # 或按 clippy-budget 基线

# 前端
npm run check:api
npm run check:scope
npm run check:store-selectors
npm run check:platforms
npm run test:unit
npm run build

# 新增
node scripts/check-main-parity.cjs
node scripts/check-legacy-freeze.cjs
npm run check:docs

# 打包（Windows）
npm run tauri build -- --bundles nsis --ci
```

### 8.2 阶段门禁

| 阶段 | 必须全绿 | 附加证据 |
|:--|:--|:--|
| P0 | `check:api`、`check:parity`、`check:freeze` | 能力清单评审通过 |
| P1 | `build`、`check:pages-base`、`check:primary` | `dist` 无旧 chunk；深链矩阵截图 |
| P2 | `test:unit`、`check:store-selectors` | 生产包无 demo 代码；demo 构建可用 |
| P3 | `cargo test -p buddy-switch-gateway` | 四端口同时在线；统一账本一条请求可查 |
| P4 | 各波次单测 + 1 条 e2e | 文档状态行同步 |
| P5 | CI 三 job | 4 处漂移修复；`check:docs` 绿 |
| P6 | 按方向定 | 指标对比（包体/冷启动/滚动帧率） |

### 8.3 测试矩阵

| 层 | 工具/命令 | 覆盖 | 阶段 |
|:--|:--|:--|:--|
| 契约与门禁 | `check:api` / `check:parity` / `check:freeze` / `check:store-selectors` | 命令面、能力锚点、旧壳冻结、双源 import | P0–P6 |
| Rust 单测 | `cargo test -p buddy-switch-core` / `-p buddy-switch-gateway` | 补丁器、事务、限额窗口、熔断、钩子、拒绝学习 | P4 |
| Rust 集成 | `cargo test -p buddy-switch-gateway` + 四端口 e2e | 注册表启停、单宿主失败隔离、统一账本 | P3/P4 |
| 前端单测 | `npm run test:unit`（vitest） | 投影层、路由重定向、tabs 深链、格式化 | P1/P2/P4 |
| 路由/UI 冒烟 | 现有 CDP/Playwright 脚本模式（`.tmp-*` 不入库） | 旧深链矩阵、demo 构建、四宿主状态页 | P1–P4 |
| 手工/平台 | macOS Keychain、Linux WebUI、Windows 凭据管理器 | 平台差异路径 | P4/P6 |

---

## 9. 已拍板决定（2026-12-27）

> 用户确认：**按推荐全部采纳**，并要求"尽可能把两个参考项目的优点都集成进来"。
> 因此 §5.5 采用"能兼容就纳入"的口径；仅 §5.4 的 8 类反模式不吸收。

| # | 问题 | 拍板结论 | 落地口径 |
|:--:|:--|:--|:--|
| Q1 | 旧壳删除节奏 | **冻结 + 一轮发布后删** | P0 打冻结标记；P1 先重定向；~~一轮发布观察后按三批删除~~ → **2026-12-27 用户指示「继续处理直至没有剩余项」，观察期提前结束、三批删除已执行** |
| Q2 | `/aggregate` 归属 | **并入 v4 账号页"全部平台"tab** | `/aggregate` 永久重定向；聚合页能力在账号页内保留 |
| Q3 | demo 层形态 | **构建期 alias** | `VITE_DEMO_MODE=1` 时 `@/lib/api` → `@/lib/demo-api`；生产包零 demo |
| Q4 | 四网关 Key 库 | **各自独立** | 只共享账本、冷却、观测；命名空间隔离是安全边界 |
| Q5 | 前后端类型 | **黄金对拍先行** | P4-A1 落地；`ts-rs`/`specta` 留到 P6 评估 |
| Q6 | 会话"换 Agent 继续" | **先设计再排期** | P4-C3 只出设计稿；合规与格式映射先定 |
| Q7 | 每 key 限额条数 | **3 条** | 覆盖日/月/成本三口径；UI 不失控 |
| Q8 | 与 NEXT-DIRECTIONS 关系 | **本方案做结构底座** | NEXT-DIRECTIONS 继续做产品方向；互相引用，不合并 |

**深化设计后新增的 6 个默认口径**（不改变 Q1–Q8；如无异议按推荐执行）：

| # | 问题 | 推荐口径 | 理由 |
|:--:|:--|:--|:--|
| Q9 | v4 是否支持 `?platform=&tab=` 深链 | **支持** | 旧 `/trae/*` 需要确定性落点；当前只靠 store 会落到"上次平台" |
| Q10 | 事务写的接入顺序 | **先 `agent_wiring`，再 providers** | 前者已有逐文件备份/回滚，改造风险最低 |
| Q11 | 旧 key 限额字段如何迁移 | **老字段只读，新 `limits[]` 在下次编辑时写入** | 零迁移、可回退；不做一次性转换 |
| Q12 | 熔断状态是否持久化 | **仅内存，重启清零** | 熔断是瞬时保护，持久化会误伤重启后的正常请求 |
| Q13 | 网关对话记录默认值 | **默认关，显式开启** | 涉及会话正文，隐私优先 |
| Q14 | OTLP 导出默认值 | **默认关，仅设置页开启** | 避免无意把调用元数据发到外部 |

---

## 10. 附录 A · main 能力回归锚点（30 条）

> 每条都要能在代码里指到"锚点"；P0 已把下表 30 条落成 `scripts/parity/capabilities.json`，由 `scripts/check-main-parity.cjs` 校验（当前 30/30 通过）。后续按需增补到 40 条。
> ⚠️ 本门禁只证明"锚点存在"，不证明"行为正确"；行为由每条能力对应的单测/e2e 覆盖（见 §8.3）。

| # | 能力 | 锚点（代码） | 验证 |
|:--:|:--|:--|:--|
| 1 | 从客户端导入账号 | `commands/accounts.rs` + `core/modules/account.rs` | 命令存在 + 单测 |
| 2 | WebUI 导入走余额校验 | `server/src/api/accounts.rs` 导入分支 | 路由存在 + 单测 |
| 3 | macOS 豆包登录态识别 | `core/modules/external_doubao_import.rs` | 单测（平台分支） |
| 4 | 账号回收站 | `grep 回收站` 命中 324 处；`commands/accounts.rs` trash 命令 | 命令存在 |
| 5 | 批量刷新 | `accounts` 刷新命令 | 命令存在 |
| 6 | 失效登录态不覆盖账号库 | 导入合并逻辑 | 单测 |
| 7 | 外部额度 | `core/modules/external_credits.rs` + `src-tauri/src/commands/external.rs` | 命令存在 |
| 8 | 徽章 20 小时窗口 | `credits` 模块 | 单测 |
| 9 | 豆包上游用户名 | `external` 展示字段 | 单测 |
| 10 | Qoder 未计费提示 | `qoder` 路由分支 | 单测 |
| 11 | 账号池默认顺序 | `pool/pick.rs` + `account_strategy.rs` | 单测 |
| 12 | 选号认凭据失效 | `pool/entry.rs` / `provider_policy.rs` | 单测 |
| 13 | 粘性被更显著临期打破 | `sticky.rs` | 单测 |
| 14 | 统一网关命名空间可见性 | `unified/platform_projection.rs` | 单测 |
| 15 | 密钥授权原地修改 | `unified/apikey.rs` | 单测 |
| 16 | 升级说明态支持卡 | `src/v4/features/updates/*` | 组件测试 |
| 17 | 收款码支持卡 | `DonateQrGrid` / `donate-dialog.tsx` | 组件测试 |
| 18 | 托盘 / 窗口状态 | `src-tauri/src/tray.rs`、`window_state.rs` | 手动 + 快照 |
| 19 | `npm/platform` 打包 | `npm/platform/**` + `check:npm-platforms` | 脚本绿 |
| 20 | Linux WebUI 兜底 | `docs/guides/LINUX-WEBUI-FALLBACK.md` + 前端分支 | 手动 |
| 21 | 会话全文检索 | `agent_sessions_search_index.rs` | 单测 |
| 22 | 会话删除安全边界 | `agent_sessions.rs` `resolve_within_roots` | 单测 |
| 23 | MCP/Skills/插件中心 | `mcp_center.rs` / `agent_skill.rs` / `agent_plugin.rs` | 命令 + 单测 |
| 24 | 偏好层 | `app_prefs.rs` | 单测 |
| 25 | 路由策略注册表（内置/保留/自定义） | `core/modules/routing_registry.rs` + `list_routing_strategies` | 命令存在 |
| 26 | 额度预测 / pace | `get_quota_forecast`（`usage_stats::forecast`） | 命令存在 |
| 27 | 价格目录同步（models.dev） | `sync_price_catalog` / `usage_stats_sync_models_dev` | 命令存在 |
| 28 | 账号显式排除 | `pool/exclusions.rs` + `gateway_pool_exclusions` | 命令 + 单测 |
| 29 | 路由决策台账 | `route_recording.rs` + `route_decisions_recent` | 命令存在 |
| 30 | 会话续跑（同 Agent） | `agent_sessions_resume_terminal` | 命令存在 |

---

## 11. 附录 B · 证据索引

| 结论 | 证据 |
|:--|:--|
| main 已全量包含 | `git merge-base main next_version` = `6021addf`（main HEAD） |
| 4 个文件重构为目录 | `git diff --name-status main...next_version` + `Test-Path` 验证 |
| 双壳 | `src/App.tsx:59-98`、`:305`、`:1243`；`src/v4/V4App.tsx` |
| 两份 dest 表 | `src/lib/platforms/registry.ts:262`、`src/v4/route-registry.tsx:67` |
| 两套 store 同时持有 | `src/v4/V4App.tsx:25`、`:29` |
| 两套 CSS 令牌 | `src/index.css:27`、`src/v4/v4.css:11` |
| 四网关 | `src-tauri/src/gateway.rs:32`、`unified_gateway.rs:43`、`trae_gateway.rs:35`、`qoder_gateway.rs:36` |
| 契约计数 | `node scripts/check-api-contract.cjs` 输出 |
| 选号已移植 | `crates/buddy-switch-gateway/src/pool/pick.rs:1-10` |
| 冷却已具备 | `crates/buddy-switch-gateway/src/provider_policy.rs:138` |
| 中间件链已具备 | `crates/buddy-switch-gateway/src/middleware/chain.rs:1-12` |
| 预算窗口部分 | `crates/buddy-switch-core/src/modules/pricing.rs:415` |
| 密钥配额部分 | `crates/buddy-switch-gateway/src/apikey.rs:71` |
| 原子写已具备 | `crates/buddy-switch-core/src/modules/config.rs:1039` |
| Agent 接入备份/回滚已具备 | `crates/buddy-switch-core/src/modules/agent_wiring.rs:1859-1965` |
| 事务/补丁器缺失 | 全仓 grep `StagedWrite` / `LivePatch` = 0 |
| 文档漂移 | `docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md:3`、`P13-REFERENCE-PARITY.md:107`、`REFACTOR-AUDIT-2026-12.md:9` |
| cc-switch 规模 | 前端 607 ts/191,605 行；Rust 514/461,479；353 个 `#[tauri::command]`；`lib.rs` 2,748 行 |
| magpie 规模 | `internal/` 145 包；11,337 Go 文件/2,348,202 行；测试 8,030 文件/1,341,983 行 |

---

## 12. 附录 C · cc-switch 详细分析

> 范围：静态阅读，未运行其代码。路径相对 `reference/cc-switch-main/`。
> 只记录"对我们有用 / 有害"的部分，不做逐文件导览。

### C.1 定位与页面结构

- 定位：**AI CLI 的配置控制面**。README_ZH 列出 19 个被管理客户端（Claude Code / Codex / Gemini CLI / Grok Build / OpenCode / OpenClaw / Hermes / Pi / Kimi Code / DeepSeek Harness / Antigravity / Copilot CLI / WorkBuddy / CodeBuddy / ZCode / Qoder CLI 等）。
- 导航只有一张表（`src/lib/navigation.ts`）：
  - 应用页：`providers | workspace | openclawConfig | hermesMemory`
  - 全局页：`usage | auth | mcp | skills | skillsDiscovery | plugins | prompts | sessions | apps`
  - 设置：`general | appConfig | routing | network | data | about`
- 与我们的映射：`providers` ↔「供应商」；`auth` ↔「认证中心」；`mcp/skills/plugins` ↔「配置与接入」三页签；`sessions` ↔「会话」；`usage` ↔「额度/用量」；`apps` 是我们没有的"被管理工具自身的安装/升级/卸载"。

### C.2 前端架构

| 维度 | 做法 | 对我们的含义 |
|:--|:--|:--|
| 路由 | **无路由库**：`App.tsx` 用 `useState<View>` + localStorage 手写 switch | ⛔ 不照搬；我们已有 react-router + route-registry |
| 服务端状态 | `@tanstack/react-query` 按域拆 keys（`lib/query/*`） | 🟡 可借鉴"按域拆 query key"，但我们以 zustand 为主 |
| 全局状态 | 极少 Context；"正在编辑哪个供应商"用 `useSyncExternalStore` 窄订阅 | ✅ 值得借鉴：把高频编辑态从页面级 store 拿出来，避免整页重渲染 |
| UI 组件 | 自建 shadcn 层（`components/ui/*`，28 文件）+ Radix + Tailwind + cva | ✅ 与本仓策略一致 |
| 重交互库 | `cmdk`、`@dnd-kit`、CodeMirror、recharts、`@tanstack/react-virtual` | 🟡 我们已有命令面板与虚拟列表；拖拽排序与代码编辑器按需再引 |
| i18n | i18next，8 语种，按需 `import()` 语言包，首屏 localStorage + 后端设置二次校正 | 🟡 我们只需中/英；"后端设置校正语言"值得借鉴 |
| IPC | `src/lib/api/*.ts` 38 个域文件，组件禁止裸 invoke | ✅ 与本仓 `check:api` 同向 |
| 独立窗口 | `src/tray-panel/` 是独立 WebView + `tray-panel.html`，与主窗共享 Rust 命令 | ✅ 与我们 `?window=companion` 同构 |

### C.3 Rust 端分层

`src-tauri/src/lib.rs` 2,748 行，声明约 80 个顶层模块，可归五类：

1. **入口与编排**：`lib.rs`（插件、托盘、deep-link、窗口、命令注册）。
2. **commands/**（62 文件）：薄壳，校验参数 → 调 service → 转错误；`commands/mod.rs` 的 `run_db_task` 把等锁命令丢进 `spawn_blocking`，避免卡主线程与托盘。
3. **services/**（151 文件）：业务实现；`provider/mod.rs` 9,247 行是切换总调度；`session_usage_*.rs` 18 个按应用拆。
4. **proxy/**（119 文件 / 125,427 行）：本地代理与协议转换。
5. **持久化与基础设施**：`database/`（rusqlite + 24 张表，`schema.rs` 5,678 行含迁移）、`live/` + `mode/`（配置写入引擎）、`config.rs`、`app_config.rs`、`settings.rs`、`error.rs`。

**最值得看的分工**：

- `config.rs`：只负责**路径与字节**。`atomic_write` / `atomic_write_private`（0600）、`stage_write` / `commit_staged`（临时文件 → rename，解析软链目标，临时名冲突重试 16 次，可选 fsync）。
- `app_config.rs`：只负责**应用身份与能力**。`AppType` + `AppSpec{ id, additive, local_proxy, route_mode, stack, desktop_app, restart_to_apply }`；注释要求"不要加 `_ =>` 分支，新增应用必须写全"。
- `*_config.rs`：每个被管理应用一份，负责它自己的 live 文件格式与语义。
- `live/` + `mode/`：跨应用通用的**补丁器 + 事务引擎**。

### C.4 五个核心机制

#### C.4.1 供应商切换：只改关键字段 + 可恢复提交

- 不整份覆盖：`live/patch/` 提供保序补丁器 `KeyPath(Vec<String>)` + `LivePatch`（JSON/TOML/dotenv）；解析失败直接报错，**绝不从空文档重写**（注释记录了两起"清空用户配置"事故）。
- 事务模型（`mode/operation.rs`）：内存算完全部文件 → 任一解析失败则什么都不写 → 暂存临时文件 → 写 `pending` 意图（含临时路径、前后 hash、目标指针）→ 逐文件发布，rename 前再比一次 hash（最多 3 次）→ `commit_target` 幂等。
- 崩溃恢复：`Discarded` / `RolledForward` / `RolledForwardExcept` / `Abandoned` 四态；首次改写前做字节级备份。
- 切换语义分流：代理模式只换路由不碰客户端文件；直连模式写 live + 指针同一次提交；累加式应用只写 live。

#### C.4.2 多应用抽象：四层

1. 能力表：后端 `AppSpec` 与前端 `APP_SPECS` 表达同一份事实，用**黄金文件对拍**（Rust 测试生成 `tests/config/appSpecs.json`，前端 vitest 比对）。
2. 切换 vs 累加：`additive: true` 表示多供应商共存于同一文件；`false` 表示同一时刻只启用一个。
3. 统一 Provider 结构：`Provider{ id, name, settings_config: Value, meta }`，19 个应用共用一张表与一套 CRUD。
4. 每应用一层适配器：`live/project/<app>.rs`、`mcp/<app>.rs`、`session_manager/providers/<app>.rs`。抽象止于适配器，不追求"万能适配器"。

#### C.4.3 本地代理

- `axum` + `hyper`，默认 `127.0.0.1:15721`；覆盖 `/v1/messages`、`/chat/completions`、`/responses`、`/models`、`/v1beta/*`、`/gemini/*`、`/health`、`/status`。
- 四协议互转：Anthropic ↔ OpenAI Chat ↔ OpenAI Responses ↔ Gemini；`model_mapper.rs` 做档位映射。
- 故障转移：`provider_router.rs` 选目标、`circuit_breaker.rs` 熔断（连续失败 4 次打开、半开成功 2 次关闭、60s 超时）、`failover_switch.rs` 去重后只改路由不写客户端文件。
- 请求日志：`proxy/usage/*` 落 `proxy_request_logs`（四类 token、成本、延迟、首 token、状态码、pricing tier），按天汇总。
- 安全：`browser_guard.rs`（拒绝网页来源 / DNS rebinding）、常量时间比 token、请求体 200 MiB 上限、`privacy_filter/` 密钥脱敏。

#### C.4.4 会话管理

- 来源：各应用原生存储（Claude/Codex 等 jsonl；OpenCode/OpenClaw 等直接读 SQLite，`source_path` 带 `sqlite:` 前缀）。
- 扫描：18 个扫描器并行，5 秒内复用；指纹 = `(mtime, len)`（目录并入一级子项计数，SQLite 并入 `-wal`）；命中 LRU（最多 8 个会话 / ~96MB）。
- 正文搜索：独立 FTS5 库 `~/.cc-switch/session-index.db`，rowid = 源 id × 2^24 + 序号，重建按 rowid 区间删；关掉开关就删整库（它只是缓存）。
- 阅读器：Tauri `Channel` 分块流式下发；`reader/turns.ts` 纯函数折叠成"提问 → 步骤 → 最终回复"，`@tanstack/react-virtual` 渲染。
- 删除：默认不放行；对 SQLite 源与部分应用直接提示"到该工具里删"，避免只删 jsonl 导致索引失效。

#### C.4.5 用量与订阅额度

三条独立来源统一进 Dashboard：① 代理请求日志（最准，含计价）；② 本地会话日志回算（不开代理也有数据，18 个解析器 + 游标 + 去重）；③ 订阅额度（读各 CLI OAuth 凭据调官方额度接口，归一成 `SubscriptionQuota{tiers, extra_usage, reset_credits, credits_balance, plan_name}`）。
另有 `usage_script.rs`：用户 JS 脚本（rquickjs + `spawn_blocking`）覆盖任意中转站余额接口。

### C.5 工程质量

- 前端：`vitest.workspace.ts` 分三 project（node-unisolated 纯逻辑 / node-isolated / jsdom），jsdom 在 CI 拆 2 shard。
- Rust：6,315 个 `#[test]`；`cargo-nextest` + clippy + macOS 编译校验 + WSL2 nightly。
- 类型共享：**无 codegen**，手写镜像 + 黄金文件对拍。
- `tests/lib/registeredCommands.test.ts`：用 TypeScript 编译器 API 扫 `src/`，解析 `lib.rs` 的 `generate_handler!`，断言"每条注册命令都能被一个实际被引用的 wrapper 触达"——同时消灭死命令与死 wrapper。
- `knip` 查未使用文件/导出/依赖；CI 还测 `localeParity` / `localeCoverage` / `readmeParity`，以及 `ciWorkflow.test.ts`（测试 CI 配置本身）。

### C.6 移植判定（8 项）

| # | 机制 | 成本 | 我们的落点 | 现状 |
|:--:|:--|:--:|:--|:--|
| 1 | 能力表黄金对拍 | 低 | `core/modules/agent_wiring.rs` 扩 `ClientSpec` + `tests/golden/client-specs.json` | ❌ 缺 |
| 2 | 原子写 + 0600 + 软链解析 | 低 | `core/modules/config.rs` | 🟡 0600/临时文件已有，软链与 fsync 缺 |
| 3 | 保序补丁器 | 中 | 新增 `core/modules/live_patch.rs` | ❌ 缺 |
| 4 | 事务式多文件提交 | 中 | 新增 `core/modules/txn_write.rs` | ❌ 缺（只有逐文件备份/回滚） |
| 5 | 统一 Provider 模型 | 低 | `core/modules/providers.rs` | 🟡 已有，字段口径需对齐 |
| 6 | 代理骨架（路由 + 熔断 + 日志） | 高 | `gateway/src/{pool,failover,logging}.rs` | ✅ 已有，只补拒绝学习 |
| 7 | 会话增量索引 + FTS5 | 中 | `core/modules/agent_sessions_search_index.rs` | 🟡 已有索引，指纹缓存需对齐 |
| 8 | 契约测试三件套 | 低 | `scripts/check-api-contract.cjs` | 🟡 名字校验已有，死命令方向缺 |

### C.7 不照搬（5 项）

1. `App.tsx` 2,040 行巨型状态机（无路由库、十几个 `useState`、回调下传）。
2. 超大单文件：`services/provider/mod.rs` 9,247 行、`proxy/handlers.rs` 7,942 行、`database/schema.rs` 5,678 行。
3. 19 应用的横向复制（`session_usage_*` 18 个、`session_manager/providers` 21 个、`mcp/` 20 个）。
4. 每个应用一整套表单组件（`ProviderForm.tsx` 3,320 行等），应 schema 驱动。
5. 手写前后端类型镜像（`src/types.ts` 1,084 行 + 38 个 api 文件 interface）。

---

## 13. 附录 D · magpie 详细分析

> 范围：静态阅读，未运行其代码。路径相对 `reference/magpie-main/`。
> 结论口径：只提炼"语义级"可移植点；代码组织明确不照搬。

### D.1 定位与场景

README 一句话："All your plans, one pool. Any agent." 在 `127.0.0.1:3425` 同时说 OpenAI Chat / OpenAI Responses / Anthropic Messages / Gemini 四种协议并互转，把订阅计划、按量 key、本地模型汇成一个池。
核心场景：① 订阅跨 agent 复用；② 额度耗尽时同 provider 下一账号或路由组下一成员自动接管；③ 路由组（smart/order/rotate/usage/pace/weight/drain）；④ 隐私遮蔽；⑤ 用量与配额窗口；⑥ 局域网共享 / Docker；⑦ 插件（Provider 插件 + 网关中间件）。

### D.2 启动与包结构

- `main.go` 32 行，只调 `cli.Main(version)`；空导入挂 `internal/onep` 与 `plugins/all` 做注册。
- `internal/cli/main.go:287` 按 `os.Args[1]` 分派 `tui/web/serve/tray/app/gui/panel`。
- `internal/` 145 包，关键职责：
  - `gateway`（HTTP 面与调度主力）、`provider`（供应商/账号/额度/分组持久化）、`access`（网关 key 与权限）、`routes`（调度策略注册点）、`usage`（调用账本）、`budget`+`gwbudget`（key 限额与扩展点）、`settings`、`catalog`（模型目录与价格）、`agent`（agent 配置文件读写）、`plugin`/`pluginrt`/`middleware`/`gwmw`、`sessions`、`library`、`redact`/`pii`/`masking`、`shelf`/`lazy`/`filememo`/`filelock`/`edit`、`mtls`/`oidc`/`mcpauth`、`egress`/`upstream`/`netguard`。
- 路由：Go 1.22 `http.ServeMux` 模式匹配；`gateway.go:1505 routes()` 内 185 处 `HandleFunc`。
- 中间件链是显式函数嵌套（`gateway.go:1452`），一眼看清"谁在谁之前"。
- 配置：`~/.config/magpie/{settings.json,providers.json,caller-keys.json,account-groups.json}`；热重载靠 `filememo.Read`（size+mtime 记忆解析结果）+ `edit.WriteAtomic` + `lastgood.Fallback`。

### D.3 协议层

- 公共 IR：`internal/gateway/ir.go`。`Part.Kind` 覆盖 text/image/file/tool_call/tool_result/thinking/web_search/server_block；`Part` 同时承载工具参数、媒体、推理签名与"原样封存"字段。
- 四套编解码各一文件：`chat.go`、`responses.go`、`anthropic.go`、`gemini.go`；翻译发生在 `forwardTranslated`，由 `provider.Protocols` 顺序决定"优先原生、否则翻译"。
- SSE：`sse.go` 的 `readSSE / readSSEAlive / readSSEViews`（buffer 池化、事件名 intern、兼容把错误当 data 行的上游）+ `sseWriter` 逐事件 flush。
- 工具调用跨 API 的关键是"按 index 聚合 + 补 id"（`chattidy.go`、`chat_call_ids.go`）；推理签名"只回给签它的 API"。
- **字段降级是运行时学习**：`anthropic_shapes.go` 记录"上游 400 拒某字段 → 去字段重试 → 本进程内记住（`sentShapes`）"。
- 请求体解码 gzip/zstd；ChatGPT 账号转发时再 zstd 压缩。

### D.4 Provider / 账号 / Key 权限

- `provider.Provider`（`provider.go:56`）主干：`ID/Name/Preset/Key/KeyName/Keys[]/KeyProtocol/KeyWeight`；按协议分列 base URL；`Fallback []string`（模型级降级链）、`Routing`（池内调度）、`Sink`（429 后回队尾）、`UseFirst`、`NoStandIn`、`Affinity`、`MaxConcurrency/MaxRPM`、`AccountCaps/KeySpendCaps/Budgets`。
- `access.Key`（`access.go:156`）：`Secret/Masked`、`Limit + More[]Limits`、`Models/Aliases/Accounts/MCP`、`ReadOnly/Browser/Admin/Memory/Usage/Library/Kinds`、`MaxConcurrency/NoQueue/MaxSessions`、`ServiceTier/EffortMin/Max`、`Redact`、`Routing`、`Group`、`Expires/Issuer/Issues`。
- 账号白名单/排除/组（`accounts.go:30 CleanAccounts`）：`"<provider>/<account>"`、`"<provider>/!<ref>"`（排除）、`"@<group>"` / `"!@<group>"`（组）；组消失时 `heldToNothing` **fail closed**。
- Key 级限额（`access/limit.go`）：`Period` = `day/week/month/days/hours/account/total`；维度 = `Tokens/Cost/CacheReads/Models/UsedPct/Monthly`；一个 key 最多 5 条 limit，逐一独立卡住；窗口支持"日起点时区偏移"`dayzone.Shift`。

### D.5 调度与容错

- 策略点 `internal/routes`：`Seat` 是可比较快照（Used/WeekLow/Soon/Lapse/Pace/Weight/Resting/Spent/Tokens/Free/Credits/Trial/TTFT/TPS/Left/Priced/Cost/Window）；`Strategy.Exact/ByUse/ByFree/ByPrice/BySpeed` 声明"还需要哪些高代价字段"。
- 内置策略：`Smart`（容量充足者中"最快续期/最不浪费"优先）、`Drain/PaceDrain/Rotate/LeastUsed/Pace/Weighted/FreeFirst/Cheapest/SmallFirst`；`Apply` 校验排列并 `recover`，**fail open**。
- 冷却：余额耗尽 30 分钟、配额到窗口重置、429 按 `Retry-After`、其他 1 分钟且逐次加长；`fallbackCooldown = 1min`。
- 重试/降级：同 provider 的多 key/多账号先于 Fallback 模型被尝试；组内串行总预算 540s。
- 并发：每 key/账号按 `MaxConcurrency` 持槽，超出的无界 FIFO 等待且不计失败；`rpm.go` 用"滚动 60s + 1s slack"实现 MaxRPM；`affinity.go` 做提示缓存粘性。

### D.6 可观测性

- 账本：`internal/usage` 每调用写 JSONL（`usage.jsonl`），超限切 `usage-archive/usage-%06d.jsonl.gz` + 自研 `log-v1.bin` 索引；**没有为用量建 SQLite 表**。
- 扩展点：`usage/observe.go` 的 `Observer`（Serve/Bodies/Begin/Ledger + Watch.Attempt/End），`plugins/otel` 注册后导出 OTLP。
- 路由可观测：`gateway/trace.go`、`route_events.go`（SSE 快照）、`GET /v1/magpie/{trace,route,concurrency,limit}`、内存调用环 `Recent()`、`doctor.go` + heap/cpu/goroutine profile。
- 中间件钩子（`docs/subsystems/gateway-middleware.md`）：`onRequest / onProvider(每次尝试) / onAccount(每账号) / onEvent(每 SSE 事件) / onResponse`，加 `strategies` 与 `onUsage`；限时 15s/15s/15s/1s/5s，超时或抛错**一律 fail open**；`onAccount` 返回 `{skip:true}` 跳过该账号且不冷却；`account.ref` 是 HMAC 假名。

### D.7 工程质量

- `Makefile`：`build/cli/build-release/test/test-ui/app/icons/release/clean/dev`；构建标签 `production/nogui/gtk3/packedassets`。
- 测试体量：`internal/` 8,030 个测试文件 / 1,341,983 行，与实现约 1:1.3。
- race：`race_on_test.go` / `race_off_test.go` 用 build tag 提供包级常量，让内存/分配预算类断言在 `-race` 下放宽；`build/race-shards.sh` 分片跑 race。
- 约定：`LESSONS.md`（每晚复盘，同一课出现 3 次升级进 `docs/code-standards.md`）+ `AGENTS.md`（改子系统前必读设计文档与 LESSONS）+ `docs/code-standards.md`（"失败读取=未知"、"修一个 bug 要修到所有兄弟分支"、"测试不碰网络"）。

### D.8 移植判定（8 项）

| # | 机制 | 成本 | 我们的落点 | 现状 |
|:--:|:--|:--:|:--|:--|
| 1 | `Seat/Strategy` 调度抽象（策略只出顺序 + 代价声明 + fail-open） | 中 | `gateway/src/pool/pick.rs` 外包一层纯函数策略 | 🟡 pick 已有；策略抽象未抽 |
| 2 | 多维 key 限额（N 天/N 小时/账号/UsedPct/成本/多条） | 中 | `pricing.rs` + `apikey.rs` | 🟡 day/week/month/total + token/request |
| 3 | 失败分级与冷却表 | 低 | `provider_policy.rs` + `error.rs` | ✅ 已有（配额重置优先） |
| 4 | 订阅窗口额度模型 + pace | 高 | `core/modules/providers_quota.rs` | 🟡 额度有；pace 未做 |
| 5 | 钩子链分层（onRequest/onProvider/onAccount/onEvent/onResponse） | 中 | `gateway/src/middleware/*` | 🟡 有 request/event/response；缺 provider/account |
| 6 | 公共 IR + 协议 parse/build 对称 | 低 | `gateway/src/protocol/*` | ✅ 已有三向 |
| 7 | 拒绝学习（sentShapes） | 低 | `gateway/src/outbound/reject_learning.rs` | ❌ 缺 |
| 8 | 会话亲和（提示缓存粘性） | 低 | `gateway/src/sticky.rs` | ✅ 已有 |

### D.9 不照搬（5 项）

1. 单文件巨石：`gateway.go` 729KB、`gateway` 包 24.8 万行。
2. 进程内 JS 中间件（moejs）：Rust 侧没有等价低成本方案。
3. "JSON 文件 = 唯一真源 + 多进程共用 + 文件锁"：Tauri 单进程 + IPC 下是过度设计。
4. JSONL 账本 + 自研二进制索引：本仓已有 SQLite/region 化账本，查询更简单。
5. 8,030 个测试文件与为瘦身改链接器的 Makefile 技巧：小团队照搬会先被维护成本压垮。

---

## 14. 附录 E · 痛点 → 阶段 → 验收追溯

| 痛点 | 解决阶段 | 关键动作 | 验收证据 |
|:--|:--|:--|:--|
| P1 双壳双导航 | P1 | v4 唯一产品面；LegacyRedirect 表；旧页面三批删除；dest 表合一 | `dist/assets` 无旧页面 chunk；旧深链全部重定向不 404；`build` 绿 |
| P2 同功能多实现 | P1 + P2 | 删旧页面；demo 改构建期 alias；store 合一 | 生产包无 demo 代码；同功能只剩一处实现（grep 旧路径为 0） |
| P3 四套网关 | P3 | `GatewayRuntime` + `HostSpec`；共享账本/冷却/观测；Router 不合并 | 四端口同时在线；一次请求在统一账本可查；`cargo test -p buddy-switch-gateway` 绿 |
| P4 命令面三通道 | P0 + P5 | `check-main-parity`；`check:api` 加死命令方向；文档回写计数 | 反方向差集为空；parity 脚本绿 |
| P5 状态层多头 | P2 | `src/stores` 为唯一源；`useAccountsData` 变选择器；`v4/store` 只留 UI 偏好 | 禁止双源 import 的门禁绿；同页数字一致 |
| P6 文档漂移 | P5 | 修 4 处已知漂移；状态行/链接/计数门禁 | `check:docs` 绿；4 处已修 |
| P7 移植半途 | P4 | Wave A/B 的 13 项缺口（AppSpec/补丁器/事务/墓碑/错误本地化/多窗口/钩子/拒绝学习/熔断/账号组/浏览器守卫/峰谷价/额度四态） | 每项单测 + 一条 e2e；文档状态行同步 |
| P8 包体与 CSS 双轨 | P6（P1 先减半） | 删旧 chunk；v4 令牌改为 `:root` 覆写；recharts 按需 | 首屏 JS 与 CSS 体积对比；主题只维护一套令牌 |

**完成判据（本方案本身）**：§8.1 命令全绿 + §10 的 30 条锚点全部可在代码中指到 + §9 的 Q1–Q8 已拍板。
**当前状态**：Q1–Q8 已拍板（§9）；P0 parity、P1 单壳（旧页 44 → 0）、P2 数据层收敛、P3 主体、P4 Wave A/B/C、P5 门禁、P6 包体与 CSS 令牌收敛均已落地。剩余仅 C3 S2/S3（设计分期，需逐 Agent 验证）与 P3 可选 `HostRuntime` 清理；无必需未完成项。

### 14.1 阶段 → 能力锚点回归映射

> 每个阶段收尾时必须重跑 `check:parity`，并额外手工/单测回归下表列出的锚点。

| 阶段 | 可能影响的能力锚点（§10 编号） | 必须额外回归 |
|:--|:--|:--|
| P1 单壳 | 4、5、6、7、8、9、15、16、17、18、20 | 旧深链矩阵；账号页/额度页/网关页/设置页四类主路径 |
| P2 数据层 | 1–9、21、22、24 | 账号/积分刷新；会话副本；偏好持久化 |
| P3 网关注册表 | 11–15、25–29 | 四端口启停；单宿主失败隔离；统一账本 |
| P4-A 数据正确性 | 1–9、23、30 | 写入失败回滚/前滚；客户端接入后配置可读 |
| P4-B 网关语义 | 11–15、25–29 | 冷却/限额/熔断/钩子/拒绝学习 |
| P4-C 产品能力 | 21、22、30 | 会话用量、续跑、网关对话记录 |
| P5 门禁文档 | 全部 30 | 门禁自身负例（删锚点应红） |
| P6 优化 | 16–19 | 更新/托盘/打包/Linux 兜底 |