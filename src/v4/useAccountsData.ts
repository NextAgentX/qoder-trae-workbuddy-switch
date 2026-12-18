import { useEffect, useMemo, useState } from "react";

import * as api from "@/lib/api";
import {
  aggregateDisplayName,
  aggregateNeedsAttention,
  aggregateSubtitle,
  type AggregateAccount,
} from "@/lib/aggregate-accounts";
import { useAggregateAccounts } from "@/lib/use-aggregate-accounts";
import { useAccountsStore } from "@/stores/accounts";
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

function creditsOf(account: AggregateAccount, credits: Record<string, unknown>): string {
  if (account.platform === "workbuddy") {
    const entry = credits[account.data.id] as { totalRemaining?: number; ok?: boolean } | undefined;
    if (entry && entry.ok && typeof entry.totalRemaining === "number") return entry.totalRemaining.toLocaleString();
    const raw = account.data as unknown as Record<string, unknown>;
    if (typeof raw.credits === "number") return raw.credits.toLocaleString();
  }
  if (account.platform === "trae") {
    const raw = account.data as unknown as Record<string, unknown>;
    for (const key of ["credits", "creditBalance", "totalCredits", "remainingCredits"]) {
      if (typeof raw[key] === "number") return (raw[key] as number).toLocaleString();
    }
  }
  return "—";
}

function adaptAggregate(
  account: AggregateAccount,
  credits: Record<string, unknown>,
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
    credits: creditsOf(account, credits),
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

const DEMO_CREDIT_VALUES = ["1,240", "800", "2,100", "640", "1,500", "2,300", "900", "120", "980", "420", "1,180", "760"];

const DEMO_EXTERNAL_ACCOUNTS: Record<string, unknown[]> = {
  doubao: [
    { id: "doubao-main", name: "doubao-main@example.com", email: "doubao-main@example.com", remaining: 86.4, unit: "CNY" },
    { id: "doubao-backup", name: "doubao-backup@example.com", email: "doubao-backup@example.com", remaining: 12.0, unit: "CNY" },
  ],
};

export function useV4Accounts() {
  const aggregate = useAggregateAccounts();
  const overrides = useV4Store((s) => s.accountOverrides);
  const cnCredits = useAccountsStore((s) => s.creditMap);
  const globalCredits = useAccountsStore((s) => s.global.creditMap);
  const [externalAccounts, setExternalAccounts] = useState<Record<string, V4Account[]>>({});
  const [externalLoading, setExternalLoading] = useState(false);

  useEffect(() => {
    let cancelled = false;
    setExternalLoading(true);
    const providers: { id: "doubao" | "loomy" | "raccoon"; scope: string }[] = [
      { id: "doubao", scope: "doubao-cn" },
      { id: "loomy", scope: "loomy-cn" },
      { id: "raccoon", scope: "raccoon-cn" },
    ];
    const demo = api.isDemoMode();
    void Promise.all(
      providers.map(async ({ id, scope }) => {
        try {
          const list = await api.getExternalCreditProviderAccounts(id);
          if (list.length === 0 && demo) return [scope, DEMO_EXTERNAL_ACCOUNTS[id] ?? []] as const;
          return [scope, list] as const;
        } catch {
          return [scope, demo ? (DEMO_EXTERNAL_ACCOUNTS[id] ?? []) : []] as const;
        }
      }),
    ).then((results) => {
      if (cancelled) return;
      const next: Record<string, V4Account[]> = {};
      for (const [scope, list] of results) {
        next[scope] = list.map((item, index) => {
          const raw = item as unknown as Record<string, unknown>;
          const numeric = typeof raw.remaining === "number" ? raw.remaining : typeof raw.balance === "number" ? raw.balance : null;
          const unit = typeof raw.unit === "string" ? raw.unit : "";
          const amount = numeric == null
            ? "—"
            : unit.includes("¥") || unit === "CNY" || unit === "元"
              ? `¥${numeric.toFixed(2)}`
              : `${numeric.toLocaleString()}${unit === "积分" || unit === "credits" ? "" : unit}`;
          return {
            ref: `${scope}:${String(raw.id ?? index)}`,
            scope,
            platform: "external",
            name: String(raw.name ?? raw.email ?? raw.accountName ?? `外部账号 ${index + 1}`),
            subtitle: String(raw.email ?? ""),
            credits: amount,
            state: "正常",
            tone: "ok",
            note: "外部平台 · 独立计费与余额",
            current: index === 0,
            cooling: false,
            needsRelogin: false,
            external: true,
            risk: "低",
            rawId: String(raw.id ?? index),
            raw: item,
          } satisfies V4Account;
        });
      }
      setExternalAccounts(next);
      setExternalLoading(false);
    });
    return () => { cancelled = true; };
  }, []);

  const accounts = useMemo(() => {
    const firstSeen = new Set<string>();
    const demo = api.isDemoMode();
    const core: V4Account[] = aggregate.accounts.map((account, index) => {
      const isFirst = !firstSeen.has(account.scope);
      if (isFirst) firstSeen.add(account.scope);
      const scopeOverrides = overrides[account.scope];
      const adapted = adaptAggregate(
        account,
        account.scope === "wb-cn" ? cnCredits : account.scope === "wb-global" ? globalCredits : {},
        scopeOverrides?.currentId,
        isFirst,
        Boolean(scopeOverrides?.currentId),
      );
      if (demo && adapted.credits === "—" && !adapted.needsRelogin) {
        adapted.credits = DEMO_CREDIT_VALUES[index % DEMO_CREDIT_VALUES.length];
      }
      return adapted;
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
      accounts: [...core, ...added, ...external].map((account) => ({
        ...account,
        credits: overrides[account.scope]?.checkedIn?.includes(account.ref) && /^[\d,]+$/.test(account.credits)
          ? (Number(account.credits.replace(/,/g, "")) + 10).toLocaleString()
          : account.credits,
      })),
      failed: aggregate.failed,
      loading: aggregate.loading || externalLoading,
      reload: aggregate.reload,
    };
  }, [aggregate.accounts, aggregate.failed, aggregate.loading, aggregate.reload, cnCredits, globalCredits, externalAccounts, externalLoading, overrides]);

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

  return { ...accounts, groups, externalAccounts };
}

function scopeToPlatform(scope: string): V4Account["platform"] {
  if (scope.startsWith("wb-")) return "workbuddy";
  if (scope.startsWith("trae-")) return "trae";
  if (scope.startsWith("qoder-")) return "qoder";
  return "external";
}
