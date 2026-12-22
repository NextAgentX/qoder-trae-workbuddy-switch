import { describe, expect, it } from "vitest";

import type { AgentSessionMeta } from "@/lib/api/agent-sessions";
import {
  ALL_PROVIDERS,
  buildProviderCounts,
  filterSessions,
  groupSessionsByProvider,
  matchesSessionQuery,
  sortSessionsByRecent,
  tokenizeQuery,
} from "../filter";

function session(overrides: Partial<AgentSessionMeta>): AgentSessionMeta {
  return { providerId: "claude", sessionId: "s1", ...overrides };
}

const SESSIONS: AgentSessionMeta[] = [
  session({
    sessionId: "a",
    title: "修复登录 bug",
    projectDir: "/proj/login",
    lastActiveAt: 1_000,
    createdAt: 900,
  }),
  session({
    providerId: "codex",
    sessionId: "b",
    title: "写排序函数",
    projectDir: "/proj/sort",
    sourcePath: "/home/u/.codex/sessions/b.jsonl",
    lastActiveAt: 2_000,
  }),
  session({
    providerId: "claude",
    sessionId: "c",
    title: "重构会话模块",
    summary: "涉及 session manager",
    sourcePath: "C:\\Users\\u\\.claude\\projects\\x\\c.jsonl",
    lastActiveAt: 3_000,
  }),
];

describe("agent-sessions filter", () => {
  it("tokenizeQuery 小写化并按空白分词", () => {
    expect(tokenizeQuery("  Hello   World ")).toEqual(["hello", "world"]);
    expect(tokenizeQuery("")).toEqual([]);
  });

  it("matchesSessionQuery 多 token 为 AND，跨标题/项目/路径/sessionId 匹配", () => {
    const target = SESSIONS[2];
    expect(matchesSessionQuery(target, ["重构"])).toBe(true);
    expect(matchesSessionQuery(target, ["session", "manager"])).toBe(true);
    expect(matchesSessionQuery(target, ["c.jsonl"])).toBe(true);
    expect(matchesSessionQuery(target, ["sess"])).toBe(true);
    expect(matchesSessionQuery(target, ["不存在"])).toBe(false);
    expect(matchesSessionQuery(target, [])).toBe(true);
  });

  it("filterSessions 同时按 provider 与查询过滤", () => {
    expect(filterSessions(SESSIONS, "", ALL_PROVIDERS)).toHaveLength(3);
    expect(filterSessions(SESSIONS, "", "codex")).toHaveLength(1);
    expect(filterSessions(SESSIONS, "登录", ALL_PROVIDERS)).toHaveLength(1);
    // 多 token AND：标题 + 路径
    expect(filterSessions(SESSIONS, "claude c.jsonl", ALL_PROVIDERS)).toHaveLength(1);
    // provider 与查询叠加
    expect(filterSessions(SESSIONS, "排序", "claude")).toHaveLength(0);
    expect(filterSessions(SESSIONS, "排序", "codex")).toHaveLength(1);
  });

  it("sortSessionsByRecent 按 lastActiveAt 倒序，缺失回退 createdAt", () => {
    const sorted = sortSessionsByRecent(SESSIONS);
    expect(sorted.map((s) => s.sessionId)).toEqual(["c", "b", "a"]);
    // 不改原数组
    expect(SESSIONS[0].sessionId).toBe("a");
  });

  it("buildProviderCounts 以前端 sessions 计数，保留后端零计数 provider 与 label", () => {
    const counts = buildProviderCounts(SESSIONS, [
      { providerId: "claude", label: "Claude Code", count: 2 },
      { providerId: "codex", label: "Codex", count: 1 },
      { providerId: "gemini", label: "Gemini", count: 0 },
    ]);
    expect(counts).toEqual([
      { providerId: "claude", label: "Claude Code", count: 2 },
      { providerId: "codex", label: "Codex", count: 1 },
      { providerId: "gemini", label: "Gemini", count: 0 },
    ]);
    // 后端未登记的 provider 也能兜底；第五轮契约 §5：opencode 走 registry 专属标签
    const extra = buildProviderCounts([session({ providerId: "opencode", sessionId: "z" })], []);
    expect(extra[0]).toMatchObject({ providerId: "opencode", label: "OpenCode", count: 1 });
  });

  it("第四轮：gemini / antigravity 无后端 label 时筛选 chip 与分组头走 registry 专属标签", () => {
    const counts = buildProviderCounts(
      [
        session({ providerId: "gemini", sessionId: "g1" }),
        session({ providerId: "antigravity", sessionId: "a1" }),
      ],
      [],
    );
    expect(counts.map((c) => [c.providerId, c.label])).toEqual([
      ["gemini", "Gemini CLI"],
      ["antigravity", "Antigravity"],
    ]);

    const groups = groupSessionsByProvider(
      [session({ providerId: "gemini", sessionId: "g1" })],
      [],
    );
    expect(groups[0]?.label).toBe("Gemini CLI");
  });

  it("groupSessionsByProvider 分组且组内按时间倒序，组顺序沿用后端注册表", () => {
    const groups = groupSessionsByProvider(SESSIONS, [
      { providerId: "codex", label: "Codex" },
      { providerId: "claude", label: "Claude Code" },
    ]);
    expect(groups.map((g) => g.providerId)).toEqual(["codex", "claude"]);
    const claudeGroup = groups.find((g) => g.providerId === "claude");
    expect(claudeGroup?.sessions.map((s) => s.sessionId)).toEqual(["c", "a"]);
    expect(claudeGroup?.label).toBe("Claude Code");
  });
});
