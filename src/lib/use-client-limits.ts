import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { clientLimits } from "@/lib/api";
import { accountLimits, DEFAULT_LIMIT_DAYS } from "@/lib/client-limits";
import type { ClientLimitsResponse, Region } from "@/lib/types";
import { useGatewayStore } from "@/stores/gateway";

const WINDOW_DAYS = { "7": DEFAULT_LIMIT_DAYS, "30": 30, all: 0 } as const;
export type WindowKey = keyof typeof WINDOW_DAYS;

/** 账号卡片、表格和页尾台账共用一次读取。 */
export function useClientLimits(region: Region) {
  const [windowKey, setWindowKey] = useState<WindowKey>("7");
  const [snapshot, setSnapshot] = useState<{ windowKey: WindowKey; data: ClientLimitsResponse }>();
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const requestSeq = useRef(0);
  const loadProbePassive = useGatewayStore((s) => s.loadProbePassive);
  const data = snapshot?.data.region === region && snapshot.windowKey === windowKey
    ? snapshot.data : undefined;
  const { byUid, nextReset } = useMemo(() => accountLimits(data), [data]);

  const load = useCallback(async () => {
    const seq = ++requestSeq.current;
    setLoading(true);
    setError(null);
    try {
      const next = await clientLimits(region, WINDOW_DAYS[windowKey]);
      if (seq !== requestSeq.current) return;
      setSnapshot({ windowKey, data: next });
      void loadProbePassive(region, next);
    } catch (cause) {
      if (seq !== requestSeq.current) return;
      setSnapshot(undefined);
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      if (seq === requestSeq.current) setLoading(false);
    }
  }, [region, windowKey, loadProbePassive]);

  useEffect(() => {
    void load();
    return () => { requestSeq.current += 1; };
  }, [load]);

  // 仅在最近的重置时刻重读本地日志，状态仍由后端判定。
  useEffect(() => {
    if (nextReset === undefined || loading) return;
    const delay = Math.min(2_147_483_647, Math.max(1000, nextReset - Date.now() + 100));
    const timer = window.setTimeout(() => void load(), delay);
    return () => window.clearTimeout(timer);
  }, [nextReset, loading, load]);

  return { windowKey, setWindowKey, data, loading, error, load, byUid };
}
