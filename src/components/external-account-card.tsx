import { AlertTriangle, CalendarCheck, Loader2, RefreshCw, ShieldCheck } from "lucide-react";

import { AccountMoreMenu } from "@/components/account-more-menu";
import { AVATAR_TEXT_CLASS, accountInitials, avatarTone } from "@/components/account-card";
import { externalAccountStateLabel } from "@/components/external-doubao-checkin";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Switch } from "@/components/ui/switch";
import { formatCredits } from "@/components/usage/format";
import { shouldOpenAccountDetail } from "@/lib/account-open-guard";
import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";
import type { TranslationKey } from "@/locales/zh";

const CHECKIN_PROVIDERS = new Set<api.ExternalCreditProvider>(["doubao", "loomy", "raccoon"]);

export interface ExternalAccountCardProps {
  account: api.ExternalCreditAccount;
  checkin: api.ExternalCheckinAccount | null;
  selected: boolean;
  onToggleSelect: () => void;
  onOpenDetail: () => void;
  checking?: boolean;
  refreshing?: boolean;
  verifying?: boolean;
  toggling?: boolean;
  checkinBatchBusy?: boolean;
  lowBalanceThreshold?: number;
  onRefresh: () => void;
  onCheckin: () => void;
  onVerify: () => void;
  onToggleEnabled: () => void;
  onToggleAutoCheckin: () => void;
  onDelete: () => void;
  onExport?: () => void;
}

/** 外部平台账号卡：独立账号页与聚合页共用，所有状态和写操作由调用方注入。 */
export function ExternalAccountCard({
  account,
  checkin,
  selected,
  onToggleSelect,
  onOpenDetail,
  checking = false,
  refreshing = false,
  verifying = false,
  toggling = false,
  checkinBatchBusy = false,
  lowBalanceThreshold = 0,
  onRefresh,
  onCheckin,
  onVerify,
  onToggleEnabled,
  onToggleAutoCheckin,
  onDelete,
  onExport,
}: ExternalAccountCardProps) {
  const t = useT();
  const stateLabel = externalAccountStateLabel(account);
  const checked = checkin?.checkedInToday ?? false;
  const attempt = checkin?.attempt ?? null;
  const enabled = account.enabled ?? true;
  const supportsCheckin = CHECKIN_PROVIDERS.has(account.provider);
  const canCheckin = supportsCheckin && enabled && account.state !== "needs_login" && !checkinBatchBusy;
  const providerLabel = t(`wbStats.externalCredit.provider.${account.provider}` as TranslationKey);
  const name = account.name || providerLabel;
  const stateTone = !enabled
    ? "border-border bg-muted/40 text-muted-foreground"
    : account.state === "needs_login"
      ? "border-destructive-30 bg-destructive-10 text-destructive"
      : "border-amber-500/30 bg-amber-500/10 text-amber-700 dark:text-amber-300";
  const checkinTone = checked
    ? "border-emerald-500/30 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300"
    : attempt && ["pending", "submitting", "abnormal"].includes(attempt.status)
      ? "border-amber-500/30 bg-amber-500/10 text-amber-700 dark:text-amber-300"
      : attempt && ["auth", "failed", "error"].includes(attempt.status)
        ? "border-destructive-30 bg-destructive-10 text-destructive"
        : "border-border bg-muted/40 text-muted-foreground";
  const checkinLabel = checked
    ? t("externalPlatforms.checkin.done")
    : attempt
      ? t(`externalPlatforms.checkin.status.${attempt.status}` as TranslationKey)
      : t("externalPlatforms.checkin.status.idle");

  return (
    <article
      className={`relative flex min-w-0 cursor-pointer flex-col gap-2.5 rounded-lg border border-border bg-card px-3.5 py-[13px] shadow-card transition-colors hover:border-primary-30 hover:bg-accent/20 ${enabled ? "" : "opacity-70"}`}
      tabIndex={0}
      role="article"
      onClick={(event) => {
        if (shouldOpenAccountDetail(event)) onOpenDetail();
      }}
      onKeyDown={(event) => {
        if (event.target !== event.currentTarget) return;
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          onOpenDetail();
        }
      }}
    >
      <div className="flex min-w-0 items-start gap-2.5">
        <Checkbox
          checked={selected}
          onCheckedChange={onToggleSelect}
          aria-label={`${t("externalPlatforms.accounts.selectAccount")} ${account.name}`}
          className="mt-1"
        />
        <div className={`grid size-8 shrink-0 place-items-center rounded-[10px] text-[12.5px] font-[640] ${AVATAR_TEXT_CLASS} ${avatarTone(name)}`}>
          {accountInitials(name)}
        </div>
        <div className="min-w-0 flex-1">
          <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
            <span className="truncate text-[13.5px] font-semibold text-foreground">{name}</span>
            <span className="rounded-md bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">{providerLabel}</span>
            {stateLabel ? <span className={`rounded-md border px-1.5 py-0.5 text-[10px] ${stateTone}`}>{t(stateLabel)}</span> : null}
            {supportsCheckin ? <span className={`inline-flex items-center gap-1 rounded-md border px-1.5 py-0.5 text-[10px] ${checkinTone}`}><CalendarCheck className="size-3" />{checkinLabel}</span> : null}
            {lowBalanceThreshold > 0 && account.remaining != null && account.remaining < lowBalanceThreshold ? <span className="inline-flex items-center gap-1 text-[10.5px] text-warning"><AlertTriangle className="size-3" />{t("externalPlatforms.settings.lowBalance")}</span> : null}
          </div>
          <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[11px] text-muted-foreground">
            <span>{account.updatedAt ? `${t("wbStats.externalCredit.updatedAt")} ${new Date(account.updatedAt).toLocaleString()}` : t("wbStats.externalCredit.notLoaded")}</span>
            {account.autoCheckin ? <span className="rounded bg-primary-10 px-1.5 py-0.5 text-[10px] text-primary">{t("externalPlatforms.checkin.autoShort")}</span> : null}
            {attempt?.continuousDays != null ? <span>{t("externalPlatforms.checkin.continuous", { n: attempt.continuousDays })}</span> : null}
          </div>
        </div>
      </div>

      <div className={`grid grid-cols-2 gap-2 rounded-md bg-muted/30 px-2.5 py-2 text-[11px] ${account.provider === "raccoon" ? "sm:grid-cols-3" : "sm:grid-cols-4"}`}>
        <div className="min-w-0">
          <div className="text-[10px] text-muted-foreground">{t("externalPlatforms.overview.balance")}</div>
          <div className="truncate text-[13px] font-semibold tabular-nums">{account.remaining == null ? "—" : formatCredits(account.remaining)}</div>
          <div className="text-[9.5px] text-muted-foreground">{account.unit ?? t("externalPlatforms.unit.credits")}</div>
        </div>
        <div className="min-w-0">
          <div className="text-[10px] text-muted-foreground">{t("wbStats.externalCredit.dailyRemaining")}</div>
          <div className="truncate text-[13px] font-semibold tabular-nums">{account.dailyRemaining == null ? "—" : formatCredits(account.dailyRemaining)}</div>
        </div>
        {account.provider === "raccoon" ? (
          <div className="min-w-0">
            <div className="text-[10px] text-muted-foreground">{t("externalPlatforms.accounts.dailyConsumed")}</div>
            <div className="truncate text-[13px] font-semibold tabular-nums" title={account.dailyConsumedError ?? t("externalPlatforms.accounts.dailyConsumedHint")}>
              {account.dailyConsumed == null ? "—" : formatCredits(account.dailyConsumed)}
            </div>
            <div className="text-[9.5px] text-muted-foreground">
              {account.dailyConsumedError
                ? t("externalPlatforms.accounts.dailyConsumedUnavailable")
                : account.dailyConsumedAt
                  ? new Date(account.dailyConsumedAt).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })
                  : t("externalPlatforms.accounts.dailyConsumedPending")}
            </div>
          </div>
        ) : null}
        <div className="min-w-0">
          <div className="text-[10px] text-muted-foreground">{t("externalPlatforms.checkin.continuousMetric")}</div>
          <div className="truncate text-[13px] font-semibold tabular-nums">{attempt?.continuousDays == null ? "—" : t("externalPlatforms.checkin.daysShort", { n: attempt.continuousDays })}</div>
        </div>
        <div className="min-w-0">
          <div className="text-[10px] text-muted-foreground">{t("externalPlatforms.checkin.rewardMetric")}</div>
          <div className="truncate text-[13px] font-semibold tabular-nums">{attempt?.reward == null ? "—" : formatCredits(attempt.reward)}</div>
        </div>
      </div>

      {account.error ? <p className="truncate text-[11px] text-destructive" title={account.error}>{account.error}</p> : null}

      <div className="flex min-w-0 flex-wrap items-center gap-1.5">
        {canCheckin ? (
          <Button size="sm" variant={checked ? "ghost" : "secondary"} disabled={checking || checked} onClick={onCheckin}>
            {checking ? <Loader2 className="animate-spin" /> : <CalendarCheck />}
            {checked ? t("externalPlatforms.checkin.done") : attempt && ["pending", "abnormal", "failed", "error"].includes(attempt.status) ? t("externalPlatforms.checkin.retry") : t("externalPlatforms.checkin.sign")}
          </Button>
        ) : null}
        {account.state === "needs_verification" ? (
          <Button size="sm" variant="outline" disabled={verifying} onClick={onVerify} title={t("externalPlatforms.accountState.verifyHelp")}>
            {verifying ? <Loader2 className="animate-spin" /> : <ShieldCheck />}
            {t("externalPlatforms.accountState.verify")}
          </Button>
        ) : null}
        <Button size="icon" variant="ghost" className="size-8" disabled={refreshing} aria-label={t("externalPlatforms.checkin.refresh")} title={t("externalPlatforms.checkin.refresh")} onClick={onRefresh}>
          {refreshing ? <Loader2 className="animate-spin" /> : <RefreshCw />}
        </Button>
        <div className="ml-auto flex items-center gap-1.5">
          <span className="text-[10.5px] text-muted-foreground">{t("externalPlatforms.accountState.enabledLabel")}</span>
          <Switch
            checked={enabled}
            disabled={toggling}
            onCheckedChange={onToggleEnabled}
            aria-label={enabled ? t("externalPlatforms.accountState.disable") : t("externalPlatforms.accountState.enable")}
          />
          <AccountMoreMenu
            accountName={name}
            todayCheckedIn={supportsCheckin ? checked : undefined}
            needsRelogin={account.state === "needs_login"}
            onRefresh={onRefresh}
            refreshLabel={t("externalPlatforms.checkin.refreshBalance")}
            onCheckin={supportsCheckin && enabled && !checking && !checkinBatchBusy ? onCheckin : undefined}
            onToggleAutomation={onToggleAutoCheckin}
            automationPaused={!account.autoCheckin}
            onDelete={onDelete}
            onExport={onExport}
          />
        </div>
      </div>
    </article>
  );
}
