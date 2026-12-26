// @vitest-environment jsdom
// 2026-12-24 用户指示「整个项目的所有 agent 都不需要分隔」：
// 额度页 / 账号页 Agent 筛选条都应是「全部 + Agent」单行平铺，不再有分隔线或嵌套分组。
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";

import { AgentFilterBar } from "../AgentFilterBar";
import { defaultAgentEnabled } from "../agent-filter";
import { AccountAgentFilterBar } from "../../accounts/AccountAgentFilterBar";

afterEach(() => cleanup());

describe("Agent 筛选条 · 所有 Agent 都不需要分隔", () => {
  it("额度页：全部 + 20 个 logo 平铺在同一行，无分隔线、无嵌套分组", () => {
    const { container } = render(
      <AgentFilterBar
        active="all"
        onSelect={vi.fn()}
        enabled={defaultAgentEnabled()}
        totalAccounts={17}
      />,
    );

    expect(container.querySelector(".agp-bar-sep")).toBeNull();
    expect(container.querySelector(".agp-bar-grp")).toBeNull();

    const row = container.querySelector(".agp-bar-row");
    expect(row).toBeTruthy();
    const buttons = Array.from(row!.children);
    expect(buttons).toHaveLength(21); // 全部 + 20 个 Agent
    expect(buttons[0].getAttribute("data-act")).toBe("v10-agent|all");
    expect(buttons[1].getAttribute("data-agent-chip")).toBe("workbuddy");
    expect(buttons[6].getAttribute("data-agent-chip")).toBe("raccoon");
    expect(buttons[7].getAttribute("data-agent-chip")).toBe("claude");
    expect(buttons[20].getAttribute("data-agent-chip")).toBe("omp");
  });

  it("额度页：点 logo 回传 Agent id，点全部回传 all；关闭的插件不出现", () => {
    const onSelect = vi.fn();
    const enabled = defaultAgentEnabled();
    enabled.gemini = false;
    const { container } = render(
      <AgentFilterBar active="all" onSelect={onSelect} enabled={enabled} totalAccounts={17} />,
    );

    expect(container.querySelectorAll("[data-agent-chip]")).toHaveLength(19);
    expect(container.querySelector('[data-agent-chip="gemini"]')).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Kimi" }));
    expect(onSelect).toHaveBeenCalledWith("kimi");
    fireEvent.click(screen.getByRole("button", { name: /全部/ }));
    expect(onSelect).toHaveBeenCalledWith("all");
  });

  it("账号页：全部 + 可登录 Agent 平铺在同一行，无分隔线、无嵌套分组", () => {
    const { container } = render(
      <AccountAgentFilterBar
        active="all"
        onSelect={vi.fn()}
        enabled={defaultAgentEnabled()}
        accounts={[]}
      />,
    );

    expect(container.querySelector(".agp-bar-sep")).toBeNull();
    expect(container.querySelector(".agp-bar-grp")).toBeNull();

    const row = container.querySelector(".agp-bar-row");
    expect(row).toBeTruthy();
    const buttons = Array.from(row!.children);
    // 账号页只列可登录 Agent：全部 + 16 个（6 账号型 + 10 可登录接入型）
    expect(buttons).toHaveLength(17);
    expect(buttons[0].getAttribute("data-act")).toBe("v10-agent|all");
    expect(buttons[1].getAttribute("data-agent-chip")).toBe("workbuddy");
    expect(buttons[16].getAttribute("data-agent-chip")).toBe("omp");
  });
});