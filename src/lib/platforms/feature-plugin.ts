/**
 * 平台功能插件契约（平台插件 = 声明 + 适配 + 功能面）。
 *
 * 与既有 `platforms/<id>/manifest.json`（平台身份 / 作用域 / 能力 / 兼容区间）配合：
 * manifest 的 `features` 声明该平台「有哪些功能、归属哪个目的地与分区」，
 * 前端平台插件负责把这些分区挂到真正的组件上。壳层只通过
 * `PlatformDestinationPage` 渲染插件贡献，不再写 `product === "..."` 分支。
 *
 * 边界（与第二期·上 §1.4 一致）：
 * - 插件拥有平台功能面与 UI 贡献；
 * - 账号库、凭据保险箱、切号事务、审计、网关内核、UI 壳层仍归内核；
 * - 插件组件只能经宿主 API 读写，不直接碰凭据或数据目录。
 */

import type { ComponentType } from "react";

import type { AgentFeatureId, AgentPlugin } from "@/v4/features/plugins/agent-plugins";
import type { TranslationKey } from "@/locales/zh";
import type { Destination, Product } from "./registry";

/** 支持平台功能插件贡献的目的地（IR-1 新增的五个目的地）。 */
export type PlatformPluginDestination = Extract<
  Destination,
  "routing" | "config" | "automation" | "plugins" | "trust"
>;

/** 一个目的地下的功能分区（如自动化下的「计划任务 / 签到与积分 / 通知中心」）。 */
export interface PlatformFeatureSection {
  /** 分区稳定标识，与 manifest `features[].section` 对齐。 */
  readonly id: string;
  readonly labelKey: TranslationKey;
  readonly component: ComponentType;
  /** 旧 `?section=` 别名（用于兼容旧深链，按需声明）。 */
  readonly legacySections?: readonly string[];
}

/** 单个平台插件：只声明该平台拥有的目的地分区。 */
export interface PlatformFeaturePlugin {
  readonly product: Product;
  readonly destinations: Partial<
    Record<PlatformPluginDestination, readonly PlatformFeatureSection[]>
  >;
}

/** manifest `features[]` 的声明形状（与 `platforms/schema.json` 对齐）。 */
export interface PlatformManifestFeature {
  readonly id: string;
  readonly destination: PlatformPluginDestination;
  readonly section: string;
  readonly status: "ready" | "planned";
  readonly legacySections?: readonly string[];
}

/** 读取某平台在指定目的地下的贡献分区（无贡献时返回空数组）。 */
export function sectionsForDestination(
  plugin: PlatformFeaturePlugin | undefined,
  destination: Destination,
): readonly PlatformFeatureSection[] {
  if (!plugin) return [];
  return plugin.destinations[destination as PlatformPluginDestination] ?? [];
}

/**
 * 目的地 → Agent 功能集 id（与 `agent-plugins.ts` 的 `features[]` 对齐）。
 *
 * - 配置与接入 → `config`；自动化 → `automation`；隐私与安全 → `privacy`。
 * 其余目的地（路由 / 扩展）当前没有对应的 Agent 功能集，返回 `null`。
 */
const DESTINATION_FEATURE: Partial<Record<PlatformPluginDestination, AgentFeatureId>> = {
  config: "config",
  automation: "automation",
  trust: "privacy",
};

/**
 * 按目的地派生「应出现在选择器里」的 Agent 插件（纯函数，便于单测）。
 *
 * 判据：插件声明了该目的地对应的功能集，且未被插件开关关闭（缺省视为启用）。
 * 不再硬编码 WorkBuddy / Trae / Qoder 三个；新增 automation-capable 的插件会自动出现。
 */
export function agentsForDestination(
  agents: readonly AgentPlugin[],
  enabled: Readonly<Record<string, boolean>>,
  destination: PlatformPluginDestination,
): AgentPlugin[] {
  const feature = DESTINATION_FEATURE[destination];
  if (!feature) return [];
  return agents.filter((agent) => enabled[agent.id] !== false && agent.features.includes(feature));
}

/** 按 URL `?section=` 解析分区；未知 / 缺失 fail-closed 回第一项。 */
export function resolveActiveSection(
  sections: readonly PlatformFeatureSection[],
  requested: string | null | undefined,
): PlatformFeatureSection | undefined {
  if (sections.length === 0) return undefined;
  if (requested) {
    const hit = sections.find(
      (section) =>
        section.id === requested || section.legacySections?.includes(requested) === true,
    );
    if (hit) return hit;
  }
  return sections[0];
}