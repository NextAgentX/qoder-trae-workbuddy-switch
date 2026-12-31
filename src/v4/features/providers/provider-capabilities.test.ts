// P3 供应商能力域（9 个扩展子对象 + Key 池）前端纯函数测试。
// 设计依据：docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md §5.5 / §5.8 / §7.3。
// 覆盖：manifest 完整性 / 点路径读写 / 草稿→载荷 / 轻校验 / Key 池清洗 / 生效预览 / 表单集成。
import { describe, expect, it } from "vitest";

import type { GatewayProvider, ResolvedProvider } from "@/lib/api/providers";
import {
  PROVIDER_CAPABILITY_MANIFEST,
  PROVIDER_EXTENSION_DOMAINS,
  PHASE_DESCRIPTION,
  capabilityFieldsByGroup,
  capabilityLabel,
  capabilityPhaseLabel,
  cleanProviderKeyRecord,
  emptyProviderExtensions,
  extensionsFromProvider,
  extensionsToPayload,
  keyValueToText,
  parseCapabilityNumber,
  parseKeyValueText,
  parseTriState,
  readCapabilityValue,
  resolvedCatalogPreview,
  resolvedIdentityPreview,
  resolvedKeysPreview,
  resolvedRoutingPreview,
  triStateValue,
  validateExtensionDraft,
  writeCapabilityValue,
} from "./provider-capabilities";
import { buildSavePayload, emptyForm, formFromProvider, validateProviderForm } from "./providers-form";

describe("P3 capability manifest", () => {
  it("列出 100 字段（含 peakPricing）/ 10 个能力域 / key 唯一，且 5 个段分组都有可渲染字段", () => {
    expect(PROVIDER_CAPABILITY_MANIFEST).toHaveLength(100);
    const keys = PROVIDER_CAPABILITY_MANIFEST.map((f) => f.key);
    expect(new Set(keys).size).toBe(keys.length);
    const domains = new Set(PROVIDER_CAPABILITY_MANIFEST.map((f) => f.domain));
    expect(domains.size).toBe(10);
    expect(PROVIDER_EXTENSION_DOMAINS).toHaveLength(9);
    for (const group of ["identity", "catalog", "keys", "accountPool", "routing"] as const) {
      expect(capabilityFieldsByGroup(group).length).toBeGreaterThan(0);
    }
  });

  it("keys.* 字段都在 keys 组内（供 ProviderKeysEditor 渲染，不混进通用字段区）", () => {
    const keyFields = PROVIDER_CAPABILITY_MANIFEST.filter((f) => f.key.startsWith("keys."));
    expect(keyFields.length).toBeGreaterThan(0);
    expect(keyFields.every((f) => f.group === "keys" && f.domain === "keys")).toBe(true);
    expect(capabilityLabel("limits.maxConcurrency")).toBe("最大并发");
  });

  it("P6：6 条新能力（transport.resolve/addresses + pricing 4 项）带 P6 阶段、gatewayHook 与真实测试名", () => {
    const expected: Array<[string, string]> = [
      ["transport.resolve", "keyValue"],
      ["transport.addresses", "tags"],
      ["pricing.topUpRate", "number"],
      ["pricing.keyPriceRates", "keyValue"],
      ["pricing.keyRateFactors", "keyValue"],
      ["pricing.endpointPriceRates", "keyValue"],
    ];
    for (const [key, control] of expected) {
      const field = PROVIDER_CAPABILITY_MANIFEST.find((f) => f.key === key);
      expect(field, key).toBeDefined();
      expect(field!.phase, key).toBe("P6");
      expect(field!.control, key).toBe(control);
      expect(field!.gatewayHook, key).toBeTruthy();
      expect(field!.testName, key).toMatch(/^provider_record_p6_/);
    }
    expect(PROVIDER_CAPABILITY_MANIFEST.every((f) => ["P3", "P4", "P5", "P6"].includes(f.phase))).toBe(true);
    expect(capabilityPhaseLabel("P6")).toContain("P6");
    expect(PHASE_DESCRIPTION.P6).toContain("网关");
  });
});

describe("P3 点路径读写与草稿 → 载荷", () => {
  it("writeCapabilityValue 不可变写、保留 false/0、undefined 删除键", () => {
    const base = emptyProviderExtensions();
    const next = writeCapabilityValue(base, "limits.maxConcurrency", 12);
    expect(base.limits.maxConcurrency).toBeUndefined();
    expect(readCapabilityValue(next, "limits.maxConcurrency")).toBe(12);

    const nested = writeCapabilityValue(next, "quota.balanceProbe.url", "https://api.example.com/balance");
    expect(nested.quota.balanceProbe?.url).toBe("https://api.example.com/balance");
    expect(readCapabilityValue(nested, "limits.maxConcurrency")).toBe(12);

    const withFalse = writeCapabilityValue(nested, "meta.hidden", false);
    expect(readCapabilityValue(withFalse, "meta.hidden")).toBe(false);

    const removed = writeCapabilityValue(withFalse, "meta.hidden", undefined);
    expect(readCapabilityValue(removed, "meta.hidden")).toBeUndefined();
    expect("hidden" in removed.meta).toBe(false);
  });

  it("extensionsToPayload：空域提交 null 显式清除；非空域剪枝空白但保留 false/0", () => {
    const payload = extensionsToPayload(emptyProviderExtensions());
    for (const domain of PROVIDER_EXTENSION_DOMAINS) {
      expect(payload[domain]).toBeNull();
    }
    const ext = emptyProviderExtensions();
    ext.catalog = { listOff: false, picked: ["gpt-4o", " "], refreshEverySec: 0 };
    ext.limits = { maxConcurrency: 16, maxRpm: 0 };
    const out = extensionsToPayload(ext);
    expect(out.catalog).toEqual({ listOff: false, picked: ["gpt-4o"], refreshEverySec: 0 });
    expect(out.limits).toEqual({ maxConcurrency: 16, maxRpm: 0 });
    expect(out.meta).toBeNull();
  });

  it("P6：extensionsToPayload 保留 pricing/transport 新字段（含 0 值），空域仍提交 null", () => {
    const ext = emptyProviderExtensions();
    ext.pricing = {
      priceRate: 1.5,
      topUpRate: 2,
      keyPriceRates: { k1: 0.8 },
      keyRateFactors: { k1: 0.5 },
      endpointPriceRates: { chat: 1.1 },
    };
    ext.transport = {
      resolve: { "api.example.com": ["127.0.0.1:8443", "dns:api.example.com"] },
      addresses: ["https://backup.example.com/v1"],
    };
    const out = extensionsToPayload(ext);
    expect(out.pricing).toEqual({
      priceRate: 1.5,
      topUpRate: 2,
      keyPriceRates: { k1: 0.8 },
      keyRateFactors: { k1: 0.5 },
      endpointPriceRates: { chat: 1.1 },
    });
    expect(out.transport).toEqual({
      resolve: { "api.example.com": ["127.0.0.1:8443", "dns:api.example.com"] },
      addresses: ["https://backup.example.com/v1"],
    });
    expect(out.meta).toBeNull();

    const zero = emptyProviderExtensions();
    zero.pricing = { topUpRate: 0, keyPriceRates: { k1: 0 } };
    expect(extensionsToPayload(zero).pricing).toEqual({ topUpRate: 0, keyPriceRates: { k1: 0 } });

    const fromProvider = extensionsFromProvider({
      id: "p6",
      pricing: ext.pricing,
      transport: ext.transport,
    } as unknown as GatewayProvider);
    expect(fromProvider.pricing.topUpRate).toBe(2);
    expect(fromProvider.transport.resolve?.["api.example.com"]).toEqual(["127.0.0.1:8443", "dns:api.example.com"]);
    expect(fromProvider.transport.addresses).toEqual(["https://backup.example.com/v1"]);
  });

  it("extensionsFromProvider 深拷贝 9 个域，不带入 resolved 等只读投影", () => {
    const provider = {
      id: "p1",
      meta: { website: "https://example.com" },
      limits: { maxConcurrency: 4 },
      resolved: { proxy: "http://127.0.0.1:7890" },
    } as unknown as GatewayProvider;
    const ext = extensionsFromProvider(provider);
    expect(ext.meta.website).toBe("https://example.com");
    expect(ext.limits.maxConcurrency).toBe(4);
    expect((ext as unknown as Record<string, unknown>).resolved).toBeUndefined();
    ext.meta.website = "https://changed.example.com";
    expect(provider.meta?.website).toBe("https://example.com");
  });
});

describe("P3 前端轻校验 validateExtensionDraft", () => {
  it("空草稿通过；非法 URL / method / billing / 数值范围报错并带 manifest 字段 key", () => {
    expect(validateExtensionDraft(emptyProviderExtensions())).toEqual({});
    const ext = emptyProviderExtensions();
    ext.meta = { website: "ftp://bad" };
    ext.quota = { balanceProbe: { method: "DELETE" } };
    ext.pricing = { billing: "monthly" };
    ext.limits = { maxConcurrency: 0 };
    ext.failover = { firstTokenTimeoutMs: 50 };
    const errors = validateExtensionDraft(ext);
    expect(Object.keys(errors).sort()).toEqual([
      "failover.firstTokenTimeoutMs",
      "limits.maxConcurrency",
      "meta.website",
      "pricing.billing",
      "quota.balanceProbe.method",
    ]);
  });
});

describe("P3 Key 池清洗 cleanProviderKeyRecord", () => {
  it("空 Key 且无 id 视为未填完丢弃；仅有 id 的既有 Key 保留空 apiKey 交后端继承", () => {
    expect(cleanProviderKeyRecord({ apiKey: "   " })).toBeNull();
    expect(cleanProviderKeyRecord({ apiKey: "", id: "k1" })).toEqual({ apiKey: "", id: "k1" });
    expect(cleanProviderKeyRecord({ apiKey: " sk-*** ", id: "k1", name: " 主 ", weight: 150, enabled: false })).toEqual({
      apiKey: "sk-***",
      id: "k1",
      name: "主",
      weight: 100,
      enabled: false,
    });
  });

  it("列表回传的脱敏 apiKey（含 •）归一为空串保留条目（交后端继承），不原样回写掩码", () => {
    // 无 id 的脱敏旧 Key：条目保留、apiKey 清空（后端按原位置继承，脱敏值会被 provider_key_masked 拒绝）。
    expect(cleanProviderKeyRecord({ apiKey: "key-••••1111", name: "旧 Key" })).toEqual({ apiKey: "", name: "旧 Key" });
    // 有 id 的脱敏旧 Key：条目保留 id + 空 apiKey（后端按 id 精确继承）。
    expect(cleanProviderKeyRecord({ apiKey: "sk-••••3456", id: "k1" })).toEqual({ apiKey: "", id: "k1" });
  });

  it("丢弃空白数组 / 非正 spendCap，保留合法 caps 子对象", () => {
    const cleaned = cleanProviderKeyRecord({
      apiKey: "sk-1",
      models: [" ", "gpt-4o"],
      spendCap: 0,
      caps: { maxConcurrency: 2, maxRpm: 0, dailyAmount: -1 },
      proxy: " ",
    });
    expect(cleaned).toEqual({
      apiKey: "sk-1",
      models: ["gpt-4o"],
      caps: { maxConcurrency: 2, maxRpm: 0 },
    });
  });
});

describe("P3 keyValue 文本互转（告警 / 分时窗口 / 数字映射 / JSON）", () => {
  it("quota.alerts：atPct=channel 行 ↔ 告警数组，非法阈值报错", () => {
    expect(keyValueToText("quota.alerts", [{ atPct: 80, channel: "feishu", enabled: true }, { atPct: 95 }])).toBe("80=feishu\n95");
    expect(parseKeyValueText("quota.alerts", "80=feishu\n95")).toEqual({
      value: [
        { atPct: 80, channel: "feishu", enabled: true },
        { atPct: 95, enabled: true },
      ],
    });
    expect(parseKeyValueText("quota.alerts", "120=feishu")).toHaveProperty("error");
    expect(parseKeyValueText("quota.alerts", "  ")).toEqual({ value: undefined });
  });

  it("pricing.rateWindows：HH:MM-HH:MM=倍率 ↔ 窗口数组", () => {
    expect(keyValueToText("pricing.rateWindows", [{ start: "22:00", end: "08:00", rate: 0.8 }])).toBe("22:00-08:00=0.8");
    expect(parseKeyValueText("pricing.rateWindows", "22:00-08:00=0.8")).toEqual({
      value: [{ start: "22:00", end: "08:00", rate: 0.8 }],
    });
    expect(parseKeyValueText("pricing.rateWindows", "bad-line")).toHaveProperty("error");
  });

  it("数字映射与 JSON：catalog.contexts 拒绝非数字；request.extraBody 解析 JSON", () => {
    expect(keyValueToText("catalog.contexts", { "gpt-4o": 128000 })).toBe("gpt-4o=128000");
    expect(parseKeyValueText("catalog.contexts", "gpt-4o=abc")).toHaveProperty("error");
    expect(parseKeyValueText("catalog.contexts", "gpt-4o=128000")).toEqual({ value: { "gpt-4o": 128000 } });
    expect(parseKeyValueText("request.extraBody", 'temperature=0.2\nmeta={"a":1}')).toEqual({
      value: { temperature: 0.2, meta: { a: 1 } },
    });
  });

  it("P6：pricing 三张数字映射与 transport.resolve 字符串数组映射可编辑并回传", () => {
    expect(keyValueToText("pricing.keyPriceRates", { k1: 0.75, k2: 1.2 })).toBe("k1=0.75\nk2=1.2");
    expect(parseKeyValueText("pricing.keyPriceRates", "k1=0.75\nk2=1.2")).toEqual({
      value: { k1: 0.75, k2: 1.2 },
    });
    expect(parseKeyValueText("pricing.keyRateFactors", "k1=abc")).toHaveProperty("error");
    expect(parseKeyValueText("pricing.keyRateFactors", "k1=0.5\nk2=1.5")).toEqual({
      value: { k1: 0.5, k2: 1.5 },
    });
    expect(parseKeyValueText("pricing.endpointPriceRates", "chat=1.1\nanthropic=0.8")).toEqual({
      value: { chat: 1.1, anthropic: 0.8 },
    });
    expect(keyValueToText("transport.resolve", { "api.example.com": ["1.2.3.4", "dns:api.example.com"] })).toBe(
      "api.example.com=1.2.3.4,dns:api.example.com",
    );
    expect(
      parseKeyValueText("transport.resolve", "api.example.com=1.2.3.4, 1.2.3.4:8443, dns:api.example.com"),
    ).toEqual({
      value: { "api.example.com": ["1.2.3.4", "1.2.3.4:8443", "dns:api.example.com"] },
    });
    // topUpRate 是浮点数（number 控件不能按整数截断）。
    expect(parseCapabilityNumber("pricing.topUpRate", "1.5")).toBe(1.5);
    expect(parseCapabilityNumber("pricing.topUpRate", "")).toBeUndefined();
  });
});

describe("P3 生效预览（resolved → 每段行文本）", () => {
  const resolved = {
    limits: {
      maxConcurrency: 12,
      maxRpm: 0,
      accountConcurrency: 4,
      accountMaxRpm: 0,
      queueWaitMs: 30000,
      stickyTtlMs: 1800000,
      firstTokenTimeoutMs: 9000,
      limitRestOff: false,
      overridden: ["maxConcurrency", "firstTokenTimeoutMs"],
    },
    failover: { fallback: ["a", "b"], sink: null, useFirst: false, noStandIn: false, affinityTtlMs: 1800000 },
    catalog: {
      listOff: true,
      models: ["gpt-4o", "gpt-4o-mini"],
      unlisted: ["gpt-3.5"],
      picked: ["gpt-4o", "gpt-4o-mini"],
      delisted: [],
      freeOnly: false,
      bestInFamily: false,
      aliases: { fast: "gpt-4o-mini" },
      contexts: {},
      families: {},
      effortOverrides: {},
      priceOverrides: {},
    },
    proxy: "http://127.0.0.1:7890",
    renameChain: ["旧名", "现名"],
    accountPoolAgentId: null,
  } as unknown as ResolvedProvider;

  it("路由预览标记本供应商覆盖 vs 继承全局", () => {
    const lines = resolvedRoutingPreview(resolved);
    expect(lines.find((l) => l.label === "最大并发")).toEqual({ label: "最大并发", value: "12", overridden: true });
    expect(lines.find((l) => l.label === "每分钟上限")).toMatchObject({ value: "不限", overridden: false });
    expect(lines.find((l) => l.label === "降级链")).toEqual({ label: "降级链", value: "a → b", overridden: true });
  });

  it("目录 / 身份 / 密钥预览；null resolved 返回空数组", () => {
    expect(resolvedCatalogPreview(resolved)[0]).toMatchObject({ label: "生效模型", overridden: true });
    expect(resolvedCatalogPreview(resolved).some((l) => l.label === "自动拉取")).toBe(true);
    expect(resolvedIdentityPreview(resolved)).toEqual([{ label: "改名链", value: "旧名 ← 现名", overridden: true }]);
    expect(resolvedKeysPreview(resolved)).toEqual([
      { label: "生效代理", value: "http://127.0.0.1:7890", overridden: true },
    ]);
    expect(resolvedRoutingPreview(null)).toEqual([]);
    expect(resolvedCatalogPreview(undefined)).toEqual([]);
    expect(resolvedIdentityPreview(null)).toEqual([]);
    expect(resolvedKeysPreview(null)).toEqual([]);
  });
});

describe("P3 表单集成（providers-form）", () => {
  it("formFromProvider 回填 extensions 与 keys；buildSavePayload 提交 9 域 + keys", () => {
    const provider = {
      id: "p1",
      name: "Example",
      baseUrl: "https://api.example.com/v1",
      apiKey: "sk-***",
      apiFormat: "openai-chat",
      models: ["gpt-4o"],
      enabled: true,
      meta: { website: "https://example.com" },
      limits: { maxConcurrency: 16 },
      keys: [{ apiKey: "sk-***", id: "k1", name: "主" }],
      resolved: { proxy: "http://127.0.0.1:7890" },
    } as unknown as GatewayProvider;
    const form = formFromProvider(provider);
    expect(form.extensions.meta.website).toBe("https://example.com");
    expect(form.extensions.limits.maxConcurrency).toBe(16);
    expect(form.keys).toHaveLength(1);
    expect(form.keys[0]).toMatchObject({ apiKey: "sk-***", id: "k1", name: "主" });

    const payload = buildSavePayload(form, "p1");
    expect(payload.meta).toEqual({ website: "https://example.com" });
    expect(payload.limits).toEqual({ maxConcurrency: 16 });
    expect(payload.catalog).toBeNull();
    expect(payload.quota).toBeNull();
    expect(payload.keys).toEqual([{ apiKey: "sk-***", id: "k1", name: "主" }]);
  });

  it("空表单提交 9 域 null + keys null；扩展草稿非法时 validateProviderForm 阻断", () => {
    const empty = { ...emptyForm(), name: "测试供应商", baseUrl: "https://api.example.com/v1" };
    const payload = buildSavePayload(empty, null);
    for (const domain of PROVIDER_EXTENSION_DOMAINS) {
      expect(payload[domain]).toBeNull();
    }
    expect(payload.keys).toBeNull();
    expect(validateProviderForm(empty)).toBeNull();

    const bad = { ...empty };
    bad.extensions = { ...bad.extensions, meta: { website: "not-a-url" } };
    expect(validateProviderForm(bad)).toContain("官网");
  });

  it("三态布尔互转：undefined ↔ 空串，true/false 保真", () => {
    expect(triStateValue(undefined)).toBe("");
    expect(triStateValue(true)).toBe("true");
    expect(triStateValue(false)).toBe("false");
    expect(parseTriState("")).toBeUndefined();
    expect(parseTriState("true")).toBe(true);
    expect(parseTriState("false")).toBe(false);
  });
});