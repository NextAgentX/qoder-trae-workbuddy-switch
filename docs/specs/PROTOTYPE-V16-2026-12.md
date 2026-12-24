# 迭代原型 v16（2026-12）：额度页 3 tab 信息架构（额度 / 用量 / 成本 · 账本覆盖条 · tab 头 KPI · 网关流水账本 · 独立账本明细）

> 状态：现行（2026-12-25）
>
> 关联：`docs/prototype/iteration-2026-12-v16.html`（原型，单文件自包含）· `docs/prototype/verify-iteration-2026-12-v16.cjs`（JSDOM 行为校验 **17 项**）· `docs/prototype/build-iteration-2026-12-v16.cjs`（幂等 build）· `docs/prototype/v16-style.css` / `docs/prototype/v16-layer.js`（v16 层源文件）· 基线 [`iteration-2026-12-v15.html`](../prototype/iteration-2026-12-v15.html)（冻结，含 v13 + v14 + v15 全部层）· [`PROTOTYPE-V15-2026-12.md`](PROTOTYPE-V15-2026-12.md) · 方案 [`QUOTA-PAGE-REDESIGN-2026-12.md`](QUOTA-PAGE-REDESIGN-2026-12.md)（§3 目标 IA、§4 口径契约、§6 分期、§8 实施记录）· 验稿原型 [`quota-page-redesign.html`](../prototype/quota-page-redesign.html)（21 项）。

## 1. 用户要求与解读

额度页重设计（3 tab + 账本覆盖条 + tab 头 KPI + 五本账不相加）已在正式代码落地（P0 + P1 + P2，见 `QUOTA-PAGE-REDESIGN-2026-12.md` §8），但**正式迭代主原型仍停在 v15 的旧 4 tab 额度页（日历 / 用量 / 质量 / 订阅）**。本轮把主原型 `iteration-2026-12-v16.html` 的额度页同步为已落地的 3 tab 结构，使原型与 `src/v4` 发货实现同构、可被 JSDOM 断言、可被后续迭代继续叠层：

- **3 个页签**：额度（还剩多少 / 何时到期 / 先用谁）· 用量（用在哪 / 多少钱）· 成本（订阅多少钱 / 单价对不对）；**默认落在「额度」**；旧 tab 值归一：`calendar→quota`、`overview/quality→usage`、`subs→cost`。
- **账本覆盖条**：5 本账（WB 积分 / 统一 Token / 会话用量 / 网关流水 / 独立账本）各一个 chip，**只列当前 Agent 命中的**；点 chip 展开数据源 / 覆盖 / 口径 / 单位；0 命中给去向提示（`quota-ledger-none`），不拿别本账凑数。
- **tab 头 KPI**：每张卡带账本小签（`qkpi-ledger[data-ledger]`）+ 单位 + 截至时间；**页级 KPI 条（`quota-kpi-strip`）退役**，成本 tab 单独一套 `data-scope="cost"`。
- **额度 tab 按 Agent 类型分支**：全部 / WorkBuddy（WB 积分账本：4 KPI + 14 天柱图 + 今日处方 + 到期日历 + 余额对账折叠 + 全部时独立账本汇总）· Trae / Qoder（账号池 4 KPI + 账号余额表 + 处方 + 日历，**无 WB 积分图**）· 独立账本（豆包 / Loomy / 小浣熊：单账本卡 + 余额趋势 + 最近请求）· 接入型（Claude Code 等：空态 → 去用量）· 无 appType（Kimi 等：空态 → 网关请求日志）。
- **用量 tab**：全部 / 接入型 = 既有 `v10UsageOverview`（v9 用量总览原样保留）+ **账期与成本预估卡**（线性外推、不是预算、无「预计耗尽」）+ 「全部」底部折叠的**网关流水账本**（3 平台 3 卡；默认不渲染）；网关型（WorkBuddy / Trae / Qoder）= 说明卡 + **近 14 天网关流水账本**（只读、缺日 = 未记录不是 0）；独立账本型 = 提示 + 去额度看独立账本余额；无 appType = 空态 + 去网关请求日志。
- **成本 tab**：不随顶部 Agent 筛选变化；3 KPI（月订阅支出 / 本月会话成本 / 最近续费）+ 订阅台账 4 行 + **模型定价唯一入口**（复用既有 `v9-open-pricing` → v12 定价抽屉）+ 汇率与基准币卡。
- **P2 同构**：独立账本余额趋势（spark 折线 + 最早 / 最新 / 变化百分比）+ 最近请求表（时间 / 模型 / 协议 / 状态 / Token）；网关流水账本 4 KPI（请求数含覆盖 N/14 天、Token、上游积分不折 USD、失败含成功率）+ 逐日落库日 + 被裁日 ≥ 下界。

实现约束：沿用 v14 / v15 幂等构建器模式（读冻结基线 v15 → 版本锚点替换 + **4 处 `quotaTab` 值锚点迁移** → 在 `</body>` 前追加 `<style id="v16-style">` + `<script id="v16-layer">` → 写 v16）；v16 layer 只重写 `VIEWS.quota`、包装 `handleAction`（返回 `true` 时短路）并在末尾 `render()`，**不改 v14 / v15 已有层代码**；不改 `docs/prototype/demo-app.js`、`docs/prototype/buddy-switch-prototype.html`（`check-scope-registry` 直接读取）与 `src/**`。

## 2. v15 → v16 变更清单

| 文件 | 变化 |
|:--|:--|
| `docs/prototype/v16-layer.js` | v16 层（IIFE，约 43.7 KB）：状态 `state.v16 = { ledgerDetail, reconcileOpen, periodOpen, gatewayFoldOpen, rxExpanded }`；账本模型 `V16_LEDGERS` / `V16_LEDGER_ORDER`（与 `quota-ledger.ts` 逐字对齐）；`v16Kind(agent)`（all / credit / gateway / independent / session / session-unmapped）、`v16LedgersFor(agent)`、`v16CoverageNote` / `v16UnmappedNote` / `v16GatewayUsageNotice`、`v16NormalizeTab`；视图：`v16CoverageBar` / `v16TabKpis` / `v16CreditKpis` / `v16AccountKpis` / `v16CreditChartCard` / `v16IndependentSummary` / `v16RxCard` / `v16CalendarCard` / `v16ReconcileFold` / `v16GatewayAccountsCard` / `v16IndependentCard` / `v16QuotaTab` / `v16PeriodCard` / `v16GatewayPanel` / `v16GatewayFold` / `v16UsageTab` / `v16CostTab` / `v16ViewQuota`；动作 `v16HandleAction`（`quota-tab` 归一、`v16-ledger-chip`、`v16-reconcile-toggle`、`v16-rx-toggle`、`v16-period-toggle`、`v16-gateway-toggle`、`v16-go-usage`、`v16-view-all-usage`、`v16-goto-gateway-logs`、`v16-sub-add`）；安装：`VIEWS.quota = v16ViewQuota`、`handleAction` 包装、`window.__v16 = { version, normalizeTab, kind, ledgersFor, ledgerMeta, state(), reset(), goTab(tab), pickAgent(id) }`、末尾 `render()` |
| `docs/prototype/v16-style.css` | v16 样式（11.9 KB）：`.qcov*`（覆盖条 / chip / 详情）、`.qkpi-*`（tab 头 KPI：小签 / 单位 / 截至；显式 `display:inline` 覆盖基础层 `.kpi span{display:block}`，值 + 单位不折行）、`.q16-*`（2 列布局 / 柱图 / 处方 / 日历 / 指标块 / 对账 kv / 独立汇总行 / 账期设置 / 订阅行）、`.qext-*`（独立账本明细）、`.qgw-*`（网关流水账本）；根不是 `#v4-app`，用 `#view` / 裸类名 |
| `docs/prototype/build-iteration-2026-12-v16.cjs` | 幂等 build：读冻结 `iteration-2026-12-v15.html` → 6 处版本锚点（`<title>`、`body[data-prototype-version]`、设置页 `v2026.12.25 · v16`、侧栏 `v16 原型`、侧栏 ver-row `v16 · 额度页 3 tab`、命令面板 设计说明 `<small>v16</small>`）→ 4 处 `quotaTab` 值锚点迁移 → 函数替换器追加 v16 style/layer → 写 `iteration-2026-12-v16.html`；每个锚点校验出现次数（1 / 2 / 2 / 1） |
| `docs/prototype/iteration-2026-12-v16.html` | 产物：**15,939 行 / 1,287 KB**，单文件自包含、无外链；两次构建 SHA-256 一致 `B317EEAEEEBCD861D17ED6DEE2A3C5CD6016BDDAE76EACB62A03E61E8BCDC536` |
| `docs/prototype/verify-iteration-2026-12-v16.cjs` | v16 验收（**17 项**，只验 v16 delta + v15 回归 smoke；v15 的 109 项以 v15 HTML 为基线，测的是被有意替换的 4 tab 旧 DOM，不复制） |
| `docs/specs/PROTOTYPE-V16-2026-12.md` | 本文件 |
| `docs/README.md` | 仅追加本人 hunk（任务表 v16 行、`specs/` 表 v16 行、`prototype/` 表 v16 html 行、`verify-*.cjs` 说明格追加 v16），从 HEAD 取基线重建，不含并行会话未提交内容 |

### 2.1 build 的锚点迁移（不改旧层业务逻辑）

| 锚点 | v15 | v16 | 次数 | 对应发货实现 |
|:--|:--|:--|:--|:--|
| `state.quotaTab` 初始值 | `"calendar"` | `"quota"` | 1 | `store.ts` 默认 `"quota"`（Q6） |
| 旧动作写入 | `state.quotaTab = "overview"` | `state.quotaTab = "usage"` | 2 | `v10-agent-usage` / `ext-usage-jump` |
| v9 范围菜单关闭守卫 | `state.quotaTab === "overview"` | 同时接受 `"overview" \|\| "usage"` | 2 | 旧层只在用量 tab 生效的守卫继续有效 |
| v14 用量请求日志筛选汇总守卫 | `state.quotaTab !== "overview"` 即 return | 同时接受 `"usage"` | 1 | `v14EnhanceUsage` 的汇总仍能挂到用量 tab |

> 说明：v16 渲染出的 3 个 tab 的 `data-act` 仍是 `quota-tab|quota` / `quota-tab|usage` / `quota-tab|cost`；旧值（`overview` / `quality` / `subs` / `calendar`）只可能以「旧动作参数」形式进入 `handleAction`，由 `v16HandleAction` 的 `v16NormalizeTab` 归一（V16-H 覆盖）。

## 3. v16 验收（17 项：`verify-iteration-2026-12-v16.cjs`）

| # | 覆盖 | 关键断言 |
|:--|:--|:--|
| V16-A | 版本与自包含 | 零 jsdom 异常 · `data-prototype-version=v16` · title / 侧栏 / 设置页 / 设计说明版本行 · `v16-style` / `v16-layer` / `__v16` · v12–v15 旧句柄仍在 · `__v10.agentIds.length === 20` · 默认页仍为概览 |
| V16-B | 3 tab 骨架 | 3 个 tab 文案 `额度\|用量\|成本`；默认 `quota`、`aria-selected`、`data-tab=quota`；**无 `quota-kpi-strip`**；覆盖条 5 chip 全亮 + 「命中 5 / 5 本」+ 口径文案 + 「数据截至 14:32」；点 credit chip 展开 `quota-ledger-detail[data-ledger=credit]`（数据源 / 覆盖 / 口径 / 单位 + `aria-expanded`）→ 点 gateway 切换 → 再点收起 → session 可开 |
| V16-C | 覆盖条随 Agent | Trae → `token,gateway` + 口径「网关流量记在网关流水账本，不进入会话用量账本」+ 「命中 2 / 5 本」；Qoder → `gateway`；豆包 → `independent`；WorkBuddy → `credit,token,gateway` + 「分属三本账，不相加」；Claude Code → `session` + 「只统计本机会话日志（USD）」；Kimi → 0 命中 + `quota-ledger-none`（含 Kimi / 暂未接入 / 网关请求日志）+ 「命中 0 / 5 本」 |
| V16-D | tab 头 KPI | 全部 → 4 卡全带「WB 积分」小签：可用积分 2,480 积分 · 截至 14:32 / 本周期已用 1,250 / 临期积分 920（qa-bot 800 + trae-trial 120，2 个账号）/ 下次到期 12-28；Trae、Qoder → 4 卡全带「账号池」小签（账号数 / 可用账号 / 临期积分 / 下次到期）；豆包 → 无 tab 头 KPI 条 |
| V16-E | 额度 tab · 全部 | `data-kind=all`；WB 积分账本卡 14 天柱（2 天 `.missing` 未记录不补零）+ 「缺日 = 未记录」+ 本地观察 / 官方用量分列（1,250 vs 1,190）；今日处方默认 2 条 + 「展开全部」→ >2 条 + 「收起」；到期日历 7 格（800 积分到期 / 续费日 / 月额度重置）；余额对账折叠默认无 body → 展开见 上游 2,480 / 本地 1,250 / 官方 1,190 / 偏差 +60（4.8%）→ 收起；独立账本汇总 `independent-ledger-card[data-agent=all]` 3 行（豆包 / Loomy / 小浣熊，只读汇总，不带明细） |
| V16-E2 | 额度 tab · WorkBuddy | `data-kind=credit`；4 卡 2,480；柱图 / 处方 / 日历 / 对账齐；无独立账本汇总卡 |
| V16-E3 | 额度 tab · Trae（账号池） | `data-kind=gateway`；账号余额表表头 账号\|平台\|可用余额\|临期积分\|到期日\|状态 + 3 行；无 `quota-credit-ledger`；提示「没有 WB 积分账本」；「不进 WB 积分账本 / 不折算 USD」；处方 + 日历；无对账折叠 |
| V16-E4 | 额度 tab · 豆包（独立账本） | `data-kind=independent`；单账本卡（端口 127.0.0.1:57896 / 可用余额 / 只读汇总）；`quota-independent-details[data-provider=doubao]`；spark 折线（≥2 点）+ 最早 / 最新 + 变化 `-2.20（-2.5%）`；不出采样不足空态；最近请求表表头 时间\|模型\|协议\|状态\|Token + `min(样例 N, 5)` 行 + 行内状态 chip + 「共 4 条 · 失败 1」 |
| V16-E5 | 额度 tab · 接入型 / 无映射 | Claude Code → `quota-client-agent-empty`（提「会话用量账本（USD）」）→ 点「查看 Claude Code 的用量」→ `quotaTab=usage` 且 `agent` 仍 claude，落 `quota-usage-tab` + `v9-usage`；Kimi → `quota-ledger-empty`（「不是 0，是未接入」）→ 点「去网关请求日志」→ `dest=gateway` 且 `gwSub=logs`，离开额度页 |
| V16-F | 用量 tab · 全部 | 点「用量」tab → `data-tab=usage`、`quota-usage-tab[data-kind=all]`、内嵌 `v9-usage`、无 tab 头 KPI 条；`quota-period-card`：账期 12-01 → 12-31 共 31 天 / 本期已用 $48.60 / 本月预估成本 $60.26 USD（48.60 ÷ 25 × 31）/ 「不是预算：不画进度条、不做节奏判断」/ 无「预计耗尽」/ 锚点来源：自然月；账期设置默认收起（无 `quota-forecast-cycle-select`）→ 展开见起始日 + 跟随订阅两下拉 + 锚点说明 → 再点收起 |
| V16-F2 | 用量 tab · 全部底部网关流水账本折叠 | 折叠卡 `quota-gateway-ledger-fold`（说明三平台 + 与会话用量账本不相加）；默认无 `quota-gateway-ledger`；展开 → 3 卡 `workbuddy / trae / qoder`：WorkBuddy 头 + 「只读 · 不进会话用量账本」徽标 + 6 个落库日（12-17/18/20/22/24/25，缺日不补 0）+ 4 KPI（请求 48 · 覆盖 6/14 天 / 网关 Token 21.6K 输入输出 / 上游积分 31 不折 USD / 失败 2 · 成功率 95.8%）+ 脚注（最近落库 2026-12-25 · 保留 30 天 · 缺日 = 未记录，不是 0 · 1 天日志被裁（≥ 为下界））+ 12-22 标 ≥；Trae 4 个落库日 + 请求 21 · 覆盖 4/14 天；Qoder `quota-gateway-ledger-empty` 空态无 KPI；再点折叠收起 |
| V16-F3 | 用量 tab · WorkBuddy | `quota-usage-gateway-notice` + `quota-gateway-notice-text`（网关平台 / 记在网关流水账本 / 不进入会话用量账本）；无 `v9-usage` / `quota-usage-tab`；含「网关 › 请求日志」入口 → 点击跳 `dest=gateway, gwSub=logs`；内嵌 `quota-gateway-ledger[data-agent=workbuddy]` 6 落库日；点「查看全部 Agent 的会话用量」→ `agent=all` 且留在 usage tab，出 `v9-usage` |
| V16-F4 | 用量 tab · Trae / 豆包 / Kimi | Trae → 内嵌 `quota-gateway-ledger[data-agent=trae]` 4 落库日；豆包 → `quota-usage-independent`（独立账本提示）→ 点「去额度看独立账本余额」→ `quotaTab=quota` 且 `agent=doubao` 落 `data-kind=independent`；Kimi → `quota-usage-unmapped` + 网关请求日志入口，无 `v9-usage` |
| V16-G | 成本 tab | 先选 Trae 再进成本 tab：`quota-tab-body[data-tab=cost]`；`quota-cost-scope-note`「不随顶部 Agent 筛选变化」；3 KPI（订阅台账 · 月订阅支出 ¥274.00 · 4 个订阅 / 会话用量 · 本月会话成本 $48.60 USD · 不含网关与积分 / 最近续费 3 天后 · WorkBuddy）+ 换 Agent 后 KPI 不变；`quota-subs-list` 4 行 `quota-sub-row`（WorkBuddy ¥39 / Trae ¥30 / Qoder ¥61 / Claude ¥144（$20）+ 利用率 + 续费 + ROI 口径说明）；`quota-pricing-entry` 内**有且仅有 1 个按钮** `quota-open-pricing`「编辑模型定价」→ 打开 `.drawer`（模型定价，v12 定价编辑器 `v9-price-list` / `v12-pricing-save`）→ 点 `close-drawer` 关闭、仍在成本 tab；`quota-fx-card`（CNY / 1 USD = 7.20 CNY） |
| V16-H | tab 值归一 | `__v16.goTab`：calendar→quota、overview→usage、quality→usage、subs→cost、未知→quota；旧动作 `handleAction('quota-tab', 'overview' \| 'quality' \| 'subs' \| 'calendar')` 归一后落对应 3 tab；DOM 中 3 个 tab 的 `data-act` 为 `quota-tab|quota\|usage\|cost` |
| V16-I | v15 旧层回归 smoke | `__v15.poolState("loading")` → 可读 / `__v15.reset()` 可用；导航 overview / accounts / sessions / gateway / routing / config / automation / plugins / trust / settings 10 页均渲染标题且不出现 `quota-tabs`；回额度恢复 3 tab + 默认 `quota` |
| V16-J | 20 Agent 口径模型 | `__v16.kind` / `ledgersFor` 与 `quota-ledger.ts` 对齐：all = 5 本账；workbuddy = credit + credit/token/gateway；trae = gateway + token/gateway；qoder = gateway + gateway；doubao/loomy/raccoon = independent；claude/codex/opencode/gemini = session；其余 10 个（dsh/kimi/zcode/codebuddy/copilot/pi/grokbuild/mcode/agy/omp）= session-unmapped / []；`ledgerMeta` 5 本账 |

**运行**：`node docs/prototype/build-iteration-2026-12-v16.cjs && node docs/prototype/verify-iteration-2026-12-v16.cjs` → 17/17 通过（退出码 0）。

## 4. 视觉走查（无头 Chrome 截图，2026-12-25）

以无头 Chrome（1440×2200，`--virtual-time-budget=4000`）对 6 个状态截图走查：全部 · 额度 / 全部 · 用量 / WorkBuddy · 用量 / 豆包 · 额度 / 成本 / Trae · 额度。发现并修正 2 处：

1. **tab 头 KPI 值 / 单位竖排**：基础层 `.kpi span{display:block}` 命中了 `b` 内的 `.qkpi-value` / `.qkpi-unit`，导致「2,480」与「积分」上下两行；`v16-style.css` 显式 `.kpi b .qkpi-value, .kpi b .qkpi-unit{display:inline; white-space:nowrap}`（并 `.kpi small .qkpi-asof{display:inline}`），改为「2,480 积分」一行。
2. **独立账本卡头 & 趋势文案**：卡头端口出现两遍（sub 文本 + chip）→ sub 改「独立账本 · 2API 只读账号 · 接口返回的实时余额」，端口只留 chip；趋势「最早 88.60 ¥」→ 货币符号前置「¥88.60」。

其余走查结论：覆盖条、3 tab、柱图（含 2 天未记录空柱）、今日处方（2 条 + 展开全部 10 条）、到期日历 7 格、余额对账折叠、独立账本汇总 3 行、WorkBuddy 用量（说明卡 + 网关流水账本 4 KPI + 6 日条 + 脚注）、全部用量（v9 总览 + 账期与成本预估卡 + 折叠卡）、成本（3 KPI + 4 行订阅 + 定价入口 + 汇率卡）布局正常。

## 5. 已知边界 / 遗留

- **v15 的 109 项验收以 v15 HTML 为基线**：v16 替换了额度页 4 tab 旧 DOM，v15 verify 不再适用于 v16（v15 html 本身未被改动，`verify-iteration-2026-12-v15.cjs` 仍可对 v15 跑）。v16 只验 delta + 10 页 smoke；`__v15` 句柄的池三态在 V16-I 做了最小回归。
- **原型数据为演示样例**：额度 tab 的 KPI（2,480 / 1,250 / 920）与柱图 / 网关账本 / 订阅台账是固定在 `v16-layer.js` 顶部的样例常量（与验稿原型 `quota-redesign.js` 口径一致），不代表真实运行数据；其中「临期积分 920」由样例账号（qa-bot 800 + trae-trial 120）计算得出，验稿原型的 880 为另一组样例。
- **依赖并行会话产物**：`build-iteration-2026-12-v16.cjs` 读取 `iteration-2026-12-v15.html`（及 v14 / v15 层文件），这些文件当前是并行会话的 untracked 产物；已提交的 `iteration-2026-12-v16.html` 是生成好的自包含单文件，可独立打开与验收。
- **在线发布**：本轮只更新仓库内 `docs/prototype/iteration-2026-12-v16.html`，未重新发布在线验稿原型（`quota-page-redesign.html` 的在线地址仍对应 P0+P1 验稿）。