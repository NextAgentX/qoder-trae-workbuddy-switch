import { useCallback, useEffect, useRef, useState, type DependencyList } from "react";

import { asError } from "@/lib/api";

/**
 * `useAccounts` —— 账号列表类页面的**统一取数生命周期**（WS-25）。
 *
 * ## 它统一什么
 *
 * 把 Qoder 账号页原来散在页面里的「本地 state + `reload()` 直调 api」收成一份：
 *
 * - `data` / `error` / `loading` / `reload` 四个标准出口；
 * - **竞态保护**：单调递增的请求序号，旧请求晚于新请求返回时直接丢弃，不覆盖新数据；
 * - **卸载保护**：组件卸载后不再 `setState`（`aliveRef`）；
 * - **错误语义**：每次 `reload` 开始先清错；失败时格式化错误文案（`api.asError`，
 *   与页面旧 `setError(api.asError(e))` 同源），且**保留上一份数据**（不清空列表）。
 *
 * ## 刻意不统一什么（以实际页面为准，不过度抽象）
 *
 * - **Trae 页不接入**：它走 `useCachedResource` 的跨挂载快照 / `revalidate` 同键复用 /
 *   `slow` / `patch` / `at` 语义，是另一套更厚的缓存层；本 hook 只做组件内本地取数，
 *   硬套会改变其缓存与轮询时序。详见 WS-25 报告。
 * - **WB / 聚合页不接入**：数据源是 zustand `useAccountsStore` / aggregate hooks，
 *   不是页面内 `loader()`。
 * - 本 hook **不做**缓存、轮询、乐观更新、慢加载提示 —— 这些页面已有专门 hook
 *   （`useCachedResource` / `useAutoRefreshWhenVisible` / `useRefreshAction`），不重复造。
 *
 * ## 加载时序（与 Qoder 旧实现逐项对齐）
 *
 * | 时机 | `loading` | `data` | `error` |
 * |:--|:--|:--|:--|
 * | 首屏请求在飞、尚无数据 | `true`（骨架判据） | `null` | `null` |
 * | 首屏成功 | `false` | 结果 | `null` |
 * | 首屏失败（无 `fallbackData`） | `false` | `null` | 错误文案 |
 * | 首屏失败（有 `fallbackData`） | `false` | 兜底值 | 错误文案 |
 * | 有旧数据时后台 `reload` | `false`（不闪骨架） | 旧数据（成功后替换） | 开始时清空 |
 * | 后台 `reload` 失败 | `false` | **保留旧数据** | 错误文案 |
 *
 * `loading` 只在「尚无数据且请求在飞」时为 true，与 Qoder 旧的 `accounts === null`
 * 骨架判据等价；有旧值后的刷新不退回骨架（与 `useCachedResource.loading` 同口径）。
 */
export interface UseAccountsOptions<T> {
  /**
   * 自动加载依赖：变化时重新发起一次加载（默认仅挂载时加载一次）。
   *
   * 页面作用域 / 产品线变体变化时把它传进来（如 `deps: [scope]`），等价于旧写法
   * `useEffect(() => void reload(), [reload])` —— `reload` 身份稳定，真正的重取触发
   * 由这里的显式依赖负责。
   */
  deps?: DependencyList;
  /**
   * 失败且此前**没有任何数据**时落入的兜底值。
   *
   * 对齐 Qoder 旧实现 `setAccounts((prev) => prev ?? [])`：首屏失败也要把「未加载(null)」
   * 落成「空列表([])」，页面据此渲染空态卡（内含错误文案与「重新检测」），而不是一直骨架。
   * 已有数据时失败**保留旧数据**，不会用兜底覆盖。
   */
  fallbackData?: T;
}

export interface UseAccountsResult<T> {
  /** 最近一次成功数据；失败时保留上一份（首屏失败则为 `fallbackData` 或 `null`）。 */
  data: T | null;
  /** 已格式化的错误文案；每次重新加载开始时清空（与旧 `setError("")` 一致）。 */
  error: string | null;
  /** 首屏（尚无数据）请求在飞；有旧数据时的后台刷新为 false（不闪骨架）。 */
  loading: boolean;
  /** 强制重取并等待完成；变更动作（删除 / 导入 / 恢复等）成功后调用。 */
  reload: () => Promise<void>;
}

export function useAccounts<T>(loader: () => Promise<T>, options: UseAccountsOptions<T> = {}): UseAccountsResult<T> {
  const { deps, fallbackData } = options;

  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [inFlight, setInFlight] = useState(false);

  // loader / fallback 每次渲染可能是新身份（useCallback 依赖、内联对象），放进 ref，
  // 让 `reload` 保持稳定身份，effect 依赖只认显式 `deps`。
  const loaderRef = useRef(loader);
  loaderRef.current = loader;
  const fallbackRef = useRef(fallbackData);
  fallbackRef.current = fallbackData;

  /** 单调递增的请求序号：只接受最新一次请求的结果（竞态保护）。 */
  const seqRef = useRef(0);
  /** 组件存活标志：卸载后不再 setState（React 18+ 虽静默 no-op，仍显式挡住尾段）。 */
  const aliveRef = useRef(true);

  const reload = useCallback(async () => {
    const seq = ++seqRef.current;
    setInFlight(true);
    // 与 Qoder 旧 `reload` 开头 `setError("")` 一致：重试立即清掉旧错误条。
    setError(null);
    try {
      const result = await loaderRef.current();
      // 旧请求晚于新请求返回，或组件已卸载：丢弃结果，不覆盖新数据、不触发 setState。
      if (!aliveRef.current || seq !== seqRef.current) return;
      setData(result);
      setError(null);
    } catch (e) {
      if (!aliveRef.current || seq !== seqRef.current) return;
      setError(asError(e));
      // 有旧数据保留旧数据；首屏失败用兜底把 null 落成空态（Qoder `prev ?? []` 语义）。
      setData((prev) => prev ?? fallbackRef.current ?? null);
    } finally {
      if (aliveRef.current && seq === seqRef.current) setInFlight(false);
    }
  }, []);

  // 存活标志单独一个挂载 effect：setup 置 true（StrictMode 开发模式挂载→卸载→重挂载
  // 演练后仍可用），cleanup 置 false。
  useEffect(() => {
    aliveRef.current = true;
    return () => {
      aliveRef.current = false;
    };
  }, []);

  // 挂载即加载；`deps` 变化（作用域 / 变体切换）时重取。`reload` 身份稳定，不进依赖。
  useEffect(() => {
    void reload();
    // deps 由调用方显式声明；reload 是稳定 useCallback。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [reload, ...(deps ?? [])]);

  return {
    data,
    error,
    loading: inFlight && data === null,
    reload,
  };
}
