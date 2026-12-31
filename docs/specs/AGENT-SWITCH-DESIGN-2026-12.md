# 换 Agent 继续 · 设计稿（C3）

> 状态：**S1 / S2 / S3 已落地**（2026-12-27）· 对应 [`FUSION-PLAN-2026-12.md`](FUSION-PLAN-2026-12.md) Wave C · C3。
> S1（预览 + 复制引导 prompt / 保存 `.md`）在 `src/v4/features/agent-sessions/cc-reader/agent-switch.ts` + `AgentSwitchDialog.tsx`；
> S2（目标 Agent 选择 + 新会话打开）在 `agent_sessions.rs`（`open_target_command` / `SESSION_OPEN_TARGETS` + 黄金文件 `tests/golden/session-open-targets.json`）、Tauri `agent_sessions_resume_terminal`（`targetProviderId` 新模式，回传 `mode/cwd`）、`agent-switch-targets.ts` + 对话框目标选择区；
> S3 结论：**逐 Agent 核对无公开「导入为原生会话」接口**，能力表 `SESSION_IMPORT_TARGETS` / `IMPORTABLE_SWITCH_TARGETS` 均为空，UI 只展示说明、不提供假控件，也绝不写目标 Agent 私有会话目录。

## 1. 目标与非目标

**目标**：用户在一个 Agent（Claude Code / Codex / Gemini / Kimi / …）里聊到一半，想把**同一段上下文**换到另一个 Agent 继续，而不是从头复述。

**非目标**：

- 不解析、伪造或改写任何厂商的私有会话文件（`~/.claude/projects/*.jsonl`、Codex rollouts、Gemini 会话库等）。
- 不承诺"目标 Agent 里出现一条原生历史会话"；目标是**上下文可继续**，不是会话文件互转。
- 不做跨厂商会话同步（双写 / 镜像）。

## 2. 为什么不做"格式直转"

| 维度 | 现实差异 |
|:--|:--|
| 消息结构 | Claude 的 `content[]` 块、Codex 的 `response_item`、Gemini 的 `parts[]` 字段名与语义各不相同 |
| 工具调用 | 同名工具的参数 schema、`tool_use_id` 生命周期、并行调用顺序没有统一表示 |
| 思考 / 推理 | 部分厂商有 `thinking` / `reasoning` 字段，部分没有；回填会污染新会话 |
| 用量 | 每家的 token / cache 口径不同，转过去也无法还原 |

结论：直转需要为每对 Agent 维护双向映射，且一旦厂商改格式就会**静默损坏用户历史**；成本与风险都不成立。

## 3. 推荐方案：归一化转录导出 + 新会话引导

### 3.1 流程

1. 用户在会话详情点「换 Agent 继续」。
2. 选择目标 Agent（只列本机已接入 / 可启动的 Agent）。
3. 预览导出：轮数、消息数、估算 token、**丢失项清单**（工具调用参数、思维链、附件、图片）。
4. 三种落地方式（按可用性逐级）：
   - **复制引导 prompt**（默认，全平台可用）：把归一化转录作为一段 Markdown，加一句「以下是我在另一个助手里的对话，请接续」；
   - **保存 `.md`**：复用现有 `transcriptToMarkdown` 导出，用户自行在新 Agent 里引用；
   - **打开目标 Agent**：仅对已有可执行命令 / 深链的 Agent 提供（复用 `resumeCommand` 的构造口径，但**新建**而不是 `--resume` 源会话）。
5. 完成后提示「已在新 Agent 中开始新会话；原会话未被修改」。

### 3.2 归一化映射（只读）

| 源数据（reader 已有） | 导出形态 | 丢失 / 降级 |
|:--|:--|:--|
| 用户 / 助手文本 | 原文段落 | 无 |
| 工具调用 + 结果 | 折叠代码块（`tool: name` + 截断预览 + `exitCode`） | 参数完整性与二进制结果 |
| 思考 / reasoning | 默认**不导出**（避免污染），勾选后作为引用块 | 厂商私有语义 |
| 图片 / 附件 | 只写文件名 + 路径 | 内容不随导出迁移 |
| 用量 / 模型 | 头部元信息（模型、时间、token 汇总） | 仅作参考，不冒充目标会话用量 |

### 3.3 合规与隐私

- 只**读**源会话文件；不写回、不改名、不删除。
- 导出内容含正文：必须先预览再复制 / 保存；不自动上传、不进网关日志、不落 `providers` / `app_prefs`。
- 目标 Agent 的启动只使用其公开 CLI / 深链；不注入其会话库。
- 对明确禁止程序化启动的 Agent（如 agy 类合规阻断）**不提供**「打开」按钮，只给复制 / 保存。

## 4. 分期

| 阶段 | 内容 | 依赖 | 验收 |
|:--|:--|:--|:--|
| S1 | 详情入口 + 预览 + 复制引导 prompt / 保存 `.md` | 现有 reader `transcriptToMarkdown` | 预览计数与丢失项准确；原会话字节不变；无网络请求 |
| S2 | 目标 Agent 选择器 + 打开方式（命令 / 深链） | 各 Agent 启动命令注册表 | 只对可启动 Agent 显示；失败有可读原因；不 `--resume` 源会话 |
| S3 | 可选「导入为新会话」（逐 Agent 验证） | 目标 Agent 是否提供公开导入 API | 仅对验证通过的 Agent开放；默认关 |

**实施结果（2026-12-27）**：S1 / S2 / S3 全部完成，无挂起项。

- **S2 打开目标 Agent**：core 新增 `SESSION_OPEN_TARGETS`（11 个公开 CLI 可启动 Agent：claude / codex / gemini / opencode / kimi / codebuddy / copilot / pi / omp / grokbuild→`grok` / mcode；`agy`/`zcode`/`dsh` 等无公开命令者不在表内）与 `open_target_command(provider_id, home)`；`resume_terminal_plan` 在 `targetProviderId` 非空时进入**新会话模式**，只回传目标 CLI 的新会话启动命令与可选 `cwd`（由源会话扫描元数据 `projectDir` 推导，绝不 `--resume` 源会话）；前端命令注册表与 `tests/golden/session-open-targets.json` 逐项对拍；Tauri 复用既有 `agent_sessions_resume_terminal`，成功后回传 `mode / cwd / targetProviderId`，失败给出可读原因。
- **S3 可选导入**：逐 Agent 核对后**没有任何目标 Agent 提供公开「导入为原生会话」接口**；能力表 `SESSION_IMPORT_TARGETS`（Rust）与 `IMPORTABLE_SWITCH_TARGETS`（TS）均为空，UI 仅显示说明文字，不渲染导入按钮、不写目标 Agent 私有会话目录。

## 5. 风险与未决问题

- **上下文长度**：长会话归一化后可能超出目标模型窗口 ⇒ 预览阶段给出 token 估算与截断策略（保留最近 N 轮 + 摘要）。
- **工具语义丢失**：目标 Agent 没有同名工具时，导出只作为文本上下文，不承诺可重放工具调用。
- **目标 Agent 启动副作用**（工作目录、登录态）：S2 需要逐 Agent 验证，默认只复制命令由用户执行。
- **是否允许 S3 导入**：取决于各厂商是否提供公开导入接口；无公开接口一律不做。

## 6. 与现有能力的关系

- 复用：reader 的 turns 折叠、`transcriptToMarkdown`、`resumeCommand` 构造、可删除性 / 来源判定。
- 不新增后端命令：S1 纯前端；S2 如需启动进程，复用既有 `agent_sessions_resume_terminal` 的宿主能力，但语义改成「新会话」。
- C1（每会话用量）与 C4（网关对话）可作为导出头部元信息的数据源。
