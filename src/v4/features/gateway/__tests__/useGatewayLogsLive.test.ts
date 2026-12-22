// @vitest-environment jsdom
// 回归：网关请求日志轮询刷新，卸载后停止，页面隐藏时暂停。
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  GATEWAY_LOGS_POLL_MS,
  useGatewayLogsLive,
} from "../useGatewayLogsLive";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  Object.defineProperty(document, "visibilityState", {
    configurable: true,
    value: "visible",
  });
});

describe("useGatewayLogsLive", () => {
  it("按间隔刷新统一请求日志，卸载后停止", () => {
    vi.useFakeTimers();
    const load = vi.fn(async () => {});
    const { unmount } = renderHook(() => useGatewayLogsLive(load));

    act(() => {
      vi.advanceTimersByTime(GATEWAY_LOGS_POLL_MS);
    });
    expect(load).toHaveBeenCalledTimes(1);

    unmount();
    act(() => {
      vi.advanceTimersByTime(GATEWAY_LOGS_POLL_MS * 3);
    });
    expect(load).toHaveBeenCalledTimes(1);
  });

  it("页面隐藏时跳过轮询，恢复可见时立即刷新", () => {
    vi.useFakeTimers();
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      value: "hidden",
    });
    const load = vi.fn(async () => {});
    renderHook(() => useGatewayLogsLive(load));

    act(() => {
      vi.advanceTimersByTime(GATEWAY_LOGS_POLL_MS);
    });
    expect(load).not.toHaveBeenCalled();

    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      value: "visible",
    });
    act(() => {
      document.dispatchEvent(new Event("visibilitychange"));
    });
    expect(load).toHaveBeenCalledTimes(1);
  });
});