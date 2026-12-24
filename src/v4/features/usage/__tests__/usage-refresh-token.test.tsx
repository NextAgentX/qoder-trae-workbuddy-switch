// @vitest-environment jsdom
// 统一刷新令牌：全页一条传输通道（引用计数）+ 节流合并（首沿立即 / 尾沿补一次）+ 令牌广播。
import { cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { subscribeMock, unsubscribeMock } = vi.hoisted(() => ({
  subscribeMock: vi.fn(),
  unsubscribeMock: vi.fn(),
}));

vi.mock("@/lib/api/usage-events", () => ({
  subscribeUsageLogRecorded: subscribeMock,
}));

import {
  USAGE_REFRESH_THROTTLE_MS,
  getUsageRefreshToken,
  notifyUsageRefresh,
  resetUsageRefreshTokenForTests,
  retainUsageLogTransport,
  subscribeUsageRefreshToken,
} from "../usage-refresh-token";
import { useUsageLogRecorded } from "../useUsageRealtime";

let transportHandler: (() => void) | null = null;

beforeEach(() => {
  transportHandler = null;
  subscribeMock.mockReset();
  subscribeMock.mockImplementation((handler: () => void) => {
    transportHandler = handler;
    return unsubscribeMock;
  });
  unsubscribeMock.mockReset();
  resetUsageRefreshTokenForTests();
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

function Harness({
  tag,
  calls,
  enabled = true,
  paused = false,
}: {
  tag: string;
  calls: string[];
  enabled?: boolean;
  paused?: boolean;
}) {
  useUsageLogRecorded(() => calls.push(tag), enabled, paused);
  return null;
}

describe("统一刷新令牌 · 传输通道", () => {
  it("多个订阅方只开一条 usage-log-recorded 通道；全部卸载后才释放", () => {
    const calls: string[] = [];
    const a = render(<Harness tag="a" calls={calls} />);
    const b = render(<Harness tag="b" calls={calls} />);
    expect(subscribeMock).toHaveBeenCalledTimes(1);

    transportHandler?.();
    expect(calls).toEqual(["a", "b"]);

    a.unmount();
    expect(unsubscribeMock).not.toHaveBeenCalled();
    b.unmount();
    expect(unsubscribeMock).toHaveBeenCalledTimes(1);
  });

  it("paused 的订阅方不占通道；首个恢复后重新建立", () => {
    const calls: string[] = [];
    const paused = render(<Harness tag="p" calls={calls} paused />);
    expect(subscribeMock).not.toHaveBeenCalled();
    paused.unmount();

    render(<Harness tag="run" calls={calls} />);
    expect(subscribeMock).toHaveBeenCalledTimes(1);
  });

  it("一次事件 → 每个订阅方各重取一次（共享同一令牌）", () => {
    const calls: string[] = [];
    render(<Harness tag="a" calls={calls} />);
    render(<Harness tag="b" calls={calls} />);

    transportHandler?.();
    expect(calls).toEqual(["a", "b"]);
    expect(getUsageRefreshToken()).toBe(1);
  });
});

describe("统一刷新令牌 · 节流合并", () => {
  it("窗口内连续多条事件合并成一次尾沿增长（不丢最后一条）", () => {
    vi.useFakeTimers();
    vi.setSystemTime(1_000_000);
    const listener = vi.fn();
    subscribeUsageRefreshToken(listener);
    const release = retainUsageLogTransport();

    // 首条：立即生效
    transportHandler?.();
    expect(getUsageRefreshToken()).toBe(1);
    expect(listener).toHaveBeenCalledTimes(1);

    // 窗口内再来 4 条：只排一次尾沿
    for (let i = 0; i < 4; i++) transportHandler?.();
    expect(getUsageRefreshToken()).toBe(1);

    vi.advanceTimersByTime(USAGE_REFRESH_THROTTLE_MS - 1);
    expect(getUsageRefreshToken()).toBe(1);
    vi.advanceTimersByTime(1);
    expect(getUsageRefreshToken()).toBe(2);
    expect(listener).toHaveBeenCalledTimes(2);

    // 窗口结束后再来事件：回到首沿立即生效
    vi.advanceTimersByTime(USAGE_REFRESH_THROTTLE_MS);
    transportHandler?.();
    expect(getUsageRefreshToken()).toBe(3);
    release();
  });

  it("一次事件风暴（窗口内 20 条）最多触发 2 次令牌增长", () => {
    vi.useFakeTimers();
    vi.setSystemTime(2_000_000);
    const listener = vi.fn();
    subscribeUsageRefreshToken(listener);
    const release = retainUsageLogTransport();

    for (let i = 0; i < 20; i++) transportHandler?.();
    vi.advanceTimersByTime(USAGE_REFRESH_THROTTLE_MS);
    expect(listener.mock.calls.length).toBeLessThanOrEqual(2);
    expect(getUsageRefreshToken()).toBe(2);
    release();
  });

  it("没有订阅方时 notifyUsageRefresh 也能推进（无监听不报错）", () => {
    expect(() => notifyUsageRefresh(5_000)).not.toThrow();
    expect(getUsageRefreshToken()).toBe(1);
  });
});