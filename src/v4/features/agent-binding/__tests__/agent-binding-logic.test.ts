import { describe, expect, it } from "vitest";

import type { AgentBinding, AgentBindingTarget, AgentBindingVerifyItem } from "@/lib/api/agent-bindings";
import type { UnifiedApiKeyView } from "@/lib/api/gateway";
import type { GatewayProvider, PlatformProviderProjection } from "@/lib/api/providers";
import {
  AGENT_TARGET_COUNT,
  agentPageCount,
  agentTargetOptionLabel,
  applyBindingButtonLabel,
  bindingForTarget,
  bindingSummary,
  bindingToFormState,
  buildBindingCandidates,
  buildPlatformApplyModels,
  countBoundBindings,
  countDriftBindings,
  deriveBindingStatus,
  effectiveAgentDraft,
  emptyBindingForm,
  enabledProviders,
  findBindingCandidate,
  findCandidateModelInfo,
  findDedicatedKeyForAgent,
  findDedicatedKeyForAgentNamespace,
  findProvider,
  formatAppliedAt,
  formatConfigPath,
  groupAgentTargets,
  isApiKeyMissing,
  isDraftDirty,
  mapBindingStatus,
  missingBindingFields,
  modelCandidates,
  normalizeBaseUrl,
  platformModelEffortOptions,
  platformHasAccounts,
  platformOptionDisabled,
  platformOptionLabel,
  providerOptionLabel,
  providerSelectOptions,
  selectedEffortOptions,
  statusMeta,
  summarizeVerifyResults,
  toggleEffortSelection,
  validateBindingForm,
  verifyAllApplied,
  verifyResultMap,
} from "../agent-binding-logic";

function makeProvider(overrides: Partial<GatewayProvider> = {}): GatewayProvider {
  return {
    id: "p1",
    name: "DeepSeek",
    baseUrl: "https://api.deepseek.com/v1",
    apiKey: "sk-test",
    apiFormat: "openai-chat",
    models: ["deepseek-chat", "deepseek-reasoner"],
    enabled: true,
    ...overrides,
  };
}

function makeBinding(overrides: Partial<AgentBinding> = {}): AgentBinding {
  return {
    agentId: "claude-code",
    providerId: "p1",
    providerName: "DeepSeek",
    model: "deepseek-chat",
    status: "applied",
    ...overrides,
  };
}

describe("mapBindingStatus / deriveBindingStatus / statusMeta", () => {
  it("空值映射为 unbound，已知状态原样映射", () => {
    expect(mapBindingStatus(undefined)).toBe("unbound");
    expect(mapBindingStatus("")).toBe("unbound");
    expect(mapBindingStatus("  ")).toBe("unbound");
    expect(mapBindingStatus("applied")).toBe("applied");
    expect(mapBindingStatus("drift")).toBe("drift");
    expect(mapBindingStatus("missing")).toBe("missing");
    expect(mapBindingStatus("error")).toBe("error");
  });

  it("非空未知状态映射为 error 而不是静默当作未绑定", () => {
    expect(mapBindingStatus("future-status")).toBe("error");
  });

  it("无绑定记录时恒为 unbound", () => {
    expect(deriveBindingStatus(undefined)).toBe("unbound");
    expect(deriveBindingStatus(undefined, "drift")).toBe("unbound");
  });

  it("有实时状态时以实时结果为准，否则回退台账状态", () => {
    expect(deriveBindingStatus(makeBinding(), "drift")).toBe("drift");
    expect(deriveBindingStatus(makeBinding({ status: "applied" }))).toBe("applied");
    expect(deriveBindingStatus(makeBinding({ status: "missing" }), "")).toBe("missing");
  });

  it("状态元数据包含 v13 中文标签与 chip 色调", () => {
    expect(statusMeta("applied").label).toBe("已生效");
    expect(statusMeta("applied").tone).toBe("ok");
    expect(statusMeta("drift").label).toBe("已漂移");
    expect(statusMeta("drift").tone).toBe("warn");
    expect(statusMeta("missing").tone).toBe("bad");
    expect(statusMeta("error").tone).toBe("bad");
    expect(statusMeta("unbound").tone).toBe("outline");
  });
});

describe("agentPageCount / count helpers", () => {
  it("按绑定记录数与严格 drift 状态生成页头 chip 文案", () => {
    const bindings = [
      makeBinding({ agentId: "claude-code", status: "applied" }),
      makeBinding({ agentId: "codex", status: "drift" }),
      makeBinding({ agentId: "opencode", status: "missing" }),
    ];
    expect(countBoundBindings(bindings)).toBe(3);
    expect(countDriftBindings(bindings)).toBe(1);
    expect(agentPageCount(bindings)).toEqual({
      bound: 3,
      drift: 1,
      targetCount: AGENT_TARGET_COUNT,
      text: "已绑定 3 / 14 · 漂移 1",
    });
  });

  it("无漂移时 chip 不追加漂移段", () => {
    expect(agentPageCount([makeBinding()]).text).toBe("已绑定 1 / 14");
  });

  it("应用 / 重新应用按钮文案随绑定记录变化", () => {
    expect(applyBindingButtonLabel(undefined)).toBe("应用绑定");
    expect(applyBindingButtonLabel(makeBinding())).toBe("重新应用");
  });
});

describe("summarizeVerifyResults", () => {
  it("全部 applied 时汇总为成功", () => {
    const summary = summarizeVerifyResults([
      { agentId: "a", status: "applied" },
      { agentId: "b", status: "applied" },
    ]);
    expect(summary.allApplied).toBe(true);
    expect(summary.applied).toBe(2);
    expect(summary.abnormal).toBe(0);
    expect(summary.text).toBe("校验全部完成：2/2 项已生效");
  });

  it("drift / missing / error 均计入异常", () => {
    const summary = summarizeVerifyResults([
      { agentId: "a", status: "applied" },
      { agentId: "b", status: "drift", detail: "model changed" },
      { agentId: "c", status: "missing" },
    ]);
    expect(summary.allApplied).toBe(false);
    expect(summary.applied).toBe(1);
    expect(summary.drift).toBe(1);
    expect(summary.abnormal).toBe(2);
    expect(summary.text).toBe("校验全部完成：1/3 项已生效 · 2 项异常");
  });
});

describe("bindingForTarget / bindingSummary", () => {
  it("按 agentId 查找绑定", () => {
    const bindings = [makeBinding(), makeBinding({ agentId: "codex" })];
    expect(bindingForTarget(bindings, "codex")?.providerId).toBe("p1");
    expect(bindingForTarget(bindings, "dsh")).toBeUndefined();
  });

  it("摘要优先用 providerName，缺失时回退 providerId", () => {
    expect(bindingSummary(makeBinding())).toBe("DeepSeek · deepseek-chat");
    expect(bindingSummary(makeBinding({ providerName: "" }))).toBe("p1 · deepseek-chat");
    expect(bindingSummary(undefined)).toBe("未绑定");
  });
});

describe("modelCandidates", () => {
  it("合并供应商模型与当前模型，去空白去重", () => {
    const provider = makeProvider({
      models: ["deepseek-chat", "  deepseek-reasoner  ", "deepseek-chat"],
    });
    expect(modelCandidates(provider, "deepseek-reasoner")).toEqual([
      "deepseek-chat",
      "deepseek-reasoner",
    ]);
  });

  it("当前模型不在供应商列表时追加在末尾", () => {
    const provider = makeProvider({ models: ["a"] });
    expect(modelCandidates(provider, "custom-model")).toEqual(["a", "custom-model"]);
  });

  it("供应商缺失或无模型时仅保留当前模型", () => {
    expect(modelCandidates(undefined, "m")).toEqual(["m"]);
    expect(modelCandidates(makeProvider({ models: [] }), null)).toEqual([]);
  });
});

describe("供应商下拉", () => {
  it("enabledProviders 只保留启用项", () => {
    const providers = [
      makeProvider({ id: "on", enabled: true }),
      makeProvider({ id: "off", enabled: false }),
    ];
    expect(enabledProviders(providers).map((p) => p.id)).toEqual(["on"]);
  });

  it("providerSelectOptions 启用在前、停用在后且组内按名称排序", () => {
    const providers = [
      makeProvider({ id: "off", name: "Zeta", enabled: false }),
      makeProvider({ id: "on2", name: "Beta", enabled: true }),
      makeProvider({ id: "on1", name: "Alpha", enabled: true }),
    ];
    expect(providerSelectOptions(providers).map((p) => p.id)).toEqual([
      "on1",
      "on2",
      "off",
    ]);
  });

  it("providerOptionLabel 标注停用状态", () => {
    expect(providerOptionLabel(makeProvider({ name: "DeepSeek" }))).toBe("DeepSeek");
    expect(providerOptionLabel(makeProvider({ name: "Old", enabled: false }))).toBe(
      "Old（已停用）",
    );
  });

  it("findProvider 按 id 查找", () => {
    expect(findProvider([makeProvider()], "p1")?.name).toBe("DeepSeek");
    expect(findProvider([makeProvider()], "nope")).toBeUndefined();
  });
});

describe("validateBindingForm", () => {
  const providers = [makeProvider()];

  it("缺供应商 / 供应商不存在 / 缺模型均给出中文错误", () => {
    expect(validateBindingForm({ providerId: "", model: "m", providers })).toContain("供应商");
    expect(
      validateBindingForm({ providerId: "ghost", model: "m", providers }),
    ).toContain("不存在");
    expect(validateBindingForm({ providerId: "p1", model: "  ", providers })).toContain("模型");
  });

  it("供应商无模型且未手输时提示手动输入", () => {
    const empty = [makeProvider({ models: [] })];
    expect(validateBindingForm({ providerId: "p1", model: "", providers: empty })).toContain(
      "手动输入模型名",
    );
  });

  it("合法表单返回 null", () => {
    expect(validateBindingForm({ providerId: "p1", model: "deepseek-chat", providers })).toBeNull();
    // 供应商无模型但用户手输了模型，也合法。
    const empty = [makeProvider({ models: [] })];
    expect(validateBindingForm({ providerId: "p1", model: "custom", providers: empty })).toBeNull();
  });
});

describe("missingBindingFields（v19 A2 表单逐字段缺失清单）", () => {
  function makePlatform(overrides: Partial<PlatformProviderProjection> = {}): PlatformProviderProjection {
    return {
      id: "wb-cn",
      name: "WorkBuddy 国内版",
      kind: "platform",
      readOnly: true,
      namespace: "wb-cn",
      enabled: true,
      accountCount: 2,
      usableAccountCount: 2,
      models: ["wb-cn/deepseek-chat", "wb-cn/gpt-5"],
      ...overrides,
    };
  }

  it("空表单收集三个必填字段（目标 Agent / 供应商 / 模型）", () => {
    const missing = missingBindingFields({
      agentId: "",
      providerId: "",
      model: "",
      providers: [makeProvider()],
    });
    expect(missing.map((item) => item.field)).toEqual(["agent", "provider", "model"]);
    expect(missing[0].label).toBe("目标 Agent");
    expect(missing[1].label).toContain("供应商");
    expect(missing[2].label).toBe("模型");
  });

  it("目标 Agent 不可写时给出 wiring meta 原因", () => {
    const missing = missingBindingFields({
      agentId: "omp",
      providerId: "p1",
      model: "deepseek-chat",
      providers: [makeProvider()],
      targetDisabled: true,
      targetDisabledReason: "该 Agent 仅支持只读检测",
    });
    const agent = missing.find((item) => item.field === "agent");
    expect(agent?.detail).toContain("只读检测");
  });

  it("平台无可用账号 / 无模型目录分别给出中文原因", () => {
    const noAccount = missingBindingFields({
      agentId: "claude-code",
      providerId: "wb-cn",
      model: "wb-cn/m1",
      providers: [],
      platformProviders: [makePlatform({ usableAccountCount: 0, accountCount: 0, models: ["m1"] })],
    });
    expect(noAccount.find((item) => item.field === "provider")?.detail).toContain("暂无可用账号");

    const noModels = missingBindingFields({
      agentId: "claude-code",
      providerId: "wb-cn",
      model: "x",
      providers: [],
      platformProviders: [makePlatform({ models: [] })],
    });
    expect(noModels.find((item) => item.field === "provider")?.detail).toContain("暂无可用模型");
  });

  it("供应商被删除 / 平台模型不在目录时标记对应字段", () => {
    const ghost = missingBindingFields({
      agentId: "claude-code",
      providerId: "ghost",
      model: "m",
      providers: [makeProvider()],
    });
    expect(ghost.find((item) => item.field === "provider")?.detail).toContain("不存在");

    const badModel = missingBindingFields({
      agentId: "claude-code",
      providerId: "wb-cn",
      model: "wb-cn/not-in-catalog",
      providers: [],
      platformProviders: [makePlatform()],
    });
    expect(badModel.find((item) => item.field === "model")?.detail).toContain("不在该 Agent 当前可用模型目录");
  });

  it("完整合法表单返回空数组", () => {
    const missing = missingBindingFields({
      agentId: "claude-code",
      providerId: "p1",
      model: "deepseek-chat",
      providers: [makeProvider()],
    });
    expect(missing).toEqual([]);
  });
});

describe("normalizeBaseUrl（前端预览，与后端同口径）", () => {
  it("已带 /v1 保持不变", () => {
    const result = normalizeBaseUrl("https://api.deepseek.com/v1");
    expect(result.ok).toBe(true);
    expect(result.baseUrl).toBe("https://api.deepseek.com/v1");
    expect(result.rootUrl).toBe("https://api.deepseek.com");
  });

  it("缺 /v1 自动补上，尾部斜杠去掉", () => {
    const result = normalizeBaseUrl("https://api.deepseek.com/");
    expect(result.ok).toBe(true);
    expect(result.baseUrl).toBe("https://api.deepseek.com/v1");
    expect(result.rootUrl).toBe("https://api.deepseek.com");
  });

  it("本地地址保留端口", () => {
    const result = normalizeBaseUrl("http://127.0.0.1:11434/v1/");
    expect(result.baseUrl).toBe("http://127.0.0.1:11434/v1");
    expect(result.rootUrl).toBe("http://127.0.0.1:11434");
  });

  it("空值与非法值返回错误", () => {
    expect(normalizeBaseUrl("   ").ok).toBe(false);
    expect(normalizeBaseUrl("/v1").ok).toBe(false);
    expect(normalizeBaseUrl("https://").ok).toBe(false);
  });

  it("openai-chat：已带其它版本路径（/v4、/compatible-mode/v1）原样保留，不重复拼 /v1", () => {
    const zhipu = normalizeBaseUrl("https://open.bigmodel.cn/api/paas/v4", "openai-chat");
    expect(zhipu.ok).toBe(true);
    expect(zhipu.baseUrl).toBe("https://open.bigmodel.cn/api/paas/v4");
    expect(zhipu.rootUrl).toBe("https://open.bigmodel.cn/api/paas/v4");
    const dashscope = normalizeBaseUrl(
      "https://dashscope.aliyuncs.com/compatible-mode/v1",
      "openai-chat",
    );
    expect(dashscope.baseUrl).toBe("https://dashscope.aliyuncs.com/compatible-mode/v1");
    expect(dashscope.rootUrl).toBe("https://dashscope.aliyuncs.com/compatible-mode");
  });

  it("anthropic：不补 /v1，rootUrl 直接给 ANTHROPIC_BASE_URL", () => {
    const plain = normalizeBaseUrl("https://api.anthropic.com", "anthropic");
    expect(plain.ok).toBe(true);
    expect(plain.rootUrl).toBe("https://api.anthropic.com");
    expect(plain.baseUrl).toBe("https://api.anthropic.com/v1");
    const path = normalizeBaseUrl("https://open.bigmodel.cn/api/anthropic/", "anthropic");
    expect(path.rootUrl).toBe("https://open.bigmodel.cn/api/anthropic");
    expect(path.baseUrl).toBe("https://open.bigmodel.cn/api/anthropic/v1");
    const withV1 = normalizeBaseUrl("https://api.anthropic.com/v1", "anthropic");
    expect(withV1.rootUrl).toBe("https://api.anthropic.com");
    expect(withV1.baseUrl).toBe("https://api.anthropic.com/v1");
  });

  it("openai-responses：与 openai-chat 同口径；query 被剔除", () => {
    const responses = normalizeBaseUrl("https://api.openai.com/v1", "openai-responses");
    expect(responses.baseUrl).toBe("https://api.openai.com/v1");
    expect(responses.rootUrl).toBe("https://api.openai.com");
    const bare = normalizeBaseUrl("https://api.openai.com", "openai-responses");
    expect(bare.baseUrl).toBe("https://api.openai.com/v1");
    const query = normalizeBaseUrl("https://api.deepseek.com/v1?foo=1", "openai-chat");
    expect(query.baseUrl).toBe("https://api.deepseek.com/v1");
  });
});

describe("formatConfigPath", () => {
  it("短路径原样返回，空值返回占位", () => {
    expect(formatConfigPath("C:\\Users\\me\\.claude\\settings.json")).toBe(
      "C:\\Users\\me\\.claude\\settings.json",
    );
    expect(formatConfigPath(undefined)).toBe("—");
    expect(formatConfigPath("")).toBe("—");
  });

  it("长路径中间截断并保留首尾", () => {
    const path = "C:\\Users\\Jackey\\AppData\\Roaming\\Claude\\settings.json";
    const out = formatConfigPath(path, 30);
    expect(out.length).toBeLessThanOrEqual(30);
    expect(out).toContain("…");
    expect(out.startsWith("C:")).toBe(true);
    expect(out.endsWith("settings.json")).toBe(true);
  });
});

describe("verifyResultMap / verifyAllApplied", () => {
  const results: AgentBindingVerifyItem[] = [
    { agentId: "claude-code", status: "applied" },
    { agentId: "codex", status: "drift", detail: "漂移字段：model(changed)" },
  ];

  it("按 agentId 建索引", () => {
    const map = verifyResultMap(results);
    expect(map["claude-code"]?.status).toBe("applied");
    expect(map["codex"]?.detail).toContain("漂移");
  });

  it("全部 applied 才为 true；空数组视为通过", () => {
    expect(verifyAllApplied([{ agentId: "a", status: "applied" }])).toBe(true);
    expect(verifyAllApplied(results)).toBe(false);
    expect(verifyAllApplied([])).toBe(true);
  });
});

describe("isApiKeyMissing / formatAppliedAt", () => {
  it("仅在 apiKey 为空串时判定缺失", () => {
    expect(isApiKeyMissing(makeProvider({ apiKey: "" }))).toBe(true);
    expect(isApiKeyMissing(makeProvider({ apiKey: "sk-x" }))).toBe(false);
    expect(isApiKeyMissing(undefined)).toBe(false);
  });

  it("时间戳格式化为本地可读时间，非法值返回空串", () => {
    expect(formatAppliedAt(undefined)).toBe("");
    expect(formatAppliedAt(0)).toBe("");
    expect(formatAppliedAt(Number.NaN)).toBe("");
    const out = formatAppliedAt(1_700_000_000_000);
    expect(out).toMatch(/^\d{4}-\d{2}-\d{2} \d{2}:\d{2}$/);
  });
});

describe("effectiveAgentDraft / isDraftDirty（行内绑定草稿）", () => {
  it("未手动编辑时回退台账绑定值，无绑定则为空草稿", () => {
    expect(effectiveAgentDraft(makeBinding(), undefined)).toEqual({
      providerId: "p1",
      model: "deepseek-chat",
    });
    expect(effectiveAgentDraft(undefined, undefined)).toEqual({ providerId: "", model: "" });
  });

  it("手动草稿优先于台账", () => {
    expect(
      effectiveAgentDraft(makeBinding(), { providerId: "p2", model: "m2" }),
    ).toEqual({ providerId: "p2", model: "m2" });
  });

  it("已绑定行：供应商或模型与台账不同即脏，完全一致不脏", () => {
    const binding = makeBinding();
    expect(isDraftDirty({ providerId: "p1", model: "deepseek-chat" }, binding)).toBe(false);
    expect(isDraftDirty({ providerId: "p2", model: "deepseek-chat" }, binding)).toBe(true);
    expect(isDraftDirty({ providerId: "p1", model: "other-model" }, binding)).toBe(true);
    // 首尾空白差异视为相同（提交时 trim）。
    expect(isDraftDirty({ providerId: " p1 ", model: " deepseek-chat " }, binding)).toBe(false);
  });

  it("未绑定行：选了供应商或模型即脏，空草稿不脏", () => {
    expect(isDraftDirty({ providerId: "", model: "" }, undefined)).toBe(false);
    expect(isDraftDirty({ providerId: "p1", model: "" }, undefined)).toBe(true);
    expect(isDraftDirty({ providerId: "", model: "m" }, undefined)).toBe(true);
  });
});

describe("findDedicatedKeyForAgent（解绑同时吊销候选）", () => {
  function makeKey(overrides: Partial<UnifiedApiKeyView> = {}): UnifiedApiKeyView {
    return {
      id: "key-1",
      name: "Claude 专用 Key",
      createdAt: 1_700_000_000_000,
      revokedAt: null,
      revoked: false,
      lastUsedAt: null,
      bizNamespace: null,
      client: "claude-code",
      ...overrides,
    } as UnifiedApiKeyView;
  }

  it("只匹配 client 精确等于 agentId 且未吊销的 Key", () => {
    const keys = [
      makeKey({ id: "k-claude", client: "claude-code" }),
      makeKey({ id: "k-codex", client: "codex" }),
      makeKey({ id: "k-generic", client: null }),
      makeKey({ id: "k-revoked", client: "claude-code", revoked: true }),
    ];
    expect(findDedicatedKeyForAgent(keys, "claude-code")?.id).toBe("k-claude");
    expect(findDedicatedKeyForAgent(keys, "codex")?.id).toBe("k-codex");
    expect(findDedicatedKeyForAgent(keys, "dsh")).toBeUndefined();
  });

  it("多条匹配时取 createdAt 最新的一条", () => {
    const keys = [
      makeKey({ id: "old", createdAt: 1_700_000_000_000 }),
      makeKey({ id: "new", createdAt: 1_700_000_001_000 }),
    ];
    expect(findDedicatedKeyForAgent(keys, "claude-code")?.id).toBe("new");
  });

  it("空列表 / 无 client 标记时返回 undefined（UI 保留诚实说明文案）", () => {
    expect(findDedicatedKeyForAgent([], "claude-code")).toBeUndefined();
    expect(findDedicatedKeyForAgent([makeKey({ client: null })], "claude-code")).toBeUndefined();
  });
});

describe("§13.2 平台订阅账号候选与表单校验", () => {
  function makePlatform(overrides: Partial<PlatformProviderProjection> = {}): PlatformProviderProjection {
    return {
      id: "wb-cn",
      name: "WorkBuddy 国内版",
      kind: "platform",
      readOnly: true,
      namespace: "wb-cn",
      enabled: true,
      accountCount: 2,
      usableAccountCount: 2,
      models: ["wb-cn/deepseek-chat", "wb-cn/gpt-5"],
      ...overrides,
    };
  }

  it("buildBindingCandidates 合并 API 供应商与平台投影，平台项带只读/命名空间标记", () => {
    const candidates = buildBindingCandidates([makeProvider()], [makePlatform()]);
    expect(candidates).toHaveLength(2);
    expect(candidates[0]).toMatchObject({ id: "p1", kind: "provider" });
    expect(candidates[1]).toMatchObject({
      id: "wb-cn",
      kind: "platform",
      readOnly: true,
      namespace: "wb-cn",
      usableAccountCount: 2,
    });
    expect(findBindingCandidate(candidates, "wb-cn")?.kind).toBe("platform");
  });

  it("平台无可用账号时校验拦截并提示登录（provider_platform_unavailable 前端门禁）", () => {
    const platform = makePlatform({ usableAccountCount: 0, accountCount: 0, models: ["m1"] });
    const message = validateBindingForm({
      providerId: "wb-cn",
      model: "wb-cn/m1",
      providers: [],
      platformProviders: [platform],
    });
    expect(message).toContain("暂无可用账号");
    expect(platformHasAccounts(platform)).toBe(false);
    expect(platformOptionDisabled(platform)).toBe(true);
    expect(platformOptionLabel(platform)).toContain("暂无可用账号");
  });

  it("平台无模型目录时校验拦截并禁用选项", () => {
    const platform = makePlatform({ models: [] });
    const message = validateBindingForm({
      providerId: "wb-cn",
      model: "x",
      providers: [],
      platformProviders: [platform],
    });
    expect(message).toContain("暂无可用模型");
    expect(platformOptionDisabled(platform)).toBe(true);
    expect(platformOptionLabel(platform)).toContain("暂无模型");
  });

  it("平台模型不在在册目录时拒绝；在册且有账号时通过", () => {
    const platform = makePlatform();
    const bad = validateBindingForm({
      providerId: "wb-cn",
      model: "wb-cn/not-in-catalog",
      providers: [],
      platformProviders: [platform],
    });
    expect(bad).toContain("不在该 Agent 当前可用模型目录");
    const ok = validateBindingForm({
      providerId: "wb-cn",
      model: "wb-cn/gpt-5",
      providers: [],
      platformProviders: [platform],
    });
    expect(ok).toBeNull();
    expect(platformOptionDisabled(platform)).toBe(false);
    expect(platformOptionLabel(platform)).toContain("2 个可用");
  });

  it("平台未选模型时提示选择，不回退到 API 供应商分支", () => {
    const message = validateBindingForm({
      providerId: "wb-cn",
      model: "  ",
      providers: [makeProvider()],
      platformProviders: [makePlatform()],
    });
    expect(message).toBe("请选择 Agent 模型");
  });
});

describe("§13.2 findDedicatedKeyForAgentNamespace（按命名空间复用专用 Key）", () => {
  function makeKey(overrides: Partial<UnifiedApiKeyView> = {}): UnifiedApiKeyView {
    return {
      id: "key-1",
      name: "Claude · wb-cn",
      createdAt: 1_700_000_000_000,
      revokedAt: null,
      revoked: false,
      lastUsedAt: null,
      bizNamespace: null,
      client: "claude-code",
      namespaces: ["wb-cn"],
      plaintext: "bs_secret",
      ...overrides,
    } as UnifiedApiKeyView;
  }

  it("只匹配 client + 命名空间且未吊销的 Key", () => {
    const keys = [
      makeKey({ id: "k-wb", namespaces: ["wb-cn"] }),
      makeKey({ id: "k-trae", namespaces: ["trae-cn"] }),
      makeKey({ id: "k-other-agent", client: "codex", namespaces: ["wb-cn"] }),
      makeKey({ id: "k-revoked", revoked: true, namespaces: ["wb-cn"] }),
    ];
    expect(findDedicatedKeyForAgentNamespace(keys, "claude-code", "wb-cn")?.id).toBe("k-wb");
    expect(findDedicatedKeyForAgentNamespace(keys, "claude-code", "trae-cn")?.id).toBe("k-trae");
    expect(findDedicatedKeyForAgentNamespace(keys, "claude-code", "qoder-cn")).toBeUndefined();
  });

  it("同命名空间多条时优先返回带明文的最新 Key", () => {
    const keys = [
      makeKey({ id: "old-no-plain", createdAt: 1_700_000_001_000, plaintext: null }),
      makeKey({ id: "new-with-plain", createdAt: 1_700_000_002_000, plaintext: "bs_new" }),
    ];
    expect(findDedicatedKeyForAgentNamespace(keys, "claude-code", "wb-cn")?.id).toBe("new-with-plain");
  });

  it("无明文但匹配时仍返回最新一条（调用方据此决定是否新建）", () => {
    const keys = [makeKey({ id: "k-hash-only", plaintext: null })];
    expect(findDedicatedKeyForAgentNamespace(keys, "claude-code", "wb-cn")?.id).toBe("k-hash-only");
  });
});

describe("§13.2 平台思考档位选择（v17.2 方案 A）", () => {
  function makePlatformWithModels(models: PlatformProviderProjection["models"]) {
    return {
      id: "wb-cn",
      name: "WorkBuddy 国内版",
      kind: "platform" as const,
      readOnly: true,
      namespace: "wb-cn",
      enabled: true,
      accountCount: 2,
      usableAccountCount: 2,
      models,
    } satisfies PlatformProviderProjection;
  }

  it("platformModelEffortOptions：字符串数组 / 对象键 / 无档位分别处理", () => {
    expect(platformModelEffortOptions({ id: "m", reasoningEfforts: ["low", "high"] })).toEqual([
      "low",
      "high",
    ]);
    expect(platformModelEffortOptions({ id: "m", reasoningEfforts: { low: "low", high: "high" } })).toEqual([
      "low",
      "high",
    ]);
    expect(platformModelEffortOptions({ id: "m", reasoningEfforts: false })).toEqual([]);
    expect(platformModelEffortOptions({ id: "m" })).toEqual([]);
    expect(platformModelEffortOptions(undefined)).toEqual([]);
    // 空白 / 非字符串元素被过滤。
    expect(platformModelEffortOptions({ id: "m", reasoningEfforts: ["low", "  ", 3] as unknown })).toEqual([
      "low",
    ]);
  });

  it("selectedEffortOptions：未初始化默认全选；已初始化按可选项求交；空数组表示全取消", () => {
    const options = ["low", "high"];
    expect(selectedEffortOptions(options, undefined)).toEqual(["low", "high"]);
    expect(selectedEffortOptions(options, ["high"])).toEqual(["high"]);
    // 失效档位（旧草稿残留）被过滤，顺序按可选项。
    expect(selectedEffortOptions(options, ["high", "ghost"])).toEqual(["high"]);
    expect(selectedEffortOptions(options, [])).toEqual([]);
  });

  it("toggleEffortSelection：未初始化以全选为底切换；跨模型互不污染", () => {
    const options = ["low", "high"];
    const afterOff = toggleEffortSelection(undefined, "m1", options, "low");
    expect(afterOff["m1"]).toEqual(["high"]);
    const afterOn = toggleEffortSelection(afterOff, "m1", options, "low");
    expect(afterOn["m1"]).toEqual(["low", "high"]);
    // 另一模型的选择保留。
    const withOther = toggleEffortSelection(afterOn, "m2", options, "high");
    expect(withOther["m1"]).toEqual(["low", "high"]);
    expect(withOther["m2"]).toEqual(["low"]);
  });

  it("buildBindingCandidates 把对象模型归一为 id 清单并保留 modelInfos", () => {
    const platform = makePlatformWithModels([
      { id: "deepseek-chat", reasoningEfforts: ["low", "high"], defaultEffort: "high" },
      "gpt-5",
    ]);
    const candidates = buildBindingCandidates([], [platform]);
    expect(candidates).toHaveLength(1);
    expect(candidates[0]?.models).toEqual(["deepseek-chat", "gpt-5"]);
    expect(candidates[0]?.modelInfos).toEqual([
      { id: "deepseek-chat", reasoningEfforts: ["low", "high"], defaultEffort: "high" },
      { id: "gpt-5" },
    ]);
    expect(findCandidateModelInfo(candidates[0], "deepseek-chat")?.defaultEffort).toBe("high");
  });

  it("buildPlatformApplyModels：有档位模型提交归一对象，无档位模型保持裸字符串", () => {
    const platform = makePlatformWithModels([
      {
        id: "deepseek-chat",
        name: "DeepSeek Chat",
        reasoningEfforts: ["low", "high"],
        contextWindow: 128000,
        maxTokens: 4096,
        input: ["text"],
      },
      "gpt-5",
    ]);
    const candidate = buildBindingCandidates([], [platform])[0]!;
    const draft = { providerId: "wb-cn", model: "deepseek-chat" };
    const models = buildPlatformApplyModels(candidate, draft);
    expect(models).toEqual([
      {
        id: "deepseek-chat",
        name: "DeepSeek Chat",
        contextWindow: 128000,
        maxTokens: 4096,
        input: ["text"],
        reasoningEfforts: { low: "low", high: "high" },
      },
      "gpt-5",
    ]);
  });

  it("buildPlatformApplyModels：档位子集按选择提交；全部取消提交 false（dsh 显式关闭）", () => {
    const platform = makePlatformWithModels([
      { id: "deepseek-chat", reasoningEfforts: ["low", "high"] },
    ]);
    const candidate = buildBindingCandidates([], [platform])[0]!;

    const subset = buildPlatformApplyModels(candidate, {
      providerId: "wb-cn",
      model: "deepseek-chat",
      effortSelection: { "deepseek-chat": ["high"] },
    });
    expect(subset).toEqual([{ id: "deepseek-chat", reasoningEfforts: { high: "high" } }]);

    const none = buildPlatformApplyModels(candidate, {
      providerId: "wb-cn",
      model: "deepseek-chat",
      effortSelection: { "deepseek-chat": [] },
    });
    expect(none).toEqual([{ id: "deepseek-chat", reasoningEfforts: false }]);
  });

  it("buildPlatformApplyModels：纯字符串平台候选保持字符串数组（旧行为不变）", () => {
    const platform = makePlatformWithModels(["deepseek-chat", "gpt-5"]);
    const candidate = buildBindingCandidates([], [platform])[0]!;
    expect(buildPlatformApplyModels(candidate, { providerId: "wb-cn", model: "deepseek-chat" })).toEqual([
      "deepseek-chat",
      "gpt-5",
    ]);
    expect(buildPlatformApplyModels(undefined, { providerId: "", model: "" })).toEqual([]);
  });

  it("validateBindingForm 接受对象形态平台模型 id", () => {
    const platform = makePlatformWithModels([{ id: "deepseek-chat", reasoningEfforts: ["low"] }]);
    const ok = validateBindingForm({
      providerId: "wb-cn",
      model: "deepseek-chat",
      providers: [],
      platformProviders: [platform],
    });
    expect(ok).toBeNull();
    const bad = validateBindingForm({
      providerId: "wb-cn",
      model: "not-in-catalog",
      providers: [],
      platformProviders: [platform],
    });
    expect(bad).toContain("不在该 Agent 当前可用模型目录");
  });
});

describe("D5 显式添加 / 编辑抽屉表单状态", () => {
  function makeTarget(overrides: Partial<AgentBindingTarget> = {}): AgentBindingTarget {
    return {
      agentId: "claude-code",
      label: "Claude Code",
      installed: true,
      configPath: "~/.claude/settings.json",
      supportsModel: true,
      ...overrides,
    };
  }

  it("emptyBindingForm 初始全空：不预填目标 / 供应商 / 模型", () => {
    expect(emptyBindingForm()).toEqual({ agentId: "", providerId: "", model: "" });
  });

  it("bindingToFormState 用已有绑定回填编辑表单（agentId 固定）", () => {
    const form = bindingToFormState(makeBinding({ agentId: "codex", model: "gpt-5" }));
    expect(form).toMatchObject({ agentId: "codex", providerId: "p1", model: "gpt-5" });
  });

  it("agentTargetOptionLabel 诚实标注安装检测结果", () => {
    expect(agentTargetOptionLabel(makeTarget({ installed: true }))).toContain("已安装");
    expect(agentTargetOptionLabel(makeTarget({ installed: false }))).toContain("未检测到配置文件");
  });

  it("groupAgentTargets 按安装状态分组且保持后端顺序", () => {
    const groups = groupAgentTargets([
      makeTarget({ agentId: "a", installed: true }),
      makeTarget({ agentId: "b", installed: false }),
      makeTarget({ agentId: "c", installed: true }),
    ]);
    expect(groups.installed.map((t) => t.agentId)).toEqual(["a", "c"]);
    expect(groups.notInstalled.map((t) => t.agentId)).toEqual(["b"]);
  });

  it("validateBindingForm：抽屉流程必须先选目标；不可写目标被拦截；完整表单通过", () => {
    const providers = [makeProvider()];
    // 未选目标（agentId 传空串）
    expect(
      validateBindingForm({ agentId: "", providerId: "p1", model: "m", providers }),
    ).toContain("选择要绑定的 Agent");
    // 目标被静态元数据标记不可写（fail-closed）
    expect(
      validateBindingForm({
        agentId: "claude-code",
        providerId: "p1",
        model: "m",
        providers,
        targetDisabled: true,
        targetDisabledReason: "该 Agent 暂不支持写入",
      }),
    ).toContain("暂不支持写入");
    // 完整显式表单通过
    expect(
      validateBindingForm({
        agentId: "claude-code",
        providerId: "p1",
        model: "deepseek-chat",
        providers,
      }),
    ).toBeNull();
  });
});
