// 授权中心视图纯模型单测：10 家目录 / 偏好持久化 / 展示模型 / 汇总口径。
import { describe, expect, it } from "vitest";

import type { AccountView, AgentAccountsOverview } from "@/lib/api/upstream-accounts";
import {
  AUTH_LOGIN_METHODS,
  AUTH_PREFS_STORAGE_KEY,
  AUTH_SERVICES,
  AUTH_SERVICES_BY_ID,
  AUTH_SERVICE_ORDER,
  accountBadgesOf,
  accountDisplayName,
  accountRowDot,
  accountRowSub,
  agentViewOf,
  canSwitchApp,
  credentialKindLabel,
  defaultAuthPrefs,
  loadAuthPrefs,
  moveAuthService,
  orderedAuthServiceIds,
  overviewStats,
  quotaViewOf,
  resetAuthPrefs,
  saveAuthPrefs,
  toggleHiddenAuthService,
} from "../accounts-auth-model";

function fakeStorage(initial: Record<string, string> = {}) {
  const data = { ...initial };
  return {
    data,
    getItem: (key: string) => (key in data ? data[key] : null),
    setItem: (key: string, value: string) => { data[key] = value; },
  };
}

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

describe("授权中心 · 10 家服务目录", () => {
  it("10 家服务、order 1..10 唯一；默认顺序按 order；10 家登录流全部就绪（P0 三家 + P1 七家）", () => {
    expect(AUTH_SERVICES).toHaveLength(10);
    expect(AUTH_SERVICE_ORDER).toEqual([
      "claude", "codex", "copilot", "grokbuild", "kimi", "dsh", "agy", "workbuddy", "codebuddy", "qoder",
    ]);
    expect(new Set(AUTH_SERVICES.map((s) => s.order)).size).toBe(10);
    expect(AUTH_SERVICES.filter((s) => s.ready)).toHaveLength(10);
    expect(AUTH_SERVICES_BY_ID.codex.gateway).toBe("codex");
    expect(AUTH_SERVICES_BY_ID.workbuddy.requiresClosed).toBe(true);
    // 每家都有登录方式入口；P1 七家与后端 auth 能力块（login.*）对齐
    for (const s of AUTH_SERVICES) expect(AUTH_LOGIN_METHODS[s.id]?.length).toBeGreaterThan(0);
    expect(AUTH_LOGIN_METHODS.claude.map((m) => m.method)).toEqual(["cli", "snapshot"]);
    expect(AUTH_LOGIN_METHODS.dsh.map((m) => m.method)).toEqual(["browser", "cli", "snapshot"]);
    expect(AUTH_LOGIN_METHODS.qoder.map((m) => m.method)).toEqual(["browser", "snapshot"]);
    expect(AUTH_LOGIN_METHODS.agy.map((m) => m.method)).toEqual(["cli"]);
    expect(AUTH_LOGIN_METHODS.workbuddy.map((m) => m.method)).toEqual(["snapshot"]);
  });
});

describe("授权中心 · 偏好（localStorage）", () => {
  it("默认值：自动开浏览器 / 自动查额度开、无隐藏、默认顺序", () => {
    const prefs = loadAuthPrefs(fakeStorage());
    expect(prefs).toEqual(defaultAuthPrefs());
    expect(prefs.autoOpenBrowser).toBe(true);
    expect(prefs.autoQuota).toBe(true);
    expect(prefs.hidden).toEqual([]);
    expect(prefs.order).toEqual(AUTH_SERVICE_ORDER);
  });

  it("坏 JSON / 未知 id 回退安全值；order 去重并补齐缺失项", () => {
    expect(loadAuthPrefs(fakeStorage({ [AUTH_PREFS_STORAGE_KEY]: "{bad" }))).toEqual(defaultAuthPrefs());
    const loaded = loadAuthPrefs(fakeStorage({
      [AUTH_PREFS_STORAGE_KEY]: JSON.stringify({
        autoOpenBrowser: false,
        autoQuota: false,
        hidden: ["codex", "unknown-agent", 42],
        order: ["qoder", "qoder", "unknown", "codex"],
      }),
    }));
    expect(loaded.autoOpenBrowser).toBe(false);
    expect(loaded.autoQuota).toBe(false);
    expect(loaded.hidden).toEqual(["codex"]);
    expect(loaded.order.slice(0, 2)).toEqual(["qoder", "codex"]);
    expect(loaded.order).toHaveLength(10);
  });

  it("saveAuthPrefs 落盘并被 load 读回；隐藏服务不出现在可见顺序", () => {
    const storage = fakeStorage();
    const prefs = toggleHiddenAuthService(defaultAuthPrefs(), "claude");
    saveAuthPrefs(prefs, storage);
    const loaded = loadAuthPrefs(storage);
    expect(loaded.hidden).toEqual(["claude"]);
    expect(orderedAuthServiceIds(loaded)[0]).toBe("codex");
    expect(orderedAuthServiceIds(loaded)).not.toContain("claude");
  });

  it("moveAuthService 上移 / 下移只动可见项；边界不越界", () => {
    const base = defaultAuthPrefs();
    const movedUp = moveAuthService(base, "codex", "up");
    expect(orderedAuthServiceIds(movedUp).slice(0, 2)).toEqual(["codex", "claude"]);
    const movedDown = moveAuthService(base, "claude", "down");
    expect(orderedAuthServiceIds(movedDown).slice(0, 2)).toEqual(["codex", "claude"]);
    // 边界：第一位上移 / 最后一位下移不变
    expect(orderedAuthServiceIds(moveAuthService(base, "claude", "up"))).toEqual(AUTH_SERVICE_ORDER);
    expect(orderedAuthServiceIds(moveAuthService(base, "qoder", "down"))).toEqual(AUTH_SERVICE_ORDER);
    // 隐藏项不参与排序
    const withHidden = toggleHiddenAuthService(base, "codex");
    expect(orderedAuthServiceIds(moveAuthService(withHidden, "copilot", "up")).slice(0, 2)).toEqual(["copilot", "claude"]);
  });

  it("resetAuthPrefs 恢复默认", () => {
    expect(resetAuthPrefs()).toEqual(defaultAuthPrefs());
  });
});

describe("授权中心 · 账号展示模型", () => {
  it("quotaViewOf：窗口 → CapacityMeter 行；空值 ≠ 0（缺失给原因）", () => {
    const view = quotaViewOf({
      plan: "Pro",
      windows: [
        { id: "5h", used: 32, limit: 100, resetAt: 1000 },
        { id: "7d", used: 61, limit: 100, resetAt: 2000 },
        { id: "broken", used: null, limit: 100, resetAt: null },
      ],
      credits: { balance: 120.5, resetCredits: 2, unlimited: false },
    });
    expect(view.lines).toEqual([
      { label: "5h", used: 32, limit: 100, resetAt: 1000 },
      { label: "7d", used: 61, limit: 100, resetAt: 2000 },
    ]);
    expect(view.extraText).toBe("积分余额 120.5 · 重置次数 2");
    expect(view.note).toBeNull();

    expect(quotaViewOf(null)).toEqual({ lines: [], extraText: null, note: "未采集额度" });
    expect(quotaViewOf({ windows: [], credits: { unlimited: true } })).toEqual({
      lines: [],
      extraText: "积分不限",
      note: null,
    });
    expect(quotaViewOf({ windows: [] }).note).toBe("暂无窗口数据");
  });

  it("徽标 / 圆点 / 次要说明 / 名称回退 / 凭据类型标签", () => {
    const full = account({
      id: "acc-1",
      agentId: "codex",
      identity: { login: "jackey@example.com", plan: "Pro", org: "Demo Org", edition: null },
      default: true,
      inUse: true,
      needsRelogin: true,
      nativeSlot: "slot-1",
    });
    expect(accountBadgesOf(full).map((b) => `${b.label}:${b.tone}`)).toEqual([
      "默认:accent", "在用:ok", "待重登:warn", "槽位 slot-1:outline",
    ]);
    expect(accountRowDot(full)).toBe("warn");
    expect(accountRowDot(account({ id: "a", agentId: "codex", inUse: true }))).toBe("ok");
    expect(accountRowDot(account({ id: "a", agentId: "codex" }))).toBe("idle");
    expect(accountRowSub(full)).toBe("Pro · Demo Org");
    expect(accountDisplayName(full)).toBe("jackey@example.com");
    expect(accountDisplayName(account({ id: "acc-raw", agentId: "codex" }))).toBe("acc-raw");
    expect(credentialKindLabel(full)).toBe("OAuth");
    expect(credentialKindLabel(account({ id: "a", agentId: "codex", credentialKind: "snapshot" }))).toBe("快照");
  });

  it("canSwitchApp：待重登不可切；需关 App 的服务给出原因；就绪服务可切", () => {
    expect(canSwitchApp(account({ id: "a", agentId: "codex", needsRelogin: true }), AUTH_SERVICES_BY_ID.codex).allowed).toBe(false);
    const wb = canSwitchApp(account({ id: "a", agentId: "workbuddy" }), AUTH_SERVICES_BY_ID.workbuddy);
    expect(wb.allowed).toBe(true);
    expect(wb.reason).toContain("完全退出");
    expect(canSwitchApp(account({ id: "a", agentId: "codex" }), AUTH_SERVICES_BY_ID.codex)).toEqual({ allowed: true, reason: null });
  });

  it("agentViewOf 缺失回退空视图；overviewStats 口径与原型一致", () => {
    const overview: AgentAccountsOverview = {
      agents: [
        {
          agentId: "codex",
          capacity: { total: 2, enabled: 2, needsRelogin: 1, defaultAccountId: "c1" },
          sections: {},
          accounts: [
            account({ id: "c1", agentId: "codex", default: true, inUse: true }),
            account({ id: "c2", agentId: "codex", needsRelogin: true }),
          ],
        },
        {
          agentId: "copilot",
          capacity: { total: 1, enabled: 1, needsRelogin: 0, defaultAccountId: "p1" },
          sections: {},
          accounts: [account({ id: "p1", agentId: "copilot", default: true })],
        },
      ],
    };
    expect(agentViewOf(overview, "codex").accounts).toHaveLength(2);
    expect(agentViewOf(overview, "qoder")).toEqual({
      agentId: "qoder",
      capacity: { total: 0, enabled: 0, needsRelogin: 0, defaultAccountId: null },
      sections: {},
      accounts: [],
    });
    expect(overviewStats(overview)).toEqual({ agents: 2, accounts: 3, authAgents: 2, needsRelogin: 1 });
    expect(overviewStats(null)).toEqual({ agents: 0, accounts: 0, authAgents: 0, needsRelogin: 0 });
  });
});