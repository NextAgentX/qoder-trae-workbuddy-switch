// 账号页「额外只读数据源」的领域 store（P2）。
//
// ## 为什么独立成 store
//
// P2 纪律：API 调用只允许出现在 `src/lib/api/*` 与 `src/stores/*`；
// `src/v4/useAccountsData.ts` 只做 join 与投影。迁移前 Qoder 积分 / 外部平台账号 /
// 上游账本账号三块取数直接写在 hook 里 —— 那是「同功能多实现」的来源之一：
// 页面、hook、store 各有一套「怎么取、失败怎么办」。本文件把这三块的取数口径
// 收到一处，hook 只负责把原始响应投影成 `V4Account`。
//
// 缓存仍由 `stores/resources.ts` 的通用快照层（键 → 异步取数）承担；这里只管
// 「怎么取、失败给什么」，不持有快照状态，避免两套缓存语义。

import { create } from "zustand";

import * as api from "@/lib/api";
import type { ExternalCreditAccount, ExternalCreditProvider, QoderCreditsRow } from "@/lib/api";
import type { Scope } from "@/lib/scope";
import {
  getUpstreamGatewayStatus,
  listUpstreamAccounts,
  type UpstreamAccountSummary,
  type UpstreamGatewayStatus,
} from "@/lib/api/upstream-accounts";

/** Qoder 积分快照：作用域 → (uid → 行)。单作用域失败给空表（显示 `—`，不编 0）。 */
export type QoderCreditsMap = Record<string, Record<string, QoderCreditsRow>>;

/** 外部平台账号快照：作用域 → 账号列表。单家失败给空列表，不阻断其它家。 */
export type ExternalAccountsMap = Record<string, ExternalCreditAccount[]>;

/** 上游账本快照：账号列表 + 每个 Agent 的 2API 实况（取不到的 Agent 没有键）。 */
export interface UpstreamLedgerSnapshot {
  accounts: UpstreamAccountSummary[];
  statuses: Record<string, UpstreamGatewayStatus>;
}

/** 外部平台三家与账号作用域的对应（只读聚合；顺序即展示顺序）。 */
const EXTERNAL_PROVIDERS: readonly { id: ExternalCreditProvider; scope: string }[] = [
  { id: "doubao", scope: "doubao-cn" },
  { id: "loomy", scope: "loomy-cn" },
  { id: "raccoon", scope: "raccoon-cn" },
];

export interface AccountSourcesState {
  /** 拉 Qoder 积分（一次一批，不逐账号打上游）。 */
  loadQoderCredits: (scopes: string[]) => Promise<QoderCreditsMap>;
  /** 拉外部平台账号（doubao / loomy / raccoon）。 */
  loadExternalAccounts: () => Promise<ExternalAccountsMap>;
  /** 拉上游账本账号 + 2API 实况。列表读取失败返回空快照（账号页如实为空）。 */
  loadUpstreamLedger: () => Promise<UpstreamLedgerSnapshot>;
}

export const useAccountSourcesStore = create<AccountSourcesState>(() => ({
  loadQoderCredits: async (scopes) => {
    const entries = await Promise.all(
      scopes.map(async (scope) => {
        try {
          const view = await api.qoderCredits(scope as Scope);
          return [scope, Object.fromEntries(view.accounts.map((row) => [row.uid, row]))] as const;
        } catch {
          /* 取数失败给空表 ⇒ 显示「—」，不编 0。 */
          return [scope, {}] as const;
        }
      }),
    );
    return Object.fromEntries(entries);
  },

  loadExternalAccounts: async () => {
    const results = await Promise.all(
      EXTERNAL_PROVIDERS.map(async ({ id, scope }) => {
        try {
          const list = await api.getExternalCreditProviderAccounts(id);
          return [scope, list] as const;
        } catch {
          return [scope, [] as ExternalCreditAccount[]] as const;
        }
      }),
    );
    return Object.fromEntries(results);
  },

  loadUpstreamLedger: async () => {
    let accounts: UpstreamAccountSummary[];
    try {
      accounts = await listUpstreamAccounts();
    } catch {
      return { accounts: [], statuses: {} };
    }
    const agentIds = [...new Set(accounts.map((item) => item.agentId))];
    const statuses: Record<string, UpstreamGatewayStatus> = {};
    await Promise.all(
      agentIds.map(async (agentId) => {
        try {
          statuses[agentId] = await getUpstreamGatewayStatus(agentId);
        } catch {
          /* 取数失败给空状态，不阻断账号列表。 */
        }
      }),
    );
    return { accounts, statuses };
  },
}));
