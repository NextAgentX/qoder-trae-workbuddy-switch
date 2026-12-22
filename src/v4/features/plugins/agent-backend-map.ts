// Agent 开关 ↔ 旧后端插件目录（listPlugins / setPluginEnabled）的纯映射逻辑。
// 无 React / 无运行时 api 依赖，便于 vitest 直接断言；hook 见 ./useAgentPluginBackendSync。
//
// 后端目录事实（crates/buddy-switch-core/src/modules/plugins.rs :: build_catalog）：
// 1) 内置条目编译期仅 1 条：id="minimax-code"（source="bundled"，level="experimental"，
//    出厂 enabled=false、trusted=false；manifest 注明登录 / 签到 / 额度 / 切号均不可用）；
// 2) 其余条目来自 <store_dir>/plugins/<id>/manifest.json 外部扫描（source="external"）。
// 后端不存在 platform-* / entry-* 内置 id 命名空间；FunctionPluginsTab.tsx 里的
// platform-workbuddy / entry-claude-code 等是纯前端展示常量，不是 listPlugins 条目，
// 不能作为开关映射目标（旧实现 `platform-${agent.id}` 前缀匹配因此永远落空，已移除）。
//
// 逐个对照 20 个 AGENT_PLUGINS 的结论：
// - 已映射（真实 API 读写）：mcode → minimax-code（显式别名，品牌名对应；语义 caveat 见下）；
// - 运行时同名自动映射：catalog 中若存在 entry.id === agent.id（用户自装外部插件）；
// - 仅本地（useAgentPluginStore localStorage 持久化）：其余 19 个。
//
// 语义注意：mcode 在 Agent 模型里是「接入 / 用量型」客户端（usage appType 无扫描器来源，
// 保持 null）；后端 minimax-code 是实验级「平台」占位插件（issue #269）。二者仅品牌名对应，
// 开关写的是插件启用覆写（plugin_state.json），不会控制用量扫描 / 网关绑定，也不改变 appType。

import type { PluginCatalog } from "@/lib/types/plugins";
import { AGENT_PLUGINS } from "./agent-plugins";

/** 显式别名：Agent 模型 id → 后端插件目录条目 id（仅在该条目真实存在时生效）。 */
export const AGENT_BACKEND_ALIASES: Record<string, string> = {
  mcode: "minimax-code",
};

/**
 * 解析某个 Agent 开关对应的真实后端插件 id：
 * 1. 显式别名命中且目录中存在该条目；
 * 2. 目录中存在与 Agent id 完全同名的条目（外部插件自装场景）；
 * 3. 否则 null（仅本地持久化）。
 */
export function resolveBackendPluginId(
  agentId: string,
  catalog: PluginCatalog | null,
): string | null {
  if (!catalog) return null;
  const alias = AGENT_BACKEND_ALIASES[agentId];
  if (alias && catalog.plugins.some((p) => p.id === alias)) return alias;
  if (catalog.plugins.some((p) => p.id === agentId)) return agentId;
  return null;
}

/** 取 Agent 对应的真实后端目录条目（无映射返回 null）。 */
export function backendEntryForAgent(
  agentId: string,
  catalog: PluginCatalog | null,
) {
  const backendId = resolveBackendPluginId(agentId, catalog);
  if (!backendId || !catalog) return null;
  return catalog.plugins.find((p) => p.id === backendId) ?? null;
}

/** 当前目录下能映射到真实后端条目的全部 Agent id（保持 AGENT_PLUGINS 顺序）。 */
export function mappedAgentIds(catalog: PluginCatalog | null): string[] {
  return AGENT_PLUGINS.map((a) => a.id).filter(
    (id) => resolveBackendPluginId(id, catalog) !== null,
  );
}
