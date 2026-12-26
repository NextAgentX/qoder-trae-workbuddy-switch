/**
 * 作用域（Scope）—— **P0 产出**。
 *
 * ## 什么是「作用域」
 *
 * **作用域 = 平台 × 区域**，是本项目里「数据从哪来」的唯一维度：
 *
 * | 作用域 | 平台 | 区域 |
 * |:---|:---|:---|
 * | `wb-cn` | WorkBuddy | 国内版 |
 * | `wb-global` | WorkBuddy | 国际版 |
 * | `trae-cn` | Trae | 国内版 |
 * | `trae-global` | Trae | 国际版 |
 *
 * ## 为什么需要它（§1.2 诊断）
 *
 * 现状：同一个「当前是哪个区域」的事实有**三套互不通信的存储** ——
 * 组件 `useState`、各页独立的 `localStorage`、URL 查询参数。
 * 后果是「账号页切到国际版，进统计页又变回国内版」。
 *
 * P1 会让 `useScope()` 以 **URL 为唯一真值**。本文件先提供**纯函数层**
 * （解析 / 序列化 / 与旧状态互转），**不碰任何组件** ⇒ 删掉即回滚。
 *
 * ⚠️ **P0 不接线**：本文件目前**没有任何调用点**，P1 才接上 `useScope()`。
 * ⚠️ **与「视图参数」的区别**：作用域决定**数据从哪来**（实体归属）；
 * 视图参数（时间范围 / 数据来源 / 合并态）只决定**怎么看**，**不进本模块**。
 */

import type { Region } from "./types";
import {
  type Product,
  type PlatformSlug,
  PLATFORM_SLUG,
  SLUG_TO_PRODUCT,
  platformOfPath,
} from "./platforms/registry";

/**
 * 作用域字面量：`{平台短标识}-{区域}`。
 *
 * ⚠️ **用短标识（`wb`）而不是 `Product`（`workbuddy`）**：作用域要进 URL 路径段
 * （`/s/wb-cn/accounts`）与 `localStorage` 键，短标识更省也更易读。
 * 两者的映射只在 `platforms/registry.ts` 一处声明。
 *
 * ⚠️ **刻意用连字符而不是 `/`**：它要能直接进路径段，用 `/` 会与分隔符冲突。
 */
export type Scope =
  | `${"wb" | "trae" | "qoder"}-${Region}`
  | ("doubao-cn" | "loomy-cn" | "raccoon-cn")
  | ClientAgentScope;

/** 全部作用域，按 UI 展示顺序（平台顺序 → 该平台的区域顺序）。 */
export const CORE_SCOPES = [
  "wb-cn",
  "wb-global",
  "trae-cn",
  "trae-global",
  "qoder-cn",
  "qoder-global",
] as const satisfies readonly Scope[];

/** 外部积分平台独立页面的 CN 作用域；不属于 core 的客户端 / 网关命令作用域。 */
export const EXTERNAL_SCOPES = ["doubao-cn", "loomy-cn", "raccoon-cn"] as const satisfies readonly Scope[];

/**
 * v14 W9 接入的图2 客户端 Agent 作用域（上游账本的隔离键）。
 *
 * 这些作用域**不属于**注册表 Product / 区域平台：没有 manifest、不进 core 平台作用域，
 * 也不参与顶栏作用域选择器；仅作为账号台账的隔离键使用。
 * 顺序与 `agent-wiring.ts` 的 `WIRING_TARGETS` 后 10 个目标对齐（旧 4 目标不在此列）。
 */
export const CLIENT_AGENT_SCOPES = [
  "kimi-cn",
  "zcode-cn",
  "codebuddy-cn",
  "gemini-cn",
  "copilot-cn",
  "pi-cn",
  "grokbuild-cn",
  "mcode-cn",
  "agy-cn",
  "omp-cn",
] as const;

/** 客户端 Agent 作用域字面量类型（10 个，见 {@link CLIENT_AGENT_SCOPES}）。 */
export type ClientAgentScope = (typeof CLIENT_AGENT_SCOPES)[number];

/** 客户端 Agent 作用域元数据：接入目标 id + 品牌展示名 + 短标识。 */
export interface ClientAgentScopeMeta {
  /** 接入目标 id（与 `agent-wiring.ts` `WIRING_TARGETS` 对齐）。 */
  readonly agentId: string;
  /** 品牌展示名。 */
  readonly label: string;
  /** 作用域短标识（`-cn` 之前的部分）。 */
  readonly slug: string;
}

/** 客户端 Agent 作用域 → 元数据（唯一声明处）。 */
export const CLIENT_AGENT_SCOPE_META: Record<ClientAgentScope, ClientAgentScopeMeta> = {
  "kimi-cn": { agentId: "kimi", label: "Kimi Code", slug: "kimi" },
  "zcode-cn": { agentId: "zcode", label: "ZCode", slug: "zcode" },
  "codebuddy-cn": { agentId: "codebuddy", label: "CodeBuddy", slug: "codebuddy" },
  "gemini-cn": { agentId: "gemini", label: "Gemini CLI", slug: "gemini" },
  "copilot-cn": { agentId: "copilot", label: "GitHub Copilot", slug: "copilot" },
  "pi-cn": { agentId: "pi", label: "Pi", slug: "pi" },
  "grokbuild-cn": { agentId: "grokbuild", label: "Grok Build", slug: "grokbuild" },
  "mcode-cn": { agentId: "mcode", label: "MiniMax Code", slug: "mcode" },
  "agy-cn": { agentId: "agy", label: "Antigravity", slug: "agy" },
  "omp-cn": { agentId: "omp", label: "Oh My Pi", slug: "omp" },
};

/** 所有可切换平台作用域：core 作用域 + 独立外部平台作用域。 */
export const SCOPES: readonly Scope[] = [...CORE_SCOPES, ...EXTERNAL_SCOPES];

/** 全部合法作用域（含客户端 Agent 作用域）；`parseScope` 的唯一白名单。 */
const ALL_SCOPES: readonly Scope[] = [...SCOPES, ...CLIENT_AGENT_SCOPES];

/** 判断是否为客户端 Agent 作用域（类型守卫）。 */
export function isClientAgentScope(scope: string): scope is ClientAgentScope {
  return (CLIENT_AGENT_SCOPES as readonly string[]).includes(scope);
}

/** 取客户端 Agent 作用域元数据；core / 外部平台作用域返回 `null`。 */
export function scopeAgentMeta(scope: Scope): ClientAgentScopeMeta | null {
  return isClientAgentScope(scope) ? CLIENT_AGENT_SCOPE_META[scope] : null;
}

/**
 * 默认作用域。
 *
 * ⚠️ 这是**冷启动兜底**，不是"推荐值"：P1 起会先读 `localStorage` 的「上次作用域」，
 * 只有它缺失或非法时才落到这里。**默认值不写进 URL**（§3.1 规则 3）。
 */
export const DEFAULT_SCOPE: Scope = "wb-cn";

/** 作用域的两个组成部分。 */
export interface ScopeParts {
  /** 注册表 Product；客户端 Agent 作用域回落为接入目标短标识（非 Product，仅作展示键）。 */
  readonly product: Product;
  readonly region: Region;
}

/* ============================================================================
 * 统一网关命名空间注册表（P4 · 全供给源接入）
 *
 * 口径对齐 `docs/specs/GATEWAY-ALL-SOURCES.md` §4.2 / §9.1：管理面把供给源分成
 * 四组 —— 平台账号池（core 6 条）/ 外部平台（doubao / loomy / raccoon）/
 * 上游账本账号（ready 6 条客户端 Agent）/ 供应商（用户自建，id 不与内置冲突）。
 *
 * ⚠️ 这里的「命名空间 id」与账号作用域不是一回事：外部平台在网关侧是裸 id
 * （`doubao` / `loomy` / `raccoon`，没有账号作用域的 `-cn` 后缀）；上游账本
 * 沿用客户端 Agent 作用域（`kimi-cn` 等）。上方 `Scope` / `SCOPES` 等既有
 * 导出保持不变，本组常量与 helper 是纯增量，被别处依赖时向后兼容。
 * ==========================================================================*/

/** 外部平台网关命名空间（裸 id，顺序即展示顺序）。 */
export const EXTERNAL_GATEWAY_NAMESPACES = ["doubao", "loomy", "raccoon"] as const;

/** 上游账本 ready 命名空间（§4.2 六个已就绪客户端 Agent；planned 暂不在此列）。 */
export const UPSTREAM_READY_NAMESPACES = [
  "kimi-cn",
  "zcode-cn",
  "gemini-cn",
  "copilot-cn",
  "pi-cn",
  "mcode-cn",
] as const;

/** 供给源四组（与后端 `sources[].kind` 字面量一致）。 */
export type GatewayNamespaceKind = "platform" | "external" | "upstream" | "provider";

const EXTERNAL_GATEWAY_SET: ReadonlySet<string> = new Set<string>(EXTERNAL_GATEWAY_NAMESPACES);
const UPSTREAM_READY_SET: ReadonlySet<string> = new Set<string>(UPSTREAM_READY_NAMESPACES);

/**
 * 把任意命名空间 id 归入四组之一；内置三组都不命中时归为 `provider`。
 * 未知 id 一律回落 `provider`，不抛错。
 */
export function gatewayNamespaceKind(id: string): GatewayNamespaceKind {
  if (CORE_SCOPES.includes(id as (typeof CORE_SCOPES)[number])) return "platform";
  if (EXTERNAL_GATEWAY_SET.has(id)) return "external";
  if (UPSTREAM_READY_SET.has(id)) return "upstream";
  return "provider";
}

/**
 * 命名空间展示用 labelKey（与后端 `sources[].labelKey` 同口径）。
 * 外部平台：`gateway.namespace.<id>`；上游账本：`gateway.namespace.upstream.<agentId>`；
 * 其余（平台 core / 供应商）没有固定 labelKey，返回 `null` 由调用方回落本地元数据。
 */
export function gatewayNamespaceLabelKey(id: string): string | null {
  if (EXTERNAL_GATEWAY_SET.has(id)) return `gateway.namespace.${id}`;
  if (UPSTREAM_READY_SET.has(id)) {
    const meta = CLIENT_AGENT_SCOPE_META[id as (typeof CLIENT_AGENT_SCOPES)[number]];
    if (meta) return `gateway.namespace.upstream.${meta.agentId}`;
  }
  return null;
}

/** 内置保留命名空间：供应商 id 与之冲突时不可注册（§4.2 / §5.5）。 */
export const RESERVED_GATEWAY_NAMESPACE_IDS: readonly string[] = [
  ...CORE_SCOPES,
  ...EXTERNAL_SCOPES,
  ...CLIENT_AGENT_SCOPES,
  ...EXTERNAL_GATEWAY_NAMESPACES,
  "v1", "api", "group", "auto",
] as const;

const RESERVED_SET: ReadonlySet<string> = new Set<string>(RESERVED_GATEWAY_NAMESPACE_IDS);

/** id 是否与内置保留命名空间冲突（大小写不敏感，去首尾空白）。 */
export function isReservedGatewayNamespace(id: string): boolean {
  const normalized = String(id ?? "").trim().toLowerCase();
  return normalized.length > 0 && RESERVED_SET.has(normalized);
}

/**
 * 解析作用域字符串 —— **fail-closed**（§2.5）。
 *
 * 非法输入**返回 `null`**，**绝不回落默认值**：静默回落会把数据写进**错误的库**，
 * 而错误是无声的（这正是 §2.5 强调 fail-closed 的原因）。
 *
 * ⚠️ 调用方必须处理 `null`（给空态或拒绝操作），**不许 `?? DEFAULT_SCOPE`** ——
 * 那等于把 fail-closed 又变回 fail-open。
 */
export function parseScope(value: string | null | undefined): Scope | null {
  if (!value) return null;
  return (ALL_SCOPES as readonly string[]).includes(value) ? (value as Scope) : null;
}

/** 由平台与区域拼出作用域。**不做校验**（两个入参都是强类型，非法组合在编译期就被挡住）。 */
export function scopeOf(product: Product, region: Region): Scope {
  if (product === "doubao" || product === "loomy" || product === "raccoon") {
    return `${PLATFORM_SLUG[product]}-cn` as Scope;
  }
  return `${PLATFORM_SLUG[product]}-${region}` as Scope;
}

/**
 * 拆出平台与区域。**调用前请先 `parseScope`**，否则非法值会得到无意义的结果。
 *
 * 客户端 Agent 作用域（`kimi-cn` 等）不在注册表 Product 内：`product` 回落为其接入目标
 * 短标识，区域恒为 `cn`；需要品牌名请走 {@link scopeAgentMeta}。
 */
export function scopeParts(scope: Scope): ScopeParts {
  const i = scope.lastIndexOf("-");
  const slug = scope.slice(0, i);
  const product = SLUG_TO_PRODUCT[slug as PlatformSlug];
  if (product) {
    return { product, region: scope.slice(i + 1) as Region };
  }
  const meta = scopeAgentMeta(scope);
  return { product: (meta?.agentId ?? slug) as Product, region: "cn" };
}

/**
 * 由**旧状态**推出作用域 —— **兼容旧版本的关键函数**（D4）。
 *
 * P2 之前，路由不带作用域：平台来自路径前缀（`/trae/*`），区域来自页面内状态。
 * 本函数把这两者合起来，**保证旧链接与旧状态都能映射到一个合法作用域**。
 *
 * ⚠️ 区域非法时**回落 `cn`** —— 这里与 `parseScope` 的策略不同，是**有意的**：
 * 区域来自旧状态（可能缺失），缺失时用默认区域是合理的；
 * 而 `parseScope` 处理的是"用户明确给了一个作用域字符串"，非法就该拒绝。
 */
export function scopeFromLegacy(pathname: string, region: string | null | undefined): Scope {
  const product = platformOfPath(pathname);
  const r: Region = region === "global" ? "global" : "cn";
  return scopeOf(product, r);
}

/** 选择根路由启动作用域；旧 region 只优先映射到仍可见的 WorkBuddy scope。 */
export function selectHomeScope(
  explicitRegion: Region | null,
  rememberedScope: Scope | null,
  visibleScopes: readonly Scope[],
): Scope {
  const legacyScope = explicitRegion ? scopeOf("workbuddy", explicitRegion) : null;
  if (legacyScope && visibleScopes.includes(legacyScope)) return legacyScope;
  if (rememberedScope && visibleScopes.includes(rememberedScope)) return rememberedScope;
  return visibleScopes[0] ?? "wb-cn";
}

/* ────────────────────────────────────────────────────────────────
 * 「上次作用域」的持久化（P1 接线，P0 只提供纯函数）
 *
 * ⚠️ 键名带 `v1` 前缀：将来语义若变（例如作用域增加维度），
 * 可以换键而**不破坏旧值** —— 旧键留着不读即可，用户回到旧版本仍能用。
 * ──────────────────────────────────────────────────────────────── */

/** `localStorage` 键。**唯一真值在 URL**，这里只是「下次冷启动落到哪」。 */
export const LAST_SCOPE_KEY = "buddy-switch:v1:last-scope";

/**
 * 读取上次作用域。**非法或缺失一律返回 `null`**（不回落默认值 —— 由调用方决定）。
 *
 * 静默吞掉 `localStorage` 异常：隐私模式 / 存储被禁时不该让应用崩掉，
 * 只是「记不住上次的选择」而已。
 */
export function readLastScope(storage: Pick<Storage, "getItem"> | undefined): Scope | null {
  try {
    return parseScope(storage?.getItem(LAST_SCOPE_KEY));
  } catch {
    return null;
  }
}

/** 记住本次作用域。**写失败不抛**（同上：记不住不影响功能）。 */
export function writeLastScope(storage: Pick<Storage, "setItem"> | undefined, scope: Scope): void {
  try {
    storage?.setItem(LAST_SCOPE_KEY, scope);
  } catch {
    /* 忽略：存储不可用时只是记不住上次选择 */
  }
}

/**
 * 拼出 `/s/{scope}/{dest}` 重定向目标，并**保留原 query 与 hash**（IR-1 m-9）。
 *
 * 旧扁平路由（`/trae/config?region=global#x`）重定向时不能丢掉查询串与锚点：
 * 其它业务参数 / 滚动锚点随目标页继续生效。`region` / `line` 已编码进作用域段，
 * 保留在 query 里不会产生第二真值（目标路径已变，不构成循环）。
 */
export function scopedRedirectTarget(
  scope: Scope,
  dest: string,
  search: string,
  hash: string,
): string {
  return `/s/${scope}/${dest}${search}${hash}`;
}
