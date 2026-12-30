// W8-B7 · 融合配置面板：两段式事务下发（预览 → AlertDialog 二次确认 → 落盘）、
// 合并安全预检、运行模式切换。交互流在 config-logic.ts 中以可注入 API 实现。

import { useCallback, useState } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import {
  AlertDialog,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { SectionCard } from "../../../ui";
import {
  CONFIG_MODES,
  buildConfigPreviewSummary,
  defaultConfigExecApi,
  runConfigApplyFlow,
  runConfigPreviewFlow,
  runModeSwitchFlow,
  type ConfigMode,
  type ExecFlowResult,
} from "./config-logic";
import {
  fusionSchemaSafetyCheck,
  fusionYamlMergePreview,
} from "@/lib/api/fusion-wave4";
import { extractError, toPreviewView, type FlowOutcome } from "../routing/routing-logic";

const DEFAULT_FILES_JSON = '[{"path":"settings.json","content":"{\\"env\\":{\\"EXAMPLE\\":\\"1\\"}}"}]';

export function FusionConfigPanel() {
  // ---- 1. 配置下发两段式 ----
  const [targetRoot, setTargetRoot] = useState("fusion-sandbox/claude");
  const [filesJson, setFilesJson] = useState(DEFAULT_FILES_JSON);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [preview, setPreview] = useState<FlowOutcome>({ view: null, error: null });
  const [applyDialogOpen, setApplyDialogOpen] = useState(false);
  const [applying, setApplying] = useState(false);
  const [applyResult, setApplyResult] = useState<ExecFlowResult | null>(null);

  // ---- 2. 合并安全预检 ----
  const [precheckFormat, setPrecheckFormat] = useState<"dotenv" | "yaml" | "json">("yaml");
  const [precheckText, setPrecheckText] = useState("");
  const [precheckLoading, setPrecheckLoading] = useState(false);
  const [precheck, setPrecheck] = useState<FlowOutcome>({ view: null, error: null });

  // ---- 3. 运行模式切换 ----
  const [app, setApp] = useState("claude");
  const [mode, setMode] = useState<ConfigMode>("direct");
  const [proxyRoute, setProxyRoute] = useState("");
  const [switchDialogOpen, setSwitchDialogOpen] = useState(false);
  const [switching, setSwitching] = useState(false);
  const [switchResult, setSwitchResult] = useState<ExecFlowResult | null>(null);

  const onPreview = useCallback(async () => {
    setPreviewLoading(true);
    setPreview({ view: null, error: null });
    const outcome = await runConfigPreviewFlow({ targetRoot, filesJson });
    setPreview(outcome);
    setPreviewLoading(false);
  }, [targetRoot, filesJson]);

  const onRequestApply = useCallback(() => {
    const summary = buildConfigPreviewSummary(filesJson, targetRoot);
    if (!summary.ok) {
      setApplyResult({ ok: false, confirmed: false, error: summary.error });
      return;
    }
    setApplyResult(null);
    setApplyDialogOpen(true);
  }, [filesJson, targetRoot]);

  const onConfirmApply = useCallback(async () => {
    setApplying(true);
    const result = await runConfigApplyFlow(defaultConfigExecApi, { filesJson, targetRoot }, { confirmed: true });
    setApplyResult(result);
    if (result.ok) setApplyDialogOpen(false);
    setApplying(false);
  }, [filesJson, targetRoot]);

  const onPrecheck = useCallback(
    async (kind: "yaml" | "schema") => {
      setPrecheckLoading(true);
      setPrecheck({ view: null, error: null });
      try {
        const result =
          kind === "yaml"
            ? await fusionYamlMergePreview({ yamlText: precheckText })
            : await fusionSchemaSafetyCheck({ schemaJson: precheckText });
        setPrecheck({ view: toPreviewView(result), error: null });
      } catch (reason) {
        setPrecheck({ view: null, error: extractError(reason) });
      }
      setPrecheckLoading(false);
    },
    [precheckText],
  );

  const onRequestSwitch = useCallback(() => {
    setSwitchResult(null);
    setSwitchDialogOpen(true);
  }, []);

  const onConfirmSwitch = useCallback(async () => {
    setSwitching(true);
    const result = await runModeSwitchFlow(
      defaultConfigExecApi,
      { app, mode, proxyRoute },
      { confirmed: true },
    );
    setSwitchResult(result);
    if (result.ok) setSwitchDialogOpen(false);
    setSwitching(false);
  }, [app, mode, proxyRoute]);

  const summary = buildConfigPreviewSummary(filesJson, targetRoot);

  return (
    <SectionCard
      role="fusion-config-panel"
      title="融合配置与事务下发"
      subtitle="配置下发两段式 · 合并安全预检 · 运行模式切换"
      className="mt-4"
    >
      <Tabs defaultValue="apply" data-testid="fusion-config-tabs">
        <TabsList>
          <TabsTrigger value="apply" data-testid="fusion-config-tab-apply">配置下发</TabsTrigger>
          <TabsTrigger value="precheck" data-testid="fusion-config-tab-precheck">合并安全预检</TabsTrigger>
          <TabsTrigger value="mode" data-testid="fusion-config-tab-mode">运行模式</TabsTrigger>
        </TabsList>

        {/* Tab 1：配置下发两段式 */}
        <TabsContent value="apply" forceMount className="space-y-3">
          <div className="space-y-1">
            <Label htmlFor="fusion-config-target-root">目标相对根</Label>
            <Input
              id="fusion-config-target-root"
              data-testid="fusion-config-target-root"
              value={targetRoot}
              onChange={(e) => setTargetRoot(e.target.value)}
            />
            <p className="text-xs text-muted-foreground">仅允许写入当前配置主目录下的沙箱目录；不得使用绝对路径或 .. 段。</p>
          </div>
          <div className="space-y-1">
            <Label htmlFor="fusion-config-files">文件列表 JSON</Label>
            <Textarea
              id="fusion-config-files"
              data-testid="fusion-config-files"
              rows={3}
              value={filesJson}
              onChange={(e) => setFilesJson(e.target.value)}
            />
          </div>
          <div className="flex flex-wrap items-center gap-3">
            <Button
              type="button"
              size="sm"
              variant="outline"
              data-testid="fusion-config-preview-button"
              disabled={previewLoading}
              onClick={() => void onPreview()}
            >
              {previewLoading ? "预览中…" : "生成写入预览"}
            </Button>
            <Button
              type="button"
              size="sm"
              data-testid="fusion-config-apply-button"
              disabled={applying}
              onClick={onRequestApply}
            >
              {applying ? "写入中…" : "确认执行事务写入"}
            </Button>
            <span className="text-xs text-muted-foreground">文件数：{summary.fileCount}</span>
          </div>
          {preview.error ? (
            <Alert variant="destructive" data-testid="fusion-config-preview-error">
              <AlertTitle>预览失败</AlertTitle>
              <AlertDescription>{preview.error}</AlertDescription>
            </Alert>
          ) : preview.view ? (
            <pre
              data-testid="fusion-config-preview-result"
              className="max-h-60 overflow-auto rounded-md border border-border bg-card-2 p-2 text-xs whitespace-pre-wrap break-all"
            >
              {preview.view.text}
            </pre>
          ) : null}
          {applyResult ? (
            applyResult.ok ? (
              <Alert data-testid="fusion-config-apply-success">
                <AlertTitle>事务写入成功</AlertTitle>
                <AlertDescription>已按确认事务写入 {summary.fileCount} 个文件。</AlertDescription>
              </Alert>
            ) : (
              <Alert variant="destructive" data-testid="fusion-config-apply-error">
                <AlertTitle>写入未完成</AlertTitle>
                <AlertDescription>{applyResult.error ?? "未知错误"}</AlertDescription>
              </Alert>
            )
          ) : null}

          <AlertDialog open={applyDialogOpen} onOpenChange={(open) => { if (!applying) setApplyDialogOpen(open); }}>
            <AlertDialogContent>
              <AlertDialogTitle>确认事务写入</AlertDialogTitle>
              <AlertDialogDescription>
                目标根：{targetRoot}；文件数：{summary.fileCount}。
                确认后将以事务方式写入当前配置主目录下的沙箱目录；取消则不写入任何文件。
              </AlertDialogDescription>
              <div className="mt-4 flex justify-end gap-2">
                <Button
                  type="button"
                  variant="outline"
                  data-testid="fusion-config-apply-cancel"
                  disabled={applying}
                  onClick={() => setApplyDialogOpen(false)}
                >
                  取消
                </Button>
                <Button
                  type="button"
                  data-testid="fusion-config-apply-confirm"
                  disabled={applying}
                  onClick={() => void onConfirmApply()}
                >
                  {applying ? "写入中…" : "确认写入"}
                </Button>
              </div>
            </AlertDialogContent>
          </AlertDialog>
        </TabsContent>

        {/* Tab 2：dotenv / YAML / Schema 合并安全预检 */}
        <TabsContent value="precheck" forceMount className="space-y-3">
          <div className="space-y-1">
            <Label htmlFor="fusion-config-precheck-format">文本格式</Label>
            <Select value={precheckFormat} onValueChange={(v) => setPrecheckFormat(v as typeof precheckFormat)}>
              <SelectTrigger id="fusion-config-precheck-format" data-testid="fusion-config-precheck-format-trigger" className="w-[180px]">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="dotenv">dotenv</SelectItem>
                <SelectItem value="yaml">yaml</SelectItem>
                <SelectItem value="json">json</SelectItem>
              </SelectContent>
            </Select>
          </div>
          <div className="space-y-1">
            <Label htmlFor="fusion-config-precheck-text">待预检文本</Label>
            <Textarea
              id="fusion-config-precheck-text"
              data-testid="fusion-config-precheck-text"
              rows={4}
              value={precheckText}
              onChange={(e) => setPrecheckText(e.target.value)}
            />
          </div>
          <div className="flex flex-wrap gap-3">
            <Button
              type="button"
              size="sm"
              variant="outline"
              data-testid="fusion-config-precheck-yaml-button"
              disabled={precheckLoading}
              onClick={() => void onPrecheck("yaml")}
            >
              YAML 合并预检
            </Button>
            <Button
              type="button"
              size="sm"
              variant="outline"
              data-testid="fusion-config-precheck-schema-button"
              disabled={precheckLoading}
              onClick={() => void onPrecheck("schema")}
            >
              Schema 安全预检
            </Button>
          </div>
          {precheck.error ? (
            <Alert variant="destructive" data-testid="fusion-config-precheck-error">
              <AlertTitle>预检失败</AlertTitle>
              <AlertDescription>{precheck.error}</AlertDescription>
            </Alert>
          ) : precheck.view ? (
            <pre
              data-testid="fusion-config-precheck-result"
              className="max-h-60 overflow-auto rounded-md border border-border bg-card-2 p-2 text-xs whitespace-pre-wrap break-all"
            >
              {precheck.view.text}
            </pre>
          ) : null}
        </TabsContent>

        {/* Tab 3：运行模式切换（直连 / 代理） */}
        <TabsContent value="mode" forceMount className="space-y-3">
          <div className="flex flex-wrap items-end gap-3">
            <div className="space-y-1">
              <Label htmlFor="fusion-config-mode-app">应用</Label>
              <Input
                id="fusion-config-mode-app"
                data-testid="fusion-config-mode-app"
                value={app}
                onChange={(e) => setApp(e.target.value)}
                className="w-40"
              />
            </div>
            <div className="space-y-1">
              <Label htmlFor="fusion-config-mode-value">运行模式</Label>
              <Select value={mode} onValueChange={(v) => setMode(v as ConfigMode)}>
                <SelectTrigger id="fusion-config-mode-value" data-testid="fusion-config-mode-trigger" className="w-[160px]">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {CONFIG_MODES.map((item) => (
                    <SelectItem key={item} value={item}>
                      {item}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
            <div className="space-y-1">
              <Label htmlFor="fusion-config-proxy-route">代理路由（可选）</Label>
              <Input
                id="fusion-config-proxy-route"
                data-testid="fusion-config-proxy-route"
                value={proxyRoute}
                onChange={(e) => setProxyRoute(e.target.value)}
                className="w-48"
              />
            </div>
            <Button
              type="button"
              size="sm"
              data-testid="fusion-config-switch-button"
              disabled={switching}
              onClick={onRequestSwitch}
            >
              {switching ? "切换中…" : "切换运行模式"}
            </Button>
          </div>
          {switchResult ? (
            switchResult.ok ? (
              <Alert data-testid="fusion-config-switch-success">
                <AlertTitle>模式切换成功</AlertTitle>
                <AlertDescription>
                  {app} → {mode}
                  {switchResult.envelope && typeof switchResult.envelope.liveStatePath === "string"
                    ? `（状态文件：${String(switchResult.envelope.liveStatePath)}）`
                    : ""}
                </AlertDescription>
              </Alert>
            ) : (
              <Alert variant="destructive" data-testid="fusion-config-switch-error">
                <AlertTitle>切换未完成</AlertTitle>
                <AlertDescription>{switchResult.error ?? "未知错误"}</AlertDescription>
              </Alert>
            )
          ) : null}

          <AlertDialog open={switchDialogOpen} onOpenChange={(open) => { if (!switching) setSwitchDialogOpen(open); }}>
            <AlertDialogContent>
              <AlertDialogTitle>确认切换运行模式</AlertDialogTitle>
              <AlertDialogDescription>
                应用 {app} 将切换为 {mode}
                {proxyRoute.trim() !== "" ? `（代理路由：${proxyRoute}）` : ""}。
                确认后写入客户端模式状态；取消则不切换。
              </AlertDialogDescription>
              <div className="mt-4 flex justify-end gap-2">
                <Button
                  type="button"
                  variant="outline"
                  data-testid="fusion-config-switch-cancel"
                  disabled={switching}
                  onClick={() => setSwitchDialogOpen(false)}
                >
                  取消
                </Button>
                <Button
                  type="button"
                  data-testid="fusion-config-switch-confirm"
                  disabled={switching}
                  onClick={() => void onConfirmSwitch()}
                >
                  {switching ? "切换中…" : "确认切换"}
                </Button>
              </div>
            </AlertDialogContent>
          </AlertDialog>
        </TabsContent>
      </Tabs>
    </SectionCard>
  );
}
