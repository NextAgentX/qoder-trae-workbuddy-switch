// 账号页三视图（服务视图 / 授权中心 / 表格）共用的统一账号投影 hook。
// 数据源唯一：`accounts_overview`（服务视图、授权中心视图、网关账号池、供应商订阅卡都读这一份）。
// 设计依据：docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md §5.10 / §7.1 / §11.3「一账号」。
import { useCallback, useEffect, useRef, useState } from "react";

import { accountsOverview, type AgentAccountsOverview } from "@/lib/api/upstream-accounts";

export interface UseAgentAccountsResult {
  overview: AgentAccountsOverview | null;
  loading: boolean;
  refreshing: boolean;
  error: string | null;
  /** 重新拉取总览；silent 不切 loading（刷新动作保留旧列表）。 */
  reload: (options?: { silent?: boolean }) => Promise<void>;
}

export function useAgentAccounts(agentId?: string): UseAgentAccountsResult {
  const [overview, setOverview] = useState<AgentAccountsOverview | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const seqRef = useRef(0);

  const reload = useCallback(
    async (options?: { silent?: boolean }) => {
      const seq = ++seqRef.current;
      if (options?.silent) setRefreshing(true);
      else setLoading(true);
      try {
        const result = await accountsOverview(agentId);
        if (seq !== seqRef.current) return;
        setOverview(result);
        setError(null);
      } catch (err) {
        if (seq !== seqRef.current) return;
        setError(err instanceof Error ? err.message : String(err));
      } finally {
        if (seq === seqRef.current) {
          setLoading(false);
          setRefreshing(false);
        }
      }
    },
    [agentId],
  );

  useEffect(() => {
    void reload();
  }, [reload]);

  return { overview, loading, refreshing, error, reload };
}