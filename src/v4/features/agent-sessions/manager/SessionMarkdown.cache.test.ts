// 工作流 C · SessionMarkdown 模块级有界 LRU 缓存单测（按 markdown 文本缓存解析结果）。
import { describe, expect, it } from "vitest";
import { cacheMarkdown } from "./SessionMarkdown";

describe("SessionMarkdown LRU 缓存", () => {
  it("同一 markdown 文本命中缓存，返回同一节点数组（不重复解析）", () => {
    const first = cacheMarkdown("**粗体** 正文段落", undefined, undefined);
    const second = cacheMarkdown("**粗体** 正文段落", undefined, undefined);
    expect(second).toBe(first);
  });

  it("不同文本各自缓存，互不击穿", () => {
    const a = cacheMarkdown("段落 A 文本", undefined, undefined);
    const b = cacheMarkdown("段落 B 文本", undefined, undefined);
    expect(b).not.toBe(a);
  });

  it("同一文本不同高亮分别缓存（高亮是缓存键的一部分）", () => {
    const plain = cacheMarkdown("hello world", undefined, undefined);
    const hit = cacheMarkdown("hello world", undefined, "world");
    expect(hit).not.toBe(plain);
  });
});
