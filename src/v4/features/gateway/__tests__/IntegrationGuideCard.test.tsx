// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";

import { IntegrationGuideCard } from "../IntegrationGuideCard";

vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

afterEach(() => cleanup());

describe("IntegrationGuideCard · 接入向导片段切换", () => {
  it("默认 OpenAI/Codex 片段含 baseUrl 与模型", () => {
    render(<IntegrationGuideCard baseUrl="http://127.0.0.1:57892" modelOptions={["wb-model-a"]} keyHint="sk-test" />);
    const pre = document.querySelector("pre") as HTMLElement;
    expect(pre.textContent).toContain("http://127.0.0.1:57892/v1");
    expect(pre.textContent).toContain("wb-model-a");
    expect(pre.textContent).toContain("BUDDY_SWITCH_API_KEY");
  });

  it("切到 Anthropic 协议后片段走 /anthropic 端点", () => {
    render(<IntegrationGuideCard baseUrl="http://127.0.0.1:57892" modelOptions={["wb-model-a"]} keyHint="sk-test" />);
    fireEvent.click(screen.getByRole("button", { name: /Anthropic/ }));
    const pre = document.querySelector("pre") as HTMLElement;
    expect(pre.textContent).toContain("http://127.0.0.1:57892/anthropic");
    expect(pre.textContent).toContain("ANTHROPIC_BASE_URL");
  });

  it("Anthropic 下选 Claude Code 工具展示 settings.json 片段", () => {
    render(<IntegrationGuideCard baseUrl="http://127.0.0.1:57892" modelOptions={["wb-model-a"]} keyHint="sk-test" />);
    fireEvent.click(screen.getByRole("button", { name: /Anthropic/ }));
    fireEvent.click(screen.getByRole("button", { name: /Claude Code/ }));
    const pre = document.querySelector("pre") as HTMLElement;
    expect(pre.textContent).toContain("ANTHROPIC_AUTH_TOKEN");
    expect(pre.textContent).toContain("wb-model-a");
  });
});
