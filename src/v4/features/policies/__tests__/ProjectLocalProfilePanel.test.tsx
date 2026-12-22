// @vitest-environment jsdom
// 第六轮 §7：项目级 .buddy/profile.local.json 区块——
// 加载显示 path/content、保存调用参数、非法 JSON 不调 API、损坏报错后强制覆盖 force:true、切换项目清空重载。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { ProjectLocalProfilePanel } from "../ProjectLocalProfilePanel";

const policiesMocks = vi.hoisted(() => ({
  getProjectLocalProfile: vi.fn(),
  saveProjectLocalProfile: vi.fn(),
}));

vi.mock("@/lib/api/policies", async () => {
  const actual = await vi.importActual<typeof import("@/lib/api/policies")>("@/lib/api/policies");
  return {
    ...actual,
    getProjectLocalProfile: policiesMocks.getProjectLocalProfile,
    saveProjectLocalProfile: policiesMocks.saveProjectLocalProfile,
  };
});

vi.mock("sonner", () => ({ toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn() }) }));

function makeSnap(projectId: string, over: Partial<{ projectRoot: string; path: string; exists: boolean; valid: boolean; content: string }> = {}) {
  const projectRoot = over.projectRoot ?? `D:/code/${projectId}`;
  return {
    projectId,
    projectRoot,
    path: over.path ?? `${projectRoot}/.buddy/profile.local.json`,
    exists: over.exists ?? true,
    valid: over.valid ?? true,
    content: over.content ?? '{"model":"proj-x"}',
  };
}

function textarea(): HTMLTextAreaElement {
  return document.querySelector("textarea") as HTMLTextAreaElement;
}

const SAVE_BTN = "保存到项目目录";
const FORCE_BTN = /强制覆盖保存/;

beforeEach(() => {
  vi.clearAllMocks();
  policiesMocks.getProjectLocalProfile.mockImplementation(async (id: string) => makeSnap(id));
  policiesMocks.saveProjectLocalProfile.mockImplementation(async (id: string, content: string) =>
    makeSnap(id, { content, exists: true, valid: true }),
  );
});

afterEach(() => cleanup());

describe("ProjectLocalProfilePanel · 项目级 profile.local.json", () => {
  it("打开时按 projectId 读取并展示 path 与 content，状态为合法", async () => {
    render(<ProjectLocalProfilePanel projectId="proj-1" />);

    await waitFor(() =>
      expect(document.querySelector('[data-role="project-local-profile-path"]')?.textContent).toContain(
        "D:/code/proj-1/.buddy/profile.local.json",
      ),
    );
    expect(policiesMocks.getProjectLocalProfile).toHaveBeenCalledWith("proj-1");
    await waitFor(() => expect(textarea().value).toBe('{"model":"proj-x"}'));
    expect(document.querySelector('[data-role="project-local-profile-status"]')?.textContent).toContain("合法");

    // load 钩子存在且点击触发重新读取。
    const loadBtn = document.querySelector('[data-act="project-local-profile-load"]') as HTMLButtonElement;
    expect(loadBtn).toBeTruthy();
    fireEvent.click(loadBtn);
    await waitFor(() => expect(policiesMocks.getProjectLocalProfile).toHaveBeenCalledTimes(2));
  });

  it("保存调用 saveProjectLocalProfile(projectId, text, {force:false})", async () => {
    render(<ProjectLocalProfilePanel projectId="proj-1" />);
    await waitFor(() => expect(textarea().value).toBe('{"model":"proj-x"}'));

    fireEvent.change(textarea(), { target: { value: '{"model":"edited"}' } });
    fireEvent.click(screen.getByRole("button", { name: SAVE_BTN }));

    await waitFor(() =>
      expect(policiesMocks.saveProjectLocalProfile).toHaveBeenCalledWith("proj-1", '{"model":"edited"}', {
        force: false,
      }),
    );
  });

  it("非法 JSON（语法错 / 非对象）前端拦截，不调用 saveProjectLocalProfile", async () => {
    render(<ProjectLocalProfilePanel projectId="proj-1" />);
    await waitFor(() => expect(textarea().value).toBe('{"model":"proj-x"}'));

    fireEvent.change(textarea(), { target: { value: "not-json" } });
    fireEvent.click(screen.getByRole("button", { name: SAVE_BTN }));

    await waitFor(() =>
      expect(document.querySelector('[data-role="project-local-profile-save-error"]')).toBeTruthy(),
    );
    expect(policiesMocks.saveProjectLocalProfile).not.toHaveBeenCalled();
  });

  it("损坏文件普通保存被拒后出现强制按钮，点击以 force:true 重试", async () => {
    policiesMocks.getProjectLocalProfile.mockResolvedValue(
      makeSnap("proj-1", { exists: true, valid: false, content: "{broken" }),
    );
    policiesMocks.saveProjectLocalProfile.mockRejectedValueOnce(new Error("corrupt_existing: 文件已损坏"));

    render(<ProjectLocalProfilePanel projectId="proj-1" />);

    await waitFor(() =>
      expect(document.querySelector('[data-role="project-local-profile-corrupt"]')).toBeTruthy(),
    );
    // 损坏原文回填后，改成合法 JSON 使前端校验通过，再走普通保存。
    fireEvent.change(textarea(), { target: { value: '{"model":"fixed"}' } });
    fireEvent.click(screen.getByRole("button", { name: SAVE_BTN }));

    await waitFor(() =>
      expect(document.querySelector('[data-act="project-local-profile-force-save"]')).toBeTruthy(),
    );
    expect(policiesMocks.saveProjectLocalProfile).toHaveBeenCalledTimes(1);
    expect(policiesMocks.saveProjectLocalProfile.mock.calls[0]?.[2]).toEqual({ force: false });

    fireEvent.click(screen.getByRole("button", { name: FORCE_BTN }));
    await waitFor(() => expect(policiesMocks.saveProjectLocalProfile).toHaveBeenCalledTimes(2));
    expect(policiesMocks.saveProjectLocalProfile.mock.calls[1]?.[2]).toEqual({ force: true });
  });

  it("切换项目时清空旧快照/输入并按新项目重新加载", async () => {
    const { rerender } = render(<ProjectLocalProfilePanel projectId="proj-1" />);
    await waitFor(() => expect(textarea().value).toBe('{"model":"proj-x"}'));
    expect(policiesMocks.getProjectLocalProfile).toHaveBeenCalledWith("proj-1");

    policiesMocks.getProjectLocalProfile.mockResolvedValue(
      makeSnap("proj-2", { projectRoot: "D:/code/proj-2", exists: false, valid: true, content: "" }),
    );
    rerender(<ProjectLocalProfilePanel projectId="proj-2" />);

    await waitFor(() => expect(policiesMocks.getProjectLocalProfile).toHaveBeenCalledWith("proj-2"));
    await waitFor(() => expect(textarea().value).toBe(""));
    const pathEl = document.querySelector('[data-role="project-local-profile-path"]');
    expect(pathEl?.textContent).toContain("D:/code/proj-2/.buddy/profile.local.json");
    expect(pathEl?.textContent).not.toContain("proj-1");
    expect(document.querySelector('[data-role="project-local-profile-status"]')?.textContent).toContain("尚未创建");
  });
});
