// @vitest-environment jsdom
// 账号页 · 授权中心视图：10 卡网格 / AccountRow + CapacityMeter / 登录流（LoginFlowCard）/
// 设为默认 / 切换 App（app_running 警示）/ 删除影响抽屉 / 全部刷新 / 管理显示与排序 / 深链筛选。
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";

import type { AccountView, AgentAccountsOverview } from "@/lib/api/upstream-accounts";
import { AuthCenterView } from "../AuthCenterView";
import { AUTH_PREFS_STORAGE_KEY } from "../accounts-auth-model";

const api = vi.hoisted(() => ({
  accountsOverview: vi.fn(),
  accountsLoginStart: vi.fn(),
  accountsLoginPoll: vi.fn(),
  accountsLoginSubmit: vi.fn(),
  accountsLoginCancel: vi.fn(),
  accountsCollect: vi.fn(),
  accountsSetDefault: vi.fn(),
  accountsSwitchApp: vi.fn(),
  accountsRelogin: vi.fn(),
  accountsRemovePreview: vi.fn(),
  accountsRemove: vi.fn(),
  accountsQuotaRefresh: vi.fn(),
  accountsOpenTerminal: vi.fn(),
}));
vi.mock("@/lib/api/upstream-accounts", () => api);

const toast = vi.hoisted(() => ({ success: vi.fn(), error: vi.fn(), warning: vi.fn(), info: vi.fn() }));
vi.mock("sonner", () => ({ toast }));

function account(over: Partial<AccountView> & { id: string; agentId: string }): AccountView {
  return {
    credentialKind: "oauth",
    identity: { login: null, plan: null, org: null, edition: null },
    default: false,
    inUse: false,
    nativeSlot: null,
    needsRelogin: false,
    expiresAt: null,
    quota: null,
    hasSecret: true,
    ...over,
  };
}

function overviewFixture(): AgentAccountsOverview {
  const emptyAgents = ["claude", "dsh", "agy", "kimi", "workbuddy", "codebuddy", "qoder"].map((agentId) => ({
    agentId,
    capacity: { total: 0, enabled: 0, needsRelogin: 0, defaultAccountId: null },
    sections: {},
    accounts: [],
  }));
  return {
    agents: [
      {
        agentId: "codex",
        capacity: { total: 2, enabled: 2, needsRelogin: 0, defaultAccountId: "cx-1" },
        sections: {},
        accounts: [
          account({
            id: "cx-1",
            agentId: "codex",
            identity: { login: "jackey@example.com", plan: "Pro", org: "Demo Org", edition: null },
            default: true,
            inUse: true,
            quota: { windows: [{ id: "5h", used: 32, limit: 100, resetAt: Date.now() + 3 * 3600_000 }] },
          }),
          account({
            id: "cx-2",
            agentId: "codex",
            identity: { login: "alt@example.com", plan: "Team", org: null, edition: null },
          }),
        ],
      },
      {
        agentId: "copilot",
        capacity: { total: 1, enabled: 1, needsRelogin: 1, defaultAccountId: null },
        sections: {},
        accounts: [
          account({
            id: "cp-1",
            agentId: "copilot",
            needsRelogin: true,
            identity: { login: "gh-user", plan: null, org: null, edition: null },
          }),
        ],
      },
      {
        agentId: "grokbuild",
        capacity: { total: 1, enabled: 1, needsRelogin: 0, defaultAccountId: "gb-1" },
        sections: {},
        accounts: [account({ id: "gb-1", agentId: "grokbuild", default: true, inUse: true })],
      },
      ...emptyAgents,
    ],
  };
}

function cardOf(container: HTMLElement, agentId: string): HTMLElement {
  const card = container.querySelector(`[data-role="auth-card"][data-agent="${agentId}"]`);
  if (!card) throw new Error(`auth-card ${agentId} not rendered`);
  return card as HTMLElement;
}

function findRow(container: HTMLElement, accountId: string): HTMLElement {
  const row = container.querySelector(`[data-role="account-row"][data-account="${accountId}"]`);
  if (!row) throw new Error(`account-row ${accountId} not rendered`);
  return row as HTMLElement;
}

beforeEach(() => {
  localStorage.clear();
  vi.clearAllMocks();
  api.accountsOverview.mockResolvedValue(overviewFixture());
  api.accountsLoginStart.mockResolvedValue({
    flowId: "flow-1",
    kind: "browser",
    verifyUrl: "https://auth.example.com/authorize?state=1",
    userCode: null,
  });
  api.accountsLoginSubmit.mockResolvedValue({ flowId: "flow-1", status: "done", accountId: "cx-new" });
  api.accountsLoginPoll.mockResolvedValue({ flowId: "flow-1", status: "pending" });
  api.accountsLoginCancel.mockResolvedValue({ ok: true });
  api.accountsCollect.mockResolvedValue({ ok: true, accountId: "cl-new" });
  api.accountsSetDefault.mockResolvedValue({ ok: true });
  api.accountsSwitchApp.mockResolvedValue({ ok: true, requiresRestart: true, appRunning: false });
  api.accountsRelogin.mockResolvedValue({
    flowId: "flow-re",
    kind: "device",
    userCode: "ABCD-1234",
    verifyUrl: "https://github.com/login/device",
  });
  api.accountsRemovePreview.mockResolvedValue({
    impact: { isDefault: false, inUse: false, providerRefs: ["DeepSeek 镜像"], keyScopes: [], agentBindings: [] },
  });
  api.accountsRemove.mockResolvedValue({ ok: true });
  api.accountsQuotaRefresh.mockResolvedValue({ refreshed: 3 });
});
afterEach(() => cleanup());

describe("AuthCenterView · 渲染", () => {
  it("渲染 10 家授权服务卡（默认顺序 claude→qoder）、统计条与账号行 + 额度条", async () => {
    const { container } = render(<AuthCenterView />);
    await waitFor(() => expect(container.querySelectorAll('[data-role="auth-card"]').length).toBe(10));
    const ids = Array.from(container.querySelectorAll('[data-role="auth-card"]')).map((el) => el.getAttribute("data-agent"));
    expect(ids[0]).toBe("claude");
    expect(ids[ids.length - 1]).toBe("qoder");
    expect(container.querySelector('[data-role="auth-hero"]')?.textContent).toContain("已登录授权服务 3 · 待重登 1");

    const codexCard = cardOf(container, "codex");
    expect(codexCard.querySelectorAll('[data-role="account-row"]').length).toBe(2);
    const meter = codexCard.querySelector('[data-role="capacity-meter"] [role="progressbar"]');
    expect(meter?.getAttribute("aria-valuenow")).toBe("32");
    const defaultRow = findRow(container, "cx-1");
    expect(defaultRow.textContent).toContain("jackey@example.com");
    expect(defaultRow.textContent).toContain("Pro · Demo Org");
    expect(defaultRow.textContent).toContain("默认");
    expect(defaultRow.textContent).toContain("在用");
    // 没有额度数据的账号显示「未采集额度」（空值 ≠ 0）
    expect(findRow(container, "cx-2").textContent).toContain("未采集额度");
    // 待重登账号：warn 徽标
    expect(findRow(container, "cp-1").textContent).toContain("待重登");
    // 10 家登录流全部就绪（P0 三家 + P1 七家）：claude 的添加按钮可用，不再显示 P1 占位
    const claudeCard = cardOf(container, "claude");
    const claudeAdd = claudeCard.querySelector('button[data-act="auth-add-account|claude"]') as HTMLButtonElement;
    expect(claudeAdd.disabled).toBe(false);
    expect(claudeCard.textContent).not.toContain("P1 接入");
  });

  it("P1：Claude 账号行有「终端」动作 → accountsOpenTerminal(accountId)", async () => {
    const base = overviewFixture();
    const withClaude: AgentAccountsOverview = {
      agents: base.agents.map((view) =>
        view.agentId === "claude"
          ? {
              ...view,
              capacity: { total: 1, enabled: 1, needsRelogin: 0, defaultAccountId: "cl-1" },
              accounts: [
                account({
                  id: "cl-1",
                  agentId: "claude",
                  credentialKind: "snapshot",
                  default: true,
                  inUse: true,
                  identity: { login: "claude@example.com", plan: null, org: null, edition: null },
                }),
              ],
            }
          : view,
      ),
    };
    api.accountsOverview.mockResolvedValue(withClaude);
    api.accountsOpenTerminal.mockResolvedValue({ ok: true });
    const { container } = render(<AuthCenterView />);
    await waitFor(() => expect(container.querySelector('[data-role="auth-grid"]')).not.toBeNull());
    const btn = findRow(container, "cl-1").querySelector('button[data-act="open-terminal|cl-1"]') as HTMLButtonElement;
    expect(btn).not.toBeNull();
    // 终端动作只给 claude（后端 open_terminal 仅接 claude 账号快照）；codex 等其它服务不渲染假按钮。
    expect(findRow(container, "cx-2").querySelector('button[data-act^="open-terminal|"]')).toBeNull();
    fireEvent.click(btn);
    await waitFor(() => expect(api.accountsOpenTerminal).toHaveBeenCalledWith("cl-1"));
    await waitFor(() => expect(toast.success).toHaveBeenCalled());
  });

  it("加载失败显示重试；点重试重新拉取", async () => {
    api.accountsOverview.mockRejectedValueOnce(new Error("boom"));
    const { container, findByText } = render(<AuthCenterView />);
    await findByText("加载授权中心失败");
    expect(container.textContent).toContain("boom");
    fireEvent.click(container.querySelector(".empty button") as HTMLElement);
    await waitFor(() => expect(container.querySelectorAll('[data-role="auth-card"]').length).toBe(10));
  });
});

describe("AuthCenterView · 账号动作", () => {
  it("设为默认 → accountsSetDefault(agentId, id) 并刷新总览", async () => {
    const { container } = render(<AuthCenterView />);
    await waitFor(() => expect(container.querySelector('[data-role="auth-grid"]')).not.toBeNull());
    const row = findRow(container, "cx-2");
    const btn = row.querySelector('button[data-act="set-default|cx-2"]') as HTMLButtonElement;
    fireEvent.click(btn);
    await waitFor(() => expect(api.accountsSetDefault).toHaveBeenCalledWith("codex", "cx-2"));
    expect(toast.success).toHaveBeenCalled();
    expect(api.accountsOverview.mock.calls.length).toBeGreaterThanOrEqual(2);
    // 默认账号行不再有「设为默认」按钮
    expect(findRow(container, "cx-1").querySelector('[data-act="set-default|cx-1"]')).toBeNull();
  });

  it("切换 App：成功提示需重启生效；appRunning 时警示且不提示成功", async () => {
    const { container } = render(<AuthCenterView />);
    await waitFor(() => expect(container.querySelector('[data-role="auth-grid"]')).not.toBeNull());
    fireEvent.click(findRow(container, "cx-2").querySelector('button[data-act="switch-app|cx-2"]') as HTMLElement);
    await waitFor(() => expect(api.accountsSwitchApp).toHaveBeenCalledWith("codex", "cx-2"));
    await waitFor(() => expect(toast.success).toHaveBeenCalledWith("已切换，重启 Codex 生效"));

    toast.success.mockClear();
    api.accountsSwitchApp.mockResolvedValueOnce({ ok: false, requiresRestart: false, appRunning: true });
    fireEvent.click(findRow(container, "cx-2").querySelector('button[data-act="switch-app|cx-2"]') as HTMLElement);
    await waitFor(() => expect(toast.warning).toHaveBeenCalled());
    expect(toast.success).not.toHaveBeenCalled();
  });

  it("删除：先拉影响清单在抽屉展示，确认后才调用 accountsRemove", async () => {
    const { container } = render(<AuthCenterView />);
    await waitFor(() => expect(container.querySelector('[data-role="auth-grid"]')).not.toBeNull());
    fireEvent.click(findRow(container, "cx-2").querySelector('button[data-act="remove|cx-2"]') as HTMLElement);
    await waitFor(() => expect(api.accountsRemovePreview).toHaveBeenCalledWith("cx-2"));
    const drawer = document.querySelector('[data-role="auth-remove-drawer-dialog"]') as HTMLElement;
    expect(drawer).not.toBeNull();
    await waitFor(() => expect(drawer.querySelector('[data-role="remove-impact"]')?.textContent).toContain("DeepSeek 镜像"));
    expect(api.accountsRemove).not.toHaveBeenCalled();
    fireEvent.click(drawer.querySelector('button[data-act="auth-remove-confirm"]') as HTMLElement);
    await waitFor(() => expect(api.accountsRemove).toHaveBeenCalledWith("cx-2"));
    await waitFor(() => expect(document.querySelector('[data-role="auth-remove-drawer-dialog"]')).toBeNull());
  });

  it("待重登账号点「重登」→ accountsRelogin → 展示设备码 LoginFlowCard", async () => {
    const { container } = render(<AuthCenterView />);
    await waitFor(() => expect(container.querySelector('[data-role="auth-grid"]')).not.toBeNull());
    fireEvent.click(findRow(container, "cp-1").querySelector('button[data-act="relogin|cp-1"]') as HTMLElement);
    await waitFor(() => expect(api.accountsRelogin).toHaveBeenCalledWith("cp-1"));
    const flow = container.querySelector('[data-role="login-flow"]') as HTMLElement;
    expect(flow).not.toBeNull();
    expect(flow.getAttribute("data-mode")).toBe("device");
    expect(flow.querySelector('[data-role="user-code"]')?.textContent).toBe("ABCD-1234");
  });

  it("全部刷新 → accountsQuotaRefresh({all:true}) 并记录刷新时间", async () => {
    const { container } = render(<AuthCenterView />);
    await waitFor(() => expect(container.querySelector('[data-role="auth-grid"]')).not.toBeNull());
    expect(container.querySelector('[data-role="auth-last-refresh"]')?.textContent).toBe("额度刷新：—");
    fireEvent.click(container.querySelector('button[data-act="auth-refresh-all"]') as HTMLElement);
    await waitFor(() => expect(api.accountsQuotaRefresh).toHaveBeenCalledWith({ all: true }));
    await waitFor(() => expect(container.querySelector('[data-role="auth-last-refresh"]')?.textContent).toMatch(/额度刷新：\d{2}:\d{2}/));
    expect(toast.success).toHaveBeenCalledWith("已刷新 3 个账号的额度");
  });
});

describe("AuthCenterView · 登录流", () => {
  it("codex 添加账号：选浏览器方式 → LoginFlowCard 出现 → 粘贴回调提交 → 关闭并刷新", async () => {
    const { container } = render(<AuthCenterView />);
    await waitFor(() => expect(container.querySelector('[data-role="auth-grid"]')).not.toBeNull());
    const codexCard = cardOf(container, "codex");
    fireEvent.click(codexCard.querySelector('button[data-act="auth-add-account|codex"]') as HTMLElement);
    const menu = codexCard.querySelector('[data-role="auth-method-menu"]') as HTMLElement;
    expect(menu).not.toBeNull();
    expect(menu.querySelectorAll('button[role="menuitem"]').length).toBe(3);

    fireEvent.click(menu.querySelector('button[data-act="auth-login-start|codex|browser"]') as HTMLElement);
    await waitFor(() => expect(api.accountsLoginStart).toHaveBeenCalledWith({ agentId: "codex", method: "browser" }));
    const flow = container.querySelector('[data-role="login-flow"]') as HTMLElement;
    expect(flow).not.toBeNull();
    expect(flow.getAttribute("data-mode")).toBe("browser");
    expect(flow.querySelector('button[data-act="open-verify"]')).not.toBeNull();
    // 浏览器方式需要输入回调才能提交
    const submit = flow.querySelector('button[data-act="login-submit"]') as HTMLButtonElement;
    expect(submit.disabled).toBe(true);
    fireEvent.change(flow.querySelector('input[data-role="login-paste"]') as HTMLInputElement, {
      target: { value: "http://localhost:1455/auth/callback?code=abc" },
    });
    expect(submit.disabled).toBe(false);
    fireEvent.click(submit);
    await waitFor(() => expect(api.accountsLoginSubmit).toHaveBeenCalledWith("flow-1", "http://localhost:1455/auth/callback?code=abc"));
    await waitFor(() => expect(container.querySelector('[data-role="login-flow"]')).toBeNull());
    expect(toast.success).toHaveBeenCalledWith("账号已添加");
    expect(api.accountsQuotaRefresh).toHaveBeenCalledWith({ accountId: "cx-new" });
  });

  it("P1：claude CLI 登录 → cli 卡（我已完成登录）→ 提交空串 → 关闭并刷新", async () => {
    api.accountsLoginStart.mockResolvedValueOnce({ flowId: "flow-cli", kind: "cli", verifyUrl: null, userCode: null, url: null });
    const { container } = render(<AuthCenterView />);
    await waitFor(() => expect(container.querySelector('[data-role="auth-grid"]')).not.toBeNull());
    fireEvent.click(cardOf(container, "claude").querySelector('button[data-act="auth-add-account|claude"]') as HTMLElement);
    const menu = cardOf(container, "claude").querySelector('[data-role="auth-method-menu"]') as HTMLElement;
    expect(menu.querySelectorAll('button[role="menuitem"]').length).toBe(2);
    fireEvent.click(menu.querySelector('button[data-act="auth-login-start|claude|cli"]') as HTMLElement);
    await waitFor(() => expect(api.accountsLoginStart).toHaveBeenCalledWith({ agentId: "claude", method: "cli" }));
    const flow = container.querySelector('[data-role="login-flow"]') as HTMLElement;
    expect(flow.getAttribute("data-mode")).toBe("cli");
    expect(flow.querySelector('button[data-act="login-submit"]')?.textContent).toContain("我已完成登录");
    fireEvent.click(flow.querySelector('button[data-act="login-submit"]') as HTMLElement);
    await waitFor(() => expect(api.accountsLoginSubmit).toHaveBeenCalledWith("flow-cli", ""));
    await waitFor(() => expect(container.querySelector('[data-role="login-flow"]')).toBeNull());
    expect(toast.success).toHaveBeenCalledWith("账号已添加");
  });

  it("取消登录：调用 accountsLoginCancel(flowId) 并收起卡片", async () => {
    const { container } = render(<AuthCenterView />);
    await waitFor(() => expect(container.querySelector('[data-role="auth-grid"]')).not.toBeNull());
    fireEvent.click(cardOf(container, "codex").querySelector('button[data-act="auth-add-account|codex"]') as HTMLElement);
    fireEvent.click(container.querySelector('button[data-act="auth-login-start|codex|browser"]') as HTMLElement);
    await waitFor(() => expect(container.querySelector('[data-role="login-flow"]')).not.toBeNull());
    fireEvent.click(container.querySelector('button[data-act="login-cancel"]') as HTMLElement);
    await waitFor(() => expect(api.accountsLoginCancel).toHaveBeenCalledWith("flow-1"));
    expect(container.querySelector('[data-role="login-flow"]')).toBeNull();
  });

  it("发起失败：LoginFlowCard 进入 error 态并显示后端错误文案（可重新发起）", async () => {
    api.accountsLoginStart.mockRejectedValueOnce(new Error("device flow unavailable"));
    const { container } = render(<AuthCenterView />);
    await waitFor(() => expect(container.querySelector('[data-role="auth-grid"]')).not.toBeNull());
    fireEvent.click(cardOf(container, "codex").querySelector('button[data-act="auth-add-account|codex"]') as HTMLElement);
    fireEvent.click(container.querySelector('button[data-act="auth-login-start|codex|browser"]') as HTMLElement);
    await waitFor(() => expect(container.querySelector('[data-role="login-flow"]')).not.toBeNull());
    const flow = container.querySelector('[data-role="login-flow"]') as HTMLElement;
    expect(flow.getAttribute("data-status")).toBe("error");
    expect(flow.querySelector('[data-role="login-status"]')?.textContent).toContain("device flow unavailable");
    expect(flow.querySelector('button[data-act="login-retry"]')).not.toBeNull();
  });
});

describe("AuthCenterView · 管理显示 / 排序与筛选", () => {
  it("管理面板：隐藏 codex 后网格不再渲染该卡，并持久化到 localStorage", async () => {
    const { container } = render(<AuthCenterView />);
    await waitFor(() => expect(container.querySelectorAll('[data-role="auth-card"]').length).toBe(10));
    fireEvent.click(container.querySelector('button[data-act="auth-manage-order"]') as HTMLElement);
    const panel = container.querySelector('[data-role="auth-manage-panel"]') as HTMLElement;
    expect(panel).not.toBeNull();
    const showCodex = panel.querySelector('input[aria-label="显示 Codex"]') as HTMLInputElement;
    expect(showCodex.checked).toBe(true);
    fireEvent.click(showCodex);
    await waitFor(() => expect(container.querySelectorAll('[data-role="auth-card"]').length).toBe(9));
    expect(container.querySelector('[data-role="auth-card"][data-agent="codex"]')).toBeNull();
    expect(container.textContent).toContain("已隐藏 1 家");
    const saved = JSON.parse(localStorage.getItem(AUTH_PREFS_STORAGE_KEY) ?? "{}") as { hidden?: string[] };
    expect(saved.hidden).toEqual(["codex"]);
  });

  it("管理面板：上移 copilot 后卡片顺序变化", async () => {
    const { container } = render(<AuthCenterView />);
    await waitFor(() => expect(container.querySelectorAll('[data-role="auth-card"]').length).toBe(10));
    fireEvent.click(container.querySelector('button[data-act="auth-manage-order"]') as HTMLElement);
    fireEvent.click(container.querySelector('button[data-act="auth-move-up|copilot"]') as HTMLElement);
    await waitFor(() => {
      const ids = Array.from(container.querySelectorAll('[data-role="auth-card"]')).map((el) => el.getAttribute("data-agent"));
      expect(ids.slice(0, 3)).toEqual(["claude", "copilot", "codex"]);
    });
  });

  it("深链 agentFilter：只显示该服务卡 + 筛选胶囊；点清除回调 null", async () => {
    const onAgentFilterChange = vi.fn();
    const { container } = render(<AuthCenterView agentFilter="copilot" onAgentFilterChange={onAgentFilterChange} />);
    await waitFor(() => expect(container.querySelectorAll('[data-role="auth-card"]').length).toBe(1));
    expect(container.querySelector('[data-role="auth-card"]')?.getAttribute("data-agent")).toBe("copilot");
    const pill = container.querySelector('[data-role="agent-filter-pill"]') as HTMLElement;
    expect(pill.textContent).toContain("已筛选：GitHub Copilot");
    fireEvent.click(pill.querySelector('button[data-act="auth-clear-agent-filter"]') as HTMLElement);
    expect(onAgentFilterChange).toHaveBeenCalledWith(null);
  });

  it("搜索：按账号名过滤，无匹配显示空态并可一键清空", async () => {
    const { container } = render(<AuthCenterView />);
    await waitFor(() => expect(container.querySelectorAll('[data-role="auth-card"]').length).toBe(10));
    fireEvent.change(container.querySelector('input[data-role="account-search"]') as HTMLInputElement, { target: { value: "alt@example" } });
    await waitFor(() => expect(container.querySelectorAll('[data-role="auth-card"]').length).toBe(1));
    expect(container.querySelector('[data-role="auth-card"]')?.getAttribute("data-agent")).toBe("codex");
    fireEvent.change(container.querySelector('input[data-role="account-search"]') as HTMLInputElement, { target: { value: "zzz-nothing" } });
    await waitFor(() => expect(container.querySelector('[data-role="auth-empty"]')).not.toBeNull());
    fireEvent.click(container.querySelector('button[data-act="auth-clear-filters"]') as HTMLElement);
    await waitFor(() => expect(container.querySelectorAll('[data-role="auth-card"]').length).toBe(10));
  });

  it("偏好开关切换写入 localStorage（自动打开浏览器 / 自动查询额度）", async () => {
    const { container } = render(<AuthCenterView />);
    await waitFor(() => expect(container.querySelectorAll('[data-role="auth-card"]').length).toBe(10));
    fireEvent.click(container.querySelector('button[aria-label="登录时自动打开浏览器"]') as HTMLElement);
    fireEvent.click(container.querySelector('button[aria-label="登录后自动查询额度"]') as HTMLElement);
    const saved = JSON.parse(localStorage.getItem(AUTH_PREFS_STORAGE_KEY) ?? "{}") as { autoOpenBrowser?: boolean; autoQuota?: boolean };
    expect(saved.autoOpenBrowser).toBe(false);
    expect(saved.autoQuota).toBe(false);
  });
});