// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import path from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";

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
  // 偏好 / 指定账号落盘路径（V8 粘性绑定写入侧）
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
      total: 2,
      available: 1,
      cooling: 1,
      disabled: 0,
      accounts: [
        { uid: "trae-ok", name: "trae@example.com", status: "available", credits: 2 },
        { uid: "trae-cold", name: "trae-cold@example.com", status: "cooling", credits: null },
      ],
    },
    {
      target: "qoder-cn",
      namespaces: ["qoder-cn"],
      total: 2,
      available: 1,
      cooling: 0,
      disabled: 1,
      accounts: [
        { uid: "qoder-ok", name: "qoder@example.com", status: "available", credits: null },
        { uid: "qoder-dead", name: "qoder-dead@example.com", status: "disabled", credits: null },
      ],
    },
    {
      target: "doubao",
      namespaces: ["doubao"],
      total: 1,
      available: 1,
      cooling: 0,
      disabled: 0,
      accounts: [{ uid: "db-ok", name: "doubao@example.com", status: "available", credits: null }],
    },
  ],
};

beforeEach(() => vi.clearAllMocks());
afterEach(() => cleanup());

function renderSection(readonly = false) {
  const onChanged = vi.fn(async () => undefined);
  render(<GatewayPoolSection unifiedPool={overview} onChanged={onChanged} readonly={readonly} />);
  return onChanged;
}

describe("GatewayPoolSection · 统一分组与列", () => {
  it("按 Agent 分组渲染（logo + target），统一列：账号 / 状态 / 积分 / 操作", () => {
    renderSection();
    for (const id of ["workbuddy", "trae", "qoder", "doubao"]) {
      expect(document.querySelector(`[data-logo="${id}"]`)).toBeTruthy();
    }
    expect(document.body.textContent ?? "").toContain("wb-cn");
    expect(document.body.textContent ?? "").toContain("trae-cn");
    expect(document.body.textContent ?? "").toContain("qoder-cn");
    const headers = [...document.querySelectorAll("thead th")].map((th) => th.textContent?.trim());
    // 每个池一张表，列头逐表一致。
    for (let i = 0; i < 4; i += 1) {
      expect(headers.slice(i * 4, i * 4 + 4)).toEqual(["账号", "状态", "积分 / 额度", "操作"]);
    }
  });

  it("外部平台（豆包）行不渲染操作按钮", () => {
    renderSection();
    const dbRow = document.querySelector('[data-pool="db-ok"]');
    expect(dbRow?.querySelectorAll("button")).toHaveLength(0);
  });

  it("每个池表使用固定布局与逐字一致的 colgroup（4 列 + 固定列类）", () => {
    renderSection();
    const tables = [...document.querySelectorAll("table.v4gw-pool-table")];
    expect(tables).toHaveLength(4);
    const expectedCols = [
      "v4gw-col-account",
      "v4gw-col-status",
      "v4gw-col-credits",
      "v4gw-col-actions",
    ];
    for (const table of tables) {
      const colgroup = table.querySelector("colgroup");
      expect(colgroup).toBeTruthy();
      const colClasses = [...colgroup!.querySelectorAll("col")].map((col) => col.className);
      expect(colClasses).toEqual(expectedCols);
      // 表头 4 列，列类与 colgroup 一一对应（跨池列边界一致）。
      const headClasses = [...table.querySelectorAll("thead th")].map((th) => th.className);
      expect(headClasses).toHaveLength(4);
      for (const col of expectedCols) {
        expect(headClasses.some((cls) => cls.split(/\s+/).includes(col))).toBe(true);
      }
    }
  });

  it("状态 chip / 积分数值 / 操作按钮分别落在正确的 td，操作组为 nowrap 结构", () => {
    renderSection();
    const row = document.querySelector('[data-pool="wb-ok"]') as HTMLTableRowElement;
    const cells = row.querySelectorAll("td");
    expect(cells).toHaveLength(4);
    expect(cells[0].classList.contains("v4gw-col-account")).toBe(true);
    expect(cells[1].classList.contains("v4gw-col-status")).toBe(true);
    expect(cells[1].querySelector(".chip")?.textContent).toContain("可用");
    expect(cells[2].classList.contains("v4gw-col-credits")).toBe(true);
    expect(cells[2].textContent).toContain("10");
    expect(cells[3].classList.contains("v4gw-col-actions")).toBe(true);
    const actionButtons = cells[3].querySelectorAll("button[data-act^='pool-']");
    expect(actionButtons).toHaveLength(3);
    const group = cells[3].querySelector(".v4gw-pool-actions");
    expect(group).toBeTruthy();
    expect(group?.querySelectorAll("button")).toHaveLength(3);
  });
});

describe("GatewayPoolSection · 逐账号操作与持久化分派", () => {
  it("WB 可用账号点「排除」→ 走 WB 排除命令，成功后回调刷新", async () => {
    const onChanged = renderSection();
    const excludeBtn = document.querySelector('[data-pool="wb-ok"] [data-act="pool-exclude"]');
    expect(excludeBtn).toBeTruthy();
    fireEvent.click(excludeBtn as HTMLButtonElement);
    await waitFor(() =>
      expect(apiMocks.setGatewayPoolExclusion).toHaveBeenCalledWith("cn", "wb-ok", true, ""),
    );
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
  });

  it("WB 已禁用账号点「启用」→ 走禁用/启用命令并持久化", async () => {
    renderSection();
    const enableBtn = document.querySelector('[data-pool="wb-off"] [data-act="pool-enable"]');
    expect(enableBtn).toBeTruthy();
    fireEvent.click(enableBtn as HTMLButtonElement);
    await waitFor(() =>
      expect(apiMocks.setGatewayAccountDisabled).toHaveBeenCalledWith("wb-off", false),
    );
  });

  it("Trae 冷却账号点「恢复」→ 走 Trae 清冷却命令", async () => {
    renderSection();
    const reviveBtn = document.querySelector('[data-pool="trae-cold"] [data-act="pool-revive"]');
    expect(reviveBtn).toBeTruthy();
    fireEvent.click(reviveBtn as HTMLButtonElement);
    await waitFor(() => expect(apiMocks.traeClearCooldown).toHaveBeenCalledWith("trae-cold", undefined));
  });

  it("Qoder 可用账号点「排除」→ 走 Qoder 作用域排除命令", async () => {
    renderSection();
    const excludeBtn = document.querySelector('[data-pool="qoder-ok"] [data-act="pool-exclude"]');
    fireEvent.click(excludeBtn as HTMLButtonElement);
    await waitFor(() =>
      expect(apiMocks.setQoderGatewayPoolExclusion).toHaveBeenCalledWith("qoder-cn", "qoder-ok", true, ""),
    );
  });

  it("Qoder 失效账号点「刷新」→ 走 Qoder 刷新令牌命令（旧独立网关池的恢复出口）", async () => {
    renderSection();
    const reviveBtn = document.querySelector('[data-pool="qoder-dead"] [data-act="pool-revive"]');
    expect(reviveBtn).toBeTruthy();
    expect(reviveBtn?.textContent?.trim()).toBe("刷新");
    fireEvent.click(reviveBtn as HTMLButtonElement);
    await waitFor(() =>
      expect(apiMocks.qoderRefreshAccount).toHaveBeenCalledWith("qoder-cn", "qoder-dead"),
    );
  });

  it("WB 可用账号点「指定」→ 写 pinned 策略落盘", async () => {
    renderSection();
    const pinBtn = document.querySelector('[data-pool="wb-ok"] [data-act="pool-pin"]');
    expect(pinBtn).toBeTruthy();
    fireEvent.click(pinBtn as HTMLButtonElement);
    await waitFor(() =>
      expect(apiMocks.saveAccountStrategy).toHaveBeenCalledWith("cn", {
        kind: "pinned",
        account_id: "wb-ok",
      }),
    );
  });

  it("WB 已被指定账号点「取消指定」→ 回落到默认顺序策略", async () => {
    apiMocks.getAccountStrategy.mockResolvedValue({
      cn: { strategy: { kind: "pinned", account_id: "wb-ok" }, selected: null },
    });
    renderSection();
    await waitFor(() => {
      const unpinBtn = document.querySelector('[data-pool="wb-ok"] [data-act="pool-unpin"]');
      expect(unpinBtn).toBeTruthy();
    });
    fireEvent.click(document.querySelector('[data-pool="wb-ok"] [data-act="pool-unpin"]') as HTMLButtonElement);
    await waitFor(() =>
      expect(apiMocks.saveAccountStrategy).toHaveBeenCalledWith("cn", { kind: "sequential" }),
    );
  });

  it("Trae 可用账号点「指定」→ 写 Trae 网关配置 preferred_uid（整份往返保留其余字段）", async () => {
    renderSection();
    const pinBtn = document.querySelector('[data-pool="trae-ok"] [data-act="pool-pin"]');
    expect(pinBtn).toBeTruthy();
    fireEvent.click(pinBtn as HTMLButtonElement);
    await waitFor(() => expect(apiMocks.saveTraeGatewayConfig).toHaveBeenCalled());
    const traeCalls = apiMocks.saveTraeGatewayConfig.mock.calls as unknown[][];
    const raw = traeCalls[0][0] as { preferred_uid: string };
    expect(raw.preferred_uid).toBe("trae-ok");
  });

  it("Qoder 可用账号点「指定」→ 写 Qoder 网关配置 preferred_uid", async () => {
    renderSection();
    const pinBtn = document.querySelector('[data-pool="qoder-ok"] [data-act="pool-pin"]');
    expect(pinBtn).toBeTruthy();
    fireEvent.click(pinBtn as HTMLButtonElement);
    await waitFor(() => expect(apiMocks.saveQoderGatewayConfig).toHaveBeenCalled());
    const qoderCalls = apiMocks.saveQoderGatewayConfig.mock.calls as unknown[][];
    const raw = qoderCalls[0][0] as { preferred_uid: string };
    expect(raw.preferred_uid).toBe("qoder-ok");
  });

  it("只读模式隐藏全部操作按钮", () => {
    renderSection(true);
    expect(document.querySelectorAll("button[data-act^='pool-']")).toHaveLength(0);
  });
});

describe("GatewayPoolSection · 空态 / 异常态 / 响应式结构", () => {
  it("unifiedPool=null（未加载或加载失败）渲染统一异常态、不渲染池表，重试触发 onChanged", () => {
    const onChanged = vi.fn(async () => undefined);
    render(<GatewayPoolSection unifiedPool={null} onChanged={onChanged} />);
    expect(document.querySelector("[data-role='v4gw-pool-unavailable']")).toBeTruthy();
    expect(document.querySelectorAll("table.v4gw-pool-table")).toHaveLength(0);
    expect(document.querySelector("[data-role='v4gw-pool-count-chip']")?.textContent).toContain("未加载");
    const retry = document.querySelector("[data-role='v4gw-pool-retry']") as HTMLButtonElement;
    expect(retry).toBeTruthy();
    fireEvent.click(retry);
    expect(onChanged).toHaveBeenCalledTimes(1);
  });

  it("unifiedPool 已加载但 pools 为空 → 保留「没有启用的账号池」空态", () => {
    render(<GatewayPoolSection unifiedPool={{ pools: [] }} onChanged={vi.fn()} />);
    expect(document.querySelector("[data-role='v4gw-pool-empty']")).toBeTruthy();
    expect(document.querySelectorAll("table.v4gw-pool-table")).toHaveLength(0);
  });

  it("池存在但 rows 为空 → 表内 colSpan=4 占位行，colgroup 仍为 4 列", () => {
    render(
      <GatewayPoolSection
        unifiedPool={{
          pools: [
            { target: "wb-cn", namespaces: ["wb-cn"], total: 0, available: 0, cooling: 0, disabled: 0, accounts: [] },
          ],
        }}
        onChanged={vi.fn()}
      />,
    );
    const table = document.querySelector("table.v4gw-pool-table");
    expect(table).toBeTruthy();
    expect(table?.querySelectorAll("colgroup col")).toHaveLength(4);
    const emptyRow = document.querySelector("[data-role='v4gw-pool-empty-row']");
    expect(emptyRow).toBeTruthy();
    expect(emptyRow?.querySelector("td[colspan='4']")).toBeTruthy();
  });

  it("只读模式下操作列渲染说明文案而非按钮", () => {
    renderSection(true);
    const cell = document.querySelector('[data-pool="wb-ok"] td.v4gw-col-actions');
    expect(cell?.querySelectorAll("button")).toHaveLength(0);
    expect(cell?.textContent).toContain("—");
  });

  it("gateway.css 含跨池固定列模板、nowrap、最小宽度与 @media 响应式规则", () => {
    const cssPath = path.resolve(process.cwd(), "src/v4/features/gateway/gateway.css");
    const css = readFileSync(cssPath, "utf8");
    expect(css).toContain("table-layout: fixed");
    expect(css).toContain("min-width: 620px");
    expect(css).toContain(".v4gw-pool-actions");
    expect(css).toContain("flex-wrap: nowrap");
    expect(css).toContain("white-space: nowrap");
    expect(css).toMatch(/@media[^{]*max-width:\s*760px/);
    for (const col of ["v4gw-col-account", "v4gw-col-status", "v4gw-col-credits", "v4gw-col-actions"]) {
      expect(css).toContain(col);
    }
  });
});
