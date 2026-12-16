/**
 * 加密备份与迁移冻结面板（B4/F4 · R2）。
 *
 * 三块（顺序即使用顺序）：
 *
 * 1. **冻结横幅**：迁移冻结状态置顶；冻结时后台刷新 / 签到已暂停，提供二次确认解除；
 * 2. **导出加密备份**：勾选作用域（复用备份勾选态）+ 口令强度提示 + 二次确认，导出
 *    `.buddy-backup` 信封；
 * 3. **导入加密备份**：选文件 + 口令 → 只读差异预览（复用 [`BackupImportPreview`]）→
 *    冲突策略 → 落盘。
 *
 * 后端契约与既有 `exportEncryptedBackup` / `previewImportEncryptedBackup` /
 * `importEncryptedBackup` / `migrationFrozenStatus` / `clearMigrationFrozen` 一一对应。
 */

import { useCallback, useEffect, useRef, useState } from "react";
import {
  Download,
  HardDriveDownload,
  Loader2,
  ShieldAlert,
  ShieldCheck,
  Unlock,
} from "lucide-react";
import { toast } from "sonner";

import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { CardContent } from "@/components/ui/card";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { SettingsGroup } from "@/components/settings-primitives";
import { BackupImportPreview } from "@/components/settings/backup-import-preview";
import * as api from "@/lib/api";
import { assessBackupPassword } from "@/lib/backup-password-strength";
import { hasAnySelection } from "@/lib/backup-selection";
import { useT } from "@/lib/i18n";
import type {
  BackupConflictPolicy,
  ImportPreview,
  ImportSummary,
  MigrationFrozenStatus,
} from "@/lib/types";
import { useBackupStore } from "@/stores/backup";

export function EncryptedBackupPanel() {
  const t = useT();

  const selection = useBackupStore((s) => s.selection);
  const conflict = useBackupStore((s) => s.conflict);
  const setConflict = useBackupStore((s) => s.setConflict);
  const buildSelectionState = useBackupStore((s) => s.selectionState);

  const [frozen, setFrozen] = useState<MigrationFrozenStatus | null>(null);

  const [password, setPassword] = useState("");
  const [importPassword, setImportPassword] = useState("");
  const [exportBusy, setExportBusy] = useState(false);
  const [importBusy, setImportBusy] = useState(false);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [unfreezeOpen, setUnfreezeOpen] = useState(false);

  const [preview, setPreview] = useState<ImportPreview | null>(null);
  const [result, setResult] = useState<ImportSummary | null>(null);
  const [fileName, setFileName] = useState("");
  const [reading, setReading] = useState(false);
  const [panelError, setPanelError] = useState("");
  const fileInputRef = useRef<HTMLInputElement>(null);
  const fileTextRef = useRef("");

  const loadFrozen = useCallback(async () => {
    try {
      const status = await api.migrationFrozenStatus();
      setFrozen(status);
    } catch (e) {
      setPanelError(api.asError(e));
    }
  }, []);

  useEffect(() => {
    void loadFrozen();
  }, [loadFrozen]);

  const canExport = hasAnySelection(selection);
  const strength = assessBackupPassword(password);
  const canExportEncrypted = canExport && strength.strong && !exportBusy;

  /* ---- 导出 ---- */
  async function doExportEncrypted() {
    if (!canExportEncrypted) return;
    setConfirmOpen(false);
    setExportBusy(true);
    setPanelError("");
    try {
      const artifact = await api.exportEncryptedBackup(buildSelectionState(), password);
      toast.success(t("backup.encrypted.saved", { path: artifact.fileName }));
      setPassword("");
      await loadFrozen();
    } catch (e) {
      setPanelError(api.asError(e));
    } finally {
      setExportBusy(false);
    }
  }

  /* ---- 导入 ---- */
  function chooseFile() {
    fileInputRef.current?.click();
  }

  function runPreview(text: string, policy: BackupConflictPolicy) {
    setReading(true);
    setPanelError("");
    api
      .previewImportEncryptedBackup(text, importPassword, policy)
      .then((res) => setPreview(res))
      .catch((e) => {
        setPreview(null);
        setPanelError(api.asError(e));
      })
      .finally(() => setReading(false));
  }

  function onFileChange(event: React.ChangeEvent<HTMLInputElement>) {
    const file = event.target.files?.[0];
    event.target.value = "";
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      const text = String(reader.result ?? "");
      fileTextRef.current = text;
      setFileName(file.name);
      setResult(null);
      setPreview(null);
      setPanelError("");
      if (importPassword) runPreview(text, conflict);
    };
    reader.readAsText(file);
  }

  function onConflictChange(policy: BackupConflictPolicy) {
    setConflict(policy);
    const text = fileTextRef.current;
    if (text && importPassword) runPreview(text, policy);
  }

  async function runImport() {
    const text = fileTextRef.current;
    if (!text || importBusy) return;
    setImportBusy(true);
    setPanelError("");
    try {
      const summary = await api.importEncryptedBackup(
        text,
        importPassword,
        conflict,
        buildSelectionState(),
      );
      setResult(summary);
      setPreview(null);
      toast.success(t("backup.import.result.done"));
    } catch (e) {
      setPanelError(api.asError(e));
    } finally {
      setImportBusy(false);
    }
  }

  function finishImport() {
    setResult(null);
    setPreview(null);
    setFileName("");
    fileTextRef.current = "";
  }

  /* ---- 解除冻结 ---- */
  async function doUnfreeze() {
    setUnfreezeOpen(false);
    setImportBusy(true);
    try {
      const status = await api.clearMigrationFrozen();
      setFrozen(status);
      toast.success(t("backup.frozen.unfrozen"));
    } catch (e) {
      setPanelError(api.asError(e));
    } finally {
      setImportBusy(false);
    }
  }

  return (
    <>
      {/* 冻结横幅：置顶，冻结态后台刷新 / 签到已暂停 */}
      {frozen?.frozen && (
        <Alert variant="destructive" className="mb-3">
          <ShieldAlert />
          <AlertDescription className="flex flex-wrap items-center gap-2">
            <span>{t("backup.frozen.banner", { frozenAt: frozen.frozenAt ?? "—" })}</span>
            <Button size="sm" variant="outline" onClick={() => setUnfreezeOpen(true)}>
              <Unlock />
              {t("backup.frozen.unfreeze")}
            </Button>
          </AlertDescription>
        </Alert>
      )}
      {frozen?.invalid && (
        <Alert variant="destructive" className="mb-3">
          <ShieldAlert />
          <AlertDescription>{t("backup.frozen.invalid")}</AlertDescription>
        </Alert>
      )}

      <SettingsGroup id="settings-backup-encrypted" title={t("backup.encrypted.label")}>
        <CardContent className="space-y-0 p-0">
          <p className="border-b border-border/60 bg-muted/25 px-4 py-3 text-xs leading-5 text-muted-foreground">
            {t("backup.encrypted.desc")}
          </p>

          {/* 导出 */}
          <div className="divide-y divide-border/50">
            <div className="space-y-3 px-4 py-3">
              <label className="block text-[13px] font-medium" htmlFor="backup-encrypted-password">
                {t("backup.encrypted.passwordLabel")}
              </label>
              <Input
                id="backup-encrypted-password"
                type="password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                autoComplete="new-password"
                placeholder={t("backup.encrypted.passwordLabel")}
              />
              <p className="text-xs leading-5 text-muted-foreground">
                {t("backup.encrypted.passwordDesc")}
              </p>
              {password.trim() && (
                <p className="text-xs" aria-live="polite">
                  <ShieldCheck className="mr-1 inline h-3.5 w-3.5" />
                  {t(strength.labelKey)}
                  {!strength.strong && (
                    <span className="ml-2 text-muted-foreground">
                      {t("backup.encrypted.weakHint")}
                    </span>
                  )}
                </p>
              )}

              <div className="flex flex-wrap items-center gap-2">
                <Button
                  size="sm"
                  onClick={() => setConfirmOpen(true)}
                  disabled={!canExportEncrypted}
                >
                  {exportBusy ? <Loader2 className="animate-spin" /> : <Download />}
                  {t("backup.encrypted.button")}
                </Button>
                {!canExport && (
                  <span className="text-xs text-muted-foreground">
                    {t("backup.export.emptyHint")}
                  </span>
                )}
              </div>
            </div>
          </div>

          {/* 导入 */}
          <div className="border-t border-border/60 px-4 py-3">
            <div className="space-y-3">
              <label className="block text-[13px] font-medium" htmlFor="backup-encrypted-import-password">
                {t("backup.encrypted.importPasswordLabel")}
              </label>
              <Input
                id="backup-encrypted-import-password"
                type="password"
                value={importPassword}
                onChange={(e) => setImportPassword(e.target.value)}
                autoComplete="off"
                placeholder={t("backup.encrypted.importPasswordLabel")}
              />

              {result ? (
                <div className="space-y-2">
                  <p className="text-sm tabular-nums">
                    {t("backup.import.result.done")}
                  </p>
                  <Button size="sm" variant="outline" onClick={finishImport}>
                    {t("backup.import.result.done")}
                  </Button>
                </div>
              ) : preview ? (
                <BackupImportPreview
                  preview={preview}
                  conflict={conflict}
                  onConflictChange={onConflictChange}
                  onCancel={finishImport}
                  onRun={() => void runImport()}
                  pending={importBusy}
                />
              ) : (
                <div className="flex flex-wrap items-center gap-2">
                  <Button
                    size="sm"
                    variant="outline"
                    onClick={chooseFile}
                    disabled={reading || importBusy || !importPassword}
                  >
                    {reading ? <Loader2 className="animate-spin" /> : <HardDriveDownload />}
                    {reading ? t("backup.import.reading") : t("backup.encrypted.importChoose")}
                  </Button>
                  {fileName && (
                    <span className="truncate text-xs text-muted-foreground">{fileName}</span>
                  )}
                </div>
              )}
            </div>
          </div>

          {panelError && (
            <div className="px-4 pb-3">
              <Alert variant="destructive">
                <ShieldAlert />
                <AlertDescription>{panelError}</AlertDescription>
              </Alert>
            </div>
          )}

          <input
            ref={fileInputRef}
            type="file"
            accept=".buddy-backup,.json,application/json"
            className="hidden"
            onChange={onFileChange}
          />
        </CardContent>
      </SettingsGroup>

      {/* 导出二次确认 */}
      <Dialog open={confirmOpen} onOpenChange={setConfirmOpen}>
        <DialogContent className="sm:max-w-md">
          <DialogHeader>
            <DialogTitle>{t("backup.encrypted.confirmTitle")}</DialogTitle>
            <DialogDescription>{t("backup.encrypted.confirmBody")}</DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="outline" onClick={() => setConfirmOpen(false)}>
              {t("backup.encrypted.confirmCancel")}
            </Button>
            <Button onClick={() => void doExportEncrypted()} disabled={exportBusy}>
              {exportBusy ? <Loader2 className="animate-spin" /> : null}
              {t("backup.encrypted.confirmOk")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* 解除冻结二次确认 */}
      <Dialog open={unfreezeOpen} onOpenChange={setUnfreezeOpen}>
        <DialogContent className="sm:max-w-md">
          <DialogHeader>
            <DialogTitle>{t("backup.frozen.unfreezeTitle")}</DialogTitle>
            <DialogDescription>{t("backup.frozen.unfreezeBody")}</DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="outline" onClick={() => setUnfreezeOpen(false)}>
              {t("backup.encrypted.confirmCancel")}
            </Button>
            <Button onClick={() => void doUnfreeze()} disabled={importBusy}>
              {importBusy ? <Loader2 className="animate-spin" /> : <Unlock />}
              {t("backup.frozen.unfreeze")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );
}
