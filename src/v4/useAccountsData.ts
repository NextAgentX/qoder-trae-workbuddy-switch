import { createContext, useCallback, useContext, useEffect, useMemo } from "react";

import * as api from "@/lib/api";
import type { CheckinStatusEntry, QoderCreditsRow } from "@/lib/api";
import type { AccountTokenTodayEntry } from "@/lib/types";
import {
  aggregateDisplayName,
  aggregateNeedsAttention,
  aggregateSubtitle,
  credentialNeedsRelogin,
  type AggregateAccount,
} from "@/lib/aggregate-accounts";
import { isWorkbuddyCurrent } from "@/lib/account-current";
import { useAggregateAccounts } from "@/lib/use-aggregate-accounts";
import {
  checkinTodayOf,
  todayTokensOf,
  traeProgramsOf,
  useAggregateSignals,
  type ScopeSignals,
} from "@/lib/use-aggregate-signals";
import { useCachedResource } from "@/lib/use-cached-resource";
import { useAccountsStore } from "@/stores/accounts";
import { getAgentPlugin } from "@/v4/features/plugins/agent-plugins";
import { getUpstreamGatewayStatus, listUpstreamAccounts } from "@/lib/api/upstream-accounts";
import {
  creditsOf,
  creditErrorOf,
  expiryOf,
  formatExternalAmount,
  isExternalAccountBroken,
} from "./accounts-credit";
import { useV4Store } from "./store";
import { useAgentAccounts } from "./features/accounts/useAgentAccounts";
import {
  authScopeForAgent,
  mergeUnifiedAccounts,
  unifiedCreditsText,
  unifiedBadgesOf,
} from "./features/accounts/unified-v4-accounts";
import { accountDisplayName, accountRowSub } from "./features/accounts/accounts-auth-model";
import type { AccountView } from "@/lib/api/upstream-accounts";

export interface V4Account {
  ref: string;
  scope: string;
  platform: "workbuddy" | "trae" | "qoder" | "external";
  name: string;
  subtitle: string;
  credits: string;
  /** 积分读取失败的真实原因（成功或未请求时为 undefined）。 */
  creditError?: string;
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
  /** 今日签到：true/false = 平台明确返回；null = 未取到 / 通道未开放。 */
  checkedIn: boolean | null;
  checkinDetail?: CheckinStatusEntry;
  /** 是否有 7 天内到期的可用积分。 */
  expiring: boolean;
  expiringCredits: number | null;
  expiringAt: number | null;
  programId?: string;
  programLabel?: string;
  groupName?: string;
  todayTokens?: AccountTokenTodayEntry;
  /** 网关今日日志可能被裁 ⇒ `todayTokens` 的网关部分只是下界，展示串须带 `≥`。 */
  todayTokensTruncated?: boolean;
  /** v14 W9：归属上游账本（图2 客户端手动导入账号）。存在即表示可走账本删除 / 停用 / 签到。 */
  upstreamId?: string;
  upstreamAgentId?: string;
  upstreamDisabled?: boolean;
  /** 该账号所属 Agent 是否已有真实可调度签到协议。 */
  upstreamCheckinReady?: boolean;
  /** 2API 回环端点（`http://127.0.0.1:<port>/v1`）；未起端口为 undefined。 */
  upstreamEndpoint?: string;
  /** 2API 监听是否真实在跑。 */
  upstreamRunning?: boolean;
  /** 2API 上游模型数。 */
  upstreamModelCount?: number;
  /** 2API 是否接通（后端有 base + protocol 且端口已起）。 */
  upstreamReady?: boolean;
  /** 2API 未就绪 / 规划失败的真实原因。 */
  upstreamError?: string | null;
  /** 2API 仅为适配位（planned），转发待接线。 */
  upstreamPlanned?: boolean;
  /** planned 适配位不可接线的 magpie 源码证据（仅后端提供）。 */
  upstreamPlannedEvidence?: string | null;
  /** 2API 按本地 CLI 配置 / 显式覆盖发现 base（config 位；未发现前不可直接调度）。 */
  upstreamConfig?: boolean;
  /** config 位的本地配置发现规则 / 支持协议 / 跳过原因（仅后端提供）。 */
  upstreamConfigEvidence?: string | null;
  /** planned 适配位的可执行替代路径。 */
  upstreamAlternative?: string | null;
  /** 上游账本账号的路由权重（1..=100；null = 默认权重）。 */
  upstreamWeight?: number | null;
  /** 该账号最近一次实际查询积分的时间（earliest updatedAt 等），仅用于详情。 */
  creditUpdatedAt?: number | null;
  /** P2 统一投影（accounts_overview）：授权账号的额度 / 默认 / 待重登 / 徽标以同一投影为准。 */
  unified?: AccountView;
  unifiedAgentId?: string;
  unifiedAccountId?: string;
}

/** 把统一投影里的授权账号（旧账号列表里没有）适配为 V4Account，保证登录后立即可见。 */
function unifiedToV4Account(agentId: string, account: AccountView, _index: number): V4Account {
  const scope = authScopeForAgent(agentId);
  const platform: V4Account["platform"] =
    scope.startsWith("wb-") ? "workbuddy" : scope.startsWith("qoder-") ? "qoder" : "external";
  const name = accountDisplayName(account);
  const sub = accountRowSub(account);
  const agentName = getAgentPlugin(agentId)?.name ?? agentId;
  const needsRelogin = account.needsRelogin;
  const badges = unifiedBadgesOf(account).map((b) => b.label).join(" · ");
  return {
    ref: `${scope}:${account.id}`,
    scope,
    platform,
    name,
    subtitle: sub || agentName,
    credits: unifiedCreditsText(account.quota) ?? "—",
    state: needsRelogin ? "待重登" : "正常",
    tone: needsRelogin ? "bad" : "ok",
    note: badges || "授权登录 · 授权中心统一管理",
    current: account.inUse || account.default,
    cooling: false,
    needsRelogin,
    external: platform === "external",
    risk: needsRelogin ? "高" : "低",
    rawId: account.id,
    raw: account,
    checkedIn: null,
    checkinDetail: undefined,
    expiring: false,
    expiringCredits: null,
    expiringAt: null,
    groupName: agentName,
    unified: account,
    unifiedAgentId: agentId,
    unifiedAccountId: account.id,
  };
}

import type { AppStatus } from "@/lib/types";

function adapterCurrent(
  account: AggregateAccount,
  signals: ScopeSignals | undefined,
  wbStatus: { cn?: AppStatus; global?: AppStatus },
): boolean {
  if (account.platform === "workbuddy") {
    const status = account.scope === "wb-global" ? wbStatus.global : wbStatus.cn;
    return isWorkbuddyCurrent(account.data, status?.current);
  }
  if (account.platform === "trae") {
    return traeProgramsOf(signals, account).some((program) => program.current);
  }
  if (account.platform === "qoder") {
    return Boolean(signals?.qoderPrograms.some((program) => program.currentUid === account.data.uid));
  }
  return false;
}

function adaptAggregate(
  account: AggregateAccount,
  credits: { cn: Record<string, unknown>; global: Record<string, unknown> },
  qoderCredits: Record<string, Record<string, QoderCreditsRow>>,
  signals: ScopeSignals | undefined,
  wbStatus: { cn?: AppStatus; global?: AppStatus },
  demo: boolean,
  currentOverrideId: string | undefined,
  isFirstInScope: boolean,
  checkedOverride: boolean,
  creditUpdatedAt: number | null,
): V4Account {
  const dead = credentialNeedsRelogin(account);
  const attention = aggregateNeedsAttention(account);
  const current = demo
    ? (currentOverrideId ? currentOverrideId === account.ref : isFirstInScope)
    : adapterCurrent(account, signals, wbStatus);

  const traePackages = account.platform === "trae" ? signals?.traeCredits.get(account.data.userId) : undefined;
  const expiry = expiryOf(account, credits, traePackages);
  const expiring = (expiry.expiringCredits ?? 0) > 0;

  let checkedIn: boolean | null = null;
  if (checkedOverride) checkedIn = true;
  else if (signals) checkedIn = checkinTodayOf(signals, account);
  else if (account.platform === "trae" && account.data.checkedToday) checkedIn = true;

  const groupName = account.platform === "workbuddy"
    ? (account.data.groupName ?? account.data.enterpriseName ?? "").trim()
    : account.platform === "qoder"
      ? (account.data.group ?? "").trim()
      : "";

  let programId: string | undefined;
  let programLabel: string | undefined;
  if (account.platform === "qoder") {
    const programs = signals?.qoderPrograms ?? [];
    const ready = programs.find((p) => p.id === "desktop-app" && p.state === "ready")
      ?? programs.find((p) => p.state === "ready");
    programId = ready?.id;
    programLabel = ready?.label;
  }

  const tone: V4Account["tone"] = dead ? "bad" : attention ? "warn" : expiring ? "warn" : "ok";
  const state = dead ? "需重新登录" : attention ? "需处理" : expiring ? "临期" : "正常";
  const rawId = account.platform === "workbuddy"
    ? account.data.id
    : account.platform === "trae"
      ? account.data.userId
      : account.data.uid;

  return {
    ref: account.ref,
    scope: account.scope,
    platform: account.platform,
    name: aggregateDisplayName(account),
    subtitle: aggregateSubtitle(account) || groupName,
    credits: creditsOf(account, credits, qoderCredits),
    creditError: creditErrorOf(account, credits, qoderCredits) ?? undefined,
    state,
    tone,
    note: (
      account.platform === "workbuddy" || account.platform === "trae" || account.platform === "qoder"
        ? (account.data.remark ?? "")
        : ""
    ).trim(),
    current,
    cooling: account.platform === "trae" ? Boolean(account.data.cooldownType) : false,
    needsRelogin: dead,
    external: false,
    risk: dead ? "高" : (attention || expiring) ? "中" : "低",
    rawId,
    raw: account.data,
    checkedIn,
    checkinDetail: signals?.checkinDetail.get(rawId),
    expiring,
    expiringCredits: expiry.expiringCredits,
    expiringAt: expiry.expiringAt,
    programId,
    programLabel,
    groupName,
    todayTokens: todayTokensOf(signals, account),
    todayTokensTruncated: signals?.todayTokensTruncated ?? false,
    creditUpdatedAt,
  };
}

export function useV4Accounts() {
  const aggregate = useAggregateAccounts();
  // P2：账号页三视图共用统一账号投影（accounts_overview）——服务视图 / 表格视图的授权账号
  // 额度、待重登、默认与在用状态都以此为准；旧聚合数据源继续提供平台账号池与外部账号。
  const unified = useAgentAccounts();
  const demo = api.isDemoMode();
  const overrides = useV4Store((s) => s.accountOverrides);
  const cnCredits = useAccountsStore((s) => s.creditMap);
  const globalCredits = useAccountsStore((s) => s.global.creditMap);
  const cnStatus = useAccountsStore((s) => s.status);
  const globalStatus = useAccountsStore((s) => s.global.status);
  const ensureCredits = useAccountsStore((s) => s.ensureCredits);
  const refreshCredits = useAccountsStore((s) => s.refreshCredits);
  const refreshAllStatus = useAccountsStore((s) => s.refreshAllStatus);

  /* 当前登录账号来自客户端认证文件（WB status）；v4 不在旧 Layout 内，需要自己拉一次。 */
  useEffect(() => {
    void refreshAllStatus();
  }, [refreshAllStatus]);

  /* 签到 / 今日 Token / 程序位 / 临期包等真实信号（与旧聚合页共用同一套取数逻辑）。
     v4 不展示「旅行中」chip，跳过逐账号 get_travel_status 上游请求，避免拖慢整页。 */
  const signalsState = useAggregateSignals(aggregate.accounts, { includeTravel: false });
  const signalsReload = signalsState.reload;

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
          note: "外部 Agent · 独立计费",
          current: false,
          cooling: false,
          needsRelogin: false,
          external: true,
          risk: broken ? "中" : "低",
          rawId: String(raw.id ?? index),
          raw: item,
          checkedIn: null,
          expiring: false,
          expiringCredits: null,
          expiringAt: null,
          groupName: "",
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

  /* v14 W9：图2 客户端手动导入账号（本机上游账本）。脱敏列表并入账号页；
     凭据不下发，删除 / 停用 / 签到走账本与 core 编排。
     v15 R3：按 Agent 拉取 2API 监听实况（端口 / 模型数 / 就绪原因）。 */
  const upstreamLoader = useCallback(async (): Promise<V4Account[]> => {
    let list: Awaited<ReturnType<typeof listUpstreamAccounts>>;
    try {
      list = await listUpstreamAccounts();
    } catch {
      return [];
    }
    const agentIds = [...new Set(list.map((item) => item.agentId))];
    const statuses = new Map<string, Awaited<ReturnType<typeof getUpstreamGatewayStatus>>>();
    await Promise.all(
      agentIds.map(async (agentId) => {
        try {
          statuses.set(agentId, await getUpstreamGatewayStatus(agentId));
        } catch {
          /* 取数失败给空状态，不阻断账号列表。 */
        }
      }),
    );
    return list.map((item) => {
      const agent = getAgentPlugin(item.agentId);
      const disabled = !item.enabled;
      const status = statuses.get(item.agentId);
      const planned = status?.api2Status === "planned" || status?.status === "planned";
      const config = status?.api2Status === "config" || status?.status === "config";
      const port = status?.port ?? null;
      const endpoint =
        status?.running && port ? `http://127.0.0.1:${port}/v1` : undefined;
      return {
        ref: `${item.scope}:${item.id}`,
        scope: item.scope,
        platform: "external",
        name: item.name,
        subtitle: agent?.name ?? item.agentId,
        credits: "—",
        state: disabled ? "已停用" : "正常",
        tone: disabled ? "warn" : "ok",
        note: item.note || "手动导入 · 上游适配位",
        current: false,
        cooling: false,
        needsRelogin: false,
        external: true,
        risk: "低",
        rawId: item.id,
        raw: item,
        checkedIn: null,
        checkinDetail: undefined,
        expiring: false,
        expiringCredits: null,
        expiringAt: null,
        groupName: agent?.name ?? "",
        upstreamId: item.id,
        upstreamAgentId: item.agentId,
        upstreamDisabled: disabled,
        upstreamCheckinReady: agent?.checkin === true,
        upstreamEndpoint: endpoint,
        upstreamRunning: status?.running ?? false,
        upstreamModelCount: status?.models?.length ?? 0,
        upstreamReady: Boolean(status?.running),
        upstreamError: status?.error ?? status?.plannedEvidence ?? null,
        upstreamPlanned: planned,
        upstreamPlannedEvidence: status?.plannedEvidence ?? null,
        upstreamConfig: config,
        upstreamConfigEvidence: status?.configEvidence ?? null,
        upstreamAlternative: status?.alternative ?? null,
        upstreamWeight: item.weight ?? null,
      };
    });
  }, []);
  const upstreamResource = useCachedResource<V4Account[]>(
    "v4:upstream-ledger-accounts",
    upstreamLoader,
    { freshMs: 60_000 },
  );
  const upstreamAccounts = upstreamResource.data ?? [];
  const upstreamLoading = upstreamResource.loading;

  const accounts = useMemo(() => {
    const firstSeen = new Set<string>();
    const wbStatus = { cn: cnStatus ?? undefined, global: globalStatus ?? undefined };
    const core: V4Account[] = aggregate.accounts.map((account) => {
      const isFirst = !firstSeen.has(account.scope);
      if (isFirst) firstSeen.add(account.scope);
      const scopeOverrides = demo ? overrides[account.scope] : undefined;
      const scopeSignals = signalsState.byScope.get(account.scope as never);
      const creditMap = account.scope === "wb-global" ? globalCredits : cnCredits;
      const creditUpdatedAt = account.platform === "workbuddy"
        ? (() => {
            const entry = creditMap[account.data.id] as { updatedAt?: number } | undefined;
            return typeof entry?.updatedAt === "number" ? entry.updatedAt : null;
          })()
        : null;
      return adaptAggregate(
        account,
        { cn: cnCredits, global: globalCredits },
        qoderCredits,
        scopeSignals,
        wbStatus,
        demo,
        scopeOverrides?.currentId,
        isFirst,
        Boolean(scopeOverrides?.checkedIn?.includes(account.ref)),
        creditUpdatedAt,
      );
    });
    /* 演示模式保留本地新增账号，方便原型验收；真实模式绝不把本地假账号混进真实账号列表。 */
    const added: V4Account[] = demo
      ? Object.values(overrides).flatMap((ov) =>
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
            rawId: `added-${index}-${item.name}`,
            checkedIn: null,
            expiring: false,
            expiringCredits: null,
            expiringAt: null,
          })),
        )
      : [];
    const external = Object.values(externalAccounts).flat();
    const legacyAccounts = [...core, ...added, ...external, ...upstreamAccounts];
    return {
      accounts: mergeUnifiedAccounts(legacyAccounts, unified.overview, unifiedToV4Account),
      failed: aggregate.failed,
      loading: aggregate.loading || externalLoading || upstreamLoading || unified.loading,
    };
  }, [aggregate.accounts, aggregate.failed, aggregate.loading, cnCredits, globalCredits, qoderCredits, externalAccounts, externalLoading, upstreamAccounts, upstreamLoading, overrides, demo, cnStatus, globalStatus, signalsState.byScope, unified.overview, unified.loading]);

  const aggregateReload = aggregate.reload;
  const qoderRefresh = qoderResource.refresh;
  const externalRefresh = externalResource.refresh;
  const upstreamRefresh = upstreamResource.refresh;
  const unifiedReload = unified.reload;
  const reload = useCallback(async () => {
    await Promise.allSettled([
      aggregateReload(),
      refreshAllStatus(),
      signalsReload(),
      wbCnIds.length ? refreshCredits(wbCnIds, { region: "cn", silent: true }) : Promise.resolve(),
      wbGlobalIds.length ? refreshCredits(wbGlobalIds, { region: "global", silent: true }) : Promise.resolve(),
      qoderRefresh(),
      externalRefresh(),
      upstreamRefresh(),
      unifiedReload({ silent: true }),
    ]);
  }, [aggregateReload, refreshAllStatus, signalsReload, wbCnIds, wbGlobalIds, refreshCredits, qoderRefresh, externalRefresh, upstreamRefresh, unifiedReload]);

  const groups = useMemo(() => {
    const order = [
      "wb-cn", "wb-global", "trae-cn", "trae-global", "qoder-cn", "qoder-global",
      "doubao-cn", "loomy-cn", "raccoon-cn",
      // v14 W9：图2 客户端 Agent 的作用域（手动导入账号入库后的分组）。
      "kimi-cn", "zcode-cn", "codebuddy-cn", "gemini-cn", "copilot-cn",
      "pi-cn", "grokbuild-cn", "mcode-cn", "agy-cn", "omp-cn",
      // P2：授权中心接入的其余客户端 Agent（登录后账号在服务视图 / 表格视图可见）。
      "codex-cn", "claude-cn", "dsh-cn",
    ];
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

  return { ...accounts, groups, externalAccounts, reload, signalsLoading: signalsState.loading };
}

/** V4App 只取一次重聚合数据（含签到 / Token / 积分等昂贵信号），页面与平台分区通过上下文共享。 */
export type V4AccountsResult = ReturnType<typeof useV4Accounts>;
export const V4AccountsContext = createContext<V4AccountsResult | null>(null);

/** 供 V4App 内的页面与平台分区读取共享账号数据；禁止在 Provider 外调用。 */
export function useV4AccountsShared(): V4AccountsResult {
  const ctx = useContext(V4AccountsContext);
  if (!ctx) throw new Error("useV4AccountsShared must be used inside V4AccountsContext.Provider");
  return ctx;
}

function scopeToPlatform(scope: string): V4Account["platform"] {
  if (scope.startsWith("wb-")) return "workbuddy";
  if (scope.startsWith("trae-")) return "trae";
  if (scope.startsWith("qoder-")) return "qoder";
  return "external";
}