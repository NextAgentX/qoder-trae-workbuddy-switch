/**
 * 网关「账号池」子视图（v14：跨平台统一分组 + 逐账号可操作）。
 *
 * 数据源恒为 `unified_gateway_pool_overview`；行结构 / 状态 / 计数 / 操作由
 * {@link normalizePools} 统一派生（`gateway-pool-model.ts`），不再每个平台各写一套列。
 * 写操作复用三条产品线既有命令：
 * - 排除 / 取消排除；禁用 / 启用（仅 WorkBuddy 池落盘）；恢复冷却 / 解除暂停；
 * - **指定账号 / 取消指定**（显式粘性绑定）：WB 写 pinned 策略；Trae / Qoder 写各自网关
 *   配置的 `preferredUid`。三者均为既有落盘路径，本组件只做统一入口与归一。
 * 成功后回调 `onChanged` 重新拉取账号池，并就地刷新本地偏好态让按钮即时翻转。
 */
import { useEffect, useState } from "react";
import { toast } from "sonner";

import { KV, V4Drawer } from "@/v4/ui";
import { AgentLogo } from "../plugins/AgentLogo";
import * as api from "@/lib/api";
import type { UnifiedGatewayPoolOverview } from "@/lib/api/gateway";
import type { AccountStrategyMap, Region } from "@/lib/types";
import { scopeAgentMeta, type Scope } from "@/lib/scope";
import {
  DEFAULT_QODER_GATEWAY_CONFIG,
  normalizeQoderGatewayConfig,
  toQoderGatewayConfigRaw,
} from "@/lib/qoder-gateway";
import {
  DEFAULT_TRAE_GATEWAY_CONFIG,
  normalizeTraeGatewayConfig,
  toTraeGatewayConfigRaw,
} from "@/lib/trae-gateway";
import {
  normalizePools,
  platformOfTarget,
  regionOfTarget,
  type PoolRowAction,
  type PoolRowView,
  type PoolView,
} from "./gateway-pool-model";
import {
  filterPoolRows,
  isPoolFilterActive,
  POOL_FILTER_STATUS_OPTIONS,
  type PoolFilterStatus,
} from "./gateway-pool-filter";

interface GatewayPoolSectionProps {
  unifiedPool: UnifiedGatewayPoolOverview | null;
  /** 一次写操作成功后重新拉取账号池。 */
  onChanged: () => void;
  /** 只读模式：隐藏全部操作按钮。 */
  readonly?: boolean;
  /** v20：账号池加载中（骨架 + aria-busy）；缺省 false 保持 v19 兜底行为。 */
  loading?: boolean;
  /** v20：账号池加载错误消息；传入时优先渲染 role=alert 错误卡。 */
  error?: string | null;
  /** v20：错误卡重试回调；缺省回退 onChanged（组件已有加载函数）。 */
  onRetry?: () => void;
  /** v20：显式无权限/只读（如后端 forbidden 码）；与 readonly 等价隐藏写操作并给出说明。 */
  forbidden?: boolean;
}

const ACTION_LABEL: Record<PoolRowAction, string> = {
  exclude: "排除",
  unexclude: "取消排除",
  disable: "禁用",
  enable: "启用",
  revive: "恢复",
  clear_error: "清除错误",
  pin: "指定",
  unpin: "取消指定",
};

type TraeConfig = ReturnType<typeof normalizeTraeGatewayConfig>;
type QoderConfig = ReturnType<typeof normalizeQoderGatewayConfig>;

/** 状态徽标色调（与既有池卡口径一致：可用 ok / 冷却 warn / 其余 bad）。 */
function statusTone(row: PoolRowView): "ok" | "warn" | "bad" {
  if (row.status === "available") return "ok";
  if (row.status === "cooling" || row.status === "needs_verification") return "warn";
  return "bad";
}

/** 错误消息是否为权限/只读类（后端 forbidden / 403 等）；命中时错误卡按无权限渲染、不展示写操作。 */
function isForbiddenError(error: string | null | undefined): boolean {
  return Boolean(error && /forbidden|403|无权限|没有权限|权限不足|unauthorized/i.test(error));
}

/** WB 策略里当前被 pinned 的账号 uid；非 pinned 策略返回 null。 */
function wbPinnedUid(map: AccountStrategyMap | null, region: Region | null): string | null {
  if (!map || !region) return null;
  const strategy = map[region]?.strategy;
  return strategy?.kind === "pinned" ? strategy.account_id : null;
}

/** 一次写操作后，本地偏好态同步到新值（让按钮在 onChanged 重拉前就翻转）。 */
interface AffinityContext {
  wbStrategy: AccountStrategyMap | null;
  traeConfig: TraeConfig | null;
  qoderConfig: QoderConfig | null;
}

/** 按平台 × 动作分派到既有命令；返回命令结果。无法分派的动作抛错（UI 不应展示它）。 */
async function dispatchAction(
  pool: PoolView,
  row: PoolRowView,
  action: PoolRowAction,
  affinity: AffinityContext,
) {
  const region = regionOfTarget(pool.target);
  switch (pool.platform) {
    case "wb":
      switch (action) {
        case "exclude":
          return api.setGatewayPoolExclusion(region ?? "cn", row.uid, true, "");
        case "unexclude":
          return api.setGatewayPoolExclusion(region ?? "cn", row.uid, false, "");
        case "disable":
          return api.setGatewayAccountDisabled(row.uid, true, "统一账号池手动禁用");
        case "enable":
          return api.setGatewayAccountDisabled(row.uid, false);
        case "revive":
          return api.reviveGatewayAccount(row.uid);
        // 指定 = 把策略钉到该账号；取消指定 = 回到默认顺序策略（后端默认 Sequential）。
        case "pin":
          return api.saveAccountStrategy(region ?? "cn", { kind: "pinned", account_id: row.uid });
        case "unpin":
          return api.saveAccountStrategy(region ?? "cn", { kind: "sequential" });
      }
      break;
    case "trae":
      if (action === "exclude") return api.setTraeGatewayPoolExclusion(undefined, row.uid, true, "");
      if (action === "unexclude") return api.setTraeGatewayPoolExclusion(undefined, row.uid, false, "");
      if (action === "revive") return api.traeClearCooldown(row.uid, undefined);
      if (action === "pin" || action === "unpin") {
        const base = affinity.traeConfig ?? normalizeTraeGatewayConfig(null);
        const preferredUid =
          action === "pin" ? row.uid : DEFAULT_TRAE_GATEWAY_CONFIG.preferredUid;
        return api.saveTraeGatewayConfig(toTraeGatewayConfigRaw({ ...base, preferredUid }));
      }
      break;
    case "qoder":
      if (action === "exclude") return api.setQoderGatewayPoolExclusion(pool.target, row.uid, true, "");
      if (action === "unexclude") return api.setQoderGatewayPoolExclusion(pool.target, row.uid, false, "");
      if (action === "revive") return api.qoderRefreshAccount(pool.target as Scope, row.uid);
      if (action === "pin" || action === "unpin") {
        const base = affinity.qoderConfig ?? normalizeQoderGatewayConfig(null);
        const preferredUid =
          action === "pin" ? row.uid : DEFAULT_QODER_GATEWAY_CONFIG.preferredUid;
        return api.saveQoderGatewayConfig(toQoderGatewayConfigRaw({ ...base, preferredUid }));
      }
      break;
    case "upstream":
    case "provider":
      if (action === "clear_error") return api.clearUnifiedGatewayRests(pool.target, row.uid);
      break;
    case "external":
      break;
  }
  throw new Error(`平台 ${pool.platform} 不支持操作 ${action}`);
}

export function GatewayPoolSection({
  unifiedPool,
  onChanged,
  readonly,
  loading = false,
  error = null,
  onRetry,
  forbidden = false,
}: GatewayPoolSectionProps) {
  const [wbStrategy, setWbStrategy] = useState<AccountStrategyMap | null>(null);
  const [traeConfig, setTraeConfig] = useState<TraeConfig | null>(null);
  const [qoderConfig, setQoderConfig] = useState<QoderConfig | null>(null);
  const [actingUid, setActingUid] = useState<string | null>(null);
  // G1 池内筛选条：搜索（name/uid 本地过滤）+ 状态类别下拉；纯函数见 gateway-pool-filter.ts。
  const [filterQuery, setFilterQuery] = useState("");
  const [filterStatus, setFilterStatus] = useState<PoolFilterStatus>("all");
  // v20 禁用确认抽屉：点击「禁用」不再直接执行，先经 V4Drawer 二次确认（焦点陷阱/还焦由 V4Drawer 统一提供）。
  const [confirmTarget, setConfirmTarget] = useState<{ pool: PoolView; row: PoolRowView } | null>(null);
  const [confirming, setConfirming] = useState(false);

  // 拉取三条产品线各自的「指定账号」落盘值：WB 策略 map；Trae / Qoder 网关配置。
  // 失败不阻断账号池渲染（只读投影照常），偏好态回落 null = 没有指定。
  useEffect(() => {
    let alive = true;
    void (async () => {
      const [wb, trae, qoder] = await Promise.allSettled([
        api.getAccountStrategy(),
        api.getTraeGatewayConfig(),
        api.getQoderGatewayConfig(),
      ]);
      if (!alive) return;
      if (wb.status === "fulfilled") setWbStrategy(wb.value);
      if (trae.status === "fulfilled") setTraeConfig(normalizeTraeGatewayConfig(trae.value));
      if (qoder.status === "fulfilled") setQoderConfig(normalizeQoderGatewayConfig(qoder.value));
    })();
    return () => {
      alive = false;
    };
  }, []);

  const affinity: AffinityContext = { wbStrategy, traeConfig, qoderConfig };

  // 各池当前被指定的账号 uid（WB 按区域；Trae / Qoder 配置为产品级全局）。
  const preferredByTarget: Record<string, string | null> = {};
  for (const pool of unifiedPool?.pools ?? []) {
    const platform = platformOfTarget(pool.target);
    if (platform === "wb") {
      preferredByTarget[pool.target] = wbPinnedUid(wbStrategy, regionOfTarget(pool.target));
    } else if (platform === "trae") {
      preferredByTarget[pool.target] = traeConfig?.preferredUid ?? null;
    } else if (platform === "qoder") {
      preferredByTarget[pool.target] = qoderConfig?.preferredUid ?? null;
    }
  }

  const pools = normalizePools(unifiedPool, preferredByTarget);

  // G1 计数：Y=全部账号行数，X=当前筛选后行数（跨池汇总；池头计数不随筛选改变）。
  const allAccountCount = pools.reduce((sum, pool) => sum + pool.rows.length, 0);
  const filteredAccountCount = pools.reduce(
    (sum, pool) => sum + filterPoolRows(pool.rows, filterQuery, filterStatus).length,
    0,
  );
  const filterActive = isPoolFilterActive(filterQuery, filterStatus);

  // 保守语义：页面层（GatewayPage）初始值与拉取失败回落都是 null，组件无法区分
  // 「尚未加载」与「加载失败」，统一按「数据不可用」渲染异常态，绝不伪造池/账号数据。
  const poolUnavailable = unifiedPool == null;
  // v20：readonly 显式只读、forbidden 显式无权限、或错误消息命中 forbidden/403，均按只读态处理。
  const permissionDenied = readonly || forbidden || isForbiddenError(error);
  // v20 B11：刷新失败但已有旧池数据（pools.length > 0）时保留旧表 + 顶部紧凑错误条；
  // 仅在无旧数据时才用整块错误卡替换。loading 优先于一切（见下方渲染分支）。
  const staleError = Boolean(error && pools.length > 0);
  const retry = onRetry ?? onChanged;

  async function handleAction(pool: PoolView, row: PoolRowView, action: PoolRowAction) {
    if (readonly || actingUid) return;
    // 禁用（disable）是终态落盘操作，改由确认抽屉承接，不在此直接执行；其余动作可逆，直接执行。
    setActingUid(row.uid);
    try {
      await dispatchAction(pool, row, action, affinity);
      // 就地同步偏好态：WB 写回策略 map；Trae / Qoder 写回配置 preferredUid。
      if (action === "pin" || action === "unpin") {
        const fallback = action === "pin" ? row.uid : null;
        if (pool.platform === "wb") {
          const region = regionOfTarget(pool.target);
          if (region) {
            setWbStrategy((prev) => ({
              ...(prev ?? {}),
              [region]: {
                strategy:
                  action === "pin"
                    ? { kind: "pinned", account_id: row.uid }
                    : { kind: "sequential" },
                selected: prev?.[region]?.selected ?? null,
              },
            } as AccountStrategyMap));
          }
        } else if (pool.platform === "trae") {
          setTraeConfig((prev) => {
            const base = prev ?? normalizeTraeGatewayConfig(null);
            return { ...base, preferredUid: fallback ?? DEFAULT_TRAE_GATEWAY_CONFIG.preferredUid };
          });
        } else if (pool.platform === "qoder") {
          setQoderConfig((prev) => {
            const base = prev ?? normalizeQoderGatewayConfig(null);
            return { ...base, preferredUid: fallback ?? DEFAULT_QODER_GATEWAY_CONFIG.preferredUid };
          });
        }
      }
      toast.success(
        action === "exclude"
          ? "已排除该账号"
          : action === "unexclude"
            ? "已取消排除"
            : action === "disable"
              ? "已禁用该账号"
              : action === "enable"
                ? "已启用该账号"
                : action === "pin"
                  ? "已指定该账号"
                  : action === "unpin"
                    ? "已取消指定"
                    : action === "clear_error"
                      ? "已清除错误"
                      : row.reviveLabel === "刷新"
                      ? "已刷新该账号令牌"
                      : "已恢复该账号",
      );
      onChanged();
    } catch (error) {
      toast.error("操作失败", { description: api.asError(error) });
    } finally {
      setActingUid(null);
    }
  }

  /** v20 禁用确认抽屉「确认禁用」：仅在用户显式确认后调用禁用命令；取消 / 关闭不触发任何 API。 */
  async function confirmDisable() {
    if (!confirmTarget || confirming) return;
    const { pool, row } = confirmTarget;
    setConfirming(true);
    setActingUid(row.uid);
    try {
      await dispatchAction(pool, row, "disable", affinity);
      toast.success("已禁用该账号");
      onChanged();
      setConfirmTarget(null);
    } catch (error) {
      toast.error("操作失败", { description: api.asError(error) });
    } finally {
      setActingUid(null);
      setConfirming(false);
    }
  }

  return (
    <>
    <section className="card" aria-busy={loading || undefined}>
      <div className="card-head">
        <h3>账号池（全部 Agent 统一入口）</h3>
        {loading ? (
          <span className="card-sub">账号池加载中…</span>
        ) : error ? (
          <span className="card-sub">账号池加载失败</span>
        ) : poolUnavailable ? (
          <span className="card-sub">账号池数据尚未加载或加载失败</span>
        ) : (
          <span className="card-sub">
            在池账号 {pools.reduce((sum, p) => sum + p.total, 0)} · 已排除{" "}
            {pools.reduce((sum, p) => sum + p.excluded, 0)}
          </span>
        )}
        <span className="grow" />
        <span className="chip outline" data-role="v4gw-pool-count-chip">
          {loading ? "加载中" : poolUnavailable ? "未加载" : `${pools.length} 个池`}
        </span>
      </div>

      {/* v20 只读 / 无权限提示：明确说明原因，且不渲染任何行内写操作按钮 */}
      {permissionDenied ? (
        <div className="notice v4gw-pool-readonly-notice" role="status" data-role="v4gw-pool-readonly">
          {forbidden || isForbiddenError(error)
            ? "当前账号池为无权限 / 只读状态：禁用、排除、指定等写操作已隐藏。请联系管理员开通权限后重试。"
            : "当前为只读模式：禁用、排除、指定等写操作已隐藏；如需变更请切换可写账号或联系管理员。"}
        </div>
      ) : null}

      {/* v20 加载态：稳定高度骨架行 + aria-busy，避免近瞬时闪烁与布局跳动 */}
      {loading ? (
        <div
          className="v4gw-pool-skeleton"
          data-role="v4gw-pool-loading"
          aria-busy="true"
          aria-label="账号池加载中"
        >
          {[0, 1, 2, 3].map((i) => (
            <div className="v4gw-pool-skeleton-row" key={i}>
              <span className="v20-skeleton" style={{ width: "24%", height: 14 }} />
              <span className="v20-skeleton" style={{ width: "14%", height: 14 }} />
              <span className="v20-skeleton" style={{ width: "10%", height: 14 }} />
              <span className="v20-skeleton" style={{ width: "18%", height: 14 }} />
            </div>
          ))}
        </div>
      ) : error && pools.length === 0 ? (
        <div
          className="empty v4gw-pool-state v4gw-pool-error-state"
          data-role="v4gw-pool-error"
          data-state="error"
          role="alert"
        >
          <h3>{permissionDenied ? "账号池无访问权限" : "账号池加载失败"}</h3>
          <p>
            {permissionDenied
              ? "当前账号池为只读 / 无权限状态，无法执行禁用、排除、指定等写操作。"
              : `统一网关账号池加载失败：${error}`}
          </p>
          {!permissionDenied ? (
            <button type="button" className="btn sm" data-role="v4gw-pool-error-retry" onClick={() => retry()}>
              重试
            </button>
          ) : null}
        </div>
      ) : null}

      {/* v20 B11：有旧数据时刷新失败不整块替换——头部/筛选条上方紧凑 role=alert 错误条 + 重试；
          permissionDenied（readonly/forbidden/403）时只给只读/无权限文案，不展示重试按钮。 */}
      {!loading && staleError ? (
        <div
          className="notice warn v4gw-pool-error-banner"
          data-role="v4gw-pool-error-banner"
          role="alert"
        >
          <span className="v4gw-pool-error-banner-text">
            {permissionDenied
              ? `账号池刷新失败，当前为无权限 / 只读状态：${error}`
              : `刷新账号池失败：${error}`}
          </span>
          {!permissionDenied ? (
            <button
              type="button"
              className="btn sm"
              data-role="v4gw-pool-error-retry"
              onClick={() => retry()}
            >
              重试
            </button>
          ) : null}
        </div>
      ) : null}

      {/* G1 池内筛选条：仅在有池数据时渲染；筛选只作用于池内行，池头与 colgroup 保持不变。
          B11：有旧数据 + 刷新失败（staleError）时继续渲染筛选条。 */}
      {!loading && (!error || staleError) && !poolUnavailable && pools.length > 0 ? (
        <div className="toolbar v4gw-pool-filter-bar" data-role="v4gw-pool-filter">
          <input
            type="search"
            className="v4gw-pool-filter-input"
            data-role="v4gw-pool-filter-input"
            placeholder="搜索账号名称 / UID"
            aria-label="搜索账号名称 / UID"
            value={filterQuery}
            onChange={(e) => setFilterQuery(e.target.value)}
          />
          <select
            className="v4gw-pool-filter-status"
            data-role="v4gw-pool-filter-status"
            aria-label="按状态筛选账号"
            value={filterStatus}
            onChange={(e) => setFilterStatus(e.target.value as PoolFilterStatus)}
          >
            {POOL_FILTER_STATUS_OPTIONS.map((opt) => (
              <option key={opt.value} value={opt.value}>
                {opt.label}
              </option>
            ))}
          </select>
          <span className="tiny v4gw-pool-filter-count" data-role="v4gw-pool-filter-count">
            显示 {filteredAccountCount} / {allAccountCount} 个账号
          </span>
          <span className="grow" />
          {filterActive ? (
            <button
              type="button"
              className="btn sm ghost"
              data-role="v4gw-pool-filter-clear"
              onClick={() => {
                setFilterQuery("");
                setFilterStatus("all");
              }}
            >
              清除筛选
            </button>
          ) : null}
        </div>
      ) : null}

      {!loading && (!error || staleError) && (poolUnavailable ? (
        <div
          className="empty v4gw-pool-state"
          data-role="v4gw-pool-unavailable"
          data-state="unavailable"
          role="status"
        >
          <h3>账号池数据暂不可用</h3>
          <p>
            统一网关账号池尚未加载或加载失败（当前组件仅收到 overview 快照，无法区分「加载中」与「加载失败」）。
            请确认网关运行后点击重试；不会展示推测或伪造的账号数据。
          </p>
          <button
            type="button"
            className="btn sm"
            data-role="v4gw-pool-retry"
            onClick={() => onChanged()}
          >
            重新加载
          </button>
        </div>
      ) : pools.length ? (
        pools.map((pool) => {
          // G1：每个池独立应用筛选；池头（Agent logo / 计数 chips）保持原样。
          const visibleRows = filterPoolRows(pool.rows, filterQuery, filterStatus);
          const upstreamMeta = scopeAgentMeta(pool.target as Scope);
          const poolAgentId = pool.target.startsWith("wb") ? "workbuddy"
            : pool.target.startsWith("trae") ? "trae"
              : pool.target.startsWith("qoder") ? "qoder"
                : ["doubao", "loomy", "raccoon"].includes(pool.target) ? pool.target
                  : upstreamMeta?.agentId ?? null;
          return (
          <div key={pool.target} style={{ marginBottom: 14 }}>
            <div className="card-head" style={{ marginBottom: 6 }}>
              <h3 style={{ fontSize: 13, display: "inline-flex", alignItems: "center", gap: 6 }}>
                {poolAgentId ? (
                  <AgentLogo id={poolAgentId} size="log" title={pool.platformLabel} fallback={pool.platformLabel} />
                ) : (
                  <AgentLogo id={pool.target} size="log" title={pool.platformLabel} fallback={pool.platformLabel} />
                )}
                <span className="tiny mono" style={{ marginLeft: 2, opacity: 0.7 }}>{pool.target}</span>
              </h3>
              {pool.namespaces.length ? (
                <span className="card-sub">命名空间：{pool.namespaces.join("、")}</span>
              ) : null}
              <span className="grow" />
              <span className="chip ok">可用 {pool.available}/{pool.total}</span>
              {pool.cooling ? <span className="chip warn">冷却 {pool.cooling}</span> : null}
              {pool.disabled ? <span className="chip bad">禁用 {pool.disabled}</span> : null}
              {pool.needsRelogin ? <span className="chip bad">需重登 {pool.needsRelogin}</span> : null}
              {pool.excluded ? <span className="chip bad">已排除 {pool.excluded}</span> : null}
            </div>

            {/* G2 横向滚动提示：默认桌面隐藏，窄视口由 gateway.css 媒体查询显示 */}
            <div className="v4gw-pool-scroll-hint" data-role="v4gw-pool-scroll-hint" aria-hidden="true">
              ← 左右滑动查看全部列 →
            </div>
            <div className="tbl-wrap v4gw-pool-wrap">
              <table className="tbl v4gw-pool-table" data-role="v4gw-pool-table">
                {/* 跨池逐字一致的列宽模板：账号弹性 / 状态固定 / 积分固定右对齐 / 操作固定容 3 按钮单行。
                    宽度规则在 gateway.css 的 .v4gw-col-* 上，table-layout:fixed 下由 colgroup 生效。 */}
                <colgroup data-role="v4gw-pool-colgroup">
                  <col className="v4gw-col-account" />
                  <col className="v4gw-col-status" />
                  <col className="v4gw-col-credits" />
                  <col className="v4gw-col-actions" />
                </colgroup>
                <thead>
                  <tr>
                    <th className="v4gw-col-account">账号</th>
                    <th className="v4gw-col-status">状态</th>
                    <th className="r v4gw-col-credits">积分 / 额度</th>
                    <th className="r v4gw-col-actions">操作</th>
                  </tr>
                </thead>
                <tbody>
                  {pool.rows.length === 0 ? (
                    <tr data-role="v4gw-pool-empty-row">
                      <td colSpan={4} className="v4gw-pool-empty-cell">该池暂无账号</td>
                    </tr>
                  ) : visibleRows.length === 0 ? (
                    <tr data-role="v4gw-pool-filter-empty">
                      <td colSpan={4} className="v4gw-pool-empty-cell">当前筛选下无匹配账号</td>
                    </tr>
                  ) : visibleRows.map((row) => (
                    <tr key={`${pool.target}-${row.uid}`} data-pool={row.uid} data-scope={pool.target}>
                      <td className="v4gw-col-account">
                        <div className="tiny">
                          {row.name}
                          {row.pinned ? (
                            <span className="chip ok" style={{ marginLeft: 6 }}>指定中</span>
                          ) : null}
                        </div>
                        <div className="tiny mono" style={{ opacity: 0.65 }}>{row.uid}</div>
                      </td>
                      <td className="v4gw-col-status">
                        <div className="v4gw-pool-status-cell">
                          <span className={`chip ${statusTone(row)} v4gw-pool-status-chip`}>
                            {row.statusLabel}
                          </span>
                          {row.excludedNote ? (
                            <div className="v4gw-pool-status-note">{row.excludedNote}</div>
                          ) : null}
                        </div>
                      </td>
                      <td className="r v4gw-col-credits v4gw-pool-credits">{row.creditsText}</td>
                      <td className="r v4gw-col-actions">
                        {permissionDenied || row.actions.length === 0 ? (
                          <span className="tiny v4gw-pool-action-note">{row.actionNote ?? "—"}</span>
                        ) : (
                          <div className="v4gw-pool-actions">
                            {row.actions.map((action) => (
                              <button
                                key={action}
                                type="button"
                                className="btn sm ghost v4gw-pool-action-btn"
                                data-act={`pool-${action}`}
                                disabled={actingUid === row.uid}
                                onClick={() => {
                                  // v20：禁用为终态落盘操作，先开确认抽屉；其余动作直接执行。
                                  if (action === "disable") {
                                    setConfirmTarget({ pool, row });
                                    return;
                                  }
                                  void handleAction(pool, row, action);
                                }}
                              >
                                {actingUid === row.uid
                                  ? "…"
                                  : action === "revive"
                                    ? row.reviveLabel
                                    : ACTION_LABEL[action]}
                              </button>
                            ))}
                          </div>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>
          );
        })
      ) : (
        <div className="empty v4gw-pool-state" data-role="v4gw-pool-empty" data-state="empty">
          <h3>没有启用的账号池</h3>
          <p>统一网关当前没有可用命名空间或账号池数据。</p>
        </div>
      ))}

      <div className="notice">
        指定账号 = 网关优先使用该账号（WB 策略钉住 / Trae·Qoder 偏好号），取消指定回到默认顺序择优；
        排除 = 网关不再用该账号（含兜底与指定），账号本身仍可在客户端使用；手动禁用 / 启用仅 WorkBuddy
        池支持（终态落盘）。Trae 失效账号点「恢复」清冷却记录即解除其会话失效投影；Qoder 失效账号点「刷新」
        用刷新令牌重建凭据。外部 Agent（如豆包）账号为只读汇总。
      </div>
    </section>

    {/* v20 禁用账号确认抽屉：标题 / 账号名 / 所属池 / 影响说明 / 取消 / 确认禁用（.btn.danger）。
        焦点陷阱、Esc、遮罩关闭与关闭还焦由 V4Drawer 统一提供；确认中禁用按钮并展示文案。 */}
    {confirmTarget ? (
      <V4Drawer
        title="确认禁用账号"
        data-role="v4gw-disable-confirm"
        closeDisabled={confirming}
        busy={confirming}
        onClose={() => {
          if (!confirming) setConfirmTarget(null);
        }}
        footer={
          <>
            <button
              type="button"
              className="btn ghost"
              data-role="v4gw-disable-cancel-btn"
              disabled={confirming}
              onClick={() => setConfirmTarget(null)}
            >
              取消
            </button>
            <button
              type="button"
              className="btn danger"
              data-role="v4gw-disable-confirm-btn"
              disabled={confirming}
              aria-busy={confirming}
              onClick={() => void confirmDisable()}
            >
              {confirming ? "禁用中…" : "确认禁用"}
            </button>
          </>
        }
      >
        <div className="stack" style={{ gap: 12 }}>
          <p style={{ margin: 0 }}>
            即将禁用账号 <b>{confirmTarget.row.name}</b>
            <span className="mono tiny" style={{ marginLeft: 6, opacity: 0.7 }}>
              {confirmTarget.row.uid}
            </span>
          </p>
          <div className="card" style={{ padding: 12 }}>
            <KV k="所属池">
              {confirmTarget.pool.platformLabel}（{confirmTarget.pool.target}）
            </KV>
            <KV k="账号 UID">
              <span className="mono tiny">{confirmTarget.row.uid}</span>
            </KV>
            <KV k="当前状态">{confirmTarget.row.statusLabel}</KV>
          </div>
          <p className="tiny" style={{ margin: 0, color: "var(--muted-fg)", lineHeight: 1.6 }}>
            影响说明：禁用后该账号将不再参与选号与兜底（含被指定为优先账号的场景）；已在进行中的请求不受影响。
            禁用为持久化落盘操作，之后可在该账号操作列点击「启用」恢复。
          </p>
        </div>
      </V4Drawer>
    ) : null}
    </>
  );
}
