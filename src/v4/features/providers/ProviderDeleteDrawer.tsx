// §C 供应商删除影响确认抽屉。JSX 自 ProvidersTab.tsx 原样搬移。
import { Icon, V4Drawer } from "../../ui";
import type { GatewayProvider } from "@/lib/api/providers";
import type { ProviderDeleteImpact } from "./providers-logic";
import { ProviderLogo } from "./providers-logos";

interface ProviderDeleteDrawerProps {
  target: GatewayProvider;
  impact: ProviderDeleteImpact | null;
  deleting: boolean;
  agentTargetLabel: (agentId?: string) => string;
  onClose: () => void;
  onConfirm: () => void;
}

export function ProviderDeleteDrawer({
  target,
  impact,
  deleting,
  agentTargetLabel,
  onClose,
  onConfirm,
}: ProviderDeleteDrawerProps) {
  return (
    <V4Drawer
      title="删除供应商 · 影响确认"
      data-role="providers-delete-drawer"
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn" onClick={onClose} disabled={deleting}>
            取消
          </button>
          <button
            type="button"
            className="btn danger"
            onClick={() => void onConfirm()}
            disabled={deleting}
          >
            <Icon name="trash" size={14} />
            {deleting ? "删除中…" : impact?.confirmLabel ?? "确认删除"}
          </button>
        </>
      }
    >
      <div className="stack">
        <div className="pv-delete-head">
          <ProviderLogo presetId={target.presetId} name={target.name} baseUrl={target.baseUrl} size={34} />
          <div className="pv-delete-title">
            <b>{target.name}</b>
            <span className="tiny mono">{target.id}/</span>
          </div>
        </div>
        <p className="v7-confirm-lead">{impact?.lead}</p>
        <div className="v7-confirm-impact" data-role="pv-delete-impact">
          <h4>{impact?.title ?? "影响清单"}</h4>
          {impact && impact.hasReferences ? (
            <ul>
              <li>
                <b>① 解绑 Agent（{impact.agentCount}）</b>：
                {impact.agentItems.length ? (
                  impact.agentItems.map((item, index) => (
                    <span key={item.agentId ?? `agent-${index}`} className="mono">
                      {agentTargetLabel(item.agentId)}
                      {item.model ? ` · ${item.model}` : ""}
                      {item.configPath ? `（还原 ${item.configPath}）` : ""}；
                    </span>
                  ))
                ) : (
                  "无"
                )}
              </li>
              <li>
                <b>② 移除命名空间</b>：
                <span className="mono">{target.id}/</span>{" "}
                <span className="tiny">{impact.modelCount} 个模型 id 立即无法解析</span>
              </li>
            </ul>
          ) : (
            <ul>
              <li>当前没有被任何 Agent 绑定引用，删除不会影响现有配置。</li>
            </ul>
          )}
        </div>
        {impact?.hasReferences ? (
          <div className="notice" style={{ marginTop: 10 }}>
            若只想暂停使用，可关闭卡片上的启用开关（保留配置与 Key，随时可再开启）。
          </div>
        ) : null}
      </div>
    </V4Drawer>
  );
}
