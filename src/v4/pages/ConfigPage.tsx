/**
 * 配置与接入页（三.8 收口）：demo 与真实模式共用 <RealConfigPage/>。
 *
 * 旧 ConfigDemoPage 是 zustand 假数据 + 自建 tab 的演示版式；本轮改为统一渲染
 * ConfigProjectSection / ConfigWiringPanel / ConfigLibrarySection / ConfigPresetsSection
 * （均为真实模式共享面板，按 useV4Policies / api.* 数据源工作）。
 *
 * demo 模式下未被 screenshot-demo 承接的真实命令（agent_wiring_*、get_mcp_servers）
 * 由各面板内部的 isDemoMode() 守卫降级为诚实空态 / 禁用写操作：不发请求、不造假数据、不弹错误。
 * 冻结原型 docs/prototype/iteration-2026-12-v13.html 与 .tmp-v4-shots 基线 config.png 不受影响
 * （verify-iteration-2026-12-v13.cjs 仍 88/88）。
 */
import { RealConfigPage } from "../RealPages";
import { FusionConfigPanel } from "../features/fusion/config/FusionConfigPanel";
import "./v4-owned-pages.css";

export function ConfigPage() {
  return (
    <>
      <RealConfigPage />
      <FusionConfigPanel />
    </>
  );
}
