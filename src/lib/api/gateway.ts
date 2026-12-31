// WS-5：本文件由 src/lib/api.ts 按域机械拆分（gateway）。函数体/签名/运行行为保持不变；
// 共享基础设施见 ./client.ts，对外统一由 src/lib/api.ts barrel 重导出。

import { normalizeRiskControlSettings } from "@/lib/risk-controls";
import type { AccountStrategy, AccountStrategyMap, ApiKeyRecord, CatalogSnapshot, CreateApiKeyResult, ModelProbeJob, ModelProbeLedger, GatewayConfig, RiskControlSettings, GatewayLogEntry, GatewayStatus, GatewayTokenTrend, GatewayUsageDim, GatewayUsageRecon, ProxyStatus, Region, FallbackPreview, FallbackStats, ModelFallbackView, RouteDecisionRecord, ScopeFallbackConfig, SwitchConfig } from "../types";
import type { RouteMetrics } from "../route-metrics";
import { type Scope } from "../scope";
import { type BudgetWindowLimit, type GatewayPoolExclusionItem, type KeyPolicy, type KeyUsageSnapshot, call } from "./client";



/**
 * 网关**逐日**用量趋势（只读 `token_daily` 的 90 天落库历史；不扫盘、不触发记录）。
 *
 * ⚠️ `days` **只含落库过的日子**（App 运行过 + 后台周期记录在跑）⇒ **缺日 = 未记录，
 * 不是 0**。`region: "all"`（合并作用域）时由前端分两区各取一次再求和
 * （与 `mergeSources` 同哲学；后端命令是单 region 的）。
 */
export function getGatewayTokenTrend(region?: Region): Promise<GatewayTokenTrend> {
  const args: Record<string, unknown> = {};
  if (region) args.region = region;
  return call<GatewayTokenTrend>(
    "get_gateway_token_trend",
    Object.keys(args).length > 0 ? args : undefined,
  );
}


/**
 * 网关**三维度**逐日历史（模型 / 账号 / 端点）—— 用量页「账本」视图的数据源。
 *
 * 三条维度由同一次聚合产出、共用同一水位线 ⇒「按模型合计 = 按账号合计 = 按端点合计 = 网关卡」。
 * ⚠️ 只读：不扫盘、不触发记录；`days` 只含落库日（缺日 = 未记录，不是 0）。
 */
export function getGatewayUsageDim(region?: Region): Promise<GatewayUsageDim> {
  const args: Record<string, unknown> = {};
  if (region) args.region = region;
  return call<GatewayUsageDim>(
    "get_gateway_usage_dim",
    Object.keys(args).length > 0 ? args : undefined,
  );
}


/**
 * 今日**客户端 ↔ 网关对账**（只读、不落盘）。
 *
 * 回答「两本账重叠多少」：`matched` 条能在两边对上，`estimate = 客户端 + 网关 − 重叠`。
 * ⚠️ 只覆盖**今日**（网关日志是环形窗口，更早的请求已滚出去）。
 */
export function getUsageReconcile(region?: Region): Promise<GatewayUsageRecon> {
  const args: Record<string, unknown> = {};
  if (region) args.region = region;
  return call<GatewayUsageRecon>(
    "get_usage_reconcile",
    Object.keys(args).length > 0 ? args : undefined,
  );
}


/** 读取账号切换与账号列表展示配置（全局单份）。 */
export function getSwitchConfig(): Promise<SwitchConfig> {
  return call("get_switch_config");
}


export function saveSwitchConfig(config: SwitchConfig): Promise<SwitchConfig> {
  return call("save_switch_config", {
    config: config as unknown as Record<string, unknown>,
  });
}


/** 切换进度（webui 轮询用；桌面端走事件，此函数无副作用）。 */
export function switchProgress(): Promise<{ running: boolean; progress: string | null }> {
  return call("switch_progress");
}


// ---------------------------------------------------------------------------
// API 网关（对照架构设计 A-3.7）
// ---------------------------------------------------------------------------

export function getGatewayConfig(): Promise<GatewayConfig> {
  return call("get_gateway_config");
}


export async function getRiskControlSettings(): Promise<RiskControlSettings> {
  const raw = await call<Record<string, unknown>>("get_risk_control_settings");
  return normalizeRiskControlSettings(raw.settings ?? raw);
}


export function saveRiskControlSettings(settings: RiskControlSettings): Promise<RiskControlSettings> {
  return call("save_risk_control_settings", { settings });
}


export async function saveGatewayConfig(config: GatewayConfig): Promise<GatewayConfig> {
  const raw = await call<Record<string, unknown>>("save_gateway_config", {
    config: config as unknown as Record<string, unknown>,
  });
  /* 命令面回的是 `{ ok, config, running, addr }`（桌面与 web 同形）。
     ★ 以前直接把整包喂给 `normalizeGatewayConfig` ⇒ 读不到字段、全部回落默认值，
     表现为「保存后开关又弹回默认」（如 `max_context` 的默认 true）。 */
  const inner = raw?.config;
  if (inner && typeof inner === "object") return inner as GatewayConfig;
  /* 兼容异常形状：万一宿主没带 `config`，以**提交值**为准，绝不回落到默认配置
     （否则会出现「保存成功但开关被重置」这种假故障）。 */
  return (raw && "enabled" in raw ? raw : config) as GatewayConfig;
}


export function gatewayStatus(): Promise<GatewayStatus> {
  return call("gateway_status");
}

/** 单个网关宿主的运行快照（P3 单网关内核）。 */
export interface GatewayRuntimeHost {
  /** wb / trae / qoder / unified */
  namespace: string;
  running: boolean;
  addr: string | null;
}

export interface GatewayRuntimeStatus {
  hosts: GatewayRuntimeHost[];
}

/** 四网关宿主运行状态（桌面命令与 webui `/api/gateway/runtime-status` 同形）。 */
export function gatewayRuntimeStatus(): Promise<GatewayRuntimeStatus> {
  return call("gateway_runtime_status");
}


/**
 * P12 · C 路（base URL 重定向）的**只读状态**（含引导信息）。
 *
 * ⚠️ `verified` **恒为 `false`** —— 应用**不校验**代理是否真的生效，只反映本地标记。
 * 前端文案必须如实（不许暗示"已验证生效"，见 `P12-ARCH.md` T04 补充 §①）。
 */
export function proxyStatus(): Promise<ProxyStatus> {
  return call("proxy_status");
}


/** 记下「用户已按引导设置」的本地标记（**不改任何系统设置** —— T02 定的是引导式）。 */
export function proxyEnable(): Promise<ProxyStatus> {
  return call("proxy_enable");
}


/** **一键还原**：清标记（删文件，**不留残留**）。 */
export function proxyDisable(): Promise<ProxyStatus> {
  return call("proxy_disable");
}


export function listApiKeys(): Promise<{ keys: ApiKeyRecord[] }> {
  return call("list_api_keys");
}


/**
 * 创建 WorkBuddy 网关 Key。
 *
 * `customKey` 为空 ⇒ 后端按原规则生成 `sk-wb-<32hex>`；非空 ⇒ **原样使用**用户输入的密钥。
 * 明文只随**本次响应**的 `key` 字段返回，`record.plaintext` 此时为 `null`；用户在面板里
 * 选「保存到本软件」后再调 {@link saveApiKeyPlaintext}，列表才会出现眼睛。
 */
export function createApiKey(
  name: string,
  region: Region,
  customKey?: string | null,
): Promise<CreateApiKeyResult> {
  return call("create_api_key", { name, region, customKey: customKey ?? null });
}


export function revokeApiKey(id: string): Promise<{ ok: boolean }> {
  return call("revoke_api_key", { id });
}


/**
 * ★ 2026-11-04：用户点「保存到本软件」后，把本次创建返回的明文写进台账。
 *
 * 创建时后端**不落盘**明文；这是明文落盘的唯一入口。后端会校验 `sha256(plaintext)`
 * 与记录里的 `hash` 一致，传错值会被拒绝（不会写进一条「眼睛显示的值不能用」的记录）。
 */
export function saveApiKeyPlaintext(id: string, plaintext: string): Promise<{ ok: boolean }> {
  return call("save_api_key_plaintext", { id, plaintext });
}


/* ─────────── 统一网关（第三个产品线 · 跨作用域）───────────
   与 WorkBuddy / Trae 两条线路同形：**读**配置与密钥、**写**配置与密钥。
   字段名与后端 `UnifiedGatewayConfig` 的 snake_case 键一一对应（不做 camelCase 转换）。 */

/** 统一网关配置（`~/.buddy-switch/gateway_unified.json`）。 */
export interface UnifiedGatewayConfigView {
  enabled: boolean;
  bind_addr: string;
  port: number;
  allow_non_loopback: boolean;
  /** 来源 IP 白名单（单 IP / CIDR；空 = 不限制）。非回环来源必须命中。 */
  allow_ips?: string[];
  log_keep: number;
  log_bodies: boolean;
  /**
   * C4：是否在日志里记录会话标识（默认关）。
   * 开启后统一网关的 External / Upstream / Provider 日志带 `sessionId`（只用于按 session 聚合，不记正文）。
   */
  log_session_id?: boolean;
  per_key_rate_limit: number | null;
  max_rotate: number;
  sanitize_fingerprints: boolean;
  /** P3 · Prompt cache 断点注入（默认关；仅 Anthropic 出站协议，最多补 4 个断点）。 */
  cache_injection?: boolean;
  prompt_mode: string;
  prompt_file: string | null;
  sticky_ttl_ms: number;
  max_body_mb: number;
  /** 启用的命名空间 id（后端按命名空间表顺序返回，与文件里的书写顺序无关）。 */
  namespaces: string[];
  /** 裸模型名落到哪个命名空间；`null` = 拒绝裸名（默认）。 */
  default_namespace: string | null;
}


/** 供给源类别（§9.1：平台账号池 / 外部平台 / 上游账本 / 供应商）。 */
export type GatewaySourceKind = "platform" | "external" | "upstream" | "provider";

/** 供给源健康态（与后端 `ready_state` 字面量一致）。 */
export type GatewaySourceReadyState = "ok" | "no_credential" | "needs_reauth" | "conflict";

/**
 * 统一网关供给源条目（§9.1 `/unified/config.sources[]`）。
 * 全部展示字段在后端缺省 / 旧 payload 上都可回落，前端按可选处理。
 */
export interface GatewaySource {
  id: string;
  kind: GatewaySourceKind;
  /** 后端下发的展示文案 key（如 `gateway.namespace.upstream.kimi`）；缺省时前端按 id 回落。 */
  labelKey?: string | null;
  enabled: boolean;
  usable: boolean;
  readyState?: GatewaySourceReadyState | null;
  accountCount?: number;
  protocols?: Array<"chat" | "responses" | "anthropic" | "gemini" | string>;
  modelsCount?: number;
  conflict?: boolean;
}

/** `GET /api/unified-gateway/config` 的响应：配置 + 运行状态 + 命名空间 + 密钥计数。 */
export interface UnifiedGatewaySnapshot {
  config: UnifiedGatewayConfigView;
  /** **实际可用**的命名空间 = 已启用 ∩ 有账号（表顺序）。 */
  namespaces: string[];
  /** 全部在册的命名空间（含**未启用**的扩展层），供「按平台分组勾选」渲染。 */
  allNamespaces: string[];
  /** 每个在册命名空间**此刻的账号数**（0 = 无账号 ⇒ 不列清单、不可授权、不可勾选）。 */
  namespaceAccounts: Record<string, number>;
  running: boolean;
  addr: string | null;
  keys: { total: number; active: number };
  /** §9.1 全供给源分组载荷；旧后端不返回，缺省时前端回退 `namespaces` / `allNamespaces` 渲染。 */
  sources?: GatewaySource[];
}


/** 统一密钥的**脱敏视图**（不含 hash）：`plaintext` 仅在用户选了「保存到本软件」之后才有值。 */
export interface UnifiedApiKeyView {
  id: string;
  name: string;
  prefix: string;
  suffix: string;
  /** 完整明文；旧记录（或改造前创建的 Key）为 `null` ⇒ 列表不渲染眼睛按钮。 */
  plaintext?: string | null;
  /** 该 Key 被授权的命名空间。 */
  namespaces: string[];
  /** 业务转发（`/biz/*path`）用哪个命名空间；`null` ⇒ 该端点返回 400。 */
  bizNamespace: string | null;
  createdAt: number;
  revokedAt: number | null;
  revoked: boolean;
  lastUsedAt: number | null;
  /* ── 策略（issue #76）—— 与另三条产品线同形同义，前端共用一套构件。
     ⚠️ 本视图另有 `namespaces` / `bizNamespace`（**最外层**授权：能访问哪些平台），
     与这里的「账号范围 + 配额」是两个维度。 ── */
  quotaMode?: "unlimited" | "limited";
  quotaLimit?: number;
  quotaUnit?: "token" | "request";
  quotaPeriod?: "none" | "daily" | "weekly" | "monthly";
  scopeMode?: "all" | "selected";
  scopeAccounts?: string[];
  scopeGroups?: string[];
  /** 绑定的接入客户端 id（`claude-code` / `codex` / `opencode` / `dsh`）；`null` ⇒ 通用 Key。 */
  client?: string | null;
  /** 模型方案：`primary` / `backup` / `default`；`null` ⇒ 跟随默认。 */
  modelPlan?: string | null;
  /** 该客户端 Key 可用的模型清单（空 ⇒ 不限制）。 */
  models?: string[];
  /** P5：模式化模型授权（`{sourceId}/{model}` / `{sourceId}/*` / 裸名，支持 `*` 与 `re:` 正则）。 */
  modelPatterns?: string[];
  /** P5：模型别名表（别名 → `{sourceId}/{model}`）。 */
  aliases?: Record<string, string>;
  /** P5：多窗口 / 账号窗口预算。 */
  budgetWindows?: BudgetWindowLimit[];
  /** P3 · 过期时间（Unix 毫秒）；`null` = 永不过期。 */
  expiresAt?: number | null;
  /** P3 · 只读 Key（仅可读状态 / 模型清单，禁止模型调用与业务转发）。 */
  readOnly?: boolean;
  /** P3 · 后端计算的「已过期」标记（`expiresAt <= now`）。 */
  expired?: boolean;
  /** 按 Key 路由（覆盖来源级 `upstream_routing` 的选号策略名）；`null` ⇒ 跟随来源策略。 */
  routing?: string | null;
}


export function getUnifiedGatewayConfig(): Promise<UnifiedGatewaySnapshot> {
  return call("get_unified_gateway_config");
}


/** 一段命名空间的清单来源（**非实时必有原因** —— 契约恒非空）。 */
export interface UnifiedNamespaceCatalog {
  source: string;
  fetched_at: number | null;
  note: string | null;
}


/**
 * `GET /api/unified-gateway/models` 的响应：本入口**已启用**命名空间的清单预览。
 *
 * ★ 与监听端口的 `/v1/models` 不同：**不过滤 API Key 的授权**（管理面看的是「本入口启用了哪些」）。
 * 因此它只在管理面暴露，不能当客户端清单用。
 */
export interface UnifiedModelsPreview {
  object: string;
  data: Array<Record<string, unknown>>;
  namespaces: Record<string, UnifiedNamespaceCatalog>;
}


export function getUnifiedGatewayModels(refresh = false): Promise<UnifiedModelsPreview> {
  // `refresh = true` ⇒ 后端绕过识别缓存重取（WB / Qoder；Trae 直读客户端文件）。
  // 不传时保持 `call` 的零参形态（webui 走裸 GET，不多一个假查询参数）。
  return call("get_unified_gateway_models", refresh ? { refresh: true } : undefined);
}


/**
 * 一条池内账号 —— 三个产品线**共用的池卡形状**（`GatewayPoolAccount`，见 `lib/gateway.ts`）。
 *
 * 字段由各产品线自己的 `status_list` / `accounts_view` 产出，本层**原样透传**：
 * - `credits` 为 `null` = **不可知**（前端渲染「—」；绝不是 0「没额度了」）；
 * - Qoder 的账号行另有 `modelCooldowns`（按模型冷却，与账号级 `cooling` 正交）。
 */
export interface UnifiedPoolAccount {
  uid: string;
  name: string;
  status: string;
  credits: number | null;
  /** 人工禁用（终态，落盘持久化；仅 WorkBuddy 池可由用户置位）。 */
  disabled?: boolean;
  /** 用户显式排除（选号 / 兜底 / 粘性 / 指定全跳过）。 */
  excluded?: boolean;
  /** 账号级冷却中（限流 / 暂停）。 */
  cooling?: boolean;
  /** 凭据已失效（需重新登录 / 刷新令牌；与 `disabled` 分开处置）。 */
  needsRelogin?: boolean;
  /** 排除备注（UI 展示原因）。 */
  excludedNote?: string | null;
  [key: string]: unknown;
}


/**
 * 一个**池**（按 `relay_target_of` 的池标识分组的结果）。
 *
 * ★ 多条命名空间可共用一个池（如 `traework-cn` / `traecode-cn` 复用 `trae-cn` 的区域池）
 * ⇒ 计数与账号行**只出一条**，`namespaces` 列出指向它的已启用段。
 */
export interface UnifiedGatewayPool {
  /** 池标识 —— 作用域字面量（`wb-cn` / `trae-global` / `qoder-cn` …）。 */
  target: string;
  /** 平台稳定标识：`wb` / `trae` / `qoder` / `external`（后端按 target 前缀派生）。 */
  platform?: string;
  /** 指向该池的**已启用**命名空间（命名空间表顺序）。 */
  namespaces: string[];
  /** 五态计数（WB / Trae / Qoder 各自已有的摘要摊平）。 */
  total: number;
  available: number;
  cooling: number;
  disabled: number;
  expired?: number;
  zero_credits?: number;
  /**
   * **凭据已失效（需重新登录）** 的账号数（互斥态，issue #297）。
   *
   * 只由 WB 池产出（Trae / Qoder 没有这个旗标 ⇒ 缺失按 0）。与 `disabled` 分开：
   * 处置是「重新登录那个号」，不是「去池里点启用」。
   */
  needs_relogin?: number;
  total_credits?: number;
  /** Qoder 独有：此刻有模型级冷却的账号数（与账号级 `cooling` 正交）。 */
  model_cooling?: number;
  /**
   * **状态可用、但在途已满**的账号数（**正交计数，已含在 `available` 里**）。
   *
   * 缺了它就会重演「4 个可用，却一个都跑不起来」：账号是好的，只是并发占满。
   * 目前只有 WorkBuddy 池产出（Trae / Qoder 池无在途治理 ⇒ 缺失按 0）。
   */
  in_flight_full?: number;
  accounts: UnifiedPoolAccount[];
}


/** `GET /api/unified-gateway/pool-overview` 的响应：只列**已启用**命名空间指向的池。 */
export interface UnifiedGatewayPoolOverview {
  pools: UnifiedGatewayPool[];
}


/**
 * 账号池总览（**只读投影**：复用三条产品线已有的池状态，不新增选号逻辑）。
 *
 * 统一网关没有自己的池 —— 数据来自各产品线自己的池视图，因此与独立网关页
 * 「账号池」看到的是**同一份**状态。
 */
export function getUnifiedGatewayPoolOverview(): Promise<UnifiedGatewayPoolOverview> {
  return call("unified_gateway_pool_overview");
}

/**
 * 统一网关请求日志：聚合 WB / Trae / Qoder 三个产品日志环（后端只读投影，按 ts 倒序）。
 *
 * 统一入口（57892）的请求经中继写入各产品既有日志环（`keyScope="unified"` 标记来源），
 * 因此 v4 网关页「请求日志」子视图读这一份即可覆盖三平台，**不再只读 WB legacy 环**
 * （`get_gateway_logs` 仍保留给旧总览 / 伴侣组件）。
 */
export function getUnifiedGatewayLogs(): Promise<{ logs: GatewayLogEntry[] }> {
  return call("get_unified_gateway_logs");
}

/** 显式清除上游 / 供应商冷却错误（§5.4）：给 member 清单个成员，只给 sourceId 清整个来源，皆空清全部。 */
export function clearUnifiedGatewayRests(
  sourceId?: string | null,
  member?: string | null,
): Promise<{ ok: boolean; rests: Record<string, unknown> }> {
  return call("clear_unified_gateway_rests", {
    sourceId: sourceId ?? null,
    member: member ?? null,
  });
}


export function saveUnifiedGatewayConfig(
  config: UnifiedGatewayConfigView,
): Promise<{ ok: boolean; config: UnifiedGatewayConfigView; running: boolean; addr: string | null }> {
  return call("save_unified_gateway_config", {
    config: config as unknown as Record<string, unknown>,
  });
}


export function listUnifiedApiKeys(): Promise<{ keys: UnifiedApiKeyView[] }> {
  return call("list_unified_api_keys");
}


/**
 * 创建统一密钥。
 *
 * 明文只随**本次响应**的 `key` 返回（库里此刻只有 `sha256`）；用户在面板里选
 * 「保存到本软件」后才会落盘，之后列表里才带 `plaintext`。自定义密钥与台账里已有记录
 * 撞车时后端拒绝创建（不落盘），错误信息带上占用者的名称。
 *
 * `bizNamespace` 传 `null` 表示该 Key 不做业务转发（调用 `/biz/*` 会被明确拒绝）。
 */
export type UnifiedApiKeyAliases = Record<string, string>;

export function createUnifiedApiKey(
  name: string,
  namespaces: string[],
  bizNamespace: string | null,
  customKey?: string | null,
  client?: string | null,
  modelPlan?: string | null,
  models?: string[],
  modelPatterns?: string[],
  aliases?: UnifiedApiKeyAliases,
  budgetWindows?: BudgetWindowLimit[],
  expiresAt?: number | null,
  readOnly?: boolean,
): Promise<CreateApiKeyResult> {
  return call("create_unified_api_key", {
    name,
    namespaces,
    bizNamespace,
    customKey: customKey ?? null,
    client: client ?? null,
    modelPlan: modelPlan ?? null,
    models: models ?? [],
    modelPatterns: modelPatterns ?? [],
    aliases: aliases ?? {},
    budgetWindows: budgetWindows ?? [],
    expiresAt: expiresAt ?? null,
    readOnly: readOnly ?? false,
  });
}


/**
 * P3 · 更新某把统一 Key 的访问约束（过期时间 / 只读标记）与按 Key 路由策略。
 *
 * 与配额策略、命名空间授权正交：只动 `expiresAt` / `readOnly` / `routing`，不会覆盖其它字段。
 * `routing` 传空串 / `follow` 表示跟随来源策略；省略则保持不变。
 */
export function updateUnifiedApiKeyAccess(
  id: string,
  expiresAt: number | null,
  readOnly: boolean,
  routing?: string,
): Promise<{ ok: boolean }> {
  const payload: Record<string, unknown> = {
    id,
    expiresAt: expiresAt ?? null,
    readOnly,
  };
  if (routing !== undefined) payload.routing = routing;
  return call("update_unified_api_key_access", payload);
}


/**
 * 改绑某把 Key 的接入客户端 / 模型方案 / 模型清单；可选一并替换窗口预算。
 *
 * `budgetWindows` 省略 ⇒ 保持原窗口不动（避免「只改模型」清空限额）；
 * 传数组（含空数组）⇒ 整体替换，后端校验 ≤3 条与周期自洽。
 */
export function updateUnifiedApiKeyClient(
  id: string,
  client: string | null,
  modelPlan: string | null,
  models: string[],
  modelPatterns?: string[],
  aliases?: UnifiedApiKeyAliases,
  budgetWindows?: BudgetWindowLimit[],
): Promise<{ ok: boolean }> {
  const payload: Record<string, unknown> = {
    id,
    client,
    modelPlan,
    models,
    modelPatterns: modelPatterns ?? [],
    aliases: aliases ?? {},
  };
  if (budgetWindows !== undefined) payload.budgetWindows = budgetWindows;
  return call("update_unified_api_key_client", payload);
}


export function revokeUnifiedApiKey(id: string): Promise<{ ok: boolean }> {
  return call("revoke_unified_api_key", { id });
}


/** ★ 2026-11-04：统一网关 —— 用户选「保存到本软件」后落盘明文。 */
export function saveUnifiedApiKeyPlaintext(
  id: string,
  plaintext: string,
): Promise<{ ok: boolean }> {
  return call("save_unified_api_key_plaintext", { id, plaintext });
}


/** ★ issue #76：更新某把统一 Key 的策略（完整策略，非补丁；**不动命名空间授权**）。 */
export function setUnifiedKeyPolicy(id: string, policy: KeyPolicy): Promise<{ ok: boolean }> {
  return call("set_unified_key_policy", { id, policy });
}


/**
 * 更新某把统一 Key 的**命名空间授权**（`namespaces` + 业务转发命名空间）。
 *
 * 与 `setUnifiedKeyPolicy` 分开：那是「能用多少、用哪些账号」，这是「能访问哪些平台」。
 * 校验与创建同一份（空集 / 不在册 / 业务转发非 WB 或不在授权集内 ⇒ 后端报错不落盘）。
 */
export function updateUnifiedApiKeyAuthorization(
  id: string,
  namespaces: string[],
  bizNamespace: string | null,
): Promise<{ ok: boolean }> {
  return call("update_unified_api_key_authorization", {
    id,
    namespaces,
    bizNamespace,
  });
}


/** ★ issue #76：读某把统一 Key 的用量快照。 */
export function unifiedKeyUsage(id: string): Promise<KeyUsageSnapshot> {
  return call("unified_key_usage", { id });
}


/** ★ issue #76：**批量**读统一网关所有 Key 的用量（密钥表每行一列）。 */
export function unifiedKeyUsageAll(): Promise<Record<string, KeyUsageSnapshot>> {
  return call("unified_key_usage_all");
}


/** 撤销吊销 —— **同一把 Key 重新可用**，客户端配置不用改。 */
export function restoreUnifiedApiKey(id: string): Promise<{ ok: boolean }> {
  return call("restore_unified_api_key", { id });
}


/** 物理删除（后端**仅允许删除已吊销**的 Key）。 */
export function deleteUnifiedApiKey(id: string): Promise<{ ok: boolean }> {
  return call("delete_unified_api_key", { id });
}


/** C4 · 单模型价格条目（美元 / 百万 token）；与后端 `PriceEntry` camelCase 对齐。 */
export interface PriceEntryView {
  model: string;
  inputPerMtok: number;
  outputPerMtok: number;
  cachedPerMtok: number;
  free: boolean;
  contextWindow: number | null;
  /** 价格来源标注（`builtin` / `user`），目录变更可视。 */
  source: string;
}


/** 远端价格目录汇总（models.dev 同步结果；只读参考层，不混入可编辑条目）。 */
export interface PriceCatalogSummary {
  count: number;
  source: string;
  syncedAt: string;
}


/** `GET /api/gateway/price-table` 响应：内置 + 用户覆写的全量单价表 + 远端目录汇总。 */
export interface PriceTableView {
  entries: PriceEntryView[];
  catalog?: PriceCatalogSummary;
}


/** 读进程内共享价格表（四条产品线此刻在用的那份；命令面与计费出口同源）。 */
export function getPriceTable(): Promise<PriceTableView> {
  return call("get_price_table");
}


/** 保存价格表：原子落盘 `<home>/price_table.json` + 进程内热更新；同名内置条目被覆写。 */
export function savePriceTable(
  entries: PriceEntryView[],
): Promise<{ ok: boolean; entries: PriceEntryView[]; catalog?: PriceCatalogSummary }> {
  return call("save_price_table", { entries });
}


/** 在线同步 models.dev 公开价格目录；只补充 `price_table.json` 未收录的模型。 */
export function syncPriceCatalog(): Promise<{ ok: boolean; catalog: PriceCatalogSummary }> {
  return call("sync_price_catalog");
}


/* ─────────── 通知中心（定时任务 / 凭据告警 / 供应商额度告警 → Webhook / IM）─────────── */

export type NotifyKind = "generic" | "feishu" | "dingtalk" | "wecom" | "telegram" | "ntfy";


export interface NotifyChannel {
  id: string;
  name: string;
  kind: NotifyKind;
  enabled: boolean;
  url: string;
  secret: string;
  token: string;
  chatId: string;
}


export interface NotifyEvents {
  scheduleResult: boolean;
  credentialAlert: boolean;
  /** 供应商额度告警（`quota.alerts[]` 阈值触发；后端事件名 `quota_alert`，缺省 true）。 */
  quotaAlert: boolean;
}


export interface NotifyConfig {
  version?: number;
  enabled: boolean;
  events: NotifyEvents;
  channels: NotifyChannel[];
}


export interface NotifyChannelSendResult {
  channelId: string;
  channelName: string;
  kind: string;
  ok: boolean;
  status?: number;
  error?: string;
  latencyMs: number;
}


export interface NotifyDispatchOutcome {
  ok: boolean;
  skipped?: boolean;
  reason?: string;
  logId: string;
  results: NotifyChannelSendResult[];
}


export interface NotifyLogEntry {
  id: string;
  at: number;
  event: string;
  title: string;
  body: string;
  ok: boolean;
  results: NotifyChannelSendResult[];
}


export function getNotifyConfig(): Promise<{ config: NotifyConfig }> {
  return call("get_notify_config");
}


export function saveNotifyConfig(
  config: NotifyConfig,
): Promise<{ ok: boolean; config: NotifyConfig }> {
  return call("save_notify_config", { config });
}


export function testNotifyChannel(channel: NotifyChannel): Promise<NotifyDispatchOutcome> {
  return call("test_notify_channel", { channel });
}


export function listNotifyLogs(limit = 50): Promise<{ entries: NotifyLogEntry[] }> {
  return call("list_notify_logs", { limit });
}


/* ─────────── MCP 服务器中心 ─────────── */

export type McpTransport = "stdio" | "http" | "sse";


export interface McpServer {
  id: string;
  name: string;
  description: string;
  transport: McpTransport;
  command: string;
  args: string[];
  env: Record<string, string>;
  url: string;
  headers: Record<string, string>;
  enabled: boolean;
  createdAt?: string;
  updatedAt?: string;
}


export interface McpTargetStatus {
  target: "claude-code" | "codex" | "opencode" | string;
  label: string;
  path: string;
  exists: boolean;
  status: "wired" | "drifted" | "not-wired" | "parse-failed" | string;
  managedIds: string[];
  appliedAt?: string;
  error?: string;
}


export interface McpServersView {
  servers: McpServer[];
  targets: McpTargetStatus[];
}


export interface McpPlanChange {
  serverId: string;
  action: "add" | "update" | "unchanged" | "remove" | string;
  externalConflict: boolean;
}


export interface McpSyncPlan {
  target: string;
  path: string;
  changes: McpPlanChange[];
  warnings: string[];
  parseError?: string;
}


export interface McpApplyResult {
  ok: boolean;
  target: string;
  path: string;
  backup?: string;
  applied: string[];
  removed: string[];
  status: string;
}


export interface McpRestoreResult {
  ok: boolean;
  target: string;
  path: string;
  backup?: string;
  removed: string[];
  status: string;
}


export function getMcpServers(): Promise<McpServersView> {
  return call("get_mcp_servers");
}


export function saveMcpServer(
  server: McpServer,
): Promise<McpServersView & { ok: boolean; server: McpServer }> {
  return call("save_mcp_server", { server });
}


export function deleteMcpServer(id: string): Promise<McpServersView & { ok: boolean }> {
  return call("delete_mcp_server", { id });
}


export function planMcpSync(
  target: string,
  serverIds: string[],
): Promise<{ plan: McpSyncPlan }> {
  return call("plan_mcp_sync", { target, serverIds });
}


export function applyMcpSync(
  target: string,
  serverIds: string[],
): Promise<{ ok: boolean; result: McpApplyResult }> {
  return call("apply_mcp_sync", { target, serverIds });
}


export function restoreMcpSync(
  target: string,
): Promise<{ ok: boolean; result: McpRestoreResult }> {
  return call("restore_mcp_sync", { target });
}


/** 撤销吊销：清 `revoked_at`，Key **重新可用**（未吊销的 Key 会被后端拒绝）。 */
export function restoreApiKey(id: string): Promise<{ ok: boolean }> {
  return call("restore_api_key", { id });
}


export function deleteApiKey(id: string): Promise<{ ok: boolean }> {
  return call("delete_api_key", { id });
}


/** 更新某把 Key 的策略（完整策略，非补丁）。矛盾值由后端收敛到安全的一边。 */
export function setKeyPolicy(id: string, policy: KeyPolicy): Promise<{ ok: boolean }> {
  return call("set_key_policy", { id, policy });
}


/** 读某把 Key 的用量快照。 */
export function keyUsage(id: string): Promise<KeyUsageSnapshot> {
  return call("key_usage", { id });
}


/**
 * 人工解除账号池里某账号的禁用（**幂等**：本来可用时 `revived:false`，不报错）。
 *
 * 与「API Key 的恢复」同构 —— 禁用是终态且落盘持久化，不解除就**永久不可用**。
 */
export function reviveGatewayAccount(uid: string): Promise<{ ok: boolean; revived: boolean }> {
  return call("revive_gateway_account", { uid });
}


/**
 * 人工禁用 / 启用 WorkBuddy 池里某账号（**终态且落盘持久化**）。
 *
 * 与 `reviveGatewayAccount` 互为反向：`disabled = false` 等价于解除禁用 + 清冷却域，
 * 并顺带恢复持久化风险暂停。幂等：本就处于目标状态返回 `{ ok:true, changed:false }`；
 * 不在池中才报错。仅 WorkBuddy 池支持该操作（Trae / Qoder 的禁用由凭据状态派生）。
 */
export function setGatewayAccountDisabled(
  uid: string,
  disabled: boolean,
  reason = "",
): Promise<{ ok: boolean; disabled: boolean; changed: boolean }> {
  return call("set_gateway_account_disabled", { uid, disabled, reason });
}


/** 用户在官方渠道处理后，手动恢复某平台/区域的持久化风险暂停。 */
export function recoverGatewayRiskAccount(
  platform: "workbuddy" | "trae" | "qoder",
  region: "cn" | "global",
  uid: string,
): Promise<{ ok: boolean; recovered?: boolean; platform: string; region: string; uid: string }> {
  return call("recover_gateway_risk_account", { platform, region, uid });
}


export function getGatewayPoolExclusions(
  region: Region
): Promise<{ scope: string; items: GatewayPoolExclusionItem[] }> {
  return call("gateway_pool_exclusions", { region });
}


/** 设置 / 取消排除（幂等）。返回该 region 的最新列表。 */
export function setGatewayPoolExclusion(
  region: Region,
  uid: string,
  excluded: boolean,
  note = ""
): Promise<{ scope: string; items: GatewayPoolExclusionItem[] }> {
  return call("set_gateway_pool_exclusion", { region, uid, excluded, note });
}


export function getGatewayModels(region: Region): Promise<CatalogSnapshot> {
  return call("get_gateway_models", { region });
}


export function refreshGatewayModels(region: Region): Promise<CatalogSnapshot> {
  return call("refresh_gateway_models", { region });
}


export function getAccountStrategy(): Promise<AccountStrategyMap> {
  return call("get_account_strategy");
}


export function saveAccountStrategy(region: Region, strategy: AccountStrategy): Promise<{ ok: boolean }> {
  return call("save_account_strategy", {
    region,
    strategy: strategy as unknown as Record<string, unknown>,
  });
}


/**
 * 读取某**作用域**被用户禁用的模型 id 列表（P11）。
 *
 * 后端读的是**进程内唯一**的禁用存储 —— 与各网关 `/v1/models` 过滤（出口 ①）、
 * 调用拒绝（出口 ②）是同一份数据，因此这里看到的禁用集合就是各出口真正在用的那份。
 *
 * 形状 `{ scope, ids }`；`ids` 为空即「该作用域没有禁用任何模型」（默认全开，D27）。
 * ⚠️ 键是**作用域**（`wb-cn` / `qoder-global` …）—— 三个平台互不相通的模型目录各自分家。
 */
export function getDisabledModels(scope: Scope): Promise<{ scope: Scope; ids: string[] }> {
  return call("get_disabled_models", { scope });
}


/**
 * 置位 / 清位某**作用域**的一个模型（P11）—— 禁用（`disabled=true`）/ 启用（`false`）。
 *
 * 后端幂等：重复置位 / 清位返回 `changed: false` 且不落盘。
 * `scope` 必填且 **fail-closed**（拼错即 400，绝不回落默认作用域）。
 */
export function setModelDisabled(
  scope: Scope,
  modelId: string,
  disabled: boolean,
): Promise<{ ok: boolean; scope: Scope; model_id: string; disabled: boolean; changed: boolean }> {
  return call("set_model_disabled", { scope, modelId, disabled });
}


/* ── 模型降级链（P13）──────────────────────────────────────────────
   `preview` 是**纯计算**：后端只读闸门与禁用表，不写、不领探针票、不发上游请求。
   前端用它做「模拟路径」，让用户不必先保存再等一次真实失败。 */

export function getModelFallback(scope: Scope): Promise<ModelFallbackView> {
  return call("get_model_fallback", { scope });
}


export function saveModelFallback(
  scope: Scope,
  config: ScopeFallbackConfig,
): Promise<ModelFallbackView> {
  return call("save_model_fallback", { scope, config });
}


export function getFallbackStats(scope: Scope, days = 7): Promise<FallbackStats> {
  return call("get_fallback_stats", { scope, days });
}


export function previewModelFallback(
  scope: Scope,
  from: string,
  targets: string[],
): Promise<FallbackPreview> {
  return call("preview_model_fallback", { scope, from, targets });
}


/**
 * 读取某**作用域**的图片能力覆盖（issue #101）。
 *
 * 形状 `{ scope, caps }`：`caps` 只包含**用户手动指定过**的模型（`true` = 支持图片输入）。
 * 缺失的键 = 跟随上游声明（**不是**「不支持」）—— 三态语义见 `lib/model-image.ts`。
 */
export function getModelImageCaps(
  scope: Scope,
): Promise<{ scope: Scope; caps: Record<string, boolean> }> {
  return call("get_model_image_caps", { scope });
}


/**
 * 指定 / 清除某作用域一个模型的图片能力覆盖（issue #101）。
 *
 * `supports`：`true` / `false` = 手动指定；**`null` = 还原上游声明**（后端删键，不是写 `false`）。
 * 后端幂等：重复写同值返回 `changed: false`。
 */
export function setModelImageCap(
  scope: Scope,
  modelId: string,
  supports: boolean | null,
): Promise<{
  ok: boolean;
  scope: Scope;
  model_id: string;
  supports: boolean | null;
  changed: boolean;
}> {
  return call("set_model_image_cap", { scope, modelId, supports });
}


export function getGatewayLogs(): Promise<{ logs: GatewayLogEntry[] }> {
  return call("get_gateway_logs");
}


export function clearGatewayLogs(): Promise<{ ok: boolean }> {
  return call("clear_gateway_logs");
}


/** 读最近 N 条选号决策台账（C2 归因）。`scope` 空 = 跨作用域合并。 */
export function getRouteDecisions(
  scope?: string,
  limit?: number,
): Promise<{ decisions: RouteDecisionRecord[] }> {
  return call("route_decisions_recent", { scope: scope ?? "", limit: limit ?? 200 });
}


/** 读路由观测看板聚合（成功率 / TTFT / 命中率 / 三桶 token，C3）。 */
export function getRouteMetrics(): Promise<RouteMetrics> {
  return call("route_metrics");
}


/**
 * 启动一轮「账号 × 模型」限流探测（**写**操作 · 异步作业）。
 *
 * 只**建作业**并立刻返回 `{ started, total }`；逐格进度由 `probeStatus(scope)` 轮询。
 * 若已有探测在进行中，后端报错（作业位原子抢占）。
 *
 * ★ **作用域参数化**：入参从 `region` 升级为 `scope`（`wb-cn` / `qoder-cn` …）——
 * 后端据此挑出探测目标（WB / Qoder 的账号库与目录）。未知 / 拼错的 scope 由后端 fail-closed 拒绝。
 */
export function probeStart(params: {
  scope: Scope;
  uids?: string[];
  models?: string[];
  /**
   * **显式格清单**（与 `uids` / `models` **互斥**，给了它就只探点名的格）。
   *
   * 账号页台账卡用它：台账里 3 条（3 账号 / 2 模型）是 **3 格**，而两根轴会展开成 6 格 ——
   * 多打的 3 格既费配额又答非所问。
   */
  cells?: { uid: string; model: string }[];
  adopt: boolean;
}): Promise<{ started: boolean; total: number }> {
  // ⚠️ 展开成**对象字面量**（而不是直接传 `params`）：`check-api-contract.cjs` 第 8 条要求
  // 参数化命令的 `call(...)` 顶层键可静态读到 `scope`（传变量会让护栏无法校验）。
  return call("probe_start", {
    scope: params.scope,
    uids: params.uids,
    models: params.models,
    cells: params.cells,
    adopt: params.adopt,
  });
}


/**
 * 读取探测作业快照（**只读**命令）。
 *
 * ⚠️ 从未跑过时返回 `{ phase: "idle" }`（**没有** `scope` 等其余字段）；
 * 其余字段仅在 `running` / `done` / `cancelled` 时存在 —— 故返回联合类型。
 *
 * `scope` 为命令面统一必填（作业槽是进程级全局，但未知 / 拼错的作用域一律拒绝）。
 */
export function probeStatus(scope: Scope): Promise<{ phase: "idle" } | ModelProbeJob> {
  return call("probe_status", { scope });
}


/**
 * 读取某作用域的**实测台账**（**只读**）：这些格**最近一次**的实判，跨重启保留。
 *
 * 与 {@link probeStatus} 的分工：
 * - `probeStatus` = **本轮作业**（进度 / 相位 / 本次回填），进程内单槽，新作业覆盖；
 * - `probeLedger` = **累积结论**（落盘 `probe_results.json`，按作用域隔离）。
 *
 * ★ 账号页「客户端限流」重启后仍要看到实测结论 ⇒ 必须读它（只靠 store 的 `probeCells`
 * 只能活一个进程）。无记录时 `cells` 为空、`updated_at_ms` 为 `null`（**不是错误**）。
 */
export function probeLedger(scope: Scope): Promise<ModelProbeLedger> {
  return call("probe_ledger", { scope });
}


/** 请求取消当前探测作业（**写**操作；逐格检查，已探到的格保留）。 */
export function probeCancel(scope: Scope): Promise<{ ok: boolean }> {
  return call("probe_cancel", { scope });
}
