/**
 * v13 单一统一网关的运行时快照（壳层侧栏 / 顶栏 / 概览页 / 网关页共用）。
 *
 * 数据源恒为 `getUnifiedGatewayConfig()`（统一网关管理面），不再读取旧
 * `gateway_status` —— v7 起网关只保留统一入口，端口只有 57892。
 * 模块级 in-flight Promise 合并并发刷新（壳层与网关页首屏同时挂载时只发一次）。
 */
import { create } from "zustand";

import * as api from "@/lib/api";
import { gatewayDisplayAddress, gatewayHostFromAddr } from "@/lib/gateway-url";

type UnifiedGatewaySnapshot = Awaited<ReturnType<typeof api.getUnifiedGatewayConfig>>;

interface UnifiedGatewayRuntimeState {
  snapshot: UnifiedGatewaySnapshot | null;
  error: string | null;
  loaded: boolean;
  loadedAt: number;
  loading: boolean;
  refresh: () => Promise<void>;
}

let inFlight: Promise<void> | null = null;

export const useUnifiedGatewayRuntime = create<UnifiedGatewayRuntimeState>((set) => ({
  snapshot: null,
  error: null,
  loaded: false,
  loadedAt: 0,
  loading: false,

  refresh() {
    if (inFlight) return inFlight;
    set({ loading: true });
    const task = (async () => {
      try {
        const snapshot = await api.getUnifiedGatewayConfig();
        set({ snapshot, error: null, loaded: true, loadedAt: Date.now(), loading: false });
      } catch (e) {
        // 保留上次成功快照；新错误单独暴露给页面提示。
        // 不直接读 `api.asError`：单测常以窄对象 mock `@/lib/api`，读取缺失导出会抛代理错误。
        const message = e instanceof Error ? e.message : typeof e === "string" ? e : "统一网关配置读取失败";
        set({ error: message, loaded: true, loading: false });
      } finally {
        inFlight = null;
      }
    })();
    inFlight = task;
    return task;
  },
}));

/** 从统一网关快照派生（停止时 `addr` 为 null，仍可用配置里的 bind_addr / port 展示监听地址）。 */
export function unifiedGatewayAddress(snapshot: UnifiedGatewaySnapshot | null): string {
  if (!snapshot) return "127.0.0.1";
  const rawAddr = snapshot.addr ?? snapshot.config.bind_addr ?? "127.0.0.1";
  return gatewayDisplayAddress(rawAddr, unifiedGatewayPort(snapshot));
}

export function unifiedGatewayHost(snapshot: UnifiedGatewaySnapshot | null): string {
  if (!snapshot) return "127.0.0.1";
  return gatewayHostFromAddr(snapshot.addr ?? snapshot.config.bind_addr ?? "127.0.0.1") || "127.0.0.1";
}

/** 侧栏 / 顶栏 / 页头只取端口数字；未读取时显示 —。 */
export function unifiedGatewayPort(snapshot: UnifiedGatewaySnapshot | null): string {
  return snapshot?.config.port != null ? String(snapshot.config.port) : "—";
}
