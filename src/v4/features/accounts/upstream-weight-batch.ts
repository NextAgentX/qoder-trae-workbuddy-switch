// 上游账号权重批量编辑的纯函数辅助（选择集合 / 权重解析 / 结果汇总）。
//
// 批量权重一次调用后端原子批量接口（`updateUpstreamAccountWeights`）；本模块只做集合与校验，
// 不触后端；失败由页面在调用后统一 toast。

import type { V4Account } from "../../useAccountsData";

/** 是否为上游账本账号（有 upstreamId 即上游账号）。 */
export function isUpstreamAccount(account: V4Account): boolean {
  return Boolean(account.upstreamId);
}

/** 账号在批量选择集合中的稳定键（优先 upstreamId，回退 ref）。 */
export function upstreamKeyOf(account: V4Account): string {
  return account.upstreamId ?? account.ref;
}

/** 从账号列表筛出上游账号。 */
export function filterUpstreamAccounts(accounts: V4Account[]): V4Account[] {
  return accounts.filter(isUpstreamAccount);
}

/**
 * 解析批量权重输入：留空 = 清除（null，恢复默认）；1–100 整数放行；其余报错。
 */
export function parseBatchWeight(text: string): { weight: number | null; error?: string } {
  const raw = text.trim();
  if (raw === "") {
    return { weight: null };
  }
  const parsed = Number(raw);
  if (!Number.isInteger(parsed) || parsed < 1 || parsed > 100) {
    return {
      weight: null,
      error: "权重需为 1–100 的整数；留空则清除并恢复默认权重",
    };
  }
  return { weight: parsed };
}

/** 批量执行结果汇总。 */
export interface BatchWeightResult {
  ok: number;
  failed: number;
  /** 失败条目（`账号名: 错误信息`），最多保留前若干条用于提示。 */
  failures: string[];
}
