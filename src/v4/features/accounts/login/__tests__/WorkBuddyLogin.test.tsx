// @vitest-environment jsdom
// WorkBuddyLogin 真实模式第 2 步组件测试。
// 覆盖：渲染契约（#acc-mode / #acc-token / #acc-email / #acc-note / frame 钩子）、
// OAuth 成功链路（oauthStart → oauthStatus done → reconcile/备注/onChanged → 主按钮关闭）、
// 等待中提示、粘贴保存参数、导入保存（importLocal("global")）、缺 scope / 邮箱 / 凭据校验、
// 测通分支（OAuth 发起 / 粘贴预检 / 导入预检 / 已采集）、卸载与切作用域清理授权窗。
// 真实网络结果一律由 mock 提供，不伪造 200。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { toast } from "sonner";

import { WorkBuddyLogin } from "../WorkBuddyLogin";
import { AGENT_PLUGINS } from "../../../plugins/agent-plugins";
import type { RealLoginProps } from "../shared";

const apiMocks = vi.hoisted(() => ({
  oauthStart: vi.fn(),
  oauthStatus: vi.fn(),
  oauthDecision: vi.fn(),
  accountsPasteCredential: vi.fn(),
  importLocal: vi.fn(),
  setAccountRemark: vi.fn(),
  asError: vi.fn((e: unknown) => (e instanceof Error ? e.message : String(e))),
}));

vi.mock("@/lib/api", async () => {
  const actual = await vi.importActual<typeof import("@/lib/api")>("@/lib/api");
  return { ...actual, ...apiMocks };
});

const authMocks = vi.hoisted(() => ({
  openAuthPage: vi.fn(async () => "label-1"),
  closeAuthPage: vi.fn(async () => undefined),
}));

vi.mock("@/lib/auth-open", () => ({
  openAuthPage: authMocks.openAuthPage,
  closeAuthPage: authMocks.closeAuthPage,
}));

const storeMocks = vi.hoisted(() => ({
  reconcileAccounts: vi.fn(async () => undefined),
}));

vi.mock("@/stores/accounts", () => ({
  useAccountsStore: {
    getState: () => ({ reconcileAccounts: storeMocks.reconcileAccounts }),
  },
}));

vi.mock("sonner", () => ({
  toast: Object.assign(vi.fn(), {
    success: vi.fn(),
    error: vi.fn(),
    warning: vi.fn(),
    info: vi.fn(),
    message: vi.fn(),
  }),
}));

// 面板内部含 qrcode / 倒计时，测试只关心包裹层与传入 props，故替换为轻量桩。
vi.mock("@/components/auth-link-panel", () => ({
  AuthLinkPanel: (props: { url: string; status: string; expiresIn?: number | null }) => (
    <div
      data-testid="auth-link-panel-stub"
      data-url={props.url}
      data-status={props.status}
      data-expires-in={String(props.expiresIn ?? "")}
    />
  ),
}));

const wbAgent = AGENT_PLUGINS.find((a) => a.id === "workbuddy")!;

const MODE_OAUTH = "浏览器 OAuth 登录（推荐）";
const MODE_PASTE = "粘贴 refresh token / cookie";
const MODE_IMPORT = "导入已有凭据文件";

function renderLogin(overrides: Partial<RealLoginProps> = {}) {
  const onClose = vi.fn();
  const onChanged = vi.fn();
  const utils = render(
    <WorkBuddyLogin
      agent={wbAgent}
      onBack={vi.fn()}
      onClose={onClose}
      onChanged={onChanged}
      {...overrides}
    />,
  );
  return { ...utils, onClose, onChanged };
}

const $ = (selector: string): Element | null => document.querySelector(selector);

function setScope(value: string) {
  fireEvent.change($("#acc-scope-region")!, { target: { value } });
}

function setMode(value: string) {
  fireEvent.change($("#acc-mode")!, { target: { value } });
}

function clickSave() {
  fireEvent.click($('[data-act="acc-save"]')!);
}

function clickTest() {
  fireEvent.click($('[data-act="acc-test"]')!);
}

beforeEach(() => {
  vi.clearAllMocks();
  apiMocks.oauthStart.mockResolvedValue({
    loginId: "login-1",
    verificationUri: "https://auth.example.com/wb-cn",
    expiresIn: 300,
  });
  apiMocks.oauthStatus.mockResolvedValue({ done: false });
  apiMocks.oauthDecision.mockResolvedValue({ done: true, cancelled: true });
  apiMocks.accountsPasteCredential.mockResolvedValue({
    ok: true,
    account: { id: "p1", email: "paste@example.com", nickname: null },
  });
  apiMocks.importLocal.mockResolvedValue({
    ok: true,
    account: { id: "i1", email: "imp@example.com", nickname: null },
  });
  apiMocks.setAccountRemark.mockResolvedValue({});
  storeMocks.reconcileAccounts.mockResolvedValue(undefined);
  authMocks.openAuthPage.mockResolvedValue("label-1");
  authMocks.closeAuthPage.mockResolvedValue(undefined);
});

afterEach(() => {
  cleanup();
});

describe("WorkBuddyLogin · 渲染契约", () => {
  it("渲染 mode 选择与三个选项；默认 OAuth 无 token 框；始终有邮箱/备注与 frame 钩子", () => {
    renderLogin();

    const mode = $("#acc-mode") as HTMLSelectElement;
    expect(mode).toBeTruthy();
    expect(mode.getAttribute("data-role")).toBe("add-account-mode");
    expect(Array.from(mode.options).map((o) => o.value)).toEqual([MODE_OAUTH, MODE_PASTE, MODE_IMPORT]);
    expect(mode.value).toBe(MODE_OAUTH);

    expect($("#acc-token")).toBeNull();
    expect($("#acc-email")).toBeTruthy();
    expect($("#acc-note")).toBeTruthy();
    expect($("#acc-scope-region")).toBeTruthy();
    expect($('[data-act="acc-save"]')).toBeTruthy();
    expect($('[data-act="acc-test"]')).toBeTruthy();
    expect($('[data-testid="confirm-add-account"]')).toBeTruthy();
    expect($('[data-role="login-real-hint"]')).toBeTruthy();
  });

  it("切到粘贴 / 导入模式出现 textarea#acc-token，placeholder 按方式区分", () => {
    renderLogin();

    setMode(MODE_PASTE);
    const pasteToken = $("#acc-token") as HTMLTextAreaElement;
    expect(pasteToken).toBeTruthy();
    expect(pasteToken.tagName).toBe("TEXTAREA");
    expect(pasteToken.placeholder).toContain("refresh token");

    setMode(MODE_IMPORT);
    const importToken = $("#acc-token") as HTMLTextAreaElement;
    expect(importToken).toBeTruthy();
    expect(importToken.placeholder).toContain("本机");
  });

  it("initialScope 合法时预选、非法时留空；initialName 预填账号标识", () => {
    const first = renderLogin({ initialScope: "wb-global", initialName: "seed@example.com" });
    expect(($("#acc-scope-region") as HTMLSelectElement).value).toBe("wb-global");
    expect(($("#acc-email") as HTMLInputElement).value).toBe("seed@example.com");
    first.unmount();

    renderLogin({ initialScope: "trae-cn" });
    expect(($("#acc-scope-region") as HTMLSelectElement).value).toBe("");
  });
});

describe("WorkBuddyLogin · 校验", () => {
  it("未选作用域点添加：toast + 内联错误，不调用任何写 API", () => {
    renderLogin();
    clickSave();

    expect(toast).toHaveBeenCalledWith("请先显式选择所属区域 / 作用域");
    expect($('.notice.bad[role="alert"]')?.textContent).toContain("所属区域");
    expect(apiMocks.oauthStart).not.toHaveBeenCalled();
    expect(apiMocks.accountsPasteCredential).not.toHaveBeenCalled();
    expect(apiMocks.importLocal).not.toHaveBeenCalled();
  });

  it("粘贴模式邮箱无效：提示请填写有效邮箱且不调用粘贴 API", () => {
    renderLogin();
    setScope("wb-cn");
    setMode(MODE_PASTE);
    fireEvent.change($("#acc-token")!, { target: { value: "tok" } });
    fireEvent.change($("#acc-email")!, { target: { value: "bad-email" } });

    clickSave();

    expect(toast).toHaveBeenCalledWith("请填写有效邮箱");
    expect(apiMocks.accountsPasteCredential).not.toHaveBeenCalled();
  });

  it("粘贴模式凭据为空白：提示粘贴凭据且不调用粘贴 API", () => {
    renderLogin();
    setScope("wb-cn");
    setMode(MODE_PASTE);
    fireEvent.change($("#acc-email")!, { target: { value: "ok@example.com" } });
    fireEvent.change($("#acc-token")!, { target: { value: "   " } });

    clickSave();

    expect(toast).toHaveBeenCalledWith(expect.stringContaining("凭据"));
    expect(apiMocks.accountsPasteCredential).not.toHaveBeenCalled();
  });

  it("导入模式未选作用域：报错且不调用 importLocal", () => {
    renderLogin();
    setMode(MODE_IMPORT);

    clickSave();

    expect(toast).toHaveBeenCalledWith("请先显式选择所属区域 / 作用域");
    expect(apiMocks.importLocal).not.toHaveBeenCalled();
  });
});

describe("WorkBuddyLogin · OAuth 真实链路", () => {
  it("回收站仅经独立按钮确认一次；保留旧备注，不应用表单备注", async () => {
    apiMocks.oauthStatus.mockResolvedValueOnce({ done: true, restoreRequired: true });
    apiMocks.oauthDecision.mockResolvedValueOnce({ done: true, result: { id: "stable" } });
    const view = renderLogin({ initialScope: "wb-cn" });
    fireEvent.change($("#acc-note")!, { target: { value: "新备注" } });
    clickSave();
    const confirm = await view.findByRole("button", { name: "恢复并使用本次登录结果" });
    clickTest();
    clickSave();
    expect(apiMocks.oauthDecision).not.toHaveBeenCalled();
    expect(storeMocks.reconcileAccounts).not.toHaveBeenCalled();
    fireEvent.click(confirm);
    fireEvent.click(confirm);
    await waitFor(() => expect(view.onChanged).toHaveBeenCalledTimes(1));
    expect(apiMocks.oauthDecision).toHaveBeenCalledTimes(1);
    expect(apiMocks.oauthDecision).toHaveBeenCalledWith("login-1", "cn", true);
    expect(storeMocks.reconcileAccounts).toHaveBeenCalledWith("cn");
    expect(apiMocks.setAccountRemark).not.toHaveBeenCalled();
  });

  it.each(["切区", "取消", "卸载"])("待恢复时%s 只丢弃本次结果", async (action) => {
    apiMocks.oauthStatus.mockResolvedValueOnce({ done: true, restoreRequired: true });
    const view = renderLogin({ initialScope: "wb-global" });
    clickSave();
    await view.findByText("恢复并使用本次登录结果");
    if (action === "切区") setScope("wb-cn");
    if (action === "取消") fireEvent.click(view.getByRole("button", { name: "取消" }));
    view.unmount();
    expect(apiMocks.oauthDecision).toHaveBeenCalledTimes(1);
    expect(apiMocks.oauthDecision).toHaveBeenCalledWith("login-1", "global", false);
    expect(view.onChanged).not.toHaveBeenCalled();
    expect(apiMocks.setAccountRemark).not.toHaveBeenCalled();
  });

  it("过期确认不显示成功，允许重新登录", async () => {
    apiMocks.oauthStatus.mockResolvedValueOnce({ done: true, restoreRequired: true });
    apiMocks.oauthDecision.mockResolvedValueOnce({ done: true, error: "登录已过期" });
    const view = renderLogin({ initialScope: "wb-cn" });
    clickSave();
    fireEvent.click(await view.findByText("恢复并使用本次登录结果"));
    await view.findByText("重新发起 OAuth 登录");
    expect(view.onChanged).not.toHaveBeenCalled();
    expect(storeMocks.reconcileAccounts).not.toHaveBeenCalled();
  });

  it("切区后迟到的旧轮询结果不会弹出恢复操作", async () => {
    let finish!: () => void;
    apiMocks.oauthStatus.mockImplementationOnce(() => new Promise((resolve) => {
      finish = () => resolve({ done: true, restoreRequired: true });
    }));
    const view = renderLogin({ initialScope: "wb-cn" });
    clickSave();
    await waitFor(() => expect(apiMocks.oauthStatus).toHaveBeenCalled());
    setScope("wb-global");
    await act(async () => finish());
    expect(apiMocks.oauthDecision).toHaveBeenCalledWith("login-1", "cn", false);
    expect(view.queryByText("恢复并使用本次登录结果")).toBeNull();
    expect(view.onChanged).not.toHaveBeenCalled();
  });

  it("成功：oauthStart→轮询 done→reconcile/备注/onChanged，再点添加关闭且不重复发起", async () => {
    apiMocks.oauthStatus
      .mockResolvedValueOnce({ done: false })
      .mockResolvedValueOnce({
        done: true,
        result: { id: "acct-1", email: "wb@example.com", nickname: null },
      });

    const { onClose, onChanged } = renderLogin();
    setScope("wb-cn");
    fireEvent.change($("#acc-note")!, { target: { value: "团队号" } });

    clickSave();

    await waitFor(() => expect(apiMocks.oauthStart).toHaveBeenCalledWith("cn"), { timeout: 5000 });
    expect(authMocks.openAuthPage).toHaveBeenCalledWith("wb-cn", "https://auth.example.com/wb-cn");

    await waitFor(() => expect($('[data-role="auth-link-panel"]')).toBeTruthy(), { timeout: 5000 });
    expect($('[data-role="wb-oauth-waiting"]')).toBeTruthy();
    const stub = $("[data-testid='auth-link-panel-stub']") as HTMLElement;
    expect(stub.getAttribute("data-status")).toBe("waiting");

    await waitFor(() => expect(onChanged).toHaveBeenCalledTimes(1), { timeout: 10000 });
    expect(storeMocks.reconcileAccounts).toHaveBeenCalledWith("cn");
    expect(apiMocks.setAccountRemark).toHaveBeenCalledWith("acct-1", "团队号", "cn");
    expect($('[data-role="wb-login-success"]')?.textContent).toContain("wb@example.com");
    expect(authMocks.closeAuthPage).toHaveBeenCalled();

    // 采集完成后再次点主按钮：不重复登录，toast 成功并关闭。
    clickSave();
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(apiMocks.oauthStart).toHaveBeenCalledTimes(1);
    expect(toast.success).toHaveBeenCalledWith(expect.stringContaining("wb@example.com"));
  }, 20000);

  it("等待中再次点主按钮：提示先完成授权，不重复发起", async () => {
    renderLogin();
    setScope("wb-cn");
    clickSave();

    await waitFor(() => expect(apiMocks.oauthStart).toHaveBeenCalledWith("cn"));
    await waitFor(() => expect($('[data-role="auth-link-panel"]')).toBeTruthy());

    clickSave();
    expect(toast).toHaveBeenCalledWith("请先在新打开的授权页完成登录");
    expect(apiMocks.oauthStart).toHaveBeenCalledTimes(1);
  });

  it("OAuth 失败终态：关窗并清掉等待态，主按钮可重新发起（不卡在「等待授权」）", async () => {
    apiMocks.oauthStatus.mockResolvedValueOnce({ done: true, error: "授权被拒绝" });
    const { onClose } = renderLogin();
    setScope("wb-cn");
    clickSave();

    await waitFor(() => expect($('.notice.bad[role="alert"]')?.textContent).toContain("授权被拒绝"));
    expect($('[data-role="auth-link-panel"]')).toBeNull();
    expect($('[data-act="acc-save"]')?.textContent).toContain("重新发起");

    apiMocks.oauthStatus.mockResolvedValue({ done: false });
    clickSave();
    await waitFor(() => expect(apiMocks.oauthStart).toHaveBeenCalledTimes(2));
    expect($('[data-role="auth-link-panel"]')).toBeTruthy();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("已采集后点测通：提示已登录，不重复发起", async () => {
    apiMocks.oauthStatus
      .mockResolvedValueOnce({ done: false })
      .mockResolvedValueOnce({
        done: true,
        result: { id: "acct-2", email: "done@example.com", nickname: null },
      });

    renderLogin();
    setScope("wb-cn");
    clickSave();

    await waitFor(() => expect($('[data-role="wb-login-success"]')).toBeTruthy(), { timeout: 10000 });

    clickTest();
    expect($('[data-role="login-test-notice"]')?.textContent).toContain("done@example.com");
    expect(apiMocks.oauthStart).toHaveBeenCalledTimes(1);
  }, 20000);

  it("卸载时关闭授权窗", async () => {
    const { unmount } = renderLogin();
    setScope("wb-cn");
    clickSave();

    await waitFor(() => expect($('[data-role="auth-link-panel"]')).toBeTruthy());
    expect(authMocks.openAuthPage).toHaveBeenCalled();

    unmount();
    expect(authMocks.closeAuthPage).toHaveBeenCalled();
  });

  it("等待中切换作用域：关闭旧授权窗、清空等待态，新作用域可重新发起", async () => {
    renderLogin();
    setScope("wb-cn");
    clickSave();

    await waitFor(() => expect($('[data-role="auth-link-panel"]')).toBeTruthy());
    expect(authMocks.openAuthPage).toHaveBeenCalledWith("wb-cn", expect.any(String));

    setScope("wb-global");
    expect(authMocks.closeAuthPage).toHaveBeenCalled();
    expect($('[data-role="auth-link-panel"]')).toBeNull();

    clickSave();
    await waitFor(() => expect(apiMocks.oauthStart).toHaveBeenCalledWith("global"));
  });
});

describe("WorkBuddyLogin · 粘贴 / 导入保存", () => {
  it("粘贴模式：accountsPasteCredential(scope, trim)，备注写入 + onChanged + 关闭", async () => {
    const { onClose, onChanged } = renderLogin();
    setScope("wb-global");
    setMode(MODE_PASTE);

    fireEvent.change($("#acc-token")!, { target: { value: "  refresh-token-xyz  " } });
    fireEvent.change($("#acc-email")!, { target: { value: "paste@example.com" } });
    fireEvent.change($("#acc-note")!, { target: { value: "备用号" } });

    clickSave();

    await waitFor(() =>
      expect(apiMocks.accountsPasteCredential).toHaveBeenCalledWith("wb-global", "refresh-token-xyz"),
    );
    expect(apiMocks.setAccountRemark).toHaveBeenCalledWith("p1", "备用号", "global");
    expect(onChanged).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(toast.success).toHaveBeenCalled();
  });

  it("导入模式：importLocal(region) 成功后写备注 + onChanged + 关闭", async () => {
    const { onClose, onChanged } = renderLogin();
    setScope("wb-global");
    setMode(MODE_IMPORT);
    fireEvent.change($("#acc-note")!, { target: { value: "本机导入" } });

    clickSave();

    await waitFor(() => expect(apiMocks.importLocal).toHaveBeenCalledWith("global"));
    expect(apiMocks.setAccountRemark).toHaveBeenCalledWith("i1", "本机导入", "global");
    expect(onChanged).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(toast.success).toHaveBeenCalled();
  });
});

describe("WorkBuddyLogin · 测通分支", () => {
  it("OAuth 未开始点测通：发起真实 oauthStart（不写假 200）；等待中提示进行中", async () => {
    renderLogin();
    setScope("wb-cn");

    clickTest();
    await waitFor(() => expect(apiMocks.oauthStart).toHaveBeenCalledWith("cn"));
    await waitFor(() => expect($('[data-role="auth-link-panel"]')).toBeTruthy());

    clickTest();
    expect($('[data-role="login-test-notice"]')?.textContent).toContain("授权进行中");
  });

  it("粘贴模式：缺邮箱先报错；补齐后给预检通过提示且不调用保存 API", () => {
    renderLogin();
    setScope("wb-cn");
    setMode(MODE_PASTE);

    clickTest();
    expect(toast).toHaveBeenCalledWith("请填写有效邮箱");
    expect(apiMocks.accountsPasteCredential).not.toHaveBeenCalled();

    fireEvent.change($("#acc-email")!, { target: { value: "a@example.com" } });
    fireEvent.change($("#acc-token")!, { target: { value: "tok" } });
    clickTest();

    expect($('[data-role="login-test-notice"]')?.textContent).toContain("预检通过");
    expect(apiMocks.accountsPasteCredential).not.toHaveBeenCalled();
  });

  it("导入模式：未选 scope 报错；选 scope 后提示将读取本机凭据且不调用 importLocal", () => {
    renderLogin();
    setMode(MODE_IMPORT);

    clickTest();
    expect(toast).toHaveBeenCalledWith("请先显式选择所属区域 / 作用域");
    expect(apiMocks.importLocal).not.toHaveBeenCalled();

    setScope("wb-cn");
    clickTest();
    expect($('[data-role="login-test-notice"]')?.textContent).toContain("本机");
    expect(apiMocks.importLocal).not.toHaveBeenCalled();
  });
});
