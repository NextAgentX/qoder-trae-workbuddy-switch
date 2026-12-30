// B8 · 信任安全页融合面板：深链两段式导入、沙箱加密备份 / 恢复、数据搬迁与事务日志预检。
// 所有执行型动作先经 AlertDialog 二次确认；口令短于 8 位本地直接拦截，不触达执行 wrapper。

import { useRef, useState } from "react";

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

import { fusionDeeplinkImportPreview } from "@/lib/api/fusion-wave4";
import { fusionDataMovePrecheckPreview, fusionTxnJournalSelftest } from "@/lib/api/fusion-wave56";
import {
  fusionExecBackupOpen,
  fusionExecBackupSeal,
  fusionExecProviderImport,
} from "@/lib/api/fusion-exec";

import {
  formatBackupResult,
  inspectDeeplinkPreview,
  providerImportArgs,
  summarizeDataMove,
  summarizeJournal,
  validateBackupPassword,
} from "./trust-logic";

const DEFAULT_DEEPLINK =
  "ccswitch://v1/import?resource=providers&config=eyJuYW1lIjoiZGVtby1wcm92aWRlciIsImFwcFR5cGUiOiJjb2RleCJ9";

function resultText(value: unknown): string {
  if (value === null || value === undefined) return "（暂无结果）";
  try {
    return JSON.stringify(value, null, 2);
  } catch {
    return String(value);
  }
}

export function FusionTrustWorkbench() {
  // 深链导入
  const [deeplink, setDeeplink] = useState(DEFAULT_DEEPLINK);
  const [deeplinkPreview, setDeeplinkPreview] = useState<unknown>(null);
  const [importResult, setImportResult] = useState<unknown>(null);
  // 备份密封
  const [sourceDir, setSourceDir] = useState("fusion-sandbox/backup-src");
  const [sealPassword, setSealPassword] = useState("");
  const [outFile, setOutFile] = useState("fusion-sandbox/demo.magpie-backup");
  const [sealResult, setSealResult] = useState<unknown>(null);
  const [sealError, setSealError] = useState<string | null>(null);
  // 备份恢复
  const [envelopeFile, setEnvelopeFile] = useState("fusion-sandbox/demo.magpie-backup");
  const [openPassword, setOpenPassword] = useState("");
  const [outDir, setOutDir] = useState("fusion-sandbox/backup-restored");
  const [openResult, setOpenResult] = useState<unknown>(null);
  const [openError, setOpenError] = useState<string | null>(null);
  // 搬迁 / 日志
  const [moveSource, setMoveSource] = useState("fusion-sandbox/backup-src");
  const [moveDest, setMoveDest] = useState("fusion-sandbox/backup-restored");
  const [moveResult, setMoveResult] = useState<unknown>(null);
  const [journalResult, setJournalResult] = useState<unknown>(null);

  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  // 二次确认
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [confirmLabel, setConfirmLabel] = useState("");
  const pendingAction = useRef<(() => Promise<void>) | null>(null);

  const inspection = inspectDeeplinkPreview(deeplinkPreview);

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

  const handlePreviewDeeplink = () => {
    void runGuarded(async () => {
      const res = await fusionDeeplinkImportPreview({ url: deeplink });
      setDeeplinkPreview(res);
    });
  };

  const handleImportProvider = () => {
    openConfirm("将把供应商配置写入沙箱存储，需二次确认", () =>
      runGuarded(async () => {
        const args = providerImportArgs(deeplink, true, false);
        if (!args) return;
        const res = await fusionExecProviderImport(args);
        setImportResult(res);
      }),
    );
  };

  const handleSeal = () => {
    const check = validateBackupPassword(sealPassword);
    if (!check.ok) {
      setSealError(check.reason ?? "口令无效");
      return;
    }
    setSealError(null);
    openConfirm("将把沙箱目录密封为加密备份信封（PBKDF2 + AES-256-GCM）", () =>
      runGuarded(async () => {
        const res = await fusionExecBackupSeal({ sourceDir, password: sealPassword, outFile, confirm: true });
        setSealResult(formatBackupResult(res));
      }),
    );
  };

  const handleOpenBackup = () => {
    const check = validateBackupPassword(openPassword);
    if (!check.ok) {
      setOpenError(check.reason ?? "口令无效");
      return;
    }
    setOpenError(null);
    openConfirm("将把备份信封解密恢复到新沙箱目录（目标目录须尚不存在）", () =>
      runGuarded(async () => {
        const res = await fusionExecBackupOpen({ envelopeFile, password: openPassword, outDir, confirm: true });
        setOpenResult(formatBackupResult(res));
      }),
    );
  };

  const handleDataMove = () => {
    void runGuarded(async () => {
      const res = await fusionDataMovePrecheckPreview({ source: moveSource, dest: moveDest });
      setMoveResult(summarizeDataMove(res));
    });
  };

  const handleJournalSelftest = () => {
    void runGuarded(async () => {
      const res = await fusionTxnJournalSelftest({ note: "B8 事务日志自检" });
      setJournalResult(summarizeJournal(res));
    });
  };

  return (
    <Card data-testid="fusion-trust-workbench" className="mt-6">
      <CardHeader>
        <CardTitle>融合安全 · 深链导入 / 加密备份 / 搬迁预检</CardTitle>
        <CardDescription>两段式深链确认、沙箱口令信封备份恢复、数据搬迁与事务日志预检。</CardDescription>
      </CardHeader>
      <CardContent>
        <Tabs defaultValue="deeplink">
          <TabsList>
            <TabsTrigger value="deeplink">深链导入</TabsTrigger>
            <TabsTrigger value="backup">加密备份与恢复</TabsTrigger>
            <TabsTrigger value="datamove">搬迁与日志预检</TabsTrigger>
          </TabsList>

          <TabsContent value="deeplink">
            <div className="grid gap-4">
              <div className="grid gap-1">
                <Label htmlFor="fusion-trust-deeplink-input">深链 URL</Label>
                <Textarea
                  id="fusion-trust-deeplink-input"
                  data-testid="fusion-trust-deeplink-input"
                  rows={3}
                  value={deeplink}
                  onChange={(e) => setDeeplink(e.target.value)}
                />
              </div>
              <div className="flex flex-wrap gap-2">
                <Button
                  type="button"
                  variant="outline"
                  data-testid="fusion-trust-deeplink-preview-btn"
                  onClick={handlePreviewDeeplink}
                  disabled={busy}
                >
                  解析并脱敏预览
                </Button>
                <Button
                  type="button"
                  data-testid="fusion-trust-deeplink-import-btn"
                  onClick={handleImportProvider}
                  disabled={busy}
                >
                  确认导入供应商
                </Button>
              </div>
              <pre
                data-testid="fusion-trust-deeplink-result"
                className="max-h-40 overflow-auto rounded-md border p-3 text-xs"
              >
                {resultText(deeplinkPreview)}
              </pre>
              {inspection.hasRisk ? (
                <Alert variant="destructive" data-testid="fusion-trust-deeplink-risk">
                  <AlertDescription>
                    检测到命令 / MCP 风险项：{inspection.command ?? "未知命令"}。导入前请人工核对命令内容。
                  </AlertDescription>
                </Alert>
              ) : null}
              <pre
                data-testid="fusion-trust-import-result"
                className="max-h-40 overflow-auto rounded-md border p-3 text-xs"
              >
                {resultText(importResult)}
              </pre>
            </div>
          </TabsContent>

          <TabsContent value="backup">
            <div className="grid gap-4">
              <div className="grid gap-3 rounded-md border p-4">
                <div className="grid gap-2 md:grid-cols-3">
                  <div className="grid gap-1">
                    <Label htmlFor="fusion-trust-seal-source-input">沙箱源目录</Label>
                    <Input
                      id="fusion-trust-seal-source-input"
                      data-testid="fusion-trust-seal-source-input"
                      value={sourceDir}
                      onChange={(e) => setSourceDir(e.target.value)}
                    />
                  </div>
                  <div className="grid gap-1">
                    <Label htmlFor="fusion-trust-seal-password-input">口令（至少 8 位）</Label>
                    <Input
                      id="fusion-trust-seal-password-input"
                      data-testid="fusion-trust-seal-password-input"
                      type="password"
                      autoComplete="new-password"
                      value={sealPassword}
                      onChange={(e) => setSealPassword(e.target.value)}
                    />
                  </div>
                  <div className="grid gap-1">
                    <Label htmlFor="fusion-trust-seal-outfile-input">信封文件路径</Label>
                    <Input
                      id="fusion-trust-seal-outfile-input"
                      data-testid="fusion-trust-seal-outfile-input"
                      value={outFile}
                      onChange={(e) => setOutFile(e.target.value)}
                    />
                  </div>
                </div>
                <div className="flex flex-wrap gap-2">
                  <Button
                    type="button"
                    data-testid="fusion-trust-seal-btn"
                    onClick={handleSeal}
                    disabled={busy}
                  >
                    生成加密备份
                  </Button>
                </div>
                {sealError ? (
                  <Alert variant="destructive" data-testid="fusion-trust-seal-error">
                    <AlertDescription>{sealError}</AlertDescription>
                  </Alert>
                ) : null}
                <pre
                  data-testid="fusion-trust-seal-result"
                  className="max-h-40 overflow-auto rounded-md border p-3 text-xs"
                >
                  {resultText(sealResult)}
                </pre>
              </div>

              <div className="grid gap-3 rounded-md border p-4">
                <div className="grid gap-2 md:grid-cols-3">
                  <div className="grid gap-1">
                    <Label htmlFor="fusion-trust-open-envelope-input">信封文件路径</Label>
                    <Input
                      id="fusion-trust-open-envelope-input"
                      data-testid="fusion-trust-open-envelope-input"
                      value={envelopeFile}
                      onChange={(e) => setEnvelopeFile(e.target.value)}
                    />
                  </div>
                  <div className="grid gap-1">
                    <Label htmlFor="fusion-trust-open-password-input">恢复口令</Label>
                    <Input
                      id="fusion-trust-open-password-input"
                      data-testid="fusion-trust-open-password-input"
                      type="password"
                      autoComplete="new-password"
                      value={openPassword}
                      onChange={(e) => setOpenPassword(e.target.value)}
                    />
                  </div>
                  <div className="grid gap-1">
                    <Label htmlFor="fusion-trust-open-outdir-input">恢复目标目录（须为新目录）</Label>
                    <Input
                      id="fusion-trust-open-outdir-input"
                      data-testid="fusion-trust-open-outdir-input"
                      value={outDir}
                      onChange={(e) => setOutDir(e.target.value)}
                    />
                  </div>
                </div>
                <div className="flex flex-wrap gap-2">
                  <Button
                    type="button"
                    variant="outline"
                    data-testid="fusion-trust-open-btn"
                    onClick={handleOpenBackup}
                    disabled={busy}
                  >
                    解密恢复备份
                  </Button>
                </div>
                {openError ? (
                  <Alert variant="destructive" data-testid="fusion-trust-open-error">
                    <AlertDescription>{openError}</AlertDescription>
                  </Alert>
                ) : null}
                <pre
                  data-testid="fusion-trust-open-result"
                  className="max-h-40 overflow-auto rounded-md border p-3 text-xs"
                >
                  {resultText(openResult)}
                </pre>
              </div>
            </div>
          </TabsContent>

          <TabsContent value="datamove">
            <div className="grid gap-4">
              <div className="grid gap-2 md:grid-cols-2">
                <div className="grid gap-1">
                  <Label htmlFor="fusion-trust-move-source-input">源路径</Label>
                  <Input
                    id="fusion-trust-move-source-input"
                    data-testid="fusion-trust-move-source-input"
                    value={moveSource}
                    onChange={(e) => setMoveSource(e.target.value)}
                  />
                </div>
                <div className="grid gap-1">
                  <Label htmlFor="fusion-trust-move-dest-input">目标路径</Label>
                  <Input
                    id="fusion-trust-move-dest-input"
                    data-testid="fusion-trust-move-dest-input"
                    value={moveDest}
                    onChange={(e) => setMoveDest(e.target.value)}
                  />
                </div>
              </div>
              <div className="flex flex-wrap gap-2">
                <Button
                  type="button"
                  variant="outline"
                  data-testid="fusion-trust-move-btn"
                  onClick={handleDataMove}
                  disabled={busy}
                >
                  搬迁前检查
                </Button>
                <Button
                  type="button"
                  variant="outline"
                  data-testid="fusion-trust-journal-btn"
                  onClick={handleJournalSelftest}
                  disabled={busy}
                >
                  事务日志自检
                </Button>
              </div>
              <div className="grid gap-2 md:grid-cols-2">
                <pre
                  data-testid="fusion-trust-move-result"
                  className="max-h-40 overflow-auto rounded-md border p-3 text-xs"
                >
                  {resultText(moveResult)}
                </pre>
                <pre
                  data-testid="fusion-trust-journal-result"
                  className="max-h-40 overflow-auto rounded-md border p-3 text-xs"
                >
                  {resultText(journalResult)}
                </pre>
              </div>
            </div>
          </TabsContent>
        </Tabs>
        {notice ? (
          <Alert variant="destructive" className="mt-4">
            <AlertDescription>{notice}</AlertDescription>
          </Alert>
        ) : null}
      </CardContent>

      <AlertDialog open={confirmOpen} onOpenChange={setConfirmOpen}>
        <AlertDialogContent>
          <AlertDialogTitle>二次确认</AlertDialogTitle>
          <AlertDialogDescription>{confirmLabel}。确认后才会调用执行型接口。</AlertDialogDescription>
          <div className="flex justify-end gap-2">
            <AlertDialogCancel>取消</AlertDialogCancel>
            <Button type="button" data-testid="fusion-trust-confirm-btn" onClick={() => void onConfirm()}>
              确认执行
            </Button>
          </div>
        </AlertDialogContent>
      </AlertDialog>
    </Card>
  );
}
