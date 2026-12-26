// @vitest-environment jsdom
// 账号页三视图入口（服务视图 / 授权中心 / 表格）：视图切换写 store 与 ?view= 深链，授权中心视图按 ?agent= 预筛选。
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import { AccountsPage } from "../../../pages/AccountsPage";
import { useV4Store } from "../../../store";
import { defaultAgentEnabled } from "../../plugins/agent-filter";
import { useAgentPluginStore } from "../../plugins/useAgentPluginStore";

const accountsMocks = vi.hoisted(() => ({
  useV4AccountsShared: vi.fn(),
}));

vi.mock("../../../useAccountsData", () => ({
  useV4AccountsShared: accountsMocks.useV4AccountsShared,
}));

vi.mock("@/lib/api", async () => {
  const actual = await vi.importActual<typeof import("@/lib/api")>("@/lib/api");
  return {
    ...actual,
    isDemoMode: () => false,
    accountTrashList: vi.fn(async () => ({ entries: [] })),
  };
});

function renderAt(url: string) {
  accountsMocks.useV4AccountsShared.mockReturnValue({ accounts: [], loading: false, reload: vi.fn(async () => {}) });
  return render(
    <MemoryRouter initialEntries={[url]}>
      <AccountsPage />
    </MemoryRouter>,
  );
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
});

afterEach(() => cleanup());

describe("AccountsPage · 三视图", () => {
  it("页头渲染 服务视图 | 授权中心 | 表格 分段控件；默认在服务视图", () => {
    renderAt("/v4/accounts");
    const seg = document.querySelector('[data-role="account-page-view-switch"]') as HTMLElement;
    expect(seg).not.toBeNull();
    const tabs = Array.from(seg.querySelectorAll('button[role="tab"]'));
    expect(tabs.map((b) => b.textContent)).toEqual(["服务视图", "授权中心", "表格"]);
    expect(seg.querySelector('button[data-view="service"]')?.getAttribute("aria-selected")).toBe("true");
    expect(document.querySelector('[data-role="auth-center-view"]')).toBeNull();
  });

  it("点「授权中心」切到授权中心视图（隐藏旧工具栏），点「表格」回 store.accountView = table", async () => {
    renderAt("/v4/accounts");
    const seg = document.querySelector('[data-role="account-page-view-switch"]') as HTMLElement;
    fireEvent.click(seg.querySelector('button[data-view="auth"]') as HTMLElement);
    await waitFor(() => expect(document.querySelector('[data-role="auth-center-view"]')).not.toBeNull());
    expect(seg.querySelector('button[data-view="auth"]')?.getAttribute("aria-selected")).toBe("true");
    // 旧筛选条只在服务视图 / 表格视图出现
    expect(document.querySelector('[data-role="account-agent-filter-bar"]')).toBeNull();

    fireEvent.click(seg.querySelector('button[data-view="table"]') as HTMLElement);
    await waitFor(() => expect(document.querySelector('[data-role="auth-center-view"]')).toBeNull());
    expect(useV4Store.getState().accountView).toBe("table");
    expect(seg.querySelector('button[data-view="table"]')?.getAttribute("aria-selected")).toBe("true");
  });

  it("深链 ?view=auth&agent=codex 直接进入授权中心并带筛选胶囊", async () => {
    renderAt("/v4/accounts?view=auth&agent=codex");
    await waitFor(() => expect(document.querySelector('[data-role="auth-center-view"]')).not.toBeNull());
    const pill = document.querySelector('[data-role="agent-filter-pill"]');
    expect(pill?.textContent).toContain("已筛选：Codex");
    // 清除筛选：URL 参数由 setAuthAgentFilter 写回（MemoryRouter 下重新渲染后胶囊消失）
    fireEvent.click(pill?.querySelector('button[data-act="auth-clear-agent-filter"]') as HTMLElement);
    await waitFor(() => expect(document.querySelector('[data-role="agent-filter-pill"]')).toBeNull());
  });

  it("store.accountView=table 时页头「表格」tab 选中", () => {
    useV4Store.setState({ accountView: "table" });
    renderAt("/v4/accounts");
    const seg = document.querySelector('[data-role="account-page-view-switch"]') as HTMLElement;
    expect(seg.querySelector('button[data-view="table"]')?.getAttribute("aria-selected")).toBe("true");
  });
});