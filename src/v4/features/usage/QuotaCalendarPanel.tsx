// 额度页「额度日历与预测」tab 主体 —— 从 src/v4/pages/QuotaPage.tsx 纯搬移。
// 含：近 14 天积分消耗柱图、今日处方（含 data-write/data-act="q-priority" 按钮）、
// 未来 7 天额度日历。状态 / 取数 / 派生仍在 QuotaPage，本组件只渲染并通过回调上抛动作。

import { Icon, PlatformChip } from "../../ui";
import { formatCreditNumber } from "../../accounts-credit";
import { quotaExtCalendarCopy } from "./quota-kpi";
import { CreditBars, fmtDate, fmtNum } from "./QuotaPageParts";
import type { V4Account } from "../../useAccountsData";
import type { AgentPlugin } from "../plugins/agent-plugins";
import type * as api from "@/lib/api";

export interface CalendarDayView {
  key: string;
  label: string;
  events: { name: string; amount: number }[];
}

export interface QuotaCalendarPanelProps {
  agent: AgentPlugin | null;
  isExt: boolean;
  expiringAccounts: V4Account[];
  normal: V4Account[];
  cooling: V4Account | undefined;
  loading: boolean;
  creditStats: Awaited<ReturnType<typeof api.getCreditStatistics>> | null;
  dailyPoints: { date: string; usage: number | null }[];
  statsError: string | null;
  calendarDays: CalendarDayView[];
  whoLabel: string;
  qPriority: boolean;
  anno: boolean;
  onTogglePriority: (account: V4Account) => void;
}

export function QuotaCalendarPanel({
  agent,
  isExt,
  expiringAccounts,
  normal,
  cooling,
  loading,
  creditStats,
  dailyPoints,
  statsError,
  calendarDays,
  whoLabel,
  qPriority,
  anno,
  onTogglePriority,
}: QuotaCalendarPanelProps) {
  const official = creditStats?.officialUsage;
  const officialOk = official && official.status === "complete";

  return (
    <>
      <div className="grid split-2">
        {isExt && agent ? (
          <section className="card" data-role="v10-ext-calendar-note">
            <div className="card-head">
              <h3>{agent.name} · 独立账本</h3>
              <span className="card-sub">不进入统一积分日历</span>
              <span className="grow" />
              <span className="chip outline">只读汇总</span>
            </div>
            <div className="notice">{quotaExtCalendarCopy(agent)}</div>
          </section>
        ) : (
          <section className="card">
            <div className="card-head">
              <h3>近 14 天积分消耗 · WorkBuddy 账本</h3>
              <span className="card-sub">来自 get_credit_statistics · 缺日 = 未记录</span>
              <span className="grow" />
              <span className="chip outline">{creditStats?.region === "all" ? "全部区域" : creditStats?.region ?? "—"}</span>
            </div>
            <CreditBars points={dailyPoints} />
            <div className="chart-legend"><span><i />每日积分消耗（本地观察）</span></div>
            <div className="grid cols-3" style={{ marginTop: 11 }}>
              <div className="sim-tile"><span>近 7 天消耗</span><b>{fmtNum(creditStats?.summary?.usage7Days)}</b><em>本地观察口径</em></div>
              <div className="sim-tile"><span>本月消耗</span><b>{fmtNum(creditStats?.summary?.usageThisMonth)}</b><em>本月累计</em></div>
              <div className="sim-tile"><span>官方用量（本月）</span><b>{officialOk ? fmtNum(official.summary.usageThisMonth) : "—"}</b><em>{officialOk ? `今日 ${fmtNum(official.summary.usageToday)} · 7 天 ${fmtNum(official.summary.usage7Days)}` : official ? `官方接口状态：${official.status}` : "暂无官方数据"}</em></div>
            </div>
            {statsError ? <div className="notice" style={{ marginTop: 10 }}>{statsError}</div> : null}
          </section>
        )}
        <section className="card">
          <div className="card-head"><h3>今日处方</h3><span className="card-sub">该用谁 · 为什么 · 当前筛选：{whoLabel}</span></div>
          {expiringAccounts.map((a, index) => (
            <div className="inbox-item" key={a.ref}>
              <div className="inbox-ico warn"><Icon name="clock" size={16} /></div>
              <div className="inbox-main">
                <div className="inbox-title">{a.name.split("@")[0]} · 临期积分 {formatCreditNumber(a.expiringCredits ?? 0)} <PlatformChip scope={a.scope} /> <span className="chip warn">7 天内到期</span></div>
                <div className="inbox-desc">{a.expiringAt ? `${fmtDate(a.expiringAt)} 到期` : "即将到期"}；当前可用 {a.credits}，建议优先把批量任务安排给该账号，避免积分过期浪费。</div>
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
          {normal.map((a) => (
            <div className="inbox-item" key={a.ref}>
              <div className="inbox-ico ok"><Icon name="check" size={16} /></div>
              <div className="inbox-main">
                <div className="inbox-title">{a.name.split("@")[0]} · 可用 {a.credits} <PlatformChip scope={a.scope} /></div>
                <div className="inbox-desc">{a.note || a.subtitle || (a.checkedIn === true ? "今日已签到" : "凭证正常")}；当前账号无冷却或失效，可按计划承接任务。</div>
              </div>
            </div>
          ))}
          {cooling ? (
            <div className="inbox-item">
              <div className="inbox-ico"><Icon name="chart" size={16} /></div>
              <div className="inbox-main">
                <div className="inbox-title">{cooling.name.split("@")[0]} · 冷却中 <PlatformChip scope={cooling.scope} /></div>
                <div className="inbox-desc">冷却结束后自动回到候选；当前建议避开高频任务，避免再次 429。</div>
              </div>
            </div>
          ) : null}
          {expiringAccounts.length === 0 && normal.length === 0 && !cooling && !loading ? (
            <div className="empty" style={{ padding: 18 }}><p>{whoLabel} 当前没有可用的积分处方。</p></div>
          ) : null}
        </section>
      </div>
      <section className="card" style={{ marginTop: 12 }}>
        <div className="card-head"><h3>额度日历 · 未来 7 天</h3><span className="card-sub">积分包到期 / 提醒（来自实时积分资源包）</span><span className="grow" />{anno ? <span className="anno">X1 · WP-C6</span> : null}</div>
        <div className="cal-grid">
          {calendarDays.map((day, index) => (
            <div className={`cal-day ${index === 0 ? "today" : ""}`} key={day.key}>
              <div className="d"><b>{day.label}</b></div>
              {day.events.length > 0
                ? day.events.map((ev, i) => <span className="cal-ev warn" key={i}>{ev.name} · {formatCreditNumber(ev.amount)} 积分到期</span>)
                : <span className="cal-ev">无到期事件</span>}
            </div>
          ))}
        </div>
        {expiringAccounts.length === 0 ? <div className="tiny" style={{ marginTop: 8 }}>当前筛选下没有 7 天内到期的积分包。</div> : null}
      </section>
    </>
  );
}
