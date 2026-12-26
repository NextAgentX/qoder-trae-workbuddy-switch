// P3 供应商表单 5 段 · manifest 驱动字段与生效预览组件。
// 设计依据：docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md §5.8 / §7.3。
// - 字段只来自 capability manifest（capabilities.generated.ts），未登记 manifest 的字段不渲染；
// - 每个控件带阶段徽标（P3 立即生效 / P4·P5 网关执行待接入）+ 作用域提示；
// - 每段底部「生效预览」展示 ProviderRecord::resolve() 回传的最终值（全局 vs 供应商覆盖）。
import { useState, type CSSProperties } from "react";

import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import type { ProviderKeyCaps, ProviderKeyRecord } from "@/lib/api/providers";

import {
  PHASE_DESCRIPTION,
  capabilityFieldsByGroup,
  capabilityPhaseLabel,
  keyValueKindFor,
  keyValueToText,
  parseCapabilityNumber,
  parseKeyValueText,
  parseTagList,
  parseTriState,
  readCapabilityValue,
  triStateValue,
  writeCapabilityValue,
  type CapabilityGroup,
  type ProviderCapabilityField,
  type ProviderExtensions,
  type ResolvedPreviewLine,
} from "./provider-capabilities";

const controlStyle: CSSProperties = {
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

const textareaStyle: CSSProperties = {
  ...controlStyle,
  height: "auto",
  minHeight: 54,
  padding: "6px 10px",
  resize: "vertical",
  fontFamily: "inherit",
  lineHeight: 1.5,
};

const phaseBadgeStyle: CSSProperties = {
  marginLeft: 6,
  padding: "1px 6px",
  borderRadius: 999,
  border: "1px solid var(--border)",
  color: "var(--muted-foreground)",
  fontSize: 10.5,
  fontWeight: 500,
  whiteSpace: "nowrap",
};

const fieldErrorStyle: CSSProperties = { color: "var(--destructive, #dc2626)", fontSize: 11.5 };

const SECRET_KEYS = new Set(["quota.balanceProbe.token", "transport.clientKey"]);

const SELECT_OPTIONS: Record<string, Array<{ value: string; label: string }>> = {
  "pricing.billing": [
    { value: "plan", label: "plan（订阅套餐）" },
    { value: "payg", label: "payg（按量计费）" },
  ],
  "quota.balanceProbe.method": [
    { value: "GET", label: "GET" },
    { value: "POST", label: "POST" },
  ],
};

function CapabilityNumberField({
  fieldKey,
  label,
  value,
  onCommit,
  hasError,
}: {
  fieldKey: string;
  label: string;
  value: unknown;
  onCommit: (value: number | undefined) => void;
  hasError: boolean;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const display = draft ?? (typeof value === "number" ? String(value) : "");
  return (
    <input
      type="number"
      inputMode="decimal"
      step="any"
      value={display}
      aria-label={label}
      aria-invalid={hasError || undefined}
      data-capability-key={fieldKey}
      onChange={(event) => {
        const raw = event.target.value;
        setDraft(raw);
        const parsed = parseCapabilityNumber(fieldKey, raw);
        if (parsed === undefined) onCommit(undefined);
        else if (Number.isFinite(parsed)) onCommit(parsed);
      }}
      onBlur={() => setDraft(null)}
      style={controlStyle}
    />
  );
}

function CapabilityKeyValueField({
  fieldKey,
  label,
  value,
  onCommit,
  hasError,
}: {
  fieldKey: string;
  label: string;
  value: unknown;
  onCommit: (value: unknown) => void;
  hasError: boolean;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const [parseError, setParseError] = useState<string | null>(null);
  const display = draft ?? keyValueToText(fieldKey, value);
  const kind = keyValueKindFor(fieldKey);
  const placeholder =
    kind === "alerts"
      ? "每行一条：80=通知渠道（只写 80 表示默认渠道）"
      : kind === "rateWindows"
        ? "每行一条：22:00-08:00=0.8"
        : kind === "stringList" || kind === "stringListMap"
          ? "每行一条：键=值1,值2"
          : "每行一条：键=值";
  return (
    <>
      <textarea
        value={display}
        rows={3}
        aria-label={label}
        aria-invalid={hasError || Boolean(parseError) || undefined}
        data-capability-key={fieldKey}
        placeholder={placeholder}
        onChange={(event) => {
          const raw = event.target.value;
          setDraft(raw);
          const parsed = parseKeyValueText(fieldKey, raw);
          if ("error" in parsed) {
            setParseError(parsed.error);
          } else {
            setParseError(null);
            onCommit(parsed.value);
          }
        }}
        onBlur={() => {
          setDraft(null);
          setParseError(null);
        }}
        style={textareaStyle}
      />
      {parseError ? <span style={fieldErrorStyle} role="alert">{parseError}</span> : null}
    </>
  );
}

/** 按 manifest 渲染某一段内的扩展字段（`keys.*` 由 `ProviderKeysEditor` 单独渲染）。 */
export function ProviderCapabilityFields({
  group,
  ext,
  onChange,
  editing,
  errors = {},
}: {
  group: CapabilityGroup;
  ext: ProviderExtensions;
  onChange: (next: ProviderExtensions) => void;
  editing: boolean;
  errors?: Record<string, string>;
}) {
  const fields = capabilityFieldsByGroup(group).filter((field) => !field.key.startsWith("keys."));
  if (fields.length === 0) return null;
  return (
    <div data-role="pv-capability-fields" data-group={group} style={{ display: "grid", gap: 10 }}>
      {fields.map((field) => (
        <CapabilityFieldRow
          key={field.key}
          field={field}
          ext={ext}
          editing={editing}
          error={errors[field.key]}
          onChange={onChange}
        />
      ))}
    </div>
  );
}

function CapabilityFieldRow({
  field,
  ext,
  editing,
  error,
  onChange,
}: {
  field: ProviderCapabilityField;
  ext: ProviderExtensions;
  editing: boolean;
  error?: string;
  onChange: (next: ProviderExtensions) => void;
}) {
  const value = readCapabilityValue(ext, field.key);
  const commit = (next: unknown) => onChange(writeCapabilityValue(ext, field.key, next));
  const isSecret = SECRET_KEYS.has(field.key);
  const secretPlaceholder = editing && value === undefined ? "已保存（留空保持原值）" : isSecret ? "明文令牌 / 私钥" : "";

  let control: React.ReactNode;
  if (field.control === "switch") {
    control = (
      <select
        value={triStateValue(value)}
        aria-label={field.label}
        data-capability-key={field.key}
        onChange={(event) => commit(parseTriState(event.target.value))}
        style={controlStyle}
      >
        <option value="">未设置（继承）</option>
        <option value="true">开启</option>
        <option value="false">关闭</option>
      </select>
    );
  } else if (field.control === "select") {
    const options = SELECT_OPTIONS[field.key] ?? [];
    control = (
      <select
        value={typeof value === "string" ? value : ""}
        aria-label={field.label}
        data-capability-key={field.key}
        onChange={(event) => commit(event.target.value === "" ? undefined : event.target.value)}
        style={controlStyle}
      >
        <option value="">未设置（继承）</option>
        {options.map((option) => (
          <option key={option.value} value={option.value}>
            {option.label}
          </option>
        ))}
      </select>
    );
  } else if (field.control === "number") {
    control = (
      <CapabilityNumberField
        fieldKey={field.key}
        label={field.label}
        value={value}
        onCommit={commit}
        hasError={Boolean(error)}
      />
    );
  } else if (field.control === "tags") {
    control = (
      <textarea
        value={Array.isArray(value) ? (value as string[]).join("\n") : ""}
        rows={2}
        aria-label={field.label}
        data-capability-key={field.key}
        placeholder="每行一条（或用逗号分隔）"
        onChange={(event) => {
          const list = parseTagList(event.target.value);
          commit(list.length > 0 ? list : undefined);
        }}
        style={textareaStyle}
      />
    );
  } else if (field.control === "keyValue") {
    control = (
      <CapabilityKeyValueField
        fieldKey={field.key}
        label={field.label}
        value={value}
        onCommit={commit}
        hasError={Boolean(error)}
      />
    );
  } else if (isSecret) {
    control = (
      <input
        type="password"
        autoComplete="off"
        value={typeof value === "string" ? value : ""}
        aria-label={field.label}
        data-capability-key={field.key}
        placeholder={secretPlaceholder}
        onChange={(event) => {
          const raw = event.target.value;
          // 掩码值不回填也不提交：留空 = 保存时由后端继承旧 secret。
          if (/•/.test(raw)) return;
          commit(raw === "" ? undefined : raw);
        }}
        style={controlStyle}
      />
    );
  } else {
    control = (
      <input
        type="text"
        value={typeof value === "string" ? value : ""}
        aria-label={field.label}
        data-capability-key={field.key}
        aria-invalid={Boolean(error) || undefined}
        placeholder={field.control === "url" ? "https://…" : ""}
        onChange={(event) => {
          const raw = event.target.value;
          commit(raw === "" ? undefined : raw);
        }}
        style={controlStyle}
      />
    );
  }

  return (
    <label className="field" data-capability-row={field.key}>
      <span>
        {field.label}
        <span style={phaseBadgeStyle} data-phase={field.phase} title={PHASE_DESCRIPTION[field.phase]}>
          {capabilityPhaseLabel(field.phase)}
        </span>
      </span>
      {control}
      <span className="tiny">{field.scope}</span>
      {error ? <span style={fieldErrorStyle} role="alert">{error}</span> : null}
    </label>
  );
}

/** 每段底部的「生效预览」：展示 ProviderRecord::resolve() 回传的最终值。 */
export function ResolvedPreview({
  title = "生效预览",
  lines,
}: {
  title?: string;
  lines: ResolvedPreviewLine[];
}) {
  if (lines.length === 0) return null;
  return (
    <div
      data-role="pv-resolved-preview"
      style={{
        marginTop: 4,
        padding: "8px 10px",
        borderRadius: 8,
        border: "1px dashed var(--border)",
        background: "var(--card-2)",
        display: "grid",
        gap: 4,
      }}
    >
      <div className="tiny" style={{ fontWeight: 600 }}>{title}</div>
      {lines.map((line) => (
        <div key={line.label} style={{ display: "flex", gap: 8, alignItems: "baseline", fontSize: 11.5 }}>
          <span style={{ color: "var(--muted-foreground)", minWidth: 64 }}>{line.label}</span>
          <span style={{ flex: 1, wordBreak: "break-all" }}>{line.value}</span>
          <span style={phaseBadgeStyle}>{line.overridden ? "本供应商覆盖" : "继承全局"}</span>
        </div>
      ))}
    </div>
  );
}

// ---------------------------------------------------------------------------
// Key 池编辑器（keys[] 原地扩字段：id/name/protocol/plan/models/proxy/caps/spendCap）
// ---------------------------------------------------------------------------

/** `keys[]` 池编辑器：既有 Key 的 apiKey 在列表中已脱敏，留空表示「保存时按 id / 原位置继承」。 */
export function ProviderKeysEditor({
  keys,
  editing,
  onChange,
}: {
  keys: ProviderKeyRecord[];
  editing: boolean;
  onChange: (next: ProviderKeyRecord[]) => void;
}) {
  const [openIndex, setOpenIndex] = useState<number | null>(null);
  const update = (index: number, patch: Partial<ProviderKeyRecord>) => {
    onChange(keys.map((key, i) => (i === index ? { ...key, ...patch } : key)));
  };
  const updateCaps = (index: number, patch: Partial<ProviderKeyCaps>) => {
    const current = keys[index]?.caps ?? {};
    const merged: ProviderKeyCaps = { ...current, ...patch };
    for (const name of Object.keys(merged) as Array<keyof ProviderKeyCaps>) {
      if (merged[name] === undefined || Number.isNaN(merged[name] as number)) delete merged[name];
    }
    update(index, { caps: Object.keys(merged).length > 0 ? merged : undefined });
  };
  const numberOrUndefined = (raw: string): number | undefined => {
    if (raw === "") return undefined;
    const parsed = Number(raw);
    return Number.isFinite(parsed) ? parsed : undefined;
  };

  return (
    <div data-role="pv-keys-editor" style={{ display: "grid", gap: 8 }}>
      {keys.length === 0 ? (
        <span className="tiny">尚未配置 Key 池（主 API Key 仍作为兜底 Key）；可添加多条 Key 做权重轮转、限额与独立代理。</span>
      ) : null}
      {keys.map((key, index) => {
        const expanded = openIndex === index;
        return (
          <div
            key={index}
            data-key-row={index}
            style={{ border: "1px solid var(--border)", borderRadius: 10, padding: "8px 10px", display: "grid", gap: 8 }}
          >
            <div style={{ display: "grid", gridTemplateColumns: "minmax(0, 2fr) 72px auto auto", gap: 8, alignItems: "center" }}>
              <input
                type="password"
                autoComplete="off"
                value={key.apiKey ?? ""}
                placeholder={editing ? "留空保留已保存 Key（新 Key 请填明文）" : "sk-…"}
                aria-label={`Key ${index + 1} 密钥`}
                onChange={(event) => {
                  const raw = event.target.value;
                  if (/•/.test(raw)) return;
                  update(index, { apiKey: raw });
                }}
                style={controlStyle}
              />
              <input
                type="number"
                min={0}
                max={100}
                value={typeof key.weight === "number" ? key.weight : 1}
                aria-label={`Key ${index + 1} 权重`}
                onChange={(event) => update(index, { weight: Math.max(0, Math.min(100, Math.trunc(numberOrUndefined(event.target.value) ?? 1))) })}
                style={controlStyle}
              />
              <label className="tiny" style={{ display: "flex", gap: 4, alignItems: "center", whiteSpace: "nowrap" }}>
                <input
                  type="checkbox"
                  checked={key.enabled !== false}
                  aria-label={`Key ${index + 1} 启用`}
                  onChange={(event) => update(index, { enabled: event.target.checked })}
                />
                启用
              </label>
              <button
                type="button"
                className="btn btn-ghost btn-sm"
                aria-label={`删除 Key ${index + 1}`}
                onClick={() => {
                  onChange(keys.filter((_, i) => i !== index));
                  if (openIndex === index) setOpenIndex(null);
                }}
              >
                删除
              </button>
            </div>
            <Collapsible open={expanded} onOpenChange={(next) => setOpenIndex(next ? index : null)}>
              <CollapsibleTrigger className="btn btn-ghost btn-sm" data-role="pv-key-advanced-toggle">
                {expanded ? "收起扩展属性" : "扩展属性（id / 协议 / 模型 / 限额 / 代理）"}
              </CollapsibleTrigger>
              <CollapsibleContent>
                <div style={{ marginTop: 8, display: "grid", gridTemplateColumns: "repeat(2, minmax(0, 1fr))", gap: 8 }}>
                  <label className="field">
                    <span className="tiny">标识 id（限额归因）</span>
                    <input
                      type="text"
                      value={key.id ?? ""}
                      aria-label={`Key ${index + 1} 标识`}
                      onChange={(event) => update(index, { id: event.target.value || undefined })}
                      style={controlStyle}
                    />
                  </label>
                  <label className="field">
                    <span className="tiny">名称</span>
                    <input
                      type="text"
                      value={key.name ?? ""}
                      aria-label={`Key ${index + 1} 名称`}
                      onChange={(event) => update(index, { name: event.target.value || undefined })}
                      style={controlStyle}
                    />
                  </label>
                  <label className="field">
                    <span className="tiny">协议槽位</span>
                    <select
                      value={key.protocol ?? ""}
                      aria-label={`Key ${index + 1} 协议槽位`}
                      onChange={(event) => update(index, { protocol: event.target.value || undefined })}
                      style={controlStyle}
                    >
                      <option value="">不限</option>
                      <option value="chat">chat</option>
                      <option value="responses">responses</option>
                      <option value="anthropic">anthropic</option>
                      <option value="gemini">gemini</option>
                    </select>
                  </label>
                  <label className="field">
                    <span className="tiny">套餐</span>
                    <input
                      type="text"
                      value={key.plan ?? ""}
                      aria-label={`Key ${index + 1} 套餐`}
                      onChange={(event) => update(index, { plan: event.target.value || undefined })}
                      style={controlStyle}
                    />
                  </label>
                  <label className="field" style={{ gridColumn: "1 / -1" }}>
                    <span className="tiny">限定模型（逗号分隔，留空 = 全量）</span>
                    <input
                      type="text"
                      value={(key.models ?? []).join(", ")}
                      aria-label={`Key ${index + 1} 限定模型`}
                      onChange={(event) => {
                        const list = parseTagList(event.target.value);
                        update(index, { models: list.length > 0 ? list : undefined });
                      }}
                      style={controlStyle}
                    />
                  </label>
                  <label className="field">
                    <span className="tiny">独立代理</span>
                    <input
                      type="text"
                      value={key.proxy ?? ""}
                      aria-label={`Key ${index + 1} 独立代理`}
                      placeholder="留空跟随供应商代理"
                      onChange={(event) => update(index, { proxy: event.target.value || undefined })}
                      style={controlStyle}
                    />
                  </label>
                  <label className="field">
                    <span className="tiny">累计消费封顶</span>
                    <input
                      type="number"
                      step="any"
                      min={0}
                      value={key.spendCap ?? ""}
                      aria-label={`Key ${index + 1} 累计消费封顶`}
                      onChange={(event) => update(index, { spendCap: numberOrUndefined(event.target.value) })}
                      style={controlStyle}
                    />
                  </label>
                  <label className="field">
                    <span className="tiny">最大并发</span>
                    <input
                      type="number"
                      min={1}
                      value={key.caps?.maxConcurrency ?? ""}
                      aria-label={`Key ${index + 1} 最大并发`}
                      onChange={(event) => {
                        const n = numberOrUndefined(event.target.value);
                        updateCaps(index, { maxConcurrency: n === undefined ? undefined : Math.trunc(n) });
                      }}
                      style={controlStyle}
                    />
                  </label>
                  <label className="field">
                    <span className="tiny">每分钟上限</span>
                    <input
                      type="number"
                      min={0}
                      value={key.caps?.maxRpm ?? ""}
                      aria-label={`Key ${index + 1} 每分钟上限`}
                      onChange={(event) => {
                        const n = numberOrUndefined(event.target.value);
                        updateCaps(index, { maxRpm: n === undefined ? undefined : Math.trunc(n) });
                      }}
                      style={controlStyle}
                    />
                  </label>
                  <label className="field">
                    <span className="tiny">每日金额封顶</span>
                    <input
                      type="number"
                      step="any"
                      min={0}
                      value={key.caps?.dailyAmount ?? ""}
                      aria-label={`Key ${index + 1} 每日金额封顶`}
                      onChange={(event) => updateCaps(index, { dailyAmount: numberOrUndefined(event.target.value) })}
                      style={controlStyle}
                    />
                  </label>
                  <label className="field">
                    <span className="tiny">每月金额封顶</span>
                    <input
                      type="number"
                      step="any"
                      min={0}
                      value={key.caps?.monthlyAmount ?? ""}
                      aria-label={`Key ${index + 1} 每月金额封顶`}
                      onChange={(event) => updateCaps(index, { monthlyAmount: numberOrUndefined(event.target.value) })}
                      style={controlStyle}
                    />
                  </label>
                </div>
              </CollapsibleContent>
            </Collapsible>
          </div>
        );
      })}
      <div>
        <button
          type="button"
          className="btn btn-secondary btn-sm"
          data-role="pv-add-key"
          onClick={() => {
            onChange([...keys, { apiKey: "", weight: 1, enabled: true }]);
            setOpenIndex(keys.length);
          }}
        >
          + 添加 Key
        </button>
      </div>
    </div>
  );
}