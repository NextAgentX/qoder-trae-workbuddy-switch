// P6 · i18n 按需语言包：中文静态默认、英文只在选中时动态加载。
import { describe, expect, it } from "vitest";

import {
  applyBackendLocale,
  currentLocale,
  preloadLocale,
  setLocale,
  t,
  translate,
} from "@/lib/i18n";

const KEY = "shared.demo.unavailable";
const ZH = "演示模式下不可操作";
const EN = "Not available in demo mode";

describe("i18n 英文包按需加载", () => {
  it("未加载英文包时回落中文（不抛错、不显示键名）", () => {
    expect(t(KEY)).toBe(ZH);
    // 即便显式请求英文，词典未加载时也回落中文兜底词表。
    expect(translate("en", KEY)).toBe(ZH);
  });

  it(
    "preloadLocale('en') 后英文文案生效；zh 预加载是零等待 no-op",
    async () => {
      await preloadLocale("zh");
      expect(t(KEY)).toBe(ZH);

      await preloadLocale("en");
      expect(translate("en", KEY)).toBe(EN);

      // 运行期切换：先切 locale（立即响应），随后词典已就绪。
      setLocale("en");
      expect(currentLocale()).toBe("en");
      expect(t(KEY)).toBe(EN);

      setLocale("zh");
      expect(t(KEY)).toBe(ZH);
    },
    // 英文包（en.ts 组合全部域）动态 import 在 250 个测试文件并行时可能超过默认 5s
    // 单测超时（transform 争抢 CPU）；这是测试环境抖动而非功能回归，给足超时。
    30_000,
  );

  it(
    "setLocale('en') 会自动触发加载，完成后当前语言文案即为英文",
    async () => {
      // 先确保回到中文；上一用例已加载过英文包也没关系（幂等）。
      setLocale("zh");
      setLocale("en");
      await preloadLocale("en");
      expect(t(KEY)).toBe(EN);
      setLocale("zh");
    },
    30_000,
  );

  it("applyBackendLocale：后端显式 zh/en 才校正，空串与非法值不动当前语言", async () => {
    // 空串 = 未设置（老用户 / 从未切换过语言）⇒ 不动当前语言
    setLocale("en");
    expect(applyBackendLocale("")).toBe(false);
    expect(currentLocale()).toBe("en");

    // 非法值 / 缺字段同样不动
    expect(applyBackendLocale("fr")).toBe(false);
    expect(applyBackendLocale(undefined)).toBe(false);
    expect(applyBackendLocale(null)).toBe(false);
    expect(currentLocale()).toBe("en");

    // 后端明确为 zh ⇒ 校正回中文（setLocale 同时尝试写回 localStorage，无存储环境自动忽略）
    expect(applyBackendLocale("zh")).toBe(true);
    expect(currentLocale()).toBe("zh");

    // 已是目标语言 ⇒ 不重复切换
    expect(applyBackendLocale("zh")).toBe(false);

    // 后端明确为 en ⇒ 校正为英文（英文包此前已加载，文案立即生效）
    expect(applyBackendLocale("en")).toBe(true);
    expect(currentLocale()).toBe("en");
    expect(t(KEY)).toBe(EN);

    // 复位，避免影响其它用例
    setLocale("zh");
  });
});
