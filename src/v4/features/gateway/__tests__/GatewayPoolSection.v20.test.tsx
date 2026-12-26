// @vitest-environment jsdom
// v20 W2：GatewayPoolSection 三态（loading / error / 只读·无权限）+ 禁用确认抽屉流程。
// 覆盖：骨架 aria-busy、错误卡 role=alert + 重试、readonly/forbidden 隐藏写操作、
// 点击禁用开抽屉（取消不调 API / 确认才调用）、确认中禁用与文案、成功后刷新。
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { toast } from "sonner";

import { GatewayPoolSection } from "../GatewayPoolSection";

const apiMocks = vi.hoisted(() => ({
  asError: (e: unknown) => (e instanceof Error ? e.message : String(e)),
  setGatewayPoolExclusion: vi.fn(async () => ({ scope: "wb:cn", items: [] })),
  setTraeGatewayPoolExclusion: vi.fn(async () => ({ scope: "trae:trae_cn", items: [] })),
  setQoderGatewayPoolExclusion: vi.fn(async () => ({ scope: "qoder:cn", items: [] })),
  setGatewayAccountDisabled: vi.fn(async () => ({ ok: true, disabled: true, changed: true })),
  reviveGatewayAccount: vi.fn(async () => ({ ok: true, revived: true })),
  traeClearCooldown: vi.fn(async () => ({ scope: "single" })),
  qoderRefreshAccount: vi.fn(async () => ({ ok: true, refreshed: true })),
  getAccountStrategy: vi.fn(async () => ({})),
  getTraeGatewayConfig: vi.fn(async () => ({})),
  getQoderGatewayConfig: vi.fn(async () => ({})),
  saveAccountStrategy: vi.fn(async () => ({ ok: true })),
  saveTraeGatewayConfig: vi.fn(async () => ({ ok: true })),
  saveQoderGatewayConfig: vi.fn(async () => ({ ok: true })),
}));

vi.mock("@/lib/api", () => ({ ...apiMocks }));
vi.mock("sonner", () => ({
  toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn() }),
}));

const overview = {
  pools: [
    {
      target: "wb-cn",
      namespaces: ["wb-cn"],
      total: 2,
      available: 1,
      cooling: 0,
      disabled: 1,
      accounts: [
        { uid: "wb-ok", name: "wb@example.com", status: "available", credits: 10 },
        { uid: "wb-off", name: "wb-off@example.com", status: "disabled", credits: null },
      ],
    },
    {
      target: "trae-cn",
      namespaces: ["trae-cn"],
      total: 1,
      available: 1,
      cooling: 0,
      disabled: 0,
      accounts: [{ uid: "trae-ok", name: "trae@example.com", status: "available", credits: 2 }],
    },
  ],
};

beforeEach(() => vi.clearAllMocks());
afterEach(() => cleanup());

function renderSection(props: Partial<Parameters<typeof GatewayPoolSection>[0]> = {}) {
  const onChanged = vi.fn(async () => undefined);
  const utils = render(
    <GatewayPoolSection unifiedPool={overview} onChanged={onChanged} {...props} />,
  );
  return { ...utils, onChanged };
}

describe("GatewayPoolSection · v20 加载 / 错误 / 只读三态", () => {
  it("loading 时 section aria-busy=true，渲染稳定骨架行且不渲染池表", () => {
    renderSection({ loading: true });
    const skeleton = document.querySelector("[data-role='v4gw-pool-loading']");
    expect(skeleton).toBeTruthy();
    expect(skeleton?.getAttribute("aria-busy")).toBe("true");
    expect(skeleton?.querySelectorAll(".v20-skeleton")).toHaveLength(16);
    const section = skeleton?.closest("section");
    expect(section?.getAttribute("aria-busy")).toBe("true");
    expect(document.querySelectorAll("table.v4gw-pool-table")).toHaveLength(0);
    expect(document.querySelector("[data-role='v4gw-pool-filter']")).toBeNull();
  });

  it("error 且无旧数据时渲染 role=alert 整块错误卡，重试按钮调用传入的 onRetry", () => {
    const onRetry = vi.fn();
    // B11：有旧 pools 时改为顶部错误条 + 保留表格；整块错误卡仅在无旧数据（pools 为空）时出现。
    renderSection({ error: "网关连接失败", onRetry, unifiedPool: { pools: [] } });
    const alert = document.querySelector("[data-role='v4gw-pool-error']");
    expect(alert).toBeTruthy();
    expect(alert?.getAttribute("role")).toBe("alert");
    expect(alert?.textContent).toContain("网关连接失败");
    const retry = document.querySelector("[data-role='v4gw-pool-error-retry']") as HTMLButtonElement;
    expect(retry).toBeTruthy();
    fireEvent.click(retry);
    expect(onRetry).toHaveBeenCalledTimes(1);
  });

  it("error 且无旧数据、未传 onRetry 时重试回退到 onChanged（组件已有加载回调）", () => {
    const { onChanged } = renderSection({ error: "boom", unifiedPool: { pools: [] } });
    const retry = document.querySelector("[data-role='v4gw-pool-error-retry']") as HTMLButtonElement;
    fireEvent.click(retry);
    expect(onChanged).toHaveBeenCalledTimes(1);
  });

  it("error 命中 forbidden/403 且无旧数据时按无权限整块错误卡渲染：明确提示且不展示重试与行内写操作", () => {
    renderSection({ error: "403 Forbidden: 无权限访问账号池", unifiedPool: { pools: [] } });
    const alert = document.querySelector("[data-role='v4gw-pool-error']");
    expect(alert?.getAttribute("role")).toBe("alert");
    expect(alert?.textContent).toContain("无访问权限");
    expect(document.querySelector("[data-role='v4gw-pool-error-retry']")).toBeNull();
    expect(document.querySelectorAll("button[data-act^='pool-']")).toHaveLength(0);
    expect(document.querySelector("[data-role='v4gw-pool-readonly']")).toBeTruthy();
  });

  it("显式 forbidden 属性同样进入只读态：提示 + 零写操作按钮", () => {
    renderSection({ forbidden: true });
    expect(document.querySelector("[data-role='v4gw-pool-readonly']")).toBeTruthy();
    expect(document.querySelectorAll("button[data-act^='pool-']")).toHaveLength(0);
  });

  it("readonly 时展示只读提示条且隐藏全部池操作按钮（保留行内说明文案）", () => {
    renderSection({ readonly: true });
    const banner = document.querySelector("[data-role='v4gw-pool-readonly']");
    expect(banner).toBeTruthy();
    expect(banner?.textContent).toContain("只读模式");
    expect(document.querySelectorAll("button[data-act^='pool-']")).toHaveLength(0);
    const cell = document.querySelector('[data-pool="wb-ok"] td.v4gw-col-actions');
    expect(cell?.textContent).toContain("—");
  });

  it("B11 有旧数据 + 刷新失败：保留旧表与筛选条，渲染紧凑 role=alert 错误条，banner 重试调用 onRetry", () => {
    const onRetry = vi.fn();
    renderSection({ error: "网关连接失败", onRetry });
    // 旧表与筛选条继续渲染，整块错误卡不再替换旧表。
    expect(document.querySelector("table.v4gw-pool-table")).toBeTruthy();
    expect(document.querySelector("[data-role='v4gw-pool-filter']")).toBeTruthy();
    expect(document.querySelector("[data-role='v4gw-pool-error']")).toBeNull();
    const banner = document.querySelector("[data-role='v4gw-pool-error-banner']") as HTMLElement;
    expect(banner).toBeTruthy();
    expect(banner.getAttribute("role")).toBe("alert");
    expect(banner.textContent).toContain("网关连接失败");
    const retry = banner.querySelector("[data-role='v4gw-pool-error-retry']") as HTMLButtonElement;
    expect(retry).toBeTruthy();
    fireEvent.click(retry);
    expect(onRetry).toHaveBeenCalledTimes(1);
  });

  it("B11 有旧数据 + 403/forbidden：保留只读旧表，错误条为无权限文案且无重试，行内无写按钮", () => {
    renderSection({ error: "403 Forbidden: 无权限访问账号池" });
    expect(document.querySelector("table.v4gw-pool-table")).toBeTruthy();
    expect(document.querySelector("[data-role='v4gw-pool-error']")).toBeNull();
    const banner = document.querySelector("[data-role='v4gw-pool-error-banner']") as HTMLElement;
    expect(banner).toBeTruthy();
    expect(banner.getAttribute("role")).toBe("alert");
    expect(banner.textContent).toMatch(/无权限|只读/);
    expect(banner.querySelector("[data-role='v4gw-pool-error-retry']")).toBeNull();
    expect(document.querySelectorAll("button[data-act^='pool-']")).toHaveLength(0);
    expect(document.querySelector("[data-role='v4gw-pool-readonly']")).toBeTruthy();
  });

  it("B11 loading 与 error 同时为真时 loading 优先：骨架展示，不显示错误条/整块错误卡/旧表", () => {
    renderSection({ loading: true, error: "网关连接失败" });
    expect(document.querySelector("[data-role='v4gw-pool-loading']")).toBeTruthy();
    expect(document.querySelector("[data-role='v4gw-pool-error-banner']")).toBeNull();
    expect(document.querySelector("[data-role='v4gw-pool-error']")).toBeNull();
    expect(document.querySelector("table.v4gw-pool-table")).toBeNull();
  });
});

describe("GatewayPoolSection · v20 禁用账号确认抽屉", () => {
  it("点击「禁用」打开 V4Drawer 确认抽屉：标题 / 账号名 / 所属池 / 影响说明 / 取消 / 确认禁用", async () => {
    renderSection();
    const disableBtn = document.querySelector(
      '[data-pool="wb-ok"] [data-act="pool-disable"]',
    ) as HTMLButtonElement;
    expect(disableBtn).toBeTruthy();
    fireEvent.click(disableBtn);

    const drawer = await waitFor(() => {
      const el = document.querySelector("[data-role='v4gw-disable-confirm']");
      expect(el).toBeTruthy();
      return el;
    });
    expect(drawer?.textContent).toContain("确认禁用账号");
    expect(drawer?.textContent).toContain("wb@example.com");
    expect(drawer?.textContent).toContain("wb-ok");
    expect(drawer?.textContent).toContain("WorkBuddy");
    expect(drawer?.textContent).toContain("影响说明");
    const cancel = drawer?.querySelector("[data-role='v4gw-disable-cancel-btn']");
    const confirm = drawer?.querySelector("[data-role='v4gw-disable-confirm-btn']");
    expect(cancel).toBeTruthy();
    expect(confirm).toBeTruthy();
    expect(confirm?.classList.contains("danger")).toBe(true);
    expect(confirm?.textContent).toContain("确认禁用");
  });

  it("点「取消」关闭抽屉且不调用禁用 API", async () => {
    renderSection();
    fireEvent.click(
      document.querySelector('[data-pool="wb-ok"] [data-act="pool-disable"]') as HTMLButtonElement,
    );
    await waitFor(() => expect(document.querySelector("[data-role='v4gw-disable-confirm']")).toBeTruthy());

    fireEvent.click(
      document.querySelector("[data-role='v4gw-disable-cancel-btn']") as HTMLButtonElement,
    );
    await waitFor(() =>
      expect(document.querySelector("[data-role='v4gw-disable-confirm']")).toBeNull(),
    );
    expect(apiMocks.setGatewayAccountDisabled).not.toHaveBeenCalled();
  });

  it("点「确认禁用」才调用禁用命令，成功后 toast + onChanged 刷新并关闭抽屉", async () => {
    const { onChanged } = renderSection();
    fireEvent.click(
      document.querySelector('[data-pool="wb-ok"] [data-act="pool-disable"]') as HTMLButtonElement,
    );
    await waitFor(() => expect(document.querySelector("[data-role='v4gw-disable-confirm']")).toBeTruthy());

    fireEvent.click(
      document.querySelector("[data-role='v4gw-disable-confirm-btn']") as HTMLButtonElement,
    );
    await waitFor(() =>
      expect(apiMocks.setGatewayAccountDisabled).toHaveBeenCalledWith(
        "wb-ok",
        true,
        "统一账号池手动禁用",
      ),
    );
    await waitFor(() => expect(onChanged).toHaveBeenCalledTimes(1));
    await waitFor(() =>
      expect(document.querySelector("[data-role='v4gw-disable-confirm']")).toBeNull(),
    );
    expect(toast.success).toHaveBeenCalledWith("已禁用该账号");
  });

  it("确认中按钮禁用并显示「禁用中…」，请求结束后恢复并关闭", async () => {
    let resolveDisable!: (value: { ok: boolean; disabled: boolean; changed: boolean }) => void;
    apiMocks.setGatewayAccountDisabled.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveDisable = resolve;
        }),
    );
    renderSection();
    fireEvent.click(
      document.querySelector('[data-pool="wb-ok"] [data-act="pool-disable"]') as HTMLButtonElement,
    );
    await waitFor(() => expect(document.querySelector("[data-role='v4gw-disable-confirm']")).toBeTruthy());

    const confirmBtn = document.querySelector(
      "[data-role='v4gw-disable-confirm-btn']",
    ) as HTMLButtonElement;
    fireEvent.click(confirmBtn);
    await waitFor(() => expect(confirmBtn.disabled).toBe(true));
    expect(confirmBtn.textContent).toContain("禁用中");
    expect(confirmBtn.getAttribute("aria-busy")).toBe("true");
    // 取消按钮在确认中也禁用，避免并发关闭。
    expect(
      (document.querySelector("[data-role='v4gw-disable-cancel-btn']") as HTMLButtonElement)
        .disabled,
    ).toBe(true);
    // B5：头部 X 在途时同步禁用并带 busy 语义；aside 整体 aria-busy。
    const closeBtn = document.querySelector(
      "[data-role='v4gw-disable-confirm'] button[aria-label='关闭抽屉']",
    ) as HTMLButtonElement;
    expect(closeBtn).toBeTruthy();
    expect(closeBtn.disabled).toBe(true);
    expect(closeBtn.getAttribute("aria-disabled")).toBe("true");
    expect(closeBtn.getAttribute("aria-busy")).toBe("true");
    const drawerDialog = document.querySelector(
      "[data-role='v4gw-disable-confirm-dialog']",
    ) as HTMLElement;
    expect(drawerDialog.getAttribute("aria-busy")).toBe("true");

    resolveDisable({ ok: true, disabled: true, changed: true });
    await waitFor(() =>
      expect(document.querySelector("[data-role='v4gw-disable-confirm']")).toBeNull(),
    );
  });

  it("确认失败（pending reject）后抽屉保留，头部 X 恢复可关闭且 busy 语义清除", async () => {
    let rejectDisable!: (reason: Error) => void;
    apiMocks.setGatewayAccountDisabled.mockImplementationOnce(
      () =>
        new Promise((_resolve, reject) => {
          rejectDisable = reject;
        }),
    );
    renderSection();
    fireEvent.click(
      document.querySelector('[data-pool="wb-ok"] [data-act="pool-disable"]') as HTMLButtonElement,
    );
    await waitFor(() => expect(document.querySelector("[data-role='v4gw-disable-confirm']")).toBeTruthy());

    const confirmBtn = document.querySelector(
      "[data-role='v4gw-disable-confirm-btn']",
    ) as HTMLButtonElement;
    fireEvent.click(confirmBtn);
    await waitFor(() => expect(confirmBtn.disabled).toBe(true));

    const closeBtn = document.querySelector(
      "[data-role='v4gw-disable-confirm'] button[aria-label='关闭抽屉']",
    ) as HTMLButtonElement;
    expect(closeBtn.disabled).toBe(true);

    rejectDisable(new Error("写操作被拒绝"));
    // 失败后抽屉不关闭（confirmDisable catch 后仅复位 confirming），X 恢复可用、busy 语义清除。
    await waitFor(() => expect(confirmBtn.disabled).toBe(false));
    expect(document.querySelector("[data-role='v4gw-disable-confirm']")).toBeTruthy();
    expect(closeBtn.disabled).toBe(false);
    expect(closeBtn.getAttribute("aria-disabled")).toBeNull();
    expect(closeBtn.getAttribute("aria-busy")).toBeNull();
    const drawerDialog = document.querySelector(
      "[data-role='v4gw-disable-confirm-dialog']",
    ) as HTMLElement;
    expect(drawerDialog.getAttribute("aria-busy")).toBeNull();
  });
});
