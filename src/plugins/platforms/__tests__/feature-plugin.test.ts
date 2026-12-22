import { describe, expect, it } from "vitest";

import workbuddyManifest from "../../../../platforms/workbuddy/manifest.json";
import traeManifest from "../../../../platforms/trae/manifest.json";
import qoderManifest from "../../../../platforms/qoder/manifest.json";
import doubaoManifest from "../../../../platforms/doubao/manifest.json";
import loomyManifest from "../../../../platforms/loomy/manifest.json";
import raccoonManifest from "../../../../platforms/raccoon/manifest.json";
import {
  sectionsForDestination,
  type PlatformManifestFeature,
  type PlatformPluginDestination,
} from "@/lib/platforms/feature-plugin";
import type { Product } from "@/lib/platforms/registry";

import { getPlatformFeaturePlugin, PLATFORM_FEATURE_PLUGIN_LIST } from "../index";

interface ManifestShape {
  readonly id: Product;
  readonly features?: readonly PlatformManifestFeature[];
}

const MANIFESTS: readonly ManifestShape[] = [
  workbuddyManifest as unknown as ManifestShape,
  traeManifest as unknown as ManifestShape,
  qoderManifest as unknown as ManifestShape,
  doubaoManifest as unknown as ManifestShape,
  loomyManifest as unknown as ManifestShape,
  raccoonManifest as unknown as ManifestShape,
];

const PLUGIN_DESTINATIONS: readonly PlatformPluginDestination[] = [
  "routing",
  "config",
  "automation",
  "plugins",
  "trust",
];

describe("平台功能插件（manifest features ↔ 前端贡献）", () => {
  it("每个 ready 功能在对应目的地都有插件分区", () => {
    for (const manifest of MANIFESTS) {
      const plugin = getPlatformFeaturePlugin(manifest.id);
      const ready = (manifest.features ?? []).filter((feature) => feature.status === "ready");
      for (const feature of ready) {
        const sections = sectionsForDestination(plugin, feature.destination);
        expect(
          sections.some((section) => section.id === feature.section),
          `${manifest.id} 的 ready 功能 ${feature.id} 缺少 ${feature.destination}/${feature.section} 分区`,
        ).toBe(true);
      }
    }
  });

  it("每个插件分区至少被 manifest 的一个 ready 功能引用（无孤儿分区）", () => {
    for (const plugin of PLATFORM_FEATURE_PLUGIN_LIST) {
      const manifest = MANIFESTS.find((item) => item.id === plugin.product);
      const ready = (manifest?.features ?? []).filter((feature) => feature.status === "ready");
      for (const destination of PLUGIN_DESTINATIONS) {
        const sections = sectionsForDestination(plugin, destination);
        for (const section of sections) {
          expect(
            ready.some(
              (feature) =>
                feature.destination === destination && feature.section === section.id,
            ),
            `${plugin.product} 的插件分区 ${destination}/${section.id} 没有 manifest ready 功能声明`,
          ).toBe(true);
        }
      }
    }
  });

  it("manifest 功能 id 在同一平台内唯一", () => {
    for (const manifest of MANIFESTS) {
      const ids = (manifest.features ?? []).map((feature) => feature.id);
      expect(new Set(ids).size, `${manifest.id} 的 features.id 有重复`).toBe(ids.length);
    }
  });

  it("WorkBuddy 试点把 main 里被裁掉的功能全部标记为 ready", () => {
    const ids = new Set(
      (workbuddyManifest as unknown as ManifestShape).features
        ?.filter((feature) => feature.status === "ready")
        .map((feature) => feature.id),
    );
    for (const id of [
      "schedule-tasks",
      "auto-checkin-config",
      "auto-travel",
      "auto-rotate",
      "notification-channels",
      "account-library",
      "switch-behavior",
      "client-detect",
      "agent-watch",
      "cli-access-mode",
      "permission-check",
      "diagnostic-package",
      "doctor-report",
      "credential-health",
      "runtime-logs",
      "cache-cleanup",
      "plugin-management",
    ]) {
      expect(ids.has(id), `WorkBuddy 插件缺功能声明：${id}`).toBe(true);
    }
  });

  it("已迁移平台都有插件；未迁移的平台保持诚实空态（不伪造贡献）", () => {
    expect(getPlatformFeaturePlugin("workbuddy")).toBeDefined();
    expect(getPlatformFeaturePlugin("qoder")).toBeDefined();
    expect(getPlatformFeaturePlugin("trae")).toBeDefined();
    expect(getPlatformFeaturePlugin("doubao")).toBeDefined();
    expect(getPlatformFeaturePlugin("loomy")).toBeUndefined();
    expect(getPlatformFeaturePlugin("raccoon")).toBeUndefined();
  });
});