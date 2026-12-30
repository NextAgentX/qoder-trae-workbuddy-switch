// 双上游融合 Wave 4 跨层闭环前端包装（批次 1，只读/预览类）。
// 每个函数使用字面量 call("<command>", { camelCase 键 })，满足 check-api-contract 的静态比对。

import { call } from "./client";

export interface FusionStrategyPickPreviewArgs {
  strategy?: string;
  candidatesJson?: string;
  count?: number;
}
export function fusionStrategyPickPreview(args?: FusionStrategyPickPreviewArgs): Promise<unknown> {
  return call("fusion_strategy_pick_preview", {
    strategy: args?.strategy,
    candidatesJson: args?.candidatesJson,
    count: args?.count,
  });
}

export interface FusionNetproxyDecidePreviewArgs {
  targetUrl?: string;
  rulesJson?: string;
  noProxy?: string;
}
export function fusionNetproxyDecidePreview(args?: FusionNetproxyDecidePreviewArgs): Promise<unknown> {
  return call("fusion_netproxy_decide_preview", {
    targetUrl: args?.targetUrl,
    rulesJson: args?.rulesJson,
    noProxy: args?.noProxy,
  });
}

export interface FusionRegionAliasResolveArgs {
  preset?: string;
  alias?: string;
}
export function fusionRegionAliasResolve(args?: FusionRegionAliasResolveArgs): Promise<unknown> {
  return call("fusion_region_alias_resolve", {
    preset: args?.preset,
    alias: args?.alias,
  });
}

export interface FusionConfigApplyPreviewArgs {
  clientId?: string;
  providerJson?: string;
}
export function fusionConfigApplyPreview(args?: FusionConfigApplyPreviewArgs): Promise<unknown> {
  return call("fusion_config_apply_preview", {
    clientId: args?.clientId,
    providerJson: args?.providerJson,
  });
}

export interface FusionMergeAggregateModelsArgs {
  membersJson?: string;
  optsJson?: string;
}
export function fusionMergeAggregateModels(args?: FusionMergeAggregateModelsArgs): Promise<unknown> {
  return call("fusion_merge_aggregate_models", {
    membersJson: args?.membersJson,
    optsJson: args?.optsJson,
  });
}

export interface FusionProviderSchemaDescribeArgs {
  appType?: string;
}
export function fusionProviderSchemaDescribe(args?: FusionProviderSchemaDescribeArgs): Promise<unknown> {
  return call("fusion_provider_schema_describe", {
    appType: args?.appType,
  });
}

export interface FusionProviderSchemaValidateArgs {
  appType?: string;
  valuesJson?: string;
}
export function fusionProviderSchemaValidate(args?: FusionProviderSchemaValidateArgs): Promise<unknown> {
  return call("fusion_provider_schema_validate", {
    appType: args?.appType,
    valuesJson: args?.valuesJson,
  });
}

export interface FusionDeeplinkImportPreviewArgs {
  url?: string;
}
export function fusionDeeplinkImportPreview(args?: FusionDeeplinkImportPreviewArgs): Promise<unknown> {
  return call("fusion_deeplink_import_preview", {
    url: args?.url,
  });
}

export interface FusionSkillSecurityScanArgs {
  file?: string;
  content?: string;
}
export function fusionSkillSecurityScan(args?: FusionSkillSecurityScanArgs): Promise<unknown> {
  return call("fusion_skill_security_scan", {
    file: args?.file,
    content: args?.content,
  });
}

export interface FusionCompressionPreviewArgs {
  text?: string;
}
export function fusionCompressionPreview(args?: FusionCompressionPreviewArgs): Promise<unknown> {
  return call("fusion_compression_preview", {
    text: args?.text,
  });
}


export interface FusionDesktopShellAuditArgs {
  simulateTicks?: number;
}
export function fusionDesktopShellAudit(args?: FusionDesktopShellAuditArgs): Promise<unknown> {
  return call("fusion_desktop_shell_audit", { simulateTicks: args?.simulateTicks });
}


export interface FusionBrandIconsReportArgs {
  iconState?: string;
}
export function fusionBrandIconsReport(args?: FusionBrandIconsReportArgs): Promise<unknown> {
  return call("fusion_brand_icons_report", { iconState: args?.iconState });
}


export interface FusionSchemaSafetyCheckArgs {
  schemaJson?: string;
}
export function fusionSchemaSafetyCheck(args?: FusionSchemaSafetyCheckArgs): Promise<unknown> {
  return call("fusion_schema_safety_check", { schemaJson: args?.schemaJson });
}


export interface FusionYamlMergePreviewArgs {
  yamlText?: string;
}
export function fusionYamlMergePreview(args?: FusionYamlMergePreviewArgs): Promise<unknown> {
  return call("fusion_yaml_merge_preview", { yamlText: args?.yamlText });
}


export interface FusionBalanceDslEvalArgs {
  replyJson?: string;
  expr?: string;
}
export function fusionBalanceDslEval(args?: FusionBalanceDslEvalArgs): Promise<unknown> {
  return call("fusion_balance_dsl_eval", { replyJson: args?.replyJson, expr: args?.expr });
}


export interface FusionVendorBalanceParseArgs {
  vendor?: string;
  replyJson?: string;
}
export function fusionVendorBalanceParse(args?: FusionVendorBalanceParseArgs): Promise<unknown> {
  return call("fusion_vendor_balance_parse", { vendor: args?.vendor, replyJson: args?.replyJson });
}


export interface FusionPresetsSearchArgs {
  appId?: string;
  name?: string;
  limit?: number;
}
export function fusionPresetsSearch(args?: FusionPresetsSearchArgs): Promise<unknown> {
  return call("fusion_presets_search", { appId: args?.appId, name: args?.name, limit: args?.limit });
}


export interface FusionSearchStandinPlanArgs {
  bodyJson?: string;
  nativeSupported?: boolean;
}
export function fusionSearchStandinPlan(args?: FusionSearchStandinPlanArgs): Promise<unknown> {
  return call("fusion_search_standin_plan", { bodyJson: args?.bodyJson, nativeSupported: args?.nativeSupported });
}


export interface FusionForkAuditValidateArgs {
  note?: string;
}
export function fusionForkAuditValidate(args?: FusionForkAuditValidateArgs): Promise<unknown> {
  return call("fusion_fork_audit_validate", { note: args?.note });
}

export interface FusionDeltaPlanUpgradeArgs {
  manifestJson?: string;
  asset?: string;
  currentSha256?: string;
  manifestVersion?: string;
}
export function fusionDeltaPlanUpgrade(args?: FusionDeltaPlanUpgradeArgs): Promise<unknown> {
  return call("fusion_delta_plan_upgrade", {
    manifestJson: args?.manifestJson,
    asset: args?.asset,
    currentSha256: args?.currentSha256,
    manifestVersion: args?.manifestVersion,
  });
}

export interface FusionDeltaVerifyPatchArgs {
  baseHex?: string;
  patchHex?: string;
}
export function fusionDeltaVerifyPatch(args?: FusionDeltaVerifyPatchArgs): Promise<unknown> {
  return call("fusion_delta_verify_patch", {
    baseHex: args?.baseHex,
    patchHex: args?.patchHex,
  });
}
