// @vitest-environment jsdom
// B5 补测 A1-05：V4Companion 真实模式（isDemoMode=false）且网关从未加载时，
// 今日请求 / 在池账号显示「—」，不得回退展示 demo 种子数字 1,284；demo 模式仍显示 1,284。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";

import { V4Companion } from "../V4Companion";
import { useV4Store } from "../store";

const apiMocks = vi.hoisted(() => ({
  isDemoMode: vi.fn(),
}));
vi.mock("@/lib/api", () => ({ ...apiMocks }));

// 网关 store 用一个可注入状态的 selector hook 替代，避免依赖真实 store 的轮询。
const gwState = { logs: [] as unknown[], lastLoadedAt: 0 };
const gatewayMocks = vi.hoisted(() => ({ useGatewayStore: vi.fn() }));
vi.mock("@/stores/gateway", () => ({ useGatewayStore: gatewayMocks.useGatewayStore }));

beforeEach(() => {
  vi.clearAllMocks();
  gwState.logs = [];
  gwState.lastLoadedAt = 0;
  gatewayMocks.useGatewayStore.mockImplementation((selector: (s: typeof gwState) => unknown) => selector(gwState));
  useV4Store.setState({ companion: true });
});

afterEach(() => {
  cleanup();
  useV4Store.setState({ companion: false });
});

describe("V4Companion · A1-05 真实模式空数据占位", () => {
  it("真实模式无网关数据：显示「—」，不显示 demo 的 1,284", () => {
    apiMocks.isDemoMode.mockReturnValue(false);
    render(<V4Companion accounts={[]} gwRunning={false} navigate={vi.fn()} />);

    const root = screen.getByTestId("v4-companion");
    expect(root.textContent).toContain("—");
    expect(root.textContent).not.toContain("1,284");
  });

  it("demo 模式：仍展示种子数字 1,284", () => {
    apiMocks.isDemoMode.mockReturnValue(true);
    render(<V4Companion accounts={[]} gwRunning={true} navigate={vi.fn()} />);

    const root = screen.getByTestId("v4-companion");
    expect(root.textContent).toContain("1,284");
  });
});
