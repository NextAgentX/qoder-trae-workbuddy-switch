/**
 * #340 网页登录态托管弹窗（仅 codebuddy.cn）。
 *
 * 手动粘贴浏览器 Cookie 与 User-Agent，绑定后由后端加密保存；支持体检、静默恢复与解除。
 * 摘要绝不含 cookie / UA，表单输入提交成功后立即清空。
 */

import { useEffect, useState } from "react";
import { Loader2, RefreshCw, ShieldCheck, Trash2 } from "lucide-react";
import { toast } from "sonner";

import { Alert, AlertDescription } from "@/components/ui/alert";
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
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";
import type { AccountMeta, Region, WebSessionSummary } from "@/lib/types";

export type WebSessionAction = "bind" | "check" | "recover" | "clear";

interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  account: AccountMeta | null;
  region?: Region;
  /** 摘要或账号更新后回传父级（父级据此刷新列表 / 详情抽屉）。 */
  onChanged?: (updated: AccountMeta | null, summary: WebSessionSummary | null) => void;
}

function stateVariant(
  state: WebSessionSummary["state"],
): "success" | "warning" | "destructive" | "outline" | "secondary" {
  if (state === "valid") return "success";
  if (state === "expiring" || state === "error") return "warning";
  if (state === "expired") return "destructive";
  return "outline";
}

function formatTs(ms?: number | null): string | null {
  if (!ms) return null;
  const date = new Date(ms);
  if (Number.isNaN(date.getTime())) return null;
  return date.toLocaleString();
}

export function WebSessionDialog({ open, onOpenChange, account, region, onChanged }: Props) {
  const t = useT();
  const [summary, setSummary] = useState<WebSessionSummary | null>(null);
  const [busy, setBusy] = useState<WebSessionAction | null>(null);
  const [error, setError] = useState("");
  const [cookie, setCookie] = useState("");
  const [userAgent, setUserAgent] = useState("");
  const [confirmClear, setConfirmClear] = useState(false);

  const accountId = account?.id ?? "";

  useEffect(() => {
    if (!open || !accountId) return;
    setSummary(account?.webSession ?? null);
    setError("");
    setConfirmClear(false);
    setCookie("");
    setUserAgent("");
    let cancelled = false;
    void api
      .getWebSessionStatus(accountId, region)
      .then((next) => {
        if (!cancelled) setSummary(next);
      })
      .catch(() => {
        // 状态接口失败时保留账号列表里已有的摘要；后续操作会给出具体错误。
      });
    return () => {
      cancelled = true;
    };
    // 只在打开或切换账号时重置；父级刷新摘要不应清空用户正在粘贴的表单。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, accountId, region]);

  async function onBind() {
    if (!accountId) return;
    if (!cookie.trim() || !userAgent.trim()) {
      setError(t("wbAccounts.webSession.submitEmpty"));
      return;
    }
    setBusy("bind");
    setError("");
    try {
      const next = await api.bindWebSession(accountId, cookie, userAgent, region);
      setSummary(next);
      setCookie("");
      setUserAgent("");
      toast.success(t("wbAccounts.webSession.saveOk"));
      onChanged?.(null, next);
    } catch (e) {
      setError(api.asError(e));
    } finally {
      setBusy(null);
    }
  }

  async function onCheck() {
    if (!accountId) return;
    setBusy("check");
    setError("");
    try {
      const next = await api.checkWebSession(accountId, region);
      setSummary(next);
      if (next.state === "expired") {
        toast.warning(t("wbAccounts.webSession.expiredHint"));
      } else {
        toast.success(t("wbAccounts.webSession.checkOk"));
      }
      onChanged?.(null, next);
    } catch (e) {
      setError(api.asError(e));
    } finally {
      setBusy(null);
    }
  }

  async function onRecover() {
    if (!accountId) return;
    setBusy("recover");
    setError("");
    try {
      const updated = await api.recoverWebSession(accountId, region);
      const next = updated.webSession ?? null;
      if (next) setSummary(next);
      toast.success(t("wbAccounts.webSession.recoverOk"));
      onChanged?.(updated, next);
    } catch (e) {
      setError(api.asError(e));
    } finally {
      setBusy(null);
    }
  }

  async function onClear() {
    if (!accountId) return;
    if (!confirmClear) {
      setConfirmClear(true);
      return;
    }
    setBusy("clear");
    setError("");
    try {
      const next = await api.clearWebSession(accountId, region);
      setSummary(next);
      setConfirmClear(false);
      toast.success(t("wbAccounts.webSession.clearOk"));
      onChanged?.(null, next);
    } catch (e) {
      setError(api.asError(e));
    } finally {
      setBusy(null);
    }
  }

  const supported = summary?.supported !== false;
  const bound = Boolean(summary?.bound);
  const state = summary?.state ?? "unbound";
  const canRecover = bound && state !== "expired" && state !== "unsupported";
  const showPreAuthOnly = bound && Boolean(summary?.hasPreAuthCookie) && !summary?.hasSessionCookie;
  const anyBusy = busy !== null;
  const rows: Array<{ label: string; value: string | null }> = summary
    ? [
        { label: t("wbAccounts.webSession.savedAt"), value: formatTs(summary.savedAt) },
        {
          label: t("wbAccounts.webSession.sessionExpiresAt"),
          value: formatTs(summary.sessionExpiresAt),
        },
        {
          label: t("wbAccounts.webSession.ssoExpiresAt"),
          value: formatTs(summary.ssoExpiresAt),
        },
        {
          label: t("wbAccounts.webSession.lastCheckedAt"),
          value: formatTs(summary.lastCheckedAt),
        },
        {
          label: t("wbAccounts.webSession.lastSuccessAt"),
          value: formatTs(summary.lastSuccessAt),
        },
        {
          label: t("wbAccounts.webSession.lastRecoveryAt"),
          value:
            summary.lastRecoveryAt != null
              ? `${formatTs(summary.lastRecoveryAt) ?? ""} · ${
                  summary.lastRecoveryOk
                    ? t("wbAccounts.webSession.lastRecoveryOk")
                    : t("wbAccounts.webSession.lastRecoveryFail")
                }`
              : null,
        },
      ]
    : [];

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[88vh] overflow-y-auto sm:max-w-[620px]">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <ShieldCheck className="size-4" />
            {t("wbAccounts.webSession.title")}
          </DialogTitle>
          <DialogDescription>{t("wbAccounts.webSession.desc")}</DialogDescription>
        </DialogHeader>

        {!account ? null : !supported ? (
          <Alert>
            <AlertDescription>{t("wbAccounts.webSession.unsupported")}</AlertDescription>
          </Alert>
        ) : (
          <div className="space-y-4">
            <section className="rounded-lg border border-border p-3">
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-[12.5px] font-medium">{account.nickname || account.uid || account.id}</span>
                <Badge variant={bound ? stateVariant(state) : "outline"}>
                  {bound
                    ? t(`wbAccounts.webSession.state.${state}` as Parameters<typeof t>[0])
                    : t("wbAccounts.webSession.unbound")}
                </Badge>
                {bound && summary?.daysLeft != null && (state === "valid" || state === "expiring") ? (
                  <span className="text-[11.5px] text-muted-foreground">
                    {t("wbAccounts.webSession.daysLeft", { days: Math.max(0, summary.daysLeft) })}
                  </span>
                ) : null}
              </div>
              {bound ? (
                <dl className="mt-3 grid grid-cols-1 gap-x-4 gap-y-1.5 text-[11.5px] sm:grid-cols-[auto_1fr]">
                  {rows.map((row) => (
                    <div key={row.label} className="contents">
                      <dt className="text-muted-foreground">{row.label}</dt>
                      <dd className="tabular-nums break-all">
                        {row.value ?? t("wbAccounts.webSession.never")}
                      </dd>
                    </div>
                  ))}
                  {summary?.lastError ? (
                    <>
                      <dt className="text-muted-foreground">
                        {t("wbAccounts.webSession.lastError")}
                      </dt>
                      <dd className="break-all text-destructive">{summary.lastError}</dd>
                    </>
                  ) : null}
                </dl>
              ) : null}
              {showPreAuthOnly ? (
                <p className="mt-2 text-[11px] leading-relaxed text-muted-foreground">
                  {t("wbAccounts.webSession.preAuthOnly")}
                </p>
              ) : null}
              {bound && state === "expired" ? (
                <p className="mt-2 text-[11px] leading-relaxed text-destructive">
                  {t("wbAccounts.webSession.expiredHint")}
                </p>
              ) : null}
              <div className="mt-3 flex flex-wrap gap-2">
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={anyBusy || !bound}
                  onClick={() => void onCheck()}
                >
                  {busy === "check" ? (
                    <Loader2 className="size-4 animate-spin" />
                  ) : (
                    <RefreshCw className="size-4" />
                  )}
                  {busy === "check"
                    ? t("wbAccounts.webSession.checking")
                    : t("wbAccounts.webSession.check")}
                </Button>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={anyBusy || !canRecover}
                  onClick={() => void onRecover()}
                >
                  {busy === "recover" ? (
                    <Loader2 className="size-4 animate-spin" />
                  ) : (
                    <ShieldCheck className="size-4" />
                  )}
                  {busy === "recover"
                    ? t("wbAccounts.webSession.recovering")
                    : t("wbAccounts.webSession.recover")}
                </Button>
                <Button
                  type="button"
                  variant={confirmClear ? "destructive" : "outline"}
                  size="sm"
                  disabled={anyBusy || !bound}
                  onClick={() => void onClear()}
                >
                  {busy === "clear" ? (
                    <Loader2 className="size-4 animate-spin" />
                  ) : (
                    <Trash2 className="size-4" />
                  )}
                  {confirmClear
                    ? t("wbAccounts.webSession.confirmClear")
                    : t("wbAccounts.webSession.clear")}
                </Button>
              </div>
            </section>

            <section className="space-y-2 rounded-lg border border-border p-3">
              <h3 className="text-[12.5px] font-medium">
                {t("wbAccounts.webSession.bindTitle")}
              </h3>
              <div className="space-y-1">
                <Label htmlFor="web-session-cookie" className="text-[11.5px]">
                  {t("wbAccounts.webSession.cookieLabel")}
                </Label>
                <Textarea
                  id="web-session-cookie"
                  value={cookie}
                  onChange={(e) => {
                    setCookie(e.target.value);
                    setConfirmClear(false);
                  }}
                  placeholder={t("wbAccounts.webSession.cookiePlaceholder")}
                  spellCheck={false}
                  autoComplete="off"
                  className="min-h-[96px] font-mono text-[11.5px]"
                />
                <p className="text-[11px] leading-relaxed text-muted-foreground">
                  {t("wbAccounts.webSession.cookieHint")}
                </p>
              </div>
              <div className="space-y-1">
                <Label htmlFor="web-session-ua" className="text-[11.5px]">
                  {t("wbAccounts.webSession.uaLabel")}
                </Label>
                <Input
                  id="web-session-ua"
                  value={userAgent}
                  onChange={(e) => {
                    setUserAgent(e.target.value);
                    setConfirmClear(false);
                  }}
                  placeholder={t("wbAccounts.webSession.uaPlaceholder")}
                  spellCheck={false}
                  autoComplete="off"
                  className="font-mono text-[11.5px]"
                />
                <p className="text-[11px] leading-relaxed text-muted-foreground">
                  {t("wbAccounts.webSession.uaHint")}
                </p>
              </div>
              <p className="text-[11px] leading-relaxed text-muted-foreground">
                {t("wbAccounts.webSession.encryptedHint")}
              </p>
              <div className="flex justify-end">
                <Button
                  type="button"
                  size="sm"
                  disabled={anyBusy || !cookie.trim() || !userAgent.trim()}
                  onClick={() => void onBind()}
                >
                  {busy === "bind" ? (
                    <Loader2 className="size-4 animate-spin" />
                  ) : (
                    <ShieldCheck className="size-4" />
                  )}
                  {busy === "bind"
                    ? t("wbAccounts.webSession.saving")
                    : t("wbAccounts.webSession.save")}
                </Button>
              </div>
            </section>

            {error ? (
              <Alert variant="destructive">
                <AlertDescription className="break-all">{error}</AlertDescription>
              </Alert>
            ) : null}
          </div>
        )}

        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            disabled={anyBusy}
            onClick={() => onOpenChange(false)}
          >
            {t("wbAccounts.dialog.oauthClose")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}