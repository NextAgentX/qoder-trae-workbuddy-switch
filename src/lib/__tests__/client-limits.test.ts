// @vitest-environment jsdom
import { act, createElement as h, Fragment } from "react";
import { createRoot } from "react-dom/client";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import { AccountLimitBadge } from "@/components/account-limit-badge";
import { ClientLimitsCard } from "@/components/client-limits-card";
import { TooltipProvider } from "@/components/ui/tooltip";
import { clientLimits } from "@/lib/api";
import { accountLimits, clientName, limitRowKey } from "@/lib/client-limits";
import { useClientLimits } from "@/lib/use-client-limits";
import { useGatewayStore } from "@/stores/gateway";
import type { ClientLimitEntry, ClientLimitsResponse, Region } from "@/lib/types";

vi.mock("@/lib/api", () => ({ clientLimits: vi.fn() }));

function row(overrides: Partial<ClientLimitEntry> = {}): ClientLimitEntry {
  return {
    source: "codebuddy", account: "A", accountUid: "u", model: "pro", region: "cn",
    resetAt: Date.now() + 2000, occurredAt: Date.now(), evidenceAt: null,
    sessionId: "s", state: "unknown", occurrences: 1, code: 6004, codeText: null,
    status: 429, message: "429", cwd: null, agent: "cli", ...overrides,
  };
}

function snapshot(...limits: ClientLimitEntry[]): ClientLimitsResponse {
  return {
    region: "cn", since: null, now: Date.now(), limits,
    counts: {
      entries: limits.length, scanned: limits.length, skipped: 0,
      active: limits.filter((r) => r.state === "active").length,
      unknown: limits.filter((r) => r.state === "unknown").length,
    },
  };
}

function Panel({ region }: { region: Region }) {
  const ledger = useClientLimits(region);
  return h(Fragment, null,
    h("aside", null, h(AccountLimitBadge, { entries: ledger.byUid.get("u") })),
    h(ClientLimitsCard, { region, ledger }),
  );
}

function mount() {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const container = document.createElement("div");
  const root = createRoot(container);
  useGatewayStore.setState({
    refreshProbeStatus: vi.fn(), loadProbeLedger: vi.fn(), probePassive: {},
  });
  const render = (region: Region) => act(async () => {
    root.render(h(MemoryRouter, null, h(TooltipProvider, null, h(Panel, { region }))));
  });
  return { container, render, dispose: () => act(() => root.unmount()) };
}

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.resetAllMocks();
  useGatewayStore.setState(useGatewayStore.getInitialState(), true);
});

describe("client limits", () => {
  it("keeps both clients, groups only unfinished rows with a UID, and handles legacy entries", () => {
    const cb = row({ state: "active" });
    const wb = row({ source: undefined, resetAt: cb.resetAt });
    expect(clientName(wb)).toBe("WorkBuddy");
    expect(limitRowKey(wb)).not.toBe(limitRowKey(cb));
    const { byUid, nextReset } = accountLimits(snapshot(
      cb, wb, row({ accountUid: null, resetAt: 42 }), row({ state: "recovered", resetAt: 1 }),
    ));
    expect([...byUid]).toEqual([["u", [cb, wb]]]);
    expect(nextReset).toBe(42);
  });

  it("refreshes both views once, keeps unknown out of the gateway and removes recovered badges", async () => {
    vi.useFakeTimers();
    const api = vi.mocked(clientLimits);
    api.mockResolvedValueOnce(snapshot(row()))
      .mockResolvedValueOnce(snapshot(row({ state: "active" }), row({ model: null })))
      .mockResolvedValueOnce(snapshot(row({ state: "recovered" })));
    const panel = mount();
    try {
      await panel.render("cn");
      const badge = () => panel.container.querySelector("aside")?.textContent;
      expect(badge()).toContain("发生过限流，待确认");
      expect(badge()).toContain("重置");
      expect(panel.container.querySelector("li")?.textContent).toContain("CodeBuddy");
      expect(useGatewayStore.getState().probePassive.cn).toEqual({});
      const refresh = [...panel.container.querySelectorAll("button")]
        .find((button) => button.textContent?.includes("重新读取额度"));
      expect(refresh).toBeDefined();
      await act(async () => { refresh!.click(); });
      expect(api).toHaveBeenCalledTimes(2);
      expect(badge()).toContain("仍受限");
      expect(badge()).toContain("+1");
      expect(useGatewayStore.getState().probePassive.cn).toEqual({ u: { pro: "rate_limited_model" } });
      await act(async () => { await vi.advanceTimersByTimeAsync(2200); });
      expect(api).toHaveBeenCalledTimes(3);
      expect(badge()).toBe("");
      expect(panel.container.querySelector("li")?.textContent).toContain("已恢复");
      expect(useGatewayStore.getState().probePassive.cn).toEqual({});
    } finally { panel.dispose(); }
  });

  it("discards late CN responses after switching region", async () => {
    let resolve!: (value: ClientLimitsResponse) => void;
    vi.mocked(clientLimits)
      .mockImplementationOnce(() => new Promise((done) => { resolve = done; }))
      .mockResolvedValueOnce({ ...snapshot(), region: "global" });
    const panel = mount();
    try {
      await panel.render("cn");
      await panel.render("global");
      await act(async () => { resolve(snapshot(row())); });
      expect(panel.container.textContent).not.toContain("CodeBuddy");
      expect(useGatewayStore.getState().probePassive).toEqual({ global: {} });
    } finally { panel.dispose(); }
  });
});
