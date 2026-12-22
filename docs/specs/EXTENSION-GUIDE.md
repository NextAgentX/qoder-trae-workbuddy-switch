# Buddy Switch 现行架构与扩展指南（Rust/Tauri + v4 前端）

> 状态：现行
> 最后核对：2026-12-20（基于当日工作区快照；行号可能随提交漂移，以符号名为准）
> 适用读者：新增 Tauri 命令、v4 页面、Provider、Agent 插件/绑定的开发者。
> 配套文档：功能逻辑总览 [`ITERATION-2026-12-FUNCTIONAL-LOGIC.md`](ITERATION-2026-12-FUNCTIONAL-LOGIC.md)；开发环境与门禁 [`../guides/DEVELOPMENT.md`](../guides/DEVELOPMENT.md)；网关集成与新上游清单 [`../guides/GATEWAY-CLIENT-INTEGRATION.md`](../guides/GATEWAY-CLIENT-INTEGRATION.md)；文档地图 `docs/README.md`（由主文档维护者更新）。
> 历史原型记录（只读，勿当现状）：`PROTOTYPE-V8~V13-2026-12.md`、`PROTOTYPE-UX-CLEANUP-2026-12.md`。

---

## 1. 目录与分层

| 层 | 职责 | 落点 |
|---|---|---|
| v4 壳层 | 导航/路由/页头帮助/平台分区容器 | `src/v4/V4App.tsx`（`PAGES` 页面表）、`src/v4/store.ts`（`V4Dest`/`NAV`/`ALL_DESTS`/`DEST_LABEL`）、`src/v4/page-help.ts`（`PAGE_HELP`）、`src/v4/PlatformDestinationTabs.tsx`；平台分区渲染按域落在 `src/v4/` 与 `src/v4/features/<域>/`（具体页面文件重构拆分中，以目录为准） |
| v4 页面与 features | 页面组件 + 按域功能（plugins/providers/accounts/gateway/policies/usage/agent-binding/agent-sessions） | `src/v4/pages/`、`src/v4/features/<域>/`（如 `features/providers/` 供应商域目录、`features/plugins/agent-plugins.ts` 插件注册表）；域内具体组件文件在重构拆分中，引用以目录与导出符号为准 |
| 前端 API 适配层 | 桌面 invoke / webui fetch 双通道、demo 内存态、类型 | `src/lib/api/client.ts`（`call` L847、`httpCall` L820、`ROUTES` L214、`DEMO_READ_COMMANDS` L45、`ALIASES` L765）、`src/lib/api/<域>.ts`（wrapper）、`src/lib/api.ts`（barrel，仅聚合重导出） |
| demo 夹具 | 演示模式只读命令的内存返回 | `src/lib/screenshot-demo.ts`（`screenshotDemoResponse` L4292，逐命令 `case`） |
| 核心业务 crate | 台账/账号/备份/会话/策略/Agent 绑定等纯逻辑与持久化 | `crates/buddy-switch-core/src/modules/`（`providers.rs`、`backup.rs`、`export_import.rs`、`v4_policies.rs`、`session.rs`、`agent_bindings.rs`、`agent_wiring.rs`、`gateway_ledger.rs`、`usage_stats.rs` 等；平台子目录 `trae/`、`qoder/`） |
| 网关数据面 crate | 入站协议、选号池、上游转发、请求日志、Key 存储 | `crates/buddy-switch-gateway/src/`（`logging.rs` 的 `RequestMeta`/`keyScope`、`apikey.rs`、`pool/`、`protocol/`、`routes/`） |
| webui HTTP server | 浏览器模式的管理面 API（**无 lib 目标，不能 `cargo check`**） | `crates/buddy-switch-server/src/api.rs`（路由表 + handler，359 条路由）、`api_guard.rs`（来源/令牌防线）、`main.rs`（绑定与后台任务） |
| Tauri 桌面壳 | 桌面命令、托盘、Qoder WebView 等 | `src-tauri/src/commands.rs`（393 个 `#[tauri::command]`）、`src-tauri/src/lib.rs`（`generate_handler!` 登记 + 后台任务表）、`tray.rs`、`qoder_web.rs`；权限 `src-tauri/capabilities/default.json` |
| 门禁/构建脚本 | 契约、选择器、作用域、平台、原型等检查 | `scripts/check-*.cjs|mjs`（见 §6 门禁表） |
| 文档 | 现行 spec、guides、冻结原型、复审历史 | `docs/specs/`、`docs/guides/`、`docs/prototype/`（冻结 HTML）、`docs/history/`（复审报告） |

数据流：桌面端 `call()` → Tauri `invoke` → `commands.rs` → `core`；webui 端 `call()` → `httpCall()` → `ROUTES` → `buddy-switch-server` `api.rs` → `core`。两条通道共用同一批 core 函数，**命令名与参数形状必须一致**（`npm run check:api` 守名字层，见 §6）。

### 1.1 文档地图（写代码前先读）

- `docs/specs/`：现行设计与功能逻辑（约 70 篇）。功能总览读 `ITERATION-2026-12-FUNCTIONAL-LOGIC.md`；架构专题读 `UNIFIED-GATEWAY-ARCH.md`、`AGENT-WIRING.md`、`PLATFORM-PLUGIN-MANIFEST.md`、`AT-REST-ENCRYPTION.md`、`PROVIDER-AND-AGENT-BINDING.md`；`PROTOTYPE-*.md` 为只读原型历史（文首有冻结横幅）。
- `docs/guides/`：开发环境与门禁（`DEVELOPMENT.md`）、网关客户端集成与新上游清单（`GATEWAY-CLIENT-INTEGRATION.md`）、插件（`plugins.md`）、Docker（`DOCKER.md`）、Linux webui 回退（`LINUX-WEBUI-FALLBACK.md`）。
- `docs/history/`：历次复审与设计决策记录（含本次 `review-2026-12-20.md`）。
- `docs/prototype/`：冻结的迭代原型 HTML 与验收脚本（只读，勿在其上改功能）。
- `docs/README.md`：文档总地图（由主文档维护者更新；新增 spec 后记得登记）。

---

## 2. 新增 Tauri 命令 checklist（桌面 + webui 双通道）

以 `gateway_providers_test` 为参照：`commands.rs:7252-7253` 定义、`src/lib/api/providers.ts:66-68` wrapper、`client.ts` `ROUTES`、`server/api.rs:1056` 路由。

1. **定义命令**：在 `src-tauri/src/commands.rs` 加
   `#[tauri::command] pub async fn xxx(payload: Value) -> Result<Value, String>`。
   - **Tauri v2 参数默认 camelCase**：Rust 形参 `account_id` 对应前端键 `accountId`，**不要盲目加 `rename_all`**；只有显式 snake_case 契约才写 `#[tauri::command(rename_all = "snake_case")]`。
   - 单 `Value` 参数的命令，前端必须包一层对象：`call("xxx", { payload: {...} })`（对照 `providers.ts:67` ↔ `commands.rs:7253`）。多参数命令直接平铺对象字面量。
   - 返回优先 `serde_json::json!({...})` 或带 `#[serde(rename_all = "camelCase")]` 的结构体；错误当前多为 `Result<_, String>` 中文字符串（见 §6 错误信封）。
2. **登记 handler**：在 `src-tauri/src/lib.rs` 的 `generate_handler!` 加入命令名。现状 393 个命令定义与 393 个注册一一对应；漏登记桌面端 invoke 直接失败，`check:api` 的 invoke 面会红。
3. **前端 wrapper**：在 `src/lib/api/<域>.ts` 加 `export function xxx(...) { return call<T>("xxx", { ... }); }`，参数必须是**对象字面量**（不要位置参数）；若新建域文件，在 `src/lib/api.ts` barrel 加 `export * from "./api/<域>";`。
4. **client.ts 双通道登记**（`src/lib/api/client.ts`）：
   - `ROUTES`（L214）加 `{ method: "GET"|"POST", path: "/api/..." }`（webui fetch 通道；纯桌面专属命令可不加，但需在 `check:api` 桌面专属豁免名单内，默认应加）。
   - **demo 可响应命令分三类登记**（`src/lib/api/client.ts`，均须在 `src/lib/screenshot-demo.ts` 的 `screenshotDemoResponse` 加 `case "xxx"` 返回演示数据）：① 纯只读快照进 `DEMO_READ_COMMANDS`（常量名保留历史命名；其中仍暂存少量历史遗留的内存态模拟写例外，新增模拟写不得再混入）；② 演示内存态模拟写（真实模式是写操作、demo 仅会话内内存承接，如 `apply_mcp_sync`）进 `DEMO_SIMULATED_WRITE_COMMANDS`；③ 刻意假延迟/特殊夹具、不走 `call()` 统一分支的旁路进 `DEMO_ONLY_BYPASS_COMMANDS`。门禁 6/6a/6b 强制：每个 demo case 必须属于三类之一，三类集合互斥（不得重叠）。无 demo 夹具的真实写/动作命令不进表，演示模式抛「演示模式不可用」。
   - 旧命令保留为别名时，在 `ALIASES`（L765）登记 `旧名: "新名"`；别名值必须是自身有 `call()` 引用的活命令（门禁第 3b 条）。
5. **webui server 通道**（需要浏览器模式时）：在 `crates/buddy-switch-server/src/api.rs` 加 `.route("/api/...", get/post(api_xxx))` 与 `async fn api_xxx(Json(body): Json<Value>) -> Response`（参照 L1053-1061 路由、L10854 起 handler）。
   - **scope 参数化命令四处同步**：① `commands.rs` 命令签名带 `scope`；② 前端 TS 键用 `scope`；③ server handler 从 body/query 读取 `scope` 且非法值 **fail-closed**（参照 `account_trash_list`，非法 scope 返回 4xx，禁止 `?? DEFAULT_SCOPE` 静默回落）；④ 命令名加入 `scripts/check-api-contract.cjs` 的 `SCOPE_PARAMETERIZED`（L91）。
6. **跑门禁**：`npm run check:api`（invoke / call / server 路由 / ROUTES 四面，外加 demo 白名单、ALIASES 链、scope handler 读取、多参键名比对；详见 §6.7）。
7. **权限核对**：若命令用到 `dialog`/`opener` 等 Tauri 插件，手工核对 `src-tauri/capabilities/default.json`（`check:api` 不覆盖 capabilities，见 `docs/guides/DEVELOPMENT.md:285`）。
8. **Rust 验证**：core 改动跑 `cargo check -p buddy-switch-core --lib`；src-tauri 改动跑 `cargo check --workspace`（`docs/guides/DEVELOPMENT.md:259`）。`buddy-switch-server` 无 lib 目标、无法本地编译，改完需人工核对路由/handler 语法。本机 `cargo test` 因 openssl-sys/perl 失败，单测代码仍须写完整，在 CI/他机执行。

### 2.1 端到端样例：`gateway_providers_test`（只读探测命令）

1. `commands.rs:7252-7253`：`#[tauri::command] pub async fn gateway_providers_test(payload: Value) -> Result<Value, String>`，内部调 `providers::test`。
2. `src-tauri/src/lib.rs`：`generate_handler!` 登记 `gateway_providers_test`（check:api 的 invoke 面）。
3. `src/lib/api/providers.ts:66-68`：`call<ProviderTestResult>("gateway_providers_test", { payload: provider })`。
4. `src/lib/api/client.ts:734`：`ROUTES` 条目 `{ method: "POST", path: "/api/gateway/providers/test" }`；该命令发起网络探测（动作），**不**进 `DEMO_READ_COMMANDS`（demo 模式走不可用提示）。
5. `crates/buddy-switch-server/src/api.rs:1056`：`.route("/api/gateway/providers/test", post(api_gateway_providers_test))` + handler（参照 L10854 起的 `api_gateway_providers_list`）。
6. 门禁：`npm run check:api` 全绿；scope 参数化命令另需 §2-5 的四处同步。

---

## 3. 新增 v4 页面 checklist

外层路由 `path="/v4/*"` 已在 `src/App.tsx:1243` 通配挂载 `<V4App/>`，**不要在 App.tsx 重复加 Route**；页面目的地由 v4 壳层管理。

1. **`src/v4/store.ts` 四处**：`V4Dest` 联合类型（L4）、`NAV` 导航项（L29）、`ALL_DESTS`（L68）、`DEST_LABEL`（L73）。
2. **`src/v4/page-help.ts`**：在 `PageHelpKey` 联合类型与 `PAGE_HELP`（L15）补页头「?」说明（口径对齐原型页头帮助）。
3. **`src/v4/V4App.tsx`**：在 `PAGES`（L38）注册组件（`PAGES[dest] ?? OverviewPage`，L86）。
4. **页面组件**：放 `src/v4/pages/` 或 `src/v4/features/<域>/`；数据一律走 `src/lib/api/<域>.ts` wrapper（§2），不要在组件里直接 `invoke`/`fetch`。
5. **带平台分区时**用 `src/v4/PlatformDestinationTabs.tsx`（L27）：props 为 `dest` / `generic` / `title` / `subtitle` / `eyebrow?` / `anno?` / `actions?` / `actionsForActive?`；平台分区由 `getPlatformFeaturePlugin(product)` + `sectionsForDestination(plugin, dest)` 派生，平台清单见该文件 `PLATFORMS`。
6. **状态与选择器**：用 zustand 时选择器须过 `npm run check:store-selectors`；页面级 hook 单实例 + props 下发，避免同页多实例各自全量 `saveV4Policies` 造成快照覆盖（A2-21）。
7. **演示模式**：页面初始只读命令按 §2-4 进 `DEMO_READ_COMMANDS` + screenshot-demo case，否则 `build:demo` 报错。
8. **原型对照**：若新页面来自原型迭代，同步 `npm run check:proto`（`scripts/check-prototype-behaviors.cjs`）；页面基线检查 `npm run check:pages-base`。

---

## 4. 新增 Provider（供应商台账）

1. **core 台账**：`crates/buddy-switch-core/src/modules/providers.rs`
   - `ProviderRecord`（`#[serde(rename_all = "camelCase", default)]`）声明字段；**新字段必须同时加结构体字段与 `Default` 实现**——serde 对未声明 JSON 字段默认忽略，保存时会被丢弃。
   - 复用 `upsert_record`（合并/校验/原子写）、`list`/`save`/`delete`；台账文件路径由 `providers_file_path()` 决定（providers.json）。
   - `test(payload)` 为无状态探测；测试成功/失败后 best-effort 写回 `lastTestedAt`（RFC3339 UTC 秒精度字符串）与 `lastTestStatus`（`"ok"`/`"failed"`），写盘失败不得改变测试返回（2026-12-20 已落地，见 `merge_test_result` / `record_test_result_at`）。
   - `models` 抓取走 `fetch_models`/`providers_http.rs`；预设在 `providers/presets`（`presets::all()`）。
2. **server 路由**：`crates/buddy-switch-server/src/api.rs:1053-1057` 五条（list/save/delete/test/models）+ 对应 handler（如 L10854）。
3. **前端**：`src/lib/api/providers.ts`（`GatewayProvider` 类型 + wrapper，时间字段与后端同形）、`src/v4/features/providers/` 目录（供应商页组件与域逻辑；重构拆分中以目录为准，不引用具体 Tab/逻辑文件名）。
4. **网关侧**：统一网关命名空间与上游契约见 `docs/specs/UNIFIED-GATEWAY-ARCH.md` §11；新上游完整清单（选号池/协议/端口/后台任务）见 `docs/guides/GATEWAY-CLIENT-INTEGRATION.md` §4.3。
5. **独立端口（dedicated_port）当前不支持**：Provider 级独立端口属 `PROVIDER-AND-AGENT-BINDING.md` §13 的 v2 待拍板项（端口分配/冲突检测/网关路由/生命周期，成本高），UI 与后端均不得承诺；平台网关固定端口段见 GATEWAY 指南附录 A（57891/57892/57894/57895 等）。
6. **测试**：`providers.rs` 测试模块用 `tempfile::tempdir()` + `upsert_record`/`load_records_at` 断言；纯函数（如 `merge_test_result`）优先单测。

---

## 5. 新增 Agent 插件 / 绑定

### 5.1 前端注册表（散点，新增一个 Agent 需同步）

- `src/v4/features/plugins/agent-plugins.ts`：`AGENT_PLUGINS`（L93，当前固定数量，新增后同步插件测试的数量断言）。
- `src/v4/features/plugins/agent-logos.ts`：`AgentLogo`（L32）。
- `src/v4/features/plugins/agent-filter.ts`：分组与筛选纯函数（`agentBarGroups` L78、`visibleAgentIds`、`filterAccountsByAgent` 等）。
- `src/v4/features/plugins/agent-backend-map.ts`：后端插件映射（`AGENT_BACKEND_ALIASES` L25、`resolveBackendPluginId` L35、`backendEntryForAgent` L47、`mappedAgentIds` L57）。
- 筛选条组件：`src/v4/features/plugins/` 下的 Agent 筛选条（`AgentFilterBar` / `AccountAgentFilterBar`，已知重复，重构候选见 A2-23）；usage 侧 `appTypeLabel`、Quota 账本公式、`src/lib/platforms/registry.ts` 平台登记也要核对（A2-24 硬编码散点）。

### 5.2 后端绑定与接线

- `crates/buddy-switch-core/src/modules/agent_bindings.rs`：绑定 list/apply/unbind/verify。
- `crates/buddy-switch-core/src/modules/agent_wiring.rs`：plan/apply/restore/test/status；`status` 返回 `status=drifted` + `targets[].driftEntries` 漂移明细（条目 `{key,current,desired,state}`，前端直接消费，无需新命令）。
- 命令：`commands/skills.rs` 中 `agent_bindings_*`、`agent_wiring_*`；server 路由 `api/skills.rs`（agent-bindings 4 条 + agent-wiring 5 条）。
- 插件 manifest 与宿主契约：`docs/specs/PLATFORM-PLUGIN-MANIFEST.md`、`docs/guides/plugins.md`；绑定/接线语义见 `docs/specs/AGENT-WIRING.md`；冻结词表见 `docs/specs/VOCABULARY.md`。
- **v15 增量**：接线目标 14 个（v15 时 dsh 暂为 fail-closed `agent.wiring.unsupported`；**v16 收尾已收口为三件联动落地**，见 `docs/specs/AGENT-WIRING.md`「dsh 三件联动落地口径」与 `.tmp/v16-handoff/V4-DSH-FOLLOWUP.md`）；上游账本账号 2API 监听（57910–57929）、设备码登录、签到调度与逐家硬边界见 `docs/specs/PROVIDER-AND-AGENT-BINDING.md` §15；账本密封见 `docs/specs/AT-REST-ENCRYPTION.md` §7 第 9 条。
- 绑定 UI：`src/v4/features/agent-binding/` 目录（绑定页组件与域逻辑；重构拆分中以目录为准）。

---

## 6. 横切约定

### 6.1 管理面安全模型（server 通道）

`crates/buddy-switch-server/src/api_guard.rs` 防线：Host 白名单（挡 DNS rebinding）、Origin/Sec-Fetch 校验、写请求必须 `Content-Type: application/json`、可选 Bearer / `X-Admin-Token` 常量时间比较、非回环绑定强制令牌（`main.rs` 绑定段）。桌面 Tauri 通道不经 HTTP server。新增 server 路由默认受 api_guard 保护，不要为图方便绕过；`export-to-path` 类任意路径写命令的纵深缺口见 A4-01（本机进程/显式远程部署场景）。

### 6.2 日志与 Key 脱敏

- 网关请求日志：`crates/buddy-switch-gateway/src/logging.rs` 的 `RequestMeta`；`keyScope` 短名固定为 `wb` / `trae` / `qoder` / `unified`，新作用域先扩展短名映射并同步前端。
- Key 存储：`apikey.rs` 仅存 sha256 摘要 + 前缀，日志禁止落完整 key/Authorization 头；新增日志字段先过脱敏。

### 6.3 错误信封现状

- **server**：`api/mod.rs` 的 `json_err_in("<域>", err, status)` 保留 `error` 文本与 HTTP 状态，委托 `json_err_code` 输出域级稳定码 `<域>.<后缀>`（`error_envelope::domain_code_for_status`：400 `bad_request` / 401 `unauthorized` / 403 `forbidden` / 404 `not_found` / 409 `conflict` / 429 `rate_limited` / 500 `internal_error` / 其它 `request_failed`；10 个 handler 域 accounts/gateway/trae/qoder/sessions/policy/skills/backup/external/misc + `api` 内联；2026-12-20 四轮 574 处已迁移、迁移脚本 `.tmp-review/migrate-server-domain-codes.cjs` 幂等）；写失败路径仍直接用 `json_err_code(status, code, msg)` 给精确领域码（`policy.remote_readonly`、`key.budget_exceeded`、`export.path_outside_roots` 等 7 处，不被域码覆盖）；旧 `json_err` 仅作兜底（`default_code_for_status`，无调用点）。码表见 `crates/buddy-switch-server/src/error_envelope.rs` 头注释。
- **Tauri**：`error_envelope::legacy_err(code, msg)` 产出 `[code] message` 兼容串；`commands/**` 裸 `Err("…")`/`Err(format!(…))` 已批量迁移为 `<域>.command_error` 域级兜底码（`accounts`/`codebuddy`/`gateway`/`internal`/`policy`/`provider`/`session`/`trae`；精确码表见 `src-tauri/src/error_envelope.rs` 头注释）；**第五轮**：新增 `ensure_coded(domain, msg)`——`split_code` 命中（已带 `[code]` 前缀）原样返回，否则 `legacy_err("<域>.command_error", msg)`（不产生双前缀）；41 处 `Err(error)` 形态逐一分类：11 处命令层字符串返回已迁移为 `ensure_coded`，30 处为非返回点（`if let Err` 守卫/日志臂/SSE 流项/结构化 `error:{code,message}`/软空态 `Value`/聚合中间串/文档注释）不改；`accounts` 冻结/存储错误保留 core `文本␟码␟params` 线格式原样透传；`return Err(` 全量枚举仅剩 7 处 webview 字面量错误串；**第六轮**：7 处 webview 字面量全迁 `ensure_coded`（`auth_webview.rs`×2 `auth`、`external_login_webview.rs`×4 `external`、`qoder_web.rs`×1 `qoder`）；3 处结构化 `error:{code,message}`（`commands/trae.rs`）核对均已带码保留；2 处 `errors.push` 聚合抽 `format_hook_install_failure` 终态只加码一次（单测锁无双前缀）；`accounts.rs:874/877` 冻结/刷新存储错误原样透传 core `文本␟码␟params` 线格式（不二次加 `[code]`，注释 + `decode_wire` 测锁定）；非返回点（守卫/日志/SSE/软空态）保持不包装。口径见 `src-tauri/src/error_envelope.rs` 头注释。
- **前端**：`httpCall` 挂 `Error.code`、`asError` 渲染 `[code]` 前缀（无 code 不变）。v4 新命令错误请用 `error_envelope` helper 带稳定码。

### 6.4 加密备份与迁移冻结

- `crates/buddy-switch-core/src/modules/backup.rs`：`export_encrypted_backup` / `preview_import_encrypted_backup` / `import_encrypted_backup` / `migration_frozen_status`；导出走原子写，导入失败回滚，未知 scope **fail-closed**（有单测）。
- 加密与静态落盘见 `docs/specs/AT-REST-ENCRYPTION.md`；新增备份/导入类命令必须复用现有 scope 校验与原子写，不得另起裸写。

### 6.5 时间字段惯例

- 台账记录多用 epoch 毫秒（如 `providers.rs` 的 `createdAt`/`updatedAt` 为 `Option<i64>`，前端 TS 为 `number`）；**例外**：供应商 `lastTestedAt` 为 RFC3339 字符串（`Option<String>` ↔ 前端 `string | null`），与 `lastTestStatus`（`"ok"`/`"failed"`）成对。
- 备份/冻结/审计类时间戳用 RFC3339 UTC 秒精度字符串（`backup.rs:915`、`crypto_at_rest.rs:1155` 的 `to_rfc3339_opts(SecondsFormat::Secs, true)`）。
- 新增字段先看**同一结构**的既有口径，并在前端 TS 类型与本指南同步。

### 6.6 后台任务两处注册表

任何「周期性执行 / 写状态出口」的新后台任务，必须同时登记到 `crates/buddy-switch-server/src/main.rs` 与 `src-tauri/src/lib.rs` 的 `BackgroundTask` 表（唯一事实来源，见 GATEWAY 指南 §4.2 ⑧ / §4.3 第 10 步）。

### 6.7 门禁清单（`package.json` scripts）

| 命令 | 脚本 | 管什么 |
|---|---|---|
| `npm run check:api` | `scripts/check-api-contract.cjs` && `npm run check:exports` | invoke / 前端 call（含 httpCall/invoke 扫描）/ server 路由 / ROUTES 四面一致；DEMO_READ_COMMANDS + DEMO_ONLY_BYPASS_COMMANDS ↔ screenshot-demo case；ALIASES 链；SCOPE_PARAMETERIZED（按 handler 精确读 scope）；多参命令 camelCase↔snake 键名校验；写路径/scope fail-open 扫描（2026-12-21 六轮基线 routes=393/call=385/server=365/invoke=402/demoRead=151/demoBypass=1/demoCase=152/单Value参数=37/参数化=40/别名=20/桌面专属豁免=9）；后半段跑 `check:exports` |
| 手动运行（不接默认链） | `node scripts/check-api-contract.selftest.cjs` | check:api 变异自测（5 组基线/变异断言）；未挂进 package.json scripts，需手动跑 |
| `npm run check:docker` | `scripts/check-docker.cjs` | Docker 打包一致性 |
| `npm run check:store-selectors` | `scripts/check-store-selectors.cjs` | zustand 选择器规范 |
| `npm run check:hooks` | `scripts/check-hooks-order.cjs` | React hooks 调用顺序 |
| `npm run check:scope` | `check-scope-registry.cjs` + `check-key-usage.mjs` + `check-cache-hit.mjs` + `check-credit-packs.mjs` + `check-gateway-url.mjs` | 作用域注册表、Key 用量、缓存命中、积分包、网关 URL |
| `npm run check:primary` | `scripts/check-primary-buttons.cjs` && `scripts/check-drawer-registry.cjs` | 主按钮冲突/重复校验（0 ERROR / 0 WARN；6 组跨容器/互斥分支显式豁免表，仅滤 WARN 不碰 ERROR 红线）；抽屉登记校验（`V4Drawers.tsx` `switch(drawer.type)` 为事实注册表，全局 `drawer.type` 字面量必须 ⊆ case；**注册 case 必须有静态全局打开点，orphan 为 ERROR→exit 1**，补扫 `.ts`；2026-12-20 五轮 **21 注册 = 21 打开 / orphan=0**，`profile` case 因唯一打开点改道后成 orphan 已删除） |
| `npm run check:exports` | `vitest run src/lib/__tests__/export-contract.test.ts` | 运行时 barrel 导出面 + 静态契约扫描锚点守护（37 例）；独立可跑，已串入 `check:api` |
| `npm run analyze:unused` | `scripts/analyze-unused-commands.cjs` | 只读分析「注册命令 vs 前端 call」差集并分类：真死命令 / 桌面豁免 / ALIASES 旧名 / 前端其它层 / 动态形态（豁免集运行时从 check-api-contract 解析，防漂移） |
| `npm run check:npm-platforms` | `scripts/check-npm-platforms.cjs` | npm 平台包与 CI 矩阵 |
| `npm run check:agent-sources` | `scripts/check-agent-sources.cjs` | Agent 来源登记 |
| `npm run check:pages-base` | `scripts/check-pages-base.cjs` | v4 页面基线 |
| `npm run check:proto` | `scripts/check-prototype-behaviors.cjs` | 冻结原型行为对照 |
| `npm run check:platforms` / `check:manifests` | `scripts/check-platforms.cjs` | 平台清单/manifest；**schema 违规为 error**（含 `--selftest` 正反夹具） |
| `npm run check:clippy-budget` | `scripts/check-clippy-budget.cjs` | clippy 告警预算 |
| `npm run test:unit` | `vitest run` | 前端单测（2026-12-21 六轮终验：135 文件 / 1251 通过 + 2 skipped） |
| `npm run build` | 串联上述门禁 + `test:unit` + `vite build` | 完整构建；`build:demo` 链 = tsc → `check:api`（contract + exports）→ `check-pages-base` → `check:primary`（含抽屉）→ `vite build --outDir dist-demo` |

Rust 侧（2026-12-20 三轮起本机可真实编译/测试）：把便携 Strawberry Perl `D:\tools\strawberry-perl-5.40.5.1-64bit-portable\perl\bin`（及 `c\bin`）加入 `PATH`、`OPENSSL_SRC_PERL` 指向其 `perl.exe`，OpenSSL 会从源码编译并缓存进 `target`；之后 `cargo test -p buddy-switch-core --lib`（六轮 2535 passed / 10 ignored）、`-p buddy-switch-gateway --lib`（1210 passed / 2 ignored）、`cargo test -p buddy-switch-server`（109 passed）、`cargo test -p buddy-switch-rust --lib`（65 passed）与对应 `cargo check`（0 rustc warning；仅剩 openssl 静态库 LNK4099 链接器环境噪声）均可真实运行；建议串行执行避免 cargo 锁争用。

---

## 7. 当前已知诚实空态 / 待拍板清单

新增功能前先核对本表，避免把「后端没有」误判为「前端漏接」，或反之。

| 主题 | 现状 | 原因 / 成本 | 落点（若补） |
|---|---|---|---|
| Provider 级独立端口 `dedicated_port` | **已补真（2026-12-20 四轮收口）**：core `providers.dedicatedPort`（1024–65535/null + 冲突校验）、gateway `dedicated.rs` 已知端口助手、双宿主 `DedicatedPortManager`（127.0.0.1、裸模型名、统一 Key 鉴权、热同步、`dedicatedStatus` 投影、`dedicated_port_status/restart` 命令与 `POST /api/unified-gateway/providers/dedicated/restart`）；转发前配额/预算闸门（`KeyActor::check_quota_and_count` + `BudgetStore::check_scoped("unified")`，超限 429 `key.budget_exceeded`）；非流式 JSON 与 **SSE 流末 usage** 均按 upstream `usage` 入账（两宿主 `futures-util` `stream::unfold` 边透传边累积尾部，复用 `buddy_switch_gateway::unified::usage_breakdown_from_sse_tail` → `SseUsageBreakdown`，`total>0` 才记账）；server 与 **tauri 双宿主各 4 个真实 HTTP 转发集成测**（本机临时端口 mock 上游；429 `key.budget_exceeded` / OpenAI / Responses / SSE 字节原样透传；tauri `DedicatedState.shared` DI）；**第五轮**：计费读取 `v4_policies.pricing.modelOverrides` 覆盖价（`SharedPrices::cost_usd` 热更新，v4 > price_table > catalog > 0），server 3 测 + tauri 1 测断言按覆盖价入账；供应商页表单/卡片/统计砖/重启按钮 | 未收录且未配置覆盖价的模型 USD 记 0 且 `usd>0` 守卫不落账（不臆造价格）；仅回环 | `crates/buddy-switch-core/src/modules/providers.rs`；`crates/buddy-switch-gateway/src/dedicated.rs`、`unified/routes.rs`（`usage_breakdown_from_sse_tail`）；`src-tauri/src/dedicated_port.rs`（11 测）；`crates/buddy-switch-server/src/dedicated_port.rs`（15 测）；`src/v4/features/providers/` |
| 供应商上次测试时间 | **已补真（2026-12-20）**：`lastTestedAt`（RFC3339 字符串/null）+ `lastTestStatus`（`ok`/`failed`）随 `gateway_providers_list` 返回；前端 `providers-logic.formatProviderTestedAt` 与供应商页已消费，demo 夹具给 ISO | 后端 core 落库（A4）+ 前端消费（A2 补真 11）+ demo 夹具（A3-17） | `crates/buddy-switch-core/src/modules/providers.rs`；`src/v4/features/providers/` |
| 会话 `sizeBytes` | **已补真（2026-12-20）**：会话列表视图每条带 `sizeBytes`（u64，读不到为 0），DB 视图与降级扫描两条路径均加；`src/lib/api/agent-sessions.ts` 类型已声明；Agent 会话详情面板展示大小 chip（`data-role=agent-session-size`，`formatBytes`），demo 夹具 5 条均带 `sizeBytes` | 后端 core 补字段（A4），`commands.rs list_sessions` 透传；前端类型（A3 补丁）+ 详情面板消费（主 agent） | `crates/buddy-switch-core/src/modules/session.rs`；`src/lib/api/agent-sessions.ts`；`src/v4/features/agent-sessions/` |
| 会话 `model` 字段 | **已补真（2026-12-20 四轮收口）**：`AgentSessionMeta.model: string\|null`；**claude** 取 `api-request.params.model`（跳过 `<synthetic>`）、**codex** 取 `turn_context.payload.model`、**gemini/antigravity** provider `agent_sessions_gemini.rs`（MODEL 步顶层 `model`，`transcript(.full).jsonl` 去重、过滤编号步骤文件、tool_call/tokens 归一，4 夹具测）；列表+详情返回；**第五轮**：**opencode** 实测有稳定字段（`~/.local/share/opencode/opencode.db` SQLite `session_v2.model` JSON `{id,providerID}`，11 行/5 行非空）→ 注册只读 SQLite 扫描器 `agent_sessions_opencode.rs`（`scan_sqlite`/`parse_sqlite_messages`/`delete_handler` 安全拒绝；`ProviderSpec` sqlite 钩子；`providers()` 顺序 claude、codex、gemini、opencode）；共享 `extract_session_model()`；会话列表/详情展示 `data-role=agent-session-model` chip 与 `data-role=agent-session-provider` 专属 chip（`agentSessionProviderLabel`：gemini→「Gemini CLI」、antigravity→「Antigravity」、opencode→「OpenCode」、codebuddy→「CodeBuddy」，claude/codex 外观不变）；覆盖矩阵见 `.tmp-review/fix3-B1.md` §3 与 `fix5-B1.md` §7 | codebuddy（唯一 projects jsonl 0 字节）、trae（主库非明文 sqlite / inbox 仅事件信封 / `session_selected_model` 仅偏好 KV）、cursor/qoder（未安装）**不注册**：注册表精确等于 `[claude,codex,gemini,opencode]` 由测试锁定 + null 守卫；**第六轮**：再采样——codebuddy 大 `local_storage/*.info` base64-gzip 解压为产品配置/模型目录快照（`$.models[22]`/`completion.jumpToHere.model` 补全偏好，无会话↔model 配对）；trae 三处 `ChatSessionStore.index` 均空、`ai-agent/database.db` 非 SQLite 魔数（加密）、vscdb 仅全局偏好；cursor/qoder 标准路径不存在 → 仍不注册（不臆造扫描器/夹具），新增 `fix6_unverified_clients_have_no_provider_null_guard` 显式 null 守卫；opencode 仅 text/reasoning 块；后端若给 `providers[].label` 仍最高优先 | `crates/buddy-switch-core/src/modules/session/`、`agent_sessions*.rs`、`agent_sessions_opencode.rs`；`src/lib/api/agent-sessions.ts`；`src/v4/features/{agent-sessions/,shared/agent-registry.ts}` |
| 额度预测 forecast | **已补真（2026-12-20 四轮账期口径）**：`usage_stats::forecast`（已用 ÷ 已过天数 × 账期总天数）→ `get_quota_forecast` + `POST /api/usage-stats/forecast` + api/demo/`DEMO_READ`；**账期锚点** `v4_policies.forecast.billingCycleStartDay`（1–28，缺省 1=自然月，非法回落 1）；输出追加 `billingCycleStartDay/cycleStart/cycleEnd/cycleTotalDays`，窗口为本地时区 startDay 00:00 ～ 下月 (startDay-1) 含；payload 显式 `billingCycleStartDay` 优先于策略；startDay=1 时旧字段逐字节一致；前端 `QuotaKpiStrip` 账期条 `data-role="quota-forecast-cycle"` + 1–28 select（经 `useV4Policies` 段级合并保存、失败内联 alert、成功后显式值重拉），无 cycle 结构旧后端不渲染；无数据回退「—」。**第五轮**：可跟随订阅——`v4_policies.forecast.followSubscriptionId`（缺省 null）+ `subscriptions.items[].billingCycle`（`monthly\|yearly`）+ `renewDay` 1..=31；`usage_stats_forecast.rs` `CycleAnchorSpec`/`forecast_from_records_with_anchor`/`resolve_anchor_spec`/`subscription_anchor_spec`：优先级 payload 显式日 > 命中订阅（enabled!=false 且有 renewDay）> `billingCycleStartDay` > 1；monthly 下月 clamp、yearly 用 `startDate` 月 + renewDay 日周年锚点（缺 startDate 退 monthly）；输出追加 `anchorSource: "billingCycleStartDay"\|"subscription"` 与 `subscriptionId?`（仅订阅命中），订阅被删/禁用/非法回落；前端锚点来源 chip `data-role="quota-forecast-anchor-source"` + 跟随订阅下拉 `data-role="quota-forecast-follow-select"`（选跟随保存后无参重拉，切回显式重拉） | yearly 锚点月份取自用户填写的 `startDate`（不接支付/银行账单抓取）；零记录按零值返回并注明；无数据回退「—」；**第六轮**：`subscriptions.items[]` 加可选 `anchorDate`（首次扣费日 YYYY-MM-DD，合法且 `<=today` 才走序列）与 `cycleDays`（1..=366，custom 用）、`billingCycle` 扩 `quarterly/custom`；`CycleAnchorSpec` 加 `anchor_date/period_months/custom_days`，anchor 序列按月步进同日 clamp（monthly 1 / quarterly 3 / yearly 12 月）或天步进；无 anchorDate 走旧规则（quarterly 退化 monthly 用 renewDay、custom 回落策略日）；未来 anchorDate 视为无效回落；UI 表单 `sub-anchor-date`/`sub-cycle-days` + 表格独立周期列；边界仍为「用户维护扣费日、不抓支付账单」 | `crates/buddy-switch-core/src/modules/{v4_policies.rs,usage_stats_forecast.rs}`；`src/lib/api/{usage-stats,policies}.ts`；`src/v4/features/usage/{quota-kpi.ts,QuotaKpiStrip.tsx}` |
| 质量账本 | **已补真（2026-12-20 三轮双源）**：`usage_stats::quality_ledger`（模型×账号 成功率/失败/延迟/token/估算成本/topError）→ `get_quality_ledger` + `POST /api/usage-stats/quality-ledger`；**双数据源**：`usage_records` + `gateway_logs`（只读 `gateway_usage/*.jsonl` 持久每日流水，避免与环形 `gateway_logs.json` 重复计数），结果追加 `sources/sourceCounts`；额度页「质量账本」tab 真实表格 + 来源/混合 chip + 诚实空态 | gateway 源无 latency/error/USD，credit 不当美元；两源相加不去重（口径见 `sources`） | `crates/buddy-switch-core/src/modules/usage_stats*/quality*`；`src/lib/api/usage-stats.ts`；`src/v4/features/usage/quality-ledger.ts`、`QualityLedgerPanel.tsx` |
| 订阅台账 | **已补真（2026-12-20 三轮多币种 + 五轮在线汇率/账期）**：v4_policies `subscriptions.items[]`（第五轮可选 `billingCycle: monthly\|yearly`，表单 `data-role="sub-billing-cycle"` 下拉）+ `finance{baseCurrency,fxRates,fetchedAt}`（默认 `CNY` / `{}` / `null`；本位币 3 字母、汇率 >0 键 3 字母否则剔除；`fetchedAt` 非空串否则 null）；额度页「订阅台账」tab CRUD/校验/月合计（按 `finance.fxRates` 折算）/ROI；缺汇率显式 warn chip；汇率/基准币编辑卡写回 `policies.finance`；**第五轮在线刷新**：`refresh_fx_rates`（tauri + `POST /api/v4/finance/fx-rates/refresh` + ROUTES/DEMO_READ/demo case）→ reqwest GET `https://open.er-api.com/v6/latest/<base>`（10s 超时；`BUDDY_SWITCH_FX_API_BASE` 仅测试注入）→ core `v4_policies::parse_fx_refresh_response`（校验 result/rates、丢弃 base/非正、反转 `1/rate` 取 6 位）→ 写 `fxRates` + `fetchedAt`（UTC RFC3339 秒 `Z`）→ `save_v4_policies`；任何失败不写策略保留旧值；UI `data-act="fx-refresh-online"`（loading/失败 alert 保留手工输入/成功 reload + `data-role="fx-fetched-at"`；demo `demoFixture:true` 固定 fixture 标注「演示固定 fixture」） | 在线汇率依赖第三方免费公开接口（需联网、无 SLA/可能限流；失败保留手工汇率）；ROI 按 `finance.fxRates` 折算口径（缺汇率显示「—」）；仅本地台账，不接支付/自动续费/账单抓取；**第六轮**：`refresh_fx_rates` 多源回退（`FX_SOURCE_SPECS`：`open.er-api.com` 主 + `api.frankfurter.app` 备；每源最多 3 次尝试仅 429/5xx/超时重试、400/坏 JSON 不重试直切；全失败 502/`fx.*` 不写策略）+ `finance.fxFetchedAt`/`fxSource`；UI `fx-fetched-at` 显示来源；`SubscriptionsPanel` 表单增 `sub-anchor-date`/`sub-cycle-days` 与表格周期列（季/年/每 N 天+锚点简注），草稿空值不新增键保旧数据兼容 | `crates/buddy-switch-core/src/modules/v4_policies.rs`；`crates/buddy-switch-server/src/api/policy.rs`；`src-tauri/src/commands/policy.rs`；`src/lib/api/policies.ts`；`src/v4/features/usage/subscriptions.ts`、`SubscriptionsPanel.tsx` |
| 自定义模型价格覆盖 | **已补真（2026-12-20 五轮）**：`v4_policies.pricing.modelOverrides`（`{"<model>":{inputPer1M,outputPer1M,cachedPer1M}}`，USD/1M tokens；非法条目剔除、cachedPer1M 缺省=inputPer1M）；core `usage_stats_pricing::effective_pricing_entries`（v4 > `usage_stats/pricing.json` > 内置）供扫描估算与 `pricing()` 输出；gateway `SharedPrices::cost_usd` 热读 v4 覆盖（(path,mtime,len) 缓存；v4 > `price_table.json` > `price_catalog.json` > 0），主网关与 dedicated_port 共用；额度页「订阅台账」tab `ModelPriceOverridesCard` 增删改写回 policies；demo 默认空表 | 仅三档单价（无分级/长上下文阶梯）；未配置且不在内置表仍记 0 不臆造；无厂商价目抓取；**第六轮**：`modelOverrides` 增可选 `cacheWritePer1M`（仅显式提供才写出，缺省 0 保持旧行为）与 `tiers[]`（`aboveInputTokens` >0、阈值升序/同阈值后者胜、cached 缺省=档 input）；计价按请求 input **严格大于阈值**整单取最高命中档，core `cost_breakdown_with_v4_overrides` 按 `cache_creation_tokens` 计 cacheWrite 并接入 `usage_stats_scan`；gateway `SharedPrices` 解析 tiers 选档（四参 `cost_usd` 无 cache_creation 源故 cacheWrite 仅解析不计费）；UI `ModelPriceOverridesCard` 增 `pricing-override-cache-write` + 阶梯区（`pricing-tiers`/`pricing-tier-*`/`pricing-tier-add|remove`）；阶梯为阈值整单制（非分段累进） | `crates/buddy-switch-core/src/modules/{v4_policies.rs,usage_stats_pricing.rs,usage_stats.rs,usage_stats_scan.rs}`；`crates/buddy-switch-gateway/src/state.rs`；`src/v4/features/usage/ModelPriceOverridesCard.tsx` |
| 个人覆写层 `profile.local.json` | **已补真（2026-12-20 五轮）**：core `local_profile.rs` 落 `<store_dir>/profile.local.json`（遵循 `.buddy/profile.local.json` 约定、控制面落 store_dir）；`get_local_profile`/`save_local_profile` 双宿主命令 + server `GET/POST /api/config/local-profile`（POST 兼容 `{payload:{content,force}}` 与平铺 body）+ ROUTES/DEMO_READ/demo case；原子写、256KiB 上限、损坏文件未 `force` 拒绝覆盖；`ProfileLocalDrawer` 走 API（loading/损坏横幅/强制覆盖按钮），demo 走内存态 | 控制面副本不写项目目录 `.buddy/profile.local.json`（项目文件由客户端 wiring 管理）；损坏文件需用户显式 force 才覆写 | `crates/buddy-switch-core/src/modules/local_profile.rs`；`crates/buddy-switch-server/src/api/policy.rs`；`src-tauri/src/commands/policy.rs`；`src/v4/V4ExtraDrawers.tsx`；**第六轮（项目级 `.buddy/profile.local.json`）**：core `get_project_local_profile(project_id)` / `save_project_local_profile(payload)`（+ `_with(policies, …)`）——从 `config.projects[]` 取 `path` 必须绝对且 canonicalize 为存在目录（否则 `project_not_found:`），目标 `<root>/.buddy/profile.local.json`，读取符号链接须解析后仍在根内、写入拒符号链接（`path_outside_project:`），损坏未 `force` 拒（`corrupt_existing:`）、`invalid_json:`、256KiB、原子写，返回 `{projectId,projectRoot,path,exists,valid,content}`；双宿主命令 `get_project_local_profile(project_id: String)` / `save_project_local_profile(payload: Value)` + server `GET/POST /api/config/projects/local-profile`（Query `projectId`；POST 解包 `payload` 或平铺；404/409/400）+ ROUTES/DEMO_READ/2 screenshot case；`ProjectLocalProfilePanel`（挂 `config-overlay-editor` 下：`project-local-profile-panel/path/status/corrupt`、`data-act="project-local-profile-load|save|force-save"`，切项目清空重载、非法 JSON 不调 API、损坏 force）；控制面副本与全局层保留；项目文件可被 Git 跟踪由用户决定 |
| 独立账本用量明细 | **已补真（2026-12-20 三轮全量）**：`usage_stats_logs` 追加 `offset/limit/hasMore`（默认行为不变）；明细表真实分页 + 当前页 CSV + **全量导出 CSV**（`usage-csv.ts` `fetchAllUsageLogs` 200/页翻页，上限 5000 行/50 页，进度回调与禁用态，失败保留已拉行；BOM + RFC4180） | 超出上限只导前 5000 行并提示 | `crates/buddy-switch-core/src/modules/usage_stats*`；`src/v4/features/usage/usage-csv.ts`、`UsageLogTable.tsx` |
| Agent 接线漂移 diff | **已补真（2026-12-20）**：后端 `agent_wiring_status.targets[].driftEntries`（条目 `{key,current,desired,state}`）；前端 Agent 绑定页折叠明细已消费（A2 补真 12） | 后端早有、前端本轮接入 | `src/v4/features/agent-binding/`；`crates/buddy-switch-core/src/modules/agent_wiring.rs` |
| v4 策略 ↔ 网关数据面配置 diff | **已补真（2026-12-20 二轮）**：`features/policies/policy-diff.ts` 纯函数（policy_only/gateway_only/mismatch，基于 `get_v4_policies` + `get_unified_gateway_config/models`）+ 网关概览 `PolicyGatewayDiffCard`（无差异显「一致」） | 仅比对可复算字段（命名空间/模型引用/默认命名空间）；enabled/port 策略侧无字段不臆造 | `src/v4/features/policies/policy-diff.ts`；`src/v4/features/gateway/PolicyGatewayDiffCard.tsx` |
| 功能插件数据面执行 | 控制面记录（routing-rule-engine、middleware-privacy-mask 等）；前端已改「仅控制面」状态（A2-06），网关中间件数据面执行仍待接入 | 后端数据面接入前保持「控制面已记录」口径，不得显示「已生效」 | gateway 中间件 + 策略下发 |
| Prompts / 预设 / E2EE / 远程只读 / 风险标签 / 通用重置 | **已补真（2026-12-20 三轮收口）**：v4_policies 追加 `prompts/presets/sync/remoteReadonly/riskTags` 五段默认值；ConfigProfilePanels 提示词/预设 CRUD、RealTrustPage 三项策略表单与 `data-act=reset-v4-policies` 通用重置走 `useV4Policies` 段级合并保存；**E2EE**：`features/policies/e2ee.ts`（WebCrypto AES-GCM 256 + PBKDF2-SHA256，口令不落盘）用于 v4_policies 离线导出/导入（`PolicyClientCryptoCard` 挂 `RealTrustPage`），后端加密备份 `EncryptedBackupCard` 已走 `export_encrypted_backup`（PBKDF2+AES-GCM）；**远程只读 = 仅约束远程 HTTP 写访问**：server `remote_readonly::guard` 中间件对非回环非只读请求返回 403 + code `policy.remote_readonly` 并记审计（回环放行、`X-Buddy-Remote-Admin`（admin token / pairingCode）逃生、精确只读 POST 白名单放行）；本机回环 HTTP 与 Tauri 桌面写操作照常成功；gateway `remote_readonly.rs` 提供 `AccessContext{Local,Remote}` + `guard_with(policies, ctx)` 纵深防御（store 写方法默认 `Local` 放行） | 不做跨设备网络同步；E2EE 仅覆盖策略导出/导入与后端加密备份，不接管账号库静态加密；Tauri 桌面通道不加远程只读守卫（本机）；配对码本地随机 | `crates/buddy-switch-core/src/modules/v4_policies.rs`；`crates/buddy-switch-server/src/remote_readonly.rs`（8 测）+ `api/tests.rs` 路由级两层集成测（四轮）；`crates/buddy-switch-gateway/src/remote_readonly.rs`（`guard_with` Local/Remote 锁测）；**第五轮** tauri 侧锁测「`remoteReadonly.enabled=true` 时本机写照常成功」+ 命令层注释 → 三层闭环；`src/v4/features/policies/{PromptsPresetsPanels,TrustPolicyPanels,ConfigWiringPanel,e2ee.ts,PolicyClientCryptoCard}.tsx/.ts`；`src/v4/real/RealTrustPage.tsx` |
| 技能开关 | 后端 `set_skill_enabled` 存在，v4 刻意只读 | 避免与扩展页状态漂移，属产品决策 | 扩展页统一接入后再开 |
| 加密备份范围选择器 | **已补真（2026-12-20）**：`EncryptedBackupCard` 复用 `src/lib/backup-selection` 实现 6 作用域 × 3 分区勾选（A2 补真 13） | 已完成 | `src/v4/features/policies/`（`EncryptedBackupCard` 组件） |
| Provider 76 预设 / OAuth | v1 仅内置预设与手工 baseUrl/key | `PROVIDER-AND-AGENT-BINDING.md` §13 v2 待拍板 | providers 预设扩充 + OAuth 流程 |

> 本表由 A4/A2/A3 复审与 fix 报告汇总（2026-12-20 收口；二轮「全部处理」后已按 §9 回填）；状态变化时更新本表并在 `docs/history/review-2026-12-20.md` 留痕。重构波拆分后只维护目录级稳定路径。


### 7.1 二轮补真项落点（2026-12-20）

- **独立端口运行时**：`src-tauri/src/dedicated_port.rs` 与 `crates/buddy-switch-server/src/dedicated_port.rs` 双宿主同构；新增 Tauri 命令 `dedicated_port_status`（桌面专属，`ROUTE_EXEMPT_COMMANDS` 第 9 项）/`dedicated_port_restart`（`POST /api/unified-gateway/providers/dedicated/restart`）。
- **只读统计命令**：`get_quota_forecast`（`POST /api/usage-stats/forecast`）、`get_quality_ledger`（`POST /api/usage-stats/quality-ledger`），均进 `DEMO_READ_COMMANDS` 且有 demo case。
- **错误信封**：server 响应保留 `error` 键并追加 `code`；Tauri 错误串为 `[code] message`；前端 `httpCall` 挂 `Error.code`、`asError` 渲染前缀。新命令错误请用 `error_envelope` helper 带稳定码。
- **后端目录化**：`crates/buddy-switch-core/src/modules/{session,linked_workbuddy}/`（mod + 子文件，`pub use` 重导出）、`src-tauri/src/commands/`（13 文件）、`crates/buddy-switch-server/src/api/`（13 文件）；门禁脚本已支持「单文件缺失→同名目录聚合」。
- **前端巨型文件**：`src/lib/api/client/`、`src/lib/demo/`（shared + 域 barrel）、`scripts/scope-checks/`；新增 demo case 写 `src/lib/demo/` 域模块或入口 switch（`extractDemoCaseCommands` 扫入口 + `src/lib/demo/**`）。
- **单测/编译**：三轮起本机可真实编译/测试（见 §6.7 末段 Rust 说明与 review §10.1）。

### 7.2 三轮收口项落点（2026-12-20）

- **错误码信封批量迁移**：server `json_err` 自动委托 `json_err_code`（按 HTTP 状态派生 code，保留原 error 文本）；Tauri `commands/**` 58 处裸 `Err` → `legacy_err("<域>.command_error", …)`；精确码表见两份 `error_envelope.rs` 头注释；前端 `httpCall` 挂 `Error.code`。
- **远程只读**：`crates/buddy-switch-server/src/remote_readonly.rs`（HTTP 边界中间件，挂在 api_guard 之后）+ `crates/buddy-switch-gateway/src/remote_readonly.rs`（`AccessContext{Local,Remote}` 纯判定，`apikey.rs` 写方法以 `Local` 调用）；**只约束远程 HTTP 写，本机回环与桌面端不受影响**。
- **多币种 / 质量双源 / 全量 CSV / E2EE 客户端加密**：`v4_policies.finance`、`usage_stats::quality_ledger` 的 `sources/sourceCounts`、`usage-csv.ts` `fetchAllUsageLogs`、`features/policies/e2ee.ts`。
- **demo Config 统一真实面板**：`pages/ConfigPage.tsx` → `RealConfigPage`；demo 新增 `get_mcp_servers`、`agent_wiring_status/plan/test` 四个 mock（`DEMO_READ_COMMANDS`，builder 在 `src/lib/demo/` 域模块）；写命令 apply/restore/apply_mcp_sync 三轮在 demo 禁用 → **四轮已改为内存 mock 并解除 UI 禁用（见 §7.3）**。
- **新门禁**：`check-drawer-registry.cjs`（挂 `check:primary`）、`check-primary-buttons.cjs` 6 组 WARN 显式豁免 → 0 WARN、`check-exports`（`export-contract.test.ts` 串入 `check:api`）、`analyze-unused-commands.cjs`（`npm run analyze:unused`）、`check-platforms.cjs` schema 违规 error、`check:scope` 整链清零、`check-credit-packs` 改用共享常量 `TRAE_EXPIRING_SOON_MS`。
- **会话 model**：新增 gemini provider（`agent_sessions_gemini.rs`）；**锁**：`BUDDY_SWITCH_LOCK_STALE_SECS`（默认 30s）+ `refresh` 心跳。
- 逐项证据与残余边界见 `docs/history/review-2026-12-20.md` §10。

### 7.3 四轮收口项落点（2026-12-20）

- **错误码域级迁移**：server `json_err_in("<域>", err, status)` + `error_envelope::domain_code_for_status`（574 处存量迁移、7 处精确码保留；脚本 `.tmp-review/migrate-server-domain-codes.cjs` 幂等）；tauri `Err(error)` 41 处透传按「不二次包装 `[code]`」口径写入头注释。
- **dedicated_port 补齐**：SSE 流末 usage 入账复用 `buddy_switch_gateway::unified::usage_breakdown_from_sse_tail`（`SseUsageBreakdown{prompt,completion,cached,total}`，无 usage/全 0 → `None`）+ 两宿主 `futures-util` `stream::unfold` 边透传边尾部累积；server 真实 HTTP 转发集成测 4 个（mock 上游 axum 临时端口；`DedicatedState.shared` DI）；未收录模型 `cost_usd=0` + `usd>0` 守卫不落账；两宿主 `Cargo.toml` 增 `futures-util`（server tokio 增 `io-util`）。
- **远程只读纵深防御**：server `api/tests.rs` 新增真实 `api::router()` 两层路由级集成测（非回环写 403 `policy.remote_readonly` + 审计落盘 / 回环放行 / admin 逃生 / 只读白名单放行 / disabled 放行）；gateway store 层结论：`remote_readonly::guard_with(policies, AccessContext)` 仅嵌入方纵深防御 seam，`apikey.rs` 6 写方法均 `Local`，不用 `thread_local!`。
- **demo 写命令真实 mock**：`src/lib/demo/config-store.ts`（模块级内存态）承载 `apply_mcp_sync` / `agent_wiring_apply` / `agent_wiring_restore` 并登记 `DEMO_READ_COMMANDS`（契约 **demoRead=146 / demoCase=147**）；`ConfigWiringPanel` / `ConfigProfilePanels` 移除 demo 拦截与禁用，demo 下真实走 mock + 回读/重试；仅内存态（刷新即复原）已在 UI 文案如实说明。（v17.2 修订：`apply_mcp_sync` 已按裁决移出 `DEMO_READ_COMMANDS`，改登记 `DEMO_SIMULATED_WRITE_COMMANDS` 模拟写通道；`agent_wiring_apply/restore` 仍为只读集合内的历史模拟写例外，待后续裁决。）
- **`src/lib/demo/shared.ts` kernel 化拆分**：`_kernel.ts`（跨域账号/积分包可变态 + helper，无反向 import）→ `credit-store.ts` → `gateway-store.ts`，叠加 10 个域 store，`shared.ts` **4366 → 1105 行（≤1500）**；导出名经 shared re-export 保留、无循环；残余主体为 Trae 域（约 1000 行），可再切 `trae-store.ts`。
- **会话 provider 专属 chip**：`shared/agent-registry.ts` `agentSessionProviderLabel`（gemini→「Gemini CLI」、antigravity→「Antigravity」）+ `format.ts` / `filter.ts` 统一链路 + `data-role="agent-session-provider"` 锚点；其余客户端「已证不可得」（见 `.tmp-review/fix3-B1.md` §3 矩阵）。
- **forecast 账期口径**：`v4_policies.forecast.billingCycleStartDay`（1–28，缺省 1）+ `usage_stats_forecast.rs` 窗口纯函数 + 追加字段 + 前端 `QuotaKpiStrip` 账期条/select。
- **抽屉 orphan 清零**：`help`（V4App 顶栏「帮助」）、`profile-local`（RealSettingsPage「查看个人覆写层」，DemoBadge 改 demo-only）接线；`diff` 删除（假数据死代码，能力由 `ConfigWiringPanel` 与 `PolicyGatewayDiffCard` 取代）；`check-drawer-registry.cjs` orphan 升 ERROR→exit 1、补扫 `.ts`，实测 **22 注册 = 22 静态打开 / orphan=0**。
- **`lock.rs` 生产有界重试**：`is_transient_lock_io_error`（Windows os error 5/32），连续 episode ~200ms 退避（10ms 步进，进展即重置，不吞其它错误、不改 stale 抢占语义），删除 `acquire_for_test` hack；`lock::` 连跑 5 轮全绿（`.tmp-review/final4-lock-5loop.txt`）。
- 逐项证据与残余边界见 `docs/history/review-2026-12-20.md` §11。

### 7.4 五轮收口项落点（2026-12-20）

- **自定义模型价格覆盖**：`v4_policies.pricing.modelOverrides`（归一化：键 trim 非空、数值有限 ≥0、cached 缺省=input、非法剔除）→ core `usage_stats_pricing::effective_pricing_entries`（v4 > pricing.json > 内置）+ gateway `SharedPrices` `v4_cost_usd`/`refresh_v4_if_changed`（(path,mtime,len) 热更新；精确→trim 小写；v4 > price_table > catalog > 0）→ 主网关与 dedicated_port 共用计费；UI `ModelPriceOverridesCard`（`data-role="pricing-overrides-card"`，额度页「订阅台账」tab 底）；未配置模型仍 0 不臆造。
- **tauri 真实 HTTP 集成测 + 覆盖价计费测**：`src-tauri/src/dedicated_port.rs` `DedicatedState.shared` DI + 本机临时端口 mock 上游 4 测（429 `key.budget_exceeded` / OpenAI / Responses / SSE 流末入账）+ 覆盖价断言；server 新增覆盖价计费 3 测（1M×2.5=2.5 USD、SSE 同价、未知模型 0 不记账）。
- **远程只读三层闭环**：server 路由级两层集成测（四轮）+ gateway `guard_with(Local/Remote)` 锁测 + tauri 本地写放行测/注释（第五轮）。
- **tauri `ensure_coded`**：`error_envelope::ensure_coded(domain,msg)` 不双前缀（已带 `[code]` 原样，否则 `<域>.command_error`）；41 处分类 11 迁移（codebuddy×3/gateway/misc/policy/trae×3/qoder_web/external_login_webview）/30 非返回点；`accounts.rs` 冻结/存储错误走 core `文本␟码␟params` 线格式保留；7 处 webview 字面量在范围外。
- **opencode 会话扫描器**：`agent_sessions_opencode.rs` 只读 SQLite（`opencode.db` `session_v2.model` JSON `{id,providerID}`）+ `ProviderSpec` sqlite 钩子；`providers()` = claude、codex、gemini、opencode；codebuddy/trae/cursor/qoder 不注册（采样证据 + 注册表精确集合/null 守卫）；前端 label 增 opencode→OpenCode、codebuddy→CodeBuddy。
- **forecast 订阅锚点**：`subscriptions.items[].billingCycle`（monthly|yearly）+ `forecast.followSubscriptionId`；`CycleAnchorSpec`/`forecast_from_records_with_anchor`/`resolve_anchor_spec`/`subscription_anchor_spec`；输出 `anchorSource`+`subscriptionId?`；yearly 用 `startDate` 月+renewDay 日、renewDay≥29 当月 clamp；UI 锚点来源 chip + 跟随订阅下拉（`quota-forecast-anchor-source`/`quota-forecast-follow-select`）。
- **在线汇率 `refresh_fx_rates`**：core `v4_policies::parse_fx_refresh_response`；tauri 命令 + server `POST /api/v4/finance/fx-rates/refresh`；reqwest GET `https://open.er-api.com/v6/latest/<base>`（10s；`BUDDY_SWITCH_FX_API_BASE` 测试注入）→ 反转 `1/rate` 取 6 位 → `finance.fxRates` + `fetchedAt`（UTC RFC3339 秒 `Z`）→ `save_v4_policies`；失败不覆盖旧值（双宿主 mock 测成功/500/坏 JSON/超时）；UI `fx-refresh-online` + `fx-fetched-at`；demo 固定 fixture `demoFixture:true`。
- **open-diff 行为对齐 + `profile.local.json` 落盘**：`OverviewPage` 保留 `data-act="open-diff"`（+ `data-role="overview-open-diff"`），设 `v4Tabs.config="gen:wiring"` + `configHighlight` 并 `navigate("/v4/config")`，`RealConfigPage` 滚动/高亮 `ConfigWiringPanel`；`profile` 抽屉成 orphan 已删除（抽屉 21=21/orphan 0）；core `local_profile.rs` + `get_local_profile`/`save_local_profile` 双宿主 + `GET/POST /api/config/local-profile`（POST 解包 `payload`）+ `ProfileLocalDrawer` 走 API（损坏横幅/强制覆盖）。
- **`lock.rs` 可配退避**：`BUDDY_SWITCH_LOCK_RETRY_MS`（`parse_retry_ms`：整数 0..=10000，0=不重试，非法回落 200）+ `acquire_with_stale_and_retry`；重压测 `heavy_stress_16_threads_x_30_x_10_rounds` 连跑 10/10 ok（4800 次临界区；`.tmp-review/test5-lock-stress.log`）。
- **`shared.ts` 终极瘦身**：1105 → **53 行**（≤300）；新 `src/lib/demo/trae-store.ts` 1060 行/29 导出，qoder 内嵌 stub 回补 `shared.ts:43`；全部导出名与 `./demo/trae`、`./demo/qoder` barrel 不变；`src/lib` vitest 42 文件 / 516 passed + 2 skipped。
- **五轮门禁基线**：contract `routes=391，call=383，server=364，invoke=400，demoRead=149，demoBypass=1，demoCase=150，单Value参数=36，别名=20，桌面专属豁免=9`；vitest 132 文件 / 1213 passed + 2 skipped；core 2508/10 ignored、gateway 1202/2 ignored、server 107、tauri 62；drawer 21=21/orphan 0；verify v13 88/88。逐项证据与残余边界见 `docs/history/review-2026-12-20.md` §12。

### 7.5 六轮收口项落点（2026-12-21）

- **在线汇率多源回退 + 重试 + 来源**：core `v4_policies::FX_SOURCE_SPECS`（`open.er-api.com` 主 + `api.frankfurter.app` 备）+ `parse_fx_refresh_response` 放宽（含 `result` 才校验 success、含 `base` 大小写不敏感校验）+ `finance.fxFetchedAt/fxSource`；双宿主 `refresh_fx_rates_at(sources, timeout, retry_backoff)` 每源最多 3 次尝试（仅 429/5xx/超时重试，退避 200ms*attempt；400/坏 JSON 不重试直切），全失败 502/`fx.*` 不写策略，成功写 `fxRates/fetchedAt/fxFetchedAt/fxSource`；env `BUDDY_SWITCH_FX_API_BASE`/`BUDDY_SWITCH_FX_BACKUP_BASE` 覆盖 host；UI `fx-fetched-at` 显示来源（`formatFxSourceLine`）。
- **自定义模型价格阶梯 + 缓存写价**：`v4_policies.normalize_model_overrides` 支持 `cacheWritePer1M`（显式才写）与 `tiers[]`（`aboveInputTokens` 严格阈值、升序/同阈值后者胜、cached 缺省=档 input）；core `usage_stats_pricing::cost_breakdown_with_v4_overrides` 接入 `usage_stats_scan`（4 个 parse 透传 policies；cacheWrite 按 `cache_creation_tokens`）；gateway `state.rs` `V4OverrideEntry/V4Tier` 按 input 选档（四参签名不变，cacheWrite 仅保留）；UI `ModelPriceOverridesCard` 增 `pricing-override-cache-write` + `pricing-tiers`/`pricing-tier-row`/`pricing-tier-threshold|input|output|cached|cache-write`/`pricing-tier-add|remove`。
- **会话 model 再调查**：codebuddy 大 info 解压 = 配置/模型目录快照（无会话配对）；trae `ai-agent/database.db` 加密 + 三处 `ChatSessionStore.index` 空 + vscdb 仅全局偏好；cursor/qoder 未安装 → 仍不注册；新增 `fix6_unverified_clients_have_no_provider_null_guard` 显式 null 守卫；注册表仍 `[claude,codex,gemini,opencode]`。
- **订阅账期 anchorDate / quarterly / custom**：`normalize_subscriptions` 清洗 `billingCycle`（monthly/quarterly/yearly/custom）、`anchorDate`、`cycleDays`（1..=366，旧条目不新增键）；`CycleAnchorSpec` 加 `anchor_date/period_months/custom_days` + `subscription_sequence`；anchor 序列月步进同日 clamp（1/3/12 月）或天步进；`resolve_anchor_spec(today)`；未来 anchorDate / 无 anchorDate 的 quarterly 退化 monthly / custom 无锚点回落策略日；UI 草稿/校验/表格周期列与 `sub-anchor-date`/`sub-cycle-days`。
- **lock 可注入重试 + 33 码**：`lock.rs` 新增唯一 `retry_transient`（生产 create_new 共用，注入 sleep/op/is_transient；episode 语义），Windows 瞬时码 5/32/**33**（ERROR_LOCK_VIOLATION）；5 个确定性单测 + 33 码测试；`heavy_stress_16_threads_x_30_x_10_rounds` cargo 连跑 10/10 ok（`.tmp-review/test6-lock-stress.log`）。
- **tauri 错误串收尾**：7 处 webview 字面量全迁 `ensure_coded`（auth_webview×2 / external_login_webview×4 / qoder_web×1）；trae 3 处结构化 error 对象已带码保留；`format_hook_install_failure` 聚合终态单次加码（单测锁无双前缀）；accounts 冻结/存储错误 core `文本␟码␟params` 线格式注释 + wire 解码测（core 3 测 + tauri 1 测）。
- **项目级 `.buddy/profile.local.json`**：core `get/save_project_local_profile`（+ `_with`；canonical 根内、拒符号链接、`project_not_found/path_outside_project/invalid_json/corrupt_existing`、256KiB、原子写）；tauri 两命令 + server `GET/POST /api/config/projects/local-profile`（Query `projectId` / 解包 `payload` / 404·409·400）+ ROUTES/DEMO_READ/2 case；`ProjectLocalProfilePanel`（新增 5 测）挂 `config-overlay-editor` 下；文案同步；控制面副本保留。
- **demo 多 base 汇率 fixture + 写状态持久化**：`refresh_fx_rates` demo 按 baseCurrency 出 CNY/USD/EUR/JPY 确定性表（CNY canonical 除法派生 round6 自洽、丢 base 自身键），写 `fxSource="demo.fixture"` + 固定 `2026-12-20T00:00:00Z`，响应 `demoFixture:true`；新建 `src/lib/demo/_persist.ts`（前缀 `buddy-switch.demo.v6.`，仅 demo 构建激活、真实模式 no-op、特性探测/测试注入/`resetDemoPersistence()`），持久化 6 key（v4_policies/config_store/local_profile/project_local_profile/app_prefs/risk_control_settings）；`shared.ts` 53 行。
- **六轮门禁基线**：contract `routes=393，call=385，server=365，invoke=402，demoRead=151，demoBypass=1，demoCase=152，单Value参数=37，参数化=40，别名=20，桌面专属豁免=9`；vitest 135 文件 / 1251 passed + 2 skipped；core 2535/10 ignored、gateway 1210/2 ignored、server 109、tauri 65；drawer 21=21/orphan 0；verify v13 88/88；lock 重压 10/10；build:demo exit 0；截图 `.tmp-v4-shots/review6-2026-12-21/` 8 张。逐项证据与残余边界见 `docs/history/review-2026-12-20.md` §13。

---

## 8. 提交前自检清单

- [ ] **命令面**：`src-tauri/src/commands/`（按域文件）定义 → `lib.rs` `generate_handler!` 登记 → `src/lib/api/<域>.ts` wrapper（对象字面量）→ `client.ts` `ROUTES`（+ `client/*` 子模块）→ server `api/mod.rs` 路由 + `api/<域>.rs` handler（webui 需要时）→ `npm run check:api`（contract + exports）。
- [ ] **demo**：demo 可响应命令按语义分三类登记——纯只读进 `DEMO_READ_COMMANDS`、内存态模拟写进 `DEMO_SIMULATED_WRITE_COMMANDS`、刻意旁路进 `DEMO_ONLY_BYPASS_COMMANDS`，且入口 switch 或 `src/lib/demo/**` 域模块有对应 `case`（门禁 6/6a/6b：case 必属三类之一且集合互斥）；无夹具的真实写/动作命令不进；新增全局抽屉在 `V4Drawers.tsx` `switch(drawer.type)` 登记（`check-drawer-registry` 守护）。
- [ ] **scope 命令**：commands 签名 / TS 键 / server 读取（非法值 fail-closed）/ `SCOPE_PARAMETERIZED` 四处同步。
- [ ] **前端**：`npx tsc --noEmit`；改 zustand 选择器跑 `npm run check:store-selectors`；hooks 顺序跑 `npm run check:hooks`。
- [ ] **Rust**：设好 Strawberry Perl PATH + `OPENSSL_SRC_PERL` 后：core/gateway 改动跑 `cargo test -p buddy-switch-core --lib` / `-p buddy-switch-gateway --lib`；server/tauri 改动跑 `cargo check -p buddy-switch-server` / `-p buddy-switch-rust` 与 `cargo test -p buddy-switch-server` / `-p buddy-switch-rust --lib`；跨 crate 守卫测试读的是拆分后的目录（`commands/`、`api/`），不要再硬编码已删除的单文件路径。
- [ ] **文档**：新增/改名命令同步本指南；`docs/README.md` 由主维护者登记；原型历史只加头部横幅、不改正文。
- [ ] **安全**：新 server 路由过 api_guard；日志不落完整 key/token；写盘走原子写 + 失败回滚；导入类命令未知 scope fail-closed。

### 8.1 `check:api` 常见红因

- **invoke 面红**：命令在 commands.rs 定义但漏进 `generate_handler!`，或名字拼写不一致。
- **call 面红**：wrapper 调用的命令名在 commands.rs 不存在。注意 Tauri v2 默认 camelCase 是**参数键**映射（`accountId` → `account_id`），**不改变命令名本身**。
- **server 面红**：`ROUTES` 的 path/method 在 `api.rs` 无对应 `.route`，或反之。
- **demo 面红**：`DEMO_READ_COMMANDS`/`DEMO_SIMULATED_WRITE_COMMANDS`/`DEMO_ONLY_BYPASS_COMMANDS` 含命令但 `screenshotDemoResponse` 无 `case`；反向（case 存在但未登记）已升级为 error（门禁 6/6a/6b，三类登记互斥）。
- **alias 面红**：`ALIASES` 键无 `ROUTES` 条目，或值指向无 `call()` 引用的死命令。
- **scope 面红**：参数化命令未进 `SCOPE_PARAMETERIZED`，或 server handler 未按命令读取 scope（脚本侧检查逻辑以 `scripts/check-api-contract.cjs` 现状为准）。

> 门禁只保证「名字与路由存在」，**不保证参数形状、demo 返回形状、错误归一化**——这三项靠 tsc 类型、单测与人工评审（见 A3 复审 `.tmp-review/A3-api-demo-gates.md` §2-8）。
