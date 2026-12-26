# 迭代原型 v15（2026-12）：v20 交互深化（模态栈 / 未保存确认 / 池三态 / 可搜索绑定 / 嵌套表单 / 重试 / 删除抽屉 / 无障碍地基）

> 状态：现行（2026-12-23）
>
> 关联：`docs/prototype/iteration-2026-12-v15.html`（原型，单文件自包含）· `docs/prototype/verify-iteration-2026-12-v15.cjs`（JSDOM 行为校验 **109 项**）· `docs/prototype/build-iteration-2026-12-v15.cjs`（幂等 build）· `docs/prototype/v15-style.css` / `docs/prototype/v15-layer.js`（v15 层源文件）· 基线 [`iteration-2026-12-v14.html`](../prototype/iteration-2026-12-v14.html)（冻结，含 v13+v14 全部层）· [`PROTOTYPE-V14-2026-12.md`](PROTOTYPE-V14-2026-12.md) · 本轮方案 `.tmp/v20-handoff/PLAN-V20.md`「原型 v15」节。

## 1. 用户要求与解读

在 v14 原型（已含 v13+v14 全部交互层）之上，按 v20 桌面控制台交互深化要求补齐一组**可点、可键盘、可被 JSDOM 断言**的模态 / 表单 / 状态 / 无障碍行为（方案见 `.tmp/v20-handoff/PLAN-V20.md`「原型 v15」节第 2 条）：

- **模态栈与焦点**：抽屉 / 浮层打开时 ⌘K（⌘B）不得叠开命令面板；背景滚动锁（`body.v15-modal-open` + `overflow:hidden`）；backdrop 阻断点击；统一捕获阶段 Tab 焦点陷阱、Esc 栈顶关闭、关闭后还焦触发按钮。
- **未保存改动离开确认**：Agent 绑定草稿（目标 / 供应商 / 模型 / 备注）与供应商添加表单（pv 表单步）在 dirty 时关闭抽屉 / 点 backdrop / Esc，弹「继续编辑 / 放弃修改」确认；干净草稿不弹。
- **账号池三态 + 禁用确认**：演示状态条切换 ready / loading / error / forbidden；loading 骨架 `aria-busy`、error `role="alert"` + 重试、forbidden 文字说明且无写操作；每行「禁用」打开确认抽屉，确认才写 `state.poolExcluded` 并记录调用、toast。
- **Agent 绑定可搜索 Combobox**：14 个 client 型目标（前 4 个可绑定、后 10 个仅用量 `aria-disabled`），支持输入过滤、↑↓ / Enter / Esc 键盘、空态 + 清除、点击禁用项不写草稿。
- **绑定内原地嵌套添加供应商**：绑定抽屉内「＋ 添加供应商」打开 body 级嵌套浮层，保存后写入 `state.providers` 并自动选中，绑定草稿（目标 / 模型 / 备注）不丢失；空表单保存给内联错误摘要，可取消。
- **请求明细失败重试**：失败请求抽屉注入重试条，点击进入 loading（按钮 `disabled` + `aria-busy`），约 500ms 后成功态文字，原始错误明细保留。
- **会话删除确认抽屉**：Agent 会话阅读器新增「抽屉确认删除」入口，复用 v12 删除动作；取消不删、确认才删一条并 toast。
- **校验与提交反馈**：绑定提交失败时错误摘要可聚焦（`role="alert"` + `tabindex="-1"`）、每条链接聚焦对应字段、字段 `aria-invalid` + `aria-describedby`；提交中才禁用保存按钮（`aria-busy`），初始不预禁用。
- **无障碍地基**：skip link 指向 `#main-content`、全局 `:focus-visible` ring、`--v15-z-*` 层级令牌表、`tabular-nums`、长 token `overflow-wrap:anywhere`、桌面 28px 热区、`prefers-reduced-motion`、toast 容器 `aria-live="polite"` + `role="status"` 且不抢焦点、状态文字化（非颜色唯一）、hover 与 focus-visible 等价反馈。

实现约束：沿用 v14 幂等构建器模式（读冻结基线 → 6 处版本锚点替换 → 在 `</body>` 前追加 `<style id="v15-style">` + `<script id="v15-layer">` → 写 v15）；v15 layer 只包装既有全局函数 / 在 `render()` 后做 DOM 增强 / 注册捕获阶段事件委托，不复制整页；**保留 v14 全部 95 项检查与行为锚点**，新增 14 个 V15 check；不改 `docs/prototype/demo-app.js`、`docs/prototype/buddy-switch-prototype.html`（`check-scope-registry` 直接读取）与 `src/**`；不执行任何 git 写操作、不碰他方在途文件。

技能依据：动手前读 `C:\Users\Jackey\.agents\skills\ui-ux-pro-max\SKILL.md`、`references/pro-rules.md`、`references/quick-reference.md`（§1–§3 / §5 / §7 / §8–§9），并运行 `scripts/search.py "<query>" --domain ux` 共 4 条本轮查询（原始结果存 `.tmp/v20-handoff/search-1..4-*.txt`）。`pro-rules.md` 的 44pt / safe-area 面向原生移动，桌面 web 不照搬；桌面热区按 quick-reference 的 WCAG 24px 下限与本原型 28px 取值，焦点 / 错误摘要 / 未保存守卫 / toast / z-index / 长 token / reduced-motion 等规则按 stack-agnostic 条目落地。

## 2. v14 → v15 变更清单

| 文件 | 变化 |
|:--|:--|
| `docs/prototype/v15-layer.js` | v15 层（IIFE，约 51,774 B / 47,203 字符）：模态栈 `v15TopLayer()`（overlay > palette > drawer）、捕获阶段 Tab 陷阱 / ⌘K 守卫 / Esc 栈顶（Combobox 先收列表 → 浮层 → dirty 抽屉）、`v15SyncScrollLock`；pv 与 ag 草稿 dirty 守卫（捕获 click 拦截 close-drawer / backdrop，弹 discard 确认，继续编辑 / 放弃）；池三态 `v15EnhancePool` + `v15-pool-disable` 确认抽屉；14 目标 Combobox（`V15_BIND_TARGETS` 派生自 `V10_AGENTS` kind=client，键盘 / 过滤 / 空态 / 禁用）；绑定抽屉 `v15-ag-binding`（错误摘要 + aria 契约 + 保存仅 submitting 禁用）；嵌套供应商浮层 `v15-nested-pv`；请求失败重试 `v15EnhanceReqRetry`（render 后 DOM 增强）；会话删除抽屉 `v15-session-delete`（复用 `v12-as-delete-confirm`）；全局增强（skip link、`#main-content`、`#toasts` aria-live、tnum/wrap 类、ag 新建按钮、会话抽屉入口）；`window.__v15` 验收句柄 |
| `docs/prototype/v15-style.css` | v15 样式（14,348 B / 13,477 字符，15 节）：`--v15-z-*` 层级令牌（sticky 5 / topbar 30 / popover 50 / drawer 60 / drawer-nested 80 / toast 90 / skip 200）、`:focus-visible` ring、skip link、28px 热区、`tabular-nums`、长 token `overflow-wrap:anywhere`、`body.v15-modal-open` 滚动锁、overlay / discard 浮层、错误摘要、Combobox、池三态骨架 / 错误 / 无权限、重试条、危险按钮、toast aria-live、`prefers-reduced-motion`、hover+focus 等价 |
| `docs/prototype/build-iteration-2026-12-v15.cjs` | 幂等 build（3,476 B）：读冻结 `iteration-2026-12-v14.html` → 6 处版本锚点替换（`<title>`、`body[data-prototype-version]`、设置页版本行、侧栏 `v15 原型`、侧栏 ver-row `v15 · 交互深化`、命令面板设计说明版本）→ 追加 v15 style/layer → 写 `iteration-2026-12-v15.html`；替换串使用函数替换器避免 `$` 转义折叠 |
| `docs/prototype/iteration-2026-12-v15.html` | 产物：**15,170 行 / 1,254,761 B（UTF-8 字节）**，单文件自包含、无 `src/href=http(s)://` 外链；两次构建 SHA-256 一致 |
| `docs/prototype/verify-iteration-2026-12-v15.cjs` | 由 v14 verify 复制（303,281 B）：`FILE` 改 v15、首项版本锚点迁移到 v15（保留 v4–v14 层断言并新增 v15 style/layer/`__v15`/条目 28/14 目标），C1–C5 中 v14 版本文案断言迁移到 v15，其余 90 项原样保留 = **95 项迁移**；尾部「全程无运行时异常」前追加 14 个 check 块 = **109 项** |
| `docs/specs/PROTOTYPE-V15-2026-12.md` | 本文件 |
| `docs/README.md` | 仅更新索引行（任务表新增 v15 行、`verify-*.cjs` 说明格追加 v15、`prototype/` 产物表新增 v15 html 行），不动其他内容 |

### 2.1 联动点清单（逐条对应 V15-01…14）

**模态栈 / 焦点 / 滚动锁（V15-02、V15-03）**

- `v15TopLayer()` 按 `overlay[data-v15-overlay]` > `#palette` > `#drawer-root .drawer` 识别栈顶；捕获阶段 Tab 监听在栈顶内做焦点环（`v15Focusables`），Shift+Tab 从首项环到末项、Tab 从末项环回首项。
- ⌘K / ⌘B 在 `v15TopLayer()` 非空时 `preventDefault + stopImmediatePropagation`，不叠开命令面板；抽屉打开时 `body.v15-modal-open` 锁滚动，关闭后解除。
- Esc 捕获顺序：Combobox 列表打开且焦点在输入框 → 先收列表（抑制 v7 还焦触发的 focusin 自动重开）；否则 body 级浮层（`data-v15-esc="close"`）→ 关闭；否则栈顶为抽屉且存在 dirty 上下文 → 弹放弃确认；干净抽屉放行给既有 v7 Esc 关闭。
- 关闭还焦：v7 自带还焦发生在 `renderDrawer` 阶段，而 v15 注入的入口按钮在 `render()` 后的 `v15Enhance` 才重建；v15 额外在入口点击时记录 `V.focusReturn` 选择器，`v15Enhance` 末尾在抽屉关闭且按钮重建后后置聚焦（V15-03 验证 Esc 关闭后焦点回到 `[data-role="v15-ag-new-btn"]`）。

**未保存改动离开确认（V15-04）**

- `v15DirtyContext()`：pv 表单步（`state.pv.step !== 1`）先 `pvSyncFromDom()` 再比对 `V.pvSnap`；ag 绑定抽屉比对 `JSON.stringify(V.agDraft)` 与 `V.agDraftSnap`。
- 捕获阶段 click 拦截抽屉内 `[data-act="close-drawer"]` 与 `.drawer-backdrop`，dirty 时 `stopImmediatePropagation` 并打开 `data-v15-overlay="discard"`（`role="alertdialog"` + `aria-modal="true"`，与应用 `DiscardConfirm` 对齐，v20 验收 B8 修订）；「继续编辑」关浮层并还焦、保留草稿，「放弃修改」清草稿 / `state.pv` 并关抽屉。干净草稿直接关闭不弹。

**账号池三态 + 禁用确认（V15-05）**

- `v15EnhancePool` 在池卡 `.card-head` 后注入 `data-role="v15-pool-state-bar"`（ready/loading/error/forbidden 四按钮 + `v15-pool-state-text`）；非 ready 态隐藏 `.tbl-wrap` / 筛选 / 网格 / 工具条并在表后注入 `v15-pool-state-panel`：loading 骨架 `aria-busy="true"`、error `role="alert"` + `v15-pool-retry`（先 loading 500ms 回 ready）、forbidden 文字说明且面板内无任何写操作按钮。
- ready 态逐行在 `td.nowrap` 注入 `data-role="v15-pool-disable-btn"`；点击开 `data-v15-drawer="pool-disable"` 确认抽屉，取消不记账，确认调 `v15PoolDisableConfirm` 写 `state.poolExcluded.add(id)`、`V.poolDisableCalls.push(id)` 并 toast。

**Agent 绑定 Combobox（V15-06）**

- `V15_BIND_TARGETS` 由 `V10_AGENTS` 中 `kind==="client"` 的 14 个目标派生，`bindable = features 含 "bind"`（前 4 个 claude/codex/opencode/dsh 可写，后 10 个仅用量）。
- 输入过滤（名称 / id / configPath / hint，大小写不敏感）、`role="combobox"` + `aria-expanded` / `aria-controls` / `aria-activedescendant`、↑↓ 循环高亮、Enter 选中可绑定项并收起、Esc 收起、空态 `v15-ag-target-empty` + 清除按钮；`aria-disabled="true"` 选项点击不写草稿。

**绑定内嵌套供应商（V15-07）**

- 绑定抽屉内 `v15-ag-add-provider-btn` 打开 `data-v15-overlay="nested-pv"` 浮层（不关闭底层绑定抽屉）；保存校验名称 / 标识 / URL 与标识格式 / 重名，失败在浮层内显示 `data-role="v15-np-error"` 摘要；成功 `state.providers.push(...)`、自动写入 `V.agDraft.providerId`、清空 model 待选、关浮层并 toast，绑定草稿目标 / 备注 / 新供应商均保留。

**请求失败重试（V15-08）**

- 失败请求抽屉（`state.drawer.type==="v9-req"` 且 `V.reqFail`）由 `v15EnhanceReqRetry` 在 render 后于错误信息后 / Tokens 段前插入 `data-role="v15-req-retry-box"`（DOM 增强，避免字符串注入在 v7 模板解析 / 局部更新中错位）；idle 为「重试请求」按钮，loading 为 `disabled aria-busy` 按钮 + 状态文字，ok 为成功 chip + 「重试成功…」文字；重试不删除 `[data-role="v9-req-error"]` 原始明细。

**会话删除抽屉（V15-09）**

- `v15EnhanceSessionDelete` 在 Agent 会话阅读器注入 `data-role="v15-as-delete-drawer-btn"`；点击开 `data-v15-drawer="session-delete"`（说明不可恢复），取消关抽屉且 `__v12.sessions.length` 不变，确认复用 `handleAction("v12-as-delete-confirm")` 删除一条并 toast。v14 既有内联二次确认流程保留，v15 仅新增抽屉入口。

**校验摘要 / 提交态（V15-10、V15-11）**

- 绑定提交失败：`v15AgSave` 汇总 `V.agErrors`，抽屉顶部渲染 `data-role="v15-ag-error-summary"`（`role="alert"` + `tabindex="-1"`），失败后聚焦摘要；每条 `data-v15-error-link` 点击聚焦对应字段（target/provider/model），字段 `aria-invalid` + `aria-describedby="v15-ag-err-*"`。
- 保存按钮初始 `disabled=false` 且无 `aria-disabled`；仅 `V.agSubmitting=true` 的提交窗口内 `disabled` + `aria-busy="true"`，约 450ms 成功后关抽屉、清草稿并 toast「绑定草稿已保存」。

**无障碍地基（V15-12、V15-13、V15-14）**

- skip link `.v15-skip-link` 指向 `#main-content`（main 带 `tabindex="-1"`）；全局 `:focus-visible` ring；`--v15-z-*` 七级令牌；数字列 `tabular-nums`；长 token `overflow-wrap:anywhere`；桌面控件 `min-height:28px`；`@media (prefers-reduced-motion: reduce)` 降级；`#toasts` 容器 `aria-live="polite"` + `role="status"`，toast 出现不抢焦点；池状态 / 无权限 / 加载均有文字（`role="status"` / `role="alert"`），`.v15-hover-focus:hover` 与 `:focus-visible` 等价反馈。

**设计说明**

- 设计说明抽屉新增条目 **28 · v15 交互深化（2026-12-23）**，通过 `drawerHtml` 包装在条目 27 锚点前插入（V15-01 断言 `28 · v15` 存在）。

## 3. 验收（109 项）

- 基线：v14 `verify-iteration-2026-12-v14.cjs` → 95 / 95（v14 冻结文件未改，回归仍 95/95）。
- v15：`node docs/prototype/verify-iteration-2026-12-v15.cjs` → **109 / 109 通过，退出码 0，全程无运行时异常**（最终输出存 `.tmp/v20-handoff/verify-v15-final.txt`）。
  - 迁移保留 **95 项**：首项 check 版本锚点迁移到 v15（body / brand / title / ver-row / 隐藏标识 / 设置行 / 命令面板版本 + v15 style/layer/`__v15`/条目 28/14 目标断言，同时保留 v4–v14 层断言）；C1–C5 中 v14 版本文案字面断言迁移到 v15，其余 90 项仅在必要时迁移选择器 / 版本文案，语义不变。
  - 新增 **14 个 check 块**（均真实操作 DOM：`input` / `change` / `keydown` / `click`，非仅查字符串）：
    1. **V15-01**：`__v15` 句柄 / v15 style·layer 内联 / skip link / `#main-content` / toast aria-live。
    2. **V15-02**：模态打开禁 ⌘K 叠开 + body 滚动锁 + 干净抽屉可关且解锁。
    3. **V15-03**：Shift+Tab / Tab 焦点环、Esc 关闭、关闭还焦触发按钮。
    4. **V15-04**：ag 草稿与 pv 表单 dirty 守卫，继续编辑保留 / 放弃清空。
    5. **V15-05**：池 loading/error/forbidden 三态 + 重试 + 禁用抽屉取消 / 确认记账与 `poolExcluded`。
    6. **V15-06**：14 目标 / 10 禁用 / 过滤 / 清除 / ↑↓ Enter / 空态 / 禁用项点击不写。
    7. **V15-07**：嵌套供应商保存不丢草稿 + 空表单错误摘要 + 取消。
    8. **V15-08**：失败重试 loading（disabled+aria-busy）→ ok 成功文字，错误明细保留。
    9. **V15-09**：会话删除抽屉取消不删 / 确认删一条 + toast。
    10. **V15-10**：错误摘要可聚焦 + role=alert + aria-describedby + 链接聚焦字段 + 再次失败聚焦摘要。
    11. **V15-11**：保存按钮初始不预禁用，提交中 disabled+aria-busy，完成关抽屉 toast。
    12. **V15-12**：skip / focus-visible / z-index 七令牌 / tabular / 换行 / 28px / reduced-motion / 滚动锁 CSS。
    13. **V15-13**：toast aria-live polite 且不抢焦点。
    14. **V15-14**：hover+focus 等价 + 池状态文字化（非颜色唯一）。
- `npm run check:proto -- v15`（`scripts/check-prototype-behaviors.cjs` 自动发现 `verify-*.cjs`）：**1 个套件全部通过**（109 / 109，约 24s），证明 v15 套件接入既有门禁入口。

## 4. 实施记录（2026-12-22 / 23）

1. 先读 `.tmp/v20-handoff/PLAN-V20.md`「原型 v15」节与 `.tmp/v20-handoff/SKILL-SEARCH.md`，读 ui-ux-pro-max 三文件并跑 4 条 `search.py --domain ux`（modal focus、unsaved guard、combobox、error summary），原始结果存 `.tmp/v20-handoff/search-1..4-*.txt`。
2. 沿用 v14 模式写 `v15-layer.js` / `v15-style.css` / `build-iteration-2026-12-v15.cjs`；build 从冻结 v14 重新生成，函数替换器追加 tail，重复构建 SHA 一致。
3. verify 由 v14 复制：`FILE` 改 v15、首项与 C1–C5 版本字面迁移、文末插入 14 组检查；首轮 101/109，逐项修复至 109/109：
   - **请求重试 DOM 不刷新**：初版用 `drawerHtml` 字符串注入重试条，v7 局部更新走 `<template>` 解析 + `ob.innerHTML = nb.innerHTML`，盒子在解析 / 替换链路中错位到 `.drawer-body` 外；改为 `v15EnhanceReqRetry` 在 `render()` 后用 DOM API 插入 / 更新盒子，v7 每次局部重写 body 后由 enhance 重新注入，状态稳定。同时修复 `openFailedReq` 未置 `V.reqFail=true` 导致重试条不渲染。
   - **Combobox Esc 后又展开**：Esc 收列表 → `render()` → v7 把焦点还回新 input → `focusin` 自动展开；加 `agSuppressFocusOpen` 一次性抑制标志（Esc 与外部点击关闭路径共用），focusin 命中时消费。
   - **关闭还焦失败（V15-03）**：v15 入口按钮由 `v15EnhanceAgEntry` 在 base `renderView()` 之后注入，v7 自带还焦在 `renderDrawer` 阶段执行时新按钮尚未重建、旧节点已被 renderView 销毁；改为 v15 记录入口 `data-role` 选择器并在 `v15Enhance` 末尾（按钮重建后）后置聚焦。
   - **jsdom 节点失效（测试侧）**：focus / click 触发 render 后旧常量节点失效，V15-06 / V15-10 / V15-11 改为每次 render 后重新 `querySelector`；V15-03 click 前先 `focus()` 触发按钮；V15-04 预设搜索先输入 0 结果关键词再点自定义入口；V15-05 状态切换后重新查询 `pool-card`（`$` 辅助忽略第二参数，根内查询改用 `card.querySelector`）；V15-08 重试中按钮改查 `[data-role="v15-req-retry-box"] button[aria-busy="true"]`；V15-11 toast 断言对齐实际文案「已保存」。
4. 幂等与自包含：连续两次 build 产出 SHA-256 一致（`4C5F0ED3…E06D`）；verify 首项自包含断言通过；`check:proto -- v15` 退出码 0。
5. 未做 Playwright / 截图走查（本轮以 JSDOM 109 项行为校验为准）；PLAN-V20「D · 浏览器验证」由 Organizer 统一在浏览器走查与截图，视觉细节由 `v15-style.css` 类与既有 Rhea 主题 token 承接。

## 5. 已知偏差与遗留风险

- **基线取 v14 而非 PLAN 括号中的 v13**：PLAN 第 59 行写「从 v13 冻结基线构建 v15（沿用 v14 构建器模式：v13 → v15）」，但 v15 必须保留 v14 全部 95 项检查（含 v14-style/layer/`__v14`/设计条目 27 等 v14 层断言），若直接以 v13 为源只追加 v15 层，v14 层 7 项与内嵌 DOM 锚点会缺失。故按 v14 构建器**同构模式**以已冻结的 `iteration-2026-12-v14.html`（本身由 v13 + v14 层生成）为 SRC 追加 v15 层；v13→v14 迁移链保持原样可复现。此偏差已在 build 脚本头注释与本文件 §2 注明。
- **pv dirty 守卫与 v14 P2 兼容**：v14 P2 会在供应商表单填值后点关闭；v15 新增 dirty 守卫后该操作会先弹「放弃 / 继续」确认（守卫弹确认后其后无抽屉关闭断言），属预期的交互深化，未改 v14 断言语义。
- **会话删除保留 v14 旧内联确认**：v14 S3 的内联二次确认流程原样保留，v15 仅在阅读器新增「抽屉确认删除」入口（复用 `v12-as-delete-confirm`），两条路径并存；V15-09 在 v14 S3 之后运行，按剩余会话数断言（S3 后 4 条，V15-09 再删 1 条剩 3 条）。
- **桌面热区不取移动端 44pt**：ui-ux-pro-max `pro-rules.md` 的 44pt / safe-area 明确面向原生移动；桌面 web 按 quick-reference 的 WCAG 24px 下限，本原型统一取 28px 最小热区，未照搬移动端 safe-area。
- **重试为演示态**：`v15ReqRetry` 用 setTimeout 模拟 loading→ok，不发真实请求；成功态保留原始错误明细以演示「重试不丢上下文」。
- **`__v15` 为验收临时句柄**：`reset()` / `poolState()` / `setReqFail()` / `openFailedReq()` / `openAgBinding()` / `selectTarget()` / `setAgDraft()` 等供 verify 与控制台调试，手动切换后建议调 `window.__v15.reset()` 复原。
- 本轮只新增 / 修改 `docs/prototype/v15-*` 五文件、`docs/specs/PROTOTYPE-V15-2026-12.md`、`docs/README.md` 索引行与 `.tmp/v20-handoff/proto-v15-report.md`；未改 `docs/prototype/demo-app.js`、`docs/prototype/buddy-switch-prototype.html`、`src/**`、`scripts/**`、`crates/**`，未执行 git 写操作；工作树中其他 `M` / `??` 条目为并行 agent 在途改动，本轮未触碰。

## 6. 构建与验证复现

```powershell
node docs/prototype/build-iteration-2026-12-v15.cjs   # 读冻结 v14 → 写 v15，可重复运行
node docs/prototype/verify-iteration-2026-12-v15.cjs  # 109 / 109 通过，退出码 0
npm run check:proto -- v15                            # 经 check-prototype-behaviors 入口跑 v15 套件
```

- 产物：`docs/prototype/iteration-2026-12-v15.html`（1,254,761 B，15,170 行，单文件自包含）。
- SHA-256（两次构建一致）：`4C5F0ED3120AA23930EFB689F08D932E315FE93B4F7345530A36187F1FC0E06D`。
- 绝对路径：`D:\_03_WorkBuddy\workbuddy-switch\docs\prototype\iteration-2026-12-v15.html`。
