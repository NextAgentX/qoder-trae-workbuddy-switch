// Wave 8 · 双上游融合执行型五层接口（写/执行类，非只读预览）。
// 真实模式：桌面走 Tauri invoke，WebUI 走 POST /api/fusion-exec/...。
// 安全约束：全部写/执行命令要求 confirm=true 且落盘路径必须位于当前生效 BUDDY_SWITCH_HOME 之下；
// demo 模式由 src/lib/demo/fusion-exec-demo.ts 会话内内存态承接（不触真实磁盘/进程）。
import { call } from "./client";

export interface FusionExecEnvelope {
  ok: boolean;
  demo?: boolean;
  confirmed?: boolean;
  command?: string;
  [key: string]: unknown;
}

export interface FusionExecConfigApplyArgs {
  planId?: string;
  filesJson?: string;
  targetRoot?: string;
  confirm?: boolean;
}
export function fusionExecConfigApply(args?: FusionExecConfigApplyArgs) {
  return call<FusionExecEnvelope>("fusion_exec_config_apply", {
    filesJson: args?.filesJson,
    planId: args?.planId,
    targetRoot: args?.targetRoot,
    confirm: args?.confirm,
  });
}

export interface FusionExecModeSwitchArgs {
  app: string;
  mode: string;
  proxyRoute?: string;
  confirm?: boolean;
}
export function fusionExecModeSwitch(args: FusionExecModeSwitchArgs) {
  return call<FusionExecEnvelope>("fusion_exec_mode_switch", {
    app: args.app,
    mode: args.mode,
    proxyRoute: args?.proxyRoute,
    confirm: args?.confirm,
  });
}

export interface FusionExecMigrationApplyArgs {
  dbPath: string;
  sourceTablesJson: string;
  targetTablesJson?: string;
  confirm?: boolean;
}
export function fusionExecMigrationApply(args: FusionExecMigrationApplyArgs) {
  return call<FusionExecEnvelope>("fusion_exec_migration_apply", {
    dbPath: args.dbPath,
    sourceTablesJson: args.sourceTablesJson,
    targetTablesJson: args?.targetTablesJson,
    confirm: args?.confirm,
  });
}

export interface FusionExecMigrationUndoArgs {
  dbPath: string;
  journalPath: string;
  confirm?: boolean;
}
export function fusionExecMigrationUndo(args: FusionExecMigrationUndoArgs) {
  return call<FusionExecEnvelope>("fusion_exec_migration_undo", {
    dbPath: args.dbPath,
    journalPath: args.journalPath,
    confirm: args?.confirm,
  });
}

export interface FusionExecDeltaTreeApplyArgs {
  baseDir: string;
  patchB64: string;
  expectedTreeSha256: string;
  outDir: string;
  confirm?: boolean;
}
export function fusionExecDeltaTreeApply(args: FusionExecDeltaTreeApplyArgs) {
  return call<FusionExecEnvelope>("fusion_exec_delta_tree_apply", {
    baseDir: args.baseDir,
    patchB64: args.patchB64,
    expectedTreeSha256: args.expectedTreeSha256,
    outDir: args.outDir,
    confirm: args?.confirm,
  });
}

export interface FusionExecBackupSealArgs {
  sourceDir: string;
  password: string;
  outFile: string;
  confirm?: boolean;
}
export function fusionExecBackupSeal(args: FusionExecBackupSealArgs) {
  return call<FusionExecEnvelope>("fusion_exec_backup_seal", {
    sourceDir: args.sourceDir,
    password: args.password,
    outFile: args.outFile,
    confirm: args?.confirm,
  });
}

export interface FusionExecBackupOpenArgs {
  envelopeFile: string;
  password: string;
  outDir: string;
  confirm?: boolean;
}
export function fusionExecBackupOpen(args: FusionExecBackupOpenArgs) {
  return call<FusionExecEnvelope>("fusion_exec_backup_open", {
    envelopeFile: args.envelopeFile,
    password: args.password,
    outDir: args.outDir,
    confirm: args?.confirm,
  });
}

export interface FusionExecLibrarySkillApproveArgs {
  requestId?: string;
  source?: string;
  target?: string;
  action: string;
  confirm?: boolean;
}
export function fusionExecLibrarySkillApprove(args: FusionExecLibrarySkillApproveArgs) {
  return call<FusionExecEnvelope>("fusion_exec_library_skill_approve", {
    requestId: args?.requestId,
    source: args?.source,
    target: args?.target,
    action: args.action,
    confirm: args?.confirm,
  });
}

export interface FusionExecModelsFetchArgs {
  baseUrl: string;
  apiKey?: string;
  maxPages?: number;
}
export function fusionExecModelsFetch(args: FusionExecModelsFetchArgs) {
  return call<FusionExecEnvelope>("fusion_exec_models_fetch", {
    baseUrl: args.baseUrl,
    apiKey: args?.apiKey,
    maxPages: args?.maxPages,
  });
}

export interface FusionExecProviderImportArgs {
  deeplink: string;
  overwrite?: boolean;
  confirm?: boolean;
}
export function fusionExecProviderImport(args: FusionExecProviderImportArgs) {
  return call<FusionExecEnvelope>("fusion_exec_provider_import", {
    deeplink: args.deeplink,
    overwrite: args?.overwrite,
    confirm: args?.confirm,
  });
}
