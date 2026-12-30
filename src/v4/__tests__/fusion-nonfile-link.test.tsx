// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { join } from "node:path";

import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { FusionNonfileLinkPreview } from "@/lib/api/fusion-nonfile-link";
import { computeImportLinkStatusView, CONFIRM_IN_TARGET_APP_TEXT } from "../features/fusion/import-link/import-link-logic";
import { ImportLinkConfirmCard } from "../features/fusion/import-link/ImportLinkConfirmCard";

const mockVerify = vi.fn();
vi.mock("@/lib/api/fusion-nonfile-link", () => ({
  fusionNonfileLinkVerifyPreview: (...args: unknown[]) => mockVerify(...args),
}));

function payload(over: Partial<FusionNonfileLinkPreview>): FusionNonfileLinkPreview {
  return {
    ok: true,
    channelKind: "import_link",
    statusKind: "unknown",
    userFacingLabel: CONFIRM_IN_TARGET_APP_TEXT,
    isConfirmedAdded: false,
    checksPassed: [],
    checksFailed: [],
    ...over,
  };
}

describe("COMP-04 导入链接 UI 必须显示请在目标应用确认而非已接入", () => {
  beforeEach(() => {
    mockVerify.mockReset();
    mockVerify.mockResolvedValue(payload({}));
  });
  afterEach(() => cleanup());

  it("已挂载进真实插件页 PluginsPage", () => {
    const src = readFileSync(join(process.cwd(), "src/v4/pages/PluginsPage.tsx"), "utf8");
    expect(src).toContain("ImportLinkConfirmCard");
    expect(src).toContain("<ImportLinkConfirmCard");
  });

  it("默认无探测 Added=nil 时 UI 显示请在目标应用确认且绝不出现已接入", async () => {
    render(<ImportLinkConfirmCard />);
    await waitFor(() => {
      expect(document.querySelector("[data-role='import-link-status-text']")?.textContent).toBe(CONFIRM_IN_TARGET_APP_TEXT);
    });
    expect(screen.queryByText("已接入", { selector: "[data-role='added-status-badge'], [data-role='import-link-status-text']" })).toBeNull();
    expect(screen.getByRole("alert").textContent ?? "").toContain(CONFIRM_IN_TARGET_APP_TEXT);
    expect(document.querySelector("[data-role='import-link-confirm-card']")?.getAttribute("data-confirmed")).toBe("false");
  });

  it("known=false 探测读取失败仍显示请在目标应用确认（不误报未接入也不误报已接入）", async () => {
    mockVerify.mockResolvedValue(
      payload({
        statusKind: "unknown",
        unknownReason: "probe_read_failed",
        userFacingLabel: CONFIRM_IN_TARGET_APP_TEXT,
        isConfirmedAdded: false,
        checksFailed: ["目标应用 Added 探测读取失败（上游 known=false，属于未知而非未接入）"],
      }),
    );
    render(<ImportLinkConfirmCard />);
    await waitFor(() => {
      expect(mockVerify).toHaveBeenCalledWith(expect.objectContaining({ probeMode: "none" }));
    });
    await waitFor(() => {
      expect(document.querySelector("[data-role='import-link-status-text']")?.textContent).toBe(CONFIRM_IN_TARGET_APP_TEXT);
    });
    expect(screen.queryByText("未接入", { selector: "[data-role='added-status-badge'], [data-role='import-link-status-text']" })).toBeNull();
  });

  it("纯逻辑纵深防御：isConfirmedAdded=false 时即便伪造文案已接入也不展示已接入", () => {
    const forged = computeImportLinkStatusView(
      payload({ statusKind: "unknown", isConfirmedAdded: false, userFacingLabel: "已接入" }),
    );
    expect(forged.label).toBe(CONFIRM_IN_TARGET_APP_TEXT);
    expect(forged.canClaimAdded).toBe(false);

    const trueAdded = computeImportLinkStatusView(
      payload({ statusKind: "added", isConfirmedAdded: true, userFacingLabel: "已接入" }),
    );
    expect(trueAdded.label).toBe("已接入");
    expect(trueAdded.canClaimAdded).toBe(true);
  });

  it("确认 Added=true, known=true 后才显示已接入", async () => {
    mockVerify.mockResolvedValue(
      payload({
        statusKind: "added",
        isConfirmedAdded: true,
        userFacingLabel: "已接入",
        checksPassed: ["已通过目标应用 Added 探测确认 magpie 已接入（added=true, known=true）"],
      }),
    );
    render(<ImportLinkConfirmCard />);
    await waitFor(() => {
      expect(document.querySelector("[data-role='import-link-status-text']")?.textContent).toBe("已接入");
    });
    expect(document.querySelector("[data-role='import-link-confirm-card']")?.getAttribute("data-confirmed")).toBe("true");
  });
});
