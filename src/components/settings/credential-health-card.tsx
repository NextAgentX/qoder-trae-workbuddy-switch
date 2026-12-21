/**
 * 「凭据健康」卡片（设置 → 日志，issue #259）。
 *
 * ## 它回答什么
 *
 * 账号被上游吊销时，最费时的不是「重新登录」，而是判断**这次吊销该怪谁**：
 * 是我们拿旧 refresh-token 反复刷（`reuseSuspected`），还是刚换来的令牌又被
 * 上游/别处作废（`externalRevocation`）。这张卡把 `credential_health.json` 里
 * 的近 N 天事件压成一张表：每个账号刷新了几次、被吊销几次、其中多少发生在
 * 刷新后 1h / 6h / 24h 内，以及最近一次的归因。
 *
 * ## 诚实边界（UI 必须遵守）
 *
 * - 只覆盖 **WorkBuddy**：其他平台的刷新链还没接入台账，不能显示成 0。
 * - `unknown` 不是「没问题」，而是**指纹对不上**（例如网关 401 没有 rt 指纹）。
 * - 台账是本机旁路记录，换机器 / 清数据目录后就没了；它不是审计日志。
 */

import { useCallback, useEffect, useState } from "react";
import { AlertTriangle, Loader2, RefreshCw, ShieldCheck } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { CardContent } from "@/components/ui/card";
import { SettingsGroup } from "@/components/settings-primitives";
import * as api from "@/lib/api";
import { formatRelativeTime } from "@/lib/catalog-source";
import { useT } from "@/lib/i18n";
import type { CredentialHealthAccount, CredentialHealthSummary, Region } from "@/lib/types";

const RANGE_OPTIONS = [7, 30] as const;

function verdictLabel(
  account: CredentialHealthAccount,
  t: ReturnType<typeof useT>,
): { text: string; tone: "external" | "reuse" | "unknown" } {
  if (account.externalRevocations > 0) {
    return { text: t("settings.credentialHealth.verdictExternal"), tone: "external" };
  }
  if (account.reuseSuspected > 0) {
    return { text: t("settings.credentialHealth.verdictReuse"), tone: "reuse" };
  }
  return { text: t("settings.credentialHealth.verdictUnknown"), tone: "unknown" };
}

export function CredentialHealthCard({ region }: { region?: Region }) {
  const t = useT();
  const [days, setDays] = useState<(typeof RANGE_OPTIONS)[number]>(7);
  const [data, setData] = useState<CredentialHealthSummary | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async (range: number) => {
    setLoading(true);
    setError(null);
    try {
      const next = await api.credentialHealth(region, range);
      if (!next.ok) throw new Error(next.error || t("settings.credentialHealth.loadFail"));
      setData(next);
    } catch (e) {
      setError(api.asError(e));
    } finally {
      setLoading(false);
    }
  }, [region, t]);

  useEffect(() => {
    void load(days);
    // `t` 只影响错误文案；切换语言不该重新拉一次接口。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [days]);

  const accounts = data?.accounts ?? [];
  const totals = data?.totals ?? {};
  const suspicious = accounts.filter((account) => account.suspectedExternal);
  const relative = (value: number | null | undefined) =>
    formatRelativeTime(value ?? null, t) ?? "—";

  return (
    <SettingsGroup id="settings-credential-health" title={t("settings.credentialHealth.groupTitle")}>
      <CardContent className="space-y-0 p-0">
        <p className="border-b border-border/60 bg-muted/25 px-4 py-3 text-xs leading-5 text-muted-foreground">
          {t("settings.credentialHealth.intro")}
        </p>

        <div className="space-y-3 p-4 sm:p-5">
          <div className="flex flex-wrap items-center gap-2">
            <div className="inline-flex items-center gap-1 rounded-lg border border-border bg-muted/30 p-0.5">
              {RANGE_OPTIONS.map((range) => (
                <Button
                  key={range}
                  type="button"
                  size="sm"
                  variant={days === range ? "secondary" : "ghost"}
                  className="h-7 px-2.5 text-xs"
                  onClick={() => setDays(range)}
                >
                  {t("settings.credentialHealth.rangeDays", { days: String(range) })}
                </Button>
              ))}
            </div>
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={loading}
              onClick={() => void load(days)}
            >
              {loading ? <Loader2 className="size-3.5 animate-spin" /> : <RefreshCw className="size-3.5" />}
              {t("settings.credentialHealth.refresh")}
            </Button>
            <div className="grow" />
            <span className="text-xs text-muted-foreground">
              {t("settings.credentialHealth.totals", {
                accounts: String(totals.accounts ?? 0),
                refreshes: String(totals.refreshes ?? 0),
                revocations: String(totals.revocations ?? 0),
                within24h: String(totals.revokedWithin24h ?? 0),
              })}
            </span>
          </div>

          {error && (
            <div className="flex items-start gap-2 rounded-lg border border-destructive/30 bg-destructive/5 px-3 py-2 text-xs text-destructive">
              <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
              <span>{error}</span>
            </div>
          )}

          {suspicious.length > 0 && (
            <div className="flex items-start gap-2 rounded-lg border border-amber-500/30 bg-amber-500/5 px-3 py-2 text-xs text-amber-700 dark:text-amber-300">
              <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
              <span>
                {t("settings.credentialHealth.suspiciousHint", { count: String(suspicious.length) })}
              </span>
            </div>
          )}

          {loading && !data ? (
            <div className="flex items-center gap-2 py-6 text-sm text-muted-foreground">
              <Loader2 className="size-4 animate-spin" />
              {t("settings.credentialHealth.loading")}
            </div>
          ) : accounts.length === 0 ? (
            <div className="flex items-center gap-2 rounded-lg border border-border/60 px-3 py-6 text-sm text-muted-foreground">
              <ShieldCheck className="size-4" />
              {t("settings.credentialHealth.empty", { days: String(days) })}
            </div>
          ) : (
            <div className="overflow-x-auto rounded-lg border border-border/60">
              <table className="w-full min-w-[720px] border-collapse text-xs">
                <thead className="bg-muted/40 text-muted-foreground">
                  <tr>
                    <th className="px-3 py-2 text-left font-[550]">{t("settings.credentialHealth.colAccount")}</th>
                    <th className="px-2 py-2 text-right font-[550]">{t("settings.credentialHealth.colRefreshes")}</th>
                    <th className="px-2 py-2 text-right font-[550]">{t("settings.credentialHealth.colRevocations")}</th>
                    <th className="px-2 py-2 text-right font-[550]">{t("settings.credentialHealth.colWithin24h")}</th>
                    <th className="px-2 py-2 text-left font-[550]">{t("settings.credentialHealth.colVerdict")}</th>
                    <th className="px-3 py-2 text-left font-[550]">{t("settings.credentialHealth.colLast")}</th>
                  </tr>
                </thead>
                <tbody>
                  {accounts.map((account) => {
                    const verdict = verdictLabel(account, t);
                    const toneClass =
                      verdict.tone === "external"
                        ? "border-destructive/40 text-destructive"
                        : verdict.tone === "reuse"
                          ? "border-amber-500/40 text-amber-700 dark:text-amber-300"
                          : "";
                    return (
                      <tr key={`${account.region}:${account.accountId}`} className="border-t border-border/60">
                        <td className="px-3 py-2">
                          <div className="font-[550]">{account.accountLabel}</div>
                          <div className="text-[11px] text-muted-foreground">{account.region}</div>
                        </td>
                        <td className="px-2 py-2 text-right tabular-nums">{account.refreshes}</td>
                        <td className="px-2 py-2 text-right tabular-nums">{account.revocations}</td>
                        <td className="px-2 py-2 text-right tabular-nums">{account.revokedWithin24h}</td>
                        <td className="px-2 py-2">
                          <Badge variant="outline" className={toneClass}>{verdict.text}</Badge>
                        </td>
                        <td className="px-3 py-2 text-muted-foreground">
                          <div>{t("settings.credentialHealth.lastRefresh", { time: relative(account.lastRefreshAt) })}</div>
                          <div>{t("settings.credentialHealth.lastRevoke", { time: relative(account.lastRevokeAt) })}</div>
                          {account.lastRevokeReason ? (
                            <div className="break-all text-[11px] leading-4 text-destructive/90">
                              {t("settings.credentialHealth.lastRevokeReason", { reason: account.lastRevokeReason })}
                            </div>
                          ) : null}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </div>
      </CardContent>
    </SettingsGroup>
  );
}
