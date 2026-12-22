/**
 * RealPages 已按页面拆分到 ./real/ 目录（R1 重构 · 纯搬移，行为不变）。
 * 本文件保留为 re-export barrel：对外导入路径 `../RealPages` 与全部导出名保持不变。
 *  - RealConfigPage      → ./real/RealConfigPage
 *  - RealAutomationPage  → ./real/RealAutomationPage
 *  - RealTrustPage       → ./real/RealTrustPage
 *  - RealPluginsPage     → ./real/RealPluginsPage
 *  - RealSettingsPage    → ./real/RealSettingsPage
 *  - RealRoutingPage     → ./real/RealRoutingPage
 */
export { RealConfigPage } from "./real/RealConfigPage";
export { RealAutomationPage } from "./real/RealAutomationPage";
export { RealTrustPage } from "./real/RealTrustPage";
export { RealPluginsPage } from "./real/RealPluginsPage";
export { RealSettingsPage } from "./real/RealSettingsPage";
export { RealRoutingPage } from "./real/RealRoutingPage";
