import { describe, expect, it } from "vitest";

import {
  logoGlyphFallback,
  resolveProviderLogoDef,
} from "./providers-logos";

describe("resolveProviderLogoDef · 预设 id 精确命中", () => {
  it("内置预设返回品牌色瓦片，不标记兜底", () => {
    const deepseek = resolveProviderLogoDef({ presetId: "deepseek" });
    expect(deepseek.generic).toBeUndefined();
    expect(deepseek.bg).toBe("#4D6BFE");
    expect(deepseek.glyph).toBe("D");
    expect(deepseek.label).toBe("DeepSeek");

    const anthropic = resolveProviderLogoDef({ presetId: "anthropic" });
    expect(anthropic.generic).toBeUndefined();
    expect(anthropic.bg).toBe("#D97757");
  });

  it("全部 75 条后端预设 id 都能解析到品牌瓦片（无兜底）", () => {
    const presetIds = [
      "anthropic", "openai", "google", "google-vertex", "deepseek", "xai", "meta",
      "moonshot", "moonshot-cn", "kimi-code", "kimi-code-cn", "zhipu", "zai", "minimax",
      "minimax-cn", "stepfun", "stepfun-cn", "xiaomi", "longcat", "teleai",
      "baidu-qianfan", "tencent-cloud", "huaweicloud", "volcengine", "qwen", "qwen-cn",
      "qwen-token-plan", "bailian-token-plan", "alibaba-token-plan", "qwencloud-token-plan",
      "qwencloud", "mistral", "voyage", "groq", "bedrock", "bedrock-mantle", "azure",
      "ollama-cloud", "nous", "typesafe", "bailian-decision", "qwen-decision",
      "volcengine-decision", "openrouter", "vercel", "gmicloud", "nebius", "synthetic",
      "aiand", "opencode-go", "clinepass", "opencode-zen", "kilo", "commandcode", "together",
      "fireworks", "fireworks-nexus", "siliconflow", "nvidia", "modelscope", "aihubmix",
      "pipellm", "302ai", "cherryin", "yylx", "aigocode", "vercel-jev", "cloudflare-jev",
      "ollama", "lmstudio", "omlx", "gpustack", "mlx-serve", "llamacpp", "remote-magpie",
    ];
    expect(presetIds).toHaveLength(75);
    for (const id of presetIds) {
      const def = resolveProviderLogoDef({ presetId: id });
      expect(def.generic, `预设 ${id} 不应兜底`).toBeUndefined();
    }
  });
});

describe("resolveProviderLogoDef · 名称 / 主机名关键词", () => {
  it("按名称识别 Kimi / DeepSeek 等厂商", () => {
    expect(resolveProviderLogoDef({ name: "Kimi 国内" }).bg).toBe("#15181D");
    expect(resolveProviderLogoDef({ name: "DeepSeek 备用" }).bg).toBe("#4D6BFE");
  });

  it("按 Base URL 主机名识别厂商", () => {
    expect(
      resolveProviderLogoDef({ name: "自定义", baseUrl: "https://api.deepseek.com/v1" }).bg,
    ).toBe("#4D6BFE");
    expect(
      resolveProviderLogoDef({ name: "自定义", baseUrl: "https://api.moonshot.cn/v1" }).bg,
    ).toBe("#15181D");
  });

  it("自定义未知供应商返回兜底图标，monogram 取名称首字符", () => {
    const def = resolveProviderLogoDef({ name: "Acme Relay", baseUrl: "https://api.acme.io/v1" });
    expect(def.generic).toBe(true);
    expect(def.glyph).toBe("A");
    expect(def.label).toBe("Acme Relay");
  });

  it("空名称兜底 monogram 为间隔符，标签为通用文案", () => {
    const def = resolveProviderLogoDef({});
    expect(def.generic).toBe(true);
    expect(def.glyph).toBe("·");
    expect(def.label).toBe("自定义供应商");
  });
});

describe("logoGlyphFallback", () => {
  it("拉丁字母大写首字母，CJK 取单字，空串返回间隔符", () => {
    expect(logoGlyphFallback("deepseek")).toBe("D");
    expect(logoGlyphFallback("小米 MiMo")).toBe("小");
    expect(logoGlyphFallback("")).toBe("·");
    expect(logoGlyphFallback("   ")).toBe("·");
  });
});
