// @vitest-environment jsdom
/**
 * `useAccounts` 统一取数 hook 单测（WS-25）。
 *
 * 覆盖：
 * 1. 挂载即加载成功（data / loading / error / 调用次数）；
 * 2. 首屏加载失败（error 归一、data 为 null、loading 归位）；
 * 3. 重载成功（reload 后替换 data、清错）；
 * 4. 重载失败但保留上一份数据（不清空列表）；
 * 5. 竞态：旧请求晚于新请求返回时不覆盖新数据；
 * 6. 卸载后晚到的响应不触发 setState / 不抛错；
 * 7. `deps` 变化（作用域/变体切换）重新加载；
 * 8. 首屏失败时 `fallbackData` 把 null 落成兜底（对齐 Qoder `prev ?? []`）。
 *
 * 不依赖真实网络 / Tauri：`@/lib/api` 只保留 `asError` 纯函数桩。
 */
import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, renderHook, waitFor } from "@testing-library/react";

import { useAccounts } from "@/lib/use-accounts";

vi.mock("@/lib/api", () => ({
  asError: (e: unknown) => (e instanceof Error ? e.message : String(e)),
}));

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("useAccounts 首屏加载", () => {
  it("挂载即加载成功：返回 data，loading 归位，error 为 null，只发一次", async () => {
    const loader = vi.fn(async () => "ok");
    const { result } = renderHook(() => useAccounts(loader));

    await waitFor(() => expect(result.current.data).toBe("ok"));
    expect(result.current.loading).toBe(false);
    expect(result.current.error).toBeNull();
    expect(loader).toHaveBeenCalledTimes(1);
  });

  it("首屏加载失败：error 归一为文案，data 保持 null，loading 归位", async () => {
    const loader = vi.fn(async () => {
      throw new Error("boom");
    });
    const { result } = renderHook(() => useAccounts(loader));

    await waitFor(() => expect(result.current.error).toBe("boom"));
    expect(result.current.data).toBeNull();
    expect(result.current.loading).toBe(false);
  });
});

describe("useAccounts reload", () => {
  it("重载成功：reload 后替换 data 并清空 error", async () => {
    const loader = vi.fn().mockResolvedValueOnce("first").mockResolvedValue("second");
    const { result } = renderHook(() => useAccounts(loader));

    await waitFor(() => expect(result.current.data).toBe("first"));

    await act(async () => {
      await result.current.reload();
    });

    expect(result.current.data).toBe("second");
    expect(result.current.error).toBeNull();
    expect(loader).toHaveBeenCalledTimes(2);
  });

  it("重载失败：保留上一份 data，写入 error", async () => {
    const loader = vi
      .fn()
      .mockResolvedValueOnce("first")
      .mockRejectedValueOnce(new Error("reload fail"));
    const { result } = renderHook(() => useAccounts(loader));

    await waitFor(() => expect(result.current.data).toBe("first"));

    await act(async () => {
      await result.current.reload();
    });

    expect(result.current.error).toBe("reload fail");
    // 后台刷新失败不清空列表（Qoder 旧 catch 只 setError + 保留 accounts）。
    expect(result.current.data).toBe("first");
  });
});

describe("useAccounts 竞态与卸载保护", () => {
  it("旧请求晚于新请求返回时不覆盖新数据", async () => {
    const first = deferred<string>();
    const second = deferred<string>();
    const loader = vi
      .fn()
      .mockReturnValueOnce(first.promise) // 挂载首屏（seq=1）
      .mockReturnValueOnce(second.promise); // 手动 reload（seq=2）

    const { result } = renderHook(() => useAccounts(loader));
    expect(result.current.loading).toBe(true);

    // 第二次请求先发起、先返回。
    act(() => {
      void result.current.reload();
    });
    await act(async () => {
      second.resolve("newer");
    });
    await waitFor(() => expect(result.current.data).toBe("newer"));

    // 第一次（旧）请求晚返回：序号已过期，必须被丢弃。
    await act(async () => {
      first.resolve("older");
    });
    await Promise.resolve();

    expect(result.current.data).toBe("newer");
    expect(result.current.error).toBeNull();
  });

  it("卸载后晚到的响应不触发 setState、不抛错", async () => {
    const pending = deferred<string>();
    const loader = vi.fn(() => pending.promise);
    const { result, unmount } = renderHook(() => useAccounts(loader));

    expect(result.current.loading).toBe(true);
    unmount();

    // 卸载后请求才 resolve：aliveRef 挡住后续 setState。
    await act(async () => {
      pending.resolve("late");
    });
    await Promise.resolve();

    // 最后一次渲染快照仍停在卸载前的 null（没有新数据被写入）。
    expect(result.current.data).toBeNull();
  });
});

describe("useAccounts deps 与 fallbackData", () => {
  it("deps 变化（作用域/变体切换）时重新加载", async () => {
    const loader = vi.fn(async () => "a");
    const { result, rerender } = renderHook(
      ({ dep }) => useAccounts(loader, { deps: [dep] }),
      { initialProps: { dep: "a" } },
    );

    await waitFor(() => expect(result.current.data).toBe("a"));
    expect(loader).toHaveBeenCalledTimes(1);

    loader.mockResolvedValue("b");
    rerender({ dep: "b" });

    await waitFor(() => expect(result.current.data).toBe("b"));
    expect(loader).toHaveBeenCalledTimes(2);
  });

  it("首屏失败且提供 fallbackData 时落入兜底值（对齐 Qoder prev ?? []）", async () => {
    type Snapshot = { accounts: string[]; sources: null };
    const loader = vi.fn(async (): Promise<Snapshot> => {
      throw new Error("first fail");
    });
    const fallback: Snapshot = { accounts: [], sources: null };

    const { result } = renderHook(() => useAccounts<Snapshot>(loader, { fallbackData: fallback }));

    await waitFor(() => expect(result.current.error).toBe("first fail"));
    expect(result.current.data).toEqual(fallback);
  });
});
