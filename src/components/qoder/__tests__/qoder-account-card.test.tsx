// @vitest-environment jsdom
/**
 * QoderAccountCard 组件级行为测试（WS-11）。
 *
 * 覆盖：账号名 / UID / 来源 / 令牌掩码渲染；状态徽章优先级（无凭据 / 未识别 /
 * 已过期 / 已签 / 未签 / 未知回落「凭据可用」）；归属异常徽章；勾选与禁用；
 * 程序位按钮的可点 / 当前 / 未就绪 / 全局忙四态；积分与套餐指标；整卡点击开详情、
 * 点勾选框不触发开详情。
 *
 * 边界：「更多」菜单（Radix Portal）与逐包浮层 QoderPacksPopover 不在本文件断言范围
 * —— 浮层用桩组件隔离（避免其内部 api.isWebui / Popover 行为干扰卡片断言），
 * 菜单交互留给后续专门的菜单组件测试。
 */
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";

import { QoderAccountCard } from "@/components/qoder/qoder-account-card";
import type { QoderAccountView, QoderProgramStatus } from "@/lib/api";

vi.mock("@/components/qoder/qoder-packs-popover", () => ({
  QoderPacksPopover: () => <div data-testid="qoder-packs-popover-stub" />,
}));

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

function readyProgram(overrides: Partial<QoderProgramStatus> = {}): QoderProgramStatus {
  return {
    id: "p1",
    label: "Qoder 桌面版",
    state: "ready",
    detail: null,
    running: false,
    currentUid: null,
    ...overrides,
  };
}

afterEach(() => cleanup());

describe("QoderAccountCard 渲染", () => {
  it("渲染账号名、UID 身份行、来源徽章与令牌掩码", () => {
    render(<QoderAccountCard account={makeAccount()} />);

    expect(screen.getByRole("heading", { name: "qoder-user" })).toBeTruthy();
    expect(screen.getByText("UID · q-1")).toBeTruthy();
    expect(screen.getByText("PAT 导入")).toBeTruthy();
    expect(screen.getByText("tok****1234")).toBeTruthy();
  });

  it("有昵称时主标题优先昵称", () => {
    render(<QoderAccountCard account={makeAccount({ nickname: "我的 Qoder 号" })} />);

    expect(screen.getByRole("heading", { name: "我的 Qoder 号" })).toBeTruthy();
  });

  it("传入积分快照时渲染剩余积分与套餐，逐包浮层被桩替换", () => {
    render(
      <QoderAccountCard
        account={makeAccount()}
        credits={{ remaining: 1234, total: 5000, plan: "Pro" }}
      />,
    );

    expect(screen.getByText("1,234")).toBeTruthy();
    expect(screen.getByText("Pro")).toBeTruthy();
    expect(screen.getByTestId("qoder-packs-popover-stub")).toBeTruthy();
  });
});

describe("QoderAccountCard 状态徽章", () => {
  it("无可用凭据时显示红色「无可用凭据」", () => {
    render(<QoderAccountCard account={makeAccount({ hasCredential: false })} />);

    expect(screen.getByText("无可用凭据")).toBeTruthy();
  });

  it("凭据未识别时显示「凭据未识别」", () => {
    render(
      <QoderAccountCard
        account={makeAccount({ credential: { access: null, refresh: null, pat: false, unrecognized: true } })}
      />,
    );

    expect(screen.getByText("凭据未识别")).toBeTruthy();
  });

  it("凭据过期（毫秒时间戳）时显示「凭据已过期」", () => {
    render(
      <QoderAccountCard account={makeAccount({ expiresAt: Date.now() - 10_000 })} />,
    );

    expect(screen.getByText("凭据已过期")).toBeTruthy();
  });

  it("已签到显示成功徽章，未签到显示警告徽章，未知回落「凭据可用」", () => {
    const { rerender } = render(
      <QoderAccountCard account={makeAccount()} checkinToday={true} />,
    );
    expect(screen.getByText("今日已签到")).toBeTruthy();

    rerender(<QoderAccountCard account={makeAccount()} checkinToday={false} />);
    expect(screen.getByText("今日未签到")).toBeTruthy();

    rerender(<QoderAccountCard account={makeAccount()} checkinToday={null} />);
    expect(screen.getByText("凭据可用")).toBeTruthy();
  });

  it("归属异常时显示正交警告徽章，正常时不渲染", () => {
    const { rerender } = render(<QoderAccountCard account={makeAccount()} />);
    expect(screen.queryByText("归属异常")).toBeNull();

    rerender(<QoderAccountCard account={makeAccount({ domainMismatch: true })} />);
    expect(screen.getByText("归属异常")).toBeTruthy();
  });
});

describe("QoderAccountCard 勾选", () => {
  it("点击勾选框回调带账号，selected 时 aria-checked=true", () => {
    const onToggleSelect = vi.fn();
    const { rerender } = render(
      <QoderAccountCard account={makeAccount()} onToggleSelect={onToggleSelect} />,
    );

    const checkbox = screen.getByRole("checkbox", { name: "选择 qoder-user" });
    expect((checkbox as HTMLButtonElement).disabled).toBe(false);
    expect(checkbox.getAttribute("aria-checked")).toBe("false");

    fireEvent.click(checkbox);
    expect(onToggleSelect).toHaveBeenCalledTimes(1);
    expect(onToggleSelect).toHaveBeenCalledWith(expect.objectContaining({ uid: "q-1" }));

    rerender(
      <QoderAccountCard
        account={makeAccount()}
        selected
        onToggleSelect={onToggleSelect}
      />,
    );
    expect(screen.getByRole("checkbox", { name: "选择 qoder-user" }).getAttribute("aria-checked")).toBe(
      "true",
    );
  });

  it("未传 onToggleSelect 时勾选框禁用", () => {
    render(<QoderAccountCard account={makeAccount()} />);

    expect(
      (screen.getByRole("checkbox", { name: "选择 qoder-user" }) as HTMLButtonElement).disabled,
    ).toBe(true);
  });
});

describe("QoderAccountCard 程序位按钮", () => {
  it("ready 且非当前账号时可点，点击把程序位对象回传", () => {
    const onSwitch = vi.fn();
    const program = readyProgram();
    render(
      <QoderAccountCard account={makeAccount()} programs={[program]} onSwitch={onSwitch} />,
    );

    const button = screen.getByRole("button", { name: "Qoder 桌面版" });
    expect((button as HTMLButtonElement).disabled).toBe(false);

    fireEvent.click(button);
    expect(onSwitch).toHaveBeenCalledTimes(1);
    expect(onSwitch).toHaveBeenCalledWith(program);
  });

  it("当前账号占用的程序位禁用", () => {
    render(
      <QoderAccountCard
        account={makeAccount()}
        programs={[readyProgram({ currentUid: "q-1" })]}
        onSwitch={vi.fn()}
      />,
    );

    expect(
      (screen.getByRole("button", { name: "Qoder 桌面版" }) as HTMLButtonElement).disabled,
    ).toBe(true);
  });

  it("非 ready 状态（未检测到 / 未登录 / 读不出来）禁用", () => {
    render(
      <QoderAccountCard
        account={makeAccount()}
        programs={[readyProgram({ state: "missing" })]}
        onSwitch={vi.fn()}
      />,
    );

    expect(
      (screen.getByRole("button", { name: "Qoder 桌面版" }) as HTMLButtonElement).disabled,
    ).toBe(true);
  });

  it("任一账号切换中（switchBusy）时所有程序位禁用", () => {
    render(
      <QoderAccountCard
        account={makeAccount()}
        programs={[readyProgram()]}
        onSwitch={vi.fn()}
        switchBusy
      />,
    );

    expect(
      (screen.getByRole("button", { name: "Qoder 桌面版" }) as HTMLButtonElement).disabled,
    ).toBe(true);
  });
});

describe("QoderAccountCard 整卡点击", () => {
  it("点击卡片正文打开详情，点击勾选框不触发", () => {
    const onOpenDetail = vi.fn();
    const onToggleSelect = vi.fn();
    render(
      <QoderAccountCard
        account={makeAccount()}
        onOpenDetail={onOpenDetail}
        onToggleSelect={onToggleSelect}
      />,
    );

    fireEvent.click(screen.getByRole("heading", { name: "qoder-user" }));
    expect(onOpenDetail).toHaveBeenCalledTimes(1);
    expect(onOpenDetail).toHaveBeenCalledWith(expect.objectContaining({ uid: "q-1" }));

    fireEvent.click(screen.getByRole("checkbox", { name: "选择 qoder-user" }));
    expect(onToggleSelect).toHaveBeenCalledTimes(1);
    expect(onOpenDetail).toHaveBeenCalledTimes(1);
  });
});
