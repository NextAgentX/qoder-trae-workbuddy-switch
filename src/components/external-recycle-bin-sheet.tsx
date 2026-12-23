/**
 * 外部平台账号回收站（与 WorkBuddy `recycle-bin-sheet.tsx` 同一交互）。
 *
 * 删除 = 软删除：凭据与余额快照保留 30 天，可恢复；「永久删除 / 清空」是唯一
 * 不可逆步，必须二次确认并明示凭据会一起消失。
 *
 * 与 WorkBuddy 回收站的区别只在**数据源**：那边按 region 走 `api.accountTrashList`，
 * 这里按 provider 走 `external_credits::list_trash`。列与文案共用同一组 `recycleBin.*` 键。
 */

import { useCallback, useEffect, useState } from "react";
import { Loader2, RotateCcw, Trash2 } from "lucide-react";
import { toast } from "sonner";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Alert, AlertDescription } from "@/components/ui/alert";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { EmptyState } from "@/components/ui/empty-state";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetFooter,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet";
import { Skeleton } from "@/components/ui/skeleton";
import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";
import { formatCredits } from "@/components/usage/format";

type Confirm =
  | { kind: "purge"; account: api.ExternalTrashAccount }
  | { kind: "clear"; count: number }
  | null;

export function ExternalRecycleBinSheet({
  open,
  onOpenChange,
  provider,
  onRestored,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  provider: api.ExternalCreditProvider;
  onRestored?: () => void;
}) {
  const t = useT();
  const [rows, setRows] = useState<api.ExternalTrashAccount[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const [busyId, setBusyId] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<Confirm>(null);
  const [confirmBusy, setConfirmBusy] = useState(false);

  const reload = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      setRows(await api.getExternalCreditTrash(provider));
    } catch (cause) {
      setError(api.asError(cause));
    } finally {
      setLoading(false);
    }
  }, [provider]);

  useEffect(() => {
    if (open) void reload();
    else {
      setRows([]);
      setError("");
      setConfirm(null);
    }
  }, [open, reload]);

  const restore = async (account: api.ExternalTrashAccount) => {
    setBusyId(account.id);
    try {
      await api.restoreExternalCreditAccount(provider, account.id);
      setRows((current) => current.filter((row) => row.id !== account.id));
      toast.success(t("recycleBin.toast.restored"));
      onRestored?.();
    } catch (cause) {
      toast.error(t("recycleBin.toast.restoreFail"), { description: api.asError(cause) });
    } finally {
      setBusyId(null);
    }
  };

  const runConfirm = async () => {
    const target = confirm;
    if (!target || confirmBusy) return;
    setConfirmBusy(true);
    try {
      if (target.kind === "purge") {
        await api.purgeExternalCreditAccount(provider, target.account.id);
        setRows((current) => current.filter((row) => row.id !== target.account.id));
        toast.success(t("recycleBin.toast.purged"));
      } else {
        const result = await api.clearExternalCreditTrash(provider);
        setRows([]);
        toast.success(t("recycleBin.toast.cleared", { n: result.purged }));
      }
      setConfirm(null);
    } catch (cause) {
      toast.error(t(target.kind === "purge" ? "recycleBin.toast.purgeFail" : "recycleBin.toast.clearFail"), {
        description: api.asError(cause),
      });
    } finally {
      setConfirmBusy(false);
    }
  };

  return (
    <>
      <Sheet open={open} onOpenChange={onOpenChange}>
        <SheetContent side="right" className="w-full sm:max-w-md">
          <SheetHeader>
            <SheetTitle>{t("recycleBin.title")}</SheetTitle>
            <SheetDescription>{t("recycleBin.description")}</SheetDescription>
          </SheetHeader>

          <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto px-5 py-5">
            {loading ? (
              <div className="space-y-3" aria-busy="true" aria-label={t("recycleBin.loading")}>
                <Skeleton className="h-16 w-full" />
                <Skeleton className="h-16 w-full" />
                <Skeleton className="h-16 w-full" />
              </div>
            ) : error ? (
              <Alert variant="destructive">
                <AlertDescription>
                  {t("recycleBin.loadFailed")}
                  {t("shared.punct.colon")}
                  {error}
                </AlertDescription>
              </Alert>
            ) : rows.length === 0 ? (
              <EmptyState
                icon={Trash2}
                title={t("recycleBin.empty.title")}
                description={t("recycleBin.empty.description")}
                action={<Button size="sm" variant="outline" onClick={() => onOpenChange(false)}>{t("recycleBin.empty.action")}</Button>}
              />
            ) : (
              <ul className="space-y-2">
                {rows.map((account) => {
                  const expires = (account.deletedAt ?? 0) + 30 * 24 * 60 * 60 * 1000;
                  return (
                    <li key={account.id} className="min-w-0 rounded-lg border p-3">
                      <div className="flex min-w-0 items-start justify-between gap-3">
                        <span className="min-w-0 flex-1 truncate text-sm font-medium" title={account.name || t("recycleBin.entry.unnamed")}>
                          {account.name || t("recycleBin.entry.unnamed")}
                        </span>
                        <Badge variant="secondary" className="shrink-0 rounded-md px-1.5 py-0 text-[11px] font-normal">
                          {account.unit || t("externalPlatforms.unit.credits")}
                        </Badge>
                      </div>
                      <dl className="mt-1.5 space-y-0.5 text-[11px] text-muted-foreground">
                        <div className="flex items-baseline gap-2">
                          <dt>{t("recycleBin.entry.deletedLabel")}</dt>
                          <dd className="tabular-nums">{account.deletedAt ? new Date(account.deletedAt).toLocaleString() : "—"}</dd>
                        </div>
                        <div className="flex items-baseline gap-2">
                          <dt>{t("recycleBin.entry.expiresLabel")}</dt>
                          <dd className="tabular-nums text-destructive-80">{account.deletedAt ? new Date(expires).toLocaleDateString() : "—"}</dd>
                        </div>
                        <div className="flex items-baseline gap-2">
                          <dt>{t("externalPlatforms.overview.balance")}</dt>
                          <dd className="tabular-nums">{account.remaining == null ? "—" : formatCredits(account.remaining)}</dd>
                        </div>
                      </dl>
                      <div className="mt-2 flex justify-end gap-2">
                        <Button size="sm" variant="outline" disabled={busyId === account.id} onClick={() => void restore(account)}>
                          {busyId === account.id ? <Loader2 className="animate-spin" /> : <RotateCcw />}
                          {t("recycleBin.restore")}
                        </Button>
                        <Button size="sm" variant="destructive" disabled={busyId === account.id} onClick={() => setConfirm({ kind: "purge", account })}>
                          <Trash2 />
                          {t("recycleBin.purge")}
                        </Button>
                      </div>
                    </li>
                  );
                })}
              </ul>
            )}
          </div>

          <SheetFooter>
            <Button
              variant="destructive"
              disabled={rows.length === 0 || confirmBusy}
              onClick={() => setConfirm({ kind: "clear", count: rows.length })}
            >
              <Trash2 />
              {t("recycleBin.clear")}
            </Button>
            <Button variant="outline" onClick={() => onOpenChange(false)}>{t("recycleBin.close")}</Button>
          </SheetFooter>
        </SheetContent>
      </Sheet>

      <Dialog open={confirm !== null} onOpenChange={(next) => { if (!next && !confirmBusy) setConfirm(null); }}>
        <DialogContent className="sm:max-w-md">
          <DialogHeader>
            <DialogTitle>{t(confirm?.kind === "clear" ? "recycleBin.clear.title" : "recycleBin.purge.title")}</DialogTitle>
            <DialogDescription>
              {confirm?.kind === "clear"
                ? t("recycleBin.clear.desc", { n: confirm.count })
                : confirm?.kind === "purge"
                  ? t("recycleBin.purge.desc", { name: confirm.account.name || t("recycleBin.entry.unnamed") })
                  : null}
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="outline" onClick={() => setConfirm(null)} disabled={confirmBusy}>{t("recycleBin.cancel")}</Button>
            <Button variant="destructive" onClick={() => void runConfirm()} disabled={confirmBusy}>
              {confirmBusy ? <Loader2 className="animate-spin" /> : <Trash2 />}
              {t(confirm?.kind === "clear" ? "recycleBin.clear.confirm" : "recycleBin.purge.confirm")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );
}