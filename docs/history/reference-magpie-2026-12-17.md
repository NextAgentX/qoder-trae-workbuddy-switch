# 外部参考：yetone/magpie —— 可借鉴 / 可移植项与超越策略

> 状态：只读历史（不再更新）—— 2026-12-17 一次性外部调研。后续若要立项，以新写的 `docs/specs/` 设计稿为准。
>
> 调研日期：**2026-12-17** ｜ 对象：`https://github.com/yetone/magpie`（MIT；约 49.6k★ / 4.7k fork / 12,717 commits / 7,089 open issues，GitHub 页面当日抓取）+ `https://github.com/magpie-community/plugins`
> 方法：公开 README、`usemagpie.ai/docs/zh`（start / intent / plugins / privacy）、community plugins README、GitHub issues 首屏；对照本仓 `main`（`8c6d4b91`，2026-12-17）源码与 `docs/specs/`。
> 证据分级：**【文档】**= magpie 官方 README / 文档；**【仓库树】**= GitHub 目录结构；**【经验】**= magpie 自身 issue / 社区事件；**【本仓】**= 本仓源码 / docs 实测。
> 结论口径：只搬与本仓「本机多账号控制面」定位一致、且不踩 `NEXT-DIRECTIONS-2026-12.md` §6 红线的部分；产品形态不照搬。

---

## 0. 结论先行

1. **magpie 值得搬的不是「大而全」，而是五层「网关产品化」能力**：
   ① 网关中间件管线（`onRequest` / `onEvent` / `onResponse` + 一组现成的 middleware）；
   ② 隐私遮罩（稳定占位符 + 流式/工具参数回填 + fail-closed + 可审计）；
   ③ 路由策略与**确定性**规则（不是 LLM 意图路由）；
   ④ 协议 / SSE / 故障转移的边界处理；
   ⑤ 上下文洞察、请求归档、OTLP、单请求路由解释。
2. **选号内核已经对齐过一轮**：本仓 `crates/buddy-switch-gateway/src/pool/pick.rs` 自述移植自参考实现 `internal/pool/pick.go`（四因子 + 成本分层 + Top-N 短名单 + 加权抽签 + 防惊群）；`sticky.rs` 自述移植自 `internal/session`；`session_headers.rs` 对照 `internal/upstream/headers.go`【本仓】。⇒ 算法本身不用再抄，差的是**策略外显、规则、缓存经济学与解释**。
3. **最紧迫的不是新功能，是网关健壮性**：magpie issue 首屏直接给出了几类本仓同样可能踩的坑（首字节前不换号、重启后首请求撞额度耗尽号、指数退避一次成功清零、SSE lone CR 丢 tool call、大 JSON 逐行 O(n²)）【经验】。这些应先变成回归用例，不等用户报错。
4. **最能「超越」的四件事，magpie 都不做**：账号生命周期治理（切号 / 签到 / 保活 / 防互踢 / 健康台账）、合规风控（节奏 / 抖动 / 并发闸 / 设备一致 / 风险等级）、本地可信（零遥测、静态加密、失败可读、doctor）、会话与程序位场景厚度。一句话：**magpie 管「借」，Buddy Switch 管「养」——把账号养好，再借给所有 Agent。**
5. **明确不搬**：70+ 供应商 / 100+ Agent 适配、LLM 意图路由、Bun/JS 插件宿主与社区自动更新、读客户端登录态自动扩池、PostHog 计数、模拟客户端类 provider。

**一页排期**

| 批次 | 主题 | 条目 |
|:--|:--|:--|
| **M1**（≈2 周） | 网关底座健壮性 + 中间件骨架 | D1–D4、A1、A2 首批 3 个、C3、E5 |
| **M2**（≈4 周） | 差异化：隐私遮罩 + 可解释 + 规则 | B1–B4、F1、F2、E1/E2、C1/C2 |
| **M3**（≈6 周） | 形态与生态 | G1/G2、F3、F4、E3/E4、D5、H1 |

---

## 1. 对象速写：magpie 是什么

**定位**【文档】：*Pool every plan you pay for — Claude, ChatGPT, Copilot, GLM Coding Plan, Kimi Code and more — and use them in any agent: Claude Code, Codex, Claude Desktop… When one runs out, the next takes over.*（把买过的套餐汇成一池，任意 Agent 都能用；一个用完下一个接上。）

| 维度 | 事实（2026-12-17 抓取） |
|:--|:--|
| 许可 / 形态 | MIT；Go + Bun 插件宿主；桌面 App / TUI / web UI / CLI / Docker / Termux；macOS 12+、Windows 10+、Linux |
| 规模 | ~49.6k★、4.7k fork、12,717 commits、**7,089 open issues**（其中不少是带修复分支的 issue）/ 11 open PR |
| 协议 | 四个：OpenAI Chat、OpenAI Responses、Anthropic Messages、Google Gemini；**双向互转**（流式、工具调用、reasoning 都在内） |
| 入口 | 单网关 `127.0.0.1:3425`；另支持局域网共享 / 远程 |
| 供给 | 近 70 个厂商预设 + 订阅登录（Claude / ChatGPT / Copilot / Cursor / Grok / Devin / Gemini / Antigravity 等）+ 本地 Ollama / LM Studio + 自定义兼容 URL；`magpie-community/plugins` 另提供 50+ provider 插件 |
| 路由 | 路由组（可嵌套，最多 8 层）+ 10 种策略：smart / order / drain / pace-drain / rotate / usage / pace / weight / fast / cheap / free-cheap / fit + 会话保持 5 档 + 规则（tokens / 图片 / 推理 / Agent / 意图 / 压缩 / 文件夹 / 时段）|
| 扩展 | 插件（OpenCode v1 provider 插件 + pi 扩展包，运行在 Bun）、网关中间件（`onRequest` / `onEvent` / `onResponse`）、库（skills / MCP / 规则 / 指令）|
| 安全 / 隐私 | 隐私遮罩（默认关）、OTLP 导出（默认关）、请求归档（默认关，1 GiB 环形）；**正式版默认 PostHog 每日计数**、合作伙伴跳转统计、插件/分组上报（可关）|
| 观测 | 用量（按 Agent × 模型 token / 缓存 / 费用）、上下文洞察（提示词构成 + 评分）、路由页实时解释、请求归档 |
| 工程 | CLI 全量对等、TUI、`daemon install`、便携模式、数据目录迁移、WebDAV / S3 / Azure Blob / GitHub 同步、自动更新（SHA-256 + ed25519 签名 + SLSA attestation）|

**结构判断**（【仓库树】`internal/` 目录）：`gateway` / `routes` / `middleware` / `gwmw`、`masking` / `redact` / `pii`、`plugin` / `pluginrt`、`provider`、`profile`、`sessions`、`library`、`budget`、`gwbudget`、`otlp`、`netproxy` / `netguard`、`agent` / `agentenv` / `agentplug`、`daemon`、`clav…` 等——是一个把「网关 + 配模 + 订阅池 + 隐私 + 生态」全部吃下的**大而全**项目。

**它的软肋**（后文会展开）：
- **不管账号**：只消费客户端已有登录态（读 Keychain / 配置文件），不做切号、签到、保活、防互踢、设备一致性——这些正是 Buddy Switch 的主场。
- **状态可信度被速度稀释**：7,089 open issues 是功能蔓延的警钟；社区插件还出现过「模拟客户端直连导致封号、官方下架」（`magpie-community/plugins` README：`antigravity` 已 `Withdrawn for new users: Google suspends accounts it sees used this way`）【文档】。
- **默认遥测**：正式版默认 PostHog 计数（可关）【文档】；与本仓「数据只落本机」的卖点相反。

---

## 2. 本仓 vs magpie：先看已经有什么（防止重复造轮子）

| 域 | magpie 做法（证据） | Buddy Switch 现状（本仓） | 判定 |
|:--|:--|:--|:--|
| 选号内核 | `internal/pool/pick.go` 四因子 + 短名单 + 加权抽签；会话粘性 | `gateway/src/pool/pick.rs`（自述移植自同路径参考实现）、`sticky.rs`、`session_headers.rs`；五档账号策略 `Current / Pinned / MaxCredits / Random / Sequential`（默认 Sequential） | **已对齐**，不重做 |
| 协议 | Chat / Responses / Messages / **Gemini**，四向互转 | 入站 Chat / Messages / Responses 三协议 → 上游 OpenAI 形态（`gateway/src/protocol/*`）；统一网关三端点全挂；**无 Gemini 入口** | 部分；D5 可选补 Gemini |
| 跨作用域降级 | 路由组跨 provider 任意组合 | `routes/cross.rs` **只支持 OpenAI 形态入口**（文件头明写：Messages/Responses 跨平台需反向流式转换） | **缺口**：D4 |
| 故障转移 | 首字节前换号重试；Retry-After / 重置头；402 配额；退避逐次加长；恢复逐级降档 | `failover.rs` / `model_fallback.rs`（主备一次回落）；`auto_failover` 默认关（拍板）；冷却固定策略多 | 可借边界与退避细节：D1–D3 |
| 路由策略 | 12 种策略 + 5 档会话保持 + 嵌套组 + 规则 | 5 档单号策略 + 粘性 TTL + 模型冷却；`route_decisions.jsonl` 可解释台账 | **可借**：C1/C2/C3 |
| 客户端接入 | ~100 个 Agent；方案（Profiles）；`claude-magpie` 单会话 overlay；只改必要键、保注释/顺序/缩进、原子写；漂移检测；配置导入 | **4 个目标**：claude-code / codex / opencode / dsh；plan/apply/verify/restore + 测通 + Key 绑定（`client / model_plan / models`）+ 进程守卫；JSONC 会重排、TOML 用标记块 | 可借 E1–E5 |
| 网关中间件 | JS 中间件（New API 移植：param-override / model-map / system-prompt / history-trim / think-tags / empty-reply / codex-history / word-guard / company-guard / session-title / output-strategy …） | **无**（现有 `middleware` 字样只出现在两处注释） | **最高杠杆缺口**：A |
| 隐私遮罩 | 规则 + 本地模型；稳定占位符；流式与工具参数回填；不落盘；fail-closed 503；审计页；Mask / Warn / Block | **无** | **差异化缺口**：B |
| 用量 / 成本 | 按 Agent × 模型 token / 缓存 / 费用；标价折算 | 已有 USD 账本 + 可编辑价格表 + Key 日/月预算与并发闸 + 三桶缓存口径（`pricing.rs` / `key_budget.rs` / `CACHE-HIT-RATE-PLAN`） | **本仓不弱**，不重做 |
| 可观测 | 路由页实时解释（每请求逐跳）、上下文洞察、请求归档、OTLP | `route_decisions.jsonl` + 观测看板（TTFT / P95 / 成功率 / 换号占比 / 缓存命中率）；无单请求视图、无上下文洞察、无归档、无 OTLP | 可借 F1–F4 |
| 插件化 | Bun 宿主；OpenCode provider 插件即插即用；社区包每小时自动更新；Discover 市场；中间件也是 npm 包 | 平台 manifest + 适配器；`plugins/<id>/manifest.json`；信任 / 钉扎 / 权限裁决 / 启停 / 审计；**脚本执行面与市场按边界关闭** | 守住边界；只借 H1/H2 |
| 安全 / 治理 | 遮罩、OTLP；但默认 PostHog、读客户端登录态、社区插件自动更新 | 账号库静态加密 + 钥匙串 + 管理面管理员令牌 + 凭据红线 + 三平台风控设置 + `doctor` | **本仓领先**，作为卖点 |
| 形态 | Desktop / TUI / Web / CLI / daemon / Docker / Termux / 便携 / 同步 | Tauri 桌面 + webui + 独立 server 二进制（`serve` / `status` / `doctor` / `version`）+ Docker；无 CLI 对等、无 daemon 安装、无便携模式 | 可借 G1/G2 |

---

## 3. 可借鉴 / 可移植清单（按主题；每条给落点、验收）

> 通用纪律沿用 `NEXT-DIRECTIONS-2026-12.md` §4.0：新自动开关默认关；写前备份、预检失败 0 写入；新能力必须回答「失败时用户怎么知道」；凭据红线 0 命中；UI 先原型；改行为同步 `docs/specs/`。

### 3.1 A. 网关中间件管线（架构补齐 · 最高杠杆 · P1）

**magpie 怎么做**【文档】：中间件是普通 JS 包，`onRequest(body, ctx)` 可改写请求或拒绝，`onEvent` 看每个流式事件，`onResponse` 看完整回复；「抛错或超时的 hook 让请求保持原样」。现成中间件 11 个：`param-override`（New API 的 `param_override`：set / delete / move / copy / rewrite，或拒绝）、`model-map`（`model_mapping`：按名或 `/pattern/` 改名，回复仍报请求时的名字）、`system-prompt`、`session-title`、`output-strategy`、`word-guard`（敏感词：拦截或遮罩）、`company-guard`（公司名稳定别名，本地收据）、`think-tags`（`<think>` 提取 / `reasoning_content` 互转）、`empty-reply`（只有 reasoning 没正文时丢掉尾部，让 Claude Code/Codex 重试而不是停住）、`codex-history`（切供应商后清理历史密文/条目 ID，保留工具调用配对）、`history-trim`（折叠空行、去重系统提示与连续重复消息、超长工具结果截断）。

**为什么本仓需要**：跨协议/跨客户端时，**请求形状水土不服**是大量隐性失败与 token 浪费的来源（#281 请求体上限、#208 流式 idle、#253 历史裁剪误删都是同一类问题）；而且它与「网关是杠杆最高的一层」结论直接对应。

**怎么移植（Rust 内置，不开放脚本）**：
- 新增 `crates/buddy-switch-gateway/src/middleware/`：
  - `mod.rs`：`trait GatewayMiddleware { id(); on_request(&mut RequestCtx, &mut Value) -> Action; on_event(...); on_response(...) }`，固定顺序、内置注册表、每项有 `enabled` 与 `options`（存 settings，热更新不必重启）。
  - 语义分两类：**改写类 fail-open**（中间件 panic / 超 50 ms → 原请求逐字转发 + 审计计数）；**隐私类 fail-closed**（见 §3.2）。
  - 挂点：统一网关 `unified/routes.rs::relay_llm`（鉴权 + 命名空间解析之后、选号之前）＋ 三条产品线 relay（`routes/chat.rs` / `messages.rs` / `responses.rs` / `trae` / `qoder`）；流式事件在 SSE 转发层过 `on_event`。
  - 审计：命中只记 `middlewareId + 改动的 JSON 字段路径`（**不记原文**），写运行日志/`route_decisions` 可选字段。
- 首批只做 **7 个内置**（按价值排序）：
  1. `model-map`（模型别名/重定向；本仓 `model_route::resolve_alias` 已有雏形，升级为可配置文件；回复仍用请求名）
  2. `param-override`（按模型/条件覆盖 `max_tokens` / `temperature` / `reasoning_effort`；解跨客户端参数水土不服）
  3. `history-trim`（**直接省 token**：折叠空行、去重系统提示/连续重复消息、按 `maxToolLength` 在词边界截断超长工具结果）
  4. `think-tags` / reasoning 归位（Chat 的 `reasoning_content` ↔ thinking 块，跨协议保真）
  5. `empty-reply`（只有 reasoning 没正文时丢弃尾部，让客户端重试而不是停住）
  6. `codex-history`（切号/跨平台后清理 Responses 历史密文与条目 ID，保留工具调用配对）
  7. `system-prompt`（按 client / 模型注入固定指令；低风险可配置）
- 验收：每协议 golden（Chat / Messages / Responses × 流式 / 非流式）；中间件抛错/超时时原请求逐字转发且审计 +1；新开关默认关；`npm run build` 全绿；`route_decisions` 兼容旧台账（`#[serde(default)]`）。
- **不做**：JS 脚本中间件、社区中间件下载、自动更新——E4/E5 边界未开放，供应链攻击面大。

### 3.2 B. 隐私遮罩（差异化 · P1 · Docker / 远程场景刚需）

**magpie 怎么做**【文档】：规则识别 API key、私钥、token、邮箱、校验位成立的银行卡/证件号；可选本地模型找人名、地址、密码（1.6 GB 下载、CPU 跑）；命中值换成 `{{API_KEY_k3v9x2mq}}` 这类占位符，**同一个值每次占位符相同**（对话上下文、prompt cache、thinking 签名不受影响）；回复里的占位符（**流式文本与 tool-call 参数**都算）换回原值；原值只在内存，记录只留类型/长度/前几位；**开启后无法运行 ⇒ 503，绝不按原样发出**；审计页按请求/按值对照「厂商实际收到了什么」；支持 Mask / Warn / Block 三态与「从不遮罩」白名单。

**为什么本仓需要**：本仓定位「数据只落本机、凭据不出本机」，但**出站 prompt 里的密钥**是盲区——尤其 Docker / `BUDDY_SWITCH_ADMIN_TOKEN` 远程管理 / 团队协作场景。这是把「本地可信」从口号做成可验证能力的最高性价比项，也是 magpie 花大力气做、而同类多账号工具几乎都没有的差异点。

**怎么移植**：
- 新模块 `crates/buddy-switch-gateway/src/middleware/privacy_mask.rs`（检测 + 占位符表 + 回填）与 `crates/buddy-switch-core/src/modules/privacy_mask.rs`（配置、审计记录、统计；落盘 `<home>/privacy_mask.json`，**不含原值**）。
- 检测器先只做**规则 + 自定义词/正则**：`sk-…` / `Bearer …` / PEM 私钥 / JWT / `xxx_token=` / 邮箱 / 带校验位的卡号与证件号；本地小模型检测**不做**（1.6 GB、CPU 慢，ROI 低）。
- 占位符格式 `{{<KIND>_<8位随机>}}`，同值同占位（按 HMAC(进程内会话盐, 值) 映射，进程退出即失效）；`Never mask` 白名单与 `Mask / Warn / Block` 三态。
- 回填：非流式整体替换；流式做**跨 chunk 缓冲**（保留最长占位符长度 − 1 的尾巴），`tool_calls` 的 `arguments` 增量同样处理；thinking/reasoning 块默认不改，避免破坏签名。
- fail-closed：遮罩开启但检测/占位符服务异常 ⇒ 返回 503（错误码 `err.privacy.mask_failed`），并写运行日志（不含原文）。
- UI：观测页新增「遮罩」子页（按请求 / 按值，只显示类型、长度、前 3 位与替换后文本）；设置页开关默认关。
- 验收：Chat / Messages / Responses × 流式/非流式五条链回填测试；同值同占位；缓存命中不降；fail-closed 503；审计记录搜索原值 0 命中；输出文本再过 `backup::contains_credential_key` 0 命中。
- 边界：不改「凭据红线」——遮罩对象是 prompt 内容，不触碰账号库凭据；不记录原值到磁盘。

### 3.3 C. 路由策略与确定性规则（P1–P2 · 尊重「不做意图路由」拍板）

**magpie 怎么做**【文档】：
- 组内/供应商内策略：`smart`（余量中额度最先重置的先用）、`order`、`drain`（用完再换、不反悔）、`pace-drain`、`rotate`、`usage`、`pace`（周剩余额度 ÷ 距重置小时数）、`weight`（1–1000 权重均匀穿插）、`fast`（最近 TTFT / 输出速度）、`cheap`（此刻最便宜，含分时倍率）、`free-cheap`、`fit`（能装下请求的最小上下文窗口）。
- 会话保持：`auto`（一轮内保持；跨轮只在厂商缓存还值得保留时保持——「上次只从缓存读了 0 tokens ⇒ 不值得为此留下」）/ `session` / `turn` / `off` / `strict`。
- 规则：tokens ≥ N、带图、要求推理、来源 Agent、**意图**、`/compact` 压缩请求、项目文件夹、时段/星期；命中规则把指定模型排第一，其余做故障转移；**一轮内不换模型**（保缓存），中途上下文到 95% 只切更大窗口。

**本仓怎么借（不重做池）**：
- **C1 策略扩展**（在 `account_strategy.rs` + `pool/pick.rs` 之上加枚举/权重，不动硬约束谓词）：
  - `weight`（显式权重，管理页可调）——优先级中；
  - `fast`（用现有 `proxy_kpi.rs` 的 TTFT/吞吐滑动窗口排序）——优先级中；
  - `fit`（按模型目录的 context window 选最小可容纳）——优先级中；
  - `drain` / `pace-drain`（「一个用到尽再换、不反悔」）——解决「粘性/权重来回切导致缓存归零」；
  - `cheap` / `free-cheap` **暂缓**：本仓池是订阅账号，边际成本为 0；只有将来引入 API Key 供应商时才有意义。
- **C2 确定性规则**（**不调用任何模型**，全部可由请求现有字段判出）：`tokens ≥ N`、`带图`、`reasoning_effort 开启/≥档`、`client == claude-code/codex/...`（台账已有 `client` 字段）、`/compact` 压缩请求（**省额度最大**：超长总结交给便宜/快模型，对话留在原模型）、`工作目录`、`时段/星期`。动作：把规则指定命名空间/模型排第一，其余按原策略做故障转移；**一轮内保持**；上下文到 95% 只切更大窗口。
  - 兼容冲突检查：`NEXT-DIRECTIONS` §6 否掉的是「**意图路由**（每请求多一次模型调用）」，确定性规则不调用模型、零新增延迟，不冲突。
- **C3 粘性的缓存经济学**：现状是固定 TTL；改为参考上次成功请求的 `cachedTokens / promptTokens`（账本已有三桶）——命中率低说明「粘性没有收益」，允许按权重/临期正常轮换，而不是死守旧号（正面回应 #286 类投诉）。
- **C4 明确不做**：LLM 意图路由（§6 已拍板；多一次调用 + 延迟 + 消息外发给分类模型 + 与「省额度」对立）。如未来重开，仅限本地小模型、默认关、只做建议不自动切。
- 落点：`gateway/src/route_rules.rs`（纯函数匹配）+ `route_decision` 增 `ruleId / hit / reason` + 前端规则编辑器（先 `docs/prototype/` 原型 + `verify-*.cjs` 断言）。
- 验收：规则按序首条命中；未命中回落组策略；不命中零额外调用；所有决策进台账；看板可筛选；`route_decisions.jsonl` 旧行兼容读。

### 3.4 D. 协议与故障转移健壮性（P0 · 先止血）

**magpie 的教训（来自其 issues 首屏）**【经验】：
- `#10520` SSE 心跳以 **lone CR** 结尾后，网关丢掉一个 tool call；
- `#10497` / `#10496` 重启后首个请求仍会先撞一次额度耗尽账号（多一次 402 往返）；
- `#10509` 一次成功把退避等级整个删掉，失败为主的席位永远停在 1 分钟（应「一次成功降一级」）；
- `#10499` SSE 里大段 pretty-printed JSON 每行全量 revalidate，呈二次复杂度。

**本仓要做**：
- **D1 首字节前重试边界**：把「已向客户端写出首字节前可以换号重试，之后不可」写成契约并测试（`failover.rs` / `routes/relay.rs`）；`auto_failover` 保持默认关（拍板），但「单号重试一次」与「换号」的状态机要可证伪。
- **D2 冷却与退避**：按上游 `Retry-After` / 重置头精确冷却（而非固定时长）；指数退避逐级加长、成功逐级**降一档**；冷却状态持久化，重启后首请求不撞已知耗尽账号。
- **D3 SSE golden / fuzz 用例**：lone CR、`\r\n` 拆包、心跳注释行、空 `data:`、`[DONE]`、跨 chunk UTF-8、超大单行 JSON；解析必须是 O(n) 单遍（不要每行全量 revalidate）。
- **D4 跨作用域降级补齐**：`routes/cross.rs` 目前只支持 OpenAI 形态入口；Messages / Responses 跨平台降级要么补「目标平台 OpenAI SSE → 入口协议」反向流式转换，要么在 UI / 错误文案里明确「该入口不跨平台降级」——不能静默按 5xx 结束。
- **D5 Gemini 入口（M3，可选）**：`/v1beta/models/*:generateContent|streamGenerateContent` + 出站 Gemini 适配；扩大 Gemini CLI 接入面，但排在 M1/M2 之后。
- **D6 错误信封**：限流 / 额度 / 鉴权 / 模型不存在 / 上游漂移分流，每条带机器可读码 + 下一步动作（沿用 `err.*` 契约）。

### 3.5 E. 客户端接入 2.0（Agent Wiring 的下一步）

借鉴 magpie 的「Agent 页 + 方案 + 配置外科手术」【文档】，补本仓 D 方向落地后的体验缺口：

- **E1 方案（Profiles）**：把「4 个客户端的接入配置 + 统一 Key 绑定（`client / model_plan / models`）+ 模型映射 + 路由策略」存成命名方案（「省钱」「专注」），一键全部切换；托盘 / 悬浮窗可切。方案不存明文 Key（只存 key id），导入导出走既有加密备份口径。
- **E2 单会话 overlay 启动器**：`bs run claude …`（或 `buddy-switch run <target>`）在本次进程环境里叠加网关地址/令牌/模型，**不改写 `~/.claude/settings.json`**；对应 magpie 的 `claude-magpie`。对「不想被工具改配置」和「进程守卫拦住写入」的用户是关键卖点。
- **E3 字节级配置保真**：只改必要键，注释/顺序/缩进保留、每次重读文件、原子写。修正当前 JSONC「重排 + 丢注释」与 Codex TOML「标记块」两处已知限制（Rust 侧可用 `toml_edit` / JSONC span patch）。
- **E4 配置导入（只读）**：从 Claude Code / Codex / CC Switch 读取已有 base URL / 模型作为「已有端点」记录（不接管其密钥，不改对方文件），降低迁移成本。
- **E5 漂移判定收口**：只比对托管键 / 托管块指纹，忽略其他工具写的 history 等无关文件（magpie `#10506` 误报教训）。
- **E6 目标扩展**：继续「不追 100+」（§6）——优先补协议成熟的 CLI（如 Gemini CLI）；其余一律给「通用 OpenAI / Anthropic 端点」复制片段 + 测通。

### 3.6 F. 可观测 / 上下文洞察（P2）

- **F1 单请求路由解释视图**：点最近一次请求，看到「候选 → 规则命中 → 冷却/排除跳过原因 → 换号 → TTFT/总耗时/缓存三桶」，顶部三计数「请求 / 改道（换号）/ Agent 可见错误」。数据来自 `route_decisions.jsonl` + 请求日志，不新增采集面。
- **F2 请求归档（默认关）**：环形保留（上限 1 GiB，超限删最早），遮罩后落盘、仅本人可读；把现有 Trae `capture` 统一到统一网关，用于复盘失败请求（支持导出「贴 issue」前自动脱敏）。
- **F3 上下文洞察（Context 视图）**：解析请求提示词构成——system、tools（按 MCP 服务器分组）、指令文件 / skills、工具读入文件、其他工具输出、对话——占比 + 评分（缓存读到多少、起步轻重、上下文涨得多快、失败多少）；原文只留内存最近 N 次，落盘只存名称不存原文。
- **F4 OTLP 导出（默认关）**：仅发用户指定 collector；字段：client、命名空间、模型、Key 名、tokens、状态、耗时、估算成本；正文默认不带（显式开启且遮罩后）。
- **F5 增量**：按 client / key / model 的用量视图、CSV 导出；无样本保持「—」不写 0 的口径。

### 3.7 G. 工程形态（P2–P3）

- **G1 CLI 对等**：`accounts list/use`、`checkin`、`quota`、`gateway keys`、`route rules`、`log [-f]`、`doctor`；与 webui / server 共用 core，脚本可编排（呼应 #266 Docker 体验）。
- **G2 daemon / 便携 / 数据目录**：`daemon install`（systemd / launchd / Windows 服务）、便携模式（exe 同级 `data/`）、数据目录迁移——桌面 / Docker 之外补服务器与移动盘场景。
- **G3 外部备份目标**：既有 `.buddy-backup`（PBKDF2 + AES-256-GCM）已闭环；只补「导出到用户指定目录 / 网盘同步目录」即可，不做到 WebDAV / S3 多协议那么重。
- **G4 不做 TUI**：ROI 低，webui + CLI 已覆盖；**更新签名**已有（`noSignaturePackage`），不搬 Sigstore attestation 整套。

### 3.8 H. 插件化（守住边界，只借两点）

- **H1 风险标签 + 一键停用**：平台 / 外部插件 manifest 已有 `riskLevel`、`level`、`permissions`、`trust`；补「封号风险说明 + 官方替代方案 + 一键停用」。社区事实：`antigravity` 因模拟客户端直连被封号而下架；`agy-cli` 改为驱动本机已登录的官方 CLI（ACP）——印证本仓「合规风险可控」准入门槛，也给出中间路线：**驱动官方 CLI（本机已登录）比模拟协议安全**。
- **H2 中间件选项声明式配置**：`options` 用 JSON schema 描述，前端渲染表单（参考 magpie 插件的 Options 按钮），**不加载外部脚本**。
- **H3 不搬**：Bun 插件宿主、npm / git 自动拉取、每小时自动更新、Discover 市场、复用 OpenCode `auth.json`。

---

## 4. 明确不搬 / 反面清单

| magpie 做法 | 为什么不搬 | 本仓红线 / 替代 |
|:--|:--|:--|
| 70+ 厂商预设、100+ Agent 适配 | 与 `NEXT-DIRECTIONS` §6「不追 100+」冲突；7,089 open issues 证明维护面反噬 | 长尾走通用 OpenAI / Anthropic 兼容端点 + 复制片段；只补少数高价值 CLI |
| LLM 意图路由（每轮问分类模型） | §6 已拍板不做：多一次模型调用 + 延迟 + 消息外发第三方 + 与省额度对立 | 只做 C2 确定性规则；未来若重开须本地小模型 + 默认关 + 仅建议 |
| Bun / JS 插件宿主 + 社区包自动更新 | E4/E5 边界未开放；任意代码执行 + 自动更新 = 供应链风险 | 平台 manifest + 内置 Rust 中间件；外部插件默认不加载、信任 / 钉扎 / 权限裁决 |
| 自动读取客户端登录态（Keychain / 配置文件）扩池 | 本仓凭据红线：静态加密、凭据只写客户端登录态、不代登录 | 只读「存在性 / 指纹」用于兼容性预检，不把登录态当供给 |
| PostHog 每日计数、合作伙伴跳转统计 | 本仓卖点是「数据只落本机」、零遥测 | 不做任何遥测；如要度量只做本地匿名统计页 |
| 模拟桌面客户端 / 浏览器路径的 provider（如 doubao-work） | 与合规风控红线冲突，封号风险高 | 仅在必要时引导用户走官方客户端手动领取（既有豆包签到做法） |
| 标价显示 / 合作位 / 分享广场云侧功能 | 非商业定位；引入云侧依赖 | 本地价格表（已有）即可 |
| 读 shell 环境变量里的 API Key | 本仓不读环境变量密钥，只读用户显式配置 | 沿用 |

---

## 5. 痛点与超越策略

### 5.1 本仓真实痛点（证据：21 个开放 issue + 近 60 条已关闭聚类）

| 痛点类 | 代表 issue / 证据 | 现状 |
|:--|:--|:--|
| 上游客户端一更新就断链 | #288 / #289、#249、#239、#264、#270 / #275、#262、#302 | I1 已做 doctor / 写前预检 / manifest `compat`；仍需持续补样本 |
| 凭据过期 / 吊销 / 互踢 / 静默失效 | #247、#246、#259、#274、#297、#225、#304 | 健康台账 + needs_relogin 硬过滤已落地；Trae / Qoder 待接入 |
| 网关与路由缺陷 | #286（权重被粘性绕过）、#221、#281、#208、#253、#241 | 已修一批；缺策略外显、首字节边界、SSE 边界 |
| 性能 | #243 / #224（会话复制 O(N²)）、网关大请求体 | 部分待做 |
| 体验 / 稳定性 | #197（强杀客户端进程树，P0）、#258、#257、#256、#301 | 持续修 |

**核心判断**（NEXT-DIRECTIONS §2.3 原文）：用户的时间花在「为什么我的号又不行了」而不是「再加一个平台」；最伤信任的是「静默失败」；单维护者 × 6 作用域 × 5 程序位 × 3 平台的维护成本已超过功能开发；网关是杠杆最高但语义最不透明的一层。

### 5.2 四条超越路径

1. **账号生命周期 × 路由准入的闭环（magpie 没有）**  
   magpie 只消费已有登录态；Buddy Switch 拥有 `credential_health`、`needs_relogin`、签到积分到期、设备身份、风险控制。把「账号健康」直接变成选号/规则信号：即将过期 / 待重登 / 被风控的号优先避开；临期积分优先消耗（已有）；互踢事件进台账；切号失败回滚与网关冷却互通。**目标：用户不需要去「管号」，网关自动只用好号。**

2. **合规风控作为一等公民（magpie 的反面教材）**  
   `risk_controls.rs` 已有节奏 / 抖动 / 并发闸 / 设备一致 / 环境守卫；继续做成「可解释、可暂停、默认保守」，每个高危能力带风险说明与一键停用。社区事实：模拟客户端直连导致封号下架；本仓反而可以把它变成卖点：「**只做能把风险讲清楚、能关掉的能力**」。

3. **可信度优先：不静默失败 + 本地可审计 + 零遥测**  
   `doctor` + 机器可读错误码 + `route_decisions.jsonl` + 请求归档（遮罩）+ 上下文洞察 + 掩码审计；所有错误带 code 与下一步；凭据静态加密、零遥测。magpie 7k open issues 是反例：功能多，但状态可信度被稀释。北极星仍然是「**一次配置、长期可用**的账号存活率」。

4. **场景厚度：会话 + 程序位 + 中文平台**  
   会话副本 / 工作台 / 悬浮窗 / 多区域 × 多程序位 / 豆包・Loomy・小浣熊签到积分，magpie 都不做。把「网关」与「会话」连起来：会话级路由绑定、会话 token/缓存画像、切换账号不丢路由与缓存、会话迁移时把绑定带过去。

### 5.3 排期（M1–M3，按依赖与性价比）

| 批次 | 条目 | 依赖 | 成本 | 验收要点 |
|:--|:--|:--|:--:|:--|
| **M1** | D1 首字节前重试契约；D2 Retry-After / 退避降档 / 冷却持久化；D3 SSE golden + O(n) 解析 | 无 | M | 故障注入单测；重启首请求不撞死号；lone CR 不丢 tool call |
| **M1** | A1 中间件骨架 + A2 首批 3 个（model-map / param-override / history-trim） | 无 | M | 每协议 golden；抛错逐字转发 + 审计；开关默认关 |
| **M1** | C3 缓存经济学粘性；E5 漂移判定只看托管键/块 | C3 依赖 `route_decisions` / 请求日志缓存三桶 | S–M | 命中率低时可轮换；无关文件变化 0 误报 |
| **M2** | B1–B4 隐私遮罩全链路 + 审计页 | 中间件骨架 | L | 五条链回填；同值同占位；fail-closed 503；审计 0 原值 |
| **M2** | F1 单请求路由解释；F2 请求归档（默认关，环形 1 GiB） | `route_decisions` 扩展字段 | M | 点最近请求可见全链路；归档可导出脱敏 |
| **M2** | E1 方案 + E2 单会话 overlay 启动器 | agent wiring | M | 一键切换全部客户端；不改写 `settings.json` |
| **M2** | C1 策略扩展（weight / fast / fit / drain）+ C2 确定性规则（tokens / 图 / 推理 / client / compact / 目录 / 时段） | A1、模型目录 context window、`proxy_kpi` | M–L | 规则首条命中；一轮内不换；零额外模型调用 |
| **M3** | G1 CLI 对等；G2 daemon / 便携 / 数据目录 | G1 依赖 server 命令面对等 | M | Docker / 服务器场景可用 |
| **M3** | F3 上下文洞察；F4 OTLP 导出 | 请求解析 | L / M | 原文不落盘；collector 可关 |
| **M3** | E3 字节级配置保真 + E4 配置导入；D5 Gemini 入口 | E3 需选型 `toml_edit` / JSONC span patch | M–L | 注释 / 缩进保持；导入只读 |
| **M3** | H1 风险标签 + 一键停用；A2 其余 4 个中间件（think-tags / empty-reply / codex-history / system-prompt） | H1 独立 | S–M | 风险说明可见；中间件可按需开启 |

### 5.4 度量（超越的验收指标）

| 指标 | 基线（2026-12-17） | 目标 |
|:--|:--|:--|
| 开放 issue 中「兼容性 / 凭据 / 路由语义 / 稳定性」占比 | 约 13 / 21 | 持续下降 |
| 网关请求可解释率（有 `route_decisions` 记录） | 关键路径有 | **100%** |
| 首字节前故障化解率 / Agent 可见错误数 | 未统计 | 看板可见，默认不升 |
| 漂移检测误报数 | 未统计 | **0** |
| 缓存命中率 / 每有效任务 token 成本 | 已有三桶口径 | 不因策略扩展而下降 |
| 掩码 / 归档 / 中间件热路径开销 | — | P95 增量 ≤ 5 ms，超时可关 |
| 新功能「失败时用户怎么知道」覆盖率 | — | 100%（无答案不进下迭代） |

---

## 6. 风险与边界

1. **许可**：magpie 是 MIT，可移植代码但必须保留版权与许可声明，建议在 `THIRD_PARTY_NOTICES` 登记；**不要整包搬**其 `third_party/`、`site/`、图标等资产。行为对照 + Rust 重写更稳，也避免把 Go 侧复杂度带进来。
2. **不要为抄而抄**：magpie 的 7,089 open issues / 12.7k commits 是「功能蔓延」的警钟。每加一个能力，先回答「失败时用户怎么知道，知道了怎么办」。
3. **热路径性能**：中间件、遮罩、上下文解析都在网关热路径；要求 O(n) 单遍、可关、可超时，避免把「本地可信」做成「本地变慢」。
4. **安全语义分清**：改写类中间件 fail-open（保原文 + 审计）；隐私遮罩 fail-closed（503，不发原文）——两者不能混用。
5. **时效**：magpie 迭代极快（v0.1.6xxx，日更），本文以 2026-12-17 抓取为准；具体版本行为可能变化。引用它时按「【文档】/【经验】」标注来源，不当成本仓已证实事实。

---

## 7. 来源

- GitHub：<https://github.com/yetone/magpie>（README、仓库树、issues 首屏，2026-12-17 抓取）
- 官方文档（中文）：
  - 快速上手：<https://usemagpie.ai/docs/zh/start>
  - 意图路由：<https://usemagpie.ai/docs/zh/intent>
  - 编写插件：<https://usemagpie.ai/docs/zh/plugins>
  - 隐私：<https://usemagpie.ai/docs/zh/privacy>
  - 官网首页：<https://usemagpie.ai/zh/>
- 社区插件：<https://github.com/magpie-community/plugins>（README：provider 插件 / 网关中间件 / 工具 / agents；`antigravity` 下架说明）
- 本仓对照：
  - `crates/buddy-switch-gateway/src/pool/pick.rs`、`sticky.rs`、`session_headers.rs`、`account_strategy.rs`、`routes/cross.rs`、`unified/routes.rs`、`protocol/mod.rs`
  - `docs/specs/AGENT-WIRING.md`、`ROUTE-DECISION-OBSERVABILITY.md`、`UNIFIED-GATEWAY-ARCH.md`、`PLATFORM-PLUGIN-MANIFEST.md`、`CREDENTIAL-HEALTH.md`、`NEXT-DIRECTIONS-2026-12.md`
  - `plugins/README.md`、`plugins/minimax-code/manifest.json`、`docs/releases/v2026.12.171100.md`