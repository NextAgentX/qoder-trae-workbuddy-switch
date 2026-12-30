# 词汇表（P0 冻结）

> **状态**：已冻结（2026-10-03，P0 产出）；**2026-10-14 增补**「命名空间」一词（P16 统一网关引入）；**2026-10-30 增补**「网关流式失败」6 词（issue #129，见文末附节）；**2026-12-17 增补**「三轴与控制台词汇」6 词（IR-1 落地，见 §7）；**2026-12-30 增补**「双上游融合扩展词汇」12 词与融合运行补充词 12 词（G0.3 落地，见 §8，依据 `DUAL-UPSTREAM-FUSION-ARCH.md` §3.2 与 D64–D81）。
> **约束**：新代码一律用「新词汇」；「旧词汇」只允许出现在兼容层，并按「删除时点」清退。
> **配套代码**：`src/lib/scope.ts`（作用域）· `src/lib/platforms/registry.ts`（平台与能力）· `crates/buddy-switch-core/src/modules/gateway_namespace.rs`（命名空间）。
> **门禁**：`npm run check:scope`（`check-scope-registry.cjs` 当前注册 **340** 条主断言；另由 `npm run check:governance` 词法与治理门禁脚本串联执行，见 §8.2）。

## 1. 五个层级（别混）

| 层 | 词 | 含义 | 取值示例 |
|:---|:---|:---|:---|
| L1 | **平台**（Platform / Product） | 一条产品线 | `workbuddy` / `trae` |
| L2 | **区域**（Region） | 同一平台的两个版本 | `cn` / `global` |
| L3 | **作用域**（Scope） | **平台 × 区域** = 「数据从哪来」 | `wb-cn` / `trae-global` |
| L4 | **目的地**（Destination） | 侧栏的一级页面 | `accounts` / `usage` / `settings` |
| L5 | **视图参数**（View param） | 同一页面里「怎么看」 | 时间范围 / 数据来源 / 合并态 |

⚠️ **L3 与 L5 最容易混**：

- **作用域决定数据从哪来**（实体归属）⇒ 进 **URL 路径段**（`/s/wb-cn/accounts`）；
- **视图参数只决定怎么看** ⇒ 留在查询参数或页内 state，**不进路径**。

判据：**换一个值，会不会导致"取的是另一份数据"？** 会 ⇒ 作用域；不会 ⇒ 视图参数。

## 2. 平台 vs 程序位（**两个不同的东西**）

| 词 | 定义 | 本仓取值 |
|:---|:---|:---|
| **平台** | 产品线 | `workbuddy`、`trae` |
| **程序位**（Program） | **账号落到哪个客户端** | WB 侧：WorkBuddy 桌面 / CodeBuddy IDE(CN) / CodeBuddy CLI / VS Code CodeBuddy 扩展 / JetBrains CodeBuddy 插件；Trae 侧：TraeWork / TraeCode |

⚠️ 程序位**不是**平台的下级分类，而是**账号的属性**（一个账号可绑 0..N 个程序位）。
⚠️ VS Code CodeBuddy 插件、JetBrains IDE 插件**已于 2026-10-09 落地**（注册表里两条均 `status: "available"`）——
本表原写「当前不存在」，2026-10-14 复核更正。

## 2.1 命名空间（Namespace）—— 与作用域**同形**，但**不是**作用域

> 2026-10-14 新增（P16 统一网关引入）。定义在 `crates/buddy-switch-core/src/modules/gateway_namespace.rs`。

| 词 | 定义 | 取值 |
|:---|:---|:---|
| **命名空间**（Namespace） | **统一网关**（端口 `57892`）里，**模型 id 的来源前缀** —— 让 id 自己携带「这条模型来自哪套上游」 | 默认 4 条：`wb-cn` / `wb-global` / `trae-cn` / `trae-global`；可选 4 条：`traework-cn` / `traework-global` / `traecode-cn` / `traecode-global` |

★★ **它与作用域的字面量逐字相同（`wb-cn` 既是作用域也是命名空间），但语义完全不同，别混**：

| | 作用域 `Scope` | 命名空间 `Namespace` |
|:---|:---|:---|
| 回答什么 | 「**界面现在管哪套数据**」 | 「**这条模型请求该发给哪套上游**」 |
| 归属 | 前端路由 / 视图（进 URL 路径段 `/s/wb-cn/…`） | 网关请求解析（进模型名 `wb-cn/deepseek-…`；兼容旧 `wb-cn:…`） |
| 载体 | `src/lib/scope.ts` | `gateway_namespace.rs` |
| 与 Key 的关系 | 无关 | **统一 Key 授权的是命名空间集合**（一把 Key 可同时授权 `wb-*` 与 `trae-*`） |

★ **命名空间 = `{客户端名}-{区域}`**，**两层**：派生层由 `Scope::all()` 生成（新增平台自动出现，零手写）；扩展层是平台内部额外程序线（当前只有 Trae 两条老程序线，手写、**默认关**）。

⚠️ **三条硬规则**（违反即静默走错池）：

1. **解析只做整段精确匹配，禁止前缀匹配** —— `trae` / `traework` / `traecode` **互为前缀**；
2. **禁止用 `TraeVariant::parse` / `TraeProgram::parse` 反推** —— 那是**宽容**解析，会把 `traework-cn` 吞进去；
3. **区域轴与程序位轴的映射一律经既有派生函数**（`Scope::wb_region` / `Scope::trae_region` / `variant_for_program`），**不手搓字符串**。

⚠️ **与 WB 旧前缀（`cn:` / `global:`）不是一回事**：旧前缀属 **WB 独立端口**，语义是「跨域重路由」；命名空间属**统一网关**，语义是「选择来源」。**两套前缀不跨入口混用**。

## 3. 能力（Capability）vs 偏好（Preference）—— **别混**

| | 能力 `capabilities` | 偏好 `preferences` |
|:---|:---|:---|
| 谁决定 | **平台固有** | **用户自己选** |
| 存放 | `PLATFORM_DESCRIPTORS`（代码） | localStorage |
| 改错了会怎样 | **代码错**：不该有的功能出现了 | 只是显示变化，**数据与账号库不受影响** |
| 校验位置 | **后端命令分发层** | 纯前端 |

**能力枚举**（`registry.ts` 的 `Capability`）：
`checkin` · `travel` · `credits` · `oauth` · `gateway` · `autoRotate` · `sessionCopy`

⚠️ `sessionCopy` **只有 WorkBuddy 有**，且精确到 **WorkBuddy 桌面**（CodeBuddy IDE / CLI 都没有）——
见 PLAN §3.15 的能力边界。

**反例（P15 之后新增，别搞混）**：「客户端会话监听」**不是**能力，而是**偏好驱动的动作**。

| 为什么不进 `Capability` | 说明 |
|:---|:---|
| 它与**平台**无关 | 任何平台只要有 WorkBuddy 客户端就能开 |
| 它问的是**用户同不同意**，不是「这个平台支不支持」 | 开启会**改写上游客户端的配置文件**（装 hook），属于「必须显式同意」的动作，载体是 `app_prefs.watch_agent_sessions`（**默认 `false`**） |
| 它的「关了会怎样」与偏好一致 | 关掉 = 卸 hook + 不再监听；**账号库与会话数据不受影响**（与偏好那一列的性质吻合） |

## 4. 旧词汇 → 新词汇（含**删除时点**）

| 旧 | 新 | 为什么改 | 删除时点 |
|:---|:---|:---|:---|
| `variant`（散落各处） | `region`（区域）/ `program`（程序位） | **一个词被用来表达两个概念** —— 这是最要命的混淆 | **P2** |
| `Product`（`App.tsx` 局部类型） | `Product`（`platforms/registry.ts`） | 类型搬家，消除重复定义 | ✅ **P2 已完成**（`App.tsx` 改为 `import`） |
| `PRODUCT_NAV` / `PRODUCT_LABEL_KEY` / `PRODUCT_HOME`（`App.tsx`） | `PlatformDescriptor` 的字段 | 收进注册表，新增平台不再改 `App.tsx` | ✅ **P2 已完成**（三者均已删除：侧栏由 `DESTINATIONS` + `DEST_META` 生成；显示名与首页走 `platformDescriptor()`） |
| `TraeVariant`（及 `TraeVariantId`） | `program`（Trae 侧程序位） | 名字里的 `Variant` 是旧的模糊词 | **P2**（`TraeVariantId` 仍在 `trae-types.ts`，改名属收尾项） |
| 路由 `/trae/accounts` | `/s/trae-cn/accounts` | 让作用域进 URL（唯一真值） | **不删** —— 旧路由保留为**重定向**（D4） |
| 旧命令名（`checkin` / `trae_checkin`…） | `*_for(scope, …)` | 统一签名 | **不删** —— 保留为**别名转发**（§2.5），且**硬编码自己的 scope** |

⚠️ **`variant` 的两种含义必须拆开**（这是本表的重点）：

- 指「国内版 / 国际版」⇒ 用 **`region`**；
- 指「TraeWork / TraeCode」⇒ 用 **`program`**。

⚠️ 后端已有 `region` 参数（如 `authenticated_post_for(region, …)`），与前端 `region` **同义** ⇒ 保持一致，不要另造词。

## 5. 作用域字面量规则

- 形如 `{平台短标识}-{区域}`：`wb-cn` / `wb-global` / `trae-cn` / `trae-global`；
- 短标识映射**只在 `registry.ts` 一处**（`PLATFORM_SLUG` / `SLUG_TO_PRODUCT`）——
  别在别处再写 `"wb"` 字面量，否则「改标识」会变成全仓搜索；
- **解析必须 fail-closed**：非法值返回 `null`，**不许 `?? DEFAULT_SCOPE`** ——
  那等于把 fail-closed 又变回 fail-open，而静默回落会把数据写进**错误的库**；
- **默认值不写进 URL**（§3.1 规则 3）。

## 6. 「不劫持」的定义（D29 拍板）

**不改 hosts / 不做 DNS 劫持 / 不做透明代理**；只接受客户端**主动**把请求交给网关
（配代理或配 base URL）。

⚠️ 与之相对：**「用户显式信任 CA 的中间人」不算劫持**（D33 宽口径）——
判据是**知情 / 影响范围 / 可撤**三条，**不是「是否解密」**。

## 附：网关流式失败术语（issue #129，2026-10-30 增补）

> 这一节的词**只允许**在「网关把上游字节转给客户端」这条链路上用；别挪去描述 UI 状态。
> 代码落点：[`ACCOUNT-FAILOVER.md`](ACCOUNT-FAILOVER.md)、`crates/buddy-switch-gateway/src/failover.rs`。

| 词 | 定义 | 别混成 |
|:---|:---|:---|
| **首帧**（first frame） | 上游 SSE 响应体里**第一块被读取的字节**。它到达时 `200 + text/event-stream` 尚未写回客户端 | 「首字节延迟（TTFB）」是**耗时指标**，不是这一块字节 |
| **首帧前 / 首帧后** | 以「网关是否已把响应头交给 axum」为界。这条界线决定**还能不能换号** | 「请求前 / 请求后」 |
| **换号**（rotate） | 丢弃当前账号的这次尝试，改用池里**另一个**账号重发同一份请求 | 「降级（fallback）」是换**模型**；两者正交，且降级在换号外层 |
| **整步重跑**（whole-step rerun） | 客户端重试语义：丢弃本次已收到的全部输出，从同一份历史重新请求一次 | 「续写」—— 协议上不成立（无 assistant 前缀续写） |
| **静默截断** | 上游断流后网关仍补终止标记 ⇒ 客户端判「模型说完了」，既不报错也不重试 | 「硬中断」是**可见的**失败（客户端拿到错误并决定重试） |
| **自动切换**（auto_failover） | 开关名：把流中途的账号故障变成**可重试错误** + 换号 + 客户端整步重跑。默认关 | 「自动重试」—— 重试发生在客户端，网关只负责把失败**说清楚** |

⚠️ 两条易错：

- **「换号」不等于「重试」**：网关的换号发生在**首帧前**（真换了账号）；首帧后网关只能让失败变成可重试，真正重跑的是客户端；
- **「静默」只允许对外**：开关开启时对客户端静默的是**实现细节**，对运维必须完全透明（冷却 / 粘性解绑 / `last_error` / 日志状态码，见 `ACCOUNT-FAILOVER.md` §6）。

## 7. 三轴与控制台词汇（2026-12-17 增补，IR-1 落地）

> 依据：[`INTERACTION-REDESIGN-2026-12.md`](INTERACTION-REDESIGN-2026-12.md) §3 与 [`NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md`](NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md) §1.4。**先分三轴，再谈层级**：三者回答不同问题，**都不是「第三层账号作用域」**，账号空间与工作区**都不是插件**。

| 词 | 定义 | 代码 / 存储字段 | 别混成 |
|:---|:---|:---|:---|
| **三轴模型** | 数据轴（账号空间）/ 配置轴（工作区）/ 能力轴（扩展）三分：数据分区、配置覆写层、能力适配器 | UI 概念（`src/lib/axes.ts`）；边界见 PLATFORM §1.4 | 「三个层级」「三个账号作用域」 |
| **账号空间** | 数据轴的**界面文案**：用户看到的「管哪一套账号 / 额度 / 网关数据源」；技术实体仍是 **作用域 `scope`**（`wb-cn` 等） | 界面用「账号空间」；代码/URL/字段沿用 `scope` / `Scope` | 「工作区」（配置轴）、「命名空间」（网关模型前缀） |
| **工作区**（项目 Profile） | 配置轴的**界面文案**：项目级配置覆写层（`.buddy/profile.json` + 个人 `.buddy/profile.local.json`）；顶栏为**被动 chip**「工作区 · 配置 · 自动跟随」 | 数据实体 `Profile`；运行时按请求 `cwdPrefix` / overlay 解析，顶栏状态不是运行时来源 | 「作用域」（不改账号数据源与登录态）、「插件」 |
| **个人覆写层** | 工作区 Profile 的个人覆写文件 `.buddy/profile.local.json`，**不入库**（`.gitignore`） | `.buddy/profile.local.json` | 团队共享的 `.buddy/profile.json` |
| **用途分组** | 「扩展」页按**用途**组织的主界面分组：账号与平台 / 接入与协议 / 路由与隐私 / 工具与导出（+ 全部）；`kind` 属技术信息，只进详情 | 界面分组；`kind` 仅详情「技术信息」 | 「`kind` 导航」「插件市场分类」 |
| **授权范围** | 插件能力授权抽屉里的用户选择：拒绝 / 仅本次允许 / 始终允许（及撤销），全部写审计 | 界面文案「授权范围」 | 「作用域 `scope`」（账号空间） |

⚠️ **判据**：换一个**账号空间** ⇒ 换一份账号 / 凭据 / 额度数据；换一个**工作区** ⇒ 只换配置覆写（默认模型 / MCP / 路由规则组 / 中间件开关 / wiring），**不动数据**；换一个**扩展** ⇒ 只换能力适配器，不持有账号库与凭据。三轴边界见 PLATFORM §1.4。

## 8. 双上游融合扩展词汇（2026-12-30 G0.3 增补）

> 依据：[`DUAL-UPSTREAM-FUSION-ARCH.md`](DUAL-UPSTREAM-FUSION-ARCH.md) §3.2（12 个正式词条原样并入）与 D64–D81 拍板结论。**先加词再写码**：以下新术语的代码标识与含义以本表为准，禁止与平台层级 `平台`/`作用域`/`工作区` 或旧插件分类混用。

### 8.1 §3.2 正式新词表（12 词，原样并入）

| 词 | 定义 | 代码 / 存储字段 | 别混成 |
|:---|:---|:---|:---|
| **AI 客户端** | 运行在本机或远端的第三方 AI 编程助手产品（对应 cc-switch `AppType` 20 项与 Magpie `agent` 扩展项，如 `claude`、`codex`、`gemini`、`stepcode`、`opencode`、`openclaw`、`hermes` 等）。是配置写入与会话读取的目标。 | `AgentClient` / `agent_client_id` / `client_id` | 绝不叫 `平台` / `platform`（L1 产品线）；绝不叫 `程序位`（WB/IDE/CLI 程序形态槽位） |
| **AI 客户端规格** | 某个 AI 客户端的配置文件格式、路径解析、可写键、`local_proxy` / `route_mode` / `stack` / `desktop_app` / `restart_to_apply` 等能力布尔轴集合（并入 `agent_wiring` 描述符与 `AppCaps`）。 | `AgentClientSpec` / `client_caps` | 不叫 `capabilities`（本仓 `能力 capabilities` 专指平台固有功能 `hasCapability()`） |
| **路由组** | 对外暴露为虚拟模型 `group/<id>`（或兼容前缀别名）的一组跨供应商、跨模型、跨账号候选座位集合，自带策略、亲和、规则、分类器与终审配置。 | `RoutingGroup` / `routing_group` | 不与 `用途分组`（UI 展示归类）或 `Key Group`（密钥分组）混同 |
| **座位（候选座位）** | 统一路由引擎中可被排序、挑选与跳过的最小执行单元：可能是某供应商的一把 API Key、一个订阅 OAuth 账号，或一个 Bun 外部插件账号绑定。`Seat` 实现与底层凭证解耦，携带窗口大小、实时价格、配额节奏、TTFT/TPS 指标与标签。 | `Seat` | 不叫 `账号`（无 Key 的纯 API Key 不是账号）；不直接替代五段管线内部跨层携带元数据的 `Candidate`（`Seat` 在 Planner 解析后映射为 `Candidate`） |
| **首内容** | 上游流中**首个非空正文增量、思考增量或工具调用增量**到达的时刻与超时预算。区别于「首帧」（可能只是 SSE 心跳、role 空块或 usage 空壳）。超时上限 ≤ 600s。 | `first_content` / `first_content_ms` / `first_content_timeout` | 不修改冻结词「首帧」的字节边界定义 |
| **特性插件（内置特性插件）** | 编译进主二进制、通过 `FeaturePluginRuntime`（DAG 依赖、Manifest、设置 Schema）启停的内置功能模块（对应 Magpie `pluginrt` 的 15 个业务特性插件）。在 UI 归入扩展页「**功能特性**」页签（吸收本仓原「功能插件卡」）。 | `FeaturePlugin` / `feature_plugin` | UI 文案不再笼统叫「插件」；不叫「Agent 插件」 |
| **外部插件** | 运行在主进程之外或沙箱内的第三方代码插件包：① Bun 宿主运行的 OpenCode / Pi 兼容插件；② QuickJS 沙箱运行的中间件 / 自定义策略 / 用量观察器包。在 UI 归入扩展页「**外部插件**」页签。 | `ExternalPlugin` / `external_plugin` | 不与「Agent 插件」或「特性插件」混用同一个 `plugins` 开关 map |
| **中间件** | 挂在网关五段管线指定钩子点（`onRequest` / `onProvider` / `onAccount` / `onEvent` / `onResponse`）对请求体、候选选择、账号挑选或流式事件做受限变换的逻辑单元（内置 Rust 中间件与外部 QuickJS 中间件走同一 trait）。 | `Middleware` / `middleware` | 不叫 `interceptor` 混用旧名；与出站修正器 `OutboundMutator`（对特定上游协议的字段改写规则）区分 |
| **所有权轨道** | 一个订阅型供给来源（如 Antigravity / Copilot / Codex 插件）由谁提供执行实现：本仓原生 Rust 内置（`native_builtin`，默认）还是外部 Bun 社区插件（`bun_plugin`）。决定导入迁移与停用策略，防上游强制 `MoveRetiring`（见 D67）。 | `ownership`（取值 `native_builtin` \| `bun_plugin`） | 不叫 `来源类型`（来源类型仍是 API Key / 订阅 OAuth / 插件三类） |
| **授权范围** | 外部插件、MCP 或子 Key 被授予的能力范围（如 `skills:read`、`keyMCPRoutes`）。OAuth 的 scope 译作「授权范围」，绝不译作「作用域」。 | `grant_scope`（复用既有中文词「授权范围」，代码沿用本仓已有字段） | 不译作 `作用域` / `Scope`（L3 `wb-cn` 专用） |
| **个人覆写层** | 项目 `Profile` 在本机的私有覆写层（含本机密钥引用、本机路径差异），**不参与团队云同步共享层上传**（见 D64）。 | `personal_override`（沿用既有概念，文件名 `.buddy/profile.local.json`） | 不叫「个人配置库」另起名字 |
| **记忆笔记** | 带 frontmatter 与类型的长期记忆条目，归属范围三选一：`global`、`project:<git-remote-key>`、`agent:<agent_client_id>`；生命周期 `candidate → active / archived / superseded`，用户手写或 `pinned` 笔记永不自动改写。 | `MemoryNote` / `memory_note` | 不与 Prompt 库 / Instructions 提示词资产混为一谈 |

### 8.2 双上游运行与兼容词补充表（12 词）及词法门禁

| 词 | 定义 | 代码 / 存储字段 | 别混成 |
|:---|:---|:---|:---|
| **Magpie（上游参考实现代号）** | 固定基线 `yetone/magpie` 上游产品的名称；在本仓文档、模块注释与兼容端点路径（`/v1/magpie/*`、`magpie://` 深链）中作为上游兼容命名空间标识出现。融合进本仓产品后界面统称「本仓网关 / 本仓供应商」，不把本仓产品改名为 Magpie。 | 兼容标识 `magpie`（仅限兼容路由前缀、scheme、上游出处注释） | 不把 L1 平台 `workbuddy` / `trae` 改名成 `magpie`；不在用户可见产品名里混称 |
| **held Key（暂扣/受限 Key）** | 因预算耗尽、风控或状态暂扣而不能参与正常转发/部分受保护端点的访问 Key；held Key 访问受保护管理或路由事件端点按上游规则拒绝（403），不能被 `auto_failover` 绕过。 | Key 状态判定 / `fusion_route_events` access 检查 | 不等同于「禁用 Key」（`enabled=false`）；不等同于会话冷却 `gateway_rests` |
| **Tree 差分（目录树差分）** | 以确定性目录树序列化流（含文件相对路径、权限与内容哈希）为基准的差分升级模式，补丁带 `tree: true` 与 `base`/`target` Tree 流 SHA-256，区别于单个可执行文件字节补丁。 | `tree_mode` / `patch.tree` / `tree_of_dir` | 不与普通单文件二进制 diff 混称；Tree 模式升级解包目标是目录而非单文件 |
| **Carry（会话交接）** | 把一个 AI 客户端的会话上下文交接给另一个 AI 客户端继续：L1 摘要交接包、L2 原生转录写入、L3 官方 CLI 导入（D69）。 | `CarryPlan` / `carry` / `session_carry` | 不是「会话导出 Markdown」单向只读导出；也不是会话目录原位重命名（Relocate） |
| **Skill Router（技能路由器）** | 根据任务意图在 Library 技能库中选择并组合技能条目、按环境版本白名单裁剪的检索与编排层。 | `SkillRouter` / `skill_router` | 不等同于 HTTP 网关请求路由，也不等同于技能包 tar.gz 分发 |
| **一次性审批消费** | 技能安装/外部调用申请状态机 `Pending → Approved → Consumed`（或 `Pending → Denied`）中，`Approved` 只能被 `consume_once` 消费一次，重复消费必须拒绝并保留状态。 | `RequestRegistry::consume_once` / `RequestState::Consumed` | 不同于持久开关「记住允许」；已消费不可回退为 Approved 重放 |
| **模式栈（Mode / ModeStack）** | 客户端接入网关的三种状态模式（直连/路由/栈式双指针）与 `live-state.json` 持久化状态机，保证崩溃后按指针恢复不撕裂。 | `Mode` / `LiveState` / `fusion_mode_stack` | 这里的「模式」指**接入状态模式**，不是 L1 平台区域模式或授权登录模式 |
| **DotEnv 解析方言（DotEnvDialect）** | `.env` 文本解析语义基准枚举：默认 `MagpieGo`（Magpie `internal/edit/env.go` 语义，200 向量全一致），显式兼容选项 `CcGemini` / `CcLive`（COMP-01 拍板口径）。 | `DotEnvDialect::{MagpieGo, CcGemini, CcLive}` | 不是按扩展名 `.env` 推断文档类型的 `DocKind`（`infer_doc_kind` 只管预检格式选择） |
| **路由事件游标（epoch:seq）** | `/v1/magpie/route-events` SSE 流中每条事件的全局逻辑序号，带 epoch 代次防止进程重启后序号回绕；客户端断连凭游标补拉，过期游标返回 `reset` 重置。 | `epoch:seq` / `after` / `Last-Event-ID` | 不是时间戳毫秒；不承诺跨 epoch 严格连续序号 |
| **请求内故障转移（首帧前）** | 在响应头交付 axum 之前，请求生命周期内换候选重试的机制，默认开启且受尝试预算约束；与首帧后 `auto_failover`（默认关，D52/D74）严格分开。 | `CommitPoint` / `committed` / 首帧前重试预算 | 不等于首帧后「自动换号」（后者默认关且需客户端整步重跑） |
| **13 非 Smart 策略** | 上游路由策略表中除 `Smart` 外的 13 种显式确定性选择策略（含 NGINX 平滑加权轮询 SWRR、fast TTFT+TPS、fit 窗口、最便宜/免费优先等），区别于本仓旧五段管线的部分同名近似实现。 | `Strategy` / `fusion_routing_netproxy` 策略枚举 | 不等于 `plugin_host` `builtin.rs` 旧的 5 个 `strategy-*` 字符串 ID |
| **兼容深链 scheme** | 深链导入协议的 scheme 角色划分：`buddy-switch://` 为本仓默认自有主 scheme；`ccswitch://` 与 `magpie://` 仅在用户显式开启或选择转发时兼容处理（D76）。 | `buddy-switch://` / `ccswitch://` / `magpie://` | 不把 `ccswitch://` 在安装时强制默认抢占；不远程拉取 `configUrl` |

### 8.3 词法门禁落点（2026-12-30）

本节词目由 `scripts/check-fusion-governance.cjs`（`npm run check:governance`，已串联进 `npm run check:scope`）自动核验：
1. §8.1 全部 12 个正式词条与 §8.2 全部 12 个补充词目（含 `Magpie` 词目）必须在表中存在且四列完整；
2. Wave 8 新增核心/网关融合目录禁止声明名为 `AppType` 的新枚举/结构体（防与 L1 `平台` 混淆），禁止新增 `todo!(` / `unimplemented!(`；
3. `src/v4/features/fusion/` 前端面板禁止绕过五层 API 直接 import `@tauri-apps` `invoke`（统一走 `src/lib/api` wrapper），禁止使用原生 `<details>` 或 `window.confirm(`；
4. `DECISIONS.md` 标题范围必须为 `D1–D81` 且 `D64`～`D81` 各唯一出现一次。

## 9. 本表怎么用

1. **写新代码前**：查第 1、2 节确认层级，别把视图参数当作用域；
2. **改平台差异时**：查第 3 节 —— 用 `hasCapability()`，**别写 `product === "trae"`**；
3. **看到 `variant`**：查第 4 节拆成 `region` 或 `program`；
4. **新增词汇**：先加进本表再写代码 —— **表里没有的词，代码里不许出现**。
