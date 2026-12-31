// @vitest-environment jsdom
// C4 · 会话详情「网关对话」只读区块：按 sessionId 过滤、无匹配隐藏、不展示正文。
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";

vi.mock("@/lib/api/gateway", () => ({
  getUnifiedGatewayLogs: vi.fn(),
}));

import { getUnifiedGatewayLogs } from "@/lib/api/gateway";
import type { GatewayLogEntry } from "@/lib/types";
import { GatewayConversationSection } from "../GatewayConversationSection";

const mockLogs = vi.mocked(getUnifiedGatewayLogs);

function entry(overrides: Partial<GatewayLogEntry>): GatewayLogEntry {
  return {
    ts: 1_790_000_000_000,
    endpoint: "/v1/chat/completions",
    method: "POST",
    region: "cn",
    account: "prov",
    model: "gpt-x",
    status: 200,
    latencyMs: 120,
    ...overrides,
  } as GatewayLogEntry;
}

beforeEach(() => {
  vi.clearAllMocks();
});

afterEach(() => {
  cleanup();
});

describe("GatewayConversationSection", () => {
  it("只展示匹配 sessionId 的请求，并汇总条数与 token", async () => {
    mockLogs.mockResolvedValueOnce({
      logs: [
        entry({ sessionId: "sess-1", promptTokens: 100, completionTokens: 20 }),
        entry({ sessionId: "sess-2", promptTokens: 999, completionTokens: 999 }),
        entry({ sessionId: "sess-1", model: "gpt-y", status: 429, promptTokens: 10 }),
        entry({ sessionId: undefined }),
      ],
    });
    render(<GatewayConversationSection sessionId="sess-1" />);
    const section = await screen.findByTestId("gateway-conversation");
    expect(section.textContent).toContain("2 条请求");
    expect(section.textContent).toContain("130 Tokens");
    expect(section.textContent).toContain("gpt-x");
    expect(section.textContent).toContain("gpt-y");
    expect(section.textContent).toContain("HTTP 429");
    // 其他会话 / 无会话标识的请求不出现，也不泄露会话标识本身。
    expect(section.textContent).not.toContain("sess-2");
    expect(section.textContent).not.toContain("sess-1");
    expect(screen.getAllByTestId("gateway-conversation-row")).toHaveLength(2);
  });

  it("没有匹配 / 接口失败时整块隐藏（不显示空壳）", async () => {
    mockLogs.mockResolvedValueOnce({ logs: [entry({ sessionId: "other" })] });
    const first = render(<GatewayConversationSection sessionId="sess-1" />);
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(screen.queryByTestId("gateway-conversation")).toBeNull();
    first.unmount();

    mockLogs.mockRejectedValueOnce(new Error("boom"));
    render(<GatewayConversationSection sessionId="sess-1" />);
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(screen.queryByTestId("gateway-conversation")).toBeNull();
  });

  it("超过 8 条时折叠为「还有 N 条」", async () => {
    const logs = Array.from({ length: 10 }, (_, index) =>
      entry({ sessionId: "sess-1", ts: 1_790_000_000_000 + index }),
    );
    mockLogs.mockResolvedValueOnce({ logs });
    render(<GatewayConversationSection sessionId="sess-1" />);
    const section = await screen.findByTestId("gateway-conversation");
    expect(screen.getAllByTestId("gateway-conversation-row")).toHaveLength(8);
    expect(section.textContent).toContain("还有 2 条");
  });
});
