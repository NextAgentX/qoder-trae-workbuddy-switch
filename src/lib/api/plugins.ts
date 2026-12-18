// WS-5：本文件由 src/lib/api.ts 按域机械拆分（plugins）。函数体/签名/运行行为保持不变；
// 共享基础设施见 ./client.ts，对外统一由 src/lib/api.ts barrel 重导出。

import type { PluginCatalog, PluginStateView, PlatformManifestView, CompatStatusResult, Region, SkillCopyReport, SkillImportResult, SkillListResponse, SkillToggleResult } from "../types";
import { call, regionArg } from "./client";



/** R3：插件目录（内置 + 外部扫描），逐条带运行期裁决与状态。 */
export function listPlugins(): Promise<PluginCatalog> {
  return call<PluginCatalog>("list_plugins");
}


/** R3：受控写 —— 显式启用 / 停用某个插件（外部插件必须在此显式启用）。 */
export function setPluginEnabled(id: string, enabled: boolean): Promise<PluginStateView> {
  return call<PluginStateView>("set_plugin_enabled", { id, enabled });
}


/** R3：受控写 —— 设置插件排序；未知 id 由后端归一化丢弃。 */
export function setPluginOrder(ids: string[]): Promise<PluginStateView> {
  return call<PluginStateView>("set_plugin_order", { ids });
}


/** R3：全部内置平台 manifest（叠加本地覆写）。 */
export function listPlatformManifests(): Promise<PlatformManifestView[]> {
  return call<PlatformManifestView[]>("list_platform_manifests");
}


/** R3：单个平台 manifest（叠加本地覆写）；未知 id 后端报错。 */
export function getPlatformManifest(id: string): Promise<PlatformManifestView> {
  return call<PlatformManifestView>("get_platform_manifest", { id });
}


/** R3：兼容区间判定（带覆写）；返回判定结论与已验证区间。 */
export function platformCompatStatus(
  id: string,
  clientVersion?: string,
): Promise<CompatStatusResult> {
  return call<CompatStatusResult>("platform_compat_status", {
    id,
    clientVersion: clientVersion ?? null,
  });
}


// ---------------------------------------------------------------------------
// Skill 管理（cc-switch 式）：清单 + 启停 + 跨区搬迁 + 本地导入
// ---------------------------------------------------------------------------

/**
 * 列出该 region 用户级 skills 目录下的 skill 清单（**只读**）。
 *
 * ⚠️ 读的是**运行本应用那台机器**上的 `{data_dir}/skills`。webui 直连远程服务端时，
 * 那是**服务端**的目录（界面据此给出「机器来源」提示）。
 */
export function listSkills(region?: Region): Promise<SkillListResponse> {
  return call("list_skills", region ? { region } : undefined);
}


/**
 * 启停一个 skill —— 行级改写 `SKILL.md` frontmatter 的两个官方原生字段。
 *
 * 幂等：已是目标状态时后端直接返回 `changed: false`（不写盘、不备份）。
 */
export function setSkillEnabled(
  region: Region | undefined,
  dirName: string,
  enabled: boolean,
): Promise<SkillToggleResult> {
  return call("set_skill_enabled", { ...regionArg(region), dirName, enabled });
}


/**
 * 跨 region「合并补齐」搬迁：目标侧缺的补，同名冲突**保留目标侧**（绝不静默覆盖）。
 *
 * 天然幂等：重复执行不产生新内容。两个 region 都必须显式给出。
 */
export function copySkillsCross(
  sourceRegion: Region,
  targetRegion: Region,
): Promise<SkillCopyReport> {
  return call("copy_skills_cross", { sourceRegion, targetRegion });
}


/** 从**本地目录或 zip** 导入一个 skill（同名冲突保留目标侧）。 */
export function importSkill(
  region: Region | undefined,
  sourcePath: string,
): Promise<SkillImportResult> {
  return call("import_skill", { ...regionArg(region), sourcePath });
}


/** 在系统文件管理器中打开该 region 的 skills 目录（不存在时先创建）。 */
export function openSkillsDir(region?: Region): Promise<{ ok: boolean; region: string; dir: string }> {
  return call("open_skills_dir", region ? { region } : undefined);
}
