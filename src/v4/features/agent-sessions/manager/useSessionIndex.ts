// 工作流 B2 · 正文索引闭环（对齐 cc-switch SessionManagerPage 的索引入口 / 进度 / 清除）。
// 接入 agent_sessions_sync_index / agent_sessions_index_status / agent_sessions_clear_index：
// 挂载时查一次状态；同步期间轮询进度；清除后刷新。索引只服务正文搜索，清除不删会话文件。

import { useCallback, useEffect, useRef, useState } from "react";
import {
  clearAgentSessionsIndex,
  getAgentSessionsIndexStatus,
  syncAgentSessionsIndex,
  type AgentSessionIndexStatus,
  type AgentSessionIndexSyncResult,
} from "@/lib/api/agent-sessions";

export interface UseSessionIndexResult {
  status: AgentSessionIndexStatus | null;
  syncing: boolean;
  clearing: boolean;
  error: string | null;
  refresh: () => Promise<void>;
  sync: (providerIds?: string[]) => Promise<void>;
  clear: () => Promise<void>;
}

const ACTIVE_STATES = new Set(["indexing", "running", "syncing"]);
const POLL_INTERVAL_MS = 1200;

/**
 * 模块级 in-flight 去重槽：同一时刻只允许一个 sync_index 在途；
 * 完成或失败后立即释放，后续可重试。StrictMode 双挂载 / 并发点击只触发一次后端调用。
 * 索引配置（region / providerIds）在当前后端为全局单一索引，这里用固定键；
 * 若将来按 region 分索引，把键换成 region 即可。
 */
let inFlightSync: Promise<AgentSessionIndexSyncResult> | null = null;

function syncIndexDeduped(providerIds?: string[]): Promise<AgentSessionIndexSyncResult> {
  if (inFlightSync) return inFlightSync;
  const promise = syncAgentSessionsIndex(providerIds).finally(() => {
    inFlightSync = null;
  });
  inFlightSync = promise;
  return promise;
}

export function useSessionIndex(): UseSessionIndexResult {
  const [status, setStatus] = useState<AgentSessionIndexStatus | null>(null);
  const [syncing, setSyncing] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const pollRef = useRef<number | null>(null);
  const seqRef = useRef(0);

  const stopPolling = useCallback(() => {
    if (pollRef.current !== null) {
      window.clearInterval(pollRef.current);
      pollRef.current = null;
    }
  }, []);

  const refresh = useCallback(async () => {
    try {
      const next = await getAgentSessionsIndexStatus();
      setStatus(next);
      return;
    } catch (err) {
      // 命令未整合 / 后端不可用时不打断页面，仅记录错误供对话框展示。
      setError(err instanceof Error ? err.message : "读取索引状态失败");
    }
  }, []);

  const startPolling = useCallback(() => {
    stopPolling();
    pollRef.current = window.setInterval(() => {
      void getAgentSessionsIndexStatus()
        .then((next) => {
          setStatus(next);
          if (!ACTIVE_STATES.has(next.state)) stopPolling();
        })
        .catch(() => stopPolling());
    }, POLL_INTERVAL_MS);
  }, [stopPolling]);

  const sync = useCallback(
    async (providerIds?: string[]) => {
      const seq = ++seqRef.current;
      setSyncing(true);
      setError(null);
      try {
        // 并发 / 双挂载复用同一在途请求；settle 后释放以便重试。
        const result = await syncIndexDeduped(providerIds);
        if (seq !== seqRef.current) return;
        setStatus((prev) => ({ ...(prev ?? { state: result.state, indexed: result.indexed, total: result.total }), ...result }));
        if (ACTIVE_STATES.has(result.state)) startPolling();
      } catch (err) {
        if (seq === seqRef.current) setError(err instanceof Error ? err.message : "同步索引失败");
      } finally {
        if (seq === seqRef.current) setSyncing(false);
      }
    },
    [startPolling],
  );

  const clear = useCallback(async () => {
    setClearing(true);
    setError(null);
    try {
      const result = await clearAgentSessionsIndex();
      setStatus((prev) => ({
        ...(prev ?? { state: "idle", indexed: 0, total: 0 }),
        state: "idle",
        indexed: 0,
        ...(result.removed !== undefined ? { total: 0 } : {}),
      }));
      await refresh();
    } catch (err) {
      setError(err instanceof Error ? err.message : "清除索引失败");
    } finally {
      setClearing(false);
    }
  }, [refresh]);

  // 挂载后台自动建立一次索引：未在构建、且尚无可用索引时触发；已有索引（ready）不重复建。
  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const next = await getAgentSessionsIndexStatus();
        if (cancelled) return;
        setStatus(next);
        setError(null);
        if (next.state === "idle" || next.state === "error") void sync();
      } catch (err) {
        if (cancelled) return;
        setError(err instanceof Error ? err.message : "读取索引状态失败");
      }
    })();
    return () => {
      cancelled = true;
      stopPolling();
    };
  }, [sync, stopPolling]);

  return { status, syncing, clearing, error, refresh, sync, clear };
}

/** 索引状态的中文展示文案（纯函数，便于单测）。 */
export function indexStateLabel(status: AgentSessionIndexStatus | null): string {
  if (!status) return "索引状态未知";
  switch (status.state) {
    case "indexing":
    case "running":
    case "syncing":
      return `正在建立索引 ${status.indexed}/${status.total || "?"}`;
    case "ready":
      return status.indexReady === false ? "索引未就绪" : `索引已就绪 ${status.indexed}/${status.total || "?"}`;
    case "error":
      return "索引异常";
    case "idle":
    default:
      return status.indexed > 0 ? `已索引 ${status.indexed}/${status.total || "?"}` : "尚未建立正文索引";
  }
}
