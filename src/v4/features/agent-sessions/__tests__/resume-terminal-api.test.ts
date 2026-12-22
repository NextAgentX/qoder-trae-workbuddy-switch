// @vitest-environment jsdom
// v17 V3：resumeAgentSessionInTerminal 桌面专属守卫。
// webui/demo 必须在 isDesktop() 处直接拒绝、不发起 call；桌面端以 { payload } 包装调用。

import { beforeEach, describe, expect, it, vi } from "vitest";

const callMock = vi.hoisted(() => vi.fn());
const isDesktopMock = vi.hoisted(() => vi.fn());

vi.mock("@/lib/api/client", () => ({ call: callMock }));
vi.mock("@/lib/api/client/env", () => ({ isDesktop: isDesktopMock }));

import { resumeAgentSessionInTerminal } from "@/lib/api/agent-sessions";

describe("resumeAgentSessionInTerminal · 桌面守卫", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    isDesktopMock.mockReturnValue(true);
  });

  it("非桌面（webui/demo）不调用 call，直接抛明确错误", async () => {
    isDesktopMock.mockReturnValue(false);
    await expect(
      resumeAgentSessionInTerminal({ providerId: "claude", sessionId: "s1" }),
    ).rejects.toThrow(/Web\/演示环境/);
    expect(callMock).not.toHaveBeenCalled();
  });

  it("桌面端以 { payload } 包装调用 agent_sessions_resume_terminal 并返回结果", async () => {
    callMock.mockResolvedValue({ launched: true, terminal: "Windows Terminal" });
    const result = await resumeAgentSessionInTerminal({
      providerId: "claude",
      sessionId: "s1",
    });
    expect(callMock).toHaveBeenCalledWith("agent_sessions_resume_terminal", {
      payload: { providerId: "claude", sessionId: "s1" },
    });
    expect(result).toEqual({ launched: true, terminal: "Windows Terminal" });
  });
});
