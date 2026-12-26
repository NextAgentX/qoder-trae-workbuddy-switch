// @vitest-environment jsdom
// 上游权重批量栏：全选/清空/批量设置/批量清除/非法权重拦截；辅助函数解析口径。

import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";

import type { V4Account } from "../../../useAccountsData";
import { UpstreamWeightBatchBar } from "../UpstreamWeightBatchBar";
import { parseBatchWeight } from "../upstream-weight-batch";

vi.mock("sonner", () => ({ toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn() }) }));

afterEach(() => cleanup());

function account(over: Partial<V4Account> = {}): V4Account {
  return {
    ref: "upstream:acc1",
    name: "Acc 1",
    upstreamId: "acc1",
    upstreamWeight: 30,
    ...over,
  } as V4Account;
}

const accounts = [account(), account({ ref: "upstream:acc2", name: "Acc 2", upstreamId: "acc2" })];

describe("parseBatchWeight", () => {
  it("留空清除；1–100 整数放行；越界 / 非整数报错", () => {
    expect(parseBatchWeight("")).toEqual({ weight: null });
    expect(parseBatchWeight("50")).toEqual({ weight: 50 });
    expect(parseBatchWeight("100")).toEqual({ weight: 100 });
    expect(parseBatchWeight("101").error).toBeTruthy();
    expect(parseBatchWeight("0").error).toBeTruthy();
    expect(parseBatchWeight("1.5").error).toBeTruthy();
  });
});

describe("UpstreamWeightBatchBar", () => {
  it("批量设置：输入 50 调用 onApply(50)；全选 / 清空选择回调触发", async () => {
    const onApply = vi.fn(async () => undefined);
    const onSelectAll = vi.fn();
    const onClear = vi.fn();
    const selected = new Set(["acc1"]);

    render(
      <UpstreamWeightBatchBar
        visibleUpstream={accounts}
        selectedIds={selected}
        readonly={false}
        onSelectAllVisible={onSelectAll}
        onClearSelection={onClear}
        onApply={onApply}
      />,
    );

    fireEvent.click(document.querySelector('[data-act="batch-weight-select-all"]')!);
    expect(onSelectAll).toHaveBeenCalledTimes(1);

    fireEvent.change(document.querySelector('[data-role="batch-weight-input"]')!, {
      target: { value: "50" },
    });
    fireEvent.click(document.querySelector('[data-role="batch-weight-apply"]')!);
    await waitFor(() => expect(onApply).toHaveBeenCalledWith(50));

    fireEvent.click(document.querySelector('[data-act="batch-weight-clear-selection"]')!);
    expect(onClear).toHaveBeenCalledTimes(1);
  });

  it("批量清除：调用 onApply(null)", async () => {
    const onApply = vi.fn(async () => undefined);
    render(
      <UpstreamWeightBatchBar
        visibleUpstream={accounts}
        selectedIds={new Set(["acc1"])}
        readonly={false}
        onSelectAllVisible={vi.fn()}
        onClearSelection={vi.fn()}
        onApply={onApply}
      />,
    );
    fireEvent.click(document.querySelector('[data-role="batch-weight-clear"]')!);
    await waitFor(() => expect(onApply).toHaveBeenCalledWith(null));
  });

  it("非法权重（101）不触发 onApply", () => {
    const onApply = vi.fn(async () => undefined);
    render(
      <UpstreamWeightBatchBar
        visibleUpstream={accounts}
        selectedIds={new Set(["acc1"])}
        readonly={false}
        onSelectAllVisible={vi.fn()}
        onClearSelection={vi.fn()}
        onApply={onApply}
      />,
    );
    fireEvent.change(document.querySelector('[data-role="batch-weight-input"]')!, {
      target: { value: "101" },
    });
    fireEvent.click(document.querySelector('[data-role="batch-weight-apply"]')!);
    expect(onApply).not.toHaveBeenCalled();
  });

  it("readonly 模式下批量操作禁用", () => {
    render(
      <UpstreamWeightBatchBar
        visibleUpstream={accounts}
        selectedIds={new Set(["acc1"])}
        readonly
        onSelectAllVisible={vi.fn()}
        onClearSelection={vi.fn()}
        onApply={vi.fn()}
      />,
    );
    expect((document.querySelector('[data-role="batch-weight-input"]') as HTMLInputElement).disabled).toBe(true);
    expect((document.querySelector('[data-role="batch-weight-apply"]') as HTMLButtonElement).disabled).toBe(true);
    expect((document.querySelector('[data-role="batch-weight-clear"]') as HTMLButtonElement).disabled).toBe(true);
  });
});
