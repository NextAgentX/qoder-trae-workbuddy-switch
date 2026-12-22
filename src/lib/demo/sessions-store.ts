// 第四轮 B4 拆分：从 ./shared.ts 按域搬移（纯搬移，行为不变）。
// 导出名经 shared.ts re-export；域 barrel 与 screenshot-demo 导入路径不变。
import { atLocalTime } from "./_core-time";
import { demoString } from "./_core-format";
import type { AgentProjectGroup, AgentSessionMessage, AgentSessionMessagesPayload, AgentSessionMeta, AgentSessionsListPayload } from "../api/agent-sessions";
export const DEMO_AGENT_SESSIONS: AgentSessionMeta[] = [
  {
    providerId: "claude",
    sessionId: "8f3c2a1e-5b6d-4c7e-9a10-demo00000001",
    model: "claude-sonnet-4-5",
    title: "给 buddy-switch 增加用量统计 tab 的迁移方案",
    summary: "先对齐 cc-switch 的 usage_stats 口径，再决定扫描器注册表与定价覆盖怎么写。",
    projectDir: "D:\\_03_WorkBuddy\\workbuddy-switch",
    createdAt: atLocalTime(0, 10, 2),
    lastActiveAt: atLocalTime(0, 11, 26),
    sourcePath: "C:\\Users\\demo\\.claude\\projects\\D--workbuddy-switch\\8f3c2a1e-5b6d-4c7e-9a10-demo00000001.jsonl",
    resumeCommand: "claude --resume 8f3c2a1e-5b6d-4c7e-9a10-demo00000001",
    messageCount: 5,
    sizeBytes: 12_480,
  },
  {
    providerId: "codex",
    sessionId: "2b7d4e6f-1a3c-4f5e-8b9a-demo00000002",
    model: "gpt-5",
    title: "重构供应商台账与预设下拉",
    summary: "把 providers.json 的读改写串行化，并给抽屉加预设快速填充。",
    projectDir: "D:\\_03_WorkBuddy\\workbuddy-switch",
    createdAt: atLocalTime(0, 8, 40),
    lastActiveAt: atLocalTime(0, 9, 58),
    sourcePath: "C:\\Users\\demo\\.codex\\sessions\\2026\\12\\rollout-demo-2b7d4e6f-1a3c-4f5e-8b9a-demo00000002.jsonl",
    resumeCommand: "codex resume 2b7d4e6f-1a3c-4f5e-8b9a-demo00000002",
    messageCount: 5,
    sizeBytes: 204_931,
  },
  {
    providerId: "claude",
    sessionId: "c41e9a2b-7d3f-4a6c-b0e2-demo00000003",
    model: "claude-sonnet-4-5",
    title: "排查 pnpm build:demo 截图脚本超时",
    summary: "先看 dev server 是否已预热，再决定要不要延长等待时间。",
    projectDir: "D:\\_03_WorkBuddy\\workbuddy-switch",
    createdAt: atLocalTime(1, 13, 15),
    lastActiveAt: atLocalTime(1, 14, 2),
    sourcePath: "C:\\Users\\demo\\.claude\\projects\\D--workbuddy-switch\\c41e9a2b-7d3f-4a6c-b0e2-demo00000003.jsonl",
    resumeCommand: "claude --resume c41e9a2b-7d3f-4a6c-b0e2-demo00000003",
    messageCount: 5,
    sizeBytes: 88_204,
  },
  {
    providerId: "codex",
    sessionId: "d95a1f30-6c2b-4e7d-a3f4-demo00000004",
    model: "gpt-5",
    title: "为 Agent 绑定补充 drift 校验",
    summary: "复用 agent_wiring 的回读校验结果，映射到 applied / drift / missing / error 四种状态。",
    projectDir: "D:\\_03_WorkBuddy\\workbuddy-switch",
    createdAt: atLocalTime(2, 9, 10),
    lastActiveAt: atLocalTime(2, 10, 44),
    sourcePath: "C:\\Users\\demo\\.codex\\sessions\\2026\\12\\rollout-demo-d95a1f30-6c2b-4e7d-a3f4-demo00000004.jsonl",
    resumeCommand: "codex resume d95a1f30-6c2b-4e7d-a3f4-demo00000004",
    messageCount: 5,
    sizeBytes: 1_042_773,
  },
  {
    providerId: "claude",
    sessionId: "e6f2b7c4-8d1a-4b3c-9e5f-demo00000005",
    model: "claude-sonnet-4-5",
    title: "设计 v12 原型：会话管理双栏 + 四 tab 对齐",
    summary: "在 v11 页面上加层实现，冻结 v11 不动，校验脚本继承 76 项再追加。",
    projectDir: "D:\\_03_WorkBuddy\\workbuddy-switch",
    createdAt: atLocalTime(4, 15, 20),
    lastActiveAt: atLocalTime(4, 17, 5),
    sourcePath: "C:\\Users\\demo\\.claude\\projects\\D--workbuddy-switch\\e6f2b7c4-8d1a-4b3c-9e5f-demo00000005.jsonl",
    resumeCommand: "claude --resume e6f2b7c4-8d1a-4b3c-9e5f-demo00000005",
    messageCount: 5,
    sizeBytes: 35_619,
  },
  {
    providerId: "kimi",
    sessionId: "f7a3c8d5-9e2b-4c6a-8d10-demo00000006",
    model: "kimi-k2",
    title: "对齐 Kimi Code 会话扫描与分支续读",
    summary: "按 wire.jsonl 事件流投影用户 / 助手 / 工具块，state.json 补工作目录与时间。",
    projectDir: "D:\\_03_WorkBuddy\\workbuddy-switch",
    createdAt: atLocalTime(5, 10, 5),
    lastActiveAt: atLocalTime(5, 11, 48),
    sourcePath:
      "C:\\Users\\demo\\.kimi-code\\sessions\\ws\\f7a3c8d5-9e2b-4c6a-8d10-demo00000006\\agents\\main\\wire.jsonl",
    messageCount: 5,
    sizeBytes: 15_320,
  },
  {
    providerId: "mcode",
    sessionId: "a8b4d9e6-1f3c-4a5b-9c2e-demo00000007",
    model: "MiniMax-M2",
    title: "MCode 运行时会话清单与展示消息读取",
    summary: "共享 runtime-state.sqlite 内按可见根会话过滤，展示行仅投影文本。",
    projectDir: "D:\\_03_WorkBuddy\\workbuddy-switch",
    createdAt: atLocalTime(6, 14, 30),
    lastActiveAt: atLocalTime(6, 15, 12),
    sourcePath: "C:\\Users\\demo\\.minimax\\v2\\sqlite\\runtime-state.sqlite",
    resumeCommand: "mcode --session a8b4d9e6-1f3c-4a5b-9c2e-demo00000007",
    messageCount: 5,
    sizeBytes: 42_110,
  },
];

/** Agent 会话演示：单会话的消息脚本（5 条：user → assistant(thinking+text) → tool_call → tool_result → assistant）。 */
export function demoAgentSessionMessages(session: AgentSessionMeta): AgentSessionMessage[] {
  const model = session.providerId === "codex" ? "gpt-5" : "claude-sonnet-4-5";
  const callId = `call_demo_${session.sessionId.slice(0, 8)}`;
  const base = session.createdAt ?? atLocalTime(0, 10, 0);
  const tool =
    session.providerId === "codex"
      ? { name: "shell", input: "rg -n \"gateway_providers_save\" src crates | head -20" }
      : { name: "Read", input: "src/v4/features/agent-binding/AgentBindingTab.tsx" };
  return [
    {
      role: "user",
      ts: base,
      id: `${session.sessionId}-m1`,
      turnId: "turn-1",
      content: session.title ?? "（无标题）",
      blocks: [{ type: "text", text: `帮我继续处理：${session.title ?? "（无标题）"}` }],
    },
    {
      role: "assistant",
      ts: base + 6_000,
      id: `${session.sessionId}-m2`,
      turnId: "turn-1",
      blocks: [
        { type: "thinking", text: "先看现有实现与契约，再决定改动点；不要动共享文件。" },
        { type: "text", text: session.summary ?? "已确认范围，开始读取相关文件。" },
      ],
      meta: { model, tokens: { inputTokens: 1820, outputTokens: 240 } },
    },
    {
      role: "assistant",
      ts: base + 12_000,
      id: `${session.sessionId}-m3`,
      turnId: "turn-1",
      blocks: [{ type: "tool_call", id: callId, name: tool.name, input: tool.input }],
    },
    {
      role: "tool",
      ts: base + 15_000,
      id: `${session.sessionId}-m4`,
      turnId: "turn-1",
      blocks: [
        {
          type: "tool_result",
          callId,
          text: "src/lib/api/providers.ts:52:export function listGatewayProviders() {\n  return call<GatewayProvidersPayload>(\"gateway_providers_list\", { payload: {} });\n}",
          isError: false,
        },
      ],
    },
    {
      role: "assistant",
      ts: base + 22_000,
      id: `${session.sessionId}-m5`,
      turnId: "turn-1",
      blocks: [
        {
          type: "text",
          text: `已完成：${session.title ?? "任务"}。改动已落盘，并通过 tsc 与 vitest 校验。`,
        },
      ],
      meta: { model, tokens: { inputTokens: 2640, outputTokens: 512 } },
    },
  ];
}

/** 平台（WorkBuddy 客户端）演示会话：与 Agent 会话按项目归并进跨账本分组。 */
const DEMO_PLATFORM_SESSIONS: AgentSessionMeta[] = [
  {
    providerId: "workbuddy",
    sessionId: "wb-demo-1",
    title: "平台侧：会话迁移方案评审",
    projectDir: "D:\\_03_WorkBuddy\\workbuddy-switch",
    lastActiveAt: atLocalTime(0, 11, 30),
    sourcePath: "workbuddy://sessions/wb-demo-1",
  },
  {
    providerId: "workbuddy",
    sessionId: "wb-demo-2",
    title: "平台侧：另一项目的会话",
    projectDir: "D:\\_03_WorkBuddy\\other-project",
    lastActiveAt: atLocalTime(3, 16, 5),
    sourcePath: "workbuddy://sessions/wb-demo-2",
  },
];

export function demoAgentSessionsPayload(): AgentSessionsListPayload {
  const sessions = [...DEMO_AGENT_SESSIONS].sort(
    (a, b) => (b.lastActiveAt ?? 0) - (a.lastActiveAt ?? 0),
  );
  const claudeCount = sessions.filter((s) => s.providerId === "claude").length;
  const codexCount = sessions.filter((s) => s.providerId === "codex").length;
  const kimiCount = sessions.filter((s) => s.providerId === "kimi").length;
  const mcodeCount = sessions.filter((s) => s.providerId === "mcode").length;

  // 跨账本分组（与 core `merge_project_groups` 口径一致）：平台会话 × Agent 会话按项目归并。
  const mainDir = "D:\\_03_WorkBuddy\\workbuddy-switch";
  const mainAgents = sessions.filter((s) => s.projectDir === mainDir);
  const mainPlatform = DEMO_PLATFORM_SESSIONS.filter((s) => s.projectDir === mainDir);
  const otherPlatform = DEMO_PLATFORM_SESSIONS.filter((s) => s.projectDir !== mainDir);
  const projectGroups: AgentProjectGroup[] = [
    {
      projectKey: mainDir.toLowerCase().replace(/\\/g, "/"),
      projectDir: mainDir,
      platformSessions: mainPlatform,
      agentSessions: mainAgents,
      counts: {
        platform: mainPlatform.length,
        agent: mainAgents.length,
        total: mainPlatform.length + mainAgents.length,
      },
      lastActiveAt: Math.max(
        ...mainAgents.map((s) => s.lastActiveAt ?? 0),
        ...mainPlatform.map((s) => s.lastActiveAt ?? 0),
      ),
      providers: [...new Set(mainAgents.map((s) => s.providerId))],
      continuity: { resumeable: mainAgents.some((s) => s.resumeCommand != null), platformOnly: false },
    },
    ...otherPlatform.map((session) => ({
      projectKey: (session.projectDir ?? "").toLowerCase().replace(/\\/g, "/"),
      projectDir: session.projectDir ?? "",
      platformSessions: [session],
      agentSessions: [],
      counts: { platform: 1, agent: 0, total: 1 },
      lastActiveAt: session.lastActiveAt ?? 0,
      providers: [],
      continuity: { resumeable: false, platformOnly: true },
    })),
  ];

  return {
    sessions,
    providers: [
      { providerId: "claude", label: "Claude Code", count: claudeCount },
      { providerId: "codex", label: "Codex", count: codexCount },
      { providerId: "kimi", label: "Kimi Code", count: kimiCount },
      { providerId: "mcode", label: "MCode", count: mcodeCount },
    ],
    projectGroups,
  };
}

export function demoAgentSessionMessagesPayload(payload: Record<string, unknown>): AgentSessionMessagesPayload {
  const sourcePath = demoString(payload.sourcePath);
  const providerId = demoString(payload.providerId);
  const session =
    DEMO_AGENT_SESSIONS.find((item) => item.sourcePath === sourcePath) ??
    DEMO_AGENT_SESSIONS.find((item) => item.providerId === providerId) ??
    DEMO_AGENT_SESSIONS[0];
  return {
    messages: demoAgentSessionMessages(session),
    meta: {
      providerId: session.providerId,
      sessionId: session.sessionId,
      title: session.title,
      projectDir: session.projectDir,
    },
  };
}

/** 供应商演示：台账 5 条（4 启用 + 1 停用；含明文演示 key，前端自行掩码）+ 预设代表条目。 */
