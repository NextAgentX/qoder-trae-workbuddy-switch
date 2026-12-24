// 账本覆盖条（新组件）—— docs/specs/QUOTA-PAGE-REDESIGN-2026-12.md §3.1。
//
// 一行常驻、随 Agent 切换更新，回答「我现在看的是哪本账、覆盖到哪、什么没被算进去」：
// - 每个命中的账本一个 chip（点开看数据源 / 覆盖对象 / 口径一句话）；
// - 未命中的账本不出现（不给幽灵 chip）；一本都没命中时写去向提示；
// - 右侧常驻「各账本由不同数据源产生，不相加」+ 数据截至时间（有后端时间才写）。

import { useState } from "react";

import { Chip } from "../../ui";
import { getAgentPlugin } from "../plugins/agent-plugins";
import {
  QUOTA_LEDGERS,
  coverageNote,
  ledgersForAgent,
  unmappedAgentNote,
  type QuotaLedgerId,
} from "./quota-ledger";

export interface QuotaCoverageBarProps {
  /** 当前选中的 Agent id（"all" = 全部 Agent）。 */
  agentId: string;
  /** 后端给的「数据截至」（如「截至 14:32」）；未知传 null，不拿前端时钟猜。 */
  asOf?: string | null;
}

export function QuotaCoverageBar({ agentId, asOf }: QuotaCoverageBarProps) {
  const [open, setOpen] = useState<QuotaLedgerId | null>(null);
  const ledgers = ledgersForAgent(agentId);
  const agent = agentId === "all" ? null : getAgentPlugin(agentId);
  const who = agent ? agent.name : "全部 Agent";
  const openMeta = open ? QUOTA_LEDGERS[open] : null;

  return (
    <div className="qcov" data-role="quota-coverage-bar" data-agent={agentId}>
      <div className="qcov-row">
        <span className="qcov-who">
          当前：<b>{who}</b>
        </span>
        <span className="qcov-label">命中账本</span>
        <span className="qcov-chips" role="group" aria-label="命中的账本">
          {ledgers.map((id) => {
            const meta = QUOTA_LEDGERS[id];
            const active = open === id;
            return (
              <button
                key={id}
                type="button"
                className={`qcov-chip${active ? " on" : ""}`}
                data-role="quota-ledger-chip"
                data-ledger={id}
                aria-expanded={active}
                aria-label={`${meta.name}（${meta.unit}）：点击查看口径`}
                title={`${meta.name} · ${meta.unit}`}
                onClick={() => setOpen(active ? null : id)}
              >
                {meta.name}
              </button>
            );
          })}
          {ledgers.length === 0 ? (
            <span className="qcov-none" data-role="quota-ledger-none">
              {agent ? unmappedAgentNote(agent.name) : "未命中任何账本"}
            </span>
          ) : null}
        </span>
        <span className="grow" />
        <span className="qcov-note" data-role="quota-coverage-note">
          {coverageNote(agentId)}
          {asOf ? <span className="qcov-asof"> · 数据{asOf}</span> : null}
        </span>
      </div>
      {openMeta ? (
        <div className="qcov-detail" data-role="quota-ledger-detail" data-ledger={openMeta.id}>
          <Chip outline>{openMeta.unit}</Chip>
          <span>
            <b>{openMeta.name}</b> · 数据源：{openMeta.source} · 覆盖：{openMeta.covers}
          </span>
          <span className="qcov-detail-note">{openMeta.note}</span>
          <button type="button" className="btn sm ghost" onClick={() => setOpen(null)}>
            收起
          </button>
        </div>
      ) : null}
    </div>
  );
}