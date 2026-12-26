# 迭代原型 v14（2026-12）：交互优化（命令面板 / 账号池 / 供应商 / Agent 绑定 / 用量 / 会话）

> 状态：现行（2026-12-22）
>
> 关联：`docs/prototype/iteration-2026-12-v14.html`（原型，单文件自包含）· `docs/prototype/verify-iteration-2026-12-v14.cjs`（JSDOM 行为校验 **95 项**）· `docs/prototype/build-iteration-2026-12-v14.cjs`（幂等 build）· `docs/prototype/v14-style.css` / `docs/prototype/v14-layer.js`（v14 层源文件）· 基线 [`iteration-2026-12-v13.html`](../prototype/iteration-2026-12-v13.html)（冻结）· [`PROTOTYPE-V13-2026-12.md`](PROTOTYPE-V13-2026-12.md) · 本轮方案 `.tmp/v19-handoff/PLAN-V19.md` §2（C/G/P/A/U/S）

## 1. 用户要求与解读

在冻结的 v13 原型之上，按 v4 同一口径补齐六域可点交互（方案见 `.tmp/v19-handoff/PLAN-V19.md` §2 C/G/P/A/U/S）：

- **C 命令面板与壳层可访问性**：底部结果信息条、无结果一键清空、Esc 先清输入再关闭、关闭还原焦点；`添加供应商…` 保持 v13 N3 语义（跳供应商独立页并打开添加抽屉）；本页说明抽屉补 `role="dialog"` 标记；折叠侧栏导航项补 `title` / `aria-label`（含徽标计数）、折叠按钮补 `aria-expanded` / `aria-label`；版本行与侧栏 brand 显示 v14。
- **G 网关账号池**：池表上方搜索（账号名 / UID，大小写不敏感）+ 状态下拉 + 计数 + 清除 + 空态；横向滑动提示与首列粘性，且不破坏 v13 既有池行数断言。
- **P 供应商添加抽屉**：预设搜索实时计数（`匹配 N / 76 条预设`）、0 结果可一键切自定义表单；表单底部必填进度与缺失字段、保存按钮 `aria-disabled` 与之一致。
- **A Agent 绑定**：行内表单补 `aria-required` / 缺失提示 / 阻断原因 / 保存 `aria-disabled`；列表空态三步引导 + 主按钮 + 目标 Agent 预览；提供 `__v14.previewBindingsEmpty(bool)` 临时切换并复原（默认仍 4 行）。
- **U 用量请求日志**：筛选激活时工具栏汇总 + 清除；状态筛选空态补清除按钮；日志行 `tabindex="0"` + Enter 打开详情；固定 9 列与 v12 Q1 断言不变。
- **S Agent 会话**：列表结果计数 `N / M 条会话`；搜索框有值显示清除按钮（`aria-label="清除会话搜索"`）、Esc 清空；空态「清除搜索与筛选」；默认 5 条会话与 v12 断言不变。

实现约束：沿用 v13 幂等构建（读冻结 v13 → 6 处版本锚点替换 → 追加 `<style id="v14-style">` + `<script id="v14-layer">` 于 `</body>` 前 → 写 v14）；v14 layer 只包装既有函数 / 在 `render()` 后做 DOM 增强，不复制整页；不改 v13 及更早冻结文件；不碰 `src/**` 与他方在途文件；不执行 git 写操作。

## 2. v13 → v14 变更清单

| 文件 | 变化 |
|:--|:--|
| `docs/prototype/v14-layer.js` | v14 层（IIFE，约 712 行 / 35,619 B）：C1 包装 `renderPaletteList` / `openPalette` / `closePalette` + 捕获阶段 Esc 与空态清空点击；C3 包装 `drawerHtml`（仅 `state.drawer.type==="page-help"` 时给 `<aside class="drawer` 加 `data-role="page-help-drawer"`）并在设计说明抽屉插入条目 27（置于条目 26 前）；C4 `v14EnhanceSidebar`；G 包装 `v6PoolBody` 注入筛选条 / 滑动提示 + `v14ApplyPoolFilter`（input/change 委托）；P 包装预设搜索渲染与供应商表单底部进度 / 阻断；A `v14EnhanceAgEmpty`（render 后 DOM 增强）+ `v14EnhanceAgRows`；U `v14EnhanceUsage`；S `v14EnhanceSessions`；`V7_PAGE_HELP` 四篇 `.how.push` 只增不删；层末 `render()` 并暴露 `window.__v14` |
| `docs/prototype/v14-style.css` | v14 样式（6,298 B）：命令面板底部信息条 / 清空按钮；账号池筛选条 / 计数 / 空态 / 滑动提示 / 首列 `position:sticky`；供应商表单进度与阻断条；Agent 空态三步 / 目标预览 / 缺失与阻断；用量筛选汇总；会话计数与搜索清除；`aria-disabled` 视觉（不使用原生 `disabled`） |
| `docs/prototype/build-iteration-2026-12-v14.cjs` | 幂等 build（3,039 B）：读冻结 `iteration-2026-12-v13.html` → 6 处版本锚点替换（`<title>`、`body[data-prototype-version]`、设置页版本行、侧栏隐藏 `v14 原型`、侧栏 ver-row `v14 · 交互优化`、命令面板设计说明版本）→ 追加 v14 style/layer → 写 `iteration-2026-12-v14.html`；替换串使用函数替换器避免 `$` 转义折叠 |
| `docs/prototype/iteration-2026-12-v14.html` | 产物：**13,916 行 / 1,188,527 B（UTF-8 字节）**，单文件自包含、无 `src/href=http(s)://` 外链；两次构建 SHA-256 一致 |
| `docs/prototype/verify-iteration-2026-12-v14.cjs` | 由 v13 verify 复制：`FILE` 改 v14、首项版本锚点迁移到 v14（保留 v4–v13 层断言），保留全部 88 项行为断言（仅迁移选择器 / 版本文案，不改语义），尾部「全程无运行时异常」前追加 7 个 check 块 = **95 项** |
| `docs/specs/PROTOTYPE-V14-2026-12.md` | 本文件 |
| `docs/README.md` | 仅更新文档索引行（按任务找文档 / specs 2026-12 落地稿 / prototype 校验与 HTML 表） |

### 2.1 联动点清单（逐条）

**C 命令面板与壳层**

- C1 底部信息条 `data-role="palette-foot"`：`data-role="palette-count"` 显示 `N 项结果`（按 `paletteEntries()` 与当前查询真实过滤计数），右侧键盘提示 `↑↓ 选择 · Enter 运行 · Esc 关闭`；无结果空态 `.pal-empty` 内追加 `data-role="palette-clear"`「清空搜索」，点击清空 `state.paletteQuery` 与 `#palette-input`、重渲染并回焦输入框。
- Esc 行为：在 `#palette-input` 上以**捕获阶段**监听，输入有值时 `stopPropagation + preventDefault`、清空并保持焦点（不触发既有「有输入直接关闭」监听）；无值时放行给既有关闭逻辑。
- 焦点还原：`openPalette` 记录 `document.activeElement`，`closePalette` 在关闭后把焦点还给打开前元素（仍在 DOM 且可聚焦时）。
- C2 「添加供应商…」入口与 v13 N3 完全一致：命令面板动作跳 `providers` 独立页并打开添加抽屉；v14 未改 `paletteEntries` / `handleAction` 的该分支，verify 保留 N3 语义断言。
- C3 本页说明抽屉（`state.drawer.type === "page-help"`）的 `<aside>` 增加 `data-role="page-help-drawer"`；`role="dialog"` / `aria-modal="true"` 由既有抽屉模板提供，v14 不重复设置。
- C4 折叠侧栏（`state.sidebarCollapsed`）：`[data-act="toggle-sidebar"]` 设 `aria-expanded`（折叠 `false` / 展开 `true`）与 `aria-label`（`折叠侧栏` / `展开侧栏`）；`#sidebar .nav-item` 取 `.nav-label` 文本并拼接 `.nav-badge` 文本（如 `Agent 绑定（1 漂移）`）写入 `title` 与 `aria-label`。
- C5 版本锚点由构建期替换：侧栏 brand 隐藏标识 `v14 原型`、ver-row `v14 · 交互优化`、设置页 `v2026.12.22 · v14`、`<title>` 与命令面板设计说明版本；运行时层不重复写版本。

**G 网关账号池（包装 `v6PoolBody`，状态映射严格基于既有字段）**

- 筛选条 `data-role="v14-pool-filter"` 位于池表上方：搜索 `data-role="v14-pool-filter-input"`（按账号名 / UID，大小写不敏感，`input` 事件实时过滤）、状态下拉 `data-role="v14-pool-filter-status"`（全部 / 可选用 / 指定中 / 已排除 / 不可用）、计数 `data-role="v14-pool-filter-count"`（`显示 X / Y 个账号`）、清除 `data-role="v14-pool-filter-clear"`。
- 状态分类 `v14PoolCategory(a)`：`state.poolExcluded.has(a.id)` → `excluded`；否则 `a.current` → `designated`；否则 `a.tone === "bad" || a.cooling` → `unavailable`；其余 `available`。
- 筛选只切 `tr.style.display`，**不删除 DOM 行**（v13 断言 `$$("[data-pool]").length === stdTotal` 把 `display:none` 行也计入）；0 可见行时在 `.tbl-wrap` 后插入 `data-role="v14-pool-filter-empty"`。
- 池表上方加 `data-role="v14-pool-scroll-hint"`（`← 左右滑动查看全部列 →`）；v14-style 给池表首列加 `position: sticky; left: 0` 背景，不改列宽 / 对齐，不破坏 v18/v13 既有池断言。

**P 供应商页 + 添加抽屉（先读真实 `drawerHtml` / `openPvAdd` / `pvFormHtml` / `pvSaveProvider`）**

- 预设搜索：在旧计数 chip `[data-role="pv-preset-count"]`（v13 断言文本 `78 条`，**保留不动**）之后追加独立元素 `data-role="v14-pv-preset-count"`，文本 `匹配 N / 76 条预设`（分母 `PROVIDER_PRESETS.length = 76`，随 `#pv-preset-search` 输入变化）。
- 0 结果：显示 `data-role="v14-pv-preset-empty"` 与按钮 `data-role="v14-pv-preset-custom"`（`改为自定义供应商`），点击走既有 `pvNewForm("custom-api")` 切到自定义表单。
- 添加抽屉底部：`data-role="v14-pv-form-progress"`（`必填项 X / Y 已填完`）与 `data-role="v14-pv-form-block-reason"`（列出缺失字段，如显示名 / 标识 / 合法 URL / OAuth 授权 / 独立端口）；保存按钮 `[data-act="pv-save"]` 同步 `aria-disabled` 与视觉态。**不使用原生 `disabled`**：v13 旧用例在空表单点保存期望触发内联校验，原生 disabled 会让 JSDOM `.click()` 不派发事件。

**A Agent 绑定（原型无独立「添加 Agent 抽屉」，绑定为 4 行内联表单，故落在行内表单 + 列表空态）**

- 每行目标 Agent / 供应商 / 模型下拉补 `aria-required="true"`；行内加 `data-role="v14-ag-form-target"` 目标标记、`data-role="v14-ag-form-missing"`（实时缺失字段，以 DOM 下拉实际值为准）与底部 `data-role="v14-ag-form-block-reason"` 可见阻断文本；应用按钮 `[data-act^="ag-apply|"]` 同步 `aria-disabled`（与既有 native disabled 计算一致）。
- 列表 0 行（`state.v14.agEmpty === true`）时，`v14EnhanceAgEmpty` 在 `render()` 后直接替换 `.ag-list` innerHTML：三步引导 `data-role="v14-ag-empty-steps"`、主按钮 `data-role="v14-ag-empty-add-btn"`（`添加 Agent 绑定`，走既有事件委托 + 包装后的 `handleAction`）、`data-role="v14-ag-target-preview-toggle"` / `data-role="v14-ag-target-preview"`（列出 `AGENT_TARGETS` 的名称 / 配置路径 / 检测状态）。
- `window.__v14.previewBindingsEmpty(true|false)` 置 `state.v14.agEmpty` 并 `render()`，用于验收临时切换；默认 `false`，页面恢复 4 行，不破坏 v13 断言。
- 实现注记：`VIEWS["agent-binding"]` 在脚本加载时已持有原 `viewAgentBindings` 函数引用，运行时重赋值全局函数不生效，故空态采用 render 后 DOM 增强而非包装视图函数。

**U 用量请求日志（活动表为 v12 层 `[data-role="v9-logs-table"]`，固定 9 列）**

- 工具栏在状态 / 应用 / 供应商 / 模型任一筛选激活时显示 `data-role="v14-usage-log-filter-summary"`（汇总当前筛选）与 `data-role="v14-usage-log-clear-filter"`（清除全部筛选）。
- 空态（`当前状态筛选下没有请求。`）在存在状态筛选时追加 `data-role="v14-usage-log-clear-status"`（清除状态筛选）。
- 日志行 `.v9-log-row` 补 `tabindex="0"`；Enter 打开 `state.drawer={type:"v9-req"}` 详情由 v12 层既有 keydown 监听提供，v14 不重写；固定 9 列与 v12 Q1 断言不变。

**S Agent 会话（v12 层 `v12AgentSessionsView` / `v12AsFiltered`，默认 5 条）**

- 列表头部显示 `data-role="v14-sessions-result-count"`（`N / M 条会话`，N 为过滤后、M 为 `V12_AS_SESSIONS.length`）。
- 搜索框 `#v12-as-search` 有值时显示 `data-role="v14-sessions-search-clear"`（`aria-label="清除会话搜索"`），点击清空并回焦；捕获阶段 Esc 在有值时清空（与 C1 同口径）。
- 空态 `[data-role="v12-as-nomatch"]` 内追加 `data-role="v14-sessions-empty-clear"`（`清除搜索与筛选`）；默认 5 条会话与 v12 断言不变。

**设计说明与页面帮助**

- 设计说明新增条目 **27 · v14 交互优化（2026-12-22）**，通过 `drawerHtml` 包装在条目 26 锚点前插入（N4 旧断言检查 26 置顶于 25 之前，27 位于 26 前不影响）。
- `V7_PAGE_HELP.providers` / `["agent-binding"]` / `gateway` / `sessions` 各 `.how.push(...)` 追加 v14 交互说明，**只增不删**，保留 v13 N4 依赖的关键词（`76 条` / `平台账号池` / `凭据存储`；`Claude Code` / `专用 Key` / `漂移`；`6 项子视图` / `左侧「连接」分组` / `供应商` / `Agent 绑定`）。

## 3. 验收（95 项）

- 基线：v13 `verify-iteration-2026-12-v13.cjs` → 88 / 88（v13 冻结文件未改，回归仍 88/88）。
- v14：`node docs/prototype/verify-iteration-2026-12-v14.cjs` → **95 / 95 通过，退出码 0，全程无运行时异常**。
  - 迁移保留 88 项：首项 check 版本锚点迁移到 v14（body / brand / title / ver-row / 隐藏标识 / 设置行 / 命令面板版本 + v14 style/layer/`__v14`/条目 27 断言，同时保留 v4–v13 层断言）；其余 87 项仅在必要时迁移选择器 / 版本文案，语义不变；`N3` 保持「添加供应商… 打开供应商页抽屉」语义。
  - 新增 7 个 check 块（均真实操作 DOM：`input` / `change` / `keydown` / `click`，非仅查字符串）：
    1. **`v14 · C1–C5`**：palette-foot 结果数与键盘提示、空态清空按钮真实清空并回焦、Esc 有输入先清空 / 无输入关闭、关闭后焦点还原、`添加供应商…` 跳供应商页并开抽屉、page-help 抽屉 `role="dialog"`/`aria-modal`/`data-role`、折叠 nav-item `title`/`aria-label`（含徽标计数）与 toggle `aria-expanded`/`aria-label`、版本行与 brand 为 v14。
    2. **`v14 · G1–G2`**：筛选条 / 搜索（按真实谓词复算期望行数与计数）/ 状态（可选用必有行、已排除逐行校验 `poolExcluded`，可为 0）/ 计数 / 清除 / 0 行空态 / 滑动提示 / 首列 sticky；筛选后 `[data-pool]` 行仍全部保留（display 切换）。
    3. **`v14 · P1–P2`**：预设计数 `匹配 N / 76 条预设` 随输入变化、0 结果空态 + `改为自定义供应商` 切表单、表单进度 `必填项 X / Y` 与缺失原因、保存按钮 `aria-disabled` 与状态一致。
    4. **`v14 · A1–A2`**：`previewBindingsEmpty(true)` 渲染三步 + 主按钮 + 目标预览（开关 `aria-expanded` 与显隐）、主按钮恢复 4 行、`previewBindingsEmpty(false)` 复原；行内表单 `aria-required`、清空供应商后缺失提示与阻断原因、保存 `aria-disabled`、恢复供应商 + 模型后缺失清空。
    5. **`v14 · U1–U2`**：筛选激活时汇总条与清除按钮、状态筛选空态清除按钮、日志行 `tabindex="0"` 与 Enter 打开 `v9-req` 详情抽屉；固定 9 列不变。
    6. **`v14 · S1–S2`**：`N / M 条会话` 计数、搜索清除按钮（aria-label）与点击 / Esc 清空、空态「清除搜索与筛选」；默认 5 条不变。
    7. **`v14 · X`**：`window.__v14.version === "v14"` 与 `previewBindingsEmpty` / `poolFilter` / `pvProgress` / `usageFilters` / `sessionsCount` helper 可用且返回正确结构。

## 4. 实施记录（2026-12-22）

1. 先读 `.tmp/v19-handoff/PLAN-V19.md` 与 v13 层 / 样式 / build / verify（头部 + helper + 尾部，其余 rg 定位）、`PROTOTYPE-V13-2026-12.md`、`docs/README.md`；基线 v13 verify 88/88。
2. 写 `v14-layer.js` / `v14-style.css` / `build-iteration-2026-12-v14.cjs`；build 首版用 `html.replace("</body>", tail + "</body>")`，字符串替换把替换串里的 `$$` 折叠、`$1` 当捕获组，导致内嵌 JS 出现重复 `const v14$`，JSDOM 报 `SyntaxError: Identifier 'v14$' has already been declared`；改为**函数替换器** `html.replace("</body>", () => tail + "</body>")` 后 5 个 script 块全部编译通过。
3. verify 由 v13 复制：`FILE` 改 v14、首项 check 迁移、尾部插入 7 组检查；首跑 90/95，逐项修复：
   - C3 抽屉正则原写 `/<aside class="drawer"/` 要求 class 后立即引号，实际模板为 `class="drawer wide"` → 改替换字面量 `<aside class="drawer`（不含闭合引号），并加 `state.drawer.type === "page-help"` 条件。
   - G 搜索断言原假设「按第一行 id 搜索只剩 1 行」，但 id 可能是公共子串（如 `jackey` 命中多行）→ 改为在页面内用真实谓词（name/id 大小写不敏感）复算期望可见行数；状态筛选改为先测 `available`（必有行）再测 `excluded`（可为 0，逐行校验 `state.poolExcluded.has(id)`）。
   - U 循环把裸 `data-act` 值传给 `click()`（click 要 CSS 选择器）报 `Invalid selector v10-agent|all` → 改 `click('[data-act="' + act + '"]')`。
   - A1 初版包装全局 `viewAgentBindings` 无效（`VIEWS["agent-binding"]` 加载时已持有原引用）→ 改为 render 包装后 `v14EnhanceAgEmpty()` 直接替换 `.ag-list` innerHTML。
   - A2 恢复断言失败根因：完整套件先跑过 v13 检查，首个有供应商的行可能是无模型列表的 `ollama-2`，恢复后合法缺「模型」；且缺失计算初版只读 `draft.model`，未反映模板自动选中的模型下拉值 → 缺失判定改为以 DOM 下拉 `value` 为准，测试选行改为「供应商 + 模型均非空」的行做清空 / 恢复闭环。
4. 幂等与自包含：连续两次 build 产出 SHA-256 一致（`53F8A1B1…B430`）；grep 确认无 `src/href=http(s)://`、无外部 `<script src>` / 样式表 / `url(http)`；verify 首项自包含断言通过。
5. 未做 Chrome 截图走查（本轮以 JSDOM 95 项行为校验为准）；视觉细节由 `v14-style.css` 类与既有 Rhea 主题 token 承接。

## 5. 已知偏差与遗留风险

- **A 域落点**：原型 v13 没有独立的「Agent 添加抽屉」，Agent 绑定是 4 行内联表单（`data-agent-provider` / `data-agent-model` / `ag-apply`）。任务书「添加抽屉加 aria-required / 缺失 / 阻断」按原型真实结构落为**行内表单字段** + 列表空态三步引导；生产 v4 若有独立添加向导，需在实现时把同一组 `aria-required` / 进度 / 阻断语义迁移过去。
- **P2 保存按钮不用原生 `disabled`**：仅 `aria-disabled` + CSS 视觉，点击链路保留以兼容 v13 空表单内联校验 toast；生产实现应在表单合法前真正禁用提交（原型为保留旧断言刻意不原生禁用）。
- **G 筛选仅隐藏行**：`display:none` 保留 DOM 以兼容 v13 池行数断言；首列 sticky 依赖 `.tbl-wrap` 横向滚动容器与背景色，极端窄屏下列宽 / 对齐未做逐列像素回归（未截图）。
- **U2 Enter 详情复用 v12 既有监听**：v14 只补 `tabindex="0"` 与筛选汇总，未重写键盘打开逻辑；若 v12 监听选择器变化需同步。
- **`__v14.previewBindingsEmpty` 为验收临时句柄**：切换后 `state.v14.agEmpty` 持久到下一次 `render()`，verify 在 A1 末尾显式复原 `false`；手动在控制台切换后需再调 `false` 恢复默认 4 行。
- 本轮只新增 / 修改 `docs/prototype/v14-*`、`docs/specs/PROTOTYPE-V14-2026-12.md`、`docs/README.md` 索引行与 `.tmp/v19-handoff/proto-v14-report.md`；未改 `src/**`、`scripts/check-scope-registry.cjs`、`scripts/scope-checks/**`、`crates/**/remote_readonly.rs`、`lock.rs`，未执行 git 写操作。

## 6. 构建与验证复现

```powershell
node docs/prototype/build-iteration-2026-12-v14.cjs   # 读冻结 v13 → 写 v14，可重复运行
node docs/prototype/verify-iteration-2026-12-v14.cjs  # 95 / 95 通过，退出码 0
```

- 产物：`docs/prototype/iteration-2026-12-v14.html`（1,188,527 B，13,916 行，单文件自包含）。
- SHA-256（两次构建一致）：`53F8A1B160D1E3EA6E670EDDABAA6C2B632C621F47BC593375EA96977244B430`。
