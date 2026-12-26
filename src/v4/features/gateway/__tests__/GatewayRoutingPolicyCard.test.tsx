// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { GatewayRoutingPolicyCard } from "../GatewayRoutingPolicyCard";

const apiMock = vi.hoisted(() => ({
  saveUnifiedGatewayConfig: vi.fn(async (_payload: Record<string, unknown>) => ({ ok: true })),
  asError: (e: unknown) => (e instanceof Error ? e.message : String(e)),
}));
vi.mock("@/lib/api", () => apiMock);

const routingApiMock = vi.hoisted(() => ({
  listRoutingStrategies: vi.fn(async () => ({
    builtin: [],
    reserved: [],
    custom: [{ name: "pool-a", base: "fast" }],
  })),
}));
vi.mock("@/lib/api/routing-strategies", () => routingApiMock);
vi.mock("sonner", () => ({ toast: vi.fn() }));

const UNIFIED = {
  config: {
    enabled: true,
    bind_addr: "127.0.0.1",
    port: 17890,
    allow_non_loopback: false,
    log_keep: 200,
    log_bodies: false,
    per_key_rate_limit: null,
    max_rotate: 2,
    sanitize_fingerprints: true,
    prompt_mode: "passthrough",
    prompt_file: null,
    sticky_ttl_ms: 1800000,
    max_body_mb: 16,
    namespaces: ["float"],
    default_namespace: null,
    groups: { fast: ["float/gpt-4o"] },
    fallback_chains: { float: ["other/gpt-4o"] },
    upstream_routing: { float: "weight" },
    custom_routings: { "smart-la": "fast" },
    upstream_proxy: null,
    source_max_concurrency: 8,
    source_max_rpm: 0,
    account_max_concurrency: 2,
    account_max_rpm: 0,
    queue_max_wait_ms: 30000,
  },
} as never;

afterEach(() => { cleanup(); vi.clearAllMocks(); });

describe("GatewayRoutingPolicyCard", () => {
  it("渲染当前 groups / fallback_chains / 限流值，编辑后保存完整配置", async () => {
    const setBusy = vi.fn();
    const loadUnified = vi.fn(async () => undefined);
    render(<GatewayRoutingPolicyCard unified={UNIFIED} busy={false} guardWrite={() => true} setBusy={setBusy} loadUnified={loadUnified} />);
    const groups = document.querySelector('[data-role="routing-groups"]') as HTMLTextAreaElement;
    expect(groups.value).toContain("fast");
    const proxy = document.querySelector('[data-role="routing-upstream-proxy"]') as HTMLInputElement;
    fireEvent.change(proxy, { target: { value: "http://127.0.0.1:7890" } });
    fireEvent.change(document.querySelector('[data-role="routing-source-concurrency"]')!, { target: { value: "12" } });
    fireEvent.change(document.querySelector('[data-role="routing-account-rpm"]')!, { target: { value: "60" } });
    fireEvent.click(screen.getByRole("button", { name: "保存配置" }));
    await waitFor(() => expect(apiMock.saveUnifiedGatewayConfig).toHaveBeenCalledTimes(1));
    const payload = apiMock.saveUnifiedGatewayConfig.mock.calls[0][0] as Record<string, unknown>;
    expect(payload.groups).toEqual({ fast: ["float/gpt-4o"] });
    expect(payload.fallback_chains).toEqual({ float: ["other/gpt-4o"] });
    expect(payload.upstream_routing).toEqual({ float: "weight" });
    expect(payload.custom_routings).toEqual({ "smart-la": "fast" });
    expect(payload.upstream_proxy).toBe("http://127.0.0.1:7890");
    expect(payload.source_max_concurrency).toBe(12);
    expect(payload.account_max_rpm).toBe(60);
    await waitFor(() => expect(loadUnified).toHaveBeenCalled());
  });

  it("非法 JSON 报错且不调用保存", async () => {
    render(<GatewayRoutingPolicyCard unified={UNIFIED} busy={false} guardWrite={() => true} setBusy={vi.fn()} loadUnified={vi.fn(async () => undefined)} />);
    fireEvent.change(document.querySelector('[data-role="routing-groups"]')!, { target: { value: "[bad" } });
    fireEvent.click(screen.getByRole("button", { name: "保存配置" }));
    await waitFor(() => expect(screen.getByRole("alert").textContent).toContain("groups 不是合法 JSON"));
    expect(apiMock.saveUnifiedGatewayConfig).not.toHaveBeenCalled();
  });

  it("custom_routings 编辑后随保存提交，并拒绝占用保留名 / 非法基础策略", async () => {
    render(<GatewayRoutingPolicyCard unified={UNIFIED} busy={false} guardWrite={() => true} setBusy={vi.fn()} loadUnified={vi.fn(async () => undefined)} />);
    const custom = document.querySelector('[data-role="routing-custom-routings"]') as HTMLTextAreaElement;
    expect(custom.value).toContain("smart-la");
    fireEvent.change(custom, { target: { value: '{"pool-a":"pace","pool-b":"weight"}' } });
    fireEvent.click(screen.getByRole("button", { name: "保存配置" }));
    await waitFor(() => expect(apiMock.saveUnifiedGatewayConfig).toHaveBeenCalledTimes(1));
    const payload = apiMock.saveUnifiedGatewayConfig.mock.calls[0][0] as Record<string, unknown>;
    expect(payload.custom_routings).toEqual({ "pool-a": "pace", "pool-b": "weight" });

    apiMock.saveUnifiedGatewayConfig.mockClear();
    fireEvent.change(custom, { target: { value: '{"smart":"fast"}' } });
    fireEvent.click(screen.getByRole("button", { name: "保存配置" }));
    await waitFor(() => expect(screen.getByRole("alert").textContent).toContain("不能占用内置 / 保留名"));
    expect(apiMock.saveUnifiedGatewayConfig).not.toHaveBeenCalled();

    fireEvent.change(custom, { target: { value: '{"pool-a":"nope"}' } });
    fireEvent.click(screen.getByRole("button", { name: "保存配置" }));
    await waitFor(() => expect(screen.getByRole("alert").textContent).toContain("基础策略不受支持"));
    expect(apiMock.saveUnifiedGatewayConfig).not.toHaveBeenCalled();
  });

  it("展示已注册自定义策略清单（name → base）", async () => {
    render(<GatewayRoutingPolicyCard unified={UNIFIED} busy={false} guardWrite={() => true} setBusy={vi.fn()} loadUnified={vi.fn(async () => undefined)} />);
    await waitFor(() => expect(routingApiMock.listRoutingStrategies).toHaveBeenCalledTimes(1));
    const list = document.querySelector('[data-role="routing-strategy-list"]') as HTMLElement;
    expect(list.textContent).toContain("pool-a");
    expect(list.textContent).toContain("fast");
  });

  it("保存失败时保留后端错误提示", async () => {
    apiMock.saveUnifiedGatewayConfig.mockRejectedValueOnce(
      new Error("[routing_strategy_unregistered] upstream_routing.float 引用未注册策略 missing-pool"),
    );
    render(<GatewayRoutingPolicyCard unified={UNIFIED} busy={false} guardWrite={() => true} setBusy={vi.fn()} loadUnified={vi.fn(async () => undefined)} />);
    fireEvent.click(screen.getByRole("button", { name: "保存配置" }));
    await waitFor(() => expect(screen.getByRole("alert").textContent).toContain("missing-pool"));
    expect(apiMock.saveUnifiedGatewayConfig).toHaveBeenCalledTimes(1);
  });
});
