// 额度页顶部 logo-only Agent 筛选条。
// 原型依据：v13 html 第 11820–11845 行 v11AgentBar（容器 data-role="v10-agent-filter"，
// 按钮 data-act="v10-agent|<id>" / data-agent-chip）。
// 结构（2026-12-24 用户指示：所有 Agent 都不需要分隔）：全部（带账号总数）+ 20 个 Agent logo
// 平铺一行，不分组、不画分隔线；关闭的插件不出现。
// 无文字 chip；名称 / 功能集 / 账号数放 title 与 aria-label（spec §10.4）。
// A1-14/A2-23：骨架收敛到 features/shared/AgentChipBar，本文件保留原导出名与 props。

import { useMemo } from "react";

import { AgentChipBar } from "../shared/AgentChipBar";
import { AGENT_FILTER_ALL_ID, getAgentPlugin, agentFilterTitle } from "./agent-plugins";
import { visibleAgents, type AgentEnabledMap } from "./agent-filter";

export interface AgentFilterBarProps {
  /** 当前选中："all" 或 Agent id。 */
  active: string;
  onSelect: (id: string) => void;
  /** 插件开关表（关闭的插件不出现）。 */
  enabled: AgentEnabledMap;
  /** 每个 Agent 的真实账号数（title 用）。 */
  accountCounts?: Record<string, number>;
  /** 「全部」徽标账号总数；缺省取 accountCounts.all。 */
  totalAccounts?: number;
}

export function AgentFilterBar({
  active,
  onSelect,
  enabled,
  accountCounts,
  totalAccounts,
}: AgentFilterBarProps) {
  const agents = useMemo(() => visibleAgents(enabled), [enabled]);
  const allCount = totalAccounts ?? accountCounts?.all ?? 0;

  return (
    <AgentChipBar
      variant="logo"
      active={active}
      onSelect={onSelect}
      allCount={allCount}
      ariaLabel="按 Agent 插件筛选额度与用量"
      allTitle="全部 Agent"
      agents={agents}
      chipTitle={(agent) => {
        const plugin = getAgentPlugin(agent.id);
        if (!plugin) return agent.id;
        const n = accountCounts?.[agent.id];
        return agentFilterTitle(plugin, typeof n === "number" ? n : undefined);
      }}
    />
  );
}

// 保持 AGENT_FILTER_ALL_ID 可从本模块继续 import（历史调用方兼容）。
export { AGENT_FILTER_ALL_ID };