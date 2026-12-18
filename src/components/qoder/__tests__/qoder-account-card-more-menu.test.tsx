// @vitest-environment jsdom
/**
 * QoderAccountCard WS-12 交互补齐：
 *
 * 1. 页脚「更多」Radix DropdownMenu（QoderAccountMenu）：打开、Portal、菜单项选择回调、选中关闭；
 * 2. 冲突守卫：Portal 菜单项 / 菜单触发器点击不误开详情（菜单项自身回调只触发一次）；
 * 3. 键盘：卡片根 Enter / Space 开详情；勾选框 / 菜单触发器聚焦时不触发；
 * 4. Tooltip：临期徽章（非聚焦元素）用 Radix 可触发的 pointer 事件验证浮层内容出现。
 *
 * 说明：Qoder 卡的程序位按钮是原生 title 提示（非 Radix Tooltip），Radix Tooltip 仅用于
 * 临期徽章；jsdom 无真实布局，pointer 路径只验证事件接线与内容挂载，不验证定位 / 动画。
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
  it("pointer 悬浮临期徽章后出现逐批到期明细，并通过 aria-describedby 关联触发器", async () => {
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
    render(
      <TooltipProvider delayDuration={0}>
        <QoderAccountCard account={makeAccount()} packs={packs} />
      </TooltipProvider>,
    );

    // 临期徽章文案含「最近到期」；Radix TooltipTrigger 合并到该 Badge span。
    const badgeText = screen.getByText(/最近到期/);
    fireEvent.pointerMove(badgeText, { pointerType: "mouse" });

    const tooltip = await screen.findByRole("tooltip", undefined, { timeout: 3000 });
    expect(tooltip.textContent).toContain("按到期时间分批");
    // 打开后 Radix 把 tooltip id 写到触发器的 aria-describedby（trigger+content 接线证据）。
    const trigger = document.querySelector(`[aria-describedby="${tooltip.id}"]`);
    expect(trigger).not.toBeNull();
    expect(trigger?.textContent).toContain("最近到期");

    // 注：jsdom 下该徽章不可聚焦（无 tabIndex），Radix 的 pointer-leave 关闭依赖真实
    // 指针移动 / 定位，无法稳定合成；Tooltip 的失焦关闭已由 WB / Trae 卡的 focus→blur
    // 用例覆盖，此处只验证 Qoder 卡独有的 pointer 悬浮打开与内容接线。
  });
});
