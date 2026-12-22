// @vitest-environment jsdom
// 第四轮任务 2：三个 orphan 抽屉 case 处置——
//  - help：V4App 顶栏「帮助」静态字面量打开（登记脚本守护），V4Drawers 渲染 help 抽屉；
//  - profile-local：RealSettingsPage「查看个人覆写层」点击 → store.drawer.type；V4Drawers 渲染；
//  - diff：硬编码 demo 假差异抽屉已删除，预置 type=diff 不再渲染任何抽屉。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import { useV4Store } from "../store";
import { V4Drawers } from "../V4Drawers";
import { RealSettingsPage } from "../real/RealSettingsPage";

// 隔离 CompactModePanel 的 useV4Policies 数据依赖，本测试只验证设置页入口。
vi.mock("../features/policies/SettingsCompactPanel", () => ({
  CompactModePanel: () => <div data-role="compact-stub" />,
}));

const apiMocks = vi.hoisted(() => ({
  getAppPrefs: vi.fn(async () => ({ close_to_tray: true, auth_in_app: false })),
  getLaunchAtLoginEnabled: vi.fn(async () => true),
  listPlatformManifests: vi.fn(async () => []),
  listPlugins: vi.fn(async () => ({ plugins: [] })),
  getAutoBackupConfig: vi.fn(async () => ({ enabled: false })),
}));
vi.mock("@/lib/api", () => ({ ...apiMocks }));

beforeEach(() => {
  vi.clearAllMocks();
  useV4Store.setState({ drawer: null });
});

afterEach(() => {
  cleanup();
  useV4Store.setState({ drawer: null });
});

describe("profile-local 入口（RealSettingsPage → store.drawer.type）", () => {
  it("点击「查看个人覆写层」写入静态 drawer type，并由 V4Drawers 渲染抽屉", async () => {
    render(
      <MemoryRouter>
        <RealSettingsPage />
      </MemoryRouter>,
    );

    const btn = await screen.findByRole("button", { name: /查看个人覆写层/ });
    expect(btn.getAttribute("data-act")).toBe("open-profile-local");
    fireEvent.click(btn);

    await waitFor(() => expect(useV4Store.getState().drawer?.type).toBe("profile-local"));

    render(<V4Drawers accounts={[]} navigate={vi.fn()} />);
    await waitFor(() => expect(document.querySelector('[data-role="profile-local"]')).toBeTruthy());
  });
});

describe("help 抽屉（V4Drawers case 渲染）", () => {
  it("drawer.type=help 时渲染「帮助」抽屉，内容引导到边界说明", () => {
    useV4Store.setState({ drawer: { type: "help" } });
    render(<V4Drawers accounts={[]} navigate={vi.fn()} />);

    const dialog = screen.getByRole("dialog", { name: "帮助" });
    expect(dialog).toBeTruthy();
    expect(dialog.textContent).toContain("边界说明");
  });
});

describe("diff 抽屉已删除", () => {
  it("预置已移除的 type=diff 时 switch 走 default，不渲染抽屉", () => {
    useV4Store.setState({ drawer: { type: "diff" } as unknown as ReturnType<typeof useV4Store.getState>["drawer"] });
    render(<V4Drawers accounts={[]} navigate={vi.fn()} />);
    expect(document.querySelector("[role='dialog']")).toBeNull();
  });
});
