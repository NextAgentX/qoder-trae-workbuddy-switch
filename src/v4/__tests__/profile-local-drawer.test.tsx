// @vitest-environment jsdom
// 第五轮任务 2：ProfileLocalDrawer 走后端 getLocalProfile/saveLocalProfile——
// 读取展示 path/content、保存成功调 API、非法 JSON 不调 API、损坏文件报错后可强制覆盖。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { ProfileLocalDrawer } from "../V4ExtraDrawers";

const policiesMocks = vi.hoisted(() => ({
  getLocalProfile: vi.fn(),
  saveLocalProfile: vi.fn(),
}));
vi.mock("@/lib/api/policies", async () => {
  const actual = await vi.importActual<typeof import("@/lib/api/policies")>("@/lib/api/policies");
  return {
    ...actual,
    getLocalProfile: policiesMocks.getLocalProfile,
    saveLocalProfile: policiesMocks.saveLocalProfile,
  };
});

vi.mock("@/lib/api/client", () => ({
  isDemoMode: vi.fn(() => false),
  asError: vi.fn((e: unknown) => (e instanceof Error ? e.message : String(e))),
}));

const sonnerMocks = vi.hoisted(() => ({ success: vi.fn(), error: vi.fn(), warning: vi.fn(), info: vi.fn() }));
vi.mock("sonner", () => ({ toast: Object.assign(vi.fn(), sonnerMocks) }));

const validSnapshot = {
  path: "D:/buddy/store/profile.local.json",
  exists: true,
  valid: true,
  content: '{"model":"wb-cn/x"}',
};

function textarea(): HTMLTextAreaElement {
  return document.querySelector("textarea") as HTMLTextAreaElement;
}

beforeEach(() => {
  vi.clearAllMocks();
  policiesMocks.getLocalProfile.mockResolvedValue(validSnapshot);
  policiesMocks.saveLocalProfile.mockResolvedValue({ ...validSnapshot, content: '{"model":"edited"}' });
});

afterEach(() => cleanup());

describe("ProfileLocalDrawer · 后端落盘", () => {
  it("打开时读取并展示 path 与 content；保存调用 saveLocalProfile 且 force=false", async () => {
    const onClose = vi.fn();
    render(<ProfileLocalDrawer onClose={onClose} />);

    await waitFor(() => expect(document.querySelector('[data-role="profile-local-path"]')).toBeTruthy());
    expect(document.querySelector('[data-role="profile-local-path"]')?.textContent).toContain(validSnapshot.path);
    await waitFor(() => expect(textarea().value).toBe(validSnapshot.content));

    fireEvent.change(textarea(), { target: { value: '{"model":"edited"}' } });
    fireEvent.click(screen.getByRole("button", { name: "保存个人覆写" }));

    await waitFor(() =>
      expect(policiesMocks.saveLocalProfile).toHaveBeenCalledWith('{"model":"edited"}', { force: false }),
    );
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });

  it("非法 JSON（语法错 / 非对象）前端拦截，不调用 saveLocalProfile", async () => {
    render(<ProfileLocalDrawer onClose={vi.fn()} />);
    await waitFor(() => expect(textarea().value).toBe(validSnapshot.content));

    fireEvent.change(textarea(), { target: { value: "not-json" } });
    fireEvent.click(screen.getByRole("button", { name: "保存个人覆写" }));

    await waitFor(() => expect(document.querySelector('[data-role="profile-local-save-error"]')).toBeTruthy());
    expect(policiesMocks.saveLocalProfile).not.toHaveBeenCalled();
  });

  it("损坏文件普通保存被后端拒绝后出现强制覆盖按钮，点击以 force=true 重试", async () => {
    policiesMocks.getLocalProfile.mockResolvedValue({
      path: validSnapshot.path,
      exists: true,
      valid: false,
      content: "{broken",
    });
    policiesMocks.saveLocalProfile.mockRejectedValueOnce(new Error("profile.local.json 已损坏，需 force 覆盖"));

    render(<ProfileLocalDrawer onClose={vi.fn()} />);

    await waitFor(() => expect(document.querySelector('[data-role="profile-local-corrupt"]')).toBeTruthy());
    // 损坏时编辑器回填合法模板，前端校验通过，普通保存先打到后端。
    fireEvent.click(screen.getByRole("button", { name: "保存个人覆写" }));

    await waitFor(() => expect(document.querySelector('[data-act="profile-local-force-save"]')).toBeTruthy());
    expect(policiesMocks.saveLocalProfile).toHaveBeenCalledTimes(1);
    expect(policiesMocks.saveLocalProfile.mock.calls[0]?.[1]).toEqual({ force: false });

    fireEvent.click(screen.getByRole("button", { name: "强制覆盖保存" }));
    await waitFor(() => expect(policiesMocks.saveLocalProfile).toHaveBeenCalledTimes(2));
    expect(policiesMocks.saveLocalProfile.mock.calls[1]?.[1]).toEqual({ force: true });
  });
});
