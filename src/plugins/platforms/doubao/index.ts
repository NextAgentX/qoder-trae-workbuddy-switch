/**
 * 豆包平台功能插件。
 *
 * 自动化分区：每日签到自动排程 + 账号签到状态 + 签到记录。
 * 豆包签到使用独立存储（external_doubao_checkin.json），不归内核 schedule_config.json；
 * 真实模式由 RealPlatformSections 渲染 DoubaoAutomationSection。
 *
 * 与 `platforms/doubao/manifest.json` 的 `features[]` 对齐。
 */

import type { PlatformFeaturePlugin } from "@/lib/platforms/feature-plugin";

import { DoubaoAutomationSection } from "./sections";

export const doubaoPlatformPlugin: PlatformFeaturePlugin = {
  product: "doubao",
  destinations: {
    automation: [
      {
        id: "schedule",
        labelKey: "settings.subnav.schedule",
        component: DoubaoAutomationSection,
        legacySections: ["schedule"],
      },
    ],
  },
};
