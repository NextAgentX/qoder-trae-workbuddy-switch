// 供应商页 · 统一来源卡网格的非供应商来源卡（P2 §5.8 / §7.4）：
// - 授权订阅卡 `SourceCard(sourceKind="subscription")`：每服务 1 张，卡内账号行 = AccountRow，
//   数据来自 accounts_overview（与账号页三视图 / 网关 / 额度页同一份投影），只读 + 设为默认；
// - 外部额度平台卡 `sourceKind="external"`：只读，跳额度页。
import { useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import type { AccountView, AgentAccountsView } from "@/lib/api/upstream-accounts";
import { accountsSetDefault } from "@/lib/api/upstream-accounts";
import { AccountRow } from "../shared/AccountRow";
import { CapacityMeter } from "../shared/CapacityMeter";
import { SourceCard } from "../shared/SourceCard";
import {
  accountBadgesOf,
  accountDisplayName,
  accountRowDot,
  accountRowSub,
  quotaViewOf,
  type AuthServiceMeta,
} from "../accounts/accounts-auth-model";

export const EXTERNAL_SOURCE_PLATFORMS = [
  { id: "doubao", name: "豆包", note: "独立计费 · 外置额度平台" },
  { id: "loomy", name: "Loomy", note: "独立计费 · 外置额度平台" },
  { id: "raccoon", name: "小浣熊", note: "独立计费 · 外置额度平台" },
] as const;

export interface SubscriptionSourceCardProps {
  meta: AuthServiceMeta;
  view?: AgentAccountsView;
  loading?: boolean;
  readonly?: boolean;
  onManage: (agentId: string) => void;
  onReload: () => void;
}

export function SubscriptionSourceCard({
  meta,
  view,
  loading = false,
  readonly = false,
  onManage,
  onReload,
}: SubscriptionSourceCardProps) {
  const [busyId, setBusyId] = useState<string | null>(null);
  const accounts = view?.accounts ?? [];

  async function setDefault(account: AccountView) {
    if (readonly || busyId) return;
    const name = accountDisplayName(account);
    setBusyId(account.id);
    try {
      await accountsSetDefault(meta.id, account.id);
      toast.success(`已设为默认：${name}`);
      onReload();
    } catch (e) {
      toast.error(`设为默认失败：${api.asError(e)}`);
    } finally {
      setBusyId(null);
    }
  }

  return (
    <SourceCard
      kind="source-card"
      sourceKind="subscription"
      agentId={meta.id}
      title={meta.name}
      subtitle={`授权订阅 · ${meta.modeLabel}`}
      tile={{ text: meta.name.slice(0, 2).toUpperCase() }}
      corner={<span className="chip outline" data-role="source-kind-badge">配置只读</span>}
      chips={
        <>
          {meta.gateway ? (
            <span className="chip ok" title={`登录后注入网关命名空间 ${meta.gateway}`}>进网关 · {meta.gateway}</span>
          ) : (
            <span className="chip outline">本地切换</span>
          )}
          <span className="chip outline">{accounts.length} 个账号</span>
          {meta.requiresClosed ? <span className="chip" title="切换 App 前须完全退出客户端（含托盘进程）">需退出客户端</span> : null}
        </>
      }
      emptyText={
        loading && !view
          ? "正在读取授权账号…"
          : "尚未登录 · 去「账号 → 授权中心」登录"
      }
      footer={
        <>
          <button
            type="button"
            className="btn sm"
            data-act={`sub-source-manage|${meta.id}`}
            onClick={() => onManage(meta.id)}
          >
            授权中心管理
          </button>
          <span className="tiny" style={{ color: "var(--muted-fg)" }}>只读 · 由授权中心维护</span>
        </>
      }
    >
      {accounts.length > 0 ? (
        <div className="stack" style={{ display: "grid", gap: 6 }}>
          {accounts.map((account) => {
            const qv = quotaViewOf(account.quota);
            const name = accountDisplayName(account);
            return (
              <AccountRow
                key={account.id}
                id={account.id}
                agentId={meta.id}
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
                          key: `sub-source-default|${account.id}`,
                          label: "设为默认",
                          busy: busyId === account.id,
                          disabled: readonly || Boolean(busyId),
                          onClick: () => void setDefault(account),
                        },
                      ]
                }
              />
            );
          })}
        </div>
      ) : undefined}
    </SourceCard>
  );
}

export interface ExternalSourceCardProps {
  platform: (typeof EXTERNAL_SOURCE_PLATFORMS)[number];
  onOpenQuota: () => void;
}

export function ExternalSourceCard({ platform, onOpenQuota }: ExternalSourceCardProps) {
  return (
    <SourceCard
      kind="source-card"
      sourceKind="external"
      agentId={platform.id}
      title={platform.name}
      subtitle={platform.note}
      tile={{ text: platform.name.slice(0, 2).toUpperCase() }}
      corner={<span className="chip outline" data-role="source-kind-badge">外部</span>}
      chips={<span className="chip outline">只读</span>}
      emptyText="在「额度」页查看独立余额"
      footer={
        <button type="button" className="btn sm ghost" data-act={`external-source-quota|${platform.id}`} onClick={onOpenQuota}>
          去额度页
        </button>
      }
    />
  );
}
