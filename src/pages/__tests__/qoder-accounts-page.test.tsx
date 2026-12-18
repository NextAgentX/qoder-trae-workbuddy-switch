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
 * 6. 列表内 destructive Alert（error && rows.length>0）：通过现有动作路径
 *    「卡片更多 → 删除账号 → 确认」让动作成功、动作后的二次 reload 失败来触发；
 *    断言 Alert 标题 / 错误文案 / 「重新检测」重试按钮，并验证点击重试后恢复（WS-15）。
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
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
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

/**
 * 打开 Qoder 卡「更多」Radix 菜单（与 qoder-account-card-more-menu.test.tsx 同一套
 * pointer 序列：Radix DropdownMenu 触发器在 jsdom 下由 pointerdown 打开）。
 */
async function openCardMoreMenu() {
  const trigger = screen.getByRole("button", { name: "qoder-user 的更多操作" });
  fireEvent.pointerDown(trigger, { button: 0, pointerType: "mouse" });
  fireEvent.mouseDown(trigger, { button: 0 });
  fireEvent.mouseUp(trigger, { button: 0 });
  fireEvent.click(trigger);
  return screen.findByRole("menu");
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

describe("QoderAccountsPage 列表内二次 reload 失败 Alert", () => {
  it("动作成功后二次 reload 失败：列表保留时展示 destructive Alert 与「重新检测」，点击重试后恢复", async () => {
    const account = makeAccount();
    const getAccountsMock = vi.mocked(api.getQoderAccounts);
    // 调用序列：① 首屏 reload 成功；② 删除动作成功后的 reload 失败；③ 点「重新检测」恢复成功。
    getAccountsMock
      .mockResolvedValueOnce({ accounts: [account] } as any)
      .mockRejectedValueOnce(new Error("二次 reload 模拟失败"));
    // 重试（第三次及以后）走默认实现，恢复为同一账号列表。
    getAccountsMock.mockResolvedValue({ accounts: [account] } as any);

    renderPage();
    await screen.findByRole("heading", { name: "qoder-user" });

    // 走现有动作路径：卡片「更多 → 删除账号」→ 删除确认弹层「删除」。
    // 动作本身（qoderDeleteAccount）由 @/lib/api 自动 mock 为 resolved {}，
    // 失败的是动作成功后触发的第二次 getQoderAccounts（reload）。
    await openCardMoreMenu();
    fireEvent.click(screen.getByRole("menuitem", { name: "删除账号" }));

    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("删除账号")).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: "删除" }));

    // reload catch 里 setAccounts(prev => prev ?? []) 保留了首屏账号 ⇒ rows.length>0，
    // 命中列表内 destructive Alert（而非首屏空态卡）。
    const alert = await screen.findByRole("alert");
    expect(alert.getAttribute("data-slot")).toBe("alert");
    expect(alert.className).toContain("text-destructive");
    expect(within(alert).getByText("账号列表加载失败")).toBeTruthy();
    expect(within(alert).getByText("二次 reload 模拟失败")).toBeTruthy();

    const retryButton = within(alert).getByRole("button", { name: "重新检测" });
    expect(retryButton).toBeTruthy();
    expect((retryButton as HTMLButtonElement).disabled).toBe(false);

    // 点击重试：reload 先 setError("") 再重取，第三次 getQoderAccounts 成功 ⇒ Alert 卸载、列表仍在。
    fireEvent.click(retryButton);
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
    expect(screen.getByRole("heading", { name: "qoder-user" })).toBeTruthy();
    expect(getAccountsMock.mock.calls.length).toBeGreaterThanOrEqual(3);
  });
});
