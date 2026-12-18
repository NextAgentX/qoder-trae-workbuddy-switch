/**
 * Trae 平台功能插件。
 *
 * 把旧 Trae 设置页里被 IR-1 裁掉的功能收回到 Trae 插件：
 * - 配置与接入：登录态快照与官方站点入口、客户端检测与路径、端口与网络代理；
 * - 自动化：自动签到排程、JWT 自动续期排程、签到策略；
 * - 权限与诊断：设备标识重置、平台能力矩阵、日志保留与运行日志；
 * - 扩展：插件管理。
 *
 * 与 `platforms/trae/manifest.json` 的 `features[]` 对齐。
 */

import type { PlatformFeaturePlugin } from "@/lib/platforms/feature-plugin";

import {
  TraeCheckinPolicySection,
  TraeClientSection,
  TraeDiagnosticsSection,
  TraeLogsSection,
  TraeNetworkSection,
  TraePluginsSection,
  TraeProfilesSection,
  TraeScheduleSection,
} from "./sections";

export const traePlatformPlugin: PlatformFeaturePlugin = {
  product: "trae",
  destinations: {
    config: [
      {
        id: "account",
        labelKey: "settings.subnav.account",
        component: TraeProfilesSection,
        legacySections: ["account"],
      },
      {
        id: "client",
        labelKey: "settings.subnav.client",
        component: TraeClientSection,
        legacySections: ["client"],
      },
      {
        id: "network",
        labelKey: "settings.subnav.network",
        component: TraeNetworkSection,
        legacySections: ["network"],
      },
    ],
    automation: [
      {
        id: "schedule",
        labelKey: "settings.subnav.schedule",
        component: TraeScheduleSection,
        legacySections: ["schedule"],
      },
      {
        id: "checkin",
        labelKey: "settings.subnav.checkin",
        component: TraeCheckinPolicySection,
        legacySections: ["checkin"],
      },
    ],
    trust: [
      {
        id: "diagnostics",
        labelKey: "settings.subnav.diagnostics",
        component: TraeDiagnosticsSection,
        legacySections: ["diagnostics"],
      },
      {
        id: "logs",
        labelKey: "settings.subnav.logs",
        component: TraeLogsSection,
        legacySections: ["logs"],
      },
    ],
    plugins: [
      {
        id: "plugins",
        labelKey: "settings.subnav.plugins",
        component: TraePluginsSection,
        legacySections: ["plugins"],
      },
    ],
  },
};