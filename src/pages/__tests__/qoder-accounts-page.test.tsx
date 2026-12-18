// @vitest-environment jsdom
/**
 * Qoder 账号页（QoderAccountsPage）页面级行为测试（WS-13）。
 *
 * 覆盖（按实际实现）：
 * 1. 加载态：accounts===null 时渲染骨架（aria-busy）。本页未接 useSlowLoading，无慢加载占位。
 * 2. 空态：reload 成功但无账号时渲染「这个区域还没有 Qoder 账号」空态卡（含「添加账号」出口）。
 * 3. 列表：有账号时渲染卡片标题、UID 行与行勾选框。
 * 4. 批量选择：工具栏「全选」真实点击 → 全部卡片勾选 + 批量条「已选 N 项」；
 *    「取消全选」清空；单张卡片勾选只选中该账号。
 * 5. 错误态：首屏 reload 失败时，QoderEmptyCard 内联展示后端错误文案与「重新检测」按钮。
 *    注：列表内 destructive Alert（error && rows.length>0）需「先成功后失败」的二次 reload，
 *    页面列表工具栏未暴露手动 reload 入口，故该 Alert 不在本文件触发，仅覆盖可达的首屏失败态。
 *
 * Mock 边界：
 * - `@/lib/api`：网络函数统一 resolved 空对象，用例内按需 mockResolvedValue/mockRejectedValue；
 *   保留 asError 等纯函数（错误文案经 api.asError 归一）。
 * - `@/lib/use-scope`：固定 cn；`@/lib/use-qoder-web-packs`：空包控制器；
 *   `@/lib/credit-refresh-pref`：关闭自动刷新；`@/lib/use-auto-refresh`：禁用副作用。
 * - `@/components/qoder/qoder-packs-popover`：桩组件，避免卡片内 Popover 依赖。
 * - 路由 MemoryRouter；i18n 保持真实（默认 zh-CN）。
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import QoderAccountsPage from "@/pages/QoderAccountsPage";
import * as api from "@/lib/api";
import { useScope } from "@/lib/use-scope";
import { useQoderWebPacks } from "@/lib/use-qoder-web-packs";
import { useCreditRefreshPref } from "@/lib/credit-refresh-pref";
import { useAutoRefreshWhenVisible } from "@/lib/use-auto-refresh";
import type { QoderAccountView } from "@/lib/api";

vi.mock("@/lib/use-scope", () => ({
  useScope: vi.fn(() => ["cn", vi.fn()]),
}));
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
vi.mock("@/lib/credit-refresh-pref", () => ({
  useCreditRefreshPref: vi.fn((selector: (s: { upstreamAutoRefresh: boolean }) => unknown) =>
    selector({ upstreamAutoRefresh: false }),
  ),
}));
vi.mock("@/lib/use-auto-refresh", () => ({
  useAutoRefreshWhenVisible: vi.fn(),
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

const useScopeMock = useScope as unknown as ReturnType<typeof vi.fn>;
const useQoderWebPacksMock = useQoderWebPacks as unknown as ReturnType<typeof vi.fn>;
const useCreditRefreshPrefMock = useCreditRefreshPref as unknown as ReturnType<typeof vi.fn>;
const useAutoRefreshMock = useAutoRefreshWhenVisible as unknown as ReturnType<typeof vi.fn>;

function makeAccount(overrides: Partial<QoderAccountView> = {}): QoderAccountView {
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

function renderPage() {
  return render(
    <MemoryRouter initialEntries={["/qoder/accounts"]}>
      <QoderAccountsPage />
    </MemoryRouter>,
  );
}

beforeEach(() => {
  useScopeMock.mockReturnValue(["cn", vi.fn()]);
  useQoderWebPacksMock.mockReturnValue({
    packs: {},
    loading: {},
    load: vi.fn(),
    login: vi.fn(),
    read: vi.fn(),
    claim: vi.fn(),
    logout: vi.fn(),
  });
  useCreditRefreshPrefMock.mockImplementation((selector: (s: unknown) => unknown) =>
    selector({ upstreamAutoRefresh: false }),
  );
  useAutoRefreshMock.mockImplementation(() => undefined);

  vi.mocked(api.getQoderAccounts).mockResolvedValue({ accounts: [] } as any);
  vi.mocked(api.getQoderLocalSources).mockResolvedValue({ sources: [] } as any);
  vi.mocked(api.qoderCredits).mockResolvedValue({ accounts: [] } as any);
  vi.mocked(api.qoderCheckinStatus).mockResolvedValue({ accounts: [] } as any);
  vi.mocked(api.qoderProgramStatus).mockResolvedValue({ programs: [] } as any);
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("QoderAccountsPage 加载态", () => {
  it("accounts===null 时渲染骨架（aria-busy）", () => {
    vi.mocked(api.getQoderAccounts).mockImplementation(() => new Promise(() => {}));
    renderPage();

    expect(document.querySelector('[aria-busy="true"]')).toBeTruthy();
    expect(screen.queryByRole("heading", { name: "qoder-user" })).toBeNull();
  });
});

describe("QoderAccountsPage 空态", () => {
  it("无账号时渲染空态卡标题与「添加账号」出口", async () => {
    renderPage();

    expect(await screen.findByText("这个区域还没有 Qoder 账号")).toBeTruthy();
    expect(screen.getByRole("button", { name: "添加账号" })).toBeTruthy();
  });
});

describe("QoderAccountsPage 列表渲染", () => {
  it("有账号时渲染卡片标题、UID 行与行勾选框", async () => {
    vi.mocked(api.getQoderAccounts).mockResolvedValue({ accounts: [makeAccount()] } as any);
    renderPage();

    expect(await screen.findByRole("heading", { name: "qoder-user" })).toBeTruthy();
    expect(screen.getByText("UID · q-1")).toBeTruthy();
    expect(screen.getByRole("checkbox", { name: "选择 qoder-user" })).toBeTruthy();
  });
});

describe("QoderAccountsPage 批量选择", () => {
  const accounts = [
    makeAccount({ uid: "q-1", name: "qoder-user-1" }),
    makeAccount({ uid: "q-2", name: "qoder-user-2" }),
  ];

  it("点击工具栏「全选」后所有卡片勾选并显示批量条；「取消全选」清空", async () => {
    vi.mocked(api.getQoderAccounts).mockResolvedValue({ accounts } as any);
    renderPage();

    await screen.findByRole("heading", { name: "qoder-user-1" });

    fireEvent.click(screen.getByRole("button", { name: "全选" }));

    await waitFor(() =>
      expect(
        screen.getByRole("checkbox", { name: "选择 qoder-user-1" }).getAttribute("aria-checked"),
      ).toBe("true"),
    );
    expect(
      screen.getByRole("checkbox", { name: "选择 qoder-user-2" }).getAttribute("aria-checked"),
    ).toBe("true");
    expect(screen.getByText("已选 2 项")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "取消全选" }));

    await waitFor(() =>
      expect(
        screen.getByRole("checkbox", { name: "选择 qoder-user-1" }).getAttribute("aria-checked"),
      ).toBe("false"),
    );
    expect(screen.queryByText("已选 2 项")).toBeNull();
  });

  it("点击单张卡片勾选框只选中该账号，批量条显示已选 1 项", async () => {
    vi.mocked(api.getQoderAccounts).mockResolvedValue({ accounts } as any);
    renderPage();

    await screen.findByRole("heading", { name: "qoder-user-1" });

    fireEvent.click(screen.getByRole("checkbox", { name: "选择 qoder-user-1" }));

    expect(
      screen.getByRole("checkbox", { name: "选择 qoder-user-1" }).getAttribute("aria-checked"),
    ).toBe("true");
    expect(
      screen.getByRole("checkbox", { name: "选择 qoder-user-2" }).getAttribute("aria-checked"),
    ).toBe("false");
    expect(screen.getByText("已选 1 项")).toBeTruthy();
  });
});

describe("QoderAccountsPage 错误态", () => {
  it("首屏加载失败时在空态卡内展示错误文案与「重新检测」按钮", async () => {
    vi.mocked(api.getQoderAccounts).mockRejectedValue(new Error("模拟 Qoder 加载失败"));
    renderPage();

    expect(await screen.findByText("模拟 Qoder 加载失败")).toBeTruthy();
    expect(screen.getByRole("button", { name: "重新检测" })).toBeTruthy();
  });
});
