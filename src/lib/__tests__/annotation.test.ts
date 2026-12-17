import { describe, expect, it } from "vitest";

import { annotationAllowedPure } from "@/lib/annotation";

describe("annotationAllowedPure（IDP-5：生产恒隐藏，仅 DEV 保留）", () => {
  it("生产构建下即使带 `?anno` 也不允许标注模式", () => {
    expect(annotationAllowedPure(false, false)).toBe(false);
    expect(annotationAllowedPure(false, true)).toBe(false);
  });

  it("DEV 构建默认允许；`?anno=0/false` 显式关闭", () => {
    expect(annotationAllowedPure(true, false)).toBe(true);
    expect(annotationAllowedPure(true, true)).toBe(false);
  });
});
