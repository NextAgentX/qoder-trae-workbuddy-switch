import { CalendarCheck, Loader2, RefreshCw, ShieldCheck, Trash2 } from "lucide-react";
import type { ReactNode } from "react";

import { Button } from "@/components/ui/button";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet";
import { Switch } from "@/components/ui/switch";
import { AVATAR_TEXT_CLASS, accountInitials, avatarTone } from "@/components/account-card";
import { externalAccountStateLabel } from "@/components/external-doubao-checkin";
import { formatCredits } from "@/components/usage/format";
import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";
import type { TranslationKey } from "@/locales/zh";

export interface ExternalAccountDetailDrawerProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  account: api.ExternalCreditAccount | null;
  checkin: api.ExternalCheckinAccount | null;
  records: api.ExternalCheckinRecord[];
  refreshing?: boolean;
  checking?: boolean;
  verifying?: boolean;
  toggling?: boolean;
  onRefresh: () => void;
  onCheckin?: () => void;
  onVerify?: () => void;
  onToggleEnabled?: () => void;
  onToggleAutoCheckin?: () => void;
  onDelete: () => void;
}

/**
 * 外部平台账号详情：与 WorkBuddy 的 `AccountDetailDrawer` 同一条交互 ——
 * **点卡片任意空白处打开右侧抽屉**，抽屉里只读展示账号事实，动作按钮与卡片同源。
 *
 * 2026-12-15 起从居中 Dialog 改为右侧 Sheet：WorkBuddy 账号页的详情是抽屉，
 * 外部平台此前是弹窗，同一个「点账号看详情」动作两套形态。内容不变（含启停 /
 * 自动签到开关），只换承载容器，因此不需要为外部平台另造一套详情信息架构。
 */
export function ExternalAccountDetailDrawer({
  open,
  onOpenChange,
  account,
  checkin,
  records,
  refreshing = false,
  checking = false,
  verifying = false,
  toggling = false,
  onRefresh,
  onCheckin,
  onVerify,
  onToggleEnabled,
  onToggleAutoCheckin,
  onDelete,
}: ExternalAccountDetailDrawerProps) {
  const t = useT();
  if (!account) return null;

  const enabled = account.enabled ?? true;
  const stateLabel = externalAccountStateLabel(account);
  const attempt = checkin?.attempt ?? null;
  const checked = checkin?.checkedInToday ?? false;
  const providerLabel = t(`wbStats.externalCredit.provider.${account.provider}` as TranslationKey);
  const name = account.name || providerLabel;
  const history = records
    .filter((record) => record.accountId === account.id)
    .slice(0, 8);
  const checkinLabel = checked
    ? t("externalPlatforms.checkin.done")
    : attempt
      ? t(`externalPlatforms.checkin.status.${attempt.status}` as TranslationKey)
      : t("externalPlatforms.checkin.status.idle");

  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent side="right" className="w-full sm:max-w-md">
        <SheetHeader>
          <SheetTitle>{t("externalPlatforms.accountDetail.title")}</SheetTitle>
          <SheetDescription>{t("externalPlatforms.accountDetail.description", { name })}</SheetDescription>
        </SheetHeader>

        <div className="min-h-0 flex-1 overflow-y-auto p-4">
        <div className="space-y-4">
          <div className="flex min-w-0 items-center gap-3">
            <div className={`grid size-11 shrink-0 place-items-center rounded-[10px] text-sm font-[640] ${AVATAR_TEXT_CLASS} ${avatarTone(name)}`}>
              {accountInitials(name)}
            </div>
            <div className="min-w-0 flex-1">
              <div className="flex min-w-0 flex-wrap items-center gap-2">
                <span className="truncate text-sm font-semibold">{name}</span>
                <span className="rounded-md bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">{providerLabel}</span>
                {stateLabel ? (
                  <span className={`rounded-md border px-1.5 py-0.5 text-[10px] ${
                    !enabled
                      ? "border-border bg-muted/40 text-muted-foreground"
                      : account.state === "needs_login"
                        ? "border-destructive-30 bg-destructive-10 text-destructive"
                        : "border-amber-500/30 bg-amber-500/10 text-amber-700 dark:text-amber-300"
                  }`}>
                    {t(stateLabel)}
                  </span>
                ) : null}
              </div>
              <p className="mt-1 truncate text-[11px] text-muted-foreground" title={account.id}>
                {t("externalPlatforms.accountDetail.accountId")} · {account.id}
              </p>
            </div>
          </div>

          <div className={`grid grid-cols-2 gap-2 rounded-lg bg-muted/30 px-3 py-2.5 text-[11px] ${account.provider === "raccoon" ? "sm:grid-cols-3" : "sm:grid-cols-4"}`}>
            <div>
              <div className="text-[10px] text-muted-foreground">{t("externalPlatforms.overview.balance")}</div>
              <div className="truncate text-sm font-semibold tabular-nums">
                {account.remaining == null ? "—" : formatCredits(account.remaining)}
              </div>
            </div>
            <div>
              <div className="text-[10px] text-muted-foreground">{t("wbStats.externalCredit.dailyRemaining")}</div>
              <div className="truncate text-sm font-semibold tabular-nums">
                {account.dailyRemaining == null ? "—" : formatCredits(account.dailyRemaining)}
              </div>
            </div>
            {account.provider === "raccoon" ? (
              <div>
                <div className="text-[10px] text-muted-foreground">{t("externalPlatforms.accounts.dailyConsumed")}</div>
                <div className="truncate text-sm font-semibold tabular-nums" title={account.dailyConsumedError ?? t("externalPlatforms.accounts.dailyConsumedHint")}>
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
            <div>
              <div className="text-[10px] text-muted-foreground">{t("externalPlatforms.checkin.continuousMetric")}</div>
              <div className="truncate text-sm font-semibold tabular-nums">
                {attempt?.continuousDays == null ? "—" : t("externalPlatforms.checkin.daysShort", { n: attempt.continuousDays })}
              </div>
            </div>
            <div>
              <div className="text-[10px] text-muted-foreground">{t("externalPlatforms.checkin.rewardMetric")}</div>
              <div className="truncate text-sm font-semibold tabular-nums">
                {attempt?.reward == null ? "—" : formatCredits(attempt.reward)}
              </div>
            </div>
          </div>

          <div className="space-y-2 text-xs">
            <Row label={t("externalPlatforms.checkin.title")}>
              <span className={checked ? "text-emerald-600 dark:text-emerald-400" : "text-muted-foreground"}>{checkinLabel}</span>
            </Row>
            {attempt?.continuousDays != null ? (
              <Row label={t("externalPlatforms.checkin.continuousMetric")}>
                {t("externalPlatforms.checkin.daysShort", { n: attempt.continuousDays })}
              </Row>
            ) : null}
            {attempt?.reward != null ? (
              <Row label={t("externalPlatforms.checkin.rewardMetric")}>{formatCredits(attempt.reward)}</Row>
            ) : null}
            <Row label={t("wbStats.externalCredit.updatedAt")}>
              {account.updatedAt ? new Date(account.updatedAt).toLocaleString() : t("wbStats.externalCredit.notLoaded")}
            </Row>
            {account.dailyConsumedError ? (
              <Row label={t("externalPlatforms.accounts.dailyConsumed")}>
                <span className="text-destructive">{account.dailyConsumedError}</span>
              </Row>
            ) : null}
            {account.lastRequestId ? (
              <Row label={t("externalPlatforms.accountDetail.lastRequestId")}>
                <span className="truncate" title={account.lastRequestId}>{account.lastRequestId}</span>
              </Row>
            ) : null}
            {account.failureAt ? (
              <Row label={t("externalPlatforms.accountDetail.failureAt")}>
                {new Date(account.failureAt).toLocaleString()}
              </Row>
            ) : null}
            {account.upstreamCode != null ? (
              <Row label={t("externalPlatforms.accountDetail.upstreamCode")}>{account.upstreamCode}</Row>
            ) : null}
          </div>

          {account.error ? (
            <div className="rounded-lg border border-destructive-30 bg-destructive-5 px-3 py-2 text-[11px] text-destructive">
              {account.error}
            </div>
          ) : null}

          <div className="flex items-center justify-between rounded-lg border border-border/60 px-3 py-2">
            <div className="min-w-0">
              <div className="text-xs font-medium">{t("externalPlatforms.accountState.enabledLabel")}</div>
              <p className="text-[10.5px] text-muted-foreground">{t("externalPlatforms.accountState.enabledHint")}</p>
            </div>
            <Switch
              checked={enabled}
              disabled={!onToggleEnabled || toggling}
              onCheckedChange={() => onToggleEnabled?.()}
              aria-label={enabled ? t("externalPlatforms.accountState.disable") : t("externalPlatforms.accountState.enable")}
            />
          </div>

          {account.provider === "doubao" || account.provider === "loomy" || account.provider === "raccoon" ? (
            <div className="flex items-center justify-between rounded-lg border border-border/60 px-3 py-2">
              <div className="min-w-0">
                <div className="text-xs font-medium">{t("externalPlatforms.checkin.autoLabel")}</div>
                <p className="text-[10.5px] text-muted-foreground">{t("externalPlatforms.checkin.autoHint")}</p>
              </div>
              <Switch
                checked={Boolean(account.autoCheckin)}
                disabled={!onToggleAutoCheckin || toggling}
                onCheckedChange={() => onToggleAutoCheckin?.()}
                aria-label={t("externalPlatforms.checkin.autoLabel")}
              />
            </div>
          ) : null}

          {account.provider === "doubao" || account.provider === "loomy" || account.provider === "raccoon" ? (
            <div className="space-y-1.5">
              <div className="text-xs font-medium">{t("externalPlatforms.accountDetail.history")}</div>
              {history.length === 0 ? (
                <p className="text-[11px] text-muted-foreground">{t("externalPlatforms.accountDetail.noHistory")}</p>
              ) : (
                <ul className="space-y-1">
                  {history.map((record, index) => (
                    <li key={`${record.at}-${index}`} className="flex min-w-0 items-center gap-2 rounded-md bg-muted/30 px-2 py-1.5 text-[10.5px]">
                      <span className="w-28 shrink-0 text-muted-foreground">{new Date(record.at).toLocaleString()}</span>
                      <span className="min-w-0 flex-1 truncate" title={record.message}>
                        {record.status ? t(`externalPlatforms.checkin.status.${record.status}` as TranslationKey) : "—"}
                        {record.message ? ` · ${record.message}` : ""}
                      </span>
                      {record.reward != null ? <span className="shrink-0 tabular-nums text-emerald-600 dark:text-emerald-400">+{formatCredits(record.reward)}</span> : null}
                    </li>
                  ))}
                </ul>
              )}
            </div>
          ) : null}
        </div>
        </div>

        <div className="flex flex-wrap gap-2 border-t p-3 sm:justify-between">
          <div className="flex flex-wrap gap-2">
            <Button variant="outline" size="sm" disabled={refreshing} onClick={onRefresh}>
              {refreshing ? <Loader2 className="animate-spin" /> : <RefreshCw />}
              {t("externalPlatforms.checkin.refreshBalance")}
            </Button>
            {onCheckin ? (
              <Button size="sm" disabled={checking || checked} onClick={onCheckin}>
                {checking ? <Loader2 className="animate-spin" /> : <CalendarCheck />}
                {checked ? t("externalPlatforms.checkin.done") : attempt && ["pending", "abnormal", "failed", "error"].includes(attempt.status) ? t("externalPlatforms.checkin.retry") : t("externalPlatforms.checkin.sign")}
              </Button>
            ) : null}
            {account.state === "needs_verification" && onVerify ? (
              <Button variant="outline" size="sm" disabled={verifying} onClick={onVerify}>
                {verifying ? <Loader2 className="animate-spin" /> : <ShieldCheck />}
                {t("externalPlatforms.accountState.verify")}
              </Button>
            ) : null}
          </div>
          <Button variant="outline" size="sm" className="text-destructive" onClick={onDelete}>
            <Trash2 />
            {t("wbStats.externalCredit.remove")}
          </Button>
        </div>
      </SheetContent>
    </Sheet>
  );
}

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex min-w-0 items-center justify-between gap-3">
      <span className="shrink-0 text-[11px] text-muted-foreground">{label}</span>
      <span className="min-w-0 truncate text-[11px] text-foreground">{children}</span>
    </div>
  );
}