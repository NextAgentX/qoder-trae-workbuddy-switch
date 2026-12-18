/**
 * WorkBuddy 平台功能插件（平台插件试点）。
 *
 * 原散落在共享设置页（10 分区）里的 WorkBuddy 专属功能，按目的地收回本插件：
 * - 自动化：计划任务、签到与积分（自动签到 / 自动旅行 / 自动轮换）、通知中心；
 * - 配置与接入：账号库与切换行为、客户端检测 / 会话监听、CodeBuddy CLI 接入方式；
 * - 隐私与安全：权限与诊断、日志与凭据健康、缓存清理；
 * - 扩展：插件管理。
 *
 * 与 `platforms/workbuddy/manifest.json` 的 `features[]` 对齐；测试会校验
 * 「ready 功能 ↔ 实际分区」的双向覆盖，防止再出现有声明无入口的悬空功能。
 */

import type { PlatformFeaturePlugin } from "@/lib/platforms/feature-plugin";

import {
  WorkBuddyAccountSection,
  WorkBuddyCheckinSection,
  WorkBuddyCliSection,
  WorkBuddyClientSection,
  WorkBuddyDiagnosticsSection,
  WorkBuddyLogsSection,
  WorkBuddyNotificationsSection,
  WorkBuddyPluginsSection,
  WorkBuddyScheduleSection,
  WorkBuddyStorageSection,
} from "./sections";

export const workbuddyPlatformPlugin: PlatformFeaturePlugin = {
  product: "workbuddy",
  destinations: {
    automation: [
      {
        id: "schedule",
        labelKey: "settings.subnav.schedule",
        component: WorkBuddyScheduleSection,
        legacySections: ["schedule"],
      },
      {
        id: "checkin",
        labelKey: "settings.subnav.checkin",
        component: WorkBuddyCheckinSection,
      },
      {
        id: "notifications",
        labelKey: "settings.notify.title",
        component: WorkBuddyNotificationsSection,
      },
    ],
    config: [
      {
        id: "account",
        labelKey: "settings.subnav.account",
        component: WorkBuddyAccountSection,
      },
      {
        id: "client",
        labelKey: "settings.subnav.client",
        component: WorkBuddyClientSection,
        legacySections: ["client"],
      },
      {
        id: "cli",
        labelKey: "settings.subnav.cli",
        component: WorkBuddyCliSection,
        legacySections: ["cli"],
      },
    ],
    trust: [
      {
        id: "diagnostics",
        labelKey: "settings.subnav.diagnostics",
        component: WorkBuddyDiagnosticsSection,
        legacySections: ["diagnostics"],
      },
      {
        id: "logs",
        labelKey: "settings.subnav.logs",
        component: WorkBuddyLogsSection,
        legacySections: ["logs"],
      },
      {
        id: "storage",
        labelKey: "cache.title",
        component: WorkBuddyStorageSection,
      },
    ],
    plugins: [
      {
        id: "plugins",
        labelKey: "settings.subnav.plugins",
        component: WorkBuddyPluginsSection,
        legacySections: ["plugins"],
      },
    ],
  },
};