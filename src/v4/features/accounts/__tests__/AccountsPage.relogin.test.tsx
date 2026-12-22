// @vitest-environment jsdom
// 「重新登录」入口必须打开同一个两步式登录抽屉并预选 Agent / 作用域，而不是旧版 /aggregate
// 或只打开账号详情抽屉。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import { AccountsPage } from "../../../pages/AccountsPage";
import { V4Drawers } from "../../../V4Drawers";
import { useV4Store } from "../../../store";
import { defaultAgentEnabled } from "../../plugins/agent-filter";
import { useAgentPluginStore } from "../../plugins/useAgentPluginStore";
import type { V4Account } from "../../../useAccountsData";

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

function account(over: Partial<V4Account>): V4Account {
  return {
    ref: "wb-cn:u1",
    scope: "wb-cn",
    platform: "workbuddy",
    name: "old@example.com",
    subtitle: "",
    credits: "—",
    state: "需重新登录",
    tone: "bad",
    note: "",
    current: false,
    cooling: false,
    needsRelogin: true,
    external: false,
    checkedIn: null,
    expiring: false,
    expiringCredits: null,
    expiringAt: null,
    ...over,
  };
}

const coreAccount = account({});
const externalBroken = account({
  ref: "doubao-cn:ext-1",
  scope: "doubao-cn",
  platform: "external",
  name: "豆包账号",
  state: "需处理",
  tone: "warn",
  needsRelogin: false,
  external: true,
  risk: "中",
});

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
  vi.clearAllMocks();
  useV4Store.setState({ drawer: null, accountPlatform: "all", accountAgent: "all", accountFilter: "all", accountQuery: "" });
  useAgentPluginStore.setState({ enabled: defaultAgentEnabled(), quotaAgent: "all" });
});

afterEach(() => cleanup());

describe("AccountsPage · 重新登录进入同一个登录抽屉", () => {
  it("核心账号「重新登录」打开两步式抽屉第 2 步，预选 WorkBuddy / wb-cn / 账号标识", () => {
    renderPage([coreAccount]);
    const btn = document.querySelector<HTMLButtonElement>('[data-act="account-relogin|wb-cn:u1"]')!;
    expect(btn).toBeTruthy();
    fireEvent.click(btn);

    const drawer = useV4Store.getState().drawer;
    expect(drawer).toEqual({
      type: "add-account",
      payload: { agentId: "workbuddy", scope: "wb-cn", accountName: "old@example.com", relogin: true },
    });
    const step2 = document.querySelector('[data-role="login-agent-step2"]')!;
    expect(step2.getAttribute("data-agent")).toBe("workbuddy");
    expect(document.body.textContent).toContain("重新登录 · WorkBuddy");
    expect(document.querySelector<HTMLSelectElement>("#acc-scope-region")!.value).toBe("wb-cn");
    expect(document.querySelector<HTMLInputElement>("#acc-email")!.value).toBe("old@example.com");
    expect(document.querySelector('[data-role="account-detail"]')).toBeNull();
  });

  it("外部异常账号也提供「重新登录」并预选对应外部 Agent（豆包）", () => {
    renderPage([externalBroken]);
    const btn = document.querySelector<HTMLButtonElement>('[data-act="account-relogin|doubao-cn:ext-1"]')!;
    expect(btn).toBeTruthy();
    fireEvent.click(btn);

    expect(useV4Store.getState().drawer).toEqual({
      type: "add-account",
      payload: { agentId: "doubao", scope: "doubao-cn", accountName: "豆包账号", relogin: true },
    });
    const step2 = document.querySelector('[data-role="login-agent-step2"]')!;
    expect(step2.getAttribute("data-agent")).toBe("doubao");
    expect(document.querySelector<HTMLSelectElement>("#acc-scope-region")!.value).toBe("doubao-cn");
  });
});