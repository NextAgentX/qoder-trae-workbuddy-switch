// §D Agent 解绑确认抽屉：还原配置说明 + 专用 Key 吊销复选框。JSX 自 AgentBindingTab.tsx 原样搬移。
import { Icon, V4Drawer } from "../../ui";
import type { AgentBinding, AgentBindingTarget } from "@/lib/api/agent-bindings";
import type { UnifiedApiKeyView } from "@/lib/api/gateway";
import {
  bindingSummary,
  formatAppliedAt,
  formatConfigPath,
} from "./agent-binding-logic";

interface UnbindDrawerProps {
  target: AgentBindingTarget;
  binding?: AgentBinding;
  unbindKey?: UnifiedApiKeyView;
  unbindRevoke: boolean;
  unbinding: boolean;
  onClose: () => void;
  onConfirm: () => void;
  onToggleRevoke: (next: boolean) => void;
}

export function UnbindDrawer({
  target,
  binding,
  unbindKey,
  unbindRevoke,
  unbinding,
  onClose,
  onConfirm,
  onToggleRevoke,
}: UnbindDrawerProps) {
  return (
    <V4Drawer
      title={`解绑 Agent · ${target.label}`}
      data-role="agent-unbind-drawer"
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn" onClick={onClose} disabled={unbinding}>
            取消
          </button>
          <button
            type="button"
            className={`btn danger${unbinding ? " is-busy" : ""}`}
            onClick={() => void onConfirm()}
            disabled={unbinding}
            aria-busy={unbinding || undefined}
          >
            <Icon name="trash" size={14} />
            {unbinding ? "解绑中…" : "确认解绑"}
          </button>
        </>
      }
    >
      <div className="stack">
        <p className="v7-confirm-lead">
          解绑后将还原 {target.label} 配置中由 Buddy Switch 写入的字段（其它用户配置原样保留），并删除当前绑定记录；下次新会话生效。
        </p>
        <div className="v7-confirm-impact" data-role="ag-unbind-impact">
          <h4>影响清单</h4>
          <ul>
            <li>
              还原配置：<span className="mono">{formatConfigPath(target.configPath, 80)}</span>
            </li>
            <li>
              当前绑定：{bindingSummary(binding)}
              {binding?.appliedAt ? ` · ${formatAppliedAt(binding.appliedAt)} 写入` : ""}
            </li>
            {unbindKey ? (
              <>
                <li>
                  专用 Key：<span className="mono">{unbindKey.name}</span>{" "}
                  <span className="tiny mono">{unbindKey.id}</span>
                </li>
                <label className="ag-revoke-check">
                  <input
                    type="checkbox"
                    checked={unbindRevoke}
                    onChange={(event) => onToggleRevoke(event.target.checked)}
                  />
                  <span>
                    同时吊销专用 Key（{unbindKey.name}）
                    <small>不勾选则保留 Key（其他脚本可能仍在用）；勾选后立即失效。</small>
                  </span>
                </label>
              </>
            ) : (
              <li className="warn">
                专用 Key 吊销：当前绑定记录未返回 Key 标识，也未发现该 Agent 的在用统一 Key（client 标记）；前端不伪造吊销动作，如需吊销请到「密钥」页处理。
              </li>
            )}
          </ul>
        </div>
        <div className="notice warn" data-role="ag-unbind-warn" style={{ marginTop: 10 }}>
          将还原 <span className="mono">{formatConfigPath(target.configPath, 80)}</span> 中由 Buddy Switch
          写入的字段（其余用户配置原样保留）；下次新会话生效。
        </div>
        <div className="kv">
          <span className="k">配置文件</span>
          <span className="v mono" title={target.configPath}>
            {formatConfigPath(target.configPath, 64)}
          </span>
        </div>
      </div>
    </V4Drawer>
  );
}
