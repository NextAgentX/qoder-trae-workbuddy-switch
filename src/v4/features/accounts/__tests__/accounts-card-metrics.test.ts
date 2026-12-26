import { describe, expect, it } from "vitest";

import type { AccountTokenTodayEntry } from "@/lib/types";
import {
  checkinStateOf,
  formatTodayTokens,
  todayTokensBreakdown,
  todayTokensTotal,
} from "../accounts-shared";
import type { V4Account } from "../../../useAccountsData";

function tokenEntry(over: Partial<AccountTokenTodayEntry> = {}): AccountTokenTodayEntry {
  return { uid: "u1", clientIn: 0, clientOut: 0, gatewayIn: 0, gatewayOut: 0, ...over };
}

function account(over: Partial<V4Account> = {}): V4Account {
  return {
    ref: "trae-cn:u1",
    scope: "trae-cn",
    platform: "trae",
    name: "甲",
    subtitle: "",
    credits: "—",
    state: "正常",
    tone: "ok",
    note: "",
    current: false,
    cooling: false,
    needsRelogin: false,
    external: false,
    checkedIn: null,
    expiring: false,
    expiringCredits: null,
    expiringAt: null,
    ...over,
  };
}

describe("卡片 · 今日消耗 Token", () => {
  it("缺席 / 非法 ⇒ null / 「—」，绝不当 0；真实 0 显示「0」", () => {
    expect(todayTokensTotal(undefined)).toBeNull();
    expect(todayTokensTotal(null)).toBeNull();
    expect(formatTodayTokens(undefined, false)).toBe("—");
    expect(formatTodayTokens(tokenEntry(), false)).toBe("0");
    expect(todayTokensTotal({ uid: "u1", clientIn: 1 } as never)).toBeNull();
    expect(formatTodayTokens({ uid: "u1", clientIn: 1 } as never, false)).toBe("—");
  });

  it("合计 = 客户端（入 + 出）+ 网关（入 + 出），紧凑格式", () => {
    const entry = tokenEntry({ clientIn: 1000, clientOut: 2345, gatewayIn: 6000, gatewayOut: 3000 });
    expect(todayTokensTotal(entry)).toBe(12345);
    expect(formatTodayTokens(entry, false)).toBe("12.3K");
    expect(formatTodayTokens(tokenEntry({ gatewayIn: 3965 }), false)).toBe("3965");
  });

  it("网关今日日志被裁（truncated）⇒ 整串带 ≥ 下界", () => {
    const entry = tokenEntry({ clientIn: 1000, clientOut: 2345, gatewayIn: 6000, gatewayOut: 3000 });
    expect(formatTodayTokens(entry, true)).toBe("≥12.3K");
    // 真实 0 在 truncated 下仍是下界，不写成裸 0。
    expect(formatTodayTokens(tokenEntry(), true)).toBe("≥0");
  });

  it("明细包含客户端 / 网关 输入·输出；两侧都非零才提示可能重复计数；truncated 说明下界", () => {
    expect(todayTokensBreakdown(undefined, false)).toBe("");
    const onlyClient = tokenEntry({ clientIn: 100, clientOut: 200 });
    expect(todayTokensBreakdown(onlyClient, false)).toBe("客户端 入 100 · 出 200；网关 入 0 · 出 0");
    expect(todayTokensBreakdown(onlyClient, false)).not.toContain("重复计数");

    const both = tokenEntry({ clientIn: 1000, clientOut: 2345, gatewayIn: 6000, gatewayOut: 3000 });
    const text = todayTokensBreakdown(both, false);
    expect(text).toContain("客户端 入 1,000 · 出 2,345");
    expect(text).toContain("网关 入 6,000 · 出 3,000");
    expect(text).toContain("可能重复计数");
    expect(text).not.toContain("下界");
    expect(todayTokensBreakdown(both, true)).toContain("下界");
  });
});

describe("卡片 · 今日签到状态语义色", () => {
  it("已签到 ⇒ ok；未签到 ⇒ warn", () => {
    expect(checkinStateOf(account({ checkedIn: true }), false)).toEqual({
      label: "已签到",
      tone: "ok",
      className: "acct-checkin-ok",
    });
    expect(checkinStateOf(account({ checkedIn: false }), false)).toEqual({
      label: "未签到",
      tone: "warn",
      className: "acct-checkin-warn",
    });
  });

  it("冷却中 ⇒ info；未知 / 未知状态 ⇒ muted", () => {
    expect(checkinStateOf(account({ checkedIn: null, cooling: true }), false)).toMatchObject({
      label: "冷却中",
      tone: "info",
      className: "acct-checkin-info",
    });
    expect(checkinStateOf(account({ checkedIn: null }), false)).toMatchObject({
      label: "—",
      tone: "muted",
      className: "acct-checkin-muted",
    });
  });

  it("未开放 / 不适用 / 已停用 都是弱化灰，且不覆盖已签到的成功色", () => {
    expect(checkinStateOf(account({ checkinDetail: { unsupported: true } as never }), false)).toMatchObject({
      label: "未开放",
      tone: "muted",
    });
    expect(
      checkinStateOf(
        account({ platform: "qoder", scope: "qoder-cn", checkinDetail: { active: false } as never }),
        false,
      ),
    ).toMatchObject({ label: "未开放", tone: "muted" });
    expect(checkinStateOf(account({ external: true }), true)).toMatchObject({ label: "不适用", tone: "muted" });

    const upstream = account({ external: true, upstreamId: "up1", upstreamAgentId: "kimi" });
    expect(checkinStateOf({ ...upstream, upstreamDisabled: true }, true)).toMatchObject({
      label: "已停用",
      tone: "muted",
    });
    expect(checkinStateOf({ ...upstream, upstreamCheckinReady: false }, true)).toMatchObject({
      label: "未开放",
      tone: "muted",
    });
    // 已签到优先于「外部只读」等弱化档。
    expect(checkinStateOf(account({ checkedIn: true, external: true }), true)).toMatchObject({
      label: "已签到",
      tone: "ok",
    });
  });
});