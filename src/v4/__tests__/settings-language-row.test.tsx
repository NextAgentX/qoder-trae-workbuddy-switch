// @vitest-environment jsdom
// P6 · B4：设置页语言切换真实读写（界面立即生效 + 写后端 app_prefs.language）。
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import { currentLocale, setLocale } from "@/lib/i18n";
import { RealSettingsPage } from "../real/RealSettingsPage";

// 隔离 CompactModePanel 的 useV4Policies 数据依赖，本测试只验证语言行。
vi.mock("../features/policies/SettingsCompactPanel", () => ({
  CompactModePanel: () => <div data-role="compact-stub" />,
}));

const basePrefs = {
  close_to_tray: true,
  auth_in_app: true,
  watch_agent_sessions: false,
  legal_consent_at: 0,
  language: "" as "" | "zh" | "en",
};

const apiMocks = vi.hoisted(() => ({
  getAppPrefs: vi.fn(async () => ({
    close_to_tray: true,
    auth_in_app: true,
    watch_agent_sessions: false,
    legal_consent_at: 0,
    language: "" as "" | "zh" | "en",
  })),
  setAppPrefs: vi.fn(async (prefs: unknown) => prefs),
  getLaunchAtLoginEnabled: vi.fn(async () => true),
  listPlatformManifests: vi.fn(async () => []),
  listPlugins: vi.fn(async () => ({ plugins: [] })),
  getAutoBackupConfig: vi.fn(async () => ({ enabled: false })),
  openAccountsDir: vi.fn(async () => ""),
}));

vi.mock("@/lib/api", () => ({
  ...apiMocks,
  asError: (error: unknown) => String(error),
}));

beforeEach(() => {
  vi.clearAllMocks();
  HTMLElement.prototype.scrollIntoView ??= vi.fn();
  setLocale("zh");
});

afterEach(() => {
  cleanup();
  setLocale("zh");
});

async function choose(name: string) {
  const select = screen.getByRole("combobox", { name: "Interface language" });
  fireEvent.keyDown(select, { key: "Enter" });
  fireEvent.keyDown(await screen.findByRole("option", { name }), { key: "Enter" });
}

describe("RealSettingsPage 界面语言行（P6 · B4）", () => {
  it("点击 English：界面立即切英文并把 language=en 写入 app_prefs", async () => {
    render(
      <MemoryRouter>
        <RealSettingsPage />
      </MemoryRouter>,
    );

    // 等偏好读回（语言行之外，「启动与更新」卡片此时才渲染开关）
    await screen.findByText(/关闭窗口时最小化到托盘/);
    await choose("English");

    await waitFor(() => expect(currentLocale()).toBe("en"));
    await waitFor(() =>
      expect(apiMocks.setAppPrefs).toHaveBeenCalledWith(expect.objectContaining({ language: "en" })),
    );
    // 其它已知键随整份偏好透传，不被语言切换抹掉
    expect(apiMocks.setAppPrefs).toHaveBeenCalledWith(
      expect.objectContaining({ ...basePrefs, language: "en" }),
    );
  });

  it("点击 简体中文：界面切回中文并写入 language=zh", async () => {
    setLocale("en");
    render(
      <MemoryRouter>
        <RealSettingsPage />
      </MemoryRouter>,
    );

    await screen.findByText(/关闭窗口时最小化到托盘/);
    await choose("简体中文");

    await waitFor(() => expect(currentLocale()).toBe("zh"));
    await waitFor(() =>
      expect(apiMocks.setAppPrefs).toHaveBeenCalledWith(expect.objectContaining({ language: "zh" })),
    );
    expect(await screen.findByText("已保存")).toBeTruthy();
    expect(screen.getByRole("combobox", { name: "Interface language" }).textContent).toContain("简体中文");
  });

  it("保存失败明确仅本地生效，可重试", async () => {
    apiMocks.setAppPrefs.mockRejectedValueOnce(new Error("503"));
    render(<MemoryRouter><RealSettingsPage /></MemoryRouter>);
    await screen.findByText(/关闭窗口时最小化到托盘/);
    await choose("English");
    expect(await screen.findByText("Save failed · local only")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Save language" }));
    expect(await screen.findByText("Saved")).toBeTruthy();
    expect(apiMocks.setAppPrefs).toHaveBeenCalledTimes(2);
  });

  it("初读失败后重新读取，未取得完整偏好时不写默认值", async () => {
    apiMocks.getAppPrefs.mockRejectedValueOnce(new Error("503")).mockRejectedValueOnce(new Error("503"));
    render(<MemoryRouter><RealSettingsPage /></MemoryRouter>);
    await screen.findByText("仅本地生效");
    await choose("English");
    expect(await screen.findByText("Save failed · local only")).toBeTruthy();
    expect(apiMocks.setAppPrefs).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Save language" }));
    expect(await screen.findByText("Saved")).toBeTruthy();
    expect(apiMocks.setAppPrefs).toHaveBeenCalledWith({ ...basePrefs, language: "en" });
  });
});
