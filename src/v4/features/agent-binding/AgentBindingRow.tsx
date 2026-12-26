// D5 Agent 绑定卡片：已保存绑定的身份 / 状态 / 漂移明细 + 编辑 / 校验 / 解绑入口。
// 纯展示 + 回调 props；添加 / 编辑表单在 BindingFormDrawer，状态与编排见 useAgentBindingTab.ts。
import { Chip, Icon } from "../../ui";
import { AgentLogo } from "../plugins/AgentLogo";
import { wiringLogoId, wiringTargetMeta } from "@/lib/agent-wiring";
import type { AgentBinding, AgentBindingTarget, AgentBindingVerifyItem } from "@/lib/api/agent-bindings";
import type { UnifiedApiKeyView } from "@/lib/api/gateway";
import type { WiringTargetStatus } from "@/lib/api/agent";
import {
  authAgentForBindingTarget,
  bindingSummary,
  deriveBindingStatus,
  findDedicatedKeyForAgent,
  formatAppliedAt,
  formatConfigPath,
  formatWiringEntryValue,
  statusMeta,
} from "./agent-binding-logic";

interface AgentBindingRowProps {
  binding: AgentBinding;
  target?: AgentBindingTarget;
  liveStatus?: string;
  verifyItem?: AgentBindingVerifyItem;
  wiringTarget?: WiringTargetStatus;
  unifiedKeys: UnifiedApiKeyView[];
  isVerifying: boolean;
  unbinding: boolean;
  onEdit: (binding: AgentBinding) => void;
  onVerify: (agentId: string) => void;
  onUnbind: (binding: AgentBinding) => void;
  /** 「使用官方登录」：跳 `?view=auth&agent=x`（仅授权中心接入的 Agent 显示）。 */
  onOfficialLogin?: (authAgentId: string) => void;
}

export function AgentBindingRow({
  binding,
  target,
  liveStatus,
  verifyItem,
  wiringTarget,
  unifiedKeys,
  isVerifying,
  unbinding,
  onEdit,
  onVerify,
  onUnbind,
  onOfficialLogin,
}: AgentBindingRowProps) {
  const status = deriveBindingStatus(binding, liveStatus);
  const meta = statusMeta(status);
  const authAgent = authAgentForBindingTarget(binding.agentId);
  const dedicatedKey = findDedicatedKeyForAgent(unifiedKeys, binding.agentId);
  const wiringMeta = wiringTargetMeta(binding.agentId);
  const displayLabel = target?.label ?? wiringMeta?.name ?? binding.agentId;

  return (
    <div
      data-role="agent-binding-row"
      data-agent-id={binding.agentId}
      data-status={status}
      className={`ag-row ag-row-${status}`}
      style={{ padding: "12px 0", borderTop: "1px solid var(--border)" }}
    >
      <div
        style={{
          display: "flex",
          gap: 14,
          alignItems: "flex-start",
          flexWrap: "wrap",
        }}
      >
        {/* 左：Agent 身份 + 配置路径 */}
        <div style={{ flex: "1 1 240px", minWidth: 220 }}>
          <div
            style={{
              display: "flex",
              alignItems: "center",
              gap: 8,
              flexWrap: "wrap",
            }}
          >
            <AgentLogo id={wiringLogoId(binding.agentId)} size="bar" title={displayLabel} />
            <b style={{ fontSize: 13 }}>{displayLabel}</b>
            <span className="tiny mono">{binding.agentId}</span>
            {target ? (
              <Chip tone={target.installed ? "ok" : "warn"} outline={!target.installed}>
                {target.installed ? "已安装" : "未检测到配置"}
              </Chip>
            ) : null}
          </div>
          <div
            className="tiny mono"
            title={target?.configPath}
            style={{ marginTop: 5, wordBreak: "break-all" }}
          >
            {formatConfigPath(target?.configPath, 64)}
          </div>
        </div>

        {/* 中：当前绑定 + 状态 + 校验明细 */}
        <div style={{ flex: "1 1 240px", minWidth: 220 }}>
          <div className="tiny" style={{ marginBottom: 4 }}>
            当前绑定
          </div>
          <div
            style={{
              display: "flex",
              alignItems: "center",
              gap: 8,
              flexWrap: "wrap",
            }}
          >
            <span style={{ fontSize: 12.3, fontWeight: 600 }}>{bindingSummary(binding)}</span>
            <Chip tone={meta.tone === "outline" ? "" : meta.tone} outline={meta.tone === "outline"}>
              {meta.label}
            </Chip>
            {binding.origin === "auto" ? (
              <Chip tone="warn" outline>
                旧自动默认
              </Chip>
            ) : null}
          </div>
          {verifyItem?.detail ? (
            <div
              className="tiny"
              style={{
                marginTop: 5,
                color: verifyItem.status === "applied" ? "var(--success)" : "var(--warning)",
              }}
            >
              {verifyItem.detail}
            </div>
          ) : null}
          {status === "drift" ? (
            <div className="notice warn" data-role="ag-drift-block" style={{ marginTop: 7, padding: "8px 10px" }}>
              配置已漂移：编辑后重新保存会覆盖为期望值，保留其它用户配置。
              {wiringTarget && wiringTarget.driftEntries.length > 0 ? (
                <details
                  className="ag-drift-details"
                  data-role="ag-drift-details"
                  style={{ marginTop: 6 }}
                >
                  <summary style={{ cursor: "pointer" }}>
                    漂移详情（{wiringTarget.driftEntries.length} 个字段 · 控制面 agent_wiring）
                  </summary>
                  <ul className="ag-drift-entries" style={{ margin: "6px 0 0", paddingLeft: 18 }}>
                    {wiringTarget.driftEntries.map((entry, index) => (
                      <li
                        key={`${entry.key}-${index}`}
                        data-role="ag-drift-entry"
                        data-field={entry.key}
                        style={{ marginBottom: 4 }}
                      >
                        <code className="mono">{entry.key}</code>
                        <span className="tiny" style={{ marginLeft: 6 }}>
                          [{entry.state}]
                        </span>
                        <div className="tiny" style={{ marginTop: 2 }}>
                          当前：{formatWiringEntryValue(entry.current)} → 期望：
                          {formatWiringEntryValue(entry.desired)}
                        </div>
                      </li>
                    ))}
                  </ul>
                </details>
              ) : null}
            </div>
          ) : null}
          {binding.appliedAt ? (
            <div className="tiny" style={{ marginTop: 4 }}>
              绑定时间：{formatAppliedAt(binding.appliedAt)}
            </div>
          ) : null}
          {dedicatedKey ? (
            <div className="tiny mono" data-role="ag-dedicated-key" style={{ marginTop: 4 }}>
              专用 Key：{dedicatedKey.name} · {dedicatedKey.id}
            </div>
          ) : null}
        </div>

        {/* 右：编辑 / 校验 / 解绑 */}
        <div
          style={{
            display: "flex",
            gap: 6,
            flexWrap: "wrap",
            alignItems: "center",
          }}
        >
          {authAgent && onOfficialLogin ? (
            <button
              type="button"
              className="btn sm ghost"
              data-role="ag-official-login"
              data-agent-id={binding.agentId}
              onClick={() => onOfficialLogin(authAgent)}
              title="到账号页的授权中心视图使用官方登录（不写入本机绑定配置）"
            >
              <Icon name="user" size={13} />
              使用官方登录
            </button>
          ) : null}
          <button
            type="button"
            className="btn sm"
            data-role="ag-edit-btn"
            data-agent-id={binding.agentId}
            disabled={unbinding}
            onClick={() => onEdit(binding)}
            title="编辑该 Agent 的绑定（供应商 / 模型 / 档位）"
          >
            <Icon name="settings2" size={13} />
            编辑
          </button>
          <button
            type="button"
            className={`btn sm${isVerifying ? " is-busy" : ""}`}
            disabled={isVerifying}
            aria-busy={isVerifying || undefined}
            onClick={() => onVerify(binding.agentId)}
          >
            <Icon name="refresh" size={13} />
            {isVerifying ? "校验中…" : "校验"}
          </button>
          <button
            type="button"
            className={`btn sm ghost${unbinding ? " is-busy" : ""}`}
            data-role="ag-unbind-btn"
            data-agent-id={binding.agentId}
            disabled={unbinding}
            aria-busy={unbinding || undefined}
            onClick={() => onUnbind(binding)}
            title="解除绑定并还原配置"
          >
            <Icon name="trash" size={13} />
            解绑…
          </button>
        </div>
      </div>
    </div>
  );
}
