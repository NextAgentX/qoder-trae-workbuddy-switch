// @vitest-environment jsdom
/**
 * WorkBuddy 账号页（AccountsPage）页面级行为测试（WS-13）。
 *
 * 覆盖（按实际实现）：
 * 1. 加载态：store.loading 时渲染骨架（aria-busy）；慢加载占位（useSlowLoading 受控为 true）。
 * 2. 空态：无账号 / 无当前登录 / 无错误时渲染「尚未登录」首屏空态卡（含导入出口）。
 * 3. 列表：有账号时渲染卡片昵称、脱敏邮箱与行勾选框。
 * 4. 批量选择：工具栏「全选」真实点击 → 全部卡片勾选 + 批量条「已选 N 项」；
 *    「取消全选」清空；单张卡片勾选只选中该账号。
 * 5. 错误态：store.error 时渲染 destructive Alert（标题 + 后端错误文案）。
 *
 * Mock 边界：
 * - `@/stores/accounts`：zustand store 整体替换为可控 selector hook（页面真实逻辑保留）。
 * - `@/lib/use-slow-loading`：受控返回慢加载布尔，避免等待 8s 定时器。
 * - `@/lib/api`：网络函数统一替换为 resolved 空对象，保留常量与纯函数（asError 等）。
 * - 路由：MemoryRouter 包裹，useScope / useNavigate / useSearchParams 走真实实现。
 * - i18n：useT 无 Provider 也默认 zh-CN，保持真实，断言中文用户可见文案。
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import AccountsPage from "@/pages/AccountsPage";
import { useAccountsStore } from "@/stores/accounts";
import { useSlowLoading } from "@/lib/use-slow-loading";
import type { AccountMeta } from "@/lib/types";

/* ── Mock：zustand store（selector 驱动，页面调用形态与真实 hook 一致） ── */
vi.mock("@/stores/accounts", () => ({
  useAccountsStore: vi.fn(),
  isAutoImportSuppressed: vi.fn(() => false),
  unsuppressAutoImport: vi.fn(),
}));

/* ── Mock：慢加载 hook（默认 false，用例内可 mockReturnValue(true)） ── */
vi.mock("@/lib/use-slow-loading", () => ({
  useSlowLoading: vi.fn(() => false),
}));

/* ── Mock：页脚额度卡（挂载即异步取数，空对象会让其渲染崩溃；页面行为与它无关） ── */
vi.mock("@/components/client-limits-card", () => ({
  ClientLimitsCard: () => null,
}));

/* ── Mock：api 网络层（保留常量与同步纯函数，其余函数 resolved 空对象） ── */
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

const useAccountsStoreMock = useAccountsStore as unknown as ReturnType<typeof vi.fn>;
const useSlowLoadingMock = useSlowLoading as unknown as ReturnType<typeof vi.fn>;

interface WbStoreState {
  accounts: AccountMeta[];
  status: { installed?: boolean; current?: unknown; authFile?: string } | null;
  loading: boolean;
  error: string | null;
  creditMap: Record<string, unknown>;
  creditLoadingMap: Record<string, unknown>;
  refreshingCredits: Record<string, unknown>;
  global: WbStoreState;
  fetchAllRegions: ReturnType<typeof vi.fn>;
  reconcileAccounts: ReturnType<typeof vi.fn>;
  refreshRegionStatus: ReturnType<typeof vi.fn>;
  deleteAccount: ReturnType<typeof vi.fn>;
  ensureCredits: ReturnType<typeof vi.fn>;
  refreshCredits: ReturnType<typeof vi.fn>;
  importLocal: ReturnType<typeof vi.fn>;
}

function makeStoreState(overrides: Partial<WbStoreState> = {}): WbStoreState {
  const cn = {
    accounts: [],
    status: null,
    loading: false,
    error: null,
    creditMap: {},
    creditLoadingMap: {},
    refreshingCredits: {},
  };
  return {
    ...cn,
    global: { ...cn },
    fetchAllRegions: vi.fn(),
    reconcileAccounts: vi.fn(),
    refreshRegionStatus: vi.fn(),
    deleteAccount: vi.fn(),
    ensureCredits: vi.fn(),
    refreshCredits: vi.fn(),
    importLocal: vi.fn(),
    ...overrides,
  } as WbStoreState;
}

let mockState: WbStoreState = makeStoreState();

function makeAccount(overrides: Partial<AccountMeta> = {}): AccountMeta {
  return {
    id: "a-1",
    uid: "uid-1",
    email: "jacky@example.com",
    nickname: "Jacky",
    enterpriseName: null,
    expiresAt: null,
    refreshExpiresAt: null,
    refreshedAt: null,
    createdAt: null,
    needsRelogin: false,
    needsReloginReason: null,
    ...overrides,
  };
}

function renderPage() {
  return render(
    <MemoryRouter initialEntries={["/accounts"]}>
      <AccountsPage />
    </MemoryRouter>,
  );
}

beforeEach(() => {
  mockState = makeStoreState();
  useAccountsStoreMock.mockImplementation((selector: (state: WbStoreState) => unknown) =>
    selector(mockState),
  );
  (useAccountsStoreMock as unknown as { getState: () => WbStoreState }).getState = () =>
    mockState;
  useSlowLoadingMock.mockReturnValue(false);
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("AccountsPage 加载态", () => {
  it("loading 时渲染骨架（aria-busy），不渲染账号卡片", () => {
    mockState = makeStoreState({ loading: true });
    renderPage();

    expect(document.querySelector('[aria-busy="true"]')).toBeTruthy();
    expect(screen.queryByRole("heading", { name: "Jacky" })).toBeNull();
  });

  it("慢加载（useSlowLoading=true）时显示慢加载提示", () => {
    mockState = makeStoreState({ loading: true });
    useSlowLoadingMock.mockReturnValue(true);
    renderPage();

    expect(screen.getByText("仍在加载 · 比平时慢")).toBeTruthy();
  });
});

describe("AccountsPage 空态", () => {
  it("无账号且无错误时显示已安装未登录空态卡与「从客户端导入」出口", () => {
    mockState = makeStoreState({ status: { installed: true } });
    renderPage();

    expect(screen.getByRole("heading", { name: /尚未登录/ })).toBeTruthy();
    expect(screen.getByRole("button", { name: "从客户端导入" })).toBeTruthy();
  });
});

describe("AccountsPage 列表渲染", () => {
  it("有账号时渲染卡片昵称、脱敏邮箱与行勾选框", () => {
    mockState = makeStoreState({
      accounts: [makeAccount()],
      status: { installed: true },
    });
    renderPage();

    expect(screen.getByRole("heading", { name: "Jacky" })).toBeTruthy();
    expect(screen.getByText("j****@example.com")).toBeTruthy();
    expect(screen.getByRole("checkbox", { name: "选择账号 Jacky" })).toBeTruthy();
  });
});

describe("AccountsPage 批量选择", () => {
  const accounts = [
    makeAccount({ id: "a-1", nickname: "Jacky", email: "jacky@example.com" }),
    makeAccount({ id: "a-2", nickname: "Rose", email: "rose@example.com" }),
  ];

  it("点击工具栏「全选」后所有卡片勾选并显示批量条；「取消全选」清空", async () => {
    mockState = makeStoreState({ accounts, status: { installed: true } });
    renderPage();

    fireEvent.click(screen.getByRole("button", { name: "全选" }));

    await waitFor(() =>
      expect(
        screen.getByRole("checkbox", { name: "选择账号 Jacky" }).getAttribute("aria-checked"),
      ).toBe("true"),
    );
    expect(
      screen.getByRole("checkbox", { name: "选择账号 Rose" }).getAttribute("aria-checked"),
    ).toBe("true");
    expect(screen.getByText("已选 2 项")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "取消全选" }));

    await waitFor(() =>
      expect(
        screen.getByRole("checkbox", { name: "选择账号 Jacky" }).getAttribute("aria-checked"),
      ).toBe("false"),
    );
    expect(screen.queryByText("已选 2 项")).toBeNull();
  });

  it("点击单张卡片勾选框只选中该账号，批量条显示已选 1 项", () => {
    mockState = makeStoreState({ accounts, status: { installed: true } });
    renderPage();

    fireEvent.click(screen.getByRole("checkbox", { name: "选择账号 Jacky" }));

    expect(
      screen.getByRole("checkbox", { name: "选择账号 Jacky" }).getAttribute("aria-checked"),
    ).toBe("true");
    expect(
      screen.getByRole("checkbox", { name: "选择账号 Rose" }).getAttribute("aria-checked"),
    ).toBe("false");
    expect(screen.getByText("已选 1 项")).toBeTruthy();
  });
});

describe("AccountsPage 错误态", () => {
  it("store.error 时渲染错误 Alert 标题与后端错误文案", () => {
    mockState = makeStoreState({ error: "模拟加载失败详情" });
    renderPage();

    expect(screen.getByRole("alert")).toBeTruthy();
    expect(screen.getByText("加载失败")).toBeTruthy();
    expect(screen.getByText("模拟加载失败详情")).toBeTruthy();
  });
});
