// @vitest-environment jsdom
// 回归：用量实时刷新除事件通道外还应有 30s 轮询兜底，且卸载后停止。
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  USAGE_REALTIME_POLL_MS,
  useUsageLogRecorded,
} from "../useUsageRealtime";

vi.mock("@/lib/api/usage-events", () => ({
  subscribeUsageLogRecorded: vi.fn(() => () => {}),
}));

function Harness({ onRecorded }: { onRecorded: () => void }) {
  useUsageLogRecorded(onRecorded);
  return null;
}

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("useUsageLogRecorded · 轮询兜底", () => {
  it("每 30s 触发一次刷新，卸载后停止", () => {
    vi.useFakeTimers();
    const onRecorded = vi.fn();
    const { unmount } = render(<Harness onRecorded={onRecorded} />);

    act(() => {
      vi.advanceTimersByTime(USAGE_REALTIME_POLL_MS);
    });
    expect(onRecorded).toHaveBeenCalledTimes(1);

    act(() => {
      vi.advanceTimersByTime(USAGE_REALTIME_POLL_MS);
    });
    expect(onRecorded).toHaveBeenCalledTimes(2);

    unmount();
    act(() => {
      vi.advanceTimersByTime(USAGE_REALTIME_POLL_MS * 3);
    });
    expect(onRecorded).toHaveBeenCalledTimes(2);
  });
});