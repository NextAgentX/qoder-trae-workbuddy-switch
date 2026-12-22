// @vitest-environment jsdom
// B5 补测 A2-17：TrustPoliciesPanels 的 MaskPanel 遮罩预览。
// - 全局 maskMode=warn 时，非 block 规则保留原文并追加 warn 标注（不替换 ***）；
// - 全局 maskMode=mask 时按规则替换为 ***；
// - 规则级 mode=block 优先于全局 warn，替换为 [已拦截]。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render } from "@testing-library/react";

import { MaskPanel } from "../TrustPoliciesPanels";
import { emptyV4Policies, type V4Policies, type V4PrivacyPolicies } from "@/lib/api/policies";
import type { V4PoliciesApi } from "../useV4Policies";

const apiMocks = vi.hoisted(() => ({
  getV4Policies: vi.fn(),
  saveV4Policies: vi.fn(),
  asError: vi.fn((e: unknown) => (e instanceof Error ? e.message : String(e))),
}));
vi.mock("@/lib/api", () => ({ ...apiMocks }));
vi.mock("sonner", () => ({ toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn() }) }));

function makeApi(policies: V4Policies): V4PoliciesApi {
  return {
    policies,
    loading: false,
    error: null,
    saving: false,
    reload: vi.fn(async () => undefined),
    save: vi.fn(async () => true),
    setPolicies: vi.fn(),
  };
}

function maskPolicies(privacy: Partial<V4PrivacyPolicies>): V4Policies {
  return {
    ...emptyV4Policies(),
    privacy: { ...emptyV4Policies().privacy, maskOn: true, ...privacy },
  };
}

const SAMPLE = "sk-1234567890abcdef";

beforeEach(() => {
  vi.clearAllMocks();
});

afterEach(() => cleanup());

describe("MaskPanel · A2-17 遮罩预览合并全局模式", () => {
  it("全局 warn：mask 规则保留原文并带 warn 标注，不替换 ***", () => {
    const api = makeApi(
      maskPolicies({
        maskMode: "warn",
        maskCustom: [{ label: "密钥", pattern: SAMPLE, mode: "mask" }],
      }),
    );
    render(<MaskPanel api={api} />);

    const preview = document.querySelector('[data-role="mask-preview"]') as HTMLElement;
    expect(preview.textContent).toContain(SAMPLE);
    expect(preview.textContent).toContain("warn 模式");
    expect(preview.textContent).not.toContain("***");
  });

  it("全局 mask：命中规则替换为 ***", () => {
    const api = makeApi(
      maskPolicies({
        maskMode: "mask",
        maskCustom: [{ label: "密钥", pattern: SAMPLE, mode: "mask" }],
      }),
    );
    render(<MaskPanel api={api} />);

    const preview = document.querySelector('[data-role="mask-preview"]') as HTMLElement;
    expect(preview.textContent).toContain("***");
    expect(preview.textContent).not.toContain(SAMPLE);
  });

  it("规则级 block 优先于全局 warn：替换为 [已拦截]", () => {
    const api = makeApi(
      maskPolicies({
        maskMode: "warn",
        maskCustom: [{ label: "密钥", pattern: SAMPLE, mode: "block" }],
      }),
    );
    render(<MaskPanel api={api} />);

    const preview = document.querySelector('[data-role="mask-preview"]') as HTMLElement;
    expect(preview.textContent).toContain("[已拦截]");
    expect(preview.textContent).not.toContain(SAMPLE);
  });
});
