// @vitest-environment jsdom
// 第七轮（用户指示 2026-12-20）：账号页「登录 / 添加账号」抽屉改为两步式登录选择器。
// 覆盖：6 个账号型 Agent 官方 logo 齐全且顺序一致；关闭插件仍列出并置灰；点击 logo 进入第 2 步
// （作用域 / 登录方式 / 字段 / 钩子）；返回重选；校验与保存分支（未选作用域 / 邮箱无效 / 重复账号 / 成功）；
// 单 scope 外部平台自动选中 + 只读 notice；真实模式第 2 步走聚合账号页入口。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { MemoryRouter, useLocation } from "react-router-dom";
import { toast } from "sonner";

import { AddAccountDrawer, LOGIN_MODES } from "../AddAccountDrawer";
import { useV4Store } from "../../../store";
import { useAgentPluginStore } from "../../plugins/useAgentPluginStore";
import { defaultAgentEnabled } from "../../plugins/agent-filter";

const apiMocks = vi.hoisted(() => ({
  isDemoMode: vi.fn(() => true),
}));
vi.mock("@/lib/api", async () => {
  const actual = await vi.importActual<typeof import("@/lib/api")>("@/lib/api");
  return { ...actual, isDemoMode: apiMocks.isDemoMode };
});

vi.mock("sonner", () => ({
  toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn(), warning: vi.fn(), info: vi.fn() }),
}));

const deviceMocks = vi.hoisted(() => ({
  startDeviceLogin: vi.fn(),
  pollDeviceLogin: vi.fn(),
}));
vi.mock("@/lib/api/upstream-accounts", () => ({
  startDeviceLogin: deviceMocks.startDeviceLogin,
  pollDeviceLogin: deviceMocks.pollDeviceLogin,
}));

function LocationProbe() {
  const loc = useLocation();
  return <div data-role="loc">{loc.pathname}</div>;
}

function renderDrawer(
  onClose = vi.fn(),
  options: {
    initial?: { agentId?: string; scope?: string; accountName?: string; relogin?: boolean };
    onChanged?: () => void;
  } = {},
) {
  const utils = render(
    <MemoryRouter initialEntries={["/v4/accounts"]}>
      <AddAccountDrawer onClose={onClose} onChanged={options.onChanged} initial={options.initial} />
      <LocationProbe />
    </MemoryRouter>,
  );
  return { ...utils, onClose };
}

function options(): HTMLButtonElement[] {
  return Array.from(document.querySelectorAll<HTMLButtonElement>('[data-role="login-agent-option"]'));
}

function pickAgent(id: string) {
  const btn = document.querySelector<HTMLButtonElement>(`[data-act="login-pick-agent|${id}"]`);
  expect(btn).toBeTruthy();
  fireEvent.click(btn!);
}

beforeEach(() => {
  vi.clearAllMocks();
  apiMocks.isDemoMode.mockReturnValue(true);
  useAgentPluginStore.setState({ enabled: defaultAgentEnabled() });
  useV4Store.setState({ accountOverrides: {}, drawer: null });
});

afterEach(() => cleanup());

describe("AddAccountDrawer · 第 1 步：Agent logo 网格", () => {
  it("列出全部可登录 Agent（6 账号型 + 图2 的 10 个客户端，顺序同注册表），每块用官方 logo 图片而非 glyph/monogram", () => {
    renderDrawer();
    const grid = document.querySelector('[data-role="login-agent-grid"]');
    expect(grid).toBeTruthy();

    const btns = options();
    expect(btns.map((b) => b.getAttribute("data-agent"))).toEqual([
      "workbuddy", "trae", "qoder", "doubao", "loomy", "raccoon",
      "kimi", "zcode", "codebuddy", "gemini", "copilot", "pi", "grokbuild", "mcode", "agy", "omp",
    ]);
    for (const b of btns) {
      const logo = b.querySelector(".agp-logo");
      expect(logo).toBeTruthy();
      expect(logo!.getAttribute("data-logo")).toBe(b.getAttribute("data-agent"));
      const img = logo!.querySelector("img");
      expect(img).toBeTruthy();
      expect(img!.getAttribute("src")).toMatch(/^data:image\//);
    }
    // 三种多 scope 平台 + 三种外部只读平台辅助小字
    expect(btns[0].textContent).toContain("WorkBuddy");
    expect(btns[0].textContent).toContain("2 个区域");
    expect(btns[3].textContent).toContain("豆包");
    expect(btns[3].textContent).toContain("外部只读");
    // 接入客户端瓦片标注 2API
    expect(btns[6].textContent).toContain("Kimi");
    expect(btns[6].textContent).toContain("2API");
    // 第 1 步不展示登录方式与保存按钮
    expect(document.querySelector("#acc-mode")).toBeNull();
    expect(document.querySelector('[data-act="acc-save"]')).toBeNull();
  });

  it("插件已关闭的 Agent 仍列出，置灰标注「插件已关闭」，点击不进入第 2 步并可提示去扩展打开", () => {
    const enabled = { ...defaultAgentEnabled(), qoder: false };
    useAgentPluginStore.setState({ enabled });
    renderDrawer();

    expect(options()).toHaveLength(16);
    const qoder = document.querySelector<HTMLButtonElement>('[data-act="login-pick-agent|qoder"]')!;
    expect(qoder.getAttribute("aria-disabled")).toBe("true");
    expect(qoder.className).toContain("is-off");
    expect(qoder.textContent).toContain("插件已关闭");
    expect(qoder.querySelector(".agp-logo")!.className).toContain("is-off");

    fireEvent.click(qoder);
    expect(document.querySelector('[data-role="login-agent-step2"]')).toBeNull();
    expect(document.querySelector("#acc-mode")).toBeNull();
    const notice = document.querySelector('[data-role="login-plugin-off-notice"]');
    expect(notice).toBeTruthy();
    expect(notice!.textContent).toContain("插件已关闭");
    expect(document.querySelector('[data-act="login-go-plugins"]')).toBeTruthy();
    expect(toast).toHaveBeenCalled();
  });

  it("真实模式第一步同样是全部可登录 Agent 的 logo 网格", () => {
    apiMocks.isDemoMode.mockReturnValue(false);
    renderDrawer();
    expect(options()).toHaveLength(16);
    expect(document.querySelector('[data-role="login-agent-grid"]')).toBeTruthy();
  });
});

describe("AddAccountDrawer · 第 2 步：登录方式与字段", () => {
  it("点击 WorkBuddy 后显示头部 logo+名称、双作用域、3 种登录方式、字段与既有钩子；切非 OAuth 出现 #acc-token", () => {
    renderDrawer();
    pickAgent("workbuddy");

    const step2 = document.querySelector('[data-role="login-agent-step2"]');
    expect(step2).toBeTruthy();
    expect(step2!.getAttribute("data-agent")).toBe("workbuddy");

    const head = document.querySelector('[data-role="login-selected-agent"]')!;
    expect(head.textContent).toContain("WorkBuddy");
    expect(head.querySelector(".agp-logo")!.getAttribute("data-logo")).toBe("workbuddy");

    const scopeSel = document.querySelector<HTMLSelectElement>("#acc-scope-region")!;
    expect(scopeSel.getAttribute("data-role")).toBe("add-account-region");
    expect(scopeSel.getAttribute("data-testid")).toBe("add-account-scope");
    expect(Array.from(scopeSel.options).map((o) => o.value)).toEqual(["", "wb-cn", "wb-global"]);
    expect(scopeSel.value).toBe("");

    const modeSel = document.querySelector<HTMLSelectElement>("#acc-mode")!;
    expect(Array.from(modeSel.options).map((o) => o.value)).toEqual([...LOGIN_MODES]);
    expect(modeSel.value).toBe(LOGIN_MODES[0]);
    expect(document.querySelector("#acc-token")).toBeNull();

    fireEvent.change(modeSel, { target: { value: LOGIN_MODES[1] } });
    expect(document.querySelector("#acc-token")).toBeTruthy();
    expect(document.querySelector('[data-role="login-agent-hint"]')!.textContent).toContain("粘贴 refresh token / cookie");

    expect(document.querySelector("#acc-email")).toBeTruthy();
    expect(document.querySelector("#acc-note")).toBeTruthy();
    expect(document.querySelector('[data-act="acc-test"]')).toBeTruthy();
    const save = document.querySelector('[data-act="acc-save"]')!;
    expect(save.getAttribute("data-testid")).toBe("confirm-add-account");
    expect(document.querySelector('[data-act="login-back-to-agents"]')).toBeTruthy();
  });

  it("「← 重选 Agent」返回第 1 步 logo 网格", () => {
    renderDrawer();
    pickAgent("trae");
    expect(document.querySelector('[data-role="login-agent-step2"]')).toBeTruthy();

    fireEvent.click(document.querySelector('[data-act="login-back-to-agents"]')!);
    expect(document.querySelector('[data-role="login-agent-step2"]')).toBeNull();
    expect(document.querySelector('[data-role="login-agent-grid"]')).toBeTruthy();
    expect(options()).toHaveLength(16);
  });

  it("单 scope 外部平台（豆包）自动选中唯一作用域，并保留外部只读聚合 notice", () => {
    renderDrawer();
    pickAgent("doubao");

    const scopeSel = document.querySelector<HTMLSelectElement>("#acc-scope-region")!;
    expect(scopeSel.value).toBe("doubao-cn");
    expect(Array.from(scopeSel.options).map((o) => o.value)).toEqual(["", "doubao-cn"]);
    expect(document.body.textContent).toContain("只读聚合");
    expect(document.body.textContent).toContain("不参与平台签到或网关账号池");
  });
});

describe("AddAccountDrawer · 校验、测通与保存", () => {
  it("未选作用域 / 邮箱无效 / 重复账号 → 报错 toast 且不保存；成功写 accountOverrides + addAudit + toast + 关闭", () => {
    const addAudit = vi.fn();
    useV4Store.setState({ accountOverrides: {}, addAudit });
    const { onClose } = renderDrawer();
    pickAgent("qoder");

    // 1) 未选作用域
    fireEvent.click(document.querySelector('[data-act="acc-save"]')!);
    expect(toast).toHaveBeenLastCalledWith("请先显式选择所属区域 / 作用域");
    expect(document.querySelector('.notice.bad[role="alert"]')!.textContent).toContain("所属区域 / 作用域");
    expect(useV4Store.getState().accountOverrides).toEqual({});
    expect(addAudit).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();

    // 2) 邮箱无效
    fireEvent.change(document.querySelector("#acc-scope-region")!, { target: { value: "qoder-cn" } });
    fireEvent.change(document.querySelector("#acc-email")!, { target: { value: "not-an-email" } });
    fireEvent.click(document.querySelector('[data-act="acc-save"]')!);
    expect(toast).toHaveBeenLastCalledWith("请填写有效邮箱");
    expect(useV4Store.getState().accountOverrides).toEqual({});
    expect(addAudit).not.toHaveBeenCalled();

    // 3) 成功保存
    fireEvent.change(document.querySelector("#acc-email")!, { target: { value: "dev@example.com" } });
    fireEvent.change(document.querySelector("#acc-note")!, { target: { value: "团队备用号" } });
    fireEvent.click(document.querySelector('[data-act="acc-save"]')!);

    const added = useV4Store.getState().accountOverrides["qoder-cn"]?.added ?? [];
    expect(added).toHaveLength(1);
    expect(added[0]).toMatchObject({ scope: "qoder-cn", name: "dev@example.com", note: "团队备用号" });
    expect(addAudit).toHaveBeenCalledTimes(1);
    expect(addAudit).toHaveBeenCalledWith("账号", "添加账号 dev@example.com（Qoder · 国内版 · qoder-cn）", "成功");
    expect(toast).toHaveBeenLastCalledWith("账号已添加到 Qoder · 国内版：dev@example.com");
    expect(onClose).toHaveBeenCalledTimes(1);

    // 4) 重复账号（同作用域再次添加）→ 报错且不追加
    fireEvent.click(document.querySelector('[data-act="acc-save"]')!);
    expect(toast).toHaveBeenLastCalledWith("该账号已存在于 Qoder · 国内版");
    expect(useV4Store.getState().accountOverrides["qoder-cn"]?.added ?? []).toHaveLength(1);
    expect(addAudit).toHaveBeenCalledTimes(1);
  });

  it("备注留空时保存为「手动添加」；测通按邮箱是否有效给出结果", () => {
    useV4Store.setState({ accountOverrides: {}, addAudit: vi.fn() });
    renderDrawer();
    pickAgent("loomy");

    fireEvent.click(document.querySelector('[data-act="acc-test"]')!);
    expect(document.body.textContent).toContain("请先填写有效邮箱");

    fireEvent.change(document.querySelector("#acc-email")!, { target: { value: "loomy@example.com" } });
    fireEvent.click(document.querySelector('[data-act="acc-test"]')!);
    expect(document.body.textContent).toContain("测通成功 · loomy@example.com 登录链路 200 OK（演示模式）");
    expect(document.querySelector("#acc-test-result")).toBeTruthy();

    fireEvent.click(document.querySelector('[data-act="acc-save"]')!);
    const added = useV4Store.getState().accountOverrides["loomy-cn"]?.added ?? [];
    expect(added).toHaveLength(1);
    expect(added[0].note).toBe("手动添加");
  });
});

describe("AddAccountDrawer · 真实模式在同一抽屉内完成登录（不再跳旧版 GUI）", () => {
  it("真实模式点击 Agent 直接展示该 Agent 的真实登录第 2 步，不出现 acc-go-aggregate、不跳转 /aggregate", () => {
    apiMocks.isDemoMode.mockReturnValue(false);
    const onChanged = vi.fn();
    const { onClose } = renderDrawer(vi.fn(), { onChanged });
    pickAgent("raccoon");

    const step2 = document.querySelector('[data-role="login-agent-step2"]')!;
    expect(step2).toBeTruthy();
    expect(step2.getAttribute("data-agent")).toBe("raccoon");
    expect(document.querySelector('[data-role="login-selected-agent"]')!.textContent).toContain("小浣熊");
    expect(document.querySelector('[data-role="login-real-hint"]')!.textContent).toContain("网页授权登录");
    expect(document.querySelector("#acc-mode")).toBeTruthy();
    expect(document.querySelector("#acc-scope-region")).toBeTruthy();
    expect(document.querySelector('[data-act="acc-save"]')).toBeTruthy();
    expect(document.querySelector('[data-act="acc-go-aggregate"]')).toBeNull();
    expect(document.querySelector('[data-role="loc"]')!.textContent).toBe("/v4/accounts");
    expect(onClose).not.toHaveBeenCalled();
  });

  it("真实模式三个网关平台同样复用两步式结构与各自真实登录方式", () => {
    apiMocks.isDemoMode.mockReturnValue(false);
    renderDrawer();
    pickAgent("workbuddy");
    expect(document.querySelector('[data-role="login-real-hint"]')!.textContent).toContain("WorkBuddy 真实登录");
    const wbModes = Array.from(document.querySelectorAll<HTMLOptionElement>("#acc-mode option")).map((o) => o.value);
    expect(wbModes).toEqual([
      "浏览器 OAuth 登录（推荐）",
      "粘贴 refresh token / cookie",
      "导入已有凭据文件",
    ]);
    expect(document.querySelector<HTMLSelectElement>("#acc-scope-region")!.value).toBe("");

    fireEvent.click(document.querySelector('[data-act="login-back-to-agents"]')!);
    pickAgent("trae");
    expect(document.querySelector('[data-role="login-real-hint"]')!.textContent).toContain("Trae：支持浏览器 OAuth");
    expect(document.querySelector("#acc-mode")).toBeTruthy();

    fireEvent.click(document.querySelector('[data-act="login-back-to-agents"]')!);
    pickAgent("qoder");
    expect(document.querySelector('[data-role="login-real-hint"]')!.textContent).toContain("Qoder：推荐使用浏览器 OAuth");
    expect(document.querySelector("#acc-mode")).toBeTruthy();
  });

  it("重新登录入口可在真实模式直接进入第 2 步，并预选 Agent / 作用域 / 账号标识", () => {
    apiMocks.isDemoMode.mockReturnValue(false);
    renderDrawer(vi.fn(), {
      initial: {
        agentId: "trae",
        scope: "trae-global",
        accountName: "old-acc@example.com",
        relogin: true,
      },
    });
    expect(document.querySelector('[data-role="login-agent-grid"]')).toBeNull();
    const step2 = document.querySelector('[data-role="login-agent-step2"]')!;
    expect(step2.getAttribute("data-agent")).toBe("trae");
    expect(document.body.textContent).toContain("重新登录 · Trae");
    expect(document.querySelector<HTMLSelectElement>("#acc-scope-region")!.value).toBe("trae-global");
    expect(document.querySelector<HTMLInputElement>("#acc-email")!.value).toBe("old-acc@example.com");
  });

  it("真实模式同样支持「← 重选 Agent」返回 logo 网格", () => {
    apiMocks.isDemoMode.mockReturnValue(false);
    renderDrawer();
    pickAgent("trae");
    expect(document.querySelector('[data-role="login-real-hint"]')!.textContent).toContain("Trae");
    fireEvent.click(document.querySelector('[data-act="login-back-to-agents"]')!);
    expect(document.querySelector('[data-role="login-agent-grid"]')).toBeTruthy();
    expect(options()).toHaveLength(16);
  });
});

describe("AddAccountDrawer · v14 客户端 Agent 接入（图2 十个）", () => {
  it("真实模式点击 Kimi / MiniMax Code 进入通用手动凭据登录，展示凭据字段与登录方式", () => {
    apiMocks.isDemoMode.mockReturnValue(false);
    renderDrawer();
    pickAgent("kimi");

    const step2 = document.querySelector('[data-role="login-agent-step2"]')!;
    expect(step2.getAttribute("data-agent")).toBe("kimi");
    expect(step2.textContent).toContain("Kimi");
    expect(document.querySelector("#acc-scope-region")!).toBeTruthy();
    expect(document.querySelector("#acc-mode")!).toBeTruthy();
    expect(document.querySelector("#acc-email")!).toBeTruthy();
    expect(document.querySelector("#acc-token")!).toBeTruthy();
    expect(document.querySelector('[data-act="acc-save"]')).toBeTruthy();

    fireEvent.click(document.querySelector('[data-act="login-back-to-agents"]')!);
    pickAgent("mcode");
    const mcodeStep = document.querySelector('[data-role="login-agent-step2"]')!;
    expect(mcodeStep.getAttribute("data-agent")).toBe("mcode");
    // MiniMax Code 在注册表中标注签到能力。
    expect(document.body.textContent).toContain("MiniMax Code");
  });

  it("演示模式新客户端可保存到作用域覆盖（手动导入凭据入口）", () => {
    apiMocks.isDemoMode.mockReturnValue(true);
    const addAudit = vi.fn();
    useV4Store.setState({ accountOverrides: {}, addAudit });
    renderDrawer();
    pickAgent("omp");

    fireEvent.change(document.querySelector("#acc-scope-region")!, { target: { value: "omp-cn" } });
    fireEvent.change(document.querySelector("#acc-email")!, { target: { value: "omp@example.com" } });
    fireEvent.click(document.querySelector('[data-act="acc-save"]')!);

    const added = useV4Store.getState().accountOverrides["omp-cn"]?.added ?? [];
    expect(added).toHaveLength(1);
    expect(added[0]).toMatchObject({ scope: "omp-cn", name: "omp@example.com" });
    expect(addAudit).toHaveBeenCalledTimes(1);
  });

  it("Copilot 走设备码流程：展示设备码发起按钮，发起后显示用户码 / 校验链接，不渲染手动凭据字段", async () => {
    apiMocks.isDemoMode.mockReturnValue(false);
    deviceMocks.startDeviceLogin.mockResolvedValue({
      deviceCode: "demo-device",
      userCode: "COPILOT-1",
      verificationUri: "https://github.com/login/device",
      verificationUriComplete: null,
      expiresIn: 900,
      interval: 5,
    });
    deviceMocks.pollDeviceLogin.mockResolvedValue({
      status: "pending",
      accessToken: null,
      message: "等待授权确认…",
    });

    renderDrawer();
    pickAgent("copilot");

    const deviceSection = document.querySelector('[data-role="upstream-device-login"]');
    expect(deviceSection).toBeTruthy();
    expect(document.querySelector("#acc-token")).toBeNull();

    fireEvent.click(document.querySelector('[data-act="device-start"]')!);
    await waitFor(() => {
      expect(document.querySelector('[data-role="device-user-code"]')!.textContent).toContain("COPILOT-1");
    });
    const uri = document.querySelector('[data-role="device-uri"]')!;
    expect(uri.getAttribute("href")).toBe("https://github.com/login/device");
    expect(document.querySelector('[data-role="device-pending"]')).toBeTruthy();
    // 轮询按 interval 定时触发；此处只断言发起已调度，不等待真实定时器。
    expect(deviceMocks.startDeviceLogin).toHaveBeenCalledWith("copilot");
  });
});