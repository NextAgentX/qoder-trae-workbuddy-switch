// 授权中心视图纯模型（无 React / DOM 依赖，便于 vitest）：
// - 10 家授权服务目录（顺序 = cc-switch authSectionOrder，来自融合原型 AUTH_META）
// - 偏好（自动开浏览器 / 登录后自动查额度 / 隐藏 / 排序，存 localStorage）
// - 账号视图 → AccountRow / CapacityMeter 展示模型
// 设计依据：docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md §7.1 / §7.2 / §5.10。
import type {
  AccountQuota,
  AccountView,
  AgentAccountsView,
} from "@/lib/api/upstream-accounts";

export type AuthLoginMethod = "device" | "browser" | "paste" | "cli" | "snapshot";

export interface AuthServiceMeta {
  id: string;
  name: string;
  /** 授权中心展示顺序（= cc-switch authSectionOrder）。 */
  order: number;
  /** 默认登录方式（决定「添加账号」的首选入口）。 */
  mode: AuthLoginMethod;
  modeLabel: string;
  /** 登录后注入的网关命名空间（null = 不进网关）。 */
  gateway: string | null;
  /** 入现有上游池（附带）。 */
  pool?: boolean;
  /** 切换 App 前须完全退出客户端（含托盘进程）。 */
  requiresClosed?: boolean;
  /** 登录流已接入：10 家全部就绪（P0 三家 + P1 七家）；保留字段用于能力回退时的诚实空态。 */
  ready: boolean;
}

/** 10 家授权服务目录（顺序与 cc-switch `authSectionOrder` 一致）。 */
export const AUTH_SERVICES: AuthServiceMeta[] = [
  { id: "claude", name: "Claude Code", order: 1, mode: "cli", modeLabel: "CLI 登录 · 快照", gateway: null, ready: true },
  { id: "codex", name: "Codex", order: 2, mode: "browser", modeLabel: "浏览器 OAuth · PKCE", gateway: "codex", ready: true },
  { id: "copilot", name: "GitHub Copilot", order: 3, mode: "device", modeLabel: "GitHub 设备码 · 支持 GHE", gateway: "copilot", ready: true },
  { id: "grokbuild", name: "Grok Build", order: 4, mode: "device", modeLabel: "OIDC 设备授权", gateway: "grokbuild", ready: true },
  { id: "kimi", name: "Kimi", order: 5, mode: "device", modeLabel: "Kimi 设备码", gateway: null, pool: true, ready: true },
  { id: "dsh", name: "DSH", order: 6, mode: "browser", modeLabel: "官方账号登录（单账号）", gateway: null, ready: true },
  { id: "agy", name: "Antigravity", order: 7, mode: "cli", modeLabel: "终端登录 · Keychain", gateway: null, requiresClosed: true, ready: true },
  { id: "workbuddy", name: "WorkBuddy", order: 8, mode: "snapshot", modeLabel: "收录桌面端登录快照", gateway: null, requiresClosed: true, ready: true },
  { id: "codebuddy", name: "CodeBuddy", order: 9, mode: "cli", modeLabel: "CLI 登录 / 收录当前", gateway: null, requiresClosed: true, ready: true },
  { id: "qoder", name: "Qoder", order: 10, mode: "browser", modeLabel: "浏览器登录 · Qoder CLI", gateway: null, ready: true },
];

export const AUTH_SERVICES_BY_ID: Record<string, AuthServiceMeta> = Object.fromEntries(
  AUTH_SERVICES.map((s) => [s.id, s]),
);

/** 默认顺序（按 order 升序）。 */
export const AUTH_SERVICE_ORDER: string[] = [...AUTH_SERVICES]
  .sort((a, b) => a.order - b.order)
  .map((s) => s.id);

/** 每家服务可用的登录方式（「添加账号」菜单按此渲染）。 */
export const AUTH_LOGIN_METHODS: Record<string, Array<{ method: AuthLoginMethod; label: string }>> = {
  codex: [
    { method: "browser", label: "浏览器 OAuth 登录（推荐）" },
    { method: "device", label: "设备码登录" },
    { method: "paste", label: "粘贴回调 / 授权码" },
  ],
  copilot: [{ method: "device", label: "GitHub 设备码登录（支持 GHE）" }],
  grokbuild: [{ method: "device", label: "OIDC 设备授权" }],
  claude: [{ method: "cli", label: "CLI 登录 + 快照" }, { method: "snapshot", label: "收录当前登录快照" }],
  kimi: [{ method: "device", label: "Kimi 设备码登录" }],
  dsh: [
    { method: "browser", label: "官方账号登录（浏览器授权）" },
    { method: "cli", label: "CLI 登录" },
    { method: "snapshot", label: "收录当前登录快照" },
  ],
  agy: [{ method: "cli", label: "终端登录（Keychain）" }],
  workbuddy: [{ method: "snapshot", label: "收录桌面端登录快照" }],
  codebuddy: [{ method: "cli", label: "CLI 登录" }, { method: "snapshot", label: "收录当前登录" }],
  qoder: [{ method: "browser", label: "浏览器登录（Qoder CLI）" }, { method: "snapshot", label: "收录当前登录快照" }],
};

// ---------------------------------------------------------------------------
// 偏好（localStorage）
// ---------------------------------------------------------------------------

export interface AuthPrefs {
  autoOpenBrowser: boolean;
  autoQuota: boolean;
  hidden: string[];
  order: string[];
}

export const AUTH_PREFS_STORAGE_KEY = "buddy-switch.authCenter.prefs.v1";

export function defaultAuthPrefs(): AuthPrefs {
  return { autoOpenBrowser: true, autoQuota: true, hidden: [], order: [...AUTH_SERVICE_ORDER] };
}

function sanitizeOrder(order: unknown): string[] {
  const known = new Set(AUTH_SERVICE_ORDER);
  const seen = new Set<string>();
  const out: string[] = [];
  if (Array.isArray(order)) {
    for (const id of order) {
      if (typeof id === "string" && known.has(id) && !seen.has(id)) {
        seen.add(id);
        out.push(id);
      }
    }
  }
  for (const id of AUTH_SERVICE_ORDER) {
    if (!seen.has(id)) out.push(id);
  }
  return out;
}

export function loadAuthPrefs(storage?: Pick<Storage, "getItem"> | null): AuthPrefs {
  const fallback = defaultAuthPrefs();
  const store = storage ?? (typeof localStorage !== "undefined" ? localStorage : null);
  if (!store) return fallback;
  try {
    const raw = store.getItem(AUTH_PREFS_STORAGE_KEY);
    if (!raw) return fallback;
    const parsed = JSON.parse(raw) as Partial<AuthPrefs> | null;
    if (!parsed || typeof parsed !== "object") return fallback;
    const hidden = Array.isArray(parsed.hidden)
      ? parsed.hidden.filter((id): id is string => typeof id === "string" && id in AUTH_SERVICES_BY_ID)
      : [];
    return {
      autoOpenBrowser: parsed.autoOpenBrowser !== false,
      autoQuota: parsed.autoQuota !== false,
      hidden,
      order: sanitizeOrder(parsed.order),
    };
  } catch {
    return fallback;
  }
}

export function saveAuthPrefs(prefs: AuthPrefs, storage?: Pick<Storage, "setItem"> | null): void {
  const store = storage ?? (typeof localStorage !== "undefined" ? localStorage : null);
  if (!store) return;
  try {
    store.setItem(AUTH_PREFS_STORAGE_KEY, JSON.stringify({ ...prefs, order: sanitizeOrder(prefs.order) }));
  } catch {
    // 存储满 / 隐私模式：偏好仅在本次会话生效，不阻断。
  }
}

/** 授权中心展示顺序：按偏好排序 + 过滤隐藏。 */
export function orderedAuthServiceIds(prefs: Pick<AuthPrefs, "order" | "hidden">): string[] {
  const hidden = new Set(prefs.hidden);
  return sanitizeOrder(prefs.order).filter((id) => !hidden.has(id));
}

export function toggleHiddenAuthService(prefs: AuthPrefs, id: string): AuthPrefs {
  const hidden = prefs.hidden.includes(id) ? prefs.hidden.filter((x) => x !== id) : [...prefs.hidden, id];
  return { ...prefs, hidden };
}

/** 在可见顺序里上移 / 下移一位（隐藏项保留在末尾，不出现在排序列表里）。 */
export function moveAuthService(prefs: AuthPrefs, id: string, direction: "up" | "down"): AuthPrefs {
  const visible = orderedAuthServiceIds(prefs).filter((x) => x !== id);
  const currentIndex = orderedAuthServiceIds(prefs).indexOf(id);
  if (currentIndex < 0) return prefs;
  const insertAt = direction === "up" ? Math.max(0, currentIndex - 1) : Math.min(visible.length, currentIndex + 1);
  visible.splice(insertAt, 0, id);
  const hidden = prefs.hidden.filter((x) => !visible.includes(x));
  return { ...prefs, order: [...visible, ...hidden] };
}

export function resetAuthPrefs(): AuthPrefs {
  return defaultAuthPrefs();
}

// ---------------------------------------------------------------------------
// 账号视图 → 展示模型
// ---------------------------------------------------------------------------

export interface QuotaLineModel {
  label: string;
  used: number;
  limit: number;
  resetAt: number | null;
  unit?: string;
}

export interface QuotaView {
  lines: QuotaLineModel[];
  /** 积分 / 钱包等非窗口额度的文本说明（如「余额 120.5 · 重置次数 2」）。 */
  extraText: string | null;
  /** 未采集时的原因（空值 ≠ 0）。 */
  note: string | null;
}

/** 把 `AccountQuota` 拆成 CapacityMeter 行 + 补充文本；空 / 缺失返回 note 说明。 */
export function quotaViewOf(quota: AccountQuota | null | undefined): QuotaView {
  if (!quota) return { lines: [], extraText: null, note: "未采集额度" };
  const lines: QuotaLineModel[] = [];
  for (const win of quota.windows ?? []) {
    if (win.used == null || win.limit == null) continue;
    if (!Number.isFinite(win.used) || !Number.isFinite(win.limit) || win.limit <= 0) continue;
    lines.push({ label: win.id, used: win.used, limit: win.limit, resetAt: win.resetAt ?? null });
  }
  const parts: string[] = [];
  const credits = quota.credits;
  if (credits) {
    if (credits.unlimited) parts.push("积分不限");
    else if (credits.balance != null) parts.push(`积分余额 ${credits.balance}`);
    if (credits.resetCredits != null && credits.resetCredits > 0) parts.push(`重置次数 ${credits.resetCredits}`);
  }
  if (quota.balance != null && !credits) parts.push(`余额 ${quota.balance}`);
  const extraText = parts.length > 0 ? parts.join(" · ") : null;
  const note = lines.length === 0 && !extraText ? (quota.source === "none" ? "未采集额度" : "暂无窗口数据") : null;
  return { lines, extraText, note };
}

export interface AccountBadgeModel {
  label: string;
  tone: "ok" | "warn" | "accent" | "outline";
}

export function accountBadgesOf(account: AccountView): AccountBadgeModel[] {
  const badges: AccountBadgeModel[] = [];
  if (account.default) badges.push({ label: "默认", tone: "accent" });
  if (account.inUse) badges.push({ label: "在用", tone: "ok" });
  if (account.needsRelogin) badges.push({ label: "待重登", tone: "warn" });
  if (account.nativeSlot) badges.push({ label: `槽位 ${account.nativeSlot}`, tone: "outline" });
  return badges;
}

export function accountDisplayName(account: AccountView): string {
  return account.identity.login || account.id;
}

export function accountRowDot(account: AccountView): "ok" | "warn" | "idle" {
  if (account.needsRelogin) return "warn";
  if (account.inUse || account.default) return "ok";
  return "idle";
}

/** 账号次要说明：套餐 · 组织 / 版本。 */
export function accountRowSub(account: AccountView): string {
  const parts = [account.identity.plan, account.identity.org, account.identity.edition].filter(
    (x): x is string => typeof x === "string" && x.trim() !== "",
  );
  return parts.join(" · ");
}

export const CREDENTIAL_KIND_LABEL: Record<string, string> = {
  manual: "手工",
  "api-key": "API Key",
  oauth: "OAuth",
  snapshot: "快照",
};

export function credentialKindLabel(account: AccountView): string {
  return CREDENTIAL_KIND_LABEL[account.credentialKind] ?? account.credentialKind;
}

/** 从 `accounts_overview` 取某 Agent 的视图；缺失回退空视图（不返回 undefined）。 */
export function agentViewOf(
  overview: { agents: AgentAccountsView[] } | null | undefined,
  agentId: string,
): AgentAccountsView {
  const found = overview?.agents.find((view) => view.agentId === agentId);
  return (
    found ?? {
      agentId,
      capacity: { total: 0, enabled: 0, needsRelogin: 0, defaultAccountId: null },
      sections: {},
      accounts: [],
    }
  );
}

/** 汇总：Agent 目录数 / 全部账号 / 已登录授权服务数 / 待重登数（与原型 stats 同口径）。 */
export function overviewStats(overview: { agents: AgentAccountsView[] } | null | undefined): {
  agents: number;
  accounts: number;
  authAgents: number;
  needsRelogin: number;
} {
  const agents = overview?.agents ?? [];
  const accounts = agents.flatMap((a) => a.accounts);
  return {
    agents: agents.length,
    accounts: accounts.length,
    authAgents: agents.filter((a) => a.accounts.length > 0).length,
    needsRelogin: accounts.filter((a) => a.needsRelogin).length,
  };
}

/** 待重登 / 默认等可用性：决定「设为默认」「切换 App」是否可点。 */
export function canSwitchApp(account: AccountView, meta: AuthServiceMeta | undefined): { allowed: boolean; reason: string | null } {
  if (account.needsRelogin) return { allowed: false, reason: "该账号待重登，请先重新登录" };
  if (meta?.requiresClosed) return { allowed: true, reason: "切换前须完全退出客户端（含托盘进程）" };
  return { allowed: true, reason: null };
}