# GUI 与原型持续优化（2026-12-25 起）

> 状态：现行 · 持续迭代（每轮追加） · 2026-12-25 起
> 范围：`src/v4` 真实前端 GUI + `docs/prototype/gui-prototype-2026-12.html`（真实前端单文件构建，见 [`PROTOTYPE-GUI-1TO1-2026-12.md`](PROTOTYPE-GUI-1TO1-2026-12.md)）
> 原则：原型 = 当前 GUI 的 demo 构建（同一份源码），所以**每一轮优化都改在 `src/v4` 源头**，再重建单文件原型、重新比对、覆盖发布 —— 不做「只改原型、不改 GUI」的手写层。

## 1. 每轮固定四步

1. **巡检**：Playwright 在 3 视口（1440×1000 / 1280×900 / 1024×800）× 13 路由上自动检查：文档级横向溢出、被裁剪文本（`scrollWidth > clientWidth`）、可点热区 `< 24px`、无名称按钮、重复 `id`、未标注表单控件；再逐页看 1440 整页截图 + 文案 / 口径一致性人工走查。
2. **修 GUI**：只改本轮确定要做、且能通过单测 / tsc 的项；共享工作树里并行会话未提交的文件尽量不混改（见 §4）。
3. **重建与回验**：`node docs/prototype/build-gui-prototype-2026-12.cjs` → dev server（`127.0.0.1:1420`，`VITE_DEMO_MODE=1`）vs 单文件原型：13 路由 `#view` 文本逐字相等 + 13 张 1440×1000 截图逐像素比 + 14 项交互走查 + 巡检无新增命中。
4. **记录与交付**：本轮记录追加到本文件，提交只含本人文件（独立 index，见 AGENTS.md「并行提交」），覆盖发布到同一个 doubao 应用（`app_17mnpcupkhb`）。

## 2. 第 R1 轮（2026-12-25）

### 2.1 已落地 3 项

| 编号 | 问题 | 修法 | 文件 |
|:--|:--|:--|:--|
| R1-1 | 额度 › 额度 tab「今日处方」与「额度日历 · 未来 7 天」出现**同名条目**（`qa-bot` ×2、`jackey` ×2）—— `qa-bot（wb-cn）` 与 `qa-bot（wb-global）` 同名不同 scope，只显示 `name.split("@")[0]` 时看起来像重复渲染；`PlatformChip` 对两 scope 都是同一个 WorkBuddy logo，辨不出差异 | 新增 `account-labels.ts`：`duplicatedBaseNames()` 统计同一列表内重名的基础名，`displayNameWithScope()` 只在**重名时**补「（国内版 / 国际版）」，不重名保持原名（与账号页分组标题的「国内版 / 国际版」措辞一致）；今日处方（临期 / 正常 / 冷却三类行）、额度日历事件（`CalendarDayView.events` 增 `scope?`）逐日判定重名 | `src/v4/features/usage/account-labels.ts`（新）、`QuotaLedgerTab.tsx`、`useQuotaPageData.ts` |
| R1-2 | 概览 › 行动收件箱三处同样只显示基础名：「临期积分」 desc（`jackey …；qa-bot …；jackey …`）、「账号健康」标题（`spare-global、spare-global 需要处理`）、「今日签到」 desc（`未签到账号：qa-bot、design-lab、qa-bot、design-lab 等`） | 同一套 `duplicatedBaseNames` / `displayNameWithScope` 接到三处 desc / 标题；`data-*` 与原有落位不变 | `src/v4/pages/OverviewPage.tsx`（独立 index 只提交「HEAD + 本人 hunk」blob，不带并行会话改动） |
| R1-3 | 「近 14 天积分消耗」柱图 X 轴：旧逻辑「每 `ceil(n/5)` 根标一根 + 末根补标」在 n=14 时最后两天标签挨在一起（`12-24` / `12-25`） | 改为 `creditBarLabelIndexes(n)`：**固定含最后一天**、从最后一天往前往等间距取（n=14 → 1/4/7/10/13 → `12-13 · 12-16 · 12-19 · 12-22 · 12-25`），标签数 ≤ 6 | `src/v4/features/usage/QuotaPageParts.tsx` |

**单测**：新增 `src/v4/features/usage/__tests__/account-labels.test.ts`（5 项：重名短标 / 不重名保持原名 / 区域短标 / 柱图标签序号 n=14 与边界 0/1/5/7/30）。

### 2.2 验证结果

| 检查 | 结果 |
|:--|:--|
| `npx vitest run src/v4/features/usage/__tests__ src/v4/pages/__tests__/QuotaPage.redesign.test.tsx` | 17 文件 / 172 测试全过（含新增 5 项） |
| `src/v4/__tests__/V4Companion.real-mode.test.tsx` | 2 项通过 |
| `npx tsc --noEmit` | 0 错误 |
| 重建原型 | `docs/prototype/gui-prototype-2026-12.html`：**5,931,337 B / 383 行**，SHA-256 `3D54A057F894A4B5CCB0D5F80DEAF387C6A0994C270F27553A6C2D99D2F8CB33` |
| dev vs 单文件 13 路由 `#view` 文本 | 13/13 逐字相等，零 pageerror / console error（overview 1555 · accounts 3127 · quota 1250 · sessions 646 · gateway 3053 · providers 2805 · agent-binding 699 · routing 887 · config 491 · automation 575 · plugins 2714 · trust 532 · settings 1149） |
| 13 张 1440×1000 截图逐像素比 | 5 张 0 差异（overview / sessions / gateway / providers / agent-binding）；其余 8 张 ≤ 31 px（≤ 0.0022%，最大通道差 7，抗锯齿 / 时序噪声） |
| 交互走查（单文件 `file://`） | 14/14 通过 |
| 自动巡检（3 视口 × 13 路由） | 与 R0 基线一致，无新增命中（见 §3） |
| 发布 | `app_17mnpcupkhb` · release `7723105614834551743` · `status=finished`（覆盖发布，同一应用） |

**实际界面文本（dev GUI 抓取）**：今日处方 `qa-bot（国内版） · 临期积分 120 7 天内到期` / `qa-bot（国际版） · 临期积分 120 7 天内到期`；日历 `qa-bot（国内版） · 120 积分到期`；概览收件箱 `未签到账号：qa-bot（国内版）、design-lab（国内版）、qa-bot（国际版）、design-lab（国际版） 等`；柱图 X 轴 `12-13 · 12-16 · 12-19 · 12-22 · 12-25`。

## 3. 巡检基线（R1 自动巡检命中，尚未修）

3 视口 × 13 路由：**无文档级横向溢出、无重复 id、无未标注表单控件**。命中项如下（均为局部小项）：

| 编号 | 路由 | 视口 | 命中 | 说明 / 疑似原因 | 文件（git 状态） |
|:--|:--|:--|:--|:--|:--|
| A1 | sessions | 1440 / 1280 / 1024 | 7 个 15×15 复选框「选择 …」 | 行选择 checkbox 热区 < 24px（WCAG 2.5.8） | `features/agent-sessions/AgentSessionsTab.tsx`（M） |
| A2 | plugins | 1440 / 1280 / 1024 | 20 个「关闭 XX」34×20 | 卡片开关按钮热区高度 20px | `features/plugins/PluginsAgentTab.tsx`（M） |
| A3 | accounts | 1440 / 1280 / 1024 | 3 个 182×20 按钮（`open-import` / `open-export` / `open-recycle`）高 20px、「无名」为巡检假阳性 | 藏在 `<details class="acct-more">` 下拉菜单里（未展开时 `innerText` 取不到 → 假阳性）；真实问题是菜单项高 20px < 24px | 账号页 CSS（M） |
| A4 | providers | 1440 / 1024 | `pv-sub mono`「`prov_demo_openrouter · 独立端口 :5`」被 ellipsis 截断（sw 223 / cw 190） | 无 `title` 提示，截断后看不到端口 | 供应商卡（M） |
| A5 | overview | 1024 | 表格 `mono`「`wb-cn/deepseek-reasoner`」截断（sw 140 / cw 131） | 1024 窄视口下最近请求表模型列截断，无 `title` | `OverviewPage.tsx`（M） |

## 4. 待办（backlog，按优先级；均需改被并行会话动过的文件，或需口径决策）

| 编号 | 优先级 | 问题 | 位置 / 备注 |
|:--|:--|:--|:--|
| B1 | P0（需口径决策） | **demo 模式同一屏两个「今日请求」数不一致**：概览 tile「今日网关请求 **1,284** · 成功率 98.7%」与运行状态「网关请求（今日）1,284 · 成功率 98.7%」/悬浮窗是 demo 硬编码；而同页「本地网关」收件箱与网关页概览「今日请求 **6** · 成功率 66.7% · 换号 0」由统一聚合日志（6 条）实时算出。真实模式两者同源（`todayStats`），仅 demo 夹具分叉；`V4Companion.real-mode.test.tsx` 断言 demo 显示 1,284，改口径要同步改测试与 v17 时代的验收文案 | `src/v4/pages/OverviewPage.tsx:320/447`、`src/v4/V4Companion.tsx:21`、`src/v4/features/gateway/GatewayOverviewSection.tsx:65-80`；两条路：① demo 也走 `todayStats`（统一为 6 条 / 66.7%，改测试）② 保留夹具但标注「示例数据」 |
| B2 | P1 | 网关 › 概览左卡「网关服务状态」被右列 3 张卡（供给侧 / 快速接入 / 协议入口）拉高，卡片下半约 370px 空白 | `features/gateway/GatewayOverviewSection.tsx` + `gateway.css`（均 M）；建议左列 `align-self: start` 或把「上游 TLS」并入左列平衡两列高度 |
| B3 | P1 | demo 版本文案残留 v15 / 旧日期：品牌副标题「功能逻辑与交互原型 · v15」（`V4App.tsx:238`）、侧栏版本行右侧「v15 · 交互深化」（`V4App.tsx:307`）、设置页「v2026.12.22 · v15 交互深化」（`SettingsPage.tsx:98`）、侧栏版本号 `v2026.10.16` 来自 demo 夹具（`src/lib/demo/gateway-store.ts:21`）而 `package.json.version = 2026.12.242302` | `V4App.tsx`（M）、`SettingsPage.tsx`（M）、`src/lib/demo/gateway-store.ts`（clean）；建议统一读同一版本来源（或至少改掉 v15 / 10.16 这类过期字样） |
| B4 | P2 | 巡检小项 A1–A5（热区 / 截断 title） | 见 §3 |
| B5 | P2 | 今日处方「设为今日优先（本地标记）」按钮只有第一条有；第二条及以后没有同义入口，用户会疑惑为何只有第一条可设 | `QuotaLedgerTab.tsx`（clean，可做；需产品确认：是每条都可设，还是明确写明「只对最早到期一条可设」） |

## 5. 协作约定（并行会话未提交改动）

- R1 期间 `git status --short -- src` 显示约 120+ 个 `src/` 文件被并行会话改过且未提交；共享 `.git/index` 处于旧态（会把已提交文件显示成 staged `D`）。
- 因此 R1 只直接改**干净文件**（`src/v4/features/usage/*`）；`OverviewPage.tsx` 的改法：在 worktree 原地改（让并行会话与页面行为一致），提交时用 `git show HEAD:src/v4/pages/OverviewPage.tsx` 为底、只施加本人 hunk 生成 blob 放进独立 index（`GIT_INDEX_FILE=.git/index.iso-*` + `commit-tree` + `update-ref`），**不把并行会话的 41+/14- 改动带进提交**。
- 下一轮开始时先重新跑巡检与 `git status --short -- src`，若并行会话已提交，B2–B5 可批量做。