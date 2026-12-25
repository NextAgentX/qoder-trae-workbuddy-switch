# GUI 与原型持续优化（2026-12-25 起）

> 状态：现行 · 持续迭代（每轮追加） · 2026-12-25 起
> 范围：`src/v4` 真实前端 GUI + `docs/prototype/gui-prototype-2026-12.html`（真实前端单文件构建，见 [`PROTOTYPE-GUI-1TO1-2026-12.md`](PROTOTYPE-GUI-1TO1-2026-12.md)）
> 原则：原型 = 当前 GUI 的 demo 构建（同一份源码），所以**每一轮优化都改在 `src/v4` 源头**，再重建单文件原型、重新比对、覆盖发布 —— 不做「只改原型、不改 GUI」的手写层。

## 1. 每轮固定四步

1. **巡检**：Playwright 在 3 视口（1440×1000 / 1280×900 / 1024×800）× 13 路由上自动检查：文档级横向溢出、被裁剪文本（`scrollWidth > clientWidth`）、可点热区 `< 24px`、无名称按钮、重复 `id`、未标注表单控件；再逐页看 1440 整页截图 + 文案 / 口径一致性人工走查。
2. **修 GUI**：只改本轮确定要做、且能通过单测 / tsc 的项；共享工作树里并行会话未提交的文件尽量不混改（见 §6）。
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
| 自动巡检（3 视口 × 13 路由） | 与 R0 基线一致，无新增命中（见 §4） |
| 发布 | `app_17mnpcupkhb` · release `7723105614834551743` · `status=finished`（覆盖发布，同一应用） |

**实际界面文本（dev GUI 抓取）**：今日处方 `qa-bot（国内版） · 临期积分 120 7 天内到期` / `qa-bot（国际版） · 临期积分 120 7 天内到期`；日历 `qa-bot（国内版） · 120 积分到期`；概览收件箱 `未签到账号：qa-bot（国内版）、design-lab（国内版）、qa-bot（国际版）、design-lab（国际版） 等`；柱图 X 轴 `12-13 · 12-16 · 12-19 · 12-22 · 12-25`。

## 3. 第 R2 轮（2026-12-25）

用户拍板 B1 走**方案 A**（demo 也走统一聚合日志 `todayStats`，不再用 1,284 夹具），并同意并行 agent 处理 B1 / B2 / B3 与随后的风险 / 未决点 F1 / F2 / F3。

### 3.1 已落地 6 项

| 编号 | 问题 | 修法 | 文件 |
|:--|:--|:--|:--|
| R2-1（B1） | demo 模式「今日请求」两套数并存：概览 tile / 运行状态 kv / 悬浮窗是硬编码 `1,284 · 98.7%` / `WorkBuddy 812`，而同页「本地网关」收件箱与网关概览页是统一聚合日志实时算出的 `6 条 / 66.7%` | 统一为 `todayStats`（统一聚合日志）：概览 tile `reqToday` / `reqSub` 与运行状态「网关请求（今日）」kv 去掉 demo 特判；悬浮窗 demo 打开时 `loadUnifiedLogs()` 并统计 `unifiedLogs` 今日条数；`V4Companion.real-mode.test.tsx` 改 5 用例（未加载 →「—」、已加载今日 0 条 →「0」、2 条 →「2」、真实未加载 →「—」、不含 `1,284` / `98.7%`） | `OverviewPage.tsx`（HEAD + 本人 hunk blob）、`V4Companion.tsx`（同上）、`V4Companion.real-mode.test.tsx`（clean） |
| R2-2（F1） | B1 风险：`unifiedLogs` 为空时无法区分「尚未加载」与「已加载但今日 0 条」 | `GatewayState` 新增 `unifiedLogsLoadedAt`（`0` = 未成功加载；仅 `loadUnifiedLogs` 成功路径写 `Date.now()`，catch 保留原值；进程内状态不持久化）；悬浮窗以 `unifiedLogsLoadedAt` 判断就绪（已加载 0 条显示「0」）；新增 `gateway-unified-logs-loaded.test.ts`（成功置位 / 失败保留 2 项） | `src/stores/gateway.ts`（clean）、`V4Companion.tsx`、`src/stores/__tests__/gateway-unified-logs-loaded.test.ts`（新） |
| R2-3（B2） | 网关 › 概览左卡「网关服务状态」被右列 3 张卡（供给侧 / 快速接入 / 协议入口）拉高，卡内下半约 310–350px 空白 | 首个 `grid cols-2` 加局部类 `v4gw-ov-grid`；`gateway.css` 新增 `#v4-app .v4gw-ov-grid { align-items: flex-start; }`（不动全局 `.grid / .cols-2`、不挪卡片）。左卡高度 1440 / 1280：605.6 → 296.5、1024：667.5 → 314.8；卡内留白 310.1 / 353.7 → 1px，三视口无横向溢出 | `GatewayOverviewSection.tsx`（blob）、`gateway.css`（blob） |
| R2-4（B3） | demo 版本文案过期（`v15` / `2026.10.16` / `2026.12.22`） | `src/lib/demo/gateway-store.ts` `version` `2026.10.16` → **`2026.12.242302`**（= `package.json.version` = `release-notes.json.version`）；概览品牌副标题 demo 分支 `功能逻辑与交互原型 · v15` → `演示模式 · 交互原型`；侧栏版本行右侧 tag `v15 · 交互深化` → `{demo ? "演示模式" : "本地控制台"}`；设置页版本 kv 改读 `useAccountsStore`（与 `V4App.tsx` 同源），空值回退「版本读取中」；历史设计说明抽屉与代码注释里的 v15 保留 | `src/lib/demo/gateway-store.ts`（clean）、`V4App.tsx`（blob）、`SettingsPage.tsx`（blob） |
| R2-5（F2） | B3 未决点：Settings 版本空值回退「—」与侧栏「版本读取中」不一致；真实模式壳层无单测 | 回退统一为「版本读取中」；新增 `settings-version-banner.test.tsx` 4 项（demo=false 壳层副标题「本地 AI 账号与网关控制台」+ tag「本地控制台」；demo=true 副标题「演示模式 · 交互原型」+ tag「演示模式」；Settings 有版本 `v2026.12.242302`；无版本「版本读取中」） | `SettingsPage.tsx`、`src/v4/__tests__/settings-version-banner.test.tsx`（新） |
| R2-6（F3） | B2 复核（只复核未改文件） | `v4gw-ov-grid` 全仓仅 2 处（`GatewayOverviewSection.tsx` + `gateway.css`）；`gateway.css` 仅 `GatewayPage.tsx` 引入；网关 5 个子视图（命名空间 / 密钥 / 模型目录 / 账号池 / 请求日志）与 overview / providers / routing 抽查正常，`.grid.split-2` 两列仍等高（835.9） | — |

### 3.2 验证结果

| 检查 | 结果 |
|:--|:--|
| vitest（R2 相关） | 本轮相关 6 文件 / 19 项全过；收尾复跑 3 个关键文件 `V4Companion.real-mode`（5）+ `settings-version-banner`（4）+ `gateway-unified-logs-loaded`（2）= **11/11 通过** |
| `npx tsc --noEmit` | 0 错误（R2 收尾期间曾因并行会话在制文件 — `src/lib/api/client.ts` / `gateway.ts` 的 `BudgetWindowLimit`、`GatewayRoutingPolicyCard*.tsx` — 现 8 错，并行会话修复后收尾回到 0 错） |
| 重建原型 | `docs/prototype/gui-prototype-2026-12.html`：**5,939,607 B / 390 行**（JS 5,203,172 B + CSS 377,640 B 内联，favicon 1 个），SHA-256 `7F94F92A00F7D2A92D2749D0F767EEAE9F6A4518312C56FDA875FB09F651CD07` |
| dev vs 单文件 13 路由 `#view` 文本 | 13/13 逐字相等，零 pageerror / console error（overview 1535 · accounts 3127 · quota 1250 · sessions 642 · gateway 3310 · providers 2805 · agent-binding 699 · routing 887 · config 491 · automation 575 · plugins 2714 · trust 532 · settings 1142） |
| 13 张 1440×1000 截图逐像素比 | 6 张 0 差异（overview / quota / gateway / agent-binding / plugins / settings）；其余 7 张 ≤ 121 px（≤ 0.0084%，最大通道差 53）：accounts 121 px 经裁图目检无视觉差异（平台 / Agent 图标抗锯齿级），sessions 10 · providers 4 · routing 31 · config 5 · automation 4 · trust 8 |
| 交互走查（单文件 `file://`） | 14/14 通过 |
| 单文件原型 R2 断言（`file://`） | 通过：概览 tile `今日网关请求 6` / `本地日志今日 6 条 · 成功率 66.7%`、运行状态 kv `6 条 · 成功率 66.7%`、收件箱 `今日日志记录 6 条，成功率 66.7%（三产品聚合缓冲最近 6 条）`、悬浮窗今日请求 `6`；网关左卡留白 1px × 3 视口、溢出 0；概览 / 设置品牌副标题「演示模式 · 交互原型」、版本行 `v2026.12.242302` +「演示模式」、版本 kv `版本 v2026.12.242302`；页面无 `1,284` / `98.7%` / `WorkBuddy 812` / `v15` / `2026.10.16` / `2026.12.19` |
| 自动巡检（3 视口 × 13 路由） | R1 基线 A1–A5 原样；新增 1 类命中（来自并行会话在制改动，非本轮）：gateway 5 个 `INPUT` 未标注（A6，见 §4） |
| 发布 | `app_17mnpcupkhb` · release `7723129166585711553` · `status=finished`（覆盖发布，同一应用） |

**实际界面文本（单文件原型抓取）**：概览 tile `今日网关请求 6` / `本地日志今日 6 条 · 成功率 66.7%`；运行状态 `网关请求（今日） 6 条 · 成功率 66.7%`；悬浮窗 `今日请求 6`；品牌副标题 `演示模式 · 交互原型`；侧栏 `v2026.12.242302` + 右侧 tag `演示模式`；设置页 `版本 v2026.12.242302`；网关概览 `今日请求 6 · 成功率 66.7% · 换号 0`。

## 4. 巡检基线（R2 自动巡检命中，尚未修）

3 视口 × 13 路由：**无文档级横向溢出、无重复 id**。命中项如下（A1–A5 均为局部小项且自 R1 起未变；A6 为并行会话在制改动带入）：

| 编号 | 路由 | 视口 | 命中 | 说明 / 疑似原因 | 文件（git 状态） |
|:--|:--|:--|:--|:--|:--|
| A1 | sessions | 1440 / 1280 / 1024 | 7 个 15×15 复选框「选择 …」 | 行选择 checkbox 热区 < 24px（WCAG 2.5.8） | `features/agent-sessions/AgentSessionsTab.tsx`（M） |
| A2 | plugins | 1440 / 1280 / 1024 | 20 个「关闭 XX」34×20 | 卡片开关按钮热区高度 20px | `features/plugins/PluginsAgentTab.tsx`（M） |
| A3 | accounts | 1440 / 1280 / 1024 | 3 个 182×20 按钮（`open-import` / `open-export` / `open-recycle`）高 20px、「无名」为巡检假阳性 | 藏在 `<details class="acct-more">` 下拉菜单里（未展开时 `innerText` 取不到 → 假阳性）；真实问题是菜单项高 20px < 24px | 账号页 CSS（M） |
| A4 | providers | 1440 / 1024 | `pv-sub mono`「`prov_demo_openrouter · 独立端口 :5`」被 ellipsis 截断（sw 223 / cw 190） | 无 `title` 提示，截断后看不到端口 | 供应商卡（M） |
| A5 | overview | 1024 | 表格 `mono`「`wb-cn/deepseek-reasoner`」截断（sw 140 / cw 131） | 1024 窄视口下最近请求表模型列截断，无 `title` | `OverviewPage.tsx`（M） |
| A6 | gateway | 1440 / 1280 / 1024 | 5 个 `INPUT` 未标注无障碍名称 | 并行会话新增的路由策略卡（在制改动，未提交）输入框缺 `aria-label`；非 R2 范围 | `features/gateway/GatewayRoutingPolicyCard.tsx`（?? 未跟踪） |

## 5. 待办（backlog，按优先级；均需改被并行会话动过的文件，或需口径决策）

| 编号 | 状态 | 问题 | 位置 / 备注 |
|:--|:--|:--|:--|
| B1 | ✅ 已解决（R2-1 / R2-2） | **demo 模式同一屏两个「今日请求」数不一致**（概览 tile `1,284 · 98.7%`、运行状态 kv、悬浮窗 vs 网关页 `6 · 66.7%`） | 已统一为统一聚合日志 `todayStats`：概览 tile / 运行状态 kv / 收件箱 / 网关概览 / 悬浮窗均为 `6 条 · 成功率 66.7%`；`unifiedLogsLoadedAt` 判就绪（0 = 未加载 →「—」） |
| B2 | ✅ 已解决（R2-3） | 网关 › 概览左卡「网关服务状态」被右列拉高、卡内下半大片空白 | `v4gw-ov-grid` + `#v4-app .v4gw-ov-grid { align-items: flex-start; }`；左卡高 605.6 / 667.5 → 296.5 / 314.8，留白 310.1 / 353.7 → 1px |
| B3 | ✅ 已解决（R2-4 / R2-5） | demo 版本文案残留 `v15` / `2026.10.16` / `2026.12.22` | 版本号改读 `2026.12.242302`（demo 夹具 = package.json = release-notes）；品牌副标题「演示模式 · 交互原型」；侧栏版本行 tag「演示模式 / 本地控制台」；Settings 版本 kv 读 `useAccountsStore`、空值回退「版本读取中」 |
| B4 | 待办（P2） | 巡检小项 A1–A5（热区 / 截断 title）+ A6（gateway 5 个 `INPUT` 未标注，来自并行会话在制 `GatewayRoutingPolicyCard`，宜待其提交后一并处理） | 见 §4 |
| B5 | 待办（P2，需产品确认） | 今日处方「设为今日优先（本地标记）」按钮只有第一条有；第二条及以后没有同义入口，用户会疑惑为何只有第一条可设 | `QuotaLedgerTab.tsx`（clean，可做；需产品确认：是每条都可设，还是明确写明「只对最早到期一条可设」） |

## 6. 协作约定（并行会话未提交改动）

- R1 期间 `git status --short -- src` 显示约 120+ 个 `src/` 文件被并行会话改过且未提交；共享 `.git/index` 处于旧态（会把已提交文件显示成 staged `D`）。
- 因此 R1 只直接改**干净文件**（`src/v4/features/usage/*`）；`OverviewPage.tsx` 的改法：在 worktree 原地改（让并行会话与页面行为一致），提交时用 `git show HEAD:src/v4/pages/OverviewPage.tsx` 为底、只施加本人 hunk 生成 blob 放进独立 index（`GIT_INDEX_FILE=.git/index.iso-*` + `commit-tree` + `update-ref`），**不把并行会话的改动带进提交**。
- R2 时并行会话的未提交改动覆盖到本轮要改的 6 个文件（`OverviewPage.tsx` / `V4Companion.tsx` / `V4App.tsx` / `SettingsPage.tsx` / `GatewayOverviewSection.tsx` / `gateway.css`）→ 同样在 worktree 原地改，提交时以 `git show HEAD:<path>` 为底、只施加本人 hunk 生成 blob 进独立 index；其中 `V4App.tsx` / `SettingsPage.tsx` 的 HEAD 版本仍是 v13 文案（并行会话在制版才是 v15），重建 blob 时直接把 HEAD 对应文案行替换为 R2 新文案。其余 5 个文件（`src/lib/demo/gateway-store.ts`、`src/stores/gateway.ts`、`V4Companion.real-mode.test.tsx` + 2 个新测试）为干净 / 新增，直接 `git add`。
- R2 期间全量 `tsc` 曾因并行会话在制文件出现 8 错、全量 vitest 曾出现 1 个并行会话未跟踪测试失败（`GatewayKeysSection.model-policy.test.tsx` mock 缺 `PLATFORM_SCOPES`），均与本轮无关，收尾前并行会话已修复。
- 下一轮开始时先重新跑巡检与 `git status --short -- src`，若并行会话已提交，B4 / B5 可批量做。