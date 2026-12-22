// @vitest-environment jsdom
// 第四轮任务 1：demo 下 apply/restore 写命令不再被守卫拦截——按钮可点，
// 真实走 api（B4 内存 mock），成功后走既有回读 / 结果路径，而非静默或「演示禁用」。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import { ConfigWiringPanel } from "../ConfigWiringPanel";

const clientMocks = vi.hoisted(() => ({
  isDemoMode: vi.fn(() => true),
  asError: vi.fn((e: unknown) => (e instanceof Error ? e.message : String(e))),
}));
vi.mock("@/lib/api/client", () => ({ ...clientMocks }));

const gatewayMocks = vi.hoisted(() => ({
  getUnifiedGatewayConfig: vi.fn(async () => ({ addr: "127.0.0.1:57892" })),
}));
vi.mock("@/lib/api/gateway", () => ({ ...gatewayMocks }));

const agentMocks = vi.hoisted(() => ({
  getAgentWiringStatus: vi.fn(),
  planAgentWiring: vi.fn(),
  applyAgentWiring: vi.fn(),
  testAgentWiring: vi.fn(),
  restoreAgentWiring: vi.fn(),
}));
vi.mock("@/lib/api/agent", () => ({ ...agentMocks }));

const sonnerMocks = vi.hoisted(() => ({
  success: vi.fn(),
  error: vi.fn(),
  warning: vi.fn(),
  info: vi.fn(),
}));
vi.mock("sonner", () => ({
  toast: Object.assign(vi.fn(), sonnerMocks),
}));

const target = {
  target: "codex",
  name: "Codex",
  format: "toml",
  status: "wired",
  fingerprint: "fp-old",
  path: "~/.codex/config.toml",
  driftEntries: [],
} as any;

function renderPanel() {
  return render(
    <MemoryRouter>
      <ConfigWiringPanel />
    </MemoryRouter>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  clientMocks.isDemoMode.mockReturnValue(true);
  agentMocks.getAgentWiringStatus.mockResolvedValue({ targets: [target] });
  agentMocks.planAgentWiring.mockResolvedValue({
    target: "codex",
    name: "Codex",
    path: "~/.codex/config.toml",
    entries: [{ key: "mcp.github", state: "same" }],
  });
  agentMocks.applyAgentWiring.mockResolvedValue({ changed: true, backupId: "bak-1", fingerprint: "fp-1" });
  agentMocks.testAgentWiring.mockResolvedValue({ class: "ok", status: 200, latencyMs: 3, message: "ok" });
  agentMocks.restoreAgentWiring.mockResolvedValue({ restored: true, backupId: "bak-1" });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("ConfigWiringPanel · demo 写命令消费 mock", () => {
  it("demo 下「应用 / 恢复」按钮可点，文案不再写「禁用 / 不执行」", async () => {
    renderPanel();
    await screen.findByRole("button", { name: "应用" });

    const applyBtn = screen.getByRole("button", { name: "应用" }) as HTMLButtonElement;
    const restoreBtn = screen.getByRole("button", { name: "恢复" }) as HTMLButtonElement;
    expect(applyBtn.disabled).toBe(false);
    expect(restoreBtn.disabled).toBe(false);

    const note = document.querySelector('[data-role="config-wiring-demo-note"]');
    expect(note).toBeTruthy();
    expect(note?.textContent).toContain("demo 内存 mock");
    expect(note?.textContent).not.toContain("不执行");
    expect(note?.textContent).not.toContain("禁用");
  });

  it("demo 下点击「应用」：预检 → 确认 → applyAgentWiring → 回读 status 刷新并展示结果", async () => {
    vi.spyOn(window, "confirm").mockReturnValue(true);
    renderPanel();

    await screen.findByRole("button", { name: "应用" });
    fireEvent.change(screen.getByLabelText("本网关 Key"), { target: { value: "k-1" } });
    fireEvent.change(screen.getByLabelText("默认模型"), { target: { value: "wb-cn/m-1" } });

    const statusCallsBefore = agentMocks.getAgentWiringStatus.mock.calls.length;
    fireEvent.click(screen.getByRole("button", { name: "应用" }));

    await waitFor(() => expect(agentMocks.planAgentWiring).toHaveBeenCalledTimes(1));
    await waitFor(() =>
      expect(agentMocks.applyAgentWiring).toHaveBeenCalledWith(
        "codex",
        expect.objectContaining({ key: "k-1", model: "wb-cn/m-1" }),
      ),
    );
    // 应用后回读：status 被再次拉取（初始挂载 1 次 + 回读 1 次）。
    await waitFor(() => expect(agentMocks.getAgentWiringStatus.mock.calls.length).toBeGreaterThan(statusCallsBefore));
    await waitFor(() => {
      const result = document.querySelector('[data-wiring-result="codex"]');
      expect(result?.textContent).toContain("应用完成");
      expect(result?.textContent).toContain("回读校验");
    });
    expect(sonnerMocks.success).toHaveBeenCalledWith(expect.stringContaining("接入已应用"));
  });

  it("demo 下点击「恢复」：确认后调用 restoreAgentWiring 并展示恢复结果", async () => {
    vi.spyOn(window, "confirm").mockReturnValue(true);
    renderPanel();

    await screen.findByRole("button", { name: "恢复" });
    fireEvent.click(screen.getByRole("button", { name: "恢复" }));

    await waitFor(() => expect(agentMocks.restoreAgentWiring).toHaveBeenCalledWith("codex"));
    await waitFor(() => {
      const result = document.querySelector('[data-wiring-result="codex"]');
      expect(result?.textContent).toContain("恢复完成");
    });
  });
});
