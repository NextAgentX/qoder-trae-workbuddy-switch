/**
 * 请求日志行 scope → 官方 Agent 插件 id 的纯映射（v11 规格：日志行 17px logo）。
 *
 * 口径（任务 B · S3）：
 * - wb-*      → workbuddy
 * - trae-*    → trae
 * - qoder-*   → qoder
 * - doubao-*  → doubao
 * - loomy-*   → loomy
 * - raccoon-* → raccoon
 *
 * 拿不到（unified / 未知前缀 / 空串）一律返回 null，由调用方决定不渲染，**不猜**。
 * AgentLogo 自身对未知 id 也返回 null，双保险。
 */

import { PLATFORM_SCOPES, type V4PlatformKey } from "../../store";

const SCOPE_PREFIX_TO_AGENT: ReadonlyArray<readonly [string, string]> = [
  ["wb-", "workbuddy"],
  ["trae-", "trae"],
  ["qoder-", "qoder"],
  ["doubao-", "doubao"],
  ["loomy-", "loomy"],
  ["raccoon-", "raccoon"],
];

export function agentIdForLogScope(scope: string | null | undefined): string | null {
  if (!scope) return null;
  const s = String(scope).trim().toLowerCase();
  if (!s) return null;
  for (const [prefix, agentId] of SCOPE_PREFIX_TO_AGENT) {
    if (s.startsWith(prefix)) return agentId;
  }
  return null;
}

/* ============================================================================
 * 真实日志 scope 推导（任务 B · 读后端源码确认，不是猜）
 *
 * 后端落盘事实：
 * 1. `crates/buddy-switch-gateway/src/logging.rs` `RequestMeta::to_value`：
 *    序列化 `region`（`Region` 枚举 `#[serde(rename_all = "lowercase")]` ⇒ "cn"/"global"）
 *    与 `keyScope`（`KeyActor.scope`，`apikey.rs` 调用点字面量为 `"wb"` / `"trae"` /
 *    `"qoder"` / `"unified"`）；**没有**显式 `scope` / `namespace` 字段。
 * 2. `crates/buddy-switch-gateway/src/qoder/mod.rs`：`region: region.as_str()`
 *    （"cn"/"global"）+ `keyScope`（"qoder"/"unified"）。
 * 3. `crates/buddy-switch-gateway/src/trae/mod.rs`：**无 region 字段**，但有
 *    `variant`（`TraeVariant::as_str()`：`trae_work` / `trae_cn` / `trae_merged`
 *    均为国内构建，`global` / `global_trae_code` / `global_trae_merged` 为国际版，
 *    见 `buddy-switch-core/src/modules/trae/variant.rs`）+ `keyScope`（"trae"/"unified"）。
 *
 * 因此真实日志的 keyScope 永远是**台账级短名**（"wb"），命中不了只认完整 scope
 * （"wb-cn"）的旧 `knownScope()` ⇒ 旧实现把所有真实行误判成 "unified"、17px logo
 * 永远不出。这里按「台账短名 + 区域判别字段」拼回完整 scope。
 * ==========================================================================*/

/** 日志行上可能出现的 scope 来源字段（真实 + demo 显式 scope）。 */
export interface GatewayLogScopeInput {
  scope?: unknown;
  namespace?: unknown;
  keyScope?: unknown;
  sourceKind?: unknown;
  region?: unknown;
  variant?: unknown;
}

const LEDGER_TO_PLATFORM: Record<string, "wb" | "trae" | "qoder"> = {
  wb: "wb",
  trae: "trae",
  qoder: "qoder",
};

function asTrimmedString(value: unknown): string {
  return typeof value === "string" ? value.trim() : "";
}

/** 是否为 PLATFORM_SCOPES 已知的完整 scope（wb-cn / trae-global / doubao-cn …）。 */
export function isKnownPlatformScope(scope: string): boolean {
  return Boolean(PLATFORM_SCOPES.all?.includes(scope));
}

/**
 * 从 region（WB/Qoder）或 variant（Trae）推导区域后缀。
 * 无法判别时返回 null —— 调用方只得到平台级裸台账，不擅自默认 cn/global。
 */
function deriveRegionSuffix(log: GatewayLogScopeInput): "cn" | "global" | null {
  const region = asTrimmedString(log.region).toLowerCase();
  if (region === "cn" || region === "global") return region;
  const variant = asTrimmedString(log.variant).toLowerCase();
  if (variant) {
    if (variant.startsWith("global")) return "global";
    // trae_work / trae_cn / trae_merged 历史上都是国内构建（variant.rs 注释）。
    if (variant.startsWith("trae_")) return "cn";
  }
  return null;
}

/**
 * 推导日志行的平台 scope（用于平台筛选条 / 计数 / 行首 logo）。
 *
 * 优先级：
 * 1. 显式 `scope` / `namespace` 且是已知完整 scope（demo 夹具与未来后端显式字段）；
 * 2. `keyScope` 本身就是已知完整 scope（兼容直接写 "wb-cn" 的日志）；
 * 3. `keyScope === "unified"` ⇒ "unified"（统一网关台账，无平台前缀）；
 * 4. 台账短名 wb/trae/qoder + region/variant ⇒ 完整 scope（如 "wb"+"cn" → "wb-cn"）；
 * 5. 台账短名但区域缺失（旧日志）⇒ 裸台账（"wb"），平台筛选按前缀归并；
 * 6. 其它非空 keyScope 原样返回（不伪装成 unified）；
 * 7. 完全没有 keyScope（无 Key 本地直连 / 升级前老条目）⇒ ""（平台未知，显示「未标注分区」）。
 */
export function deriveLogScope(log: GatewayLogScopeInput): string {
  const explicit = asTrimmedString(log.scope) || asTrimmedString(log.namespace);
  const sourceKind = asTrimmedString(log.sourceKind).toLowerCase();
  if (explicit && !isKnownPlatformScope(explicit)) {
    // §5.5 统一逐请求日志：external 的 namespace 是平台短名（doubao/loomy/raccoon，无区域后缀），
    // 补回已知的 `-cn` 完整 scope；upstream / provider 的 namespace 是接入源 / 供应商 id，原样作为行来源。
    if (sourceKind === "external" && isKnownPlatformScope(`${explicit}-cn`)) return `${explicit}-cn`;
    if (sourceKind === "upstream" || sourceKind === "provider") return explicit;
  }
  if (explicit && isKnownPlatformScope(explicit)) return explicit;

  const keyScope = asTrimmedString(log.keyScope).toLowerCase();
  if (keyScope) {
    if (isKnownPlatformScope(keyScope)) return keyScope;
    if (keyScope === "unified") return "unified";
    const ledger = LEDGER_TO_PLATFORM[keyScope];
    if (ledger) {
      const suffix = deriveRegionSuffix(log);
      return suffix ? `${ledger}-${suffix}` : ledger;
    }
    return keyScope;
  }
  return "";
}

/**
 * 平台筛选匹配：完整 scope 精确命中 PLATFORM_SCOPES；裸台账（区域缺失的旧日志，
 * 如 "wb"）按平台前缀归并到对应平台；"all" 恒真。
 */
/** 平台 key → 后端台账短名（KeyActor.scope 口径）；external 无对应台账。 */
const PLATFORM_BARE_LEDGER: Partial<Record<V4PlatformKey, string>> = {
  workbuddy: "wb",
  trae: "trae",
  qoder: "qoder",
};

export function scopeMatchesPlatform(scope: string, platform: V4PlatformKey): boolean {
  if (platform === "all") return true;
  const list = PLATFORM_SCOPES[platform];
  if (!list) return false;
  if (list.includes(scope)) return true;
  // 裸台账只可能出现在 wb/trae/qoder 三个产品平台；external 无对应台账短名。
  const bare = PLATFORM_BARE_LEDGER[platform];
  if (bare && scope === bare) return true;
  return false;
}

/** 该行是否能归入任一平台（用于决定是否显示平台筛选条）。 */
export function hasAnyPlatformScope(scope: string): boolean {
  return (["workbuddy", "trae", "qoder", "external"] as const).some((k) =>
    scopeMatchesPlatform(scope, k),
  );
}

/** 裸台账 / unified / 空 scope 在日志行第二列的兜底文案（完整 scope 走 PlatformChip）。 */
export function logScopeFallbackLabel(scope: string): string {
  switch (scope) {
    case "unified":
      return "统一网关";
    case "wb":
      return "WorkBuddy";
    case "trae":
      return "Trae";
    case "qoder":
      return "Qoder";
    case "":
      return "未标注分区";
    default:
      return scope;
  }
}
