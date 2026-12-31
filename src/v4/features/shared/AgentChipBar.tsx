// 通用 Agent 筛选条（A1-14 / A2-23 收敛）。
// 额度页 AgentFilterBar 与账号页 AccountAgentFilterBar 共用（两者现均渲染 logo-only 芯片；
// name-count 变体保留兼容）。两个旧组件保留原导出名与 props，内部为薄封装。
//
// 2026-12-24 用户指示「整个项目的所有 agent 都不需要分隔」：
// 全部 + 当前可见 Agent 只渲染一行平铺，不再分组、不再画分隔线（含「全部」之后）。

import { AgentLogo } from "../plugins/AgentLogo";
import { AGENT_FILTER_ALL_ID } from "../plugins/agent-plugins";

export interface AgentChipBarProps<T extends { id: string; name: string }> {
  /** 当前选中："all" 或 Agent id。 */
  active: string;
  onSelect: (id: string) => void;
  /** 未读时省略；成功返回空集合才显示 0。 */
  allCount?: number;
  /**
   * logo：仅 logo 芯片（额度页 / 账号页现行）；
   * name-count：logo + 名称 + 计数（保留兼容）。
   */
  variant: "logo" | "name-count";
  /** 容器 role="group" 的 aria-label。 */
  ariaLabel: string;
  /** 「全部」按钮 title。 */
  allTitle: string;
  /** 容器附加 class（基础恒为 agp-bar；账号页传 "aaf-bar"）。 */
  containerClassName?: string;
  /** 平铺展示的 Agent 列表（按传入顺序渲染；不分组、无分隔线）。 */
  agents: readonly T[];
  /** name-count 变体每个 Agent 的计数；缺省按 0 渲染。 */
  counts?: Record<string, number>;
  /** 芯片 title 自定义（如账号数 / 功能集）；缺省用 agent.name。 */
  chipTitle?: (agent: T) => string;
}

export function AgentChipBar<T extends { id: string; name: string }>({
  active,
  onSelect,
  allCount,
  variant,
  ariaLabel,
  allTitle,
  containerClassName,
  agents,
  counts,
  chipTitle,
}: AgentChipBarProps<T>) {
  const isAll = active === AGENT_FILTER_ALL_ID;
  return (
    <div
      className={`agp-bar${containerClassName ? ` ${containerClassName}` : ""}`}
      data-role="v10-agent-filter"
      role="group"
      aria-label={ariaLabel}
    >
      <span className="agp-bar-label">Agent</span>
      <div className="agp-bar-row">
        <button
          type="button"
          className={`agp-chip agp-chip-all${isAll ? " on" : ""}`}
          data-act="v10-agent|all"
          aria-pressed={isAll}
          title={allTitle}
          onClick={() => onSelect(AGENT_FILTER_ALL_ID)}
        >
          <span>全部</span>
          {allCount != null && <i className="agp-chip-n">{allCount}</i>}
        </button>

        {agents.map((agent) => {
          const on = active === agent.id;
          const n = counts?.[agent.id] ?? 0;
          const title = chipTitle ? chipTitle(agent) : agent.name;
          return (
            <button
              key={agent.id}
              type="button"
              className={
                variant === "logo"
                  ? `agp-chip agp-chip-logo${on ? " on" : ""}`
                  : `agp-chip${on ? " on" : ""}`
              }
              data-act={`v10-agent|${agent.id}`}
              data-agent-chip={agent.id}
              aria-pressed={on}
              aria-label={variant === "logo" ? agent.name : undefined}
              title={title}
              onClick={() => onSelect(agent.id)}
            >
              <AgentLogo id={agent.id} size="bar" />
              {variant === "name-count" ? (
                <>
                  <span className="aaf-name">{agent.name}</span>
                  <i className="agp-chip-n">{n}</i>
                </>
              ) : null}
            </button>
          );
        })}
      </div>
    </div>
  );
}
