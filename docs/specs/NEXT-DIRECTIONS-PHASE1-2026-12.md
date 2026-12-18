# NEXT-DIRECTIONS 第一期实施基线（A–G / I1–I3）

> 状态：现行基线 · **已落地（2026-12-17）**。本册保留第一期的问题证据、方案设计、代码落点与验收口径，作为回归依据与第二期的前置说明；其中「立项时现状」均为 2026-12-16 核对结果，不代表当前代码状态。
>
> 所属系列：[总纲与来源台账](NEXT-DIRECTIONS-2026-12.md) · 上一阶段：无 · 下一阶段：[第二期·上 插件平台与 Magpie 移植](NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md)

**来源依据**：本册结论主要来自 [G01 cc-switch](NEXT-DIRECTIONS-2026-12.md#附录-agithub-调研来源)、G02 Qwitch、G03 claude-code-router、G04 ccLoad、G05 all-api-hub、G06 OmniRoute、G11 nexting、G16 本项目及内部调研（`reference-agent2api-2026-11-28.md`、`reference-dsh-connect-2026-11-30.md`）。来源编号定义见总纲附录 A。

---

## 1. 需求基线：issue 与问题聚类（2026-12-16）

### 1.1 开放 issue 全量一览（21 条）

| # | 类型 | 标题要点 | 归向 |
|:--|:--|:--|:--|
| 307 | bug | WorkBuddy 国际版签到失败且无任何原因提示 | B3 / A2 |
| 305 | enhancement | Trae 签到摘要与历史展示被跳过账号及原因 | B3 |
| 304 | bug | Trae 切号后另一账号令牌被上游判死（4014），未联动设备标识重置与提示 | B2 / A2 |
| 301 | bug | 单账号时回收站不显示、无法恢复 | 体验（已修，待关） |
| 286 | bug | 账号池「临期优先」形同虚设：权重算错 + 会话粘性绕过全部权重（实测同号连发 117 次到 429） | **C1** |
| 284 | 建议 | 版本号「日」恒两位 | 杂项 |
| 283 | bug | 小浣熊 API 使用被限制拦截 | B3 / C5 |
| 269 | feat | MiniMax Code 可以接入吗 | G |
| 266 | feat | 自带 harness 以增强 Docker 体验（7 评论） | F3 |
| 258 | bug | macOS 台前调度冷启动主窗口不上屏 | 体验 |
| 257 | bug | Qoder CN 网页授权后闪退（wry IPC panic） | 体验 |
| 256 | bug | 同一账号在列表重复 1000+ 条且删不掉 | 数据健壮性 |
| 249 | bug | Trae 2.3.108162 设备身份漂移：切换报成功但客户端自清登录态；续期阈值落后 | **A2 / B2** |
| 242 | bug | 无法切换 Trae CN 账号 | A2 |
| 207 | bug | Qoder 国际版签到不成功，国内版可以 | B3 |
| 204 | bug | WorkBuddy CN 稳定 400 / 11-128 渠道校验；Qoder CN 恒报「没有可用账号」（12 评论） | C1 / C5 |
| 202 | bug | JetBrains CodeBuddy 插件下首页 TOKEN 不显示 | 用量口径 |
| 197 | P0 bug | BuddySwitch 常驻时 WorkBuddy 客户端冷启动 30 秒～5 分钟内被整树强杀（6/6 复现） | **稳定性** |
| 132 | 公告 | 精力有限，欢迎 PR | 社区 |
| 122 | 讨论 | 各作用域通用配置是否全部移除、只在全局设置 | 设置架构 |
| 83 | feat | Trae 账号管理页对齐 WorkBuddy（14 评论） | 体验对齐 |

**粗分**：与兼容性 / 凭据 / 路由语义 / 稳定性直接相关的约 **13 / 21**；纯新功能只有 2 条（#269 新平台、#266 Docker）。

### 1.2 已关闭 issue 的主题聚类（最近 60 条）

| 主题 | 代表 issue | 用户原话 / 诉求 |
|:--|:--|:--|
| 上游客户端变更导致断链 | #288（5.13 认证文件迁到 `~/.workbuddy/auth/`）、#289（5.13.1 进程改名 `WorkBuddy-app.exe`）、#249（Trae 设备身份漂移）、#239（Trae 快照信封解不开）、#264（`logged-out` 标记）、#270 / #275（refresh token 窗口）、#213（0 线程僵尸判活）、#262（Trae 用错上游接口）、#302（国际版取到空号） | 「更新完客户端就坏了」，而且常常是**报成功** |
| 凭据过期 / 吊销 / 静默失效 | #247（汇总）、#246、#259、#274、#297、#225、#240、#215、#217 | 「号死了没人告诉我；说了也说不清为什么」 |
| 网关与路由缺陷 | #286、#221（统一网关总走 WorkBuddy）、#281（413 请求体上限）、#208（流式 idle）、#253（历史裁剪误删）、#241（渠道校验） | 「额度没吃干榨净 / 请求莫名失败」 |
| 性能 | #243 / #224（IDE 会话复制慢、串行 + O(N²) 索引 + 无进度） | 「切一次号几分钟」 |
| 平台扩展 | #218 / #219（豆包 / Loomy / 小浣熊 → 已做）、#273 / #306（豆包导入） | 「把别的平台也接上」 |
| 小修小补 | #293（`/reopen` 命令）、#296（导入命名与覆盖）、#303（自动旅行）、#271（回收站在哪）、#277（多开）、#251、#260、#216、#228、#227、#205、#203、#198 | 体验与可发现性 |

### 1.3 五条核心洞察

1. **「坏了」远多于「缺功能」**：用户时间花在「为什么我的号又不行了」，而不是「再加一个平台」。
2. **最伤信任的是「静默失败」**：#289 / #288 / #249 / #264 / #239 的共同模式是提示成功而实际未生效；#246 / #297 / #274 是状态已死但 UI 仍显示正常。任何新功能必须先回答「失败时用户怎么知道」。
3. **单维护者 × 6 作用域 × 5 程序位 × 3 平台**，维护成本已超过功能开发。必须把平台差异数据化、把兼容性变化做成可观测 / 可快速修复。
4. **网关是杠杆最高、但语义最不透明的部分**：用户押上全部额度却看不到「为什么选它 / 为什么没选它」；可解释 + 可观测 ROI 最高。
5. **社区有贡献意愿**（#132 欢迎 PR；多个 PR 来自外部贡献者）：声明式插件是接住志愿者力量的前提。

---

## 2. 竞品对照与方向由来

### 2.1 全景速览

| 项目 | Star | 语言 | 定位一句话 | 对本项目的意义 |
|:--|:--|:--|:--|:--|
| `farion1231/cc-switch`（G01） | 161.7k | Rust / Tauri 2 | 19 个 AI 编码工具的 All-in-One 管理器：provider 切换 + MCP / Skills / Prompts + 聚合 / 路由 + 会话 + 配额 | 「接配置」的大众需求已被占住；差异化必须做**账号**而非 provider 配置 |
| `cheaper-inference/OmniRoute`（G06） | 94.3k | TypeScript | 516 provider 的统一 OpenAI 兼容端点：quota-aware fallback、缓存、压缩、密钥加密 | 多 provider 聚合是红海，不往「更多 provider」卷 |
| `musistudio/claude-code-router`（G03） | 38.6k | TypeScript / Electron | 本地模型网关 + 控制面：多 agent 接入、路由 / 重试、请求日志四件套、每客户端 Key 配额 | 日志四件套与 Key 配额是网关最低配置 |
| `BloopAI/vibe-kanban`（G08） | 29.0k | Rust | 多 agent 编排看板 | 远期参考，非近期主线 |
| `qixing-jk/all-api-hub`（G05） | 5.1k | TypeScript 扩展 | 中转站账号管理：余额 / 签到 / 密钥库 / 比价 / 健康检查 / 导出 | 「余额 + 签到 + 密钥库 + 导出」刚需验证；测通要发极小补全 |
| `edison7009/EchoBird`（G07） | 3.6k | TypeScript | 一键装 coding CLI、账号与配额、智能路由故障转移 | 桌面 App 的另一种呈现 |
| `caidaoli/ccLoad`（G04） | 455 | Go | 自托管网关：频道优先 + 健康排序、分级冷却、预算与并发、成本核算、隐私占位符 | 网关「运营化」标杆 |
| `LuckyOneTwoThree/Qwitch`（G02） | 24 | Rust / Tauri | 本地优先多账号 + 同工具号池网关、插件 V2、加密备份 / 迁移、路由观测、防互踢 | **最像的直接竞品**，逐项对照见 §2.2 |
| `jwadow/kiro-gateway`（G09） | 2.4k | Python | Kiro IDE / CodeWhisperer 代理网关 | 单平台 2api 供给多 |
| `router-for-me/Cli-Proxy-API-Management-Center`（G10） | 4.9k | TypeScript | CLIProxyAPI 的 WebUI 管理面 | 网关 + 管理面分离的常见形态 |
| `Nexting-ai/nexting`（G11） | 2.4k | TypeScript | 按实时额度路由、文件范围守护、调度器、手机审批 | 「按实时额度路由」方向一致 |
| 单平台 2api 样本（G12） | 27–86★ | Go / Python / Rust | Qoder / Loomy / whale / codex 单平台 2api | 单点 2api 是红海；多平台治理 + 桌面客户端才是护城河 |

### 2.2 直接竞品 Qwitch 逐项对照

> Qwitch：2026-11-17 创建，Rust + Tauri v2 + React + SQLite，MIT，24★ / 5 fork（2026-12-16）。来自其 README 与仓库树。

| 维度 | Buddy Switch（立项时） | Qwitch | 判读 |
|:--|:--|:--|:--|
| 覆盖对象 | 3 条产品线 × 6 作用域 + 3 外部平台 + 多程序位 | 11 个内置订阅工具 + API 资产 | 它广在跨工具订阅；我们深在**区域隔离 × 程序位 × 国产平台** |
| 账号库存储 | `~/.buddy-switch/` JSON 分文件；桌面与 webui 共用 | SQLite + AES-256-GCM 凭据 + 系统钥匙串主密钥 + schema 迁移 + 备份回退 | **它领先**：加密、事务、迁移 → B4 |
| 切号事务 | 备份 → 关客户端 → 写入 → 校验 → 重启；失败回滚；30 天回收站 | 五步事务 + 拉起后存活确认 + 切前回吸最新令牌 + 批量串行随机抖动 | 接近；它补了存活确认 / 回吸 / 批量 → B2 |
| 防互踢 | 部分：Trae 4014 提示与设备标识重置；健康台账归因 | 「跳过桌面端活跃账号」默认开；迁移冻结 | 借鉴 → B2 |
| 签到 / 额度 | 三平台签到 + 豆包签到；积分到期监控 | 5h / 7d 窗口、月度 Premium Requests；统一口径「可领 / 已领 / 待核实 / 不支持」 | 我们平台特性更深；它统一口径做得好 → B3 |
| 会话 | 会话副本同步（仅 WorkBuddy）；工作台 / 悬浮窗 | 无 | **我们的护城河** |
| 网关 | 4 条监听 + 命名空间 `scope/model` + Key 三态 / 配额 / 白名单 + 账号池 + 自动换号 + 限流探测 | 单端口 + 三协议 IR + 长流保活（15s SSE ping）+ 文本 tool_calls 反解 | 各有侧重；它协议互转 / 长流强 → C5 / C6 |
| 路由观测 | 请求账本与失败 `attempts[].reason`；无逐跳链路、无性能看板 | 路由观测页 + 逐跳链路 + TTFT / P95 / tok/s / failover 占比 + CSV | **我们缺** → C2 / C3 |
| 客户端接入 | `client_settings.rs` 托管；网关接入是手工说明 | 8 个内置 Agent 写入 + 声明式入口插件 + 写前 diff / 加密备份 / 漂移修复 / 还原 | **我们缺最后一公里** → D |
| 插件架构 | 无（改前端 `registry.ts` + core `product.rs` + 页面 + 网关 + 门禁） | 插件 V2：内置可裁剪；外部 zip / 目录 / 声明式 `.json`；subprocess / daemon；默认不加载；SHA-256 钉扎；写权限默认拒绝 + 审计限流 | **我们缺底座** → E |
| 备份 / 迁移 | 全局备份（账号 / 配置 / 网关分区，默认不含凭据） | `.qwitch-backup`：PBKDF2-HMAC-SHA256（60 万次）+ AES-256-GCM，迁移冻结，两阶段预检 + 冲突策略 + 热回滚 | 借鉴 → B4 / F4 |
| 自动化边界 | 计划任务、自动轮换、网关默认关 | 账号动作默认手动；自动刷新 / 签到默认关 + 二次确认；批量串行 + 随机抖动 + 熔断 | 我们计划任务更强；借鉴保守默认 |
| 工程 / 社区 | 四平台 CI；核心单测 + 前端 vitest + 原型套件；i18n 中 / 英 | 双平台 CI + i18n / 错误码 / 安全审计体系化；MIT | 我们门禁不弱；它把审计体系化 |

**结论**：Qwitch 在加密存储、插件化、客户端接入、路由观测、备份迁移、防互踢上走在前面；我们在多区域作用域、程序位、会话同步、统一网关命名空间、Key 权限、签到积分、webui / Docker、门禁体系上有厚度。最值得学的 6 条：① 插件 manifest 与入口 / 出口插件；② 一键 Agent 配置写入 + 漂移修复 + 还原；③ 路由逐跳链路与性能看板；④ 加密备份 + 迁移冻结；⑤ 跳过桌面活跃账号 + 回吸令牌；⑥ 长流 15s SSE keepalive 与文本 tool_calls 反解。

### 2.3 其他可借鉴清单

| 来源 | 做法 | 落到本册 |
|:--|:--|:--|
| cc-switch（G01） | 只替换连接字段，插件 / hooks / MCP / 注释原样保留；自动备份；Projects 组合 | D1 最小补丁；E1 项目概念可后置 |
| ccLoad（G04） | 按 key / 模型 / 频道分级冷却；`Retry-After` / 重置时间；预算（$、RPM、并发、时间窗）；隐私占位符 | C1 分级冷却；C4 预算；C5 健壮性 |
| CCR（G03） | 每客户端独立 Key + 过期时间 + 限额；resolved route 日志 | C2 / C3 / D3 |
| all-api-hub（G05） | 测通发一次极小补全；一键导出；跨站比价 | D4 测通；C4 价格对比可后置 |
| OmniRoute / EchoBird / nexting（G06/G07/G11） | quota-aware fallback、按实时额度路由 | 方向 C 的共识验证；不做装饰性功能 |

### 2.4 生态位结论

```mermaid
flowchart LR
    subgraph CONF["配置管理型（cc-switch / CCR）"]
        A["换 provider / 写配置 / MCP·Skills"]
    end
    subgraph GW["网关聚合型（OmniRoute / ccLoad / Cli-Proxy）"]
        B["多 provider / API key 号池 / 成本"]
    end
    subgraph ACC["多账号治理型（Buddy Switch / Qwitch / EchoBird）"]
        C["订阅账号生命周期 + 切号 + 签到 + 额度池"]
    end
    A -->|"接入面已饱和"| B
    B -->|"订阅号才是稀缺资源"| C
```

**我们把「多账号治理型」做深**：区域 × 程序位 × 会话 × 签到 × 统一网关 × 中文平台；不跟 cc-switch 卷「19 个工具配置」，不跟 OmniRoute 卷「516 个 provider」。

---

## 3. 通用实施约定与并行切分

### 3.1 每个工作项的交付物五件套

代码 + 单测 / 回归 + 原型断言（涉及 UI 行为时）+ 文档（改行为同步 `docs/specs/`）+ 发布说明条目（`docs/releases/`），缺一不算完成。

### 3.2 硬约定

| 约定 | 落点 / 做法 |
|:--|:--|
| 错误必须机器可读 | 字符串尾部追加 `␟<code>␟<json>`（`crates/buddy-switch-core/src/modules/error_code.rs`）；新增 `err.upstream.changed`、`err.key.budget_exceeded`、`err.doctor.*` 等码，并在 `src/lib/i18n.ts` 补中英文 |
| 凭据红线 | 日志 / 诊断 / 导出复用 `backup.rs` 的 `CREDENTIAL_KEYS` + `contains_credential_key` 剥除；新增测试产出文本搜凭据键 **0 命中**（`diagnostics.rs` 已有先例） |
| 契约门禁 | 新增 Tauri 命令 / server 路由同步 `src/lib/api.ts`（`check:api`）；作用域常量过 `check:scope`；原型改源文件（`demo-app.js` / `demo-data.js` / `demo.css`）再 `npm run proto:single`，**不手改单文件产物** |
| 写操作纪律 | 先备份 → 再写入 → 回读校验 → 失败回滚；预检失败 **0 写入** |
| 默认保守 | 自动化新开关一律默认关；破坏性 / 不可逆动作二次确认；新行为挂在既有设置项后灰度 |
| 共享热文件 | `src/lib/api.ts`、`src/lib/i18n.ts`、`src-tauri/src/commands.rs`、`crates/buddy-switch-server/src/api.rs`、`crates/buddy-switch-core/src/modules/mod.rs` 先冻结签名，再单路集中改 |

### 3.3 并行工作流（目录不重叠）

| 工作流 | 目录 / 文件 | 可承接条目 |
|:--|:--|:--|
| WS-A 网关路由与账本 | `crates/buddy-switch-gateway/**`、`core/src/modules/{gateway_ledger,token_daily}.rs` | C1–C6 |
| WS-B 凭据与体检 | `core/src/modules/{credential_health,diagnostics,refresh,switch,auth_file}.rs`、新增 `health_check.rs` | A1/A2、B1–B3/B5 |
| WS-C 客户端接入 | 新增 `core/src/modules/agent_wiring.rs`、`src/lib/gateway-snippets.ts`、`src/components/gateway/integration-guide.tsx` | D1–D5 |
| WS-D 前端呈现 | `src/components/{overview,settings,gateway}/**`、`src/pages/**`、`src/lib/*`（除 `api.ts`） | A1 UI、B1 UI、C2/C3 UI、D5 向导、F3 空态 |
| WS-E 平台底座 | 新增 `platforms/<id>/manifest.json` + `scripts/check-platforms.*`、`src/lib/platforms/registry.ts`、`core/src/modules/product.rs` | E1–E2、A3–A4、G |

**先冻结的接口签名**：`diagnostics::build_doctor_report() -> DoctorReport`；`health_check::CheckItem { id, scope, status, evidence, next_action }`；`route_decision` JSONL 行结构（见方向 C · C2）；`agent_wiring::{plan, apply, verify, restore}` 与 `AgentTargetSpec`；compat manifest schema（A3 / E1 共用 `platforms/<id>/manifest.json`）。

---

## 4. 方向详述（A–G）

> 成本口径：S（≤2 天）/ M（3–7 天）/ L（1–2 周）/ XL（>2 周）。每个方向末尾给出来源依据与落地锚点。

### 方向 A · 兼容性工程：从「被动救火」到「主动侦测 + 热修」★最高优先

**来源**：G16 issue #288 / #289 / #249 / #239 / #264 / #270 / #275 / #213 / #262 / #302；G02 Qwitch 的写前预检与漂移检测；内部 `reference-agent2api §9` P0-3。

**问题（立项时）**：最近 60 条已关闭 issue 中，上游客户端变更最多，且多为「工具提示成功、实际未生效」；代码里没有 `doctor`。

**目标**：上游再变时，① 发生前能体检；② 发生时显式失败并给证据；③ 小变化不等发版可修；④ 破坏性变化有样本回归先红。

| 编号 | 做什么 | 关键设计点 / 落点 | 验收标准 | 成本 |
|:--|:--|:--|:--|:--|
| **A1** | `doctor` 体检（命令 + UI 面板） | 在现有脱敏诊断包 `diagnostics.rs` 基础上升级为带检查项的 `DoctorReport`：各客户端版本 / 安装路径 / 进程名 / 认证文件路径与格式指纹 / 程序位状态 / 端口占用（57890–57895）/ 凭据可解密性 / 最近 10 次失败原因 / 外部平台连通性。桌面走 Tauri command，headless 走 CLI；文本可复制、写盘前脱敏 | 任一「假成功」现场一屏看到证据；`buddy-switch doctor` 输出可直接贴 issue；UI 入口在概览 / 设置 → 诊断 | M |
| **A2** | 漂移侦测 + 显式失败 | 每次切号 / 保活 / 写入前校验「预期路径、进程名、字段、版本区间」；不符返回 `UPSTREAM_CHANGED` 结构化错误（客户端版本、实际 / 期望值、证据摘要），禁止报假成功。优先补 #249 Trae、#289/#288 WB | 每个已知漂移场景有单测（路径迁移 / 进程改名 / 字段缺失）；预检失败 **0 写入**；UI 给下一步动作 | M |
| **A3** | 声明式兼容清单（Compat Manifest） | 路径、进程名、bundle id、认证字段、版本区间、已知问题做成数据表（与方向 E 的 platform manifest 同一张表）；支持本地覆写与版本化内置；远程只做可用性提示，不静默更新 | 改路径不再改 3 处代码；manifest 有 schema 与校验；未知版本 / 超区间有提示 | M |
| **A4** | 兼容性等级 | 概览待办新增「客户端版本超出已验证区间」；更新说明 / 设置标注「已验证版本区间」；复用客户端版本号探测先例 | 三平台各有已验证区间数据；越界出现可操作待办 | S |
| **A5** | golden 样本回归 | 三平台认证文件 / 快照 / 信封格式各留脱敏或合成样本，进 `pr-check.yml`；上游格式一变测试先红 | 至少 3 份样本进仓 + 3 条测试；故意改坏样本字段测试变红 | S |

**风险与边界**：不自动修改上游客户端安装包；不内置凭据提取；不因兼容清单放松「写前备份 + 失败回滚」。

**落地锚点（2026-12-16 核对）**

| 已有 | 位置 | 缺口 |
|:--|:--|:--|
| 脱敏诊断包（版本 / 平台 / 数据源可读性 / 网关摘要 / 近期错误） | `crates/buddy-switch-core/src/modules/diagnostics.rs` | 没有检查项 + 结论 + 下一步，没有 CLI，没有 UI 入口 |
| 机器可读错误码尾 `␟code␟json` | `core/src/modules/error_code.rs` | 没有 `err.upstream.changed` 类码 |
| 切号 / 刷新 / 进程 / 程序位 / 认证文件 | `switch.rs`、`refresh.rs`、`process.rs`、`programs.rs`、`auth_file.rs` | 写前预检分散，失败常被当成功 |
| 平台规格 | `product.rs` + `src/lib/platforms/registry.ts` | 版本区间 / 路径 / 进程名未数据化 |

**实施步骤**：① `health_check.rs` 的 `CheckItem { id, scope, title, status: ok|warn|fail|skip, evidence, next_action }`，首批检查：客户端版本与安装路径、进程名、认证文件路径 / 可解密性、程序位、端口占用（57890–57895）、数据目录可写、近 24h 吊销事件、外部平台连通性；② `build_doctor_report()` 输出 JSON + Markdown；③ 三出口同源：Tauri command、`GET /api/doctor`、CLI 子命令；④ UI：设置 → 诊断卡 + 概览待办（仅 fail / warn）；⑤ A2 预检表（来自 manifest `compat`）在 `switch.rs` / `refresh.rs` / `checkin.rs` 写前调用，失败写 `runtime_log`；⑥ A3–A5 同一份 manifest 加 `compat`，golden 样本放 `core/tests/golden/<platform>/`。

**验收测试**：缺失路径 / 进程名不符 / 字段缺失 → 预检 fail 且 0 写入；doctor 任一 fail 文本含 `next_action`；产出文本搜 `CREDENTIAL_KEYS` 0 命中；伪造三平台 fixture 跑 doctor 快照（CI 稳定）；原型设置诊断卡 / 概览待办各一条 `verify-*.cjs` 断言。

---

### 方向 B · 凭据生命周期：Credential Health 2.0

**来源**：G02 Qwitch 的 AES-256-GCM 存储、主密钥、`.qwitch-backup`、回吸、活跃账号跳过、迁移冻结；G05 all-api-hub 的签到 / 额度状态口径；G16 #247 / #259 / #274 / #297 / #275 / #283 / #305 / #307；内部 `reference-agent2api §9` P0-2。

**问题（立项时）**：#247 把「凭据过期 / 吊销 / 静默失效」定为 P0；`CREDENTIAL-HEALTH.md` 只接 WorkBuddy；明文 token 落盘。

| 编号 | 做什么 | 关键设计点 / 落点 | 验收标准 | 成本 |
|:--|:--|:--|:--|:--|
| **B1** | 三平台统一健康台账 + UI | 把 `CREDENTIAL-HEALTH.md` 事件模型扩到 Trae / Qoder（刷新成功 / 被吊销 / 归因：外部吊销 / 复用可疑 / 未知）；账号详情抽屉展示时间线；概览汇总「近 24h 被吊销」 | 三平台各一条时间线；「刷新后 N 小时被吊销」聚合可读；文件锁与损坏不覆盖行为一致 | M |
| **B2** | 登录一次、自动保活 + 防互踢 | 续期窗口对齐上游闲置容忍线（#275 / #270）；切号 / 网关刷新前从客户端回吸最新令牌；「跳过桌面端活跃账号」（默认开）；导出迁移后暂停旧机刷新（迁移冻结）；**切号重启存活 + uid 回读（2026-12-18 已落地）**：切号重启后确认客户端进程存活，并回读认证文件 uid 与目标账号一致；失败明确报错，不得返回 `ok:true` | 不活跃账号 7 天内不再被作废；切号不出现「旧令牌盖新令牌」；活跃客户端运行时 不抢号；切号重启后客户端进程存活，回读认证文件 uid 与目标账号一致；进程未起或 uid 不一致时明确报错，不得返回 `ok:true` | M |
| **B3** | 失效四态可读化 | 统一状态：本地过期 / 服务端吊销 / 设备不可用 / 暂时网络错误；每态给下一步（重新登录 / 等 / 换号）；账号卡、网关错误信封、签到失败原因同一套文案 | 任一失败 UI 能回答「为什么 + 怎么办」；中英文词条齐全 | S |
| **B4** | 凭据静态加密 + 加密备份 | 凭据落盘 AES-GCM，主密钥进系统钥匙串（三平台同一抽象）；全局备份默认仍不含凭据；新增显式勾选 + 二次确认的加密 envelope（PBKDF2 + AES-GCM）供换机 | 磁盘不再有明文 token；加密备份能跨机恢复且 UI 明示风险 | M |
| **B5** | 吊销前预警 | 刷新成功后 N 分钟内被吊销的账号在概览冒待办 + 指纹归因 | 口径沿用 `CREDENTIAL-HEALTH.md`；UI 有入口 | S |

**风险与边界**：不做「主动探活」式频繁请求（沿用 `CREDENTIAL-HEALTH.md` 的刻意不做）；不在 401 后重试非幂等 POST（D62）；不做批量注册 / 绕过风控。

**落地锚点（2026-12-16 核对）**

| 已有 | 位置 | 缺口 |
|:--|:--|:--|
| 健康台账（`refreshOk` / `revoked` + 归因；已接 WorkBuddy） | `core/src/modules/credential_health.rs`；`src/components/settings/credential-health-card.tsx` | Trae / Qoder 未接；只在设置页不在账号抽屉 |
| 刷新 / 保活 / 轮换 | `refresh.rs`、`rotate.rs`、`scheduler.rs`、`background.rs`、`schedule.rs` | 回吸最新令牌、活跃账号避让、迁移冻结缺 |
| 认证读写 | `auth_file.rs`、`switch.rs`、`at_rest.rs`、`crates/buddy-switch-vault` | 自有数据 `~/.buddy-switch/**` 无静态加密 |
| 备份 | `backup.rs`：导出剥凭据；本机 `snapshot_before_import` / `auto_backup` 全量保真含凭据 | 本地快照与导出都是明文 JSON，无加密 envelope |

**实施步骤**：① `credential_health.rs` 事件加 `platform` / `scope` 字段（兼容旧记录），Trae / Qoder 刷新与 401 路径补写事件，账号抽屉加只读时间线；② 回吸：切号前读客户端最新 token，仅当 `expiresAt` 更新时写回；目标账号即当前登录且进程在跑 → 跳过并提示；③ 保活阈值 per platform 写入 manifest `compat`；④ 四态分类进入 `error_code.rs` + 网关 `error.rs` 的 `NoCredentialCause`，文案进 `i18n.ts`；⑤ 主密钥进系统钥匙串（headless 0600 `master.key` 兜底），`~/.buddy-switch/**` 凭据落盘改 AES-GCM envelope，备份落盘前同钥加密，导出可选 `.buddy-backup`。

**验收测试**：三平台各一条「刷新成功 → 吊销 → 归因」时间线；回吸只在 `expiresAt` 更新时覆盖；活跃账号切号被跳过并给出原因；旧明文数据可迁移读入、迁移失败回滚；加密后磁盘扫描无 `sk-` / `accessToken` 明文；`CREDENTIAL_KEYS` 剥离测试继续绿。

---

### 方向 C · 额度路由与可观测：把「账号池」做成可解释的额度路由器

**来源**：G16 #286 / #221 / #302 / #281 / #204；G02 逐跳链路 + TTFT/P95 + 长流；G03 日志四件套 + 每客户端 Key 配额；G04 分级冷却 + `Retry-After` + 预算；G06/G11 实时额度路由共识；内部 `reference-agent2api §9` P0-3/P0-4/P1-1/P1-5。

**问题（立项时）**：#286（临期优先权重算错 + 粘性绕过权重，同号 117 次到 429）、#221（统一网关总落 WorkBuddy）、#302（国际版取到空号）、#281（413）、#204（渠道校验）；决策依据算完就丢；缓存命中率 P1 / P3 未做；无 `$` 成本。

| 编号 | 做什么 | 关键设计点 / 落点 | 验收标准 | 成本 |
|:--|:--|:--|:--|:--|
| **C1** | 选号语义收口 | 临期优先按「距到期时间」而非比率（#286）；粘性与权重优先级写死并单测钉住；已失效凭据硬过滤（D62 已做）；统一网关跨平台分流修对（#221 / #302）；按 key / 模型分级冷却（G04） | 每条语义一条可证伪单测；#286 复现场景通过；决策公开 `policy` 名 | M |
| **C2** | 路由决策可解释 | 每次请求落 `route_decision`：`trace_id`、模型、候选、排除原因（不健康 / 冷却 / 无该模型 / 被白名单排除）、权重、是否粘性、是否 failover；详情页展示「为什么是这个号 / 为什么没用上那个号」。桌面先落 JSONL 环形文件 | 任意请求可回答「为什么是这个账号」；#286 类问题一眼归因 | M |
| **C3** | 路由观测看板 | TTFT / P95 / 成功率 / failover 占比 / 按账号 × 模型 × Key × 客户端；补完 `CACHE-HIT-RATE-PLAN.md` P1（客户端三桶）/ P3（UI 全量）；无样本显示 `—` 不造假 | 看板数值可由账本复算；已有 UI 原型与校验 | M |
| **C4** | 成本与预算 | 美元成本核算（价格表可编辑 / 内置；`$` 与积分双账本）；Key 级日 / 月预算与并发上限（既有 Key 配额 / 白名单之上）；超限返回明确错误码 | 每个 Key 看到本周期花费与剩余；超限行为有单测 | M |
| **C5** | 网关健壮性 | 请求体上限与明确 413 文案（#281）；headers / 非流式超时拆分（agent2api P1-1，流式 idle 已有）；长流 keepalive（G02 15s SSE ping）；错误信封不泄漏上游原文；外部通道冷却 / 并发闸 / 机器可读错误码（dsh §7） | 故障注入（413 / 超时 / 流中断 / kill）每类命中预期分支；无静默失败 | M |
| **C6** | 模型目录与映射 | 真实模型目录（来源标注、上下文窗口、免费 / 低倍率筛选）；模型映射表（haiku / sonnet / opus → 实际模型）；模型禁用与思考档整合 | 客户端模型名稳定落到命名空间内模型；目录变更可视 | M |

**风险与边界**：不做意图路由；不改「裸模型名一律 400」；不改 `auto_failover` 默认值（默认关）；不做代理 / 劫持新能力（D29）。

**落地锚点（2026-12-16 核对）**

| 已有 | 位置 | 缺口 |
|:--|:--|:--|
| 选号 / 闸门 / 排除 / 粘性 / 策略 | `gateway/src/pool/{pick,gate,exclusions,entry}.rs`、`sticky.rs`、`account_strategy.rs` | #286 权重语义；粘性绕过权重；按 key / 模型分级冷却 |
| 失败切换 | `failover.rs`（`auto_failover` 默认关） | — |
| 账本 / 日志 / KPI | `logging.rs`、`core/gateway_ledger.rs`、`token_daily.rs`、`proxy_kpi*.rs`、`src/components/gateway/request-log.tsx` | 无 `route_decision`；无 TTFT / P95；无 `$` |
| Key 权限 | `gateway/apikey.rs`、`unified/apikey.rs`、`key_usage.rs`、`biz_allowlist.rs` | 无预算 / 并发上限 / `$` |
| 模型 | `catalog.rs`、`catalog_probe.rs`、`model_route.rs`、`model_fallback.rs`、`model_capability.rs`、`disabled_models.rs`、`unified/config.rs` | 别名映射表未统一 |
| 上游链路 | `routes/relay.rs`、`routes/{chat,messages,responses,fallback}.rs`、`protocol/*`、`outbound/sanitize.rs` | 413 上限 / 超时拆分 / keepalive |

**实施步骤**：① 先写 #286 复现单测（同号 117 次被 429 / 权重按临期比率），再改「距到期时间 + 余量」权重，硬约束（冷却、限流、无模型、额度耗尽、`needs_relogin`）先于粘性；统一网关平台选择进 `unified/` 测试；② `route_decision` 落 `~/.buddy-switch/<scope>/route_decisions.jsonl`（环形默认 200 条，`route_log_keep`），`pick.rs` 返回 `DecisionTrace`，`routes/*` 追加 `attempts`，请求详情抽屉读取；③ 看板基于账本 + `proxy_kpi` 聚合；④ `price_table.json` + `key_usage` 的 `budgetUsdDaily / budgetUsdMonthly / concurrency`，超限 `err.key.budget_exceeded`；⑤ 413 文案 → 超时拆分 → SSE keepalive → 错误信封脱敏；⑥ `model_route.rs` 支持 `aliases`，目录由 `catalog-source.ts` 一侧定义。

**验收测试**：#286 复现场景绿；粘性在硬约束下必解绑；每个 `route_decision` 可被 `candidates` 复算；`budget` 超限四类错误码命中；故障注入每类命中预期分支并给出下一步；看板数值 == 账本重算（允许舍入差），无样本显示 `—`。

---

### 方向 D · 客户端接入闭环：把额度送到用户手里的最后一公里

**来源**：G01 cc-switch 最小补丁与格式保真；G02 Qwitch 8 个 Agent 写入 + 漂移修复 + 还原；G03 每客户端 Key；G05 极小补全测通；G16 手写 JSON/TOML 出错率高。

| 编号 | 做什么 | 关键设计点 / 落点 | 验收标准 | 成本 |
|:--|:--|:--|:--|:--|
| **D1** | 一键接入（先做 4 个） | Claude Code（`~/.claude/settings.json`）、Codex CLI / Desktop（`~/.codex/config.toml` 独立 provider 块）、OpenCode（`opencode.jsonc`）、DeepSeek Harness（profile 的 OpenAI 兼容段）。复用 `client_settings.rs` 的格式指纹 + 字节级最小补丁 + 备份 / 还原 / 差异；写前 diff 预览，写后回读校验 | 4 个客户端各一个可回滚接入动作；只动自己的字段；原文件解析失败即中止 | L |
| **D2** | 漂移检测与一键修复 | 客户端或用户改回配置时提示并修复；记录「写入时进程」判断是否需重启生效 | 配置被改后有提示；修复走同一事务 | M |
| **D3** | 每客户端独立 Key + 模型方案 | 按客户端发不同 `sk-uni-` Key，绑定命名空间白名单与模型映射；预设「模型方案」（主用 / 备用 / 默认） | 一个客户端一把 Key；Key 可单独吊销；白名单生效 | S |
| **D4** | 一键测通 | 发一次极小补全，明确区分「鉴权失败 / 配额 / 模型不存在 / 网关不可达」，避免只看模型目录的假阳性（G05 经验） | 失败分类与错误码一致；结果可在 UI 复制 | S |
| **D5** | 接入向导 | 首次接入三步：选客户端 → 选模型方案 → 写入并测通；与设置托管共用同一套 spec | 原型先行 + 校验；完成率可观测（本地日志即可） | M |

**风险与边界**：不写任何第三方工具配置而不备份；只写自己托管的块 / 字段；不碰客户端私有协议（只写官方配置入口）。

**落地锚点（2026-12-16 核对）**

| 已有 | 位置 | 缺口 |
|:--|:--|:--|
| 上游客户端 settings 托管（6 槽位、格式指纹、字节级补丁、备份 / 恢复 / 差异） | `client_settings.rs` | 只管上游客户端自己的 `settings.json`，不是任意 Agent 客户端 |
| 接入片段（协议 × 工具两段式） | `src/lib/gateway-snippets.ts`、`src/components/gateway/integration-guide.tsx`、`trae-integration-guide.tsx` | 只有复制粘贴，无写入 / 校验 / 还原 |
| 探测 | `catalog_probe.rs`（模型目录） | 没有端到端极小补全测通 |
| Key 体系 | `gateway/apikey.rs`、`unified/apikey.rs`（三态 / 配额 / 白名单） | 无「客户端身份」绑定字段 |

**实施步骤**：① 新建 `agent_wiring.rs`：`AgentTargetSpec { id, name, format: json|jsonc|toml, paths(scope), detect(), plan(), verify(), restore() }`，首批 4 目标；② 补丁规则只改自己的字段 / block，保留注释与其他键，解析失败即中止，写前备份 `.bak.<ts>`，写后回读校验，restore 同一事务；③ 命令面 `agent_wiring_plan / apply / restore / test` 并同步 `src/lib/api.ts`；④ UI 网关 → 接入 → 一键写入 + 差异预览 + 状态（未接入 / 已接入 / 漂移），D2 对比写入指纹，D3 复用 `unified/apikey.rs` 并加 `client` 绑定，D4 按四类错误展示；⑤ D5 先改 `docs/prototype/` 源文件画三步流程，再 `npm run proto:single` + `verify-*.cjs` 断言。

**验收测试**：4 种格式各一条「写入 → 回读 → 还原」往返；JSONC 注释位置不丢；写失败时原文件字节不变；`check:api` 绿；新增命令中英文词条齐；向导三步 + 漂移态各一条原型断言。

---

### 方向 E · 插件化平台架构（「一切皆插件」底座）

**来源**：G02 插件 V2（声明式 `.json`、subprocess / daemon、默认不加载、SHA-256 钉扎、权限默认拒绝 + 审计限流）；G16 新平台需求（#269 MiniMax Code、#272 AWS Quick）；内部 `reference-agent2api §9` 与 `reference-changexbc-workbuddy-switch`。

**问题（立项时）**：接入一个平台要改前端 `registry.ts`（22 KB）、core `product.rs`、多页面、网关命名空间与门禁，成本高易漏。

| 编号 | 做什么 | 关键设计点 / 落点 | 验收标准 | 成本 |
|:--|:--|:--|:--|:--|
| **E1** | 平台 manifest 化 | 平台 = 数据声明：id / 区域变体 / 程序位 / 认证方式 / 签到 / 额度 / 网关能力 / 图标 / 风险等级；核心引擎通用。先把 WorkBuddy / Trae / Qoder 迁为内置 manifest（外部三家与豆包一并收编） | 新增平台只写 manifest + 适配器；`check:scope` 从 manifest 生成校验；现有 6 作用域行为零回归 | L |
| **E2** | 三类插件 | 出口插件（账号源 → 网关）、入口插件（客户端 → 网关）、平台插件（账号库 + 签到 + 切号）；内置可启停 / 排序；外部默认不加载 | 至少一个内置平台可经插件清单停用；插件状态持久化 | L |
| **E3** | 插件安全模型 | 声明式优先（JSON manifest + 允许端点白名单）；脚本插件（subprocess / daemon）需显式信任、SHA-256 钉扎、权限声明（只读 / 写配置 / 切号 / 签到）、审计日志、滑动窗口限流；跨号池严格隔离；适用 `RISK-CONTROLS-DESIGN.md` 风控口径 | 未信任插件不执行；哈希不符拒绝；写权限需声明；每次调用有审计 | M |
| **E4** | 官方插件目录 + 社区提交 | 仓库内 `plugins/` 目录；贡献流程；平台分「官方 / 社区 / 实验」三级；许可与免责声明写清 | 一名外部贡献者能按文档提声明式插件 PR | M |
| **E5** | 与 UCP 合流判断 | UCP 是运行时（身份 / 路由 / 配置仲裁 / SQLite），插件化是平台差异封装层；E1 完成后评估是否并入 UCP provider 描述文件 | 一份描述可被外部工具导入（UCP P1 判据） | — |

**风险与边界**：v1 不做插件市场、不做沙箱（UCP §2）；不因插件化允许外部插件读写 `~/.buddy-switch/`；脚本插件只在威胁模型拍板后开放。

**落地锚点（2026-12-16 核对）**

| 已有 | 位置 | 缺口 |
|:--|:--|:--|
| 平台规格 | `core/src/modules/product.rs`（`WB_SPEC` / `TRAE_SPEC` / `QODER_SPEC`）、`src/lib/platforms/registry.ts`（22 KB）、`external-platforms.ts` | 分散硬编码 |
| 作用域门禁 | `scripts/check-scope-registry.cjs` 等 | 读源码文本，需改成读 manifest |
| 外部平台同构骨架 | `EXTERNAL-CREDITS.md`（五入口共享 UI）、`ExternalProviderPage.tsx` | 可作 manifest「外部平台」样本 |

**实施步骤**：① 仓库根建 `platforms/<id>/manifest.json`（前后端共享）与 `platforms/schema.json`、`scripts/check-platforms.cjs`（进 `npm run build`）；② 影子迁移：TS `registry.ts` 与 Rust `product.rs` 改为读 manifest，旧表留一轮对拍，全绿再删，顺序 WorkBuddy → Trae → Qoder → 外部三家；③ E2：运行期插件清单 = 内置 `platforms/` + 外部 `~/.buddy-switch/plugins/<id>/manifest.json`（默认不加载），启停 / 排序持久化；④ E3：显式信任弹窗 → SHA-256 钉扎 → 调用审计 → 滑动窗口限流；脚本插件仅出口方向且待威胁模型拍板；⑤ E4：`plugins/` + 贡献说明 + 平台等级标签，G 的新平台按此流程进。

**验收测试**：三平台 + 外部三家迁移前后行为零差异（`cargo test` + vitest 全绿）；拿一个外部平台演练「只新增 manifest + adapter 两个文件」，PR diff 文件数 ≤ 2；未信任插件不执行、哈希不符拒绝、写权限未声明拒绝、每次调用有审计。

---

### 方向 F · Headless / 远程 / 迁移

**来源**：G02 加密备份、迁移冻结、两阶段导入；G16 #231 / #266 / #122；G05 WebDAV 同步（后续）；内部 `reference-agent2api §9` P0-1。

**现状修正**：`CLIENTLESS-AUTH-PLAN.md` 已于 2026-10-20 落地（无客户端登录授权 + 后端命令；仅剩前端组件测试基建）。该线不是从零拍板，而是补安全与完整度。

| 编号 | 做什么 | 关键设计点 / 落点 | 验收标准 | 成本 |
|:--|:--|:--|:--|:--|
| **F1** | 无客户端部署体验补齐 | 核对 #231（Docker 登录 Trae）与 `CLIENTLESS-AUTH` 端到端链路；Docker 形态下不可用能力显式置灰并说明 | 容器里完成一次登录 + 网关发起一次请求 | S |
| **F2** | 管理面与网关身份认证 | 默认只监听 `127.0.0.1`；开启远程 / 非回环访问必须设管理密码或 token（agent2api 复查 P0-1）；Host / Origin 校验（`api_guard` 已有） | 非回环未设密码拒绝启动或拒绝请求；已有测试 | S |
| **F3** | Docker 形态增强 | #266「自带 harness」最小形态：明确 Docker 是「服务端（webui + 网关）」；至少无客户端时 UI 不摆空壳；「容器内直接对话」作为可选后续 | 空态不含误导入口；有文档说明 | S–M |
| **F4** | 加密备份 + 跨机迁移 + 迁移冻结 | 与 B4 同一对象：`.buddy-backup` 加密 envelope；换机模式剥离本机绑定快照；导入两阶段只读差异预览 + 冲突策略 + 热回滚副本；导出后冻结旧机后台刷新 / 签到直至手动恢复 | 换机后不需要重登全部账号；旧机不会顶掉新机登录态 | M |

**落地锚点（2026-12-16 核对）**

| 已有 | 位置 | 缺口 |
|:--|:--|:--|
| 无客户端登录与网关可用性 | `CLIENTLESS-AUTH-PLAN.md`（已落地）；`crates/buddy-switch-server/src/{main,api,gateway_host,unified_gateway_host,trae_gateway_host,qoder_gateway_host}.rs` | 缺端到端验证用例；前端组件测试基建未完 |
| 安全护栏 | `crates/buddy-switch-server/src/api_guard.rs`（Host / Origin 校验） | 没有「非回环必须鉴权」；没有管理 token |
| 容器 | `docs/guides/DOCKER.md`、`scripts/check-docker.cjs` | #231 / #266 体验项 |
| 备份 | `backup.rs`：`preview_import_backup`、`snapshot_before_import`、`auto_backup` | 无加密 envelope；无迁移冻结 |

**实施步骤**：① 按 `docs/guides/DOCKER.md` 容器走通「无客户端登录 → 网关请求」，缺的步骤写入 `check-docker.cjs` 或文档；② `api_guard.rs` 扩：非回环绑定必须 `BUDDY_SWITCH_ADMIN_TOKEN`，未设置拒绝监听并给指引；`/api/*` 与网关 Key 路由加鉴权中间件（只读健康检查白名单除外）；桌面端默认只监听 `127.0.0.1` 不变；③ 复核 `scope.installed === false` 时 webui 空态与禁用态；④ 与 B4 同批加 `encrypt_envelope` / `decrypt_envelope`，导出后写 `migration_frozen_at`，`refresh.rs` / `schedule.rs` 读到跳过并提示，导入走既有只读预检 + 冲突策略 + 热回滚副本。

**验收测试**：非回环 + 无 token 启动被拒或 401，回环正常；容器登录 → Key 创建 → 网关最小请求 200；导出加密备份 → 新机导入 → 账号免重登；旧机刷新被冻结。

---

### 方向 G · 平台覆盖：有节制的扩张

**来源**：G16 #269 / #272；G01 / G02 的平台清单对照；G09 kiro-gateway 证明单平台网关样本多但不构成护城河。

**原则**：只在 **E1 插件化之后**接新平台；新平台先以「实验」级插件进入，验证后再升「官方」。

| 候选 | 依据 | 预判 |
|:--|:--|:--|
| MiniMax Code | #269 请求；Qwitch 已内置 | 优先级 1 |
| AWS Quick（Amazon Q / CodeWhisperer） | #272 请求；生态有 `kiro-gateway` | 需评估合规与登录方式 |
| LobsterAI / 码道 CodeArts / Kimi Code / ZCode / DSH | Qwitch / ccLoad / cc-switch 已在管理 | 按插件目录呼声排 |
| 其它 | — | 不主动追 |

**准入门槛**：① 有真实账号治理需求（签到 / 额度 / 切号 / 网关至少占二）；② 上游接口可稳定观察；③ 合规风险可控（`RISK-CONTROLS-DESIGN.md` + 免责声明）。

**及格线**：新平台接入只新增 `plugins/<id>/manifest.json` + 一个适配器文件，不改 `registry.ts` 主体与页面组件（E1 的验收尺子）。

**实施步骤（前置 E1 已落地）**：① 每个候选 = `platforms/<id>/manifest.json` + `adapters/<id>.rs`（登录 / 签到 / 额度 / 切号至少两项）；② 以「实验」级默认隐藏（设置里可开启），先选 MiniMax Code；③ 过准入门槛后升「社区 / 官方」，同步 README Playbook 与 `check:scope` 覆盖。

---

## 5. 排期与依赖（I1–I3）

```mermaid
flowchart LR
  I1["I1 止血与体检<br/>A1 A2 B1 C1 C2(min) D1(2 个客户端)"]
  I2["I2 可观测 + 插件骨架<br/>C3 C4 C5 B2 E1 D2 D4 A3"]
  I3["I3 生态与形态<br/>E2 E3 E4 F1 F2 F4 B4 G"]
  I1 --> I2 --> I3
  E1 -. "manifest 是 A3 的载体" .-> A3
  B4 -. "与 F4 同一对象" .-> F4
  C2 -. "trace_id 被 C3 消费" .-> C3
```

### 5.1 迭代总表

| 迭代 | 主题 | 放入条目 | 依赖 | 完成判据 |
|:--|:--|:--|:--|:--|
| **I1**（≈2 周） | 止血与体检 | A1 `doctor`、A2 漂移侦测（先 WB + Trae）、B1 Trae / Qoder 接入健康台账、C1 选号语义收口、C2 最小版 `route_decision`、D1 先做 Claude Code + Codex、顺手修开放 issue 体验项 | 无 | ①「切换报成功但实际失败」新 issue 为 0；② 任一失败 UI 能说出原因与下一步；③ `doctor` 文本可直接贴 issue；④ `cargo test` / `vitest` / `npm run build` 全绿 + 新增测试覆盖 A1/A2/C1 |
| **I2**（≈4 周） | 可观测 + 插件骨架 | C3 看板、C4 成本预算、C5 健壮性、B2 保活与防互踢、B3 失效四态、E1 平台 manifest 化、D2 / D4、A3 / A4 / A5 | I1 | ① 每个网关请求可解释、可回看；② 平台差异只在 manifest（新增平台改动文件数 ≤ 2）；③ 客户端接入可一键还原；④ 缓存命中率 P1 / P3 完成 |
| **I3**（≈6 周） | 生态与形态 | E2 / E3 / E4 插件目录与外部插件、F1 / F2 / F3、F4 + B4 加密备份迁移、G 1–2 个新平台插件、B5 预警、D5 接入向导 | I2 | ① 外部贡献者能按文档提交声明式插件；② 服务器部署可登录、可鉴权、可测通；③ 换机不重登全部账号 |

### 5.2 I1 详表（≈2 周）

| 时间 | 轨道 | 工作项 | 交付物 / 完成信号 |
|:--|:--|:--|:--|
| W1 前半 | WS-B | A1 `health_check.rs` 检查项 + 三个出口打通 | `doctor --json` 可跑；fixture 测过；脱敏红线过 |
| W1 前半 | WS-A | C1 先写 #286 复现单测（红） | 失败测试入库 |
| W1 前半 | WS-C | D1 新建 `agent_wiring.rs` + Claude Code 目标 | 单测：写入 → 回读 → 还原往返 |
| W1 后半 | WS-B | A2 `Precondition` 表 + `switch.rs` / `refresh.rs` 接入（先 WB + Trae） | 伪造漂移场景 0 写入；`err.upstream.changed` 有码有文案 |
| W1 后半 | WS-D | A1 UI（设置诊断卡 + 概览待办）；B1 账号抽屉时间线 | 原型断言 + vitest |
| W2 前半 | WS-B | B1 Trae / Qoder 事件写入 + 归因 | 三平台时间线可读 |
| W2 前半 | WS-A | C1 修复转绿 + 语义单测；C2 `route_decision` 最小 JSONL | #286 用例绿；每条请求有 `traceId` |
| W2 前半 | WS-C | D1 Codex 目标 + 回读校验 + 备份还原 | 2 个客户端接入可回滚 |
| W2 后半 | WS-B | B3 四态文案与错误码映射（含 #305 / #307） | 每个失败态有 `next_action` |
| W2 后半 | WS-D | C2 请求详情最小展示；体验项收口（#301 / #256 防重复测试） | 关掉能关的开放 issue |
| W2 末 | 全员 | 发布 `v2026.12.<…>`；复盘四问 | release notes 写明；`docs/README.md` 同步 |

**I1 DoD**：上表每条有单测或原型断言；`npm run build` + `cargo test --workspace --lib` 全绿；`doctor` 脱敏红线过；至少一条端到端演练：伪造上游漂移 → UI 显式提示 → `doctor` 输出可贴 issue。

### 5.3 I2 详表（≈4 周）

| 时间 | 轨道 | 工作项 | 交付物 / 完成信号 |
|:--|:--|:--|:--|
| W1 | WS-E | E1 schema + `platforms/<id>/manifest.json`（WorkBuddy 影子双读 + 对拍） | WorkBuddy 走 manifest 且零回归 |
| W1 | WS-A | C3 指标聚合口径确认 + C2 trace 接请求详情 | 账本可复算；请求页可看链路 |
| W1–W2 | WS-B | B2 回吸 / 活跃避让 / 阈值对齐 + B5 吊销前预警 | 切号回吸最新 token；活跃账号被跳过 |
| W2 | WS-E | E1 迁 Trae / Qoder / 外部三家；`check:scope` 改读 manifest；删旧表 | 删除旧表后全绿 |
| W2 | WS-C | D2 漂移检测 + D4 一键测通 | 配置被改有提示；测通分四类错误 |
| W2–W3 | WS-A | C4 价格表 + Key 预算 / 并发；C5 413 / 超时拆分 / keepalive / 错误脱敏 | 故障注入每类命中分支 |
| W3 | WS-A | C3 看板（TTFT / P95 / 成功率 / failover）+ 缓存命中率 P1 / P3 | 看板数 == 账本复算；无样本显示 `—` |
| W3 | WS-B | A3 `compat` 段 + A4 版本区间待办 + A5 golden 样本 | 3 份样本进 CI；越界有提示 |
| W3–W4 | WS-E | E1 收尾：外部平台演练「只新增 manifest + adapter」 | 改动文件数 ≤ 2 |
| W4 | WS-C / D | D1 补齐 OpenCode / DSH；D5 向导原型 | 4 客户端可一键接入；原型断言 |
| W4 末 | 全员 | 发布 + 复盘 | 见 §5.6 |

**I2 DoD**：任意网关请求在 UI 可回答「为什么是这个号 / 排除了谁」；平台差异只在 manifest；客户端接入可一键还原；缓存命中率 P1 / P3 完成；C5 故障注入全覆盖。

### 5.4 I3 详表（≈6 周）

| 时间 | 轨道 | 工作项 | 交付物 / 完成信号 |
|:--|:--|:--|:--|
| W1–W2 | WS-E | E2 外部插件清单 + 启停 / 排序；E3 信任 / 钉扎 / 审计 / 限流 | 未信任不执行；哈希不符拒绝；审计有记录 |
| W2–W3 | WS-B | B4 静态加密 + 本机快照加密；F4 导出加密备份 / 只读预检 / 迁移冻结 | 磁盘无明文 token；换机恢复成功；旧机刷新冻结 |
| W2–W3 | WS-B | F1 无客户端链路验证；F2 管理面 / 网关鉴权 | 非回环无 token 拒绝；回环正常 |
| W3–W4 | WS-D | F3 空态与 Docker 体验；D5 接入向导真机落地 | 原型断言 + 向导完成日志（本地） |
| W4–W5 | WS-E | E4 插件目录 / 贡献文档 / 分级；G MiniMax Code 插件（实验级） | 外部 PR 能按文档提交声明式插件 |
| W5–W6 | 全员 | G 第 2 个候选评估；全量回归；发布 + 复盘 | `cargo test` / `npm run build` / golden 全绿 |

**I3 DoD**：§5.1 完成判据全部勾选；所有新 spec 进 `docs/README.md`；旧状态行（如 `CACHE-HIT-RATE-PLAN` P1/P3）同步更新。

### 5.5 风险登记表

| 风险 | 概率 | 影响 | 缓解 |
|:--|:--|:--|:--|
| 迭代期间上游又来一次破坏性变更 | 高 | 中 | A1 / A2 先落地让现场可诊断；每迭代预留约 20% 容量给上游救火；A3 清单化后热修更快 |
| E1 manifest 化引入回归 | 中 | 高 | 影子双读 + 对拍一轮；按平台逐个迁；旧表保留到对拍全绿；每步可回退 |
| 静态加密迁移丢数据 | 低 | 极高 | 迁移前强制快照；两阶段只读预检；失败自动回滚副本；测试覆盖「无钥匙串降级」 |
| 插件开放后被滥用 / 供应链 | 中 | 高 | 声明式优先；外部默认不加载；显式信任 + SHA-256 钉扎 + 权限清单 + 审计；脚本插件推迟到威胁模型拍板后 |
| 并行会话改到同一文件产生冲突 | 中 | 中 | §3 工作流切分 + 共享热文件「先冻结签名、单路集中改」；遵循 `AGENTS.md` 并行提交约定 |
| 范围再次膨胀 | 中 | 中 | 总纲 §6 不做清单；新想法先进候选池，下迭代复盘再排 |
| 单人维护带宽 | 高 | 中 | 每迭代只承诺 §5.1 内条目；只够做一件事 = A1 + A2 |

### 5.6 每个迭代的发布检查单

1. `cargo test --workspace --lib` + `cargo fmt --check` + `npm run build` 全绿。
2. 改过 `docs/prototype/` 源文件 → `npm run proto:single` → 对应 `verify-*.cjs` 全绿。
3. 改行为的 spec 同步更新；新增 / 移动文档更新 `docs/README.md`。
4. 发布：`docs/releases/v2026.12.<时间>.md` + `src/data/release-notes.json`；版本号由 `stamp-version` 生成。
5. 复盘四问（见总纲 §5）写进迭代记录；更新问题聚类基线。

---

## 6. 度量与复盘

| 指标 | 基线（2026-12-16） | I1 后 | I2 后 | 取数方式 |
|:--|:--|:--|:--|:--|
| 开放 issue 中「兼容性 / 凭据 / 路由语义 / 稳定性」占比 | 约 13 / 21 | 不再新增 | 持续下降 | 每月人工盘点 |
| 「切换报成功但实际没成」类新 issue | #249 / #288 / #289 / #264 / #239 等 | **0** | 0 | issue 关键词 + 人工确认 |
| 凭据失效定位时间 | 依赖人工 grep 日志 | 打开账号抽屉可见时间线 | 加「近 24h 被吊销」聚合 | 账号详情抽屉可达性 |
| 网关请求可解释率 | 仅失败有 `attempts[].reason` | 关键路径有 `route_decision` | 100% 请求 | 账本字段是否存在 |
| 新平台接入改动文件数 | 多处注册表 + 页面 + 网关 | — | ≤ 2（manifest + 适配器） | PR diff 统计 |
| 客户端接入耗时 / 成功率 | 手写配置、无兜底 | 2 个客户端向导 | 4 个客户端 + 漂移修复 | 本地接入日志（不上传） |
| 发布频率中「上游变化修复」占比 | 12 月偏高 | 下降 | 继续下降 | release notes 标题归类 |
| 回归保护 | 2141 核心单测 + 108 前端 + 13 原型套件 | + A1/A2/C1 测试 | + golden 样本 | `pr-check.yml` |

**每期复盘四问**：① 这个迭代修的，有多少是在「追上游」？占比上升 → A3 / E1 优先级上调。② 有没有新的「静默失败」被用户发现？有 → 先补显式化，再加新功能。③ 新能力是否都带了「失败时用户怎么知道」？没有 → 不进下个迭代。④ 社区 PR / issue 的主题有没有变化？变了 → 重写问题聚类。

---

<a id="待拍板的决策点"></a>

## 7. 待拍板的决策点（第一期 1–8）

| # | 问题 | 推荐 | 选反的代价 |
|:--|:--|:--|:--|
| 1 | I1 只做「止血与体检」，不发新平台？ | **是** | 继续被上游变化拖着走，功能债越滚越大 |
| 2 | `doctor` 是否脱离 `UNIFIED-CONTROL-PLANE.md` 先独立落地？ | **是**（UCP 整体 P0 太重，doctor 是其 §10 里收益最高、成本最低的一块） | 等 UCP 拍板期间继续人工 grep 排障 |
| 3 | 兼容清单更新方式：内置版本化 + 本地覆写，还是加远程规则通道？ | **先内置 + 本地覆写**；远程只提示，不静默拉取代码 | 远程通道引入供应链 / 信任问题 |
| 4 | 平台插件化边界：先做 E1（内置 manifest 化）还是直接上外部插件？ | **先 E1**；外部脚本插件等威胁模型拍板 | 一上来做插件市场会拖慢稳定性主线 |
| 5 | 凭据静态加密主密钥方案：系统钥匙串 + AES-GCM envelope？ | **是**，三平台同一抽象；无钥匙串时拒绝启动或明示降级 | 明文 token + Docker 卷 + 备份三处暴露 |
| 6 | `$` 成本表来源：内置可编辑价格表，还是联网拉价格？ | **内置可编辑 + 本地积分单价估算**，不联网比价 | 联网拉价引入外部依赖与隐私面 |
| 7 | 远程访问（非回环）策略：默认禁止，开启必须设管理密码 / token？ | **是**（agent2api 复查 P0-1） | 局域网暴露即等于裸奔 |
| 8 | 迁移冻结（导出后暂停旧机后台刷新 / 签到直到手动恢复）是否做？ | **做**，放在 B4 / F4 同批 | 换机后新旧机互相顶号，用户以为是 bug |

> 第二期新增决策 DP-1～DP-16 见 [第二期·下](NEXT-DIRECTIONS-PHASE2-EXPANSION-2026-12.md#64-待拍板清单dp-1dp-16)；与既有 spec 的映射见总纲附录 D。

---

## 附录 A：立项时现状快照（2026-12-16）

> 本附录保留拆分前 `NEXT-DIRECTIONS-2026-12.md` §1.2–§1.4 的原始内容（均为 2026-12-16 核对口径）；其中的状态与数字是立项时快照，不代表当前实现。

### A.1 最近三个月的演进（从 git 历史看主题）

* **2026-09 中旬 → 10 月**：P0–P16 分期全部落地（P3 用量四视图、P4 账号抽屉 / 迁移向导 / 工具栏、P5 后端 `ProductSpec` 收敛、P6 命令面板、P7 全局备份、P8 会话工作台、P9 桌面悬浮窗、P10–P12 网关接入 / 模型禁用 / 请求代理、P13–P16 参考实现对齐）。

* **10 月下旬 → 11 月**：Qoder 平台完整接入、统一网关与命名空间模型、合规风控设置（三平台）、Agent 会话身份隔离、缓存命中率 P0/P2、账号故障自动切换（`auto_failover`，默认关）、Stream idle 超时、外部平台（豆包 / Loomy / 小浣熊）独立入口与统一网关。

* **12 月**：凭据健康台账（WorkBuddy 先行）、`needs_relogin` 硬过滤（D62）、从客户端导入不覆盖有效账号（D63）、Trae 切号 4014 互踢提示与设备标识重置（#304）、签到可观测性（#305 / #307）、豆包账号治理补齐、升级弹窗支持卡、回收站空态修复（#301）。

* **最新发布**：`v2026.12.161257`（2026-12-16）。12 月 14–16 日每天 2–3 个版本，节奏很快 ——**快，但相当比例的改动是在追上游变化**（见 §1）。

### A.2 现有工程护栏（执行基础）

| 层 | 现状 |
| ---- | ---- |
| CI | `.github/workflows/pr-check.yml`：`frontend` / `rust` / `rust-macos` / `rust-windows` / `pr-summary`；`npm run build` = `tsc` + 7 项契约检查（`check:api` / `check:docker` / `check:store-selectors` / `check:hooks` / `check:scope` / `check:npm-platforms` / `check:agent-sources` / `check:pages-base` / `check:proto`）+ `vitest` + `vite build` |
| 测试规模 | 核心库单测 2141 项（`cargo test -p buddy-switch-core --lib`）；前端 vitest 108 项；原型行为校验 13 套件 |
| 契约门禁 | `check:api`（前端 API 契约）、`check:scope`（作用域注册表 + 关键字 / 缓存 / 积分包 / 网关 URL）、`check:proto`（原型行为断言） |
| 文档体系 | `docs/specs/` 现行规格 + `docs/history/` 只读历史 + `docs/prototype/` 可点原型 + `docs/releases/` 每版说明；`docs/README.md` 为唯一索引 |

### A.3 既有方案 / 欠账清单（别重复造轮子）

| 文档 | 状态（2026-12-16 核对） | 与本文关系 |
| ---------------------------------------- | ------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------ |
| `UNIFIED-CONTROL-PLANE.md` | **待拍板**（2026-12-07）：控制面 Rust + sidecar 路由引擎、单监听、Config Arbiter、SQLite 七张表、健康度、里程碑 P0–P4 | 本文方向 C2 / E / F 与它部分重叠 ——**本文建议把其中「doctor」「route_decision」「Config Arbiter」提前独立落地**，不等整体拍板 |
| `CREDENTIAL-HEALTH.md` | **现行・部分落地**（2026-12-15）：WorkBuddy 已接入；Trae / Qoder 待接入 | 方向 B1 的直接来源 |
| `CACHE-HIT-RATE-PLAN.md` | **P0 / P2 已落地；P1（客户端三桶）/ P3（UI 全量）未做**；§12 仍有 2 项待定 | 方向 C3 |
| `ACCOUNT-FAILOVER.md` | **现行**（2026-10-30 落地）：`auto_failover` 默认 `false` | 方向 C1 / C5 的边界条件（不重复做） |
| `MODEL-LIMIT-PROBE-PLAN.md` | **现行**（P1–P3 已实现 + 账号页联动） | 方向 C1 / C3 的既有能力 |
| `POOL-PICK-EXCLUDE-PLAN.md` | **已落地**（2026-10-17 第四轮全部落地） | 方向 C1 只在它之上修 #286 的权重语义，**不是重做** |
| `CLIENTLESS-AUTH-PLAN.md` | **已落地**（2026-10-20，仅剩前端组件测试基建） | 方向 F1 不再是「拍板落地」，改为「验证 + 补远程鉴权」 |
| `KEY-PERMISSION-UI-DESIGN.md` | 功能已实现（`KeyActor` 统一四条产品线） | 方向 C4 的预算 / 成本在其之上扩展 |
| `EXTERNAL-CREDITS.md` | **现行**（2026-12-15）：三家余额查询、登录方式、豆包签到 / 账号治理 / 网关命名空间已实现 | 方向 G 的已有基础与边界 |
| `reference-agent2api-2026-11-28.md §9` | 复查后仍成立且未做的：**P0-1 管理面身份认证、P0-2 凭据静态加密、P0-3 路由决策可解释、P1-1 超时拆分、P1-5 美元成本核算、P2-1 国际化门禁、P2-4 产物同源门禁** | 分别并入方向 F2 / B4 / C2 / C5 / C4 / 工程杂项 |
| `reference-dsh-connect-2026-11-30.md §7` | 第 0–4 批外部通道治理建议（部分已修，其余按批次待办） | 并入方向 B / C5（外部通道的冷却、并发闸、错误码可读化） |