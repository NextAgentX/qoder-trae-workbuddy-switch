// @vitest-environment jsdom
// B5 补测 A2-12：ConfigProjectSection 切换项目时，若 profile/overlay 草稿有未保存修改，
// 先 window.confirm；取消则停留当前项目且草稿不丢，确认则切换并保存 activeProject。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import { ConfigProjectSection } from "../ConfigProfilePanels";
import { emptyV4Policies, type V4Policies } from "@/lib/api/policies";

const apiMocks = vi.hoisted(() => ({
  getV4Policies: vi.fn(),
  saveV4Policies: vi.fn(),
  asError: vi.fn((e: unknown) => (e instanceof Error ? e.message : String(e))),
}));

// 第六轮：ConfigProjectSection 绑定态会挂载 ProjectLocalProfilePanel，隔离其后端读取。
const policiesApiMocks = vi.hoisted(() => ({
  getProjectLocalProfile: vi.fn(async (projectId: string) => ({
    projectId,
    projectRoot: `D:/p/${projectId}`,
    path: `D:/p/${projectId}/.buddy/profile.local.json`,
    exists: false,
    valid: true,
    content: "",
  })),
  saveProjectLocalProfile: vi.fn(async (projectId: string, content: string) => ({
    projectId,
    projectRoot: `D:/p/${projectId}`,
    path: `D:/p/${projectId}/.buddy/profile.local.json`,
    exists: true,
    valid: true,
    content,
  })),
}));

vi.mock("@/lib/api", () => ({ ...apiMocks }));

vi.mock("@/lib/api/policies", async () => {
  const actual = await vi.importActual<typeof import("@/lib/api/policies")>("@/lib/api/policies");
  return {
    ...actual,
    getProjectLocalProfile: policiesApiMocks.getProjectLocalProfile,
    saveProjectLocalProfile: policiesApiMocks.saveProjectLocalProfile,
  };
});

const sonnerMocks = vi.hoisted(() => ({
  success: vi.fn(),
  error: vi.fn(),
  message: vi.fn(),
  warning: vi.fn(),
}));
vi.mock("sonner", () => ({ toast: Object.assign(vi.fn(), sonnerMocks) }));

function twoProjectPolicies(): V4Policies {
  return {
    ...emptyV4Policies(),
    config: {
      activeProject: "proj-1",
      projects: [
        { id: "proj-1", name: "项目一", path: "D:/p1", profile: '{"model":"m1"}', overlay: "{}" },
        { id: "proj-2", name: "项目二", path: "D:/p2", profile: '{"model":"m2"}', overlay: "{}" },
      ],
    },
  };
}

function renderSection() {
  return render(
    <MemoryRouter>
      <ConfigProjectSection />
    </MemoryRouter>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  apiMocks.getV4Policies.mockResolvedValue({ policies: twoProjectPolicies() });
  apiMocks.saveV4Policies.mockImplementation(async (policies: V4Policies) => ({ ok: true, policies }));
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("ConfigProjectSection · A2-12 切换项目 dirty 确认", () => {
  it("confirm 返回 false：停留在当前项目、不保存，profile 草稿保留", async () => {
    const confirmSpy = vi.spyOn(window, "confirm").mockReturnValue(false);
    renderSection();

    const select = (await screen.findByRole("combobox", { name: "切换当前项目" })) as HTMLSelectElement;
    await waitFor(() => expect(select.value).toBe("proj-1"));

    const profile = screen.getByLabelText("profile JSON 文本") as HTMLTextAreaElement;
    fireEvent.change(profile, { target: { value: '{"model":"dirty"}' } });

    fireEvent.change(select, { target: { value: "proj-2" } });

    await waitFor(() => expect(confirmSpy).toHaveBeenCalledTimes(1));
    expect(String(confirmSpy.mock.calls[0]?.[0])).toContain("尚未保存");
    expect(apiMocks.saveV4Policies).not.toHaveBeenCalled();
    // 受控 select 回退到 proj-1；未保存的草稿文本不丢失。
    expect(select.value).toBe("proj-1");
    expect(profile.value).toBe('{"model":"dirty"}');
  });

  it("confirm 返回 true：切换到新项目并以新 activeProject 保存", async () => {
    vi.spyOn(window, "confirm").mockReturnValue(true);
    renderSection();

    const select = (await screen.findByRole("combobox", { name: "切换当前项目" })) as HTMLSelectElement;
    await waitFor(() => expect(select.value).toBe("proj-1"));

    const profile = screen.getByLabelText("profile JSON 文本") as HTMLTextAreaElement;
    fireEvent.change(profile, { target: { value: '{"model":"dirty"}' } });

    fireEvent.change(select, { target: { value: "proj-2" } });

    await waitFor(() => expect(apiMocks.saveV4Policies).toHaveBeenCalledTimes(1));
    const saved = apiMocks.saveV4Policies.mock.calls[0]?.[0] as V4Policies;
    expect(saved.config.activeProject).toBe("proj-2");
    await waitFor(() => expect(select.value).toBe("proj-2"));
  });
});
