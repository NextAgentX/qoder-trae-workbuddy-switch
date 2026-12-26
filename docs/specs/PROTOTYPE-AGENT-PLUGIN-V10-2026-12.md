# Agent 插件统一模型 + 合并 Agent 筛选（v9 → v10 原型）

> 状态：只读历史（原型迭代记录）
> 现行实现落点：src/v4/**（功能逻辑总览见 docs/specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md），本文描述的原型交互以冻结原型 docs/prototype/iteration-2026-12-*.html 为准

> 状态：已实施（2026-12-19）· 原型链 `iteration-2026-12-v9.html`（72/72，冻结）→ `iteration-2026-12-v10.html` + `verify-iteration-2026-12-v10.cjs`（73/73，冻结；本文 §0–§9）→ `iteration-2026-12-v11.html` + `verify-iteration-2026-12-v11.cjs`（76/76，现行；官方 Logo 修订见 §10）

## 0. 结论（一页读完）

两条用户纠正 + 一条合并要求：

1. **没有「外部平台」**：所有平台都是 **Agent 插件**，只是不同客户适配的**功能集**不同（2API / 签到 / 额度 / 配置 / 自动化 / 隐私 / 接入 / 用量）。
2. **平台都作为插件，支持打开和关闭**：20 个 Agent 插件全部有开关，关闭即全站隐藏入口与数据、清理指向它的筛选，重开恢复。
3. **额度页合并「选谁」**：v9 在用量总览上叠了两套选择器（平台 Seg + 17 个应用 glyph chip），v10 删掉平台 Seg，tabs 上方只留一条「Agent」筛选条（全部 + 6 个命名 chip 带账号数 + 分隔 + 14 个 glyph chip），`state.v9.agent` 成为额度页 4 个页签唯一的「选谁」。

用户只需要记住三件事：**扩展页按功能集看 20 个 Agent 插件并开关；额度页顶部一条 Agent 筛选条决定看谁；用量总览工具栏只剩时间 / 供应商·模型 / 同步 / 设置。**

| 维度 | v9 现状 | v10 落地 |
|:--|:--|:--|
| 术语 | 「外部平台」与「平台插件」并存 | 界面零残留「外部平台」「平台插件」；统一叫 Agent 插件 / Agent 账号 |
| 插件清单 | 平台插件 4 张卡（WorkBuddy / Trae / Qoder / 外部平台） | Agent 插件 20 个：6 个「提供账号与 2API」大卡 + 14 个「接入与用量」紧凑卡，20 个都有开关 |
| 功能集 | 隐含在卡片描述里 | 显式 8 种 chips：2API / 签到 / 额度 / 配置 / 自动化 / 隐私 / 接入 / 用量（悬停有说明） |
| 额度页选谁 | 平台 Seg（全部 / WorkBuddy / Trae / Qoder / 外部平台）+ 总览内 17 个应用 chips | 一条 Agent 筛选条：全部 18 / WorkBuddy 7 / Trae 3 / Qoder 2 / 豆包 2 / Loomy 2 / 小浣熊 2 ｜ 14 个 glyph chip；总览工具栏去掉应用 chips |
| 选中后的分支 | 平台 Seg 与账本强耦合 | 账号型（WorkBuddy / Trae / Qoder）→ 账本 + 该 Agent 的 KPI；豆包 / Loomy / 小浣熊 → 独立账本提示卡 + 余额与用量卡；接入 / 用量型 → 用量照常，其它 3 页签给空态 +「查看用量」 |
| 插件开关联动 | 关平台 → 平台侧隐藏，网关直连记录保留 | 关任意 Agent → 账号 / 过滤 / chips / 供应商菜单 / 账本 / KPI 全站联动；全关 → 用量与账号空态；重开恢复 |

---

## 1. Agent 插件统一模型

没有「外部平台」这一类；所有插件同属一个花名册 `V10_AGENTS`（20 个），差异只在 `features`。

| # | Agent 插件 | 类型 | 功能集 |
|:--|:--|:--|:--|
| 1 | WorkBuddy | 账号型 · 网关 | 2API · 签到 · 额度 · 配置 · 自动化 · 隐私 · 用量 |
| 2 | Trae | 账号型 · 网关 | 2API · 签到 · 额度 · 配置 · 自动化 · 隐私 · 用量 |
| 3 | Qoder | 账号型 · 网关 | 2API · 签到 · 额度 · 配置 · 自动化 · 用量（无隐私） |
| 4 | 豆包 | 账号型 · 2API 端口 57896 | 2API · 签到 · 额度 |
| 5 | Loomy | 账号型 · 2API 端口 57897 | 2API · 额度 |
| 6 | 小浣熊 | 账号型 · 2API 端口 57898 | 2API · 额度 |
| 7–10 | Claude Code / Codex / OpenCode / DSH | 接入 / 用量型 | 接入 · 用量 |
| 11–20 | Kimi / ZCode / CodeBuddy / Gemini / GitHub Copilot / Pi / Grok Build / MiniMax Code / Agy / Oh My Pi | 用量型 | 用量 |

- **功能集字典**（`V10_FEATURES`，顺序即展示顺序）：`2API` 把账号池暴露为本机 2API 端口 · `签到` 每日签到领积分 / 余额 · `额度` 积分或余额台账 · `配置` 向「配置与接入」提供分区 · `自动化` 定时任务 / 自动签到 · `隐私` 向「隐私与安全」提供分区 · `接入` 可在统一网关 › Agent 绑定里绑定供应商 · `用量` 请求进入统一 Token 账本。
- **单一开关真源**：`state.pluginEnabled[id] !== false`（20 键默认全 true；v8 的 `external` 键删除）。派生函数 `v10AgentOn(id)` / `v10ToggleAgent(pid)` / `v10AccountCounts()` / `v10ScopedProviders()` / `v10PageKpi()` / `v10Query()`。
- **命名分工**：6 个账号型里有 3 个「网关平台」（`gw: true`：WorkBuddy / Trae / Qoder，出会话、模型目录、请求日志）与 3 个「独立账本型」（`ext: true`：豆包 / Loomy / 小浣熊，有 2API 端口、余额与用量独立账本，不写统一 Token 账本）。

---

## 2. 扩展页：Agent 插件

```
扩展  ?                                                     [Agent 插件 20 / 20 已打开]  [6 个提供 2API · 4 个支持签到]
平台即 Agent 插件，功能集不同；开关立即生效。
tabs： [Agent 插件 20 / 20]  [功能插件 9]
── 提供账号与 2API  6 / 6 已打开    账号池、2API 端口、签到与余额都在这一组；WorkBuddy / Trae / Qoder 另有配置、自动化、隐私分区
   [WB] WorkBuddy  [已打开]                                (●━)   ← 大卡：功能集 chips + 7 个账号 · 8 个分区 · 3 个页面 + 说明 + [打开配置分区 ›]
   [TR] Trae       [已打开]                                (●━)
   [QD] Qoder … [DB] 豆包（每日签到 · :57896 2API 端口）… [LM] Loomy（:57897）… [RC] 小浣熊（:57898）
── 接入与用量  14 / 14 已打开    客户端接入与用量统计：打开后才出现在网关绑定与统一 Token 账本（额度 › 用量总览）里
   [CC] Claude Code 接入 · 用量  [接入][用量]              已打开 (●━)   ← 紧凑卡 ×14（每行 2 张）
```

- 大卡：glyph + 名称 + 状态 chip + 开关；第二行功能集 chips；第三行统计（账号 / 分区 / 页面，或 2API 端口 / 签到 / 独立账本）；一句说明；网关平台另有「打开配置分区 ›」。
- 开关关闭：卡片降透明度、状态变「已关闭」、统计行变「已隐藏入口、账号与筛选；数据仍保留，重新打开即恢复」；页头计数与「N 个提供 2API · N 个支持签到」实时重算；toast 文案区分账号型 / 接入型（例：`已关闭 Trae · 7 个分区与 3 个账号已隐藏，重新打开即恢复` / `已打开 Trae · 功能集：2API · 签到 · 额度 · 配置 · 自动化 · 隐私 · 用量`）。
- 20 个全关：两组卡片位置给 `agent-all-off` 提示条 +「全部打开」；功能插件 tab 不受影响。

---

## 3. 额度页：一条 Agent 筛选条

```
额度  ?                                                          [仅本地统计 · 不调用任何大模型]
按 Agent 查看额度、用量成本与独立账本余额。
┌ Agent   [全部 18] [WB WorkBuddy 7] [TR Trae 3] [QD Qoder 2] [DB 豆包 2] [LM Loomy 2] [RC 小浣熊 2] │ [CC][CX][OC][DS][KM][ZC][CB][GM][CP][PI][GB][MC][AG][OM] ┐
tabs： 额度日历与预测 | 用量总览 | 质量账本 | 订阅台账
──────────────────────────────────────────────────────────────────────────────
[近 7 天 ▾]  [供应商 / 模型 ▾]                                      [⟳ 2 分钟前同步]  [⚙]
Agent: WorkBuddy ×   重置筛选
指标条（总成本 / 总请求数 / 真实消耗 Tokens / 缓存命中率 · 更多指标 ▾）→ 趋势图 / 热力图 → 明细三页签
```

- **命名 chip**（6 个账号型）：2 字母 glyph + 名称 + 账号数徽标（数字来自 `v10AccountCounts()`，随插件开关与账号增删实时变化）；`aria-pressed` + `aria-label` 含功能集。
- **glyph chip**（14 个接入 / 用量型）：圆角方框 2 字母 monogram，`title` / `aria-label` 为全名 + 功能集；只列已打开的插件。
- **分隔线**把「有账号的」与「纯接入 / 用量的」分成两组，但同属一条控件、互斥单选（`state.v9.agent`）；`全部` 常驻首位。
- **选中后的分支**：

| 选中的 Agent | 用量总览 | 其它 3 个页签 | 余额区 |
|:--|:--|:--|:--|
| 全部 | 统一 Token 账本（8 供应商 · 14 模型） | 原样 | `agent-balance`：豆包 / Loomy / 小浣熊 三分段余额卡 + 采样折线 + 用量 5 子页 |
| WorkBuddy / Trae / Qoder | 只统计该 Agent 的请求；供应商菜单收窄为该 Agent 账本里用到的供应商 | 原样 | 无余额卡 |
| 豆包 / Loomy / 小浣熊 | 独立账本提示卡（「X 的用量记在独立账本」+「看全部 Agent」）+ 只显示该 Agent 的余额与用量卡 | 原样 | 单 Agent 余额卡 + 用量 5 子页（趋势 / 模型 / 请求 / 密钥 / 积分） |
| 14 个接入 / 用量型 | 照常统计该 Agent 的请求（无记录给「暂无数据」+ 重置筛选） | `v10-client-agent-empty` 空态：说明它是接入 / 用量型 +「查看 X 的用量」+「看全部 Agent」 | 无余额卡 |

- 供应商 → 模型级联菜单只列 `v10ScopedProviders()`（当前 Agent 用到的供应商）；切换 Agent 时 `v10SanitizeFilters()` 重置旧的 provider / model 选择。

---

## 4. 交互与状态规则

| 规则 | 落地 |
|:--|:--|
| 单一状态 | `state.v9.agent` 是额度页唯一「选谁」筛选；`state.pluginEnabled[id]` 是唯一开关；不新增第二套口径 |
| 筛选条可移除 | 选中非「全部」时，工具栏下方出现可移除 chip「Agent：X ×」+「重置筛选」；`v9-reset-filters` 一并回「全部」 |
| 关插件时的筛选回退 | 关掉的 Agent 正被选中（额度页）→ `state.v9.agent` 回退 `all`；账号页 Agent 筛选回退「全部」；模型目录平台 Seg 回退可用平台；配置 / 自动化 / 隐私页内分区回退 |
| 关闭数据保留 | 关插件只隐藏入口、账号、chips 与账本记录；账号对象、分区、历史不删；重开即恢复 |
| 供应商菜单 | `v10ScopedProviders()` 只看已打开插件（`v10AgentOn`）且限定当前 `state.v9.agent` |
| 空态 | 账本空 → `v9-empty`（暂无数据 + 重置筛选）；接入型选中其它页签 → `v10-client-agent-empty`；全关 → 账号 / 会话 / 模型目录 / 用量 空态可跳扩展 |
| 只读 | 沿用 v8 的 `handleAction` 写拦截：只读模式下开关被拦（toast「只读模式下无法执行此操作」）且不改状态 |
| 页面说明 | `V7_PAGE_HELP.quota` 副标题「按 Agent 查看额度、用量成本与独立账本余额。」；扩展页副标题「平台即 Agent 插件，功能集不同；开关立即生效。」；设计说明补条目 23 |

---

## 5. 跨页融合清单（去掉「外部平台」之后）

| 页面 | 改法 |
|:--|:--|
| 概览 | 键值「平台插件」→「Agent 插件」；「平台能力」→「网关平台池」；版本行「v10 · Agent 插件」 |
| 账号 | Agent 筛选 7 项（全部 / WorkBuddy / Trae / Qoder / 豆包 / Loomy / 小浣熊）与 7 个分组同级；删「外部平台（6）」摘要行；豆包 / Loomy / 小浣熊分组各带分组操作条（签到汇总、全部签到、登录、导入、导出、查看用量）；失效账号可「重新登录」；表格视图 / 回收站 / 登录 / 导入 / 导出抽屉 / 审计与 toast 去掉「外部平台」 |
| 额度 | 见 §3 |
| 会话 / 路由仿真 / 请求日志 | Agent 筛选条只列有数据的 Agent（计数为 0 的豆包 / Loomy / 小浣熊 自动隐藏）；样本标签「样本平台」→「样本 Agent」 |
| 配置与接入 / 自动化 / 隐私与安全 | 页内 Seg 的 label 改为「Agent」；分区提示「只列提供配置分区的 Agent」；副标题：配置「按 Agent 切换分区配置；通用能力不受影响。」、自动化「按 Agent 管理定时任务与签到策略；通用规则不受影响。」、隐私「管理隐私、审计与诊断等通用能力，以及各 Agent 的分区。」 |
| 扩展 | 见 §2；「功能插件」里的第三方插件不再叫「外部」 |
| 悬浮窗 / 侧栏 | 悬浮窗入口「全部 Agent」；侧栏异常徽标只算已打开插件 |
| 设计说明 | 新增条目 23「v10 Agent 插件统一模型 + 合并 Agent 筛选」；hero 段补 v10 说明 |

---

## 6. 验收（`verify-iteration-2026-12-v10.cjs` · 73/73）

| 块 | 断言要点 |
|:--|:--|
| 首项 | `data-prototype-version="v10"`、`__v10`（version / agents 20 / accountIds 6 / clientIds 14 / features 8 / toggleAgent / query / scopedProviders / pageKpi）、标题含 v10、设计说明条目 23 |
| 继承 v8 / v9 基线 | 锚点迁移为 v10 语义：账号页 7 组 18 卡、豆包签到按钮、批量签到 Loomy 禁用、额度页 20 chip 无平台 Seg、扩展页 20 卡 + 功能集 chips + 计数「Agent 插件 20 / 20 已打开」「6 个提供 2API · 4 个支持签到」、v6 三平台余额卡 + 5 用量子页、悬浮窗「全部 Agent」、设计说明 23、v6 账号表格 19、回收站 4 |
| P-1…P-8 | 20 个默认全开；关 Trae → 账号 26→22、配置分区回退、模型目录 Seg 2；选 Qoder 时关 Qoder → 回退 all；全关 → 账号 / 会话 / 模型目录空态 + 通用能力 4 / 3 / 6 分区仍可用 + 数据保留 + 重开 20/20；toast 文案区分账号型 / 接入型且动态豆包账号数；只读拦截 |
| A0 | 设计说明条目 23 + 额度页 `?` 本页说明覆盖 Agent 筛选条与用量口径 |
| A1 | 用量总览默认态（当天 · 全部 Agent · 总成本 $3.82 · 43 条）· 合并筛选条 20 chip（全部 + 6 命名 + 14 图标）· 15 行 / 3 页 |
| A3 | 选 Claude Code 只留该 Agent + 可移除 chip；无记录 Agent（pi · 当天）→ 暂无数据空态 + 重置筛选 |
| A12 | 选 WorkBuddy → 供应商菜单 = `v10ScopedProviders()`（= WorkBuddy 账本去重供应商，8 家 + 全部）· 30 条 / 7 天；选豆包 → 独立账本提示卡 + 跳回全部；回全部恢复 8 家 |
| A13 | 关 WorkBuddy → 供应商少 wb-cn / wb-global、记录减少（230 → 129）；全关 → `v9-empty` 且 `v10Query().length === 0`；重开 → 230 |
| A14 | 日历 / 质量 / 订阅 3 页签原样；页级 KPI 由账本派生（$3.82 / 较昨日 +6% / 63%）；余额卡仍在；选 Claude 后其它页签给 `v10-client-agent-empty` 空态 +「查看 Claude Code 的用量」→ 切回总览并保留筛选 |
| T | 术语扫描：11 个页面 + 页帮助 + 抽屉扫描「外部平台」「平台插件」0 残留 |

---

## 7. 不变量与冻结

- v9（72/72）、v8（57/57）、v7（53/53）、v6（41/41）断言语义全部保留；v6–v9 的 html 与 verify 冻结未改。
- `scripts/check-scope-registry.cjs` 340 passed / 0 failed（`docs/prototype/` 下的脚本 / html 引用未改名）。
- `state.pluginEnabled` + 派生函数是唯一开关真源；v10 不引入第二套开关或第二套「选谁」。
- 默认界面不出现实现口径词（沿用 v8 术语表，并新增「外部平台」「平台插件」「贡献」扫描）。

---

## 8. 不在本轮范围

- 真实多客户功能集裁剪（按客户启用哪些 Agent、哪些功能集）与 2API 端口实现：原型只做开关与功能集展示，落 `src/` 时另写规格。
- 用量账本真实数据源（cc-switch 扫描器 / 网关日志 / 定价同步）：v9 原样模拟。
- 20 个接入 / 用量型 Agent 的绑定矩阵与配置分区：沿用 v8 的 4 个客户端（Claude Code / Codex / OpenCode / DSH）绑定，其它 10 个仅用量。

---

## 9. 实施记录（2026-12-19）

### 9.1 落地方式

- `build-v10.cjs`（幂等，读 `iteration-2026-12-v9.html` 生成 `iteration-2026-12-v10.html`，约 11,732 行 / 960 KB）：版本标识与设计说明条目 23、术语替换（外部平台 → Agent 账号 / 账号池、平台插件 → Agent 插件）、概览 / 会话 / 模型目录 / 路由仿真 / 添加账号 / 批量签到等静态文案改写；再注入 v10 层六段（`v10-base.js`、`v10-plugins.js`、`v10-accounts.js`、`v10-usage.js`、`v10-actions.js`、`v10-css.css`）：模型与派生函数、扩展页、账号型 Agent 分组与账号卡、合并筛选条与用量适配、动作与监听、样式。
- 继承 v9 的整层覆盖策略：`VIEWS.plugins` / `VIEWS.accounts` / `VIEWS.quota` 三段重定义，`drawerHtml` / `handleAction` / `v9PmMenu` 包一层；v9 账本、抽屉、定价表原样复用。

### 9.2 实施过程中修掉的缺陷（Chrome CDP 探查 + JSDOM 验收）

1. `v10-accounts.js`：豆包 / Loomy / 小浣熊分组丢了分组操作条 → 新增 `v10AgentGroupActions(pk)`（签到汇总 `ext-checkin-summary` + 豆包「全部签到」`ext-checkin-all` + 登录 / 导入 / 导出 / 查看用量 + `agent-group-actions`）。
2. 豆包账号卡改用带「详情 / 签到 / 刷新余额 / 今日签到」的 v6 卡；失效账号（如小浣熊 `raccoon-legacy`）插入「重新登录」按钮 `ext-login-account|id`。
3. `v10ScopedProviders()` 补上 `state.v9.agent` 过滤（供应商菜单随 Agent 收窄）；`v10-agent` 动作后调 `v10SanitizeFilters()` 重置旧 provider / model。
4. 副标题全部压到 ≤30 字并避开「贡献」：扩展页「平台即 Agent 插件，功能集不同；开关立即生效。」、额度页「按 Agent 查看额度、用量成本与独立账本余额。」、配置 / 自动化 / 隐私三页副标题改写。
5. 验收断言按真实账本校正：WorkBuddy 记录在账本生成时与供应商独立随机，1208 条覆盖全部 8 家供应商 → A12 改为「菜单 = `v10ScopedProviders()` = WorkBuddy 账本去重供应商」；A14 空态文案为「Claude Code 是接入 / 用量型 Agent 插件 … 查看 Claude Code 的用量」→ 断言改为说明 + 按钮 + 点击后回总览保留筛选。

### 9.3 截图走查（Chrome headless 1440×940 · 18 张，`overflowX = 0`）

- 覆盖：扩展页（Agent 插件 20 卡顶部 / 中段 / 14 张紧凑卡）、关 Trae 后计数 19 / 20 与「5 个提供 2API · 3 个支持签到」、额度总览默认（合并筛选条 21 项控件）、选 WorkBuddy（供应商菜单 9 项）、选豆包（独立账本提示卡 + 余额与用量卡）、选 Claude（其它页签空态 +「查看 Claude Code 的用量」）、账号页（7 个分组 / 18 卡 + 分组操作条）、概览 / 路由 / 会话、浅色主题 7 天总览。
- 无明显横向溢出；无页面异常。

### 9.4 验收与回归

- `node docs/prototype/verify-iteration-2026-12-v10.cjs` → **73 / 73 通过**；`verify-…-v9.cjs` 72/72、`v8` 57/57；`scripts/check-scope-registry.cjs` 340 passed / 0 failed。
- 残留（明确不在本轮）：账本、同步、2API 端口为原型模拟；多客户功能集裁剪规则待落到 `src/` 时另立规格。

---

## 10. v11 修订：官方 Logo（2026-12-19）

### 10.1 用户要求与解读

- 原话：「全部使用官方的logo，不需要文字」。
- 解读：① 20 个 Agent 插件不再用 2 字母 monogram（WB / TR / QD …），所有出现 Agent 图标的位置换成官方品牌 logo；② 额度页 Agent 筛选条对 Agent 不再显示任何文字（名称、账号数徽标全部去掉），只留 logo，名称 / 功能集 / 账号数收进悬停 `title` 与 `aria-label`。
- 边界：「全部」不是 Agent，保留文字 + 账号总数；扩展页卡片的名称 / 功能集 / 统计是卡片正文，保留；账号卡首字母头像（`.avatar`，如 JA / TR / QA）是用户首字母，不属于 Agent 图标，不动。

### 10.2 Logo 清单与来源（20 个，全部内联 data URI）

| Agent | 图标 | 形式 | 说明 |
|:--|:--|:--|:--|
| WorkBuddy | `workbuddy-color` | SVG | LobeHub Icons |
| Trae | `trae-color` | SVG | LobeHub Icons |
| Qoder | `qoder-color` | SVG | LobeHub Icons |
| 豆包 | `doubao-color` | SVG | LobeHub Icons |
| Loomy | 官网头像 | PNG 320 | 讯飞官网 Loomy 头像 |
| 小浣熊 | 应用图标 | PNG 128 | 商汤小浣熊应用图标（藏青浣熊） |
| Claude Code | `claudecode-color` | SVG | LobeHub Icons（橙色像素小怪） |
| Codex | `codex-color` | SVG | LobeHub Icons（蓝紫云朵 + `>_`） |
| OpenCode | `opencode` | SVG（单色） | LobeHub Icons（白底瓦片显黑标） |
| DSH | `deepseek-color` | SVG | DeepSeek 鲸鱼标（Harness 即 DeepSeek 家族） |
| Kimi | `kimi-color` | SVG | LobeHub Icons |
| ZCode | 应用图标 | PNG 128 | ZCode 黑底 Z 应用图标 |
| CodeBuddy | `codebuddy-color` | SVG | LobeHub Icons |
| Gemini | `gemini-color` | SVG | LobeHub Icons（渐变四角星） |
| GitHub Copilot | `copilot-color` | SVG | LobeHub Icons |
| Pi | `pi` | SVG（单色） | LobeHub Icons（像素 π） |
| Grok Build | `grok` | SVG（单色） | LobeHub Icons（Grok 斜线环） |
| MiniMax Code | `minimax-color` | SVG | LobeHub Icons（波形） |
| Agy | `antigravity-color` | SVG | LobeHub Icons（Antigravity 渐变 A） |
| Oh My Pi | 官方像素 π 标 | PNG 128 | 裁切为正方形（原图 480×300 → 200×200 裁切） |

合计 16 个 SVG + 4 个 PNG，data URI 约 80 KB，全部嵌入 `V11_LOGOS`，单文件自包含、零外链。

> **v4 实现口径（2026-12-21 用户指示）**：`src/v4/features/plugins/agent-logos.ts` 中豆包 / Trae 不再沿用原型 `V11_LOGOS` 的 LobeHub SVG，分别改为官方应用图标 `src/assets/doubao-official-icon.png`、`src/assets/trae.png`（PNG 256，data URI 内联）；其余 18 个仍与原型逐字节一致。`src/v4/features/plugins/plugins.css` 通过 `data-logo` 对这两枚 PNG 居中缩放 92%（内容占画布 80.4%，80.4% × 92% ≈ 74%，与其它 logo 13% 内边距后的内容占比一致），保证各尺寸（17/22/30/38/48）视觉体量与圆角协调。因此 v4 当前为 **14 SVG + 6 PNG**；`docs/prototype/**` 冻结不改。

### 10.3 Logo 瓦片与尺寸

- 统一组件 `.v11-logo`：圆角白底瓦片（`background:#fff` + 1px 半透明描边环 + `overflow:hidden`），内含 `img { object-fit:contain }`，深浅主题一致（像应用图标底板一样可读）。
- 尺寸：`v11-logo-sm` 17px（请求日志行）· `v11-logo-chip` 22px（Agent 筛选条）· `v11-logo-md` 30px（扩展页紧凑卡）· `v11-logo-lg` 38px（大卡 / 独立账本提示卡）· `v11-logo-xl` 48px（接入型空态）。
- 关闭插件：`.off .v11-logo { filter:grayscale(1); opacity:.5 }` —— logo 不消失，置灰。

### 10.4 额度页 Agent 筛选条（logo-only）

```
Agent  [ 全部 18 ] │ (WB)(TR)(QD)(DB)(LM)(RC) │ (CC)(CX)(OC)(DS)(KM)(ZC)(CB)(GM)(CP)(PI)(GB)(MC)(AG)(OM)
```

- 共 21 个控件：全部（文字 + 账号总数）+ 2 个分隔（全部后 / 两类之间）+ 6 个账号型 logo + 14 个接入 / 用量型 logo；每个 logo chip 32×32、圆角 9px、内嵌 22px 瓦片。
- 无文字：chip `textContent` 为空；`title` = `名称 · 功能集[ · N 个账号]`（如 `WorkBuddy · 2API · 签到 · 额度 · 配置 · 自动化 · 隐私 · 用量 · 7 个账号`）；`aria-label` = 名称。
- 选中态：主色描边 + 主色 14% 底色 + 外圈 2px 光环；未选中透明底，hover 给 accent 底。
- 状态与联动完全沿用 v10：`state.v9.agent` 仍唯一真源，`data-act="v10-agent|<id>"`、`data-agent-chip`、`.v10-agchip-logo` 不变；关插件后对应 logo chip 消失（`v10AgentBar` 原逻辑不变）。

> **v4 实现口径（2026-12-24 用户指示「整个项目的所有 agent 都不需要分隔」）**：`docs/prototype/**` 冻结不改（上面的 2 分隔 / 6+14 两组、扩展页 6 大卡 + 14 紧凑卡仍是对原型的描述）；v4 生产界面的 Agent 展示一律不再分组、不画分隔线——
> - 筛选条（`src/v4/features/shared/AgentChipBar.tsx`）：额度页 `AgentFilterBar` 与账号页 `AccountAgentFilterBar` 共用扁平行「全部 + 当前可见 Agent logo」，删除 `.agp-bar-sep` / 嵌套 `.agp-bar-grp`（`全部` 之后也不留分隔线），`agentBarGroups` 收敛为 `visibleAgents`。
> - 扩展页（`src/v4/features/plugins/PluginsAgentTab.tsx`）：去掉「提供账号与 2API」「接入与用量」两段分组标题与两套网格，20 个 Agent 插件统一为一张卡片列表（同一套大卡布局；统计行按能力如实给出）；页头「N 个提供 2API · N 个支持签到」按全部 Agent 的 `api2` / `checkin` 真实可用状态计数。

### 10.5 落地方式（`build-v11.cjs`，幂等）

- 读 `iteration-2026-12-v10.html` → 写 `iteration-2026-12-v11.html`（约 11,869 行 / 1,049 KB）：版本标识（title / body `data-prototype-version` / 顶栏说明按钮 title / 顶栏与侧栏版本行 / 设置版本行 / 设计说明标题与 hero / 命令面板菜单 / 侧栏 sr）、hero 增加 v11 段、设计说明条目列表插入 NOTE24。
- 在 `</body>` 前追加 `<style id="v11-style">` + `<script id="v11-layer">`（晚于主脚本执行）：`V11_LOGOS`（20 个 data URI）→ `v11LogoTile(id, cls)` → `v11SwapGlyphs(html)`（把 `v9-glyph[…]` / `v8-plat-mark[…]` 且文本为 20 个 monogram 之一的 `<span>` 换成对应尺寸的 logo 瓦片；`.avatar` 首字母头像不在匹配内）→ `v11AgentBar()` 覆盖 `v10AgentBar` → 包裹全部 `VIEWS[*]` 与 `drawerHtml` 输出 → `window.__v11 = { version, logos, logoTile, swapGlyphs }` → 最后 `render()` 重绘首屏。

### 10.6 验收（`verify-iteration-2026-12-v11.cjs` · 76 / 76）

- v10 的 73 项全部保留并迁移：版本锚点改 v11（首项检查 `data-prototype-version` / 侧栏 brand / 标题 / 版本行，自包含检查先剥离 `<script>` 再匹配 `<img src=`，避免把模板字符串误判为外链）；A0 追加 NOTE24 断言；A1 的「6 命名 chip + 14 图标 chip」断言改写为「20 个 logo-only chip：textContent 为空、含 `.v11-logo-chip img` data URI、无 `.v10-agchip-n`、`aria-label` = 名称、`title` = 名称 · 功能集[ · N 个账号]；2 个分隔；日志 15 行 17px logo」。
- 新增 L1–L3：L1 logo 层就位（`__v11.version` / 20 个 logo / 16 SVG + 4 PNG / data URI 格式）；L2 扩展页 6 张 38px 大卡 + 14 张 30px 紧凑卡全为 logo 瓦片、20 个 logo 互不相同、关 Trae 后 logo 仍在（`.off .v11-logo`）、glyph 残留 0；L3 额度页筛选条 21 控件 / 2 分隔 / 6+14 两组、日志 15 行 / 豆包提示卡 38px / Claude 空态 48px 均为 logo、任意状态 glyph 残留 0。
- 回归：v10 73/73、v9 72/72、v8 57/57、`scripts/check-scope-registry.cjs` 340 passed / 0 failed。

### 10.7 截图走查（Chrome headless 1440×940 · 18 张，`overflowX = 0`）

- 扩展页：6 张大卡（38px 瓦片）+ 14 张紧凑卡（30px 瓦片）全部官方 logo；关 Trae 后 Trae logo 置灰、计数 19 / 20。
- 额度页：默认「全部」态 21 控件一行（全部 18 + 20 logo + 2 分隔），选中 Claude 时 Claude logo 瓦片主色描边；请求日志行 17px logo（如 Qoder）。
- 选豆包：独立账本提示卡 38px 豆包 logo + 余额与用量卡；选 Claude 切日历：48px Claude logo 空态。
- 浅色主题 7 天总览：白底瓦片靠描边环与背景分离，清晰可辨。
- 已知小事：浅色主题下未选中 chip 的白色瓦片与浅色条带对比偏弱，靠 1px 描边环区分（可接受；若要更重可再加深描边）。