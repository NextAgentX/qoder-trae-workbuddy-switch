// @vitest-environment jsdom
// 外部三平台（豆包 / Loomy / 小浣熊）真实模式登录组件测试。
// 覆盖：
//   - 豆包 webview open→harvest 成功（含主按钮在已打开后执行收割、关窗 label）；
//   - 豆包粘贴 addExternalCreditAccount 参数；本机导入成功（warning）/失败（problem）；
//   - Loomy 发码→校验成功；本机导入成功；
//   - 小浣熊网页授权 start→poll pending/done→onChanged→onClose，未终态卸载 cleanup cancel；
//     切模式 cleanup；粘贴参数（含 refreshCredential / 无 refresh 时不带键）；
//   - 缺 scope、邮箱格式校验、测通预检（不伪造网络 200）、webview 开窗失败走 asError。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { toast } from "sonner";

import { AGENT_PLUGINS } from "../../../plugins/agent-plugins";
import type { RealLoginProps } from "../shared";
import { ExternalLogin } from "../ExternalLogin";

const apiMocks = vi.hoisted(() => ({
  asError: vi.fn((e: unknown) => (e instanceof Error ? e.message : String(e))),
  externalLoginWebviewOpen: vi.fn(),
  externalLoginWebviewClose: vi.fn(),
  externalLoginWebviewHarvest: vi.fn(),
  importExternalCreditDoubao: vi.fn(),
  importExternalCreditLoomy: vi.fn(),
  addExternalCreditAccount: vi.fn(),
  sendExternalCreditLoomyCode: vi.fn(),
  verifyExternalCreditLoomyCode: vi.fn(),
  startExternalCreditLogin: vi.fn(),
  pollExternalCreditLogin: vi.fn(),
  cancelExternalCreditLogin: vi.fn(),
}));

vi.mock("@/lib/api", () => ({ ...apiMocks }));

const authMocks = vi.hoisted(() => ({
  openAuthPage: vi.fn(),
  closeAuthPage: vi.fn(),
}));

vi.mock("@/lib/auth-open", () => ({
  openAuthPage: authMocks.openAuthPage,
  closeAuthPage: authMocks.closeAuthPage,
  openInSystemBrowser: vi.fn(),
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

// 授权面板依赖 qrcode / i18n，本测试只验证组件把正确的 url / expiresIn / status 传进去。
vi.mock("@/components/auth-link-panel", () => ({
  AuthLinkPanel: (props: { url: string; expiresIn?: number | null; status: string }) => (
    <div
      data-role="auth-link-panel"
      data-url={props.url}
      data-expires={String(props.expiresIn ?? "")}
      data-status={props.status}
    />
  ),
}));

function renderLogin(agentId: string, props: Partial<RealLoginProps> = {}) {
  const agent = props.agent ?? AGENT_PLUGINS.find((item) => item.id === agentId)!;
  const onBack = props.onBack ?? vi.fn();
  const onClose = props.onClose ?? vi.fn();
  const onChanged = props.onChanged ?? vi.fn();
  const utils = render(
    <ExternalLogin
      agent={agent}
      onBack={onBack}
      onClose={onClose}
      onChanged={onChanged}
      {...props}
    />,
  );
  return { ...utils, agent, onBack, onClose, onChanged };
}

function modeSelect(): HTMLSelectElement {
  return document.querySelector<HTMLSelectElement>("#acc-mode")!;
}

function scopeSelect(): HTMLSelectElement {
  return document.querySelector<HTMLSelectElement>("#acc-scope-region")!;
}

function saveButton(): HTMLButtonElement {
  return document.querySelector<HTMLButtonElement>('[data-act="acc-save"]')!;
}

function testButton(): HTMLButtonElement {
  return document.querySelector<HTMLButtonElement>('[data-act="acc-test"]')!;
}

function pickMode(label: string) {
  fireEvent.change(modeSelect(), { target: { value: label } });
}

function setInput(id: string, value: string) {
  fireEvent.change(document.querySelector<HTMLInputElement>(`#${id}`)!, { target: { value } });
}

beforeEach(() => {
  vi.clearAllMocks();
  apiMocks.externalLoginWebviewOpen.mockResolvedValue({
    opened: true,
    url: "https://www.doubao.com/",
    label: "doubao-webview-label",
    provider: "doubao",
  });
  apiMocks.externalLoginWebviewClose.mockResolvedValue({ closed: true, label: "" });
  apiMocks.externalLoginWebviewHarvest.mockResolvedValue({ accountId: "doubao-1" });
  apiMocks.importExternalCreditDoubao.mockResolvedValue({ imported: true });
  apiMocks.importExternalCreditLoomy.mockResolvedValue({ imported: true });
  apiMocks.addExternalCreditAccount.mockResolvedValue({ id: "account-1" });
  apiMocks.sendExternalCreditLoomyCode.mockResolvedValue({ msgid: "loomy-msgid", cooldownMs: 60_000 });
  apiMocks.verifyExternalCreditLoomyCode.mockResolvedValue({ id: "loomy-1" });
  apiMocks.startExternalCreditLogin.mockResolvedValue({
    loginId: "raccoon-login-1",
    authorizeUrl: "https://auth.example/raccoon",
    port: 1234,
    expiresIn: 300,
  });
  apiMocks.pollExternalCreditLogin.mockResolvedValue({ status: "pending" });
  apiMocks.cancelExternalCreditLogin.mockResolvedValue({ ok: true });
  authMocks.openAuthPage.mockResolvedValue("auth-label-1");
  authMocks.closeAuthPage.mockResolvedValue(undefined);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("ExternalLogin · 平台方式与作用域", () => {
  it("三个平台各自渲染独立 #acc-mode 与约定的真实方式，单作用域自动选中", () => {
    const doubao = renderLogin("doubao");
    expect(scopeSelect().value).toBe("doubao-cn");
    expect(Array.from(modeSelect().options).map((o) => o.value)).toEqual([
      "应用内浏览器登录（推荐）",
      "粘贴 Cookie",
      "从本机豆包客户端导入",
    ]);
    expect(modeSelect().getAttribute("data-role")).toBe("add-account-mode");
    doubao.unmount();

    const loomy = renderLogin("loomy");
    expect(scopeSelect().value).toBe("loomy-cn");
    expect(Array.from(modeSelect().options).map((o) => o.value)).toEqual([
      "短信验证码登录（推荐）",
      "从本机 Loomy 客户端导入",
    ]);
    loomy.unmount();

    const raccoon = renderLogin("raccoon");
    expect(scopeSelect().value).toBe("raccoon-cn");
    expect(Array.from(modeSelect().options).map((o) => o.value)).toEqual([
      "网页授权登录（推荐）",
      "粘贴 xhx_token / Cookie",
    ]);
    raccoon.unmount();
  });

  it("initialScope 合法时沿用；非法时单作用域自动兜底", () => {
    const valid = renderLogin("doubao", { initialScope: "doubao-cn" });
    expect(scopeSelect().value).toBe("doubao-cn");
    valid.unmount();

    const invalid = renderLogin("doubao", { initialScope: "not-a-scope" });
    expect(scopeSelect().value).toBe("doubao-cn");
    invalid.unmount();
  });
});

describe("ExternalLogin · 豆包", () => {
  it("webview：打开 → 显示收割按钮 → 收割成功 → toast/notify/关窗/onClose", async () => {
    const { onChanged, onClose } = renderLogin("doubao");

    fireEvent.click(saveButton());
    await waitFor(() => expect(apiMocks.externalLoginWebviewOpen).toHaveBeenCalledWith("doubao"));

    const harvestBtn = await waitFor(() =>
      document.querySelector<HTMLButtonElement>('[data-act="doubao-harvest-webview"]'),
    );
    expect(harvestBtn).toBeTruthy();
    // 已打开后 footer 主按钮变为收割
    expect(saveButton().textContent).toContain("收割");

    fireEvent.click(harvestBtn!);
    await waitFor(() => expect(apiMocks.externalLoginWebviewHarvest).toHaveBeenCalledWith("doubao"));

    expect(toast.success).toHaveBeenCalledWith("豆包登录成功，凭据已收割");
    expect(onChanged).toHaveBeenCalledTimes(1);
    expect(apiMocks.externalLoginWebviewClose).toHaveBeenCalledWith("doubao-webview-label");
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("webview 已打开时点击 footer 主按钮直接执行收割", async () => {
    renderLogin("doubao");
    fireEvent.click(saveButton());
    await waitFor(() => expect(apiMocks.externalLoginWebviewOpen).toHaveBeenCalled());
    await waitFor(() => expect(document.querySelector('[data-act="doubao-harvest-webview"]')).toBeTruthy());

    fireEvent.click(saveButton());
    await waitFor(() => expect(apiMocks.externalLoginWebviewHarvest).toHaveBeenCalledWith("doubao"));
  });

  it("webview 开窗失败：api.asError 写入 error 与 toast，不进入已打开态", async () => {
    apiMocks.externalLoginWebviewOpen.mockRejectedValueOnce(new Error("应用内窗口创建失败"));
    renderLogin("doubao");

    fireEvent.click(saveButton());
    await waitFor(() => expect(toast.error).toHaveBeenCalledWith("应用内窗口创建失败"));
    expect(document.querySelector('.notice.bad[role="alert"]')!.textContent).toContain("应用内窗口创建失败");
    expect(document.querySelector('[data-act="doubao-harvest-webview"]')).toBeNull();
  });

  it("粘贴 Cookie：addExternalCreditAccount 参数正确（name=邮箱、credential=Cookie，不含 note）", async () => {
    const { onClose } = renderLogin("doubao");
    pickMode("粘贴 Cookie");

    expect(document.querySelector("#acc-email")).toBeTruthy();
    expect(document.querySelector("#acc-token")).toBeTruthy();
    setInput("acc-email", "doubao@example.com");
    setInput("acc-token", "sessionid=abc123;");
    setInput("acc-note", "不应被提交");

    fireEvent.click(saveButton());

    await waitFor(() =>
      expect(apiMocks.addExternalCreditAccount).toHaveBeenCalledWith({
        provider: "doubao",
        name: "doubao@example.com",
        credential: "sessionid=abc123;",
      }),
    );
    expect(toast.success).toHaveBeenCalledWith("豆包账号已添加");
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("本机导入成功且带 warning：toast.warning + notify + close", async () => {
    apiMocks.importExternalCreditDoubao.mockResolvedValueOnce({
      imported: true,
      warning: "余额暂未验证，凭据已入库",
    });
    const { onChanged, onClose } = renderLogin("doubao");
    pickMode("从本机豆包客户端导入");

    fireEvent.click(saveButton());

    await waitFor(() => expect(apiMocks.importExternalCreditDoubao).toHaveBeenCalledTimes(1));
    expect(toast.warning).toHaveBeenCalledWith("余额暂未验证，凭据已入库");
    expect(onChanged).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("本机导入失败：toast.error(result.problem) 且不关闭", async () => {
    apiMocks.importExternalCreditDoubao.mockResolvedValueOnce({
      imported: false,
      problem: "未找到本机豆包客户端",
    });
    const { onClose } = renderLogin("doubao");
    pickMode("从本机豆包客户端导入");

    fireEvent.click(saveButton());

    await waitFor(() => expect(toast.error).toHaveBeenCalledWith("未找到本机豆包客户端"));
    expect(onClose).not.toHaveBeenCalled();
  });
});

describe("ExternalLogin · Loomy", () => {
  it("短信：#acc-email 作为手机号，发码 → 校验成功 → notify + close", async () => {
    const { onChanged, onClose } = renderLogin("loomy");

    const phoneInput = document.querySelector<HTMLInputElement>("#acc-email")!;
    expect(phoneInput).toBeTruthy();
    expect(phoneInput.getAttribute("inputmode")).toBe("tel");
    expect(document.querySelector("#loomy-code")).toBeTruthy();
    expect(document.querySelector("#acc-token")).toBeNull();

    setInput("acc-email", "13800138000");
    fireEvent.click(document.querySelector('[data-act="loomy-send-code"]')!);

    await waitFor(() => expect(apiMocks.sendExternalCreditLoomyCode).toHaveBeenCalledWith("13800138000"));
    await waitFor(() => expect(apiMocks.sendExternalCreditLoomyCode).toHaveBeenCalledTimes(1));

    setInput("loomy-code", "123456");
    fireEvent.click(saveButton());

    await waitFor(() =>
      expect(apiMocks.verifyExternalCreditLoomyCode).toHaveBeenCalledWith({
        phone: "13800138000",
        code: "123456",
        msgid: "loomy-msgid",
      }),
    );
    expect(toast.success).toHaveBeenCalledWith("Loomy 登录成功");
    expect(onChanged).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("未发码直接提交：提示先发送验证码，不调用校验接口", async () => {
    renderLogin("loomy");
    setInput("acc-email", "13800138000");
    setInput("loomy-code", "123456");

    fireEvent.click(saveButton());

    await waitFor(() => expect(toast.error).toHaveBeenCalledWith("请先发送短信验证码"));
    expect(apiMocks.verifyExternalCreditLoomyCode).not.toHaveBeenCalled();
  });

  it("本机导入成功：toast + notify + close", async () => {
    const { onChanged, onClose } = renderLogin("loomy");
    pickMode("从本机 Loomy 客户端导入");

    fireEvent.click(saveButton());

    await waitFor(() => expect(apiMocks.importExternalCreditLoomy).toHaveBeenCalledTimes(1));
    expect(toast.success).toHaveBeenCalledWith("已从本机 Loomy 客户端导入");
    expect(onChanged).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("本机导入失败：toast.error(result.problem) 且不关闭", async () => {
    apiMocks.importExternalCreditLoomy.mockResolvedValueOnce({ imported: false, problem: "未找到 Loomy 客户端" });
    const { onClose } = renderLogin("loomy");
    pickMode("从本机 Loomy 客户端导入");

    fireEvent.click(saveButton());

    await waitFor(() => expect(toast.error).toHaveBeenCalledWith("未找到 Loomy 客户端"));
    expect(onClose).not.toHaveBeenCalled();
  });
});

describe("ExternalLogin · 小浣熊", () => {
  it("网页授权：start → openAuthPage → poll pending/done → closeAuthPage/toast/notify/onClose", async () => {
    vi.useFakeTimers();
    try {
      const { onChanged, onClose } = renderLogin("raccoon");

      fireEvent.click(saveButton()); // 开始网页授权
      await vi.advanceTimersByTimeAsync(0);

      expect(apiMocks.startExternalCreditLogin).toHaveBeenCalledTimes(1);
      expect(authMocks.openAuthPage).toHaveBeenCalledWith("external-raccoon", "https://auth.example/raccoon");

      const panel = document.querySelector<HTMLElement>('[data-role="auth-link-panel"]')!;
      expect(panel).toBeTruthy();
      expect(panel.getAttribute("data-url")).toBe("https://auth.example/raccoon");
      expect(panel.getAttribute("data-expires")).toBe("300");
      expect(panel.getAttribute("data-status")).toBe("waiting");

      apiMocks.pollExternalCreditLogin
        .mockResolvedValueOnce({ status: "pending" })
        .mockResolvedValueOnce({ status: "done" });

      await vi.advanceTimersByTimeAsync(1500);
      await vi.advanceTimersByTimeAsync(1500);
      await vi.advanceTimersByTimeAsync(0);

      expect(apiMocks.pollExternalCreditLogin).toHaveBeenCalledWith("raccoon-login-1");
      expect(authMocks.closeAuthPage).toHaveBeenCalledWith("auth-label-1");
      expect(toast.success).toHaveBeenCalledWith("小浣熊网页授权成功");
      expect(onChanged).toHaveBeenCalledTimes(1);
      expect(onClose).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("网页授权 failed：设 error，面板状态 expired，不关闭", async () => {
    vi.useFakeTimers();
    try {
      renderLogin("raccoon");
      fireEvent.click(saveButton());
      await vi.advanceTimersByTimeAsync(0);

      apiMocks.pollExternalCreditLogin.mockResolvedValueOnce({ status: "failed", error: "用户拒绝授权" });
      await vi.advanceTimersByTimeAsync(1500);
      await vi.advanceTimersByTimeAsync(0);

      expect(document.querySelector('.notice.bad[role="alert"]')!.textContent).toContain("用户拒绝授权");
      expect(document.querySelector('[data-role="auth-link-panel"]')!.getAttribute("data-status")).toBe("expired");
      expect(toast.error).toHaveBeenCalledWith("用户拒绝授权");
    } finally {
      vi.useRealTimers();
    }
  });

  it("未终态卸载：停轮询、closeAuthPage、cancelExternalCreditLogin(loginId)", async () => {
    vi.useFakeTimers();
    try {
      const { unmount } = renderLogin("raccoon");
      fireEvent.click(saveButton());
      await vi.advanceTimersByTimeAsync(0);
      expect(apiMocks.startExternalCreditLogin).toHaveBeenCalledTimes(1);

      unmount();

      expect(authMocks.closeAuthPage).toHaveBeenCalledWith("auth-label-1");
      expect(apiMocks.cancelExternalCreditLogin).toHaveBeenCalledWith("raccoon-login-1");
    } finally {
      vi.useRealTimers();
    }
  });

  it("切走网页授权模式：清理轮询 / 授权窗 / 取消接收器", async () => {
    vi.useFakeTimers();
    try {
      renderLogin("raccoon");
      fireEvent.click(saveButton());
      await vi.advanceTimersByTimeAsync(0);

      pickMode("粘贴 xhx_token / Cookie");

      expect(authMocks.closeAuthPage).toHaveBeenCalledWith("auth-label-1");
      expect(apiMocks.cancelExternalCreditLogin).toHaveBeenCalledWith("raccoon-login-1");
      expect(document.querySelector('[data-role="auth-link-panel"]')).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("粘贴：addExternalCreditAccount 含 refreshCredential", async () => {
    const { onClose } = renderLogin("raccoon");
    pickMode("粘贴 xhx_token / Cookie");

    expect(document.querySelector("#acc-email")).toBeTruthy();
    expect(document.querySelector("#acc-token")).toBeTruthy();
    expect(document.querySelector("#acc-refresh-token")).toBeTruthy();

    setInput("acc-email", "raccoon@example.com");
    setInput("acc-token", "xhx-token-1");
    setInput("acc-refresh-token", "refresh-1");

    fireEvent.click(saveButton());

    await waitFor(() =>
      expect(apiMocks.addExternalCreditAccount).toHaveBeenCalledWith({
        provider: "raccoon",
        name: "raccoon@example.com",
        credential: "xhx-token-1",
        refreshCredential: "refresh-1",
      }),
    );
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("粘贴：refresh 留空时请求体不带 refreshCredential 键", async () => {
    renderLogin("raccoon");
    pickMode("粘贴 xhx_token / Cookie");
    setInput("acc-email", "raccoon@example.com");
    setInput("acc-token", "xhx-token-1");

    fireEvent.click(saveButton());

    await waitFor(() => expect(apiMocks.addExternalCreditAccount).toHaveBeenCalledTimes(1));
    const arg = apiMocks.addExternalCreditAccount.mock.calls[0][0];
    expect(arg).toEqual({
      provider: "raccoon",
      name: "raccoon@example.com",
      credential: "xhx-token-1",
    });
    expect("refreshCredential" in arg).toBe(false);
  });
});

describe("ExternalLogin · 校验与测通预检", () => {
  it("缺 scope：主按钮与测通均报错，且不发起任何平台请求", () => {
    const agent = { ...AGENT_PLUGINS.find((item) => item.id === "doubao")!, accountScopes: [] };
    renderLogin("doubao", { agent });

    expect(scopeSelect().value).toBe("");

    fireEvent.click(saveButton());
    expect(toast.error).toHaveBeenLastCalledWith("请先选择所属区域 / 作用域");
    expect(apiMocks.externalLoginWebviewOpen).not.toHaveBeenCalled();

    fireEvent.click(testButton());
    expect(toast.error).toHaveBeenLastCalledWith("请先选择所属区域 / 作用域");
    expect(apiMocks.externalLoginWebviewOpen).not.toHaveBeenCalled();
  });

  it("豆包粘贴邮箱格式无效：报错且不保存", () => {
    renderLogin("doubao");
    pickMode("粘贴 Cookie");
    setInput("acc-email", "not-an-email");
    setInput("acc-token", "cookie");

    fireEvent.click(saveButton());

    expect(toast.error).toHaveBeenCalledWith("请填写有效邮箱");
    expect(apiMocks.addExternalCreditAccount).not.toHaveBeenCalled();
  });

  it("小浣熊粘贴邮箱格式无效：报错且不保存", () => {
    renderLogin("raccoon");
    pickMode("粘贴 xhx_token / Cookie");
    setInput("acc-email", "no-at-sign");
    setInput("acc-token", "token");

    fireEvent.click(saveButton());

    expect(toast.error).toHaveBeenCalledWith("请填写有效邮箱");
    expect(apiMocks.addExternalCreditAccount).not.toHaveBeenCalled();
  });

  it("豆包 webview 未开始时测通：给「将打开…」预检提示，不发网络请求", () => {
    renderLogin("doubao");
    fireEvent.click(testButton());

    const notice = document.querySelector<HTMLElement>('[data-role="login-test-notice"]')!;
    expect(notice.textContent).toContain("将打开应用内浏览器");
    expect(apiMocks.externalLoginWebviewOpen).not.toHaveBeenCalled();
  });

  it("小浣熊网页授权未开始时测通：给「将打开…」预检提示，不发网络请求", () => {
    renderLogin("raccoon");
    fireEvent.click(testButton());

    const notice = document.querySelector<HTMLElement>('[data-role="login-test-notice"]')!;
    expect(notice.textContent).toContain("将打开小浣熊网页授权页");
    expect(apiMocks.startExternalCreditLogin).not.toHaveBeenCalled();
  });

  it("Loomy 短信模式缺验证码时测通：失败提示且不调校验", () => {
    renderLogin("loomy");
    setInput("acc-email", "13800138000");

    fireEvent.click(testButton());

    expect(toast.error).toHaveBeenCalledWith("请填写短信验证码");
    expect(apiMocks.verifyExternalCreditLoomyCode).not.toHaveBeenCalled();
  });

  it("豆包粘贴测通：邮箱 / Cookie 齐全时给通过预检，不调用保存接口", () => {
    renderLogin("doubao");
    pickMode("粘贴 Cookie");
    setInput("acc-email", "doubao@example.com");
    setInput("acc-token", "cookie");

    fireEvent.click(testButton());

    const notice = document.querySelector<HTMLElement>('[data-role="login-test-notice"]')!;
    expect(notice.textContent).toContain("校验通过");
    expect(apiMocks.addExternalCreditAccount).not.toHaveBeenCalled();
  });
});

describe("ExternalLogin · 清理", () => {
  it("Loomy 发码后卸载：冷却 timer 被清理，不抛错", async () => {
    vi.useFakeTimers();
    try {
      const { unmount } = renderLogin("loomy");
      setInput("acc-email", "13800138000");
      fireEvent.click(document.querySelector('[data-act="loomy-send-code"]')!);
      await vi.advanceTimersByTimeAsync(0);
      expect(apiMocks.sendExternalCreditLoomyCode).toHaveBeenCalledTimes(1);

      unmount();
      await vi.advanceTimersByTimeAsync(70_000);
    } finally {
      vi.useRealTimers();
    }
  });

  it("返回按钮清理小浣熊授权流程后调用 onBack", async () => {
    vi.useFakeTimers();
    try {
      const { onBack } = renderLogin("raccoon");
      fireEvent.click(saveButton());
      await vi.advanceTimersByTimeAsync(0);

      fireEvent.click(document.querySelector('[data-act="login-back-to-agents"]')!);

      expect(apiMocks.cancelExternalCreditLogin).toHaveBeenCalledWith("raccoon-login-1");
      expect(onBack).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });
});
