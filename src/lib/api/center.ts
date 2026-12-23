// 配置与接入三中心（MCP 服务器 / Skills / 插件）前端 API 包装层 —— cc-switch 三页移植。
//
// 命令命名：mcp_center_* / skill_center_* / agent_plugins_*，全部走 `{ payload }` 单参信封
// （Tauri 桌面端由 src-tauri/src/commands/center_handlers.rs 承接，webui 由
// crates/buddy-switch-server/src/api/center_handlers.rs 承接，路由 /api/center/*）。
// 旧命令（get_mcp_servers / list_skills / list_plugins 等）保留不动，供其他页面继续使用。

import { call } from "./client";

// ---------------------------------------------------------------------------
// MCP 服务器中心
// ---------------------------------------------------------------------------

export type McpAppKey =
  | "claude"
  | "codex"
  | "gemini"
  | "grokbuild"
  | "opencode"
  | "agy"
  | "copilot"
  | "dsh"
  | "kimi"
  | "codebuddy"
  | "mcode"
  | "hermes"
  | "workbuddy"
  | "pi"
  | "omp"
  | "zcode"
  | "qoder";

/** 每个客户端一个布尔开关（对应 core `mcp_center::McpApps`）。 */
export type McpApps = Record<McpAppKey, boolean>;

export interface McpCenterServer {
  id: string;
  name: string;
  /** 原始 MCP 服务器定义（stdio：command/args/env；远程：type/url/headers）。 */
  server: Record<string, unknown>;
  apps: McpApps;
  description?: string | null;
  homepage?: string | null;
  docs?: string | null;
  tags: string[];
}

export interface McpServerDraft {
  id: string;
  name: string;
  server: Record<string, unknown>;
  apps: McpApps;
  description?: string | null;
  homepage?: string | null;
  docs?: string | null;
  tags: string[];
  /** 编辑时原 id（改 id 用）；新增时不传。 */
  originalId?: string | null;
}

export interface McpUnreadable {
  id: string;
  error: string;
}

export interface DiscoveredMcp {
  id: string;
  apps: string[];
}

export interface FailedApp {
  app: string;
  error: string;
}

export interface McpDiscovery {
  servers: DiscoveredMcp[];
  failedApps: FailedApp[];
}

export interface McpAppInfo {
  app: string;
  label: string;
  path: string;
  available: boolean;
}

export interface McpCenterView {
  servers: McpCenterServer[];
  unreadable: McpUnreadable[];
  discovery: McpDiscovery;
  ignored: string[];
  appInfos: McpAppInfo[];
}

export interface McpSyncOutcome {
  app: string;
  label: string;
  ok: boolean;
  error?: string | null;
}

export interface McpImportResult {
  imported: number;
  failures: string[];
}

export interface McpConnectivityResult {
  serverId: string;
  status: "connected" | "authRequired" | "failed";
  detail?: string | null;
}

export function mcpCenterList(): Promise<McpCenterView> {
  return call<McpCenterView>("mcp_center_list", { payload: {} });
}

export function mcpCenterSave(server: McpServerDraft): Promise<McpCenterServer> {
  return call<McpCenterServer>("mcp_center_save", { payload: { server } });
}

export function mcpCenterDelete(id: string): Promise<McpSyncOutcome[]> {
  return call<McpSyncOutcome[]>("mcp_center_delete", { payload: { id } });
}

export function mcpCenterToggleApp(
  serverId: string,
  app: McpAppKey,
  enabled: boolean,
): Promise<McpCenterServer> {
  return call<McpCenterServer>("mcp_center_toggle_app", {
    payload: { serverId, app, enabled },
  });
}

export function mcpCenterImport(ids?: string[]): Promise<McpImportResult> {
  return call<McpImportResult>("mcp_center_import", { payload: { ids } });
}

export function mcpCenterResync(apps?: string[]): Promise<McpSyncOutcome[]> {
  return call<McpSyncOutcome[]>("mcp_center_resync", { payload: { apps } });
}

export function mcpCenterCheck(ids: string[]): Promise<McpConnectivityResult[]> {
  return call<McpConnectivityResult[]>("mcp_center_check", { payload: { ids } });
}

export function mcpCenterIgnore(ids: string[]): Promise<string[]> {
  return call<string[]>("mcp_center_ignore", { payload: { ids } });
}

export function mcpCenterDeleteUnreadable(id: string): Promise<string[]> {
  return call<string[]>("mcp_center_delete_unreadable", { payload: { id } });
}

// ---------------------------------------------------------------------------
// Skills 中心
// ---------------------------------------------------------------------------

export type SkillSyncMethod = "copy" | "symlink";
export type SkillStorageLocation = "cc_switch" | "unified";

export interface SkillSettings {
  syncMethod: SkillSyncMethod;
  storageLocation: SkillStorageLocation;
}

export interface SkillBackupEntry {
  backupId: string;
  backupPath: string;
  createdAt: number;
  skill: AgentSkill;
}

export interface RepoTokenList {
  hosts: string[];
  secureStorage: boolean;
}

export interface MigrationResult {
  migratedCount: number;
  skippedCount: number;
  errors: string[];
}

export interface AgentSkill {
  id: string;
  name: string;
  description: string;
  directory: string;
  repoHost?: string | null;
  repoOwner?: string | null;
  repoName?: string | null;
  repoBranch?: string | null;
  sourcePath?: string | null;
  readmeUrl?: string | null;
  apps: McpApps;
  installedAt: number;
  updatedAt?: number | null;
  contentHash?: string | null;
  remoteSha?: string | null;
}

export interface SkillRepo {
  host?: string | null;
  owner: string;
  name: string;
  branch: string;
  enabled: boolean;
}

export interface UnmanagedSkill {
  directory: string;
  name: string;
  description?: string | null;
  foundIn: string[];
  path: string;
}

export interface DiscoverableSkill {
  key: string;
  name: string;
  description: string;
  directory: string;
  sourcePath?: string | null;
  readmeUrl?: string | null;
  repoHost?: string | null;
  repoOwner: string;
  repoName: string;
  repoBranch: string;
}

export interface SkillRepoFailure {
  owner: string;
  name: string;
  branch: string;
  error: string;
}

export interface SkillDiscoveryResult {
  skills: DiscoverableSkill[];
  failures: SkillRepoFailure[];
}

export interface SkillUpdateInfo {
  id: string;
  name: string;
  currentHash?: string | null;
  remoteHash: string;
}

export interface SkillUpdateCheckResult {
  updates: SkillUpdateInfo[];
  failures: SkillRepoFailure[];
}

export interface SkillFailedSkill {
  directory: string;
  error: string;
}

export interface SkillAppSyncOutcome {
  app: string;
  label: string;
  ok: boolean;
  error?: string | null;
  failedSkills: SkillFailedSkill[];
}

export interface ZipSkippedSkill {
  directory: string;
  existingId: string;
  existingName: string;
}

export interface ZipInstallResult {
  installed: AgentSkill[];
  skipped: ZipSkippedSkill[];
}

export interface ImportSkillSelection {
  directory: string;
  apps: McpApps;
}

export interface SkillAppInfo {
  app: string;
  label: string;
  path: string;
}

export interface SkillCenterView {
  skills: AgentSkill[];
  unmanaged: UnmanagedSkill[];
  settings: SkillSettings;
  storeDir: string;
  appInfos: SkillAppInfo[];
  repos: SkillRepo[];
}

export interface SkillsShSkill {
  key: string;
  name: string;
  directory: string;
  repoOwner: string;
  repoName: string;
  repoBranch: string;
  installs: number;
  readmeUrl?: string | null;
}

export interface SkillsShSearchResult {
  skills: SkillsShSkill[];
  totalCount: number;
  query: string;
}

export function skillCenterList(): Promise<SkillCenterView> {
  return call<SkillCenterView>("skill_center_list", { payload: {} });
}

export function skillCenterToggleApp(
  id: string,
  app: McpAppKey,
  enabled: boolean,
): Promise<AgentSkill> {
  return call<AgentSkill>("skill_center_toggle_app", {
    payload: { id, app, enabled },
  });
}

export function skillCenterDelete(id: string): Promise<{ ok: boolean }> {
  return call<{ ok: boolean }>("skill_center_delete", { payload: { id } });
}

export function skillCenterResync(): Promise<SkillAppSyncOutcome[]> {
  return call<SkillAppSyncOutcome[]>("skill_center_resync", { payload: {} });
}

export function skillCenterSetSettings(syncMethod: SkillSyncMethod): Promise<SkillSettings> {
  return call<SkillSettings>("skill_center_set_settings", { payload: { syncMethod } });
}

export function skillCenterImportUnmanaged(
  imports: ImportSkillSelection[],
): Promise<AgentSkill[]> {
  return call<AgentSkill[]>("skill_center_import_unmanaged", { payload: { imports } });
}

export function skillCenterAddRepo(source: string, branch?: string): Promise<SkillRepo[]> {
  return call<SkillRepo[]>("skill_center_add_repo", { payload: { source, branch } });
}

export function skillCenterRemoveRepo(owner: string, name: string): Promise<SkillRepo[]> {
  return call<SkillRepo[]>("skill_center_remove_repo", { payload: { owner, name } });
}

export function skillCenterToggleRepo(
  owner: string,
  name: string,
  enabled: boolean,
): Promise<SkillRepo[]> {
  return call<SkillRepo[]>("skill_center_toggle_repo", {
    payload: { owner, name, enabled },
  });
}

export function skillCenterDiscover(forceRefresh = false): Promise<SkillDiscoveryResult> {
  return call<SkillDiscoveryResult>("skill_center_discover", {
    payload: { forceRefresh },
  });
}

/** 只发现单个已保存仓库里的 Skill（cc-switch `discover_repo_skills`）。 */
export function skillCenterDiscoverRepo(owner: string, name: string): Promise<SkillDiscoveryResult> {
  return call<SkillDiscoveryResult>("skill_center_discover_repo", { payload: { owner, name } });
}

/** 在系统文件管理器中打开 Skill 存储目录（`target`: store / skills_root / skill）。 */
export function skillCenterOpenDir(
  target: "store" | "skills_root" | "skill" = "store",
  directory?: string,
): Promise<null> {
  return call<null>("skill_center_open_dir", { payload: { target, directory } });
}

export function skillCenterInstall(skill: DiscoverableSkill, app?: string): Promise<AgentSkill> {
  return call<AgentSkill>("skill_center_install", { payload: { skill, app } });
}

export function skillCenterCheckUpdates(): Promise<SkillUpdateCheckResult> {
  return call<SkillUpdateCheckResult>("skill_center_check_updates", { payload: {} });
}

export function skillCenterUpdate(id: string): Promise<AgentSkill> {
  return call<AgentSkill>("skill_center_update", { payload: { id } });
}

export function skillCenterInstallZip(filePath: string, app?: string): Promise<ZipInstallResult> {
  return call<ZipInstallResult>("skill_center_install_zip", {
    payload: { filePath, app },
  });
}

export function skillCenterSearchSh(
  query: string,
  limit = 20,
  offset = 0,
): Promise<SkillsShSearchResult> {
  return call<SkillsShSearchResult>("skill_center_search_sh", {
    payload: { query, limit, offset },
  });
}

export function skillCenterInstallSh(skill: SkillsShSkill, app?: string): Promise<AgentSkill> {
  return call<AgentSkill>("skill_center_install_sh", { payload: { skill, app } });
}

export function skillCenterBackups(): Promise<SkillBackupEntry[]> {
  return call<SkillBackupEntry[]>("skill_center_backups", { payload: {} });
}

export function skillCenterDeleteBackup(backupId: string): Promise<{ ok: boolean }> {
  return call<{ ok: boolean }>("skill_center_delete_backup", { payload: { backupId } });
}

export function skillCenterRestoreBackup(backupId: string, app?: string): Promise<AgentSkill> {
  return call<AgentSkill>("skill_center_restore_backup", { payload: { backupId, app } });
}

export function skillCenterMissing(): Promise<string[]> {
  return call<string[]>("skill_center_missing", { payload: {} });
}

export function skillCenterRemoveMissing(ids: string[]): Promise<string[]> {
  return call<string[]>("skill_center_remove_missing", { payload: { ids } });
}

export function skillCenterRefreshMetadata(): Promise<{ refreshed: number }> {
  return call<{ refreshed: number }>("skill_center_refresh_metadata", { payload: {} });
}

export function skillCenterMigrateStorage(target: SkillStorageLocation): Promise<MigrationResult> {
  return call<MigrationResult>("skill_center_migrate_storage", { payload: { target } });
}

export function skillCenterRepoTokens(): Promise<RepoTokenList> {
  return call<RepoTokenList>("skill_center_repo_tokens", { payload: {} });
}

export function skillCenterSetRepoToken(host: string, token: string): Promise<{ host: string }> {
  return call<{ host: string }>("skill_center_set_repo_token", { payload: { host, token } });
}

export function skillCenterDeleteRepoToken(host: string): Promise<{ host: string }> {
  return call<{ host: string }>("skill_center_delete_repo_token", { payload: { host } });
}

// ---------------------------------------------------------------------------
// 插件中心
// ---------------------------------------------------------------------------

export type PluginAppKey =
  | "claude"
  | "codex"
  | "grokbuild"
  | "mcode"
  | "openclaw"
  | "pi"
  | "agy";

export interface PluginEntry {
  id: string;
  name: string;
  marketplace?: string | null;
  version?: string | null;
  description?: string | null;
  author?: string | null;
  enabled: boolean;
  installed: boolean;
  installable: boolean;
  removable: boolean;
  updateAvailable: boolean;
  location?: string | null;
  source?: string | null;
  /** 目录条目对应的已安装条目 id（cc-switch installedId）。 */
  installedId?: string | null;
  /** 已安装条目对应的目录条目 id（cc-switch catalogId）。 */
  catalogId?: string | null;
}

export interface PluginMarketplace {
  name: string;
  source?: string | null;
  location?: string | null;
  removable: boolean;
}

export interface PluginListing {
  app: string;
  label: string;
  cliAvailable: boolean;
  supportsMarketplace: boolean;
  supportsUpdate: boolean;
  installed: PluginEntry[];
  marketplaces: PluginMarketplace[];
  error?: string | null;
}

export interface PluginCatalog {
  entries: PluginEntry[];
}

export interface PluginActionOutcome {
  changed: boolean;
  message?: string | null;
  /** 已安装/已更新，但还需用户在插件配置里启用或完成配置。 */
  needsConfiguration?: boolean;
}

export function agentPluginsList(app: PluginAppKey): Promise<PluginListing> {
  return call<PluginListing>("agent_plugins_list", { payload: { app } });
}

export function agentPluginsCatalog(app: PluginAppKey): Promise<PluginCatalog> {
  return call<PluginCatalog>("agent_plugins_catalog", { payload: { app } });
}

export function agentPluginsInstall(app: PluginAppKey, id: string): Promise<PluginActionOutcome> {
  return call<PluginActionOutcome>("agent_plugins_install", { payload: { app, id } });
}

export function agentPluginsUninstall(app: PluginAppKey, id: string): Promise<PluginActionOutcome> {
  return call<PluginActionOutcome>("agent_plugins_uninstall", { payload: { app, id } });
}

export function agentPluginsSetEnabled(
  app: PluginAppKey,
  id: string,
  enabled: boolean,
): Promise<PluginActionOutcome> {
  return call<PluginActionOutcome>("agent_plugins_set_enabled", {
    payload: { app, id, enabled },
  });
}

export function agentPluginsUpdate(app: PluginAppKey, id: string): Promise<PluginActionOutcome> {
  return call<PluginActionOutcome>("agent_plugins_update", { payload: { app, id } });
}

export function agentPluginsAddMarketplace(
  app: PluginAppKey,
  source: string,
): Promise<PluginActionOutcome> {
  return call<PluginActionOutcome>("agent_plugins_add_marketplace", {
    payload: { app, source },
  });
}

export function agentPluginsRemoveMarketplace(
  app: PluginAppKey,
  name: string,
): Promise<PluginActionOutcome> {
  return call<PluginActionOutcome>("agent_plugins_remove_marketplace", {
    payload: { app, name },
  });
}

export function agentPluginsRefreshMarketplaces(app: PluginAppKey): Promise<PluginActionOutcome> {
  return call<PluginActionOutcome>("agent_plugins_refresh_marketplaces", {
    payload: { app },
  });
}