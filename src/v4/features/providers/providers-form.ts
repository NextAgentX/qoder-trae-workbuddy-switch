// §C 供应商 tab 纯逻辑 · 表单域：表单模型、文本解析、URL 归一化、预设分组、校验与保存载荷。
// 不依赖 React / DOM，便于 vitest 直接覆盖；组件 ProvidersTab.tsx 只负责状态与渲染。
import type {
  GatewayProvider,
  GatewayProviderPreset,
  ProviderApiFormat,
} from "@/lib/api/providers";

/** 抽屉表单状态（models 用文本域承载，保存时再解析为 string[]）。 */
export interface ProviderFormValues {
  name: string;
  baseUrl: string;
  /** 编辑时留空表示不修改旧密钥；新增时可留空（本机免 Key）。 */
  apiKey: string;
  apiFormat: ProviderApiFormat;
  modelsText: string;
  notes: string;
  presetId: string;
  enabled: boolean;
  /** A2：独立端口文本（空串 = 关闭 / 提交 null）；保存时解析为 1024–65535 整数。 */
  dedicatedPortText: string;
  /** O5：显式模型列表 URL 文本（空串 = 按 Base URL 自动推导；保存时提交 null 清除）。 */
  modelsUrlText: string;
  /** O6：自定义 Logo data URI（空串 = 回退品牌瓦片；由上传组件 canvas 压缩生成）。 */
  logoDataUrl: string;
}

export const API_FORMAT_OPTIONS: ReadonlyArray<{ value: ProviderApiFormat; label: string }> = [
  { value: "openai-chat", label: "OpenAI Chat Completions（/v1/chat/completions）" },
  { value: "openai-responses", label: "OpenAI Responses（/v1/responses）" },
  { value: "anthropic", label: "Anthropic Messages（/v1/messages）" },
];

export function emptyForm(): ProviderFormValues {
  return {
    name: "",
    baseUrl: "",
    apiKey: "",
    apiFormat: "openai-chat",
    modelsText: "",
    notes: "",
    presetId: "",
    enabled: true,
    dedicatedPortText: "",
    modelsUrlText: "",
    logoDataUrl: "",
  };
}

/** 把供应商记录回填到编辑表单（apiKey 不回显，留空表示不修改）。 */
export function formFromProvider(provider: GatewayProvider): ProviderFormValues {
  return {
    name: provider.name ?? "",
    baseUrl: provider.baseUrl ?? "",
    apiKey: "",
    apiFormat: provider.apiFormat ?? "openai-chat",
    modelsText: modelsToText(provider.models ?? []),
    notes: provider.notes ?? "",
    presetId: provider.presetId ?? "",
    enabled: provider.enabled ?? true,
    dedicatedPortText: provider.dedicatedPort == null ? "" : String(provider.dedicatedPort),
    modelsUrlText: provider.modelsUrl ?? "",
    logoDataUrl: provider.logoDataUrl ?? "",
  };
}

/** 选中预设后快速填充表单（名称 / 地址 / 协议 / 默认模型），密钥留空由用户填写。 */
export function presetToForm(preset: GatewayProviderPreset): ProviderFormValues {
  return {
    name: preset.name,
    baseUrl: preset.baseUrl,
    apiKey: "",
    apiFormat: preset.apiFormat ?? "openai-chat",
    modelsText: modelsToText(preset.defaultModels ?? []),
    notes: "",
    presetId: preset.id,
    enabled: true,
    dedicatedPortText: "",
    modelsUrlText: "",
    logoDataUrl: "",
  };
}

/** 解析模型文本域：换行 / 中英文逗号 / 分号分隔，去空白、去空项、保序去重。 */
export function parseModelsText(text: string): string[] {
  const parts = text.split(/[\n\r,，;；]+/);
  const seen = new Set<string>();
  const result: string[] = [];
  for (const raw of parts) {
    const item = raw.trim();
    if (!item || seen.has(item)) continue;
    seen.add(item);
    result.push(item);
  }
  return result;
}

/** 模型数组 → 文本域内容（每行一个）。 */
export function modelsToText(models: readonly string[]): string {
  return models.map((m) => m.trim()).filter(Boolean).join("\n");
}

/** 归一化 Base URL：去首尾空白、去掉误贴的完整端点后缀与尾部斜杠（保留协议头）。 */
export function normalizeBaseUrl(input: string): string {
  let s = input.trim();
  if (!s) return "";
  s = s.replace(/\/(chat\/completions|messages|responses)\/?$/i, "");
  if (/^https?:\/\/$/.test(s)) return s;
  s = s.replace(/\/+$/, "");
  return s;
}

const CATEGORY_LABELS: Record<string, string> = {
  vendor: "厂商",
  relay: "聚合 / 中转",
  local: "本机服务",
  other: "其他",
};

export function categoryLabel(category?: string): string {
  if (!category) return "其他";
  return CATEGORY_LABELS[category] ?? category;
}

export interface PresetGroup {
  category: string;
  label: string;
  items: GatewayProviderPreset[];
}

/** 预设按 category 分组（厂商 → 聚合 → 本机 → 其他），供下拉 optgroup 使用。 */
export function groupPresetsByCategory(presets: readonly GatewayProviderPreset[]): PresetGroup[] {
  const order = ["vendor", "relay", "local"];
  const map = new Map<string, GatewayProviderPreset[]>();
  for (const preset of presets) {
    const key = preset.category && order.includes(preset.category) ? preset.category : "other";
    const list = map.get(key) ?? [];
    list.push(preset);
    map.set(key, list);
  }
  return [...order, "other"]
    .filter((key) => map.has(key))
    .map((key) => ({ category: key, label: categoryLabel(key), items: map.get(key) ?? [] }));
}

/** 分字段校验错误信息（就地提示用）；空对象表示通过。口径与后端 validate_base_url 对齐。 */
export interface ProviderFormFieldErrors {
  name?: string;
  baseUrl?: string;
  dedicatedPort?: string;
  modelsUrl?: string;
}

export function validateProviderFormFields(form: ProviderFormValues): ProviderFormFieldErrors {
  const errors: ProviderFormFieldErrors = {};

  const name = form.name.trim();
  if (!name) errors.name = "请填写供应商名称";
  else if (name.length > 40) errors.name = "供应商名称不能超过 40 个字符";

  const baseUrl = normalizeBaseUrl(form.baseUrl);
  if (!baseUrl) {
    errors.baseUrl = "请填写 Base URL";
  } else if (!/^https?:\/\//i.test(baseUrl)) {
    errors.baseUrl = "Base URL 必须以 http:// 或 https:// 开头";
  } else {
    const authority = baseUrl.replace(/^https?:\/\//i, "").split("/")[0] ?? "";
    if (!authority) {
      errors.baseUrl = "Base URL 缺少主机名";
    } else if (authority.includes("@")) {
      errors.baseUrl = "Base URL 不能包含用户名/密码（user:pass@），请直接在 API Key 字段填写密钥";
    } else if (/^http:\/\//i.test(baseUrl)) {
      const host = authority.startsWith("[")
        ? (authority.slice(1).split("]")[0] ?? "")
        : (authority.split(":")[0] ?? "");
      const loopback = host === "localhost" || host === "::1" || host.startsWith("127.");
      if (!loopback) errors.baseUrl = "非本机地址必须使用 https://（http 仅允许 127.0.0.1 / localhost）";
    }
  }

  // A2：独立端口可选；填写时必须是 1024–65535 的整数（与后端 validate_dedicated_port 对齐）。
  const portText = form.dedicatedPortText.trim();
  if (portText !== "") {
    if (!/^\d+$/.test(portText)) {
      errors.dedicatedPort = "独立端口必须是 1024–65535 的整数";
    } else {
      const port = Number(portText);
      if (!Number.isInteger(port) || port < 1024 || port > 65535) {
        errors.dedicatedPort = "独立端口必须在 1024–65535 之间";
      }
    }
  }

  // O5：模型列表 URL 可选；填写时必须是合法 http(s) 地址（与后端 validate_probe_url 同口径）。
  const modelsUrl = form.modelsUrlText.trim();
  if (modelsUrl !== "") {
    if (!/^https?:\/\//i.test(modelsUrl)) {
      errors.modelsUrl = "模型列表 URL 必须以 http:// 或 https:// 开头";
    } else {
      const authority = modelsUrl.replace(/^https?:\/\//i, "").split("/")[0] ?? "";
      if (!authority) {
        errors.modelsUrl = "模型列表 URL 缺少主机名";
      } else if (authority.includes("@")) {
        errors.modelsUrl = "模型列表 URL 不能包含用户名/密码（user:pass@）";
      } else if (/^http:\/\//i.test(modelsUrl)) {
        const host = authority.startsWith("[")
          ? (authority.slice(1).split("]")[0] ?? "")
          : (authority.split(":")[0] ?? "");
        const loopback = host === "localhost" || host === "::1" || host.startsWith("127.");
        if (!loopback) errors.modelsUrl = "非本机地址必须使用 https://（http 仅允许 127.0.0.1 / localhost）";
      }
    }
  }
  return errors;
}

/** 表单校验；返回中文错误信息，null 表示通过。口径与后端 validate_base_url 对齐。 */
export function validateProviderForm(form: ProviderFormValues): string | null {
  const errors = validateProviderFormFields(form);
  return errors.name ?? errors.baseUrl ?? errors.dedicatedPort ?? errors.modelsUrl ?? null;
}

/**
 * A2：把后端保存错误信封的 code 映射为中文 toast 文案；非端口错误返回 null（走通用失败提示）。
 * 后端 code：provider_port_invalid（范围非法）/ provider_port_conflict（同台账重复或保留端口）。
 */
export function mapDedicatedPortSaveError(code: unknown): string | null {
  if (code === "provider_port_invalid") {
    return "独立端口无效：仅允许 1024–65535 的整数端口";
  }
  if (code === "provider_port_conflict") {
    return "独立端口冲突：该端口已被其它供应商或系统保留端口占用，请更换";
  }
  return null;
}

/**
 * 从保存失败原因中提取稳定错误码与去前缀消息：
 * 1. webui 信封错误：`call()` 把 `code` 挂到抛出的 Error 上（client.ts 信封解析）；
 * 2. Tauri 字符串错误：core 以 `[code] 中文文案` 原样透传，这里解析前缀；
 * 3. 普通 Error / 字符串：code 为 null，消息原样返回（走通用失败提示）。
 */
export function extractProviderErrorCode(reason: unknown): { code: string | null; message: string } {
  if (reason && typeof reason === "object") {
    const record = reason as { code?: unknown; message?: unknown };
    if (typeof record.code === "string" && record.code.trim()) {
      return {
        code: record.code,
        message: typeof record.message === "string" && record.message ? record.message : String(reason),
      };
    }
  }
  const raw =
    reason instanceof Error ? reason.message : typeof reason === "string" ? reason : String(reason ?? "");
  const match = /^\[([a-z0-9_]+)\]\s*([\s\S]*)$/.exec(raw.trimStart());
  if (match) {
    return { code: match[1], message: match[2] };
  }
  return { code: null, message: raw };
}

/** 组装保存载荷：编辑时 apiKey 留空则不带该字段（后端保留旧密钥）；models 解析为数组。 */
export function buildSavePayload(
  form: ProviderFormValues,
  editingId: string | null,
): Partial<GatewayProvider> {
  const payload: Partial<GatewayProvider> = {
    name: form.name.trim(),
    baseUrl: normalizeBaseUrl(form.baseUrl),
    apiFormat: form.apiFormat,
    models: parseModelsText(form.modelsText),
    enabled: form.enabled,
    notes: form.notes.trim(),
    presetId: form.presetId,
  };
  if (editingId) payload.id = editingId;
  const apiKey = form.apiKey.trim();
  if (apiKey) payload.apiKey = apiKey;
  // A2：独立端口留空提交 null（关闭）；填写时提交整数。
  const portText = form.dedicatedPortText.trim();
  payload.dedicatedPort = portText === "" ? null : Number(portText);
  // O5：模型列表 URL 留空提交 null（回退自动推导）；填写时提交 trim 后的值。
  const modelsUrl = form.modelsUrlText.trim();
  payload.modelsUrl = modelsUrl === "" ? null : modelsUrl;
  // O6：Logo data URI 留空提交 null（回退品牌瓦片）；上传后为 data:image/png;base64。
  payload.logoDataUrl = form.logoDataUrl.trim() === "" ? null : form.logoDataUrl;
  return payload;
}
