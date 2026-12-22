// O4 只读 join：平台供应商卡（providers-impact 投影）↔ V8 统一网关池账号。
//
// 决策（v17.2，2026-12-22）：不新增 authBinding 写字段（避免「只写不读」死字段），
// 只在前端做**只读 join**：平台供应商卡按 `target` / `namespaces` 与 `UnifiedGatewayPool`
// 匹配，聚合账号登录态 / 冷却 / 停用 / 待重登 / 排除计数。无匹配时 `matched=false`、
// 计数为 `null`（未知），绝不伪造 0 或 loggedIn=false。
//
// 本文件是阶段 1 独立纯函数 + 单测；组件接线（ProviderCard / useProvidersTab）留阶段 2，
// 届时由主 Agent 告知可改文件清单。

import type { UnifiedGatewayPool, UnifiedPoolAccount } from "@/lib/api/gateway";

/** 平台供应商卡的最小结构（兼容 providers-impact.ts 的 ProviderPlatformProjection）。 */
export interface ProviderAuthBindingPlatform {
  /** 平台命名空间 id，如 `wb-cn` / `trae-global` / `qoder-cn`。 */
  id: string;
  /** 池总览投影携带的命名空间列表（可选；匹配时作为 target 之外的第二键）。 */
  namespaces?: readonly string[];
  enabled?: boolean;
  accountCount?: number;
}

/** 裁剪后的池账号只读摘要（只保留展示所需字段，不把原始对象扩散到 UI）。 */
export interface ProviderAuthAccountSummary {
  uid: string;
  name: string;
  status: string;
  credits: number | null;
  cooling: boolean;
  disabled: boolean;
  needsRelogin: boolean;
  excluded: boolean;
}

/** 单个平台供应商卡的只读绑定状态。 */
export interface ProviderAuthBindingStatus {
  /** 平台投影 id（如 wb-cn）。 */
  platformId: string;
  /** 是否命中至少一个池（`pool.target === id` 或 `pool.namespaces` 含 id）。 */
  matched: boolean;
  /** 命中池的 target（多池命中时取第一个；仅用于展示 / 调试）。 */
  poolTarget: string | null;
  /** 命中池账号总数；未命中为 `null`（未知，不伪造 0）。 */
  accountCount: number | null;
  /** 可用账号数（池级 `available` 优先；缺失时按账号旗标聚合）；未知为 `null`。 */
  availableCount: number | null;
  /** `true`=有可用账号；`false`=池存在但无可用账号；`null`=无池或数据不足（未知）。 */
  loggedIn: boolean | null;
  cooling: number | null;
  disabled: number | null;
  needsRelogin: number | null;
  excluded: number | null;
  /** 命中池的账号行摘要（多池合并；无池为空数组）。 */
  accounts: ProviderAuthAccountSummary[];
  /** `matched`=命中池；`no-pool`=无匹配池（前端据此显示「账号池未启用 / 未知」而非 0）。 */
  reason: "matched" | "no-pool";
}

/** 平台卡登录态三态（供阶段 2 卡片徽标 / 文案使用）。 */
export type ProviderAuthLoginState = "logged-in" | "unavailable" | "unknown";

/** 按 `target` 精确匹配或 `namespaces` 包含匹配找出全部池（多命名空间可共用一池）。 */
export function findPoolsForPlatform(
  platformId: string,
  pools: readonly UnifiedGatewayPool[],
): UnifiedGatewayPool[] {
  const id = platformId.trim();
  if (!id) return [];
  return pools.filter((pool) => {
    if (pool.target === id) return true;
    return Array.isArray(pool.namespaces) && pool.namespaces.includes(id);
  });
}

function summarizeAccount(account: UnifiedPoolAccount): ProviderAuthAccountSummary {
  return {
    uid: String(account.uid ?? ""),
    name: String(account.name ?? ""),
    status: String(account.status ?? ""),
    credits:
      typeof account.credits === "number" && Number.isFinite(account.credits)
        ? account.credits
        : null,
    cooling: account.cooling === true,
    disabled: account.disabled === true,
    needsRelogin: account.needsRelogin === true,
    excluded: account.excluded === true,
  };
}

/** 汇总池级数值字段；全部缺失时返回 `null`（不把「字段缺失」当成 0）。 */
function sumPoolField(
  pools: readonly UnifiedGatewayPool[],
  pick: (pool: UnifiedGatewayPool) => number | undefined,
): number | null {
  const values = pools
    .map(pick)
    .filter((value): value is number => typeof value === "number" && Number.isFinite(value));
  return values.length > 0 ? values.reduce((sum, value) => sum + value, 0) : null;
}

/** 账号行旗标计数；账号数组为空时返回 `null`（池级计数优先，此为回退）。 */
function countAccountFlag(
  accounts: readonly ProviderAuthAccountSummary[],
  key: "cooling" | "disabled" | "needsRelogin" | "excluded",
): number | null {
  if (accounts.length === 0) return null;
  return accounts.filter((account) => account[key]).length;
}

/**
 * 单个平台供应商卡 ↔ 池的只读 join。
 *
 * 匹配键：`pool.target === platform.id` 或 `pool.namespaces` 包含 `platform.id`。
 * 计数优先级：池级五态计数（后端摘要）> 账号行旗标聚合；两者都缺则 `null`（未知）。
 * 无匹配池时返回 `matched:false` 且所有计数为 `null`，调用方不得渲染成「0 个账号」。
 */
export function joinProviderAuthBinding(
  platform: ProviderAuthBindingPlatform,
  pools: readonly UnifiedGatewayPool[],
): ProviderAuthBindingStatus {
  const platformId = platform.id.trim();
  const noMatch: ProviderAuthBindingStatus = {
    platformId,
    matched: false,
    poolTarget: null,
    accountCount: null,
    availableCount: null,
    loggedIn: null,
    cooling: null,
    disabled: null,
    needsRelogin: null,
    excluded: null,
    accounts: [],
    reason: "no-pool",
  };
  if (!platformId) return noMatch;

  const matchedPools = findPoolsForPlatform(platformId, pools);
  if (matchedPools.length === 0) return noMatch;

  const accounts = matchedPools.flatMap((pool) =>
    Array.isArray(pool.accounts) ? pool.accounts.map(summarizeAccount) : [],
  );

  // 账号总数：有账号行用行数（最细），否则回退池级 total 之和。
  const accountCount =
    accounts.length > 0
      ? accounts.length
      : sumPoolField(matchedPools, (pool) => pool.total);

  // 可用数：池级 available 优先；缺失时按账号旗标（未禁用 / 未排除 / 未待重登 / 未冷却）聚合。
  const availableFromAccounts =
    accounts.length > 0
      ? accounts.filter(
          (account) =>
            !account.disabled &&
            !account.excluded &&
            !account.needsRelogin &&
            !account.cooling,
        ).length
      : null;
  const availableCount =
    sumPoolField(matchedPools, (pool) => pool.available) ?? availableFromAccounts;

  const cooling =
    sumPoolField(matchedPools, (pool) => pool.cooling) ?? countAccountFlag(accounts, "cooling");
  const disabled =
    sumPoolField(matchedPools, (pool) => pool.disabled) ?? countAccountFlag(accounts, "disabled");
  const needsRelogin =
    sumPoolField(matchedPools, (pool) => pool.needs_relogin) ??
    countAccountFlag(accounts, "needsRelogin");
  const excluded = countAccountFlag(accounts, "excluded");

  // loggedIn 只在「可用数可知」时给出布尔；数据不足保持 null（未知）。
  const loggedIn = availableCount === null ? null : availableCount > 0;

  return {
    platformId,
    matched: true,
    poolTarget: matchedPools[0]?.target ?? null,
    accountCount,
    availableCount,
    loggedIn,
    cooling,
    disabled,
    needsRelogin,
    excluded,
    accounts,
    reason: "matched",
  };
}

/** 批量 join：跳过空 id 平台卡，保持入参顺序。 */
export function joinProviderAuthBindings(
  platforms: readonly ProviderAuthBindingPlatform[],
  pools: readonly UnifiedGatewayPool[],
): ProviderAuthBindingStatus[] {
  return platforms
    .filter((platform) => typeof platform.id === "string" && platform.id.trim() !== "")
    .map((platform) => joinProviderAuthBinding(platform, pools));
}

/** 把 join 状态收敛为卡片可用的三态徽标语义（未知不冒充未登录）。 */
export function authBindingLoginState(
  status: ProviderAuthBindingStatus,
): ProviderAuthLoginState {
  if (!status.matched || status.loggedIn === null) return "unknown";
  return status.loggedIn ? "logged-in" : "unavailable";
}
