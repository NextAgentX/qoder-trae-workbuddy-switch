// B8 · 插件页融合面板：技能包安全扫描 + 审批状态机（register → approve → consume_once 一次性消费）。
// 所有执行型动作先经 AlertDialog 二次确认；预览类动作只读调用 wave4/wave56 wrapper。

import { useRef, useState } from "react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";

import { fusionSkillSecurityScan } from "@/lib/api/fusion-wave4";
import { fusionPullSyncPlanPreview, fusionSkillsArchivePreview } from "@/lib/api/fusion-wave56";
import { fusionExecLibrarySkillApprove } from "@/lib/api/fusion-exec";

import {
  approveSkill,
  archiveSummary,
  canApprove,
  canConsume,
  canRegister,
  consumeSkill,
  initialSkillMachine,
  pullSyncSummary,
  registerSkill,
  type ApproveApiFn,
  type SkillMachine,
} from "./plugins-logic";

const DEFAULT_SKILLS_JSON = '[{"name":"demo-skill","content":"# demo skill\\nbody"}]';

function resultText(value: unknown): string {
  if (value === null || value === undefined) return "（暂无结果）";
  try {
    return JSON.stringify(value, null, 2);
  } catch {
    return String(value);
  }
}

export function FusionPluginsWorkbench() {
  // 归档预览
  const [skillsJson, setSkillsJson] = useState(DEFAULT_SKILLS_JSON);
  const [archiveResult, setArchiveResult] = useState<unknown>(null);
  const [syncResult, setSyncResult] = useState<unknown>(null);
  // 拉取 / 扫描 Tab
  const [baseUrl, setBaseUrl] = useState("https://magpie.example");
  const [dirName, setDirName] = useState("community");
  const [scanFile, setScanFile] = useState("demo-skill.md");
  const [scanContent, setScanContent] = useState("# demo skill\nbody");
  const [scanResult, setScanResult] = useState<unknown>(null);
  // 审批状态机
  const [source, setSource] = useState("community/demo-skill");
  const [target, setTarget] = useState("claude");
  const [machine, setMachine] = useState<SkillMachine>(initialSkillMachine());
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  // 二次确认
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [confirmLabel, setConfirmLabel] = useState("");
  const pendingAction = useRef<(() => Promise<void>) | null>(null);

  const approveApi: ApproveApiFn = async (args) =>
    fusionExecLibrarySkillApprove({
      action: args.action,
      requestId: args.requestId,
      source: args.source,
      target: args.target,
      confirm: args.confirm,
    });

  const openConfirm = (label: string, action: () => Promise<void>) => {
    setConfirmLabel(label);
    pendingAction.current = action;
    setConfirmOpen(true);
  };

  const onConfirm = async () => {
    const action = pendingAction.current;
    setConfirmOpen(false);
    pendingAction.current = null;
    if (action) await action();
  };

  const runGuarded = async (action: () => Promise<void>) => {
    setBusy(true);
    setNotice(null);
    try {
      await action();
    } catch (err) {
      setNotice(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleArchivePreview = () => {
    void runGuarded(async () => {
      const [archive, sync] = await Promise.all([
        fusionSkillsArchivePreview({ skillsJson, maxTotalBytes: 65536 }),
        fusionPullSyncPlanPreview({ base: baseUrl, dir: dirName }),
      ]);
      setArchiveResult(archiveSummary(archive));
      setSyncResult(pullSyncSummary(sync));
    });
  };

  const handleSyncPlan = () => {
    void runGuarded(async () => {
      const sync = await fusionPullSyncPlanPreview({ base: baseUrl, dir: dirName });
      setSyncResult(pullSyncSummary(sync));
    });
  };

  const handleScan = () => {
    void runGuarded(async () => {
      const scan = await fusionSkillSecurityScan({ file: scanFile, content: scanContent });
      setScanResult(scan);
    });
  };

  const handleRegister = () =>
    openConfirm(`登记技能申请：${source} → ${target}`, () =>
      runGuarded(async () => {
        const next = await registerSkill(approveApi, source, target);
        setMachine(next);
        setNotice(next.error);
      }),
    );

  const handleApprove = () =>
    openConfirm(`审批通过：申请 ${machine.requestId ?? ""}`, () =>
      runGuarded(async () => {
        const next = await approveSkill(approveApi, machine.requestId);
        setMachine(next);
        setNotice(next.error);
      }),
    );

  const handleConsume = () =>
    openConfirm(`一次性消费安装：申请 ${machine.requestId ?? ""}（消费后不可重复使用）`, () =>
      runGuarded(async () => {
        const next = await consumeSkill(approveApi, machine.requestId);
        setMachine(next);
        setNotice(next.error);
      }),
    );

  const badgeVariant =
    machine.state === "Approved" ? "success"
    : machine.state === "Pending" ? "warning"
    : machine.state === "Consumed" ? "secondary"
    : "outline";

  return (
    <Card data-testid="fusion-plugins-workbench" className="mt-6">
      <CardHeader>
        <CardTitle>融合技能包 · 安全扫描与审批</CardTitle>
        <CardDescription>技能归档 / 拉取计划只读预览；审批状态机一次性消费，防重放。</CardDescription>
      </CardHeader>
      <CardContent>
        <Tabs defaultValue="skills">
          <TabsList>
            <TabsTrigger value="skills">审批状态机</TabsTrigger>
            <TabsTrigger value="pull">拉取核验与安全扫描</TabsTrigger>
          </TabsList>

          <TabsContent value="skills">
            <div className="grid gap-4">
              <div className="grid gap-2">
                <Label htmlFor="fusion-plugins-skills-input">技能清单 JSON</Label>
                <Textarea
                  id="fusion-plugins-skills-input"
                  data-testid="fusion-plugins-skills-input"
                  rows={4}
                  value={skillsJson}
                  onChange={(e) => setSkillsJson(e.target.value)}
                />
                <Button
                  type="button"
                  variant="outline"
                  data-testid="fusion-plugins-archive-preview-btn"
                  onClick={handleArchivePreview}
                  disabled={busy}
                >
                  生成技能包预览
                </Button>
              </div>

              <div className="grid gap-2 md:grid-cols-2">
                <pre
                  data-testid="fusion-plugins-archive-result"
                  className="max-h-40 overflow-auto rounded-md border p-3 text-xs"
                >
                  {resultText(archiveResult)}
                </pre>
                <pre
                  data-testid="fusion-plugins-sync-plan-result"
                  className="max-h-40 overflow-auto rounded-md border p-3 text-xs"
                >
                  {resultText(syncResult)}
                </pre>
              </div>

              <div className="grid gap-3 rounded-md border p-4">
                <div className="flex items-center gap-3">
                  <Label>审批状态</Label>
                  <Badge variant={badgeVariant} data-testid="fusion-plugins-state-badge">
                    {machine.state}
                  </Badge>
                  {machine.requestId ? (
                    <span className="text-xs text-muted-foreground">请求 ID：{machine.requestId}</span>
                  ) : null}
                </div>
                <div className="grid gap-2 md:grid-cols-2">
                  <div className="grid gap-1">
                    <Label htmlFor="fusion-plugins-source-input">技能来源</Label>
                    <Input
                      id="fusion-plugins-source-input"
                      data-testid="fusion-plugins-source-input"
                      value={source}
                      onChange={(e) => setSource(e.target.value)}
                    />
                  </div>
                  <div className="grid gap-1">
                    <Label htmlFor="fusion-plugins-target-input">目标客户端</Label>
                    <Input
                      id="fusion-plugins-target-input"
                      data-testid="fusion-plugins-target-input"
                      value={target}
                      onChange={(e) => setTarget(e.target.value)}
                    />
                  </div>
                </div>
                <div className="flex flex-wrap gap-2">
                  <Button
                    type="button"
                    data-testid="fusion-plugins-register-btn"
                    onClick={handleRegister}
                    disabled={busy || !canRegister(machine)}
                  >
                    1. 登记申请（Pending）
                  </Button>
                  <Button
                    type="button"
                    variant="outline"
                    data-testid="fusion-plugins-approve-btn"
                    onClick={handleApprove}
                    disabled={busy || !canApprove(machine)}
                  >
                    2. 审批通过（Approve）
                  </Button>
                  <Button
                    type="button"
                    variant="outline"
                    data-testid="fusion-plugins-consume-btn"
                    onClick={handleConsume}
                    disabled={busy || !canConsume(machine)}
                  >
                    3. 一次性消费安装（Consume Once）
                  </Button>
                </div>
                {machine.state === "Consumed" ? (
                  <Alert data-testid="fusion-plugins-consumed-note">
                    <AlertDescription>已一次性消费，不可重复使用。</AlertDescription>
                  </Alert>
                ) : null}
                {notice ? (
                  <Alert variant="destructive" data-testid="fusion-plugins-error">
                    <AlertDescription>{notice}</AlertDescription>
                  </Alert>
                ) : null}
              </div>
            </div>
          </TabsContent>

          <TabsContent value="pull">
            <div className="grid gap-4">
              <div className="grid gap-2 md:grid-cols-2">
                <div className="grid gap-1">
                  <Label htmlFor="fusion-plugins-base-input">基础 URL</Label>
                  <Input
                    id="fusion-plugins-base-input"
                    data-testid="fusion-plugins-base-input"
                    value={baseUrl}
                    onChange={(e) => setBaseUrl(e.target.value)}
                  />
                </div>
                <div className="grid gap-1">
                  <Label htmlFor="fusion-plugins-dir-input">目录名</Label>
                  <Input
                    id="fusion-plugins-dir-input"
                    data-testid="fusion-plugins-dir-input"
                    value={dirName}
                    onChange={(e) => setDirName(e.target.value)}
                  />
                </div>
              </div>
              <Button
                type="button"
                variant="outline"
                data-testid="fusion-plugins-sync-plan-btn"
                onClick={handleSyncPlan}
                disabled={busy}
              >
                拉取同步计划预览
              </Button>
              <div className="grid gap-2">
                <Label htmlFor="fusion-plugins-scan-file-input">技能文件名</Label>
                <Input
                  id="fusion-plugins-scan-file-input"
                  data-testid="fusion-plugins-scan-file-input"
                  value={scanFile}
                  onChange={(e) => setScanFile(e.target.value)}
                />
                <Label htmlFor="fusion-plugins-scan-content-input">技能内容</Label>
                <Textarea
                  id="fusion-plugins-scan-content-input"
                  data-testid="fusion-plugins-scan-content-input"
                  rows={4}
                  value={scanContent}
                  onChange={(e) => setScanContent(e.target.value)}
                />
                <Button
                  type="button"
                  variant="outline"
                  data-testid="fusion-plugins-scan-btn"
                  onClick={handleScan}
                  disabled={busy}
                >
                  安全扫描
                </Button>
                <pre
                  data-testid="fusion-plugins-scan-result"
                  className="max-h-40 overflow-auto rounded-md border p-3 text-xs"
                >
                  {resultText(scanResult)}
                </pre>
              </div>
            </div>
          </TabsContent>
        </Tabs>
      </CardContent>

      <AlertDialog open={confirmOpen} onOpenChange={setConfirmOpen}>
        <AlertDialogContent>
          <AlertDialogTitle>二次确认</AlertDialogTitle>
          <AlertDialogDescription>{confirmLabel}。该动作将调用执行型接口，确认后继续。</AlertDialogDescription>
          <div className="flex justify-end gap-2">
            <AlertDialogCancel>取消</AlertDialogCancel>
            <Button type="button" data-testid="fusion-plugins-confirm-btn" onClick={() => void onConfirm()}>
              确认执行
            </Button>
          </div>
        </AlertDialogContent>
      </AlertDialog>
    </Card>
  );
}
