// @vitest-environment jsdom
/**
 * AgentWiringGuide · dsh 旧条目清理入口（v17 followup 独立验收补测）。
 *
 * 覆盖：
 *  ① desktop 下 dsh 行出现显式入口；二次确认后以 routes/refs/env 全 true 调 wrapper，
 *     成功后展示清理项数；确认文案说明三项范围与「不删新条目 / OAuth records」口径；
 *  ② 取消确认不调用 wrapper；
 *  ③ wrapper 失败时行内显示错误且不显示成功文案；
 *  ④ 非 desktop（web/demo）不渲染入口（dsh 目标行本身仍在）。
 *
 * mock 策略：`@/lib/api` 保留真实模块其余导出，仅替换 agent wiring 取数/清理与
 * `isDesktop` 环境开关；`sonner` 替换为静默 mock（失败路径同时走 toast.error）。
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { AgentWiringGuide } from "@/components/gateway/agent-wiring-guide";
import { agentWiringCleanupLegacy, getAgentWiringStatus, isDesktop } from "@/lib/api";

/** 构造 dsh 状态行；legacy 缺省为「探测到旧条目」，与桌面端真实返回对齐。 */
function dshStatus(legacy: { detected?: boolean; coexistence?: boolean } | null = {
  detected: true,
  coexistence: true,
}) {
  return {
    target: "dsh",
    name: "DeepSeek Harness",
    format: "yaml" as const,
    path: "~/.dsh/cordis.patch.yml",
    status: "wired" as const,
    fingerprint: null,
    appliedAt: null,
    driftEntries: [],
    legacy,
  };
}

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isDesktop: vi.fn(() => true),
    getAgentWiringStatus: vi.fn(async () => ({ targets: [dshStatus()] })),
    listUnifiedApiKeys: vi.fn(async () => ({ keys: [] })),
    agentWiringCleanupLegacy: vi.fn(async () => ({
      target: "dsh",
      name: "DeepSeek Harness",
      cleaned: true,
      removed: { routes: ["web"], refs: ["BUDDY_SWITCH_API_KEY"], env: [] },
      removedCount: 2,
    })),
  };
});

vi.mock("sonner", () => ({ toast: { error: vi.fn(), success: vi.fn() } }));

const mockedCleanup = vi.mocked(agentWiringCleanupLegacy);
const mockedIsDesktop = vi.mocked(isDesktop);
const mockedGetStatus = vi.mocked(getAgentWiringStatus);

function renderGuide() {
  // 注意：React 保留 prop `key` 不会进入组件 props，测试里不传 key；
  // 组件对缺失 key 有空串默认值，清理入口不依赖 Key。
  return render(
    <AgentWiringGuide
      baseUrl="http://127.0.0.1:57892/v1"
      model="wb-test-model"
    />,
  );
}

async function clickCleanupButton(): Promise<HTMLElement> {
  const button = await screen.findByRole("button", { name: /清理旧/ });
  fireEvent.click(button);
  return button;
}

beforeEach(() => {
  mockedCleanup.mockReset();
  mockedIsDesktop.mockReturnValue(true);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("AgentWiringGuide dsh 旧条目清理入口", () => {
  it("desktop 下 dsh 行显示入口；确认后以 routes/refs/env 全 true 调 wrapper 并展示清理项数", async () => {
    mockedCleanup.mockResolvedValue({
      target: "dsh",
      name: "DeepSeek Harness",
      cleaned: true,
      removed: { routes: ["web"], refs: ["BUDDY_SWITCH_API_KEY"], env: [] },
      removedCount: 2,
    });
    const confirmSpy = vi.spyOn(window, "confirm").mockReturnValue(true);

    renderGuide();
    await clickCleanupButton();

    // 二次确认文案必须交代三项范围与安全口径（records: 保留 + multica 白名单边界）。
    expect(confirmSpy).toHaveBeenCalledTimes(1);
    const confirmMessage = String(confirmSpy.mock.calls[0]?.[0] ?? "");
    expect(confirmMessage).toContain("BUDDY_SWITCH_API_KEY");
    expect(confirmMessage).toContain("records:");
    expect(confirmMessage).toContain("multica");

    await waitFor(() => expect(mockedCleanup).toHaveBeenCalledTimes(1));
    expect(mockedCleanup).toHaveBeenCalledWith("dsh", {
      routes: true,
      refs: true,
      env: true,
    });
    expect(await screen.findByText(/已清理 2 项/)).toBeTruthy();
  });

  it("取消二次确认时不调用 wrapper", async () => {
    vi.spyOn(window, "confirm").mockReturnValue(false);

    renderGuide();
    await clickCleanupButton();

    expect(mockedCleanup).not.toHaveBeenCalled();
  });

  it("wrapper 失败时显示错误且不显示成功文案", async () => {
    mockedCleanup.mockRejectedValue(new Error("清理旧接入条目失败: boom"));
    vi.spyOn(window, "confirm").mockReturnValue(true);

    renderGuide();
    await clickCleanupButton();

    expect(await screen.findByText(/boom/)).toBeTruthy();
    expect(screen.queryByText(/已清理/)).toBeNull();
  });

  it("非 desktop（web/demo）不渲染清理入口，但 dsh 目标行仍在", () => {
    mockedIsDesktop.mockReturnValue(false);

    renderGuide();

    expect(screen.queryByRole("button", { name: /清理旧/ })).toBeNull();
    expect(screen.getByText("DeepSeek Harness")).toBeTruthy();
  });

  it("legacy.detected=false（无旧条目）时隐藏清理入口，dsh 目标行仍在", async () => {
    mockedGetStatus.mockResolvedValueOnce({
      targets: [dshStatus({ detected: false, coexistence: false })],
    });

    renderGuide();

    expect(await screen.findByText("DeepSeek Harness")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /清理旧/ })).toBeNull();
  });

  it("探测未返回（legacy=null）或 dsh 状态缺失时均不渲染入口（不臆造）", async () => {
    mockedGetStatus.mockResolvedValueOnce({ targets: [dshStatus(null)] });
    const first = renderGuide();
    expect(await screen.findByText("DeepSeek Harness")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /清理旧/ })).toBeNull();
    first.unmount();

    mockedGetStatus.mockResolvedValueOnce({ targets: [] });
    renderGuide();
    await waitFor(() => expect(mockedGetStatus).toHaveBeenCalledTimes(2));
    expect(screen.queryByRole("button", { name: /清理旧/ })).toBeNull();
  });

  it("apiKey prop 传入明文后写入按钮启用；不传时保持置灰（key 是 React 保留 prop）", async () => {
    // 不传 apiKey：写入按钮（预检/一键接入/测通）置灰。
    const first = renderGuide();
    const greyed = await screen.findAllByRole("button", { name: "预检" });
    expect(greyed.some((b) => (b as HTMLButtonElement).disabled)).toBe(true);
    first.unmount();

    // 经 apiKey 传明文：所有目标的写入按钮启用。
    render(
      <AgentWiringGuide
        baseUrl="http://127.0.0.1:57892/v1"
        apiKey="sk-test-plaintext"
        model="wb-test-model"
      />,
    );
    const enabled = await screen.findAllByRole("button", { name: "预检" });
    expect(enabled.length).toBeGreaterThan(0);
    await waitFor(() => {
      expect(enabled.every((b) => !(b as HTMLButtonElement).disabled)).toBe(true);
    });
  });
});
