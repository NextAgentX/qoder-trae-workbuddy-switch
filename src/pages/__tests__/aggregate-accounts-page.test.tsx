// @vitest-environment jsdom
/**
 * 聚合账号页（AggregateAccountsPage）页面级行为测试（WS-13）。
 *
 * 覆盖（按实际实现）：
 * 1. 加载态：useAggregateAccounts.loading=true 时渲染「正在读取 N 个作用域的账号…」。
 * 2. 空态：无账号时渲染共享 EmptyState「还没有任何账号」。
 * 3. 列表：有账号时渲染卡片标题与行勾选框（以 Qoder 平台卡片为代表，避免 WB 卡片的
 *    程序位/积分重型依赖；聚合页按 platform 分派卡片，选择逻辑与平台无关）。
 * 4. 批量选择：分组视图下点击组头「全选本组」真实按钮 → 组内卡片全部勾选 + 批量条
 *    「已选 N 个账号」；单张卡片勾选只选中该账号。
 * 5. 错误态：某作用域取数失败（failed Set 注入）且其余作用域有账号时，渲染失败虚线卡
 *    「账号列表加载失败」与「重试」按钮（重试触发 reload，reload 被 mock）。
 *
 * 说明：
 * - 聚合页没有全局工具栏「全选」复选框，批量全选的真实入口是分组头「全选本组」
 *   （count>1 才渲染，class 含 opacity-0 但仍在 DOM，fireEvent.click 可触发）。
 * - 聚合页的空态分支（accounts.length===0）会提前 return，失败作用域卡只在「有可见账号」
 *   时的分组视图里渲染，故错误用例需同时给一个正常账号 + 一个失败作用域。
 *
 * Mock 边界：
 * - `@/lib/use-aggregate-accounts` / `@/lib/use-aggregate-signals`：数据与信号层受控；
 *   signals 模块保留纯函数导出（checkinTodayOf 等），仅替换 hook。
 * - `@/lib/aggregate-visibility-pref` / `@/lib/aggregate-view-mode-pref`：固定 visible=null
 *   （全部可见）、mode="group"（启用组头全选）；保留模块内纯函数。
 * - `@/stores/accounts`：selector 驱动返回空积分快照。
 * - `@/lib/wb-program-statuses`、三个 aggregate switcher：桩掉程序位 hook 与重启确认框。
 * - `@/lib/use-qoder-web-packs`：部分 mock（保留 qoderPackKey/qoderPacksNotice 纯函数）。
 * - `@/lib/api`：网络函数统一 resolved 空对象，保留 asError/checkinCreditsOf 等纯函数。
 * - `@/components/qoder/qoder-packs-popover`：桩组件，避免卡片内 Popover 依赖。
 * - 路由 MemoryRouter；i18n 保持真实（默认 zh-CN）。
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import AggregateAccountsPage from "@/pages/AggregateAccountsPage";
import type { AggregateAccount } from "@/lib/aggregate-accounts";
import type { QoderAccountView } from "@/lib/api";
import type { Scope } from "@/lib/scope";
import { useAggregateAccounts } from "@/lib/use-aggregate-accounts";
import { useAggregateSignals } from "@/lib/use-aggregate-signals";
import { useAggregateVisible } from "@/lib/aggregate-visibility-pref";
import { useAggregateMode } from "@/lib/aggregate-view-mode-pref";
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
vi.mock("@/lib/aggregate-view-mode-pref", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/aggregate-view-mode-pref")>();
  return {
    ...actual,
    useAggregateMode: vi.fn(),
    subscribeAggregateModeStorage: vi.fn(),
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

const useAggregateAccountsMock = useAggregateAccounts as unknown as ReturnType<typeof vi.fn>;
const useAggregateSignalsMock = useAggregateSignals as unknown as ReturnType<typeof vi.fn>;
const useAggregateVisibleMock = useAggregateVisible as unknown as ReturnType<typeof vi.fn>;
const useAggregateModeMock = useAggregateMode as unknown as ReturnType<typeof vi.fn>;
const useAccountsStoreMock = useAccountsStore as unknown as ReturnType<typeof vi.fn>;
const useQoderWebPacksMock = useQoderWebPacks as unknown as ReturnType<typeof vi.fn>;
const useWbProgramStatusesMock = useWbProgramStatuses as unknown as ReturnType<typeof vi.fn>;
const wbSwitchMock = useAggregateWbSwitcher as unknown as ReturnType<typeof vi.fn>;
const traeSwitchMock = useAggregateTraeSwitcher as unknown as ReturnType<typeof vi.fn>;
const qoderSwitchMock = useAggregateQoderSwitcher as unknown as ReturnType<typeof vi.fn>;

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

beforeEach(() => {
  useAggregateAccountsMock.mockReturnValue({
    accounts: [],
    failed: new Set<Scope>(),
    loading: false,
    pending: false,
    reload: vi.fn(),
  });
  useAggregateSignalsMock.mockReturnValue({
    byScope: new Map(),
    loading: false,
    reload: vi.fn(),
  });
  useAggregateVisibleMock.mockReturnValue([null, vi.fn()]);
  useAggregateModeMock.mockReturnValue(["group", vi.fn()]);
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

describe("AggregateAccountsPage", () => {
  it("加载态：loading=true 时渲染作用域加载提示", async () => {
    useAggregateAccountsMock.mockReturnValue({
      accounts: [],
      failed: new Set<Scope>(),
      loading: true,
      pending: false,
      reload: vi.fn(),
    });
    renderPage();

    expect(await screen.findByText(/正在读取 6 个作用域/)).toBeTruthy();
  });

  it("空态：无账号时渲染「还没有任何账号」空状态", async () => {
    renderPage();

    expect(await screen.findByText("还没有任何账号")).toBeTruthy();
  });

  it("列表渲染：有账号时渲染卡片标题与行勾选框", async () => {
    useAggregateAccountsMock.mockReturnValue({
      accounts: [makeAggregateQoder({ uid: "q-1", name: "qoder-user" })],
      failed: new Set<Scope>(),
      loading: false,
      pending: false,
      reload: vi.fn(),
    });
    renderPage();

    expect(await screen.findByText("qoder-user")).toBeTruthy();
    expect(screen.getByRole("checkbox", { name: "选择 qoder-user" })).toBeTruthy();
  });

  it("批量选择：点击组头「全选本组」后组内卡片全部勾选并显示批量条", async () => {
    useAggregateAccountsMock.mockReturnValue({
      accounts: [
        makeAggregateQoder({ uid: "q-1", name: "qoder-user-1" }),
        makeAggregateQoder({ uid: "q-2", name: "qoder-user-2" }),
      ],
      failed: new Set<Scope>(),
      loading: false,
      pending: false,
      reload: vi.fn(),
    });
    renderPage();

    const cb1 = await screen.findByRole("checkbox", { name: "选择 qoder-user-1" });
    const cb2 = screen.getByRole("checkbox", { name: "选择 qoder-user-2" });
    const groupSelectAll = await screen.findByRole("button", { name: "全选本组" });

    fireEvent.click(groupSelectAll);

    await waitFor(() => expect(cb1.getAttribute("aria-checked")).toBe("true"));
    expect(cb2.getAttribute("aria-checked")).toBe("true");
    expect(screen.getByText("已选 2 个账号")).toBeTruthy();
  });

  it("批量选择：点击单张卡片勾选框只选中该账号，批量条显示已选 1 个账号", async () => {
    useAggregateAccountsMock.mockReturnValue({
      accounts: [makeAggregateQoder({ uid: "q-1", name: "qoder-user" })],
      failed: new Set<Scope>(),
      loading: false,
      pending: false,
      reload: vi.fn(),
    });
    renderPage();

    const cb = await screen.findByRole("checkbox", { name: "选择 qoder-user" });
    fireEvent.click(cb);

    await waitFor(() => expect(cb.getAttribute("aria-checked")).toBe("true"));
    expect(screen.getByText("已选 1 个账号")).toBeTruthy();
  });

  it("错误态：某作用域失败且其余有账号时渲染失败卡与「重试」按钮", async () => {
    useAggregateAccountsMock.mockReturnValue({
      accounts: [makeAggregateQoder({ uid: "q-1", name: "qoder-user" })],
      failed: new Set<Scope>(["wb-global"]),
      loading: false,
      pending: false,
      reload: vi.fn(),
    });
    renderPage();

    expect(await screen.findByText("账号列表加载失败")).toBeTruthy();
    expect(screen.getByRole("button", { name: "重试" })).toBeTruthy();
  });
});
