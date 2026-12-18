// @vitest-environment jsdom
/**
 * 聚合页「新账号提示」（Q3 方案 C，`newcomerAccounts`）端到端测试（WS-22 ②a）。
 *
 * 实现位于页面层（`AggregateAccountsPage`）：
 * - 筛选生效期间，所有不在可见集里的账号都会进入 `newcomers`（`newcomerAccounts`），
 *   页面在工具栏下方渲染提示条「N 个账号不在当前筛选中」；
 * - 「加入筛选」把这些账号**并入**可见集（不清空原有筛选），经 `visibleKeysToStore`
 *   规范化后 `setRawVisible` 写偏好；选满全集时规范化为 `null`（= 显示全部，删键）；
 * - 「忽略」只写页面本地态 `dismissedNewcomers`（本轮不再提示），**不写**可见性偏好；
 *   之后动态新增的账号仍会再次提示（已忽略的旧键被过滤）。
 *
 * 与 `aggregate-filter-panel.test.tsx` 一致：**不 mock** `@/lib/aggregate-visibility-pref`
 * （真实 `useAggregateVisible` + localStorage），视图偏好也用真实模块；其余 mock 边界
 * （数据层、store、程序位、switcher、qoder packs、api）与 WS-19b 相同。
 *
 * 「应用筛选后动态新增账号」通过可变账号数组 + `rerender` 模拟：mock 的
 * `useAggregateAccounts` 每次渲染读取最新 `accountsState`，替换引用后 `rerender`
 * 驱动页面重算 `universe` / `visible` / `newcomers`。
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import AggregateAccountsPage from "@/pages/AggregateAccountsPage";
import type { AggregateAccount } from "@/lib/aggregate-accounts";
import type { QoderAccountView } from "@/lib/api";
import type { Scope } from "@/lib/scope";
import { CORE_SCOPES } from "@/lib/scope";
import { useAggregateAccounts } from "@/lib/use-aggregate-accounts";
import { useAggregateSignals } from "@/lib/use-aggregate-signals";
import { AGGREGATE_VISIBLE_KEY, setAggregateVisible } from "@/lib/aggregate-visibility-pref";
import { setAggregateMode } from "@/lib/aggregate-view-mode-pref";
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
const useAccountsStoreMock = useAccountsStore as unknown as ReturnType<typeof vi.fn>;
const useQoderWebPacksMock = useQoderWebPacks as unknown as ReturnType<typeof vi.fn>;
const useWbProgramStatusesMock = useWbProgramStatuses as unknown as ReturnType<typeof vi.fn>;
const wbSwitchMock = useAggregateWbSwitcher as unknown as ReturnType<typeof vi.fn>;
const traeSwitchMock = useAggregateTraeSwitcher as unknown as ReturnType<typeof vi.fn>;
const qoderSwitchMock = useAggregateQoderSwitcher as unknown as ReturnType<typeof vi.fn>;

const reloadMock = vi.fn();

/** 可变账号数据源：测试在应用筛选后替换引用并 rerender，模拟「动态新增账号」。 */
let accountsState: AggregateAccount[] = [];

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

function renderPage() {
  return render(
    <MemoryRouter initialEntries={["/accounts/aggregate"]}>
      <AggregateAccountsPage />
    </MemoryRouter>,
  );
}

function setupAccounts(accounts: AggregateAccount[]) {
  accountsState = accounts;
}

/** 打开筛选浮层并返回浮层根节点。 */
async function openFilterPanel(): Promise<HTMLElement> {
  fireEvent.click(screen.getByTestId("agg-filter-btn"));
  return screen.findByRole("dialog", { name: "筛选显示范围" });
}

/** 浮层内 6 个作用域勾选框（顺序与 CORE_SCOPES 一致；「全部账号」勾选框不匹配 /切换/）。 */
function scopeCheckboxes(panel: HTMLElement): HTMLButtonElement[] {
  return within(panel)
    .getAllByRole("checkbox", { name: /切换/ })
    .map((node) => node as HTMLButtonElement);
}

/** 打开浮层 → 取消指定作用域 → 应用，等待浮层关闭与列表过滤生效。 */
async function applyExcludingScope(scope: (typeof CORE_SCOPES)[number]) {
  const panel = await openFilterPanel();
  const index = CORE_SCOPES.indexOf(scope);
  fireEvent.click(scopeCheckboxes(panel)[index]);
  await waitFor(() =>
    expect(scopeCheckboxes(panel)[index].getAttribute("aria-checked")).toBe("false"),
  );
  fireEvent.click(within(panel).getByRole("button", { name: "应用" }));
  await waitFor(() =>
    expect(screen.queryByRole("dialog", { name: "筛选显示范围" })).toBeNull(),
  );
}

beforeEach(() => {
  localStorage.clear();
  setAggregateMode("group");
  setAggregateVisible(null);
  accountsState = [];

  useAggregateAccountsMock.mockImplementation(() => ({
    accounts: accountsState,
    failed: new Set<Scope>(),
    loading: false,
    pending: false,
    reload: reloadMock,
  }));
  useAggregateSignalsMock.mockReturnValue({
    byScope: new Map(),
    loading: false,
    reload: vi.fn(),
  });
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
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("AggregateAccountsPage 新账号提示（Q3 方案 C · newcomerAccounts）", () => {
  it("应用筛选后提示条出现；动态新增不可见账号后计数增加；点「加入筛选」并入可见集并写偏好，全部卡片恢复", async () => {
    setupAccounts([
      makeAggregateQoder({ uid: "q-1", name: "alpha-user" }, "qoder-cn"),
      makeAggregateQoder({ uid: "q-2", name: "beta-user" }, "qoder-global"),
    ]);
    const utils = renderPage();
    expect(await screen.findByText("alpha-user")).toBeTruthy();

    // 取消 qoder-global（beta-user）后应用：可见集只剩 qoder-cn:q-1。
    await applyExcludingScope("qoder-global");
    expect(screen.getByText("alpha-user")).toBeTruthy();
    expect(screen.queryByText("beta-user")).toBeNull();
    expect(screen.getByText(/筛选中 · 显示 1 \/ 2/)).toBeTruthy();
    expect(JSON.parse(localStorage.getItem(AGGREGATE_VISIBLE_KEY) ?? "[]")).toEqual([
      "qoder-cn:q-1",
    ]);

    // 被筛掉的 beta-user 本身就在提示条里（实现口径：所有不在可见集的账号都算 newcomer）。
    expect(await screen.findByText(/1 个账号不在当前筛选中/)).toBeTruthy();

    // 模拟筛选生效期间动态新增 q-3（qoder-cn）：替换数据源引用并 rerender。
    accountsState = [
      makeAggregateQoder({ uid: "q-1", name: "alpha-user" }, "qoder-cn"),
      makeAggregateQoder({ uid: "q-2", name: "beta-user" }, "qoder-global"),
      makeAggregateQoder({ uid: "q-3", name: "gamma-user" }, "qoder-cn"),
    ];
    utils.rerender(
      <MemoryRouter initialEntries={["/accounts/aggregate"]}>
        <AggregateAccountsPage />
      </MemoryRouter>,
    );

    // 提示条计数随新增账号变为 2（beta-user + gamma-user）；gamma 仍不可见、卡片不渲染。
    expect(await screen.findByText(/2 个账号不在当前筛选中/)).toBeTruthy();
    expect(screen.queryByText("gamma-user")).toBeNull();

    // 点「加入筛选」：把 newcomers 并入可见集；选满全集 ⇒ 规范化为 null（删键 = 显示全部）。
    fireEvent.click(screen.getByRole("button", { name: "加入筛选" }));

    await waitFor(() =>
      expect(screen.queryByText(/个账号不在当前筛选中/)).toBeNull(),
    );
    expect(localStorage.getItem(AGGREGATE_VISIBLE_KEY)).toBeNull();
    // 三个账号全部恢复可见（含原本被筛掉的 beta 与新增的 gamma）。
    expect(await screen.findByText("alpha-user")).toBeTruthy();
    expect(screen.getByText("beta-user")).toBeTruthy();
    expect(screen.getByText("gamma-user")).toBeTruthy();
  });

  it("点「忽略」隐藏当前提示条且不写可见性偏好；忽略后动态新增的账号会再次提示", async () => {
    setupAccounts([
      makeAggregateQoder({ uid: "q-1", name: "alpha-user" }, "qoder-cn"),
      makeAggregateQoder({ uid: "q-2", name: "beta-user" }, "qoder-global"),
    ]);
    const utils = renderPage();
    expect(await screen.findByText("alpha-user")).toBeTruthy();

    await applyExcludingScope("qoder-global");
    expect(await screen.findByText(/1 个账号不在当前筛选中/)).toBeTruthy();

    // 「忽略」只写本地 dismissedNewcomers：当前提示条消失，可见性偏好保持不变。
    fireEvent.click(screen.getByRole("button", { name: "忽略" }));
    await waitFor(() =>
      expect(screen.queryByText(/个账号不在当前筛选中/)).toBeNull(),
    );
    expect(JSON.parse(localStorage.getItem(AGGREGATE_VISIBLE_KEY) ?? "[]")).toEqual([
      "qoder-cn:q-1",
    ]);

    // 动态新增 q-3：已忽略的 beta（q-2）被 dismissed 过滤，新账号 gamma（q-3）重新触发提示。
    accountsState = [
      makeAggregateQoder({ uid: "q-1", name: "alpha-user" }, "qoder-cn"),
      makeAggregateQoder({ uid: "q-2", name: "beta-user" }, "qoder-global"),
      makeAggregateQoder({ uid: "q-3", name: "gamma-user" }, "qoder-cn"),
    ];
    utils.rerender(
      <MemoryRouter initialEntries={["/accounts/aggregate"]}>
        <AggregateAccountsPage />
      </MemoryRouter>,
    );
    expect(await screen.findByText(/1 个账号不在当前筛选中/)).toBeTruthy();
    // 新账号 gamma 本身不可见（卡片不渲染），但提示条已为它重新出现。
    expect(screen.queryByText("gamma-user")).toBeNull();
  });

  it("多次「忽略」按并集累积：后续新增账号不会让先前忽略的账号重新提示", async () => {
    setupAccounts([
      makeAggregateQoder({ uid: "q-1", name: "alpha-user" }, "qoder-cn"),
      makeAggregateQoder({ uid: "q-2", name: "beta-user" }, "qoder-global"),
    ]);
    const utils = renderPage();
    expect(await screen.findByText("alpha-user")).toBeTruthy();

    await applyExcludingScope("qoder-global");
    expect(await screen.findByText(/1 个账号不在当前筛选中/)).toBeTruthy();

    // 第一次忽略：忽略 beta（q-2）。
    fireEvent.click(screen.getByRole("button", { name: "忽略" }));
    await waitFor(() =>
      expect(screen.queryByText(/个账号不在当前筛选中/)).toBeNull(),
    );

    // 动态新增 gamma（q-3）：只剩 gamma 提示；再次忽略，dismissed 应为 {q-2, q-3} 并集。
    accountsState = [
      makeAggregateQoder({ uid: "q-1", name: "alpha-user" }, "qoder-cn"),
      makeAggregateQoder({ uid: "q-2", name: "beta-user" }, "qoder-global"),
      makeAggregateQoder({ uid: "q-3", name: "gamma-user" }, "qoder-cn"),
    ];
    utils.rerender(
      <MemoryRouter initialEntries={["/accounts/aggregate"]}>
        <AggregateAccountsPage />
      </MemoryRouter>,
    );
    expect(await screen.findByText(/1 个账号不在当前筛选中/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "忽略" }));
    await waitFor(() =>
      expect(screen.queryByText(/个账号不在当前筛选中/)).toBeNull(),
    );

    // 再新增 delta（q-4）：提示计数应只有 1（仅新账号），不能把此前忽略的 beta 放出。
    accountsState = [
      makeAggregateQoder({ uid: "q-1", name: "alpha-user" }, "qoder-cn"),
      makeAggregateQoder({ uid: "q-2", name: "beta-user" }, "qoder-global"),
      makeAggregateQoder({ uid: "q-3", name: "gamma-user" }, "qoder-cn"),
      makeAggregateQoder({ uid: "q-4", name: "delta-user" }, "qoder-cn"),
    ];
    utils.rerender(
      <MemoryRouter initialEntries={["/accounts/aggregate"]}>
        <AggregateAccountsPage />
      </MemoryRouter>,
    );
    expect(await screen.findByText(/1 个账号不在当前筛选中/)).toBeTruthy();
    expect(screen.queryByText(/2 个账号不在当前筛选中/)).toBeNull();
  });
});
