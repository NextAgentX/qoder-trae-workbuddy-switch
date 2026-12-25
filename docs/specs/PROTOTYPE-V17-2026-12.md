# 迭代原型 v17（2026-12）· 对齐当前 GUI

> 状态：**已废止** · 2026-12-25（手写对齐层与 `src/v4` 真实前端的视觉 / 组件结构不一致，已被 [`PROTOTYPE-GUI-1TO1-2026-12.md`](PROTOTYPE-GUI-1TO1-2026-12.md) 的真实前端单文件构建取代；文件保留作历史，§2 差异清单仍有参考价值）
> 原状态：已实施 · 2026-12-25 · 现行（v16 冻结不动；v17 = v16 全文 + v17 层）

关联：[`QUOTA-PAGE-REDESIGN-2026-12.md`](QUOTA-PAGE-REDESIGN-2026-12.md) · [`PROTOTYPE-V16-2026-12.md`](PROTOTYPE-V16-2026-12.md) · [`ITERATION-2026-12-FUNCTIONAL-LOGIC.md`](ITERATION-2026-12-FUNCTIONAL-LOGIC.md)（v4 设计稿，已被本文件「现状口径」替代）

## 1. 背景与对齐口径

v16 原型是 v4 → v16 一路设计叠加的结果；`src/v4` 的「当前 GUI」（V4 demo 模式）在这期间也演进过（cc-switch 三中心移植、会话管理、14 个 Agent 绑定目标等），两边在**功能结构**上明显分叉。

v17 只做一件事：**以当前 GUI 为准，把分叉的页面按真实实现重写**（不改额度页 —— v16 已按额度页重设计对齐）。

- 基准来源：`VITE_DEMO_MODE=1` 的 vite dev（`http://127.0.0.1:1420/v4/<dest>`），Chrome 无头抓取 13 个目的地 + 每页 `[role="tab"]` 全部页签的 `innerText` / 标题 / 按钮 / 表头（2026-12-25 抓取）。
- 判定「分叉」的门槛：页面的**信息结构**（tab / 分区 / 列表行 / 卡片字段 / 计数）与当前 GUI 不一致即重写；只有文案级差异的页记入 §5 残留。
- 原型内仍是演示数据（数量 / 名称 / 状态与当前 GUI demo 夹具一致）；不接真实后端。

## 2. 差异清单（v16 原型 ↔ 当前 GUI）

| # | 页面 | v16 原型（旧） | 当前 GUI（基准 = v17 现状） | v17 处理 |
|:--|:--|:--|:--|:--|
| F-01 | 侧栏 | 「Agent 绑定」；账号 `3 异常`；Agent 绑定 `1 漂移` | 「Agent」；账号 `2 异常` / 供应商 `1 停用` / 路由 `1 草稿` / 扩展 `1 待授权`；Agent 无徽标 | 改 NAV label + 重写 `badgeFor` |
| F-02 | 概览 | 无快捷操作；tile：临期 800 积分（qa-bot）、行动收件箱 5、扩展与安全 9 内置 · 1 第三方；收件箱 5 项；运行状态「Agent 插件 4 / 4」「网关平台池 WorkBuddy 17 · Trae 10 · Qoder 6」 | 快捷操作 5 按钮（每日签到 / 路由仿真 / 诊断包 / 自动化规则 / 命令面板）；tile：1,284 / 880 积分（4 个账号 · 最早 12/28）/ 6（共 8 项 · 6 待处理 · 2 已处理）/ 1 内置 · 1 外部；收件箱 8 项（临期积分 / 账号健康 / 今日签到 / 本地网关 / 插件目录 / 配置漂移 / 路由建议 / 插件授权）；运行状态：Agent 20 / 20 已打开、数据分区 6 个 Agent 提供 · 6 个分区、扩展 1 内置 · 1 外部（0 启用） | 重写 `VIEWS.overview` |
| F-03 | 账号 | 18 账号；按平台分组行（WorkBuddy · 国内版 7 / 国际版 8 / …）；指标：可用积分 / 健康分 / 风险标签 | 29 账号；6 个 scope 分组（wb-cn 8 / wb-global 8 / trae-cn 5 / trae-global 5 / qoder-cn 2 / qoder-global 1）；全部 29 / 正常 27 / 异常 2 / 临期 4；4 指标（可用积分 / 今日消耗 Token / 今日签到 / 风险标签）+ 5 客户端 chip（WB IDE CLI VSC JB）+ 当前 / 使用中 / 设为当前 / 签到 / 重新登录；批量签到 / 登录 / 卡片·表格 / 多选 / 更多（删除进回收站 · 保留 30 天） | 重写 `VIEWS.accounts`（状态筛选可点：27 / 2 / 4） |
| F-04 | 会话 | 「平台会话 ︱ Agent 会话」双 tab + 导出 Markdown + 缓存暖度 / 续跑 / 换号影响 | 统一会话列表：全部应用 7 · 搜索 · 按时间 / 按项目 · 索引状态未知 · 7 条 · 刷新 / 更多；时间分组 今天 / 昨天 / 本周 / 本月；行 = 应用 logo + 标题 + 「最后：…」+ 时间 | 重写 `VIEWS.sessions`（按时间 / 按项目可切） |
| F-05 | 配置与接入 | 平台分区（WorkBuddy / Trae / Qoder / 通用能力）：账号与登录 / 客户端 / CLI / 端口与网络 … | 4 tab：MCP 服务器 / Skills / 插件 / 通用能力（cc-switch 三中心移植后的形态）：MCP 3 服务器 × 17 客户端矩阵；Skills 已安装 2（pdf / skill-creator）+ 发现 / skills.sh / 备份与存储；插件 7 客户端（Claude Code…Antigravity）+ 已安装 2 / 发现 2 / 市场 2；通用能力 项目配置 / 客户端接入 / 内容库 / 预设包 + 未绑定项目 + 控制面持久化说明 | 重写 `VIEWS.config`（4 tab 可切、Skills 子 tab 可切） |
| F-06 | 扩展 | 「平台即 Agent 插件」6 张卡（7 个账号 / 8 个分区 / 3 个页面 …）+ 14 接入行 + 功能插件 9 条 + 权限与授权 / 运行时与 Manifest | Agent 插件 20 张卡（功能集 chips：2API 签到 额度 配置 自动化 隐私 用量；WorkBuddy 16 个账号 · 3 个分区 · 1 个页面；12 个提供 2API · 5 个支持签到；14 接入型带 2API 已接通 / 待接线 与说明）+ 功能插件 11 条（按用途：全部 11 / 页面 2 / 接入与协议 6 / 路由与隐私 2 / 工具与导出 1） | 重写 `VIEWS.plugins`（2 tab + 用途筛选可点） |
| F-07 | Agent 绑定 | 已绑定 2 / 4 · 漂移 1；4 行内联绑定编辑器 | 已绑定 0 / 14 空态（「还没有 Agent 绑定」+ 三步 + 查看可绑定目标 (14)）+ 真实写入口径说明（①②③④）+ 添加绑定 / 校验全部 / 刷新 | 重写 `VIEWS["agent-binding"]`（目标 14 可展开） |
| F-08 | 供应商 | 6 providers 含 OAuth 项；账号池只读 5 命名空间 | 5 / 6 启用 · API Key 6 · OAuth 0；Agent 账号池只读 4 个命名空间（wb-cn / trae-cn / qoder-cn / doubao）；Agent 绑定 0 / 14；独立端口 1 个；6 卡（DeepSeek / OpenAI / Anthropic / SiliconFlow / 本机 Ollama 已停用 / OpenRouter 独立端口 :57893）每卡带测试连接 / 拉取模型 / **SSE 流检查** / 编辑 / 删除 | 重写 `VIEWS.providers` |

## 3. v17 层怎么搭

- `docs/prototype/v17-layer.js`（约 740 行，IIFE）：`state.v17` 保存各页 tab 状态（`configTab / skillsSub / pluginsSub / fnUse / sessionsTab / bindTargets / accState`）；重写 7 个 `VIEWS.*`；包一层 `handleAction` 处理 `v17-config-tab|…`、`v17-skills-sub|…`、`v17-plugins-tab|…`、`v17-fn-use|…`、`v17-sess-tab|…`、`v17-bind-targets`、`v17-bind-add`、`v17-acc-state|…`；`window.__v17` 暴露 `state / reset / set / plugins / bindingTargets / providers / accounts`。
- `docs/prototype/v17-style.css`：只补 `.v17-*` 布局辅助类（账号 4 指标 / 客户端 chip / scope 分组头、会话列表行、MCP 矩阵格、插件卡、Agent 绑定空态、供应商卡）。
- `docs/prototype/build-iteration-2026-12-v17.cjs`：v16（冻结）→ v17 幂等生成（6 处版本锚点 + `</body>` 前追加 `<style id="v17-style">` / `<script id="v17-layer">`）。
- 产物 `docs/prototype/iteration-2026-12-v17.html`：**16,748 行 / 1,355 KB**，SHA-256 `0CB41626E92AE13E3F057709DD360500E49A5508A9DAAE096064E640673A1E1B`，两次构建 SHA 一致。
- 未改动的页面：额度（v16，已对齐）、路由（文本核对一致）、网关 / 自动化 / 隐私与安全 / 设置（见 §5 残留）。

## 4. 验收（`verify-iteration-2026-12-v17.cjs`，10 项全过）

| 项 | 断言 |
|:--|:--|
| V17-A | 版本与自包含：零 jsdom 异常 · `data-prototype-version=v17` · 标题 / 侧栏 ver-row / 设置页 / 设计说明 v17 · v17 style+layer · `__v16` 与 `__v17` 句柄 · 无外链 |
| V17-B | 侧栏：Agent 绑定 → Agent · 徽标 2 异常 / 1 停用 / 1 草稿 / 1 待授权 · 无漂移徽标 / 无 3 异常 |
| V17-C | 概览：快捷操作 5 按钮 · 4 tile（1,284 / 880 · 4 个账号 / 6 · 共 8 项 / 1 内置 · 1 外部）· 收件箱 8 项 · 运行状态 20/20 · 6 个 Agent 提供 · 6 个分区 · 1 内置 · 1 外部（0 启用） |
| V17-D | 账号：29 卡 · 6 个 scope 分组 · 4 指标 + 5 客户端 chip · 筛选 27 / 2 / 4（点 异常 → 2 卡、临期 → 4 卡、全部 → 29 卡） |
| V17-E | 会话：全部应用 7 · 按时间 4 组 7 行（今天 / 昨天 / 本周 / 本月）· 切按项目 `data-view=project` · 行带「最后：」 |
| V17-F | 配置与接入：4 tab 文案 · MCP 3 服务器 + 17 客户端 · Skills 2 行 + 4 子 tab + 发现 my-local-skill · 插件 7 客户端 + 2 行 · 通用能力 4 子 tab + 未绑定项目 |
| V17-G | 扩展：Agent 插件 20 卡（名字 / 16 个账号 · 3 个分区 · 1 个页面）· 功能插件 11 · 用途 11 / 2 / 6 · 点「页面」→ 2 条、接入与协议 → 6 条 |
| V17-H | Agent 绑定：0 / 14 空态 · 三步 · 可绑定目标 14 · 真实写入口径说明 · 添加绑定 toast 不抛错 |
| V17-I | 供应商：4 tile · 6 卡（启用 / 停用两态）· 6 个 SSE 流检查 · 账号池只读 4 命名空间 wb-cn / trae-cn / qoder-cn / doubao |
| V17-J | 回归 smoke：v16 额度页 3 tab 仍可用（`__v16.goTab("usage")`）· 网关 / 路由 / 自动化 / 隐私 / 设置仍渲染 · `__v17.reset()` 回概览 |

> v15 的 109 项 / v16 的 17 项验收各自以对应 HTML 为基线，不迁移到 v17。

## 5. 已知残留（本轮未动，属文案 / 跨页计数级）

- **网关**：6 子 tab 与 v16 相同；网关概览的跨页计数仍是 v16 版（「Agent 绑定 2 / 4 · 1 个漂移」≠ 当前 GUI 的 0 / 14；供应商 5 / 6 一致）；当前 GUI 多的「模型目录与探测 / 路由与中间件 / 策略 ↔ 网关数据面对账」区块未补。
- **自动化**：当前 GUI 的 Agent 分区有 3 个 tab（计划任务 / 签到与积分 / **通知中心**）与「最近运行」块；v16 为 2 tab。
- **隐私与安全**：当前 GUI 的通用能力有 6 个分区（隐私遮罩 / 审计 / 诊断包 / 出站监视 / 同步与远程 / 危险操作），第三 tab 叫「清除缓存」；v16 是旧结构（存储与缓存）。
- **设置**：文案级差异（「支持 Buddy Switch」与「边界说明」措辞）。
- **路由**：结构一致（4 tab + 4 条规则），未改。

以上残留需要时按同一方式在 v18 层处理。

## 6. 截图走查（Chrome 无头，2026-12-25）

12 个状态（概览 / 账号 / 会话 / 配置 × 4 tab / 扩展 × 2 tab / Agent 绑定+目标展开 / 供应商 / 额度回归）逐张看过，修 2 处：Agent 绑定空态「添加绑定」按钮与三步列表并列（改为 `.v17-bind-cta` 独立一行、步骤块 `width:max-content` 居中）；MCP 同步列重复的假文案（删除）。