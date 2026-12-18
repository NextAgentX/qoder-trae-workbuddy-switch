// @vitest-environment jsdom
/**
 * TraeAccountCard WS-12 交互补齐：
 *
 * 1. 页脚「更多」Radix DropdownMenu：打开、Portal 渲染、菜单项选择回调、选中关闭；
 * 2. 冲突守卫：Portal 菜单项 / 菜单触发器点击不误开详情；
 * 3. 键盘：卡片根 Enter / Space 开详情；勾选框 / 菜单触发器聚焦时不触发；
 * 4. Tooltip：聚焦可切换的 Trae 程序位按钮后出现切换提示，失焦关闭。
 *
 * 限制：jsdom 无真实布局与指针，Tooltip 仅验证 focus 路径；hover 与定位动画不覆盖。
 */
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { TraeAccountCard, type TraeProgram } from "@/components/trae-account-card";
import type { TraeAccount } from "@/lib/trae-types";

function makeAccount(overrides: Partial<TraeAccount> = {}): TraeAccount {
  return {
    userId: "u-1",
    name: "用户48465672787",
    groupId: null,
    jwt: "jwt-token",
    jwtExpHours: 12,
    jwtExpTimestamp: Math.floor(Date.now() / 1000) + 3600,
    jwtStatus: "ok",
    checkedToday: false,
    credits: 100,
    remainingCredits: 100,
    creditsExpireAt: null,
    creditPackages: [],
    deviceIdMasked: null,
    cooldownType: null,
    cooldownUntil: null,
    cooldownReason: null,
    cooldownSince: null,
    hasRefreshToken: true,
    deviceBound: true,
    jwtAutoRefresh: true,
    addedAt: null,
    updatedAt: null,
    remark: null,
    ...overrides,
  };
}

function makeProgram(overrides: Partial<TraeProgram> = {}): TraeProgram {
  return {
    region: "cn",
    variant: "trae_cn",
    program: "trae_work",
    label: "Trae Work",
    installed: true,
    hasDataDir: true,
    current: false,
    ...overrides,
  };
}

const requiredProps = {
  onSaveLogin: vi.fn(),
  onRefreshJwt: vi.fn(),
  onClearCooldown: vi.fn(),
  onDelete: vi.fn(),
};

function renderCard(props: Partial<Parameters<typeof TraeAccountCard>[0]> = {}) {
  return render(<TraeAccountCard account={makeAccount()} {...requiredProps} {...props} />);
}

/**
 * 打开 Trae 卡「更多」菜单并返回 Portal 内的 menu 节点。
 * Radix DropdownMenu 根 Trigger 在 jsdom 下由 pointerdown（而非 click）打开。
 */
async function openMoreMenu() {
  const trigger = screen.getByRole("button", { name: "管理账号 用户48465672787" });
  fireEvent.pointerDown(trigger, { button: 0, pointerType: "mouse" });
  fireEvent.mouseDown(trigger, { button: 0 });
  fireEvent.mouseUp(trigger, { button: 0 });
  fireEvent.click(trigger);
  return screen.findByRole("menu");
}

afterEach(() => cleanup());

describe("TraeAccountCard 更多下拉菜单", () => {
  it("点击触发器打开菜单，Portal 挂到 body，关键菜单项可见", async () => {
    renderCard({
      programs: [makeProgram({ current: true })],
      onOpenDetail: vi.fn(),
      onRefreshCredits: vi.fn(),
      onCheckin: vi.fn(),
      onEditRemark: vi.fn(),
    });

    const trigger = screen.getByRole("button", { name: "管理账号 用户48465672787" });
    expect(trigger.getAttribute("aria-expanded")).toBe("false");

    const menu = await openMoreMenu();

    expect(trigger.getAttribute("aria-expanded")).toBe("true");
    expect(menu.closest("article")).toBeNull();
    expect(screen.getByRole("menuitem", { name: "查看账号详情" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "保存登录态" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "刷新 JWT" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "刷新积分" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "手动签到" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "编辑备注" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "删除账号" })).toBeTruthy();
  });

  it("选择「刷新积分」触发回调并关闭菜单", async () => {
    const onRefreshCredits = vi.fn();
    renderCard({ onRefreshCredits });

    await openMoreMenu();
    fireEvent.click(screen.getByRole("menuitem", { name: "刷新积分" }));

    expect(onRefreshCredits).toHaveBeenCalledTimes(1);
    expect(onRefreshCredits).toHaveBeenCalledWith(expect.objectContaining({ userId: "u-1" }));
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  });

  it("选择「删除账号」触发 onDelete，且不会顺带打开详情", async () => {
    const onDelete = vi.fn();
    const onOpenDetail = vi.fn();
    renderCard({ onDelete, onOpenDetail });

    await openMoreMenu();
    fireEvent.click(screen.getByRole("menuitem", { name: "删除账号" }));

    expect(onDelete).toHaveBeenCalledTimes(1);
    expect(onDelete).toHaveBeenCalledWith(expect.objectContaining({ userId: "u-1" }));
    expect(onOpenDetail).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  });

  it("点击菜单触发器本身不会顺带打开详情", async () => {
    const onOpenDetail = vi.fn();
    renderCard({ onOpenDetail });

    await openMoreMenu();
    expect(onOpenDetail).not.toHaveBeenCalled();
  });
});

describe("TraeAccountCard 键盘打开详情与冲突守卫", () => {
  it("卡片根聚焦时 Enter / Space 打开详情并带回账号", () => {
    const onOpenDetail = vi.fn();
    renderCard({ onOpenDetail });

    const article = screen.getByRole("article");
    article.focus();
    fireEvent.keyDown(article, { key: "Enter" });
    fireEvent.keyDown(article, { key: " " });

    expect(onOpenDetail).toHaveBeenCalledTimes(2);
    expect(onOpenDetail).toHaveBeenCalledWith(expect.objectContaining({ userId: "u-1" }));
  });

  it("焦点在勾选框或菜单触发器上按 Enter 不打开详情", async () => {
    const onOpenDetail = vi.fn();
    const onToggleSelect = vi.fn();
    renderCard({ onOpenDetail, onToggleSelect });

    const checkbox = screen.getByRole("checkbox", { name: "选择账号 用户48465672787" });
    fireEvent.keyDown(checkbox, { key: "Enter" });
    expect(onOpenDetail).not.toHaveBeenCalled();

    const trigger = screen.getByRole("button", { name: "管理账号 用户48465672787" });
    fireEvent.keyDown(trigger, { key: "Enter" });
    expect(await screen.findByRole("menu")).toBeTruthy();
    expect(onOpenDetail).not.toHaveBeenCalled();
  });
});

describe("TraeAccountCard 程序位 Tooltip", () => {
  it("聚焦可切换的 Trae Work 按钮后出现切换提示，失焦关闭", async () => {
    renderCard({
      programs: [makeProgram()],
      onSwitchTo: vi.fn(),
      featuresDisabled: false,
    });

    const button = screen.getByRole("button", { name: "切换到 Trae Work" });
    expect((button as HTMLButtonElement).disabled).toBe(false);

    button.focus();
    const tooltip = await screen.findByRole("tooltip");
    expect(tooltip.textContent).toContain("切换为 Trae Work 当前账号（会重启 Trae Work）");

    fireEvent.blur(button);
    await waitFor(() => expect(screen.queryByRole("tooltip")).toBeNull());
  });
});
