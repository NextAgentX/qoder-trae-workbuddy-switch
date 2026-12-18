// @vitest-environment jsdom
/**
 * 聚合页导出的**桌面端分支**测试（WS-19a）。
 *
 * 既有 `aggregate-accounts-interactions.test.tsx` 已覆盖 webui 分支（jsdom 下
 * `isWebui()===true` → Blob + `<a download>`）。本文件直接挂载 `AggregateExportButton`
 * （它内部复用 `AggregateExportDialog` → `ExportAccountsDialog`），把 `isWebui()` 钉成
 * `false`，覆盖桌面端「系统保存对话框 → 后端写文件 → 成功 Alert + 资源管理器定位」链路：
 *
 * 1. 单作用域：点「导出」直接开弹窗 → 全选 → 确认 → `save()` 选路径 →
 *    `exportAccountsToPath(ids, path, scope)` → 显示路径与「在资源管理器中显示」按钮，
 *    点定位调用 `revealItemInDir(path)`；`onExported(count)` 回调；桌面成功后弹窗不自动关闭
 *    （底部按钮变「完成」）。
 * 2. 多作用域：下拉先选作用域，弹窗只含该作用域账号，确认时 scope/ids 正确。
 * 3. 用户在系统保存对话框点取消（`save` 返回 `null`）：不调用 `exportAccountsToPath`、
 *    不弹成功 Alert、不调 reveal、不误报 `onExported`，弹窗保持打开。
 * 4. 分支差异对照：`isWebui()===true` 时走 `exportAccounts` + Blob 下载，
 *    **不**碰 `save` / `exportAccountsToPath` / `revealItemInDir`，且弹窗自动关闭。
 *
 * Mock 边界：
 * - `@/lib/api`：保留 `asError` 等纯函数（`...actual`），仅替换 `isWebui` 与三个导出函数。
 * - `@tauri-apps/plugin-dialog` / `@tauri-apps/plugin-opener`：桩掉 `save` / `revealItemInDir`。
 * - web 对照用例桩掉 `URL.createObjectURL/revokeObjectURL` 与锚点 `click`（jsdom 未实现下载）。
 * - 路由 MemoryRouter；i18n 保持真实（默认 zh-CN）。
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import { AggregateExportButton, type ExportTarget } from "@/components/aggregate/aggregate-export-button";
import * as api from "@/lib/api";
import type { AggregateAccount } from "@/lib/aggregate-accounts";
import type { QoderAccountView } from "@/lib/api";
import type { Scope } from "@/lib/scope";
import type { TraeAccount } from "@/lib/trae-types";
import { save } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";

const mocks = vi.hoisted(() => ({
  isWebui: vi.fn(() => false),
  exportAccounts: vi.fn(async () => ({ accounts: [{ id: "q-1" }] })),
  exportAccountsToPath: vi.fn(async () => ({ path: "" })),
  traeExportAccounts: vi.fn(async () => ({ accounts: [] })),
  traeExportAccountsToPath: vi.fn(async () => ({ path: "" })),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isWebui: mocks.isWebui,
    exportAccounts: mocks.exportAccounts,
    exportAccountsToPath: mocks.exportAccountsToPath,
    traeExportAccounts: mocks.traeExportAccounts,
    traeExportAccountsToPath: mocks.traeExportAccountsToPath,
  };
});

vi.mock("@tauri-apps/plugin-dialog", () => ({
  save: vi.fn(),
}));
vi.mock("@tauri-apps/plugin-opener", () => ({
  revealItemInDir: vi.fn(),
}));

/* web 分支对照：jsdom 未完整实现 Blob 下载链路，桩掉三处避免噪音与真实导航。 */
Object.defineProperty(URL, "createObjectURL", {
  value: vi.fn(() => "blob:mock-url"),
  configurable: true,
  writable: true,
});
Object.defineProperty(URL, "revokeObjectURL", {
  value: vi.fn(),
  configurable: true,
  writable: true,
});
Object.defineProperty(HTMLAnchorElement.prototype, "click", {
  value: vi.fn(),
  configurable: true,
  writable: true,
});

const isWebuiMock = vi.mocked(api.isWebui);
const exportAccountsMock = vi.mocked(api.exportAccounts);
const exportAccountsToPathMock = vi.mocked(api.exportAccountsToPath);
const traeExportAccountsToPathMock = vi.mocked(api.traeExportAccountsToPath);
const saveMock = vi.mocked(save);
const revealMock = vi.mocked(revealItemInDir);

const SAVED_PATH = "C:\\Users\\Jackey\\Downloads\\buddy-switch-accounts-2026-12-18.json";

function makeQoderAccount(overrides: Partial<QoderAccountView> = {}): QoderAccountView {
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

function makeAggregateQoder(
  overrides: Partial<QoderAccountView> = {},
  scope: Scope = "qoder-cn",
): AggregateAccount {
  const data = makeQoderAccount(overrides);
  return { ref: `${scope}:${data.uid}`, scope, platform: "qoder", data };
}

function makeTarget(scope: Scope, accounts: AggregateAccount[]): ExportTarget {
  return { scope, accounts };
}

function renderButton(targets: ExportTarget[], onExported = vi.fn()) {
  const utils = render(
    <MemoryRouter>
      <AggregateExportButton targets={targets} onExported={onExported} />
    </MemoryRouter>,
  );
  return { ...utils, onExported };
}

/** Radix DropdownMenu 触发器在 jsdom 下由 pointerdown（而非 click）打开。 */
function clickRadixTrigger(trigger: HTMLElement) {
  fireEvent.pointerDown(trigger, { button: 0, pointerType: "mouse" });
  fireEvent.mouseDown(trigger, { button: 0 });
  fireEvent.mouseUp(trigger, { button: 0 });
  fireEvent.click(trigger);
}

/** 在导出弹窗里点「全选」再点「导出勾选账号」。 */
async function selectAllAndConfirm(dialog: HTMLElement) {
  fireEvent.click(within(dialog).getByRole("button", { name: "全选" }));
  const confirmButton = within(dialog).getByRole("button", { name: "导出勾选账号" });
  expect((confirmButton as HTMLButtonElement).disabled).toBe(false);
  fireEvent.click(confirmButton);
}

beforeEach(() => {
  vi.clearAllMocks();
  isWebuiMock.mockReturnValue(false);
  saveMock.mockResolvedValue(SAVED_PATH);
  exportAccountsToPathMock.mockResolvedValue({ path: SAVED_PATH } as never);
  exportAccountsMock.mockResolvedValue({ accounts: [{ id: "q-1" }] } as never);
  traeExportAccountsToPathMock.mockResolvedValue({ path: SAVED_PATH } as never);
});

afterEach(() => {
  cleanup();
});

describe("AggregateExportButton 桌面端导出分支（isWebui=false）", () => {
  it("单作用域：确认后走 save → exportAccountsToPath，显示路径并可 reveal，回调计数正确，弹窗不自动关闭", async () => {
    const targets = [makeTarget("qoder-cn", [makeAggregateQoder({ uid: "q-1", name: "alpha-user" })])];
    const { onExported } = renderButton(targets);

    clickRadixTrigger(screen.getByRole("button", { name: "导出" }));

    // 单作用域：不点下拉，直接开导出弹窗。
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByRole("heading", { name: "导出账号" })).toBeTruthy();
    expect(within(dialog).getByText("alpha-user")).toBeTruthy();

    await selectAllAndConfirm(dialog);

    // 系统保存对话框被调用，默认文件名是 buddy-switch-accounts-YYYY-MM-DD.json。
    await waitFor(() => expect(saveMock).toHaveBeenCalledTimes(1));
    expect(saveMock).toHaveBeenCalledWith(
      expect.objectContaining({
        defaultPath: expect.stringMatching(/^buddy-switch-accounts-\d{4}-\d{2}-\d{2}\.json$/),
        filters: [{ name: "JSON", extensions: ["json"] }],
      }),
    );

    // 后端按选定路径写文件，scope 与 ids 正确。
    await waitFor(() =>
      expect(exportAccountsToPathMock).toHaveBeenCalledWith(["q-1"], SAVED_PATH, "qoder-cn"),
    );
    expect(exportAccountsMock).not.toHaveBeenCalled();

    // 成功 Alert：标题 + 完整路径 + 资源管理器定位按钮。
    expect(await within(dialog).findByText("导出成功")).toBeTruthy();
    expect(within(dialog).getByText(SAVED_PATH)).toBeTruthy();
    const revealButton = within(dialog).getByRole("button", { name: /显示/ });
    fireEvent.click(revealButton);
    await waitFor(() => expect(revealMock).toHaveBeenCalledWith(SAVED_PATH));

    // 桌面成功后 onExported 收到导出账号数；弹窗仍在（底部按钮变「完成」）。
    expect(onExported).toHaveBeenCalledWith(1);
    expect(within(dialog).getByRole("button", { name: "完成" })).toBeTruthy();
    expect(within(dialog).queryByRole("button", { name: "导出勾选账号" })).toBeNull();

    // 点「完成」关闭弹窗（父组件把 current 置空）。
    fireEvent.click(within(dialog).getByRole("button", { name: "完成" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("多作用域：下拉选择 qoder-global 后弹窗仅含该作用域账号，确认时 scope/ids 正确", async () => {
    const targets = [
      makeTarget("qoder-cn", [makeAggregateQoder({ uid: "q-1", name: "alpha-user" }, "qoder-cn")]),
      makeTarget("qoder-global", [makeAggregateQoder({ uid: "q-2", name: "beta-user" }, "qoder-global")]),
    ];
    renderButton(targets);

    clickRadixTrigger(screen.getByRole("button", { name: "导出" }));

    await screen.findByRole("menu");
    const scopeItems = screen.getAllByRole("menuitem");
    const globalItem = scopeItems.find((item) => item.textContent?.includes("国际版"));
    expect(globalItem).toBeTruthy();
    fireEvent.click(globalItem as HTMLElement);

    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("beta-user")).toBeTruthy();
    expect(within(dialog).queryByText("alpha-user")).toBeNull();

    await selectAllAndConfirm(dialog);

    await waitFor(() =>
      expect(exportAccountsToPathMock).toHaveBeenCalledWith(["q-2"], SAVED_PATH, "qoder-global"),
    );
    expect(saveMock).toHaveBeenCalledTimes(1);
    expect(exportAccountsMock).not.toHaveBeenCalled();
  });

  it("Trae 作用域：AggregateExportDialog 分派到 Trae 弹窗，确认走 traeExportAccountsToPath 且 variant 正确", async () => {
    // Trae 弹窗只用到 userId/name；测试夹具用局部对象 cast，避免构造完整 TraeAccount。
    const traeData = { userId: "t-1", name: "trae-user" } as unknown as TraeAccount;
    const traeAccount: AggregateAccount = {
      ref: "trae-cn:t-1",
      scope: "trae-cn",
      platform: "trae",
      data: traeData,
    };
    const targets = [makeTarget("trae-cn", [traeAccount])];
    renderButton(targets);

    clickRadixTrigger(screen.getByRole("button", { name: "导出" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("trae-user")).toBeTruthy();

    await selectAllAndConfirm(dialog);

    await waitFor(() => expect(saveMock).toHaveBeenCalledTimes(1));
    await waitFor(() =>
      expect(traeExportAccountsToPathMock).toHaveBeenCalledWith(
        ["t-1"],
        SAVED_PATH,
        "trae_merged",
      ),
    );
    // 不应误走 Qoder/WB 的导出函数。
    expect(exportAccountsToPathMock).not.toHaveBeenCalled();
    expect(exportAccountsMock).not.toHaveBeenCalled();
    expect(await within(dialog).findByText("导出成功")).toBeTruthy();
  });

  it("用户取消系统保存对话框（save 返回 null）：不写文件、不 reveal、不误报成功，弹窗保持打开", async () => {
    saveMock.mockResolvedValue(null);
    const targets = [makeTarget("qoder-cn", [makeAggregateQoder({ uid: "q-1", name: "alpha-user" })])];
    const { onExported } = renderButton(targets);

    clickRadixTrigger(screen.getByRole("button", { name: "导出" }));
    const dialog = await screen.findByRole("dialog");

    await selectAllAndConfirm(dialog);

    await waitFor(() => expect(saveMock).toHaveBeenCalledTimes(1));
    // 取消保存：后续写文件 / 定位 / 回调都不应发生。
    expect(exportAccountsToPathMock).not.toHaveBeenCalled();
    expect(revealMock).not.toHaveBeenCalled();
    expect(onExported).not.toHaveBeenCalled();
    expect(within(dialog).queryByText("导出成功")).toBeNull();
    expect(within(dialog).queryByText(SAVED_PATH)).toBeNull();
    // 弹窗仍可继续操作（确认按钮还在，未被关闭）。
    expect(within(dialog).getByRole("button", { name: "导出勾选账号" })).toBeTruthy();
  });
});

describe("AggregateExportButton web 分支对照（isWebui=true）", () => {
  it("走 exportAccounts + Blob 下载，不碰桌面保存/写文件/reveal，且弹窗自动关闭", async () => {
    isWebuiMock.mockReturnValue(true);
    const targets = [makeTarget("qoder-cn", [makeAggregateQoder({ uid: "q-1", name: "alpha-user" })])];
    const { onExported } = renderButton(targets);

    clickRadixTrigger(screen.getByRole("button", { name: "导出" }));
    const dialog = await screen.findByRole("dialog");

    await selectAllAndConfirm(dialog);

    await waitFor(() => expect(exportAccountsMock).toHaveBeenCalledTimes(1));
    expect(exportAccountsMock).toHaveBeenCalledWith(["q-1"], "qoder-cn");
    // web 分支绝不调用桌面能力。
    expect(saveMock).not.toHaveBeenCalled();
    expect(exportAccountsToPathMock).not.toHaveBeenCalled();
    expect(revealMock).not.toHaveBeenCalled();
    // Blob 下载链路：建 ObjectURL 并点击锚点。
    expect(URL.createObjectURL).toHaveBeenCalledTimes(1);
    expect(HTMLAnchorElement.prototype.click).toHaveBeenCalledTimes(1);
    expect(onExported).toHaveBeenCalledWith(1);
    // web 成功后弹窗自动关闭（桌面分支不关闭，二者差异）。
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });
});
