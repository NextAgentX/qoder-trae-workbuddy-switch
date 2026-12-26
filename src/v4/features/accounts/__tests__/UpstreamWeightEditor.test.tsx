// @vitest-environment jsdom
// 上游账号独立权重编辑器：1–100 保存、留空清除、越界拦截，成功后回调刷新。

import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";

import type { V4Account } from "../../../useAccountsData";
import { UpstreamWeightEditor } from "../UpstreamWeightEditor";

const upstreamMock = vi.hoisted(() => ({
  updateUpstreamAccountWeight: vi.fn(async () => ({ ok: true, id: "acc1", weight: 50 })),
}));

vi.mock("@/lib/api/upstream-accounts", () => upstreamMock);
vi.mock("@/lib/api", () => ({ asError: (e: unknown) => (e instanceof Error ? e.message : String(e)) }));
vi.mock("sonner", () => ({ toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn() }) }));

afterEach(() => { cleanup(); vi.clearAllMocks(); });

function account(over: Partial<V4Account> = {}): V4Account {
  return {
    ref: "upstream:acc1",
    name: "Acc 1",
    upstreamId: "acc1",
    upstreamWeight: 30,
    ...over,
  } as V4Account;
}

describe("UpstreamWeightEditor", () => {
  it("填写 50 保存后调用更新接口并回调刷新", async () => {
    const onSaved = vi.fn();
    render(<UpstreamWeightEditor account={account()} onSaved={onSaved} />);

    const input = document.querySelector('[data-role="upstream-weight-input"]') as HTMLInputElement;
    expect(input.value).toBe("30");
    fireEvent.change(input, { target: { value: "50" } });
    fireEvent.click(document.querySelector('[data-role="upstream-weight-save"]')!);

    await waitFor(() =>
      expect(upstreamMock.updateUpstreamAccountWeight).toHaveBeenCalledWith("acc1", 50),
    );
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
  });

  it("留空保存时传 null（清除权重，恢复默认）", async () => {
    const onSaved = vi.fn();
    render(<UpstreamWeightEditor account={account({ upstreamWeight: null })} onSaved={onSaved} />);

    const input = document.querySelector('[data-role="upstream-weight-input"]') as HTMLInputElement;
    fireEvent.change(input, { target: { value: "" } });
    fireEvent.click(document.querySelector('[data-role="upstream-weight-save"]')!);

    await waitFor(() =>
      expect(upstreamMock.updateUpstreamAccountWeight).toHaveBeenCalledWith("acc1", null),
    );
  });

  it("越界权重（101）拦截并报错，不调用保存接口", () => {
    const onSaved = vi.fn();
    render(<UpstreamWeightEditor account={account()} onSaved={onSaved} />);

    const input = document.querySelector('[data-role="upstream-weight-input"]') as HTMLInputElement;
    fireEvent.change(input, { target: { value: "101" } });
    fireEvent.click(document.querySelector('[data-role="upstream-weight-save"]')!);

    expect(upstreamMock.updateUpstreamAccountWeight).not.toHaveBeenCalled();
    expect(onSaved).not.toHaveBeenCalled();
  });
});
