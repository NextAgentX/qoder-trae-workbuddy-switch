// @vitest-environment jsdom
// 账号页卡片三项视觉/信息要求：
// 1) 卡片补「今日消耗 Token」（缺席显示「—」、truncated 带 ≥、悬停明细）；
// 2) 卡片内不再渲染平台 logo（分组标题的 logo 保留）；
// 3) 「今日签到」按状态着不同的语义色（已签到 / 未签到 / 冷却中 / 未开放·不适用·未知）。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import { AccountsPage } from "../../../pages/AccountsPage";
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
    name: "花",
    subtitle: "",
    credits: "2,275.91",
    state: "正常",
    tone: "ok",
    note: "",
    current: false,
    cooling: false,
    needsRelogin: false,
    external: false,
    checkedIn: null,
    expiring: false,
    expiringCredits: 0,
    expiringAt: null,
    risk: "低",
    ...over,
  };
}

const reload = vi.fn(async () => {});

function renderPage(accounts: V4Account[]) {
  accountsMocks.useV4AccountsShared.mockReturnValue({ accounts, loading: false, reload });
  return render(
    <MemoryRouter initialEntries={["/v4/accounts"]}>
      <AccountsPage />
    </MemoryRouter>,
  );
}

function card(ref: string): HTMLElement {
  return document.querySelector<HTMLElement>(`section.acct-card[data-account="${ref}"]`)!;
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

describe("AccountsPage 卡片 · 今日消耗 Token", () => {
  it("显示客户端 + 网关合计；悬停明细带两侧输入/输出与重复计数提示", () => {
    const a = account({
      ref: "wb-cn:u1",
      name: "花",
      todayTokens: { uid: "u1", clientIn: 1000, clientOut: 2345, gatewayIn: 6000, gatewayOut: 3000 },
    });
    const b = account({ ref: "wb-cn:u2", name: "安", todayTokens: undefined });
    renderPage([a, b]);

    const metric = card("wb-cn:u1").querySelector<HTMLElement>('[data-role="account-today-tokens"]')!;
    expect(metric).toBeTruthy();
    expect(metric.querySelector("span")!.textContent).toBe("今日消耗 Token");
    expect(metric.querySelector("b")!.textContent).toBe("12.3K");
    expect(metric.getAttribute("title")).toContain("客户端 入 1,000 · 出 2,345");
    expect(metric.getAttribute("title")).toContain("网关 入 6,000 · 出 3,000");
    expect(metric.getAttribute("title")).toContain("可能重复计数");

    // 缺席 = 未知 ⇒ 「—」，不编 0，也不挂明细。
    const missing = card("wb-cn:u2").querySelector<HTMLElement>('[data-role="account-today-tokens"]')!;
    expect(missing.querySelector("b")!.textContent).toBe("—");
    expect(missing.getAttribute("title")).toBeNull();
  });

  it("网关今日日志被裁（truncated）⇒ 显示 ≥ 下界并在明细说明", () => {
    const a = account({
      ref: "wb-cn:u1",
      todayTokens: { uid: "u1", clientIn: 0, clientOut: 0, gatewayIn: 12345, gatewayOut: 0 },
      todayTokensTruncated: true,
    });
    renderPage([a]);

    const metric = card("wb-cn:u1").querySelector<HTMLElement>('[data-role="account-today-tokens"]')!;
    expect(metric.querySelector("b")!.textContent).toBe("≥12.3K");
    expect(metric.getAttribute("title")).toContain("下界");
  });
});

describe("AccountsPage 卡片 · 去掉卡片内 logo", () => {
  it("卡片内不渲染平台 logo；分组标题仍保留官方 logo", () => {
    renderPage([account({ ref: "wb-cn:u1", name: "花" })]);

    const c = card("wb-cn:u1");
    expect(c.querySelector(".agp-logo, [data-logo], .agent-chip, img")).toBeNull();
    // 头像字母块保留（只去掉平台 logo，不是去掉整个 identity 区）。
    expect(c.querySelector(".avatar")!.textContent).toBe("花");

    // 分组标题（卡片之外）的 Agent logo 不受影响。
    const group = document.querySelector(".acct-group")!;
    expect(group.querySelector(".card-head .agp-logo")).not.toBeNull();
  });
});

describe("AccountsPage · 今日签到状态语义色", () => {
  it("已签到 / 未签到 / 冷却中 / 未知 各自带不同语义色类", () => {
    renderPage([
      account({ ref: "wb-cn:u1", name: "已签", checkedIn: true }),
      account({ ref: "wb-cn:u2", name: "未签", checkedIn: false }),
      account({ ref: "wb-cn:u3", name: "未知", checkedIn: null }),
      account({ ref: "trae-cn:t1", name: "冷却", scope: "trae-cn", platform: "trae", cooling: true, checkedIn: null }),
    ]);

    const stateOf = (ref: string) =>
      card(ref).querySelector<HTMLElement>('[data-role="account-checkin-state"]')!;

    expect(stateOf("wb-cn:u1").textContent).toBe("已签到");
    expect(stateOf("wb-cn:u1").className).toBe("acct-checkin-ok");
    expect(stateOf("wb-cn:u2").textContent).toBe("未签到");
    expect(stateOf("wb-cn:u2").className).toBe("acct-checkin-warn");
    expect(stateOf("trae-cn:t1").textContent).toBe("冷却中");
    expect(stateOf("trae-cn:t1").className).toBe("acct-checkin-info");
    expect(stateOf("wb-cn:u3").textContent).toBe("—");
    expect(stateOf("wb-cn:u3").className).toBe("acct-checkin-muted");

    const tones = ["wb-cn:u1", "wb-cn:u2", "trae-cn:t1", "wb-cn:u3"].map((ref) => stateOf(ref).className);
    expect(new Set(tones).size).toBe(4);
    expect(["wb-cn:u1", "wb-cn:u2", "trae-cn:t1", "wb-cn:u3"].map((ref) => stateOf(ref).getAttribute("data-tone")))
      .toEqual(["ok", "warn", "info", "muted"]);
  });

  it("外部账号显示「不适用」弱化色；表格视图同一口径带上语义色类", () => {
    useV4Store.setState({ accountView: "table" });
    renderPage([
      account({ ref: "wb-cn:u1", name: "已签", checkedIn: true }),
      account({
        ref: "doubao-cn:ext-1",
        scope: "doubao-cn",
        platform: "external",
        name: "豆包账号",
        external: true,
        checkedIn: null,
      }),
    ]);

    const okCell = document.querySelector<HTMLElement>('tr[data-account="wb-cn:u1"] .acct-checkin-ok')!;
    expect(okCell.textContent).toBe("已签到");
    const extCell = document.querySelector<HTMLElement>('tr[data-account="doubao-cn:ext-1"] .acct-checkin-muted')!;
    expect(extCell.textContent).toBe("不适用");
  });
});