// @vitest-environment jsdom
// B5 补测 A2-18：RoutingPoliciesPanels 三处表单校验（规则 / 中间件 / 路由组空名）
// 统一走 sonner toast.error，不调用原生 window.alert，且校验失败不触发保存。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { MiddlewarePanel, RouteGroupsPanel, RoutingRulesPanel } from "../RoutingPoliciesPanels";
import { emptyV4Policies } from "@/lib/api/policies";
import type { V4PoliciesApi } from "../useV4Policies";

const apiMocks = vi.hoisted(() => ({
  getV4Policies: vi.fn(),
  saveV4Policies: vi.fn(),
  asError: vi.fn((e: unknown) => (e instanceof Error ? e.message : String(e))),
}));
vi.mock("@/lib/api", () => ({ ...apiMocks }));

const sonnerMocks = vi.hoisted(() => ({
  error: vi.fn(),
  success: vi.fn(),
  message: vi.fn(),
  warning: vi.fn(),
}));
vi.mock("sonner", () => ({ toast: Object.assign(vi.fn(), sonnerMocks) }));

function makeApi(): V4PoliciesApi {
  return {
    policies: emptyV4Policies(),
    loading: false,
    error: null,
    saving: false,
    reload: vi.fn(async () => undefined),
    save: vi.fn(async () => true),
    setPolicies: vi.fn(),
  };
}

let alertSpy: ReturnType<typeof vi.spyOn>;

beforeEach(() => {
  vi.clearAllMocks();
  alertSpy = vi.spyOn(window, "alert").mockImplementation(() => undefined);
});

afterEach(() => {
  cleanup();
  alertSpy.mockRestore();
});

describe("RoutingPoliciesPanels · A2-18 校验用 toast.error", () => {
  it("规则空名保存：toast.error 且不调 window.alert / 不保存", async () => {
    const api = makeApi();
    render(<RoutingRulesPanel api={api} />);

    fireEvent.click(screen.getByRole("button", { name: /新建规则/ }));
    fireEvent.click(await screen.findByRole("button", { name: /保存规则/ }));

    await waitFor(() => expect(sonnerMocks.error).toHaveBeenCalledWith("请填写规则名称"));
    expect(alertSpy).not.toHaveBeenCalled();
    expect(api.save).not.toHaveBeenCalled();
  });

  it("中间件空名保存：toast.error 且不调 window.alert / 不保存", async () => {
    const api = makeApi();
    render(<MiddlewarePanel api={api} />);

    fireEvent.click(screen.getByRole("button", { name: /新建中间件/ }));
    fireEvent.click(await screen.findByRole("button", { name: /保存中间件/ }));

    await waitFor(() => expect(sonnerMocks.error).toHaveBeenCalledWith("请填写中间件名称"));
    expect(alertSpy).not.toHaveBeenCalled();
    expect(api.save).not.toHaveBeenCalled();
  });

  it("路由组空名保存：toast.error 且不调 window.alert / 不保存", async () => {
    const api = makeApi();
    render(<RouteGroupsPanel api={api} />);

    fireEvent.click(screen.getByRole("button", { name: /新建路由组/ }));
    fireEvent.click(await screen.findByRole("button", { name: /保存路由组/ }));

    await waitFor(() => expect(sonnerMocks.error).toHaveBeenCalledWith("请填写路由组名称"));
    expect(alertSpy).not.toHaveBeenCalled();
    expect(api.save).not.toHaveBeenCalled();
  });
});
