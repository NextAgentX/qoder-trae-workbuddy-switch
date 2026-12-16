import { describe, expect, it } from "vitest";

import { readFileSync, readdirSync } from "node:fs";
import path from "node:path";

import { PLATFORM_DESCRIPTORS, PLATFORM_SLUG } from "@/lib/platforms/registry";

/**
 * E1 影子双读期的前端对拍回归：`platforms/<id>/manifest.json` 必须与
 * `registry.ts` 既有描述符逐字对齐（regions / capabilities / slug）。
 *
 * 与 Rust 侧 `platform_manifest.rs` 的 `builtin_manifests_match_product_spec_table`
 * 同一判据：旧表保留一轮，manifest 作对照源；对拍全绿后下一轮才删旧表。
 */

const ROOT = process.cwd();
const PLATFORMS_DIR = path.join(ROOT, "platforms");

/** 与后端 `backup.rs::CREDENTIAL_KEYS` 同源；清单原文 0 命中（凭据红线）。 */
const CREDENTIAL_KEYS = [
  "access_token",
  "refresh_token",
  "accessToken",
  "refreshToken",
  "$wbEncrypted",
  "jwt",
];

const FROZEN_CORE_SCOPES = [
  "wb-cn",
  "wb-global",
  "trae-cn",
  "trae-global",
  "qoder-cn",
  "qoder-global",
];

interface ManifestCompat {
  versions: { min: string | null; max: string | null };
  fingerprints: string[];
  refreshWindow: { kind: "preset" | "sliding"; minutes: number | null };
}

interface PlatformManifest {
  id: string;
  displayName: string;
  slug?: string;
  scopes: string[];
  regions: Array<"cn" | "global">;
  capabilities: string[];
  compat: ManifestCompat;
  riskLevel: "low" | "medium" | "high";
  level: "official" | "community" | "experimental";
}

function loadManifest(id: string): { raw: string; manifest: PlatformManifest } {
  const raw = readFileSync(path.join(PLATFORMS_DIR, id, "manifest.json"), "utf8");
  return { raw, manifest: JSON.parse(raw) as PlatformManifest };
}

const manifestIds = readdirSync(PLATFORMS_DIR, { withFileTypes: true })
  .filter((d) => d.isDirectory())
  .map((d) => d.name);

describe("platform manifests 与 registry.ts 对拍", () => {
  it("registry.ts 声明的 6 个平台在 manifest 中都存在", () => {
    for (const product of Object.keys(PLATFORM_DESCRIPTORS)) {
      expect(manifestIds, `缺 platforms/${product}/manifest.json`).toContain(product);
    }
  });

  it("regions / capabilities / slug 与既有描述符逐字对齐", () => {
    for (const [product, descriptor] of Object.entries(PLATFORM_DESCRIPTORS)) {
      const { manifest } = loadManifest(product);
      expect([...manifest.regions].sort()).toEqual([...descriptor.regions].sort());
      expect([...manifest.capabilities].sort()).toEqual([...descriptor.capabilities].sort());
      expect(manifest.slug).toEqual(PLATFORM_SLUG[product as keyof typeof PLATFORM_SLUG]);
    }
  });

  it("compat 段三要素齐全（versions / fingerprints / refreshWindow）", () => {
    for (const id of manifestIds) {
      const { manifest } = loadManifest(id);
      expect(manifest.compat.versions, `${id} compat.versions`).toBeDefined();
      expect(Array.isArray(manifest.compat.fingerprints), `${id} compat.fingerprints`).toBe(true);
      expect(manifest.compat.refreshWindow.kind, `${id} refreshWindow.kind`).toBeTruthy();
    }
  });

  it("既有 6 个核心作用域 id 冻结不变", () => {
    const builtin = ["workbuddy", "trae", "qoder"].flatMap(
      (id) => loadManifest(id).manifest.scopes,
    );
    expect(builtin).toEqual(FROZEN_CORE_SCOPES);
  });

  it("manifest 原文对凭据键集 0 命中", () => {
    for (const id of manifestIds) {
      const { raw } = loadManifest(id);
      for (const key of CREDENTIAL_KEYS) {
        expect(raw, `${id} manifest 不应包含凭据键 ${key}`).not.toContain(key);
      }
    }
  });
});
