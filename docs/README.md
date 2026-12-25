# docs/ 文档地图

**这里是文档的唯一入口。** 找不到东西时先看这张表，不要靠翻目录。

`docs/` 按**生命周期**分区，不按文件类型：**会跟着代码一起改的**放 `specs/`，**改完就封存的**放 `history/`，**给使用者的**放 `guides/`。

| 目录 | 里面是什么 | 会不会更新 |
|:--|:--|:--|
| [`guides/`](guides/) | 怎么装、怎么开发、客户端怎么接网关 | 跟着版本更新 |
| [`policies/`](policies/) | 许可与免责声明（README 引用它们） | 极少 |
| [`specs/`](specs/) | 现行架构与决策：改代码前该读的依据 | **随代码一起改** |
| [`superpowers/specs/`](superpowers/specs/) | 已确认实现设计的短文档 | 随设计归档 |
| [`superpowers/plans/`](superpowers/plans/) | 经确认设计对应的分步实施计划 | 实施期间更新，完成后归档 |
| [`history/`](history/) | 已完结的一次性报告：审计、探针、外部调研、旧方案 | **只读，不再改** |
| [`prototype/`](prototype/) | 可点原型 + JSDOM 校验套件（门禁读这里的文件） | 新增交互先进这里 |
| [`releases/`](releases/) | 每版人工措辞的发布说明（`gen-release-notes.mjs` 约定路径） | 每版一篇 |
| [`images/`](images/) | README 与文档用的截图（浅/深两套）；`brand/logo.png` 是**图标生成源图**，`scripts/gen-icons.mjs` 默认读它 | 换 UI / 换 logo 时更新 |

---

## 按任务找文档

| 我要做的事 | 先读 |
|:--|:--|
| Linux 桌面「创建密钥」弹窗打不开 / 用浏览器管理 | [`guides/LINUX-WEBUI-FALLBACK.md`](guides/LINUX-WEBUI-FALLBACK.md) |
| 本地跑起来 / 出安装包 / 发版 | [`guides/DEVELOPMENT.md`](guides/DEVELOPMENT.md) |
| 用 Docker 部署服务端 | [`guides/DOCKER.md`](guides/DOCKER.md) |
| 服务器上没有客户端，怎么登录 / 能不能开网关 | [`specs/CLIENTLESS-AUTH-PLAN.md`](specs/CLIENTLESS-AUTH-PLAN.md) |
| 把 Codex / Claude Code / 其它客户端接到网关 | [`guides/GATEWAY-CLIENT-INTEGRATION.md`](guides/GATEWAY-CLIENT-INTEGRATION.md) |
| 改网关（路由 / 换号 / 错误信封 / 命名空间） | [`specs/UNIFIED-GATEWAY-ARCH.md`](specs/UNIFIED-GATEWAY-ARCH.md) + [`specs/P11-ARCH.md`](specs/P11-ARCH.md) + [`specs/P12-ARCH.md`](specs/P12-ARCH.md) |
| 账号在回复中途挂掉 / 想「静默换号」（issue #129） | [`specs/ACCOUNT-FAILOVER.md`](specs/ACCOUNT-FAILOVER.md)（对外错误形状契约 + 关闭态不变量 + 五条治理链路） |
| 排查「刷新后多久被吊销」/ 想暂停某账号的自动任务（issue #259） | [`specs/CREDENTIAL-HEALTH.md`](specs/CREDENTIAL-HEALTH.md)（凭据台账口径 + 账号级自动任务开关边界） |
| 网关「必须开着代理才能用」/ 上游 TLS 被掐断 / 要不要走 `HTTPS_PROXY` | [`specs/GATEWAY-UPSTREAM-NETWORK.md`](specs/GATEWAY-UPSTREAM-NETWORK.md) |
| 想按模型设默认思考档（`reasoning_effort`） | [`specs/GATEWAY-MODEL-EFFORT.md`](specs/GATEWAY-MODEL-EFFORT.md) |
| 改前端某个页面 | [`specs/PLAN.md`](specs/PLAN.md) 对应 §3.x + 该期 `P*-ARCH.md` |
| 给密钥设 token 配额 / 限制可访问账号（issue #76） | [`specs/KEY-PERMISSION-UI-DESIGN.md`](specs/KEY-PERMISSION-UI-DESIGN.md)（**已实现**：四条产品线的台账 / 命令 / 前端表 / 中继全部接通）+ [`prototype/key-permission-design.html`](prototype/key-permission-design.html)（可点设计稿） |
| 侧栏太占地方 / 想只看图标（折叠） | [`specs/SIDEBAR-COLLAPSE-DESIGN.md`](specs/SIDEBAR-COLLAPSE-DESIGN.md)（已落地）+ [`prototype/verify-sidebar-collapse.cjs`](prototype/verify-sidebar-collapse.cjs)（行为校验） |
| 侧栏品牌块图标与顶栏平台图标看混了（issue #75） | [`prototype/sidebar-brand-design.html`](prototype/sidebar-brand-design.html)（**已按方案 1 落地**：品牌块只留文字、折叠态整块隐藏，`AppIconMark` 已删） |
| 用量页要显示网关调用的明细（按模型 / 按账号） | [`specs/USAGE-GATEWAY-UI-REDESIGN.md`](specs/USAGE-GATEWAY-UI-REDESIGN.md)（交互与视觉，待拍板）+ [`specs/USAGE-GATEWAY-DETAIL-PLAN.md`](specs/USAGE-GATEWAY-DETAIL-PLAN.md)（数据契约与验收） |
| 用量页要显示缓存命中率（三平台 / 客户端 + 网关） | [`specs/CACHE-HIT-RATE-PLAN.md`](specs/CACHE-HIT-RATE-PLAN.md)（口径、探针、迁移与 UI） |
| 觉得额度页功能划分太乱 / 数据统计口径对不上，想改额度页 | [`specs/QUOTA-PAGE-REDESIGN-2026-12.md`](specs/QUOTA-PAGE-REDESIGN-2026-12.md)（诊断 F1–F12 / D1–D15 + 3 tab 目标 IA + 账本覆盖条 + 数据口径契约 + 分期验收 + §8 实施记录，**已落地 P0+P1+P2**）+ [`prototype/quota-page-redesign.html`](prototype/quota-page-redesign.html)（可交互验稿）+ [`specs/PROTOTYPE-V16-2026-12.md`](specs/PROTOTYPE-V16-2026-12.md) / [`prototype/iteration-2026-12-v16.html`](prototype/iteration-2026-12-v16.html)（正式迭代原型 v16：3 tab 额度页 + 账本覆盖条 + tab 头 KPI + 网关流水账本 + 独立账本明细，17 项验收）；现行迭代主原型 v17（对齐当前 GUI：概览 / 账号 / 会话 / 配置与接入 / 扩展 / Agent 绑定 / 供应商，额度页沿用 v16）见 [`specs/PROTOTYPE-V17-2026-12.md`](specs/PROTOTYPE-V17-2026-12.md) |
| 想看 Trae 插件对照审计 / 缓存 0 根因 | [`history/trae-plugin-audit-2026-12-07.md`](history/trae-plugin-audit-2026-12-07.md) |
| 想看 GitHub magpie 对照调研（可借鉴 / 可移植 / 如何超越） | [`history/reference-magpie-2026-12-17.md`](history/reference-magpie-2026-12-17.md)（只读历史） |
| Magpie 能力移植与插件化平台总体方案 / magpie 之外的品类痛点与拓展方向（待拍板） | [`specs/NEXT-DIRECTIONS-2026-12.md`](specs/NEXT-DIRECTIONS-2026-12.md)（总纲 + 来源台账）→ [`PHASE2-PLATFORM`](specs/NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md)（插件平台 v2、manifest v2、七类插件、WP-A～WP-I、S0–S4）+ [`PHASE2-EXPANSION`](specs/NEXT-DIRECTIONS-PHASE2-EXPANSION-2026-12.md)（痛点 Q1–Q12、拓展 X1–X10、合并排期、DP-1～DP-16） |
| 新增一个平台 / 产品线 | [`specs/P5-ARCH.md`](specs/P5-ARCH.md) + [`specs/UNIFIED-GATEWAY-ARCH.md`](specs/UNIFIED-GATEWAY-ARCH.md) §11 |
| 用词拿不准（region / scope / 作用域…） | [`specs/VOCABULARY.md`](specs/VOCABULARY.md)（**冻结，不许自创**） |
| 想知道某功能当初为什么这么做 | [`specs/DECISIONS.md`](specs/DECISIONS.md)（D1–D46） |
| 加新交互（先原型、后代码） | [`prototype/`](prototype/) → `index.html` 可直接打开 |
| 账号页「客户端限流」怎么和网关「限流探测」联动（同一份数据 + 两处入口） | [`prototype/limit-link-proto.html`](prototype/limit-link-proto.html)（可点设计稿，**已落地**）+ [`prototype/verify-limit-link.mjs`](prototype/verify-limit-link.mjs)（34 条行为校验）+ [`specs/MODEL-LIMIT-PROBE-PLAN.md`](specs/MODEL-LIMIT-PROBE-PLAN.md) §5.9（口径） |
| 想把「身份 / 账号生命周期 / 路由」并进一个运行时（**历史备选，已被部分取代**） | [`specs/UNIFIED-CONTROL-PLANE.md`](specs/UNIFIED-CONTROL-PLANE.md)（2026-12-18 复核：D-U1/U2/U3/U5 前提多被后续实现取代，仅作历史备选与决策溯源；现状见 [`UNIFIED-GATEWAY-ARCH.md`](specs/UNIFIED-GATEWAY-ARCH.md) 与 [`P5-ARCH.md`](specs/P5-ARCH.md)） |
| 查这版改了什么 | [`releases/`](releases/)（最新：[`v2026.12.210955`](releases/v2026.12.210955.md)） |
| 想规划下一阶段迭代方向 / 看 GitHub 同类项目启发 | [`specs/NEXT-DIRECTIONS-2026-12.md`](specs/NEXT-DIRECTIONS-2026-12.md)（总纲：定位、分期总览、附录 A GitHub 调研来源 G01–G16、来源→方向追溯矩阵）；分册：第一期 [PHASE1](specs/NEXT-DIRECTIONS-PHASE1-2026-12.md)（A–G/I1–I3 已落地）、第二期 [PLATFORM](specs/NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md) / [EXPANSION](specs/NEXT-DIRECTIONS-PHASE2-EXPANSION-2026-12.md)、第二波 [WAVE2](specs/NEXT-DIRECTIONS-WAVE2-2026-12.md)（H–M） |
| 查架构重构/优化审计、附录剩余缺口与本轮实施台账 | [`specs/REFACTOR-AUDIT-2026-12.md`](specs/REFACTOR-AUDIT-2026-12.md)（2026-12-18 复核：做/不做/改判、Wave 1 并行工作流与进度） |
| 二期能力进来后怎么重做交互 / 看新信息架构与可点原型 | [`specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md`](specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md)（**本次迭代功能逻辑总文档**：全部模块逻辑 / 状态模型 / 平台功能插件归属 / 横切规则 / 现状差距）+ [`prototype/iteration-2026-12-v4.html`](prototype/iteration-2026-12-v4.html)（v4 原型：去顶栏全局账号空间切换、页面默认聚合 + 页内平台筛选/分组/平台 tab、通用能力常驻、平台插件分组卡片、无整页占位，16 项验收）+ [`specs/INTERACTION-REDESIGN-2026-12.md`](specs/INTERACTION-REDESIGN-2026-12.md)（v3 三轴清晰的账号控制台：账号空间 / 工作区自动跟随 / 扩展，三轴说明抽屉，4 组 10 目的地，解释 / 授权 / 只读原语，IR-1～IR-4 分期，IDP-1～IDP-10）+ [`prototype/interaction-redesign-2026-12.html`](prototype/interaction-redesign-2026-12.html)（可点原型 v3）+ [`prototype/verify-interaction-redesign.cjs`](prototype/verify-interaction-redesign.cjs)（31 项行为校验） |
| 跑 `doctor` 体检 / 排查「切换报成功但实际没成」/ 管理面鉴权 | [`specs/HEALTH-DOCTOR-PLAN.md`](specs/HEALTH-DOCTOR-PLAN.md) |
| 觉得 v6 原型交互乱 / 想先看交互体验优化方案 → 新版 v7 原型 | [`specs/PROTOTYPE-UX-CLEANUP-2026-12.md`](specs/PROTOTYPE-UX-CLEANUP-2026-12.md)（针对 `prototype/iteration-2026-12-v6.html` 的 UX 诊断 + 整理方案 + **§9 实施记录**：规格层剥离、一页一主轴、控件四类四形、10 处交互缺陷与 F1–F8 修复、逐页结构与文案对照、验收锚点迁移；**UX-1 只保留统一网关、UX-2～UX-6 按推荐 A 已全部拍板并落地**）+ [`prototype/iteration-2026-12-v7.html`](prototype/iteration-2026-12-v7.html)（**v7 优化版原型**）+ [`prototype/verify-iteration-2026-12-v7.cjs`](prototype/verify-iteration-2026-12-v7.cjs)（53 项行为校验全过） |
| 觉得 v7 还是乱 / 想把新增迭代与旧内容融合、平台全部作为可开关的插件 | [`specs/PROTOTYPE-FUSION-V8-2026-12.md`](specs/PROTOTYPE-FUSION-V8-2026-12.md)（**v7 → v8 融合重构 + 平台插件开关方案（已实施）**：四类乱因复核、三原则、平台即插件模型与开关全站联动矩阵、统一页面骨架 / 组件 / 文案规则、11 页逐页改法、验收锚点迁移 + 8 项开关断言、UX-7～UX-12 拍板清单；**§10 实施记录**：落地方式、平台插件模型、逐页对照、走查修正）+ [`prototype/iteration-2026-12-v8.html`](prototype/iteration-2026-12-v8.html)（**v8 融合版原型**）+ [`prototype/verify-iteration-2026-12-v8.cjs`](prototype/verify-iteration-2026-12-v8.cjs)（57 项行为校验全过；v7 冻结） |
| 额度要统计所有 Agent 的用量 / 把 cc-switch 的 Agent 用量功能移植进来 | [`specs/PROTOTYPE-USAGE-STATS-V9-2026-12.md`](specs/PROTOTYPE-USAGE-STATS-V9-2026-12.md)（**v8 → v9 用量统计移植（已实施）**：cc-switch 搬 / 不搬清单、用量总览信息架构、交互与状态规则、与平台筛选 / 平台插件开关联动、确定性账本口径、72 项验收 + **§10 实施记录**：落地方式与 4 处走查修正）+ [`prototype/iteration-2026-12-v9.html`](prototype/iteration-2026-12-v9.html)（**v9 原型**）+ [`prototype/verify-iteration-2026-12-v9.cjs`](prototype/verify-iteration-2026-12-v9.cjs)（72 项全过；v8 冻结） |
| 觉得 v9 还是乱 / 没有「外部平台」、平台都是 Agent 插件只是功能集不同 / 额度页两套筛选要合并 | [`specs/PROTOTYPE-AGENT-PLUGIN-V10-2026-12.md`](specs/PROTOTYPE-AGENT-PLUGIN-V10-2026-12.md)（**v9 → v10 Agent 插件统一模型 + 合并 Agent 筛选（已实施）**：20 个 Agent 插件与 8 种功能集、扩展页 6 大卡 + 14 紧凑卡全开可关、额度页一条 Agent 筛选条取代平台 Seg + 应用 chips、选中后的四类分支、跨页去「外部平台」清单、73 项验收 + **§9 实施记录**：落地方式、5 处缺陷修正、18 张截图走查）+ [`prototype/iteration-2026-12-v10.html`](prototype/iteration-2026-12-v10.html)（**v10 原型**）+ [`prototype/verify-iteration-2026-12-v10.cjs`](prototype/verify-iteration-2026-12-v10.cjs)（73 项全过；v9 冻结） |
| 觉得图标字母太抽象 / Agent 要换官方 logo、额度筛选条不要文字 | [`specs/PROTOTYPE-AGENT-PLUGIN-V10-2026-12.md`](specs/PROTOTYPE-AGENT-PLUGIN-V10-2026-12.md) §10（**v11 官方 Logo 修订**：20 个 Agent 换成官方品牌 logo（16 SVG + 4 PNG，全部内联 data URI）+ 圆角白底 logo 瓦片、额度页 Agent 筛选条 logo-only（全部 + 20 logo + 2 分隔，名称 / 功能集 / 账号数进 title / aria-label）、扩展页大卡与紧凑卡 / 日志行 / 提示卡 / 空态换 logo + 76 项验收 + 截图走查）+ [`prototype/iteration-2026-12-v11.html`](prototype/iteration-2026-12-v11.html)（**v11 原型**）+ [`prototype/verify-iteration-2026-12-v11.cjs`](prototype/verify-iteration-2026-12-v11.cjs)（76 项全过；v10 冻结） |
| 想让原型对齐本仓 v4 刚落地的四个 tab 真实口径 / 给会话页加「Agent 会话」tab | [`specs/PROTOTYPE-V12-2026-12.md`](specs/PROTOTYPE-V12-2026-12.md)（**v11 → v12 四 tab 真实口径对齐 + 会话页 Agent 会话（已实施）**：用量总览 5 档范围 / 5 张只读 KPI / 趋势 4 指标 / 固定 9 列 20·50·100 / 第 X / Y 页 / 请求明细 / 可编辑模型定价管理 / 去热力图与设置齿轮；会话页两 tab「平台会话 ｜ Agent 会话」+ 双栏（搜索保焦点 / provider 过滤 / 折叠块 / 复制续跑 / 删除二次确认含 Claude 附属目录说明）；Agent 绑定 apiFormat 写入口径 + 校验全部；供应商保留 76 条展示口径；**83 项验收**（v11 76 项迁移 + S1–S3 / Q1 / G1–G2 / X1））+ [`prototype/iteration-2026-12-v12.html`](prototype/iteration-2026-12-v12.html)（**v12 原型**）+ [`prototype/verify-iteration-2026-12-v12.cjs`](prototype/verify-iteration-2026-12-v12.cjs)（83 项全过；v11 冻结） |
| 想把「供应商」「Agent 绑定」从网关子导航挪到左侧功能栏 / 按原型 1:1 对齐 src/v4 | [`specs/PROTOTYPE-V13-2026-12.md`](specs/PROTOTYPE-V13-2026-12.md)（**v13 供应商 / Agent 绑定迁入左侧功能栏（已实施）**：左侧「连接」= 网关 / 供应商 / Agent 绑定 / 路由（新 id `providers` / `agent-binding`，`VIEWS` 成为独立页 + 各自页头与「?」本页说明）；网关子导航 8 → 6 项（概览 / 命名空间 / 密钥 / 模型目录 / 账号池 / 请求日志）；联动：侧栏高亮 `active` + `aria-current`、徽标（供应商 `1 停用` / Agent 绑定 `1 漂移`）、网关概览供给侧快捷卡两入口 `nav|providers` / `nav|agent-binding`、平台只读投影脚注同改、命令面板新增「跳转到供应商 / 跳转到Agent 绑定」并改写三个供应商 / 绑定动作跳独立页、旧 `gw-sub|u-prov|u-agents` 归一、`pv-add` / 从 Agent 行添加保存后停在 供应商 / 回 Agent 绑定；设计说明条目 26 置顶；**88 项验收** = v12 83 项锚点迁移 + N1–N4 / X）+ [`prototype/iteration-2026-12-v13.html`](prototype/iteration-2026-12-v13.html)（**v13 原型**）+ [`prototype/verify-iteration-2026-12-v13.cjs`](prototype/verify-iteration-2026-12-v13.cjs)（88 项全过；v12 冻结） |
| 想把手上的迭代主原型同步成新的 3 tab 额度页（账本覆盖条 / tab 头 KPI / 网关流水账本 / 独立账本明细） | [`specs/PROTOTYPE-V16-2026-12.md`](specs/PROTOTYPE-V16-2026-12.md)（**v16 额度页 3 tab 同步（已实施）**：3 tab 额度 / 用量 / 成本（默认额度，旧值归一）+ 账本覆盖条（5 chip + 点开数据源 / 覆盖 / 口径 + 未命中去向）+ tab 头 KPI（小签 / 单位 / 截至）+ 额度 tab 四类分支 + 用量 tab（既有用量总览 + 账期与成本预估卡 + 折叠网关流水账本；网关平台内嵌近 14 天网关流水账本）+ 成本 tab（3 KPI + 订阅台账 + 唯一定价入口 + 汇率卡）；**17 项验收** = V16-A…J（版本 / 骨架 / 覆盖条 / KPI / 分支 / tab 归一 / v15 回归 smoke / 20 Agent 口径））+ [`prototype/iteration-2026-12-v16.html`](prototype/iteration-2026-12-v16.html)（**v16 原型**）+ [`prototype/verify-iteration-2026-12-v16.cjs`](prototype/verify-iteration-2026-12-v16.cjs)（17 项全过；v15 冻结基线） |
| 觉得迭代原型和当前 GUI（`src/v4`）功能差异大 / 想把原型按当前 GUI 重写对齐 | [`specs/PROTOTYPE-V17-2026-12.md`](specs/PROTOTYPE-V17-2026-12.md)（**v17 对齐当前 GUI（已实施）**：以 `src/v4` demo 模式 13 页抓取为基准，重写 概览 / 账号 / 会话 / 配置与接入 / 扩展 / Agent 绑定 / 供应商 7 页 + 侧栏（Agent 标签与徽标）；额度页沿用 v16；**10 项验收** = V17-A…J（版本 / 侧栏 / 概览 / 账号 / 会话 / 配置与接入 / 扩展 / Agent 绑定 / 供应商 / 回归 smoke））+ [`prototype/iteration-2026-12-v17.html`](prototype/iteration-2026-12-v17.html)（**v17 原型**）+ [`prototype/verify-iteration-2026-12-v17.cjs`](prototype/verify-iteration-2026-12-v17.cjs)（10 项全过；v16 冻结基线） |
| 把 14 个接入目标一键接入网关（写入 / 漂移 / 还原 / 测通；dsh 多 profile + refs + `.env` 三件联动已落地） | [`specs/AGENT-WIRING.md`](specs/AGENT-WIRING.md) |
| 配置与接入 › MCP 服务器 / Skills / 插件 三页签（完全移植 cc-switch 的统一 MCP 矩阵、Skills 主副本投影 / 发现 / skills.sh、CLI 插件管理） | [`specs/CC-SWITCH-CENTER-PORT-2026-12.md`](specs/CC-SWITCH-CENTER-PORT-2026-12.md) |
| 给统一网关加 API Key 供应商（Provider 添加）/ 把某个 Agent 绑定到指定供应商与模型 | [`specs/PROVIDER-AND-AGENT-BINDING.md`](specs/PROVIDER-AND-AGENT-BINDING.md)（调研 + 完整方案 **v2**，待拍板：含照搬 magpie 的全量预设 / 平台账号池 provider / OAuth / `applied.json` / 独立端口，§13）+ [`prototype/provider-agent-binding.html`](prototype/provider-agent-binding.html)（**可点原型 v2**）+ [`prototype/verify-provider-agent-binding.cjs`](prototype/verify-provider-agent-binding.cjs)（JSDOM 行为校验 24 项全过）；**已整合进迭代主原型**：[`prototype/iteration-2026-12-v5.html`](prototype/iteration-2026-12-v5.html)（统一网关 7 项子导航 + 供应商页 + 两步添加抽屉 + Agent 绑定页）+ [`prototype/verify-iteration-2026-12-v5.cjs`](prototype/verify-iteration-2026-12-v5.cjs)（27 项全过），UI/UX 设计说明见该规格 **§14** |
| 网关为什么选这个号 / 路由观测看板 / Key 预算与并发 | [`specs/ROUTE-DECISION-OBSERVABILITY.md`](specs/ROUTE-DECISION-OBSERVABILITY.md) |
| 接新平台 / 写声明式插件 / 平台 manifest 与兼容清单 | [`specs/PLATFORM-PLUGIN-MANIFEST.md`](specs/PLATFORM-PLUGIN-MANIFEST.md) + [`guides/plugins.md`](guides/plugins.md) |
| 凭据静态加密 / 加密备份（`.buddy-backup`）/ 跨机迁移冻结 | [`specs/AT-REST-ENCRYPTION.md`](specs/AT-REST-ENCRYPTION.md) |
| 扩展开发：新增一个 v4 页面 / 一条 API 命令 / 一个 Provider / 一个 Agent 插件分别要改哪些点 | [`specs/EXTENSION-GUIDE.md`](specs/EXTENSION-GUIDE.md)（现行架构一览 + 四条 checklist + 横切约定 + 已知诚实空态） |
| 想看 2026-12-20 全仓复审（壳层与页面 / features / api·demo·门禁 / Rust·文档）发现与修复台账 | [`history/review-2026-12-20.md`](history/review-2026-12-20.md)（只读历史） |

---

## `specs/` — 现行架构与决策

这些是**活的**文档：代码里大量注释直接引它们作为设计依据（`P5-ARCH.md §2.3` 这种引用是真的会去查的）。**改行为时同步改这里，别让它变成谎话。**

### 总纲

| 文档 | 内容 | 状态 |
|:--|:--|:--|
| [`NEXT-DIRECTIONS-2026-12.md`](specs/NEXT-DIRECTIONS-2026-12.md) | **NEXT-DIRECTIONS 总纲（2026-12-17 重排：原 958 行单文件 + 3 份独立稿合计 2,015 行 → 总纲 + 4 分册，5 份合计 1,958 行）**：定位与执行摘要、文档地图、分期总览、问题洞察、竞品结论、全局边界（§6）、决策索引、**附录 A GitHub 调研来源 G01–G16 台账**、附录 B 来源→方向追溯矩阵、附录 C 旧章节映射、附录 D 与既有 spec 映射 | 现行总纲 |
| [`NEXT-DIRECTIONS-PHASE1-2026-12.md`](specs/NEXT-DIRECTIONS-PHASE1-2026-12.md) | 第一期实施基线：21 条开放 issue 与五条洞察、竞品全景与 Qwitch 逐项对照、工作流切分、方向 A–G 详述（代码落点 / 步骤 / 验收）、I1–I3 周级排期、风险、度量与 8 项决策、附录 A 立项时现状快照（演进 / 工程护栏 / 既有欠账） | 现行基线 · 已落地 |
| [`NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md`](specs/NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md) | 第二期·上：§1.4 三轴边界（内核不可插件 / 能力适配器可插件 / 作用域不是插件）、插件平台 v2（PluginHost / LoadGate / CapabilityBroker / manifest v2 / 七类插件）、Magpie 能力移植 WP-A～WP-I（8 条中间件 / 隐私遮罩 / 规则与路由组 / 协议 / 故障转移与 SSE / Wiring 2.0 / 可观测 / CLI / 插件治理）、数据契约、S0–S4 并行工作流与门禁、DP-1～DP-9 | 待拍板 |
| [`NEXT-DIRECTIONS-PHASE2-EXPANSION-2026-12.md`](specs/NEXT-DIRECTIONS-PHASE2-EXPANSION-2026-12.md) | 第二期·下：赛道地图与 JTBD、品类痛点 Q1–Q12、magpie 之外差异化能力、拓展方向 X1–X10 详述（额度 Copilot / 会话连续性 / What-if / 质量账本 / 工作区配置 / 订阅台账 / 自动化 / 可信套件 / 同步 / 预设包）、Wave 1–3、合并路线图、统一指标、DP-1～DP-16 | 待拍板 |
| [`NEXT-DIRECTIONS-WAVE2-2026-12.md`](specs/NEXT-DIRECTIONS-WAVE2-2026-12.md) | 第二波能力规划 H–M：MCP 服务器中心（H，已落地）、提示词/规则库（I，规划）、通知中心（J，已落地）、模型价格同步（K，已落地）、WebDAV 加密同步（L，后续）、会话 Markdown 导出（M，后续）+ 验收回归与边界 | 实施中 · H/J/K 已落地 |
| [`REFACTOR-AUDIT-2026-12.md`](specs/REFACTOR-AUDIT-2026-12.md) | 架构与能力缺口复核实施总表（2026-12-18）：附录 G01–G16 剩余缺口、架构 7 主题与顺序、复核改判（Windows 定向测试 / 按域拆 / clippy 增量冻结）、A3 捞回项、明确不做、Wave 1 并行工作流与进度 | 实施中 · 2026-12-18 |
| [`EXTENSION-GUIDE.md`](specs/EXTENSION-GUIDE.md) | **现行架构 + 扩展指南（单一入口）**：目录分层（src/v4 壳层 / 页面 / features、src/lib、crates core/gateway/server、src-tauri、scripts 门禁、docs）；新增 Tauri 命令 / v4 页面 / Provider / Agent 插件四条 checklist（含 Tauri v2 默认 camelCase、`DEMO_READ_COMMANDS`、scope 四处同步、`check:api`）；横切约定（api_guard 安全模型、keyScope 短名、加密备份、门禁清单）；已知诚实空态与待拍板边界 | 现行 · 2026-12-20 |
| [`PLAN.md`](specs/PLAN.md) | 架构与交互重构总方案 v2.8（P0–P16 分期表、交互规范、Playbook） | 现行 · P0–P16 已落地 |
| [`DECISIONS.md`](specs/DECISIONS.md) | 决策清单 D1–D46，逐条有结论 | 现行 · 已拍板 |
| [`VOCABULARY.md`](specs/VOCABULARY.md) | 词汇表（P0 冻结）。**新代码只许用「新词汇」** | 现行 · 冻结 |
| [`COVERAGE-REPORT.md`](specs/COVERAGE-REPORT.md) | 原型 112 条行为 vs 真实应用的覆盖度实测 | 现行 · 随原型更新 |
| [`P5-P12-TASKS.md`](specs/P5-P12-TASKS.md) | P5–P12 的执行级任务清单 | 现行 |
| [`UPDATE-NOTES-ARCH.md`](specs/UPDATE-NOTES-ARCH.md) | 升级前说明弹窗（版本内容）：四阶段交互、数据契约、发布侧产出与切片口径 | 现行 · 2026-10-17 落地 |
| [`GATEWAY-UPSTREAM-NETWORK.md`](specs/GATEWAY-UPSTREAM-NETWORK.md) | 网关**出站**网络：默认直连 vs 系统代理（`no_proxy` 纪律 + 兜底回落 + 排查手法） | 现行 · 2026-11-08 落地 |
| [`PROCESS-GUARD-THREAD-HEURISTIC.md`](specs/PROCESS-GUARD-THREAD-HEURISTIC.md) | Windows 客户端判活：0 线程内核残留不算「在运行」，快照失败仍 fail-closed | 现行 · 2026-11-17 落地 |
| [`RISK-ACCOUNT-ISOLATION.md`](specs/RISK-ACCOUNT-ISOLATION.md) | 本地认证快照、共享出站客户端与风控状态的适用边界 | 现行 · 2026-11-13 |
| [`RISK-CONTROLS-DESIGN.md`](specs/RISK-CONTROLS-DESIGN.md) | WorkBuddy / Trae / Qoder 网关合规风控设置设计（方案 A） | 现行 · 2026-11-13 落地 |
| [`CREDENTIAL-HEALTH.md`](specs/CREDENTIAL-HEALTH.md) | 凭据健康台账：刷新成功 / 被吊销的时间线与归因；账号级「暂停自动任务」边界（issue #259） | 现行 · 2026-12-09 |
| [`UNIFIED-CONTROL-PLANE.md`](specs/UNIFIED-CONTROL-PLANE.md) | 统一控制面（**历史备选，已被部分取代**）：身份层 + 账号生命周期 + 路由并进一个运行时的早期草案（分层 / 七张表 / 配置仲裁 / 健康度 / 里程碑）；2026-12-18 复核 D-U1/U2/U3/U5 前提已变，仅作决策溯源，不再作为实施依据 | 历史备选 · 已被部分取代（2026-12-18 复核） |
| [`2026-11-13-three-platform-risk-controls.md`](superpowers/plans/2026-11-13-three-platform-risk-controls.md) | 三平台合规风控设置实施计划 | 已完成 · 2026-11-13 |
| [`2026-11-14-agent-session-isolation.md`](superpowers/plans/2026-11-14-agent-session-isolation.md) | 多 Agent Responses 会话身份隔离、续接状态保活与历史裁剪诊断实施计划 | 已完成 · 2026-11-14 |
| [`2026-11-16-unified-gateway-slash-model-ids-design.md`](superpowers/specs/2026-11-16-unified-gateway-slash-model-ids-design.md) | 统一网关模型 ID 改斜杠并兼容冒号请求 | 已确认 |
| [`2026-11-16-unified-gateway-slash-model-ids.md`](superpowers/plans/2026-11-16-unified-gateway-slash-model-ids.md) | 统一网关斜杠模型 ID 实施计划 | 已完成 · 2026-11-16 |
| [`2026-11-23-workbuddy-stream-idle-timeout-design.md`](superpowers/specs/2026-11-23-workbuddy-stream-idle-timeout-design.md) | WorkBuddy CN 流式转发 idle 超时（issue #208） | 已实现 · 2026-11-23 |
| [`2026-11-23-workbuddy-stream-idle-timeout.md`](superpowers/plans/2026-11-23-workbuddy-stream-idle-timeout.md) | WorkBuddy CN 流式转发 idle 超时实施计划（issue #208） | 已完成 · 2026-11-23 |
| [`2026-11-24-hourly-axis-interval-labels-design.md`](superpowers/specs/2026-11-24-hourly-axis-interval-labels-design.md) | 今天用量图小时轴区间标签（issue #223 评论） | 已实现 · 2026-11-24 |
| [`2026-11-24-hourly-axis-interval-labels.md`](superpowers/plans/2026-11-24-hourly-axis-interval-labels.md) | 今天用量图小时轴区间标签实施计划 | 已完成 · 2026-11-24 |
| [`GATEWAY-MODEL-EFFORT.md`](specs/GATEWAY-MODEL-EFFORT.md) | 按模型的**默认思考档**（`model_efforts`）：语义、数据流、非 DeepSeek 约束、回归防线 | 现行 · 2026-11-01 落地 |
| [`EXTERNAL-CREDITS.md`](specs/EXTERNAL-CREDITS.md) | 豆包、Loomy、商汤小浣熊余额查询、独立多协议网关、请求账本与 ZCode Start Plan 边界 | 现行 · issue #218 / #219 |
| [`2026-11-25-external-platforms-design.md`](superpowers/specs/2026-11-25-external-platforms-design.md) | 豆包、Loomy、商汤小浣熊各自拥有五个独立平台入口 | 已实施 · 2026-11-26 |
| [`2026-11-25-independent-external-platforms.md`](superpowers/plans/2026-11-25-independent-external-platforms.md) | 豆包、Loomy、商汤小浣熊独立平台实施计划 | 已完成 · 2026-11-26 |
| [`2026-11-25-external-platforms-alignment.md`](superpowers/plans/2026-11-25-external-platforms-alignment.md) | 三个外部平台 × 五个入口的 15 页面逐入口核对矩阵 | 已完成 · 2026-11-26 |
| [`2026-12-03-open-issue-bugfixes-design.md`](history/2026-12-03-open-issue-bugfixes-design.md) | issues #253 / #256 / #257 / #258、#249 设备绑定保护、#251 / #75 实施与其他 issue 复审方案 | 已实施部分修复；#197 根因、#249 续期阈值与平台验收待确认 · 2026-12-03 |

### 2026-12 迭代落地稿（NEXT-DIRECTIONS 方向 A–G）

| 文档 | 内容 | 状态 |
|:--|:--|:--|
| [`HEALTH-DOCTOR-PLAN.md`](specs/HEALTH-DOCTOR-PLAN.md) | `doctor` 体检三出口（Tauri / `GET /api/doctor` / CLI）、写前预检与 `err.upstream.changed`、三平台健康台账、失效四态、`BUDDY_SWITCH_ADMIN_TOKEN` 管理面鉴权、golden 样本 | 已落地 · 2026-12-17 |
| [`AGENT-WIRING.md`](specs/AGENT-WIRING.md) | 客户端接入闭环：14 目标 plan / apply / verify / restore、条目感知子集漂移、四类测通、接入向导；dsh 三件联动（多 profile 补丁 + `.credentials.yaml` refs + `.env`）已落地 | 已落地 · 2026-12-17（v15 增量 2026-12-22；v16 dsh 收口 2026-12-22） |
| [`PROVIDER-AND-AGENT-BINDING.md`](specs/PROVIDER-AND-AGENT-BINDING.md) | **待拍板 · v2**：参考 magpie 的 Provider 添加 + Agent 绑定方案 —— API Key 型供应商（`providers.json`、Provider=命名空间、`RelayTarget::Provider` 直连上游）、供应商/Agent 绑定两个新分区、专用 Key 与级联删除、DP-1～DP-9、P1–P4 计划与验收；**§13 v2 照搬 magpie 的 5 项**：全量 76 条预设（MIT 署名）、平台账号池 `platform` 投影 + Provider 适配器接口、OAuth（device/PKCE + 自动续期 + 自定义 OAuth）、`agent_applied.json` 漂移账本、per-provider 独立端口；P5a–c 增量、估时 11–16 人日；**§15 v15 上游账本**：2API 监听（57910–57929）、三协议转换与错误映射、统一 Key、Copilot 设备码、MiniMax Code 签到、10 客户端矩阵与逐家硬边界 | 待拍板 · 2026-12-19（v2）；v15 增量 2026-12-22 |
| [`ROUTE-DECISION-OBSERVABILITY.md`](specs/ROUTE-DECISION-OBSERVABILITY.md) | 选号语义护栏、`route_decisions.jsonl` 可解释台账、路由观测看板（TTFT / P95 / 换号占比）、Key 预算与并发、网关健壮性、模型别名 | 已落地 · 2026-12-17 |
| [`PLATFORM-PLUGIN-MANIFEST.md`](specs/PLATFORM-PLUGIN-MANIFEST.md) | 平台 manifest（`platforms/<id>/manifest.json` + schema + `check:platforms`）、compat 段与兼容等级、插件清单 / 信任 / 钉扎 / 权限裁决骨架 | 已落地 · 2026-12-17 |
| [`AT-REST-ENCRYPTION.md`](specs/AT-REST-ENCRYPTION.md) | PBKDF2 + AES-256-GCM `.buddy-backup` 信封、本机主密钥与 DACL / 0600 兜底、加密导出 / 预览 / 事务导入、迁移冻结标记；上游账本 `upstream_accounts` 文件级密封（旧明文迁移、损坏降级） | 已落地 · 2026-12-17（v15 增量 2026-12-22） |

> Magpie 能力移植与插件化平台方案、品类痛点与拓展方向（Magpie 之外的超越路线）不单列文档；2026-12-17 已随 NEXT-DIRECTIONS 拆分，分别落到 [PLATFORM 分册](specs/NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md) 与 [EXPANSION 分册](specs/NEXT-DIRECTIONS-PHASE2-EXPANSION-2026-12.md)（总纲与来源台账见 [`NEXT-DIRECTIONS-2026-12.md`](specs/NEXT-DIRECTIONS-2026-12.md)）。

### 分期架构（P3–P15）

| 文档 | 内容 |
|:--|:--|
| [`P3-ARCH.md`](specs/P3-ARCH.md) | 用量图表四视图 + 概览今日用量摘要 |
| [`P4-ARCH.md`](specs/P4-ARCH.md) | 账号详情抽屉 + 卡片瘦身 + 程序位常显 |
| [`P4-MIGRATION-ARCH.md`](specs/P4-MIGRATION-ARCH.md) | 跨作用域迁移向导（三步抽屉） |
| [`P4-TOOLBAR-ARCH.md`](specs/P4-TOOLBAR-ARCH.md) | 搜索 / 排序 / 分组 / 卡片·表格视图 |
| [`P5-ARCH.md`](specs/P5-ARCH.md) | 后端收敛：`ProductSpec` + 命令面参数化 + 网关宿主泛化 |
| [`P6-ARCH.md`](specs/P6-ARCH.md) | 加速器：⌘K 命令面板 / 动态快捷键 / 撤销 toast / 首次引导 |
| [`P7-ARCH.md`](specs/P7-ARCH.md) | 全局备份与恢复（envelope 契约） |
| [`P8-ARCH.md`](specs/P8-ARCH.md) | 会话工作台（树 / 关联图 / 状态筛选） |
| [`P9-ARCH.md`](specs/P9-ARCH.md) | 桌面悬浮窗（独立窗口 + 托盘 + 只读订阅） |
| [`P9-KEYBOARD-CHECKLIST.md`](specs/P9-KEYBOARD-CHECKLIST.md) | 悬浮窗键盘可达性手测清单（独立窗口不能复用主窗口） |
| [`P10-ARCH.md`](specs/P10-ARCH.md) | 网关接入与模型自动识别（三级来源 / 三陷阱） |
| [`P11-ARCH.md`](specs/P11-ARCH.md) | 模型禁用与接入说明；错误信封按类别分流 |
| [`P12-ARCH.md`](specs/P12-ARCH.md) | 请求代理与无缝切号（改走本地路由） |
| [`P12-SPIKE-RESULTS.md`](specs/P12-SPIKE-RESULTS.md) | P12 技术可行性结论（A/C 两路出局的过程记录） |
| [`P13-REFERENCE-PARITY.md`](specs/P13-REFERENCE-PARITY.md) | 参考实现对齐：把可纳入的能力排进期次 |
| [`P14-TASKS.md`](specs/P14-TASKS.md) | 会话跨客户端 + 关联表升级（取证版任务拆分） |
| [`P15-SPIKE-RESULTS.md`](specs/P15-SPIKE-RESULTS.md) | 外部 Agent 会话监听 spike 结论（S1–S4 已落地） |

### 产品线与平台

| 文档 | 内容 |
|:--|:--|
| [`UNIFIED-GATEWAY-ARCH.md`](specs/UNIFIED-GATEWAY-ARCH.md) | 统一网关：统一管理面 + 多监听兼容（含新增平台契约 §11） |
| [`UNIFIED-GATEWAY-UI.md`](specs/UNIFIED-GATEWAY-UI.md) | 统一入口的交互规格：三张卡 / 状态矩阵 / 危险动作分档 |
| [`QODER-PLATFORM.md`](specs/QODER-PLATFORM.md) | Qoder 平台事实与建模决策 |
| [`QODER-INTEGRATION-PLAN.md`](specs/QODER-INTEGRATION-PLAN.md) | Qoder 集成的模块 / 接口 / 依赖梳理 |
| [`trae-parity-design.md`](specs/trae-parity-design.md) | Trae 分区对齐 WorkBuddy 的增量架构与任务分解 |
| [`trae-parity-matrix.md`](specs/trae-parity-matrix.md) | Trae 差距矩阵与需求池（带 `文件:行号` 证据） |
| [`QUOTA-PAGE-REDESIGN-2026-12.md`](specs/QUOTA-PAGE-REDESIGN-2026-12.md) | 额度页重新设计（**已落地 P0+P1+P2**，2026-12-25）：现状诊断（功能划分 F1–F12 / 数据口径 D1–D15，含五本账对照）+ 3 tab 目标信息架构（额度 / 用量 / 成本）+ 账本覆盖条 + 指标字典与去重口径 + 分期与验收 + Q1–Q6 拍板 + §8 实施记录（落地对照 / 偏差 / 验证证据 / 待办）；验稿原型 `prototype/quota-page-redesign.html`；正式迭代原型 `prototype/iteration-2026-12-v16.html`（3 tab 额度页，17 项验收，规格 `PROTOTYPE-V16-2026-12.md`）；v17 对齐当前 GUI：`prototype/iteration-2026-12-v17.html`（规格 `PROTOTYPE-V17-2026-12.md`） |

### 待拍板方案（还没写码）

| 文档 | 内容 | 状态 |
|:--|:--|:--|
| [`MODEL-LIMIT-PROBE-PLAN.md`](specs/MODEL-LIMIT-PROBE-PLAN.md) | 账号池 × 模型限流探测的完整方案 | 待确认 |
| [`POOL-PICK-EXCLUDE-PLAN.md`](specs/POOL-PICK-EXCLUDE-PLAN.md) | 账号池选号 Bug + 「排除账号」方案 | 待拍板 |
| [`CLIENTLESS-AUTH-PLAN.md`](specs/CLIENTLESS-AUTH-PLAN.md) | 无客户端部署（服务器 / 容器）的登录授权与网关可用性（issue #62） | 待拍板 · 原型已出 |
| [`KEY-PERMISSION-UI-DESIGN.md`](specs/KEY-PERMISSION-UI-DESIGN.md) | 密钥访问权限管理：token 配额 + 可访问账号白名单（issue #76） | 已实现（`KeyActor` 统一四条产品线） |
| [`CACHE-HIT-RATE-PLAN.md`](specs/CACHE-HIT-RATE-PLAN.md) | 缓存命中率：三平台 × 两本账（客户端 + 网关）的取数、口径、迁移与 UI | P0/P2 已落地；Codex 会话缓存连续性修复；P1/P3 待实施 |
| [`INTERACTION-REDESIGN-2026-12.md`](specs/INTERACTION-REDESIGN-2026-12.md) | 交互重设计 **v3**：三轴清晰的账号控制台（顶栏「账号空间 · 数据」+「工作区 · 配置 · 自动跟随」被动 chip、三轴说明抽屉、4 组 10 目的地 + 设置精简、行动收件箱、路由、配置继承链、扩展按用途分组 + 能力授权抽屉、只读带；能力 → 交互映射；IR-1～IR-4 分期；IDP-1～IDP-10；v3 补 X2 终端续跑 / 企业 CA / 切号存活确认；v15 增量：额度对账 / models.dev 同步 / 覆盖价重算、会话续跑与跨账本归并、无边框主窗口） | 已重新设计 · 原型 v3 已出（2026-12-18，31 项行为校验通过）；v15 增量 2026-12-22 |
| [`ITERATION-2026-12-FUNCTIONAL-LOGIC.md`](specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md) | **本次迭代功能逻辑总文档（2026-12-18）**：Wave 1–10 + IR-1 + 平台功能插件（WorkBuddy 17 / Qoder 6 / Trae 10）完整功能逻辑；产品边界与设计原则、信息架构与旧设置迁移、核心对象与状态机、11 目的地逐模块逻辑、平台插件所有权/差异/失败处理、横切规则、关键用户旅程、实现现状与差距、后续建议；**§10 相对 main 主干（v2026.12.161257）的功能缺口审计与补齐方案（2026-12-18）**：10 个功能域 40 条缺口（P0 4 / P1 21 / P2 15）+ 2 项设计取舍 + P0/P1/P2 分期 + parity 清单与防漂移门禁；配套原型 v4 / v5 / v6 与验收口径；v15 上游账本 / 接线增量见 §8 末行与 `AGENT-WIRING.md`、`PROVIDER-AND-AGENT-BINDING.md` §15 | 现行 · 原型 v4 已出（16 项）→ v5（27 项）→ **v6 已出（41 项行为校验通过，2026-12-18；§10.4 落地记录 + parity 清单同步）**；§10 缺口审计待拍板（2026-12-18）；v15 增量 2026-12-22 |
| [`PROTOTYPE-UX-CLEANUP-2026-12.md`](specs/PROTOTYPE-UX-CLEANUP-2026-12.md) | v6 原型交互体验优化方案（v6 → v7）：诊断（S1–S6 症状 + B1–B10 实测缺陷）、6 条设计原则与控件语义表、壳层 / 页面头 / 导航层级 / 逐页结构 / 跨页交互模式 / 文案对照 / 视觉收敛、不变量与验收锚点迁移、A/B/C 三期、12 条新增 UX 断言；**已全部拍板并实施**（UX-1 只保留统一网关；UX-2 左侧 rail；UX-3 说明抽屉 + 页内「?」；UX-4 统一确认模板；UX-5 通知渠道归一；UX-6 另存 v7 文件）；§9 实施记录（迁移项、断言对应、指标复量） | 已实施 · 2026-12-19 |
| [`PROTOTYPE-FUSION-V8-2026-12.md`](specs/PROTOTYPE-FUSION-V8-2026-12.md) | v7 原型融合重构与平台插件开关方案（v7 → v8）：复核 v7 仍乱的 4 个根因（四层补丁覆盖 14 个函数 / 平台 5 套叫法 / 界面解释架构 / 密度失衡）、P1–P3 原则、**平台即插件模型**（WorkBuddy / Trae / Qoder / 外部平台 4 张插件卡 + 开关全站联动矩阵 + 单一派生函数）、统一页面骨架（页头 → Seg → tabs → 内容）与组件 / 文案 token、11 页逐页 before→after、v8 验收（v7 53 项迁移 + 8 项开关断言 + 文案扫描）、三批实施、UX-7～UX-12 拍板清单；**§10 实施记录**（落地方式、模型与联动、逐页对照、走查修正、验收 57/57） | 已实施 · 2026-12-19 |
| [`PROTOTYPE-AGENT-PLUGIN-V10-2026-12.md`](specs/PROTOTYPE-AGENT-PLUGIN-V10-2026-12.md) §10 | **v11 官方 Logo 修订（v10 → v11）**：20 个 Agent 插件不再用 2 字母 monogram，全部换成官方品牌 logo（WorkBuddy / Trae / Qoder / 豆包 / Claude Code / Codex / OpenCode / DeepSeek（DSH）/ Kimi / ZCode / CodeBuddy / Gemini / GitHub Copilot / Pi / Grok Build / MiniMax Code / Agy / Oh My Pi；16 个矢量 SVG + 4 个位图 PNG，约 80 KB data URI 全部内联）；统一 `.v11-logo` 圆角白底瓦片（17 / 22 / 30 / 38 / 48px 五档，关闭插件置灰）；**额度页 Agent 筛选条 logo-only**：全部 18 + 分隔 + 6 账号型 logo + 分隔 + 14 接入 / 用量型 logo，无文字无账号数徽标，名称 · 功能集 · 账号数进 `title` / `aria-label`；扩展页 6 大卡 + 14 紧凑卡、请求日志行、独立账本提示卡、接入型空态同步换 logo；76 项验收（v10 73 项迁移 + L1–L3）；**§10.7 截图走查**（18 张） | 已实施 · 2026-12-19（v11 冻结） |
| [`PROTOTYPE-V12-2026-12.md`](specs/PROTOTYPE-V12-2026-12.md) | **v12 四 tab 真实口径对齐 + 会话页 Agent 会话（v11 → v12）**：用量总览对齐 `UsageStatsTab`（5 档范围去掉 24h / 5 张只读 KPI / 趋势卡 4 指标 + 去「更多指标」/ 全部范围改按天趋势、去掉 53 周热力图 / 工具栏去设置齿轮改为模型定价 + 同步会话日志 + 最近同步行 / 固定 9 列 · 每页 20·50·100 · 「第 X / Y 页」· 状态 全部 / 成功（<400）/ 失败（≥400）/ 供应商统计与模型统计真实列 / 「请求明细」4 段 + 芯片 / 「模型定价管理」可编辑 18 模型 + 保存定价 / 空态「当前范围暂无用量数据」+ 同步会话日志）；会话页页内两 tab「平台会话 ｜ Agent 会话」（Agent 会话 = 左列表搜索 / provider 过滤 / 分组 / 刷新 + 右阅读器元信息 / 路径 / 折叠块 思考过程 · 工具调用 · 工具结果 / 复制续跑命令 / 删除二次确认，Claude 说明清理 `<sessionId>/` 附属目录）；Agent 绑定改为 apiFormat 写入口径（anthropic 不补 /v1、openai-chat / openai-responses 保留版本路径、wire_api 随 apiFormat）+ 校验全部；供应商保留 76 条展示口径；设计说明新增条目 25；**83 项验收**（v11 76 项锚点迁移 + S1–S3 / Q1 / G1–G2 / X1）+ 幂等 build 脚本 | 已实施 · 2026-12-19（已冻结） |
| [`PROTOTYPE-V13-2026-12.md`](specs/PROTOTYPE-V13-2026-12.md) | **v13 供应商 / Agent 绑定迁入左侧功能栏（v12 → v13）**：左侧「连接」分组 = 网关 / 供应商 / Agent 绑定 / 路由（新增 NAV `providers` / `agent-binding`，`VIEWS.providers` / `VIEWS["agent-binding"]` 独立页 = `pageHead` + 原 v5 视图内容；新图标；`V7_PAGE_HELP` 两篇本页说明）；网关子导航 8 → 6 项（`V7_GW_SECS` 移除 `u-prov` / `u-agents`，旧 `gwSub` 自动回落 `u-ov`）；联动：侧栏高亮 + 徽标（`1 停用` / `1 漂移`）、网关概览供给侧快捷卡两入口 `nav|providers` / `nav|agent-binding`、平台只读投影「去 Agent 绑定 →」同改、命令面板（NAV 自动多出 跳转到供应商 / 跳转到Agent 绑定；`添加供应商…` / `打开供应商列表` / `打开 Agent 绑定` 跳独立页）、`handleAction` 归一旧 `gw-sub|u-prov|u-agents`、`pv-add` 停在 供应商 独立页、`pvSaveProvider` 在 `afterTarget` 时回 `agent-binding`、`V7_PAGE_HELP.gateway` 改写为 6 项并注明已迁侧栏、设计说明条目 26 置顶；**88 项验收**（v12 83 项锚点迁移 + N1 侧栏 / 独立页 / 高亮 / 徽标 · N2 网关 6 项 / 旧口径归一 / 快捷卡 · N3 命令面板 · N4 本页说明 + 条目 26 · X `window.__v13`）+ 幂等 build 脚本 + 3 张关键页截图走查 | 已实施 · 2026-12-19 |
| [`PROTOTYPE-V16-2026-12.md`](specs/PROTOTYPE-V16-2026-12.md) | **v16 额度页 3 tab 同步（v15 → v16）**：3 tab（额度 / 用量 / 成本，默认额度）+ 账本覆盖条（5 chip + 详情）+ tab 头 KPI（小签 / 单位 / 截至）+ 额度 tab 分支（WB 积分 / 网关账号池 / 独立账本：余额趋势 spark + 最近请求表 / 接入型空态 / 无映射空态）+ 用量 tab（v9 总览 + 账期与成本预估卡 + 折叠网关流水账本；网关平台说明卡 + 近 14 天网关流水账本 4 KPI + 逐日落库日 + 缺日 = 未记录不是 0）+ 成本 tab（3 KPI + 订阅台账 + 唯一定价入口 → 定价抽屉 + 汇率卡，不随 Agent 变）；版本锚点迁移 + 4 处 quotaTab 值锚点迁移 + 幂等 build + 17 项验收（V16-A…J）+ 6 状态截图走查 | 已实施 · 2026-12-25 |
| [`PROTOTYPE-V17-2026-12.md`](specs/PROTOTYPE-V17-2026-12.md) | **v17 对齐当前 GUI（v16 → v17）**：基准 = `src/v4` demo 模式 13 页 + 每页 tab 的抓取文本（2026-12-25）；8 条差异 F-01…F-08（侧栏 / 概览 / 账号 / 会话 / 配置与接入 / 扩展 / Agent 绑定 / 供应商）；v17 层重写 `VIEWS.overview / accounts / sessions / config / plugins / agent-binding / providers` + `badgeFor` + NAV「Agent」+ `state.v17` 各页 tab 状态 + `window.__v17`；额度页沿用 v16；未动：网关 / 路由 / 自动化 / 隐私与安全 / 设置（残留记 §5）；幂等 build + 10 项验收（V17-A…J）+ 12 状态截图走查 | 已实施 · 2026-12-25 |
| [`PROTOTYPE-USAGE-STATS-V9-2026-12.md`](specs/PROTOTYPE-USAGE-STATS-V9-2026-12.md) | 额度 › 用量总览移植 cc-switch Agent 用量统计（v8 → v9）：移植口径（搬 / 不搬）、总览信息架构（工具栏 → 筛选 chip → 指标条 → 趋势图 / 热力图 → 明细三页签）、交互与状态规则、与平台筛选 / 平台插件开关联动（全关仅网关直连）、确定性账本口径（17 Agent · 18 模型 · 8 供应商 · 369 天）、72 项验收（v8 57 + v9 首项 + A0–A14）；**§10 实施记录**（落地方式、4 处截图走查修正、72/72） | 已实施 · 2026-12-19 |
| [`PROTOTYPE-AGENT-PLUGIN-V10-2026-12.md`](specs/PROTOTYPE-AGENT-PLUGIN-V10-2026-12.md) | Agent 插件统一模型 + 合并 Agent 筛选（v9 → v10）：去掉「外部平台」——20 个 Agent 插件（6 账号型 + 14 接入 / 用量型）× 8 种功能集（2API / 签到 / 额度 / 配置 / 自动化 / 隐私 / 接入 / 用量）、单一开关 `state.pluginEnabled`、扩展页 6 大卡 + 14 紧凑卡；额度页一条 Agent 筛选条取代平台 Seg + 应用 chips，选中后四类分支（全部 / 网关平台 / 独立账本 / 接入型）；跨页去「外部平台」融合清单；73 项验收（v8/v9 基线迁移 + P-1…P-8 + A0/A1/A3/A12/A13/A14 + 术语扫描 T）；**§9 实施记录**（落地方式、5 处缺陷修正、18 张截图走查、73/73） | 已实施 · 2026-12-19 |

> 原 `NEXT-WAVE-2026-12.md`（H–M 第二波能力规划）不单列文档；2026-12-17 已随 NEXT-DIRECTIONS 拆分落到 [`NEXT-DIRECTIONS-WAVE2-2026-12.md`](specs/NEXT-DIRECTIONS-WAVE2-2026-12.md)。

---

## `history/` — 只读历史

**这里的文档不再维护。** 它们记录「当时怎么想的 / 当时实测发现了什么」，结论已经被 `specs/` 吸收或推翻。要改行为别照这里抄。

| 文档 | 为什么在历史区 |
|:--|:--|
| [`overview.md`](history/overview.md) | 2026-10-09 的多区域 + 网关改造总览，已被 README 与 `specs/` 取代 |
| [`ia-redesign-proposal.md`](history/ia-redesign-proposal.md) | v1 信息架构方案，被 `specs/PLAN.md`（v2）取代 |
| [`ia-prototype.html`](history/ia-prototype.html) | v1 方案的静态原型，体验请用 [`prototype/index.html`](prototype/index.html) |
| [`GAP-ANALYSIS.md`](history/GAP-ANALYSIS.md) | 2026-10-04 的差距快照，P0–P16 落地后大部分判定已过期 |
| [`MODEL-IDENTITY-ARCH.md`](history/MODEL-IDENTITY-ARCH.md) | 已被 `specs/UNIFIED-GATEWAY-ARCH.md` 取代（同日改走命名空间） |
| [`ALIGN-2026-10-10.md`](history/ALIGN-2026-10-10.md) | 原型 ↔ 实现 14 项差异，**已全部处理完毕** |
| [`VISUAL-ALIGN-2026-10-10.md`](history/VISUAL-ALIGN-2026-10-10.md) | 视觉 1:1 对齐的改造记录，已完结 |
| [`UNIFIED-GATEWAY-UX-REVIEW.md`](history/UNIFIED-GATEWAY-UX-REVIEW.md) | 统一网关交互体检，建议已吸收 |
| [`perf-audit-2026-09-24.md`](history/perf-audit-2026-09-24.md) | 性能审计报告（代码注释仍引它作为「为什么这么改」的证据） |
| [`perf-audit-2026-09-24-review.md`](history/perf-audit-2026-09-24-review.md) | 上者的逐条复核（第二遍） |
| [`trae-login-materialize-probe-2026-09-29.md`](history/trae-login-materialize-probe-2026-09-29.md) | 探针实测：账号库凭据无法忠实写入 Trae 客户端 |
| [`reference-changexbc-workbuddy-switch.md`](history/reference-changexbc-workbuddy-switch.md) | 外部同产品实现的调研记录 |
| [`reference-workbuddy-manager.md`](history/reference-workbuddy-manager.md) | 外部同栈项目的调研记录 |
| [`reference-agent2api-2026-11-28.md`](history/reference-agent2api-2026-11-28.md) | 外部同类网关 `aimod-cc/Agent2API` 的调研 + **20 条迭代需求**（P0 安全 5 / P1 能力 7 / P2 工程 8），含 3 条明确否决项；**§9 是 11-30 逐条复查**：5 条前提证伪、8 条缩水、7 条成立、**6 条已修**，**排期看 §9.2 不看 §4** |
| [`reference-dsh-connect-2026-11-30.md`](history/reference-dsh-connect-2026-11-30.md) | 四个 DSH 插件（`dsh-connect-{sensenova,trae,loomy,doubao}`）的对照调研：**外部三通道的账号治理缺口**（无冷却/并发闸/风控码识别）+ 两条取证缺陷（小浣熊轮换 token 不落盘、balance 裸域）；含 **8 条被推翻的误判**（§5.1）与 **10 条否决项**，**排期看 §7 建议总表** |
| [`reference-magpie-2026-12-17.md`](history/reference-magpie-2026-12-17.md) | 外部同类网关 `yetone/magpie` 的对照调研：**可借鉴 / 可移植清单 A–H**（网关中间件管线、隐私遮罩、确定性路由规则、故障转移与 SSE 边界、Agent Wiring 2.0、上下文洞察）+ **明确不搬清单** + **四条超越路径**与 M1–M3 排期 |
| [`CLEANUP-2026-10-13.md`](history/CLEANUP-2026-10-13.md) | 上一轮工作区清理报告（含当时的引用扫描证据） |
| [openrouter-docs-2026-11-16/](history/openrouter-docs-2026-11-16/) | 2026-11-16 抓取的 OpenRouter 官方文档快照（外部资料，非本仓设计依据） |
| [`deepseek-codex-cache-research-2026-11-17.md`](history/deepseek-codex-cache-research-2026-11-17.md) | Codex 经 Buddy/Trae 使用 DeepSeek 时缓存 0% 的官方语义、统计口径与源码边界调研 |
| [`trae-plugin-audit-2026-12-07.md`](history/trae-plugin-audit-2026-12-07.md) | Trae 插件（`magpie-community/plugins/packages/trae`）对照审计：缓存 0 的三层根因、14 项 P0/P1/P2 问题、修复路线与复测边界 |
| [`issue-152-2026-11-02.md`](history/issue-152-2026-11-02.md) | macOS 切换账号问题现场摘要（后续已合并 #153）（只读历史） |
| [`issue-171-2026-11-06.md`](history/issue-171-2026-11-06.md) | 刷新暂时失败误标与账号列表轮询问题现场分析（只读历史） |
| [`issue-198-2026-11-10.md`](history/issue-198-2026-11-10.md) | CodeBuddy 长期记忆迁移缺口现场分析（只读历史） |
| [`issue-202-2026-11-13.md`](history/issue-202-2026-11-13.md) | JetBrains CodeBuddy Token 展示问题用户报告（只读历史） |
| [`issue-203-2026-11-13.md`](history/issue-203-2026-11-13.md) | 关联会话残留与 Qoder 签到误报问题用户报告（只读历史） |
| [`issue-204-2026-11-13.md`](history/issue-204-2026-11-13.md) | WorkBuddy/Qoder 网关请求错误复现记录（只读历史） |
| [`issue-205-2026-11-14.md`](history/issue-205-2026-11-14.md) | 教师企业版积分问题用户报告（只读历史） |
| [`2026-12-16-issues-301-304-305-307.md`](history/2026-12-16-issues-301-304-305-307.md) | issues #301 / #304 / #305 / #307 修复记录（回收站空态 · Trae 切号互踢提示与设备标识联动 · Trae 签到跳过原因 · WB 国际版签到明示） |
| [`issues-snapshot-2026-11-15.json`](history/issues-snapshot-2026-11-15.json) | GitHub issue 列表快照（截至 2026-11-15）（只读历史） |
| [`review-2026-12-20.md`](history/review-2026-12-20.md) | 2026-12-20 全仓复审（四个分区：壳层与页面 / features / api·demo·门禁 / Rust·文档）发现总表、已修与未修原因、重构与诚实项清单（只读历史） |

---

## `prototype/` — 原型与校验套件

| 文件 | 用途 |
|:--|:--|
| `index.html` | 可直接双击打开的交互原型（多视图演示） |
| `buddy-switch-prototype.html` | 单文件原型（视觉基准，`check:scope` 会读它） |
| `demo-app.js` `demo-data.js` `demo.css` | 原型的逻辑 / 演示数据 / 样式 |
| `key-permission-design.html` | 密钥访问权限管理设计稿（issue #76）：列表两列 + 权限抽屉 + 创建对话框 |
| `sidebar-brand-design.html` | 侧栏品牌块 × 顶栏平台图标去混淆设计稿（issue #75）：问题复现舞台 + 四方案对比 |
| `quota-page-redesign.html` | **额度页重新设计验稿（2026-12-25）**，对应 [`specs/QUOTA-PAGE-REDESIGN-2026-12.md`](specs/QUOTA-PAGE-REDESIGN-2026-12.md)：3 tab（额度 / 用量 / 成本）+ 账本覆盖条 + tab 内 KPI（账本 + 单位 + 截至时间）；8 个 Agent 分支（全部 / WB / Trae / Qoder / 豆包 / Claude Code / Codex / Kimi）演示额度、用量（5 KPI / 4 明细 / 质量两源区间）、成本（订阅 / 定价抽屉 / 汇率）。由 `build-quota-page-redesign.cjs` 幂等生成（取 `ui-redesign-batch1` 的样式与外壳 + `quota-redesign.css` + `quota-redesign.js`）；支持深链 `#tab=usage&agent=claude&range=7d&subtab=quality`；配套 `verify-quota-page-redesign.cjs`（JSDOM，21 项）；**2026-12-25 已按此原型落地正式代码（P0+P1）** |
| `limit-link-proto.html` | 客户端限流 × 模型限流探测的联动设计稿（2026-10-22）：左账号页台账卡、右网关页矩阵，**点任一侧「实测」两侧同时变**（数据同步的唯一可视化证据） |
| `verify-limit-link.mjs` | 联动设计稿的行为校验（**CDP/Chrome**，34 条：同步 / 累积 / 冲突并列 / 402 分列 / 入口代价 / 作业单例） |
| `verify-*.cjs` | JSDOM 驱动的原型行为校验（`verify-behaviors.cjs` 是 175 条断言那一套，2026-12-18 实测；早期记录为 112 条；`verify-key-permission-main.cjs` 是**主原型**里的密钥权限那一套，`verify-key-permission.cjs` 是独立设计稿那一套；`verify-sidebar-collapse.cjs` 是侧栏折叠那一套；`verify-interaction-redesign.cjs` 是交互重设计 v3 原型那一套，31 项；`verify-iteration-2026-12-v4.cjs` 是 v4 迭代功能逻辑与平台插件原型那一套，16 项；`verify-iteration-2026-12-v5.cjs` 是 v5 整合供应商 + Agent 绑定原型那一套，27 项 = 继承 v4 16 项 + 新增 11 项；`verify-iteration-2026-12-v6.cjs` 是 v6 外部平台 + 网关 + 账号补齐原型那一套，41 项 = 继承 v5 27 项 + 新增 14 项；`verify-iteration-2026-12-v7.cjs` 是 v7 交互体验优化原型那一套，53 项 = 继承 v6 41 项（6 处锚点随统一网关 / rail 改写，语义不变）+ 新增 12 条 UX 断言落为 9 个 check 块；`verify-iteration-2026-12-v8.cjs` 是 v8 融合重构 + 平台插件开关原型那一套，57 项 = 继承 v7 53 项（锚点迁移，语义不变）+ 新增 4 个平台开关 check 块；`verify-iteration-2026-12-v9.cjs` 是 v9 用量统计原型那一套，72 项 = 继承 v8 57 项（锚点迁移）+ v9 首项 + A0–A14 共 15 个 v9 check 块；`verify-iteration-2026-12-v10.cjs` 是 v10 Agent 插件统一模型原型那一套，73 项 = v8/v9 基线（锚点迁移为 v10 语义）+ P-1…P-8 插件开关 + A0/A1/A3/A12/A13/A14 + 术语扫描 T；`verify-iteration-2026-12-v11.cjs` 是 v11 官方 Logo 原型那一套，76 项 = v10 73 项（版本锚点改 v11，A1 筛选条断言改为 logo-only）+ L1–L3 官方 Logo 验收；`verify-iteration-2026-12-v12.cjs` 是 v12 四 tab 真实口径对齐 + Agent 会话原型那一套，**83 项** = v11 76 项锚点迁移（用量总览 5 档 / 5 KPI / 趋势 4 指标 / 固定 9 列 20 行 / 第 X / Y 页 / 请求明细 / 可编辑定价；会话页加两 tab；日志行 logo 20）+ 新增 S1–S3（Agent 会话两 tab / 列表 / 阅读器 / 删除确认）· Q1（用量口径总检）· G1（Agent 绑定 apiFormat 口径 + 校验全部）· G2（供应商 76 条展示口径）· X1（`window.__v12`））；`verify-iteration-2026-12-v13.cjs` 是 v13 供应商 / Agent 绑定迁入左侧功能栏原型那一套，**88 项** = v12 83 项锚点迁移（网关子导航 8 → 6；原供应商 / Agent 绑定 tab 点击锚点改 `nav|providers` / `nav|agent-binding` 并加 `gwSub(id)` 辅助；侧栏 13 nav-item；`V7_PAGES` 增两页；回跳 / 命令面板断言迁移）+ 新增 N1（侧栏「连接」4 项 + 两个独立页 + 高亮 + 徽标）· N2（网关 6 项 + `V7_GW_SECS` + 旧 gwSub / 旧动作归一 + 快捷卡与脚注）· N3（命令面板）· N4（三篇本页说明 + 设计说明条目 26 置顶）· X（`window.__v13`））；`verify-iteration-2026-12-v16.cjs` 是 v16 额度页 3 tab 原型那一套，**17 项** = v16 delta（V16-A…J：版本 / 3 tab 骨架 / 覆盖条随 Agent / tab 头 KPI / 额度 tab 各分支 / 用量 tab 各分支 / 网关流水账本 / 独立账本明细 / 成本 tab 与定价抽屉 / tab 值归一 / v15 回归 smoke / 20 Agent 口径模型），v15 的 109 项以 v15 HTML 为基线不迁移；`verify-iteration-2026-12-v17.cjs` 是 v17 对齐当前 GUI 原型那一套，**10 项** = V17-A…J（版本与自包含 / 侧栏 / 概览 / 账号 / 会话 / 配置与接入 / 扩展 / Agent 绑定 / 供应商 / v16 回归 smoke），v16 的 17 项以 v16 HTML 为基线不迁移 |
| `iteration-2026-12-v4.html` | **迭代功能逻辑与交互原型 v4（2026-12-18）**：在 v3 基础上完成 2026-12-18 复核重构 —— **移除顶栏全局「账号空间」切换器**（同时无工作区 chip / 自动跟随开关），页面默认聚合所有平台：账号页页内平台筛选 + 按 scope（平台 · 区域）分组、额度页聚合含豆包只读余额卡、会话页按平台 + 客户端筛选带徽标、网关 Key 作用域显式必选 + 账号池跨平台列 + 请求日志平台筛选、路由全局统一 + `platform` / `scope` 条件与 What-if 样本平台筛选；配置与接入 / 自动化 / 隐私与安全采用「页内平台 tab（只列有贡献平台，Qoder 无隐私分区则不出现）+ 常驻通用能力」，WorkBuddy / Trae / Qoder 平台插件分区完整保留，外部平台只在账号 / 额度等适用位置展示、不产生整页占位；写操作作用域安全：设为当前只改所属 scope、批量签到确认受影响平台（外部平台不参与）、添加账号与新建 Key 必须显式选择平台 / 作用域；扩展页全局插件清单 + 平台功能插件分组卡片；设置页平台 / 项目配置去向说明；单文件自包含，配套 `verify-iteration-2026-12-v4.cjs`（16 项），对应设计稿 [`specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md`](specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md) |
| `iteration-2026-12-v5.html` | **迭代功能逻辑与交互原型 v5（2026-12-18）**：在 v4 之上整合「供应商（供给端）+ Agent 绑定（需求端）」（对应 [`specs/PROVIDER-AND-AGENT-BINDING.md`](specs/PROVIDER-AND-AGENT-BINDING.md) §14）—— 统一网关子导航扩为 7 项（概览 / 供应商 / Agent 绑定 / 命名空间 / 密钥 / 账号池 / 请求日志），概览加供给侧快捷卡；供应商页 = 统计条 + 我的供应商卡片（启停 / 协议徽标 / 掩码 Key / 连接测试 / 独立端口 / 测试·拉取·重新授权·编辑·删除）+ 5 张平台账号池只读投影；添加 / 编辑供应商为两步右侧抽屉（78 项可选预设 = 76 条 magpie 预设 + 2 自定义，搜索 + 类型分段 + 地区切换预填 + OAuth 内联状态机 + 独立端口自动分配与冲突校验 + 就地报错）；删除给影响清单并级联清理；Agent 绑定页 4 行（状态读 `clients` 单一真源、漂移差异对照与重新应用、自动创建 Agent 专用 Key、行内「＋ 添加供应商…」、解绑吊销 / 保留）；密钥页与命名空间页联动、只读模式拦截写操作；v4 原文件与 16 项验收不动，新增 `verify-iteration-2026-12-v5.cjs`（27 项全过），单文件自包含 |
| `iteration-2026-12-v6.html` | **迭代功能逻辑与交互原型 v6（2026-12-18，已冻结）**：在 v5 之上补齐「外部平台 + 网关 + 账号」（对应 [`specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md`](specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md) §10.4 落地记录）—— **外部平台**：账号页「外部平台」筛选内豆包 / Loomy / 商汤小浣熊 三平台块（各自登录：豆包 Cookie / 应用内浏览器；Loomy 客户端导入 / 短信验证码；小浣熊 网页授权 / xhx_token；失效可重新登录），仅豆包支持每日签到（全部签到 / 单账号 / 详情签到区 + 自动排程），设为当前（仅影响该平台）/ 刷新余额 / 停用启用 / 查看用量 / 移入回收站；外部平台导出（先给含凭据警示）与导入（重复跳过 / 无效 / JSON 解析失败）；**额度页**：外部平台余额卡三平台分段 + 本机采样折线 + 刷新余额，用量子页 5 个（趋势 / 模型 / 请求 / 密钥 · 单 Key 轮换 / 积分）；**账号页**：卡片 / 表格视图切换（表格含外部平台行）、多选 + 底部批量条（刷新 / 签到 / 导出所选 / 删除进回收站 / 清除）、导出抽屉（选平台 / 含凭据开关 / 计数预览）、导入抽屉（校验预览 / 重复跳过 / 结果）、统一回收站（标准 + 外部账号，恢复回原作用域并保留原 id，永久删除 / 清空二次确认）、账号详情内嵌客户端限流卡（7 天 / 30 天 / 全部、仍受限 / 状态未知 / 已恢复、单条实测、跳探测矩阵）；**网关**：独立网关平台维度（WorkBuddy / Trae / Qoder，Trae · Qoder 各自服务状态 / 独立 Key / 模型目录 / 账号池 / 请求日志）、接入说明（协议 × 客户端 + curl 可复制）、请求风控卡 + 抽屉就地校验、模型降级链（默认关闭 / 启停 / 新建编辑 / 流水 / 删除 / 就地校验）、模型目录扩展（能力 · 图片输入三态点击覆盖 · 思考档默认档保存 · 降级 · 价格 · 探测 · 启用 + 目录来源刷新）、限流探测矩阵（账号 × 模型 6 格、单格实测、批量探测、回填池冷却开关、导出 CSV）、统一网关命名空间健康（可调用 / 未识别模型 / 无可用账号 / 无账号 / 已停用）+ 看池 + 结论条；**打赏**：侧栏入口 + 设置卡 + 抽屉（微信 / 支付宝收款码 SVG + 爱发电 + Star + 项目主页）；v5 原文件与 27 项验收不动，新增 `verify-iteration-2026-12-v6.cjs`（41 项全过 = 继承 27 + 新增 14），单文件自包含 |
| `iteration-2026-12-v7.html` | **迭代功能逻辑与交互原型 v7（2026-12-19）**：在 v6 之上做交互体验优化（对应 [`specs/PROTOTYPE-UX-CLEANUP-2026-12.md`](specs/PROTOTYPE-UX-CLEANUP-2026-12.md) §9；v6 冻结不动）—— **UX-1 网关只留统一网关**：8 项子视图（概览 / 供应商 / Agent 绑定 / 命名空间 / 密钥 / 模型目录 / 账号池 / 请求日志），模型目录内按平台 Seg 切 WorkBuddy / Trae / Qoder（探测矩阵只在 WorkBuddy、降级链随平台切换），删除独立网关与旧端口；**UX-2** 配置 / 自动化 / 隐私改为左侧分组 rail（平台 3 项 + 通用能力，去顶部 hero 与横排导航）；**UX-3** 规格术语 / 口径段退出默认界面（每页 H1 旁「?」打开本页说明，11 页 `V7_PAGE_HELP`；页面头模板：副标题 ≤ 30 字、主按钮 ≤ 1；默认态不渲染 `.anno`）；**UX-4** 危险动作统一确认模板（「动作 · 确认」抽屉 = 一句后果 + 影响清单 + 取消 / danger 主按钮；回收站内联确认盒同款；原占位 toast 改为真实确认抽屉，重置设备标识同流程）；**UX-5** 通知渠道只在「自动化 › 通用能力 › 通知渠道」维护（WorkBuddy 分区删通知中心）；**UX-6** 另存 v7 文件；**F1–F8** 切页滚动复位 / 搜索 input 即过滤且保焦点 / 抽屉焦点入内·Tab 陷阱·Esc 归还 / 抽屉打开时 ⌘K 不叠开命令面板 / 抽屉外壳复用保留滚动 / 只读拦截文案不泄漏动作名 / 批量条出现时 toast 上移 / kv 值列换行；账号页工具条一行、计数同源（平台 Seg = 状态 Seg = 可见计数）、「更多」收纳导入导出回收站、激活筛选 token；额度页外部平台卡紧凑化 + 用量明细折叠；设置页迁移表与平台插件目录卡默认折叠；配套 `verify-iteration-2026-12-v7.cjs`（53 项全过 = 继承 41 + 12 条 UX 断言），单文件自包含（已冻结） |
| `iteration-2026-12-v8.html` | **迭代功能逻辑与交互原型 v8（2026-12-19，融合重构 + 平台插件开关）**：在 v7 之上落地 [`specs/PROTOTYPE-FUSION-V8-2026-12.md`](specs/PROTOTYPE-FUSION-V8-2026-12.md)（v7 冻结不动，由 v7 单文件 + v8 层生成）—— **一套页面骨架**：页头 → 平台 Seg → 一行下划线 tabs（附归属标签）→ 内容，删掉配置 / 自动化 / 隐私三页独有的左 rail 与「平台设置 · 页内分类 / 已注册 chip」等实现口径；**平台即插件**：扩展页分「平台插件 / 功能插件」两 tabs，WorkBuddy / Trae / Qoder / 外部平台 4 张开关卡（`role="switch"`）默认全开，关闭即全站隐藏该平台的 Seg 项 / 分区 / 账号 / 模型目录并按启用平台重算计数（筛选回退与 toast、全关空态 +「去扩展打开」、数据保留、通用能力不受影响），侧栏异常徽标随开关联动；**融合旧内容**：概览 3 卡（服务状态含上游 TLS 入口）、网关概览三卡 + 无独立网关、路由一行说明、会话「续跑 ▾」菜单、自动化「最近运行」并入 通用能力 › 运行历史、隐私「危险操作」归位到 通用能力、设置折叠区合并、侧栏去网关卡；15 个旧术语 + DP-/WP-/X2/口径 在默认界面 0 命中；配套 `verify-iteration-2026-12-v8.cjs`（57 项全过 = 继承 v7 53 项 + 4 个开关 check 块），单文件自包含；§10 实施记录含 4 处截图走查修正（模型目录图标 / 折行、概览入口宽度、功能插件空分组、侧栏徽标） |
| `iteration-2026-12-v9.html` | **迭代功能逻辑与交互原型 v9（2026-12-19，额度 › 用量总览移植 cc-switch Agent 用量统计）**：在 v8 之上落地 [`specs/PROTOTYPE-USAGE-STATS-V9-2026-12.md`](specs/PROTOTYPE-USAGE-STATS-V9-2026-12.md)（v8 冻结不动，由 v8 单文件 + v9 层生成）—— **用量总览页签**：工具栏（6 档范围下拉 / 17 个应用图标 chip + 全部 / 供应商 → 模型两级级联菜单 / 同步按钮 / 设置齿轮）→ 可移除筛选 chip 行 + 重置 → 4 项指标条（总成本 / 总请求数 / 真实消耗 Tokens / 缓存命中率，点选驱动趋势图；「更多指标」展开 4 个 Token 分项）→ 使用趋势（当天 / 24h 按小时，7 / 14 / 30 天按天，柱形 ↔ 面积；「全部」切 53 周热力图，369 有效日格，少 → 多图例）→ 明细卡三页签（请求日志：状态码筛选 / 分页 15·30·50 / 9 列可配置 / 行点击开请求详情抽屉；供应商统计 8 家 / 模型统计 17 个：表头排序）；抽屉：请求详情（基本信息 / 失败错误 / Tokens 四分项 / 成本明细 / 性能 + 复制请求 ID +「查看该应用的用量」）、用量设置（自动扫描 / 间隔 / 币种 USD ↔ CNY / 图表样式 / 日志列）、模型定价（18 模型 × 4 项单价）；确定性账本 17 Agent · 18 模型 · 8 供应商 · 369 天；与 v8 平台筛选 / 平台插件开关联动（关 WorkBuddy 少 wb-cn / wb-global，全关只剩网关直连 4 家，重开恢复）；其它 3 个页签保持原样、页级 KPI 由账本派生；配套 `verify-iteration-2026-12-v9.cjs`（72 项全过 = 继承 v8 57 项 + v9 首项 + A0–A14），单文件自包含；§10 实施记录含 4 处走查修正（浅色热力图色相 / 趋势轴小数 / 失败 notice 间距 / 级联列高） |
| `iteration-2026-12-v10.html` | **迭代功能逻辑与交互原型 v10（2026-12-19，Agent 插件统一模型 + 合并 Agent 筛选，已冻结）**：在 v9 之上落地 [`specs/PROTOTYPE-AGENT-PLUGIN-V10-2026-12.md`](specs/PROTOTYPE-AGENT-PLUGIN-V10-2026-12.md)（v9 冻结不动，由 v9 单文件 + v10 层生成）—— **没有「外部平台」**：所有平台都是 Agent 插件，只是功能集不同（2API / 签到 / 额度 / 配置 / 自动化 / 隐私 / 接入 / 用量）；**20 个 Agent 插件**（6 个提供账号与 2API：WorkBuddy / Trae / Qoder / 豆包 / Loomy / 小浣熊；14 个接入与用量：Claude Code / Codex / OpenCode / DSH / Kimi / ZCode / CodeBuddy / Gemini / GitHub Copilot / Pi / Grok Build / MiniMax Code / Agy / Oh My Pi），全部走 `state.pluginEnabled[id]` 可打开 / 关闭，关掉即全站隐藏入口与筛选、数据保留、重开恢复，全关给空态 + 通用能力不受影响；**扩展页** Agent 插件 tab = 6 张大卡（glyph + 状态 + 开关 + 功能集 chips + 账号 / 分区 / 页面或 2API 端口 / 签到 + 说明 + 配置分区入口）+ 14 张紧凑卡 + 页头「Agent 插件 N / 20 已打开」「N 个提供 2API · N 个支持签到」；**额度页** 删掉平台 Seg，tabs 上方一条 Agent 筛选条（全部 18 + 6 个命名 chip 带账号数 + 分隔 + 14 个 glyph chip），`state.v9.agent` 成为 4 个页签唯一「选谁」筛选，用量总览工具栏去掉应用 chips、供应商菜单按当前 Agent 收窄；选豆包 / Loomy / 小浣熊给独立账本提示卡 + 该 Agent 的余额与用量卡，选接入 / 用量型给「查看 X 的用量」空态；**跨页** 账号页 7 个 Agent 分组同级 + 分组操作条 + 失效账号重新登录，会话 / 请求日志 / 路由仿真只列有数据的 Agent，配置 / 自动化 / 隐私 Seg 标「Agent」，全站「外部平台」「平台插件」0 残留；配套 `verify-iteration-2026-12-v10.cjs`（73 项全过），单文件自包含；§9 实施记录含 5 处缺陷修正与 18 张截图走查 |
| `iteration-2026-12-v11.html` | **迭代功能逻辑与交互原型 v11（2026-12-19，官方 Logo，已冻结）**：在 v10 之上落地 [`specs/PROTOTYPE-AGENT-PLUGIN-V10-2026-12.md`](specs/PROTOTYPE-AGENT-PLUGIN-V10-2026-12.md) §10（v10 冻结不动，由 v10 单文件 + v11 层生成，约 11,869 行 / 1,049 KB）—— **全部官方 logo**：20 个 Agent 插件不再用 2 字母 monogram，换成官方品牌标（矢量 SVG 为主：WorkBuddy / Trae / Qoder / 豆包 / Claude Code / Codex / OpenCode / DeepSeek（DSH）/ Kimi / CodeBuddy / Gemini / GitHub Copilot / Pi / Grok（Grok Build）/ MiniMax（MiniMax Code）/ Antigravity（Agy）；位图应用图标：Loomy / 小浣熊 / ZCode / Oh My Pi），全部内联 data URI、零外链；统一 `.v11-logo` 圆角白底 logo 瓦片（筛选条 22px / 日志行 17px / 紧凑卡 30px / 大卡与提示卡 38px / 空态 48px，关闭插件置灰不消失）；**额度页 Agent 筛选条不再有文字**：「全部 18」+ 分隔 + 6 个账号型 logo + 分隔 + 14 个接入 / 用量型 logo（共 21 控件一行，logo-only chip 32×32，名称 · 功能集 · 账号数进悬停 `title` 与 `aria-label`，选中态主色描边 + 底色）；扩展页 6 张大卡 + 14 张紧凑卡、请求日志行、豆包独立账本提示卡、Claude 接入型空态同步换 logo，账号首字母头像不动；配套 `verify-iteration-2026-12-v11.cjs`（76 项全过 = v10 73 项迁移 + L1–L3），单文件自包含；§10.7 含 18 张截图走查 |
| `iteration-2026-12-v12.html` | **迭代功能逻辑与交互原型 v12（2026-12-19，四 tab 真实口径对齐 + 会话页 Agent 会话，已冻结）**：在 v11 之上落地 [`specs/PROTOTYPE-V12-2026-12.md`](specs/PROTOTYPE-V12-2026-12.md)（v11 冻结不动，由 `build-iteration-2026-12-v12.cjs` 幂等生成 = v11 单文件 + 版本标识迁移 + `<style id="v12-style">` / `<script id="v12-layer">`，约 12,848 行 / 1,107 KB，单文件自包含、无外链）—— **会话页两 tab**：「平台会话（v11 原视图 5 张卡不动）｜ Agent 会话」；**Agent 会话** = 左列表（搜索保焦点 / provider 过滤 全部·Claude Code·Codex / 刷新 / 按 provider 分组 / 标题 · 相对时间 · 项目 basename · 消息数）+ 右阅读器（标题 / provider · 消息数 · 大小 · 模型 · 更新时间 chips / 源文件路径 / 复制续跑命令 `claude --resume <id>` · `codex resume <id>` / 删除二次确认，Claude 会话说明一并清理 `<sessionId>/` 附属目录 / 消息块：文本 · 折叠的思考过程 · 工具调用 · 名称 · 工具结果（错误））；**额度 › 用量总览对齐真实 `UsageStatsTab`**：5 档范围（今日 / 近 7 / 14 / 30 天 / 全部，去 24h）、5 张只读 KPI 卡（请求数 / 总成本 / 真实 Tokens / 缓存命中率 / 成功率）、趋势卡头部 4 指标切换（去「更多指标」）、「全部」改按天趋势（去 53 周热力图）、工具栏去设置齿轮改为「模型定价」+「同步会话日志」+「最近同步」行、请求日志固定 9 列（时间 / 应用 / 模型 / 输入 / 输出 / 缓存读 / 缓存写 / 成本 / 状态）· 每页 20/50/100 · 「第 X / Y 页」· 状态 全部 / 成功（<400）/ 失败（≥400）、供应商统计（含应用 / 成功率 / 平均延迟 / 缓存读）与模型统计（含平均每请求）、「请求明细」抽屉（芯片 + 基本信息 / Token 拆分 / 成本拆分（USD）/ 错误信息）、「模型定价管理」抽屉（18 模型可编辑：模型 ID 只读 + 显示名称 / 输入 / 输出 / 缓存读 / 缓存写，保存 toast）、空态「当前范围暂无用量数据」+ 同步会话日志；**统一网关 › Agent 绑定**：说明改真实写入口径（baseUrl 按 apiFormat 归一化：anthropic 不补 /v1、openai-chat / openai-responses 保留版本路径、裸主机才补 /v1；codex `wire_api` 随 apiFormat：openai-responses → responses，其余 → chat）+ 卡片内「校验全部」按钮（toast 已生效 / 漂移 / 未绑定）；**统一网关 › 供应商**：卡片 / 抽屉 / 测通 / 抓模型 / 启停 / 删除与 76 条展示预设（+2 自定义 = 78 项）保持不变（真实后端 75 条顶层预设在 spec 注明）；设计说明新增条目 25；配套 `verify-iteration-2026-12-v12.cjs`（**83 项全过** = v11 76 项锚点迁移 + S1–S3 / Q1 / G1–G2 / X1） |
| `iteration-2026-12-v13.html` | **迭代功能逻辑与交互原型 v13（2026-12-19，供应商 / Agent 绑定迁入左侧功能栏，现行）**：在 v12 之上落地 [`specs/PROTOTYPE-V13-2026-12.md`](specs/PROTOTYPE-V13-2026-12.md)（v12 冻结不动，由 `build-iteration-2026-12-v13.cjs` 幂等生成 = v12 单文件 + 版本标识迁移（`<title>` / `data-prototype-version="v13"` / 设置页 `v2026.12.19 · v13` / `v13 原型` / 侧栏 `v13 · 侧栏迁入` / 命令面板 设计说明 v13）+ `<style id="v13-style">` / `<script id="v13-layer">`，约 13,076 行 / 1,120 KB，单文件自包含、无外链）—— **左侧功能栏「连接」= 网关 / 供应商 / Agent 绑定 / 路由**（新 id `providers` / `agent-binding`，新图标 包裹盒 / 插头；`VIEWS.providers` = 页头「连接 · 供应商 / 上游供给：API Key / OAuth / 本机模型 / ＋ 添加供应商」+ 原统计条 · 我的供应商 · 平台账号池只读；`VIEWS["agent-binding"]` = 页头「连接 · Agent 绑定 / 把本机 Agent 指向网关的供应商命名空间 / 已绑定 2 / 4 · 漂移 1」+ 原 4 行绑定 · 校验全部 · 写入口径说明；各自带「?」本页说明）；**网关子导航 8 → 6 项**（概览 / 命名空间 / 密钥 / 模型目录 / 账号池 / 请求日志）；侧栏高亮 `active` + `aria-current`、徽标（供应商 `1 停用` / Agent 绑定 `1 漂移`）；网关概览「供给侧 · 供应商与 Agent 绑定」快捷卡两入口改 `nav|providers` / `nav|agent-binding`、平台只读投影「去 Agent 绑定 →」同改；命令面板新增「跳转到供应商 / 跳转到Agent 绑定」，「添加供应商… / 打开供应商列表 / 打开 Agent 绑定」跳独立页；旧 `gw-sub|u-prov|u-agents` 动作归一；`pv-add` 停在 供应商 独立页、从 Agent 行添加保存后回 Agent 绑定；设计说明新增条目 26（置顶）；配套 `verify-iteration-2026-12-v13.cjs`（**88 项全过** = v12 83 项锚点迁移 + N1–N4 / X） |
| `iteration-2026-12-v16.html` | **迭代功能逻辑与交互原型 v16（2026-12-25，额度页 3 tab 信息架构，现行）**：在 v15 之上落地 [`specs/QUOTA-PAGE-REDESIGN-2026-12.md`](specs/QUOTA-PAGE-REDESIGN-2026-12.md)（v15 冻结不动，由 `build-iteration-2026-12-v16.cjs` 幂等生成 = v15 单文件 + 6 处版本标识迁移 + 4 处 quotaTab 值锚点迁移 + `<style id="v16-style">` / `<script id="v16-layer">`，**15,939 行 / 1,287 KB / SHA-256 `B317EEAE…C536`**，单文件自包含、无外链，两次构建 SHA 一致）—— **3 tab**：额度（默认）/ 用量 / 成本；**账本覆盖条**：5 chip 只列当前 Agent 命中的账本（WB 积分 / 统一 Token / 会话用量 / 网关流水 / 独立账本），点开看数据源 / 覆盖 / 口径 / 单位，0 命中给去向；**tab 头 KPI**：账本小签 + 单位 + 截至，页级 KPI 条退役；**额度 tab**：全部 / WorkBuddy（4 KPI + 14 天积分柱图含未记录空柱 + 今日处方 + 到期日历 + 余额对账折叠 + 全部时独立账本汇总）/ Trae·Qoder（账号池 4 KPI + 账号余额表，无 WB 图）/ 豆包（单账本卡 + 余额趋势 spark + 最近请求表）/ Claude Code（空态 → 去用量）/ Kimi（空态 → 网关请求日志）；**用量 tab**：全部 = 既有用量总览 + 账期与成本预估卡（$48.60 → $60.26，不是预算、无预计耗尽）+ 底部折叠网关流水账本（3 平台：WorkBuddy 6 落库日 / Trae 4 日 / Qoder 空态，缺日 = 未记录不是 0、被裁日 ≥）；WorkBuddy / Trae = 说明卡 + 内嵌近 14 天网关流水账本（4 KPI：请求 / Token / 上游积分不折 USD / 失败 + 成功率）；豆包 = 提示回额度；Kimi = 空态；**成本 tab**：3 KPI（¥274.00 / $48.60 / 3 天后）+ 订阅台账 4 行 + 唯一定价入口（→ v12 定价抽屉）+ 汇率卡，不随 Agent 变；配套 `verify-iteration-2026-12-v16.cjs`（**17 项全过** = V16-A…J）+ 6 状态截图走查（修 2 处：KPI 值 / 单位竖排、独立账本趋势符号与卡头去重） |
| `iteration-2026-12-v17.html` | **迭代功能逻辑与交互原型 v17（2026-12-25，对齐 `src/v4` 当前 GUI，现行）**：在 v16 之上落地 [`specs/PROTOTYPE-V17-2026-12.md`](specs/PROTOTYPE-V17-2026-12.md)（v16 冻结不动，由 `build-iteration-2026-12-v17.cjs` 幂等生成 = v16 单文件 + 6 处版本标识迁移 + `<style id="v17-style">` / `<script id="v17-layer">`，**16,748 行 / 1,355 KB / SHA-256 `0CB41626E92AE13E3F057709DD360500E49A5508A9DAAE096064E640673A1E1B`**，单文件自包含、无外链，两次构建 SHA 一致）—— **侧栏**：「Agent 绑定」→「Agent」；徽标 2 异常 / 1 停用 / 1 草稿 / 1 待授权（无漂移徽标）。**概览**：快捷操作 5 按钮（每日签到 / 路由仿真 / 诊断包 / 自动化规则 / 命令面板）+ 4 tile（今日网关请求 1,284 · 临期额度 880 积分（4 个账号 · 最早 12/28 到期）· 行动收件箱 6（共 8 项 · 6 待处理 · 2 已处理）· 扩展与安全 1 内置 · 1 外部）+ 行动收件箱 8 项（临期积分 / 账号健康 / 今日签到 / 本地网关 / 插件目录 / 配置漂移 / 路由建议 / 插件授权）+ 运行状态（Agent 20 / 20 已打开 · 数据分区 6 个 Agent 提供 · 6 个分区 · 网关请求 1,284 · 成功率 98.7% · 路由 2 启用 · 1 草稿 · 隐私遮罩命中 42 处 · 扩展 1 内置 · 1 外部（0 启用）· 上游 TLS 系统根证书 · 外联 1 条可疑外联）。**账号**：29 账号 · 6 个 scope 分组（wb-cn 8 / wb-global 8 / trae-cn 5 / trae-global 5 / qoder-cn 2 / qoder-global 1）· 全部 29 / 正常 27 / 异常 2 / 临期 4（可点筛选）· 4 指标（可用积分 / 今日消耗 Token / 今日签到 / 风险标签）+ 5 客户端 chip（WB IDE CLI VSC JB）· 使用中 / 设为当前 / 今日已签到 / 签到 / 重新登录 · 删除进回收站保留 30 天。**会话**：统一会话列表（全部应用 7 · 搜索 · 按时间 / 按项目 · 索引状态未知 · 7 条 · 刷新 / 更多；按时间 4 组 今天 / 昨天 / 本周 / 本月 共 7 行，按项目 workbuddy-switch 7 行；行 = 应用 logo + 标题 + 「最后：…」+ 时间）。**配置与接入**：4 tab（MCP 服务器：中心库 3 服务器 Filesystem 2/3 · GitHub 1/3 · Context7 0/3 · 17 个客户端矩阵 / Skills：已安装 2（pdf · skill-creator）+ 发现 / skills.sh / 备份与存储 + 发现 1 个未纳入管理 / 插件：7 客户端（Claude Code / Codex / Grok Build / MiniMax Code / OpenClaw / Pi / Antigravity）+ 已安装 2 / 发现 2 / 市场 2 / 通用能力：项目配置 / 客户端接入 / 内容库 / 预设包 + 未绑定项目）。**扩展**：Agent 插件 20 卡（功能集 chips：2API 签到 额度 配置 自动化 隐私 用量；WorkBuddy 16 个账号 · 3 个分区 · 1 个页面；12 个提供 2API · 5 个支持签到）+ 功能插件 11（按用途：全部 11 / 页面 2 / 接入与协议 6 / 路由与隐私 2 / 工具与导出 1，可点筛选）。**Agent 绑定**：已绑定 0 / 14 空态（「还没有 Agent 绑定」+ 三步 + 查看可绑定目标 (14)）+ 真实写入口径说明。**供应商**：4 tile（已启用供应商 5 / 6 + 账号池只读 4 个命名空间 + Agent 绑定 0 / 14 + 独立端口 1 个）+ 我的供应商 6 卡（DeepSeek / OpenAI / Anthropic / SiliconFlow / 本机 Ollama 已停用 / OpenRouter 独立端口 :57893，均带测试连接 / 拉取模型 / SSE 流检查 / 编辑 / 删除）+ Agent 账号池只读 4 行（wb-cn / trae-cn / qoder-cn / doubao）；配套 `verify-iteration-2026-12-v17.cjs`（**10 项全过** = V17-A…J）+ 12 状态截图走查（修 2 处：绑定空态 CTA 与三步居中、MCP 矩阵列去重） |
| `interaction-redesign-2026-12.html` | **交互重设计可点原型 v3（2026-12-18 重新设计）**：三轴清晰的账号控制台 —— 控制室视觉层 + 顶栏账号空间 + 工作区自动 chip + 说明抽屉、4 组 10 目的地、行动收件箱、额度 Copilot、路由（规则 / 中间件 / 路由组 / What-if 仿真）、请求解释抽屉、配置继承链、扩展按用途分组 + 能力授权、隐私与安全（遮罩三态对照 / 脱敏诊断包 / 出站监视 / E2EE 同步与只读模式）、自动化与通知渠道、悬浮窗、命令面板、规格标注；v3 新增 X2 终端续跑菜单（fail-closed）、网关企业 CA / 上游 TLS 配置抽屉、切号存活确认；全页面 / 按钮 / 开关 / 28 类抽屉可操作；单文件自包含，配套 `verify-interaction-redesign.cjs`（31 项），对应设计稿 [`specs/INTERACTION-REDESIGN-2026-12.md`](specs/INTERACTION-REDESIGN-2026-12.md) |

> ⚠️ **`scripts/check-scope-registry.cjs` 会直接读这里的文件**（不是注释引用）。改名或移动必须同步改脚本，否则门禁红。

---

## 新文档放哪（四条规则）

1. **先问「它会不会跟着代码一起变」**：会 → `specs/`；不会（一次性结论、审计、调研、旧方案）→ `history/`；是给人上手用的步骤 → `guides/`。
2. **文件名说清性质**：一次性文档带日期（`xxx-2026-10-17.md`）；分期架构用 `P{n}-ARCH.md` / `P{n}-TASKS.md`；不要出现 `notes.md`、`tmp.md`、`新文档.md`。
3. **首段必须有状态行**（一行 `>` 引用即可）：
   - `specs/` → `> 状态：现行（YYYY-MM-DD）` / `待拍板` / `实施中`
   - `history/` → `> 状态：只读历史（不再更新）` + 一句「被谁取代 / 已完结」
4. **新增文档后回来更新本文件的表格。** 索引和文件不同步，比没有索引更坏。
