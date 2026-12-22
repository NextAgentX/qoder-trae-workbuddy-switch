// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render } from "@testing-library/react";

afterEach(() => cleanup());

import type { AgentSessionMeta } from "@/lib/api/agent-sessions";
import { SessionListPane, type SessionListPaneProps } from "../SessionListPane";

const session: AgentSessionMeta = {
  sessionId: "s1",
  providerId: "claude",
  title: "测试会话",
  model: "claude-sonnet-5",
  sourcePath: "/tmp/a.jsonl",
  lastActiveAt: Date.now(),
  messageCount: 3,
};

function propsFor(sessions: AgentSessionMeta[]): SessionListPaneProps {
  return {
    sessions,
    providers: [],
    projectGroups: [],
    listLoading: false,
    listError: null,
    ledgerWarning: null,
    query: "",
    providerFilter: "all",
    providerCounts: [],
    filteredSessions: sessions,
    groups: [{ providerId: "claude", label: "Claude Code", sessions }],
    viewMode: "byProvider",
    onViewModeChange: vi.fn(),
    selectedKey: "",
    onQueryChange: vi.fn(),
    onProviderFilterChange: vi.fn(),
    onSelect: vi.fn(),
    onReload: vi.fn(),
  };
}

describe("A1 会话 model 显示", () => {
  it("session.model 存在时渲染 data-role=agent-session-model chip", () => {
    render(<SessionListPane {...propsFor([session])} />);
    const chip = document.querySelector('[data-role="agent-session-model"]');
    expect(chip).toBeTruthy();
    expect(chip?.textContent).toContain("claude-sonnet-5");
  });

  it("model 缺失时不渲染 chip（不造假）", () => {
    const withoutModel = { ...session, model: undefined };
    render(<SessionListPane {...propsFor([withoutModel])} />);
    expect(document.querySelector('[data-role="agent-session-model"]')).toBeNull();
  });
});
