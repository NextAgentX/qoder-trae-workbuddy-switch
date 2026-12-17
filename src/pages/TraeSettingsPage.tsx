/**
 * Trae 侧「设置」页。
 *
 * IR-1 M-10：与 WorkBuddy / Qoder 共用 `AppLevelSettingsPage`（应用级 4 组 + 去向说明 +
 * 备份与关于）；旧产品设置分区不再渲染，旧深链在共享页内按映射表重定向。
 * 区域（国内版 / 国际版）由 `useTraeVariant` 承载（路径作用域优先，回落 `?line=`）。
 */

import { AppLevelSettingsPage } from "@/components/settings/app-level-settings";
import { useTraeVariant } from "@/lib/use-trae-variant";

export default function TraeSettingsPage() {
  const [region] = useTraeVariant();
  return <AppLevelSettingsPage product="trae" region={region} />;
}
