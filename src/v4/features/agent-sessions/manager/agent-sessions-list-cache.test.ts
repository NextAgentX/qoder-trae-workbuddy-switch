// 工作流 C · 列表 SWR 缓存 + 并发去重单测（agent-sessions.ts 模块级缓存）。
import { beforeEach, describe, expect, it, vi } from "vitest";

const callMock = vi.hoisted(() => vi.fn());
vi.mock("@/lib/api/client", () => ({ call: callMock }));

import {
  getCachedAgentSessionsList,
  invalidateAgentSessionsListCache,
  listAgentSessions,
} from "@/lib/api/agent-sessions";

const payload = {
  sessions: [
    {
      sessionId: "s1",
      providerId: "claude",
      sourcePath: "/x/s1.jsonl",
      title: "会话一",
      createdAt: 1,
      lastActiveAt: 1,
    },
  ],
  total: 1,
  warning: null,
};

beforeEach(() => {
  invalidateAgentSessionsListCache();
  callMock.mockReset();
});

describe("列表 SWR 缓存 + 并发去重", () => {
  it("并发调用共享同一个在途请求，settle 后同步可读缓存", async () => {
    let resolve: (value: typeof payload) => void = () => undefined;
    callMock.mockImplementation(() => new Promise((r) => { resolve = r; }));

    const p1 = listAgentSessions();
    const p2 = listAgentSessions();
    // 同一时刻只有一个 in-flight list。
    expect(callMock).toHaveBeenCalledTimes(1);

    resolve(payload);
    await expect(p1).resolves.toEqual(payload);
    await expect(p2).resolves.toEqual(payload);
    // 挂载重进时先用上次结果立即渲染：缓存同步可读。
    expect(getCachedAgentSessionsList()).toEqual(payload);
  });

  it("首次失败后缓存为空，不残留旧响应", async () => {
    callMock.mockRejectedValue(new Error("加载失败"));
    await expect(listAgentSessions()).rejects.toThrow("加载失败");
    expect(getCachedAgentSessionsList()).toBeNull();
  });

  it("invalidate 清空全部缓存", () => {
    expect(getCachedAgentSessionsList()).toBeNull();
    invalidateAgentSessionsListCache();
    expect(getCachedAgentSessionsList()).toBeNull();
  });
});
