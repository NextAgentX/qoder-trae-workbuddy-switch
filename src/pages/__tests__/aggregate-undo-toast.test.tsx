// @vitest-environment jsdom
/**
 * 聚合页删除后的「撤销」toast action 端到端测试（WS-19c）。
 *
 * 既有两份聚合测试覆盖了批量删除的「确认 → 逐账号 qoderDeleteAccount → reload」，
 * 但**没有**覆盖删除成功后 `showUndoToast` 弹出的撤销 toast 及其 action。本文件：
 *
 * 1. 挂载**真实** `<Toaster />`（`@/components/ui/sonner`，sonner 封装），走完整链路：
 *    选中 → 批量删除 → 确认 Dialog → 确认 → toast「已删除 N 个账号，可撤销」→
 *    点 toast 内「撤销」→ 逐账号调用 `api.accountRestore(scope, key)` 并再次 `reload()`
 *    → 原 toast 就地更新为「已恢复」。
 * 2. 撤销失败：`accountRestore` reject → `showUndoToast` 的 catch 把 toast 改为
 *    「撤销失败」（含后端原因），不静默；循环在首个失败处停止、不再 reload。
 *
 * 说明：
 * - 撤销 toast 由 `src/lib/undo-toast.ts` 的 `showUndoToast` 创建（sonner `toast.success`
 *   带 `action`）。这里不 mock sonner，以验证真实容器在 jsdom 下能挂载并响应 action 点击。
 * - `beforeEach` 用 `toast.dismiss()` 清空 sonner 模块级残留 toast，避免跨用例串扰。
 * - 页面 mock 边界与 WS-13/WS-16 一致（数据层、store、程序位、switcher、qoder packs、api）；
 *   可见性偏好沿用 WS-16 的桩（本文件不涉及筛选）。
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { toast } from "sonner";

import AggregateAccountsPage from "@/pages/AggregateAccountsPage";
import { Toaster } from "@/components/ui/sonner";
import * as api from "@/lib/api";
import type { AggregateAccount } from "@/lib/aggregate-accounts";
import type { QoderAccountView } from "@/lib/api";
import type { Scope } from "@/lib/scope";
import { useAggregateAccounts } from "@/lib/use-aggregate-accounts";
import { useAggregateSignals } from "@/lib/use-aggregate-signals";
import { useAggregateVisible } from "@/lib/aggregate-visibility-pref";
import { useAccountsStore } from "@/stores/accounts";
import { useQoderWebPacks } from "@/lib/use-qoder-web-packs";
import { useWbProgramStatuses } from "@/lib/wb-program-statuses";
import { useAggregateWbSwitcher } from "@/components/aggregate/aggregate-wb-switcher";
import { useAggregateTraeSwitcher } from "@/components/aggregate/aggregate-trae-switcher";
import { useAggregateQoderSwitcher } from "@/components/aggregate/aggregate-qoder-switcher";

vi.mock("@/lib/use-aggregate-accounts", () => ({
  useAggregateAccounts: vi.fn(),
}));
vi.mock("@/lib/use-aggregate-signals", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/use-aggregate-signals")>();
  return { ...actual, useAggregateSignals: vi.fn() };
});
vi.mock("@/lib/aggregate-visibility-pref", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/aggregate-visibility-pref")>();
  return {
    ...actual,
    useAggregateVisible: vi.fn(),
    subscribeAggregateVisibleStorage: vi.fn(),
  };
});
vi.mock("@/stores/accounts", () => ({
  useAccountsStore: vi.fn(),
}));
vi.mock("@/lib/wb-program-statuses", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/wb-program-statuses")>();
  return { ...actual, useWbProgramStatuses: vi.fn() };
});
vi.mock("@/lib/use-qoder-web-packs", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/use-qoder-web-packs")>();
  return {
    ...actual,
    useQoderWebPacks: vi.fn(() => ({
      packs: {},
      loading: {},
      load: vi.fn(),
      login: vi.fn(),
      read: vi.fn(),
      claim: vi.fn(),
      logout: vi.fn(),
    })),
  };
});
vi.mock("@/components/aggregate/aggregate-wb-switcher", () => ({
  useAggregateWbSwitcher: vi.fn(),
}));
vi.mock("@/components/aggregate/aggregate-trae-switcher", () => ({
  useAggregateTraeSwitcher: vi.fn(),
}));
vi.mock("@/components/aggregate/aggregate-qoder-switcher", () => ({
  useAggregateQoderSwitcher: vi.fn(),
}));
vi.mock("@/components/qoder/qoder-packs-popover", () => ({
  QoderPacksPopover: () => <div data-testid="qoder-packs-popover-stub" />,
}));

vi.mock("@/lib/api", async () => {
  const actual = await vi.importActual<typeof import("@/lib/api")>("@/lib/api");
  const preserved = new Set([
    "asError",
    "checkinCreditsOf",
    "isDemoMode",
    "isDesktop",
    "isWebui",
    "openDataDir",
    "reportSlowCall",
    "SESSION_REVOKED_REASON",
    "ENCRYPTED_CREDENTIAL_REASON",
  ]);
  const mocked: Record<string, unknown> = { ...actual };
  for (const [key, value] of Object.entries(actual)) {
    if (typeof value === "function" && !preserved.has(key)) {
      mocked[key] = vi.fn(async () => ({}));
    }
  }
  return mocked;
});

const useAggregateAccountsMock = useAggregateAccounts as unknown as ReturnType<typeof vi.fn>;
const useAggregateSignalsMock = useAggregateSignals as unknown as ReturnType<typeof vi.fn>;
const useAggregateVisibleMock = useAggregateVisible as unknown as ReturnType<typeof vi.fn>;
const useAccountsStoreMock = useAccountsStore as unknown as ReturnType<typeof vi.fn>;
const useQoderWebPacksMock = useQoderWebPacks as unknown as ReturnType<typeof vi.fn>;
const useWbProgramStatusesMock = useWbProgramStatuses as unknown as ReturnType<typeof vi.fn>;
const wbSwitchMock = useAggregateWbSwitcher as unknown as ReturnType<typeof vi.fn>;
const traeSwitchMock = useAggregateTraeSwitcher as unknown as ReturnType<typeof vi.fn>;
const qoderSwitchMock = useAggregateQoderSwitcher as unknown as ReturnType<typeof vi.fn>;

const qoderDeleteMock = vi.mocked(api.qoderDeleteAccount);
const accountRestoreMock = vi.mocked(api.accountRestore);

const reloadMock = vi.fn();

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

function makeSwitchStub() {
  return {
    request: vi.fn(),
    slotBusy: vi.fn(() => false),
    slotLoading: vi.fn(() => false),
    busy: null,
    switchBusy: false,
    confirmProps: {
      open: false,
      onOpenChange: vi.fn(),
      running: false,
      programLabel: "",
      name: "",
    },
  };
}

const storeState = {
  creditMap: {},
  creditLoadingMap: {},
  status: null,
  global: { creditMap: {}, creditLoadingMap: {}, status: null },
  refreshRegionStatus: vi.fn(),
};

function renderPageWithToaster() {
  return render(
    <MemoryRouter initialEntries={["/accounts/aggregate"]}>
      <AggregateAccountsPage />
      <Toaster />
    </MemoryRouter>,
  );
}

/** 分组视图下点组头「全选本组」，并等待首张卡片勾选生效。 */
async function selectAllGroupAccounts(firstName: string) {
  const groupSelectAll = await screen.findByRole("button", { name: "全选本组" });
  fireEvent.click(groupSelectAll);
  await waitFor(() =>
    expect(
      screen.getByRole("checkbox", { name: `选择 ${firstName}` }).getAttribute("aria-checked"),
    ).toBe("true"),
  );
}

/** 选中 → 批量删除 → 确认 Dialog → 点确认，等待删除接口完成。 */
async function confirmBatchDelete() {
  await selectAllGroupAccounts("alpha-user");
  fireEvent.click(screen.getByRole("button", { name: "删除" }));
  const dialog = await screen.findByRole("dialog");
  fireEvent.click(within(dialog).getByRole("button", { name: "删除" }));
  await waitFor(() => expect(qoderDeleteMock).toHaveBeenCalledTimes(2));
}

/** Radix DropdownMenu 触发器在 jsdom 下由 pointerdown（而非 click）打开。 */
function clickRadixTrigger(trigger: HTMLElement) {
  fireEvent.pointerDown(trigger, { button: 0, pointerType: "mouse" });
  fireEvent.mouseDown(trigger, { button: 0 });
  fireEvent.mouseUp(trigger, { button: 0 });
  fireEvent.click(trigger);
}

beforeEach(() => {
  toast.dismiss();
  useAggregateAccountsMock.mockReturnValue({
    accounts: [
      makeAggregateQoder({ uid: "q-1", name: "alpha-user" }),
      makeAggregateQoder({ uid: "q-2", name: "beta-user" }),
    ],
    failed: new Set<Scope>(),
    loading: false,
    pending: false,
    reload: reloadMock,
  });
  useAggregateSignalsMock.mockReturnValue({
    byScope: new Map(),
    loading: false,
    reload: vi.fn(),
  });
  useAggregateVisibleMock.mockReturnValue([null, vi.fn()]);
  useAccountsStoreMock.mockImplementation((selector: (s: unknown) => unknown) =>
    selector(storeState),
  );
  (useAccountsStoreMock as unknown as { getState: () => typeof storeState }).getState = () =>
    storeState;
  useQoderWebPacksMock.mockReturnValue({
    packs: {},
    loading: {},
    load: vi.fn(),
    login: vi.fn(),
    read: vi.fn(),
    claim: vi.fn(),
    logout: vi.fn(),
  });
  useWbProgramStatusesMock.mockReturnValue({
    cli: null,
    cnIde: null,
    vscode: null,
    jetbrains: null,
  });
  wbSwitchMock.mockReturnValue(makeSwitchStub());
  traeSwitchMock.mockReturnValue(makeSwitchStub());
  qoderSwitchMock.mockReturnValue(makeSwitchStub());

  accountRestoreMock.mockResolvedValue({} as never);
});

afterEach(() => {
  cleanup();
  toast.dismiss();
  vi.clearAllMocks();
});

describe("AggregateAccountsPage 撤销 toast（真实 sonner Toaster）", () => {
  it("批量删除后 toast 出现；点「撤销」逐账号 accountRestore 并再次 reload，toast 变「已恢复」", async () => {
    renderPageWithToaster();
    expect(await screen.findByText("alpha-user")).toBeTruthy();

    await confirmBatchDelete();

    // 删除成功 toast（批量文案）。
    const undoAction = await screen.findByRole("button", { name: "撤销" });
    expect(await screen.findByText(/已删除 2 个账号/)).toBeTruthy();

    // 删除后的 reload 已发生；记录次数用于断言撤销触发的额外 reload。
    const reloadCallsAfterDelete = reloadMock.mock.calls.length;

    fireEvent.click(undoAction);

    // 撤销：逐账号恢复（scope + 账号键）。
    await waitFor(() => expect(accountRestoreMock).toHaveBeenCalledTimes(2));
    expect(accountRestoreMock).toHaveBeenCalledWith("qoder-cn", "q-1");
    expect(accountRestoreMock).toHaveBeenCalledWith("qoder-cn", "q-2");
    // 恢复后列表刷新一次。
    await waitFor(() => expect(reloadMock.mock.calls.length).toBe(reloadCallsAfterDelete + 1));

    // 原 toast 就地更新为「已恢复」。
    expect(await screen.findByText("已恢复")).toBeTruthy();
  });

  it("撤销失败时 toast 变为「撤销失败」并带原因，循环停止且不额外 reload", async () => {
    accountRestoreMock.mockRejectedValueOnce(new Error("账号已被别处恢复"));
    renderPageWithToaster();
    expect(await screen.findByText("alpha-user")).toBeTruthy();

    await confirmBatchDelete();
    const undoAction = await screen.findByRole("button", { name: "撤销" });
    const reloadCallsAfterDelete = reloadMock.mock.calls.length;

    fireEvent.click(undoAction);

    // 首个恢复失败即抛出 → 只调用一次，且不执行撤销后的 reload。
    await waitFor(() => expect(accountRestoreMock).toHaveBeenCalledTimes(1));
    expect(accountRestoreMock).toHaveBeenCalledWith("qoder-cn", "q-1");
    expect(reloadMock.mock.calls.length).toBe(reloadCallsAfterDelete);

    // 不静默：错误 toast 出现（标题 + 后端原因描述）。
    expect(await screen.findByText("撤销失败")).toBeTruthy();
    expect(screen.getByText(/账号已被别处恢复/)).toBeTruthy();
  });
});

describe("AggregateAccountsPage 单账号删除撤销（卡片菜单 → 确认 Dialog）", () => {
  it("卡片菜单删除 → 单账号确认 Dialog → toast「已删除，可撤销」→ 撤销仅恢复该账号并 reload，toast 变「已恢复」", async () => {
    // 单账号：覆盖 beforeEach 的两账号默认数据，与批量路径区分。
    useAggregateAccountsMock.mockReturnValue({
      accounts: [makeAggregateQoder({ uid: "q-1", name: "alpha-user" })],
      failed: new Set<Scope>(),
      loading: false,
      pending: false,
      reload: reloadMock,
    });
    renderPageWithToaster();
    expect(await screen.findByText("alpha-user")).toBeTruthy();

    // 卡片「更多操作」菜单 → 「删除账号」（Radix 菜单由 pointerdown 打开）。
    clickRadixTrigger(screen.getByRole("button", { name: "alpha-user 的更多操作" }));
    await screen.findByRole("menu");
    fireEvent.click(screen.getByRole("menuitem", { name: "删除账号" }));

    // 单账号确认 Dialog：标题 + 含账号名的正文（区别于批量「选中的 N 个账号」）。
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByRole("heading", { name: "删除账号" })).toBeTruthy();
    expect(within(dialog).getByText(/确定删除「alpha-user」/)).toBeTruthy();
    expect(within(dialog).queryByText(/确定删除选中的/)).toBeNull();

    // 确认删除：仅调用一次 qoderDeleteAccount(scope, key)。
    fireEvent.click(within(dialog).getByRole("button", { name: "删除" }));
    await waitFor(() => expect(qoderDeleteMock).toHaveBeenCalledTimes(1));
    expect(qoderDeleteMock).toHaveBeenCalledWith("qoder-cn", "q-1");

    // 单账号删除 toast（标题是 undo.deletedTitle，描述为账号名；非批量文案）。
    const undoAction = await screen.findByRole("button", { name: "撤销" });
    const toastEl = undoAction.closest("[data-sonner-toast]");
    expect(toastEl?.textContent).toContain("已删除，可撤销");
    expect(toastEl?.textContent).toContain("alpha-user");
    expect(screen.queryByText(/已删除 2 个账号/)).toBeNull();

    // 删除后的 reload 已发生；记录次数用于断言撤销触发的额外 reload。
    const reloadCallsAfterDelete = reloadMock.mock.calls.length;

    // 点「撤销」：只恢复这一个账号，随后 reload 一次；原 toast 就地变「已恢复」。
    fireEvent.click(undoAction);
    await waitFor(() => expect(accountRestoreMock).toHaveBeenCalledTimes(1));
    expect(accountRestoreMock).toHaveBeenCalledWith("qoder-cn", "q-1");
    await waitFor(() => expect(reloadMock.mock.calls.length).toBe(reloadCallsAfterDelete + 1));
    expect(await screen.findByText("已恢复")).toBeTruthy();
  });
});
