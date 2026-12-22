/**
 * 平台功能插件注册表（前端）。
 *
 * 只登记已迁移的平台插件；尚未迁移的平台返回 `undefined`，
 * 由 `PlatformDestinationPage` 回落到原占位页（不伪造功能）。
 */

import type { Product } from "@/lib/platforms/registry";
import type { PlatformFeaturePlugin } from "@/lib/platforms/feature-plugin";

import { doubaoPlatformPlugin } from "./doubao";
import { qoderPlatformPlugin } from "./qoder";
import { traePlatformPlugin } from "./trae";
import { workbuddyPlatformPlugin } from "./workbuddy";

const PLATFORM_FEATURE_PLUGINS: Partial<Record<Product, PlatformFeaturePlugin>> = {
  workbuddy: workbuddyPlatformPlugin,
  qoder: qoderPlatformPlugin,
  trae: traePlatformPlugin,
  doubao: doubaoPlatformPlugin,
};

export function getPlatformFeaturePlugin(product: Product): PlatformFeaturePlugin | undefined {
  return PLATFORM_FEATURE_PLUGINS[product];
}

export const PLATFORM_FEATURE_PLUGIN_LIST: readonly PlatformFeaturePlugin[] = [
  workbuddyPlatformPlugin,
  qoderPlatformPlugin,
  traePlatformPlugin,
  doubaoPlatformPlugin,
];