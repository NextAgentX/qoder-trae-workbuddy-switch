// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { render } from "@testing-library/react";

import { BrandMark } from "../BrandMark";

describe("BrandMark 变色龙品牌标", () => {
  it("渲染两段 SVG 路径（主体轮廓 + 瞳孔圆点）", () => {
    const { container } = render(<BrandMark size={26} />);
    const svg = container.querySelector("svg");
    expect(svg).toBeTruthy();
    expect(svg?.querySelectorAll("path")).toHaveLength(2);
  });

  it("无 title 时标记为装饰性（aria-hidden）", () => {
    const { container } = render(<BrandMark />);
    expect(container.querySelector("svg")?.getAttribute("aria-hidden")).toBe("true");
  });

  it("提供 title 时设置可访问名称，且不标 aria-hidden", () => {
    const { container } = render(<BrandMark title="Buddy Switch" />);
    const svg = container.querySelector("svg");
    expect(svg?.getAttribute("aria-label")).toBe("Buddy Switch");
    expect(svg?.getAttribute("aria-hidden")).toBeNull();
  });
});
