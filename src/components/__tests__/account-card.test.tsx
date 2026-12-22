// @vitest-environment jsdom
/**
 * AccountCard（WorkBuddy 账号卡）组件级行为测试（WS-11）。
 *
 * 覆盖：昵称 / 脱敏邮箱 / 头像首字渲染；状态徽章优先级（需重新登录 / 凭据过期 /
 * 今日未签 / 已签）；当前登录徽章 + 左侧竖条；WB 主程序位按钮的禁用与点击回传；
 * 未检测到 IDE 时的引导按钮；加密凭据 / 会话吊销错误态的行内 CTA；勾选与禁用；
 * 整卡点击开详情、点勾选框不触发。
 *
 * 边界：「更多」Radix 菜单、程序位 tooltip、积分到期浮层不在本文件断言范围
 * （菜单交互留给后续专门测试；到期汇总纯函数由 `credit-expiry.test.ts` 覆盖）。
 */
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";

import { AccountCard } from "@/components/account-card";
import { ENCRYPTED_CREDENTIAL_REASON, SESSION_REVOKED_REASON } from "@/lib/api";
import type { AccountMeta, CreditExpiry } from "@/lib/types";

function makeAccount(overrides: Partial<AccountMeta> = {}): AccountMeta {
  return {
    id: "a-1",
    uid: "uid-1",
    email: "jacky@example.com",
    nickname: "Jacky",
    enterpriseName: null,
    expiresAt: null,
    refreshExpiresAt: null,
    refreshedAt: null,
    createdAt: null,
    needsRelogin: false,
    needsReloginReason: null,
    ...overrides,
  };
}

function renderCard(props: Partial<Parameters<typeof AccountCard>[0]> = {}) {
  return render(<AccountCard account={makeAccount()} onDelete={vi.fn()} {...props} />);
}

afterEach(() => cleanup());

describe("AccountCard 身份渲染", () => {
  it("渲染昵称、脱敏邮箱与头像首字", () => {
    renderCard();

    expect(screen.getByRole("heading", { name: "Jacky" })).toBeTruthy();
    expect(screen.getByText("j****@example.com")).toBeTruthy();
    expect(screen.getByText("JA")).toBeTruthy();
  });

  it("无昵称时标题回退到 uid，身份行仍显示脱敏邮箱", () => {
    renderCard({ account: makeAccount({ nickname: null }) });

    // 卡片主标题回落链：nickname → uid → 未命名；脱敏邮箱在副标题身份行。
    expect(screen.getByRole("heading", { name: "uid-1" })).toBeTruthy();
    expect(screen.getByText("j****@example.com")).toBeTruthy();
  });
});

describe("AccountCard 状态徽章", () => {
  it("需重新登录 / 凭据过期 / 今日未签 / 已签 四态", () => {
    const { rerender } = renderCard({ account: makeAccount({ needsRelogin: true }) });
    expect(screen.getByText("需重新登录")).toBeTruthy();

    rerender(
      <AccountCard
        account={makeAccount({ expiresAt: Date.now() - 1000 })}
        onDelete={vi.fn()}
      />,
    );
    expect(screen.getByText("凭据已过期")).toBeTruthy();

    rerender(<AccountCard account={makeAccount()} onDelete={vi.fn()} todayCheckedIn={false} />);
    expect(screen.getByText("今日未签到")).toBeTruthy();

    rerender(<AccountCard account={makeAccount()} onDelete={vi.fn()} todayCheckedIn={true} />);
    expect(screen.getByText("今日已签到")).toBeTruthy();
  });

  it("workbuddyActive 时显示当前登录徽章、左侧竖条与 WB 状态角标", () => {
    renderCard({ workbuddyActive: true });

    expect(screen.getByText("当前登录")).toBeTruthy();
    expect(document.querySelector('[data-current-bar="true"]')).toBeTruthy();
    expect(screen.getByRole("status", { name: "WorkBuddy 当前账号" })).toBeTruthy();
  });
});

describe("AccountCard 程序位交互", () => {
  it("默认 featuresDisabled 时 WB 主位按钮禁用；放开且有回调时可点并回传账号", () => {
    const onSwitch = vi.fn();
    const { rerender } = renderCard({ onSwitch });

    const disabledButton = screen.getByRole("button", { name: "设为 WorkBuddy 当前账号" });
    expect((disabledButton as HTMLButtonElement).disabled).toBe(true);

    rerender(<AccountCard account={makeAccount()} onDelete={vi.fn()} featuresDisabled={false} onSwitch={onSwitch} />);

    const button = screen.getByRole("button", { name: "设为 WorkBuddy 当前账号" });
    expect((button as HTMLButtonElement).disabled).toBe(false);

    fireEvent.click(button);
    expect(onSwitch).toHaveBeenCalledTimes(1);
    expect(onSwitch).toHaveBeenCalledWith(expect.objectContaining({ id: "a-1" }));
  });

  it("未检测到 IDE 且放开功能时，引导按钮点击回传 ide", () => {
    const onGuideToSetting = vi.fn();
    renderCard({ featuresDisabled: false, onGuideToSetting });

    const button = screen.getByRole("button", {
      name: /未检测到 CodeBuddy IDE/,
    });
    expect((button as HTMLButtonElement).disabled).toBe(false);

    fireEvent.click(button);
    expect(onGuideToSetting).toHaveBeenCalledTimes(1);
    expect(onGuideToSetting).toHaveBeenCalledWith("ide");
  });
});

describe("AccountCard 凭据错误行内 CTA", () => {
  it("加密信封凭据显示「用 OAuth 扫码添加」并回调", () => {
    const onAddPlaintextAccount = vi.fn();
    const credit: CreditExpiry = {
      ok: false,
      reason: ENCRYPTED_CREDENTIAL_REASON,
      error: "凭据为加密信封，无法解密",
    };
    renderCard({ credit, onAddPlaintextAccount });

    const button = screen.getByRole("button", { name: "用 OAuth 扫码添加" });
    fireEvent.click(button);
    expect(onAddPlaintextAccount).toHaveBeenCalledTimes(1);
  });

  it("会话被吊销时显示「从客户端导入覆盖」并回调", () => {
    const onImportLocal = vi.fn();
    const credit: CreditExpiry = {
      ok: false,
      reason: SESSION_REVOKED_REASON,
      error: "登录会话已被服务端吊销",
    };
    renderCard({ credit, onImportLocal });

    const button = screen.getByRole("button", { name: "从客户端导入覆盖" });
    fireEvent.click(button);
    expect(onImportLocal).toHaveBeenCalledTimes(1);
  });
});

describe("AccountCard 勾选与整卡点击", () => {
  it("点击勾选框回调带账号，selected 时 aria-checked=true", () => {
    const onToggleSelect = vi.fn();
    const { rerender } = renderCard({ onToggleSelect });

    const checkbox = screen.getByRole("checkbox", { name: "选择账号 Jacky" });
    expect(checkbox.getAttribute("aria-checked")).toBe("false");

    fireEvent.click(checkbox);
    expect(onToggleSelect).toHaveBeenCalledTimes(1);
    expect(onToggleSelect).toHaveBeenCalledWith(expect.objectContaining({ id: "a-1" }));

    rerender(
      <AccountCard
        account={makeAccount()}
        onDelete={vi.fn()}
        selected
        onToggleSelect={onToggleSelect}
      />,
    );
    expect(
      screen.getByRole("checkbox", { name: "选择账号 Jacky" }).getAttribute("aria-checked"),
    ).toBe("true");
  });

  it("未传 onToggleSelect 时勾选框禁用", () => {
    renderCard();

    expect(
      (screen.getByRole("checkbox", { name: "选择账号 Jacky" }) as HTMLButtonElement).disabled,
    ).toBe(true);
  });

  it("点击卡片正文打开详情，点击勾选框不触发", () => {
    const onOpenDetail = vi.fn();
    const onToggleSelect = vi.fn();
    renderCard({ onOpenDetail, onToggleSelect });

    fireEvent.click(screen.getByRole("heading", { name: "Jacky" }));
    expect(onOpenDetail).toHaveBeenCalledTimes(1);
    expect(onOpenDetail).toHaveBeenCalledWith(expect.objectContaining({ id: "a-1" }));

    fireEvent.click(screen.getByRole("checkbox", { name: "选择账号 Jacky" }));
    expect(onToggleSelect).toHaveBeenCalledTimes(1);
    expect(onOpenDetail).toHaveBeenCalledTimes(1);
  });
});

describe("AccountCard 积分指标行不限额", () => {
  /** 定位指标行「积分」那一格（label 文本节点所在的 <span>），取其完整文本。 */
  function creditMetricText(): string {
    const label = screen.getByText("积分");
    const span = label.closest("span");
    if (!span) throw new Error("积分指标行缺少 <span> 容器");
    return span.textContent ?? "";
  }

  it("credit.ok + unlimited=true 时指标行显示「不限额」，而不是 0", () => {
    const credit: CreditExpiry & { unlimited?: boolean } = {
      ok: true,
      unlimited: true,
      // 后端不限额时 totalRemaining 可能为 0/null；旧逻辑会把它渲染成 0。
      totalRemaining: 0,
    };
    renderCard({ credit });

    const text = creditMetricText();
    expect(text).toContain("不限额");
    expect(text).not.toContain("0");
  });

  it("无 unlimited 且 totalRemaining 为数值时仍显示数值（有限额回归）", () => {
    const credit: CreditExpiry & { unlimited?: boolean } = {
      ok: true,
      totalRemaining: 1234,
    };
    renderCard({ credit });

    const text = creditMetricText();
    expect(text).toContain("1,234");
    expect(text).not.toContain("不限额");
  });
});
