# Magpie 能力移植与插件化平台方案

> 状态：**待拍板**（2026-12-17）· 输入：[`docs/history/reference-magpie-2026-12-17.md`](../history/reference-magpie-2026-12-17.md)（magpie 对照调研）、[`NEXT-DIRECTIONS-2026-12.md`](NEXT-DIRECTIONS-2026-12.md)（§6 红线）、[`PLATFORM-PLUGIN-MANIFEST.md`](PLATFORM-PLUGIN-MANIFEST.md)（既有插件骨架 E1–E5）。
> 本稿是「**移植什么 + 怎么插件化**」的总设计；拍板后拆成各期任务，改行为时同步改对应 spec。本文的「阶段」与调研报告的 M1–M3 对齐：**P0 底座 → P1 健壮性 → P2 差异化 → P3 深化 → P4 开放**。
> 超越路线（magpie 没有的功能：品类痛点 P1–P12 与拓展方向 D1–D10）见 [`CATEGORY-EXPANSION-2026-12.md`](CATEGORY-EXPANSION-2026-12.md)。

---

## 1. 目标与非目标

### 1.1 目标

1. **把 magpie 已被验证的「网关产品化」能力搬进本仓**：中间件管线、隐私遮罩、确定性路由规则与策略、协议互转与跨作用域降级、首字节前故障转移、上下文洞察与可解释路由、Agent Wiring 2.0。
2. **本项目正式插件化**：从「manifest 骨架 + 硬编码适配器」升级为「**一份清单 + 一个受控扩展点**」的插件平台——平台、出口、入口、协议、中间件、路由、客户端接入都在同一套注册表、权限、审计与界面里；官方内置插件与外部插件走同一契约。
3. **不丢本仓的魂**：账号治理、合规风控、本地可信（静态加密、零遥测、不静默失败）是底座不是插件；任何移植不得削弱。

### 1.2 非目标（沿 `NEXT-DIRECTIONS` §6 与调研报告 §4）

| 不做 | 原因 |
|:--|:--|
| 70+ 供应商 / 100+ Agent 适配 | 维护面反噬；长尾走通用 OpenAI / Anthropic 兼容端点 |
| LLM 意图路由（每请求多一次模型调用） | 与「省额度」对立 + 延迟 + 消息外发；只做确定性规则 |
| 早期插件市场 / 远程清单下载 / 云侧同步 | 先本地插件与随仓官方插件；分发等 P4 之后 |
| 任意脚本执行面默认开放 | 威胁模型未拍板前外部插件**默认不加载、不执行**（P4 才开放受限 sidecar） |
| 读取客户端登录态自动扩池、模拟桌面客户端类 provider | 凭据红线 + 合规风控红线 |
| 遥测 / 商业合作位 / 标价跳转 | 本仓零遥测、非商业定位 |
| 本地小模型 PII 检测（1.6 GB，CPU 慢） | v1 隐私遮罩只做规则 + 自定义词/正则 |

### 1.3 不可退让的红线（每个工作包验收必查）

- 新自动开关**默认关**；写前备份、预检失败 0 写入；新能力必须回答「失败时用户怎么知道」。
- **凭据红线**：清单/日志/审计/插件参数不得出现凭据键名或明文凭据；账号库仍由核心加密，插件不得直接读写其他作用域的账号库。
- 既有冻结接口不改名：`platforms/<id>/manifest.json`、`plugins/<id>/manifest.json`、`plugin_state.json`、`plugin_audit.jsonl`、6 个核心作用域 id、`err.*` 错误信封、`route_decisions.jsonl` 旧行可读。
- `auto_failover` 默认关、裸模型名 400、命名空间精确匹配、网关默认关。

---

## 2. 总体架构：插件平台

### 2.1 一座主机，七类插件，三种运行形态

```
┌──────────────────────────── 前端（React / Tauri WebView）────────────────────────────┐
│  插件管理（按域分页）· 选项表单（optionsSchema 渲染）· 路由规则编辑 · 路由解释 · 审计      │
└───────────────────────────────────▲──────────────────────────────────────────────────┘
                                    │ Tauri command / HTTP API（同一套 core 服务）
┌───────────────────────────────────┴──────────────────────────────────────────────────┐
│                        PluginHost（buddy-switch-core/src/modules/plugin_host）         │
│  PluginRegistry  ·  LoadGate（enable→trust→pin→kind→权限→端点） ·  CapabilityBroker     │
│  MiddlewareChain ·  RouteRuleEngine ·  ProtocolRegistry ·  WiringRegistry               │
│  PluginAudit（plugin_audit.jsonl） ·  PluginState（plugin_state.json，含 options）       │
└───────▲───────────────────▲───────────────────▲───────────────────▲──────────────────┘
        │ builtin           │ declarative       │ sidecar(P4)       │ wasm(预留，不排期)
┌───────┴───────────┐ ┌─────┴─────────┐ ┌───────┴───────────┐ ┌─────┴─────────┐
│ Rust trait 实现    │ │ 纯清单 + 配置  │ │ stdio JSON-RPC 2.0│ │ 未评估         │
│ 官方，全部热路径     │ │ 规则模板/别名  │ │ 外部，宿主代理能力  │ │               │
└───────────────────┘ └───────────────┘ └───────────────────┘ └───────────────┘
```

**插件 = 一份清单（`manifest.json`）+（可选）一个适配器实现 + 一组被宿主审批的扩展点。**

### 2.2 扩展点矩阵（七类 `kind`）

| `kind` | 做什么 | 扩展点 / 钩子 | 运行形态（v2） | 现有载体 | 阶段 |
|:--|:--|:--|:--|:--|:--:|
| `platform` | 平台插件：账号库 + 签到 + 额度 + 切号 + 会话复制 | `platform.detect / import / checkin / quota / switch / sessionCopy` | builtin / sidecar | 6 个核心作用域 + 3 外部平台；`minimax-code` 占位 | 已有；P0 注册 |
| `export` | 出口插件：账号源 → 网关（第三方余额/独立协议） | `export.quota`、`export.relay`（或走统一网关命名空间） | builtin / sidecar | `EXTERNAL-CREDITS` | 已有；P0 注册 |
| `entry` | 入口插件：客户端 → 网关的入口协议面 | `entry.handle(path, body)`（通常由 protocol 插件组合） | builtin / declarative | 三条产品线网关 + 统一网关 | P0 注册；P3 扩 |
| `protocol` | 协议适配：入站 Chat / Messages / Responses / Gemini ↔ 上游协议 | `ProtocolAdapter::decode_request / encode_request / decode_stream_event / encode_stream_event` | builtin | `gateway/src/protocol/*`（3 种） | P0 注册；P3 补 Gemini |
| `middleware` | 网关中间件：请求改写、流式事件、响应收尾 | `on_request` / `on_event` / `on_response` | builtin（热路径）；sidecar 仅非流式 `on_request` / `on_response`（P4） | **无**（本方案新增） | P1 |
| `routing` | 路由：`Strategy`（排序/权重）与 `Rule`（确定性条件 → 动作） | `strategy.rank(candidates, ctx)`；规则为声明式 DSL（P1） | builtin + declarative | `account_strategy.rs` / `pick.rs` / `model_route.rs` | P1–P2 |
| `wiring` | 客户端接入目标：探测 / 计划 / 写入 / 校验 / 还原 / 漂移 | `wiring.detect / plan / apply / verify / restore / drift` | builtin（+ declarative 元数据） | `agent_wiring`（4 目标） | P0 注册；P2 升 2.0；P3 扩 |

> `kind` 与 `runtime` 正交：`kind` 回答「扩展什么」，`runtime` 回答「在哪执行」。旧 v1 的 `kind: "script"` 迁移为「`runtime: "sidecar"` + `kind: "export"`」；v1 清单一律按原语义读入（见 §2.5）。

### 2.3 三种运行形态与安全边界

| 形态 | 谁用 | 能力 | 边界 |
|:--|:--|:--|:--|
| **builtin** | 官方核心能力（随仓编译） | 完整 Rust trait、可进热路径 | 与核心同等信任；仍需声明 `hooks` / `onError` / 审计项；中间件必须声明超时与失败语义 |
| **declarative** | 外部贡献的「无代码插件」：别名映射、路由规则模板、wiring 元数据、展示文案、选项默认值 | 只有数据，没有执行 | 由宿主 schema 校验；不联网、不读文件、不碰凭据；默认关 |
| **sidecar**（P4） | 外部平台 / 出口 / 非流式中间件 | stdio 上逐行 JSON-RPC 2.0；**能力全部经宿主代理** | 需显式启用 + 显式信任 + SHA-256 钉扎（建议签名）；不继承环境变量；工作目录限定 `~/.buddy-switch/plugin_data/<id>/`；崩溃退避禁用；**永远拿不到明文凭据** |
| **wasm**（预留） | 未评估，不排期 | — | 未来若要「不可信中间件」，再评估 WASM 组件（能力由宿主导入） |

**CapabilityBroker 是插件化的安全核心**——插件不直接接触 store / 账号库 / HTTP 客户端，只调用宿主暴露的受控 API：

| 宿主 API | 典型签名（伪代码） | 授权依据 | 说明 |
|:--|:--|:--|:--|
| `config.read / write` | `read(scope) -> RedactedConfig` | `permissions.readConfig / writeConfig` | 写入走预检 + 备份 + 原子写 |
| `accounts.list` | `list(scope) -> Vec<AccountView>` | `permissions.readConfig` | 只返回脱敏视图（uid、label、健康态），**无 token** |
| `quota.read` | `quota(scope, uid) -> QuotaView` | `permissions.readConfig` + 端点放行 | 统一归一化额度结构 |
| `action.checkin` / `action.switch` | `do_action(scope, uid, Action)` | `permissions.checkin / switchAccount` | 由核心执行既有流程；插件只拿结果 |
| `http.request` | `http(endpointId, method, path, headers?, body?) -> Resp` | `endpoints` 白名单 + `permissions.network` | 宿主代发，强制端点匹配、大小/超时上限；不允许任意 host |
| `settings.read / write` | `settings(ns) -> Value` | `permissions.settings` | 插件自己的选项，JSON Schema 校验 |
| `audit.emit` | `audit(event)` | 总是允许 | 只追加到 `plugin_audit.jsonl`，字段由宿主裁剪 |

### 2.4 清单 v2（`schemaVersion: 2`）

既有 v1 字段（`id/name/kind/level/enabled/permissions/trust/endpoints/compat/note`）全部保留；新增字段如下。**`platforms/schema.json` 与 `plugins` 校验共用同一个 `manifest.v2.schema.json`**（放 `platforms/manifest.v2.schema.json`，`check:platforms` 扩为 `check:manifests`）。

```json
{
  "schemaVersion": 2,
  "id": "mw-history-trim",
  "name": "历史裁剪",
  "kind": "middleware",
  "runtime": "builtin",
  "apiVersion": 1,
  "version": "1.0.0",
  "level": "official",
  "enabled": false,
  "order": 40,
  "hooks": ["on_request"],
  "onError": "keep",
  "timeoutMs": 50,
  "permissions": {
    "readConfig": false, "writeConfig": false,
    "switchAccount": false, "checkin": false,
    "gatewayBody": true, "gatewayStream": false,
    "settings": true, "network": []
  },
  "endpoints": [],
  "optionsSchema": {
    "type": "object",
    "properties": {
      "maxToolLength": { "type": "integer", "minimum": 200, "default": 12000, "title": "超长工具结果截断阈值" },
      "collapseBlankLines": { "type": "boolean", "default": true }
    }
  },
  "defaultOptions": { "maxToolLength": 12000, "collapseBlankLines": true },
  "compat": { "minApp": "2026.12.171100", "protocols": ["chat", "messages", "responses"] },
  "risk": "low",
  "trust": { "trusted": true, "sha256": null }
}
```

| 字段 | 必填 | 说明 |
|:--|:--:|:--|
| `schemaVersion` | ✅ | `2`；加载器同时接受 `1`（按 v1 语义，`runtime` 默认 `builtin`） |
| `kind` | ✅ | `platform / export / entry / protocol / middleware / routing / wiring`（旧 `script` 读作 `export + sidecar`） |
| `runtime` | ✅ | `builtin / declarative / sidecar`（`wasm` 预留枚举，加载器拒绝） |
| `apiVersion` | ✅ | 宿主 API 版本；不匹配 ⇒ 拒绝并写 `api_mismatch` 审计 |
| `version` | ✅ | 插件语义版本；用于选项迁移与审计 |
| `order` | 中间件必填 | 链路顺序；同序按 id 字典序（确定性） |
| `hooks` | 按 kind | `on_request / on_event / on_response`；`strategy.rank` 等由 kind 决定 |
| `onError` | 中间件必填 | `keep`（fail-open，保持原请求/事件）或 `reject`（返回错误）；**隐私类强制 `reject`（fail-closed）** |
| `timeoutMs` | 中间件必填 | 1–2000，默认 50；总链上限 150 ms（见 §3.1） |
| `permissions` | ✅ | v1 四项保留；新增 `gatewayBody` / `gatewayStream` / `settings` / `network`（端点 id 数组），全部 `serde(default)` |
| `endpoints` | — | 端点白名单（host 前缀 + 允许路径前缀）；空 = 不允许外联 |
| `optionsSchema` / `defaultOptions` | — | JSON Schema 子集（object/properties/type/enum/min/max/title/description）；前端自动渲染表单 |
| `compat` | ✅ | 既有 `versions / fingerprints / refreshWindow`，v2 增 `minApp` / `protocols` |

**落点**：`crates/buddy-switch-core/src/modules/plugins.rs`（结构体扩字段 + `runtime` / `hooks` / `options_schema`）、`platforms/schema.json`、`scripts/check-platforms.cjs`（校验 v1/v2、kind×runtime 合法性、中间件必填项、凭据键 0 命中）。

### 2.5 加载裁决、状态与审计（在既有骨架上扩展）

沿用现有五道门 `enable → trust → pin → kind → 权限 → 端点`，新增两道：

```
manifest 解析(schema v1/v2) → 出厂 enabled? 否(外部默认) → 用户启用? → 显式信任?
→ SHA-256 钉扎(有则比) → kind×runtime 允许? → apiVersion 兼容? → 权限声明覆盖 hooks? → 端点放行?
→ 进入注册表（builtin 直接注册；sidecar 首次调用才拉起）
```

| 存储 | 位置 | 内容 |
|:--|:--|:--|
| `plugin_state.json` | store 根（已有） | `enabled`、`order`、每个插件 `options`（覆盖 `defaultOptions`）、信任/钉扎用户决策、上次加载错误 |
| `plugin_audit.jsonl` | store 根（已有） | 事件：`load_decision` / `enable` / `disable` / `deny`(原因码) / `invoke`(id, hook, ms, mutated 字段路径) / `timeout` / `crash` / `option_change`；**禁写正文与凭据** |
| `~/.buddy-switch/plugins/<id>/manifest.json` | 外部插件（已有，默认不加载） | v2 清单 +（sidecar）`bin/` 与入口命令 |
| `~/.buddy-switch/plugin_data/<id>/` | 新增（P4） | sidecar 私有工作目录 |
| `middleware.json` / `route_rules.json` / `privacy_mask.json` / `profiles.json` | store 根（新增） | 用户可读写的功能配置；与插件 `options` 的关系见各节 |

**热更新**：设置保存 / 规则保存 / 插件启停通过 `PluginHost::reload()` 原子替换 `Arc<Snapshot>`（网关请求只读快照），无需重启进程；旧快照在飞行请求结束后释放。

### 2.6 内置插件清单（P0 先注册，行为 0 变化）

P0 只做「注册、影子校验、零回归」，不改执行语义——现有硬编码表保留一轮，作为对照源（沿用 `platforms/` 影子双读模式）。

| 域 | 内置插件 id | 对应现有代码 | 钩子 / 形态 |
|:--|:--|:--|:--|
| protocol | `proto-openai-chat`、`proto-anthropic-messages`、`proto-openai-responses`（P3 增 `proto-gemini`） | `gateway/src/protocol/{openai,anthropic,responses}.rs` | builtin |
| routing strategy | `strategy-current`、`strategy-pinned`、`strategy-max-credits`、`strategy-random`、`strategy-sequential`（后续增 `strategy-weight/fast/fit/drain/pace-drain`） | `gateway/src/account_strategy.rs` + `pool/pick.rs` | builtin |
| middleware | `mw-model-map`、`mw-param-override`、`mw-history-trim`、`mw-think-tags`、`mw-empty-reply`、`mw-codex-history`、`mw-system-prompt`、`mw-privacy-mask` | **新增** | builtin |
| wiring | `wiring-claude-code`、`wiring-codex`、`wiring-opencode`、`wiring-dsh`（P3 增 `wiring-gemini-cli`） | `agent_wiring` + `agent_wiring.rs` | builtin |
| entry | `entry-unified`、`entry-workbuddy`、`entry-trae`、`entry-qoder` | `unified/routes.rs`、三平台网关 | builtin |
| platform / export | 既有 6 作用域 + 3 外部平台 + `minimax-code` | 不变 | builtin / v1 清单 |

> 命名规则：内置插件 id 用 `域-短名`（kebab-case），与外部插件同命名空间；冲突时内置优先并在扫描阶段报 `id_conflict`。

### 2.7 前端与命令面（新增）

- **插件管理**（现有设置页分区升级）：按 `kind` 分页（平台 / 出口 / 入口 / 协议 / 中间件 / 路由 / 客户端接入）；每行展示：来源（内置 / 本机外部）、分级、信任态、钉扎、版本、`runtime`、启用开关、排序（中间件 / 规则）、**选项表单（`optionsSchema` 渲染）**、审计按钮、`loadError` 标红。
- **中间件页**：链路顺序可视化（拖拽排序）、每项 `onError / timeoutMs` 只读展示、试运行（dry-run：给一段样本请求，显示改写前后字段路径差异，**不显示正文**）。
- **路由规则页**：可视化规则列表（字段路径选择 + 条件 + 动作 + 优先级），保存即热更新；先出原型（`docs/prototype/` + `verify-*.cjs`）。
- **新增 Tauri command / HTTP API**（命名沿用既有 `list_plugins` 风格）：
  - `get_plugin_detail(id)`、`set_plugin_options(id, options)`、`list_plugin_audit(filter)`
  - `get_middleware_chain()`、`set_middleware_order(ids)`、`dry_run_middleware(sample)`
  - `get_route_rules()`、`set_route_rules(rules)`、`list_route_rules_trace(limit)`
  - `get_privacy_mask_config()`、`set_privacy_mask_config(cfg)`、`list_privacy_mask_audit()`
  - `get_wiring_profiles()` / `apply_wiring_profile(id)`（P2）
- 每个新命令必须进 `scripts/check-api-contract.cjs` 的契约表（`check:api`）。

---

## 3. Magpie 能力移植设计（工作包）

> 每个工作包包含：目标、方案、数据/配置、落点、验收。**默认关**、**留审计**、**失败可读**是共同前提。

### 3.1 WP-A 网关中间件管线 + 7 个内置中间件（P1）

**目标**：在请求/流式事件/响应三处提供稳定、可审计、可关闭的改写链；把跨客户端/跨协议的水土不服收进中间件，而不是散落在各 relay。

**链路顺序（内置默认，可拖拽覆写）**

| 顺序 | id | 钩子 | 作用 | 默认 | 关键点 |
|--:|:--|:--|:--|:--:|:--|
| 0 | `mw-model-map` | on_request | 别名 / 重定向（`/pattern/` 支持按正则）；回复仍报请求时的模型名 | 关 | 扩展现有 `model_route::resolve_alias`（当前默认空表）；映射表来自 options |
| 10 | `mw-privacy-mask` | on_request / on_event / on_response | 隐私遮罩 / 回填（见 WP-B） | 关 | **fail-closed**：`onError: "reject"`，异常 503 |
| 20 | `mw-system-prompt` | on_request | 按 client / 模型注入固定指令（append / prepend / replace） | 关 | 不允许覆盖已有 system 之外的内容（仅追加或整体替换需显式） |
| 30 | `mw-param-override` | on_request | 按模型/条件覆盖 `max_tokens`、`temperature`、`top_p`、`reasoning_effort`；支持 set / delete | 关 | 仅改数值/枚举白名单字段，不改结构 |
| 40 | `mw-history-trim` | on_request | 折叠空行；去重系统提示；去重连续重复消息；`maxToolLength` 截断超长工具结果（词边界） | 关 | 不动 tool_call 与 tool_result 的配对；被截断处加明确标记 |
| 50 | `mw-codex-history` | on_request | 切换供应商后清理 Responses 历史密文 / 条目 ID，保留工具调用配对 | 关 | 只作用于 `responses` 协议 |
| 60 | `mw-think-tags` | on_event / on_response | `<think>` 提取 / `reasoning_content` ↔ thinking 块互转 | 关 | 只对声明兼容的协议对生效（`compat.protocols`） |
| 70 | `mw-empty-reply` | on_event / on_response | 只有 reasoning 没有正文时丢弃尾部，让客户端重试而不是停住 | 关 | 仅当「完整回复无 text」时生效；有 tool_call 不丢 |

**语义**

- 每个 `on_request` 中间件拿 `&mut RequestCtx { protocol, client, namespace, model, body: serde_json::Value, ... }`；返回 `Continue` / `Reject(code, msg)`。
- **超时**：单个 50 ms（`timeoutMs` 可调 1–2000），整链 150 ms；超时按 `onError` 处理并写审计 `timeout`。
- **流式**：`on_event` 只允许 O(1) 轻操作（回填 / 标签改写 / 空回复判定），不得缓冲整段（隐私遮罩的跨 chunk 缓冲长度为最长占位符 − 1）；事件钩子异常 → **原事件照发** + 审计 `error`（隐私遮罩除外：fail-closed 中断并返回错误事件）。
- **不静默**：`route_decisions.jsonl` 增可选字段 `middleware: [{id, hook, ms, fields: ["messages[3].content"]}]`（只记字段路径，不记值）；中间件报错计 `middlewareErrors` 计数。
- **热更新**：`PluginHost::reload()` 原子替换快照。

**落点**：`crates/buddy-switch-gateway/src/middleware/{mod.rs, chain.rs, model_map.rs, param_override.rs, history_trim.rs, think_tags.rs, empty_reply.rs, codex_history.rs, system_prompt.rs}`；挂点在 `unified/routes.rs` 与三平台 relay 的公共转发函数（P0 先埋三个 no-op 挂点）。核心侧 `modules/plugin_host/middleware.rs`（注册表 + 选项 schema + 审计事件）。

**验收**：Chat / Messages / Responses × 流式 / 非流式 golden 各 1 组；中间件 panic / 超时 / Reject 三条失败路径单测；关闭时请求字节不变（对拍）；审计无正文；`npm run build` 全绿。

---

### 3.2 WP-B 隐私遮罩（P2，差异化）

**目标**：守住「凭据 / 敏感信息不出本机」的最后一公里——出站 prompt 里夹带的密钥与敏感串在发往上游前被替换为稳定占位符，回复（含流式文本与 tool-call 参数）里再换回原值；**遮罩链路异常时宁可不发**。

**数据流**

```
请求进入 → [检测器: 内置规则 + 自定义词/正则] → 命中值 → 占位符映射表
          → 替换为 {{KIND_8位}} → 发往上游（prompt cache 稳定：同值同占位）
上游回复 → 文本/流式 delta/tool_calls.arguments 增量回填 → 返回客户端
```

**配置** `privacy_mask.json`（store 根）：`{ enabled: false, mode: "mask" | "warn" | "block", builtinRules: {...}, custom: [{name, pattern, flags, action}], allowlist: [...], auditRetentionDays: 30 }`。三态：`mask` 替换继续；`warn` 仅记审计继续（调试用）；`block` 命中即拒绝（422 `err.privacy.blocked`，不发给上游）。

**关键设计**

- **检测**：v1 只做规则：`sk-` 前缀、`Bearer …`、PEM 私钥块、JWT、`xxx_token=`/`xxx_key=` 赋值、邮箱、带校验位的卡号 / 证件号；自定义词 / 正则（按 RE2 兼容语法，限长 256，防回溯爆炸——用 `regex` crate 的线性时间引擎）。**不做本地小模型检测**。
- **占位符稳定**：`{{<KIND>_<8位base32>}}`，由「进程内随机盐 + HMAC-SHA256(值)」派生 ⇒ 同值同占位（缓存前缀不变），进程重启即失效；映射表仅在内存（LRU 50k / TTL 24h），**不落盘**。
- **回填**：非流式整体替换；流式**跨 chunk 缓冲**（保留最长占位符长度 − 1 的尾串）；`tool_calls[].function.arguments` 增量同样回填。**跳过** `thinking` / `redacted_thinking` 块（不能破坏签名），跳过图片/二进制块。
- **fail-closed**：开启后若检测器 / 映射表不可用或回填失败 ⇒ 响应 503 `err.privacy.mask_failed`，**绝不按原文发出**；审计只记类型 / 长度 / 前 3 位 / 占位符。
- **审计视图**（观测 › 遮罩）：按请求 / 按值两条视角，显示「厂商实际收到了什么」（遮罩后的文本快照，仅内存最近 N 条 / 审计只留元数据）；保留 30 天；原值 0 落盘（测试断言）。
- **与其它中间件关系**：顺序在 `model-map` 之后、其他改写之前；`warn` 模式不修改 body。

**落点**：`gateway/src/middleware/privacy_mask.rs`；`core/src/modules/plugin_host/privacy_mask.rs`（配置 / 审计 / 统计）；前端 `src/components/gateway/privacy-mask-view.tsx` + 观测页签；设置页卡片。`route_decisions` 记 `privacyMasked: n`（计数）。

**验收**：五条链回填测试（Chat / Messages / Responses × 流式 / 非流式 + tool_calls + thinking 不破坏）；同值同占位；缓存前缀稳定性测试；fail-closed 503；审计原值 0 命中；`warn` 不改 body；`block` 422 不发上游。

---

### 3.3 WP-C 路由：策略、确定性规则、缓存经济学（P1–P2）

**C1 策略扩展（`routing` builtin，P2）**——只扩枚举与排序，不动硬约束（disabled / 冷却 / needs_relogin / model_allowed 仍由现有谓词先过滤）：

| 策略 | 语义 | 数据来源 | 优先级 |
|:--|:--|:--|:--:|
| `Weight` | 显式权重 1–1000，均匀穿插（平滑加权轮询） | 账号管理页权重字段 | 高 |
| `Fast` | 最近 TTFT / 吞吐滑动窗口排序 | `proxy_kpi.rs` 已有指标 | 中 |
| `Fit` | 选能装下本次请求上下文的最小窗口候选 | 模型目录 context window + 请求 token 估算 | 中 |
| `Drain` / `PaceDrain` | 一个用到尽再换、不反悔；`PaceDrain` 用「剩余额度 ÷ 距重置小时数」排序 | 额度账本 + 重置时间 | 中 |
| `Cheap` / `FreeCheap` | **暂缓**：订阅号池边际成本为 0；待引入 API Key 供应商再做 | 价格表 | 低 |

**C2 确定性规则（P2，`route_rules.json` + 纯函数引擎）**——零模型调用、零新增延迟：

```json
{
  "version": 1,
  "rules": [
    { "id": "compact-cheap", "enabled": false, "order": 10,
      "when": { "compact": true }, "then": { "prefer": ["trae-global"], "preserveTurn": true } },
    { "id": "long-context", "enabled": false, "order": 20,
      "when": { "tokensGte": 180000 }, "then": { "require": { "contextWindowGte": 200000 } } },
    { "id": "image-route", "enabled": false, "order": 30,
      "when": { "hasImage": true }, "then": { "prefer": ["workbuddy-cn"] } },
    { "id": "night-cheap", "enabled": false, "order": 40,
      "when": { "timeRange": ["23:00", "07:00"] }, "then": { "prefer": ["qoder-cn"] } }
  ]
}
```

- `when` 固定字段：`protocol`（chat/messages/responses）、`client`、`tokensGte`、`hasImage`、`reasoning`、`compact`、`cwdPrefix`、`timeRange`、`weekdays`。**不支持任意表达式 / 脚本**（拒绝 JS 表达式）。
- `then`：`prefer`（候选命名空间/模型排第一，其余按原策略故障转移）、`require`（硬过滤，如最小上下文窗口）、`preserveTurn`（一轮内不换模型——默认 true，保缓存）。
- 求值时机：鉴权 + 命名空间解析后、选号前；**按 order 首条命中**；命中信息写 `route_decisions.rules = [{id, order}]`；`rules` 未命中不产生任何调用。
- 兼容：规则指向的命名空间不存在 / 模型被禁用 ⇒ 规则视为不命中并写 `rule_skipped`（不静默）。

**C3 粘性的缓存经济学（P1）**：现有 `sticky.rs` 固定 TTL；改为参考上次成功请求的 `cachedTokens / promptTokens`（账本三桶已有）——缓存命中 < 5% 且其它候选权重更高 / 更临期 ⇒ 允许正常轮换，不再死守旧号；命中良好则继续粘住。决策写 `stickyReason`（`"cache-worth" | "cache-not-worth" | "ttl" | "unavailable"`）。**正面回应 #286 类「权重被粘性绕过」投诉。**

**C5 路由组 / 虚模型（P2，`route_groups.json`）**：把 magpie 的「命名路由组」落到现有的模型别名机制上——客户端只认一个虚模型名（如 `coding` / `vision` / `fast`），统一网关解析成有序候选 `<namespace>/<model>` + 组级策略：

```json
{ "version": 1, "groups": [
  { "id": "coding", "strategy": "sequential", "stickyMode": "auto",
    "members": ["workbuddy-cn/glm-5", "trae-global/kimi-k2", "qoder-cn/qwen3-coder-plus"],
    "fallbackOn": ["quota", "rate_limit", "model_not_found"] }
] }
```

- 组级 `strategy` 复用 C1 同一套枚举（不再另造池）；`stickyMode` 增 `auto / session / turn / off / strict` 五档（`auto` = C3 缓存经济学；`strict` 只在不换就会失败时才换）；组可嵌套一层（最多 2 层，防环）。
- 解析入口：`model_route::resolve_alias` 先查别名表 → 再查 `route_groups` → 都未命中保持「裸模型名 400」不变；决策写 `route_decisions.group`。
- 组定义可由 declarative 插件提供（无代码数据）；内置组不预置，由用户创建 / 导入。

**C6 模型目录（P1 起增量）**：`Fit`、`require.contextWindowGte`、`vision` 规则都依赖模型元数据——数据来源固定为：本仓 `catalog.rs` 已有条目 + 平台 manifest 声明 + 用户覆写（`model_meta` 覆写文件，键为 `<namespace>/<model>`：`contextWindow` / `supportsVision` / `supportsTools` / `supportsReasoning`）。缺失时相关规则/策略**不生效并写 `meta_missing`**（不猜、不静默）。

**明确不做（C4）**：LLM 意图路由（§6 拍板）。若未来重开：仅本地小模型、默认关、只做建议不自动切。

**落点**：`gateway/src/route_rules.rs`（求值纯函数 + 单测）；`gateway/src/route_groups.rs`；`account_strategy.rs` 增枚举；`pool/pick.rs` 策略分支；`sticky.rs` 五档；`route_decision.rs` 增 `rules / group / stickyReason / middleware` 字段（`#[serde(default)]`）；前端路由规则页（P2）+ 原型。

**验收**：规则按序首条命中；未命中零副作用；`preserveTurn` 一轮内不换；上下文 95% 只切更大窗口；旧 `route_decisions.jsonl` 行可读；看板可筛规则命中。

---

### 3.4 WP-D 协议互通：Gemini 入口 + 跨作用域降级补全（P0 边界测试 → P3 功能）

- **P0（先写测试再补语义）**：`routes/cross.rs` 目前只支持 OpenAI 形态入口跨平台降级（文件头自述）；先补「首字节前失败才能降级」「降级目标协议不支持时返回 `err.protocol.unsupported`（含下一步），不得静默 5xx」两条契约与故障注入测试。
- **P3**：
  - `protocol` 插件补 `proto-gemini`：入站 `/v1beta/models/{model}:generateContent` 与 `:streamGenerateContent?alt=sse`；`ProtocolAdapter` 统一四协议 × 四协议的请求 / 流式事件转换（先声明支持矩阵，未覆盖组合显式 400）。
  - 跨作用域降级走 `TranslationBridge`：入口协议 → 上游 OpenAI 形态 →（若目标平台非 OpenAI 形态）反向流式转换；无转换器 ⇒ 明确不支持。
  - 覆盖消息级：tools / tool_result 配对、thinking、图片（base64 / URL）。
- **验评**：每对协议至少 1 组 golden（请求 + 流式事件 + 工具调用）；不支持组合的错误条目进 `err.*` 契约。

---

### 3.5 WP-E 故障转移与 SSE 健壮性（P1，P0 级止血）

| 项 | 方案 | 依据 |
|:--|:--|:--|
| **首字节前重试契约** | 状态机 `PreFirstByte → Streaming → Done`；只有 `PreFirstByte` 可换号 / 重试；已写出首字节后绝不换号，只能发明确错误事件。写故障注入测试 | magpie「回复第一个字节到达 Agent 之前换号重试」 |
| **冷却与退避** | `Retry-After` / 重置头精确冷却；按错误类分桶（`quota_exhausted` / `rate_limited` / `auth`）；退避逐次加长、**一次成功降一档**（不清零）；冷却状态持久化，重启首请求不再撞已知耗尽号 | magpie #10497/#10496/#10509 教训 |
| **SSE 解析器** | 单遍增量状态机：lone CR / CRLF / 心跳注释 / 空 `data:` / 多行 data / 跨 chunk UTF-8 / `[DONE]`；禁止逐行全量 revalidate（O(n)） | magpie #10520/#10499 |
| **错误信封** | 限流 / 额度 / 鉴权 / 模型不存在 / 协议不支持分流；`err.*` 机器码 + 中文说明 + 下一步 | 本仓既有契约 |
| **性能** | 网关大请求体路径扫描一遍；中间件与遮罩预算（单中间件 50 ms、整链 150 ms） | 调研 §6 |

**落点**：`gateway/src/failover.rs`、`routes/cross.rs`、`routes/relay.rs`（或统一转发公共函数）、SSE 解析器；新增 `gateway/tests/` 或对应 `#[cfg(test)]` golden。**验收**：见上表每条至少有 1 个自动化用例；重启场景用持久化冷却文件模拟。

---

### 3.6 WP-F Agent Wiring 2.0（P2–P3）

| 项 | 方案 | 落点 |
|:--|:--|:--|
| **F1 方案（Profiles）** | `profiles.json`：把「4 个客户端接入配置 + Key 绑定（`client / model_plan / models`）+ 模型映射 + 路由规则引用」存为命名方案，一键全量切换；不存明文 Key（只存 key id）；导出走既有加密备份口径 | `agent_wiring` core + 前端接入页；`get_wiring_profiles / apply_wiring_profile` |
| **F2 单会话 overlay 启动器** | `buddy-switch run <target> [-- args]`：本次进程用环境变量叠加网关地址/令牌/模型，**不改任何客户端配置文件**；进程退出即失效。处理 Windows 参数透传 | 新 CLI 子命令 + `agent_wiring::overlay_env` |
| **F3 字节级配置保真** | 只改必要键；注释 / 顺序 / 缩进保留；每次重读文件；原子写。Codex TOML 用 `toml_edit`；JSONC 用 span 级 patch（引入或自写小解析器），替换当前「重排 / 标记块」限制 | `agent_wiring` 的 patcher 模块 |
| **F4 配置导入（只读）** | 从 Claude Code / Codex / CC Switch 读 base URL / 模型作为「已有端点」条目；不接管密钥、不改对方文件 | 接入向导一步 |
| **F5 漂移判定收口** | 只比对托管键 / 托管块指纹；忽略其他工具写的 history 等无关文件；0 误报 | `agent_wiring::drift`（对应 magpie #10506 教训） |
| **F6 目标扩展** | 优先 `wiring-gemini-cli`；其余一律给「通用 OpenAI / Anthropic 端点」复制片段 + 测通，不追数量 | 新 `wiring-*` 内置插件 |

**验收**：4 目标 plan/apply/verify/restore 回归不退化；注释保真快照测试；overlay 启动器后 `settings.json` 哈希不变；漂移误报 0。

---

### 3.7 WP-G 可观测与上下文洞察（P2–P3）

| 项 | 方案 | 阶段 |
|:--|:--|:--:|
| **G1 单请求路由解释** | 观测页点最近一次请求：候选 → 规则命中 → 冷却/排除原因 → 换号 → TTFT/总耗时/缓存三桶；顶部三计数「请求 / 改道（换号）/ Agent 可见错误」；数据只读 `route_decisions.jsonl` + 请求日志 | P2 |
| **G2 请求归档（默认关）** | 环形保留（上限 1 GiB，超限删最早）；**遮罩后**落盘、仅本人可读；把 Trae 的 `capture` 统一到统一网关；「抓取接下来 N 条」开关 + 导出前自动脱敏 | P2 |
| **G3 上下文洞察** | 解析提示词构成：system / tools（按 MCP 服务器分组）/ 指令与 skills / 工具读入文件 / 其他工具输出 / 对话；占比 + 评分（缓存读到多少、起步轻重、上下文涨得多快、失败多少）；原文只留内存最近 N 条，**落盘只存名称与计数** | P3 |
| **G4 OTLP 导出（默认关）** | 用户指定 collector；字段：client、命名空间、模型、Key 名、tokens、状态、耗时、估算成本；默认不带正文 | P3 |
| **G5 用量增量** | 按 client / key / model 视图、CSV 导出；无样本保持「—」不写 0 | P2 |

**落点**：`src/components/gateway/route-observability.tsx` 扩展 + 新「单请求详情」组件；`core/src/modules/route_decision.rs` 字段扩展；新 `core/src/modules/request_archive.rs`、`context_insight.rs`、`otlp.rs`（后两者 P3）。**验收**：归档原值 0 命中（遮罩后）；未开启归档时零磁盘增长；OTLP 关闭时零外联。

---

### 3.8 WP-H 工程形态（P3）

- **H1 CLI 对等**：`buddy-switch accounts list/use`、`checkin`、`quota`、`gateway keys`、`route rules`、`log [-f]`、`doctor`；与 core / server 共用实现（不复制逻辑）。`run` 子命令见 WP-F2。
- **H2 daemon / 便携 / 数据目录**：`daemon install`（systemd / launchd / Windows 服务）、便携模式（exe 同级 `data/`）、数据目录迁移。
- **H3 外部备份目标**：既有 `.buddy-backup`（PBKDF2 + AES-256-GCM）已闭环；只补「导出到用户指定目录 / 网盘同步目录」，不做 WebDAV / S3 多协议。
- **H4 不做**：TUI（webui + CLI 覆盖）；不搬 Sigstore attestation 整套（本仓已有更新包签名校验）。

### 3.9 WP-I 插件治理与外部插件开放（P0 标签 → P4 sidecar）

- **P0**：manifest v2 + `risk` 标签 + 一键停用；外部插件目录默认不加载（既有）；前端展示「封号风险说明 + 官方替代方案」。社区事实（`antigravity` 因模拟客户端封号下架；`agy-cli` 改驱动本机已登录官方 CLI）→ 本仓准入门槛维持「合规风险可控」，并对「驱动官方 CLI」类渠道优先评估。
- **P4（威胁模型拍板后）——sidecar 运行时**：
  - 入口：清单声明 `runtime: "sidecar"`、`entry: ["bin/xxx", "--stdio"]`；宿主 `Command::new(entry)`，`env_clear()` + 固定白名单变量，cwd = `~/.buddy-switch/plugin_data/<id>/`，stderr 截断记日志（不含正文）。
  - 协议：**NDJSON 的 JSON-RPC 2.0**：`initialize(manifest, hostApiVersion)` → `initialized` → 调用 `middleware.onRequest` / `middleware.onResponse` / `platform.*` / `export.*`；**P4 v1 不支持流式 `onEvent`**（IPC 成本 + 语义复杂）。
  - 超时：initialize 5 s；每次调用默认 150 ms（中间件）/ 30 s（平台动作，可配）；超时按 `onError` 处理并审计；调用失败 / 崩溃 ⇒ 退避禁用（1 min 起逐次加倍，上限 30 min），审计 `crash`。
  - 授权：全部经 CapabilityBroker；插件拿不到明文凭据与原始账号库；`http.request` 仅限 `endpoints` 白名单；写操作走既有预检 + 备份。
  - 信任流：查看清单 + 权限 + 端点 + SHA-256 → 用户勾选「信任并启用」→ 若 `trust.sha256` 为空则写入当前目录哈希（钉扎）；哈希不符拒绝并标红。
  - 永不提供：远程下载 / 自动更新 / 市场（P4 之后另议）。
- **验收**：一个官方示例 sidecar 插件（只做 `on_request` 注入一个备注头）走通「清单 → 信任 → 启用 → 调用 → 审计 → 超时 → 崩溃禁用」全链；未信任 / 钉扎不符 / 权限未声明 / 端点未放行四道拒绝路径各有单测；`check:manifests` 通过。

---

## 4. 数据与契约增量（汇总）

| 新增/扩展 | 形状（要点） | 迁移/兼容 |
|:--|:--|:--|
| `manifest v2` | 见 §2.4；`schemaVersion: 2` | v1 照读；`platforms/schema.json` 保留 v1 定义 + 新增 `manifest.v2.schema.json` |
| `plugin_state.json` | 增 `options: {pluginId: Value}`、`trusted`、`sha256` | 旧字段不动；`#[serde(default)]` |
| `plugin_audit.jsonl` | 新事件类型 `invoke / timeout / crash / option_change / id_conflict / api_mismatch` | 旧行可读（`#[serde(default)]`） |
| `middleware.json` | `{ "order": ["mw-model-map", ...], "disabled": [] }`；每插件 options 在 `plugin_state.json` | 无旧文件；缺省用内置默认顺序 |
| `privacy_mask.json` | 见 §3.2 | 新增 |
| `route_rules.json` | 见 §3.3 | 新增；规则引擎无副作用 |
| `route_groups.json` | 见 §3.3 C5（虚模型 → 有序候选 + 组级策略 + stickyMode） | 新增（P2）；未命中保持裸模型名 400 |
| `model_meta.json` | 用户覆写模型元数据（`contextWindow / supportsVision / supportsTools / supportsReasoning`） | 新增（P2） |
| `profiles.json` | `{ "profiles": [{ "id", "name", "targets": {...}, "bindings": {...}, "ruleSet"?: "..." }] }` | 新增（P2） |
| `route_decisions.jsonl` | 增可选 `traceId / group / rules / middleware / stickyReason / privacyMasked / failover[]` | `#[serde(default)]`，旧行可读 |
| 错误码 | `err.plugin.*`（`denied / api_mismatch / timeout / crashed`）、`err.privacy.*`（`mask_failed / blocked`）、`err.protocol.unsupported`、`err.route.rule_invalid` | 全部登记进 `err.*` 契约与 `check:api` |

---

## 5. 分期路线图与并行工作流

### 5.1 阶段（与调研报告 M1–M3 对齐，多一个 P0 底座与 P4 开放）

| 阶段 | 周期（估） | 内容 | 出口条件（DoD） |
|:--|:--:|:--|:--|
| **P0 插件底座** | 1–2 周 | `plugin_host` 核心（Registry / LoadGate / CapabilityBroker / Audit / Snapshot 热更新）；manifest v2 + `check:manifests`；七类 `kind` 的 trait 已定义；既有 protocol / strategy / wiring / entry / platform 影子注册（行为 0 变化）；网关三处 no-op 中间件挂点；`route_decisions` 字段扩展；前端插件管理分域骨架 | 既有全量测试 + `npm run build` 通过；新旧对拍零差异；v1/v2 清单都能读；`check:manifests` 红灯测试（坏清单被拒）通过 |
| **P1 健壮性 + 中间件** | ≈2 周 | WP-E（首字节前契约、Retry-After / 退避降档 / 冷却持久化、SSE golden）；WP-A 首批 3 个中间件（`model-map` / `param-override` / `history-trim`）+ 管线与 dry-run API；C3 缓存经济学粘性；F5 漂移判定收口 | 故障注入用例全绿；中间件开关默认关；P95 增量预算达标（单中间件 ≤ 5 ms，整链 ≤ 150 ms 超时上限） |
| **P2 差异化** | ≈4 周 | WP-B 隐私遮罩全链路 + 审计页；WP-C 策略扩展 + 规则引擎 + 规则页；WP-A 其余 4 个中间件；WP-F F1 方案 + F2 overlay 启动器；WP-G G1 单请求解释 + G2 请求归档（默认关） | 五条链回填测试通过；规则首条命中且零副作用；归档 / 审计原值 0 命中；原型 `verify-*.cjs` 通过 |
| **P3 深化** | ≈6 周 | WP-D `proto-gemini` + 跨作用域降级；WP-F F3 字节级保真 + F4 配置导入 + F6；WP-G G3 上下文洞察 + G4 OTLP；WP-H CLI / daemon / 便携；WP-I 风险标签 | 每协议对 golden 齐；注释保真快照通过；OTLP / 归档默认关零外联 |
| **P4 外部插件开放** | 威胁模型拍板后另估 | sidecar 运行时 + CapabilityBroker 全量授权 + 示例插件 + 信任 / 钉扎流 | 示例插件全链 + 四道拒绝路径单测；无市场 / 无自动更新 |

### 5.2 并行工作流（给多 agent 执行时的拆分；文件所有权不重叠）

| 工作流 | 范围 | 亲自动的文件（所有权） | 依赖 |
|:--|:--|:--|:--|
| **WS-0** | P0 插件底座（必须先做，冻结接口） | `core/src/modules/plugins.rs`、`core/src/modules/plugin_host/*`、`platforms/manifest.v2.schema.json`、`scripts/check-platforms.cjs`、`gateway/src/middleware/mod.rs`（trait 定义） | 无 |
| **WS-1** | 中间件 7 个 builtin | `gateway/src/middleware/{model_map,param_override,history_trim,think_tags,empty_reply,codex_history,system_prompt}.rs` + 对应测试 | WS-0 冻结 trait 与挂点 |
| **WS-2** | 隐私遮罩 | `gateway/src/middleware/privacy_mask.rs`、`core/src/modules/plugin_host/privacy_mask.rs`、`src/components/gateway/privacy-mask-view.tsx` | WS-0 + WS-1 管线 |
| **WS-3** | 路由策略 + 规则 + 缓存经济学 | `gateway/src/route_rules.rs`、`account_strategy.rs`、`pool/pick.rs`、`sticky.rs`、`route_decision.rs`、路由规则 UI | WS-0 冻结快照与决策字段 |
| **WS-4** | 网关健壮性 + 协议 | `gateway/src/failover.rs`、`routes/cross.rs`、`routes/relay*.rs`、`protocol/*`、SSE 解析器 | WS-0 挂点；与 WS-1/2 只通过中间件链交互 |
| **WS-5** | Wiring 2.0 + 可观测 + CLI | `agent_wiring*`、`src/components/gateway/route-observability.tsx`、`core/src/modules/request_archive.rs`、`context_insight.rs`、`otlp.rs`、CLI 子命令 | WS-3 决策字段 |
| **WS-6** | 测试 / 验收（独立复核） | 新增 `scripts/check-manifests` 之外的黑盒脚本、故障注入样本；只读其他工作流代码，发现的问题回给对应 WS | 各阶段产出 |

**并行规则**：WS-0 先行；P1 起 WS-1 / WS-4 / WS-3(C3) 可并行（改动文件不重叠，公共入口由 WS-0 先在 P0 埋好）；WS-2 依赖 WS-1 的管线；WS-5 依赖 WS-3 的 `route_decision` 字段；共享的 `unified/routes.rs` 只在 P0 由 WS-0 改一次挂点，之后各工作流不改该文件（中间件通过 trait 注入，规则通过 `route_rules` 调用）。每个工作流交付必须：单测 + 契约（`check:api` / `check:manifests`）+ 文档同步 + 发布说明片段。

### 5.3 每项完成的统一 DoD

1. 新开关默认关；关闭时旧行为对拍字节不变。
2. 单测 / golden（协议转换、SSE、遮罩回填）；有 UI 的先原型 + `verify-*.cjs`。
3. 审计不含正文与凭据；`contains_credential_key` 对新增文本 0 命中。
4. `npm run build` 全绿；新契约进 `scripts/check-api-contract.cjs` 与 `docs/README.md`。
5. 失败路径有机器可读 `err.*` 与「下一步」。

---

## 6. 测试与门禁增量

| 门禁 / 测试 | 覆盖 | 阶段 |
|:--|:--|:--:|
| `check:manifests`（由 `check:platforms` 扩展） | v1/v2 解析；`kind × runtime` 合法；中间件必填 `order / onError / timeoutMs / hooks`；权限字段；凭据键 0 命中；内置 id 不冲突 | P0 |
| `check:api` 契约表 | 新 Tauri command / HTTP API 与 `err.*` 错误码 | P0 起每期 |
| 网关 golden 套件 | 协议对（Chat ↔ Messages ↔ Responses ↔ Gemini）× 流式 / 非流式 / tool_calls / thinking；lone CR、心跳、跨 chunk UTF-8、超大单行 JSON | P1 / P3 |
| 故障注入 | 上游 402/429/5xx、`Retry-After`、重置头、首字节后断流、中间件 panic / 超时 / Reject、遮罩异常 | P1–P2 |
| 遮罩隐私测试 | 同值同占位、缓存前缀不变、5 链回填、审计原值 0 命中、fail-closed 503、`warn` 不改 body | P2 |
| 路由规则单测 | 序命中、非法规则拒绝、未命中零副作用、`preserveTurn`、`fit` 边界 | P2 |
| 配置保真快照 | JSONC（注释 / 顺序 / 缩进）、TOML（`toml_edit`）、overlay 后文件哈希不变 | P3 |
| 原型断言 | 路由规则页 / 中间件页 / 遮罩页（`docs/prototype/` + `verify-*.cjs`） | P2–P3 |
| 性能预算 | 单中间件 50 ms、整链 150 ms、P95 增量 ≤ 5 ms；SSE 解析 O(n) | P1 起 |
| 验收复核（WS-6） | 独立黑盒：新开关默认关、审计无正文、失败可读、旧行为零回归 | 每期 |

---

## 7. 风险与待拍板决策

| # | 决策点 | 建议 | 影响 |
|:--:|:--|:--|:--|
| D1 | 外部插件运行时：sidecar JSON-RPC vs WASM vs 永不开放 | **sidecar（P4）**，CapabilityBroker 代理一切；WASM 预留不排期 | 决定 P4 形态与社区贡献门槛 |
| D2 | manifest v2 迁移时机 | **P0 一次性**：`schemaVersion: 2` 新增字段 + v1 兼容读；既有清单不强制改写 | 影响 `check:platforms`、前端与文档 |
| D3 | 6 个核心平台适配器是否也注册为 builtin 插件 | **P0 影子注册**（行为 0 变化） | 决定插件管理页是否统一展示平台 |
| D4 | 隐私遮罩是否从 P2 前置到 P1 | 若优先面向 Docker / 远程用户，可前置；否则按排期 | 影响 M1 范围 |
| D5 | 外部中间件是否允许流式 `on_event` | **P4 v1 不允许**（仅 `onRequest` / `onResponse` 非流式） | 影响 sidecar 协议 |
| D6 | 路由规则 DSL 是否要表达式扩展 | **不要**；固定字段白名单，拒绝任意表达式 | 防御复杂度与脚本注入 |
| D7 | 请求归档容量与保留 | 默认关；1 GiB 环形；遮罩后落盘；仅本人可读 | 隐私与磁盘 |
| D8 | 外部插件是否允许自带 UI | **不允许**；只允许 `optionsSchema` 表单 | 安全面 |
| D9 | 许可合规 | 参考 magpie 行为 + Rust 重写；如引用任何 MIT 代码，登记 `THIRD_PARTY_NOTICES` 并保留声明 | 法务 |

**风险提示**

1. **复杂度反噬**：magpie 7,089 open issues 的教训——每加一层扩展点，先回答「失败时用户怎么知道」。P0/P1 宁可不加功能，也要把对拍、门禁、审计做稳。
2. **热路径性能**：中间件与遮罩必须在 O(n) 单遍内完成、可超时、可关；整链 150 ms 是硬上限。
3. **安全语义**：改写类中间件 fail-open（保原文 + 审计）；隐私遮罩 fail-closed（503，不发原文）——两者不可混用。
4. **插件边界**：外部插件永远拿不到明文凭据；账号库仍由核心加密与读写；跨作用域严格隔离。
5. **时效**：magpie 日更，具体行为以 `reference-magpie-2026-12-17.md` 抓取为准，落地时再核对。

---

## 8. 验收指标（方案是否成功）

| 指标 | 基线（2026-12-17） | 目标（P3 末） |
|:--|:--|:--|
| 网关请求可解释率（有 `route_decisions` 且含规则 / 中间件 / 换号字段） | 关键路径有，字段不全 | **100%** |
| 中间件 / 遮罩热路径开销 | — | 单中间件 ≤ 50 ms 超时、整链 ≤ 150 ms；P95 增量 ≤ 5 ms |
| 配置漂移误报数 | 未统计 | **0** |
| 隐私遮罩审计原值落盘数 | — | **0** |
| 兼容性 / 凭据 / 路由 / 稳定性类 open issue 占比 | 约 13 / 21 | 持续下降 |
| 插件清单：注册的内置扩展点数（protocol / strategy / middleware / wiring / entry 等） | 0（硬编码） | 七类 `kind` 全部注册；外部插件仍默认不加载 |
| 新功能「失败时用户怎么知道」覆盖率 | — | **100%** |