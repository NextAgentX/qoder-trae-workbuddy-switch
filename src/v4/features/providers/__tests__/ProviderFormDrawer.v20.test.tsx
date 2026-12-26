// @vitest-environment jsdom
// v20 W1②：ProviderFormDrawer 的 dirty 传递、错误摘要 / aria / 焦点、提交按钮禁用口径，
// 以及供应商删除确认按钮的 .btn.danger 语义。
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, within } from "@testing-library/react";
import { useState } from "react";

import type { GatewayProvider } from "@/lib/api/providers";
import { ProviderFormDrawer } from "../ProviderFormDrawer";
import { ProviderDeleteDrawer } from "../ProviderDeleteDrawer";
import { emptyForm, formFromProvider, type ProviderFormValues } from "../providers-logic";

vi.mock("@/lib/api/providers", () => ({
  listCustomIcons: vi.fn().mockResolvedValue([]),
  upsertCustomIcon: vi.fn(),
  deleteCustomIcon: vi.fn(),
}));

const providerFixture = {
  id: "p_test",
  name: "测试供应商",
  baseUrl: "https://api.example.com/v1",
  apiKey: "sk-test",
  apiFormat: "openai-chat",
  models: ["m1"],
  enabled: true,
} as unknown as GatewayProvider;

interface RenderOptions {
  initialForm?: ProviderFormValues;
  saving?: boolean;
  formFetching?: boolean;
  editingId?: string | null;
  formError?: string | null;
}

function renderDrawer(options: RenderOptions = {}) {
  const onClose = vi.fn();
  const onSubmit = vi.fn();
  const onPresetChange = vi.fn();
  const onFetchModels = vi.fn();
  const initial = options.initialForm ?? emptyForm();

  function Wrapper() {
    const [form, setForm] = useState<ProviderFormValues>(initial);
    return (
      <ProviderFormDrawer
        editingId={options.editingId ?? null}
        form={form}
        formError={options.formError ?? null}
        saving={options.saving ?? false}
        formFetching={options.formFetching ?? false}
        presetGroups={[]}
        onClose={onClose}
        onUpdate={(key, value) => setForm((prev) => ({ ...prev, [key]: value }))}
        onPresetChange={onPresetChange}
        onSubmit={onSubmit}
        onFetchModels={onFetchModels}
      />
    );
  }

  const utils = render(<Wrapper />);
  const dialog = document.querySelector('[data-role="providers-form-drawer-dialog"]') as HTMLElement;
  return { ...utils, dialog, onClose, onSubmit, onPresetChange, onFetchModels };
}

beforeEach(() => {
  vi.clearAllMocks();
});

afterEach(() => cleanup());

describe("ProviderFormDrawer · v20 dirty 传递", () => {
  it("新建空表单不脏；字段改动后变脏；编辑回填初始不脏、改动后变脏", () => {
    const add = renderDrawer();
    const overlay = document.querySelector('[data-role="providers-form-drawer"]') as HTMLElement;
    // V4Drawer 仅在 dirty=true 时输出 data-dirty="true"；false 时属性省略。
    expect(overlay.getAttribute("data-dirty")).toBeNull();

    const nameInput = within(add.dialog).getByLabelText("供应商名称") as HTMLInputElement;
    fireEvent.change(nameInput, { target: { value: "新供应商" } });
    expect(overlay.getAttribute("data-dirty")).toBe("true");
    add.unmount();

    const edit = renderDrawer({ initialForm: formFromProvider(providerFixture), editingId: "p_test" });
    const editOverlay = document.querySelector('[data-role="providers-form-drawer"]') as HTMLElement;
    expect(editOverlay.getAttribute("data-dirty")).toBeNull();
    const editName = within(edit.dialog).getByLabelText("供应商名称") as HTMLInputElement;
    expect(editName.value).toBe("测试供应商");
    fireEvent.change(editName, { target: { value: "改名" } });
    expect(editOverlay.getAttribute("data-dirty")).toBe("true");
  });

  it("dirty 时点 X / 页脚取消弹出未保存确认；继续编辑保留抽屉，放弃修改才关闭", () => {
    const { dialog, onClose } = renderDrawer();
    const nameInput = within(dialog).getByLabelText("供应商名称") as HTMLInputElement;
    fireEvent.change(nameInput, { target: { value: "改动" } });

    // X 关闭按钮 → 确认层。
    fireEvent.click(within(dialog).getByRole("button", { name: "关闭抽屉" }));
    const layer = document.querySelector('[data-role="discard-confirm-layer"]') as HTMLElement;
    expect(layer).toBeTruthy();
    fireEvent.click(document.querySelector('[data-role="discard-stay"]') as HTMLButtonElement);
    expect(document.querySelector('[data-role="discard-confirm-layer"]')).toBeNull();
    expect(onClose).not.toHaveBeenCalled();

    // 再次 X → 放弃修改 → onClose。
    fireEvent.click(within(dialog).getByRole("button", { name: "关闭抽屉" }));
    fireEvent.click(document.querySelector('[data-role="discard-confirm-btn"]') as HTMLButtonElement);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("dirty 时点页脚「取消」同样走未保存确认", () => {
    const { dialog, onClose } = renderDrawer();
    fireEvent.change(within(dialog).getByLabelText("供应商名称"), { target: { value: "改动" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));
    expect(document.querySelector('[data-role="discard-confirm-layer"]')).toBeTruthy();
    fireEvent.click(document.querySelector('[data-role="discard-confirm-btn"]') as HTMLButtonElement);
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});

describe("ProviderFormDrawer · v20 错误摘要 / aria / 焦点", () => {
  it("空表单提交失败：可聚焦摘要 role=alert，字段 aria-invalid/describedby，摘要项点击跳字段", async () => {
    const { dialog } = renderDrawer();
    const submit = within(dialog).getByRole("button", { name: /保存供应商/ }) as HTMLButtonElement;
    fireEvent.click(submit);

    const summary = await within(dialog).findByRole("alert", { name: /保存失败/ });
    expect(summary.getAttribute("data-role")).toBe("pv-error-summary");
    expect(summary.getAttribute("tabindex")).toBe("-1");
    expect(document.activeElement).toBe(summary);

    const nameInput = within(dialog).getByLabelText("供应商名称") as HTMLInputElement;
    expect(nameInput.getAttribute("aria-invalid")).toBe("true");
    expect(nameInput.getAttribute("aria-describedby")).toBe("pv-field-error-name");
    const nameError = dialog.querySelector("#pv-field-error-name");
    expect(nameError).toBeTruthy();

    // 摘要「名称」条目点击 → 聚焦名称字段。
    const nameLink = within(summary).getByRole("button", { name: /名称/ });
    fireEvent.click(nameLink);
    expect(document.activeElement).toBe(nameInput);
  });

  it("formError 与字段错误同文案时摘要去重（相同消息仅一条、条目 key 唯一）；不同文案的服务端错误仍保留", async () => {
    // 空表单下 name 字段错误即「请填写供应商名称」；formError 故意给相同文案（浏览器实测重复场景）。
    const duplicate = renderDrawer({ formError: "请填写供应商名称" });
    fireEvent.click(within(duplicate.dialog).getByRole("button", { name: /保存供应商/ }));
    const summary = await within(duplicate.dialog).findByRole("alert", { name: /保存失败/ });

    const nameMessageCount = (summary.textContent?.match(/请填写供应商名称/g) ?? []).length;
    expect(nameMessageCount).toBe(1);
    // 字段错误为 name + baseUrl 两条；重复的 formError 不再追加 __server__ 条目。
    expect(within(summary).getAllByRole("button")).toHaveLength(2);
    duplicate.unmount();

    // 不同文案的 formError 仍作为摘要末项保留，避免过度去重。
    const distinct = renderDrawer({ formError: "端口 1024 已被占用" });
    fireEvent.click(within(distinct.dialog).getByRole("button", { name: /保存供应商/ }));
    const summary2 = await within(distinct.dialog).findByRole("alert", { name: /保存失败/ });
    expect(within(summary2).getAllByRole("button")).toHaveLength(3);
    expect(within(summary2).getByRole("button", { name: /端口 1024 已被占用/ })).toBeTruthy();
    distinct.unmount();
  });

  it("字段改对后错误与摘要条目持久清除；未改对的字段错误保留", async () => {
    const { dialog } = renderDrawer();
    fireEvent.click(within(dialog).getByRole("button", { name: /保存供应商/ }));
    await within(dialog).findByRole("alert", { name: /保存失败/ });

    const nameInput = within(dialog).getByLabelText("供应商名称") as HTMLInputElement;
    const baseUrlInput = within(dialog).getByLabelText("Base URL") as HTMLInputElement;

    // 只修正名称：名称错误消失，Base URL 错误仍在。
    fireEvent.change(nameInput, { target: { value: "合法名称" } });
    expect(nameInput.getAttribute("aria-invalid")).toBe("false");
    expect(nameInput.getAttribute("aria-describedby")).toBeNull();
    expect(dialog.querySelector("#pv-field-error-name")).toBeNull();
    expect(baseUrlInput.getAttribute("aria-invalid")).toBe("true");
    expect(dialog.querySelector("#pv-field-error-base-url")).toBeTruthy();

    // 修正 Base URL 后其错误也消失。
    fireEvent.change(baseUrlInput, { target: { value: "https://api.example.com/v1" } });
    expect(baseUrlInput.getAttribute("aria-invalid")).toBe("false");
    expect(dialog.querySelector("#pv-field-error-base-url")).toBeNull();
  });

  it("提交按钮仅 saving 时禁用；formFetching 不禁用提交", () => {
    const idle = renderDrawer();
    const idleSubmit = within(idle.dialog).getByRole("button", { name: /保存供应商/ }) as HTMLButtonElement;
    expect(idleSubmit.disabled).toBe(false);
    expect(idleSubmit.getAttribute("aria-disabled")).toBe("false");
    idle.unmount();

    const saving = renderDrawer({ saving: true });
    const savingSubmit = within(saving.dialog).getByRole("button", { name: /保存中/ }) as HTMLButtonElement;
    expect(savingSubmit.disabled).toBe(true);
    expect(savingSubmit.getAttribute("aria-disabled")).toBe("true");
    saving.unmount();

    const fetching = renderDrawer({ formFetching: true });
    const fetchingSubmit = within(fetching.dialog).getByRole("button", { name: /保存供应商/ }) as HTMLButtonElement;
    expect(fetchingSubmit.disabled).toBe(false);
  });
});

describe("ProviderDeleteDrawer · v20 删除确认危险按钮", () => {
  it("确认按钮使用 .btn.danger 并触发 onConfirm", () => {
    const onClose = vi.fn();
    const onConfirm = vi.fn();
    render(
      <ProviderDeleteDrawer
        target={providerFixture}
        impact={null}
        deleting={false}
        agentTargetLabel={() => "Claude Code"}
        onClose={onClose}
        onConfirm={onConfirm}
      />,
    );
    const dialog = document.querySelector('[data-role="providers-delete-drawer-dialog"]') as HTMLElement;
    const confirm = within(dialog).getByRole("button", { name: /确认删除/ }) as HTMLButtonElement;
    expect(confirm.className).toContain("btn");
    expect(confirm.className).toContain("danger");
    fireEvent.click(confirm);
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });
});
