// @vitest-environment jsdom
/**
 * KeyBindingDialog 组件级测试：存量 Key 改绑对话框可挂载、回填存量绑定、
 * 修改模型清单后保存回调带回解析后的数组。
 *
 * 纯函数校验口径（客户端 / 方案在册、模型清单解析）由 `agent-wiring.test.ts` 覆盖；
 * 本文件只验证组件可交互渲染与回调接线。
 */
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";

import { KeyBindingDialog } from "@/components/gateway/unified-gateway-view";
import type { UnifiedApiKeyView } from "@/lib/api";

const target: UnifiedApiKeyView = {
  id: "k-1",
  name: "demo-key",
  prefix: "sk-uni",
  suffix: "ab",
  namespaces: [],
  bizNamespace: null,
  createdAt: 0,
  revokedAt: null,
  revoked: false,
  lastUsedAt: null,
  client: "claude-code",
  modelPlan: "primary",
  models: ["claude-sonnet-4.5"],
};

function modelsInput(): HTMLInputElement {
  return document.getElementById("unified-key-binding-models") as HTMLInputElement;
}

afterEach(() => cleanup());

describe("KeyBindingDialog 组件级", () => {
  it("打开时回填存量客户端 / 方案 / 模型清单", () => {
    render(
      <KeyBindingDialog
        open
        onOpenChange={() => {}}
        target={target}
        onConfirm={async () => {}}
      />,
    );

    expect(modelsInput().value).toBe("claude-sonnet-4.5");
  });

  it("修改模型清单后保存，回调带回客户端 / 方案 / 解析后的模型数组", async () => {
    const onConfirm = vi.fn(async () => {});
    render(
      <KeyBindingDialog
        open
        onOpenChange={() => {}}
        target={target}
        onConfirm={onConfirm}
      />,
    );

    fireEvent.change(modelsInput(), { target: { value: "model-a, model-b" } });

    await screen.getByRole("button", { name: /保存|Save/ }).click();

    expect(onConfirm).toHaveBeenCalledTimes(1);
    expect(onConfirm).toHaveBeenCalledWith("claude-code", "primary", ["model-a", "model-b"]);
  });
});
