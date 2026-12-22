// §C 供应商品牌 logo 瓦片：内置预设厂商的品牌色 + 简化 monogram 徽记，以及未知 / 自定义兜底。
//
// 不引外链图片、不盗用复杂商标原图：每个厂商用品牌色圆角瓦片 + 首字母 / 单字 monogram，
// 风格与插件侧 `.agp-logo` 瓦片观感统一。
//
// 匹配顺序：预设 id 精确命中 → 名称关键词 → Base URL 主机名关键词 → 通用兜底图标。

import { memo } from "react";

import { cn } from "@/lib/utils";

/** 一条 logo 瓦片定义。 */
export interface ProviderLogoDef {
  /** 瓦片背景（品牌色 hex；兜底使用 CSS 变量）。 */
  bg: string;
  /** monogram 前景色。 */
  fg: string;
  /** 瓦片内字符（1–2 字母或单字）。 */
  glyph: string;
  /** 可读名称（aria-label / title）。 */
  label: string;
  /** 通用兜底（非品牌预设）时为 true。 */
  generic?: boolean;
}

/** 预设 id → 品牌瓦片。覆盖后端 `providers_presets.rs` 全量 75 条预设。 */
const BRAND_LOGOS: Record<string, ProviderLogoDef> = {
  // ---- 厂商 ----
  anthropic: { bg: "#D97757", fg: "#FFFFFF", glyph: "A", label: "Anthropic" },
  openai: { bg: "#10A37F", fg: "#FFFFFF", glyph: "O", label: "OpenAI" },
  google: { bg: "#4285F4", fg: "#FFFFFF", glyph: "G", label: "Google Gemini" },
  "google-vertex": { bg: "#34A853", fg: "#FFFFFF", glyph: "V", label: "Google Vertex AI" },
  deepseek: { bg: "#4D6BFE", fg: "#FFFFFF", glyph: "D", label: "DeepSeek" },
  xai: { bg: "#15181D", fg: "#FFFFFF", glyph: "X", label: "xAI" },
  meta: { bg: "#0081FB", fg: "#FFFFFF", glyph: "M", label: "Meta Model API" },
  moonshot: { bg: "#15181D", fg: "#FFFFFF", glyph: "K", label: "Kimi" },
  "moonshot-cn": { bg: "#15181D", fg: "#FFFFFF", glyph: "K", label: "Kimi (China)" },
  "kimi-code": { bg: "#15181D", fg: "#FFFFFF", glyph: "K", label: "Kimi Code" },
  "kimi-code-cn": { bg: "#15181D", fg: "#FFFFFF", glyph: "K", label: "Kimi Code (China)" },
  zhipu: { bg: "#3B6FE0", fg: "#FFFFFF", glyph: "智", label: "Zhipu GLM" },
  zai: { bg: "#6B4EFF", fg: "#FFFFFF", glyph: "Z", label: "Z.ai" },
  minimax: { bg: "#FF5C5C", fg: "#FFFFFF", glyph: "M", label: "MiniMax" },
  "minimax-cn": { bg: "#FF5C5C", fg: "#FFFFFF", glyph: "M", label: "MiniMax (China)" },
  stepfun: { bg: "#2F7CF6", fg: "#FFFFFF", glyph: "S", label: "StepFun" },
  "stepfun-cn": { bg: "#2F7CF6", fg: "#FFFFFF", glyph: "S", label: "StepFun (China)" },
  xiaomi: { bg: "#FF6900", fg: "#FFFFFF", glyph: "米", label: "Xiaomi MiMo" },
  longcat: { bg: "#2BB673", fg: "#FFFFFF", glyph: "L", label: "LongCat" },
  teleai: { bg: "#0066FF", fg: "#FFFFFF", glyph: "T", label: "TeleAI" },
  "baidu-qianfan": { bg: "#2932E1", fg: "#FFFFFF", glyph: "百", label: "Baidu Qianfan" },
  "tencent-cloud": { bg: "#0052D9", fg: "#FFFFFF", glyph: "腾", label: "Tencent Cloud" },
  huaweicloud: { bg: "#C7000B", fg: "#FFFFFF", glyph: "华", label: "Huawei Cloud MaaS" },
  volcengine: { bg: "#1664FF", fg: "#FFFFFF", glyph: "火", label: "Volcengine Ark" },
  qwen: { bg: "#615CED", fg: "#FFFFFF", glyph: "Q", label: "Qwen" },
  "qwen-cn": { bg: "#615CED", fg: "#FFFFFF", glyph: "Q", label: "Qwen (China)" },
  "qwen-token-plan": { bg: "#615CED", fg: "#FFFFFF", glyph: "Q", label: "Qwen Token Plan" },
  "bailian-token-plan": { bg: "#615CED", fg: "#FFFFFF", glyph: "Q", label: "Bailian Token Plan" },
  "alibaba-token-plan": { bg: "#615CED", fg: "#FFFFFF", glyph: "Q", label: "Alibaba Cloud Token Plan" },
  "qwencloud-token-plan": { bg: "#615CED", fg: "#FFFFFF", glyph: "Q", label: "Qwen Cloud Token Plan" },
  qwencloud: { bg: "#615CED", fg: "#FFFFFF", glyph: "Q", label: "Qwen Cloud" },
  mistral: { bg: "#FF7000", fg: "#FFFFFF", glyph: "M", label: "Mistral" },
  voyage: { bg: "#00B8A9", fg: "#FFFFFF", glyph: "V", label: "Voyage AI" },
  groq: { bg: "#F55036", fg: "#FFFFFF", glyph: "G", label: "Groq" },
  bedrock: { bg: "#FF9900", fg: "#1A1A1A", glyph: "B", label: "Amazon Bedrock" },
  "bedrock-mantle": { bg: "#FF9900", fg: "#1A1A1A", glyph: "B", label: "Amazon Bedrock (Mantle)" },
  azure: { bg: "#0078D4", fg: "#FFFFFF", glyph: "Az", label: "Azure OpenAI" },
  "ollama-cloud": { bg: "#24292F", fg: "#FFFFFF", glyph: "O", label: "Ollama Cloud" },
  nous: { bg: "#7C3AED", fg: "#FFFFFF", glyph: "N", label: "Nous Portal" },
  typesafe: { bg: "#222222", fg: "#FFFFFF", glyph: "TS", label: "TypeSafe Jev" },
  "bailian-decision": { bg: "#615CED", fg: "#FFFFFF", glyph: "Q", label: "Bailian Decision Model" },
  "qwen-decision": { bg: "#615CED", fg: "#FFFFFF", glyph: "Q", label: "Qwen Decision Model" },
  "volcengine-decision": { bg: "#1664FF", fg: "#FFFFFF", glyph: "火", label: "Volcengine Ark Decision" },

  // ---- 聚合 / 中转 ----
  openrouter: { bg: "#6670EF", fg: "#FFFFFF", glyph: "OR", label: "OpenRouter" },
  vercel: { bg: "#15181D", fg: "#FFFFFF", glyph: "V", label: "Vercel AI Gateway" },
  gmicloud: { bg: "#7C5CFF", fg: "#FFFFFF", glyph: "G", label: "GMI Cloud" },
  nebius: { bg: "#2B5FDF", fg: "#FFFFFF", glyph: "N", label: "Nebius Token Factory" },
  synthetic: { bg: "#10B981", fg: "#1A1A1A", glyph: "S", label: "Synthetic" },
  aiand: { bg: "#E879F9", fg: "#1A1A1A", glyph: "A", label: "ai&" },
  "opencode-go": { bg: "#0D9488", fg: "#FFFFFF", glyph: "OC", label: "OpenCode Go" },
  clinepass: { bg: "#38BDF8", fg: "#1A1A1A", glyph: "CP", label: "ClinePass" },
  "opencode-zen": { bg: "#0D9488", fg: "#FFFFFF", glyph: "OC", label: "OpenCode Zen" },
  kilo: { bg: "#F97316", fg: "#FFFFFF", glyph: "K", label: "Kilo Gateway" },
  commandcode: { bg: "#64748B", fg: "#FFFFFF", glyph: "CC", label: "Command Code" },
  together: { bg: "#0F766E", fg: "#FFFFFF", glyph: "To", label: "Together AI" },
  fireworks: { bg: "#F43F5E", fg: "#FFFFFF", glyph: "FW", label: "Fireworks" },
  "fireworks-nexus": { bg: "#F43F5E", fg: "#FFFFFF", glyph: "FW", label: "Fireworks Nexus" },
  siliconflow: { bg: "#6366F1", fg: "#FFFFFF", glyph: "SF", label: "SiliconFlow" },
  nvidia: { bg: "#76B900", fg: "#1A1A1A", glyph: "NV", label: "NVIDIA NIM" },
  modelscope: { bg: "#FF6A00", fg: "#FFFFFF", glyph: "MS", label: "ModelScope" },
  aihubmix: { bg: "#0EA5E9", fg: "#FFFFFF", glyph: "AH", label: "AiHubMix" },
  pipellm: { bg: "#14B8A6", fg: "#1A1A1A", glyph: "PL", label: "PipeLLM" },
  "302ai": { bg: "#EF4444", fg: "#FFFFFF", glyph: "302", label: "302.AI" },
  cherryin: { bg: "#E11D48", fg: "#FFFFFF", glyph: "CH", label: "CherryIN" },
  yylx: { bg: "#0EA5E9", fg: "#FFFFFF", glyph: "鱼", label: "鱼鱼连线" },
  aigocode: { bg: "#8B5CF6", fg: "#FFFFFF", glyph: "AG", label: "AIGoCode" },
  "vercel-jev": { bg: "#15181D", fg: "#FFFFFF", glyph: "V", label: "Jev · Vercel AI Gateway" },
  "cloudflare-jev": { bg: "#F48120", fg: "#1A1A1A", glyph: "CF", label: "Cloudflare Workers AI · Jev, Clef" },

  // ---- 本机服务 ----
  ollama: { bg: "#24292F", fg: "#FFFFFF", glyph: "O", label: "Ollama" },
  lmstudio: { bg: "#4A90D9", fg: "#FFFFFF", glyph: "LM", label: "LM Studio" },
  omlx: { bg: "#15181D", fg: "#FFFFFF", glyph: "ML", label: "oMLX" },
  gpustack: { bg: "#64748B", fg: "#FFFFFF", glyph: "GP", label: "GPUStack" },
  "mlx-serve": { bg: "#333333", fg: "#FFFFFF", glyph: "MX", label: "MLX-Serve" },
  llamacpp: { bg: "#8B5E3C", fg: "#FFFFFF", glyph: "ll", label: "llama.cpp" },
  "remote-magpie": { bg: "#6B7280", fg: "#FFFFFF", glyph: "RM", label: "Remote magpie" },
};

/** 名称 / 主机名关键词 → 品牌瓦片（自定义供应商按名称或地址识别）。 */
const KEYWORD_LOGOS: Array<{ keywords: string[]; def: ProviderLogoDef }> = [
  { keywords: ["anthropic", "claude"], def: BRAND_LOGOS.anthropic },
  { keywords: ["openai", "gpt", "chatgpt"], def: BRAND_LOGOS.openai },
  { keywords: ["gemini", "google", "vertex", "aiplatform", "googleapis"], def: BRAND_LOGOS.google },
  { keywords: ["deepseek"], def: BRAND_LOGOS.deepseek },
  { keywords: ["xai", "x.ai", "grok"], def: BRAND_LOGOS.xai },
  { keywords: ["meta", "llama", "meta.ai"], def: BRAND_LOGOS.meta },
  { keywords: ["moonshot", "kimi"], def: BRAND_LOGOS.moonshot },
  { keywords: ["zhipu", "bigmodel", "glm"], def: BRAND_LOGOS.zhipu },
  { keywords: ["z.ai", "zai"], def: BRAND_LOGOS.zai },
  { keywords: ["minimax"], def: BRAND_LOGOS.minimax },
  { keywords: ["stepfun", "step_plan"], def: BRAND_LOGOS.stepfun },
  { keywords: ["xiaomi", "mimo", "xiaomimimo"], def: BRAND_LOGOS.xiaomi },
  { keywords: ["longcat"], def: BRAND_LOGOS.longcat },
  { keywords: ["teleai", "telechat"], def: BRAND_LOGOS.teleai },
  { keywords: ["baidu", "qianfan", "baidubce"], def: BRAND_LOGOS["baidu-qianfan"] },
  { keywords: ["tencent", "tencentmaas"], def: BRAND_LOGOS["tencent-cloud"] },
  { keywords: ["huawei", "modelarts", "huaweicloud"], def: BRAND_LOGOS.huaweicloud },
  { keywords: ["volc", "ark", "volces", "volcengine"], def: BRAND_LOGOS.volcengine },
  {
    keywords: ["qwen", "dashscope", "aliyun", "alibaba", "qwencloud", "qianwen", "bailian", "maas.aliyun"],
    def: BRAND_LOGOS.qwen,
  },
  { keywords: ["mistral"], def: BRAND_LOGOS.mistral },
  { keywords: ["voyage"], def: BRAND_LOGOS.voyage },
  { keywords: ["groq"], def: BRAND_LOGOS.groq },
  { keywords: ["bedrock", "amazonaws"], def: BRAND_LOGOS.bedrock },
  { keywords: ["azure", "openai.azure"], def: BRAND_LOGOS.azure },
  { keywords: ["ollama"], def: BRAND_LOGOS.ollama },
  { keywords: ["nous", "nousresearch"], def: BRAND_LOGOS.nous },
  { keywords: ["openrouter"], def: BRAND_LOGOS.openrouter },
  { keywords: ["siliconflow"], def: BRAND_LOGOS.siliconflow },
  { keywords: ["nvidia", "integrate.api.nvidia"], def: BRAND_LOGOS.nvidia },
  { keywords: ["modelscope"], def: BRAND_LOGOS.modelscope },
  { keywords: ["lmstudio"], def: BRAND_LOGOS.lmstudio },
  { keywords: ["llama"], def: BRAND_LOGOS.llamacpp },
];

function hostOf(baseUrl?: string): string {
  if (!baseUrl) return "";
  try {
    return new URL(baseUrl).hostname.toLowerCase();
  } catch {
    return baseUrl.toLowerCase();
  }
}

function matchKeyword(haystack: string): ProviderLogoDef | null {
  const text = haystack.toLowerCase();
  for (const entry of KEYWORD_LOGOS) {
    if (entry.keywords.some((keyword) => text.includes(keyword))) return entry.def;
  }
  return null;
}

export interface ProviderLogoInput {
  presetId?: string | null;
  name?: string;
  baseUrl?: string;
}

/** 取名称首字符作为兜底 monogram（CJK 取单字，拉丁取首字母大写）。 */
export function logoGlyphFallback(name?: string): string {
  const trimmed = (name ?? "").trim();
  if (!trimmed) return "·";
  const first = trimmed[0];
  return /[A-Za-z0-9]/.test(first) ? first.toUpperCase() : first;
}

/**
 * 解析供应商 logo 瓦片定义。
 * 品牌命中时返回品牌色瓦片；未命中返回通用兜底（背景 / 前景走 CSS 变量，monogram 取名称首字符）。
 */
export function resolveProviderLogoDef(input: ProviderLogoInput): ProviderLogoDef {
  const presetId = (input.presetId ?? "").trim();
  if (presetId && BRAND_LOGOS[presetId]) return BRAND_LOGOS[presetId];

  const name = (input.name ?? "").trim();
  const host = hostOf(input.baseUrl);
  const matched = matchKeyword(`${name} ${host}`);
  if (matched) return matched;

  return {
    bg: "var(--accent)",
    fg: "var(--muted-fg)",
    glyph: logoGlyphFallback(name),
    label: name || "自定义供应商",
    generic: true,
  };
}

export interface ProviderLogoProps extends ProviderLogoInput {
  /** 瓦片边长（px）。默认 30，与原 `.pv-mark` 尺寸一致。 */
  size?: number;
  className?: string;
  /** 关闭 / 置灰态：降透明。 */
  dimmed?: boolean;
  /** 传入则覆盖 aria-label / title；不传时用解析出的名称。 */
  title?: string;
  /** O6：自定义 Logo data URI（`data:image/png;base64,…`）；存在时优先渲染图片，否则回退品牌瓦片。 */
  logoDataUrl?: string | null;
}

export const ProviderLogo = memo(function ProviderLogo({
  presetId,
  name,
  baseUrl,
  size = 30,
  className,
  dimmed = false,
  title,
  logoDataUrl,
}: ProviderLogoProps) {
  const def = resolveProviderLogoDef({ presetId, name, baseUrl });
  const label = title ?? def.label;
  const radius = Math.round(size * 0.32);
  return (
    <span
      className={cn(
        "pv-logo",
        def.generic && "is-generic",
        dimmed && "is-off",
        logoDataUrl && "has-custom-image",
        className,
      )}
      style={{
        width: size,
        height: size,
        background: logoDataUrl ? "transparent" : def.bg,
        color: def.fg,
        fontSize: Math.round(size * 0.38),
        borderRadius: radius,
        overflow: "hidden",
      }}
      role="img"
      aria-label={label}
      title={label}
      data-role="provider-logo"
    >
      {logoDataUrl ? (
        <img
          src={logoDataUrl}
          alt={label}
          width={size}
          height={size}
          style={{ width: size, height: size, objectFit: "cover", display: "block", borderRadius: radius }}
          data-role="provider-logo-img"
        />
      ) : (
        def.glyph
      )}
    </span>
  );
});
