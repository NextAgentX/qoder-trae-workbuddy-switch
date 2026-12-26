import { describe, expect, it } from "vitest";
import type { AgentBinding } from "@/lib/api/agent-bindings";
import type { GatewayProvider, GatewayProviderPreset } from "@/lib/api/providers";
import {
  apiFormatLabel,
  buildProviderDeleteImpact,
  buildProviderSummary,
  buildSavePayload,
  categoryLabel,
  describeTestResult,
  emptyForm,
  extractPlatformProjections,
  extractPoolOverviewProjections,
  extractProviderErrorCode,
  filterProviders,
  formFromProvider,
  formatLatency,
  formatProviderTestedAt,
  groupPresetsByCategory,
  mapDedicatedPortSaveError,
  maskApiKey,
  mergePlatformProjections,
  modelsToText,
  normalizeBaseUrl,
  parseModelsText,
  presetToForm,
  providerFormProgress,
  validateProviderForm,
  validateProviderFormFields,
} from "./providers-logic";

const sampleProviders: GatewayProvider[] = [
  {
    id: "prov_a",
    name: "DeepSeek 国内",
    baseUrl: "https://api.deepseek.com/v1",
    apiKey: "sk-secret-aaaa",
    apiFormat: "openai-chat",
    models: ["deepseek-chat", "deepseek-reasoner"],
    enabled: true,
    notes: "主力",
  },
  {
    id: "prov_b",
    name: "本地 Ollama",
    baseUrl: "http://localhost:11434/v1",
    apiKey: "",
    apiFormat: "openai-chat",
    models: ["llama3"],
    enabled: false,
  },
  {
    id: "prov_c",
    name: "Anthropic",
    baseUrl: "https://api.anthropic.com",
    apiKey: "sk-ant-xxxx",
    apiFormat: "anthropic",
    models: [],
    enabled: true,
  },
];

describe("parseModelsText", () => {
  it("按换行/中英文逗号/分号拆分并去空白、去重", () => {
    expect(parseModelsText("a, b，c\nd;e；a")).toEqual(["a", "b", "c", "d", "e"]);
  });

  it("忽略空项与纯空白", () => {
    expect(parseModelsText("\n  \n,,")).toEqual([]);
    expect(parseModelsText("  gpt-4o  ,  gpt-4o ")).toEqual(["gpt-4o"]);
  });
});

describe("modelsToText", () => {
  it("每行一个模型并过滤空串", () => {
    expect(modelsToText(["a", " b ", "", "c"])).toBe("a\nb\nc");
    expect(modelsToText([])).toBe("");
  });
});

describe("normalizeBaseUrl", () => {
  it("去除首尾空白与尾部斜杠", () => {
    expect(normalizeBaseUrl("  https://api.x.com/v1/  ")).toBe("https://api.x.com/v1");
    expect(normalizeBaseUrl("https://api.x.com")).toBe("https://api.x.com");
  });

  it("去掉误贴的完整端点后缀", () => {
    expect(normalizeBaseUrl("https://api.x.com/v1/chat/completions")).toBe("https://api.x.com/v1");
    expect(normalizeBaseUrl("https://api.x.com/v1/messages/")).toBe("https://api.x.com/v1");
    expect(normalizeBaseUrl("https://api.x.com/v1/responses")).toBe("https://api.x.com/v1");
  });

  it("保留协议头形态", () => {
    expect(normalizeBaseUrl("https://")).toBe("https://");
    expect(normalizeBaseUrl("")).toBe("");
  });
});

describe("maskApiKey", () => {
  it("空密钥返回空串", () => {
    expect(maskApiKey("")).toBe("");
  });

  it("短密钥全打码", () => {
    expect(maskApiKey("sk-1")).toBe("••••");
    expect(maskApiKey("sk-1")).not.toContain("sk");
  });

  it("长密钥保留首尾四位", () => {
    const masked = maskApiKey("sk-ant-abcdef123456");
    expect(masked.startsWith("sk-a")).toBe(true);
    expect(masked.endsWith("3456")).toBe(true);
    expect(masked).toContain("••••");
    expect(masked).not.toContain("abcdef12");
  });
});

describe("filterProviders", () => {
  it("空查询返回全部副本", () => {
    const result = filterProviders(sampleProviders, "  ");
    expect(result).toHaveLength(3);
    expect(result).not.toBe(sampleProviders);
  });

  it("按名称/地址/协议/模型/备注大小写不敏感匹配", () => {
    expect(filterProviders(sampleProviders, "deepseek")).toHaveLength(1);
    expect(filterProviders(sampleProviders, "ANTHROPIC")).toHaveLength(1);
    expect(filterProviders(sampleProviders, "llama3")).toHaveLength(1);
    expect(filterProviders(sampleProviders, "主力")).toHaveLength(1);
    expect(filterProviders(sampleProviders, "localhost")).toHaveLength(1);
    expect(filterProviders(sampleProviders, "不存在的关键字")).toHaveLength(0);
  });
});

describe("presetToForm / formFromProvider", () => {
  const preset: GatewayProviderPreset = {
    id: "deepseek",
    name: "DeepSeek",
    baseUrl: "https://api.deepseek.com/v1",
    apiFormat: "openai-chat",
    defaultModels: ["deepseek-chat", "deepseek-reasoner"],
    category: "vendor",
  };

  it("预设填充名称/地址/协议/默认模型，密钥留空", () => {
    const form = presetToForm(preset);
    expect(form.name).toBe("DeepSeek");
    expect(form.baseUrl).toBe("https://api.deepseek.com/v1");
    expect(form.apiFormat).toBe("openai-chat");
    expect(form.modelsText).toBe("deepseek-chat\ndeepseek-reasoner");
    expect(form.apiKey).toBe("");
    expect(form.presetId).toBe("deepseek");
    expect(form.enabled).toBe(true);
  });

  it("编辑回填不回显 apiKey，模型转文本", () => {
    const form = formFromProvider(sampleProviders[0]);
    expect(form.name).toBe("DeepSeek 国内");
    expect(form.apiKey).toBe("");
    expect(form.modelsText).toBe("deepseek-chat\ndeepseek-reasoner");
    expect(form.presetId).toBe("");
    expect(form.enabled).toBe(true);
  });

  it("emptyForm 为安全默认值", () => {
    const form = emptyForm();
    expect(form.apiFormat).toBe("openai-chat");
    expect(form.enabled).toBe(true);
    expect(form.modelsText).toBe("");
  });
});

describe("validateProviderForm", () => {
  it("名称/Base URL 必填", () => {
    expect(validateProviderForm({ ...emptyForm(), name: "  " })).toContain("名称");
    expect(validateProviderForm({ ...emptyForm(), name: "n", baseUrl: "  " })).toContain("Base URL");
  });

  it("校验协议头与内嵌凭据", () => {
    expect(validateProviderForm({ ...emptyForm(), name: "n", baseUrl: "ftp://x/v1" })).toContain("http");
    expect(
      validateProviderForm({ ...emptyForm(), name: "n", baseUrl: "https://u:p@api.x.com/v1" }),
    ).toContain("用户名/密码");
  });

  it("http 仅允许本机回环", () => {
    expect(
      validateProviderForm({ ...emptyForm(), name: "n", baseUrl: "http://192.168.1.10:11434/v1" }),
    ).toContain("https");
    expect(validateProviderForm({ ...emptyForm(), name: "n", baseUrl: "http://127.0.0.1:11434/v1" })).toBeNull();
    expect(validateProviderForm({ ...emptyForm(), name: "n", baseUrl: "http://localhost:1234/v1" })).toBeNull();
  });

  it("合法 https 表单通过", () => {
    expect(
      validateProviderForm({ ...emptyForm(), name: "n", baseUrl: "https://api.x.com/v1/" }),
    ).toBeNull();
  });
});

describe("providerFormProgress（v19 P2 抽屉进度与阻塞字段）", () => {
  it("空表单：0 / 2，阻塞清单含名称与接口地址（API Key 非必填）", () => {
    const progress = providerFormProgress(emptyForm());
    expect(progress.total).toBe(2);
    expect(progress.filled).toBe(0);
    expect(progress.blockedLabels).toContain("供应商名称");
    expect(progress.blockedLabels).toContain("接口地址（Base URL）");
    expect(progress.blockedLabels).not.toContain("API Key");
  });

  it("名称 + 合法 Base URL 填完即 2 / 2，空 API Key 不阻塞", () => {
    const progress = providerFormProgress({
      ...emptyForm(),
      name: "DeepSeek",
      baseUrl: "https://api.deepseek.com/v1",
      apiKey: "",
    });
    expect(progress.filled).toBe(2);
    expect(progress.blockedLabels).toEqual([]);
  });

  it("非法 Base URL 不计入已填完并列入阻塞清单", () => {
    const progress = providerFormProgress({
      ...emptyForm(),
      name: "DeepSeek",
      baseUrl: "ftp://x/v1",
    });
    expect(progress.filled).toBe(1);
    expect(progress.blockedLabels).toContain("接口地址（Base URL）");
  });

  it("高级字段非法值也进入阻塞清单（中文友好名）", () => {
    const progress = providerFormProgress({
      ...emptyForm(),
      name: "DeepSeek",
      baseUrl: "https://api.deepseek.com/v1",
      dedicatedPortText: "99999",
    });
    expect(progress.blockedLabels).toContain("独立端口");
  });
});

describe("buildSavePayload", () => {
  it("新增时解析模型并携带 presetId，空密钥不带 apiKey", () => {
    const form = {
      ...emptyForm(),
      name: " 新供应商 ",
      baseUrl: "https://api.x.com/v1/",
      apiFormat: "anthropic" as const,
      modelsText: "a, b\nc",
      notes: " 备注 ",
      presetId: "deepseek",
    };
    const payload = buildSavePayload(form, null);
    expect(payload.id).toBeUndefined();
    expect(payload.name).toBe("新供应商");
    expect(payload.baseUrl).toBe("https://api.x.com/v1");
    expect(payload.apiFormat).toBe("anthropic");
    expect(payload.models).toEqual(["a", "b", "c"]);
    expect(payload.notes).toBe("备注");
    expect(payload.presetId).toBe("deepseek");
    expect(payload.apiKey).toBeUndefined();
  });

  it("编辑时携带 id；填写新密钥才带 apiKey", () => {
    const form = { ...emptyForm(), name: "n", baseUrl: "https://api.x.com/v1", apiKey: "  sk-new " };
    const payload = buildSavePayload(form, "prov_1");
    expect(payload.id).toBe("prov_1");
    expect(payload.apiKey).toBe("sk-new");

    const noKey = buildSavePayload({ ...form, apiKey: "" }, "prov_1");
    expect(noKey.apiKey).toBeUndefined();
  });
});

describe("groupPresetsByCategory", () => {
  it("按厂商/聚合/本机分组并保持组内顺序", () => {
    const presets: GatewayProviderPreset[] = [
      { id: "openrouter", name: "OpenRouter", baseUrl: "https://x", apiFormat: "openai-chat", category: "relay" },
      { id: "deepseek", name: "DeepSeek", baseUrl: "https://x", apiFormat: "openai-chat", category: "vendor" },
      { id: "ollama", name: "Ollama", baseUrl: "http://localhost:11434/v1", apiFormat: "openai-chat", category: "local" },
      { id: "unknown", name: "Unknown", baseUrl: "https://x", apiFormat: "openai-chat" },
    ];
    const groups = groupPresetsByCategory(presets);
    expect(groups.map((g) => g.category)).toEqual(["vendor", "relay", "local", "other"]);
    expect(groups[0].items.map((p) => p.id)).toEqual(["deepseek"]);
    expect(groups[3].label).toBe("其他");
  });

  it("categoryLabel 映射中文", () => {
    expect(categoryLabel("vendor")).toBe("厂商");
    expect(categoryLabel("relay")).toBe("聚合 / 中转");
    expect(categoryLabel("local")).toBe("本机服务");
    expect(categoryLabel("weird")).toBe("weird");
    expect(categoryLabel(undefined)).toBe("其他");
  });
});

describe("describeTestResult / formatLatency", () => {
  it("成功与失败色调", () => {
    expect(describeTestResult({ ok: true, latencyMs: 12, message: "连接成功" }).tone).toBe("ok");
    expect(describeTestResult({ ok: false, latencyMs: 0, message: "超时" }).tone).toBe("bad");
  });

  it("延迟格式化", () => {
    expect(formatLatency(123)).toBe("123 ms");
    expect(formatLatency(-5)).toBe("0 ms");
  });
});

describe("formatProviderTestedAt（A2-11 上次测试时间）", () => {
  it("空值返回「未测试」", () => {
    expect(formatProviderTestedAt(null)).toBe("未测试");
    expect(formatProviderTestedAt(undefined)).toBe("未测试");
    expect(formatProviderTestedAt("")).toBe("未测试");
  });

  it("ISO 字符串格式化为 YYYY-MM-DD HH:mm（按运行时本地时区）", () => {
    const raw = "2026-12-20T12:00:00.000Z";
    const d = new Date(raw);
    const pad = (n: number) => String(n).padStart(2, "0");
    const expected = `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
    expect(formatProviderTestedAt(raw)).toBe(expected);
  });

  it("非法字符串原样返回，不抛异常", () => {
    expect(formatProviderTestedAt("刚刚")).toBe("刚刚");
  });
});

describe("buildProviderSummary", () => {
  it("按真实供应商、绑定和平台投影派生统计", () => {
    const summary = buildProviderSummary({
      providers: [
        { ...sampleProviders[0], kind: "oauth" },
        { ...sampleProviders[1], dedicatedPort: 57893 },
        sampleProviders[2],
      ],
      platformProjections: [{ id: "wb-cn", name: "国内平台", accountCount: 3 }],
      platformProjectionKnown: true,
      boundAgentCount: 2,
      driftAgentCount: 1,
      targetCount: 4,
    });
    expect(summary.total).toBe(3);
    expect(summary.enabled).toBe(2);
    expect(summary.disabled).toBe(1);
    expect(summary.apiKey).toBe(2);
    expect(summary.oauth).toBe(1);
    expect(summary.platformNamespaces).toBe(1);
    expect(summary.boundAgents).toBe(2);
    expect(summary.driftAgents).toBe(1);
    expect(summary.dedicatedPorts).toBe(1);
  });

  it("平台投影未知时显示 null，不伪造 0", () => {
    const summary = buildProviderSummary({
      providers: sampleProviders,
      platformProjectionKnown: false,
      boundAgentCount: 0,
      driftAgentCount: 0,
      targetCount: 4,
    });
    expect(summary.platformNamespaces).toBeNull();
  });
});

describe("extractPlatformProjections", () => {
  it("兼容 platformProviders 原始字段并归一化数量字段", () => {
    const items = extractPlatformProjections({
      platformProviders: [
        { platform: "wb-cn", label: "国内平台", accounts: 4, usableAccounts: 3, enabled: true, models: ["a"] },
      ],
    });
    expect(items).toHaveLength(1);
    expect(items[0]).toMatchObject({ id: "wb-cn", name: "国内平台", accountCount: 4, usableAccountCount: 3 });
  });

  it("字段缺失时返回空数组", () => {
    expect(extractPlatformProjections({ providers: [] })).toEqual([]);
  });

  it("对象形态模型归一为 id 清单 + modelInfos（档位 camelCase 透传，字符串条目归一为 {id}）", () => {
    const items = extractPlatformProjections({
      platformProviders: [
        {
          id: "wb-cn",
          name: "WB",
          models: [
            {
              id: "deepseek-chat",
              reasoning_efforts: ["low", "high"],
              default_effort: "high",
              efforts_source: "upstream",
              context_window: 128000,
              max_tokens: 4096,
              input: ["text"],
            },
            "gpt-5",
            { name: "no-id-model" },
          ],
        },
      ],
    });
    expect(items).toHaveLength(1);
    expect(items[0]?.models).toEqual(["deepseek-chat", "gpt-5"]);
    expect(items[0]?.modelInfos).toEqual([
      {
        id: "deepseek-chat",
        reasoningEfforts: ["low", "high"],
        defaultEffort: "high",
        effortsSource: "upstream",
        contextWindow: 128000,
        maxTokens: 4096,
        input: ["text"],
      },
      { id: "gpt-5" },
    ]);
  });

  it("camelCase 档位字段优先于 snake_case；非法模型条目被丢弃", () => {
    const items = extractPlatformProjections({
      platformProviders: [
        {
          id: "wb-cn",
          name: "WB",
          models: [
            { id: "m1", reasoningEfforts: { low: "low" }, reasoning_efforts: ["high"] },
            null,
            42,
          ],
        },
      ],
    });
    expect(items[0]?.models).toEqual(["m1", "42"]);
    expect(items[0]?.modelInfos?.[0]?.reasoningEfforts).toEqual({ low: "low" });
  });
});

describe("buildProviderDeleteImpact", () => {
  const provider = sampleProviders[0];
  const bindings: AgentBinding[] = [
    { agentId: "claude-code", providerId: "prov_a", providerName: "DeepSeek", model: "deepseek-chat", status: "applied" },
    { agentId: "codex", providerId: "prov_b", providerName: "Ollama", model: "llama3", status: "applied" },
  ];

  it("有 Agent 绑定时统计 Agent / 命名空间两类并生成确认文案", () => {
    const impact = buildProviderDeleteImpact(provider, bindings);
    expect(impact.agentCount).toBe(1);
    expect(impact.modelCount).toBe(2);
    expect(impact.kindCount).toBe(2);
    expect(impact.hasReferences).toBe(true);
    expect(impact.title).toContain("2 类引用");
    expect(impact.lead).toBe("删除 DeepSeek 国内 会连带清理引用：按级联顺序执行，确认后立即生效且不可恢复。");
    expect(impact.confirmLabel).toContain("1 绑定");
    expect(impact.confirmLabel).not.toContain("Key");
    expect(impact.agentItems[0]?.agentId).toBe("claude-code");
  });

  it("ApiKeyRecord 真实形状（scopeMode/scopeAccounts/scopeGroups，无 providerId/scopes）不产生 Key 引用统计（A2-04）", () => {
    // 真实 ApiKeyRecord 见 src/lib/types/gateway.ts：网关 Key 只关联账号池/分组，与上游供应商无可推导关联。
    const apiKeys: Array<{ id: string; scopeMode: string; scopeAccounts: string[]; scopeGroups: string[] }> = [
      { id: "key-1", scopeMode: "accounts", scopeAccounts: ["acc-1"], scopeGroups: ["g-1"] },
      { id: "key-2", scopeMode: "groups", scopeAccounts: [], scopeGroups: ["g-2"] },
    ];
    // 影响清单只接收 Agent 绑定；Key 列表不再作为入参，避免恒为 0 的伪统计。
    const impact = buildProviderDeleteImpact(provider, []);
    expect(impact.agentCount).toBe(0);
    expect(impact.kindCount).toBe(1);
    expect(impact.hasReferences).toBe(false);
    expect(impact).not.toHaveProperty("keyCount");
    expect(impact).not.toHaveProperty("keyItems");
    expect(apiKeys).toHaveLength(2);
  });

  it("无引用时使用原型的不可恢复文案", () => {
    const impact = buildProviderDeleteImpact(provider, []);
    expect(impact.agentCount).toBe(0);
    expect(impact.kindCount).toBe(1);
    expect(impact.hasReferences).toBe(false);
    expect(impact.lead).toBe("删除 DeepSeek 国内（prov_a），删除后不可恢复。");
    expect(impact.title).toBe("影响清单");
    expect(impact.confirmLabel).toBe("确认删除");
  });
});

describe("extractPoolOverviewProjections（统一网关账号池总览 → 只读投影）", () => {
  it("把 pools 映射为平台投影，保留命名空间与账号计数，标记来源", () => {
    const items = extractPoolOverviewProjections({
      pools: [
        {
          target: "wb-cn",
          namespaces: ["wb-cn", "wb-cn-backup"],
          total: 5,
          available: 3,
          cooling: 1,
          disabled: 1,
          needs_relogin: 2,
        },
        { target: "trae-global", namespaces: ["trae-global"], total: 2, available: 2 },
      ],
    });
    expect(items).toHaveLength(2);
    expect(items[0]).toMatchObject({
      id: "wb-cn",
      name: "wb-cn",
      accountCount: 5,
      usableAccountCount: 3,
      enabled: true,
      source: "unified-pool-overview",
      namespaces: ["wb-cn", "wb-cn-backup"],
      cooling: 1,
      disabled: 1,
      needsRelogin: 2,
    });
    // 池总览不返回模型清单，诚实留空。
    expect(items[0]?.models).toEqual([]);
    expect(items[1]?.id).toBe("trae-global");
  });

  it("target 缺失时回退第一个命名空间作为 id；无 id 的池被丢弃", () => {
    const items = extractPoolOverviewProjections({
      pools: [{ namespaces: ["ns-only"], total: 1, available: 1 }, { namespaces: [] }],
    });
    expect(items).toHaveLength(1);
    expect(items[0]?.id).toBe("ns-only");
  });

  it("pools 缺失 / 非数组 / 空对象时返回空数组", () => {
    expect(extractPoolOverviewProjections({})).toEqual([]);
    expect(extractPoolOverviewProjections({ pools: "nope" })).toEqual([]);
    expect(extractPoolOverviewProjections(null)).toEqual([]);
    expect(extractPoolOverviewProjections({ pools: [] })).toEqual([]);
  });
});

describe("mergePlatformProjections", () => {
  it("按 id 合并去重，供应商列表内联投影优先于池总览", () => {
    const merged = mergePlatformProjections(
      [{ id: "wb-cn", name: "供应商内联", accountCount: 1 }],
      [
        { id: "wb-cn", name: "池总览", accountCount: 9 },
        { id: "trae-global", name: "Trae 池" },
      ],
    );
    expect(merged.map((item) => item.id)).toEqual(["wb-cn", "trae-global"]);
    expect(merged[0]?.name).toBe("供应商内联");
    expect(merged[0]?.accountCount).toBe(1);
  });

  it("跳过空 id 与重复项，保持顺序", () => {
    const merged = mergePlatformProjections(
      [{ id: "", name: "无 id" }, { id: "a", name: "A" }],
      [{ id: "a", name: "A2" }, { id: "b", name: "B" }],
    );
    expect(merged.map((item) => item.id)).toEqual(["a", "b"]);
  });

  it("内联投影缺失的池状态计数由池总览补齐；已有值（含 0）不被覆盖", () => {
    const merged = mergePlatformProjections(
      [{ id: "wb-cn", name: "供应商内联", accountCount: 1, cooling: 0 }],
      [
        {
          id: "wb-cn",
          name: "池总览",
          cooling: 3,
          disabled: 2,
          needsRelogin: 1,
        },
      ],
    );
    expect(merged[0]).toMatchObject({
      id: "wb-cn",
      name: "供应商内联",
      accountCount: 1,
      cooling: 0,
      disabled: 2,
      needsRelogin: 1,
    });
  });
});

describe("A2 独立端口表单", () => {
  const validForm = () => ({
    ...emptyForm(),
    name: "本地网关",
    baseUrl: "http://127.0.0.1:11434/v1",
    dedicatedPortText: "18080",
  });

  it("合法端口 1024–65535 通过；越界 / 非整数 / 非数字被拒", () => {
    expect(validateProviderForm(validForm())).toBeNull();
    expect(validateProviderForm({ ...validForm(), dedicatedPortText: "1023" })).toContain("1024");
    expect(validateProviderForm({ ...validForm(), dedicatedPortText: "65536" })).toContain("1024");
    expect(validateProviderForm({ ...validForm(), dedicatedPortText: "18080.5" })).toContain("整数");
    expect(validateProviderForm({ ...validForm(), dedicatedPortText: "abc" })).toContain("整数");
  });

  it("留空表示关闭；保存载荷提交 null，填写时提交整数", () => {
    const closed = buildSavePayload({ ...validForm(), dedicatedPortText: "   " }, null);
    expect(closed.dedicatedPort).toBeNull();
    const opened = buildSavePayload(validForm(), null);
    expect(opened.dedicatedPort).toBe(18080);
  });

  it("编辑回填 dedicatedPort 字符串", () => {
    const form = formFromProvider({ ...sampleProviders[0], dedicatedPort: 18080 });
    expect(form.dedicatedPortText).toBe("18080");
    expect(formFromProvider(sampleProviders[0]).dedicatedPortText).toBe("");
  });

  it("后端错误码映射为中文 toast 文案；未知 code 返回 null", () => {
    expect(mapDedicatedPortSaveError("provider_port_invalid")).toContain("1024");
    expect(mapDedicatedPortSaveError("provider_port_conflict")).toContain("冲突");
    expect(mapDedicatedPortSaveError("other_code")).toBeNull();
    expect(mapDedicatedPortSaveError(undefined)).toBeNull();
  });
});

describe("extractProviderErrorCode（保存失败原因 → 稳定码 + 去前缀消息）", () => {
  it("优先取 webui 错误对象上的 code（client.ts 信封挂载）", () => {
    expect(
      extractProviderErrorCode({ code: "provider_port_conflict", message: "端口冲突" }),
    ).toEqual({ code: "provider_port_conflict", message: "端口冲突" });
  });

  it("解析 Tauri 字符串错误的 [code] 前缀并去掉前缀", () => {
    expect(
      extractProviderErrorCode("[provider_port_invalid] 独立端口 99 非法"),
    ).toEqual({ code: "provider_port_invalid", message: "独立端口 99 非法" });
  });

  it("普通 Error / 纯字符串无码时 code 为 null，消息原样返回", () => {
    expect(extractProviderErrorCode(new Error("网络错误"))).toEqual({
      code: null,
      message: "网络错误",
    });
    expect(extractProviderErrorCode("保存失败")).toEqual({ code: null, message: "保存失败" });
  });
});

describe("validateProviderFormFields · 分字段就地校验", () => {
  it("名称 / Base URL 必填，错误落到对应字段", () => {
    const errors = validateProviderFormFields(emptyForm());
    expect(errors.name).toContain("名称");
    expect(errors.baseUrl).toContain("Base URL");
    expect(errors.dedicatedPort).toBeUndefined();
  });

  it("Base URL 协议头 / 内嵌凭据 / 非本机 http 校验", () => {
    expect(
      validateProviderFormFields({ ...emptyForm(), name: "n", baseUrl: "ftp://x/v1" }).baseUrl,
    ).toContain("http");
    expect(
      validateProviderFormFields({ ...emptyForm(), name: "n", baseUrl: "https://u:p@api.x.com/v1" })
        .baseUrl,
    ).toContain("用户名/密码");
    expect(
      validateProviderFormFields({ ...emptyForm(), name: "n", baseUrl: "http://192.168.1.10/v1" })
        .baseUrl,
    ).toContain("https");
  });

  it("独立端口：非整数 / 越界落到 dedicatedPort 字段", () => {
    const bad = validateProviderFormFields({
      ...emptyForm(),
      name: "n",
      baseUrl: "https://api.x.com/v1",
      dedicatedPortText: "18080.5",
    });
    expect(bad.dedicatedPort).toContain("整数");
    const outOfRange = validateProviderFormFields({
      ...emptyForm(),
      name: "n",
      baseUrl: "https://api.x.com/v1",
      dedicatedPortText: "70000",
    });
    expect(outOfRange.dedicatedPort).toContain("1024");
  });

  it("合法表单无字段错误", () => {
    expect(
      validateProviderFormFields({
        ...emptyForm(),
        name: "n",
        baseUrl: "https://api.x.com/v1",
        dedicatedPortText: "18080",
      }),
    ).toEqual({});
  });
});

describe("apiFormatLabel", () => {
  it("已知协议映射中文 chip 文案，未知值原样返回", () => {
    expect(apiFormatLabel("openai-chat")).toBe("OpenAI Chat");
    expect(apiFormatLabel("openai-responses")).toBe("Responses");
    expect(apiFormatLabel("anthropic")).toBe("Anthropic");
    expect(apiFormatLabel("weird")).toBe("weird");
  });
});
