# Provider（供应商）添加 + Agent 绑定 Provider —— 调研与完整可行方案

> 状态：v1 已落地：providers.rs / agent_bindings.rs / agent_wiring.rs + 对应命令与 server 路由；§13 的 v2 项（76 预设/OAuth/独立端口等）待拍板。
> 当前绑定与解绑以 §6 的「现行绑定约束」为准；后文的原设计、原型和验收设想不代表当前支持强制覆盖漂移或跨文件原子回滚。
>
> 状态：**待拍板 · v2**（2026-12-19）。本文只做调研与方案，**不改代码**。
> **v5 原型整合（2026-12-18）**：已把「供应商 + Agent 绑定」按 UI/UX 设计整合进迭代主原型 —— 基于 `docs/prototype/iteration-2026-12-v4.html` 生成 `docs/prototype/iteration-2026-12-v5.html`（v4 原文件与其 16 项验收不动），统一网关子导航扩为 7 项；信息架构、布局、组件、状态机、交互流、可访问性与验收映射见 **§14**，配套 `docs/prototype/verify-iteration-2026-12-v5.cjs`（27 项全过）。
> **v2 变更（2026-12-19）**：用户拍板「**可以照搬**」→ v1 的 5 条「不照搬 magpie」（70+ 预设、订阅客户端/账号池包装成 provider、OAuth、`applied.json`、多端口）**全部解除**。增量设计与覆盖条款见 **§13**；§1–§12 与 §13 冲突处**以 §13 为准**（冲突段已就地标注 `v2→§13`）。
> 参考实现：magpie（源码 `yetone/magpie` 的 `internal/provider` / `internal/agent` / `internal/gui/providers.go` / `internal/agent/applied.go`，本机 `~/.config/magpie/{providers.json,applied.json}` 实测，文档 usemagpie.ai/docs/zh/start）。magpie 为 **MIT** 许可（Copyright (c) 2026 yetone），照搬其预设数据与 signin 参数须保留版权声明（§13.0）。
> 关联：[`UNIFIED-GATEWAY-ARCH.md`](UNIFIED-GATEWAY-ARCH.md)（命名空间 / 统一入口 / §11 新增平台契约）、[`AGENT-WIRING.md`](AGENT-WIRING.md)（D3 绑定 / plan-apply-verify-restore）、[`NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md`](NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md) §3.6（WP-F Wiring 2.0）、[`GATEWAY-UPSTREAM-NETWORK.md`](GATEWAY-UPSTREAM-NETWORK.md)、[`AT-REST-ENCRYPTION.md`](AT-REST-ENCRYPTION.md)、[`history/reference-magpie-2026-12-17.md`](../history/reference-magpie-2026-12-17.md)。

---

## 0. 结论速览

用户要的两件事，对应 magpie 的两页：

1. **Provider 添加**（magpie「Providers」页）：让用户把 **API Key 型上游**（DeepSeek / Kimi / 智谱 GLM / MiniMax / 通义 / OpenRouter / SiliconFlow / 本机 Ollama / 任意 OpenAI 或 Anthropic 兼容端点）加进统一网关。
2. **Agent 绑定 Provider**（magpie「Agents」页）：在统一网关里，给每个 Agent（Claude Code / Codex / OpenCode / DSH）**选一个 provider + 模型**，一键写进该 Agent 自己的配置（复用既有 `agent_wiring` 的 plan / apply / verify / restore / 漂移检测）。

**方案一句话**：**Provider 即命名空间**。每个 provider 占一个命名空间 `{provider-id}`，模型 id 仍是既有形状 `{provider-id}/{model}`；统一网关新增 `RelayTarget::Provider(id)` 直连上游并复用已有协议转换器；「Agent 绑定」= 专用统一 Key + `agent_wiring::apply` 写配置 + 一份绑定记录（`agent_bindings.json`）。

**边界（v2：照搬 magpie —— 原 v1「不照搬」5 条全部解除，细节见 §13）**：
- **全量预设**（v1 只做 9 条 → 照搬 `presets.go` 全表，实测 76 条顶层 `PresetDef`（vendor 44 / relay 25 / local 6 / remote 1；13 条带 `regions`，共 38 个 region 项 → 选择器共 114 项），含 `vendor/relay/local/remote` 四类与 `regions` 多端点）：§13.1。
- **订阅/账号池型 provider**（v1 不做 → v2 照搬）：本仓既有平台账号池（WorkBuddy / Trae / Qoder / 豆包）以 `kind:"platform"` **投影**进供应商列表并可被 Agent 绑定；外部订阅适配器（Codex / Claude Pro / Copilot 等）按「Provider 适配插件」另立项：§13.2。
- **OAuth**（v1 不做 → v2 照搬）：`auth_type = api_key | oauth`；通用 OAuth 状态机（device code + PKCE 回环）+ token 自动刷新 + 自定义 OAuth 供应商表单：§13.3。
- **`applied.json`**（v1 不做 → v2 照搬）：新增 `~/.buddy-switch/agent_applied.json`（照 magpie 的 `{at, fields, kept}` 语义）作「上次写了什么」账本，参与漂移判定，与 `agent_wiring` 的 `state.json` 并存：§13.4。
- **多端口**（v1 不做 → v2 照搬）：每个 `api_key/oauth` provider 可选开一个**独立监听端口**（只回环、仍用统一 Key 鉴权、模型可裸名），默认关：§13.5。

**工作量**：v1 主体约 **6–9 人日**（§9）+ v2 增补约 **5–7.5 人日**（§13.6）≈ **11–16 人日**（1 人，**不含**外部订阅适配器：每家另计 3–5 人日）。**新增拍板项**见 §13.8；v1 的 §12 中 #2–#6、#8 仍待拍板（#1 预设范围、#7 备份口径已被「照搬」改写，见 §13.8）。

---

## 1. 需求拆解

| # | 能力 | 用户可见结果 | 参考 magpie |
|:--|:--|:--|:--|
| A | **Provider 添加** | 统一网关新增「供应商」分区：选预设或自定义 → 填 Key / 地址 → 拉模型 → 保存；可启用、测通、刷新模型、改、删 | Providers 页：预设卡 + 自定义；`chat / responses / anthropic` 三地址；Key 掩码；拉取 `/models` |
| B | **Agent 绑定 Provider** | 统一网关新增「Agent 绑定」分区：每个 Agent 一行，选「供应商 → 模型」→「应用」即写入该 Agent 配置；显示「已生效 / 已漂移 / 未接入 / 未绑定」；可解绑 | Agents 页：每个 agent 一个模型选择器，选完写进 agent 自己的配置文件并指向本地网关；读回配置即状态 |

### 1.1 词汇（沿用既有，不新造）

- **平台 / 平台插件**：WorkBuddy / Trae / Qoder / 豆包等「账号池」型来源（现状）。
- **Provider（供应商）**：**API Key 型上游**，一个 `base_url + key + 模型清单` 的推理来源。**不是**平台、不是插件。
- **命名空间**：既有「`{ns}/{model}`」里的 `{ns}`。现状 7 条（6 派生 + `doubao`）。**本方案里 provider 也占一条命名空间**（`NamespaceProduct::Provider`）。
- **Agent 绑定**：接入目标（`claude-code` / `codex` / `opencode` / `dsh`）→ `(provider, model)` 的意图记录 + 实际写入状态。
- **专用 Key**：绑定某 Agent 时自动创建 / 复用的统一网关 Key（`client` + `namespaces=[provider]` + `models=[model]`）。
- **（v2）`kind`**：provider 记录类型 `api_key`（默认）/ `oauth` / `platform`（既有平台账号池的**只读投影**，不落盘）；**预设**另按 magpie 分 `PresetKind ∈ vendor / relay / local / remote`。
- **（v2）`agent_applied.json`**：照 magpie `applied.json` 的「上次写进 Agent 配置的字段值 + 时间」账本（§13.4）。
- **（v2）独立端口**：某个 provider 专属的本地监听端口（opt-in，默认关），给不接受 `{provider}/` 前缀的客户端用（§13.5）。

### 1.2 本期不做（v2 已按「照搬」改写）

- Provider 多 Key 轮询 / 请求级自动失败切换（magpie 有；`oauth` 由框架自动续期，但「多 Key 池」v2 仍不做）。
- **外部**订阅型 provider 的具体协议适配（Codex / Claude Pro / Copilot / Cursor / Kiro 等）：v2 只出「Provider 适配插件」接口 + OAuth 通用框架 + 本仓既有平台的投影；每家适配器另立项（§13.2，3–5 人日/家）。
- magpie 预设里的非聊天字段：`decide` 决策 API、models.dev `catalog`、`facts/hosts/noList`、`headerHints`、`embeddings/rerankers/drawers/videos/speakers/transcribers/searches`（§13.1 只取建模需要的字段）。
- Provider 模型的「禁用模型 / 价格表 / 降级链」接入（旧 `disabled_models` 是按 `Scope` 的，provider 没有 Scope；P2 再谈）。
- 重命名 provider id（只允许改 `name`；id 即命名空间，改名=新建+迁移）。
- （v1 的「不做 OAuth」「不做 `responses_base_url` 直通」已作废 —— v2 纳入，见 §13.3 / §13.1。）

---

## 2. 调研：magpie 怎么做

### 2.1 Providers 页（供给端）

- 预设目录（`internal/provider/presets.go`，70+ 条）：每条 = `ID / Name / Icon / Kind(vendor|relay) / Chat / Responses / Anthropic 三个 base URL / Website / KeysURL / Catalog / Sites(区域变体，如 moonshot-cn / moonshot) / 模型目录`。
- 添加流程：**选预设 →（可选区域）→ 填 Key → 保存 → 模型清单来自预设 catalog ∪ 可编辑**；「自定义供应商」= 填名称 + `chat / responses / anthropic` 地址（至少一条）+ Key + 模型。
- 本机实测 `~/.config/magpie/providers.json`：
  ```jsonc
  { "id": "deepseek", "name": "DeepSeek", "icon": "…", "preset": "deepseek", "key": "sk-…",
    "chat": "https://api.deepseek.com/v1", "responses": "https://api.deepseek.com/v1",
    "anthropic": "https://api.deepseek.com/anthropic", "catalog": "deepseek",
    "website": "…", "keysUrl": "…", "models": ["deepseek-v4-pro", "…"], "edited": true }
  ```
  `models` 就是**字符串数组**（裸模型 id）；`key` 明文入库（文件权限归用户）；`.bak` 备份同目录。
- GUI API（`internal/gui/providers.go`）：action 含 list / save / add / delete / test / models / fetch 等；`providers.json` 的 `key` 出参有掩码口径。
- 还有一类 provider 是**把订阅客户端包装成 provider**（本机文件里能看到 `workbuddy` / `trae-cn` / `codex`，统一网关里是「用订阅账号反代出 API」）。v1 曾写「不学」；**v2 照搬 → §13.2**（本仓 = 既有平台账号池投影为 `kind:"platform"` + 外部订阅适配器插件接口）。

### 2.2 Agents 页（需求端）

magpie 的 Agent 是一个**可枚举、可读写的适配器**（`internal/agent/agent.go` 的 `Agent` 接口）：

- 字段：`ID / Name / Path(各平台配置路径) / Fields(可读写字段：模型、思考档…) / Picks(供选择的模型) / Drift / Apply / Unwire`。
- **「绑定」= 写 Agent 自己的配置文件**：`Fields.Set("model", "{provider}/{model}")` 之后 `Apply` 落盘 —— 同时把该 Agent 的 base URL / token 指向 magpie 本地网关。
  - Claude Code：`~/.claude/settings.json` 的 `env`：`ANTHROPIC_BASE_URL` / `ANTHROPIC_AUTH_TOKEN` / `ANTHROPIC_MODEL`（另有 `ANTHROPIC_DEFAULT_OPUS_MODEL` 等）。
  - Codex：`config.toml` 的 `[model_providers.magpie]` + `model` + `model_catalog_json`（指向 magpie 生成/托管的模型目录文件）。
  - OpenCode：`opencode.json` 的 `provider.magpie`（`baseURL` + `models`）+ 顶层 `model`。
- **状态**：config 文件是唯一真源（`Fields.Get` 读回）；`applied.json` 只记「我写过什么」用于**漂移**判定；`open codex 时若模型不在 catalog 里会被它自己的 UI 挡」等细节都有专门处理。
- 「模型选择器」= 固定 Agent 清单 × 网关模型目录；选 `provider/model` 即绑定。
- 语义细节：「改完**下次会话生效**」；未接入是「直接改回原配置」；冲突（用户自己配了别的 base URL）有明确提示。

### 2.3 可借鉴 / 照搬（v2）

| 可借鉴 | 怎么落在本仓 |
|:--|:--|
| Provider = `{id, 名称, 多协议 base URL, key, 模型清单}`，模型是**裸 id 字符串数组** | `providers.json` 同构（字段名 snake_case，与 `gateway_unified.json` 一致） |
| 预设（填好地址）+ 自定义（至少一条地址）两条路 | 76 条预设（v2 照搬，§13.1）+ 1 个自定义表单 |
| 「拉取模型」优先、手工可编辑 | `GET {base}/models` → 写回 `models`；失败不阻塞保存 |
| 选模型 = 写进 Agent 自己配置并指向本地网关 | 复用 `agent_wiring::apply`（已有 4 目标 + 备份/回读/回滚/漂移） |
| 状态从配置文件读回（不信任内存） | `agent_wiring::verify` 已经是这套 |
| 每个 Agent 一个模型选择器，选完即绑定 | 「Agent 绑定」4 行列表 |

**v2 照搬表（2026-12-19 用户拍板「可以照搬」；取代 v1 的「不照搬」表，v1 顾虑 → v2 处置）**：

| 照搬项（magpie） | 怎么落在本仓（v1 顾虑 → v2 处置） |
|:--|:--|
| **70+ 预设 + 静态候选模型 + `regions` 多端点** | `presets.go` 实测 76 条顶层 `PresetDef`（vendor 44 / relay 25 / local 6 / remote 1；13 条带 `regions`，共 38 个 region 项 → 选择器共 114 项） → 快照为 `crates/buddy-switch-core/resources/provider-presets.json`（钉 commit + MIT 署名 + 生成脚本，不手写进 Rust）；预设带 `models`/`only`/`regions` 照用（§13.1）。v1 顾虑「维护面反噬」→ 数据与代码分离，升级 = 重跑脚本 + diff |
| **订阅客户端包装成 provider** | 本仓既有平台（WB/Trae/Qoder/豆包）以 `kind:"platform"` 投影进供应商列表并可被 Agent 绑定；外部订阅（Codex / Claude Pro / Copilot…）出「Provider 适配插件」接口，逐家另立项（§13.2）。v1 顾虑「合规红线」→ 投影不新增合规面；外部适配器 opt-in + UI 风险提示，用户已拍板 |
| **OAuth 供应商登录** | `auth_type = api_key \| oauth` + 通用 OAuth 状态机（`device_code` / `pkce_loopback`）+ refresh 续期 + 「自定义 OAuth 供应商」表单 + 预设模板（§13.3） |
| **`applied.json` 独立记录** | 新增 `~/.buddy-switch/agent_applied.json`（`{at, fields, kept}`，照 magpie 语义）：与 `agent_wiring` 的 `state.json` 同一事务双写；drift = 回读配置 ≠ applied.fields，或 fingerprint 不符（§13.4） |
| **多端口** | per-provider `dedicated_port`（opt-in、默认关、只回环、仍用统一 Key 鉴权、模型可裸名、共用同一 relay 与配额）（§13.5）。默认入口仍是统一网关单端口（DP-1 不变） |

---

## 3. 本仓现状与差距

### 3.1 已有的地基（可直接复用）

| 面 | 现状 | 落点 |
|:--|:--|:--|
| 命名空间 | **静态表** 7 条：`wb-cn/wb-global/trae-cn/trae-global/qoder-cn/qoder-global/doubao`；`NamespaceSpec{id:&'static str, product, target, default_on, label_key}` | `core/modules/gateway_namespace.rs`：`all_specs()`(192) / `parse()`(206) / `default_specs()`(197) / `relay_target_of()`(360) / `account_count()`(387)；测试把「7 条 / 6 默认 / id 顺序」钉死(429–464) |
| 统一配置 | `UnifiedGatewayConfig{enabled, bind_addr, port, namespaces: Vec<String>, default_namespace, …}`；`validate()` 用 `parse()` 拒未知 id；`enabled_namespaces()/usable_namespaces()` 回 `&'static NamespaceSpec` | `gateway/src/unified/config.rs`：`validate`(139) / `known_ids`(239) / `enabled_namespaces`(168) / `usable_namespaces`(230) |
| 统一入口 | `guard_namespace()` 校验「在册 + 已启用 + 该 Key 已授权」；`relay_llm()` 分派；`dispatch_one()` 按 `RelayTarget` 走 WB / Trae / Qoder / External；`/v1/models` 聚合 `collect_namespace_models()`；鉴权 / 配额 / 日志 / 响应中间件都在这条线上 | `gateway/src/unified/routes.rs`：`guard_namespace`(1076) / `relay_llm`(198) / `dispatch_one`(597) / `collect_namespace_models`(1421) / `NamespaceModels`(1337) / `build_models_response`(1362) / `filter_entries_by_binding`(1401) |
| 统一 Key | `UnifiedApiKeyRecord{namespaces, client, model_plan, models, quota…}`；`validate_authorization()` 要求每个 id 在册、至少一条；`plaintext` 可选存盘（「保存到本软件」） | `gateway/src/unified/apikey.rs`(55–260) |
| 管理面 | 统一网关路由前缀 `/api/unified-gateway/…` 已有一整组（config / models / pool-overview / keys/*）；`config_payload()`、`pool_overview_payload()`；「新增命令四处同步 + `npm run check:api`」 | `server/src/api.rs`(660–717) / `src-tauri/commands.rs` / `src-tauri/lib.rs` / `src/lib/api/gateway.ts` |
| Agent 接入 | 4 目标（claude-code/codex/opencode/dsh）；`WiringDesired{base_url(含/v1), root_url, key, model}`；`plan()`(558) / `apply()`(615) / `verify()`(813) / `restore()`(896) / `list_targets()`(1105)；状态与备份 `~/.buddy-switch/agent-wiring/<target>/`；状态词 `wired / drifted / not_wired / parse_failed` | `core/modules/agent_wiring.rs`；前端 `agent-wiring-guide.tsx`、`src/lib/agent-wiring.ts`（`BINDING_CLIENT_IDS` / `wiringTargetMeta`） |
| 协议转换 | 三协议都在：`protocol::anthropic::{to_upstream_request*, message_from_response, AnthropicSseStream}`、`protocol::responses::{prepare_request_with_state, to_response_object*, ResponsesSseStream}`、`protocol::openai::{SsePassthrough, CompletionAccumulator}`；WB / Trae / Qoder 已走「入站三协议 → chat 上游 → 转回入站协议」 | `gateway/src/protocol/*`；`qoder/routes.rs::chat_for_region` 是最完整的样板 |
| 出站网络 | `upstream_http.rs` / `outbound/`；系统代理 + `no_proxy` 纪律 | `GATEWAY-UPSTREAM-NETWORK.md` |
| 凭证与备份 | `CREDENTIAL_KEYS` 白名单（导出剥离）；网关配置类文件**不在**备份 scope 内 | `core/modules/backup.rs`(89) |
| 前端统一网关 | 4 个分区 `u-overview / u-namespaces / u-keys / u-pool`（`gateway-subnav.tsx` 58–96）；`NAMESPACE_META` 手写镜像 7 条（`unified-gateway-view.tsx` 101–117）；`config_payload` 的 `allNamespaces / namespaceAccounts` 驱动命名空间分区 | `src/components/gateway/unified-gateway-view.tsx`、`src/pages/ApiServicePage.tsx` |

### 3.2 缺口（对照需求）

1. **没有 Provider 实体**：无存储、无类型、无预设、无 API、无 UI、无密钥口径。
2. **命名空间表是静态 `&'static`**：`NamespaceSpec.id: &'static str`、`all_specs() -> &'static [NamespaceSpec]`、`RelayTarget` 是 `Copy` 且只有 4 个变体；`split()/parse()` 只认静态表；`config.validate()`、`validate_authorization()`、`known_ids()` 都只认静态表；前端 `NAMESPACE_META` 也是手写 7 条。
3. **没有 API Key 型上游中继**：`RelayTarget` 没有 Provider 变体；没有「直连 `{base}/chat/completions` + 转协议 + 记账」这条路径（External 是转发到外部平台自己的本地网关）。
4. **没有「绑定」概念**：`agent_wiring` 的接入向导仍要用户**自己填 base URL / Key / 模型**（`agent-wiring-guide.tsx` 的 `activePlaintextKey` + 手输模型），没有「按 Agent 选 provider → 选模型 → 一键应用」；`UnifiedApiKeyRecord.client` 只在 Key 上打标，不是绑定关系。
5. **没有 provider 的连通性测试 / 模型拉取**。

### 3.3 关键约束（改动必须过的门）

- `gateway_namespace.rs` 的 7 条断言：`all_specs().len() == 7`、`default_specs().count() == 6`、id 顺序、退役 id 不在册、**任意两条 id 不得互为前缀**、`relay_target_of` 穷举无 `_ =>`。
- `unified/config.rs`：`validate()` 保存时**拒绝**未知命名空间（不静默丢弃）；`enabled_namespaces()` 空列表回落默认集（含「启用了 provider 但没勾任何平台」这种手改场景要看清语义 —— 见 §4.3）。
- `check:api`：新命令必须 **5 处**同步（`server/api.rs` 路由、`src-tauri/commands.rs`、`src-tauri/lib.rs` invoke 清单、`src/lib/api/*.ts` 的 `call()+ROUTES`、只读命令的 `screenshot-demo.ts` 分支）。
- 新交互「先原型、后代码」：`docs/prototype/` 加原型 + `verify-*.cjs`。
- 文档：新 spec 进 `docs/README.md` 索引；行为变了同步改 `UNIFIED-GATEWAY-ARCH.md` §2.7 命名空间清单等。

---

## 4. 总体方案

### 4.1 结构（文字图）

```
                   ┌──────────────────── 统一网关（既有单端口）────────────────────┐
   Claude Code ───►│ /v1/messages    ──► guard_namespace(registry) ──► dispatch_one │
   Codex ─────────►│ /v1/responses                                         │        │
   OpenCode ──────►│ /v1/chat/completions                                  ▼        │
   DSH ───────────►│                                     RelayTarget::Provider(id)  │
                   └─────────────────────────────────────────────┬──────────────────┘
                                                                 ▼
                                          providers.rs(relay)：查 ProviderStore → 选上游协议
                                           chat_url   ── /chat/completions（OpenAI 兼容）
                                           anthropic  ── /v1/messages（Anthropic 原生）
                                           转换复用 protocol::{anthropic,responses,openai}
                                                                 │
                                                                 ▼
                                                    DeepSeek / Kimi / GLM / …（上游）

   管理面：/api/unified-gateway/providers*        → ProviderStore（~/.buddy-switch/providers.json）
           /api/unified-gateway/agent-bindings*  → 专用 Key + agent_wiring::apply + agent_bindings.json
```

### 4.2 核心决策（D-P1 ~ D-P9）

| # | 决策 | 备选 | 取舍理由 |
|:--|:--|:--|:--|
| **DP-1** | **Provider 即命名空间**：provider `id` 就是一条命名空间；模型 id `{providerId}/{model}`（模型自带 `/` 也成立：`openrouter/deepseek/deepseek-chat` → 前缀 `openrouter`，bare `deepseek/deepseek-chat`） | ① 单独命名空间 `api` + `api/{provider}/{model}`；② provider 自开端口（**v2：作为 opt-in「独立端口」照搬，§13.5；默认路径仍是 DP-1**） | ① 要两级解析、Key 授权只能到 `api` 粒度、`/v1/models` 形状变味；② 违背 §11 D「只走统一入口」。DP-1 对客户端零新概念，Key/命名空间/授权/白名单**全部沿用** |
| **DP-2** | **命名空间表动态化**：`NamespaceSpec` 的 `id` 改 `Cow<'static, str>`、`NamespaceTarget`/`RelayTarget` 加 `Provider(String)`；新增 `NamespaceRegistry::new(&providers)`（= 静态 7 条 + provider 每条 1 条）；静态表 `all_specs()` 仍返回原来的 7 条（现有断言与 `client_settings` 不受影响） | ① 把 provider 塞进静态表；② 不改类型，另起一套并行解析 | ① provider 是运行时数据，进不了 `&'static`；② 并行解析 = 两套判定必然漂移（`split/parse/relay_target_of/account_count` 都要分叉）。改动集中在 5 个文件约 40 处引用，编译器会逐处点名 |
| **DP-3** | **Provider 默认不启用、不进默认集**：`provider_spec.default_on = false`。用户保存供应商时勾「保存并启用」（默认勾上）→ 把 id 加进 `gateway_unified.json.namespaces` | 保存即自动启用 | 显式、可撤销、与既有「外部命名空间必须显式开启」同款；且 `default_specs()` 断言不破 |
| **DP-4** | **上游协议**：Provider 有 `chat_base_url`（OpenAI 兼容，含 `/v1`）与 `anthropic_base_url`（Anthropic 兼容，如 `…/anthropic`）两条可选地址，至少一条。入站 → 上游：<br>· `/v1/chat/completions`：有 chat → 原生直通；只有 anthropic → 400 `provider_endpoint_not_supported`（P2 再补 chat→messages 反向转换）<br>· `/v1/messages`：有 anthropic → 原生直通；否则 chat + 既有 `anthropic::to_upstream_request*` / `AnthropicSseStream` / `message_from_response` 转换<br>· `/v1/responses`：chat + 既有 `responses::prepare_request_with_state` / `ResponsesSseStream` / `to_response_object_from` 转换（**v2：`responses_base_url` 非空 → 原生直通，见 §13.1/§13.6**） | 只支持「单一 chat 地址」；或三地址都做原生 | 绝大多数国产厂商只兼容 OpenAI chat；同时给 Anthropic 兼容端点（DeepSeek/Kimi/GLM/通义都有）可让 Claude Code 原生直通；Responses 走现有转换零新增代码。**v2 补：`responses_base_url`（照 magpie 预设的 `Responses` 字段）有则直通、无则转换** |
| **DP-5** | **绑定 = 专用 Key + 写配置 + 意图记录**：`apply_binding(target, providerId, model)` 服务端一次做完：校验 → 确保命名空间已启用 → 确保专用 Key → `agent_wiring::apply` → 写 `agent_bindings.json` | 用户手动选 Key / 手动填模型 | 参考 magpie「选模型即绑定」；把三处易错点（命名空间没启、Key 没授权到该 provider、模型名没带前缀）收进一个动作 |
| **DP-6** | **专用 Key 规则**：每个 Agent 一把，名字 `{Agent 名} · {Provider 名}`；`client=Some(target)`、`namespaces=[providerId]`、`models=[bare model]`；**自动保存明文**（`save_plaintext`）—— 否则 `apply/重写/verify` 拿不到 token | 复用用户已有 Key | 复用用户 Key 会改人家的授权集（越权/破坏）；专用 Key 在「密钥」分区可见、可审计、删供应商可级联 |
| **DP-7** | **重绑不换 token**：同一个 Agent 换 provider/model 时，**更新专用 Key 的 `namespaces/models`**（token 不变）→ `agent_wiring::apply` 只改配置里的模型名（base URL/Key 不变）；首次才 create | 每次绑定新建 Key | 少一把 Key、少一次写 token；配置只改一行 |
| **DP-8** | **状态真源**：接入状态 = `agent_wiring::verify`（既有 fingerprint 漂移）；`agent_bindings.json` 只存**意图**（target → providerId, model, keyId, boundAt）；`providers.json` 是 provider 的唯一真源；启动时若记录的 provider 已不存在 → 该行显示「记录失效」并给「解绑」出口 | 像 magpie 一样存 `applied.json` 配置副本（**v2：已照搬，§13.4：`agent_applied.json` 作为「上次写了什么」账本，与 `state.json` 双写；不再称「第二真源」——漂移以回读配置为准，applied 只是期望值快照**） | 不制造「配置副本 vs 真实配置」两份可能打架的数据；verify 已能判 wired/drifted。**（v2 已照搬 `applied.json` → `agent_applied.json`：定位改成「期望值快照」，真源仍是回读配置，两者打架时一律判 `drifted`/`needs_apply`，见 §13.4）** |
| **DP-9** | **删除供应商 = 显式级联**：`confirmCascade=false` 时只返回影响清单（绑定的 Agent、引用该命名空间的活跃 Key）并拒绝；带 `confirmCascade=true` 才执行：先 `agent_wiring::restore` 解绑相关 Agent → 吊销并删除受影响 Key → 从 `namespaces/default_namespace` 摘掉 → 从 `providers.json` 删除 | 阻塞式（先手工清理） | 级联 + 二次确认（响应里给出清单）比阻塞顺滑；且清理动作都在后端一次完成，不留「孤儿 id 导致 `validate()` 保存失败」 |

### 4.3 命名空间语义细则（容易踩的坑，先钉死）

1. **「在册」= 静态 7 条 + `providers.json` 里所有 provider（**含 `enabled=false` 的**）**。理由：若停用的 provider 从「在册」里消失，`gateway_unified.json.namespaces` 里那条 id 会让整份配置的保存因「不在册」失败。停用只在**请求时**与**可用性**上体现：请求 → 400 `provider_disabled`；`/v1/models` → 该段不出现（`usable_namespaces` 过滤掉）；UI 把它标灰。
2. **「启用」= id 在 `gateway_unified.json.namespaces` 里；「可用」= 启用 ∩ 有账号（平台）/ 启用 ∩ provider 启用（provider）**。`NamespaceRegistry` 里每条 spec 带 `provider_usable: bool`（由 `Provider.enabled` 得来），`account_count(provider_spec)` 返回 `1 / 0`，于是既有的 `usable_namespaces()` 过滤逻辑天然复用。
3. **空列表回落默认集**（既有行为不变）：回落只回落到**静态默认 6 条**，不会自动包含任何 provider → 「只启用了 provider、没勾任何平台」是手改文件才会出现的形态（会被回落覆盖）；正常走 UI 保存时列表非空（至少一个 provider），语义正确。
4. **id 规则**（创建时校验）：`^[a-z][a-z0-9-]{1,23}$`（2–24 位，小写字母开头，不能首尾 `-`）；不得等于/互为前缀于：静态 7 条、已退役 4 条（`traework-*`、`traecode-*`）、平台短标识（`wb` `trae` `qoder`）、`v1` `api`；不得与现有 provider 重名（含 platform 投影的静态 id）。预设 provider 的 id = 预设 vendor id 的 slug，走同一校验与去重；与保留词 / 静态 7 条 / 已有 provider 冲突或重名时追加 `-api` / `-2` 后缀（magpie `presets.go` 多个 `Region` 共用内部 `ID:"api"`，**不能**直接当 provider id）。自定义由用户填（表单给默认 slug）。**v2：全量 76 条预设见 §13.1**。
5. **保留旧端口的启发式不变**：`looks_like_namespace()` 只认静态表（旧端口 57891 不解析 provider 命名空间；provider 只走统一入口）。这是保守选择——旧端口是 WB/Trae/Qoder 的独立网关，不掺和。

---

## 5. 数据模型（精确字段）

### 5.1 `~/.buddy-switch/providers.json`

```jsonc
{
  "version": 1,
  "providers": [
    {
      "id": "deepseek",                                  // 命名空间 id，不可改
      "name": "DeepSeek",                                // 展示名，可改
      "preset": "deepseek",                              // 76 条预设之一（vendor id slug）| "custom"（v2）
      "kind": "api_key",                                 // v2：api_key | oauth（platform 不落盘，见 §13.2）
      "auth_type": "api_key",                            // v2：api_key | oauth（§13.3）
      "enabled": true,
      "chat_base_url": "https://api.deepseek.com/v1",    // OpenAI 兼容（含 /v1）；可空
      "responses_base_url": null,                        // v2：Responses 原生地址（含 /v1）；可空（§13.1）
      "anthropic_base_url": "https://api.deepseek.com/anthropic", // 可空；至少一条 URL
      "api_key": "sk-…",                                 // 可空（本机服务）；明文落盘，接口只出掩码
      "oauth": null,                                     // v2：auth_type=oauth 时的 token 对象（§13.3）
      "dedicated_port": null,                            // v2：独立端口 1024–65535；null=关（§13.5）
      "models": ["deepseek-chat", "deepseek-reasoner"],  // 裸 id；可空
      "models_source": "fetched",                        // preset | fetched | manual
      "models_fetched_at": 1766100000000,
      "last_test": { "ok": true, "at": 1766100000000, "latency_ms": 412, "message": "" },
      "created_at": 1766100000000,
      "updated_at": 1766100000000
    }
  ]
}
```

- 序列化：`#[serde(default)]` 容错（旧/缺字段可读）；**不加** `deny_unknown_fields`（与 `UnifiedApiKeyRecord` 同口径，前向兼容）。
- 文件权限：走既有 `ensure_private_dir` + `atomic_write`（与 `gateway_unified_keys.json` 存 `plaintext` 同口径）。不新增加密机制（见 §12 拍板 7）。
- **写接口的 Key 语义**：`apiKey` 字段缺省/`null` = 不改；非空字符串 = 改；`clearApiKey: true` = 清空。出参永不回明文，只回 `apiKeySet: bool` + `apiKeyHint: "sk-••••1234"`。
- 路径 helper：`core::modules::config::providers_file()` = `store_dir().join("providers.json")`；`agent_bindings_file()` = `store_dir().join("agent_bindings.json")`。

### 5.2 `~/.buddy-switch/agent_bindings.json`

```jsonc
{
  "version": 1,
  "bindings": [
    {
      "target": "claude-code",      // agent_wiring 目标 id
      "provider_id": "deepseek",
      "model": "deepseek-chat",     // provider 内裸模型 id
      "key_id": "k-uni-…",          // 专用统一 Key 的 id
      "bound_at": 1766100000000
    }
  ]
}
```

- 每个 `target` 至多一条（map 也行；用数组便于手改）。
- 不存 base URL / token / 模型全名 —— 全名是 `{provider_id}/{model}`，可从记录 + provider 推导；token 在 Key 台账里。（**v2**：另见 §13.4 的 `agent_applied.json`，存「实际写进 Agent 配置的字段值 + 时间」，与这里的「意图」分开）

### 5.3 对既有文件的影响

- `gateway_unified.json`：**无 schema 变更**；`namespaces` 数组可包含 provider id；`default_namespace` 可指向 provider id（可选；不默认）。
- `gateway_unified_keys.json`：**无 schema 变更**（`namespaces` 里可含 provider id；`client`/`models` 语义不变）。
- `agent-wiring/<target>/state.json`：**不动**（wiring 自己维护）。
- **（v2）新文件 `~/.buddy-switch/agent_applied.json`**：见 §13.4（0600、`atomic_write`；含 token 的 `fields` 导出剥离口径同 `providers.json`，见 §13.8）。

### 5.4 预设表（**v2：已改为照搬全量 76 条，见 §13.1**；下表仅作「国内常用 9 条」速查，地址已于 2026-12 对照 magpie `presets.go` 核对）

| 预设 id | 名称 | 分组 | chat_base_url | anthropic_base_url | 备注 |
|:--|:--|:--|:--|:--|:--|
| `deepseek` | DeepSeek | 国内 | `https://api.deepseek.com/v1` | `https://api.deepseek.com/anthropic` | |
| `kimi` | Kimi（月之暗面） | 国内 | `https://api.moonshot.cn/v1` | `https://api.moonshot.cn/anthropic` | 国际版 `api.moonshot.ai` 作为同预设可选项，不单列预设 |
| `zhipu` | 智谱 GLM | 国内 | `https://open.bigmodel.cn/api/paas/v4` | `https://open.bigmodel.cn/api/anthropic` | 官方另有 Coding Plan 地址，用户可在 Base URL 里改 |
| `minimax` | MiniMax | 国内 | `https://api.minimaxi.com/v1` | `https://api.minimaxi.com/anthropic` | |
| `qwen` | 通义千问（DashScope） | 国内 | `https://dashscope.aliyuncs.com/compatible-mode/v1` | `https://dashscope.aliyuncs.com/apps/anthropic` | |
| `siliconflow` | 硅基流动 | 聚合 | `https://api.siliconflow.cn/v1` | — | |
| `openrouter` | OpenRouter | 聚合 | `https://openrouter.ai/api/v1` | `https://openrouter.ai/api` | 模型 id 自带 `/`（DP-1 已覆盖） |
| `ollama` | Ollama（本机） | 本机 | `http://127.0.0.1:11434/v1` | — | 免 Key；允许 `http://` 仅回环 |
| `custom` | 自定义（OpenAI / Anthropic 兼容） | 自定义 | 用户填 | 用户填（可选） | 至少一条；表单同页 |

- **（v2 照 magpie）预设带静态候选模型**：`models`（含 `region.models`）作预填候选；保存后仍自动 `fetch models`，成功覆盖（`models_source="fetched"`），失败保留候选并提示；`preset.only` = 拉取结果按前缀过滤。
- 预设字段（v1 9 条速查用）：`{ id, name, group, chat_base_url, anthropic_base_url, keys_url }`；**v2 完整字段（76 条，来自 `presets.go`）见 §13.1**。

---

## 6. 后端设计

### 6.1 新模块 `core::modules::providers`

`crates/buddy-switch-core/src/modules/providers.rs`（新，~400 行 + 测试）：

```rust
pub struct Provider { /* §5.1 字段 */ }
pub struct ProviderTest { ok: bool, at: i64, latency_ms: u64, message: String }
pub struct ProviderPreset { id, name, group, chat_base_url, anthropic_base_url, keys_url }
pub const PROVIDER_PRESETS: &[ProviderPreset];           // v1：9 条；v2 → 改从 resources/provider-presets.json 载入（§13.1，OnceLock 缓存）
pub const PROVIDER_ID_MAX: usize = 24;

pub fn load_providers() -> Vec<Provider>;                // 读 providers.json；坏文件 → 空表 + eprintln
pub fn save_providers(&[Provider]) -> Result<(), String>;
pub fn find_provider(id: &str) -> Option<Provider>;
pub fn upsert_provider(Provider) -> Result<Provider, String>;  // 校验 + 写
pub fn delete_provider(id: &str) -> Result<(), String>;        // 仅落盘（级联在 admin 层做）
pub fn validate_provider(&Provider, &[Provider]) -> Result<(), String>;
pub fn validate_provider_id(id: &str, existing: &[Provider]) -> Result<(), String>;
pub fn validate_base_url(field: &str, url: &str) -> Result<String, String>; // 规范化（去尾斜杠）
pub fn mask_api_key(key: &str) -> String;                // "sk-••••1234"
pub fn public_view(&Provider) -> serde_json::Value;      // camelCase；不含 api_key
```

校验口径（写死、可证伪）：
- `id`：§4.3 第 4 条；错误文案带上冲突对象。
- `name`：trim 后 1–40 字符。
- URL：`http/https`；禁 `user:pass@`；**非回环 host 必须 `https://`**（回环：`127.0.0.1` / `localhost` / `[::1]`，允许 `http://`）；长度 ≤ 512；至少一条 URL 非空。
- `api_key`：trim；禁 `\r\n`；长度 ≤ 512；空串等价 `None`。
- `models`：逐条 trim、去空、去重（保序）、每条 ≤ 200 字符、总数 ≤ 500。
- `preset`：`None` 或预设表之一（v1：9 条；**v2：76 条预设 slug 或 `"custom"`，§13.1**）。

### 6.2 `gateway_namespace.rs` 动态化

```rust
pub struct NamespaceSpec {
    pub id: std::borrow::Cow<'static, str>,   // 原 &'static str（静态表用 Cow::Borrowed，可 const 构造）
    pub product: NamespaceProduct,            // + Provider
    pub target: NamespaceTarget,              // + Provider(String)
    pub default_on: bool,
    pub label_key: Option<&'static str>,      // 平台：Some("gateway.namespace.wbCn")；Provider：None
    pub provider_name: Option<String>,        // Provider：Some(name)
    pub provider_usable: bool,                // Provider：enabled；平台恒 true
}
pub enum NamespaceTarget { …, Provider(String) }
pub enum NamespaceProduct { …, Provider }
pub enum RelayTarget { Wb(..), Trae(..), Qoder(..), External(&'static str), Provider(String) } // 不再 Copy

pub fn all_specs() -> &'static [NamespaceSpec];              // 保持：静态 7 条（client_settings / 既有测试不变）
pub fn provider_spec(p: &Provider) -> NamespaceSpec;
pub fn all_specs_with_providers(ps: &[Provider]) -> Vec<NamespaceSpec>;

pub struct NamespaceRegistry { specs: Vec<NamespaceSpec> }   // = 静态 7 + providers
impl NamespaceRegistry {
    pub fn new(providers: &[Provider]) -> Self;
    pub fn all(&self) -> &[NamespaceSpec];
    pub fn parse(&self, id: &str) -> Option<&NamespaceSpec>; // 整段精确匹配
    pub fn split<'a>(&self, model: &'a str) -> Split<'a>;    // 原 split() 的动态版（同分隔符 / 兼容 `:`）
    pub fn known_ids(&self) -> Vec<&str>;
}

pub fn relay_target_of(spec: &NamespaceSpec) -> RelayTarget; // 加 Provider(id) 分支；无 `_ =>`（编译器盯）
pub fn account_count(spec: &NamespaceSpec) -> usize;        // Provider => provider_usable as usize
```

- 静态表构造：`NamespaceSpec` 里 `Cow::Borrowed("wb-cn")` 可作 const 项，7 条字面量断言原样成立。
- `relay_target_of` 的 `match spec.target` 由按值改 `match &spec.target`（非 Copy 了）。
- 测试补充：
  - `all_specs_with_providers(&[])` 与 `all_specs()` 逐字段相等（零 provider 时行为 100% 不变）。
  - 1 条 provider（`id=deepseek`）→ `parse("deepseek")` 得 `NamespaceTarget::Provider("deepseek")`、`default_on=false`、`account_count == 1 iff enabled`。
  - `split("deepseek/deepseek-chat")` → `("deepseek", "deepseek-chat")`；`split("openrouter/deepseek/deepseek-chat")` → `("openrouter", "deepseek/deepseek-chat")`；`split("wb-cn/deepseek-v4.1-flash")` 不变；未知头（`foo/bar`）→ 原样 bare。
  - 前缀互斥：provider `deep` 与 `deepseek` 并存 → 校验拒绝（沿用「任意两条 id 不得互为前缀」）。

### 6.3 `unified/config.rs` 走 registry

- `validate(&self)` → 保留为 `validate_with(&self, registry: &NamespaceRegistry)`（原 `validate()` 等价于 `validate_with(&NamespaceRegistry::new(&[]))`，既有单测不动）。
- `known_ids()` → `known_ids_with(&NamespaceRegistry)`。
- `enabled_namespaces(&self)` → `enabled_namespaces_with<'a>(&self, reg: &'a NamespaceRegistry) -> Vec<&'a NamespaceSpec>`；`effective_namespaces` 同款（空列表回落 `default_specs()` 不变）。
- `usable_namespaces_with`：`enabled ∩ (platform: has_accounts | provider: spec.provider_usable)`。
- `is_enabled_with(reg, id)`。
- `save()` → `save_with(&registry)`（先 validate 再原子写）；原 `save()` 不动（内部 `save_with(&empty)`）。
- 调用方（`unified/mod.rs::admin`、`server/api.rs` 的保存配置 handler、`unified/routes.rs`）各自在入口构造一次 `NamespaceRegistry::new(&providers::load_providers())` 快照传进去。**每请求读一次 providers.json**（与 Key 台账「每次操作实时读盘」同口径；文件很小）。

### 6.4 `unified/routes.rs` 改动点

| 位置 | 改法 |
|:--|:--|
| `models()`(95) / `relay_llm()`(198) / `relay_llm` 里的 `guard_namespace` | 入口 `let providers = providers::load_providers(); let registry = NamespaceRegistry::new(&providers);`（request 开始一次快照）；`guard_namespace(&registry, &config, record, requested)` 返回 `(NamespaceSpec, String)`（owned clone） |
| `guard_namespace`(1076) | 用 `registry.split(requested)`；「在册」判 `registry.parse(id)`；「已启用」用 `config.is_enabled_with(&registry, id)`；授权判 `record.authorizes(id)` 不变 |
| `dispatch_one`(597) | 新分支 `RelayTarget::Provider(id) => crate::providers::relay::relay_provider(&provider, endpoint, rewritten, headers, &actor).await`：from `providers::find_provider(&id)`（缺失 → 400 `provider_not_found`；`enabled=false` → 400 `provider_disabled`）|
| `collect_namespace_models`(1421) | 参数 `specs: &[&NamespaceSpec]`（不再 `'static`）；新分支 `RelayTarget::Provider(id)`：取 `provider.models`，每条 `json!({"id": <裸名>, "object":"model", "owned_by": id})`（**裸名**——`NamespaceModels` 契约：前缀由 `build_models_response` 加）；`source`：`models_fetched_at.is_some()` ⇒ `"live"`，否则 `"builtin"`（note 写「来自手动配置的模型清单」）；`models` 空 ⇒ `"unavailable"` + note「尚未拉取模型，请到 统一网关 → 供应商 刷新」 |
| `NamespaceModels.namespace`(1339) | `&'static str` → `String`（`entry.namespace.clone()` 处一并改） |
| `filter_entries_by_binding`(1401) | 不变（仍比裸名；专用 Key 的 `models` 只有裸名，且 `namespaces=[provider]` 消歧） |
| `models_preview`(1328) | `config.usable_namespaces_with(&registry)` → `collect_namespace_models(&specs, refresh)` |
| `relay_llm` 的模型白名单/模型回落 | 不变（`model_allowed` 比 bare；provider 的 bare 就是 `model` 字段原样） |

### 6.5 新模块 `gateway::providers::relay`

`crates/buddy-switch-gateway/src/providers/mod.rs` + `relay.rs`（新，~500 行 + 测试）。

```rust
pub struct RelayCtx<'a> { pub provider: &'a Provider, pub endpoint: LlmEndpoint }

pub async fn relay_provider(provider: &Provider, endpoint: LlmEndpoint,
                            body: Bytes, headers: &HeaderMap,
                            actor: &Arc<KeyActor>) -> Response;

pub async fn probe_provider(p: &Provider) -> ProviderTest;                 // 测通
pub async fn fetch_provider_models(p: &Provider) -> Result<Vec<String>, String>; // 拉模型
```

**`relay_provider` 步骤（顺序写死）**：

1. `if let Some(msg) = actor.check_quota_and_count(now_ms())` → 429 `key_quota_exceeded`（与 External 分支同口径；配额在选上游**之前**判，只判一次）。
2. 取 bare model：由 `relay_llm` 已知；若 body 有 `model` 字段，把 `{provider}/{bare}` 重写为 `bare`（`model_route::rewrite_body_model` 同款做法；stream 无 model 字段的请求体按协议补/不动）。`/v1/messages` / `/v1/responses` 的 body 各有 `model` 键，统一处理。
3. 分支（DP-4 矩阵）：

| 入站 \ 上游 | `chat_base_url` 有 | 仅 `anthropic_base_url` |
|:--|:--|:--|
| `/v1/chat/completions` | 原生直通 `POST {chat}/chat/completions` | 400 `provider_endpoint_not_supported`（文案指路：改用 `/v1/messages` 或补 Chat 地址） |
| `/v1/messages` | `anthropic::to_upstream_request_with_images`（或 `_adaptive`）→ chat；回程 `AnthropicSseStream` / `message_from_response` | 原生直通 `POST {anthropic}/v1/messages`（`x-api-key` + `anthropic-version`，缺省 `2023-06-01`） |
| `/v1/responses` | `responses::prepare_request_with_state`（scope 用 `provider:{id}:{key_id}`）→ chat；回程 `ResponsesSseStream` / `to_response_object_from` | 同左要求 chat；无 chat → 400 |

**v2 矩阵补一行**：`responses_base_url` 非空时，`/v1/responses` → 原生直通 `POST {responses}/responses`（model 重写为 bare，流式 SSE 原样透传）；为空则按上表走 chat 转换。`/v1/messages`（有 anthropic 直通）与 `/v1/chat/completions`（有 chat 直通）不变。

4. 鉴权头：`Authorization: Bearer {api_key}`（chat）或 `x-api-key: {api_key}`（anthropic）；`api_key` 为空则**不带头**（本机服务）。**v2：`auth_type=oauth` 时取 `oauth.access_token`（发请求前过期预刷 + 上游 401 时 `oauth::ensure_fresh` 单飞续期重试一次，§13.3）**；不把入站的 `Authorization`（统一 Key）转发给上游；不转发 `x-api-key` / `anthropic-version` 以外不与上游相关的头。可带 `provider.extra_headers`（v1 先不加字段，预留）。
5. HTTP 客户端：复用 `upstream_http` 的出站客户端（代理 / `no_proxy` / TLS 纪律同源）；**不跟随跨主机重定向**（`redirect::Policy::none()` 或 same-host 白名单）；连接超时 10s，读超时按流式（首字节 60s / 流空闲用既有 idle 阈值，参考 WB stream idle 实现）。请求体上限沿用统一入口。
6. 响应：成功 → 按入站协议回（直通或转换流）；`status` 用 `apply_response_middleware`（`relay_llm` 外层已调）。失败 → 把上游 status + 精简 message 映射成协议错误信封（`endpoint_error`），错误 `code` 用 `provider_upstream_error`，**不回传上游原始响应头 / 请求头**；不吞 429/401（让用户看到上游的真实错）。
7. 记账：成功后从响应体 / SSE 尾帧取 usage（`usage_total_of` / `usage_total_from_sse_tail` 已有）→ `actor.record_tokens(total, now_ms())`；`record_unified_selection(namespace = provider_id, model = full id, …)` 沿用，请求日志落在既有 unified 日志里（`log_keep` 生效）。
8. 无账号池 → 不参与 `account_strategy` / `sticky` / `model_fallback` / `max_rotate`；失败直接返回（不重试、不换号）。

**`probe_provider`（测通）**：
- 目标：`GET {chat_base_url}/models`（`Authorization: Bearer`）或仅有 anthropic 时 `GET {anthropic_base_url}/v1/models`（`x-api-key` + version）。
- 超时：连接 5s、总 10s；`200` 且能解析出模型数组 → `ok=true, latency_ms, message="可用 · N 个模型"`；`401/403` → message「Key 无效或无权限」；其他 status → 带上游 status + 截断文案（≤ 200 字，**脱敏掉 key**）。
- 写回 `provider.last_test`（`upsert` 持久化）。

**`fetch_provider_models`（拉模型）**：
- 同一 URL；解析要宽容：`data[].id`（OpenAI / Anthropic 同形）/ `data[].name` / 顶层 `models[]` 字符串；去重、排序、上限 500。
- 失败返回中文原因（供 UI 直接显示，**不阻塞**已保存的 provider）。
- 成功后：`models = 结果`、`models_source="fetched"`、`models_fetched_at=now`（不覆盖用户手工加过的？—— v1 直接覆盖，弹窗写「将覆盖当前清单」，给确认）。

### 6.6 管理面 API（HTTP 路由 + Tauri 命令 + `src/lib/api/gateway.ts`，**5 处同步**）

| 方法 + 路径 / 命令名 | 入参 | 出参（要点） |
|:--|:--|:--|
| `GET /api/unified-gateway/providers` · `list_providers` | — | `{ providers: [ProviderView], presets: [PresetView] }`；`ProviderView` 含 `apiKeySet/apiKeyHint/boundAgents` |
| `POST /api/unified-gateway/providers/save` · `save_provider` | `{ id?, name, preset?, chatBaseUrl?, anthropicBaseUrl?, apiKey?, clearApiKey?, models?, enabled?, enableNamespace? }` | `{ ok, provider, modelsFetch: {ok, count, error?} }`；`enableNamespace` 时同时把 id 加进 `namespaces` 并保存 config（走 registry 校验） |
| `POST /api/unified-gateway/providers/delete` · `delete_provider` | `{ id, confirmCascade? }` | 无级联确认时 409 形 `{ ok:false, error, impact:{ agents:[], keys:[] } }`；确认后执行 DP-9 级联并 `{ ok, removed:{...} }` |
| `POST /api/unified-gateway/providers/test` · `test_provider` | `{ id }` | `{ ok, latencyMs, message }`（并写回 `last_test`） |
| `POST /api/unified-gateway/providers/refresh-models` · `refresh_provider_models` | `{ id }` | `{ ok, models, error? }` |
| `GET /api/unified-gateway/agent-bindings` · `list_agent_bindings` | — | `{ targets:[{target,name,detected,configPath,wiring:{status,appliedAt,fingerprint}}], bindings:[{target,providerId,providerName,model,modelId,keyId,boundAt}], gateway:{enabled,rootUrl,port} }` |
| `POST /api/unified-gateway/agent-bindings/apply` · `apply_agent_binding` | `{ target, providerId, model }` | `{ ok, binding, wiring:<agent_wiring::apply 结果>, createdKey?: {id,prefix}, enabledNamespace: bool }` |
| `POST /api/unified-gateway/agent-bindings/clear` · `clear_agent_binding` | `{ target, revokeKey?: true }` | `{ ok, restore:<restore 结果>, revokedKeyId?: string }` |
| **（v2）**`POST /api/unified-gateway/providers/oauth/start` · `start_provider_oauth` | `{ presetSlug? \| providerId?, authUrl?, tokenUrl?, clientId?, scopes? }` | `{ flowId, mode: "device" \| "pkce", authUrl?, userCode?, verificationUri?, interval, expiresAt }`（§13.3） |
| **（v2）**`GET /api/unified-gateway/providers/oauth/poll?flowId=` · `poll_provider_oauth` | — | `{ status: "pending" \| "ready" \| "error", provider?: ProviderView, error?: { code, message } }` |
| **（v2）**`POST /api/unified-gateway/providers/oauth/cancel` · `cancel_provider_oauth` | `{ flowId }` | `{ ok }` |

v2 对既有入参的扩展：`save_provider` 增 `authType?`（`api_key`/`oauth`）、`responsesBaseUrl?`、`dedicatedPort?: number | null`；`list_providers` 的 `ProviderView` 增 `kind`、`oauthAccount?`、`oauthExpiresAt?`、`dedicatedPort`、`dedicatedStatus`，并多返回 `platformProviders: [ProviderView]`（§13.2）；`list_agent_bindings` 的 `bindings[]` 增 `applied:{at, fields(脱敏)}` 与 `state` 增 `needs_reauth?` 外的 `drifted` 来源说明（§13.4）。

**现行绑定约束**（`agent_bindings.rs`、[接入写操作纪律](AGENT-WIRING.md#写操作纪律红线)）：

- `agent_bindings.json` 记录绑定意图，`state.json` 保存入口归属与首次基线。首次绑定前已存在的值要能恢复；换供应商、换模型或重新应用都不重置基线。客户端接入和 Agent 绑定不得互相接管，先由原入口还原或解绑。
- 列表实时校验：归属绑定的 `wired` → `applied`，`drifted` → `drift`，`not-wired` → `missing`；解析失败、校验异常、未知状态或另一入口的 `wired` → `error`，不沿用上次成功。列表读取异常可能显示空台账，空列表不是无绑定的证明；写前检查区分台账不存在与不可读、损坏。旧记录的未知 `origin` 不按自动默认项清理。
- 漂移后先核对配置与历史备份；「重新应用」不是强制覆盖。托管值被改、删除或首次基线不可靠时停止。`agent_bindings_unbind` 要求对应记录且还原明确返回 `restored: true` 才删记录；未接入或未确认还原不算幂等成功，保留已有记录与专用 Key。解绑核心只返回关联标识，不直接吊销。
- 配置写入与台账保存有先后顺序，不是跨目录原子提交。台账保存失败时配置可能已改变，先核对两边状态；备份和恢复材料只在本机私下核对，不附在反馈中。

`apply_agent_binding` 服务端流程（原规划，含下述 `clear_agent_binding`，非现行事务保证）：

```
1 校验：target ∈ BINDING_CLIENT_IDS；provider 存在；provider.enabled；
         model 非空且在 provider.models 里（否则 agent_binding_model_not_in_provider）；
         config.enabled == true（否则 agent_binding_gateway_disabled）
2 命名空间：若 provider.id 不在 config.namespaces → 追加并 save_with(registry)
3 专用 Key：
    · binding.key_id 命中且该 Key 仍 active → 改它的 namespaces=[provider.id]、models=[model]、client=target
    · 否则找「active 且 client==target 且 name 前缀为自动命名」——不找，直接新建：
      Key 名 `{target 显示名} · {provider.name}`，policy: namespaces=[provider.id], client=target, models=[model]；
      create 后立刻 save_plaintext（DP-6）
4 agent_wiring::plan() 预检（托管块冲突等）→ 有问题则 400 原样透出中文原因（不写任何东西）
5 agent_wiring::apply(target, WiringDesired{
     root_url: gateway root（来自 config.bind_addr/port；回环归一为 127.0.0.1）,
     base_url: root_url + "/v1", key: 专用 Key 明文, model: "{providerId}/{model}" })
   · 失败 → 若第 3 步新建了 Key：revoke + delete 回滚；若第 2 步改了 config：不变或回退（二选一，推荐回退）→ 400 原文
6 写 agent_bindings.json（upsert target 一条）→ 返回
```

`clear_agent_binding`：`agent_wiring::restore(target)` → 删绑定记录 → 若 `revokeKey !== false` 且该 Key 是自动命名的专用 Key → `revoke` + `delete`。

**错误码（稳定串，供前端/测试）**：`provider_id_invalid`、`provider_id_reserved`、`provider_id_conflict`、`provider_name_invalid`、`provider_base_url_required`、`provider_base_url_invalid`、`provider_url_insecure`、`provider_not_found`、`provider_disabled`、`provider_in_use`、`provider_endpoint_not_supported`、`provider_upstream_error`、`agent_binding_unknown_target`、`agent_binding_gateway_disabled`、`agent_binding_model_not_in_provider`、`agent_binding_apply_failed`。
**（v2 新增）**：`provider_readonly`（改/删 platform 投影）、`provider_platform_unavailable`（该平台无可用账号/未启用）、`provider_oauth_start_failed`、`provider_oauth_pending`、`provider_oauth_denied`、`provider_oauth_expired`、`provider_oauth_state_mismatch`、`provider_oauth_refresh_failed`、`provider_oauth_needs_reauth`、`provider_port_invalid`、`provider_port_in_use`、`provider_port_conflict`、`provider_preset_not_found`。

### 6.7 其它管理面联动

- `unified::admin::config_payload`(136)：`allNamespaces` 改由 registry 给（含 provider），`namespaceAccounts` 逐条 `account_count(spec)`；新增 `namespaceKinds: { id: { kind:"platform"|"external"|"provider", label, defaultOn, usable } }`（**只增不改**，前端据此分组渲染「供应商」）。
- `unified::admin::pool_overview_payload`(260)：`PoolGroup.target` 等由 `&'static str` → `String`；`group_pools` **跳过** `RelayTarget::Provider(_)`（供应商不走账号池，供应商分区自己展示）；`pool_target_of` 加 `Provider(id) => id.clone()`（穷举）。
- `server/api.rs` 保存 config 的 handler：用 registry 校验（`save_with`）。
- `api_unified_gateway_create_key` / `update_key_authorization`：`validate_authorization` 需要能见到 registry → 把 `validate_authorization` 加参数 `&NamespaceRegistry`（内部仍 `parse`）；既有「至少一条、biz_namespace 只能 wb-*」不变。
- `docs/README.md` / `UNIFIED-GATEWAY-ARCH.md` §2.7 命名空间清单：补充「+ 用户添加的 provider 命名空间（动态）」。

---

## 7. 前端设计

### 7.1 信息架构

统一网关子导航从 4 项 → **6 项**（`gateway-subnav.tsx` 58–96 与 `ApiServicePage.tsx` 的 `sub` 解析同步）：

| 位置 | id | 文案（zh / en） |
|:--|:--|:--|
| 概览 | `u-overview` | 概览 / Overview（不动） |
| **供应商**（新，放概览之后） | `u-providers` | 供应商 / Providers |
| **Agent 绑定**（新） | `u-agents` | Agent 绑定 / Agent bindings |
| 命名空间 | `u-namespaces` | 命名空间 / Namespaces（不动） |
| 密钥 | `u-keys` | 密钥 / Keys（不动） |
| 账号池 | `u-pool` | 账号池 / Account pool（不动） |

- `UnifiedGatewaySection` 联合类型加 `"providers" | "agents"`（`unified-gateway-view.tsx` 194）；`unifiedGateway.subnav.providers` / `.agents` 文案加进 `src/locales/domains/shell.zh.ts` / `shell.en.ts`（缺 en 回落 zh）。
- 新增两个组件文件：`src/components/gateway/providers-view.tsx`、`src/components/gateway/agent-bindings-view.tsx`；`unified-gateway-view.tsx` 的 `switch(section)` 加两臂。

### 7.2 供应商分区（`u-providers`）

- 页头：一句话说明 + 「添加供应商」主按钮。
- **供应商卡片**（每条一张，纵向列表）：名称 + 状态点（启用/停用） + 协议徽标（`OpenAI 兼容` / `Anthropic 兼容`，按填了哪条 URL 显示） + host 摘要 + Key 状态（`apiKeySet ? apiKeyHint : "未填写（无需 Key 的本机服务）"`） + 模型数（点击跳「编辑」） + 上次测通（`last_test`: 绿「可用 · 412ms」/ 红「失败：…」/ 灰「未测试」） + 启用 `Switch` + 行尾菜单（测试连接 / 刷新模型 / 编辑 / 删除）。
- **添加/编辑弹窗**（`Dialog`，两步）：
  1. **选预设**（仅「添加」）：按 `group` 分组的卡片网格（国内 / 聚合 / 本机 / 自定义），搜索框（`cmdk` 已有依赖）；每张卡 = 名称 + host。选中 → 进第 2 步并预填（预设的 `keysUrl` 给「去官网拿 Key」外链，用 `@tauri-apps/plugin-opener` / 现有外链组件）。（**v2**：改为搜索 + 按 `kind` 分组 + `regions` 下拉，76 条（含 38 个 region 项），见 §13.1 / §13.6）
  2. **表单**：展示名（必填）、`id`（添加时只读/自动，预设用预设 id；自定义给 slug 输入，规则提示）、Chat Base URL、Anthropic Base URL（至少一条；预设已填可改）、API Key（password 输入；编辑时占位「已保存 sk-••••1234，留空不改」+「清除」勾选）、模型清单（芯片/多行文本，手改；「从上游拉取」按钮 → 调 `refresh-models`，成功替换、失败 toast 原因不阻塞）、底部：`[ ] 保存并启用（加入统一网关命名空间）` 默认勾选、「保存」。
  - 保存后若带 key 且 `enableNamespace`：后端顺带尝试拉模型，返回 `modelsFetch`；UI：成功 toast「已添加 DeepSeek（12 个模型）」；失败 warning toast「已保存，但未能拉取模型：…，可手动添加或稍后重试」。
- **删除**：`delete` 返回 `impact` 非空 → 二次确认弹窗列出「将解绑：Claude Code；将吊销：Claude Code · DeepSeek（1 把 Key）；将从命名空间移除：deepseek」→ 确认后再调 `confirmCascade: true`；无影响则普通确认。
- **命名空间分区联动**：`u-namespaces` 分组列表新增「供应商」组（按 `namespaceKinds` 渲染：名称 = provider.name；账号数位置显示「已配置 / 已停用」；勾选开关照旧 → 就是 `config.namespaces`）。`NAMESPACE_META` 的手写镜像**只保留平台/外部**，provider 走 `namespaceKinds` 动态数据（`metaOf` 兜底已有「原样显示 id」）。
- **概览联动**：导语「接入说明」下增加一行 CTA：未加供应商时显示「想接自己的 API Key 供应商？→ 供应商」。

### 7.3 Agent 绑定分区（`u-agents`）

- 顶部提示条（按 `gateway.enabled`）：未启用统一网关 → 黄色提示「统一网关未启用，绑定前先在概览里启用并保存」（此状态下「应用」按钮禁用）。
- **4 行**（来源 `list_targets()` 的 4 目标，顺序固定）：
  ```
  ┌ 图标 | Claude Code  [已检测 · ~/.claude/settings.json]          ┐
  │ 当前：DeepSeek / deepseek-chat    状态：[已生效]  [漂移中]      │
  │ [供应商 ▾ DeepSeek] [模型 ▾ deepseek-chat]  [应用] [解绑]       │
  └──────────────────────────────────────────────────────────────────┘
  ```
  - 状态 chip：`已生效`（binding 有 + verify `wired` + 指纹等于当前 desired）/ `已漂移`（binding 有 + verify `drifted`）/ `需重写`（binding 有 + verify `not_wired`，如配置被删）/ `未绑定`（无记录 + verify 无托块）/ `未接管`（verify `not_wired` 但文件里有本工具的托块 — 罕见，提示「检测到既有托管块，重新应用或还原」）。
    - 严格判定「指纹等于当前 desired」：`verify` 只回 `status`；前端拿 `binding` 拼不出指纹 → **后端 `list_agent_bindings` 里给出 `state` 字段**（`bound | drifted | needs_apply | unbound`），前端只展示。
  - 「供应商 ▾」：`providers` 里 `enabled` 的；末尾分隔线 +「＋ 添加供应商…」（打开同一个添加弹窗，保存后回到本行并自动选中）。
  - 「模型 ▾」：该 provider 的 `models`（空 → 禁用 + 提示「该供应商还没有模型，去供应商里刷新」）。
  - 「应用」：调 `apply_agent_binding`；按钮 loading；成功后该行变「已生效」并 toast「Claude Code 已绑定 DeepSeek / deepseek-chat（写入 ~/.claude/settings.json；下次新会话生效）」；失败 toast 后端中文原文。
  - 「解绑」：确认弹窗（默认勾选「同时吊销专用密钥」）→ `clear_agent_binding`。
  - 已绑定的行：下拉框回填当前 binding 的 provider/model（可改后点「重新应用」= 同一 `apply`）。
- 空状态：`providers` 为空 → 整区空状态卡「还没有供应商。添加供应商后即可把 Agent 绑定到它。」+ 按钮。
- 漂移：原设计为 `state=drifted` 的行高亮并提供重新应用或解绑；现行约束见 §6.6，应先提示核对差异和历史备份，不承诺覆盖漂移（必要时列 `driftEntries` 的键名）。

### 7.4 i18n

- `shell.zh.ts` / `shell.en.ts`：`unifiedGateway.subnav.providers|agents`；
- 新域文件 `src/locales/domains/providers.zh.ts` / `providers.en.ts`（如页面文案量大则拆域，遵循「按域拆」约定）：键前缀 `unifiedProviders.*` / `unifiedAgents.*`。
- 错误文案：后端中文原文 + `errors.en.ts` 映射新错误码（若复用错误信封机制）。

### 7.5 原型先行（本仓约定）

`docs/prototype/provider-agent-binding.html` + `docs/prototype/verify-provider-agent-binding.cjs`（JSDOM 行为校验，≥ 12 条）：
1 添加供应商：预设卡 → 表单预填 → 保存并启用；2 自定义校验（至少一条 URL / http 非回环被拒）；3 拉模型失败不阻塞；4 删除有影响 → 影响清单 → 级联确认；5 命名空间分区出现「供应商」组；6 未启用统一网关时「应用」禁用；7 选 provider → 模型下拉联动；8 应用后行状态 → 已生效；9 漂移 → 已漂移 → 重新应用；10 解绑确认 + 吊销勾选；11 无供应商空状态；12 加供应商后自动回选到当前行。

> **已实现（2026-12-19，v2 原型）**：`node docs/prototype/verify-provider-agent-binding.cjs` → **24 项全过**（A–V 组：全量 76 预设浏览/搜索/分类 tab、预设添加 + 自动拉模型、5 条表单校验、regions 切换、endpoint 型预设、本机 ollama 拉取失败不阻塞、自定义 OAuth pending→denied→retry→ok、needs_reauth 重新授权、独立端口冲突与生效、测通回写、漂移差异与重新应用、绑定新建专用 Key、无模型禁用、解绑吊销、平台投影绑定自动启用命名空间、网关停用 banner、Agent 行内添加自动回选、删除级联、无影响删除、命名空间联动、重置演示数据）。原型对 id 去重的口径：被已有 id 严格包含前缀（`deep` vs `deepseek`）拒绝；`deepseek-2` / `ollama-2` 这类「已有 id + 后缀」因模型分隔符是 `/` 语义无歧义，允许 —— 落地时 §4.3 的「互为前缀」按此方向收紧（只禁候选是已有 id 前缀）。

---

## 8. 迁移与兼容

| 面 | 影响 | 处置 |
|:--|:--|:--|
| 老用户升级（`providers.json` 不存在） | `load_providers()` → 空表 → `NamespaceRegistry` = 静态 7 条 | 行为与今天 100% 一致；`all_specs()` 7 条断言的**数值**不变（`id` 字段换成 `Cow` 后，取值写法改成 `spec.id.as_ref()`，断言本身不删不改语义） |
| `gateway_unified.json` 里已有的 `namespaces` | 全为静态 id | 不需要迁移；`validate_with` 全过 |
| 降级回旧版 | 旧版 `validate()` 不认 provider id：`namespaces` 里有 provider id → 保存配置报「不在册」；请求侧 `guard_namespace` 里 `split()` 认不出 provider 前缀 → 400 `namespace_prefix_required`（不会把 `deepseek/xxx` 当模型名发给上游）| 文档（release notes / 本文）写明：降级前先在「供应商」里删掉所有供应商（或手改 `gateway_unified.json` 去掉其 id）。**读取不崩**（`load()` 不 validate）|
| 备份 / 导出 | `providers.json` **不在** `SCOPES`/`managed_backup_files` 里（与 `gateway_unified*` 现状一致）| 是否纳入见 §12 拍板 7；若要纳入：`api_key` 必须加进 `CREDENTIAL_KEYS`，`includesCredentials=false` 的导出文本搜索必须 0 命中（`backup.rs` 已有同款可证伪断言）|
| `check-api-contract` | 新命令需 5 处同步；只读命令要进 `DEMO_READ_COMMANDS` + `screenshot-demo.ts` | 落地时跑 `npm run check:api`；给 `list_providers` / `list_agent_bindings` 在 demo 中返回空/示例 |
| 测试断言 | 新增 `NamespaceRegistry` 用例；`gateway_namespace` 既有 7 条断言的**数值口径不变**（`all_specs()` 仍是静态 7 条；仅 `id` 字段的取值写法随 `Cow` 调整）| 若真改了 `all_specs()` 的返回内容，必须按注释「同步更新本断言」|
| 前端 `NAMESPACE_META` | 只保留平台 7 条手写镜像 | provider 条目由 `config_payload.namespaceKinds` 驱动，不再扩手写表（避免第二份镜像）|
| 已有 `agent_wiring` 用户 | 状态文件不动；未绑定时「Agent 绑定」行显示「未绑定」 | 既有「接入向导」保留（手动场景：自定义 key/模型/临时测通），绑定面板是它的上层快捷方式；两者共用同一份 `agent_wiring` 状态，不会打架 |
| 模型名歧义 | Key 的 `models` 白名单比**裸名**（既有语义）| 专用 Key `namespaces=[provider]` 已消歧；通用 Key 若同时授权 `wb-cn` 与 `deepseek` 且有同名裸模型，两者都放行 —— 与今天多命名空间 Key 的语义一致，不新增歧义 |

---

## 9. 实施计划（分阶段、可独立验收）

| 阶段 | 内容 | 主要文件 | 估时 | 验收 |
|:--|:--|:--|:--|:--|
| **P0** | 本文评审 + 拍板 8 项 | 本文件 | — | 拍板项有结论 |
| **P1 核心通路**（后端可 curl 跑通，不依赖 UI） | ① `core::modules::providers`（类型/存储/预设/校验/掩码 + 单测）；② `gateway_namespace` 动态化（`Cow` + `Provider` 变体 + `NamespaceRegistry`）；③ `unified::config` / `apikey::validate_authorization` 走 registry；④ `unified/routes` 接入 registry + `collect_namespace_models` provider 分支；⑤ 新 `providers/relay.rs`（三协议矩阵 + 记账 + 错误）；⑥ `probe_provider` / `fetch_provider_models`；⑦ `server/api.rs` 8 条路由 + `api.ts` `call()/ROUTES`（先不做 UI） | 上述 ⑥ 个 crate 文件 + `api.rs` + `src/lib/api/gateway.ts` | 2.5–3.5 人日 | 单测全绿且 `all_specs()` 旧断言不变；curl 用 `deepseek/deepseek-chat` 走通 chat / messages / responses 三入口；`/v1/models` 出现 `deepseek/…`；Key 授权 `deepseek` 后可用，未授权 403 `namespace_forbidden` |
| **P2 供应商 UI** | 原型 html + verify cjs → `providers-view.tsx`（列表/弹窗/删除级联/测通/刷新）→ 子导航 + `u-namespaces` 供应商组 + 概览 CTA → i18n → Tauri 命令 5 处同步 → `check:api` | `src/components/gateway/*`、`gateway-subnav.tsx`、`ApiServicePage.tsx`、`locales/domains/*`、`src-tauri/*`、`docs/prototype/*` | 1.5–2 人日 | 原型校验过；`npm run build` 全绿；手动：添加/编辑/停用/删除/测通/刷新模型/勾选命名空间 |
| **P3 Agent 绑定** | ① `core::modules::agent_bindings`（存储 + 状态推导）；② admin 层 `list/apply/clear`（专用 Key / 命名空间 / plan-预检 / apply / 回滚 / 级联）；③ 8 条 API 的 UI 侧 + `agent-bindings-view.tsx`；④ 解绑/漂移/重绑交互 | `core/agent_bindings.rs`、`gateway/unified/mod.rs`、`server/api.rs`、`src-tauri/*`、`src/components/gateway/agent-bindings-view.tsx`、`src/lib/api/gateway.ts` | 1.5–2 人日 | 4 个目标 apply → verify=`wired`；手改配置 → `drifted` → 重新应用回 `wired`；解绑 → `restore` 后配置恢复原样 + 专用 Key 吊销；未启用网关/模型不在清单/停用 provider 的 400 文案都对 |
| **P4 收口** | 回归（既有 4 目标 wiring / 统一入口现状 / `unified-gateway-view` 快照）+ i18n 全量 + README/spec 索引 + release notes 草稿 +（可选）把绑定记录接入 WP-F F1 Profiles | docs、测试 | 0.5–1 人日 | 全量 `npm run build` + cargo test 绿；文档索引已更新 |
| **P5a 全量预设 + 平台投影（v2 照搬）** | `provider-presets.json` 生成脚本（从 magpie `presets.go` 导出）+ 资源加载 + `regions/only/静态候选模型/responses_base_url` + 预设选择器搜索/分组；`platform` 投影（供应商列表只读段 + Agent 绑定可选 platform 命名空间） | `resources/provider-presets.json`、`core/modules/providers/presets.rs`、`providers-view.tsx`、`agent-bindings-view.tsx`、`relay.rs`（responses 直通） | 1.5–2.5 人日 | 76 条预设可搜可选、选 region 预填；`only` 过滤；`platform` 投影可被绑定到 `wb-cn/{model}`；responses 直通 smoke 通过 |
| **P5b OAuth 框架 + 自定义 OAuth（v2 照搬）** | `providers::oauth`（device code + PKCE 回环状态机、token 存取/脱敏、自动续期 single-flight）+ 3 条 API + 弹窗（显示 userCode/打开浏览器/轮询）+ 自定义 OAuth 表单；内置订阅模板接口就位（具体家另立项） | `core/modules/providers/oauth.rs`、`gateway/providers/oauth.rs`、`server/api.rs`、`providers-view.tsx` | 2–3 人日 | mock OAuth server：device 与 pkce 两流程拿到 token 并拉模型；过期 → 自动 refresh 后请求成功；401 → 刷新重试一次；refresh 失败 → `needs_reauth` 红点 |
| **P5c `applied.json` + 独立端口（v2 照搬）** | `agent_applied.json` ↔ `agent_wiring` 双写 + 漂移口径；`DedicatedPortManager`（拉起/停/冲突检测）+ 独立端口 Router（裸名/前后缀模型 + 统一 Key 校验） | `core/modules/agent_bindings.rs`、`gateway/providers/dedicated.rs`、`providers-view.tsx` | 1.5–2 人日 | 手改配置 → `drifted`；独立端口 `/v1/models` 只列该 provider 裸名；Key 未授权 → 403；端口冲突报 `provider_port_conflict` 不影响其他 provider |

**v2 合计**：P1–P4（6–9）+ P5a–c（5–7.5）≈ **11–16 人日**（不含外部订阅适配器，每家 3–5 人日另立项，§13.2）。

**依赖**：P1 的前 4 步是一个整体（改 `NamespaceSpec` 类型会一次性红一片 → 编译器逐处修）。建议由一人做 P1，避免并行改同 5 个文件。P2 可在 P1 后并行做原型；P3 依赖 P1（专用 Key / registry）。

**与既有路线的关系**：本方案是 WP-F（Agent Wiring 2.0）的前置：F1 Profiles 里「Key 绑定（client / model_plan / models）」正好复用专用 Key；F1 的 `profiles.json` 可在本绑定记录之上做命名方案，不冲突。

---

## 10. 测试与验收矩阵

### 10.1 后端单测（`cargo test`）

| 模块 | 用例（≥） |
|:--|:--|
| `providers` | id 合法/非法/保留/前缀冲突/重名；name/URL/key/models 校验；`mask_api_key`；`providers.json` 读写往返 + 缺字段容错；预设表每条至少一条 URL 且 id 唯一 |
| `gateway_namespace` | 零 provider = 旧表；1 provider：parse/split(含嵌套 `/`)/relay_target_of/account_count/default_on=false；前缀互斥；既有 7 条断言保持绿 |
| `unified::config` | `validate_with` 收 provider id、拒未知；`enabled_namespaces_with` 只列列出项 + 空列表回落默认（不含 provider）；`usable_namespaces_with` 跳过 disabled provider |
| `unified::routes` | guarded：provider 未启用/未授权/已停用；`build_models_response` 前缀 `deepseek/model` 单层；`collect_namespace_models` provider 段（fetched → live；手工 → builtin + note；空 → unavailable） |
| `providers::relay` | 本地 mock 上游（axum `TcpListener`）：chat 直通（含流式 SSE 原样透传）；messages→chat 转换 + 流式回 Anthropic SSE；responses→chat 转换；仅 anthropic 地址时 messages 直通、chat 返回 `provider_endpoint_not_supported`；上游 401/429 透传；超额 Key → 429 `key_quota_exceeded` 且不请求上游；`record_tokens` 记账；不跟随跨主机 302 |
| `providers::{probe,fetch}` | 200 解析（OpenAI 形 / Anthropic 形 / 怪形）；401 → 文案；超时；空清单 |
| `agent_bindings` | 状态推导五态；apply 全流程（mock agent_wiring 的 base 目录）；重绑不换 token；失败回滚（key 删除 / config 回退）；clear；gateway disabled 拒绝；级联删除（解绑 + 吊销 + 摘 namespace） |

### 10.2 前端

- `npm run test:unit`（vitest）：新组件纯函数（id slug 规则、provider→模型联动、状态 chip 映射、删除影响文案）逐条。
- `npm run check:api`（5 处一致）+ `check:scope` 等既有门禁全绿。
- 原型：`node docs/prototype/verify-provider-agent-binding.cjs` ≥ 12 条全过。

### 10.3 手工 E2E（真实 key）

```powershell
# 1 添加供应商（或 UI）→ 启用 → 拉模型
curl -s http://127.0.0.1:<port>/api/unified-gateway/providers
# 2 未授权 Key 打 provider 命名空间 → 403 namespace_forbidden
# 3 授权后：
curl -s http://127.0.0.1:<port>/v1/models -H "Authorization: Bearer sk-uni-…"
curl -s http://127.0.0.1:<port>/v1/chat/completions -H "Authorization: Bearer sk-uni-…" `
  -H "content-type: application/json" -d '{\"model\":\"deepseek/deepseek-chat\",\"messages\":[{\"role\":\"user\",\"content\":\"ping\"}]}'
# 4 Claude Code 绑定后：~/.claude/settings.json 的 env.ANTHROPIC_MODEL == "deepseek/deepseek-chat"
#   起一个 claude 会话能通；手改托管模型 → 显示漂移 → 重绑和解绑均停止，记录保留
# 5 无冲突时解绑 → 比对首次绑定前的托管字段值及有无，保留兼容的其它字段，不比较排版
```

### 10.4 兼容回归

- 既有 7 条命名空间 `/v1/models` 输出逐字段不变（快照）；WB/Trae/Qoder/豆包 各 1 条冒烟请求通过。
- 既有 `agent-wiring-guide.tsx` 的手动接入流程（4 目标 plan/apply/verify/restore）不退化。

---

## 11. 风险与红线

| 风险 | 处置 |
|:--|:--|
| **SSRF / 凭据外泄**：Provider 的 base URL 是用户可填的 | 仅本机应用、用户自填；但代码层仍守：非回环必须 `https`；URL 不许带 `user:pass@`；**不跟随跨主机重定向**；`Authorization`/`x-api-key` 只发给 provider 自身 origin，不转发入站头；日志 / 错误文案 / 列表一律脱敏（`mask_api_key`），`public_view` 不出明文 |
| **明文 Key 落盘**（`providers.json`、专用 Key 的 `plaintext`） | 与现有 `gateway_unified_keys.json` 的 `plaintext` 同口径（本机私有目录）；不进备份导出（或按 `CREDENTIAL_KEYS` 剥离）；文档明示；不做「假加密」|
| **改坏既有静态命名空间** | `all_specs()` 签名/内容不动（只给 `NamespaceSpec` 换 id 类型）；既有 7 条断言的数值不变（仅取值写法随 `Cow` 调整）；`relay_target_of` 穷举无 `_`；新增 `all_specs_with_providers(&[]) == all_specs()` 等价断言 |
| **降级兼容** | 旧版读 `namespaces` 含 provider id：请求 400（不会误把前缀发给上游）；保存配置报「不在册」。写进 release notes「降级前先删供应商」 |
| **协议转换失真**（messages/responses → chat） | 不是新代码：直接复用 WB/Qoder 在用、已有 golden/回归的 `protocol::*`；只支持「chat 上游」这一条被验证过的方向；只有 anthropic 时 chat 入口显式 400，不硬转 |
| **供应商上游 4xx 被当成我方错误** | 透传上游 status + 精简 message（`provider_upstream_error`），不吞 401/429；余额不足等用户能直接看到原文 |
| **配额记账漏/重** | 与 External 分支同一位置、同一函数 `actor.check_quota_and_count` 判一次；token 记账用既有 `usage_total_*` 从响应/SSE 尾取 |
| **模型清单过期 / 拉取失败** | 不内置模型清单；拉取失败不阻塞保存；空清单 UI 禁用「应用」并给「刷新模型」出口 |
| **多一个文件的手动编辑损坏** | 坏 `providers.json` → 空表（`eprintln` 说明，不崩）；写用 `atomic_write`；`#[serde(default)]` 容错 |
| **大清单 / 长响应** | models ≤ 500 条；provider 错误文案截断 ≤ 200 字 |
| **合规（v2 已按用户拍板「照搬」改写）** | 照搬订阅型 provider 与 OAuth：`platform` 投影只读本仓自己的账号池，无新增合规面；**外部订阅适配器 / 内置 OAuth 预设属 opt-in**，启用前 UI 明示「非官方接口，账号/封禁风险自担」。与 `NEXT-DIRECTIONS §6`（G14 antigravity 下架先例）的张力如实记录于 §13.0 —— 用户 2026-12-19 明确拍板照搬；如需回退，只摘适配器/预设即可，不动 provider 核心 |

---

## 12. 待拍板（请逐条给结论）

> **v2 更新（2026-12-19）**：用户已对边界项拍板「**可以照搬**」→ 下列 **#1**（预设范围 → 全量 76 条，§13.1）与 **#7**（备份口径 → 另含 `oauth` token 与 `agent_applied.json`，§13.8）被改写；**#2–#6、#8 仍待拍板**；v2 新增拍板项见 §13.8。

1. **预设首批**：7 厂商（DeepSeek / Kimi / 智谱 GLM / MiniMax / 通义千问 / 硅基流动 / OpenRouter）+ 本机 Ollama + 自定义（OpenAI / Anthropic 兼容）= 9 条，够不够？要不要加 OpenAI / Anthropic 官方？（建议：**不加**，它们是「自定义」的特例，地址一行而已。**v2 已被「照搬」覆盖 → 全量 76 条，见 §13.1**）
2. **「保存并启用」**：添加供应商时默认勾选「加入统一网关命名空间」？（建议：**是**，默认勾选、可取消。）
3. **专用 Key**：每个 Agent 自动建一把 `{Agent} · {Provider}` 的专用 Key，并**自动保存明文**以支持一键重写/验证（和现有「保存到本软件」同口径）——接受吗？（建议：**接受**。）
4. **解绑是否连带吊销专用 Key**：默认勾选「同时吊销」？（建议：**是**。）
5. **删除供应商**：级联（解绑 → 吊销受影响 Key → 移出命名空间 → 删）+ 二次确认列出影响，还是阻塞式？（建议：**级联**。）
6. **统一网关未启用时**：拒绝「应用绑定」并引导先去启用（而不是自动帮用户开网关）？（建议：**拒绝 + 引导**。）
7. **`providers.json` 纳入备份导出**吗？（建议：**不纳入**默认导出；如要纳入，`api_key` 必须进 `CREDENTIAL_KEYS` 并在无凭据导出里 0 命中。**v2**：另含 `oauth.access_token / refresh_token` 与 `agent_applied.json` 的 `fields` → 口径见 §13.8）
8. **非回环地址的 `http://`**：默认拒绝（仅回环允许 http）？（建议：**是**；局域网 vLLM 类用户可把地址写成 https 反代或把服务绑回环。）

---

## 13. v2 增补：照搬 magpie 的 5 项（2026-12-19 用户拍板「可以照搬」）

### 13.0 决策记录与依据

- **用户指示**：「可以照搬」——针对 v1 列出的 5 条「不照搬」（70+ 预设、订阅客户端包装成 provider、OAuth、`applied.json` 第二真源、多端口）。
- **magpie 许可**：**MIT**（`LICENSE`：Copyright (c) 2026 yetone）。照搬预设数据 / signin 参数须在仓库 `THIRD_PARTY_NOTICES.md`（或既有第三方声明文件）写明 magpie、MIT 全文、派生来源（`internal/provider/presets.go` @ `<commit>`）；生成脚本把 commit hash 写进产物头部。
- **与既有红线的张力（如实记录）**：`docs/specs/NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md` §6 曾把「读取客户端登录态自动扩池、模拟桌面客户端类 provider」列为凭据红线 + 合规红线（G14 antigravity 下架先例）；`UNIFIED-GATEWAY-ARCH.md` §11 D 写「新平台默认不单独开端口」。本文件 v2 按用户拍板**放开**这两处：建议在对应 spec 里加一行「例外：见 PROVIDER-AND-AGENT-BINDING §13」，并保留可摘除的增量（预设表、适配器、独立端口都是可回退模块）。
- **覆盖关系**：本节优先于 §1–§12 的冲突条款（已在冲突段落就地标 `v2→§13`）。

### 13.1 全量预设（照搬 `presets.go`）

**来源与体量**：`internal/provider/presets.go` 的 `var presets = []PresetDef{…}`，2026-12-19 实测 **76 条顶层 `PresetDef`**；`Kind` 四类：`vendor`（厂商）/ `relay`（聚合/中转）/ `local`（本机）/ `remote`（另一台电脑的 magpie）。部分预设带 `Regions []Region`（多区域/多套餐：如 `moonshot-cn` vs `moonshot`、智谱 pay-as-you-go vs coding plan、火山 coding plan 等）以及 `KeyPlans`（套餐 Key 只配对应套餐地址）、`SplitAccounts`（地区账号不互通）语义。

**落盘形态（数据与代码分离）**：
- 新资源文件 `crates/buddy-switch-core/resources/provider-presets.json`（随 git 提交；运行时 `include_str!` + `OnceLock` 解析，不联网）；头部带 `"_source": {"repo":"yetone/magpie","file":"internal/provider/presets.go","commit":"<sha>","license":"MIT","copyright":"Copyright (c) 2026 yetone"}`。
- 生成脚本 `scripts/gen-provider-presets.cjs`：输入 magpie 检出目录的 `presets.go` → 输出 JSON（Go 字段 → snake_case 映射写在脚本里；脚本只需括号配平 + 字面量解析，自带 fixture 断言「输出 = 76 条」）。升级 = 重跑脚本 + diff。
- Rust 侧：`providers::presets::load() -> &'static [ProviderPreset]`（坏 JSON → 空预设表 + eprintln，不崩）。

**取用字段（BS 用得到的）**：

| 字段（magpie `PresetDef` / `Region`） | BS `ProviderPreset` | 用法 |
|:--|:--|:--|
| `ID`（注意：region 上多处是常量 `"api"`，不唯一） | `id`（vendor 级） | 生成 provider 默认 slug：`slug(vendor.id)`，冲突追加 `-api` / `-2`（§4.3 第 4 条） |
| `Name / Short / Note` | `name / short / note` | 预设卡与表单副文案 |
| `Icon` | `icon` | 图标名（无 → 首字母色块） |
| `Kind` | `kind ∈ vendor\|relay\|local\|remote` | 选择器分组 + 「本机」「远程」徽标 |
| `Chat / Responses / Anthropic` | `chat_base_url / responses_base_url / anthropic_base_url` | 预填；至少一条 |
| `Website / KeysURL` | `website / keys_url` | 「去官网拿 Key」外链 |
| `NoKey / KeyHint` | `no_key / key_hint` | 本机服务 Key 可空；输入框 placeholder |
| `Regions[] {ID, Name, Chat, Responses, Anthropic, Models, KeysURL, Website, Only}`、`RegionLabel` | `regions[] / region_label` | 表单下拉；选中即换三地址与候选模型 |
| `SplitAccounts` | `split_accounts` | 下拉旁注「不同地区账号不互通，按账号所在区选」 |
| `KeyPlans` | `key_plans` | 提示「套餐 Key 只能配对应套餐地址」 |
| `Only` | `only` | 拉取模型后按前缀过滤（套餐专属前缀） |
| `Models[]`（含 `region.models`） | `models[]` | 静态候选模型（预填；`models_source="preset"`） |
| `Endpoint / EndpointHint / EndpointNeeded` | `endpoint / endpoint_hint / endpoint_needed` | Azure 类「你自己资源的地址」：不预填 URL，按 hint 让用户填 |
| （v2 新增）OAuth 模板 | `oauth?: { flow, client_id, authorize_url, token_url, device_url?, scopes }` | §13.3（仅 `oauth` 型预设） |

**明确不取用**（脚本丢弃，不落 JSON）：`Decide`（决策 API）、`Catalog`（models.dev 目录，及 `Facts / Hosts / NoList`）、`Sponsored / SiteHost`、`HeaderHints`、非聊天模型字段（`Embeddings / Rerankers / Drawers / Videos / Speakers / Transcribers / Searches`）——留作以后「模型信息 / 多模态」增强。

**预设选择器（前端）**：搜索框（名称 / id / host 子串）+ 分组 Tab：`厂商 / 聚合 / 本机 / 远程 / 自定义`；`Kind=local` 卡片带「本机 · 可免 Key」徽标；选中带 `regions` 的预设 → 第 2 步表单顶部出现 `RegionLabel` 下拉。

**行为不变的部分**：保存后仍自动拉模型（成功覆盖 `models_source="fetched"`，再按 `only` 过滤）；失败保留静态候选 + warning；空候选时供应商卡给「刷新模型」。

### 13.2 把订阅客户端 / 平台账号池包装成 provider（照搬）

**形态**：provider 记录增 `kind ∈ api_key | oauth | platform`（§5.1 已加字段）。三种来源进同一个「供应商」列表、同一套「Agent 绑定」选择器。

| kind | 是什么 | 存哪 | 可编辑 | 模型来源 |
|:--|:--|:--|:--|:--|
| `api_key` | v1 主体：手填 Key + 地址 | `providers.json` | ✅（含独立端口） | 拉取 / 手工 / 预设候选 |
| `oauth` | OAuth 授权拿 token（§13.3）：自定义 OAuth 或内置订阅模板 | `providers.json`（含 `oauth` 对象） | ✅ | 拉取 / 手工 |
| `platform` | **既有平台账号池的只读投影**：`wb-cn / wb-global / trae-cn / trae-global / qoder-cn / qoder-global / doubao` | **不落** `providers.json`；读时由 `providers::list_all()` 合成 `ProviderView{kind:"platform", readOnly:true, …}` | ❌（只读；启停/账号管理走「命名空间」「账号池」分区） | 该命名空间的 `collect_namespace_models`（动态，带账号可用性） |

- **API**：`GET /api/unified-gateway/providers` 返回 `{ providers:[api_key/oauth], platformProviders:[platform], presets }`（推荐分字段，前端两段列表不混排序）。`save_provider` / `delete_provider` 对 `platform` id → 400 `provider_readonly`。
- **Agent 绑定**：`apply_agent_binding` 的 `providerId` 接受 `platform` 命名空间 —— 校验从「provider 存在且 enabled」改为「`registry.parse(providerId)` 存在且 `account_count>0`（否则 400 `provider_platform_unavailable`，文案『该平台暂无可用账号，请先到账号页登录』）」；`model` 非空即可（平台模型目录动态，白名单交给请求期 `model_allowed` 兜底）；命名空间未启用则自动追加；专用 Key `namespaces=[wb-cn]`；wiring model = `wb-cn/{model}`；**其余步骤与 §6.6 完全相同**。
- **为什么这就是「照搬订阅客户端包装」**：magpie 的 `workbuddy / trae-cn / codex / claude …` 是「用已登录的订阅账号反代出 OpenAI/Anthropic 兼容 API」；本仓既有平台（WorkBuddy / Trae / Qoder / 豆包）就是这类东西，只是账号池 / session 刷新 / 独立网关已经在内 —— v2 只是把它**投影成 provider**，让「供应商 → Agent 绑定」里能选到它。
- **外部订阅型 provider（本仓尚无账号体系的：Codex/ChatGPT、Claude Pro/Max、GitHub Copilot、Cursor、Kiro、Mistral…）**：定义 **Provider 适配插件**接口（`providers::adapter`），不硬编码进核心：

  ```rust
  pub trait ProviderAdapter: Send + Sync {
      fn id(&self) -> &'static str;                         // 预设 slug
      fn signin(&self, flow: &mut OAuthFlow) -> Result<(), String>;   // 复用 §13.3 device / pkce 状态机
      fn list_models(&self, cred: &OAuthToken) -> Result<Vec<String>, String>;
      fn relay(&self, cred: &OAuthToken, req: ProviderRequest) -> ...; // 私有协议 / 改头 / 直连
      fn refresh(&self, cred: &OAuthToken) -> Result<OAuthToken, String>; // 可选，默认标准 OAuth refresh
  }
  ```

  每家 = 一个模块（照 magpie 的 `codex*.go` / `claude_signin.go` / `copilot_signin.go` / `mistral_signin.go` / `pi_login.go` 移植参数与流程），**按家立项，每家 3–5 人日**，且需逐家验证上游稳定性与合规（opt-in + UI 风险提示）。本期只落接口 + 注册表（空注册表时行为 = v1）+ 「带 `oauth` 的自定义供应商」。
- **合规处置**：platform 投影 = 本仓账号自有数据，无新增面；外部适配器 = opt-in（默认不注册），首次启用弹确认「非官方接口，账号风险自担」。

### 13.3 OAuth（照搬）

**数据（§5.1 已加字段）**：

```jsonc
"auth_type": "oauth",
"oauth": {
  "access_token": "…", "refresh_token": "…", "expires_at": 1766103600000,
  "token_type": "Bearer", "scope": "…", "account": "user@example.com",
  "client_id": "…", "authorize_url": "…", "token_url": "…", "device_url": "…",
  "flow": "pkce" | "device"
}
```

- 落盘口径同 `api_key`（`providers.json`，0600 + `atomic_write`）；`public_view` / 列表 / 日志**永不出 token**，只回 `oauthAccount`、`oauthExpiresAt`、`oauthState: ok | needs_reauth`。

**通用状态机（`gateway::providers::oauth`）**：
- 两种 flow：
  - `device_code`（照 `codex_device_signin.go` 等）：`POST {device_url}` → `{device_code, user_code, verification_uri, interval, expires_in}` → 按 `interval` 轮询 `{token_url}`（`grant_type=urn:ietf:params:oauth:grant-type:device_code`）→ token / `authorization_pending` / `slow_down` / `expired_token` / `access_denied`。
  - `pkce_loopback`（照 `claude_signin.go` / `copilot_signin.go` 等）：生成 `code_verifier`（S256）与随机 `state` → 起 `127.0.0.1:0` 临时监听 `/callback` → 拼 `authorize_url` → 前端开浏览器 → 校验 `state` → `POST {token_url}` 换 token → 关监听。
- 进程内 `OAuthFlowRegistry`：`flowId = uuid`；TTL 10 分钟；并发上限 4；`start` 返回 `{flowId, mode, authUrl?, userCode?, verificationUri?, interval, expiresAt}`；`poll` 返回 `pending | ready | error`；`cancel` 关监听并清条目。**只允许回环监听，不外露端口**。
- **续期 `ensure_fresh(provider)`**：`now + 60_000 >= expires_at` → `POST {token_url}`（`grant_type=refresh_token`）；per-provider 单飞；成功后写回 `providers.json`；失败 → 置 `oauthState = needs_reauth` 并返回 `provider_oauth_refresh_failed`。relay 侧：发请求前调 `ensure_fresh`；上游 401 → 强制刷新后**重试一次**；仍 401 → 透传上游错误。
- **范围**：
  1. 通用 OAuth 通路 + **「自定义 OAuth 供应商」表单**（填 authorize / token / device 地址、client_id、scopes、是否 PKCE；保存前点「登录授权」走 `oauth/start` → `oauth/poll`）→ 任意标准 OAuth 2.0 端点可用；
  2. 内置 OAuth 预设模板（照 magpie 各家 signin 的 client_id / 端点 / scopes）随 §13.2 的适配器逐家提供，不在本期硬编码。
- **安全**：PKCE S256；`state` 常量时间比较；回调只接受一次；打开授权 URL 用 `@tauri-apps/plugin-opener` 且只允许 `https`（回环 http 除外）；审计日志只记 `providerId` + 结果，不记 code / token。

### 13.4 `applied.json`（照搬）

**文件**：`~/.buddy-switch/agent_applied.json`（0600、`atomic_write`；路径 helper `core::modules::config::agent_applied_file()`）。

**结构（照 magpie `internal/agent/applied.go` 的 `{at, fields, kept}` 语义 + BS 绑定键）**：

```jsonc
{
  "version": 1,
  "applied": {
    "claude-code": {
      "at": "2026-12-19T10:00:00+08:00",       // 照 magpie：ISO 时间
      "provider_id": "deepseek",
      "model": "deepseek-chat",
      "model_id": "deepseek/deepseek-chat",
      "base_url": "http://127.0.0.1:5790/v1",
      "key_id": "k-uni-…",
      "fields": {                                // 实际写进 Agent 配置的 字段键 → 值
        "ANTHROPIC_BASE_URL": "http://127.0.0.1:5790/v1",
        "ANTHROPIC_AUTH_TOKEN": "sk-uni-…",
        "ANTHROPIC_MODEL": "deepseek/deepseek-chat"
      },
      "kept": false                              // 照 magpie：用户选择「保留当前配置」时置 true
    }
  }
}
```

- **写入时机**：`apply_agent_binding` 成功（`agent_wiring::apply` 返回后）写 applied；`clear_agent_binding` 成功（`restore` 后）与 `delete_provider` 级联里删该键。**与 `agent_wiring/<target>/state.json` 同一临界区双写**（先 state —— 既有 `apply` 内部；再 applied；applied 写失败 → warning + 返回 `appliedWriteFailed: true`，不回滚已生效配置）。
- **漂移判定（v2 口径，扩展 DP-8）**：
  - `unbound`：applied 无记录 且 `verify == not_wired`；
  - `needs_apply`：applied 有记录，但配置里托管块/托管键缺失（`verify == not_wired`）；
  - `drifted`：读回配置里 applied.fields 任一键 ≠ 记录值，**或** `verify == drifted`（fingerprint 不符）；
  - `wired`：两者一致；
  - `parse_failed`：透传 `agent_wiring`。
  - 一致性仲裁：**以回读配置为准**（applied 是「我以为写了什么」的期望快照，不是真源）；两者打架时必为 `drifted` / `needs_apply`，UI 给「重新应用」。
- **出参脱敏**：`fields` 里键名含 `TOKEN|KEY|SECRET`（不分大小写）的值 → 掩码（前 6 + `…` + 后 4）；磁盘保留原值（漂移比较与「重新应用」要用）。`CREDENTIAL_KEYS`（`backup.rs`）新增：`api_key`、`oauth`、`fields`（map 类型 → 导出剥离要递归按子键名判，不能只匹配顶层键）。

### 13.5 多端口（照搬）

**定位**：统一网关仍是**默认唯一入口**（DP-1 不变）；「独立端口」是每个 `api_key` / `oauth` provider 的 **opt-in** 第二入口，解决「客户端只认裸模型名、不认 `{provider}/` 前缀」的场景（Cursor / Cline / ChatBox 等）。`platform` 类型不开独立端口（已有平台独立网关 + 统一入口）。

**数据**：provider 字段 `dedicated_port: Option<u16>`（`null` = 关；1024–65535），随 `save_provider` 的 `dedicatedPort` 写/清。

**监听器 `gateway::providers::dedicated`**：
- `DedicatedPortManager{ handles: Mutex<HashMap<providerId, DedicatedHandle>> }`，`DedicatedHandle{ port, shutdown: oneshot::Sender }`；`sync_all(&providers)` 在启动时 + 每次 provider save/delete 后调用：新增/变更的 `enabled && dedicated_port.is_some()` 起监听，移除的 shutdown，只改 name/models 不重启。
- **不依赖** `gateway_unified.enabled`（独立端口是 provider 的入口）；只依赖 `provider.enabled`。
- Router（单 provider）：`/v1/models`、`/v1/chat/completions`、`/v1/messages`、`/v1/responses`、`/health`。内部直接构造该 provider 的 `RelayCtx` 调 `providers::relay::relay_provider`（复用 §6.5 三协议矩阵 / 记账 / 错误映射），**不走** `guard_namespace` 的命名空间分派。
- **鉴权不变**：`Authorization: Bearer sk-uni-…` 或 `x-api-key` → `apikey::validate_authorization`（Key 必须授权该 provider 命名空间，否则 403 `namespace_forbidden`）→ `check_quota_and_count` 同统一入口。**不新增密钥体系**。
- **模型名**：`/v1/models` 的 `data[].id` 用**裸名**（`deepseek-chat`），`owned_by = providerId`；请求 `model` 接受裸名或 `{providerId}/{bare}`；其它前缀/未知模型 → 400 `provider_model_not_found`。`/v1/responses` 按 §13.1 的 `responses_base_url` 规则走。
- 绑定：`127.0.0.1:{port}`（只回环，不提供非回环选项）。
- **端口校验**：`provider_port_invalid`（<1024 / >65535 / 0）；保存时预检冲突 → `provider_port_conflict`（与统一网关 `port`、其它 provider `dedicated_port`、平台独立网关端口冲突）；启动 bind 失败 → `provider_port_in_use`：记 `lastPortError`，该 provider 独立端口不启动，**不影响**其它 provider 与统一入口，UI 红点提示。
- **API**：并入 `save_provider`（`dedicatedPort`）；`list_providers` 回 `dedicatedPort` + `dedicatedStatus:{running, error?}`；新增 `POST /api/unified-gateway/providers/dedicated/restart`（`{id}`，可选，先留）。
- **UI**：provider 卡片副行「独立端口 `127.0.0.1:5791` [复制 Base URL]」（未开不显示）；编辑弹窗「高级」折叠区：`[ ] 启用独立端口` + 端口输入（默认给 `5791` 起第一个空位）+ 说明「用此端口的客户端直接填模型名 `deepseek-chat`，Key 仍用统一网关 Key」。复制值 = `http://127.0.0.1:{port}/v1`。
- **文档同步**：`UNIFIED-GATEWAY-ARCH.md` §11 D 加一行例外（「provider 可选独立端口，见 PROVIDER-AND-AGENT-BINDING §13.5」）。

### 13.6 汇总 delta

**数据模型**：
- `providers.json`：+`kind`、+`auth_type`、+`oauth`、+`responses_base_url`、+`dedicated_port`；`preset` 指 76 条 slug 或 `"custom"`；`models_source` 增 `"preset"`。
- 新文件：`~/.buddy-switch/agent_applied.json`（§13.4）；资源文件 `crates/buddy-switch-core/resources/provider-presets.json`（§13.1）。
- `agent_bindings.json`：不变（仍是「意图」）；「写了什么」在 applied。
- `gateway_unified*`：不变。

**新模块 / 文件**：
- `core/src/modules/providers.rs` → **拆目录** `providers/{mod.rs, presets.rs, oauth.rs, adapter.rs}`（v1 单文件放不下 v2 内容）。
- `gateway/src/providers/{mod.rs, relay.rs, oauth.rs, dedicated.rs}`（v1 只有 `mod.rs + relay.rs`）。
- `scripts/gen-provider-presets.cjs`、`crates/buddy-switch-core/resources/provider-presets.json`、`THIRD_PARTY_NOTICES.md`。

**估时 delta（相对 §9 的 v1 6–9 人日）**：

| 项 | 增量 | 阶段 |
|:--|:--|:--|
| 全量预设（生成脚本 + 加载 + regions/only/静态候选 + responses 直通 + 选择器 UI） | +1–1.5 人日 | P5a |
| platform 投影 + 绑定支持 | +0.5–1 人日 | P5a |
| OAuth 通用框架（device + pkce + refresh）+ 自定义 OAuth 表单 + UI 弹窗 | +2–3 人日 | P5b（每内置订阅家另 3–5 人日） |
| `applied.json`（双写 + 漂移口径 + 脱敏） | +0.5 人日 | P5c |
| 独立端口（manager + router + 校验 + UI） | +1–1.5 人日 | P5c |
| **合计** | **+5–7.5 人日 → v2 总 11–16 人日** | 不含外部订阅适配器 |

**测试增量（并入 §10）**：
- `providers::presets`：76 条反序列化 / id 唯一 / 至少一条 URL / slug 冲突 / `only` 过滤 / `regions` 换地址 / `NoKey` 放行空 Key；
- `providers::relay`：`responses_base_url` 原生直通（流式透传）；oauth 头（`Bearer access_token`）与 401 刷新重试一次；
- `providers::oauth`：mock OAuth server 两 flow + pending / denied / expired + refresh + state mismatch + `needs_reauth`；token 不出现在 `public_view` / 日志；
- `providers::dedicated`：`sync_all` 起/停/改端口；裸名与带前缀都路由到同一 relay；未知前缀 400；Key 未授权 403；配额 429；端口冲突校验；bind 失败不拖垮其它端口；`/v1/models` 只列该 provider 且为裸名；
- `agent_bindings`：applied 双写 + 状态判定（含 `needs_apply`）+ 脱敏 + platform 绑定（`account_count` 0 / >0）。

**前端增量（并入 §7）**：
- `providers-view.tsx`：供应商列表两段（「我的供应商」/「平台账号池（只读）」）；预设选择器搜索 + 分组 + Regions 下拉；OAuth 表单与「登录授权」弹窗（userCode 复制 / 自动开浏览器 / 轮询状态 / 过期重登）；「高级：独立端口」；卡片徽标（`API Key` / `OAuth` / `平台`）与 `oauthState=needs_reauth` 红点。
- `agent-bindings-view.tsx`：供应商下拉含 `platform` 分组（模型选项从 `/api/unified-gateway/models` 取该 namespace 的裸名）；行内「上次应用」时间 + 漂移差异展开；`kept` 文案。
- i18n：`unifiedProviders.*` 增 `oauth*` / `dedicatedPort*` / `preset.*`；`unifiedAgents.*` 增 `lastApplied` / `driftDiff`；`errors.*` 加 §6.6 的 v2 错误码。
- 原型 `verify-provider-agent-binding.cjs` 追加用例（≥ 6）：预设搜索选 regions、OAuth 授权弹窗 pending→ready、独立端口开关与冲突提示、平台只读卡、绑定平台命名空间、applied 漂移差异展示。

### 13.7 迁移 / 兼容 / 降级（v2 补充）

| 面 | 影响 | 处置 |
|:--|:--|:--|
| 已有 v1 `providers.json`（`preset` 是 v1 的 9 个 id 如 `kimi` / `zhipu` / `qwen`） | v2 预设 slug 来自 magpie vendor id（`moonshot` / `zhipu` / `dashscope`…），对不上 → 校验会把旧 `preset` 当非法 | 读入不校验（`#[serde(default)]`）；保存该 provider 前 `normalize_preset()`：`kimi→moonshot`、`qwen→dashscope`、命中不到 → `"custom"`；不动其它字段 |
| 降级回旧版 | 旧版 serde 忽略未知字段（`kind` / `oauth` / `dedicated_port`）；但 `preset` 值未知 → 旧版 `validate_provider` 拒存；旧版无 platform 投影（仅 UI 少一段） | release notes：「降级前先删 oauth / 独立端口 / 全量预设新建的条目，或把 `preset` 改成 `custom`」；`agent_applied.json` 旧版不读，无害；`providers.json` 读取不崩 |
| 备份 / 导出 | `agent_applied.json` 的 `fields` 含统一 Key 明文；`providers.json` 的 `oauth` 含 token | 默认与 `providers.json` 同口径**不进导出**（§12 #7）；若纳入：`CREDENTIAL_KEYS` 加 `api_key`、`oauth`、`fields`（递归子键），并保留「无凭据导出 0 命中」断言 |
| 预设 JSON 与 magpie 上游漂移 | 上游加/删预设 | 生成脚本 + `_source.commit`；`cargo test` 断言条数 ≥ 100 且 id 唯一；升级走 PR diff |
| 独立端口被占用 / 防火墙 | 用户机器端口冲突 | bind 失败只影响该 provider 的独立端口，UI 明确报错；不影响统一入口与其它 provider |

### 13.8 拍板项更新（v2）

**已被「可以照搬」覆盖（不再待拍）**：
- 原 #1 预设范围 → **全量 76 条**（§13.1）；
- 原 #7 备份口径 → 建议：`providers.json`、`agent_applied.json` 均**不纳入**默认导出；若纳入，`CREDENTIAL_KEYS` 补 `api_key`、`oauth`、`fields`（递归）并保留「无凭据导出 0 命中」断言。

**v2 新增待拍（4 条，均给了建议）**：
1. 「供应商」列表是否把 `platform` 投影（WorkBuddy / Trae / Qoder / 豆包）也列进去（只读卡）并允许 Agent 绑定到它们？建议：**是**（否则「订阅/账号池型 provider」在 UI 上无落点）。
2. 内置 OAuth 订阅模板（Codex / Claude Pro / Copilot…）是否本期**只出接口与框架**、具体家另立项？建议：**是**（每家 3–5 人日，且需逐家验证上游与合规）。
3. 独立端口默认**关闭**、只回环、只服务单 provider、复用统一 Key —— 确认？建议：**是**。
4. `agent_applied.json` 的 `kept`（「保留当前配置」按钮）本期只留字段不做 UI —— 可以吗？建议：**是**。

**仍待拍（v1 遗留，不变）**：§12 #2–#6、#8（保存并启用默认勾选 / 专用 Key 明文 / 解绑吊销 / 删除级联 / 未启用统一网关时拒绝绑定 / 非回环 http 默认拒绝）。注意：#8 只约束 provider 的**上游 base URL**；独立端口本身只绑回环。

---

## 14. v5 原型整合：专业 UI/UX 设计（2026-12-18，基于 iteration-2026-12-v4）

> 状态：现行 · 原型已出（2026-12-18）。落地目标：把 §7 / §13 的供给侧（供应商）与需求端（Agent 绑定）整合进主原型 `iteration-2026-12-v4.html`，形成 `iteration-2026-12-v5.html`；v4 的交互与 16 项验收契约不回退。

### 14.1 整合策略与设计原则

- **版本化、不回头改 v4**：`v5 = v4 源 + v5 整合层`（CSS 作用域由 `[data-prototype-version="v4"]` 放宽为 `^="v"`，`<body data-prototype-version="v5">`；追加 `.pv-*` / `.ag-*` 样式层、数据块、逻辑块与 26 处锚点替换）。v4 文件、v4 verify 保持只读。构建源在 `D:\tmp\v5\`（`build-v5.cjs` 等），**改 v5 先改构建源再重建**，避免生成物与源漂移。
- **五条设计原则**：
  1. **两段式心智模型，不新增一级导航**：Providers = 供给端、Agents = 需求端，作为统一网关的两个子分区并列（`供应商` 紧跟 `概览`，`Agent 绑定` 紧随其后）；独立网关仍保持 5 项，不把「我不用统一网关」的用户拖进新概念。
  2. **命名空间即模型 id 前缀的可见化**：卡片、表单、绑定行处处显示 `<id>/` 徽标与 `<providerId>/<model>` 拼法，把后端「provider = 命名空间」的语义变成界面上一眼能读到的信息。
  3. **渐进披露，一步只问一件事**：添加供应商拆成「选预设（78 项可选）→ 填配置与凭据」两步；地区（regions）、OAuth 面板、独立端口号、自定义 OAuth 字段都只在需要时出现；删除影响、解绑吊销都用同一个右侧抽屉的下一状态，不叠二级弹窗。
  4. **写前可预期，写后可解释**：破坏性动作先给影响清单（解绑谁 / 吊销几把 Key / 移除哪个命名空间）或差异对照（`- 实际值` / `+ 期望值`）；完成后 toast 汇总数量；只读来源（平台投影）永不出现编辑 / 启停控件。
  5. **单一真源，不虚构数据**：Agent 行状态读 `state.clients`（`wired → 已生效 / drifted → 已漂移 / 其余 → 未绑定`）；平台投影来自 `state.namespaces × state.accounts × state.models` 真实派生（只有 5 个平台命名空间，**不出现 doubao**）；本地模型拉取失败就保留空清单并阻断应用，不伪造模型。

### 14.2 信息架构（v5 变更点）

| 位置 | v4 | v5 | 说明 |
|:--|:--|:--|:--|
| 统一网关子导航 | 概览 · 命名空间 · 密钥 · 账号池 · 请求日志（5） | **概览 · 供应商 · Agent 绑定 · 命名空间 · 密钥 · 账号池 · 请求日志（7）** | `u-prov` / `u-agents` 为新子分区，id 稳定用于 `gw-sub|` 动作与命令面板跳转 |
| 独立网关子导航 | 概览 · 密钥 · 模型目录 · 账号池 · 请求日志（5） | 不变（5） | 独立网关概览不显示供给 / 消费快捷卡 |
| 统一网关概览 | 仅既有卡片 | 新增 `data-role="gw-quick-pv"` 卡片「供给侧 · 供应商与 Agent 绑定」 | 两条入口按钮（`.pv-entry`）：我的供应商 `5 / 6 已启用 · 另有 5 个平台账号池命名空间（只读投影）`；Agent 绑定 `2 / 4 已绑定 · 1 个漂移` |
| 概览 / 供应商工具栏 | — | 新增「供应商」「Agent 绑定」快捷按钮（仅统一网关） | 从概览一步直达 |
| 命名空间页 | 平台 / 外部命名空间 | 行尾追加供应商命名空间行（`data-ns-kind="provider"`） | 带「供应商」chip、独立端口 chip、模型数、启停 switch（`ns-toggle|<pid>` 双向同步 `provider.enabled`） |
| 密钥页 | 平台 / 外部作用域 | 追加「Agent 专用」chip（dedicated）、供应商命名空间 chip（`.chip.info`）、模型白名单 chips | card-sub 加注「Agent 专用 Key 由「Agent 绑定」自动创建」 |
| 命令面板 | 既有条目 | 新增「添加供应商…」「打开供应商列表」「打开 Agent 绑定」 | 「查看 v5 设计说明（含 v4 变更）」替换原 v4 条目 |
| 设计说明抽屉 | v4 的 01–08 | 追加 **09 供给侧：供应商（PV-1～PV-3）/ 10 添加供应商：预设优先的两步抽屉（76 条 magpie 预设 + 2 自定义，MIT 署名）/ 11 需求端：Agent 绑定（AG-1）** | 标题「v5 设计说明 · 在 v4 上整合供应商 + Agent 绑定 · 2026-12-18」；hero 与 v3-list 保留 v4 文案 |
| 规格标注 | v4 标注 | 新增 `PV-1` `PV-2` `PV-3` `AG-1` | 沿用 `.anno` 标注开关 |

### 14.3 页面布局与视觉规格

**A. 供应商页（`u-prov`）**

1. **统计条**（`data-role="pv-summary"`，4 个 `.sim-tile`）：已启用供应商 `5 / 6`（API Key 4 · OAuth 2）｜平台账号池（只读投影）`5 个命名空间`（来自平台账号，不在此编辑）｜Agent 绑定 `2 / 4`（1 个漂移待重新应用）｜独立端口 `1 个`（统一网关固定 `:57892`）。
2. **我的供应商**（`data-role="pv-my"`，`.pv-grid` 自适应多列，卡片最小约 340px；卡头主按钮「＋ 添加供应商」）：
   - 卡片解剖（自上而下）：`.pv-head`（双字母 `.pv-mark` + 名称 + `id · 独立端口 :57893` 副行 + 类型 chip `API Key / OAuth / 本地免鉴权` + 启用 `switch`）→ `.pv-badges`（协议徽标 `OpenAI Chat / Responses / Anthropic` + `<id>/` 命名空间徽标 + `独立端口 57893`）→ 三行 `.pv-kv`：**鉴权**（`已保存 sk-••••1234` / `OAuth · 账号 · 已授权|授权过期 · 需重新授权` / `本机免鉴权`）· **模型**（前 3 个 chips + `+N`，空则 warn chip `未拉取到模型`）· **连接测试**（`可用 · 212ms · 刚刚` 绿字 / 失败红字 / `未测试` 灰字）→ `.pv-foot`（`测试连接` `拉取模型` `[重新授权]` `编辑` `删除`）。
   - 状态修饰：`.off` 停用降饱和；`.hot` 需重新授权（warn 边）；`.ro` 只读投影（灰边 + 无写控件）。API Key **永不回显原值**，只展示掩码提示。
3. **平台账号池 · 只读投影**（`data-role="pv-platforms"`）：5 张 `.pv-card.ro`（wb-cn / wb-global / trae-cn / trae-global / qoder-cn），带「只读」chip、`账号 N 个 · 可用 M` chip、`命名空间已启用/已停用` chip、可用为 0 时 warn chip「暂无可用账号」、模型来自 `platformModels(nsId)`；页脚只有「去 Agent 绑定 →」「管理账号」两个**导航**按钮。说明条写明：账号 / 额度在「账号」页维护；停用的平台命名空间在绑定时自动启用。
4. **添加 / 编辑供应商（单抽屉两态，`.drawer` 宽 660px）**：
   - **步骤条** `.pv-steps`：① 选择预设 ② 填写配置与凭据 ③ 保存并生效（当前步高亮，已完成打勾）。
   - **步骤 1 · 选择预设**（`pvPickerHtml`）：搜索框（`#pv-preset-search`，placeholder 写明 78 条）→ 类型分段（`全部 78 / 厂商 44 / 聚合 25 / 本机 6 / 远程 1 / 自定义 2`，带计数）→ 右侧计数 chip（`78 条`）→ 2 列预设卡 `.pv-preset`（名称 + host / note）→ 空态「没有匹配的预设」+ 建议改用自定义 → 底部 MIT 来源说明（magpie，76 条内置预设）。
   - **步骤 2 · 表单**（`pvFormHtml`，自上而下）：错误框（`role="alert"`，仅出错时出现在顶部）→ 基础信息（`#pv-name` 显示名 / `#pv-id` 标识，编辑时 `readonly` 并加注「标识即命名空间，创建后不可改」/ 仅带 `regions` 的预设出现 `#pv-region` 地区下拉）→ 协议地址（`#pv-chat` `#pv-responses` `#pv-anthropic`，至少填一条，预设已预填；API Key 型提供「去官网拿 Key」外链按钮 `pv-copy-keys-url`）→ 鉴权（API Key：`#pv-apikey` password + 编辑态 placeholder「已保存 sk-••••1234，留空不改」+ 清除 Key 复选框；OAuth：内联 `.pv-oauth` 面板，见 14.5；本机免鉴权：隐藏 Key 字段）→ 模型（`#pv-models` textarea 每行一个；预设自带模型时预填并说明来源）→ 选项（`启用命名空间（加入统一网关）` 默认勾选、`同时开启独立端口（仅本机回环，复用统一 Key）` + `#pv-port` 自动分配下一个空闲端口、编辑态 `清除已保存的 API Key`）→ footer：`取消` / `上一步` / `保存并生效`。
   - 自定义 API Key 型预设额外显示「认证方式」分段（API Key / OAuth 2.0）；自定义 OAuth 型显示 Authorize URL / Token URL / 流程（PKCE/Device Code）/ Device Code URL / Client ID / Scopes。
5. **删除影响确认**（`pvDeleteHtml`，同抽屉）：顶部警告条「删除 X 会连带清理 N 类引用…确认后立即生效且不可恢复」，下面逐项卡片：① 解绑 Agent（N）列表（`名称 · modelId（还原 ~/.claude/settings.json）`）② 吊销 Key（N）列表（`名称 id`）③ 移除命名空间（`<id>/` · N 个模型 id 立即无法解析），再给一条温和替代「若只想暂停使用，可关闭卡片上的启用开关」；footer：`取消` / `删除并清理（1 绑定 · 2 Key）`。无引用时只显示一句「没有被任何 Agent 绑定或 Key 引用」。
6. **解绑确认**（`pvUnbindHtml`）：Agent + 当前绑定 + 专用 Key 名称与 id + 复选框「同时吊销专用 Key」（默认勾选，附「不勾选则保留 Key（其他脚本可能仍在用）」）+ 还原路径说明。
7. **重新授权**（`pvReauthHtml`）：显示过期状态与 OAuth 流程，内联 `.pv-oauth` 状态面板（设备码流程展示演示设备码 `WDJB-MJHT`）。

**B. Agent 绑定页（`u-agents`）**

1. **网关停止阻断条**（`data-role="ag-gw-stopped"`）：`统一网关已停止：Agent 绑定需要网关监听 127.0.0.1:57892，已禁用「应用绑定」。[启动网关]`。
2. **列表卡头**：`Agent 绑定` + 说明（消费端：把 Agent 的 Base URL / Key / 模型指向统一网关的某个供应商命名空间；状态来自配置文件）+ 计数 chip `已绑定 N / 4 · 漂移 N`。
3. **Agent 行**（`article.ag-row[data-agent][data-state][data-role="ag-row"]`）：`.ag-top`（双字母 mark + 名称 + 状态 chip `已生效 / 已漂移 / 未绑定` + 未检测到配置文件时 chip + 路径与绑定行 `绑定：供应商 / model · 专用 Key k-uni-1 · 2026-12-18 10:00 写入` + 右侧 tiny 提示「写入字段：…」）→ 漂移块 `data-role="ag-drift"`（`检测到配置漂移 1 处` + 等宽差异 `- model: deepseek-chat` / `+ model: openrouter/deepseek/deepseek-chat`）→ `<details class="ag-fields">查看已写入字段（3）`（等宽 `KEY=VALUE`）→ `.ag-body` 三列：`供应商 / 命名空间` 下拉（组 1 我的供应商 + 组 2 平台账号池（只读投影）+ 末项「＋ 添加供应商…」；无可用账号 / 无模型的平台选项 `disabled` 并带括号原因）· `模型` 下拉（未选供应商或无模型时 `disabled`，显示「（暂无模型）」）· 操作（主按钮 `应用绑定` / `重新应用` + 已绑定时 ghost `解绑…`）→ 阻止原因行 `.ag-block`（选择供应商后才有内容）。
4. **解释条**：绑定时会发生什么（① 自动创建 / 复用 Agent 专用 Key；② 写入网关地址与 `<命名空间>/<model>`，其余配置原样保留；③ 下次新会话生效；解绑 / 删除前都会给影响清单）。

**C. 视觉与排版约定**：全部复用 v4 设计令牌（`--card` `--border` `--primary` `--success` `--destructive` 等）与既有原语（`.chip` `.switch` `.seg` `.field` `.notice` `.sim-tile` `.btn` `.drawer` `.code-inline` `.mono` `.tiny`）；不引入新字体或新色板；等宽只用于 id、URL、模型 id、Key 掩码、配置字段。状态永远「颜色 + 文字」双编码（如 `已漂移` 既是 warn chip 也有文字）。

### 14.4 新增组件 / 样式类清单

| 组件 | 类 / data-role | 关键状态 |
|:--|:--|:--|
| 概览快捷卡 | `.pv-entry` / `gw-quick-pv` | 两入口按钮，统计随 `state.providers` / `state.bindings` 实时渲染 |
| 统计条 | `data-role="pv-summary"` `.sim-tile` | 4 项 |
| 供应商卡 | `.pv-card` `[data-provider]` | `.off` 停用 · `.hot` 需重新授权 · 第 3 类 `.ro` 只读投影 |
| 只读投影卡 | `.pv-card.ro` `[data-platform-provider]` | 无启停 / 编辑 / 删除；warn「暂无可用账号」 |
| 预设选择 | `.pv-preset-list` `.pv-preset` `[data-preset]` | `aria-pressed`；搜索 + 类型分段 + 计数 |
| 步骤条 | `.pv-steps` `.pv-step(.on/.done)` | 1 / 2 / 3 |
| 表单错误 | `.pv-err` `data-role="pv-error" role="alert"` | 就地报错，不清空表单 |
| OAuth 面板 | `.pv-oauth` `[data-oauth-status="idle|waiting|ok|denied|needs"]` | 设备码 `.pv-oauth-code`，成功 `.ok`，拒绝 `.denied` |
| 复选行 | `.pv-check` `[data-pv-field]` | 启用命名空间 / 独立端口 / 清除 Key / 吊销 Key |
| 删除影响 | `data-role="pv-delete-impact"` + `.kv` 三项清单 | 有引用 / 无引用两态 |
| Agent 行 | `.ag-list` `.ag-row(.drifted/.unbound)` `[data-agent]` | `data-state="bound|drifted|unbound"` |
| 漂移差异 | `.ag-diff` `.del` `.add` | `- 实际` 红底删除线感 / `+ 期望` 绿底 |
| 阻止原因 | `.ag-block(.warn)` `data-role="ag-block-<id>"` | warn 修饰表示按钮禁用 |
| 行内字段 | `.ag-fields`（`<details>`） | 已写入字段键值 |

### 14.5 状态机、校验与文案

**抽屉模式机（`state.drawer={type:"pv"}` + `state.pv`）**

```
picker(step 1)
  ├─ pv-pick(预设) ──▶ form(step 2, mode=add) ── pv-back ──▶ picker
  ├─ form(step 2): pv-save ── 校验失败 ──▶ 留在 form（pv.error + toast「无法保存：…」）
  │                      └─ 成功 ──▶ 关抽屉 → 列表/回 Agent 行 → 若空模型且有凭据/免鉴权/OAuth：pvSimulateFetch（120ms）
  │                                  ├─ 成功：写入 models + toast「已拉取 N 个模型」/ 回填 Agent 行 draft 模型
  │                                  └─ 本地失败（Ollama）：保留空清单 + toast「已保存，但未能拉取模型：…」
  ├─ form(mode=edit): id 只读；apiKey 留空不覆盖；clearApiKey 显式清除；可改启用 / 独立端口 / 模型
  ├─ reauth(mode=reauth): pv-oauth|start → waiting →（900ms 自动或手动）ok / denied / cancel → 关抽屉
  ├─ delete(mode=delete): pv-ask-delete → 影响确认 → pv-delete-confirm 级联 → 审计 + toast 汇总
  └─ unbind(mode=unbind): ag-unbind → pv-unbind-confirm（默认吊销专用 Key）→ 审计 + toast
```

**OAuth 内联状态机**：`idle →(pv-oauth|start) waiting →(pv-oauth|ok) ok` 或 `→(pv-oauth|denied) denied`（可再次 start 重试；`cancel` 回 idle）。新建 OAuth 供应商保存前必须 `oauthAuthorized`，否则就地报错「请先完成 OAuth 登录授权（点「登录授权」）」；自定义 OAuth 还必须填写 Authorize URL 与 Token URL（设备码流程再加 Device Code URL）。`needs_reauth` 的供应商在卡片 `.hot` 高亮、在 Agent 下拉带「（需重新授权）」、在 Agent 行给出阻止原因 + 行内「重新授权」按钮。

**供应商表单校验矩阵（全部就地报错、抽屉保留、不静默丢输入）**

| 字段 | 规则 | 文案要点 |
|:--|:--|:--|
| 显示名 | 必填，≤ 40 字 | 请填写显示名 / 显示名最多 40 个字符 |
| 标识 `id` | `^[a-z][a-z0-9-]{1,23}$`；保留字 `api` `v1` `wb` `trae` `qoder`；不得与平台命名空间或已有供应商冲突；**候选不得是已有 id 的前缀**（`deep` vs `deepseek`；`deepseek-2` / `ollama-2` 后缀允许） | 平台命名空间冲突 / 保留字 / 与 X 互为前缀 |
| Base URL | Chat / Responses / Anthropic 至少一条；非回环必须 `https://`；禁止 `user:pass@` | 至少填写一条 Base URL / 非回环地址必须使用 https:// |
| 端口 | 1024–65535；`=57892` 与统一网关冲突（`provider_port_conflict`）；被其它供应商占用则报占用者名称 | 已被统一网关占用 / 已被 OpenRouter 占用 |
| API Key | 不换行，≤ 512；掩码显示 `前5 + •••• + 后4` | 卡片永不回显原文 |
| OAuth | 未授权拦截；自定义必填 authorize / token（+device） | 请先完成 OAuth 登录授权 |

**Agent 应用绑定前置条件与阻止原因（`data-role="ag-block-<id>"`）**

| 条件 | 按钮 | 文案 |
|:--|:--|:--|
| 网关已停止 | 禁用 | chip 网关已停止 · 启动统一网关后才能应用绑定（页顶另有阻断条 + 启动按钮） |
| 未选供应商 | 禁用 | （无额外提示，下拉占位「选择供应商 / 命名空间…」） |
| 平台可用账号 = 0（如 trae-global） | 选项 disabled、按钮禁用 | chip 暂无可用账号 · 请先到「账号」页登录（`provider_platform_unavailable`） |
| 平台无模型 | 禁用 | chip 暂无模型 · 先在「模型目录」或平台配置里导入 |
| OAuth `needs_reauth` | 禁用 | chip OAuth 授权过期 · 需先重新授权 + 行内「重新授权」按钮 |
| 供应商无模型（拉取失败） | 禁用 | chip 暂无模型 · 先到「供应商」页「拉取模型」或手动添加模型 |
| 供应商已停用 | 可点 | chip 已停用 · 应用时会自动启用命名空间 `<id>` |
| 已漂移 | 可点（文案「重新应用」） | chip 有漂移 · 重新应用会覆盖为期望值，保留其它字段 |

**成功文案**：添加「已添加「名称」并启用命名空间 id（模型 id：id/{model}）」；绑定「<Agent> 已绑定 <供应商> / <model>（写入 <path>；下次新会话生效）」；删除「已删除 X；解绑 N 个 Agent；吊销 N 把 Key」；解绑「已解绑 X，配置已还原；专用 Key 已吊销（…）」（不勾选则不出现后半句）。所有写操作入审计台账（`addAudit("供应商" | "Agent", …)`）。

### 14.6 关键交互流

1. **添加 API Key 供应商（含地区切换）**：供应商页 →「添加供应商」→ 搜索 `kimi` / 点类型分段（厂商 44）→ 选 `Zhipu GLM` → 步骤 2 预填显示名 `Zhipu GLM`、标识 `zhipu`、三条 URL；地区下拉从「按量计费」切到「Coding Plan」→ URL 随之替换 → 填 Key → 勾「同时开启独立端口」→ 端口自动填下一个空闲 `57894` →「保存并生效」→ 抽屉关闭 → 卡片出现（独立端口 57894、掩码 Key）→ 120ms 后自动拉取 3 个模型并 toast。
2. **自定义 OAuth 供应商**：选「自定义 OAuth 2.0 供应商」→ 填显示名 / 标识 / Chat URL / Authorize URL / Token URL → 未授权直接保存被拦 →「登录授权」进入 waiting（演示设备码 / 等待回调）→ 可「模拟拒绝」（denied，显示 access_denied 与重试）或「模拟完成」→ ok 后显示 `OAuth 已授权 · jackey@example.com` → 保存成功。
3. **删除供应商级联**：卡片「删除」→ 影响确认抽屉列出 1 个 Agent（Claude Code · deepseek/deepseek-chat · 还原 `~/.claude/settings.json`）+ 2 把 Key（Claude Code · DeepSeek k-uni-1、全量测试 Key k-uni-2）+ 命名空间 `deepseek/` → 按钮「删除并清理（1 绑定 · 2 Key）」→ 删后：Agent 行变未绑定、下拉不再有 deepseek、密钥表移除两把 Key 保留第三把、命名空间表移除 `deepseek`。
4. **绑定 / 重新应用 / 漂移**：Agent 行选 `openrouter` → 模型自动选第一项 `deepseek/deepseek-chat` →「应用绑定」→ 自动新建专用 Key `k-uni-4`「OpenCode · OpenRouter」（`openrouter` 作用域 + 模型白名单），密钥页出现「Agent 专用」chip 与模型 chips；已漂移的 Codex 行显示 `- model: deepseek-chat` / `+ model: openrouter/deepseek/deepseek-chat` →「重新应用」→ 漂移块消失、状态回「已生效」。
5. **从 Agent 行内添加供应商**：下拉选「＋ 添加供应商…」→ 选 `Ollama` 预设 → 标识自动建议 `ollama-2`（已有 `ollama`，后缀允许）→ 保存 → 自动回到 Agent 页且供应商预选 `ollama-2` → 本地 11434 拉取失败 toast「已保存，但未能拉取模型…」→ 该行模型下拉为「（暂无模型）」、应用按钮禁用并提示先拉取模型。
6. **解绑**：已生效行「解绑…」→ 确认抽屉（默认勾选同时吊销专用 Key）→ 确认 → 行回未绑定、`clients` 回 `not-wired`；不勾选时 Key 保留在密钥页。
7. **平台账号池投影绑定**：DSH 行选「WorkBuddy 国内版」（wb-cn）→ 模型 `deepseek-chat` → 应用 → 写入 `base_url=http://127.0.0.1:57892/v1` 等字段并同样新建专用 Key。

### 14.7 可访问性与降级

- **控件语义**：启停用 `button.switch[role="switch"][aria-checked]` + `aria-label="启用或停用 X"`；预选类型与预设卡用 `aria-pressed`；表单错误框 `role="alert"`；每个 `select` 与输入框都有可见 `<label for>`；纯图标按钮都有 `title` / `aria-label`（沿用 v4）。
- **焦点与键盘**：抽屉沿用 v4 的 `role="dialog" aria-modal="true"` + Esc 关闭；命令面板打开时聚焦输入框；抽屉内预设搜索框在每次 `renderDrawer()` 后恢复光标与选区；`<select>` 与 `<textarea>` 均可键盘操作，Tab 顺序为内容 → footer 按钮。
- **不只靠颜色**：状态 chip 全部文字化（已生效 / 已漂移 / 未绑定 / 只读 / 需重新授权）；漂移差异 `-` / `+` 前缀双编码。
- **只读与安全**：所有写操作按钮 / 开关 / 链接带 `data-write`，只读模式下被统一拦截并 toast「只读模式：写操作已禁用」；API Key / token 仅以掩码展示（`pvMaskKey` 前 5 后 4、`pvMaskToken` 前 8 后 4）。
- **空状态与失败**：无供应商空态给主按钮；预设无匹配给空态与自定义建议；模型拉取失败不阻塞保存、保留空清单并在三处（toast / 卡片 / Agent 阻止原因）一致提示。

### 14.8 与独立原型（`provider-agent-binding.html`）的差异

| 维度 | 独立原型 v2 | 整合原型 v5 |
|:--|:--|:--|
| 宿主 | 单页独立 demo（居中弹窗 / 自有侧栏） | 迭代主原型 v4 壳层：左侧 11 个目的地导航 + 顶栏 + 命令面板 + 标注开关 + 只读模式 |
| 容器 | 居中 modal | v4 右侧 `.drawer`（660px），与既有「新建 Key / 添加账号」同一交互语言 |
| 入口 | 页内两个 tab | 统一网关子导航 7 项 + 概览快捷卡 + 命令面板 3 条 + 空态按钮 |
| 平台投影 | 演示平台列表 | 来自 `state.namespaces × state.accounts × state.models` 真实投影（5 个命名空间，无 doubao） |
| Agent 状态 | 原型自有状态 | 复用 `state.clients`（wired / drifted / not-wired）单一真源，seed 与 `BINDINGS_INIT` 对齐（opencode 初始改为 not-wired） |
| 统一 Key 联动 | 有 | 密钥页 / 命名空间页 / 审计台账真实联动（Agent 专用 chip、供应商命名空间行与启停） |
| 网关端口 | 演示 | 统一网关固定 `:57892`（来自 `GATEWAY_PORT`），独立端口从 57893 起分配、57892 冲突有专门文案 |
| 预设口径 | 76 内置 + 2 自定义 | 同（78 项可选）；抽屉底部带 MIT 署名说明 |

### 14.9 验收映射（`docs/prototype/verify-iteration-2026-12-v5.cjs`）

| 组 | 覆盖 | 断言数 |
|:--|:--|:--|
| v4 回归（继承 `verify-iteration-2026-12-v4.cjs` 16 项，适配 v5 版本标识并追加 v5 层 / 密钥页 / 设计说明断言） | 壳层、账号、额度、会话、网关、路由、配置、自动化、隐私、扩展、概览 / 设置 / 说明 / 面板 / 悬浮窗 / 主题 / 标注 / 侧栏 | 16 |
| V1 | 统一网关 7 项子导航 · 独立网关 5 项 · 概览快捷卡 | 1 |
| V2 | 供应商页统计条 · 6 卡（掩码 / OAuth 已授权 / Copilot 需重新授权 / Ollama 失败 / OpenRouter 独立端口 / 硅基停用）· 5 张平台只读投影（无 doubao、wb-cn 账号 4、trae-global 暂无可用账号、无编辑控件） | 1 |
| V3–V5 | 78 项预设 / 44·25 分段 / 搜索与空态 / Zhipu 地区切换 URL 预填 / 独立端口自动 57894 / 保存后自动拉模型；9 条校验逐个拦截后修复保存；OAuth waiting → denied → waiting → ok → 保存 | 3 |
| V6 | Copilot 重新授权（设备码 `WDJB-MJHT` + 卡片去 hot）；编辑硅基流动（id 只读、Key 掩码占位、启用、不覆盖掩码） | 1 |
| V7 | 删除 deepseek 级联：影响清单（1 绑定 · 2 Key · 命名空间）、Agent 解绑、Key 吊销 2 留 1、命名空间移除；zhipu 供应商行带「供应商」chip | 1 |
| V8–V10 | Agent 四行状态单一真源、漂移差异文案、trae-global / `__add__` 选项、codex 重新应用消漂移；绑定 opencode → 自动专用 Key `k-uni-4`、密钥页展示；dsh 绑 wb-cn 平台投影；行内添加 → `ollama-2` 拉取失败不伪造模型并阻断应用；解绑（吊销 / 保留 Key 两分支） | 3 |
| V11 | 网关停止阻断（条 + 全部应用按钮禁用 + 启动恢复）；只读模式拦截 `pv-add` 与 `ag-apply`；命令面板搜「供应商」并运行；命名空间 `ns-toggle|zhipu` 同步；设计说明 09–11；标注开关 | 1 |
| 末尾 | 全程无运行时异常（JSDOM `window.onerror` 为空） | 1 |

> 实测（2026-12-18）：`node docs/prototype/verify-iteration-2026-12-v5.cjs` → **27 / 27 通过**；`npm run check:proto` → **19 个套件全部通过**（含 v4 16/16 与 v5 27/27）。演示数据口径：seed 供应商 6（deepseek / openrouter / mistral / copilot / ollama / siliconflow）、平台投影 5、统一 Key 5 把（k1、k2、k-uni-1、k-uni-2、k-uni-3）、Agent 4 行（claude-code bound、codex drifted、opencode unbound、dsh unbound）。

---

## 15. v15 增量：上游账本 2API 监听、设备码登录、签到调度（2026-12-22）

> 本节登记 v15 收口后已落地的上游账本（`upstream_accounts`）能力；与 §13.5 的 provider 独立端口是**两套监听**——§13.5 服务「API Key / OAuth 供应商」，本节服务「上游账号池（10 个接入客户端 + 6 个账号型）」。凭据静态加密口径见 `AT-REST-ENCRYPTION.md` §7 第 9 条。

### 15.1 定位与 Scope 口径

- 上游账本账号对应 10 个接入客户端作用域：`kimi-cn / zcode-cn / codebuddy-cn / gemini-cn / copilot-cn / pi-cn / grokbuild-cn / mcode-cn / agy-cn / omp-cn`。
- 注册表元数据 `UpstreamProviderMeta` 字段：`api2` / `api2_status`（`ready` / `planned`）、`checkin` / `checkin_status`、`upstream_protocol`（`openai` / `anthropic` / `gemini` / `mixed`）、`upstream_base`、`login_kinds`、`checkin_endpoint`。**`planned` 适配器位前端不得呈现为可用**（`api2=false` / `checkin=false` 时在状态文案标 `planned`）。
- Scope 注册口径：10 个客户端作用域并入 `src/lib/scope.ts` 的 `CLIENT_AGENT_SCOPES`，**不进** `SCOPES` 注册表门禁；demo 绑定种子 14 目标（`src/lib/demo/providers-store.ts` 由 `WIRING_TARGETS` 派生）；`src/lib/use-scope-status.ts` 补占位状态。

### 15.2 上游账本独立端口（2API 监听）

- **端口区间 57910–57929**（区别既有保留端口 57896 豆包 / 57897 Loomy / 57898 小浣熊）；只绑 `127.0.0.1`，不提供非回环选项。端口冲突 / bind 失败只影响该上游端口，不拖垮其它端口与统一入口；区间内无可用端口 → 错误占位（「无可用上游端口（57910-57929 已占或被保留）」）。
- **路由**：`GET /health`（免鉴权探活）、`GET /v1/models`（列该账号台账裸模型名）、`POST /v1/chat/completions`（流式 SSE + 非流式）。
- **鉴权**：统一网关 Key（`Authorization: Bearer sk-uni-…` 或 `x-api-key`）；与统一入口同一 `KeyUsageStore`、`unified` 作用域，转发前本地做配额「判定 + 记一次请求」；**不新增密钥体系**。
- **协议转换**（`upstream_relay.rs` + `adapter_for`）：
  - OpenAI 透传；Anthropic 转 `/v1/messages`；Gemini 转 `/v1beta/models/{model}:streamGenerateContent`。
  - 非流式响应归一化为 OpenAI 形态；流式按协议提取 delta；错误分类：401 / 403 → `auth`，429 → `rate_limit`，404 → `model_not_found`，其余 → `upstream_error`。
  - 鉴权头：Gemini 用 `x-goog-api-key`；其余 `Authorization: Bearer`。
- **编排落点**：`crates/buddy-switch-server/src/dedicated_port.rs`（HTTP 宿主）与 `src-tauri/src/dedicated_port.rs`（桌面宿主）同构；`allocate_upstream_port` 在区间内找未占用且非保留端口。

### 15.3 登录方式与 2API 矩阵（注册表实测口径）

| 家 | id | 协议 | 上游 base | 登录方式 | 2API | 签到 | 备注 / 硬边界 |
|:--|:--|:--|:--|:--|:--|:--|:--|
| WorkBuddy | `workbuddy` | mixed | — | browser-oauth / manual-credential / local-import | ready | ready | 平台账号池 |
| Trae | `trae` | mixed | — | browser-oauth / manual-credential / local-import | ready | ready | |
| Qoder | `qoder` | mixed | — | device-code / manual-credential / local-import | ready | ready | |
| 豆包 | `doubao` | openai | — | browser-oauth / manual-credential / local-import | ready | ready | |
| Loomy | `loomy` | openai | — | sms / local-import | ready | planned | |
| 小浣熊 | `raccoon` | openai | — | oauth-callback / manual-credential | ready | planned | |
| Kimi | `kimi` | openai | `https://api.moonshot.cn/v1` | manual-credential / local-import | ready | planned | base 按公开参考推断，仓内未实测；前端标「默认可用、可改」 |
| ZCode | `zcode` | anthropic | `https://api.z.ai/api/anthropic` | local-import / manual-credential | ready | planned | |
| CodeBuddy | `codebuddy` | anthropic | — | cli-signin / manual-credential / local-import | planned | planned | 上游转发待接线；base 未登记 |
| Gemini | `gemini` | gemini | `https://generativelanguage.googleapis.com/v1beta` | local-import / manual-credential | ready | planned | 图片等能力以上游返回为准 |
| GitHub Copilot | `copilot` | openai | `https://api.githubcopilot.com` | device-code | ready | planned | 设备码流见 §15.4 |
| Pi | `pi` | openai | `https://chatgpt.com/backend-api/codex` | local-import / manual-credential | ready | planned | |
| Grok Build | `grokbuild` | openai | — | device-code / cli-signin / local-import | planned | planned | 上游转发待接线；base 未登记 |
| MiniMax Code | `mcode` | openai | `https://api.minimaxi.com/v1` | manual-credential / local-import | ready | ready | 签到见 §15.5 |
| Antigravity | `agy` | mixed | — | oauth-callback / local-import | planned | planned | 上游转发待接线；OAuth 回调未与账本打通 |
| Oh My Pi | `omp` | openai | — | manual-credential | planned | planned | 上游转发待接线；base 未登记 |

### 15.4 Copilot 设备码登录（`upstream_device_login.rs`）

- **设备码请求**：`https://github.com/login/device/code`，form `client_id`（Copilot 客户端 `Iv1.b507a08c87ecfe98`）+ `scope=read:user`。
- **令牌轮询**：`https://github.com/login/oauth/access_token`，form `client_id` + `device_code` + `grant_type=urn:ietf:params:oauth:grant-type:device_code`。
- **状态映射**：`authorization_pending` → `pending`（调用方按间隔再轮询）；`expired_token` → `expired`；`access_denied` → `denied`；其余 → `failed`；已授权回 `accessToken`。
- **编排**：core `copilot_device_start` / `copilot_device_poll`（`upstream_device_login.rs`，纯解析 `DevicePoll::from_value`）；命令 `upstream_device_login_*`；HTTP 路由同构；前端设备码对话框（userCode 复制 / 轮询状态 / 过期重登）。令牌落 `upstream_accounts` 密封账本，**不出现在公开视图 / 日志**。
- 其余设备码家（Qoder / Grok Build）各有适配器位，但参考证据未齐，标 `planned`。

### 15.5 MiniMax Code 签到调度（`upstream_providers.rs` + `checkin.rs`）

- **签到计划**：状态端点 `{checkin_endpoint}/status?timezone_id=Asia%2FShanghai`、领取端点 `{checkin_endpoint}/claim`；面板日状态 1 未开始 / 2 可领取 / 3 已领取 / 4 已关闭；已领取（3）不重复领取。
- **协议口径**：对齐 magpie `internal/provider/minimax_checkin.go`；签名头 `x-timestamp` / `x-signature`=md5(ts+secret+body)，页面签名密钥常量按口径带上（MiniMax 当前不校验签名，仍按口径传）。
- **编排与调度**：`run_checkin(agent_id, access_token)` 走真实 HTTP（状态 → 领取），返回结构化结果（`accountId / agentId / result / message / reward / streak`）；`run_ledger_checkins()` 遍历账本内未停用且 `checkin=true` 的账号，`checkin.rs` 的 `run_checkin_cycle_for` / `run_checkin_all_for` 在既有账号循环后追加账本账号结果，**纳入每日自动签到与一键签到通道**。命令 `upstream_checkin` 与 HTTP API 同构。
- 其余未就绪各家（Loomy / 小浣熊 / 全部 client 型）`checkin_status=planned`，签到返回结构化 `unknown`，前端不呈现为可签。

### 15.6 模型可用性矩阵与硬边界（已核实无法实现的逐家原因）

- **模型台账**：`/v1/models` 列账号台账裸名；多模型清单写入 deferred（见 `AGENT-WIRING.md` 已知边界）。模型目录未做持久化 `/models` 缓存；上游不可达时 `models` 为空回退注册表已知目录，上游 `/models` 补全列为后续优化项。
- **逐家硬边界（源码核实，非主观判断）**：
  - **codebuddy / grokbuild / agy / omp**：`api2=false` + `api2_status=planned`——上游适配器位未接线（缺真实上游 base / 鉴权方案 / 协议证据），不做转发；CLI 登录（`cli-signin`）等仅留登录方式位。
  - **codebuddy**：Anthropic 协议位；上游 base 未登记，转发不可达。
  - **agy**：mixed 协议；OAuth 回调登录未与账本打通。
  - **grokbuild**：device-code / cli-signin / local-import 位；上游 base 未登记。
  - **omp**：manual-credential 位；上游 base 未登记。
  - **kimi / mcode**：base 按公开参考推断，仓内未实测；前端标「默认可用、可改」，上游变更需人工校准。
  - **gemini**：Gemini 协议位；图片等能力以上游返回为准（`supports_images` 取上游目录）。
- **用量记账**：上游端口转发的请求走统一网关预算账（`unified:{id}` 日 / 月预算）；usage 明细按 best-effort 落盘，未与上游账单逐笔对账。

### 15.7 测试落点（v15 复测口径）

- core：`upstream_accounts` 密封往返 / 旧明文迁移 / 损坏降级；`upstream_device_login` 解析单测（pending / authorized / expired / denied / failed）；`upstream_relay` 三协议转换 + 错误分类纯函数；`upstream_providers` MiniMax 签到状态 / 领取 / 重复领取；`dedicated_port` 上游端口分配 / 鉴权 / 裸名路由 / 冲突与 bind 失败（本机 `TcpListener` mock 上游，三协议各流式 + 非流式 + 401 映射）。
- 复测（2026-12-22）：core lib 2659 passed / 0 failed / 10 ignored；前端 164 套件 1480 passed / 2 skipped；`tsc --noEmit` 0 错误；原型 `check:proto` 19 套件全过。

---

## 附录 A：代码落点清单（实施时照此核对）

**新增**
- `crates/buddy-switch-core/src/modules/providers/{mod.rs,presets.rs,oauth.rs,adapter.rs}`（v2 起为目录；v1 写作 `providers.rs`）
- `crates/buddy-switch-core/resources/provider-presets.json`（v2，76 条预设快照，MIT 署名在 `_source`）
- `scripts/gen-provider-presets.cjs`（v2，从 magpie `presets.go` 生成上一文件）
- `THIRD_PARTY_NOTICES.md`（v2，magpie MIT 声明 + 派生说明；若仓库已有同名文件则并入）
- `crates/buddy-switch-core/src/modules/agent_bindings.rs`
- `crates/buddy-switch-gateway/src/providers/{mod.rs,relay.rs,oauth.rs,dedicated.rs}`（`oauth.rs` / `dedicated.rs` 为 v2）
- `src/components/gateway/providers-view.tsx`
- `src/components/gateway/agent-bindings-view.tsx`
- `src/locales/domains/providers.{zh,en}.ts`（或并入 shell 域）
- `docs/prototype/provider-agent-binding.html` + `docs/prototype/verify-provider-agent-binding.cjs`

**修改**
- `crates/buddy-switch-core/src/modules/gateway_namespace.rs`（`Cow` id / `Provider` 变体 / `NamespaceRegistry` / 测试）
- `crates/buddy-switch-core/src/modules/config.rs`（`providers_file()` / `agent_bindings_file()` / v2：`agent_applied_file()`）
- `crates/buddy-switch-core/src/modules/backup.rs`（v2：`CREDENTIAL_KEYS` 增 `api_key` / `oauth` / `fields`，`fields` 递归子键）
- `crates/buddy-switch-core/src/modules/agent_wiring.rs`（v2：只加「读回字段值」辅助供 applied 漂移比较；plan/apply/verify/restore 行为不动）
- `crates/buddy-switch-core/src/modules/mod.rs`（挂新模块）
- `crates/buddy-switch-gateway/src/unified/{config.rs,routes.rs,mod.rs,apikey.rs}`
- `crates/buddy-switch-gateway/src/lib.rs`（挂 `providers` 模块 + v2 独立端口 manager 生命周期挂钩）
- `crates/buddy-switch-server/src/api.rs`（8 条路由 + v2：oauth 3 条 + `dedicated/restart` + config 保存走 registry）
- `src-tauri/src/commands.rs`、`src-tauri/src/lib.rs`（命令 + invoke 清单）
- `src/lib/api/gateway.ts`、`src/lib/screenshot-demo.ts`
- `src/components/gateway/gateway-subnav.tsx`、`src/pages/ApiServicePage.tsx`、`src/components/gateway/unified-gateway-view.tsx`
- `src/locales/domains/shell.{zh,en}.ts`
- `docs/README.md`（索引）、`docs/specs/UNIFIED-GATEWAY-ARCH.md` §2.7 命名空间清单 + §11 D 例外注记、`docs/specs/NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md` §6 例外注记（v2）
- 测试：`crates/buddy-switch-gateway/tests/…` 或模块内 `#[cfg(test)]`

## 附录 B：参考来源

- magpie 源码（sparse clone `D:\tmp\magpie-research`，MIT，Copyright (c) 2026 yetone）：`internal/provider/{provider.go,presets.go}`（v2：76 条顶层 `PresetDef`、`Region`、`Kind` 四类）、`internal/agent/{agent.go,claude.go,codex.go,opencode*.go,applied.go}`（v2：`applied.json` 的 `{at, fields, kept}`）、`internal/gui/{api.go,providers.go}`；v2 另参考 `internal/provider/` 下 signin 实现（`claude_signin.go`、`codex_device_signin.go`、`copilot_signin.go`、`mistral_signin.go`、`pi_login.go`、`pluginsignin.go` 等）与 `internal/oidc`
- magpie 本机数据：`~/.config/magpie/{providers.json,plugin-providers.json,applied.json,routing/,plugins/}`（`applied.json` 实测形如 `{"claude-desktop":{"at":"…","fields":{"provider":"magpie"}}}`）
- magpie 文档：<https://usemagpie.ai/docs/zh/start>（三页导览：Providers / Agents / Usage）
- 本仓：`UNIFIED-GATEWAY-ARCH.md`、`AGENT-WIRING.md`、`NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md` §3.6 / §6、`GATEWAY-UPSTREAM-NETWORK.md`

## 附录 C：V17 供应商域补齐（O1/O2/O5/O6，2026-12-22）

> 状态：现行（本轮在 `crates/buddy-switch-core/src/modules/providers*.rs`、`src-tauri/src/commands/providers.rs`、`src/lib/api/providers.ts`、`src/v4/features/providers/**` 落地；新 Tauri 命令注册 patch 由主 Agent 合入 `src-tauri/src/lib.rs`）。

- **O5 `modelsUrl`（显式模型列表 URL）**：`ProviderRecord.models_url`（serde `modelsUrl`，`providers.rs:61`）。保存时字段存在即覆盖，空串/null 清除；非空走 `http::validate_probe_url`（http(s)、禁内嵌凭据、http 仅回环）。拉取/测试候选由 `providers_http.rs::models_url_candidates_with_override`（`:102`）构造：覆写非空时**只返回该地址**，否则回退 base 推导（`probe`/`fetch_models` 均透传 `models_url`）。前端表单 `modelsUrlText`（`providers-form.ts:23`）+ 抽屉输入框（`ProviderFormDrawer.tsx:413`），「从上游抓取模型」透传该字段。
- **O6 自定义 Logo（data URI 内联 PNG）**：`ProviderRecord.logo_data_url`（`logoDataUrl`，`providers.rs:65`）。参考 cc-switch `services/provider/icon.rs` 的「记录内 data URI」形态（非独立文件存储）；core `validate_logo_data_url`（`providers.rs:792`）做前缀 `data:image/png;base64,` + 字符串 ≤64KB + base64 解码 + PNG magic + IHDR 宽高 1–256 校验（不引 `png` crate）。前端 `providers-logo-upload.ts` 用 canvas 缩到 ≤96×96 PNG（输出 ≤64KB，逐级降尺寸），抽屉预览/上传/清除（`ProviderFormDrawer.tsx:316`），卡片 `ProviderLogo` 优先渲染 `<img>`（`providers-logos.tsx:250`）。
- **O1 并发测速**：`providers_http.rs::speedtest_endpoints(_async)`（`:555`），每端点热身一次后计时，超时钳制 2–30s（默认 8），错误固定中文分类且**不回显 URL**（防 query 内 Key 泄漏）。Tauri 命令 `gateway_providers_speedtest`（`commands/providers.rs:353`，spawn_blocking）；前端 wrapper `speedtestGatewayProviders`（`src/lib/api/providers.ts:177`）桌面专属、`isWebui()` 早退返回 `unsupported`；卡片「测速」按钮 + 结果行（`ProviderCard.tsx:247`）。
- **O2 纯可达性探活**：`providers_http.rs::reachability_check(_async)`（`:699`）。语义对齐 cc-switch `services/stream_check.rs`：GET baseUrl 只读响应头，**任意 HTTP 状态（含 401/403/404/5xx）即可达**，超时类失败重试 1 次，TTFB >6000ms 标 degraded；不发模型请求、不带鉴权。Tauri 命令 `gateway_providers_stream_check`（`commands/providers.rs:372`）；前端 wrapper `streamCheckGatewayProvider`（`providers.ts:199`）；卡片「连通探活」按钮 + 结果行。
- **O3 `switch_provider`（产品模型差异，本轮不新增）**：cc-switch `commands/provider.rs:250` 的语义是「写目标 App 的 live 配置（settingsConfig/env）并切当前供应商」。我方供应商台账是统一网关上游，App 配置写入由 Agent 绑定线（`agent_bindings_apply`，`src-tauri/src/commands/skills.rs:259`）承担，供应商启用由 `gateway_providers_save {id,enabled}` + 网关池生效；在允许域内已等价覆盖「启用/停用 + 绑定应用」，不新增跨线写第三方 App 配置的命令。
- **O4 `authBinding` 行级绑定（产品决策，本轮不新增写字段）**：参考 `src/lib/authBinding.ts:14` 读 `meta.authBinding={source,authProvider,accountId}`（Copilot 回退 `githubAccountId`）。我方 V8 账号池 `UnifiedGatewayPool`（`src/lib/api/gateway.ts:321`）按平台 `target` 命名空间分组，仅覆盖 WB/Trae/Qoder 订阅账号，与用户自建 provider 之间**没有 providerId↔accountId 关联**；新增只写不消费的 `authBinding` 字段会成为死字段。落点建议：产品确认后，优先在 `providers-impact.ts` 只读 join 池账号（登录态/冷却/重登）展示，不新增第二套写绑定。
- **O8 端口错误码 Tauri 真机 IPC 验证（环境限制）**：v16 已完成 core/前端单测与错误码映射；本轮 `cargo check -p buddy-switch-rust` 被他线在途文件 `src-tauri/src/window_state.rs` 的 E0382 阻断（与 provider 域无关），provider 命令文件零诊断。真机桌面冒烟（保存端口冲突/占用错误码经 IPC 到 toast）需人工在可编译宿主上执行。

## 附录 D：V17.2 阶段 1（O3 拍板 / O4 只读 join / O5 增强 / O6 图标库 / O8 命令层测试，2026-12-22）

> 状态：阶段 1 已落地**后端 + 文档 + 独立纯函数 + Rust 测试**；前端表单/卡片接线、Tauri 命令注册留阶段 2（主 Agent 协调，补丁清单见 `.tmp/v17-handoff/followup2-v5-phase1.md`）。本轮未做任何 git 写操作。

### D.1 O3 决策拍板：**不新增 `switch_provider`**

用户裁决（v17.2）：不重复造命令，用现有等价路径覆盖「启用/停用供应商 + 绑定应用」：

1. **供应商启停**：`gateway_providers_save { id, enabled }`（`src-tauri/src/commands/providers.rs`，core `providers::save` 部分合并；停用后 `sync_after_mutation` 对账网关端口）。
2. **应用绑定**：`agent_bindings_apply`（`src-tauri/src/commands/skills.rs:259`，Agent 绑定线，写第三方 App live 配置并落 applied 台账）。

全仓 grep `switch_provider` / `switchProvider` / `activate_provider` 在本仓 `crates/`、`src-tauri/`、`src/` **0 命中**（仅参考目录 `D:\tmp\cc-switch-ref` 存在）。参考语义差异（`D:\tmp\cc-switch-ref\src-tauri\src\commands\provider.rs:250`）：cc-switch 的 `switch_provider` 会**写目标 App 的 live 配置（settingsConfig/env）并切换当前供应商**，还附带 Codex 历史桶迁移、Agy 登录态等副作用；本仓对应能力分属「统一网关供应商启停」（provider 域）与「Agent 绑定应用」（agent_wiring 域），在 provider 域再造一条跨线写第三方 App 配置的命令会形成第二套写路径与双写漂移，故明确不新增。

### D.2 O4 `authBinding`：只读 join 落地（不新增写字段）

- 新文件 `src/v4/features/providers/providers-auth-binding.ts`（**纯函数**，未改 `providers-impact.ts`）+ 同目录 `providers-auth-binding.test.ts`。
- 输入：平台供应商卡最小结构（`{ id, namespaces?, enabled?, accountCount? }`，兼容 `ProviderPlatformProjection`）+ `UnifiedGatewayPool[]`（`src/lib/api/gateway.ts:321`）。
- 匹配键：`pool.target === platform.id` 或 `pool.namespaces` 包含 `platform.id`（`findPoolsForPlatform`）；多池命中合并账号行与池级计数。
- 输出 `ProviderAuthBindingStatus`：`matched / poolTarget / accountCount / availableCount / loggedIn / cooling / disabled / needsRelogin / excluded / accounts / reason`。**无匹配池时 `matched=false`、计数全部 `null`、`loggedIn=null`（未知，不伪造 0 或 false）**；池命中但缺账号与计数时同样保持 `null`（数据不足）。
- 计数优先级：池级五态摘要（`total/available/cooling/disabled/needs_relogin`）> 账号行旗标聚合；`accounts` 只输出裁剪摘要（uid/name/status/credits/五旗标）。
- 组件接线（`ProviderCard` 账号状态行、`useProvidersTab` 投影注入）留阶段 2；本阶段不新增任何后端 `authBinding` 写字段。

### D.3 O5 增强：自定义 UA / 请求头 / 非聊天模型过滤

`ProviderRecord` 新增三个可选字段（serde camelCase，`crates/buddy-switch-core/src/modules/providers.rs`）：

| JSON 字段 | Rust 字段 | 语义 |
|---|---|---|
| `userAgent` | `user_agent: Option<String>` | 自定义 UA；null/空白清除；≤512 字符且必须为合法 HTTP 头值（拒 CR/LF 注入） |
| `requestHeaders` | `request_headers: Option<BTreeMap<String,String>>` | 自定义头对象；null/空对象清除；≤64 条、名 ≤256B、值 ≤16KB，逐条过 `HeaderName/HeaderValue` 校验 |
| `includeNonChatModels` | `include_non_chat_models: Option<bool>` | `false`（缺省）时抓取/探活过滤已知非聊天模型；显式 `true` 保留 |

- 保存校验错误码：`provider_user_agent_invalid`、`provider_request_headers_invalid`（`upsert_record` 合并段，校验先于写盘）；`test`/`models` 直连 payload 走同一校验口径（`resolve_probe_target` 返回 `Result<ProbeTarget,_>`）。
- 请求透传：`providers_http::ModelFetchOptions`（`user_agent` / `request_headers` / `include_non_chat_models`），`probe`/`fetch_models` 及其 async 实现统一经 `apply_fetch_options` 附加（自定义同名头覆盖客户端默认值，属用户显式配置）。
- 脱敏：新增 `redact_known_secrets`，在响应体片段嵌入错误消息前替换 API Key 与全部自定义头值（≥4 字符才替换，避免误伤）；本仓 HTTP 层原本不打印请求头，此处补齐错误回显脱敏。
- 非聊天过滤口径（对齐参考 `model_fetch.rs:47-65,244-291`）：仅当条目 `supported_endpoint_types`（兼容 camelCase `supportedEndpointTypes`）为数组且**首元素**命中 `image-generation` / `openai-video` / `embeddings` / `jina-rerank` 时丢弃；字段缺失、形状不符、主类型未知一律保留（不造假、不误杀）；纯字符串模型条目无元数据，一律保留。
- 测试：core `providers` 模块覆盖字段往返/非法 UA/超条数/超长名值/非对象/清除；`providers_http` 覆盖过滤矩阵、校验边界、脱敏、本地 mock server 验证 UA 与自定义头实际发出。

### D.4 O6 `custom_icons` 图标库：core 侧最小形态

- 存储：`config::store_dir()/custom_icons.json`（`CustomIconsFile { version, icons: Vec<CustomIconRecord> }`，camelCase）。与参考 `D:\tmp\cc-switch-ref\src-tauri\src\services\provider\icon.rs` 存 settings 键 `custom_icons` 的差异：本仓 provider 域 JSON 文件存储与 `providers.json` 一致，且 settings 模块不在本轮允许改动域。
- 条目：`{ id, name, data, createdAt }`；`data` 复用 `validate_logo_data_url`（内联 PNG data URI，前缀/大小/magic/IHDR 校验）；名称非空 ≤40 字符；库上限 64（`provider_custom_icons_full`）。
- core API（宿主入口，Tauri 命令与 server handler 共用）：`custom_icons_list` / `custom_icons_upsert`（按 id 更新；无 id 按 data 去重返回 `existed:true`；否则新增到最前）/ `custom_icons_delete`（幂等，不存在返回 `{ok:false}`）；`_at` 变体接受路径供 tempdir 单测。
- Tauri 命令薄包装已加于 `src-tauri/src/commands/providers.rs`：`gateway_providers_custom_icons_list/upsert/delete`（spawn_blocking）。**命令注册（`src-tauri/src/lib.rs` invoke_handler）留阶段 2**（lib.rs 本轮禁改）。
- 边界：本轮**不做前端图标选择器**（`ProviderFormDrawer` 图标库网格/上传/选择），阶段 2 接线；已保存的 `custom_icons.json` 不影响既有 `logoDataUrl` 供应商字段。

### D.5 O8 命令层自动化冒烟（可自动化部分）

`src-tauri/src/commands/providers.rs` 新增 `#[cfg(test)] mod tests`：

- 隔离 `BUDDY_SWITCH_HOME`（`TempHome` + 复用 `crate::TEST_HOME_LOCK` 串行化进程级环境变量），不写真实用户目录；
- `save_invalid_port_returns_coded_error_chain`：`dedicatedPort:99` → Err 文本以 `[provider_port_invalid]` 开头（core 写盘前拒绝，命令原样透传）；
- `save_conflict_port_returns_coded_error_chain`：core 种子占用 5800 后，第二条同端口 save → `[provider_port_conflict]`；
- `disable_existing_provider_command_path_does_not_panic`：停用既有供应商走完整命令函数返回 `enabled:false`（无 dedicatedPort → `sync_after_mutation` 对账 desired 为空，不绑定端口）；
- `delete_existing_and_missing_command_paths_do_not_panic`：删除存在记录 `{ok:true}`、删除不存在幂等 `{ok:false}`；
- `delete_platform_id_returns_readonly_code`：`wb-cn` → `[provider_readonly]`。

真机 GUI / IPC 到前端 toast 的端到端冒烟（含 `mapDedicatedPortSaveError` 映射）仍需在可编译宿主人工执行；前端映射已有 `providers-logic.test.ts` 覆盖（阶段 2 可核查补充 Logo 上传测试）。

### D.6 阶段 2 补丁清单（主 Agent 协调，本轮未碰）

1. `src-tauri/src/lib.rs`：注册 `gateway_providers_custom_icons_list/upsert/delete` 三条命令；评估 `scripts/check-scope-registry.cjs` 命令白名单是否需同步（该脚本本轮禁改）。
2. `src/lib/api/providers.ts`（并行 Agent 拥有）：O5 三字段类型 + `userAgent/requestHeaders/includeNonChatModels` 透传；O6 三个 customIcons wrapper。
3. `src/v4/features/providers/providers-form.ts` / `ProviderFormDrawer.tsx`：O5 表单（UA、头键值编辑器 ≤64、非聊天过滤开关）+ O6 图标库选择器；保存载荷对齐 D.3/D.4 契约。
4. `useProvidersTab.ts` / `ProviderCard.tsx`：注入 `joinProviderAuthBindings` 结果，卡片账号状态行（三态徽标 + 冷却/待重登/停用计数）；`providers-impact.ts` 如需扩展 `poolPlatforms` 投影 `accounts` 五态（当前仅 `target/namespaces/accountCount`）。
5. `ProvidersTab.render.test.tsx` / `providers-logic*.ts`：阶段 2 接线后的组件测试。
6. 真机冒烟：端口冲突/非法端口 toast、Logo 上传、图标库增删选、多屏/DPI 等环境限制项（见 V5 报告 §5.5）。
