// §C 供应商新增 / 编辑抽屉：可搜索、带品牌 logo 与分组 / 协议徽章的预设选择器；
// 表单分区、字段就地校验、焦点 / Esc / 键盘可达（焦点陷阱由 V4Drawer 承担）。
import { useMemo, useRef, useState, type ChangeEvent, type CSSProperties } from "react";

import {
  Command,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
} from "@/components/ui/command";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { Chip, Icon, Toggle, V4Drawer } from "../../ui";
import {
  API_FORMAT_OPTIONS,
  apiFormatLabel,
  parseModelsText,
  validateProviderFormFields,
  type PresetGroup,
  type ProviderFormValues,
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
