// @vitest-environment jsdom
import { describe, expect, it } from "vitest";

import {
  normalizePool,
  normalizePools,
  normalizeRow,
  platformOfTarget,
  regionOfTarget,
} from "../gateway-pool-model";

describe("gateway-pool-model · 平台与区域派生", () => {
  it("target 前缀 → 平台稳定标识", () => {
    expect(platformOfTarget("wb-cn")).toBe("wb");
    expect(platformOfTarget("wb-global")).toBe("wb");
    expect(platformOfTarget("trae-cn")).toBe("trae");
    expect(platformOfTarget("trae-global")).toBe("trae");
    expect(platformOfTarget("qoder-cn")).toBe("qoder");
    expect(platformOfTarget("qoder-global")).toBe("qoder");
    expect(platformOfTarget("doubao")).toBe("external");
  });

  it("target 末段 → 区域字面量", () => {
    expect(regionOfTarget("wb-cn")).toBe("cn");
    expect(regionOfTarget("trae-global")).toBe("global");
    expect(regionOfTarget("doubao")).toBeNull();
  });
});

describe("gateway-pool-model · 单行归一与操作派生", () => {
  it("WorkBuddy 可用账号：给「指定」「禁用」「排除」；被指定后给「取消指定」", () => {
    const row = normalizeRow("wb", { uid: "u1", name: "a@x", status: "available", credits: 10 });
    expect(row.actions).toEqual(["pin", "disable", "exclude"]);
    expect(row.pinned).toBe(false);
    expect(row.disabled).toBe(false);
    expect(row.excluded).toBe(false);
    expect(row.creditsText).toBe("10");

    const pinned = normalizeRow(
      "wb",
      { uid: "u1", name: "a@x", status: "available", credits: 10 },
      "u1",
    );
    expect(pinned.pinned).toBe(true);
    expect(pinned.actions).toEqual(["unpin", "disable", "exclude"]);
  });

  it("WorkBuddy 已禁用账号：只给「启用」", () => {
    const row = normalizeRow("wb", { uid: "u1", name: "a@x", status: "disabled", credits: null });
    expect(row.actions).toEqual(["enable"]);
    expect(row.disabled).toBe(true);
    expect(row.creditsText).toBe("—");
  });

  it("WorkBuddy 已排除账号：给「取消排除」（禁用态同时给「启用」）", () => {
    const plain = normalizeRow("wb", { uid: "u1", name: "a@x", status: "excluded", credits: 5 });
    expect(plain.actions).toEqual(["unexclude"]);
    const disabledExcluded = normalizeRow("wb", {
      uid: "u2",
      name: "b@x",
      status: "excluded",
      disabled: true,
      credits: null,
    });
    expect(disabledExcluded.actions).toEqual(["unexclude", "enable"]);
  });

  it("Trae / Qoder 可用账号给「指定」「排除」；禁用 / 需重登 / 冷却都给「恢复」（与旧独立网关池一致）", () => {
    const traeAvailable = normalizeRow("trae", { uid: "t1", name: "t", status: "available", credits: 3 });
    expect(traeAvailable.actions).toEqual(["pin", "exclude"]);
    expect(traeAvailable.reviveLabel).toBe("恢复");
    expect(normalizeRow("trae", { uid: "t2", name: "t", status: "cooling", credits: null }).actions).toEqual(["revive"]);
    expect(normalizeRow("trae", { uid: "t3", name: "t", status: "disabled", credits: null }).actions).toEqual(["revive"]);

    const qoderAvailable = normalizeRow("qoder", { uid: "q1", name: "q", status: "available", credits: null });
    expect(qoderAvailable.actions).toEqual(["pin", "exclude"]);
    expect(qoderAvailable.reviveLabel).toBe("刷新");
    expect(normalizeRow("qoder", { uid: "q2", name: "q", status: "cooling", credits: null }).actions).toEqual(["revive"]);
    expect(normalizeRow("qoder", { uid: "q3", name: "q", status: "disabled", credits: null }).actions).toEqual(["revive"]);
    expect(normalizeRow("qoder", { uid: "q4", name: "q", status: "needs_relogin", credits: null }).actions).toEqual(["revive"]);
  });

  it("偏好哨兵值（__sequential__ 等）不被当成指定账号", () => {
    const row = normalizeRow(
      "trae",
      { uid: "t1", name: "t", status: "available", credits: 1 },
      "__sequential__",
    );
    expect(row.pinned).toBe(false);
    expect(row.actions).toEqual(["pin", "exclude"]);
  });

  it("Trae / Qoder 不提供手动禁用；外部平台只读并带说明", () => {
    expect(normalizeRow("trae", { uid: "t1", name: "t", status: "available", credits: 1 }).actions).not.toContain("disable");
    expect(normalizeRow("qoder", { uid: "q1", name: "q", status: "available", credits: null }).actions).not.toContain("disable");
    const row = normalizeRow("external", { uid: "d1", name: "d", status: "available", credits: null });
    expect(row.actions).toEqual([]);
    expect(row.actionNote).toBeTruthy();
  });

  it("布尔位缺省时从 status 反推；needsRelogin 归并 authDead", () => {
    const cooling = normalizeRow("wb", { uid: "c1", name: "c", status: "cooling", credits: null });
    expect(cooling.cooling).toBe(true);
    const authDead = normalizeRow("qoder", { uid: "a1", name: "a", status: "disabled", authDead: true, credits: null });
    expect(authDead.needsRelogin).toBe(true);
  });
});

describe("gateway-pool-model · 整池计数归一", () => {
  it("排除数从行派生，其余优先用后端摘要值", () => {
    const pool = normalizePool({
      target: "wb-cn",
      namespaces: ["wb-cn"],
      total: 3,
      available: 1,
      cooling: 1,
      disabled: 1,
      accounts: [
        { uid: "a", name: "a", status: "available", credits: 10 },
        { uid: "b", name: "b", status: "excluded", credits: 2 },
        { uid: "c", name: "c", status: "cooling", credits: null },
      ],
    });
    expect(pool.platform).toBe("wb");
    expect(pool.platformLabel).toBe("WorkBuddy");
    expect(pool.excluded).toBe(1);
    expect(pool.available).toBe(1);
    expect(pool.rows).toHaveLength(3);
  });
});

describe("gateway-pool-model · null / 空 overview 保守归一", () => {
  it("unifiedPool=null 与 {pools:[]} 都归一为空池数组（不伪造数据）", () => {
    expect(normalizePools(null)).toEqual([]);
    expect(normalizePools({ pools: [] })).toEqual([]);
  });
});

describe("gateway-pool-model · 上游 / 供应商冷却清除错误入口", () => {
  it("冷却 / 需重登行给 clear_error，普通行保持只读汇总", () => {
    const cooling = normalizeRow("upstream", {
      uid: "acct-1",
      name: "acct-1",
      status: "cooling",
      credits: null,
      cooling: true,
    });
    expect(cooling.actions).toEqual(["clear_error"]);
    expect(cooling.actionNote).toBeNull();

    const providerCooling = normalizeRow("provider", {
      uid: "prov-1",
      name: "prov-1",
      status: "cooling",
      credits: null,
      cooling: true,
    });
    expect(providerCooling.actions).toEqual(["clear_error"]);

    const normal = normalizeRow("upstream", {
      uid: "acct-2",
      name: "acct-2",
      status: "available",
      credits: null,
    });
    expect(normal.actions).toEqual([]);
    expect(normal.actionNote).toBe("上游账本账号为只读汇总");

    const external = normalizeRow("external", {
      uid: "doubao-1",
      name: "doubao-1",
      status: "cooling",
      credits: null,
      cooling: true,
    });
    expect(external.actions).toEqual([]);
    expect(external.actionNote).toBe("外部 Agent 账号为只读汇总");
  });
});