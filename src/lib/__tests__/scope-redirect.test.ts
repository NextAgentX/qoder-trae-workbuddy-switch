import { describe, expect, it } from "vitest";

import { scopedRedirectTarget } from "@/lib/scope";
import { resolveRegion } from "@/lib/use-scope";

describe("scopedRedirectTarget（m-9 旧路由重定向保留 query/hash）", () => {
  it("保留原 query 与 hash，作用域与目的地按入参拼接", () => {
    expect(scopedRedirectTarget("trae-global", "config", "?region=global", "#x")).toBe(
      "/s/trae-global/config?region=global#x",
    );
    expect(scopedRedirectTarget("wb-cn", "plugins", "?foo=1", "")).toBe("/s/wb-cn/plugins?foo=1");
  });

  it("无 query / hash 时不产生空 `?` 或裸 `#`", () => {
    expect(scopedRedirectTarget("wb-cn", "overview", "", "")).toBe("/s/wb-cn/overview");
  });
});

describe("resolveRegion（Trae `?line=` 别名兼容，URL > 记忆 > 默认）", () => {
  it("`?region=` 优先于记忆与默认", () => {
    expect(
      resolveRegion({ pathScope: null, urlValue: "global", rememberedScope: "wb-cn", product: "workbuddy" }),
    ).toBe("global");
  });

  it("`?line=global` 与 `?region=global` 互为别名（Trae 旧链路）", () => {
    expect(
      resolveRegion({ pathScope: null, urlValue: "global", rememberedScope: null, product: "trae" }),
    ).toBe("global");
    expect(
      resolveRegion({ pathScope: null, urlValue: "cn", rememberedScope: "trae-global", product: "trae" }),
    ).toBe("cn");
  });

  it("路径作用域最权威，覆盖 URL 参数", () => {
    expect(
      resolveRegion({ pathScope: "trae-cn", urlValue: "global", rememberedScope: null, product: "trae" }),
    ).toBe("cn");
  });

  it("无 URL 时回落记忆中同平台作用域，再回落默认 cn", () => {
    expect(
      resolveRegion({ pathScope: null, urlValue: null, rememberedScope: "trae-global", product: "trae" }),
    ).toBe("global");
    expect(
      resolveRegion({ pathScope: null, urlValue: null, rememberedScope: "wb-global", product: "trae" }),
    ).toBe("cn");
    expect(resolveRegion({ pathScope: null, urlValue: null, rememberedScope: null, product: "workbuddy" })).toBe("cn");
  });

  it("外部积分平台恒为国内版", () => {
    for (const product of ["doubao", "loomy", "raccoon"] as const) {
      expect(
        resolveRegion({ pathScope: null, urlValue: "global", rememberedScope: null, product }),
      ).toBe("cn");
    }
  });
});
