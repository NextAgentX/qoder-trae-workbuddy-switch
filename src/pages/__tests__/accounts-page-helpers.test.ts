import { describe, expect, it } from "vitest";

import { localDateKey } from "@/lib/checkin-history";
import type { AccountMeta, AppStatus, CheckinLog, CreditStatsEvent } from "@/lib/types";
import {
  accountUndoLabel,
  findCheckinCreditEvent,
  isCreditOrderingReady,
  pickAvailableExtClient,
  pickCheckinLogForDay,
  regionPresence,
  shouldShowAccountsEmpty,
  summarizeCheckinAllEntries,
} from "@/pages/accounts-page-helpers";

function account(partial: Partial<AccountMeta> & { id: string }): AccountMeta {
  return partial as AccountMeta;
}

describe("AccountsPage 纯函数", () => {
  describe("regionPresence", () => {
    it("有 current 登录态 ⇒ logged-in（即使 installed=false）", () => {
      expect(regionPresence({ current: { id: "x" } } as unknown as AppStatus, [])).toBe("logged-in");
    });

    it("installed=false 且无登录 ⇒ absent", () => {
      expect(regionPresence({ installed: false } as unknown as AppStatus, [])).toBe("absent");
    });

    it("installed=true ⇒ installed", () => {
      expect(regionPresence({ installed: true } as unknown as AppStatus, [])).toBe("installed");
    });

    it("installed 未知但账号库非空 ⇒ installed", () => {
      expect(regionPresence({} as unknown as AppStatus, [account({ id: "a" })])).toBe("installed");
    });

    it("installed 未知且账号库为空 ⇒ absent", () => {
      expect(regionPresence({} as unknown as AppStatus, [])).toBe("absent");
    });

    it("status 为 null ⇒ 按账号库判定（空 ⇒ absent）", () => {
      expect(regionPresence(null, [])).toBe("absent");
      expect(regionPresence(null, [account({ id: "a" })])).toBe("installed");
    });
  });

  describe("accountUndoLabel", () => {
    it("nickname 优先，其次 email，最后 id", () => {
      expect(accountUndoLabel(account({ id: "i", nickname: "N", email: "e@x.com" }))).toBe("N");
      expect(accountUndoLabel(account({ id: "i", nickname: "", email: "e@x.com" }))).toBe("e@x.com");
      expect(accountUndoLabel(account({ id: "i", nickname: null, email: null }))).toBe("i");
    });

    it("id 也为空 ⇒ undefined", () => {
      expect(accountUndoLabel({ id: "" } as AccountMeta)).toBeUndefined();
    });
  });

  describe("isCreditOrderingReady", () => {
    const accounts = [account({ id: "a" }), account({ id: "b" })];

    it("账号为空 ⇒ false", () => {
      expect(isCreditOrderingReady([], { a: {} }, {})).toBe(false);
    });

    it("每个账号都有积分且无加载 ⇒ true", () => {
      expect(isCreditOrderingReady(accounts, { a: {}, b: {} }, {})).toBe(true);
    });

    it("缺任一账号积分 ⇒ false", () => {
      expect(isCreditOrderingReady(accounts, { a: {} }, {})).toBe(false);
    });

    it("任一账号积分加载中 ⇒ false", () => {
      expect(isCreditOrderingReady(accounts, { a: {}, b: {} }, { b: true })).toBe(false);
    });
  });

  describe("shouldShowAccountsEmpty", () => {
    it("空列表 + 无 current + 无 error ⇒ true", () => {
      expect(shouldShowAccountsEmpty([], null, null)).toBe(true);
    });

    it("有 current 或 error 或非空列表 ⇒ false", () => {
      expect(shouldShowAccountsEmpty([], { id: "x" }, null)).toBe(false);
      expect(shouldShowAccountsEmpty([], null, new Error("boom"))).toBe(false);
      expect(shouldShowAccountsEmpty([account({ id: "a" })], null, null)).toBe(false);
    });
  });

  describe("summarizeCheckinAllEntries", () => {
    it("按 success / already / error 三档计数（失败字面值是 error）", () => {
      const summary = summarizeCheckinAllEntries([
        { result: "success" },
        { result: "success" },
        { result: "already" },
        { result: "error" },
        { result: "error" },
        { result: "other" },
      ]);
      expect(summary).toEqual({ success: 2, already: 1, failed: 2 });
    });

    it("空列表 ⇒ 全 0", () => {
      expect(summarizeCheckinAllEntries([])).toEqual({ success: 0, already: 0, failed: 0 });
    });
  });

  describe("pickAvailableExtClient", () => {
    it("ide 可用 ⇒ codebuddy-ide", () => {
      expect(pickAvailableExtClient([{ key: "ide", available: true }])).toBe("codebuddy-ide");
    });

    it("ide 不可用但 vscode 可用 ⇒ vscode", () => {
      expect(
        pickAvailableExtClient([
          { key: "ide", available: false },
          { key: "vscode", available: true },
        ]),
      ).toBe("vscode");
    });

    it("全部不可用 / 未知 key ⇒ null", () => {
      expect(pickAvailableExtClient([{ key: "ide", available: false }])).toBeNull();
      expect(pickAvailableExtClient([{ key: "jetbrains", available: true }])).toBeNull();
      expect(pickAvailableExtClient([])).toBeNull();
    });
  });

  describe("pickCheckinLogForDay", () => {
    const day = localDateKey(new Date(2026, 0, 15, 12, 0, 0).getTime());
    const noon = new Date(2026, 0, 15, 12, 0, 0).getTime();
    const evening = new Date(2026, 0, 15, 18, 0, 0).getTime();
    const otherDay = new Date(2026, 0, 16, 12, 0, 0).getTime();

    const logs = [
      { ts: noon, accountId: "a1", email: "a@x.com" },
      { ts: evening, accountId: "a1", email: "a@x.com" },
      { ts: noon, accountId: "a2", email: "b@x.com" },
    ] as unknown as CheckinLog[];

    it("同账号同日多条取 ts 最新一条", () => {
      expect(pickCheckinLogForDay(logs, day, "a1", "a@x.com")?.ts).toBe(evening);
    });

    it("accountId 不匹配但 accountId 缺失时回退 email 匹配", () => {
      const fallback = [
        { ts: noon, accountId: null, email: "fallback@x.com" },
      ] as unknown as CheckinLog[];
      expect(pickCheckinLogForDay(fallback, day, "a9", "fallback@x.com")?.ts).toBe(noon);
    });

    it("accountId 缺失且 email 不匹配 ⇒ undefined", () => {
      const fallback = [
        { ts: noon, accountId: null, email: "other@x.com" },
      ] as unknown as CheckinLog[];
      expect(pickCheckinLogForDay(fallback, day, "a9", "fallback@x.com")).toBeUndefined();
    });

    it("日期不匹配 ⇒ undefined", () => {
      expect(pickCheckinLogForDay(logs, localDateKey(otherDay), "a1", "a@x.com")).toBeUndefined();
    });
  });

  describe("findCheckinCreditEvent", () => {
    const events = [
      { kind: "checkin", date: "2026-01-15", accountId: "a1", amount: 10 },
      { kind: "credit", date: "2026-01-15", accountId: "a1" },
      { kind: "checkin", date: "2026-01-16", accountId: "a1" },
      { kind: "checkin", date: "2026-01-15", accountId: "a2" },
    ] as unknown as CreditStatsEvent[];

    it("匹配 kind/date/accountId 三元组，忽略其它 kind 与其它账号", () => {
      const found = findCheckinCreditEvent(events, "2026-01-15", "a1");
      expect(found?.kind).toBe("checkin");
      expect((found as { amount?: number } | undefined)?.amount).toBe(10);
    });

    it("无匹配 ⇒ undefined", () => {
      expect(findCheckinCreditEvent(events, "2026-01-15", "a9")).toBeUndefined();
      expect(findCheckinCreditEvent(events, "2026-01-17", "a1")).toBeUndefined();
    });
  });
});
