/**
 * IR-1 工作区绑定偏好回归：默认自动跟随、切换全局、非法值回落默认。
 * 偏好只写本机 localStorage；不参与运行时解析（实际继承链属 IR-3）。
 */
import { beforeEach, describe, expect, it, vi } from "vitest";

import { getWorkspaceBinding, setWorkspaceBinding } from "@/lib/workspace-context";

beforeEach(() => {
  const values = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => values.set(key, value),
    removeItem: (key: string) => values.delete(key),
    clear: () => values.clear(),
  });
});

describe("工作区绑定偏好", () => {
  it("未设置时默认自动跟随", () => {
    expect(getWorkspaceBinding()).toBe("auto");
  });

  it("切换全局后持久化，重新读取仍是全局", () => {
    setWorkspaceBinding("global");
    expect(getWorkspaceBinding()).toBe("global");
  });

  it("切回自动跟随", () => {
    setWorkspaceBinding("global");
    setWorkspaceBinding("auto");
    expect(getWorkspaceBinding()).toBe("auto");
  });

  it("存储值非法时回落默认（自动跟随）", () => {
    vi.stubGlobal("localStorage", {
      getItem: () => "not-a-binding",
      setItem: () => undefined,
      removeItem: () => undefined,
      clear: () => undefined,
    });
    expect(getWorkspaceBinding()).toBe("auto");
  });
});
