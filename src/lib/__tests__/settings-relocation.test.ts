import { describe, expect, it } from "vitest";

import {
  LEGACY_SECTION_RELOCATION,
  RELOCATION_ENTRIES,
  RELOCATION_STAY_SECTIONS,
  relocateLegacySection,
} from "@/lib/settings-relocation";
import { DESTINATIONS, type Product } from "@/lib/platforms/registry";
import { scopeOf, scopedRedirectTarget } from "@/lib/scope";
import type { Region } from "@/lib/types";

describe("relocateLegacySection（IR-1 M-10 / IDP-4 旧设置深链重定向）", () => {
  it("把旧 10 分区按映射表落到新目的地", () => {
    expect(relocateLegacySection("account")).toBe("accounts");
    expect(relocateLegacySection("checkin")).toBe("overview");
    expect(relocateLegacySection("schedule")).toBe("automation");
    expect(relocateLegacySection("client")).toBe("config");
    expect(relocateLegacySection("cli")).toBe("config");
    expect(relocateLegacySection("network")).toBe("gateway");
    expect(relocateLegacySection("diagnostics")).toBe("trust");
    expect(relocateLegacySection("logs")).toBe("trust");
    expect(relocateLegacySection("plugins")).toBe("plugins");
  });

  it("备份与恢复留在设置页（应用级能力不迁移）", () => {
    expect(relocateLegacySection("backup")).toBe("settings");
    expect(RELOCATION_STAY_SECTIONS).toContain("backup");
  });

  it("未知 / 缺失 / 空串 fail-closed 回落 null（不把任意值塞进路由）", () => {
    expect(relocateLegacySection(undefined)).toBeNull();
    expect(relocateLegacySection(null)).toBeNull();
    expect(relocateLegacySection("")).toBeNull();
    expect(relocateLegacySection("nonexistent")).toBeNull();
    expect(relocateLegacySection("general")).toBeNull();
    expect(relocateLegacySection("gateway")).toBeNull();
  });

  it("三平台旧深链重定向：保留作用域、其它 query 与 hash；backup / 未知留在本页", () => {
    const cases: { product: Product; region: Region }[] = [
      { product: "workbuddy", region: "cn" },
      { product: "trae", region: "cn" },
      { product: "trae", region: "global" },
      { product: "qoder", region: "cn" },
    ];

    for (const { product, region } of cases) {
      const scope = scopeOf(product, region);
      for (const entry of RELOCATION_ENTRIES) {
        const dest = relocateLegacySection(entry.legacy);
        expect(dest).toBe(entry.dest);
        const target = scopedRedirectTarget(scope, entry.dest, "?foo=1", "#x");
        // 作用域、目的地、query、hash 全部保留。
        expect(target).toBe(`/s/${scope}/${entry.dest}?foo=1#x`);
      }

      // backup：留在设置页（不重定向）；未知 section 同理 fail-closed 留本页。
      expect(relocateLegacySection("backup")).toBe("settings");
      expect(relocateLegacySection("nonexistent")).toBeNull();

      // 无 query / hash 时目标不残留空串。
      expect(scopedRedirectTarget(scope, "accounts", "", "")).toBe(`/s/${scope}/accounts`);
    }
  });

  it("映射表与去向说明条目只引用有效目的地", () => {
    const all = Object.values(LEGACY_SECTION_RELOCATION);
    for (const dest of all) expect(DESTINATIONS).toContain(dest);
    for (const entry of RELOCATION_ENTRIES) {
      expect(DESTINATIONS).toContain(entry.dest);
      expect(entry.legacy).toBeTruthy();
    }
  });
});
