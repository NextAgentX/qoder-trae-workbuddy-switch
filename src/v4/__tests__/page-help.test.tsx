// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";

import { ALL_DESTS, NAV, type V4Dest } from "../store";
import { PAGE_HELP, type PageHelpKey } from "../page-help";
import { PageHead, V4DestContext } from "../ui";

afterEach(() => cleanup());

describe("page-help 字典（v13 原型 V7_PAGE_HELP 口径）", () => {
  it("覆盖全部 13 个目的地，一篇不落", () => {
    const keys = Object.keys(PAGE_HELP).sort();
    expect(keys).toEqual([...ALL_DESTS].sort());
    for (const group of NAV) {
      for (const item of group.items) {
        expect(PAGE_HELP[item.id as PageHelpKey]).toBeTruthy();
      }
    }
    expect(PAGE_HELP.settings).toBeTruthy();
  });

  it("每篇都有标题、是什么、至少一条怎么用；边界允许为空", () => {
    for (const key of Object.keys(PAGE_HELP) as PageHelpKey[]) {
      const help = PAGE_HELP[key];
      expect(help.title.length).toBeGreaterThan(0);
      expect(help.what.length).toBeGreaterThan(8);
      expect(help.how.length).toBeGreaterThan(0);
      for (const line of help.how) expect(line.trim().length).toBeGreaterThan(0);
      for (const line of help.edge ?? []) expect(line.trim().length).toBeGreaterThan(0);
    }
  });

  it("v13 连接分组两页的说明贴 v13 口径", () => {
    expect(PAGE_HELP.providers.what).toContain("网关的上游供给");
    expect(PAGE_HELP["agent-binding"].what).toContain("网关的需求端");
    expect(PAGE_HELP.gateway.what).toContain("6 项子视图");
    expect(PAGE_HELP.gateway.how.join("")).toContain("左侧「连接」分组");
  });
});

describe("PageHead（v7 模板）", () => {
  it("按当前 dest 自动挂「?」并打开「本页说明」抽屉", () => {
    render(
      <V4DestContext.Provider value={"gateway" as V4Dest}>
        <PageHead title="网关" subtitle="本地网关的统一入口" />
      </V4DestContext.Provider>,
    );
    const head = document.querySelector(".page-head.v7-head");
    expect(head).toBeTruthy();
    expect(document.querySelector(".v7-head-main h1")?.textContent).toBe("网关");

    const helpBtn = screen.getByRole("button", { name: "本页说明：网关" });
    expect(helpBtn.getAttribute("data-act")).toBe("open-page-help");
    expect(helpBtn.getAttribute("data-help")).toBe("gateway");
    expect(helpBtn.getAttribute("aria-expanded")).toBe("false");

    fireEvent.click(helpBtn);
    expect(screen.getByText("本页说明 · 网关")).toBeTruthy();
    const dialog = screen.getByRole("dialog", { name: "本页说明 · 网关" });
    expect(dialog.textContent).toContain(PAGE_HELP.gateway.what);
    expect(dialog.textContent).toContain("怎么用");
    expect(dialog.textContent).toContain("边界");
    expect(dialog.querySelectorAll(".v7-confirm-impact").length).toBeGreaterThanOrEqual(2);

    fireEvent.click(screen.getByRole("button", { name: "知道了" }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("v19：本页说明抽屉带 data-role / aria-modal，关闭后焦点还原到「?」按钮", () => {
    render(
      <V4DestContext.Provider value={"providers" as V4Dest}>
        <PageHead title="供应商" subtitle="上游供给" />
      </V4DestContext.Provider>,
    );
    const helpBtn = screen.getByRole("button", { name: "本页说明：供应商" });
    helpBtn.focus();
    fireEvent.click(helpBtn);
    const dialog = screen.getByRole("dialog", { name: "本页说明 · 供应商" });
    expect(dialog.getAttribute("data-role")).toBe("page-help-drawer");
    expect(dialog.getAttribute("aria-modal")).toBe("true");
    expect(document.activeElement?.getAttribute("aria-label")).toBe("关闭本页说明");
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: "Escape" });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.activeElement).toBe(helpBtn);
  });

  it("显式传 help 时优先于当前 dest；不传 dest 也不传 help 时不出「?」", () => {
    render(<PageHead title="自定义" help={PAGE_HELP.settings} />);
    expect(screen.getByRole("button", { name: "本页说明：自定义" }).getAttribute("data-help")).toBe("settings");

    cleanup();
    render(<PageHead title="无说明" subtitle="没有「?」的情况" />);
    expect(screen.queryByRole("button", { name: /本页说明/ })).toBeNull();
  });
});