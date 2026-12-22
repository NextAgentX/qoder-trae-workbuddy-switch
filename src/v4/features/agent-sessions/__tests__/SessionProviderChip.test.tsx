// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render } from "@testing-library/react";

import { SessionListPane } from "../SessionListPane";

afterEach(() => cleanup());

const geminiSession = {
  providerId: "gemini",
  sessionId: "s-gemini-1",
  title: "Gemini 会话",
  lastActiveAt: Date.now(),
  sourcePath: "C:/gemini/sessions/s-gemini-1.jsonl",
  messageCount: 3,
};

const claudeSession = {
  providerId: "claude",
  sessionId: "s-claude-1",
  title: "Claude 会话",
  lastActiveAt: Date.now(),
  sourcePath: "C:/claude/projects/s-claude-1.jsonl",
  messageCount: 5,
};

function renderPane(sessions: typeof geminiSession[]) {
  const groups = Array.from(new Set(sessions.map((s) => s.providerId))).map((providerId) => ({
    providerId,
    label: providerId === "gemini" ? "Gemini CLI" : "Claude Code",
    sessions: sessions.filter((s) => s.providerId === providerId),
  }));
  return render(
    <SessionListPane
      sessions={sessions as never}
      providers={[]}
      projectGroups={[]}
      listLoading={false}
      listError={null}
      ledgerWarning={null}
      query=""
      providerFilter="all"
      providerCounts={groups.map((g) => ({ providerId: g.providerId, label: g.label, count: g.sessions.length }))}
      filteredSessions={sessions as never}
      groups={groups}
      viewMode="byProvider"
      onViewModeChange={() => {}}
      selectedKey=""
      onQueryChange={() => {}}
      onProviderFilterChange={() => {}}
      onSelect={() => {}}
      onReload={() => {}}
    />,
  );
}

describe("第四轮 agent-sessions provider 专属 chip", () => {
  it("gemini 会话渲染 Gemini CLI chip 与 data-role 锚点", () => {
    renderPane([geminiSession]);
    const anchor = document.querySelector(
      '[data-role="agent-session-provider"][data-provider="gemini"]',
    );
    expect(anchor).toBeTruthy();
    expect(anchor?.textContent).toContain("Gemini CLI");
  });

  it("claude 会话仍显示 Claude Code，外观不回退", () => {
    renderPane([claudeSession]);
    const anchor = document.querySelector(
      '[data-role="agent-session-provider"][data-provider="claude"]',
    );
    expect(anchor).toBeTruthy();
    expect(anchor?.textContent).toContain("Claude Code");
  });
});
