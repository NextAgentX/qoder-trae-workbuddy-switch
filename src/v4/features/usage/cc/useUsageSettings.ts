// A2 用量页偏好设置：后端 `usage_stats_settings_get/save` 持久化到
// `store_dir()/usage_stats/settings.json`（对齐 cc-switch settings.json 中的
// usageDisplay / usageDashboardRefreshIntervalMs / sessionAutoSyncEnabled）。
//
// 迁移与降级：
// - 首次挂载时先用水合前的 localStorage 缓存渲染（首屏不闪默认值）；
// - 后端设置缺失某字段时，把旧 localStorage（cc-switch.usage.*）值迁移并回写后端；
// - 后端不可用（Web 未整合 ROUTES / 离线）时 localStorage 继续作为缓存与降级存储，
//   所有写操作仍立即落 localStorage，后端保存失败不阻塞 UI。
import { useCallback, useEffect, useRef, useState } from "react";
import { fetchUsageSettings, saveUsageSettings } from "./api";
import { DEFAULT_USAGE_DISPLAY } from "./logic";
import type { UsageDisplaySettings } from "./types";

const LS_DISPLAY = "cc-switch.usage.displaySettings";
const LS_REFRESH = "cc-switch.usage.refreshIntervalMs";
const LS_SESSION = "cc-switch.usage.sessionAutoSync";
const DEFAULT_REFRESH_MS = 60_000;

function readLocal<T>(key: string, fallback: T): T {
  try {
    const raw = window.localStorage.getItem(key);
    if (raw == null) return fallback;
    return JSON.parse(raw) as T;
  } catch {
    return fallback;
  }
}

function writeLocal(key: string, value: unknown): void {
  try {
    window.localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // 隐私模式 / 配额满：localStorage 仅作缓存，写失败忽略。
  }
}

export interface UsageSettingsState {
  /** 后端设置首次水合完成（成功或失败）；水合前自动刷新等副作用应等待。 */
  ready: boolean;
  usageDisplay: UsageDisplaySettings;
  refreshIntervalMs: number;
  sessionAutoSyncEnabled: boolean;
  saveDisplay: (next: UsageDisplaySettings) => void;
  saveRefreshInterval: (ms: number) => void;
  saveSessionAutoSync: (enabled: boolean) => void;
}

export function useUsageSettings(): UsageSettingsState {
  const [ready, setReady] = useState(false);
  const [usageDisplay, setUsageDisplay] = useState<UsageDisplaySettings>(() => ({
    ...DEFAULT_USAGE_DISPLAY,
    ...readLocal<Partial<UsageDisplaySettings>>(LS_DISPLAY, {}),
  }));
  const [refreshIntervalMs, setRefreshIntervalMs] = useState<number>(() => {
    const v = readLocal<number>(LS_REFRESH, DEFAULT_REFRESH_MS);
    return typeof v === "number" && Number.isFinite(v) && v > 0 ? v : DEFAULT_REFRESH_MS;
  });
  const [sessionAutoSyncEnabled, setSessionAutoSyncEnabled] = useState<boolean>(() =>
    readLocal<boolean>(LS_SESSION, true),
  );

  // 防抖保存期间用最新 state 作为整份 payload 的底（后端部分合并，缺省字段不覆盖）。
  const latest = useRef({ usageDisplay, refreshIntervalMs, sessionAutoSyncEnabled });
  latest.current = { usageDisplay, refreshIntervalMs, sessionAutoSyncEnabled };
  const saveTimer = useRef<number | null>(null);

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const remote = await fetchUsageSettings();
        if (cancelled) return;

        const migrated: {
          usageDisplay?: UsageDisplaySettings;
          refresh?: number;
          session?: boolean;
        } = {};

        // usageDisplay：后端有对象则以后端为准；否则尝试迁移旧 localStorage。
        if (remote.usageDisplay && typeof remote.usageDisplay === "object") {
          const merged = {
            ...DEFAULT_USAGE_DISPLAY,
            ...(remote.usageDisplay as Partial<UsageDisplaySettings>),
          };
          setUsageDisplay(merged);
          writeLocal(LS_DISPLAY, merged);
        } else {
          const local = readLocal<Partial<UsageDisplaySettings> | null>(LS_DISPLAY, null);
          if (local && typeof local === "object") {
            const merged = { ...DEFAULT_USAGE_DISPLAY, ...local };
            setUsageDisplay(merged);
            migrated.usageDisplay = merged;
          }
        }

        if (
          typeof remote.usageDashboardRefreshIntervalMs === "number" &&
          remote.usageDashboardRefreshIntervalMs > 0
        ) {
          setRefreshIntervalMs(remote.usageDashboardRefreshIntervalMs);
          writeLocal(LS_REFRESH, remote.usageDashboardRefreshIntervalMs);
        } else {
          const local = readLocal<number | null>(LS_REFRESH, null);
          if (typeof local === "number" && local > 0) {
            setRefreshIntervalMs(local);
            migrated.refresh = local;
          }
        }

        if (typeof remote.sessionAutoSyncEnabled === "boolean") {
          setSessionAutoSyncEnabled(remote.sessionAutoSyncEnabled);
          writeLocal(LS_SESSION, remote.sessionAutoSyncEnabled);
        } else {
          const local = readLocal<boolean | null>(LS_SESSION, null);
          if (typeof local === "boolean") {
            setSessionAutoSyncEnabled(local);
            migrated.session = local;
          }
        }

        // 仅当后端字段缺失且本地有旧值时，把迁移结果回写一次。
        if (migrated.usageDisplay || migrated.refresh != null || migrated.session != null) {
          void saveUsageSettings({
            ...(migrated.usageDisplay ? { usageDisplay: migrated.usageDisplay } : {}),
            ...(migrated.refresh != null
              ? { usageDashboardRefreshIntervalMs: migrated.refresh }
              : {}),
            ...(migrated.session != null ? { sessionAutoSyncEnabled: migrated.session } : {}),
          }).catch(() => {
            // 后端不可用不阻塞：localStorage 已兜底。
          });
        }
      } catch {
        // Web 降级 / 共享 ROUTES 未整合：保留 localStorage 缓存值。
      } finally {
        if (!cancelled) setReady(true);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  const persist = useCallback(
    (patch: {
      usageDisplay?: UsageDisplaySettings;
      refresh?: number;
      session?: boolean;
    }) => {
      // 先写 localStorage：后端保存失败 / Web 降级时偏好不丢。
      if (patch.usageDisplay) writeLocal(LS_DISPLAY, patch.usageDisplay);
      if (patch.refresh != null) writeLocal(LS_REFRESH, patch.refresh);
      if (patch.session != null) writeLocal(LS_SESSION, patch.session);

      if (saveTimer.current != null) window.clearTimeout(saveTimer.current);
      saveTimer.current = window.setTimeout(() => {
        const cur = latest.current;
        void saveUsageSettings({
          usageDisplay: patch.usageDisplay ?? cur.usageDisplay,
          usageDashboardRefreshIntervalMs: patch.refresh ?? cur.refreshIntervalMs,
          sessionAutoSyncEnabled: patch.session ?? cur.sessionAutoSyncEnabled,
        }).catch(() => {
          // 后端不可用时静默：localStorage 已作为降级存储。
        });
      }, 250);
    },
    [],
  );

  const saveDisplay = useCallback(
    (next: UsageDisplaySettings) => {
      setUsageDisplay(next);
      persist({ usageDisplay: next });
    },
    [persist],
  );

  const saveRefreshInterval = useCallback(
    (ms: number) => {
      setRefreshIntervalMs(ms);
      persist({ refresh: ms });
    },
    [persist],
  );

  const saveSessionAutoSync = useCallback(
    (enabled: boolean) => {
      setSessionAutoSyncEnabled(enabled);
      persist({ session: enabled });
    },
    [persist],
  );

  return {
    ready,
    usageDisplay,
    refreshIntervalMs,
    sessionAutoSyncEnabled,
    saveDisplay,
    saveRefreshInterval,
    saveSessionAutoSync,
  };
}
