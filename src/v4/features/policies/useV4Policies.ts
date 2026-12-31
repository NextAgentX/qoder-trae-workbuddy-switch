// v4 控制面策略的加载 / 保存 hook（get_v4_policies / save_v4_policies）。
// 仅负责状态与错误传递；toast 由调用方在 save 成功 / 失败时统一提示，
// 便于各面板复用同一份 policies 与 saving 状态。
import { useCallback, useEffect, useRef, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { emptyV4Policies, type V4Policies } from "@/lib/api/policies";

/* A2-21：多实例保存串行队列。Config 页 ConfigProjectSection 与 Settings 页 CompactModePanel
   等可能各自挂载 useV4Policies；模块级队列把「重读最新 → 段级合并 → 写回」串行化，
   避免两个实例的 read-modify-write 交错。队列本身不因单次保存失败而中断（失败由调用方 catch）。 */
let saveChain: Promise<void> = Promise.resolve();
function enqueuePolicySave<T>(task: () => Promise<T>): Promise<T> {
  const run = saveChain.then(task, task);
  saveChain = run.then(() => undefined, () => undefined);
  return run;
}

/** 两段策略是否内容相同（策略均为 JSON 纯数据；引用相同直接命中，否则 JSON 比较兜底）。 */
function samePolicySegment(a: unknown, b: unknown): boolean {
  if (Object.is(a, b)) return true;
  if (a == null || b == null || typeof a !== "object" || typeof b !== "object") return a === b;
  try {
    return JSON.stringify(a) === JSON.stringify(b);
  } catch {
    return false;
  }
}

/**
 * A2-21：save 前以服务端最新 policies 为底做**段级合并**。
 * - 本实例相对自己最近快照 `base` 引用未变、或内容深相等的段（patchX 保持未改段引用；
 *   buildSavePolicies 从最新 fresh 展开会产生新引用但内容相同）→ 视为「未改」，保留 `fresh`；
 * - 其余段视为本实例持有且脏，用 `next` 覆盖；
 * - `base` 为 null（首帧未加载即保存）时信任调用方整体提交 `next`。
 * 同一段内两个实例并发编辑不在段级合并范围内（最后写入胜出），由串行队列保证不发生交错覆盖。
 */
export function mergePoliciesForSave(
  fresh: V4Policies,
  base: V4Policies | null,
  next: V4Policies,
): V4Policies {
  if (!base) return next;
  const merged: V4Policies = { ...fresh };
  for (const key of Object.keys(next) as (keyof V4Policies)[]) {
    const candidate = next[key];
    const baseSegment = base[key];
    if (Object.is(candidate, baseSegment) || samePolicySegment(candidate, baseSegment)) {
      continue; // 本实例未改该段：保留服务端最新值，避免陈旧快照覆盖他实例写入。
    }
    // key 为联合键，逐键赋值需走索引签名（运行时键值与 next 同源，类型安全由 V4Policies 保证）。
    (merged as unknown as Record<string, V4Policies[keyof V4Policies]>)[key] = candidate;
  }
  return merged;
}

export interface V4PoliciesApi {
  policies: V4Policies | null;
  loading: boolean;
  error: string | null;
  saving: boolean;
  reload: () => Promise<void>;
  /** 整体覆盖保存；成功时回写后端归一化值并 toast，失败 toast 且返回 false。 */
  save: (next: V4Policies, okMessage?: string) => Promise<boolean>;
  setPolicies: (next: V4Policies | null) => void;
}

export function useV4Policies(): V4PoliciesApi {
  const [policies, setPoliciesState] = useState<V4Policies | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  /* 本实例最近一次已知 policies（reload / save 回写后同步），供 save 段级合并比对，避免闭包陈旧。 */
  const policiesRef = useRef<V4Policies | null>(null);
  policiesRef.current = policies;

  const setPolicies = useCallback((next: V4Policies | null) => {
    policiesRef.current = next;
    setPoliciesState(next);
  }, []);

  const reload = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const res = await api.getV4Policies();
      const latest = res.policies ?? emptyV4Policies();
      policiesRef.current = latest;
      setPoliciesState(latest);
    } catch (e) {
      setError(api.asError(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  const save = useCallback(async (next: V4Policies, okMessage?: string) => {
    setSaving(true);
    try {
      /* A2-21：串行队列 + save 前重读 + 段级合并，避免多实例陈旧快照整体覆盖。 */
      const outcome = await enqueuePolicySave(async () => {
        let fresh: V4Policies | null = null;
        try {
          const freshRes = await api.getV4Policies();
          fresh = freshRes.policies ?? emptyV4Policies();
        } catch {
          /* 重读失败不阻断保存：退化为直接提交 next（保持旧行为的可用性）。 */
          fresh = null;
        }
        const merged = fresh ? mergePoliciesForSave(fresh, policiesRef.current, next) : next;
        const res = await api.saveV4Policies(merged);
        return { policies: res.policies ?? merged, projection: res.projection };
      });
      policiesRef.current = outcome.policies;
      setPoliciesState(outcome.policies);
      /* 侧栏「N 草稿」徽标（真实模式）读的是 get_v4_policies → 保存后通知壳层立即刷新。 */
      try { window.dispatchEvent(new Event("v4:refresh-badges")); } catch { /* 非浏览器环境忽略 */ }
      const projection = outcome.projection;
      const baseMessage = okMessage ?? "已保存到本机 v4-policies.json";
      if (projection && (projection.applied.length > 0 || projection.issues.length > 0)) {
        const parts = [baseMessage];
        if (projection.applied.length > 0) parts.push(`已投影 ${projection.applied.length} 个指令文件`);
        if (projection.issues.length > 0) parts.push(`投影提示：${projection.issues[0].message}`);
        toast(parts.join("；"));
      } else {
        toast(baseMessage);
      }
      return true;
    } catch (e) {
      toast(`保存失败：${api.asError(e)}`);
      return false;
    } finally {
      setSaving(false);
    }
  }, []);

  return { policies, loading, error, saving, reload, save, setPolicies };
}

/** 生成面板内新建条目的短 id（前缀 + 时间戳 + 随机串）。 */
export function uid(prefix: string): string {
  return `${prefix}_${Date.now().toString(36)}${Math.random().toString(36).slice(2, 7)}`;
}
