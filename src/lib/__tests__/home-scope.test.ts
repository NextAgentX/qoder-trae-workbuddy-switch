import { describe, expect, it } from "vitest";

import { selectHomeScope, type Scope } from "@/lib/scope";

describe("selectHomeScope", () => {
  it("ignores a legacy region when its WorkBuddy scope is hidden", () => {
    const visibleScopes: Scope[] = ["qoder-cn"];

    expect(selectHomeScope("cn", "wb-cn", visibleScopes)).toBe("qoder-cn");
  });

  it("prefers a visible legacy region scope", () => {
    expect(selectHomeScope("global", "qoder-cn", ["wb-global", "qoder-cn"])).toBe("wb-global");
  });

  it("falls back to a visible remembered scope, then the first visible scope", () => {
    expect(selectHomeScope(null, "qoder-cn", ["wb-cn", "qoder-cn"])).toBe("qoder-cn");
    expect(selectHomeScope("cn", "qoder-cn", ["trae-cn", "qoder-cn"])).toBe("qoder-cn");
    expect(selectHomeScope("cn", "wb-global", ["qoder-cn", "trae-cn"])).toBe("qoder-cn");
  });
});
