// 通用 Agent 筛选条（A1-14 / A2-23 收敛）。
// 由额度页 AgentFilterBar（logo-only、账号型 + 接入型两组）与账号页
// AccountAgentFilterBar（logo + 名称 + 计数、仅账号型一组）泛化而来。
// 两个旧组件保留原导出名与 props，内部改为薄封装，渲染 DOM / class / data-role 保持一致。

import { Fragment } from "react";

import { AgentLogo } from "../plugins/AgentLogo";
import { AGENT_FILTER_ALL_ID } from "../plugins/agent-plugins";

export interface AgentChipBarSection<T extends { id: string; name: string }> {
  /** 分组 key（React key 用，不渲染）。 */
  key: string;
  /** 分组 role="group" 的 aria-label。 */
  label: string;
  agents: readonly T[];
  /** 即使 agents 为空也渲染分隔线与空组（账号页原行为：无条件渲染 sep + group）。 */
  forceRender?: boolean;
}

export interface AgentChipBarProps<T extends { id: string; name: string }> {
  /** 当前选中："all" 或 Agent id。 */
  active: string;
  onSelect: (id: string) => void;
  /** 「全部」徽标计数。 */
  allCount: number;
  /**
   * logo：仅 logo 芯片（额度页，agp-chip-logo，两组）；
   * name-count：logo + 名称 + 计数（账号页，agp-chip，一组）。
   */
  variant: "logo" | "name-count";
  /** 容器 role="group" 的 aria-label。 */
  ariaLabel: string;
  /** 「全部」按钮 title。 */
  allTitle: string;
  /** 容器附加 class（基础恒为 agp-bar；账号页传 "aaf-bar"）。 */
  containerClassName?: string;
  /** 分组（按顺序渲染，空组跳过；每组前自动加分隔线）。 */
  sections: readonly AgentChipBarSection<T>[];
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
  sections,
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
          <i className="agp-chip-n">{allCount}</i>
        </button>

        {sections.map((section) =>
          section.agents.length > 0 || section.forceRender ? (
            <Fragment key={section.key}>
              <span className="agp-bar-sep" aria-hidden="true" />
              <div className="agp-bar-grp" role="group" aria-label={section.label}>
                {section.agents.map((agent) => {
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
            </Fragment>
          ) : null,
        )}
      </div>
    </div>
  );
}
