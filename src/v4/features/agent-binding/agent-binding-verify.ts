// Agent 绑定 tab 纯逻辑 · 校验结果归并与解绑专用 Key 推导域。
import type { AgentBindingVerifyItem } from "@/lib/api/agent-bindings";
import type { UnifiedApiKeyView } from "@/lib/api/gateway";

/** 校验结果数组 → 按 agentId 索引的 map（行内展示 detail 用）。 */
export function verifyResultMap(
  results: AgentBindingVerifyItem[],
): Record<string, AgentBindingVerifyItem> {
  const map: Record<string, AgentBindingVerifyItem> = {};
  for (const item of results) {
    map[item.agentId] = item;
  }
  return map;
}

/** 全部校验结果是否均为 applied（空数组视为通过：没有需要校验的对象）。 */
export function verifyAllApplied(results: AgentBindingVerifyItem[]): boolean {
  return results.every((item) => item.status === "applied");
}

/**
 * 找该 Agent 的在用专用统一 Key：统一密钥视图带 `client` 标记（与绑定 agentId 同值）；
 * 已吊销或无 client 标记的通用 Key 不参与「解绑同时吊销」，避免误删其它脚本仍在用的 Key。
 * 多条时取创建时间最新者。
 */
export function findDedicatedKeyForAgent(
  keys: readonly UnifiedApiKeyView[],
  agentId: string,
): UnifiedApiKeyView | undefined {
  const matches = keys.filter((key) => !key.revoked && key.client === agentId);
  if (matches.length === 0) return undefined;
  return [...matches].sort((a, b) => (b.createdAt ?? 0) - (a.createdAt ?? 0))[0];
}

/**
 * §13.2 找该 Agent 在指定平台命名空间下的在用专用 Key。
 * 与 `findDedicatedKeyForAgent` 的区别：平台绑定按命名空间授权，切换平台时
 * 不能复用旧命名空间的 Key；优先返回带明文（可直接写进 Agent 配置）的最新一条。
 */
export function findDedicatedKeyForAgentNamespace(
  keys: readonly UnifiedApiKeyView[],
  agentId: string,
  namespace: string,
): UnifiedApiKeyView | undefined {
  const matches = keys.filter(
    (key) => !key.revoked && key.client === agentId && (key.namespaces ?? []).includes(namespace),
  );
  if (matches.length === 0) return undefined;
  const sorted = [...matches].sort((a, b) => (b.createdAt ?? 0) - (a.createdAt ?? 0));
  return (
    sorted.find((key) => typeof key.plaintext === "string" && key.plaintext.length > 0) ??
    sorted[0]
  );
}

export interface VerifySummary {
  total: number;
  applied: number;
  drift: number;
  abnormal: number;
  allApplied: boolean;
  text: string;
}

/** 校验全部汇总：applied 为成功；drift/missing/error 均计入异常并保留明细。 */
export function summarizeVerifyResults(results: readonly AgentBindingVerifyItem[]): VerifySummary {
  const total = results.length;
  const applied = results.filter((item) => item.status === "applied").length;
  const drift = results.filter((item) => item.status === "drift").length;
  const abnormal = total - applied;
  const allApplied = abnormal === 0;
  return {
    total,
    applied,
    drift,
    abnormal,
    allApplied,
    text: allApplied
      ? `校验全部完成：${applied}/${total} 项已生效`
      : `校验全部完成：${applied}/${total} 项已生效 · ${abnormal} 项异常`,
  };
}
