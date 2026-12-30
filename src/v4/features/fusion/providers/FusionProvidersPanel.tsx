// W8-B7 · 融合供应商面板：Schema 描述 / 校验、聚合目录预览、上游模型真实拉取。
// 交互流在 providers-logic.ts 中以可注入 API 实现；本组件只负责状态与 JSX 挂载。

import { useCallback, useState } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { SectionCard } from "../../../ui";
import {
  PROVIDER_APPS,
  defaultProvidersApi,
  runAggregateCatalogFlow,
  runCodexCatalogFlow,
  runDescribeFlow,
  runModelsFetchFlow,
  runValidateFlow,
  type FlowOutcome,
  type ModelsFetchView,
  type ProviderAppType,
} from "./providers-logic";

function ResultBlock({ testId, outcome }: { testId: string; outcome: FlowOutcome }) {
  if (outcome.error) {
    return (
      <Alert variant="destructive" data-testid={`${testId}-error`} className="mt-2">
        <AlertTitle>请求失败</AlertTitle>
        <AlertDescription>{outcome.error}</AlertDescription>
      </Alert>
    );
  }
  if (!outcome.view) {
    return (
      <p className="text-xs text-muted-foreground mt-2" data-testid={`${testId}-placeholder`}>
        点击按钮后在这里展示只读预览结果。
      </p>
    );
  }
  return (
    <pre
      data-testid={testId}
      className="mt-2 max-h-60 overflow-auto rounded-md border border-border bg-card-2 p-2 text-xs whitespace-pre-wrap break-all"
    >
      {outcome.view.text}
    </pre>
  );
}

export function FusionProvidersPanel() {
  const [appType, setAppType] = useState<ProviderAppType>("claude");
  const [valuesJson, setValuesJson] = useState("");
  const [describeLoading, setDescribeLoading] = useState(false);
  const [describe, setDescribe] = useState<FlowOutcome>({ view: null, error: null });
  const [validateLoading, setValidateLoading] = useState(false);
  const [validate, setValidate] = useState<FlowOutcome>({ view: null, error: null });

  const [membersJson, setMembersJson] = useState("[]");
  const [catalogLoading, setCatalogLoading] = useState(false);
  const [aggregate, setAggregate] = useState<FlowOutcome>({ view: null, error: null });
  const [codex, setCodex] = useState<FlowOutcome>({ view: null, error: null });

  const [baseUrl, setBaseUrl] = useState("https://api.openai.com");
  const [apiKey, setApiKey] = useState("");
  const [modelsLoading, setModelsLoading] = useState(false);
  const [models, setModels] = useState<ModelsFetchView>({ models: [], modelCount: 0 });
  const [modelsError, setModelsError] = useState<string | null>(null);

  const onDescribe = useCallback(async () => {
    setDescribeLoading(true);
    setDescribe({ view: null, error: null });
    const outcome = await runDescribeFlow(defaultProvidersApi, { appType });
    setDescribe(outcome);
    setDescribeLoading(false);
  }, [appType]);

  const onValidate = useCallback(async () => {
    setValidateLoading(true);
    setValidate({ view: null, error: null });
    const outcome = await runValidateFlow(defaultProvidersApi, { appType, valuesJson });
    setValidate(outcome);
    setValidateLoading(false);
  }, [appType, valuesJson]);

  const onCatalogs = useCallback(async () => {
    setCatalogLoading(true);
    setAggregate({ view: null, error: null });
    setCodex({ view: null, error: null });
    const aggregateOutcome = await runAggregateCatalogFlow(defaultProvidersApi, { membersJson });
    setAggregate(aggregateOutcome);
    const codexOutcome = await runCodexCatalogFlow(defaultProvidersApi, { membersJson });
    setCodex(codexOutcome);
    setCatalogLoading(false);
  }, [membersJson]);

  const onModelsFetch = useCallback(async () => {
    setModelsLoading(true);
    setModels({ models: [], modelCount: 0 });
    setModelsError(null);
    const outcome = await runModelsFetchFlow(defaultProvidersApi, { baseUrl, apiKey });
    setModels(outcome.models);
    setModelsError(outcome.error);
    setModelsLoading(false);
  }, [baseUrl, apiKey]);

  return (
    <SectionCard
      role="fusion-providers-panel"
      title="融合供应商目录（只读预览）"
      subtitle="Schema 描述 / 表单校验 · 聚合与 Codex 目录预览 · 上游模型拉取"
      className="mt-4"
    >
      <div className="space-y-5">
        {/* 1. Provider Schema 字段描述与表单校验 */}
        <div className="space-y-2">
          <h3 className="text-sm font-medium">Provider Schema 字段描述与校验</h3>
          <div className="flex flex-wrap items-end gap-3">
            <div className="space-y-1">
              <Label htmlFor="fusion-providers-app">客户端类型</Label>
              <Select value={appType} onValueChange={(v) => setAppType(v as ProviderAppType)}>
                <SelectTrigger id="fusion-providers-app" data-testid="fusion-providers-app-trigger" className="w-[180px]">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {PROVIDER_APPS.map((item) => (
                    <SelectItem key={item} value={item}>
                      {item}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
            <Button
              type="button"
              size="sm"
              data-testid="fusion-providers-describe-button"
              disabled={describeLoading}
              onClick={() => void onDescribe()}
            >
              {describeLoading ? "加载中…" : "加载 Schema 字段描述"}
            </Button>
          </div>
          <ResultBlock testId="fusion-providers-describe-result" outcome={describe} />

          <div className="space-y-1">
            <Label htmlFor="fusion-providers-values">表单值 JSON（可选）</Label>
            <Textarea
              id="fusion-providers-values"
              data-testid="fusion-providers-values"
              rows={2}
              placeholder="{}"
              value={valuesJson}
              onChange={(e) => setValuesJson(e.target.value)}
            />
          </div>
          <Button
            type="button"
            size="sm"
            data-testid="fusion-providers-validate-button"
            disabled={validateLoading}
            onClick={() => void onValidate()}
          >
            {validateLoading ? "校验中…" : "校验表单值"}
          </Button>
          <ResultBlock testId="fusion-providers-validate-result" outcome={validate} />
        </div>

        {/* 2. 聚合模型目录预览 */}
        <div className="space-y-2">
          <h3 className="text-sm font-medium">聚合模型目录预览</h3>
          <div className="space-y-1">
            <Label htmlFor="fusion-providers-members">成员配置 JSON</Label>
            <Textarea
              id="fusion-providers-members"
              data-testid="fusion-providers-members"
              rows={2}
              placeholder="[]"
              value={membersJson}
              onChange={(e) => setMembersJson(e.target.value)}
            />
          </div>
          <Button
            type="button"
            size="sm"
            data-testid="fusion-providers-catalog-button"
            disabled={catalogLoading}
            onClick={() => void onCatalogs()}
          >
            {catalogLoading ? "预览中…" : "加载聚合 / Codex 目录预览"}
          </Button>
          <ResultBlock testId="fusion-providers-aggregate-result" outcome={aggregate} />
          <ResultBlock testId="fusion-providers-codex-result" outcome={codex} />
        </div>

        {/* 3. 上游模型真实拉取（只读网络调用） */}
        <div className="space-y-2">
          <h3 className="text-sm font-medium">上游模型真实拉取</h3>
          <div className="flex flex-wrap items-end gap-3">
            <div className="space-y-1">
              <Label htmlFor="fusion-providers-base-url">上游 Base URL</Label>
              <Input
                id="fusion-providers-base-url"
                data-testid="fusion-providers-base-url"
                value={baseUrl}
                onChange={(e) => setBaseUrl(e.target.value)}
                className="w-64"
              />
            </div>
            <div className="space-y-1">
              <Label htmlFor="fusion-providers-api-key">API Key（可选，不回显）</Label>
              <Input
                id="fusion-providers-api-key"
                data-testid="fusion-providers-api-key"
                type="password"
                autoComplete="off"
                value={apiKey}
                onChange={(e) => setApiKey(e.target.value)}
                className="w-56"
              />
            </div>
            <Button
              type="button"
              size="sm"
              data-testid="fusion-providers-models-button"
              disabled={modelsLoading}
              onClick={() => void onModelsFetch()}
            >
              {modelsLoading ? "拉取中…" : "获取模型列表"}
            </Button>
          </div>
          {modelsError ? (
            <Alert variant="destructive" data-testid="fusion-providers-models-error" className="mt-2">
              <AlertTitle>拉取失败</AlertTitle>
              <AlertDescription>{modelsError}</AlertDescription>
            </Alert>
          ) : null}
          <div data-testid="fusion-providers-models-summary" className="text-xs text-muted-foreground">
            模型数量：{models.modelCount}
          </div>
          {models.models.length > 0 ? (
            <ul data-testid="fusion-providers-models-list" className="mt-1 space-y-1">
              {models.models.map((model) => (
                <li key={model} className="rounded-md border border-border bg-card-2 px-2 py-1 text-xs mono">
                  {model}
                </li>
              ))}
            </ul>
          ) : null}
        </div>
      </div>
    </SectionCard>
  );
}
