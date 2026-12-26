// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import path from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render } from "@testing-library/react";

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

function renderSection() {
  render(<GatewayPoolSection unifiedPool={overview} onChanged={vi.fn()} />);
}

describe("GatewayPoolSection · G1 池内筛选条", () => {
  it("初始渲染搜索框 / 状态下拉 / 计数（显示 7 / 7 个账号），无清除按钮", () => {
    renderSection();
    const input = document.querySelector("[data-role='v4gw-pool-filter-input']") as HTMLInputElement;
    expect(input).toBeTruthy();
    expect(input.placeholder).toContain("搜索账号名称 / UID");
    const select = document.querySelector("[data-role='v4gw-pool-filter-status']") as HTMLSelectElement;
    expect(select).toBeTruthy();
    expect([...select.options].map((o) => o.value)).toEqual([
      "all",
      "available",
      "pinned",
      "excluded",
      "unavailable",
    ]);
    const count = document.querySelector("[data-role='v4gw-pool-filter-count']");
    expect(count?.textContent).toContain("显示 7 / 7 个账号");
    expect(document.querySelector("[data-role='v4gw-pool-filter-clear']")).toBeNull();
  });

  it("搜索按 name/uid 本地过滤（大小写不敏感），计数随结果变化，清除按钮可一键复原", () => {
    renderSection();
    const input = document.querySelector("[data-role='v4gw-pool-filter-input']") as HTMLInputElement;
    fireEvent.change(input, { target: { value: "WB@EXAMPLE" } });
    expect(document.querySelectorAll("tr[data-pool]")).toHaveLength(1);
    expect(document.querySelector("[data-pool='wb-ok']")).toBeTruthy();
    expect(document.querySelector("[data-role='v4gw-pool-filter-count']")?.textContent).toContain(
      "显示 1 / 7 个账号",
    );
    const clear = document.querySelector("[data-role='v4gw-pool-filter-clear']") as HTMLButtonElement;
    expect(clear).toBeTruthy();
    fireEvent.click(clear);
    expect(input.value).toBe("");
    expect(document.querySelectorAll("tr[data-pool]")).toHaveLength(7);
    expect(document.querySelector("[data-role='v4gw-pool-filter-count']")?.textContent).toContain(
      "显示 7 / 7 个账号",
    );
    expect(document.querySelector("[data-role='v4gw-pool-filter-clear']")).toBeNull();
  });

  it("状态下拉选「不可用」→ 仅 disabled/cooling 行（3 行），计数 3 / 7", () => {
    renderSection();
    const select = document.querySelector("[data-role='v4gw-pool-filter-status']") as HTMLSelectElement;
    fireEvent.change(select, { target: { value: "unavailable" } });
    const visible = [...document.querySelectorAll("tr[data-pool]")].map((tr) => tr.getAttribute("data-pool"));
    expect(visible.sort()).toEqual(["qoder-dead", "trae-cold", "wb-off"]);
    expect(document.querySelector("[data-role='v4gw-pool-filter-count']")?.textContent).toContain(
      "显示 3 / 7 个账号",
    );
  });

  it("状态下拉选「已排除」→ 0 行：每个池保留池头并显示池内无匹配空态，池表不整块消失", () => {
    renderSection();
    const select = document.querySelector("[data-role='v4gw-pool-filter-status']") as HTMLSelectElement;
    fireEvent.change(select, { target: { value: "excluded" } });
    expect(document.querySelectorAll("tr[data-pool]")).toHaveLength(0);
    // 四个池头仍在（Agent logo + target）。
    for (const id of ["workbuddy", "trae", "qoder", "doubao"]) {
      expect(document.querySelector(`[data-logo="${id}"]`)).toBeTruthy();
    }
    // 每个池表内各有一条筛选空态行（4 个池 = 4 条），文案一致。
    const empties = document.querySelectorAll("[data-role='v4gw-pool-filter-empty']");
    expect(empties).toHaveLength(4);
    for (const el of empties) {
      expect(el.textContent).toContain("当前筛选下无匹配账号");
    }
    expect(document.querySelectorAll("table.v4gw-pool-table")).toHaveLength(4);
    expect(document.querySelector("[data-role='v4gw-pool-filter-count']")?.textContent).toContain(
      "显示 0 / 7 个账号",
    );
  });

  it("搜索无结果时同样显示池内筛选空态，而非整块消失", () => {
    renderSection();
    const input = document.querySelector("[data-role='v4gw-pool-filter-input']") as HTMLInputElement;
    fireEvent.change(input, { target: { value: "zzz-no-match" } });
    expect(document.querySelectorAll("[data-role='v4gw-pool-filter-empty']")).toHaveLength(4);
    expect(document.querySelectorAll("table.v4gw-pool-table")).toHaveLength(4);
  });

  it("unifiedPool=null 时不渲染筛选条（异常态优先）", () => {
    render(<GatewayPoolSection unifiedPool={null} onChanged={vi.fn()} />);
    expect(document.querySelector("[data-role='v4gw-pool-filter']")).toBeNull();
    expect(document.querySelector("[data-role='v4gw-pool-unavailable']")).toBeTruthy();
  });
});

describe("GatewayPoolSection · G2 滚动提示与 sticky 首列", () => {
  it("每个池表上方渲染滚动提示元素（4 个），文案为左右滑动提示", () => {
    renderSection();
    const hints = document.querySelectorAll("[data-role='v4gw-pool-scroll-hint']");
    expect(hints).toHaveLength(4);
    for (const hint of hints) {
      expect(hint.textContent).toContain("左右滑动查看全部列");
    }
  });

  it("gateway.css 含滚动提示媒体查询与账号列 sticky 规则（不改 colgroup 宽度）", () => {
    const cssPath = path.resolve(process.cwd(), "src/v4/features/gateway/gateway.css");
    const css = readFileSync(cssPath, "utf8");
    expect(css).toContain("v4gw-pool-scroll-hint");
    expect(css).toMatch(/@media[^{]*max-width:\s*760px/);
    expect(css).toContain("position: sticky");
    expect(css).toContain("left: 0");
    expect(css).toContain("v4gw-col-account");
    // v18 列宽定义保持不变。
    expect(css).toContain(".v4gw-pool-table .v4gw-col-status { width: 124px; }");
    expect(css).toContain(".v4gw-pool-table .v4gw-col-credits { width: 96px; }");
    expect(css).toContain(".v4gw-pool-table .v4gw-col-actions { width: 176px; }");
  });
});
