// 统一账号投影（accounts_overview） → 账号页服务视图 / 表格视图的适配层。
//
// P2 口径（docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md §7.1 / §7.4）：
// - 账号页三视图共用 `useAgentAccounts()`；服务视图 / 表格视图沿用既有 V4Account 行为，
//   但授权账号的额度 / 待重登 / 默认与在用状态以统一投影为准（同一份 accounts_overview）；
// - 同一账号在两个数据源出现时按 upstreamId = AccountView.id 归一，不重复显示；
// - 仅统一投影里出现的授权账号（例如刚在授权中心登录、旧列表尚未刷出的账号）补进列表，
//   保证「登录后在服务视图 / 表格视图可见」。
import type { AccountQuota, AccountView, AgentAccountsOverview } from "@/lib/api/upstream-accounts";

import {
  accountDisplayName,
  accountRowSub,
  quotaViewOf,
} from "./accounts-auth-model";

/** 授权 Agent id → 账号页作用域（与 upstream_accounts 的通用作用域同口径）。 */
export const AUTH_AGENT_SCOPE: Record<string, string> = {
  workbuddy: "wb-cn",
  qoder: "qoder-cn",
  kimi: "kimi-cn",
  codebuddy: "codebuddy-cn",
  copilot: "copilot-cn",
  grokbuild: "grokbuild-cn",
  agy: "agy-cn",
  codex: "codex-cn",
  claude: "claude-cn",
  dsh: "dsh-cn",
};

/** 某授权 Agent 在账号页使用的作用域；未知 Agent 回落 `${id}-cn`（稳定分组键）。 */
export function authScopeForAgent(agentId: string): string {
  return AUTH_AGENT_SCOPE[agentId] ?? `${agentId}-cn`;
}

/** 统一投影里任一账号的短额度文本（表格式「积分 / 余额」列用）；无额度返回 null（不伪造 0）。 */
export function unifiedCreditsText(quota: AccountQuota | null | undefined): string | null {
  const view = quotaViewOf(quota);
  const parts: string[] = [];
  for (const line of view.lines) {
    parts.push(`${line.label} ${line.used}/${line.limit}`);
  }
  if (view.extraText) parts.push(view.extraText);
  return parts.length > 0 ? parts.join(" · ") : null;
}

/** 把传输层错误里的本机地址 / 端口替换为可读对象，避免旧端口字面量出现在页面文案里。 */
export function friendlyAccountError(raw: string | null | undefined): string {
  const text = String(raw ?? "");
  return text
    .replace(/https?:\/\/[^\s"'，。)]+/g, "网关服务")
    .replace(/\b(?:127\.0\.0\.1|localhost):\d+\b/g, "网关服务")
    .trim();
}

/** 统一投影账号的展示徽标（默认 / 在用 / 待重登）。 */
export function unifiedBadgesOf(account: AccountView): Array<{ label: string; tone: "ok" | "warn" | "accent" }> {
  const badges: Array<{ label: string; tone: "ok" | "warn" | "accent" }> = [];
  if (account.needsRelogin) badges.push({ label: "待重登", tone: "warn" });
  if (account.default) badges.push({ label: "默认", tone: "accent" });
  if (account.inUse) badges.push({ label: "在用", tone: "ok" });
  return badges;
}

/** 统一投影是否声明了可用额度（避免用「未采集」覆盖旧源里真实的余额）。 */
function hasUnifiedQuota(quota: AccountQuota | null | undefined): boolean {
  if (!quota) return false;
  if ((quota.windows ?? []).some((w) => w.used != null && w.limit != null)) return true;
  if (quota.credits?.balance != null || quota.credits?.unlimited || quota.balance != null) return true;
  return false;
}

/** 统一投影账号的额度文本；quota.credits 的余额与窗口均可读。 */
function quotaSummary(quota: AccountQuota | null | undefined): string | null {
  if (!hasUnifiedQuota(quota)) return null;
  return unifiedCreditsText(quota);
}

/** 账号页 V4Account 上由统一投影补齐的可选字段（不改变既有字段语义）。 */
export interface UnifiedAccountFields {
  unified?: AccountView;
  unifiedAgentId?: string;
  unifiedAccountId?: string;
}

/**
 * 将 `accounts_overview` 里的授权账号覆盖到旧账号列表上，并补出缺失账号。
 *
 * `makeMissing` 由调用方提供：把统一投影里「旧列表没有」的账号构造成 V4Account，
 * 以便不同数据源（useAccountsData / 测试）复用同一套归一逻辑。
 */
export function mergeUnifiedAccounts<T extends {
  ref: string;
  scope: string;
  name: string;
  subtitle: string;
  credits: string;
  state: string;
  tone: "ok" | "warn" | "bad" | "";
  needsRelogin: boolean;
  current: boolean;
  upstreamId?: string;
} & UnifiedAccountFields>(
  legacy: readonly T[],
  overview: AgentAccountsOverview | null | undefined,
  makeMissing: (agentId: string, account: AccountView, index: number) => T,
): T[] {
  const byId = new Map<string, { agentId: string; account: AccountView }>();
  for (const agent of overview?.agents ?? []) {
    for (const account of agent.accounts) {
      byId.set(account.id, { agentId: agent.agentId, account });
    }
  }
  if (byId.size === 0) return [...legacy];

  const seen = new Set<string>();
  const merged = legacy.map((row) => {
    const hit = row.upstreamId ? byId.get(row.upstreamId) : undefined;
    if (!hit) return row;
    seen.add(hit.account.id);
    const { account, agentId } = hit;
    const unifiedLabel = accountDisplayName(account);
    const subParts = [unifiedLabel, accountRowSub(account)].filter((x) => x && x.trim() !== "");
    const credits = quotaSummary(account.quota);
    const needsRelogin = row.needsRelogin || account.needsRelogin;
    return {
      ...row,
      name: unifiedLabel && unifiedLabel !== account.id ? unifiedLabel : row.name,
      subtitle: subParts.length > 0 ? subParts.join(" · ") : row.subtitle,
      credits: credits ?? row.credits,
      needsRelogin,
      tone: needsRelogin ? "bad" : row.tone,
      state: needsRelogin ? "待重登" : row.state,
      current: account.inUse || account.default || row.current,
      ...(hit.agentId === "workbuddy" && row.scope.startsWith("wb-") ? { platform: "workbuddy" } : {}),
      unified: account,
      unifiedAgentId: agentId,
      unifiedAccountId: account.id,
    } as T;
  });

  let missingIndex = 0;
  for (const agent of overview?.agents ?? []) {
    for (const account of agent.accounts) {
      if (seen.has(account.id)) continue;
      merged.push(makeMissing(agent.agentId, account, missingIndex++));
    }
  }
  return merged;
}