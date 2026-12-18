// @vitest-environment jsdom
/**
 * QoderAccountCard WS-12 交互补齐：
 *
 * 1. 页脚「更多」Radix DropdownMenu（QoderAccountMenu）：打开、Portal、菜单项选择回调、选中关闭；
 * 2. 冲突守卫：Portal 菜单项 / 菜单触发器点击不误开详情（菜单项自身回调只触发一次）；
 * 3. 键盘：卡片根 Enter / Space 开详情；勾选框 / 菜单触发器聚焦时不触发；
 * 4. Tooltip：临期徽章（非聚焦元素）pointer 悬浮打开，系统断言 content 的
 *    data-state / data-side / className、Portal 挂载位置与 aria-describedby 接线；
 *    并覆盖 jsdom 下稳定的关闭路径（pointerdown 触发器、Escape）。
 *
 * 说明：Qoder 卡的程序位按钮是原生 title 提示（非 Radix Tooltip），Radix Tooltip 仅用于
 * 临期徽章；jsdom 无真实布局，不验证定位 / 动画。**hover 移出（pointer-leave）关闭**在
 * jsdom 下无法稳定合成（详见 Tooltip describe 内注释），故不硬磨；关闭接线由
 * pointerdown / Escape 两条布局无关路径覆盖。
 * QoderPacksPopover 在本文件用桩隔离（其内部状态由 qoder-packs-popover.test.tsx 专门覆盖）。
 */
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { QoderAccountCard } from "@/components/qoder/qoder-account-card";
import { TooltipProvider } from "@/components/ui/tooltip";
import type { QoderAccountView, QoderWebCreditPacks } from "@/lib/api";

vi.mock("@/components/qoder/qoder-packs-popover", () => ({
  QoderPacksPopover: () => <div data-testid="qoder-packs-popover-stub" />,
}));

function makeAccount(overrides: Partial<QoderAccountView> = {}): QoderAccountView {
  return {
    uid: "q-1",
    name: "qoder-user",
    nickname: null,
    domain: "qoder.com",
    region: "cn",
    source: "pat",
    remark: null,
    group: null,
    expiresAt: null,
    hasAccessToken: true,
    hasRefreshToken: true,
    hasPersonalToken: false,
    accessTokenMasked: "tok****1234",
    credential: { access: "a", refresh: "r", pat: true, unrecognized: false },
    credentialSummary: "PAT 凭据",
    hasCredential: true,
    domainMismatch: false,
    addedAt: null,
    updatedAt: null,
    ...overrides,
  };
}

function renderCard(props: Partial<Parameters<typeof QoderAccountCard>[0]> = {}) {
  return render(<QoderAccountCard account={makeAccount()} {...props} />);
}

/**
 * 打开 Qoder 卡「更多」菜单并返回 Portal 内的 menu 节点。
 * Radix DropdownMenu 根 Trigger 在 jsdom 下由 pointerdown（而非 click）打开。
 */
async function openMoreMenu() {
  const trigger = screen.getByRole("button", { name: "qoder-user 的更多操作" });
  fireEvent.pointerDown(trigger, { button: 0, pointerType: "mouse" });
  fireEvent.mouseDown(trigger, { button: 0 });
  fireEvent.mouseUp(trigger, { button: 0 });
  fireEvent.click(trigger);
  return screen.findByRole("menu");
}

afterEach(() => cleanup());

describe("QoderAccountCard 更多下拉菜单", () => {
  it("点击触发器打开菜单，Portal 挂到 body，关键菜单项可见", async () => {
    renderCard({
      onOpenDetail: vi.fn(),
      onCheckin: vi.fn(),
      onExport: vi.fn(),
      onEditRemark: vi.fn(),
      onSetGroup: vi.fn(),
      onDelete: vi.fn(),
    });

    const trigger = screen.getByRole("button", { name: "qoder-user 的更多操作" });
    expect(trigger.getAttribute("aria-expanded")).toBe("false");

    const menu = await openMoreMenu();

    expect(trigger.getAttribute("aria-expanded")).toBe("true");
    expect(menu.closest("article")).toBeNull();
    expect(screen.getByRole("menuitem", { name: "查看详情" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "手动签到" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "导出账号" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "编辑备注" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "设置分组" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "删除账号" })).toBeTruthy();
  });

  it("选择「查看详情」只触发菜单项自身回调一次并关闭菜单（不被卡片冒泡重复触发）", async () => {
    const onOpenDetail = vi.fn();
    renderCard({ onOpenDetail });

    await openMoreMenu();
    fireEvent.click(screen.getByRole("menuitem", { name: "查看详情" }));

    expect(onOpenDetail).toHaveBeenCalledTimes(1);
    expect(onOpenDetail).toHaveBeenCalledWith(expect.objectContaining({ uid: "q-1" }));
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  });

  it("选择「删除账号」触发 onDelete，且不会顺带打开详情", async () => {
    const onDelete = vi.fn();
    const onOpenDetail = vi.fn();
    renderCard({ onDelete, onOpenDetail });

    await openMoreMenu();
    fireEvent.click(screen.getByRole("menuitem", { name: "删除账号" }));

    expect(onDelete).toHaveBeenCalledTimes(1);
    expect(onDelete).toHaveBeenCalledWith(expect.objectContaining({ uid: "q-1" }));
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

describe("QoderAccountCard 键盘打开详情与冲突守卫", () => {
  it("卡片根聚焦时 Enter / Space 打开详情并带回账号", () => {
    const onOpenDetail = vi.fn();
    renderCard({ onOpenDetail });

    const article = screen.getByRole("article");
    article.focus();
    fireEvent.keyDown(article, { key: "Enter" });
    fireEvent.keyDown(article, { key: " " });

    expect(onOpenDetail).toHaveBeenCalledTimes(2);
    expect(onOpenDetail).toHaveBeenCalledWith(expect.objectContaining({ uid: "q-1" }));
  });

  it("焦点在勾选框或菜单触发器上按 Enter 不打开详情", async () => {
    const onOpenDetail = vi.fn();
    const onToggleSelect = vi.fn();
    renderCard({ onOpenDetail, onToggleSelect });

    const checkbox = screen.getByRole("checkbox", { name: "选择 qoder-user" });
    fireEvent.keyDown(checkbox, { key: "Enter" });
    expect(onOpenDetail).not.toHaveBeenCalled();

    const trigger = screen.getByRole("button", { name: "qoder-user 的更多操作" });
    fireEvent.keyDown(trigger, { key: "Enter" });
    expect(await screen.findByRole("menu")).toBeTruthy();
    expect(onOpenDetail).not.toHaveBeenCalled();
  });
});

describe("QoderAccountCard 临期徽章 Tooltip", () => {
  const packs: QoderWebCreditPacks = {
    available: true,
    packs: [
      {
        group: "g-1",
        source: "PLAN",
        limit: 100,
        used: 10,
        remaining: 90,
        usagePercentage: 90,
        isActive: true,
        expiresAtMs: Date.now() + 3 * 24 * 60 * 60 * 1000,
      },
    ],
  };

  // Qoder 卡自身不包 TooltipProvider（生产由 App 根 Provider 提供），测试里显式包一层。
  function renderExpiryCard() {
    return render(
      <TooltipProvider delayDuration={0}>
        <QoderAccountCard account={makeAccount()} packs={packs} />
      </TooltipProvider>,
    );
  }

  it("pointer 悬浮打开：content 的 data-state/data-side/className、Portal 位置与 aria-describedby 接线完整", async () => {
    renderExpiryCard();

    // 临期徽章文案含「最近到期」。Badge 非 asChild 时把文本包进内层 span.truncate，
    // getByText 拿到内层 span；Radix TooltipTrigger(asChild) 把触发器属性合并到外层
    // 根节点（data-slot 被覆盖为 tooltip-trigger，data-state / aria-describedby 都在它上面；
    // 事件靠冒泡，在内层 span 上派发即可）。
    const badgeText = screen.getByText(/最近到期/);
    const trigger = badgeText.closest("[data-slot='tooltip-trigger']") as HTMLElement;
    fireEvent.pointerMove(badgeText, { pointerType: "mouse" });

    const tooltip = await screen.findByRole("tooltip", undefined, { timeout: 3000 });
    expect(tooltip.textContent).toContain("按到期时间分批");

    // Radix Tooltip 的打开态被细分为 instant-open / delayed-open（源码 stateAttribute），
    // 并非通用的字面 "open"；这里断言「处于打开态」而非具体延时档位（delayDuration=0 下
    // 首帧可能走 0ms 延时档，两值都合法）。
    expect(["instant-open", "delayed-open"]).toContain(tooltip.getAttribute("data-state"));
    expect(["instant-open", "delayed-open"]).toContain(trigger.getAttribute("data-state"));
    // 卡片显式传 side="top"，Popper 把它写到 content 的 data-side。
    expect(tooltip.getAttribute("data-side")).toBe("top");
    // 封装层 TooltipContent 的稳定样式钩子（不依赖布局像素）。
    expect(tooltip.className).toContain("bg-popover");
    expect(tooltip.className).toContain("rounded-md");
    expect(tooltip.className).toContain("z-50");

    // Portal：content 不在卡片 <article> 内，而是挂到 document.body。
    expect(tooltip.closest("article")).toBeNull();
    expect(document.body.contains(tooltip)).toBe(true);

    // 打开后 Radix 把 tooltip id 写到触发器的 aria-describedby（trigger+content 接线证据）。
    expect(trigger.getAttribute("aria-describedby")).toBe(tooltip.id);
    expect(document.querySelector(`[aria-describedby="${tooltip.id}"]`)).toBe(trigger);
  });

  it("pointerdown 触发器（Radix 按压即关）后浮层卸载", async () => {
    renderExpiryCard();
    const badge = screen.getByText(/最近到期/);
    fireEvent.pointerMove(badge, { pointerType: "mouse" });
    await screen.findByRole("tooltip");

    // Radix Trigger 的 onPointerDown 在 open 时直接 onClose（react-tooltip 源码）。
    fireEvent.pointerDown(badge, { button: 0, pointerType: "mouse" });

    await waitFor(() => expect(screen.queryByRole("tooltip")).toBeNull());
  });

  it("Escape 关闭浮层（DismissableLayer onDismiss）", async () => {
    renderExpiryCard();
    const badge = screen.getByText(/最近到期/);
    fireEvent.pointerMove(badge, { pointerType: "mouse" });
    const tooltip = await screen.findByRole("tooltip");

    fireEvent.keyDown(tooltip, { key: "Escape" });

    await waitFor(() => expect(screen.queryByRole("tooltip")).toBeNull());
  });

  /*
   * jsdom 下「鼠标移出徽章（pointer-leave）关闭」为何不直接断言（WS-15 实测）：
   *
   * 1. 本卡 Tooltip 用默认 hoverable 模式（未设 disableHoverableContent）。Radix 源码中
   *    Trigger 的 React onPointerLeave 在 hoverable 时**只清打开延时 timer**，并不直接
   *    setOpen(false)（node_modules/@radix-ui/react-tooltip/dist/index.mjs
   *    onTriggerLeave：disableHoverableContent 为 false 时仅 clearTimeout）。
   * 2. 真正的「移出关闭」由 TooltipContentHoverable 的 grace-area 完成：在 trigger/content
   *    上监听**原生** pointerleave → 用 getBoundingClientRect() 算出口边与多边形 hull →
   *    document pointermove 做命中判定，指针移出 grace 多边形才 onClose（同文件
   *    handleCreateGraceArea / handleTrackPointerGrace，约 248-293 行）。
   * 3. jsdom 不做布局，getBoundingClientRect 全为 0，合成 pointer 事件也不模拟真实指针
   *    移动 / :hover / pointer capture；实测「pointerleave(badge) + pointermove(document)」
   *    序列不能稳定触发 onClose（grace 多边形退化、命中判定不成立）。因此不硬磨这条
   *    依赖真实布局与指针追踪的 hover-leave 路径。
   *
   * 已覆盖的关闭接线（均布局无关、jsdom 稳定）：
   * - pointerdown 触发器：Radix Trigger onPointerDown 在 open 时直接 onClose
   *   （onClick 也走同一个 onClose，本文件未单独再写 click 用例）；
   * - Escape：TooltipContent 的 DismissableLayer onDismiss → onClose。
   * 另：该徽章是合并到 Badge span 的非聚焦元素（无 tabIndex），focus→blur 关闭不适用；
   * WB / Trae 可聚焦 trigger 的失焦关闭由各自卡片测试覆盖。
   */
});
