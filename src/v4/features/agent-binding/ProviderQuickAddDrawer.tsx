// v20 W1④：绑定抽屉内「＋ 添加供应商…」的嵌套新增抽屉。
// 独立维护一份 ProviderFormValues 草稿（不触碰 useProvidersTab 的列表 / 表单状态），
// 复用 providers 特性的 ProviderFormDrawer；保存成功后把新供应商 id 回传父级，
// 由绑定 hook 静默刷新供应商列表并自动选中，绑定表单已填的目标 / 模型草稿保留。
import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";

import { asError } from "@/lib/api/client";
import {
  fetchGatewayProviderModels,
  listGatewayProviders,
  saveGatewayProvider,
} from "@/lib/api/providers";
import { ProviderFormDrawer } from "../providers/ProviderFormDrawer";
import {
  buildModelFiltersPayload,
  buildSavePayload,
  emptyForm,
  groupPresetsByCategory,
  modelsToText,
  normalizeBaseUrl,
  presetToForm,
  validateProviderForm,
  type PresetGroup,
  type ProviderFormValues,
} from "../providers/providers-logic";

interface ProviderQuickAddDrawerProps {
  onClose: () => void;
  /** 保存成功：回传新供应商 id（父级负责刷新列表 + 自动选中）。 */
  onSaved: (providerId: string) => void;
}

export function ProviderQuickAddDrawer({ onClose, onSaved }: ProviderQuickAddDrawerProps) {
  const [form, setForm] = useState<ProviderFormValues>(() => emptyForm());
  const [formError, setFormError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [formFetching, setFormFetching] = useState(false);
  const [presetGroups, setPresetGroups] = useState<PresetGroup[]>([]);

  // 预设仅用于快速填充；失败不阻塞自定义新增。
  useEffect(() => {
    let cancelled = false;
    void listGatewayProviders()
      .then((result) => {
        if (!cancelled) setPresetGroups(groupPresetsByCategory(result.presets ?? []));
      })
      .catch(() => {
        if (!cancelled) setPresetGroups([]);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const handleUpdate = useCallback(<K extends keyof ProviderFormValues>(key: K, value: ProviderFormValues[K]) => {
    setForm((prev) => ({ ...prev, [key]: value }));
    setFormError(null);
  }, []);

  const handlePresetChange = useCallback(
    (presetId: string) => {
      setFormError(null);
      if (!presetId) {
        setForm((prev) => ({ ...prev, presetId: "" }));
        return;
      }
      const preset = presetGroups.flatMap((group) => group.items).find((item) => item.id === presetId);
      if (preset) setForm(presetToForm(preset));
    },
    [presetGroups],
  );

  const handleFetchModels = useCallback(async () => {
    if (formFetching) return;
    const baseUrl = normalizeBaseUrl(form.baseUrl);
    if (!baseUrl) {
      setFormError("请先填写 Base URL 再抓取模型");
      return;
    }
    setFormFetching(true);
    setFormError(null);
    try {
      const result = await fetchGatewayProviderModels({
        baseUrl,
        apiFormat: form.apiFormat,
        apiKey: form.apiKey,
        modelsUrl: form.modelsUrlText.trim() || undefined,
        slots: form.slots,
        proxyUrl: form.proxyUrl.trim() || undefined,
        modelFilters: buildModelFiltersPayload(form) ?? undefined,
      });
      if (!result.ok) {
        setFormError(result.message ?? "抓取模型失败");
        return;
      }
      if (result.models.length === 0) {
        setFormError(result.message ?? "未从上游解析到模型列表");
        return;
      }
      setForm((prev) => ({ ...prev, modelsText: modelsToText(result.models) }));
      toast.success(`已抓取 ${result.models.length} 个模型，确认后保存`);
    } catch (error) {
      setFormError(asError(error));
    } finally {
      setFormFetching(false);
    }
  }, [formFetching, form]);

  const handleSubmit = useCallback(async () => {
    if (saving) return;
    const validation = validateProviderForm(form);
    if (validation) {
      setFormError(validation);
      return;
    }
    setSaving(true);
    setFormError(null);
    try {
      const saved = await saveGatewayProvider(buildSavePayload(form, null));
      toast.success(`已添加供应商「${saved.name || form.name}」，已自动选中到绑定表单`);
      onSaved(saved.id);
    } catch (error) {
      setFormError(asError(error));
      toast.error(`保存供应商失败：${asError(error)}`);
    } finally {
      setSaving(false);
    }
  }, [saving, form, onSaved]);

  return (
    <ProviderFormDrawer
      editingId={null}
      form={form}
      formError={formError}
      saving={saving}
      formFetching={formFetching}
      presetGroups={presetGroups}
      onClose={onClose}
      onUpdate={handleUpdate}
      onPresetChange={handlePresetChange}
      onSubmit={() => void handleSubmit()}
      onFetchModels={() => void handleFetchModels()}
    />
  );
}
