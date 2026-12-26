// @vitest-environment jsdom
// 工作流 B2 · 阅读器渐进分页 hook 单测（message-pagination.ts）。
import { act, render, renderHook, waitFor } from "@testing-library/react";
import { createElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const apiMocks = vi.hoisted(() => ({
  getAgentSessionMessages: vi.fn(),
}));

vi.mock("@/lib/api/agent-sessions", () => ({
  getAgentSessionMessages: apiMocks.getAgentSessionMessages,
}));

import { appendNormalizedMessages, useProgressiveMessages } from "./message-pagination";
import type { NormalizedMessage } from "../blocks";

function msg(id: string, text: string): NormalizedMessage {
  return { id, role: "user", text, blocks: [] };
}

// IO 哨兵需要挂到真实 DOM 节点上：renderHook 不产生节点，这里用 Probe 组件承载 hook。
const probeHolder: { current: ReturnType<typeof useProgressiveMessages> | null } = { current: null };
const getProbe = (): ReturnType<typeof useProgressiveMessages> | null => probeHolder.current;
function Probe() {
  probeHolder.current = useProgressiveMessages({ providerId: "claude", sourcePath: "C:/x.jsonl", active: true, pageSize: 2 });
  return createElement("div", { ref: probeHolder.current.sentinelRef, "aria-hidden": "true" });
}

describe("appendNormalizedMessages", () => {
  it("按 id 去重追加，避免后台续取重复", () => {
    const prev = [msg("a", "a"), msg("b", "b")];
    const next = appendNormalizedMessages(prev, [msg("b", "b"), msg("c", "c")]);
    expect(next.map((m) => m.id)).toEqual(["a", "b", "c"]);
  });
});

describe("useProgressiveMessages", () => {
  beforeEach(() => {
    apiMocks.getAgentSessionMessages.mockReset();
  });
  afterEach(() => {
    vi.clearAllMocks();
    vi.unstubAllGlobals();
  });

  function stubIntersectionObserver() {
    const ioCallbacks: IntersectionObserverCallback[] = [];
    class MockIntersectionObserver {
      constructor(callback: IntersectionObserverCallback) {
        ioCallbacks.push(callback);
      }
      observe() {}
      unobserve() {}
      disconnect() {}
    }
    vi.stubGlobal("IntersectionObserver", MockIntersectionObserver);
    return ioCallbacks;
  }

  it("首批不自动链式续取；接近底部（哨兵进入视口）才逐页增量加载", async () => {
    const ioCallbacks = stubIntersectionObserver();
    apiMocks.getAgentSessionMessages
      .mockResolvedValueOnce({
        messages: [
          { id: "1", role: "user", blocks: [{ type: "text", text: "m1" }] },
          { id: "2", role: "assistant", blocks: [{ type: "text", text: "m2" }] },
        ],
        total: 3,
        hasMore: true,
      })
      .mockResolvedValueOnce({
        messages: [{ id: "3", role: "user", blocks: [{ type: "text", text: "m3" }] }],
        total: 3,
        hasMore: false,
      });

    probeHolder.current = null;
    render(createElement(Probe));

    await waitFor(() => expect(getProbe()?.messages).toHaveLength(2));
    // 未接近底部：后台不再连续打第二页，避免长会话全量重算重渲染。
    expect(apiMocks.getAgentSessionMessages).toHaveBeenCalledTimes(1);
    expect(getProbe()?.hasMore).toBe(true);
    expect(getProbe()?.done).toBe(false);

    // 哨兵进入视口 → 续取下一页。
    act(() => {
      ioCallbacks.forEach((cb) => cb([{ isIntersecting: true } as IntersectionObserverEntry], {} as IntersectionObserver));
    });
    await waitFor(() => expect(getProbe()?.messages).toHaveLength(3));
    expect(apiMocks.getAgentSessionMessages).toHaveBeenCalledTimes(2);
    expect(getProbe()?.done).toBe(true);
    // 首批 offset=0 limit=2；续取 offset=2。
    expect(apiMocks.getAgentSessionMessages.mock.calls[0][2]).toMatchObject({ offset: 0, limit: 2 });
    expect(apiMocks.getAgentSessionMessages.mock.calls[1][2]).toMatchObject({ offset: 2, limit: 2 });
  });

  it("手动「加载更多」在未接近底部时也能续取下一页", async () => {
    stubIntersectionObserver();
    apiMocks.getAgentSessionMessages
      .mockResolvedValueOnce({
        messages: [{ id: "1", role: "user", blocks: [{ type: "text", text: "m1" }] }],
        total: 2,
        hasMore: true,
      })
      .mockResolvedValueOnce({
        messages: [{ id: "2", role: "user", blocks: [{ type: "text", text: "m2" }] }],
        total: 2,
        hasMore: false,
      });

    const { result } = renderHook(() =>
      useProgressiveMessages({ providerId: "claude", sourcePath: "C:/x.jsonl", active: true }),
    );
    await waitFor(() => expect(result.current.messages).toHaveLength(1));

    act(() => result.current.loadMore());
    await waitFor(() => expect(result.current.messages).toHaveLength(2));
    expect(result.current.done).toBe(true);
  });

  it("active=false 时不发请求", () => {
    renderHook(() =>
      useProgressiveMessages({ providerId: "claude", sourcePath: "C:/x.jsonl", active: false }),
    );
    expect(apiMocks.getAgentSessionMessages).not.toHaveBeenCalled();
  });

  it("reload 重新从首批加载", async () => {
    apiMocks.getAgentSessionMessages.mockResolvedValue({
      messages: [{ id: "1", role: "user", blocks: [{ type: "text", text: "m1" }] }],
      total: 1,
      hasMore: false,
    });
    const { result } = renderHook(() =>
      useProgressiveMessages({ providerId: "claude", sourcePath: "C:/x.jsonl", active: true }),
    );
    await waitFor(() => expect(result.current.done).toBe(true));
    expect(apiMocks.getAgentSessionMessages).toHaveBeenCalledTimes(1);
    act(() => result.current.reload());
    await waitFor(() => expect(apiMocks.getAgentSessionMessages).toHaveBeenCalledTimes(2));
  });
});
