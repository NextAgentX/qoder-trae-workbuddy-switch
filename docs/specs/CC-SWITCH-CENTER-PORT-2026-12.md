# CC-SWITCH-CENTER-PORT-2026-12

> 状态：现行（2026-12-23）· 配置与接入 › MCP 服务器 / Skills / 插件 三个页签按 cc-switch v4.0.60 重做

本轮把「配置与接入」页的三个页签（**MCP 服务器 / Skills / 插件**）从原来的简化列表整体替换为 cc-switch 对应页面的完整能力：统一库 + 多客户端投影 + 发现导入 / 仓库发现 + CLI 插件管理。

## 1. 代码落点

| 层 | 文件 | 说明 |
|:--|:--|:--|
| core · MCP | `crates/buddy-switch-core/src/modules/mcp_center.rs`、`mcp_center_apps.rs` | 统一 MCP 服务器库（`store_dir/mcp_center.json`）+ 13 客户端原生配置读写（Claude / Codex / Gemini / Grok Build / OpenCode / Agy / Copilot / Kimi / CodeBuddy / MiniMax Code / Pi / Oh My Pi / ZCode）+ 未管理条目发现 + 写失败台账 + JSONC / TOML 原位编辑（`toml_edit`）+ 连通性测试 |
| core · Skills | `crates/buddy-switch-core/src/modules/agent_skill.rs` | 主副本（`store_dir/skills/`）+ copy / symlink 两种方式投影到 13 客户端 + 未管理 Skill 导入 + 仓库发现（GitHub / skills.sh 搜索）+ 更新检查 + ZIP 安装 |
| core · 插件 | `crates/buddy-switch-core/src/modules/agent_plugin.rs` | 通过各客户端 CLI 管理插件：`claude` / `codex` / `grok` / `mcode`；已安装列表、可安装目录、启停、安装、卸载、更新、市场增删刷新 |
| Tauri | `src-tauri/src/commands/center_handlers.rs`、`lib.rs` | 34 个命令：`mcp_center_*`（9）/ `skill_center_*`（16）/ `agent_plugins_*`（9）；全部为单 `Value` 参数 `{ payload }` |
| server | `crates/buddy-switch-server/src/api/center_handlers.rs`、`api/mod.rs` | 34 条 `/api/center/{mcp\|skills\|plugins}/…` 路由（POST + `{ payload }` 信封），错误码域 `center` |
| 前端 API | `src/lib/api/center.ts`、`src/lib/api/client.ts` | 类型与调用函数；ROUTES / DEMO_READ_COMMANDS / DEMO_SIMULATED_WRITE_COMMANDS 登记 |
| demo | `src/lib/demo/center.ts`、`src/lib/screenshot-demo.ts` | 会话内内存态夹具（3 MCP / 3 Skill / 2 仓库 / 4 客户端插件），34 个 case |
| UI · MCP | `src/v4/features/config-center/mcp/McpCenterPanel.tsx`、`McpServerDialog.tsx`、`mcpDraft.ts` | 服务器 × 客户端矩阵（列头批量启停 + 单元格开关）、搜索、发现导入横幅、写失败重试、不可读条目清理、行内测试 / 复制 JSON / 编辑 / 删除；抽屉含表单 / JSON 双页签、粘贴识别、凭据打码、14 客户端勾选、描述 / 主页 / 文档 / 标签 |
| UI · Skills | `src/v4/features/config-center/skills/SkillsCenterPanel.tsx` | 三页签：已安装（矩阵 + 同步方式 + 未管理导入 + 更新）/ 发现（仓库增删启停 + 发现 + 安装）/ skills.sh（搜索 + 安装）；ZIP 安装抽屉 |
| UI · 插件 | `src/v4/features/config-center/plugins/PluginsCenterPanel.tsx` | 4 客户端切换 + 三子页签：已安装（启停 / 更新 / 卸载）/ 发现（安装）/ 市场（添加 / 移除 / 刷新）；CLI 缺失提示 |

## 2. 客户端覆盖

- **MCP**：13 客户端（`McpApp::SUPPORTED`，不含 DSH；`dsh` 键保留在类型中但不出现在矩阵列）。
- **Skills**：同 13 客户端矩阵。
- **插件**：仅 `claude` / `codex` / `grokbuild` / `mcode` 四个客户端（cc-switch 的 `pi` / `agy` 未接入 CLI 适配）。

## 3. 与旧实现的关系

旧的 `modules::mcp` / `modules::skill` / `modules::plugins` 及 `src/lib/api/config-center.ts` 的命令**保留不动**（`ConfigProfilePanels` 等仍在引用）；新面板只走 `center.ts`。旧 `skills/SkillImportDialog.tsx` 已不被新面板引用。

## 4. 已知边界

- Skills 未做私有仓库 token、备份恢复与存储位置迁移。
- 插件管理全部经 CLI 真实执行；CLI 不在 PATH 时面板展示 `cliAvailable=false` 与原因，不提供降级读写。
- 连通性测试只覆盖 MCP 远程（HTTP / SSE）与 stdio 的可达性/握手校验。

## 5. 验证

- `cargo check -p buddy-switch-core --lib` / `-p buddy-switch-server` / `-p buddy-switch-rust` 通过；新模块 15 条单测通过。
- `npx tsc --noEmit`、`npm run check:api`、`npm run check:primary`、`npx vitest run`（219 文件 / 2126 用例）通过。