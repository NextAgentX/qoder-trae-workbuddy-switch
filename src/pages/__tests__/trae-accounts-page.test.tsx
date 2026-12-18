// @vitest-environment jsdom
/**
 * Trae 账号页（TraeAccountsPage）页面级行为测试（WS-13）。
 *
 * 覆盖（按实际实现）：
 * 1. 加载态：useCachedResource.loading 时渲染骨架（aria-busy）；slow 时显示慢加载提示。
 * 2. 空态：无账号时渲染「还没有 Trae 账号」空态卡（含 OAuth / 重新检测出口）。
 * 3. 列表：有账号时渲染卡片标题、UID 行与行勾选框。
 * 4. 批量选择：工具栏「全选」真实点击 → 全部卡片勾选 + 批量条「已选 N 项」；
 *    「取消全选」清空；单张卡片勾选只选中该账号。
 * 5. 错误态：有账号快照且 error 非空时渲染 destructive Alert（标题 + 后端错误文案）。
 *    注：账号为空时首屏空态卡会整块替换 notices（含错误 Alert），故错误态用「有旧快照 + error」触发。
 *
 * Mock 边界：
 * - `@/lib/use-cached-resource`：按 key 返回受控资源（accounts / settings / schedule）。
 * - `@/lib/use-trae-variant`：固定 cn 区域。
 * - `@/lib/use-auto-refresh`：禁用可见性自动刷新副作用。
 * - `@/lib/api`：网络函数统一 resolved 空对象，保留常量与纯函数。
 * - 路由 MemoryRouter；i18n 保持真实（默认 zh-CN）。
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import TraeAccountsPage from "@/pages/TraeAccountsPage";
import { useCachedResource } from "@/lib/use-cached-resource";
import { useTraeVariant } from "@/lib/use-trae-variant";
import { useAutoRefreshWhenVisible } from "@/lib/use-auto-refresh";
import type { TraeAccount } from "@/lib/trae-types";

vi.mock("@/lib/use-cached-resource", () => ({
  useCachedResource: vi.fn(),
}));
vi.mock("@/lib/use-trae-variant", () => ({
  useTraeVariant: vi.fn(() => ["cn", vi.fn()]),
}));
vi.mock("@/lib/use-auto-refresh", () => ({
  useAutoRefreshWhenVisible: vi.fn(),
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

const useCachedResourceMock = useCachedResource as unknown as ReturnType<typeof vi.fn>;
const useTraeVariantMock = useTraeVariant as unknown as ReturnType<typeof vi.fn>;
const useAutoRefreshMock = useAutoRefreshWhenVisible as unknown as ReturnType<typeof vi.fn>;

interface ResourceMock {
  data: unknown;
  loading: boolean;
  slow: boolean;
  error: string | null;
  at: number;
  refresh: ReturnType<typeof vi.fn>;
  revalidate: ReturnType<typeof vi.fn>;
  patch: ReturnType<typeof vi.fn>;
}

function emptyResource(): ResourceMock {
  return {
    data: null,
    loading: false,
    slow: false,
    error: null,
    at: 0,
    refresh: vi.fn(),
    revalidate: vi.fn(),
    patch: vi.fn(),
  };
}

let accountsResource: ResourceMock = emptyResource();

function makeAccount(overrides: Partial<TraeAccount> = {}): TraeAccount {
  return {
    userId: "u-1",
    name: "用户48465672787",
    groupId: null,
    jwt: "jwt-token",
    jwtExpHours: 12,
    jwtExpTimestamp: Math.floor(Date.now() / 1000) + 3600,
    jwtStatus: "ok",
    checkedToday: false,
    credits: 100,
    remainingCredits: 100,
    creditsExpireAt: null,
    creditPackages: [],
    deviceIdMasked: null,
    cooldownType: null,
    cooldownUntil: null,
    cooldownReason: null,
    cooldownSince: null,
    hasRefreshToken: true,
    deviceBound: true,
    jwtAutoRefresh: true,
    addedAt: null,
    updatedAt: null,
    remark: null,
    ...overrides,
  };
}

function makeSnapshot(accounts: TraeAccount[] = [], overrides: Record<string, unknown> = {}) {
  return {
    overview: { accounts, groups: [] },
    credits: { packages: {} },
    variantStatuses: [
      {
        variant: "cn",
        installed: true,
        dataDir: "C:\\Trae CN",
        dataDirExists: true,
        storageJsonExists: true,
        programs: [],
      },
    ],
    logins: {},
    ...overrides,
  };
}

function renderPage() {
  return render(
    <MemoryRouter initialEntries={["/trae/accounts"]}>
      <TraeAccountsPage />
    </MemoryRouter>,
  );
}

beforeEach(() => {
  accountsResource = emptyResource();
  useCachedResourceMock.mockImplementation((key: string) => {
    if (typeof key === "string" && key.startsWith("trae:accounts:")) return accountsResource;
    return emptyResource();
  });
  useTraeVariantMock.mockReturnValue(["cn", vi.fn()]);
  useAutoRefreshMock.mockImplementation(() => undefined);
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("TraeAccountsPage 加载态", () => {
  it("loading 时渲染骨架（aria-busy），不渲染账号卡片", () => {
    accountsResource = { ...emptyResource(), loading: true };
    renderPage();

    expect(document.querySelector('[aria-busy="true"]')).toBeTruthy();
    expect(screen.queryByRole("heading", { name: "用户48465672787" })).toBeNull();
  });

  it("slow 时显示慢加载提示", () => {
    accountsResource = { ...emptyResource(), loading: true, slow: true };
    renderPage();

    expect(screen.getByText("仍在加载 · 比平时慢")).toBeTruthy();
  });
});

describe("TraeAccountsPage 空态", () => {
  it("无账号时渲染「还没有 Trae 账号」空态卡与 OAuth 出口", () => {
    accountsResource = { ...emptyResource(), data: makeSnapshot([]) };
    renderPage();

    expect(screen.getByRole("heading", { name: "还没有 Trae 账号" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "OAuth 网页登录" })).toBeTruthy();
  });
});

describe("TraeAccountsPage 列表渲染", () => {
  it("有账号时渲染卡片标题、UID 行与行勾选框", () => {
    accountsResource = { ...emptyResource(), data: makeSnapshot([makeAccount()]) };
    renderPage();

    expect(screen.getByRole("heading", { name: "用户48465672787" })).toBeTruthy();
    expect(screen.getByText("UID · u-1")).toBeTruthy();
    expect(screen.getByRole("checkbox", { name: "选择账号 用户48465672787" })).toBeTruthy();
  });
});

describe("TraeAccountsPage 批量选择", () => {
  const accounts = [
    makeAccount({ userId: "u-1", name: "用户甲" }),
    makeAccount({ userId: "u-2", name: "用户乙" }),
  ];

  it("点击工具栏「全选」后所有卡片勾选并显示批量条；「取消全选」清空", async () => {
    accountsResource = { ...emptyResource(), data: makeSnapshot(accounts) };
    renderPage();

    fireEvent.click(screen.getByRole("button", { name: "全选" }));

    await waitFor(() =>
      expect(
        screen.getByRole("checkbox", { name: "选择账号 用户甲" }).getAttribute("aria-checked"),
      ).toBe("true"),
    );
    expect(
      screen.getByRole("checkbox", { name: "选择账号 用户乙" }).getAttribute("aria-checked"),
    ).toBe("true");
    expect(screen.getByText("已选 2 项")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "取消全选" }));

    await waitFor(() =>
      expect(
        screen.getByRole("checkbox", { name: "选择账号 用户甲" }).getAttribute("aria-checked"),
      ).toBe("false"),
    );
    expect(screen.queryByText("已选 2 项")).toBeNull();
  });

  it("点击单张卡片勾选框只选中该账号，批量条显示已选 1 项", () => {
    accountsResource = { ...emptyResource(), data: makeSnapshot(accounts) };
    renderPage();

    fireEvent.click(screen.getByRole("checkbox", { name: "选择账号 用户甲" }));

    expect(
      screen.getByRole("checkbox", { name: "选择账号 用户甲" }).getAttribute("aria-checked"),
    ).toBe("true");
    expect(
      screen.getByRole("checkbox", { name: "选择账号 用户乙" }).getAttribute("aria-checked"),
    ).toBe("false");
    expect(screen.getByText("已选 1 项")).toBeTruthy();
  });
});

describe("TraeAccountsPage 错误态", () => {
  it("有账号快照且 error 非空时渲染错误 Alert 标题与错误文案", () => {
    accountsResource = {
      ...emptyResource(),
      data: makeSnapshot([makeAccount()]),
      error: "模拟 Trae 加载失败",
    };
    renderPage();

    expect(screen.getByRole("alert")).toBeTruthy();
    expect(screen.getByText("无法读取 Trae 数据")).toBeTruthy();
    expect(screen.getByText("模拟 Trae 加载失败")).toBeTruthy();
  });
});
