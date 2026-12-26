// magpie「供应商（Provider）」移植：供应商台账 + 内置预设 + 连通性 / 模型抓取。
//
// 命令名与 `src/lib/api/client.ts` 的 ROUTES 一一对应；`payload` 包装约定见
// `src/lib/api/usage-stats.ts` 文件头。
import { call, isWebui } from "./client";

export type ProviderApiFormat =
  | "anthropic"
  | "openai-chat"
  | "openai-responses"
  | "gemini"
  | string;

/**
 * D4 多协议槽位（对齐 core `ProtocolSlot` / magpie provider.go:109-118）。
 * Chat Completions 是顶层主槽位（baseUrl/apiKey/apiFormat）；其余协议以 slots 保存。
 * 所有字段可选，旧 demo 夹具 / 旧台账反序列化不受影响。
 */
export interface ProviderProtocolSlot {
  baseUrl?: string | null;
  modelsUrl?: string | null;
  /** 槽位独立 Key；缺省回退供应商主 apiKey。 */
  apiKey?: string | null;
  params?: Record<string, string> | null;
}

/** D4 模型目录过滤 / 映射（对齐 core `ModelFilterConfig`）。 */
export interface ProviderModelFilterConfig {
  /** 白名单通配（`*`/`?`，大小写不敏感）；非空时模型须命中至少一条。 */
  include?: string[];
  /** 黑名单通配；命中即剔除。 */
  exclude?: string[];
  /** 上游模型 id → 展示/别名 id 精确映射。 */
  mappings?: Record<string, string>;
}

/**
 * P3（docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md §5.5）供应商原地扩展：
 * 9 个可选子对象 + `keys[]` 扩字段。字段名与 core `ProviderRecord`（camelCase）逐项对齐；
 * 全部可选，旧 `providers.json` / 旧 demo 夹具零迁移。
 * 字段语义与生效阶段见 `capabilities.generated.ts`（由 Rust capability manifest 生成）。
 */
export interface ProviderKeyCaps {
  maxConcurrency?: number;
  maxRpm?: number;
  dailyAmount?: number;
  monthlyAmount?: number;
}

export interface ProviderKeyRecord {
  apiKey: string;
  weight?: number;
  enabled?: boolean;
  /** P3 扩字段（全部可选）。 */
  id?: string;
  name?: string;
  protocol?: string;
  plan?: string;
  models?: string[];
  proxy?: string;
  caps?: ProviderKeyCaps;
  spendCap?: number;
}

export interface ProviderMeta {
  website?: string;
  keysUrl?: string;
  iconFrom?: string;
  hidden?: boolean;
  gave?: string[];
}

export interface ProviderCatalog {
  listOff?: boolean;
  unlisted?: string[];
  picked?: string[];
  delisted?: string[];
  refreshEverySec?: number;
  freeOnly?: boolean;
  bestInFamily?: boolean;
  contexts?: Record<string, number>;
  families?: Record<string, string>;
  aliases?: Record<string, string>;
  effortOverrides?: Record<string, string>;
  priceOverrides?: Record<string, number>;
}

export interface ProviderFailover {
  fallback?: string[];
  sink?: string;
  useFirst?: boolean;
  noStandIn?: boolean;
  affinityTtlMs?: number;
  patienceMs?: number;
  firstTokenTimeoutMs?: number;
}

export interface ProviderLimits {
  maxConcurrency?: number;
  maxAccounts?: number;
  accountConcurrency?: number;
  queueLimit?: number;
  queueWaitMs?: number;
  maxRpm?: number;
  maxSessions?: number;
  maxImages?: number;
  quotaRestSec?: number;
  quotaResetAt?: number;
  restCap?: number;
  limitRestOff?: boolean;
}

export interface ProviderBalanceProbe {
  url?: string;
  path?: string;
  method?: string;
  token?: string;
  auth?: string;
  keyOwnBalances?: boolean;
}

export interface ProviderQuotaAlert {
  atPct: number;
  channel?: string;
  enabled?: boolean;
}

export interface ProviderQuota {
  balanceProbe?: ProviderBalanceProbe;
  budget?: number;
  keySpendCaps?: Record<string, number>;
  alerts?: ProviderQuotaAlert[];
  warmupDaily?: boolean;
  checkin?: boolean;
}

export interface ProviderRateWindow {
  start: string;
  end: string;
  rate: number;
}

export interface ProviderPricing {
  priceRate?: number;
  countFree?: boolean;
  billing?: string;
  rateWindows?: ProviderRateWindow[];
  /** P6：充值倍率（>0 且拿到 key_ref 时 `topUpRate × keyRateFactors[key]` 参与成本倍率）。 */
  topUpRate?: number;
  /** P6：按 key_ref（小写）指定的固定成本倍率（优先级最高）。 */
  keyPriceRates?: Record<string, number>;
  /** P6：按 key_ref（小写）指定的费率因子（与 topUpRate 相乘，缺省 1）。 */
  keyRateFactors?: Record<string, number>;
  /** P6：按请求 API（chat/responses/anthropic/gemini）指定的成本倍率。 */
  endpointPriceRates?: Record<string, number>;
}

export interface ProviderRequest {
  extraBody?: Record<string, unknown>;
  replyHeaders?: Record<string, string>;
  passHeaders?: string[];
  passErrors?: boolean;
  streamOff?: boolean;
  searches?: boolean;
  codexAsSent?: boolean;
  flex?: boolean;
  promptAsWritten?: boolean;
  additionalTools?: unknown[];
  nativeCompaction?: boolean;
  pinUpstream?: boolean;
  imageFilesOff?: boolean;
  unredacted?: boolean;
}

export interface ProviderTransport {
  proxy?: string;
  insecureTls?: boolean;
  http1?: boolean;
  clientCert?: string;
  clientKey?: string;
  serverCa?: string;
  serverPin?: string;
  /** P6：host → 地址列表（`IP[:port]` 或 `dns:<name>`；仅无显式代理时生效）。 */
  resolve?: Record<string, string[]>;
  /** P6：备用根 URL 列表（主 base 连接失败时按序替换前缀回退）。 */
  addresses?: string[];
}

export interface ProviderAccountPool {
  agentId?: string;
  scopes?: string[];
  accountIds?: string[];
  accountCaps?: Record<string, number>;
  windowCaps?: Record<string, number>;
  amounts?: Record<string, number>;
  accountModels?: Record<string, string[]>;
  accountProxies?: Record<string, string>;
  autoSwitch?: boolean;
  keepLogin?: boolean;
}

/** `ProviderRecord::resolve()` 的生效预览（列表 / 保存响应随记录以 `resolved` 下发）。 */
export interface ResolvedProvider {
  limits: {
    maxConcurrency: number;
    maxRpm: number;
    accountConcurrency: number;
    accountMaxRpm: number;
    queueWaitMs: number;
    stickyTtlMs: number;
    firstTokenTimeoutMs?: number | null;
    maxAccounts?: number;
    queueLimit?: number;
    maxSessions?: number;
    maxImages?: number;
    quotaRestSec?: number;
    quotaResetAt?: number;
    restCap?: number;
    limitRestOff: boolean;
    /** 被供应商覆盖的字段名（其余继承全局）。 */
    overridden: string[];
  };
  failover: {
    fallback: string[];
    sink?: string | null;
    useFirst: boolean;
    noStandIn: boolean;
    affinityTtlMs: number;
    patienceMs?: number | null;
    firstTokenTimeoutMs?: number | null;
  };
  catalog: {
    listOff: boolean;
    models: string[];
    unlisted: string[];
    picked: string[];
    delisted: string[];
    freeOnly: boolean;
    bestInFamily: boolean;
    aliases: Record<string, string>;
    contexts: Record<string, number>;
    families: Record<string, string>;
    effortOverrides: Record<string, string>;
    priceOverrides: Record<string, number>;
  };
  proxy?: string | null;
  renameChain: string[];
  accountPoolAgentId?: string | null;
}

/** D4 真实 SSE 流检查结果（对齐 core `StreamProbeOutcome`）。 */
export interface StreamProbeResult {
  ok: boolean;
  status?: number | null;
  latencyMs: number;
  message: string;
  /** 响应是否为 SSE（content-type 或首个 data: 事件）。 */
  sse: boolean;
  firstEvent?: string | null;
  model?: string | null;
}

export interface GatewayProvider {
  id: string;
  name: string;
  baseUrl: string;
  /** 保存时明文提交；列表返回时可脱敏（由后端决定） */
  apiKey: string;
  apiFormat: ProviderApiFormat;
  models: string[];
  presetId?: string;
  enabled: boolean;
  notes?: string;
  createdAt?: number;
  updatedAt?: number;
  /** 后端 test() 成功后写回并随 list 返回的最近一次连接测试时间（camelCase，ISO 字符串）；缺失时 UI 回退「未测试」。 */
  lastTestedAt?: string | null;
  /** A2：专用网关端口（camelCase，serde 线上为 number|null；TS 放宽 number|string 以兼容
   *  src/v4 `ProviderExtendedRecord` 的防御性投影声明，避免接口继承冲突）。 */
  dedicatedPort?: number | string | null;
  /** B2 运行时投影：专用端口进程状态（list_providers 经 dedicated_port::project_status 注入；仅运行时存在）。 */
  dedicatedStatus?: { running: boolean; error?: string };
  /** O5：显式模型列表 URL（camelCase；null/缺省 = 按 baseUrl 自动推导候选）。 */
  modelsUrl?: string | null;
  /** O6：自定义 Logo 内联 PNG data URI（`data:image/png;base64,…`；null/缺省 = 确定性品牌瓦片）。 */
  logoDataUrl?: string | null;
  /** O5：自定义 User-Agent（null/空串 = 内置默认 UA；≤512 字符且为合法 HTTP 头值）。 */
  userAgent?: string | null;
  /** O5：自定义请求头 name→value（null/空对象 = 不附加；≤64 条、名 ≤256B、值 ≤16KB）。 */
  requestHeaders?: Record<string, string> | null;
  /** O5：是否保留图片/视频/向量等非聊天模型；null/false = 抓取时按 endpoint 类型过滤。 */
  includeNonChatModels?: boolean | null;
  /** D4：多协议槽位（responses/anthropic/gemini）；null/缺省 = 仅主 Chat 槽位。 */
  slots?: Record<string, ProviderProtocolSlot> | null;
  /** D4：供应商级代理（http/https/socks5/socks5h）；仅作用于模型拉取/探测/SSE 流检查。 */
  proxyUrl?: string | null;
  /** D4：单模型代理台账（模型 id/通配 → 代理 URL 或 direct/global）；core 校验，relay 执行待 gateway 域接线。 */
  modelProxies?: Record<string, string> | null;
  /** D4：模型目录 include/exclude 通配 + 精确映射；null/缺省 = 不过滤。 */
  modelFilters?: ProviderModelFilterConfig | null;
  /** P5+ Key 池路由策略（camelCase `routing`）；null/空串 = 默认权重轮转。 */
  routing?: string | null;
  /** P3：改名史（旧 id 链；与 `meta.gave` 合并解析）。 */
  was?: string[];
  /** P5：多 Key 池（原地扩字段，见 `ProviderKeyRecord`）；null = 清空。 */
  keys?: ProviderKeyRecord[] | null;
  /** P3：9 个能力域子对象（全部可选；原地扩展，无 `*V2`）。 */
  meta?: ProviderMeta | null;
  catalog?: ProviderCatalog | null;
  failover?: ProviderFailover | null;
  limits?: ProviderLimits | null;
  quota?: ProviderQuota | null;
  pricing?: ProviderPricing | null;
  request?: ProviderRequest | null;
  transport?: ProviderTransport | null;
  accountPool?: ProviderAccountPool | null;
  /** P3 只读投影：`ProviderRecord::resolve()` 的生效预览（后端 list / save 附带，前端只读不提交）。 */
  resolved?: ResolvedProvider | null;
  /** P4：与内置保留命名空间冲突（后端下发；前端缺省再按保留字本地复核）。 */
  conflict?: boolean;
}

/** O6「我的图标」库条目（core `custom_icons.json`；data 为内联 PNG data URI）。 */
export interface CustomIconRecord {
  id: string;
  name: string;
  data: string;
  createdAt?: number;
}

export interface CustomIconListResult {
  icons: CustomIconRecord[];
  /** webui 早退标记（桌面端正常返回时缺省）。 */
  unsupported?: boolean;
  message?: string;
}

export interface CustomIconUpsertResult {
  /** 桌面端成功时返回保存后的条目；webui 早退时缺省。 */
  icon?: CustomIconRecord;
  /** true = 同 data 已在库中（去重，未新增）。 */
  existed?: boolean;
  /** true = 按 id 更新了既有条目。 */
  updated?: boolean;
  unsupported?: boolean;
  message?: string;
}

export interface CustomIconDeleteResult {
  ok: boolean;
  unsupported?: boolean;
  message?: string;
}

export interface GatewayProviderPreset {
  id: string;
  name: string;
  baseUrl: string;
  apiFormat: ProviderApiFormat;
  defaultModels?: string[];
  category?: string;
}

/**
 * 平台投影模型的结构化信息（v17.2 方案 A：网关 `platform_projection` 富化下发）。
 * 仅包含预览项真实存在的字段；无档位数据时该模型只有 `id`。
 * `reasoningEfforts` 保持网关原值（WB 预览为 `string[]`，如 `["low","high"]`），
 * 前端在提交链路经 `normalizeReasoningEfforts` 归一为 dsh 形状，不在此臆造。
 */
export interface PlatformModelInfo {
  id: string;
  name?: string;
  /** 思考档位原值：string[] / 对象映射 / false；缺省 = 平台未下发档位。 */
  reasoningEfforts?: unknown;
  defaultEffort?: string;
  effortsSource?: string;
  contextWindow?: number;
  maxTokens?: number;
  input?: string[];
}

/**
 * §13.2 平台订阅账号池的**只读投影**（后端 `providers::list` 合成，不落 providers.json）。
 * 字段与 core `platform_projection_json` 对齐；前端 `extractPlatformProjections`
 * 对 `accountCount/accounts` 等别名做了防御性归一化。
 *
 * `models` 兼容两种线上形态：旧版字符串数组（裸 id）与新版对象数组（`PlatformModelInfo`）；
 * `modelInfos` 为提取层归一后的结构化清单（字符串条目归一为 `{ id }`），供绑定页档位 UI 消费。
 */
export interface PlatformProviderProjection {
  id: string;
  name: string;
  kind?: "platform" | string;
  readOnly?: boolean;
  source?: string;
  platform?: string;
  platformKey?: string;
  namespace?: string;
  region?: string;
  enabled?: boolean;
  accountCount?: number;
  usableAccountCount?: number;
  models?: Array<string | PlatformModelInfo>;
  modelInfos?: PlatformModelInfo[];
  baseUrl?: string;
}

export interface GatewayProvidersPayload {
  providers: GatewayProvider[];
  presets: GatewayProviderPreset[];
  /** §13.2 平台订阅账号只读投影（wb-cn / trae-cn / qoder-cn / doubao …）。 */
  platformProviders?: PlatformProviderProjection[];
}

export interface ProviderTestResult {
  ok: boolean;
  status?: number;
  latencyMs: number;
  message: string;
  models?: string[];
}

export interface ProviderModelsResult {
  ok: boolean;
  models: string[];
  message?: string;
}

/** O1 单端点测速结果（对齐 core `SpeedtestEndpointResult`）。 */
export interface SpeedtestEndpointResult {
  url: string;
  latencyMs?: number | null;
  status?: number | null;
  error?: string | null;
}

export interface SpeedtestResult {
  ok: boolean;
  results: SpeedtestEndpointResult[];
  /** webui 无 server 路由时 wrapper 早退的降级标记（未发 IPC/HTTP）。 */
  unsupported?: boolean;
  message?: string;
}

/** O2 纯可达性探活结果（对齐 core `ReachabilityResult`）。 */
export interface ReachabilityResult {
  /** operational / degraded / failed */
  status: string;
  success: boolean;
  message: string;
  responseTimeMs?: number | null;
  httpStatus?: number | null;
  /** timeout / connect / network / invalid / runtime / unsupported */
  errorKind?: string | null;
  retryCount?: number;
  /** webui 无 server 路由时 wrapper 早退的降级标记。 */
  unsupported?: boolean;
}

export function listGatewayProviders() {
  return call<GatewayProvidersPayload>("gateway_providers_list", { payload: {} });
}

export function saveGatewayProvider(provider: Partial<GatewayProvider>) {
  return call<GatewayProvider>("gateway_providers_save", { payload: { provider } });
}

export function deleteGatewayProvider(id: string) {
  return call<{ ok: boolean }>("gateway_providers_delete", { payload: { id } });
}

export function testGatewayProvider(provider: Partial<GatewayProvider>) {
  return call<ProviderTestResult>("gateway_providers_test", { payload: provider });
}

export function fetchGatewayProviderModels(provider: Partial<GatewayProvider>) {
  return call<ProviderModelsResult>("gateway_providers_models", { payload: provider });
}

/** A2 独立端口运行时状态（桌面 Tauri 命令；webui 由 list 投影 dedicatedStatus 承载）。 */
export interface DedicatedPortStatus {
  running: boolean;
  port?: number;
  addr?: string;
  error?: string;
}

/**
 * 桌面端查询各 provider 独立端口状态：{ [providerId]: DedicatedPortStatus }。
 * 桌面专属命令（无 server 路由，已登记 ROUTE_EXEMPT_COMMANDS）：webui 下状态由
 * gateway_providers_list 的 dedicatedStatus 投影承载，故 isWebui() 早退返回 {}，不发 HTTP；
 * demo 桌面态由 call() 的 demo 分支承接 screenshot-demo 的 dedicated_port_status case。
 */
export function getDedicatedPortStatus(): Promise<Record<string, DedicatedPortStatus>> {
  if (isWebui()) return Promise.resolve({});
  return call<Record<string, DedicatedPortStatus>>("dedicated_port_status", {});
}

/**
 * 重启指定 provider 的独立端口。Tauri 命令形参为 `id: String`（桌面 invoke 直接传 { id }），
 * webui 走已登记 ROUTES 的 `POST /api/unified-gateway/providers/dedicated/restart`（body { id }），
 * 双宿主均可达；与 `dedicated_port_status`（桌面专属、无 server 路由、ROUTE_EXEMPT）区分。
 */
export function restartDedicatedPort(id: string) {
  return call<{ ok: boolean; dedicatedStatus?: DedicatedPortStatus; error?: string }>(
    "dedicated_port_restart",
    { id },
  );
}

/**
 * O1 多端点并发测速（桌面 Tauri 命令 `gateway_providers_speedtest`）。
 *
 * 桌面专属、**无 server 路由**（webui 不新增路由：测速是本机网络探测，且 core 同步阻塞
 * 探测经 Tauri spawn_blocking 执行；webui 侧无对应 server handler）。wrapper 内部
 * `isWebui()` 早退返回结构化 `unsupported` 结果，不依赖调用方自律；命令名已登记
 * `scripts/check-api-contract.cjs` 的 `ROUTE_EXEMPT_COMMANDS`（见 V17 报告 SCRIPT_EDITS）。
 */
export function speedtestGatewayProviders(input: {
  urls: string[];
  timeoutSecs?: number;
}): Promise<SpeedtestResult> {
  if (isWebui()) {
    return Promise.resolve({
      ok: false,
      results: [],
      unsupported: true,
      message: "WebUI 暂不支持并发测速，请使用桌面端",
    });
  }
  return call<SpeedtestResult>("gateway_providers_speedtest", { payload: input });
}

/**
 * O2 纯可达性流检查（桌面 Tauri 命令 `gateway_providers_stream_check`）。
 *
 * 语义为「任意 HTTP 状态即可达」的轻量 GET 探活（不发模型请求、不带鉴权）。
 * 与 O1 同为桌面专属、无 server 路由，wrapper 内 `isWebui()` 早退；命令名登记
 * `ROUTE_EXEMPT_COMMANDS`（见 V17 报告 SCRIPT_EDITS）。
 */
export function streamCheckGatewayProvider(input: {
  id?: string;
  baseUrl?: string;
  url?: string;
  timeoutSecs?: number;
}): Promise<ReachabilityResult> {
  if (isWebui()) {
    return Promise.resolve({
      status: "failed",
      success: false,
      message: "WebUI 暂不支持连通探活，请使用桌面端",
      errorKind: "unsupported",
      unsupported: true,
    });
  }
  return call<ReachabilityResult>("gateway_providers_stream_check", { payload: input });
}

/**
 * D4 真实 SSE 流检查（Tauri 命令 `gateway_providers_stream_probe` + webui server 路由
 * `POST /api/gateway/providers/stream-probe`，两端同一 core 函数 `providers::stream_probe`）。
 *
 * 与 O2 `streamCheckGatewayProvider`（纯 GET 可达性、桌面专属）区分：本调用发最小流式
 * POST 并读取首个 `data:` 事件，验证鉴权 / 模型名 / SSE 通路。**不做 isWebui 早退**——
 * server handler 已在 `buddy-switch-server/src/api/providers.rs` 实现；路由由 Organizer
 * 在 `api/mod.rs` 注册、`client.ts` ROUTES 登记后全链路可用。
 */
export function streamProbeGatewayProvider(
  input: Partial<GatewayProvider> & { model?: string },
): Promise<StreamProbeResult> {
  return call<StreamProbeResult>("gateway_providers_stream_probe", { payload: input });
}

/**
 * O6「我的图标」库列表（桌面 Tauri 命令 `gateway_providers_custom_icons_list`；
 * core 读 `custom_icons.json`）。桌面专属、无 server 路由；wrapper 内 `isWebui()` 早退，
 * 命令名已登记 `scripts/check-api-contract.cjs` 的 `ROUTE_EXEMPT_COMMANDS`。
 */
export function listCustomIcons(): Promise<CustomIconListResult> {
  if (isWebui()) {
    return Promise.resolve({
      icons: [],
      unsupported: true,
      message: "WebUI 暂不支持图标库，请使用桌面端",
    });
  }
  return call<CustomIconListResult>("gateway_providers_custom_icons_list", { payload: {} });
}

/**
 * O6 新增 / 更新图标库条目：带 `id` 命中则更新；无 id 时按 data 去重（existed=true），
 * 否则新增到最前；超 64 个由 core 返回 `provider_custom_icons_full`。
 */
export function upsertCustomIcon(input: {
  id?: string;
  name: string;
  data: string;
}): Promise<CustomIconUpsertResult> {
  if (isWebui()) {
    return Promise.resolve({ unsupported: true, message: "WebUI 暂不支持图标库，请使用桌面端" });
  }
  return call<CustomIconUpsertResult>("gateway_providers_custom_icons_upsert", {
    payload: { icon: input },
  });
}

/** O6 删除图标库条目（幂等；不存在返回 `{ ok: false }`）。 */
export function deleteCustomIcon(id: string): Promise<CustomIconDeleteResult> {
  if (isWebui()) {
    return Promise.resolve({
      ok: false,
      unsupported: true,
      message: "WebUI 暂不支持图标库，请使用桌面端",
    });
  }
  return call<CustomIconDeleteResult>("gateway_providers_custom_icons_delete", { payload: { id } });
}

// 波次八 P5 B7 的 6 条配额命令（额度/余额/预算/告警/签到/预热）在独立模块，这里回导保持 @/lib/api/providers 既有入口。
export * from "./providers-quota";
