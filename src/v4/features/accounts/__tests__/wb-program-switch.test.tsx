// @vitest-environment jsdom
// v4 账号页 · WorkBuddy 程序位切换（WB / IDE / CLI / VSC / JB）：
// 补齐旧版账号卡页脚的程序位切换行 —— 当前位只读 ✓、已接入位可切（走统一确认抽屉）、
// 未检测到给引导、CLI 网关模式置灰、详情抽屉「切换到此账号」。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import { AccountsPage } from "../../../pages/AccountsPage";
import { V4Drawers } from "../../../V4Drawers";
import { useV4Store } from "../../../store";
import { defaultAgentEnabled } from "../../plugins/agent-filter";
import { useAgentPluginStore } from "../../plugins/useAgentPluginStore";
import type { V4Account } from "../../../useAccountsData";
import * as api from "@/lib/api";

const accountsMocks = vi.hoisted(() => ({ useV4AccountsShared: vi.fn() }));

vi.mock("../../../useAccountsData", () => ({
  useV4AccountsShared: accountsMocks.useV4AccountsShared,
}));

const toastMocks = vi.hoisted(() => ({
  info: vi.fn(),
  success: vi.fn(),
  error: vi.fn(),
  loading: vi.fn(() => "toast-1"),
}));
vi.mock("sonner", () => ({ toast: toastMocks }));

vi.mock("@/lib/api", async () => {
  const actual = await vi.importActual<typeof import("@/lib/api")>("@/lib/api");
  return {
    ...actual,
    isDemoMode: () => false,
    accountTrashList: vi.fn(async () => ({ entries: [] })),
    getCodebuddyCliStatus: vi.fn(),
    getCodebuddyCnIdeStatus: vi.fn(),
    getVscodeCodebuddyPluginStatus: vi.fn(),
    getJetbrainsCodebuddyPluginStatus: vi.fn(),
    switchCodebuddyCliAccount: vi.fn(async () => ({
      ok: true, configured: true, synced: true, message: "CLI 已更新",
    })),
    switchCodebuddyCnIdeAccount: vi.fn(async () => ({
      ok: true, account: "u2", accountId: "u2", message: "IDE 已更新",
    })),
    switchVscodeCodebuddyPluginAccount: vi.fn(async () => ({
      ok: true, account: "u2", accountId: "u2", message: "VSC 已更新",
    })),
    switchJetbrainsCodebuddyPluginAccount: vi.fn(async () => ({
      ok: true, account: "u2", accountId: "u2", message: "JB 已更新",
    })),
  };
});

const CLI_STATUS = {
  configured: true,
  settingsPresent: true,
  helperPresent: true,
  helperSupportsAccountIds: true,
  activeIndex: 0,
  activeAccountId: "u1",
  activeAccountName: "alpha",
  accountCount: 2,
  statePath: "/tmp/cli.json",
};
const IDE_STATUS = {
  installed: true,
  running: true,
  dataDir: "/tmp/ide",
  dbPath: "/tmp/ide/db",
  dbExists: true,
  appPath: "/app",
  activeAccountId: "u1",
  activeAccountName: "alpha",
};
const VSCODE_STATUS = {
  installed: true,
  extensionInstalled: true,
  running: false,
  loggedIn: true,
  dataDir: "/tmp/code",
  dbPath: "/tmp/code/db",
  dbExists: true,
  activeAccountId: null,
  activeAccountName: null,
};
const JETBRAINS_STATUS = {
  installed: true,
  pluginInstalled: true,
  running: false,
  loggedIn: false,
  configRoot: "/tmp/jb",
  targets: [],
  activeAccountId: null,
  activeAccountName: null,
};

function account(over: Partial<V4Account> = {}): V4Account {
  return {
    ref: "wb-cn:u1",
    scope: "wb-cn",
    platform: "workbuddy",
    name: "alpha@example.com",
    subtitle: "",
    credits: "1,200",
    state: "正常",
    tone: "ok",
    note: "",
    current: false,
    cooling: false,
    needsRelogin: false,
    external: false,
    checkedIn: null,
    expiring: false,
    expiringCredits: null,
    expiringAt: null,
    rawId: "u1",
    ...over,
  };
}

const alpha = account({ ref: "wb-cn:u1", rawId: "u1", name: "alpha@example.com", current: true });
const beta = account({ ref: "wb-cn:u2", rawId: "u2", name: "beta@example.com", current: false });

const reload = vi.fn(async () => {});

function renderPage(accounts: V4Account[]) {
  accountsMocks.useV4AccountsShared.mockReturnValue({ accounts, loading: false, reload });
  return render(
    <MemoryRouter initialEntries={["/v4/accounts"]}>
      <AccountsPage />
      <V4Drawers accounts={accounts} navigate={vi.fn()} reload={reload} />
    </MemoryRouter>,
  );
}

function cardRow(ref: string): HTMLElement {
  const row = document.querySelector<HTMLElement>(
    `[data-role="account-program-row"][data-account="${ref}"]`,
  );
  expect(row).toBeTruthy();
  return row!;
}

beforeEach(() => {
  vi.clearAllMocks();
  useV4Store.setState({
    drawer: null,
    accountPlatform: "all",
    accountAgent: "all",
    accountFilter: "all",
    accountQuery: "",
    accountView: "cards",
  });
  useAgentPluginStore.setState({ enabled: defaultAgentEnabled(), quotaAgent: "all" });
  vi.mocked(api.getCodebuddyCliStatus).mockResolvedValue(CLI_STATUS as never);
  vi.mocked(api.getCodebuddyCnIdeStatus).mockResolvedValue(IDE_STATUS as never);
  vi.mocked(api.getVscodeCodebuddyPluginStatus).mockResolvedValue(VSCODE_STATUS as never);
  vi.mocked(api.getJetbrainsCodebuddyPluginStatus).mockResolvedValue(JETBRAINS_STATUS as never);
});

afterEach(() => cleanup());

describe("AccountsPage · WorkBuddy 程序位切换行（旧版能力）", () => {
  it("WorkBuddy 卡片渲染 WB / IDE / CLI / VSC / JB 五个程序位，当前位只读 ✓", async () => {
    renderPage([alpha, beta]);

    const alphaRow = cardRow("wb-cn:u1");
    await waitFor(() => expect(alphaRow.querySelector('[data-program-active="ide"]')).toBeTruthy());
    // alpha 是 WB / IDE / CLI 的当前账号
    expect(alphaRow.querySelector('[data-program-active="wb"]')).toBeTruthy();
    expect(alphaRow.querySelector('[data-program-active="cli"]')).toBeTruthy();
    // VSC / JB 未绑定 alpha ⇒ 是「可切换」按钮而不是当前位
    expect(alphaRow.querySelector('[data-program-active="vscode"]')).toBeNull();
    expect(alphaRow.querySelector('[data-act="program-switch|vscode|wb-cn:u1"]')).toBeTruthy();
    expect(alphaRow.querySelector('[data-act="program-switch|jetbrains|wb-cn:u1"]')).toBeTruthy();
    expect([...alphaRow.querySelectorAll(".prog")].map((el) => el.textContent?.trim())).toEqual([
      "WB", "IDE", "CLI", "VSC", "JB",
    ]);

    const betaRow = cardRow("wb-cn:u2");
    expect(betaRow.querySelector('[data-program-active="wb"]')).toBeNull();
    expect(betaRow.querySelector('[data-act="program-switch|wb|wb-cn:u2"]')).toBeTruthy();
    for (const slot of ["ide", "cli", "vscode", "jetbrains"]) {
      expect(betaRow.querySelector(`[data-act="program-switch|${slot}|wb-cn:u2"]`)).toBeTruthy();
    }
  });

  it("点 IDE 位先弹统一重启确认（默认自动重开），确认后调用 switchCodebuddyCnIdeAccount(id, true)", async () => {
    renderPage([alpha, beta]);
    await waitFor(() => expect(cardRow("wb-cn:u2").querySelector('[data-act="program-switch|ide|wb-cn:u2"]')).toBeTruthy());

    fireEvent.click(document.querySelector('[data-act="program-switch|ide|wb-cn:u2"]')!);

    const overlay = document.querySelector('[data-role="program-switch-confirm"]');
    expect(overlay).toBeTruthy();
    expect(overlay!.textContent).toContain("CodeBuddy IDE");
    expect(overlay!.textContent).toContain("beta@example.com");
    expect(overlay!.textContent).toContain("未保存的文件可能丢失");
    const checkbox = overlay!.querySelector<HTMLInputElement>('[data-role="program-switch-auto-reopen"] input')!;
    expect(checkbox.checked).toBe(true);

    fireEvent.click(overlay!.querySelector('[data-act="program-switch-confirm"]')!);

    await waitFor(() => expect(api.switchCodebuddyCnIdeAccount).toHaveBeenCalledWith("u2", true));
    await waitFor(() => expect(reload).toHaveBeenCalled());
    expect(overlay!.isConnected).toBe(false);
    expect(toastMocks.success).toHaveBeenCalled();
  });

  it("取消勾选「自动重开」后确认：restart 传 false，且提示不改口说「并重启」", async () => {
    renderPage([alpha, beta]);
    await waitFor(() => expect(cardRow("wb-cn:u2").querySelector('[data-act="program-switch|vscode|wb-cn:u2"]')).toBeTruthy());

    fireEvent.click(document.querySelector('[data-act="program-switch|vscode|wb-cn:u2"]')!);
    const overlay = document.querySelector('[data-role="program-switch-confirm"]')!;
    const checkbox = overlay.querySelector<HTMLInputElement>('[data-role="program-switch-auto-reopen"] input')!;
    fireEvent.click(checkbox);
    expect(checkbox.checked).toBe(false);
    expect(overlay.textContent).toContain("稍后需手动重新打开客户端");

    fireEvent.click(overlay.querySelector('[data-act="program-switch-confirm"]')!);
    await waitFor(() => expect(api.switchVscodeCodebuddyPluginAccount).toHaveBeenCalledWith("u2", false));
    // loading toast 的描述不能写「并重启」
    const loadingDesc = (toastMocks.loading.mock.calls[0] as unknown[])[1] as { description?: string };
    expect(loadingDesc.description).not.toContain("并重启");
  });

  it("CLI 位：确认抽屉不渲染「自动重开」勾选，确认后调用 switchCodebuddyCliAccount(id)", async () => {
    renderPage([alpha, beta]);
    await waitFor(() => expect(cardRow("wb-cn:u2").querySelector('[data-act="program-switch|cli|wb-cn:u2"]')).toBeTruthy());

    fireEvent.click(document.querySelector('[data-act="program-switch|cli|wb-cn:u2"]')!);
    const overlay = document.querySelector('[data-role="program-switch-confirm"]')!;
    expect(overlay.querySelector('[data-role="program-switch-auto-reopen"]')).toBeNull();
    expect(overlay.textContent).toContain("当前 CLI 会话会中断");
    const confirmBtn = overlay.querySelector<HTMLButtonElement>('[data-act="program-switch-confirm"]')!;
    expect(confirmBtn.textContent).toBe("仍要切换");

    fireEvent.click(confirmBtn);
    await waitFor(() => expect(api.switchCodebuddyCliAccount).toHaveBeenCalledWith("u2"));
    expect(api.switchCodebuddyCnIdeAccount).not.toHaveBeenCalled();
  });

  it("未检测到的程序位仍可点：给出针对性引导，而不是点不动的灰按钮", async () => {
    vi.mocked(api.getCodebuddyCnIdeStatus).mockResolvedValue({ ...IDE_STATUS, installed: false } as never);
    vi.mocked(api.getVscodeCodebuddyPluginStatus).mockResolvedValue(
      { ...VSCODE_STATUS, extensionInstalled: false } as never,
    );
    vi.mocked(api.getJetbrainsCodebuddyPluginStatus).mockResolvedValue(
      { ...JETBRAINS_STATUS, pluginInstalled: false } as never,
    );
    renderPage([alpha, beta]);

    const guideBtn = await waitFor(() => {
      const el = document.querySelector<HTMLButtonElement>('[data-act="program-guide|ide|wb-cn:u2"]');
      expect(el).toBeTruthy();
      return el!;
    });
    expect(guideBtn.classList.contains("off")).toBe(true);
    expect(guideBtn.disabled).toBe(false);
    fireEvent.click(guideBtn);
    expect(toastMocks.info).toHaveBeenCalledWith(expect.stringContaining("未检测到 CodeBuddy IDE"));
    expect(document.querySelector('[data-role="program-switch-confirm"]')).toBeNull();
  });

  it("CLI 已走本机网关：CLI 位置灰且说明原因，不弹确认抽屉", async () => {
    vi.mocked(api.getCodebuddyCliStatus).mockResolvedValue({
      ...CLI_STATUS,
      gatewayMode: "http://127.0.0.1:8787",
    } as never);
    renderPage([alpha, beta]);

    const row = cardRow("wb-cn:u2");
    await waitFor(() => {
      // 网关模式下 CLI 不是「可切换按钮」（无 data-act），而是 disabled 的说明位
      const cli = [...row.querySelectorAll<HTMLButtonElement>(".prog")].find((el) => el.textContent?.trim() === "CLI");
      expect(cli).toBeTruthy();
      expect(cli!.disabled).toBe(true);
      expect(cli!.title).toContain("CLI 已走本机网关");
    });
    expect(row.querySelector('[data-act="program-switch|cli|wb-cn:u2"]')).toBeNull();
  });

  it("详情抽屉内提供「程序位 · 切换到此账号」区块", async () => {
    renderPage([alpha, beta]);
    useV4Store.setState({ drawer: { type: "account", payload: "wb-cn:u2" } });
    await waitFor(() => expect(document.querySelector('[data-role="account-detail-program-switch"]')).toBeTruthy());
    const section = document.querySelector('[data-role="account-detail-program-switch"]')!;
    expect(section.querySelectorAll(".prog").length).toBe(5);

    // 在抽屉里点 IDE 位 → 叠加确认抽屉 → 确认 → 调 API
    fireEvent.click(section.querySelector('[data-act="program-switch|ide|wb-cn:u2"]')!);
    const confirm = document.querySelector('[data-role="program-switch-confirm"]')!;
    fireEvent.click(confirm.querySelector('[data-act="program-switch-confirm"]')!);
    await waitFor(() => expect(api.switchCodebuddyCnIdeAccount).toHaveBeenCalledWith("u2", true));
  });
});