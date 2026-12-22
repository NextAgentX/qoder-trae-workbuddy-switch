// @vitest-environment jsdom
// P5 任务 D：账号页 4 个抽屉（导入 / 导出 / 回收站 / 删除）渲染级测试。
// 统一 mock @/lib/api（保留真实 asError / isDemoMode 等纯函数语义，覆盖写命令为 vi.fn），
// 断言：关键元素渲染、主操作调用对应 API、失败可见错误、成功后回调刷新 / 关闭。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { toast } from "sonner";

import type { V4Account } from "../../../useAccountsData";
import { AccountImportDrawer } from "../AccountImportDrawer";
import { AccountExportDrawer } from "../AccountExportDrawer";
import { AccountRecycleDrawer } from "../AccountRecycleDrawer";
import { AccountDeleteDrawer } from "../AccountDeleteDrawer";

vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: vi.fn(), message: vi.fn(), warning: vi.fn() },
}));

const apiMocks = vi.hoisted(() => ({
  isDemoMode: vi.fn(() => false),
  isWebui: vi.fn(() => true),
  asError: vi.fn((e: unknown) => (e instanceof Error ? e.message : String(e))),
  deleteAccount: vi.fn(async () => ({ ok: true })),
  traeDeleteAccount: vi.fn(async () => ({ ok: true })),
  qoderDeleteAccount: vi.fn(async () => ({ ok: true })),
  accountTrashList: vi.fn(async (_scope: string) => ({
    scope: "wb-cn",
    entries: [] as Array<{ key: string; name: string; deletedAt: number; expiresAt: number; originScope: string }>,
  })),
  accountRestore: vi.fn(async () => ({ ok: true })),
  accountPurge: vi.fn(async () => ({ ok: true })),
  accountTrashClear: vi.fn(async (_scope: string) => ({ ok: true, removed: 0 })),
  previewImportAccounts: vi.fn(async () => ({
    accounts: [] as Array<{ index: number; nickname?: string; email?: string; hasToken?: boolean }>,
    total: 0,
  })),
  importAccounts: vi.fn(async () => ({ ok: true, imported: 0, skipped: 0, overwritten: 0 })),
  exportAccounts: vi.fn(async () => ({
    ok: true,
    accounts: [] as Array<{ id: string; access_token?: string }>,
  })),
  exportAccountsToPath: vi.fn(async () => ({ ok: true, path: "" })),
}));

vi.mock("@/lib/api", async () => {
  const actual = await vi.importActual<typeof import("@/lib/api")>("@/lib/api");
  return { ...actual, ...apiMocks };
});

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

const wbAccount = makeAccount({ ref: "wb-cn:id1", scope: "wb-cn", platform: "workbuddy", name: "待删账号" });
const traeAccount = makeAccount({ ref: "trae-cn:u1", scope: "trae-cn", platform: "trae", name: "Trae 账号" });
const exportAccount = makeAccount({ ref: "wb-cn:id1", scope: "wb-cn", platform: "workbuddy", name: "导出账号" });

beforeEach(() => {
  vi.clearAllMocks();
  apiMocks.isDemoMode.mockReturnValue(false);
  apiMocks.isWebui.mockReturnValue(true);
  apiMocks.deleteAccount.mockResolvedValue({ ok: true });
  apiMocks.accountTrashList.mockImplementation(async (scope: string) =>
    scope === "wb-cn"
      ? {
          scope,
          entries: [
            {
              key: "k1",
              name: "已删账号",
              deletedAt: Date.now() - 1000,
              expiresAt: Date.now() + 86_400_000,
              originScope: "wb-cn",
            },
          ],
        }
      : { scope, entries: [] },
  );
  apiMocks.accountRestore.mockResolvedValue({ ok: true });
  apiMocks.accountPurge.mockResolvedValue({ ok: true });
  apiMocks.accountTrashClear.mockResolvedValue({ ok: true, removed: 1 });
  apiMocks.previewImportAccounts.mockResolvedValue({
    accounts: [{ index: 0, nickname: "导入账号 A", email: "a@example.com", hasToken: true }],
    total: 1,
  });
  apiMocks.importAccounts.mockResolvedValue({ ok: true, imported: 1, skipped: 0, overwritten: 0 });
  apiMocks.exportAccounts.mockResolvedValue({ ok: true, accounts: [{ id: "id1", access_token: "tok" }] });
  apiMocks.exportAccountsToPath.mockResolvedValue({ ok: true, path: "C:/x.json" });
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("AccountImportDrawer 导入抽屉", () => {
  it("渲染关键元素；校验预览 → 勾选 → 导入调用对应 API，成功后显示结果并触发 onChanged", async () => {
    const onChanged = vi.fn();
    render(<AccountImportDrawer onClose={vi.fn()} onChanged={onChanged} />);

    expect(screen.getByRole("dialog", { name: "导入账号" })).toBeTruthy();
    expect(screen.getByLabelText(/粘贴导出的 JSON/)).toBeTruthy();
    expect(screen.getByRole("button", { name: "校验并预览" })).toBeTruthy();

    const textarea = screen.getByLabelText(/粘贴导出的 JSON/) as HTMLTextAreaElement;
    fireEvent.change(textarea, { target: { value: '{"accounts":[]}' } });
    fireEvent.click(screen.getByRole("button", { name: "校验并预览" }));

    await waitFor(() =>
      expect(apiMocks.previewImportAccounts).toHaveBeenCalledWith('{"accounts":[]}', "wb-cn"),
    );
    await waitFor(() => expect(screen.getByText("导入账号 A")).toBeTruthy());

    fireEvent.click(screen.getByRole("button", { name: /确认导入/ }));
    await waitFor(() =>
      expect(apiMocks.importAccounts).toHaveBeenCalledWith('{"accounts":[]}', [0], "wb-cn"),
    );

    await waitFor(() => {
      const done = document.querySelector('[data-role="account-import-done"]');
      expect(done?.textContent).toContain("新增 1");
    });
    expect(onChanged).toHaveBeenCalledTimes(1);
    // 成功后抽屉保留结果，footer 出现「完成」按钮（不自动关闭）。
    expect(screen.getByRole("button", { name: "完成" })).toBeTruthy();
  });

  it("预览失败时在抽屉内显著报错，不假装成功", async () => {
    apiMocks.previewImportAccounts.mockRejectedValue(new Error("JSON 解析失败：第 1 行"));
    render(<AccountImportDrawer onClose={vi.fn()} />);

    const textarea = screen.getByLabelText(/粘贴导出的 JSON/) as HTMLTextAreaElement;
    fireEvent.change(textarea, { target: { value: "not-json" } });
    fireEvent.click(screen.getByRole("button", { name: "校验并预览" }));

    await waitFor(() => {
      const err = document.querySelector('[data-role="account-import-error"]');
      expect(err?.textContent).toContain("JSON 解析失败");
    });
    expect(apiMocks.importAccounts).not.toHaveBeenCalled();
  });
});

describe("AccountExportDrawer 导出抽屉", () => {
  it("勾选账号 → exportAccounts 拿到记录 → 抽屉内生成可复制 JSON，复制 / 下载可用", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    const createObjectURL = vi.fn(() => "blob:mock-url");
    const revokeObjectURL = vi.fn();
    vi.stubGlobal("URL", class extends URL {
      static createObjectURL = createObjectURL;
      static revokeObjectURL = revokeObjectURL;
    });
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});

    render(<AccountExportDrawer onClose={vi.fn()} accounts={[exportAccount]} />);

    expect(screen.getByRole("dialog", { name: "导出账号备份" })).toBeTruthy();
    expect(screen.getByLabelText("选择导出 导出账号")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: /导出/ }));
    await waitFor(() => expect(apiMocks.exportAccounts).toHaveBeenCalledWith(["id1"], "wb-cn"));

    await waitFor(() => expect(document.querySelector('[data-role="account-export-result"]')).toBeTruthy());
    const jsonArea = document.querySelector('[data-role="account-export-json"]') as HTMLTextAreaElement;
    expect(jsonArea.value).toContain("access_token");

    fireEvent.click(screen.getByRole("button", { name: "复制 JSON" }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith(expect.stringContaining("access_token")));

    fireEvent.click(screen.getByRole("button", { name: "下载 .json 文件" }));
    expect(createObjectURL).toHaveBeenCalled();
    expect(clickSpy).toHaveBeenCalled();
    clickSpy.mockRestore();
  });

  it("导出失败时显示错误且不生成结果面板", async () => {
    apiMocks.exportAccounts.mockRejectedValue(new Error("导出失败：凭据读取被拒绝"));
    render(<AccountExportDrawer onClose={vi.fn()} accounts={[exportAccount]} />);

    fireEvent.click(screen.getByRole("button", { name: /导出/ }));
    await waitFor(() => {
      const err = document.querySelector('[data-role="account-export-error"]');
      expect(err?.textContent).toContain("凭据读取被拒绝");
    });
    expect(document.querySelector('[data-role="account-export-result"]')).toBeNull();
  });

  it("demo 即使在桌面 webview 也走白名单 exportAccounts，不调用桌面专属 exportAccountsToPath", async () => {
    apiMocks.isDemoMode.mockReturnValue(true);
    apiMocks.isWebui.mockReturnValue(false);
    render(<AccountExportDrawer onClose={vi.fn()} accounts={[exportAccount]} />);

    fireEvent.click(screen.getByRole("button", { name: /导出/ }));
    await waitFor(() => expect(apiMocks.exportAccounts).toHaveBeenCalledWith(["id1"], "wb-cn"));
    expect(apiMocks.exportAccountsToPath).not.toHaveBeenCalled();
  });
});

describe("AccountRecycleDrawer 回收站抽屉", () => {
  it("加载回收站条目；恢复调用 accountRestore 并刷新列表与账号列表", async () => {
    const onChanged = vi.fn();
    render(<AccountRecycleDrawer onClose={vi.fn()} onChanged={onChanged} />);

    await waitFor(() => expect(screen.getByText("已删账号")).toBeTruthy());
    expect(apiMocks.accountTrashList).toHaveBeenCalledWith("wb-cn");
    const listCallsBeforeRestore = apiMocks.accountTrashList.mock.calls.length;

    fireEvent.click(screen.getByRole("button", { name: "恢复" }));
    await waitFor(() => expect(apiMocks.accountRestore).toHaveBeenCalledWith("wb-cn", "k1"));
    await waitFor(() => expect(onChanged).toHaveBeenCalledTimes(1));
    // 恢复后抽屉重新拉取回收站列表（load 对全部作用域 fan-out，调用次数应增加）。
    await waitFor(() =>
      expect(apiMocks.accountTrashList.mock.calls.length).toBeGreaterThan(listCallsBeforeRestore),
    );
  });

  it("永久删除：二次确认后调用 accountPurge", async () => {
    render(<AccountRecycleDrawer onClose={vi.fn()} />);
    await waitFor(() => expect(screen.getByText("已删账号")).toBeTruthy());

    fireEvent.click(screen.getByRole("button", { name: "永久删除" }));
    await waitFor(() => expect(document.querySelector('[data-role="recycle-confirm"]')).toBeTruthy());
    fireEvent.click(screen.getByRole("button", { name: "确认永久删除" }));
    await waitFor(() => expect(apiMocks.accountPurge).toHaveBeenCalledWith("wb-cn", "k1"));
  });

  it("清空回收站：二次确认后按作用域调用 accountTrashClear", async () => {
    render(<AccountRecycleDrawer onClose={vi.fn()} />);
    await waitFor(() => expect(screen.getByText("已删账号")).toBeTruthy());

    fireEvent.click(screen.getByRole("button", { name: "清空回收站" }));
    await waitFor(() => expect(document.querySelector('[data-role="recycle-confirm"]')).toBeTruthy());
    fireEvent.click(screen.getByRole("button", { name: "确认清空" }));
    await waitFor(() => expect(apiMocks.accountTrashClear).toHaveBeenCalledWith("wb-cn"));
  });

  it("所有作用域都失败时显著报错；部分作用域失败保持容错", async () => {
    apiMocks.accountTrashList.mockRejectedValue(new Error("演示模式不可用"));
    render(<AccountRecycleDrawer onClose={vi.fn()} />);
    await waitFor(() => {
      const warn = document.querySelector(".notice.warn");
      expect(warn?.textContent).toContain("回收站读取失败");
    });
  });

  it("清空时部分作用域失败：warning 带失败数并在抽屉列出未清空作用域（A2-09）", async () => {
    apiMocks.accountTrashList.mockImplementation(async (scope: string) => ({
      scope,
      entries:
        scope === "wb-cn" || scope === "trae-cn"
          ? [
              {
                key: `k-${scope}`,
                name: "账号",
                deletedAt: Date.now() - 1000,
                expiresAt: Date.now() + 86_400_000,
                originScope: scope,
              },
            ]
          : [],
    }));
    apiMocks.accountTrashClear.mockImplementation(async (scope: string) => {
      if (scope === "trae-cn") throw new Error("该作用域不支持清空");
      return { ok: true, removed: 1 };
    });

    render(<AccountRecycleDrawer onClose={vi.fn()} />);
    await waitFor(() => expect(screen.getAllByText("账号").length).toBeGreaterThan(0));

    fireEvent.click(screen.getByRole("button", { name: "清空回收站" }));
    await waitFor(() => expect(document.querySelector('[data-role="recycle-confirm"]')).toBeTruthy());
    fireEvent.click(screen.getByRole("button", { name: "确认清空" }));

    await waitFor(() => expect(toast.warning).toHaveBeenCalledTimes(1));
    const message = vi.mocked(toast.warning).mock.calls[0]?.[0] as string;
    expect(message).toContain("1 个作用域清空失败");
    expect(message).toContain("trae-cn");
    await waitFor(() =>
      expect(document.querySelector('[data-role="recycle-clear-failed"]')).toBeTruthy(),
    );
  });
});

describe("AccountDeleteDrawer 删除抽屉", () => {
  it("单个 WorkBuddy 账号确认删除调用 account_delete，成功后回调并关闭", async () => {
    const onClose = vi.fn();
    const onDeleted = vi.fn();
    render(<AccountDeleteDrawer accounts={[wbAccount]} onClose={onClose} onDeleted={onDeleted} />);

    expect(screen.getByRole("dialog", { name: "移入回收站 · 确认" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "移入回收站" }));

    await waitFor(() => expect(apiMocks.deleteAccount).toHaveBeenCalledWith("id1", "cn"));
    await waitFor(() => expect(onDeleted).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });

  it("删除失败时显示逐条错误且不关闭抽屉", async () => {
    apiMocks.deleteAccount.mockRejectedValue(new Error("账号正在使用，无法删除"));
    const onClose = vi.fn();
    render(<AccountDeleteDrawer accounts={[wbAccount]} onClose={onClose} />);

    fireEvent.click(screen.getByRole("button", { name: "移入回收站" }));
    await waitFor(() => {
      const err = document.querySelector('[data-role="account-delete-error"]');
      expect(err?.textContent).toContain("账号正在使用");
    });
    expect(onClose).not.toHaveBeenCalled();
  });

  it("demo 下整批为 Trae / Qoder 账号时诚实提示并禁用确认，不假装成功", () => {
    apiMocks.isDemoMode.mockReturnValue(true);
    render(<AccountDeleteDrawer accounts={[traeAccount]} onClose={vi.fn()} />);

    expect(document.querySelector('[data-role="account-delete-demo-note"]')).toBeTruthy();
    const confirmBtn = screen.getByRole("button", { name: "移入回收站" }) as HTMLButtonElement;
    expect(confirmBtn.disabled).toBe(true);
    expect(apiMocks.deleteAccount).not.toHaveBeenCalled();
    expect(apiMocks.traeDeleteAccount).not.toHaveBeenCalled();
  });
});
