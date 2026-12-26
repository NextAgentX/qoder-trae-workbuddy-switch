// @vitest-environment jsdom
// 单卡「设为当前 / 签到」per-account 在途态：同一账号在途期间防重复提交（early return），
// 其它账号按钮不受影响；成功 / 失败（reject）后 pending 必须在 finally 清理并恢复可点。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { toast } from "sonner";

import { AccountsPage } from "../../../pages/AccountsPage";
import { V4Drawers } from "../../../V4Drawers";
import { useV4Store } from "../../../store";
import { defaultAgentEnabled } from "../../plugins/agent-filter";
import { useAgentPluginStore } from "../../plugins/useAgentPluginStore";
import type { V4Account } from "../../../useAccountsData";

const accountsMocks = vi.hoisted(() => ({
  useV4AccountsShared: vi.fn(),
}));

const apiMocks = vi.hoisted(() => ({
  switchAccount: vi.fn(),
  traeSwitchAccount: vi.fn(),
  traeCheckin: vi.fn(),
  traeRefreshCredits: vi.fn(async () => ({})),
  qoderSwitchAccount: vi.fn(),
  qoderCheckinClaim: vi.fn(),
}));

vi.mock("sonner", () => {
  const toast = Object.assign(vi.fn(), {
    success: vi.fn(),
    error: vi.fn(),
    message: vi.fn(),
    info: vi.fn(),
  });
  return { toast };
});

vi.mock("../../../useAccountsData", () => ({
  useV4AccountsShared: accountsMocks.useV4AccountsShared,
}));

vi.mock("@/lib/api", async () => {
  const actual = await vi.importActual<typeof import("@/lib/api")>("@/lib/api");
  return {
    ...actual,
    isDemoMode: () => false,
    accountTrashList: vi.fn(async () => ({ entries: [] })),
    switchAccount: apiMocks.switchAccount,
    traeSwitchAccount: apiMocks.traeSwitchAccount,
    traeCheckin: apiMocks.traeCheckin,
    traeRefreshCredits: apiMocks.traeRefreshCredits,
    qoderSwitchAccount: apiMocks.qoderSwitchAccount,
    qoderCheckinClaim: apiMocks.qoderCheckinClaim,
  };
});

function baseAccount(ref: string, over: Partial<V4Account>): V4Account {
  return {
    ref,
    scope: "trae-cn",
    platform: "trae",
    name: ref,
    subtitle: "",
    credits: "—",
    state: "可用",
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
    ...over,
  };
}

function traeAccount(ref: string, over: Partial<V4Account>): V4Account {
  return baseAccount(ref, over);
}

function wbAccount(ref: string, over: Partial<V4Account>): V4Account {
  return baseAccount(ref, { platform: "workbuddy", scope: "wb-cn", ...over });
}

function qoderAccount(ref: string, over: Partial<V4Account>): V4Account {
  return baseAccount(ref, { platform: "qoder", scope: "qoder-cn", programId: "qoder-desktop", ...over });
}

function deferred() {
  let resolve!: (v?: unknown) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<unknown>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}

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

function button(act: string): HTMLButtonElement {
  return document.querySelector<HTMLButtonElement>(`[data-act="${act}"]`)!;
}

beforeEach(() => {
  vi.resetAllMocks();
  apiMocks.traeRefreshCredits.mockResolvedValue({});
  reload.mockResolvedValue(undefined);
  useV4Store.setState({ drawer: null, accountPlatform: "all", accountAgent: "all", accountFilter: "all", accountQuery: "" });
  useAgentPluginStore.setState({ enabled: defaultAgentEnabled(), quotaAgent: "all" });
});

afterEach(() => cleanup());

describe("AccountsPage · 单卡在途防重入", () => {
  it("「设为当前」：在途禁用 + aria-busy，重复点击只发一次请求，其它账号可点，resolve 后恢复", async () => {
    const a = traeAccount("trae-cn:u1", { name: "甲" });
    const b = traeAccount("trae-cn:u2", { name: "乙" });
    renderPage([a, b]);

    const pending = deferred();
    apiMocks.traeSwitchAccount.mockReturnValue(pending.promise);

    const useA = button("account-use|trae-cn:u1");
    fireEvent.click(useA);
    await waitFor(() => expect(useA.disabled).toBe(true));
    expect(useA.getAttribute("aria-busy")).toBe("true");
    expect(useA.textContent).toContain("切换中");

    // 在途期间重复点击，不再次发请求。
    fireEvent.click(useA);
    expect(apiMocks.traeSwitchAccount).toHaveBeenCalledTimes(1);

    // 其它账号按钮不受影响。
    const useB = button("account-use|trae-cn:u2");
    expect(useB.disabled).toBe(false);

    pending.resolve({});
    await waitFor(() => expect(useA.disabled).toBe(false));
    expect(useA.getAttribute("aria-busy")).toBeNull();
    expect(useA.textContent).toContain("设为当前");
  });

  it("「签到」：在途禁用 + aria-busy，重复点击只发一次请求，其它账号可点，resolve 后恢复", async () => {
    const a = traeAccount("trae-cn:u1", { name: "甲" });
    const b = traeAccount("trae-cn:u2", { name: "乙" });
    renderPage([a, b]);

    const pending = deferred();
    apiMocks.traeCheckin.mockReturnValue(pending.promise);

    const checkinA = button("account-checkin|trae-cn:u1");
    fireEvent.click(checkinA);
    await waitFor(() => expect(checkinA.disabled).toBe(true));
    expect(checkinA.getAttribute("aria-busy")).toBe("true");
    expect(checkinA.textContent).toContain("签到中");

    fireEvent.click(checkinA);
    expect(apiMocks.traeCheckin).toHaveBeenCalledTimes(1);

    const checkinB = button("account-checkin|trae-cn:u2");
    expect(checkinB.disabled).toBe(false);

    pending.resolve({});
    await waitFor(() => expect(checkinA.disabled).toBe(false));
    expect(checkinA.getAttribute("aria-busy")).toBeNull();
    expect(checkinA.textContent).toContain("签到");
  });

  it("「签到」失败（reject）：失败 toast 保留，pending 清理后按钮恢复可点、aria-busy 清除", async () => {
    const a = traeAccount("trae-cn:u1", { name: "甲" });
    renderPage([a]);

    apiMocks.traeCheckin.mockRejectedValue(new Error("boom"));

    const checkinA = button("account-checkin|trae-cn:u1");
    fireEvent.click(checkinA);

    await waitFor(() =>
      expect(toast).toHaveBeenCalledWith(expect.stringContaining("签到失败")),
    );
    await waitFor(() => expect(checkinA.disabled).toBe(false));
    expect(checkinA.getAttribute("aria-busy")).toBeNull();
    expect(checkinA.textContent).toContain("签到");
  });

  it("WB 主程序位「设为当前」：WB 槽位在途禁用 + aria-busy + 「切换中…」，重复点击只发一次 switchAccount，resolve 后恢复", async () => {
    const a = wbAccount("wb-cn:u1", { name: "甲", rawId: "u1" });
    renderPage([a]);

    const pending = deferred();
    apiMocks.switchAccount.mockReturnValue(pending.promise);

    const wbBtn = button("program-switch|wb|wb-cn:u1");
    fireEvent.click(wbBtn);
    await waitFor(() => expect(wbBtn.disabled).toBe(true));
    expect(wbBtn.getAttribute("aria-busy")).toBe("true");
    expect(wbBtn.textContent).toContain("切换中");

    fireEvent.click(wbBtn);
    expect(apiMocks.switchAccount).toHaveBeenCalledTimes(1);

    pending.resolve({});
    await waitFor(() => expect(wbBtn.disabled).toBe(false));
    expect(wbBtn.getAttribute("aria-busy")).toBeNull();
    expect(wbBtn.textContent).toContain("WB");
  });

  it("Qoder「设为当前」：在途禁用 + aria-busy，重复点击只发一次 qoderSwitchAccount，resolve 后恢复", async () => {
    const a = qoderAccount("qoder-cn:u1", { name: "甲", rawId: "u1" });
    renderPage([a]);

    const pending = deferred();
    apiMocks.qoderSwitchAccount.mockReturnValue(pending.promise);

    const useA = button("account-use|qoder-cn:u1");
    fireEvent.click(useA);
    await waitFor(() => expect(useA.disabled).toBe(true));
    expect(useA.getAttribute("aria-busy")).toBe("true");
    expect(useA.textContent).toContain("切换中");

    fireEvent.click(useA);
    expect(apiMocks.qoderSwitchAccount).toHaveBeenCalledTimes(1);

    pending.resolve({});
    await waitFor(() => expect(useA.disabled).toBe(false));
    expect(useA.getAttribute("aria-busy")).toBeNull();
    expect(useA.textContent).toContain("设为当前");
  });

  it("Qoder「签到」：在途禁用 + aria-busy，重复点击只发一次 qoderCheckinClaim，resolve 后恢复", async () => {
    const a = qoderAccount("qoder-cn:u1", { name: "甲", rawId: "u1" });
    renderPage([a]);

    const pending = deferred();
    apiMocks.qoderCheckinClaim.mockReturnValue(pending.promise);

    const checkinA = button("account-checkin|qoder-cn:u1");
    fireEvent.click(checkinA);
    await waitFor(() => expect(checkinA.disabled).toBe(true));
    expect(checkinA.getAttribute("aria-busy")).toBe("true");
    expect(checkinA.textContent).toContain("签到中");

    fireEvent.click(checkinA);
    expect(apiMocks.qoderCheckinClaim).toHaveBeenCalledTimes(1);

    pending.resolve({});
    await waitFor(() => expect(checkinA.disabled).toBe(false));
    expect(checkinA.getAttribute("aria-busy")).toBeNull();
    expect(checkinA.textContent).toContain("签到");
  });

  it("WB 主程序位「设为当前」失败（reject）：失败 toast 保留，pending 清理后恢复可点", async () => {
    const a = wbAccount("wb-cn:u1", { name: "甲", rawId: "u1" });
    renderPage([a]);

    apiMocks.switchAccount.mockRejectedValue(new Error("boom"));

    const wbBtn = button("program-switch|wb|wb-cn:u1");
    fireEvent.click(wbBtn);

    await waitFor(() => expect(toast).toHaveBeenCalledWith(expect.stringContaining("切换失败")));
    await waitFor(() => expect(wbBtn.disabled).toBe(false));
    expect(wbBtn.getAttribute("aria-busy")).toBeNull();
    expect(wbBtn.textContent).toContain("WB");
  });

  it("Qoder「设为当前」失败（reject）：失败 toast 保留，pending 清理后恢复可点", async () => {
    const a = qoderAccount("qoder-cn:u1", { name: "甲", rawId: "u1" });
    renderPage([a]);

    apiMocks.qoderSwitchAccount.mockRejectedValue(new Error("boom"));

    const useA = button("account-use|qoder-cn:u1");
    fireEvent.click(useA);

    await waitFor(() => expect(toast).toHaveBeenCalledWith(expect.stringContaining("切换失败")));
    await waitFor(() => expect(useA.disabled).toBe(false));
    expect(useA.getAttribute("aria-busy")).toBeNull();
    expect(useA.textContent).toContain("设为当前");
  });

  it("Qoder「签到」失败（reject）：失败 toast 保留，pending 清理后恢复可点", async () => {
    const a = qoderAccount("qoder-cn:u1", { name: "甲", rawId: "u1" });
    renderPage([a]);

    apiMocks.qoderCheckinClaim.mockRejectedValue(new Error("boom"));

    const checkinA = button("account-checkin|qoder-cn:u1");
    fireEvent.click(checkinA);

    await waitFor(() => expect(toast).toHaveBeenCalledWith(expect.stringContaining("签到失败")));
    await waitFor(() => expect(checkinA.disabled).toBe(false));
    expect(checkinA.getAttribute("aria-busy")).toBeNull();
    expect(checkinA.textContent).toContain("签到");
  });

  it("账号详情抽屉里的 WB 槽位：点击后在途禁用 + aria-busy + 「切换中…」，重复点击只发一次 switchAccount", async () => {
    const a = wbAccount("wb-cn:u1", { name: "甲", rawId: "u1", current: false });
    renderPage([a]);

    fireEvent.click(button("open-account|wb-cn:u1"));
    await waitFor(() => expect(document.querySelector('[data-role="account-detail"]')).toBeTruthy());

    const drawer = document.querySelector<HTMLElement>('[data-role="account-detail"]')!;
    const drawerWb = drawer.querySelector<HTMLButtonElement>('[data-act="program-switch|wb|wb-cn:u1"]');
    expect(drawerWb).toBeTruthy();

    const pending = deferred();
    apiMocks.switchAccount.mockReturnValue(pending.promise);

    fireEvent.click(drawerWb!);
    await waitFor(() => expect(drawerWb!.disabled).toBe(true));
    expect(drawerWb!.getAttribute("aria-busy")).toBe("true");
    expect(drawerWb!.textContent).toContain("切换中");

    fireEvent.click(drawerWb!);
    expect(apiMocks.switchAccount).toHaveBeenCalledTimes(1);

    pending.resolve({});
    await waitFor(() => expect(drawerWb!.disabled).toBe(false));
    expect(drawerWb!.getAttribute("aria-busy")).toBeNull();
    expect(drawerWb!.textContent).toContain("WB");
  });
});
