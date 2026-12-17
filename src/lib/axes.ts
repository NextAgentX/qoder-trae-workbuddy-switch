/**
 * 三轴模型（交互重设计 2026-12 §3.1）—— 纯逻辑 + 抽屉开关状态。
 *
 * ## 三轴
 *
 * | 轴 | 目的地 | 回答的问题 | 不动什么 |
 * |:---|:---|:---|:---|
 * | 数据轴 | 账号空间 | 你在看哪一组账号？ | 不改配置与路由 |
 * | 配置轴 | 工作区 | 配置与规则作用于哪个工作区？ | 不动账号数据 |
 * | 能力轴 | 扩展 | 哪些扩展与自动化被允许？ | 不混进账号或配置 |
 *
 * 本模块只承载**文案结构与抽屉开关**；运行时 `cwdPrefix` / overlay 解析不依赖这里的顶栏状态
 * （工作区 Profile 实际解析属 IR-3）。
 */
import { useSyncExternalStore } from "react";

import type { TranslationKey } from "@/locales/zh";

/** 一条轴规则（短句）。 */
export interface AxisRule {
  /** 文案键。 */
  labelKey: TranslationKey;
}

/** 一张轴卡。 */
export interface AxisCard {
  /** 稳定标识（测试 / 样式定位用）。 */
  id: "data" | "config" | "capability";
  /** 标题文案键（如「数据轴 · 账号空间」）。 */
  titleKey: TranslationKey;
  /** 该轴回答的问题文案键。 */
  questionKey: TranslationKey;
  /** 三条规则（§3.1 每张轴卡：回答的问题 + 3 条规则 + 位置）。 */
  rules: readonly AxisRule[];
  /** 位置说明文案键。 */
  locationKey: TranslationKey;
}

/** 三轴卡（顺序即抽屉内展示顺序）。 */
export const AXES: readonly AxisCard[] = [
  {
    id: "data",
    titleKey: "axes.data.title",
    questionKey: "axes.data.question",
    rules: [
      { labelKey: "axes.data.rule.1" },
      { labelKey: "axes.data.rule.2" },
      { labelKey: "axes.data.rule.3" },
    ],
    locationKey: "axes.data.location",
  },
  {
    id: "config",
    titleKey: "axes.config.title",
    questionKey: "axes.config.question",
    rules: [
      { labelKey: "axes.config.rule.1" },
      { labelKey: "axes.config.rule.2" },
      { labelKey: "axes.config.rule.3" },
    ],
    locationKey: "axes.config.location",
  },
  {
    id: "capability",
    titleKey: "axes.cap.title",
    questionKey: "axes.cap.question",
    rules: [
      { labelKey: "axes.cap.rule.1" },
      { labelKey: "axes.cap.rule.2" },
      { labelKey: "axes.cap.rule.3" },
    ],
    locationKey: "axes.cap.location",
  },
];

/** 抽屉底部两栏对照：「不是插件」vs「才是插件」（§3.1）。 */
export interface AxisComparison {
  titleKey: TranslationKey;
  items: readonly TranslationKey[];
}

/** 左栏：不属于插件的东西。 */
export const AXES_NOT_PLUGINS: AxisComparison = {
  titleKey: "axes.notPlugins.title",
  items: ["axes.notPlugins.item.1", "axes.notPlugins.item.2", "axes.notPlugins.item.3"],
};

/** 右栏：才是插件的东西。 */
export const AXES_IS_PLUGINS: AxisComparison = {
  titleKey: "axes.isPlugins.title",
  items: ["axes.isPlugins.item.1", "axes.isPlugins.item.2", "axes.isPlugins.item.3"],
};

/* ── 抽屉开关状态（模块内单例，与 `lib/i18n.ts` 同一模式）────────────────────── */

let open = false;
const listeners = new Set<() => void>();

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function emit(): void {
  for (const listener of listeners) listener();
}

/** 打开三轴说明抽屉（顶栏菜单 / 概览页头 / ⌘K 共用）。 */
export function openAxesDrawer(): void {
  if (open) return;
  open = true;
  emit();
}

/** 关闭三轴说明抽屉。 */
export function closeAxesDrawer(): void {
  if (!open) return;
  open = false;
  emit();
}

/** 非 hook 读取当前开合（监听器回调 / 单测用）。 */
export function isAxesDrawerOpen(): boolean {
  return open;
}

/** 订阅抽屉开合状态；渲染期不要直接读模块变量。 */
export function useAxesDrawerOpen(): boolean {
  return useSyncExternalStore(subscribe, () => open, () => open);
}
