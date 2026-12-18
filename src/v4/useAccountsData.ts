import { useCallback, useEffect, useMemo } from "react";

import * as api from "@/lib/api";
import type { QoderCreditsRow } from "@/lib/api";
import {
  aggregateDisplayName,
  aggregateNeedsAttention,
  aggregateSubtitle,
  type AggregateAccount,
} from "@/lib/aggregate-accounts";
import { useAggregateAccounts } from "@/lib/use-aggregate-accounts";
import { useCachedResource } from "@/lib/use-cached-resource";
import { useAccountsStore } from "@/stores/accounts";
import {
  creditsOf,
  formatExternalAmount,
  isExternalAccountBroken,
} from "./accounts-credit";
import { useV4Store } from "./store";

export interface V4Account {
  ref: string;
  scope: string;
  platform: "workbuddy" | "trae" | "qoder" | "external";
  name: string;
  subtitle: string;
  credits: string;
  state: string;
  tone: "ok" | "warn" | "bad" | "";
  note: string;
  current: boolean;
  cooling: boolean;
  needsRelogin: boolean;
  external: boolean;
  health?: string;
  risk?: "低" | "中" | "高";
  rawId?: string;
  raw?: unknown;
}

function adaptAggregate(
  account: AggregateAccount,
  credits: { cn: Record<string, unknown>; global: Record<string, unknown> },
  qoderCredits: Record<string, Record<string, QoderCreditsRow>>,
  currentId: string | undefined,
  isFirstInScope: boolean,
  currentOverrideExists: boolean,
): V4Account {
  const dead = !account.platform
    ? false
    : account.platform === "workbuddy"
      ? Boolean(account.data.needsRelogin)
      : account.platform === "trae"
        ? account.data.jwtStatus === "expired"
        : !account.data.hasCredential || account.data.credential.unrecognized;
  const attention = aggregateNeedsAttention(account);
  const current = currentOverrideExists ? currentId === account.ref : isFirstInScope;
  const tone: V4Account["tone"] = dead ? "bad" : attention ? "warn" : "ok";
  const state = dead ? "需重新登录" : attention ? "需处理" : "正常";
  return {
    ref: account.ref,
    scope: account.scope,
    platform: account.platform,
    name: aggregateDisplayName(account),
    subtitle: aggregateSubtitle(account),
    credits: creditsOf(account, credits, qoderCredits),
    state,
    tone,
    note: account.platform === "workbuddy"
      ? (account.data.remark ?? "").trim()
      : account.platform === "trae"
        ? (account.data.remark ?? "").trim()
        : (account.data.remark ?? "").trim(),
    current,
    cooling: account.platform === "trae" ? Boolean(account.data.cooldownType) : false,
    needsRelogin: dead,
    external: false,
    risk: dead ? "高" : attention ? "中" : "低",
    rawId: String((account.data as unknown as { id?: string }).id ?? account.ref.split(":")[1] ?? account.ref),
    raw: account.data,
  };
}

export function useV4Accounts() {
  const aggregate = useAggregateAccounts();
  const overrides = useV4Store((s) => s.accountOverrides);
  const cnCredits = useAccountsStore((s) => s.creditMap);
  const globalCredits = useAccountsStore((s) => s.global.creditMap);
  const ensureCredits = useAccountsStore((s) => s.ensureCredits);
  const refreshCredits = useAccountsStore((s) => s.refreshCredits);

  const wbCnIds = useMemo(
    () => aggregate.accounts.flatMap((a) => (a.platform === "workbuddy" && a.scope === "wb-cn" ? [a.data.id] : [])),
    [aggregate.accounts],
  );
  const wbGlobalIds = useMemo(
    () => aggregate.accounts.flatMap((a) => (a.platform === "workbuddy" && a.scope === "wb-global" ? [a.data.id] : [])),
    [aggregate.accounts],
  );
  const wbCnKey = wbCnIds.join("|");
  const wbGlobalKey = wbGlobalIds.join("|");
  const qoderScopesKey = useMemo(
    () => [...new Set(aggregate.accounts.filter((a) => a.platform === "qoder").map((a) => a.scope))].sort().join("|"),
    [aggregate.accounts],
  );

  /* WorkBuddy 积分：v4 路由在旧 Layout 之外，全局自动刷新 hook 不会挂载；
     这里按账号 ID 调 accounts store 的 ensureCredits 补缓存（已缓存时零请求）。 */
  useEffect(() => {
    const ids = wbCnKey ? wbCnKey.split("|") : [];
    if (ids.length) void ensureCredits(ids, "cn");
  }, [wbCnKey, ensureCredits]);
  useEffect(() => {
    const ids = wbGlobalKey ? wbGlobalKey.split("|") : [];
    if (ids.length) void ensureCredits(ids, "global");
  }, [wbGlobalKey, ensureCredits]);

  /* Trae 的可用积分自带在账号对象里（remainingCredits）；
     Qoder 账号对象不带余额，必须按作用域读 qoder_credits（一次一批，不逐账号打上游）。
     进共享资源缓存：v4 壳层与页面会同时调用本 hook，同一键只发一轮请求。 */
  const qoderLoader = useCallback(async (): Promise<Record<string, Record<string, QoderCreditsRow>>> => {
    const scopes = qoderScopesKey ? qoderScopesKey.split("|") : [];
    const entries = await Promise.all(
      scopes.map(async (scope) => {
        try {
          const view = await api.qoderCredits(scope as never);
          return [scope, Object.fromEntries(view.accounts.map((row) => [row.uid, row]))] as const;
        } catch {
          /* 取数失败给空表 ⇒ 显示「—」，不编 0。 */
          return [scope, {}] as const;
        }
      }),
    );
    return Object.fromEntries(entries);
  }, [qoderScopesKey]);
  const qoderResource = useCachedResource<Record<string, Record<string, QoderCreditsRow>>>(
    qoderScopesKey ? `v4:qoder-credits:${qoderScopesKey}` : null,
    qoderLoader,
    { freshMs: 60_000 },
  );
  const qoderCredits = qoderResource.data ?? {};

  /* 外部平台账号与余额：只读聚合平台实际返回的账号；没有就如实为空，不造演示账号。 */
  const externalLoader = useCallback(async (): Promise<Record<string, V4Account[]>> => {
    const providers: { id: "doubao" | "loomy" | "raccoon"; scope: string }[] = [
      { id: "doubao", scope: "doubao-cn" },
      { id: "loomy", scope: "loomy-cn" },
      { id: "raccoon", scope: "raccoon-cn" },
    ];
    const results = await Promise.all(
      providers.map(async ({ id, scope }) => {
        try {
          const list = await api.getExternalCreditProviderAccounts(id);
          return [scope, list] as const;
        } catch {
          return [scope, [] as Awaited<ReturnType<typeof api.getExternalCreditProviderAccounts>>] as const;
        }
      }),
    );
    const next: Record<string, V4Account[]> = {};
    for (const [scope, list] of results) {
      next[scope] = list.map((item, index) => {
        const raw = item as unknown as Record<string, unknown>;
        const amount = formatExternalAmount(raw);
        const broken = isExternalAccountBroken(raw);
        return {
          ref: `${scope}:${String(raw.id ?? index)}`,
          scope,
          platform: "external",
          name: String(raw.name ?? raw.email ?? raw.accountName ?? `外部账号 ${index + 1}`),
          subtitle: String(raw.email ?? ""),
          credits: amount,
          state: broken ? "需处理" : "正常",
          tone: broken ? "warn" : "ok",
          note: "外部平台 · 独立计费与余额",
          current: index === 0,
          cooling: false,
          needsRelogin: false,
          external: true,
          risk: broken ? "中" : "低",
          rawId: String(raw.id ?? index),
          raw: item,
        } satisfies V4Account;
      });
    }
    return next;
  }, []);
  const externalResource = useCachedResource<Record<string, V4Account[]>>(
    "v4:external-credit-accounts",
    externalLoader,
    { freshMs: 60_000 },
  );
  const externalAccounts = externalResource.data ?? {};
  const externalLoading = externalResource.loading;

  const accounts = useMemo(() => {
    const firstSeen = new Set<string>();
    const core: V4Account[] = aggregate.accounts.map((account) => {
      const isFirst = !firstSeen.has(account.scope);
      if (isFirst) firstSeen.add(account.scope);
      const scopeOverrides = overrides[account.scope];
      return adaptAggregate(
        account,
        { cn: cnCredits, global: globalCredits },
        qoderCredits,
        scopeOverrides?.currentId,
        isFirst,
        Boolean(scopeOverrides?.currentId),
      );
    });
    const added: V4Account[] = Object.values(overrides).flatMap((ov) =>
      (ov.added ?? []).map((item, index) => ({
        ref: `${item.scope}:added-${index}-${item.name}`,
        scope: item.scope,
        platform: scopeToPlatform(item.scope),
        name: item.name,
        subtitle: item.note,
        credits: "—",
        state: "正常",
        tone: "ok" as const,
        note: item.note,
        current: false,
        cooling: false,
        needsRelogin: false,
        external: item.scope.endsWith("-cn") && !item.scope.startsWith("wb") && !item.scope.startsWith("trae") && !item.scope.startsWith("qoder"),
        risk: "低" as const,
      })),
    );
    const external = Object.values(externalAccounts).flat();
    return {
      accounts: [...core, ...added, ...external],
      failed: aggregate.failed,
      loading: aggregate.loading || externalLoading,
    };
  }, [aggregate.accounts, aggregate.failed, aggregate.loading, cnCredits, globalCredits, qoderCredits, externalAccounts, externalLoading, overrides]);

  const aggregateReload = aggregate.reload;
  const qoderRefresh = qoderResource.refresh;
  const externalRefresh = externalResource.refresh;
  const reload = useCallback(async () => {
    await Promise.allSettled([
      aggregateReload(),
      wbCnIds.length ? refreshCredits(wbCnIds, { region: "cn", silent: true }) : Promise.resolve(),
      wbGlobalIds.length ? refreshCredits(wbGlobalIds, { region: "global", silent: true }) : Promise.resolve(),
      qoderRefresh(),
      externalRefresh(),
    ]);
  }, [aggregateReload, wbCnIds, wbGlobalIds, refreshCredits, qoderRefresh, externalRefresh]);

  const groups = useMemo(() => {
    const order = ["wb-cn", "wb-global", "trae-cn", "trae-global", "qoder-cn", "qoder-global", "doubao-cn", "loomy-cn", "raccoon-cn"];
    const byScope = new Map<string, V4Account[]>();
    for (const account of accounts.accounts) {
      const bucket = byScope.get(account.scope);
      if (bucket) bucket.push(account);
      else byScope.set(account.scope, [account]);
    }
    return order.filter((scope) => byScope.has(scope)).map((scope) => ({
      scope,
      current: byScope.get(scope)?.find((a) => a.current),
      items: byScope.get(scope) ?? [],
    }));
  }, [accounts.accounts]);

  return { ...accounts, groups, externalAccounts, reload };
}

function scopeToPlatform(scope: string): V4Account["platform"] {
  if (scope.startsWith("wb-")) return "workbuddy";
  if (scope.startsWith("trae-")) return "trae";
  if (scope.startsWith("qoder-")) return "qoder";
  return "external";
}
