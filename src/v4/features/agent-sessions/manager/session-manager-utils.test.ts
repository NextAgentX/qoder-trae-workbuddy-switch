// 工作流 B · 会话管理纯逻辑单测：搜索分词 / 会话键 / 标题 / 归档 / 可删除 /
// 相对时间 / 时间与项目分组 / 高亮区间 / reader 转换（turns / 大纲 / 最终回复 / 跳转）。
import { describe, expect, it } from "vitest";
import type { AgentSessionMeta } from "@/lib/api/agent-sessions";
import type { NormalizedMessage } from "../blocks";
import {
  APP_DISPLAY_NAME,
  SESSION_APP_IDS,
  buildOutline,
  buildTurns,
  canDeleteSession,
  findFinalReply,
  findMessageIndexByText,
  findTextMatches,
  formatMessageTime,
  formatRelativeTime,
  formatSessionTitle,
  formatShortDateTime,
  getSessionKey,
  groupSessionsByProject,
  groupSessionsByTime,
  isArchivedSession,
  sessionMatchesQuery,
  shortenHomePath,
  timeBucketOf,
  tokenizeQuery,
} from "./session-manager-utils";

function meta(partial: Partial<AgentSessionMeta>): AgentSessionMeta {
  return { providerId: "claude", sessionId: "s1", ...partial };
}

describe("session-manager-utils · 应用清单", () => {
  it("包含 cc-switch 的 18 个应用且都有中文名", () => {
    expect(SESSION_APP_IDS).toHaveLength(18);
    for (const id of SESSION_APP_IDS) {
      expect(APP_DISPLAY_NAME[id]).toBeTruthy();
    }
  });
});

describe("session-manager-utils · 会话键与标题", () => {
  it("getSessionKey 组合 provider/sessionId/sourcePath", () => {
    expect(getSessionKey(meta({ sourcePath: "/a/b.jsonl" }))).toBe("claude:s1:/a/b.jsonl");
    expect(getSessionKey(meta({}))).toBe("claude:s1:");
  });

  it("formatSessionTitle 优先级 title > 项目目录名 > sessionId 前 8 位", () => {
    expect(formatSessionTitle(meta({ title: "  我的会话  " }))).toBe("我的会话");
    expect(formatSessionTitle(meta({ title: "", projectDir: "/Users/x/MyProject" }))).toBe("MyProject");
    expect(formatSessionTitle(meta({ projectDir: "C:\\work\\demo", sessionId: "abcdef123456" }))).toBe("demo");
    expect(formatSessionTitle(meta({ sessionId: "abcdef123456" }))).toBe("abcdef12");
  });
});

describe("session-manager-utils · 归档与可删除", () => {
  it("仅 codex/grokbuild 的 archived_sessions 路径判定为归档", () => {
    expect(isArchivedSession(meta({ providerId: "codex", sourcePath: "/home/u/.codex/archived_sessions/a.jsonl" }))).toBe(true);
    expect(isArchivedSession(meta({ providerId: "grokbuild", sourcePath: "C:\\Users\\u\\.grok\\archived_sessions\\x.json" }))).toBe(true);
    expect(isArchivedSession(meta({ providerId: "codex", sourcePath: "/home/u/.codex/sessions/2026/12/23/a.jsonl" }))).toBe(false);
    expect(isArchivedSession(meta({ providerId: "claude", sourcePath: "/home/u/.claude/projects/a.jsonl" }))).toBe(false);
  });

  it("canDeleteSession 要求有源路径且不在后端安全拒绝清单", () => {
    expect(canDeleteSession(meta({ sourcePath: "/a.jsonl" }))).toBe(true);
    expect(canDeleteSession(meta({ sourcePath: "" }))).toBe(false);
    expect(canDeleteSession(meta({ sourcePath: undefined }))).toBe(false);
    // 本仓 format.ts 安全口径：copilot/mcode/opencode 等由专用处理器或原生管理
    expect(canDeleteSession(meta({ providerId: "copilot", sourcePath: "/a.jsonl" }))).toBe(false);
    expect(canDeleteSession(meta({ providerId: "opencode", sourcePath: "/a.db" }))).toBe(false);
    expect(canDeleteSession(meta({ providerId: "claude", sourcePath: "/a.jsonl" }))).toBe(true);
  });
});

describe("session-manager-utils · 搜索分词与匹配", () => {
  it("tokenizeQuery 按空白/中英文标点切分并小写", () => {
    expect(tokenizeQuery("  Hello  World，foo、bar;baz ")).toEqual(["hello", "world", "foo", "bar", "baz"]);
    expect(tokenizeQuery("")).toEqual([]);
  });

  it("sessionMatchesQuery 多词 AND，命中标题/项目/路径/模型", () => {
    const s = meta({ title: "修复登录", projectDir: "/work/auth-service", model: "claude-sonnet" });
    expect(sessionMatchesQuery(s, ["登录"])).toBe(true);
    expect(sessionMatchesQuery(s, ["auth", "service"])).toBe(true);
    expect(sessionMatchesQuery(s, ["claude", "sonnet"])).toBe(true);
    expect(sessionMatchesQuery(s, ["登录", "不存在"])).toBe(false);
    expect(sessionMatchesQuery(s, [])).toBe(true);
  });

  it("findTextMatches 返回所有大小写不敏感区间", () => {
    const ranges = findTextMatches("Hello hello HELLO", "hello");
    expect(ranges).toHaveLength(3);
    expect(ranges[0]).toEqual({ start: 0, end: 5 });
    expect(findTextMatches("abc", "zzz")).toEqual([]);
    expect(findTextMatches("abc", "")).toEqual([]);
  });
});

describe("session-manager-utils · 时间格式化与分组", () => {
  const now = new Date(2026, 11, 23, 12, 0, 0).getTime(); // 本地 2026-12-23 周三 12:00

  it("formatRelativeTime 中文相对时间", () => {
    expect(formatRelativeTime(now - 10_000, now)).toBe("刚刚");
    expect(formatRelativeTime(now - 5 * 60_000, now)).toBe("5 分钟前");
    expect(formatRelativeTime(now - 3 * 3600_000, now)).toBe("3 小时前");
    expect(formatRelativeTime(now - 26 * 3600_000, now)).toBe("昨天");
    expect(formatRelativeTime(now - 3 * 86400_000, now)).toBe("3 天前");
    expect(formatRelativeTime(now - 400 * 86400_000, now)).toMatch(/^\d{4}-\d{2}-\d{2}$/);
    expect(formatRelativeTime(0, now)).toBe("");
  });

  it("formatShortDateTime / formatMessageTime", () => {
    expect(formatShortDateTime(new Date(2026, 11, 23, 9, 5, 0).getTime())).toBe("12-23 09:05");
    expect(formatMessageTime(new Date(2026, 11, 23, 9, 5, 7).getTime())).toBe("09:05:07");
  });

  it("timeBucketOf 五桶", () => {
    expect(timeBucketOf(new Date(2026, 11, 23, 10, 0).getTime(), now)).toBe("today");
    expect(timeBucketOf(new Date(2026, 11, 22, 10, 0).getTime(), now)).toBe("yesterday");
    expect(timeBucketOf(new Date(2026, 11, 21, 10, 0).getTime(), now)).toBe("thisWeek"); // 周一
    expect(timeBucketOf(new Date(2026, 11, 1, 10, 0).getTime(), now)).toBe("thisMonth");
    expect(timeBucketOf(new Date(2026, 10, 15, 10, 0).getTime(), now)).toBe("earlier");
  });

  it("groupSessionsByTime 按桶聚合且组内倒序", () => {
    const sessions = [
      meta({ sessionId: "old", lastActiveAt: now - 400 * 86400_000 }),
      meta({ sessionId: "new", lastActiveAt: now - 60_000 }),
      meta({ sessionId: "mid", lastActiveAt: now - 2 * 3600_000 }),
    ];
    const groups = groupSessionsByTime(sessions, now);
    expect(groups.map((g) => g.bucket)).toEqual(["today", "earlier"]);
    expect(groups[0].sessions.map((s) => s.sessionId)).toEqual(["new", "mid"]);
  });

  it("groupSessionsByProject 按目录名归并，缺目录走未知 / codex 兜底", () => {
    const sessions = [
      meta({ sessionId: "a", projectDir: "/work/auth" }),
      meta({ sessionId: "b", projectDir: "/work/auth" }),
      meta({ sessionId: "c", providerId: "codex", sourcePath: "/home/u/.codex/sessions/2026/12/23/rollout-x.jsonl" }),
      meta({ sessionId: "d", providerId: "claude" }),
    ];
    const groups = groupSessionsByProject(sessions);
    const auth = groups.find((g) => g.label === "auth");
    expect(auth?.sessions.map((s) => s.sessionId).sort()).toEqual(["a", "b"]);
    const codexGroup = groups.find((g) => g.key === "codex:unknown");
    expect(codexGroup?.sessions.map((s) => s.sessionId)).toEqual(["c"]);
    const unknown = groups.find((g) => g.key === "unknown");
    expect(unknown?.sessions.map((s) => s.sessionId)).toEqual(["d"]);
  });

  it("shortenHomePath 折叠主目录", () => {
    expect(shortenHomePath("C:\\Users\\Jackey\\.claude\\projects\\a.jsonl", "C:\\Users\\Jackey")).toBe("~/.claude/projects/a.jsonl");
    expect(shortenHomePath("/home/u/.claude/a.jsonl", "/home/u")).toBe("~/.claude/a.jsonl");
    expect(shortenHomePath("/other/a.jsonl", "/home/u")).toBe("/other/a.jsonl");
  });
});

describe("session-manager-utils · reader 转换", () => {
  function msg(role: string, text: string): NormalizedMessage {
    return { role, blocks: [{ kind: "text", text }] } as unknown as NormalizedMessage;
  }

  it("buildTurns 每条 user 开启一轮，后续 assistant/tool 归入", () => {
    const messages = [
      msg("assistant", "前置回复"),
      msg("user", "第一个问题"),
      msg("assistant", "回答一"),
      msg("tool", "工具结果"),
      msg("user", "第二个问题"),
      msg("assistant", "回答二"),
    ];
    const turns = buildTurns(messages);
    expect(turns).toHaveLength(3);
    expect(turns[0].userText).toBe("");
    expect(turns[0].assistantText).toBe("前置回复");
    expect(turns[1].userText).toBe("第一个问题");
    expect(turns[1].messageIndices).toEqual([1, 2, 3]);
    expect(turns[2].userText).toBe("第二个问题");
  });

  it("buildOutline 抽取 assistant 标题层级", () => {
    const messages = [
      msg("user", "q"),
      msg("assistant", "# 一级标题\n正文\n## 二级标题\n### 三级"),
    ];
    const outline = buildOutline(messages);
    expect(outline.map((o) => o.text)).toEqual(["一级标题", "二级标题", "三级"]);
    expect(outline.map((o) => o.level)).toEqual([1, 2, 3]);
    expect(outline[0].messageIndex).toBe(1);
  });

  it("findFinalReply 返回最后一条 assistant 正文", () => {
    const messages = [msg("user", "q"), msg("assistant", "先回答"), msg("assistant", "最终答案")];
    const final = findFinalReply(messages);
    expect(final?.text).toBe("最终答案");
    expect(findFinalReply([msg("user", "q")])).toBeNull();
  });

  it("findMessageIndexByText 尽力匹配片段所在消息", () => {
    const messages = [msg("user", "你好"), msg("assistant", "这是包含目标关键词的回答内容")];
    expect(findMessageIndexByText(messages, "目标关键词")).toBe(1);
    expect(findMessageIndexByText(messages, "不存在的片段xyz")).toBeNull();
    expect(findMessageIndexByText(messages, "")).toBeNull();
  });
});
