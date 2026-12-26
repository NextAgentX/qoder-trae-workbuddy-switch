/**
 * 统一网关账号池的**纯派生模型**：把后端三产品线池投影归并到同一套行结构 / 状态 / 计数 / 操作。
 *
 * 后端 `unified::admin::pool_object` 已补齐规范布尔位（`disabled` / `excluded` /
 * `cooling` / `needsRelogin`），本模块只做前端侧的归一、标签与「本行可用操作」派生，
 * 不发请求、不碰存储。组件与单测共用这一份判定，避免每个平台各写一套列 / 状态。
 */
import type {
  UnifiedGatewayPool,
  UnifiedGatewayPoolOverview,
  UnifiedPoolAccount,
} from "@/lib/api/gateway";

export type PoolPlatform = "wb" | "trae" | "qoder" | "external" | "upstream" | "provider";

/** 行内可执行的操作（与后端既有命令一一对应）。 */
export type PoolRowAction =
  | "exclude"
  | "unexclude"
  | "disable"
  | "enable"
  | "revive"
  | "clear_error"
  | "pin"
  | "unpin";

export const PLATFORM_LABEL: Record<PoolPlatform, string> = {
  wb: "WorkBuddy",
  trae: "Trae",
  qoder: "Qoder",
  external: "外部 Agent",
  upstream: "上游账本",
  provider: "供应商",
};

/** 后端 `pool.platform` 字段可接受的已知平台字面量；未知值回落 target 前缀派生。 */
const KNOWN_POOL_PLATFORMS: ReadonlySet<string> = new Set(Object.keys(PLATFORM_LABEL));

/** 状态 → 中文徽标（覆盖三产品线视图出现过的全部状态字面量）。 */
export const POOL_STATUS_LABEL: Record<string, string> = {
  available: "可用",
  cooling: "冷却中",
  disabled: "已禁用",
  needs_relogin: "需重新登录",
  needs_verification: "待验证",
  expired: "已过期",
  no_credits: "无积分",
  excluded: "已排除",
};

export interface PoolRowView {
  uid: string;
  name: string;
  status: string;
  statusLabel: string;
  platform: PoolPlatform;
  /** 积分 / 额度；`null` = 不可知（渲染「—」，绝不是 0）。 */
  credits: number | null;
  creditsText: string;
  disabled: boolean;
  excluded: boolean;
  cooling: boolean;
  needsRelogin: boolean;
  excludedNote: string | null;
  /** 该账号是否被显式指定（WB 策略 pinned / Trae·Qoder preferredUid 命中）。 */
  pinned: boolean;
  /** 按平台 × 状态派生的可用操作。 */
  actions: PoolRowAction[];
  /** 无池内操作时的说明文案（如外部平台只读）。 */
  actionNote: string | null;
  /** 「恢复」按钮文案：Qoder 是刷新令牌，其余是解除暂停/禁用。 */
  reviveLabel: string;
  raw: UnifiedPoolAccount;
}

export interface PoolView {
  target: string;
  platform: PoolPlatform;
  platformLabel: string;
  namespaces: string[];
  total: number;
  available: number;
  cooling: number;
  disabled: number;
  excluded: number;
  needsRelogin: number;
  rows: PoolRowView[];
}

/** 由 target 前缀派生平台（`wb-cn` → `wb`，其余未知段归 `external`）。 */
export function platformOfTarget(target: string): PoolPlatform {
  if (target.startsWith("wb-")) return "wb";
  if (target.startsWith("trae-")) return "trae";
  if (target.startsWith("qoder-")) return "qoder";
  return "external";
}

/** target 末段 → 区域字面量（`cn` / `global`）；非区域池返回 `null`。 */
export function regionOfTarget(target: string): "cn" | "global" | null {
  const dash = target.lastIndexOf("-");
  if (dash < 0) return null;
  const region = target.slice(dash + 1);
  return region === "cn" ? "cn" : region === "global" ? "global" : null;
}

function creditsText(credits: number | null): string {
  if (credits == null) return "—";
  return Number.isInteger(credits) ? String(credits) : credits.toFixed(2);
}

/** 偏好值里的策略哨兵（`__auto__` / `__sequential__` …）不是账号 uid，不能当成指定账号。 */
const PREFERRED_SENTINEL = /^__[\w-]+__$/;

/** 偏好值是否命中某条账号（非空、非哨兵、uid 相等）。 */
function matchesPreferred(preferred: string | null | undefined, uid: string): boolean {
  if (!preferred || preferred === "" || PREFERRED_SENTINEL.test(preferred)) return false;
  return preferred === uid;
}

/** 单行归一 + 操作派生。独立导出便于单测逐行断言。 */
export function normalizeRow(
  platform: PoolPlatform,
  raw: UnifiedPoolAccount,
  preferredUid?: string | null,
): PoolRowView {
  const status = raw.status || "available";
  const disabled = Boolean(raw.disabled) || status === "disabled";
  const excluded = Boolean(raw.excluded) || status === "excluded";
  const cooling = Boolean(raw.cooling) || status === "cooling";
  const authDead = typeof raw.authDead === "boolean" ? raw.authDead : false;
  const needsRelogin = Boolean(raw.needsRelogin) || authDead || status === "needs_relogin";
  const excludedNote =
    typeof raw.excludedNote === "string" && raw.excludedNote.trim()
      ? raw.excludedNote.trim()
      : null;
  const pinned = matchesPreferred(preferredUid, raw.uid);

  let actions: PoolRowAction[] = [];
  let actionNote: string | null = null;
  if (platform === "upstream" || platform === "provider") {
    // 上游账本 / 供应商：普通行保持只读汇总；处于冷却 / 需重登时提供显式「清除错误」
    // （§5.4：清 gateway_rests 中该 member 的 rest，不动账号池其它字段）。
    if (cooling || needsRelogin) {
      actions = ["clear_error"];
    } else {
      actionNote = platform === "upstream" ? "上游账本账号为只读汇总" : "供应商账号为只读汇总";
    }
  } else if (platform === "external") {
    // 外部平台是只读投影：不在本页提供排除、禁用、指定等写操作。
    actionNote = "外部 Agent 账号为只读汇总";
  } else if (excluded) {
    // 排除是用户显式意图；先给「取消排除」，WB 已禁用的号同时给「启用」。
    actions = platform === "wb" && disabled ? ["unexclude", "enable"] : ["unexclude"];
  } else if (platform === "wb") {
    // WB：禁用态给「启用」；可用账号可指定 / 取消指定（pinned 策略落盘）+ 禁用 + 排除。
    actions = disabled
      ? ["enable"]
      : [pinned ? "unpin" : "pin", "disable", "exclude"];
  } else {
    // trae / qoder：禁用 / 需重登 / 冷却都给「恢复」出口 —— 与旧独立网关池一致：
    // Trae 清冷却记录即解除其 SessionDead 投影（trae/pool.rs:630；旧 TraeApiServicePage
    // onRevive → traeClearCooldown）；Qoder 刷新令牌重建凭据并复位 auth_dead（qoder/pool.rs:593；
    // 旧 QoderApiServicePage onRevive → qoderRefreshAccount）。
    // ⚠️ 两边的 `disabled` 都是上游凭据状态派生，**旧池也没有「手动禁用一个好号」的概念**，
    // 故此处不提供 disable 操作；手动禁用仅 WorkBuddy 池（池内终态、落盘持久化）。
    // 指定账号（preferredUid）落盘在各自网关配置；不可用账号不参与指定。
    if (disabled || needsRelogin || cooling) actions = ["revive"];
    else actions = [pinned ? "unpin" : "pin", "exclude"];
  }

  return {
    uid: raw.uid,
    name: raw.name || raw.uid,
    status,
    statusLabel: POOL_STATUS_LABEL[status] ?? status,
    platform,
    credits: raw.credits ?? null,
    creditsText: creditsText(raw.credits ?? null),
    disabled,
    excluded,
    cooling,
    needsRelogin,
    excludedNote,
    pinned,
    actions,
    actionNote,
    reviveLabel: platform === "qoder" ? "刷新" : "恢复",
    raw,
  };
}

/** 整个池归一：行 + 五态计数（排除数从行派生，其余优先用后端摊平的摘要值）。 */
export function normalizePool(
  pool: UnifiedGatewayPool,
  preferredUid?: string | null,
): PoolView {
  // P4：后端显式 `platform`（upstream / provider …）优先；缺省或未知值回落 target 前缀派生。
  const platform: PoolPlatform = KNOWN_POOL_PLATFORMS.has(pool.platform ?? "")
    ? (pool.platform as PoolPlatform)
    : platformOfTarget(pool.target);
  const rows = (pool.accounts ?? []).map((raw) => normalizeRow(platform, raw, preferredUid));
  const excluded = rows.filter((row) => row.excluded).length;
  return {
    target: pool.target,
    platform,
    platformLabel: PLATFORM_LABEL[platform],
    namespaces: pool.namespaces ?? [],
    total: pool.total ?? rows.length,
    available: pool.available ?? 0,
    cooling: pool.cooling ?? 0,
    disabled: pool.disabled ?? 0,
    excluded,
    needsRelogin: pool.needs_relogin ?? rows.filter((row) => row.needsRelogin).length,
    rows,
  };
}

/** 一批池归一（保持后端顺序）；`preferredByTarget` 给出各池当前被指定的账号 uid。 */
export function normalizePools(
  overview: UnifiedGatewayPoolOverview | null,
  preferredByTarget?: Record<string, string | null>,
): PoolView[] {
  return (overview?.pools ?? []).map((pool) =>
    normalizePool(pool, preferredByTarget?.[pool.target]),
  );
}
