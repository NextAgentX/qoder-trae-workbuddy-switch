import { describe, expect, it } from "vitest";

import type {
  CheckinStatusEntry,
  QoderAccountView,
  QoderCheckinRow,
  QoderLocalSourcesView,
} from "@/lib/api";
import {
  countQoderAttentionAccounts,
  filterQoderForeignAccounts,
  isQoderLocalInstalled,
  isQoderAttentionAccount,
  resolveQoderCheckinToday,
  stampToMs,
} from "@/pages/qoder-accounts-page-helpers";

/** 测试夹具：只保证 uid 存在，其余字段按用例需要给（经 unknown 转换绕过完整类型）。 */
function qoderAccount(partial: { uid: string } & Record<string, unknown>): QoderAccountView {
  return partial as unknown as QoderAccountView;
}

function freshEntry(partial: Record<string, unknown>): CheckinStatusEntry {
  return partial as unknown as CheckinStatusEntry;
}

function checkinRow(partial: Record<string, unknown>): QoderCheckinRow {
  return partial as unknown as QoderCheckinRow;
}

describe("QoderAccountsPage 纯函数", () => {
  describe("stampToMs", () => {
    it("合法 ISO 字符串转毫秒", () => {
      expect(stampToMs("2026-01-15T08:00:00.000Z")).toBe(Date.parse("2026-01-15T08:00:00.000Z"));
    });

    it("null / undefined / 空串 ⇒ null", () => {
      expect(stampToMs(null)).toBeNull();
      expect(stampToMs(undefined)).toBeNull();
      expect(stampToMs("")).toBeNull();
    });

    it("非法日期 ⇒ null（不产生 NaN / 1970）", () => {
      expect(stampToMs("not-a-date")).toBeNull();
    });
  });

  describe("isQoderAttentionAccount", () => {
    it("无凭据 ⇒ 需关注", () => {
      expect(isQoderAttentionAccount(qoderAccount({ uid: "u1", hasCredential: false }))).toBe(true);
    });

    it("凭据无法识别 ⇒ 需关注", () => {
      expect(
        isQoderAttentionAccount(
          qoderAccount({ uid: "u2", hasCredential: true, credential: { unrecognized: true } }),
        ),
      ).toBe(true);
    });

    it("域名不匹配 ⇒ 需关注", () => {
      expect(
        isQoderAttentionAccount(
          qoderAccount({
            uid: "u3",
            hasCredential: true,
            credential: { unrecognized: false },
            domainMismatch: true,
          }),
        ),
      ).toBe(true);
    });

    it("正常账号 ⇒ false", () => {
      expect(
        isQoderAttentionAccount(
          qoderAccount({
            uid: "u4",
            hasCredential: true,
            credential: { unrecognized: false },
            domainMismatch: false,
          }),
        ),
      ).toBe(false);
    });
  });

  describe("countQoderAttentionAccounts / filterQoderForeignAccounts", () => {
    const rows = [
      qoderAccount({ uid: "a", hasCredential: false, domainMismatch: false }),
      qoderAccount({
        uid: "b",
        hasCredential: true,
        credential: { unrecognized: false },
        domainMismatch: true,
      }),
      qoderAccount({
        uid: "c",
        hasCredential: true,
        credential: { unrecognized: false },
        domainMismatch: false,
      }),
    ];

    it("统计需关注数量（无凭据 + 域名不匹配）", () => {
      expect(countQoderAttentionAccounts(rows)).toBe(2);
    });

    it("筛出域名不匹配账号", () => {
      expect(filterQoderForeignAccounts(rows).map((r) => r.uid)).toEqual(["b"]);
    });
  });

  describe("resolveQoderCheckinToday", () => {
    it("fresh.ok 时以 fresh 为准（即使快照相反）", () => {
      const fresh = freshEntry({ ok: true, todayCheckedIn: true });
      const staleRow = checkinRow({ ok: true, todayCheckedIn: false });
      expect(resolveQoderCheckinToday(fresh, staleRow)).toBe(true);
      expect(
        resolveQoderCheckinToday(freshEntry({ ok: true, todayCheckedIn: false }), staleRow),
      ).toBe(false);
    });

    it("fresh 不可用时回退列表快照", () => {
      const row = checkinRow({ ok: true, todayCheckedIn: true });
      expect(resolveQoderCheckinToday(freshEntry({ ok: false }), row)).toBe(true);
      expect(
        resolveQoderCheckinToday(undefined, checkinRow({ ok: true, todayCheckedIn: false })),
      ).toBe(false);
    });

    it("无快照或快照失败 ⇒ null（未知不伪装成未签）", () => {
      expect(resolveQoderCheckinToday(undefined, undefined)).toBeNull();
      expect(resolveQoderCheckinToday(undefined, checkinRow({ ok: false }))).toBeNull();
      expect(resolveQoderCheckinToday(freshEntry({ ok: false }), undefined)).toBeNull();
    });
  });

  describe("isQoderLocalInstalled", () => {
    it("探测未返回（null）⇒ 放行", () => {
      expect(isQoderLocalInstalled(null)).toBe(true);
    });

    it("所有来源都 missing ⇒ false", () => {
      const sources = {
        sources: [{ state: "missing" }, { state: "missing" }],
      } as QoderLocalSourcesView;
      expect(isQoderLocalInstalled(sources)).toBe(false);
    });

    it("任一来源非 missing（含 unreadable）⇒ true", () => {
      const sources = {
        sources: [{ state: "missing" }, { state: "unreadable" }],
      } as QoderLocalSourcesView;
      expect(isQoderLocalInstalled(sources)).toBe(true);
    });
  });
});
