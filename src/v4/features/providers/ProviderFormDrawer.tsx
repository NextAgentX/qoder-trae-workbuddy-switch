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
} from "@/lib/api/providers";
import { Chip, Icon, Toggle, V4Drawer } from "../../ui";
import {
  API_FORMAT_OPTIONS,
  apiFormatLabel,
  createHeaderEntry,
  extractProviderErrorCode,
  parseModelsText,
  validateProviderFormFields,
  type PresetGroup,
  type ProviderFormValues,
  type ProviderHeaderEntry,
} from "./providers-logic";
import { ProviderLogo } from "./providers-logos";
import {
  fileToLogoDataUrl,
  LOGO_ACCEPT,
  validateLogoFile,
} from "./providers-logo-upload";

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

interface ProviderFormDrawerProps {
  editingId: string | null;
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

  const fieldErrors = validateProviderFormFields(form);
  const modelCount = parseModelsText(form.modelsText).length;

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
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn" onClick={onClose} disabled={saving || formFetching}>
            取消
          </button>
          <button
            type="button"
            className="btn primary"
            onClick={() => void onSubmit()}
            disabled={saving || formFetching}
          >
            <Icon name="check" size={14} />
            {saving ? "保存中…" : "保存"}
          </button>
        </>
      }
    >
      <div className="stack">
        {!editingId ? (
          <section className="pv-form-section" data-role="pv-preset-section">
            <div className="pv-section-label">从预设快速填充</div>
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
                  />
                  <CommandList>
                    {filteredGroups.length === 0 ? (
                      <div className="pv-preset-empty" role="presentation">
                        没有匹配「{query}」的预设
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
          <div className="pv-section-label">基础信息</div>
          <label className="field">
            <span>名称 *</span>
            <input
              type="text"
              value={form.name}
              maxLength={40}
              placeholder="例如：DeepSeek 国内"
              onChange={(event) => handleUpdate("name", event.target.value)}
              style={formControlStyle}
              aria-label="供应商名称"
              aria-invalid={Boolean(fieldErrors.name)}
            />
            {fieldErrors.name ? (
              <span className="pv-field-error" role="alert">{fieldErrors.name}</span>
            ) : null}
          </label>

          <label className="field">
            <span>Base URL *</span>
            <input
              type="text"
              value={form.baseUrl}
              placeholder="https://api.example.com/v1"
              onChange={(event) => handleUpdate("baseUrl", event.target.value)}
              style={formControlStyle}
              aria-label="Base URL"
              aria-invalid={Boolean(fieldErrors.baseUrl)}
            />
            {fieldErrors.baseUrl ? (
              <span className="pv-field-error" role="alert">{fieldErrors.baseUrl}</span>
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
        </section>

        <section className="pv-form-section">
          <div className="pv-section-label">模型与端口</div>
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
                className="btn sm"
                onClick={() => void onFetchModels()}
                disabled={formFetching || !form.baseUrl.trim()}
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
              type="text"
              value={form.modelsUrlText}
              placeholder="https://api.example.com/v1/models"
              onChange={(event) => handleUpdate("modelsUrlText", event.target.value)}
              style={formControlStyle}
              aria-label="模型列表 URL"
              aria-invalid={Boolean(fieldErrors.modelsUrl)}
              data-role="provider-models-url-input"
            />
            {fieldErrors.modelsUrl ? (
              <span className="pv-field-error" role="alert">{fieldErrors.modelsUrl}</span>
            ) : (
              <span className="tiny">留空则按 Base URL 自动推导模型列表地址；填写后「从上游抓取模型」仅使用该 URL。</span>
            )}
          </label>

          <label className="field">
            <span>独立端口（可选，1024–65535）</span>
            <input
              type="number"
              min={1024}
              max={65535}
              step={1}
              value={form.dedicatedPortText}
              placeholder="留空表示不启用独立端口"
              onChange={(event) => handleUpdate("dedicatedPortText", event.target.value)}
              style={formControlStyle}
              aria-label="独立端口"
              aria-invalid={Boolean(fieldErrors.dedicatedPort)}
              data-role="provider-dedicated-port-input"
            />
            {fieldErrors.dedicatedPort ? (
              <span className="pv-field-error" role="alert">{fieldErrors.dedicatedPort}</span>
            ) : (
              <span className="tiny">仅桌面端运行时监听该端口；留空提交 null 关闭，冲突端口会被后端拒绝。</span>
            )}
          </label>
        </section>

        {/* O5 高级请求：自定义 UA / 请求头键值编辑器 / 非聊天模型保留开关（前端同口径预检，core 权威校验）。 */}
        <section className="pv-form-section" data-role="pv-request-section">
          <div className="pv-section-label">高级请求（可选）</div>

          <label className="field">
            <span>User-Agent</span>
            <input
              type="text"
              value={form.userAgent}
              maxLength={512}
              placeholder="留空使用内置默认 UA"
              onChange={(event) => handleUpdate("userAgent", event.target.value)}
              style={formControlStyle}
              aria-label="User-Agent"
              aria-invalid={Boolean(fieldErrors.userAgent)}
              data-role="provider-user-agent-input"
            />
            {fieldErrors.userAgent ? (
              <span className="pv-field-error" role="alert">{fieldErrors.userAgent}</span>
            ) : (
              <span className="tiny">自定义上游请求的 User-Agent；留空提交 null 恢复内置默认。</span>
            )}
          </label>

          <div className="field" data-role="provider-request-headers">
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
              {fieldErrors.requestHeaders ? (
                <span className="pv-field-error" role="alert">{fieldErrors.requestHeaders}</span>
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
      </div>
    </V4Drawer>
  );
}
