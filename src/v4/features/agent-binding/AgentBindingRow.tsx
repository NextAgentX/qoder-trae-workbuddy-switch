// §D Agent 绑定单行：身份/状态/漂移明细 + 行内供应商/模型草稿与应用 + 校验/解绑入口。
// 纯展示 + 回调 props；状态与编排见 useAgentBindingTab.ts。JSX 自 AgentBindingTab.tsx 原样搬移。
import { useMemo, type CSSProperties } from "react";

import { Chip, Icon } from "../../ui";
import { AgentLogo } from "../plugins/AgentLogo";
import { wiringLogoId, wiringTargetMeta } from "@/lib/agent-wiring";
import type { AgentBinding, AgentBindingTarget, AgentBindingVerifyItem } from "@/lib/api/agent-bindings";
import type { GatewayProvider, PlatformProviderProjection } from "@/lib/api/providers";
import type { UnifiedApiKeyView } from "@/lib/api/gateway";
import type { WiringTargetStatus } from "@/lib/api/agent";
import {
  applyBindingButtonLabel,
  bindingSummary,
  buildBindingCandidates,
  deriveBindingStatus,
  findBindingCandidate,
  findCandidateModelInfo,
  findDedicatedKeyForAgent,
  formatAppliedAt,
  formatConfigPath,
  formatWiringEntryValue,
  isDraftDirty,
  modelCandidates,
  platformModelEffortOptions,
  platformOptionDisabled,
  platformOptionLabel,
  providerOptionLabel,
  providerSelectOptions,
  selectedEffortOptions,
  statusMeta,
  toggleEffortSelection,
  validateBindingForm,
  type AgentDraft,
} from "./agent-binding-logic";

const formControlStyle: CSSProperties = {
  width: "100%",
  height: 32,
  padding: "0 10px",
  borderRadius: 8,
  border: "1px solid var(--border)",
  background: "var(--card-2)",
  color: "var(--foreground)",
  fontSize: 12.2,
  boxSizing: "border-box",
};

interface AgentBindingRowProps {
  target: AgentBindingTarget;
  binding?: AgentBinding;
  liveStatus?: string;
  verifyItem?: AgentBindingVerifyItem;
  draft: AgentDraft;
  providers: GatewayProvider[];
  /** §13.2 平台订阅账号只读投影。 */
  platformProviders: PlatformProviderProjection[];
  unifiedKeys: UnifiedApiKeyView[];
  wiringTarget?: WiringTargetStatus;
  isVerifying: boolean;
  isApplying: boolean;
  isFetchingModels: boolean;
  unbinding: boolean;
  onVerify: (agentId: string) => void;
  onUnbind: (target: AgentBindingTarget) => void;
  onProviderChange: (target: AgentBindingTarget, providerId: string) => void;
  onUpdateDraft: (agentId: string, patch: Partial<AgentDraft>) => void;
  onFetchModels: (target: AgentBindingTarget, provider: GatewayProvider) => void;
  onApply: (target: AgentBindingTarget) => void;
}

export function AgentBindingRow({
  target,
  binding,
  liveStatus,
  verifyItem,
  draft,
  providers,
  platformProviders,
  unifiedKeys,
  wiringTarget,
  isVerifying,
  isApplying,
  isFetchingModels,
  unbinding,
  onVerify,
  onUnbind,
  onProviderChange,
  onUpdateDraft,
  onFetchModels,
  onApply,
}: AgentBindingRowProps) {
  const status = deriveBindingStatus(binding, liveStatus);
  const meta = statusMeta(status);
  // API Key 供应商 + §13.2 平台订阅账号统一候选；平台项只读、不可编辑/删除。
  const candidates = useMemo(
    () => buildBindingCandidates(providers, platformProviders),
    [providers, platformProviders],
  );
  const selectedCandidate = findBindingCandidate(candidates, draft.providerId);
  const selectedProvider = providers.find((provider) => provider.id === draft.providerId);
  const isPlatformSelected = selectedCandidate?.kind === "platform";
  const modelOptions = modelCandidates(selectedCandidate, draft.model);
  // 当前选中模型的真实思考档位（仅平台投影通道可能有数据）；无数据时 UI 诚实禁用并说明。
  const selectedModelInfo = isPlatformSelected
    ? findCandidateModelInfo(selectedCandidate, draft.model)
    : undefined;
  const effortOptions = platformModelEffortOptions(selectedModelInfo);
  const selectedEfforts = selectedEffortOptions(effortOptions, draft.effortSelection?.[draft.model]);
  const effortDefault = selectedModelInfo?.defaultEffort;
  const dirty = isDraftDirty(draft, binding);
  const applyBlock = validateBindingForm({
    providerId: draft.providerId,
    model: draft.model,
    providers,
    platformProviders,
  });
  // fail-closed 目标：真实结构当前框架无法安全落盘，禁用写入并展示原因。
  const wiringMeta = wiringTargetMeta(target.agentId);
  const disabled = wiringMeta?.disabled === true;
  const applyDisabled = (isApplying || applyBlock !== null) || disabled;
  // 台账 BindingRecord 无 keyId；用统一 Key 的 client 标记推导该 Agent 的专用 Key（只读展示）。
  const dedicatedKey = binding ? findDedicatedKeyForAgent(unifiedKeys, target.agentId) : undefined;

  return (
    <div
      data-role="agent-binding-row"
      data-agent-id={target.agentId}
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
            <AgentLogo id={wiringLogoId(target.agentId)} size="bar" title={target.label} />
            <b style={{ fontSize: 13 }}>{target.label}</b>
            <span className="tiny mono">{target.agentId}</span>
            <Chip tone={target.installed ? "ok" : "warn"} outline={!target.installed}>
              {target.installed ? "已安装" : "未检测到配置"}
            </Chip>
          </div>
          <div
            className="tiny mono"
            title={target.configPath}
            style={{ marginTop: 5, wordBreak: "break-all" }}
          >
            {formatConfigPath(target.configPath, 64)}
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
            <span style={{ fontSize: 12.3, fontWeight: 600 }}>
              {bindingSummary(binding)}
            </span>
            <Chip
              tone={meta.tone === "outline" ? "" : meta.tone}
              outline={meta.tone === "outline"}
            >
              {meta.label}
            </Chip>
          </div>
          {verifyItem?.detail ? (
            <div
              className="tiny"
              style={{
                marginTop: 5,
                color:
                  verifyItem.status === "applied"
                    ? "var(--success)"
                    : "var(--warning)",
              }}
            >
              {verifyItem.detail}
            </div>
          ) : null}
          {status === "drift" ? (
            <div className="notice warn" data-role="ag-drift-block" style={{ marginTop: 7, padding: "8px 10px" }}>
              配置已漂移：重新应用会覆盖为期望值，保留其它用户配置。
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
          {binding?.appliedAt ? (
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

        {/* 右：校验 / 解绑 */}
        <div
          style={{
            display: "flex",
            gap: 6,
            flexWrap: "wrap",
            alignItems: "center",
          }}
        >
          <button
            type="button"
            className="btn sm"
            disabled={isVerifying}
            onClick={() => onVerify(target.agentId)}
          >
            <Icon name="refresh" size={13} />
            {isVerifying ? "校验中…" : "校验"}
          </button>
          <button
            type="button"
            className="btn sm ghost"
            data-role="ag-unbind-btn"
            data-agent-id={target.agentId}
            disabled={!binding || unbinding}
            onClick={() => onUnbind(target)}
            title={binding ? "解除绑定并还原配置" : "尚未绑定"}
          >
            <Icon name="trash" size={13} />
            解绑…
          </button>
        </div>
      </div>

      {/* 行内：供应商 / 模型下拉 + 应用 / 重新应用 */}
      <div className="ag-body-grid" data-role={`ag-body-${target.agentId}`}>
        <label className="ag-field">
          <span className="ag-field-label">供应商 / 命名空间</span>
          <select
            value={draft.providerId}
            onChange={(event) => onProviderChange(target, event.target.value)}
            style={formControlStyle}
            aria-label={`选择供应商 ${target.label}`}
            data-role={`ag-provider-${target.agentId}`}
            data-agent-provider={target.agentId}
            disabled={disabled}
          >
            <option value="">请选择供应商 / 命名空间</option>
            <optgroup label="我的供应商（API Key）">
              {providerSelectOptions(providers).map((provider) => (
                <option key={provider.id} value={provider.id}>
                  {providerOptionLabel(provider)}
                </option>
              ))}
            </optgroup>
            {platformProviders.length > 0 ? (
              <optgroup label="平台订阅账号（只读）">
                {platformProviders.map((platform) => (
                  <option
                    key={platform.id}
                    value={platform.id}
                    disabled={platformOptionDisabled(platform)}
                    data-role="ag-platform-option"
                    data-platform-id={platform.id}
                  >
                    {platformOptionLabel(platform)}
                  </option>
                ))}
              </optgroup>
            ) : null}
            {draft.providerId && !selectedCandidate ? (
              <option value={draft.providerId}>
                当前供应商（已删除或不可用）：{draft.providerId}
              </option>
            ) : null}
            <option value="__add__">＋ 添加供应商…</option>
          </select>
          {isPlatformSelected && selectedCandidate ? (
            <div
              className="tiny"
              data-role="ag-platform-hint"
              style={{ marginTop: 4, color: "var(--muted-foreground)" }}
            >
              平台订阅账号（只读，不可编辑/删除）·{" "}
              {selectedCandidate.usableAccountCount ?? selectedCandidate.accountCount ?? 0} 个可用账号
              {selectedCandidate.enabled === false ? " · 应用时自动启用该命名空间" : ""}
            </div>
          ) : null}
        </label>

        <label className="ag-field">
          <span className="ag-field-label">模型</span>
          <div className="ag-model-row">
            <input
              type="text"
              list={`ag-model-options-${target.agentId}`}
              value={draft.model}
              onChange={(event) => onUpdateDraft(target.agentId, { model: event.target.value })}
              style={{ ...formControlStyle, flex: "1 1 auto" }}
              disabled={disabled || !selectedCandidate}
              placeholder={
                selectedCandidate
                  ? isPlatformSelected
                    ? "选择平台模型（命名空间内模型）"
                    : "可选择候选，也可直接输入模型名"
                  : "请先选择供应商 / 平台"
              }
              aria-label={`选择模型 ${target.label}`}
              data-role={`ag-model-${target.agentId}`}
              data-agent-model={target.agentId}
              autoComplete="off"
            />
            <datalist id={`ag-model-options-${target.agentId}`}>
              {modelOptions.map((model) => (
                <option key={model} value={model} />
              ))}
            </datalist>
            {selectedProvider ? (
              <button
                type="button"
                className="btn sm ghost"
                disabled={isFetchingModels}
                onClick={() => void onFetchModels(target, selectedProvider)}
                title="从上游抓取模型列表并回填到本页下拉"
              >
                <Icon name="layers" size={13} />
                {isFetchingModels ? "抓取中…" : "抓取模型"}
              </button>
            ) : null}
          </div>
        </label>

        {selectedCandidate ? (
          <div
            className="ag-effort-field"
            data-role="ag-effort-group"
            data-agent-id={target.agentId}
            data-model={draft.model}
            style={{ gridColumn: "1 / -1", display: "flex", flexDirection: "column", gap: 5 }}
          >
            <span className="ag-field-label">思考档位</span>
            {isPlatformSelected && effortOptions.length > 0 ? (
              <div style={{ display: "flex", gap: 8, flexWrap: "wrap", alignItems: "center" }}>
                {effortOptions.map((effort) => {
                  const checked = selectedEfforts.includes(effort);
                  const isDefault = effort === effortDefault;
                  return (
                    <label
                      key={effort}
                      data-role="ag-effort-chip"
                      data-effort={effort}
                      data-checked={checked}
                      data-default={isDefault ? "true" : undefined}
                      style={{
                        display: "inline-flex",
                        alignItems: "center",
                        gap: 5,
                        fontSize: 12,
                        padding: "3px 10px",
                        borderRadius: 999,
                        border: `1px solid ${checked ? "var(--primary)" : "var(--border)"}`,
                        background: "var(--card-2)",
                        color: "var(--foreground)",
                        fontWeight: checked ? 600 : 400,
                        cursor: disabled ? "not-allowed" : "pointer",
                        opacity: disabled ? 0.6 : 1,
                      }}
                    >
                      <input
                        type="checkbox"
                        checked={checked}
                        disabled={disabled}
                        onChange={() =>
                          onUpdateDraft(target.agentId, {
                            effortSelection: toggleEffortSelection(
                              draft.effortSelection,
                              draft.model,
                              effortOptions,
                              effort,
                            ),
                          })
                        }
                        style={{ margin: 0 }}
                      />
                      <span>{effort}</span>
                      {isDefault ? (
                        <span className="tiny" style={{ opacity: 0.75 }}>
                          默认
                        </span>
                      ) : null}
                    </label>
                  );
                })}
              </div>
            ) : (
              <span
                className="tiny"
                data-role="ag-effort-unavailable"
                style={{ color: "var(--muted-foreground)" }}
              >
                {isPlatformSelected
                  ? "该模型暂无平台下发的思考档位数据，将按网关默认档位提交（不臆造档位）。"
                  : "API 供应商通道仅提交模型 id，思考档位由上游默认处理（当前无档位数据源）。"}
              </span>
            )}
          </div>
        ) : null}

        <div className="ag-actions">
          <button
            type="button"
            className={`btn sm ag-apply-btn${dirty ? " is-dirty" : ""}`}
            data-role="ag-apply-btn"
            data-agent-id={target.agentId}
            disabled={applyDisabled}
            onClick={() => void onApply(target)}
            title={disabled ? wiringMeta?.disabledReason : applyBlock ?? undefined}
          >
            <Icon name="plug" size={13} />
            {disabled ? "暂不可写" : isApplying ? "应用中…" : applyBindingButtonLabel(binding)}
          </button>
        </div>
      </div>

      {disabled ? (
        <div
          className="tiny ag-block-hint"
          data-role={`ag-disabled-${target.agentId}`}
          style={{ color: "var(--warning)" }}
        >
          {wiringMeta?.disabledReason}
        </div>
      ) : null}

      {applyBlock && draft.providerId ? (
        <div className="tiny ag-block-hint" data-role={`ag-block-${target.agentId}`}>
          {applyBlock}
        </div>
      ) : null}
    </div>
  );
}
