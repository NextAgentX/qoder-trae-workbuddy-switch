import { readFileSync } from "node:fs";
import path from "node:path";

import { describe, expect, it } from "vitest";

// 回归护栏：会话阅读页的 flex 高度链必须穿过 V4App 的 .v4-page-enter 包装层。
// 少了这一环，阅读器会按内容撑高：内部滚动容器（overflow-y:scroll + overscroll-contain）
// 变成没有可滚动余量的滚动容器并吞掉滚轮事件，表现为阅读页完全无法下滑。
describe("会话阅读页占满内容区的 flex 链", () => {
  const css = readFileSync(
    path.resolve(process.cwd(), "src/v4/pages/v4-owned-pages.css"),
    "utf8",
  );

  it("阅读态下 .v4-page-enter 参与伸缩并向下传递 min-height:0", () => {
    const rule = css.match(
      /\.view:has\(\[data-role="sessions-page"\]\.is-reading\)\s*>\s*\.v4-page-enter\s*\{([^}]*)\}/,
    );
    expect(rule).not.toBeNull();
    const body = rule![1];
    expect(body).toMatch(/flex:\s*1/);
    expect(body).toMatch(/min-height:\s*0/);
    expect(body).toMatch(/display:\s*flex/);
    expect(body).toMatch(/flex-direction:\s*column/);
  });
});