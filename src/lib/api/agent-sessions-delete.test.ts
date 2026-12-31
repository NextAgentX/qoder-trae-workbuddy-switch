import { beforeEach, expect, it, vi } from "vitest";
import { deleteAgentSessionsBatch } from "./agent-sessions";

const call = vi.hoisted(() => vi.fn());
vi.mock("./client", () => ({ call }));
vi.mock("./client/env", () => ({ isDesktop: () => false }));

const active = { providerId: "codex", sessionId: "one", sourcePath: "active" };
const archive = { ...active, sourcePath: "archive" };
const other = { ...active, sessionId: "two", sourcePath: "other" };
beforeEach(() => { call.mockReset(); });

it.each([true, false])("同 ID 分开发送，首项成功=%s，回执逐项保留路径", async (success) => {
  call.mockResolvedValueOnce({ success }).mockResolvedValueOnce({ success: true });
  const results = await deleteAgentSessionsBatch({ sessions: [active, archive] });
  expect(call.mock.calls).toEqual([active, archive].map((payload) => ["agent_sessions_delete", { payload }]));
  expect(results).toMatchObject([
    { key: "codex:one:active", sourcePath: "active", success },
    { key: "codex:one:archive", sourcePath: "archive", success: true },
  ]);
});

it("乱序回执按路径匹配，唯一 ID 兼容旧服务省略路径", async () => {
  call.mockResolvedValue({ outcomes: [
    { ...other, success: true },
    { providerId: "codex", sessionId: "one", success: false, error: "已缺失" },
  ] });
  const results = await deleteAgentSessionsBatch({ sessions: [active, other] });
  expect(results).toMatchObject([
    { key: "codex:one:active", success: false, error: "已缺失" },
    { key: "codex:two:other", success: true },
  ]);
});

it.each([
  { outcomes: [] },
  { outcomes: [{ ...archive, success: true }] },
  { outcomes: [{ ...active, success: true }, { ...active, success: false }] },
  { outcomes: [{ ...active, success: "true" }] },
])("缺项、错路径、重复、畸形回执都保留确定成功项，不补删", async ({ outcomes }) => {
  call.mockResolvedValue({ outcomes: [{ ...other, success: true }, ...outcomes] });
  expect(await deleteAgentSessionsBatch({ sessions: [active, other] })).toMatchObject([
    { success: false, unknown: true }, { success: true },
  ]);
  expect(call).toHaveBeenCalledTimes(1);
});

it("调用超时不重放，重复目标最多发送一次", async () => {
  call.mockRejectedValue(new Error("timeout"));
  const results = await deleteAgentSessionsBatch({ sessions: [active, active, other] });
  expect(results.every((r) => r.unknown && !r.success)).toBe(true);
  expect(call).toHaveBeenCalledTimes(2);
});
