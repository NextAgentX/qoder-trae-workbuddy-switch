/**
 * WorkBuddy 侧「设置」页。
 *
 * IR-1 M-10：设置页已精简为应用级 4 组（外观 / 启动与更新 / 去向说明 / 备份与关于），
 * 三平台共用 `AppLevelSettingsPage`；旧 10 个产品设置分区不再在本页渲染，
 * 旧深链 `?section=<old>` 在共享页内按映射表重定向。详见
 * `src/components/settings/app-level-settings.tsx` 与 `src/lib/settings-relocation.ts`。
 */

import { AppLevelSettingsPage } from "@/components/settings/app-level-settings";
import { useScope } from "@/lib/use-scope";

export default function SettingsPage() {
  /* 本页是 WorkBuddy 侧设置：平台固定 workbuddy，区域（国内版 / 国际版）由作用域承载。 */
  const [region] = useScope("workbuddy");
  return <AppLevelSettingsPage product="workbuddy" region={region} />;
}
