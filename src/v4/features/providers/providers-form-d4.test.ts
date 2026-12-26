// D4 供应商表单：多协议槽位 / 代理 / 模型过滤与映射的纯逻辑测试。
// 权威后端逻辑在 crates/buddy-switch-core/src/modules/providers.rs（cargo test 覆盖）；
// 本文件只覆盖前端表单态、校验与保存载荷折叠，保证抽屉交互不回归。
import { describe, expect, it } from "vitest";

import type { GatewayProvider } from "@/lib/api/providers";
import {
  applyModelFiltersPreview,
  buildModelFiltersPayload,
  buildSavePayload,
  buildSlotsPayload,
  emptyForm,
  formFromProvider,
  parseFilterPatterns,
  presetToForm,
  validateFilterPatterns,
  validateModelMappings,
  validateProxyUrl,
  validateSlots,
} from "./providers-form";

describe("D4 表单默认值与回填", () => {
  it("emptyForm 带齐槽位 / 代理 / 过滤默认空态", () => {
    const form = emptyForm();
    expect(form.slots).toEqual({
      responses: { baseUrl: "", modelsUrl: "", apiKey: "" },
      anthropic: { baseUrl: "", modelsUrl: "", apiKey: "" },
      gemini: { baseUrl: "", modelsUrl: "", apiKey: "" },
    });
    expect(form.proxyUrl).toBe("");
    expect(form.modelIncludeText).toBe("");
    expect(form.modelExcludeText).toBe("");
    expect(form.modelMappings).toEqual([]);
  });

  it("formFromProvider 回填 slots / proxyUrl / modelFilters（槽位 Key 不回显）", () => {
    const provider = {
      id: "p1",
      name: "n",
      baseUrl: "https://api.x.com/v1",
      apiKey: "sk-secret",
      apiFormat: "anthropic",
      models: ["a"],
      enabled: true,
      slots: {
        anthropic: { baseUrl: "https://api.anthropic.com", apiKey: "sk-ant" },
        gemini: { baseUrl: "https://g.example.com/v1beta" },
      },
      proxyUrl: "socks5://127.0.0.1:1080",
      modelFilters: {
        include: ["gpt-*"],
        exclude: ["*-mini"],
        mappings: { "old-id": "new-id" },
      },
    } as unknown as GatewayProvider;
    const form = formFromProvider(provider);
    expect(form.slots.anthropic.baseUrl).toBe("https://api.anthropic.com");
    // 槽位独立 Key 与主 Key 一样不回显，留空表示不修改。
    expect(form.slots.anthropic.apiKey).toBe("");
    expect(form.slots.gemini.baseUrl).toBe("https://g.example.com/v1beta");
    expect(form.proxyUrl).toBe("socks5://127.0.0.1:1080");
    expect(form.modelIncludeText).toBe("gpt-*");
    expect(form.modelExcludeText).toBe("*-mini");
    expect(form.modelMappings).toHaveLength(1);
    expect(form.modelMappings[0]).toMatchObject({ from: "old-id", to: "new-id" });
  });

  it("presetToForm 重置 D4 高级字段，避免上一次编辑残留", () => {
    const form = presetToForm({
      id: "openai",
      name: "OpenAI",
      baseUrl: "https://api.openai.com/v1",
      apiFormat: "openai-chat",
      defaultModels: ["gpt-4o"],
      category: "vendor",
    });
    expect(form.slots.responses).toEqual({ baseUrl: "", modelsUrl: "", apiKey: "" });
    expect(form.proxyUrl).toBe("");
    expect(form.modelIncludeText).toBe("");
    expect(form.modelMappings).toEqual([]);
  });
});

describe("D4 校验", () => {
  it("validateProxyUrl 接受 http/https/socks5/socks5h 与 userinfo，拒绝非法协议", () => {
    expect(validateProxyUrl("http://127.0.0.1:7890")).toBeNull();
    expect(validateProxyUrl("https://proxy.example.com:8443")).toBeNull();
    expect(validateProxyUrl("socks5://127.0.0.1:1080")).toBeNull();
    expect(validateProxyUrl("socks5h://127.0.0.1:1080")).toBeNull();
    expect(validateProxyUrl("socks5h://user:pass@[::1]:1080")).toBeNull();
    expect(validateProxyUrl("http://user:pass@proxy:3128")).toBeNull();
    expect(validateProxyUrl("")).toBeNull();
    expect(validateProxyUrl("ftp://proxy.example.com")).toContain("协议");
    expect(validateProxyUrl("socks4://127.0.0.1:1080")).toContain("协议");
    expect(validateProxyUrl("not-a-url")).toContain("无效");
    // WHATWG URL 对无主机的 http:// 直接抛错，归入「无效」而非主机名分支。
    expect(validateProxyUrl("http://")).toContain("无效");
  });

  it("validateSlots 校验槽位 URL 协议 / 主机 / 凭据与 Key 长度", () => {
    const valid = emptyForm().slots;
    valid.anthropic.baseUrl = "https://api.anthropic.com";
    valid.gemini.modelsUrl = "https://g.example.com/v1beta/models";
    expect(validateSlots(valid)).toBeNull();

    const badScheme = emptyForm().slots;
    badScheme.responses.baseUrl = "ftp://x.com";
    expect(validateSlots(badScheme)).toContain("http");

    const withCreds = emptyForm().slots;
    withCreds.gemini.baseUrl = "https://u:p@g.example.com";
    expect(validateSlots(withCreds)).toContain("用户名/密码");

    const longKey = emptyForm().slots;
    longKey.anthropic.apiKey = "k".repeat(257);
    expect(validateSlots(longKey)).toContain("256");
  });

  it("validateModelMappings 要求源/目标成对且限条数", () => {
    expect(validateModelMappings([])).toBeNull();
    expect(
      validateModelMappings([{ id: "1", from: "a", to: "b" }]),
    ).toBeNull();
    expect(
      validateModelMappings([{ id: "1", from: "a", to: "" }]),
    ).toContain("源模型与目标模型");
    const tooMany = Array.from({ length: 129 }, (_, i) => ({
      id: `m-${i}`,
      from: `a${i}`,
      to: `b${i}`,
    }));
    expect(validateModelMappings(tooMany)).toContain("128");
  });

  it("validateFilterPatterns 限制条数与单条长度", () => {
    expect(validateFilterPatterns("gpt-*\ndeepseek-*", "白名单")).toBeNull();
    const tooMany = Array.from({ length: 65 }, (_, i) => `m${i}*`).join("\n");
    expect(validateFilterPatterns(tooMany, "白名单")).toContain("64");
    expect(validateFilterPatterns("x".repeat(101), "黑名单")).toContain("100");
  });

  it("parseFilterPatterns 支持换行/逗号/分号并去重", () => {
    expect(parseFilterPatterns("a*, b*；c*\na*")).toEqual(["a*", "b*", "c*"]);
  });
});

describe("D4 保存载荷折叠", () => {
  it("buildSlotsPayload 只保留非空槽位，全空返回 null", () => {
    const empty = emptyForm();
    expect(buildSlotsPayload(empty.slots)).toBeNull();

    const slots = emptyForm().slots;
    slots.anthropic.baseUrl = "https://api.anthropic.com";
    slots.anthropic.apiKey = "sk-ant";
    slots.gemini.modelsUrl = "https://g.example.com/v1beta/models";
    const payload = buildSlotsPayload(slots);
    expect(payload).toEqual({
      anthropic: { baseUrl: "https://api.anthropic.com", apiKey: "sk-ant" },
      gemini: { modelsUrl: "https://g.example.com/v1beta/models" },
    });
  });

  it("buildModelFiltersPayload 折叠 include/exclude/mappings，全空返回 null", () => {
    const form = emptyForm();
    expect(buildModelFiltersPayload(form)).toBeNull();
    form.modelIncludeText = "gpt-*";
    form.modelExcludeText = "*-mini";
    form.modelMappings = [{ id: "m1", from: "old", to: "new" }];
    expect(buildModelFiltersPayload(form)).toEqual({
      include: ["gpt-*"],
      exclude: ["*-mini"],
      mappings: { old: "new" },
    });
  });

  it("buildSavePayload 提交 slots/proxyUrl/modelFilters，空值显式 null 清除", () => {
    const form = emptyForm();
    form.name = "测试供应商";
    form.baseUrl = "https://api.x.com/v1";
    form.proxyUrl = "  ";
    const payload = buildSavePayload(form, "p1");
    expect(payload.id).toBe("p1");
    expect(payload.slots).toBeNull();
    expect(payload.proxyUrl).toBeNull();
    expect(payload.modelFilters).toBeNull();

    form.proxyUrl = "http://127.0.0.1:7890";
    form.slots.anthropic.baseUrl = "https://api.anthropic.com";
    form.modelIncludeText = "gpt-*";
    const payload2 = buildSavePayload(form, null);
    expect(payload2.proxyUrl).toBe("http://127.0.0.1:7890");
    expect(payload2.slots).toEqual({ anthropic: { baseUrl: "https://api.anthropic.com" } });
    expect(payload2.modelFilters).toEqual({ include: ["gpt-*"] });
    expect(payload2.id).toBeUndefined();
  });
});

describe("D4 前端过滤预览（core 同口径镜像）", () => {
  it("include 白名单 → exclude 黑名单 → 映射 → 去重保序", () => {
    const models = ["gpt-4o", "gpt-4o-mini", "deepseek-chat", "img-gen", "gpt-4o"];
    const result = applyModelFiltersPreview(models, {
      include: ["gpt-*", "deepseek-*"],
      exclude: ["*-mini"],
      mappings: { "deepseek-chat": "ds-chat" },
    });
    expect(result).toEqual(["gpt-4o", "ds-chat"]);
  });

  it("无过滤配置时原样返回（含重复，拉取层已去重）", () => {
    const models = ["a", "b"];
    expect(applyModelFiltersPreview(models, null)).toEqual(models);
    expect(applyModelFiltersPreview(models, {})).toEqual(models);
  });

  it("通配大小写不敏感", () => {
    expect(applyModelFiltersPreview(["DeepSeek-Chat"], { include: ["deepseek-*"] })).toEqual([
      "DeepSeek-Chat",
    ]);
  });
});
