// @vitest-environment jsdom
// B5 补测 A2-16：IntegrationGuideCard 无候选模型时，snippet 用 your-model 占位
// （不把「先启用一个模型」提示语写进可复制配置），且复制按钮禁用；输入模型后恢复可用。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";

import { IntegrationGuideCard } from "../IntegrationGuideCard";

vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

beforeEach(() => vi.clearAllMocks());
afterEach(() => cleanup());

describe("IntegrationGuideCard · A2-16 无模型占位与复制禁用", () => {
  it("无模型时 snippet 用 your-model，复制按钮禁用，不嵌入中文占位提示", () => {
    render(<IntegrationGuideCard baseUrl="http://127.0.0.1:57892" modelOptions={[]} keyHint="sk-test" />);

    const snippet = document.querySelector('[data-role="guide-snippet"]') as HTMLElement;
    expect(snippet.textContent).toContain("your-model");
    expect(snippet.textContent).not.toContain("先启用一个模型");
    expect(document.querySelector('[data-role="guide-model"]')?.textContent).toBe("your-model");

    const copyBtn = document.querySelector('[data-act="guide-copy"]') as HTMLButtonElement;
    const copyCurlBtn = document.querySelector('[data-act="guide-copy-curl"]') as HTMLButtonElement;
    expect(copyBtn.disabled).toBe(true);
    expect(copyCurlBtn.disabled).toBe(true);
  });

  it("手动输入模型后复制按钮启用，snippet 使用输入的模型名", async () => {
    render(<IntegrationGuideCard baseUrl="http://127.0.0.1:57892" modelOptions={[]} keyHint="sk-test" />);

    const modelInput = document.getElementById("guide-model") as HTMLInputElement;
    expect(modelInput).toBeTruthy();
    fireEvent.change(modelInput, { target: { value: "my-custom-model" } });

    const copyBtn = document.querySelector('[data-act="guide-copy"]') as HTMLButtonElement;
    await waitFor(() => expect(copyBtn.disabled).toBe(false));

    const snippet = document.querySelector('[data-role="guide-snippet"]') as HTMLElement;
    expect(snippet.textContent).toContain("my-custom-model");
    expect(snippet.textContent).not.toContain("your-model");
  });
});
