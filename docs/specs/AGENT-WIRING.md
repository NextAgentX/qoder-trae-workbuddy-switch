# 客户端接入闭环（方向 D · Agent Wiring）

> 状态：实施中（2026-12-16）· 首批 4 个目标的 plan / apply / verify / restore + 漂移检测 + 测通分类已落地；
> 页面装配、Key 明文台账联动、进程守卫列入后续迭代（见「已知边界」）。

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

## 已知边界（后续迭代）

- **进程守卫未接**：CLI 目标运行中拒写的进程名判定，沿用 `client_settings` 的模式补入；
  当前 apply 不检测客户端是否在运行。
- **Key 明文来源**：向导的 `key` 由父级注入；网关 Key 明文台账联动（D3）落地前，
  拿不到明文时接入 / 测通按钮置灰，不编造 Key。
- **TOML 不整文件解析**：Codex 配置用 `# >>> buddy-switch` / `# <<< buddy-switch` 标记块圈定托管段，
  块外文本逐字不动；不做整文件 TOML 校验。
- **JSONC 注释保留**：解析前剥离注释；合并后按 2 空格缩进重排，块外**键值**保留，既有排版缩进与
  注释属已知限制（值级保留，未达 `client_settings` 的字节级扫描档）。
- **页面装配**：面板组件已就绪，挂到网关页 / 接入说明页由页面层（ws-a）接线；本批未改页面路由。

## 测试覆盖

- core 单测（`agent_wiring.rs` 内 `#[cfg(test)]`）：4 种格式往返（写入 → 回读 → 还原）、
  块外键值保留、解析失败 0 写入、手动改动后漂移识别、四类错误 + 成功分类、未知目标带码拒绝、
  JSONC 注释剥离。
- 前端 vitest（`src/lib/__tests__/agent-wiring.test.ts`）：目标 id 冻结、状态 / 分类映射、
  `/v1` 端点归一化、预检 / 漂移条目统计。
- 原型断言（`verify-wiring.cjs`）：4 目标行、三步向导、每行四动作、五类测通标签、
  接入 / 还原状态切换、步骤切换。
