/**
 * Qoder 平台功能插件。
 *
 * 把旧 Qoder 设置页里被 IR-1 裁掉的功能收回到 Qoder 插件：
 * - 自动化：自动签到排程 + 本地台账、令牌保活排程；
 * - 配置与接入：本地来源检测、CN / Global 分区出站代理；
 * - 扩展：插件管理。
 *
 * 与 `platforms/qoder/manifest.json` 的 `features[]` 对齐。
 */

import type { PlatformFeaturePlugin } from "@/lib/platforms/feature-plugin";

import {
  QoderAccountSection,
  QoderClientSection,
  QoderNetworkSection,
  QoderPluginsSection,
  QoderScheduleSection,
} from "./sections";

export const qoderPlatformPlugin: PlatformFeaturePlugin = {
  product: "qoder",
  destinations: {
    automation: [
      {
        id: "schedule",
        labelKey: "settings.subnav.schedule",
        component: QoderScheduleSection,
        legacySections: ["schedule"],
      },
    ],
    config: [
      {
        id: "account",
        labelKey: "settings.subnav.account",
        component: QoderAccountSection,
        legacySections: ["account"],
      },
      {
        id: "client",
        labelKey: "settings.subnav.client",
        component: QoderClientSection,
        legacySections: ["client"],
      },
      {
        id: "network",
        labelKey: "settings.subnav.network",
        component: QoderNetworkSection,
        legacySections: ["network"],
      },
    ],
    plugins: [
      {
        id: "plugins",
        labelKey: "settings.subnav.plugins",
        component: QoderPluginsSection,
        legacySections: ["plugins"],
      },
    ],
  },
};