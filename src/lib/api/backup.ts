// WS-5：本文件由 src/lib/api.ts 按域机械拆分（backup）。函数体/签名/运行行为保持不变；
// 共享基础设施见 ./client.ts，对外统一由 src/lib/api.ts barrel 重导出。

import type { AutoBackupConfig, AutoBackupEntry, EncryptedBackupArtifact, MigrationFrozenStatus, BackupConflictPolicy, ClientSettingsBackupsResponse, ClientSettingsWriteResult, ImportPreview, ImportSummary, RuntimeLogClearResult, RuntimeLogQuery, RuntimeLogsResponse } from "../types";
import { type Scope } from "../scope";
import { call } from "./client";



/**
 * 导出勾选（三态：scope 头 + 账号 / 配置 / 网关三个分区）。
 *
 * 与后端 `backup::BackupSelection` 同源（camelCase）。`scopes` 缺某作用域即该作用域
 * 默认全选（D14）；`includesCredentials` 默认关（D15）。
 */
export interface BackupSelectionState {
  scopes: Partial<Record<Scope, { accounts: boolean; config: boolean; gateway: boolean }>>;
  includesCredentials: boolean;
  /** `appSettings` 的 localStorage 段（语言 / 外观 / 上次作用域）；缺省即不含。 */
  appSettings?: Record<string, unknown>;
}


/** 备份 envelope（导出产物；字段与后端 `backup.rs` 同源）。 */
export interface BackupEnvelope {
  kind: string;
  formatVersion: number;
  appVersion: string;
  exportedAt: string;
  includesCredentials: boolean;
  scopes: Record<string, Record<string, unknown>>;
  appSettings: Record<string, unknown>;
}


/**
 * ★ P7 T01：导出**全局备份** envelope（跨 6 作用域的账号 / 配置 / 网关）。
 *
 * ## 文案红线（§1.3 / §3.5）
 *
 * **不得**写「备份完整」；必须写「凭据不含在内，导入后需重新登录」——信封剥离后本就
 * 不完整，说「完整」即假承诺。凭据开关默认关（D15）。
 *
 * ## 凭据
 *
 * 后端按 `CREDENTIAL_KEYS` 逐条剥离凭据（备份文件里不得含凭据）；`includesCredentials`
 * 为 `false` 时账号导入后需重新登录。
 */
export function exportBackup(selection: BackupSelectionState): Promise<BackupEnvelope> {
  return call<BackupEnvelope>("export_backup", { selection });
}


/**
 * ★ P7 T02：导入**预览**（**只读安全阀**）—— 逐 scope 计数 + 需重新登录数 + 覆盖配置项。
 *
 * **不写盘**：预览只 dry-run 合并，绝不改动本地数据（§1.7）。`policy` 决定「覆盖计数」与
 * 「将被覆盖的配置项」的口径（`keepLocal` 下不覆盖任何配置项）。
 */
export function previewImportBackup(
  fileText: string,
  policy: BackupConflictPolicy,
): Promise<ImportPreview> {
  return call<ImportPreview>("preview_import_backup", { fileText, policy });
}


/**
 * ★ P7 T02：导入全局备份（**先快照** → 逐 scope 合并 → 汇总）。
 *
 * 默认冲突策略**保留本地**（D16）⇒ 连导两次第二次全「跳过」（幂等）。结果走**部分失败态**
 * （`failed` / `retryableScopes` + 逐 scope 明细），**不许**只提示「导入完成」（§3.5 文案红线）。
 *
 * ★ C1 `onlyScopes`：非空 ⇒ **只导入这些 scope**，即「只重试失败项」——
 * 把上次结果的 `retryableScopes` 原样回传即可，**不需要重新选择文件**。
 * 失败单元就是 scope（后端逐 scope 事务），因此这是最细的诚实粒度。
 */
export function importBackup(
  fileText: string,
  policy: BackupConflictPolicy,
  selection: BackupSelectionState,
  onlyScopes: readonly string[] = [],
): Promise<ImportSummary> {
  return call<ImportSummary>("import_backup", {
    fileText,
    policy,
    selection,
    onlyScopes: [...onlyScopes],
  });
}


/** P7 T02：列出自动备份 / 导入前快照（最新在前）。 */
export function listAutoBackups(): Promise<{ backups: AutoBackupEntry[] }> {
  return call<{ backups: AutoBackupEntry[] }>("list_auto_backups");
}


/**
 * Q1：导出**诊断包**（只读）。
 *
 * 后端在返回前已按 `CREDENTIAL_KEYS` 递归剥离并做**纯文本闸门**（命中即报错、
 * 不返回）⇒ 前端只负责落盘，**不得**在这里再拼内容或绕过该闸门。
 */
export function exportDiagnostic(): Promise<{ name: string; text: string }> {
  return call<{ name: string; text: string }>("export_diagnostic");
}


/**
 * 读取本工具**自身**的运行日志（设置页「日志」分区）。
 *
 * 与 `getTraeLogs` 的区别：那个读的是 **Trae 客户端**的日志；本函数读的是
 * **本工具**写的 `~/.buddy-switch/logs/runtime-*.log`。两者数据源互不相干。
 *
 * 文件不存在时返回空列表（不是错误）——新装用户还没产生任何日志。
 */
export function runtimeLogs(query?: RuntimeLogQuery): Promise<RuntimeLogsResponse> {
  const args: Record<string, unknown> = {};
  if (query?.level) args.level = query.level;
  if (query?.date) args.date = query.date;
  if (query?.keyword) args.keyword = query.keyword;
  if (query?.limit) args.limit = query.limit;
  return call("runtime_logs", Object.keys(args).length > 0 ? args : undefined);
}


/**
 * 清空运行日志（**不可逆**）。
 *
 * 只删本工具自己写的 `runtime-*.log`；同目录其它文件一律不碰（后端按文件名判据筛）。
 * ⚠️ 调用前必须让用户二次确认 —— 这是删数据，不是隐藏。
 */
export function clearRuntimeLogs(): Promise<RuntimeLogClearResult> {
  return call("clear_runtime_logs");
}


/** 在文件管理器中打开日志目录（不存在则先创建）。 */
export function openRuntimeLogsDir(): Promise<{ ok: boolean; path: string }> {
  return call("open_runtime_logs_dir");
}


/** P7 T02：从自动备份 / 导入前快照**恢复**（覆盖策略；恢复本身也可撤销）。 */
export function restoreAutoBackup(fileName: string): Promise<ImportSummary> {
  return call<ImportSummary>("restore_auto_backup", { fileName });
}


/** P7 T02：读取自动备份配置（**默认开**、可在设置里关掉，§7 #7）。 */
export function getAutoBackupConfig(): Promise<AutoBackupConfig> {
  return call<AutoBackupConfig>("get_auto_backup_config");
}


/** P7 T02：保存自动备份配置（关掉后不再产生新备份，已产生的保留）。 */
export function saveAutoBackupConfig(config: AutoBackupConfig): Promise<AutoBackupConfig> {
  return call<AutoBackupConfig>("save_auto_backup_config", { config });
}


/**
 * B4/F4：导出**加密备份**（`.buddy-backup`，PBKDF2 + AES-GCM 信封）。
 *
 * 组装 / 凭据剥离沿用既有 `exportBackup` 规则；导出成功后后端写 `migration_frozen_at`
 * 冻结标记。口令为空 / 信封损坏由后端显式报错，不产生半成品文件。
 */
export function exportEncryptedBackup(
  selection: BackupSelectionState,
  password: string,
): Promise<EncryptedBackupArtifact> {
  return call<EncryptedBackupArtifact>("export_encrypted_backup", { selection, password });
}


/** B4/F4：加密备份导入**预览**（只读 dry-run，解包后走既有预检）。 */
export function previewImportEncryptedBackup(
  fileText: string,
  password: string,
  policy: BackupConflictPolicy,
): Promise<ImportPreview> {
  return call<ImportPreview>("preview_import_encrypted_backup", { fileText, password, policy });
}


/** B4/F4：加密备份导入（先快照 → 逐 scope 合并 → 汇总，与既有 `importBackup` 同一事务）。 */
export function importEncryptedBackup(
  fileText: string,
  password: string,
  policy: BackupConflictPolicy,
  selection: BackupSelectionState,
  onlyScopes: readonly string[] = [],
): Promise<ImportSummary> {
  return call<ImportSummary>("import_encrypted_backup", {
    fileText,
    password,
    policy,
    selection,
    onlyScopes: [...onlyScopes],
  });
}


/** F4：当前迁移冻结状态（供 UI 展示；`invalid` 表示标记文件损坏待处置）。 */
export function migrationFrozenStatus(): Promise<MigrationFrozenStatus> {
  return call<MigrationFrozenStatus>("migration_frozen_status");
}


/** F4：手动解除迁移冻结（新机迁移完成后 / 旧机恢复时调用）。 */
export function clearMigrationFrozen(): Promise<MigrationFrozenStatus> {
  return call<MigrationFrozenStatus>("clear_migration_frozen");
}


/** 列出某槽位的历史备份点（按 id 降序）。 */
export function listClientSettingsBackups(slot: string): Promise<ClientSettingsBackupsResponse> {
  return call("list_client_settings_backups", { slot });
}


/** 整文件恢复到某备份点（**恢复前对当前文件再备份一次**）。 */
export function restoreClientSettingsBackup(
  slot: string,
  backupId: string,
): Promise<ClientSettingsWriteResult> {
  return call("restore_client_settings_backup", { slot, backupId });
}
