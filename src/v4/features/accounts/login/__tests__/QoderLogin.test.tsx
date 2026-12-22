// @vitest-environment jsdom
// QoderLogin（真实模式第 2 步）行为测试。
//
// Mock 边界：
// - `@/lib/api`：五个 Qoder 网络函数统一 vi.fn，用例内按需 mockResolvedValue / Once；
//   保留 asError 等纯函数（错误文案经 api.asError 归一）。
// - `@/lib/auth-open`：openAuthPage 返回固定 label，closeAuthPage 记录调用。
// - `sonner`：toast 及其 success/error/warning/info/message 全部桩化。
// - `@/components/auth-link-panel`：桩组件，只记录 url / expiresIn / status，
//   避免 qrcode 与倒计时在 jsdom 里引入噪声。
//
// 覆盖：OAuth 成功全链路（start→open→poll done→备注→onChanged→主按钮关闭）、
// 等待面板与失败重试、卸载 / 切作用域关窗停轮询、PAT 成功与非法前缀 / 缺邮箱、
// 导入 imported=0 不关闭 / 成功关闭、缺 scope 校验、测通预检。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";

import { QoderLogin } from "../QoderLogin";
import type { RealLoginProps } from "../shared";
import { AGENT_PLUGINS } from "../../../plugins/agent-plugins";
import { closeAuthPage, openAuthPage } from "@/lib/auth-open";
import { toast } from "sonner";

const apiMocks = vi.hoisted(() => ({
  qoderOauthStart: vi.fn(),
  qoderOauthStatus: vi.fn(),
  qoderImportPat: vi.fn(),
  qoderImportLocal: vi.fn(),
  qoderSetAccountRemark: vi.fn(),
}));

vi.mock("@/lib/api", async () => {
  const actual = await vi.importActual<typeof import("@/lib/api")>("@/lib/api");
  return { ...actual, ...apiMocks };
});

vi.mock("@/lib/auth-open", () => ({
  openAuthPage: vi.fn(async () => "auth-label-1"),
  closeAuthPage: vi.fn(async () => undefined),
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

vi.mock("@/components/auth-link-panel", () => ({
  AuthLinkPanel: (props: { url: string; expiresIn?: number | null; status: string }) => (
    <div
      data-testid="auth-link-panel"
      data-url={props.url}
      data-expires-in={String(props.expiresIn ?? "")}
      data-status={props.status}
    />
  ),
}));

const qoderAgent = AGENT_PLUGINS.find((p) => p.id === "qoder")!;

const OAUTH_MODE = "浏览器 OAuth 登录（推荐）";
const PAT_MODE = "粘贴 PAT";
const IMPORT_MODE = "导入已有凭据文件";

function renderLogin(props: Partial<RealLoginProps> = {}) {
  const onBack = props.onBack ?? vi.fn();
  const onClose = props.onClose ?? vi.fn();
  const onChanged = props.onChanged ?? vi.fn();
  const utils = render(
    <QoderLogin
      agent={qoderAgent}
      onBack={onBack}
      onClose={onClose}
      onChanged={onChanged}
      {...props}
    />,
  );
  return { ...utils, onBack, onClose, onChanged };
}

const scopeSelect = () => document.querySelector<HTMLSelectElement>("#acc-scope-region")!;
const modeSelect = () => document.querySelector<HTMLSelectElement>("#acc-mode")!;
const emailInput = () => document.querySelector<HTMLInputElement>("#acc-email")!;
const noteInput = () => document.querySelector<HTMLInputElement>("#acc-note")!;
const tokenInput = () => document.querySelector<HTMLInputElement>("#acc-token")!;
const saveBtn = () => document.querySelector<HTMLButtonElement>('[data-act="acc-save"]')!;
const testBtn = () => document.querySelector<HTMLButtonElement>('[data-act="acc-test"]')!;
const errorBox = () => document.querySelector('.notice.bad[role="alert"]');
const testNotice = () => document.querySelector('[data-role="login-test-notice"]');
const authPanel = () => document.querySelector('[data-testid="auth-link-panel"]');

function selectScope(value: string) {
  fireEvent.change(scopeSelect(), { target: { value } });
}
function selectMode(value: string) {
  fireEvent.change(modeSelect(), { target: { value } });
}

beforeEach(() => {
  vi.clearAllMocks();
  apiMocks.qoderOauthStart.mockResolvedValue({
    loginId: "L1",
    verificationUri: "https://auth.example/qoder-cn",
    expiresIn: 300,
  });
  apiMocks.qoderOauthStatus.mockResolvedValue({ done: false });
  apiMocks.qoderImportPat.mockResolvedValue({ imported: 1, updated: 0, uid: "u-pat" });
  apiMocks.qoderImportLocal.mockResolvedValue({ imported: 1, updated: 0, uid: "u-imp" });
  apiMocks.qoderSetAccountRemark.mockResolvedValue({ ok: true });
  vi.mocked(openAuthPage).mockResolvedValue("auth-label-1");
  vi.mocked(closeAuthPage).mockResolvedValue(undefined);
});

afterEach(() => cleanup());

describe("QoderLogin · 渲染与初始态", () => {
  it("渲染 3 种登录方式；邮箱 / 备注始终存在；OAuth 默认无 #acc-token，非 OAuth 出现", () => {
    renderLogin();

    const modeSel = modeSelect();
    expect(modeSel.getAttribute("data-role")).toBe("add-account-mode");
    expect(Array.from(modeSel.options).map((o) => o.textContent)).toEqual([
      OAUTH_MODE,
      PAT_MODE,
      IMPORT_MODE,
    ]);
    expect(modeSel.value).toBe(OAUTH_MODE);

    expect(emailInput()).toBeTruthy();
    expect(noteInput()).toBeTruthy();
    expect(tokenInput()).toBeNull();

    selectMode(PAT_MODE);
    expect(tokenInput()).toBeTruthy();
    selectMode(IMPORT_MODE);
    expect(tokenInput()).toBeTruthy();
  });

  it("initialScope 合法时预选；不属于 qoder 的非法值保持空选", () => {
    const first = renderLogin({ initialScope: "qoder-global" });
    expect(scopeSelect().value).toBe("qoder-global");
    first.unmount();

    renderLogin({ initialScope: "wb-cn" });
    expect(scopeSelect().value).toBe("");
  });
});

describe("QoderLogin · OAuth 真实链路", () => {
  it("成功：start→openAuthPage→poll done→写备注→onChanged→采集展示；主按钮 toast 并关闭", async () => {
    apiMocks.qoderOauthStatus.mockResolvedValueOnce({
      done: true,
      result: { uid: "u1", nickname: "QoderUser", name: "qoder-user" },
    });
    const { onClose, onChanged } = renderLogin();

    selectScope("qoder-cn");
    fireEvent.change(noteInput(), { target: { value: "团队号" } });
    fireEvent.click(saveBtn());

    await waitFor(() => expect(apiMocks.qoderOauthStart).toHaveBeenCalledWith("qoder-cn"));
    expect(openAuthPage).toHaveBeenCalledWith("qoder-qoder-cn", "https://auth.example/qoder-cn");

    await waitFor(() =>
      expect(apiMocks.qoderOauthStatus).toHaveBeenCalledWith("qoder-cn", "L1"),
    );
    await waitFor(() => expect(closeAuthPage).toHaveBeenCalledWith("auth-label-1"));
    expect(apiMocks.qoderSetAccountRemark).toHaveBeenCalledWith("qoder-cn", "u1", "团队号");
    expect(onChanged).toHaveBeenCalledTimes(1);

    const collected = document.querySelector('[data-role="qoder-oauth-collected"]');
    expect(collected).toBeTruthy();
    expect(collected!.textContent).toContain("QoderUser");
    expect(collected!.textContent).toContain("u1");

    fireEvent.click(saveBtn());
    expect(toast.success).toHaveBeenCalledWith(expect.stringContaining("QoderUser"));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("等待中渲染 AuthLinkPanel（waiting）；主按钮提示完成登录且不重复发起", async () => {
    const { onClose } = renderLogin();
    selectScope("qoder-global");
    fireEvent.click(saveBtn());

    await waitFor(() => expect(apiMocks.qoderOauthStart).toHaveBeenCalledWith("qoder-global"));
    await waitFor(() => expect(authPanel()).toBeTruthy());
    expect(authPanel()!.getAttribute("data-status")).toBe("waiting");
    expect(authPanel()!.getAttribute("data-url")).toBe("https://auth.example/qoder-cn");

    // 等待中点击主按钮：只提示，不重复发起。
    fireEvent.click(saveBtn());
    expect(toast.info).toHaveBeenCalledWith("请先在新打开的授权页完成登录");
    expect(apiMocks.qoderOauthStart).toHaveBeenCalledTimes(1);
    expect(onClose).not.toHaveBeenCalled();
  });

  it("OAuth done 无 result：展示错误与 expired 面板；再次点击重新发起并先关旧窗", async () => {
    apiMocks.qoderOauthStatus.mockResolvedValueOnce({ done: true, error: "用户拒绝授权" });
    renderLogin();
    selectScope("qoder-cn");
    fireEvent.click(saveBtn());

    await waitFor(() => expect(errorBox()?.textContent).toContain("用户拒绝授权"));
    expect(authPanel()!.getAttribute("data-status")).toBe("expired");

    fireEvent.click(saveBtn());
    await waitFor(() => expect(apiMocks.qoderOauthStart).toHaveBeenCalledTimes(2));
    expect(closeAuthPage).toHaveBeenCalled();
  });

  it("卸载时关闭授权窗并停止轮询", async () => {
    const { unmount } = renderLogin();
    selectScope("qoder-cn");
    fireEvent.click(saveBtn());
    await waitFor(() => expect(openAuthPage).toHaveBeenCalled());

    unmount();
    expect(closeAuthPage).toHaveBeenCalledWith("auth-label-1");
  });

  it("等待中切换作用域：关闭授权窗并卸载授权面板", async () => {
    renderLogin();
    selectScope("qoder-cn");
    fireEvent.click(saveBtn());
    await waitFor(() => expect(authPanel()).toBeTruthy());

    selectScope("qoder-global");
    expect(closeAuthPage).toHaveBeenCalled();
    expect(authPanel()).toBeNull();
    expect(apiMocks.qoderOauthStart).toHaveBeenCalledTimes(1);
  });
});

describe("QoderLogin · 粘贴 PAT", () => {
  it("成功：参数（scope/pat/email）、备注、onChanged、toast 汇总并关闭", async () => {
    const { onClose, onChanged } = renderLogin();
    selectScope("qoder-cn");
    selectMode(PAT_MODE);

    fireEvent.change(emailInput(), { target: { value: "pat@example.com" } });
    fireEvent.change(tokenInput(), { target: { value: "pt-abc123" } });
    fireEvent.change(noteInput(), { target: { value: "PAT 备注" } });
    fireEvent.click(saveBtn());

    await waitFor(() =>
      expect(apiMocks.qoderImportPat).toHaveBeenCalledWith("qoder-cn", "pt-abc123", "pat@example.com"),
    );
    expect(apiMocks.qoderSetAccountRemark).toHaveBeenCalledWith("qoder-cn", "u-pat", "PAT 备注");
    expect(onChanged).toHaveBeenCalledTimes(1);
    expect(toast.success).toHaveBeenCalledWith(expect.stringContaining("新增 1 条"));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("非法前缀：报错且不调用导入、不关闭", () => {
    const { onClose } = renderLogin();
    selectScope("qoder-cn");
    selectMode(PAT_MODE);
    fireEvent.change(emailInput(), { target: { value: "a@b.com" } });
    fireEvent.change(tokenInput(), { target: { value: "bad-token" } });
    fireEvent.click(saveBtn());

    expect(errorBox()?.textContent).toContain("PAT 应以 pt- 开头");
    expect(apiMocks.qoderImportPat).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("邮箱无效：报错且不调用导入", () => {
    const { onClose } = renderLogin();
    selectScope("qoder-cn");
    selectMode(PAT_MODE);
    fireEvent.change(tokenInput(), { target: { value: "pt-ok" } });
    fireEvent.change(emailInput(), { target: { value: "not-an-email" } });
    fireEvent.click(saveBtn());

    expect(errorBox()?.textContent).toContain("请填写有效邮箱");
    expect(apiMocks.qoderImportPat).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
  });
});

describe("QoderLogin · 导入已有凭据文件", () => {
  it("imported+updated=0：展示 problems 详情、toast 且不关闭抽屉", async () => {
    apiMocks.qoderImportLocal.mockResolvedValueOnce({
      imported: 0,
      updated: 0,
      problems: [
        { kind: "local", label: "Qoder 客户端", state: "missing", detail: "未检测到已登录客户端" },
      ],
      failed: [],
    });
    const { onClose } = renderLogin();
    selectScope("qoder-cn");
    selectMode(IMPORT_MODE);
    fireEvent.click(saveBtn());

    await waitFor(() => expect(apiMocks.qoderImportLocal).toHaveBeenCalledWith("qoder-cn"));
    expect(errorBox()?.textContent).toContain("未检测到已登录客户端");
    expect(toast.message).toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("成功：写备注、onChanged、toast 汇总并关闭", async () => {
    apiMocks.qoderImportLocal.mockResolvedValueOnce({ imported: 1, updated: 1, uid: "u-imp" });
    const { onClose, onChanged } = renderLogin();
    selectScope("qoder-global");
    selectMode(IMPORT_MODE);
    fireEvent.change(noteInput(), { target: { value: "导入备注" } });
    fireEvent.click(saveBtn());

    await waitFor(() => expect(apiMocks.qoderImportLocal).toHaveBeenCalledWith("qoder-global"));
    expect(apiMocks.qoderSetAccountRemark).toHaveBeenCalledWith("qoder-global", "u-imp", "导入备注");
    expect(onChanged).toHaveBeenCalledTimes(1);
    expect(toast.success).toHaveBeenCalledWith(expect.stringContaining("新增 1 条，更新 1 条"));
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});

describe("QoderLogin · 缺 scope 校验", () => {
  it("三种模式未选作用域均报错且不发网络请求", () => {
    renderLogin();

    fireEvent.click(saveBtn()); // OAuth 默认模式
    expect(errorBox()?.textContent).toContain("所属区域 / 作用域");
    expect(apiMocks.qoderOauthStart).not.toHaveBeenCalled();

    selectMode(PAT_MODE);
    fireEvent.click(saveBtn());
    expect(errorBox()?.textContent).toContain("所属区域 / 作用域");
    expect(apiMocks.qoderImportPat).not.toHaveBeenCalled();

    selectMode(IMPORT_MODE);
    fireEvent.click(saveBtn());
    expect(errorBox()?.textContent).toContain("所属区域 / 作用域");
    expect(apiMocks.qoderImportLocal).not.toHaveBeenCalled();
  });
});

describe("QoderLogin · 测通 onTest", () => {
  it("缺 scope 报错；OAuth 只提示可启动不发请求；PAT 邮箱 / 前缀 / 预检；导入给提示", () => {
    renderLogin();

    // 1) 缺 scope（OAuth）
    fireEvent.click(testBtn());
    expect(testNotice()?.textContent).toContain("所属区域 / 作用域");
    expect(apiMocks.qoderOauthStart).not.toHaveBeenCalled();

    // 2) 选 scope 后 OAuth 可启动提示，不发起网络请求
    selectScope("qoder-cn");
    fireEvent.click(testBtn());
    expect(testNotice()?.textContent).toContain("OAuth 可启动");
    expect(apiMocks.qoderOauthStart).not.toHaveBeenCalled();

    // 3) PAT 模式：缺邮箱 → 邮箱校验
    selectMode(PAT_MODE);
    fireEvent.click(testBtn());
    expect(testNotice()?.textContent).toContain("请填写有效邮箱");

    // 4) 邮箱合法但前缀错误
    fireEvent.change(emailInput(), { target: { value: "a@b.com" } });
    fireEvent.change(tokenInput(), { target: { value: "bad" } });
    fireEvent.click(testBtn());
    expect(testNotice()?.textContent).toContain("PAT 应以 pt- 开头");

    // 5) 全部合法 → 预检通过，不发导入请求
    fireEvent.change(tokenInput(), { target: { value: "pt-ok" } });
    fireEvent.click(testBtn());
    expect(testNotice()?.textContent).toContain("PAT 格式预检通过");
    expect(apiMocks.qoderImportPat).not.toHaveBeenCalled();

    // 6) 导入模式：scope 合法后给提示，不发请求
    selectMode(IMPORT_MODE);
    fireEvent.click(testBtn());
    expect(testNotice()?.textContent).toContain("导入");
    expect(apiMocks.qoderImportLocal).not.toHaveBeenCalled();
  });
});
