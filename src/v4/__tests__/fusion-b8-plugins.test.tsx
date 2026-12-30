// B8 · 插件页融合面板测试：静态 markup 断言 + 审批状态机纯逻辑（注入式 mock API）。
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

vi.mock("@/lib/api/fusion-wave4", () => ({
  fusionSkillSecurityScan: vi.fn(),
}));
vi.mock("@/lib/api/fusion-wave56", () => ({
  fusionSkillsArchivePreview: vi.fn(),
  fusionPullSyncPlanPreview: vi.fn(),
}));
const execMocks = vi.hoisted(() => ({ fusionExecLibrarySkillApprove: vi.fn() }));
vi.mock("@/lib/api/fusion-exec", () => ({
  fusionExecLibrarySkillApprove: execMocks.fusionExecLibrarySkillApprove,
}));

import { FusionPluginsWorkbench } from "../features/fusion/plugins/FusionPluginsWorkbench";
import {
  approveSkill,
  archiveSummary,
  canApprove,
  canConsume,
  canRegister,
  consumeSkill,
  initialSkillMachine,
  pullSyncSummary,
  registerSkill,
  type ApproveApiFn,
} from "../features/fusion/plugins/plugins-logic";

function renderMarkup(): string {
  return renderToStaticMarkup(createElement(FusionPluginsWorkbench));
}

function findTag(html: string, testid: string): string {
  const idx = html.indexOf(`data-testid="${testid}"`);
  expect(idx, `markup 中应存在 ${testid}`).toBeGreaterThan(-1);
  const open = html.lastIndexOf("<", idx);
  const close = html.indexOf(">", idx);
  return html.slice(open, close + 1);
}

describe("B8 · FusionPluginsWorkbench 静态 markup", () => {
  it("渲染面板容器与标题", () => {
    const html = renderMarkup();
    expect(html).toContain('data-testid="fusion-plugins-workbench"');
    expect(html).toContain("融合技能包 · 安全扫描与审批");
  });

  it("技能清单输入框带默认 JSON（textarea 内容在完整 markup 中）", () => {
    const html = renderMarkup();
    expect(html).toContain('data-testid="fusion-plugins-skills-input"');
    expect(html).toContain("demo-skill");
  });

  it("登记申请按钮初始可用", () => {
    const html = renderMarkup();
    const tag = findTag(html, "fusion-plugins-register-btn");
    expect(tag).not.toContain('disabled=""');
  });

  it("审批通过按钮初始禁用", () => {
    const html = renderMarkup();
    const tag = findTag(html, "fusion-plugins-approve-btn");
    expect(tag).toContain('disabled=""');
  });

  it("一次性消费按钮初始禁用", () => {
    const html = renderMarkup();
    const tag = findTag(html, "fusion-plugins-consume-btn");
    expect(tag).toContain('disabled=""');
  });

  it("技能来源 / 目标客户端输入框默认值就位", () => {
    const html = renderMarkup();
    expect(findTag(html, "fusion-plugins-source-input")).toContain("community/demo-skill");
    expect(findTag(html, "fusion-plugins-target-input")).toContain("claude");
  });

  it("归档预览按钮与「拉取核验与安全扫描」Tab 触发器就位", () => {
    const html = renderMarkup();
    expect(html).toContain('data-testid="fusion-plugins-archive-preview-btn"');
    expect(html).toContain("拉取核验与安全扫描");
  });
});

describe("B8 · 技能审批状态机纯逻辑", () => {
  it("登记成功：进入 Pending 并保留 requestId", async () => {
    const api = vi.fn<ApproveApiFn>(async () => ({ ok: true, id: "req-1" }));
    const next = await registerSkill(api, "community/demo-skill", "claude");
    expect(next.state).toBe("Pending");
    expect(next.requestId).toBe("req-1");
    expect(next.error).toBeNull();
    const arg = api.mock.calls[0][0];
    expect(arg.action).toBe("register");
    expect(arg.confirm).toBe(true);
    expect(arg.source).toBe("community/demo-skill");
    expect(arg.target).toBe("claude");
  });

  it("登记失败：保持 idle 并记录错误", async () => {
    const api = vi.fn<ApproveApiFn>(async () => ({ ok: false, error: "denied" }));
    const next = await registerSkill(api, "community/x", "claude");
    expect(next.state).toBe("idle");
    expect(next.requestId).toBeNull();
    expect(next.error).toBe("denied");
  });

  it("审批成功：Pending → Approved", async () => {
    const api = vi.fn<ApproveApiFn>(async () => ({ ok: true }));
    const next = await approveSkill(api, "req-1");
    expect(next.state).toBe("Approved");
    expect(next.requestId).toBe("req-1");
    expect(api.mock.calls[0][0].action).toBe("approve");
    expect(api.mock.calls[0][0].confirm).toBe(true);
  });

  it("审批失败：保持 Pending 并记录错误", async () => {
    const api = vi.fn<ApproveApiFn>(async () => ({ ok: false, message: "not allowed" }));
    const next = await approveSkill(api, "req-1");
    expect(next.state).toBe("Pending");
    expect(next.error).toBe("not allowed");
  });

  it("消费成功：Approved → Consumed", async () => {
    const api = vi.fn<ApproveApiFn>(async () => ({ ok: true }));
    const next = await consumeSkill(api, "req-1");
    expect(next.state).toBe("Consumed");
    expect(api.mock.calls[0][0].action).toBe("consume_once");
    expect(api.mock.calls[0][0].confirm).toBe(true);
  });

  it("消费失败：保持 Approved，不进入 Consumed", async () => {
    const api = vi.fn<ApproveApiFn>(async () => ({ ok: false, error: "already consumed" }));
    const next = await consumeSkill(api, "req-1");
    expect(next.state).toBe("Approved");
    expect(next.error).toBe("already consumed");
  });

  it("完整流程：action 严格依次为 register / approve / consume_once，且均带 confirm:true", async () => {
    const calls: { action: string; confirm: boolean }[] = [];
    const api: ApproveApiFn = vi.fn(async (arg) => {
      calls.push({ action: arg.action, confirm: arg.confirm });
      return { ok: true, id: "req-9" };
    });
    let machine = await registerSkill(api, "community/demo", "claude");
    machine = await approveSkill(api, machine.requestId);
    machine = await consumeSkill(api, machine.requestId);
    expect(machine.state).toBe("Consumed");
    expect(calls.map((c) => c.action)).toEqual(["register", "approve", "consume_once"]);
    expect(calls.every((c) => c.confirm === true)).toBe(true);
  });

  it("守卫函数：只有 idle 可登记、Pending 可审批、Approved 可消费", () => {
    expect(canRegister(initialSkillMachine())).toBe(true);
    expect(canApprove(initialSkillMachine())).toBe(false);
    expect(canConsume(initialSkillMachine())).toBe(false);
    const pending = { state: "Pending" as const, requestId: "r", error: null };
    expect(canRegister(pending)).toBe(false);
    expect(canApprove(pending)).toBe(true);
    expect(canConsume(pending)).toBe(false);
    const approved = { state: "Approved" as const, requestId: "r", error: null };
    expect(canApprove(approved)).toBe(false);
    expect(canConsume(approved)).toBe(true);
    const consumed = { state: "Consumed" as const, requestId: "r", error: null };
    expect(canConsume(consumed)).toBe(false);
  });

  it("archiveSummary 抽取文件数与字节数", () => {
    const summary = archiveSummary({ ok: true, fileCount: 3, totalBytes: 2048 });
    expect(summary.files).toBe(3);
    expect(summary.bytes).toBe(2048);
  });

  it("pullSyncSummary 抽取计划条目数", () => {
    const summary = pullSyncSummary({ ok: true, plan: [{ op: "add" }, { op: "update" }] });
    expect(summary.ops).toBe(2);
  });
});
