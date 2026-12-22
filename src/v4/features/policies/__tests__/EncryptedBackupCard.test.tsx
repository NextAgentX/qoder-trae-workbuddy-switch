// @vitest-environment jsdom
// 真实模式「加密备份」卡（EncryptedBackupCard）渲染级测试。
// 断言：口令闸门、导出调用入参（全选 4 作用域 + 含凭据）、导出产物展示、预览 → 确认导入调用链、失败可见提示。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";

import { EncryptedBackupCard } from "../EncryptedBackupCard";
import type { MigrationFrozenStatus } from "@/lib/types";

const toastMock = vi.hoisted(() => vi.fn());

vi.mock("sonner", () => ({ toast: toastMock }));

const apiMocks = vi.hoisted(() => ({
  migrationFrozenStatus: vi.fn(async (): Promise<MigrationFrozenStatus> => ({ frozen: false, frozenAt: null, reason: null, invalid: false })),
  exportEncryptedBackup: vi.fn(async () => ({
    fileName: "buddy-backup-2026-12-20.buddy-backup",
    path: "C:\\Users\\demo\\AppData\\buddy-switch\\backups\\buddy-backup-2026-12-20.buddy-backup",
    encrypted: true,
    includesCredentials: true,
    frozenAt: "2026-12-20T10:00:00Z",
  })),
  previewImportEncryptedBackup: vi.fn(async () => ({
    formatVersion: 2,
    exportedAt: "2026-12-19T08:00:00Z",
    includesCredentials: true,
    scopes: [{ scope: "wb-cn", added: 2, overwritten: 1, skipped: 0, conflicts: 1 }],
    configOverwrites: ["wb-cn.checkin"],
    needRelogin: 0,
  })),
  importEncryptedBackup: vi.fn(async () => ({
    perScope: [{ scope: "wb-cn", added: 2, overwritten: 1, skipped: 0, conflicts: 0 }],
    failed: 0,
    retryable: 0,
    retryableScopes: [],
    snapshotPath: "C:\\Users\\demo\\auto-backup\\pre-import.json",
  })),
  clearMigrationFrozen: vi.fn(async (): Promise<MigrationFrozenStatus> => ({ frozen: false, frozenAt: null, reason: null, invalid: false })),
}));

vi.mock("@/lib/api", async () => {
  const actual = await vi.importActual<typeof import("@/lib/api")>("@/lib/api");
  return { ...actual, ...apiMocks };
});

beforeEach(() => {
  vi.clearAllMocks();
});
afterEach(() => cleanup());

async function pickFile(text = "{\"kind\":\"buddy-backup\"}") {
  const input = document.querySelector('[data-role="trust-backup-file"]') as HTMLInputElement;
  const file = new File([text], "old.buddy-backup", { type: "application/json" });
  fireEvent.change(input, { target: { files: [file] } });
  await waitFor(() => expect(screen.getByText(/old\.buddy-backup/)).toBeTruthy());
}

describe("EncryptedBackupCard", () => {
  it("口令未达强度时导出按钮禁用；达标后调 exportEncryptedBackup（全选 4 作用域×3 分区 + 含凭据）并展示产物", async () => {
    render(<EncryptedBackupCard />);
    const btn = screen.getByRole("button", { name: "导出加密备份" }) as HTMLButtonElement;
    expect(btn.disabled).toBe(true);

    fireEvent.change(document.querySelector('[data-role="trust-backup-export-pwd"]')!, { target: { value: "abc" } });
    expect(btn.disabled).toBe(true);
    expect(screen.getByText(/未达导出要求/)).toBeTruthy();

    fireEvent.change(document.querySelector('[data-role="trust-backup-export-pwd"]')!, { target: { value: "Str0ngPass!" } });
    await waitFor(() => expect(btn.disabled).toBe(false));
    fireEvent.click(btn);

    await waitFor(() => expect(apiMocks.exportEncryptedBackup).toHaveBeenCalledTimes(1));
    const [selection, pwd] = apiMocks.exportEncryptedBackup.mock.calls[0] as unknown as [Record<string, unknown>, string];
    expect(pwd).toBe("Str0ngPass!");
    expect(selection.includesCredentials).toBe(true);
    expect(Object.keys(selection.scopes as object).length).toBe(6);
    expect(selection.scopes as Record<string, unknown>).toHaveProperty("wb-cn");
    expect((selection.scopes as Record<string, Record<string, boolean>>)["wb-cn"]).toEqual({ accounts: true, config: true, gateway: true });
    for (const parts of Object.values(selection.scopes as Record<string, Record<string, boolean>>)) {
      expect(parts).toEqual({ accounts: true, config: true, gateway: true });
    }
    await waitFor(() => expect(screen.getByText("buddy-backup-2026-12-20.buddy-backup")).toBeTruthy());
    expect(screen.getByText("已加密")).toBeTruthy();
    expect(screen.getByText(/迁移冻结 2026-12-20T10:00:00Z/)).toBeTruthy();
    expect(toastMock).toHaveBeenCalled();
  });

  it("作用域/分区勾选实时变化；导出载荷使用当前勾选；全不选禁用导出（A2-13）", async () => {
    render(<EncryptedBackupCard />);
    const btn = screen.getByRole("button", { name: "导出加密备份" }) as HTMLButtonElement;
    fireEvent.change(document.querySelector('[data-role="trust-backup-export-pwd"]')!, { target: { value: "Str0ngPass!" } });
    await waitFor(() => expect(btn.disabled).toBe(false));

    const scopeLine = document.querySelector('[data-role="trust-backup-scope"]') as HTMLElement;
    expect(scopeLine.textContent).toContain("6 个作用域");
    expect(scopeLine.textContent).toContain("18 个分区");

    // 取消 wb-cn 的「账号」分区 → 17 个分区，载荷对应位置 false。
    const wbAccounts = document.querySelector(
      '[data-role="trust-backup-scope-part"][data-scope="wb-cn"][data-part="accounts"]',
    ) as HTMLInputElement;
    fireEvent.click(wbAccounts);
    expect(scopeLine.textContent).toContain("17 个分区");

    fireEvent.click(btn);
    await waitFor(() => expect(apiMocks.exportEncryptedBackup).toHaveBeenCalledTimes(1));
    const [selection] = apiMocks.exportEncryptedBackup.mock.calls[0] as unknown as [Record<string, unknown>, string];
    const scopes = selection.scopes as Record<string, Record<string, boolean>>;
    expect(scopes["wb-cn"]).toEqual({ accounts: false, config: true, gateway: true });
    expect(scopes["trae-cn"]).toEqual({ accounts: true, config: true, gateway: true });

    // 取消全部 18 个分区 → 0 作用域 / 0 分区，导出禁用。
    const partBoxes = document.querySelectorAll('[data-role="trust-backup-scope-part"]');
    expect(partBoxes).toHaveLength(18);
    partBoxes.forEach((box) => {
      if ((box as HTMLInputElement).checked) fireEvent.click(box);
    });
    expect(scopeLine.textContent).toContain("0 个作用域");
    expect(scopeLine.textContent).toContain("0 个分区");
    expect(btn.disabled).toBe(true);
  });

  it("导入：选文件 + 口令 → 预览差异 → 确认导入 → 展示结果与快照路径", async () => {
    render(<EncryptedBackupCard />);
    const previewBtn = screen.getByRole("button", { name: "预览差异" }) as HTMLButtonElement;
    const importBtn = screen.getByRole("button", { name: "确认导入" }) as HTMLButtonElement;
    expect(previewBtn.disabled).toBe(true);
    expect(importBtn.disabled).toBe(true);

    await pickFile();
    fireEvent.change(document.querySelector('[data-role="trust-backup-import-pwd"]')!, { target: { value: "Str0ngPass!" } });
    await waitFor(() => expect(previewBtn.disabled).toBe(false));
    fireEvent.click(previewBtn);

    await waitFor(() => expect(apiMocks.previewImportEncryptedBackup).toHaveBeenCalledWith("{\"kind\":\"buddy-backup\"}", "Str0ngPass!", "keepLocal"));
    const previewPanel = document.querySelector('[data-role="trust-backup-preview"]') as HTMLElement;
    await waitFor(() => expect(within(previewPanel).getByText("wb-cn")).toBeTruthy());
    expect(within(previewPanel).getByText("可导入")).toBeTruthy();
    expect(within(previewPanel).getByText(/wb-cn\.checkin/)).toBeTruthy();
    expect(importBtn.disabled).toBe(false);

    fireEvent.click(importBtn);
    await waitFor(() => expect(apiMocks.importEncryptedBackup).toHaveBeenCalledTimes(1));
    const call = apiMocks.importEncryptedBackup.mock.calls[0] as unknown as [string, string, string, Record<string, unknown>, string[]];
    expect(call[1]).toBe("Str0ngPass!");
    expect(call[2]).toBe("keepLocal");
    expect(call[4]).toEqual([]);
    await waitFor(() => expect(screen.getByText("全部成功")).toBeTruthy());
    expect(screen.getByText(/pre-import\.json/)).toBeTruthy();
  });

  it("预览失败给出可见 toast 且不出现确认导入", async () => {
    apiMocks.previewImportEncryptedBackup.mockRejectedValueOnce(new Error("口令错误或文件损坏"));
    render(<EncryptedBackupCard />);
    await pickFile();
    fireEvent.change(document.querySelector('[data-role="trust-backup-import-pwd"]')!, { target: { value: "wrong-pass" } });
    await waitFor(() => expect((screen.getByRole("button", { name: "预览差异" }) as HTMLButtonElement).disabled).toBe(false));
    fireEvent.click(screen.getByRole("button", { name: "预览差异" }));
    await waitFor(() => expect(toastMock).toHaveBeenCalledWith(expect.stringContaining("预览失败")));
    expect((screen.getByRole("button", { name: "确认导入" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("迁移冻结中显示解除横幅，点击调 clearMigrationFrozen", async () => {
    apiMocks.migrationFrozenStatus.mockResolvedValueOnce({ frozen: true, frozenAt: "2026-12-20T10:00:00Z", reason: "export", invalid: false });
    render(<EncryptedBackupCard />);
    await waitFor(() => expect(screen.getByText(/迁移冻结中/)).toBeTruthy());
    fireEvent.click(screen.getByRole("button", { name: "解除迁移冻结" }));
    await waitFor(() => expect(apiMocks.clearMigrationFrozen).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.queryByText(/迁移冻结中/)).toBeNull());
  });
});