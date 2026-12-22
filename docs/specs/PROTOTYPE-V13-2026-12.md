# 迭代原型 v13（2026-12）：供应商 / Agent 绑定迁入左侧功能栏

> 状态：只读历史（原型迭代记录）
> 现行实现落点：src/v4/**（功能逻辑总览见 docs/specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md），本文描述的原型交互以冻结原型 docs/prototype/iteration-2026-12-*.html 为准

> 状态：现行（2026-12-19）
>
> 关联：`docs/prototype/iteration-2026-12-v13.html`（原型，单文件自包含）· `docs/prototype/verify-iteration-2026-12-v13.cjs`（JSDOM 行为校验 **88 项**）· `docs/prototype/build-iteration-2026-12-v13.cjs`（幂等 build）· `docs/prototype/v13-style.css` / `docs/prototype/v13-layer.js`（v13 层源文件）· 基线 [`iteration-2026-12-v12.html`](iteration-2026-12-v12.html)（冻结）· [`PROTOTYPE-V12-2026-12.md`](PROTOTYPE-V12-2026-12.md)

## 1. 用户要求与解读

用户批复（截图：v9 网关页红框圈住子导航「供应商」「Agent 绑定」，红箭头指向左侧侧栏）：
「**供应商和 agent 放到左侧功能栏，然后开始 1:1 按照原型实现所有功能和 UI、UX。多 agent 并行处理**」。

- 信息架构调整：`供应商`、`Agent 绑定` 不再是统一网关页的子导航，改为左侧功能栏「连接」分组的独立入口；
- 统一网关子导航 8 → 6 项：概览 / 命名空间 / 密钥 / 模型目录 / 账号池 / 请求日志；
- 第二步：`src/v4` 按 v13 原型 1:1 实现（另见 `docs/specs/V4-PROTOTYPE-V13-ALIGN-2026-12.md` 或本轮实施记录）。

## 2. v12 → v13 变更清单

| 文件 | 变化 |
|:--|:--|
| `docs/prototype/v13-layer.js` | v13 层：左侧 NAV「连接」插入 `{id:"providers",label:"供应商"}`、`{id:"agent-binding",label:"Agent 绑定"}`（新图标 `ICON.providers` 包裹盒 / `ICON["agent-binding"]` 插头）；`V7_GW_SECS` 移除 `u-prov` / `u-agents`；新增 `VIEWS.providers` / `VIEWS["agent-binding"]`（`pageHead` + 原 `viewProviders()` / `viewAgentBindings()` 内容）；`V7_PAGE_HELP.providers` / `V7_PAGE_HELP["agent-binding"]` 两篇本页说明，`V7_PAGE_HELP.gateway` 改写为 6 项并写明供应商 / Agent 绑定已迁到左侧「连接」；视图输出统一改写 `data-act="gw-sub|u-prov"` → `nav|providers`、`gw-sub|u-agents` → `nav|agent-binding`；`handleAction` 包装（旧 `gw-sub|u-prov|u-agents` 归一；`pv-add` 直接停在 供应商 独立页；`pvSaveProvider` 从 Agent 行添加保存后回 `agent-binding` 独立页）；`paletteEntries` 包装（`添加供应商…` / `打开供应商列表` / `打开 Agent 绑定` 副标题改 供应商 · 供给端 / Agent 绑定 · 需求端，跳独立页；NAV 变更后自动出现「跳转到供应商 / 跳转到Agent 绑定」）；`badgeFor` 包装（`agent-binding` 显示漂移数如 `1 漂移`；`providers` 显示停用数如 `1 停用`）；设计说明条目 **26 · v13 供应商 / Agent 绑定迁入左侧功能栏（2026-12-19）**置顶于 25 之前；`window.__v13` 调试句柄；层末 `render()` 首屏重渲染（层加载前侧栏已用旧 NAV 渲染） |
| `docs/prototype/v13-style.css` | 少量导航图标 / 徽标细节 |
| `docs/prototype/build-iteration-2026-12-v13.cjs` | 幂等 build：读冻结 v12 → 版本锚点迁移（6 处：`<title>`、`body[data-prototype-version="v13"]`、设置页版本行 `v2026.12.19 · v13`、`v13 原型` 隐藏标识、侧栏 ver-row `v13 · 侧栏迁入`、命令面板 设计说明 v13）→ 追加 `<style id="v13-style">` + `<script id="v13-layer">` → 写 v13 |
| `docs/prototype/iteration-2026-12-v13.html` | 产物：**13,076 行 / 1,120 KB**，单文件自包含无外链；SHA-256 两次构建一致 |
| `docs/prototype/verify-iteration-2026-12-v13.cjs` | v12 的 83 项锚点迁移 + 5 项新增 = **88 项** |
| `docs/README.md` | 按任务找文档 + specs 表 + prototype 表新增 v13 行（v12 标已冻结） |

### 2.1 联动点清单（逐条）

- 侧栏：`连接` 分组 = 网关 / 供应商 / Agent 绑定 / 路由；4 组共 12 目的地 + 设置 = 13 `.nav-item`；`nav|providers` / `nav|agent-binding` 高亮 `active` + `aria-current="page"`；徽标 供应商 `1 停用`（`state.providers` 停用数）/ Agent 绑定 `1 漂移`（`AGENT_TARGETS` drifted 数，动态计算）。
- 网关子导航：`V7_GW_SECS` 6 项；`viewGateway` 对 `gwSub` 不在 6 项内时回落 `u-ov`（旧 `u-prov` / `u-agents` 自动归一）。
- 网关概览「供给侧 · 供应商与 Agent 绑定」快捷卡：统计数字不变（5 / 6 已启用、2 / 4 已绑定、5 个平台账号池命名空间），两个入口 `data-act` 改为 `nav|providers` / `nav|agent-binding`。
- 供应商页「平台账号池 · 只读」脚注「去 Agent 绑定 →」：`nav|agent-binding`。
- 命令面板：页面组自动多出「跳转到供应商」「跳转到Agent 绑定」（来自 NAV）；动作组三个入口的 `run` 改写跳独立页，副标题改「供应商 · 供给端」「Agent 绑定 · 需求端」。
- `state.dest`：新增合法值 `providers` / `agent-binding`；`data-act`：无 `gw-sub|u-prov` / `gw-sub|u-agents` 输出。
- 旧动作兼容：`handleAction("gw-sub", "u-prov"|"u-agents")` → 独立页（N2 断言）。
- 本页说明：`providers`（title 供应商 · 76 条预设 / 平台账号池 / 凭据存储）、`agent-binding`（title Agent 绑定 · 四个受管 Agent / 专用 Key / 漂移）、`gateway`（6 项子视图 + 已迁侧栏说明）。
- 设计说明：条目 26 置顶（含 `nav|providers`、`6 项`、`1 停用` 等字样），25 及以前全部保留。
- 只读模式：`data-write` 拦截逻辑不变（`pv-add` 在只读下仍被拦，toast 不泄漏动作名）。

## 3. 验收（88 项）

- 基线：v12 `verify-iteration-2026-12-v12.cjs` → 83 / 83（v12 本体未改，回归仍 83/83）。
- v13：`node docs/prototype/verify-iteration-2026-12-v13.cjs` → **88 / 88 通过**。
  - 迁移 83 项：首项版本锚点 v12→v13 + v13 层断言；壳层 13 nav-item；v5「子导航 6 项 + 快捷卡入口改侧栏」；v7 UX-1 6 项子视图；术语扫描 13 页 + 网关 6 项；`V7_PAGES` 增 `providers` / `agent-binding`；「从 Agent 行添加供应商」回跳断言改 `dest === "agent-binding"`；命令面板「添加供应商…」断言 `h1 === "供应商"`；23 处 `click('[data-act="gw-sub|u-*"]')` 改用 `gwSub(id)` 辅助（不在网关页时先 `nav("gateway")`）。
  - 新增 5 项：**N1** 侧栏「连接」4 项顺序 + 两个独立页（页头 / 内容 / 高亮 / 徽标）；**N2** 网关 6 项 + `V7_GW_SECS` 6 + 旧 gwSub / 旧动作归一 + 快捷卡与脚注走侧栏；**N3** 命令面板跳转与动作；**N4** 三篇本页说明 + 设计说明条目 26 置顶；**X** `window.__v13` 句柄。
- `node scripts/check-scope-registry.cjs` → 340 passed / 0 failed。
- Chrome headless 截图走查：默认页 + 网关 / 供应商 / Agent 绑定 3 张关键页（`v13-shot-{gateway,providers,agent-binding}.png`，已人工确认：侧栏 工作台 4 + 连接 4 + 配置 2 + 安全与扩展 2 + 设置；供应商页有徽标「1 停用」与页头「连接 · 供应商」；Agent 绑定页有「1 漂移」与「已绑定 2 / 4 · 漂移 1」页头 chip）。

## 4. 实施记录（2026-12-19）

1. 写 `v13-layer.js` / `v13-style.css` / `build-iteration-2026-12-v13.cjs` → 首次构建 13,049 行；JSDOM 冒烟发现层加载前侧栏已用旧 NAV 渲染（新两项不出现）→ 层末补 `render()` → 13,076 行。
2. `verify-iteration-2026-12-v13.cjs` = 由 `verify-iteration-2026-12-v12.cjs` 复制 + 一次性脚本迁移 22 处锚点 + 末尾插入 5 项 v13 断言。
3. 首跑 79/88：`pv-add` / `pv-save` 走后 `viewGateway` 已把 `gwSub` 归一成 `u-ov`，`handleAction` 事后归一判定失效 → 改为 `pv-add` 预拦截直停 `providers` + 包装 `pvSaveProvider`（`afterTarget` 时回 `agent-binding`）→ 84/88。
4. 剩余 4 项：3 项因独立页无网关子导航条（`gwSub(id)` 辅助，23 处替换，helper 位置需在首个 `await check` 之前，避免 TDZ）→ 86/88。
5. 最后 1 项：v5 网关停止 check 里命令面板「供应商」第 1 项现为「跳转到供应商」，改为显式点「添加供应商…」项 → **88/88**。
6. 截图：`chrome --headless=new --window-size=1600,1000 --screenshot` 对 v13 + 注入 `click` 的临时副本（workspace 内，不入仓）抓 3 张关键页。

## 5. 已知偏差

- 供应商 / Agent 绑定独立页沿用原 v5 卡片内容（未重画）：本次只做入口迁移与页头 / 说明 / 徽标 / 联动的对齐。
- 设计说明旧条目 09–11 里「统一网关子导航」的表述仍为当时口径（历史条目不改写），v13 的新口径在条目 26 中说明。
- 截图仅 3 张关键页 + 默认页，未做 18 页全量走查。
- **账号页 `add-account` 抽屉（2026-12-21，用户指示，优先于冻结原型）**：原型 v13 的添加账号是「所属平台」下拉选择；生产 v4 按用户原话「账号功能中，点进登录就列出所有支持的agent的logo供选择，点击后再弹登录方式等」改为两步式登录选择器——第 1 步列出 6 个账号型 Agent（WorkBuddy / Trae / Qoder / 豆包 / Loomy / 小浣熊）官方 logo 瓦片（关闭插件仍列出并置灰），第 2 步再选区域 / 作用域、登录方式（浏览器 OAuth / refresh token·cookie / 导入已有凭据文件）、账号标识并测通 / 保存；账号页顶栏主按钮文案由「添加账号」改为「登录」（`data-act="open-add-account"` 等钩子保留）。**真实模式同样在同一个抽屉内完成**：第 2 步按所选 Agent 渲染 `src/v4/features/accounts/login/` 下的真实登录组件（WorkBuddy：OAuth / 粘贴凭据 / 本机导入；Trae：OAuth + 手工回调 / 粘贴 JWT / 本机导入；Qoder：设备授权 / PAT / 本机导入；豆包 / Loomy / 小浣熊：应用内登录或短信 / 网页授权 / 粘贴凭据 / 本机导入），不再跳转旧版 `/aggregate`；账号页「重新登录」也打开同一抽屉并预选 Agent / 作用域 / 账号标识。原型文件与 verify 脚本未改（仍 88/88），实现与证据见 `docs/history/review-2026-12-20.md` §14。

## 6. v4 实现口径 · 只剩统一网关（2026-12-21）

v13 的 UX-1（只保留统一网关）已落到生产 v4；v4 内不再保留旧网关类型与旧端口入口，冻结原型 `docs/prototype/**` 未改。

- **唯一网关入口**：`src/v4/store.ts` 删除 `gwType`（不再有 独立 / 统一 切换）；`GatewayPage` 固定 6 项子视图 `u-ov` 概览 / `u-ns` 命名空间 / `u-keys` 密钥 / `u-models` 模型目录 / `u-pool` 账号池 / `logs` 请求日志，默认 `u-ov`，旧子视图 id 归一映射到这 6 项。
- **真实模式数据源**：网关状态 / 配置 / 启停走 `get_unified_gateway_config` / `save_unified_gateway_config`；密钥列表、创建、吊销、恢复走 `list_unified_api_keys` / `create_unified_api_key` / `revoke_unified_api_key` / `restore_unified_api_key`；账号池走 `unified_gateway_pool_overview`（只读汇总）。模型目录仍按平台维度读取各自模型接口（WorkBuddy 快照 + Trae / Qoder 模型表，保留详细列与 WorkBuddy 限流探测矩阵）；请求日志由统一聚合命令 `get_unified_gateway_logs`（WB / Trae / Qoder 三产品日志环按 `ts` 倒序合并，server 侧 `GET /api/unified-gateway/logs` 同源）提供，legacy `get_gateway_logs` 仅保留给旧概览页 / 旧伴生页，v4 日志子视图与概览今日统计不再只读 WB 单环。
- **壳层状态一致**：新增 `src/v4/features/gateway/unified-runtime.ts` 作为统一网关运行时快照的唯一共享源（in-flight 合并），`V4App` 侧栏、顶栏运行胶囊、`OverviewPage` 本地网关卡与 `GatewayPage` 页头共用；端口恒取统一网关配置（演示/真实均为 `57892`），壳层不再读取旧 `gateway_status` 的端口 / 运行态。
- **模型目录**：平台 Seg 仍为 WorkBuddy / Trae / Qoder；各平台均渲染「模型表 + 平台作用域降级链（`FallbackEditorCard`）」，只有 WorkBuddy 额外渲染限流探测矩阵；Qoder 标签额外并入旧 Qoder 页的限额护栏 `QoderQuotaGuardCard`（`qoder_gateway_quota` 读 + `save_qoder_gateway_config` 合并保存，与统一网关 Qoder 命名空间共用同一 quota 运行态，不另起存储）。
- **文案与端口清理**：`src/v4` 内已无「独立网关」、`gwType`、`gw-type`、`gw-platform` 与旧端口 `57890 / 57894 / 57895`；账号池演示数据按 v13 含豆包账号、不含 Loomy；请求日志移除「来源（统一 / 独立）」筛选，保留平台筛选与错误 / 换号 / 遮罩筛选。回归测试见 `src/v4/pages/__tests__/GatewayPage.unified.test.tsx`。