// 额度页顶部 logo-only Agent 筛选条（v11 原型 1:1 对齐）。
// 原型依据：v13 html 第 11820–11845 行 v11AgentBar（容器 data-role="v10-agent-filter"，
// 按钮 data-act="v10-agent|<id>" / data-agent-chip）；v10 版见第 11323–11340 行。
// 结构：全部（带账号总数）+ 分隔 + 6 个账号型 logo + 分隔 + 14 个接入/用量型 logo。
// 无文字 chip；名称 / 功能集 / 账号数放 title 与 aria-label（spec §10.4）。
// A1-14/A2-23：骨架收敛到 features/shared/AgentChipBar，本文件保留原导出名与 props。

import { useMemo } from "react";

import { AgentChipBar } from "../shared/AgentChipBar";
import { AGENT_FILTER_ALL_ID, getAgentPlugin, agentFilterTitle } from "./agent-plugins";
import { agentBarGroups, type AgentEnabledMap } from "./agent-filter";

export interface AgentFilterBarProps {
  /** 当前选中："all" 或 Agent id。 */
  active: string;
  onSelect: (id: string) => void;
  /** 插件开关表（关闭的插件不出现）。 */
  enabled: AgentEnabledMap;
  /** 每个账号型 Agent 的真实账号数（title 用）。 */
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
  const groups = useMemo(() => agentBarGroups(enabled), [enabled]);
  const allCount = totalAccounts ?? accountCounts?.all ?? 0;

  return (
    <AgentChipBar
      variant="logo"
      active={active}
      onSelect={onSelect}
      allCount={allCount}
      ariaLabel="按 Agent 插件筛选额度与用量"
      allTitle="全部 Agent"
      sections={[
        { key: "accounts", label: "账号型 Agent", agents: groups.accounts },
        { key: "clients", label: "接入 / 用量型 Agent", agents: groups.clients },
      ]}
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
