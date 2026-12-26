# NEXT-DIRECTIONS 第二期·上：插件平台 v2 与 Magpie 能力移植

> 状态：待拍板（2026-12-17）
>
> 所属系列：[总纲与来源台账](NEXT-DIRECTIONS-2026-12.md) · 前置：[第一期实施基线](NEXT-DIRECTIONS-PHASE1-2026-12.md) · 配套：[第二期·下 品类痛点与拓展方向](NEXT-DIRECTIONS-PHASE2-EXPANSION-2026-12.md)
>
> 本册对应原《Magpie 能力移植与插件化平台方案》全部内容（已并入；原独立稿已删除）。阶段编号统一为 **S0–S4**（原 P0–P4），工作包编号 **WP-A～WP-I** 不变，待拍板编号与第二期·下共用 **DP-1～DP-9**。

**来源依据**：主来源为 G13 magpie、G14 magpie-community/plugins、G15 usemagpie.ai 官方文档（详见 [reference-magpie-2026-12-17.md](../history/reference-magpie-2026-12-17.md)）；另参考 G02 Qwitch 插件 V2 与加密备份、G03 claude-code-router 日志与 Key 配额、G04 ccLoad 冷却 / 预算 / 占位符。来源编号见总纲附录 A，映射见附录 B。

---

## 1. 目标、非目标与红线

### 1.1 目标

1. **把 magpie 已被验证的「网关产品化」能力搬进本仓**：中间件管线、隐私遮罩、确定性路由规则与策略、协议互转与跨作用域降级、首字节前故障转移、上下文洞察与可解释路由、Agent Wiring 2.0。
2. **本项目正式插件化**：从「manifest 骨架 + 硬编码适配器」升级为「**一份清单 + 一个受控扩展点**」的插件平台 —— 平台、出口、入口、协议、中间件、路由、客户端接入都在同一套注册表、权限、审计与界面里；官方内置插件与外部插件走同一契约。
3. **不丢本仓的魂**：账号治理、合规风控、本地可信（静态加密、零遥测、不静默失败）是底座不是插件；任何移植不得削弱。

### 1.2 非目标

| 不做 | 原因 |
|:--|:--|
| 70+ 供应商 / 100+ Agent 适配 | 维护面反噬；长尾走通用 OpenAI / Anthropic 兼容端点 |
| LLM 意图路由（每请求多一次模型调用） | 与「省额度」对立 + 延迟 + 消息外发；只做确定性规则（G15 `intent` 明确不采用） |
| 早期插件市场 / 远程清单下载 / 云侧同步 | 先本地插件与随仓官方插件；分发等 S4 之后 |
| 任意脚本执行面默认开放 | 威胁模型未拍板前外部插件**默认不加载、不执行**（S4 才开放受限 sidecar） |
| 读取客户端登录态自动扩池、模拟桌面客户端类 provider | 凭据红线 + 合规红线（G14 `antigravity` 下架先例） |
| 遥测 / 商业合作位 / 标价跳转 | 本仓零遥测、非商业定位；不搬 magpie PostHog 默认计数 |
| 本地小模型 PII 检测（1.6 GB，CPU 慢） | v1 隐私遮罩只做规则 + 自定义词 / 正则 |

### 1.3 不可退让的红线（每个工作包验收必查）

- 新自动开关**默认关**；写前备份、预检失败 0 写入；新能力必须回答「失败时用户怎么知道」。
- **凭据红线**：清单 / 日志 / 审计 / 插件参数不得出现凭据键名或明文凭据；账号库仍由核心加密，插件不得直接读写其他作用域的账号库。
- 既有冻结接口不改名：`platforms/<id>/manifest.json`、`plugins/<id>/manifest.json`、`plugin_state.json`、`plugin_audit.jsonl`、6 个核心作用域 id、`err.*` 错误信封、`route_decisions.jsonl` 旧行可读。
- `auto_failover` 默认关、裸模型名 400、命名空间精确匹配、网关默认关。

### 1.4 三轴边界：什么该插件化、什么不该（2026-12-17 评审补充）

> 目的：防止「一切皆插件」滑向 magpie 式的插件宿主 + 市场，也防止把「数据分区 / 配置层」误做成可安装插件。

| 层 | 内容 | 是否插件 | 理由 |
|:--|:--|:--|:--|
| **内核（不可插件化）** | 账号库与凭据保险箱、账号空间（作用域）数据分区、项目 Profile 继承链、密钥加密、审计、CapabilityBroker / LoadGate、PluginHost、路由与中间件管线核心、备份 / 同步、UI 壳层 | 否，编译内置 | 安全边界；卸载 / 崩溃 / 版本错配会破坏主流程或越权 |
| **能力与适配器（可插件化）** | 平台适配（`platform`）、出口（`export`）、入口（`entry`）、协议（`protocol`）、中间件（`middleware`）、路由（`routing`）、客户端接入（`wiring`） | 是：**内置受信插件** +（S4）外部 sidecar；外部默认不加载 | 每类差异大、迭代节奏不同、可独立开关；按最小权限授权 |
| **数据与配置作用域（不是插件）** | 账号空间 / 作用域（平台 × 区域）、工作区 / 项目 Profile、个人覆写层、界面偏好 | 否 | 它们回答「数据属于谁、哪层配置生效」，不是可安装的代码；插件卸载不应丢数据或改变归属 |

**边界规则**（写入每个 manifest 的评审清单）：

1. `platform` 插件只贡献「平台声明 + 经宿主执行的签到 / 额度 / 切号适配指令」；**账号库、凭据、切号事务仍归内核**，插件经 CapabilityBroker / 宿主动作接口调用，不能直接读写 `~/.buddy-switch/` 或拿到明文 token。
2. 账号空间由「数据分区 + 绑定的平台适配器」组成，作用域选择器只列**提供账号能力的适配器**；只提供客户端接入（`wiring`）或协议（`protocol`）的能力不出现在账号空间选择器里，只在「扩展」或「配置与接入」出现。
3. 工作区是配置覆写层：运行时按请求 `cwdPrefix` / overlay 启动器解析，顶栏只显示「自动跟随」的被动指示；它不改变账号空间，也不是插件。
4. 用户界面不按 `kind` 铺导航：「扩展」页按用途分组（账号与平台 / 接入与协议 / 路由与隐私 / 导出工具），`kind`、`runtime`、`apiVersion` 等开发信息收进插件详情「技术信息」。

---

## 2. 总体架构：插件平台

### 2.1 一座主机，七类插件，三种运行形态

```text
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
        │ builtin           │ declarative       │ sidecar(S4)       │ wasm(预留，不排期)
┌───────┴───────────┐ ┌─────┴─────────┐ ┌───────┴───────────┐ ┌─────┴─────────┐
│ Rust trait 实现    │ │ 纯清单 + 配置  │ │ stdio JSON-RPC 2.0│ │ 未评估         │
│ 官方，全部热路径     │ │ 规则模板/别名  │ │ 外部，宿主代理能力  │ │               │
└───────────────────┘ └───────────────┘ └───────────────────┘ └───────────────┘
```

**插件 = 一份清单（`manifest.json`）+（可选）一个适配器实现 + 一组被宿主审批的扩展点。**

### 2.2 扩展点矩阵（七类 `kind`）

| `kind` | 做什么 | 扩展点 / 钩子 | 运行形态（v2） | 现有载体 | 阶段 |
|:--|:--|:--|:--|:--|:--|
| `platform` | 平台适配声明 + 经宿主执行的签到 / 额度 / 切号 / 会话复制指令（**账号库 / 凭据 / 事务属内核**） | `platform.detect / import / checkin / quota / switch / sessionCopy`（宿主代理执行） | builtin / sidecar | 6 核心作用域 + 3 外部平台；`minimax-code` 占位 | 已有；S0 注册 |
| `export` | 出口：账号源 → 网关（第三方余额 / 独立协议） | `export.quota`、`export.relay`（或走统一网关命名空间） | builtin / sidecar | `EXTERNAL-CREDITS` | 已有；S0 注册 |
| `entry` | 入口：客户端 → 网关的协议面 | `entry.handle(path, body)`（通常由 protocol 插件组合） | builtin / declarative | 三条产品线网关 + 统一网关 | S0 注册；S3 扩 |
| `protocol` | 协议适配：Chat / Messages / Responses / Gemini ↔ 上游协议 | `ProtocolAdapter::decode_request / encode_request / decode_stream_event / encode_stream_event` | builtin | `gateway/src/protocol/*`（3 种） | S0 注册；S3 补 Gemini |
| `middleware` | 请求改写、流式事件、响应收尾 | `on_request` / `on_event` / `on_response` | builtin（热路径）；sidecar 仅非流式 `on_request` / `on_response`（S4） | 无（本方案新增） | S1–S2 |
| `routing` | `Strategy`（排序 / 权重）与 `Rule`（确定性条件 → 动作） | `strategy.rank(candidates, ctx)`；规则为声明式 DSL（S2） | builtin + declarative | `account_strategy.rs` / `pick.rs` / `model_route.rs` | S1–S2 |
| `wiring` | 客户端接入：探测 / 计划 / 写入 / 校验 / 还原 / 漂移 | `wiring.detect / plan / apply / verify / restore / drift` | builtin（+ declarative 元数据） | `agent_wiring`（4 目标） | S0 注册；S2 升 2.0；S3 扩 |

> `kind` 与 `runtime` 正交：`kind` 回答「扩展什么」，`runtime` 回答「在哪执行」。v1 的 `kind: "script"` 迁移为 `runtime: "sidecar"` + 对应 `kind`；v1 清单一律按原语义读入（见 §2.5）。

### 2.3 运行形态与安全边界

| 形态 | 谁用 | 能力 | 边界 |
|:--|:--|:--|:--|
| **builtin** | 官方核心能力（随仓编译） | 完整 Rust trait，可进热路径 | 与核心同等信任；仍需声明 `hooks` / `onError` / 审计项；中间件必须声明超时与失败语义 |
| **declarative** | 外部贡献的无代码插件：别名映射、路由规则模板、wiring 元数据、展示文案、选项默认值 | 只有数据，没有执行 | 宿主 schema 校验；不联网、不读文件、不碰凭据；默认关 |
| **sidecar**（S4） | 外部平台 / 出口 / 非流式中间件 | stdio 逐行 JSON-RPC 2.0；能力全部经宿主代理 | 需显式启用 + 显式信任 + SHA-256 钉扎（建议签名）；不继承环境变量；cwd 限定 `~/.buddy-switch/plugin_data/<id>/`；崩溃退避禁用；**永远拿不到明文凭据** |
| **wasm**（预留） | 未评估，不排期 | — | 未来若做「不可信中间件」再评估，能力由宿主导入 |

**CapabilityBroker 是插件化的安全核心** —— 插件不直接接触 store / 账号库 / HTTP 客户端，只调用宿主暴露的受控 API：

| 宿主 API | 典型签名（伪代码） | 授权依据 | 说明 |
|:--|:--|:--|:--|
| `config.read / write` | `read(scope) -> RedactedConfig` | `permissions.readConfig / writeConfig` | 写入走预检 + 备份 + 原子写 |
| `accounts.list` | `list(scope) -> Vec<AccountView>` | `permissions.readConfig` | 只返回脱敏视图（uid、label、健康态），**无 token** |
| `quota.read` | `quota(scope, uid) -> QuotaView` | `permissions.readConfig` + 端点放行 | 统一归一化额度结构 |
| `action.checkin` / `action.switch` | `do_action(scope, uid, Action)` | `permissions.checkin / switchAccount` | 核心执行既有流程；插件只拿结果 |
| `http.request` | `http(endpointId, method, path, headers?, body?) -> Resp` | `endpoints` 白名单 + `permissions.network` | 宿主代发，强制端点匹配、大小 / 超时上限；不允许任意 host |
| `settings.read / write` | `settings(ns) -> Value` | `permissions.settings` | 插件自己的选项，JSON Schema 校验 |
| `audit.emit` | `audit(event)` | 总是允许 | 只追加到 `plugin_audit.jsonl`，字段由宿主裁剪 |

**端点归一化**：`http.request` 与 `quota.read` 端点放行共用 normalized URL 判定（scheme / host 小写、去默认端口、去 userinfo / query / fragment；host 精确匹配，path 按 `/` 边界前缀匹配，禁止任意 host）。`http.request` 同时校验清单 `endpoints` 与 `permissions.network` 两个白名单（均归一化比对；`permissions.network` 为空 = 不允许外联）。实现边界：手写解析器当前未覆盖 IPv6、百分号编码与 Unicode host（S0 记为剩余风险，S4 前补齐）。

### 2.4 清单 v2（`schemaVersion: 2`）

v1 字段（`id/name/kind/level/enabled/permissions/trust/endpoints/compat/note`）全部保留；新增字段如下。`platforms/schema.json` 与 `plugins` 校验共用同一个 `manifest.v2.schema.json`（放 `platforms/manifest.v2.schema.json`，`check:platforms` 扩为 `check:manifests`）。

**S0 校验口径（已落地）**：原始 JSON 层先做白名单字段检查（未知字段拒绝；v1 兼容键 `scopes` / `capabilities` 仍可读、v2 不再使用）、`schemaVersion` 仅允许 `1 / 2`、`id` 必须匹配 `^[a-z][a-z0-9-]*$`；v2 严格要求 `schemaVersion / kind / runtime / apiVersion / version / permissions / compat` 必填，中间件额外要求 `order / onError / timeoutMs`，隐私类中间件强制 `onError: "reject"`。`kind → hooks` 白名单：`middleware` 仅 `on_request / on_event / on_response`；`routing` 仅 `strategy.rank`；`entry` 仅 `entry.handle`；`wiring` 仅 `wiring.detect / plan / apply / verify / restore / drift`；`protocol / platform / export / script` 清单不声明钩子（动作走宿主 Broker API）。`platforms/manifest.v2.schema.json` 由 `scripts/check-platforms.cjs` 真正消费（含 `--selftest` 负 / 正例夹具），不再只是未被引用的描述文件。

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
|:--|:--|:--|
| `schemaVersion` | ✅ | `2`；加载器同时接受 `1`（按 v1 语义，`runtime` 默认 `builtin`） |
| `kind` | ✅ | 七类之一（旧 `script` 读作 `export + sidecar`） |
| `runtime` | ✅ | `builtin / declarative / sidecar`（`wasm` 预留枚举，加载器拒绝） |
| `apiVersion` | ✅ | 宿主 API 版本；不匹配 ⇒ 拒绝并写 `api_mismatch` 审计 |
| `version` | ✅ | 插件语义版本；用于选项迁移与审计 |
| `order` | 中间件必填 | 链路顺序；同序按 id 字典序（确定性） |
| `hooks` | 按 kind | `on_request / on_event / on_response`；`strategy.rank` 等由 kind 决定 |
| `onError` | 中间件必填 | `keep`（fail-open，保持原请求 / 事件）或 `reject`（返回错误）；**隐私类强制 `reject`（fail-closed）** |
| `timeoutMs` | 中间件必填 | 1–2000，默认 50；总链上限 150 ms（见 §3.1） |
| `permissions` | ✅ | v1 四项保留；新增 `gatewayBody / gatewayStream / settings / network`（端点 id 数组），全部 `serde(default)` |
| `endpoints` | — | 端点白名单（host 前缀 + 允许路径前缀）；空 = 不允许外联 |
| `optionsSchema` / `defaultOptions` | — | JSON Schema 子集（object / properties / type / enum / min / max / title / description）；前端自动渲染表单 |
| `compat` | ✅ | 既有 `versions / fingerprints / refreshWindow`，v2 增 `minApp / protocols` |

**落点**：`crates/buddy-switch-core/src/modules/plugins.rs`（结构体扩字段 + `runtime / hooks / options_schema`）、`platforms/schema.json`、`scripts/check-platforms.cjs`（校验 v1/v2、kind×runtime 合法性、中间件必填项、凭据键 0 命中）。

### 2.5 加载裁决、状态与审计

沿用现有五道门 `enable → trust → pin → kind → 权限 → 端点`，新增两道：

```text
manifest 解析(schema v1/v2) → 出厂 enabled? 否(外部默认) → 用户启用? → 显式信任?
→ SHA-256 钉扎(有则比) → kind×runtime 允许? → apiVersion 兼容? → 权限声明覆盖 hooks? → 端点放行?
→ 进入注册表（builtin 直接注册；sidecar 首次调用才拉起）
```

| 存储 | 位置 | 内容 |
|:--|:--|:--|
| `plugin_state.json` | store 根（已有） | `enabled`、`order`、每插件 `options`（覆盖 `defaultOptions`）、信任 / 钉扎用户决策、上次加载错误 |
| `plugin_audit.jsonl` | store 根（已有） | 事件：`load_decision / enable / disable / deny(原因码) / invoke(id, hook, ms, mutated 字段路径) / timeout / crash / option_change`；**禁写正文与凭据** |
| `~/.buddy-switch/plugins/<id>/manifest.json` | 外部插件（已有，默认不加载） | v2 清单 +（sidecar）`bin/` 与入口命令 |
| `~/.buddy-switch/plugin_data/<id>/` | 新增（S4） | sidecar 私有工作目录 |
| `middleware.json / route_rules.json / privacy_mask.json / profiles.json` | store 根（新增） | 用户可读写的功能配置；与插件 `options` 的关系见各节 |

**热更新**：设置保存 / 规则保存 / 插件启停通过 `PluginHost::reload()` 原子替换 `Arc<Snapshot>`（网关请求只读快照），无需重启进程；旧快照在飞行请求结束后释放。

**来源语义（S0 收口）**：启用 / 信任以宿主状态来源为准，**外部清单自声明 `enabled: true` / `trust.trusted: true` 不生效**；外部插件缺省 `disabled + untrusted`，必须由宿主状态的显式启用与信任记录过 LoadGate。内置插件由宿主标记为受信且默认启用（影子阶段仍保持行为 0 变化）。旧 v1 gate / catalog 也按来源裁决：旧公开入口（`evaluate_load / authorize / authorize_endpoint / authorize_script` 与 `PluginRuntime` 旧入口）因无来源上下文一律按 `External` fail-closed，不再按清单 `id` 把外部清单认作内置；需要内置语义的调用方走带 `source` 的 `*_s` 变体，目录组装按扫描来源显式传入 `Bundled / External`。外部条目的 `enabled / trusted` 基于状态与来源计算，不采信清单自述（无用户状态时 fail-closed 为未启用 / 未信任）；旧 v1 `PluginStateFile` 暂无独立 trusted 映射，外部插件在旧路径未接 v2 宿主信任条目前保持不可信。`plugin_state.json` 的 `load / save / validate_options` 均原子落盘（临时文件 + rename）。

### 2.6 内置插件清单（S0 先注册，行为 0 变化）

S0 只做「注册、影子校验、零回归」，不改执行语义 —— 现有硬编码表保留一轮作对照源（沿用 `platforms/` 影子双读模式）。

| 域 | 内置插件 id | 对应现有代码 | 钩子 / 形态 |
|:--|:--|:--|:--|
| protocol | `proto-openai-chat`、`proto-anthropic-messages`、`proto-openai-responses`（S3 增 `proto-gemini`） | `gateway/src/protocol/{openai,anthropic,responses}.rs` | builtin |
| routing strategy | `strategy-current`、`strategy-pinned`、`strategy-max-credits`、`strategy-random`、`strategy-sequential`（后续增 `strategy-weight/fast/fit/drain/pace-drain`） | `gateway/src/account_strategy.rs` + `pool/pick.rs` | builtin |
| middleware | `mw-model-map`、`mw-param-override`、`mw-history-trim`、`mw-think-tags`、`mw-empty-reply`、`mw-codex-history`、`mw-system-prompt`、`mw-privacy-mask`（共 8 条） | 新增 | builtin |
| wiring | `wiring-claude-code`、`wiring-codex`、`wiring-opencode`、`wiring-dsh`（S3 增 `wiring-gemini-cli`） | `agent_wiring` + `agent_wiring.rs` | builtin |
| entry | `entry-unified`、`entry-workbuddy`、`entry-trae`、`entry-qoder` | `unified/routes.rs`、三平台网关 | builtin |
| platform / export | 既有 6 作用域 + 3 外部平台 + `minimax-code`（共 34 条影子：24 条原有 + 6 作用域 + `minimax-code` + 3 外部 platform/export） | 不变 | builtin / v1 清单 |

> S0 已注册 34 条内置影子清单（含全部 platform/export 影子），每条都必须能过 LoadGate；七类 `kind` 的 trait 冻结基线位于 `crates/buddy-switch-core/src/modules/plugin_host/traits.rs`（每类都有 mock 测试覆盖）。
>
> 命名规则：内置插件 id 用 `域-短名`（kebab-case），与外部插件同命名空间；冲突时内置优先并在扫描阶段报 `id_conflict`。

### 2.7 前端与命令面（新增）

- **插件管理**（「扩展」页，按用途组织）：按用途分组筛选（全部 / 账号与平台 / 接入与协议 / 路由与隐私 / 导出工具），**不按 `kind` 铺导航**；每行展示来源（内置 / 本机外部）、分级、信任态、钉扎、版本、启用开关、排序（中间件 / 规则）、**选项表单（`optionsSchema` 渲染）**、审计按钮、`loadError` 标红；`kind` / `runtime` / `apiVersion` / `hooks` 等技术信息收进详情抽屉「技术信息」。
- **中间件页**：链路顺序可视化（拖拽排序）、每项 `onError / timeoutMs` 只读展示、试运行（dry-run：给样本请求，显示改写前后字段路径差异，**不显示正文**）。
- **路由规则页**：可视化规则列表（字段路径选择 + 条件 + 动作 + 优先级），保存即热更新；先出原型（`docs/prototype/` + `verify-*.cjs`）。
- **新增 Tauri command / HTTP API**（命名沿用既有 `list_plugins` 风格）：
  - `get_plugin_detail(id)`、`set_plugin_options(id, options)`、`list_plugin_audit(filter)`
  - `get_middleware_chain()`、`set_middleware_order(ids)`、`dry_run_middleware(sample)`
  - `get_route_rules()`、`set_route_rules(rules)`、`list_route_rules_trace(limit)`
  - `get_privacy_mask_config()`、`set_privacy_mask_config(cfg)`、`list_privacy_mask_audit()`
  - `get_wiring_profiles()` / `apply_wiring_profile(id)`（S2）
- 每个新命令必须进 `scripts/check-api-contract.cjs` 的契约表（`check:api`）。

---

## 3. Magpie 能力移植设计（工作包）

> 每个工作包包含：目标、方案、数据 / 配置、落点、验收。**默认关**、**留审计**、**失败可读** 是共同前提。

### 3.1 WP-A 网关中间件管线 + 8 条内置中间件（S1–S2）

> 来源：G13 / G15（`onRequest / onEvent / onResponse` 语义与 8 条中间件能力）；G04 隐私占位符。口径统一：旧稿标题写「7 个内置中间件」但表格列 8 条，**本版统一为 8 条**（7 条改写类 + `mw-privacy-mask`）。

**目标**：在请求 / 流式事件 / 响应三处提供稳定、可审计、可关闭的改写链；把跨客户端 / 跨协议的水土不服收进中间件，而不是散落在各 relay。

**链路顺序（内置顺序，可排序覆写）**

| 顺序 | id | 钩子 | 作用 | 默认 | 关键点 |
|:--|:--|:--|:--|:--|:--|
| 0 | `mw-model-map` | on_request | 别名 / 重定向（`/pattern/` 支持正则）；回复仍报请求时的模型名 | 关 | 扩展现有 `model_route::resolve_alias`（当前默认空表）；映射表来自 options |
| 10 | `mw-privacy-mask` | on_request / on_event / on_response | 隐私遮罩 / 回填（见 WP-B） | **开**（内置插件默认启用；控制面可关闭） | **fail-closed**：`onError: "reject"`，异常 503 |
| 20 | `mw-system-prompt` | on_request | 按 client / 模型注入固定指令（append / prepend / replace） | 关 | 不允许覆盖已有 system 之外的内容（仅追加；整体替换需显式） |
| 30 | `mw-param-override` | on_request | 按模型 / 条件覆盖 `max_tokens`、`temperature`、`top_p`、`reasoning_effort`；支持 set / delete | 关 | 仅改数值 / 枚举白名单字段，不改结构 |
| 40 | `mw-history-trim` | on_request | 折叠空行；去重系统提示；去重连续重复消息；`maxToolLength` 截断超长工具结果（词边界） | 关 | 不动 `tool_call` 与 `tool_result` 配对；截断处加明确标记 |
| 50 | `mw-codex-history` | on_request | 切换供应商后清理 Responses 历史密文 / 条目 ID，保留工具调用配对 | 关 | 只作用于 `responses` 协议 |
| 60 | `mw-think-tags` | on_event / on_response | `<think>` 提取 / `reasoning_content` ↔ thinking 块互转 | 关 | 只对声明兼容的协议对生效（`compat.protocols`） |
| 70 | `mw-empty-reply` | on_event / on_response | 只有 reasoning 没有正文时丢弃尾部，让客户端重试而不是停住 | 关 | 仅当「完整回复无 text」时生效；有 `tool_call` 不丢 |

**语义**

- 每个 `on_request` 中间件拿 `&mut RequestCtx { protocol, client, namespace, model, body: serde_json::Value, ... }`，返回 `Continue` / `Reject(code, msg)`。
- **超时**：单条默认 50 ms（`timeoutMs` 可调 1–2000），整链 150 ms 硬上限；每条实际预算 `min(timeoutMs, 剩余链预算)`，预算耗尽即按超时处理（后序中间件不再执行），并按 `onError` 处理与写审计 `timeout`。S0 说明：`spawn_blocking` 内已启动的超时任务无法被强制取消（等待其自行结束，不再阻塞请求链）；`timeoutMs=0` 沿用既有回落 50 ms 的兼容口径。
- **流式**：`on_event` 只允许 O(1) 轻操作（回填 / 标签改写 / 空回复判定），不得缓冲整段（隐私遮罩的跨 chunk 缓冲长度为最长占位符 − 1）；空链或未声明 `on_event` 时逐 chunk 恒等透传（不解析 JSON）；启用 SSE 改写时按帧跨 chunk 解析，事件钩子异常 → **原事件照发** + 审计 `error`（隐私遮罩除外：fail-closed 中断并以 `event: error` 帧携带错误码返回）。请求钩子 `Reject` 按错误码映射 HTTP 状态（见 §4）。
- **不静默**：`route_decisions.jsonl` 增可选字段 `middleware: [{id, hook, ms, fields: ["messages[3].content"]}]`（只记字段路径，不记值）；中间件报错计 `middlewareErrors`。
- **热更新**：`PluginHost::reload()` 原子替换快照。

**落点**：`crates/buddy-switch-gateway/src/middleware/{mod.rs, chain.rs, model_map.rs, param_override.rs, history_trim.rs, think_tags.rs, empty_reply.rs, codex_history.rs, system_prompt.rs}`；挂点在 `unified/routes.rs` 与三平台 relay 公共转发函数（S0 先埋三个 no-op 挂点）；核心侧 `modules/plugin_host/middleware.rs`（注册表 + 选项 schema + 审计事件）。

**验收**：Chat / Messages / Responses × 流式 / 非流式 golden 各 1 组；中间件 panic / 超时 / Reject 三条失败路径单测；关闭时请求字节不变（对拍）；审计无正文；`npm run build` 全绿。

### 3.2 WP-B 隐私遮罩（S2，差异化）

> 来源：G13 / G15（稳定占位符、流式 / 工具参数回填、fail-closed、Mask / Warn / Block、审计）；G04 隐私占位符。

**目标**：守住「凭据 / 敏感信息不出本机」的最后一公里 —— 出站 prompt 里夹带的密钥与敏感串在发往上游前被替换为稳定占位符，回复（含流式文本与 `tool_calls` 参数）里再换回原值；**遮罩链路异常时宁可不发**。

```text
请求进入 → [检测器: 内置规则 + 自定义词/正则] → 命中值 → 占位符映射表
          → 替换为 {{KIND_8位}} → 发往上游（prompt cache 稳定：同值同占位）
上游回复 → 文本/流式 delta/tool_calls.arguments 增量回填 → 返回客户端
```

**配置**（`v4-policies.json` 的 `privacy` 段，控制面热更新）：`{ maskOn: true, maskMode: "mask" | "warn" | "block", maskModel: false, maskCustom: [{label, pattern, mode}], egress: [] }`。`maskOn` 默认 **true**（内置插件 `mw-privacy-mask` 默认启用，`onError=reject`），`maskModel` 默认 false（与 Magpie `RedactModel` 默认一致，开启后自动下载 AstrLink Guard 权重）；`pattern` 在控制面是字面量（按字面量 / 词边界匹配，不是正则），规则级 `mode: "block"` 优先于全局 `maskMode`。三态：`mask` 替换继续；`warn` 仅记审计继续（调试用）；`block` 命中即拒绝（422 `err.privacy.blocked`，不发给上游）。

**实施状态（2026-12-25）**：Magpie 规则版脱敏已落地并接入数据面：`crates/buddy-switch-gateway/src/privacy_mask/engine.rs`（规则表、校验器、占位符 HMAC + 进程内映射、mask / preview / restore / scrub / RestoreWriter、phone / orderID 误报启发式、内嵌 IANA TLD + 文档文件名 + 文件后缀等邮箱判定、`allowkept` 已发送文本白名单记忆、`cleanmemo` 长文本零命中缓存、`scrubMemo` 两代记忆化、`shape` 伪形密钥与 USERNAME/IP stand-in 及跨 chunk 回填）与 `mod.rs`（JSON 树脱敏 / 回填、SSE 跨事件缓冲、`mw-privacy-mask` 中间件、HTTP 兜底 `http_privacy_guard`、maskrec 写 `<store_dir>/masking/YYYY-MM-DD.jsonl` 且不记原值）。图片脱敏在 `privacy_mask/images.rs`：识别 data URL 与 `{media_type|mimeType, data}` 图片对象，Windows 走本机 `Windows.Media.Ocr` 读字、按文本规则命中后涂黑词框并重编码为 PNG；读不出文字/无 OCR 语言包时按 Magpie 语义保持原图并记为 unread。默认 / 统一 / Trae / Qoder 路由均已接线，保存策略或网关启动时 `ensure_installed()` 热同步；`redact.key` 首次生成 UUID 后落 store 根。本地小模型在 `privacy_mask/local_model.rs`：1:1 移植 Magpie `internal/pii/astrlink.go` + `internal/pii/guard`（AstrLink Guard，QuantumNous/astrlink-guard，Apache-2.0）：SentencePiece Precompiled 归一化 + Unigram 分词、ONNX 权重读取、12 层 int8 BERT 前向（DynamicQuantizeLinear + AVX2/标量 kernel）、512 窗口重叠解码 BIO span；模型三个文件（约 39 MB）按 Magpie 固定 revision `7216b6a3b897` 与 sha256 下载到 `<store_dir>/privacy_models/astrlink-guard/7216b6a3b897/`（可用 `BUDDY_SWITCH_GUARD_DIR` 指向离线目录），`maskModel=true` 时在规则之后补充 PERSON / ADDRESS / PHONE / EMAIL / ACCOUNT / SECRET 命中（阈值 0.8，重叠规则优先），对应 Magpie `redact/model.go` 的 `modelKinds` / `modelTakes` / `modelFits` 核心过滤；权重或加载失败时退回仅规则脱敏并记录错误。`allowkept` 已按 Magpie `keptText(route, s)` 语义包含路由（`MaskOptions.route`，中间件按 协议|客户端|命名空间|模型 组合），同一文本在路由 A 遮罩过的值在路由 A 保持遮罩，换路由 / 新文本按 allow 放行。

**关键设计**

- **检测**：v1 只做规则：`sk-` 前缀、`Bearer …`、PEM 私钥块、JWT、`xxx_token=` / `xxx_key=` 赋值、邮箱、带校验位的卡号 / 证件号；自定义词 / 正则（RE2 兼容语法，限长 256，防回溯爆炸，用 `regex` crate 线性时间引擎）。**不做本地小模型检测**。
- **占位符稳定**：`{{<KIND>_<8位base32>}}`，由「进程内随机盐 + HMAC-SHA256(值)」派生 ⇒ 同值同占位（缓存前缀不变），进程重启即失效；映射表仅在内存（LRU 50k / TTL 24h），**不落盘**。
- **回填**：非流式整体替换；流式**跨 chunk 缓冲**（保留最长占位符长度 − 1 的尾串）；`tool_calls[].function.arguments` 增量同样回填。**跳过** `thinking` / `redacted_thinking` 块（不能破坏签名），跳过图片 / 二进制块。
- **fail-closed**：开启后若检测器 / 映射表不可用或回填失败 ⇒ 响应 503 `err.privacy.mask_failed`，**绝不按原文发出**；审计只记类型 / 长度 / 前 3 位 / 占位符。
- **审计视图**（观测 › 遮罩）：按请求 / 按值两条视角，显示「厂商实际收到了什么」（遮罩后的文本快照，仅内存最近 N 条 / 审计只留元数据）；保留 30 天；原值 0 落盘。
- **与其它中间件关系**：顺序在 `model-map` 之后、其他改写之前；`warn` 模式不修改 body。

**落点**：`crates/buddy-switch-gateway/src/privacy_mask/{engine.rs,mod.rs}`（实际实现）；`crates/buddy-switch-core/src/modules/plugin_host/builtin.rs` 注册 `mw-privacy-mask`（默认启用）；前端 `src/v4/features/policies/TrustPoliciesPanels.tsx` 控制面开关（保存即热生效）。后续若补审计页签 / 路由解释，再接 `route_decisions` 的 `privacyMasked: n`。

**验收**：五条链回填测试（Chat / Messages / Responses × 流式 / 非流式 + `tool_calls` + thinking 不破坏）；同值同占位；缓存前缀稳定性；fail-closed 503；审计原值 0 命中；`warn` 不改 body；`block` 422 不发上游。

### 3.3 WP-C 路由：策略、确定性规则、缓存经济学（S1–S2）

> 来源：G13 路由组 / 策略 / 规则 / 粘性缓存经济学；G06 实时额度路由；G02 逐跳观测；G03 日志字段。

**C1 策略扩展（`routing` builtin，S2）** —— 只扩枚举与排序，不动硬约束（disabled / 冷却 / `needs_relogin` / `model_allowed` 仍由现有谓词先过滤）：

| 策略 | 语义 | 数据来源 | 优先级 |
|:--|:--|:--|:--|
| `Weight` | 显式权重 1–1000，均匀穿插（平滑加权轮询） | 账号管理页权重字段 | 高 |
| `Fast` | 最近 TTFT / 吞吐滑动窗口排序 | `proxy_kpi.rs` 已有指标 | 中 |
| `Fit` | 选能装下本次请求上下文的最小窗口候选 | 模型目录 context window + 请求 token 估算 | 中 |
| `Drain` / `PaceDrain` | 一个用到尽再换、不反悔；`PaceDrain` 按「剩余额度 ÷ 距重置小时数」排序 | 额度账本 + 重置时间 | 中 |
| `Cheap` / `FreeCheap` | **暂缓**：订阅号池边际成本为 0；待引入 API Key 供应商再做 | 价格表 | 低 |

**C2 确定性规则（S2，`route_rules.json` + 纯函数引擎）** —— 零模型调用、零新增延迟：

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

- `when` 固定字段：`protocol`（chat / messages / responses）、`client`、`tokensGte`、`hasImage`、`reasoning`、`compact`、`cwdPrefix`、`timeRange`、`weekdays`。**不支持任意表达式 / 脚本**（拒绝 JS 表达式）。
- `then`：`prefer`（候选命名空间 / 模型排第一，其余按原策略故障转移）、`require`（硬过滤，如最小上下文窗口）、`preserveTurn`（一轮内不换模型，默认 true，保缓存）。
- 求值时机：鉴权 + 命名空间解析后、选号前；**按 order 首条命中**；命中写 `route_decisions.rules = [{id, order}]`；未命中不产生任何调用。
- 兼容：规则指向的命名空间不存在 / 模型被禁用 ⇒ 视为不命中并写 `rule_skipped`（不静默）。

**C3 粘性的缓存经济学（S1）**：现有 `sticky.rs` 固定 TTL；改为参考上次成功请求的 `cachedTokens / promptTokens`（账本三桶已有）—— 缓存命中 < 5% 且其它候选权重更高 / 更临期 ⇒ 允许正常轮换，不再死守旧号；命中良好则继续粘住。决策写 `stickyReason`（`"cache-worth" | "cache-not-worth" | "ttl" | "unavailable"`）。正面回应 #286 类「权重被粘性绕过」。

**C5 路由组 / 虚模型（S2，`route_groups.json`）**：把命名路由组落到现有模型别名机制上 —— 客户端只认一个虚模型名（如 `coding` / `vision` / `fast`），统一网关解析成有序候选 `<namespace>/<model>` + 组级策略：

```json
{ "version": 1, "groups": [
  { "id": "coding", "strategy": "sequential", "stickyMode": "auto",
    "members": ["workbuddy-cn/glm-5", "trae-global/kimi-k2", "qoder-cn/qwen3-coder-plus"],
    "fallbackOn": ["quota", "rate_limit", "model_not_found"] }
] }
```

- 组级 `strategy` 复用 C1 同一套枚举（不另造池）；`stickyMode` 增 `auto / session / turn / off / strict` 五档（`auto` = C3 缓存经济学；`strict` 只在不换就会失败时才换）；组可嵌套一层（最多 2 层，防环）。
- 解析入口：`model_route::resolve_alias` 先查别名表 → 再查 `route_groups` → 都未命中保持「裸模型名 400」；决策写 `route_decisions.group`。
- 组定义可由 declarative 插件提供（无代码数据）；内置组不预置，由用户创建 / 导入。

**C6 模型目录（S1 起增量）**：`Fit`、`require.contextWindowGte`、`vision` 规则依赖模型元数据 —— 来源固定为：`catalog.rs` 已有条目 + 平台 manifest 声明 + 用户覆写（`model_meta` 覆写文件，键 `<namespace>/<model>`：`contextWindow / supportsVision / supportsTools / supportsReasoning`）。缺失时相关规则 / 策略不生效并写 `meta_missing`（不猜、不静默）。

**明确不做**：LLM 意图路由（总纲 §6 拍板；C4 仅表示本节不做项，与第一期的 C4 成本预算、第二期·下的 X 编号无关）。若未来重开：仅本地小模型、默认关、只做建议不自动切。

**落点**：`gateway/src/route_rules.rs`（求值纯函数 + 单测）；`gateway/src/route_groups.rs`；`account_strategy.rs` 增枚举；`pool/pick.rs` 策略分支；`sticky.rs` 五档；`route_decision.rs` 增 `rules / group / stickyReason / middleware` 字段（`#[serde(default)]`）；前端路由规则页 + 原型。

**验收**：规则按序首条命中；未命中零副作用；`preserveTurn` 一轮内不换；上下文 95% 只切更大窗口；旧 `route_decisions.jsonl` 行可读；看板可筛规则命中。

### 3.4 WP-D 协议互通：Gemini 入口 + 跨作用域降级补全（S0 边界测试 → S3 功能）

> 来源：G13 四协议双向互转与跨平台降级语义；G02 三协议 IR。

- **S0（先写测试再补语义）**：`routes/cross.rs` 目前只支持 OpenAI 形态入口跨平台降级（文件头自述）；先补「首字节前失败才能降级」「降级目标协议不支持时返回 `err.protocol.unsupported`（含下一步），不得静默 5xx」两条契约与故障注入测试。
- **S3**：
  - `protocol` 插件补 `proto-gemini`：入站 `/v1beta/models/{model}:generateContent` 与 `:streamGenerateContent?alt=sse`；`ProtocolAdapter` 统一四协议 × 四协议的请求 / 流式事件转换（先声明支持矩阵，未覆盖组合显式 400）。
  - 跨作用域降级走 `TranslationBridge`：入口协议 → 上游 OpenAI 形态 →（若目标平台非 OpenAI 形态）反向流式转换；无转换器 ⇒ 明确不支持。
  - 覆盖消息级：tools / `tool_result` 配对、thinking、图片（base64 / URL）。
- **验收**：每对协议至少 1 组 golden（请求 + 流式事件 + 工具调用）；不支持组合的错误条目进 `err.*` 契约。

### 3.5 WP-E 故障转移与 SSE 健壮性（S1，S0 级止血）

> 来源：G13 issues 首屏教训（#10520 lone CR 丢 tool call；#10497/#10496 重启首请求撞耗尽号；#10509 一次成功把退避清零；#10499 大 JSON 每行 revalidate O(n²)）；G02 15s SSE keepalive；G04 分级冷却 / `Retry-After`。

| 项 | 方案 | 依据 |
|:--|:--|:--|
| **首字节前重试契约** | 状态机 `PreFirstByte → Streaming → Done`；只有 `PreFirstByte` 可换号 / 重试；已写出首字节后绝不换号，只能发明确错误事件。写故障注入测试 | G13「回复第一个字节到达 Agent 之前换号重试」 |
| **冷却与退避** | `Retry-After` / 重置头精确冷却；按错误类分桶（`quota_exhausted` / `rate_limited` / `auth`）；退避逐次加长、**一次成功降一档**（不清零）；冷却状态持久化，重启首请求不再撞已知耗尽号 | G13 #10497/#10496/#10509；G04 |
| **SSE 解析器** | 单遍增量状态机：lone CR / CRLF / 心跳注释 / 空 `data:` / 多行 data / 跨 chunk UTF-8 / `[DONE]`；禁止逐行全量 revalidate（O(n)） | G13 #10520/#10499 |
| **错误信封** | 限流 / 额度 / 鉴权 / 模型不存在 / 协议不支持分流；`err.*` 机器码 + 中文说明 + 下一步 | 本仓既有契约 |
| **性能** | 网关大请求体路径扫描一遍；中间件与遮罩预算（单中间件 50 ms、整链 150 ms） | G13 参考 §6（风险与边界） |
| **在途请求排空 / 中止**（2026-12-18 补） | 禁用 Key、删除账号或切账号时，对该 Key / 账号上的在途请求先优雅排空（可安全收尾的读请求等待完成）或显式中止（已写出首字节的流式请求按既有契约发明确错误事件，不静默挂起）；中止后不得再向被禁用 / 被删除账号发新请求 | 与首字节前重试契约、错误信封一致；WS-1 台账 |
| **上游重定向限制**（2026-12-18 补） | 跨主机重定向一律拒绝（防凭据 / 流量被带到非预期主机）；同主机重定向限有限跳数（如 ≤ 3 跳）并逐跳校验；跨主机跳转不自动携带原 `Authorization` | 网关出站安全；WS-1 台账 |
| **企业 CA 自定义根证书**（2026-12-18 先登记，随后做） | 支持配置企业自定义 CA 根证书（PEM 路径 / 内容）用于上游 TLS 校验，默认仍走系统信任库；**本期先登记范围与配置形态，实现随后安排**，不与 WP-E 故障转移主链绑定 | 企业内网 TLS 中间人场景；WS-1 台账 |

**落点**：`gateway/src/failover.rs`、`routes/cross.rs`、`routes/relay.rs`（或统一转发公共函数）、SSE 解析器；新增 `gateway/tests/` 或 `#[cfg(test)]` golden。**验收**：上表每条至少 1 个自动化用例；重启场景用持久化冷却文件模拟。**补充验收（2026-12-18）**：① 禁用 Key / 删除 / 切账号时，在途请求要么排空完成、要么收到明确中止错误，不允许静默悬挂，也不得在禁用后仍向该账号发请求；② 跨主机重定向被拒绝且不携带凭据，同主机重定向超跳数被拒；③ 企业 CA 根证书本期仅完成范围 / 配置形态登记，实现与测试随后补。

### 3.6 WP-F Agent Wiring 2.0（S2–S3）

> 来源：G13 的 Agent 页 + Profiles + 单会话 overlay + 配置外科手术；G02 写前 diff / 备份 / 漂移 / 还原；G01 字节级保真。

| 项 | 方案 | 落点 |
|:--|:--|:--|
| **F1 方案（Profiles）** | `profiles.json`：把「4 个客户端接入配置 + Key 绑定（`client / model_plan / models`）+ 模型映射 + 路由规则引用」存为命名方案，一键全量切换；不存明文 Key（只存 key id）；导出走既有加密备份口径 | `agent_wiring` core + 前端接入页；`get_wiring_profiles / apply_wiring_profile` |
| **F2 单会话 overlay 启动器** | `buddy-switch run <target> [-- args]`：本次进程用环境变量叠加网关地址 / 令牌 / 模型，**不改任何客户端配置文件**；进程退出即失效。处理 Windows 参数透传 | 新 CLI 子命令 + `agent_wiring::overlay_env` |
| **F3 字节级配置保真** | 只改必要键；注释 / 顺序 / 缩进保留；每次重读文件；原子写。Codex TOML 用 `toml_edit`；JSONC 用 span 级 patch（引入或自写小解析器），替换当前「重排 / 标记块」限制 | `agent_wiring` 的 patcher 模块 |
| **F4 配置导入（只读）** | 从 Claude Code / Codex / CC Switch 读 base URL / 模型作为「已有端点」条目；不接管密钥、不改对方文件 | 接入向导一步 |
| **F5 漂移判定收口** | 只比对托管键 / 托管块指纹；忽略其他工具写的 history 等无关文件；0 误报 | `agent_wiring::drift`（对应 G13 #10506 教训） |
| **F6 目标扩展** | 优先 `wiring-gemini-cli`；其余一律给「通用 OpenAI / Anthropic 端点」复制片段 + 测通，不追数量 | 新 `wiring-*` 内置插件 |

**验收**：4 目标 plan / apply / verify / restore 回归不退化；注释保真快照测试；overlay 启动器后 `settings.json` 哈希不变；漂移误报 0。

### 3.7 WP-G 可观测与上下文洞察（S2–S3）

> 来源：G13 单请求路由解释、请求归档、上下文洞察、OTLP；G02 逐跳链路与 TTFT/P95；G03 resolved route 日志。

| 项 | 方案 | 阶段 |
|:--|:--|:--|
| **G1 单请求路由解释** | 观测页点最近一次请求：候选 → 规则命中 → 冷却 / 排除原因 → 换号 → TTFT / 总耗时 / 缓存三桶；顶部三计数「请求 / 改道（换号）/ Agent 可见错误」；数据只读 `route_decisions.jsonl` + 请求日志 | S2 |
| **G2 请求归档（默认关）** | 环形保留（上限 1 GiB，超限删最早）；**遮罩后**落盘、仅本人可读；把 Trae 的 `capture` 统一到统一网关；「抓取接下来 N 条」开关 + 导出前自动脱敏 | S2 |
| **G3 上下文洞察** | 解析提示词构成：system / tools（按 MCP 服务器分组）/ 指令与 skills / 工具读入文件 / 其他工具输出 / 对话；占比 + 评分（缓存读到多少、起步轻重、上下文涨得多快、失败多少）；原文只留内存最近 N 条，**落盘只存名称与计数** | S3 |
| **G4 OTLP 导出（默认关）** | 用户指定 collector；字段：client、命名空间、模型、Key 名、tokens、状态、耗时、估算成本；默认不带正文 | S3 |
| **G5 用量增量** | 按 client / key / model 视图、CSV 导出；无样本保持「—」不写 0 | S2 |

**落点**：`src/components/gateway/route-observability.tsx` 扩展 + 新「单请求详情」组件；`core/src/modules/route_decision.rs` 字段扩展；新 `core/src/modules/request_archive.rs`、`context_insight.rs`、`otlp.rs`（后两者 S3）。**验收**：归档原值 0 命中（遮罩后）；未开启归档时零磁盘增长；OTLP 关闭时零外联。

### 3.8 WP-H 工程形态（S3）

> 来源：G13 的 CLI 全量对等、daemon install、便携模式、数据目录迁移；G02 备份目标经验；本仓已具备的备份加密与更新签名。

- **H1 CLI 对等**：`buddy-switch accounts list/use`、`checkin`、`quota`、`gateway keys`、`route rules`、`log [-f]`、`doctor`；与 core / server 共用实现（不复制逻辑）。`run` 子命令见 WP-F2。
- **H2 daemon / 便携 / 数据目录**：`daemon install`（systemd / launchd / Windows 服务）、便携模式（exe 同级 `data/`）、数据目录迁移。
- **H3 外部备份目标**：既有 `.buddy-backup`（PBKDF2 + AES-256-GCM）已闭环；只补「导出到用户指定目录 / 网盘同步目录」，不做 WebDAV / S3 多协议（WebDAV 另见第二波 L / X9）。
- **H4 不做**：TUI（webui + CLI 覆盖）；不搬 Sigstore attestation 整套（本仓已有更新包签名校验）。

### 3.9 WP-I 插件治理与外部插件开放（S0 风险字段 + 一键停用 → S2 风险说明 UI → S3 替代标注 → S4 sidecar）

> 来源：G13 插件生态；G14 社区插件风险事实（`antigravity` 因模拟客户端封号下架；`agy-cli` 改驱动本机已登录官方 CLI）；G02 插件 V2 信任 / 钉扎 / 权限模型。

- **S0**：manifest v2 + `risk: low | medium | high` / `riskNote` / `officialAlternative` 字段 + 一键停用；外部插件目录仍默认不加载（既有）。准入门槛维持「合规风险可控」。
- **S2**：插件详情 / 授权抽屉展示风险标签、封号风险说明与官方替代方案；停用 / 授权 / 撤销都写入审计。
- **S3**：对「驱动本机已登录官方 CLI」类渠道补充来源说明与替代标注（只展示，不自动下载）。
- **S4（威胁模型拍板后）—— sidecar 运行时**：
  - 入口：清单声明 `runtime: "sidecar"`、`entry: ["bin/xxx", "--stdio"]`；宿主 `Command::new(entry)`，`env_clear()` + 固定白名单变量，cwd = `~/.buddy-switch/plugin_data/<id>/`，stderr 截断记日志（不含正文）。
  - 协议：**NDJSON 的 JSON-RPC 2.0**：`initialize(manifest, hostApiVersion)` → `initialized` → 调用 `middleware.onRequest` / `middleware.onResponse` / `platform.*` / `export.*`；**S4 v1 不支持流式 `onEvent`**（IPC 成本 + 语义复杂）。
  - 超时：initialize 5 s；每次调用默认 150 ms（中间件）/ 30 s（平台动作，可配）；超时按 `onError` 处理并审计；调用失败 / 崩溃 ⇒ 退避禁用（1 min 起逐次加倍，上限 30 min），审计 `crash`。
  - 授权：全部经 CapabilityBroker；插件拿不到明文凭据与原始账号库；`http.request` 仅限 `endpoints` 白名单；写操作走既有预检 + 备份。
  - 信任流：查看清单 + 权限 + 端点 + SHA-256 → 用户勾选「信任并启用」→ 若 `trust.sha256` 为空则写入当前目录哈希（钉扎）；哈希不符拒绝并标红。
  - 永不提供：远程下载 / 自动更新 / 市场（S4 之后另议）。
- **验收**：一个官方示例 sidecar 插件（只做 `on_request` 注入备注头）走通「清单 → 信任 → 启用 → 调用 → 审计 → 超时 → 崩溃禁用」全链；未信任 / 钉扎不符 / 权限未声明 / 端点未放行四道拒绝路径各有单测；`check:manifests` 通过。

---

## 4. 数据与契约增量

| 新增 / 扩展 | 形状（要点） | 迁移 / 兼容 |
|:--|:--|:--|
| `manifest v2` | 见 §2.4；`schemaVersion: 2` | v1 照读；`platforms/schema.json` 保留 v1 定义 + 新增 `manifest.v2.schema.json` |
| `plugin_state.json` | 增 `options: {pluginId: Value}`、`trusted`、`sha256` | 旧字段不动；`#[serde(default)]` |
| `plugin_audit.jsonl` | 新事件 `invoke / timeout / crash / option_change / id_conflict / api_mismatch` | 旧行可读 |
| `middleware.json` | `{ "order": ["mw-model-map", ...], "disabled": [] }`；每插件 options 在 `plugin_state.json` | 缺省用内置默认顺序 |
| `privacy_mask.json` | 见 §3.2 | 新增 |
| `route_rules.json` | 见 §3.3 C2 | 新增；规则引擎无副作用 |
| `route_groups.json` | 见 §3.3 C5 | 新增（S2）；未命中保持裸模型名 400 |
| `model_meta.json` | 用户覆写模型元数据（`contextWindow / supportsVision / supportsTools / supportsReasoning`） | 新增（S2） |
| `profiles.json` | `{ "profiles": [{ "id", "name", "targets": {...}, "bindings": {...}, "ruleSet"?: "..." }] }` | 新增（S2） |
| `route_decisions.jsonl` | 增可选 `traceId / group / rules / middleware / stickyReason / privacyMasked / failoverEvents[]`（`middleware` 写决策行实际执行的 `{id, hook, ms, fields}`，`failoverEvents` 记录逐次换号事件，兼容旧布尔 `failover`） | `#[serde(default)]`，旧行可读 |
| 错误码 | `err.plugin.*`（`denied / api_mismatch / timeout / crashed`）、`err.privacy.*`（`mask_failed / blocked`）、`err.protocol.unsupported`、`err.route.rule_invalid`；S0 HTTP 映射：`err.privacy.blocked → 422`，`err.privacy.mask_failed / err.plugin.timeout / err.plugin.crashed → 503`，其余中间件拒绝 `→ 400` | 全部登记进 `err.*` 契约与 `check:api`（S0 尚未把 `err.plugin.* / err.privacy.*` 登记进契约脚本，记为待办） |

---

## 5. 分期路线图与并行工作流

### 5.1 阶段 S0–S4（与调研报告 M1–M3 对齐，多 S0 底座与 S4 开放）

| 阶段 | 周期（估） | 内容 | 出口条件（DoD） |
|:--|:--|:--|:--|
| **S0 插件底座** | 1–2 周 | `plugin_host` 核心（Registry / LoadGate / CapabilityBroker / Audit / Snapshot 热更新）；manifest v2（含 `risk` 标签、一键停用）；`check:manifests`；七类 `kind` trait 定义与冻结基线（`traits.rs`）；34 条内置影子注册（protocol / strategy / middleware / wiring / entry / platform / export，行为 0 变化）；网关中间件链与请求 / 事件 / 响应挂点 + 审计落盘；`route_decisions` 字段扩展（**不含前端插件管理 UI**） | 既有全量测试 + `npm run build` 通过；新旧对拍零差异；v1/v2 清单都能读；坏清单被拒红灯测试通过；内置影子全部过 LoadGate |
| **S1 健壮性 + 中间件** | ≈2 周 | WP-E（首字节前契约、Retry-After / 退避降档 / 冷却持久化、SSE golden）；WP-A 首批 3 个中间件（`model-map` / `param-override` / `history-trim`）+ 管线与 dry-run API；C3 缓存经济学粘性；F5 漂移判定收口 | 故障注入全绿；中间件默认关；P95 增量预算达标（单中间件 ≤ 5 ms，整链 ≤ 150 ms 超时上限） |
| **S2 差异化** | ≈4 周 | WP-B 隐私遮罩全链路 + 审计页；WP-C 策略扩展 + 规则引擎 + 路由组；WP-A 其余 4 个中间件；WP-F F1 方案 + F2 overlay；WP-G G1 单请求解释 + G2 请求归档（默认关）；WP-I 风险说明 + 一键停用 UI | 五条链回填测试通过；规则首条命中且零副作用；归档 / 审计原值 0 命中；原型 `verify-*.cjs` 通过 |
| **S3 深化** | ≈6 周 | WP-D `proto-gemini` + 跨作用域降级；WP-F F3 字节级保真 + F4 配置导入 + F6；WP-G G3 上下文洞察 + G4 OTLP；WP-H CLI / daemon / 便携；WP-I 官方 CLI 类渠道替代标注 | 每协议对 golden 齐；注释保真快照通过；OTLP / 归档默认关零外联 |
| **S4 外部插件开放** | 威胁模型拍板后另估 | sidecar 运行时 + CapabilityBroker 全量授权 + 示例插件 + 信任 / 钉扎流 | 示例插件全链 + 四道拒绝路径单测；无市场 / 无自动更新 |

> 与第二期·下的 Wave 1–3 叠加排期见 [第二期·下 · 合并路线图](NEXT-DIRECTIONS-PHASE2-EXPANSION-2026-12.md#6-合并路线图与待拍板清单)。
>
> **口径消歧（S0 vs IR-4）**：S0 只交付**后端插件底座**与清单 / 网关挂点；前端插件管理分域（「扩展」页按用途分组、技术信息抽屉、授权审阅等，见 §2.7 与 `INTERACTION-REDESIGN-2026-12.md` §4.12/§9）统一归 **IR-4**，不属于 S0 出口条件。
>
> **S0 遗留边界（2026-12-17 独立验收记录）**：① 生产热路径尚未构造 / 注入中间件链（`src-tauri` 未调用 `set_chain`），统一路由已接请求 / 响应 / 流式三挂点，原生 WB / Trae / Qoder relay 仅接流式 `on_event`，请求 / 响应钩子与决策行中间件记录待 S1 接入；② 响应 / 流式中间件审计已落 `plugin_audit.jsonl`，仅请求侧记录回写 `route_decisions.middleware`（决策行在选号时落盘）；③ `spawn_blocking` 超时无法强制取消，挂死同步钩子会占用 blocking 线程直至返回；④ `optionsSchema` 校验覆盖 type / enum / minimum / maximum / required 与嵌套 `object.properties` / `array.items`，尚未覆盖字符串 `minLength / pattern`、`additionalProperties / oneOf / anyOf` 等完整 JSON Schema 特性；⑤ Broker 端点归一化未覆盖 IPv6、百分号编码与 Unicode host（`permissions.network` 与 `endpoints` 双白名单已参与复核）；⑥ `err.plugin.* / err.privacy.*` 尚未登记进 `check:api` 契约脚本；⑦ `cargo test -p buddy-switch-gateway --test body_limit` 的 `oversized_body_is_rejected_with_413` 为基线既有失败（实测 400），不阻塞本轮；⑧ 旧 v1 `PluginStateFile` 无独立 `trusted` 映射，旧闸门对外部插件 fail-closed 为未信任，需后续接入 v2 宿主状态信任条目后方可在旧路径授权；⑨ 清单规则已对齐：`trust` 缺省按未信任处理，`level` 仅 `official / community / experimental`，旧 4 权限布尔缺省按 `false`。

### 5.2 并行工作流（多 agent 拆分；文件所有权不重叠）

| 工作流 | 范围 | 亲自动的文件（所有权） | 依赖 |
|:--|:--|:--|:--|
| **WS-0** | S0 插件底座（必须先做，冻结接口） | `core/src/modules/plugins.rs`、`core/src/modules/plugin_host/*`、`platforms/manifest.v2.schema.json`、`scripts/check-platforms.cjs`、`gateway/src/middleware/mod.rs`（trait 定义） | 无 |
| **WS-1** | 中间件 7 个改写类 builtin | `gateway/src/middleware/{model_map,param_override,history_trim,think_tags,empty_reply,codex_history,system_prompt}.rs` + 对应测试 | WS-0 冻结 trait 与挂点 |
| **WS-2** | 隐私遮罩 | `gateway/src/middleware/privacy_mask.rs`、`core/src/modules/plugin_host/privacy_mask.rs`、`src/components/gateway/privacy-mask-view.tsx` | WS-0 + WS-1 管线 |
| **WS-3** | 路由策略 + 规则 + 缓存经济学 | `gateway/src/route_rules.rs`、`route_groups.rs`、`account_strategy.rs`、`pool/pick.rs`、`sticky.rs`、`route_decision.rs`、路由规则 UI | WS-0 冻结快照与决策字段 |
| **WS-4** | 网关健壮性 + 协议 | `gateway/src/failover.rs`、`routes/cross.rs`、`routes/relay*.rs`、`protocol/*`、SSE 解析器 | WS-0 挂点；与 WS-1/2 只通过中间件链交互 |
| **WS-5** | Wiring 2.0 + 可观测 + CLI | `agent_wiring*`、`src/components/gateway/route-observability.tsx`、`core/src/modules/request_archive.rs`、`context_insight.rs`、`otlp.rs`、CLI 子命令 | WS-3 决策字段 |
| **WS-6** | 测试 / 验收（独立复核） | 新增 `scripts/check-manifests` 之外的黑盒脚本、故障注入样本；只读其他工作流代码，问题回给对应 WS | 各阶段产出 |

**并行规则**：WS-0 先行；S1 起 WS-1 / WS-4 / WS-3（C3）可并行（改动文件不重叠，公共入口由 WS-0 在 S0 埋好）；WS-2 依赖 WS-1 的管线；WS-5 依赖 WS-3 的 `route_decision` 字段；共享的 `unified/routes.rs` 只在 S0 由 WS-0 改一次挂点，之后各流不改该文件（中间件通过 trait 注入，规则通过 `route_rules` 调用）。每个工作流交付必须：单测 + 契约（`check:api` / `check:manifests`）+ 文档同步 + 发布说明片段。

### 5.3 每项完成的统一 DoD

1. 新开关默认关；关闭时旧行为对拍字节不变。
2. 单测 / golden（协议转换、SSE、遮罩回填）；有 UI 的先原型 + `verify-*.cjs`。
3. 审计不含正文与凭据；`contains_credential_key` 对新增文本 0 命中。
4. `npm run build` 全绿；新契约进 `scripts/check-api-contract.cjs` 与 `docs/README.md`。
5. 失败路径有机器可读 `err.*` 与「下一步」。

---

## 6. 测试与门禁增量

| 门禁 / 测试 | 覆盖 | 阶段 |
|:--|:--|:--|
| `check:manifests`（由 `check:platforms` 扩展） | v1/v2 解析；`kind × runtime` 合法；中间件必填 `order / onError / timeoutMs / hooks`；权限字段；凭据键 0 命中；内置 id 不冲突 | S0 |
| `check:api` 契约表 | 新 Tauri command / HTTP API 与 `err.*` 错误码 | S0 起每期 |
| 网关 golden 套件 | 协议对（Chat ↔ Messages ↔ Responses ↔ Gemini）× 流式 / 非流式 / `tool_calls` / thinking；lone CR、心跳、跨 chunk UTF-8、超大单行 JSON | S1 / S3 |
| 故障注入 | 上游 402 / 429 / 5xx、`Retry-After`、重置头、首字节后断流、中间件 panic / 超时 / Reject、遮罩异常 | S1–S2 |
| 遮罩隐私测试 | 同值同占位、缓存前缀不变、5 链回填、审计原值 0 命中、fail-closed 503、`warn` 不改 body | S2 |
| 路由规则单测 | 顺序命中、非法规则拒绝、未命中零副作用、`preserveTurn`、`fit` 边界 | S2 |
| 配置保真快照 | JSONC（注释 / 顺序 / 缩进）、TOML（`toml_edit`）、overlay 后文件哈希不变 | S3 |
| 原型断言 | 路由规则页 / 中间件页 / 遮罩页（`docs/prototype/` + `verify-*.cjs`） | S2–S3 |
| 性能预算 | 单中间件 50 ms、整链 150 ms、P95 增量 ≤ 5 ms；SSE 解析 O(n) | S1 起 |
| 验收复核（WS-6） | 独立黑盒：新开关默认关、审计无正文、失败可读、旧行为零回归 | 每期 |

---

## 7. 风险与待拍板决策（DP-1～DP-9）

> 完整 DP-1～DP-16 表（含第二期·下）见 [第二期·下 §待拍板清单](NEXT-DIRECTIONS-PHASE2-EXPANSION-2026-12.md#64-待拍板清单dp-1dp-16)。本表列平台侧前 9 项（原 `D1–D9` 统一改称 DP）。

| # | 决策点 | 建议 | 影响 |
|:--|:--|:--|:--|
| DP-1 | 外部插件运行时：sidecar JSON-RPC vs WASM vs 永不开放 | **sidecar（S4）**，CapabilityBroker 代理一切；WASM 预留不排期 | 决定 S4 形态与社区贡献门槛 |
| DP-2 | manifest v2 迁移时机 | **S0 一次性**：`schemaVersion: 2` 新增字段 + v1 兼容读；既有清单不强制改写 | 影响 `check:platforms`、前端与文档 |
| DP-3 | 6 个核心平台适配器是否也注册为 builtin 插件 | **S0 影子注册**（行为 0 变化） | 决定插件管理页是否统一展示平台 |
| DP-4 | 隐私遮罩是否从 S2 前置到 S1 | 若优先面向 Docker / 远程用户可前置；否则按排期 | 影响 S1 范围 |
| DP-5 | 外部中间件是否允许流式 `on_event` | **S4 v1 不允许**（仅 `onRequest` / `onResponse` 非流式） | 影响 sidecar 协议 |
| DP-6 | 路由规则 DSL 是否要表达式扩展 | **不要**；固定字段白名单，拒绝任意表达式 | 防御复杂度与脚本注入 |
| DP-7 | 请求归档容量与保留 | 默认关；1 GiB 环形；遮罩后落盘；仅本人可读 | 隐私与磁盘 |
| DP-8 | 外部插件是否允许自带 UI | **不允许**；只允许 `optionsSchema` 表单 | 安全面 |
| DP-9 | 许可合规 | 参考 magpie 行为 + Rust 重写；如引用任何 MIT 代码，登记 `THIRD_PARTY_NOTICES` 并保留声明 | 法务 |

**风险提示**

1. **复杂度反噬**：magpie 7,089 open issues 的教训 —— 每加一层扩展点，先回答「失败时用户怎么知道」。S0 / S1 宁可不加功能，也要把对拍、门禁、审计做稳。
2. **热路径性能**：中间件与遮罩必须在 O(n) 单遍内完成、可超时、可关；整链 150 ms 是硬上限。
3. **安全语义**：改写类中间件 fail-open（保原文 + 审计）；隐私遮罩 fail-closed（503，不发原文）—— 两者不可混用。
4. **插件边界**：外部插件永远拿不到明文凭据；账号库仍由核心加密与读写；跨作用域严格隔离。
5. **时效**：magpie 日更，具体行为以 `reference-magpie-2026-12-17.md` 抓取为准，落地时再核对。

---

## 8. 验收指标（方案是否成功）

| 指标 | 基线（2026-12-17） | 目标（S3 末） |
|:--|:--|:--|
| 网关请求可解释率（有 `route_decisions` 且含规则 / 中间件 / 换号字段） | 关键路径有，字段不全 | **100%** |
| 中间件 / 遮罩热路径开销 | — | 单中间件 ≤ 50 ms 超时、整链 ≤ 150 ms；P95 增量 ≤ 5 ms |
| 配置漂移误报数 | 未统计 | **0** |
| 隐私遮罩审计原值落盘数 | — | **0** |
| 兼容性 / 凭据 / 路由 / 稳定性类 open issue 占比 | 约 13 / 21 | 持续下降 |
| 插件清单：注册的内置扩展点数 | 0（硬编码） | 七类 `kind` 全部注册；外部插件仍默认不加载 |
| 新功能「失败时用户怎么知道」覆盖率 | — | **100%** |

---

## 附录：本册条目 → 来源依据

| 工作包 / 阶段 | 主要来源 | 借鉴点 |
|:--|:--|:--|
| 插件平台 v2 / manifest v2 / LoadGate | G02、G13、G14 | 插件 V2 声明式与钉扎；七类扩展点；社区风险标签 |
| WP-A 中间件管线 | G13、G15、G04 | hooks 语义、8 条内置能力、改写类 fail-open |
| WP-B 隐私遮罩 | G13、G15、G04 | 稳定占位符、三态、流式 / 工具参数回填、fail-closed |
| WP-C 路由策略 / 规则 / 路由组 / 缓存经济学 | G13、G06、G02、G03 | 策略与路由组、确定性规则、`sticky` 缓存经济学 |
| WP-D 协议互通 | G13、G02 | 四协议互转与跨平台降级语义 |
| WP-E 故障转移与 SSE | G13、G02、G04 | issue 教训（首字节前、退避降档、lone CR、O(n) 解析） |
| WP-F Wiring 2.0 | G13、G02、G01 | Profiles、单会话 overlay、字节级保真、漂移 0 误报 |
| WP-G 可观测与洞察 | G13、G02、G03 | 单请求解释、归档、上下文洞察、OTLP、逐跳字段 |
| WP-H 工程形态 | G13 | CLI 对等、daemon、便携、数据目录迁移 |
| WP-I 插件治理 / sidecar | G13、G14、G02 | 风险标签、信任 / 钉扎 / 权限、sidecar 边界 |
| 排期与门禁 | G13（7,089 open issues 警钟） | 先对拍与审计，再多功能 |