// @vitest-environment jsdom
/**
 * TraeAccountCard 组件级行为测试（WS-11）。
 *
 * 覆盖：备注优先标题与副标题回落；状态徽章（JWT 过期 / 已签 / 未签）；
 * 当前登录徽章与左侧竖条；程序位三态（可切换点击回传 / 当前账号角标 / 未安装或全局忙禁用）；
 * 积分未查询时的就地刷新按钮；勾选与禁用；整卡点击开详情、点勾选框不触发。
 *
 * 边界：「更多」Radix 菜单与冷却 tooltip 不在本文件断言范围（菜单交互由后续专门测试覆盖）；
 * 冷却纯函数口径由 `src/lib/__tests__/trae-cooldown.test.ts` 覆盖。
 */
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";

import { TraeAccountCard, type TraeProgram } from "@/components/trae-account-card";
import type { TraeAccount } from "@/lib/trae-types";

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

function makeProgram(overrides: Partial<TraeProgram> = {}): TraeProgram {
  return {
    region: "cn",
    variant: "trae_cn",
    program: "trae_work",
    label: "Trae Work",
    installed: true,
    hasDataDir: true,
    current: false,
    ...overrides,
  };
}

/** 卡片必填的动作回调（本文件不打开菜单，仅满足 props 契约）。 */
const requiredProps = {
  onSaveLogin: vi.fn(),
  onRefreshJwt: vi.fn(),
  onClearCooldown: vi.fn(),
  onDelete: vi.fn(),
};

afterEach(() => cleanup());

describe("TraeAccountCard 标题与身份", () => {
  it("无备注时主标题用账号名，副标题为 UID 行", () => {
    render(<TraeAccountCard account={makeAccount()} {...requiredProps} />);

    expect(screen.getByRole("heading", { name: "用户48465672787" })).toBeTruthy();
    expect(screen.getByText("UID · u-1")).toBeTruthy();
  });

  it("有备注时主标题优先备注，副标题保留原名与 UID", () => {
    render(
      <TraeAccountCard account={makeAccount({ remark: "主力号" })} {...requiredProps} />,
    );

    expect(screen.getByRole("heading", { name: "主力号" })).toBeTruthy();
    expect(screen.getByText(/用户48465672787 · UID · u-1/)).toBeTruthy();
  });
});

describe("TraeAccountCard 状态徽章", () => {
  it("JWT 过期显示红色「凭据已过期」，签到态显示已签 / 未签", () => {
    const { rerender } = render(
      <TraeAccountCard account={makeAccount({ jwtStatus: "expired" })} {...requiredProps} />,
    );
    expect(screen.getByText("凭据已过期")).toBeTruthy();

    rerender(
      <TraeAccountCard
        account={makeAccount({ jwtStatus: "ok", checkedToday: true })}
        {...requiredProps}
      />,
    );
    expect(screen.getByText("今日已签到")).toBeTruthy();

    rerender(
      <TraeAccountCard
        account={makeAccount({ jwtStatus: "ok", checkedToday: false })}
        {...requiredProps}
      />,
    );
    expect(screen.getByText("今日未签到")).toBeTruthy();
  });

  it("current 为真时显示「当前登录」徽章与左侧竖条", () => {
    render(<TraeAccountCard account={makeAccount()} current {...requiredProps} />);

    expect(screen.getByText("当前登录")).toBeTruthy();
    expect(document.querySelector('[data-current-bar="true"]')).toBeTruthy();
  });
});

describe("TraeAccountCard 程序位", () => {
  it("可切换程序位按钮可点，点击回传账号 / 变体 / 展示名", () => {
    const onSwitchTo = vi.fn();
    const account = makeAccount();
    render(
      <TraeAccountCard
        account={account}
        programs={[makeProgram()]}
        onSwitchTo={onSwitchTo}
        {...requiredProps}
      />,
    );

    const button = screen.getByRole("button", { name: "切换到 Trae Work" });
    expect((button as HTMLButtonElement).disabled).toBe(false);

    fireEvent.click(button);
    expect(onSwitchTo).toHaveBeenCalledTimes(1);
    expect(onSwitchTo).toHaveBeenCalledWith(account, "trae_cn", "Trae Work");
  });

  it("当前程序位渲染 status 角标而非切换按钮", () => {
    render(
      <TraeAccountCard
        account={makeAccount()}
        programs={[makeProgram({ current: true })]}
        onSwitchTo={vi.fn()}
        {...requiredProps}
      />,
    );

    expect(screen.getByRole("status", { name: "Trae Work 当前账号" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "切换到 Trae Work" })).toBeNull();
  });

  it("未安装或全局切换忙时按钮禁用", () => {
    const { rerender } = render(
      <TraeAccountCard
        account={makeAccount()}
        programs={[makeProgram({ installed: false })]}
        onSwitchTo={vi.fn()}
        {...requiredProps}
      />,
    );
    expect(
      (screen.getByRole("button", { name: "切换到 Trae Work" }) as HTMLButtonElement).disabled,
    ).toBe(true);

    rerender(
      <TraeAccountCard
        account={makeAccount()}
        programs={[makeProgram()]}
        onSwitchTo={vi.fn()}
        switchBusy
        {...requiredProps}
      />,
    );
    expect(
      (screen.getByRole("button", { name: "切换到 Trae Work" }) as HTMLButtonElement).disabled,
    ).toBe(true);
  });
});

describe("TraeAccountCard 积分刷新", () => {
  it("未查询到积分时显示就地刷新按钮，点击回调带账号", () => {
    const onRefreshCredits = vi.fn();
    const account = makeAccount({ remainingCredits: null });
    render(
      <TraeAccountCard
        account={account}
        onRefreshCredits={onRefreshCredits}
        {...requiredProps}
      />,
    );

    expect(screen.getByText("尚未查询到积分")).toBeTruthy();
    const button = screen.getByRole("button", { name: "刷新积分" });
    expect((button as HTMLButtonElement).disabled).toBe(false);

    fireEvent.click(button);
    expect(onRefreshCredits).toHaveBeenCalledTimes(1);
    expect(onRefreshCredits).toHaveBeenCalledWith(account);
  });

  it("未传 onRefreshCredits 时刷新按钮禁用", () => {
    render(
      <TraeAccountCard
        account={makeAccount({ remainingCredits: null })}
        {...requiredProps}
      />,
    );

    expect(
      (screen.getByRole("button", { name: "刷新积分" }) as HTMLButtonElement).disabled,
    ).toBe(true);
  });
});

describe("TraeAccountCard 勾选与整卡点击", () => {
  it("点击勾选框回调带账号，selected 时 aria-checked=true", () => {
    const onToggleSelect = vi.fn();
    const { rerender } = render(
      <TraeAccountCard account={makeAccount()} onToggleSelect={onToggleSelect} {...requiredProps} />,
    );

    const checkbox = screen.getByRole("checkbox", { name: "选择账号 用户48465672787" });
    expect(checkbox.getAttribute("aria-checked")).toBe("false");

    fireEvent.click(checkbox);
    expect(onToggleSelect).toHaveBeenCalledTimes(1);
    expect(onToggleSelect).toHaveBeenCalledWith(expect.objectContaining({ userId: "u-1" }));

    rerender(
      <TraeAccountCard
        account={makeAccount()}
        selected
        onToggleSelect={onToggleSelect}
        {...requiredProps}
      />,
    );
    expect(
      screen
        .getByRole("checkbox", { name: "选择账号 用户48465672787" })
        .getAttribute("aria-checked"),
    ).toBe("true");
  });

  it("未传 onToggleSelect 时勾选框禁用", () => {
    render(<TraeAccountCard account={makeAccount()} {...requiredProps} />);

    expect(
      (
        screen.getByRole("checkbox", { name: "选择账号 用户48465672787" }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
  });

  it("点击卡片正文打开详情，点击勾选框不触发", () => {
    const onOpenDetail = vi.fn();
    const onToggleSelect = vi.fn();
    render(
      <TraeAccountCard
        account={makeAccount()}
        onOpenDetail={onOpenDetail}
        onToggleSelect={onToggleSelect}
        {...requiredProps}
      />,
    );

    fireEvent.click(screen.getByRole("heading", { name: "用户48465672787" }));
    expect(onOpenDetail).toHaveBeenCalledTimes(1);
    expect(onOpenDetail).toHaveBeenCalledWith(expect.objectContaining({ userId: "u-1" }));

    fireEvent.click(screen.getByRole("checkbox", { name: "选择账号 用户48465672787" }));
    expect(onToggleSelect).toHaveBeenCalledTimes(1);
    expect(onOpenDetail).toHaveBeenCalledTimes(1);
  });
});
