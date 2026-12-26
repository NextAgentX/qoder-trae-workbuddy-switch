// @vitest-environment jsdom
// 工作流 B2 · 正文搜索 requestId / 停止取消 / 竞态丢弃单测。
import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const apiMocks = vi.hoisted(() => ({
  searchAgentSessionsContent: vi.fn(),
  cancelAgentSessionsContentSearch: vi.fn(),
}));

vi.mock("@/lib/api/agent-sessions", () => ({
  searchAgentSessionsContent: apiMocks.searchAgentSessionsContent,
  cancelAgentSessionsContentSearch: apiMocks.cancelAgentSessionsContentSearch,
}));

import { useSessionContentSearch } from "./useSessionContentSearch";

const hit = {
  providerId: "claude",
  sessionId: "s1",
  sourcePath: "C:/x/s1.jsonl",
  title: "会话一",
  matchCount: 1,
  snippets: [{ role: "user", text: "命中片段", messageIndex: 3 }],
};

describe("useSessionContentSearch", () => {
  beforeEach(() => {
    apiMocks.searchAgentSessionsContent.mockReset();
    apiMocks.cancelAgentSessionsContentSearch.mockReset();
    apiMocks.cancelAgentSessionsContentSearch.mockResolvedValue({ cancelled: true });
    apiMocks.searchAgentSessionsContent.mockResolvedValue({
      query: "ab",
      total: 1,
      scannedFiles: 2,
      hits: [hit],
    });
  });
  afterEach(() => vi.clearAllMocks());

  it("防抖后携带 requestId 发起搜索，命中按会话键合并", async () => {
    const { result } = renderHook(() =>
      useSessionContentSearch({ enabled: true, query: "ab", debounceMs: 10 }),
    );
    await waitFor(() => expect(apiMocks.searchAgentSessionsContent).toHaveBeenCalled());
    const args = apiMocks.searchAgentSessionsContent.mock.calls[0][0];
    expect(typeof args.requestId).toBe("string");
    expect(args.requestId.length).toBeGreaterThan(0);
    expect(result.current.hits.size).toBe(1);
    expect(result.current.scannedFiles).toBe(2);
  });

  it("停止按钮调用后端 cancel 并作废前端在途结果", async () => {
    // 让搜索 Promise 保持在途，确保 activeRequestId 尚未清空。
    let resolveSearch: (value: unknown) => void = () => undefined;
    apiMocks.searchAgentSessionsContent.mockImplementation(
      () => new Promise((resolve) => { resolveSearch = resolve; }),
    );
    const { result } = renderHook(() =>
      useSessionContentSearch({ enabled: true, query: "ab", debounceMs: 10 }),
    );
    await waitFor(() => expect(apiMocks.searchAgentSessionsContent).toHaveBeenCalled());
    const requestId = apiMocks.searchAgentSessionsContent.mock.calls[0][0].requestId;
    act(() => result.current.cancel());
    expect(apiMocks.cancelAgentSessionsContentSearch).toHaveBeenCalledWith(requestId);
    expect(result.current.loading).toBe(false);
    // 作废后再 resolve，过期响应不得写入 hits。
    await act(async () => {
      resolveSearch({ query: "ab", total: 1, scannedFiles: 1, hits: [hit] });
    });
    expect(result.current.hits.size).toBe(0);
  });

  it("索引构建中展示「正在建立索引…」并自动重试，不阻塞输入", async () => {
    vi.useFakeTimers();
    apiMocks.searchAgentSessionsContent
      .mockResolvedValueOnce({ query: "ab", total: 0, scannedFiles: 0, hits: [], indexBuilding: true })
      .mockResolvedValueOnce({ query: "ab", total: 1, scannedFiles: 2, hits: [hit] });

    const { result } = renderHook(() =>
      useSessionContentSearch({ enabled: true, query: "ab", debounceMs: 10 }),
    );
    await act(async () => { await vi.advanceTimersByTimeAsync(10); });
    expect(result.current.indexBuilding).toBe(true);
    expect(result.current.indexNotice).toBe("正在建立索引…");
    expect(apiMocks.searchAgentSessionsContent).toHaveBeenCalledTimes(1);

    // 空闲后自动重试一次。
    await act(async () => { await vi.advanceTimersByTimeAsync(1500); });
    await act(async () => { await vi.advanceTimersByTimeAsync(50); });
    expect(apiMocks.searchAgentSessionsContent).toHaveBeenCalledTimes(2);
    expect(result.current.indexBuilding).toBe(false);
    expect(result.current.hits.size).toBe(1);
    vi.useRealTimers();
  });

  it("查询短于 2 个字符时不发请求并清空命中", () => {
    const { result } = renderHook(() =>
      useSessionContentSearch({ enabled: true, query: "a", debounceMs: 10 }),
    );
    expect(apiMocks.searchAgentSessionsContent).not.toHaveBeenCalled();
    expect(result.current.hits.size).toBe(0);
  });
});
