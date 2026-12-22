// @vitest-environment jsdom
// TraeLogin 真实模式登录组件测试。
// 覆盖：OAuth 成功全链路（start→poll done→备注/onChanged→主按钮关闭）、
// OAuth 失败重试（先 cancel 旧 loginId 再 start）、无端口启动客户端 / 有端口回调地址、
// 卸载与切作用域的取消清理、手工回调提交、粘贴 traeAddAccount 参数、导入 traeImportLocalAccount("global")、
// 缺 scope / 邮箱 / JWT 校验、测通三态与预检、initialScope 预选。
// 不伪造 200 / 网络结果：所有 API 均为显式 mock，未 mock 的调用不会发生。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { toast } from "sonner";

import { AGENT_PLUGINS } from "../../../plugins/agent-plugins";
import { TraeLogin } from "../TraeLogin";
import type { RealLoginProps } from "../shared";

const apiMocks = vi.hoisted(() => ({
  traeOAuthStart: vi.fn(),
  traeOAuthStatus: vi.fn(),
  traeOAuthSubmitCallback: vi.fn(),
  traeOAuthCancel: vi.fn(),
  traeImportLocalAccount: vi.fn(),
  traeAddAccount: vi.fn(),
  launchTraeClient: vi.fn(),
  traeSetAccountRemark: vi.fn(),
  asError: vi.fn((e: unknown) => (e instanceof Error ? e.message : String(e))),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return { ...actual, ...apiMocks };
});

const authOpenMocks = vi.hoisted(() => ({
  openAuthPage: vi.fn(async () => "auth-label-1"),
  closeAuthPage: vi.fn(async () => undefined),
}));

vi.mock("@/lib/auth-open", () => authOpenMocks);

vi.mock("sonner", () => ({
  toast: Object.assign(vi.fn(), {
    success: vi.fn(),
    error: vi.fn(),
    warning: vi.fn(),
    info: vi.fn(),
  }),
}));

const TRAE_AGENT = AGENT_PLUGINS.find((p) => p.id === "trae")!;

function renderLogin(overrides: Partial<RealLoginProps> = {}) {
  const onClose = vi.fn();
  const onChanged = vi.fn();
  const utils = render(
    <TraeLogin
      agent={TRAE_AGENT}
      onBack={vi.fn()}
      onClose={onClose}
      onChanged={onChanged}
      {...overrides}
    />,
  );
  return { ...utils, onClose, onChanged };
}

const scopeSelect = () => document.querySelector<HTMLSelectElement>("#acc-scope-region")!;
const modeSelect = () => document.querySelector<HTMLSelectElement>("#acc-mode")!;
const primaryBtn = () => document.querySelector<HTMLButtonElement>('[data-act="acc-save"]')!;
const testBtn = () => document.querySelector<HTMLButtonElement>('[data-act="acc-test"]')!;
const setScope = (value: string) => fireEvent.change(scopeSelect(), { target: { value } });
const setMode = (value: string) => fireEvent.change(modeSelect(), { target: { value } });
const setField = (id: string, value: string) =>
  fireEvent.change(document.querySelector<HTMLInputElement>(id)!, { target: { value } });

const OAUTH_MODE = "浏览器 OAuth 登录（推荐）";
const PASTE_MODE = "粘贴 JWT / 凭据";
const IMPORT_MODE = "导入已有凭据文件";

beforeEach(() => {
  vi.clearAllMocks();
  apiMocks.traeOAuthStart.mockResolvedValue({
    loginId: "login-1",
    verificationUri: "https://trae.example/auth",
    expiresIn: 300,
    port: 17388,
  });
  apiMocks.traeOAuthStatus.mockResolvedValue({ done: false });
  apiMocks.traeOAuthSubmitCallback.mockResolvedValue({ userId: "uid-cb", name: "Callback User" });
  apiMocks.traeOAuthCancel.mockResolvedValue({ cancelled: true });
  apiMocks.traeImportLocalAccount.mockResolvedValue({ userId: "uid-imp", name: "导入用户", accounts: [] });
  apiMocks.traeAddAccount.mockResolvedValue({ userId: "uid-add", accounts: [] });
  apiMocks.launchTraeClient.mockResolvedValue({ ok: true });
  apiMocks.traeSetAccountRemark.mockResolvedValue({ accounts: [] });
  authOpenMocks.openAuthPage.mockResolvedValue("auth-label-1");
  authOpenMocks.closeAuthPage.mockResolvedValue(undefined);
});

afterEach(() => cleanup());

describe("TraeLogin · 表单结构与初始态", () => {
  it("渲染 3 种登录方式；OAuth 下无 #acc-token，始终有 #acc-email / #acc-note", () => {
    renderLogin();
    const mode = modeSelect();
    expect(mode.getAttribute("data-role")).toBe("add-account-mode");
    expect(Array.from(mode.options).map((o) => o.value)).toEqual([OAUTH_MODE, PASTE_MODE, IMPORT_MODE]);
    expect(mode.value).toBe(OAUTH_MODE);

    expect(document.querySelector("#acc-token")).toBeNull();
    expect(document.querySelector("#acc-email")).toBeTruthy();
    expect(document.querySelector("#acc-note")).toBeTruthy();
    expect(document.querySelector('[data-act="acc-test"]')).toBeTruthy();
    expect(primaryBtn().getAttribute("data-testid")).toBe("confirm-add-account");

    setMode(PASTE_MODE);
    expect(document.querySelector("#acc-token")).toBeTruthy();
    setMode(IMPORT_MODE);
    expect(document.querySelector("#acc-token")).toBeTruthy();
  });

  it("initialScope 合法时预选；非法时保持空选择", () => {
    const first = renderLogin({ initialScope: "trae-global" });
    expect(scopeSelect().value).toBe("trae-global");
    first.unmount();

    renderLogin({ initialScope: "bogus-scope" });
    expect(scopeSelect().value).toBe("");
  });
});

describe("TraeLogin · OAuth 真实链路", () => {
  it("成功：start→poll done account→备注/onChanged→主按钮 toast 并关闭", async () => {
    const { onClose, onChanged } = renderLogin();
    setScope("trae-cn");
    setField("#acc-note", "备注X");

    apiMocks.traeOAuthStatus.mockResolvedValueOnce({
      done: true,
      account: { userId: "uid-1", name: "Trae User" },
    });

    fireEvent.click(primaryBtn());

    await waitFor(() => expect(apiMocks.traeOAuthStart).toHaveBeenCalledWith("cn"));
    expect(authOpenMocks.openAuthPage).toHaveBeenCalledWith("trae-cn", "https://trae.example/auth");
    expect(document.querySelector("#trae-callback-url")).toBeTruthy();

    await waitFor(() =>
      expect(document.querySelector('[data-role="trae-oauth-collected"]')).toBeTruthy(),
    );
    expect(apiMocks.traeOAuthStatus).toHaveBeenCalledWith("login-1");
    expect(apiMocks.traeSetAccountRemark).toHaveBeenCalledWith("uid-1", "备注X", "cn");
    expect(onChanged).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(authOpenMocks.closeAuthPage).toHaveBeenCalledWith("auth-label-1"));

    // 终态后再次点击主按钮 → 成功 toast + 关闭，不再发起
    fireEvent.click(primaryBtn());
    expect(toast.success).toHaveBeenCalled();
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(apiMocks.traeOAuthStart).toHaveBeenCalledTimes(1);
  });

  it("失败：显示错误与重试入口；重试先 cancel 旧 loginId 再重新 start", async () => {
    renderLogin();
    setScope("trae-global");
    apiMocks.traeOAuthStatus.mockResolvedValueOnce({ done: true, error: "回调超时" });

    fireEvent.click(primaryBtn());

    await waitFor(() =>
      expect(document.querySelector('[data-act="trae-oauth-retry"]')).toBeTruthy(),
    );
    const errBox = document.querySelector('[data-role="trae-oauth-error"]')!;
    expect(errBox.textContent).toContain("回调超时");
    expect(apiMocks.traeOAuthStart).toHaveBeenCalledWith("global");

    apiMocks.traeOAuthStart.mockResolvedValueOnce({
      loginId: "login-2",
      verificationUri: "https://trae.example/auth2",
      expiresIn: 300,
      port: 17389,
    });
    fireEvent.click(document.querySelector('[data-act="trae-oauth-retry"]')!);

    await waitFor(() => expect(apiMocks.traeOAuthCancel).toHaveBeenCalledWith("login-1"));
    await waitFor(() => expect(apiMocks.traeOAuthStart).toHaveBeenCalledTimes(2));
    expect(apiMocks.traeOAuthStart).toHaveBeenLastCalledWith("global");
    await waitFor(() => expect(apiMocks.traeOAuthStatus).toHaveBeenCalledWith("login-2"));
  });

  it("失败且 port===null：提供「启动 Trae 客户端」并调用 launchTraeClient", async () => {
    renderLogin();
    setScope("trae-cn");
    apiMocks.traeOAuthStart.mockResolvedValueOnce({
      loginId: "login-np",
      verificationUri: "https://trae.example/auth",
      expiresIn: 300,
      port: null,
    });
    apiMocks.traeOAuthStatus.mockResolvedValueOnce({ done: true, error: "设备凭证缺失" });

    fireEvent.click(primaryBtn());

    await waitFor(() =>
      expect(document.querySelector<HTMLButtonElement>('[data-act="trae-launch-client"]')).toBeTruthy(),
    );
    const launchBtn = document.querySelector<HTMLButtonElement>('[data-act="trae-launch-client"]')!;
    expect(document.querySelector('[data-role="trae-callback-address"]')).toBeNull();

    fireEvent.click(launchBtn!);
    await waitFor(() => expect(apiMocks.launchTraeClient).toHaveBeenCalledWith("cn"));
    await waitFor(() =>
      expect(document.querySelector('[data-role="trae-launch-note"]')!.textContent).toContain(
        "已启动 Trae 客户端",
      ),
    );
  });

  it("失败且 port!==null：显示本机回调地址，不显示启动客户端按钮", async () => {
    renderLogin();
    setScope("trae-cn");
    apiMocks.traeOAuthStatus.mockResolvedValueOnce({ done: true, error: "端口回调失败" });

    fireEvent.click(primaryBtn());

    await waitFor(() =>
      expect(document.querySelector('[data-role="trae-callback-address"]')).toBeTruthy(),
    );
    expect(document.querySelector('[data-role="trae-callback-address"]')!.textContent).toContain(
      "http://127.0.0.1:17388/authorize",
    );
    expect(document.querySelector('[data-act="trae-launch-client"]')).toBeNull();
  });

  it("卸载时未完成会话调用 cancel 并关闭授权窗", async () => {
    const { unmount } = renderLogin();
    setScope("trae-cn");
    fireEvent.click(primaryBtn());
    await waitFor(() => expect(apiMocks.traeOAuthStart).toHaveBeenCalledWith("cn"));
    expect(apiMocks.traeOAuthCancel).not.toHaveBeenCalled();

    unmount();

    expect(apiMocks.traeOAuthCancel).toHaveBeenCalledWith("login-1");
    expect(authOpenMocks.closeAuthPage).toHaveBeenCalled();
  });

  it("切换作用域时取消未完成 OAuth 会话，且不自动重启", async () => {
    renderLogin();
    setScope("trae-cn");
    fireEvent.click(primaryBtn());
    await waitFor(() => expect(apiMocks.traeOAuthStart).toHaveBeenCalledWith("cn"));

    setScope("trae-global");

    await waitFor(() => expect(apiMocks.traeOAuthCancel).toHaveBeenCalledWith("login-1"));
    expect(apiMocks.traeOAuthStart).toHaveBeenCalledTimes(1);
  });

  it("手工提交回调链接：成功计入 collected、写备注并 notifyChanged", async () => {
    const { onChanged } = renderLogin();
    setScope("trae-global");
    fireEvent.click(primaryBtn());
    await waitFor(() => expect(document.querySelector("#trae-callback-url")).toBeTruthy());

    setField("#trae-callback-url", "https://trae.ai/authorize?code=abc");
    setField("#acc-note", "回调备注");
    fireEvent.click(document.querySelector('[data-act="trae-oauth-submit-callback"]')!);

    await waitFor(() =>
      expect(document.querySelector('[data-role="trae-oauth-collected"]')).toBeTruthy(),
    );
    expect(apiMocks.traeOAuthSubmitCallback).toHaveBeenCalledWith(
      "login-1",
      "https://trae.ai/authorize?code=abc",
    );
    expect(apiMocks.traeSetAccountRemark).toHaveBeenCalledWith("uid-cb", "回调备注", "global");
    expect(onChanged).toHaveBeenCalledTimes(1);
  });
});

describe("TraeLogin · 粘贴 / 导入模式", () => {
  it("粘贴模式：traeAddAccount(email, jwt, null, variant) + 备注 + onChanged + 关闭", async () => {
    const { onClose, onChanged } = renderLogin();
    setScope("trae-global");
    setMode(PASTE_MODE);
    expect(document.querySelector("#acc-token")).toBeTruthy();

    setField("#acc-email", "dev@example.com");
    setField("#acc-token", "jwt-token-xyz");
    setField("#acc-note", "粘贴备注");
    fireEvent.click(primaryBtn());

    await waitFor(() =>
      expect(apiMocks.traeAddAccount).toHaveBeenCalledWith(
        "dev@example.com",
        "jwt-token-xyz",
        null,
        "global",
      ),
    );
    expect(apiMocks.traeSetAccountRemark).toHaveBeenCalledWith("uid-add", "粘贴备注", "global");
    expect(onChanged).toHaveBeenCalledTimes(1);
    expect(toast.success).toHaveBeenCalled();
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("导入模式：traeImportLocalAccount(\"global\") + 备注 + toast 含 name/userId + 关闭", async () => {
    const { onClose } = renderLogin();
    setScope("trae-global");
    setMode(IMPORT_MODE);
    setField("#acc-note", "导入备注");
    fireEvent.click(primaryBtn());

    await waitFor(() => expect(apiMocks.traeImportLocalAccount).toHaveBeenCalledWith("global"));
    expect(apiMocks.traeSetAccountRemark).toHaveBeenCalledWith("uid-imp", "导入备注", "global");
    expect(toast.success).toHaveBeenCalledWith(expect.stringContaining("导入用户"));
    expect(toast.success).toHaveBeenCalledWith(expect.stringContaining("uid-imp"));
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});

describe("TraeLogin · 校验", () => {
  it("OAuth 缺 scope 报错且不发起；粘贴模式校验邮箱与 JWT", () => {
    renderLogin();

    fireEvent.click(primaryBtn());
    expect(toast.error).toHaveBeenLastCalledWith("请先显式选择所属区域 / 作用域");
    expect(apiMocks.traeOAuthStart).not.toHaveBeenCalled();

    setMode(PASTE_MODE);
    setScope("trae-cn");
    fireEvent.click(primaryBtn());
    expect(toast.error).toHaveBeenLastCalledWith("请填写有效邮箱");
    expect(apiMocks.traeAddAccount).not.toHaveBeenCalled();

    setField("#acc-email", "dev@example.com");
    fireEvent.click(primaryBtn());
    expect(toast.error).toHaveBeenLastCalledWith("请填写 JWT / 凭据");
    expect(apiMocks.traeAddAccount).not.toHaveBeenCalled();
  });

  it("导入模式缺 scope 报错且不调用导入", () => {
    renderLogin();
    setMode(IMPORT_MODE);
    fireEvent.click(primaryBtn());
    expect(toast.error).toHaveBeenLastCalledWith("请先显式选择所属区域 / 作用域");
    expect(apiMocks.traeImportLocalAccount).not.toHaveBeenCalled();
  });
});

describe("TraeLogin · 测通 onTest", () => {
  it("OAuth 未开始可发起；等待中给真实状态提示；已完成给完成提示", async () => {
    renderLogin();
    setScope("trae-cn");

    fireEvent.click(testBtn());
    await waitFor(() => expect(apiMocks.traeOAuthStart).toHaveBeenCalledWith("cn"));
    expect(document.querySelector('[data-role="login-test-notice"]')!.textContent).toContain("已发起");

    // 等待中再次测通
    fireEvent.click(testBtn());
    expect(document.querySelector('[data-role="login-test-notice"]')!.textContent).toContain("授权进行中");
  });

  it("OAuth 已 collected 时测通给完成提示", async () => {
    renderLogin();
    setScope("trae-cn");
    apiMocks.traeOAuthStatus.mockResolvedValueOnce({
      done: true,
      account: { userId: "uid-1", name: "Trae User" },
    });
    fireEvent.click(primaryBtn());
    await waitFor(() =>
      expect(document.querySelector('[data-role="trae-oauth-collected"]')).toBeTruthy(),
    );

    fireEvent.click(testBtn());
    expect(document.querySelector('[data-role="login-test-notice"]')!.textContent).toContain("授权已完成");
  });

  it("粘贴模式：邮箱 / JWT 合法后给「预检通过」，不发写请求", () => {
    renderLogin();
    setScope("trae-cn");
    setMode(PASTE_MODE);

    fireEvent.click(testBtn());
    expect(document.querySelector('[data-role="login-test-notice"]')!.textContent).toContain("请填写有效邮箱");

    setField("#acc-email", "dev@example.com");
    fireEvent.click(testBtn());
    expect(document.querySelector('[data-role="login-test-notice"]')!.textContent).toContain("JWT");

    setField("#acc-token", "jwt-xyz");
    fireEvent.click(testBtn());
    expect(document.querySelector('[data-role="login-test-notice"]')!.textContent).toContain("预检通过");
    expect(apiMocks.traeAddAccount).not.toHaveBeenCalled();
  });

  it("导入模式：缺 scope 报错；选 scope 后给预检提示且不调用导入", () => {
    renderLogin();
    setMode(IMPORT_MODE);

    fireEvent.click(testBtn());
    expect(toast.error).toHaveBeenLastCalledWith("请先显式选择所属区域 / 作用域");

    setScope("trae-global");
    fireEvent.click(testBtn());
    expect(document.querySelector('[data-role="login-test-notice"]')!.textContent).toContain("预检通过");
    expect(apiMocks.traeImportLocalAccount).not.toHaveBeenCalled();
  });
});
