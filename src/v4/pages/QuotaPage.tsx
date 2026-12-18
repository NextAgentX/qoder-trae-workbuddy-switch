import { useShallow } from "zustand/react/shallow";
import { useMemo, useState } from "react";

import { Icon, PageHead, PlatformFilterBar, SegTabs, PlatformChip } from "../ui";
import { PLATFORM_FILTERS, PLATFORM_SCOPES, platformKeyOfScope, useV4Store, type V4PlatformKey } from "../store";
import { useV4Accounts, type V4Account } from "../useAccountsData";

const isSoon = (a: V4Account) => a.state.includes("临期") || a.tone === "warn";

function QuotaChart() {
  return (
    <svg className="chart-svg" viewBox="0 0 620 190" role="img" aria-label="本月消耗与耗尽预测曲线">
      <g stroke="currentColor" strokeOpacity=".09" strokeWidth="1">
        <line x1="42" y1="22" x2="600" y2="22" /><line x1="42" y1="64" x2="600" y2="64" /><line x1="42" y1="106" x2="600" y2="106" /><line x1="42" y1="148" x2="600" y2="148" />
      </g>
      <g fill="currentColor" fillOpacity=".52" fontSize="10">
        <text x="6" y="26">$90</text><text x="6" y="68">$68</text><text x="6" y="110">$45</text><text x="6" y="152">$23</text>
        <text x="42" y="180">12-01</text><text x="170" y="180">12-08</text><text x="300" y="180">12-15</text><text x="428" y="180">12-22 重置</text><text x="560" y="180">12-31</text>
      </g>
      <line x1="42" y1="22" x2="600" y2="22" stroke="var(--warning)" strokeWidth="1.3" strokeDasharray="5 5" opacity=".85" />
      <text x="532" y="16" fill="var(--warning)" fontSize="9.5">预算 $90</text>
      <line x1="42" y1="18" x2="42" y2="156" stroke="currentColor" strokeOpacity=".12" />
      <line x1="600" y1="18" x2="600" y2="156" stroke="currentColor" strokeOpacity=".12" />
      <polyline points="42,150 78,143 114,136 150,121 186,114 222,98 258,91 294,78 330,60" fill="none" stroke="var(--primary)" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" />
      <polyline points="330,60 366,48 402,34 438,28 474,25 510,23 546,23 582,22" fill="none" stroke="var(--info)" strokeWidth="2" strokeDasharray="5 4" strokeLinecap="round" />
      <circle cx="330" cy="60" r="4" fill="var(--primary)" />
      <circle cx="510" cy="23" r="4" fill="var(--info)" />
      <text x="352" y="56" fill="var(--info)" fontSize="10">预测耗尽 → 12-29（安全）</text>
      <text x="240" y="150" fill="var(--primary)" fontSize="10">已用 $48.6</text>
    </svg>
  );
}

export function QuotaPage() {
  const store = useV4Store(useShallow((s) => ({
    quotaPlatform: s.quotaPlatform, quotaTab: s.quotaTab, set: s.set, qPriority: s.qPriority,
    addAudit: s.addAudit, readonly: s.readonly, anno: s.anno,
  })));
  const { accounts, loading } = useV4Accounts();
  const [isolated, setIsolated] = useState<Set<string>>(new Set());

  const platformFilter: V4PlatformKey = PLATFORM_FILTERS[store.quotaPlatform] ? store.quotaPlatform : "all";
  const quotaAccounts = useMemo(
    () => accounts.filter((a) => PLATFORM_SCOPES[platformFilter].includes(a.scope)),
    [accounts, platformFilter],
  );
  const counts: Partial<Record<V4PlatformKey, number>> = { all: accounts.length };
  for (const key of Object.keys(PLATFORM_FILTERS) as V4PlatformKey[]) {
    if (key !== "all") counts[key] = accounts.filter((a) => PLATFORM_SCOPES[key].includes(a.scope)).length;
  }
  const expiringInView = quotaAccounts.find(isSoon);
  const externalAccounts = accounts.filter((a) => platformKeyOfScope(a.scope) === "external");
  const externalCount = externalAccounts.length;
  const externalCurrent = externalAccounts.filter((a) => a.current).length;
  const doubaoAccounts = externalAccounts.filter((a) => a.scope === "doubao-cn");
  const doubaoNumbers = doubaoAccounts
    .map((a) => (a.raw as { remaining?: unknown } | undefined)?.remaining)
    .filter((v): v is number => typeof v === "number" && Number.isFinite(v));
  const doubaoBalance = doubaoNumbers.length ? doubaoNumbers.reduce((sum, v) => sum + v, 0) : null;
  const doubaoUnit = doubaoAccounts
    .map((a) => (a.raw as { unit?: unknown } | undefined)?.unit)
    .find((u): u is string => typeof u === "string" && u.length > 0) ?? "";
  const doubaoBalanceText = doubaoBalance == null
    ? "—"
    : doubaoUnit === "CNY" || doubaoUnit === "元" || doubaoUnit.includes("¥")
      ? `¥${doubaoBalance.toFixed(2)}`
      : `${new Intl.NumberFormat("zh-CN", { maximumFractionDigits: 2 }).format(doubaoBalance)} ${doubaoUnit && doubaoUnit !== "credits" ? doubaoUnit : "积分"}`;

  const externalCard = (platformFilter === "all" || platformFilter === "external") ? (
    <section className="card" data-role="external-balance" style={{ marginBottom: 12 }}>
      <div className="card-head"><h3>外部平台余额</h3><span className="card-sub">豆包 · 外部平台独立计费，不参与网关 Key 与平台插件分区</span><span className="grow" /><span className="chip warn">只读汇总</span></div>
      <div className="grid cols-3">
        <div className="sim-tile"><span>豆包可用余额</span><b>{doubaoBalanceText}</b><em>平台返回的实时余额 · 未知显示 —</em></div>
        <div className="sim-tile"><span>账号数</span><b>{externalCount}</b><em>{externalCurrent} 个当前账号</em></div>
        <div className="sim-tile"><span>同步方式</span><b>手动/只读</b><em>外部平台不注册隐私与配置插件</em></div>
      </div>
      <div className="tiny" style={{ marginTop: 8 }}>豆包只在账号与额度等适用页面聚合展示；不会产生整页占位，也不出现在「配置与接入 / 自动化 / 隐私与安全」的平台 tab 中。</div>
    </section>
  ) : null;

  let body: React.ReactNode = null;
  if (store.quotaTab === "calendar") {
    const soonAccounts = quotaAccounts.filter(isSoon);
    const normal = quotaAccounts.filter((a) => !isSoon(a) && !a.cooling && !a.needsRelogin).slice(0, 2);
    const cooling = quotaAccounts.find((a) => a.cooling);
    body = (
      <>
        <div className="grid split-2">
          <section className="card">
            <div className="card-head"><h3>耗尽预测 · 本月</h3><span className="card-sub">近 14 天 burn rate · 本地统计</span><span className="grow" /><span className="chip ok">预计结余 $15.90</span></div>
            <QuotaChart />
            <div className="chart-legend"><span><i />实际消耗</span><span><i className="dash" />预测（当前速度）</span><span><i className="budget" />预算上限</span></div>
            <div className="grid cols-3" style={{ marginTop: 11 }}>
              <div className="sim-tile"><span>日均消耗</span><b>$3.95</b><em>近 7 天</em></div>
              <div className="sim-tile"><span>预计月末</span><b>$74.10</b><em>预算 $90</em></div>
              <div className="sim-tile good"><span>重置日（12-22）结局</span><b>安全</b><em>按当前速度不会耗尽</em></div>
            </div>
          </section>
          <section className="card">
            <div className="card-head"><h3>今日处方</h3><span className="card-sub">该用谁 · 为什么 · 当前筛选：{PLATFORM_FILTERS[platformFilter].label}</span></div>
            {soonAccounts.map((a, index) => (
              <div className="inbox-item" key={a.ref}>
                <div className="inbox-ico warn"><Icon name="clock" size={16} /></div>
                <div className="inbox-main">
                  <div className="inbox-title">{a.name.split("@")[0]} · 临期积分 {a.credits} <PlatformChip scope={a.scope} /> <span className="chip warn">即将过期</span></div>
                  <div className="inbox-desc">{a.note || a.subtitle || "积分临期"}；建议现在优先用完，避免积分到期浪费。</div>
                  {index === 0 ? (
                    <div style={{ marginTop: 8 }}>
                      <button
                        type="button"
                        className={`btn sm ${store.qPriority ? "" : "primary"}`}
                        data-write=""
                        data-act="q-priority"
                        onClick={() => {
                          if (store.readonly) return;
                          const next = !store.qPriority;
                          store.set({ qPriority: next });
                          store.addAudit("额度", next ? `今日优先排给临期账号 ${a.name}` : "取消今日优先", "成功");
                        }}
                      >
                        {store.qPriority ? "✓ 已加入今日优先 · 点击取消" : "设为今日优先"}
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
                  <div className="inbox-desc">{a.note || a.subtitle || "当前账户健康"}；当前账户健康，可按计划承接任务。</div>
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
            {soonAccounts.length === 0 && normal.length === 0 && !cooling && !loading ? (
              <div className="empty" style={{ padding: 18 }}><p>该平台当前没有可用的积分处方。</p></div>
            ) : null}
          </section>
        </div>
        <section className="card" style={{ marginTop: 12 }}>
          <div className="card-head"><h3>额度日历 · 未来 7 天</h3><span className="card-sub">积分包到期 / 窗口重置 / 预测低点</span><span className="grow" />{store.anno ? <span className="anno">X1 · WP-C6</span> : null}</div>
          <div className="cal-grid">
            {[
              ["今天 12-17", <><span className="cal-ev warn">800 积分到期 · 06:00</span><span className="cal-ev">team-shared 重置 23:00</span></>, "today"],
              ["12-18", <span className="cal-ev ok">jackey 月重置余 5 天</span>, ""],
              ["12-19", <span className="cal-ev">Trae 续费日</span>, ""],
              ["12-20", <span className="cal-ev ok">预测低点</span>, ""],
              ["12-21", null, ""],
              ["12-22", <span className="cal-ev warn">月额度重置</span>, ""],
              ["12-23", null, ""],
            ].map(([label, ev, cls]) => (
              <div className={`cal-day ${cls}`} key={String(label)}><div className="d"><b>{label}</b></div>{ev}</div>
            ))}
          </div>
        </section>
      </>
    );
  } else if (store.quotaTab === "overview") {
    body = (
      <div className="grid cols-2">
        <section className="card">
          <div className="card-head"><h3>按账号用量 · 本月</h3><span className="card-sub">沿用现有用量账本 · {PLATFORM_FILTERS[platformFilter].label}</span></div>
          <table className="tbl">
            <thead><tr><th>平台 / 账号</th><th>积分剩余</th><th>记录周期</th><th>下次重置</th><th>备注</th></tr></thead>
            <tbody>
              {quotaAccounts.map((a) => (
                <tr data-scope={a.scope} key={a.ref}>
                  <td><PlatformChip scope={a.scope} /> {a.name}</td>
                  <td>{a.credits}</td>
                  <td>{isSoon(a) ? "积分包" : a.cooling ? "5h 窗口" : "月额度"}</td>
                  <td>{isSoon(a) ? "今天 06:00 过期" : a.cooling ? "今天 23:00" : a.needsRelogin ? "—" : "12-22"}</td>
                  <td><span className={`chip ${a.tone}`}>{a.state}</span></td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
        <section className="card">
          <div className="card-head"><h3>缓存与 token 三桶</h3><span className="card-sub">沿用现有口径</span></div>
          <div className="kv"><span className="k">prompt tokens（今日）</span><span className="v">1.84 M</span></div>
          <div className="kv"><span className="k">cached tokens</span><span className="v">1.12 M · 61%</span></div>
          <div className="kv"><span className="k">completion tokens</span><span className="v">0.21 M</span></div>
          <div className="kv"><span className="k">等效成本（USD 账本）</span><span className="v">$3.82 今日 · $48.60 本月</span></div>
          <div className="notice" style={{ marginTop: 10 }}>「用量」更名为「额度」，把趋势 / 模型 / 缓存放进「用量总览」；第一屏让位给预测与处方（X1）。</div>
        </section>
      </div>
    );
  } else if (store.quotaTab === "quality") {
    const rows: [string, string, string, string, string, string, string, string][] = [
      ["wb-cn/deepseek-chat", "jackey", "412", "98.4%", "$0.021", "—", "无需", "0"],
      ["wb-cn/deepseek-reasoner", "jackey", "188", "81.2%", "$0.058", "空回复 14% · 截断 5%", "isolate:reasoner", "2"],
      ["coding（路由组）", "qa-bot", "96", "95.8%", "$0.018", "限流 4%", "观察", "1"],
      ["trae-global/kimi-k2", "team-shared", "77", "88.3%", "$0.014", "冷却跳过 11%", "—", "3"],
    ];
    body = (
      <section className="card">
        <div className="card-head"><h3>结果感知质量账本</h3><span className="card-sub">按 模型 × 账号：每完成任务成本 · 失败归因 · 自动隔离</span><span className="grow" />{store.anno ? <span className="anno">X4 · WP-G</span> : null}</div>
        <div className="tbl-wrap">
          <table className="tbl">
            <thead><tr><th>模型 / 路由</th><th>账号</th><th className="r">成功任务</th><th className="r">成功率</th><th className="r">每完成任务成本</th><th>Top 失败原因</th><th>自动隔离</th><th /></tr></thead>
            <tbody>
              {rows.map((r) => {
                const isIso = r[6].startsWith("isolate:");
                const isoKey = isIso ? r[6].split(":")[1] : "";
                return (
                  <tr key={r[0]}>
                    <td className="mono">{r[0]}</td><td>{r[1]}</td><td className="r">{r[2]}</td><td className="r">{r[3]}</td><td className="r">{r[4]}</td><td>{r[5]}</td>
                    <td>
                      {isIso ? (
                        <button
                          type="button"
                          className={`switch ${isolated.has(isoKey) ? "on" : ""}`}
                          role="switch"
                          aria-checked={isolated.has(isoKey)}
                          data-write=""
                          data-act={`row-isolate|${isoKey}`}
                          onClick={() => setIsolated((prev) => { const next = new Set(prev); if (next.has(isoKey)) next.delete(isoKey); else next.add(isoKey); return next; })}
                        />
                      ) : <span className={`chip ${r[6] === "无需" || r[6] === "观察" ? "ok" : ""}`}>{r[6]}</span>}
                    </td>
                    <td><button type="button" className="btn sm ghost" data-act={`open-trace|${r[7]}`} onClick={() => store.set({ drawer: { type: "trace", payload: r[7] } })}>解释</button></td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
        <div className="notice" style={{ marginTop: 10 }}>自动隔离默认关（DP-13）；打开后需满足「10 次样本 ≥ 40% 硬失败 或 连续 3 次 empty_reply」才触发，并走通知中心。</div>
      </section>
    );
  } else {
    body = (
      <>
        <div className="grid cols-3">
          {[
            ["WorkBuddy 国内版 · 月付", "¥39 / 月", "下次续费 12-28", "本月利用率 72%", "建议保留", "ok"],
            ["Trae 国内版 · 月付", "¥30 / 月", "下次续费 12-19", "本月利用率 41%", "建议降档", "warn"],
            ["团队共享包 · 年付", "归团队", "到期 2027-03-01", "利用率未统计", "仅展示", ""],
          ].map((c) => (
            <section className="card" key={c[0]}>
              <div className="card-head"><h3>{c[0]}</h3></div>
              <div className="kpi" style={{ border: 0, padding: 0, boxShadow: "none", background: "transparent" }}><span>{c[2]}</span><b>{c[1]}</b><small>{c[3]}</small></div>
              <div style={{ marginTop: 10 }}><span className={`chip ${c[5]}`} style={{ display: "inline-flex" }}>{c[4]}</span></div>
            </section>
          ))}
        </div>
        <div className="notice" style={{ marginTop: 12 }}>订阅台账仅本地估算，不接支付 / 自动续费 / 账单抓取（DP-14）；ROI 使用额度 Copilot 与质量账本的本地数据。</div>
      </>
    );
  }

  return (
    <div data-role="quota-page">
      <PageHead
        eyebrow="工作台 · 全部平台聚合 · 原「用量」升级"
        anno={store.anno ? "X1 · X4 · X6" : undefined}
        title="额度"
        subtitle="默认聚合所有平台的余额与用量；页内按平台 / 区域筛选，豆包等外部平台只在适用位置显示余额卡。回答「接下来该用谁、为什么、值不值」。"
        actions={<span className="chip outline">仅本地统计 · 不调用任何大模型</span>}
      />
      <PlatformFilterBar dest="quota" active={platformFilter} onSelect={(k) => store.set({ quotaPlatform: k })} counts={counts} />
      {externalCard}
      <div className="kpi-strip">
        <div className="kpi"><span>今日已用</span><b>$3.82</b><small>全部平台合计 · 较昨日 +6%</small></div>
        <div className="kpi"><span>本月预估</span><b>$74.10</b><small>预算 $90 · 结余 $15.90</small></div>
        <div className="kpi"><span>临期积分</span><b>{expiringInView ? expiringInView.credits : "0"}</b><small>{expiringInView ? `${expiringInView.name.split("@")[0]} · ${PLATFORM_FILTERS[platformKeyOfScope(expiringInView.scope)].label} · ${expiringInView.note || "积分临期"}` : `${PLATFORM_FILTERS[platformFilter].label} 无临期积分`}</small></div>
        <div className="kpi"><span>缓存命中率</span><b>61%</b><small>三桶口径 · 近 7 天</small></div>
      </div>
      <SegTabs
        actPrefix="quota-tab"
        active={store.quotaTab}
        onSelect={(id) => store.set({ quotaTab: id })}
        tabs={[
          { id: "calendar", label: "额度日历与预测" },
          { id: "overview", label: "用量总览" },
          { id: "quality", label: "质量账本" },
          { id: "subs", label: "订阅台账" },
        ]}
      />
      {body}
    </div>
  );
}
