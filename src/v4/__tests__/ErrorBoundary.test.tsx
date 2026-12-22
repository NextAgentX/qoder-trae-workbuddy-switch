// @vitest-environment jsdom
// B5 补测 A1-12：v4 ErrorBoundary 渲染期抛错时显示兜底卡片（role=alert / data-role），
// 「重试」清空 error state 让子树重新渲染；「重新加载」走可注入 onReload，不触发真实导航。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { ErrorBoundary } from "../ErrorBoundary";

let shouldThrow = true;

function Thrower() {
  if (shouldThrow) throw new Error("boom-测试错误");
  return <div data-role="child-ok">子组件正常内容</div>;
}

beforeEach(() => {
  shouldThrow = true;
  vi.spyOn(console, "error").mockImplementation(() => undefined);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("ErrorBoundary · A1-12 区块级兜底与重试", () => {
  it("子组件渲染抛错：显示兜底卡、错误信息与重试/重载按钮，并回调 onError", () => {
    const onError = vi.fn();
    render(
      <ErrorBoundary onError={onError}>
        <Thrower />
      </ErrorBoundary>,
    );

    const alert = screen.getByRole("alert");
    expect(alert.getAttribute("data-role")).toBe("error-boundary");
    expect(screen.getByText("此区块渲染出错")).toBeTruthy();
    expect(screen.getByText("boom-测试错误")).toBeTruthy();
    expect(screen.getByRole("button", { name: "重试" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "重新加载" })).toBeTruthy();
    expect(onError).toHaveBeenCalledTimes(1);
    expect(onError.mock.calls[0]?.[0]).toBeInstanceOf(Error);
  });

  it("子组件恢复后点击「重试」：兜底卡消失，子树重新渲染", async () => {
    render(
      <ErrorBoundary>
        <Thrower />
      </ErrorBoundary>,
    );
    expect(screen.getByRole("alert")).toBeTruthy();

    // 模拟错误源已修复（如路由切换 / 数据就绪），再点重试。
    shouldThrow = false;
    fireEvent.click(screen.getByRole("button", { name: "重试" }));

    await waitFor(() => expect(screen.getByText("子组件正常内容")).toBeTruthy());
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("点击「重新加载」调用注入的 onReload，不触发 window.location.reload", () => {
    const onReload = vi.fn();
    render(
      <ErrorBoundary onReload={onReload}>
        <Thrower />
      </ErrorBoundary>,
    );

    fireEvent.click(screen.getByRole("button", { name: "重新加载" }));
    expect(onReload).toHaveBeenCalledTimes(1);
  });
});
