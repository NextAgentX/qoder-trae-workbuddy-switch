// @vitest-environment jsdom
/**
 * 聚合账号页（AggregateAccountsPage）剩余交互测试（WS-16）。
 *
 * 与 `aggregate-accounts-page.test.tsx`（WS-13 的 6 个基础用例）互补，本文件覆盖：
 * 1. 搜索过滤：输入关键词后列表过滤 + 筛选计数；无结果时搜索空态，「清空搜索」恢复。
 * 2. 分组 / 平铺视图切换：布局（组头「全选本组」、排序计数）与按钮激活态变化，
 *    并验证 localStorage 偏好写入；挂载前预置偏好时首屏按记忆渲染。
 * 3. 批量删除确认 Dialog：选中 → 批量删除 → Dialog（批量文案）；「取消」关闭且不调删除接口；
 *    「确认」逐账号调用 `api.qoderDeleteAccount` 并触发 reload。
 * 4. 批量签到：**按实际实现**，批量条「批量签到」按钮直接调用 `batchCheckin()`，
 *    页面**没有**签到确认 Dialog（grep 全文件无 CheckinDialog / confirmCheckin）；
 *    故覆盖「点击后逐账号调用 `api.qoderCheckinClaim`」，并断言不弹 Dialog。
 * 5. 导出 Dialog（`AggregateExportDialog`）：
 *    - 工具栏单作用域：打开 → 取消关闭且不调导出；全选 → 确认调用 `api.exportAccounts(ids, scope)`；
 *    - 多作用域：下拉先选作用域，Dialog 只含该作用域账号，确认时 scope 正确；
 *    - 单账号卡片菜单「导出账号」→ 打开同一 Dialog 且仅含该账号。
 *
 * Mock 边界（与 WS-13 文件一致，除视图偏好外）：
 * - `@/lib/use-aggregate-accounts` / `@/lib/use-aggregate-signals`：数据与信号层受控；
 *   signals 保留纯函数导出，仅替换 hook。
 * - `@/lib/aggregate-visibility-pref`：固定 visible=null（全部可见）；保留模块纯函数。
 * - `@/lib/aggregate-view-mode-pref`：**不 mock**，使用真实 `useAggregateMode` + localStorage，
 *   以验证偏好持久化与挂载读取（`setAggregateMode` 用于 beforeEach 重置模块缓存）。
 * - `@/stores/accounts`：selector 驱动返回空积分快照（含 getState）。
 * - `@/lib/wb-program-statuses`、三个 aggregate switcher：桩掉程序位 hook 与重启确认框。
 * - `@/lib/use-qoder-web-packs`：部分 mock（保留纯函数）。
 * - `@/lib/api`：网络函数统一 resolved 空对象，保留 asError/isWebui 等纯函数；
 *   `isWebui()` 在 jsdom 下为 true，导出走 web Blob 分支，故桩掉 URL.createObjectURL 与
 *   锚点 click，避免 jsdom 未实现下载导致噪音。
 * - `@/components/qoder/qoder-packs-popover`：桩组件。
 * - 路由 MemoryRouter；i18n 保持真实（默认 zh-CN）。
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import AggregateAccountsPage from "@/pages/AggregateAccountsPage";
import * as api from "@/lib/api";
import type { AggregateAccount } from "@/lib/aggregate-accounts";
import type { QoderAccountView } from "@/lib/api";
import type { Scope } from "@/lib/scope";
import { useAggregateAccounts } from "@/lib/use-aggregate-accounts";
import { useAggregateSignals } from "@/lib/use-aggregate-signals";
import { useAggregateVisible } from "@/lib/aggregate-visibility-pref";
import { AGGREGATE_VIEW_MODE_KEY, setAggregateMode } from "@/lib/aggregate-view-mode-pref";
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
  return {
    ...actual,
    useAggregateSignals: vi.fn(),
  };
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
  return {
    ...actual,
    useWbProgramStatuses: vi.fn(),
  };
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

/* jsdom 未完整实现 Blob 下载链路：导出确认走 web 分支会建 ObjectURL 并点 <a download>，
   桩掉这三处，避免「Not implemented」噪音与真实导航。 */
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
const qoderCheckinClaimMock = vi.mocked(api.qoderCheckinClaim);
const exportAccountsMock = vi.mocked(api.exportAccounts);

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

function renderPage() {
  return render(
    <MemoryRouter initialEntries={["/accounts/aggregate"]}>
      <AggregateAccountsPage />
    </MemoryRouter>,
  );
}

const storeState = {
  creditMap: {},
  creditLoadingMap: {},
  status: null,
  global: { creditMap: {}, creditLoadingMap: {}, status: null },
  refreshRegionStatus: vi.fn(),
};

/** Radix DropdownMenu 触发器在 jsdom 下由 pointerdown（而非 click）打开。 */
function clickRadixTrigger(trigger: HTMLElement) {
  fireEvent.pointerDown(trigger, { button: 0, pointerType: "mouse" });
  fireEvent.mouseDown(trigger, { button: 0 });
  fireEvent.mouseUp(trigger, { button: 0 });
  fireEvent.click(trigger);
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

beforeEach(() => {
  localStorage.clear();
  // 真实视图偏好模块有模块级缓存；用公开 setter 把它确定性重置为 group。
  setAggregateMode("group");

  useAggregateAccountsMock.mockReturnValue({
    accounts: [],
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

  exportAccountsMock.mockResolvedValue({ accounts: [] } as never);
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("AggregateAccountsPage 搜索过滤", () => {
  it("输入搜索词后列表过滤并显示筛选计数，清空后恢复全部", async () => {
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
    renderPage();

    expect(await screen.findByText("alpha-user")).toBeTruthy();
    const search = screen.getByTestId("agg-search");

    fireEvent.change(search, { target: { value: "alpha" } });

    expect(await screen.findByText("alpha-user")).toBeTruthy();
    expect(screen.queryByText("beta-user")).toBeNull();
    expect(screen.getByText(/筛选中 · 显示 1 \/ 2/)).toBeTruthy();

    fireEvent.change(search, { target: { value: "" } });

    expect(await screen.findByText("beta-user")).toBeTruthy();
    expect(screen.getByText("alpha-user")).toBeTruthy();
  });

  it("无匹配关键词时显示搜索空态，点「清空搜索」恢复列表", async () => {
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
    renderPage();

    expect(await screen.findByText("alpha-user")).toBeTruthy();
    fireEvent.change(screen.getByTestId("agg-search"), { target: { value: "zzz-no-match" } });

    expect(await screen.findByText("没有匹配的账号")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "清空搜索" }));

    expect(await screen.findByText("alpha-user")).toBeTruthy();
    expect(screen.queryByText("没有匹配的账号")).toBeNull();
  });
});

describe("AggregateAccountsPage 视图模式与 localStorage 偏好", () => {
  it("默认分组视图；切到平铺后布局与按钮状态变化并写入 localStorage，切回分组恢复", async () => {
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
    renderPage();

    expect(await screen.findByText("alpha-user")).toBeTruthy();
    const groupBtn = screen.getByTestId("agg-mode-group");
    const flatBtn = screen.getByTestId("agg-mode-flat");

    expect(groupBtn.className).toContain("bg-card");
    expect(await screen.findByRole("button", { name: "全选本组" })).toBeTruthy();

    fireEvent.click(flatBtn);

    expect(localStorage.getItem(AGGREGATE_VIEW_MODE_KEY)).toBe("flat");
    await waitFor(() => expect(flatBtn.className).toContain("bg-card"));
    expect(screen.queryByRole("button", { name: "全选本组" })).toBeNull();
    expect(await screen.findByText(/按紧迫度排序/)).toBeTruthy();

    fireEvent.click(groupBtn);

    expect(localStorage.getItem(AGGREGATE_VIEW_MODE_KEY)).toBe("group");
    expect(await screen.findByRole("button", { name: "全选本组" })).toBeTruthy();
  });

  it("挂载前 localStorage 记忆为 flat 时，首屏直接渲染平铺布局", async () => {
    localStorage.setItem(AGGREGATE_VIEW_MODE_KEY, "flat");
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
    renderPage();

    expect(await screen.findByText(/按紧迫度排序/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "全选本组" })).toBeNull();
    expect(screen.getByTestId("agg-mode-flat").className).toContain("bg-card");
  });
});

describe("AggregateAccountsPage 批量删除确认 Dialog", () => {
  function setupTwoAccounts() {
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
    renderPage();
  }

  it("选中后点批量删除弹出确认 Dialog；「取消」关闭且不调用删除接口", async () => {
    setupTwoAccounts();
    expect(await screen.findByText("alpha-user")).toBeTruthy();
    await selectAllGroupAccounts("alpha-user");

    fireEvent.click(screen.getByRole("button", { name: "删除" }));

    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByRole("heading", { name: "删除账号" })).toBeTruthy();
    expect(within(dialog).getByText(/确定删除选中的 2 个账号/)).toBeTruthy();

    fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(qoderDeleteMock).not.toHaveBeenCalled();
  });

  it("确认批量删除后逐账号调用 qoderDeleteAccount 并触发 reload", async () => {
    setupTwoAccounts();
    expect(await screen.findByText("alpha-user")).toBeTruthy();
    await selectAllGroupAccounts("alpha-user");

    fireEvent.click(screen.getByRole("button", { name: "删除" }));
    const dialog = await screen.findByRole("dialog");

    fireEvent.click(within(dialog).getByRole("button", { name: "删除" }));

    await waitFor(() => expect(qoderDeleteMock).toHaveBeenCalledTimes(2));
    expect(qoderDeleteMock).toHaveBeenCalledWith("qoder-cn", "q-1");
    expect(qoderDeleteMock).toHaveBeenCalledWith("qoder-cn", "q-2");
    expect(reloadMock).toHaveBeenCalled();
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });
});

describe("AggregateAccountsPage 批量签到（实际实现无确认 Dialog）", () => {
  it("选中后点「批量签到」直接逐账号调用 qoderCheckinClaim，且不弹确认框", async () => {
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
    renderPage();

    expect(await screen.findByText("alpha-user")).toBeTruthy();
    await selectAllGroupAccounts("alpha-user");

    fireEvent.click(screen.getByRole("button", { name: "批量签到" }));

    await waitFor(() => expect(qoderCheckinClaimMock).toHaveBeenCalledTimes(2));
    expect(qoderCheckinClaimMock).toHaveBeenCalledWith("qoder-cn", "q-1");
    expect(qoderCheckinClaimMock).toHaveBeenCalledWith("qoder-cn", "q-2");
    expect(reloadMock).toHaveBeenCalled();
    /* 实现上批量签到无确认 Dialog（按钮直接调 batchCheckin），此处固化该行为。 */
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});

describe("AggregateAccountsPage 导出 Dialog", () => {
  it("工具栏单作用域：点「导出」打开 Dialog，「取消」关闭且不调用导出接口", async () => {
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
    renderPage();

    expect(await screen.findByText("alpha-user")).toBeTruthy();
    clickRadixTrigger(screen.getByRole("button", { name: "导出" }));

    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByRole("heading", { name: "导出账号" })).toBeTruthy();
    expect(within(dialog).getByText("alpha-user")).toBeTruthy();

    fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(exportAccountsMock).not.toHaveBeenCalled();
  });

  it("工具栏单作用域：全选后确认调用 exportAccounts(ids, scope) 并关闭 Dialog", async () => {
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
    renderPage();

    expect(await screen.findByText("alpha-user")).toBeTruthy();
    clickRadixTrigger(screen.getByRole("button", { name: "导出" }));

    const dialog = await screen.findByRole("dialog");
    fireEvent.click(within(dialog).getByRole("button", { name: "全选" }));

    const confirmButton = within(dialog).getByRole("button", { name: "导出勾选账号" });
    expect((confirmButton as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(confirmButton);

    await waitFor(() => expect(exportAccountsMock).toHaveBeenCalledTimes(1));
    expect(exportAccountsMock).toHaveBeenCalledWith(["q-1", "q-2"], "qoder-cn");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("多作用域：下拉选择 qoder-global 后 Dialog 仅含该作用域账号，确认导出 scope 正确", async () => {
    useAggregateAccountsMock.mockReturnValue({
      accounts: [
        makeAggregateQoder({ uid: "q-1", name: "alpha-user" }, "qoder-cn"),
        makeAggregateQoder({ uid: "q-2", name: "beta-user" }, "qoder-global"),
      ],
      failed: new Set<Scope>(),
      loading: false,
      pending: false,
      reload: reloadMock,
    });
    renderPage();

    expect(await screen.findByText("alpha-user")).toBeTruthy();
    clickRadixTrigger(screen.getByRole("button", { name: "导出" }));

    await screen.findByRole("menu");
    const scopeItems = screen.getAllByRole("menuitem");
    const globalItem = scopeItems.find((item) => item.textContent?.includes("国际版"));
    expect(globalItem).toBeTruthy();
    fireEvent.click(globalItem as HTMLElement);

    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("beta-user")).toBeTruthy();
    expect(within(dialog).queryByText("alpha-user")).toBeNull();

    fireEvent.click(within(dialog).getByRole("button", { name: "全选" }));
    fireEvent.click(within(dialog).getByRole("button", { name: "导出勾选账号" }));

    await waitFor(() =>
      expect(exportAccountsMock).toHaveBeenCalledWith(["q-2"], "qoder-global"),
    );
  });

  it("单账号卡片菜单「导出账号」打开导出 Dialog 且仅含该账号；取消关闭", async () => {
    useAggregateAccountsMock.mockReturnValue({
      accounts: [makeAggregateQoder({ uid: "q-1", name: "alpha-user" })],
      failed: new Set<Scope>(),
      loading: false,
      pending: false,
      reload: reloadMock,
    });
    renderPage();

    expect(await screen.findByText("alpha-user")).toBeTruthy();
    clickRadixTrigger(screen.getByRole("button", { name: "alpha-user 的更多操作" }));

    await screen.findByRole("menu");
    fireEvent.click(screen.getByRole("menuitem", { name: "导出账号" }));

    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByRole("heading", { name: "导出账号" })).toBeTruthy();
    expect(within(dialog).getByRole("checkbox", { name: "alpha-user" })).toBeTruthy();

    fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(exportAccountsMock).not.toHaveBeenCalled();
  });
});
