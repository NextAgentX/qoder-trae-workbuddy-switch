// §C 供应商 tab 纯逻辑 · 展示域：密钥掩码、鉴权态、协议文案、测试结果/延迟/时间格式化。
import type { GatewayProvider, ProviderTestResult } from "@/lib/api/providers";

import type { ProviderExtendedRecord } from "./providers-impact";

/** 密钥掩码：短密钥全打码；长密钥保留前 4 / 后 4，中间用 •••• 代替。 */
export function maskApiKey(key: string): string {
  const k = key.trim();
  if (!k) return "";
  if (k.length <= 8) return "•".repeat(k.length);
  return `${k.slice(0, 4)}••••${k.slice(-4)}`;
}

/** 供应商鉴权展示态（v13 providerCardHtml「鉴权」kv 的真实口径）。 */
export type ProviderAuthState =
  | { kind: "oauth"; label: string; detail: string }
  | { kind: "key"; label: string }
  | { kind: "local"; label: string }
  | { kind: "missing"; label: string };

/**
 * 派生供应商鉴权状态：
 * - oauth：运行时投影带 kind/authType=oauth（真实列表接口当前不下发该字段，仅兼容未来）；
 * - key：已保存 API Key（掩码展示）；
 * - local：无 Key 且 Base URL 指向本机回环（本机免鉴权）；
 * - missing：远程供应商但没有 Key —— 原型显 warn「未配置 Key」，不能误报成「本机免鉴权」。
 */
export function providerAuthState(provider: ProviderExtendedRecord): ProviderAuthState {
  const isOauth = provider.kind === "oauth" || provider.authType === "oauth";
  if (isOauth) {
    // 真实 gateway_providers_list 不返回 OAuth 账号名 / 授权状态，只如实标注类型，不编造账号。
    return { kind: "oauth", label: "OAuth", detail: "账号与授权状态未由列表接口下发" };
  }
  if (provider.apiKey && provider.apiKey.trim()) {
    return { kind: "key", label: `已保存 ${maskApiKey(provider.apiKey)}` };
  }
  let host = "";
  try {
    host = new URL(provider.baseUrl).hostname.toLowerCase();
  } catch {
    host = "";
  }
  const loopback = host === "127.0.0.1" || host === "localhost" || host === "::1" || host === "[::1]";
  if (loopback) return { kind: "local", label: "本机免鉴权" };
  return { kind: "missing", label: "未配置 Key" };
}

/** 真实 apiFormat → 原型协议 chip 文案（OpenAI Chat / Responses / Anthropic）。 */
const API_FORMAT_LABELS: Record<string, string> = {
  "openai-chat": "OpenAI Chat",
  "openai-responses": "Responses",
  anthropic: "Anthropic",
};

/** apiFormat 值 → 协议文案；未知值原样返回。 */
export function apiFormatLabel(apiFormat: string): string {
  return API_FORMAT_LABELS[apiFormat] ?? apiFormat;
}

export function providerProtocolLabel(provider: GatewayProvider): string {
  return apiFormatLabel(provider.apiFormat);
}

/** 测试结果的展示口径（成功/失败色调 + 文案）。 */
export function describeTestResult(result: ProviderTestResult): { tone: "ok" | "bad"; text: string } {
  if (result.ok) return { tone: "ok", text: result.message || "连接成功" };
  return { tone: "bad", text: result.message || "连接失败" };
}

export function formatLatency(latencyMs: number): string {
  return `${Math.max(0, Math.round(latencyMs))} ms`;
}

/** 供应商「上次测试时间」：后端 lastTestedAt（ISO 字符串/时间戳）→ 本地 YYYY-MM-DD HH:mm；空值显示「未测试」。 */
export function formatProviderTestedAt(value: string | number | null | undefined): string {
  if (value === null || value === undefined || value === "") return "未测试";
  const ms = typeof value === "number" ? value : Date.parse(value);
  if (!Number.isFinite(ms)) return String(value);
  const d = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}
