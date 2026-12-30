// 双上游融合 Wave 5/6 跨层闭环前端包装（P5 轨道，15 个纯只读预览/自检）。
// 每个函数使用字面量 call("<command>", { camelCase 键 })，满足 check-api-contract 的静态比对。

import { call } from "./client";

export interface FusionWireDecodePreviewArgs {
  contentEncoding?: string;
  bodyB64?: string;
}
export function fusionWireDecodePreview(args?: FusionWireDecodePreviewArgs): Promise<unknown> {
  return call("fusion_wire_decode_preview", {
    contentEncoding: args?.contentEncoding,
    bodyB64: args?.bodyB64,
  });
}

export interface FusionOutboundCompressionPreviewArgs {
  url?: string;
  method?: string;
  bodyLen?: number;
  hasContentEncoding?: boolean;
  sessionClientProvided?: boolean;
  rememberedSessionsJson?: string;
  simulateStatus?: number;
}
export function fusionOutboundCompressionPreview(args?: FusionOutboundCompressionPreviewArgs): Promise<unknown> {
  return call("fusion_outbound_compression_preview", {
    url: args?.url,
    method: args?.method,
    bodyLen: args?.bodyLen,
    hasContentEncoding: args?.hasContentEncoding,
    sessionClientProvided: args?.sessionClientProvided,
    rememberedSessionsJson: args?.rememberedSessionsJson,
    simulateStatus: args?.simulateStatus,
  });
}

export interface FusionAggregateCatalogPreviewArgs {
  membersJson?: string;
  optsJson?: string;
}
export function fusionAggregateCatalogPreview(args?: FusionAggregateCatalogPreviewArgs): Promise<unknown> {
  return call("fusion_aggregate_catalog_preview", {
    membersJson: args?.membersJson,
    optsJson: args?.optsJson,
  });
}

export interface FusionCodexCatalogPreviewArgs {
  inputJson?: string;
}
export function fusionCodexCatalogPreview(args?: FusionCodexCatalogPreviewArgs): Promise<unknown> {
  return call("fusion_codex_catalog_preview", {
    inputJson: args?.inputJson,
  });
}

export interface FusionSkillsArchivePreviewArgs {
  skillsJson?: string;
  maxTotalBytes?: number;
}
export function fusionSkillsArchivePreview(args?: FusionSkillsArchivePreviewArgs): Promise<unknown> {
  return call("fusion_skills_archive_preview", {
    skillsJson: args?.skillsJson,
    maxTotalBytes: args?.maxTotalBytes,
  });
}

export interface FusionPullSyncPlanPreviewArgs {
  beforeTreeJson?: string;
  incomingArchiveB64?: string;
  base?: string;
  dir?: string;
}
export function fusionPullSyncPlanPreview(args?: FusionPullSyncPlanPreviewArgs): Promise<unknown> {
  return call("fusion_pull_sync_plan_preview", {
    beforeTreeJson: args?.beforeTreeJson,
    incomingArchiveB64: args?.incomingArchiveB64,
    base: args?.base,
    dir: args?.dir,
  });
}

export interface FusionRestoreArgsPreviewArgs {
  argsJson?: string;
  interactive?: boolean;
}
export function fusionRestoreArgsPreview(args?: FusionRestoreArgsPreviewArgs): Promise<unknown> {
  return call("fusion_restore_args_preview", {
    argsJson: args?.argsJson,
    interactive: args?.interactive,
  });
}

export interface FusionRestorePlanPreviewArgs {
  bundleJson?: string;
  localJson?: string;
  partsJson?: string;
}
export function fusionRestorePlanPreview(args?: FusionRestorePlanPreviewArgs): Promise<unknown> {
  return call("fusion_restore_plan_preview", {
    bundleJson: args?.bundleJson,
    localJson: args?.localJson,
    partsJson: args?.partsJson,
  });
}

export interface FusionRouteActivityPreviewArgs {
  routeJson?: string;
}
export function fusionRouteActivityPreview(args?: FusionRouteActivityPreviewArgs): Promise<unknown> {
  return call("fusion_route_activity_preview", {
    routeJson: args?.routeJson,
  });
}

export interface FusionRouteAccessPreviewArgs {
  paramsJson?: string;
}
export function fusionRouteAccessPreview(args?: FusionRouteAccessPreviewArgs): Promise<unknown> {
  return call("fusion_route_access_preview", {
    paramsJson: args?.paramsJson,
  });
}

export interface FusionRouteReplayPreviewArgs {
  historyJson?: string;
  afterCursor?: string;
  appendJson?: string;
}
export function fusionRouteReplayPreview(args?: FusionRouteReplayPreviewArgs): Promise<unknown> {
  return call("fusion_route_replay_preview", {
    historyJson: args?.historyJson,
    afterCursor: args?.afterCursor,
    appendJson: args?.appendJson,
  });
}

export interface FusionTxnJournalSelftestArgs {
  note?: string;
}
export function fusionTxnJournalSelftest(args?: FusionTxnJournalSelftestArgs): Promise<unknown> {
  return call("fusion_txn_journal_selftest", {
    note: args?.note,
  });
}

export interface FusionDataMovePrecheckPreviewArgs {
  source?: string;
  dest?: string;
}
export function fusionDataMovePrecheckPreview(args?: FusionDataMovePrecheckPreviewArgs): Promise<unknown> {
  return call("fusion_data_move_precheck_preview", {
    source: args?.source,
    dest: args?.dest,
  });
}

export interface FusionMigrationStatsPreviewArgs {
  sourceTablesJson?: string;
  targetTablesJson?: string;
  dryRun?: boolean;
}
export function fusionMigrationStatsPreview(args?: FusionMigrationStatsPreviewArgs): Promise<unknown> {
  return call("fusion_migration_stats_preview", {
    sourceTablesJson: args?.sourceTablesJson,
    targetTablesJson: args?.targetTablesJson,
    dryRun: args?.dryRun,
  });
}

export interface FusionSessionRescanSelftestArgs {
  seed?: number;
}
export function fusionSessionRescanSelftest(args?: FusionSessionRescanSelftestArgs): Promise<unknown> {
  return call("fusion_session_rescan_selftest", {
    seed: args?.seed,
  });
}
