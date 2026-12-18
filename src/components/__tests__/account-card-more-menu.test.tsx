// @vitest-environment jsdom
/**
 * AccountCard（WorkBuddy 账号卡）WS-12 交互补齐：
 *
 * 1. 页脚「更多」Radix DropdownMenu：点击触发器打开、内容经 Portal 挂到 body、
 *    菜单项选择触发对应回调、选中后菜单关闭；
 * 2. 冲突守卫：点击 Portal 菜单项 / 卡内菜单触发器都不会顺带打开详情
 *    （2026-10-22「点菜单顺带开抽屉」回归，守卫在 `lib/account-open-guard.ts`）；
 * 3. 键盘：卡片根聚焦时 Enter / Space 打开详情；焦点在勾选框 / 菜单触发器上时不触发；
 * 4. Tooltip：聚焦可用的 IDE 程序位按钮后 Radix Tooltip 内容出现，失焦关闭。
 *
 * 限制：jsdom 无真实布局与指针，Tooltip 只验证 Radix 可触发的 focus 路径；
 * 鼠标 hover（pointermove）与真实定位 / 动画不在本环境覆盖。
 */
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { AccountCard } from "@/components/account-card";
import type { AccountMeta } from "@/lib/types";

function makeAccount(overrides: Partial<AccountMeta> = {}): AccountMeta {
  return {
    id: "a-1",
    uid: "uid-1",
    email: "jacky@example.com",
    nickname: "Jacky",
    enterpriseName: null,
    expiresAt: null,
    refreshExpiresAt: null,
    refreshedAt: null,
    createdAt: null,
    needsRelogin: false,
    needsReloginReason: null,
    ...overrides,
  };
}

function renderCard(props: Partial<Parameters<typeof AccountCard>[0]> = {}) {
  return render(<AccountCard account={makeAccount()} onDelete={vi.fn()} {...props} />);
}

/**
 * 打开 WB 卡「更多」菜单并返回 Portal 内的 menu 节点。
 * Radix DropdownMenu 根 Trigger 在 jsdom 下由 pointerdown（而非 click）打开，
 * 故按真实鼠标序列派发 pointer/mouse 事件；键盘 Enter 路径另由键盘用例覆盖。
 */
async function openMoreMenu() {
  const trigger = screen.getByRole("button", { name: "管理账号 Jacky" });
  fireEvent.pointerDown(trigger, { button: 0, pointerType: "mouse" });
  fireEvent.mouseDown(trigger, { button: 0 });
  fireEvent.mouseUp(trigger, { button: 0 });
  fireEvent.click(trigger);
  return screen.findByRole("menu");
}

afterEach(() => cleanup());

describe("AccountCard 更多下拉菜单", () => {
  it("点击触发器打开菜单，内容经 Portal 渲染到 body，菜单项可见", async () => {
    renderCard({ onExport: vi.fn(), onToggleAutomation: vi.fn() });

    const trigger = screen.getByRole("button", { name: "管理账号 Jacky" });
    expect(trigger.getAttribute("aria-expanded")).toBe("false");

    const menu = await openMoreMenu();

    expect(trigger.getAttribute("aria-expanded")).toBe("true");
    // Portal 内容不在 <article> 子树内（DOM 上挂到 body）。
    expect(menu.closest("article")).toBeNull();
    expect(screen.getByRole("menuitem", { name: "导出账号" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "暂停自动任务" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "删除账号" })).toBeTruthy();
  });

  it("选择「导出账号」触发回调并关闭菜单", async () => {
    const onExport = vi.fn();
    renderCard({ onExport });

    await openMoreMenu();
    fireEvent.click(screen.getByRole("menuitem", { name: "导出账号" }));

    expect(onExport).toHaveBeenCalledTimes(1);
    expect(onExport).toHaveBeenCalledWith(expect.objectContaining({ id: "a-1" }));
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  });

  it("选择「删除账号」触发 onDelete 并关闭菜单", async () => {
    const onDelete = vi.fn();
    renderCard({ onDelete });

    await openMoreMenu();
    fireEvent.click(screen.getByRole("menuitem", { name: "删除账号" }));

    expect(onDelete).toHaveBeenCalledTimes(1);
    expect(onDelete).toHaveBeenCalledWith(expect.objectContaining({ id: "a-1" }));
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  });

  it("点击 Portal 菜单项与菜单触发器都不会顺带打开详情", async () => {
    const onOpenDetail = vi.fn();
    const onDelete = vi.fn();
    renderCard({ onOpenDetail, onDelete });

    // 1) Portal 里的菜单项：React 事件仍冒泡回 <article>，但守卫按 DOM 子树拦截。
    await openMoreMenu();
    fireEvent.click(screen.getByRole("menuitem", { name: "删除账号" }));
    expect(onDelete).toHaveBeenCalledTimes(1);
    expect(onOpenDetail).not.toHaveBeenCalled();

    // 2) 卡内的菜单触发器本身（button 命中忽略选择器）。
    await openMoreMenu();
    expect(onOpenDetail).not.toHaveBeenCalled();
  });
});

describe("AccountCard 键盘打开详情与冲突守卫", () => {
  it("卡片根聚焦时 Enter / Space 打开详情并带回账号", () => {
    const onOpenDetail = vi.fn();
    renderCard({ onOpenDetail });

    const article = screen.getByRole("article");
    article.focus();
    fireEvent.keyDown(article, { key: "Enter" });
    fireEvent.keyDown(article, { key: " " });

    expect(onOpenDetail).toHaveBeenCalledTimes(2);
    expect(onOpenDetail).toHaveBeenCalledWith(expect.objectContaining({ id: "a-1" }));
  });

  it("焦点在勾选框或菜单触发器上按 Enter 不打开详情", async () => {
    const onOpenDetail = vi.fn();
    const onToggleSelect = vi.fn();
    renderCard({ onOpenDetail, onToggleSelect });

    // 勾选框是卡片内部控件：article 的 onKeyDown 因 target≠currentTarget 直接返回。
    const checkbox = screen.getByRole("checkbox", { name: "选择账号 Jacky" });
    fireEvent.keyDown(checkbox, { key: "Enter" });
    expect(onOpenDetail).not.toHaveBeenCalled();

    // 菜单触发器上的 Enter 由 Radix 消费开菜单，同样不应触发卡片详情。
    const trigger = screen.getByRole("button", { name: "管理账号 Jacky" });
    fireEvent.keyDown(trigger, { key: "Enter" });
    expect(await screen.findByRole("menu")).toBeTruthy();
    expect(onOpenDetail).not.toHaveBeenCalled();
  });
});

describe("AccountCard 程序位 Tooltip", () => {
  it("聚焦可用的 IDE 程序位按钮后出现重启提示，失焦后关闭", async () => {
    renderCard({
      featuresDisabled: false,
      codebuddyCnIdeAvailable: true,
      onSwitchCodebuddyCnIde: vi.fn(),
    });

    const button = screen.getByRole("button", { name: "切换到 CodeBuddy IDE" });
    expect((button as HTMLButtonElement).disabled).toBe(false);

    button.focus();
    const tooltip = await screen.findByRole("tooltip");
    expect(tooltip.textContent).toContain("切换到 CodeBuddy IDE（会重启 IDE）");

    fireEvent.blur(button);
    await waitFor(() => expect(screen.queryByRole("tooltip")).toBeNull());
  });
});
