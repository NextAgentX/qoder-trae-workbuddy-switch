// §C 供应商 tab 纯逻辑 · 表单域：表单模型、文本解析、URL 归一化、预设分组、校验与保存载荷。
// 不依赖 React / DOM，便于 vitest 直接覆盖；组件 ProvidersTab.tsx 只负责状态与渲染。
import type {
  GatewayProvider,
  GatewayProviderPreset,
  ProviderApiFormat,
  ProviderKeyRecord,
  ProviderModelFilterConfig,
  ProviderProtocolSlot,
} from "@/lib/api/providers";
import {
  PROVIDER_CAPABILITY_MANIFEST,
  cleanProviderKeyRecord,
  emptyProviderExtensions,
  extensionsFromProvider,
  extensionsToPayload,
  validateExtensionDraft,
  type ProviderExtensions,
} from "./provider-capabilities";

/** O5 请求头键值编辑行（id 仅作 React key，不参与提交；保存时折叠为 Record）。 */
export interface ProviderHeaderEntry {
  id: string;
  name: string;
  value: string;
}

/** D4 非 Chat 协议槽位键（Chat Completions 是顶层主槽位，不进 slots）。 */
export type ProviderSlotKey = "responses" | "anthropic" | "gemini";

/** D4 单个协议槽位的表单态（三字段均为文本；apiKey 留空 = 复用主 Key）。 */
export interface ProviderSlotForm {
  baseUrl: string;
  modelsUrl: string;
  apiKey: string;
}

/** D4 模型 id 映射编辑行（id 仅作 React key）。 */
export interface ProviderModelMappingEntry {
  id: string;
  from: string;
  to: string;
}

/** D4 协议槽位展示元数据（顺序即抽屉渲染顺序）。 */
export const PROVIDER_SLOT_KEYS: ReadonlyArray<{ key: ProviderSlotKey; label: string; hint: string }> = [
  { key: "responses", label: "Responses API", hint: "OpenAI Responses（/v1/responses）" },
  { key: "anthropic", label: "Anthropic Messages", hint: "Claude Messages（/v1/messages）" },
  { key: "gemini", label: "Gemini 原生", hint: "v1beta/models 与 streamGenerateContent" },
];

/** D4 代理协议白名单（与 core validate_proxy_url 对齐）。 */
export const PROVIDER_PROXY_SCHEMES = ["http", "https", "socks5", "socks5h"] as const;
/** D4 模型过滤模式条数上限（core：64）。 */
export const PROVIDER_FILTER_PATTERN_MAX = 64;
/** D4 模型映射条数上限（core：128）。 */
export const PROVIDER_MODEL_MAPPING_MAX = 128;

export function emptySlotForm(): ProviderSlotForm {
  return { baseUrl: "", modelsUrl: "", apiKey: "" };
}

export function emptySlotsForm(): Record<ProviderSlotKey, ProviderSlotForm> {
  return {
    responses: emptySlotForm(),
    anthropic: emptySlotForm(),
    gemini: emptySlotForm(),
  };
}

let mappingEntrySeq = 0;

/** 生成一条模型映射编辑行。 */
export function createModelMappingEntry(from = "", to = ""): ProviderModelMappingEntry {
  mappingEntrySeq += 1;
  return { id: `m-${Date.now().toString(36)}-${mappingEntrySeq}`, from, to };
}

/** 后端 slots 对象 → 三槽位表单（缺失槽位补空表单，保证受控输入）。 */
export function slotsToForm(slots: Record<string, ProviderProtocolSlot> | null | undefined): Record<ProviderSlotKey, ProviderSlotForm> {
  const result = emptySlotsForm();
  if (!slots || typeof slots !== "object") return result;
  for (const { key } of PROVIDER_SLOT_KEYS) {
    const slot = slots[key];
    if (!slot) continue;
    result[key] = {
      baseUrl: slot.baseUrl ?? "",
      modelsUrl: slot.modelsUrl ?? "",
      // 槽位独立 Key 不回显（与主 apiKey 同策略：留空表示不修改）。
      apiKey: "",
    };
  }
  return result;
}

/** 后端 modelFilters → 表单文本/行。 */
export function modelFiltersToForm(filters: ProviderModelFilterConfig | null | undefined): {
  includeText: string;
  excludeText: string;
  mappings: ProviderModelMappingEntry[];
} {
  if (!filters || typeof filters !== "object") {
    return { includeText: "", excludeText: "", mappings: [] };
  }
  const includeText = (filters.include ?? []).join("\n");
  const excludeText = (filters.exclude ?? []).join("\n");
  const mappings = Object.entries(filters.mappings ?? {}).map(([from, to]) =>
    createModelMappingEntry(from, String(to ?? "")),
  );
  return { includeText, excludeText, mappings };
}

/** 解析过滤模式文本域：换行/逗号/分号分隔，去空白、保序去重。 */
export function parseFilterPatterns(text: string): string[] {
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
  /** O5：自定义 User-Agent（空串 = 内置默认；保存时提交 null 清除）。 */
  userAgent: string;
  /** O5：自定义请求头键值行（空行保存时丢弃；折叠为对象提交）。 */
  requestHeaders: ProviderHeaderEntry[];
  /** O5：是否保留图片/视频/向量等非聊天模型（false = 抓取时按 endpoint 类型过滤）。 */
  includeNonChatModels: boolean;
  /** D4：responses/anthropic/gemini 三协议槽位表单（Chat 走顶层字段）。 */
  slots: Record<ProviderSlotKey, ProviderSlotForm>;
  /** D4：供应商级代理文本（空串 = 直连/系统代理；提交 null 清除）。 */
  proxyUrl: string;
  /** D4：模型白名单通配文本（每行一个，`*`/`?`）。 */
  modelIncludeText: string;
  /** D4：模型黑名单通配文本。 */
  modelExcludeText: string;
  /** D4：模型 id 精确映射编辑行。 */
  modelMappings: ProviderModelMappingEntry[];
  /** P5+：Key 池路由策略（空串 = 默认权重轮转；保存时空串提交 null 清除）。 */
  routing: string;
  /** P3：9 个能力域扩展草稿（meta / catalog / failover / limits / quota / pricing / request / transport / accountPool）。 */
  extensions: ProviderExtensions;
  /** P3：多 Key 池（keys[] 原地扩字段；既有 Key 的 apiKey 脱敏，留空 = 保存时按 id / 位置继承）。 */
  keys: ProviderKeyRecord[];
}

/** O5 请求头编辑上限（与 core parse_request_headers 对齐：≤64 条）。 */
export const PROVIDER_HEADER_MAX_ENTRIES = 64;
/** O5 单个请求头名 UTF-8 字节上限（core：256B）。 */
export const PROVIDER_HEADER_NAME_MAX_BYTES = 256;
/** O5 单个请求头值 UTF-8 字节上限（core：16KB）。 */
export const PROVIDER_HEADER_VALUE_MAX_BYTES = 16 * 1024;
/** O5 User-Agent 字符上限（core：512 字符）。 */
export const PROVIDER_USER_AGENT_MAX_LENGTH = 512;

let headerEntrySeq = 0;

/** 生成一条请求头编辑行（id 仅用于 React key）。 */
export function createHeaderEntry(name = "", value = ""): ProviderHeaderEntry {
  headerEntrySeq += 1;
  return { id: `h-${Date.now().toString(36)}-${headerEntrySeq}`, name, value };
}

/** 后端 requestHeaders 对象 → 编辑行数组（按名排序，保证回填稳定）。 */
export function recordToHeaderEntries(
  record: Record<string, string> | null | undefined,
): ProviderHeaderEntry[] {
  if (!record || typeof record !== "object") return [];
  return Object.keys(record)
    .sort((a, b) => a.localeCompare(b))
    .map((name) => createHeaderEntry(name, String(record[name] ?? "")));
}

/** 编辑行 → 提交对象：丢弃名值皆空的行；名非空时 trim 名、值保留原样（仅去首尾空白）。 */
export function headerEntriesToRecord(
  entries: readonly ProviderHeaderEntry[],
): Record<string, string> | null {
  const result: Record<string, string> = {};
  for (const entry of entries) {
    const name = entry.name.trim();
    const value = entry.value.trim();
    if (!name && !value) continue;
    if (!name) continue; // 校验阶段已拦截「有值无名」；这里兜底丢弃。
    result[name] = value;
  }
  return Object.keys(result).length > 0 ? result : null;
}

function utf8ByteLength(value: string): number {
  return new TextEncoder().encode(value).length;
}

const HEADER_NAME_RE = /^[!#$%&'*+.^_`|~0-9A-Za-z-]+$/;

/**
 * O5 请求头行前端校验（与 core parse_request_headers 同口径的轻量版）：
 * 条数 / 名非空与字节长度 / 合法 token 字符 / 值字节长度与 CR-LF / 重名。
 * 返回中文错误，null 表示通过。
 */
export function validateRequestHeaders(
  entries: readonly ProviderHeaderEntry[],
): string | null {
  const meaningful = entries.filter((entry) => entry.name.trim() || entry.value.trim());
  if (meaningful.length > PROVIDER_HEADER_MAX_ENTRIES) {
    return `自定义请求头最多 ${PROVIDER_HEADER_MAX_ENTRIES} 条`;
  }
  const seenNames = new Set<string>();
  for (const entry of meaningful) {
    const name = entry.name.trim();
    const value = entry.value;
    if (!name) return "请求头名称不能为空（或删除该空行）";
    if (utf8ByteLength(name) > PROVIDER_HEADER_NAME_MAX_BYTES) {
      return `请求头「${name.slice(0, 20)}」名称超过 ${PROVIDER_HEADER_NAME_MAX_BYTES} 字节`;
    }
    if (!HEADER_NAME_RE.test(name)) {
      return `请求头名称「${name.slice(0, 20)}」含非法字符（仅允许字母数字与常见符号 !#$%&'*+.^_|~-）`;
    }
    if (/[\r\n\x00]/.test(value)) {
      return `请求头「${name}」的值不能包含换行或空字符`;
    }
    if (utf8ByteLength(value) > PROVIDER_HEADER_VALUE_MAX_BYTES) {
      return `请求头「${name}」的值超过 ${PROVIDER_HEADER_VALUE_MAX_BYTES} 字节`;
    }
    const lower = name.toLowerCase();
    if (seenNames.has(lower)) {
      return `请求头「${name}」重复（名称大小写不敏感），请合并或删除`;
    }
    seenNames.add(lower);
  }
  return null;
}

/** O5 User-Agent 前端校验：可选；填写时 ≤512 字符且不含 CR/LF（HTTP 头值口径）。 */
export function validateUserAgent(userAgent: string): string | null {
  const value = userAgent.trim();
  if (!value) return null;
  if (value.length > PROVIDER_USER_AGENT_MAX_LENGTH) {
    return `User-Agent 不能超过 ${PROVIDER_USER_AGENT_MAX_LENGTH} 个字符`;
  }
  if (/[\r\n\x00]/.test(value)) {
    return "User-Agent 不能包含换行或空字符";
  }
  return null;
}

/** D4 代理地址前端校验：可选；填写时必须是 http/https/socks5/socks5h 且有主机名（允许 userinfo）。 */
export function validateProxyUrl(proxyUrl: string): string | null {
  const value = proxyUrl.trim();
  if (!value) return null;
  if (value.length > 512) return "代理地址不能超过 512 个字符";
  let url: URL;
  try {
    url = new URL(value);
  } catch {
    return "代理地址无效（需以 http://、https://、socks5:// 或 socks5h:// 开头）";
  }
  if (!PROVIDER_PROXY_SCHEMES.includes(url.protocol.replace(":", "") as (typeof PROVIDER_PROXY_SCHEMES)[number])) {
    return "代理协议仅支持 http / https / socks5 / socks5h";
  }
  if (!url.hostname) return "代理地址缺少主机名";
  return null;
}

/** D4 协议槽位校验：已填写的 baseUrl/modelsUrl 走与主 Base URL 同口径的轻量预检。 */
export function validateSlots(slots: Record<ProviderSlotKey, ProviderSlotForm>): string | null {
  for (const { key, label } of PROVIDER_SLOT_KEYS) {
    const slot = slots[key];
    if (!slot) continue;
    for (const [field, raw] of [
      ["baseUrl", slot.baseUrl],
      ["modelsUrl", slot.modelsUrl],
    ] as const) {
      const value = raw.trim();
      if (!value) continue;
      if (!/^https?:\/\//i.test(value)) {
        return `${label} 的${field === "baseUrl" ? " Base URL" : "模型列表 URL"}必须以 http:// 或 https:// 开头`;
      }
      const authority = value.replace(/^https?:\/\//i, "").split("/")[0] ?? "";
      if (!authority) return `${label} 的 URL 缺少主机名`;
      if (authority.includes("@")) {
        return `${label} 的 URL 不能包含用户名/密码，请在槽位 API Key 字段填写`;
      }
      if (/^http:\/\//i.test(value)) {
        const host = authority.startsWith("[")
          ? authority.slice(1).split("]")[0] ?? ""
          : authority.split(":")[0] ?? "";
        const loopback = host === "localhost" || host === "::1" || host.startsWith("127.");
        if (!loopback) return `${label} 非本机地址必须使用 https://`;
      }
    }
    if (slot.apiKey.trim().length > 256) {
      return `${label} 的 API Key 不能超过 256 个字符`;
    }
  }
  return null;
}

/** D4 模型映射行校验：有内容的行必须源/目标都填，条数 ≤128，长度 ≤200。 */
export function validateModelMappings(entries: readonly ProviderModelMappingEntry[]): string | null {
  const meaningful = entries.filter((e) => e.from.trim() || e.to.trim());
  if (meaningful.length > PROVIDER_MODEL_MAPPING_MAX) {
    return `模型映射最多 ${PROVIDER_MODEL_MAPPING_MAX} 条`;
  }
  for (const entry of meaningful) {
    const from = entry.from.trim();
    const to = entry.to.trim();
    if (!from || !to) return "模型映射的源模型与目标模型都必须填写（或删除该空行）";
    if (from.length > 200 || to.length > 200) return "模型映射的模型 id 不能超过 200 个字符";
  }
  return null;
}

/** D4 过滤模式文本校验：条数 ≤64、单条 ≤100 字符。 */
export function validateFilterPatterns(text: string, fieldLabel: string): string | null {
  const patterns = parseFilterPatterns(text);
  if (patterns.length > PROVIDER_FILTER_PATTERN_MAX) {
    return `${fieldLabel}最多 ${PROVIDER_FILTER_PATTERN_MAX} 条`;
  }
  for (const pattern of patterns) {
    if (pattern.length > 100) return `${fieldLabel}模式「${pattern.slice(0, 20)}」过长（≤100 字符）`;
  }
  return null;
}

export const API_FORMAT_OPTIONS: ReadonlyArray<{ value: ProviderApiFormat; label: string }> = [
  { value: "openai-chat", label: "OpenAI Chat Completions（/v1/chat/completions）" },
  { value: "openai-responses", label: "OpenAI Responses（/v1/responses）" },
  { value: "anthropic", label: "Anthropic Messages（/v1/messages）" },
  { value: "gemini", label: "Google Gemini 原生（v1beta / streamGenerateContent）" },
];

/** P5+ Key 池路由策略白名单（与 core `routing` 校验对齐；空串 = 默认权重轮转）。 */
export const PROVIDER_ROUTING_OPTIONS: ReadonlyArray<{ value: string; label: string; hint: string }> = [
  { value: "", label: "默认（权重轮转）", hint: "沿用内置默认权重轮转" },
  { value: "order", label: "order 顺序", hint: "按台账顺序依次轮询" },
  { value: "rotate", label: "rotate 轮换", hint: "按账号均匀轮换" },
  { value: "usage", label: "usage 用量", hint: "优先选剩余额度更多的账号" },
  { value: "pace", label: "pace 节拍", hint: "均衡分摊调用节奏" },
  { value: "weight", label: "weight 权重", hint: "按账号权重比例分配" },
  { value: "fast", label: "fast 快速", hint: "优先低延迟账号" },
  { value: "cheap", label: "cheap 便宜", hint: "优先低成本账号" },
  { value: "drain", label: "drain 排空", hint: "优先耗尽即将耗尽的账号" },
  { value: "pace-drain", label: "pace-drain 节拍排空", hint: "节拍均衡 + 排空优先" },
  { value: "free", label: "free 免费", hint: "优先免费额度账号" },
  { value: "expiring", label: "expiring 临期", hint: "优先快到期额度账号" },
  { value: "free-cheap", label: "free-cheap 免费便宜", hint: "免费额度优先，其次低成本" },
  { value: "fit", label: "fit 适配", hint: "按模型 / 账号适配度选择" },
];

/** 自定义策略名正则（与 gateway `validate_custom_name` / core `is_valid_provider_routing_name` 同口径）。 */
export const PROVIDER_ROUTING_NAME_PATTERN = /^[a-z0-9][a-z0-9-]{0,31}$/;

/** 不可用作自定义策略名的保留名（与 gateway/core 对齐）。 */
export const PROVIDER_ROUTING_RESERVED_NAMES: ReadonlyArray<string> = [
  "smart", "default", "none", "custom", "auto", "off", "disable",
];

/** 内置策略值集合（用于区分「下拉内置项」与「自定义名」）。 */
export const PROVIDER_BUILTIN_ROUTINGS: ReadonlyArray<string> = PROVIDER_ROUTING_OPTIONS.map(
  (option) => option.value,
).filter(Boolean);

/** 校验自定义策略名：合法 `[a-z0-9][a-z0-9-]{0,31}` 且非保留名；内置策略名也放行。 */
export function isValidProviderRoutingName(name: string): boolean {
  const trimmed = name.trim().toLowerCase();
  if (PROVIDER_BUILTIN_ROUTINGS.includes(trimmed)) return true;
  return PROVIDER_ROUTING_NAME_PATTERN.test(trimmed)
    && !PROVIDER_ROUTING_RESERVED_NAMES.includes(trimmed);
}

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
    userAgent: "",
    requestHeaders: [],
    includeNonChatModels: false,
    slots: emptySlotsForm(),
    proxyUrl: "",
    modelIncludeText: "",
    modelExcludeText: "",
    modelMappings: [],
    routing: "",
    extensions: emptyProviderExtensions(),
    keys: [],
  };
}

/** 把供应商记录回填到编辑表单（apiKey 不回显，留空表示不修改）。 */
export function formFromProvider(provider: GatewayProvider): ProviderFormValues {
  const filters = modelFiltersToForm(provider.modelFilters);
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
    userAgent: provider.userAgent ?? "",
    requestHeaders: recordToHeaderEntries(provider.requestHeaders),
    includeNonChatModels: provider.includeNonChatModels ?? false,
    slots: slotsToForm(provider.slots),
    proxyUrl: provider.proxyUrl ?? "",
    modelIncludeText: filters.includeText,
    modelExcludeText: filters.excludeText,
    modelMappings: filters.mappings,
    // 旧配置里的 smart/default/none 等保留名一直等价于默认策略；回填为默认项，避免当成自定义名。
    routing: provider.routing && !PROVIDER_ROUTING_RESERVED_NAMES.includes(provider.routing.trim().toLowerCase())
      ? provider.routing
      : "",
    extensions: extensionsFromProvider(provider),
    keys: Array.isArray(provider.keys) ? provider.keys.map((key) => ({ ...key, caps: key.caps ? { ...key.caps } : undefined })) : [],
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
    // 预设不携带 O5/D4 高级请求配置；套用预设时重置，避免上一次编辑残留。
    userAgent: "",
    requestHeaders: [],
    includeNonChatModels: false,
    slots: emptySlotsForm(),
    proxyUrl: "",
    modelIncludeText: "",
    modelExcludeText: "",
    modelMappings: [],
    routing: "",
    extensions: emptyProviderExtensions(),
    keys: [],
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
  /** O5：User-Agent 非法（超长 / 含换行）。 */
  userAgent?: string;
  /** O5：请求头键值编辑器校验失败（条数 / 名值合法性 / 重名）。 */
  requestHeaders?: string;
  /** D4：供应商代理地址非法。 */
  proxyUrl?: string;
  /** D4：协议槽位 URL/Key 非法。 */
  slots?: string;
  /** D4：模型过滤模式或映射行非法。 */
  modelFilters?: string;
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

  // O5：自定义 User-Agent（可选）与请求头键值编辑器（与 core 同口径的前端预检）。
  const userAgentError = validateUserAgent(form.userAgent);
  if (userAgentError) errors.userAgent = userAgentError;
  const headersError = validateRequestHeaders(form.requestHeaders);
  if (headersError) errors.requestHeaders = headersError;

  // D4：代理 / 协议槽位 / 模型过滤与映射。
  const proxyError = validateProxyUrl(form.proxyUrl);
  if (proxyError) errors.proxyUrl = proxyError;
  const slotsError = validateSlots(form.slots);
  if (slotsError) errors.slots = slotsError;
  const includeError = validateFilterPatterns(form.modelIncludeText, "白名单模式");
  const excludeError = validateFilterPatterns(form.modelExcludeText, "黑名单模式");
  const mappingsError = validateModelMappings(form.modelMappings);
  const filtersError = includeError ?? excludeError ?? mappingsError;
  if (filtersError) errors.modelFilters = filtersError;
  return errors;
}

/** 表单校验；返回中文错误信息，null 表示通过。口径与后端 validate_base_url 对齐。 */
export function validateProviderForm(form: ProviderFormValues): string | null {
  const errors = validateProviderFormFields(form);
  const baseError =
    errors.name ??
    errors.baseUrl ??
    errors.dedicatedPort ??
    errors.modelsUrl ??
    errors.userAgent ??
    errors.requestHeaders ??
    errors.proxyUrl ??
    errors.slots ??
    errors.modelFilters ??
    null;
  if (baseError) return baseError;
  // P3：9 个能力域扩展字段的同口径轻校验（后端 validate_provider_extensions 为权威）。
  const extensionErrors = validateExtensionDraft(form.extensions);
  const firstKey = Object.keys(extensionErrors)[0];
  if (firstKey) return `${capabilityLabelOf(firstKey)}：${extensionErrors[firstKey]}`;
  return null;
}

function capabilityLabelOf(key: string): string {
  const field = PROVIDER_CAPABILITY_MANIFEST.find((item) => item.key === key);
  return field ? field.label : key;
}

/**
 * v19 P2：抽屉进度只统计真实必填字段。
 * 与 validateProviderFormFields 的拦截口径一致：名称 + Base URL 必填；
 * API Key 可选（新增时本机免 Key 可留空，编辑时留空表示不修改旧密钥），不纳入 Y。
 */
export const PROVIDER_REQUIRED_FIELD_KEYS = ["name", "baseUrl"] as const;

/** 校验错误键 → 中文友好字段名（pv-form-block-reason 列表用，顺序即展示顺序）。 */
export const PROVIDER_FIELD_LABELS: Record<keyof ProviderFormFieldErrors, string> = {
  name: "供应商名称",
  baseUrl: "接口地址（Base URL）",
  dedicatedPort: "独立端口",
  modelsUrl: "模型列表 URL",
  userAgent: "User-Agent",
  requestHeaders: "自定义请求头",
  proxyUrl: "供应商代理",
  slots: "协议槽位",
  modelFilters: "模型过滤与映射",
};

export interface ProviderFormProgress {
  /** 已通过校验的必填字段数（名称 + 接口地址）。 */
  filled: number;
  /** 必填字段总数（当前为 2；API Key 非必填）。 */
  total: number;
  /** 当前阻塞保存的缺失 / 非法字段中文友好名（固定顺序）；空数组表示无阻塞。 */
  blockedLabels: string[];
}

/**
 * v19 P2：计算抽屉底部「必填项 X / Y 已填完」与阻塞字段清单。
 * filled 以字段通过校验为准（非法 URL 不计入已填完）；blockedLabels 覆盖全部
 * 会被 validateProviderForm 拦截的字段（含可选高级字段的非法值）。
 */
export function providerFormProgress(form: ProviderFormValues): ProviderFormProgress {
  const errors = validateProviderFormFields(form);
  const filled = PROVIDER_REQUIRED_FIELD_KEYS.filter((key) => !errors[key]).length;
  const blockedLabels = (Object.keys(PROVIDER_FIELD_LABELS) as Array<keyof ProviderFormFieldErrors>)
    .filter((key) => Boolean(errors[key]))
    .map((key) => PROVIDER_FIELD_LABELS[key]);
  return { filled, total: PROVIDER_REQUIRED_FIELD_KEYS.length, blockedLabels };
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
  // O5：User-Agent 留空提交 null（回退内置默认）；填写时提交 trim 后的值。
  const userAgent = form.userAgent.trim();
  payload.userAgent = userAgent === "" ? null : userAgent;
  // O5：请求头折叠为对象；无有效行提交 null（清空自定义头）。
  payload.requestHeaders = headerEntriesToRecord(form.requestHeaders);
  // O5：非聊天模型开关始终显式提交（false = 按 endpoint 类型过滤）。
  payload.includeNonChatModels = Boolean(form.includeNonChatModels);

  // D4：协议槽位折叠为对象；三槽位全空时提交 null（清除）。槽位 apiKey 留空则不带该键
  // （后端保留旧槽位 Key 的语义由 core 保证：编辑时前端不回显，空串字段不覆盖）。
  payload.slots = buildSlotsPayload(form.slots);
  // D4：供应商级代理留空提交 null（清除）。
  const proxyUrl = form.proxyUrl.trim();
  payload.proxyUrl = proxyUrl === "" ? null : proxyUrl;
  // D4：模型过滤 / 映射折叠；全空提交 null（清除）。
  payload.modelFilters = buildModelFiltersPayload(form);
  // P5+：路由策略留空提交 null（恢复默认权重轮转）；填写时提交 trim 后的策略名。
  const routing = form.routing.trim();
  payload.routing = routing === "" ? null : routing;

  // P3：9 个能力域扩展草稿 → 保存载荷（空域提交 null 显式清除；非空域剪枝后整体提交）。
  Object.assign(payload, extensionsToPayload(form.extensions));
  // P3：Key 池（空 → null 清除；既有 Key 的 apiKey 留空 / 掩码由后端按 id / 原位置继承）。
  const cleanedKeys = (form.keys ?? [])
    .map(cleanProviderKeyRecord)
    .filter((key): key is ProviderKeyRecord => key !== null);
  payload.keys = cleanedKeys.length > 0 ? cleanedKeys : null;
  return payload;
}

/** 三槽位表单 → 提交对象；只保留至少填了一个字段的槽位，空槽位整体省略。 */
export function buildSlotsPayload(
  slots: Record<ProviderSlotKey, ProviderSlotForm>,
): Record<string, ProviderProtocolSlot> | null {
  const result: Record<string, ProviderProtocolSlot> = {};
  for (const { key } of PROVIDER_SLOT_KEYS) {
    const slot = slots[key];
    if (!slot) continue;
    const baseUrl = slot.baseUrl.trim();
    const modelsUrl = slot.modelsUrl.trim();
    const apiKey = slot.apiKey.trim();
    if (!baseUrl && !modelsUrl && !apiKey) continue;
    const value: ProviderProtocolSlot = {};
    if (baseUrl) value.baseUrl = baseUrl;
    if (modelsUrl) value.modelsUrl = modelsUrl;
    if (apiKey) value.apiKey = apiKey;
    result[key] = value;
  }
  return Object.keys(result).length > 0 ? result : null;
}

/** 过滤文本 + 映射行 → 提交对象；include/exclude/mappings 全空时返回 null。 */
export function buildModelFiltersPayload(form: ProviderFormValues): ProviderModelFilterConfig | null {
  const include = parseFilterPatterns(form.modelIncludeText);
  const exclude = parseFilterPatterns(form.modelExcludeText);
  const mappings: Record<string, string> = {};
  for (const entry of form.modelMappings) {
    const from = entry.from.trim();
    const to = entry.to.trim();
    if (from && to) mappings[from] = to;
  }
  if (include.length === 0 && exclude.length === 0 && Object.keys(mappings).length === 0) {
    return null;
  }
  const result: ProviderModelFilterConfig = {};
  if (include.length > 0) result.include = include;
  if (exclude.length > 0) result.exclude = exclude;
  if (Object.keys(mappings).length > 0) result.mappings = mappings;
  return result;
}

/**
 * D4 前端过滤预览（与 core `apply_model_filters` 同口径的轻量镜像，供抽屉「预览过滤结果」
 * 与 vitest 覆盖）：include 白名单 → exclude 黑名单 → 精确映射 → 去重保序。
 * 通配仅支持 `*`/`?`，大小写不敏感。权威实现以 Rust core 为准。
 */
export function applyModelFiltersPreview(
  models: readonly string[],
  filters: ProviderModelFilterConfig | null | undefined,
): string[] {
  if (!filters) return [...models];
  const include = filters.include ?? [];
  const exclude = filters.exclude ?? [];
  const mappings = filters.mappings ?? {};
  if (include.length === 0 && exclude.length === 0 && Object.keys(mappings).length === 0) {
    return [...models];
  }
  const globMatch = (pattern: string, text: string): boolean => {
    const p = pattern.toLowerCase();
    const t = text.toLowerCase();
    const dp: boolean[][] = Array.from({ length: p.length + 1 }, () => new Array(t.length + 1).fill(false));
    dp[0][0] = true;
    for (let i = 1; i <= p.length; i += 1) {
      if (p[i - 1] === "*") dp[i][0] = dp[i - 1][0];
    }
    for (let i = 1; i <= p.length; i += 1) {
      for (let j = 1; j <= t.length; j += 1) {
        if (p[i - 1] === "*") dp[i][j] = dp[i - 1][j] || dp[i][j - 1];
        else if (p[i - 1] === "?" || p[i - 1] === t[j - 1]) dp[i][j] = dp[i - 1][j - 1];
      }
    }
    return dp[p.length][t.length];
  };
  const seen = new Set<string>();
  const out: string[] = [];
  for (const model of models) {
    if (include.length > 0 && !include.some((p) => globMatch(p, model))) continue;
    if (exclude.some((p) => globMatch(p, model))) continue;
    const mapped = mappings[model]?.trim() || model;
    if (!mapped || seen.has(mapped)) continue;
    seen.add(mapped);
    out.push(mapped);
  }
  return out.slice(0, 500);
}
