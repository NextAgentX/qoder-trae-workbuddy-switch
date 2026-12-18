// @vitest-environment jsdom
/**
 * 聚合页筛选浮层（`AggregateFilterPanel`）交互测试（WS-19b）。
 *
 * 既有 `aggregate-accounts-page.test.tsx` / `aggregate-accounts-interactions.test.tsx`
 * 覆盖了搜索、视图、批量、导出，但**没有**覆盖筛选浮层本身。本文件挂载真实聚合页
 * （面板由页面按 `filterOpen` 条件渲染），覆盖：
 *
 * 1. 打开 / 关闭：工具栏「筛选」按钮 → 浮层（role=dialog，aria-label「筛选显示范围」），
 *    含标题、提示、「全部账号」行、底部「应用 / 取消」；「取消」关闭且不写偏好。
 * 2. 展开 / 收起：作用域行展开按钮切换 `aria-expanded`，展开后才渲染该作用域账号行。
 * 3. 作用域勾选：点作用域 Checkbox 全选 / 清空该作用域账号键；部分选中时 `aria-checked=mixed`。
 * 4. 账号行勾选与「全部账号」行全选 / 清空，底部计数随草稿变化。
 * 5. 应用生效（端到端）：取消勾选一个作用域 → 「应用」→ 浮层关闭、列表只剩勾选账号、
 *    出现「筛选中 · 显示 N / M」计数条、工具栏按钮变「筛选 · N」、localStorage 写入账号键。
 * 6. 取消不生效：改草稿后点「取消」→ 列表不变、不写 localStorage。
 * 7. 面板内搜索：只过滤浮层内账号行（不改可见性草稿）。
 * 8. 空作用域：无账号的作用域显示「未安装客户端」且其 Checkbox 禁用。
 *
 * 与 WS-16 交互测试的差异：
 * - **不 mock** `@/lib/aggregate-visibility-pref`，使用真实 `useAggregateVisible`
 *   （`useSyncExternalStore` + localStorage），这样「应用」后 `setRawVisible` 真的驱动
 *   `visible` 过滤；`beforeEach` 用公开 `setAggregateVisible(null)` 重置模块缓存。
 * - 视图偏好仍用真实模块（`setAggregateMode("group")` 复位）。
 * - 其余 mock 边界与 WS-13/WS-16 一致（数据层、store、程序位、switcher、qoder packs、api）。
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import AggregateAccountsPage from "@/pages/AggregateAccountsPage";
import type { AggregateAccount } from "@/lib/aggregate-accounts";
import type { QoderAccountView } from "@/lib/api";
import type { Scope } from "@/lib/scope";
import { CORE_SCOPES } from "@/lib/scope";
import { scopeLabel } from "@/components/scope-chip";
import { t } from "@/lib/i18n";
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
  useAggregateAccountsMock.mockReturnValue({
    accounts,
    failed: new Set<Scope>(),
    loading: false,
    pending: false,
    reload: reloadMock,
  });
}

/** 打开筛选浮层并返回浮层根节点。 */
async function openFilterPanel(): Promise<HTMLElement> {
  fireEvent.click(screen.getByTestId("agg-filter-btn"));
  return screen.findByRole("dialog", { name: "筛选显示范围" });
}

/** 浮层内 6 个作用域展开按钮（顺序与 CORE_SCOPES 一致）。 */
function scopeExpandButtons(panel: HTMLElement): HTMLElement[] {
  return within(panel)
    .getAllByRole("button", { name: /展开或收起/ })
    .map((node) => node as HTMLElement);
}

/** 浮层内 6 个作用域勾选框（顺序与 CORE_SCOPES 一致；「全部账号」勾选框不匹配 /切换/）。 */
function scopeCheckboxes(panel: HTMLElement): HTMLButtonElement[] {
  return within(panel)
    .getAllByRole("checkbox", { name: /切换/ })
    .map((node) => node as HTMLButtonElement);
}

beforeEach(() => {
  localStorage.clear();
  setAggregateMode("group");
  setAggregateVisible(null);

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

describe("AggregateFilterPanel 打开/关闭", () => {
  it("点工具栏「筛选」打开浮层，含标题/提示/全部行/应用取消；点「取消」关闭", async () => {
    setupAccounts([makeAggregateQoder({ uid: "q-1", name: "alpha-user" })]);
    renderPage();
    expect(await screen.findByText("alpha-user")).toBeTruthy();

    const filterBtn = screen.getByTestId("agg-filter-btn");
    expect(filterBtn.getAttribute("aria-expanded")).toBe("false");

    const panel = await openFilterPanel();
    expect(filterBtn.getAttribute("aria-expanded")).toBe("true");
    expect(within(panel).getByText("筛选显示范围")).toBeTruthy();
    expect(within(panel).getByText(/只改变这一屏显示哪些卡片/)).toBeTruthy();
    // 「全部账号」行按钮的可访问名还含勾选框 aria-label 与计数，故用正则。
    expect(within(panel).getByRole("button", { name: /全部账号/ })).toBeTruthy();
    expect(within(panel).getByRole("button", { name: "应用" })).toBeTruthy();
    expect(within(panel).getByRole("button", { name: "取消" })).toBeTruthy();

    fireEvent.click(within(panel).getByRole("button", { name: "取消" }));
    await waitFor(() =>
      expect(screen.queryByRole("dialog", { name: "筛选显示范围" })).toBeNull(),
    );
    expect(filterBtn.getAttribute("aria-expanded")).toBe("false");
  });
});

describe("AggregateFilterPanel 展开/收起", () => {
  it("点作用域展开按钮切换 aria-expanded，展开后才显示该作用域账号行", async () => {
    setupAccounts([
      makeAggregateQoder({ uid: "q-1", name: "alpha-user" }, "qoder-cn"),
      makeAggregateQoder({ uid: "q-2", name: "beta-user" }, "qoder-global"),
    ]);
    renderPage();
    expect(await screen.findByText("alpha-user")).toBeTruthy();

    const panel = await openFilterPanel();
    const expandButtons = scopeExpandButtons(panel);
    const qoderCnIndex = CORE_SCOPES.indexOf("qoder-cn");
    const qoderCnExpand = expandButtons[qoderCnIndex];

    expect(qoderCnExpand.getAttribute("aria-expanded")).toBe("false");
    // 收起时浮层内没有账号行（页面卡片在浮层之外，用 within 限定）。
    expect(within(panel).queryByText("alpha-user")).toBeNull();

    fireEvent.click(qoderCnExpand);
    await waitFor(() => expect(qoderCnExpand.getAttribute("aria-expanded")).toBe("true"));
    expect(await within(panel).findByText("alpha-user")).toBeTruthy();

    fireEvent.click(qoderCnExpand);
    await waitFor(() => expect(qoderCnExpand.getAttribute("aria-expanded")).toBe("false"));
    expect(within(panel).queryByText("alpha-user")).toBeNull();
  });
});

describe("AggregateFilterPanel 作用域勾选与半选态", () => {
  it("点作用域 Checkbox 全选/清空该作用域；部分选中时 aria-checked=mixed", async () => {
    setupAccounts([
      makeAggregateQoder({ uid: "q-1", name: "alpha-user" }, "qoder-cn"),
      makeAggregateQoder({ uid: "q-3", name: "gamma-user" }, "qoder-cn"),
      makeAggregateQoder({ uid: "q-2", name: "beta-user" }, "qoder-global"),
    ]);
    renderPage();
    expect(await screen.findByText("alpha-user")).toBeTruthy();

    const panel = await openFilterPanel();
    const checkboxes = scopeCheckboxes(panel);
    const qoderCnIndex = CORE_SCOPES.indexOf("qoder-cn");
    const qoderCnCheckbox = checkboxes[qoderCnIndex];

    // 初始草稿 = 全部账号，qoder-cn 为全选。
    expect(qoderCnCheckbox.getAttribute("aria-checked")).toBe("true");

    // 取消整个 qoder-cn 作用域。
    fireEvent.click(qoderCnCheckbox);
    await waitFor(() => expect(qoderCnCheckbox.getAttribute("aria-checked")).toBe("false"));
    expect(within(panel).getByText(/0 \/ 2 已选/)).toBeTruthy();

    // 重新勾选整个作用域。
    fireEvent.click(qoderCnCheckbox);
    await waitFor(() => expect(qoderCnCheckbox.getAttribute("aria-checked")).toBe("true"));

    // 展开后只取消其中一个账号 → 作用域进入半选（mixed）。
    const qoderCnExpand = scopeExpandButtons(panel)[qoderCnIndex];
    fireEvent.click(qoderCnExpand);
    await within(panel).findByText("alpha-user");
    fireEvent.click(within(panel).getByText("alpha-user"));
    await waitFor(() => expect(qoderCnCheckbox.getAttribute("aria-checked")).toBe("mixed"));
  });
});

describe("AggregateFilterPanel 账号行与全部账号", () => {
  it("勾选/取消单个账号后底部计数变化；「全部账号」行全选与清空", async () => {
    setupAccounts([
      makeAggregateQoder({ uid: "q-1", name: "alpha-user" }, "qoder-cn"),
      makeAggregateQoder({ uid: "q-3", name: "gamma-user" }, "qoder-cn"),
      makeAggregateQoder({ uid: "q-2", name: "beta-user" }, "qoder-global"),
    ]);
    renderPage();
    expect(await screen.findByText("alpha-user")).toBeTruthy();

    const panel = await openFilterPanel();
    const qoderCnIndex = CORE_SCOPES.indexOf("qoder-cn");
    fireEvent.click(scopeExpandButtons(panel)[qoderCnIndex]);
    await within(panel).findByText("alpha-user");

    // 取消 alpha：草稿 3 → 2，底部计数「已选 2 / 3」。
    fireEvent.click(within(panel).getByText("alpha-user"));
    expect(await within(panel).findByText(/已选 2 \/ 3/)).toBeTruthy();

    // 点「全部账号」行：草稿未满 → 全选 3 个。
    fireEvent.click(within(panel).getByText("全部账号"));
    expect(await within(panel).findByText(/已选 3 \/ 3/)).toBeTruthy();

    // 再点一次：已满 → 清空 0 个。
    fireEvent.click(within(panel).getByText("全部账号"));
    expect(await within(panel).findByText(/已选 0 \/ 3/)).toBeTruthy();
  });
});

describe("AggregateFilterPanel 应用生效（端到端）", () => {
  it("取消勾选 qoder-global 后应用：列表过滤、计数条与按钮计数更新、localStorage 写入", async () => {
    setupAccounts([
      makeAggregateQoder({ uid: "q-1", name: "alpha-user" }, "qoder-cn"),
      makeAggregateQoder({ uid: "q-3", name: "gamma-user" }, "qoder-cn"),
      makeAggregateQoder({ uid: "q-2", name: "beta-user" }, "qoder-global"),
    ]);
    renderPage();
    expect(await screen.findByText("alpha-user")).toBeTruthy();
    expect(screen.getByText("beta-user")).toBeTruthy();

    const panel = await openFilterPanel();
    const qoderGlobalIndex = CORE_SCOPES.indexOf("qoder-global");
    fireEvent.click(scopeCheckboxes(panel)[qoderGlobalIndex]);
    await waitFor(() =>
      expect(scopeCheckboxes(panel)[qoderGlobalIndex].getAttribute("aria-checked")).toBe("false"),
    );

    fireEvent.click(within(panel).getByRole("button", { name: "应用" }));

    // 浮层关闭。
    await waitFor(() =>
      expect(screen.queryByRole("dialog", { name: "筛选显示范围" })).toBeNull(),
    );

    // 列表只剩 qoder-cn 两个账号。
    expect(await screen.findByText("alpha-user")).toBeTruthy();
    expect(screen.getByText("gamma-user")).toBeTruthy();
    expect(screen.queryByText("beta-user")).toBeNull();

    // 筛选计数条 + 工具栏按钮计数。
    expect(screen.getByText(/筛选中 · 显示 2 \/ 3/)).toBeTruthy();
    expect(screen.getByTestId("agg-filter-btn").textContent).toContain("筛选 · 2");

    // 偏好写入 localStorage（账号键数组，不含被取消的 qoder-global 键）。
    const stored = JSON.parse(localStorage.getItem(AGGREGATE_VISIBLE_KEY) ?? "[]") as string[];
    expect(stored).toContain("qoder-cn:q-1");
    expect(stored).toContain("qoder-cn:q-3");
    expect(stored).not.toContain("qoder-global:q-2");
  });

  it("改草稿后点「取消」：列表不变且不写 localStorage", async () => {
    setupAccounts([
      makeAggregateQoder({ uid: "q-1", name: "alpha-user" }, "qoder-cn"),
      makeAggregateQoder({ uid: "q-2", name: "beta-user" }, "qoder-global"),
    ]);
    renderPage();
    expect(await screen.findByText("alpha-user")).toBeTruthy();

    const panel = await openFilterPanel();
    const qoderGlobalIndex = CORE_SCOPES.indexOf("qoder-global");
    fireEvent.click(scopeCheckboxes(panel)[qoderGlobalIndex]);

    fireEvent.click(within(panel).getByRole("button", { name: "取消" }));
    await waitFor(() =>
      expect(screen.queryByRole("dialog", { name: "筛选显示范围" })).toBeNull(),
    );

    // 两个账号仍在列表。
    expect(screen.getByText("alpha-user")).toBeTruthy();
    expect(screen.getByText("beta-user")).toBeTruthy();
    expect(localStorage.getItem(AGGREGATE_VISIBLE_KEY)).toBeNull();
  });
});

describe("AggregateFilterPanel 面板内搜索与空态", () => {
  it("面板内搜索只过滤浮层账号行（按账号名），不改草稿", async () => {
    setupAccounts([
      makeAggregateQoder({ uid: "q-1", name: "alpha-user" }, "qoder-cn"),
      makeAggregateQoder({ uid: "q-3", name: "gamma-user" }, "qoder-cn"),
    ]);
    renderPage();
    expect(await screen.findByText("alpha-user")).toBeTruthy();

    const panel = await openFilterPanel();
    const qoderCnIndex = CORE_SCOPES.indexOf("qoder-cn");
    fireEvent.click(scopeExpandButtons(panel)[qoderCnIndex]);
    await within(panel).findByText("alpha-user");

    const panelSearch = within(panel).getByLabelText("在全部作用域里筛选账号");
    fireEvent.change(panelSearch, { target: { value: "gamma" } });

    expect(await within(panel).findByText("gamma-user")).toBeTruthy();
    expect(within(panel).queryByText("alpha-user")).toBeNull();
  });

  it("无账号作用域显示「未安装客户端」且其 Checkbox 禁用", async () => {
    setupAccounts([makeAggregateQoder({ uid: "q-1", name: "alpha-user" }, "qoder-cn")]);
    renderPage();
    expect(await screen.findByText("alpha-user")).toBeTruthy();

    const panel = await openFilterPanel();
    // wb-cn / wb-global / trae-cn / trae-global 四个空作用域。
    expect(within(panel).getAllByText("未安装客户端").length).toBeGreaterThanOrEqual(1);
    const checkboxes = scopeCheckboxes(panel);
    const wbCnIndex = CORE_SCOPES.indexOf("wb-cn");
    expect(checkboxes[wbCnIndex].disabled).toBe(true);
  });
});

describe("AggregateFilterPanel DOM 合法性（无 nested <button>）", () => {
  it("展开账号行后 console.error 无 nested <button> 警告；Checkbox 与文本按钮为兄弟且均可切换", async () => {
    // 警告在 render/commit 阶段打印，必须在 render 前装好 spy。
    const errorSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    try {
      setupAccounts([
        makeAggregateQoder({ uid: "q-1", name: "alpha-user" }, "qoder-cn"),
        makeAggregateQoder({ uid: "q-2", name: "beta-user" }, "qoder-global"),
      ]);
      renderPage();
      expect(await screen.findByText("alpha-user")).toBeTruthy();

      const panel = await openFilterPanel();
      const qoderCnIndex = CORE_SCOPES.indexOf("qoder-cn");
      fireEvent.click(scopeExpandButtons(panel)[qoderCnIndex]);
      await within(panel).findByText("alpha-user");

      // 浮层内任何位置都不应出现 button 嵌套 button（修复前「全部账号」行与账号行都有）。
      expect(panel.querySelector("button button")).toBeNull();

      // 「全部账号」行：真实 Checkbox（role=checkbox）与独立文本按钮都可达。
      const allCheckbox = within(panel).getByRole("checkbox", { name: "全部账号" });
      expect(allCheckbox.getAttribute("aria-checked")).toBe("true");
      const allLabelButton = within(panel).getByRole("button", { name: /全部账号/ });
      expect(allLabelButton).toBeTruthy();
      expect(allCheckbox.parentElement).toBe(allLabelButton.parentElement);

      // 账号行：Checkbox 与文本按钮是兄弟节点（不是嵌套）。
      const accountCheckbox = within(panel).getByRole("checkbox", { name: "alpha-user" });
      const accountLabelButton = within(panel).getByRole("button", { name: "alpha-user" });
      expect(accountCheckbox.parentElement).toBe(accountLabelButton.parentElement);

      // 点文本按钮只切换一次（若外层仍嵌套 button，冒泡会双触发，状态会回到原值）。
      fireEvent.click(accountLabelButton);
      await waitFor(() => expect(accountCheckbox.getAttribute("aria-checked")).toBe("false"));
      // 点 Checkbox 自身命中区切回，同样只触发一次。
      fireEvent.click(accountCheckbox);
      await waitFor(() => expect(accountCheckbox.getAttribute("aria-checked")).toBe("true"));

      // React DOM 不再打印 nested <button> 警告。
      const nestedWarnings = errorSpy.mock.calls.filter((call) =>
        call.some(
          (arg) =>
            typeof arg === "string" &&
            /nested <button>|cannot appear as a descendant of <button>/i.test(arg),
        ),
      );
      expect(nestedWarnings).toHaveLength(0);
    } finally {
      errorSpy.mockRestore();
    }
  });
});

describe("AggregateFilterPanel 面板内搜索作用域名（scopeMatched）", () => {
  it("输入作用域名命中时保留该组及其账号（即使账号名不匹配），其余组隐藏", async () => {
    setupAccounts([
      makeAggregateQoder({ uid: "q-1", name: "alpha-user" }, "qoder-cn"),
      makeAggregateQoder({ uid: "q-2", name: "beta-user" }, "qoder-global"),
    ]);
    renderPage();
    expect(await screen.findByText("alpha-user")).toBeTruthy();

    const panel = await openFilterPanel();
    const qoderGlobalLabel = scopeLabel(t, "qoder-global" as Scope);
    const panelSearch = within(panel).getByLabelText("在全部作用域里筛选账号");
    fireEvent.change(panelSearch, { target: { value: qoderGlobalLabel } });

    // 只有 qoder-global 一组保留（其作用域展开按钮存在，且 aria-label 含该作用域名）。
    const expandButtons = within(panel).getAllByRole("button", { name: /展开或收起/ });
    expect(expandButtons).toHaveLength(1);
    expect(expandButtons[0].getAttribute("aria-label")).toContain(qoderGlobalLabel);

    // 展开后该组账号保留：beta-user 名字不含作用域名，仍因 scopeMatched 被保留。
    fireEvent.click(expandButtons[0]);
    expect(await within(panel).findByText("beta-user")).toBeTruthy();
    // qoder-cn 组未命中作用域名且账号名也不匹配 ⇒ 整组隐藏，alpha-user 不在浮层内。
    expect(within(panel).queryByText("alpha-user")).toBeNull();
  });

  it("搜索无任何作用域/账号匹配时整组隐藏（不渲染作用域行），「全部账号」行保留", async () => {
    setupAccounts([
      makeAggregateQoder({ uid: "q-1", name: "alpha-user" }, "qoder-cn"),
      makeAggregateQoder({ uid: "q-2", name: "beta-user" }, "qoder-global"),
    ]);
    renderPage();
    expect(await screen.findByText("alpha-user")).toBeTruthy();

    const panel = await openFilterPanel();
    const panelSearch = within(panel).getByLabelText("在全部作用域里筛选账号");
    fireEvent.change(panelSearch, { target: { value: "zzz-no-such-scope-or-account" } });

    // 6 个作用域组在 `q && !scopeMatched && visibleItems.length===0` 分支全部 return null。
    expect(within(panel).queryAllByRole("button", { name: /展开或收起/ })).toHaveLength(0);
    expect(within(panel).queryByText("alpha-user")).toBeNull();
    expect(within(panel).queryByText("beta-user")).toBeNull();
    // 「全部账号」行在 CORE_SCOPES map 之外，是全局操作，不随面板搜索隐藏。
    expect(within(panel).getByRole("button", { name: /全部账号/ })).toBeTruthy();
  });
});
