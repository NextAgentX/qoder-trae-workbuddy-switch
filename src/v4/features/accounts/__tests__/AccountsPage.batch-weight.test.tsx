// @vitest-environment jsdom
// 上游账号权重批量编辑（页面层）：一次调用后端原子批量接口（不再逐项循环）；
// 成功 / 失败 / 清除（null）口径与载荷断言。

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

const upstreamMock = vi.hoisted(() => ({
  updateUpstreamAccountWeights: vi.fn(),
  updateUpstreamAccountWeight: vi.fn(),
  deleteUpstreamAccount: vi.fn(),
  setUpstreamAccountDisabled: vi.fn(),
  runUpstreamCheckin: vi.fn(),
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

vi.mock("@/lib/api/upstream-accounts", () => upstreamMock);

vi.mock("@/lib/api", async () => {
  const actual = await vi.importActual<typeof import("@/lib/api")>("@/lib/api");
  return {
    ...actual,
    isDemoMode: () => false,
    accountTrashList: vi.fn(async () => ({ entries: [] })),
  };
});

function upstreamAccount(ref: string, upstreamId: string, over: Partial<V4Account> = {}): V4Account {
  return {
    ref,
    scope: "mcode-cn",
    platform: "mcode",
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
    upstreamId,
    upstreamWeight: 30,
    ...over,
  } as V4Account;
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

beforeEach(() => {
  vi.resetAllMocks();
  reload.mockResolvedValue(undefined);
  useV4Store.setState({
    drawer: null,
    accountPlatform: "all",
    accountAgent: "all",
    accountFilter: "all",
    accountQuery: "",
    readonly: false,
  });
  useAgentPluginStore.setState({ enabled: defaultAgentEnabled(), quotaAgent: "all" });
});

afterEach(() => cleanup());

describe("AccountsPage · 权重批量编辑", () => {
  it("批量设置：选中全部可见账号后只发一次批量请求，载荷含全部选中账号 weight=50", async () => {
    upstreamMock.updateUpstreamAccountWeights.mockResolvedValue({
      ok: true,
      updated: [
        { id: "acc1", weight: 50 },
        { id: "acc2", weight: 50 },
      ],
    });
    renderPage([
      upstreamAccount("mcode-cn:u1", "acc1"),
      upstreamAccount("mcode-cn:u2", "acc2"),
    ]);

    await waitFor(() =>
      expect(document.querySelector('[data-role="batch-weight-apply"]')).toBeTruthy(),
    );
    fireEvent.click(document.querySelector('[data-act="batch-weight-select-all"]')!);
    fireEvent.change(document.querySelector('[data-role="batch-weight-input"]')!, {
      target: { value: "50" },
    });
    fireEvent.click(document.querySelector('[data-role="batch-weight-apply"]')!);

    await waitFor(() =>
      expect(upstreamMock.updateUpstreamAccountWeights).toHaveBeenCalledTimes(1),
    );
    expect(upstreamMock.updateUpstreamAccountWeights).toHaveBeenCalledWith([
      { id: "acc1", weight: 50 },
      { id: "acc2", weight: 50 },
    ]);
    await waitFor(() => expect(reload).toHaveBeenCalled());
    expect(toast.success).toHaveBeenCalledWith(expect.stringContaining("已设置 2 个"));
  });

  it("批量清除：载荷 weight=null，一次调用", async () => {
    upstreamMock.updateUpstreamAccountWeights.mockResolvedValue({
      ok: true,
      updated: [
        { id: "acc1", weight: null },
        { id: "acc2", weight: null },
      ],
    });
    renderPage([
      upstreamAccount("mcode-cn:u1", "acc1"),
      upstreamAccount("mcode-cn:u2", "acc2"),
    ]);

    await waitFor(() =>
      expect(document.querySelector('[data-role="batch-weight-clear"]')).toBeTruthy(),
    );
    fireEvent.click(document.querySelector('[data-act="batch-weight-select-all"]')!);
    fireEvent.click(document.querySelector('[data-role="batch-weight-clear"]')!);

    await waitFor(() =>
      expect(upstreamMock.updateUpstreamAccountWeights).toHaveBeenCalledTimes(1),
    );
    expect(upstreamMock.updateUpstreamAccountWeights).toHaveBeenCalledWith([
      { id: "acc1", weight: null },
      { id: "acc2", weight: null },
    ]);
  });

  it("批量失败：只提示一次，不触发 reload，批量请求不重复发送", async () => {
    upstreamMock.updateUpstreamAccountWeights.mockRejectedValue(new Error("boom"));
    renderPage([
      upstreamAccount("mcode-cn:u1", "acc1"),
      upstreamAccount("mcode-cn:u2", "acc2"),
    ]);

    await waitFor(() =>
      expect(document.querySelector('[data-role="batch-weight-apply"]')).toBeTruthy(),
    );
    fireEvent.click(document.querySelector('[data-act="batch-weight-select-all"]')!);
    fireEvent.change(document.querySelector('[data-role="batch-weight-input"]')!, {
      target: { value: "50" },
    });
    fireEvent.click(document.querySelector('[data-role="batch-weight-apply"]')!);

    await waitFor(() =>
      expect(upstreamMock.updateUpstreamAccountWeights).toHaveBeenCalledTimes(1),
    );
    await waitFor(() =>
      expect(toast.error).toHaveBeenCalledWith(expect.stringContaining("批量更新权重失败")),
    );
    expect(reload).not.toHaveBeenCalled();
  });
});
