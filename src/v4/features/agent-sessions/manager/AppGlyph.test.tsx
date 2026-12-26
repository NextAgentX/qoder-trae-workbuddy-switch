// @vitest-environment jsdom
// 工作流 B2 · AppGlyph 品牌图标组件单测。
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { AGENT_LOGOS } from "../../plugins/agent-logos";
import { AppGlyph, APP_GLYPH_COLORS } from "./AppGlyph";

afterEach(() => cleanup());

describe("AppGlyph", () => {
  it("有官方 logo 的应用渲染 logo 图片瓦片与 title", () => {
    render(<AppGlyph app="claude" size={20} />);
    const tile = screen.getByTitle("Claude Code");
    expect(tile.getAttribute("data-app")).toBe("claude");
    expect(tile.className).toContain("sm-app-logo");
    expect((tile as HTMLElement).style.width).toBe("20px");
    const img = tile.querySelector("img");
    expect(img).toBeTruthy();
    expect(img?.getAttribute("src")).toBe(AGENT_LOGOS.claude);
    expect(tile.textContent).toBe("");
  });

  it("无官方 logo 的已知应用回退品牌色底 + 首字符", () => {
    render(<AppGlyph app="hermes" size={20} />);
    const glyph = screen.getByTitle("Hermes");
    expect(glyph.className).toContain("sm-app-glyph");
    expect(glyph.textContent).toBe("H");
    // jsdom 会把 hex 规范化为 rgb。
    expect((glyph as HTMLElement).style.background).toMatch(/139,\s*92,\s*246/);
    expect(APP_GLYPH_COLORS.hermes).toBe("#8b5cf6");
    expect((glyph as HTMLElement).style.width).toBe("20px");
  });

  it("未知应用使用中性兜底色且不伪造品牌名", () => {
    render(<AppGlyph app="unknown-cli" />);
    const glyph = screen.getByTitle("unknown-cli");
    expect(glyph.getAttribute("data-app")).toBe("unknown-cli");
    expect(glyph.textContent).toBe("U");
    expect((glyph as HTMLElement).style.background).toMatch(/100,\s*116,\s*139/);
  });

  it("支持自定义 title 与 className", () => {
    render(<AppGlyph app="codex" title="自定义标题" className="extra" />);
    const glyph = screen.getByTitle("自定义标题");
    expect(glyph.className).toContain("extra");
  });
});