/**
 * IR-1 三轴模型数据回归：3 张轴卡（问题 + 3 条规则 + 位置）、底部两栏对照、抽屉开关状态。
 */
import { describe, expect, it } from "vitest";

import {
  AXES,
  AXES_IS_PLUGINS,
  AXES_NOT_PLUGINS,
  closeAxesDrawer,
  isAxesDrawerOpen,
  openAxesDrawer,
} from "@/lib/axes";

describe("三轴说明抽屉数据", () => {
  it("三张轴卡：数据 / 配置 / 能力，各带问题、三条规则与位置", () => {
    expect(AXES.map((axis) => axis.id)).toEqual(["data", "config", "capability"]);
    for (const axis of AXES) {
      expect(axis.titleKey).toBeTruthy();
      expect(axis.questionKey).toBeTruthy();
      expect(axis.locationKey).toBeTruthy();
      expect(axis.rules).toHaveLength(3);
      for (const rule of axis.rules) expect(rule.labelKey).toBeTruthy();
    }
  });

  it("底部两栏对照各三条：不是插件 / 才是插件", () => {
    expect(AXES_NOT_PLUGINS.items).toHaveLength(3);
    expect(AXES_IS_PLUGINS.items).toHaveLength(3);
    expect(AXES_NOT_PLUGINS.titleKey).toBeTruthy();
    expect(AXES_IS_PLUGINS.titleKey).toBeTruthy();
  });

  it("抽屉开关：默认关闭，打开 / 关闭状态一致", () => {
    expect(isAxesDrawerOpen()).toBe(false);
    openAxesDrawer();
    expect(isAxesDrawerOpen()).toBe(true);
    closeAxesDrawer();
    expect(isAxesDrawerOpen()).toBe(false);
  });
});
