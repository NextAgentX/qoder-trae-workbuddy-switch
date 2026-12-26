// 工作流 B2 · 超长块分页状态机单测（block-content-pagination.ts）。
import { describe, expect, it } from "vitest";
import { blockContentReducer, initialBlockContentState } from "./block-content-pagination";

describe("blockContentReducer", () => {
  it("初始为 idle 并保留截断预览", () => {
    const state = initialBlockContentState("预览文本");
    expect(state.status).toBe("idle");
    expect(state.text).toBe("预览文本");
    expect(state.hasMore).toBe(false);
  });

  it("首次 append 用全文替换预览，offset 按返回块长度推进", () => {
    let state = blockContentReducer(initialBlockContentState("预览"), { type: "load-start" });
    expect(state.status).toBe("loading");
    state = blockContentReducer(state, {
      type: "append",
      text: "第一页",
      total: 10,
      offset: 0,
      limit: 4,
      hasMore: true,
      first: true,
    });
    expect(state.status).toBe("ready");
    expect(state.text).toBe("第一页");
    expect(state.offset).toBe(3);
    expect(state.total).toBe(10);
    expect(state.hasMore).toBe(true);
  });

  it("load more 追加而非替换，直到 hasMore=false", () => {
    let state = blockContentReducer(initialBlockContentState(""), {
      type: "append",
      text: "a",
      total: 3,
      offset: 0,
      limit: 1,
      hasMore: true,
      first: true,
    });
    state = blockContentReducer(state, { type: "load-more-start" });
    expect(state.loadingMore).toBe(true);
    state = blockContentReducer(state, {
      type: "append",
      text: "b",
      total: 3,
      offset: 1,
      limit: 1,
      hasMore: false,
      first: false,
    });
    expect(state.text).toBe("ab");
    expect(state.offset).toBe(2);
    expect(state.hasMore).toBe(false);
    expect(state.loadingMore).toBe(false);
  });

  it("首屏失败进入 error 且保留预览；更多失败保留已加载文本", () => {
    let first = blockContentReducer(initialBlockContentState("预览"), { type: "load-start" });
    first = blockContentReducer(first, { type: "error", error: "boom", more: false });
    expect(first.status).toBe("error");
    expect(first.text).toBe("预览");
    expect(first.error).toBe("boom");

    let more = blockContentReducer(initialBlockContentState(""), {
      type: "append",
      text: "a",
      total: 1,
      offset: 0,
      limit: 1,
      hasMore: true,
      first: true,
    });
    more = blockContentReducer(more, { type: "load-more-start" });
    more = blockContentReducer(more, { type: "error", error: "x", more: true });
    expect(more.status).toBe("ready");
    expect(more.text).toBe("a");
    expect(more.loadingMore).toBe(false);
    expect(more.error).toBe("x");
  });

  it("reset 回到新块预览并清空错误", () => {
    const dirty = { ...initialBlockContentState("old"), status: "ready" as const, text: "old", error: "e" };
    const next = blockContentReducer(dirty, { type: "reset", preview: "new" });
    expect(next.text).toBe("new");
    expect(next.status).toBe("idle");
    expect(next.error).toBeNull();
  });
});
