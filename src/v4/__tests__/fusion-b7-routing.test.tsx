// W8-B7 · 路由面板测试（node 环境）：renderToStaticMarkup 标记断言 + routing-logic 纯函数 / 注入流断言。
// 真实五层 wrapper 在模块层 mock，避免拉入 client 链；交互流通过注入 api 调用。

import { describe, expect, it, vi, beforeEach } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";

vi.mock("@/lib/api/fusion-wave4", () => ({
  fusionStrategyPickPreview: vi.fn(),
  fusionNetproxyDecidePreview: vi.fn(),
}));
vi.mock("@/lib/api/fusion-wave56", () => ({
  fusionRouteReplayPreview: vi.fn(),
  fusionRouteAccessPreview: vi.fn(),
}));

import { FusionRoutingLab } from "../features/fusion/routing/FusionRoutingLab";
import {
  ROUTING_STRATEGIES,
  extractError,
  normalizeCount,
  normalizeOptionalJson,
  runAccessFlow,
  runNetproxyFlow,
  runReplayFlow,
  runStrategyPickFlow,
  toPreviewView,
  type RoutingApi,
} from "../features/fusion/routing/routing-logic";

const mockApi = (overrides: Partial<RoutingApi> = {}): RoutingApi => ({
  strategyPick: vi.fn(async () => ({ seq: ["a", "b"] })),
  netproxyDecide: vi.fn(async () => ({ decision: "direct" })),
  routeReplay: vi.fn(async () => ({ afterCursor: "c1" })),
  routeAccess: vi.fn(async () => ({ allowed: true })),
  ...overrides,
});

describe("FusionRoutingLab · SSR 标记渲染", () => {
  it("渲染面板标题与分组标题", () => {
    const html = renderToStaticMarkup(<FusionRoutingLab />);
    expect(html).toContain("融合路由实验室（只读预览）");
    expect(html).toContain("多策略选号序列试算");
    expect(html).toContain("出站代理规则决策（netproxy）");
    expect(html).toContain("路由事件回放 / 访问预览");
  });

  it("渲染选号策略触发器与次数输入框", () => {
    const html = renderToStaticMarkup(<FusionRoutingLab />);
    expect(html).toContain('data-testid="fusion-routing-strategy-trigger"');
    expect(html).toContain('data-testid="fusion-routing-count"');
    expect(html).toContain('data-testid="fusion-routing-candidates"');
  });

  it("渲染代理解析目标 URL 输入框（默认示例地址）", () => {
    const html = renderToStaticMarkup(<FusionRoutingLab />);
    expect(html).toContain('data-testid="fusion-routing-target-url"');
    expect(html).toContain("https://api.openai.com/v1/models");
  });

  it("渲染回放游标与访问参数输入框", () => {
    const html = renderToStaticMarkup(<FusionRoutingLab />);
    expect(html).toContain('data-testid="fusion-routing-after-cursor"');
    expect(html).toContain('data-testid="fusion-routing-params"');
  });

  it("三个操作按钮均带 data-testid 且文案正确", () => {
    const html = renderToStaticMarkup(<FusionRoutingLab />);
    expect(html).toContain('data-testid="fusion-routing-pick-button"');
    expect(html).toContain("运行选号试算");
    expect(html).toContain('data-testid="fusion-routing-proxy-button"');
    expect(html).toContain("测试代理解析");
    expect(html).toContain('data-testid="fusion-routing-replay-button"');
    expect(html).toContain("加载路由活动游标回放预览");
  });

  it("结果容器占位标记存在（未请求时展示空态）", () => {
    const html = renderToStaticMarkup(<FusionRoutingLab />);
    expect(html).toContain('data-testid="fusion-routing-pick-result-placeholder"');
    expect(html).toContain('data-testid="fusion-routing-proxy-result-placeholder"');
    expect(html).toContain('data-testid="fusion-routing-replay-result-placeholder"');
    expect(html).toContain('data-testid="fusion-routing-access-result-placeholder"');
  });

  it("策略枚举包含 round_robin / swrr / session / sticky", () => {
    expect(ROUTING_STRATEGIES).toEqual(["round_robin", "swrr", "session", "sticky"]);
  });
});

describe("routing-logic · 纯函数", () => {
  it("normalizeCount：合法次数回退原值，非法值回退 5", () => {
    expect(normalizeCount("3")).toBe(3);
    expect(normalizeCount("0")).toBe(5);
    expect(normalizeCount("-2")).toBe(5);
    expect(normalizeCount("")).toBe(5);
    expect(normalizeCount("abc", 8)).toBe(8);
  });

  it("normalizeOptionalJson：空串归一为 undefined，去空白后保留内容", () => {
    expect(normalizeOptionalJson("")).toBeUndefined();
    expect(normalizeOptionalJson("   ")).toBeUndefined();
    expect(normalizeOptionalJson(" [] ")).toBe("[]");
  });

  it("toPreviewView：null/空值给占位文案，对象序列化保留字段", () => {
    expect(toPreviewView(null).text).toBe("（空结果）");
    expect(toPreviewView(undefined).text).toBe("（空结果）");
    const view = toPreviewView({ picked: "swrr" });
    expect(view.text).toContain("picked");
    expect(view.text).toContain("swrr");
  });

  it("extractError：Error / 字符串 / 信封对象 / 裸对象分别归一化", () => {
    expect(extractError(new Error("boom"))).toBe("boom");
    expect(extractError("文本错误")).toBe("文本错误");
    expect(extractError({ error: "拒绝访问" })).toBe("拒绝访问");
    expect(extractError({ message: "超时" })).toBe("超时");
    expect(extractError({ code: "X" })).toBe("未知错误");
  });
});

describe("routing-logic · 注入交互流", () => {
  beforeEach(() => vi.clearAllMocks());

  it("runStrategyPickFlow：成功调用预览 API 并投影结果", async () => {
    const api = mockApi();
    const outcome = await runStrategyPickFlow(api, { strategy: "swrr", countRaw: "4", candidatesJson: '["a","b"]' });
    expect(api.strategyPick).toHaveBeenCalledWith({
      strategy: "swrr",
      count: 4,
      candidatesJson: '["a","b"]',
    });
    expect(outcome.error).toBeNull();
    expect(outcome.view?.text).toContain("a");
  });

  it("runStrategyPickFlow：API 抛错时归一化错误且不抛异常", async () => {
    const api = mockApi({ strategyPick: vi.fn(async () => { throw new Error("网络不可达"); }) });
    const outcome = await runStrategyPickFlow(api, { strategy: "round_robin", countRaw: "5", candidatesJson: "" });
    expect(outcome.error).toBe("网络不可达");
    expect(outcome.view).toBeNull();
  });

  it("runNetproxyFlow：目标 URL 与规则 JSON 透传", async () => {
    const api = mockApi();
    const outcome = await runNetproxyFlow(api, { targetUrl: "https://api.example.com/v1/models", rulesJson: "" });
    expect(api.netproxyDecide).toHaveBeenCalledWith({ targetUrl: "https://api.example.com/v1/models", rulesJson: undefined });
    expect(outcome.error).toBeNull();
  });

  it("runReplayFlow：游标为空时透传 undefined", async () => {
    const api = mockApi();
    const outcome = await runReplayFlow(api, { afterCursor: "  " });
    expect(api.routeReplay).toHaveBeenCalledWith({ afterCursor: undefined });
    expect(outcome.view?.text).toContain("c1");
  });

  it("runAccessFlow：访问参数 JSON 透传", async () => {
    const api = mockApi();
    const outcome = await runAccessFlow(api, { paramsJson: '{"route":"coding"}' });
    expect(api.routeAccess).toHaveBeenCalledWith({ paramsJson: '{"route":"coding"}' });
    expect(outcome.error).toBeNull();
  });
});
