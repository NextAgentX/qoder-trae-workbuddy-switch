// 「额度」tab —— 回答「还剩多少、何时到期、先用谁」。
// 只用当前 Agent 的额度账本：WB 积分（WorkBuddy / 全部）、账号余额（Trae / Qoder）、
// 独立账本（豆包 / Loomy / 小浣熊）；接入 / 用量型 Agent 没有额度账本 → 空态 + 去用量。
// 对应 docs/specs/QUOTA-PAGE-REDESIGN-2026-12.md §3.2。

import { useState } from "react";

import type { CreditStatistics } from "@/lib/types/checkin";
import { Icon, PlatformChip } from "../../ui";
import { formatCreditNumber } from "../../accounts-credit";
import type { V4Account } from "../../useAccountsData";
import { AgentLogo } from "../plugins/AgentLogo";
import type { AgentPlugin } from "../plugins/agent-plugins";
import { displayNameWithScope, duplicatedBaseNames } from "./account-labels";
import { BalanceReconcilePanel } from "./BalanceReconcilePanel";
import { IndependentLedgerDetails } from "./IndependentLedgerDetails";
import { QuotaTabKpis } from "./QuotaTabKpis";
import { ClientAgentEmpty } from "./QuotaPageParts";
import { CreditBars, fmtDate, fmtNum, formatExtBalance, type ExtBalanceItem } from "./QuotaPageParts";
import type { TabKpiItem } from "./quota-tab-kpi";
import type { QuotaLedgerKind } from "./quota-ledger";

/** 额度日历的单元格视图模型（由 useQuotaPageData 派生）。 */
export interface CalendarDayView {
  key: string;
  label: string;
  /** scope 用于同日重名账号（wb-cn / wb-global 同名）补「国内版 / 国际版」短标。 */
  events: { name: string; amount: number; scope?: string }[];
}

export interface QuotaLedgerTabProps {
  kind: QuotaLedgerKind;
  agent: AgentPlugin | null;
  quotaAgent: string;
  kpis: TabKpiItem[];
  kpiLoading?: boolean;
  /** 当前筛选下的账号（全部 / 账号型 Agent 都可用）。 */
  accounts: V4Account[];
  accountsReady: boolean;
  /* 积分账本（仅 kind = credit / all 用） */
  creditStats: CreditStatistics | null;
  dailyPoints: { date: string; usage: number | null }[];
  statsError: string | null;
  creditRefreshing: boolean;
  onRefreshReconcile: () => void;
  /* 今日处方 / 到期日历（账号到期字段，跨平台通用） */
  expiringAccounts: V4Account[];
  normalAccounts: V4Account[];
  coolingAccount: V4Account | undefined;
  calendarDays: CalendarDayView[];
  qPriority: boolean;
  anno: boolean;
  onTogglePriority: (account: V4Account) => void;
  /* 独立账本 */
  extBalances: ExtBalanceItem[];
  onViewUsage: () => void;
  onViewAll: () => void;
  onGotoGatewayLogs: () => void;
}

/** 今日处方：按 expiringAt 升序（最早到期在前），默认只列前 2 条 + 展开全部。 */
function PrescriptionCard({
  whoLabel,
  expiringAccounts,
  normalAccounts,
  coolingAccount,
  qPriority,
  onTogglePriority,
}: {
  whoLabel: string;
  expiringAccounts: V4Account[];
  normalAccounts: V4Account[];
  coolingAccount: V4Account | undefined;
  qPriority: boolean;
  onTogglePriority: (account: V4Account) => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const rest = normalAccounts.length + (coolingAccount ? 1 : 0);
  const total = expiringAccounts.length + rest;
  const visibleExpiring = expanded ? expiringAccounts : expiringAccounts.slice(0, 2);
  const hideCollapsed = !expanded && rest > 0;
  /* wb-cn / wb-global 同名账号并存时只显示基础名会像重复条目 → 重名才补「（国内版 / 国际版）」。 */
  const duplicated = duplicatedBaseNames(
    [...expiringAccounts, ...normalAccounts, ...(coolingAccount ? [coolingAccount] : [])].map((a) => a.name),
  );

  return (
    <section className="card" data-role="quota-prescription">
      <div className="card-head">
        <h3>今日处方</h3>
        <span className="card-sub">按最近到期排序 · 先用快到期的 · 当前筛选：{whoLabel}</span>
      </div>
      {visibleExpiring.map((a, index) => (
        <div className="inbox-item" key={a.ref} data-role="quota-rx-item" data-account={a.name}>
          <div className="inbox-ico warn"><Icon name="clock" size={16} /></div>
          <div className="inbox-main">
            <div className="inbox-title">
              {displayNameWithScope(a.name, a.scope, duplicated)} · 临期积分 {formatCreditNumber(a.expiringCredits ?? 0)} <PlatformChip scope={a.scope} />{" "}
              <span className="chip warn">7 天内到期</span>
            </div>
            <div className="inbox-desc">
              {a.expiringAt ? `${fmtDate(a.expiringAt)} 到期` : "即将到期"}；当前可用 {a.credits}，建议优先把批量任务安排给该账号，避免积分过期浪费。
            </div>
            {index === 0 ? (
              <div style={{ marginTop: 8 }}>
                <button
                  type="button"
                  className={`btn sm ${qPriority ? "" : "primary"}`}
                  data-write=""
                  data-act="q-priority"
                  onClick={() => onTogglePriority(a)}
                >
                  {qPriority ? "✓ 已标记今日优先 · 点击取消" : "设为今日优先（本地标记）"}
                </button>
              </div>
            ) : null}
          </div>
        </div>
      ))}
      {expanded
        ? normalAccounts.map((a) => (
            <div className="inbox-item" key={a.ref}>
              <div className="inbox-ico ok"><Icon name="check" size={16} /></div>
              <div className="inbox-main">
                <div className="inbox-title">
                  {displayNameWithScope(a.name, a.scope, duplicated)} · 可用 {a.credits} <PlatformChip scope={a.scope} />
                </div>
                <div className="inbox-desc">
                  {a.note || a.subtitle || (a.checkedIn === true ? "今日已签到" : "凭证正常")}；当前账号无冷却或失效，可按计划承接任务。
                </div>
              </div>
            </div>
          ))
        : null}
      {expanded && coolingAccount ? (
        <div className="inbox-item">
          <div className="inbox-ico"><Icon name="chart" size={16} /></div>
          <div className="inbox-main">
            <div className="inbox-title">
              {displayNameWithScope(coolingAccount.name, coolingAccount.scope, duplicated)} · 冷却中 <PlatformChip scope={coolingAccount.scope} />
            </div>
            <div className="inbox-desc">冷却结束后自动回到候选；当前建议避开高频任务，避免再次 429。</div>
          </div>
        </div>
      ) : null}
      {total === 0 ? (
        <div className="empty" style={{ padding: 18 }}><p>{whoLabel} 当前没有可用的积分处方。</p></div>
      ) : null}
      {total > 2 ? (
        <div style={{ marginTop: 8 }}>
          <button
            type="button"
            className="btn sm ghost"
            data-role="quota-rx-toggle"
            aria-expanded={expanded}
            onClick={() => setExpanded((v) => !v)}
          >
            {expanded ? "收起" : `展开全部（${total} 条）`}
          </button>
          {hideCollapsed ? <span className="tiny" style={{ marginLeft: 8 }}>另有 {rest} 个正常 / 冷却账号</span> : null}
        </div>
      ) : null}
    </section>
  );
}

function ExpiryCalendarCard({ calendarDays, expiringCount }: { calendarDays: CalendarDayView[]; expiringCount: number }) {
  return (
    <section className="card" style={{ marginTop: 12 }} data-role="quota-expiry-calendar">
      <div className="card-head">
        <h3>额度日历 · 未来 7 天</h3>
        <span className="card-sub">积分包到期 / 提醒（来自实时积分资源包）</span>
      </div>
      <div className="cal-grid">
        {calendarDays.map((day, index) => {
          /* 同一天到期的同名账号（wb-cn / wb-global 各一个）补「（国内版 / 国际版）」，避免看起来像重复渲染。 */
          const dup = duplicatedBaseNames(day.events.map((ev) => ev.name));
          return (
            <div className={`cal-day ${index === 0 ? "today" : ""}`} key={day.key}>
              <div className="d"><b>{day.label}</b></div>
              {day.events.length > 0
                ? day.events.map((ev, i) => (
                    <span className="cal-ev warn" key={i}>
                      {displayNameWithScope(ev.name, ev.scope, dup)} · {formatCreditNumber(ev.amount)} 积分到期
                    </span>
                  ))
                : <span className="cal-ev">无到期事件</span>}
            </div>
          );
        })}
      </div>
      {expiringCount === 0 ? <div className="tiny" style={{ marginTop: 8 }}>当前筛选下没有 7 天内到期的积分包。</div> : null}
    </section>
  );
}

function CreditLedgerCard({
  creditStats,
  dailyPoints,
  statsError,
}: {
  creditStats: CreditStatistics | null;
  dailyPoints: { date: string; usage: number | null }[];
  statsError: string | null;
}) {
  const official = creditStats?.officialUsage;
  const officialOk = official && official.status === "complete";
  return (
    <section className="card" data-role="quota-credit-ledger">
      <div className="card-head">
        <h3>近 14 天积分消耗</h3>
        <span className="card-sub">来自 get_credit_statistics · 缺日 = 未记录</span>
        <span className="grow" />
        <span className="chip outline" data-role="quota-credit-ledger-chip">WB 积分账本</span>
        <span className="chip outline">{creditStats?.region === "all" ? "全部区域" : creditStats?.region ?? "—"}</span>
      </div>
      <CreditBars points={dailyPoints} />
      <div className="chart-legend"><span><i />每日积分消耗（本地观察）</span></div>
      <div className="grid cols-3" style={{ marginTop: 11 }}>
        <div className="sim-tile"><span>近 7 天消耗</span><b>{fmtNum(creditStats?.summary?.usage7Days)}</b><em>本地观察口径 · 积分</em></div>
        <div className="sim-tile"><span>本月消耗</span><b>{fmtNum(creditStats?.summary?.usageThisMonth)}</b><em>本月累计 · 积分</em></div>
        <div className="sim-tile">
          <span>官方用量（本月）</span>
          <b>{officialOk ? fmtNum(official.summary.usageThisMonth) : "—"}</b>
          <em>{officialOk ? `今日 ${fmtNum(official.summary.usageToday)} · 7 天 ${fmtNum(official.summary.usage7Days)}` : official ? `官方接口状态：${official.status}` : "暂无官方数据"}</em>
        </div>
      </div>
      {statsError ? <div className="notice" style={{ marginTop: 10 }}>{statsError}</div> : null}
    </section>
  );
}

/** 独立账本卡：全部 = 三本汇总；选中某个独立账本 = 单账本卡。 */
export function IndependentLedgerCard({
  quotaAgent,
  agent,
  extBalances,
}: {
  quotaAgent: string;
  agent: AgentPlugin | null;
  extBalances: ExtBalanceItem[];
}) {
  if (quotaAgent === "all") {
    return (
      <section className="card" data-role="independent-ledger-card" data-agent="all" style={{ marginTop: 12 }}>
        <div className="card-head">
          <h3>独立账本</h3>
          <span className="card-sub">豆包 / Loomy / 小浣熊 · 各自平台余额，不进入统一 Token 账本</span>
          <span className="grow" />
          <span className="chip warn">只读汇总</span>
        </div>
        <div className="grid cols-3">
          {extBalances.map((b) => (
            <div className="sim-tile" key={b.id}>
              <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                <AgentLogo id={b.id} size="bar" />
                {b.name}可用余额
              </span>
              <b>{formatExtBalance(b.balance, b.unit)}</b>
              <em>{b.count} 个只读账号 · 2API :{b.port}</em>
            </div>
          ))}
        </div>
        <div className="tiny" style={{ marginTop: 8 }}>
          在顶部 Agent 筛选条选中具体平台可查看单本账的余额与 2API 端口。
        </div>
      </section>
    );
  }
  if (!agent) return null;
  const b = extBalances.find((x) => x.id === agent.id);
  return (
    <section className="card" data-role="independent-ledger-card" data-agent={agent.id}>
      <div className="card-head">
        <h3>{agent.name} · 余额与用量</h3>
        <span className="card-sub">
          独立账本 · 2API 端口 <span className="mono">127.0.0.1:{agent.port}</span>
        </span>
        <span className="grow" />
        <span className="chip outline mono">127.0.0.1:{agent.port}</span>
        <span className="chip warn">只读汇总</span>
      </div>
      <div className="agp-balance-row">
        <AgentLogo id={agent.id} size="card" title={agent.name} />
        <div className="agp-balance-main">
          <b>{formatExtBalance(b?.balance ?? null, b?.unit ?? "")}</b>
          <span className="agp-balance-sub">
            {b?.count ?? 0} 个只读账号 · 接口返回的实时余额 · 未知显示 —
          </span>
        </div>
      </div>
      <div className="tiny" style={{ marginTop: 8 }}>{agent.note}</div>
      <IndependentLedgerDetails agentId={agent.id} unit={b?.unit ?? ""} />
    </section>
  );
}

function GatewayAccountCard({ accounts }: { accounts: V4Account[] }) {
  return (
    <section className="card" data-role="quota-gateway-accounts">
      <div className="card-head">
        <h3>账号余额</h3>
        <span className="card-sub">账号池自己的余额 / 积分（各自平台口径，不进 WB 积分账本，也不折算 USD）</span>
        <span className="grow" />
        <span className="chip outline">账号池</span>
      </div>
      {accounts.length === 0 ? (
        <div className="empty" style={{ padding: 18 }}><p>当前筛选下没有账号。</p></div>
      ) : (
        <div className="tbl-wrap">
          <table className="tbl" data-role="quota-gateway-accounts-table">
            <thead>
              <tr>
                <th>账号</th>
                <th>平台</th>
                <th>可用余额</th>
                <th style={{ textAlign: "right" }}>临期积分</th>
                <th>到期日</th>
                <th>状态</th>
              </tr>
            </thead>
            <tbody>
              {accounts.map((a) => (
                <tr key={a.ref}>
                  <td>{a.name.split("@")[0]}</td>
                  <td><PlatformChip scope={a.scope} /></td>
                  <td>{a.credits}</td>
                  <td style={{ textAlign: "right" }}>{a.expiring ? formatCreditNumber(a.expiringCredits ?? 0) : "—"}</td>
                  <td>{a.expiringAt ? fmtDate(a.expiringAt) : "—"}</td>
                  <td>
                    <span className={`chip ${a.needsRelogin ? "bad" : a.cooling ? "warn" : "ok"}`}>
                      {a.needsRelogin ? "需重新登录" : a.cooling ? "冷却中" : a.state || "正常"}
                    </span>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <div className="tiny" style={{ marginTop: 8 }}>
        网关请求的 Token / 积分流水记在网关流水账本 —— 去「网关 › 请求日志」按 Agent 查看。
      </div>
    </section>
  );
}

function ReconcileFold({
  creditStats,
  creditRefreshing,
  onRefreshReconcile,
}: {
  creditStats: CreditStatistics | null;
  creditRefreshing: boolean;
  onRefreshReconcile: () => void;
}) {
  const [open, setOpen] = useState(false);
  return (
    <section className="card" data-role="quota-reconcile-fold" style={{ marginTop: 12 }}>
      <div className="card-head">
        <h3>余额对账</h3>
        <span className="card-sub">上游余额 vs 本地观察 · 偏差 = 容量 −（剩余 + 本月已用）</span>
        <span className="grow" />
        <button
          type="button"
          className="btn sm ghost"
          data-role="quota-reconcile-toggle"
          aria-expanded={open}
          onClick={() => setOpen((v) => !v)}
        >
          {open ? "收起对账明细" : "展开对账明细"}
        </button>
      </div>
      {open ? (
        <div data-role="quota-reconcile-body" style={{ marginTop: 4 }}>
          <BalanceReconcilePanel stats={creditStats} refreshing={creditRefreshing} onRefresh={onRefreshReconcile} />
        </div>
      ) : (
        <div className="tiny">默认折叠：点「展开对账明细」查看逐账号的上游余额与本地观察偏差。</div>
      )}
    </section>
  );
}

export function QuotaLedgerTab(props: QuotaLedgerTabProps) {
  const {
    kind,
    agent,
    quotaAgent,
    kpis,
    kpiLoading,
    accounts,
    accountsReady,
    creditStats,
    dailyPoints,
    statsError,
    creditRefreshing,
    onRefreshReconcile,
    expiringAccounts,
    normalAccounts,
    coolingAccount,
    calendarDays,
    qPriority,
    anno,
    onTogglePriority,
    extBalances,
    onViewUsage,
    onViewAll,
    onGotoGatewayLogs,
  } = props;

  /* 接入 / 用量型 Agent：没有额度账本 → 空态 + 去看用量 */
  if (kind === "session" || kind === "session-unmapped") {
    if (!agent) return null;
    return (
      <div data-role="quota-ledger-empty">
        <ClientAgentEmpty agent={agent} onViewUsage={onViewUsage} onViewAll={onViewAll} />
        {kind === "session-unmapped" ? (
          <div className="notice" style={{ marginTop: 10 }}>
            {agent.name} 暂未接入用量账本映射：它没有本机会话扫描器，请求可在「网关 › 请求日志」里查。
            <button type="button" className="btn sm" style={{ marginLeft: 8 }} onClick={onGotoGatewayLogs}>
              去网关请求日志
            </button>
          </div>
        ) : null}
      </div>
    );
  }

  // 账号来源不完整时仍可展示独立读取的 WB 统计，不能据此推断临期、余额或空账号池。
  const showCreditLedger = kind === "credit" || kind === "all";
  if (!accountsReady) {
    if (!showCreditLedger) return null;
    const creditOnly = kpis.filter(({ key }) => key === "credit-remaining" || key === "credit-month");
    return (
      <div data-role="quota-ledger-tab" data-kind={kind}>
        <QuotaTabKpis items={creditOnly} loading={kpiLoading} scope="quota" />
        <CreditLedgerCard creditStats={creditStats} dailyPoints={dailyPoints} statsError={statsError} />
        <ReconcileFold creditStats={creditStats} creditRefreshing={creditRefreshing} onRefreshReconcile={onRefreshReconcile} />
      </div>
    );
  }

  /* 独立账本型（豆包 / Loomy / 小浣熊）：只有一本独立账 */
  if (kind === "independent") {
    return (
      <div data-role="quota-ledger-independent">
        {kpis.length > 0 ? <QuotaTabKpis items={kpis} loading={kpiLoading} scope="quota" /> : null}
        <IndependentLedgerCard quotaAgent={quotaAgent} agent={agent} extBalances={extBalances} />
        <div className="notice" style={{ marginTop: 10 }}>
          {agent?.name ?? "该 Agent"} 的余额来自它自己的平台接口（独立账本）：不计入 WB 积分账本、统一 Token 账本或会话用量账本。
        </div>
      </div>
    );
  }

  const whoLabel = agent ? agent.name : "全部 Agent";

  return (
    <div data-role="quota-ledger-tab" data-kind={kind}>
      <QuotaTabKpis items={kpis} loading={kpiLoading} scope="quota" />

      {showCreditLedger ? (
        <div className="grid split-2">
          <CreditLedgerCard creditStats={creditStats} dailyPoints={dailyPoints} statsError={statsError} />
          <PrescriptionCard
            whoLabel={whoLabel}
            expiringAccounts={expiringAccounts}
            normalAccounts={normalAccounts}
            coolingAccount={coolingAccount}
            qPriority={qPriority}
            onTogglePriority={onTogglePriority}
          />
        </div>
      ) : (
        <>
          <GatewayAccountCard accounts={accounts} />
          <div style={{ marginTop: 12 }}>
            <PrescriptionCard
              whoLabel={whoLabel}
              expiringAccounts={expiringAccounts}
              normalAccounts={normalAccounts}
              coolingAccount={coolingAccount}
              qPriority={qPriority}
              onTogglePriority={onTogglePriority}
            />
          </div>
        </>
      )}

      <ExpiryCalendarCard calendarDays={calendarDays} expiringCount={expiringAccounts.length} />

      {kind === "all" ? <IndependentLedgerCard quotaAgent={quotaAgent} agent={null} extBalances={extBalances} /> : null}

      {showCreditLedger ? (
        <ReconcileFold
          creditStats={creditStats}
          creditRefreshing={creditRefreshing}
          onRefreshReconcile={onRefreshReconcile}
        />
      ) : null}

      {anno ? <span className="anno">额度 tab · 账本：{showCreditLedger ? "WB 积分" : "账号池"}</span> : null}
    </div>
  );
}
