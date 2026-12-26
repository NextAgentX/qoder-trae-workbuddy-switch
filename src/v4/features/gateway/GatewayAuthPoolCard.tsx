// 网关 · 账号池 · 授权账号池行（P2 §7.4）：与账号页三视图 / 额度页授权层 / 供应商订阅卡
// 共用同一份 `accounts_overview` 投影；每行显示登录名 / 套餐 / CapacityMeter / 待重登。
import { toast } from "sonner";

import * as api from "@/lib/api";
import { accountsSetDefault } from "@/lib/api/upstream-accounts";
import { useState } from "react";
import { AccountRow } from "../shared/AccountRow";
import { CapacityMeter } from "../shared/CapacityMeter";
import { AUTH_SERVICES_BY_ID, accountBadgesOf, accountDisplayName, accountRowDot, accountRowSub, quotaViewOf } from "../accounts/accounts-auth-model";
import { useAgentAccounts } from "../accounts/useAgentAccounts";
import { friendlyAccountError } from "../accounts/unified-v4-accounts";

export interface GatewayAuthPoolCardProps {
  /** 跳转到「账号 → 授权中心」管理某个 Agent（由 GatewayPage 注入 navigate）。 */
  onManage: (agentId: string) => void;
}

export function GatewayAuthPoolCard({ onManage }: GatewayAuthPoolCardProps) {
  const { overview, loading, error, reload } = useAgentAccounts();
  const [busyId, setBusyId] = useState<string | null>(null);
  const agents = (overview?.agents ?? []).filter((view) => view.accounts.length > 0);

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
    <section className="card" data-role="gw-auth-pool" style={{ marginBottom: 12 }}>
      <div className="card-head">
        <h3>授权账号池</h3>
        <span className="card-sub">同一份 accounts_overview 投影 · 登录名 / 套餐 / 额度窗口 / 待重登</span>
        <span className="grow" />
        <button type="button" className="btn sm ghost" data-act="gw-auth-pool-refresh" onClick={() => void reload({ silent: true })}>
          刷新
        </button>
      </div>
      {error ? (
        <div className="notice bad" role="alert">
          读取授权账号池失败：{friendlyAccountError(error)}
          <button type="button" className="btn sm" style={{ marginLeft: 8 }} onClick={() => void reload()}>重试</button>
        </div>
      ) : loading && !overview ? (
        <div className="empty" style={{ padding: 14 }}><p>正在读取授权账号…</p></div>
      ) : agents.length === 0 ? (
        <div className="empty" style={{ padding: 14 }} data-role="gw-auth-pool-empty">
          <p>还没有授权账号；在「账号 → 授权中心」登录后，账号池行会与账号页同步出现。</p>
        </div>
      ) : (
        <div className="stack" style={{ display: "grid", gap: 10 }}>
          {agents.map((view) => (
            <div key={view.agentId} data-role="gw-auth-agent" data-agent={view.agentId}>
              <div className="card-head" style={{ marginBottom: 4 }}>
                <b style={{ fontSize: 13 }}>{AUTH_SERVICES_BY_ID[view.agentId]?.name ?? view.agentId}</b>
                <span className="tiny">{view.accounts.length} 个账号</span>
                <span className="grow" />
                <button
                  type="button"
                  className="btn sm ghost"
                  data-act={`gw-auth-manage|${view.agentId}`}
                  onClick={() => onManage(view.agentId)}
                >
                  去授权中心管理
                </button>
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
                        account.default || account.needsRelogin
                          ? []
                          : [
                              {
                                key: `gw-auth-default|${account.id}`,
                                label: "设为默认",
                                busy: busyId === account.id,
                                disabled: Boolean(busyId),
                                onClick: () => void setDefault(view.agentId, account.id, name),
                              },
                            ]
                      }
                    />
                  );
                })}
              </div>
            </div>
          ))}
        </div>
      )}
    </section>
  );
}