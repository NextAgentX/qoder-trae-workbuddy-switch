import { useCallback, useEffect, useMemo, useState } from "react";
import { AlertTriangle, CalendarCheck, CheckCircle2, Gift, Loader2, RefreshCw, ShieldAlert } from "lucide-react";
import { toast } from "sonner";

import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";
import type { TranslationKey } from "@/locales/zh";

const DONE_STATUSES = new Set(["claimed", "done"]);

function statusLabelKey(
  status: string | undefined,
  provider?: api.ExternalCreditProvider,
): TranslationKey {
  const known = status && status.length > 0 ? status : "idle";
  // Loomy 的错峰队列复用 `pending` 值；豆包的 `pending` 仍是「等待上游回执 / 待确认」语义，
  // 两者不能共用同一条文案。
  if (provider === "loomy" && known === "pending") {
    return "externalPlatforms.checkin.status.queued" as TranslationKey;
  }
  return `externalPlatforms.checkin.status.${known}` as TranslationKey;
}

function statusTone(status: string | undefined): string {
  if (!status) return "border-border bg-muted/40 text-muted-foreground";
  if (DONE_STATUSES.has(status)) return "border-emerald-500/30 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300";
  if (status === "pending" || status === "submitting" || status === "abnormal") {
    return "border-amber-500/30 bg-amber-500/10 text-amber-700 dark:text-amber-300";
  }
  if (status === "auth" || status === "failed" || status === "error") {
    return "border-destructive-30 bg-destructive-10 text-destructive";
  }
  return "border-border bg-muted/40 text-muted-foreground";
}

function canRetry(attempt: api.ExternalCheckinAttempt | null): boolean {
  return (
    !!attempt &&
    ["pending", "abnormal", "failed", "error", "inactive", "ineligible", "unavailable"].includes(
      attempt.status,
    )
  );
}

function useExternalCheckin(provider: api.ExternalCreditProvider, enabled: boolean) {
  const [snapshot, setSnapshot] = useState<api.ExternalCheckinSnapshot | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");

  const reload = useCallback(async () => {
    if (!enabled) return;
    setLoading(true);
    setError("");
    try {
      setSnapshot(await api.getExternalCheckinStatus(provider));
    } catch (cause) {
      setError(api.asError(cause));
    } finally {
      setLoading(false);
    }
  }, [enabled, provider]);

  useEffect(() => { void reload(); }, [reload]);
  return { snapshot, setSnapshot, loading, error, reload };
}

/**
 * 概览页的「每日签到」卡片（豆包 / 小浣熊 / Loomy 共用）。
 *
 * 豆包由 core 的 `external_doubao_checkin` 拉起本机浏览器点击活动页；
 * 小浣熊 / Loomy 由 `external_platform_checkin` 走官方 HTTP 接口直接领取。
 * 两者共用同一份快照与状态机契约，前端只轮询结果。
 */
export function ExternalCheckinCard({ provider, onAccountsChanged }: { provider: api.ExternalCreditProvider; onAccountsChanged?: () => void }) {
  const t = useT();
  const { snapshot, setSnapshot, loading, error, reload } = useExternalCheckin(provider, true);
  const [busy, setBusy] = useState<string | null>(null);
  const [bulkBusy, setBulkBusy] = useState(false);
  const [time, setTime] = useState("09:30");
  const [jitterMax, setJitterMax] = useState("30");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (snapshot) {
      setTime(snapshot.scheduler.time);
      setJitterMax(String(snapshot.scheduler.jitterMaxMinutes ?? 30));
    }
  }, [snapshot?.scheduler.time, snapshot?.scheduler.jitterMaxMinutes]);

  const accounts = snapshot?.accounts ?? [];
  const pendingCount = useMemo(
    () => accounts.filter((account) => !account.checkedInToday && account.enabled).length,
    [accounts],
  );

  const saveSchedule = async (enabled: boolean, nextTime?: string, nextJitter?: string) => {
    setSaving(true);
    try {
      const jitterVal = Math.max(0, Math.min(240, Number.parseInt(nextJitter ?? jitterMax, 10) || 0));
      const next = await api.saveExternalCheckinSchedule(provider, enabled, nextTime ?? time, jitterVal);
      setSnapshot(next);
      toast.success(t("externalPlatforms.checkin.scheduleSaved"));
    } catch (cause) {
      toast.error(api.asError(cause));
    } finally {
      setSaving(false);
    }
  };

  const run = async (account: api.ExternalCheckinAccount, source: "manual" | "manualRetry" = "manual") => {
    setBusy(account.id);
    try {
      const result = await api.runExternalCheckin(provider, account.id, source);
      if (result.checkedInToday) {
        toast.success(
          result.reward != null
            ? t("externalPlatforms.checkin.claimedWithReward", { reward: result.reward })
            : t("externalPlatforms.checkin.claimed"),
        );
      } else if (result.status === "pending") {
        toast.message(t("externalPlatforms.checkin.pendingToast"));
      } else {
        toast.error(result.message || t("externalPlatforms.checkin.failedToast"));
      }
      await reload();
      onAccountsChanged?.();
    } catch (cause) {
      toast.error(api.asError(cause));
    } finally {
      setBusy(null);
    }
  };

  const runAll = async () => {
    const targets = accounts.filter(
      (account) => account.enabled && !account.checkedInToday && !canRetry(account.attempt),
    );
    if (!targets.length) return;
    setBulkBusy(true);
    try {
      for (const account of targets) {
        setBusy(account.id);
        try {
          await api.runExternalCheckin(provider, account.id, "manual");
        } catch (cause) {
          toast.error(`${account.name}：${api.asError(cause)}`);
        }
      }
      await reload();
      onAccountsChanged?.();
    } finally {
      setBusy(null);
      setBulkBusy(false);
    }
  };

  const toggleAuto = async (account: api.ExternalCheckinAccount, enabled: boolean) => {
    try {
      await api.setExternalAccountAutoCheckin(provider, account.id, enabled);
      setSnapshot((current) => current
        ? {
            ...current,
            accounts: current.accounts.map((row) =>
              row.id === account.id ? { ...row, autoCheckin: enabled } : row),
          }
        : current);
    } catch (cause) {
      toast.error(api.asError(cause));
    }
  };

  return (
    <Card className="gap-0 overflow-hidden py-0">
      <div className="flex flex-wrap items-center gap-3 border-b border-border/60 px-5 py-3">
        <CalendarCheck className="size-4 text-muted-foreground" />
        <div className="min-w-0 grow">
          <h2 className="text-sm font-semibold">{t("externalPlatforms.checkin.title")}</h2>
          <p className="mt-0.5 text-[11.5px] text-muted-foreground">
            {snapshot ? t("externalPlatforms.checkin.today", { date: snapshot.today, n: pendingCount }) : t("externalPlatforms.checkin.note")}
          </p>
        </div>
        <Button size="sm" variant="ghost" onClick={() => void reload()} disabled={loading}>
          {loading ? <Loader2 className="animate-spin" /> : <RefreshCw />}
          {t("wbStats.externalCredit.refreshCheckin")}
        </Button>
        <Button size="sm" variant="outline" onClick={() => void runAll()} disabled={bulkBusy || loading || pendingCount === 0}>
          {bulkBusy ? <Loader2 className="animate-spin" /> : <Gift />}
          {t("externalPlatforms.checkin.runAll")}
        </Button>
      </div>

      {error ? (
        <div className="flex items-start gap-2 border-b border-destructive-20 bg-destructive-5 px-5 py-2.5 text-xs text-destructive">
          <AlertTriangle className="mt-0.5 size-4 shrink-0" />
          <span className="min-w-0 flex-1 break-words">{error}</span>
        </div>
      ) : null}

      {snapshot && provider === "doubao" && !snapshot.browser.available ? (
        <div className="flex items-start gap-2 border-b border-amber-500/25 bg-amber-500/5 px-5 py-2.5 text-xs text-amber-700 dark:text-amber-300">
          <ShieldAlert className="mt-0.5 size-4 shrink-0" />
          <span className="min-w-0 flex-1">{t("externalPlatforms.checkin.browserMissing")}</span>
        </div>
      ) : null}

      <div className="flex flex-wrap items-center gap-x-3 gap-y-2 border-b border-border/60 px-5 py-3">
        <Switch
          checked={snapshot?.scheduler.enabled ?? false}
          disabled={!snapshot || saving}
          onCheckedChange={(checked) => void saveSchedule(checked, time)}
          aria-label={t("externalPlatforms.checkin.autoLabel")}
        />
        <span className="text-[12.5px]">{t("externalPlatforms.checkin.autoLabel")}</span>
        <Input
          className="h-8 w-[110px]"
          type="time"
          value={time}
          disabled={!snapshot || saving}
          onChange={(event) => setTime(event.target.value)}
          onBlur={() => {
            if (snapshot && time !== snapshot.scheduler.time) void saveSchedule(snapshot.scheduler.enabled, time);
          }}
          aria-label={t("externalPlatforms.checkin.timeLabel")}
        />
        {provider === "loomy" ? (
          <span className="flex items-center gap-1.5 text-[11.5px] text-muted-foreground">
            <span>{t("externalPlatforms.checkin.jitterLabel")}</span>
            <Input
              className="h-8 w-[64px]"
              type="number"
              min={0}
              max={240}
              value={jitterMax}
              disabled={!snapshot || saving}
              onChange={(event) => setJitterMax(event.target.value)}
              onBlur={() => {
                const normalized = String(Math.max(0, Math.min(240, Number.parseInt(jitterMax, 10) || 0)));
                if (normalized !== String(snapshot?.scheduler.jitterMaxMinutes ?? 30)) {
                  void saveSchedule(snapshot?.scheduler.enabled ?? false, time, normalized);
                } else {
                  setJitterMax(normalized);
                }
              }}
              aria-label={t("externalPlatforms.checkin.jitterLabel")}
            />
            <span>{t("externalPlatforms.checkin.jitterUnit")}</span>
          </span>
        ) : null}
        <span className="text-[11.5px] text-muted-foreground">
          {provider === "loomy"
            ? t("externalPlatforms.checkin.loomyJitterHint")
            : snapshot?.scheduler.enabled && snapshot.scheduler.nextAt
              ? t("externalPlatforms.checkin.nextAt", { time: new Date(snapshot.scheduler.nextAt).toLocaleString() })
              : t("externalPlatforms.checkin.autoHint")}
        </span>
      </div>

      {loading && !snapshot ? (
        <div className="space-y-2 px-5 py-4" aria-busy="true">
          <div className="h-10 w-full animate-pulse rounded-lg bg-muted" />
          <div className="h-10 w-2/3 animate-pulse rounded-lg bg-muted" />
        </div>
      ) : accounts.length === 0 ? (
        <p className="px-5 py-4 text-[12px] text-muted-foreground">{t("externalPlatforms.checkin.noAccounts")}</p>
      ) : (
        <div className="divide-y">
          {accounts.map((account) => {
            const attempt = account.attempt;
            const status = attempt?.status;
            return (
              <div key={account.id} className="flex flex-wrap items-center gap-3 px-5 py-3">
                <div className="min-w-0 grow">
                  <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                    <span className="truncate text-[12.5px] font-[550]">{account.name}</span>
                    {!account.enabled ? (
                      <span className="rounded-md border px-1.5 py-0.5 text-[10px] text-muted-foreground">{t("externalPlatforms.checkin.accountDisabled")}</span>
                    ) : null}
                    <span className={`rounded-md border px-1.5 py-0.5 text-[10px] ${statusTone(status)}`}>
                      {status ? t(statusLabelKey(status, provider)) : t("externalPlatforms.checkin.status.idle")}
                    </span>
                    {attempt?.reward != null ? (
                      <span className="inline-flex items-center gap-1 text-[10px] text-emerald-700 dark:text-emerald-300">
                        <CheckCircle2 className="size-3" />+{attempt.reward}
                      </span>
                    ) : null}
                  </div>
                  <p className="mt-1 break-words text-[11px] text-muted-foreground">
                    {attempt?.message || t("externalPlatforms.checkin.neverRun")}
                    {attempt?.continuousDays != null ? ` · ${t("externalPlatforms.checkin.continuous", { n: attempt.continuousDays })}` : ""}
                  </p>
                </div>
                <label className="flex shrink-0 items-center gap-1.5 text-[11px] text-muted-foreground">
                  {t("externalPlatforms.checkin.autoShort")}
                  <Switch
                    checked={account.autoCheckin}
                    disabled={!account.enabled}
                    onCheckedChange={(checked) => void toggleAuto(account, checked)}
                    aria-label={`${t("externalPlatforms.checkin.autoShort")} ${account.name}`}
                  />
                </label>
                <Button
                  size="sm"
                  variant={account.checkedInToday ? "ghost" : "outline"}
                  disabled={!account.enabled || busy === account.id || bulkBusy}
                  onClick={() => void run(account, canRetry(attempt) ? "manualRetry" : "manual")}
                >
                  {busy === account.id ? <Loader2 className="animate-spin" /> : null}
                  {account.checkedInToday
                    ? t("externalPlatforms.checkin.done")
                    : canRetry(attempt)
                      ? t("externalPlatforms.checkin.retry")
                      : t("externalPlatforms.checkin.sign")}
                </Button>
              </div>
            );
          })}
        </div>
      )}

      {snapshot?.records.length ? (
        <details className="border-t border-border/60 px-5 py-2 text-[11.5px] text-muted-foreground">
          <summary className="cursor-pointer select-none">{t("externalPlatforms.checkin.history")}</summary>
          <div className="mt-2 space-y-1">
            {snapshot.records.slice(0, 8).map((record, index) => (
              <div key={`${record.accountId}-${record.at}-${index}`} className="flex flex-wrap gap-x-2">
                <span className="tabular-nums">{new Date(record.at).toLocaleString()}</span>
                <span className="truncate">{record.accountName}</span>
                <span>{t(statusLabelKey(record.status, provider))}</span>
                <span className="min-w-0 flex-1 truncate">{record.message}</span>
              </div>
            ))}
          </div>
        </details>
      ) : null}
    </Card>
  );
}

/** 设置页的签到排程行（与概览卡片共用后端状态，不重复实现一套保存逻辑）。 */
export function ExternalCheckinSettings({ provider }: { provider: api.ExternalCreditProvider }) {
  const t = useT();
  const { snapshot, setSnapshot, loading } = useExternalCheckin(provider, true);
  const [time, setTime] = useState("09:30");
  const [jitterMax, setJitterMax] = useState("30");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (snapshot) {
      setTime(snapshot.scheduler.time);
      setJitterMax(String(snapshot.scheduler.jitterMaxMinutes ?? 30));
    }
  }, [snapshot?.scheduler.time, snapshot?.scheduler.jitterMaxMinutes]);

  const save = async (enabled: boolean, nextTime: string, nextJitter?: string) => {
    setSaving(true);
    try {
      const jitterVal = Math.max(0, Math.min(240, Number.parseInt(nextJitter ?? jitterMax, 10) || 0));
      setSnapshot(await api.saveExternalCheckinSchedule(provider, enabled, nextTime, jitterVal));
      toast.success(t("externalPlatforms.checkin.scheduleSaved"));
    } catch (cause) {
      toast.error(api.asError(cause));
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center gap-3">
        <Switch
          checked={snapshot?.scheduler.enabled ?? false}
          disabled={!snapshot || saving}
          onCheckedChange={(checked) => void save(checked, time)}
          aria-label={t("externalPlatforms.checkin.autoLabel")}
        />
        <Input
          className="h-8 w-[110px]"
          type="time"
          value={time}
          disabled={!snapshot || saving}
          aria-label={t("externalPlatforms.checkin.timeLabel")}
          onChange={(event) => setTime(event.target.value)}
          onBlur={() => { if (snapshot && time !== snapshot.scheduler.time) void save(snapshot.scheduler.enabled, time); }}
        />
        {provider === "loomy" ? (
          <span className="flex items-center gap-1.5 text-[12px] text-muted-foreground">
            <span>{t("externalPlatforms.checkin.jitterLabel")}</span>
            <Input
              className="h-8 w-[64px]"
              type="number"
              min={0}
              max={240}
              value={jitterMax}
              disabled={!snapshot || saving}
              onChange={(event) => setJitterMax(event.target.value)}
              onBlur={() => {
                const normalized = String(Math.max(0, Math.min(240, Number.parseInt(jitterMax, 10) || 0)));
                if (normalized !== String(snapshot?.scheduler.jitterMaxMinutes ?? 30)) {
                  void save(snapshot?.scheduler.enabled ?? false, time, normalized);
                } else {
                  setJitterMax(normalized);
                }
              }}
              aria-label={t("externalPlatforms.checkin.jitterLabel")}
            />
            <span>{t("externalPlatforms.checkin.jitterUnit")}</span>
          </span>
        ) : null}
        {loading ? <Loader2 className="size-3.5 animate-spin text-muted-foreground" /> : null}
      </div>
      <p className="text-[11.5px] text-muted-foreground">
        {provider === "loomy" ? t("externalPlatforms.checkin.loomyJitterHint") : t("externalPlatforms.checkin.autoHint")}
      </p>
      {snapshot && provider === "doubao" && !snapshot.browser.available ? (
        <p className="text-[11.5px] text-amber-700 dark:text-amber-300">{t("externalPlatforms.checkin.browserMissing")}</p>
      ) : null}
    </div>
  );
}

/** 供账号卡片复用：状态文案（与签到卡片同一套 key）。 */
export function externalAccountStateLabel(account: api.ExternalCreditAccount): TranslationKey | null {
  if (account.enabled === false) return "externalPlatforms.accountState.disabled" as TranslationKey;
  switch (account.state) {
    case "needs_login":
      return "externalPlatforms.accountState.needsLogin" as TranslationKey;
    case "needs_verification":
      return "externalPlatforms.accountState.needsVerification" as TranslationKey;
    case "rate_limited":
      return "externalPlatforms.accountState.rateLimited" as TranslationKey;
    default:
      return null;
  }
}