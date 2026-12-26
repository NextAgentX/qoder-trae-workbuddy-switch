// 第四轮 B4 拆分：从 ./shared.ts 按域搬移（纯搬移，行为不变）。
// 导出名经 shared.ts re-export；域 barrel 与 screenshot-demo 导入路径不变。
import type { V4Policies } from "../api/policies";
import { demoPersistGet, demoPersistSet, demoPersistRemove, DEMO_PERSIST_KEYS } from "./_persist";
export function demoV4PoliciesDefault(): V4Policies {
  return {
    schemaVersion: 1,
    // 第四轮：账单周期起始日（与后端 default_policies 一致，默认每月 1 号；类型见 V4ForecastPolicies）。
    forecast: { billingCycleStartDay: 1, followSubscriptionId: null },
    routing: { rules: [], middleware: [], middlewareOrder: [], middlewareTimeout: {}, routeGroups: [] },
    automation: { autoRules: [], autoRuns: [] },
    privacy: { maskOn: true, maskMode: "mask", maskModel: false, maskCustom: [], egress: [] },
    ui: { compact: false },
    agentPlugins: { enabled: {} },
    config: { activeProject: "", projects: [] },
    // A5/A9：新段默认空 / 关（与后端 default_policies 一致；demo 不造假种子）。
    subscriptions: { items: [] },
    finance: { baseCurrency: "CNY", fxRates: {}, fetchedAt: null, fxFetchedAt: null, fxSource: null },
    // 第五轮：自定义模型价格覆盖（默认空表；未收录模型成本按 0，不臆造）。
    pricing: { modelOverrides: {} },
    prompts: { items: [] },
    presets: { items: [] },
    sync: { e2eeEnabled: false, algorithm: "aes-256-gcm", endpoint: null },
    remoteReadonly: { enabled: false, pairingCode: null },
    riskTags: { tags: [] },
  };
}
export let demoV4PoliciesState: V4Policies | null = null;

function hydrateV4Policies(): V4Policies | null {
  const stored = demoPersistGet<unknown>(DEMO_PERSIST_KEYS.v4Policies, null);
  if (stored && typeof stored === "object" && !Array.isArray(stored)) return stored as V4Policies;
  return null;
}

export function demoV4Policies(): V4Policies {
  if (!demoV4PoliciesState) demoV4PoliciesState = hydrateV4Policies() ?? demoV4PoliciesDefault();
  return demoV4PoliciesState;
}

/** 测试专用：清空内存态与持久化 key（不经过 barrel，仅 vitest 直接 import）。 */
export function __resetDemoPoliciesStore(): void {
  demoV4PoliciesState = null;
  demoPersistRemove(DEMO_PERSIST_KEYS.v4Policies);
}

export function demoSaveV4Policies(input: unknown): V4Policies {
  const base = demoV4PoliciesDefault();
  const root = input && typeof input === "object" && !Array.isArray(input) ? (input as Partial<V4Policies>) : {};
  const pick = <K extends keyof V4Policies>(key: K, fallback: V4Policies[K]): V4Policies[K] => {
    const value = root[key];
    return value && typeof value === "object" && !Array.isArray(value) ? (value as V4Policies[K]) : fallback;
  };
  demoV4PoliciesState = {
    schemaVersion: 1,
    // 第四轮：forecast 段随 save 整体覆盖保留（缺省回退默认 { billingCycleStartDay: 1 }）。
    forecast: pick("forecast", base.forecast),
    routing: pick("routing", base.routing),
    automation: pick("automation", base.automation),
    privacy: pick("privacy", base.privacy),
    ui: pick("ui", base.ui),
    agentPlugins: pick("agentPlugins", base.agentPlugins),
    config: pick("config", base.config),
    // A5/A9：save 整体覆盖时保留新段（缺省回退默认空/关），保证 get/save 回读一致。
    subscriptions: pick("subscriptions", base.subscriptions),
    finance: pick("finance", base.finance),
    pricing: pick("pricing", base.pricing),
    prompts: pick("prompts", base.prompts),
    presets: pick("presets", base.presets),
    sync: pick("sync", base.sync),
    remoteReadonly: pick("remoteReadonly", base.remoteReadonly),
    riskTags: pick("riskTags", base.riskTags),
  };
  demoPersistSet(DEMO_PERSIST_KEYS.v4Policies, demoV4PoliciesState);
  return demoV4PoliciesState;
}

/* ── 第五/六轮：refresh_fx_rates demo 确定性 fixture（不发真实网络）。
   以 CNY 为基准的 canonical 表（1 外币 = 若干 CNY）；其它 base 由交叉汇率除法派生，
   保证同一币对在 CNY / USD 两 base 表间自洽（派生保留 6 位小数，误差 ≤1e-6）。
   未知 base 回落 CNY 表；与真实后端一致丢弃 base 自身键。fetchedAt/fxFetchedAt 固定为
   契约时间，fxSource="demo.fixture"；写回 demo policies 内存态并持久化，响应带 demoFixture:true。 */
export const DEMO_FX_RATES_FIXTURE: Record<string, number> = {
  USD: 7.18,
  EUR: 7.8,
  JPY: 0.047,
  HKD: 0.92,
};
export const DEMO_FX_FETCHED_AT = "2026-12-20T00:00:00Z";
export const DEMO_FX_SOURCE = "demo.fixture";

/** CNY 基准 canonical 表（含 CNY 自身=1，仅用于派生，不直接作为 fxRates 输出）。 */
const DEMO_FX_CANONICAL_CNY: Record<string, number> = { CNY: 1, ...DEMO_FX_RATES_FIXTURE };

function round6(value: number): number {
  return Math.round(value * 1e6) / 1e6;
}

/** 按 baseCurrency 生成「1 外币 = X base」确定性表；未知 base 回落 CNY 表；不含 base 自身。 */
export function demoFxRatesForBase(baseCurrency: string | undefined | null): Record<string, number> {
  const base = (baseCurrency || "CNY").toUpperCase();
  const canonicalBase = DEMO_FX_CANONICAL_CNY[base];
  if (!canonicalBase) {
    // 未知 base：回落 CNY 基准的外币表（不含 CNY 自身）。
    return { ...DEMO_FX_RATES_FIXTURE };
  }
  const out: Record<string, number> = {};
  for (const [code, cny] of Object.entries(DEMO_FX_CANONICAL_CNY)) {
    if (code === base) continue; // 与后端 parse_fx_refresh_response 一致：丢弃 base 自身。
    out[code] = round6(cny / canonicalBase);
  }
  return out;
}

export function demoRefreshFxRates(): { ok: true; policies: V4Policies; demoFixture: true } {
  const state = demoV4Policies();
  const base = (state.finance.baseCurrency || "CNY").toUpperCase();
  const fxRates = demoFxRatesForBase(base);
  state.finance = {
    ...state.finance,
    baseCurrency: base,
    fxRates,
    fetchedAt: DEMO_FX_FETCHED_AT,
    fxFetchedAt: DEMO_FX_FETCHED_AT,
    fxSource: DEMO_FX_SOURCE,
  };
  demoPersistSet(DEMO_PERSIST_KEYS.v4Policies, state);
  const policies = JSON.parse(JSON.stringify(state)) as V4Policies;
  return { ok: true, policies, demoFixture: true };
}

/* ── 统一网关（demo 只读）：与后端 `UnifiedGatewaySnapshot` / `UnifiedGatewayPoolOverview` /
   `UnifiedApiKeyView` / `UnifiedModelsPreview` 同形；命名空间取原型 v6 的 5 个。
   没有这几条 mock 时，demo 切到「统一网关」只会看到「统一网关配置读取失败」。 */
