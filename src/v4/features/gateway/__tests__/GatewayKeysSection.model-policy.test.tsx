// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { GatewayKeysSection } from "../GatewayKeysSection";
import type { KeyView } from "../gateway-page-helpers";
import { toast } from "sonner";

const apiMock = vi.hoisted(() => ({
  updateUnifiedApiKeyClient: vi.fn(async () => ({ ok: true })),
  revokeUnifiedApiKey: vi.fn(async () => ({ ok: true })),
  restoreUnifiedApiKey: vi.fn(async () => ({ ok: true })),
  createUnifiedApiKey: vi.fn(async () => ({ ok: true, key: "bs_live_x" })),
  asError: (e: unknown) => (e instanceof Error ? e.message : String(e)),
}));
vi.mock("@/lib/api", () => apiMock);
vi.mock("sonner", () => ({ toast: vi.fn() }));
vi.mock("../../../ui", () => ({ Icon: () => null }));
vi.mock("../../../store", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../../store")>();
  return { ...actual, scopeLabelOf: (s: string) => s };
});

const KEYS: KeyView[] = [{
  id: "k1", name: "laptop", tokenMasked: "bs_live_••••abcd", plaintext: null,
  scopes: ["float"], accounts: ["全部"], budget: "不限", enabled: true,
  created: "2026-12-25", revoked: false, client: "codex", modelPlan: "primary",
  models: ["float/gpt-4o"], modelPatterns: ["float/gpt-4o"],
  aliases: { fast: "float/gpt-4o" },
}];

const store = {} as never;

afterEach(() => { cleanup(); vi.clearAllMocks(); });

describe("GatewayKeysSection · 模型权限编辑", () => {
  it("展开编辑器、修改 modelPatterns 与 aliases 并保存", async () => {
    const loadUnified = vi.fn(async () => undefined);
    render(<GatewayKeysSection store={store} busy={false} keyViews={KEYS} copyText={vi.fn()} guardWrite={() => true} setBusy={vi.fn()} loadUnified={loadUnified} />);
    expect(document.body.textContent).toContain("pattern · float/gpt-4o");
    expect(document.body.textContent).toContain("fast → float/gpt-4o");
    fireEvent.click(screen.getByRole("button", { name: "模型权限" }));
    await waitFor(() => expect(document.querySelector('[data-role="key-model-policy-editor"]')).toBeTruthy());
    fireEvent.change(document.querySelector('[data-role="key-model-patterns"]')!, { target: { value: "float/*\nother/re:^claude-.*" } });
    fireEvent.change(document.querySelector('[data-role="key-model-aliases"]')!, { target: { value: "fast=float/gpt-4o\nslow=other/claude" } });
    fireEvent.click(screen.getByRole("button", { name: "保存模型授权" }));
    await waitFor(() => expect(apiMock.updateUnifiedApiKeyClient).toHaveBeenCalledTimes(1));
    expect(apiMock.updateUnifiedApiKeyClient).toHaveBeenCalledWith(
      "k1", "codex", "primary", ["float/gpt-4o"],
      ["float/*", "other/re:^claude-.*"],
      { fast: "float/gpt-4o", slow: "other/claude" },
      [],
    );
    await waitFor(() => expect(loadUnified).toHaveBeenCalled());
  });

  it("回显并保存窗口预算（hours 定长周期）", async () => {
    const withWindow: KeyView[] = [{
      ...KEYS[0],
      budgetWindows: [{ window: "hours", metric: "tokens", amount: 10000, hours: 5, account: null }],
    }];
    render(<GatewayKeysSection store={store} busy={false} keyViews={withWindow} copyText={vi.fn()} guardWrite={() => true} setBusy={vi.fn()} loadUnified={async () => undefined} />);
    fireEvent.click(screen.getByRole("button", { name: "模型权限" }));
    await waitFor(() => expect(document.querySelector('[data-role="key-budget-window"]')).toBeTruthy());
    expect(document.body.textContent).toContain("窗口预算");
    fireEvent.click(screen.getByRole("button", { name: "保存模型授权" }));
    await waitFor(() => expect(apiMock.updateUnifiedApiKeyClient).toHaveBeenCalledTimes(1));
    expect(apiMock.updateUnifiedApiKeyClient).toHaveBeenCalledWith(
      "k1", "codex", "primary", ["float/gpt-4o"],
      ["float/gpt-4o"],
      { fast: "float/gpt-4o" },
      [{ window: "hours", metric: "tokens", amount: 10000, hours: 5, account: null }],
    );
  });

  it("窗口限额为 0 时前端拦住，不发保存请求", async () => {
    render(<GatewayKeysSection store={store} busy={false} keyViews={KEYS} copyText={vi.fn()} guardWrite={() => true} setBusy={vi.fn()} loadUnified={async () => undefined} />);
    fireEvent.click(screen.getByRole("button", { name: "模型权限" }));
    await waitFor(() => expect(document.querySelector('[data-role="key-model-policy-editor"]')).toBeTruthy());
    fireEvent.click(screen.getByRole("button", { name: "+ 添加窗口" }));
    await waitFor(() => expect(document.querySelectorAll('[data-role="key-budget-window"]').length).toBe(1));
    const row = document.querySelectorAll('[data-role="key-budget-window"]')[0];
    fireEvent.change(row.querySelector('[data-field="amount"]')!, { target: { value: "0" } });
    fireEvent.click(screen.getByRole("button", { name: "保存模型授权" }));
    await waitFor(() => expect(toast).toHaveBeenCalledWith(expect.stringContaining("限额必须大于 0")));
    expect(apiMock.updateUnifiedApiKeyClient).not.toHaveBeenCalled();
  });
});
