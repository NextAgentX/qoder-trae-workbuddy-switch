// WS-6：本文件由 src/lib/trae-types.ts 按域机械拆分（gateway）。声明体/签名保持不变；对外统一由 src/lib/trae-types.ts barrel 重导出。

import type { GatewayPoolAccount, GatewayPoolSummary } from "@/lib/types";
import type { TraeUnsupported, TraeVariantId } from "./common";



// ---------------------------------------------------------------------------
// API 网关（OpenAI 兼容）——与 WorkBuddy 网关平行的第二套
// ---------------------------------------------------------------------------
//
// 字段名与 Rust `buddy_switch_gateway::trae` 的序列化输出逐字一致：
// - `TraeGatewayConfig` 为 snake_case（与 WorkBuddy 网关同约定）；
// - `TraeGatewayStatus` 亦为 snake_case（`TraeGatewayStatusView`），
//   由 `normalizeTraeGatewayStatus` 归一为下面这个 camelCase 前端形状。

/** 网关运行配置（落盘 `~/.buddy-switch/trae/api_gateway.json`）。 */
export interface TraeGatewayConfigRaw {
  enabled: boolean;
  bind_addr: string;
  port: number;
  allow_non_loopback: boolean;
  log_keep: number;
  log_bodies: boolean;
  max_body_mb: number;
  default_model: string;
  max_rotate: number;
  /** 「指定账号」：优先消耗该 uid 的积分；空串 = 不指定（自动择优）。 */
  preferred_uid: string;
  /** 会话粘性绑定存活时长（毫秒；`<= 0` 由后端归一为 30 分钟）。 */
  sticky_ttl_ms: number;
  /**
   * 对话转发抓取开关（诊断旁路，默认 `false`）。
   *
   * ★ 界面上**没有**这个开关，只能手改 `api_gateway.json` + 重启网关。
   * 但它必须出现在读写两端：配置保存是「整份覆盖」，缺键就回落 `false` ——
   * 漏带这一格会让用户手开的抓取在任意一次「保存」后被**静默关掉**。
   */
  capture_enabled: boolean;
  /** Max Mode：对「目录里 max > dev」的模型注入 is_max_mode（默认 true）。 */
  max_mode: boolean;
  /** ★ issue #129：账号故障时自动切换（默认 `false`）。 */
  auto_failover: boolean;
  /**
   * ★ issue #154 A02：条目预算注入（灰度，默认 `false`）。
   * 与 `capture_enabled` 同理 —— 无界面开关，但**必须**在读写两端往返。
   */
  budget_inject: boolean;
  /** ★ issue #154 A02：`__max` 请求侧改写（灰度，默认 `false`）。 */
  max_mode_wire: boolean;
  /** ★ issue #154 D5：会话过期是否对外报 401（默认 `false` ⇒ 维持 429）。 */
  auth_401: boolean;
  /** ★ issue #154 D7：`1005` + `extra.plan` 是否判成「模型不在套餐」（默认 `false`）。 */
  plan_limit_model_scope: boolean;
  /** ★ issue #154 D9：按套餐过滤模型清单（默认 `false`，当前未接线）。 */
  plan_filter: boolean;
}


/** 归一化后的网关配置（前端统一用 camelCase）。 */
export interface TraeGatewayConfig {
  enabled: boolean;
  bindAddr: string;
  port: number;
  allowNonLoopback: boolean;
  logKeep: number;
  logBodies: boolean;
  maxBodyMb: number;
  defaultModel: string;
  maxRotate: number;
  /** 「指定账号」：优先消耗该 uid 的积分；空串 = 不指定（自动择优）。 */
  preferredUid: string;
  /** 会话粘性绑定存活时长（毫秒）。 */
  stickyTtlMs: number;
  /** 对话转发抓取开关（诊断旁路；无界面开关，只在配置里往返，默认 `false`）。 */
  captureEnabled: boolean;
  /** Max Mode：按官方目录逐模型注入 `is_max_mode`（默认开启）。 */
  maxMode: boolean;
  /**
   * ★ issue #129：**账号故障时自动切换**（默认 `false`）。
   *
   * 开启后，流中途的账号级失败不再被「补终止标记」伪装成成功，而是先发一条
   * **可重试**的错误帧（含 `HTTP 429` / `HTTP 502`）；失败账号同时写冷却、解绑粘性
   * ⇒ 客户端整步重跑时必然落到另一个号。
   */
  autoFailover: boolean;
  /** ★ issue #154 A02：条目预算注入（灰度，默认关；无界面开关，只在配置里往返）。 */
  budgetInject: boolean;
  /** ★ issue #154 A02：`__max` 请求侧改写（灰度，默认关）。 */
  maxModeWire: boolean;
  /** ★ issue #154 D5：会话过期报 401（默认关 ⇒ 维持 429 + `relogin_required`）。 */
  auth401: boolean;
  /** ★ issue #154 D7：套餐级模型判定（默认关 ⇒ `1005` 仍按整号限额处理）。 */
  planLimitModelScope: boolean;
  /** ★ issue #154 D9：按套餐过滤清单（默认关，当前未接线）。 */
  planFilter: boolean;
}


/** 账号池摘要（`pool` 字段）。 */
/**
 * 池五态计数 —— **与 WorkBuddy 侧逐字同形**（管理面共用 `AccountPoolCard`）。
 *
 * 因此这里不重新声明字段：改形状必须改 `types.ts` 里那一份，两侧一起变。
 */
export type TraeGatewayPoolSummary = GatewayPoolSummary;


/** 池内单个账号的可路由状态（在共用字段之外补 Trae 专有两项）。 */
export interface TraeGatewayAccountStatus extends GatewayPoolAccount {
  creditsExpireAt: number | null;
  deviceIdMasked: string | null;
}


/** 网关运行状态（`trae_gateway_status` 归一化后）。 */
export interface TraeGatewayStatus {
  enabled: boolean;
  running: boolean;
  addr: string | null;
  baseUrl: string;
  bindAddr: string;
  port: number;
  allowNonLoopback: boolean;
  version: string;
  totalRequests: number;
  lastError: string | null;
  /** API Key 脱敏展示（`sk-trae-0123…cdef`），**不含**可用明文。 */
  apiKeyPrefix: string;
  /**
   * 能力灰度未启用 / 未验证时的可读告警（后端 `warnings`，已归一为空数组）。
   *
   * 典型内容：`budget_inject=false` 时说明「A02 未启用、cache 0 可能仍在」及开启顺序。
   * **默认关不等于静默失效** —— 这一栏就是让用户看得见的那只眼睛。
   */
  warnings: string[];
  pool: TraeGatewayPoolSummary;
  accounts: TraeGatewayAccountStatus[];
  /** 逐账号「为什么不能路由」的可读串。 */
  diagnose: string[];
  /** 上游主机（`https://trae-api-cn.mchost.guru`）。 */
  upstream: string;
}


/** 网关请求日志（仅元数据；默认不记录正文）。 */
export interface TraeGatewayLogEntry {
  ts: number;
  /** 上游账号所属区域（若该条日志包含此字段）。 */
  region?: string;
  endpoint: string;
  method: string;
  account: string | null;
  model: string | null;
  status: number;
  latencyMs: number;
  promptTokens?: number | null;
  completionTokens?: number | null;
  stream: boolean;
  error?: string | null;  /** ★ issue #76：调用方 Key id（`null` = 无 Key；`undefined` = 升级前老条目）。 */
  keyId?: string | null;
  /** ★ `keyId` 的归属台账（`"trae"` / `"unified"` / `null`）。 */
  keyScope?: string | null;
}


/** 对外暴露的模型条目（`get_trae_gateway_models`）。 */
export interface TraeGatewayModel {
  id: string;
  object: string;
  created: number;
  owned_by: string;
}


/**
 * 客户端（**上游下发**）的模型清单（`get_trae_client_models`）。
 *
 * 数据源是 Trae 客户端 `state.vscdb` 里上游下发的清单缓存，因此**随客户端刷新而变**。
 * 读不到时 `source === "missing"`、`groups` 为空数组、`note` 给出可读原因。
 *
 * 字段一律 camelCase（后端已 `rename_all = "camelCase"`）；且**所有字段都已被后端
 * 归一**（脏值不会传到这里）—— 展示层不必再判类型。
 */
export interface TraeClientModelList {
  /** 变体标识（`trae_work` / `trae_cn` / `global` / `global_trae_code`）。 */
  variant: TraeVariantId;
  /** 变体展示名（`Trae Work` / `Trae` …）。 */
  variantLabel: string;
  /** `"client-cache"`（读到了）或 `"missing"`（没读到）。 */
  source: "client-cache" | "missing" | string;
  /** 本次读取时间（毫秒时间戳）。 */
  readAt: number;
  /** 读到的 `state.vscdb` 所在 userData 目录。 */
  dataDir: string | null;
  /** 命中的缓存键里的 uid。 */
  uid: string | null;
  /** 按 function 分组（`solo_work_lite` / `solo_coder` …；取值按产品线不同）。 */
  groups: TraeClientModelGroup[];
  /** 网关按对话 `function` 优先级链实际可服务的模型 ID 列表（禁用过滤前）。 */
  servableNames?: string[];
  /** 读不到的原因，或「客户端里存有多份缓存」这类提示。 */
  note: string | null;
}


/** 客户端模型清单的一个 function 分组。 */
export interface TraeClientModelGroup {
  function: string;
  models: TraeClientModel[];
}


/**
 * 模型清单卡的**一个数据源**：本区域内某条**程序位**的客户端清单。
 *
 * ## 为什么清单要按程序位分开（issue #4 的现场）
 *
 * 模型清单是**客户端级**的：Trae Work 与 TraeCode 是两个客户端、两份
 * `state.vscdb`，上游下发给它们的 function 分组与模型集合**完全不同**
 * （实测 Trae Work = `solo_work_lite` / `solo_coder` / `agent` …，
 * TraeCode = `builder` / `chat_v3` / `solo_agent` …）。
 * TraeCode 专有的模型（如 `glm-5.3-flash`）**只存在于 TraeCode 那份缓存里** ——
 * 只读区域主程序（TraeWork）时它永远不会出现，这正是用户报障
 * 「traecode 专有的 glm-5.3-flash 没有加载出来」的原因。
 *
 * `variant` 是**回传给后端的程序位标识**（`trae_work` / `trae_cn` /
 * `global` / `global_trae_code`），不是区域标识 —— 传区域只会拿到主程序那份。
 */
export interface TraeModelSource {
  /** 程序位标识（直接喂给 `get_trae_client_models`）。 */
  variant: TraeVariantId;
  /**
   * 程序位展示名。规则 = **国内版带 ` CN` 后缀、国际版不带后缀**：
   * `TraeWork CN` / `TraeCode CN` / `Trae CN`（国内）· `TraeWork` / `TraeCode` / `Trae`（国际）。
   */
  label: string;
  /** 该程序位的客户端清单；未取到（后端不可用）为 `null`。 */
  data: TraeClientModelList | null;
  /**
   * 该程序位**网关对外清单**的逐模型上下文（`/v1/models` 的 `context_length`）。
   * 数字来自官方模型目录，逐模型不同（不是统一 1M）；未取到为 `null`。
   */
  gatewayContexts?: Record<string, { dev: number | null; max: number | null }> | null;
  /** Per-model rates exposed by the gateway catalog (fallback when the client
   * cache lacks billing metadata). */
  gatewayCredits?: Map<string, number | null> | null;
  /**
   * 该程序位下**网关对外清单**的模型 id（`get_trae_gateway_models(variant)`）。
   *
   * 与 `data` 口径不同：`data` 是该客户端的**全部**分组（同一模型会在多个分组里重复出现），
   * 这里只列该程序位 `function` **真能调**的那批 —— 也就是**归属该程序位的 API Key**
   * 连本网关时，外部客户端在 `/v1/models` 实际看到的清单。`null` = 没取到。
   *
   * 两个用途：
   * 1. 条数 = `gatewayNames.length`（卡片上的「网关对外 N 个」）；
   * 2. **逐个标记**：客户端清单里有、但这里没有的模型，就是「看得见、调不动」的那批
   *    （实测：TraeWork 全分组 27 条里 11 条不属于 `solo_work_lite`，一律 `4001`）。
   *    卡片据此给它们打「网关不提供」标记，把同一个坑一次堵死。
   *
   * ⚠️ 必须**按程序位各取一次**：`/v1/models` 只列该程序位 `function` 能调的模型
   * （见 Rust 侧 `payload::models_response_for`），两条程序位的清单**不一样**。
   */
  gatewayNames: string[] | null;
}


/** 客户端模型清单里的单个模型（字段已由后端归一）。 */
export interface TraeClientModel {
  /** 模型标识（上游 `name`，如 `deepseek-v4.1-flash`）。 */
  name: string;
  /** 展示名（上游 `display_name`）；取不到时后端已回落成 `name`。 */
  displayName: string;
  /** `reasoning_model` / `chat_model` …；取不到为空串。 */
  modelType: string;
  multimodal: boolean;
  isDefault: boolean;
  isPreset: boolean;
  isNew: boolean;
  isBeta: boolean;
  /** 默认上下文窗口；取不到为 `null`。 */
  contextWindow: number | null;
  /** 上限上下文窗口（`context_window_size.max`，Max Mode 口径）；取不到为 `null`。 */
  contextWindowMax?: number | null;
  /** 单次回复上限；取不到为 `null`。 */
  promptMaxTokens: number | null;
  /**
   * 积分倍率（`features.consumption_rate.data.rate`）；没下发为 `null`。
   *
   * 这是**倍率**不是金额：`0.2` = 基准价的 0.2 倍。实测取值 0.06～1.83。
   */
  creditsRate?: number | null;
  /** Discounted or campaign rate currently charged by the upstream web catalog. */
  discountRate?: number | null;
  /** Rate before the active discount. */
  discountBeforeRate?: number | null;
  /** Upstream discount percentage (for example 50). */
  discountPercent?: number | null;
  /** Time windows where the discount applies, copied verbatim. */
  discountTimeWindows?: string[];
  discountTimeZone?: string | null;
  /** True for an active measured-free campaign; `rate: 0` remains meaningful. */
  freeCampaign?: boolean;
  freeActivityId?: string | null;
  /** 支持的思考档位（`reasoning_effort_config.options`，上游原词表，保序）。 */
  efforts?: string[];
  /** 默认档位（`reasoning_effort_config.default_level`）。 */
  defaultEffort?: string | null;
  /**
   * 上游对「思考档位」的声明状态 —— 空 `efforts` 的两种成因必须分开：
   * `"unsupported"` = 该模型确实不能选档；`"unknown"` = 这条**程序位没下发**。
   *
   * TraeWork（`solo_work_lite`）实测 22 条里只有 1 条带档位 ⇒ 该列大面积是「未下发」，
   * 不是「都不支持思考」。
   */
  thinking?: "supported" | "unsupported" | "unknown";
  /**
   * 第三方 / 自定义路由条目（上游 `provider` 非空或带 `custom_model_id`）。
   *
   * 网关发的是 `config_name` / `model_name` 这套字段，对它们**无效**（实测
   * `openrouter//stealth/ox-alpha` 一律 `4001`）⇒ 网关对外清单会剔除，
   * 界面对比「服务组」时必须同样剔除，否则两边名字集合永远对不上。
   */
  isBypass?: boolean;
}


/**
 * 单条 Trae API Key（`list_trae_api_keys` 的 `keys[]`）。
 *
 * **不含 hash**：服务端只下发脱敏白名单（`prefix` / `suffix` / `name` / `variant`…）。
 * `plaintext` 只有在用户选「保存到本软件」之后才有值（没存的 Key 为 `null`，列表不出眼睛）。
 * `suffix` 是明文的**末 4 位**，与 `prefix`（前 4 位）一样不足以还原 32 位 secret
 * —— 它的用途是让用户在列表里**认出是哪一把**。
 *
 * `variant` 是该 Key 的**归属区域**（`"cn"` / `"global"`）—— 账号池按区域建，
 * 因此它决定这把 Key 能取到哪个区域的账号。**新 Key 一律落到区域的线上标识**；
 * 历史 Key 存的可能是 `"trae_work"` / `"trae_cn"`（改造前的产品线标识），
 * 二者都属国内区域，故展示与分档一律按 `variant.region()` 的语义处理，
 * 不要在前端自行比较字符串是否相等。
 */
export interface TraeApiKeyRecord {
  id: string;
  name: string;
  /** 归属区域（`"cn"` / `"global"`；历史记录可能是 `"trae_work"` / `"trae_cn"`）。 */
  variant: TraeVariantId;
  prefix: string;
  /**
   * ★ 尾部 4 位（如 `"9f3c"`）。列表显示 `prefix••••••••suffix`。
   *
   * 与 WorkBuddy 侧 `ApiKeyRecord.suffix` **同形**（E3）：只靠前缀，同时建两把 Key 时
   * 用户分不清哪把是哪把。旧台账 / 短 legacy Key 无此值 ⇒ 空串 ⇒ 展示层**省略尾部**
   * （不报错、不补造）。
   */
  suffix?: string;
  /**
   * ★ 2026-11-04：完整明文。旧台账 / 改造前的 Key 没有该字段 ⇒ `null`，
   * 列表里**不渲染眼睛按钮**。
   */
  plaintext?: string | null;
  createdAt: number;
  revokedAt: number | null;
  revoked: boolean;
  /* ── 策略（issue #76）—— 与 `ApiKeyRecord` 同形同义，前端共用一套构件。
     全部可选 ⇒ 旧台账零迁移；调用方一律先过 `policyOf` 补默认值。 ── */
  quotaMode?: "unlimited" | "limited";
  quotaLimit?: number;
  quotaUnit?: "token" | "request";
  quotaPeriod?: "none" | "daily" | "weekly" | "monthly";
  scopeMode?: "all" | "selected";
  scopeAccounts?: string[];
  scopeGroups?: string[];
  lastUsedAt: number | null;
}


/**
 * 新建 Key 的返回（`create_trae_api_key`）。
 *
 * `key` 是本次创建的那把明文，只随本响应回来；用户在面板里选「保存到本软件」后
 * 才写进台账（之后列表里能随时用眼睛查看），选「自行保存」则永远只剩掩码。
 * `ok === false`（自定义密钥与台账里已有记录撞车）时**没有建出任何记录**，`error` 是原因。
 */
export interface TraeApiKeyCreated {
  ok: boolean;
  key?: string;
  record?: TraeApiKeyRecord;
  /** `ok === false` 时的原因（自定义密钥与台账里已有的 Key 撞车）。 */
  error?: string;
}


// ---------------------------------------------------------------------------
// Token 统计（聚合本机网关请求日志）
// ---------------------------------------------------------------------------

/** 一个统计桶（summary 无 `key`，分组项有）。 */
export interface TraeTokenBucket {
  key?: string;
  /** 输入 + 输出。 */
  total: number;
  input: number;
  output: number;
  records: number;
  errors: number;
  streamRequests: number;
  avgLatencyMs: number;
  p95LatencyMs: number;
}


/** 账号维度的桶（带回表得到的显示名）。 */
export interface TraeTokenAccountBucket extends TraeTokenBucket {
  key: string;
  name: string;
  shortId: string;
}


/**
 * Token 统计的**区域范围**筛选维度（`get_trae_token_statistics` 的 `scope`）。
 *
 * **不是**第三种区域，而是「查询范围」——多了「未标注」（升级前的旧日志没有
 * `variant` 键）与「全部」两档。切勿并进 `TraeRegionId`。
 *
 * ⚠️ 档名在 2026-09-21 由**产品线**改为**区域**：国内 / 国际是两套互不相通的账号体系，
 * 而「Trae Work / Trae CN」只是国内区域下的两条程序。后端对历史标识
 * （`work` / `trae_work` / `trae_cn`）一律按**国内版**归集，因此老链接不会串档。
 */
export type TraeTokenScope = "cn" | "global" | "unlabeled" | "all";


/**
 * **区域**范围条各档计数（`variantCounts`）。
 *
 * 只受**时间窗口**影响、不受当前 `scope` 影响：范围条要能显示「切到哪一档有多少条」。
 */
export interface TraeVariantCounts {
  /** 国内版。历史日志里的 `trae_work` 与 `trae_cn` **都计入此档**（同属国内区域）。 */
  cn: number;
  /** 国际版（另一套账号体系）。 */
  global: number;
  unlabeled: number;
  all: number;
}


/** 按天 × 模型的用量点（`modelDaily`，堆叠柱数据源）。 */
export interface TraeModelDailyPoint {
  date: string;
  model: string;
  total: number;
  input: number;
  output: number;
  records: number;
}


/** 按本地日期小时 × 模型的用量点（键 `YYYY-MM-DD-HH`）。 */
export interface TraeModelHourlyPoint extends Omit<TraeModelDailyPoint, "date"> {
  dateHour: string;
}


/**
 * Trae Token 统计（`get_trae_token_statistics`）。
 *
 * **边界**：数据源只有本机网关的请求日志，因此
 * 1. 只统计经过网关的调用，直接在 IDE 里对话不计入；
 * 2. 网关未启用或日志被清空时全为 0；
 * 3. 中途断流的请求没有 `token_usage`，只体现在 `records` 里。
 */
export interface TraeTokenStatistics {
  source: string;
  label: string;
  generatedAt: number;
  rangeDays: number | null;
  logFile: string;
  summary: TraeTokenBucket;
  models: TraeTokenBucket[];
  accounts: TraeTokenAccountBucket[];
  daily: TraeTokenBucket[];
  hours: TraeTokenBucket[];
  statuses: { key: string; records: number }[];
  /** 按天 × 模型的用量点（堆叠柱）。 */
  modelDaily: TraeModelDailyPoint[];
  /** 只按日期小时统计，不与跨周热力图的 `hours` 混用。 */
  dailyHours?: TraeTokenBucket[];
  modelHourly?: TraeModelHourlyPoint[];
  /** 变体范围条各档计数。 */
  variantCounts: TraeVariantCounts;
  /** 平台做不到的维度（置灰卡），形状见 {@link TraeUnsupported}。 */
  unsupported: TraeUnsupported[];
  filesScanned: number;
  parseErrors: number;
  coverageStartAt: number | null;
  coverageEndAt: number | null;
  note: string;
}


// ---------------------------------------------------------------------------
// 运行日志（系统日志页的「运行日志」标签页）
// ---------------------------------------------------------------------------

/** 日志类型：应用级 / 签到 / 登录态切换。 */
export type TraeLogKind = "app" | "checkin" | "switch";


/** 一条运行日志。 */
export interface TraeLogEntry {
  kind: TraeLogKind;
  /** `YYYY-MM-DD HH:MM:SS`；无日期前缀的行为空串。 */
  time: string;
  /** `YYYY-MM-DD`；无前缀的行为空串。 */
  date: string;
  message: string;
}


/** 日志文件状态（用于在页面上标出「文件还不存在」）。 */
export interface TraeLogSource {
  kind: string;
  label: string;
  path: string;
  exists: boolean;
}


/**
 * 运行日志查询参数。
 *
 * `variant` 由 [`getTraeLogs`] 可选注入（与 `kind` / `date` / `keyword` 同层），
 * 缺省时后端按默认产品线读，老调用点行为不变。
 */
export interface TraeLogQuery {
  kind?: string;
  date?: string;
  keyword?: string;
  limit?: number;
  variant?: TraeVariantId;
}


/**
 * 运行日志响应（`get_trae_logs`）。
 *
 * **边界**：只读本机 `logs/` 下的纯文本日志（app / checkin / switcher）。
 * 网关的请求日志是另一份数据（JSON、面向统计），在「网关请求日志」标签页。
 */
export interface TraeLogsResponse {
  entries: TraeLogEntry[];
  /** 过滤后的总条数（可能大于 `entries.length`，因为响应被 `limit` 截断）。 */
  total: number;
  limit: number;
  /** 可选日期，倒序。 */
  dates: string[];
  counts: { all: number; app: number; checkin: number; switch: number };
  sources: TraeLogSource[];
  logDir: string;
  note: string;
}
