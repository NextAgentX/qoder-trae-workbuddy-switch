// §C 供应商新增 / 编辑抽屉：可搜索、带品牌 logo 与分组 / 协议徽章的预设选择器；
// 表单分区、字段就地校验、焦点 / Esc / 键盘可达（焦点陷阱由 V4Drawer 承担）。
import { useCallback, useEffect, useMemo, useRef, useState, type ChangeEvent, type CSSProperties } from "react";

import {
  Command,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
} from "@/components/ui/command";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { isDesktop } from "@/lib/api/client";
import {
  deleteCustomIcon,
  listCustomIcons,
  upsertCustomIcon,
  type CustomIconRecord,
  type GatewayProvider,
} from "@/lib/api/providers";
import { Chip, Icon, Toggle, V4Drawer } from "../../ui";
import {
  API_FORMAT_OPTIONS,
  apiFormatLabel,
  createHeaderEntry,
  createModelMappingEntry,
  extractProviderErrorCode,
  parseModelsText,
  PROVIDER_ROUTING_OPTIONS,
  PROVIDER_BUILTIN_ROUTINGS,
  providerFormProgress,
  PROVIDER_FIELD_LABELS,
  PROVIDER_SLOT_KEYS,
  validateProviderFormFields,
  type PresetGroup,
  type ProviderFormValues,
  type ProviderHeaderEntry,
  type ProviderModelMappingEntry,
  type ProviderSlotForm,
  type ProviderSlotKey,
} from "./providers-logic";
import { ProviderLogo } from "./providers-logos";
import { ProviderQuotaPanel } from "./ProviderQuotaPanel";
import {
  fileToLogoDataUrl,
  LOGO_ACCEPT,
  validateLogoFile,
} from "./providers-logo-upload";
import {
  ProviderCapabilityFields,
  ProviderKeysEditor,
  ResolvedPreview,
} from "./ProviderCapabilityFields";
import {
  capabilityLabel,
  resolvedCatalogPreview,
  resolvedIdentityPreview,
  resolvedKeysPreview,
  resolvedRoutingPreview,
  validateExtensionDraft,
} from "./provider-capabilities";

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

/** 图标库操作失败文案：core 错误（如 provider_custom_icons_full）保留 [code] 前缀。 */
function describeIconError(error: unknown, fallback: string): string {
  const { code, message } = extractProviderErrorCode(error);
  return code ? `[${code}] ${message}` : message || fallback;
}

/** v20：错误摘要条目 → 对应字段控件选择器（点击摘要项跳转聚焦）。 */
const PROVIDER_FIELD_FOCUS_SELECTOR: Record<string, string> = {
  name: "#pv-field-name",
  baseUrl: "#pv-field-base-url",
  dedicatedPort: "#pv-field-dedicated-port",
  modelsUrl: "#pv-field-models-url",
  userAgent: "#pv-field-user-agent",
  requestHeaders: '[data-role="provider-request-headers"] input',
  proxyUrl: "#pv-field-proxy-url",
  slots: '[data-role="pv-protocol-slots"] input',
  modelFilters: '[data-role="pv-model-filters"] textarea',
};

interface ProviderFormDrawerProps {
  editingId: string | null;
  /** P3：正在编辑的供应商记录（读取后端下发的 `resolved` 生效预览；新建时为 null）。 */
  editingProvider?: GatewayProvider | null;
  form: ProviderFormValues;
  formError: string | null;
  saving: boolean;
  formFetching: boolean;
  presetGroups: PresetGroup[];
  onClose: () => void;
  onUpdate: <K extends keyof ProviderFormValues>(key: K, value: ProviderFormValues[K]) => void;
  onPresetChange: (presetId: string) => void;
  onSubmit: () => void;
  onFetchModels: () => void;
}

export function ProviderFormDrawer({
  editingId,
  editingProvider = null,
  form,
  formError,
  saving,
  formFetching,
  presetGroups,
  onClose,
  onUpdate,
  onPresetChange,
  onSubmit,
  onFetchModels,
}: ProviderFormDrawerProps) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [feedback, setFeedback] = useState<string | null>(null);
  // O6 Logo 上传：本地处理状态 / 错误（data URL 写入 form.logoDataUrl，随保存载荷提交）。
  const logoInputRef = useRef<HTMLInputElement | null>(null);
  const [logoUploading, setLogoUploading] = useState(false);
  const [logoError, setLogoError] = useState<string | null>(null);

  // v20：dirty 以抽屉挂载时的表单快照为基线（抽屉每次打开都重新挂载）；
  // 新建空表单不脏，任一字段改动 / 编辑回填后再改动才脏；保存成功后抽屉关闭即卸载。
  const initialFormRef = useRef(form);
  const dirty = useMemo(
    () => JSON.stringify(form) !== JSON.stringify(initialFormRef.current),
    [form],
  );
  const bodyRef = useRef<HTMLDivElement | null>(null);
  const summaryRef = useRef<HTMLDivElement | null>(null);

  const handleLogoFile = async (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    // 清空 value，允许重复选择同一个文件。
    event.target.value = "";
    if (!file) return;
    const validationError = validateLogoFile(file);
    if (validationError) {
      setLogoError(validationError);
      return;
    }
    setLogoUploading(true);
    setLogoError(null);
    try {
      const dataUrl = await fileToLogoDataUrl(file);
      handleUpdate("logoDataUrl", dataUrl);
    } catch (error) {
      setLogoError(error instanceof Error ? error.message : "Logo 处理失败");
    } finally {
      setLogoUploading(false);
    }
  };

  const allPresets = useMemo(
    () => presetGroups.flatMap((group) => group.items),
    [presetGroups],
  );
  const selectedPreset = useMemo(
    () => allPresets.find((preset) => preset.id === form.presetId) ?? null,
    [allPresets, form.presetId],
  );

  const filteredGroups = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return presetGroups;
    return presetGroups
      .map((group) => ({
        ...group,
        items: group.items.filter((preset) =>
          [preset.id, preset.name, preset.baseUrl].join(" ").toLowerCase().includes(q),
        ),
      }))
      .filter((group) => group.items.length > 0);
  }, [presetGroups, query]);

  // v19 P1：当前查询过滤后的预设数（总数取实际预设数组长度，不写死 76/78）。
  const filteredPresetCount = useMemo(
    () => filteredGroups.reduce((sum, group) => sum + group.items.length, 0),
    [filteredGroups],
  );

  const fieldErrors = validateProviderFormFields(form);
  // v19：新建空表单不立刻整屏报红 —— 字段级错误只在用户点过「保存供应商」后展示；
  // 未尝试保存时，底部「必填项 X / Y」与阻塞原因条仍持续给出温和引导。
  const [attemptedSave, setAttemptedSave] = useState(false);
  const visibleErrors = attemptedSave
    ? fieldErrors
    : ({} as ReturnType<typeof validateProviderFormFields>);
  const formProgress = providerFormProgress(form);
  const modelCount = parseModelsText(form.modelsText).length;
  // P3：9 个能力域扩展草稿的前端轻校验（错误摘要与字段内提示共用；后端为权威）。
  const extensionErrors = useMemo(() => validateExtensionDraft(form.extensions), [form.extensions]);
  // P3：编辑既有供应商时读取后端 `ProviderRecord::resolve()` 回传的生效预览（新建时为 null）。
  const resolved = editingProvider?.resolved ?? null;

  // v20：提交失败错误摘要（role=alert 可聚焦；条目点击跳到对应字段）。
  // 仅在点过保存后出现；字段改对后对应条目随 visibleErrors 消失（错误持久到改对）。
  const summaryItems = useMemo(() => {
    if (!attemptedSave) return [] as Array<{ key: string; label: string; message: string; target: string }>;
    const items: Array<{ key: string; label: string; message: string; target: string }> = [];
    // v20 B4：先按 field key 收集字段错误；统一以 target|message 去重，保证相同字段/相同消息只出现一次、React key 唯一。
    const seenDedupeKeys = new Set<string>();
    const pushSummaryItem = (item: { key: string; label: string; message: string; target: string }) => {
      const dedupeKey = `${item.target}|${item.message}`;
      if (seenDedupeKeys.has(dedupeKey)) return;
      seenDedupeKeys.add(dedupeKey);
      items.push(item);
    };
    (Object.keys(PROVIDER_FIELD_LABELS) as Array<keyof typeof PROVIDER_FIELD_LABELS>)
      .filter((key) => visibleErrors[key])
      .forEach((key) => {
        pushSummaryItem({
          key: String(key),
          label: PROVIDER_FIELD_LABELS[key],
          message: visibleErrors[key] as string,
          target: PROVIDER_FIELD_FOCUS_SELECTOR[key] ?? "#pv-field-name",
        });
      });
    // P3：能力域扩展字段错误（可聚焦到对应 manifest 控件）。
    for (const [key, message] of Object.entries(extensionErrors)) {
      pushSummaryItem({
        key: `ext:${key}`,
        label: capabilityLabel(key),
        message,
        target: `[data-capability-key="${key}"]`,
      });
    }
    // 保存请求被后端拒绝（端口冲突 / 服务端校验）时，formError 作为摘要末项可恢复；
    // 空文案不 push，且与已有字段错误 message 完全相同（或同 target+message）时不重复 push。
    if (formError && !items.some((item) => item.message === formError)) {
      pushSummaryItem({
        key: "__server__",
        label: "保存失败",
        message: formError,
        target: PROVIDER_FIELD_FOCUS_SELECTOR.name,
      });
    }
    return items;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [attemptedSave, visibleErrors, formError, extensionErrors]);
  const summaryVisible = summaryItems.length > 0;
  useEffect(() => {
    if (summaryVisible) summaryRef.current?.focus();
  }, [summaryVisible]);

  const focusSummaryField = useCallback((target: string) => {
    const root = bodyRef.current?.closest(".drawer") ?? document;
    const el = root.querySelector<HTMLElement>(target);
    if (el) {
      el.focus();
      el.scrollIntoView?.({ block: "center" });
    }
  }, []);

  // footer「取消」与 V4Drawer 的 X / Esc / 遮罩走同一未保存确认路径。
  const handleFooterCancel = useCallback(() => {
    if (dirty) {
      const drawer = bodyRef.current?.closest(".drawer");
      (drawer?.querySelector<HTMLButtonElement>('button[aria-label="关闭抽屉"]') ?? null)?.click();
      return;
    }
    onClose();
  }, [dirty, onClose]);

  const handleUpdate = <K extends keyof ProviderFormValues>(key: K, value: ProviderFormValues[K]) => {
    setFeedback(null);
    onUpdate(key, value);
  };

  // ---- O5 请求头键值编辑器（行 id 仅作 React key，提交时折叠为 Record） ----
  const updateHeaderEntry = (id: string, patch: Partial<ProviderHeaderEntry>) => {
    onUpdate(
      "requestHeaders",
      form.requestHeaders.map((entry) => (entry.id === id ? { ...entry, ...patch } : entry)),
    );
  };
  const addHeaderEntry = () => {
    onUpdate("requestHeaders", [...form.requestHeaders, createHeaderEntry()]);
  };
  const removeHeaderEntry = (id: string) => {
    onUpdate(
      "requestHeaders",
      form.requestHeaders.filter((entry) => entry.id !== id),
    );
  };

  // ---- D4 协议槽位（responses/anthropic/gemini）与模型映射编辑器 ----
  const [expandedSlots, setExpandedSlots] = useState<Record<ProviderSlotKey, boolean>>({
    responses: false,
    anthropic: false,
    gemini: false,
  });
  const toggleSlot = (key: ProviderSlotKey) => {
    setExpandedSlots((prev) => ({ ...prev, [key]: !prev[key] }));
  };
  const updateSlot = (key: ProviderSlotKey, patch: Partial<ProviderSlotForm>) => {
    onUpdate("slots", { ...form.slots, [key]: { ...form.slots[key], ...patch } });
  };
  const updateMappingEntry = (id: string, patch: Partial<ProviderModelMappingEntry>) => {
    onUpdate(
      "modelMappings",
      form.modelMappings.map((entry) => (entry.id === id ? { ...entry, ...patch } : entry)),
    );
  };
  const addMappingEntry = () => {
    onUpdate("modelMappings", [...form.modelMappings, createModelMappingEntry()]);
  };
  const removeMappingEntry = (id: string) => {
    onUpdate(
      "modelMappings",
      form.modelMappings.filter((entry) => entry.id !== id),
    );
  };

  // ---- O6 图标库（桌面 Tauri 命令；webui 无 server 路由，入口整体不渲染） ----
  const [iconLibrary, setIconLibrary] = useState<CustomIconRecord[]>([]);
  const [iconLibraryLoading, setIconLibraryLoading] = useState(false);
  const [iconLibraryError, setIconLibraryError] = useState<string | null>(null);
  const [iconSaving, setIconSaving] = useState(false);
  const [iconFeedback, setIconFeedback] = useState<string | null>(null);

  const refreshIconLibrary = useCallback(async () => {
    setIconLibraryLoading(true);
    setIconLibraryError(null);
    try {
      const result = await listCustomIcons();
      setIconLibrary(Array.isArray(result.icons) ? result.icons : []);
    } catch (error) {
      setIconLibraryError(describeIconError(error, "图标库加载失败"));
    } finally {
      setIconLibraryLoading(false);
    }
  }, []);

  // 抽屉每次打开都重新挂载（ProvidersTab 条件渲染），桌面端打开即拉取图标库。
  useEffect(() => {
    if (isDesktop()) {
      void refreshIconLibrary();
    }
  }, [refreshIconLibrary]);

  const handleSaveCurrentToLibrary = async () => {
    if (!form.logoDataUrl) {
      setIconFeedback("请先上传或选择一个 Logo，再保存到图标库");
      return;
    }
    const name = form.name.trim() || "自定义图标";
    setIconSaving(true);
    setIconFeedback(null);
    try {
      const result = await upsertCustomIcon({ name, data: form.logoDataUrl });
      setIconFeedback(
        result.existed
          ? "该图标内容已在库中（按图片内容去重）"
          : result.updated
            ? "已更新图标库中的同名条目"
            : "已保存到图标库",
      );
      await refreshIconLibrary();
    } catch (error) {
      setIconFeedback(describeIconError(error, "保存到图标库失败"));
    } finally {
      setIconSaving(false);
    }
  };

  const handleSelectIcon = (icon: CustomIconRecord) => {
    handleUpdate("logoDataUrl", icon.data);
    setIconFeedback(`已选用图标「${icon.name}」，保存供应商后生效`);
  };

  const handleDeleteIcon = async (icon: CustomIconRecord) => {
    try {
      await deleteCustomIcon(icon.id);
      setIconLibrary((prev) => prev.filter((item) => item.id !== icon.id));
      setIconFeedback(`已从图标库删除「${icon.name}」（不影响已引用它的供应商）`);
    } catch (error) {
      setIconLibraryError(describeIconError(error, "删除图标失败"));
    }
  };

  const selectPreset = (presetId: string) => {
    onPresetChange(presetId);
    setOpen(false);
    setQuery("");
    if (presetId) {
      const preset = allPresets.find((item) => item.id === presetId);
      setFeedback(
        preset
          ? `已套用预设「${preset.name}」，名称、地址与协议已自动填充，仍可继续修改。`
          : "已套用预设，仍可继续修改。",
      );
    } else {
      setFeedback("已切换为自定义配置，需手动填写名称与 Base URL。");
    }
  };

  return (
    <V4Drawer
      title={editingId ? `编辑供应商 · ${form.name || ""}` : "添加供应商"}
      data-role="providers-form-drawer"
      wide
      dirty={dirty}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn" onClick={handleFooterCancel} disabled={saving || formFetching}>
            取消
          </button>
          <button
            type="button"
            className={`btn primary${saving ? " is-busy" : ""}`}
            onClick={() => {
              setAttemptedSave(true);
              void onSubmit();
            }}
            disabled={saving}
            aria-disabled={saving}
            aria-busy={saving || undefined}
          >
            <Icon name="check" size={14} />
            {saving ? "保存中…" : "保存供应商"}
          </button>
        </>
      }
    >
      <div className="stack" ref={bodyRef}>
        {summaryVisible ? (
          <div
            className="pv-error-summary"
            data-role="pv-error-summary"
            role="alert"
            tabIndex={-1}
            ref={summaryRef}
            aria-labelledby="pv-error-summary-title"
          >
            <h3 id="pv-error-summary-title">保存失败，请修正以下问题</h3>
            <ul className="pv-error-summary-list">
              {summaryItems.map((item) => (
                <li key={item.key}>
                  <button
                    type="button"
                    className="pv-error-summary-link"
                    onClick={() => focusSummaryField(item.target)}
                  >
                    <b>{item.label}</b>
                    <span>：{item.message}</span>
                  </button>
                </li>
              ))}
            </ul>
          </div>
        ) : null}
        {!editingId ? (
          <section className="pv-form-section" data-role="pv-preset-section">
            <div className="pv-section-label pv-preset-section-head">
              <span>从预设快速填充</span>
              <span className="tiny" data-role="pv-preset-count" aria-live="polite">
                匹配 {filteredPresetCount} / {allPresets.length} 条预设
              </span>
            </div>
            <Popover open={open} onOpenChange={setOpen}>
              <PopoverTrigger asChild>
                <button
                  type="button"
                  className="pv-preset-trigger"
                  aria-label="选择供应商预设"
                  aria-expanded={open}
                  onClick={() => setOpen((value) => !value)}
                >
                  <ProviderLogo
                    presetId={selectedPreset?.id}
                    name={selectedPreset?.name ?? "自定义"}
                    baseUrl={selectedPreset?.baseUrl}
                    size={26}
                  />
                  <span className="pv-preset-trigger-text">
                    <b>{selectedPreset?.name ?? "自定义（不使用预设）"}</b>
                    <span className="tiny">
                      {selectedPreset ? selectedPreset.baseUrl : "手动填写名称、Base URL 与协议"}
                    </span>
                  </span>
                  <Icon name="chevronDown" size={14} />
                </button>
              </PopoverTrigger>
              <PopoverContent className="pv-preset-pop" align="start" sideOffset={6}>
                <Command shouldFilter={false}>
                  <CommandInput
                    value={query}
                    onValueChange={setQuery}
                    placeholder="搜索预设名称 / 地址…"
                    aria-label="搜索供应商预设"
                    data-role="pv-preset-search"
                  />
                  <CommandList>
                    {filteredGroups.length === 0 ? (
                      <div className="pv-preset-empty" data-role="pv-preset-empty">
                        <div>没有匹配「{query}」的预设</div>
                        <button
                          type="button"
                          className="btn sm pv-preset-custom-btn"
                          data-role="pv-preset-custom"
                          onClick={() => selectPreset("")}
                        >
                          改为自定义供应商
                        </button>
                      </div>
                    ) : null}
                    <CommandItem value="__custom" onSelect={() => selectPreset("")}>
                      <ProviderLogo name="自定义" size={26} />
                      <span className="pv-preset-item-text">
                        <b>自定义（不使用预设）</b>
                        <span className="tiny">手动填写全部字段</span>
                      </span>
                    </CommandItem>
                    {filteredGroups.map((group) => (
                      <CommandGroup key={group.category} heading={group.label}>
                        {group.items.map((preset) => (
                          <CommandItem
                            key={preset.id}
                            value={preset.id}
                            onSelect={() => selectPreset(preset.id)}
                          >
                            <ProviderLogo
                              presetId={preset.id}
                              name={preset.name}
                              baseUrl={preset.baseUrl}
                              size={26}
                            />
                            <span className="pv-preset-item-text">
                              <b>{preset.name}</b>
                              <span className="tiny mono">{preset.baseUrl}</span>
                            </span>
                            <Chip outline>{apiFormatLabel(preset.apiFormat)}</Chip>
                          </CommandItem>
                        ))}
                      </CommandGroup>
                    ))}
                  </CommandList>
                </Command>
              </PopoverContent>
            </Popover>
            {feedback ? (
              <div className="notice ok" role="status" data-role="pv-preset-feedback">
                {feedback}
              </div>
            ) : null}
          </section>
        ) : null}

        <section className="pv-form-section">
          <div className="pv-section-label">① 基础与身份</div>
          <label className="field">
            <span>名称 *</span>
            <input
              id="pv-field-name"
              type="text"
              value={form.name}
              maxLength={40}
              placeholder="例如：DeepSeek 国内"
              onChange={(event) => handleUpdate("name", event.target.value)}
              style={formControlStyle}
              aria-label="供应商名称"
              aria-invalid={Boolean(visibleErrors.name)}
              aria-describedby={visibleErrors.name ? "pv-field-error-name" : undefined}
            />
            {visibleErrors.name ? (
              <span className="pv-field-error" id="pv-field-error-name" role="alert">{visibleErrors.name}</span>
            ) : null}
          </label>

          <label className="field">
            <span>Base URL *</span>
            <input
              id="pv-field-base-url"
              type="text"
              value={form.baseUrl}
              placeholder="https://api.example.com/v1"
              onChange={(event) => handleUpdate("baseUrl", event.target.value)}
              style={formControlStyle}
              aria-label="Base URL"
              aria-invalid={Boolean(visibleErrors.baseUrl)}
              aria-describedby={visibleErrors.baseUrl ? "pv-field-error-base-url" : undefined}
            />
            {visibleErrors.baseUrl ? (
              <span className="pv-field-error" id="pv-field-error-base-url" role="alert">{visibleErrors.baseUrl}</span>
            ) : null}
          </label>

          <label className="field">
            <span>API Key{editingId ? "（留空表示不修改）" : ""}</span>
            <input
              type="password"
              value={form.apiKey}
              autoComplete="off"
              placeholder={editingId ? "留空保持原密钥" : "sk-...（本机免 Key 可留空）"}
              onChange={(event) => handleUpdate("apiKey", event.target.value)}
              style={formControlStyle}
              aria-label="API Key"
            />
          </label>

          <label className="field">
            <span>协议格式</span>
            <select
              value={form.apiFormat}
              onChange={(event) => handleUpdate("apiFormat", event.target.value)}
              style={formControlStyle}
              aria-label="协议格式"
            >
              {API_FORMAT_OPTIONS.map((option) => (
                <option key={option.value} value={option.value}>
                  {option.label}
                </option>
              ))}
            </select>
          </label>

          <label className="field">
            <span>Key 池路由策略</span>
            <div style={{ display: "flex", gap: 8, flexWrap: "wrap", alignItems: "center" }}>
              <select
                value={
                  form.routing !== "" && !PROVIDER_BUILTIN_ROUTINGS.includes(form.routing)
                    ? "__custom__"
                    : form.routing
                }
                onChange={(event) => {
                  if (event.target.value === "__custom__") {
                    const isCustom = form.routing !== ""
                      && !PROVIDER_BUILTIN_ROUTINGS.includes(form.routing);
                    handleUpdate("routing", isCustom ? form.routing : "");
                  } else {
                    handleUpdate("routing", event.target.value);
                  }
                }}
                style={formControlStyle}
                aria-label="Key 池路由策略"
                data-role="provider-routing-select"
              >
                {PROVIDER_ROUTING_OPTIONS.map((option) => (
                  <option key={option.value || "__default"} value={option.value}>
                    {option.label}
                  </option>
                ))}
                <option value="__custom__">自定义策略名…</option>
              </select>
              <input
                data-role="provider-routing-custom"
                placeholder="自定义策略名（小写字母/数字/连字符）"
                disabled={
                  form.routing === "" || PROVIDER_BUILTIN_ROUTINGS.includes(form.routing)
                }
                value={form.routing}
                onChange={(event) => handleUpdate("routing", event.target.value.trim().toLowerCase())}
                style={formControlStyle}
                aria-label="自定义策略名"
              />
            </div>
            <span className="tiny">内置策略直接选择；自定义名规则：小写字母 / 数字开头，可含连字符，长度 ≤32；留「默认」沿用权重轮转。</span>
          </label>

          {/* O6 自定义 Logo：纯前端压缩为 96×96 PNG data URL，随保存载荷写入台账。 */}
          <div className="field" data-role="pv-logo-field">
            <span>自定义 Logo（可选）</span>
            <div style={{ display: "flex", alignItems: "center", gap: 12, flexWrap: "wrap" }}>
              <ProviderLogo
                name={form.name || "自定义"}
                presetId={form.presetId}
                baseUrl={form.baseUrl}
                logoDataUrl={form.logoDataUrl || null}
                size={44}
              />
              <div style={{ display: "flex", flexDirection: "column", gap: 6, minWidth: 220 }}>
                <div style={{ display: "flex", gap: 8 }}>
                  <button
                    type="button"
                    className="btn sm"
                    onClick={() => logoInputRef.current?.click()}
                    disabled={logoUploading}
                    data-role="pv-logo-upload-button"
                  >
                    <Icon name="upload" size={13} />
                    {logoUploading ? "处理中…" : "上传 Logo"}
                  </button>
                  {form.logoDataUrl ? (
                    <button
                      type="button"
                      className="btn sm"
                      onClick={() => {
                        handleUpdate("logoDataUrl", "");
                        setLogoError(null);
                      }}
                      data-role="pv-logo-clear-button"
                    >
                      <Icon name="trash" size={13} />
                      清除
                    </button>
                  ) : null}
                </div>
                <span className="tiny">PNG / JPEG / WebP，自动压缩为 96×96 PNG（≤64KB）；留空使用品牌瓦片。</span>
                {logoError ? (
                  <span className="pv-field-error" role="alert" data-role="pv-logo-error">
                    {logoError}
                  </span>
                ) : null}
              </div>
              <input
                ref={logoInputRef}
                type="file"
                accept={LOGO_ACCEPT}
                style={{ display: "none" }}
                onChange={(event) => void handleLogoFile(event)}
                data-role="pv-logo-file-input"
                aria-label="上传供应商 Logo"
              />
            </div>

            {/* O6 图标库最小形态：列表 / 保存当前 Logo / 选用 / 删除；仅桌面端（Tauri 命令）。 */}
            {isDesktop() ? (
              <div className="field" data-role="pv-icon-library" style={{ marginTop: 10 }}>
                <span>我的图标库（桌面端，可选）</span>
                <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                  <button
                    type="button"
                    className="btn sm"
                    onClick={() => void handleSaveCurrentToLibrary()}
                    disabled={iconSaving || !form.logoDataUrl}
                    data-role="pv-icon-save-button"
                  >
                    <Icon name="check" size={13} />
                    {iconSaving ? "保存中…" : "保存当前 Logo 到图标库"}
                  </button>
                  <button
                    type="button"
                    className="btn sm"
                    onClick={() => void refreshIconLibrary()}
                    disabled={iconLibraryLoading}
                    data-role="pv-icon-refresh-button"
                  >
                    <Icon name="refresh" size={13} />
                    刷新
                  </button>
                  {iconLibraryLoading ? <span className="tiny">加载中…</span> : null}
                </div>
                {iconLibraryError ? (
                  <span className="pv-field-error" role="alert" data-role="pv-icon-library-error">
                    {iconLibraryError}
                  </span>
                ) : null}
                {iconFeedback ? (
                  <span className="tiny" role="status" data-role="pv-icon-feedback">
                    {iconFeedback}
                  </span>
                ) : null}
                {iconLibrary.length > 0 ? (
                  <div
                    data-role="pv-icon-grid"
                    style={{
                      display: "grid",
                      gridTemplateColumns: "repeat(auto-fill, minmax(72px, 1fr))",
                      gap: 8,
                      marginTop: 8,
                    }}
                  >
                    {iconLibrary.map((icon) => (
                      <div
                        key={icon.id}
                        data-role="pv-icon-item"
                        data-icon-id={icon.id}
                        style={{
                          display: "flex",
                          flexDirection: "column",
                          alignItems: "center",
                          gap: 4,
                          padding: 6,
                          borderRadius: 8,
                          border: "1px solid var(--border)",
                          background: "var(--card-2)",
                        }}
                      >
                        <button
                          type="button"
                          onClick={() => handleSelectIcon(icon)}
                          title={`选用「${icon.name}」`}
                          aria-label={`选用图标 ${icon.name}`}
                          data-role="pv-icon-select-button"
                          style={{ border: "none", background: "transparent", padding: 0, cursor: "pointer" }}
                        >
                          <img
                            src={icon.data}
                            alt={icon.name}
                            width={40}
                            height={40}
                            style={{ borderRadius: 8, objectFit: "cover", display: "block" }}
                          />
                        </button>
                        <span
                          className="tiny"
                          style={{
                            maxWidth: 64,
                            overflow: "hidden",
                            textOverflow: "ellipsis",
                            whiteSpace: "nowrap",
                          }}
                          title={icon.name}
                        >
                          {icon.name}
                        </span>
                        <button
                          type="button"
                          className="btn sm"
                          onClick={() => void handleDeleteIcon(icon)}
                          aria-label={`删除图标 ${icon.name}`}
                          data-role="pv-icon-delete-button"
                        >
                          <Icon name="trash" size={12} />
                          删除
                        </button>
                      </div>
                    ))}
                  </div>
                ) : (
                  !iconLibraryLoading && (
                    <span className="tiny">
                      图标库为空：先在上方上传 Logo，再点「保存当前 Logo 到图标库」；选用后随供应商保存。
                    </span>
                  )
                )}
              </div>
            ) : null}
          </div>
          {/* P3 ① 基础与身份：meta.*（manifest 驱动；仅展示/改名链元数据）。 */}
          <ProviderCapabilityFields
            group="identity"
            ext={form.extensions}
            onChange={(next) => handleUpdate("extensions", next)}
            editing={Boolean(editingId)}
            errors={attemptedSave ? extensionErrors : undefined}
          />
          {editingId ? <ResolvedPreview title="生效预览 · 身份与改名链" lines={resolvedIdentityPreview(resolved)} /> : null}
        </section>

        <section className="pv-form-section">
          <div className="pv-section-label">② 模型与目录</div>
          <div>
            <div className="tiny" style={{ fontWeight: 600, marginBottom: 5 }}>
              模型列表（每行一个，或用逗号分隔）
            </div>
            <textarea
              value={form.modelsText}
              rows={5}
              placeholder={"deepseek-chat\ndeepseek-reasoner"}
              onChange={(event) => handleUpdate("modelsText", event.target.value)}
              style={{
                ...formControlStyle,
                height: "auto",
                padding: "8px 10px",
                resize: "vertical",
                fontFamily: "var(--mono, ui-monospace, monospace)",
                lineHeight: 1.6,
              }}
              aria-label="模型列表"
            />
            <div style={{ marginTop: 6, display: "flex", gap: 8, alignItems: "center", flexWrap: "wrap" }}>
              <button
                type="button"
                className={`btn sm${formFetching ? " is-busy" : ""}`}
                onClick={() => void onFetchModels()}
                disabled={formFetching || !form.baseUrl.trim()}
                aria-busy={formFetching || undefined}
              >
                <Icon name="layers" size={13} />
                {formFetching ? "抓取中…" : "从上游抓取模型"}
              </button>
              <span className="tiny">已解析 {modelCount} 个模型</span>
            </div>
          </div>

          {/* O5 显式模型列表 URL：留空按 Base URL 推导；填写后仅用该地址拉取模型。 */}
          <label className="field">
            <span>模型列表 URL（可选，覆盖自动推导）</span>
            <input
              id="pv-field-models-url"
              type="text"
              value={form.modelsUrlText}
              placeholder="https://api.example.com/v1/models"
              onChange={(event) => handleUpdate("modelsUrlText", event.target.value)}
              style={formControlStyle}
              aria-label="模型列表 URL"
              aria-invalid={Boolean(visibleErrors.modelsUrl)}
              aria-describedby={visibleErrors.modelsUrl ? "pv-field-error-models-url" : undefined}
              data-role="provider-models-url-input"
            />
            {visibleErrors.modelsUrl ? (
              <span className="pv-field-error" id="pv-field-error-models-url" role="alert">{visibleErrors.modelsUrl}</span>
            ) : (
              <span className="tiny">留空则按 Base URL 自动推导模型列表地址；填写后「从上游抓取模型」仅使用该 URL。</span>
            )}
          </label>

          <label className="field">
            <span>独立端口（可选，1024–65535）</span>
            <input
              id="pv-field-dedicated-port"
              type="number"
              min={1024}
              max={65535}
              step={1}
              value={form.dedicatedPortText}
              placeholder="留空表示不启用独立端口"
              onChange={(event) => handleUpdate("dedicatedPortText", event.target.value)}
              style={formControlStyle}
              aria-label="独立端口"
              aria-invalid={Boolean(visibleErrors.dedicatedPort)}
              aria-describedby={visibleErrors.dedicatedPort ? "pv-field-error-dedicated-port" : undefined}
              data-role="provider-dedicated-port-input"
            />
            {visibleErrors.dedicatedPort ? (
              <span className="pv-field-error" id="pv-field-error-dedicated-port" role="alert">{visibleErrors.dedicatedPort}</span>
            ) : (
              <span className="tiny">仅桌面端运行时监听该端口；留空提交 null 关闭，冲突端口会被后端拒绝。</span>
            )}
          </label>
          {/* P3 ② 模型与目录：catalog.*（显式清单 / 白名单 / 隐藏 / 下架 / 别名 / 上下文 / 价格倍率）。 */}
          <ProviderCapabilityFields
            group="catalog"
            ext={form.extensions}
            onChange={(next) => handleUpdate("extensions", next)}
            editing={Boolean(editingId)}
            errors={attemptedSave ? extensionErrors : undefined}
          />
          {editingId ? <ResolvedPreview title="生效预览 · 模型目录" lines={resolvedCatalogPreview(resolved)} /> : null}
        </section>

        {/* D4 协议槽位 / 供应商代理 / 模型目录过滤与映射（core 权威校验；槽位端点真实参与测试/拉取/流检查）。 */}
        <section className="pv-form-section" data-role="pv-slots-section">
          <div className="pv-section-label">③ 密钥与代理</div>

          <div
            className="field"
            data-role="pv-protocol-slots"
            aria-invalid={Boolean(visibleErrors.slots)}
            aria-describedby={visibleErrors.slots ? "pv-field-error-slots" : undefined}
          >
            <span>多协议端点（Chat Completions 已在上方主表单；其余协议可分别配置）</span>
            <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
              {PROVIDER_SLOT_KEYS.map(({ key, label, hint }) => {
                const slot = form.slots[key];
                const filled = Boolean(
                  slot.baseUrl.trim() || slot.modelsUrl.trim() || slot.apiKey.trim(),
                );
                const expanded = expandedSlots[key];
                return (
                  <div
                    key={key}
                    data-role={`pv-slot-${key}`}
                    style={{ border: "1px solid var(--border)", borderRadius: 8, padding: "8px 10px" }}
                  >
                    <button
                      type="button"
                      onClick={() => toggleSlot(key)}
                      aria-expanded={expanded}
                      data-role={`pv-slot-${key}-toggle`}
                      style={{
                        width: "100%",
                        display: "flex",
                        alignItems: "center",
                        justifyContent: "space-between",
                        gap: 8,
                        background: "transparent",
                        border: "none",
                        padding: 0,
                        cursor: "pointer",
                        color: "var(--foreground)",
                        textAlign: "left",
                      }}
                    >
                      <span style={{ display: "flex", flexDirection: "column", gap: 2 }}>
                        <b style={{ fontSize: 12.4 }}>{label}</b>
                        <span className="tiny">{hint}</span>
                      </span>
                      <span style={{ display: "flex", gap: 8, alignItems: "center", flexShrink: 0 }}>
                        {filled ? <Chip outline>已配置</Chip> : null}
                        <span
                          style={{
                            display: "inline-flex",
                            transform: expanded ? "rotate(180deg)" : "none",
                            transition: "transform .15s",
                          }}
                        >
                          <Icon name="chevronDown" size={14} />
                        </span>
                      </span>
                    </button>
                    {expanded ? (
                      <div style={{ display: "flex", flexDirection: "column", gap: 6, marginTop: 8 }}>
                        <input
                          type="text"
                          value={slot.baseUrl}
                          placeholder="协议 Base URL，如 https://api.anthropic.com"
                          onChange={(event) => updateSlot(key, { baseUrl: event.target.value })}
                          style={formControlStyle}
                          aria-label={`${label} Base URL`}
                          data-role={`pv-slot-${key}-base-url`}
                        />
                        <input
                          type="text"
                          value={slot.modelsUrl}
                          placeholder="可选：该协议模型列表端点（留空按 Base URL 推导）"
                          onChange={(event) => updateSlot(key, { modelsUrl: event.target.value })}
                          style={formControlStyle}
                          aria-label={`${label} 模型列表 URL`}
                          data-role={`pv-slot-${key}-models-url`}
                        />
                        <input
                          type="password"
                          value={slot.apiKey}
                          autoComplete="off"
                          placeholder="可选：该协议独立 API Key（留空复用主 API Key）"
                          onChange={(event) => updateSlot(key, { apiKey: event.target.value })}
                          style={formControlStyle}
                          aria-label={`${label} API Key`}
                          data-role={`pv-slot-${key}-api-key`}
                        />
                      </div>
                    ) : null}
                  </div>
                );
              })}
            </div>
            {visibleErrors.slots ? (
              <span className="pv-field-error" id="pv-field-error-slots" role="alert">{visibleErrors.slots}</span>
            ) : (
              <span className="tiny">
                主表单选择对应协议格式后，「测试连接 / 抓取模型 / 流检查」会优先使用该槽位的端点与 Key；槽位仅保存配置，不改变主协议默认值。
              </span>
            )}
          </div>

          <label className="field">
            <span>供应商代理（可选）</span>
            <input
              id="pv-field-proxy-url"
              type="text"
              value={form.proxyUrl}
              placeholder="http://127.0.0.1:7890、socks5://127.0.0.1:1080 或 socks5h://127.0.0.1:1080"
              onChange={(event) => handleUpdate("proxyUrl", event.target.value)}
              style={formControlStyle}
              aria-label="供应商代理地址"
              aria-invalid={Boolean(visibleErrors.proxyUrl)}
              aria-describedby={visibleErrors.proxyUrl ? "pv-field-error-proxy-url" : undefined}
              data-role="pv-proxy-url-input"
            />
            {visibleErrors.proxyUrl ? (
              <span className="pv-field-error" id="pv-field-error-proxy-url" role="alert">{visibleErrors.proxyUrl}</span>
            ) : (
              <span className="tiny">
                仅作用于模型拉取 / 连通测试 / SSE 流检查；留空直连。单模型代理由统一网关转发执行，当前版本未在表单开放，避免保存后不生效。
              </span>
            )}
          </label>

          <div
            className="field"
            data-role="pv-model-filters"
            aria-invalid={Boolean(visibleErrors.modelFilters)}
            aria-describedby={visibleErrors.modelFilters ? "pv-field-error-model-filters" : undefined}
          >
            <span>模型目录过滤与映射（可选）</span>
            <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 8 }}>
              <textarea
                value={form.modelIncludeText}
                rows={3}
                placeholder={"白名单 include，每行一个通配：\ngpt-*\ndeepseek-*"}
                onChange={(event) => handleUpdate("modelIncludeText", event.target.value)}
                style={{ ...formControlStyle, height: "auto", padding: "8px 10px", resize: "vertical", fontFamily: "var(--mono, ui-monospace, monospace)", lineHeight: 1.6 }}
                aria-label="模型白名单通配"
                data-role="pv-model-include-input"
              />
              <textarea
                value={form.modelExcludeText}
                rows={3}
                placeholder={"黑名单 exclude，每行一个通配：\n*-mini\nimg-*"}
                onChange={(event) => handleUpdate("modelExcludeText", event.target.value)}
                style={{ ...formControlStyle, height: "auto", padding: "8px 10px", resize: "vertical", fontFamily: "var(--mono, ui-monospace, monospace)", lineHeight: 1.6 }}
                aria-label="模型黑名单通配"
                data-role="pv-model-exclude-input"
              />
            </div>
            <span className="tiny">
              白名单非空时模型须命中至少一条；黑名单命中即剔除；支持 `*` 与 `?` 通配，大小写不敏感。
            </span>
            <div style={{ display: "flex", flexDirection: "column", gap: 6, marginTop: 6 }}>
              {form.modelMappings.map((entry) => (
                <div
                  key={entry.id}
                  data-role="pv-model-mapping-row"
                  style={{ display: "flex", gap: 8, alignItems: "center" }}
                >
                  <input
                    type="text"
                    value={entry.from}
                    placeholder="上游模型 id，如 deepseek-chat"
                    aria-label="映射源模型 id"
                    onChange={(event) => updateMappingEntry(entry.id, { from: event.target.value })}
                    style={{ ...formControlStyle, flex: "1 1 40%" }}
                  />
                  <Icon name="arrowRight" size={13} />
                  <input
                    type="text"
                    value={entry.to}
                    placeholder="展示 / 别名 id，如 ds-chat"
                    aria-label="映射目标模型 id"
                    onChange={(event) => updateMappingEntry(entry.id, { to: event.target.value })}
                    style={{ ...formControlStyle, flex: "1 1 40%" }}
                  />
                  <button
                    type="button"
                    className="btn sm"
                    onClick={() => removeMappingEntry(entry.id)}
                    aria-label="删除该模型映射"
                    data-role="pv-model-mapping-remove-button"
                  >
                    <Icon name="trash" size={13} />
                  </button>
                </div>
              ))}
              <div>
                <button
                  type="button"
                  className="btn sm"
                  onClick={addMappingEntry}
                  data-role="pv-add-mapping-button"
                >
                  <Icon name="plus" size={13} />
                  添加模型映射
                </button>
              </div>
            </div>
            {visibleErrors.modelFilters ? (
              <span className="pv-field-error" id="pv-field-error-model-filters" role="alert">{visibleErrors.modelFilters}</span>
            ) : (
              <span className="tiny">映射在「从上游抓取模型」后应用；空行保存时自动丢弃。</span>
            )}
          </div>

          {/* P3 ③ 密钥与代理：keys[] 多 Key 池（原地扩字段）+ transport.* + 生效预览。 */}
          <ProviderKeysEditor
            keys={form.keys}
            editing={Boolean(editingId)}
            onChange={(next) => handleUpdate("keys", next)}
          />
          <ProviderCapabilityFields
            group="keys"
            ext={form.extensions}
            onChange={(next) => handleUpdate("extensions", next)}
            editing={Boolean(editingId)}
            errors={attemptedSave ? extensionErrors : undefined}
          />
          {editingId ? <ResolvedPreview title="生效预览 · 密钥池与传输" lines={resolvedKeysPreview(resolved)} /> : null}
        </section>

        {/* P3 ④ 账号池：accountPool.*（引用哪个 Agent 的账号池、作用域/账号筛选、封顶、自动切换）。 */}
        <section className="pv-form-section" data-role="pv-account-pool-section">
          <div className="pv-section-label">④ 账号池（可选）</div>
          <ProviderCapabilityFields
            group="accountPool"
            ext={form.extensions}
            onChange={(next) => handleUpdate("extensions", next)}
            editing={Boolean(editingId)}
            errors={attemptedSave ? extensionErrors : undefined}
          />
        </section>

        {/* O5 高级请求 + P3 ⑤ 路由·限额·额度·请求·定价：UA / 请求头 / 非聊天开关 + failover/limits/quota/pricing/request 扩展字段。 */}
        <section className="pv-form-section" data-role="pv-request-section">
          <div className="pv-section-label">⑤ 路由 · 限额 · 额度 · 请求 · 定价（可选）</div>

          <label className="field">
            <span>User-Agent</span>
            <input
              id="pv-field-user-agent"
              type="text"
              value={form.userAgent}
              maxLength={512}
              placeholder="留空使用内置默认 UA"
              onChange={(event) => handleUpdate("userAgent", event.target.value)}
              style={formControlStyle}
              aria-label="User-Agent"
              aria-invalid={Boolean(visibleErrors.userAgent)}
              aria-describedby={visibleErrors.userAgent ? "pv-field-error-user-agent" : undefined}
              data-role="provider-user-agent-input"
            />
            {visibleErrors.userAgent ? (
              <span className="pv-field-error" id="pv-field-error-user-agent" role="alert">{visibleErrors.userAgent}</span>
            ) : (
              <span className="tiny">自定义上游请求的 User-Agent；留空提交 null 恢复内置默认。</span>
            )}
          </label>

          <div
            className="field"
            data-role="provider-request-headers"
            aria-invalid={Boolean(visibleErrors.requestHeaders)}
            aria-describedby={visibleErrors.requestHeaders ? "pv-field-error-request-headers" : undefined}
          >
            <span>自定义请求头</span>
            <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
              {form.requestHeaders.map((entry) => (
                <div
                  key={entry.id}
                  data-role="provider-header-row"
                  style={{ display: "flex", gap: 8, alignItems: "center" }}
                >
                  <input
                    type="text"
                    value={entry.name}
                    placeholder="Header-Name"
                    aria-label="请求头名称"
                    onChange={(event) => updateHeaderEntry(entry.id, { name: event.target.value })}
                    style={{ ...formControlStyle, flex: "0 0 38%" }}
                  />
                  <input
                    type="text"
                    value={entry.value}
                    placeholder="Header 值"
                    aria-label="请求头值"
                    onChange={(event) => updateHeaderEntry(entry.id, { value: event.target.value })}
                    style={{ ...formControlStyle, flex: 1 }}
                  />
                  <button
                    type="button"
                    className="btn sm"
                    onClick={() => removeHeaderEntry(entry.id)}
                    aria-label="删除该请求头"
                    data-role="provider-header-remove-button"
                  >
                    <Icon name="trash" size={13} />
                  </button>
                </div>
              ))}
              <div>
                <button
                  type="button"
                  className="btn sm"
                  onClick={addHeaderEntry}
                  data-role="provider-add-header-button"
                >
                  <Icon name="plus" size={13} />
                  添加请求头
                </button>
              </div>
              {visibleErrors.requestHeaders ? (
                <span className="pv-field-error" id="pv-field-error-request-headers" role="alert">{visibleErrors.requestHeaders}</span>
              ) : (
                <span className="tiny">
                  最多 64 条；名称为合法 HTTP 头名（≤256 字节），值 ≤16KB，不可重复；空行保存时自动丢弃。
                </span>
              )}
            </div>
          </div>

          <div
            data-role="provider-include-non-chat-toggle"
            style={{ display: "flex", flexDirection: "row", alignItems: "center", gap: 8 }}
          >
            <Toggle
              checked={form.includeNonChatModels}
              onChange={(next) => handleUpdate("includeNonChatModels", next)}
              label="抓取模型时保留非聊天模型"
            />
            <span className="tiny">
              开启后保留图片生成 / 视频 / 向量嵌入等模型；默认关闭，抓取时仅保留聊天模型。
            </span>
          </div>

          {/* P3 ⑤ 路由·限额·额度·请求·定价：failover / limits / quota / pricing / request.*（manifest 驱动）+ 生效预览。 */}
          <ProviderCapabilityFields
            group="routing"
            ext={form.extensions}
            onChange={(next) => handleUpdate("extensions", next)}
            editing={Boolean(editingId)}
            errors={attemptedSave ? extensionErrors : undefined}
          />
          {editingId ? <ResolvedPreview title="生效预览 · 路由与限额" lines={resolvedRoutingPreview(resolved)} /> : null}
          {/* 波次八 P5 B7：quota.* 字段的**执行**面板（预算状态 / 用量 / 余额探测 / 刷新模型 / 签到 / 预热）。 */}
          {editingId ? <ProviderQuotaPanel providerId={editingId} /> : null}
        </section>

        <section className="pv-form-section">
          <div className="pv-section-label">其他</div>
          <label className="field">
            <span>备注</span>
            <input
              type="text"
              value={form.notes}
              placeholder="可选，例如：主力 / 备用"
              onChange={(event) => handleUpdate("notes", event.target.value)}
              style={formControlStyle}
              aria-label="备注"
            />
          </label>

          <label className="field" style={{ flexDirection: "row", alignItems: "center", gap: 8 }}>
            <Toggle
              checked={form.enabled}
              onChange={(next) => handleUpdate("enabled", next)}
              label="启用该供应商"
            />
            <span className="tiny">保存后立即启用；停用后不参与 Agent 绑定与网关转发。</span>
          </label>
        </section>

        {formError ? (
          <div className="notice warn" role="alert">
            {formError}
          </div>
        ) : null}

        {/* v19 P2：必填进度 + 可见阻塞原因（无阻塞不渲染原因条）。 */}
        <div className="pv-form-progress" data-role="pv-form-progress" aria-live="polite">
          必填项 {formProgress.filled} / {formProgress.total} 已填完
        </div>
        {formProgress.blockedLabels.length > 0 ? (
          <div className="pv-form-block-reason" data-role="pv-form-block-reason" role="alert">
            保存被阻塞：{formProgress.blockedLabels.join("、")}
          </div>
        ) : null}
      </div>
    </V4Drawer>
  );
}
