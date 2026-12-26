// @vitest-environment jsdom
// 工作流 B2 · 正文索引 hook 单测（useSessionIndex.ts）。
import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const apiMocks = vi.hoisted(() => ({
  getAgentSessionsIndexStatus: vi.fn(),
  syncAgentSessionsIndex: vi.fn(),
  clearAgentSessionsIndex: vi.fn(),
}));

vi.mock("@/lib/api/agent-sessions", () => ({
  getAgentSessionsIndexStatus: apiMocks.getAgentSessionsIndexStatus,
  syncAgentSessionsIndex: apiMocks.syncAgentSessionsIndex,
  clearAgentSessionsIndex: apiMocks.clearAgentSessionsIndex,
}));

import { indexStateLabel, useSessionIndex } from "./useSessionIndex";

describe("indexStateLabel", () => {
  it("中文状态文案", () => {
    expect(indexStateLabel(null)).toBe("索引状态未知");
    expect(indexStateLabel({ state: "idle", indexed: 0, total: 0 })).toBe("尚未建立正文索引");
    expect(indexStateLabel({ state: "indexing", indexed: 3, total: 10 })).toBe("正在建立索引 3/10");
    expect(indexStateLabel({ state: "ready", indexed: 10, total: 10, indexReady: true })).toBe("索引已就绪 10/10");
    expect(indexStateLabel({ state: "error", indexed: 0, total: 0 })).toBe("索引异常");
  });
});

describe("useSessionIndex", () => {
  beforeEach(() => {
    apiMocks.getAgentSessionsIndexStatus.mockReset();
    apiMocks.syncAgentSessionsIndex.mockReset();
    apiMocks.clearAgentSessionsIndex.mockReset();
    apiMocks.getAgentSessionsIndexStatus.mockResolvedValue({ state: "idle", indexed: 0, total: 0 });
  });
  afterEach(() => vi.clearAllMocks());

  it("挂载时查询状态；空闲/异常时后台自动建立一次索引", async () => {
    apiMocks.syncAgentSessionsIndex.mockResolvedValue({ state: "indexing", indexed: 0, total: 0 });
    const { result } = renderHook(() => useSessionIndex());
    await waitFor(() => expect(result.current.status).not.toBeNull());
    expect(apiMocks.getAgentSessionsIndexStatus).toHaveBeenCalled();
    // 挂载后台自动触发一次 sync_index（无需用户点开对话框）。
    await waitFor(() => expect(apiMocks.syncAgentSessionsIndex).toHaveBeenCalledTimes(1));
  });

  it("索引已就绪时挂载不重复建索引；手动 sync 调用后端同步命令并合并进度", async () => {
    apiMocks.syncAgentSessionsIndex.mockResolvedValue({ state: "ready", indexed: 5, total: 5 });
    apiMocks.getAgentSessionsIndexStatus.mockResolvedValue({ state: "ready", indexed: 5, total: 5 });
    const { result } = renderHook(() => useSessionIndex());
    await waitFor(() => expect(result.current.status).not.toBeNull());
    expect(apiMocks.syncAgentSessionsIndex).not.toHaveBeenCalled();
    await act(async () => {
      await result.current.sync(["claude"]);
    });
    expect(apiMocks.syncAgentSessionsIndex).toHaveBeenCalledWith(["claude"]);
    expect(result.current.status?.indexed).toBe(5);
    expect(result.current.syncing).toBe(false);
  });

  it("clear 调用清除命令并刷新状态", async () => {
    apiMocks.clearAgentSessionsIndex.mockResolvedValue({ cleared: true, removed: 42 });
    const { result } = renderHook(() => useSessionIndex());
    await waitFor(() => expect(result.current.status).not.toBeNull());
    await act(async () => {
      await result.current.clear();
    });
    expect(apiMocks.clearAgentSessionsIndex).toHaveBeenCalledTimes(1);
    expect(result.current.status?.indexed).toBe(0);
  });

  it("双挂载 / 并发只触发一次后端 sync_index（模块级在途去重）", async () => {
    apiMocks.syncAgentSessionsIndex.mockResolvedValue({ state: "indexing", indexed: 0, total: 0 });
    const hookA = renderHook(() => useSessionIndex());
    const hookB = renderHook(() => useSessionIndex());
    await waitFor(() => expect(apiMocks.syncAgentSessionsIndex).toHaveBeenCalled());
    // StrictMode 双挂载 / 并发调用复用同一在途 Promise，后端命令只发一次。
    expect(apiMocks.syncAgentSessionsIndex).toHaveBeenCalledTimes(1);
    hookA.unmount();
    hookB.unmount();
  });

  it("sync 失败后槽位释放，再次调用可重试", async () => {
    apiMocks.syncAgentSessionsIndex.mockRejectedValueOnce(new Error("网络错误"));
    const { result } = renderHook(() => useSessionIndex());
    await waitFor(() => expect(result.current.status).not.toBeNull());
    await waitFor(() => expect(apiMocks.syncAgentSessionsIndex).toHaveBeenCalledTimes(1));
    expect(result.current.error).toBe("网络错误");
    // 失败 finally 释放槽位：再次手动触发应发出第二次请求。
    apiMocks.syncAgentSessionsIndex.mockResolvedValue({ state: "ready", indexed: 1, total: 1 });
    await act(async () => {
      await result.current.sync();
    });
    expect(apiMocks.syncAgentSessionsIndex).toHaveBeenCalledTimes(2);
    expect(result.current.syncing).toBe(false);
  });
});
