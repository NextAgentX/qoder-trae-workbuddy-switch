// P3 供应商能力域表单状态（9 个子对象）与 manifest 字段读写辅助。
// 设计依据：docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md §5.5 / §5.8 / §7.3。
// - 字段清单只来自 `capabilities.generated.ts`（由 Rust capability manifest 生成）；
// - 本文件只管「表单草稿 ↔ 保存载荷 ↔ 生效预览」的纯函数，不依赖 React（便于 vitest 单测）。
import type {
  GatewayProvider,
  ProviderAccountPool,
  ProviderCatalog,
  ProviderFailover,
  ProviderKeyCaps,
  ProviderKeyRecord,
  ProviderLimits,
  ProviderMeta,
  ProviderPricing,
  ProviderQuota,
  ProviderRequest,
  ProviderTransport,
  ResolvedProvider,
} from "@/lib/api/providers";
import {
  PROVIDER_CAPABILITY_MANIFEST,
  type CapabilityGroup,
  type ProviderCapabilityField,
} from "./capabilities.generated";

export const PROVIDER_EXTENSION_DOMAINS = [
  "meta",
  "catalog",
  "failover",
  "limits",
  "quota",
  "pricing",
  "request",
  "transport",
  "accountPool",
] as const;

export type ProviderExtensionDomain = (typeof PROVIDER_EXTENSION_DOMAINS)[number];

/** 9 个能力域的表单草稿（全部以空对象为初始态；空对象保存时提交 null 清除）。 */
export interface ProviderExtensions {
  meta: ProviderMeta;
  catalog: ProviderCatalog;
  failover: ProviderFailover;
  limits: ProviderLimits;
  quota: ProviderQuota;
  pricing: ProviderPricing;
  request: ProviderRequest;
  transport: ProviderTransport;
  accountPool: ProviderAccountPool;
}

export function emptyProviderExtensions(): ProviderExtensions {
  return {
    meta: {},
    catalog: {},
    failover: {},
    limits: {},
    quota: {},
    pricing: {},
    request: {},
    transport: {},
    accountPool: {},
  };
}

const isPlainObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** 后端记录 → 表单草稿（只取 9 个扩展域；`resolved` 等只读投影不带入）。 */
export function extensionsFromProvider(
  provider: Partial<GatewayProvider> | null | undefined,
): ProviderExtensions {
  const result = emptyProviderExtensions();
  const source = provider as Record<string, unknown> | null | undefined;
  if (!source) return result;
  for (const domain of PROVIDER_EXTENSION_DOMAINS) {
    const value = source[domain];
    if (isPlainObject(value)) {
      (result as unknown as Record<string, unknown>)[domain] = JSON.parse(JSON.stringify(value));
    }
  }
  return result;
}

/** 去掉空串 / undefined / 空数组 / 空对象（保留 false 与 0）。递归剪枝。 */
export function pruneEmptyDeep(value: unknown): unknown {
  if (Array.isArray(value)) {
    const items = value.map(pruneEmptyDeep).filter((item) => item !== undefined);
    return items.length > 0 ? items : undefined;
  }
  if (isPlainObject(value)) {
    const out: Record<string, unknown> = {};
    for (const [key, raw] of Object.entries(value)) {
      const pruned = pruneEmptyDeep(raw);
      if (pruned === undefined) continue;
      if (typeof pruned === "string" && pruned.trim() === "") continue;
      out[key] = pruned;
    }
    return Object.keys(out).length > 0 ? out : undefined;
  }
  if (typeof value === "string" && value.trim() === "") return undefined;
  return value;
}

/**
 * 草稿 → 保存载荷：9 个域逐个提交（空域提交 `null` 显式清除；非空域提交剪枝后的对象）。
 * 后端 `upsert_record` 对 9 个域采用「字段存在即整体替换」，因此必须显式提交 null 才能清空。
 */
export function extensionsToPayload(ext: ProviderExtensions): {
  meta: ProviderMeta | null;
  catalog: ProviderCatalog | null;
  failover: ProviderFailover | null;
  limits: ProviderLimits | null;
  quota: ProviderQuota | null;
  pricing: ProviderPricing | null;
  request: ProviderRequest | null;
  transport: ProviderTransport | null;
  accountPool: ProviderAccountPool | null;
} {
  const payload = {} as Record<ProviderExtensionDomain, unknown>;
  for (const domain of PROVIDER_EXTENSION_DOMAINS) {
    const pruned = pruneEmptyDeep(ext[domain] ?? {});
    payload[domain] = pruned === undefined ? null : pruned;
  }
  return payload as ReturnType<typeof extensionsToPayload>;
}

// ---------------------------------------------------------------------------
// manifest 分组 & 点路径读写
// ---------------------------------------------------------------------------

export function capabilityFieldsByGroup(group: CapabilityGroup): ProviderCapabilityField[] {
  return PROVIDER_CAPABILITY_MANIFEST.filter((field) => field.group === group);
}

export function capabilityFieldsForDomain(domain: string): ProviderCapabilityField[] {
  return PROVIDER_CAPABILITY_MANIFEST.filter((field) => field.domain === domain && field.key.startsWith(`${domain}.`));
}

/** manifest key → 域内字段路径：`quota.balanceProbe.url` → `["balanceProbe", "url"]`。 */
export function capabilityPath(key: string): string[] {
  return key.split(".").slice(1);
}

export function readCapabilityValue(ext: ProviderExtensions, key: string): unknown {
  const [domain, ...path] = key.split(".");
  if (!(PROVIDER_EXTENSION_DOMAINS as readonly string[]).includes(domain)) return undefined;
  let cursor: unknown = (ext as unknown as Record<string, unknown>)[domain];
  for (const segment of path) {
    if (!isPlainObject(cursor)) return undefined;
    cursor = cursor[segment];
  }
  return cursor;
}

/** 不可变写入：值 `undefined` 时删除该键（并向上剪掉空对象），返回新的 `ext`。 */
export function writeCapabilityValue(
  ext: ProviderExtensions,
  key: string,
  value: unknown,
): ProviderExtensions {
  const [domain, ...path] = key.split(".");
  if (!(PROVIDER_EXTENSION_DOMAINS as readonly string[]).includes(domain) || path.length === 0) {
    return ext;
  }
  const domainValue = (ext as unknown as Record<string, unknown>)[domain];
  const nextDomain = writePath(isPlainObject(domainValue) ? domainValue : {}, path, value);
  return { ...ext, [domain]: nextDomain } as ProviderExtensions;
}

function writePath(
  target: Record<string, unknown>,
  path: string[],
  value: unknown,
): Record<string, unknown> {
  const [head, ...rest] = path;
  const next: Record<string, unknown> = { ...target };
  if (rest.length === 0) {
    if (value === undefined) delete next[head];
    else next[head] = value;
    return next;
  }
  const child = isPlainObject(next[head]) ? (next[head] as Record<string, unknown>) : {};
  const nextChild = writePath(child, rest, value);
  if (Object.keys(nextChild).length === 0) delete next[head];
  else next[head] = nextChild;
  return next;
}

/** 浮点字段（其余 number 字段按整数提交；serde 的 u32/u64 不接受 `2.0`）。 */
const FLOAT_CAPABILITY_KEYS = new Set([
  "quota.budget",
  "pricing.priceRate",
  "pricing.topUpRate",
]);

export function isFloatCapabilityKey(key: string): boolean {
  return FLOAT_CAPABILITY_KEYS.has(key) || key === "catalog.priceOverrides" || key === "quota.keySpendCaps" ||
    key === "accountPool.accountCaps" || key === "accountPool.windowCaps" || key === "accountPool.amounts";
}

/** 解析数字控件输入：空串 → undefined（删除键）；非法 → NaN（由调用方提示）。 */
export function parseCapabilityNumber(key: string, raw: string): number | undefined {
  const text = raw.trim();
  if (text === "") return undefined;
  const parsed = Number(text);
  if (!Number.isFinite(parsed)) return Number.NaN;
  return isFloatCapabilityKey(key) ? parsed : Math.trunc(parsed);
}

export function parseTagList(text: string): string[] {
  return text
    .split(/[\n,，]/)
    .map((item) => item.trim())
    .filter((item) => item.length > 0);
}

export type KeyValueValueKind =
  | "string"
  | "number"
  | "json"
  | "stringList"
  | "stringListMap"
  | "alerts"
  | "rateWindows";

export function keyValueKindFor(key: string): KeyValueValueKind {
  if (key === "catalog.contexts" || key === "catalog.priceOverrides" || key === "quota.keySpendCaps" ||
    key === "accountPool.accountCaps" || key === "accountPool.windowCaps" || key === "accountPool.amounts" ||
    key === "pricing.keyPriceRates" || key === "pricing.keyRateFactors" || key === "pricing.endpointPriceRates") {
    return "number";
  }
  if (key === "request.extraBody") return "json";
  if (key === "accountPool.accountModels" || key === "transport.resolve") return "stringListMap";
  if (key === "quota.alerts") return "alerts";
  if (key === "pricing.rateWindows") return "rateWindows";
  return "string";
}

/** 对象/数组型字段 → 可编辑文本（每行一条 `key=value`）。 */
export function keyValueToText(key: string, value: unknown): string {
  const kind = keyValueKindFor(key);
  if (kind === "alerts") {
    if (!Array.isArray(value)) return "";
    return value
      .map((item) => {
        const alert = isPlainObject(item) ? item : {};
        const pct = typeof alert.atPct === "number" ? alert.atPct : 80;
        const channel = typeof alert.channel === "string" ? alert.channel : "";
        return channel ? `${pct}=${channel}` : `${pct}`;
      })
      .join("\n");
  }
  if (kind === "rateWindows") {
    if (!Array.isArray(value)) return "";
    return value
      .map((item) => {
        const win = isPlainObject(item) ? item : {};
        return `${String(win.start ?? "")}-${String(win.end ?? "")}=${String(win.rate ?? "")}`;
      })
      .join("\n");
  }
  if (!isPlainObject(value)) return "";
  return Object.entries(value)
    .map(([k, v]) => {
      if (Array.isArray(v)) return `${k}=${v.join(",")}`;
      if (isPlainObject(v)) return `${k}=${JSON.stringify(v)}`;
      return `${k}=${String(v ?? "")}`;
    })
    .join("\n");
}

/** 可编辑文本 → 对象/数组；空文本 → undefined；任一行非法 → 返回错误文案。 */
export function parseKeyValueText(
  key: string,
  text: string,
): { value: unknown } | { error: string } {
  const lines = text.split(/\r?\n/).map((line) => line.trim()).filter((line) => line.length > 0);
  if (lines.length === 0) return { value: undefined };
  const kind = keyValueKindFor(key);
  if (kind === "alerts") {
    const alerts: Array<{ atPct: number; channel?: string; enabled?: boolean }> = [];
    for (const line of lines) {
      const [left, right] = line.split("=");
      const atPct = Number((left ?? "").trim());
      if (!Number.isFinite(atPct) || atPct <= 0 || atPct > 100) {
        return { error: `告警阈值必须是 (0,100] 的数字：${line}` };
      }
      const channel = (right ?? "").trim();
      alerts.push(channel ? { atPct, channel, enabled: true } : { atPct, enabled: true });
    }
    return { value: alerts };
  }
  if (kind === "rateWindows") {
    const windows: Array<{ start: string; end: string; rate: number }> = [];
    for (const line of lines) {
      const eq = line.indexOf("=");
      if (eq <= 0) return { error: `分时窗口格式应为 HH:MM-HH:MM=倍率：${line}` };
      const span = line.slice(0, eq).trim();
      const rate = Number(line.slice(eq + 1).trim());
      const [start, end] = span.split("-").map((part) => part.trim());
      if (!start || !end || !Number.isFinite(rate) || rate < 0 || rate > 100) {
        return { error: `分时窗口格式应为 HH:MM-HH:MM=倍率：${line}` };
      }
      windows.push({ start, end, rate });
    }
    return { value: windows };
  }
  const out: Record<string, unknown> = {};
  for (const line of lines) {
    const eq = line.indexOf("=");
    const k = (eq < 0 ? line : line.slice(0, eq)).trim();
    const rawValue = eq < 0 ? "" : line.slice(eq + 1).trim();
    if (!k) return { error: `缺少键名：${line}` };
    if (kind === "number") {
      const parsed = Number(rawValue);
      if (rawValue === "" || !Number.isFinite(parsed)) return { error: `${k} 的值必须是数字` };
      out[k] = parsed;
    } else if (kind === "json") {
      if (rawValue === "") {
        out[k] = "";
      } else {
        try {
          out[k] = JSON.parse(rawValue);
        } catch {
          out[k] = rawValue;
        }
      }
    } else if (kind === "stringList" || kind === "stringListMap") {
      out[k] = rawValue.split(",").map((item) => item.trim()).filter((item) => item.length > 0);
    } else {
      out[k] = rawValue;
    }
  }
  return { value: out };
}

// ---------------------------------------------------------------------------
// 前端轻校验（后端 validate_provider_extensions 为权威；这里只拦明显非法，减少往返）
// ---------------------------------------------------------------------------

function isHttpUrl(value: string): boolean {
  return /^https?:\/\/\S+$/i.test(value.trim());
}

/** 返回 `key → 错误文案`；空对象表示通过。 */
export function validateExtensionDraft(ext: ProviderExtensions): Record<string, string> {
  const errors: Record<string, string> = {};
  const website = readCapabilityValue(ext, "meta.website");
  if (typeof website === "string" && website.trim() !== "" && !isHttpUrl(website)) {
    errors["meta.website"] = "官网必须是 http(s) URL";
  }
  const keysUrl = readCapabilityValue(ext, "meta.keysUrl");
  if (typeof keysUrl === "string" && keysUrl.trim() !== "" && !isHttpUrl(keysUrl)) {
    errors["meta.keysUrl"] = "获取密钥链接必须是 http(s) URL";
  }
  const probeUrl = readCapabilityValue(ext, "quota.balanceProbe.url");
  if (typeof probeUrl === "string" && probeUrl.trim() !== "" && !isHttpUrl(probeUrl)) {
    errors["quota.balanceProbe.url"] = "余额探测 URL 必须是 http(s) URL";
  }
  const probeMethod = readCapabilityValue(ext, "quota.balanceProbe.method");
  if (typeof probeMethod === "string" && probeMethod.trim() !== "" &&
    !/^(get|post)$/i.test(probeMethod.trim())) {
    errors["quota.balanceProbe.method"] = "仅支持 GET / POST";
  }
  const billing = readCapabilityValue(ext, "pricing.billing");
  if (typeof billing === "string" && billing.trim() !== "" &&
    !/^(plan|payg)$/i.test(billing.trim())) {
    errors["pricing.billing"] = "仅支持 plan / payg";
  }
  // 数字范围：与 core validate_provider_extensions 同口径（常用上限项）。
  const numericRules: Array<[string, number, number]> = [
    ["limits.maxConcurrency", 1, 10_000],
    ["limits.maxAccounts", 1, 10_000],
    ["limits.accountConcurrency", 1, 10_000],
    ["limits.queueWaitMs", 0, 600_000],
    ["limits.maxRpm", 0, 1_000_000],
    ["failover.affinityTtlMs", 1_000, 86_400_000],
    ["failover.firstTokenTimeoutMs", 100, 600_000],
    ["pricing.priceRate", 0, 1000],
    ["pricing.topUpRate", 0, 1000],
    ["catalog.refreshEverySec", 0, 7 * 86_400],
  ];
  for (const [key, min, max] of numericRules) {
    const raw = readCapabilityValue(ext, key);
    if (raw === undefined) continue;
    const num = typeof raw === "number" ? raw : Number(raw);
    if (!Number.isFinite(num) || num < min || num > max) {
      errors[key] = `必须在 ${min}..=${max}`;
    }
  }
  return errors;
}

/** 扩展域之外的字段名 → 错误摘要所属中文标签（供抽屉错误摘要展示）。 */
export function capabilityLabel(key: string): string {
  const found = PROVIDER_CAPABILITY_MANIFEST.find((field) => field.key === key);
  if (found) return found.label;
  if (key === "keys") return "Key 池";
  return key;
}

// ---------------------------------------------------------------------------
// 生效预览（`ProviderRecord::resolve()` 结果 → 每段一行行文本）
// ---------------------------------------------------------------------------

export interface ResolvedPreviewLine {
  label: string;
  value: string;
  /** true = 被本供应商覆盖；false = 继承全局 / 内置默认。 */
  overridden: boolean;
}

const yesNo = (value: boolean) => (value ? "开" : "关");

/** 第 ⑤ 段（路由 / 限额）的生效预览：5 个全局参数 + 首字超时 + 粘性。 */
export function resolvedRoutingPreview(resolved: ResolvedProvider | null | undefined): ResolvedPreviewLine[] {
  if (!resolved) return [];
  const { limits, failover } = resolved;
  const overridden = new Set(limits.overridden);
  const rpmText = (value: number) => (value === 0 ? "不限" : `${value}/分`);
  return [
    { label: "最大并发", value: String(limits.maxConcurrency), overridden: overridden.has("maxConcurrency") },
    { label: "每分钟上限", value: rpmText(limits.maxRpm), overridden: overridden.has("maxRpm") },
    { label: "单账号并发", value: String(limits.accountConcurrency), overridden: overridden.has("accountConcurrency") },
    { label: "排队等待", value: `${limits.queueWaitMs} ms`, overridden: overridden.has("queueWaitMs") },
    { label: "会话粘性", value: `${limits.stickyTtlMs} ms`, overridden: overridden.has("affinityTtlMs") },
    {
      label: "首字超时",
      value: limits.firstTokenTimeoutMs == null ? "不设" : `${limits.firstTokenTimeoutMs} ms`,
      overridden: overridden.has("firstTokenTimeoutMs"),
    },
    {
      label: "降级链",
      value: failover.fallback.length > 0 ? failover.fallback.join(" → ") : "沿全局",
      overridden: failover.fallback.length > 0,
    },
  ];
}

/** 第 ② 段（模型与目录）的生效预览：合并 catalog 后的最终模型清单。 */
export function resolvedCatalogPreview(resolved: ResolvedProvider | null | undefined): ResolvedPreviewLine[] {
  if (!resolved) return [];
  const catalog = resolved.catalog;
  const lines: ResolvedPreviewLine[] = [
    {
      label: "生效模型",
      value: catalog.models.length > 0 ? `${catalog.models.length} 个：${catalog.models.slice(0, 6).join("、")}${catalog.models.length > 6 ? " …" : ""}` : "未限定（全部上游模型）",
      overridden: catalog.models.length > 0,
    },
  ];
  if (catalog.listOff) lines.push({ label: "自动拉取", value: "已关闭（仅用显式清单）", overridden: true });
  if (catalog.delisted.length > 0) lines.push({ label: "已下架", value: catalog.delisted.join("、"), overridden: true });
  if (catalog.unlisted.length > 0) lines.push({ label: "已隐藏", value: catalog.unlisted.join("、"), overridden: true });
  const aliasCount = Object.keys(catalog.aliases).length;
  if (aliasCount > 0) lines.push({ label: "模型别名", value: `${aliasCount} 条`, overridden: true });
  return lines;
}

/** 第 ① 段（基础与身份）的生效预览：改名链与隐藏态。 */
export function resolvedIdentityPreview(resolved: ResolvedProvider | null | undefined): ResolvedPreviewLine[] {
  if (!resolved) return [];
  const lines: ResolvedPreviewLine[] = [];
  if (resolved.renameChain.length > 0) {
    lines.push({ label: "改名链", value: resolved.renameChain.join(" ← "), overridden: true });
  }
  if (resolved.accountPoolAgentId) {
    lines.push({ label: "账号池引用", value: resolved.accountPoolAgentId, overridden: true });
  }
  return lines;
}

/** 第 ③ 段（密钥与代理）的生效预览：最终生效代理。 */
export function resolvedKeysPreview(resolved: ResolvedProvider | null | undefined): ResolvedPreviewLine[] {
  if (!resolved) return [];
  return [{ label: "生效代理", value: resolved.proxy ?? "直连 / 系统代理", overridden: Boolean(resolved.proxy) }];
}

/** 阶段徽标文案：P3 = 立即生效；P4/P5/P6 = 已在网关执行（不同域）。 */
export function capabilityPhaseLabel(phase: ProviderCapabilityField["phase"]): string {
  if (phase === "P3") return "立即生效";
  if (phase === "P4") return "P4 网关执行";
  if (phase === "P5") return "P5 额度执行";
  return "P6 计费/传输执行";
}

export const PHASE_DESCRIPTION: Record<ProviderCapabilityField["phase"], string> = {
  P3: "保存后立即参与 resolve 生效预览与模型目录解析",
  P4: "已入库并参与生效预览；网关执行点将在 P4 接入后生效",
  P5: "已入库并参与生效预览；余额 / 预算 / 签到将在 P5 接入后生效",
  P6: "已在网关计费与出站连接执行：key/endpoint/topUp 成本倍率、DNS 固定与备用根 URL 回退",
};

export { PROVIDER_CAPABILITY_MANIFEST };
export type { CapabilityGroup, CapabilityControl, CapabilityPhase, ProviderCapabilityField } from "./capabilities.generated";

/** 布尔三态：undefined = 未设（继承），true = 开，false = 关。 */
export function triStateValue(value: unknown): "" | "true" | "false" {
  if (value === true) return "true";
  if (value === false) return "false";
  return "";
}

export function parseTriState(raw: string): boolean | undefined {
  if (raw === "true") return true;
  if (raw === "false") return false;
  return undefined;
}

export { yesNo };

// ---------------------------------------------------------------------------
// Key 池（keys[]）草稿 → 保存载荷
// ---------------------------------------------------------------------------

function cleanCaps(caps: ProviderKeyCaps | undefined): ProviderKeyCaps | undefined {
  if (!caps) return undefined;
  const out: ProviderKeyCaps = {};
  if (typeof caps.maxConcurrency === "number" && Number.isFinite(caps.maxConcurrency)) out.maxConcurrency = Math.trunc(caps.maxConcurrency);
  if (typeof caps.maxRpm === "number" && Number.isFinite(caps.maxRpm)) out.maxRpm = Math.trunc(caps.maxRpm);
  if (typeof caps.dailyAmount === "number" && Number.isFinite(caps.dailyAmount) && caps.dailyAmount >= 0) out.dailyAmount = caps.dailyAmount;
  if (typeof caps.monthlyAmount === "number" && Number.isFinite(caps.monthlyAmount) && caps.monthlyAmount >= 0) out.monthlyAmount = caps.monthlyAmount;
  return Object.keys(out).length > 0 ? out : undefined;
}

/**
 * 表单 Key 行 → 保存载荷条目（去掉空字段）。
 * - `apiKey` 留空但有 `id`（既有 Key）：保留空 apiKey 提交，由后端按 id 继承旧明文 Key；
 * - `apiKey` 为空且无 `id` 的新行：视为未填完，直接丢弃（返回 null）；
 * - 掩码值（含 `•`）原样提交，后端按 id / 原位置继承。
 */
export function cleanProviderKeyRecord(key: ProviderKeyRecord): ProviderKeyRecord | null {
  const rawApiKey = (key.apiKey ?? "").trim();
  // 列表回传的脱敏值（含 `•`）不原样回写：归一为空串，由后端按 id / 原位置继承旧明文
  // （后端对「无 id 的脱敏值」直接 provider_key_masked 拒绝，不静默继承）。
  const masked = rawApiKey.includes("•");
  const apiKey = masked ? "" : rawApiKey;
  const id = key.id?.trim();
  if (!apiKey && !id && !masked) return null;
  const out: ProviderKeyRecord = { apiKey };
  if (id) out.id = id;
  if (key.name?.trim()) out.name = key.name.trim();
  if (typeof key.weight === "number" && Number.isFinite(key.weight)) out.weight = Math.max(0, Math.min(100, Math.trunc(key.weight)));
  if (typeof key.enabled === "boolean") out.enabled = key.enabled;
  if (key.protocol?.trim()) out.protocol = key.protocol.trim();
  if (key.plan?.trim()) out.plan = key.plan.trim();
  if (key.models && key.models.length > 0) out.models = key.models.map((m) => m.trim()).filter(Boolean);
  if (key.proxy?.trim()) out.proxy = key.proxy.trim();
  if (typeof key.spendCap === "number" && Number.isFinite(key.spendCap) && key.spendCap > 0) out.spendCap = key.spendCap;
  const caps = cleanCaps(key.caps);
  if (caps) out.caps = caps;
  return out;
}

// ── G0.1 真实展示元数据消费（修复 4 个 meta.* 字段只进表单而无人消费的问题）────────

/** 供应商展示元数据解析后的结构化结果（纯只读，不回显任何密钥）。 */
export interface ProviderDisplayMeta {
  websiteUrl: string | null;
  keysUrl: string | null;
  iconFrom: string | null;
  hidden: boolean;
}

/**
 * 解析 `ProviderRecord.meta` 的展示与列表投影字段（对应 manifest `meta.website` / `meta.keysUrl` /
 * `meta.iconFrom` / `meta.hidden` 四条 P3 元数据字段的真实消费入口）：
 * - `websiteUrl` / `keysUrl`：仅接受 http(s) URL，非法或非 http(s) 链接返回 null 不渲染；
 * - `iconFrom`：去空白后非空字符串返回，否则 null；
 * - `hidden`：`meta.hidden === true` 时为 true（语义：在供应商列表隐藏但不删除记录）。
 */
export function resolveProviderMetaLinks(provider: {
  meta?: { website?: string; keysUrl?: string; iconFrom?: string; hidden?: boolean } | null;
} | null | undefined): ProviderDisplayMeta {
  const meta = provider?.meta ?? undefined;
  const websiteRaw = typeof meta?.website === "string" ? meta.website.trim() : "";
  const keysRaw = typeof meta?.keysUrl === "string" ? meta.keysUrl.trim() : "";
  const iconRaw = typeof meta?.iconFrom === "string" ? meta.iconFrom.trim() : "";
  return {
    websiteUrl: websiteRaw && isHttpUrl(websiteRaw) ? websiteRaw : null,
    keysUrl: keysRaw && isHttpUrl(keysRaw) ? keysRaw : null,
    iconFrom: iconRaw ? iconRaw : null,
    hidden: meta?.hidden === true,
  };
}

/**
 * 供应商列表投影过滤：剔除 `meta.hidden === true` 的条目，但不修改或删除底层记录。
 */
export function filterHiddenProviders<T>(items: readonly T[]): T[] {
  return items.filter(
    (item) =>
      !resolveProviderMetaLinks(
        item as { meta?: { hidden?: boolean } | null } | null | undefined,
      ).hidden,
  );
}
