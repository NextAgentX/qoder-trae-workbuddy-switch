// 19 个「非后端目录」Agent 开关 → v4-policies.json `agentPlugins.enabled` 的持久化。
//
// 背景（本轮遗留 #4）：
// - 开关 state 仍由 useAgentPluginStore（zustand + localStorage）承载，localStorage 仅作首屏缓存；
// - 挂载时 useAgentPluginPersistence 调 getV4Policies()，以 policies.agentPlugins.enabled 为权威值合并；
// - 切换时乐观更新 store + zustand persist 写 localStorage，随后「读最新 policies → 只合并
//   agentPlugins.enabled → saveV4Policies 整体覆盖保存」，避免覆盖其它页面刚写入的 routing/config 段；
// - 保存失败回滚 store 到切换前的值并 toast；
// - 后端目录 Agent（出厂 mcode → minimax-code，以及运行时同名外部条目）继续走
//   useAgentPluginBackendSync 的 listPlugins / setPluginEnabled 真实读写，不写本段。
//
// 纯逻辑（合并 / 选 id / 回滚）与异步编排（依赖可注入）都在本文件，vitest 直接覆盖。

import { toast } from "sonner";

import * as api from "@/lib/api";
import type { V4Policies } from "@/lib/api/policies";
import type { PluginCatalog } from "@/lib/types/plugins";
import { AGENT_PLUGINS } from "./agent-plugins";
import type { AgentEnabledMap } from "./agent-filter";
import { mappedAgentIds } from "./agent-backend-map";
import { useAgentPluginStore } from "./useAgentPluginStore";

/** 出厂目录下走后端真实插件接口的 Agent（mcode ↔ minimax-code，见 agent-backend-map）。 */
export const BACKEND_MANAGED_AGENT_IDS: readonly string[] = ["mcode"];

/**
 * 当前目录下应落 `agentPlugins.enabled` 的 Agent id：
 * 排除出厂后端映射（mcode）与运行时已映射到真实后端条目的 Agent（同名外部插件）。
 * catalog 为 null（demo / 目录未加载）时仅排除静态 mcode，其余 19 个走 policies。
 */
export function localPersistAgentIds(catalog: PluginCatalog | null): string[] {
  const mapped = new Set<string>([
    ...BACKEND_MANAGED_AGENT_IDS,
    ...mappedAgentIds(catalog),
  ]);
  return AGENT_PLUGINS.map((p) => p.id).filter((id) => !mapped.has(id));
}

/**
 * 整体保存前的段合并：以「刚读回的最新 policies」为底，只覆盖本批本地 Agent 的
 * `agentPlugins.enabled` 键；routing / automation / privacy / ui / config 等段原样保留，
 * 避免覆盖其它页面在两次读取之间刚写入的内容。
 *
 * 注意：只写 persistIds 内、且当前 enabled 中确为布尔的键；服务端归一化也只保留布尔值。
 */
export function mergeAgentPluginsSection(
  latest: V4Policies,
  enabled: AgentEnabledMap,
  persistIds: readonly string[],
): V4Policies {
  const previousEnabled = latest.agentPlugins?.enabled ?? {};
  const nextEnabled: Record<string, boolean> = { ...previousEnabled };
  for (const id of persistIds) {
    if (typeof enabled[id] === "boolean") {
      nextEnabled[id] = enabled[id] as boolean;
    }
  }
  return {
    ...latest,
    agentPlugins: {
      ...(latest.agentPlugins ?? { enabled: {} }),
      enabled: nextEnabled,
    },
  };
}

/** 失败回滚纯函数：把指定 Agent 的开关恢复到切换前的值。 */
export function rollbackAgentEnabled(
  enabled: AgentEnabledMap,
  id: string,
  previous: boolean,
): AgentEnabledMap {
  return { ...enabled, [id]: previous };
}

/**
 * 模块级串行队列：policies 的「读最新 → 合并 → 整体保存」必须排队执行，
 * 避免两个开关并发时都基于同一旧快照合并、后保存覆盖先保存的键（丢失更新）。
 * 链尾吞掉失败，保证一次保存失败不会阻断后续任务；任务自身的结果/拒绝仍返回给调用方。
 */
let persistChain: Promise<void> = Promise.resolve();

function enqueuePersist<T>(task: () => Promise<T>): Promise<T> {
  const run = persistChain.then(task, task);
  persistChain = run.then(
    () => undefined,
    () => undefined,
  );
  return run;
}

export interface PersistLocalToggleDeps {
  getPolicies?: () => Promise<{ policies: V4Policies }>;
  savePolicies?: (policies: V4Policies) => Promise<{ ok: boolean; policies: V4Policies }>;
  getState?: () => { enabled: AgentEnabledMap };
  setEnabled?: (id: string, on: boolean) => void;
  toastError?: (message: string) => void;
  /** 最新后端插件目录（用于排除运行时已映射条目）；缺省 null。 */
  catalog?: PluginCatalog | null;
  /** 乐观更新前的旧值；失败回滚目标。缺省取当前 store 值。 */
  previous?: boolean;
}

export interface PersistLocalToggleResult {
  ok: boolean;
  rolledBack: boolean;
}

/**
 * 切换一个「本地持久化」Agent 开关后的保存编排：
 * 1. 读最新 policies（整体覆盖保存的前提，避免 clobber 其它段）；
 * 2. 合并当前 store 中该 Agent 的布尔值到 agentPlugins.enabled；
 * 3. saveV4Policies 整体保存；
 * 4. 任意一步失败：把 store 回滚到 previous 并 toast 错误。
 *
 * 调用方（useAgentPluginBackendSync）已先做乐观 setAgentEnabled；previous 必须在乐观写入前捕获。
 * 后端映射 Agent（mcode 等）不应调用本函数（调用方按 backendId 分流）。
 */
export async function persistLocalAgentToggle(
  agentId: string,
  next: boolean,
  deps: PersistLocalToggleDeps = {},
): Promise<PersistLocalToggleResult> {
  const getPolicies = deps.getPolicies ?? (() => api.getV4Policies());
  const savePolicies = deps.savePolicies ?? ((p) => api.saveV4Policies(p));
  const getState = deps.getState ?? (() => useAgentPluginStore.getState());
  const setEnabled =
    deps.setEnabled ?? ((id: string, on: boolean) => useAgentPluginStore.getState().setAgentEnabled(id, on));
  const toastError =
    deps.toastError ?? ((message: string) => toast.error(message));
  const catalog = deps.catalog ?? null;

  // 防御：若该 Agent 实际已映射后端条目，不走 policies（由后端同步路径负责）。
  if (!localPersistAgentIds(catalog).includes(agentId)) {
    return { ok: true, rolledBack: false };
  }

  // 读-合并-写进入模块级串行队列：并发切换不同 id 时，后一个任务基于前一个保存后的
  // 最新 policies 合并，避免丢失更新。
  return enqueuePersist(async () => {
    // previous 由调用方在乐观更新前传入；独立调用时以当前 store 值为准（此时通常已是新值，
    // 回滚目标退化为 next 的反值仅作兜底，正常路径由 hook 传参）。
    const previous =
      typeof deps.previous === "boolean"
        ? deps.previous
        : getState().enabled[agentId] !== false;

    try {
      const { policies } = await getPolicies();
      // 以显式传入的 next 为准覆盖该键（调用方已乐观写入 store；注入 getState 的测试也不依赖其时序）。
      const currentEnabled = { ...getState().enabled, [agentId]: next };
      const merged = mergeAgentPluginsSection(policies, currentEnabled, [agentId]);
      await savePolicies(merged);
      return { ok: true, rolledBack: false };
    } catch (error) {
      setEnabled(agentId, previous);
      toastError(`Agent 开关保存失败，已回滚：${api.asError(error)}`);
      return { ok: false, rolledBack: true };
    }
  });
}

export interface PersistBulkToggleDeps extends PersistLocalToggleDeps {
  /** 批量乐观更新前的完整 enabled 快照；失败时逐键回滚。 */
  previousEnabled?: AgentEnabledMap;
}

/**
 * 批量保存（如「全部打开」）：读一次最新 policies → 合并全部本地 Agent 键 → 一次 save。
 * 失败时把每个本地 Agent 回滚到 previousEnabled 并 toast。后端映射 Agent 不在 ids 内。
 */
export async function persistLocalAgentsBulk(
  nextEnabled: AgentEnabledMap,
  deps: PersistBulkToggleDeps = {},
): Promise<PersistLocalToggleResult> {
  const getPolicies = deps.getPolicies ?? (() => api.getV4Policies());
  const savePolicies = deps.savePolicies ?? ((p) => api.saveV4Policies(p));
  const getState = deps.getState ?? (() => useAgentPluginStore.getState());
  const setEnabled =
    deps.setEnabled ?? ((id: string, on: boolean) => useAgentPluginStore.getState().setAgentEnabled(id, on));
  const toastError =
    deps.toastError ?? ((message: string) => toast.error(message));
  const catalog = deps.catalog ?? null;
  const ids = localPersistAgentIds(catalog);
  const previousEnabled = deps.previousEnabled ?? getState().enabled;

  // 批量保存同样进入串行队列，避免与单开关保存并发时互相覆盖。
  return enqueuePersist(async () => {
    try {
      const { policies } = await getPolicies();
      const merged = mergeAgentPluginsSection(policies, nextEnabled, ids);
      await savePolicies(merged);
      return { ok: true, rolledBack: false };
    } catch (error) {
      for (const id of ids) {
        if (typeof previousEnabled[id] === "boolean") {
          setEnabled(id, previousEnabled[id] as boolean);
        }
      }
      toastError(`Agent 开关批量保存失败，已回滚：${api.asError(error)}`);
      return { ok: false, rolledBack: true };
    }
  });
}
