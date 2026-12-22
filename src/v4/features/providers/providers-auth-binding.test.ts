import { describe, expect, it } from "vitest";

import type { UnifiedGatewayPool, UnifiedPoolAccount } from "@/lib/api/gateway";

import {
  authBindingLoginState,
  findPoolsForPlatform,
  joinProviderAuthBinding,
  joinProviderAuthBindings,
} from "./providers-auth-binding";

function makeAccount(
  partial: Partial<UnifiedPoolAccount> & Pick<UnifiedPoolAccount, "uid" | "name" | "status">,
): UnifiedPoolAccount {
  return { credits: null, ...partial };
}

function makePool(
  partial: Partial<UnifiedGatewayPool> & Pick<UnifiedGatewayPool, "target">,
): UnifiedGatewayPool {
  return {
    platform: "wb",
    namespaces: [partial.target],
    total: 0,
    available: 0,
    cooling: 0,
    disabled: 0,
    accounts: [],
    ...partial,
  };
}

const platform = (id: string, namespaces?: string[]) => ({ id, namespaces });

describe("findPoolsForPlatform · target/namespaces 匹配", () => {
  it("target 精确匹配", () => {
    const pools = [makePool({ target: "wb-cn" }), makePool({ target: "trae-global" })];
    expect(findPoolsForPlatform("wb-cn", pools).map((p) => p.target)).toEqual(["wb-cn"]);
  });

  it("target 不同但 namespaces 包含 id 也命中（多命名空间共用一池）", () => {
    const pools = [makePool({ target: "trae-cn", namespaces: ["traework-cn", "traecode-cn"] })];
    expect(findPoolsForPlatform("traecode-cn", pools).map((p) => p.target)).toEqual(["trae-cn"]);
  });

  it("空 id 返回空数组", () => {
    expect(findPoolsForPlatform("  ", [makePool({ target: "wb-cn" })])).toEqual([]);
  });
});

describe("joinProviderAuthBinding · 只读聚合", () => {
  it("命中池且有可用账号：计数正确、loggedIn=true、账号摘要裁剪", () => {
    const pool = makePool({
      target: "wb-cn",
      total: 1,
      available: 1,
      accounts: [makeAccount({ uid: "u1", name: "账号甲", status: "available", credits: 120 })],
    });
    const status = joinProviderAuthBinding(platform("wb-cn"), [pool]);

    expect(status.matched).toBe(true);
    expect(status.reason).toBe("matched");
    expect(status.poolTarget).toBe("wb-cn");
    expect(status.accountCount).toBe(1);
    expect(status.availableCount).toBe(1);
    expect(status.loggedIn).toBe(true);
    expect(status.cooling).toBe(0);
    expect(status.disabled).toBe(0);
    expect(status.needsRelogin).toBe(0);
    expect(status.excluded).toBe(0);
    expect(status.accounts).toHaveLength(1);
    expect(status.accounts[0]).toEqual({
      uid: "u1",
      name: "账号甲",
      status: "available",
      credits: 120,
      cooling: false,
      disabled: false,
      needsRelogin: false,
      excluded: false,
    });
  });

  it("无匹配池：matched=false 且所有计数为 null（不伪造 0）", () => {
    const status = joinProviderAuthBinding(platform("qoder-cn"), [
      makePool({ target: "wb-cn" }),
    ]);
    expect(status.matched).toBe(false);
    expect(status.reason).toBe("no-pool");
    expect(status.poolTarget).toBeNull();
    expect(status.accountCount).toBeNull();
    expect(status.availableCount).toBeNull();
    expect(status.loggedIn).toBeNull();
    expect(status.cooling).toBeNull();
    expect(status.disabled).toBeNull();
    expect(status.needsRelogin).toBeNull();
    expect(status.excluded).toBeNull();
    expect(status.accounts).toEqual([]);
  });

  it("多账号聚合：冷却 / 待重登 / 可用混合，available 按旗标回退计算", () => {
    const pool = makePool({
      target: "wb-cn",
      total: 3,
      available: 1,
      cooling: 1,
      needs_relogin: 1,
      accounts: [
        makeAccount({ uid: "u1", name: "可用", status: "available", credits: 10 }),
        makeAccount({ uid: "u2", name: "冷却", status: "cooling", credits: null, cooling: true }),
        makeAccount({
          uid: "u3",
          name: "待重登",
          status: "needs_relogin",
          credits: null,
          needsRelogin: true,
        }),
      ],
    });
    const status = joinProviderAuthBinding(platform("wb-cn"), [pool]);
    expect(status.accountCount).toBe(3);
    expect(status.availableCount).toBe(1);
    expect(status.cooling).toBe(1);
    expect(status.needsRelogin).toBe(1);
    expect(status.loggedIn).toBe(true);
  });

  it("全部停用：loggedIn=false、disabled 计数正确", () => {
    const pool = makePool({
      target: "trae-global",
      total: 2,
      available: 0,
      disabled: 2,
      accounts: [
        makeAccount({ uid: "u1", name: "a", status: "disabled", disabled: true }),
        makeAccount({ uid: "u2", name: "b", status: "disabled", disabled: true }),
      ],
    });
    const status = joinProviderAuthBinding(platform("trae-global"), [pool]);
    expect(status.availableCount).toBe(0);
    expect(status.loggedIn).toBe(false);
    expect(status.disabled).toBe(2);
  });

  it("excluded 账号计入排除数且不算可用", () => {
    const pool = makePool({
      target: "qoder-cn",
      total: 2,
      available: 1,
      accounts: [
        makeAccount({ uid: "u1", name: "可用", status: "available" }),
        makeAccount({ uid: "u2", name: "排除", status: "excluded", excluded: true }),
      ],
    });
    const status = joinProviderAuthBinding(platform("qoder-cn"), [pool]);
    expect(status.excluded).toBe(1);
    expect(status.availableCount).toBe(1);
    expect(status.loggedIn).toBe(true);
  });

  it("池有计数但无 accounts 数组：用池级 total/available，不伪造账号行", () => {
    const pool = makePool({ target: "wb-cn", total: 4, available: 2, cooling: 1, disabled: 1 });
    const status = joinProviderAuthBinding(platform("wb-cn"), [pool]);
    expect(status.matched).toBe(true);
    expect(status.accountCount).toBe(4);
    expect(status.availableCount).toBe(2);
    expect(status.cooling).toBe(1);
    expect(status.disabled).toBe(1);
    expect(status.accounts).toEqual([]);
    expect(status.loggedIn).toBe(true);
  });

  it("池命中但无账号也无计数：matched=true 且 loggedIn=null（数据不足，不造假）", () => {
    const pool = makePool({ target: "wb-cn", total: 0, available: 0 });
    // 显式去掉计数，模拟后端只给 target/namespaces 的最小池。
    const minimal = { target: "wb-cn", namespaces: ["wb-cn"], accounts: [] } as unknown as UnifiedGatewayPool;
    const status = joinProviderAuthBinding(platform("wb-cn"), [minimal]);
    expect(status.matched).toBe(true);
    expect(status.accountCount).toBeNull();
    expect(status.availableCount).toBeNull();
    expect(status.loggedIn).toBeNull();
    expect(status.cooling).toBeNull();
    expect(status.disabled).toBeNull();
    expect(status.needsRelogin).toBeNull();
    expect(status.excluded).toBeNull();
    expect(status.accounts).toEqual([]);
    // 常规空池（total=0/available=0）则明确为未登录。
    const empty = joinProviderAuthBinding(platform("wb-cn"), [pool]);
    expect(empty.accountCount).toBe(0);
    expect(empty.availableCount).toBe(0);
    expect(empty.loggedIn).toBe(false);
  });

  it("多池同时命中同一平台：账号合并、池级计数求和", () => {
    const pools = [
      makePool({
        target: "wb-cn",
        total: 1,
        available: 1,
        accounts: [makeAccount({ uid: "u1", name: "a", status: "available" })],
      }),
      makePool({
        target: "wb-cn-extra",
        namespaces: ["wb-cn"],
        total: 1,
        available: 0,
        disabled: 1,
        accounts: [makeAccount({ uid: "u2", name: "b", status: "disabled", disabled: true })],
      }),
    ];
    const status = joinProviderAuthBinding(platform("wb-cn"), pools);
    expect(status.matched).toBe(true);
    expect(status.accounts).toHaveLength(2);
    expect(status.accountCount).toBe(2);
    expect(status.availableCount).toBe(1);
    expect(status.disabled).toBe(1);
    expect(status.loggedIn).toBe(true);
  });

  it("credits 非数字时裁剪为 null（不把 NaN 透传给 UI）", () => {
    const pool = makePool({
      target: "wb-cn",
      accounts: [makeAccount({ uid: "u1", name: "a", status: "available", credits: "n/a" as unknown as number })],
    });
    const status = joinProviderAuthBinding(platform("wb-cn"), [pool]);
    expect(status.accounts[0].credits).toBeNull();
  });
});

describe("joinProviderAuthBindings · 批量", () => {
  it("跳过空 id 平台卡并保持顺序", () => {
    const platforms = [
      platform("wb-cn"),
      { id: "   " },
      platform("trae-global"),
    ];
    const pools = [makePool({ target: "wb-cn", total: 1, available: 1 })];
    const result = joinProviderAuthBindings(platforms, pools);
    expect(result.map((s) => s.platformId)).toEqual(["wb-cn", "trae-global"]);
    expect(result[0].matched).toBe(true);
    expect(result[1].matched).toBe(false);
  });
});

describe("authBindingLoginState · 三态收敛", () => {
  it("logged-in / unavailable / unknown 映射", () => {
    const loggedIn = joinProviderAuthBinding(platform("wb-cn"), [
      makePool({ target: "wb-cn", total: 1, available: 1 }),
    ]);
    const unavailable = joinProviderAuthBinding(platform("wb-cn"), [
      makePool({ target: "wb-cn", total: 1, available: 0, disabled: 1 }),
    ]);
    const unknown = joinProviderAuthBinding(platform("wb-cn"), []);
    expect(authBindingLoginState(loggedIn)).toBe("logged-in");
    expect(authBindingLoginState(unavailable)).toBe("unavailable");
    expect(authBindingLoginState(unknown)).toBe("unknown");
  });
});
