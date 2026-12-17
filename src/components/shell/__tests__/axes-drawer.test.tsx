// @vitest-environment jsdom
/**
 * AxesDrawer a11y / 宽度 / 滚动回归（m-10）：
 * - Radix Dialog 要求全抽屉唯一 `DialogTitle` / `DialogDescription`；
 * - 内容区有独立滚动容器（`overflow-y-auto` + `max-h`），窄屏 / 矮窗口不裁切；
 * - 宽度走 `max` 档位（~760px），不被基础 `sm:max-w-[620px]` 压过。
 */
import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render, waitFor } from "@testing-library/react";

import { AxesDrawer } from "@/components/shell/axes-drawer";
import { closeAxesDrawer, openAxesDrawer } from "@/lib/axes";

afterEach(() => {
  closeAxesDrawer();
  cleanup();
});

describe("AxesDrawer a11y / 宽度 / 滚动", () => {
  it("唯一标题（h2）与唯一描述（带 radix id 的 p），独立滚动容器，760px 档位", async () => {
    openAxesDrawer();
    render(<AxesDrawer />);

    await waitFor(() => {
      expect(document.querySelector('[data-slot="dialog-content"]')).toBeTruthy();
    });

    const content = document.querySelector('[data-slot="dialog-content"]')!;
    // 标题：Radix DialogTitle 渲染 h2；全抽屉只允许一个。
    expect(document.querySelectorAll("h2")).toHaveLength(1);
    // 描述：Radix DialogDescription 渲染带 useId 的 p；其余问句都是无 id 的 p。
    expect(document.querySelectorAll("p[id]")).toHaveLength(1);

    const scroll = document.querySelector(".axes-drawer-scroll")!;
    expect(scroll.classList.contains("overflow-y-auto")).toBe(true);
    expect(scroll.className).toContain("max-h-[calc(100dvh-12vh)]");

    expect(content.className).toContain("sm:max-w-[760px]");
  });
});
