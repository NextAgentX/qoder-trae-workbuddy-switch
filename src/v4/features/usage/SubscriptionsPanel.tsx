// A5 订阅台账 tab：复用 useV4Policies 的 subscriptions 段做本地 CRUD。
// 列表展示 name/provider/plan/monthlyCost/currency/quotaUsd/startDate/renewDay/note/enabled；
// 三.4 起若 policies.finance（baseCurrency + fxRates）存在，月合计与 ROI 按基准币折算，
// 缺汇率币种显式提示且不计入；未配置 finance 时回退各条目原值相加并如实标注。
// 简单 ROI 仅在当月用量成本可得时显示，不可得显示 "—"，不造假。
// 写回走 useV4Policies.save（段级合并 + 串行队列，不改 hook 本身）。
import { useCallback, useEffect, useMemo, useState } from "react";

import { Icon } from "../../ui";
import { refreshFxRates, type V4Policies } from "@/lib/api/policies";
import { getUsageStatsOverview } from "@/lib/api/usage-stats";
import { useV4Policies } from "../policies/useV4Policies";
import { useUsageLogRecorded } from "./useUsageRealtime";
import {
  SUBSCRIPTION_BILLING_CYCLES,
  SUBSCRIPTION_CURRENCIES,
  draftFromSubscription,
  emptySubscriptionDraft,
  formatFxSourceLine,
  formatSubscriptionCost,
  formatSubscriptionCycle,
  formatUsageRatio,
  readFinance,
  removeSubscriptionItem,
  subscriptionUsageRatio,
  subscriptionUsageRatioInBase,
  summarizeMonthlyCost,
  sumMonthlyCost,
  upsertSubscriptionItem,
  validateSubscriptionDraft,
  draftToSubscription,
  type FinanceFx,
  type SubscriptionDraft,
} from "./subscriptions";
import { ModelPriceOverridesCard } from "./ModelPriceOverridesCard";

const inputStyle: React.CSSProperties = {
  width: "100%",
  height: 32,
  padding: "0 10px",
  borderRadius: 8,
  border: "1px solid var(--border)",
  background: "var(--card-2)",
  color: "var(--foreground)",
  fontSize: 12.2,
  boxSizing: "border-box",
};

export function SubscriptionsPanel() {
  const { policies, loading, error, saving, reload, save } = useV4Policies();
  const items = policies?.subscriptions?.items ?? [];

  const [editing, setEditing] = useState<SubscriptionDraft | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [usageMonthCost, setUsageMonthCost] = useState<number | null>(null);
  // 三.4：finance 段（baseCurrency + fxRates）由 B1 core 落地；前端安全读取，缺失时回退原值口径。
  const finance = useMemo(() => readFinance(policies), [policies]);
  // 第六轮：fxSource / fetchedAt || fxFetchedAt 来源文案；无刷新时间为 null（不渲染 chip）。
  const fxSourceLine = useMemo(() => (finance ? formatFxSourceLine(finance) : null), [finance]);
  const [showFinance, setShowFinance] = useState(false);
  const [financeDraft, setFinanceDraft] = useState<FinanceFx | null>(null);
  // 第五轮：在线汇率刷新（refresh_fx_rates）状态；失败不清空 / 不覆盖现有手工输入。
  const [fxRefreshing, setFxRefreshing] = useState(false);
  const [fxError, setFxError] = useState<string | null>(null);
  const [fxDemoFixture, setFxDemoFixture] = useState(false);

  // 当月用量成本（USD）：仅用于简单 ROI；失败 / 无数据保持 null → 显示 "—"。
  const loadMonthCost = useCallback(() => {
    const now = new Date();
    const monthStart = new Date(now.getFullYear(), now.getMonth(), 1).getTime();
    getUsageStatsOverview({ startDate: monthStart, endDate: now.getTime() })
      .then((overview) => {
        const n = Number(overview.summary?.totalCost);
        setUsageMonthCost(Number.isFinite(n) ? n : null);
      })
      .catch(() => setUsageMonthCost(null));
  }, []);

  useEffect(() => {
    loadMonthCost();
  }, [loadMonthCost]);

  // 网关 / 会话请求落盘后自动刷新 ROI 所用当月成本（事件边沿触发，30s 轮询兜底）。
  useUsageLogRecorded(loadMonthCost);

  const monthlySum = useMemo(() => sumMonthlyCost(items), [items]);
  const monthlySummary = useMemo(() => summarizeMonthlyCost(items, finance), [items, finance]);
  const usageRatio = useMemo(() => {
    if (finance) {
      return subscriptionUsageRatioInBase(usageMonthCost, monthlySummary.totalBase, finance);
    }
    return subscriptionUsageRatio(usageMonthCost, monthlySum);
  }, [usageMonthCost, monthlySum, finance, monthlySummary.totalBase]);

  const openFinanceEditor = () => {
    setFinanceDraft(finance ?? { baseCurrency: "CNY", fxRates: {} });
    setShowFinance(true);
  };

  const updateFinanceBase = (baseCurrency: string) => {
    setFinanceDraft((prev) => (prev ? { ...prev, baseCurrency } : prev));
  };

  const updateFinanceRate = (currency: string, text: string) => {
    setFinanceDraft((prev) => {
      if (!prev) return prev;
      const fxRates = { ...prev.fxRates };
      const rate = Number(text);
      if (text.trim() === "" || !Number.isFinite(rate) || rate <= 0) {
        delete fxRates[currency];
      } else {
        fxRates[currency] = rate;
      }
      return { ...prev, fxRates };
    });
  };

  const saveFinance = async () => {
    if (!policies || !financeDraft || saving) return;
    const next = { ...policies, finance: financeDraft } as V4Policies;
    const ok = await save(next, "汇率表已保存");
    if (ok) setShowFinance(false);
  };

  // 第五轮：在线刷新汇率；成功后 reload 重读 policies（新汇率 + fetchedAt），失败内联报错且不覆盖手工草稿。
  const refreshOnlineFx = async () => {
    if (fxRefreshing || saving) return;
    setFxRefreshing(true);
    setFxError(null);
    try {
      const res = await refreshFxRates();
      setFxDemoFixture(Boolean(res.demoFixture));
      await reload();
    } catch (error) {
      setFxError(error instanceof Error ? error.message : "在线刷新失败，请稍后重试");
    } finally {
      setFxRefreshing(false);
    }
  };

  const openAdd = () => {
    setEditing(emptySubscriptionDraft());
    setFormError(null);
    setConfirmDeleteId(null);
  };

  const openEdit = (id: string) => {
    const target = items.find((item) => item.id === id);
    if (!target) return;
    setEditing(draftFromSubscription(target));
    setFormError(null);
    setConfirmDeleteId(null);
  };

  const updateDraft = <K extends keyof SubscriptionDraft>(key: K, value: SubscriptionDraft[K]) => {
    setEditing((prev) => (prev ? { ...prev, [key]: value } : prev));
    setFormError(null);
  };

  const onSubmit = async () => {
    if (!policies || !editing || saving) return;
    const validation = validateSubscriptionDraft(editing);
    if (validation) {
      setFormError(validation);
      return;
    }
    const item = draftToSubscription(editing);
    const nextItems = upsertSubscriptionItem(items, item);
    const ok = await save(
      { ...policies, subscriptions: { items: nextItems } },
      "订阅台账已保存",
    );
    if (ok) {
      setEditing(null);
      setFormError(null);
    }
  };

  const onDelete = async (id: string) => {
    if (!policies || saving) return;
    const nextItems = removeSubscriptionItem(items, id);
    const ok = await save(
      { ...policies, subscriptions: { items: nextItems } },
      "订阅已删除",
    );
    if (ok) setConfirmDeleteId(null);
  };

  return (
    <section className="card" data-role="subscriptions-panel">
      <div className="card-head">
        <h3>订阅台账</h3>
        <span className="card-sub">本地记录订阅名称 / 供应商 / 月费 / 续费日；不读取支付、自动续费或账单信息</span>
        <span className="grow" />
        <button type="button" className="btn sm primary" data-act="sub-add" onClick={openAdd} disabled={loading || saving}>
          <Icon name="plus" size={13} />
          新增订阅
        </button>
      </div>

      {loading ? (
        <div className="empty" style={{ padding: 24 }}>
          <Icon name="refresh" size={18} />
          <p>正在加载订阅台账…</p>
        </div>
      ) : error ? (
        <div className="notice bad" style={{ display: "flex", alignItems: "center", gap: 10 }}>
          <Icon name="alert" size={15} />
          <span style={{ flex: 1 }}>订阅台账加载失败：{error}</span>
          <button type="button" className="btn sm" onClick={() => void reload()}>
            重试
          </button>
        </div>
      ) : items.length === 0 && !editing ? (
        <div className="empty" style={{ padding: 24 }} data-role="subs-empty">
          <p>尚未添加订阅，点击新增</p>
          <p className="tiny">记录订阅名称、供应商、套餐、月费与续费日，便于对照当月用量成本。</p>
          <button type="button" className="btn sm primary" onClick={openAdd}>
            <Icon name="plus" size={13} />
            新增订阅
          </button>
        </div>
      ) : (
        <>
          <div className="toolbar" style={{ marginBottom: 10, flexWrap: "wrap", gap: 8 }}>
            {finance && monthlySummary.totalBase != null ? (
              <span
                className="chip outline"
                title={`按本地汇率表折算为 ${finance.baseCurrency}；约定 1 外币 = rate ${finance.baseCurrency}`}
              >
                月费合计（折算 {finance.baseCurrency}）：
                <b style={{ marginLeft: 4 }}>{monthlySummary.totalBase.toFixed(2)}</b>
              </span>
            ) : (
              <span className="chip outline">
                月费合计（原值相加，未换算汇率）：<b style={{ marginLeft: 4 }}>{monthlySum.toFixed(2)}</b>
              </span>
            )}
            {finance
              ? monthlySummary.missing.map((missing) => (
                  <span
                    key={missing.currency}
                    className="chip warn"
                    title="缺少该币种到基准币的汇率，未计入合计（不做静默 1:1）"
                  >
                    缺少 {missing.currency}→{finance.baseCurrency} 汇率，{missing.count} 笔未计入（原值{" "}
                    {missing.rawSum.toFixed(2)}）
                  </span>
                ))
              : null}
            <span
              className="chip outline"
              title={
                finance
                  ? "当月用量成本折成基准币 ÷ 折算月费合计；用量或汇率不可得时显示 —"
                  : "当月用量成本（USD）÷ 订阅月费合计；用量不可得时显示 —"
              }
            >
              用量 / 订阅成本比：{formatUsageRatio(usageRatio)}
            </span>
            {usageMonthCost == null ? (
              <span className="tiny" style={{ color: "var(--muted-fg)" }}>
                当月用量成本暂不可得，ROI 显示 —
              </span>
            ) : null}
            <span className="grow" />
            <button
              type="button"
              className="btn sm ghost"
              data-act="subs-finance-edit"
              onClick={openFinanceEditor}
            >
              <Icon name="globe" size={13} />
              汇率与基准币
            </button>
          </div>

          {showFinance && financeDraft ? (
            <div className="card" data-role="subs-finance-editor" style={{ marginBottom: 12, padding: 14 }}>
              <div className="card-head" style={{ marginBottom: 10 }}>
                <h3>汇率与基准币</h3>
                <span className="card-sub">
                  按本地汇率表折算为基准币；约定 1 外币 = rate 基准币，保存到 policies.finance，月合计与 ROI 按此折算
                </span>
              </div>
              <div className="toolbar" style={{ marginBottom: 10, flexWrap: "wrap", gap: 8, alignItems: "center" }}>
                <button
                  type="button"
                  className="btn sm"
                  data-act="fx-refresh-online"
                  onClick={() => void refreshOnlineFx()}
                  disabled={fxRefreshing || saving}
                >
                  <Icon name="refresh" size={13} />
                  {fxRefreshing ? "刷新中…" : "在线刷新"}
                </button>
                {fxSourceLine ? (
                  <span
                    className="chip outline"
                    data-role="fx-fetched-at"
                    title="最近一次在线刷新成功时间（UTC RFC3339）；fxSource 为成功源标识"
                  >
                    {fxSourceLine}
                    {fxDemoFixture ? <span className="chip warn" style={{ marginLeft: 6 }}>演示固定 fixture</span> : null}
                  </span>
                ) : null}
                {fxError ? (
                  <span className="tiny" role="alert" style={{ color: "var(--danger, #e5484d)" }}>
                    {fxError}
                  </span>
                ) : null}
              </div>
              <div style={{ display: "flex", gap: 10, flexWrap: "wrap", alignItems: "flex-end" }}>
                <label className="field">
                  <span>基准币</span>
                  <select
                    value={financeDraft.baseCurrency}
                    onChange={(event) => updateFinanceBase(event.target.value)}
                    style={inputStyle}
                    aria-label="基准币"
                  >
                    {SUBSCRIPTION_CURRENCIES.map((currency) => (
                      <option key={currency} value={currency}>
                        {currency}
                      </option>
                    ))}
                  </select>
                </label>
                {SUBSCRIPTION_CURRENCIES.filter((currency) => currency !== financeDraft.baseCurrency).map(
                  (currency) => (
                    <label key={currency} className="field">
                      <span>
                        1 {currency} = ? {financeDraft.baseCurrency}
                      </span>
                      <input
                        type="number"
                        min={0}
                        step="0.0001"
                        value={financeDraft.fxRates[currency] ?? ""}
                        placeholder="例如 7.2"
                        onChange={(event) => updateFinanceRate(currency, event.target.value)}
                        style={inputStyle}
                        aria-label={`${currency} 对 ${financeDraft.baseCurrency} 汇率`}
                      />
                    </label>
                  ),
                )}
              </div>
              <div className="toolbar" style={{ marginTop: 12, justifyContent: "flex-end" }}>
                <button type="button" className="btn" onClick={() => setShowFinance(false)} disabled={saving}>
                  取消
                </button>
                <button type="button" className="btn primary" onClick={() => void saveFinance()} disabled={saving}>
                  <Icon name="check" size={14} />
                  {saving ? "保存中…" : "保存汇率"}
                </button>
              </div>
            </div>
          ) : null}

          {items.length > 0 ? (
            <div className="tbl-wrap">
              <table className="tbl" data-role="subs-table">
                <thead>
                  <tr>
                    <th>名称</th>
                    <th>供应商</th>
                    <th>套餐</th>
                    <th style={{ textAlign: "right" }}>月费</th>
                    <th style={{ textAlign: "right" }}>额度(USD)</th>
                    <th>开始日期</th>
                    <th style={{ textAlign: "right" }}>续费日</th>
                    <th>周期</th>
                    <th>备注</th>
                    <th>状态</th>
                    <th>操作</th>
                  </tr>
                </thead>
                <tbody>
                  {items.map((item) => (
                    <tr key={item.id} data-role="subs-row" data-sub-id={item.id}>
                      <td>{item.name}</td>
                      <td className="tiny">{item.provider || "—"}</td>
                      <td className="tiny">{item.plan || "—"}</td>
                      <td style={{ textAlign: "right", whiteSpace: "nowrap" }}>
                        {formatSubscriptionCost(item.monthlyCost, item.currency)}
                      </td>
                      <td style={{ textAlign: "right" }}>{item.quotaUsd == null ? "—" : `$${item.quotaUsd}`}</td>
                      <td className="tiny">{item.startDate || "—"}</td>
                      <td style={{ textAlign: "right", whiteSpace: "nowrap" }}>
                        {item.renewDay == null ? "—" : `${item.renewDay} 日`}
                      </td>
                      <td style={{ whiteSpace: "nowrap" }}>
                        {formatSubscriptionCycle(item) ? (
                          <span
                            className={`chip ${
                              item.billingCycle === "yearly" || item.billingCycle === "quarterly"
                                ? "info"
                                : "outline"
                            }`}
                            data-role="sub-billing-cycle-tag"
                          >
                            {formatSubscriptionCycle(item)}
                          </span>
                        ) : (
                          "—"
                        )}
                        {item.anchorDate ? (
                          <span
                            className="tiny"
                            style={{ display: "block", color: "var(--muted-fg)", marginTop: 2 }}
                            title="账期锚点起始日（优先于续费日 / 开始日期）"
                          >
                            锚点 {item.anchorDate}
                          </span>
                        ) : null}
                      </td>
                      <td className="tiny" style={{ maxWidth: 180, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }} title={item.note}>
                        {item.note || "—"}
                      </td>
                      <td>
                        <span className={`chip ${item.enabled ? "ok" : "warn"}`}>{item.enabled ? "启用" : "停用"}</span>
                      </td>
                      <td>
                        {confirmDeleteId === item.id ? (
                          <span style={{ display: "inline-flex", gap: 6, alignItems: "center" }}>
                            <button type="button" className="btn sm danger" disabled={saving} onClick={() => void onDelete(item.id)}>
                              确认删除
                            </button>
                            <button type="button" className="btn sm" onClick={() => setConfirmDeleteId(null)}>
                              取消
                            </button>
                          </span>
                        ) : (
                          <span style={{ display: "inline-flex", gap: 6 }}>
                            <button type="button" className="btn sm ghost" onClick={() => openEdit(item.id)}>
                              编辑
                            </button>
                            <button type="button" className="btn sm danger" onClick={() => setConfirmDeleteId(item.id)}>
                              删除
                            </button>
                          </span>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : null}

          {editing ? (
            <div className="card" data-role="subs-form" style={{ marginTop: 12, padding: 14 }}>
              <div className="card-head" style={{ marginBottom: 10 }}>
                <h3>{editing.id ? "编辑订阅" : "新增订阅"}</h3>
              </div>
              <div
                style={{
                  display: "grid",
                  gridTemplateColumns: "repeat(auto-fit, minmax(170px, 1fr))",
                  gap: 10,
                }}
              >
                <label className="field">
                  <span>名称 *</span>
                  <input
                    type="text"
                    value={editing.name}
                    placeholder="例如：DeepSeek 月度套餐"
                    onChange={(e) => updateDraft("name", e.target.value)}
                    style={inputStyle}
                    aria-label="订阅名称"
                  />
                </label>
                <label className="field">
                  <span>供应商</span>
                  <input
                    type="text"
                    value={editing.provider}
                    placeholder="例如：DeepSeek"
                    onChange={(e) => updateDraft("provider", e.target.value)}
                    style={inputStyle}
                    aria-label="订阅供应商"
                  />
                </label>
                <label className="field">
                  <span>套餐</span>
                  <input
                    type="text"
                    value={editing.plan}
                    placeholder="例如：Pro 月付"
                    onChange={(e) => updateDraft("plan", e.target.value)}
                    style={inputStyle}
                    aria-label="订阅套餐"
                  />
                </label>
                <label className="field">
                  <span>月费 *</span>
                  <input
                    type="number"
                    min={0}
                    step="0.01"
                    value={editing.monthlyCostText}
                    placeholder="0.00"
                    onChange={(e) => updateDraft("monthlyCostText", e.target.value)}
                    style={inputStyle}
                    aria-label="订阅月费"
                  />
                </label>
                <label className="field">
                  <span>币种</span>
                  <select
                    value={editing.currency}
                    onChange={(e) => updateDraft("currency", e.target.value)}
                    style={inputStyle}
                    aria-label="订阅币种"
                  >
                    {SUBSCRIPTION_CURRENCIES.map((c) => (
                      <option key={c} value={c}>
                        {c}
                      </option>
                    ))}
                  </select>
                </label>
                <label className="field">
                  <span>额度（USD，可选）</span>
                  <input
                    type="number"
                    min={0}
                    step="0.01"
                    value={editing.quotaUsdText}
                    placeholder="例如：20"
                    onChange={(e) => updateDraft("quotaUsdText", e.target.value)}
                    style={inputStyle}
                    aria-label="订阅额度美元"
                  />
                </label>
                <label className="field">
                  <span>开始日期</span>
                  <input
                    type="date"
                    value={editing.startDate}
                    onChange={(e) => updateDraft("startDate", e.target.value)}
                    style={inputStyle}
                    aria-label="订阅开始日期"
                  />
                </label>
                <label className="field">
                  <span>续费日（1–31，可空）</span>
                  <input
                    type="number"
                    min={1}
                    max={31}
                    value={editing.renewDayText}
                    placeholder="例如：15"
                    onChange={(e) => updateDraft("renewDayText", e.target.value)}
                    style={inputStyle}
                    aria-label="订阅续费日"
                  />
                </label>
                <label className="field">
                  <span>计费周期</span>
                  <select
                    data-role="sub-billing-cycle"
                    value={editing.billingCycle}
                    onChange={(e) =>
                      updateDraft("billingCycle", e.target.value as SubscriptionDraft["billingCycle"])
                    }
                    style={inputStyle}
                    aria-label="订阅计费周期"
                  >
                    {SUBSCRIPTION_BILLING_CYCLES.map((option) => (
                      <option key={option.value} value={option.value}>
                        {option.label}
                      </option>
                    ))}
                  </select>
                  <span className="tiny" style={{ color: "var(--muted-fg)" }}>
                    填锚点日期后优先按该日起算（月 / 季 / 年自动顺延，自定义按周期天数）；不填则按续费日 / 开始日期推算；不选周期则仅台账展示。
                  </span>
                </label>
                <label className="field">
                  <span>锚点日期（可选）</span>
                  <input
                    type="date"
                    data-role="sub-anchor-date"
                    value={editing.anchorDate}
                    onChange={(e) => updateDraft("anchorDate", e.target.value)}
                    style={inputStyle}
                    aria-label="订阅锚点日期"
                  />
                </label>
                {editing.billingCycle === "custom" ? (
                  <label className="field">
                    <span>周期天数（custom，1–366）</span>
                    <input
                      type="number"
                      min={1}
                      max={366}
                      step={1}
                      data-role="sub-cycle-days"
                      value={editing.cycleDays}
                      placeholder="例如 10"
                      onChange={(e) => updateDraft("cycleDays", e.target.value)}
                      style={inputStyle}
                      aria-label="自定义周期天数"
                    />
                  </label>
                ) : null}
                <label className="field" style={{ gridColumn: "1 / -1" }}>
                  <span>备注</span>
                  <input
                    type="text"
                    value={editing.note}
                    placeholder="可选：续费方式 / 发票 / 备注"
                    onChange={(e) => updateDraft("note", e.target.value)}
                    style={inputStyle}
                    aria-label="订阅备注"
                  />
                </label>
                <label className="field" style={{ flexDirection: "row", alignItems: "center", gap: 8 }}>
                  <input
                    type="checkbox"
                    checked={editing.enabled}
                    onChange={(e) => updateDraft("enabled", e.target.checked)}
                    aria-label="启用该订阅"
                  />
                  <span>启用该订阅</span>
                </label>
              </div>

              {formError ? (
                <div className="notice warn" role="alert" style={{ marginTop: 10 }}>
                  {formError}
                </div>
              ) : null}

              <div className="toolbar" style={{ marginTop: 12, justifyContent: "flex-end" }}>
                <button type="button" className="btn" onClick={() => setEditing(null)} disabled={saving}>
                  取消
                </button>
                <button type="button" className="btn primary" onClick={() => void onSubmit()} disabled={saving}>
                  <Icon name="check" size={14} />
                  {saving ? "保存中…" : "保存订阅"}
                </button>
              </div>
            </div>
          ) : null}
        </>
      )}

      {/* 第五轮：自定义模型价格覆盖（policies.pricing.modelOverrides），订阅台账 tab 底部可见。 */}
      <ModelPriceOverridesCard />
    </section>
  );
}
