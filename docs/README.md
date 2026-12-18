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
| 想看 Trae 插件对照审计 / 缓存 0 根因 | [`history/trae-plugin-audit-2026-12-07.md`](history/trae-plugin-audit-2026-12-07.md) |
| 想看 GitHub magpie 对照调研（可借鉴 / 可移植 / 如何超越） | [`history/reference-magpie-2026-12-17.md`](history/reference-magpie-2026-12-17.md)（只读历史） |
| Magpie 能力移植与插件化平台总体方案 / magpie 之外的品类痛点与拓展方向（待拍板） | [`specs/NEXT-DIRECTIONS-2026-12.md`](specs/NEXT-DIRECTIONS-2026-12.md)（总纲 + 来源台账）→ [`PHASE2-PLATFORM`](specs/NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md)（插件平台 v2、manifest v2、七类插件、WP-A～WP-I、S0–S4）+ [`PHASE2-EXPANSION`](specs/NEXT-DIRECTIONS-PHASE2-EXPANSION-2026-12.md)（痛点 Q1–Q12、拓展 X1–X10、合并排期、DP-1～DP-16） |
| 新增一个平台 / 产品线 | [`specs/P5-ARCH.md`](specs/P5-ARCH.md) + [`specs/UNIFIED-GATEWAY-ARCH.md`](specs/UNIFIED-GATEWAY-ARCH.md) §11 |
| 用词拿不准（region / scope / 作用域…） | [`specs/VOCABULARY.md`](specs/VOCABULARY.md)（**冻结，不许自创**） |
| 想知道某功能当初为什么这么做 | [`specs/DECISIONS.md`](specs/DECISIONS.md)（D1–D46） |
| 加新交互（先原型、后代码） | [`prototype/`](prototype/) → `index.html` 可直接打开 |
| 账号页「客户端限流」怎么和网关「限流探测」联动（同一份数据 + 两处入口） | [`prototype/limit-link-proto.html`](prototype/limit-link-proto.html)（可点设计稿，**已落地**）+ [`prototype/verify-limit-link.mjs`](prototype/verify-limit-link.mjs)（34 条行为校验）+ [`specs/MODEL-LIMIT-PROBE-PLAN.md`](specs/MODEL-LIMIT-PROBE-PLAN.md) §5.9（口径） |
| 想把「身份 / 账号生命周期 / 路由」并进一个运行时（**历史备选，已被部分取代**） | [`specs/UNIFIED-CONTROL-PLANE.md`](specs/UNIFIED-CONTROL-PLANE.md)（2026-12-18 复核：D-U1/U2/U3/U5 前提多被后续实现取代，仅作历史备选与决策溯源；现状见 [`UNIFIED-GATEWAY-ARCH.md`](specs/UNIFIED-GATEWAY-ARCH.md) 与 [`P5-ARCH.md`](specs/P5-ARCH.md)） |
| 查这版改了什么 | [`releases/`](releases/)（最新：[`v2026.12.171100`](releases/v2026.12.171100.md)） |
| 想规划下一阶段迭代方向 / 看 GitHub 同类项目启发 | [`specs/NEXT-DIRECTIONS-2026-12.md`](specs/NEXT-DIRECTIONS-2026-12.md)（总纲：定位、分期总览、附录 A GitHub 调研来源 G01–G16、来源→方向追溯矩阵）；分册：第一期 [PHASE1](specs/NEXT-DIRECTIONS-PHASE1-2026-12.md)（A–G/I1–I3 已落地）、第二期 [PLATFORM](specs/NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md) / [EXPANSION](specs/NEXT-DIRECTIONS-PHASE2-EXPANSION-2026-12.md)、第二波 [WAVE2](specs/NEXT-DIRECTIONS-WAVE2-2026-12.md)（H–M） |
| 查架构重构/优化审计、附录剩余缺口与本轮实施台账 | [`specs/REFACTOR-AUDIT-2026-12.md`](specs/REFACTOR-AUDIT-2026-12.md)（2026-12-18 复核：做/不做/改判、Wave 1 并行工作流与进度） |
| 二期能力进来后怎么重做交互 / 看新信息架构与可点原型 | [`specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md`](specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md)（**本次迭代功能逻辑总文档**：全部模块逻辑 / 状态模型 / 平台功能插件归属 / 横切规则 / 现状差距）+ [`prototype/iteration-2026-12-v4.html`](prototype/iteration-2026-12-v4.html)（v4 原型：去顶栏全局账号空间切换、页面默认聚合 + 页内平台筛选/分组/平台 tab、通用能力常驻、平台插件分组卡片、无整页占位，16 项验收）+ [`specs/INTERACTION-REDESIGN-2026-12.md`](specs/INTERACTION-REDESIGN-2026-12.md)（v3 三轴清晰的账号控制台：账号空间 / 工作区自动跟随 / 扩展，三轴说明抽屉，4 组 10 目的地，解释 / 授权 / 只读原语，IR-1～IR-4 分期，IDP-1～IDP-10）+ [`prototype/interaction-redesign-2026-12.html`](prototype/interaction-redesign-2026-12.html)（可点原型 v3）+ [`prototype/verify-interaction-redesign.cjs`](prototype/verify-interaction-redesign.cjs)（31 项行为校验） |
| 跑 `doctor` 体检 / 排查「切换报成功但实际没成」/ 管理面鉴权 | [`specs/HEALTH-DOCTOR-PLAN.md`](specs/HEALTH-DOCTOR-PLAN.md) |
| 把 Claude Code / Codex / OpenCode / DSH 一键接入网关（写入 / 漂移 / 还原 / 测通） | [`specs/AGENT-WIRING.md`](specs/AGENT-WIRING.md) |
| 网关为什么选这个号 / 路由观测看板 / Key 预算与并发 | [`specs/ROUTE-DECISION-OBSERVABILITY.md`](specs/ROUTE-DECISION-OBSERVABILITY.md) |
| 接新平台 / 写声明式插件 / 平台 manifest 与兼容清单 | [`specs/PLATFORM-PLUGIN-MANIFEST.md`](specs/PLATFORM-PLUGIN-MANIFEST.md) + [`guides/plugins.md`](guides/plugins.md) |
| 凭据静态加密 / 加密备份（`.buddy-backup`）/ 跨机迁移冻结 | [`specs/AT-REST-ENCRYPTION.md`](specs/AT-REST-ENCRYPTION.md) |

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
| [`AGENT-WIRING.md`](specs/AGENT-WIRING.md) | 客户端接入闭环：Claude Code / Codex / OpenCode / DSH 的 plan / apply / verify / restore、漂移检测、四类测通、接入向导 | 已落地 · 2026-12-17 |
| [`ROUTE-DECISION-OBSERVABILITY.md`](specs/ROUTE-DECISION-OBSERVABILITY.md) | 选号语义护栏、`route_decisions.jsonl` 可解释台账、路由观测看板（TTFT / P95 / 换号占比）、Key 预算与并发、网关健壮性、模型别名 | 已落地 · 2026-12-17 |
| [`PLATFORM-PLUGIN-MANIFEST.md`](specs/PLATFORM-PLUGIN-MANIFEST.md) | 平台 manifest（`platforms/<id>/manifest.json` + schema + `check:platforms`）、compat 段与兼容等级、插件清单 / 信任 / 钉扎 / 权限裁决骨架 | 已落地 · 2026-12-17 |
| [`AT-REST-ENCRYPTION.md`](specs/AT-REST-ENCRYPTION.md) | PBKDF2 + AES-256-GCM `.buddy-backup` 信封、本机主密钥与 DACL / 0600 兜底、加密导出 / 预览 / 事务导入、迁移冻结标记 | 已落地 · 2026-12-17 |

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

### 待拍板方案（还没写码）

| 文档 | 内容 | 状态 |
|:--|:--|:--|
| [`MODEL-LIMIT-PROBE-PLAN.md`](specs/MODEL-LIMIT-PROBE-PLAN.md) | 账号池 × 模型限流探测的完整方案 | 待确认 |
| [`POOL-PICK-EXCLUDE-PLAN.md`](specs/POOL-PICK-EXCLUDE-PLAN.md) | 账号池选号 Bug + 「排除账号」方案 | 待拍板 |
| [`CLIENTLESS-AUTH-PLAN.md`](specs/CLIENTLESS-AUTH-PLAN.md) | 无客户端部署（服务器 / 容器）的登录授权与网关可用性（issue #62） | 待拍板 · 原型已出 |
| [`KEY-PERMISSION-UI-DESIGN.md`](specs/KEY-PERMISSION-UI-DESIGN.md) | 密钥访问权限管理：token 配额 + 可访问账号白名单（issue #76） | 已实现（`KeyActor` 统一四条产品线） |
| [`CACHE-HIT-RATE-PLAN.md`](specs/CACHE-HIT-RATE-PLAN.md) | 缓存命中率：三平台 × 两本账（客户端 + 网关）的取数、口径、迁移与 UI | P0/P2 已落地；Codex 会话缓存连续性修复；P1/P3 待实施 |
| [`INTERACTION-REDESIGN-2026-12.md`](specs/INTERACTION-REDESIGN-2026-12.md) | 交互重设计 **v3**：三轴清晰的账号控制台（顶栏「账号空间 · 数据」+「工作区 · 配置 · 自动跟随」被动 chip、三轴说明抽屉、4 组 10 目的地 + 设置精简、行动收件箱、路由、配置继承链、扩展按用途分组 + 能力授权抽屉、只读带；能力 → 交互映射；IR-1～IR-4 分期；IDP-1～IDP-10；v3 补 X2 终端续跑 / 企业 CA / 切号存活确认） | 已重新设计 · 原型 v3 已出（2026-12-18，31 项行为校验通过） |
| [`ITERATION-2026-12-FUNCTIONAL-LOGIC.md`](specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md) | **本次迭代功能逻辑总文档（2026-12-18）**：Wave 1–10 + IR-1 + 平台功能插件（WorkBuddy 17 / Qoder 6 / Trae 10）完整功能逻辑；产品边界与设计原则、信息架构与旧设置迁移、核心对象与状态机、11 目的地逐模块逻辑、平台插件所有权/差异/失败处理、横切规则、关键用户旅程、实现现状与差距、后续建议；配套原型 v4 与验收口径 | 现行 · 原型 v4 已出（16 项行为校验通过） |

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

---

## `prototype/` — 原型与校验套件

| 文件 | 用途 |
|:--|:--|
| `index.html` | 可直接双击打开的交互原型（多视图演示） |
| `buddy-switch-prototype.html` | 单文件原型（视觉基准，`check:scope` 会读它） |
| `demo-app.js` `demo-data.js` `demo.css` | 原型的逻辑 / 演示数据 / 样式 |
| `key-permission-design.html` | 密钥访问权限管理设计稿（issue #76）：列表两列 + 权限抽屉 + 创建对话框 |
| `sidebar-brand-design.html` | 侧栏品牌块 × 顶栏平台图标去混淆设计稿（issue #75）：问题复现舞台 + 四方案对比 |
| `limit-link-proto.html` | 客户端限流 × 模型限流探测的联动设计稿（2026-10-22）：左账号页台账卡、右网关页矩阵，**点任一侧「实测」两侧同时变**（数据同步的唯一可视化证据） |
| `verify-limit-link.mjs` | 联动设计稿的行为校验（**CDP/Chrome**，34 条：同步 / 累积 / 冲突并列 / 402 分列 / 入口代价 / 作业单例） |
| `verify-*.cjs` | JSDOM 驱动的原型行为校验（`verify-behaviors.cjs` 是 175 条断言那一套，2026-12-18 实测；早期记录为 112 条；`verify-key-permission-main.cjs` 是**主原型**里的密钥权限那一套，`verify-key-permission.cjs` 是独立设计稿那一套；`verify-sidebar-collapse.cjs` 是侧栏折叠那一套；`verify-interaction-redesign.cjs` 是交互重设计 v3 原型那一套，31 项；`verify-iteration-2026-12-v4.cjs` 是 v4 迭代功能逻辑与平台插件原型那一套，16 项） |
| `iteration-2026-12-v4.html` | **迭代功能逻辑与交互原型 v4（2026-12-18）**：在 v3 基础上完成 2026-12-18 复核重构 —— **移除顶栏全局「账号空间」切换器**（同时无工作区 chip / 自动跟随开关），页面默认聚合所有平台：账号页页内平台筛选 + 按 scope（平台 · 区域）分组、额度页聚合含豆包只读余额卡、会话页按平台 + 客户端筛选带徽标、网关 Key 作用域显式必选 + 账号池跨平台列 + 请求日志平台筛选、路由全局统一 + `platform` / `scope` 条件与 What-if 样本平台筛选；配置与接入 / 自动化 / 隐私与安全采用「页内平台 tab（只列有贡献平台，Qoder 无隐私分区则不出现）+ 常驻通用能力」，WorkBuddy / Trae / Qoder 平台插件分区完整保留，外部平台只在账号 / 额度等适用位置展示、不产生整页占位；写操作作用域安全：设为当前只改所属 scope、批量签到确认受影响平台（外部平台不参与）、添加账号与新建 Key 必须显式选择平台 / 作用域；扩展页全局插件清单 + 平台功能插件分组卡片；设置页平台 / 项目配置去向说明；单文件自包含，配套 `verify-iteration-2026-12-v4.cjs`（16 项），对应设计稿 [`specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md`](specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md) |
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
