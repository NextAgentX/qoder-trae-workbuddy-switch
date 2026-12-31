import { describe, expect, it } from "vitest";

import { legacyV4RedirectTarget } from "../legacy-route";

function parse(target: string) {
  const url = new URL(target, "https://example.test");
  return { pathname: url.pathname, params: Object.fromEntries(url.searchParams), hash: url.hash };
}

describe("legacyV4RedirectTarget", () => {
  it("WorkBuddy 账号页 → v4 accounts + platform=workbuddy", () => {
    expect(parse(legacyV4RedirectTarget("wb-cn", "accounts"))).toEqual({
      pathname: "/v4/accounts",
      params: { platform: "workbuddy" },
      hash: "",
    });
  });

  it("Trae 用量页 → v4 quota + platform=trae + tab=usage", () => {
    expect(parse(legacyV4RedirectTarget("trae-global", "usage"))).toEqual({
      pathname: "/v4/quota",
      params: { platform: "trae", tab: "usage" },
      hash: "",
    });
  });

  it("外部平台（豆包）→ platform=external", () => {
    expect(parse(legacyV4RedirectTarget("doubao-cn", "accounts")).params).toEqual({ platform: "external" });
  });

  it("保留原 query 与 hash", () => {
    const target = legacyV4RedirectTarget("wb-cn", "accounts", "?view=auth&agent=codex", "#top");
    expect(parse(target)).toEqual({
      pathname: "/v4/accounts",
      params: { view: "auth", agent: "codex", platform: "workbuddy" },
      hash: "#top",
    });
  });

  it("已有 tab 时不覆盖", () => {
    expect(parse(legacyV4RedirectTarget("wb-cn", "usage", "?tab=cost")).params.tab).toBe("cost");
  });

  it("非法 scope / dest 回落 overview，不写 platform", () => {
    expect(parse(legacyV4RedirectTarget("nope", "nope"))).toEqual({
      pathname: "/v4/overview",
      params: {},
      hash: "",
    });
  });

  it("空 scope / dest 也回落 overview", () => {
    expect(legacyV4RedirectTarget(null, null)).toBe("/v4/overview");
  });
});
