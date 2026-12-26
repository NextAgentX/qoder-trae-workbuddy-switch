// 工作流 B · 内联图片提取单测：data URL / Markdown 远程图 / 本地路径 / 去重。
import { describe, expect, it } from "vitest";
import { baseNameOfPath, extractInlineImages } from "./session-images";

describe("extractInlineImages", () => {
  it("提取 data URL 内嵌图片", () => {
    const text = "截图：data:image/png;base64,iVBORw0KGgoAAAANSUhEUg==";
    const result = extractInlineImages(text);
    expect(result.inline).toHaveLength(1);
    expect(result.inline[0].kind).toBe("data_url");
    expect(result.inline[0].src.startsWith("data:image/png;base64,")).toBe(true);
    expect(result.localPaths).toHaveLength(0);
  });

  it("提取 Markdown 远程图片", () => {
    const text = "![界面截图](https://example.com/a.png)";
    const result = extractInlineImages(text);
    expect(result.inline).toHaveLength(1);
    expect(result.inline[0].kind).toBe("remote");
    expect(result.inline[0].alt).toBe("界面截图");
  });

  it("Markdown 本地路径归入 localPaths，不伪造可渲染 src", () => {
    const result = extractInlineImages("![](/Users/jackey/shots/a.png)");
    expect(result.inline).toHaveLength(0);
    expect(result.localPaths).toContain("/Users/jackey/shots/a.png");
  });

  it("提取工具输出中的 Windows 裸路径", () => {
    const result = extractInlineImages("截图已保存到 C:\\Users\\Jackey\\AppData\\Local\\shot.png");
    expect(result.localPaths).toContain("C:\\Users\\Jackey\\AppData\\Local\\shot.png");
  });

  it("同一 data URL 重复出现只保留一条", () => {
    const url = "data:image/gif;base64,R0lGODlhAQABAAAAACw=";
    const result = extractInlineImages(`${url}\n${url}`);
    expect(result.inline).toHaveLength(1);
  });

  it("无图片文本返回空", () => {
    expect(extractInlineImages("普通文本，没有图片。")).toEqual({ inline: [], localPaths: [] });
    expect(extractInlineImages(null)).toEqual({ inline: [], localPaths: [] });
  });

  it("data URL 出现在 Markdown 语法中不重复", () => {
    const url = "data:image/png;base64,iVBORw0KGgo=";
    const result = extractInlineImages(`![alt](${url})`);
    expect(result.inline).toHaveLength(1);
  });
});

describe("baseNameOfPath", () => {
  it("取 Windows / POSIX 路径文件名", () => {
    expect(baseNameOfPath("C:\\Users\\Jackey\\a.png")).toBe("a.png");
    expect(baseNameOfPath("/Users/jackey/a.jpg")).toBe("a.jpg");
  });
});
