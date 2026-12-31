// 波次八 P5 B7 · 供应商额度 / 余额 / 预算 / 告警 / 签到 / 预热 —— demo 夹具。
//
// 纯内存固定夹具，不读真实文件 / 不触网络 / 不写 `providers_quota_state.json` 或 `providers.json`。
// 6 条命令都在 `DEMO_SIMULATED_WRITE_COMMANDS`（探测 / 写回 / 状态类动作），由 `call()` 的 demo 分支
// 路由到 `screenshot-demo.ts` 的 case → 这里。
//
// 注意：契约校验脚本会把 `src/lib/demo/**` 里任何 switch 分支标签当作 demo 命令名，所以这里用
// if/else 分支而不是 switch，避免把动作名误判成死 case。
//
// 返回形状与 core `providers_quota.rs` 的响应逐字段对齐（见 `src/lib/api/providers.ts` 类型）；
// 夹具数字是固定演示值（budget=100 / used=62.4 ⇒ 62.4%），与任何真实供应商无关。
import type {
  ProviderBalanceProbeResult,
  ProviderBudgetStatusResult,
  ProviderCheckinResult,
  ProviderModelsRefreshResult,
  ProviderPace,
  ProviderQuotaAlertEvaluation,
  ProviderQuotaState,
  ProviderUsageProbeResult,
  ProviderWarmupResult,
} from "../api/providers-quota";

const DEMO_AT = 1_790_000_000_000;
const DEMO_PLAN_USD = 100;
const DEMO_USED_MONTH = 62.4;
const DEMO_USED_TODAY = 3.6;
const DEMO_BALANCE = 37.6;

// P4 B4 · 四态 + pace 演示夹具（固定值，与 DEMO_AT 的自然月窗口近似；不代表真实推导结果）。
const DEMO_QUOTA_STATE: ProviderQuotaState = {
  state: "valid",
  label: "有效",
  reason: "fresh_observation",
  message: "最近一次真实探测成功且未超过 24 小时。",
  credentialFound: true,
  lastProbeAt: DEMO_AT,
  lastProbeKind: "balance",
  lastStatus: 200,
  lastError: null,
  staleAfterSec: 86_400,
  basis: "演示数据：四态由凭据存在性 + 最近一次真实探测结果与新鲜度推导。",
};

const DEMO_PACE: ProviderPace = {
  available: true,
  reason: null,
  used: DEMO_USED_MONTH,
  budget: DEMO_PLAN_USD,
  cycleStart: "2026-09-01",
  cycleEnd: "2026-09-30",
  totalDays: 30,
  elapsedDays: 20,
  remainingDays: 10,
  dailyAvgUsd: 3.12,
  projectedUsd: 93.6,
  remainingUsd: DEMO_BALANCE,
  daysToLimit: 13,
  projectedExceedDate: null,
  willExceed: false,
  message: "按当前速度（$3.12/天）月底约 $93.60，未超预算 $100.00。",
  basis: "演示数据：pace = 本月已用 ÷ 已过天数 × 剩余天数（固定夹具）。",
};

function payloadOf(args?: Record<string, unknown>): Record<string, unknown> {
  const raw = args?.payload ?? args;
  return raw && typeof raw === "object" ? (raw as Record<string, unknown>) : {};
}

function providerIdOf(args?: Record<string, unknown>): string {
  const payload = payloadOf(args);
  const provider =
    payload.provider && typeof payload.provider === "object"
      ? (payload.provider as Record<string, unknown>)
      : undefined;
  const raw = payload.id ?? payload.providerId ?? provider?.id ?? "";
  return typeof raw === "string" && raw.trim() ? raw.trim() : "demo-provider";
}

function demoAlerts(usedPct: number): ProviderQuotaAlertEvaluation[] {
  const thresholds = [80, 95];
  return thresholds.map((atPct) => {
    const triggered = usedPct >= atPct;
    return {
      atPct,
      channel: "inapp",
      enabled: true,
      usedPct,
      triggered,
      message: triggered ? `额度用量已用 ${usedPct.toFixed(1)}%（阈值 ${atPct.toFixed(1)}%）` : null,
    };
  });
}

function demoBalance(providerId: string): ProviderBalanceProbeResult {
  const alerts = demoAlerts(DEMO_USED_MONTH);
  const state = {
    at: DEMO_AT,
    ok: true,
    perKey: false,
    amount: DEMO_BALANCE,
    usedPct: DEMO_USED_MONTH,
    items: [
      {
        keyId: "main",
        key: "sk-d••••4f2a",
        ok: true,
        status: 200,
        url: "https://api.example.com/v1/balance",
        amount: DEMO_BALANCE,
        currency: "USD",
        latencyMs: 182,
      },
    ],
    alerts,
    triggered: false,
  };
  return {
    ok: true,
    providerId,
    available: true,
    perKey: false,
    items: state.items,
    amount: DEMO_BALANCE,
    usedPct: DEMO_USED_MONTH,
    alerts,
    triggered: false,
    alertsEvaluable: true,
    at: DEMO_AT,
    state,
  };
}

function demoUsage(providerId: string): ProviderUsageProbeResult {
  const balance = demoBalance(providerId);
  const alerts = demoAlerts(DEMO_USED_MONTH);
  return {
    ok: true,
    providerId,
    method:
      "口径：已用（本月/今日）= 网关共享账本 key_budgets.json 的 provider:{id} 作用域美元水位（无条目 ⇒ 0 且 ledgerFound=false，不估算）；余额 = 配置了 quota.balanceProbe 时实时探测的结果（未配置则为 null）；预算与告警按账本 usedPct 评估。",
    usedToday: DEMO_USED_TODAY,
    usedThisMonth: DEMO_USED_MONTH,
    ledgerFound: true,
    ledgerScope: `provider:${providerId}`,
    budget: DEMO_PLAN_USD,
    remaining: DEMO_BALANCE,
    usedPct: DEMO_USED_MONTH,
    exceeded: false,
    balanceProbed: true,
    balance,
    alerts,
    triggered: false,
    quotaState: DEMO_QUOTA_STATE,
    pace: DEMO_PACE,
    note: "演示数据：已用与余额均为固定夹具值，不代表真实用量。",
    at: DEMO_AT,
    state: {
      at: DEMO_AT,
      usedToday: DEMO_USED_TODAY,
      usedThisMonth: DEMO_USED_MONTH,
      ledgerFound: true,
      budget: DEMO_PLAN_USD,
      usedPct: DEMO_USED_MONTH,
      triggered: false,
    },
  };
}

function demoBudgetStatus(providerId: string): ProviderBudgetStatusResult {
  const alerts = demoAlerts(DEMO_USED_MONTH);
  return {
    ok: true,
    providerId,
    budget: DEMO_PLAN_USD,
    used: DEMO_USED_MONTH,
    usedToday: DEMO_USED_TODAY,
    remaining: DEMO_BALANCE,
    usedPct: DEMO_USED_MONTH,
    exceeded: false,
    budgetExceeded: false,
    keyExceeded: false,
    keys: [
      {
        keyId: "main",
        keyFound: true,
        key: "sk-d••••4f2a",
        cap: 20,
        spent: 4.2,
        spentToday: 0.8,
        ledgerFound: true,
        remaining: 15.8,
        usedPct: 21,
        exceeded: false,
      },
    ],
    ledgerFound: true,
    ledgerScope: `provider:${providerId}`,
    alerts,
    alertsBasis: DEMO_USED_MONTH,
    triggered: false,
    quotaState: DEMO_QUOTA_STATE,
    pace: DEMO_PACE,
    note: "演示数据：已用 / 封顶水位均为固定夹具值。",
    state: null,
    at: DEMO_AT,
  };
}

function demoModelsRefresh(providerId: string): ProviderModelsRefreshResult {
  const models = ["demo-chat-pro", "demo-chat-lite"];
  return {
    ok: true,
    providerId,
    models,
    count: models.length,
    rawCount: 3,
    sourceUrl: "https://api.example.com/v1/models",
    updated: true,
    message: `获取到 ${models.length} 个模型，已写回模型目录`,
    at: DEMO_AT,
  };
}

function demoCheckin(providerId: string): ProviderCheckinResult {
  const state = {
    at: DEMO_AT,
    day: "20261226",
    ok: true,
    status: "claimed",
    already: false,
    message: "签到成功",
    reward: 100,
    streak: 5,
  };
  return {
    ok: true,
    providerId,
    status: "claimed",
    already: false,
    message: "签到成功",
    reward: 100,
    streak: 5,
    plan: {
      statusUrl: "https://api.example.com/status",
      claimUrl: "https://api.example.com/claim",
    },
    at: DEMO_AT,
    state,
  };
}

function demoWarmup(providerId: string, model: string): ProviderWarmupResult {
  const latencyMs = 421;
  const state = {
    at: DEMO_AT,
    day: "20261226",
    ok: true,
    status: 200,
    kind: "chat",
    model,
    url: "https://api.example.com/v1/chat/completions",
    latencyMs,
    message: `预热成功（HTTP 200 · ${latencyMs} ms）`,
  };
  return {
    ok: true,
    providerId,
    kind: "chat",
    model,
    status: 200,
    latencyMs,
    url: state.url,
    message: state.message,
    at: DEMO_AT,
    state,
  };
}

/** `screenshotDemoResponse` 的 P5 B7 分支入口：`command` 为 6 条命令之一。 */
export function demoProviderQuota(command: string, args?: Record<string, unknown>): unknown {
  const providerId = providerIdOf(args);
  if (command === "providers_balance_probe") return demoBalance(providerId);
  if (command === "providers_usage_probe") return demoUsage(providerId);
  if (command === "providers_budget_status") return demoBudgetStatus(providerId);
  if (command === "providers_models_refresh") return demoModelsRefresh(providerId);
  if (command === "providers_checkin") return demoCheckin(providerId);
  if (command === "providers_warmup_now") {
    const payload = payloadOf(args);
    const model =
      typeof payload.model === "string" && payload.model.trim()
        ? payload.model.trim()
        : "demo-chat-pro";
    return demoWarmup(providerId, model);
  }
  throw new Error(`demoProviderQuota: 未知命令 ${command}`);
}