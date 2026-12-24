// 「用量」tab —— 回答「用在哪、多少钱」。只装会话用量账本（L3，USD）这一本账。
//
// - 全部 / 接入型（有 appType）：cc 仪表盘（受控 appType，不再有 16 个 app chip）+ 账期与成本预估卡；
// - 网关型（WorkBuddy / Trae / Qoder）：只给一句「网关流量不在会话用量账本」+ 去看网关请求日志，
//   不再假装 appType="all" 拉全量会话用量（F8 / §3.3）；
// - 独立账本型：指向额度 tab 的独立账本卡；
// - 无 appType 的接入型：空态 + 网关请求日志入口。
// 对应 docs/specs/QUOTA-PAGE-REDESIGN-2026-12.md §3.3。

import type { QuotaForecast } from "@/lib/api/usage-stats";
import { Icon } from "../../ui";
import type { AgentPlugin } from "../plugins/agent-plugins";
import { UsageDashboard } from "./cc/UsageDashboard";
import { QuotaPeriodCard } from "./QuotaPeriodCard";
import { ExtLedgerHint } from "./QuotaPageParts";
import { gatewayUsageNotice, type QuotaLedgerKind } from "./quota-ledger";

export interface QuotaUsageTabProps {
  kind: QuotaLedgerKind;
  agent: AgentPlugin | null;
  forecast: QuotaForecast | null;
  onForecastChange: (next: QuotaForecast) => void;
  /** 「模型定价」单一入口在成本 tab：用完量 tab 里的按钮把用户送过去并打开抽屉。 */
  onOpenPricing: () => void;
  onGotoGatewayLogs: () => void;
  onViewAll: () => void;
  onGotoLedgerTab: () => void;
}

export function QuotaUsageTab({
  kind,
  agent,
  forecast,
  onForecastChange,
  onOpenPricing,
  onGotoGatewayLogs,
  onViewAll,
  onGotoLedgerTab,
}: QuotaUsageTabProps) {
  /* 网关型 Agent（WorkBuddy / Trae / Qoder：credit 与 gateway 两类 kind）：不会话用量账本，只有网关流水账本 */
  if (kind === "gateway" || kind === "credit") {
    const name = agent?.name ?? "该 Agent";
    return (
      <div data-role="quota-usage-gateway-notice">
        <section className="card">
          <div className="card-head">
            <h3>{name} · 用量</h3>
            <span className="card-sub">网关平台 Agent · 不走本机会话日志</span>
          </div>
          <div className="notice" data-role="quota-gateway-notice-text">
            <Icon name="info" size={14} /> {gatewayUsageNotice(name)} 会话用量账本（USD）只统计 Claude Code / Codex / OpenCode / Gemini 本机 CLI 的会话日志。
          </div>
          <div className="row" style={{ marginTop: 10, gap: 8, flexWrap: "wrap" }}>
            <button type="button" className="btn sm primary" data-role="quota-goto-gateway-logs" onClick={onGotoGatewayLogs}>
              去「网关 › 请求日志」按 Agent 查看
            </button>
            <button type="button" className="btn sm ghost" data-role="quota-usage-view-all" onClick={onViewAll}>
              查看全部 Agent 的会话用量
            </button>
          </div>
          <div className="tiny" style={{ marginTop: 8 }}>
            网关流水的 Token / 积分 / 成功率记在网关流水账本；它的质量口径在全部 Agent 的「用量 › 明细 › 质量」里按账号分列展示。
          </div>
        </section>
      </div>
    );
  }

  /* 独立账本型 */
  if (kind === "independent" && agent) {
    return (
      <div data-role="quota-usage-independent">
        <ExtLedgerHint agent={agent} onViewAll={onViewAll} />
        <div style={{ marginTop: 8 }}>
          <button type="button" className="btn sm" data-role="quota-goto-ledger-tab" onClick={onGotoLedgerTab}>
            去「额度」看独立账本余额
          </button>
        </div>
      </div>
    );
  }

  /* 无 appType 的接入型 */
  if (kind === "session-unmapped") {
    const name = agent?.name ?? "该 Agent";
    return (
      <div data-role="quota-usage-unmapped">
        <section className="card">
          <div className="card-head">
            <h3>{name} · 用量</h3>
            <span className="card-sub">暂无会话用量账本映射</span>
          </div>
          <div className="notice">
            {name} 没有本机会话扫描器：会话用量账本里没有它的数据（不是 0，是未接入）。它的请求可在「网关 › 请求日志」按 Agent 查看。
          </div>
          <div className="row" style={{ marginTop: 10, gap: 8 }}>
            <button type="button" className="btn sm" data-role="quota-goto-gateway-logs" onClick={onGotoGatewayLogs}>
              去网关请求日志
            </button>
            <button type="button" className="btn sm ghost" data-role="quota-usage-view-all" onClick={onViewAll}>
              查看全部 Agent 的会话用量
            </button>
          </div>
        </section>
      </div>
    );
  }

  /* 全部 / 接入型（有 appType） */
  const fixedAppType = kind === "session" ? agent?.appType ?? undefined : undefined;

  return (
    <div data-role="quota-usage-tab" data-kind={kind}>
      <UsageDashboard appType={fixedAppType} onOpenPricing={onOpenPricing} />
      <QuotaPeriodCard forecast={forecast} onForecastChange={onForecastChange} />
    </div>
  );
}