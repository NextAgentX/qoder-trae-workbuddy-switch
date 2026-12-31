// 额度页 · 授权账号层（P2 §7.4）：与账号页三视图 / 网关账号池 / 供应商订阅卡共用同一份
// `accounts_overview` 统一投影；容量一律用共享件 AccountRow + CapacityMeter，空值不伪造 0。
import { useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { accountsSetDefault } from "@/lib/api/upstream-accounts";
import { AccountRow } from "../shared/AccountRow";
import { CapacityMeter } from "../shared/CapacityMeter";
import { Icon } from "../../ui";
import {
  AUTH_SERVICES_BY_ID,
  accountBadgesOf,
  accountDisplayName,
  accountRowDot,
  accountRowSub,
  quotaViewOf,
} from "./accounts-auth-model";
import { useAgentAccounts } from "./useAgentAccounts";
import { friendlyAccountError } from "./unified-v4-accounts";

export interface AuthAccountQuotaLayerProps {
  /** 当前 Agent 筛选（"all" 或具体 agentId）；仅影响展示，不改变数据源。 */
  agentFilter?: string;
}

export function AuthAccountQuotaLayer({ agentFilter = "all" }: AuthAccountQuotaLayerProps) {
  const { overview, loading, error, reload } = useAgentAccounts();
  const [busyId, setBusyId] = useState<string | null>(null);

  const agents = (overview?.agents ?? []).filter((view) => {
    if (agentFilter && agentFilter !== "all" && view.agentId !== agentFilter) return false;
    return view.accounts.length > 0;
  });

  async function setDefault(agentId: string, accountId: string, name: string) {
    if (busyId) return;
    setBusyId(accountId);
    try {
      await accountsSetDefault(agentId, accountId);
      toast.success(`已设为默认：${name}`);
      await reload({ silent: true });
    } catch (e) {
      toast.error(`设为默认失败：${api.asError(e)}`);
    } finally {
      setBusyId(null);
    }
  }

  return (
    <section className="card" data-role="quota-auth-layer" style={{ marginBottom: 12 }}>
      <div className="card-head">
        <h3>授权账号额度</h3>
        <span className="card-sub">来自统一账号投影 accounts_overview · 与账号页 / 网关 / 供应商订阅卡同一数据源</span>
        <span className="grow" />
        {overview && !error && <span className="chip outline">{agents.reduce((n, a) => n + a.accounts.length, 0)} 个账号</span>}
        <button
          type="button"
          className="btn sm ghost"
          data-act="quota-auth-layer-refresh"
          onClick={() => void reload({ silent: true })}
        >
          <Icon name="refresh" size={13} /> 刷新
        </button>
      </div>

      {error ? (
        <div className="notice bad" role="alert">
          读取授权账号失败：{friendlyAccountError(error)}
          <button type="button" className="btn sm" style={{ marginLeft: 8 }} onClick={() => void reload()}>重试</button>
        </div>
      ) : loading && !overview ? (
        <div className="empty" style={{ padding: 14 }}><p>正在读取授权账号…</p></div>
      ) : agents.length === 0 ? (
        <div className="empty" style={{ padding: 14 }} data-role="quota-auth-layer-empty">
          <p>当前筛选下还没有授权账号；在「账号 → 授权中心」登录后，这里与供应商订阅卡会同步出现。</p>
        </div>
      ) : (
        <div className="stack" style={{ display: "grid", gap: 10 }}>
          {agents.map((view) => {
            const meta = AUTH_SERVICES_BY_ID[view.agentId];
            return (
              <div key={view.agentId} data-role="quota-auth-agent" data-agent={view.agentId}>
                <div className="tiny" style={{ marginBottom: 4, fontWeight: 600 }}>
                  {meta?.name ?? view.agentId}
                  <span style={{ color: "var(--muted-fg)", fontWeight: 400 }}> · {view.accounts.length} 个账号</span>
                </div>
                <div className="stack" style={{ display: "grid", gap: 6 }}>
                  {view.accounts.map((account) => {
                    const qv = quotaViewOf(account.quota);
                    const name = accountDisplayName(account);
                    return (
                      <AccountRow
                        key={account.id}
                        id={account.id}
                        agentId={view.agentId}
                        name={name}
                        sub={accountRowSub(account) || null}
                        badges={accountBadgesOf(account)}
                        dot={accountRowDot(account)}
                        quota={
                          qv.lines.length > 0 ? (
                            <div style={{ display: "grid", gap: 3 }}>
                              {qv.lines.map((line) => (
                                <CapacityMeter
                                  key={line.label}
                                  label={line.label}
                                  used={line.used}
                                  limit={line.limit}
                                  resetAt={line.resetAt}
                                  unit={line.unit}
                                  compact
                                />
                              ))}
                              {qv.extraText ? <span className="tiny">{qv.extraText}</span> : null}
                            </div>
                          ) : (
                            <CapacityMeter note={qv.extraText ?? qv.note ?? "未采集额度"} compact />
                          )
                        }
                        actions={
                          account.default
                            ? []
                            : [
                                {
                                  key: `quota-auth-default|${account.id}`,
                                  label: "设为默认",
                                  busy: busyId === account.id,
                                  disabled: Boolean(busyId) || account.needsRelogin,
                                  title: account.needsRelogin ? "该账号待重登，请先到授权中心重新登录" : "设为该服务的默认账号",
                                  onClick: () => void setDefault(view.agentId, account.id, name),
                                },
                              ]
                        }
                      />
                    );
                  })}
                </div>
              </div>
            );
          })}
        </div>
      )}
      <div className="tiny" style={{ marginTop: 8 }}>
        登录、切换 App、重登与删除影响清单在「账号 → 授权中心」管理；本层只读展示并支持设为默认。
      </div>
    </section>
  );
}
