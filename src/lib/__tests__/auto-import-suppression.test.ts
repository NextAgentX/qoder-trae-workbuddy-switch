/**
 * Regression coverage for issue #260: a soft-deleted account must not be
 * auto-imported when the WorkBuddy page remounts, while a user-initiated
 * import or undo must lift that suppression.
 */
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

import {
  isAutoImportSuppressed,
  suppressAutoImport,
  unsuppressAutoImport,
} from "@/stores/accounts";

beforeAll(() => {
  const values = new Map<string, string>();
  vi.stubGlobal("window", {
    localStorage: {
      clear: () => values.clear(),
      getItem: (key: string) => values.get(key) ?? null,
      setItem: (key: string, value: string) => values.set(key, value),
      removeItem: (key: string) => values.delete(key),
    },
  });
});

describe("account auto-import suppression", () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it("persists suppression across a fresh read", () => {
    suppressAutoImport("cn", "uid-cn");
    expect(isAutoImportSuppressed("cn", "uid-cn")).toBe(true);
  });

  it("keeps CN and Global suppression independent", () => {
    suppressAutoImport("cn", "shared-uid");
    expect(isAutoImportSuppressed("global", "shared-uid")).toBe(false);
  });

  it("undo clears both uid and stable-id tombstones", () => {
    suppressAutoImport("cn", "uid-cn");
    suppressAutoImport("cn", "stable-id");
    unsuppressAutoImport("cn", "uid-cn");
    unsuppressAutoImport("cn", "stable-id");
    expect(isAutoImportSuppressed("cn", "uid-cn")).toBe(false);
    expect(isAutoImportSuppressed("cn", "stable-id")).toBe(false);
  });

  it("ignores empty identifiers and malformed storage", () => {
    suppressAutoImport("cn", "");
    window.localStorage.setItem("buddy-switch.auto-import-suppressed.cn", "not-json");
    expect(isAutoImportSuppressed("cn", "uid-cn")).toBe(false);
  });
});
