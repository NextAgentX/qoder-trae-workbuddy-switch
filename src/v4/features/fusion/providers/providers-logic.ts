// W8-B7 · 供应商面板纯逻辑层：Schema / 目录预览 / 上游模型拉取的结果投影与可注入 API 流。
// 不依赖 React 与 DOM，便于 vitest（node 环境）直接单测。

import {
  fusionProviderSchemaDescribe,
  fusionProviderSchemaValidate,
} from "@/lib/api/fusion-wave4";
import {
  fusionAggregateCatalogPreview,
  fusionCodexCatalogPreview,
} from "@/lib/api/fusion-wave56";
import { fusionExecModelsFetch } from "@/lib/api/fusion-exec";
import { extractError, normalizeOptionalJson, toPreviewView, type PreviewView } from "../routing/routing-logic";

/** 客户端类型枚举（与 wave4 `fusion_provider_schema_describe` 对齐）。 */
export const PROVIDER_APPS = ["claude", "codex", "gemini"] as const;
export type ProviderAppType = (typeof PROVIDER_APPS)[number];

/** 可注入的供应商预览 / 拉取 API（默认指向真实五层 wrapper；测试传 mock）。 */
export interface ProvidersApi {
  describe: (args: { appType?: string }) => Promise<unknown>;
  validate: (args: { appType?: string; valuesJson?: string }) => Promise<unknown>;
  aggregateCatalog: (args: { membersJson?: string; optsJson?: string }) => Promise<unknown>;
  codexCatalog: (args: { inputJson?: string }) => Promise<unknown>;
  modelsFetch: (args: { baseUrl: string; apiKey?: string; maxPages?: number }) => Promise<unknown>;
}

export const defaultProvidersApi: ProvidersApi = {
  describe: (args) => fusionProviderSchemaDescribe(args),
  validate: (args) => fusionProviderSchemaValidate(args),
  aggregateCatalog: (args) => fusionAggregateCatalogPreview(args),
  codexCatalog: (args) => fusionCodexCatalogPreview(args),
  modelsFetch: (args) => fusionExecModelsFetch(args),
};

export interface ModelsFetchView {
  models: string[];
  modelCount: number;
  error?: string;
}

/** 从模型拉取信封中抽取模型 id 列表与计数；后端字段不确定时做兼容回退。 */
export function extractModels(result: unknown): ModelsFetchView {
  if (typeof result !== "object" || result === null) {
    return { models: [], modelCount: 0, error: "返回结果不是对象" };
  }
  const rec = result as Record<string, unknown>;
  const hasModels = rec.models !== undefined;
  const rawModels = Array.isArray(rec.models) ? rec.models : Array.isArray(rec.modelIds) ? rec.modelIds : undefined;
  if (hasModels && !Array.isArray(rec.models)) {
    return { models: [], modelCount: 0, error: "models 字段不是数组" };
  }
  if (rawModels === undefined) {
    return { models: [], modelCount: 0 };
  }
  const models = rawModels.map((m) => {
    if (typeof m === "string") return m;
    if (typeof m === "object" && m !== null) {
      const item = m as Record<string, unknown>;
      return String(item.id ?? item.name ?? m);
    }
    return String(m);
  });
  const modelCount = typeof rec.modelCount === "number" ? rec.modelCount : models.length;
  const error = typeof rec.error === "string" && rec.error.trim() !== "" ? rec.error : undefined;
  return { models, modelCount, error };
}

export interface FlowOutcome {
  view: PreviewView | null;
  error: string | null;
}

/** Schema 字段描述交互流。 */
export async function runDescribeFlow(
  api: ProvidersApi,
  input: { appType: ProviderAppType },
): Promise<FlowOutcome> {
  try {
    const result = await api.describe({ appType: input.appType });
    return { view: toPreviewView(result), error: null };
  } catch (reason) {
    return { view: null, error: extractError(reason) };
  }
}

/** Schema 表单值校验交互流。 */
export async function runValidateFlow(
  api: ProvidersApi,
  input: { appType: ProviderAppType; valuesJson: string },
): Promise<FlowOutcome> {
  try {
    const result = await api.validate({
      appType: input.appType,
      valuesJson: normalizeOptionalJson(input.valuesJson),
    });
    return { view: toPreviewView(result), error: null };
  } catch (reason) {
    return { view: null, error: extractError(reason) };
  }
}

/** 聚合模型目录预览交互流。 */
export async function runAggregateCatalogFlow(
  api: ProvidersApi,
  input: { membersJson: string },
): Promise<FlowOutcome> {
  try {
    const result = await api.aggregateCatalog({ membersJson: normalizeOptionalJson(input.membersJson) });
    return { view: toPreviewView(result), error: null };
  } catch (reason) {
    return { view: null, error: extractError(reason) };
  }
}

/** Codex 目录预览交互流。 */
export async function runCodexCatalogFlow(
  api: ProvidersApi,
  input: { membersJson: string },
): Promise<FlowOutcome> {
  try {
    const result = await api.codexCatalog({ inputJson: normalizeOptionalJson(input.membersJson) });
    return { view: toPreviewView(result), error: null };
  } catch (reason) {
    return { view: null, error: extractError(reason) };
  }
}

/** 上游模型真实拉取交互流（只读网络调用，不落本地台账）。 */
export async function runModelsFetchFlow(
  api: ProvidersApi,
  input: { baseUrl: string; apiKey: string },
): Promise<{ models: ModelsFetchView; error: string | null }> {
  const baseUrl = input.baseUrl.trim();
  if (!baseUrl) return { models: { models: [], modelCount: 0 }, error: "Base URL 不能为空" };
  try {
    const result = await api.modelsFetch({
      baseUrl,
      apiKey: normalizeOptionalJson(input.apiKey),
      maxPages: 3,
    });
    const view = extractModels(result);
    return { models: view, error: view.error ?? null };
  } catch (reason) {
    return { models: { models: [], modelCount: 0 }, error: extractError(reason) };
  }
}
