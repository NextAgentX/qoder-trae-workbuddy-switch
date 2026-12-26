// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { AccountView, AgentAccountsOverview } from "@/lib/api/upstream-accounts";

const { setDefaultMock, reloadMock } = vi.hoisted(() => ({
  setDefaultMock: vi.fn(),
  reloadMock: vi.fn(),
}));

vi.mock("@/lib/api/upstream-accounts", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api/upstream-accounts")>();
  return { ...actual, accountsSetDefault: setDefaultMock };
});
vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn(), info: vi.fn() } }));

let mockOverview: AgentAccountsOverview;
vi.mock("../useAgentAccounts", () => ({
  useAgentAccounts: () => ({
    overview: mockOverview,
    loading: false,
    error: null,
    reload: reloadMock,
    refreshing: false,
    capacity: null,
    loginFlows: {},
    actionBusy: {},
    load: reloadMock,
  }),
}));

import { AuthAccountQuotaLayer } from "../AuthAccountQuotaLayer";
import { mergeUnifiedAccounts, unifiedCreditsText, unifiedBadgesOf, authScopeForAgent } from "../unified-v4-accounts";
import { GatewayAuthPoolCard } from "../../gateway/GatewayAuthPoolCard";
import { authAgentForNamespace } from "../../gateway/gateway-source-model";
import { SubscriptionSourceCard, ExternalSourceCard, EXTERNAL_SOURCE_PLATFORMS } from "../../providers/SourceGridCards";
import { authAgentForBindingTarget, officialLoginPath } from "../../agent-binding/agent-binding-auth";
import { AUTH_SERVICES_BY_ID } from "../accounts-auth-model";

function makeAccount(overrides: Partial<AccountView> = {}): AccountView {
  return {
    id: "acc-1",
    agentId: "codex",
    credentialKind: "oauth",
    identity: { login: "dev@example.com", plan: "plus", org: null, edition: null },
    default: false,
    inUse: false,
    nativeSlot: null,
    needsRelogin: false,
    expiresAt: null,
    quota: {
      plan: "plus",
      windows: [{ id: "5h", used: 40, limit: 100 }],
      credits: null,
      balance: null,
      fetchedAt: 1,
      source: "api",
    },
    hasSecret: true,
    ...overrides,
  };
}

function makeView(agentId: string, accounts: AccountView[]) {
  return {
    agentId,
    capacity: { total: accounts.length, enabled: accounts.length, needsRelogin: 0, defaultAccountId: null },
    sections: {},
    accounts,
  };
}

afterEach(cleanup);

beforeEach(() => {
  vi.clearAllMocks();
  setDefaultMock.mockResolvedValue(undefined);
  mockOverview = {
    agents: [
      makeView("codex", [
        makeAccount({ id: "acc-1", default: false, inUse: true }),
        makeAccount({ id: "acc-2", needsRelogin: true, identity: { login: "b@example.com", plan: "pro", org: null, edition: null } }),
      ]),
    ],
  };
});

describe("P2 统一账号投影适配", () => {
  it("authScopeForAgent / authAgentForNamespace / 绑定目标映射覆盖 10 家授权服务与别名", () => {
    expect(authScopeForAgent("codex")).toBe("codex-cn");
    expect(authScopeForAgent("workbuddy")).toBe("wb-cn");
    expect(authAgentForNamespace("codex")).toBe("codex");
    expect(authAgentForNamespace("codex-cn")).toBe("codex");
    expect(authAgentForNamespace("wb-cn")).toBe("workbuddy");
    expect(authAgentForNamespace("qoder-global")).toBe("qoder");
    expect(authAgentForNamespace("my-custom-provider")).toBeNull();
    expect(authAgentForBindingTarget("claude-code")).toBe("claude");
    expect(authAgentForBindingTarget("codex")).toBe("codex");
    expect(authAgentForBindingTarget("custom-agent")).toBeNull();
    expect(officialLoginPath("claude")).toBe("/v4/accounts?view=auth&agent=claude");
  });

  it("mergeUnifiedAccounts：按 upstreamId 覆盖（默认/待重登/额度文本）且不重复，并补出旧列表缺失账号", () => {
    type Legacy = {
      ref: string; scope: string; name: string; subtitle: string; credits: string; state: string;
      tone: "ok" | "warn" | "bad" | ""; needsRelogin: boolean; current: boolean; upstreamId?: string;
    };
    const legacy: Legacy[] = [
      {
        ref: "codex-cn:acc-1", scope: "codex-cn", name: "旧名称", subtitle: "旧副标题", credits: "—",
        state: "正常", tone: "ok", needsRelogin: false, current: false, upstreamId: "acc-1",
      },
    ];
    const merged = mergeUnifiedAccounts(legacy, mockOverview, (agentId, account) => ({
      ref: `${agentId}-made:${account.id}`, scope: authScopeForAgent(agentId), name: account.id,
      subtitle: "", credits: "", state: account.needsRelogin ? "待重登" : "正常",
      tone: account.needsRelogin ? "bad" : "ok", needsRelogin: account.needsRelogin, current: false,
      unifiedAgentId: agentId, unifiedAccountId: account.id,
    }));
    expect(merged).toHaveLength(2);
    const first = merged[0] as Legacy & { unifiedAgentId?: string; unifiedAccountId?: string };
    expect(first.unifiedAgentId).toBe("codex");
    expect(first.unifiedAccountId).toBe("acc-1");
    expect(first.current).toBe(true);
    expect(first.name).toBe("dev@example.com");
    expect(first.credits).toContain("40/100");
    expect(first.tone).toBe("ok");
    const second = merged[1] as Legacy & { unifiedAgentId?: string };
    expect(second.upstreamId).toBeUndefined();
    expect(second.unifiedAgentId).toBe("codex");
    expect(second.needsRelogin).toBe(true);
    expect(second.tone).toBe("bad");
    expect(second.state).toBe("待重登");
    expect(unifiedBadgesOf(makeAccount({ default: true, inUse: true, needsRelogin: true })).map((b) => b.label))
      .toEqual(["待重登", "默认", "在用"]);
    expect(unifiedCreditsText(null)).toBeNull();
  });
});

describe("P2 授权账号共享展示件", () => {
  it("AuthAccountQuotaLayer 渲染统一账号 + CapacityMeter + 待重登，设为默认写授权默认", async () => {
    render(<AuthAccountQuotaLayer />);
    expect(screen.getByRole("heading", { name: "授权账号额度" })).toBeTruthy();
    expect(screen.getByText("dev@example.com")).toBeTruthy();
    expect(screen.getByText("b@example.com")).toBeTruthy();
    expect(screen.getByText(/待重登/)).toBeTruthy();
    expect(screen.getAllByText(/40\s*\/\s*100/).length).toBeGreaterThan(0);
    const btn = document.querySelector('[data-act="quota-auth-default|acc-1"]') as HTMLButtonElement | null
      ?? screen.getAllByRole("button", { name: "设为默认" })[0];
    fireEvent.click(btn);
    await waitFor(() => expect(setDefaultMock).toHaveBeenCalledWith("codex", "acc-1"));
    expect(reloadMock).toHaveBeenCalledWith({ silent: true });
  });

  it("GatewayAuthPoolCard 展示登录名/套餐/额度窗口/待重登并支持去授权中心管理", () => {
    const onManage = vi.fn();
    render(<GatewayAuthPoolCard onManage={onManage} />);
    expect(screen.getByRole("heading", { name: "授权账号池" })).toBeTruthy();
    expect(screen.getByText("dev@example.com")).toBeTruthy();
    expect(screen.getAllByText(/40\s*\/\s*100/).length).toBeGreaterThan(0);
    fireEvent.click(screen.getByRole("button", { name: "去授权中心管理" }));
    expect(onManage).toHaveBeenCalledWith("codex");
  });

  it("SubscriptionSourceCard = SourceCard(sourceKind=subscription)，空态引导去授权中心，有账号可设为默认", async () => {
    const onManage = vi.fn();
    const onReload = vi.fn();
    const meta = AUTH_SERVICES_BY_ID.codex;
    const { container, rerender } = render(
      <SubscriptionSourceCard meta={meta} view={undefined} onManage={onManage} onReload={onReload} />,
    );
    expect(container.querySelector('[data-source-kind="subscription"][data-agent="codex"]')).toBeTruthy();
    expect(screen.getByText(/尚未登录/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "授权中心管理" }));
    expect(onManage).toHaveBeenCalledWith("codex");

    rerender(<SubscriptionSourceCard meta={meta} view={makeView("codex", [makeAccount()])} onManage={onManage} onReload={onReload} />);
    expect(screen.getByText("dev@example.com")).toBeTruthy();
    expect(screen.getByText(/40\s*\/\s*100/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "设为默认" }));
    await waitFor(() => expect(setDefaultMock).toHaveBeenCalledWith("codex", "acc-1"));
    expect(onReload).toHaveBeenCalled();
  });

  it("ExternalSourceCard 渲染 external kind 并跳额度页", () => {
    const onOpenQuota = vi.fn();
    const { container } = render(<ExternalSourceCard platform={EXTERNAL_SOURCE_PLATFORMS[0]} onOpenQuota={onOpenQuota} />);
    expect(container.querySelector('[data-source-kind="external"]')).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "去额度页" }));
    expect(onOpenQuota).toHaveBeenCalled();
  });
});