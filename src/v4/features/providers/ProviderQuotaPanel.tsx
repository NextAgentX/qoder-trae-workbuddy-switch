// 波次八 P5 B7 · 供应商「额度 / 余额 / 预算 / 告警 / 签到 / 预热」执行面板。
//
// 挂在 `ProviderFormDrawer.tsx` 的「路由·限额·额度」段（`group="routing"` manifest 字段）下方，仅在编辑
// 已保存的供应商时渲染（`editingId != null`）：manifest 字段只负责**配置** `quota.*`，本面板负责**执行**
// 6 条后端命令（`src/lib/api/providers-quota.ts`，双宿主：Tauri 命令 + server `/api/providers/quota/*`）：
//
// | 按钮 | 命令 | 说明 |
// |:--|:--|:--|
// | 预算状态 | `providers_budget_status` | 纯离线：已用 / 上限 / 余量 / 是否超限 + 告警阈值评估（读共享账本 `provider:{id}` 作用域） |
// | 探测用量 | `providers_usage_probe` | 账本口径 + 配置了 `quota.balanceProbe` 时实时探余额 |
// | 探测余额 | `providers_balance_probe` | 按 `quota.balanceProbe` 发一次（或逐 Key `keyOwnBalances`）余额探测 |
// | 刷新模型 | `providers_models_refresh` | 拉取模型清单并写回台账 `models`（按 `catalog` / `modelFilters` 过滤） |
// | 立即签到 | `providers_checkin` | 需 `quota.checkin` 开启且有签到计划：mcode 两步协议；trae → `trae::checkin`；qoder → `qoder::checkin::run_cycle_for`（无账号 ⇒ `no_accounts`，不伪造成功） |
// | 立即预热 | `providers_warmup_now` | 需 `quota.warmupDaily` 开启；发 1-token 流式 chat 或回落 GET 模型清单 |
//
// 结果如实展示：后端返回的结构化失败（`ok:false` + `reason/message`）、`ledgerFound=false` 的账本说明、
// 告警触发状态都原样渲染；本组件不伪造成功，也不做任何本地估算。
// 阈值触发的告警经通知中心（`notify::EVENT_QUOTA_ALERT`）异步派发，响应的 `alertNotifications`
// 摘要（已派发 / 跳过原因 / 当日去重）也原样展示。
// P4 B4：`quotaState`（valid / expired / refresh_pending / not_found 四态）与 `pace`
// （按当前速度是否提前撞线）由后端推导，面板只展示；`pace.available=false` 时显示 `—`，不估算。
import { useState } from "react";

import {
  checkinProvider,
  getProviderBudgetStatus,
  probeProviderBalance,
  probeProviderUsage,
  refreshProviderModels,
  warmupProviderNow,
  type ProviderBalanceProbeResult,
  type ProviderBudgetStatusResult,
  type ProviderCheckinResult,
  type ProviderModelsRefreshResult,
  type ProviderPace,
  type ProviderQuotaAlertNotifications,
  type ProviderQuotaState,
  type ProviderUsageProbeResult,
  type ProviderWarmupResult,
} from "@/lib/api/providers-quota";

type QuotaActionKey = "balance" | "usage" | "budget" | "models" | "checkin" | "warmup";

const ACTIONS: ReadonlyArray<{ key: QuotaActionKey; label: string; hint: string }> = [
  { key: "budget", label: "预算状态", hint: "离线：已用 / 上限 / 余量 / 超限 / 告警阈值（共享账本 provider:{id} 水位）" },
  { key: "usage", label: "探测用量", hint: "账本本月/今日 + 配置了余额探测时实时探余额" },
  { key: "balance", label: "探测余额", hint: "按 quota.balanceProbe 发余额探测（逐 Key 或单一目标）" },
  { key: "models", label: "刷新模型", hint: "拉取模型清单并写回台账 models" },
  { key: "checkin", label: "立即签到", hint: "需开启 quota.checkin 且有签到计划（mcode / trae / qoder）" },
  { key: "warmup", label: "立即预热", hint: "需开启 quota.warmupDaily：1-token 流式 chat 或回落模型清单" },
];

interface QuotaResults {
  balance: ProviderBalanceProbeResult | null;
  usage: ProviderUsageProbeResult | null;
  budget: ProviderBudgetStatusResult | null;
  models: ProviderModelsRefreshResult | null;
  checkin: ProviderCheckinResult | null;
  warmup: ProviderWarmupResult | null;
}

const EMPTY_RESULTS: QuotaResults = {
  balance: null,
  usage: null,
  budget: null,
  models: null,
  checkin: null,
  warmup: null,
};

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** 告警 → 通知中心派发摘要的一行文字（不出站时如实给出跳过原因，不写成「已通知」）。 */
function alertNotifyText(notes: ProviderQuotaAlertNotifications | undefined): string | null {
  if (!notes) return null;
  const parts = [
    `通知中心：触发 ${notes.triggered}`,
    `待通知 ${notes.pending}`,
    `已派发 ${notes.dispatched}`,
    `跳过 ${notes.skipped}`,
    `当日已去重 ${notes.deduped}`,
  ];
  const reasons = Array.from(
    new Set(notes.results.map((row) => row.reason).filter((reason): reason is string => !!reason)),
  );
  if (reasons.length > 0) parts.push(`跳过原因 ${reasons.join(" / ")}`);
  if (notes.day) parts.push(`本地日 ${notes.day}`);
  return parts.join(" · ");
}

function fmtNumber(value: number | null | undefined, digits = 2): string {
  if (value === null || value === undefined || !Number.isFinite(value)) return "—";
  return value.toFixed(digits);
}

function fmtUsd(value: number | null | undefined): string {
  if (value === null || value === undefined || !Number.isFinite(value)) return "未设";
  return `$${value.toFixed(2)}`;
}

function fmtPct(value: number | null | undefined): string {
  if (value === null || value === undefined || !Number.isFinite(value)) return "—";
  return `${value.toFixed(1)}%`;
}

function fmtUsdOrDash(value: number | null | undefined): string {
  if (value === null || value === undefined || !Number.isFinite(value)) return "—";
  return `$${value.toFixed(2)}`;
}

/** 订阅额度四态一行（后端 `derive_quota_state`；expired 用危险色，其余中性）。 */
function QuotaStateLine({ quotaState }: { quotaState?: ProviderQuotaState }) {
  if (!quotaState) return null;
  return (
    <span
      className="tiny"
      data-testid="quota-state"
      data-state={quotaState.state}
      style={quotaState.state === "expired" ? { color: "var(--danger, #d33)" } : undefined}
    >
      额度状态：{quotaState.label}（{quotaState.state}）· {quotaState.message}
      {quotaState.lastStatus ? ` · HTTP ${quotaState.lastStatus}` : ""}
    </span>
  );
}

/** pace 一行：`available=false`（无预算 / 账本无数据）显示 `—`，不做本地估算。 */
function PaceLine({ pace }: { pace?: ProviderPace }) {
  if (!pace) return null;
  if (!pace.available) {
    return (
      <span className="tiny" data-testid="quota-pace" data-available="false" data-will-exceed="false">
        提前撞线预测：—（{pace.message ?? "无数据"}）
      </span>
    );
  }
  const detail = [
    `周期 ${pace.cycleStart} ~ ${pace.cycleEnd}`,
    `已过 ${pace.elapsedDays}/${pace.totalDays} 天`,
    `日速度 ${fmtUsdOrDash(pace.dailyAvgUsd)}`,
    `预计月底 ${fmtUsdOrDash(pace.projectedUsd)}`,
    pace.projectedExceedDate ? `撞线日 ${pace.projectedExceedDate}` : null,
  ]
    .filter((part): part is string => Boolean(part))
    .join(" · ");
  return (
    <span
      className="tiny"
      data-testid="quota-pace"
      data-available="true"
      data-will-exceed={pace.willExceed ? "true" : "false"}
      style={pace.willExceed ? { color: "var(--danger, #d33)" } : undefined}
    >
      提前撞线预测：{pace.message ?? "—"} · {detail}
    </span>
  );
}

export interface ProviderQuotaPanelProps {
  /** 正在编辑的已保存供应商 id；`null`（新建态）时按钮禁用并提示先保存。 */
  providerId: string | null;
}

export function ProviderQuotaPanel({ providerId }: ProviderQuotaPanelProps) {
  const [busy, setBusy] = useState<QuotaActionKey | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [results, setResults] = useState<QuotaResults>(EMPTY_RESULTS);

  const run = async (key: QuotaActionKey) => {
    if (!providerId || busy) return;
    setBusy(key);
    setError(null);
    try {
      if (key === "balance") {
        const result = await probeProviderBalance(providerId);
        setResults((prev) => ({ ...prev, balance: result }));
      } else if (key === "usage") {
        const result = await probeProviderUsage(providerId);
        setResults((prev) => ({ ...prev, usage: result }));
      } else if (key === "budget") {
        const result = await getProviderBudgetStatus(providerId);
        setResults((prev) => ({ ...prev, budget: result }));
      } else if (key === "models") {
        const result = await refreshProviderModels(providerId);
        setResults((prev) => ({ ...prev, models: result }));
      } else if (key === "checkin") {
        const result = await checkinProvider(providerId);
        setResults((prev) => ({ ...prev, checkin: result }));
      } else {
        const result = await warmupProviderNow(providerId);
        setResults((prev) => ({ ...prev, warmup: result }));
      }
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(null);
    }
  };

  const { balance, usage, budget, models, checkin, warmup } = results;
  const triggeredAlerts = budget?.alerts?.filter((alert) => alert.triggered) ?? [];

  return (
    <div data-testid="provider-quota-panel" data-role="provider-quota-panel" className="pv-quota-panel">
      <div className="pv-section-label" style={{ marginTop: 8 }}>
        额度执行 · 余额 / 预算 / 告警 / 签到 / 预热
      </div>
      <span className="tiny">
        以上 quota.* 字段只做配置；点下面的按钮才会真正发请求 / 读账本（结果同时写入配额状态文件）。未配置的项会返回结构化说明，不会估算。
      </span>

      {!providerId ? (
        <div className="tiny" data-testid="provider-quota-needs-save">
          请先保存供应商，再执行余额探测 / 预算状态 / 签到 / 预热等操作。
        </div>
      ) : null}

      <div style={{ display: "flex", flexWrap: "wrap", gap: 6, marginTop: 6 }}>
        {ACTIONS.map((action) => (
          <button
            key={action.key}
            type="button"
            className="btn btn-secondary btn-sm"
            data-testid={`quota-action-${action.key}`}
            title={action.hint}
            disabled={!providerId || busy !== null}
            onClick={() => void run(action.key)}
          >
            {busy === action.key ? `${action.label}中…` : action.label}
          </button>
        ))}
      </div>

      {error ? (
        <div className="notice warn" role="alert" data-testid="quota-error" style={{ marginTop: 6 }}>
          {error}
        </div>
      ) : null}

      {budget ? (
        <div data-testid="quota-result-budget" style={{ marginTop: 8, display: "grid", gap: 4 }}>
          <div style={{ fontWeight: 600 }}>
            预算状态：已用 {fmtUsd(budget.used)} / 上限 {fmtUsd(budget.budget)} · 余量 {fmtUsd(budget.remaining)} · 已用 {fmtPct(budget.usedPct)}
            {budget.exceeded ? (
              <span data-testid="quota-budget-exceeded" style={{ marginLeft: 6, color: "var(--danger, #d33)" }}>
                已超限
              </span>
            ) : null}
          </div>
          <QuotaStateLine quotaState={budget.quotaState} />
          <PaceLine pace={budget.pace} />
          <span className="tiny">
            今日 {fmtUsd(budget.usedToday)} · 账本 {budget.ledgerFound ? "命中" : "未命中（按 0 报告，不估算）"}
            {budget.ledgerScope ? ` · 作用域 ${budget.ledgerScope}` : ""}
          </span>
          {budget.keys.length > 0 ? (
            <ul style={{ margin: "2px 0 0", paddingLeft: 16 }}>
              {budget.keys.map((row) => (
                <li key={row.keyId} className="tiny" data-testid={`quota-budget-key-${row.keyId}`}>
                  封顶 · {row.keyId}
                  {row.keyFound ? "" : "（未在 Key 池匹配）"}：已用 {fmtUsd(row.spent)} / 封顶 {fmtUsd(row.cap)} · 余量 {fmtUsd(row.remaining)} · {fmtPct(row.usedPct)}
                  {row.exceeded ? " · 已超限" : ""}
                </li>
              ))}
            </ul>
          ) : null}
          {budget.alerts.length > 0 ? (
            <span className="tiny" data-testid="quota-budget-alerts">
              告警阈值：
              {budget.alerts
                .map((alert) => `${alert.atPct}%${alert.enabled ? (alert.triggered ? "（已触发）" : "（未触发）") : "（已禁用）"}`)
                .join("、")}
            </span>
          ) : null}
          {triggeredAlerts.length > 0 ? (
            <span className="tiny" data-testid="quota-budget-triggered">
              {triggeredAlerts.map((alert) => alert.message).filter(Boolean).join("；")}
            </span>
          ) : null}
          {budget.alertNotifications ? (
            <span className="tiny" data-testid="quota-budget-notify">
              {alertNotifyText(budget.alertNotifications)}
            </span>
          ) : null}
          {budget.note ? <span className="tiny">{budget.note}</span> : null}
        </div>
      ) : null}

      {usage ? (
        <div data-testid="quota-result-usage" style={{ marginTop: 8, display: "grid", gap: 4 }}>
          <div style={{ fontWeight: 600 }}>
            用量：本月 {fmtUsd(usage.usedThisMonth)} · 今日 {fmtUsd(usage.usedToday)}
            {usage.budget !== null ? ` · 上限 ${fmtUsd(usage.budget)} · 已用 ${fmtPct(usage.usedPct)}` : ""}
            {usage.exceeded ? " · 已超限" : ""}
          </div>
          <QuotaStateLine quotaState={usage.quotaState} />
          <PaceLine pace={usage.pace} />
          <span className="tiny">
            账本 {usage.ledgerFound ? "命中" : "未命中（按 0 报告，不估算）"} · 余额探测 {usage.balanceProbed ? "已执行" : "未配置"}
            {usage.balance && "amount" in usage.balance && typeof usage.balance.amount === "number"
              ? ` · 实时余额 ${fmtUsd(usage.balance.amount)}`
              : ""}
          </span>
          {usage.alertNotifications ? (
            <span className="tiny" data-testid="quota-usage-notify">
              {alertNotifyText(usage.alertNotifications)}
            </span>
          ) : null}
          {usage.note ? <span className="tiny">{usage.note}</span> : null}
          {usage.method ? <span className="tiny">{usage.method}</span> : null}
        </div>
      ) : null}

      {balance ? (
        <div data-testid="quota-result-balance" style={{ marginTop: 8, display: "grid", gap: 4 }}>
          <div style={{ fontWeight: 600 }}>
            余额探测：
            {balance.ok
              ? `可用余额 ${fmtUsd(balance.amount)}${balance.perKey ? "（逐 Key 合计）" : ""}`
              : `失败${balance.reason ? `（${balance.reason}）` : ""}`}
            {balance.usedPct !== null && balance.usedPct !== undefined ? ` · 已用 ${fmtPct(balance.usedPct)}` : ""}
            {balance.triggered ? " · 告警已触发" : ""}
          </div>
          {balance.message ? <span className="tiny">{balance.message}</span> : null}
          {balance.items && balance.items.length > 0 ? (
            <ul style={{ margin: "2px 0 0", paddingLeft: 16 }}>
              {balance.items.map((item, index) => (
                <li key={`${item.keyId}-${index}`} className="tiny" data-testid={`quota-balance-item-${index}`}>
                  {item.keyId}（{item.key}）：
                  {item.ok ? `余额 ${fmtUsd(item.amount)}${item.currency ? ` ${item.currency}` : ""}` : item.error ?? "失败"}
                  {typeof item.latencyMs === "number" ? ` · ${item.latencyMs} ms` : ""}
                </li>
              ))}
            </ul>
          ) : null}
          {balance.alerts && balance.alerts.length > 0 ? (
            <span className="tiny">
              告警阈值：
              {balance.alerts
                .map((alert) => `${alert.atPct}%${alert.enabled ? (alert.triggered ? "（已触发）" : "（未触发）") : "（已禁用）"}`)
                .join("、")}
            </span>
          ) : null}
          {balance.alertNotifications ? (
            <span className="tiny" data-testid="quota-balance-notify">
              {alertNotifyText(balance.alertNotifications)}
            </span>
          ) : null}
        </div>
      ) : null}

      {models ? (
        <div data-testid="quota-result-models" style={{ marginTop: 8, display: "grid", gap: 4 }}>
          <div style={{ fontWeight: 600 }}>
            刷新模型：{models.ok ? `已写回 ${models.count} 个模型` : "失败"}
          </div>
          <span className="tiny">{models.message}</span>
          {models.ok && models.models.length > 0 ? (
            <span className="tiny">{models.models.slice(0, 12).join("、")}{models.models.length > 12 ? " …" : ""}</span>
          ) : null}
          {models.sourceUrl ? <span className="tiny">来源：{models.sourceUrl}</span> : null}
        </div>
      ) : null}

      {checkin ? (
        <div data-testid="quota-result-checkin" style={{ marginTop: 8, display: "grid", gap: 4 }}>
          <div style={{ fontWeight: 600 }}>
            签到：{checkin.ok ? (checkin.already ? "今日已签到" : "签到成功") : `未完成${checkin.reason ? `（${checkin.reason}）` : ""}`}
          </div>
          <span className="tiny">
            {checkin.message}
            {typeof checkin.reward === "number" ? ` · 奖励 ${fmtNumber(checkin.reward, 0)}` : ""}
            {typeof checkin.streak === "number" ? ` · 连续 ${checkin.streak} 天` : ""}
            {checkin.platform ? ` · 平台 ${checkin.platform}` : ""}
            {checkin.variant ? ` · 变体 ${checkin.variant}` : ""}
            {checkin.region ? ` · 区域 ${checkin.region}` : ""}
            {typeof checkin.earned === "number" ? ` · 到账 ${fmtNumber(checkin.earned, 0)}` : ""}
          </span>
        </div>
      ) : null}

      {warmup ? (
        <div data-testid="quota-result-warmup" style={{ marginTop: 8, display: "grid", gap: 4 }}>
          <div style={{ fontWeight: 600 }}>
            预热：{warmup.ok ? "成功" : "失败"}
            {warmup.kind === "chat" ? "（chat 探针）" : warmup.kind === "models" ? "（模型清单探针）" : ""}
          </div>
          <span className="tiny">
            {warmup.message}
            {warmup.model ? ` · 模型 ${warmup.model}` : ""}
          </span>
        </div>
      ) : null}
    </div>
  );
}