import { describe, expect, it } from "vitest";

import { buildV4DeepLinkPatch, parseV4DeepLink } from "../deep-link";

describe("parseV4DeepLink", () => {
  it("解析全部合法参数", () => {
    expect(parseV4DeepLink("?platform=trae&agent=claude-code&tab=usage&view=table&focus=wiring")).toEqual({
      platform: "trae",
      agent: "claude-code",
      tab: "usage",
      view: "table",
      focus: "wiring",
    });
  });

  it("空串返回空对象", () => {
    expect(parseV4DeepLink("")).toEqual({});
    expect(parseV4DeepLink("?")).toEqual({});
  });

  it("非法值被丢弃而不是报错", () => {
    expect(parseV4DeepLink("?platform=nope&view=chart&agent=&tab=&focus=")).toEqual({});
  });

  it("允许不带前导问号", () => {
    expect(parseV4DeepLink("platform=qoder&tab=cost")).toEqual({ platform: "qoder", tab: "cost" });
  });
});

describe("buildV4DeepLinkPatch", () => {
  it("账号页把单平台映射成 Agent 筛选", () => {
    expect(buildV4DeepLinkPatch("accounts", { platform: "trae" })).toEqual({
      state: { accountAgent: "trae" },
      tabs: undefined,
    });
  });

  it("账号页 external 不映射成单一 Agent", () => {
    expect(buildV4DeepLinkPatch("accounts", { platform: "external" }).state).toBeUndefined();
  });

  it("platform=all 也要落到页面筛选（旧 /aggregate 与网关/路由一致）", () => {
    expect(buildV4DeepLinkPatch("accounts", { platform: "all" }).state).toEqual({ accountAgent: "all" });
    expect(buildV4DeepLinkPatch("gateway", { platform: "all" }).state).toEqual({ logPlatform: "all" });
    expect(buildV4DeepLinkPatch("routing", { platform: "all" }).state).toEqual({ simPlatform: "all" });
  });

  it("额度页 platform 写成 quotaPlatform", () => {
    expect(buildV4DeepLinkPatch("quota", { platform: "trae", tab: "usage" }).state).toEqual({
      quotaPlatform: "trae",
      quotaTab: "usage",
    });
  });

  it("agent 参数优先于 platform（同页）", () => {
    const patch = buildV4DeepLinkPatch("accounts", { platform: "trae", agent: "codex" });
    expect(patch.state).toEqual({ accountAgent: "codex" });
  });

  it("网关：平台 → 日志筛选，tab → 子视图", () => {
    expect(buildV4DeepLinkPatch("gateway", { platform: "qoder", tab: "logs" })).toEqual({
      state: { logPlatform: "qoder", gwSub: "logs" },
      tabs: undefined,
    });
  });

  it("路由：平台 → 仿真平台，tab → 分区", () => {
    expect(buildV4DeepLinkPatch("routing", { platform: "workbuddy", tab: "sim" })).toEqual({
      state: { simPlatform: "workbuddy", routeTab: "sim" },
      tabs: undefined,
    });
  });

  it("额度 tab 只接受三档", () => {
    expect(buildV4DeepLinkPatch("quota", { tab: "cost" }).state).toEqual({ quotaTab: "cost" });
    expect(buildV4DeepLinkPatch("quota", { tab: "calendar" }).state).toBeUndefined();
  });

  it("配置写成 v4Tabs.config（含 gen: 子分区）", () => {
    expect(buildV4DeepLinkPatch("config", { tab: "mcp" }).tabs).toEqual({ config: "mcp" });
    expect(buildV4DeepLinkPatch("config", { tab: "gen:wiring" }).tabs).toEqual({ config: "gen:wiring" });
    expect(buildV4DeepLinkPatch("config", { tab: "nope" }).tabs).toBeUndefined();
  });

  it("自动化/隐私写 v4Tabs[dest]", () => {
    expect(buildV4DeepLinkPatch("automation", { tab: "gen:rules" }).tabs).toEqual({ automation: "gen:rules" });
    expect(buildV4DeepLinkPatch("trust", { tab: "gen:diag" }).tabs).toEqual({ trust: "gen:diag" });
  });

  it("账号 view=auth 不写 store（由账号页自己读 query）", () => {
    expect(buildV4DeepLinkPatch("accounts", { view: "auth" }).state).toBeUndefined();
    expect(buildV4DeepLinkPatch("accounts", { view: "table" }).state).toEqual({ accountView: "table" });
  });

  it("focus 只作用于配置页", () => {
    expect(buildV4DeepLinkPatch("config", { focus: "wiring" }).state).toEqual({ configHighlight: "wiring" });
    expect(buildV4DeepLinkPatch("accounts", { focus: "wiring" }).state).toBeUndefined();
  });
});
