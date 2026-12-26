// @vitest-environment jsdom
// planned 适配位：展示后端下发的 magpie 源码证据与替代路径，不显示可用 2API 端点。

import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render } from "@testing-library/react";

import type { V4Account } from "../../../useAccountsData";
import { UpstreamApi2Status } from "../UpstreamApi2Status";

afterEach(cleanup);

function plannedAccount(over: Partial<V4Account> = {}): V4Account {
  return {
    ref: "upstream:acc-grok",
    name: "Grok Build",
    upstreamId: "acc-grok",
    upstreamAgentId: "grokbuild",
    upstreamPlanned: true,
    upstreamError: "magpie internal/provider/grok.go:1-17：插件私有签名",
    upstreamAlternative: "在 ~/.grok/config.toml 配置本网关",
    ...over,
  } as V4Account;
}

describe("UpstreamApi2Status planned 适配位", () => {
  it("展示源码证据与替代路径，且不显示就绪/端点", () => {
    render(<UpstreamApi2Status account={plannedAccount()} />);
    const root = document.querySelector('[data-role="upstream-api2"]')!;
    expect(root.textContent).toContain("2API 待接线");
    expect(root.textContent).toContain("magpie internal/provider/grok.go:1-17");
    expect(root.textContent).toContain("替代：在 ~/.grok/config.toml 配置本网关");
    expect(document.querySelector('[data-role="upstream-alternative"]')).not.toBeNull();
    expect(root.textContent).not.toContain("2API 已就绪");
  });

  it("缺少 alternative 时不渲染替代行", () => {
    render(<UpstreamApi2Status account={plannedAccount({ upstreamAlternative: null })} />);
    expect(document.querySelector('[data-role="upstream-alternative"]')).toBeNull();
  });
});

function configAccount(over: Partial<V4Account> = {}): V4Account {
  return {
    ref: "upstream:acc-codebuddy",
    name: "CodeBuddy",
    upstreamId: "acc-codebuddy",
    upstreamAgentId: "codebuddy",
    upstreamConfig: true,
    upstreamConfigEvidence: "~/.codebuddy/models.json：取带非空 url/apiKey 的模型条目，Bearer 鉴权，OpenAI 协议",
    upstreamAlternative: "在 upstream_adapters.json 或 BUDDY_SWITCH_UPSTREAM_CODEBUDDY_BASE_URL 覆盖 base",
    ...over,
  } as V4Account;
}

describe("UpstreamApi2Status config 位（按本地配置发现）", () => {
  it("未就绪时展示待配置与发现规则，不呈现 planned 待接线口径或就绪端点", () => {
    render(<UpstreamApi2Status account={configAccount()} />);
    const root = document.querySelector('[data-role="upstream-api2"]')!;
    expect(root.textContent).toContain("2API 待配置");
    expect(root.textContent).toContain("models.json");
    expect(document.querySelector('[data-role="upstream-config-evidence"]')).not.toBeNull();
    expect(root.textContent).toContain("替代：在 upstream_adapters.json");
    expect(root.textContent).not.toContain("2API 待接线");
    expect(root.textContent).not.toContain("2API 已就绪");
  });

  it("就绪后走通用就绪块，不再出现待配置", () => {
    render(
      <UpstreamApi2Status
        account={configAccount({
          upstreamReady: true,
          upstreamEndpoint: "http://127.0.0.1:57900/v1",
          upstreamModelCount: 2,
        })}
      />,
    );
    const root = document.querySelector('[data-role="upstream-api2"]')!;
    expect(root.textContent).toContain("2API 已就绪");
    expect(root.textContent).not.toContain("2API 待配置");
  });
});