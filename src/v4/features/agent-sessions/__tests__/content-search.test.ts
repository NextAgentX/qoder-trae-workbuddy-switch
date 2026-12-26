// @vitest-environment node
import { describe, expect, it } from "vitest";
import {
  buildContentSearchRequest,
  contentSearchEmptyText,
  contentSearchSummary,
  contentHitKey,
  findSessionForHit,
  snippetPreview,
} from "../content-search";
import { ALL_PROVIDERS } from "../filter";
import type { AgentSessionContentHit, AgentSessionMeta } from "@/lib/api/agent-sessions";

function hit(overrides: Partial<AgentSessionContentHit> = {}): AgentSessionContentHit {
  return {
    providerId: "claude",
    sessionId: "sess-1",
    title: "Claude 会话",
    sourcePath: "C:/home/.claude/projects/p/sess-1.jsonl",
    matchCount: 2,
    snippets: [{ role: "user", text: "请处理 marker" }],
    ...overrides,
  };
}

describe("buildContentSearchRequest", () => {
  it("空 query 返回 null，不发空请求", () => {
    expect(buildContentSearchRequest("   ", ALL_PROVIDERS)).toBeNull();
  });

  it("全部 provider 时不下发 providerIds", () => {
    expect(buildContentSearchRequest("marker", ALL_PROVIDERS)).toEqual({ query: "marker" });
  });

  it("选中具体 provider 时收敛为 providerIds 单元素数组", () => {
    expect(buildContentSearchRequest("marker", "codex")).toEqual({
      query: "marker",
      providerIds: ["codex"],
    });
  });

  it("trim 首尾空白", () => {
    expect(buildContentSearchRequest("  marker  ", ALL_PROVIDERS)).toEqual({ query: "marker" });
  });
});

describe("findSessionForHit", () => {
  const sessions: AgentSessionMeta[] = [
    { providerId: "claude", sessionId: "sess-1", sourcePath: "C:/a/sess-1.jsonl" },
    { providerId: "codex", sessionId: "sess-2", sourcePath: "C:/b/sess-2.jsonl" },
  ];

  it("按 providerId + sessionId 命中", () => {
    expect(findSessionForHit(hit(), sessions)?.sessionId).toBe("sess-1");
  });

  it("sessionId 不一致但 sourcePath 一致时也能命中", () => {
    const h = hit({ sessionId: "other-id", sourcePath: "C:/b/sess-2.jsonl", providerId: "codex" });
    expect(findSessionForHit(h, sessions)?.sessionId).toBe("sess-2");
  });

  it("provider 不同即使 sessionId 相同也不串会话", () => {
    const h = hit({ providerId: "codex", sessionId: "sess-1" });
    expect(findSessionForHit(h, sessions)).toBeNull();
  });

  it("列表中不存在时返回 null（调用方走最小 meta 兜底）", () => {
    expect(findSessionForHit(hit({ sessionId: "missing" }), sessions)).toBeNull();
  });
});

describe("snippetPreview", () => {
  it("折叠连续空白并截断到上限", () => {
    const text = "a".repeat(300);
    const preview = snippetPreview(text, 100);
    expect(preview).toHaveLength(101); // 100 字符 + 省略号
    expect(preview.endsWith("…")).toBe(true);
  });

  it("短文本原样返回（折叠空白）", () => {
    expect(snippetPreview("hello\n  world\t", 180)).toBe("hello world");
  });
});

describe("contentSearchEmptyText", () => {
  it("包含关键词与扫描文件数，且不伪造命中", () => {
    const text = contentSearchEmptyText("zzq", 7);
    expect(text).toContain("zzq");
    expect(text).toContain("7");
    expect(text).toContain("未在会话正文中找到");
  });

  it("未输入时给出操作提示", () => {
    expect(contentSearchEmptyText("", 0)).toContain("请输入正文关键词");
  });
});

describe("contentHitKey", () => {
  it("优先用 sourcePath，缺失时回退 sessionId", () => {
    expect(contentHitKey(hit())).toBe("claude::C:/home/.claude/projects/p/sess-1.jsonl");
    expect(contentHitKey(hit({ sourcePath: undefined }))).toBe("claude::sess-1");
  });
});

describe("contentSearchSummary", () => {
  it("hits>0 时返回会话数 N 与各 hit.matchCount 之和 M", () => {
    const payload = {
      query: "marker",
      total: 2,
      scannedFiles: 3,
      hits: [
        hit({ sessionId: "s1", matchCount: 2 }),
        hit({ sessionId: "s2", matchCount: 3 }),
      ],
    };
    expect(contentSearchSummary(payload)).toEqual({ sessions: 2, matches: 5 });
  });

  it("null payload 或空 hits 返回 null（组件据此不渲染汇总）", () => {
    expect(contentSearchSummary(null)).toBeNull();
    expect(
      contentSearchSummary({ query: "x", total: 0, scannedFiles: 0, hits: [] }),
    ).toBeNull();
  });

  it("matchCount 缺失 / 非有限数时按 0 计入，不产生 NaN", () => {
    const payload = {
      query: "marker",
      total: 1,
      scannedFiles: 1,
      hits: [
        hit({ sessionId: "s1", matchCount: undefined as unknown as number }),
        hit({ sessionId: "s2", matchCount: Number.NaN }),
        hit({ sessionId: "s3", matchCount: 4 }),
      ],
    };
    expect(contentSearchSummary(payload)).toEqual({ sessions: 3, matches: 4 });
  });
});
