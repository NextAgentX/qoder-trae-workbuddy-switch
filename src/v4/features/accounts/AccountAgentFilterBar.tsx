// 账号页 Agent 筛选条（S6 残余收口）：
// 原型依据：docs/prototype/iteration-2026-12-v13.html
//   - v10AgentBar（第 11317–11340 行）：容器 data-role="v10-agent-filter"，
//     按钮 data-act="v10-agent|<id>" / data-agent-chip，「全部」带账号总数；
//   - 账号页 v10ViewAccounts（第 11103–11185 行）：账号型 Agent 与卡片分组同级，
//     「删除外部平台（6）摘要行」，6 个账号型 Agent 同级展示（spec PROTOTYPE-V13 §账号页）。
// 与额度页 AgentFilterBar 的区别：本组件只渲染 6 个账号型 Agent，且 chip 带名称 + 账号数
// （任务要求 logo bar 22px 与账号数）；关闭的插件由 agentBarGroups 过滤，不出现、其账号隐藏。
// A1-14/A2-23：骨架收敛到 features/shared/AgentChipBar，本文件保留原导出名与 props。

import { useMemo } from "react";

import { AgentChipBar } from "../shared/AgentChipBar";
import { AGENT_FILTER_ALL_ID, agentFilterTitle, loginableAgents } from "../plugins/agent-plugins";
import {
  accountCountForAgent,
  totalAccountCount,
  type AgentEnabledMap,
} from "../plugins/agent-filter";
import type { V4Account } from "../../useAccountsData";
import "./accounts.css";

export interface AccountAgentFilterBarProps {
  /** 当前选中："all" 或账号型 Agent id。 */
  active: string;
  onSelect: (id: string) => void;
  /** 插件开关表（关闭的插件不出现）。 */
  enabled: AgentEnabledMap;
  /** 已按「关闭插件隐藏账号」过滤后的账号列表（计数口径与页面一致）。 */
  accounts: readonly V4Account[];
}

export function AccountAgentFilterBar({ active, onSelect, enabled, accounts }: AccountAgentFilterBarProps) {
  const loginable = useMemo(
    () => loginableAgents().filter((p) => enabled[p.id] !== false),
    [enabled],
  );
  const total = useMemo(() => totalAccountCount(accounts), [accounts]);
  const counts = useMemo(() => {
    const map: Record<string, number> = {};
    for (const agent of loginable) {
      map[agent.id] = accountCountForAgent(accounts, agent.id);
    }
    return map;
  }, [loginable, accounts]);

  return (
    <AgentChipBar
      variant="name-count"
      containerClassName="aaf-bar"
      active={active}
      onSelect={onSelect}
      allCount={total}
      ariaLabel="按 Agent 插件筛选账号"
      allTitle="全部可登录 Agent"
      sections={[{ key: "accounts", label: "可登录 Agent", agents: loginable, forceRender: true }]}
      counts={counts}
      chipTitle={(agent) => agentFilterTitle(agent, counts[agent.id] ?? 0)}
    />
  );
}

export { AGENT_FILTER_ALL_ID };
