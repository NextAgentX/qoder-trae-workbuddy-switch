// v4 控制面轻量持久化（S5 残余）：RealRoutingPage / RealAutomationPage /
// RealTrustPage / RealSettingsPage 的规则、中间件、路由组、自动化规则、
// 隐私遮罩、出站策略与 UI 偏好。
//
// 后端落盘 `<store_dir>/v4-policies.json`（单 JSON 对象、整体覆盖写），
// 与 providers.json / notify.json 同一模式。注意：这是控制面配置的真实持久化，
// **不是网关数据面执行引擎**；What-if 仿真在前端基于已保存规则做确定性回放。
//
// 命令名与 `src/lib/api/client.ts` 的 ROUTES、`crates/buddy-switch-server/src/api.rs`
// 的路由、`src-tauri/src/lib.rs` 的 invoke_handler 三方一致（check-api-contract 门禁）。
import { call } from "./client";

/* ── 路由控制面 ─────────────────────────────────────────────────────── */

export interface V4RoutingRule {
  id: string;
  order: number;
  name: string;
  /** 内置硬约束：不可编辑 / 不可关闭（前端仅展示）。 */
  locked?: boolean;
  /** 草稿：需仿真 + fixture 后应用。 */
  draft?: boolean;
  enabled: boolean;
  /** 人类可读条件串（原型白名单字段：protocol/client/platform/scope/tokensGte/…）。 */
  when: string[];
  /** 人类可读动作串。 */
  then: string[];
  /** 命中说明 / 状态文案。 */
  match?: string;
}

export interface V4Middleware {
  id: string;
  name: string;
  hook: string;
  on: boolean;
  /** fail-closed 标记（如隐私遮罩）。 */
  key?: boolean;
  desc: string;
  /** 单中间件超时预算 ms（前端展示 / 估算用）。 */
  timeoutMs?: number;
}

export interface V4RouteGroup {
  id: string;
  name: string;
  enabled: boolean;
  strategy: string;
  members: string[];
}

export interface V4RoutingPolicies {
  rules: V4RoutingRule[];
  middleware: V4Middleware[];
  middlewareOrder: string[];
  middlewareTimeout: Record<string, number>;
  routeGroups: V4RouteGroup[];
}

/* ── 自动化控制面 ─────────────────────────────────────────────────────── */

export interface V4AutoRule {
  id: string;
  name: string;
  on: boolean;
  when: string;
  action: string;
  last?: string;
}

export interface V4AutoRun {
  time: string;
  rule: string;
  result: string;
}

export interface V4AutomationPolicies {
  autoRules: V4AutoRule[];
  autoRuns: V4AutoRun[];
}

/* ── 隐私 / 出站控制面 ───────────────────────────────────────────────── */

export type V4MaskMode = "mask" | "warn" | "block";

export interface V4MaskCustomRule {
  label: string;
  pattern: string;
  mode: "mask" | "block";
}

export interface V4EgressEntry {
  id: string;
  domain: string;
  purpose: string;
  trigger: string;
  status: string;
  suspicious: boolean;
  allowed: boolean;
}

export interface V4PrivacyPolicies {
  maskOn: boolean;
  maskMode: V4MaskMode;
  /** 本地小模型 PII 检测（AstrLink Guard，默认关；开启后自动下载固定 sha256 权重）。 */
  maskModel?: boolean;
  maskCustom: V4MaskCustomRule[];
  /** 本机维护的出站允许策略记录（非实时连接监视；实时状态见 proxy_status）。 */
  egress: V4EgressEntry[];
}

/* ── UI 偏好 ─────────────────────────────────────────────────────────── */

export interface V4UiPolicies {
  /** 紧凑模式：作用于 `#v4-app.compact`（v4.css 已有样式）。 */
  compact: boolean;
}

/* ── Agent 插件开关（后端插件目录之外的 19 个 Agent 的真实持久化） ────── */

export interface V4AgentPluginsPolicies {
  /** agentId → 是否启用；缺省按前端默认（默认启用）。 */
  enabled: Record<string, boolean>;
}

/* ── 项目配置（`.buddy/profile.json` 语义的 v4 控制面持久化） ──────────── */

export interface V4ConfigProject {
  id: string;
  name: string;
  path: string;
  /** profile.json 文本（前端校验 JSON 后再落盘）。 */
  profile: string;
  /** profile.local.json 个人覆写文本。 */
  overlay: string;
}

export interface V4ConfigPolicies {
  /** 空串表示未绑定项目。 */
  activeProject: string;
  projects: V4ConfigProject[];
}

/* ── A5 订阅台账（v4 控制面持久化；默认空 items，不造假） ──────────── */

export interface V4SubscriptionItem {
  id: string;
  name: string;
  provider: string;
  plan: string;
  monthlyCost: number;
  currency: string;
  quotaUsd: number | null;
  startDate: string | null;
  renewDay: number | null;
  /** 第五轮：计费周期（缺省不填 = 仅展示台账，不参与账期锚点）；yearly 用 startDate 的月份做周年锚点。
   *  第六轮：新增 quarterly（按季 3 个月）与 custom（每 cycleDays 天）。 */
  billingCycle?: "monthly" | "quarterly" | "yearly" | "custom" | null;
  /** 第六轮：首次扣费日 YYYY-MM-DD（可选；填写后优先于 renewDay/startDate 作为账期锚点起算日）。 */
  anchorDate?: string | null;
  /** 第六轮：billingCycle=custom 时的周期天数（1..=366；需配合 anchorDate）。 */
  cycleDays?: number | null;
  note: string;
  enabled: boolean;
}

export interface V4SubscriptionsPolicies {
  items: V4SubscriptionItem[];
}

/* ── A9 新段：提示词 / 预设 / 同步 / 远程只读 / 风险标签（默认空/关） ── */

export interface V4PromptItem {
  id: string;
  name: string;
  content: string;
  enabled: boolean;
  /** 投影到哪些 Agent 指令文件（如 ["claude-code","codex"]）；缺省 / 空 = 仅保存在本机策略文件，不写文件。 */
  targets?: string[];
}

/** 一次提示词文件投影的目标文件结果（与 Rust `prompt_files::ProjectedFile` 对齐）。 */
export interface V4PromptProjectedFile {
  targetId: string;
  path: string;
  action: "created" | "updated" | "unchanged" | "cleared";
  promptIds: string[];
  driftBackup: string | null;
}

export interface V4PromptProjectionIssue {
  targetId: string;
  message: string;
}

export interface V4PromptProjectionReport {
  applied: V4PromptProjectedFile[];
  issues: V4PromptProjectionIssue[];
}

export interface V4PromptsPolicies {
  items: V4PromptItem[];
}

export interface V4PresetItem {
  id: string;
  name: string;
  description: string;
  content: string;
  installed: boolean;
}

export interface V4PresetsPolicies {
  items: V4PresetItem[];
}

export interface V4SyncPolicies {
  e2eeEnabled: boolean;
  algorithm: string;
  endpoint: string | null;
}

export interface V4RemoteReadonlyPolicies {
  enabled: boolean;
  pairingCode: string | null;
}

export interface V4RiskTag {
  id: string;
  label: string;
  tone: string;
}

export interface V4RiskTagsPolicies {
  tags: V4RiskTag[];
}

/** B3a：订阅台账多币种汇率（与 Rust `v4_policies.finance` 对齐；默认 CNY / 空汇率表）。 */
export interface V4FinancePolicies {
  baseCurrency: string;
  fxRates: Record<string, number>;
  /** 第五轮：最近一次在线刷新汇率的成功时间（RFC3339 UTC 秒精度）；未刷新过为 null/缺省。 */
  fetchedAt?: string | null;
  /** 第六轮：与 fetchedAt 同值的显式字段（在线刷新成功时一并写入）。 */
  fxFetchedAt?: string | null;
  /** 第六轮：最近一次成功刷新的汇率来源标识（如 "open.er-api.com" / "api.frankfurter.app"）；手工维护为 null。 */
  fxSource?: string | null;
}

/** 第六轮：自定义模型价格阶梯档（输入 tokens 严格大于 aboveInputTokens 时整单按该档计价）。 */
export interface V4ModelPriceTier {
  aboveInputTokens: number;
  inputPer1M: number;
  outputPer1M: number;
  cachedPer1M?: number;
  cacheWritePer1M?: number;
}

/** 第五轮：自定义模型价格覆盖（单位 USD / 百万 tokens；未配置的模型不估算成本、只记 token）。
 *  第六轮：新增可选 cacheWritePer1M（缓存写入价，缺省 0=旧行为）与 tiers 阶梯档。 */
export interface V4ModelPriceOverride {
  inputPer1M: number;
  outputPer1M: number;
  cachedPer1M?: number;
  cacheWritePer1M?: number;
  tiers?: V4ModelPriceTier[];
}

/** 第五轮：v4 控制面自定义模型价格段（与 Rust `v4_policies.pricing.modelOverrides` 对齐）。 */
export interface V4PricingPolicies {
  modelOverrides: Record<string, V4ModelPriceOverride>;
}

/** 第四轮：额度预测账期设置（与 Rust `v4_policies.forecast` 对齐；缺省 / 1 = 自然月）。 */
export interface V4ForecastPolicies {
  /** 账期起始日 1..=28；1 表示自然月（默认）。 */
  billingCycleStartDay?: number;
  /** 第五轮：跟随某条订阅的 renewDay 做账期锚点；null / 缺省 = 不跟随。 */
  followSubscriptionId?: string | null;
}

/* ── 顶层结构（与 Rust `v4_policies::default_policies` 逐段对齐） ──────── */

export interface V4Policies {
  schemaVersion: number;
  routing: V4RoutingPolicies;
  automation: V4AutomationPolicies;
  privacy: V4PrivacyPolicies;
  ui: V4UiPolicies;
  agentPlugins: V4AgentPluginsPolicies;
  config: V4ConfigPolicies;
  /** A5：订阅台账（默认 { items: [] }）。 */
  subscriptions: V4SubscriptionsPolicies;
  /** B3a：多币种汇率（默认 baseCurrency=CNY、fxRates={}）。 */
  finance: V4FinancePolicies;
  /** 第四轮：额度预测账期（可选；缺省按 1 自然月，demo 默认由 B4 补）。 */
  forecast?: V4ForecastPolicies;
  /** 第五轮：自定义模型价格覆盖（可选；缺省为空表 → 未收录模型成本按 0）。 */
  pricing?: V4PricingPolicies;
  /** A9：自定义提示词（默认 { items: [] }）。 */
  prompts: V4PromptsPolicies;
  /** A9：预设（默认 { items: [] }）。 */
  presets: V4PresetsPolicies;
  /** A9：端到端同步（默认关 / aes-256-gcm / endpoint null）。 */
  sync: V4SyncPolicies;
  /** A9：远程只读（默认关 / pairingCode null）。 */
  remoteReadonly: V4RemoteReadonlyPolicies;
  /** A9：风险标签（默认 { tags: [] }）。 */
  riskTags: V4RiskTagsPolicies;
}

export interface GetV4PoliciesResult {
  policies: V4Policies;
}

export interface SaveV4PoliciesResult {
  ok: boolean;
  policies: V4Policies;
  /** 本次保存触发的提示词文件投影结果（仅真实后端返回；demo 缺省）。 */
  projection?: V4PromptProjectionReport;
  /** 仅 demo 固定 fixture 响应带 `demoFixture: true` 标注；真实后端不返回。 */
  demoFixture?: boolean;
}

/** 第五轮：个人覆写层（store_dir/profile.local.json）读写快照。 */
export interface LocalProfileSnapshot {
  /** 后端实际落盘路径（展示用）。 */
  path: string;
  exists: boolean;
  /** 文件存在且是合法 JSON 对象时为 true；损坏文件为 false（不静默覆盖）。 */
  valid: boolean;
  /** 文件原文（不存在时为空串）。 */
  content: string;
}

/** 第六轮：项目级个人覆写层（<项目根>/.buddy/profile.local.json）读写快照。 */
export interface ProjectLocalProfileSnapshot {
  projectId: string;
  /** 项目根目录（已登记 project.path）。 */
  projectRoot: string;
  /** 后端实际落盘路径（<projectRoot>/.buddy/profile.local.json）。 */
  path: string;
  exists: boolean;
  valid: boolean;
  /** 文件原文（不存在时为空串）。 */
  content: string;
}

/** 第六轮：读取项目级个人覆写层（限定在已登记项目根目录内，防路径穿越）。 */
export function getProjectLocalProfile(projectId: string): Promise<ProjectLocalProfileSnapshot> {
  return call<ProjectLocalProfileSnapshot>("get_project_local_profile", { projectId });
}

/** 第六轮：保存项目级个人覆写层（content 必须是 JSON 对象文本；已有损坏文件默认拒绝覆盖，force=true 才覆盖）。 */
export function saveProjectLocalProfile(
  projectId: string,
  content: string,
  opts: { force?: boolean } = {},
): Promise<ProjectLocalProfileSnapshot> {
  // 桌面端 Tauri 签名为单参 `payload: Value`（同 save_local_profile）：实参包一层 payload；
  // webui httpCall 原样把该对象作为 POST body（server 侧按 payload 字段解包）。
  return call<ProjectLocalProfileSnapshot>("save_project_local_profile", {
    payload: { projectId, content, force: opts.force ?? false },
  });
}

/** 读取 v4 控制面配置；后端在缺失 / 损坏时返回默认空结构。 */
export function getV4Policies(): Promise<GetV4PoliciesResult> {
  return call<GetV4PoliciesResult>("get_v4_policies");
}

/** 整体覆盖保存 v4 控制面配置；返回后端归一化后的回读值。 */
export function saveV4Policies(policies: V4Policies): Promise<SaveV4PoliciesResult> {
  return call<SaveV4PoliciesResult>("save_v4_policies", { policies });
}

/** 第五轮：在线刷新汇率（GET 公开汇率 API → 写回 policies.finance.fxRates + fetchedAt；失败不覆盖已有手工值）。 */
export function refreshFxRates(): Promise<SaveV4PoliciesResult> {
  return call<SaveV4PoliciesResult>("refresh_fx_rates");
}

/** 第五轮：读取个人覆写层（store_dir/profile.local.json）。 */
export function getLocalProfile(): Promise<LocalProfileSnapshot> {
  return call<LocalProfileSnapshot>("get_local_profile");
}

/** 第五轮：保存个人覆写层（content 必须是 JSON 对象文本；已有文件损坏时默认拒绝覆盖，force=true 才覆盖）。 */
export function saveLocalProfile(
  content: string,
  opts: { force?: boolean } = {},
): Promise<LocalProfileSnapshot> {
  // 桌面端 Tauri 签名为单参 `payload: Value`（src-tauri/src/commands/policy.rs），
  // 与 agent-bindings/providers/usage-stats 一致：实参包一层 payload；
  // webui httpCall 原样把该对象作为 POST body（server 侧按 payload 字段取）。
  return call<LocalProfileSnapshot>("save_local_profile", {
    payload: { content, force: opts.force ?? false },
  });
}

/** 前端兜底默认结构（与后端 default_policies 同形；仅在首帧 / 异常时使用）。 */
export function emptyV4Policies(): V4Policies {
  return {
    schemaVersion: 1,
    routing: {
      rules: [],
      middleware: [],
      middlewareOrder: [],
      middlewareTimeout: {},
      routeGroups: [],
    },
    automation: { autoRules: [], autoRuns: [] },
    privacy: { maskOn: true, maskMode: "mask", maskModel: false, maskCustom: [], egress: [] },
    ui: { compact: false },
    agentPlugins: { enabled: {} },
    config: { activeProject: "", projects: [] },
    // A5/A9：新段默认空 / 关（与后端 default_policies 一致，不造假种子）。
    subscriptions: { items: [] },
    finance: { baseCurrency: "CNY", fxRates: {}, fetchedAt: null, fxFetchedAt: null, fxSource: null },
    forecast: { billingCycleStartDay: 1, followSubscriptionId: null },
    pricing: { modelOverrides: {} },
    prompts: { items: [] },
    presets: { items: [] },
    sync: { e2eeEnabled: false, algorithm: "aes-256-gcm", endpoint: null },
    remoteReadonly: { enabled: false, pairingCode: null },
    riskTags: { tags: [] },
  };
}
