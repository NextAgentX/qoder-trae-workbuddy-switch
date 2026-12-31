// WS-6：本文件由 src/lib/types.ts 按域机械拆分（gateway）。声明体/签名保持不变；对外统一由 src/lib/types.ts barrel 重导出。

import type { Scope } from "../scope";
import type { AccountMeta } from "./accounts";
import type { Region } from "./common";



/** 网关逐日趋势的一天（`get_gateway_token_trend` 的一条；全区服合计）。 */
export interface GatewayTrendPoint {
  /** 本地日期键 `YYYY-MM-DD`。 */
  key: string;
  input: number;
  output: number;
  total: number;
  /**
   * 该桶的请求条数 —— **只有今日逐小时桶带**（`token_daily::gateway_token_trend`
   * 从环形日志逐条数出来）。逐日桶没有这个字段：`token_daily` 的日落库只存 token。
   * 缺省（`undefined`）= 不知道，渲染 `—`；**不是 0**。
   */
  requests?: number;
  /** 当日网关日志可能被裁 ⇒ 该日 `total` 只是**下界**（见 {@link AccountTokenTodayResponse} 边界 3）。 */
  truncated: boolean;
}


/**
 * `get_gateway_token_trend` 的返回 —— 网关**逐日**用量（全账号合计，趋势图用）。
 *
 * ⚠️ **诚实边界**：`days` **只含落库过的日子**（App 运行过 + 后台周期记录在跑，
 * 见 `modules::background` 的 `GatewayUsageRecord`）⇒ **缺日 = 未记录，不是 0**。
 * join 窗口后必须算覆盖率并披露；未记录日按 0 画柱只是「没有可画的值」，
 * **不等于**「当天没有网关用量」。
 */
export interface GatewayTokenTrend {
  /** 本地日期键（今天）。 */
  date: string;
  /** 落库保留天数（90）。 */
  retentionDays: number;
  /** 逐日点，**日期升序**、只含落库日。 */
  days: GatewayTrendPoint[];
  /** Today-only timestamped usage by local hour; absent when raw logs are unavailable. */
  hourly?: GatewayTrendPoint[];
  /** Earlier hours are unobserved; don't fill them as zero. */
  hourlyFromHour?: number;
  /** `days` 的合计。 */
  total: number;
}


/** 网关维度桶的一条（模型 / 账号 / 端点共用形状，键名按维度不同）。 */
export interface GatewayDimEntry {
  /** `models[]` 的键（空模型落 `__unknown__` 哨兵）。 */
  model?: string;
  /** `accounts[]` 的键（精确 uid）。 */
  account?: string;
  /** `endpoints[]` 的键（空串 = 未记录端点）。 */
  endpoint?: string;
  /**
   * `keys[]` 的键 —— `{keyScope}:{keyId}` / `__legacy__` / `__none__`。
   *
   * 判据与后端 `token_daily::key_bucket_of` 逐字相同；解析与命名只在
   * `src/lib/key-usage.ts` 一处做（别在视图里再拆一次冒号）。
   */
  key?: string;
  input: number;
  output: number;
  total: number;
  /**
   * 命中上游前缀缓存的输入 token（`input` 的**子集**，不参与 `total`）。
   *
   * `null` = 这天没有可判定的缓存样本（老账本无此列 / 上游未分配池）。
   * 命中率以各条目的已观测输入为分母，与后端账本同口径。
   */
  cached?: number | null;
  /**
   * 该条目里**可判定缓存样本**的输入侧合计（命中率分母）。
   *
   * 只有 `mergeDims` 合并两个 region 时会写：合并后 `input` 是两侧全量，但未观测的
   * 一侧不能进分母。单 region 数据没有这个字段，消费方回退 `input`。
   */
  observedInput?: number;
  /**
   * 后端是否至少有一笔可判定的缓存样本（包含明确 0）。
   * 缺省只为兼容旧账本；新账本用它区分「全部未观测」与「已测得 0%」。
   */
  cacheObserved?: boolean;
  requests: number;
  /** HTTP `>= 400` 的条数（429 也在内）。 */
  failed: number;
  /** 上游积分合计（保留 3 位小数）。 */
  credit: number;
}


/** `get_gateway_usage_dim` 的一天。 */
export interface GatewayUsageDimDay {
  /** 本地日期键 `YYYY-MM-DD`。 */
  key: string;
  /** 当日网关日志可能被裁 ⇒ 该日各维度合计只是**下界**。 */
  truncated: boolean;
  /** 该日的维度拆分不完整（v2 → v3 升级播种，见设计文档 §5.2）。 */
  partial: boolean;
  models: GatewayDimEntry[];
  accounts: GatewayDimEntry[];
  endpoints: GatewayDimEntry[];
  /**
   * 按**调用方密钥**的维度（v4 才有的第四维）。
   *
   * ⚠️ 升级前的日期里是**空数组**（= 那时候还没这个维度），不是「用量为 0」。
   * 两者在 UI 上必须分开表述 —— 空数组画成 0 会让用户以为那些天没人用过。
   */
  keys: GatewayDimEntry[];
  /**
   * 该日的**密钥**维度是从中间开始记的（v3 → v4 播种）⇒ 只是**下界**。
   *
   * 与 `partial` 分开：`partial` 说的是模型/账号/端点。
   */
  keysPartial: boolean;
}


/**
 * `get_gateway_usage_dim` 的返回 —— 网关四维度逐日历史。
 *
 * ⚠️ 与 `get_gateway_token_trend` **同源同形状**：`days` 只含落库日
 * ⇒ **缺日 = 未记录，不是 0**；join 窗口后必须算覆盖率并披露。
 * ⚠️ 四条维度的合计**都等于**当日的网关 token 总量（同一次聚合、同一水位线）。
 */
export interface GatewayUsageDim {
  date: string;
  retentionDays: number;
  days: GatewayUsageDimDay[];
  /** Current-day request usage split by local hour when the retained gateway log is complete. */
  dailyHours?: Array<{ key: string; input: number; output: number; total: number; requests: number; credit: number }>;
  hourlyFromHour?: number | null;
  hourlyPartial?: boolean;
}


/** 对账的拓扑结论。 */
export type ReconVerdict = "independent" | "subset" | "mixed";


/**
 * `get_usage_reconcile` 的返回 —— 今日客户端 ↔ 网关对账。
 *
 * ## 怎么读这些数
 *
 * - `bounds` 是**可证明**的区间：真值 = C + G − overlap，`0 ≤ overlap ≤ min(C,G)`
 *   ⇒ `lower = max(C, G)`、`upper = C + G`；
 * - `estimate = C + G − matchedTokens`：取「未匹配的客户端请求都是直连」这一侧；
 * - `verdict` 由匹配率判（`< 10%` 独立 / `> 90%` 子集 / 其余混合）；
 * - `proxySignal`：客户端是否配置为走网关。`null` = 未知（此时以匹配率为准）。
 */
export interface GatewayUsageRecon {
  clientRows: number;
  gatewayRows: number;
  matched: number;
  matchedTokens: number;
  matchedCredit: number;
  clientTokens: number;
  clientCredit: number;
  gatewayTokens: number;
  gatewayCredit: number;
  verdict: ReconVerdict;
  proxySignal: boolean | null;
  bounds: { lower: number; upper: number };
  estimate: number;
  /** 未匹配的客户端样本（≤3 条，供 UI 说明「为什么没对上」）。 */
  unmatchedSamples: { ts: number; model: string; tokens: number; credit: number }[];
  /** 对账覆盖的窗口（只含今日；`logRows` = 网关日志总条数）。 */
  window: { date: string; logRows: number };
}


/** 代理语义组里某一侧的单个字段取值（core `merge_proxy_fields`）。 */
export interface ClientSettingsProxyFieldValue {
  /** 该槽位里承载该语义的点号路径。 */
  path: string;
  /** 该字段在该槽位的文件里是否真实存在（不存在时 `value` 为 null）。 */
  present: boolean;
  value: unknown;
}


/**
 * 跨产品比对时按 core `PROXY_FIELDS` 归并出的一个语义组（当前只有「代理」）。
 *
 * 两侧字段路径本就不同（WorkBuddy 是 `http.proxy` + `http.proxySupport`，
 * Trae 是 `trae.network.proxy.effectiveMode`），故 `same` 按**有效值集合**判定。
 * 归并进来的路径**不再**出现在 `onlyA` / `onlyB` / `different` 里。
 */
export interface ClientSettingsProxyGroup {
  /** 语义名（当前恒为 `proxy`）。 */
  semantic: string;
  a: ClientSettingsProxyFieldValue[];
  b: ClientSettingsProxyFieldValue[];
  /** 两侧有效值集合是否相同。 */
  same: boolean;
}


/** 账号切换与账号列表展示配置（`~/.buddy-switch/switch_config.json`，全局单份）。 */
export interface SwitchConfig {
  /** 切换账号时默认勾选「复制会话」。默认 `false`（不改变既有切换语义）。 */
  copy_sessions_by_default: boolean;
  /** 把当前登录账号排到账号列表第一位。默认 `true`。 */
  pin_current_account: boolean;
}


// ---------------------------------------------------------------------------
// API 网关（对应架构设计 A-3.4 / A-3.7）
// ---------------------------------------------------------------------------

/** 网关运行配置（持久化到 ~/.buddy-switch/gateway_config.json）。字段名与后端 serde 序列化一致。 */
export interface RiskControlSettings {
  enabled: boolean;
  requests_per_minute: number;
  max_in_flight_per_account: number;
  max_in_flight_global: number;
  min_account_gap_ms: number;
  max_transient_attempts: number;
  fallback_cooldown_secs: number;
}


export interface GatewayConfig {
  enabled: boolean;
  bind_addr: string;
  port: number;
  allow_non_loopback: boolean;
  log_keep: number;
  log_bodies: boolean;
  per_key_rate_limit?: number | null;
  /** 上下文上限策略（默认 true）：清单声明上游上限窗口；false ⇒ 默认窗口。 */
  max_context: boolean;
  /**
   * ★ issue #129：**账号故障时自动切换**（默认 `false`）。
   *
   * 开启后，流中途的账号级失败不再被「补终止标记」伪装成成功，而是先发一条
   * **可重试**的错误帧（含 `HTTP 429` / `HTTP 502`）；失败账号同时写冷却、解绑粘性
   * ⇒ 客户端整步重跑时必然落到另一个号。
   */
  auto_failover: boolean;
  /**
   * **按模型配置的默认思考档**（模型名 → 档位）。
   *
   * 语义：客户端**自己没传** `reasoning_effort` 时，网关补上这里配置的档位；
   * 客户端显式传了就尊重客户端。空 map = 不补档（与加该字段前行为一致）。
   */
  model_efforts?: Record<string, string>;
  /**
   * **上游请求是否走系统代理**（默认 `false` = 直连）。
   *
   * 默认直连的原因：`reqwest` 不带 `no_proxy()` 时会自动读 `HTTPS_PROXY` 等变量，
   * 而这些变量常在代理客户端关闭后仍以 User 作用域残留 ⇒ 每条上游请求都被迫
   * 走本地代理，表现为「只有开着代理才能用」。
   *
   * ⚠️ 后端在网关状态初始化时构建一次 HTTP 客户端 ⇒ **切换后需重启应用生效**。
   */
  upstream_via_proxy: boolean;
}


/* ─────────── 模型降级链（P13）───────────
   与后端 `crates/buddy-switch-gateway/src/model_fallback.rs` 逐字对应。
   ★ 备选的**健康态由后端派生**（`TargetView.state`），前端不自己算 ——
     否则卡片上的点和账号池里的点会在两个时刻各自计算，出现「这边绿那边黄」。 */

/** 可触发降级的上游事件（**白名单**）。 */
export type FallbackTrigger =
  | "gate"
  | "model_rate"
  | "model_blocked"
  | "server"
  | "timeout"
  | "not_found";


/** 备选模型的实时健康态。 */
export type FallbackTargetState = "healthy" | "gated" | "disabled" | "unknown";


export interface FallbackTargetView {
  model: string;
  /** 该目标所在的作用域（`wb-cn` / `wb-global` / `trae-cn` …）。 */
  scope: string;
  state: FallbackTargetState;
  /** 闸门剩余秒数（仅 `state === "gated"` 时有值）。 */
  gated_for_secs: number | null;
  /**
   * 目标相对主模型**缺**的能力（目前只有 `"image"`）。
   * 只表达「主模型明确支持、目标明确不支持」，任一侧未知就不写。
   */
  caps_lost: string[];
}


export interface FallbackChainView {
  from: string;
  targets: FallbackTargetView[];
  triggers: FallbackTrigger[];
  enabled: boolean;
}


/** 一条降级事件（进程内环形缓冲，**不落盘、不参与统计**）。 */
export interface FallbackEvent {
  /** 作用域（`wb-cn` / `trae-cn` …）：流水按作用域分，不混三个平台。 */
  scope: string;
  at_ms: number;
  from: string;
  path: string[];
  /** 触发原因的稳定标识（`model_gate` / `model_rate` / …）。 */
  reason: string;
  account: string;
  ms: number;
  result: "degraded" | "failed" | "blocked";
}


/** `get_model_fallback` / `save_model_fallback` 的返回。 */
export interface ModelFallbackView {
  scope: string;
  enabled: boolean;
  chains: FallbackChainView[];
  /** 生效上限（含主模型共 `max_targets + 1` 跳）。 */
  max_targets: number;
  /** 基线触发条件：卡片上**只标注超出这部分**的增量。 */
  baseline: FallbackTrigger[];
  /** 最近的降级事件（新的在前）。只有最近 N 条，**不是统计口径**。 */
  events: FallbackEvent[];
}


/** 保存时的提交形状（与后端 `ScopeFallback` 一致）。 */
/**
 * 一个备选目标：**哪个作用域**的**哪个模型**。
 *
 * `scope` 省略 / `null` = 与入口同作用域（绝大多数情况）。
 * 显式指定时可以跨区域（`wb-cn` → `wb-global`）—— 同平台跨区域在 WB 中继里
 * 靠「换 region」实现，协议一致；跨平台（`wb-cn` → `trae-cn`）暂不支持执行，
 * 卡片会按 `scope` 标注。
 */
export interface FallbackTargetInput {
  scope?: string | null;
  model: string;
}


export interface ScopeFallbackConfig {
  enabled: boolean;
  chains: Record<
    string,
    { targets: FallbackTargetInput[]; triggers: FallbackTrigger[]; enabled: boolean }
  >;
}


/** 某个本地日的降级计数。 */
export interface FallbackDayCount {
  date: string;
  degraded: number;
  failed: number;
}


/**
 * 近 N 天的降级统计（来自**落盘账本**，不是环形缓冲）。
 *
 * `total` 只统计 `degraded` + `failed` —— `blocked`（按规则没降级）不进分母，
 * 否则「成功率」会把压根没降级的事故算进去。
 */
export interface FallbackStats {
  scope: string;
  days: FallbackDayCount[];
  total: { degraded: number; failed: number };
}


/** 预演的一步。 */
export interface FallbackPreviewStep {
  model: string;
  role: "primary" | "target";
  action: "try" | "skip_disabled" | "skip_gated";
  gated_for_secs: number | null;
}


/** `preview_model_fallback` 的返回（纯计算，零副作用）。 */
export interface FallbackPreview {
  ok: boolean;
  scope: string;
  steps: FallbackPreviewStep[];
}


/**
 * 网关运行状态（gateway_status 返回，规范形状）。
 * 后端原始字段（GatewayStatusView，snake_case）经 `normalizeGatewayStatus` 归一化后填充：
 * addr 为实际监听地址（由后端 `addr` / 兼容旧字段 `bind_addr` 归一），
 * allowNonLoopback 为是否允许非回环监听（由 `allow_non_loopback` 归一）。
 */
export interface GatewayStatus {
  /** 配置中的启用开关（与 GatewayConfig.enabled 同步）。 */
  enabled: boolean;
  /** 网关进程是否实际在监听。 */
  running: boolean;
  /** 实际监听地址，如 "127.0.0.1" / "0.0.0.0"。 */
  addr: string;
  /** 实际监听端口。 */
  port: number;
  /** 是否允许非回环（局域网）监听。 */
  allowNonLoopback: boolean;
  /**
   * 后端返回的**根地址**（源自 snake_case `base_url`，形如 `http://127.0.0.1:57891`，**不含 `/v1`**）。
   *
   * ★ OpenAI 系 Base URL 由前端派生（`lib/gateway-url.ts` 的 `gatewayOpenAiBaseUrlFrom`），
   * 不要直接把本字段粘给 OpenAI 客户端 —— 少一层 `/v1` 必然 404（#165）。
   */
  baseUrl?: string;
  /**
   * **最近一次请求失败**的可读原因（源自 snake_case `last_error`；`null` = 还没失败过）。
   *
   * 与 Trae 的 `TraeGatewayStatus.lastError` 同名同义 —— 两侧网关卡展示同一块信息。
   * （原先这里有个 `error` 字段，后端**从不产出**、前端**从不读取**，已删。）
   */
  lastError?: string | null;
  /** 账号池五态计数，**按版本分家**（键恒为 `cn` / `global`）。 */
  pools?: Record<Region, GatewayPoolSummary>;
  /** 逐账号状态（含 `realm`，前端按版本过滤）。 */
  accounts?: GatewayPoolAccount[];
  /** 逐账号「为什么不能路由」，供排查「没有可用账号」。 */
  diagnose?: string[];
}


/**
 * 账号池五态计数（**WorkBuddy 与 Trae 共用**：同一张 `AccountPoolCard` 读它）。
 *
 * 五态互斥且穷尽。`expired` 只有 Trae 侧会产出 —— WorkBuddy 池不存积分有效期，
 * 没有判据就不造数，卡片也因此不渲染该格（见 `AccountPoolCard` 的 `tiles`）。
 */
export interface GatewayPoolSummary {
  total: number;
  available: number;
  cooling: number;
  disabled: number;
  /**
   * **凭据已失效**（`needs_relogin`）的账号数（issue #297，互斥态）。
   *
   * 与 `disabled` 分开计：处置不同 —— 这个要重新登录，那个是池内治理禁用。
   * 目前只有 WorkBuddy 侧产出；缺失时按 0（不渲染该格）。
   */
  needsRelogin?: number;
  expired: number;
  zeroCredits: number;
  totalCredits: number;
  /**
   * **账号本身可用、但有模型级冷却**的条目数（目前只有 Qoder 侧产出）。
   *
   * 上游 429 按**模型**报 ⇒ 一个账号可能「对 A 模型冷却、对 B 模型仍可服务」；
   * 它与账号级 `cooling` **正交**，因此单独一格（`QODER_POOL_TILES`）。
   * 其余平台没有这一维 ⇒ 缺失时按 0 处理（不渲染该格）。
   */
  modelCooling?: number;
  /**
   * **用户显式排除**的账号数（互斥第六态）。
   *
   * 必须从 `available` 里扣掉：否则卡片说「4 可用」而实际只能选中 3 个 ——
   * 数字与事实不符（本仓对「同一个量显示成两个互相矛盾的值」零容忍）。
   */
  excluded?: number;
  /**
   * **状态可用、但在途已满**的账号数（**正交计数，已含在 `available` 里**）。
   *
   * 与 `excluded` 是同一个「数字必须自洽」的问题：缺了它，卡片会说「4 可用」，
   * 而此刻 4 个都在跑满并发 —— 这正是 PR #41 那个「三个 0 却说 0 个可用」的坑。
   *
   * ⚠️ 目前**只有** WorkBuddy 侧的 `Pool::summary` 产出（Trae / Qoder 池无在途治理 ⇒
   * 缺失按 0 处理）。卡片**暂不渲染**这一格（现有五格 + 排除已占满横向空间，
   * 真要展示需先设计「瞬时态」的视觉语言，不能和故障态混排）。
   */
  inFlightFull?: number;
}


/** 池内单个账号的可路由状态（两侧同形）。 */
export interface GatewayPoolAccount {
  uid: string;
  name: string;
  status: "available" | "cooling" | "disabled" | "needs_relogin" | "expired" | "no_credits" | "excluded";
  /** 剩余积分；`null` = 尚未刷新过（未知），显示为「—」。 */
  credits: number | null;
  cooldownReason?: string | null;
  cooldownUntil?: number | null;
  cooling?: boolean;
  disabled?: boolean;
  /** 仅 WorkBuddy：所属版本，前端据此把一个池拆成两张卡。 */
  realm?: Region | "unknown";
  /** 仅 Trae：积分到期时刻。 */
  creditsExpireAt?: number | null;
  /** 仅 Trae：设备标识掩码。 */
  deviceIdMasked?: string | null;
  /**
   * **用户显式排除**（硬约束：自动选号 / 兜底 / 粘性 / 指定全跳过）。
   *
   * 与 `disabled` 的区别：禁用 = 这个号坏了（需人工恢复）；排除 = 用户不想让网关用它。
   * 它是**互斥第六态**（`status` 会是 `excluded`），卡片的五格计数因此要加一格。
   */
  excluded?: boolean;
  /** 排除备注（为什么排除）。 */
  excludedNote?: string | null;
  /**
   * 凭据已失效（`needs_relogin`，issue #297）。与 `disabled` 分开：
   * 这个要**重新登录**，那个是池内禁用；选号按它硬过滤。
   */
  needsRelogin?: boolean;
  /** 在途请求数（`null`/缺失 = 未上报）。 */
  inFlight?: number;
  /**
   * **模型级冷却**（`model → 解冻时刻 ms`）——「经网关真实流量打出来的」模型级限流。
   *
   * 前端「限流探测」矩阵的**被动底色**用它：池冷却 + 客户端台账（`client_limits`）。
   * 后端（WB 侧 `Pool::status_list`）**只发 `until_ms > now` 的**（过期的不外发）；
   * Trae / Qoder 侧暂无该字段 ⇒ 归一化缺省 `{}`（老后端 / 演示站不炸）。
   */
  modelCoolings?: Record<string, number>;
  /**
   * 同一份冷却数据的**带来源**版本（issue #88 缺口 4.1）。
   *
   * `modelCoolings` 只给解冻时刻，用户分不清那是**上游声明的**还是**本仓兜底猜的**
   * （拿不到上游墙钟时冷 `probe_fallback_ms`，默认 10 分钟）—— 两者对排查的含义相反：
   * 前者该等，后者该怀疑是不是配大了。
   *
   * Trae / Qoder 侧暂无该字段 ⇒ 缺省 `{}`，徽标回落 `modelCoolings`。
   */
  modelCooldownDetails?: Record<
    string,
    {
      /** 解冻时刻（ms）。 */
      untilMs: number;
      /** 上游声明的重置时刻（ms）；`0` = 上游没给。 */
      resetAtMs: number;
      /**
       * 上游**文案**里声明的重置时刻（ms）；`0` = 未声明。
       *
       * 与 `resetAtMs` 的区别：后者在「上游没给结构化墙钟」时会被本仓算出的兜底值
       * 覆盖（`fallback === true` 就是那种情况），所以它回答不了「上游说几点恢复」。
       * 本字段只来自文案解析，**不参与冷却计算** —— 徽标优先显示它
       * （「上游称 16:26 重置」），否则显示兜底时刻（「约 11:12 重试」）。
       */
      upstreamResetAtMs: number;
      /** 由 `resetAtMs === 0` 推出：`true` = 本仓兜底时长，不是上游说的。 */
      fallback: boolean;
      reason: string;
      /** `11102` 封禁的累计次数（退避指数）；`6004` 限流恒 0。 */
      hits: number;
    }
  >;
}


/**
 * API Key 记录（列表脱敏返回，不含 `hash`）。字段名与后端 `masked()` 输出一致。
 *
 * `plaintext` 只有用户选「保存到本软件」之后才有值 —— 没存的 Key 为 `null`，列表不出眼睛。
 */
/* ─────────── 密钥策略（issue #76）───────────
   定义放在 `types.ts` 而非 `api.ts`：`api.ts` 已经 import 本文件（单向），
   反向 import 会成环。两项策略：**用量配额**（单位 × 周期）与
   **可访问账号**（全部 / 指定白名单，账号 uid 与分组 id 取并集）。 */

/** 配额模式：不限额 / 限额（默认不限额 = 改造前行为）。 */
export type QuotaMode = "unlimited" | "limited";

/** 计量单位：token（LLM）/ 请求数（业务代理没有 token 可计）。 */
export type QuotaUnit = "token" | "request";

/** 重置周期：不重置（累计）/ 每日 / 每周 / 自然月。 */
export type QuotaPeriod = "none" | "daily" | "weekly" | "monthly";

/** 账号范围：全部 / 指定白名单。 */
export type ScopeMode = "all" | "selected";


export interface ApiKeyRecord {
  id: string;
  name: string;
  region: Region;
  /* ── 策略（issue #76）—— 全部可选 ⇒ **旧台账零迁移**：
       缺字段按「改造前的行为」解读（不限额 / 全部账号）。
       前端不猜：调用方一律先过 `normalizeKeyPolicy` 补默认值。 ── */
  quotaMode?: QuotaMode;
  quotaLimit?: number;
  quotaUnit?: QuotaUnit;
  quotaPeriod?: QuotaPeriod;
  scopeMode?: ScopeMode;
  scopeAccounts?: string[];
  scopeGroups?: string[];
  /** 可辨识前缀，如 "sk-wb-a1b2"。 */
  prefix: string;
  /**
   * ★ E3：尾部 4 位（如 "9f3c"）。列表显示 `prefix••••••••suffix`。
   * 旧台账无此字段 ⇒ 空串 ⇒ 展示层**省略尾部**（不报错、不补造）。
   */
  suffix?: string;
  /**
   * ★ 2026-11-04：完整明文。旧台账（或改造前创建的 Key）没有该字段 ⇒ `null`，
   * 列表里**不渲染眼睛按钮**（看不到完整值，也不补造）。
   */
  plaintext?: string | null;
  createdAt: number;
  revokedAt: number | null;
  revoked: boolean;
  lastUsedAt: number | null;
}


/**
 * 创建 API Key 的返回。
 *
 * ★ 2026-11-04：明文**只随本次响应返回**，创建时后端不落盘。前端拿到后立刻弹
 * 「保存到本软件 / 自行保存」面板 —— 用户选前者才调 `save_*_api_key_plaintext` 写进台账。
 */
export interface CreateApiKeyResult {
  ok: boolean;
  /** 本次创建的完整明文（自定义密钥时即用户输入值）。 */
  key?: string;
  /** 创建后可直接加入列表的记录（此时 `plaintext` 为 `null`，用户保存后才会有值）。 */
  record?: ApiKeyRecord;
  error?: string;
}


/** 模型目录来源标注。 */
export type CatalogSource = "live" | "cached" | "builtin";


export interface CatalogModel {
  id: string;
  name: string;
  context_window: number;
  /** 默认档（上游 `contextWindow.defaultLength`）；缺省 = 没有默认档。 */
  context_window_default?: number | null;
  /** 上限档（后端 `snapshot_view` 输出；与 `context_window` 在旧响应里同值）。 */
  context_length_max?: number | null;
  max_tokens: number;
  /**
   * 是否支持图片输入（issue #101）。
   *
   * ⚠️ **可能整个字段不存在** —— 上游没声明、用户也没手动指定时后端不下发该字段
   * （Trae / Qoder 的清单根本没有这个信息）。判据请走 `lib/model-image.ts` 的
   * `resolveImageCap()`，别在这里 `?? false`（那会把「不知道」说成「不支持」）。
   */
  supports_images?: boolean | null;
  /** 能力的来源：`upstream`（上游目录）/ `override`（本页手动指定）/ `null`（未声明）。 */
  image_input_source?: "upstream" | "override" | "known" | null;
  /** 积分倍率**原文**（`x0.79` / `x0.34 credits` 三种写法并存）。 */
  credits?: string | null;
  /** 积分倍率数字（后端已归一）；`null` = 上游没给。渲染一律用这个，别自己剥 `x`。 */
  credits_rate?: number | null;
  badges: string[];
  free: boolean;
  /**
   * 支持的思考档位（后端已把「上游声明 > 内置静态表」合并好，保序）。
   *
   * 空数组 = 两边都没数据 ⇒ 界面对该模型显示 `—`，**不猜**。
   */
  reasoning_efforts?: string[];
  /** 默认档位；不在 `reasoning_efforts` 里时后端已丢弃（不会出现「选了就被降级」的档）。 */
  default_effort?: string | null;
  /**
   * 档位来源：`"upstream"` = 上游目录声明（权威）；`"static"` = 网关内置档位表
   * （**可能落后于官方客户端**，必须在 tooltip 里写明）；`null` = 两处都没有。
   */
  efforts_source?: "upstream" | "static" | null;
}


export interface CatalogSnapshot {
  region: Region;
  source: CatalogSource;
  fetched_at: number | null;
  models: CatalogModel[];
  /** 降级说明（如「上游接口可能已变更」）。 */
  note?: string | null;
  /** 目录变更版本：当前模型条数（目录增删即变），供前端比对 / 提示。 */
  revision?: number;
  /** 目录最近更新时间（毫秒），对齐 `fetched_at`。 */
  updatedAt?: number | null;
}


/**
 * 模型行（P11 §3.4）= 上游清单（**派生** `available`）∪ 用户偏好（**存储** `disabled`）。
 *
 * ## 两个维度正交（P11 的灵魂）
 *
 * - `available` 是**上游事实**（这个模型事实上能不能调），**派生、不落库**：
 *   WorkBuddy 侧「在清单里即 `true`」（无「非可服务」概念）；
 *   Trae 侧 = 「该模型 ∈ 网关对外清单（`servable_entries`）」。
 * - `disabled` 是**用户偏好**（用户主动把它从暴露清单里拿掉），来自后端独立存储
 *   （按 region 分家，与 `/v1/models` 过滤、调用拒绝**同源**）。
 *
 * 两者**不得压成一个字段** —— 压了之后「上游不可用」与「你自己禁用了」就分不清
 * （四组合：可用·启用 / 可用·禁用 / 不可用·启用 / 不可用·禁用）。
 *
 * ⚠️ **不新增 `available` 到 `CatalogModel`**：它是派生，落库会引入第二份真相。
 */
export interface GatewayModelRow {
  /** 模型 id（调用时真正要传的名字）。 */
  id: string;
  /** 展示名。 */
  name: string;
  /** 归属作用域。**UI 只渲染当前 region（决策 #1）⇒ 不渲染「归属」列**；
   *  保留字段供按 region 键控与未来跨 scope 渲染。 */
  scope: Scope;
  /** 上游事实：能不能调（**派生**，不落库）。WB 恒 `true`；Trae = ∈ servable_entries。 */
  available: boolean;
  /** 用户偏好：是否被禁用（来自后端存储）。 */
  disabled: boolean;
  /**
   * 上下文窗口（token）：WB 取官方目录 `context_window`；Qoder 取 `max_input_tokens`；
   * Trae 取官方目录的 `dev/max`（由 `/v1/models` 给出）。未知 / 不适用为 `null`。
   */
  context_window?: number | null;
}


/**
 * 暴露计数：`available && !disabled` —— 与出口 ①（`GET /v1/models`）**同源**。
 *
 * 出口 ① 的语义是「**可用的**模型清单」：不可服务（`available=false`）与被禁用的
 * 都**不出现**。因此这里算的 `served` 就是外部客户端在 `/v1/models` 实际会看到的条数。
 *
 * ⚠️ 口径**只能有一处**：本函数是唯一实现，两个模型页（WB / Trae）都调它 ——
 * 页面里各写一份 `filter(...).length` 就是「计数与出口 ① 会漂移」的种子。
 */
export function servedCount(rows: GatewayModelRow[]): { served: number; total: number } {
  let served = 0;
  for (const row of rows) {
    if (row.available && !row.disabled) served += 1;
  }
  return { served, total: rows.length };
}


/**
 * 限流探测：**单格**输出状态（与后端 `buddy_switch_gateway::model_probe::ProbeState`
 * 的 serde 序列化名逐字一致）。
 *
 * ★★ **只有前三档算「限流」**。`no_credits`（402 / 余额不足）与 `auth_dead`（登录失效）
 * 必须**分列** —— 把「没积分」报成「限流」会让用户去傻等解锁（`client_limits` 已踩过这个坑）。
 */
export type ModelProbeState =
  | "ok"
  | "rate_limited_model"
  | "rate_limited_account"
  | "model_blocked"
  | "no_credits"
  | "auth_dead"
  | "model_unavailable"
  | "upstream_error"
  /** 上游排队（Qoder `10605`/`isQueued`）：等一下就好，**不是限流、不是凭据失效**。 */
  | "upstream_queued"
  | "transport_error"
  | "skipped";


/** 探测作业阶段。`idle` = 从未跑过（此时整个快照**只有** `phase` 字段）。 */
export type ModelProbePhase = "idle" | "running" | "done" | "cancelled";


/** 探测矩阵的一格：某「账号 × 模型」的实判结果。 */
export interface ModelProbeCell {
  uid: string;
  nickname: string;
  model: string;
  state: ModelProbeState;
  http_status: number;
  /** 上游声明的重置时刻（**配额窗口**，非解锁时刻）；上游没给 ⇒ `null`。 */
  reset_at_ms: number | null;
  /**
   * **展示专用**的上游声明重置时刻：`reset_at_ms` 为空时，从上游文案
   * （`… will reset at 2026-10-28 15:33:19 UTC+8 …`）解析出的那个时刻。
   *
   * ★★ **不参与回填**（后端 `probe_outcome_of` 只读 `reset_at_ms`）：文案里的时刻是
   * **配额窗口重置**、不是解锁时刻，拿它当冷却时长会把号冷掉几小时甚至一天。
   * 界面显示时要标明来源（`resetHint`），不要写成「已恢复」。
   */
  upstream_reset_at_ms?: number | null;
  /**
   * 这一格**实测的时刻**（落盘台账里也保留）。
   *
   * ⚠️ 不要拿作用域的 `updated_at_ms` 顶替：那是「本作用域最近一次有格变化」，
   * 给某一行用会把三天前探的格标成刚刚探过。
   * `0` / 缺失 = **老台账**（该版本没记）⇒ 界面显示「时间未知」，不编。
   */
  probed_at_ms?: number;
  /** 上游返回原文（**不可信输入**：控制字符 / ANSI / 标记都可能出现，UI 必须纯文本渲染）。 */
  reason: string;
  latency_ms: number;
}


/**
 * 一次探测作业的快照（`probe_status` 返回）。
 *
 * ⚠️ `scope` 及其余字段**仅在** `running` / `done` / `cancelled` 时存在；`idle` 时后端
 * 只返回 `{ phase: "idle" }` ⇒ 调用方应把它当作 `{ phase: "idle" } | ModelProbeJob`
 * 联合类型处理（`probeStatus(scope)` 已如此声明），**不要**在 `idle` 分支强读 `scope`。
 */
export interface ModelProbeJob {
  /** 作用域字面量（`"wb-cn"` … `"qoder-global"`）。 */
  scope: string;
  phase: ModelProbePhase;
  started_at_ms: number;
  finished_at_ms: number | null;
  /** 总格数（可能因上限被截断）。 */
  total: number;
  /** 已探格数。 */
  done: number;
  /** 正在探的「账号 · 模型」。 */
  current: string;
  /** 是否因上游上限被截断（**如实上报**，不静默丢）。 */
  truncated: boolean;
  adopt: boolean;
  /** 回填：置了几条冷却。 */
  adopted_added: number;
  /** 回填：清了几条（`ok` 的格）。 */
  adopted_cleared: number;
  /**
   * 回填的**逐条明细**（方案 §5.3「回填反馈」要求可展开看明细）。
   *
   * ⚠️ 它由**后端记录**，不要拿 `cells` 反推 —— 反推结果与 `adopted_added` /
   * `adopted_cleared` 计数可能不一致（例如该模型早已冷却到更晚的时刻）。
   */
  adopted: ModelProbeAdoptRecord[];
  cells: ModelProbeCell[];
}


/**
 * 某作用域的**实测台账**（`probe_ledger` 返回）：这些格**最近一次**的实判，跨重启保留。
 *
 * 与 `ModelProbeJob` 的分工：
 *
 * | | `ModelProbeJob`（`probe_status`） | 本类型（`probe_ledger`） |
 * |---|---|---|
 * | 是什么 | **本轮作业**（进度 / 相位 / 本次回填） | 这些格**最近一次**的实判 |
 * | 生命周期 | 进程内单槽，新作业覆盖 | 落盘 `probe_results.json`，按作用域累积 |
 *
 * ⚠️ 没有 `phase`：**空 `cells` 就是没探过**（不要把「没记录」渲染成「可用」）。
 */
export interface ModelProbeLedger {
  /** 作用域字面量（后端原样回显，可用于交叉校验）。 */
  scope: string;
  /** 最近一次写入时刻（毫秒）；从来没有记录时为 `null`。 */
  updated_at_ms: number | null;
  cells: ModelProbeCell[];
}


/** 回填的一条明细：某个账号的某个模型被置 / 被清。 */
export interface ModelProbeAdoptRecord {
  uid: string;
  nickname: string;
  model: string;
  /** `"added"` = 置了冷却；`"cleared"` = 清掉了冷却。 */
  action: "added" | "cleared";
  /** 回填**之后**该模型的冷却截止（`"cleared"` 恒为 `0`）。 */
  until_ms: number;
}


/** 账号选择策略（按 region 各自独立配置）。 */
export type AccountStrategy =
  | { kind: "current" }
  | { kind: "pinned"; account_id: string }
  | { kind: "max_credits" }
  /**
   * 随机：在**合格候选**内均匀抽签（不看权重）。
   *
   * 与「自动择优」的区别：自动择优是**有偏**的（积分多 / 闲置久的号更容易被选中），
   * 用户要「把额度平均分摊到几个号」时只有均匀抽签满足得了。
   * 排除 / 禁用 / 冷却 / 模型冷却 / 在途满**照样生效** —— 只影响「在合格候选里挑谁」。
   *
   * ⚠️ 三个平台**都必须**能选它：后端 `account_strategy::AccountStrategy::Random`
   * 是共用枚举，前端少一个选项 = 该能力在这一平台静默消失（见
   * `check-scope-registry.cjs` 的「三平台策略选项一致」）。
   */
  | { kind: "random" }
  /**
   * 顺序（issue #102）：**粘住当前账号**，只有它不可用时才换下一个。
   *
   * 与 `random` 的目的正好相反：随机把额度摊开，代价是同一段对话的上下文
   * 反复落到不同账号上、上游前缀缓存全 miss（用户报「token 消耗过快」）。
   * 排除 / 禁用 / 冷却 / 模型冷却 / 在途满**照样生效**。
   */
  | { kind: "sequential" };


/** 某 region 的策略 + 当前选用账号（selected 与 AccountMeta 同构）。 */
export interface AccountStrategyView {
  region?: Region;
  strategy: AccountStrategy;
  selected: AccountMeta | null;
  error?: string | null;
  note?: string | null;
}


/** 各 region 策略视图。 */
export type AccountStrategyMap = Record<Region, AccountStrategyView>;


/** 网关请求日志（仅元数据；默认不记录正文）。字段名与后端 logging 输出一致。 */
export interface GatewayLogEntry {
  ts: number;
  endpoint: string;
  method: string;
  region: Region;
  /**
   * ★ issue #76：调用方的 API Key id。
   *
   * - `null` = 无 Key 的调用（本地直连 / 管理面探测）；
   * - **`undefined` = 升级前写入的老条目**（那时还没有这个键）——
   *   两者语义不同：前者「确实没有 Key」，后者「不知道」。统计时不要把 `undefined`
   *   合并进「无 Key」，否则历史数据会凭空多出一批「匿名调用」。
   */
  keyId?: string | null;
  /**
   * ★ `keyId` 属于哪套台账（`"wb"` / `"trae"` / `"qoder"` / `"unified"`）。
   *
   * 统一网关转发来的请求，日志里记的是**网关那把 Key** —— 与本产品线的 Key id
   * 混在同一字段。`null` = 老条目 / 无 Key；`undefined` = 升级前的日志。
   */
  keyScope?: string | null;
  /** §5.5 观测字段：来源命名空间（平台完整 scope / external 短名 / 接入源或供应商 id）；旧日志缺键。 */
  namespace?: string | null;
  /** §5.5 观测字段：来源类别（"platform" | "external" | "upstream" | "provider"）；旧日志缺键。 */
  sourceKind?: string | null;
  /**
   * C4 会话标识（统一网关 `log_session_id` 开启时写入；默认关）。
   *
   * - `undefined` = 开关未开启 / 老条目 / 请求未带会话头或 body 字段；
   * - 只用于「按 session 聚合」，**不记录正文**。
   */
  sessionId?: string | null;
  account: string | null;
  model: string | null;
  status: number;
  /**
   * **上游首字节延迟**（TTFB，毫秒）。
   *
   * ⚠️ 这不是整次请求的总耗时 —— 总耗时是 `totalMs`。两者在流式场景下能差
   * **10~100 倍**（实测同一批请求 TTFB 数百 ms、总耗时 8.7 s 以上），
   * 合并成一个字段会让日志页看起来像性能回退。
   */
  latencyMs: number;
  /**
   * **整次请求总耗时**（毫秒，流结束 / 响应体读完）。
   *
   * 可选：改造前的旧日志没有这个字段（那时流式条目只有 TTFB）。
   */
  totalMs?: number | null;
  promptTokens?: number | null;
  completionTokens?: number | null;
  /**
   * ★ issue #154：命中上游前缀缓存的输入 token（与后端 `cachedTokens` 同源）。
   * `null` = 上游未返回；`undefined` = 旧日志。看板缓存命中率按此字段复算。
   */
  cachedTokens?: number | null;
  /**
   * **上游上报的积分消耗**（`usage.credit`）。
   *
   * 改造前的旧日志没有这个字段（那时 `RequestMeta` 不记 credit）⇒ 可选。
   * `0` = 上游没带（不是免费），`undefined` = 旧日志（不知道）。
   */
  credit?: number | null;
  stream: boolean;
  /**
   * ★ issue #129：**流中途被判失败**时的错误摘要（上游原文，含账号名 / 状态码）。
   *
   * - `null` = 这次请求正常结束；
   * - `undefined` = 升级前写入的老条目（那时还没有这个键）。
   *
   * 为什么要单独一个字段：流式条目的 `status` 在写日志那一刻已经定成 200
   * （上游响应头到达时就写了），**事后断流改不回来** —— 所以后端在开关开启时
   * 会用这个字段把 `status` 改成真实的 429 / 502 并附上原因。缺了它，
   * 一次「账号在流中途挂掉」在日志页会显示成**成功的 200 请求**。
   */
  error?: string | null;
  /**
   * ★ 本轮**换号链**：每次尝试的账号 / uid / 上游状态 / 原因。
   *
   * - `[]` = 本次零换号（第一次就成功）；
   * - `undefined` = 升级前写入的老条目。
   *
   * 与 `error` 的分工：`error` 只在失败时非空，而 `attempts` **成功请求也有** ——
   * 「这次为什么走了三个号才成」此前在日志里完全查不到。
   */
  attempts?: GatewayLogAttempt[];
  /**
   * ★ 选号**原因**（`kept_session_account` / `initial_selection` …）。
   *
   * `null`/`undefined` = 未开启 `BUDDY_SWITCH_DIAG_SESSION_ROUTING`（默认关闭）。
   * 开启后与 `attempts` 配合，能回答「为什么是它、为什么不是别的号」。
   */
  selectionReason?: string | null;
  /**
   * ★ 调用方 trace id（`x-trace-id` 头透传）。与决策台账按 `traceId` 对齐：
   * `null`/`undefined` = 老条目 / 无头部。
   */
  traceId?: string | null;
  /**
   * ★ C2：本次请求的选号决策台账记录（`route_decisions.jsonl` 一行，按 traceId 对齐）。
   *
   * `null`/`undefined` = 该请求未带出决策记录（老条目 / 后端尚未写台账）。
   * 用于请求详情回答「为什么是这个号 / 排除了谁」。
   */
  decision?: RouteDecisionRecord | null;
  /**
   * ★ 出站耗时拆解（移植 magpie `gateway/nettrace.go` 的可观测子集）。
   *
   * 仅上游账本 / API Key 供应商两条来源采集并写入；老条目 / 其它来源没有这个键
   * （缺字段 = 未采集，不写 0 冒充）。
   */
  timing?: GatewayLogTiming | null;
}

/** 一次请求的阶段耗时（毫秒；与后端 `timing::log_value` 同源）。 */
export interface GatewayLogTiming {
  /** 网关自有耗时（headMs - queueMs - upstreamMs，下限 0）。 */
  ownMs: number;
  /** 等待来源 / 账号并发与 RPM 闸的耗时。 */
  queueMs: number;
  /** 发出请求 → 收到上游响应头（含网络与厂商处理）。 */
  upstreamMs: number;
  /** 请求进入统一入口 → 收到上游响应头（TTFB）。 */
  headMs: number;
  /** 整次请求总耗时（流式到流结束）。 */
  totalMs: number;
  /** 尝试的候选次数（含失败换号；至少 1）。 */
  asks: number;
}


/** 选号决策台账里的一个候选（与后端 `route_recording::DecisionCandidate` 同源）。 */
export interface RouteCandidate {
  uid: string;
  weight: number;
  excluded: boolean;
  reason: string | null;
}


/** 路由规则命中（与后端 `route_decision::RuleHit` 同源）。 */
export interface RouteDecisionRuleHit {
  id: string;
  order: number;
}


/** 中间件链审计记录（只记字段路径，不记值；与后端 `route_decision::MiddlewareRecord` 同源）。 */
export interface RouteDecisionMiddlewareRecord {
  id: string;
  hook: string;
  ms: number;
  fields: string[];
}


/** 故障转移事件（与后端 `route_decision::FailoverEvent` 同源）。 */
export interface RouteDecisionFailoverEvent {
  from: string | null;
  to: string | null;
  reason: string;
}


/** 选号决策记录（`<home>/<scope>/route_decisions.jsonl` 的一行）。 */
export interface RouteDecisionRecord {
  traceId: string;
  ts: number;
  model: string;
  policy: string;
  sticky: boolean;
  chosen: string | null;
  candidates: RouteCandidate[];
  failover: boolean;
  /** 以下字段为可选的 S0/S1 增量，旧台账缺省不返回。 */
  client?: string | null;
  group?: string | null;
  rules?: RouteDecisionRuleHit[];
  middleware?: RouteDecisionMiddlewareRecord[];
  stickyReason?: string | null;
  privacyMasked?: number | null;
  failoverEvents?: RouteDecisionFailoverEvent[];
}


/** 换号链的一环（与后端 `error::UpstreamAttempt` 的 `to_value` 同源）。 */
export interface GatewayLogAttempt {
  account: string;
  uid: string;
  /** 上游 HTTP 状态（`0` = 传输层错误 / 未发出请求）。 */
  status: number;
  reason: string;
}


/**
 * P12 · C 路（base URL 重定向）的状态视图。
 *
 * ⚠️ `verified` **恒为 `false`** —— 应用**不校验**代理是否真的生效（只反映本地标记）。
 * `mode` 在 C 路是 `"c-redirect"`（**不是「中间人」**，不许含糊）。
 */
export interface ProxyStatus {
  enabled: boolean;
  /** 恒 `false`：应用**不校验**（前端文案必须如实，不许暗示"已验证生效"）。 */
  verified: boolean;
  mode: "c-redirect";
  /** 网关本机基址（C 路让客户端 `endpoint` 指向它）。 */
  gatewayBase: string;
  /** 白名单域（兜底行是「其它全部域名 → 直连」）。 */
  domains: string[];
  /**
   * 网关**实际转发**的业务路径前缀（P12 T03）—— 与网关 404 判定**同一份来源**。
   * ⚠️ 它**不是**给用户看的"域名表"，而是**诊断信息**（说明网关到底认哪些路径）。
   */
  bizPaths: string[];
  /** 要引导用户设置的**客户端设置键**（应用**只显示**，由用户手动设）。 */
  setting: { key: string; value: string };
  /**
   * ★ E1：开启态 KPI（`P12-ARCH.md` §3.2 契约）。
   *
   * ⚠️ **诚实边界**：`known === false` 表示「台账读不到 / 今天还没记过」——
   * 此时 `todayRequests` / `switches` 是 `null`，界面**必须显示「—」，不得当 0**。
   * 0 的含义是「今天确实一次都没走过」，与「不知道」是两件事。
   */
  stats?: {
    todayRequests: number | null;
    switches: number | null;
    /** 恒 `0`：网关只记元数据、**不落盘请求正文**（D29 承诺，不是统计值）。 */
    persistedBodies: 0;
    known: boolean;
  };
}


// ---------------------------------------------------------------------------
// 运行日志（本工具**自身**的日志；排查问题用）
// ---------------------------------------------------------------------------

/** 日志级别（与 core `runtime_log::Level::as_str()` 逐字一致）。 */
export type RuntimeLogLevel = "error" | "warn" | "info" | "debug";


/** 一条运行日志。 */
export interface RuntimeLogEntry {
  /** 毫秒时间戳；时间解析失败的行走 `0`（仍保留，不丢行）。 */
  ts: number;
  /** `YYYY-MM-DD HH:MM:SS.mmm`（原样展示，不二次格式化）。 */
  time: string;
  level: RuntimeLogLevel;
  /** 来源标签：`gateway` / `switch` / `trae` / `panic` …；可能为空串。 */
  scope: string;
  message: string;
}


/** 运行日志的查询参数（全部可选；与 `get_trae_logs` 同形，前端复用同一套筛选器）。 */
export interface RuntimeLogQuery {
  /** 最低级别（含本级及更严重）。 */
  level?: RuntimeLogLevel;
  /** `YYYY-MM-DD`；`undefined` = 全部保留日期。 */
  date?: string;
  /** 大小写不敏感，匹配 `scope` 与 `message`。 */
  keyword?: string;
  /** 返回条数上限（后端缺省 500、上限 2000）。 */
  limit?: number;
}


/**
 * 运行日志响应（`runtime_logs`）。
 *
 * ⚠️ `counts` 统计的是**过滤前**各级别条数：它回答「一共有多少」，而 `entries` 是
 * 「筛完剩下多少」—— 两者不同，界面要分开表述（否则「筛了 error 还显示 30 条」）。
 */
export interface RuntimeLogsResponse {
  /** 按时间**降序**（最新在前）。 */
  entries: RuntimeLogEntry[];
  /** 过滤后的总条数（可能大于 `entries.length`，因为被 `limit` 截断）。 */
  total: number;
  truncated: boolean;
  limit: number;
  /** 可选日期，倒序（最新在前）。 */
  dates: string[];
  counts: Record<RuntimeLogLevel, number>;
  /** 当前进程生效的日志级别（来自 `BUDDY_SWITCH_LOG_LEVEL`，缺省 `info`）。 */
  level: RuntimeLogLevel;
  /** 日志目录（本机路径；用户自己机器上，用于「打开目录」）。
   *  ⚠️ 与诊断包不同：诊断包要发给别人，故不含路径；这里只在本机展示。 */
  logDir: string;
  keepDays: number;
  maxPartBytes: number;
  maxPartsPerDay: number;
}


/** 清空运行日志的结果。 */
export interface RuntimeLogClearResult {
  ok: boolean;
  /** 实际删除的文件数。 */
  removed: number;
}
