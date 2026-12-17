# 客户端接入闭环（方向 D · Agent Wiring）

> 状态：实施中（2026-12-17）· 首批 4 个目标的 plan / apply / verify / restore + 漂移检测 + 测通分类、
> 写入前运行中守卫、D3 Key 绑定字段（client / model_plan / models）已落地；向导已挂到统一网关概览页。
> 绑定在中继 / 选号侧的消费（模型白名单过滤、主备选路）由 ws-a 实现，口径见
> `ROUTE-DECISION-OBSERVABILITY.md`；本文件只登记台账字段语义与接线边界。

## 它解决什么

网关把额度送到用户手里的「最后一公里」：用户在 Agent 客户端里填端点、Key、模型。
手工抄配置容易填错协议、填错端点、Key 贴串；接完之后客户端被自己或别的工具改动，
也没有一处能看出「当前配置还是不是我们写的」。

本模块把本网关的端点 / Key / 模型**外科式**写进首批客户端的官方配置入口，并提供：

- 预检（dry-run 差异预览，不写文件）；
- 一键接入（先备份 → 写入 → 回读校验 → 失败回滚）；
- 漂移检测（写入指纹 vs 当前托管块比对）；
- 一键还原（只剔除本工具托管块）；
- 一键测通（一次极小补全，归类鉴权 / 配额 / 模型不存在 / 网关不可达）。

## 首批目标（冻结接口，id 发布后不得改名）

| 目标 id | 客户端 | 配置文件（相对用户主目录） | 格式 | 托管块 |
|:--|:--|:--|:--|:--|
| `claude-code` | Claude Code | `~/.claude/settings.json` | JSON | 顶层 `env` |
| `codex` | Codex CLI | `~/.codex/config.toml` | TOML | 标记块 `[model_providers.buddy-switch]` |
| `opencode` | OpenCode | `~/.config/opencode/opencode.jsonc` | JSONC | 顶层 `provider` |
| `dsh` | DeepSeek Harness | `~/.dsh/profiles.json` | JSON | 顶层 `profiles` |

## 代码落点

| 层 | 文件 | 职责 |
|:--|:--|:--|
| core | `crates/buddy-switch-core/src/modules/agent_wiring.rs` | 目标规格、plan / apply / verify / restore、指纹、测通分类、极小补全探测、单测 |
| 桌面命令 | `src-tauri/src/commands.rs`（追加） | `agent_wiring_status` / `agent_wiring_plan` / `agent_wiring_apply` / `agent_wiring_restore` / `agent_wiring_test` |
| 桌面注册 | `src-tauri/src/lib.rs`（追加） | 上述命令进 `invoke_handler` |
| HTTP 路由 | `crates/buddy-switch-server/src/api.rs`（追加） | 同名 5 条 REST 路由，两宿主同步 |
| 前端数据 | `src/lib/api.ts`、`src/lib/types.ts`（追加） | 命令包装、响应类型 |
| 前端纯函数 | `src/lib/agent-wiring.ts` | 目标元数据、状态 / 分类词条键映射、端点归一化、条目统计 |
| 前端组件 | `src/components/gateway/agent-wiring-guide.tsx` | 接入向导面板（取数 + 动作转发，不在前端拼配置） |
| 原型 | `docs/prototype/agent-wiring-wizard.html` + `verify-wiring.cjs` | 三步向导行为断言 |

## 写操作纪律（红线）

1. **预检失败 0 写入**：JSON / JSONC 目标先解析现有文件；解析失败即中止，原文件字节不变。
2. **先备份 → 再写入 → 回读校验 → 失败回滚**：备份落在本工具自己的状态目录
   `~/.buddy-switch/agent-wiring/<target>/backups/<iso>/`，不污染客户端目录；
   写入后自读一遍核对托管块 == 期望值；任一步失败把原字节写回。
3. **只动自己的块 / 字段**：其余键值保留；还原只剔除本工具托管块。
4. **指纹漂移**：apply 后把托管块 canonical JSON 的 SHA-256 记进 `state.json`；
   verify 比对当前托管块指纹，判 `wired` / `drifted` / `not-wired` / `parse-failed`。
5. **凭据红线**：产出 / 写入文本不得命中 `backup::CREDENTIAL_KEYS`
   （`access_token` / `refresh_token` / `accessToken` / `refreshToken` / `$wbEncrypted` / `jwt` 等键名）。
   接入写入的是本网关自己的 `sk-uni-…` Key；core 侧写入前过一遍 `contains_credential_key`。

## 状态与分类线串（前端 / 后端 / 原型逐字一致）

接入状态：`wired` · `drifted` · `not-wired` · `parse-failed`。

测通分类：`ok` · `auth_failed`（401/403）· `quota_exceeded`（402/429）·
`model_not_found`（404 / body 提示 model not found）· `unreachable`（传输失败 / 5xx）。

## 命令 / 路由对照

| Tauri 命令 | HTTP 路由 | 方法 | 说明 |
|:--|:--|:--|:--|
| `agent_wiring_status` | `/api/agent-wiring/status` | GET | 首批目标状态清单（漂移检测） |
| `agent_wiring_plan` | `/api/agent-wiring/plan` | POST | 只读预检差异 |
| `agent_wiring_apply` | `/api/agent-wiring/apply` | POST | 执行接入 |
| `agent_wiring_restore` | `/api/agent-wiring/restore` | POST | 还原到接入前 |
| `agent_wiring_test` | `/api/agent-wiring/test` | POST | 极小补全探测 + 分类 |

POST 请求体：`{ target, baseUrl, rootUrl, key, model }`（test 只用 `rootUrl` / `key` / `model`）。

## D3 · Key 绑定语义（client / model_plan / models）

统一密钥台账记录三绑定字段，与「能访问哪些平台」（`namespaces`）正交：

| 字段 | 取值 | 口径 |
|:--|:--|:--|
| `client` | `claude-code` / `codex` / `opencode` / `dsh` / `null` | 这把 Key 预留给哪个 Agent 客户端；`null` = 通用 Key |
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
- **Key 明文来源**：向导取第一把启用中且已存明文的 Key；台账缺明文时接入 / 测通按钮置灰，不编造 Key。
  绑定 `models` / `model_plan` 的中继选路消费由 ws-a 落地（见上节）。
- **TOML 不整文件解析**：Codex 配置用 `# >>> buddy-switch` / `# <<< buddy-switch` 标记块圈定托管段，
  块外文本逐字不动；不做整文件 TOML 校验。
- **JSONC 注释保留**：解析前剥离注释；合并后按 2 空格缩进重排，块外**键值**保留，既有排版缩进与
  注释属已知限制（值级保留，未达 `client_settings` 的字节级扫描档）。
- **页面装配**：向导组件已挂到统一网关概览页（接入说明卡之后）；本批未改顶层页面路由。

## 测试覆盖

- core 单测（`agent_wiring.rs` 内 `#[cfg(test)]`）：4 种格式往返（写入 → 回读 → 还原）、
  块外键值保留、解析失败 0 写入、手动改动后漂移识别、四类错误 + 成功分类、未知目标带码拒绝、
  JSONC 注释剥离；写入前运行中守卫拒绝、还原前 not-wired / parse-failed 拒绝、四目标映像名声明。
- 前端 vitest（`src/lib/__tests__/agent-wiring.test.ts`）：目标 id 冻结、状态 / 分类映射、
  `/v1` 端点归一化、预检 / 漂移条目统计；D3 绑定口径（模型清单解析去空去重、方案 / 客户端在册校验、
  方案词条键映射）。
- 原型断言（`verify-wiring.cjs`）：4 目标行、三步向导、每行四动作、五类测通标签、
  接入 / 还原状态切换、步骤切换。
