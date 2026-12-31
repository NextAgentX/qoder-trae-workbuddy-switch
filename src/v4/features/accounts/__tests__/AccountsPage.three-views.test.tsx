// @vitest-environment jsdom
// 账号列表布局与授权中心深链。
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import { AccountsPage } from "../../../pages/AccountsPage";
import { useV4Store } from "../../../store";
import { defaultAgentEnabled } from "../../plugins/agent-filter";
import { useAgentPluginStore } from "../../plugins/useAgentPluginStore";

const accountsMocks = vi.hoisted(() => ({
  useV4AccountsShared: vi.fn(),
  updateUpstreamAccountWeights: vi.fn(async () => {}),
}));

vi.mock("@/lib/api/upstream-accounts", () => ({ updateUpstreamAccountWeights: accountsMocks.updateUpstreamAccountWeights }));

vi.mock("../../../useAccountsData", () => ({
  useV4AccountsShared: accountsMocks.useV4AccountsShared,
}));

vi.mock("../useAgentAccounts", () => ({
  useAgentAccounts: () => ({ overview: { agents: [] }, loading: false, refreshing: false, error: null, reload: vi.fn() }),
}));

vi.mock("@/lib/api", async () => {
  const actual = await vi.importActual<typeof import("@/lib/api")>("@/lib/api");
  return {
    ...actual,
    isDemoMode: () => false,
    getCodebuddyCliStatus: async () => null,
    getCodebuddyCnIdeStatus: async () => null,
    getVscodeCodebuddyPluginStatus: async () => null,
    getJetbrainsCodebuddyPluginStatus: async () => null,
    accountTrashList: vi.fn(async () => ({ entries: [] })),
  };
});

function renderAt(url: string, data: object = {}) {
  accountsMocks.useV4AccountsShared.mockReturnValue({ accounts: [], loading: false, reload: vi.fn(async () => {}), ...data });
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
    accountSelected: [],
    readonly: false,
  });
  useAgentPluginStore.setState({ enabled: defaultAgentEnabled(), quotaAgent: "all" });
});

afterEach(() => cleanup());

describe("AccountsPage · 账号列表与授权中心", () => {
  const accounts = Array.from({ length: 42 }, (_, i) => ({
    ref: `mcode-cn:u${i}`, name: `user-${i}`, scope: "mcode-cn", platform: "mcode",
    state: "可用", tone: "ok", credits: "—", note: "", subtitle: "", upstreamId: `up-${i}`,
  }));

  it("42 个账号保留全量计数，页尾翻页定位结果，搜索和切换表格回首页", () => {
    renderAt("/v4/accounts", { accounts });
    expect(document.querySelectorAll(".acct-card")).toHaveLength(6);
    expect(screen.getByText("42 个账号")).toBeTruthy();
    expect(screen.getAllByText("上一页")[0].hasAttribute("disabled")).toBe(true);
    fireEvent.click(screen.getAllByText("下一页")[1]);
    const summary = document.querySelector('[data-role="account-visible-count"]');
    expect(document.activeElement).toBe(summary);
    expect(summary?.textContent).toContain("匹配 42 / 42 · 本页 7–12");
    expect(screen.queryByText("user-0")).toBeNull();
    fireEvent.change(screen.getByLabelText("搜索账号"), { target: { value: "user-41" } });
    expect(summary?.textContent).toContain("匹配 1 / 42");
    expect(screen.queryByText("下一页")).toBeNull();
    expect(screen.getByText("user-41")).toBeTruthy();
    fireEvent.change(screen.getByLabelText("搜索账号"), { target: { value: "" } });
    expect(screen.getByText("user-0")).toBeTruthy();
    fireEvent.click(screen.getAllByText("下一页")[0]);
    fireEvent.click(screen.getByText("表格"));
    expect(document.querySelectorAll("tbody tr")).toHaveLength(15);
    expect(summary?.textContent).toContain("本页 1–15");
    fireEvent.click(screen.getAllByText("下一页")[0]);
    fireEvent.click(screen.getAllByText("下一页")[0]);
    expect(document.querySelectorAll("tbody tr")).toHaveLength(12);
    expect(screen.getAllByText("下一页")[0].hasAttribute("disabled")).toBe(true);
  });

  it("普通多选与权重批量仅作用于本页，翻页、换布局后不沿用选择", async () => {
    const reload = vi.fn(async () => {});
    renderAt("/v4/accounts", { accounts, reload });
    fireEvent.click(screen.getByText("多选"));
    fireEvent.click(screen.getByText("全选本页"));
    fireEvent.click(screen.getByText("全选当前可见"));
    expect(useV4Store.getState().accountSelected).toEqual(accounts.slice(0, 6).map((a) => a.ref));
    fireEvent.click(screen.getAllByText("下一页")[0]);
    expect(useV4Store.getState().accountSelected).toEqual([]);
    expect(screen.getByText("删除所选").hasAttribute("disabled")).toBe(true);
    expect(screen.getByText("已选 0 / 6 个上游账号")).toBeTruthy();
    fireEvent.click(screen.getByText("全选当前可见"));
    fireEvent.change(document.querySelector('[data-role="batch-weight-input"]')!, { target: { value: "50" } });
    fireEvent.click(document.querySelector('[data-role="batch-weight-apply"]')!);
    expect(accountsMocks.updateUpstreamAccountWeights).toHaveBeenCalledWith(
      accounts.slice(6, 12).map((a) => ({ id: a.upstreamId, weight: 50 })),
    );
    fireEvent.click(screen.getAllByText("上一页")[0]);
    fireEvent.click(screen.getByText("全选当前可见"));
    await waitFor(() => expect(reload).toHaveBeenCalledOnce());
    expect(screen.getByText("已选 6 / 6 个上游账号")).toBeTruthy();
    fireEvent.click(screen.getByText("全选本页"));
    fireEvent.click(screen.getByText("表格"));
    expect(screen.getByText("已选 0 / 15 个上游账号")).toBeTruthy();
    expect(useV4Store.getState().accountSelected).toEqual([]);
    fireEvent.click(screen.getByLabelText("全选本页账号"));
    expect(useV4Store.getState().accountSelected).toHaveLength(15);
    fireEvent.change(screen.getByLabelText("搜索账号"), { target: { value: "user-1" } });
    expect(useV4Store.getState().accountSelected).toEqual([]);
  });

  it("页头只有两个任务，列表只有一个表格入口", () => {
    renderAt("/v4/accounts");
    const seg = document.querySelector('[data-role="account-page-view-switch"]') as HTMLElement;
    expect(seg).not.toBeNull();
    const tabs = Array.from(seg.querySelectorAll('button[role="tab"]'));
    expect(tabs.map((b) => b.textContent)).toEqual(["账号列表", "授权中心"]);
    expect(screen.getByText("表格")).toBeTruthy();
    expect(seg.querySelector('button[data-view="service"]')?.getAttribute("aria-selected")).toBe("true");
    expect(document.querySelector('[data-role="auth-center-view"]')).toBeNull();
  });

  it("从授权中心返回时保留表格布局、异常筛选和搜索", async () => {
    renderAt("/v4/accounts");
    fireEvent.click(screen.getByText("表格"));
    fireEvent.click(screen.getByText(/^异常 /));
    fireEvent.change(screen.getByLabelText("搜索账号"), { target: { value: "demo" } });
    const seg = document.querySelector('[data-role="account-page-view-switch"]') as HTMLElement;
    fireEvent.click(seg.querySelector('button[data-view="auth"]') as HTMLElement);
    await waitFor(() => expect(document.querySelector('[data-role="auth-center-view"]')).not.toBeNull());
    expect(seg.querySelector('button[data-view="auth"]')?.getAttribute("aria-selected")).toBe("true");
    expect(screen.queryByLabelText("搜索账号")).toBeNull();

    fireEvent.click(seg.querySelector('button[data-view="service"]') as HTMLElement);
    await waitFor(() => expect(document.querySelector('[data-role="auth-center-view"]')).toBeNull());
    expect(useV4Store.getState().accountView).toBe("table");
    expect(screen.getByText("表格").getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByText(/^异常 /).getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByDisplayValue("demo")).toBeTruthy();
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

  it("?view=table 实际展示表格，异常到重登只需两步", () => {
    renderAt("/v4/accounts?view=table", { accounts: [{
      ref: "wb-cn:u1", scope: "wb-cn", platform: "workbuddy", name: "user@example.com",
      state: "需重新登录", tone: "bad", needsRelogin: true, credits: "—", note: "", subtitle: "",
    }] });
    expect(screen.getByRole("table")).toBeTruthy();
    fireEvent.click(screen.getByText("异常 1"));
    fireEvent.click(screen.getByRole("button", { name: "重新登录" }));
    expect(useV4Store.getState().drawer?.type).toBe("add-account");
  });

  it("读取失败时显示重试而非没有匹配账号", () => {
    const reload = vi.fn();
    renderAt("/v4/accounts", { aggregateError: "503", reload });
    expect(screen.getByRole("alert").textContent).toContain("503");
    expect(screen.queryByText("正常 0")).toBeNull();
    expect(screen.queryByText("没有匹配的账号")).toBeNull();
    fireEvent.click(screen.getByText("重试"));
    expect(reload).toHaveBeenCalledOnce();
  });

  it("更多菜单可用键盘展开和关闭，保留三个入口", async () => {
    renderAt("/v4/accounts");
    const trigger = screen.getByRole("button", { name: "更多" });
    fireEvent.keyDown(trigger, { key: "Enter" });
    const menu = await screen.findByRole("menu");
    expect(screen.getAllByRole("menuitem")).toHaveLength(3);
    expect(menu.textContent).toMatch(/导入账号.*导出账号备份.*回收站/);
    fireEvent.keyDown(menu, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  });
});
