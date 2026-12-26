// @vitest-environment jsdom
// 工作流 B2 · SessionMarkdown 增强渲染单测：GFM 表格 / 删除线 / 任务列表 / 嵌套列表 /
// 代码高亮 / 链接安全 / 图片降级。无 dangerouslySetInnerHTML，全部 React 节点。
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SessionMarkdown } from "./SessionMarkdown";

afterEach(() => cleanup());

describe("SessionMarkdown B3", () => {
  beforeEach(() => {
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText: vi.fn().mockResolvedValue(undefined) },
      configurable: true,
    });
  });

  it("代码块右上角复制按钮：点击写入剪贴板并显示已复制反馈", async () => {
    const { container, getByRole } = render(
      <SessionMarkdown content={"```js\nconst answer = 42;\n```"} />,
    );
    const button = container.querySelector("button.sm-md-code-copy") as HTMLButtonElement;
    expect(button).toBeTruthy();
    expect(button.textContent).toContain("复制");
    fireEvent.click(button);
    await waitFor(() => expect(navigator.clipboard.writeText).toHaveBeenCalledWith("const answer = 42;"));
    await waitFor(() => expect(button.textContent).toContain("已复制"));
    expect(getByRole("button", { name: "复制代码块" })).toBeTruthy();
  });

  it("highlight 属性把命中普通文本包裹为 mark.sm-find-hit", () => {
    const { container } = render(
      <SessionMarkdown content={"hello world，world again"} highlight="world" />,
    );
    const marks = container.querySelectorAll("mark.sm-find-hit");
    expect(marks).toHaveLength(2);
    expect(marks[0].textContent).toBe("world");
  });

  it("highlight 不匹配时不产生 mark", () => {
    const { container } = render(<SessionMarkdown content="普通文本" highlight="不存在" />);
    expect(container.querySelector("mark.sm-find-hit")).toBeNull();
  });
});

describe("SessionMarkdown", () => {
  it("渲染 GFM 表格（表头 + 分隔行 + 数据行 + 对齐）", () => {
    const { container } = render(
      <SessionMarkdown content={"| 名称 | 数量 |\n|:---|---:|\n| a | 1 |\n| b | 2 |"} />,
    );
    const table = container.querySelector("table.sm-md-table");
    expect(table).toBeTruthy();
    expect(container.querySelectorAll("thead th")).toHaveLength(2);
    expect(container.querySelectorAll("tbody tr")).toHaveLength(2);
    expect(container.querySelector("tbody td")?.textContent).toBe("a");
    // 右对齐列
    const secondTh = container.querySelectorAll("thead th")[1] as HTMLElement | undefined;
    expect(secondTh?.style.textAlign).toBe("right");
  });

  it("渲染删除线与加粗", () => {
    const { container } = render(<SessionMarkdown content={"~~删除~~ 与 **加粗**"} />);
    expect(container.querySelector("del.sm-md-del")?.textContent).toBe("删除");
    expect(container.querySelector("strong.sm-md-strong")?.textContent).toBe("加粗");
  });

  it("渲染任务列表勾选态", () => {
    const { container } = render(<SessionMarkdown content={"- [x] 已完成\n- [ ] 未完成"} />);
    const checks = container.querySelectorAll("input.sm-md-task");
    expect(checks).toHaveLength(2);
    expect((checks[0] as HTMLInputElement).checked).toBe(true);
    expect((checks[1] as HTMLInputElement).checked).toBe(false);
  });

  it("渲染嵌套列表", () => {
    const { container } = render(<SessionMarkdown content={"- 父项\n  - 子项\n- 另一项"} />);
    const topUl = container.querySelector(".sm-md-list-wrap > ul");
    expect(topUl).toBeTruthy();
    expect(topUl?.querySelectorAll(":scope > li")).toHaveLength(2);
    expect(topUl?.querySelector("li ul")).toBeTruthy();
  });

  it("代码块带语言标签与轻量高亮 token", () => {
    const { container } = render(
      <SessionMarkdown content={"```js\nconst answer = 42;\n```"} />,
    );
    expect(container.querySelector("pre.sm-md-pre")?.getAttribute("data-lang")).toBe("js");
    expect(container.querySelector(".sm-md-code-lang")?.textContent).toBe("js");
    expect(container.querySelector("span.sm-md-tok-k")?.textContent).toBe("const");
    expect(container.querySelector("span.sm-md-tok-n")?.textContent).toBe("42");
  });

  it("链接仅允许 http(s)/mailto，且新标签安全属性齐全", () => {
    const { container } = render(
      <SessionMarkdown
        content={"[官网](https://example.com) [邮件](mailto:a@b.com) [危险](javascript:alert(1)) [相对](/x)"}
      />,
    );
    const anchors = container.querySelectorAll("a.sm-md-link");
    expect(anchors).toHaveLength(2);
    expect(anchors[0].getAttribute("href")).toBe("https://example.com");
    expect(anchors[0].getAttribute("target")).toBe("_blank");
    expect(anchors[0].getAttribute("rel")).toContain("noopener");
    expect(anchors[1].getAttribute("href")).toBe("mailto:a@b.com");
    // 危险 / 相对链接不渲染为 a
    expect(container.querySelectorAll("a[href^='javascript']")).toHaveLength(0);
    expect(container.querySelectorAll("a[href^='/x']")).toHaveLength(0);
    expect(container.querySelector("span.sm-md-link-disabled")).toBeTruthy();
  });

  it("http/data 图片直显；无后端上下文的本地图片降级为路径 chip", () => {
    const { container } = render(
      <SessionMarkdown
        content={"![远程](https://example.com/a.png)\n\n![本地](C:/tmp/a.png)"}
      />,
    );
    const imgs = container.querySelectorAll("img.sm-md-img");
    expect(imgs).toHaveLength(1);
    expect(imgs[0].getAttribute("src")).toBe("https://example.com/a.png");
    expect(container.querySelector("span.sm-md-img-local")?.textContent).toContain("C:/tmp/a.png");
  });

  it("引用块递归渲染内部 Markdown", () => {
    const { container } = render(<SessionMarkdown content={"> 引用 **加粗**"} />);
    expect(container.querySelector("blockquote.sm-md-quote strong")?.textContent).toBe("加粗");
  });
});
