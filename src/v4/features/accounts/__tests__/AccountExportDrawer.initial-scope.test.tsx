// @vitest-environment jsdom
// B5 补测 A2-14：AccountExportDrawer 在账号异步到达后，若当前 scope 无账号，
// 自动切到首个有账号的 scope（而不是停在空的 wb-cn）。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";

import type { V4Account } from "../../../useAccountsData";
import { AccountExportDrawer } from "../AccountExportDrawer";

vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: vi.fn(), message: vi.fn(), warning: vi.fn() },
}));

// 不使用 vi.importActual("@/lib/api")：B4 在途的 screenshot-demo.ts 注释存在语法错误；
// 本抽屉挂载期不调用导出 API，仅提供 isDemoMode/isWebui/asError 与导出写命令 mock。
const apiMocks = vi.hoisted(() => ({
  isDemoMode: vi.fn(() => false),
  isWebui: vi.fn(() => true),
  asError: vi.fn((e: unknown) => (e instanceof Error ? e.message : String(e))),
  exportAccounts: vi.fn(async () => ({ ok: true, accounts: [] })),
  exportAccountsToPath: vi.fn(async () => ({ ok: true, path: "" })),
}));

vi.mock("@/lib/api", () => ({ ...apiMocks }));

function makeAccount(overrides: Partial<V4Account> & Pick<V4Account, "ref" | "scope" | "platform" | "name">): V4Account {
  return {
    rawId: overrides.ref.split(":")[1] ?? overrides.ref,
    state: "正常",
    tone: "ok",
    external: false,
    current: false,
    ...overrides,
  } as unknown as V4Account;
}

const traeAccount = makeAccount({ ref: "trae-cn:u1", scope: "trae-cn", platform: "trae", name: "Trae 账号" });
const qoderAccount = makeAccount({ ref: "qoder-cn:u2", scope: "qoder-cn", platform: "qoder", name: "Qoder 账号" });

beforeEach(() => {
  vi.clearAllMocks();
});

afterEach(() => cleanup());

describe("AccountExportDrawer · A2-14 初始作用域自动校正", () => {
  it("账号异步到达且只有 trae/qoder 时，从空 wb-cn 自动切到首个有账号的 trae-cn", async () => {
    const { rerender } = render(<AccountExportDrawer onClose={vi.fn()} accounts={[]} />);

    const scopeSelect = screen.getByLabelText("导出 Agent 范围") as HTMLSelectElement;
    // 账号未到达时回退到首个网关作用域 wb-cn（空态）。
    expect(scopeSelect.value).toBe("wb-cn");

    rerender(<AccountExportDrawer onClose={vi.fn()} accounts={[traeAccount, qoderAccount]} />);

    await waitFor(() => expect(scopeSelect.value).toBe("trae-cn"));
    // 切到 trae-cn 后列出该作用域账号并默认全选。
    expect(screen.getByLabelText("选择导出 Trae 账号")).toBeTruthy();
    expect(screen.getByText(/将导出 1 \/ 1 个账号/)).toBeTruthy();
  });

  it("首帧即只有 qoder 账号时，初始 scope 直接是 qoder-cn（不停在 wb-cn）", () => {
    render(<AccountExportDrawer onClose={vi.fn()} accounts={[qoderAccount]} />);

    const scopeSelect = screen.getByLabelText("导出 Agent 范围") as HTMLSelectElement;
    expect(scopeSelect.value).toBe("qoder-cn");
    expect(screen.getByLabelText("选择导出 Qoder 账号")).toBeTruthy();
  });
});
