// D5 显式「添加 / 编辑绑定」抽屉：选目标 Agent（可搜索 Combobox；未安装 / 不可写诚实标注且不可选）→
// 选供应商 / 平台 → 选模型（真实来自 provider models / 平台模型目录）→ 思考档 →
// 显式点「保存」才提交 apply；点击校验失败展示错误摘要 + 字段内联错误并聚焦错误摘要容器（摘要条目可跳转字段）。
// v20 W1④：「＋ 添加供应商…」在本抽屉之上叠开嵌套新增供应商抽屉，不再 navigate 丢草稿。
// 纯展示 + 回调 props；状态与编排见 useAgentBindingTab.ts。
import { useEffect, useMemo, useRef, useState, type CSSProperties } from "react";

import { Icon, V4Drawer } from "../../ui";
import type { AgentBindingTarget } from "@/lib/api/agent-bindings";
import type { GatewayProvider, PlatformProviderProjection } from "@/lib/api/providers";
import { wiringTargetMeta } from "@/lib/agent-wiring";
import {
  buildBindingCandidates,
  findBindingCandidate,
  findCandidateModelInfo,
  missingBindingFields,
  modelCandidates,
  platformModelEffortOptions,
  platformOptionDisabled,
  platformOptionLabel,
  providerOptionLabel,
  providerSelectOptions,
  selectedEffortOptions,
  toggleEffortSelection,
  validateBindingForm,
  type AgentBindingFormState,
} from "./agent-binding-logic";
import type { BindingFormMode } from "./useAgentBindingTab";
import { AgentTargetCombobox } from "./AgentTargetCombobox";
import { ProviderQuickAddDrawer } from "./ProviderQuickAddDrawer";

const controlStyle: CSSProperties = {
  width: "100%",
  height: 34,
  padding: "0 10px",
  borderRadius: 8,
  border: "1px solid var(--border)",
  background: "var(--card-2)",
  color: "var(--foreground)",
  fontSize: 12.2,
  boxSizing: "border-box",
};

interface BindingFormDrawerProps {
  mode: BindingFormMode;
  targets: AgentBindingTarget[];
  form: AgentBindingFormState;
  providers: GatewayProvider[];
  platformProviders: PlatformProviderProjection[];
  submitting: boolean;
  fetchingModels: boolean;
  formError: string | null;
  onClose: () => void;
  onChange: (patch: Partial<AgentBindingFormState>) => void;
  onProviderChange: (providerId: string) => void;
  onFetchModels: () => void;
  onSubmit: () => void;
  /** v20 W1④：嵌套快速新增供应商保存成功后回传新供应商 id。 */
  onProviderCreated?: (providerId: string) => void;
}

export function BindingFormDrawer({
  mode,
  targets,
  form,
  providers,
  platformProviders,
  submitting,
  fetchingModels,
  formError,
  onClose,
  onChange,
  onProviderChange,
  onFetchModels,
  onSubmit,
  onProviderCreated,
}: BindingFormDrawerProps) {
  const target = targets.find((item) => item.agentId === form.agentId);
  const wiringMeta = wiringTargetMeta(form.agentId);
  const targetDisabled = wiringMeta?.disabled === true;

  const candidates = useMemo(
    () => buildBindingCandidates(providers, platformProviders),
    [providers, platformProviders],
  );
  const selectedCandidate = findBindingCandidate(candidates, form.providerId);
  const selectedProvider = providers.find((provider) => provider.id === form.providerId);
  const isPlatformSelected = selectedCandidate?.kind === "platform";
  const modelOptions = modelCandidates(selectedCandidate, form.model);

  const selectedModelInfo = isPlatformSelected
    ? findCandidateModelInfo(selectedCandidate, form.model)
    : undefined;
  const effortOptions = platformModelEffortOptions(selectedModelInfo);
  const selectedEfforts = selectedEffortOptions(effortOptions, form.effortSelection?.[form.model]);
  const effortDefault = selectedModelInfo?.defaultEffort;

  // 提交前门禁：目标 / 供应商 / 模型任一不合法都给出原因；
  // hook.submitForm 内还有一次同样的校验兜底（含平台账号 / 目录后端错误）。
  const blockReason = validateBindingForm({
    agentId: form.agentId,
    providerId: form.providerId,
    model: form.model,
    providers,
    platformProviders,
    targetDisabled,
    targetDisabledReason: wiringMeta?.disabledReason,
  });

  // v19 A2：逐字段缺失 / 非法清单（与 blockReason 同口径，收集全部三个必填字段）。
  const missingFields = missingBindingFields({
    agentId: form.agentId,
    providerId: form.providerId,
    model: form.model,
    providers,
    platformProviders,
    targetDisabled,
    targetDisabledReason: wiringMeta?.disabledReason,
  });

  // v20：保存按钮不再预禁用（仅 submitting 时禁用）；点击校验失败才展示错误并聚焦错误摘要。
  const [attempted, setAttempted] = useState(false);
  const [quickAddOpen, setQuickAddOpen] = useState(false);
  const bodyRef = useRef<HTMLDivElement | null>(null);
  const summaryRef = useRef<HTMLDivElement | null>(null);

  // dirty 以抽屉挂载时表单快照为基线（新建空表单不脏；编辑回填后改动才脏；保存成功即卸载）。
  const initialFormRef = useRef(form);
  const dirty = useMemo(
    () => JSON.stringify(form) !== JSON.stringify(initialFormRef.current),
    [form],
  );

  const visibleMissing = attempted ? missingFields : [];
  const fieldError = (field: "agent" | "provider" | "model") =>
    attempted ? missingFields.find((item) => item.field === field) : undefined;
  const agentError = fieldError("agent");
  const providerError = fieldError("provider");
  const modelError = fieldError("model");

  // v20 B1：错误摘要出现时把焦点移到摘要容器（与 ProviderFormDrawer.tsx:207-209 对齐）。
  // 摘要容器 tabIndex={-1} 可程序化聚焦；摘要内条目为真实 button，Tab 可进入，点击仍由 focusField 跳字段。
  const summaryVisible = attempted && visibleMissing.length > 0;
  useEffect(() => {
    if (summaryVisible) summaryRef.current?.focus();
  }, [summaryVisible]);

  const focusField = (field: string) => {
    document.getElementById(`ag-form-${field}`)?.focus();
  };

  const handleSubmitClick = () => {
    setAttempted(true);
    if (missingFields.length > 0) {
      // 校验失败：不在此同步聚焦首字段，避免与摘要聚焦 effect 双焦点抖动；
      // 焦点由 summaryVisible effect 移到错误摘要容器，首字段可经摘要条目点击到达。
      return;
    }
    void onSubmit();
  };

  const handleProviderSelectChange = (providerId: string) => {
    if (providerId === "__add__") {
      // 叠开嵌套新增供应商抽屉，不 navigate、不改动绑定表单草稿。
      setQuickAddOpen(true);
      return;
    }
    onProviderChange(providerId);
  };

  const handleQuickAddSaved = (providerId: string) => {
    setQuickAddOpen(false);
    onProviderCreated?.(providerId);
  };

  // footer「取消」与 V4Drawer 的 X / Esc / 遮罩走同一未保存确认路径。
  const handleFooterCancel = () => {
    if (dirty) {
      const drawer = bodyRef.current?.closest(".drawer");
      (drawer?.querySelector<HTMLButtonElement>('button[aria-label="关闭抽屉"]') ?? null)?.click();
      return;
    }
    onClose();
  };

  const title =
    mode === "add"
      ? "添加 Agent 绑定"
      : `编辑绑定 · ${target?.label ?? form.agentId}`;

  return (
    <V4Drawer
      title={title}
      data-role="agent-binding-form-drawer"
      dirty={dirty}
      onClose={onClose}
      footer={
        <>
          {blockReason ? (
            <div className="ag-form-block-reason" data-role="ag-form-block-reason" role="alert">
              {blockReason}
            </div>
          ) : null}
          <button type="button" className="btn" onClick={handleFooterCancel} disabled={submitting}>
            取消
          </button>
          <button
            type="button"
            className={`btn primary${submitting ? " is-busy" : ""}`}
            data-role="ag-form-submit"
            disabled={submitting}
            aria-disabled={submitting}
            aria-busy={submitting || undefined}
            onClick={handleSubmitClick}
            title={blockReason ?? undefined}
          >
            <Icon name="plug" size={14} />
            {submitting ? "保存中…" : mode === "add" ? "保存绑定" : "保存修改"}
          </button>
        </>
      }
    >
      <div className="stack ag-form-stack" ref={bodyRef}>
        <p className="tiny" style={{ margin: 0, color: "var(--muted-foreground)" }}>
          选择目标 Agent、供应商 / Agent 与模型后点「保存」才会写入本机 Agent 配置；未保存前不会产生任何绑定。
        </p>

        {attempted && visibleMissing.length > 0 ? (
          <div
            className="ag-error-summary"
            data-role="ag-error-summary"
            role="alert"
            tabIndex={-1}
            ref={summaryRef}
            aria-labelledby="ag-error-summary-title"
          >
            <h3 id="ag-error-summary-title">请先补全绑定信息</h3>
            <ul className="ag-error-summary-list">
              {visibleMissing.map((item) => (
                <li key={item.field}>
                  <button
                    type="button"
                    className="ag-error-summary-link"
                    onClick={() => focusField(item.field)}
                  >
                    <b>{item.label}</b>
                    <span>：{item.detail}</span>
                  </button>
                </li>
              ))}
            </ul>
          </div>
        ) : null}

        {/* 1. 目标 Agent（v20：可搜索 Combobox） */}
        <div className="ag-field" data-role="ag-form-agent-field">
          <span className="ag-field-label">目标 Agent</span>
          <AgentTargetCombobox
            targets={targets}
            value={form.agentId}
            disabled={mode === "edit" || submitting}
            invalid={Boolean(agentError)}
            describedBy={agentError ? "ag-form-agent-error" : undefined}
            onChange={(agentId) => onChange({ agentId })}
          />
          {agentError ? (
            <span className="ag-field-error" id="ag-form-agent-error" role="alert">
              {agentError.detail}
            </span>
          ) : null}
          {target && !target.installed ? (
            <div className="tiny ag-form-hint warn" data-role="ag-form-target-uninstalled">
              未在本机检测到该 Agent 的配置文件：保存后仍会尝试写入托管块；若客户端未安装，绑定不会实际生效。
            </div>
          ) : null}
          {targetDisabled ? (
            <div className="tiny ag-form-hint bad" data-role="ag-form-target-disabled">
              {wiringMeta?.disabledReason || "该 Agent 当前不支持安全写入绑定。"}
            </div>
          ) : null}
        </div>

        {/* 2. 供应商 / 平台 */}
        <label className="ag-field">
          <span className="ag-field-label">供应商 / 命名空间</span>
          <select
            id="ag-form-provider"
            value={form.providerId}
            onChange={(event) => handleProviderSelectChange(event.target.value)}
            style={controlStyle}
            aria-label="选择供应商或 Agent"
            aria-required="true"
            aria-invalid={Boolean(providerError)}
            aria-describedby={providerError ? "ag-form-provider-error" : undefined}
            data-role="ag-form-provider"
            disabled={submitting}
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
              <optgroup label="Agent 订阅账号（只读）">
                {platformProviders.map((platform) => (
                  <option
                    key={platform.id}
                    value={platform.id}
                    disabled={platformOptionDisabled(platform)}
                    data-role="ag-form-platform-option"
                    data-platform-id={platform.id}
                  >
                    {platformOptionLabel(platform)}
                  </option>
                ))}
              </optgroup>
            ) : null}
            {form.providerId && !selectedCandidate ? (
              <option value={form.providerId}>
                当前供应商（已删除或不可用）：{form.providerId}
              </option>
            ) : null}
            <option value="__add__" data-role="ag-form-add-provider-option">
              ＋ 添加供应商…
            </option>
          </select>
          {providerError ? (
            <span className="ag-field-error" id="ag-form-provider-error" role="alert">
              {providerError.detail}
            </span>
          ) : null}
          {isPlatformSelected && selectedCandidate ? (
            <div className="tiny ag-form-hint" data-role="ag-form-platform-hint">
              Agent 订阅账号（只读，不可编辑 / 删除）·{" "}
              {selectedCandidate.usableAccountCount ?? selectedCandidate.accountCount ?? 0} 个可用账号
              {selectedCandidate.enabled === false ? " · 保存时自动启用该命名空间" : ""}
            </div>
          ) : null}
        </label>

        {/* 3. 模型 */}
        <label className="ag-field">
          <span className="ag-field-label">模型</span>
          <div className="ag-model-row">
            <input
              id="ag-form-model"
              type="text"
              list="ag-form-model-options"
              value={form.model}
              onChange={(event) => onChange({ model: event.target.value })}
              style={{ ...controlStyle, flex: "1 1 auto" }}
              disabled={submitting || !selectedCandidate}
              placeholder={
                selectedCandidate
                  ? isPlatformSelected
                    ? "选择 Agent 模型（命名空间内模型）"
                    : "可选择候选，也可直接输入模型名"
                  : "请先选择供应商 / Agent"
              }
              aria-label="选择模型"
              aria-required="true"
              aria-invalid={Boolean(modelError)}
              aria-describedby={modelError ? "ag-form-model-error" : undefined}
              data-role="ag-form-model"
              autoComplete="off"
            />
            <datalist id="ag-form-model-options">
              {modelOptions.map((model) => (
                <option key={model} value={model} />
              ))}
            </datalist>
            {selectedProvider ? (
              <button
                type="button"
                className={`btn sm ghost${fetchingModels ? " is-busy" : ""}`}
                disabled={fetchingModels || submitting}
                aria-busy={fetchingModels || undefined}
                onClick={() => void onFetchModels()}
                title="从上游抓取模型列表并回填到本表单"
              >
                <Icon name="layers" size={13} />
                {fetchingModels ? "抓取中…" : "抓取模型"}
              </button>
            ) : null}
          </div>
          {modelError ? (
            <span className="ag-field-error" id="ag-form-model-error" role="alert">
              {modelError.detail}
            </span>
          ) : null}
        </label>

        {/* 4. 思考档位（仅平台真实目录有数据时） */}
        {selectedCandidate ? (
          <div className="ag-field" data-role="ag-form-effort-group">
            <span className="ag-field-label">思考档位</span>
            {isPlatformSelected && effortOptions.length > 0 ? (
              <div style={{ display: "flex", gap: 8, flexWrap: "wrap", alignItems: "center" }}>
                {effortOptions.map((effort) => {
                  const checked = selectedEfforts.includes(effort);
                  const isDefault = effort === effortDefault;
                  return (
                    <label
                      key={effort}
                      data-role="ag-form-effort-chip"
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
                        cursor: submitting ? "not-allowed" : "pointer",
                        opacity: submitting ? 0.6 : 1,
                      }}
                    >
                      <input
                        type="checkbox"
                        checked={checked}
                        disabled={submitting}
                        onChange={() =>
                          onChange({
                            effortSelection: toggleEffortSelection(
                              form.effortSelection,
                              form.model,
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
              <span className="tiny" data-role="ag-form-effort-unavailable" style={{ color: "var(--muted-foreground)" }}>
                {isPlatformSelected
                  ? "该模型暂无目录下发的思考档位数据，将按网关默认档位提交（不臆造档位）。"
                  : "API 供应商通道仅提交模型 id，思考档位由上游默认处理（当前无档位数据源）。"}
              </span>
            )}
          </div>
        ) : null}

        {/* v19 A2：表单内逐字段缺失 / 非法清单（footer 另有 ag-form-block-reason 汇总阻塞原因）。 */}
        {attempted && missingFields.length > 0 ? (
          <div className="ag-form-missing" data-role="ag-form-missing" role="list">
            {missingFields.map((item) => (
              <div key={item.field} role="listitem" className="ag-form-missing-item">
                <b>{item.label}</b>
                <span>：{item.detail}</span>
              </div>
            ))}
          </div>
        ) : null}
        {formError ? (
          <div className="notice bad" data-role="ag-form-error" style={{ padding: "8px 10px" }}>
            {formError}
          </div>
        ) : null}
      </div>

      {/* v20 W1④：嵌套新增供应商抽屉（modalStack 支持嵌套；仅栈顶响应键盘 / 焦点）。
          关闭后回到本绑定表单，已填目标 / 模型草稿保留。 */}
      {quickAddOpen ? (
        <ProviderQuickAddDrawer onClose={() => setQuickAddOpen(false)} onSaved={handleQuickAddSaved} />
      ) : null}
    </V4Drawer>
  );
}
