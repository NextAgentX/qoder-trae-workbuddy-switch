# CC-SWITCH-CENTER-PORT-2026-12

> 状态：现行（2026-12-23）· 配置与接入 › MCP 服务器 / Skills / 插件 三个页签按 cc-switch v4.0.60 完全移植

本轮把「配置与接入」页的三个页签（**MCP 服务器 / Skills / 插件**）从原来的简化列表整体替换为 cc-switch 对应页面的完整能力：统一库 + 17 客户端投影 + 发现导入 / 仓库发现 + CLI 插件管理（7 客户端）+ Skills 卸载备份 / 仓库令牌 / 存储迁移 / 缺失记录清理。

## 1. 代码落点

| 层 | 文件 | 说明 |
|:--|:--|:--|
| core · MCP | `crates/buddy-switch-core/src/modules/mcp_center.rs`、`mcp_center_apps.rs` | 统一 MCP 服务器库（`store_dir/mcp_center.json`）+ **17 客户端**原生配置读写（Claude / Codex / Gemini / Grok Build / OpenCode / Agy / Copilot / Kimi / CodeBuddy / MiniMax Code / Hermes / DSH / WorkBuddy / Pi / Oh My Pi / ZCode / Qoder CLI）+ 未管理条目发现 + 写失败台账 + JSONC / TOML / YAML 原位编辑 + 连通性测试 |
| core · Skills | `crates/buddy-switch-core/src/modules/agent_skill.rs` | 主副本（默认 `store_dir/agent-skills/store`，可迁移到 `~/.agents/skills`）+ copy / symlink 两种方式投影到 17 客户端 + 未管理 Skill 导入 + 仓库发现（GitHub / skills.sh 搜索）+ 更新检查 + ZIP 安装 + 卸载备份（自动备份 / 列表 / 删除 / 恢复，保留最近 20 份）+ 仓库访问令牌（按主机，`repo-tokens.json`）+ 缺失记录清理 + 本地元数据刷新 + 存储位置迁移 |
| core · 插件 | `crates/buddy-switch-core/src/modules/agent_plugin.rs` | 通过各客户端 CLI 管理插件：**7 客户端** `claude` / `codex` / `grokbuild` / `mcode` / `openclaw` / `pi` / `agy`；已安装列表、可安装目录、启停、安装、卸载、更新、市场增删刷新（市场管理仅 claude / codex / grokbuild） |
| Tauri | `src-tauri/src/commands/center_handlers.rs`、`lib.rs` | 44 个命令：`mcp_center_*`（9）/ `skill_center_*`（26）/ `agent_plugins_*`（9）；全部为单 `Value` 参数 `{ payload }` |
| server | `crates/buddy-switch-server/src/api/center_handlers.rs`、`api/mod.rs` | 44 条 `/api/center/{mcp\|skills\|plugins}/…` 路由（POST + `{ payload }` 信封），错误码域 `center` |
| 前端 API | `src/lib/api/center.ts`、`src/lib/api/client.ts` | 类型与调用函数；ROUTES / DEMO_READ_COMMANDS / DEMO_SIMULATED_WRITE_COMMANDS 登记 |
| demo | `src/lib/demo/center.ts`、`src/lib/screenshot-demo.ts` | 会话内内存态夹具（3 MCP / 3 Skill / 2 仓库 / 7 客户端插件 / 备份 / 令牌），44 个 case |
| UI · MCP | `src/v4/features/config-center/mcp/McpCenterPanel.tsx`、`McpServerDialog.tsx`、`mcpDraft.ts` | 17 客户端服务器矩阵（列头批量启停 + 单元格开关）、搜索、发现导入横幅、写失败重试、不可读条目清理、行内测试 / 复制 JSON / 编辑 / 删除；抽屉含表单 / JSON 双页签、粘贴识别、凭据打码、可用客户端勾选、描述 / 主页 / 文档 / 标签 |
| UI · Skills | `src/v4/features/config-center/skills/SkillsCenterPanel.tsx` | 四页签：已安装（17 客户端矩阵 + 同步方式 + 未管理导入 + 缺失记录清理 + 更新）/ 发现（仓库增删启停 + 私有仓库访问令牌 + 发现 + 安装）/ skills.sh（搜索 + 安装）/ 备份与存储（存储位置切换与迁移 + 本地元数据刷新 + 卸载备份恢复/删除）；ZIP 安装抽屉 |
| UI · 插件 | `src/v4/features/config-center/plugins/PluginsCenterPanel.tsx` | 7 客户端切换 + 三子页签：已安装（启停 / 更新 / 卸载）/ 发现（安装）/ 市场（claude / codex / grokbuild 可增删刷新，其余客户端提示不支持）；CLI 缺失提示 |

## 2. 客户端覆盖

- **MCP**：17 客户端（`McpApp::SUPPORTED`：claude / codex / gemini / grokbuild / opencode / agy / copilot / kimi / codebuddy / mcode / hermes / dsh / workbuddy / pi / omp / zcode / qoder）。
  - Hermes：`config.yaml` 的 `mcp_servers`（YAML，无 `type` 字段，透传 `enabled/timeout/...` 原生字段；`transport: sse` 按原条目保留）。
  - WorkBuddy：`mcp.json` 的 `mcpServers`（合并写保留原生字段；`managedBy: connector` 条目不导入也不覆盖）。
  - Qoder CLI：`settings.json`（JSONC）的 `mcpServers`（保留 `timeout/trust/oauth/includeTools`，stdio 保留原 `cwd`）。
  - DSH：`~/.dsh/profiles/{web,desktop,headless,acp}/cordis.patch.yml` 顶层 YAML 序列的 `@deepseek-ai/dsh-mcp-client` 插件条目；写全部 profile，跨 profile 同名条目内容不一致时拒绝，不支持 sse。
- **Skills**：同 17 客户端矩阵（`app_skills_dir` 覆盖 17 个客户端目录，含 WorkBuddy / Hermes / Qoder CLI）。
- **插件**：7 客户端（`claude` / `codex` / `grokbuild` / `mcode` / `openclaw` / `pi` / `agy`）。
  - OpenClaw：`openclaw plugins list --json` / `plugins install clawhub:<id> --accept-capabilities` / `plugins uninstall|enable|disable|update`；目录来自 `plugins marketplace entries --json`。
  - Pi：`pi list` 文本解析 + 安装目录 `package.json` 补元数据；启停改 `~/.pi/agent/settings.json` 的 `packages`（四类资源全空视为停用，原过滤存 `ccSwitchFilters`）；安装/卸载/更新走 `pi install|remove|update`（本地来源不可交 CLI 时直接改 settings）；目录来自 npm registry `keywords:pi-package`。
  - Antigravity：`agy plugin list --json` / `plugin install|uninstall|enable|disable`；目录来自两份 gstatic marketplace.json（官方 + 合作伙伴）；更新比对远端版本后重新 install。

## 3. 与旧实现的关系

旧的 `modules::mcp` / `modules::skill` / `modules::plugins` 及 `src/lib/api/config-center.ts` 的命令**保留不动**（`ConfigProfilePanels` 等仍在引用）；新面板只走 `center.ts`。旧 `skills/SkillImportDialog.tsx` 已不被新面板引用。

## 4. 已知边界

- 插件市场管理（添加 / 移除 / 刷新市场）仅 Claude Code / Codex / Grok Build 支持；OpenClaw / Pi / Antigravity / MiniMax Code 只提供已安装管理与发现安装（与 cc-switch 一致）。
- 插件管理全部经 CLI 真实执行；CLI 不在 PATH 时面板展示 `cliAvailable=false` 与原因，不提供降级读写。
- Skills 仓库访问令牌只支持 `github.com`，存在本机 `agent-skills/repo-tokens.json`（`secureStorage=false`，不接系统钥匙串）；私有仓库下载走 GitHub API 内容接口。
- 连通性测试只覆盖 MCP 远程（HTTP / SSE）与 stdio 的可达性/握手校验。

## 5. 验证

- `cargo check -p buddy-switch-core --lib` / `-p buddy-switch-server` / `-p buddy-switch-rust` 通过；`cargo test -p buddy-switch-core --lib` 除 `agent_sessions` 两条无关用例（其它会话在改）外全部通过。
- `npx tsc --noEmit`、`npm run check:api`、`npm run check:primary`、`npx vitest run`（220 文件 / 2140 用例，1 条 `agent_sessions` 窗口化用例并行时超时、单跑通过）。