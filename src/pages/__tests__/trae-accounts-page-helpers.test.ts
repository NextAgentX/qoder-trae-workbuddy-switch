import { describe, expect, it } from "vitest";

import type { Translate } from "@/lib/i18n";
import type { TraeAccount } from "@/lib/trae-types";
import {
  traeAccountDisplayName,
  traeCredits,
  traeCreditsOrNull,
  traeSkipReasonLabel,
} from "@/pages/trae-accounts-page-helpers";

function traeAccount(partial: { userId: string } & Record<string, unknown>): TraeAccount {
  return partial as unknown as TraeAccount;
}

/** 测试用 t：直接回显 key，便于断言映射到的 i18n 键。 */
const echoT = ((key: string) => key) as Translate;

describe("TraeAccountsPage 纯函数", () => {
  describe("traeSkipReasonLabel", () => {
    it("已知原因映射到对应 i18n key", () => {
      expect(traeSkipReasonLabel(echoT, "checked_today")).toBe(
        "trae.page.accounts.skipReason.checked_today",
      );
      expect(traeSkipReasonLabel(echoT, "jwt_expired")).toBe(
        "trae.page.accounts.skipReason.jwt_expired",
      );
      expect(traeSkipReasonLabel(echoT, "jwt_unknown")).toBe(
        "trae.page.accounts.skipReason.jwt_unknown",
      );
      expect(traeSkipReasonLabel(echoT, "cooldown")).toBe("trae.page.accounts.skipReason.cooldown");
      expect(traeSkipReasonLabel(echoT, "scope_filtered")).toBe(
        "trae.page.accounts.skipReason.scope_filtered",
      );
    });

    it("未知原因原样回显（不吞诊断信息）", () => {
      expect(traeSkipReasonLabel(echoT, "some_new_reason")).toBe("some_new_reason");
    });
  });

  describe("traeAccountDisplayName", () => {
    it("name 优先", () => {
      expect(traeAccountDisplayName(traeAccount({ userId: "u1", name: "Jackey" }))).toBe("Jackey");
    });

    it("name 缺失回退 UID · userId", () => {
      expect(traeAccountDisplayName(traeAccount({ userId: "u1", name: null }))).toBe("UID · u1");
    });

    it("userId 为 null（displayText 归一为 null）⇒ UID · —", () => {
      expect(
        traeAccountDisplayName(traeAccount({ userId: null as unknown as string, name: "" })),
      ).toBe("UID · —");
    });

    it("userId 为空串时忠实保留原拼接（displayText(\"\") 为 \"\"，?? 不触发）", () => {
      expect(traeAccountDisplayName(traeAccount({ userId: "", name: "" }))).toBe("UID · ");
    });
  });

  describe("traeCreditsOrNull / traeCredits", () => {
    it("remainingCredits 优先于 credits", () => {
      expect(traeCreditsOrNull(traeAccount({ userId: "u", remainingCredits: 5, credits: 9 }))).toBe(5);
    });

    it("remainingCredits 为 null 时回退 credits", () => {
      expect(traeCreditsOrNull(traeAccount({ userId: "u", remainingCredits: null, credits: 9 }))).toBe(9);
    });

    it("两者皆空 ⇒ null（不回落 0，issue #186）", () => {
      expect(traeCreditsOrNull(traeAccount({ userId: "u", remainingCredits: null, credits: null }))).toBeNull();
    });

    it("0 是合法积分，不被当成未知", () => {
      expect(traeCreditsOrNull(traeAccount({ userId: "u", remainingCredits: 0 }))).toBe(0);
    });

    it("traeCredits 排序版把 null 归 0，数值原样返回", () => {
      expect(traeCredits(traeAccount({ userId: "u", remainingCredits: null, credits: null }))).toBe(0);
      expect(traeCredits(traeAccount({ userId: "u", remainingCredits: 3 }))).toBe(3);
    });
  });
});
