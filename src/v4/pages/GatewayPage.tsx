import { useShallow } from "zustand/react/shallow";
import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { useNavigate } from "react-router-dom";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { PageHead, SegTabs } from "../ui";
import { ErrorBoundary } from "../ErrorBoundary";
import { useV4Store } from "../store";
import { useGatewayStore } from "@/stores/gateway";
import { GatewayLogsSection } from "../features/gateway/GatewayLogsSection";
import { GatewayOverviewSection } from "../features/gateway/GatewayOverviewSection";
import { GatewayKeysSection } from "../features/gateway/GatewayKeysSection";
import { GatewayModelsSection } from "../features/gateway/GatewayModelsSection";
import { GatewayNamespacesSection } from "../features/gateway/GatewayNamespacesSection";
import { GatewayPoolSection } from "../features/gateway/GatewayPoolSection";
import { GatewayAuthPoolCard } from "../features/gateway/GatewayAuthPoolCard";
import { GatewayTraceDrawer } from "../features/gateway/GatewayTraceDrawer";
import { deriveLogScope } from "../features/gateway/agent-scope";
import { useGatewayLogsLive } from "../features/gateway/useGatewayLogsLive";
import { fmtLatency, fmtTs, type KeyView, type LogRowView } from "../features/gateway/gateway-page-helpers";
import {
  unifiedGatewayAddress,
  unifiedGatewayHost,
  unifiedGatewayPort,
  useUnifiedGatewayRuntime,
} from "../features/gateway/unified-runtime";
import "../features/gateway/gateway.css";
import { FusionGatewayWorkbench } from "../features/fusion/gateway/FusionGatewayWorkbench";

/** v13：唯一网关（统一网关）的 6 项子视图。 */
const UNIFIED_GW_SECS = [
  ["u-ov", "概览"],
  ["u-ns", "命名空间"],
  ["u-keys", "密钥"],
  ["u-models", "模型目录"],
  ["u-pool", "账号池"],
  ["logs", "请求日志"],
] as const;

/** 兼容旧会话内的子视图 id：全部归一为统一网关 6 项。 */
const LEGACY_SUB_ALIAS: Record<string, string> = {
  overview: "u-ov",
  keys: "u-keys",
  models: "u-models",
  pool: "u-pool",
};

export function GatewayPage() {
  const store = useV4Store(useShallow((s) => ({
    addAudit: s.addAudit, gwSub: s.gwSub,
    logFilter: s.logFilter, logPlatform: s.logPlatform, logQuery: s.logQuery, set: s.set, tls: s.tls,
    readonly: s.readonly, anno: s.anno,
  })));
  const gateway = useGatewayStore(useShallow((s) => ({
    models: s.models, logs: s.logs, unifiedLogs: s.unifiedLogs, disabled: s.disabled, loading: s.loading,
    loadAll: s.loadAll, loadUnifiedLogs: s.loadUnifiedLogs, setModelDisabled: s.setModelDisabled, refreshModels: s.refreshModels,
  })));
  const unified = useUnifiedGatewayRuntime((s) => s.snapshot);
  const unifiedError = useUnifiedGatewayRuntime((s) => s.error);
  const refreshUnifiedGateway = useUnifiedGatewayRuntime((s) => s.refresh);
  const [unifiedKeys, setUnifiedKeys] = useState<Awaited<ReturnType<typeof api.listUnifiedApiKeys>>["keys"]>([]);
  const [unifiedPool, setUnifiedPool] = useState<Awaited<ReturnType<typeof api.getUnifiedGatewayPoolOverview>> | null>(null);
  // v20：账号池三态真实接线 —— 首次加载骨架（aria-busy）、失败错误卡 + 重试；刷新已有数据时不闪骨架。
  const [poolLoading, setPoolLoading] = useState(true);
  const [poolError, setPoolError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const navigate = useNavigate();
  /* 请求日志「解释」→ 页内决策时间线抽屉（共享 trace 抽屉只读 store.localLogs，网关日志走这里） */
  const [traceLogId, setTraceLogId] = useState<string | null>(null);

  const loadUnified = useCallback(async () => {
    setPoolLoading(true);
    try {
      await refreshUnifiedGateway();
      const [keysResult, poolResult] = await Promise.allSettled([
        api.listUnifiedApiKeys().then((r) => r.keys),
        api.getUnifiedGatewayPoolOverview(),
      ]);
      setUnifiedKeys(keysResult.status === "fulfilled" ? keysResult.value : []);
      if (poolResult.status === "fulfilled") {
        setUnifiedPool(poolResult.value);
        setPoolError(null);
      } else {
        setPoolError(api.asError(poolResult.reason));
      }
    } catch (error) {
      setPoolError(api.asError(error));
    } finally {
      setPoolLoading(false);
    }
  }, [refreshUnifiedGateway]);

  useEffect(() => {
    void gateway.loadAll();
    void gateway.loadUnifiedLogs();
    void loadUnified();
    const onRefresh = () => { void gateway.loadAll(); void gateway.loadUnifiedLogs(); void loadUnified(); };
    window.addEventListener("v4-gateway-refresh", onRefresh);
    return () => window.removeEventListener("v4-gateway-refresh", onRefresh);
  }, [gateway.loadAll, gateway.loadUnifiedLogs, loadUnified]);

  // 请求日志 / 概览今日统计实时刷新（3s 轮询统一聚合日志，页面隐藏时暂停）。
  useGatewayLogsLive(gateway.loadUnifiedLogs);

  const running = unified?.running ?? false;
  const port = unifiedGatewayPort(unified);
  const addr = unifiedGatewayHost(unified);
  const displayAddr = unifiedGatewayAddress(unified);
  /* v13：页头只保留状态 / 地址胶囊；不再有网关类型切换（唯一统一网关） */
  const secs = UNIFIED_GW_SECS;
  const requestedSub = LEGACY_SUB_ALIAS[store.gwSub] ?? store.gwSub;
  const sub = secs.some((s) => s[0] === requestedSub) ? requestedSub : "u-ov";

  /* v4 网关页日志权威数据源 = 统一聚合日志（WB/Trae/Qoder 三产品环）；
     legacy `gateway.logs`（仅 WB 环）仍供旧总览页，不在此子视图使用。 */
  const logRows = useMemo<LogRowView[]>(() => gateway.unifiedLogs.map((log, index) => {
    const scope = deriveLogScope(log);
    const tags: string[] = [];
    tags.push(log.keyId ? "Key 调用" : "本地直连");
    if (log.stream) tags.push("流式");
    if ((log.attempts?.length ?? 0) > 0) tags.push(`换号 ${log.attempts?.length ?? 0} 次`);
    if (log.error) tags.push("错误");
    return {
      id: `${log.ts}-${index}`,
      raw: log,
      scope,
      time: fmtTs(log.ts),
      model: log.model ?? log.endpoint,
      account: log.account ?? "—",
      result: String(log.status),
      ok: log.status >= 200 && log.status < 400,
      latency: fmtLatency(log),
      tags,
      rule: log.selectionReason ?? (log.decision ? "有决策记录" : "—"),
    };
  }), [gateway.unifiedLogs]);

  const copyText = (text: string, msg: string) => {
    try { void navigator.clipboard?.writeText(text).catch(() => {}); } catch { /* ignore */ }
    toast(msg);
  };
  const guardWrite = () => {
    if (store.readonly) { toast("只读模式下不可执行写操作"); return false; }
    return true;
  };

  const keyViews: KeyView[] = useMemo(() => unifiedKeys.map((k) => ({
    id: k.id,
    name: k.name,
    tokenMasked: k.plaintext || `${k.prefix}${k.suffix ? `••••${k.suffix}` : "••••••••"}`,
    plaintext: k.plaintext ?? null,
    scopes: k.namespaces,
    accounts: k.scopeAccounts?.length ? k.scopeAccounts : ["全部"],
    budget: k.quotaLimit != null ? `${k.quotaLimit} ${k.quotaUnit ?? ""} / ${k.quotaPeriod ?? ""}` : "不限",
    enabled: !k.revoked,
    created: k.createdAt ? new Date(k.createdAt).toLocaleDateString("zh-CN") : "—",
    revoked: k.revoked,
    client: k.client ?? null,
    modelPlan: k.modelPlan ?? null,
    models: k.models ?? [],
    modelPatterns: k.modelPatterns ?? [],
    aliases: k.aliases ?? {},
    budgetWindows: k.budgetWindows ?? [],
  })), [unifiedKeys]);

  const traceLog = traceLogId ? logRows.find((l) => l.id === traceLogId) ?? null : null;

  let body: ReactNode = null;

  if (sub === "logs") {
    body = (
      <GatewayLogsSection
        store={store}
        logRows={logRows}
        navigate={navigate}
        onExplainTrace={(id) => setTraceLogId(id)}
      />
    );
  } else if (sub === "u-ov") {
    body = (
      <GatewayOverviewSection
        store={store}
        gateway={gateway}
        running={running}
        addr={addr}
        port={port}
        displayAddr={displayAddr}
        unified={unified}
        unifiedError={unifiedError}
        busy={busy}
        keyViews={keyViews}
        guardWrite={guardWrite}
        setBusy={setBusy}
        copyText={copyText}
        navigate={navigate}
        loadUnified={loadUnified}
      />
    );
  } else if (sub === "u-keys") {
    body = (
      <GatewayKeysSection
        store={store}
        busy={busy}
        keyViews={keyViews}
        copyText={copyText}
        guardWrite={guardWrite}
        setBusy={setBusy}
        loadUnified={loadUnified}
      />
    );
  } else if (sub === "u-models") {
    body = (
      <GatewayModelsSection
        gateway={gateway}
        busy={busy}
        setBusy={setBusy}
        guardWrite={guardWrite}
      />
    );
  } else if (sub === "u-ns") {
    body = (
      <GatewayNamespacesSection
        unified={unified}
        unifiedPool={unifiedPool}
        unifiedError={unifiedError}
        busy={busy}
        guardWrite={guardWrite}
        setBusy={setBusy}
        loadUnified={loadUnified}
      />
    );
  } else if (sub === "u-pool") {
    body = (
      <>
        <GatewayAuthPoolCard onManage={(agentId) => navigate(`/v4/accounts?view=auth&agent=${encodeURIComponent(agentId)}`)} />
        <GatewayPoolSection
          unifiedPool={unifiedPool}
          onChanged={loadUnified}
          onRetry={() => void loadUnified()}
          loading={poolLoading && !unifiedPool}
          error={poolError}
          forbidden={store.readonly}
          readonly={store.readonly}
        />
      </>
    );
  }

  return (
    <div data-role="gateway-page">
      <PageHead
        eyebrow="连接"
        anno={store.anno ? "v13 · 统一网关 6 项子视图" : undefined}
        title="网关"
        subtitle="服务、命名空间、密钥、模型目录、账号池与请求日志。"
        actions={(
          <>
            <span className={`chip ${running ? "ok" : "bad"}`} data-role="gw-status-chip">{running ? "运行中" : "已停止"}</span>
            <span className="chip outline mono" data-role="gw-addr-chip">{displayAddr}</span>
          </>
        )}
      />
      <SegTabs actPrefix="gw-sub" active={sub} onSelect={(id) => store.set({ gwSub: id })} tabs={secs.map(([id, label]) => ({ id, label }))} dataRole="v7-gw-tabs" />
      {/* A1-12：网关各子视图再包一层，单个分区渲染异常只隔离该分区，页头/子导航与抽屉仍可用。
          key={sub} 让子视图切换时整棵子树重挂载，配合 .v4gw-sub-body 做淡入 + 轻微上移；
          ErrorBoundary resetKey 契约保持不变。 */}
      <ErrorBoundary resetKey={`gw-${sub}`} dataRole="v4-gateway-section-boundary">
        <div key={sub} className="v4gw-sub-body" data-role="v4gw-sub-body">
          {body}
        </div>
      </ErrorBoundary>
      <FusionGatewayWorkbench />
      {traceLog ? <GatewayTraceDrawer log={traceLog} onClose={() => setTraceLogId(null)} /> : null}
    </div>
  );
}