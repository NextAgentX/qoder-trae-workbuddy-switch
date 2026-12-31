# CC-SWITCH-CENTER-PORT-2026-12

> 状态：现行（2026-12-23）· 配置与接入 › MCP 服务器 / Skills / 插件 三个页签按 cc-switch v4.0.60 完全移植

本轮把「配置与接入」页的三个页签（**MCP 服务器 / Skills / 插件**）从原来的简化列表整体替换为 cc-switch 对应页面的完整能力：统一库 + 17 客户端投影 + 发现导入 / 仓库发现 + CLI 插件管理（7 客户端）+ Skills 卸载备份 / 仓库令牌 / 存储迁移 / 缺失记录清理。

## 1. 代码落点

| 层 | 文件 | 说明 |
|:--|:--|:--|
| core · MCP | `crates/buddy-switch-core/src/modules/mcp_center.rs`、`mcp_center/transaction.rs`、`mcp_center_apps.rs` | 统一 MCP 服务器库（`store_dir/mcp-center/servers.json`）+ **17 客户端**原生配置读写（Claude / Codex / Gemini / Grok Build / OpenCode / Agy / Copilot / Kimi / CodeBuddy / MiniMax Code / Hermes / DSH / WorkBuddy / Pi / Oh My Pi / ZCode / Qoder CLI）+ 未管理条目发现 + 同步预检与失败恢复 + JSONC / TOML / YAML 原位编辑 + 连通性测试 |
| core · Skills | `crates/buddy-switch-core/src/modules/agent_skill.rs` | 主副本（默认 `store_dir/agent-skills/store`，可迁移到 `~/.agents/skills`）+ copy / symlink 两种方式投影到 17 客户端 + 未管理 Skill 导入 + 仓库发现（GitHub / **GitLab 实例**（`host` 非 github.com，`group/subgroup`、API v4 树分页 + files raw、内容 sha256 指纹判定更新）/ **Gitea / Forgejo**（`/api/v1/version` 自动探测，git/trees 分页 + raw，blob sha 判定更新）/ skills.sh 搜索）+ 单仓库发现（`discover_single_repo`）+ 更新检查 + ZIP 安装 + 卸载备份（自动备份 / 列表 / 删除 / 恢复，保留最近 20 份）+ 仓库访问令牌（按主机，清单 `repo-tokens.json`，令牌存系统钥匙串，支持 github.com 与 GitLab / Gitea / Forgejo 实例域名）+ 缺失记录清理 + 本地元数据刷新 + 存储位置迁移 + 打开存储目录（`open_dir`） |
| core · 插件 | `crates/buddy-switch-core/src/modules/agent_plugin.rs` | 通过各客户端 CLI 管理插件：**7 客户端** `claude` / `codex` / `grokbuild` / `mcode` / `openclaw` / `pi` / `agy`；已安装列表、可安装目录（目录条目回填 `installed` / `installedId`，已安装项支持 `catalogId`）、启停、安装（`needsConfiguration`）、卸载、更新（Codex 更新保持原停用状态）、市场增删刷新（市场管理仅 claude / codex / grokbuild）、`PLUGIN_*` 错误码（CLI 缺失 / 终端确认 / 占用 / 更新需重装 / 来源不支持 / 需登录） |
| Tauri | `src-tauri/src/commands/center_handlers.rs`、`lib.rs` | 46 个命令：`mcp_center_*`（9）/ `skill_center_*`（28）/ `agent_plugins_*`（9）；全部为单 `Value` 参数 `{ payload }` |
| server | `crates/buddy-switch-server/src/api/center_handlers.rs`、`api/mod.rs` | 46 条 `/api/center/{mcp\|skills\|plugins}/…` 路由（POST + `{ payload }` 信封），错误码域 `center` |
| 前端 API | `src/lib/api/center.ts`、`src/lib/api/client.ts` | 类型与调用函数；ROUTES / DEMO_READ_COMMANDS / DEMO_SIMULATED_WRITE_COMMANDS 登记 |
| demo | `src/lib/demo/center.ts`、`src/lib/screenshot-demo.ts` | 会话内内存态夹具（3 MCP / 3 Skill / 2 仓库 / 7 客户端插件 / 备份 / 令牌），46 个 case |
| UI · MCP | `src/v4/features/config-center/mcp/McpCenterPanel.tsx`、`McpServerDialog.tsx`、`mcpDraft.ts` | 17 客户端服务器矩阵（列头批量启停 + 单元格开关）、搜索、**批量连接测试（测试全部）**、发现导入横幅、写失败重试、不可读条目清理、行内测试 / 复制 JSON / **打开文档或主页** / **行级全部启用或停用** / 编辑 / 删除；抽屉含** cc-switch 5 个内置模板（fetch / time / memory / sequential-thinking / context7，Windows 用 `cmd /c npx`）**、表单 / JSON 双页签、粘贴识别、凭据打码、可用客户端勾选、描述 / 主页 / 文档 / 标签 |
| UI · Skills | `src/v4/features/config-center/skills/SkillsCenterPanel.tsx` | 四页签：已安装（17 客户端矩阵 + 同步方式 + 未管理导入 + 缺失记录清理 + 更新）/ 发现（仓库增删启停（支持 GitLab 地址与主机展示）+ 单仓库「发现」+ 私有仓库访问令牌（GitHub / GitLab 主机）+ 发现 + 安装）/ skills.sh（搜索 + 安装）/ 备份与存储（**打开目录** + 存储位置切换与迁移 + 本地元数据刷新 + 卸载备份恢复（可选目标客户端）/删除）；ZIP 安装抽屉 |
| UI · 插件 | `src/v4/features/config-center/plugins/PluginsCenterPanel.tsx` | 7 客户端切换 + 三子页签：已安装（启停 / 更新（支持更新的客户端均可触发）/ 卸载）/ 发现（目录已剔除已安装项，安装回执支持「需配置」提示）/ 市场（claude / codex / grokbuild 可增删刷新，其余客户端提示不支持）；CLI 缺失提示 |

## 2. 客户端覆盖

- **MCP**：17 客户端（`McpApp::SUPPORTED`：claude / codex / gemini / grokbuild / opencode / agy / copilot / kimi / codebuddy / mcode / hermes / dsh / workbuddy / pi / omp / zcode / qoder）。
  - Hermes：`config.yaml` 的 `mcp_servers`（YAML，无 `type` 字段，透传 `enabled/timeout/...` 原生字段；`transport: sse` 按原条目保留）。
  - WorkBuddy：`mcp.json` 的 `mcpServers`（合并写保留原生字段；`managedBy: connector` 条目不导入也不覆盖）。
  - Qoder CLI：`settings.json`（JSONC）的 `mcpServers`（保留 `timeout/trust/oauth/includeTools`，stdio 保留原 `cwd`）。
  - DSH：`~/.dsh/profiles/{web,desktop,headless,acp}/cordis.patch.yml` 顶层 YAML 序列的 `@deepseek-ai/dsh-mcp-client` 插件条目；写全部 profile，跨 profile 同名条目内容不一致时拒绝，不支持 sse。profile 含 dsh 自身写出的多行标量（长 `descriptionEn`）、浮点、引号键与行内注释时按 YAML 折叠规则解析（2026-12-25 修复）；覆盖前同目录留 `cordis.patch.yml.bak-<epoch_ms>`，文档无变化的 profile 不重写。
- **Skills**：同 17 客户端矩阵（`app_skills_dir` 覆盖 17 个客户端目录，含 WorkBuddy / Hermes / Qoder CLI）。
- **插件**：7 客户端（`claude` / `codex` / `grokbuild` / `mcode` / `openclaw` / `pi` / `agy`）。
  - OpenClaw：`openclaw plugins list --json` / `plugins install clawhub:<id> --accept-capabilities` / `plugins uninstall|enable|disable|update`；目录来自 `plugins marketplace entries --json`。
  - Pi：`pi list` 文本解析 + 安装目录 `package.json` 补元数据；启停改 `~/.pi/agent/settings.json` 的 `packages`（四类资源全空视为停用，原过滤存 `ccSwitchFilters`）；安装/卸载/更新走 `pi install|remove|update`（本地来源不可交 CLI 时直接改 settings）；目录来自 npm registry `keywords:pi-package`。
  - Antigravity：`agy plugin list --json` / `plugin install|uninstall|enable|disable`；目录来自两份 gstatic marketplace.json（官方 + 合作伙伴）；更新比对远端版本后重新 install。

### MCP 中心：重命名与失败恢复

**读取语义**：仅中心库文件缺失时按初次使用返回空库；读取失败、JSON 损坏、结构或版本异常时，列表、发现、检测和编辑都报告错误。列表与检测在 Web 返回 500，桌面命令返回错误，不回显库原文。库结构有效但有单条服务器记录解析失败时仍保留该条目，单列供核对。

1. **一次保存一个计划**：改服务器 ID 时用 `originalId` 定位旧记录。原记录消失、中心库目标 ID 被占用（含不可读条目），或拟启用客户端已有同名目标时停止。对新勾选集合写新 ID，对原启用集合按适配器规则清理旧 ID；同一文件先在内存合并，再写一次。仅改显示名称不是改 ID。
2. **预检与提交**：中心写入使用 `sync.lock`。先检查涉及的配置格式、传输类型、路径冲突和可写性，复核源内容及链接目标。预检可建目录或探测文件；通过后先保存恢复文件，再依次写 DSH 备份（如有）、客户端配置、中心库，逐个复核并回读。**不是跨目录原子提交**，其它进程仍可能改文件。
3. **失败处理**：提交失败时逆序尝试撤回已写文件；仅当目标与本次写入仍匹配才恢复原文或移除本次新建文件，不覆盖检测到的外部修改。回滚冲突、中断或清理失败可能留下 `store_dir/mcp-center/sync-recovery.json`，阻断下一次中心写入，不自动重放。清理失败也可能发生在已提交或已回滚之后。
4. **人工核对**：暂停同步，按提示路径在本机核对恢复文件的 `path`、`target`、`before`（`null` 表示原先不存在）、当前配置与中心库，保留外部改动。确认结果一致或完成必要恢复后再移走恢复文件、刷新核对；不要直接删除后重试。恢复文件和备份含私密原文，不上传、不粘贴到日志或工单。

**矩阵交互**：窗口宽度 ≤1024 px 且未选客户端时默认显示首列，可切换单个或「全部客户端」。筛选只改变显示，行级全部启停仍针对全部可用客户端；行、列批量开关逐项调用，可能部分成功。一次重新同步共用一个计划，失败横幅按原因合并客户端，同一原因可能涉及整批目标；重试针对失败客户端。读取失败时不展示旧数据供写入，先重试读取。

## 3. 与旧实现的关系

旧的 `modules::mcp` / `modules::skill` / `modules::plugins` 及 `src/lib/api/config-center.ts` 的命令**保留不动**（`ConfigProfilePanels` 等仍在引用）；新面板只走 `center.ts`。旧 `skills/SkillImportDialog.tsx` 已不被新面板引用。

## 4. 已知边界

- 插件市场管理（添加 / 移除 / 刷新市场）仅 Claude Code / Codex / Grok Build 支持；OpenClaw / Pi / Antigravity / MiniMax Code 只提供已安装管理与发现安装（与 cc-switch 一致）。
- 插件管理全部经 CLI 真实执行；CLI 不在 PATH 时面板展示 `cliAvailable=false` 与原因，不提供降级读写。
- Skills 仓库访问令牌支持 `github.com` 与自建仓库实例域名（GitLab / Gitea / Forgejo，可带端口）；令牌存系统钥匙串（Windows 凭据管理器 `buddy-switch-skill-repo:<host>` / macOS 钥匙串，经 `/usr/bin/security`），本机清单 `agent-skills/repo-tokens.json` 只记主机名（`secureStorage=true`）；旧版内联在清单里的令牌读取时懒迁移进钥匙串；无钥匙串的平台（Linux）退回仅当前用户可读的清单文件（`secureStorage=false`）。令牌字符集与 cc-switch 一致（`alnum` 与 `- _ . ~ + / =`）。
- 仓库平台探测：`github.com` 为 GitHub；其余主机每次启动首次访问时带该主机令牌请求 `GET /api/v1/version`（5 秒级超时、只读前 4KB），200 且 JSON 含字符串 `version` 判为 Gitea / Forgejo，429 / 5xx（以及带令牌 401）不下结论本次按 GitLab，其余按 GitLab 并缓存；令牌增删时清掉该主机的探测缓存（`forget_platform`）。GitHub 走 API 树 / raw，GitLab 走 API v4 树分页 + files raw，Gitea 走 `/api/v1/repos/{owner}/{repo}/git/trees/{branch}?recursive=true`（分页）与 `/raw/{path}?ref={branch}`，文档链接为 `https://{host}/{owner}/{repo}/src/branch/{branch}`。GitHub / Gitea 用 blob sha 判定更新，GitLab 用内容 sha256 指纹。
- GitLab 树接口不返回 blob sha，更新检查以远端 `SKILL.md` 内容 sha256 (`sha256:<hex>`) 作为版本指纹，仅对本次移植后安装/更新的 GitLab Skill 生效（旧记录 `remoteSha` 为空时跳过检查）。
- 连通性测试只覆盖 MCP 远程（HTTP / SSE）与 stdio 的可达性/握手校验。
- 插件动作错误返回 cc-switch 同款纯错误码并由前端映射中文提示：`PLUGIN_CLI_NOT_INSTALLED`、`PLUGIN_NEEDS_TERMINAL_CONFIRM`、`PLUGIN_IN_USE`、`PLUGIN_UPDATE_NEEDS_REINSTALL`（Antigravity 旧版数字目录 `-<数字>` 且来自市场）、`PLUGIN_UPDATE_UNSUPPORTED_SOURCE`（非市场来源 / 目录里查不到）、`PLUGIN_AUTH_REQUIRED`；登录命令表仅 `mcode` 为 `mcode login`，其余默认 `<cli> login`（见 `plugins/pluginErrors.ts`）。

## 5. 验证

- `cargo check -p buddy-switch-core --lib` / `-p buddy-switch-server` / `-p buddy-switch-rust` 通过；`cargo test -p buddy-switch-core --lib` 2835 通过、0 失败、10 忽略（含新增平台探测归类、令牌钥匙串清单隔离/迁移、插件错误码与 Antigravity 数字目录单测；补 Gitea 嵌套分组守卫后重跑 `agent_skill` 8 条通过）。
- `npx tsc --noEmit`、`npm run check:api`（routes=475 / call=475 / server=448 / invoke=494 / demoRead=169 / demoSimulatedWrite=35 / demoCase=205）、`npm run check:primary`、`node scripts/check-drawer-registry.cjs` 通过；插件/错误码单测 2 文件 8 条通过。
- `npx vitest run` 全量：221 文件 / 2150 条，2146 通过、2 跳过、2 条时序敏感用例（SessionReader 窗口化、ExternalLogin webview）在并行负载下超时，单独重跑均通过（30 条），与本轮改动无关。
