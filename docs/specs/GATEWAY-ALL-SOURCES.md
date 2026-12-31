# 统一网关全供给源接入：所有登录账号 + 供应商（完整方案）

> 状态：**现行 · 已实施（P0–P4 + P5 及 §14.2 / §14.3 / §14.4 / §14.5 / §14.6 / §14.7 收尾补齐，2026-12-25）** · 2026-12-25 三方差异复核补齐（报告见 [`docs/history/gateway-all-sources-gap-review-2026-12-25.md`](../history/gateway-all-sources-gap-review-2026-12-25.md)）；同日完成 §4.2 全部遗留项、§14 P5 能力、§14.2 收尾、§14.3 边界补齐、§14.4 剩余边界收口、§14.5 第五轮边界与 §14.6 第六轮边界收口（协议满矩阵、统一出站 client、来源/账号限流排队、显式跨来源降级链、`group/`、`auto/`、Key 模式化含 `re:` 正则与多窗口预算、改名史 `was` 及旧 id 授权兼容、按入站协议错误信封与 `context_length_exceeded` 归一、供应商多 Key 池与可配路由策略及受控自定义策略注册、上游账号额度/续期/权重感知选号与 `pace` 节流、上游账号权重批量编辑、models.dev 与外部平台模型目录、时延分段/TTFT 与字节级请求账本、跨 Observer 共享有界线程池 + 有界重试 + 整进程树终止的外部 Observer 及 `observers.json` 前端编辑、SSE 事件边界精确计数、WB/Trae/Qoder 全路径字节统计、四家上游 adapter 实际接法核验/证据与替代路径、供应商列表密钥脱敏、Provider 表单路由策略与上游账号独立/批量改权入口、缓存指纹失效、§14.6 的 Observer 池参数配置化 + 自定义 routing 独立注册 API + 权重原子批量接口 + 本机 CLI 配置 opt-in 导入 + 字节口径定论、§14.7 第七轮收口（Observer 外部改写指纹自动检测与 `stats` 统计 API、`grokbuild`/`omp` 导入严格化、Linux 实测 `killpg` 进程树 + CI 步骤、WB Ready 连接层不可行评估定论 + Qoder handler 级 e2e））· 实现落点：
> - 合成注册表 / 冷却台账 / 保留字与 provider 元数据：`crates/buddy-switch-core/src/modules/gateway_sources.rs`、`gateway_rests.rs`
> - 统一管线（协议枚举 / 配额预算闸 / 统一记账 / 决策台账）：`crates/buddy-switch-gateway/src/sources/mod.rs`
> - 上游账本 driver：`crates/buddy-switch-gateway/src/sources/upstream.rs`；供应商 driver：`crates/buddy-switch-gateway/src/sources/provider.rs`
> - 统一入口接线 / 四类来源载荷 / 池总览：`crates/buddy-switch-gateway/src/unified/{config,routes,mod}.rs`
> - 独立端口薄壳：`crates/buddy-switch-server/src/dedicated_port.rs`、`src-tauri/src/dedicated_port.rs`（`relay_fixed` / `relay_runtime`）
> - 前端：`src/v4/features/gateway/gateway-source-model.ts`、`GatewayNamespacesSection.tsx`、`GatewayPoolSection.tsx`、`GatewayRoutingPolicyCard.tsx`、`GatewayKeysSection.tsx`、`src/v4/V4Drawers.tsx`、`ProviderCard.tsx`
> - 多 Key 池 / 错误归一：`crates/buddy-switch-gateway/src/sources/{key_pool,mod,provider}.rs`
> - 目录与 KeepFresh：`crates/buddy-switch-core/src/modules/{usage_stats,usage_stats_models_dev}.rs`
> - 观测账本与 Observer：`crates/buddy-switch-gateway/src/{observability,logging}.rs`
>
> 正文按 §12 的**推荐值**写成默认口径；推翻任一条只改对应小节。
>
> 关联：[`UNIFIED-GATEWAY-ARCH.md`](UNIFIED-GATEWAY-ARCH.md)（统一入口四原则 / 命名空间）· [`PROVIDER-AND-AGENT-BINDING.md`](PROVIDER-AND-AGENT-BINDING.md)（§4 Provider=命名空间 DP-1～DP-3、§13 平台投影 / 独立端口、§15 上游账本 2API）· [`EXTERNAL-CREDITS.md`](EXTERNAL-CREDITS.md)（豆包 / Loomy / 小浣熊）· [`EXTENSION-GUIDE.md`](EXTENSION-GUIDE.md)（改哪里）
>
> 参考：magpie 本机参考副本（`internal/provider`、`internal/gateway`、`internal/access`、`internal/routes`、`internal/catalog`），机制速记见附录 A。

## 0. 结论（TL;DR）

- 一种抽象：**来源（Source）= 命名空间（Namespace）= 模型前缀 `{sourceId}/{model}`**（旧 `:` 兼容不变）。四类供给 —— 平台账号池 / 外部平台 / 上游账本 / API Key 供应商 —— 合成一张**动态注册表** `gateway_sources`；统一入口 57892 一处完成：鉴权 → 命名空间授权 → 模型白名单 → 配额 / 预算 → 协议选择 / 转换 → 候选规划 → 尝试选号 → 记账 → 错误信封。
- 注册表**现场合成、不另建账**（学 magpie `allProviders()`）：`all_sources() = 平台 6 + 外部 3 + 上游 ready N + providers.json 全部记录`；四本账（平台账号库 / `external_credits` / `upstream_accounts` / `providers.json`）仍是唯一凭据真源（N2）。
- **一条 relay 管线 + 4 个 driver**：`Wb / Trae / Qoder` 既有中继不动；`External` 既有转发不动；新增 `sources::upstream::relay`、`sources::provider::relay`。宿主 `dedicated_port.rs` 的供应商口与上游 2API 口改为同一 driver 的薄壳，删掉第二份鉴权 / 配额 / 记账。
- **候选计划**（学 magpie `plan → candidates → attempt`）：每个请求先按来源展开成有序候选（池成员：一个上游账号；供应商 = 单候选），逐个尝试；**只在首字节发出前换候选**；同一来源内换号允许，**不跨来源隐式切换**（N6）。
- **失败分级 + 冷却持久化**（学 magpie `Rest`）：401/403 换号并记账；429 / 额度耗尽进 `gateway_rests.json`（60s 起 ×2 阶梯、上限 30min、成功清零；429 与 `Retry-After` 取大）；5xx / 超时换号不冷却；4xx 请求错不重试；候选耗尽给 502 稳定码。
- **协议能力写在来源上**（学 magpie `Speaks() / Native()`）：`SourceSpec.protocols` 声明上游可讲协议；请求按「原生优先 → 组合转换（经 OpenAI chat 中间表示）→ 否则 `400 source_protocol_unsupported`」选路；转换实现集中在 `gateway::protocol`、`core::upstream_relay` 与 `sources::responses_bridge`（Responses ↔ Chat）。3 入站 × 4 上游满矩阵可用。
- **供应商单开关**（DP-S2）：`provider.enabled` 是真源，保存 / 停用自动同步 `gateway_unified.namespaces`（含「空列表先落地默认 6 条」的种子规则，§4.5）；内置 id 保留，冲突供应商**让路**标 `conflict`。
- P5 能力（2026-12-25 已落地，§14.2 收尾项、§14.3 边界补齐、§14.4 剩余边界收口、§14.5 第五轮边界与 §14.6 第六轮边界）：`group/<id>` 虚拟来源、`auto/<model>`、显式跨来源降级链（仅首字节前换）；Key 授权 `namespaces: ["*"]` / `model_patterns`（精确 / 通配 / `re:` 正则）/ 别名、多窗口与 account 预算 + UsedPct；供应商改名史 `was`（旧 id 同样可启用 / 授权）；3 入站 × 4 上游满协议矩阵、按入站协议错误信封与 `context_length_exceeded` 归一；供应商多 Key 池与 `routing` 策略（内置 13 种 + `custom_routings` 受控自定义策略名注册，独立 HTTP/Tauri/TS 注册/列表/删除 API，未注册引用保存时报 `routing_strategy_unregistered`）、上游账号额度 / 续期 / 权重感知选号与 `pace` 节流、上游权重行内编辑 + 一次调用原子批量接口、models.dev + 外部平台模型目录、时延分段 / TTFT 与字节级账本（WB / Trae / Qoder 全路径，含 Ready 跨作用域回填与失败已发字节）、Observer 共享有界线程池 + 有界重试/重放 + 整进程树终止 + `observers.json` 池参数（worker 数 / 队列容量 / 重试次数 / 退避基数）可配与 UI（参数支持 JSON 数组 / 引号带空格）、SSE 按空行事件边界精确计数（多行 data 合并、注释/心跳忽略、尾事件 flush）、`providers::list` 密钥脱敏、Provider 表单 `routing` 与上游账号改权/批量入口、providers.json 直改指纹失效、本机 CLI 配置 opt-in 只读导入（`codebuddy` / `grokbuild` / `omp`，脱敏 / 失败降级；`agy` 合规阻断）；第七轮（§14.7）外部 Observer 支持外部改写 `observers.json` 的指纹自动/定期检测并重建池（`stats` 计数 API/Tauri/前端同步）、`grokbuild` 仅导入自带 `api_key` 且 `omp` 未知 `api` 显式 skipped（`agy` 阻断不变）、真实 Linux（WSL）编译并通过 `killpg` 进程树实测 + CI 步骤、WB Ready 连接层不可行定论与 Qoder handler 级落盘账号 e2e。四家上游 adapter（`codebuddy` / `grokbuild` / `agy` / `omp`）经 magpie 实际接法核验仍不可作为上游入册，附源码证据与替代路径（§14.3 / §14.5 / §14.6 / §14.7）。

## 1. 需求 · 现状 · 目标

### 1.1 目标（一句话验收）

**把统一入口（57892）的 base URL + 统一 Key 交给任何客户端后，`{sourceId}/{model}` 能覆盖「我登录过的全部账号 + 全部启用的供应商」，且全部走同一套 Key 权限 / 配额 / 预算 / 日志。**

### 1.2 现状盘点

| 供给组 | 来源 | 账号 / 凭据真源 | 上游协议 | 统一入口（现状） | 缺口 |
|:--|:--|:--|:--|:--|:--|
| 平台账号池 | WorkBuddy / Trae / Qoder × CN·Global | 各平台账号库 | mixed | ✅ 6 个命名空间（`wb-cn` … `qoder-global`），三协议入站 | — |
| 外部平台 | 豆包 | `external_credits` | openai | ✅ `doubao`（`forward_external` 转发到本地网关 57896） | — |
| 外部平台 | Loomy / 小浣熊 | `external_credits` | openai | ❌ 未登记（`EXTERNAL_NAMESPACES` 只有豆包） | 登记命名空间；模型清单为空 |
| 上游账本账号 | 6 个 `api2=ready`：Kimi / ZCode / Gemini / GitHub Copilot / Pi / MiniMax Code；4 个 `planned`：CodeBuddy / Grok Build / Agy / Oh My Pi | `upstream_accounts`（按 `agent_id` 多账号，密封文件） | openai / anthropic / gemini | ❌ 独立 2API 端口 57910–57929，一账号一端口，仅 `/v1/chat/completions` | 动态命名空间 + 多账号选号 + 三协议入站 + 模型目录 |
| 供应商 | `providers.json` 的 API Key 供应商（75 预设 + 自定义；`apiFormat` 4 种 + `slots` 多协议槽位 + `model_filters` + 代理） | `providers.json` | openai-chat / openai-responses / anthropic / gemini | ❌ 仅 opt-in 的 per-provider 独立端口，chat 单协议；`RelayTarget::Provider` 无实现 | Provider driver + 动态命名空间 + 三协议 + 代理 / 模型映射 |
| 供应商（平台投影） | 6 个平台作用域的 `kind=platform` 只读记录 | 平台账号库 | — | 与平台账号池是**同一个命名空间** | 展示层合并，**不另开命名空间** |

支撑上述判断的代码事实：

- `gateway_namespace::RelayTarget` 只有 `Wb / Trae / Qoder / External` 四支；`NamespaceSpec` 是 `&'static` 固定表，`guard_namespace` / `dispatch_one` 都拿 `&'static NamespaceSpec` ⇒ **加任何新来源都必须先让注册表动态化**。
- 供应商独立端口在宿主 `crates/buddy-switch-server/src/dedicated_port.rs`（及 `src-tauri` 同名文件）：只实现 `POST /v1/chat/completions`，裸模型名，并且**另写了一份** `KeyActor` + `BudgetPolicy` + usage 记账。
- 上游账本端口在同一个宿主文件：`upstream_key(agent_id, account_id)` 一账号一端口；`upstream_providers::adapter_for` 的 `models` 当前固定 `Vec::new()`（注释写着「运行时由上游 `/models` 补全」，尚未实现）。
- 统一入口对 `doubao` 的 `RelayTarget::External` 是**转发到外部平台自己的本地网关**（`forward_external`），OpenAI / Anthropic / Responses 三种入站已由外部网关处理。
- `providers.rs` 已有 D4 增量（`slots` 多协议槽位、`model_filters` 过滤与映射、`proxy_url` / `model_proxies` 代理），注释明说 relay 侧属未闭合项 —— 正好由本设计的 Provider driver 接住。

### 1.3 断点归纳

1. **静态表**：`NamespaceSpec` / `RelayTarget` 静态四支，新来源进不来。
2. **各自实现**：独立端口各写一份 `KeyActor` + `BudgetPolicy` + 记账，且只有 chat。
3. **供给不全**：Loomy / 小浣熊未登记；上游账本 6 个 ready 来源没进统一入口、模型清单为空；`RelayTarget::Provider` 无实现。

## 2. 不变量（N1–N7）

- **N1 一个来源 = 一个命名空间 = 模型前缀**：模型 id `{sourceId}/{裸模型名}`；不发明第二套寻址；`default_namespace` 维持显式配置 + 默认 `None`（不猜）。
- **N2 凭据不合账**：平台账号库 / `external_credits` / `upstream_accounts` / `providers.json` 仍是各自唯一真源；注册表只合成**元数据**，凭据只在 driver 内读；写操作回原账本与原校验。
- **N3 一条横切管线**：所有来源共用：统一 Key 鉴权 → 命名空间授权 → 模型白名单 → 配额 / 预算（`KeyActor`）→ 协议选择 / 转换 → 候选规划 / 尝试 → 记账（统一日志 + `route_decisions` + usage）→ 错误信封。driver **不许**再手写 `authorize` / 记账。
- **N4 三态口径**：在册（`all_sources()`）⊇ 启用（`gateway_unified.namespaces`）⊇ 可用（启用 ∩ `ready_state == ok`）。`/v1/models` 与池总览只列「可用」；请求路由只看「启用」，不可用由 driver 给稳定错误码，**不静默换源**。
- **N5 fail-closed**：未就绪来源（`api2_status != ready` 或无 `upstream_base`、没有转发实现的平台、id 冲突的供应商）一律不入册或不入启用集；冲突不静默归属。
- **N6 首字节前可换、不跨源**：同一来源内可换候选；**不跨来源隐式切换**。跨源降级只能走显式配置（P5 的 `group/<id>` / fallback 链），且必须在首字节发出前。
- **N7 可解释**：每次成功 / 失败都要有路由决策（`sourceId`、attempts 及各 `reason`、chosen），写请求日志与 `route_decisions`。

## 3. 参考 magpie：采纳矩阵

| 机制 | magpie 做法 | 本方案 | 落点 |
|:--|:--|:--|:--|
| 供给合成 | `allProviders() = providers.json + Accounts()（现场读 Agent 登录态）+ pluginAccounts()`，同 id 自有优先 | **采纳**：`all_sources()` 现场合成四类来源；不另建第二本账 | §4 |
| 多凭据池 | 一个 key / 一个账号 = 一个 candidate，`plan → candidates → attempt` | **采纳（上游）**：`upstream_pick` 展开候选；供应商本期单凭据 | §5.2、§6.3 |
| 路由策略 / 粘性 | `Routing`（smart / order / rotate / usage / pace / weight / fast / drain…）+ `Affinity`（会话粘住） | **部分**：上游 = 粘性 + LRU + 冷却跳过；更多策略与 per-provider 并发 / RPM 放 P5 | §5.2 |
| 冷却与失败分级 | `Rest` 持久化（`saveRests()`）、阶梯退避 + 上限；429 冷却 / 额度耗尽标 spent / 401 换号 | **采纳**：`gateway_rests.json` + 五级失败分类表 | §5.3、§5.4 |
| 协议能力 | 每协议一个 base URL；`Speaks()` / `Native(model)` 选原生协议；翻译唯一实现 | **采纳**：`SourceSpec.protocols` + 协议选择表 + 转换所有权 | §4.1、§7 |
| 客户端 Key | `Key.Models` 用 `<provider>/<model>`、`<provider>/*`；`Accounts`；`Aliases` | **已落地模式化**：`namespaces:["*"]`、`model_patterns`（`{sourceId}/{model}` / `{sourceId}/*`）、`aliases`；精确 `namespaces` + 裸名 `models` 仍兼容 | §5.5、§14 |
| 降级链 / 路由组 | `fallback: []model` 链；`group/<id>` 虚拟来源；`auto/<model>` | **已落地（显式配置，不违背 N6）**：`groups` / `fallback_chains`，`group/<id>/<model>`、`auto/<model>` | §5.2、§14 |
| 改名史 | `Was / Gave`：旧 id 仍可达、用量仍归它 | **已落地**：供应商记录 `was: Vec<String>`；旧 `{oldId}/model` 解析到当前 id，日志/用量跟当前 id | §4.1、§6.4、§14 |
| 不照搬 | 一个 `Provider` struct 塞 100+ 字段；厂商特判堆在 gateway 里；无账号生命周期治理 | — | 我们保持 `SourceSpec` 小、四类来源各自账本与 driver |

magpie 机制细节与源码出处见**附录 A**。

## 4. 核心模型：`gateway_sources` 合成注册表

### 4.1 类型与 API

新增 `core::modules::gateway_sources`（现有 `gateway_namespace.rs` 是纯静态派生表，不把文件读取 / 供应商台账 / 账本状态引进去）：

```rust
pub enum WireProtocol { Chat, Responses, Anthropic, Gemini } // openai-chat / openai-responses / anthropic / gemini

pub enum SourceKind { Platform, External, Upstream, Provider }

pub enum SourceRef {
    Scope(Scope),                             // wb-cn / trae-global / qoder-cn …
    External(&'static str),                   // doubao / loomy / raccoon
    Upstream { agent_id: &'static str },      // 命名空间 id 即该 agent 的 account scope（kimi-cn → kimi）
    Provider { provider_id: String },         // providers.json 的 id
}

pub struct SourceSpec {
    pub id: String,
    pub kind: SourceKind,
    pub source: SourceRef,
    pub label_key: Cow<'static, str>,   // 平台 / 外部 / 上游静态文案键；供应商用 name
    pub protocols: Vec<WireProtocol>,   // 上游原生可讲协议（有序，首位 = 首选）
    pub default_on: bool,
    pub order: u32,                     // 展示顺序：平台 0–5 → 外部 10 → 上游 20 → 供应商 30（providers.json 顺序）
    pub conflict: bool,                 // 仅 Provider：id 命中保留字 → 让路（不进 resolve）
}
```

对外 API（全部是**元数据**，不读凭据）：

- `all_sources() -> Vec<SourceSpec>`：平台 6 + 外部 3 + 上游 ready N + `providers.json` 全部记录（含未启用）
- `resolve(id) -> Option<SourceSpec>`：整段精确匹配（沿用「禁前缀推断」）；`conflict=true` 的供应商不返回
- `split(model) -> Split<'_>`：取第一个 `/` 或 `:`，其前段**整段命中 `resolve`** 才剥前缀；否则原样裸名（`Split { source: Option<SourceSpec>, bare: &'a str }`）
- `reserved_ids() -> Vec<&'static str>`：平台 6 + 外部 3 + 全部 upstream `account_scopes`（含 planned）+ `v1` / `api` / `group` / `auto`
- `invalidate()`：`providers.json` 保存 / 删除后调用；另有 `mtime + len` 兜底刷新

**性能约束**：`all_sources()` 不读任何凭据 —— 只读静态元数据 + `providers.json`（轻量 JSON，mtime 缓存）。`upstream_accounts` 是密封文件，只在 `ready_state()` 与 driver 选号时经 **30s TTL 缓存**读取（增删改启用后 `invalidate_upstream_accounts()` 立刻失效），绝不进请求路径的重复解密。

`RelayTarget` 扩两支并**去 `Copy`**（改 `Clone`）：

```rust
pub enum RelayTarget {
    Wb(Region), Trae(TraeVariant), Qoder(QoderRegion), External(&'static str),
    Upstream(&'static str), // agent_id；命名空间 id 即其 account scope
    Provider(String),       // provider_id
}
```

### 4.2 命名空间 id 全表

| 组 | id | 状态 |
|:--|:--|:--|
| 平台账号池 | `wb-cn` `wb-global` `trae-cn` `trae-global` `qoder-cn` `qoder-global` | 不变，`default_on=true` |
| 外部平台 | `doubao`（不变）+ `loomy` + `raccoon` | 新增两条；`default_on=false` |
| 上游账本（ready） | `kimi-cn` `zcode-cn` `gemini-cn` `copilot-cn` `pi-cn` `mcode-cn` | 新增；`default_on=false` |
| 上游账本（planned） | `codebuddy-cn` `grokbuild-cn` `agy-cn` `omp-cn` | **不入册**（`api2=planned` / 无 `upstream_base`）；adapter 就绪后自动入册；id 仍进 `reserved_ids` |
| 供应商 | `{providerId}` | 每个 `providers.json` 记录一条（含未启用；启停见 §4.5）；id 规则 `[a-z0-9][a-z0-9._-]*`（无 `/`、`:`），不得命中 `reserved_ids` |

**为什么上游账本用 `kimi-cn` 而不是 `kimi`**：

1. 与「账号作用域即命名空间」同一条规则：`upstream_providers::registry()` 的 `account_scopes` 本来就是 `kimi-cn` …，与平台 `wb-cn` 同构，不发明第二套命名。
2. 避开与供应商 id 撞名：同一家 Kimi 往往**同时**有订阅账号（上游账本）与 API Key 供应商（`kimi-code` 预设或自定义 `kimi`）—— 后者是极可能的用户命名；`kimi-cn` 与 `kimi-code` / `kimi-code-cn` 互不为前缀。
3. 未来同一 agent 若有海外号，直接加 `kimi-global`，不破坏现有前缀。

已知取舍：模型名前缀永远先按来源 id 试切；若某 provider id 恰与裸模型名的首段同名（provider `meta-llama` 与模型 `meta-llama/llama-3`），会按来源解析 —— 文档明示，保存时不硬拦。

**上游 ready 判定是一个函数**：`upstream_providers::provider(agent)` 满足 `api2_status == Some("ready")` 且 `adapter_for(agent).and_then(|a| a.base_url).is_some()` 且 `upstream_protocol != Some("mixed")`；不手写名单。

### 4.3 冲突 / 保留 / 让路

- 命名空间全局唯一，且任意两条不得互为前缀（沿用现有不变量）。
- 新建 / 改 id 命中 `reserved_ids()` → 保存拒绝 `[provider_namespace_reserved]`。
- 存量用户已有冲突 id 的供应商：Registry 合成时**供应商让路** —— `conflict=true`、`resolve` 不返回；`guard_namespace` 若发现模型名前段命中某个 conflicted 供应商 id → `400 provider_namespace_conflict`（不静默走错源）；该供应商仍可走自己的独立端口；UI 供应商卡标「与内置命名空间冲突 → 复制为新 id」。

### 4.4 三态与 `readyState`

| 状态 | 判据 | 消费点 |
|:--|:--|:--|
| 在册 | `gateway_sources::resolve(id).is_some()` | 保存校验、错误文案的「在册清单」 |
| 启用 | `config.is_enabled(id)`（`namespaces` 含它；空列表回落默认 6 条平台 —— 不变） | 请求路由（`guard_namespace`） |
| 可用 | 启用 ∩ `ready_state(spec) == Ok` | `/v1/models`、池总览、命名空间页健康态、Key 授权候选 |

`ready_state(spec) -> ReadyState`（`Ok | NoCredential | NeedsReauth | Conflict`，仅管理面与 `/v1/models` 调用，带缓存）：

- `Platform`：`gateway_namespace::has_accounts(spec)` 为真 → Ok，否则 NoCredential（不变）
- `External`：`external_credits::gateway_accounts(provider.key())` 非空 → Ok，否则 NoCredential
- `Upstream`：该 `agent_id` 有 enabled 且 credential 非空的账号 → Ok；有 enabled 账号但全部 `last_error` 为 auth 类 → NeedsReauth；否则 NoCredential
- `Provider`：`conflict` → Conflict；主 `apiKey` 或任一 `slots.*.apiKey` 非空 → Ok；否则 NoCredential
- 注意：供应商凭据是**静态 API Key**（`ProviderRecord.api_key` + 槽位可覆盖），**没有 OAuth 刷新**；不要把它当可刷新凭据。

### 4.5 启用口径与 `namespaces` 同步

- **供应商**：`provider.enabled` 是真源（DP-S2）。保存 `enabled=true` 的 provider 自动把 `{providerId}` 写进 `gateway_unified.namespaces`；停用 / 删除时移除。命名空间页对供应商只做「显示 + 跳转供应商」，不单独勾选。
- **上游账本**：命名空间页启用 → 写 `namespaces`；账号级 `enabled` 仍归账号页（来源级 × 账号级是两把不同的开关）。
- **外部平台**：与 `doubao` 一致，命名空间页勾选启用 `loomy` / `raccoon`（各自的本地网关开关不动）。
- **种子规则（修既有陷阱）**：`namespaces == []` 的语义是「回落默认 6 条平台」。若第一次给供应商 / 上游命名空间打勾时直接 `push`，会把默认 6 条挤掉。统一封装 `UnifiedGatewayConfig::enable_namespace(id)` / `disable_namespace(id)`：
  - enable：若当前 `namespaces.is_empty()`，先写入 `default_specs()` 的 6 个 id 再 push `id`；
  - disable：`retain(|x| x != id)`；结果为空就保持空（= 回落默认 6 条，等价于「平台默认开、其余关」）。

## 5. 请求管线

### 5.1 分派拓扑

```
POST /v1/chat/completions | /v1/messages | /v1/responses        （统一入口，57892）
  → authenticate（统一 Key）
  → resolve_route_target（别名改写 → group/<id>/<model> / auto/<model> / guard_namespace + fallback_chains）
  → model_allowed_extended（模型白名单 + model_patterns，按 bare 判；空 = 不限）
  → middleware chain（WP-A，不变）
  → gate_before_request（KeyActor.check_quota_and_count + BudgetPolicy 日/月 USD + 并发；主备回落时在 dispatch_with_fallback 外层只判一次，permit 贯穿两次尝试）
  → plan_candidates(spec, inbound) → Vec<Candidate>
  → attempt 循环（来源内首字节前换号，最多 max_rotate 个；provider 1 个；显式 fallback 链仅在首字节前跨来源切换）
  → bill_after_response（usage → actor + USD 预算 + 统一日志 + route_decisions）
```

分派：

```
dispatch_one(spec, inbound, body, actor)
  ├─ RelayTarget::Wb / Trae / Qoder    → 既有中继（不动）
  ├─ RelayTarget::External(provider)    → forward_external（三协议既有；loomy / raccoon 同一条）
  ├─ RelayTarget::Upstream(agent_id)    → sources::upstream::relay
  └─ RelayTarget::Provider(provider_id) → sources::provider::relay
```

新增 `crates/buddy-switch-gateway/src/sources/`：`mod.rs`（`Candidate` / `dispatch` / `gate_before_request` / `bill_after_response`）、`upstream.rs`、`provider.rs`（`external` 保持现有 `external.rs` 不挪）。

- `guard_namespace` 的返回从 `&'static NamespaceSpec` 改为 `SourceSpec`（owned）；下游消费 `&SourceSpec`。
- `unified::config` 的 `validate / enabled_namespaces / is_enabled / usable_namespaces / known_ids` 全改读注册表（`enabled_namespaces() -> Vec<SourceSpec>`）；`effective_namespaces` 仍是唯一判据（含空列表回落）。
- `known_ids()` 改为注册表快照（平台 + 外部 + 上游 ready + providers），错误文案同源。

### 5.2 候选规划与尝试（借 magpie `plan → candidates → attempt`）

`Candidate { source_id, member, reason }` —— `member` 为上游 `account_id` 或 `provider_id`；`reason ∈ sticky | lru | resting-only | fixed | single`。

**Upstream 选号顺序**（`upstream_pick`）：

1. 取该 `agent_id` 的 enabled 且有 credential 的账号（30s TTL 缓存）；若 Key 为 `scope_mode=Selected` 且 `scope_accounts` 非空 → 只保留命中 `account_id` 的（DP-S5）。
2. 排除本次已试过的账号。
3. **粘性**：有会话键且 `(source_id, session_key)` 记录的账号仍可用 → 排第一。会话键沿用统一入口现有提取法（无会话键则跳过）；TTL 复用 `sticky_ttl_ms`。
4. 其余非冷却账号按 **LRU**（进程内 `last_used`，重启清零）排序。
5. 全在冷却 → 取 `rest_until` 最早解冻的一个试一次（避免长时全拒）。
6. 没有候选 → `503 upstream_no_account`。

**尝试**：最多 `config.max_rotate` 个候选（≥1）；每个候选发出请求前检查是否已过首字节；成功或最终失败后统一写 `route_decisions`（含 attempts 与每步原因）与请求日志。**Provider**：来源为单候选；若配置了 `keys[]` 多 Key 池，则在来源内按权重轮转选 Key，失败（401/403/429/5xx/网络错误）换下一把并记冷却（`sources/key_pool.rs`），冷却中优先未冷却候选，全部冷却按最早解冻兜底；槽位自带独立 Key 时不混池。

**D3 模型主备回落**：Key 绑定 `models[0]/[1]` 时，主模型可重试状态（429 / 500 / 502 / 503 / 504）且备用模型通过 `guard_namespace` 则仅回落一次（总出站 ≤ 2；`model_plan=backup` 不二次回落）；跨命名空间回落时把 `KeyActor` 的 `namespace / sourceKind` 换成备用来源（日志与配额归因不串源）。

> P5 显式跨来源链：配置 `groups[id]`（成员 `{sourceId}/model` 或 `{sourceId}/*`）与 `fallback_chains[sourceId]`（备用模型列表）；`group/<id>/<model>` 按成员顺序展开、`auto/<model>` 在已启用且已授权来源中取首可用为主来源，两者尾部都会追加 `fallback_chains`（去重，总链路最多 5 跳）。跨来源只在**首字节前**切换，不违背 N6。
>
> 回落闸（原 gap review P2-4）：`gate_before_request` 已提升到 `dispatch_with_fallback` 外层，一次客户端请求只判一次配额 / 预算 / 并发；permit 随请求贯穿两次出站并在结束时归还，不双占。

### 5.3 失败分类与重试

| 上游结果 | 分类 | 动作 | 备注 |
|:--|:--|:--|:--|
| 401 / 403（auth 信封） | `Unauthorized` | 换下一个；写账号 `last_error` + `credential_health` | 不冷却 |
| 403 账号停用 / 封禁（`error.code=account_inactive`、原话仅 `account is not active`、`TEMPORARILY_SUSPENDED` / `account has been banned` / `410004` / `*-blocked:suspended`） | `AccountInactive` | 换下一个；写 `last_error`（**不写** `credential_health` 吊销）；rest `reason=suspended` 6h + 限流提示 | 只认 403；带 billing 说明的仍走 `Quota` |
| 429 | `RateLimit` | 换下一个；`gateway_rests::note_failure(RateLimit, retry_after)` + 限流提示 | 冷却阶梯递增 |
| 402，或 403/400 信封判为额度耗尽（`error_sniffer`） | `Quota` | 换下一个；rest 30min + 限流提示 | 与 429 分开记 |
| 5xx / 连接失败 / 首字节前读超时 | `Transient` | 换下一个；不冷却 | |
| 400 / 404 / 413 / 422 等请求错 | `FatalRequest` | **不换**，按统一错误信封透传上游状态与信息 | 换号也无用 |
| 已向客户端发出首字节后的任何错误 | `AfterFirstByte` | 不重试，结束响应并记失败 | N6 |

候选耗尽：

- 一个候选都没试 → `503 upstream_no_account`
- ≥1 个候选且**全部**是 `Unauthorized` / `AccountInactive` 且至少一个 `AccountInactive` → `502 upstream_account_suspended`
- ≥1 个候选且**全部**是 `Unauthorized` → `502 upstream_account_unauthorized`
- 其余 → `502 upstream_all_accounts_failed`（message 汇总各 attempt 原因）

**Provider**（单候选）：401/403 → `502 provider_unauthorized`；其余非 2xx → 透传上游 status，`code=provider_upstream_error`（message 透传）；首字节前连接失败 → `502 provider_upstream_error`。

### 5.4 Rest 冷却（`gateway_rests.json`，DP-S7 / DP-S8）

- 位置：`store_dir()/gateway_rests.json`（**不写**密封的 `upstream_accounts.json`）。形状 `{ "version": 1, "rests": { "<sourceId>": { "<member>": { "until": 1790000000, "level": 2, "reason": "rate_limit" } } }, "notices": { "<sourceId>": { "<member>": { "reason": "rate_limit", "status": 429, "message": "…", "at": 1790000000, "until": 1790003600 } } } }`；原子写；不含密钥，`notices.message` 只存上游错误摘要（≤500 字符，不存请求凭据）。
- 阶梯：`level 1 → 60s`；`ladder = min(60 × 2^(level−1), 1800)`；有 `Retry-After` 时 `wait = clamp(max(retry_after, ladder), 5, 1800)`；`level` 递增、上限 6；`reason=quota` 固定 1800s（不递增）；`reason=suspended` 固定 21600s（6h，不递增）。
- **限流提示（`notices`，移植 magpie `gateway/limit_notice.go`）**：冷却有 30min / 6h 上限、重启也会丢，可能远早于供应商声明的限制解除时间；因此每次 `RateLimit` / `Quota` / `AccountInactive` 失败在记冷却的同时单独落盘一条提示。`until` 取 `retry_after_secs` 加当前时间（上限 30 天）；本次未给时间而旧提示的 `until` 仍有效时沿用旧值。提示在 `until` 前有效，无 `until` 时保留 30 天；`note_success` / `clear_member` / `clear_source` / `clear_all` 同时清掉提示。**提示不参与选号**，仅经 `gateway_rests::snapshot()` 暴露解释用。
- 读：进程内快照（`RwLock<HashMap>`），写时同步落盘；启动 / 写时清理过期条目。
- 成功一次 → `note_success`：删条目（level 清零）。
- 手动清除：
  - **显式端点** `POST /api/unified-gateway/rests/clear`（server `api/gateway.rs`；Tauri 命令 `clear_unified_gateway_rests`；前端 `clearUnifiedGatewayRests`，池总览「清除错误」按钮）。body `{ sourceId?, member? }`：两者都给 → `clear_member`；只给 `sourceId` → `clear_source`；都缺 → `clear_all`；只给 `member` → no-op。实现：`unified::admin::clear_rests_payload`（core 侧 `clear_provider_rests` 在 provider save / delete / test 时清对应来源；账号停用 / 启用、保存凭据沿用既有清理）。
- 语义：`gateway_rests` 是**瞬态运行状态**，不进备份、不进 Profile。

### 5.5 横切：权限 / 配额 / 日志 / 错误码

- **Key 授权（模式化）**：`record.namespaces` 支持精确 id 与通配 `"*"`（`authorizes` 判定）；`record.model_patterns` 支持 `{sourceId}/{model}` / `{sourceId}/*`（`model_allowed_extended`）；`record.model_aliases`（JSON `aliases`）把请求侧别名改写为 `{sourceId}/{model}` 或 `{sourceId}/*`。`group/<gid>` 需 `record.authorizes("group")` 或 `record.authorizes("group/<gid>")`（通配 `*` 覆盖）。创建 / 编辑 Key 的命名空间候选 = `all_sources()`；Tauri 命令 / HTTP API / TS wrapper 已暴露 `modelPatterns` / `aliases`。`biz_namespace` 仍只许 `wb-*`（不变）。
- **账号白名单**（`scope_mode=Selected` + `scope_accounts`）：
  - Platform / External：既有语义（平台 uid / 外部账号 id）
  - Upstream：`upstream_accounts.account_id` 白名单（driver 选号前过滤）
  - Provider：单凭据无账号维度 → 忽略 `scope_accounts`（DP-S5）；用 `models` 白名单控模型
- **配额 / 预算**：公共函数 `sources::gate_before_request` 负责 `KeyActor.check_quota_and_count`（原子判 + 记一次请求）与 `BudgetPolicy` 日 / 月 USD + **并发**：`BudgetStore::try_acquire_scoped("unified", keyId, policy)` 在同一把锁内判定并占用并发槽，返回 RAII `GatePermit`（请求结束 / 被 drop 时 `release_scoped` 归还）；`sources::bill_after_response` 负责 usage → actor token 账本 + USD → `budget_record_cost_scoped("unified", …)`。统一入口的 **External / Upstream / Provider** 分支与两个独立端口薄壳共用；平台分支（WB / Trae / Qoder）也统一改为 `try_acquire_scoped` + `GatePermit` / `BudgetPermit` 原子占槽（WB 不再 check+acquire 两步；Trae / Qoder 补作用域前缀占槽），主备回落由 `dispatch_with_fallback` 外层单次 gate。
- **来源 / 账号级限流与排队**（`sources::throttle`）：来源级并发 `source_max_concurrency`（默认 8）+ RPM `source_max_rpm`（0 不限）；账号 / 供应商标识级 `account_max_concurrency`（默认 4）+ `account_max_rpm`（0 不限）；满槽 / 超 RPM 进入 FIFO 队列，等待上限 `queue_max_wait_ms`（默认 30s），超时返回 `429 source_rate_limited`（不计失败、不冷却）。Upstream 按账号、Provider 按供应商 id 作为账号维度；限流 permit 随请求结束自动释放。
- **请求日志 / 观测**：每条带 `namespace` + `sourceKind`（`platform|external|upstream|provider`）+ `account` + 真实 token（`promptTokens / completionTokens / cachedTokens`）：
  - External：`account` 优先读取下游本地网关可选响应头 `x-buddy-external-account`（缺失回退外部命名空间 id）；非流式读包 / 流式 tail 解析 usage；同时走 `bill_after_response` 记 token 与 USD 预算；上游响应头（除逐跳 / content-length / content-encoding）原样透传。
  - Upstream：成功时 `account` 取内部头 `x-buddy-upstream-account`（命中账号 id），失败时取 `SourceError.account`（最后一次尝试的账号 id；`upstream_no_account` 等确实无账号为空）；成功 / 失败都落日志（非流式解析 JSON usage，流式在结束时解析 SSE tail）。
  - Provider：`account` = provider id；错误路径记 status / error / 0 token；非流式回包透传上游 status 与响应头（转换响应覆盖 content-type 为 application/json）。
  - 前端请求日志可按 `sourceKind`（pool 的 `SOURCE_KIND_FILTERS`）与来源分组（`deriveLogScope`）筛选；`namespace` / `sourceKind` 注入自 `KeyActor::with_source`（跨命名空间回落时切到备用源；`/biz/*` 同样带源）。
  - 决策字段（原 gap review P3-2 已修）：driver 成功响应通过内部头（`x-buddy-internal-attempts` / `x-buddy-internal-selection-reason`）回传摘要，`dispatch_one` 读走后回填日志 `attempts`（`[{member,reason,chosen}]`）、`selectionReason`、`traceId`（`x-trace-id` 优先、回退 `x-request-id`）并剥离内部头不透传客户端；Driver 来源的 selection 只归并到 driver 完成点写一次（Platform 仍在前置写），不再重复。`route_decisions.jsonl` 仍保留完整尝试明细。
- **错误信封（按入站协议）**：`/v1/messages` 返回 Anthropic 信封 `{"type":"error","error":{"type","code","message"}}`；`/v1/chat/completions` 与 `/v1/responses` 返回 OpenAI 信封 `{"error":{"message","type","code","param":null}}`。
- **新增错误码**（需登记前端文案表）：

| code | HTTP | 场景 |
|:--|:--|:--|
| `provider_namespace_reserved` | 400（保存） | 供应商新建 / 改 id 命中 `reserved_ids` |
| `provider_namespace_conflict` | 400（请求） | 模型前缀命中让路的冲突供应商 |
| `provider_disabled` | 400 | 供应商停用 / 不在启用集 |
| `provider_not_found` | 404 | 凭据台账里读不到 provider（并发删除） |
| `provider_unauthorized` | 502 | 供应商 API Key 被上游拒绝 |
| `provider_upstream_error` | 透传 / 502 | 供应商上游其他非 2xx / 首字节前连接失败 / 代理或客户端初始化失败 |
| `invalid_body` | 400 | 请求体为空或不是合法 JSON 对象（provider driver） |
| `invalid_json` | 400 | 统一入口解析请求体失败 |
| `upstream_no_account` | 503 | 无可用账号（含被 `scope_accounts` 滤空） |
| `upstream_account_unauthorized` | 502 | 所试候选全部 401/一般 403 |
| `upstream_account_suspended` | 502 | 所试候选全部鉴权失败且至少一个是 403 账号停用 / 封禁 |
| `upstream_all_accounts_failed` | 502 | 候选耗尽（非全 auth） |
| `upstream_source_invalid` | 500 | `RelayTarget::Upstream` 指向的来源不在册或类型不符 |
| `upstream_adapter_missing` | 502 | 上游 agent 没有对应 adapter |
| `upstream_base_missing` | 500 | 上游 / 供应商 adapter 的 base URL 未配置 |
| `upstream_plan_failed` | 502（upstream）/ 400（provider） | 请求转换规划失败（如协议 mixed / 模型缺失） |
| `upstream_request_invalid` | 透传 4xx | 上游返回的 FatalRequest 原样透传 |
| `source_protocol_unsupported` | 400 | 入站协议对该来源不可达 |
| `source_rate_limited` | 429 | 来源 / 账号并发或 RPM 排队超时（不冷却、不记失败） |
| `upstream_client_failed` | 502 | Upstream 统一出站 client 初始化失败（代理 / TLS 配置非法） |
| `group_not_found` | 400 | `group/<id>` 未在 `gateway_config.groups` 中定义 |
| `model_not_allowed` | 403 | 裸模型不在 Key 的 `models` 白名单 |
| `provider_namespace_conflict` | 400 | 模型前缀命中让路的冲突供应商（由 `guard_namespace` 返回） |

（沿用既有：`namespace_prefix_required` / `empty_model_name` / `namespace_not_enabled` / `namespace_forbidden` / `biz_namespace_*` / `invalid_api_key`。`provider_namespace_reserved` 为保存期 400，见 §4.3。）

## 6. 四类来源的 driver 规格

### 6.1 Platform（不动）

6 条 `NamespaceSpec` 保持 `gateway_namespace` 静态表；Registry 投影成 `SourceSpec`（`protocols=[Chat, Responses, Anthropic]`）；`RelayTarget::{Wb,Trae,Qoder}` 与既有 `dispatch_one` 分支不动。

### 6.2 External（补 Loomy / 小浣熊）

- `EXTERNAL_NAMESPACES` 增加 `loomy`、`raccoon`（`default_on=false`，`product=External`，labelKey `gateway.namespace.loomy` / `gateway.namespace.raccoon`）。
- `ready_state` = `external_credits::gateway_accounts(provider.key())` 非空。
- 路由：`RelayTarget::External(key)` → 既有 `forward_external`（57896 / 57897 / 57898）；模型目录为空 → 直通（§8）。
- **External 双前缀兼容**：`/v1/models` 对本类来源只输出单层 `{id}/{model}`；请求侧 `guard_namespace` 对 External 裸名里遗留的重复 `<id>/` 前缀（旧 `/v1/models` 曾广播的 `doubao/doubao/...` 形态）循环剥离到单层后再路由到同一外部源（只对 External 生效，不放过其他来源的非法前缀）；Key `models` 白名单按剥离后的裸模型名判定。
- 记账：`forward_external` 走 `bill_after_response`（token + `unified:{keyId}` USD 预算）；流式与平台中继同口径。无新 driver、无新选号；各自本地网关开关不动。
- **模型目录（§14.3 补齐）**：`external::models_catalog(provider, refresh)` 返回 `ExternalCatalog { ids: Option<Vec<String>>, source, fetched_at, note }`（与 Upstream `ModelsCatalog` 同口径）。豆包为内置静态表（`builtin`）；Loomy / 小浣熊实时拉取各自上游目录接口（Loomy `https://loomyad.xunfei.cn/api/v1/models`；小浣熊 `https://xiaohuanxiong.com/api/web/llm/v2/model_catalog`，带账号凭据与平台头）。成功缓存 10min / 失败负缓存 60s，`refresh` 跳缓存；缓存 key 含平台 + 凭据 FNV-1a 指纹；失败保留上次成功并标 `cached` + `note`，无上次成功则 `ids: None` + `source: "unavailable"` + 真实原因；不从内置表硬猜模型 id。统一入口 `collect_namespace_models` 的 External 分支已接入。

### 6.3 Upstream（上游账本入统一入口）

- **入册**：`upstream_providers::registry()` 按 §4.2 ready 判定；每个 `account_scopes` 生成一条 `id = scope`、`source = Upstream { agent_id }`。本期 6 个 ready，每个 1 个 scope。
- **协议**：`protocols` 来自 `adapter.protocol`：`openai` → `[Chat]`；`anthropic` → `[Anthropic]`；`gemini` → `[Gemini]`。
- **凭据**：`upstream_accounts` 的 enabled 账号（含 `credential`）；30s TTL 缓存；`refresh_credential` 的刷新沿用既有 `upstream_relay` / 登录链，本设计不改。
- **统一出站 client**：Upstream 出站经统一 `source_client` 工厂（`sources::http_client`），与 Provider 同口径：`upstream_proxy`（空 / `global` 跟随系统、`direct` 显式 `.no_proxy()`、其余按 URL 代理；按配置缓存复用）、`upstream_connect_timeout_ms`（默认 15000）、`upstream_read_timeout_ms`（默认 300000，不设总超时）；client 初始化失败返回 `502 upstream_client_failed`。
- **来源 / 账号限流排队**：来源级 `source_max_concurrency` / `source_max_rpm` 与账号级 `account_max_concurrency` / `account_max_rpm`，排队上限 `queue_max_wait_ms`，超时 429 `source_rate_limited`（§5.5）。
- **请求**：§5.2 选号 → 按 `adapter.auth_header / auth_scheme` 注入（Bearer 或 `x-goog-api-key`）→ 按 §7 选上游 wire → 发请求 → SSE 透传 / usage 解析 → `bill_after_response`。
- **账号选号策略与权重（§14.3 补齐）**：每个来源可通过 `gateway_config.upstream_routing: { sourceId: strategy }` 指定 `order / rotate / usage / pace / weight / fast / cheap / drain / pace-drain`（也接受别名 `round-robin/rr`、`least-used/lru`、`weighted`、`fastest/latency`、`cheapest`、`pacedrain` 等；空 / `smart` / 未配置 / 未知值沿用原默认排序：sticky → 剩余额度比例 → last_used）。`StoredAccount.weight`（1..=100，`add` 可选传入、`update_weight` 可改）供 `weight` 策略加权轮转；`pace` 计算 `剩余额度比例 × 100 / max(距重置小时数, 1)`（重置时间未知按 168h，重置已到期按已用 0 + 1h 窗口，无额度窗口按 `100/168`）。运行态记录使用次数、成功耗时 EWMA 与 drain 粘住；`cheap/free/expiring/free-cheap/fit` 在单一来源价格/免费维度无区分时退化为 `order`。
- **四家 adapter 登记**：`upstream_providers::adapter_for` 为 `codebuddy` / `grokbuild` / `agy` / `omp` 显式登记 `Authorization: Bearer` 适配器元数据与 `planned_evidence` 原因；四家仍保持 `api2: false` / `api2_status: "planned"` / `upstream_base: None`（无公开固定 API Key base，见 §14.3 证据）。`gateway_sources::upstream_ready` 仍按 `api2_status == "ready"` + 协议非 `mixed` + `adapter.base_url` 非空过滤；未来翻 ready 即自动入册。
- **模型目录**：`sources::upstream::models(source_id)` 返回 `ModelsCatalog { ids, source, fetched_at, note }`：adapter 静态表标 `builtin/None`；缓存命中标 `cached/last_success_at`（上次刷新失败会带 `note`）；本次实时拉取标 `live/now`；刷新失败保留旧值仍标 `cached` + 旧成功时间 + `note`；无值标 `unavailable/None`。首次 / TTL 10 分钟过期后 `GET`（openai `${base}/models`；anthropic `${base}/v1/models`；gemini `${base}/models`，带同一套认证头），超时 5s；失败负缓存 60s、保留上次成功；空 / 不支持 → 直通。
- **独立端口 57910–57929**：保留，改调 `sources::upstream::relay` 的 `fixed_account = Some(account_id)` 模式（不走选号、不冷却；Key 仍 `upstream_key(agent, account)`）。

### 6.4 Provider（供应商入统一入口）

- **入册**：`providers.json` 全部记录（含未启用）；`id = provider.id`；`protocols` = 主 `apiFormat` + `slots` 键（`responses` / `anthropic` / `gemini`）推导去重，主格式排前。
- **冲突**：`conflict = reserved_ids().contains(id)` → 不进 `resolve`。
- **凭据**：`apiKey`（槽位用 `slots.*.apiKey` 覆盖）；**无 OAuth**。`ready_state`：主或任一槽位 `apiKey` 非空 → Ok，否则 NoCredential。
- **协议选择（满矩阵，对每个入站）**：
  - 入站 `chat`：主 `openai-chat` 原生；否则主槽位（Anthropic / Gemini / Responses 均可经组合转换）；
  - 入站 `messages`：`slots.anthropic` 原生优先，否则主槽位（chat 经 `protocol::anthropic`；gemini / responses 走 chat 中间表示两段转换）；
  - 入站 `responses`：`slots.responses` 原生优先（主 `openai-responses` 同理），否则主槽位（chat 经 `protocol::responses`；anthropic / gemini 经 chat 中间表示两段转换）。
  - 组合转换由 `plan_upstream` + `relay_non_stream` / `relay_stream` 完成：先把入站请求规约到 OpenAI chat（`inbound_to_chat` / `chat_to_responses_request`），再调 `core::upstream_relay::plan_request` 或 Responses 桥；响应沿用原协议（协议组合原生）原样直通，其余先「上游 → OpenAI chat」（`normalize_non_stream` / `relay_completion_to_chat` / `responses_json_to_chat` / `ResponsesToChatStream`）再「OpenAI chat → 入站」（`message_from_response` / `CompletionAccumulator::to_response_object` / `AnthropicSseStream` / `ResponsesSseStream`）。流式 / 非流式、thinking、tools、usage 均随两段转换保留。
- **模型**：目录 = `provider.models` 经 `model_filters`（include → exclude → mappings）；请求时 `mappings` 反查（别名 → 上游 id），上游 id 直调（DP-S6）；include / exclude **只作用于目录**，不拦请求（避免目录陈旧误杀）。
- **代理**：`model_proxies`（精确 → 通配 → `direct` / `global`）→ `proxy_url` → 系统默认；`direct` 显式调用 `.no_proxy()`（reqwest 默认会自动读环境代理）；`reqwest::Client` 按代理选择缓存复用；不设总超时，`connect_timeout 15s` + `read_timeout 300s`（与 Qoder / Trae SSE 口径一致）。
- **模型目录缓存细节**（与 §8 对应）：静态 `models` 非空直接返回（`model_filters` 后）；为空才拉取 `models_url` / 推导候选。成功 TTL 10min、失败负缓存 60s；**刷新失败保留上次成功值但仍按失败 TTL 60s 重试**；空结果是直通、不缓存成「成功空目录」。拉取超时 8s 覆盖 connect + 读 body 全过程；复用主协议鉴权头 / 槽位参数 / 自定义头 / UA / 代理；cache key 含 `id / baseUrl / apiFormat / modelsUrl / includeNonChat / apiKey 指纹 / model_filters 指纹`（配置变化自然失效）；`invalidate_models_cache`供主动清理；宿主 `providers_save` / `providers_delete` / `providers_test`（server API 与 Tauri 命令）在保存、删除、测试结束（无论成败）时按 provider id 主动失效。
- **请求头覆盖**：`apply_headers` 用 `HeaderMap::insert`，槽位 `params` / 自定义头可真正覆盖默认 `anthropic-version` / `Authorization` 等同名头（不再发出同名双头）。
- **非流式响应透传**：`relay_non_stream` 透传上游 status 与响应头（过滤 hop-by-hop / `content-length` / `content-encoding` 等）；转换响应覆盖 `content-type: application/json`。
- **来源 / 账号限流排队**：Provider 按 `provider_id` 同时占来源级与账号级（供应商标识）并发 / RPM 槽，超时 429 `source_rate_limited`（§5.5）。
- **多 Key 池可配置策略（§14.3 补齐）**：`ProviderRecord.routing`（JSON `routing`，保存时 trim + 小写，接受 `[a-z0-9-]{1,32}`，空串清除为 `None`，非法返回 `provider_routing_invalid`）经 `ProviderRuntime.routing` 传给 `key_pool::candidates_with_strategy`，支持与上游同一套策略（`weight` 按 Key `weight` 加权轮转，`usage / fast / drain / pace` 等按运行态与 Key 权重近似，未配置仍走原加权轮转 + 冷却 + 主 Key 兜底）。Key 池无额度窗口，因此 Key 级 `pace` 以权重近似。
- **`providers::list` 密钥脱敏（§14.3 补齐）**：`mask_secret` 对 ≤8 字符全 `•`、更长串前 4 + `••••` + 后 4；`providers::list` 与 `save` 响应脱敏 `apiKey` / `keys[].apiKey` / `slots.*.apiKey`。进程内显式通道 `providers::list_with_secrets` 供 `agent_bindings::fetch_providers` 与 server/Tauri 独立端口 `sync_all` 使用（不经 HTTP/Tauri 暴露）。编辑时留空/缺省保留旧密钥；把掩码串回传保存会以 `provider_key_masked` 拒绝。`providers.json` 直改缓存指纹失效逻辑不变。
- **改名史 `was`**：`ProviderRecord.was: Vec<String>`（JSON 也接受 `previousId` / `oldId` 写入）；保存改名时把旧 id 并入 `was` 并移动 / 覆盖旧记录；`gateway_sources::resolve(旧id)` 回退解析到当前 id 的 `SourceSpec`，旧 `{oldId}/model` 仍可达，日志与用量归因当前 id。
- **独立端口**：保留 `POST /v1/chat/completions`，裸模型 = 该 provider 已解析；改调 `sources::provider::relay`；不扩三协议（统一入口才是三协议入口）。

## 7. 协议矩阵与转换所有权

| 入站 \ 上游 | openai-chat | openai-responses | anthropic | gemini |
|:--|:--|:--|:--|:--|
| `/v1/chat/completions` | **原生** | 转换（`responses_bridge`） | 转换（`core::upstream_relay`） | 转换（`core::upstream_relay`） |
| `/v1/messages` | 转换（`protocol::anthropic`） | 转换（messages→chat → `responses_bridge`） | **原生** | 转换（messages→chat → `core::upstream_relay`） |
| `/v1/responses` | 转换（`protocol::responses`） | **原生** | 转换（responses→chat → `core::upstream_relay`） | 转换（responses→chat → `core::upstream_relay`） |

规则：

- **满矩阵（3 入站 × 4 上游）**：任意入站对任意上游均可规划；不再有「跨两跳拒绝」格。Provider 与 Upstream 都按同一规则（`plan_protocol` / `plan_upstream`）选路，`full_matrix_accepts_all_twelve_combinations` 锁定 Provider 12 格。
- **组合翻译（两段）**：非原生且不属单跳时，以 OpenAI chat 为中性中间表示：请求先把入站规约到 chat（`protocol::anthropic` / `protocol::responses` 反向、`responses_bridge::chat_to_responses_request`），再由 `core::upstream_relay::plan_request` 转成 anthropic / gemini；响应反过来先归一到 chat（`normalize_non_stream` / `relay_completion_to_chat` / `responses_json_to_chat` / `OpenAiStreamTranslator` / `ResponsesToChatStream`），再由 `message_from_response` / `CompletionAccumulator` / `AnthropicSseStream` / `ResponsesSseStream` 转成入站协议。流式、非流式、thinking/reasoning、tools、usage 均在两段中保留。
- **转换所有权**：`gateway::protocol`（messages / responses ↔ chat）、`core::upstream_relay`（chat ↔ anthropic / gemini，纯函数）、`sources::responses_bridge`（chat ↔ responses，含流式 SSE）三处实现；driver 不内联转换。
- **原生直通**：只改写 `model` / `stream` / 认证头 / 必要协议头（`anthropic-version`、`api-version`），其余请求体原样；SSE 原样透传并旁路 tap usage（`usage_tap`）。
- **Chat → Anthropic / Gemini 转换**（`core::upstream_relay`）：请求方向支持 system、文本 / 多模态图片（Anthropic base64 / url image block；Gemini `inlineData` / `fileData`）、OpenAI `tools` / `tool_choice` → Anthropic `tools` / `tool_choice` 或 Gemini `tools.functionDeclarations` / `toolConfig`、assistant `tool_calls` → `tool_use` / `functionCall`、`role=tool` → `tool_result` / `functionResponse`、`temperature / top_p / max_tokens / stop`；**流式请求** Anthropic body 带 `"stream": true`，Gemini URL 带 `?alt=sse`（否则上游返回 JSON 而非 SSE）。响应方向见 §5.3 与 `normalize_non_stream`：正文 / `reasoning` / `tool_calls` / `finish_reason` / usage（含缓存命中）归一，流式由 `OpenAiStreamTranslator` 统一翻译。
- **Chat ↔ Responses 转换**（`sources::responses_bridge`）：`chat_to_responses_request` 映射 messages/input、assistant `tool_calls`→`function_call`、`tool`→`function_call_output`、`image_url`→`input_image`、`tools`/`tool_choice`/`max_output_tokens`/`temperature`/`top_p`/`reasoning.effort`；`responses_json_to_chat` 映射 output message/reasoning/function_call 与 usage（含 cached/reasoning tokens）；`ResponsesToChatStream` 将 Responses SSE（`output_text.delta`、`reasoning_summary_text.delta`/`reasoning_text.delta`、`function_call_arguments.delta`、`completed/incomplete/failed`）翻成 OpenAI chat chunk SSE（末帧 usage + `[DONE]`）。
- **统一拒绝信封**：仅当来源不存在或来源协议集合不匹配时返回 `400 source_protocol_unsupported`；错误体按入站协议整形（§5.5）。

## 8. 模型目录（`/v1/models` 与模型目录页）

- `collect_namespace_models` 按 `SourceSpec.kind` 分派：
  - Platform：不变；External(`doubao`)：`external::models_catalog` 内置静态表（`DOUBAO_CHAT_MODELS`，标 `builtin`）
  - External(`loomy` / `raccoon`)：`external::models_catalog` 实时拉取各自目录接口（成功缓存 10min / 失败负缓存 60s，`refresh` 跳缓存；失败保留上次成功并标 `cached` + `note`，无值标 `unavailable` + 真实原因，见 §6.2 / §14.3）
  - Upstream：`sources::upstream::models(id)`（成功 TTL 10min / 失败负缓存 60s，刷新失败保留上次成功但按失败 TTL；adapter 静态 `models` 优先；远端 `GET`：openai / gemini `${base}/models`、anthropic `${base}/v1/models`，带同一套认证头，客户端 5s 超时；Gemini `models[].name` 去 `models/` 前缀；cache key 含 base / 协议 / 凭据指纹）
  - Provider：`provider.models` 经 `model_filters` → `{id}/{别名}`；`models` 为空时可走 `models_url` 显式值 / 按格式推导候选拉取（Anthropic 特判 `/v1/models`，Gemini `/v1beta/models`），成功 10min / 失败 60s、刷新失败保留上次成功但按失败 TTL、空结果直通；缓存 key 含 `model_filters` 指纹（过滤变化立即重拉）
  - 模型目录来源标记：Upstream `models()` 与 Provider `models_catalog()` 返回真实 `source` / `fetched_at` / `note`（`builtin` 静态、`live` 实时拉取、`cached` 缓存命中带上次成功时间、`unavailable` 无值带原因）；`collect_namespace_models` 原样透传，不再硬编码 `live/now` 或 `builtin/null`（gap review P3-1 已修）。
- 输出 id 一律 `{sourceId}/{model}`（平台保留既有输出格式不变，快照测试锁定）；External 只输出单层 `{id}/{model}`（旧双前缀请求仍兼容，见 §6.2）。
- 直通规则：目录为空（上游不给列表 / 未拉到 / 外部无清单）→ 命名空间仍可调 `{id}/{任意模型}`，由上游判对错；**目录只是发现手段，请求路径不按目录存在性拒绝**（Key 的 `models` 白名单照常生效）。
- `/unified/models` 与 `/v1/models` 同源；`modelsCount` 供 `/unified/config`。

## 9. 管理面与前端

### 9.1 `/unified/config` 增量 payload

```json
"sources": [
  { "id": "kimi-cn", "kind": "upstream", "labelKey": "gateway.namespace.upstream.kimi",
    "enabled": true, "usable": true, "readyState": "ok",
    "accountCount": 2, "protocols": ["chat"], "modelsCount": 12, "conflict": false }
]
```

（现有 `namespaces` / `allNamespaces` 字段保持，前端渐进迁移。）`readyState`: `ok | no_credential | needs_reauth | conflict`。

`gateway_config` 新增可选项（serde 缺省即默认）：`upstream_proxy`（空/`global`/`direct`/代理 URL）、`upstream_connect_timeout_ms`（15000）、`upstream_read_timeout_ms`（300000）、`source_max_concurrency`（8）、`source_max_rpm`（0）、`account_max_concurrency`（4）、`account_max_rpm`（0）、`queue_max_wait_ms`（30000）、`groups`（`id → [成员模式]`）、`fallback_chains`（`sourceId → [备用模型]`）、`upstream_routing`（`sourceId → 策略名`，见 §14.3）。Key 台账新增 `modelPatterns` / `aliases`（与 `models` 并存，旧数据自动缺省为空）。

- 池总览增加 `upstream`、`provider` 两组
- Key 授权候选 = `all_sources()`
- 校验错误文案的「在册清单」改读 `gateway_sources`

### 9.2 前端改动点（P4，交互另开 prototype 定稿）

- 统一网关 · 命名空间页：多出「外部平台（`loomy` / `raccoon`）· 上游账本账号（`kimi-cn` …）· 供应商」三组；健康态直接用 `readyState`
- 统一网关 · 模型目录：按 Registry 分组；供应商模型来自 `model_filters` 后目录
- 统一网关 · 账号池：新增「上游账本」组（按 agent 聚合账号数 / 状态）
- 供应商页：卡上显示「命名空间 `{id}/…`」与冲突警告；保存启用即同步 `namespaces`
- 密钥抽屉：命名空间多选按 4 组列出
- `src/lib/scope.ts`：命名空间展示分组枚举与注册表对齐

## 10. 独立端口：保留为薄壳兼容入口

| 端口 | 去留 | 说明 |
|:--|:--|:--|
| 平台独立端口（WB / Trae / Qoder） | 不动 | — |
| 外部平台端口（57896 / 57897 / 57898） | 不动 | 统一入口 `forward_external` 依赖它；Loomy / 小浣熊启用后走同一条可转发路径 |
| 供应商独立端口（`dedicated_port`） | 保留 | 实现改调 `sources::provider::relay`（裸模型名 = 该 provider 已解析模型）；仍只支持 `/v1/chat/completions` |
| 上游账本 2API 端口（57910–57929，一账号一口） | 保留为「单账号固定口」 | 实现改调 `sources::upstream::relay` 的 `fixed_account` 模式；不新增端口种类 |

结论：**统一入口是主路径；独立端口都是同一 driver 的薄壳，不再有第二份转发实现。**

## 11. 分期实施（P0–P4）

- **P0 注册表底座（不改行为）**
  - 新增 `gateway_sources`（类型 + `all_sources / resolve / split / reserved_ids / invalidate`）；`RelayTarget` 扩 `Upstream(&'static str)` / `Provider(String)` 并去 `Copy`。
  - `unified::config`（`validate / enabled_namespaces / is_enabled / usable_namespaces / known_ids`）与 `unified::routes`（`guard_namespace / dispatch_one / collect_namespace_models / models`）改读注册表 / 消费 `SourceSpec`。
  - 供应商记录此时还没进 `namespaces` ⇒ 未启用 ⇒ 行为不变。
  - 验收：现有测试全绿；既有 7 条命名空间 `/v1/models` 与 `/unified/config` 快照逐字节一致；`reserved_ids` / 冲突让路 / 前缀互斥单测。
- **P1 外部平台补全**
  - `EXTERNAL_NAMESPACES` 加 `loomy` / `raccoon` + labelKey + 文案；`ready_state` 接 `external_credits`；模型空 → 直通。
  - 验收：`/unified/config` 出现两条（无账号时 `usable=false`）；启用且有账号后 `usable=true`；三入站经既有 `forward_external` 通。
- **P2 上游账本入统一入口**
  - `gateway_rests` 模块；`sources/mod.rs`（`gate_before_request / bill_after_response / Candidate / dispatch`）；`sources/upstream.rs`（relay、pick、models、`fixed_account`）；`dispatch_one` 接 `Upstream`；`collect_namespace_models` 上游分支；`dedicated_port.rs` 上游口改薄壳。
  - 验收：两个 kimi 账号 —— 有会话键时粘性固定、无会话键时 LRU 轮转；一个 401 → 自动换另一个并写 `last_error`；429 → 冷却落盘（重启仍生效）；全失败 502 稳定码；`kimi-cn/k2` 的 `/v1/chat/completions` 与 `/v1/messages` 通（openai 转换）；`zcode-cn` `/v1/messages` 原生；`gemini-cn` 仅 chat；模型列表缓存与拉取失败直通；原 57910–57929 端口回归（固定账号）。
- **P3 供应商入统一入口**
  - `sources/provider.rs`（协议选择、映射反查、代理、SSE、usage）；`providers::save` 加保留字校验；`enable_namespace / disable_namespace` 种子规则与启用同步；`dedicated_port` 供应商口改薄壳。
  - 验收：OpenAI-chat 供应商三入站全通（messages / responses 经转换）；Anthropic 主 / 槽位供应商 `/v1/messages` 原生、chat 转换、responses 400；openai-responses-only 供应商 `/v1/responses` 原生、其余 400；保存 id 命中保留字 → `provider_namespace_reserved`；启用 provider → namespaces 同步且默认 6 条仍启用；`mappings` 别名调用 → 上游 id 且目录显示别名；4 上游格式 × 3 入站最小矩阵（成功 / 流式 / 错误）。
- **P4 管理面 / 前端 / 清理**
  - `/unified/config` 的 `sources` 载荷；池总览、Key 候选；前端四处；删掉手写记账副本；同步 [`UNIFIED-GATEWAY-ARCH.md`](UNIFIED-GATEWAY-ARCH.md) §11「新增平台契约」补「新增供给源契约」。
  - 验收：门禁 `npm run build`、Rust 测试、`check:api` / `check-scope-registry` 全绿。

## 12. 待拍板（DP-S1～DP-S8）

| # | 问题 | 推荐 | 影响 |
|:--|:--|:--|:--|
| DP-S1 | 上游账本命名空间用作用域 id（`kimi-cn`）还是 agent id（`kimi`） | **作用域 id**（与 `wb-cn` 同构；避开供应商 id `kimi` / `gemini` 撞名；与预设 `kimi-code` 不互为前缀） | 全表 id、文档、测试 |
| DP-S2 | 供应商启用：单开关（`provider.enabled` 自动同步 `namespaces`）还是双开关 | **单开关** + 种子规则（§4.5） | 配置一致性；命名空间页对供应商只读 |
| DP-S3 | 上游多账号默认选号 | **粘性会话 + LRU 兜底 + 冷却跳过**（`max_rotate` 作为单请求最大尝试数） | 多账号体验 |
| DP-S4 | `loomy` / `raccoon` 命名空间 id 是否带 `-cn` | **不带**（与既有 `doubao` 同形）；账本侧作用域 `loomy-cn` / `raccoon-cn` 不动 | 与 DP-S1 的命名差异写进文档 |
| DP-S5 | Key 的 `scope_accounts` 对 `provider` 是否生效 | **不生效**（单凭据无账号维度，用 `models` 控模型）；对 `upstream` 生效（按 `account_id`） | Key 权限 UI 说明 |
| DP-S6 | `model_filters.mappings`（上游 id → 别名）在统一入口是否可调用 | **两者都认**：`/v1/models` 输出别名，请求别名反查上游 id；上游 id 也可直调 | 模型目录与转发查表 |
| DP-S7 | 冷却状态存哪 | **独立 `gateway_rests.json`**（瞬态运行状态，不写密封的 `upstream_accounts`，不进备份） | 落盘与清理 |
| DP-S8 | 冷却参数 | **60s 起 ×2 阶梯、上限 30min、成功清零；429 与 `Retry-After` 取大**；quota 固定 30min | 失败体验 |

**本轮明确不做（P0–P4 阶段边界；其中供应商多 Key 池已在 P5 收尾落地）**：`codebuddy` / `grokbuild` / `agy` / `omp` 的 adapter 实现；外部平台模型目录硬猜；前端原型（另开 prototype）。

## 13. 风险 · 兼容 · 验收

**风险**

- `config.validate` / `is_enabled` 的「空列表回落默认 6 条平台」语义要保持；新增的 `enable_namespace` 种子规则是唯一写 `namespaces` 的入口，避免手改配置把默认 6 条挤掉。
- `RelayTarget` 去 `Copy` 的编译波及面（`relay_target_of`、`dispatch_one`、测试）。
- `upstream_accounts` 是密封文件（`crypto_at_rest`）：**绝不能**放到每请求路径重复解密；注册表只读静态元数据，凭据只在 driver 选号时经 30s TTL 缓存读取，增删改启用即失效。
- 存量 provider id 冲突（§4.3 让路规则），不得静默改路由。
- `model_filters.mappings` 的值域校验：别名不得含 `/` 或 `:`（否则与命名空间分隔符冲突）。
- Provider 无 OAuth：不要为供应商写刷新流程；`slots.*.apiKey` 是覆盖值不是可刷新凭据。
- `gateway_rests.json` 只含账号 id / provider id、时间与上游错误摘要，不含密钥；写失败只告警不阻断请求。
- 会话键提取失败时退化为 LRU（不固定），可接受。

**验收（汇总）**

- Registry：4 类合成计数；未知 id 不入册；planned 上游不入册；冲突供应商让路；预留 id 保存被拒；前缀互斥。
- 路由：新命名空间未启用 → 400 `namespace_not_enabled`；未授权 → 403 `namespace_forbidden`；provider 停用 → 400 `provider_disabled`；协议不支持 → 400 `source_protocol_unsupported`；冲突供应商 → 400 `provider_namespace_conflict`。
- 不变量：现有 7 条命名空间的模型列表、Key 授权、配额路径逐字节不变（快照测试）。
- 上游选号：两账号 `401` → 换号；`429` → 冷却跳过并落盘；全失败 → 502 稳定码；冷却过期后恢复。
- Provider：4 种上游格式 × 3 种入站最小矩阵（成功 / 流式 / 错误）；`provider_unauthorized` 与透传错误。
- 门禁：`npm run build`、Rust 测试、`check:api`。

## 14. P5 能力落地与后续扩展

### 14.1 已落地（2026-12-25）

- **`group/<id>` 虚拟来源 + `auto/<model>` + 显式跨来源降级链**：`gateway_config.groups: {id: ["{sourceId}/{model}" | "{sourceId}/*"]}` 与 `fallback_chains: {sourceId: [...]}`；`group/<id>/<model>` 按成员顺序展开、`auto/<model>` 在已启用且已授权来源中取首可用为主；两者尾部追加显式链（去重、最多 5 跳）。仅首字节前跨来源切换，不违背 N6。
- **Key 授权模式化**：`namespaces: ["*"]` 通配；`model_patterns` 支持精确（`models` 清单）、通配（`*` / `?`）、正则（`re:<正则>` 或 `{sourceId}/re:<正则>`，保存时编译校验，非法正则拒绝保存）；`aliases`（JSON `aliases`）别名改写；`group/<gid>` 需 `group` / `group/<gid>` / `*` 授权。**匹配优先级**：别名先改写目标（改写后仍走授权匹配）→ 精确 `models` → 通配 `model_patterns` → 正则 `model_patterns`；大小写不敏感，同一层任意一条命中即放行，`models` 与 `model_patterns` 都空 = 不限。API / Tauri / TS wrapper 已曝光。
- **Key 多窗口预算与 UsedPct**：`BudgetWindowLimit { window, metric, amount, account }` 支持多窗口（day/week/month/total 等）与 `account` 限定窗口；`KeyPolicy.budget_windows` / 创建接口 `budgetWindows` 经 HTTP API、Tauri、TS wrapper 暴露；`KeyBudgetSnapshot` 输出 `dailyUsedPct` / `monthlyUsedPct` 与 `windows`；上游按 account 维度在选号前过滤耗尽窗口并返回 `429 key_budget_exceeded`。
- **供应商改名史 `was`**：`ProviderRecord.was: Vec<String>`（支持 incoming `previousId`/`oldId`），改名合并旧 id 并移动记录；旧 `{oldId}/model` 经 `gateway_sources::resolve` 回退解析到当前 id，日志 / 用量归因当前 id；启用与 Key 授权判定兼容旧 id（Key 只授权旧 id 仍生效）。
- **跨两跳协议转换**：3 入站 × 4 上游满矩阵，以 OpenAI chat 为中间表示组合翻译（`responses_bridge` + `protocol` + `core::upstream_relay`），含流式 / 非流式 / thinking / tools / usage。
- **按入站协议整形错误信封 + `context_length_exceeded` 归一**：`/v1/messages` 用 Anthropic `{type:"error",error:{...}}`；chat / responses 用 `{error:{message,type,code,param:null}}`；各家上下文超限文案/码统一映射为 `400 invalid_request_error` + `code:"context_length_exceeded"`，两种信封均按上述结构整形。
- **供应商多 Key 池**：`ProviderRecord.keys[]`（字符串或 `{apiKey, weight, enabled}`，权重 1–100、去空去重、保存校验）→ `ProviderRuntime.keys`；`sources/key_pool.rs` 加权轮转 + 失败冷却（`providerId|keyHash`），主 `apiKey` 兜底、全部冷却按最早解冻兜底；失败自动换下一把 Key。
- **账号级额度 / 续期感知选号**：`StoredAccount` / `AccountRuntime` 增 `quota_limit` / `quota_used` / `quota_reset_at` / `expires_at`（`update_quota` 校验并落盘）；选号跳过过期账号、额度耗尽仅兜底、续期已到按已用 0，健康账号按剩余额度比例降序再 sticky / LRU。
- **models.dev 全量目录 + 后台 KeepFresh**：目录缓存落 `models_dev_catalog.json`，读取优先缓存、刷新失败/离线回退并标 `stale:true`；`spawn_models_dev_keepfresh` 每小时刷新（server 与 Tauri 启动接线，失败仅 warn）。
- **时延分段 / TTFT 账本 + Observer**：`RequestObservation` / `LatencyBreakdown`（排队、首字节 TTFT、流式分段、吞吐）→ `latency_ledger.jsonl`；`RouteMetrics` 增 TTFT / 流式分段 p99 / avg；`Observer` trait + 内置 `LatencyLedgerObserver` 与进程内注册表，`RequestLog::record` 统一广播。
- **前端编辑入口**：管理面新增 `GatewayRoutingPolicyCard`（`groups` / `fallback_chains` / `upstream_proxy` / 来源与账号并发、RPM、排队等待），Key 行内编辑 `modelPatterns` / `aliases`，创建 Key 抽屉同步支持；非法 JSON / 别名格式前端拦截。
- **缓存失效增强**：`providers.json` 在读取模型目录前按「长度 + mtime 纳秒 + 内容 FNV1a」指纹比对，直接改文件也会失效 Provider 模型缓存。
- **配套横切能力**：Upstream 统一出站 client（代理链 + 可配超时）；Upstream / Provider 来源级 + 账号级并发 / RPM / FIFO 排队（超时 429 `source_rate_limited`）；平台并发统一 `try_acquire_scoped` + `GatePermit`；主备回落 gate 提升到外层一次；Provider 非流式透传上游 status 与响应头；模型目录真实来源标记与时间；Driver 日志 `attempts` / `selectionReason` / `traceId` 回填与 selection 去重；宿主保存 / 删除 / 测试事件主动失效模型缓存；External 可选账号响应头 `x-buddy-external-account`。

### 14.2 原登记后续项（2026-12-25 已全部落地）

- **供应商多 Key 池**：`keys[]` + 权重轮转 + 冷却（见 §14.1）；最初未引入 magpie 全量路由策略，2026-12-25 边界补齐中已新增可配 `routing` 与共享 `sources/routing.rs`（见 §14.3）。
- **上游账号级额度 / 续期感知选号**：已按额度剩余比例、续期与过期过滤选号；`pace` 节流曲线与可配策略 / 权重已在 §14.3 补齐。
- **models.dev 全量目录与后台 `KeepFresh`、时延分段 / TTFT 账本、Observer 插件**：目录与 KeepFresh、时延分段 / TTFT 账本、进程内 Observer 注册表与内置 `LatencyLedgerObserver` 已落地；字节级请求账本与外部动态加载 Observer 已在 §14.3 补齐。
- **管理面前端编辑入口**：`groups` / `fallback_chains` / `upstream_proxy` / 限流与 Key `modelPatterns` / `aliases` 编辑表单已落地（`GatewayRoutingPolicyCard`、`GatewayKeysSection`、`KeyNewDrawer`）。

> 原登记后续项已在 §14.3 全部处理；四家上游 adapter 因无公开固定 API Key base 保持 `planned`，证据与原因见 §14.3。

### 14.3 边界补齐（2026-12-25 第二轮）

本轮针对 §14.2 标注的剩余边界逐项处理，全部带定向单测；未做 git 提交、未扰动工作树中他人改动。

| 边界项 | 落点 | 行为 / 测试 |
|:--|:--|:--|
| 路由策略与 `pace` 节流 | `gateway/src/sources/routing.rs`（新增）、`sources/{key_pool,provider,upstream}.rs`、`unified/config.rs`、`core/modules/providers.rs`、`core/modules/upstream_accounts.rs`、server / Tauri `dedicated_port.rs` | 共享 `RoutingStrategy`（`order/rotate/usage/pace/weight/fast/cheap/drain/pace-drain/free/expiring/free-cheap/fit` 及别名）；供应商 `ProviderRecord.routing` 校验后接入 Key 池；上游 `upstream_routing` 按来源配置，账号 `weight`（`add` 可选 / `update_weight`）与 `pace_score`；未配置 / `smart` / 未知值回落旧默认，保持兼容。测试：`configurable_strategies_order_rotate_usage_fast_and_drain`、`pick_candidates_configurable_routing_strategies`、`pace_score_*`、providers `list_and_save_mask_secrets_and_reject_masked_writeback` 等 |
| 字节级请求账本 | `gateway/src/{observability,logging}.rs`、`unified/routes.rs`、`routes/{chat,messages,responses}.rs` | `RequestObservation` 增 `request_bytes/response_bytes/sse_events/stream_chunks`；`LatencyBreakdown` 增总量 / 均值；`byte_ledger.jsonl`（`append_byte_ledger` / `load_byte_ledger` / `byte_ledger_path`）；`LatencyLedgerObserver` 同时写时延与字节账本；`RequestMeta.to_value` 输出 camelCase `requestBytes/responseBytes/sseEvents/streamChunks`；统一入口非流式与流式成功 / 失败路径回填请求与响应统计。旧 WB/Trae/Qoder 中继在本轮仅补零值字段，已在 §14.4 补齐真实统计；SSE 近似计数已在 §14.4 改为跨 chunk 行缓冲精确计数 |
| Observer 外部动态加载 | `gateway/src/observability.rs` | `store_dir/observers.json` 数组（`name/command/args/timeoutMs/enabled`，默认 500ms、下限 50ms）；`ExternalObserver` 每条事件一行 JSON 写子进程 stdin，stdout/stderr 置空，退出码忽略；`try_wait` 轮询超时后 kill；启动 / 写入 / 超时失败仅 warn + 累计 `failed`，不 panic、同步有界等待不阻塞主链路；`observer_registry()` 首次初始化自动加载，`reload_external_observers()` 同名替换且保留内置 `latency-ledger` 与进程内 Observer，配置缺失 / 坏 JSON 静默降级。本轮未做异步队列与 UI 写配置，均已在 §14.4 收口 |
| 四家上游 adapter | `core/modules/upstream_providers.rs`、`core/modules/gateway_sources.rs`、`gateway/src/external.rs`、`unified/routes.rs`、`server/src/api/upstream_accounts.rs`、`src-tauri/src/commands/upstream_accounts.rs`、`src/v4/features/accounts/UpstreamApi2Status.tsx` | `adapter_for` 显式登记 `codebuddy/grokbuild/agy/omp`（`Authorization` + `Bearer`）；第五轮按 magpie 实际接法逐家核验后仍无可行**上游**路径，四家维持 `api2: false / api2_status: planned / upstream_base: None`（证据与替代见下）；`planned_evidence` 改为精确到 magpie 文件:行 / 插件 / 风险提示，新增 `alternative_for`，`upstream_gateway_status`（HTTP/Tauri）返回 `plannedEvidence / alternative`，账号页 planned 徽标直接展示证据与「替代：…」。`upstream_ready` 仍按原条件过滤，翻 ready 后自动入册。外部平台目录 `models_catalog` 接入 `unified/routes.rs` External 分支（见 §6.2 / §8），新增解析、去重、缓存、无账号降级、豆包静态表 5 个单测 |
| 供应商密钥收紧 | `core/modules/providers.rs`、`core/modules/agent_bindings.rs`、server / Tauri `dedicated_port.rs` | `mask_secret` + `masked_record_value`；`providers::list` / `save` 响应脱敏；`list_with_secrets` 仅进程内给 Agent 绑定与独立端口使用；`upsert_record` / `parse_provider_keys` / `parse_slots` 拒绝掩码回写（`provider_key_masked`），空 / 缺省保留旧值；`routing` 归一与 `provider_routing_invalid` 校验；测试 `list_and_save_mask_secrets_and_reject_masked_writeback` |
| 前端配置入口 | `src/v4/features/gateway/GatewayRoutingPolicyCard.tsx`、`src/v4/features/accounts/login/UpstreamManualLogin.tsx`、`src/lib/api/upstream-accounts.ts` | 路由卡新增 `upstream_routing` JSON 编辑（策略白名单校验）；上游手动添加表单新增可选权重（1–100）并随 add 提交。Provider 表单 `routing` 控件与账号页独立改权入口在 §14.4 补齐 |

**四家 adapter 未翻 `ready` 的证据与原因（第五轮按 magpie 实际接法逐家核验；不再停留在「无公开固定 base」，而是落到 magpie 的真实集成方向 / 私有协议 / 合规红线，并给出可执行替代）**：

- **codebuddy**：magpie `internal/agent/codebuddy.go:6-52` 只把 CodeBuddy CLI / IDE 当**客户端**：向 `~/.codebuddy/models.json`（或 `$CODEBUDDY_CONFIG_DIR/models.json`）写入 `url` + `apiKey` 指向网关（`codebuddy.go:6-15,47-55`），并不代理 CodeBuddy 自有订阅；自有模型走 WorkBuddy 平台中继（`internal/provider/workbuddy.go`：`https://copilot.tencent.com` / `https://www.workbuddy.ai`，UA 校验 + 自定义账号头），已由本仓 `workbuddy` 来源覆盖。无独立上游 adapter 可落。**替代**：CodeBuddy 自有模型用 `workbuddy` 上游；CodeBuddy 侧把 `models.json` 的 `url` 指向本网关 `/v1/chat/completions`（magpie 实际接法）。
- **grokbuild**：magpie `internal/provider/grok.go:3-15`、`internal/gateway/grok_namespace.go:1-7` 标明内置订阅已退役，登录、模型、请求签名与用量归外部插件 `@magpie-community/opencode-grok-auth`（本机参考源码不含该插件实现）；遗留代码只读 `~/.grok/auth.json`（`key/email/expires_at/oidc_issuer`，`grok.go:131-151`）、做 `grokBody` 请求体塑形（`grok.go:167-183`），不执行转发。后端 `https://cli-chat-proxy.grok.com` 为 OpenAI Responses 协议 + 私有 CLI 签名，属私有协议 + 外部插件边界。**替代**：Grok CLI `~/.grok/config.toml` 的 `[model."<id>"]` 原生支持 `base_url` + `api_key` + `api_backend = "chat_completions"`（`internal/agent/grok.go:45-68,229-243`），可把 Grok Build 当客户端指到本网关。
- **agy**：magpie `internal/provider/google.go:84-112` 为 Antigravity OAuth 客户端（`cloud-platform/cclog/experimentsandconfigs` scopes、`/oauth-callback` 回调）+ `:525` 私有 `/v1internal:<method>` RPC（生产 `cloudcode-pa.googleapis.com` / 加载 `daily-cloudcode-pa.googleapis.com`）+ `:1650-1730` 信封（`project` / `userAgent=antigravity` / `requestType=agent` / `requestId` / `sessionId`）；`:108-112` 的 `AntigravityRisk` 明示 Google 会封禁在第三方 Agent 中使用 Antigravity 的账号，且触本仓合规红线 G14（社区插件模拟客户端封号下架先例，见 `NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md` §2.4）。**替代**：改用公开 `gemini` 来源 + 用户自己的 Gemini API Key，或运行官方 agy CLI 作客户端。
- **omp**：magpie `internal/agent/omp.go:6-10` 与 `internal/agent/omp_test.go:30-52` 显示 magpie 只把 omp（Pi 的 fork）当**客户端**：向 `~/.omp/agent/models.yml` 注入 keyless 的 `magpie` provider（`auth: none`，`baseUrl` 指本机回环网关）；omp 自身没有订阅凭据或固定中继，模型供应商由用户 `models.yml` 的 `baseUrl` / `api` / `apiKey` / `models` 自配（如 `openai-completions` / `openai-models-list`）。**替代**：把 omp `models.yml` 里的 OpenAI 兼容端点登记到本应用「供应商」页，或让 omp 的 `models.yml` 指向本网关（magpie 实际接法）。

**已知取舍（第二轮状态，已由 §14.4 收口）**：

- 外部 Observer 已改为有界异步队列 + 独立 worker 线程，并新增 `observers.json` 前端编辑与 reload（§14.4）；
- SSE 事件计数已改为跨 chunk 行缓冲精确解析，响应字节数与分块数保持精确（§14.4）；
- 旧版 WB / Trae / Qoder 中继已补齐请求 / 响应字节、SSE 事件、分块统计（§14.4）；
- Provider 表单已加 `routing` 策略控件，上游账号管理面已加独立改权入口（§14.4）；仍存的细节取舍见 §14.4 末尾。

### 14.4 剩余边界收口（2026-12-25 第三轮）

| 项 | 落点 | 行为 / 测试 |
|:--|:--|:--|
| Observer 异步队列 + `observers.json` UI | `gateway/src/observability.rs`、`server/src/api/observers.rs`、`src-tauri/src/commands/observers.rs`、`src/lib/api/external-observers.ts`、`src/v4/features/gateway/ExternalObserversCard.tsx`、`args-tokenizer.ts`、`GatewayOverviewSection.tsx` | 外部 Observer 走**跨 Observer 共享的有界线程池**（固定 worker 数 = 可用并行度 clamp 2..=4，共享一条容量 256 的有界队列）：`on_observation` 只做非阻塞 `try_send`，队列满丢弃最新事件并累计 `dropped`，worker 已停止累计 `failed`；worker 内 `dispatch_external_observation` 启动子进程并写一行 JSON 到 stdin，`timeout_ms`（默认 500、下限 50）届满**整进程树终止**（Unix 独立进程组 `killpg(SIGKILL)`，Windows `taskkill /T /F /PID`，失败兜底 `child.kill`）；启动 / 写 stdin / 超时 / 等待异常在有界次数内（`MAX_ATTEMPTS=3`，指数退避 20ms×2^(n-1)）回到同一队列重试，超限 / 重试队列满 / panic 累计 `failed` / `dropped`（另有 `retried` 诊断计数），`catch_unwind` 隔离 panic，不阻塞主链路。新增 `list_external_observer_configs` / `normalize_external_observer_configs` / `save_external_observer_configs`（写 `store_dir/observers.json` 并立即 reload，校验名称唯一、禁 `latency-ledger`、命令非空、超时下限、disabled 保留）。HTTP `GET/POST /api/external-observers` 与 Tauri `get_external_observers / save_external_observers` 同契约；网关概览「外部 Observer」卡片支持 name / command / args / timeoutMs / enabled 增删改，参数分词优先 JSON 字符串数组、否则 shell-like 引号 / 反斜杠解析（引号内保留空格），回填对含空白 / 特殊字符的参数加引号保证 round-trip。测试：`external_observer_degrades_on_missing_command_without_panic`、`external_observer_retries_before_marking_failed`、`external_observer_shared_pool_drops_when_full_and_never_blocks`、`kill_tree_taskkill_args_target_child_tree`、`observer_configs_list_save_and_validate`、`ExternalObserversCard.test.tsx`（含 `args-tokenizer` 分词 / round-trip / 非法输入用例） |
| SSE 事件精确计数 | `gateway/src/logging.rs`、`unified/routes.rs`、`routes/relay.rs` | `SseEventCounter` 按 **SSE 事件边界**计数（§14.5 升级）：空行分隔完整事件、多行 `data:` 合并为 1 事件、仅 `data` 存在才计数、`: comment`（心跳）忽略、LF/CRLF 跨 chunk 行缓冲、流结束 `finish()` flush 尾事件且幂等。`SharedStreamStats` 原子累计响应字节 / chunk 数 + `Mutex<SseEventCounter>`；统一入口与 WB Ready tap 共用。测试 `sse_counter_counts_line_start_data_only_across_chunks`（已扩为多行/空行/注释/CRLF/尾 flush/幂等）、`shared_stream_stats_snapshot_keeps_accumulated_values_on_partial_stream` |
| 旧 WB / Trae / Qoder 字节统计 | `gateway/src/routes/{chat,messages,relay,responses}.rs`、`logging.rs`、`trae/{mod,routes}.rs`、`qoder/{mod,routes}.rs`、`model_probe.rs` | WB：16 处 `RequestMeta` 回填 `requestBytes`（重写后请求体）/ `responseBytes` / `sseEvents` / `streamChunks`；流式经 `counted_stream` + `StreamingLogSink::with_stats`；`Ok(RelayOutcome::Ready)` 三入口（chat/messages/responses）改经 `attach_ready_log` 在响应体流上透明 tap，结束/丢弃时回填外层的响应字节/事件/分块（§14.5）；非流式与 200 信封错误填响应体字节。Trae：`record_request` JSON 增 4 个 camelCase 键；`requestBytes` = converted 体字节，流式 `counted_stream`，非流式完成体字节；失败路径（含轮换耗尽/传输失败）带实际已发 body 字节（§14.5）。Qoder：`record_request` 同四键；`requestBytes` = encoded 体字节；失败路径带实际已发 body 字节；非流式 `responseBytes` 按实际出口体（Anthropic 包装体 / OpenAI 完成体）序列化长度（§14.5）。测试：Trae `record_request_emits_byte_stats_fields` + `outbound_transport_failure_records_serialized_body_bytes`、Qoder `record_request_emits_byte_stats_fields` + `nonstream_response_bytes_follow_the_real_exported_body`、`routes::attach_ready_log_*`、`logging::sse_*` |
| Provider 表单 `routing` + 上游改权入口 | `src/v4/features/providers/{providers-form.ts,ProviderFormDrawer.tsx}`、`src/v4/features/accounts/{UpstreamWeightEditor.tsx,UpstreamWeightBatchBar.tsx,upstream-weight-batch.ts}`、`src/v4/features/gateway/GatewayRoutingPolicyCard.tsx`、`src/v4/pages/AccountsPage.tsx`、`src/v4/useAccountsData.ts`、`src/lib/api/upstream-accounts.ts`、`server/src/api/upstream_accounts.rs`、`src-tauri/src/commands/upstream_accounts.rs`、`gateway/src/sources/routing.rs`、`gateway/src/unified/{config,state}.rs`、`core/src/modules/providers.rs` | Provider 表单 `routing` 支持 13 内置策略 + “自定义策略名…”输入（`[a-z0-9][a-z0-9-]{0,31}`，拒绝内置/保留名）；自定义名→内置基础策略映射持久化在统一网关配置 `custom_routings`（加载/保存同步 `CUSTOM_REGISTRY`，`RoutingStrategy::parse` 先内置后注册表，未注册仍回落默认，旧配置零破坏）；网关路由卡 `GatewayRoutingPolicyCard` 增加 `custom_routings` JSON 编辑（自定义名→内置基础策略，校验名校验/禁内置保留名/基础策略必须内置），保存随统一配置落盘并同步注册表；`GatewayRoutingPolicyCard` 的 `upstream_routing` 放宽为合法策略名。上游账号行（表格/卡片）保留 `UpstreamWeightEditor`（1–100 / 留空清除），新增页面级多选 `weightSelected` + `UpstreamWeightBatchBar`（全选当前可见/清空选择/批量设置/批量清除，readonly 禁用，非法权重拦截，逐项复用 `updateUpstreamAccountWeight` 并汇总成功失败），测试 `providers-form-routing.test.ts`、`UpstreamWeightEditor.test.tsx`、`UpstreamWeightBatchBar.test.tsx`、`GatewayRoutingPolicyCard.test.tsx` |
| 管理面契约 | `server/src/api/{mod,observers,upstream_accounts}.rs`、`src-tauri/src/{lib,commands/mod,commands/observers,commands/upstream_accounts}.rs`、`src/lib/api/{client,external-observers,upstream-accounts}.ts` | 新增 routes / invoke 登记与 `check:api` 计数同步；全量门禁结果见 gap-review §6 |

**字节统计口径定论（§14.4 收口；R6-5 复核，2026-12-25）**：

- **WB 跨作用域 `RelayOutcome::Ready` 外层日志**（`gateway/src/routes/relay.rs::attach_ready_log` / `ReadyLogGuard`）：`responseBytes / sseEvents / streamChunks` 统计**已交给响应 body 流产出（yield）的部分**——每个 chunk 在交出一刻计入；body 耗尽或被提前 Drop（客户端断开）时由 `ReadyLogGuard` 幂等回填，只写一条。部分消费后 Drop 只回填已 poll 到的帧、未拉取帧不计；未 poll 任何帧则三项 body 统计记 0、仍落一条日志。handler 层拿不到内核 socket 写成功 / 对端收齐回执，因此本口径只统计 body yield；**R7 曾评估连接层不可做 per-response 归因（见 §14.7），R8 已推翻该结论并落地连接层 socket 写成功字节统计**（`socketWriteBytes` / `socketWriteScope`：HTTP/1 按响应归因、HTTP/2 连接级，见 §14.8），与本段的 body yield 字段并存、互不替代。
- **Trae / Qoder `requestBytes`**：仅对**真正发起出站尝试**的路径记序列化后请求体长度（Trae `converted.len()`、Qoder `encoded.len()`）；风控准入、限额、在途闸门、会话缓存取号前等**出站前**失败保持 `requestBytes=0`。传输失败（连接被拒 / 不可达）与 HTTP 非成功响应属已出站，记录序列化 body 字节；上游拒绝的 4xx（已到达上游）同样记已发字节。
- **证据**：Trae `trae/routes.rs:1814`（风控准入 0）、`2018–2021`（长度随 Ok/Err 回传）、`1098/1344`（初值 0）、`1138/1379/1394`（失败 / 成功回填）、`1301/1481`（耗尽落账）；Qoder `qoder/routes.rs:847`（初值 0）、`985/1060`（传输 / HTTP 回填）、`1163`（上游 4xx 记已发）、`1273`（耗尽落账）。测试：`trae::outbound_transport_failure_records_serialized_body_bytes`、`qoder::record_request_emits_byte_stats_fields`、`qoder::nonstream_response_bytes_follow_the_real_exported_body`、`qoder_handler_persisted_account_upstream_failure_records_request_bytes`、`qoder_handler_no_persisted_account_records_zero_request_bytes`、`routes::attach_ready_log_records_real_body_stats_and_preserves_bytes`、`routes::attach_ready_log_partial_drop_counts_only_yielded_frames`、`routes::attach_ready_log_drop_without_poll_records_zero_and_one_entry`。

**仍存细节取舍（§14.4 原文，后续状态见 §14.6 / §14.7）**：

- 外部 Observer 计数（`sent / failed / dropped / retried`）仅内部诊断用，未进 JSON / API 契约（**R7 已收口**：已纳入 `GET/POST /api/external-observers`、Tauri 命令、前端类型与卡片统计摘要，见 §14.7）；池参数现已开放配置（见 §14.6），默认值保持本节所述（并行度 clamp 2..=4、队列 256、重试 3 次、退避基数 20ms）；重试仍在同一有界队列内，队满部分计入 `dropped`。
- WB `Ready` 外层日志口径与 Trae / Qoder 失败 `requestBytes` 定论见上；模板 `stream: true` 沿用既有行为；Qoder 非流式上游失败无正文时 `responseBytes=0`。
- 自定义 routing 已补齐独立注册 / 列表 / 删除 API 与未注册引用保存校验；上游权重批量已改为后端原子批量接口（见 §14.6）。映射仍持久化在 `gateway_unified.json` 的 `custom_routings`，网关路由卡展示已注册列表并保留 JSON 编辑。
- 四家上游 adapter 在 R7 仍为 `planned`（`planned_evidence` / `alternative` 经 `upstream_gateway_status` 下发并在账号页展示）；**R8 已把 `codebuddy` / `grokbuild` / `omp` 推进为 `config`（本地配置发现 + 显式 override，无需伪装 ready），`agy` 保持 `planned` 合规阻断**（见 §14.8）。仍不实现「后台自动读取本机 CLI 登录态扩池」（凭据 / 合规红线）；第六轮新增用户显式 opt-in 的本机 CLI 配置文件只读导入（`codebuddy` / `grokbuild` / `omp`，`agy` 保持合规阻断），R7 已收紧为 `grokbuild` 仅导入自带 `api_key`、`omp` 未知 `api` 显式 skipped，**R8 新增「显式开启后后台自动同步」（默认关闭、仅读配置文件、不读登录态）**（见 §14.8）。

### 14.5 第五轮边界收口（2026-12-25）

| 项 | 落点 | 行为 / 验证 |
|:--|:--|:--|
| 外部 Observer 共享线程池 + 有界重试 + 整进程树 kill + 带空格参数 | `gateway/src/observability.rs`、`gateway/Cargo.toml`（`cfg(unix)` `libc`）、`src/v4/features/gateway/{args-tokenizer.ts,ExternalObserversCard.tsx}` | 单例 `OBSERVER_POOL` 固定 worker 数（并行度 clamp 2..=4）共享 256 有界队列；`on_observation` 仅 `try_send`，队满丢最新计 `dropped`；`MAX_ATTEMPTS=3`、20ms×2^(n-1) 退避、重试回同一队列；超时/写 stdin 失败走 `kill_process_tree`（Unix `process_group(0)` + `killpg(SIGKILL)`，Windows `taskkill /T /F /PID` + `child.kill` 兜底）；`parseArgsText` 支持 JSON 字符串数组或 shell-like 引号/反斜杠，`argsToText` round-trip；测试 `external_observer_retries_before_marking_failed`、`external_observer_shared_pool_drops_when_full_and_never_blocks`、`kill_tree_taskkill_args_target_child_tree`、`ExternalObserversCard.test.tsx` 14 例 |
| `sseEvents` 事件边界计数 | `gateway/src/logging.rs` | 空行结束事件（LF/CRLF，跨 chunk 行缓冲），多行 `data:` 合并 1 事件，仅含 `data` 才计数，`: comment` / heartbeat 忽略，字段前导单空格按规范剥离；`finish()` flush 尾部残行 / 未闭合事件且幂等；响应字节与 chunk 数逻辑不变。测试覆盖多行 data、空行边界、注释/心跳、仅 event 无 data、CRLF 跨 chunk、尾事件 flush、finish 幂等 |
| 字节统计补齐 | `gateway/src/routes/{relay,chat,messages,responses}.rs`、`trae/routes.rs`、`qoder/routes.rs` | WB `RelayOutcome::Ready` 三入口改用 `attach_ready_log`：body 透明 tap 累计字节/事件/chunk，耗尽或 Drop 时 `ReadyLogGuard` 幂等回填外层 `RequestMeta`（模板 `requestBytes` 保留）；Trae `AttemptResult::Failed` / `chat_once_for_account_with_function` 带 `request_body_len`，轮换耗尽/传输/HTTP 失败日志记已发字节（风控等出站前为 0）；Qoder 轮换循环记 `last_request_body_len`，耗尽失败记已发字节；非流式 `responseBytes` 按实际出口体（Anthropic `message_from_response` / OpenAI 完成体）序列化长度。测试 `attach_ready_log_records_real_body_stats_and_preserves_bytes`、`outbound_transport_failure_records_serialized_body_bytes`、`nonstream_response_bytes_follow_the_real_exported_body` |
| 自定义 routing 策略名 + 权重批量编辑 | `gateway/src/sources/routing.rs`、`unified/{config,state}.rs`、`core/src/modules/providers.rs`、`src/v4/features/providers/{providers-form.ts,ProviderFormDrawer.tsx}`、`GatewayRoutingPolicyCard.tsx`、`src/v4/features/accounts/{UpstreamWeightBatchBar.tsx,upstream-weight-batch.ts}`、`AccountsPage.tsx` | `validate_custom_name`（`[a-z0-9][a-z0-9-]{0,31}`，禁内置/保留名 `smart/default/none/custom/auto/off/disable`）、`register_custom_strategy(name, base)` / `sync_custom_strategies` / `resolve_custom_base` / `clear_custom_registry`；`custom_routings: BTreeMap` 持久化并随加载/保存同步，`RoutingStrategy::parse` 未知名仍回落默认；core providers 校验同正则，旧保留名（`smart/default/none/...`）保存时归一为默认（`None`）不拒绝，自定义注册仍禁保留名；Provider 表单加自定义名输入（旧保留名回填默认项）；`GatewayRoutingPolicyCard` 新增 `custom_routings` JSON 编辑（校验名校验 / 禁保留名 / 基础策略必须内置）；账号页多选 + 批量设置/清除（逐项调用 `updateUpstreamAccountWeight`，汇总失败）。测试 routing 单测 4 例 + core providers + `providers-form-routing.test.ts` + `UpstreamWeightBatchBar.test.tsx` + `GatewayRoutingPolicyCard.test.tsx` |
| 四家上游 adapter 实际接法核验 | `core/src/modules/upstream_providers.rs`、`server/src/api/upstream_accounts.rs`、`src-tauri/src/commands/upstream_accounts.rs`、`src/lib/api/upstream-accounts.ts`、`src/v4/features/accounts/UpstreamApi2Status.tsx`、`useAccountsData.ts` | 逐家按 magpie 源码核验：codebuddy/omp 仅客户端接入、grokbuild 私有签名在外部插件、agy 私有 `/v1internal:` RPC + 封号风险（合规 G14）；四家仍 planned，新增精确 `planned_evidence` + `alternative_for`，`upstream_gateway_status` 返回 `plannedEvidence / alternative`，前端 planned 徽标直接展示证据与「替代：…」。测试 `planned_evidence_covers_only_planned_clients`、`planned_evidence_cites_exact_magpie_mechanism`、`UpstreamApi2Status.test.tsx` |
| 文档与门禁 | `docs/specs/GATEWAY-ALL-SOURCES.md`、`docs/history/gateway-all-sources-gap-review-2026-12-25.md`、`docs/README.md` | 第五轮全量门禁见 gap-review §6：core 2889 passed / 10 ignored；gateway 1345 passed / 2 ignored；server 118 passed；Tauri 137 passed；clippy 四 crate `--all-targets` 0 warning；`tsc --noEmit` exit 0；vitest 233 files / 2235 passed / 2 skipped；`check:api` 通过（routes=479/call=479/server=451/invoke=498/demoCase=205，export-contract 37）；`check:scope` 0 failed；`vite build` 成功 |

**第五轮仍未做的事（明确边界；第六轮进展见 §14.6）**：

- 未实现**后台自动**读取 `~/.codebuddy` / `~/.grok/auth.json` / `~/.omp` / 系统钥匙串登录态作为上游账号自动扩池（凭据红线 + 合规 G14）；第六轮新增的是**用户显式 opt-in 的本机 CLI 配置文件只读导入为普通 Provider**（`codebuddy` / `grokbuild` / `omp`），`agy` 保持合规阻断，仍不自动扫描登录态。
- 自定义 routing 独立注册 API 与后端原子批量权重接口已在 §14.6 补齐。
- 外部 Observer 池大小 / 队列容量 / 重试次数 / 退避基数已在 §14.6 开放配置；Unix 分支仍未在 Windows 主机实际编译 / 运行（本机无 linux target，仅静态核验并保留 `#[cfg(unix)]` 隔离）；运行期计数仍为内部诊断。

### 14.6 第六轮边界收口（2026-12-25）

本轮针对第五轮剩余边界与「仍存问题」5 条逐项收口；全部补定向单测，未做 git 提交、未扰动工作树中其他并行会话改动。

| 项 | 落点 | 行为 / 验证 |
|:--|:--|:--|
| 外部 Observer 池参数配置化 + Unix killpg 核验 | `gateway/src/observability.rs`、`server/src/api/observers.rs`、`src-tauri/src/commands/observers.rs`、`src/lib/api/external-observers.ts`、`src/v4/features/gateway/ExternalObserversCard.tsx`、`__tests__/ExternalObserversCard.test.tsx` | `observers.json` 新形状 `{ observers: [...], pool: { workers?, queueCapacity?, maxAttempts?, backoffBaseMs? } }`，读取兼容旧裸数组；缺省默认 = 第五轮现值（workers 自动 = 并行度 clamp 2..=4，queueCapacity=256，maxAttempts=3，backoffBaseMs=20）；上下限：workers 1..=16、queueCapacity 1..=4096、maxAttempts 1..=10、backoffBaseMs 0..=5000，越界保存拒绝（HTTP 400 / Tauri Err，不落盘）。GET `{ observers, pool }`，POST `{ observers, pool? }` → `{ observers, pool, active }`；Tauri `get_external_observers` / `save_external_observers(observers, pool?)` 同契约；保存 / reload 后 workers / queueCapacity 变化重建共享池（新 channel + 新 worker，旧池排空后退出，不阻塞主链路），maxAttempts / backoffBaseMs 对新投递生效。前端卡片新增 4 个池参数输入（回填 / 校验 / 提交）。测试含旧裸数组兼容、对象 roundtrip、越界矩阵拒绝、`apply_pool_config` 生效恢复、卡片 17 例。**Unix killpg**：本机仅装 `x86_64-pc-windows-msvc`，未安装 linux target（未联网装 target），`#[cfg(unix)]` 的 `process_group(0)` + `killpg(SIGKILL)` 未在本机实际编译 / 运行；已静态核验类型与 `libc 0.2` 依赖自洽，并补 `killpg` 返回非 0 时兜底 `child.kill()` + `wait()`；需在 Linux CI 或带 `x86_64-unknown-linux-gnu` 的机器上补 `cargo check --target` 与进程树实测 |
| 自定义 routing 独立 API + 未注册校验 | `core/src/modules/routing_registry.rs`（新）、`modules/mod.rs`、`modules/providers.rs`、`gateway/src/sources/routing.rs`、`unified/{config,state}.rs`、`server/src/api/{routing.rs,mod.rs}`、`src-tauri/src/{commands/routing.rs,commands/mod.rs,lib.rs}`、`src/lib/api/{routing-strategies.ts,client.ts,client/types.ts}`、`src/v4/features/gateway/GatewayRoutingPolicyCard.tsx` 及测试 | 共享注册表下沉 core（13 个内置规范策略 + 别名 + 保留名；gateway 原公开函数签名委托保留）。HTTP：`GET /api/routing/strategies` → `{ builtin, reserved, custom:[{name,base}] }`；`POST /api/routing/strategies` body `{name,base}`（base 必须内置，别名归一，不允许链式自定义）→ 落盘 + `set_config` 同步；`DELETE /api/routing/strategies/:name`（不存在 / 内置 / 保留 → `routing_strategy_not_found`；仍被 `upstream_routing` 引用 → `routing_strategy_in_use`）。Tauri `list_routing_strategies` / `register_routing_strategy(name, base)` / `delete_routing_strategy(name)` 同语义；TS wrapper `listRoutingStrategies` / `registerRoutingStrategy` / `deleteRoutingStrategy`。`UnifiedGatewayConfig::validate()` 校验 `upstream_routing`：空 / 内置 / 别名 / 保留名照旧放行；自定义名必须在 `custom_routings` 中，否则 `[routing_strategy_unregistered]`（Provider 保存同样校验，`providers.rs` 对合法格式但未注册名报同一错误码；保留名仍归一为 None 兼容旧记录）。`GatewayRoutingPolicyCard` 加载时展示已注册自定义策略列表并保留 JSON 编辑 / 保存报错回显。测试：`routing_registry` 3 例、providers 91 例、gateway `unified::` 104 例、`sources::routing` 7 例、`GatewayRoutingPolicyCard.test.tsx` 5 例；`check:api` 包含三条新路由 / Tauri / TS wrapper |
| 上游权重原子批量接口 | `core/src/modules/upstream_accounts.rs`、`server/src/api/{upstream_accounts.rs,mod.rs}`、`src-tauri/src/{commands/upstream_accounts.rs,lib.rs}`、`src/lib/api/{upstream-accounts.ts,client.ts}`、`src/v4/pages/AccountsPage.tsx`、`src/v4/features/accounts/{UpstreamWeightBatchBar.tsx,upstream-weight-batch.ts}`、`__tests__/AccountsPage.batch-weight.test.tsx` | `POST /api/upstream/accounts/update-weights`，body `{ updates: [{ id, weight }] }`（weight 为 null / 缺省 = 清除）；成功 `{ ok:true, updated:[{id,weight}] }`（按输入顺序）；Tauri `upstream_accounts_update_weights(updates)` 同契约；错误码：`upstream_weights_invalid`（weight 越界）、`upstream_account_not_found`、`upstream_weights_duplicate`（同批重复 id）。core `update_weights_batch` 一次 `lock_store()` + 一次 `load_store()`，先全量校验（查重 → 越界 → 定位账号），任一失败不改任何条目、不写盘；全部通过统一改同一 `updated_at`、`save_store` 仅一次、成功后仅一次 `invalidate_upstream_accounts()`；空 updates 为 no-op 返回 `updated: []`。前端 `applyBatchWeight` 改为一次调用 `updateUpstreamAccountWeights(updates)`，失败 toast 一次、保留原权重与选择。测试：core `upstream_accounts` 12 例（含 5 个新批量例）、前端 `AccountsPage.batch-weight.test.tsx` 3 例（一次调用含全部选中 / null 清除 / 失败不部分改值） |
| 本机 CLI 配置 opt-in 导入（合规红线内） | `core/src/modules/local_cli_import.rs`（新）、`modules/mod.rs`、`server/src/api/{local_import.rs,mod.rs}`、`src-tauri/src/{commands/local_import.rs,commands/mod.rs,lib.rs}`、`src/lib/api/{local-import.ts,api.ts,client.ts}`、`src/v4/features/providers/{LocalCliImportPanel.tsx,ProvidersTab.tsx,providers-v13.css}`、`__tests__/LocalCliImportPanel.test.tsx` | 仅用户显式点击「预览本机 CLI 配置」/「导入所选」时调用，启动不扫描、不后台自动扩池；只读 CLI 配置文件、绝不修改；响应 / 错误 / 日志只回掩码 key（复用 `providers::mask_secret`，错误再 redact 兜底）；凭据写入既有 `providers.json` 台账（与手动添加同等待遇）。覆盖 3 源：`codebuddy`（`$CODEBUDDY_CONFIG_DIR/models.json` 或 `~/.codebuddy/models.json`，`models[]` 的 `id/name/url/apiKey`，剥 `/chat/completions` → `openai-chat`）；`omp`（`PI_CONFIG_DIR`/profile/绝对 `PI_CODING_AGENT_DIR` 或 `~/.omp`，`models.yml` 的 `providers.<name>`，`baseUrl/api/auth/apiKey/models`，`auth:none` 回环 keyless 跳过，`openai-completions/openai-responses/anthropic-messages/messages/google-generative-ai` 映射）；`grokbuild`（`GROK_HOME` 或 `~/.grok`，`config.toml` 的 `[model."<id>"]` 的 `base_url/api_key/api_backend`，缺 api_key 时回落到 `auth.json` 按 key 排序首个非空 key，`chat_completions/responses/messages` 映射）。失败降级：文件缺失 `not_found`、坏文件 `parse_error`、空候选 `empty`、缺 baseUrl/key 条目跳过并写 skipped；单源失败不影响其他源。候选 id 稳定 `local-<source>-<FNV1a64 前12位>`，重复导入更新同一 provider。HTTP `GET /api/providers/local-cli/preview`、`POST /api/providers/local-cli/import` body `{source, candidateIds?}`；Tauri `preview_local_cli_providers` / `import_local_cli_providers(source, candidateIds?)`；UI 面板在 `ProvidersTab`，候选 checkbox 默认不选，按源导入、导入后刷新列表。**`agy` 保持阻断**：不读取任何本机登录态 / 凭据，预览 `status:"blocked"` + 规则出处（`NEXT-DIRECTIONS-2026-12.md:226,292`、`NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md:29,36`）+ 替代（本机官方 agy CLI 驱动，既有 `agy-cli` adapter 路径，不模拟桌面客户端）；导入直接返回 `[local_cli_source_blocked]`。测试：`local_cli_import` 8 例（三格式成功 + 脱敏 / 缺文件 / 损坏文件 / 明文不泄漏 / agy blocked 不读文件 / 选中过滤 + 幂等 / env 覆盖）、面板 5 例 |
| 字节口径收口（WB Ready / Trae / Qoder） | `gateway/src/routes/relay.rs`（口径注释 + 2 测试）；Trae / Qoder 复核代码不改 | 定论见 §14.4「字节统计口径定论」：WB `Ready` 外层统计 = body 流已 yield 字节，部分消费 Drop 只计已 poll 帧、未 poll 记 0 且仍落一条日志；不承诺 socket 写成功。Trae / Qoder 出站前失败 `requestBytes=0`、已出站失败记序列化 body 长度。新增 `attach_ready_log_partial_drop_counts_only_yielded_frames`、`attach_ready_log_drop_without_poll_records_zero_and_one_entry` 两测；Trae/Qoder 核验无漏洞（证据见 §14.4） |
| 管理面契约 / 文档 / 门禁 | `server/src/api/mod.rs`、`src-tauri/src/lib.rs`、`src/lib/api/client.ts`、`docs/specs/GATEWAY-ALL-SOURCES.md`、`docs/history/gateway-all-sources-gap-review-2026-12-25.md`、`docs/README.md` | 新路由 / invoke 登记：routing 3、权重批量 1、本机 CLI 导入 2；`check:api` 通过（routes=485 / call=485 / server=456 / invoke=504 / demoCase=205，export-contract 37 passed）。全量门禁数字见 gap-review §6 |

**第六轮仍存问题 / 明确边界（均已在 §14.7 收口）**：

- **Unix killpg 仍未在本机实际执行**：Windows 主机无 linux target；条件编译与 `libc` 依赖、`killpg` 签名已静态核验，并补 `child.kill()` 兜底；需 Linux CI / 带 linux target 环境补 `cargo check --target` 与进程树实测。
- 本机 CLI 导入是**显式 opt-in 配置文件导入**，仍**不是**后台自动读取登录态扩池；`grokbuild` 模型缺自带 `api_key` 时会回落导入 `auth.json` 共享 key 到多个模型条目（后续若需收紧可仅导入自带 key 条目）；`omp` 未知 `api` 回落 `openai-chat`；`agy` 继续阻断（G14）。
- 四家上游 adapter 仍保持 `api2:false / api2_status:"planned"`，未翻 ready。
- Ready 口径固有限制：handler 拿不到 socket 写成功回执；如需「对端已收齐」口径要在 HTTP 栈 / 连接层打点。
- Qoder 出站前失败「未发送为 0」由代码绑定 + `record_request` 序列化测试覆盖，未补 handler 级落盘账号 e2e（仓库现有 Qoder 测试不做出站 e2e）。

### 14.7 第七轮剩余边界收口（2026-12-25）

本轮针对第六轮列出的 4 项剩余问题逐项收口，全部补齐代码 / 测试 / 文档并重跑全量门禁；未做 git 提交、未扰动工作树中其他并行会话改动。

| 项 | 落点 | 行为 / 验证 |
|:--|:--|:--|
| Unix `killpg` 编译验证 + Linux 进程树实测 + CI | `.github/workflows/rust-unix-tests.yml`、`gateway/src/observability.rs` | 本机 `rustup`（`C:\Users\Jackey\.cargo\bin\rustup.exe`，`RUSTUP_HOME=C:\Users\Jackey\.workbuddy-ai\binaries\rust\rustup`）已含 `x86_64-unknown-linux-gnu` target；执行 `cargo check -p buddy-switch-gateway --all-targets --target x86_64-unknown-linux-gnu` 在 `libsqlite3-sys v0.30.1` build script 失败：`failed to find tool "x86_64-linux-gnu-gcc": program not found`（Windows 缺交叉 C 编译器，非 Rust 代码错误，已明确记录）。改用本机 WSL2 Ubuntu 真实 Linux 环境（Linux 6.18.58.1-microsoft-standard-WSL2 / rustc 1.100.1 / gcc 可用）：`cargo check -p buddy-switch-gateway --all-targets --locked` 通过（仅 2 条既有无关 `dead_code` warning：core `agent_skill.rs:2264 KEYCHAIN_SERVICE`、gateway `privacy_mask/images.rs:218 decode_to_rgba`，无 error）；`cargo test -p buddy-switch-gateway --lib --locked kill_process_tree -- --test-threads=1 --nocapture` → `kill_process_tree_terminates_group_descendants ... ok`（1 passed，0.00s）。新增 `#[cfg(unix)]` 测试：拉起独立进程组 `/bin/sh -c 'sleep 30 & echo $!; wait'`，用 `BufReader::read_line` 读首行拿孙进程 pid（不能用 `read_to_string`，shell `wait` 时管道写端未关闭会阻塞），调用 `kill_process_tree` 后断言直接子进程与孙进程均已死亡；保留 `killpg` 返回非 0 时 `child.kill()` + `wait()` 兜底与 Windows `taskkill /T /F /PID` 路径。`.github/workflows/rust-unix-tests.yml` 新增 `Check buddy-switch-gateway (all targets)`（`--locked`）与 `Test observer process-tree killpg (gateway lib)`（过滤 `kill_process_tree`，`--test-threads=1`）两步，job 名称 / 头注释同步；`pr-check.yml` ubuntu 的 `--workspace` 测试也会执行该 Unix 用例 |
| 外部 Observer 外部改写指纹自动检测 + 计数纳入 API 契约 | `gateway/src/observability.rs`、`server/src/api/observers.rs`、`src-tauri/src/commands/observers.rs`、`src/lib/api/external-observers.ts`、`src/v4/features/gateway/ExternalObserversCard.tsx`、`__tests__/ExternalObserversCard.test.tsx` | 指纹 = 文件原始字节 FNV-1a 64 + 存在性（缺失 `(false, 0)`，坏 JSON 仍按原始字节记录不 panic）；全局 `CONFIG_WATCH` 记录上次指纹与时间。触发点：`emit_observation` 主链路每 1s 节流检查一次；`list_external_observer_store`（HTTP GET / Tauri get 共用）返回前强制检查一次；命中变化调用 `reload_external_observers_from(path)` 重建注册表并按 `apply_pool_config` 重建共享池（workers/queueCapacity 变化生效），不阻塞请求主链路；显式保存后刷新指纹避免二次误判。公开 `poll_external_observer_config_change_from(path) -> bool` 供测试与调用方。运行期计数 `sent / failed / dropped / retried` 按 Observer 名称全局保留（同名 reload 不清零），新增 `ObserverStatsSnapshot { totals: { sent, failed, dropped, retried }, observers: [{ name, sent, failed, dropped, retried }] }`。GET `/api/external-observers` → `{ observers, pool, stats }`；POST → `{ observers, pool, active, stats }`；Tauri `get_external_observers` / `save_external_observers` 同构；前端 `ExternalObserversListResult / SaveResult` 增 `stats` 类型，demo 模式返回全 0 统计，`ExternalObserversCard` 新增 `data-testid="external-observer-stats"` 计数摘要块。测试：`poll_config_change_detects_external_rewrite_and_rebuilds_pool`（外部改写换名 + workers/queue 变化、重复 poll false、坏 JSON、文件删除）、`external_observer_stats_snapshot_covers_sent_failed_dropped_retried`（两阶段：happy/missing 验证 sent/failed/retried 并断言同名 reload 后保留；加入 slow + 单 worker/容量 1 队列触发 dropped；相关外部 Observer 单测用 `OBSERVER_TEST_LOCK` 串行、`TempHome` 复用 `crate::test_env::HomeEnvGuard` 隔离）、`ExternalObserversCard.test.tsx` 18 passed |
| 本机 CLI 导入收紧（grokbuild / omp；agy 阻断不变） | `core/src/modules/local_cli_import.rs`、`src/lib/api/local-import.ts`、`src/v4/features/providers/LocalCliImportPanel.tsx`、`__tests__/LocalCliImportPanel.test.tsx`、`providers-v13.css` | `grokbuild`：删除 `read_grok_shared_key`，`parse_grokbuild` 不再读取 `auth.json`、默认不回落共享登录态 key；只导入模型自带非空 `api_key` 的条目，缺 key 记 `skipped: { name, reason: "grokbuild_missing_api_key" }`，不成为候选、不落库。`omp`：`map_omp_api` 返回 `Option`，未知 `api` 不再静默回落 `openai-chat`，显式记 `skipped: { name, reason: "unsupported_omp_api:<api>" }` 并跳过、不落库；已知映射（`openai-completions/openai-chat/chat_completions → openai-chat`、`openai-responses/responses`、`anthropic/anthropic-messages/messages/claude`、`google-generative-ai/gemini/google`）及 `auth:none` keyless 回环跳过不变。preview 每源新增 `skipped: [{ name, reason }]`（始终序列化，空为 `[]`）；import 响应形状不变（`{ ok, source, imported, skipped }`），导入白名单只取 `candidates`；前端 `LocalCliPreviewSkipped` 类型与面板只读 skipped 列表（`data-role="local-cli-skipped"` / `data-reason`），demo stub 兼容。`agy` 合规阻断完全不变：不读任何本机文件，preview `blocked` + 规则出处（`NEXT-DIRECTIONS-2026-12.md:226,292`、`NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md:29,36`）+ 替代路径，import 返回 `local_cli_source_blocked`。测试：core `local_cli_import` 9 passed（`omp_skips_unknown_api_with_reason_and_keeps_known`、`grokbuild_requires_own_api_key_and_skips_keyless_models` 等，断言明文 key 不入 preview）；`LocalCliImportPanel.test.tsx` 7 passed（新增 omp 未知 api / grok 缺 key 两例） |
| WB `Ready` 字节口径连接层评估 + Qoder handler 级落盘账号 e2e | `gateway/src/qoder/routes.rs`（仅测试）；`gateway/src/routes/relay.rs` 与 serving 路径只读评估 | **连接层评估结论：不可行，保持现有 body 流 yield 口径，不引入伪精确**。证据：gateway `unified/mod.rs:755`（`TcpListener::bind`）/`:767`（`axum::serve(listener, app)`），server `main.rs:612` / `:756` 同为 `axum::serve`；依赖 axum 0.7.9 / hyper 1.11.0 / http-body 1.1.0。axum `serve.rs:29-30` 注释明示不提供连接/IO 配置，`:236/:399` `TokioIo::new(tcp_stream)`，`:242-256/:423-424` 经 `TowerToHyperService` 交 hyper，连接与 IO 由 hyper 连接任务持有，响应 body 帧由 hyper 轮询写出；handler / body wrapper 只能观测 `poll_frame` / yield，拿不到 socket 写成功回执或对端收齐回执；且 HTTP/1 keep-alive 多响应与 HTTP/2 多流共享连接，连接级写字节总量无法归因到单条响应。`attach_ready_log` 既有 3 条测试保持通过。**Qoder 新增两条 handler 级 e2e**：`qoder_handler_persisted_account_upstream_failure_records_request_bytes`——经 `qoder::account::save_accounts_for(Cn, ...)` 密封写账号库（非内存塞池）→ `QoderGatewayState::with_upstream(local axum mock 500)` → `chat_for_region`；断言 5xx、恰好 1 条日志、`requestBytes == mock 实际收到的出站 body 字节长度 > 0`、`responseBytes == 0`。`qoder_handler_no_persisted_account_records_zero_request_bytes`——隔离 home 空账号库，出站前选号失败：仍落 1 条日志，`requestBytes == 0`、`responseBytes == 0`、error 含「没有可用账号」。测试：qoder 104 passed，gateway 1357 passed / 2 ignored |
| 文档与全量门禁 | 规格 §14.7、gap-review §4.9、`docs/README.md` | 全量门禁最终复跑：core 2906 passed / 10 ignored；gateway 1357 passed / 2 ignored；server 118 passed；Tauri 137 passed；四 crate clippy `--all-targets` 0 warning / 0 error；`tsc --noEmit` exit 0；vitest 235 files / 2251 passed / 2 skipped；`check:api` routes=485 / call=485 / server=456 / invoke=504 / demoCase=205、export-contract 37 passed；`check:scope` 340 passed / 0 failed；`vite build` 成功（仅既有 chunk >500k 提示）。详细数字与 Linux 实测记录见 gap-review §6 |

**第七轮收尾后仍明确的边界（非未解决项；其中连接层 / 四家 adapter / 后台自动同步三项已由 R8 推进，见 §14.8）**：

- Windows 本机 `cargo check --target x86_64-unknown-linux-gnu` 受交叉 C 工具链 / OpenSSL 构建依赖阻塞；R7 起由真实 Linux WSL2 编译 + 进程树实测 + `rust-unix-tests.yml` 覆盖；**R8 新增 `scripts/check-cross.ps1` 的包级参数（gateway / core 交叉 check 通过）、一键 `scripts/check-linux-wsl.{sh,ps1}` 脚本，CI 改为直接调用同一 `.sh`**（见 §14.8）。
- WB `Ready` 字节口径在 R7 仍为「body 流已 yield 字节」且连接层被判定不可行；**R8 已落地连接层统计**（`socketWriteBytes` / `socketWriteScope`；HTTP/1 per-response、HTTP/2 connection-scope；统计成功写入内核 socket 缓冲区的字节，仍不承诺对端收齐），原 `responseBytes` 口径保留（见 §14.8）。
- 四家上游 adapter 在 R7 仍 `api2:false / api2_status:"planned"`；**R8 将 `codebuddy` / `grokbuild` / `omp` 改为 `config`（本地配置发现 + env/文件 override，未发现 base 时不入册），`agy` 合规阻断与 `local_cli_source_blocked` 不变**；本机 CLI 导入在 R7 仍是用户显式 opt-in 的配置文件只读导入、不做后台自动同步；**R8 新增默认关闭、开启后定时指纹同步（只读 CLI 配置文件，仍不读取登录态，不删除已有台账记录）**（见 §14.8）。

### 14.8 第八轮剩余边界收口（2026-12-25）

本轮针对第七轮列出的 4 项剩余边界逐项落地并重跑全量门禁；未做 git 提交、未扰动工作树中其他并行会话改动。R8-1 实现期间脚本误伤 `gateway/src/routes/{chat,messages,responses}.rs` 的中文注释，已按 HEAD 原文 + 代码锚点全部恢复并 `rustfmt`（保留 R6/R8 新增字段与逻辑，三文件 0 个 U+FFFD 残留、LF 无 BOM）。

| 项 | 落点 | 行为 / 验证 |
|:--|:--|:--|
| WB `Ready` 连接层目标 socket 写字节统计 | `gateway/src/socket_stats.rs`（新）、`routes/relay.rs`、`logging.rs`、`lib.rs`、`unified/mod.rs`、`Cargo.toml`、`routes/{chat,messages,responses}.rs` | 自建 accept loop（`hyper_util::server::conn::auto::Builder` + `TokioExecutor` + `TokioIo::new(CountingIo<TcpStream>)` + `TowerToHyperService` + `serve_connection_with_upgrades`）替换 gateway `lib.rs` 与 `unified/mod.rs` 两处 `spawn_listener_with_state` 的 `axum::serve`，关停语义 / GatewayHandle / 认证 / 路由不变；每连接用 `tokio::task_local!` 绑定 `Arc<ConnectionByteStats>`，handler / 守卫无需改签名。`RequestMeta` 新增 `socket_write_bytes: Option<u64>` → JSON `socketWriteBytes`、`socket_write_scope: Option<&'static str>` → `socketWriteScope`（`"response"` / `"connection"`）；`None` 时省略对应键，既有 `responseBytes`（body yield 口径）与其余日志形状不变。**HTTP/1（`"response"`）**：`attach_ready_log` 构造响应时注册响应槽队列（`VecDeque`），`CountingIo::poll_write` / `poll_write_vectored` 返回 `Ok(n)` 后把成功写字节累加到队尾槽（响应头 + chunked 帧 + body），`finish_response` 出队头槽；keep-alive 多响应独立归因。**HTTP/2（`"connection"`）**：`CountingIo` 嗅探首包 RFC 9113 §3.4 preface（`PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n`，支持 TCP 分片累积），命中后 `mark_http2()` 清空槽队列、只累计连接总写字节，`finish_response` 返回连接累计值并记 `connection`。**时序**：`ReadyLogGuard::finish` 在有连接上下文时不立即落盘，把已带 body 统计的 `RequestMeta` 作为 `PendingEntry` 挂到连接统计；连接 future 收尾时 `drain_pending()` 逐条 `finish_response()` 回填最终 socket 字节后再 `log.record()`（oneshot / 无连接上下文时仍即时落盘、新字段 None）。**口径**：统计 `AsyncWrite` 返回 `Ok(n)`（成功写入内核 socket 缓冲区）的字节，不承诺对端应用层已收齐；TLS 终止在外层，本模块只见明文 TCP。测试：`cargo test -p buddy-switch-gateway --lib socket_stats` → 7 passed（5 单测 + 2 真实 TcpStream e2e：`http1_real_socket_records_response_scoped_bytes` 断言 `socketWriteBytes` 严格等于客户端实际收到的 wire 字节、`http1_keepalive_two_responses_are_attributed_separately` 两响应各自归因）；R7 三条 `attach_ready_log_*` 回归继续通过；gateway lib 1364 passed / 0 failed / 2 ignored；`cargo clippy -p buddy-switch-gateway --all-targets -- -D warnings` 0。边界：HTTP/2 多流共享连接无 per-response 归因（仅连接级）；未做 h2c 真实客户端 e2e（preface 嗅探 / connection scope 由单测覆盖）；`external.rs`、`qoder/mod.rs` 旧监听入口未接入 `CountingIo`；idle keep-alive 连接的日志条目在连接关闭收尾时才落盘 |
| 四家上游 adapter：三家 `config` 配置发现 + scope 协议修复 + `agy` 阻断 | `core/src/modules/{upstream_providers.rs,gateway_sources.rs}`、`server/src/api/upstream_accounts.rs`、`server/src/dedicated_port.rs`、`src-tauri/src/{commands/upstream_accounts.rs,dedicated_port.rs}`、`src/lib/api/upstream-accounts.ts`、`src/v4/useAccountsData.ts`、`src/v4/features/plugins/{agent-plugins.ts,PluginsAgentTab.tsx}`、`src/v4/features/accounts/{AddAccountDrawer.tsx,UpstreamApi2Status.tsx}` 及前端测试 | 元数据：`codebuddy` / `grokbuild` / `omp` 改为 `api2:true, api2_status:Some("config")`；`agy` 保持 `api2:false, api2_status:"planned"` + 合规阻断。`adapter_for` 增加发现上下文 `DiscoveryCtx { home, env, overrides }`（纯决策 `adapter_for_inner`），优先级 **环境变量 > `upstream_adapters.json` > 本地 CLI 配置**：env `BUDDY_SWITCH_UPSTREAM_<ID>_BASE_URL` / `BUDDY_SWITCH_UPSTREAM_<ID>_PROTOCOL`（ID 大写 `CODEBUDDY` / `GROKBUILD` / `OMP`）；override 文件 `config::store_dir()/upstream_adapters.json` schema `{ "<id>": { "baseUrl": "...", "protocol": "openai|anthropic|gemini", "models": ["..."] } }`（只存 base / 协议 / models，不存密钥；非法协议回落 openai）。发现规则：`codebuddy` 读 `$CODEBUDDY_CONFIG_DIR/models.json` 或 `~/.codebuddy/models.json`，条目需非空 `id` / `url` / `apiKey`，base 剥 `/chat/completions` / `/responses` / `/messages`，协议 openai；`grokbuild` 读 `$GROK_HOME/config.toml` 或 `~/.grok/config.toml` 的 `[model."<id>"]`，仅取 `base_url` + 自带非空 `api_key`（**绝不读 `~/.grok/auth.json`**），`chat_completions` → openai、`messages` → anthropic、`responses` / `openai-responses` 显式跳过（首条受支持条目定 base / 协议）；`omp` 路径对齐 LocalCliEnv（`PI_CODING_AGENT_DIR` 绝对路径 > `PI_PROFILE` / `OMP_PROFILE` → profile `agent` 目录 > `PI_CONFIG_DIR` / `~/.omp` 下 `agent/models.yml`，兼容旧 `models.json`），跳过 `auth:none` / 缺 `apiKey` / 缺 `baseUrl` / 未知 api，`openai-completions` / `openai-chat` / `chat_completions` → openai、`anthropic-messages` → anthropic、`google-generative-ai` / `gemini` → gemini、`responses` 显式跳过；三家鉴权均 `Authorization: Bearer`。未发现 base 时 `adapter_for(id).base_url == None`（不入册、不起端口、不可调度），不伪造 ready。`gateway_sources::upstream_ready` 接受 `api2_status` 为 `ready` 或 `config`、非 mixed 且 adapter base Some；**本轮复核修复**：`all_sources` 的 `protocols` 改为取 adapter 实际解析协议（原 `protocols_for_upstream(meta.upstream_protocol)` 会把配置为 anthropic / gemini 的 config 位仍标 openai），新增 `config_upstream_protocols_follow_discovered_override`。`upstream_gateway_status` 增返 `configEvidence`（`config_evidence(id)` / `planned_evidence(id)` 配套；`planned_evidence` 仅 agy，`config_evidence` 给出 magpie 行号 / 发现规则 / 不支持 responses 说明；`alternative_for` 三家指向本地配置或 override，agy 指向 gemini 来源 / 官方 agy CLI）。前端状态联合加 `"config"`、`configEvidence`，`useAccountsData` 增 `upstreamConfig` / `upstreamConfigEvidence`，`agent-plugins.ts` 三家改 `api2:true / api2Status:"config"`，扩展页与账号抽屉文案「2API 按配置发现」，`UpstreamApi2Status` 新增 config 未就绪块（发现规则 / 替代路径，不误报 ready）。测试：core `upstream_providers` 21、`gateway_sources` 12、`upstream_relay` 19；Tauri / server `dedicated_port` 24 / 17；前端 `src/v4/features/plugins` + `accounts` 26 files / 224 passed；tsc 0。边界：Responses 协议中继未支持、发现时显式跳过；grokbuild 订阅端点归外部插件 `@magpie-community/opencode-grok-auth`（未公开源码），不伪造 ready；三家 base 需用户本地配置或 override；`agy` 合规阻断不变 |
| 本机 CLI 开启后后台自动同步（默认仍显式 opt-in） | `core/src/modules/{local_cli_sync.rs（新）,local_cli_import.rs,mod.rs}`、`server/src/{api/local_import.rs,api/mod.rs,main.rs}`、`src-tauri/src/{commands/local_import.rs,commands/mod.rs,lib.rs}`、`src/lib/api/{local-import.ts,client.ts}`、`src/v4/features/providers/{LocalCliImportPanel.tsx,providers-v13.css}`、`__tests__/LocalCliImportPanel.test.tsx` | 默认 `enabled:false`，关闭且非手动触发时不读任何 CLI 文件；新增配置 `store_dir()/local_cli_sync_config.json`：`{ "enabled": false, "intervalMinutes": 5 }`（`intervalMinutes` 合法 1..=1440，缺省 5，非法类型 / 越界拒绝；保存开启时重置旧指纹与上次时间），状态 `store_dir()/local_cli_sync_state.json`：`{ lastCheckedAt, lastSyncedAt, fingerprints: { codebuddy, omp, grokbuild }, lastResult }`（损坏 / 缺失降级为空状态；仅存指纹 / 时间 / 脱敏 summary，不含明文 key）。指纹 = 存在性 + 原始字节 FNV-1a 64（12 hex，缺失 `"absent"`）。`run_auto_sync_once_with_env(env, force, now_ms)`：关闭且非 force → `{ enabled:false, ran:false, reason:"disabled" }` 不读文件；间隔未到（`now - lastCheckedAt < intervalMinutes*60000`）→ `ran:false, reason:"interval_not_elapsed"` 不读文件、不改 state；指纹未变且曾同步（`lastCheckedAt > 0`）→ 各源 `unchanged`，只更新 `lastCheckedAt`；首次 / 指纹变化 / force → 逐源 `parse_source` + `import_with_env(..., None)` 自动导入全部有效候选并更新该源指纹；`not_found` 记 sentinel、`parse_error` 保留旧指纹待修复重试、单源失败不影响其他源；`lastCheckedAt` 每轮实际扫描后更新，`lastSyncedAt` 仅 `imported_total > 0` 时更新；自动同步只更新 providers 台账、**不删除已有条目**（文件消失 / 条目移除不删库）；`agy` 永不读取 / 不进入清单；`grokbuild` 仅自带非空 `api_key`；`omp` 未知 api 跳过；CLI 文件只读。调度 `ensure_scheduler()` 幂等（`AtomicBool`；首延迟 10s、之后每 60s tick、每轮 `spawn_blocking`），server `main.rs` 启动、Tauri `spawn_background_loops` 异步上下文调用。API：`GET/POST /api/providers/local-cli/auto-sync`（POST body `{ enabled, intervalMinutes? }`，camelCase）、`POST /api/providers/local-cli/auto-sync/run`（`force=true`，关闭也允许手动触发）↔ Tauri `get_local_cli_auto_sync` / `save_local_cli_auto_sync` / `run_local_cli_auto_sync`；`client.ts` ROUTES 三条同步登记。前端 `local-import.ts` 增类型与三函数，面板新增自动同步区块（开关 `data-testid="local-cli-auto-sync-toggle"`、周期 `local-cli-auto-sync-interval`、状态 `local-cli-auto-sync-status`、立即同步 `local-cli-auto-sync-run`；挂载只读、不自动 preview，默认关闭），`providers-v13.css` 补样式。测试：core `local_cli` 18 passed（9 导入 + 9 同步，含 `interval_not_elapsed_skips_without_reading_files`、`first_scan_all_missing_then_unchanged`、`changed_file_triggers_reimport_without_deleting_existing` 等）；`LocalCliImportPanel.test.tsx` 12 passed。边界：自动同步只读 CLI 配置文件、不读 CLI 登录态 / 钥匙串、不修改 CLI 文件；默认关闭；不删除平台台账已有记录；响应 / 日志仍仅回脱敏 key |
| Linux 交叉 check 增强 + 一键 WSL 验证脚本 + CI 共用 | `scripts/check-cross.ps1`（改）、`scripts/check-linux-wsl.sh`（新，LF）、`scripts/check-linux-wsl.ps1`（新）、`.github/workflows/rust-unix-tests.yml`（改）、`scripts/cross-cc-stub.rs`（既有未改） | `check-cross.ps1` 新增 `-Packages`（默认仍 `buddy-switch-server`）、`-AllTargets`（追加 `--all-targets`）、`-AllowWarnings`（`CARGO_BUILD_WARNINGS=allow`，默认保持 deny）；借助既有 C 编译器桩，Windows 上对不依赖 OpenSSL 的包可真实交叉 `cargo check --target x86_64-unknown-linux-gnu`：`-Packages buddy-switch-gateway -AllTargets -AllowWarnings` 通过、`-Packages buddy-switch-core -AllowWarnings` 通过（core 不带 `-AllowWarnings` 会被既有 `agent_skill.rs:2264 KEYCHAIN_SERVICE` dead_code 警告 deny 拦截，非本轮引入）；`server` 交叉仍卡在 `buddy-switch-vault` 的 vendored OpenSSL：`openssl-sys v0.9.117` 报 `Command 'perl' not found`（本机缺 perl / make）。新增 `scripts/check-linux-wsl.sh`：`set -euo pipefail`，WSL 仓库位于 `/mnt/*` 且未设 `CARGO_TARGET_DIR` 时默认 `/tmp/wb-switch-linux-target`（Linux CI 用仓库 target 复用缓存）；步骤 1) gateway all-targets check（`--locked`）；2) `cargo test ... kill_process_tree -- --test-threads=1` 真实进程组实测；3) `cargo test ... attach_ready_log -- --test-threads=1`（`WB_LINUX_SKIP_READY_TESTS=1` 可跳过）；4) core lib check（`--locked`，不带 dev-deps）。新增 `scripts/check-linux-wsl.ps1`：确认 WSL 发行版可用、`wslpath -a` 前把 Windows 路径反斜杠转正斜杠并校验 `/` 前缀，失败回退 `D:\a\b → /mnt/d/a/b`；参数 `-Distro` / `-RepoPath` / `-SkipReadyTests`，退出码透传。`.github/workflows/rust-unix-tests.yml` 原 gateway all-targets check 与 `kill_process_tree` 两步合并为单步 `bash scripts/check-linux-wsl.sh`，本地 WSL 与 CI 共用同一脚本。**实测**：本机 WSL2 Ubuntu 执行 `pwsh -File scripts/check-linux-wsl.ps1` 结果见 gap-review §6；Windows 交叉 gateway / core 通过日志见 gap-review §6 |
| 文档与全量门禁 | 规格 §14.4 / §14.7 / §14.8、gap-review §4.10 / §5–§7、`docs/README.md` | 第八轮全量门禁最终复跑：core 2923 passed / 0 failed / 10 ignored；gateway 1364 passed / 0 failed / 2 ignored；server 118 passed；Tauri 138 passed；core / gateway / server / Tauri 四 crate clippy `--all-targets -- -D warnings` 均 0 warning / 0 error；`tsc --noEmit` exit 0；vitest 235 files / 2258 passed / 2 skipped；`check:api` 通过（routes=488，call=488，server=458，invoke=507，demoRead=169，demoSimulatedWrite=35，demoBypass=1，demoCase=205，单 Value 参数=113，参数化=40，别名=20，桌面专属豁免=17；export-contract 37 passed）；`check:scope` 340 passed / 0 failed；`vite build` 成功（仅既有 chunk >500k 提示）；WSL 与 Windows 交叉 check 结果见 gap-review §6 |

**第八轮收尾后仍明确的边界（非未解决项）**：

- **socket 字节口径**：`socketWriteBytes` = `AsyncWrite` 返回 `Ok(n)` 的成功写入内核 socket 缓冲区字节，不承诺对端已读完；HTTP/2 仅连接级、无 per-response 归因，未做 h2c 真实客户端 e2e；`external.rs` 与 `qoder/mod.rs` 旧监听入口未包 `CountingIo`；idle keep-alive 连接关闭前对应日志条目不落盘（连接收尾回填）。
- **上游 adapter**：三家 `config` 位必须由用户本地 CLI 配置或 `upstream_adapters.json` / env 提供 base，未发现时 `base_url=None`、不入册、不伪造 ready；`responses` 协议中继暂不支持，发现时显式跳过；grokbuild 订阅端点归外部插件 `@magpie-community/opencode-grok-auth`（未公开源码）；`agy` 保持合规阻断（`planned_evidence` 不变）。
- **本机 CLI 自动同步**：默认关闭，仅用户开启后后台运行；只读 CLI 配置文件，不读 CLI 登录态 / 钥匙串、不改 CLI 文件；自动导入只更新 / 新增 Provider 台账，**不删除**已有条目（文件或条目移除不删库）；响应 / 日志只回脱敏 key；`agy` 永不读取。
- **Linux 验证**：Windows 交叉 server 仍缺 OpenSSL 交叉构建所需 `perl` / `make`，由 WSL 真实 Linux 与 CI 的 `scripts/check-linux-wsl.sh` 覆盖；core 交叉若不加 `-AllowWarnings` 会被既有非本轮 `dead_code` 警告拦截。

## 附录 A：magpie 实现速记（对照本机参考副本源码）

对照源码包：`internal/provider`（`provider.go` / `account.go` / `logins.go` / `group.go` / `presets.go` / `routing.go` / `visible.go`）、`internal/gateway`（`gateway.go` / `fallback.go` / `routing.go` / `key_models.go`）、`internal/access`、`internal/catalog`、`internal/routes`、`internal/gwbudget`。

**A.1 一张「全供给」表：Provider 是唯一供给记录**

- `provider.allProviders()` 每次合成全量来源：`providers.json` 自有记录 + `provider.Accounts()`（从各 Agent 自己的登录态现场读出的订阅账号，源码注释「Nothing is stored twice: sign out of the agent and the provider is gone」）+ `provider.pluginAccounts()`；同 id 时自有优先，账号型被跳过。
- 本机实测同构：`providers.json` 5 条（`workbuddy` / `trae-cn` / `codex` / `deepseek` / `custom`）；`logins.json` 只记「已登录过的订阅账号」元数据（不含密钥），6 条（codex×2、trae-cn×2、workbuddy×2）；切号时把凭据搬进 Agent 自己的存储、被替换的存回来，保证 refresh token 只有一个持有者。
- 所有种类共用一条 `Provider` 记录，差别只在凭据与协议字段：API Key 型 `key` + `keys[]`（多 Key）；订阅型 `account`（`Account{agent,user,plan}`，路由时展开成多个账号候选）；每协议各有一个 base URL（`Chat` / `Responses` / `Anthropic` / `Gemini`）。

**A.2 一个请求怎么走**

- 模型 id `<providerId>/<model>`；`group/<id>` 是把多个 provider 模型合成一个可调用 id 的虚拟来源；`auto/<model>` 自动组；可开 `BareModelIDs`。
- `Server.serve()`：取模型 → Key 访问检查 → `Server.plan()` 把「主 provider 的 keys / accounts + `fallback: []model` 链 + 路由组成员」展开成有序 `candidate` → 逐个 `attempt()`；**只在首个字节发出前换下一个** → 记 usage + 路由解释。
- 一个 candidate = 池里一个成员（一个 key 或一个账号）；顺序由 `Provider.Routing`（默认 smart；order / rotate / usage / pace / weight / fast / drain / pace-drain…）与 `routes` 策略（已用额度比例、续期时间、余额、速度、成本）决定；`Affinity`（session / turn / off / strict）粘会话；`Provider.MaxConcurrency` / `MaxAccounts` / `MaxRPM` / 队列 / `Sink`。
- 失败分级：`Rest` 冷却**持久化**（`saveRests()`，重启仍在）+ 阶梯上限 `RestCap`；429 冷却并放队尾；额度耗尽标 spent；401/403 换号；`fallbackCooldown = 1min`。
- 协议：4 种 wire，`gateway.translate()` / `forwardTranslated()` 双向转换，默认优先级 chat → responses → anthropic。

**A.3 目录 · 权限 · 账本**

- 目录：`provider.CatalogFor(agent) → []provider.Entry`（provider 模型清单 + 路由组 + models.dev 元数据）；`/v1/models` 按 Key 过滤。
- `access.Key`：`Models`（`<provider>/<model>`、`<provider>/*`、`group/<id>`，空 = 全部）、`Accounts`（`<provider>/<account>`）、`Aliases`、`Limit` / `More`、`Quotas`、`ReadOnly` / `Admin` / `Browser`；预算由 `gwbudget` 在选 provider **之前** fail-closed 校验。
- 每次调用落 `usage.jsonl`（route / agent / provider / model / tokens / cost），带路由解释。

**A.4 明确不照搬**

- 一个 `Provider` struct 塞 100+ 字段（字段极多、单 JSON 复合记录）；
- 厂商特判堆在 gateway 的转发实现；
- 无账号生命周期治理（它现场读 Agent 登录态；我们的平台 / 外部 / 上游账本有独立账号库、签到、风控与密封存储）。

## 附录 B：文件与符号改动清单

| 文件 | 改动 |
|:--|:--|
| `crates/buddy-switch-core/src/modules/gateway_sources.rs` | **新增**：类型 + `all_sources / resolve / split / reserved_ids / invalidate / ready_state` |
| `crates/buddy-switch-core/src/modules/gateway_rests.rs` | **新增**：`gateway_rests.json` 读写、`note_failure / note_success / rest_until / clear_source / snapshot` |
| `crates/buddy-switch-core/src/modules/gateway_namespace.rs` | `RelayTarget` 扩 `Upstream` / `Provider` 并去 `Copy`；`EXTERNAL_NAMESPACES` 加 2（P1） |
| `crates/buddy-switch-core/src/modules/providers.rs` | 暴露轻量摘要（id / enabled / apiFormat / slots keys / models / apiKey 是否存在）；`save` 校验 `reserved_ids` → `[provider_namespace_reserved]`；`save / delete` 后 `gateway_sources::invalidate()` |
| `crates/buddy-switch-core/src/modules/upstream_providers.rs` | 提供 ready 适配器枚举（或注册表侧过滤辅助），不外泄 `models` 空表语义 |
| `crates/buddy-switch-core/src/modules/upstream_accounts.rs` | 增删改启用后调用 `invalidate_upstream_accounts()`（缓冲失效钩子） |
| `crates/buddy-switch-core/src/modules/upstream_relay.rs` | 保持唯一 chat ↔ anthropic / gemini 转换；被 `sources::upstream` 复用 |
| `crates/buddy-switch-gateway/src/sources/mod.rs` | **新增**：`Candidate`、`dispatch`、`gate_before_request`、`bill_after_response`（从 `unified/routes.rs` 提出） |
| `crates/buddy-switch-gateway/src/sources/upstream.rs` | **新增**：`relay`、`pick`、`models` 缓存、`fixed_account` 模式、失败分类 |
| `crates/buddy-switch-gateway/src/sources/provider.rs` | **新增**：`relay`、协议选择、`mappings` 反查、代理选择、usage |
| `crates/buddy-switch-gateway/src/unified/config.rs` | 改读注册表；`enabled_namespaces() -> Vec<SourceSpec>`；新增 `enable_namespace / disable_namespace`（种子规则） |
| `crates/buddy-switch-gateway/src/unified/routes.rs` | `guard_namespace` 返回 `SourceSpec`；`dispatch_one` 接 `Upstream` / `Provider`；`collect_namespace_models` 分支；用抽出的 gate / bill |
| `crates/buddy-switch-gateway/src/unified/state.rs` / `mod.rs` | 共享缓存（models / rest / last_used / sticky）挂进 `UnifiedGatewayState`；`/unified/config` 增 `sources` |
| `crates/buddy-switch-server/src/dedicated_port.rs`（及 `src-tauri` 同名） | 供应商口改调 `sources::provider::relay`；上游口改调 `sources::upstream::relay`（固定账号）；删除副本记账 |
| 前端：`src/v4/pages/GatewayPage.tsx`、`src/v4/features/gateway/*`、`src/lib/scope.ts` | 命名空间页 4 组、模型目录分组、账号池上游组、供应商卡命名空间与冲突、密钥抽屉 4 组（P4） |
| 文档：`docs/specs/UNIFIED-GATEWAY-ARCH.md` §11 | 补「新增供给源契约」；`docs/README.md` 状态更新 |

**§14.3 第二轮边界补齐新增 / 修改**

| 文件 | 改动 |
|:--|:--|
| `crates/buddy-switch-gateway/src/sources/routing.rs` | **新增**：共享 `RoutingStrategy` / 别名解析 / `RankItem` / `order_items` / `pace_score` / 运行态 `record_use`、`record_latency`、drain 粘住与清理 |
| `crates/buddy-switch-gateway/src/sources/{key_pool,provider,upstream}.rs` | Key 池 `candidates_with_strategy` 与 Provider `routing` 接线；上游 `pick_candidates_with_strategy`、`upstream_routing` 与账号 `weight`、成功耗时 / 使用次数 / drain 运行态 |
| `crates/buddy-switch-gateway/src/{observability,logging}.rs`、`unified/routes.rs`、`routes/{chat,messages,responses}.rs` | 字节 / SSE / 分块账本字段、`byte_ledger.jsonl`、`RequestMeta` camelCase 字节字段、`SourceLogContext` 回填；`ExternalObserverConfig` / `ExternalObserver` / `parse_observer_configs` / `load_external_observers_from` / `reload_external_observers` 外部动态加载；External 模型目录 `models_catalog` 接线 |
| `crates/buddy-switch-gateway/src/external.rs` | `ExternalCatalog`、`models_catalog`（豆包静态 / Loomy / 小浣熊实时 + 10min / 60s 缓存 + 失败降级）、`invalidate_external_catalog` 与 5 个单测 |
| `crates/buddy-switch-core/src/modules/{providers,upstream_accounts,agent_bindings,upstream_providers,gateway_sources}.rs` | `ProviderRecord.routing`、`mask_secret` / 脱敏 `list` / `save` / `list_with_secrets` / 掩码回写拒绝；账号 `weight`（`add` / `update_weight`）；四家 adapter 登记与 `planned_evidence`；自动入册过滤测试 |
| `crates/buddy-switch-gateway/src/unified/config.rs`、server / Tauri `dedicated_port.rs`、`src-tauri/src/commands/upstream_accounts.rs`、`server/src/api/upstream_accounts.rs` | `upstream_routing` 配置字段；`ProviderRuntime.routing`；`add` 可选 `weight` 透传；内部调用改 `providers::list_with_secrets` |
| `src/v4/features/gateway/GatewayRoutingPolicyCard.tsx`、`src/v4/features/accounts/login/UpstreamManualLogin.tsx`、`src/lib/api/upstream-accounts.ts` | `upstream_routing` JSON 编辑框；上游账号添加表单可选权重（1–100）；TS `UpstreamAccountInput.weight` |
| 文档：`docs/specs/GATEWAY-ALL-SOURCES.md`、`docs/history/gateway-all-sources-gap-review-2026-12-25.md`、`docs/README.md` | §14.3 / §4.5 与最终门禁数字、索引状态同步 |

**§14.4 第三轮剩余边界收口新增 / 修改**

| 文件 | 改动 |
|:--|:--|
| `crates/buddy-switch-gateway/src/observability.rs` | 跨 Observer 共享有界线程池（固定 worker、共享 256 队列）、有界指数退避重试（`MAX_ATTEMPTS=3`，`retried` 诊断计数）、整进程树终止（Unix `killpg` 独立进程组 / Windows `taskkill /T /F`）、`dropped/failed/retried` 计数、`catch_unwind` 隔离；`list/normalize/write/save_external_observer_configs` 与 reload；异步、配置校验 / 重试 / 队列背压 / taskkill 参数构造测试 |
| `crates/buddy-switch-gateway/src/logging.rs`、`unified/routes.rs`、`routes/{chat,messages,relay,responses}.rs` | `SseEventCounter` / `SharedStreamStats`、跨 chunk 行缓冲精确计数、WB 三路由 16 处字节/事件/分块回填（含流式失败） |
| `crates/buddy-switch-gateway/src/{trae/{mod,routes},qoder/{mod,routes}}.rs`、`model_probe.rs` | Trae / Qoder `record_request` 增 4 个字节/事件/分块字段，流式包统计、成功 / 失败回填；probe 适配 tuple 返回 |
| `crates/buddy-switch-server/src/api/{observers,mod,upstream_accounts}.rs`、`src-tauri/src/{commands/observers,commands/mod,lib,commands/upstream_accounts}.rs` | `GET/POST /api/external-observers`、Tauri `get/save_external_observers`；上游权重更新 API / Tauri 与登记 |
| `src/lib/api/{external-observers,client,upstream-accounts}.ts`、`src/v4/features/gateway/{ExternalObserversCard,args-tokenizer,GatewayOverviewSection}.tsx/.ts` | Observer 配置 API 包装、路由登记、外部 Observer 编辑卡片与参数分词（JSON 数组 / shell-like 引号转义、round-trip 回填）、网关概览挂载、上游 `updateUpstreamAccountWeight` |
| `src/v4/features/providers/{providers-form.ts,ProviderFormDrawer.tsx}`、`src/v4/features/accounts/UpstreamWeightEditor.tsx`、`src/v4/useAccountsData.ts`、`src/v4/pages/AccountsPage.tsx` | Provider `routing` 表单项与白名单、上游账号权重映射与行内编辑器（表格 / 卡片） |
| 测试：`ExternalObserversCard.test.tsx`、`UpstreamWeightEditor.test.tsx`、`providers-form-routing.test.ts`、observability/logging/trae/qoder 新增单测 | Observer 增删改与保存、权重校验与清除、Provider routing 回填 / 载荷、队列丢弃 / 配置校验、SSE 跨 chunk、Trae/Qoder 字段输出 |
| 文档：`docs/specs/GATEWAY-ALL-SOURCES.md`、`docs/history/gateway-all-sources-gap-review-2026-12-25.md`、`docs/README.md` | §14.4 / §4.6、门禁数字与索引状态同步 |