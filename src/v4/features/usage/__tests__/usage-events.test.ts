// @vitest-environment jsdom
// 回归：usage-log-recorded 订阅在桌面走 Tauri listen、webui 走 SSE、demo 静默 no-op。
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { listenMock, unlistenMock } = vi.hoisted(() => ({
  listenMock: vi.fn(),
  unlistenMock: vi.fn(),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: listenMock,
}));

const envMocks = vi.hoisted(() => ({
  isDemoMode: vi.fn(() => false),
  isWebui: vi.fn(() => false),
}));

vi.mock("@/lib/api/client/env", () => ({
  isDemoMode: envMocks.isDemoMode,
  isWebui: envMocks.isWebui,
}));

import {
  subscribeUsageLogRecorded,
  USAGE_LOG_RECORDED_EVENT,
  usageEventsEndpoint,
} from "@/lib/api/usage-events";

class MockEventSource {
  static instances: MockEventSource[] = [];
  url: string;
  close = vi.fn();
  private listeners: Record<string, Array<(ev: unknown) => void>> = {};

  constructor(url: string) {
    this.url = url;
    MockEventSource.instances.push(this);
  }

  addEventListener(type: string, cb: (ev: unknown) => void) {
    (this.listeners[type] ??= []).push(cb);
  }

  emit(type: string) {
    this.listeners[type]?.forEach((cb) => cb({}));
  }
}

beforeEach(() => {
  vi.clearAllMocks();
  MockEventSource.instances = [];
  (globalThis as unknown as { EventSource: unknown }).EventSource = MockEventSource;
  envMocks.isDemoMode.mockReturnValue(false);
  envMocks.isWebui.mockReturnValue(false);
});

afterEach(() => {
  delete (globalThis as unknown as { EventSource?: unknown }).EventSource;
});

describe("subscribeUsageLogRecorded · 双通道", () => {
  it("桌面端：监听 Tauri usage-log-recorded，取消时 unlisten", async () => {
    listenMock.mockResolvedValue(unlistenMock);
    const handler = vi.fn();
    const unsubscribe = subscribeUsageLogRecorded(handler);

    expect(listenMock).toHaveBeenCalledWith(USAGE_LOG_RECORDED_EVENT, expect.any(Function));
    const tauriCallback = listenMock.mock.calls[0][1] as () => void;
    tauriCallback();
    expect(handler).toHaveBeenCalledTimes(1);

    unsubscribe();
    await vi.waitFor(() => expect(unlistenMock).toHaveBeenCalledTimes(1));
  });

  it("webui：打开 SSE 并分发事件，取消时 close", () => {
    envMocks.isWebui.mockReturnValue(true);
    const handler = vi.fn();
    const unsubscribe = subscribeUsageLogRecorded(handler);

    expect(MockEventSource.instances).toHaveLength(1);
    const eventSource = MockEventSource.instances[0];
    expect(eventSource.url).toContain("/api/usage-stats/events");

    eventSource.emit(USAGE_LOG_RECORDED_EVENT);
    expect(handler).toHaveBeenCalledTimes(1);

    unsubscribe();
    expect(eventSource.close).toHaveBeenCalledTimes(1);
  });

  it("demo 模式：不建立任何传输，返回 no-op", () => {
    envMocks.isDemoMode.mockReturnValue(true);
    const unsubscribe = subscribeUsageLogRecorded(vi.fn());
    expect(listenMock).not.toHaveBeenCalled();
    expect(MockEventSource.instances).toHaveLength(0);
    expect(typeof unsubscribe).toBe("function");
  });

  it("SSE 端点始终指向 usage-stats/events", () => {
    expect(usageEventsEndpoint()).toContain("/api/usage-stats/events");
  });
});
