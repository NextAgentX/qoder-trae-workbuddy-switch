// @vitest-environment jsdom
/**
 * PriceTableDialog 组件级测试：价格表对话框可挂载、加载后按 builtin / user 分组渲染，
 * 可添加一行用户模型。命令面真实读写由 server / tauri 与纯函数单测覆盖；
 * 本文件只验证组件可交互渲染与分组视图接线。
 */
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";

import { PriceTableDialog } from "@/components/gateway/unified-gateway-view";

const entries = [
  {
    model: "builtin-model",
    inputPerMtok: 1,
    outputPerMtok: 4,
    cachedPerMtok: 1,
    free: false,
    contextWindow: 128000,
    source: "builtin",
  },
  {
    model: "user-model",
    inputPerMtok: 2,
    outputPerMtok: 8,
    cachedPerMtok: 2,
    free: false,
    contextWindow: null,
    source: "user",
  },
];

vi.mock("@/lib/api", async () => {
  const actual = await vi.importActual<typeof import("@/lib/api")>("@/lib/api");
  return {
    ...actual,
    getPriceTable: vi.fn(async () => ({ entries })),
    savePriceTable: vi.fn(async () => ({ ok: true, entries })),
  };
});

afterEach(() => cleanup());

describe("PriceTableDialog 组件级", () => {
  it("加载后按内置默认 / 用户覆写两组渲染，条目模型可见", async () => {
    render(<PriceTableDialog open onOpenChange={() => {}} />);

    await waitFor(() => {
      expect(screen.getByText("内置默认")).toBeTruthy();
      expect(screen.getByText("用户覆写")).toBeTruthy();
    });

    expect(screen.getByDisplayValue("builtin-model")).toBeTruthy();
    expect(screen.getByDisplayValue("user-model")).toBeTruthy();
  });

  it("点击添加模型后，用户组新增一行空草稿", async () => {
    render(<PriceTableDialog open onOpenChange={() => {}} />);

    await waitFor(() => {
      expect(screen.getByText("用户覆写")).toBeTruthy();
    });

    const modelInputs = () =>
      Array.from(document.querySelectorAll<HTMLInputElement>('input[placeholder="模型名"]'));
    expect(modelInputs()).toHaveLength(2);

    await screen.getByRole("button", { name: /添加模型|Add model/ }).click();

    expect(modelInputs()).toHaveLength(3);
  });
});
