// W8-B7 · 供应商面板测试（node 环境）：renderToStaticMarkup 标记断言 + providers-logic 纯函数 / 注入流断言。

import { describe, expect, it, vi, beforeEach } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";

vi.mock("@/lib/api/fusion-wave4", () => ({
  fusionProviderSchemaDescribe: vi.fn(),
  fusionProviderSchemaValidate: vi.fn(),
}));
vi.mock("@/lib/api/fusion-wave56", () => ({
  fusionAggregateCatalogPreview: vi.fn(),
  fusionCodexCatalogPreview: vi.fn(),
}));
vi.mock("@/lib/api/fusion-exec", () => ({ fusionExecModelsFetch: vi.fn() }));

import { FusionProvidersPanel } from "../features/fusion/providers/FusionProvidersPanel";
import {
  PROVIDER_APPS,
  extractModels,
  runAggregateCatalogFlow,
  runCodexCatalogFlow,
  runDescribeFlow,
  runModelsFetchFlow,
  runValidateFlow,
  type ProvidersApi,
} from "../features/fusion/providers/providers-logic";

const mockApi = (overrides: Partial<ProvidersApi> = {}): ProvidersApi => ({
  describe: vi.fn(async () => ({ fields: [] })),
  validate: vi.fn(async () => ({ valid: true })),
  aggregateCatalog: vi.fn(async () => ({ models: ["m-a", "m-b"] })),
  codexCatalog: vi.fn(async () => ({ models: ["codex-m"] })),
  modelsFetch: vi.fn(async () => ({ models: ["gpt-x"], modelCount: 1 })),
  ...overrides,
});

describe("FusionProvidersPanel · SSR 标记渲染", () => {
  it("渲染面板标题与三个功能分组", () => {
    const html = renderToStaticMarkup(<FusionProvidersPanel />);
    expect(html).toContain("融合供应商目录（只读预览）");
    expect(html).toContain("Provider Schema 字段描述与校验");
    expect(html).toContain("聚合模型目录预览");
    expect(html).toContain("上游模型真实拉取");
  });

  it("渲染客户端类型触发器与 Schema 操作按钮", () => {
    const html = renderToStaticMarkup(<FusionProvidersPanel />);
    expect(html).toContain('data-testid="fusion-providers-app-trigger"');
    expect(html).toContain('data-testid="fusion-providers-describe-button"');
    expect(html).toContain("加载 Schema 字段描述");
    expect(html).toContain('data-testid="fusion-providers-validate-button"');
    expect(html).toContain("校验表单值");
  });

  it("渲染成员配置 JSON 与目录预览按钮", () => {
    const html = renderToStaticMarkup(<FusionProvidersPanel />);
    expect(html).toContain('data-testid="fusion-providers-members"');
    expect(html).toContain('data-testid="fusion-providers-catalog-button"');
    expect(html).toContain("加载聚合 / Codex 目录预览");
  });

  it("模型拉取区渲染 Base URL / 密码框 / 获取按钮", () => {
    const html = renderToStaticMarkup(<FusionProvidersPanel />);
    expect(html).toContain('data-testid="fusion-providers-base-url"');
    expect(html).toContain('data-testid="fusion-providers-api-key"');
    expect(html).toContain('type="password"');
    expect(html).toContain('data-testid="fusion-providers-models-button"');
    expect(html).toContain("获取模型列表");
  });

  it("模型数量摘要占位存在（未拉取时为 0）", () => {
    const html = renderToStaticMarkup(<FusionProvidersPanel />);
    expect(html).toContain('data-testid="fusion-providers-models-summary"');
    expect(html).toContain("模型数量：0");
  });

  it("客户端枚举为 claude / codex / gemini", () => {
    expect(PROVIDER_APPS).toEqual(["claude", "codex", "gemini"]);
  });
});

describe("providers-logic · extractModels", () => {
  it("字符串模型列表直接保留并回退计数", () => {
    const view = extractModels({ models: ["a", "b"] });
    expect(view.models).toEqual(["a", "b"]);
    expect(view.modelCount).toBe(2);
    expect(view.error).toBeUndefined();
  });

  it("对象模型取 id / name 字段", () => {
    const view = extractModels({ models: [{ id: "x" }, { name: "y" }] });
    expect(view.models).toEqual(["x", "y"]);
  });

  it("后端 error 字段透传为错误文案", () => {
    const view = extractModels({ models: [], error: "SSRF 已拒绝" });
    expect(view.error).toBe("SSRF 已拒绝");
  });

  it("非对象 / 非数组信封给出错误文案", () => {
    expect(extractModels(null).error).toBe("返回结果不是对象");
    expect(extractModels({ models: "nope" }).error).toBe("models 字段不是数组");
  });
});

describe("providers-logic · 注入交互流", () => {
  beforeEach(() => vi.clearAllMocks());

  it("runDescribeFlow：appType 透传并投影结果", async () => {
    const api = mockApi();
    const outcome = await runDescribeFlow(api, { appType: "codex" });
    expect(api.describe).toHaveBeenCalledWith({ appType: "codex" });
    expect(outcome.error).toBeNull();
  });

  it("runValidateFlow：空 valuesJson 归一为 undefined", async () => {
    const api = mockApi();
    const outcome = await runValidateFlow(api, { appType: "gemini", valuesJson: "   " });
    expect(api.validate).toHaveBeenCalledWith({ appType: "gemini", valuesJson: undefined });
    expect(outcome.error).toBeNull();
  });

  it("runAggregateCatalogFlow：成员 JSON 透传", async () => {
    const api = mockApi();
    const outcome = await runAggregateCatalogFlow(api, { membersJson: '[{"id":"p1"}]' });
    expect(api.aggregateCatalog).toHaveBeenCalledWith({ membersJson: '[{"id":"p1"}]' });
    expect(outcome.view?.text).toContain("m-a");
  });

  it("runCodexCatalogFlow：成员 JSON 作为 inputJson 透传", async () => {
    const api = mockApi();
    const outcome = await runCodexCatalogFlow(api, { membersJson: "[]" });
    expect(api.codexCatalog).toHaveBeenCalledWith({ inputJson: "[]" });
    expect(outcome.view?.text).toContain("codex-m");
  });

  it("runModelsFetchFlow：成功返回模型列表，maxPages 固定 3", async () => {
    const api = mockApi();
    const outcome = await runModelsFetchFlow(api, { baseUrl: "https://api.openai.com", apiKey: "" });
    expect(api.modelsFetch).toHaveBeenCalledWith({
      baseUrl: "https://api.openai.com",
      apiKey: undefined,
      maxPages: 3,
    });
    expect(outcome.error).toBeNull();
    expect(outcome.models.models).toEqual(["gpt-x"]);
  });

  it("runModelsFetchFlow：Base URL 为空时本地拦截，不调用 API", async () => {
    const api = mockApi();
    const outcome = await runModelsFetchFlow(api, { baseUrl: "   ", apiKey: "" });
    expect(api.modelsFetch).not.toHaveBeenCalled();
    expect(outcome.error).toBe("Base URL 不能为空");
  });

  it("runModelsFetchFlow：API 抛错时归一化错误", async () => {
    const api = mockApi({ modelsFetch: vi.fn(async () => { throw new Error("网络失败"); }) });
    const outcome = await runModelsFetchFlow(api, { baseUrl: "https://api.example.com", apiKey: "sk-x" });
    expect(outcome.error).toBe("网络失败");
    expect(outcome.models.models).toEqual([]);
  });
});
