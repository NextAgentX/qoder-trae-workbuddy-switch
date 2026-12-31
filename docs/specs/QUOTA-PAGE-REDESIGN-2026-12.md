# 额度页重新设计：信息架构 + 数据口径

> 状态：**已落地（P0 + P1 + P2，2026-12-25）** —— 按 §7 推荐拍板（Q1–Q6 全采纳），落地范围与偏差见 §8「实施记录」（P0+P1 → §8.1–8.4；P2 三项 + 原型 v16 同步 → §8.5）。**验稿原型**：`docs/prototype/quota-page-redesign.html`（交互验稿，JSDOM 验收 21 项全过：`docs/prototype/verify-quota-page-redesign.cjs`；生成脚本 `docs/prototype/build-quota-page-redesign.cjs`）。**正式迭代原型已同步**：`docs/prototype/iteration-2026-12-v16.html`（3 tab 额度页，JSDOM 验收 17 项全过：`docs/prototype/verify-iteration-2026-12-v16.cjs`；规格 `docs/specs/PROTOTYPE-V16-2026-12.md`）。
> 范围：`src/v4/pages/QuotaPage.tsx` 与 `src/v4/features/usage/*`（含 `cc/`）。
> 关联：`docs/specs/USAGE-GATEWAY-UI-REDESIGN.md`（「一个数字只属于一本账」原则）、`docs/specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md` §4.3、`docs/specs/PROTOTYPE-V12-2026-12.md`、`docs/prototype/iteration-2026-12-v15.html` 额度视图。

## 0. 结论

> **2026-12-31 · WorkBuddy 余额**：汇总成功且含非空包码时，以汇总包码为有效集合；明细中已有包码却不在集合里的旧包，不再计入批次、合计和新快照。忽略包码首尾空白，同码多批次保留；无包码明细不猜归属，汇总失败或缺可比包码时不据此删明细。汇总独有的包仍补入。自下次成功刷新生效，不回写历史快照，也不改变消耗账本。例如回归样本剔除 500 的旧体验包后，余额为 832.42265996，而非 1332.42265996。

**根子不在哪个卡片难看**：这页有四代功能叠在一起 —— 页级 KPI 条 + 账期节奏 + 4 个 tab，而「用量总览」里又并排放了两套完整的用量仪表盘（cc 新版 / 旧版对账）。同时页面上流通着 **5 本互不相通的账、2 种单位（积分 / USD）、3 个都叫「本月」的数字**，页级 KPI 条与 Agent 筛选条把它们硬拼在一个上下文里。

**建议**：

1. **3 个 tab（额度 · 用量 · 成本）+ 1 条常驻「账本覆盖条」**；删掉页级 KPI 条、页级账期节奏、页底余额卡，全部拆进真正属于它们的 tab。
2. **「用量总览」只留一版**：`UsageDashboard`（cc-switch 移植版）为唯一用量视图；旧 `UsageStatsTab` 一套与 `overviewMode` 切换器退役；`BalanceReconcilePanel` 挪进「额度」tab 当折叠的对账区。
3. **质量账本 → 「用量 › 明细 › 质量」子页签**（它是「按账号切同一批请求」，本来就属于用量，不是额度的并列功能）。
4. **订阅台账 + 模型定价（三处合一）+ 汇率 → 「成本」tab**。
5. 每个 tab 内**自带头部 KPI**（同一账本、同一时间窗、带单位、带数据截至时间），**不再有跨账本的页级 KPI**。
6. **Agent 筛选条对 3 个 tab 全部生效，或明确写「不适用」**；不适用给去向（「去用量」），不静默显示全局数据。

---

## 1. 现状拆解

### 1.1 当前实际结构（源码）

```
QuotaPage (src/v4/pages/QuotaPage.tsx)
├─ PageHead：额度 —— "按 Agent 查看额度、用量成本与独立账本余额。"
├─ AgentFilterBar（21 控件：全部 + 20 Agent logo）
├─ SegTabs（4 个：额度日历与预测 / 用量总览 / 质量账本 / 订阅台账）  L145-155
├─ [ext 选中] ExtLedgerNotice                                        L156
├─ QuotaKpiStrip（页级 4 卡：今日已用 / 本月预估 / 临期积分 / 缓存命中率） L157
├─ QuotaCycleMeter（页级：账期节奏 6 tile + 账期起始日 / 跟随订阅）     L158
├─ quota-body（按 store.quotaTab 分支）                              L159
│   ├─ calendar → QuotaCalendarPanel（14 天柱图 + 3 tile + 今日处方 + 7 天到期日历）※固定 WB 积分账本   L101-122
│   ├─ overview →                                                       L63-92
│   │   ├─ [ext] ExtLedgerHint（文案说"下方…卡"其实只有余额卡）        L64-65
│   │   └─ SegTabs quota-overview-mode：「用量统计（cc-switch 新版）」│「旧版总览 / 余额对账」  L69-77
│   │        ├─ cc：UsageDashboard（范围 / 16 应用 chip / 供应商→模型 / 指标条 / 趋势 / 热力 / 请求日志·供应商·模型 / 同步 / 设置 / 定价 / CSV）
│   │        └─ legacy：BalanceReconcilePanel + UsageStatsTab（另一套范围 / 筛选 / KPI / 趋势 / 三页签 / 同步 / 定价抽屉 / 导出）
│   ├─ quality → QualityLedgerPanel（近 30 天，模型 × 账号，两源相加）  L123-124
│   └─ subs → SubscriptionsPanel（订阅 CRUD + ROI + 汇率 + ModelPriceOverridesCard 定价覆盖） L125-126
└─ QuotaBalanceCard（页底常驻：豆包 / Loomy / 小浣熊 三个只读余额）      L160
```

### 1.2 功能划分问题

| 编号 | 问题 | 证据（file:line） |
|:--|:--|:--|
| F1 | **一页两套完整的用量仪表盘**：overview 内再嵌一层 `SegTabs`，「cc 新版」与「旧版总览 / 余额对账」各有一套时间范围、筛选、KPI、趋势、三页签、同步、定价、导出；默认范围也不同（cc `"today"` vs 旧 `"7d"`）。`overviewMode` 只是局部 `useState("cc")`，离开即丢 | `QuotaPage.tsx:29,69-89`；`cc/UsageDashboard.tsx:83-85`；`useUsageStatsData.ts:41` |
| F2 | **页级 KPI 条横跨三个账本**，且在 `quota-body` 外，对所有 tab 都显示；4 张卡来自 3 本账 / 2 种单位（详见 §2 D1–D2） | `QuotaPage.tsx:157`；`useQuotaPageData.ts:266-308` |
| F3 | **账期节奏 + 账期设置常驻整页**：`QuotaCycleMeter` 对所有 tab 显示；「账期起始日 / 跟随订阅」写的是整页全局 `v4_policies.forecast`，与选中的 Agent、各订阅的续费日无关 | `QuotaPage.tsx:158`；`QuotaKpiStrip.tsx:67-117` |
| F4 | **四个 tab 不是同一条切分轴**：calendar＝WB 积分账本；overview＝本机 4 个 CLI 的会话用量账本；quality＝两源合并；subs＝订阅 + 定价 + 汇率。账本覆盖不同、时间窗不同（14 天 / 用户范围 / 固定 30 天 / 当月），并列在同一级没有共同维度 | §2「五本账」表 |
| F5 | **质量账本放在额度页做并列 tab**：它是「模型 × 账号的成功率 / 延迟 / 错误」，天然是「按账号切用量」，不是「额度」的并列功能 | `QualityLedgerPanel.tsx:57-65` |
| F6 | **模型定价有三张脸**：旧 tab 的 `UsagePricingDrawer`、cc tab「用量设置」里的 `PricingConfigPanel`、订阅 tab 底部的 `ModelPriceOverridesCard` —— 三处操作同一份 pricing | `SubscriptionsPanel.tsx:654`；`cc/PricingConfigPanel.tsx`；`UsagePricingDrawer.tsx` |
| F7 | **两套「应用筛选」打架**：页级 AgentFilterBar 的 `appType` 是 `claude-code / codex / opencode / gemini`（仅 4 个，其余 16 个为 `null`）；cc 仪表盘自带 16 个 chip `KNOWN_APP_TYPES` 写的是 `claude`（后端实际是 `claude-code`）、还含 `workbuddy / qoder / kimi …` 等后端扫描器从不产出的值。选 Claude Code 时过滤真实生效但 **没有任何 chip 高亮**；用户再点 chip 又悄悄覆盖 Agent 筛选 | `agent-plugins.ts:291,310,329,431`；`cc/types.ts:51-68`；`cc/UsageDashboard.tsx:86,345-347,376-387`；`usage_stats_scan.rs:171-192` |
| F8 | **Agent 筛选只对部分 tab / 部分分支生效**（`page-help.ts:46` 的「4 个页签共用的唯一选谁筛选」不成立）：credit/token 取数不带 agent（calendar 恒为 WB 账本，卡片标题还硬编码「WorkBuddy 账本」）；cc 与 legacy 只在 `isClient` 时传 appType（选 WorkBuddy/Trae/Qoder 仍传 `"all"`）；quality / subs 无 agent 入参 | `useQuotaPageData.ts:82,127-165`；`QuotaPage.tsx:79,87`；`QuotaCalendarPanel.tsx:71`；`QualityLedgerPanel.tsx:31`；`SubscriptionsPanel.tsx:69-78` |
| F9 | **重复入口**：两个「同步」调用同一个 `usage_stats_sync`；定价入口三处（同 F6）；用量设置两处 | `cc/api.ts:85-87`；`usage-stats.ts:193` |
| F10 | **陈旧/失真的文案**：`quota-kpi.ts` 三处说「下方『X · 余额与用量』卡就是它的趋势、模型、请求、密钥与积分」——而 `QuotaBalanceCard` 只有余额一行；`page-help.ts` 对额度页的说明（24 小时范围 / 53 周热力图 / 用量设置…）描述的是更早的版本 | `quota-kpi.ts:264-283`；`QuotaPageParts.tsx:192-216`；`page-help.ts:42-56` |
| F11 | **「余额与用量」卡名不副实**：页底常驻、只显示三个独立账本的余额（没有用量），质量 / 订阅 tab 底下也照样出现 | `QuotaPageParts.tsx:154-219`；`QuotaPage.tsx:160` |
| F12 | **默认落点与选项卡不符**：`quotaTab` 初值是 `"calendar"`，但概览页 / 帮助都以「用量总览」为门面 | `store.ts:342` |

### 1.3 数据统计问题（口径先摆清楚）

页面上实际在流通 **5 本账**：

| # | 账本 | 接口 / 写入 | 覆盖对象 | 单位 | 目前出现在哪 |
|:--|:--|:--|:--|:--|:--|
| L1 | **WB 积分账本**（本地观察 + 官方用量） | `get_credit_statistics(region="all")` → 仅 WB 国内 + 海外合并 | WorkBuddy 账号池 | 积分 | 页级「今日已用」（全部 / 网关型）、calendar 全部、今日处方、临期积分、对账面板 |
| L2 | **统一 Token 账本** | `get_token_statistics(7, "all")`（WB / codebuddy-cli / codebuddy-ide / workbuddy-ai / trae-gateway / trae-client） | WB + Trae（+ CodeBuddy） | tokens（+credit） | 页级「缓存命中率」（全部 / 网关型） |
| L3 | **会话用量账本 usage-stats** | `usage_stats_*`：扫 `.claude/projects`、`.codex/sessions`、`.gemini/tmp`、`opencode.db`、`.dsh/sessions`、`.gemini/antigravity`（2026-12-27 补 dsh / agy，口径对齐 cc-switch `fresh_input_sql` + Codex 速率档 / 长上下文 / 模型归一化） | 本机 CLI（claude-code / codex / gemini / opencode / dsh / agy） | USD（按定价折算） | cc 仪表盘、旧仪表盘、client 型的「今日已用 / 缓存命中率」、forecast「本月预估」（全量 L3）、订阅 ROI 月成本 |
| L4 | **网关流水 gateway_usage** | `gateway_usage/<YYYY-MM-DD>.jsonl` | WB / Trae / Qoder 网关请求 | tokens / credit | **只有质量账本** |
| L5 | **独立账本** | 账号 `raw.remaining` 最新采样 | 豆包 / Loomy / 小浣熊 | 额度 / 积分 | 页底余额卡 |

对应问题：

| 编号 | 问题 | 证据（file:line） |
|:--|:--|:--|
| D1 | **「今日已用」随 Agent 换账本、换单位，且不标单位**：全部 / 网关型＝`summary.usageToday`（L1 积分，无单位后缀）；client 型＝`clientKpi.todayCost`（L3 USD，前缀 `$`）；小字写「全部 Agent 合计」，实际 L1 只是 WB 账号池 | `useQuotaPageData.ts:279-292`；`quota-kpi.ts:174-176,203-212` |
| D2 | **同一行 4 张 KPI 分属 3 本账**：今日（L1 积分或 L3 USD）/ 本月预估（L3 USD）/ 临期积分（L1 积分）/ 缓存命中率（L2 或 L3），且对所有 tab 显示 | `useQuotaPageData.ts:266-308` |
| D3 | **「本月预估」与所选 Agent 无关**：`getQuotaForecast()` 无参，读 usage-store **全量**记录做当月线性外推（没有 app 过滤、不含网关 L4，也不含积分 L1）。选 WorkBuddy / Trae / Qoder / 任一 client 都是同一个数 | `useQuotaPageData.ts:111-124`；`usage_stats_forecast.rs:231-239` |
| D4 | **同屏至少 4 个「本月」**：页级 KPI「本月预估 $」（L3）、`QuotaCycleMeter`「本月已用 $」（同一 forecast）、calendar 的「本月消耗」（L1 本地观察）与「官方用量（本月）」（L1 官方）；自然月 vs 自定义账期又各一种 | `QuotaCycleMeter.tsx:123-128`；`QuotaCalendarPanel.tsx:79-81`；`quota-kpi.ts:140-149` |
| D5 | **「缓存命中率」两套公式 / 两个源**：全部 / 网关型＝`cacheRead/(cacheRead+uncached)`（L2）；client 型＝`overview.summary.cacheHitRate*100`（L3） | `useQuotaPageData.ts:210-213,155` |
| D6 | **「全部」不是全部**：`get_credit_statistics(region="all")` 的 all = WB 国内 + 海外，不是全部 Agent；`get_token_statistics(7,"all")` 的 sources 也不含 Qoder、4 个 CLI、独立账本 | `useQuotaPageData.ts:82` |
| D7 | **网关流量进不了用量总览**：L4 只进质量账本；L5 的 2API 请求（`external_gateway_usage.json`）不进任何页面。选 WorkBuddy 这类网关平台 Agent，在「用量总览」看不到自己网关的消耗 | `usage_stats_scan.rs:171-192`；`usage_stats_quality.rs:6-9` |
| D8 | **质量账本两源直接相加（已知重复计数）**：后端注释自认「两源无共享请求 id，相加口径，不做跨源去重；同一物理请求若既被客户端会话导入又经过网关，可能两源各计一次」；`totalRequests = usage_count + gateway_count`，`successRate = success / total`；gateway 源没有延迟 / 错误 / USD 成本，混合组的 `avgLatencyMs` / `topError` / `estimatedCostUsd` 只覆盖一半请求却当全组 | `usage_stats_quality.rs:14-24,204-232` |
| D9 | **时间基准靠前端 `new Date()` 猜**：前端用浏览器本地日期拼 `YYYY-MM-DD` 去匹配后端 `daily[].date`；后端 forecast / credit 用进程本地 `chrono::Local`。跨时区或跨午夜的 Web 宿主会错位 →「今日」匹配不到 → 显示「—」 | `useQuotaPageData.ts:27-29,138-139,233-236`；`usage_stats_forecast.rs:214-226` |
| D10 | **0 与未知混用**：client KPI 的 `costOf()` 找不到当天就是 `null`，文案变成「暂无今日用量数据（可在「用量总览」同步会话日志）」——「没有记录」与「今天花了 0」不可区分；而 L1 的 `daily` 里 usage=0 是真实 0 | `useQuotaPageData.ts:140-145`；`quota-kpi.ts:211` |
| D11 | **「账期节奏 / 预计耗尽」是自证循环**：`usedPct = monthToDateUsd / forecastUsd`，而 `forecastUsd = 月内已用 ÷ 已过天数 × 账期总天数`（线性外推）⇒ `usedPct ≡ 已过天数 / 总天数`，节奏恒为「正常」；`预计耗尽` 恒等于账期结束日。分子分母同源（同一 L3 明细），栅格上什么也测不出来；且 `forecastUsd` 不是预算，不存在「耗尽」的对象 | `usage_stats_forecast.rs:238-239`；`QuotaCycleMeter.tsx:36-42,57-60,144-148`；`quota-pace.ts:321-357` |
| D12 | **「临期积分」取数组第一个**：`expiringAccounts[0]` 是账号数组顺序，不是最近到期；多个临期账号只展示一个 | `useQuotaPageData.ts:168-169` |
| D13 | **KPI 的本地 forecast 会过期**：`QuotaKpiStrip` 的 `refreshedForecast` 只在保存账期时写；之后实时事件让父级 `forecast` 更新，但 `activeForecast = refreshedForecast ?? initialForecast` 永远盖住新值（组件在 `quota-body` 外，切 tab 不卸载） | `QuotaKpiStrip.tsx:41,47,53-65` |
| D14 | **配置与所属 tab 不对位**：模型定价在订阅 tab 底部；汇率（`policies.finance`）在订阅 tab；账期（`policies.forecast`）在页级 KPI 条里 | `SubscriptionsPanel.tsx:654`；`QuotaKpiStrip.tsx:38-50` |
| D15 | **多路各自刷新**：`useQuotaPageData`、`QualityLedgerPanel`、`SubscriptionsPanel`、`useUsageStatsData` 各自 `useUsageLogRecorded`；挂载时同时发 credit + token + forecast + clientKpi + cc 的 5 路请求，无统一刷新令牌 / 节流 | 各文件 |

---

## 2. 设计原则（写死，后面所有取舍照此裁决）

1. **一个数字只属于一本账**（沿用 `USAGE-GATEWAY-UI-REDESIGN.md`）：账本名必须和数字同屏；除了「对账 / 覆盖条」，不做跨账本相加或对比。
2. **一个数字只有一个公式、一个时间窗、一个单位**：单位写在值上或紧跟其后，不靠读者猜。
3. **筛选器必须在全页说真话**：Agent 筛选要么生效，要么显式写「不适用」并给去向；不静默展示全局数据。
4. **空值 ≠ 0**：未采集 / 无数据 `—` + 一句原因；真实 0 就是 `0`。
5. **预测 ≠ 额度**：没有显式预算（budget）就不画进度条、不叫「耗尽 / 预算 / 节奏」。
6. **重复来源不直接相加**：两个数据源（usage_records / gateway_usage）重叠时先对账去重，或分列展示、合计只给区间。
7. **单一入口**：同步、定价、用量设置、账期设置各只留一个入口，放在它所属的 tab 里。
8. **时间基准以数据为准**：后端给 `asOf` / 日期 key，前端不拿 `new Date()` 去猜「今天」「昨天」。

---

## 3. 目标信息架构

```
额度  (QuotaPage)
├─ PageHead：额度 ——「还剩多少、用在哪、值不值」
│   actions：[仅本地统计]  [同步]（唯一）               ← 「同步」挪到页头
├─ AgentFilterBar（唯一 scope 选择器，保留现状）
├─ LedgerCoverageBar（新增，常驻一行）
│   当前：全部 Agent ｜ 命中账本：[WB 积分] [统一 Token] [会话用量] [网关流水] [独立账本]
│   数据截至 12-25 14:32 · 各账本口径不同，不相加            ← 点开看每本账的覆盖范围
├─ Tabs（3 个）
│   ├─ ① 额度（默认）—— 还剩多少 · 何时到期 · 先用谁
│   ├─ ② 用量 —— 用了多少 · 花在哪 · 趋势如何 · 质量如何
│   └─ ③ 成本 —— 订阅多少钱 · 值不值 · 单价对不对
└─ 抽屉（按需）：请求详情 / 模型定价 / 用量设置 / 账期设置 / 订阅编辑
```

**删掉**：页级 `QuotaKpiStrip`、页级 `QuotaCycleMeter`、页底 `QuotaBalanceCard`、`overviewMode` 切换器、旧版 `UsageStatsTab` 一套。

### 3.1 账本覆盖条（新组件）

一行常驻、随 Agent 切换更新，回答「我现在看的是哪本账、覆盖到哪、什么没被算进去」：

- 每个命中的账本一个 chip（有数据的实心、没数据的描边），点击展开看：数据源、覆盖对象、口径一句话、最近采集时间。
- 选中 Agent 后没有某本账 → 该 chip 消失，并在同一行写「该 Agent 不产生会话用量 → 去用量 / 去网关请求日志」这类去向。
- 「全部 Agent」时：各 chip 并排，明确写「各账本由不同数据源产生，**不相加**」。

### 3.2 Tab ①：额度（默认）

回答：**还剩多少、何时到期、先用谁**。只用一本账（当前 Agent 的积分账本 / 账号余额 / 独立账本）。

| 区块 | 内容 | 数据来源 | 适用 |
|:--|:--|:--|:--|
| 头部 KPI ×4 | 可用积分 · 本周期已用（积分）· 临期积分 · 下次重置 / 到期日（见 §4.3） | L1（WB 积分账本）或账号余额 | 有积分 / 账号余额的 Agent |
| 消耗与到期 | 近 14 天积分消耗（标「WB 积分账本」，**只在选 WB / 全部时显示**）+ 未来 7 天到期日历 | L1.daily + 账号到期字段 | 同上 |
| 今日处方 | 按**最近到期**排序（`expiringAt` 升序），取前 2 条 + 「展开全部」；保留「设为今日优先」 | 账号到期字段 | 同上 |
| 余额对账（折叠） | 原 `BalanceReconcilePanel`：上游余额 vs 本地观察、偏差 | L1 | 同上 |
| 独立账本卡 | 豆包 / Loomy / 小浣熊：余额、只读账号数、2API 端口、备注（原 `QuotaBalanceCard` 的两种形态） | L5 | ext 选中 / 全部时的汇总 |
| 无额度账本空态 | 接入 / 用量型 Agent：「{name} 没有额度账本，它的用量记在会话用量账本」+ [查看用量] | — | client 选中 |

- 选中 Trae / Qoder：用账号余额 / 到期字段渲染账号级额度，**不渲染 WB 的 14 天积分图**（不再硬编码「WorkBuddy 账本」）。
- 「全部 Agent」：按平台分组的账号余额 / 临期列表 + 到期日历；14 天积分图只标「WB 积分账本」一段。

### 3.3 Tab ②：用量

回答：**用了多少、花在哪、趋势、质量**。只用一本账（L3 会话用量账本，USD），一个时间范围。

```
用量
├─ 工具栏（一行）：时间范围（唯一，跨子页签保留）｜[当前 Agent 固定为应用筛选，不再有 16 个 app chip 打架]｜供应商 → 模型｜同步（与页头同款，只保留一个）
├─ 指标条（跟随时间范围，同源 usage_stats_overview）：
│    总成本（USD） · 请求数 · 真实 Tokens · 缓存命中率 · 平均每完成任务成本
├─ 趋势图 / 热力图（保留 cc 版）
└─ 明细子页签 ×4：请求日志 ｜ 供应商 ｜ 模型 ｜ 质量（原 QualityLedgerPanel）
     · 质量子页签：仅一个时间窗说明（近 30 天）；两源分列＝「会话记录 N · 网关流水 M」，合计给区间或去重后值（见 §4.2）
```

- **只剩一个版本**：`UsageDashboard`（cc）。`overviewMode` 与「旧版总览 / 余额对账」整块移除；`BalanceReconcilePanel` 去 Tab ①。
- **应用筛选**：删掉 cc 内 `KNOWN_APP_TYPES` 的 16 个 chip——它本来就被页级 AgentFilterBar 覆盖。过滤值改用 agent 的 `appType`；无 `appType` 的 client Agent（kimi / zcode 等）显示「无用量账本映射」。
- **网关平台 Agent（WorkBuddy / Trae / Qoder）**：cc 仪表盘不再假装 `"all"` —— 在用量 tab 顶部显示一句「网关流量记在网关流水账本，不进入会话用量账本 → 看网关请求日志」；本期不做网关账本并入（列为二期，见 §7）。
- **账期与预估**（原 `QuotaCycleMeter` + 账期设置）：放用量 tab 底部一张卡，标题「账期与成本预估」；只显示三个数：账期（起止 / 剩余天数）、本期已用 USD、按当前日均的月底预估 USD；**删除「预计耗尽」与节奏徽标**（D11 的自证循环）。账期设置（起始日 / 跟随订阅）做成卡片右上角的「设置」Popover，不再整页常驻。无预算配置就不画进度条与「已用占比」。

### 3.4 Tab ③：成本

回答：**订阅多少钱、值不值、单价对不对**。只用一本账（订阅台账）。

| 区块 | 内容 |
|:--|:--|
| 头部 KPI ×3 | 月订阅支出（基准币）· 本月会话成本（USD，引用用量账本，明确标源）· 最近续费（N 天内） |
| 订阅台账 | 现有 `SubscriptionsPanel`（CRUD / 续费日 / 利用率 / ROI）—— ROI 的「本月用量成本」引用 L3 当月 `totalCost`，并标注「会话用量账本 · 不含网关与积分账本」 |
| 模型定价 | **唯一入口**：`ModelPriceOverridesCard` + `cc/PricingConfigPanel` + 旧 `UsagePricingDrawer` 三合一，一个「模型定价」抽屉（覆盖价 / models.dev 同步 / 重算） |
| 汇率与基准币 | 现有 `policies.finance`（基准币 + 汇率 + 在线刷新） |

### 3.5 现有组件去向表

| 现状 | 去向 |
|:--|:--|
| `QuotaCalendarPanel` | → 额度 tab 主体（去掉「预测」字样） |
| `QuotaKpiStrip` + `quota-kpi.ts` | 拆解：4 张卡按账本分给 额度 tab（积分）与 用量 tab（USD）的头部 KPI；`refreshedForecast` 本地覆盖问题一并消失（账期状态收敛到用量 tab 内） |
| `QuotaCycleMeter` + `quota-pace.ts` 的 forecast 适配 | → 用量 tab「账期与成本预估」卡（去掉耗尽 / 节奏） |
| `overviewMode` SegTabs | 删除 |
| `cc/UsageDashboard` | 保留，成为唯一用量视图；删内嵌 app chip；`initialAppType` 改为受控的 `appType`（由 AgentFilterBar 决定，不再可被 chip 覆盖） |
| `UsageStatsTab` + `useUsageStatsData` + `UsageFilterBar` + `UsageKpiGrid` + `UsageTrendCard` + `UsageTrendChart` + `UsageLogTable` + `UsageRequestDrawer` + `UsagePricingDrawer` + `derive*.ts` + `usage-csv.ts` + `request-log-columns.ts` + `RequestLogColumnsMenu.tsx` + `usage-log-row.ts` | 退役删除（删除前扫引用；`usage.css` 同步清） |
| `BalanceReconcilePanel` + `balance-reconcile.ts` | → 额度 tab 的折叠「余额对账」区 |
| `QualityLedgerPanel` + `quality-ledger.ts` | → 用量 tab › 明细 › 质量 子页签 |
| `SubscriptionsPanel` | → 成本 tab；移出 `ModelPriceOverridesCard` |
| `ModelPriceOverridesCard` / `cc/PricingConfigPanel` / `UsagePricingDrawer` | → 合并为成本 tab 的一个「模型定价」抽屉 |
| `QuotaBalanceCard` | → 额度 tab 的独立账本卡 / 全部时汇总卡；不再页底常驻 |
| `ExtLedgerNotice` / `ExtLedgerHint` / `quotaExt*.Copy` | 改为账本覆盖条 + 各 tab 一句空态；删掉「下方…卡」的假引用 |
| `page-help.ts` 的 `quota` 段 | 按新 IA 重写 |
| `store.quotaTab` 旧值 | `calendar`→`quota`、`overview`→`usage`、`subs`→`cost`、`quality`→`usage`（进用量并默认打开「质量」子页签）；迁移在 store 归一化里做 |

---

## 4. 数据口径契约

### 4.1 指标字典（唯一公式）

| 指标 | 唯一账本 | 来源 / 公式 | 单位 | 不得与什么混用 |
|:--|:--|:--|:--|:--|
| 可用积分 | L1 | `credit_stats.summary.currentRemaining` | 积分 | 独立账本余额（L5） |
| 今日已用（积分） | L1 | `summary.usageToday`（标「本地观察」）或 `officialUsage.summary.usageToday`（标「官方」），二选一并显示来源 | 积分 | L3 的 USD totalCost |
| 本期已用（积分） | L1 | `summary.usageThisMonth`（同上标来源） | 积分 | — |
| 临期积分 | L1 / 账号 | 7 天内到期积分包之和；排序键 `expiringAt` 升序 | 积分 | 可用积分 |
| 今日成本 | L3 | `usage_stats_overview(range=today).summary.totalCost` | USD | 积分数值比较 |
| 本期成本 | L3 | `usage_stats_overview(range=本账期).summary.totalCost` | USD | — |
| 本月预估成本 | L3 | `forecastUsd = 本期已用 ÷ 已过天数 × 账期总天数` | USD | 预算 / 额度上限（没有 budget 不画进度） |
| 缓存命中率 | L3 | `overview.summary.cacheHitRate` | % | L2 的 `cacheRead/(cacheRead+uncached)` |
| 成功率 | 质量（去重后单源） | `successCount / totalRequests`；status 缺失不计入 success/failed 但计入 total（保持现有诚实说明） | % | 两源相加的 total |
| 独立账本余额 | L5 | 账号 `raw.remaining` 最新采样（同 provider 内求和） | 额度 / 积分 | 积分账本 |

### 4.2 质量账本去重口径（二选一，推荐 A）

- **A（推荐，本期）**：**分列不合并**。质量子页签默认只看「会话用量账本」；切到「网关流水」看网关侧；「合计」一栏不给单一数字，只给区间 `max(N, M) ≤ 真值 ≤ N + M` 并注明「两源无共享请求 id，无法去重」（复刻 `USAGE-GATEWAY-UI-REDESIGN.md` §4 的对账思路）。`successRate / avgLatencyMs / estimatedCostUsd` 只按**单源**算，不跨源。
- **B（二期）**：按 `(model, ±120s, prompt/completion ±1%, 一对一)` 逐条对账扣重叠，落地后再给合计。两源都补请求指纹字段。

### 4.3 各 tab 头部 KPI（替代页级 KPI 条）

| Tab | 卡片 | 定义 | 空值语义 |
|:--|:--|:--|:--|
| 额度 | 可用积分 | L1 `currentRemaining`（或账号余额汇总） | 无账号 → `—` |
| 额度 | 本周期已用 | L1 `usageThisMonth`（标来源：本地观察 / 官方） | 无数据 → `—` |
| 额度 | 临期积分 | Σ 7 天内到期积分包，排序 `expiringAt` | 无 → `0` + 「无临期积分」 |
| 额度 | 下次重置 / 到期 | 最近的到期 / 重置日 | 无 → `—` |
| 用量 | 总成本 | L3 range 内 `summary.totalCost` | 无记录 → `$0.00`；接口失败 → `—` |
| 用量 | 请求数 | L3 `summary.totalRequests` | 同上 |
| 用量 | 真实 Tokens | L3 `summary.totalTokens`（含 cache 分项） | 同上 |
| 用量 | 缓存命中率 | L3 `summary.cacheHitRate` | 无 → `—` |
| 成本 | 月订阅支出 | 订阅台账按基准币折算 | 无订阅 → `—` + 「添加订阅」 |
| 成本 | 本月会话成本 | L3 当月 `totalCost`（标「会话用量账本」） | `—` |
| 成本 | 最近续费 | 最近 `renewDay` | 无 → `—` |

所有 KPI 卡固定带：**账本名（小 chip）+ 单位 + 「截至 HH:mm」**。

### 4.4 时间基准

- 所有「今天 / 昨天 / 本月」以**后端返回的 `asOf` 与 `daily[].date`** 为准；前端只按后端给的 key 查表，不再 `new Date()` 自行拼 key。
- 所有账本的「今日」必须同一时区（除债：后端在响应里给 `asOf` 与 `tz`，前端原样显示）。

### 4.5 空值 / 错误语义

- `0`：接口成功且确实没有消耗。
- `—`：接口失败 / 未采集 / 该 Agent 不适用。旁边必须有一句原因（可点「重试」或「去同步」）。
- 接口失败不得显示成 0，也不得显示成「暂无数据（去同步）」。

---

## 5. 被否掉的两种切法

| 方案 | 为什么不做 |
|:--|:--|
| B. 保留 4 tab，只清理重复（删旧版、合定价） | 改动小，但根因没动：4 个 tab 的账本覆盖 / 时间窗仍不一致，页级 KPI 仍跨账本，Agent 筛选仍只对部分 tab 生效 |
| C. 按账本切 tab（积分账本 / 会话账本 / 网关流水 / 独立账本） | 用户按「问题」来而不是按数据管线来；多数用户只有 1–2 本账，多数 tab 常年空着；账本之间不可比 |

采纳方案 A（按问题切 3 tab + 账本覆盖条）：每个 tab 回答一个问题，每个数字落在唯一账本里，账本覆盖差异由覆盖条显式说明。

---

## 6. 分期与验收

### P0 — 口径纠错（不改布局也必须做）

1. 删 `overviewMode` 与 legacy 仪表盘（`UsageStatsTab` 一套），`BalanceReconcilePanel` 移入额度 tab。
2. 拆页级 `QuotaKpiStrip` / `QuotaCycleMeter` / `QuotaBalanceCard`；KPI 按 §4.3 分到各 tab，带账本 + 单位 + 截至时间。
3. forecast 改名「本月预估成本（按当前日均）」，删「预计耗尽 / 节奏徽标 / 已用占比进度条」；账期设置收进同一张卡。
4. 统一 agent→appType 映射（`claude-code`），删 `KNOWN_APP_TYPES` 16 chip；网关型 / 无 appType 的 agent 在用量 tab 给明确说明而非 `"all"`。
5. 时间基准：后端给 `asOf` / key，前端不猜今天。
6. 质量账本改分列不合并（§4.2 A），`totalRequests` 不再两源相加。
7. 定价三入口合一 → 成本 tab 的「模型定价」抽屉。
8. 「临期积分」按 `expiringAt` 升序；「今日已用」不再出现「全部 Agent 合计」却只算 WB。
9. 修 `page-help.ts` 的 `quota` 描述与 `quotaExt*.Copy` 的假引用。

### P1 — 信息架构

10. 3 tab（额度 / 用量 / 成本）+ 账本覆盖条；`store.quotaTab` 旧值迁移。
11. Agent 筛选在 3 个 tab 全部生效 / 明确不适用（额度：账号池过滤；用量：appType 过滤；成本：不适用→去用量）。
12. 额度 tab 按 Agent 类型分支（WB 积分 / 其他平台账号余额 / 独立账本 / 无账本空态）；14 天积分图只在 WB 或全部时出现并标账本。
13. 质量账本成为用量 › 明细 › 质量子页签。
14. 单一「同步」入口（页头），单一「用量设置」（只留显示偏好 / 币种 / 刷新间隔）。

### P2 — 增强（本期可不做）

15. 网关流水并入用量账本（按 `USAGE-GATEWAY-UI-REDESIGN.md` 的「账本」参数，二选一或分列）。
16. 独立账本 Agent 的余额趋势 / 请求明细卡。
17. 统一刷新令牌 + 节流：一次 `usage_log_recorded` 只触发一次本页重取。

### 验收清单（可逐条断言）

- [x] 页面不再出现 `quota-overview-mode`、`用量统计（cc-switch 新版）`、`旧版总览 / 余额对账`。（旧仪表盘与 `overviewMode` 已删，退役清单见 §8.3）
- [x] 页面只有一个 `usage_stats_sync` 入口；只会看到一套时间范围、一套应用筛选。（同步留在用量 tab 工具条，§8.2-1；16 个应用 chip 已删，应用范围跟随顶部 Agent 筛选）
- [x] 页级 KPI 条 / 账期节奏 / 页底余额卡不再出现在 `quota-body` 之外；每个 tab 内 KPI 同账本、带单位、带截至时间。（`QuotaTabKpis`：账本小签 + 单位 + as-of，§8.1）
- [x] 选「全部 Agent」→ 额度 tab 的「今日已用」带「WB 积分账本」chip 且单位是「积分」，不出现「全部 Agent 合计」字样。（落地为 4 KPI：可用积分 / 本周期已用 / 临期积分 / 下次到期，每张带「WB 积分」小签，单位「积分」；无「全部 Agent 合计」文案）
- [x] 选 WorkBuddy → 用量 tab 顶部出现「网关流量不进入会话用量账本 → 看网关请求日志」说明，不显示 `"all"` 全量数据。（`QuotaUsageTab` credit / gateway 分支 notice + 「去网关请求日志」+ 网关流水账本，P2 后在下方直接看近 14 天流水，§8.5）
- [x] 选 Claude Code → 用量 tab 请求里 `appType=claude-code`，且界面没有 `claude` 死 chip。（`UsageDashboard` 受控 `appType`，`KNOWN_APP_TYPES` 16 chip 已删，§8.1）
- [x] 选 Trae → 额度 tab 无「WorkBuddy 账本」字样、无 WB 14 天积分图。（gateway 分支：账号池 4 KPI + 账号余额表 + 处方；`quota-credit-ledger` 只在 credit / all 渲染）
- [x] 同屏只有一个数字叫「本月…」；「本月预估成本」旁不再有「预计耗尽」。（`QuotaPeriodCard` 改名「账期与成本预估」，删「预计耗尽 / 节奏徽标 / 进度条」，§8.1）
- [x] 质量子页签：`totalRequests` 不等于两源之和；混合组不显示单一 `avgLatencyMs` / `estimatedCostUsd`。（`qualityRequestRange` 给区间 + `qual-split` 两源分列，`QualityLedgerPanel`）
- [x] 接口失败 → `—` + 原因；接口成功无消耗 → `0`；两者文案不同。（`QuotaPageParts` / `QuotaGatewayLedger` / `IndependentLedgerDetails` 的 error 与 empty 分支分开）
- [x] 任意 tab 切换、Agent 切换，页面不再有「选了 A 却显示 B 的数字」。（`QuotaPage.redesign.test.tsx` 24 用例 + 覆盖条按 Agent 重算；成本 tab 明确「不随顶部 Agent 筛选变化」）

---

## 7. 待拍板

| # | 问题 | 推荐 |
|:--|:--|:--|
| Q1 | 3 个 tab 的命名：额度 / 用量 / 成本 | 采纳 |
| Q2 | 质量账本去重：A 分列给区间（本期） vs B 二期逐条对账 | A |
| Q3 | 预测（本月预估成本）是留在用量 tab 底部，还是整个删除（只在成本 tab 看到本月会话成本） | 留用量 tab 底部，但改名、去「耗尽 / 节奏」 |
| Q4 | 网关流水（WorkBuddy/Trae/Qoder 2API）何时并入用量账本 | P2；本期先用覆盖条 + 去向说明 |
| Q5 | 旧 `UsageStatsTab` 一套是否直接删（而不是留着 feature flag） | 直接删；git 历史可查 |
| Q6 | 默认 tab 是「额度」还是「用量」 | 额度（与页面名一致；有额度账本的 Agent 占多数） |

---

## 8. 实施记录（2026-12-25 落地，P0 + P1，同日续做 P2 + 原型 v16）

按 §7 推荐全部采纳落地；只改前端（`src/v4/pages/QuotaPage.tsx`、`src/v4/features/usage/*`、`store.ts`、`page-help.ts`），后端 Rust 未动（复用既有 `get_credit_statistics` / `get_quota_forecast` / `get_v4_policies`）。

### 8.1 落地对照

| 方案条目 | 落地位置 |
|:--|:--|
| 3 tab（额度 / 用量 / 成本）+ 默认「额度」+ 旧值迁移 | `QuotaPage.tsx`：`QUOTA_TABS`、`normalizeQuotaTab`（`calendar→quota`、`overview/quality→usage`、`subs→cost`）；`store.quotaTab` 默认 `"quota"`（仍是 string，不持久化） |
| 账本覆盖条（5 本账 / 不命中给去向） | `quota-ledger.ts`：`QUOTA_LEDGERS`（credit/token/session/gateway/independent）、`quotaLedgerKind(agentId)`、`ledgersForAgent`、`coverageNote` / `unmappedAgentNote` / `gatewayUsageNotice`；`QuotaCoverageBar.tsx`（chip 可点开看数据源 / 覆盖 / 口径；不命中渲染 `quota-ledger-none` 说明 + 去向） |
| tab 头 KPI（同账本 + 单位 + 截至时间），页级 KPI 条退役 | `quota-tab-kpi.ts`（`buildCreditKpis` / `buildAccountKpis` / `buildCostKpis`、`formatAsOf` / `formatAsOfDate`、`nextRenewalInfo`）+ `QuotaTabKpis.tsx` |
| 额度 tab 按 Agent 分支 | `QuotaLedgerTab.tsx`：all（4 KPI + 全部账号处方 + 14 天柱图 + 7 天到期日历 + 折叠对账 + 独立账本汇总卡）/ WorkBuddy·credit（同上去掉独立账本卡）/ Trae·Qoder·gateway（账号池 4 KPI + 账号余额表 + 处方，**无 WB 图**）/ 独立账本（单卡，无 KPI）/ 有 appType 的接入型（空态 + 「查看…的用量」带 appType 跳用量 tab）/ 无 appType 接入型（Kimi 等 10 个：空态说明） |
| 「临期积分」按 `expiringAt` 升序、全量账号 | `useQuotaPageData.ts` `sortExpiringAccounts` / `normalAccounts`（不再 `slice(0, 2)`）；处方默认列前 2 条 + 「展开全部（N 条）」 |
| 余额对账挪进额度 tab 折叠 | `QuotaLedgerTab.tsx` `quota-reconcile-fold`（默认折叠，展开才渲染对账主体）；`BalanceReconcilePanel` 保留 |
| 14 天积分图只在 WB / 全部出现并标账本 | `QuotaLedgerTab.tsx` 仅 `credit`（WB）/ `all` 分支渲染 `quota-credit-ledger` |
| 旧仪表盘退役 | 删除 `UsageStatsTab` 一套与 `overviewMode`（共删 27 个旧源码 + 17 个旧测试，见 §8.3）；`cc/UsageDashboard` 为唯一会话用量视图 |
| 用量 tab 分支 + 底部「本月预估成本」 | `QuotaUsageTab.tsx`：session / all → `<UsageDashboard appType onOpenPricing>` + `QuotaPeriodCard`；credit 与 gateway（WB / Trae / Qoder）→ 网关流量说明 + 「去网关请求日志」；独立账本 → 提示卡 + 「去额度看独立账本余额」；无 appType → 未接入提示。`QuotaPeriodCard.tsx` 改名「账期与成本预估」，**删「预计耗尽 / 节奏徽标 / 进度条」**，账期设置收进同一张卡，`quota-forecast.ts` 生成锚点来源文案 |
| 质量账本成为用量 › 明细 › 质量子页签，两源分列不合并（Q2 A） | `cc/UsageDashboard.tsx` `TABS` 增 `"quality"` 渲染 `QualityLedgerPanel`；`quality-ledger.ts` 新增 `qualityRequestRange`（单源单值；多源计数齐 → `low = max(各源条数)` – `high = 合计`；计数不齐 → 区间未知原样合计）；`QualityLedgerPanel.tsx` 顶部 `qual-split` 两源分列条 + 行/合计显示区间 + `QUALITY_SPLIT_NOTE` |
| Agent 筛选 3 tab 生效 / 明确不适用；统一 appType 映射、删 16 chip | `cc/UsageDashboard.tsx` 改受控 `appType`（删内部 `useState` + 16 个 app chip + 内部定价抽屉）；`cc/types.ts` 删 `KNOWN_APP_TYPES` / `AppTypeFilter`；用量副标题「应用范围跟随顶部 Agent 筛选」；成本 tab `quota-cost-scope-note` 写「不随顶部 Agent 筛选变化」 |
| 定价三入口合一 | 成本 tab `quota-pricing-entry`「编辑模型定价」→ `QuotaPage` 持有的 `<V4Drawer title="模型定价" data-role="quota-pricing-drawer"><PricingConfigPanel/></V4Drawer>`；删 `ModelPriceOverridesCard.tsx`（`SubscriptionsPanel` 不再渲染）及旧 `UsagePricingDrawer` |
| 页底 `QuotaBalanceCard` 退役 → 独立账本卡 | `QuotaPageParts.tsx` 重写为仅留 `shortDate / fmtDate / fmtNum / formatExtBalance / ExtLedgerHint / ClientAgentEmpty / CreditBars / ExtBalanceItem`；`QuotaPageParts` 旧四件（QuotaBalanceCard / ExtLedgerNotice / QuotaQualityPanel / QuotaSubsPanel）删除 |
| `page-help.ts` quota 段重写；`QuotaExt*.Copy` 假引用清除 | `src/v4/page-help.ts` quota 段整段按 3 tab + 覆盖条重写；假引用随旧组件删除 |
| 样式 | 新 `quota-redesign.css`（`.qcov*` / `.qkpi-*` / `.qual-split*` / `.quota-body` 动效；原 `usage.css` 里的额度页动效并入）；旧 `usage.css` 随旧组件删除 |

### 8.2 与方案的偏差（已确认）

1. **「同步」按钮留在用量 tab 的 cc 工具条，不进页头**。方案 P1-14 写「单一同步入口（页头）」；实施保留在 `UsageDashboard` 页头（它刷新的就是会话用量账本，与其同屏），额度页 `PageHead` 的 actions 只放「仅本地统计」chip。理由：该同步只对会话用量账本生效，放页头会让额度 / 成本 tab 出现「同步什么」的歧义。入口仍只有一个。
2. **WorkBuddy 的用量 tab 与 Trae / Qoder 同按「网关型」处理**。WorkBuddy 的 `kind` 是 `credit`（额度 tab 显示积分 KPI），但用量 tab 不显示空会话仪表盘，而是「网关流量不在会话用量账本 → 去网关请求日志」（`QuotaUsageTab` 对 `kind === "credit" || kind === "gateway"` 同分支）。
3. **`store.quotaTab` 维持 `string` 且不持久化**；旧值 `calendar / overview / quality / subs` 仅由 `QuotaPage.normalizeQuotaTab` 在渲染时归一，不写迁移脚本。
4. **P2 三项**（Q4 网关流水并入用量账本、独立账本余额趋势 / 请求明细、统一刷新令牌）在 P0+P1 落地时留待二期，**已于同日续做完成**（见 §8.5；其中 Q4 的落地方式是「分列只读、不并入会话用量成本」：网关流水账本在用量 tab 独立成卡，不进会话用量账本的 USD 合计）。

### 8.3 验证证据（2026-12-25）

- 新增单测：`quota-ledger.test.ts`、`quota-tab-kpi.test.ts`、`quota-forecast.test.ts`、`pages/__tests__/QuotaPage.redesign.test.tsx`；`quality-ledger.test.ts` 追加 `qualityRequestRange`。5 个文件 69 用例全过（覆盖：3 tab 骨架 + 旧值归一、覆盖条 all=5 chip / trae=2 / kimi=0、KPI 账本签与截至时间、处方排序与展开、折叠对账、Trae 账号余额表无 WB 图、豆包独立账本卡、Claude Code 空态跳用量带 `appType=claude-code`、用量 tab 四分支、成本 tab 3 KPI + 单一模型定价抽屉、选 Agent 不影响成本 tab）。
- 全量 `vitest run`：**219 文件 / 2142 通过 / 2 skipped / 0 失败**。
- `npx tsc --noEmit`：本任务触及文件 0 错（唯一报错 `src/v4/features/gateway/gateway-source-model.ts(10,15)` `TranslationKey` 未导出 —— 并行会话的未跟踪文件，与额度页无关）。
- `npx vite build`：通过。
- 门禁脚本：`check-docker` / `check-store-selectors` / `check-hooks-order` / `check-key-usage` / `check-cache-hit` / `check-credit-packs` / `check-gateway-url` / `check-npm-platforms` / `check-agent-sources` / `check-pages-base` / `check-prototype-behaviors` / `check-platforms` / `check-primary-buttons` 通过；3 个失败项均在本任务之外：`check-api-contract`（`agent-sessions` 的 `copy_text_to_clipboard` / `open_external` / `reveal_session_path` 未登记）、`check-drawer-registry`（`impact` 为既有 orphan 注册，HEAD 中即无额度相关打开点）、`check-scope-registry` B6（内置版本说明 v2026.12.241350 落后于 package version v2026.12.242302，需 `npm run notes:json`）。
- 退役删除：旧源码 27 个（`UsageStatsTab` / `useUsageStatsData` / `UsageFilterBar` / `UsageKpiGrid` / `UsageTrendCard` / `UsageTrendChart` / `UsageLogTable` / `UsageStatTables` / `UsageOverviewStates` / `UsagePricingDrawer` / `UsageRequestDrawer` / `derive*` 4 个 / `usage-csv` / `usage-log-row` / `request-log-columns` / `RequestLogColumnsMenu` / `remembered-choice` / `usage.css` / `QuotaKpiStrip` / `QuotaCalendarPanel` / `QuotaCycleMeter` / `quota-kpi` / `quota-pace` / `ModelPriceOverridesCard`）与旧测试 17 个；保留 `balance-reconcile` / `format` / `quality-ledger` / `QualityLedgerPanel` / `subscriptions` / `SubscriptionsPanel.fix5/fix6` / `usage-events` / `useUsageRealtime.poll` 及其测试。

### 8.4 待办与收尾（2026-12-25 晚更新：原 3 条待办已全部收口）

- ~~未提交 git~~ → 已用独立 index + plumbing 提交（不 `git add -A`，不碰并行会话在途文件）：① P0+P1 → `eb3cf4de`「feat(usage): 额度页按 3 tab 信息架构重设计并统一账本口径」（64 文件：10 M + 20 A + 34 D）；② P2 + 原型 v16 + 文档 → 见本轮提交（`feat(usage): 额度页 P2 增强（网关流水账本 / 独立账本明细 / 统一刷新令牌）并同步迭代原型 v16`）。两次提交均**未 push**（等并行会话收口后统一推送）。
- ~~正式迭代原型 `iteration-2026-12-v16` 未同步~~ → 已同步：`docs/prototype/iteration-2026-12-v16.html`（3 tab 额度页 + 账本覆盖条 + tab 头 KPI + 网关流水账本 + 独立账本明细），`verify-iteration-2026-12-v16.cjs` **17 项全过**；规格 `docs/specs/PROTOTYPE-V16-2026-12.md`。验稿原型 `quota-page-redesign.html` 保持原样（21 项仍全过）。
- ~~P2 三项另立任务~~ → 已完成（§8.5）。
- **遗留（不阻塞，已记录）**：`src/v4/features/usage/cc/useUsageData.ts` 的 P2-17 改动（`useUsageEventBridge` 改走令牌 + 共享传输）位于并行会话尚未提交的 untracked 目录 `src/v4/features/usage/cc/`，未随本轮提交入库；等该目录整体入库时一并带上（提交说明已注明）。
- **遗留（验证范围）**：本轮 P2 只重跑相关子集（10 个测试文件 108 用例 + `tsc --noEmit` + `vite build`），未再跑全量 219 文件；合并 / 推送前由合并方统一跑一次全量 `vitest run` 与 `check:*` 门禁。
- **遗留（v16 基线依赖）**：`build-iteration-2026-12-v16.cjs` 读取的 `iteration-2026-12-v15.html`（及其 v14 / v15 层文件）目前为并行会话的 untracked 产物；v16 提交包含生成好的 `iteration-2026-12-v16.html`，可独立打开与验收。

### 8.5 P2 增强落地记录（2026-12-25，同日续做）

| 方案条目 | 落地位置 |
|:--|:--|
| P2-15 网关流水并入用量账本（Q4：分列只读，不并入会话用量成本） | **`gateway-ledger.ts`**：`GATEWAY_LEDGER_WINDOW_DAYS = 14`；`gatewayLedgerSources(agentId)`（all → workbuddy / trae / qoder；workbuddy / trae / qoder → 各自；其余 []）、`sumGatewayDimDay`（取第一个非空的 models → accounts → endpoints → keys 求和）、`mergeGatewayDimList`（按日相加、date 取最大、retentionDays 取最大、truncated / partial 取或）、`shiftDayKey` / `gatewayWindowKeys(endKey, 14)`、`summarizeGatewayLedger`（只计窗口内落库日，给 recordedDays / totals / lastRecordedKey / truncatedDays / partialDays / retentionDays）、`barPercent`（>0 最小 2）、`loadGatewayDims` / `loadGatewayLedger`（WorkBuddy 国内 + 海外两区合并，两区全失败才抛「网关流水账本读取失败」；Trae `getTraeGatewayUsageDim("all")`；Qoder `getQoderGatewayUsageDim()`）、`formatGatewayCredit`（整数千分位、非整数最多 3 位小数）。**`QuotaGatewayLedger.tsx`**：每平台一张 `quota-gateway-ledger-source[data-platform]` 卡 —— 头「网关流水账本 · {name}」+ 徽标 `quota-gateway-ledger-badge`「只读 · 不进会话用量账本」；loading / error / empty（`quota-gateway-ledger-loading|error|empty`）三态；有数据时 4 KPI `quota-gateway-ledger-kpis`（`gateway-requests` 含「覆盖 N/14 天」/ `gateway-tokens` 输入输出 / `gateway-credit` 不折 USD / `gateway-failed` 成功率）+ `.qgw-days` 内 `.qgw-day[data-day]` 逐日落库日（被裁日标 ≥ 下界）+ 脚注 `quota-gateway-ledger-foot`「最近落库 · 账本保留 N 天 · 缺日 = 未记录，不是 0 · N 天日志被裁（≥ 为下界）」。**`QuotaUsageTab.tsx`**：credit / gateway 分支在原说明卡下直接渲染 `<QuotaGatewayLedger agentId={agent.id} />`；`kind === "all"` 分支在 `QuotaPeriodCard` 后加折叠 `quota-gateway-ledger-fold`（按钮 `quota-gateway-ledger-toggle`「查看 / 收起网关流水账本」，默认不请求、展开才挂 `<QuotaGatewayLedger agentId="all" />` 三平台 3 卡） |
| P2-16 独立账本余额趋势 / 请求明细 | **`independent-ledger.ts`**：`INDEPENDENT_PROVIDERS`（doubao / loomy / raccoon）/ `independentProviderOf`、`BALANCE_TREND_MAX_POINTS = 30`、`buildBalanceTrend(samples, maxPoints)`（按 sampledAt 升序、同时间戳合并、按账号取最近已知余额累加、超长截尾）、`trendDelta`、`sparklinePolyline`、`formatBalanceNumber`、`INDEPENDENT_REQUEST_LIMIT = 8`、`requestTokens`（totalTokens 优先，否则 input + output，都没有 → null）、`summarizeIndependentRequests`（按 completedAt 倒序、total 计全部、failed = status ≥ 400、totalTokens 求和、ok = 200–399、空 model →「（未知模型）」）、`loadIndependentRequests`（`getExternalGatewayUsage(provider)`）。**`IndependentLedgerDetails.tsx`**：`quota-independent-trend` 余额趋势卡（≥2 点画 `<svg class="qext-spark" data-role="quota-independent-spark">` 折线 + `quota-independent-trend-meta` 最早 / 最新 + `quota-independent-trend-delta`（`qext-up` / `qext-down`）+ 覆盖账号数；<2 点 → `quota-independent-trend-empty`「余额采样不足（N/2）…」）+ `quota-independent-requests` 最近请求卡（头「共 N 条 · 失败 M」；loading / error / empty 三态；表 `quota-independent-requests-table` 列 时间 / 模型 / 状态 chip（ok · bad）/ Token（null → —）；行 `quota-independent-request-row`）。**`QuotaLedgerTab.tsx`**：`IndependentLedgerCard` 单账本分支在 note 后挂 `<IndependentLedgerDetails agentId={agent.id} unit=… />`（all 的 3 平台汇总卡不带明细）。**`useQuotaPageData.ts`**：`extBalances` 读取余额时为各 provider 调 `recordExternalBalanceSamples(provider, …)` 落本地采样（每次刷新余额多一个趋势点） |
| P2-17 统一刷新令牌 + 节流 | **`usage-refresh-token.ts`**：`USAGE_REFRESH_THROTTLE_MS = 1000`；模块级 `token` / `lastEmitAt` / `trailingTimer` / `listeners`；`getUsageRefreshToken()` / `subscribeUsageRefreshToken(listener)` / `notifyUsageRefresh(now)`（首沿立即生效；窗口内合并成尾沿一次；已排期则丢弃）/ `retainUsageLogTransport()`（refcount 管理全页唯一一条 `subscribeUsageLogRecorded` 通道，全卸载才释放、释放函数幂等）/ `resetUsageRefreshTokenForTests()`。**`useUsageRealtime.ts`**：`useUsageLogRecorded` 改 `retainUsageLogTransport()` + `subscribeUsageRefreshToken(cbRef.current)`，保留 30s `USAGE_REALTIME_POLL_MS` 轮询与 `visibilitychange` 兜底。**`cc/useUsageData.ts`**：`useUsageEventBridge` 同改（不再各自直接 `subscribeUsageLogRecorded`；该文件位于并行会话 untracked 的 `cc/` 目录，未随本轮提交，见 §8.4） |
| 样式 | `quota-redesign.css` 追加 `.qgw*`（网关流水账本）与 `.qext*`（独立账本明细）两段（`#v4-app` 前缀） |
| 测试 | 新增 `__tests__/usage-refresh-token.test.tsx`（5 用例：多订阅方只开一条通道 / 全卸载才释放、paused 不占通道、一次事件各订阅方各触发一次、窗口内 5 条合并为首沿 + 尾沿两次、20 条风暴 ≤ 2 次、无订阅方 notify 不报错）、`__tests__/gateway-ledger.test.ts`（11 用例）、`__tests__/independent-ledger.test.ts`（11 用例）；`QuotaPage.redesign.test.tsx` 增 4 个网关 / 外部 API mock + `localStorage.clear()` + 「P2 增强」describe 6 用例（WorkBuddy cn+global 合并 6 请求 / 1700 Token / 覆盖 2/14 天只 2 行；Trae `getTraeGatewayUsageDim("all")` + 空态；all 折叠默认不请求、展开 3 平台 3 卡；豆包采样落盘 + 1 点不画折线 + 请求倒序 / 300 / 50 / 失败 1；豆包 3 采样点 最早 12 最新 8 → -4 / -33.3%；all 汇总卡不带明细）。合计 10 个相关测试文件 108 用例全过 |
| 验证（2026-12-25） | `npx vitest run` 10 文件 → **10 passed / 108 tests passed**；`npx tsc --noEmit` → **0 error**；`npx vite build` → ✓ built in 14.87s（仅 chunk > 500KB 警告） |
| 正式迭代原型 v16 | `docs/prototype/iteration-2026-12-v16.html`（**15,939 行 / 1,287 KB**，自包含；= v15 冻结基线 + 6 处版本锚点迁移 + 4 处 `quotaTab` 值锚点迁移（初始 `calendar → quota`、旧动作 `overview → usage` ×2、v9 守卫 ×2、v14 用量守卫 ×1）+ `<style id="v16-style">` + `<script id="v16-layer">`）：3 tab（额度 / 用量 / 成本，默认额度）+ 账本覆盖条（5 chip + 点开看数据源 / 覆盖 / 口径 / 单位 + 未命中去向）+ tab 头 KPI（账本小签 + 单位 + 截至）+ 额度 tab 四类分支（全部 / WB 积分 / 网关账号池 / 独立账本 / 接入型空态 / 无映射空态）+ 用量 tab（全部：v9 总览 + 账期与成本预估卡 + 底部折叠网关流水账本；网关平台：说明卡 + 内嵌网关流水账本；独立账本：提示回额度；无映射：空态）+ 成本 tab（3 KPI + 订阅台账 + 唯一定价入口 → v12 定价抽屉 + 汇率卡，不随 Agent 变）；`build-iteration-2026-12-v16.cjs` **幂等**（两次构建 SHA-256 一致 `B317EEAE…C536`）；`verify-iteration-2026-12-v16.cjs` **17 项全过**（V16-A…J：版本 / 3 tab 骨架 / 覆盖条随 Agent / KPI / 额度 tab 各分支 / 用量 tab 各分支 / 网关流水账本 / 独立账本明细 / 成本 tab 与定价抽屉 / tab 值归一 / v15 旧层回归 smoke / 20 Agent 口径模型）；另以无头 Chrome 截 6 个状态（全部额度 / 全部用量 / WorkBuddy 用量 / 豆包 / 成本 / Trae）走查，修 2 处：KPI 值 / 单位被基础层 `.kpi span{display:block}` 竖排 → 显式 inline + nowrap；独立账本趋势货币符号前置、卡头端口去重。规格见 `docs/specs/PROTOTYPE-V16-2026-12.md` |
