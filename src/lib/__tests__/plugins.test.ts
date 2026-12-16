import { describe, expect, it } from "vitest";

import {
  isPluginBlocked,
  orderWithMove,
  pluginDecisionTone,
  shortSha256,
} from "@/lib/plugins";
import type { PluginCatalogEntry } from "@/lib/types";

/** R4 插件管理纯逻辑回归：裁决语气 / 阻断判定 / 排序挪动 / 哈希缩写。 */

function entry(id: string, decision: string): PluginCatalogEntry {
  return {
    id,
    name: id,
    source: "bundled",
    level: "official",
    enabled: true,
    trusted: true,
    sha256: null,
    permissions: { readConfig: false, writeConfig: false, switchAccount: false, checkin: false },
    endpoints: [],
    note: null,
    decision,
  };
}

describe("pluginDecisionTone", () => {
  it("allow 为 ok，出厂停用为 muted，其余安全门拒绝为 blocked", () => {
    expect(pluginDecisionTone("allow")).toBe("ok");
    expect(pluginDecisionTone("disabled_by_default")).toBe("muted");
    expect(pluginDecisionTone("untrusted")).toBe("blocked");
    expect(pluginDecisionTone("hash_mismatch")).toBe("blocked");
    expect(pluginDecisionTone("write_permission_undeclared")).toBe("blocked");
    expect(pluginDecisionTone("endpoint_not_allowed")).toBe("blocked");
  });
});

describe("isPluginBlocked", () => {
  it("仅 allow 放行，其余一律阻断", () => {
    expect(isPluginBlocked("allow")).toBe(false);
    expect(isPluginBlocked("untrusted")).toBe(true);
    expect(isPluginBlocked("disabled_by_default")).toBe(true);
  });
});

describe("shortSha256", () => {
  it("空值返回 null；长哈希截断加省略号；短哈希原样", () => {
    expect(shortSha256(null)).toBeNull();
    expect(shortSha256("")).toBeNull();
    expect(shortSha256("abcdef1234567890")).toBe("abcdef123456…");
    expect(shortSha256("abc")).toBe("abc");
  });
});

describe("orderWithMove", () => {
  const plugins = [entry("a", "allow"), entry("b", "allow"), entry("c", "allow")];

  it("上移 / 下移交换相邻位置", () => {
    expect(orderWithMove(plugins, "b", "up")).toEqual(["b", "a", "c"]);
    expect(orderWithMove(plugins, "b", "down")).toEqual(["a", "c", "b"]);
  });

  it("首尾越界返回原顺序；未知 id 返回原顺序", () => {
    expect(orderWithMove(plugins, "a", "up")).toEqual(["a", "b", "c"]);
    expect(orderWithMove(plugins, "c", "down")).toEqual(["a", "b", "c"]);
    expect(orderWithMove(plugins, "missing", "up")).toEqual(["a", "b", "c"]);
  });
});
