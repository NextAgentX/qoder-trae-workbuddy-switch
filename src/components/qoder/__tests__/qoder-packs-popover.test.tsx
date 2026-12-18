// @vitest-environment jsdom
/**
 * QoderPacksPopover WS-12 内部状态交互测试（issue #111 第二级浮层）。
 *
 * 按 `qoder-packs-popover.tsx` 真实实现覆盖可触发的用户可见状态：
 * - 未请求（packs=undefined）：中性触发器 + 未知原因浮层 + 登录/读取入口；
 * - 请求过但无结果（packs=null）：按未授权处理，触发器切「未登录」；
 * - 加载中（loading）：触发器与浮层均显示读取态；
 * - 有可用包：触发器计数、汇总、来源、剩余/已用、到期时间；
 * - 有包但全部不可用（过期/零额度）：空列表提示；
 * - 不可用原因 no_session / session_expired / session_mismatch：标题 + 登录/读取按钮；
 * - upstream：非登录问题，不渲染登录/读取按钮；
 * - 非桌面宿主（isWebui=true）：仅桌面版，不渲染登录按钮；
 * - 打开即触发 onRequest；再次点击触发器关闭浮层。
 *
 * mock 策略：`vi.mock("@/lib/api")` 保留真实模块其余导出，仅把 `isWebui` 换成可控 mock，
 * 以便在 jsdom（默认 isWebui=true）里显式切到桌面端分支；不 mock 组件本身。
 */
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { QoderPacksPopover } from "@/components/qoder/qoder-packs-popover";
import type { QoderCreditPack, QoderPacksUnavailableReason, QoderWebCreditPacks } from "@/lib/api";

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isWebui: vi.fn(() => false),
  };
});

import { isWebui } from "@/lib/api";

const mockedIsWebui = vi.mocked(isWebui);

function makePack(overrides: Partial<QoderCreditPack> = {}): QoderCreditPack {
  return {
    group: "g-1",
    source: "PLAN",
    limit: 100,
    used: 20,
    remaining: 80,
    usagePercentage: 80,
    isActive: true,
    expiresAtMs: Date.now() + 30 * 24 * 60 * 60 * 1000,
    ...overrides,
  };
}

/** 点击触发器并等待 Radix Popover Portal 内容（role=dialog）出现。 */
async function openPopover(triggerName: string | RegExp = /资源包/) {
  fireEvent.click(screen.getByRole("button", { name: triggerName }));
  return screen.findByRole("dialog");
}

afterEach(() => {
  cleanup();
  mockedIsWebui.mockReturnValue(false);
});

describe("QoderPacksPopover 桌面端状态", () => {
  it("未请求时触发器为中性文案，打开后展示未知状态与登录/读取入口，按钮回调可用", async () => {
    const onRequest = vi.fn();
    const onWebLogin = vi.fn();
    const onReadPacks = vi.fn();
    render(<QoderPacksPopover onRequest={onRequest} onWebLogin={onWebLogin} onReadPacks={onReadPacks} />);

    expect(screen.getByRole("button", { name: "资源包" })).toBeTruthy();

    await openPopover("资源包");
    expect(onRequest).toHaveBeenCalledTimes(1);

    expect(screen.getByText("逐资源包明细")).toBeTruthy();
    expect(screen.getByText("暂未取到逐包明细")).toBeTruthy();
    expect(screen.getByRole("button", { name: /登录 Qoder 网页端/ })).toBeTruthy();
    expect(screen.getByRole("button", { name: /已登录，读取逐包明细/ })).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: /登录 Qoder 网页端/ }));
    expect(onWebLogin).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: /已登录，读取逐包明细/ }));
    expect(onReadPacks).toHaveBeenCalledTimes(1);
  });

  it("packs=null（请求过但无结果）按未授权处理：触发器切「未登录」并给登录入口", async () => {
    render(<QoderPacksPopover packs={null} onWebLogin={vi.fn()} onReadPacks={vi.fn()} />);

    expect(screen.getByRole("button", { name: "资源包 · 未登录" })).toBeTruthy();

    await openPopover("资源包 · 未登录");
    expect(screen.getByText("暂未取到逐包明细")).toBeTruthy();
    expect(screen.getByRole("button", { name: /登录 Qoder 网页端/ })).toBeTruthy();
  });

  it("loading 时触发器与浮层均显示读取态", async () => {
    render(<QoderPacksPopover loading />);

    expect(screen.getByRole("button", { name: "读取中…" })).toBeTruthy();

    await openPopover("读取中…");
    expect(screen.getByText("正在读取…")).toBeTruthy();
  });

  it("有可用包时展示计数、汇总、来源、剩余/已用与到期时间", async () => {
    const packs: QoderWebCreditPacks = { available: true, packs: [makePack()] };
    render(<QoderPacksPopover packs={packs} />);

    expect(screen.getByRole("button", { name: "资源包 1" })).toBeTruthy();

    await openPopover("资源包 1");

    expect(screen.getByText("1 个 · 共剩 80")).toBeTruthy();
    expect(screen.getByText("套餐额度")).toBeTruthy();
    expect(screen.getByText("80 / 100")).toBeTruthy();
    expect(screen.getByText("已用 20")).toBeTruthy();
    expect(screen.getByText(/到期 \d{4}-\d{2}-\d{2} \d{2}:\d{2}/)).toBeTruthy();
  });

  it("有包但全部过期或零额度时显示空列表提示，计数为 0", async () => {
    const packs: QoderWebCreditPacks = {
      available: true,
      packs: [
        makePack({ remaining: 0, used: 100 }),
        makePack({ remaining: 50, expiresAtMs: Date.now() - 60 * 1000 }),
      ],
    };
    render(<QoderPacksPopover packs={packs} />);

    expect(screen.getByRole("button", { name: "资源包 0" })).toBeTruthy();

    await openPopover("资源包 0");
    expect(screen.getByText("没有剩余可用的资源包")).toBeTruthy();
    expect(screen.queryByText("套餐额度")).toBeNull();
  });

  it.each([
    ["no_session", "还没有登录 Qoder 网页端"],
    ["session_expired", "网页登录已失效"],
    ["session_mismatch", "网页登录的不是这个账号"],
  ] as const)(
    "不可用原因 %s 展示对应标题并提供登录/读取入口",
    async (reason: QoderPacksUnavailableReason, title: string) => {
      render(
        <QoderPacksPopover
          packs={{ available: false, reason, packs: [] }}
          onWebLogin={vi.fn()}
          onReadPacks={vi.fn()}
        />,
      );

      await openPopover(/资源包/);
      expect(screen.getByText(title)).toBeTruthy();
      expect(screen.getByRole("button", { name: /登录 Qoder 网页端/ })).toBeTruthy();
      expect(screen.getByRole("button", { name: /已登录，读取逐包明细/ })).toBeTruthy();
    },
  );

  it("upstream 原因属于非登录问题，不渲染登录/读取按钮", async () => {
    render(
      <QoderPacksPopover
        packs={{ available: false, reason: "upstream", packs: [] }}
        onWebLogin={vi.fn()}
        onReadPacks={vi.fn()}
      />,
    );

    await openPopover(/资源包/);
    expect(screen.getByText("上游暂时没返回")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /登录 Qoder 网页端/ })).toBeNull();
    expect(screen.queryByRole("button", { name: /已登录，读取逐包明细/ })).toBeNull();
  });

  it("再次点击触发器关闭浮层", async () => {
    render(<QoderPacksPopover />);

    const trigger = screen.getByRole("button", { name: "资源包" });
    fireEvent.click(trigger);
    expect(await screen.findByRole("dialog")).toBeTruthy();

    fireEvent.click(trigger);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });
});

describe("QoderPacksPopover 形态门控", () => {
  it("非桌面宿主（isWebui=true）显示仅桌面版说明，且不渲染登录按钮", async () => {
    mockedIsWebui.mockReturnValue(true);
    render(<QoderPacksPopover onWebLogin={vi.fn()} onReadPacks={vi.fn()} />);

    expect(screen.getByRole("button", { name: "仅桌面版" })).toBeTruthy();

    await openPopover("仅桌面版");
    expect(screen.getByText("当前形态看不到逐包")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /登录 Qoder 网页端/ })).toBeNull();
    expect(screen.queryByRole("button", { name: /已登录，读取逐包明细/ })).toBeNull();
  });
});
