// W8-B7 · 融合配置面板：两段式事务下发（预览 → AlertDialog 二次确认 → 落盘）、
// 合并安全预检、运行模式切换。交互流在 config-logic.ts 中以可注入 API 实现。

import { useCallback, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import {
  AlertDialog,
  AlertDialogCancel,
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
  type ConfigPreview,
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
  const [preview, setPreview] = useState<ConfigPreview>({});
  const generation = useRef(0);
  const writing = useRef(false);
  const previewButton = useRef<HTMLButtonElement>(null);
  const switchButton = useRef<HTMLButtonElement>(null);
  const { plan } = preview;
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

  const invalidate = () => {
    generation.current++;
    setApplyDialogOpen(false);
    setPreview({});
    setPreviewLoading(false);
    setApplyResult(null);
  };

  const onPreview = async () => {
    invalidate();
    const request = generation.current;
    setPreviewLoading(true);
    const outcome = await runConfigPreviewFlow({ targetRoot, filesJson });
    if (request !== generation.current) return;
    setPreview(outcome);
    setPreviewLoading(false);
  };

  const onConfirmApply = async () => {
    if (!plan || writing.current || !applyDialogOpen) return;
    writing.current = true;
    setApplying(true);
    const result = await runConfigApplyFlow(defaultConfigExecApi, { filesJson, targetRoot }, { confirmed: true, plan });
    invalidate();
    setApplyResult(result);
    setApplying(false);
    writing.current = false;
  };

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
              disabled={applying}
              onChange={(e) => { invalidate(); setTargetRoot(e.target.value); }}
            />
            <p className="text-xs text-muted-foreground">仅限 fusion-sandbox/ 下的相对路径，使用 / 分隔。沙箱文件不会更新正式客户端配置。</p>
          </div>
          <div className="space-y-1">
            <Label htmlFor="fusion-config-files">文件列表 JSON</Label>
            <Textarea
              id="fusion-config-files"
              data-testid="fusion-config-files"
              rows={3}
              value={filesJson}
              disabled={applying}
              onChange={(e) => { invalidate(); setFilesJson(e.target.value); }}
            />
          </div>
          <div className="flex flex-wrap items-center gap-3">
            <Button
              type="button"
              size="sm"
              variant="outline"
              data-testid="fusion-config-preview-button"
              ref={previewButton}
              disabled={previewLoading || applying}
              onClick={() => void onPreview()}
            >
              {previewLoading ? "预览中…" : "生成写入预览"}
            </Button>
            <Button
              type="button"
              size="sm"
              data-testid="fusion-config-apply-button"
              disabled={!plan || applying}
              onClick={() => { if (plan) setApplyDialogOpen(true); }}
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
          ) : plan ? (
            <pre
              data-testid="fusion-config-preview-result"
              className="max-h-60 overflow-auto rounded-md border border-border bg-card-2 p-2 text-xs whitespace-pre-wrap break-all"
            >
              {`${plan.demo ? "演示 · 仅内存" : "本地沙箱 · 计划有效期 5 分钟"}：${plan.targetRoot}\n`}
              {plan.files.map(f => `${f.path} · ${f.action} · ${f.bytes} 字节\n${f.before ?? "不存在"} → ${f.after}${f.fields ? `\n${f.fields}` : ""}`).join("\n")}
            </pre>
          ) : null}
          {applyResult ? (
            applyResult.ok ? (
              <Alert data-testid="fusion-config-apply-success">
                <AlertTitle>{applyResult.envelope?.demo ? "演示完成（仅内存）" : "沙箱回读一致"}</AlertTitle>
                <AlertDescription className="break-all">
                  {targetRoot}：已核对 {summary.fileCount} 个文件，变更 {String(applyResult.envelope?.writtenCount)} 个。
                  {Array.isArray(applyResult.envelope?.files) && applyResult.envelope.files.map(file => (
                    <span className="block" key={file.path}>{file.path} · {file.readbackVersion ?? file.readbackSha256}</span>
                  ))}
                </AlertDescription>
              </Alert>
            ) : (
              <Alert variant="destructive" data-testid="fusion-config-apply-error">
                <AlertTitle>未能确认写入结果，请重新预览</AlertTitle>
                <AlertDescription>{applyResult.error ?? "未知错误"}</AlertDescription>
              </Alert>
            )
          ) : null}

          <AlertDialog open={applyDialogOpen} onOpenChange={(open) => { if (!open && !writing.current) invalidate(); }}>
            <AlertDialogContent onCloseAutoFocus={e => { e.preventDefault(); previewButton.current?.focus(); }}>
              <AlertDialogTitle>确认事务写入</AlertDialogTitle>
              <AlertDialogDescription className="break-all">
                目标根：{plan?.targetRoot}；文件数：{plan?.files.length}。
                {plan?.demo ? "仅模拟写入内存，不落盘。" : "仅写入本地沙箱，不更新正式配置。"}取消后需重新预览。
              </AlertDialogDescription>
              <div className="mt-4 flex justify-end gap-2">
                <AlertDialogCancel
                  data-testid="fusion-config-apply-cancel"
                  disabled={applying}
                >
                  取消
                </AlertDialogCancel>
                <Button
                  type="button"
                  data-testid="fusion-config-apply-confirm"
                  disabled={applying || !plan}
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
              ref={switchButton}
              disabled={switching}
              onClick={onRequestSwitch}
            >
              {switching ? "切换中…" : "切换运行模式"}
            </Button>
          </div>
          {switchResult ? (
            switchResult.ok ? (
              <Alert data-testid="fusion-config-switch-success">
                <AlertTitle>{switchResult.envelope?.demo ? "模式演示完成（仅内存）" : "模式状态已保存（未验证流量切换）"}</AlertTitle>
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
            <AlertDialogContent onCloseAutoFocus={e => { e.preventDefault(); switchButton.current?.focus(); }}>
              <AlertDialogTitle>确认切换运行模式</AlertDialogTitle>
              <AlertDialogDescription>
                应用 {app} 将切换为 {mode}
                {proxyRoute.trim() !== "" ? `（代理路由：${proxyRoute}）` : ""}。
                仅保存模式状态，不代表流量已切换。演示模式只更新内存。
              </AlertDialogDescription>
              <div className="mt-4 flex justify-end gap-2">
                <AlertDialogCancel
                  data-testid="fusion-config-switch-cancel"
                  disabled={switching}
                >
                  取消
                </AlertDialogCancel>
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
