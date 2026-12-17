/**
 * Qoder 侧「设置」页。
 *
 * IR-1 M-10：与 WorkBuddy / Trae 共用 `AppLevelSettingsPage`（应用级 4 组 + 去向说明 +
 * 备份与关于）；旧产品设置分区不再渲染，旧深链在共享页内按映射表重定向。
 */

import { AppLevelSettingsPage } from "@/components/settings/app-level-settings";
import { useScope } from "@/lib/use-scope";

export default function QoderSettingsPage() {
  const [region] = useScope("qoder");
  return <AppLevelSettingsPage product="qoder" region={region} />;
}
