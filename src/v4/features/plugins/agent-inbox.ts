// 概览页「行动收件箱」→ Agent 官方 logo 的纯映射（无 React 依赖，便于 vitest）。
// 原型依据：docs/prototype/iteration-2026-12-v13.html 第 2657–2710 行 viewOverview
// （收件箱条目带 pid：idx0=workbuddy、账号健康=pidForScope(cooling.scope)、其余 generic），
// 以及第 11619 行概览本页说明「先看行动收件箱：每条都带 Agent 徽标」。
// 说明：原型收件箱模板本身保留语义化 inbox-ico 状态瓦片，平台标识是文本 chip；
// 这里只在能确定唯一 Agent 时挂官方 AgentLogo（size="log" 17px，与收件箱标题行匹配），
// 无法确定单一 Agent 的全局条目（网关 / 插件目录 / 全局路由 / 外部 sidecar）不臆造 logo。

import { AGENT_PLUGINS } from "./agent-plugins";

/** 账号 scope（如 wb-cn / trae-global / doubao-cn）反查所属账号型 Agent id；无匹配返回 null。 */
export function agentIdForAccountScope(scope: string | null | undefined): string | null {
  if (!scope) return null;
  const hit = AGENT_PLUGINS.find(
    (a) => a.kind === "account" && a.accountScopes.includes(scope),
  );
  return hit ? hit.id : null;
}

/**
 * 一组账号若全部属于同一个可识别 Agent（允许同 Agent 的 cn/global 多 scope 混合），
 * 返回该 Agent id；列表为空、含未知 scope 或跨 Agent 混合时返回 null（不臆造单一徽标）。
 */
export function singleAgentIdForAccounts(
  accounts: readonly { scope?: string | null }[],
): string | null {
  if (accounts.length === 0) return null;
  const ids = accounts.map((a) => agentIdForAccountScope(a.scope));
  if (ids.some((id) => id === null)) return null;
  const first = ids[0] as string;
  return ids.every((id) => id === first) ? first : null;
}
