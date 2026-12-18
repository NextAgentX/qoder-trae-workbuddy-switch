import { describe, expect, it } from "vitest";

import { AGGREGATE_SOURCES, type AggregateAccount } from "@/lib/aggregate-accounts";
import { scopeParts, type Scope } from "@/lib/scope";
import type { TraeAccount } from "@/lib/trae-types";
import {
  mergeTraePacksIntoDetail,
  pickExportSourceAccounts,
  pruneSelectedRefs,
  splitWorkbuddyIdsByRegion,
  traeVariantOf,
} from "@/pages/aggregate-accounts-page-helpers";

describe("AggregateAccountsPage 纯函数", () => {
  describe("traeVariantOf", () => {
    it("trae 作用域返回该 source 配置的 variant", () => {
      const traeSource = AGGREGATE_SOURCES.find((s) => s.platform === "trae");
      expect(traeSource).toBeDefined();
      expect(traeVariantOf(traeSource!.scope)).toBe(traeSource!.variant);
    });

    it("非 trae 作用域（如 workbuddy/qoder）回退 trae_merged", () => {
      const nonTrae = AGGREGATE_SOURCES.find((s) => s.platform !== "trae");
      expect(nonTrae).toBeDefined();
      expect(traeVariantOf(nonTrae!.scope)).toBe("trae_merged");
    });

    it("未知作用域也安全回退 trae_merged（不抛错）", () => {
      expect(traeVariantOf("unknown-scope" as Scope)).toBe("trae_merged");
    });
  });

  describe("splitWorkbuddyIdsByRegion", () => {
    it("按 scope region 拆 cn/global，且跳过非 workbuddy 平台", () => {
      const wbSources = AGGREGATE_SOURCES.filter((s) => s.platform === "workbuddy");
      const accounts = wbSources.map(
        (source, index) =>
          ({
            ref: `${source.scope}:id${index}`,
            scope: source.scope,
            platform: "workbuddy",
            data: { id: `id${index}` },
          }) as unknown as AggregateAccount,
      );
      // 混入一条 trae 账号，必须被跳过
      accounts.push({
        ref: "trae-cn:t1",
        scope: "trae-cn",
        platform: "trae",
        data: { userId: "t1" },
      } as unknown as AggregateAccount);

      const { cnIds, globalIds } = splitWorkbuddyIdsByRegion(accounts);
      // 期望按 wbSources 的原始下标取 id（accounts 也是按同一顺序生成）。
      const expectedCn: string[] = [];
      const expectedGlobal: string[] = [];
      wbSources.forEach((source, index) => {
        if (scopeParts(source.scope).region === "cn") expectedCn.push(`id${index}`);
        else expectedGlobal.push(`id${index}`);
      });

      expect(cnIds).toEqual(expectedCn);
      expect(globalIds).toEqual(expectedGlobal);
      expect(cnIds).not.toContain("t1");
      expect(globalIds).not.toContain("t1");
    });

    it("空列表 ⇒ 两组均空", () => {
      expect(splitWorkbuddyIdsByRegion([])).toEqual({ cnIds: [], globalIds: [] });
    });
  });

  describe("pickExportSourceAccounts", () => {
    const accounts = [
      { ref: "a" },
      { ref: "b" },
      { ref: "c" },
    ];
    const shown = [{ ref: "a" }, { ref: "b" }, { ref: "c" }];

    it("有选中时只导出选中项（保持 accounts 顺序）", () => {
      expect(pickExportSourceAccounts(accounts, new Set(["b"]), shown)).toEqual([{ ref: "b" }]);
    });

    it("无选中时回退全部可见行，并返回同一引用（逐字等价原实现）", () => {
      expect(pickExportSourceAccounts(accounts, new Set(), shown)).toBe(shown);
    });

    it("选中键在账号库中不存在 ⇒ 回退全部可见行", () => {
      expect(pickExportSourceAccounts(accounts, new Set(["zzz"]), shown)).toBe(shown);
    });
  });

  describe("pruneSelectedRefs", () => {
    it("移除不在 universe 中的键", () => {
      const next = pruneSelectedRefs(new Set(["a", "b", "c"]), ["a", "c"]);
      expect([...next].sort()).toEqual(["a", "c"]);
    });

    it("集合大小不变时返回原 Set 引用（避免无谓 re-render）", () => {
      const prev = new Set(["a", "b"]);
      expect(pruneSelectedRefs(prev, ["a", "b"])).toBe(prev);
    });

    it("universe 为空 ⇒ 空集合", () => {
      expect(pruneSelectedRefs(new Set(["a"]), [])).toEqual(new Set());
    });
  });

  describe("mergeTraePacksIntoDetail", () => {
    it("base 为 undefined ⇒ undefined", () => {
      expect(mergeTraePacksIntoDetail(undefined, null)).toBeUndefined();
    });

    it("非 trae 账号原样返回（即使传入 packs）", () => {
      const wb = {
        ref: "wb-cn:a",
        scope: "wb-cn",
        platform: "workbuddy",
        data: { id: "a" },
      } as unknown as AggregateAccount;
      expect(mergeTraePacksIntoDetail(wb, [{ id: "p" }] as unknown as NonNullable<TraeAccount["creditPackages"]>)).toBe(wb);
    });

    it("trae 账号但 packs=null ⇒ 保持原对象引用（不用 null 覆盖旧值）", () => {
      const trae = {
        ref: "trae-cn:u1",
        scope: "trae-cn",
        platform: "trae",
        data: { userId: "u1", creditPackages: null },
      } as unknown as AggregateAccount;
      expect(mergeTraePacksIntoDetail(trae, null)).toBe(trae);
    });

    it("trae 账号 + packs ⇒ 合并进 data.creditPackages，其余字段保留", () => {
      const trae = {
        ref: "trae-cn:u1",
        scope: "trae-cn",
        platform: "trae",
        data: { userId: "u1", creditPackages: null, other: 1 },
      } as unknown as AggregateAccount;
      const packs = [{ id: "p1" }] as unknown as NonNullable<TraeAccount["creditPackages"]>;
      const merged = mergeTraePacksIntoDetail(trae, packs);
      expect(merged).not.toBe(trae);
      expect(merged?.platform).toBe("trae");
      if (merged?.platform === "trae") {
        expect(merged.data.userId).toBe("u1");
        expect(merged.data.creditPackages).toBe(packs);
      }
    });
  });
});
