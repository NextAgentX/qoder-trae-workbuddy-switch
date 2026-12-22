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

import * as api from "@/lib/api";
import type { UnifiedGatewayPoolOverview } from "@/lib/api/gateway";
import type { AccountStrategyMap, Region } from "@/lib/types";
import type { Scope } from "@/lib/scope";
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

interface GatewayPoolSectionProps {
  unifiedPool: UnifiedGatewayPoolOverview | null;
  /** 一次写操作成功后重新拉取账号池。 */
  onChanged: () => void;
  /** 只读模式：隐藏全部操作按钮。 */
  readonly?: boolean;
}

const ACTION_LABEL: Record<PoolRowAction, string> = {
  exclude: "排除",
  unexclude: "取消排除",
  disable: "禁用",
  enable: "启用",
  revive: "恢复",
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
    case "external":
      break;
  }
  throw new Error(`平台 ${pool.platform} 不支持操作 ${action}`);
}

export function GatewayPoolSection({ unifiedPool, onChanged, readonly }: GatewayPoolSectionProps) {
  const [wbStrategy, setWbStrategy] = useState<AccountStrategyMap | null>(null);
  const [traeConfig, setTraeConfig] = useState<TraeConfig | null>(null);
  const [qoderConfig, setQoderConfig] = useState<QoderConfig | null>(null);
  const [actingUid, setActingUid] = useState<string | null>(null);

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

  async function handleAction(pool: PoolView, row: PoolRowView, action: PoolRowAction) {
    if (readonly || actingUid) return;
    // 禁用是终态、落盘持久化，给一次显式确认；排除 / 恢复 / 指定可逆，直接执行。
    if (action === "disable" && !window.confirm(`禁用账号「${row.name}」后，它将不再参与选号与兜底。确定禁用？`)) {
      return;
    }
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

  return (
    <section className="card">
      <div className="card-head">
        <h3>账号池（跨平台统一入口）</h3>
        <span className="card-sub">
          在池账号 {pools.reduce((sum, p) => sum + p.total, 0)} · 已排除{" "}
          {pools.reduce((sum, p) => sum + p.excluded, 0)}
        </span>
        <span className="grow" />
        <span className="chip outline">{pools.length} 个池</span>
      </div>

      {pools.length ? (
        pools.map((pool) => (
          <div key={pool.target} style={{ marginBottom: 14 }}>
            <div className="card-head" style={{ marginBottom: 6 }}>
              <h3 style={{ fontSize: 13 }}>
                {pool.platformLabel}
                <span className="tiny mono" style={{ marginLeft: 6, opacity: 0.7 }}>{pool.target}</span>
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

            <div className="tbl-wrap">
              <table className="tbl">
                <thead>
                  <tr>
                    <th>账号</th>
                    <th>状态</th>
                    <th className="r">积分 / 额度</th>
                    <th className="r">操作</th>
                  </tr>
                </thead>
                <tbody>
                  {pool.rows.map((row) => (
                    <tr key={`${pool.target}-${row.uid}`} data-pool={row.uid} data-scope={pool.target}>
                      <td>
                        <div className="tiny">
                          {row.name}
                          {row.pinned ? (
                            <span className="chip ok" style={{ marginLeft: 6 }}>指定中</span>
                          ) : null}
                        </div>
                        <div className="tiny mono" style={{ opacity: 0.65 }}>{row.uid}</div>
                      </td>
                      <td>
                        <span className={`chip ${statusTone(row)}`}>
                          {row.statusLabel}
                        </span>
                        {row.excludedNote ? (
                          <div className="tiny" style={{ opacity: 0.65 }}>{row.excludedNote}</div>
                        ) : null}
                      </td>
                      <td className="r">{row.creditsText}</td>
                      <td className="r">
                        {readonly || row.actions.length === 0 ? (
                          <span className="tiny" style={{ opacity: 0.5 }}>{row.actionNote ?? "—"}</span>
                        ) : (
                          <div style={{ display: "inline-flex", gap: 6, justifyContent: "flex-end", alignItems: "center" }}>
                            {row.actions.map((action) => (
                              <button
                                key={action}
                                type="button"
                                className="btn sm ghost"
                                data-act={`pool-${action}`}
                                disabled={actingUid === row.uid}
                                onClick={() => void handleAction(pool, row, action)}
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
        ))
      ) : (
        <div className="empty">
          <h3>没有启用的账号池</h3>
          <p>统一网关当前没有可用命名空间或账号池数据。</p>
        </div>
      )}

      <div className="notice">
        指定账号 = 网关优先使用该账号（WB 策略钉住 / Trae·Qoder 偏好号），取消指定回到默认顺序择优；
        排除 = 网关不再用该账号（含兜底与指定），账号本身仍可在客户端使用；手动禁用 / 启用仅 WorkBuddy
        池支持（终态落盘）。Trae 失效账号点「恢复」清冷却记录即解除其会话失效投影；Qoder 失效账号点「刷新」
        用刷新令牌重建凭据。外部平台（豆包）账号为只读汇总。
      </div>
    </section>
  );
}
