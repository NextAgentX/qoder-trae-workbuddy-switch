// 配置与接入中心（W7）前端 API 包装层。
//
// 只登记本工作流拥有的 MCP / Skill / 插件命令；不改动 src/lib/api.ts barrel。
// 复用既有 Tauri 命令名（后端 core 已实现），新命令（delete_skill / probe_mcp_server）
// 的宿主登记见交接报告 HOTSPOT_EDITS。

import { call, regionArg } from "./client";
import type {
  McpApplyResult,
  McpRestoreResult,
  McpServer,
  McpServersView,
  McpSyncPlan,
  McpTargetStatus,
} from "./gateway";
import type {
  PlatformManifestView,
  PluginCatalog,
  PluginStateView,
  Region,
  SkillCopyReport,
  SkillImportResult,
  SkillListResponse,
  SkillToggleResult,
} from "../types";

// ---------------------------------------------------------------------------
// MCP 服务器中心
// ---------------------------------------------------------------------------

/** 一次连接探测的结论（core `mcp::McpProbeResult`，camelCase）。 */
export interface McpProbeResult {
  id: string;
  name: string;
  transport: string;
  /** TCP 可连 / 命令可解析 ⇒ true；配置非法或不可达 ⇒ false。 */
  reachable: boolean;
  /** http/sse 为 host:port；stdio 为解析到的可执行路径（未解析时为命令原文）。 */
  target: string;
  detail: string;
  checkedAt: string;
}

export interface McpSaveResponse {
  ok: boolean;
  server: McpServer;
  servers: McpServer[];
  targets: McpTargetStatus[];
}

export interface McpSyncResponse {
  ok: boolean;
  servers: McpServer[];
  targets: McpTargetStatus[];
}

/** 本地 MCP 库 + 三个目标客户端的接线状态。 */
export function listMcpServers(): Promise<McpServersView> {
  return call("get_mcp_servers");
}

/** 新建或更新一个 MCP 服务器。 */
export function saveMcpServer(server: McpServer): Promise<McpSaveResponse> {
  return call("save_mcp_server", { server });
}

/** 删除本地 MCP 服务器（不自动改动已同步的目标客户端配置）。 */
export function deleteMcpServer(id: string): Promise<McpSyncResponse> {
  return call("delete_mcp_server", { id });
}

/** 只读预检：返回将新增 / 更新 / 移除 / 不变的托管条目。 */
export function planMcpSync(target: string, serverIds: string[]): Promise<{ plan: McpSyncPlan }> {
  return call("plan_mcp_sync", { target, serverIds });
}

/** 对账式写入目标客户端（先备份、回读校验、失败回滚）。 */
export function applyMcpSync(target: string, serverIds: string[]): Promise<{ ok: boolean; result: McpApplyResult }> {
  return call("apply_mcp_sync", { target, serverIds });
}

/** 剔除本工具托管块，还原到接入前状态。 */
export function restoreMcpSync(target: string): Promise<{ ok: boolean; result: McpRestoreResult }> {
  return call("restore_mcp_sync", { target });
}

/** 连接探测（配置校验 + TCP 可达性；不做 MCP initialize 握手）。 */
export function probeMcpServer(server: McpServer): Promise<McpProbeResult> {
  return call("probe_mcp_server", { server });
}

// ---------------------------------------------------------------------------
// Skill 管理
// ---------------------------------------------------------------------------

/** 删除 / 卸载一个 skill 的结果（core `skill::SkillDeleteResult`，camelCase）。 */
export interface SkillDeleteResult {
  region: string;
  dirName: string;
  /** 目录已从用户级 skills 目录移除。 */
  removed: boolean;
  /** 删除前整目录快照路径；备份失败时为 null。 */
  backup: string | null;
}

/** 列出该 region 用户级 skills 目录下的 skill 清单。 */
export function listSkills(region?: Region): Promise<SkillListResponse> {
  return call("list_skills", region ? { region } : undefined);
}

/** 启停一个 skill（行级改写 SKILL.md frontmatter，幂等）。 */
export function setSkillEnabled(
  region: Region | undefined,
  dirName: string,
  enabled: boolean,
): Promise<SkillToggleResult> {
  return call("set_skill_enabled", { ...regionArg(region), dirName, enabled });
}

/** 跨 region「合并补齐」搬迁（冲突保留目标侧）。两个 region 都必须显式给出。 */
export function copySkillsCross(sourceRegion: Region, targetRegion: Region): Promise<SkillCopyReport> {
  return call("copy_skills_cross", { sourceRegion, targetRegion });
}

/** 从本地目录或 zip 导入一个 skill（同名冲突保留目标侧）。 */
export function importSkill(region: Region | undefined, sourcePath: string): Promise<SkillImportResult> {
  return call("import_skill", { ...regionArg(region), sourcePath });
}

/** 删除 / 卸载一个 skill（先整目录快照到备份区）。 */
export function deleteSkill(region: Region | undefined, dirName: string): Promise<SkillDeleteResult> {
  return call("delete_skill", { ...regionArg(region), dirName });
}

/** 在系统文件管理器中打开该 region 的 skills 目录（不存在时先创建）。 */
export function openSkillsDir(region?: Region): Promise<{ ok: boolean; region: string; dir: string }> {
  return call("open_skills_dir", region ? { region } : undefined);
}

// ---------------------------------------------------------------------------
// 插件目录
// ---------------------------------------------------------------------------

/** 插件目录（内置 + 外部扫描），逐条带运行期裁决与状态。 */
export function listPlugins(): Promise<PluginCatalog> {
  return call("list_plugins");
}

/** 受控写：显式启用 / 停用某个插件（外部插件必须在此显式启用）。 */
export function setPluginEnabled(id: string, enabled: boolean): Promise<PluginStateView> {
  return call("set_plugin_enabled", { id, enabled });
}

/** 受控写：设置插件排序；未知 id 由后端归一化丢弃。 */
export function setPluginOrder(ids: string[]): Promise<PluginStateView> {
  return call("set_plugin_order", { ids });
}

/** 全部内置平台 manifest（叠加本地覆写）。 */
export function listPlatformManifests(): Promise<PlatformManifestView[]> {
  return call("list_platform_manifests");
}
