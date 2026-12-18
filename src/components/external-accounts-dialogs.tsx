import { useEffect, useRef, useState } from "react";
import { Download, FileUp, FolderOpen, Loader2 } from "lucide-react";

import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import * as api from "@/lib/api";
import { useT, type Translate } from "@/lib/i18n";

interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** 导入完成后的回调（参数为导入结果计数）。 */
  onImported?: (result: { imported: number; skipped: number; overwritten: number }) => void;
}

/** 平台展示名（与账号卡一致）。 */
function providerLabel(provider: string, t: Translate): string {
  if (provider === "doubao" || provider === "loomy" || provider === "raccoon" || provider === "minimax") {
    return t(`wbStats.externalCredit.provider.${provider}` as never);
  }
  return provider;
}

/**
 * 导入外部平台账号备份文件：选 JSON → 后端解析预览 → 勾选 → 导入合并。
 *
 * 与主平台的 `ImportAccountsDialog` 同构（同样的「选文件 → 预览 → 勾选 → 导入」），
 * 差异只有两处：
 *
 * 1. **预览里没有凭据**（后端保证）—— 但**这份文件本身含凭据**，
 *    所以对话框顶部必须有一条醒目的告警（与 Trae 导出对话框同款）；
 * 2. 预览项按**平台**分组展示，且会标出「不支持的平台」——
 *    不静默丢弃（丢弃会让用户以为「文件里没有这个账号」）。
 */
export function ExternalImportAccountsDialog({ open, onOpenChange, onImported }: Props) {
  const t = useT();
  const fileInputRef = useRef<HTMLInputElement>(null);
  const [fileName, setFileName] = useState("");
  const [fileText, setFileText] = useState("");
  const [preview, setPreview] = useState<api.ExternalImportPreviewAccount[]>([]);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [parsing, setParsing] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (open) {
      setFileName("");
      setFileText("");
      setPreview([]);
      setSelected(new Set());
      setParsing(false);
      setBusy(false);
      setError("");
    }
  }, [open]);

  function chooseFile() {
    fileInputRef.current?.click();
  }

  function onFileChange(e: React.ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0];
    // 清空 value，允许再次选择同一文件
    e.target.value = "";
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      const text = String(reader.result ?? "");
      setFileName(file.name);
      setFileText(text);
      setParsing(true);
      setError("");
      api
        .previewImportExternalCreditAccounts(text)
        .then((res) => {
          setPreview(res.accounts);
          // 默认只勾「受支持且带凭据」的条目 —— 无效的项不该被无声地导入。
          setSelected(
            new Set(
              res.accounts
                .filter((a) => a.supported && a.hasCredential)
                .map((a) => a.index),
            ),
          );
        })
        .catch((err) => {
          setPreview([]);
          setSelected(new Set());
          setError(api.asError(err));
        })
        .finally(() => setParsing(false));
    };
    reader.readAsText(file);
  }

  const allSelected = preview.length > 0 && selected.size === preview.length;

  function toggleAll() {
    setSelected(allSelected ? new Set() : new Set(preview.map((a) => a.index)));
  }

  function toggle(index: number) {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(index)) next.delete(index);
      else next.add(index);
      return next;
    });
  }

  async function doImport() {
    if (busy || parsing || !fileText || selected.size === 0) return;
    setBusy(true);
    setError("");
    try {
      const res = await api.importExternalCreditAccounts(fileText, [...selected]);
      onImported?.(res);
      onOpenChange(false);
    } catch (e) {
      setError(api.asError(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="min-w-0 overflow-x-hidden">
        <DialogHeader>
          <DialogTitle>{t("externalPlatforms.import.title")}</DialogTitle>
          <DialogDescription>{t("externalPlatforms.import.desc")}</DialogDescription>
        </DialogHeader>

        <Alert variant="warning">
          <AlertTitle>{t("externalPlatforms.import.warningTitle")}</AlertTitle>
          <AlertDescription>{t("externalPlatforms.import.warningBody")}</AlertDescription>
        </Alert>

        <input
          ref={fileInputRef}
          type="file"
          accept=".json,application/json"
          className="hidden"
          onChange={onFileChange}
        />

        <div className="flex items-center gap-2">
          <Button variant="outline" onClick={chooseFile} disabled={busy}>
            <FileUp />
            {t("wbAccounts.dialog.chooseFile")}
          </Button>
          {fileName && <span className="truncate text-xs text-muted-foreground">{fileName}</span>}
        </div>

        {parsing && (
          <div className="flex items-center gap-2 py-4 text-sm text-muted-foreground">
            <Loader2 className="animate-spin" /> {t("wbAccounts.dialog.parsing")}
          </div>
        )}

        {!parsing && preview.length > 0 && (
          <>
            <div className="flex items-center justify-between text-sm">
              <span className="text-muted-foreground">
                {t("wbAccounts.dialog.importCount", { n: preview.length, m: selected.size })}
              </span>
              <button type="button" className="text-primary hover:underline" onClick={toggleAll}>
                {allSelected ? t("wbAccounts.dialog.deselectAll") : t("wbAccounts.dialog.selectAll")}
              </button>
            </div>
            <div className="max-h-56 space-y-1 overflow-y-auto pr-1">
              {preview.map((a) => (
                <label
                  key={a.index}
                  className="flex cursor-pointer items-center gap-3 rounded-md border px-3 py-2 hover:bg-accent/50"
                >
                  <input
                    type="checkbox"
                    className="size-4 accent-primary"
                    checked={selected.has(a.index)}
                    disabled={!a.supported || !a.hasCredential}
                    onChange={() => toggle(a.index)}
                  />
                  <span className="min-w-0 flex-1 truncate text-sm">
                    {a.name || providerLabel(a.provider, t)}
                  </span>
                  <Badge variant="outline">{providerLabel(a.provider, t)}</Badge>
                  {!a.supported ? (
                    <Badge variant="outline">{t("externalPlatforms.import.unsupported")}</Badge>
                  ) : !a.hasCredential ? (
                    <Badge variant="outline">{t("wbAccounts.dialog.missingToken")}</Badge>
                  ) : null}
                </label>
              ))}
            </div>
          </>
        )}

        {error && (
          <Alert variant="destructive">
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        )}

        <DialogFooter>
          <Button variant="outline" onClick={() => onOpenChange(false)} disabled={busy}>
            {t("wbAccounts.dialog.cancel")}
          </Button>
          <Button onClick={doImport} disabled={busy || parsing || selected.size === 0}>
            {busy ? <Loader2 className="animate-spin" /> : <Download />}
            {t("wbAccounts.dialog.importSelected")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/** 导出文件名：`external-accounts-YYYY-MM-DD.json`。 */
function exportFileName(): string {
  const d = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  return `external-accounts-${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}.json`;
}

/** 前端 Blob 下载（webui 浏览器用）。 */
function downloadJson(filename: string, data: unknown) {
  const blob = new Blob([JSON.stringify(data, null, 2)], { type: "application/json" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  URL.revokeObjectURL(url);
}

/** 桌面端在系统文件管理器中定位导出文件。 */
async function revealInDir(path: string): Promise<void> {
  const { revealItemInDir } = await import("@tauri-apps/plugin-opener");
  await revealItemInDir(path);
}

/** 按平台显示文件管理器文案（与 update-install-dialog 的 userAgent 判断一致）。 */
function revealLabel(t: Translate): string {
  const ua = navigator.userAgent;
  if (ua.includes("Windows")) return t("trae.comp.export.reveal.windows");
  if (ua.includes("Linux")) return t("trae.comp.export.reveal.linux");
  return t("trae.comp.export.reveal.mac");
}

/**
 * 导出外部平台账号：勾选账号 → 后端导出（含凭据）→ 下载 JSON。
 *
 * ⚠️ 这份文件**含凭据**（豆包 cookie / Loomy session / 小浣熊 token）——
 * 与主平台的 `accounts_export` 同语义（「给自己 / 换机」），但对话框顶部必须
 * 有醒目告警：文件一旦外传，别人就能用你的账号。
 */
export function ExternalExportAccountsDialog({
  open,
  onOpenChange,
  accounts,
  initialSelectedIds,
  onExported,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  accounts: api.ExternalCreditAccount[];
  /** 批量导出入口：预选账号 id；单账号 / 全量入口不传。 */
  initialSelectedIds?: readonly string[];
  onExported?: (count: number) => void;
}) {
  const t = useT();
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  /** 桌面端导出成功后的文件路径（webui 用浏览器下载，无此状态）。 */
  const [savedPath, setSavedPath] = useState<string | null>(null);

  useEffect(() => {
    if (open) {
      const available = new Set(accounts.map((account) => account.id));
      setSelected(new Set((initialSelectedIds ?? []).filter((id) => available.has(id))));
      setBusy(false);
      setError("");
      setSavedPath(null);
    }
  }, [open, accounts, initialSelectedIds]);

  const allSelected = accounts.length > 0 && selected.size === accounts.length;

  function toggleAll() {
    setSelected(allSelected ? new Set() : new Set(accounts.map((a) => a.id)));
  }

  function toggle(id: string) {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }

  async function doExport() {
    if (busy || selected.size === 0) return;
    setBusy(true);
    setError("");
    try {
      if (api.isWebui()) {
        // webui：浏览器 Blob 下载
        const res = await api.exportExternalCreditAccounts(undefined, [...selected]);
        downloadJson(exportFileName(), res);
        onExported?.(res.accounts.length);
        onOpenChange(false);
      } else {
        // 桌面端：系统保存对话框选位置 → 后端导出（含凭据）→ 前端落盘
        // （WKWebView 不支持 `<a download>`）。
        const { save } = await import("@tauri-apps/plugin-dialog");
        const path = await save({
          title: t("externalPlatforms.export.saveTitle"),
          defaultPath: exportFileName(),
          filters: [{ name: "JSON", extensions: ["json"] }],
        });
        if (!path) return; // 用户取消保存对话框
        const res = await api.exportExternalCreditAccountsToPath(path, undefined, [...selected]);
        setSavedPath(res.path);
        onExported?.(res.count);
      }
    } catch (e) {
      setError(api.asError(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="min-w-0 overflow-x-hidden">
        <DialogHeader>
          <DialogTitle>{t("externalPlatforms.export.title")}</DialogTitle>
          <DialogDescription>{t("externalPlatforms.export.desc")}</DialogDescription>
        </DialogHeader>

        <Alert variant="warning">
          <AlertTitle>{t("externalPlatforms.export.warningTitle")}</AlertTitle>
          <AlertDescription>{t("externalPlatforms.export.warningBody")}</AlertDescription>
        </Alert>

        {accounts.length === 0 ? (
          <Alert>
            <AlertDescription>{t("externalPlatforms.export.empty")}</AlertDescription>
          </Alert>
        ) : (
          <>
            <div className="flex items-center justify-between text-sm">
              <span className="text-muted-foreground">
                {t("trae.comp.export.summary", { total: accounts.length, count: selected.size })}
              </span>
              <button type="button" className="text-primary hover:underline" onClick={toggleAll}>
                {allSelected ? t("wbAccounts.dialog.deselectAll") : t("wbAccounts.dialog.selectAll")}
              </button>
            </div>
            <div className="max-h-56 space-y-1 overflow-y-auto pr-1">
              {accounts.map((a) => (
                <label
                  key={a.id}
                  className="flex cursor-pointer items-center gap-3 rounded-md border px-3 py-2 hover:bg-accent/50"
                >
                  <input
                    type="checkbox"
                    className="size-4 accent-primary"
                    checked={selected.has(a.id)}
                    onChange={() => toggle(a.id)}
                  />
                  <span className="min-w-0 flex-1 truncate text-sm">{a.name}</span>
                  <Badge variant="outline">{providerLabel(a.provider, t)}</Badge>
                </label>
              ))}
            </div>
          </>
        )}

        {error && (
          <Alert variant="destructive">
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        )}

        {savedPath && (
          <Alert>
            <AlertTitle>{t("trae.comp.export.successTitle")}</AlertTitle>
            <AlertDescription className="space-y-2">
              <span className="block break-all font-mono text-xs">{savedPath}</span>
              <Button variant="outline" size="sm" onClick={() => void revealInDir(savedPath)}>
                <FolderOpen />
                {revealLabel(t)}
              </Button>
            </AlertDescription>
          </Alert>
        )}

        <DialogFooter>
          <Button variant="outline" onClick={() => onOpenChange(false)} disabled={busy}>
            {savedPath ? t("trae.comp.export.done") : t("wbAccounts.dialog.cancel")}
          </Button>
          {!savedPath && (
            <Button onClick={doExport} disabled={busy || selected.size === 0}>
              {busy ? <Loader2 className="animate-spin" /> : <Download />}
              {t("externalPlatforms.export.submit")}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
