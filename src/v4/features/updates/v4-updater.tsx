/**
 * v4 壳层的版本检测与升级状态。
 *
 * 与旧版 AppFooter / app-settings 同源，规则不另起一套：
 * - 自动检查：挂载即查一次，之后每 30 分钟一次；窗口重新可见 / 重新聚焦时补查
 *   （不传 force —— 高频事件交给后端 5 分钟缓存节流）；
 * - 自动弹说明：桌面端、确有更新、且该版本没看过（`shouldAutoShowNotes`）时只弹一次；
 * - 手动检查：传 `force` 绕过缓存；有更新直接打开升级弹窗（先说明，后下载），
 *   没有更新则在设置行内显示「当前已是最新版本」，失败显示原因。
 *
 * 弹窗本体直接复用旧版的 `UpdateInstallDialog`（下载 / 安装 / 重启与版本说明都在里面），
 * 不在 v4 重写一套。`V4UpdateContext` 由 V4Shell 提供，设置页据此展示检查结果。
 */
import { createContext, useCallback, useContext, useEffect, useRef, useState } from "react";

import * as api from "@/lib/api";
import type { UpdateInfo } from "@/lib/types";
import { normalizeReleaseNotes } from "@/lib/release-notes";
import {
  AUTO_CHECK_UPDATE_INTERVAL_MS,
  currentSeenUpdateVersion,
  shouldAutoShowNotes,
  useAutoCheckUpdate,
} from "@/lib/update-preference";

export type V4ManualCheck =
  | { status: "idle" }
  | { status: "checking" }
  | { status: "latest"; current?: string }
  | { status: "error"; message: string };

export interface V4Updater {
  info: UpdateInfo | null;
  /** `info` 里确有可用新版本（且带版本号）。 */
  hasUpdate: boolean;
  manual: V4ManualCheck;
  dialogOpen: boolean;
  checkNow: () => Promise<void>;
  openDialog: () => void;
  setDialogOpen: (open: boolean) => void;
}

export const V4UpdateContext = createContext<V4Updater | null>(null);

/** 页面组件脱离 V4Shell 单独渲染（单测）时返回 null，调用方按「无更新」降级展示。 */
export function useV4Update(): V4Updater | null {
  return useContext(V4UpdateContext);
}

function normalizeInfo(result: UpdateInfo): UpdateInfo {
  /* 版本说明跨了「外部资产 → 渲染」的边界，进 state 前先按白名单归一（同 AppFooter）。 */
  return { ...result, notes: normalizeReleaseNotes(result.notes) };
}

export function useV4Updater(): V4Updater {
  const [info, setInfo] = useState<UpdateInfo | null>(null);
  const [dialogOpen, setDialogOpen] = useState(false);
  const [manual, setManual] = useState<V4ManualCheck>({ status: "idle" });
  const [autoCheck] = useAutoCheckUpdate();
  const autoShownRef = useRef<string | null>(null);

  useEffect(() => {
    if (!autoCheck) {
      setInfo(null);
      return;
    }
    let disposed = false;

    async function checkForUpdate() {
      try {
        const result = await api.checkUpdate();
        if (disposed) return;
        if (!result.ok) {
          setInfo(null);
          return;
        }
        const normalized = normalizeInfo(result);
        setInfo(normalized);
        const desktop = typeof api.isDesktop === "function" ? api.isDesktop() : false;
        if (
          normalized.latest &&
          autoShownRef.current !== normalized.latest &&
          shouldAutoShowNotes({
            desktop,
            hasUpdate: Boolean(normalized.hasUpdate),
            latest: normalized.latest,
            seenVersion: currentSeenUpdateVersion(),
          })
        ) {
          autoShownRef.current = normalized.latest;
          setDialogOpen(true);
        }
      } catch {
        /* 后台自动检查失败不打扰用户；手动检查才显示原因。 */
      }
    }

    void checkForUpdate();
    const timer = window.setInterval(() => void checkForUpdate(), AUTO_CHECK_UPDATE_INTERVAL_MS);
    function onVisibilityChange() {
      if (document.visibilityState === "visible") void checkForUpdate();
    }
    function onWindowFocus() {
      void checkForUpdate();
    }
    document.addEventListener("visibilitychange", onVisibilityChange);
    window.addEventListener("focus", onWindowFocus);
    return () => {
      disposed = true;
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", onVisibilityChange);
      window.removeEventListener("focus", onWindowFocus);
    };
  }, [autoCheck]);

  const checkNow = useCallback(async () => {
    setManual({ status: "checking" });
    try {
      const result = await api.checkUpdate(undefined, true);
      const normalized = normalizeInfo(result);
      if (!normalized.ok) {
        setManual({
          status: "error",
          message: normalized.message || normalized.error || "检查更新失败",
        });
        return;
      }
      setInfo(normalized);
      if (normalized.hasUpdate && normalized.latest) {
        autoShownRef.current = normalized.latest;
        setManual({ status: "idle" });
        setDialogOpen(true);
      } else {
        setManual({ status: "latest", current: normalized.current });
      }
    } catch (e) {
      const message =
        typeof api.asError === "function" ? api.asError(e) : e instanceof Error ? e.message : String(e);
      setManual({ status: "error", message });
    }
  }, []);

  const openDialog = useCallback(() => setDialogOpen(true), []);
  const hasUpdate = Boolean(info?.ok && info.hasUpdate && info.latest);
  return { info, hasUpdate, manual, dialogOpen, checkNow, openDialog, setDialogOpen };
}