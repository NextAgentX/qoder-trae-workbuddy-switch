/**
 * agentWiringCleanupLegacy wrapper 载荷测试（v17 followup）。
 *
 * 纯 payload 守卫：mock 掉 ./client 的 call，验证命令名与 target/routes/refs/env
 * 透传；缺省 scope 时只带 target（undefined 字段不进对象，传输层 JSON 序列化省略）。
 * 真实 Tauri/HTTP 通道由契约脚本与 server/core 测试覆盖。
 */
import { beforeEach, describe, expect, it, vi } from "vitest";

import { agentWiringCleanupLegacy } from "../agent";
import { call } from "../client";

vi.mock("../client", () => ({ call: vi.fn() }));

const mockedCall = vi.mocked(call);

beforeEach(() => {
  mockedCall.mockReset();
});

describe("agentWiringCleanupLegacy", () => {
  it("把 target 与 routes/refs/env 范围原样传给 agent_wiring_cleanup_legacy", async () => {
    mockedCall.mockResolvedValue({ removedCount: 2 });

    await agentWiringCleanupLegacy("dsh", { routes: true, refs: false, env: true });

    expect(mockedCall).toHaveBeenCalledTimes(1);
    expect(mockedCall).toHaveBeenCalledWith("agent_wiring_cleanup_legacy", {
      target: "dsh",
      routes: true,
      refs: false,
      env: true,
    });
  });

  it("缺省 scope 时只带 target（scope 默认空对象，不臆造范围）", async () => {
    mockedCall.mockResolvedValue({ removedCount: 0 });

    await agentWiringCleanupLegacy("dsh");

    expect(mockedCall).toHaveBeenCalledTimes(1);
    expect(mockedCall).toHaveBeenCalledWith("agent_wiring_cleanup_legacy", {
      target: "dsh",
    });
  });
});
