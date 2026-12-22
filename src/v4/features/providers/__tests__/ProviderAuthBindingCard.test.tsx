// @vitest-environment jsdom
// v17.2 阶段 2 · O4 平台供应商卡只读登录态摘要渲染测试。
// 断言：匹配池账号时渲染 data-role="pv-auth-binding" 三态；无匹配 / 无 join 时不渲染（不造 0）。
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, within } from "@testing-library/react";

import { PlatformProviderCard } from "../ProviderCard";
import type { ProviderPlatformProjection } from "../providers-impact";
import type { ProviderAuthBindingStatus } from "../providers-auth-binding";

function binding(overrides: Partial<ProviderAuthBindingStatus> = {}): ProviderAuthBindingStatus {
  return {
    platformId: "wb-cn",
    matched: true,
    poolTarget: "wb-cn",
    accountCount: 2,
    availableCount: 2,
    loggedIn: true,
    cooling: 0,
    disabled: 0,
    needsRelogin: 0,
    excluded: 0,
    accounts: [
      { uid: "a1", name: "账号A", status: "active", credits: 100, cooling: false, disabled: false, needsRelogin: false, excluded: false },
      { uid: "a2", name: "账号B", status: "active", credits: 50, cooling: false, disabled: false, needsRelogin: false, excluded: false },
    ],
    reason: "matched",
    ...overrides,
  };
}

function platform(
  authBinding: ProviderAuthBindingStatus | undefined,
  overrides: Partial<ProviderPlatformProjection> = {},
): ProviderPlatformProjection {
  return {
    id: "wb-cn",
    name: "WorkBuddy 国内",
    models: ["wb-model-1"],
    authBinding,
    ...overrides,
  };
}

function renderCard(authBinding: ProviderAuthBindingStatus | undefined, overrides?: Partial<ProviderPlatformProjection>) {
  return render(
    <PlatformProviderCard
      platform={platform(authBinding, overrides)}
      onNavigateAgentBinding={vi.fn()}
      onNavigateAccounts={vi.fn()}
    />,
  );
}

afterEach(() => cleanup());

describe("PlatformProviderCard · O4 只读账号绑定摘要", () => {
  it("匹配且已登录：渲染登录行、可用数与账号名摘要", () => {
    renderCard(binding());
    const row = document.querySelector('[data-role="pv-auth-binding"]') as HTMLElement | null;
    expect(row).toBeTruthy();
    expect(row?.getAttribute("data-logged-in")).toBe("true");
    expect(within(row!).getByText(/已登录 · 可用 2/)).toBeTruthy();
    expect(within(row!).getByText("账号A")).toBeTruthy();
    expect(within(row!).getByText("账号B")).toBeTruthy();
  });

  it("匹配但无可用账号：渲染 warn 态文案（不伪造已登录）", () => {
    renderCard(binding({ loggedIn: false, availableCount: 0 }));
    const row = document.querySelector('[data-role="pv-auth-binding"]') as HTMLElement | null;
    expect(row).toBeTruthy();
    expect(row?.getAttribute("data-logged-in")).toBe("false");
    expect(within(row!).getByText("登录态：无可用账号")).toBeTruthy();
  });

  it("匹配但登录态未知（计数缺失）：渲染未知态，不冒充未登录", () => {
    renderCard(binding({ loggedIn: null, availableCount: null }));
    const row = document.querySelector('[data-role="pv-auth-binding"]') as HTMLElement | null;
    expect(row).toBeTruthy();
    expect(row?.getAttribute("data-logged-in")).toBe("unknown");
    expect(within(row!).getByText("登录状态未知")).toBeTruthy();
  });

  it("匹配且有排除账号：渲染排除计数 chip", () => {
    renderCard(binding({ excluded: 1 }));
    const row = document.querySelector('[data-role="pv-auth-binding"]') as HTMLElement | null;
    expect(within(row!).getByText("已排除 1")).toBeTruthy();
  });

  it("matched=false（无匹配池）：不渲染绑定行，也不出现伪造 0 文案", () => {
    renderCard(binding({ matched: false, loggedIn: null, accountCount: null, availableCount: null, reason: "no-pool" }));
    expect(document.querySelector('[data-role="pv-auth-binding"]')).toBeNull();
    expect(document.body.textContent).not.toContain("已登录");
  });

  it("未接入池数据（authBinding=undefined）：不渲染绑定行", () => {
    renderCard(undefined);
    expect(document.querySelector('[data-role="pv-auth-binding"]')).toBeNull();
  });

  it("绑定行为只读：卡片内没有任何写操作按钮（仅保留跳转入口）", () => {
    renderCard(binding());
    const card = document.querySelector('[data-role="pv-platform-card"]') as HTMLElement;
    expect(within(card).queryByRole("button", { name: /编辑/ })).toBeNull();
    expect(within(card).queryByRole("button", { name: /删除/ })).toBeNull();
    expect(within(card).getByRole("button", { name: /去 Agent 绑定/ })).toBeTruthy();
    expect(within(card).getByRole("button", { name: /管理账号/ })).toBeTruthy();
  });
});
