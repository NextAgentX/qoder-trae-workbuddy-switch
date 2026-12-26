// @vitest-environment jsdom
// B3 API 封装：首选终端 settings get/save、导出桌面取消/降级语义、resume 透传 preferredTerminal。
import { beforeEach, describe, expect, it, vi } from "vitest";

const callMock = vi.hoisted(() => vi.fn());
const isDesktopMock = vi.hoisted(() => vi.fn());

vi.mock("@/lib/api/client", () => ({ call: callMock }));
vi.mock("@/lib/api/client/env", () => ({ isDesktop: isDesktopMock }));

import {
  exportAgentSessionMarkdownDesktop,
  getAgentSessionSettings,
  resumeAgentSessionInTerminal,
  saveAgentSessionSettings,
} from "@/lib/api/agent-sessions";

describe("B3 agent-sessions API 封装", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    isDesktopMock.mockReturnValue(true);
  });

  it("getAgentSessionSettings 以字面量 payload {} 调用", async () => {
    callMock.mockResolvedValue({ preferredTerminal: "wt" });
    const result = await getAgentSessionSettings();
    expect(callMock).toHaveBeenCalledWith("agent_sessions_settings_get", { payload: {} });
    expect(result.preferredTerminal).toBe("wt");
  });

  it("saveAgentSessionSettings 以 { settings: { preferredTerminal } } 调用", async () => {
    callMock.mockResolvedValue({ saved: true });
    await saveAgentSessionSettings({ preferredTerminal: "powershell" });
    expect(callMock).toHaveBeenCalledWith("agent_sessions_settings_save", {
      payload: { settings: { preferredTerminal: "powershell" } },
    });
  });

  it("resume 显式带 preferredTerminal 时透传（含空串自动）", async () => {
    callMock.mockResolvedValue({ launched: true });
    await resumeAgentSessionInTerminal({ providerId: "claude", sessionId: "s1", preferredTerminal: "cmd" });
    expect(callMock).toHaveBeenCalledWith("agent_sessions_resume_terminal", {
      payload: { providerId: "claude", sessionId: "s1", preferredTerminal: "cmd" },
    });

    await resumeAgentSessionInTerminal({ providerId: "claude", sessionId: "s1", preferredTerminal: "" });
    const lastCall = callMock.mock.calls[callMock.mock.calls.length - 1];
    expect(lastCall?.[1]).toEqual({
      payload: { providerId: "claude", sessionId: "s1", preferredTerminal: "" },
    });
  });

  it("resume 不传 preferredTerminal 时载荷保持旧形状", async () => {
    callMock.mockResolvedValue({ launched: true });
    await resumeAgentSessionInTerminal({ providerId: "claude", sessionId: "s1" });
    expect(callMock).toHaveBeenCalledWith("agent_sessions_resume_terminal", {
      payload: { providerId: "claude", sessionId: "s1" },
    });
  });

  it("桌面导出成功返回 supported=true 与 path", async () => {
    callMock.mockResolvedValue({ saved: true, path: "C:/tmp/a.md" });
    const result = await exportAgentSessionMarkdownDesktop({ defaultName: "a.md", content: "# a" });
    expect(result).toEqual({ saved: true, path: "C:/tmp/a.md", supported: true });
  });

  it("桌面导出用户取消（saved=false）标记 supported=true，调用方不应再 Blob 下载", async () => {
    callMock.mockResolvedValue({ saved: false });
    const result = await exportAgentSessionMarkdownDesktop({ defaultName: "a.md", content: "# a" });
    expect(result).toEqual({ saved: false, supported: true });
  });

  it("非桌面环境不发 call，返回 supported=false 供前端 Blob 降级", async () => {
    isDesktopMock.mockReturnValue(false);
    const result = await exportAgentSessionMarkdownDesktop({ defaultName: "a.md", content: "# a" });
    expect(callMock).not.toHaveBeenCalled();
    expect(result).toEqual({ saved: false, supported: false });
  });

  it("桌面命令抛错（未整合）时降级 supported=false，不向调用方抛错", async () => {
    callMock.mockRejectedValue(new Error("command not found"));
    const result = await exportAgentSessionMarkdownDesktop({ defaultName: "a.md", content: "# a" });
    expect(result).toEqual({ saved: false, supported: false });
  });
});
