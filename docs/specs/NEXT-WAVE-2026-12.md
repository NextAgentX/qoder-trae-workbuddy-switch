> 状态：实施中 · 2026-12-17

# NEXT-WAVE · 2026-12 第二波能力规划（附录 A 来源借鉴）

本文承接 [`NEXT-DIRECTIONS-2026-12.md`](NEXT-DIRECTIONS-2026-12.md) 的「附录 A：GitHub 调研来源」，把还能借鉴/移植的能力收敛为 H–M 六个方向，并记录本批已落地与后续排期。原则不变：**符合本项目定位（桌面 + 本地网关 + 多客户端账号/配置管理）、可独立验收、默认不扩大出站面与权限面**。

## 1. 来源 → 能力映射

| 来源 | 可借鉴能力 | 本项目处理 |
|:--|:--|:--|
| **cc-switch** | MCP 服务器统一管理；Skills / Prompts 库；供应商预设 | **方向 H** 本批落地；方向 I 规划 |
| **all-api-hub / CPA Manager Plus** | 模型价格同步/比价；公告与通知渠道；WebDAV 加密同步 | **方向 K/J** 本批落地；方向 L 规划 |
| **ccLoad** | 分级冷却 / 软错误检测；成本预算；隐私占位符 | 冷却与软错误已由 `gateway/pool/entry.rs` 覆盖；预算占比已有；隐私占位符列为后续备选 |
| **OmniRoute** | 自动模型同步；语义缓存 / 幂等；配额感知回落；工具压缩 | 模型目录同步由 **方向 K** 覆盖；配额回落/语义缓存列入观察，不本批引入 |
| **Qwitch** | 多订阅工具、插件 V2、加密备份、路由可观测、防踢 | 已基本覆盖，不重复建设 |
| **claude-code-router** | 控制面、日志四件套、按 Key 预算 | 已覆盖大半 |
| **EchoBird / vibe-kanban / kiro-gateway / nexting / 2api 系列** | 用量岛、任务看板、Claude API 桥、远程控制、协议桥 | 与本项目定位偏差较大，仅保留观察 |

## 2. 方向清单与状态

### H · MCP 服务器中心（已落地）

- **定位**：一份本地 MCP 服务器库，对账式同步到 `claude-code`（`~/.claude.json` 的 `mcpServers[id]`）、`codex`（`~/.codex/config.toml` 的 `# >>> buddy-switch mcp >>>` 托管块）、`opencode`（`~/.config/opencode/opencode.jsonc` 的 `mcp[id]`）。
- **能力**：stdio / http / sse 三种传输；CRUD 校验；预检（只读变更清单 + 外部同名冲突告警）；应用（先备份 → 写入 → 回读校验 → 失败回滚原字节）；漂移检测（`wired` / `drifted` / `not-wired` / `parse-failed`）；还原仅移除本工具托管条目/托管块，保留外部配置；解析失败 **0 写入**。
- **落点**：`crates/buddy-switch-core/src/modules/mcp.rs`（+7 单测）、Tauri 命令 `get_mcp_servers` / `save_mcp_server` / `delete_mcp_server` / `plan_mcp_sync` / `apply_mcp_sync` / `restore_mcp_sync`、HTTP 路由 `/api/mcp/*`、前端 `src/components/gateway/mcp-manager-card.tsx`（网关页客户端接入向导之后）。
- **边界**：`dsh` 无可靠 MCP 配置格式，明确不支持；OpenCode JSONC 写回为标准 JSON（原注释保留在备份中）。

### I · 提示词 / 规则库（规划）

- **借鉴 cc-switch**：把常用 Prompts / Rules / Skills 片段做成可复用条目，按客户端写入 `CLAUDE.md`、`AGENTS.md`、`.codex/` 等，沿用方向 H 的「备份 + 托管块 + 漂移检测 + 还原」范式。
- **验收建议**：条目 CRUD、目标预检/应用/还原、外部内容保留、回读校验、解析失败零写入、单测覆盖。

### J · 通知中心（已落地）

- **定位**：把定时任务结果与凭据失效告警推送到外部渠道。默认关闭；配置落 `store_dir()/notify.json`，投递历史追加 `store_dir()/notify_log.jsonl`（自动截断保留最近 200 条）。
- **渠道**：通用 Webhook（JSON + 可选 Bearer）、飞书（可选加签）、钉钉（可选加签）、企业微信、Telegram（token + chatId，可选自定义 API 基址）、ntfy（文本 + 可选 Bearer）。
- **事件**：`schedule_result`（`scheduler::run_scheduled_task` 结束后按结果 JSON 判断失败/异常，附截断摘要）、`credential_alert`（`credential_health::record_revocation` 落账后触发，同账号 5 分钟去重）；支持单渠道测试与最近投递记录。
- **落点**：`crates/buddy-switch-core/src/modules/notify.rs`（+6 单测）、调度器/凭据台账钩子、Tauri 命令与 HTTP `/api/notify/*`、前端 `src/components/settings/notification-card.tsx`（设置页「定时任务」分区内）。
- **红线**：通知配置/历史只存本机，不进入诊断导出、不写运行日志；默认关闭时 0 出站。

### K · 模型价格在线同步（已落地）

- **定位**：以 `models.dev`（`https://models.dev/api.json`）作为只读参考目录层，与可编辑的 `price_table.json` 分离；同步结果落 `price_catalog.json`，不把数千条目录塞进可编辑表格。
- **计价优先级**：`price_table.json`（内置 + 用户）> `price_catalog.json`（models.dev）> 未收录按 0。
- **能力**：解析 `provider -> models -> cost{input,output,cache_read}`，跳过 input/output 同时为 0 或负数的条目，`cache_read` 缺失回落 input；同模型去重优先厂商官方 provider，其次任意官方，再取最低价；设置页价格表对话框新增「同步 models.dev 价格」按钮与目录汇总展示；网关热更新。
- **落点**：`crates/buddy-switch-core/src/modules/pricing.rs`、`crates/buddy-switch-gateway/src/state.rs`（`save_price_catalog` / `sync_price_catalog`）、Tauri 命令与 HTTP `POST /api/gateway/price-table/sync`、前端价格表对话框与中英文案。

### L · WebDAV 加密同步（后续）

- **借鉴 all-api-hub**：把账号/配置/备份导出为加密包同步到用户自建 WebDAV，支持多设备合并策略与冲突提示。
- **前置**：先复用现有备份/导入格式与密钥派生；必须客户端加密后再上传；默认关闭并显式提示远端地址与凭据风险。

### M · 会话 Markdown 导出（后续）

- **潜在来源**：CLI 日志/会话管理类项目（CCManager 等）的导出体验。
- **定位**：把本机会话记录导出为可读 Markdown（含模型、时间、工具调用摘要），仅本地文件写入；需先确认各平台会话存储格式与隐私字段剔除规则。

## 3. 本批验收与回归

- Rust 定向：`cargo test -p buddy-switch-core --lib mcp::`（7 passed）、`cargo test -p buddy-switch-core --lib notify::`（6 passed）、`cargo test -p buddy-switch-core --lib pricing::`（15 passed）、`cargo test -p buddy-switch-gateway --test price_table`（5 passed）。
- 前端：`npx tsc --noEmit`、`npx vitest run` 及 `npm run build` 全量门禁（含 `check:api` / `check:scope` / `check:platforms` / `check:proto`）。
- 手工核验：设置页「定时任务」分区可见通知中心；网关页可见 MCP 服务器中心与价格表同步按钮；通知默认关闭；MCP 对真实客户端配置写入前备份、还原保留外部条目。

## 4. 边界与不做

- 保持 E4 真实子进程执行面与 E5 远程市场关闭；
- 不引入 WebDAV/通知相关的默认出站请求（通知与价格同步均由用户显式触发/启用）；
- 不新增设置子导航 section（通知卡片挂在现有「定时任务」分区，避免扩大 `check-scope-registry` 硬编码面）。