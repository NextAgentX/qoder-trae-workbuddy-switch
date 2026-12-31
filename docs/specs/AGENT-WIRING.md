# 客户端接入闭环（方向 D · Agent Wiring）

> 状态：已落地（2026-12-17）· 接入目标（v15 扩到 14 个）的 plan / apply / verify / restore + 漂移检测 + 测通分类、
> 写入前运行中守卫、D3 Key 绑定字段（client / model_plan / models）已落地；向导已挂到统一网关概览页。
> **v15 增量（2026-12-22）**：接入目标扩到 **14 个**；zcode / mcode / omp / pi / grokbuild 按参考实现落真实结构，
> 漂移判定改为**条目感知的托管字段子集匹配**；当前还原以首次接入基线为准，写前检查比状态展示更严格（见「写操作纪律」）。
> **v16 收尾（2026-12-22）**：dsh 由 fail-closed 收口为**三件联动已落地**（多 profile 补丁序列 +
> `.credentials.yaml` 顶层 refs + `.env` 同名引用，独立子模块 `agent_wiring/dsh.rs`），前端解除禁用；
> 详见 `.tmp/v16-handoff/V4-DSH-FOLLOWUP.md`。
> **v17 增量（2026-12-22）**：① 桌面命令面 `agent_wiring_plan/apply` 与 `wiring_desired` 已透传
> `models: Vec<WiringModel>`（camelCase：`contextWindow/maxTokens/reasoningEfforts/input`），
> `WiringModel` 增加 `Deserialize`；前端纯函数 `buildWiringModels` 负责目录归一（含 `reasoning_efforts`
> 字符串数组 → dsh 对象映射）。② dsh 旧命名（旧路由 `buddy`、旧 refs/env `BUDDY_SWITCH_API_KEY`）
> 落地**旧-only 自动迁移 + 并存只报告 + 显式清理 API**（`cleanup_legacy` / `agent_wiring_cleanup_legacy`），
> 口径见下文「dsh 旧名迁移（v17）」。
> 绑定在中继 / 选号侧的消费（模型白名单过滤、主备选路）由 ws-a 实现，口径见
> `ROUTE-DECISION-OBSERVABILITY.md`；本文件只登记台账字段语义与接线边界。

## 它解决什么

网关把额度送到用户手里的「最后一公里」：用户在 Agent 客户端里填端点、Key、模型。
手工抄配置容易填错协议、填错端点、Key 贴串；接完之后客户端被自己或别的工具改动，
也没有一处能看出「当前配置还是不是我们写的」。

本模块把本网关的端点 / Key / 模型**外科式**写进接入目标的官方配置入口，并提供：

- 预检（dry-run 差异预览，不写文件）；
- 一键接入（先备份 → 写入 → 回读校验 → 失败回滚）；
- 漂移检测（写入指纹 vs 当前托管块比对）；
- 一键还原（核对首次基线，恢复被覆盖的原值）；
- 一键测通（一次极小补全，归类鉴权 / 配额 / 模型不存在 / 网关不可达）。

## 14 个接入目标矩阵（v15；id 发布后不得改名）

状态口径：✅ 已覆盖（写入 / 回读 / 漂移 / 备份 / 还原）。真实结构参考 magpie `internal/agent/*.go` 与 cc-switch `src-tauri/src/dsh_config.rs`；本机缺失目录按临时目录合成夹具验证（见「已知边界」末条）。当前 14 个目标均已落地，`fail_closed_reason` 保留为后续新目标的扩展点（恒返回 `None`）。

| # | 目标 id | 客户端 | 配置文件（相对用户主目录） | 格式 | 托管块 / 真实结构 | 状态 |
|:--|:--|:--|:--|:--|:--|:--|
| 1 | `claude-code` | Claude Code | `~/.claude/settings.json` | JSON | 顶层 `env` | ✅ |
| 2 | `codex` | Codex CLI | `~/.codex/config.toml` | TOML | 标记块 `[model_providers.buddy-switch]` | ✅ |
| 3 | `opencode` | OpenCode | `~/.config/opencode/opencode.jsonc` | JSONC | 顶层 `provider` | ✅ |
| 4 | `dsh` | DeepSeek Harness | `~/.dsh/profiles/{web,desktop,headless,acp}/cordis.patch.yml` + `~/.dsh/.credentials.yaml` + `~/.dsh/.env` | YAML + Env | 多 profile 补丁序列（`llm-pi-ai` 条目 `config.providers.buddy-switch`，含 `apiKeyEnv/api/baseURL/models`）；`.credentials.yaml` 只改顶层 `refs`（`records` grant store 逐行保留）；`.env` 同名 `BUDDY_SWITCH_DSH_KEY`；home 级补丁非空 `llm-pi-ai` config 遮蔽拒绝；**v17** 旧 `buddy` 路由 / `BUDDY_SWITCH_API_KEY` refs 旧-only 自动迁移、并存只报告、显式 `cleanup_legacy` 清理 | ✅ |
| 5 | `kimi` | Kimi Code | `~/.kimi-code/config.toml` | TOML | `providers.buddy-switch`；模型表 deferred | ✅ |
| 6 | `zcode` | ZCode | `~/.zcode/v2/provider_config.json` | JSON | 双规则数组：`config.providerConfigRules.providerRules[]`（`providerId=buddy-switch` + `config.access{type,apiKey}` + `config.api{type,baseUrl}` + `personalModelIds/modelOrder`）与 `config.modelConfigRules.providerModelRules[]`（`providerId`+`modelId`+`config.properties.inputFormat`）；保留外部规则与 `manualProviderModelRules` | ✅ |
| 7 | `codebuddy` | CodeBuddy | `~/.codebuddy/models.json` | JSON | `models` 数组条目 `{id, name, vendor:"buddy-switch", apiKey, url: base_url+"/chat/completions", supportsToolCall:true}`；模型清单列表 deferred | ✅ |
| 8 | `gemini` | Gemini CLI | `~/.gemini/.env` + `~/.gemini/settings.json` | Env + JSON | 标记块；`settings.json` 同块补 `security.auth.selectedType = "gemini-api-key"` | ✅ |
| 9 | `copilot` | GitHub Copilot | `~/.copilot/providers.json` | JSON | `providers` 数组条目 `{name, type:"openai", baseUrl, apiKey}`（不含 `wireApi`）；顶层 `models` 列表 deferred | ✅ |
| 10 | `pi` | Pi | `~/.pi/agent/models.json` | JSON | `providers.buddy-switch` 对象 `{name, baseUrl, api, apiKey, compat.sendSessionAffinityHeaders, models:[{id,name,reasoning}]}` | ✅ |
| 11 | `grokbuild` | Grok Build | `~/.grok/config.toml` | TOML | 按模型写引号表名 `[model."buddy-switch/<model>"]`，键 `model/name/base_url/api_key/api_backend`；旧表残块由专用清扫器剔除 | ✅ |
| 12 | `mcode` | MiniMax Code | `~/.minimax/config.yaml` | YAML | `custom_provider.buddy-switch` 嵌套 `options{apiKey,baseURL,authMode,headers.User-Agent}` + `models` 模型映射 | ✅ |
| 13 | `agy` | Antigravity | `~/.gemini/config/config.json` | JSON | 根级托管键 | ✅ |
| 14 | `omp` | Oh My Pi | `~/.omp/agent/models.yml` | YAML | `providers.buddy-switch`，`models` 为对象数组（`id/name/api/baseUrl`） | ✅ |

### dsh 三件联动落地口径（v16 收尾，`agent_wiring/dsh.rs`）

- **多 profile 补丁序列**：写 `~/.dsh/profiles/{web,desktop}/cordis.patch.yml`（首次创建），`headless` / `acp` 仅在目录已存在时写；补丁为顶层 YAML 序列，路由挂在 `llm-pi-ai` 条目 `config.providers.buddy-switch` 下，字段 `displayName/apiKeyEnv/api/baseURL/models`（`api` 由 `wire_api` 映射：`responses → openai-responses`，其余 `openai-completions`）。子集解析器支持嵌套 map / 块序列 / flow 标量；dsh 自身写出的多行 plain / 引号标量按 YAML 折叠规则并为单行，另支持行内 `#` 注释、浮点数与引号键（如 `"off": none`）。upsert 保留其它条目与外路由。
- **凭据双写**：`.credentials.yaml` 仅做顶层 `refs` 文本增删改（`BUDDY_SWITCH_DSH_KEY → sk-…`），`records`（dsh 自有 OAuth grant store，含 access/refresh）逐行原样保留；`.env` 写同名 `BUDDY_SWITCH_DSH_KEY=…`（兼容 `export ` 前缀）。三处引用同名，verify 逐槽位子集比对。
- **遮蔽拒绝**：home 级 `~/.dsh/cordis.patch.yml` 若存在非 null `llm-pi-ai` `config`（cc-switch `dsh_config.rs:688-691` 口径），apply 以 `agent.wiring.parse_failed` 拒绝且 0 写入；只读 verify 仍返回 `not-wired`。
- **备份 / 回读 / 还原**：各 profile 的同名补丁分别备份。apply 回读路由与 refs/env；restore 按首次基线核对整组补丁、凭据文件和环境文件。profile 集合变化或任一文件内容变化时停止，不单独清理某一路由。
- **前端**：`src/lib/agent-wiring.ts` 的 dsh 条目已移除 `disabled` / `disabledReason`；`AgentBindingRow.tsx` 恢复可写，未选供应商时由通用表单校验（`validateBindingForm`）禁用应用按钮。
- **仍开放**：补丁采用「子集解析 → 结构重排」，注释与原始缩进会规范化（写入前整文件备份），未达 cc-switch 的字节级 splice 档。

### dsh 旧名迁移（v17，`agent_wiring/dsh.rs`）

本机实测（2026-12-22，只读 `C:\Users\Jackey\.dsh`）：旧路由名 `buddy`（节点 `apiKeyEnv: BUDDY_API_KEY`、`baseURL: 127.0.0.1:57892/v1`、含 `wb-cn:*` 模型序列）存在于 `profiles/{web,headless,acp,multica}/cordis.patch.yml`（`multica` 不在托管白名单，只读报告、不写）；旧凭据引用 `BUDDY_SWITCH_API_KEY`（值 `sk-uni-…`）存在于 `.credentials.yaml` 顶层 `refs:`，新名 `BUDDY_SWITCH_DSH_KEY` 当时缺失；`.env` 不存在；home 补丁为 `[]`；`desktop` profile 无旧路由。

迁移口径（**产品默认：保守不删并存旧条目**）：

1. **旧-only 自动迁移（apply 时）**：某可写 profile 旧路由 `buddy` 存在且新路由 `buddy-switch` 原本不存在 → 新托管节点写入后移除旧 `buddy` 键（新节点权威替换其字段）；`BUDDY_SWITCH_API_KEY` refs/env 存在且新 `BUDDY_SWITCH_DSH_KEY` 不存在 → 新引用写入后移除旧键。迁移复用既有写前备份 / 回读 / 失败回滚 / 幂等链路；`.credentials.yaml` 的 `records:` OAuth grant store 与其它用户条目逐行保留。
2. **新旧并存只报告（apply/plan/verify 均返回 `legacy` 字段）**：旧条目与新条目同时存在时**不删除、不覆盖**旧条目（无法判断旧条目是否被用户手动保留）；报告 `legacy.detected / routes / refs / env / coexistence / cleanupAvailable / migrated / hint`，提示可显式清理。
3. **显式清理 API（默认 apply 不调用）**：`agent_wiring::cleanup_legacy(target, base, LegacyCleanupScope{routes,refs,env})`（dsh 专属，其它目标返回 `agent.wiring.unsupported`）与桌面命令 `agent_wiring_cleanup_legacy`（`routes/refs/env` 可选，默认全清）。仅删已知旧名：路由 `buddy`、refs/env `BUDDY_SWITCH_API_KEY` 与旧路由节点引用名 `BUDDY_API_KEY`（后者仅在显式清理时删除；自动迁移只动自有旧名 `BUDDY_SWITCH_API_KEY`，避免误删用户同名 Key）。清理同样写前备份、回读校验、失败回滚、幂等；不触碰新 `buddy-switch` 路由 / `BUDDY_SWITCH_DSH_KEY` 与 `records:`。
4. **home 遮蔽同口径拒绝**：`~/.dsh/cordis.patch.yml` 存在非空 `llm-pi-ai` config 时，apply 与 cleanup 均 fail-closed（`agent.wiring.parse_failed`）且 0 写入。
5. **不自动清理并存旧条目的理由**：删除不可逆（虽有备份），且并存可能是用户有意保留的旧供应商；默认动作只做「旧-only 改名」这一高置信迁移，并存清理必须由用户显式触发。若后续产品决定默认清理并存，只需在 apply 迁移分支放开 `route_auto_migrate` / `ref_auto_migrate` 的并存条件并补测试。

### 桌面命令 / server 路由 / 缺省值口径（v17.2）

- **端点**：`POST /api/agent-wiring/cleanup-legacy`（`crates/buddy-switch-server/src/api/skills.rs::api_agent_wiring_cleanup_legacy`，注册于 `api/mod.rs`）；桌面命令 `agent_wiring_cleanup_legacy`（`src-tauri/src/commands/skills.rs`）同契约。请求体 `{ target: "dsh", routes?, refs?, env? }`。
- **传输缺省 `true` ≠ core `Default`**：HTTP / 桌面传输层对省略的 `routes/refs/env` 取 `true`（`unwrap_or(true)`，对齐桌面命令与 `LegacyCleanupScope::all()`）；core `LegacyCleanupScope` 的 `#[derive(Default)]` 机械默认是全 `false`，**不是** API 缺省值——core 内无 `Default::default()` 调用点，显式清理入口的产品口径是 `all()`。调用方显式传 `false` 可收窄（如只清路由）。
- **成功响应**：core 原始 JSON `{ target, name, cleaned: true, removed: { routes: string[], refs: string[], env: string[] }, removedCount }`；`removedCount=0` 为幂等空操作（未写文件）。错误响应走统一错误信封 `{ ok: false, error, code }`：未知 target / 非 dsh 目标均为 400（`agent.wiring.target_unknown` / `agent.wiring.unsupported`），home 遮蔽为 `agent.wiring.parse_failed`。
- **权限**：cleanup-legacy 是破坏性写操作，**不进** `remote_readonly.rs` 的 `READONLY_POST_PATHS` 白名单（与 apply / restore 一致）；远程只读模式下非回环 POST 被 403。
- **multica 边界（v17.2 裁决固化）**：`writable_profiles` 白名单仅 `web/desktop/headless/acp`；本机只读取证（2026-12-22，`multica` 存在旧 `buddy` 路由）但 **multica 不纳入清理**，`cleanup_legacy_dsh` 不遍历其文件；Rust 单测 `dsh_cleanup_legacy_keeps_multica_profile_byte_unchanged` 固化其字节级不变。
- **前端入口显隐（v17.2）**：`WiringTargetStatus.legacy`（`{ detected?, coexistence? }`，来自 verify / list_targets 的 `legacy` 报告）；向导仅在 `isDesktop() && legacy.detected === true` 时渲染清理入口（纯函数 `wiringCleanupEntryVisible`），无旧条目 / 状态缺失 / web 宿主均隐藏；清理成功后 refresh 使入口随 `detected=false` 隐藏，成功计数另走 toast。
- **文案口径**：确认文案明确 `.credentials.yaml` 的 `records:` OAuth grants 逐行保留、新 `buddy-switch` 托管条目不动、multica 等白名单外 profile 不改动、写前备份失败回滚；文案与 `dsh.rs` 实际清理范围一致（路由仅白名单 profile；refs/env 仅 home 级 `.credentials.yaml` 顶层 refs 与 `.env` 中的已知旧键）。

## 代码落点

| 层 | 文件 | 职责 |
|:--|:--|:--|
| core | `crates/buddy-switch-core/src/modules/agent_wiring.rs` + `agent_wiring/dsh.rs` | 目标规格、plan / apply / verify / restore、指纹、测通分类、极小补全探测、专用结构分类（`DedicatedKind`：Zcode / GrokTables / McodeYaml / OmpYaml / Dsh / None）、fail-closed 守卫（当前恒 None）、单测；dsh 三件联动独立子模块 |
| 桌面命令 | `src-tauri/src/commands/skills.rs`（追加） | `agent_wiring_status` / `agent_wiring_plan` / `agent_wiring_apply`（v17 起 `models: Option<Vec<WiringModel>>`）/ `agent_wiring_restore` / `agent_wiring_test` / `agent_wiring_cleanup_legacy`（v17；已注册于 `src-tauri/src/lib.rs` `invoke_handler`）；`wiring_desired` 组装在 `src-tauri/src/commands/mod.rs` |
| 桌面注册 | `src-tauri/src/lib.rs`（追加） | 上述命令进 `invoke_handler`（v17 新增 `agent_wiring_cleanup_legacy` 注册见报告 HOTSPOT_EDITS） |
| HTTP 路由 | `crates/buddy-switch-server/src/api/skills.rs` | 同名 REST 路由，两宿主同步；plan/apply 请求体 `models` 由 `crates/buddy-switch-server/src/api/mod.rs::wiring_desired_from_body` 解析；v17.2 已补 `POST /api/agent-wiring/cleanup-legacy`（见下文「桌面命令 / server 路由 / 缺省值口径」） |
| 前端数据 | `src/lib/api/agent.ts`、`src/lib/api/agent-bindings.ts`（追加） | 命令包装、响应类型（`WiringTargetStatus` 含可选 `unsupported` / `unsupportedReason`）；v17 `WiringDesiredInput.models` 类型扩展见报告 HOTSPOT_EDITS（`...desired` 展开已自动透传） |
| 前端纯函数 | `src/lib/agent-wiring.ts` | 目标元数据、状态 / 分类词条键映射、端点归一化、条目统计、`disabled` / `disabledReason`（当前 14 目标均未禁用，字段保留为扩展点）、`wiringTargetDisabled`；v17 新增 `buildWiringModels` / `normalizeReasoningEfforts`（台账/目录模型 → camelCase `WiringModelInput`） |
| 前端组件 | `src/components/gateway/agent-wiring-guide.tsx`、`src/v4/features/agent-binding/**` | 接入向导面板与 Agent 绑定页（取数 + 动作转发，不在前端拼配置） |
| 原型 | `docs/prototype/agent-wiring-wizard.html` + `verify-wiring.cjs` | 三步向导行为断言 |

## 写操作纪律（红线）

1. **预检失败 0 写入**：JSON / JSONC 目标先解析现有文件；解析失败即中止，原文件字节不变。
2. **首次基线与本次备份分开**：已有文件按文件备份至 `~/.buddy-switch/agent-wiring/<target>/backups/<uuid>/`。`state.json` 记录入口归属、托管快照、路径摘要、首次备份定位与原文摘要、最后写入摘要。重新应用或换绑仍做写前备份，但沿用首次原值；还原成功清除状态后才开始新一轮。状态和备份都按私密数据保管。
3. **整组检查后还原**（`agent_wiring/baseline.rs`）：先核对归属、基线完整性、文件集合、路径及首次备份摘要。旧记录缺基线、备份丢失或损坏、托管字段被改或删除时停止，不从最近备份猜原值。通常要求现文与最后写入一致，按首次原文恢复；首次不存在的文件可留下空配置（JSON/JSONC 为 `{}`、DSH 的 `.yml` 为 `[]`、其余为空文本），不保证删文件或逐字节复原。
   - **有限合并**：Claude Code 重写或还原时，三项托管 `env` 值仍匹配才允许保留可兼容的其它 JSON 改动；还原按原先有无分别恢复或移除，可能重新排版。Copilot 仅还原时允许托管 `providers` 条目完全一致的合并，保留其它条目。其余目标即使仅格式或非托管字段变化，也可能阻止重写或还原。
   - **失败边界**：写前复核，写后回读，失败尝试回滚；还原回读或状态清理失败时只尝试撤回仍与本次写入一致的文件。客户端文件、接入状态和绑定台账不是跨目录原子提交，报错后应核对现场与备份。
4. **条目感知的子集漂移**：apply 后把托管字段快照记进 `state.json`；verify 按状态记录里的 `managed` 快照逐 slot 做**托管字段子集匹配**（不再整块指纹全等）——托管块内用户自有的其它键值保留且不计为漂移；块内托管字段被改 / 缺失 / 标记损坏仍判 `drifted`。`fingerprint` 字段仍按原契约回传。数组目标同样按条目定位托管条目后做字段子集比对，混入的自有阵列条目不计漂移。
5. **凭据红线**：产出 / 写入文本不得命中 `backup::CREDENTIAL_KEYS`
   （`access_token` / `refresh_token` / `accessToken` / `refreshToken` / `$wbEncrypted` / `jwt` 等键名）。
   接入写入的是本网关自己的 `sk-uni-…` Key；core 侧写入前过一遍 `contains_credential_key`。

6. **双入口互斥**：客户端接入与 Agent 绑定的应用、还原共用进程内写锁。已有归属时须从原入口还原或解绑，再换入口；已有绑定记录但缺接入状态时停止写入。绑定台账不可读或解析失败时，写前归属检查报错。`plan` 或 `verify` 通过不代表写前检查通过；已读状态缺可靠基线时，原本的 `wired` 降为 `drifted`。

## 状态与分类线串（前端 / 后端 / 原型逐字一致）

接入状态：`wired` · `drifted` · `not-wired` · `parse-failed`。

测通分类：`ok` · `auth_failed`（401/403）· `quota_exceeded`（402/429）·
`model_not_found`（404 / body 提示 model not found）· `unreachable`（传输失败 / 5xx）。

## 命令 / 路由对照

| Tauri 命令 | HTTP 路由 | 方法 | 说明 |
|:--|:--|:--|:--|
| `agent_wiring_status` | `/api/agent-wiring/status` | GET | 14 目标状态清单（漂移检测） |
| `agent_wiring_plan` | `/api/agent-wiring/plan` | POST | 只读预检差异 |
| `agent_wiring_apply` | `/api/agent-wiring/apply` | POST | 执行接入 |
| `agent_wiring_restore` | `/api/agent-wiring/restore` | POST | 还原到接入前 |
| `agent_wiring_test` | `/api/agent-wiring/test` | POST | 极小补全探测 + 分类 |
| `agent_wiring_cleanup_legacy`（v17，仅 dsh） | `/api/agent-wiring/cleanup-legacy` | POST | 显式清理旧 `buddy` 路由 / `BUDDY_SWITCH_API_KEY`·`BUDDY_API_KEY` refs·env；`{ target, routes?, refs?, env? }`，传输缺省全 `true`（口径见下节） |

POST 请求体：`{ target, baseUrl, rootUrl, key, model, models? }`（test 只用 `rootUrl` / `key` / `model`）。
`models` 为可选数组，元素支持裸字符串或对象 `{ id, name?, contextWindow?, maxTokens?, input?, reasoningEfforts? }`
（`reasoningEfforts` 为对象映射或 `false`；server 侧 `wiring_desired_from_body` 与桌面 `WiringModel` 反序列化均按此口径）；
缺省 / 空数组回落单 `model` 兜底。plan / apply / verify 响应额外带 `legacy` 报告对象（v17，见上节）。

## D3 · Key 绑定语义（client / model_plan / models）

统一密钥台账记录三绑定字段，与「能访问哪些平台」（`namespaces`）正交：

| 字段 | 取值 | 口径 |
|:--|:--|:--|
| `client` | 14 个在册目标 id（见上方矩阵，dsh 已落地可选）/ `null` | 这把 Key 预留给哪个 Agent 客户端；`null` = 通用 Key |
| `model_plan` | `primary` / `backup` / `default` / `null` | 主用 / 备用 / 跟随默认；`null` 视为跟随默认 |
| `models` | 模型 id 数组（空 = 不限） | 该客户端 Key 可用的模型白名单 |

- 校验口径前后端一致：`client` 必须在册目标；`model_plan` 必须三选一；`models` 不得含空值。前端纯函数
  `parseModelList` / `isValidBindingClient` / `isValidModelPlan`（`src/lib/agent-wiring.ts`）提交前先拦一道。
- 改绑走 `update_client_binding` / HTTP `POST /api/unified-gateway/keys/client`：只动绑定字段，不改
  hash、命名空间授权、策略与明文台账。
- **网关消费归 ws-a**：`/v1/models` 按 `models` 过滤清单、请求侧越白名单拒绝、`model_plan` 参与主备选路，
  在中继层落地；选号 / 白名单规则不重复写在本文件，见 `ROUTE-DECISION-OBSERVABILITY.md`。

### 主备语义与回落边界（R4 拍板）

绑定数据只有 `model_plan` 标签 + `models` 白名单数组，无单独主备配对字段，据此约定：

- **角色映射**：`models` 按有序白名单解读——`models[0]` = 主模型，`models[1]`（若存在）= 备用模型；`models` 为空或 `model_plan` 为 `null` / `default` 时保持现状，不回落。
- **触发条件**：上游返回 429、500、502、503、504，或连接 / 超时 / EOF 类传输错误；不含 400 / 401 / 403 / 404 等请求 / 鉴权错误。
- **回落规则**：主模型遇可重试失败，且 `models.len() >= 2`、`models[1] != models[0]`、备用尚未尝试过时，把请求模型替换为 `models[1]` 重发**仅一次**（总尝试 ≤ 2，不与账号轮换循环叠加）。`model_plan == "backup"` 时直接以 `models[1]` 作为首选主模型，该失败不再二次回落。
- **可观测**：回落写入统一作用域 `route_decisions.jsonl` 的 `modelFallback: { from, to, reason }`（`reason` 为 `status_<code>` 或 `transport`）；`#[serde(default)]` 兼容旧台账，字段表见 `ROUTE-DECISION-OBSERVABILITY.md`。

#### C4 · 价格表与美元账本口径

##### 价格表持久化与热更新

- 价格表落盘 `<home>/price_table.json`：内置默认表 + 用户覆写；文件缺失 / 损坏回落内置默认表，不臆造价格。
- 保存链路：逐条校验（模型名非空、input / output / cached 三档单价 ≥ 0）→ 与内置同名条目合并覆写
  → 原子写盘 → 进程内共享表 `SharedPrices` 写锁替换；保存后后续新请求按新价计费（进程内热更新）。
- 未收录模型成本按 0；缓存价留空视为跟随输入价。

##### 命令 / 路由

| Tauri 命令 | HTTP 路由 | 方法 | 说明 |
|:--|:--|:--|:--|
| `get_price_table` | `/api/gateway/price-table` | GET | 全量单价表（内置 + 用户覆写） |
| `save_price_table(entries)` | `/api/gateway/price-table` | POST | 校验 + 落盘 + 热更；请求体 `{ entries: [...] }` |

##### 美元账本水位

- 用量 / Key 列表接口回传 `usage.budget`：`spentToday` / `spentThisMonth` / `remainingDaily` /
  `remainingMonthly` / `dailyLimit` / `monthlyLimit` / `inFlight`；日 / 月预算字段以既有 policy 字段为准。
- 前端水位视图展示今日 / 本月花费与剩余；字段无数据显 `—`，不造 0；老后端无 `budget` 字段时不显预算块。

##### 边界

- 价格表编辑不写凭据；条目来源（`builtin` / `user`）在草稿中保留，避免覆写后内置来源被抹掉。
- 中继侧模型白名单过滤、越白名单拒绝、`model_plan` 主备选路消费归 ws-a，见
  `ROUTE-DECISION-OBSERVABILITY.md`，本文件不重复登记。

## 已知边界（后续迭代）

- **进程守卫已接，跨平台映像名为近似口径**：apply 预检通过后、写盘前探测目标客户端进程；仍在运行则以
  `agent.wiring.client_running` 中止且 0 写入。规格表存 Windows 映像名（`*.exe`），macOS / Linux 探测时
  自动剥离 `.exe` 后缀按进程 stem 跑 `pgrep -x`；未覆盖包装进程 / 别名进程名，跨平台准确率待真机复核。
  IDE 类目标映像名判定列入后续迭代。
- **Key 明文来源**：向导取第一把启用中且已存明文的 Key；台账缺明文时接入 / 测通按钮置灰，不编造 Key。
  绑定 `models` / `model_plan` 的中继选路消费由 ws-a 落地（见上节）。
- **TOML 不整文件解析**：Codex 配置用 `# >>> buddy-switch` / `# <<< buddy-switch` 标记块圈定托管段，
  块外文本逐字不动；不做整文件 TOML 校验。Grok 专用 TOML 按引号表名读写，旧表残块由专用清扫器剔除。
- **JSONC 注释保留**：解析前剥离注释；合并后按 2 空格缩进重排，块外**键值**保留，既有排版缩进与
  注释属已知限制（值级保留，未达 `client_settings` 的字节级扫描档）。
- **多模型清单写入**：dsh 已支持 `desired.models` 多模型（含 `contextWindow/maxTokens/input/reasoningEfforts`，
  `reasoningEfforts` 支持对象与 `false` 两种口径）；**v17 桌面命令面 `wiring_desired` / `agent_wiring_plan/apply`
  已接受并透传 `models`**（`WiringModel` 派生 `Deserialize` + camelCase），server `wiring_desired_from_body`
  本就解析 `models`。**剩余前端接线**：向导 `src/components/gateway/agent-wiring-guide.tsx` 与
  `src/lib/api/agent.ts` 的 `WiringDesiredInput.models` 扩展属本轮允许清单外文件，精确 patch 见 v17 报告
  HOTSPOT_EDITS；v4 绑定页走 `agent_bindings_apply`（core `agent_bindings.rs` 仅把字符串模型转 id-only
  `WiringModel`，`reasoningEfforts` 透传需该热点文件配合，亦见 HOTSPOT_EDITS）。kimi / copilot 顶层模型清单、
  zcode 多 `personalModelIds` 等其它目标的多模型展开仍 deferred。
- **通用标记块残块清扫**：Grok 专用表已做旧表整表剔除；TOML / Env / Yaml 通用标记块在标记损坏后重写，
  旧叶键残块的整段清扫列入后续迭代（漂移检测仍能识别损坏态）。
- **本机缺失目录**：`.zcode` / `.pi` / `.grok` / `.minimax` / `.omp` 本轮按临时目录合成夹具验证；
  真实副本回放（`WB_REPLAY_REAL=1`）仅命中本机存在的 5 个目标（claude-code / codex / kimi / gemini / agy）；
  真实客户端版本字段若与参考有出入，待真机出现数据后再校准。
- **页面装配**：向导组件已挂到统一网关概览页（接入说明卡之后）；Agent 绑定为左侧功能栏独立页（见
  `PROVIDER-AND-AGENT-BINDING.md` §14）。

## 测试覆盖

- core 单测（`agent_wiring.rs` 内 `#[cfg(test)]`，**v17.2 复测 `agent_wiring` 36 passed / 0 failed**（2026-12-22，含 3 个 dsh 三件联动用例 + 6 个 v17 旧名迁移 / 探测用例）；`agent_bindings` 16 passed / 0 failed 为 v15 记录）：
  - 标记块三件套：`marked_block_first_write_and_idempotent`（TOML / Env / Yaml 三档首次写入各一个标记块，二次 apply 不重复）、`marked_block_preserves_user_content`（块外既有注释 / 键值保留）、`marked_block_drift_edit_marker_removed_or_corrupted`（三档 × 三场景：改托管值 / 删 BEGIN / END 损坏均判 `drifted`）；
  - 备份与还原：`backup_written_before_apply_and_restorable`（写前备份存在且字节 == 接入前原内容；还原后用户内容保留、托管块与凭据键移除）、`readback_parses_user_edited_managed_value`（回读取到用户手改后的托管值，漂移条目定位到被改键）；
  - 真实结构往返：`zcode_real_structure_round_trip`（双规则数组断言 + 外部规则保留 + 漂移 + 还原）、`pi_real_structure_round_trip`、`grokbuild_real_structure_round_trip` + `marker_corrupted_reapply_sweeps_orphan`、`mcode_real_structure_round_trip`、`omp_real_structure_round_trip`；`array_target_foreign_entries_not_drifted`（外部条目不计漂移 + 还原保留）；
  - dsh 三件联动：`dsh_three_file_apply_verify_restore_round_trip`（三 profile 落盘可解析 + records/无关 refs 保留 + `.env` 写入 + wired/漂移/restore + 幂等 + 多模型/reasoningEfforts 字段）、`dsh_home_shadow_rejects_apply_without_writes`（home 遮蔽 apply 拒绝且 0 写入）；
  - v17 旧名迁移：`dsh_legacy_old_only_auto_migrates_on_apply`（旧-only 路由/refs/env 自动改名迁移、records 与无关条目保留、二次 apply 幂等）、`dsh_legacy_coexistence_kept_then_explicit_cleanup`（新旧并存默认不删 + 报告 hint，显式 `cleanup_legacy` 清理且新托管/records 保留、二次清理幂等）、`dsh_legacy_absent_noop_and_unsupported_target`（无旧条目 apply/cleanup 空操作，非 dsh 目标返回 unsupported）、`dsh_legacy_cleanup_home_shadow_rejected`（home 遮蔽 cleanup 同样 fail-closed 且不改文件）；
  - v17.2 探测与 multica 固化：`dsh_legacy_status_detection_readonly`（verify / list_targets 对 dsh 返回 `legacy.detected`：无旧条目 false、旧-only 与并存 true，只读不写盘）、`dsh_cleanup_legacy_keeps_multica_profile_byte_unchanged`（web/headless/acp/multica 四 profile 含旧路由时，清理只清白名单三处，multica 文件字节级不变）；
  - server 路由（`buddy-switch-server` bin 测试，`--bin buddy-switch agent_wiring_cleanup_legacy` **3 passed / 0 failed**，2026-12-22）：`agent_wiring_cleanup_legacy_route_rejects_unknown_target`（未知 target 400）、`agent_wiring_cleanup_legacy_rejects_non_dsh_target`（codex 400 `agent.wiring.unsupported`）、`agent_wiring_cleanup_legacy_dsh_success_temp_home`（真实 `router()` + 隔离 `DSH_HOME`：省略 routes/refs/env 走传输缺省全 true，断言 200、`removedCount=7`、白名单三处旧路由/refs/env 清除、新 `buddy-switch` 路由与 `records:` OAuth grants 保留、multica 字节不变）；
  - 桌面命令面：`src-tauri/src/commands/mod.rs` 内 `wiring_desired_tests` 覆盖多模型（含 reasoning_efforts 对象/false）透传、None/空回落、camelCase 反序列化；
  - 既有链路：4 种格式往返、块外键值保留、解析失败 0 写入、四类错误 + 成功分类、未知目标带码拒绝、JSONC 注释剥离、运行中守卫拒绝、还原前 not-wired / parse-failed 拒绝、目标映像名声明；`replay_on_real_config_copies`（env 开关门控的真实副本回放，bind / drift / restore 全流程）。
- 前端 vitest（`src/lib/__tests__/agent-wiring.test.ts`、`src/v4/features/agent-binding/__tests__/`）：目标 id 冻结、状态 / 分类映射、`/v1` 端点归一化、预检 / 漂移条目统计；D3 绑定口径（模型清单解析去空去重、方案 / 客户端在册校验、方案词条键映射）；dsh 元数据不再禁用（`agent-wiring.test.ts`），`AgentBindingTab.render.test.tsx` dsh 用例改为可写断言（无「暂不可写」、未选供应商由表单门禁禁用、选供应商后可提交）。**v17** `agent-wiring.test.ts` 新增 `buildWiringModels` / `normalizeReasoningEfforts` 8 个用例（裸字符串、snake_case→camelCase、reasoning_efforts 数组→对象、false/对象保留、去重去空、脏数据不臆造）；v17 复测三文件 **84 passed / 0 failed**（agent-wiring 22、agent-binding-logic 50、AgentBindingTab.render 12）。**v17.2** 定向复测三文件 **33 passed / 0 failed**（`src/lib/__tests__/agent-wiring.test.ts` 24、`src/lib/api/__tests__/agent-wiring-cleanup.test.ts` 2、`src/components/gateway/__tests__/agent-wiring-guide-cleanup.test.tsx` 7）：新增 `wiringCleanupEntryVisible` 显隐纯函数用例与向导「detected=false / legacy=null / 状态缺失均隐藏」用例，清理入口改为仅 `desktop && legacy.detected===true` 渲染。
- 类型 / 编译：`npx tsc --noEmit` 退出 0；`cargo check -p buddy-switch-rust` 退出 0（`agent_wiring_cleanup_legacy` 未注册告警为预期，注册见报告 HOTSPOT_EDITS）；`cargo test -p buddy-switch-rust --lib commands` 因**允许清单外**的 `src-tauri/src/commands/sessions.rs:827/839` 测试代码 `WindowsTerminalLaunch` 缺 `Debug` 派生而无法编译测试目标（与本次改动无关，未修）；该测试构建中编译器仅报 sessions.rs 2 个错误，本任务改动的 `commands/mod.rs` / `commands/skills.rs` 无错误。
- 原型断言（`verify-wiring.cjs`）：目标行、三步向导、每行四动作、五类测通标签、接入 / 还原状态切换、步骤切换。
